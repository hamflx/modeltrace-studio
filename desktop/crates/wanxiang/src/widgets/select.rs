use std::rc::Rc;

use taffy::prelude::*;
use winit::keyboard::KeyCode as WinitKeyCode;

use crate::{
    component::View,
    focus::FocusCommand,
    input::KeyEventKind,
    property::{bind_visual_property, with_property, IntoProperty, Property},
    reactive::Signal,
    style::{BoxStyle, Color, CursorIcon, Edges, Length},
    text::FontWeight,
    widget::{Visual, Widget, WidgetContext, WidgetId},
    widgets::{Column, Empty, ScrollView, Text, When},
};

struct EmptyView;
impl View for EmptyView {
    type Body = Empty;
    fn body(&self) -> Self::Body {
        Empty
    }
}

/// Option item displayed inside a [`Select`] dropdown menu.
///
/// Accepts plain strings via `From<S: Into<String>>`, or rich items with an optional
/// secondary `description` and right-aligned `badge`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectOption {
    pub label: String,
    pub description: Option<String>,
    pub badge: Option<String>,
}

impl SelectOption {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            description: None,
            badge: None,
        }
    }

    pub fn description(mut self, desc: impl Into<String>) -> Self {
        self.description = Some(desc.into());
        self
    }

    pub fn badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = Some(badge.into());
        self
    }
}

impl<S: Into<String>> From<S> for SelectOption {
    fn from(s: S) -> Self {
        Self::new(s)
    }
}

/// Interactive dropdown selector driven by `Signal<usize>`.
///
/// Features:
/// - Static (`Select::new`) or reactive (`Select::dynamic`) option lists via [`SelectOption`]
/// - Optional muted `prefix` label (e.g. `"模型"`), `placeholder`, `compact()` toolbar preset
/// - Floating `z_index = 50` popup menu escaping parent `ScrollView`/card clipping
/// - Full-screen invisible dismiss backdrop (`z_index = 49`) for reliable outside-click closing
/// - Full keyboard navigation (`ArrowDown` / `ArrowUp` / `Enter` / `Space` / `Escape`)
/// - Automatic scrolling (`ScrollView`) when option count exceeds `max_popup_height`
/// - Right-edge alignment (`align_right`) and custom `popup_min_width` for toolbar controls
/// - Crisp directional SDF chevron (flips down/up on open) & checkmark on selected item
pub struct Select {
    selected: Signal<usize>,
    options: Property<Vec<SelectOption>>,
    width: Length,
    min_width: Option<f32>,
    height: f32,
    font_size: f32,
    padding: Edges,
    prefix: Option<Property<String>>,
    placeholder: String,
    popup_min_width: Option<f32>,
    max_popup_height: f32,
    align_right: bool,
    on_change: Option<Rc<dyn Fn(usize) + 'static>>,
}

impl Select {
    /// Create a dropdown from a static list of strings or [`SelectOption`]s.
    pub fn new(selected: Signal<usize>, options: Vec<impl Into<SelectOption>>) -> Self {
        let items: Vec<SelectOption> = options.into_iter().map(Into::into).collect();
        Self {
            selected,
            options: Property::Constant(items),
            width: Length::Px(220.0),
            min_width: None,
            height: 36.0,
            font_size: 13.5,
            padding: Edges::xy(12.0, 8.0),
            prefix: None,
            placeholder: "Select...".to_string(),
            popup_min_width: None,
            max_popup_height: 280.0,
            align_right: false,
            on_change: None,
        }
    }

