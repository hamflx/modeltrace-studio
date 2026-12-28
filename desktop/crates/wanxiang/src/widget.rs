use std::rc::Rc;

use crate::{
    animation::AnimationClock,
    focus::{FocusCommandQueue, FocusHandle},
    input::{KeyEvent, PointerEvent, WheelEvent},
    layout::{LayoutEngine, LayoutNodeId, LayoutRect},
    reactive::{ReactiveRuntime, Scope, Signal},
    scene::{intersect_clip, GlassMaterial, Scene},
    style::{BoxStyle, Color, CursorIcon},
    text::{TextLayoutId, TextSystem},
    theme::Theme,
    ui_update::UiUpdateHost,
    window::WindowHandle,
};

/// Generational identifier for a widget node inside [`WidgetTree`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WidgetId {
    pub(crate) index: usize,
    pub(crate) generation: u64,
}

/// Visual representation for a widget node.
#[derive(Clone, Copy, Debug)]
pub enum Visual {
    Rect {
        color: [f32; 4],
    },
    Box(BoxStyle),
    Glass {
        material: GlassMaterial,
        corner_radius: f32,
        border_color: Color,
        border_width: f32,
        shadow_blur: f32,
        shadow_color: Color,
        shadow_offset: [f32; 2],
    },
    Text {
        layout_id: TextLayoutId,
        color: [f32; 4],
    },
}

/// Custom paint callback executed during tree-ordered scene generation.
///
/// Arguments: `(global_rect_logical, clip_rect_phys, scale_factor, text_system, scene)`.
pub type PaintFn = Rc<dyn Fn(LayoutRect, [f32; 4], f32, &mut TextSystem, &mut Scene) + 'static>;

/// Event handlers attached to a widget node.
#[derive(Default)]
pub struct WidgetEventHandlers {
    pub on_click: Option<Rc<dyn Fn() + 'static>>,
    /// Return `true` to capture the pointer during drag and stop bubbling.
    pub on_pointer_down: Option<Rc<dyn Fn(&PointerEvent, LayoutRect) -> bool + 'static>>,
    pub on_pointer_move: Option<Rc<dyn Fn(&PointerEvent, LayoutRect) + 'static>>,
    pub on_pointer_up: Option<Rc<dyn Fn(&PointerEvent, LayoutRect) + 'static>>,
    pub on_hover_change: Option<Rc<dyn Fn(bool) + 'static>>,
    /// Return `true` to consume the wheel event and stop bubbling.
    pub on_wheel: Option<Rc<dyn Fn(&WheelEvent, LayoutRect) -> bool + 'static>>,
    /// Return `true` to consume the key event and stop bubbling.
    pub on_key_event: Option<Rc<dyn Fn(&KeyEvent) -> bool + 'static>>,
    /// Return `true` to consume text input and stop bubbling.
    pub on_text_input: Option<Rc<dyn Fn(&str) -> bool + 'static>>,
    pub on_focus_change: Option<Rc<dyn Fn(bool) + 'static>>,
}

/// One node in the runtime widget tree.
pub struct WidgetNode {
    pub id: WidgetId,
    pub parent: Option<WidgetId>,
    pub children: Vec<WidgetId>,
    pub layout_node: Option<LayoutNodeId>,
    pub visual: Option<Visual>,
    pub custom_paint: Option<PaintFn>,
    pub overlay_paint: Option<PaintFn>,
    pub handlers: WidgetEventHandlers,
    pub clip: bool,
    pub scroll_offset: (f32, f32),
    pub opacity: f32,
    pub offset: (f32, f32),
    pub focusable: bool,
    pub trap_focus: bool,
    pub autofocus: bool,
    pub tab_index: Option<i32>,
    pub focus_handle: Option<FocusHandle>,
    pub cursor: CursorIcon,
    pub z_index: i32,
    pub escape_clip: bool,
    pub hit_transparent: bool,
    pub alive: bool,
}

struct NodeSlot {
    generation: u64,
    node: Option<WidgetNode>,
}

pub struct WidgetTree {
    slots: Vec<NodeSlot>,
    free: Vec<usize>,
    alive_count: usize,
    root: Option<WidgetId>,
}

impl Default for WidgetTree {
    fn default() -> Self {
        Self::new()
    }
}

