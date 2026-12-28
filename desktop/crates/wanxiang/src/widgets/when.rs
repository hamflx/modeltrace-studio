use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::{
    animation::AnimationClock,
    component::View,
    focus::FocusCommandQueue,
    property::{bind_property, with_property, IntoProperty, Property},
    reactive::{ReactiveRuntime, ScopeId, Signal},
    theme::Theme,
    ui_update::UiUpdateHost,
    widget::{Widget, WidgetContext, WidgetId},
    window::WindowHandle,
};

/// Structural widget for conditional rendering using two `View` branches.
///
/// Accepts any `impl IntoProperty<bool>` (`Signal<bool>`, `Memo<bool>`,
/// `Property::derived`, or constant `bool`).
pub struct When<Then, Else> {
    cond: Property<bool>,
    then_view: Then,
    else_view: Else,
}

impl<Then, Else> When<Then, Else> {
    pub fn new(cond: impl IntoProperty<bool>, then_view: Then, else_view: Else) -> Self {
        Self {
            cond: cond.into_property(),
            then_view,
            else_view,
        }
    }
}

#[derive(Clone, Copy)]
struct BranchState {
    scope: ScopeId,
    root: WidgetId,
    is_then: bool,
}

impl<Then, Else, VThen, VElse> Widget for When<Then, Else>
where
    Then: Fn() -> VThen + Clone + 'static,
    Else: Fn() -> VElse + Clone + 'static,
    VThen: View + 'static,
    VElse: View + 'static,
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

        let then_fn = self.then_view.clone();
        let else_fn = self.else_view.clone();

        // Mount the initial branch synchronously so the very first frame is complete.
        let initial_is_then = runtime.untrack(|| with_property(&self.cond, |b| *b));
        let initial_branch = if initial_is_then {
            mount_branch_in_ctx(ctx, parent_scope_id, parent_widget, &then_fn, true)
        } else {
            mount_branch_in_ctx(ctx, parent_scope_id, parent_widget, &else_fn, false)
        };
        if let Some(lpw) = layout_parent_widget {
            ctx.tree.sync_layout_children(lpw, ctx.layout);
        }

        if self.cond.is_constant() {
            return id;
        }

        let state: Rc<RefCell<Option<BranchState>>> = Rc::new(RefCell::new(Some(initial_branch)));
        let first_run = Rc::new(Cell::new(true));

        bind_property(&ctx.scope, &self.cond, move |desired: &bool| {
            let desired_is_then = *desired;
            if first_run.get() {
                first_run.set(false);
                return;
            }

            if let Some(current) = *state.borrow() {
                if current.is_then == desired_is_then {
                    return;
                }
            }

            let runtime = runtime.clone();
            let ui_host = ui_updates.clone();
            let state = state.clone();
            let then_fn = then_fn.clone();
            let else_fn = else_fn.clone();
            let window = window.clone();
            let theme = theme.clone();
            let animations = animations.clone();
            let focus_commands = focus_commands.clone();

            let host_inner = ui_host.clone();
            ui_host.update_tree(move |layout, tree, text_system, scene| {
                if let Some(current) = *state.borrow() {
                    if current.is_then == desired_is_then {
                        return;
                    }
                }

                if let Some(old) = state.borrow_mut().take() {
                    runtime.dispose_scope(old.scope);
                    tree.remove_subtree(old.root, layout, text_system);
                }

                let new_branch = if desired_is_then {
                    mount_branch_deferred(
                        layout,
                        tree,
                        text_system,
                        scene,
                        &runtime,
                        parent_scope_id,
                        parent_widget,
                        window.clone(),
                        theme.clone(),
                        animations.clone(),
                        focus_commands.clone(),
                        host_inner.clone(),
                        &then_fn,
                        true,
                    )
                } else {
                    mount_branch_deferred(
                        layout,
                        tree,
                        text_system,
                        scene,
                        &runtime,
                        parent_scope_id,
                        parent_widget,
                        window.clone(),
                        theme.clone(),
                        animations.clone(),
                        focus_commands.clone(),
                        host_inner.clone(),
                        &else_fn,
                        false,
                    )
                };

                *state.borrow_mut() = Some(new_branch);

                if let Some(lpw) = layout_parent_widget {
                    tree.sync_layout_children(lpw, layout);
                }
            });
        });

        id
    }
}

fn mount_branch_in_ctx<F, V>(
    ctx: &mut WidgetContext<'_>,
    parent_scope: ScopeId,
    parent_widget: WidgetId,
    make_view: &F,
    is_then: bool,
) -> BranchState
where
    F: Fn() -> V,
    V: View + 'static,
{
    let runtime = ctx.runtime.clone();
    let child_scope = runtime.create_child_scope(parent_scope);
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
        let view = make_view();
        let body = view.body();
        body.mount(&mut child_ctx)
    });

    BranchState {
        scope: child_scope.id(),
        root,
        is_then,
    }
}

#[allow(clippy::too_many_arguments)]
fn mount_branch_deferred<F, V>(
    layout: &mut crate::layout::LayoutEngine,
    tree: &mut crate::widget::WidgetTree,
    text_system: &mut crate::text::TextSystem,
    scene: &mut crate::scene::Scene,
    runtime: &ReactiveRuntime,
    parent_scope: ScopeId,
    parent_widget: WidgetId,
    window: WindowHandle,
    theme: Signal<Theme>,
    animations: AnimationClock,
    focus_commands: FocusCommandQueue,
    ui_updates: UiUpdateHost,
    make_view: &F,
    is_then: bool,
) -> BranchState
where
    F: Fn() -> V,
    V: View + 'static,
{
    let child_scope = runtime.create_child_scope(parent_scope);
    let root = runtime.with_scope(child_scope.id(), || {
        let mut child_ctx = WidgetContext {
            layout,
            scene,
            runtime,
            scope: child_scope.clone(),
            theme,
            animations,
            focus_commands,
            tree,
            parent: Some(parent_widget),
            window,
            text_system,
            ui_updates,
        };
        let view = make_view();
        let body = view.body();
        body.mount(&mut child_ctx)
    });

    BranchState {
        scope: child_scope.id(),
        root,
        is_then,
    }
}
