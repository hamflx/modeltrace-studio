use crate::{
    layout::{LayoutEngine, LayoutRect},
    scene::intersect_clip,
    style::CursorIcon,
    widget::{WidgetId, WidgetTree},
    window::WindowHandle,
};
use winit::event::{
    ElementState, Ime, MouseButton as WinitMouseButton, MouseScrollDelta, TouchPhase, WindowEvent,
};
use winit::keyboard::{KeyCode as WinitKeyCode, ModifiersState, PhysicalKey};

/// Logical point in window coordinates (same space as `LayoutRect`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// Mouse or pointer button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    Other(u16),
}

/// Active keyboard modifier state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub logo: bool,
}

impl Modifiers {
    pub fn from_winit(state: ModifiersState) -> Self {
        Self {
            shift: state.shift_key(),
            ctrl: state.control_key(),
            alt: state.alt_key(),
            logo: state.super_key(),
        }
    }

    /// True if the primary command modifier (Ctrl on Windows/Linux, Logo/Cmd on macOS) is held.
    pub fn command(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.logo
        }
        #[cfg(not(target_os = "macos"))]
        {
            self.ctrl
        }
    }
}

/// High-level UI event.
#[derive(Clone, Debug)]
pub enum UiEvent {
    Pointer(PointerEvent),
    Wheel(WheelEvent),
    Key(KeyEvent),
    TextInput(String),
}

/// Pointer (mouse / touch) event.
#[derive(Clone, Debug)]
pub struct PointerEvent {
    pub kind: PointerEventKind,
    pub position: Point,
    pub button: Option<MouseButton>,
    pub modifiers: Modifiers,
}

/// Kind of pointer event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerEventKind {
    Move,
    Down,
    Up,
    Enter,
    Leave,
}

/// Scroll wheel event (deltas in logical pixels).
#[derive(Clone, Debug)]
pub struct WheelEvent {
    pub delta_x: f32,
    pub delta_y: f32,
    pub position: Point,
    pub modifiers: Modifiers,
}

/// High-level key event.
#[derive(Clone, Debug)]
pub struct KeyEvent {
    pub kind: KeyEventKind,
    pub key_code: KeyCode,
    pub modifiers: Modifiers,
}

/// Kind of key event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyEventKind {
    Down,
    Up,
}

/// Wrapper around winit's physical `KeyCode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyCode(pub WinitKeyCode);

/// Tracks transient input, focus, hover, and pointer capture state inside the runtime.
#[derive(Default)]
pub struct InputState {
    pub pointer_position: Option<Point>,
    pub hovered_path: Vec<WidgetId>,
    pub captured_widget: Option<WidgetId>,
    pub pointer_down_widget: Option<WidgetId>,
    pub pointer_down_path: Vec<WidgetId>,
    pub pointer_down_button: Option<MouseButton>,
    pub focused_widget: Option<WidgetId>,
    /// True when focus moved via keyboard navigation (`Tab`/`Shift+Tab`),
    /// enabling platform-native keyboard `focus-visible` rings.
    pub focus_visible: bool,
    /// Currently active highest-priority trapped `FocusScope` (e.g. open `Modal`).
    pub active_trap: Option<WidgetId>,
    /// Restoration stack recording `(trap_widget_id, previously_focused_widget)`.
    pub focus_restore_stack: Vec<(WidgetId, Option<WidgetId>)>,
    pub modifiers: Modifiers,
    pub last_cursor: CursorIcon,
}

/// Result of a tree-ordered hit test: deepest widget under a point, its global
/// rect, and its ancestry path from root to target.
#[derive(Clone, Debug)]
pub struct HitTestResult {
    pub target: Option<WidgetId>,
    pub target_rect: Option<LayoutRect>,
    pub path: Vec<WidgetId>,
}

impl HitTestResult {
    pub fn empty() -> Self {
        Self {
            target: None,
            target_rect: None,
            path: Vec::new(),
        }
    }
}

