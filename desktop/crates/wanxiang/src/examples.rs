use std::cell::Cell;
use std::rc::Rc;

use crate::component::View;
use crate::focus::FocusHandle;
use crate::platform::PlatformStyle;
use crate::property::Property;
use crate::reactive::{ReactiveRuntime, Signal};
use crate::runtime::AppContext;
use crate::scene::{GlassMaterial, GradientDirection};
use crate::style::{Align, BoxStyle, Color, Edges, Justify, Length};
use crate::theme::Theme;
use crate::widgets::{
    AcrylicPanel, AnyWidget, Badge, BadgeVariant, Button, Canvas, Checkbox, Collapsible, Column,
    Container, ContextMenu, ContextMenuItem, Divider, Dynamic, FluentCard, FluentInfoBar, ForEach,
    GlassPanel, MacPushButton, MacSwitch, Modal, ProgressBar, Row, Scaffold, ScrollView, Select,
    Slider, Spacer, SplitPane, Stack, Tabs, Text, TextInput, ToastHost, Toaster, Toggle, Tooltip,
    VirtualList, When, WindowTitleBar,
};

#[derive(Clone)]
struct TodoItem {
    id: u64,
    title: String,
    done: Signal<bool>,
}

/// Full-featured Wanxiang v0.4 Cross-Platform Studio showcasing:
/// - Adaptive [`WindowTitleBar`] switching live between macOS Tahoe Traffic Lights & Windows 11 Captions
/// - Multi-pass GPU **Liquid Glass** (Dual Kawase blur + optical refraction + chromatic dispersion + specular rim)
/// - Authentic macOS Tahoe & Windows 11 Fluent 2 native widgets (`MacPushButton`, `MacSwitch`, `FluentInfoBar`, `AcrylicPanel`, `FluentCard`)
/// - Declarative focus management (`FocusHandle`, trapped `Modal` scope + auto focus restore, `focus-visible` rings)
/// - Desktop production scale: **100,000-row `VirtualList`**, right-click **`ContextMenu`**, animated **`ToastHost`/`Toaster`**
/// - Resizable `SplitPane`, `Dynamic` 4-page routing, 2D `Canvas` charts, and `F12` Debug Profiler HUD
pub struct App {
    runtime: ReactiveRuntime,
    theme: Signal<Theme>,
    platform_idx: Signal<usize>, // 0 = LiquidGlass, 1 = macOS, 2 = Windows 11, 3 = Modern
    dark_mode: Signal<bool>,
    active_page: Signal<usize>,
    toaster: Toaster,

    // Liquid Glass lab state
    refraction: Signal<f32>,
    chromatic: Signal<f32>,
    specular: Signal<f32>,
    mac_switch_on: Signal<bool>,
    infobar_open: Signal<bool>,
    focus_demo_modal: Signal<bool>,
    modal_input_text: Signal<String>,
    modal_trigger_focus: FocusHandle,

    // Tasks state
    todos: Signal<Vec<TodoItem>>,
    draft: Signal<String>,
    filter_tab: Signal<usize>,
    confirm_clear_modal: Signal<bool>,
    next_id: Rc<Cell<u64>>,

    // Controls studio state
    count: Signal<i32>,
    controls_disabled: Signal<bool>,
    slider_value: Signal<f32>,
    step_slider_value: Signal<f32>,
    feature_enabled: Signal<bool>,
    selected_backend: Signal<usize>,
    collapsible_open: Signal<bool>,

    // VirtualList & Canvas state
    selected_virtual_row: Signal<Option<usize>>,
    chart_amplitude: Signal<f32>,
    chart_phase: Signal<f32>,
}

impl App {
    /// Construct the studio using a standalone `ReactiveRuntime` (defaults to Liquid Glass dark).
    pub fn new(rt: &ReactiveRuntime) -> Self {
        let theme = rt.create_signal(Theme::liquid_glass_dark());
        Self::build(rt.clone(), theme)
    }

    /// Construct the studio wired to the runtime's reactive [`Theme`] signal.
    pub fn from_context(ctx: &AppContext) -> Self {
        Self::build(ctx.runtime.clone(), ctx.theme.clone())
    }

    fn build(rt: ReactiveRuntime, theme: Signal<Theme>) -> Self {
        let initial = rt.untrack(|| theme.get());
        let initial_platform_idx = match initial.platform {
            PlatformStyle::LiquidGlass => 0,
            PlatformStyle::MacOS => 1,
            PlatformStyle::Windows => 2,
            PlatformStyle::Modern => 3,
        };
        let platform_idx = rt.create_signal(initial_platform_idx);
        let dark_mode = rt.create_signal(initial.is_dark);

        {
            let pidx = platform_idx.clone();
            let dark = dark_mode.clone();
            let theme_sig = theme.clone();
            rt.create_effect(move || {
                let platform = match pidx.get() {
                    0 => PlatformStyle::LiquidGlass,
                    1 => PlatformStyle::MacOS,
                    2 => PlatformStyle::Windows,
                    _ => PlatformStyle::Modern,
                };
                theme_sig.set_if_changed(Theme::for_platform(platform, dark.get()));
            });
        }

        let seed = vec![
            TodoItem {
                id: 1,
                title: "Multi-pass GPU Dual Kawase blur + Apple Liquid Glass optics shader"
                    .to_string(),
                done: rt.create_signal(true),
            },
            TodoItem {
                id: 2,
                title: "macOS Tahoe & Windows 11 Fluent 2 native controls + adaptive WindowTitleBar"
                    .to_string(),
                done: rt.create_signal(true),
            },
            TodoItem {
                id: 3,
                title: "Try Tab keyboard rings, right-click ContextMenu, 100k VirtualList, or F12 HUD"
                    .to_string(),
                done: rt.create_signal(false),
            },
        ];

        Self {
            runtime: rt.clone(),
            theme,
            platform_idx,
            dark_mode,
            active_page: rt.create_signal(0),
            toaster: Toaster::new(&rt),
            refraction: rt.create_signal(0.48),
            chromatic: rt.create_signal(1.8),
            specular: rt.create_signal(0.62),
            mac_switch_on: rt.create_signal(true),
            infobar_open: rt.create_signal(true),
            focus_demo_modal: rt.create_signal(false),
            modal_input_text: rt.create_signal(String::new()),
            modal_trigger_focus: FocusHandle::new(&rt),
            todos: rt.create_signal(seed),
            draft: rt.create_signal(String::new()),
            filter_tab: rt.create_signal(0),
            confirm_clear_modal: rt.create_signal(false),
            next_id: Rc::new(Cell::new(4)),
            count: rt.create_signal(0),
            controls_disabled: rt.create_signal(false),
            slider_value: rt.create_signal(68.0),
            step_slider_value: rt.create_signal(40.0),
            feature_enabled: rt.create_signal(true),
            selected_backend: rt.create_signal(0),
            collapsible_open: rt.create_signal(true),
            selected_virtual_row: rt.create_signal(None),
            chart_amplitude: rt.create_signal(0.75),
            chart_phase: rt.create_signal(0.4),
        }
    }
}