    /// Create a dropdown whose option list updates reactively (e.g. after async data loading).
    pub fn dynamic(selected: Signal<usize>, options: impl IntoProperty<Vec<SelectOption>>) -> Self {
        Self {
            selected,
            options: options.into_property(),
            width: Length::Px(220.0),
            min_width: None,
            height: 36.0,
            font_size: 13.5,
            padding: Edges::xy(12.0, 8.0),
            prefix: None,
            placeholder: "Select...".to_string(),
            popup_min_width: None,
            max_popup_height: 280.0,
            align_right: false,
            on_change: None,
        }
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    pub fn min_width(mut self, px: f32) -> Self {
        self.min_width = Some(px.max(40.0));
        self
    }

    pub fn height(mut self, px: f32) -> Self {
        self.height = px.max(24.0);
        self
    }

    pub fn font_size(mut self, size: f32) -> Self {
        self.font_size = size.max(9.5);
        self
    }

    pub fn padding(mut self, padding: impl Into<Edges>) -> Self {
        self.padding = padding.into();
        self
    }

    /// Compact preset tailored for dense toolbars and filter headers.
    pub fn compact(mut self) -> Self {
        self.height = 30.0;
        self.font_size = 12.0;
        self.padding = Edges::xy(10.0, 4.0);
        self
    }

    /// Display a muted prefix label before the selected option inside the trigger (e.g. `"模型"`).
    pub fn prefix(mut self, prefix: impl IntoProperty<String>) -> Self {
        self.prefix = Some(prefix.into_property());
        self
    }

    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Minimum logical width for the floating popup menu (useful when the trigger is narrower).
    pub fn popup_min_width(mut self, px: f32) -> Self {
        self.popup_min_width = Some(px.max(100.0));
        self
    }

    /// Maximum height before the dropdown list scrolls smoothly with the mouse wheel.
    pub fn max_popup_height(mut self, px: f32) -> Self {
        self.max_popup_height = px.max(100.0);
        self
    }

    /// Anchor the floating popup's right edge to the trigger's right edge (prevents right-edge clipping).
    pub fn align_right(mut self, align: bool) -> Self {
        self.align_right = align;
        self
    }

    /// Callback invoked whenever the user selects an option (via mouse click or keyboard).
    pub fn on_change(mut self, f: impl Fn(usize) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

fn paint_vertical_chevron(
    cx: f32,
    cy: f32,
    size: f32,
    pointing_up: bool,
    thickness: f32,
    color: Color,
    clip_phys: [f32; 4],
    scale: f32,
    scene: &mut crate::scene::Scene,
) {
    let r = size * 0.48;
    let (y_edge, y_tip) = if pointing_up {
        (cy + r * 0.42, cy - r * 0.46)
    } else {
        (cy - r * 0.42, cy + r * 0.46)
    };
    scene.push_line(cx - r, y_edge, cx, y_tip, thickness, color, clip_phys, scale);
    scene.push_line(cx, y_tip, cx + r, y_edge, thickness, color, clip_phys, scale);
}

impl Widget for Select {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let open = ctx.scope.create_signal(false);
        let hovered = ctx.scope.create_signal(false);
        let focused = ctx.scope.create_signal(false);
        let highlighted = ctx.scope.create_signal(0usize);
        let theme = ctx.theme.clone();
        let options_prop = self.options.clone();
        let on_change = self.on_change.clone();
        let trigger_h = self.height;
        let font_size = self.font_size;
        let padding = self.padding;
        let placeholder = self.placeholder.clone();

        let root_style = Style {
            display: Display::Flex,
            position: Position::Relative,
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            size: Size {
                width: self.width.to_taffy(),
                height: Dimension::Auto,
            },
            min_size: Size {
                width: self
                    .min_width
                    .map(Dimension::Length)
                    .unwrap_or(Dimension::Length(0.0)),
                height: Dimension::Auto,
            },
            ..Default::default()
        };
        let root_layout = ctx.layout.new_node(root_style, &[]);
        let root_id = ctx.add_node(Some(root_layout), None);

        // Trigger button (child 0 of root_id)
        let btn_style = Style {
            display: Display::Flex,
            flex_direction: FlexDirection::Row,
            align_items: Some(AlignItems::Center),
            justify_content: Some(JustifyContent::SpaceBetween),
            padding: padding.to_taffy_lp(),
            gap: Size {
                width: LengthPercentage::Length(6.0),
                height: LengthPercentage::Length(0.0),
            },
            size: Size {
                width: if matches!(self.width, Length::Auto) {
                    Dimension::Auto
                } else {
                    Dimension::Percent(1.0)
                },
                height: Dimension::Length(trigger_h),
            },
            min_size: Size {
                width: self
                    .min_width
                    .map(Dimension::Length)
                    .unwrap_or(Dimension::Length(0.0)),
                height: Dimension::Length(trigger_h),
            },
            ..Default::default()
        };
        let btn_layout = ctx.layout.new_node(btn_style, &[]);

        let btn_box_prop = Property::derived({
            let theme = theme.clone();
            let hovered = hovered.clone();
            let focused = focused.clone();
            let open = open.clone();
            move || {
                let t = theme.get();
                let active = open.get() || focused.get();
                let bg = if open.get() {
                    t.bg_hover
                } else if hovered.get() {
                    t.bg_hover
                } else if t.is_dark {
                    t.bg_elevated
                } else {
                    t.bg_input
                };
                BoxStyle {
                    background: bg,
                    border_color: if active {
                        t.border_focus.with_alpha(if t.is_dark { 0.85 } else { 1.0 })
                    } else if hovered.get() {
                        t.border
                    } else if t.is_dark {
                        t.border_subtle
                    } else {
                        t.border
                    },
                    border_width: if active { 1.25 } else { 1.0 },
                    corner_radius: t.radius_sm,
                    ..Default::default()
                }
            }
        });

        let mut root_ctx = ctx.with_parent(root_id);
        let btn_id = root_ctx.add_node(
            Some(btn_layout),
            Some(Visual::Box(with_property(&btn_box_prop, |b| *b))),
        );
        bind_visual_property(
            &root_ctx.scope,
            &btn_box_prop,
            btn_id,
            root_ctx.ui_updates.clone(),
            |b, v| *v = Visual::Box(*b),
        );

        root_ctx.configure_node(btn_id, |n| {
            n.focusable = true;
            n.cursor = CursorIcon::Pointer;
        });

        let open_click = open.clone();
        let open_key = open.clone();
        let sel_click = self.selected.clone();
        let hl_click = highlighted.clone();
        let sel_key = self.selected.clone();
        let hl_key = highlighted.clone();
        let opts_key = options_prop.clone();
        let on_change_key = on_change.clone();
        let hov_cb = hovered.clone();
        let foc_cb = focused.clone();

        root_ctx.set_event_handlers(btn_id, |h| {
            h.on_hover_change = Some(Rc::new(move |v| {
                hov_cb.set_if_changed(v);
            }));
            h.on_focus_change = Some(Rc::new(move |v| {
                foc_cb.set_if_changed(v);
            }));
            h.on_click = Some(Rc::new(move || {
                let next_open = !open_click.get();
                if next_open {
                    hl_click.set(sel_click.get());
                }
                open_click.set(next_open);
            }));
            h.on_key_event = Some(Rc::new(move |ev| {
                if ev.kind != KeyEventKind::Down {
                    return false;
                }
                let opt_len = with_property(&opts_key, |v| v.len());
                if opt_len == 0 {
                    return false;
                }
                match ev.key_code.0 {
                    WinitKeyCode::Enter | WinitKeyCode::Space => {
                        let next_open = !open_key.get();
                        if next_open {
                            hl_key.set(sel_key.get().min(opt_len - 1));
                        }
                        open_key.set(next_open);
                        true
                    }
                    WinitKeyCode::Escape => {
                        if open_key.get() {
                            open_key.set(false);
                            return true;
                        }
                        false
                    }
                    WinitKeyCode::ArrowDown => {
                        let cur = sel_key.get().min(opt_len - 1);
                        let next = (cur + 1) % opt_len;
                        sel_key.set_if_changed(next);
                        hl_key.set(next);
                        if let Some(ref cb) = on_change_key {
                            cb(next);
                        }
                        true
                    }
                    WinitKeyCode::ArrowUp => {
                        let cur = sel_key.get().min(opt_len - 1);
                        let next = if cur == 0 { opt_len - 1 } else { cur - 1 };
                        sel_key.set_if_changed(next);
                        hl_key.set(next);
                        if let Some(ref cb) = on_change_key {
                            cb(next);
                        }
                        true
                    }
                    _ => false,
                }
            }));
        });

        // Trigger contents: optional muted prefix + selected value + directional chevron
        {
            let mut bctx = root_ctx.with_parent(btn_id);

            let label_row_layout = bctx.layout.new_node(
                Style {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Row,
                    align_items: Some(AlignItems::Center),
                    flex_grow: 1.0,
                    flex_shrink: 1.0,
                    gap: Size {
                        width: LengthPercentage::Length(5.0),
                        height: LengthPercentage::Length(0.0),
                    },
                    min_size: Size {
                        width: Dimension::Length(0.0),
                        height: Dimension::Auto,
                    },
                    ..Default::default()
                },
                &[],
            );
            let label_row_id = bctx.add_node(Some(label_row_layout), None);
            {
                let mut lctx = bctx.with_parent(label_row_id);
                if let Some(ref prefix_prop) = self.prefix {
                    let prefix_col = Property::derived({
                        let theme = theme.clone();
                        move || theme.get().text_muted
                    });
                    Text::new(prefix_prop.clone())
                        .size(font_size)
                        .color(prefix_col)
                        .nowrap()
                        .mount(&mut lctx);
                }

                let selected_label = Property::derived({
                    let selected = self.selected.clone();
                    let opts = options_prop.clone();
                    let ph = placeholder.clone();
                    move || {
                        let idx = selected.get();
                        with_property(&opts, |list| {
                            list.get(idx)
                                .map(|o| o.label.clone())
                                .unwrap_or_else(|| ph.clone())
                        })
                    }
                });
                let val_widget = Text::new(selected_label)
                    .size(font_size)
                    .weight(FontWeight::Medium);
                if matches!(self.width, Length::Auto) {
                    val_widget.nowrap().mount(&mut lctx);
                } else {
                    val_widget.truncate().flex_grow(1.0).mount(&mut lctx);
                }
            }
            bctx.tree.sync_layout_children(label_row_id, bctx.layout);

            // Crisp directional chevron (down when closed, up when open)
            let chev_style = Style {
                size: Size {
                    width: Dimension::Length(12.0),
                    height: Dimension::Length(12.0),
                },
                flex_shrink: 0.0,
                ..Default::default()
            };
            let chev_layout = bctx.layout.new_node(chev_style, &[]);
            let chev_id = bctx.add_node(Some(chev_layout), None);
            let open_paint = open.clone();
            let hov_paint = hovered.clone();
            let theme_paint = theme.clone();
            let ui_watch = bctx.ui_updates.clone();
            {
                let ow = open.clone();
                let hw = hovered.clone();
                let tw = theme.clone();
                bctx.scope.create_effect(move || {
                    let _ = (ow.get(), hw.get(), tw.get());
                    ui_watch.request_redraw();
                });
            }
            bctx.configure_node(chev_id, |n| {
                n.custom_paint = Some(Rc::new(move |rect, clip_phys, scale, _ts, scene| {
                    let t = theme_paint.get();
                    let is_open = open_paint.get();
                    let col = if is_open {
                        t.accent
                    } else if hov_paint.get() {
                        t.text_primary
                    } else {
                        t.text_muted
                    };
                    paint_vertical_chevron(
                        rect.x + rect.width * 0.5,
                        rect.y + rect.height * 0.5,
                        8.0,
                        is_open,
                        1.5,
                        col,
                        clip_phys,
                        scale,
                        scene,
                    );
                }));
            });
        }
        ctx.tree.sync_layout_children(btn_id, ctx.layout);

        // Floating dropdown overlay: invisible click-outside backdrop (z=49) + menu card (z=50)
        struct DropdownOverlay {
            selected: Signal<usize>,
            open: Signal<bool>,
            highlighted: Signal<usize>,
            options: Property<Vec<SelectOption>>,
            on_change: Option<Rc<dyn Fn(usize) + 'static>>,
            trigger_h: f32,
            font_size: f32,
            popup_min_width: Option<f32>,
            max_popup_height: f32,
            align_right: bool,
        }

        impl Widget for DropdownOverlay {
            fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
                let host_id = ctx.add_node(None, None);
                let items = ctx.runtime.untrack(|| with_property(&self.options, |v| v.clone()));
                let opt_len = items.len();
                let theme = ctx.theme.clone();

                // 1. Full-screen invisible dismiss backdrop at z_index = 49
                let backdrop_layout = ctx.layout.new_node(
                    Style {
                        position: Position::Absolute,
                        inset: Rect {
                            left: LengthPercentageAuto::Length(-4000.0),
                            top: LengthPercentageAuto::Length(-4000.0),
                            right: LengthPercentageAuto::Auto,
                            bottom: LengthPercentageAuto::Auto,
                        },
                        size: Size {
                            width: Dimension::Length(10000.0),
                            height: Dimension::Length(10000.0),
                        },
                        ..Default::default()
                    },
                    &[],
                );
                let mut hctx = ctx.with_parent(host_id);
                let backdrop_id = hctx.add_node(Some(backdrop_layout), None);
                hctx.configure_node(backdrop_id, |n| {
                    n.z_index = 49;
                    n.escape_clip = true;
                    n.focusable = true;
                });
                hctx.focus_commands.push(FocusCommand::Focus(backdrop_id));

                let open_bg = self.open.clone();
                let open_key = self.open.clone();
                let sel_key = self.selected.clone();
                let hl_key = self.highlighted.clone();
                let on_change_key = self.on_change.clone();
                hctx.set_event_handlers(backdrop_id, |h| {
                    h.on_pointer_down = Some(Rc::new(move |_, _| {
                        open_bg.set(false);
                        true
                    }));
                    h.on_key_event = Some(Rc::new(move |ev| {
                        if ev.kind != KeyEventKind::Down {
                            return false;
                        }
                        match ev.key_code.0 {
                            WinitKeyCode::Escape => {
                                open_key.set(false);
                                true
                            }
                            WinitKeyCode::ArrowDown if opt_len > 0 => {
                                let cur = hl_key.get().min(opt_len - 1);
                                hl_key.set((cur + 1) % opt_len);
                                true
                            }
                            WinitKeyCode::ArrowUp if opt_len > 0 => {
                                let cur = hl_key.get().min(opt_len - 1);
                                hl_key.set(if cur == 0 { opt_len - 1 } else { cur - 1 });
                                true
                            }
                            WinitKeyCode::Enter | WinitKeyCode::Space if opt_len > 0 => {
                                let idx = hl_key.get().min(opt_len - 1);
                                sel_key.set_if_changed(idx);
                                if let Some(ref cb) = on_change_key {
                                    cb(idx);
                                }
                                open_key.set(false);
                                true
                            }
                            _ => false,
                        }
                    }));
                });

                // 2. Floating popup menu card at z_index = 50
                let (inset_left, inset_right) = if self.align_right {
                    (LengthPercentageAuto::Auto, LengthPercentageAuto::Length(0.0))
                } else if self.popup_min_width.is_some() {
                    (LengthPercentageAuto::Length(0.0), LengthPercentageAuto::Auto)
                } else {
                    (
                        LengthPercentageAuto::Length(0.0),
                        LengthPercentageAuto::Length(0.0),
                    )
                };
                let popup_min_w = self.popup_min_width.unwrap_or(0.0);
                let popup_style = Style {
                    display: Display::Flex,
                    position: Position::Absolute,
                    flex_direction: FlexDirection::Column,
                    align_items: Some(AlignItems::Stretch),
                    inset: Rect {
                        left: inset_left,
                        right: inset_right,
                        top: LengthPercentageAuto::Length(self.trigger_h + 4.0),
                        bottom: LengthPercentageAuto::Auto,
                    },
                    min_size: Size {
                        width: if popup_min_w > 0.0 {
                            Dimension::Length(popup_min_w)
                        } else {
                            Dimension::Percent(1.0)
                        },
                        height: Dimension::Auto,
                    },
                    padding: Edges::all(4.0).to_taffy_lp(),
                    gap: Size {
                        width: LengthPercentage::Length(0.0),
                        height: LengthPercentage::Length(2.0),
                    },
                    ..Default::default()
                };
                let popup_layout = hctx.layout.new_node(popup_style, &[]);
                let popup_box_prop = Property::derived({
                    let theme = theme.clone();
                    move || {
                        let t = theme.get();
                        BoxStyle {
                            background: t.bg_elevated,
                            border_color: if t.is_dark {
                                Color::rgba(1.0, 1.0, 1.0, 0.10)
                            } else {
                                t.border
                            },
                            border_width: 1.0,
                            corner_radius: t.radius_md,
                            shadow_blur: 20.0,
                            shadow_color: Color::rgba(
                                0.0,
                                0.0,
                                0.0,
                                if t.is_dark { 0.50 } else { 0.16 },
                            ),
                            shadow_offset: [0.0, 8.0],
                            ..Default::default()
                        }
                    }
                });
                let popup_id = hctx.add_node(
                    Some(popup_layout),
                    Some(Visual::Box(with_property(&popup_box_prop, |b| *b))),
                );
                bind_visual_property(
                    &hctx.scope,
                    &popup_box_prop,
                    popup_id,
                    hctx.ui_updates.clone(),
                    |b, v| *v = Visual::Box(*b),
                );
                hctx.configure_node(popup_id, |n| {
                    n.z_index = 50;
                    n.escape_clip = true;
                });

                // Build option rows (auto-scrolls smoothly when tall)
                let est_row_h: f32 = items
                    .iter()
                    .map(|o| if o.description.is_some() { 48.0 } else { 32.0 })
                    .sum();
                let needs_scroll = est_row_h > self.max_popup_height;

                let mut rows_col = Column::new()
                    .spacing(2.0)
                    .align_items(crate::style::Align::Stretch);

                let cur_sel = hctx.runtime.untrack(|| self.selected.get());
                let item_font = self.font_size.clamp(11.5, 13.0);

                for (idx, opt) in items.into_iter().enumerate() {
                    let is_selected = cur_sel == idx;
                    rows_col = rows_col.push(SelectRowWidget {
                        idx,
                        opt,
                        is_selected,
                        font_size: item_font,
                        selected: self.selected.clone(),
                        highlighted: self.highlighted.clone(),
                        open: self.open.clone(),
                        on_change: self.on_change.clone(),
                    });
                }

                {
                    let mut pctx = hctx.with_parent(popup_id);
                    if needs_scroll {
                        ScrollView::new(rows_col.width(Length::Percent(100.0)))
                            .width(Length::Auto)
                            .height(Length::Px(self.max_popup_height))
                            .mount(&mut pctx);
                    } else {
                        rows_col.mount(&mut pctx);
                    }
                }

                hctx.tree.sync_layout_children(popup_id, hctx.layout);
                host_id
            }
        }

        struct SelectRowWidget {
            idx: usize,
            opt: SelectOption,
            is_selected: bool,
            font_size: f32,
            selected: Signal<usize>,
            highlighted: Signal<usize>,
            open: Signal<bool>,
            on_change: Option<Rc<dyn Fn(usize) + 'static>>,
        }

        impl Widget for SelectRowWidget {
            fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
                let idx = self.idx;
                let theme = ctx.theme.clone();
                let hov = ctx.scope.create_signal(false);

                let row_style = Style {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Row,
                    align_items: Some(AlignItems::Center),
                    align_self: Some(AlignSelf::Stretch),
                    justify_content: Some(JustifyContent::SpaceBetween),
                    padding: Edges::xy(10.0, if self.opt.description.is_some() { 7.0 } else { 6.5 })
                        .to_taffy_lp(),
                    gap: Size {
                        width: LengthPercentage::Length(10.0),
                        height: LengthPercentage::Length(0.0),
                    },
                    size: Size {
                        width: Dimension::Auto,
                        height: Dimension::Auto,
                    },
                    ..Default::default()
                };
                let row_layout = ctx.layout.new_node(row_style, &[]);

                let row_box = Property::derived({
                    let theme = theme.clone();
                    let sel = self.selected.clone();
                    let hl = self.highlighted.clone();
                    let hov = hov.clone();
                    move || {
                        let t = theme.get();
                        let is_sel = sel.get() == idx;
                        let is_hl = hl.get() == idx;
                        let bg = if hov.get() || is_hl {
                            t.bg_hover
                        } else if is_sel {
                            t.accent_subtle
                        } else {
                            Color::TRANSPARENT
                        };
                        BoxStyle {
                            background: bg,
                            corner_radius: t.radius_sm,
                            ..Default::default()
                        }
                    }
                });

                let row_id = ctx.add_node(
                    Some(row_layout),
                    Some(Visual::Box(with_property(&row_box, |b| *b))),
                );
                bind_visual_property(
                    &ctx.scope,
                    &row_box,
                    row_id,
                    ctx.ui_updates.clone(),
                    |b, v| *v = Visual::Box(*b),
                );
                ctx.configure_node(row_id, |n| {
                    n.cursor = CursorIcon::Pointer;
                });

                let sel_click = self.selected.clone();
                let open_click = self.open.clone();
                let on_change_click = self.on_change.clone();
                let hov_cb = hov.clone();
                let hl_hov = self.highlighted.clone();
                ctx.set_event_handlers(row_id, |h| {
                    h.on_hover_change = Some(Rc::new(move |v| {
                        hov_cb.set_if_changed(v);
                        if v {
                            hl_hov.set_if_changed(idx);
                        }
                    }));
                    h.on_click = Some(Rc::new(move || {
                        sel_click.set_if_changed(idx);
                        if let Some(ref cb) = on_change_click {
                            cb(idx);
                        }
                        open_click.set(false);
                    }));
                });

                {
                    let mut rctx = ctx.with_parent(row_id);
                    if let Some(ref desc) = self.opt.description {
                        let col = Column::new()
                            .spacing(1.5)
                            .flex_grow(1.0)
                            .push(
                                Text::new(self.opt.label.clone())
                                    .size(self.font_size)
                                    .weight(if self.is_selected {
                                        FontWeight::SemiBold
                                    } else {
                                        FontWeight::Normal
                                    })
                                    .nowrap(),
                            )
                            .push(
                                Text::new(desc.clone())
                                    .size((self.font_size - 1.5).max(10.0))
                                    .secondary()
                                    .nowrap(),
                            );
                        col.mount(&mut rctx);
                    } else {
                        Text::new(self.opt.label.clone())
                            .size(self.font_size)
                            .weight(if self.is_selected {
                                FontWeight::SemiBold
                            } else {
                                FontWeight::Normal
                            })
                            .nowrap()
                            .flex_grow(1.0)
                            .mount(&mut rctx);
                    }

                    if let Some(ref badge) = self.opt.badge {
                        let b_fg = Property::derived({
                            let theme = theme.clone();
                            move || theme.get().text_muted
                        });
                        Text::new(badge.clone())
                            .size(10.5)
                            .mono()
                            .color(b_fg)
                            .nowrap()
                            .mount(&mut rctx);
                    }

                    if self.is_selected {
                        let chk_layout = rctx.layout.new_node(
                            Style {
                                size: Size {
                                    width: Dimension::Length(13.0),
                                    height: Dimension::Length(13.0),
                                },
                                flex_shrink: 0.0,
                                ..Default::default()
                            },
                            &[],
                        );
                        let chk_id = rctx.add_node(Some(chk_layout), None);
                        let theme_chk = theme.clone();
                        rctx.configure_node(chk_id, |n| {
                            n.custom_paint =
                                Some(Rc::new(move |rect, clip_phys, scale, _ts, scene| {
                                    scene.push_checkmark(
                                        rect.x,
                                        rect.y,
                                        rect.width,
                                        rect.height,
                                        1.8,
                                        theme_chk.get().accent,
                                        clip_phys,
                                        scale,
                                    );
                                }));
                        });
                    }
                }
                ctx.tree.sync_layout_children(row_id, ctx.layout);
                row_id
            }
        }

        struct PopupView {
            selected: Signal<usize>,
            open: Signal<bool>,
            highlighted: Signal<usize>,
            options: Property<Vec<SelectOption>>,
            on_change: Option<Rc<dyn Fn(usize) + 'static>>,
            trigger_h: f32,
            font_size: f32,
            popup_min_width: Option<f32>,
            max_popup_height: f32,
            align_right: bool,
        }

        impl View for PopupView {
            type Body = DropdownOverlay;
            fn body(&self) -> Self::Body {
                DropdownOverlay {
                    selected: self.selected.clone(),
                    open: self.open.clone(),
                    highlighted: self.highlighted.clone(),
                    options: self.options.clone(),
                    on_change: self.on_change.clone(),
                    trigger_h: self.trigger_h,
                    font_size: self.font_size,
                    popup_min_width: self.popup_min_width,
                    max_popup_height: self.max_popup_height,
                    align_right: self.align_right,
                }
            }
        }

        {
            let mut popup_ctx = ctx.with_parent(root_id);
            let sel = self.selected.clone();
            let op = open.clone();
            let hl = highlighted.clone();
            let opts = options_prop.clone();
            let oc = on_change.clone();
            let popup_min_w = self.popup_min_width;
            let max_h = self.max_popup_height;
            let align_r = self.align_right;
            When::new(
                open,
                move || PopupView {
                    selected: sel.clone(),
                    open: op.clone(),
                    highlighted: hl.clone(),
                    options: opts.clone(),
                    on_change: oc.clone(),
                    trigger_h,
                    font_size,
                    popup_min_width: popup_min_w,
                    max_popup_height: max_h,
                    align_right: align_r,
                },
                || EmptyView,
            )
            .mount(&mut popup_ctx);
        }

        ctx.tree.sync_layout_children(root_id, ctx.layout);
        root_id
    }
}
