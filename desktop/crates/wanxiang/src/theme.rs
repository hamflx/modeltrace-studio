use crate::platform::{FocusRingStyle, PlatformStyle};
use crate::scene::GlassMaterial;
use crate::style::Color;

/// Semantic design tokens & platform geometry rules for the application's visual theme.
///
/// Stored in a reactive `Signal<Theme>` inside `WidgetContext`, enabling live
/// Light/Dark AND live Platform (`Modern` / `macOS Tahoe` / `Windows 11 Fluent` /
/// `Liquid Glass`) switching without rebuilding the widget tree.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub platform: PlatformStyle,
    pub focus_ring: FocusRingStyle,
    pub is_dark: bool,
    pub pill_buttons: bool,

    // Surfaces
    pub bg_canvas: Color,
    pub bg_surface: Color,
    pub bg_elevated: Color,
    pub bg_input: Color,
    pub bg_hover: Color,
    pub bg_active: Color,

    // Borders
    pub border: Color,
    pub border_subtle: Color,
    pub border_focus: Color,
    pub glass_border: Color,

    // Typography
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub text_on_accent: Color,

    // Semantic accents
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_active: Color,
    pub accent_subtle: Color,
    pub switch_on: Color,

    pub danger: Color,
    pub danger_hover: Color,
    pub success: Color,
    pub warning: Color,

    // Optional real GPU backdrop materials (Liquid Glass / Fluent Acrylic / Mica)
    pub glass_surface: Option<GlassMaterial>,
    pub glass_overlay: Option<GlassMaterial>,

    // Geometry tokens (logical pixels)
    pub radius_sm: f32,
    pub radius_md: f32,
    pub radius_lg: f32,
    pub control_height: f32,

    // Font sizes (logical pixels)
    pub font_size_xs: f32,
    pub font_size_sm: f32,
    pub font_size_md: f32,
    pub font_size_lg: f32,
    pub font_size_xl: f32,
}

impl Theme {
    /// Construct a theme preset for any [`PlatformStyle`] in dark or light mode.
    pub fn for_platform(platform: PlatformStyle, dark: bool) -> Self {
        match (platform, dark) {
            (PlatformStyle::Modern, true) => Self::dark(),
            (PlatformStyle::Modern, false) => Self::light(),
            (PlatformStyle::MacOS, true) => Self::macos_dark(),
            (PlatformStyle::MacOS, false) => Self::macos_light(),
            (PlatformStyle::Windows, true) => Self::windows_dark(),
            (PlatformStyle::Windows, false) => Self::windows_light(),
            (PlatformStyle::LiquidGlass, true) => Self::liquid_glass_dark(),
            (PlatformStyle::LiquidGlass, false) => Self::liquid_glass_light(),
        }
    }

    /// Host OS native theme preset.
    pub fn native(dark: bool) -> Self {
        Self::for_platform(PlatformStyle::native(), dark)
    }

    /// Wanxiang Modern dark palette (Slate / Indigo).
    pub fn dark() -> Self {
        Self {
            platform: PlatformStyle::Modern,
            focus_ring: FocusRingStyle::AccentBorder,
            is_dark: true,
            pill_buttons: false,

            bg_canvas: Color::hex(0x0F1117),
            bg_surface: Color::hex(0x161922),
            bg_elevated: Color::hex(0x1E2230),
            bg_input: Color::hex(0x12151E),
            bg_hover: Color::hex(0x262B3D),
            bg_active: Color::hex(0x2F364B),

            border: Color::hex(0x2C3245),
            border_subtle: Color::hex(0x212636),
            border_focus: Color::hex(0x6366F1),
            glass_border: Color::WHITE.with_alpha(0.18),

            text_primary: Color::hex(0xF1F5F9),
            text_secondary: Color::hex(0x94A3B8),
            text_muted: Color::hex(0x64748B),
            text_on_accent: Color::hex(0xFFFFFF),

            accent: Color::hex(0x6366F1),
            accent_hover: Color::hex(0x818CF8),
            accent_active: Color::hex(0x4F46E5),
            accent_subtle: Color::hex(0x6366F1).with_alpha(0.18),
            switch_on: Color::hex(0x6366F1),

            danger: Color::hex(0xEF4444),
            danger_hover: Color::hex(0xF87171),
            success: Color::hex(0x22C55E),
            warning: Color::hex(0xF59E0B),

            glass_surface: None,
            glass_overlay: None,

            radius_sm: 6.0,
            radius_md: 8.0,
            radius_lg: 12.0,
            control_height: 34.0,

            font_size_xs: 12.0,
            font_size_sm: 13.0,
            font_size_md: 14.0,
            font_size_lg: 18.0,
            font_size_xl: 24.0,
        }
    }