impl View for App {
    type Body = Scaffold;

    fn body(&self) -> Self::Body {
        let active_page = self.active_page.clone();
        let theme = self.theme.clone();
        let toaster = self.toaster.clone();

        // Titlebar reactive subtitle reflecting active platform theme
        let title_sub = Property::derived({
            let t = theme.clone();
            move || {
                let th = t.get();
                let p = match th.platform {
                    PlatformStyle::LiquidGlass => "Liquid Glass",
                    PlatformStyle::MacOS => "macOS Tahoe",
                    PlatformStyle::Windows => "Windows 11 Fluent 2",
                    PlatformStyle::Modern => "Modern",
                };
                format!("{p} · {}", if th.is_dark { "Dark" } else { "Light" })
            }
        });

        // Clones for Page 0 (Liquid Glass & Native Platforms)
        let refraction = self.refraction.clone();
        let chromatic = self.chromatic.clone();
        let specular = self.specular.clone();
        let mac_switch_on = self.mac_switch_on.clone();
        let infobar_open = self.infobar_open.clone();
        let focus_modal_btn = self.focus_demo_modal.clone();
        let modal_trigger_focus = self.modal_trigger_focus.clone();
        let toaster_p0 = toaster.clone();
        let theme_p0 = theme.clone();

        // Clones for Page 1 (Tasks)
        let rt_tasks = self.runtime.clone();
        let todos = self.todos.clone();
        let draft = self.draft.clone();
        let filter_tab = self.filter_tab.clone();
        let confirm_modal_open = self.confirm_clear_modal.clone();
        let next_id = self.next_id.clone();
        let toaster_p1 = toaster.clone();

        // Clones for Page 2 (Controls Studio)
        let count = self.count.clone();
        let controls_disabled = self.controls_disabled.clone();
        let slider_value = self.slider_value.clone();
        let step_slider_value = self.step_slider_value.clone();
        let feature_enabled = self.feature_enabled.clone();
        let selected_backend = self.selected_backend.clone();
        let collapsible_open = self.collapsible_open.clone();
        let theme_p2 = theme.clone();

        // Clones for Page 3 (Virtual 100k & Canvas)
        let selected_vrow = self.selected_virtual_row.clone();
        let chart_amplitude = self.chart_amplitude.clone();
        let chart_phase = self.chart_phase.clone();
        let toaster_p3 = toaster.clone();

        // Modal overlay clones
        let confirm_open = self.confirm_clear_modal.clone();
        let confirm_todos = self.todos.clone();
        let focus_modal_open = self.focus_demo_modal.clone();
        let focus_modal_text = self.modal_input_text.clone();
        let toaster_modal = toaster.clone();

        Scaffold::new(
            Column::new()
                .width(Length::Percent(100.0))
                .height(Length::Percent(100.0))
                .align_items(Align::Stretch)
                .push(WindowTitleBar::new("Wanxiang Studio").subtitle(title_sub))
                .push(
                    SplitPane::horizontal(
                        SidebarView {
                            active_page: self.active_page.clone(),
                            platform_idx: self.platform_idx.clone(),
                            dark_mode: self.dark_mode.clone(),
                            todos: self.todos.clone(),
                            toaster: toaster.clone(),
                        }
                        .body(),
                        Column::new()
                            .flex_grow(1.0)
                            .height(Length::Percent(100.0))
                            .align_items(Align::Stretch)
                            .push(Dynamic::new(active_page, move |&page| match page {
                                0 => AnyWidget::from_view(NativeGlassPageView {
                                    theme: theme_p0.clone(),
                                    refraction: refraction.clone(),
                                    chromatic: chromatic.clone(),
                                    specular: specular.clone(),
                                    mac_switch_on: mac_switch_on.clone(),
                                    infobar_open: infobar_open.clone(),
                                    focus_demo_modal: focus_modal_btn.clone(),
                                    modal_trigger_focus: modal_trigger_focus.clone(),
                                    toaster: toaster_p0.clone(),
                                }),
                                1 => AnyWidget::from_view(TasksPageView {
                                    runtime: rt_tasks.clone(),
                                    todos: todos.clone(),
                                    draft: draft.clone(),
                                    filter_tab: filter_tab.clone(),
                                    confirm_clear_modal: confirm_modal_open.clone(),
                                    next_id: next_id.clone(),
                                    toaster: toaster_p1.clone(),
                                }),
                                2 => AnyWidget::from_view(ControlsGalleryView {
                                    count: count.clone(),
                                    controls_disabled: controls_disabled.clone(),
                                    slider_value: slider_value.clone(),
                                    step_slider_value: step_slider_value.clone(),
                                    feature_enabled: feature_enabled.clone(),
                                    selected_backend: selected_backend.clone(),
                                    collapsible_open: collapsible_open.clone(),
                                    theme: theme_p2.clone(),
                                }),
                                _ => AnyWidget::from_view(VirtualAndCanvasPageView {
                                    selected_row: selected_vrow.clone(),
                                    amplitude: chart_amplitude.clone(),
                                    phase: chart_phase.clone(),
                                    toaster: toaster_p3.clone(),
                                }),
                            })),
                    )
                    .initial_size(252.0)
                    .min_size(200.0)
                    .max_size(360.0),
                ),
        )
        .overlay(Modal::new(
            confirm_open.clone(),
            "Clear Completed Tasks?",
            move || ConfirmClearModalBody {
                open: confirm_open.clone(),
                todos: confirm_todos.clone(),
            },
        ))
        .overlay(Modal::new(
            focus_modal_open.clone(),
            "Focus-Trapped Command Dialog",
            move || FocusDemoModalBody {
                open: focus_modal_open.clone(),
                text: focus_modal_text.clone(),
                toaster: toaster_modal.clone(),
            },
        ))
        .overlay(ToastHost::new(toaster))
    }
}

