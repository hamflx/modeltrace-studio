#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use modeltrace_studio::engine::{SessionAnalysis, analyze_session_detail, loader::discover_banks};
use modeltrace_studio::ui::{
    AnnualCardConfig, AppState, ModelTraceApp, TimeScope, fetch_ota_card_config_default,
    palette::studio_light_theme,
    state::{LoadedBundle, load_bundle_with_progress},
};
use wanxiang::prelude::*;

const ICON_32_RGBA: &[u8] = include_bytes!("../assets/icon_32.rgba");
const ICON_64_RGBA: &[u8] = include_bytes!("../assets/icon_64.rgba");

enum StudioMsg {
    LoadProgress(String),
    CardConfigReady(Arc<AnnualCardConfig>),
    DataReady {
        bundle: Box<LoadedBundle>,
        show_reveal: bool,
    },
    DetailReady {
        req_gen: u64,
        bank_idx: usize,
        scope: TimeScope,
        sid: String,
        detail: Box<SessionAnalysis>,
    },
}

struct ModelTraceHostedApp {
    explicit_path: Option<PathBuf>,
    state: Option<AppState>,
    started_at: Instant,
}

impl HostedApp<StudioMsg> for ModelTraceHostedApp {
    type Root = ModelTraceApp;

    fn build(&mut self, ctx: &AppContext, proxy: AppProxy<StudioMsg>) -> Self::Root {
        let banks = discover_banks();
        let state = AppState::loading_placeholder(ctx, banks.clone());

        // Wire async background session-detail enrichment so clicking any session on the
        // left list NEVER blocks the UI thread (even on large .jsonl.zst / SQLite threads!).
        let st_detail = state.clone();
        let detail_proxy = proxy.clone();
        *state.on_detail_request.borrow_mut() = Some(Rc::new(move |req_gen, bank_idx, scope, sid| {
            let raw_all = st_detail.raw_sessions.get_cloned();
            let Some(raw_s) = raw_all.iter().find(|r| r.id == sid).cloned() else {
                return;
            };
            let bank_arc = st_detail.active_bank_model.borrow().clone();
            let offsets = st_detail.dataset.get_cloned().domain_offsets.clone();
            let info = st_detail.source_info.get_cloned();
            let codex_dir = if info.kind == "codex_sqlite" {
                Some(PathBuf::from(&info.path))
            } else {
                None
            };
            let px = detail_proxy.clone();
            std::thread::spawn(move || {
                let detail =
                    analyze_session_detail(&raw_s, &bank_arc, &offsets, codex_dir.as_deref());
                let _ = px.send(StudioMsg::DetailReady {
                    req_gen,
                    bank_idx,
                    scope,
                    sid,
                    detail: Box::new(detail),
                });
            });
        }));

        // Wire async background reload for the "刷新数据" button (keeps user in workspace).
        let reload_path = self.explicit_path.clone();
        let reload_banks = banks.clone();
        let reload_proxy = proxy.clone();
        let active_bank_sig = state.active_bank_idx.clone();
        *state.on_reload_request.borrow_mut() = Some(Rc::new(move |scope| {
            let p = reload_path.clone();
            let b = reload_banks.clone();
            let px = reload_proxy.clone();
            let bidx = active_bank_sig.get();
            std::thread::spawn(move || {
                let px_prog = px.clone();
                let bundle = load_bundle_with_progress(p, b, bidx, scope, move |msg| {
                    let _ = px_prog.send(StudioMsg::LoadProgress(msg));
                });
                let _ = px.send(StudioMsg::DataReady {
                    bundle: Box::new(bundle),
                    show_reveal: false,
                });
            });
        }));

        // Kick off non-blocking OTA card config refresh in parallel (hard 3s timeout;
        // falls back silently to local cache / built-in default on offline or timeout).
        let ota_proxy = proxy.clone();
        std::thread::spawn(move || {
            if let Some(cfg) = fetch_ota_card_config_default() {
                let _ = ota_proxy.send(StudioMsg::CardConfigReady(Arc::new(cfg)));
            }
        });

        // Kick off initial 2026 annual background load — Frame 1 renders the festive draw card
        // in < 100ms with live animated progress, then unveils the user's exclusive Keyword Card!
        let init_path = self.explicit_path.clone();
        let init_proxy = proxy.clone();
        std::thread::spawn(move || {
            let px_prog = init_proxy.clone();
            let bundle = load_bundle_with_progress(
                init_path,
                banks,
                0,
                TimeScope::CurrentYear,
                move |msg| {
                    let _ = px_prog.send(StudioMsg::LoadProgress(msg));
                },
            );
            let _ = init_proxy.send(StudioMsg::DataReady {
                bundle: Box::new(bundle),
                show_reveal: true,
            });
        });

        // Wake the timer immediately so the loading progress bar animates smoothly from Frame 1.
        proxy.wake();

        self.state = Some(state.clone());
        ModelTraceApp::new(ctx, state)
    }

    fn on_message(&mut self, msg: StudioMsg, host: &mut HostController<'_>) {
        match msg {
            StudioMsg::LoadProgress(text) => {
                if let Some(ref st) = self.state {
                    st.loading_message.set(text);
                    if st.is_loading.get() {
                        host.set_wakeup(Some(Instant::now() + Duration::from_millis(33)));
                    }
                }
            }
            StudioMsg::CardConfigReady(cfg) => {
                if let Some(ref st) = self.state {
                    st.card_config.set(cfg);
                }
            }
            StudioMsg::DataReady {
                bundle,
                show_reveal,
            } => {
                if let Some(ref st) = self.state {
                    st.apply_loaded_bundle(*bundle, show_reveal);
                }
                host.set_wakeup(None);
            }
            StudioMsg::DetailReady {
                req_gen,
                bank_idx,
                scope,
                sid,
                detail,
            } => {
                if let Some(ref st) = self.state {
                    st.apply_session_detail(req_gen, bank_idx, scope, sid, *detail);
                }
            }
        }
    }

    fn on_timer(&mut self, now: Instant, host: &mut HostController<'_>) {
        if let Some(ref st) = self.state {
            if st.is_loading.get() {
                let elapsed = now.saturating_duration_since(self.started_at).as_secs_f32();
                st.loading_phase.set((elapsed * 0.55) % 1.0);
                host.set_wakeup(Some(now + Duration::from_millis(33)));
            } else {
                host.set_wakeup(None);
            }
        }
    }
}

fn main() {
    let explicit_path = std::env::args().nth(1).map(PathBuf::from);
    let icon_small = WindowIcon::from_rgba(ICON_32_RGBA.to_vec(), 32, 32).ok();
    let icon_large = WindowIcon::from_rgba(ICON_64_RGBA.to_vec(), 64, 64).ok();

    let config = AppConfig {
        title: "ModelTrace Studio · 2026 年度模型指纹与降智诊断".to_string(),
        width: 1440,
        height: 900,
        theme: studio_light_theme(),
        resizable: true,
        icon: icon_small,
        taskbar_icon: icon_large,
        ..Default::default()
    };

    let hosted = ModelTraceHostedApp {
        explicit_path,
        state: None,
        started_at: Instant::now(),
    };
    let _ = run_hosted_app(config, hosted, |_proxy| {});
}