    /// Wanxiang Modern light palette.
    pub fn light() -> Self {
        Self {
            platform: PlatformStyle::Modern,
            focus_ring: FocusRingStyle::AccentBorder,
            is_dark: false,
            pill_buttons: false,

            bg_canvas: Color::hex(0xF4F6FA),
            bg_surface: Color::hex(0xFFFFFF),
            bg_elevated: Color::hex(0xF8FAFC),
            bg_input: Color::hex(0xFFFFFF),
            bg_hover: Color::hex(0xEEF2F7),
            bg_active: Color::hex(0xE2E8F0),

            border: Color::hex(0xCBD5E1),
            border_subtle: Color::hex(0xE2E8F0),
            border_focus: Color::hex(0x4F46E5),
            glass_border: Color::WHITE.with_alpha(0.65),

            text_primary: Color::hex(0x0F172A),
            text_secondary: Color::hex(0x475569),
            text_muted: Color::hex(0x94A3B8),
            text_on_accent: Color::hex(0xFFFFFF),

            accent: Color::hex(0x4F46E5),
            accent_hover: Color::hex(0x6366F1),
            accent_active: Color::hex(0x4338CA),
            accent_subtle: Color::hex(0x4F46E5).with_alpha(0.12),
            switch_on: Color::hex(0x4F46E5),

            danger: Color::hex(0xDC2626),
            danger_hover: Color::hex(0xEF4444),
            success: Color::hex(0x16A34A),
            warning: Color::hex(0xD97706),

            glass_surface: None,
            glass_overlay: None,

            radius_sm: 6.0,
            radius_md: 8.0,
            radius_lg: 12.0,
            control_height: 34.0,

            font_size_xs: 12.0,
            font_size_sm: 13.0,
            font_size_md: 14.0,
            font_size_lg: 18.0,
            font_size_xl: 24.0,
        }
    }

    /// Authentic Apple macOS Tahoe / Aqua Dark HIG theme.
    pub fn macos_dark() -> Self {
        Self {
            platform: PlatformStyle::MacOS,
            focus_ring: FocusRingStyle::MacOsGlow,
            is_dark: true,
            pill_buttons: false,

            bg_canvas: Color::hex(0x1C1C1E),
            bg_surface: Color::hex(0x262629),
            bg_elevated: Color::hex(0x323236),
            bg_input: Color::hex(0x1E1E21),
            bg_hover: Color::hex(0x3A3A3F),
            bg_active: Color::hex(0x48484D),

            border: Color::WHITE.with_alpha(0.14),
            border_subtle: Color::WHITE.with_alpha(0.08),
            border_focus: Color::hex(0x0A84FF),
            glass_border: Color::WHITE.with_alpha(0.26),

            text_primary: Color::hex(0xF5F5F7),
            text_secondary: Color::hex(0xAEAEB2),
            text_muted: Color::hex(0x8E8E93),
            text_on_accent: Color::WHITE,

            accent: Color::hex(0x0A84FF),
            accent_hover: Color::hex(0x409CFF),
            accent_active: Color::hex(0x0066D6),
            accent_subtle: Color::hex(0x0A84FF).with_alpha(0.20),
            switch_on: Color::hex(0x30D158), // Authentic Apple Green Switch

            danger: Color::hex(0xFF453A),
            danger_hover: Color::hex(0xFF6961),
            success: Color::hex(0x30D158),
            warning: Color::hex(0xFF9F0A),

            glass_surface: None,
            glass_overlay: Some(GlassMaterial::liquid_glass_dark()),

            radius_sm: 8.0,
            radius_md: 12.0,
            radius_lg: 16.0,
            control_height: 32.0,

            font_size_xs: 11.5,
            font_size_sm: 13.0,
            font_size_md: 13.5,
            font_size_lg: 18.0,
            font_size_xl: 24.0,
        }
    }

