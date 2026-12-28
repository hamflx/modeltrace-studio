use crate::layout::LayoutNodeId;
use crate::{
    reactive::{Memo, Scope, Signal},
    text::{TextLayoutId, TextSystem},
    ui_update::UiUpdateHost,
    widget::{Visual, WidgetId},
};
use std::rc::Rc;
use taffy::prelude::Style;

/// A UI property that can be a constant value, a reactive signal/memo, or a
/// reactive derived closure.
pub enum Property<T> {
    Constant(T),
    Dynamic(Signal<T>),
    DynamicMemo(Memo<T>),
    Derived(Rc<dyn Fn() -> T>),
}

impl<T: Clone> Clone for Property<T> {
    fn clone(&self) -> Self {
        match self {
            Property::Constant(v) => Property::Constant(v.clone()),
            Property::Dynamic(s) => Property::Dynamic(s.clone()),
            Property::DynamicMemo(m) => Property::DynamicMemo(m.clone()),
            Property::Derived(f) => Property::Derived(f.clone()),
        }
    }
}

impl<T> Property<T> {
    /// Construct a reactive property from a closure that reads one or more signals.
    pub fn derived(f: impl Fn() -> T + 'static) -> Self {
        Property::Derived(Rc::new(f))
    }

    /// Returns true if this property is a static constant.
    pub fn is_constant(&self) -> bool {
        matches!(self, Property::Constant(_))
    }

    /// Borrow the current value of this property, tracking reactive dependencies
    /// when called inside an effect or derived property.
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R
    where
        T: Clone + 'static,
    {
        with_property(self, f)
    }

    /// Read a clone of the current value of this property, tracking reactive dependencies.
    pub fn get(&self) -> T
    where
        T: Clone + 'static,
    {
        with_property(self, Clone::clone)
    }
}

/// Helper trait to convert different inputs into a `Property<T>`.
pub trait IntoProperty<T> {
    fn into_property(self) -> Property<T>;
}

impl<T> IntoProperty<T> for T
where
    T: 'static,
{
    fn into_property(self) -> Property<T> {
        Property::Constant(self)
    }
}

impl<T> IntoProperty<T> for Property<T> {
    fn into_property(self) -> Property<T> {
        self
    }
}

impl<T> IntoProperty<T> for Signal<T>
where
    T: Clone + 'static,
{
    fn into_property(self) -> Property<T> {
        Property::Dynamic(self)
    }
}

impl<T> IntoProperty<T> for Memo<T>
where
    T: Clone + 'static,
{
    fn into_property(self) -> Property<T> {
        Property::DynamicMemo(self)
    }
}

impl IntoProperty<String> for &str {
    fn into_property(self) -> Property<String> {
        Property::Constant(self.to_string())
    }
}

impl IntoProperty<crate::style::Color> for [f32; 4] {
    fn into_property(self) -> Property<crate::style::Color> {
        Property::Constant(crate::style::Color::from(self))
    }
}

impl IntoProperty<crate::style::Length> for f32 {
    fn into_property(self) -> Property<crate::style::Length> {
        Property::Constant(crate::style::Length::Px(self))
    }
}

/// Evaluate a property once at call time.
pub fn with_property<T, R>(prop: &Property<T>, f: impl FnOnce(&T) -> R) -> R
where
    T: Clone + 'static,
{
    match prop {
        Property::Constant(value) => f(value),
        Property::Dynamic(signal) => signal.with(f),
        Property::DynamicMemo(memo) => memo.with(f),
        Property::Derived(closure) => {
            let value = closure();
            f(&value)
        }
    }
}

