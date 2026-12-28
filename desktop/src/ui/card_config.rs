//! OTA-updatable 2026 Annual Keyword Card configuration with embedded built-in
//! fallback, local disk caching, strict schema validation, and non-blocking
//! hard-timeout network fetching.
//!
//! Resolution order:
//! 1. Built-in default JSON (`config/annual-card-config.json`, compiled into the binary)
//! 2. Local cache file (`annual-card-config.json` in user cache dir) if valid and
//!    `config_version >= builtin.config_version`
//! 3. Background OTA fetch from GitHub Raw / jsDelivr CDN (or `MODELTRACE_CARD_CONFIG_URL`)
//!    with a strict 3-second total timeout. On failure/timeout, silently retains the
//!    cached/built-in config and never blocks UI startup.

use std::io::Read;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::annual_card::AnnualCardTone;

pub const BUILTIN_CARD_CONFIG_JSON: &str =
    include_str!("../../../config/annual-card-config.json");

pub const DEFAULT_OTA_URLS: &[&str] = &[
    "https://raw.githubusercontent.com/hamflx/modeltrace-studio/main/config/annual-card-config.json",
    "https://cdn.jsdelivr.net/gh/hamflx/modeltrace-studio@main/config/annual-card-config.json",
];

pub const OTA_CONNECT_TIMEOUT: Duration = Duration::from_millis(1500);
pub const OTA_REQUEST_TIMEOUT: Duration = Duration::from_millis(2500);
pub const OTA_TOTAL_TIMEOUT: Duration = Duration::from_millis(3000);
const MAX_OTA_BODY_BYTES: u64 = 64 * 1024;
const MAX_TEXT_CHARS: usize = 180;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnnualCardConfig {
    pub schema_version: u32,
    pub config_version: u32,
    #[serde(default)]
    pub updated_at: String,
    pub empty_tier: EmptyTierConfig,
    pub tiers: Vec<AnnualTierRule>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EmptyTierConfig {
    pub id: u8,
    pub seal: String,
    pub tag: String,
    pub keyword: String,
    pub summary_template: String,
    pub blessing: String,
    pub short_blessing: String,
    pub tone: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnnualTierRule {
    pub id: u8,
    #[serde(default)]
    pub min_degraded: Option<usize>,
    #[serde(default)]
    pub max_degraded: Option<usize>,
    #[serde(default)]
    pub min_warning: Option<usize>,
    #[serde(default)]
    pub max_warning: Option<usize>,
    #[serde(default)]
    pub min_degraded_rate: Option<f64>,
    #[serde(default)]
    pub max_degraded_rate: Option<f64>,
    #[serde(default)]
    pub min_health_rate: Option<f64>,
    #[serde(default)]
    pub max_health_rate: Option<f64>,
    pub seal: String,
    pub tag: String,
    pub keyword: String,
    pub summary_template: String,
    pub blessing: String,
    pub short_blessing: String,
    pub tone: String,
}

impl AnnualTierRule {
    pub fn matches(
        &self,
        degraded: usize,
        warning: usize,
        degraded_rate: f64,
        health_rate_pct: f64,
    ) -> bool {
        if let Some(v) = self.min_degraded {
            if degraded < v {
                return false;
            }
        }
        if let Some(v) = self.max_degraded {
            if degraded > v {
                return false;
            }
        }
        if let Some(v) = self.min_warning {
            if warning < v {
                return false;
            }
        }
        if let Some(v) = self.max_warning {
            if warning > v {
                return false;
            }
        }
        if let Some(v) = self.min_degraded_rate {
            if degraded_rate < v {
                return false;
            }
        }
        if let Some(v) = self.max_degraded_rate {
            if degraded_rate >= v {
                return false;
            }
        }
        if let Some(v) = self.min_health_rate {
            if health_rate_pct < v {
                return false;
            }
        }
        if let Some(v) = self.max_health_rate {
            if health_rate_pct > v {
                return false;
            }
        }
        true
    }
}

pub fn parse_tone(name: &str) -> Option<AnnualCardTone> {
    match name.trim().to_ascii_lowercase().as_str() {
        "jade_gold" | "jadegold" => Some(AnnualCardTone::JadeGold),
        "warm_gold" | "warmgold" => Some(AnnualCardTone::WarmGold),
        "cinnabar_gold" | "cinnabargold" => Some(AnnualCardTone::CinnabarGold),
        "amber_gold" | "ambergold" => Some(AnnualCardTone::AmberGold),
        "plum_gold" | "plumgold" => Some(AnnualCardTone::PlumGold),
        "muted_gold" | "mutedgold" => Some(AnnualCardTone::MutedGold),
        _ => None,
    }
}

fn validate_nonempty_bounded(field: &str, s: &str) -> Result<(), String> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Err(format!("card config field `{field}` must not be empty"));
    }
    if trimmed.chars().count() > MAX_TEXT_CHARS {
        return Err(format!(
            "card config field `{field}` exceeds {MAX_TEXT_CHARS} chars"
        ));
    }
    Ok(())
}

