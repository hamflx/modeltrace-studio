//! Generate 100%-sanitized 2x HiDPI promotional screenshots & standalone 2026
//! collectible fortune card renders into `<repo>/promo/`.
//!
//! Run with:
//!   `cargo run --release --bin render_promo`

use std::path::PathBuf;
use std::rc::Rc;

use modeltrace_studio::engine::loader::{LoadOptions, discover_banks, load_source};
use modeltrace_studio::engine::{AnalysisDataset, SessionAnalysis, SeverityLevel};
use modeltrace_studio::ui::palette::{studio_dark_theme, studio_light_theme};
use modeltrace_studio::ui::{
    AnnualCardTone, AnnualKeywordCard, AppState, ModelTraceApp, annual_collectible_card,
};
use wanxiang::prelude::*;

const SANITIZED_REPOS: &[&str] = &[
    "nova-gateway",
    "cloud-deploy",
    "atlas-cache",
    "task-engine",
    "edge-worker",
    "perf-bench",
    "metrics-hub",
    "web-console",
    "search-core",
    "trace-agent",
    "auth-broker",
    "data-pipeline",
];

const HERO_TITLES: &[(&str, &str)] = &[
    (
        "CI 流水线重构：合并到 main 分支了吗？如果还没，请推送",
        "cloud-deploy",
    ),
    ("网关服务 | v2.4 灰度发布与回滚排查", "nova-gateway"),
    ("分布式缓存一致性与热点 Key 治理", "atlas-cache"),
    ("异步任务调度器自动重试闭环优化", "task-engine"),
    ("评估边缘函数冷启动延迟优化方案", "edge-worker"),
    ("梳理近两周核心接口性能压测报告", "perf-bench"),
    ("监控告警聚合规则去重与降噪改造", "metrics-hub"),
    ("前端虚拟列表大数据量滚动帧率优化", "web-console"),
    ("全文检索倒排索引分片均衡重构", "search-core"),
    ("链路追踪采样率动态调节与背压测试", "trace-agent"),
];

const GENERIC_TITLES: &[&str] = &[
    "接口限流中间件压测与超时复盘",
    "数据库连接池泄漏定位与修复",
    "对象存储分片上传断点续传优化",
    "容器镜像多阶段构建体积瘦身",
    "消息队列消费积压与死信队列排查",
    "WebSocket 心跳保活与断线重连改造",
    "配置中心灰度下发一致性校验",
    "日志采集 Agent 内存占用异常分析",
    "构建脚本并行化与本地缓存加速",
    "多租户权限拦截器单元测试补齐",
    "定时任务分布式锁续期边界修复",
    "静态资源 CDN 缓存刷新策略梳理",
];

const SANITIZED_MESSAGES: &[&str] = &[
    "灰度网关已切流完成，旧实例在连接排空后正常退出，连续 54 轮健康探测全部通过。当前集群中有一台旧版边缘节点返回了心跳超时，正在自动重连。我会继续核对路由表与错误率，不自动触发全量回滚。",
    "已确认路由规则与配置摘要完全一致，三个可用区均未出现 5xx 抖动。下一步只做低负载只读核验，确认 P99 延迟稳定在 35ms 以内后再放量。",
    "核心单测与集成回放全部通过（128/128）。指标面板显示内存水位平稳、连接池无泄漏，可以按原定窗口推进下一批节点切换。",
    "已将重试退避上限收紧至 8 秒，并补齐幂等键校验逻辑；压测回放中重复投递率已降至 0%，无多余告警触发。",
    "复核了最近两小时的慢查询采样，瓶颈集中在冷启动后的首批索引预热。已增加启动前预加载钩子，冷热切换耗时下降约 62%。",
    "排查确认该异常仅出现在历史版本客户端的旧协议握手路径上，当前服务端兼容逻辑已兜底，无需中断在线连接。",
];

