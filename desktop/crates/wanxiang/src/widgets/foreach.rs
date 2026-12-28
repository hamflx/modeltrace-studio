use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;

use crate::{
    component::View,
    property::{bind_property, with_property, IntoProperty, Property},
    reactive::{ReactiveRuntime, ScopeId},
    widget::{Widget, WidgetContext, WidgetId},
};

#[derive(Clone, Copy)]
struct ItemState {
    scope: ScopeId,
    root: WidgetId,
}

/// Structural widget for list rendering based on any `impl IntoProperty<Vec<T>>`
/// (`Signal<Vec<T>>`, `Memo<Vec<T>>`, `Property::derived`, or static `Vec<T>`).
///
/// For lists where item state should be preserved across insertions, deletions,
/// or reordering, prefer [`ForEach::keyed`] / [`ForEachKeyed`].
pub struct ForEach<T, F> {
    items: Property<Vec<T>>,
    make_view: Rc<F>,
}

impl<T, F, V> ForEach<T, F>
where
    T: Clone + 'static,
    F: Fn(&T) -> V + 'static,
    V: View + 'static,
{
    pub fn new(items: impl IntoProperty<Vec<T>>, make_view: F) -> Self {
        Self {
            items: items.into_property(),
            make_view: Rc::new(make_view),
        }
    }

    /// Construct a keyed dynamic list that reuses existing item subtrees and
    /// scopes whenever their key stays in the list.
    pub fn keyed<K, KF>(
        items: impl IntoProperty<Vec<T>>,
        key_fn: KF,
        make_view: F,
    ) -> ForEachKeyed<T, K, KF, F>
    where
        K: Eq + Hash + Clone + 'static,
        KF: Fn(&T) -> K + 'static,
    {
        ForEachKeyed::new(items, key_fn, make_view)
    }
}

impl<T, F, V> Widget for ForEach<T, F>
where
    T: Clone + 'static,
    F: Fn(&T) -> V + 'static,
    V: View + 'static,
{
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let id = ctx.add_node(None, None);

        let runtime: ReactiveRuntime = ctx.runtime.clone();
        let parent_scope_id = ctx.scope.id();
        let parent_widget = id;
        let layout_parent_widget = ctx.nearest_layout_parent_widget().map(|(wid, _)| wid);
        let ui_updates = ctx.ui_updates.clone();
        let window = ctx.window.clone();
        let theme = ctx.theme.clone();
        let animations = ctx.animations.clone();
        let focus_commands = ctx.focus_commands.clone();
        let make_view = self.make_view.clone();

        // Mount initial items synchronously.
        let initial_items = runtime.untrack(|| with_property(&self.items, |v| v.clone()));
        let mut initial_state = Vec::with_capacity(initial_items.len());
        for item in &initial_items {
            let child_scope = runtime.create_child_scope(parent_scope_id);
            let root = runtime.with_scope(child_scope.id(), || {
                let mut child_ctx = WidgetContext {
                    layout: ctx.layout,
                    scene: ctx.scene,
                    runtime: ctx.runtime,
                    scope: child_scope.clone(),
                    theme: ctx.theme.clone(),
                    animations: ctx.animations.clone(),
                    focus_commands: ctx.focus_commands.clone(),
                    tree: ctx.tree,
                    parent: Some(parent_widget),
                    window: ctx.window.clone(),
                    text_system: ctx.text_system,
                    ui_updates: ctx.ui_updates.clone(),
                };
                let view = (make_view.as_ref())(item);
                let body = view.body();
                body.mount(&mut child_ctx)
            });
            initial_state.push(ItemState {
                scope: child_scope.id(),
                root,
            });
        }
        if let Some(lpw) = layout_parent_widget {
            ctx.tree.sync_layout_children(lpw, ctx.layout);
        }

        if self.items.is_constant() {
            return id;
        }

        let state: Rc<RefCell<Vec<ItemState>>> = Rc::new(RefCell::new(initial_state));
        let first_run = Rc::new(Cell::new(true));

        bind_property(&ctx.scope, &self.items, move |items: &Vec<T>| {
            if first_run.get() {
                first_run.set(false);
                return;
            }

            let items = items.clone();
            let runtime = runtime.clone();
            let host = ui_updates.clone();
            let state = state.clone();
            let make_view = make_view.clone();
            let window = window.clone();
            let theme = theme.clone();
            let animations = animations.clone();
            let focus_commands = focus_commands.clone();

            let host_inner = host.clone();
            host.update_tree(move |layout, tree, text_system, scene| {
                for item in state.borrow_mut().drain(..) {
                    runtime.dispose_scope(item.scope);
                    tree.remove_subtree(item.root, layout, text_system);
                }

                let mut new_state = Vec::with_capacity(items.len());
                for item in &items {
                    let child_scope = runtime.create_child_scope(parent_scope_id);
                    let root = runtime.with_scope(child_scope.id(), || {
                        let mut child_ctx = WidgetContext {
                            layout,
                            scene,
                            runtime: &runtime,
                            scope: child_scope.clone(),
                            theme: theme.clone(),
                            animations: animations.clone(),
                            focus_commands: focus_commands.clone(),
                            tree,
                            parent: Some(parent_widget),
                            window: window.clone(),
                            text_system,
                            ui_updates: host_inner.clone(),
                        };
                        let view = (make_view.as_ref())(item);
                        let body = view.body();
                        body.mount(&mut child_ctx)
                    });

                    new_state.push(ItemState {
                        scope: child_scope.id(),
                        root,
                    });
                }

                *state.borrow_mut() = new_state;

                if let Some(lpw) = layout_parent_widget {
                    tree.sync_layout_children(lpw, layout);
                }
            });
        });

        id
    }
}