impl WidgetTree {
    pub fn new() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
            alive_count: 0,
            root: None,
        }
    }

    pub fn live_node_count(&self) -> usize {
        self.alive_count
    }

    pub fn add_node(
        &mut self,
        parent: Option<WidgetId>,
        layout_node: Option<LayoutNodeId>,
        visual: Option<Visual>,
    ) -> WidgetId {
        let id = if let Some(index) = self.free.pop() {
            let slot = &mut self.slots[index];
            slot.generation = slot.generation.wrapping_add(1);
            let id = WidgetId {
                index,
                generation: slot.generation,
            };
            slot.node = Some(WidgetNode {
                id,
                parent,
                children: Vec::new(),
                layout_node,
                visual,
                custom_paint: None,
                overlay_paint: None,
                handlers: WidgetEventHandlers::default(),
                clip: false,
                scroll_offset: (0.0, 0.0),
                opacity: 1.0,
                offset: (0.0, 0.0),
                focusable: false,
                trap_focus: false,
                autofocus: false,
                tab_index: None,
                focus_handle: None,
                cursor: CursorIcon::Default,
                z_index: 0,
                escape_clip: false,
                hit_transparent: false,
                alive: true,
            });
            id
        } else {
            let index = self.slots.len();
            let id = WidgetId {
                index,
                generation: 0,
            };
            self.slots.push(NodeSlot {
                generation: 0,
                node: Some(WidgetNode {
                    id,
                    parent,
                    children: Vec::new(),
                    layout_node,
                    visual,
                    custom_paint: None,
                    overlay_paint: None,
                    handlers: WidgetEventHandlers::default(),
                    clip: false,
                    scroll_offset: (0.0, 0.0),
                    opacity: 1.0,
                    offset: (0.0, 0.0),
                    focusable: false,
                    trap_focus: false,
                    autofocus: false,
                    tab_index: None,
                    focus_handle: None,
                    cursor: CursorIcon::Default,
                    z_index: 0,
                    escape_clip: false,
                    hit_transparent: false,
                    alive: true,
                }),
            });
            id
        };

        self.alive_count += 1;

        if let Some(p) = parent {
            if let Some(parent_node) = self.get_mut(p) {
                parent_node.children.push(id);
            }
        } else {
            self.root = Some(id);
        }

        id
    }

    pub fn root(&self) -> Option<WidgetId> {
        self.root
    }

    pub fn is_alive(&self, id: WidgetId) -> bool {
        self.get(id).is_some()
    }

    pub fn get(&self, id: WidgetId) -> Option<&WidgetNode> {
        let slot = self.slots.get(id.index)?;
        if slot.generation == id.generation {
            slot.node.as_ref().filter(|n| n.alive)
        } else {
            None
        }
    }

    pub fn get_mut(&mut self, id: WidgetId) -> Option<&mut WidgetNode> {
        let slot = self.slots.get_mut(id.index)?;
        if slot.generation == id.generation {
            slot.node.as_mut().filter(|n| n.alive)
        } else {
            None
        }
    }

    pub fn node(&self, id: WidgetId) -> &WidgetNode {
        self.get(id).expect("widget node not found or disposed")
    }

    pub fn node_mut(&mut self, id: WidgetId) -> &mut WidgetNode {
        self.get_mut(id).expect("widget node not found or disposed")
    }

    /// Reorder a parent widget's direct children list (e.g., for `ForEachKeyed`).
    pub fn set_children(&mut self, parent: WidgetId, children: Vec<WidgetId>) {
        if let Some(node) = self.get_mut(parent) {
            node.children = children;
        }
    }

    /// Find the nearest ancestor widget (including `start` if `include_self`) that
    /// owns a `LayoutNodeId`.
    pub fn nearest_layout_ancestor(&self, start: Option<WidgetId>) -> Option<(WidgetId, LayoutNodeId)> {
        let mut current = start;
        while let Some(id) = current {
            let node = self.get(id)?;
            if let Some(layout_id) = node.layout_node {
                return Some((id, layout_id));
            }
            current = node.parent;
        }
        None
    }

    /// Collect all direct layout child nodes of `widget_id` in exact tree order,
    /// transparently flattening logical nodes (`layout_node == None`) like `When` and `ForEach`.
    pub fn collect_layout_children(&self, widget_id: WidgetId) -> Vec<LayoutNodeId> {
        let mut result = Vec::new();
        self.collect_layout_children_into(widget_id, &mut result);
        result
    }

    fn collect_layout_children_into(&self, parent_id: WidgetId, out: &mut Vec<LayoutNodeId>) {
        let Some(parent) = self.get(parent_id) else {
            return;
        };
        for &child_id in &parent.children {
            let Some(child) = self.get(child_id) else {
                continue;
            };
            if let Some(layout_id) = child.layout_node {
                out.push(layout_id);
            } else {
                self.collect_layout_children_into(child_id, out);
            }
        }
    }

    /// Synchronize a layout container's Taffy children list with the exact
    /// declarative tree order in [`WidgetTree`].
    pub fn sync_layout_children(&self, layout_parent_widget: WidgetId, layout: &mut LayoutEngine) {
        let Some(node) = self.get(layout_parent_widget) else {
            return;
        };
        let Some(layout_id) = node.layout_node else {
            return;
        };
        let ordered = self.collect_layout_children(layout_parent_widget);
        layout.set_children(layout_id, &ordered);
    }

    /// Recursively unmount a subtree, reclaiming widget slots, Taffy layout nodes,
    /// and `TextSystem` buffers.
    pub fn remove_subtree(
        &mut self,
        root: WidgetId,
        layout: &mut LayoutEngine,
        text_system: &mut TextSystem,
    ) {
        let parent_id = self.get(root).and_then(|n| n.parent);
        if let Some(pid) = parent_id {
            if let Some(parent) = self.get_mut(pid) {
                parent.children.retain(|c| *c != root);
            }
        }
        if self.root == Some(root) {
            self.root = None;
        }
        self.remove_subtree_recursive(root, layout, text_system);
    }

    fn remove_subtree_recursive(
        &mut self,
        id: WidgetId,
        layout: &mut LayoutEngine,
        text_system: &mut TextSystem,
    ) {
        let Some(slot) = self.slots.get_mut(id.index) else {
            return;
        };
        if slot.generation != id.generation {
            return;
        }
        let Some(mut node) = slot.node.take() else {
            return;
        };
        node.alive = false;
        slot.generation = slot.generation.wrapping_add(1);
        self.free.push(id.index);
        self.alive_count = self.alive_count.saturating_sub(1);

        // Remove children first so Taffy child links are clean.
        for child_id in node.children {
            self.remove_subtree_recursive(child_id, layout, text_system);
        }

        if let Some(Visual::Text { layout_id, .. }) = node.visual {
            text_system.remove_layout(layout_id);
        }
        if let Some(layout_node) = node.layout_node {
            layout.remove_node(layout_node);
        }
    }

    /// Compute the global logical layout rectangle of a widget, accounting for
    /// all ancestor positions and scroll offsets.
    pub fn global_rect(&self, id: WidgetId, layout: &LayoutEngine) -> Option<LayoutRect> {
        let node = self.get(id)?;
        let layout_id = node.layout_node?;
        let mut rect = layout.layout(layout_id)?;
        rect.x += node.offset.0;
        rect.y += node.offset.1;

        let mut current = node.parent;
        while let Some(pid) = current {
            let parent = self.get(pid)?;
            if let Some(parent_layout_id) = parent.layout_node {
                if let Some(parent_rect) = layout.layout(parent_layout_id) {
                    rect.x += parent_rect.x + parent.offset.0 - parent.scroll_offset.0;
                    rect.y += parent_rect.y + parent.offset.1 - parent.scroll_offset.1;
                }
            }
            current = parent.parent;
        }

        Some(rect)
    }

    /// Collect all alive focusable widget IDs in depth-first pre-order (Tab order).
    pub fn collect_focusable_order(&self) -> Vec<WidgetId> {
        let mut out = Vec::new();
        if let Some(root) = self.root {
            self.collect_focusable_recursive(root, &mut out);
        }
        out
    }

    fn collect_focusable_recursive(&self, id: WidgetId, out: &mut Vec<WidgetId>) {
        let Some(node) = self.get(id) else {
            return;
        };
        if node.focusable {
            out.push(id);
        }
        for &child in &node.children {
            self.collect_focusable_recursive(child, out);
        }
    }
}

