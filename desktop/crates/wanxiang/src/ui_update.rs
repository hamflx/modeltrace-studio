use std::cell::RefCell;
use std::rc::Rc;

use bitflags::bitflags;
use taffy::prelude::Style;

use crate::layout::{LayoutEngine, LayoutNodeId};
use crate::scene::Scene;
use crate::text::{TextLayoutId, TextSystem};
use crate::widget::{Visual, WidgetId, WidgetNode, WidgetTree};
use crate::window::WindowHandle;

bitflags! {
    /// Granular frame invalidation flags so paint-only updates (hover, caret,
    /// colors, scroll offsets, animations) can skip full Taffy layout passes.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct DirtyFlags: u8 {
        const NONE   = 0;
        const PAINT  = 1 << 0;
        const LAYOUT = 1 << 1;
        const TREE   = 1 << 2;
        const ALL    = Self::PAINT.bits() | Self::LAYOUT.bits() | Self::TREE.bits();
    }
}

/// Batched UI updates produced by reactive property bindings and structural effects.
pub struct UiUpdateQueue {
    pub tree_ops: Vec<TreeOp>,
    pub layout_ops: Vec<LayoutOp>,
    pub visual_ops: Vec<VisualOp>,
    pub node_ops: Vec<NodeOp>,
    pub text_ops: Vec<TextOp>,
    pub dirty: DirtyFlags,
    pub needs_redraw: bool,
}

impl Default for UiUpdateQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl UiUpdateQueue {
    pub fn new() -> Self {
        Self {
            tree_ops: Vec::new(),
            layout_ops: Vec::new(),
            visual_ops: Vec::new(),
            node_ops: Vec::new(),
            text_ops: Vec::new(),
            dirty: DirtyFlags::ALL,
            needs_redraw: false,
        }
    }

    fn is_empty(&self) -> bool {
        self.tree_ops.is_empty()
            && self.layout_ops.is_empty()
            && self.visual_ops.is_empty()
            && self.node_ops.is_empty()
            && self.text_ops.is_empty()
    }
}

/// Layout-related update.
pub enum LayoutOp {
    UpdateStyle {
        node: LayoutNodeId,
        patch: Box<dyn Fn(&mut Style) + 'static>,
    },
    MarkDirty {
        node: LayoutNodeId,
    },
}

/// Visual-related update.
pub enum VisualOp {
    UpdateVisual {
        widget: WidgetId,
        patch: Box<dyn Fn(&mut Visual) + 'static>,
    },
}

/// General widget-node property update (e.g., scroll offset, cursor, clip, focusable).
pub enum NodeOp {
    UpdateNode {
        widget: WidgetId,
        patch: Box<dyn Fn(&mut WidgetNode) + 'static>,
    },
}

/// Text-related update.
pub enum TextOp {
    UpdateLayout {
        layout_id: TextLayoutId,
        patch: Box<dyn Fn(&mut TextSystem) + 'static>,
    },
}

/// Widget tree / structural updates.
pub enum TreeOp {
    Modify(
        Box<
            dyn Fn(&mut LayoutEngine, &mut WidgetTree, &mut TextSystem, &mut Scene) + 'static,
        >,
    ),
}

/// Handle used by widgets and reactive effects to enqueue UI updates and
/// coalesce redraw requests.
#[derive(Clone)]
pub struct UiUpdateHost {
    queue: Rc<RefCell<UiUpdateQueue>>,
    window: WindowHandle,
}

impl UiUpdateHost {
    pub fn new(queue: Rc<RefCell<UiUpdateQueue>>, window: WindowHandle) -> Self {
        Self { queue, window }
    }

    fn mark(&self, q: &mut UiUpdateQueue, flags: DirtyFlags) {
        q.dirty |= flags;
        if !q.needs_redraw {
            q.needs_redraw = true;
            self.window.request_redraw();
        }
    }

    /// Request a paint-only frame redraw (does NOT invalidate layout).
    pub fn request_redraw(&self) {
        let mut q = self.queue.borrow_mut();
        self.mark(&mut q, DirtyFlags::PAINT);
    }

    /// Explicitly mark layout + paint dirty (e.g. on resize or scale factor change).
    pub fn request_relayout(&self) {
        let mut q = self.queue.borrow_mut();
        self.mark(&mut q, DirtyFlags::LAYOUT | DirtyFlags::PAINT);
    }

    /// Schedule a style update for a layout node (marks `LAYOUT | PAINT`).
    pub fn update_layout_style(
        &self,
        node: LayoutNodeId,
        patch: impl Fn(&mut Style) + 'static,
    ) {
        let mut q = self.queue.borrow_mut();
        q.layout_ops.push(LayoutOp::UpdateStyle {
            node,
            patch: Box::new(patch),
        });
        self.mark(&mut q, DirtyFlags::LAYOUT | DirtyFlags::PAINT);
    }