struct FocusDemoModalBody {
    open: Signal<bool>,
    text: Signal<String>,
    toaster: Toaster,
}

impl View for FocusDemoModalBody {
    type Body = Column;

    fn body(&self) -> Self::Body {
        let open_submit = self.open.clone();
        let open_btn = self.open.clone();
        let text_btn = self.text.clone();
        let toast_submit = self.toaster.clone();
        let toast_btn = self.toaster.clone();

        Column::new()
            .spacing(14.0)
            .align_items(Align::Stretch)
            .push(
                Text::new(
                    "Focus automatically moved into this input. Press Tab to see it stay trapped inside the dialog, or Escape to restore focus to the trigger button.",
                )
                .size(13.0)
                .secondary(),
            )
            .push(
                TextInput::new(self.text.clone())
                    .autofocus(true)
                    .placeholder("Type a quick command and press Enter...")
                    .on_submit(move |val| {
                        let msg = if val.trim().is_empty() {
                            "Empty command executed".to_string()
                        } else {
                            format!("Executed: {val}")
                        };
                        toast_submit.success("FocusScope Demo", msg);
                        open_submit.set(false);
                    }),
            )
            .push(
                Row::new()
                    .spacing(10.0)
                    .justify_content(Justify::End)
                    .width(Length::Percent(100.0))
                    .push(Spacer::new())
                    .push(Button::new("Run Command").primary().on_click(move || {
                        let val = text_btn.get_cloned();
                        let msg = if val.trim().is_empty() {
                            "Triggered from focus-trapped Modal".to_string()
                        } else {
                            format!("Command: {val}")
                        };
                        toast_btn.success("Command Dispatched", msg);
                        open_btn.set(false);
                    })),
            )
    }
}

struct ConfirmClearModalBody {
    open: Signal<bool>,
    todos: Signal<Vec<TodoItem>>,
}

impl View for ConfirmClearModalBody {
    type Body = Column;

    fn body(&self) -> Self::Body {
        let open_cancel = self.open.clone();
        let open_confirm = self.open.clone();
        let todos = self.todos.clone();

        let done_count = self
            .todos
            .get_cloned()
            .iter()
            .filter(|t| t.done.get())
            .count();

        Column::new()
            .spacing(16.0)
            .align_items(Align::Stretch)
            .push(
                Text::new(format!(
                    "Remove {done_count} completed task(s) from the list? Press Escape or click outside to cancel."
                ))
                .size(13.5)
                .secondary(),
            )
            .push(
                Row::new()
                    .spacing(10.0)
                    .justify_content(Justify::End)
                    .width(Length::Percent(100.0))
                    .push(Spacer::new())
                    .push(Button::new("Cancel").secondary().on_click(move || {
                        open_cancel.set(false);
                    }))
                    .push(Button::new("Clear Completed").danger().on_click(move || {
                        todos.update(|list| list.retain(|item| !item.done.get()));
                        open_confirm.set(false);
                    })),
            )
    }
}

struct SidebarView {
    active_page: Signal<usize>,
    platform_idx: Signal<usize>,
    dark_mode: Signal<bool>,
    todos: Signal<Vec<TodoItem>>,
    toaster: Toaster,
}

impl View for SidebarView {
    type Body = Container;

    fn body(&self) -> Self::Body {
        let p0 = self.active_page.clone();
        let p1 = self.active_page.clone();
        let p2 = self.active_page.clone();
        let p3 = self.active_page.clone();
        let todos_count = self.todos.map(|list| format!("{}", list.len()));
        let toaster = self.toaster.clone();

        Container::new(
            Column::new()
                .width(Length::Percent(100.0))
                .height(Length::Percent(100.0))
                .spacing(9.0)
                .align_items(Align::Stretch)
                .push(
                    Row::new()
                        .spacing(8.0)
                        .push(Text::new("Wanxiang").size(20.0).bold().nowrap())
                        .push(Badge::new("v0.5").accent()),
                )
                .push(Text::new("Liquid Glass · Native Desktop GUI").size(12.0).muted())
                .push(Divider::horizontal())
                .push(Text::new("WORKBENCH").size(11.0).semibold().muted())
                .push(
                    Button::new("Liquid Glass & Native")
                        .secondary()
                        .width(Length::Percent(100.0))
                        .on_click(move || p0.set(0)),
                )
                .push(
                    Row::new()
                        .spacing(8.0)
                        .width(Length::Percent(100.0))
                        .push(
                            Button::new("Tasks")
                                .secondary()
                                .width(Length::Px(148.0))
                                .on_click(move || p1.set(1)),
                        )
                        .push(Badge::new(todos_count).accent()),
                )
                .push(
                    Button::new("Controls Studio")
                        .secondary()
                        .width(Length::Percent(100.0))
                        .on_click(move || p2.set(2)),
                )
                .push(
                    Button::new("Virtual 100k & Canvas")
                        .secondary()
                        .width(Length::Percent(100.0))
                        .on_click(move || p3.set(3)),
                )
                .push(Divider::horizontal())
                .push(Text::new("PLATFORM THEME").size(11.0).semibold().muted())
                .push(
                    Select::new(
                        self.platform_idx.clone(),
                        vec![
                            "Liquid Glass (Tahoe)",
                            "macOS Tahoe / Aqua",
                            "Windows 11 Fluent 2",
                            "Modern Neutral",
                        ],
                    )
                    .width(Length::Percent(100.0)),
                )
                .push(Toggle::new(self.dark_mode.clone()).label("Dark Mode"))
                .push(Spacer::new())
                .push(Divider::horizontal())
                .push(
                    Button::new("Trigger Toast")
                        .ghost()
                        .width(Length::Percent(100.0))
                        .on_click(move || {
                            toaster.info(
                                "Wanxiang v0.4",
                                "Switch platform themes above to morph chrome & optics live!",
                            );
                        }),
                )
                .push(Text::new("Tab: Focus Ring · F12: HUD").size(11.5).muted()),
        )
        .surface()
        .padding(Edges::all(16.0))
        .width(Length::Percent(100.0))
        .height(Length::Percent(100.0))
    }
}

