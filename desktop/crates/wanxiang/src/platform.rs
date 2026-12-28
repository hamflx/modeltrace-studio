/// Visual design language & platform adaptation style.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PlatformStyle {
    /// Wanxiang's balanced cross-platform Slate/Indigo design language.
    #[default]
    Modern,
    /// Apple macOS Aqua / Tahoe Human Interface Guidelines:
    /// generous concentric radii, left traffic lights, glowing focus halos, and glass materials.
    MacOS,
    /// Microsoft Windows 11 Fluent Design 2 / WinUI 3:
    /// 4px/8px progressive radii, right caption buttons, bottom-accent TextBox, Mica & Acrylic.
    Windows,
    /// Full Apple Liquid Glass showcase aesthetic:
    /// squircle optical-refraction panels, capsule controls, specular rims, vibrant backdrops.
    LiquidGlass,
}

impl PlatformStyle {
    /// Detect the host operating system's native platform style at compile time.
    pub const fn native() -> Self {
        #[cfg(target_os = "macos")]
        {
            PlatformStyle::MacOS
        }
        #[cfg(target_os = "windows")]
        {
            PlatformStyle::Windows
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            PlatformStyle::Modern
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            PlatformStyle::Modern => "Modern",
            PlatformStyle::MacOS => "macOS Tahoe",
            PlatformStyle::Windows => "Windows 11 Fluent",
            PlatformStyle::LiquidGlass => "Liquid Glass",
        }
    }

    pub const fn uses_left_traffic_lights(self) -> bool {
        matches!(self, PlatformStyle::MacOS | PlatformStyle::LiquidGlass)
    }
}

/// Platform-native keyboard focus indicator visual style.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FocusRingStyle {
    #[default]
    AccentBorder,
    /// Apple macOS translucent glowing halo around focused controls.
    MacOsGlow,
    /// Windows 11 Fluent 2 crisp high-contrast dual outer/inner border.
    WindowsFluent,
}
