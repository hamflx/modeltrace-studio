use crate::widget::Widget;

/// A user-defined component that produces a widget tree.
///
/// This models the "struct component + body()" pattern from the design:
/// components hold state (Signals) and describe their UI via `body()`.
pub trait View: 'static {
    type Body: Widget + 'static;

    fn body(&self) -> Self::Body;
}