/// Bind a property to an apply function using the given scope.
///
/// - Constant properties are applied once and create zero effects.
/// - Dynamic / DynamicMemo / Derived properties register an effect in `scope`
///   whose initial synchronous run performs the initial application (no double-apply).
pub fn bind_property<T>(scope: &Scope, prop: &Property<T>, apply: impl Fn(&T) + 'static)
where
    T: Clone + 'static,
{
    match prop {
        Property::Constant(value) => {
            apply(value);
        }
        Property::Dynamic(signal) => {
            let signal = signal.clone();
            let apply_rc: Rc<dyn Fn(&T)> = Rc::new(apply);
            scope.create_effect(move || {
                signal.with(|v| apply_rc(v));
            });
        }
        Property::DynamicMemo(memo) => {
            let memo = memo.clone();
            let apply_rc: Rc<dyn Fn(&T)> = Rc::new(apply);
            scope.create_effect(move || {
                memo.with(|v| apply_rc(v));
            });
        }
        Property::Derived(closure) => {
            let closure = closure.clone();
            let apply_rc: Rc<dyn Fn(&T)> = Rc::new(apply);
            scope.create_effect(move || {
                let value = closure();
                apply_rc(&value);
            });
        }
    }
}

/// Bind a property to a layout node's style via the UI update host.
pub fn bind_layout_property<T>(
    scope: &Scope,
    prop: &Property<T>,
    node: LayoutNodeId,
    ui: UiUpdateHost,
    patch: impl Fn(&T, &mut Style) + 'static,
) where
    T: Clone + 'static,
{
    let patch_rc: Rc<dyn Fn(&T, &mut Style)> = Rc::new(patch);
    bind_property(scope, prop, move |value| {
        let ui = ui.clone();
        let v = value.clone();
        let patch_fn = patch_rc.clone();
        ui.update_layout_style(node, move |style: &mut Style| {
            patch_fn(&v, style);
        });
    });
}

/// Bind a property to a widget's visual via the UI update host.
pub fn bind_visual_property<T>(
    scope: &Scope,
    prop: &Property<T>,
    widget: WidgetId,
    ui: UiUpdateHost,
    patch: impl Fn(&T, &mut Visual) + 'static,
) where
    T: Clone + 'static,
{
    let patch_rc: Rc<dyn Fn(&T, &mut Visual)> = Rc::new(patch);
    bind_property(scope, prop, move |value| {
        let ui = ui.clone();
        let v = value.clone();
        let patch_fn = patch_rc.clone();
        ui.update_visual(widget, move |visual: &mut Visual| {
            patch_fn(&v, visual);
        });
    });
}

/// Bind a property to a text layout via the UI update host.
pub fn bind_text_property<T>(
    scope: &Scope,
    prop: &Property<T>,
    layout_id: TextLayoutId,
    ui: UiUpdateHost,
    apply_text: impl Fn(&T, &mut TextSystem, TextLayoutId) + 'static,
) where
    T: Clone + 'static,
{
    let apply_rc: Rc<dyn Fn(&T, &mut TextSystem, TextLayoutId)> = Rc::new(apply_text);
    bind_property(scope, prop, move |value| {
        let ui = ui.clone();
        let v = value.clone();
        let apply_fn = apply_rc.clone();
        ui.update_text_layout(layout_id, move |ts: &mut TextSystem| {
            apply_fn(&v, ts, layout_id);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reactive::ReactiveRuntime;
    use std::cell::{Cell, RefCell};

    #[test]
    fn bind_property_applies_once_initially_and_updates() {
        let rt = ReactiveRuntime::new();
        let scope = rt.root_scope();
        let sig = scope.create_signal(10i32);
        let prop: Property<i32> = sig.clone().into_property();

        let observed = Rc::new(RefCell::new(Vec::new()));
        let observed_clone = observed.clone();
        bind_property(&scope, &prop, move |v| {
            observed_clone.borrow_mut().push(*v);
        });

        // Must be applied exactly ONCE on mount (not twice).
        assert_eq!(*observed.borrow(), vec![10]);

        sig.set(20);
        assert_eq!(*observed.borrow(), vec![10, 20]);
    }

    #[test]
    fn bind_constant_property_creates_no_effect() {
        let rt = ReactiveRuntime::new();
        let scope = rt.root_scope();
        let base_effects = rt.live_effect_count();
        let prop = 42i32.into_property();

        let calls = Rc::new(Cell::new(0));
        let calls_clone = calls.clone();
        bind_property(&scope, &prop, move |v| {
            assert_eq!(*v, 42);
            calls_clone.set(calls_clone.get() + 1);
        });

        assert_eq!(calls.get(), 1);
        assert_eq!(rt.live_effect_count(), base_effects);
    }

    #[test]
    fn bind_derived_property_reacts_to_multiple_signals() {
        let rt = ReactiveRuntime::new();
        let scope = rt.root_scope();
        let a = scope.create_signal(2i32);
        let b = scope.create_signal(3i32);
        let prop = Property::derived({
            let a = a.clone();
            let b = b.clone();
            move || a.get() + b.get()
        });

        let last = Rc::new(Cell::new(0));
        let last_clone = last.clone();
        bind_property(&scope, &prop, move |v| last_clone.set(*v));
        assert_eq!(last.get(), 5);

        a.set(10);
        assert_eq!(last.get(), 13);
        b.set(7);
        assert_eq!(last.get(), 17);
    }
}