struct NativeGlassPageView {
    theme: Signal<Theme>,
    refraction: Signal<f32>,
    chromatic: Signal<f32>,
    specular: Signal<f32>,
    mac_switch_on: Signal<bool>,
    infobar_open: Signal<bool>,
    focus_demo_modal: Signal<bool>,
    modal_trigger_focus: FocusHandle,
    toaster: Toaster,
}

impl View for NativeGlassPageView {
    type Body = ScrollView;

    fn body(&self) -> Self::Body {
        let theme = self.theme.clone();
        let refraction = self.refraction.clone();
        let chromatic = self.chromatic.clone();
        let specular = self.specular.clone();

        let live_material = Property::derived({
            let theme = theme.clone();
            let refraction = refraction.clone();
            let chromatic = chromatic.clone();
            let specular = specular.clone();
            move || {
                let is_dark = theme.get().is_dark;
                GlassMaterial::LiquidGlass {
                    tint: if is_dark {
                        Color::rgba(0.14, 0.17, 0.25, 0.32)
                    } else {
                        Color::rgba(0.98, 0.99, 1.0, 0.42)
                    },
                    refraction: refraction.get(),
                    chromatic: chromatic.get(),
                    specular: specular.get(),
                    blur_mix: 0.62,
                }
            }
        });

        let toast_mac = self.toaster.clone();
        let toast_ctx_copy = self.toaster.clone();
        let toast_ctx_inspect = self.toaster.clone();
        let toast_ctx_clear = self.toaster.clone();
        let toast_ok = self.toaster.clone();
        let toast_warn = self.toaster.clone();
        let modal_open_btn = self.focus_demo_modal.clone();
        let info_reopen = self.infobar_open.clone();

        ScrollView::new(
            Column::new()
                .padding(Edges::all(24.0))
                .spacing(18.0)
                .width(Length::Percent(100.0))
                .align_items(Align::Stretch)
                .push(
                    Row::new()
                        .spacing(12.0)
                        .justify_content(Justify::SpaceBetween)
                        .width(Length::Percent(100.0))
                        .push(
                            Column::new()
                                .spacing(4.0)
                                .push(
                                    Text::new("Liquid Glass & Cross-Platform Native UI")
                                        .size(24.0)
                                        .bold(),
                                )
                                .push(
                                    Text::new(
                                        "Multi-pass Dual Kawase GPU blur, optical edge refraction, macOS Tahoe & Windows 11 Fluent 2 controls.",
                                    )
                                    .size(13.5)
                                    .secondary(),
                                ),
                        )
                        .push(
                            Button::new("Focus-Trapped Modal")
                                .primary()
                                .focus_handle(self.modal_trigger_focus.clone())
                                .on_click(move || modal_open_btn.set(true)),
                        ),
                )
                // Vibrant ambient orb backdrop + real-time interactive Liquid Glass & Acrylic cards!
                .push(
                    Stack::new()
                        .width(Length::Percent(100.0))
                        .height(Length::Px(250.0))
                        .push(
                            Canvas::new(|c| {
                                let w = c.width();
                                let h = c.height();
                                c.gradient(
                                    0.0,
                                    0.0,
                                    w,
                                    h,
                                    Color::hex(0x1E1B4B),
                                    Color::hex(0x0F172A),
                                    GradientDirection::Diagonal,
                                    16.0,
                                );
                                // Colorful luminous backdrop orbs so GPU blur & optical refraction shine!
                                c.circle(w * 0.18, h * 0.35, 92.0, Color::rgba(0.22, 0.74, 0.97, 0.85));
                                c.circle(w * 0.48, h * 0.65, 110.0, Color::rgba(0.66, 0.33, 0.97, 0.80));
                                c.circle(w * 0.82, h * 0.36, 98.0, Color::rgba(0.96, 0.38, 0.56, 0.82));
                                c.circle(w * 0.68, h * 0.78, 72.0, Color::rgba(0.20, 0.83, 0.60, 0.72));
                            })
                            .height(250.0),
                        )
                        .push(
                            Row::new()
                                .width(Length::Percent(100.0))
                                .height(Length::Percent(100.0))
                                .padding(Edges::all(20.0))
                                .spacing(18.0)
                                .align_items(Align::Center)
                                .push(
                                    GlassPanel::new(
                                        Column::new()
                                            .spacing(8.0)
                                            .push(
                                                Row::new()
                                                    .spacing(8.0)
                                                    .push(Text::new("Apple Liquid Glass").size(16.0).bold())
                                                    .push(Badge::new("GPU").accent()),
                                            )
                                            .push(
                                                Text::new(
                                                    "Continuous squircle curvature, edge lensing refraction, RGB chromatic dispersion, and pointer-reactive specular rim.",
                                                )
                                                .size(12.5)
                                                .secondary(),
                                            ),
                                    )
                                    .material(live_material)
                                    .corner_radius(22.0)
                                    .flex_grow(1.0),
                                )
                                .push(
                                    AcrylicPanel::new(
                                        Column::new()
                                            .spacing(8.0)
                                            .push(
                                                Row::new()
                                                    .spacing(8.0)
                                                    .push(Text::new("Windows 11 Acrylic").size(16.0).bold())
                                                    .push(Badge::new("Fluent 2").success()),
                                            )
                                            .push(
                                                Text::new(
                                                    "16-bit HDR Dual Kawase backdrop pyramid with procedural micro-grain luminosity noise and 8px Fluent geometry.",
                                                )
                                                .size(12.5)
                                                .secondary(),
                                            ),
                                    )
                                    .flex_grow(1.0),
                                ),
                        ),
                )
                // Live optical parameter tuning sliders
                .push(
                    Container::new(
                        Column::new()
                            .spacing(10.0)
                            .align_items(Align::Stretch)
                            .push(Text::new("Optical Glass Live Parameters").size(14.5).semibold())
                            .push(
                                Row::new()
                                    .spacing(16.0)
                                    .width(Length::Percent(100.0))
                                    .push(Text::new("Refraction").size(12.5).secondary().nowrap())
                                    .push(
                                        Slider::new(self.refraction.clone())
                                            .range(0.0, 1.0)
                                            .width(Length::Px(140.0)),
                                    )
                                    .push(Text::new("Chromatic").size(12.5).secondary().nowrap())
                                    .push(
                                        Slider::new(self.chromatic.clone())
                                            .range(0.0, 4.0)
                                            .width(Length::Px(140.0)),
                                    )
                                    .push(Text::new("Specular").size(12.5).secondary().nowrap())
                                    .push(
                                        Slider::new(self.specular.clone())
                                            .range(0.0, 1.0)
                                            .width(Length::Px(140.0)),
                                    ),
                            ),
                    )
                    .card()
                    .width(Length::Percent(100.0)),
                )
                // Side-by-side macOS Tahoe vs Windows 11 Fluent 2 native components
                .push(
                    Row::new()
                        .spacing(16.0)
                        .width(Length::Percent(100.0))
                        .align_items(Align::Stretch)
                        .push(
                            Container::new(
                                Column::new()
                                    .spacing(12.0)
                                    .align_items(Align::Stretch)
                                    .push(Text::new("macOS Tahoe / Aqua Controls").size(15.0).semibold())
                                    .push(
                                        Row::new()
                                            .spacing(10.0)
                                            .push(
                                                MacPushButton::new("Apply Optics")
                                                    .prominent()
                                                    .on_click(move || {
                                                        toast_mac.success(
                                                            "macOS Tahoe",
                                                            "Prominent capsule button clicked!",
                                                        );
                                                    }),
                                            )
                                            .push(MacPushButton::new("Secondary"))
                                            .push(MacPushButton::new("Delete").destructive()),
                                    )
                                    .push(
                                        MacSwitch::new(self.mac_switch_on.clone())
                                            .label("Dynamic Specular Rim Tracking"),
                                    ),
                            )
                            .card()
                            .flex_grow(1.0),
                        )
                        .push(
                            FluentCard::new(
                                Column::new()
                                    .width(Length::Percent(100.0))
                                    .spacing(12.0)
                                    .align_items(Align::Stretch)
                                    .push(Text::new("Windows 11 Fluent 2 Controls").size(15.0).semibold())
                                    .push(
                                        FluentInfoBar::new(
                                            "Fluent InfoBar",
                                            "GPU Dual Kawase & Mica surfaces active.",
                                        )
                                        .success()
                                        .open(self.infobar_open.clone()),
                                    )
                                    .push(
                                        Row::new()
                                            .spacing(8.0)
                                            .push(Button::new("Show InfoBar").secondary().on_click(
                                                move || info_reopen.set(true),
                                            ))
                                            .push(Button::new("Success Toast").primary().on_click(
                                                move || {
                                                    toast_ok.success(
                                                        "Deployment Complete",
                                                        "Zero warnings · all 38 tests passing.",
                                                    );
                                                },
                                            ))
                                            .push(Button::new("Warning Toast").ghost().on_click(
                                                move || {
                                                    toast_warn.warning(
                                                        "Keyboard Focus",
                                                        "Press Tab to inspect platform focus-visible rings.",
                                                    );
                                                },
                                            )),
                                    ),
                            )
                            .flex_grow(1.0),
                        ),
                )
                // Right-click ContextMenu interactive zone
                .push(
                    ContextMenu::new(
                        Container::new(
                            Row::new()
                                .justify_content(Justify::SpaceBetween)
                                .width(Length::Percent(100.0))
                                .push(
                                    Column::new()
                                        .spacing(4.0)
                                        .push(
                                            Text::new("Right-Click ContextMenu Zone")
                                                .size(14.5)
                                                .semibold(),
                                        )
                                        .push(
                                            Text::new(
                                                "Right-click anywhere on this card to open a Liquid Glass / Acrylic context menu anchored to the cursor.",
                                            )
                                            .size(12.5)
                                            .muted(),
                                        ),
                                )
                                .push(Badge::new("Right Click").accent()),
                        )
                        .card()
                        .width(Length::Percent(100.0)),
                    )
                    .item(
                        ContextMenuItem::action("Copy Optics Preset", move || {
                            toast_ctx_copy.info("ContextMenu", "Copied Liquid Glass preset.");
                        })
                        .shortcut("Ctrl+C"),
                    )
                    .item(
                        ContextMenuItem::action("Inspect Glass Layer", move || {
                            toast_ctx_inspect
                                .info("ContextMenu", "Press F12 to view live GPU metrics.");
                        })
                        .shortcut("F12"),
                    )
                    .divider()
                    .item(
                        ContextMenuItem::danger("Clear All Toasts", move || {
                            toast_ctx_clear.clear();
                        })
                        .shortcut("Del"),
                    ),
                ),
        )
        .flex_grow(1.0)
    }
}

