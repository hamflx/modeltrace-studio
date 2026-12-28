"""
Live Orthogonal Calibration Collector (Pure Stdlib HTTPS SSE Client).

Features:
  - Zero external HTTP dependencies (stdlib urllib + ssl).
  - Supports BOTH OpenAI Responses API (`/v1/responses`, required for Codex/OAuth reasoning_tokens)
    and Chat Completions API (`/v1/chat/completions`).
  - Streams SSE events to accurately capture:
      * Full generated text
      * Exact `input_tokens`, `output_tokens`, `reasoning_tokens`
      * Exact `first_token_ms`, `duration_ms`, `tps`
      * `upstream_response_model`
  - Resumable JSONL checkpointing (skips already-succeeded `model|prompt_id|effort|shell` cells).
  - Graceful fallback when a model rejects an unsupported effort (e.g. `xhigh` or `max`) or `max_output_tokens`.
  - Never persists API keys to disk or logs.
"""

from __future__ import annotations

from concurrent.futures import ThreadPoolExecutor, as_completed
from datetime import datetime, timezone
import json
import os
import ssl
import threading
import time
import urllib.error
import urllib.request
from typing import Any, Callable, Dict, List, Optional, Sequence, Set, Tuple

from .prompts import CLIENT_SHELL_PROMPTS, CalibrationTask, build_calibration_plan
from .schema import SampleRecord


class APIError(Exception):
    def __init__(self, status_code: int, body: str) -> None:
        super().__init__(f"HTTP {status_code}: {body[:300]}")
        self.status_code = status_code
        self.body = body


def _build_responses_payload(
    *,
    model: str,
    user_prompt: str,
    system_prompt: Optional[str],
    effort: str,
    max_output_tokens: Optional[int],
    include_max_tokens: bool = True,
    force_instructions: bool = False,
) -> Dict[str, Any]:
    payload: Dict[str, Any] = {
        "model": model,
        "input": [
            {
                "role": "user",
                "content": [{"type": "input_text", "text": user_prompt}],
            }
        ],
        "stream": True,
        "store": False,
    }
    if system_prompt:
        payload["instructions"] = system_prompt
    elif force_instructions:
        # ChatGPT Codex OAuth upstream sometimes requires a non-empty `instructions` string
        payload["instructions"] = "Respond directly to the user."
    if effort and effort != "none":
        payload["reasoning"] = {"effort": effort}
    if include_max_tokens and max_output_tokens:
        payload["max_output_tokens"] = max_output_tokens
    return payload


def _build_chat_payload(
    *,
    model: str,
    user_prompt: str,
    system_prompt: Optional[str],
    effort: str,
    max_output_tokens: Optional[int],
    include_max_tokens: bool = True,
) -> Dict[str, Any]:
    msgs: List[Dict[str, str]] = []
    if system_prompt:
        msgs.append({"role": "system", "content": system_prompt})
    msgs.append({"role": "user", "content": user_prompt})
    payload: Dict[str, Any] = {
        "model": model,
        "messages": msgs,
        "stream": True,
        "stream_options": {"include_usage": True},
    }
    if effort and effort != "none":
        payload["reasoning_effort"] = effort
    if include_max_tokens and max_output_tokens:
        payload["max_completion_tokens"] = max_output_tokens
    return payload


def _extract_text_from_response_obj(resp_obj: Dict[str, Any]) -> str:
    parts: List[str] = []
    for item in resp_obj.get("output") or []:
        if item.get("type") == "message":
            for c in item.get("content") or []:
                if c.get("type") in ("output_text", "text") and c.get("text"):
                    parts.append(str(c["text"]))
    return "".join(parts)