struct DeferredLayer {
    id: WidgetId,
    parent_origin: (f32, f32),
    clip_phys: [f32; 4],
    parent_opacity: f32,
    z_index: i32,
}

/// Render the entire widget tree in strict depth-first pre-order into `scene`,
/// applying ancestor scroll offsets, visual offsets, opacity, hierarchical clip
/// rectangles, and deferred `z_index > 0` overlay layers (dropdowns, tooltips, modals).
pub fn render_widget_tree(
    tree: &WidgetTree,
    layout: &LayoutEngine,
    text_system: &mut TextSystem,
    scene: &mut Scene,
    viewport_logical: (f32, f32),
    scale: f32,
) {
    let Some(root) = tree.root() else {
        return;
    };
    let root_clip_phys = [
        0.0,
        0.0,
        viewport_logical.0 * scale,
        viewport_logical.1 * scale,
    ];
    let quad_mark = scene.quads.len();
    let glass_mark = scene.glass_quads.len();
    let pass_mark = scene.passes.len();

    // If the glyph atlas overflows its maximum capacity and resets mid-frame,
    // glyph quads emitted earlier in the pass would point at cleared texels.
    // Replay the traversal once against the freshly cleared atlas so every
    // quad submitted to the GPU references valid texels and UVs.
    for attempt in 0..2 {
        let reset_before = text_system.atlas().reset_count();
        let mut deferred = Vec::new();
        render_node_recursive(
            root,
            (0.0, 0.0),
            root_clip_phys,
            root_clip_phys,
            1.0,
            true,
            &mut deferred,
            tree,
            layout,
            text_system,
            scene,
            scale,
        );

        // Paint deferred overlay layers in ascending z_index order on top of normal flow.
        while !deferred.is_empty() {
            let mut batch = std::mem::take(&mut deferred);
            batch.sort_by_key(|d| d.z_index);
            for layer in batch {
                render_node_recursive(
                    layer.id,
                    layer.parent_origin,
                    layer.clip_phys,
                    root_clip_phys,
                    layer.parent_opacity,
                    false,
                    &mut deferred,
                    tree,
                    layout,
                    text_system,
                    scene,
                    scale,
                );
            }
        }

        if text_system.atlas().reset_count() == reset_before || attempt == 1 {
            break;
        }
        scene.truncate_to(quad_mark, glass_mark, pass_mark);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_node_recursive(
    id: WidgetId,
    parent_origin: (f32, f32),
    clip_phys: [f32; 4],
    root_clip_phys: [f32; 4],
    parent_opacity: f32,
    allow_defer: bool,
    deferred: &mut Vec<DeferredLayer>,
    tree: &WidgetTree,
    layout: &LayoutEngine,
    text_system: &mut TextSystem,
    scene: &mut Scene,
    scale: f32,
) {
    let Some(node) = tree.get(id) else {
        return;
    };

    let eff_opacity = (parent_opacity * node.opacity).clamp(0.0, 1.0);
    if eff_opacity <= 0.001 {
        return;
    }

    if allow_defer && node.z_index > 0 {
        deferred.push(DeferredLayer {
            id,
            parent_origin,
            clip_phys: if node.escape_clip {
                root_clip_phys
            } else {
                clip_phys
            },
            parent_opacity,
            z_index: node.z_index,
        });
        return;
    }

    // Pure logical node (e.g. When / ForEach / Dynamic): transparently traverse children.
    let Some(layout_id) = node.layout_node else {
        for &child in &node.children {
            render_node_recursive(
                child,
                parent_origin,
                clip_phys,
                root_clip_phys,
                eff_opacity,
                true,
                deferred,
                tree,
                layout,
                text_system,
                scene,
                scale,
            );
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

    let node_phys = [
        global.x * scale,
        global.y * scale,
        (global.x + global.width) * scale,
        (global.y + global.height) * scale,
    ];
    if node_phys[2] <= clip_phys[0]
        || node_phys[3] <= clip_phys[1]
        || node_phys[0] >= clip_phys[2]
        || node_phys[1] >= clip_phys[3]
    {
        if node.clip {
            return;
        }
    }

    if let Some(visual) = node.visual {
        match visual {
            Visual::Rect { color } => {
                let mut c = Color::from(color);
                c.a *= eff_opacity;
                scene.push_rect(
                    global.x,
                    global.y,
                    global.width,
                    global.height,
                    c,
                    clip_phys,
                    scale,
                );
            }
            Visual::Box(mut style) => {
                if eff_opacity < 0.999 {
                    style.background.a *= eff_opacity;
                    style.border_color.a *= eff_opacity;
                    style.shadow_color.a *= eff_opacity;
                }
                scene.push_box(
                    global.x,
                    global.y,
                    global.width,
                    global.height,
                    &style,
                    clip_phys,
                    scale,
                );
            }
            Visual::Glass {
                material,
                corner_radius,
                border_color,
                border_width,
                shadow_blur,
                shadow_color,
                shadow_offset,
            } => {
                scene.push_glass(
                    global.x,
                    global.y,
                    global.width,
                    global.height,
                    material,
                    corner_radius,
                    border_color,
                    border_width,
                    shadow_blur,
                    shadow_color,
                    shadow_offset,
                    eff_opacity,
                    clip_phys,
                    scale,
                );
            }
            Visual::Text { layout_id, color } => {
                let mut c = Color::from(color);
                c.a *= eff_opacity;
                text_system.emit_glyph_quads(
                    layout_id,
                    global.x,
                    global.y,
                    global.width,
                    global.height,
                    c,
                    clip_phys,
                    scale,
                    scene,
                );
            }
        }
    }

    if let Some(paint) = &node.custom_paint {
        paint(global, clip_phys, scale, text_system, scene);
    }

    let child_clip_phys = if node.clip {
        intersect_clip(clip_phys, node_phys)
    } else {
        clip_phys
    };

    let child_origin = (
        global.x - node.scroll_offset.0,
        global.y - node.scroll_offset.1,
    );

    if child_clip_phys[2] > child_clip_phys[0] && child_clip_phys[3] > child_clip_phys[1] {
        for &child in &node.children {
            render_node_recursive(
                child,
                child_origin,
                child_clip_phys,
                root_clip_phys,
                eff_opacity,
                true,
                deferred,
                tree,
                layout,
                text_system,
                scene,
                scale,
            );
        }
    }

    if let Some(overlay) = &node.overlay_paint {
        overlay(global, clip_phys, scale, text_system, scene);
    }
}

/// Context passed to widgets during mounting.
pub struct WidgetContext<'a> {
    pub layout: &'a mut LayoutEngine,
    pub scene: &'a mut Scene,
    pub runtime: &'a ReactiveRuntime,
    pub scope: Scope,
    pub theme: Signal<Theme>,
    pub animations: AnimationClock,
    pub focus_commands: FocusCommandQueue,
    pub tree: &'a mut WidgetTree,
    pub parent: Option<WidgetId>,
    pub window: WindowHandle,
    pub text_system: &'a mut TextSystem,
    pub ui_updates: UiUpdateHost,
}

impl<'a> WidgetContext<'a> {
    pub fn with_parent(&mut self, parent: WidgetId) -> WidgetContext<'_> {
        WidgetContext {
            layout: self.layout,
            scene: self.scene,
            runtime: self.runtime,
            scope: self.scope.clone(),
            theme: self.theme.clone(),
            animations: self.animations.clone(),
            focus_commands: self.focus_commands.clone(),
            tree: self.tree,
            parent: Some(parent),
            window: self.window.clone(),
            text_system: self.text_system,
            ui_updates: self.ui_updates.clone(),
        }
    }

    pub fn add_node(
        &mut self,
        layout_node: Option<LayoutNodeId>,
        visual: Option<Visual>,
    ) -> WidgetId {
        self.tree.add_node(self.parent, layout_node, visual)
    }

    /// Find the nearest ancestor widget (and its `LayoutNodeId`) that owns a layout node.
    pub fn nearest_layout_parent_widget(&self) -> Option<(WidgetId, LayoutNodeId)> {
        self.tree.nearest_layout_ancestor(self.parent)
    }

    /// Find the nearest ancestor `LayoutNodeId`.
    pub fn nearest_layout_parent(&self) -> Option<LayoutNodeId> {
        self.nearest_layout_parent_widget().map(|(_, l)| l)
    }

    /// Update event handlers associated with a widget node.
    pub fn set_event_handlers(&mut self, id: WidgetId, f: impl FnOnce(&mut WidgetEventHandlers)) {
        if let Some(node) = self.tree.get_mut(id) {
            f(&mut node.handlers);
        }
    }

    /// Mutate properties on a freshly added widget node.
    pub fn configure_node(&mut self, id: WidgetId, f: impl FnOnce(&mut WidgetNode)) {
        if let Some(node) = self.tree.get_mut(id) {
            f(node);
        }
    }
}

/// A Widget is the smallest unit that can be mounted into the widget tree.
pub trait Widget: 'static {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId;
}

#[cfg(test)]
mod tests {
    use super::*;
    use taffy::prelude::{Dimension, FlexDirection, Style};

    #[test]
    fn render_widget_tree_replays_cleanly_after_mid_frame_atlas_reset() {
        let mut ts = TextSystem::with_atlas_bounds(128, 128);
        let mut layout = LayoutEngine::new();
        let mut tree = WidgetTree::new();

        // Pre-fill the fixed 128x128 atlas at scale=2.0 (~22x28px per glyph, ~20 glyph capacity)
        // so the next frame's 12 glyphs overflow mid-pass, trigger `GlyphAtlas::reset()`,
        // and then fit cleanly together on the automatic replay pass.
        let mut warmup_scene = Scene::default();
        let warmup_cfg = crate::text::TextConfig {
            font_size: 20.0,
            ..Default::default()
        };
        ts.draw_immediate(
            "0123456789ABCD",
            0.0,
            0.0,
            600.0,
            &warmup_cfg,
            Color::WHITE,
            crate::scene::NO_CLIP,
            2.0,
            &mut warmup_scene,
        );
        let resets_before = ts.atlas().reset_count();

        let root_layout = layout.new_node(
            Style {
                flex_direction: FlexDirection::Column,
                size: taffy::geometry::Size {
                    width: Dimension::Length(400.0),
                    height: Dimension::Length(200.0),
                },
                ..Default::default()
            },
            &[],
        );
        layout.set_root(root_layout);
        let root_id = tree.add_node(None, Some(root_layout), None);

        let tid_a = ts.create_layout("EFGHIJ", 20.0);
        let tid_b = ts.create_layout("KLMNOP", 20.0);
        for tid in [tid_a, tid_b] {
            let child_layout = layout.new_node(
                Style {
                    size: taffy::geometry::Size {
                        width: Dimension::Length(360.0),
                        height: Dimension::Length(40.0),
                    },
                    ..Default::default()
                },
                &[],
            );
            tree.add_node(
                Some(root_id),
                Some(child_layout),
                Some(Visual::Text {
                    layout_id: tid,
                    color: Color::WHITE.to_array(),
                }),
            );
        }
        tree.sync_layout_children(root_id, &mut layout);
        layout.compute_layout_with_text(400.0, 200.0, &mut ts);

        // Render with a pre-existing scene quad to confirm `truncate_to` preserves prefix.
        let mut scene = Scene::default();
        scene.push_rect(0.0, 0.0, 10.0, 10.0, Color::RED, crate::scene::NO_CLIP, 2.0);
        render_widget_tree(&tree, &layout, &mut ts, &mut scene, (400.0, 200.0), 2.0);

        assert!(
            ts.atlas().reset_count() > resets_before,
            "expected mid-frame atlas reset during widget tree render"
        );
        let resets_after_first = ts.atlas().reset_count();

        // A second render against the freshly repacked atlas must produce identical quads & UVs.
        let mut reference = Scene::default();
        reference.push_rect(0.0, 0.0, 10.0, 10.0, Color::RED, crate::scene::NO_CLIP, 2.0);
        render_widget_tree(&tree, &layout, &mut ts, &mut reference, (400.0, 200.0), 2.0);

        assert_eq!(ts.atlas().reset_count(), resets_after_first);
        assert_eq!(scene.quads.len(), reference.quads.len());
        for (idx, (actual, expected)) in scene
            .quads
            .iter()
            .zip(reference.quads.iter())
            .enumerate()
        {
            for c in 0..4 {
                assert!(
                    (actual.uv_rect[c] - expected.uv_rect[c]).abs() < 1e-6,
                    "quad {idx} uv_rect[{c}] mismatch after mid-frame reset: actual={:?} expected={:?}",
                    actual.uv_rect,
                    expected.uv_rect
                );
            }
        }
    }
}