    /// Mark a layout node dirty (e.g., after its text buffer changed).
    pub fn mark_layout_dirty(&self, node: LayoutNodeId) {
        let mut q = self.queue.borrow_mut();
        q.layout_ops.push(LayoutOp::MarkDirty { node });
        self.mark(&mut q, DirtyFlags::LAYOUT | DirtyFlags::PAINT);
    }

    /// Schedule a visual-only update for a widget node (marks `PAINT` only).
    pub fn update_visual(&self, widget: WidgetId, patch: impl Fn(&mut Visual) + 'static) {
        let mut q = self.queue.borrow_mut();
        q.visual_ops.push(VisualOp::UpdateVisual {
            widget,
            patch: Box::new(patch),
        });
        self.mark(&mut q, DirtyFlags::PAINT);
    }

    /// Schedule a mutation on a widget node (scroll offset, clip, cursor, etc. — `PAINT` only).
    pub fn update_node(&self, widget: WidgetId, patch: impl Fn(&mut WidgetNode) + 'static) {
        let mut q = self.queue.borrow_mut();
        q.node_ops.push(NodeOp::UpdateNode {
            widget,
            patch: Box::new(patch),
        });
        self.mark(&mut q, DirtyFlags::PAINT);
    }

    /// Schedule a text-layout-related update.
    pub fn update_text_layout(
        &self,
        layout_id: TextLayoutId,
        patch: impl Fn(&mut TextSystem) + 'static,
    ) {
        let mut q = self.queue.borrow_mut();
        q.text_ops.push(TextOp::UpdateLayout {
            layout_id,
            patch: Box::new(patch),
        });
        self.mark(&mut q, DirtyFlags::PAINT);
    }

    pub fn queue_handle(&self) -> Rc<RefCell<UiUpdateQueue>> {
        self.queue.clone()
    }

    /// Schedule a structural update that modifies the widget tree and layout hierarchy.
    pub fn update_tree(
        &self,
        f: impl Fn(&mut LayoutEngine, &mut WidgetTree, &mut TextSystem, &mut Scene) + 'static,
    ) {
        let mut q = self.queue.borrow_mut();
        q.tree_ops.push(TreeOp::Modify(Box::new(f)));
        self.mark(&mut q, DirtyFlags::ALL);
    }
}

/// Apply all queued UI updates before layout and scene generation, returning the
/// accumulated [`DirtyFlags`] observed for this frame.
pub fn apply_ui_updates(
    queue: &Rc<RefCell<UiUpdateQueue>>,
    layout: &mut LayoutEngine,
    tree: &mut WidgetTree,
    text_system: &mut TextSystem,
    scene: &mut Scene,
) -> DirtyFlags {
    let mut dirty = DirtyFlags::NONE;

    for _pass in 0..8 {
        {
            let mut q = queue.borrow_mut();
            dirty |= q.dirty;
            q.dirty = DirtyFlags::NONE;
            if q.is_empty() {
                break;
            }
        }

        let tree_ops: Vec<_> = queue.borrow_mut().tree_ops.drain(..).collect();
        if !tree_ops.is_empty() {
            dirty |= DirtyFlags::ALL;
        }
        for op in tree_ops {
            match op {
                TreeOp::Modify(f) => f(layout, tree, text_system, scene),
            }
        }

        let text_ops: Vec<_> = queue.borrow_mut().text_ops.drain(..).collect();
        if !text_ops.is_empty() {
            dirty |= DirtyFlags::PAINT;
        }
        for op in text_ops {
            match op {
                TextOp::UpdateLayout { patch, .. } => {
                    patch(text_system);
                }
            }
        }

        let layout_ops: Vec<_> = queue.borrow_mut().layout_ops.drain(..).collect();
        if !layout_ops.is_empty() {
            dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
        }
        for op in layout_ops {
            match op {
                LayoutOp::UpdateStyle { node, patch } => {
                    layout.update_style(node, |style| patch(style));
                }
                LayoutOp::MarkDirty { node } => {
                    layout.mark_dirty(node);
                }
            }
        }

        let visual_ops: Vec<_> = queue.borrow_mut().visual_ops.drain(..).collect();
        if !visual_ops.is_empty() {
            dirty |= DirtyFlags::PAINT;
        }
        for op in visual_ops {
            match op {
                VisualOp::UpdateVisual { widget, patch } => {
                    if let Some(node) = tree.get_mut(widget) {
                        if let Some(ref mut visual) = node.visual {
                            patch(visual);
                        }
                    }
                }
            }
        }

        let node_ops: Vec<_> = queue.borrow_mut().node_ops.drain(..).collect();
        if !node_ops.is_empty() {
            dirty |= DirtyFlags::PAINT;
        }
        for op in node_ops {
            match op {
                NodeOp::UpdateNode { widget, patch } => {
                    if let Some(node) = tree.get_mut(widget) {
                        patch(node);
                    }
                }
            }
        }
    }

    if let Ok(mut q) = queue.try_borrow_mut() {
        dirty |= q.dirty;
        q.dirty = DirtyFlags::NONE;
        q.needs_redraw = false;
    }

    dirty
}