def stream_one_request(
    *,
    base_url: str,
    api_key: str,
    model: str,
    user_prompt: str,
    system_prompt: Optional[str],
    effort: str,
    max_output_tokens: Optional[int] = None,
    api_mode: str = "responses",
    timeout_sec: float = 240.0,
    user_agent: str = "passive-modeltrace/0.1",
    quirks: Optional[Dict[str, bool]] = None,
) -> Dict[str, Any]:
    """
    Execute ONE streaming SSE call and return full text + verified Tier-0 telemetry.
    Automatically retries once if upstream rejects `max_output_tokens` or requires `instructions`.
    """
    base = base_url.rstrip("/")
    path = "/v1/responses" if api_mode == "responses" else "/v1/chat/completions"
    if base.endswith("/v1"):
        url = base + ("/responses" if api_mode == "responses" else "/chat/completions")
    else:
        url = base + path

    include_max = True if quirks is None else quirks.get("include_max", True)
    force_inst = False if quirks is None else quirks.get("force_inst", False)

    for attempt in range(3):
        if api_mode == "responses":
            payload = _build_responses_payload(
                model=model,
                user_prompt=user_prompt,
                system_prompt=system_prompt,
                effort=effort,
                max_output_tokens=max_output_tokens,
                include_max_tokens=include_max,
                force_instructions=force_inst,
            )
        else:
            payload = _build_chat_payload(
                model=model,
                user_prompt=user_prompt,
                system_prompt=system_prompt,
                effort=effort,
                max_output_tokens=max_output_tokens,
                include_max_tokens=include_max,
            )

        data = json.dumps(payload, ensure_ascii=False).encode("utf-8")
        req = urllib.request.Request(
            url,
            data=data,
            headers={
                "Authorization": f"Bearer {api_key}",
                "Content-Type": "application/json",
                "Accept": "text/event-stream",
                "User-Agent": user_agent,
            },
            method="POST",
        )

        t0 = time.perf_counter()
        first_tok_ms: Optional[float] = None
        text_chunks: List[str] = []
        usage: Dict[str, Any] = {}
        upstream_model = ""
        fallback_text = ""

        try:
            ctx = ssl.create_default_context()
            with urllib.request.urlopen(req, timeout=timeout_sec, context=ctx) as resp:
                ct = (resp.headers.get("Content-Type") or "").lower()
                if "text/event-stream" not in ct:
                    # Non-streaming JSON fallback
                    raw = resp.read().decode("utf-8", errors="replace")
                    dur_ms = (time.perf_counter() - t0) * 1000.0
                    obj = json.loads(raw)
                    upstream_model = str(obj.get("model") or "")
                    usage = obj.get("usage") or {}
                    if api_mode == "responses":
                        text = _extract_text_from_response_obj(obj)
                    else:
                        text = (((obj.get("choices") or [{}])[0].get("message") or {}).get("content")) or ""
                    return _pack_telemetry(text, usage, upstream_model, dur_ms, dur_ms)

                # SSE streaming parse
                for raw_line in resp:
                    line = raw_line.decode("utf-8", errors="replace").strip()
                    if not line or not line.startswith("data:"):
                        continue
                    data_str = line[5:].strip()
                    if data_str == "[DONE]":
                        break
                    try:
                        ev = json.loads(data_str)
                    except json.JSONDecodeError:
                        continue

                    if api_mode == "responses":
                        et = ev.get("type") or ""
                        if et == "response.output_text.delta":
                            delta = ev.get("delta") or ""
                            if delta:
                                if first_tok_ms is None:
                                    first_tok_ms = (time.perf_counter() - t0) * 1000.0
                                text_chunks.append(delta)
                        elif et in ("response.completed", "response.done"):
                            robj = ev.get("response") or {}
                            if robj.get("model"):
                                upstream_model = str(robj["model"])
                            if robj.get("usage"):
                                usage = robj["usage"]
                            if not text_chunks:
                                fallback_text = _extract_text_from_response_obj(robj)
                        elif et == "response.created":
                            robj = ev.get("response") or {}
                            if robj.get("model") and not upstream_model:
                                upstream_model = str(robj["model"])
                        elif et == "error" or et == "response.failed":
                            err_obj = ev.get("error") or (ev.get("response") or {}).get("error") or ev
                            raise APIError(500, json.dumps(err_obj, ensure_ascii=False))
                    else:
                        if ev.get("model") and not upstream_model:
                            upstream_model = str(ev["model"])
                        if ev.get("usage"):
                            usage = ev["usage"]
                        choices = ev.get("choices") or []
                        if choices:
                            delta = (choices[0].get("delta") or {}).get("content") or ""
                            if delta:
                                if first_tok_ms is None:
                                    first_tok_ms = (time.perf_counter() - t0) * 1000.0
                                text_chunks.append(delta)

            dur_ms = (time.perf_counter() - t0) * 1000.0
            full_text = "".join(text_chunks) if text_chunks else fallback_text
            return _pack_telemetry(full_text, usage, upstream_model, dur_ms, first_tok_ms)

        except urllib.error.HTTPError as e:
            body = ""
            try:
                body = e.read().decode("utf-8", errors="replace")
            except Exception:
                pass
            bl = body.lower()
            # Auto-adapt known ChatGPT OAuth Responses quirks without wasting retries
            if e.code == 400 and include_max and ("max_output_tokens" in bl or "max_completion_tokens" in bl):
                include_max = False
                if quirks is not None:
                    quirks["include_max"] = False
                continue
            if e.code == 400 and not force_inst and "instructions" in bl:
                force_inst = True
                if quirks is not None:
                    quirks["force_inst"] = True
                continue
            raise APIError(e.code, body) from e