/// Map a `winit::event::WindowEvent` to one or more logical-space [`UiEvent`]s.
///
/// Updates `input_state.modifiers` when `WindowEvent::ModifiersChanged` arrives.
pub fn map_window_event(
    event: &WindowEvent,
    input_state: &mut InputState,
    scale_factor: f32,
) -> Vec<UiEvent> {
    let scale = scale_factor.max(0.5);
    match event {
        WindowEvent::ModifiersChanged(mods) => {
            input_state.modifiers = Modifiers::from_winit(mods.state());
            Vec::new()
        }
        WindowEvent::CursorMoved { position, .. } => {
            let position = Point {
                x: position.x as f32 / scale,
                y: position.y as f32 / scale,
            };
            vec![UiEvent::Pointer(PointerEvent {
                kind: PointerEventKind::Move,
                position,
                button: None,
                modifiers: input_state.modifiers,
            })]
        }
        WindowEvent::CursorLeft { .. } => {
            vec![UiEvent::Pointer(PointerEvent {
                kind: PointerEventKind::Leave,
                position: input_state.pointer_position.unwrap_or_default(),
                button: None,
                modifiers: input_state.modifiers,
            })]
        }
        WindowEvent::MouseInput { state, button, .. } => {
            let kind = match state {
                ElementState::Pressed => PointerEventKind::Down,
                ElementState::Released => PointerEventKind::Up,
            };
            let button = Some(map_mouse_button(*button));
            vec![UiEvent::Pointer(PointerEvent {
                kind,
                position: input_state.pointer_position.unwrap_or_default(),
                button,
                modifiers: input_state.modifiers,
            })]
        }
        WindowEvent::MouseWheel { delta, .. } => {
            const LINE_PIXELS: f32 = 42.0;
            let (dx, dy) = match delta {
                MouseScrollDelta::LineDelta(x, y) => (*x * LINE_PIXELS, *y * LINE_PIXELS),
                MouseScrollDelta::PixelDelta(pos) => {
                    (pos.x as f32 / scale, pos.y as f32 / scale)
                }
            };
            vec![UiEvent::Wheel(WheelEvent {
                delta_x: dx,
                delta_y: dy,
                position: input_state.pointer_position.unwrap_or_default(),
                modifiers: input_state.modifiers,
            })]
        }
        WindowEvent::KeyboardInput { event, .. } => {
            let mut out = Vec::new();
            let kind = match event.state {
                ElementState::Pressed => KeyEventKind::Down,
                ElementState::Released => KeyEventKind::Up,
            };
            if let PhysicalKey::Code(code) = event.physical_key {
                out.push(UiEvent::Key(KeyEvent {
                    kind,
                    key_code: KeyCode(code),
                    modifiers: input_state.modifiers,
                }));
            }
            // Extract printable text from normal key presses (when not holding Ctrl/Alt/Logo).
            if event.state == ElementState::Pressed
                && !input_state.modifiers.ctrl
                && !input_state.modifiers.alt
                && !input_state.modifiers.logo
            {
                if let Some(ref text) = event.text {
                    let printable: String = text
                        .chars()
                        .filter(|c| !c.is_control())
                        .collect();
                    if !printable.is_empty() {
                        out.push(UiEvent::TextInput(printable));
                    }
                }
            }
            out
        }
        WindowEvent::Touch(touch) => {
            let position = Point {
                x: touch.location.x as f32 / scale,
                y: touch.location.y as f32 / scale,
            };
            let kind = match touch.phase {
                TouchPhase::Started => PointerEventKind::Down,
                TouchPhase::Moved => PointerEventKind::Move,
                TouchPhase::Ended | TouchPhase::Cancelled => PointerEventKind::Up,
            };
            vec![UiEvent::Pointer(PointerEvent {
                kind,
                position,
                button: Some(MouseButton::Left),
                modifiers: input_state.modifiers,
            })]
        }
        WindowEvent::Ime(Ime::Commit(text)) => {
            let printable: String = text.chars().filter(|c| !c.is_control()).collect();
            if printable.is_empty() {
                Vec::new()
            } else {
                vec![UiEvent::TextInput(printable)]
            }
        }
        _ => Vec::new(),
    }
}