impl AnnualCardConfig {
    /// Embedded built-in default configuration (infallible offline guarantee).
    pub fn builtin() -> Self {
        Self::parse_and_validate(BUILTIN_CARD_CONFIG_JSON)
            .expect("built-in annual-card-config.json must be valid")
    }

    /// Parse and strictly validate untrusted JSON before accepting an OTA or cached update.
    pub fn parse_and_validate(raw: &str) -> Result<Self, String> {
        if raw.len() as u64 > MAX_OTA_BODY_BYTES {
            return Err("card config exceeds 64 KiB limit".to_string());
        }
        let cfg: Self = serde_json::from_str(raw)
            .map_err(|e| format!("invalid annual card config JSON: {e}"))?;
        if cfg.schema_version != 1 {
            return Err(format!(
                "unsupported annual card config schema_version {}",
                cfg.schema_version
            ));
        }
        if cfg.tiers.is_empty() || cfg.tiers.len() > 16 {
            return Err("annual card config must define 1..=16 tiers".to_string());
        }

        validate_nonempty_bounded("empty_tier.seal", &cfg.empty_tier.seal)?;
        validate_nonempty_bounded("empty_tier.tag", &cfg.empty_tier.tag)?;
        validate_nonempty_bounded("empty_tier.keyword", &cfg.empty_tier.keyword)?;
        validate_nonempty_bounded(
            "empty_tier.summary_template",
            &cfg.empty_tier.summary_template,
        )?;
        validate_nonempty_bounded("empty_tier.blessing", &cfg.empty_tier.blessing)?;
        validate_nonempty_bounded("empty_tier.short_blessing", &cfg.empty_tier.short_blessing)?;
        if parse_tone(&cfg.empty_tier.tone).is_none() {
            return Err(format!("unknown empty_tier tone `{}`", cfg.empty_tier.tone));
        }

        for (i, t) in cfg.tiers.iter().enumerate() {
            validate_nonempty_bounded(&format!("tiers[{i}].seal"), &t.seal)?;
            validate_nonempty_bounded(&format!("tiers[{i}].tag"), &t.tag)?;
            validate_nonempty_bounded(&format!("tiers[{i}].keyword"), &t.keyword)?;
            validate_nonempty_bounded(
                &format!("tiers[{i}].summary_template"),
                &t.summary_template,
            )?;
            validate_nonempty_bounded(&format!("tiers[{i}].blessing"), &t.blessing)?;
            validate_nonempty_bounded(&format!("tiers[{i}].short_blessing"), &t.short_blessing)?;
            if parse_tone(&t.tone).is_none() {
                return Err(format!("unknown tiers[{i}] tone `{}`", t.tone));
            }
        }
        Ok(cfg)
    }

