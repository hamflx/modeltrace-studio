pub mod animation;
pub mod clipboard;
pub mod component;
pub mod examples;
pub mod focus;
pub mod graphics;
pub mod input;
pub mod layout;
pub mod platform;
pub mod profiler;
pub mod property;
pub mod reactive;
pub mod runtime;
pub mod scene;
pub mod style;
pub mod text;
pub mod theme;
pub mod ui_update;
pub mod widget;
pub mod widgets;
pub mod window;

/// Ergonomic re-exports for building Wanxiang applications (`use wanxiang::prelude::*;`).
pub mod prelude {
    pub use crate::animation::{AnimatedColor, AnimatedValue, AnimationClock, Easing, SpringPreset};
    pub use crate::component::View;
    pub use crate::focus::FocusHandle;
    pub use crate::input::{KeyEvent, KeyEventKind, Modifiers, MouseButton};
    pub use crate::platform::{FocusRingStyle, PlatformStyle};
    pub use crate::profiler::FrameMetrics;
    pub use crate::property::{IntoProperty, Property};
    pub use crate::reactive::{Memo, ReactiveRuntime, Scope, Signal};
    pub use crate::scene::{GlassMaterial, GradientDirection};
    pub use crate::runtime::{
        run_app, run_app_with_config, run_app_with_context, run_hosted_app, AppConfig, AppContext,
        AppProxy, HostController, HostedApp, TestHarness,
    };
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    pub use crate::runtime::spawn_hosted_app;
    pub use crate::window::{MonitorWorkArea, WindowIcon, WindowOptions};
    pub use crate::style::{Align, BoxStyle, Color, CursorIcon, Edges, Justify, Length};
    pub use crate::text::{FontFamily, FontWeight, TextAlign, TextConfig};
    pub use crate::theme::Theme;
    pub use crate::widget::Widget;
    pub use crate::widgets::*;
}

/// Convenience re-export: run the foundation demo application.
pub use runtime::run;

/// Convenience re-export: run an application built with the widget system.
pub use runtime::{
    run_app, run_app_with_config, run_app_with_context, run_hosted_app, AppConfig, AppContext,
    AppProxy, HostController, HostedApp, TestHarness,
};
#[cfg(any(target_os = "windows", target_os = "linux"))]
pub use runtime::spawn_hosted_app;