/// Set or clear keyboard focus, invoking `on_focus_change` hooks and synchronizing
/// any attached [`FocusHandle`](crate::focus::FocusHandle) on old & new widgets.
pub fn set_focus(
    new_focus: Option<WidgetId>,
    input_state: &mut InputState,
    tree: &WidgetTree,
) {
    let old = input_state.focused_widget.filter(|id| tree.is_alive(*id));
    let next = new_focus.filter(|id| tree.is_alive(*id));
    if old == next {
        input_state.focused_widget = next;
        return;
    }

    input_state.focused_widget = next;

    if let Some(old_id) = old {
        if let Some(handle) = tree.get(old_id).and_then(|n| n.focus_handle.clone()) {
            handle.set_focused_state(false);
        }
        if let Some(cb) = tree
            .get(old_id)
            .and_then(|n| n.handlers.on_focus_change.clone())
        {
            cb(false);
        }
    }
    if let Some(next_id) = next {
        if let Some(handle) = tree.get(next_id).and_then(|n| n.focus_handle.clone()) {
            handle.set_focused_state(true);
        }
        if let Some(cb) = tree
            .get(next_id)
            .and_then(|n| n.handlers.on_focus_change.clone())
        {
            cb(true);
        }
    }
}

/// Reconcile trapped `FocusScope`s (automatic initial focus + restore stack on unmount)
/// and drain programmatic [`FocusCommandQueue`](crate::focus::FocusCommandQueue) requests.
pub fn reconcile_focus(
    input_state: &mut InputState,
    focus_commands: &crate::focus::FocusCommandQueue,
    tree: &WidgetTree,
) {
    if let Some(id) = input_state.focused_widget {
        if !tree.is_alive(id) {
            input_state.focused_widget = None;
        }
    }

    let current_trap = crate::focus::find_active_focus_trap(tree);
    if current_trap != input_state.active_trap {
        let prev_trap = input_state.active_trap;
        input_state.active_trap = current_trap;

        if let Some(new_trap) = current_trap {
            if let Some(pos) = input_state
                .focus_restore_stack
                .iter()
                .rposition(|(t, _)| *t == new_trap)
            {
                let mut restored = None;
                while input_state.focus_restore_stack.len() > pos + 1 {
                    if let Some((_, saved)) = input_state.focus_restore_stack.pop() {
                        if let Some(s) = saved.filter(|id| tree.is_alive(*id)) {
                            restored = Some(s);
                        }
                    }
                }
                let target = restored
                    .or_else(|| crate::focus::find_initial_focus_target(tree, new_trap));
                set_focus(target, input_state, tree);
            } else {
                let saved = input_state.focused_widget.filter(|id| tree.is_alive(*id));
                input_state.focus_restore_stack.push((new_trap, saved));
                let initial = crate::focus::find_initial_focus_target(tree, new_trap);
                set_focus(initial, input_state, tree);
            }
        } else if prev_trap.is_some() {
            let mut restored = None;
            while let Some((trap_id, saved)) = input_state.focus_restore_stack.pop() {
                if !tree.is_alive(trap_id) || Some(trap_id) == prev_trap {
                    if let Some(s) = saved.filter(|id| tree.is_alive(*id)) {
                        restored = Some(s);
                    }
                }
            }
            set_focus(restored, input_state, tree);
        }
    }

    for cmd in focus_commands.drain() {
        match cmd {
            crate::focus::FocusCommand::Focus(wid) => {
                if tree.is_alive(wid) {
                    set_focus(Some(wid), input_state, tree);
                }
            }
            crate::focus::FocusCommand::Blur(wid) => {
                if input_state.focused_widget == Some(wid) {
                    input_state.focus_visible = false;
                    set_focus(None, input_state, tree);
                }
            }
        }
    }
}

/// Dispatch a [`UiEvent`] into the widget tree, updating input/focus/hover state
/// and invoking matched widget handlers.
pub fn dispatch_ui_event(
    event: &UiEvent,
    input_state: &mut InputState,
    layout: &LayoutEngine,
    tree: &WidgetTree,
    window: &WindowHandle,
) {
    // Prune stale IDs if widgets were unmounted since the last event.
    if let Some(id) = input_state.focused_widget {
        if !tree.is_alive(id) {
            input_state.focused_widget = None;
        }
    }
    if let Some(id) = input_state.captured_widget {
        if !tree.is_alive(id) {
            input_state.captured_widget = None;
        }
    }
    input_state.hovered_path.retain(|id| tree.is_alive(*id));

    match event {
        UiEvent::Pointer(pe) => dispatch_pointer_event(pe, input_state, layout, tree, window),
        UiEvent::Wheel(we) => dispatch_wheel_event(we, layout, tree),
        UiEvent::Key(ke) => dispatch_key_event(ke, input_state, tree),
        UiEvent::TextInput(text) => dispatch_text_input(text, input_state, tree),
    }
}

