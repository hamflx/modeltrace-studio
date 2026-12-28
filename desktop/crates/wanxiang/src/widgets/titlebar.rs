use std::rc::Rc;

use crate::{
    property::{IntoProperty, Property},
    widget::{Widget, WidgetContext, WidgetId},
    widgets::{
        macos::MacTitleBar,
        windows::FluentTitleBar,
        AnyWidget, Dynamic,
    },
};

/// Cross-platform adaptive window titlebar that automatically switches live
/// between [`MacTitleBar`] (left Traffic Lights + centered title) on macOS /
/// Liquid Glass themes and [`FluentTitleBar`] (left icon + right Windows 11
/// Caption Buttons) on Windows / Modern themes.
pub struct WindowTitleBar {
    title: Property<String>,
    subtitle: Option<Property<String>>,
    trailing: Option<Rc<dyn Fn() -> AnyWidget + 'static>>,
    on_close: Option<Rc<dyn Fn() + 'static>>,
    on_minimize: Option<Rc<dyn Fn() + 'static>>,
    on_maximize: Option<Rc<dyn Fn() + 'static>>,
}

impl WindowTitleBar {
    pub fn new(title: impl IntoProperty<String>) -> Self {
        Self {
            title: title.into_property(),
            subtitle: None,
            trailing: None,
            on_close: None,
            on_minimize: None,
            on_maximize: None,
        }
    }

    pub fn subtitle(mut self, subtitle: impl IntoProperty<String>) -> Self {
        self.subtitle = Some(subtitle.into_property());
        self
    }

    /// Provide a factory closure that builds a trailing toolbar widget
    /// (called whenever the platform chrome style switches).
    pub fn trailing(mut self, builder: impl Fn() -> AnyWidget + 'static) -> Self {
        self.trailing = Some(Rc::new(builder));
        self
    }

    pub fn on_close(mut self, f: impl Fn() + 'static) -> Self {
        self.on_close = Some(Rc::new(f));
        self
    }

    pub fn on_minimize(mut self, f: impl Fn() + 'static) -> Self {
        self.on_minimize = Some(Rc::new(f));
        self
    }

    pub fn on_maximize(mut self, f: impl Fn() + 'static) -> Self {
        self.on_maximize = Some(Rc::new(f));
        self
    }
}

impl Widget for WindowTitleBar {
    fn mount(&self, ctx: &mut WidgetContext<'_>) -> WidgetId {
        let theme = ctx.theme.clone();
        let uses_mac = Property::derived(move || theme.get().platform.uses_left_traffic_lights());

        let title = self.title.clone();
        let subtitle = self.subtitle.clone();
        let trailing = self.trailing.clone();
        let on_close = self.on_close.clone();
        let on_minimize = self.on_minimize.clone();
        let on_maximize = self.on_maximize.clone();

        Dynamic::new(uses_mac, move |&is_mac| {
            if is_mac {
                let mut bar = MacTitleBar::new(title.clone());
                if let Some(ref sub) = subtitle {
                    bar = bar.subtitle(sub.clone());
                }
                if let Some(ref tr) = trailing {
                    bar = bar.trailing((tr.as_ref())());
                }
                if let Some(ref f) = on_close {
                    let f = f.clone();
                    bar = bar.on_close(move || f());
                }
                if let Some(ref f) = on_minimize {
                    let f = f.clone();
                    bar = bar.on_minimize(move || f());
                }
                if let Some(ref f) = on_maximize {
                    let f = f.clone();
                    bar = bar.on_maximize(move || f());
                }
                AnyWidget::new(bar)
            } else {
                let mut bar = FluentTitleBar::new(title.clone());
                if let Some(ref sub) = subtitle {
                    bar = bar.subtitle(sub.clone());
                }
                if let Some(ref tr) = trailing {
                    bar = bar.trailing((tr.as_ref())());
                }
                if let Some(ref f) = on_close {
                    let f = f.clone();
                    bar = bar.on_close(move || f());
                }
                if let Some(ref f) = on_minimize {
                    let f = f.clone();
                    bar = bar.on_minimize(move || f());
                }
                if let Some(ref f) = on_maximize {
                    let f = f.clone();
                    bar = bar.on_maximize(move || f());
                }
                AnyWidget::new(bar)
            }
        })
        .mount(ctx)
    }
}
