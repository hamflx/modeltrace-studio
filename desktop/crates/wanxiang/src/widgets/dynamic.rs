use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::{
    component::View,
    property::{bind_property, with_property, IntoProperty, Property},
    reactive::{ReactiveRuntime, ScopeId},
    widget::{Widget, WidgetContext, WidgetId},
};

/// Type-erased widget wrapper allowing different branches of [`Dynamic`] / `match`
/// expressions to return completely different widget or view types.
pub struct AnyWidget {
    inner: Box<dyn Widget>,
}

impl AnyWidget {
    pub fn new<W: Widget + 'static>(widget: W) -> Self {
        Self {
            inner: Box::new(widget),
        }
    }

    pub fn from_view<V: View + 'static>(view: V) -> Self {
        Self {
            inner: Box::new(view.body()),
        }
    }
}

impl Widget for AnyWidget {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        self.inner.mount(ctx)
    }
}

/// Ergonomic `View` wrapper around any [`Widget`], avoiding boilerplate wrapper
/// structs when rendering heterogeneous widgets inside `ForEach`, `ForEachKeyed`,
/// `VirtualList`, `When`, or `Collapsible`.
pub struct AnyView {
    inner: Rc<dyn Widget>,
}

impl AnyView {
    pub fn new<W: Widget + 'static>(widget: W) -> Self {
        Self {
            inner: Rc::new(widget),
        }
    }
}

impl Widget for AnyView {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        self.inner.mount(ctx)
    }
}

impl View for AnyView {
    type Body = Self;

    fn body(&self) -> Self::Body {
        Self {
            inner: self.inner.clone(),
        }
    }
}

#[derive(Clone)]
struct DynamicState<T> {
    scope: ScopeId,
    root: WidgetId,
    value: T,
}

/// Multi-branch structural widget that mounts a dynamically chosen [`AnyWidget`]
/// whenever a reactive source (`Signal<T>`, `Memo<T>`, or `Property::derived`)
/// produces a new value (`PartialEq`).
///
/// Ideal for multi-tab navigation, page routers, inspectors, and enum-driven UI:
/// ```ignore
/// Dynamic::new(active_tab.clone(), move |tab| match tab {
///     0 => AnyWidget::from_view(TasksPage { ... }),
///     1 => AnyWidget::from_view(ControlsPage { ... }),
///     _ => AnyWidget::from_view(MetricsPage { ... }),
/// })
/// ```
pub struct Dynamic<T, F> {
    source: Property<T>,
    builder: Rc<F>,
}

impl<T, F> Dynamic<T, F>
where
    T: Clone + PartialEq + 'static,
    F: Fn(&T) -> AnyWidget + 'static,
{
    pub fn new(source: impl IntoProperty<T>, builder: F) -> Self {
        Self {
            source: source.into_property(),
            builder: Rc::new(builder),
        }
    }
}

impl<T, F> Widget for Dynamic<T, F>
where
    T: Clone + PartialEq + 'static,
    F: Fn(&T) -> AnyWidget + 'static,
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
        let builder = self.builder.clone();

        // Mount initial branch synchronously in its own child scope.
        let initial_value = runtime.untrack(|| with_property(&self.source, |v| v.clone()));
        let child_scope = runtime.create_child_scope(parent_scope_id);
        let initial_root = runtime.with_scope(child_scope.id(), || {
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
            let widget = (builder.as_ref())(&initial_value);
            widget.mount(&mut child_ctx)
        });

        if let Some(lpw) = layout_parent_widget {
            ctx.tree.sync_layout_children(lpw, ctx.layout);
        }

        if self.source.is_constant() {
            return id;
        }

        let state: Rc<RefCell<Option<DynamicState<T>>>> = Rc::new(RefCell::new(Some(DynamicState {
            scope: child_scope.id(),
            root: initial_root,
            value: initial_value,
        })));
        let first_run = Rc::new(Cell::new(true));

        bind_property(&ctx.scope, &self.source, move |desired: &T| {
            if first_run.get() {
                first_run.set(false);
                return;
            }

            if let Some(ref current) = *state.borrow() {
                if &current.value == desired {
                    return;
                }
            }

            let desired_val = desired.clone();
            let runtime = runtime.clone();
            let host = ui_updates.clone();
            let host_inner = host.clone();
            let state = state.clone();
            let builder = builder.clone();
            let window = window.clone();
            let theme = theme.clone();
            let animations = animations.clone();
            let focus_commands = focus_commands.clone();

            host.update_tree(move |layout, tree, text_system, scene| {
                if let Some(ref current) = *state.borrow() {
                    if current.value == desired_val {
                        return;
                    }
                }

                if let Some(old) = state.borrow_mut().take() {
                    runtime.dispose_scope(old.scope);
                    tree.remove_subtree(old.root, layout, text_system);
                }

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
                    let widget = (builder.as_ref())(&desired_val);
                    widget.mount(&mut child_ctx)
                });

                *state.borrow_mut() = Some(DynamicState {
                    scope: child_scope.id(),
                    root,
                    value: desired_val.clone(),
                });

                if let Some(lpw) = layout_parent_widget {
                    tree.sync_layout_children(lpw, layout);
                }
            });
        });

        id
    }
}
