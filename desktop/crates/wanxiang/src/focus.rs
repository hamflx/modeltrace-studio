use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::layout::LayoutRect;
use crate::platform::FocusRingStyle;
use crate::reactive::{ReactiveRuntime, Signal};
use crate::scene::{Scene, NO_CLIP};
use crate::style::{BoxStyle, Color};
use crate::theme::Theme;
use crate::ui_update::UiUpdateHost;
use crate::widget::{WidgetId, WidgetTree};

/// Pending programmatic focus action queued by a [`FocusHandle`].
#[derive(Clone, Copy, Debug)]
pub enum FocusCommand {
    Focus(WidgetId),
    Blur(WidgetId),
}

/// Shared queue bridging [`FocusHandle`] calls into the runtime's [`InputState`](crate::input::InputState).
#[derive(Clone, Default)]
pub struct FocusCommandQueue {
    commands: Rc<RefCell<Vec<FocusCommand>>>,
}

impl FocusCommandQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&self, cmd: FocusCommand) {
        self.commands.borrow_mut().push(cmd);
    }

    pub fn drain(&self) -> Vec<FocusCommand> {
        self.commands.borrow_mut().drain(..).collect()
    }
}

struct FocusHandleInner {
    focused: Signal<bool>,
    widget_id: Cell<Option<WidgetId>>,
    queue: RefCell<Option<FocusCommandQueue>>,
    ui: RefCell<Option<UiUpdateHost>>,
}

/// Declarative programmatic focus handle (analogous to Flutter's `FocusNode`
/// and SwiftUI's `@FocusState`).
///
/// Attach to focusable controls via `.focus_handle(handle.clone())`, then call
/// `handle.request_focus()`, `handle.blur()`, or reactively read `handle.is_focused()`.
#[derive(Clone)]
pub struct FocusHandle {
    inner: Rc<FocusHandleInner>,
}

impl FocusHandle {
    pub fn new(rt: &ReactiveRuntime) -> Self {
        Self {
            inner: Rc::new(FocusHandleInner {
                focused: rt.create_signal(false),
                widget_id: Cell::new(None),
                queue: RefCell::new(None),
                ui: RefCell::new(None),
            }),
        }
    }

    /// Reactively returns `true` while the bound widget holds keyboard focus.
    pub fn is_focused(&self) -> bool {
        self.inner.focused.get()
    }

    /// Access the backing `Signal<bool>` tracking focus state.
    pub fn signal(&self) -> Signal<bool> {
        self.inner.focused.clone()
    }

    /// Programmatically move keyboard focus to the bound widget.
    pub fn request_focus(&self) {
        if let Some(wid) = self.inner.widget_id.get() {
            if let Some(ref q) = *self.inner.queue.borrow() {
                q.push(FocusCommand::Focus(wid));
            }
            if let Some(ref ui) = *self.inner.ui.borrow() {
                ui.request_redraw();
            }
        }
    }

    /// Programmatically release keyboard focus if the bound widget currently holds it.
    pub fn blur(&self) {
        if let Some(wid) = self.inner.widget_id.get() {
            if let Some(ref q) = *self.inner.queue.borrow() {
                q.push(FocusCommand::Blur(wid));
            }
            if let Some(ref ui) = *self.inner.ui.borrow() {
                ui.request_redraw();
            }
        }
    }

    pub(crate) fn bind(&self, id: WidgetId, queue: FocusCommandQueue, ui: UiUpdateHost) {
        self.inner.widget_id.set(Some(id));
        *self.inner.queue.borrow_mut() = Some(queue);
        *self.inner.ui.borrow_mut() = Some(ui);
    }

    pub(crate) fn unbind(&self) {
        self.inner.widget_id.set(None);
        *self.inner.queue.borrow_mut() = None;
        *self.inner.ui.borrow_mut() = None;
        self.inner.focused.set_if_changed(false);
    }

    pub(crate) fn set_focused_state(&self, focused: bool) {
        self.inner.focused.set_if_changed(focused);
    }
}

/// Find the highest-priority active trapped `FocusScope` (e.g., an open `Modal`),
/// preferring highest `z_index` and deepest/latest mounted node.
pub fn find_active_focus_trap(tree: &WidgetTree) -> Option<WidgetId> {
    let root = tree.root()?;
    let mut best: Option<(i32, usize, WidgetId)> = None;
    let mut order = 0usize;
    find_trap_recursive(root, tree, &mut order, &mut best);
    best.map(|(_, _, id)| id)
}

fn find_trap_recursive(
    id: WidgetId,
    tree: &WidgetTree,
    order: &mut usize,
    best: &mut Option<(i32, usize, WidgetId)>,
) {
    let Some(node) = tree.get(id) else {
        return;
    };
    if node.opacity <= 0.001 {
        return;
    }
    *order += 1;
    if node.trap_focus {
        let candidate = (node.z_index, *order, id);
        if best.map(|b| (candidate.0, candidate.1) >= (b.0, b.1)).unwrap_or(true) {
            *best = Some(candidate);
        }
    }
    for &child in &node.children {
        find_trap_recursive(child, tree, order, best);
    }
}

