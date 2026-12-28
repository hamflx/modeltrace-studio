use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use taffy::prelude::*;
use winit::keyboard::KeyCode as WinitKeyCode;

use crate::{
    clipboard,
    focus::{FocusCommand, FocusHandle},
    input::KeyEventKind,
    property::{
        bind_layout_property, bind_property, bind_visual_property, with_property, IntoProperty,
        Property,
    },
    reactive::Signal,
    scene::intersect_clip,
    style::{BoxStyle, Color, CursorIcon, Length},
    text::{FontWeight, TextConfig},
    widget::{Visual, Widget, WidgetContext, WidgetId},
};

const MAX_UNDO_HISTORY: usize = 100;

#[derive(Default)]
struct UndoHistory {
    undo: Vec<(String, usize)>,
    redo: Vec<(String, usize)>,
}

impl UndoHistory {
    fn push(&mut self, prev_text: String, prev_caret: usize) {
        if let Some((last_text, _)) = self.undo.last() {
            if last_text == &prev_text {
                return;
            }
        }
        self.undo.push((prev_text, prev_caret));
        if self.undo.len() > MAX_UNDO_HISTORY {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn undo(&mut self, cur_text: String, cur_caret: usize) -> Option<(String, usize)> {
        let prev = self.undo.pop()?;
        self.redo.push((cur_text, cur_caret));
        Some(prev)
    }

    fn redo(&mut self, cur_text: String, cur_caret: usize) -> Option<(String, usize)> {
        let next = self.redo.pop()?;
        self.undo.push((cur_text, cur_caret));
        Some(next)
    }
}

#[derive(Clone, Copy)]
enum PendingPointerAction {
    Click { local_x: f32, extend: bool },
    DoubleClick { local_x: f32 },
    Drag { local_x: f32 },
}

/// Production single-line text input with range selection, Shift/drag/double-click
/// selection, word navigation (`Ctrl+Arrows`), word deletion (`Ctrl+Backspace`),
/// native clipboard (`Ctrl+C/X/V`), undo/redo (`Ctrl+Z/Y`), horizontal scroll,
/// placeholder text, IME cursor positioning, and `Enter` submit callback.
pub struct TextInput {
    text: Signal<String>,
    placeholder: Property<String>,
    background: Option<Property<Color>>,
    width: Property<Length>,
    flex_grow: f32,
    on_submit: Option<Rc<dyn Fn(&str) + 'static>>,
    focus_handle: Option<FocusHandle>,
    autofocus: bool,
    tab_index: Option<i32>,
}

impl TextInput {
    pub fn new(text: Signal<String>) -> Self {
        Self {
            text,
            placeholder: Property::Constant(String::new()),
            background: None,
            width: Property::Constant(Length::Percent(100.0)),
            flex_grow: 0.0,
            on_submit: None,
            focus_handle: None,
            autofocus: false,
            tab_index: None,
        }
    }

    pub fn placeholder(mut self, placeholder: impl IntoProperty<String>) -> Self {
        self.placeholder = placeholder.into_property();
        self
    }

    pub fn background(mut self, color: impl IntoProperty<Color>) -> Self {
        self.background = Some(color.into_property());
        self
    }

    pub fn width(mut self, width: impl IntoProperty<Length>) -> Self {
        self.width = width.into_property();
        self
    }

    pub fn flex_grow(mut self, grow: f32) -> Self {
        self.flex_grow = grow;
        self
    }

    pub fn on_submit(mut self, f: impl Fn(&str) + 'static) -> Self {
        self.on_submit = Some(Rc::new(f));
        self
    }

    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    pub fn autofocus(mut self, autofocus: bool) -> Self {
        self.autofocus = autofocus;
        self
    }

    pub fn tab_index(mut self, index: i32) -> Self {
        self.tab_index = Some(index);
        self
    }
}

fn clamp_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn prev_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = clamp_boundary(s, idx);
    if i == 0 {
        return 0;
    }
    i -= 1;
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn next_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = clamp_boundary(s, idx);
    if i >= s.len() {
        return s.len();
    }
    i += 1;
    while i < s.len() && !s.is_char_boundary(i) {
        i += 1;
    }
    i
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn prev_word_boundary(s: &str, idx: usize) -> usize {
    let pos = clamp_boundary(s, idx);
    let prefix = &s[..pos];
    let mut chars = prefix.char_indices().rev().peekable();
    // Skip trailing whitespace / punctuation.
    while let Some(&(_, c)) = chars.peek() {
        if is_word_char(c) {
            break;
        }
        chars.next();
    }
    let mut boundary = 0;
    for (i, c) in chars {
        if !is_word_char(c) {
            boundary = i + c.len_utf8();
            break;
        }
    }
    boundary
}

fn next_word_boundary(s: &str, idx: usize) -> usize {
    let pos = clamp_boundary(s, idx);
    let suffix = &s[pos..];
    let mut chars = suffix.char_indices().peekable();
    while let Some(&(_, c)) = chars.peek() {
        if is_word_char(c) {
            break;
        }
        chars.next();
    }
    for (i, c) in chars {
        if !is_word_char(c) {
            return pos + i;
        }
    }
    s.len()
}

fn word_bounds_at(s: &str, idx: usize) -> (usize, usize) {
    if s.is_empty() {
        return (0, 0);
    }
    let pos = clamp_boundary(s, idx);
    let probe = if pos < s.len() {
        pos
    } else {
        prev_char_boundary(s, pos)
    };
    let target_word = s[probe..].chars().next().map(is_word_char).unwrap_or(false);

    let mut start = probe;
    while start > 0 {
        let p = prev_char_boundary(s, start);
        let ch = s[p..start].chars().next().unwrap();
        if is_word_char(ch) != target_word {
            break;
        }
        start = p;
    }

    let mut end = next_char_boundary(s, probe);
    while end < s.len() {
        let n = next_char_boundary(s, end);
        let ch = s[end..n].chars().next().unwrap();
        if is_word_char(ch) != target_word {
            break;
        }
        end = n;
    }

    (start, end)
}

fn selection_range(s: &str, caret: usize, anchor: Option<usize>) -> Option<(usize, usize)> {
    let a = clamp_boundary(s, anchor?);
    let c = clamp_boundary(s, caret);
    if a == c {
        None
    } else {
        Some((a.min(c), a.max(c)))
    }
}

impl Widget for TextInput {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let style = Style {
            display: Display::Flex,
            flex_grow: self.flex_grow,
            flex_shrink: 1.0,
            size: Size {
                width: with_property(&self.width, |l| l.to_taffy()),
                height: Dimension::Length(36.0),
            },
            min_size: Size {
                width: Dimension::Length(80.0),
                height: Dimension::Length(36.0),
            },
            ..Default::default()
        };

        let layout_node = ctx.layout.new_node(style, &[]);

        let focused = ctx.scope.create_signal(false);
        let hovered = ctx.scope.create_signal(false);
        let initial_len = ctx.runtime.untrack(|| self.text.with(|s| s.len()));
        let caret = ctx.scope.create_signal(initial_len);
        let anchor: Signal<Option<usize>> = ctx.scope.create_signal(None);
        let scroll_x = Rc::new(Cell::new(0.0f32));
        let dragging = Rc::new(Cell::new(false));
        let pending_action: Rc<Cell<Option<PendingPointerAction>>> = Rc::new(Cell::new(None));
        let last_click: Rc<Cell<Option<(Instant, f32)>>> = Rc::new(Cell::new(None));
        let history = Rc::new(RefCell::new(UndoHistory::default()));

        let initial_text = ctx.runtime.untrack(|| self.text.get_cloned());
        let initial_placeholder = with_property(&self.placeholder, |p| p.clone());

        let text_cfg = TextConfig {
            font_size: 14.0,
            line_height_ratio: 1.35,
            weight: FontWeight::Normal,
            wrap: false,
            ..Default::default()
        };
        let value_layout_id = ctx
            .text_system
            .create_layout_with_config(&initial_text, text_cfg.clone());
        let placeholder_layout_id = ctx
            .text_system
            .create_layout_with_config(&initial_placeholder, text_cfg);

        {
            let ui_cleanup = ctx.ui_updates.clone();
            ctx.scope.on_cleanup(move || {
                ui_cleanup.update_text_layout(value_layout_id, move |ts| {
                    ts.remove_layout(value_layout_id);
                    ts.remove_layout(placeholder_layout_id);
                });
            });
        }

        // Keep cosmic-text buffer in sync with reactive text signal.
        {
            let text_sig = self.text.clone();
            let caret_sig = caret.clone();
            let anchor_sig = anchor.clone();
            let ui = ctx.ui_updates.clone();
            ctx.scope.create_effect(move || {
                let s = text_sig.get_cloned();
                let len = s.len();
                let cur_caret = caret_sig.get();
                if cur_caret > len || !s.is_char_boundary(cur_caret) {
                    caret_sig.set(len);
                }
                if let Some(a) = anchor_sig.get() {
                    if a > len || !s.is_char_boundary(a) {
                        anchor_sig.set(None);
                    }
                }
                ui.update_text_layout(value_layout_id, move |ts| {
                    ts.update_text(value_layout_id, &s);
                });
            });
        }

        if !self.placeholder.is_constant() {
            let ui = ctx.ui_updates.clone();
            bind_property(&ctx.scope, &self.placeholder, move |p| {
                let p = p.clone();
                ui.update_text_layout(placeholder_layout_id, move |ts| {
                    ts.update_text(placeholder_layout_id, &p);
                });
            });
        }

        // Redraw on caret / selection / focus / theme changes.
        {
            let caret_sig = caret.clone();
            let anchor_sig = anchor.clone();
            let foc_sig = focused.clone();
            let theme = ctx.theme.clone();
            let ui = ctx.ui_updates.clone();
            ctx.scope.create_effect(move || {
                let _ = (caret_sig.get(), anchor_sig.get(), foc_sig.get(), theme.get());
                ui.request_redraw();
            });
        }

        let theme = ctx.theme.clone();
        let custom_bg = self.background.clone();
        let box_style_prop = Property::derived({
            let theme = theme.clone();
            let focused = focused.clone();
            let hovered = hovered.clone();
            let custom_bg = custom_bg.clone();
            move || {
                let t = theme.get();
                let bg = match &custom_bg {
                    Some(p) => with_property(p, |c| *c),
                    None => t.bg_input,
                };
                let (border_color, border_width) = if focused.get() {
                    (t.border_focus, 1.5)
                } else if hovered.get() {
                    (t.text_muted, 1.0)
                } else {
                    (t.border, 1.0)
                };
                BoxStyle {
                    background: bg,
                    border_color,
                    border_width,
                    corner_radius: t.radius_sm,
                    ..Default::default()
                }
            }
        });

        let initial_box = with_property(&box_style_prop, |b| *b);
        let id = ctx.add_node(Some(layout_node), Some(Visual::Box(initial_box)));

        if !self.width.is_constant() {
            bind_layout_property(
                &ctx.scope,
                &self.width,
                layout_node,
                ctx.ui_updates.clone(),
                |w, style| style.size.width = w.to_taffy(),
            );
        }

        bind_visual_property(
            &ctx.scope,
            &box_style_prop,
            id,
            ctx.ui_updates.clone(),
            |b, visual| {
                *visual = Visual::Box(*b);
            },
        );

        let pad_x = 10.0f32;
        let text_paint = self.text.clone();
        let caret_paint = caret.clone();
        let anchor_paint = anchor.clone();
        let foc_paint = focused.clone();
        let theme_paint = theme.clone();
        let scroll_paint = scroll_x.clone();
        let action_paint = pending_action.clone();
        let window_paint = ctx.window.clone();

        ctx.configure_node(id, |node| {
            node.focusable = true;
            node.autofocus = self.autofocus;
            node.tab_index = self.tab_index;
            node.focus_handle = self.focus_handle.clone();
            node.cursor = CursorIcon::Text;
            node.clip = true;
            node.custom_paint = Some(Rc::new(move |rect, clip_phys, scale, ts, scene| {
                let t = theme_paint.get();
                let inner_x = rect.x + pad_x;
                let inner_w = (rect.width - pad_x * 2.0).max(4.0);
                let line_h = 19.0;
                let text_y = rect.y + ((rect.height - line_h) * 0.5).max(0.0);

                let current_text = text_paint.get_cloned();

                // Resolve deferred pointer click/drag/double-click using proportional glyph positions.
                if let Some(action) = action_paint.take() {
                    match action {
                        PendingPointerAction::Click { local_x, extend } => {
                            let idx = ts.byte_index_for_x(value_layout_id, local_x);
                            if extend {
                                if anchor_paint.get().is_none() {
                                    anchor_paint.set(Some(caret_paint.get()));
                                }
                            } else {
                                anchor_paint.set(Some(idx));
                            }
                            caret_paint.set(idx);
                        }
                        PendingPointerAction::Drag { local_x } => {
                            let idx = ts.byte_index_for_x(value_layout_id, local_x);
                            if anchor_paint.get().is_none() {
                                anchor_paint.set(Some(caret_paint.get()));
                            }
                            caret_paint.set(idx);
                        }
                        PendingPointerAction::DoubleClick { local_x } => {
                            let idx = ts.byte_index_for_x(value_layout_id, local_x);
                            let (ws, we) = word_bounds_at(&current_text, idx);
                            anchor_paint.set(Some(ws));
                            caret_paint.set(we);
                        }
                    }
                }

                let inner_clip_phys = intersect_clip(
                    clip_phys,
                    [
                        (inner_x - 1.0) * scale,
                        rect.y * scale,
                        (inner_x + inner_w + 1.0) * scale,
                        (rect.y + rect.height) * scale,
                    ],
                );

                let is_focused = foc_paint.get();

                if current_text.is_empty() {
                    scroll_paint.set(0.0);
                    ts.emit_glyph_quads(
                        placeholder_layout_id,
                        inner_x,
                        text_y,
                        inner_w,
                        line_h,
                        t.text_muted,
                        inner_clip_phys,
                        scale,
                        scene,
                    );
                    if is_focused {
                        let caret_h = 18.0;
                        let caret_y = rect.y + (rect.height - caret_h) * 0.5;
                        scene.push_rect(
                            inner_x,
                            caret_y,
                            1.75,
                            caret_h,
                            t.accent,
                            inner_clip_phys,
                            scale,
                        );
                        window_paint.set_ime_cursor_area(inner_x, caret_y, 2.0, caret_h);
                    }
                    return;
                }

                let c_idx = clamp_boundary(&current_text, caret_paint.get());
                let caret_x_rel = ts.caret_x_for_byte_index(value_layout_id, c_idx);
                let mut sx = scroll_paint.get();
                if caret_x_rel - sx > inner_w - 3.0 {
                    sx = (caret_x_rel - inner_w + 6.0).max(0.0);
                } else if caret_x_rel - sx < 0.0 {
                    sx = caret_x_rel.max(0.0);
                }
                scroll_paint.set(sx);

                // Draw selection range highlight if active.
                if is_focused {
                    if let Some((s0, s1)) =
                        selection_range(&current_text, c_idx, anchor_paint.get())
                    {
                        let x0 = ts.caret_x_for_byte_index(value_layout_id, s0);
                        let x1 = ts.caret_x_for_byte_index(value_layout_id, s1);
                        scene.push_box(
                            inner_x + x0 - sx,
                            rect.y + 6.0,
                            (x1 - x0).max(2.0),
                            (rect.height - 12.0).max(10.0),
                            &BoxStyle {
                                background: t.accent.with_alpha(0.32),
                                corner_radius: 3.0,
                                ..Default::default()
                            },
                            inner_clip_phys,
                            scale,
                        );
                    }
                }

                ts.emit_glyph_quads(
                    value_layout_id,
                    inner_x - sx,
                    text_y,
                    inner_w + sx + 100.0,
                    line_h,
                    t.text_primary,
                    inner_clip_phys,
                    scale,
                    scene,
                );

                if is_focused {
                    let caret_h = 18.0;
                    let caret_y = rect.y + (rect.height - caret_h) * 0.5;
                    let caret_screen_x = inner_x + caret_x_rel - sx;
                    scene.push_rect(
                        caret_screen_x,
                        caret_y,
                        1.75,
                        caret_h,
                        t.accent,
                        inner_clip_phys,
                        scale,
                    );
                    window_paint.set_ime_cursor_area(caret_screen_x, caret_y, 2.0, caret_h);
                }

                // Authentic Windows 11 Fluent 2 TextBox bottom accent bar.
                if t.platform == crate::platform::PlatformStyle::Windows {
                    let bar_h = if is_focused { 2.0 } else { 1.0 };
                    let bar_color = if is_focused {
                        t.accent
                    } else {
                        t.text_muted.with_alpha(0.45)
                    };
                    scene.push_box(
                        rect.x + 2.0,
                        rect.y + rect.height - bar_h,
                        (rect.width - 4.0).max(0.0),
                        bar_h,
                        &BoxStyle {
                            background: bar_color,
                            corner_radius: 1.0,
                            ..Default::default()
                        },
                        clip_phys,
                        scale,
                    );
                }
            }));
        });

        if let Some(ref handle) = self.focus_handle {
            handle.bind(id, ctx.focus_commands.clone(), ctx.ui_updates.clone());
            let h = handle.clone();
            ctx.scope.on_cleanup(move || h.unbind());
        }
        if self.autofocus {
            ctx.focus_commands.push(FocusCommand::Focus(id));
        }

        let hov_sig = hovered.clone();
        let foc_sig = focused.clone();
        let anchor_blur = anchor.clone();

        let scroll_down = scroll_x.clone();
        let drag_down = dragging.clone();
        let action_down = pending_action.clone();
        let last_click_down = last_click.clone();
        let ui_down = ctx.ui_updates.clone();

        let scroll_move = scroll_x.clone();
        let drag_move = dragging.clone();
        let action_move = pending_action.clone();
        let ui_move = ctx.ui_updates.clone();

        let drag_up = dragging.clone();
        let anchor_up = anchor.clone();
        let caret_up = caret.clone();

        let text_input_sig = self.text.clone();
        let caret_input_sig = caret.clone();
        let anchor_input_sig = anchor.clone();
        let hist_input = history.clone();

        let text_key_sig = self.text.clone();
        let caret_key_sig = caret.clone();
        let anchor_key_sig = anchor.clone();
        let hist_key = history.clone();
        let on_submit = self.on_submit.clone();

        let insert_text = {
            let text_sig = text_input_sig.clone();
            let caret_sig = caret_input_sig.clone();
            let anchor_sig = anchor_input_sig.clone();
            let hist = hist_input.clone();
            Rc::new(move |inserted: &str| {
                let clean: String = inserted
                    .chars()
                    .filter(|c| !c.is_control())
                    .collect();
                if clean.is_empty() {
                    return false;
                }
                let cur_text = text_sig.get_cloned();
                let cur_caret = caret_sig.get();
                let cur_anchor = anchor_sig.get();
                hist.borrow_mut().push(cur_text.clone(), cur_caret);

                let mut new_caret = 0usize;
                text_sig.update(|s| {
                    if let Some((start, end)) = selection_range(s, cur_caret, cur_anchor) {
                        s.replace_range(start..end, &clean);
                        new_caret = start + clean.len();
                    } else {
                        let pos = clamp_boundary(s, cur_caret);
                        s.insert_str(pos, &clean);
                        new_caret = pos + clean.len();
                    }
                });
                anchor_sig.set(None);
                caret_sig.set(new_caret);
                true
            })
        };

        let insert_for_paste = insert_text.clone();

        ctx.set_event_handlers(id, |h| {
            h.on_hover_change = Some(Rc::new(move |v| {
                hov_sig.set_if_changed(v);
            }));

            h.on_focus_change = Some(Rc::new(move |v| {
                foc_sig.set_if_changed(v);
                if !v {
                    anchor_blur.set(None);
                }
            }));

            h.on_pointer_down = Some(Rc::new(move |ev, rect| {
                let local_x = ((ev.position.x - (rect.x + pad_x)) + scroll_down.get()).max(0.0);
                let now = Instant::now();
                let is_double = last_click_down.get().is_some_and(|(prev_t, prev_x)| {
                    now.duration_since(prev_t).as_millis() <= 350
                        && (prev_x - ev.position.x).abs() <= 6.0
                });

                if is_double {
                    last_click_down.set(None);
                    drag_down.set(false);
                    action_down.set(Some(PendingPointerAction::DoubleClick { local_x }));
                } else {
                    last_click_down.set(Some((now, ev.position.x)));
                    drag_down.set(true);
                    action_down.set(Some(PendingPointerAction::Click {
                        local_x,
                        extend: ev.modifiers.shift,
                    }));
                }
                ui_down.request_redraw();
                true // Capture pointer for smooth drag selection.
            }));

            h.on_pointer_move = Some(Rc::new(move |ev, rect| {
                if drag_move.get() {
                    let local_x =
                        ((ev.position.x - (rect.x + pad_x)) + scroll_move.get()).max(0.0);
                    action_move.set(Some(PendingPointerAction::Drag { local_x }));
                    ui_move.request_redraw();
                }
            }));

            h.on_pointer_up = Some(Rc::new(move |_ev, _rect| {
                drag_up.set(false);
                if anchor_up.get() == Some(caret_up.get()) {
                    anchor_up.set(None);
                }
            }));

            h.on_text_input = Some(insert_text);

            h.on_key_event = Some(Rc::new(move |ev| {
                if ev.kind != KeyEventKind::Down {
                    return false;
                }

                let cmd = ev.modifiers.command();
                let shift = ev.modifiers.shift;

                // Command shortcuts: Ctrl/Cmd + A / C / X / V / Z / Y
                if cmd {
                    match ev.key_code.0 {
                        WinitKeyCode::KeyA => {
                            let len = text_key_sig.with(|s| s.len());
                            if len > 0 {
                                anchor_key_sig.set(Some(0));
                                caret_key_sig.set(len);
                            }
                            return true;
                        }
                        WinitKeyCode::KeyC => {
                            let cur_text = text_key_sig.get_cloned();
                            if let Some((start, end)) =
                                selection_range(&cur_text, caret_key_sig.get(), anchor_key_sig.get())
                            {
                                clipboard::set_text(&cur_text[start..end]);
                            }
                            return true;
                        }
                        WinitKeyCode::KeyX => {
                            let cur_text = text_key_sig.get_cloned();
                            let cur_caret = caret_key_sig.get();
                            if let Some((start, end)) =
                                selection_range(&cur_text, cur_caret, anchor_key_sig.get())
                            {
                                clipboard::set_text(&cur_text[start..end]);
                                hist_key.borrow_mut().push(cur_text, cur_caret);
                                text_key_sig.update(|s| s.replace_range(start..end, ""));
                                anchor_key_sig.set(None);
                                caret_key_sig.set(start);
                            }
                            return true;
                        }
                        WinitKeyCode::KeyV => {
                            if let Some(pasted) = clipboard::get_text() {
                                insert_for_paste(&pasted);
                            }
                            return true;
                        }
                        WinitKeyCode::KeyZ => {
                            let cur_text = text_key_sig.get_cloned();
                            let cur_caret = caret_key_sig.get();
                            let target = if shift {
                                hist_key.borrow_mut().redo(cur_text, cur_caret)
                            } else {
                                hist_key.borrow_mut().undo(cur_text, cur_caret)
                            };
                            if let Some((restored_text, restored_caret)) = target {
                                text_key_sig.set(restored_text);
                                anchor_key_sig.set(None);
                                caret_key_sig.set(restored_caret);
                            }
                            return true;
                        }
                        WinitKeyCode::KeyY => {
                            let cur_text = text_key_sig.get_cloned();
                            let cur_caret = caret_key_sig.get();
                            if let Some((restored_text, restored_caret)) =
                                hist_key.borrow_mut().redo(cur_text, cur_caret)
                            {
                                text_key_sig.set(restored_text);
                                anchor_key_sig.set(None);
                                caret_key_sig.set(restored_caret);
                            }
                            return true;
                        }
                        _ => {}
                    }
                }

                let move_caret = |next_pos: usize| {
                    if shift {
                        if anchor_key_sig.get().is_none() {
                            anchor_key_sig.set(Some(caret_key_sig.get()));
                        }
                    } else {
                        anchor_key_sig.set(None);
                    }
                    caret_key_sig.set(next_pos);
                };

                match ev.key_code.0 {
                    WinitKeyCode::Backspace => {
                        let cur_text = text_key_sig.get_cloned();
                        let cur_caret = caret_key_sig.get();
                        let cur_anchor = anchor_key_sig.get();
                        if let Some((start, end)) = selection_range(&cur_text, cur_caret, cur_anchor)
                        {
                            hist_key.borrow_mut().push(cur_text, cur_caret);
                            text_key_sig.update(|s| s.replace_range(start..end, ""));
                            anchor_key_sig.set(None);
                            caret_key_sig.set(start);
                        } else if cur_caret > 0 {
                            let target = if cmd {
                                prev_word_boundary(&cur_text, cur_caret)
                            } else {
                                prev_char_boundary(&cur_text, cur_caret)
                            };
                            let end = clamp_boundary(&cur_text, cur_caret);
                            hist_key.borrow_mut().push(cur_text, cur_caret);
                            text_key_sig.update(|s| s.replace_range(target..end, ""));
                            caret_key_sig.set(target);
                        }
                        true
                    }
                    WinitKeyCode::Delete => {
                        let cur_text = text_key_sig.get_cloned();
                        let cur_caret = caret_key_sig.get();
                        let cur_anchor = anchor_key_sig.get();
                        if let Some((start, end)) = selection_range(&cur_text, cur_caret, cur_anchor)
                        {
                            hist_key.borrow_mut().push(cur_text, cur_caret);
                            text_key_sig.update(|s| s.replace_range(start..end, ""));
                            anchor_key_sig.set(None);
                            caret_key_sig.set(start);
                        } else if cur_caret < cur_text.len() {
                            let start = clamp_boundary(&cur_text, cur_caret);
                            let target = if cmd {
                                next_word_boundary(&cur_text, start)
                            } else {
                                next_char_boundary(&cur_text, start)
                            };
                            hist_key.borrow_mut().push(cur_text, cur_caret);
                            text_key_sig.update(|s| s.replace_range(start..target, ""));
                        }
                        true
                    }
                    WinitKeyCode::ArrowLeft => {
                        let cur_text = text_key_sig.get_cloned();
                        let cur_caret = caret_key_sig.get();
                        if !shift {
                            if let Some((start, _)) =
                                selection_range(&cur_text, cur_caret, anchor_key_sig.get())
                            {
                                anchor_key_sig.set(None);
                                caret_key_sig.set(start);
                                return true;
                            }
                        }
                        let next = if cmd {
                            prev_word_boundary(&cur_text, cur_caret)
                        } else {
                            prev_char_boundary(&cur_text, cur_caret)
                        };
                        move_caret(next);
                        true
                    }
                    WinitKeyCode::ArrowRight => {
                        let cur_text = text_key_sig.get_cloned();
                        let cur_caret = caret_key_sig.get();
                        if !shift {
                            if let Some((_, end)) =
                                selection_range(&cur_text, cur_caret, anchor_key_sig.get())
                            {
                                anchor_key_sig.set(None);
                                caret_key_sig.set(end);
                                return true;
                            }
                        }
                        let next = if cmd {
                            next_word_boundary(&cur_text, cur_caret)
                        } else {
                            next_char_boundary(&cur_text, cur_caret)
                        };
                        move_caret(next);
                        true
                    }
                    WinitKeyCode::Home => {
                        move_caret(0);
                        true
                    }
                    WinitKeyCode::End => {
                        let len = text_key_sig.with(|s| s.len());
                        move_caret(len);
                        true
                    }
                    WinitKeyCode::Enter => {
                        if let Some(ref submit) = on_submit {
                            let snapshot = text_key_sig.get_cloned();
                            submit(&snapshot);
                        }
                        true
                    }
                    _ => false,
                }
            }));
        });

        id
    }
}