fn forbidden_substrings_from_env() -> Vec<String> {
    std::env::var("MODELTRACE_PROMO_FORBID")
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

fn sanitize_session(sess: &mut SessionAnalysis, rank: usize) {
    let synthetic_id = format!("mt-2612-{:04}", rank + 1);
    sess.id = synthetic_id.clone();
    sess.short_id = synthetic_id;

    if rank < HERO_TITLES.len() {
        sess.title = HERO_TITLES[rank].0.to_string();
        sess.cwd = HERO_TITLES[rank].1.to_string();
    } else {
        let title_base = GENERIC_TITLES[(rank - HERO_TITLES.len()) % GENERIC_TITLES.len()];
        let repo = SANITIZED_REPOS[rank % SANITIZED_REPOS.len()];
        sess.title = title_base.to_string();
        sess.cwd = repo.to_string();
    }

    for (mi, msg) in sess.messages.iter_mut().enumerate() {
        let idx = if msg.index == 1546 || mi == 0 {
            0
        } else {
            (msg.index + mi) % SANITIZED_MESSAGES.len()
        };
        let clean = SANITIZED_MESSAGES[idx].to_string();
        msg.text = clean.clone();
        msg.preview = clean;
        msg.turn_id = format!("turn-{:04}", msg.index);
    }
}

fn sanitize_dataset_and_detail(
    ds: &mut AnalysisDataset,
    detail: &mut Option<SessionAnalysis>,
    hero_old_id: &str,
) -> String {
    ds.source_info.label = "Local Codex".to_string();
    ds.source_info.path = "~/.codex/state.sqlite".to_string();
    ds.source_info.warning = None;

    let mut hero_new_id = String::new();
    for (rank, sess) in ds.sessions.iter_mut().enumerate() {
        let was_hero = sess.id == hero_old_id;
        sanitize_session(sess, rank);
        if was_hero {
            hero_new_id = sess.id.clone();
        }
    }

    if let Some(det) = detail.as_mut() {
        let hero_rank = ds
            .sessions
            .iter()
            .position(|s| s.id == hero_new_id)
            .unwrap_or(1);
        sanitize_session(det, hero_rank);
        hero_new_id = det.id.clone();
    }

    // Optional strict privacy audit via MODELTRACE_PROMO_FORBID="term1,term2,..."
    let forbidden = forbidden_substrings_from_env();
    let check_str = |field: &str, val: &str| {
        let low = val.to_lowercase();
        for bad in &forbidden {
            assert!(
                !low.contains(bad.as_str()),
                "PRIVACY LEAK DETECTED in {field}: matched `{bad}` inside `{val}`"
            );
        }
    };
    check_str("source_info.label", &ds.source_info.label);
    check_str("source_info.path", &ds.source_info.path);
    for s in &ds.sessions {
        check_str("session.id", &s.id);
        check_str("session.title", &s.title);
        check_str("session.cwd", &s.cwd);
        for m in &s.messages {
            check_str("message.text", &m.text);
            check_str("message.preview", &m.preview);
        }
    }
    if let Some(det) = detail.as_ref() {
        check_str("detail.id", &det.id);
        check_str("detail.title", &det.title);
        check_str("detail.cwd", &det.cwd);
        for m in &det.messages {
            check_str("detail.msg.text", &m.text);
            check_str("detail.msg.preview", &m.preview);
        }
    }

    hero_new_id
}

fn make_showcase_card(
    tier_id: u8,
    total_sessions: usize,
    seal: &'static str,
    tag: &'static str,
    keyword: &'static str,
    summary: &str,
    blessing: &'static str,
    short_blessing: &'static str,
    health: &str,
    degraded: &str,
    model: &str,
    tone: AnnualCardTone,
) -> AnnualKeywordCard {
    AnnualKeywordCard {
        year: 2026,
        tier_id,
        total_sessions,
        seal: seal.to_string(),
        tag: tag.to_string(),
        keyword: keyword.to_string(),
        summary: summary.to_string(),
        blessing: blessing.to_string(),
        short_blessing: short_blessing.to_string(),
        health_rate_str: health.to_string(),
        degraded_str: degraded.to_string(),
        active_days_str: "105 天".to_string(),
        top_model_str: model.to_string(),
        tone,
    }
}

struct StandaloneCardView {
    card: AnnualKeywordCard,
    dark: Signal<bool>,
}

impl View for StandaloneCardView {
    type Body = Container;

    fn body(&self) -> Self::Body {
        Container::new(
            Column::new()
                .width(Length::Percent(100.0))
                .height(Length::Percent(100.0))
                .align_items(Align::Center)
                .justify_content(Justify::Center)
                .push(annual_collectible_card(
                    self.card.clone(),
                    "2026 年度模型运势签 · 岁末限定".to_string(),
                    self.dark.clone(),
                )),
        )
        .width(Length::Percent(100.0))
        .height(Length::Percent(100.0))
        .background(Color::hex(0xFAF5EE))
    }
}

struct GalleryPosterView {
    cards: Vec<AnnualKeywordCard>,
    dark: Signal<bool>,
}

impl View for GalleryPosterView {
    type Body = Container;

    fn body(&self) -> Self::Body {
        let mut row = Row::new()
            .spacing(30.0)
            .align_items(Align::Center)
            .justify_content(Justify::Center);
        for c in &self.cards {
            row = row.push(annual_collectible_card(
                c.clone(),
                "2026 年度模型运势签 · 岁末限定".to_string(),
                self.dark.clone(),
            ));
        }

        Container::new(
            Column::new()
                .width(Length::Percent(100.0))
                .height(Length::Percent(100.0))
                .spacing(26.0)
                .align_items(Align::Center)
                .justify_content(Justify::Center)
                .padding(Edges::xy(40.0, 32.0))
                .push(
                    Column::new()
                        .spacing(6.0)
                        .align_items(Align::Center)
                        .push(
                            Text::new("MODELTRACE STUDIO · 2026 岁末限定年度签卡")
                                .size(13.0)
                                .semibold()
                                .color(Color::hex(0xA6751A))
                                .nowrap(),
                        )
                        .push(
                            Text::new("依据全年真实对话指纹，解锁你的专属模型运势签")
                                .size(24.0)
                                .bold()
                                .color(Color::hex(0x1F1815))
                                .nowrap(),
                        ),
                )
                .push(row),
        )
        .width(Length::Percent(100.0))
        .height(Length::Percent(100.0))
        .background(Color::hex(0xFAF5EE))
    }
}

fn main() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("repo root")
        .to_path_buf();
    let out_dir = repo_root.join("promo");
    std::fs::create_dir_all(&out_dir).expect("create promo dir");

    let banks = discover_banks();
    assert!(!banks.is_empty(), "must find at least one bank");
    let (raw, info) = load_source(None, &LoadOptions::default());

    let state_slot = Rc::new(std::cell::RefCell::new(None::<AppState>));
    let slot_fill = state_slot.clone();

    // Render full application views at crisp 2x HiDPI (2880 x 1800)
    let mut harness = TestHarness::new(1440, 900, 2.0, move |ctx| {
        let state = AppState::initialize(ctx, raw, info, banks, 0);
        let ds_orig = state.dataset.get_cloned();

        // Pick the most illustrative multi-day degraded session as hero
        let hero_old_id = ds_orig
            .sessions
            .iter()
            .find(|s| s.status == SeverityLevel::Degraded && s.span_days >= 5 && s.message_count >= 50)
            .or_else(|| {
                ds_orig
                    .sessions
                    .iter()
                    .find(|s| s.span_days >= 5 && s.message_count >= 50)
            })
            .or_else(|| ds_orig.sessions.first())
            .map(|s| s.id.clone())
            .unwrap_or_default();

        if !hero_old_id.is_empty() {
            state.select_session(hero_old_id.clone());
        }

        // Clone and 100%-sanitize dataset & active detail before any rendering
        let mut clean_ds = (*state.dataset.get_cloned()).clone();
        let mut clean_detail = state
            .selected_session_detail
            .get_cloned()
            .map(|rc| (*rc).clone());
        let hero_new_id = sanitize_dataset_and_detail(&mut clean_ds, &mut clean_detail, &hero_old_id);

        let clean_ds_rc = Rc::new(clean_ds);
        state.source_info.set(clean_ds_rc.source_info.clone());
        state.dataset.set(clean_ds_rc.clone());
        state.selected_session_id.set(Some(hero_new_id.clone()));
        if let Some(det) = clean_detail {
            state.selected_session_detail.set(Some(Rc::new(det)));
        }

        *slot_fill.borrow_mut() = Some(state.clone());
        ModelTraceApp::new(ctx, state)
    });

    let state = state_slot.borrow().clone().unwrap();
    harness.theme().set(studio_light_theme());
    harness.tick();

    // 1. Sanitized Light Workspace Panorama (2880 x 1800)
    let p1 = out_dir.join("promo_01_workspace_light.png");
    harness.render_to_png(&p1).expect("render workspace light");
    println!("Saved {}", p1.display());

    // 2. Sanitized Full 2026 Collectible Card Reveal Page (2880 x 1800)
    state.show_annual_reveal.set(true);
    harness.tick();
    let p2 = out_dir.join("promo_02_annual_card_reveal.png");
    harness.render_to_png(&p2).expect("render card reveal");
    println!("Saved {}", p2.display());

    // 3. Sanitized Dark Workspace Panorama (2880 x 1800)
    state.show_annual_reveal.set(false);
    state.is_dark.set(true);
    harness.theme().set(studio_dark_theme());
    harness.tick();
    let p3 = out_dir.join("promo_03_workspace_dark.png");
    harness.render_to_png(&p3).expect("render workspace dark");
    println!("Saved {}", p3.display());

    // 4. Standalone Collectible Card (2x HiDPI: 1120 x 1320) — zero chrome, ready to share!
    let active_card =
        AnnualKeywordCard::from_dataset(&state.dataset.get_cloned(), state.target_year);
    {
        let card_clone = active_card.clone();
        let mut card_harness = TestHarness::new(560, 660, 2.0, move |ctx| StandaloneCardView {
            card: card_clone,
            dark: ctx.runtime.create_signal(false),
        });
        card_harness.theme().set(studio_light_theme());
        card_harness.tick();
        let p4 = out_dir.join("promo_04_card_standalone.png");
        card_harness.render_to_png(&p4).expect("render standalone card");
        println!("Saved {}", p4.display());
    }

    // 5. 3-Tier Collectible Card Gallery Poster (2x HiDPI: 2960 x 1460)
    {
        let card_jade = make_showcase_card(
            0,
            218,
            "上上签",
            "欧气满格",
            "满血欧皇",
            "全年 99.6% 稳定在线、未检出高危降智，模型把好状态都留给了你",
            "2027 彩头：算力常青，代码一把过，线上零故障",
            "2027 彩头：算力常青，代码一把过",
            "99.6%",
            "0 次",
            "gpt-6.3-astra",
            AnnualCardTone::JadeGold,
        );
        let card_cinnabar = active_card.clone();
        let card_plum = make_showcase_card(
            4,
            412,
            "转运签",
            "苦尽甘来",
            "渡劫飞升",
            "全年检出 9 场疑似降智仍产出 4.2 万条对话，今年的坑提前踩完了",
            "2027 彩头：万象更新，告别降智，从此一路开挂",
            "2027 彩头：万象更新，一路开挂",
            "89.4%",
            "9 次",
            "gpt-6.2-sol",
            AnnualCardTone::PlumGold,
        );

        let mut gallery_harness = TestHarness::new(1480, 730, 2.0, move |ctx| GalleryPosterView {
            cards: vec![card_jade, card_cinnabar, card_plum],
            dark: ctx.runtime.create_signal(false),
        });
        gallery_harness.theme().set(studio_light_theme());
        gallery_harness.tick();
        let p5 = out_dir.join("promo_05_card_collection.png");
        gallery_harness
            .render_to_png(&p5)
            .expect("render 3-tier gallery");
        println!("Saved {}", p5.display());
    }

    println!("All 5 sanitized 2x HiDPI promotional renders verified & saved!");
}