fn update_hover_path(
    new_path: Vec<WidgetId>,
    input_state: &mut InputState,
    tree: &WidgetTree,
    window: &WindowHandle,
) {
    let old_path = std::mem::replace(&mut input_state.hovered_path, new_path);

    // Fire hover=false for widgets that left the hover path.
    for &id in &old_path {
        if !input_state.hovered_path.contains(&id) {
            if let Some(cb) = tree.get(id).and_then(|n| n.handlers.on_hover_change.clone()) {
                cb(false);
            }
        }
    }

    // Fire hover=true for widgets that entered the hover path.
    let current_path = input_state.hovered_path.clone();
    for &id in &current_path {
        if !old_path.contains(&id) {
            if let Some(cb) = tree.get(id).and_then(|n| n.handlers.on_hover_change.clone()) {
                cb(true);
            }
        }
    }

    // Resolve cursor icon from captured widget or deepest hovered widget.
    let desired_cursor = if let Some(cap) = input_state.captured_widget {
        tree.get(cap).map(|n| n.cursor).unwrap_or(CursorIcon::Default)
    } else {
        input_state
            .hovered_path
            .iter()
            .rev()
            .filter_map(|&id| tree.get(id).map(|n| n.cursor))
            .find(|&c| c != CursorIcon::Default)
            .unwrap_or(CursorIcon::Default)
    };

    if desired_cursor != input_state.last_cursor {
        input_state.last_cursor = desired_cursor;
        window.set_cursor(desired_cursor);
    }
}

fn dispatch_pointer_event(
    event: &PointerEvent,
    input_state: &mut InputState,
    layout: &LayoutEngine,
    tree: &WidgetTree,
    window: &WindowHandle,
) {
    if event.kind == PointerEventKind::Leave {
        update_hover_path(Vec::new(), input_state, tree, window);
        return;
    }

    input_state.pointer_position = Some(event.position);
    let hit = hit_test(event.position, layout, tree);

    match event.kind {
        PointerEventKind::Move | PointerEventKind::Enter => {
            update_hover_path(hit.path.clone(), input_state, tree, window);

            if let Some(cap_id) = input_state.captured_widget {
                if let (Some(cb), Some(rect)) = (
                    tree.get(cap_id)
                        .and_then(|n| n.handlers.on_pointer_move.clone()),
                    tree.global_rect(cap_id, layout),
                ) {
                    cb(event, rect);
                }
                return;
            }

            for &id in hit.path.iter().rev() {
                if let (Some(cb), Some(rect)) = (
                    tree.get(id).and_then(|n| n.handlers.on_pointer_move.clone()),
                    tree.global_rect(id, layout),
                ) {
                    cb(event, rect);
                }
            }
        }
        PointerEventKind::Down => {
            update_hover_path(hit.path.clone(), input_state, tree, window);

            if let Some(button) = event.button {
                input_state.pointer_down_widget = hit.target;
                input_state.pointer_down_path = hit.path.clone();
                input_state.pointer_down_button = Some(button);

                // Pointer interaction suppresses keyboard-only focus-visible rings.
                input_state.focus_visible = false;

                // Resolve nearest focusable ancestor along hit path.
                let focusable_target = hit
                    .path
                    .iter()
                    .rev()
                    .copied()
                    .find(|&id| tree.get(id).map(|n| n.focusable).unwrap_or(false));
                set_focus(focusable_target, input_state, tree);

                // Bubble on_pointer_down; first handler returning true captures the pointer.
                for &id in hit.path.iter().rev() {
                    if let (Some(cb), Some(rect)) = (
                        tree.get(id).and_then(|n| n.handlers.on_pointer_down.clone()),
                        tree.global_rect(id, layout),
                    ) {
                        if cb(event, rect) {
                            input_state.captured_widget = Some(id);
                            break;
                        }
                    }
                }
            }
        }
        PointerEventKind::Up => {
            if let Some(button) = event.button {
                let captured = input_state.captured_widget.take();
                if let Some(cap_id) = captured {
                    if let (Some(cb), Some(rect)) = (
                        tree.get(cap_id)
                            .and_then(|n| n.handlers.on_pointer_up.clone()),
                        tree.global_rect(cap_id, layout),
                    ) {
                        cb(event, rect);
                    }
                } else {
                    for &id in hit.path.iter().rev() {
                        if let (Some(cb), Some(rect)) = (
                            tree.get(id).and_then(|n| n.handlers.on_pointer_up.clone()),
                            tree.global_rect(id, layout),
                        ) {
                            cb(event, rect);
                        }
                    }
                }

                // Fire on_click on left release:
                // - If a widget captured the pointer on down, only that capturing widget
                //   itself may receive on_click (never an ancestor, preventing drag widgets
                //   like SplitPane/Slider/ScrollView from triggering parent clicks).
                // - Otherwise, fire on the deepest clickable widget present in BOTH
                //   pointer-down and pointer-up ancestry paths.
                if input_state.pointer_down_button == Some(button) && button == MouseButton::Left {
                    if let Some(cap_id) = captured {
                        if hit.path.contains(&cap_id) {
                            if let Some(cb) =
                                tree.get(cap_id).and_then(|n| n.handlers.on_click.clone())
                            {
                                cb();
                            }
                        }
                    } else {
                        for &id in hit.path.iter().rev() {
                            if input_state.pointer_down_path.contains(&id) {
                                if let Some(cb) =
                                    tree.get(id).and_then(|n| n.handlers.on_click.clone())
                                {
                                    cb();
                                    break;
                                }
                            }
                        }
                    }
                }

                input_state.pointer_down_button = None;
                input_state.pointer_down_widget = None;
                input_state.pointer_down_path.clear();
                update_hover_path(hit.path, input_state, tree, window);
            }
        }
        PointerEventKind::Leave => {}
    }
}