    /// Instant (< 1ms) initial load: uses local OTA cache if valid and at least as fresh
    /// as the built-in config; otherwise returns the embedded built-in default.
    pub fn load_initial() -> Self {
        let builtin = Self::builtin();
        if std::env::var("MODELTRACE_DISABLE_OTA").ok().as_deref() == Some("1") {
            return builtin;
        }
        if let Some(cache_path) = ota_cache_path() {
            if let Ok(raw) = std::fs::read_to_string(&cache_path) {
                if let Ok(cached) = Self::parse_and_validate(&raw) {
                    if cached.config_version >= builtin.config_version {
                        return cached;
                    }
                }
            }
        }
        builtin
    }

    /// Best-effort atomic persistence of a validated OTA config to the local user cache.
    pub fn save_cache_raw(raw_json: &str) {
        let Some(path) = ota_cache_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, raw_json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

pub fn ota_cache_path() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|p| p.join("ModelTraceStudio").join("annual-card-config.json"))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(PathBuf::from).map(|p| {
            p.join("Library")
                .join("Caches")
                .join("ModelTraceStudio")
                .join("annual-card-config.json")
        })
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
            .map(|p| p.join("modeltrace-studio").join("annual-card-config.json"))
    }
}

fn fetch_single_url(
    url: &str,
    connect_timeout: Duration,
    req_timeout: Duration,
) -> Result<(AnnualCardConfig, String), String> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(connect_timeout)
        .timeout(req_timeout)
        .user_agent("ModelTrace-Studio/1.0")
        .build();
    let resp = agent
        .get(url)
        .call()
        .map_err(|e| format!("OTA HTTP error ({url}): {e}"))?;
    if resp.status() != 200 {
        return Err(format!("OTA non-200 status {}", resp.status()));
    }
    let mut body = String::new();
    resp.into_reader()
        .take(MAX_OTA_BODY_BYTES + 1)
        .read_to_string(&mut body)
        .map_err(|e| format!("OTA read failed: {e}"))?;
    let cfg = AnnualCardConfig::parse_and_validate(&body)?;
    Ok((cfg, body))
}

/// Fetch the latest OTA card config with a hard wall-clock deadline across candidate
/// endpoints. Returns `None` cleanly on timeout, offline state, or invalid payload —
/// NEVER hangs or panics.
pub fn fetch_ota_card_config_from_urls(
    urls: &[String],
    total_timeout: Duration,
) -> Option<(AnnualCardConfig, String)> {
    if urls.is_empty() || total_timeout.is_zero() {
        return None;
    }

    let connect_to = OTA_CONNECT_TIMEOUT.min(total_timeout);
    let req_to = OTA_REQUEST_TIMEOUT.min(total_timeout);
    let deadline = Instant::now() + total_timeout;
    let (tx, rx) = mpsc::channel::<(usize, Result<(AnnualCardConfig, String), String>)>();

    for (idx, url) in urls.iter().cloned().enumerate() {
        let tx_c = tx.clone();
        std::thread::spawn(move || {
            let res = fetch_single_url(&url, connect_to, req_to);
            let _ = tx_c.send((idx, res));
        });
    }
    drop(tx);

    let mut fallback: Option<(AnnualCardConfig, String)> = None;
    let mut remaining_workers = urls.len();

    while remaining_workers > 0 {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let wait = if fallback.is_some() {
            // If mirror won first, give primary at most 180ms to beat it with fresher copy.
            deadline
                .saturating_duration_since(now)
                .min(Duration::from_millis(180))
        } else {
            deadline.saturating_duration_since(now)
        };
        match rx.recv_timeout(wait) {
            Ok((idx, Ok(pair))) => {
                remaining_workers -= 1;
                if idx == 0 {
                    return Some(pair);
                }
                if fallback.is_none() {
                    fallback = Some(pair);
                }
            }
            Ok((_, Err(_))) => {
                remaining_workers -= 1;
            }
            Err(mpsc::RecvTimeoutError::Timeout) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                break;
            }
        }
    }

    fallback
}