struct TasksPageView {
    runtime: ReactiveRuntime,
    todos: Signal<Vec<TodoItem>>,
    draft: Signal<String>,
    filter_tab: Signal<usize>,
    confirm_clear_modal: Signal<bool>,
    next_id: Rc<Cell<u64>>,
    toaster: Toaster,
}

impl View for TasksPageView {
    type Body = ScrollView;

    fn body(&self) -> Self::Body {
        let rt_submit = self.runtime.clone();
        let todos_submit = self.todos.clone();
        let draft_submit = self.draft.clone();
        let next_submit = self.next_id.clone();
        let toast_add = self.toaster.clone();

        let add_task: Rc<dyn Fn()> = Rc::new(move || {
            let text = draft_submit.get_cloned();
            let trimmed = text.trim().to_string();
            if trimmed.is_empty() {
                return;
            }
            let id = next_submit.get();
            next_submit.set(id + 1);
            let done = rt_submit.create_signal(false);
            todos_submit.update(|list| {
                list.push(TodoItem {
                    id,
                    title: trimmed.clone(),
                    done,
                });
            });
            draft_submit.set(String::new());
            toast_add.success("Task Added", trimmed);
        });

        let add_for_enter = add_task.clone();
        let add_for_btn = add_task.clone();

        let filtered_todos = {
            let todos = self.todos.clone();
            let filter = self.filter_tab.clone();
            Property::derived(move || {
                let mode = filter.get();
                todos
                    .get_cloned()
                    .into_iter()
                    .filter(|item| match mode {
                        1 => !item.done.get(),
                        2 => item.done.get(),
                        _ => true,
                    })
                    .collect::<Vec<_>>()
            })
        };

        let progress_prop = {
            let todos = self.todos.clone();
            Property::derived(move || {
                let list = todos.get_cloned();
                if list.is_empty() {
                    0.0
                } else {
                    let done = list.iter().filter(|t| t.done.get()).count();
                    done as f32 / list.len() as f32
                }
            })
        };

        let summary_prop = {
            let todos = self.todos.clone();
            Property::derived(move || {
                let list = todos.get_cloned();
                let done = list.iter().filter(|t| t.done.get()).count();
                format!("{done} / {} completed", list.len())
            })
        };

        let has_done = {
            let todos = self.todos.clone();
            Property::derived(move || todos.get_cloned().iter().any(|t| t.done.get()))
        };

        let todos_del = self.todos.clone();
        let modal_open = self.confirm_clear_modal.clone();

        ScrollView::new(
            Column::new()
                .padding(Edges::all(24.0))
                .spacing(18.0)
                .width(Length::Percent(100.0))
                .align_items(Align::Stretch)
                .push(
                    Row::new()
                        .spacing(12.0)
                        .justify_content(Justify::SpaceBetween)
                        .width(Length::Percent(100.0))
                        .push(
                            Column::new()
                                .spacing(4.0)
                                .push(Text::new("Reactive Tasks").size(24.0).bold())
                                .push(
                                    Text::new(
                                        "Selection, Ctrl+C/X/V clipboard, Ctrl+Z/Y undo/redo, and keyed list diffing.",
                                    )
                                    .size(13.5)
                                    .secondary(),
                                ),
                        )
                        .push(Badge::new(summary_prop).success()),
                )
                .push(
                    Container::new(
                        Column::new()
                            .spacing(12.0)
                            .align_items(Align::Stretch)
                            .push(
                                Row::new()
                                    .spacing(10.0)
                                    .width(Length::Percent(100.0))
                                    .push(
                                        TextInput::new(self.draft.clone())
                                            .placeholder("Add a task... (Enter to submit)")
                                            .flex_grow(1.0)
                                            .on_submit(move |_| add_for_enter()),
                                    )
                                    .push(
                                        Button::new("Add Task")
                                            .primary()
                                            .on_click(move || add_for_btn()),
                                    ),
                            )
                            .push(
                                Row::new()
                                    .spacing(12.0)
                                    .justify_content(Justify::SpaceBetween)
                                    .width(Length::Percent(100.0))
                                    .push(
                                        Tabs::new(
                                            self.filter_tab.clone(),
                                            vec!["All", "Active", "Completed"],
                                        )
                                        .segmented(),
                                    )
                                    .push(Spacer::new())
                                    .push(When::new(
                                        has_done,
                                        move || ClearDoneButtonView {
                                            modal_open: modal_open.clone(),
                                        },
                                        || EmptySlotView,
                                    )),
                            )
                            .push(ProgressBar::new(progress_prop).height(7.0)),
                    )
                    .card()
                    .width(Length::Percent(100.0)),
                )
                .push(
                    Container::new(
                        Column::new()
                            .spacing(8.0)
                            .width(Length::Percent(100.0))
                            .align_items(Align::Stretch)
                            .push(ForEach::keyed(
                                filtered_todos,
                                |item| item.id,
                                move |item| TodoRowView {
                                    item: item.clone(),
                                    todos: todos_del.clone(),
                                },
                            )),
                    )
                    .card()
                    .width(Length::Percent(100.0)),
                ),
        )
        .flex_grow(1.0)
    }
}