fn dispatch_wheel_event(event: &WheelEvent, layout: &LayoutEngine, tree: &WidgetTree) {
    let hit = hit_test(event.position, layout, tree);
    for &id in hit.path.iter().rev() {
        if let (Some(cb), Some(rect)) = (
            tree.get(id).and_then(|n| n.handlers.on_wheel.clone()),
            tree.global_rect(id, layout),
        ) {
            if cb(event, rect) {
                break;
            }
        }
    }
}

fn dispatch_key_event(event: &KeyEvent, input_state: &mut InputState, tree: &WidgetTree) {
    // Bubble key event from focused widget upward, falling back to active focus trap
    // or root widget so window-level keyboard shortcuts still work when unfocused.
    let mut consumed = false;
    let mut current = input_state
        .focused_widget
        .or_else(|| crate::focus::find_active_focus_trap(tree))
        .or_else(|| tree.root());
    while let Some(id) = current {
        let Some(node) = tree.get(id) else {
            break;
        };
        let next_parent = node.parent;
        if let Some(cb) = node.handlers.on_key_event.clone() {
            if cb(event) {
                consumed = true;
                break;
            }
        }
        current = next_parent;
    }

    // Tab / Shift+Tab focus traversal when not consumed by the focused widget.
    // Respects active trapped `FocusScope`s (e.g. open Modal) and explicit `tab_index`.
    if !consumed
        && event.kind == KeyEventKind::Down
        && event.key_code.0 == WinitKeyCode::Tab
        && !event.modifiers.ctrl
        && !event.modifiers.alt
    {
        let active_trap = crate::focus::find_active_focus_trap(tree);
        let focusables = crate::focus::collect_scope_focusables(tree, active_trap);
        if !focusables.is_empty() {
            let next = match input_state
                .focused_widget
                .and_then(|f| focusables.iter().position(|&id| id == f))
            {
                Some(idx) => {
                    if event.modifiers.shift {
                        if idx == 0 {
                            focusables[focusables.len() - 1]
                        } else {
                            focusables[idx - 1]
                        }
                    } else {
                        focusables[(idx + 1) % focusables.len()]
                    }
                }
                None => {
                    if event.modifiers.shift {
                        focusables[focusables.len() - 1]
                    } else {
                        focusables[0]
                    }
                }
            };
            input_state.focus_visible = true;
            set_focus(Some(next), input_state, tree);
        }
    }
}