def _pack_telemetry(
    text: str,
    usage: Dict[str, Any],
    upstream_model: str,
    dur_ms: float,
    first_tok_ms: Optional[float],
) -> Dict[str, Any]:
    inp = usage.get("input_tokens")
    if inp is None:
        inp = usage.get("prompt_tokens")
    out = usage.get("output_tokens")
    if out is None:
        out = usage.get("completion_tokens")
    reas = None
    od = usage.get("output_tokens_details") or usage.get("completion_tokens_details") or {}
    if isinstance(od, dict) and "reasoning_tokens" in od:
        reas = int(od["reasoning_tokens"])
    tps = None
    if out and first_tok_ms is not None and (dur_ms - first_tok_ms) > 200.0:
        vis_tok = max(0, int(out) - (reas or 0))
        if vis_tok >= 20:
            tps = round(float(vis_tok) * 1000.0 / (dur_ms - first_tok_ms), 2)
    return {
        "text": text,
        "input_tokens": int(inp) if inp is not None else None,
        "output_tokens": int(out) if out is not None else None,
        "reasoning_tokens": reas,
        "duration_ms": round(dur_ms, 1),
        "first_token_ms": round(first_tok_ms, 1) if first_tok_ms is not None else None,
        "tps": tps,
        "upstream_response_model": upstream_model,
    }