    /// Authentic Apple macOS Tahoe / Aqua Light HIG theme.
    pub fn macos_light() -> Self {
        Self {
            platform: PlatformStyle::MacOS,
            focus_ring: FocusRingStyle::MacOsGlow,
            is_dark: false,
            pill_buttons: false,

            bg_canvas: Color::hex(0xF2F2F7),
            bg_surface: Color::hex(0xFFFFFF),
            bg_elevated: Color::hex(0xF7F7FA),
            bg_input: Color::hex(0xFFFFFF),
            bg_hover: Color::hex(0xE8E8ED),
            bg_active: Color::hex(0xDCDCE2),

            border: Color::BLACK.with_alpha(0.12),
            border_subtle: Color::BLACK.with_alpha(0.07),
            border_focus: Color::hex(0x007AFF),
            glass_border: Color::WHITE.with_alpha(0.75),

            text_primary: Color::hex(0x1D1D1F),
            text_secondary: Color::hex(0x636366),
            text_muted: Color::hex(0x8E8E93),
            text_on_accent: Color::WHITE,

            accent: Color::hex(0x007AFF),
            accent_hover: Color::hex(0x2890FF),
            accent_active: Color::hex(0x005EC4),
            accent_subtle: Color::hex(0x007AFF).with_alpha(0.14),
            switch_on: Color::hex(0x34C759),

            danger: Color::hex(0xFF3B30),
            danger_hover: Color::hex(0xFF5E55),
            success: Color::hex(0x34C759),
            warning: Color::hex(0xFF9500),

            glass_surface: None,
            glass_overlay: Some(GlassMaterial::liquid_glass_light()),

            radius_sm: 8.0,
            radius_md: 12.0,
            radius_lg: 16.0,
            control_height: 32.0,

            font_size_xs: 11.5,
            font_size_sm: 13.0,
            font_size_md: 13.5,
            font_size_lg: 18.0,
            font_size_xl: 24.0,
        }
    }

    /// Authentic Microsoft Windows 11 Fluent Design 2 / WinUI 3 Dark theme.
    pub fn windows_dark() -> Self {
        Self {
            platform: PlatformStyle::Windows,
            focus_ring: FocusRingStyle::WindowsFluent,
            is_dark: true,
            pill_buttons: false,

            bg_canvas: Color::hex(0x202020),   // WinUI Mica Base
            bg_surface: Color::hex(0x272727),  // LayerFillColorDefault
            bg_elevated: Color::hex(0x2D2D2D), // ControlFillColorDefault
            bg_input: Color::hex(0x2B2B2B),
            bg_hover: Color::hex(0x353535),    // ControlFillColorSecondary
            bg_active: Color::hex(0x292929),   // ControlFillColorTertiary

            border: Color::WHITE.with_alpha(0.10),
            border_subtle: Color::WHITE.with_alpha(0.06),
            border_focus: Color::hex(0x60CDFF),
            glass_border: Color::WHITE.with_alpha(0.12),

            text_primary: Color::WHITE,
            text_secondary: Color::hex(0xC5C5C5),
            text_muted: Color::hex(0x8A8A8A),
            text_on_accent: Color::hex(0x000000), // WinUI Dark Accent text is crisp dark!

            accent: Color::hex(0x60CDFF),         // SystemAccentColorLight2
            accent_hover: Color::hex(0x76D5FF),
            accent_active: Color::hex(0x4CC2FF),
            accent_subtle: Color::hex(0x60CDFF).with_alpha(0.16),
            switch_on: Color::hex(0x60CDFF),

            danger: Color::hex(0xFF99A4),
            danger_hover: Color::hex(0xFFB3BC),
            success: Color::hex(0x6CCB5F),
            warning: Color::hex(0xFCE100),

            glass_surface: None,
            glass_overlay: Some(GlassMaterial::acrylic_dark()),

            // Fluent 2 strict progressive radii: 4px controls, 8px cards/overlays.
            radius_sm: 4.0,
            radius_md: 6.0,
            radius_lg: 8.0,
            control_height: 32.0,

            font_size_xs: 12.0,
            font_size_sm: 13.0,
            font_size_md: 14.0,
            font_size_lg: 18.0,
            font_size_xl: 24.0,
        }
    }

