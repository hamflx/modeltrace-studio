use std::collections::HashSet;

use taffy::prelude::*;
use taffy::TaffyTree;

use crate::text::{TextLayoutId, TextSystem};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LayoutRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

pub type LayoutNodeId = NodeId;

/// Per-node measurement context stored inside Taffy.
#[derive(Clone, Copy, Debug)]
pub enum LayoutNodeContext {
    Text(TextLayoutId),
}

pub struct LayoutEngine {
    pub(crate) taffy: TaffyTree<LayoutNodeContext>,
    live_nodes: HashSet<LayoutNodeId>,
    root: Option<LayoutNodeId>,
}

impl Default for LayoutEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl LayoutEngine {
    pub fn new() -> Self {
        Self {
            taffy: TaffyTree::new(),
            live_nodes: HashSet::new(),
            root: None,
        }
    }

    pub fn is_alive(&self, node: LayoutNodeId) -> bool {
        self.live_nodes.contains(&node)
    }

    pub fn new_node(&mut self, style: Style, children: &[LayoutNodeId]) -> LayoutNodeId {
        let id = self
            .taffy
            .new_with_children(style, children)
            .expect("failed to create layout node");
        self.live_nodes.insert(id);
        id
    }

    /// Create a leaf layout node backed by an intrinsic text measurement context.
    pub fn new_text_node(&mut self, style: Style, text_id: TextLayoutId) -> LayoutNodeId {
        let id = self
            .taffy
            .new_leaf_with_context(style, LayoutNodeContext::Text(text_id))
            .expect("failed to create text layout node");
        self.live_nodes.insert(id);
        id
    }

    pub fn set_root(&mut self, node: LayoutNodeId) {
        self.root = Some(node);
    }

    pub fn add_child(&mut self, parent: LayoutNodeId, child: LayoutNodeId) {
        if !self.is_alive(parent) || !self.is_alive(child) {
            return;
        }
        let _ = self.taffy.add_child(parent, child);
    }

    /// Replace the entire ordered children list of a layout container.
    ///
    /// Used by structural widgets (`When`, `ForEach`) to preserve exact tree
    /// ordering when dynamic subtrees are inserted, replaced, or reordered.
    pub fn set_children(&mut self, parent: LayoutNodeId, children: &[LayoutNodeId]) {
        if !self.is_alive(parent) {
            return;
        }
        let alive_children: Vec<LayoutNodeId> = children
            .iter()
            .copied()
            .filter(|id| self.live_nodes.contains(id))
            .collect();
        let _ = self.taffy.set_children(parent, &alive_children);
    }

    /// Detach a child from its parent in the layout tree.
    pub fn remove_child(&mut self, parent: LayoutNodeId, child: LayoutNodeId) {
        if !self.is_alive(parent) || !self.is_alive(child) {
            return;
        }
        let _ = self.taffy.remove_child(parent, child);
    }

    /// Completely remove a node from the Taffy arena so its memory is reclaimed.
    pub fn remove_node(&mut self, node: LayoutNodeId) {
        if self.live_nodes.remove(&node) {
            if self.root == Some(node) {
                self.root = None;
            }
            let _ = self.taffy.remove(node);
        }
    }

    /// Mark a layout node (e.g. after text content changed) so Taffy re-measures it.
    pub fn mark_dirty(&mut self, node: LayoutNodeId) {
        if !self.is_alive(node) {
            return;
        }
        let _ = self.taffy.mark_dirty(node);
    }

    /// Update the style of an existing layout node by cloning and modifying it.
    pub fn update_style(&mut self, node: LayoutNodeId, f: impl FnOnce(&mut Style)) {
        if !self.is_alive(node) {
            return;
        }
        if let Ok(style) = self.taffy.style(node) {
            let mut new_style = style.clone();
            f(&mut new_style);
            let _ = self.taffy.set_style(node, new_style);
        }
    }

    /// Compute layout without text measurement.
    pub fn compute_layout(&mut self, width: f32, height: f32) {
        if let Some(root) = self.root {
            let available_space = Size {
                width: AvailableSpace::Definite(width),
                height: AvailableSpace::Definite(height),
            };
            self.taffy
                .compute_layout(root, available_space)
                .expect("failed to compute layout");
        }
    }

    /// Compute layout using `text_system` for intrinsic text measurement.
    pub fn compute_layout_with_text(
        &mut self,
        width: f32,
        height: f32,
        text_system: &mut TextSystem,
    ) {
        if let Some(root) = self.root {
            let available_space = Size {
                width: AvailableSpace::Definite(width),
                height: AvailableSpace::Definite(height),
            };
            self.taffy
                .compute_layout_with_measure(
                    root,
                    available_space,
                    |known_dimensions, available_space, _node_id, node_context, _style| {
                        if let Size {
                            width: Some(w),
                            height: Some(h),
                        } = known_dimensions
                        {
                            return Size {
                                width: w,
                                height: h,
                            };
                        }
                        match node_context {
                            Some(LayoutNodeContext::Text(text_id)) => {
                                text_system.measure(*text_id, known_dimensions, available_space)
                            }
                            None => Size::ZERO,
                        }
                    },
                )
                .expect("failed to compute layout");
        }
    }

    pub fn layout(&self, node: LayoutNodeId) -> Option<LayoutRect> {
        if !self.is_alive(node) {
            return None;
        }
        let layout = self.taffy.layout(node).ok()?;
        Some(LayoutRect {
            x: layout.location.x,
            y: layout.location.y,
            width: layout.size.width,
            height: layout.size.height,
        })
    }

    /// Return the content size computed by Taffy (including overflowing children).
    pub fn content_size(&self, node: LayoutNodeId) -> Option<(f32, f32)> {
        if !self.is_alive(node) {
            return None;
        }
        let layout = self.taffy.layout(node).ok()?;
        Some((layout.content_size.width, layout.content_size.height))
    }
}