struct ClearDoneButtonView {
    modal_open: Signal<bool>,
}
impl View for ClearDoneButtonView {
    type Body = Button;
    fn body(&self) -> Self::Body {
        let open = self.modal_open.clone();
        Button::new("Clear Completed")
            .ghost()
            .on_click(move || open.set(true))
    }
}

struct EmptySlotView;
impl View for EmptySlotView {
    type Body = crate::widgets::Empty;
    fn body(&self) -> Self::Body {
        crate::widgets::Empty
    }
}

struct TodoRowView {
    item: TodoItem,
    todos: Signal<Vec<TodoItem>>,
}

impl View for TodoRowView {
    type Body = Container;

    fn body(&self) -> Self::Body {
        let id = self.item.id;
        let todos = self.todos.clone();
        let done = self.item.done.clone();

        Container::new(
            Row::new()
                .spacing(12.0)
                .justify_content(Justify::SpaceBetween)
                .width(Length::Percent(100.0))
                .push(Checkbox::new(done.clone()).label(self.item.title.clone()))
                .push(Spacer::new())
                .push(
                    Button::new("Delete")
                        .ghost()
                        .padding(Edges::xy(10.0, 5.0))
                        .on_click(move || {
                            todos.update(|list| list.retain(|t| t.id != id));
                        }),
                ),
        )
        .elevated()
        .padding(Edges::xy(12.0, 9.0))
        .corner_radius(8.0)
        .width(Length::Percent(100.0))
    }
}