def probe_models_and_efforts(
    *,
    base_url: str,
    api_key: str,
    models: Sequence[str],
    efforts: Sequence[str] = ("low", "medium", "high", "xhigh", "max"),
    api_mode: str = "responses",
    timeout_sec: float = 30.0,
    concurrency: int = 5,
    verbose: bool = True,
) -> Dict[str, Dict[str, Any]]:
    """
    Fast parallel live pre-flight check: discovers which models and reasoning efforts
    are currently accepted by the target endpoint before launching calibration.
    """
    def _probe_one_model(m: str) -> Tuple[str, Dict[str, Any]]:
        supported: List[str] = []
        errors: Dict[str, str] = {}
        upstream_seen = ""
        first_eff = "medium" if "medium" in efforts else efforts[0]
        try:
            r = stream_one_request(
                base_url=base_url,
                api_key=api_key,
                model=m,
                user_prompt="Reply with the single word OK.",
                system_prompt="Be brief.",
                effort=first_eff,
                max_output_tokens=64,
                api_mode=api_mode,
                timeout_sec=timeout_sec,
            )
            supported.append(first_eff)
            upstream_seen = r.get("upstream_response_model") or ""
        except Exception as e:
            errors[first_eff] = str(e)[:180]
            msg = str(e).lower()
            if any(k in msg for k in ("not found", "does not exist", "unsupported model", "not supported", "404", "403")):
                if verbose:
                    print(f"  [PROBE] {m:16s} -> DEAD ({errors[first_eff][:80]})", flush=True)
                return m, {"live": False, "supported_efforts": [], "upstream_model": "", "errors": errors}

        for e in efforts:
            if e == first_eff:
                continue
            try:
                r = stream_one_request(
                    base_url=base_url,
                    api_key=api_key,
                    model=m,
                    user_prompt="Reply with the single word OK.",
                    system_prompt="Be brief.",
                    effort=e,
                    max_output_tokens=64,
                    api_mode=api_mode,
                    timeout_sec=timeout_sec,
                )
                supported.append(e)
                if not upstream_seen:
                    upstream_seen = r.get("upstream_response_model") or ""
            except Exception as exc:
                errors[e] = str(exc)[:180]

        ordered_sup = [e for e in efforts if e in supported]
        if verbose:
            print(f"  [PROBE] {m:16s} -> live={bool(ordered_sup)} efforts={ordered_sup} upstream={upstream_seen}", flush=True)
        return m, {
            "live": len(ordered_sup) > 0,
            "supported_efforts": ordered_sup,
            "upstream_model": upstream_seen,
            "errors": errors,
        }

    results: Dict[str, Dict[str, Any]] = {}
    with ThreadPoolExecutor(max_workers=max(1, min(concurrency, len(models)))) as pool:
        futs = [pool.submit(_probe_one_model, m) for m in models]
        for fut in as_completed(futs):
            m, info = fut.result()
            results[m] = info
    return {m: results[m] for m in models if m in results}