fn dispatch_text_input(text: &str, input_state: &InputState, tree: &WidgetTree) {
    let mut current = input_state.focused_widget;
    while let Some(id) = current {
        let Some(node) = tree.get(id) else {
            break;
        };
        let next_parent = node.parent;
        if let Some(cb) = node.handlers.on_text_input.clone() {
            if cb(text) {
                break;
            }
        }
        current = next_parent;
    }
}

struct DeferredHitLayer {
    id: WidgetId,
    parent_origin: (f32, f32),
    clip_logical: [f32; 4],
    z_index: i32,
}

/// Perform a strict tree-ordered hit test (highest `z_index` overlay layers first,
/// then topmost painted node), respecting ancestor scroll offsets and clipping.
pub fn hit_test(point: Point, layout: &LayoutEngine, tree: &WidgetTree) -> HitTestResult {
    let Some(root) = tree.root() else {
        return HitTestResult::empty();
    };
    let unbounded = [-1.0e9, -1.0e9, 1.0e9, 1.0e9];

    // 1. Collect all `z_index > 0` overlay layers and test them highest-z first.
    let mut deferred = Vec::new();
    collect_deferred_hit_layers(root, (0.0, 0.0), unbounded, unbounded, layout, tree, &mut deferred);
    if !deferred.is_empty() {
        // Stable sort descending by z_index; reverse order among equal z_index (topmost painted first).
        deferred.reverse();
        deferred.sort_by(|a, b| b.z_index.cmp(&a.z_index));
        for layer in deferred {
            if let Some((target, rect)) = hit_test_recursive(
                layer.id,
                point,
                layer.parent_origin,
                layer.clip_logical,
                false,
                layout,
                tree,
            ) {
                let path = build_path(tree, target);
                return HitTestResult {
                    target: Some(target),
                    target_rect: Some(rect),
                    path,
                };
            }
        }
    }

    // 2. Normal flow hit test (skipping deferred z_index > 0 layers already checked).
    if let Some((target, rect)) =
        hit_test_recursive(root, point, (0.0, 0.0), unbounded, true, layout, tree)
    {
        let path = build_path(tree, target);
        HitTestResult {
            target: Some(target),
            target_rect: Some(rect),
            path,
        }
    } else {
        HitTestResult::empty()
    }
}

fn collect_deferred_hit_layers(
    id: WidgetId,
    parent_origin: (f32, f32),
    clip_logical: [f32; 4],
    root_clip: [f32; 4],
    layout: &LayoutEngine,
    tree: &WidgetTree,
    out: &mut Vec<DeferredHitLayer>,
) {
    let Some(node) = tree.get(id) else {
        return;
    };

    if node.opacity <= 0.001 {
        return;
    }

    if node.z_index > 0 {
        let eff_clip = if node.escape_clip {
            root_clip
        } else {
            clip_logical
        };
        out.push(DeferredHitLayer {
            id,
            parent_origin,
            clip_logical: eff_clip,
            z_index: node.z_index,
        });
        // Also scan inside the overlay for nested higher-z overlays (e.g. Select inside Modal).
        let (child_origin, child_clip) = if let Some(lid) = node.layout_node {
            if let Some(local) = layout.layout(lid) {
                let global = LayoutRect {
                    x: parent_origin.0 + local.x + node.offset.0,
                    y: parent_origin.1 + local.y + node.offset.1,
                    width: local.width,
                    height: local.height,
                };
                let cclip = if node.clip {
                    intersect_clip(
                        eff_clip,
                        [global.x, global.y, global.x + global.width, global.y + global.height],
                    )
                } else {
                    eff_clip
                };
                ((global.x - node.scroll_offset.0, global.y - node.scroll_offset.1), cclip)
            } else {
                return;
            }
        } else {
            (parent_origin, eff_clip)
        };
        for &child in &node.children {
            collect_deferred_hit_layers(child, child_origin, child_clip, root_clip, layout, tree, out);
        }
        return;
    }

    let Some(layout_id) = node.layout_node else {
        for &child in &node.children {
            collect_deferred_hit_layers(child, parent_origin, clip_logical, root_clip, layout, tree, out);
        }
        return;
    };

    let Some(local) = layout.layout(layout_id) else {
        return;
    };
    let global = LayoutRect {
        x: parent_origin.0 + local.x + node.offset.0,
        y: parent_origin.1 + local.y + node.offset.1,
        width: local.width,
        height: local.height,
    };
    let child_clip = if node.clip {
        intersect_clip(
            clip_logical,
            [global.x, global.y, global.x + global.width, global.y + global.height],
        )
    } else {
        clip_logical
    };
    let child_origin = (
        global.x - node.scroll_offset.0,
        global.y - node.scroll_offset.1,
    );
    for &child in &node.children {
        collect_deferred_hit_layers(child, child_origin, child_clip, root_clip, layout, tree, out);
    }
}