struct ControlsGalleryView {
    count: Signal<i32>,
    controls_disabled: Signal<bool>,
    slider_value: Signal<f32>,
    step_slider_value: Signal<f32>,
    feature_enabled: Signal<bool>,
    selected_backend: Signal<usize>,
    collapsible_open: Signal<bool>,
    theme: Signal<Theme>,
}

impl View for ControlsGalleryView {
    type Body = ScrollView;

    fn body(&self) -> Self::Body {
        let inc = self.count.clone();
        let dec = self.count.clone();
        let reset = self.count.clone();
        let count_text = self.count.map(|n| format!("Counter: {n}"));
        let slider_label = self.slider_value.map(|v| format!("Smooth: {:.0}%", v));
        let step_label = self.step_slider_value.map(|v| format!("Stepped: {:.0}%", v));
        let progress_ratio = self.slider_value.map(|v| v / 100.0);

        ScrollView::new(
            Column::new()
                .padding(Edges::all(24.0))
                .spacing(18.0)
                .width(Length::Percent(100.0))
                .align_items(Align::Stretch)
                .push(Text::new("Interactive Controls Studio").size(24.0).bold())
                .push(
                    Container::new(
                        Column::new()
                            .spacing(12.0)
                            .align_items(Align::Stretch)
                            .push(
                                Row::new()
                                    .spacing(10.0)
                                    .push(Text::new(count_text).size(15.0).semibold().nowrap())
                                    .push(Spacer::new())
                                    .push(
                                        Toggle::new(self.controls_disabled.clone())
                                            .label("Disable Actions"),
                                    ),
                            )
                            .push(
                                Row::new()
                                    .spacing(10.0)
                                    .push(
                                        Tooltip::new(
                                            Button::new("+1 Increment")
                                                .primary()
                                                .disabled(self.controls_disabled.clone())
                                                .on_click(move || inc.update(|n| *n += 1)),
                                            "Increments counter",
                                        ),
                                    )
                                    .push(
                                        Button::new("-1 Decrement")
                                            .secondary()
                                            .disabled(self.controls_disabled.clone())
                                            .on_click(move || dec.update(|n| *n -= 1)),
                                    )
                                    .push(
                                        Button::new("Reset")
                                            .danger()
                                            .disabled(self.controls_disabled.clone())
                                            .on_click(move || reset.set(0)),
                                    ),
                            ),
                    )
                    .card()
                    .width(Length::Percent(100.0)),
                )
                .push(
                    Container::new(
                        Column::new()
                            .spacing(12.0)
                            .align_items(Align::Stretch)
                            .push(Text::new("Sliders, Spring Progress & Select").size(15.0).semibold())
                            .push(
                                Row::new()
                                    .spacing(12.0)
                                    .width(Length::Percent(100.0))
                                    .push(Text::new(slider_label).size(13.0).secondary().nowrap())
                                    .push(
                                        Slider::new(self.slider_value.clone())
                                            .range(0.0, 100.0)
                                            .width(Length::Px(220.0)),
                                    ),
                            )
                            .push(
                                Row::new()
                                    .spacing(12.0)
                                    .width(Length::Percent(100.0))
                                    .push(Text::new(step_label).size(13.0).secondary().nowrap())
                                    .push(
                                        Slider::new(self.step_slider_value.clone())
                                            .range(0.0, 100.0)
                                            .step(10.0)
                                            .width(Length::Px(220.0)),
                                    ),
                            )
                            .push(ProgressBar::new(progress_ratio).height(8.0))
                            .push(
                                Row::new()
                                    .spacing(12.0)
                                    .push(Text::new("GPU Backend:").size(13.0).secondary().nowrap())
                                    .push(Select::new(
                                        self.selected_backend.clone(),
                                        vec![
                                            "wgpu Auto (DX12 / Metal / Vulkan)",
                                            "DirectX 12",
                                            "Metal",
                                            "Vulkan",
                                        ],
                                    )),
                            )
                            .push(
                                Toggle::new(self.feature_enabled.clone())
                                    .label("Hardware Dual Kawase Blur"),
                            ),
                    )
                    .card()
                    .width(Length::Percent(100.0)),
                )
                .push(
                    Collapsible::new(
                        "Semantic Badges & Theme Inspector",
                        {
                            let t = self.theme.clone();
                            move || {
                                struct BadgeInspector {
                                    t: Signal<Theme>,
                                }
                                impl View for BadgeInspector {
                                    type Body = Row;
                                    fn body(&self) -> Self::Body {
                                        let mode = self.t.map(|th| {
                                            if th.is_dark {
                                                "Dark".to_string()
                                            } else {
                                                "Light".to_string()
                                            }
                                        });
                                        Row::new()
                                            .spacing(8.0)
                                            .push(Badge::new(mode).variant(BadgeVariant::Neutral))
                                            .push(Badge::new("Accent").accent())
                                            .push(Badge::new("Success").success())
                                            .push(Badge::new("Warning").warning())
                                            .push(Badge::new("Danger").danger())
                                    }
                                }
                                BadgeInspector { t: t.clone() }
                            }
                        },
                    )
                    .open(self.collapsible_open.clone()),
                ),
        )
        .flex_grow(1.0)
    }
}

struct VirtualAndCanvasPageView {
    selected_row: Signal<Option<usize>>,
    amplitude: Signal<f32>,
    phase: Signal<f32>,
    toaster: Toaster,
}

impl View for VirtualAndCanvasPageView {
    type Body = ScrollView;