/// Keyed dynamic list widget that diffs items by key `K`, preserving existing
/// item subtrees, focus, and reactive scopes across updates and reorders.
///
/// Accepts `Signal<Vec<T>>`, `Memo<Vec<T>>`, `Property::derived`, or static `Vec<T>`.
pub struct ForEachKeyed<T, K, KF, F> {
    items: Property<Vec<T>>,
    key_fn: Rc<KF>,
    make_view: Rc<F>,
    _marker: std::marker::PhantomData<K>,
}

impl<T, K, KF, F, V> ForEachKeyed<T, K, KF, F>
where
    T: Clone + 'static,
    K: Eq + Hash + Clone + 'static,
    KF: Fn(&T) -> K + 'static,
    F: Fn(&T) -> V + 'static,
    V: View + 'static,
{
    pub fn new(items: impl IntoProperty<Vec<T>>, key_fn: KF, make_view: F) -> Self {
        Self {
            items: items.into_property(),
            key_fn: Rc::new(key_fn),
            make_view: Rc::new(make_view),
            _marker: std::marker::PhantomData,
        }
    }
}

impl<T, K, KF, F, V> Widget for ForEachKeyed<T, K, KF, F>
where
    T: Clone + 'static,
    K: Eq + Hash + Clone + 'static,
    KF: Fn(&T) -> K + 'static,
    F: Fn(&T) -> V + 'static,
    V: View + 'static,
{
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let id = ctx.add_node(None, None);

        let runtime: ReactiveRuntime = ctx.runtime.clone();
        let parent_scope_id = ctx.scope.id();
        let parent_widget = id;
        let layout_parent_widget = ctx.nearest_layout_parent_widget().map(|(wid, _)| wid);
        let ui_updates = ctx.ui_updates.clone();
        let window = ctx.window.clone();
        let theme = ctx.theme.clone();
        let animations = ctx.animations.clone();
        let focus_commands = ctx.focus_commands.clone();
        let key_fn = self.key_fn.clone();
        let make_view = self.make_view.clone();

        // Mount initial items synchronously.
        let initial_items = runtime.untrack(|| with_property(&self.items, |v| v.clone()));
        let mut initial_entries: Vec<(K, ItemState)> = Vec::with_capacity(initial_items.len());
        for item in &initial_items {
            let key = (key_fn.as_ref())(item);
            let child_scope = runtime.create_child_scope(parent_scope_id);
            let root = runtime.with_scope(child_scope.id(), || {
                let mut child_ctx = WidgetContext {
                    layout: ctx.layout,
                    scene: ctx.scene,
                    runtime: ctx.runtime,
                    scope: child_scope.clone(),
                    theme: ctx.theme.clone(),
                    animations: ctx.animations.clone(),
                    focus_commands: ctx.focus_commands.clone(),
                    tree: ctx.tree,
                    parent: Some(parent_widget),
                    window: ctx.window.clone(),
                    text_system: ctx.text_system,
                    ui_updates: ctx.ui_updates.clone(),
                };
                let view = (make_view.as_ref())(item);
                let body = view.body();
                body.mount(&mut child_ctx)
            });
            initial_entries.push((
                key,
                ItemState {
                    scope: child_scope.id(),
                    root,
                },
            ));
        }
        if let Some(lpw) = layout_parent_widget {
            ctx.tree.sync_layout_children(lpw, ctx.layout);
        }

        if self.items.is_constant() {
            return id;
        }

        let state: Rc<RefCell<Vec<(K, ItemState)>>> = Rc::new(RefCell::new(initial_entries));
        let first_run = Rc::new(Cell::new(true));

        bind_property(&ctx.scope, &self.items, move |items: &Vec<T>| {
            if first_run.get() {
                first_run.set(false);
                return;
            }

            let items = items.clone();
            let runtime = runtime.clone();
            let host = ui_updates.clone();
            let state = state.clone();
            let key_fn = key_fn.clone();
            let make_view = make_view.clone();
            let window = window.clone();
            let theme = theme.clone();
            let animations = animations.clone();
            let focus_commands = focus_commands.clone();

            let host_inner = host.clone();
            host.update_tree(move |layout, tree, text_system, scene| {
                let mut old_map: HashMap<K, ItemState> = state.borrow_mut().drain(..).collect();

                let mut new_entries = Vec::with_capacity(items.len());
                let mut new_child_ids = Vec::with_capacity(items.len());

                for item in &items {
                    let key = (key_fn.as_ref())(item);
                    let entry = if let Some(reused) = old_map.remove(&key) {
                        reused
                    } else {
                        let child_scope = runtime.create_child_scope(parent_scope_id);
                        let root = runtime.with_scope(child_scope.id(), || {
                            let mut child_ctx = WidgetContext {
                                layout,
                                scene,
                                runtime: &runtime,
                                scope: child_scope.clone(),
                                theme: theme.clone(),
                                animations: animations.clone(),
                                focus_commands: focus_commands.clone(),
                                tree,
                                parent: Some(parent_widget),
                                window: window.clone(),
                                text_system,
                                ui_updates: host_inner.clone(),
                            };
                            let view = (make_view.as_ref())(item);
                            let body = view.body();
                            body.mount(&mut child_ctx)
                        });
                        ItemState {
                            scope: child_scope.id(),
                            root,
                        }
                    };

                    new_child_ids.push(entry.root);
                    new_entries.push((key, entry));
                }

                for (_, removed) in old_map {
                    runtime.dispose_scope(removed.scope);
                    tree.remove_subtree(removed.root, layout, text_system);
                }

                tree.set_children(parent_widget, new_child_ids);
                *state.borrow_mut() = new_entries;

                if let Some(lpw) = layout_parent_widget {
                    tree.sync_layout_children(lpw, layout);
                }
            });
        });

        id
    }
}