    /// Authentic Microsoft Windows 11 Fluent Design 2 / WinUI 3 Light theme.
    pub fn windows_light() -> Self {
        Self {
            platform: PlatformStyle::Windows,
            focus_ring: FocusRingStyle::WindowsFluent,
            is_dark: false,
            pill_buttons: false,

            bg_canvas: Color::hex(0xF3F3F3),   // WinUI Mica Base Light
            bg_surface: Color::hex(0xFBFBFB),  // LayerFillColorDefault
            bg_elevated: Color::hex(0xFFFFFF), // ControlFillColorDefault
            bg_input: Color::hex(0xFFFFFF),
            bg_hover: Color::hex(0xF5F5F5),
            bg_active: Color::hex(0xEDEDED),

            border: Color::BLACK.with_alpha(0.11),
            border_subtle: Color::BLACK.with_alpha(0.06),
            border_focus: Color::hex(0x0067C0),
            glass_border: Color::BLACK.with_alpha(0.10),

            text_primary: Color::hex(0x1A1A1A),
            text_secondary: Color::hex(0x5C5C5C),
            text_muted: Color::hex(0x888888),
            text_on_accent: Color::WHITE,

            accent: Color::hex(0x0067C0), // Windows 11 System Accent Blue
            accent_hover: Color::hex(0x1874C7),
            accent_active: Color::hex(0x00549E),
            accent_subtle: Color::hex(0x0067C0).with_alpha(0.12),
            switch_on: Color::hex(0x0067C0),

            danger: Color::hex(0xC42B1C),
            danger_hover: Color::hex(0xD13426),
            success: Color::hex(0x0F7B0F),
            warning: Color::hex(0x9D5D00),

            glass_surface: None,
            glass_overlay: Some(GlassMaterial::acrylic_light()),

            radius_sm: 4.0,
            radius_md: 6.0,
            radius_lg: 8.0,
            control_height: 32.0,

            font_size_xs: 12.0,
            font_size_sm: 13.0,
            font_size_md: 14.0,
            font_size_lg: 18.0,
            font_size_xl: 24.0,
        }
    }

    /// Full Apple Liquid Glass (macOS 26 Tahoe) Dark mode with optical refraction surfaces.
    pub fn liquid_glass_dark() -> Self {
        let mut base = Self::macos_dark();
        base.platform = PlatformStyle::LiquidGlass;
        base.pill_buttons = true;
        base.bg_canvas = Color::hex(0x0C1022);
        base.bg_surface = Color::rgba(0.16, 0.19, 0.28, 0.55);
        base.bg_elevated = Color::rgba(0.22, 0.26, 0.36, 0.65);
        base.bg_input = Color::rgba(0.10, 0.13, 0.20, 0.58);
        base.glass_border = Color::WHITE.with_alpha(0.32);
        base.glass_surface = Some(GlassMaterial::liquid_glass_dark());
        base.glass_overlay = Some(GlassMaterial::liquid_glass_dark());
        base.radius_sm = 12.0;
        base.radius_md = 16.0;
        base.radius_lg = 22.0;
        base
    }

    /// Full Apple Liquid Glass (macOS 26 Tahoe) Light mode with optical refraction surfaces.
    pub fn liquid_glass_light() -> Self {
        let mut base = Self::macos_light();
        base.platform = PlatformStyle::LiquidGlass;
        base.pill_buttons = true;
        base.bg_canvas = Color::hex(0xE8EFFA);
        base.bg_surface = Color::rgba(1.0, 1.0, 1.0, 0.58);
        base.bg_elevated = Color::rgba(1.0, 1.0, 1.0, 0.72);
        base.bg_input = Color::rgba(1.0, 1.0, 1.0, 0.66);
        base.glass_border = Color::WHITE.with_alpha(0.85);
        base.glass_surface = Some(GlassMaterial::liquid_glass_light());
        base.glass_overlay = Some(GlassMaterial::liquid_glass_light());
        base.radius_sm = 12.0;
        base.radius_md = 16.0;
        base.radius_lg = 22.0;
        base
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::dark()
    }
}