    fn body(&self) -> Self::Body {
        let sel_label = self.selected_row.map(|opt| match opt {
            Some(i) => format!("Selected Row #{i}"),
            None => "Click any row below".to_string(),
        });
        let selected_row = self.selected_row.clone();
        let toaster = self.toaster.clone();

        let amp_draw = self.amplitude.clone();
        let phase_draw = self.phase.clone();
        let amp_watch = self.amplitude.clone();
        let phase_watch = self.phase.clone();

        ScrollView::new(
            Column::new()
                .padding(Edges::all(24.0))
                .spacing(18.0)
                .width(Length::Percent(100.0))
                .align_items(Align::Stretch)
                .push(
                    Row::new()
                        .justify_content(Justify::SpaceBetween)
                        .width(Length::Percent(100.0))
                        .push(
                            Column::new()
                                .spacing(4.0)
                                .push(
                                    Text::new("100,000-Row VirtualList & 2D Vector Canvas")
                                        .size(24.0)
                                        .bold(),
                                )
                                .push(
                                    Text::new(
                                        "O(viewport) constant widget count with keyed row reuse + single-draw-call SDF vector charts.",
                                    )
                                    .size(13.5)
                                    .secondary(),
                                ),
                        )
                        .push(Badge::new(sel_label).accent()),
                )
                .push(
                    Container::new(
                        VirtualList::new(100_000usize, 36.0, move |idx| {
                            let sel = selected_row.clone();
                            let toast = toaster.clone();
                            struct VRowView {
                                idx: usize,
                                sel: Signal<Option<usize>>,
                                toast: Toaster,
                            }
                            impl View for VRowView {
                                type Body = Container;
                                fn body(&self) -> Self::Body {
                                    let idx = self.idx;
                                    let sel = self.sel.clone();
                                    let toast = self.toast.clone();
                                    let status = match idx % 4 {
                                        0 => "Active",
                                        1 => "Synced",
                                        2 => "Cached",
                                        _ => "Ready",
                                    };
                                    Container::new(
                                        Row::new()
                                            .justify_content(Justify::SpaceBetween)
                                            .width(Length::Percent(100.0))
                                            .push(
                                                Text::new(format!(
                                                    "Item #{idx:06} — Virtualized Desktop Row"
                                                ))
                                                .size(13.0)
                                                .nowrap(),
                                            )
                                            .push(Spacer::new())
                                            .push(Badge::new(status).accent()),
                                    )
                                    .padding(Edges::xy(12.0, 6.0))
                                    .width(Length::Percent(100.0))
                                    .height(Length::Px(34.0))
                                    .on_click(move || {
                                        sel.set(Some(idx));
                                        toast.info(
                                            format!("Virtual Row #{idx}"),
                                            "Mounted on-demand out of 100,000 logical rows.",
                                        );
                                    })
                                }
                            }
                            VRowView { idx, sel, toast }
                        })
                        .height(Length::Px(260.0))
                        .overscan(3),
                    )
                    .card()
                    .padding(Edges::all(8.0))
                    .width(Length::Percent(100.0)),
                )
                .push(
                    Container::new(
                        Column::new()
                            .spacing(12.0)
                            .align_items(Align::Stretch)
                            .push(
                                Canvas::new(move |c| {
                                    let t = c.theme();
                                    let w = c.width();
                                    let h = c.height();
                                    let amp = amp_draw.get();
                                    let phase = phase_draw.get();

                                    c.gradient(
                                        0.0,
                                        0.0,
                                        w,
                                        h,
                                        t.accent.with_alpha(0.22),
                                        t.bg_elevated,
                                        GradientDirection::Diagonal,
                                        10.0,
                                    );

                                    for i in 1..4 {
                                        let gy = h * (i as f32 / 4.0);
                                        c.line(16.0, gy, w - 16.0, gy, 1.0, t.border_subtle);
                                    }

                                    let count = 20usize;
                                    let pad = 24.0;
                                    let usable_w = (w - pad * 2.0).max(10.0);
                                    let bar_w = (usable_w / count as f32) * 0.45;
                                    let mut points = Vec::with_capacity(count);

                                    for i in 0..count {
                                        let frac = i as f32 / (count - 1) as f32;
                                        let wave = ((frac * 6.28318 * 1.5 + phase * 6.28318).sin()
                                            * 0.5
                                            + 0.5)
                                            * amp;
                                        let val = (0.12 + wave * 0.78).clamp(0.05, 0.95);
                                        let px = pad + frac * usable_w;
                                        let py = h - 18.0 - val * (h - 38.0);
                                        let bh = (h - 18.0 - py).max(2.0);

                                        c.rounded_rect(
                                            px - bar_w * 0.5,
                                            py,
                                            bar_w,
                                            bh,
                                            &BoxStyle {
                                                background: t.accent.with_alpha(0.30),
                                                corner_radius: 3.0,
                                                ..Default::default()
                                            },
                                        );
                                        points.push((px, py));
                                    }

                                    c.polyline(&points, 2.5, t.accent);
                                    for &(px, py) in &points {
                                        c.circle(px, py, 3.5, t.text_on_accent);
                                        c.circle(px, py, 2.2, t.accent);
                                    }
                                })
                                .watch(amp_watch)
                                .watch(phase_watch)
                                .height(200.0),
                            )
                            .push(
                                Row::new()
                                    .spacing(12.0)
                                    .width(Length::Percent(100.0))
                                    .push(Text::new("Amplitude").size(13.0).secondary().nowrap())
                                    .push(
                                        Slider::new(self.amplitude.clone())
                                            .range(0.1, 1.0)
                                            .width(Length::Px(200.0)),
                                    )
                                    .push(Text::new("Phase").size(13.0).secondary().nowrap())
                                    .push(
                                        Slider::new(self.phase.clone())
                                            .range(0.0, 1.0)
                                            .width(Length::Px(200.0)),
                                    ),
                            ),
                    )
                    .card()
                    .width(Length::Percent(100.0)),
                ),
        )
        .flex_grow(1.0)
    }
}