/// Collect ordered focusable widgets within `scope_root` (or the entire tree if `None`).
///
/// Honors explicit `tab_index` (ascending; `Some(i)` before `None` when positive,
/// or natural pre-order reading sequence when `None`).
pub fn collect_scope_focusables(tree: &WidgetTree, scope_root: Option<WidgetId>) -> Vec<WidgetId> {
    let start = match scope_root.or_else(|| tree.root()) {
        Some(id) => id,
        None => return Vec::new(),
    };
    let mut items: Vec<(Option<i32>, usize, WidgetId)> = Vec::new();
    let mut seq = 0usize;
    collect_focusables_rec(start, scope_root, tree, &mut seq, &mut items);

    // Sort: explicit non-negative tab_index in ascending order first, then natural reading order.
    items.sort_by_key(|&(tab_idx, seq_i, _)| match tab_idx {
        Some(idx) if idx >= 0 => (0u8, idx, seq_i),
        _ => (1u8, 0, seq_i),
    });

    items.into_iter().map(|(_, _, id)| id).collect()
}

fn collect_focusables_rec(
    id: WidgetId,
    active_trap: Option<WidgetId>,
    tree: &WidgetTree,
    seq: &mut usize,
    out: &mut Vec<(Option<i32>, usize, WidgetId)>,
) {
    let Some(node) = tree.get(id) else {
        return;
    };
    if node.opacity <= 0.001 {
        return;
    }
    // Skip negative tab_index (explicitly excluded from Tab traversal, e.g. modal backdrop).
    let excluded = matches!(node.tab_index, Some(i) if i < 0);
    if node.focusable && !excluded {
        // Don't include the trap container itself as a Tab stop if it has focusable children.
        let is_trap_root = active_trap == Some(id);
        if !is_trap_root {
            out.push((node.tab_index, *seq, id));
            *seq += 1;
        }
    }
    for &child in &node.children {
        collect_focusables_rec(child, active_trap, tree, seq, out);
    }
}

/// Find the preferred initial focus target inside a subtree (prefers `autofocus == true`,
/// falling back to the first tabbable descendant, then the root itself if focusable).
pub fn find_initial_focus_target(tree: &WidgetTree, scope_root: WidgetId) -> Option<WidgetId> {
    let focusables = collect_scope_focusables(tree, Some(scope_root));
    if let Some(auto) = focusables
        .iter()
        .copied()
        .find(|&id| tree.get(id).map(|n| n.autofocus).unwrap_or(false))
    {
        return Some(auto);
    }
    if let Some(&first) = focusables.first() {
        return Some(first);
    }
    tree.get(scope_root)
        .filter(|n| n.focusable)
        .map(|n| n.id)
}

/// Emit a platform-native keyboard `focus-visible` ring around `rect`.
pub fn emit_focus_ring(
    rect: LayoutRect,
    theme: &Theme,
    scale: f32,
    scene: &mut Scene,
) {
    let base_r = if theme.pill_buttons {
        (rect.height * 0.5).min(theme.radius_md + 2.0)
    } else {
        theme.radius_sm
    };

    match theme.focus_ring {
        FocusRingStyle::MacOsGlow => {
            // Soft outer macOS Tahoe translucent focus halo + crisp inner accent edge.
            let pad = 3.0;
            scene.push_box(
                rect.x - pad,
                rect.y - pad,
                rect.width + pad * 2.0,
                rect.height + pad * 2.0,
                &BoxStyle {
                    background: Color::TRANSPARENT,
                    border_color: theme.accent.with_alpha(0.42),
                    border_width: 3.5,
                    corner_radius: base_r + pad,
                    ..Default::default()
                },
                NO_CLIP,
                scale,
            );
            scene.push_box(
                rect.x - 0.5,
                rect.y - 0.5,
                rect.width + 1.0,
                rect.height + 1.0,
                &BoxStyle {
                    background: Color::TRANSPARENT,
                    border_color: theme.accent.with_alpha(0.85),
                    border_width: 1.0,
                    corner_radius: base_r + 0.5,
                    ..Default::default()
                },
                NO_CLIP,
                scale,
            );
        }
        FocusRingStyle::WindowsFluent => {
            // Authentic Windows 11 Fluent 2 dual high-contrast keyboard focus visual.
            let (outer_c, inner_c) = if theme.is_dark {
                (Color::WHITE, Color::BLACK)
            } else {
                (Color::BLACK, Color::WHITE)
            };
            let pad = 2.5;
            scene.push_box(
                rect.x - pad,
                rect.y - pad,
                rect.width + pad * 2.0,
                rect.height + pad * 2.0,
                &BoxStyle {
                    background: Color::TRANSPARENT,
                    border_color: outer_c,
                    border_width: 2.0,
                    corner_radius: base_r + pad,
                    ..Default::default()
                },
                NO_CLIP,
                scale,
            );
            let inner_pad = 0.75;
            scene.push_box(
                rect.x - inner_pad,
                rect.y - inner_pad,
                rect.width + inner_pad * 2.0,
                rect.height + inner_pad * 2.0,
                &BoxStyle {
                    background: Color::TRANSPARENT,
                    border_color: inner_c,
                    border_width: 1.0,
                    corner_radius: base_r + inner_pad,
                    ..Default::default()
                },
                NO_CLIP,
                scale,
            );
        }
        FocusRingStyle::AccentBorder => {
            let pad = 2.0;
            scene.push_box(
                rect.x - pad,
                rect.y - pad,
                rect.width + pad * 2.0,
                rect.height + pad * 2.0,
                &BoxStyle {
                    background: Color::TRANSPARENT,
                    border_color: theme.border_focus.with_alpha(0.9),
                    border_width: 2.0,
                    corner_radius: base_r + pad,
                    ..Default::default()
                },
                NO_CLIP,
                scale,
            );
        }
    }
}