/// Resolve OTA URLs (`MODELTRACE_CARD_CONFIG_URL` override or built-in GitHub + jsDelivr),
/// fetch with hard 3s timeout, persist cache if newer/valid, and return updated config.
pub fn fetch_ota_card_config_default() -> Option<AnnualCardConfig> {
    if std::env::var("MODELTRACE_DISABLE_OTA").ok().as_deref() == Some("1") {
        return None;
    }
    let urls: Vec<String> = match std::env::var("MODELTRACE_CARD_CONFIG_URL") {
        Ok(u) if !u.trim().is_empty() => vec![u.trim().to_string()],
        _ => DEFAULT_OTA_URLS.iter().map(|s| (*s).to_string()).collect(),
    };
    let builtin_ver = AnnualCardConfig::builtin().config_version;
    let (cfg, raw) = fetch_ota_card_config_from_urls(&urls, OTA_TOTAL_TIMEOUT)?;
    if cfg.config_version < builtin_ver {
        return None;
    }
    AnnualCardConfig::save_cache_raw(&raw);
    Some(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    #[test]
    fn builtin_config_parses_and_validates() {
        let cfg = AnnualCardConfig::builtin();
        assert_eq!(cfg.schema_version, 1);
        assert!(cfg.config_version >= 1);
        assert_eq!(cfg.tiers.len(), 5);
        assert_eq!(cfg.tiers[0].keyword, "满血欧皇");
        assert_eq!(cfg.tiers[2].keyword, "有惊无险");
    }

    #[test]
    fn invalid_ota_payloads_are_rejected_cleanly() {
        assert!(AnnualCardConfig::parse_and_validate("<html>captive portal</html>").is_err());
        assert!(AnnualCardConfig::parse_and_validate("{}").is_err());
        let bad_schema = BUILTIN_CARD_CONFIG_JSON.replace("\"schema_version\": 1", "\"schema_version\": 99");
        assert!(AnnualCardConfig::parse_and_validate(&bad_schema).is_err());
        let bad_tone = BUILTIN_CARD_CONFIG_JSON.replace("\"jade_gold\"", "\"rainbow_neon\"");
        assert!(AnnualCardConfig::parse_and_validate(&bad_tone).is_err());
    }

    #[test]
    fn ota_fetch_succeeds_from_local_http_server() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
        let addr = listener.local_addr().unwrap();
        let body = BUILTIN_CARD_CONFIG_JSON
            .replace("\"config_version\": 1", "\"config_version\": 2")
            .replace("有惊无险", "云端热更");

        let body_c = body.clone();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body_c.len(),
                    body_c
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let url = format!("http://{addr}/annual-card-config.json");
        let (cfg, _) = fetch_ota_card_config_from_urls(&[url], Duration::from_secs(2))
            .expect("OTA fetch from local mock server should succeed");
        assert_eq!(cfg.config_version, 2);
        assert_eq!(cfg.tiers[2].keyword, "云端热更");
    }

    #[test]
    fn ota_fetch_respects_hard_timeout_without_hanging() {
        // Mock server that accepts the TCP connection and intentionally stalls for 5s
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind stalling server");
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((_stream, _)) = listener.accept() {
                std::thread::sleep(Duration::from_secs(5));
            }
        });

        let url = format!("http://{addr}/stalling.json");
        let t0 = Instant::now();
        let res = fetch_ota_card_config_from_urls(&[url], Duration::from_millis(350));
        let elapsed = t0.elapsed();
        assert!(res.is_none(), "stalling server must cleanly time out to None");
        assert!(
            elapsed < Duration::from_millis(1200),
            "OTA fetch took {:?}, must not hang past hard timeout",
            elapsed
        );
    }
}