fn hit_test_recursive(
    id: WidgetId,
    point: Point,
    parent_origin: (f32, f32),
    clip_logical: [f32; 4],
    skip_deferred: bool,
    layout: &LayoutEngine,
    tree: &WidgetTree,
) -> Option<(WidgetId, LayoutRect)> {
    let node = tree.get(id)?;

    if skip_deferred && node.z_index > 0 {
        return None;
    }

    if node.hit_transparent || node.opacity <= 0.001 {
        return None;
    }

    // Pure logical node: check children in reverse paint order.
    let Some(layout_id) = node.layout_node else {
        for &child in node.children.iter().rev() {
            if let Some(hit) = hit_test_recursive(
                child,
                point,
                parent_origin,
                clip_logical,
                true,
                layout,
                tree,
            ) {
                return Some(hit);
            }
        }
        return None;
    };

    let local = layout.layout(layout_id)?;
    let global = LayoutRect {
        x: parent_origin.0 + local.x + node.offset.0,
        y: parent_origin.1 + local.y + node.offset.1,
        width: local.width,
        height: local.height,
    };

    let global_clip = [
        global.x,
        global.y,
        global.x + global.width,
        global.y + global.height,
    ];

    let child_clip = if node.clip {
        intersect_clip(clip_logical, global_clip)
    } else {
        clip_logical
    };

    let child_origin = (
        global.x - node.scroll_offset.0,
        global.y - node.scroll_offset.1,
    );

    // If clipped and point lies outside child_clip, skip children.
    let point_in_child_clip = point.x >= child_clip[0]
        && point.y >= child_clip[1]
        && point.x <= child_clip[2]
        && point.y <= child_clip[3];

    if !node.clip || point_in_child_clip {
        for &child in node.children.iter().rev() {
            if let Some(hit) = hit_test_recursive(
                child,
                point,
                child_origin,
                child_clip,
                true,
                layout,
                tree,
            ) {
                return Some(hit);
            }
        }
    }

    // Check self against own bounds AND ancestor clip rect.
    let point_in_clip = point.x >= clip_logical[0]
        && point.y >= clip_logical[1]
        && point.x <= clip_logical[2]
        && point.y <= clip_logical[3];

    if point_in_clip && point_in_rect(point, global) {
        Some((id, global))
    } else {
        None
    }
}

fn build_path(tree: &WidgetTree, mut current: WidgetId) -> Vec<WidgetId> {
    let mut path = Vec::new();
    while let Some(node) = tree.get(current) {
        path.push(current);
        match node.parent {
            Some(parent) => current = parent,
            None => break,
        }
    }
    path.reverse();
    path
}

fn point_in_rect(p: Point, rect: LayoutRect) -> bool {
    p.x >= rect.x
        && p.y >= rect.y
        && p.x <= rect.x + rect.width
        && p.y <= rect.y + rect.height
}

fn map_mouse_button(button: WinitMouseButton) -> MouseButton {
    match button {
        WinitMouseButton::Left => MouseButton::Left,
        WinitMouseButton::Right => MouseButton::Right,
        WinitMouseButton::Middle => MouseButton::Middle,
        WinitMouseButton::Back => MouseButton::Other(4),
        WinitMouseButton::Forward => MouseButton::Other(5),
        WinitMouseButton::Other(code) => MouseButton::Other(code),
    }
}