def load_completed_keys(output_jsonl: str) -> Set[str]:
    done: Set[str] = set()
    if not os.path.exists(output_jsonl):
        return done
    with open(output_jsonl, "r", encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            try:
                obj = json.loads(line)
            except json.JSONDecodeError:
                continue
            if obj.get("status") == "ok" and obj.get("text"):
                k = f"{obj.get('model')}|{obj.get('prompt_id')}|{obj.get('effort')}|{obj.get('client_shell')}"
                done.add(k)
    return done


def run_orthogonal_collection(
    *,
    base_url: str,
    api_key: str,
    models: Sequence[str],
    output_jsonl: str,
    design: str = "orthogonal90",
    efforts: Sequence[str] = ("low", "medium", "high", "xhigh", "max"),
    model_efforts: Optional[Dict[str, Sequence[str]]] = None,
    shells: Sequence[str] = ("bare_api", "chat_assistant", "agent_codex"),
    langs: Sequence[str] = ("zh", "en"),
    api_mode: str = "responses",
    concurrency: int = 4,
    delay_ms: int = 200,
    max_retries: int = 2,
    timeout_sec: float = 240.0,
    account_tag: str = "",
    progress_cb: Optional[Callable[[int, int, SampleRecord], None]] = None,
) -> Dict[str, Any]:
    """
    Execute a resumable orthogonal calibration run and append canonical SampleRecords to `output_jsonl`.
    """
    os.makedirs(os.path.dirname(os.path.abspath(output_jsonl)), exist_ok=True)
    completed = load_completed_keys(output_jsonl)

    per_model_tasks: List[List[CalibrationTask]] = []
    for m in models:
        m_effs = list(model_efforts[m]) if (model_efforts and m in model_efforts) else list(efforts)
        per_model_tasks.append(
            build_calibration_plan([m], design=design, efforts=m_effs, shells=shells, langs=langs)
        )
    # Interleave models round-robin for smoother upstream load & balanced partial checkpoints
    all_tasks: List[CalibrationTask] = []
    max_len = max((len(lst) for lst in per_model_tasks), default=0)
    for i in range(max_len):
        for lst in per_model_tasks:
            if i < len(lst):
                all_tasks.append(lst[i])

    pending = [t for t in all_tasks if t.cell_key not in completed]
    total_planned = len(all_tasks)
    skipped = total_planned - len(pending)

    write_lock = threading.Lock()
    quirks: Dict[str, bool] = {"include_max": True, "force_inst": False}
    stats = {"planned": total_planned, "skipped_cached": skipped, "ok": 0, "failed": 0}

    def _run_one(task: CalibrationTask) -> SampleRecord:
        sys_prompt = CLIENT_SHELL_PROMPTS.get(task.client_shell)
        last_err = ""
        for attempt in range(max_retries + 1):
            if delay_ms > 0:
                time.sleep(delay_ms / 1000.0)
            try:
                res = stream_one_request(
                    base_url=base_url,
                    api_key=api_key,
                    model=task.model,
                    user_prompt=task.prompt.user_prompt,
                    system_prompt=sys_prompt,
                    effort=task.effort,
                    max_output_tokens=task.prompt.max_output_tokens,
                    api_mode=api_mode,
                    timeout_sec=timeout_sec,
                    quirks=quirks,
                )
                txt = (res.get("text") or "").strip()
                if len(txt) < 20:
                    raise APIError(500, f"Empty/short response ({len(txt)} chars)")
                return SampleRecord(
                    model=task.model,
                    text=txt,
                    effort=task.effort,
                    complexity=task.prompt.complexity,
                    client_shell=task.client_shell,
                    client_version=f"calib-{api_mode}",
                    lang=task.prompt.lang,
                    prompt_id=task.prompt.prompt_id,
                    session_id=f"calib-{task.model}-{task.prompt.prompt_id}",
                    account_id=account_tag,
                    input_tokens=res.get("input_tokens"),
                    output_tokens=res.get("output_tokens"),
                    reasoning_tokens=res.get("reasoning_tokens"),
                    duration_ms=res.get("duration_ms"),
                    first_token_ms=res.get("first_token_ms"),
                    tps=res.get("tps"),
                    upstream_response_model=res.get("upstream_response_model") or "",
                    status="ok",
                    timestamp=datetime.now(timezone.utc).isoformat(),
                )
            except APIError as e:
                last_err = str(e)
                # Don't retry hard 400/404 validation errors
                if e.status_code in (400, 401, 403, 404):
                    break
                time.sleep(min(2.0 ** (attempt + 1), 15.0))
            except Exception as e:
                last_err = str(e)
                time.sleep(min(2.0 ** (attempt + 1), 15.0))

        return SampleRecord(
            model=task.model,
            text="",
            effort=task.effort,
            complexity=task.prompt.complexity,
            client_shell=task.client_shell,
            client_version=f"calib-{api_mode}",
            lang=task.prompt.lang,
            prompt_id=task.prompt.prompt_id,
            session_id=f"calib-{task.model}-{task.prompt.prompt_id}",
            account_id=account_tag,
            status="error",
            error=last_err[:300],
            timestamp=datetime.now(timezone.utc).isoformat(),
        )

    done_count = skipped
    with ThreadPoolExecutor(max_workers=max(1, concurrency)) as pool:
        futs = {pool.submit(_run_one, t): t for t in pending}
        for fut in as_completed(futs):
            rec = fut.result()
            with write_lock:
                with open(output_jsonl, "a", encoding="utf-8") as f:
                    f.write(json.dumps(rec.to_dict(), ensure_ascii=False) + "\n")
                if rec.status == "ok":
                    stats["ok"] += 1
                else:
                    stats["failed"] += 1
                done_count += 1
                if progress_cb:
                    progress_cb(done_count, total_planned, rec)

    return stats
