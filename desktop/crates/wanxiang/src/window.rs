use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc, Mutex,
};

use winit::{
    dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize},
    event_loop::ActiveEventLoop,
    window::{Window, WindowAttributes, WindowLevel},
};

use crate::style::CursorIcon;

/// Usable work area (excluding OS taskbar / dock / menu bar) of a display monitor
/// in physical pixels alongside its DPI scale factor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonitorWorkArea {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f64,
}

/// Straight-alpha RGBA8 application icon attached to a native OS window
/// (titlebar, taskbar, Alt-Tab switcher).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowIcon {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl WindowIcon {
    /// Construct a validated icon from straight-alpha RGBA8 pixels (`width * height * 4`).
    pub fn from_rgba(rgba: Vec<u8>, width: u32, height: u32) -> Result<Self, String> {
        if width == 0 || height == 0 {
            return Err("icon width and height must be non-zero".to_string());
        }
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| "icon dimensions overflow".to_string())?;
        if rgba.len() != expected {
            return Err(format!(
                "icon RGBA byte length {} does not match {}x{}x4 ({})",
                rgba.len(),
                width,
                height,
                expected
            ));
        }
        Ok(Self {
            rgba,
            width,
            height,
        })
    }

    pub(crate) fn to_winit(&self) -> Option<winit::window::Icon> {
        winit::window::Icon::from_rgba(self.rgba.clone(), self.width, self.height).ok()
    }
}

/// Native window creation options supporting standard windows as well as borderless,
/// transparent, always-on-top, non-activating floating popups.
#[derive(Clone, Debug)]
pub struct WindowOptions {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub decorations: bool,
    pub transparent: bool,
    pub resizable: bool,
    pub visible: bool,
    pub always_on_top: bool,
    pub skip_taskbar: bool,
    /// When `false`, creating or showing the window avoids stealing keyboard focus
    /// from the user's currently active foreground application.
    pub active_on_show: bool,
    pub initial_position: Option<(i32, i32)>,
    /// Optional window titlebar / small icon (typically 32x32 or 64x64 RGBA8).
    pub icon: Option<WindowIcon>,
    /// Optional high-resolution taskbar / Alt-Tab icon on Windows (falls back to `icon`).
    pub taskbar_icon: Option<WindowIcon>,
}

impl Default for WindowOptions {
    fn default() -> Self {
        Self {
            title: "Wanxiang".to_string(),
            width: 1024,
            height: 700,
            decorations: true,
            transparent: false,
            resizable: true,
            visible: true,
            always_on_top: false,
            skip_taskbar: false,
            active_on_show: true,
            initial_position: None,
            icon: None,
            taskbar_icon: None,
        }
    }
}

struct HeadlessState {
    width: Mutex<u32>,
    height: Mutex<u32>,
    scale_factor: f32,
    redraw_requests: AtomicUsize,
    cursor: Mutex<CursorIcon>,
    minimized: AtomicBool,
    maximized: AtomicBool,
    visible: AtomicBool,
    always_on_top: AtomicBool,
    position: Mutex<(i32, i32)>,
    drag_count: AtomicUsize,
    work_area: Mutex<MonitorWorkArea>,
}

#[derive(Clone)]
enum WindowInner {
    Real {
        window: Arc<Window>,
        close_requested: Arc<AtomicBool>,
        surface_invalidated: Arc<AtomicBool>,
    },
    Headless {
        state: Arc<HeadlessState>,
        close_requested: Arc<AtomicBool>,
    },
}

/// Cheaply cloneable handle to either a native `winit` window or a headless
/// test window.
#[derive(Clone)]
pub struct WindowHandle {
    inner: WindowInner,
}

impl WindowHandle {
    /// Wrap a newly created `winit` window.
    pub fn from_winit(window: Arc<Window>) -> Self {
        window.set_ime_allowed(true);
        let surface_invalidated = Arc::new(AtomicBool::new(false));
        #[cfg(target_os = "windows")]
        win32_install_surface_recovery_hook(&window, surface_invalidated.clone());
        Self {
            inner: WindowInner::Real {
                window,
                close_requested: Arc::new(AtomicBool::new(false)),
                surface_invalidated,
            },
        }
    }

    /// Consume any OS-level surface invalidation signal (Windows display topology change,
    /// monitor power wake, session unlock, or DWM reset) so the runtime reconfigures the
    /// swapchain on the upcoming paint pass.
    pub(crate) fn take_surface_invalidated(&self) -> bool {
        match &self.inner {
            WindowInner::Real {
                surface_invalidated, ..
            } => surface_invalidated.swap(false, Ordering::AcqRel),
            WindowInner::Headless { .. } => false,
        }
    }

    /// Create a headless window handle for automated UI tests without an OS display.
    pub fn headless(width: u32, height: u32, scale_factor: f32) -> Self {
        Self {
            inner: WindowInner::Headless {
                state: Arc::new(HeadlessState {
                    width: Mutex::new(width),
                    height: Mutex::new(height),
                    scale_factor,
                    redraw_requests: AtomicUsize::new(0),
                    cursor: Mutex::new(CursorIcon::Default),
                    minimized: AtomicBool::new(false),
                    maximized: AtomicBool::new(false),
                    visible: AtomicBool::new(true),
                    always_on_top: AtomicBool::new(false),
                    position: Mutex::new((0, 0)),
                    drag_count: AtomicUsize::new(0),
                    work_area: Mutex::new(MonitorWorkArea {
                        x: 0,
                        y: 0,
                        width: (1920.0 * scale_factor) as u32,
                        height: (1040.0 * scale_factor) as u32,
                        scale_factor: scale_factor as f64,
                    }),
                }),
                close_requested: Arc::new(AtomicBool::new(false)),
            },
        }
    }

    pub fn inner_size(&self) -> PhysicalSize<u32> {
        match &self.inner {
            WindowInner::Real { window, .. } => window.inner_size(),
            WindowInner::Headless { state, .. } => PhysicalSize::new(
                *state.width.lock().unwrap(),
                *state.height.lock().unwrap(),
            ),
        }
    }

    pub fn scale_factor(&self) -> f32 {
        match &self.inner {
            WindowInner::Real { window, .. } => window.scale_factor() as f32,
            WindowInner::Headless { state, .. } => state.scale_factor,
        }
    }

    pub fn logical_size(&self) -> (f32, f32) {
        let phys = self.inner_size();
        let scale = self.scale_factor().max(0.5);
        (phys.width as f32 / scale, phys.height as f32 / scale)
    }

    pub fn request_redraw(&self) {
        match &self.inner {
            WindowInner::Real { window, .. } => window.request_redraw(),
            WindowInner::Headless { state, .. } => {
                state.redraw_requests.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    pub fn set_cursor(&self, icon: CursorIcon) {
        match &self.inner {
            WindowInner::Real { window, .. } => window.set_cursor(icon.to_winit()),
            WindowInner::Headless { state, .. } => {
                if let Ok(mut c) = state.cursor.lock() {
                    *c = icon;
                }
            }
        }
    }

    pub fn set_title(&self, title: &str) {
        if let WindowInner::Real { window, .. } = &self.inner {
            window.set_title(title);
        }
    }

    /// Hint the OS native window frame / titlebar to match dark or light theme
    /// (Windows 10/11 `DWMWA_USE_IMMERSIVE_DARK_MODE`).
    pub fn set_dark_titlebar(&self, dark: bool) {
        #[cfg(target_os = "windows")]
        if let WindowInner::Real { window, .. } = &self.inner {
            win32_set_dark_titlebar(window, dark);
        }
        #[cfg(not(target_os = "windows"))]
        let _ = dark;
    }

    /// Initiate an OS native window drag (typically from a custom titlebar).
    pub fn drag_window(&self) {
        match &self.inner {
            WindowInner::Real { window, .. } => {
                let _ = window.drag_window();
            }
            WindowInner::Headless { state, .. } => {
                state.drag_count.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    /// Minimize the window.
    pub fn minimize(&self) {
        match &self.inner {
            WindowInner::Real { window, .. } => window.set_minimized(true),
            WindowInner::Headless { state, .. } => state.minimized.store(true, Ordering::Relaxed),
        }
    }

    /// Toggle between maximized and restored window state.
    pub fn toggle_maximize(&self) {
        match &self.inner {
            WindowInner::Real { window, .. } => {
                window.set_maximized(!window.is_maximized());
            }
            WindowInner::Headless { state, .. } => {
                let prev = state.maximized.load(Ordering::Relaxed);
                state.maximized.store(!prev, Ordering::Relaxed);
            }
        }
    }

    pub fn is_maximized(&self) -> bool {
        match &self.inner {
            WindowInner::Real { window, .. } => window.is_maximized(),
            WindowInner::Headless { state, .. } => state.maximized.load(Ordering::Relaxed),
        }
    }

    pub fn is_minimized(&self) -> bool {
        match &self.inner {
            WindowInner::Real { window, .. } => window.is_minimized().unwrap_or(false),
            WindowInner::Headless { state, .. } => state.minimized.load(Ordering::Relaxed),
        }
    }

    pub fn set_visible(&self, visible: bool) {
        match &self.inner {
            WindowInner::Real { window, .. } => window.set_visible(visible),
            WindowInner::Headless { state, .. } => state.visible.store(visible, Ordering::Relaxed),
        }
    }

    pub fn set_always_on_top(&self, on_top: bool) {
        match &self.inner {
            WindowInner::Real { window, .. } => {
                window.set_window_level(if on_top {
                    WindowLevel::AlwaysOnTop
                } else {
                    WindowLevel::Normal
                });
            }
            WindowInner::Headless { state, .. } => {
                state.always_on_top.store(on_top, Ordering::Relaxed);
            }
        }
    }

    pub fn set_outer_position_phys(&self, x: i32, y: i32) {
        match &self.inner {
            WindowInner::Real { window, .. } => {
                window.set_outer_position(PhysicalPosition::new(x, y));
            }
            WindowInner::Headless { state, .. } => {
                if let Ok(mut p) = state.position.lock() {
                    *p = (x, y);
                }
            }
        }
    }

    pub fn set_inner_size_phys(&self, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        match &self.inner {
            WindowInner::Real { window, .. } => {
                let _ = window.request_inner_size(PhysicalSize::new(w, h));
            }
            WindowInner::Headless { state, .. } => {
                *state.width.lock().unwrap() = w;
                *state.height.lock().unwrap() = h;
            }
        }
    }

    pub fn set_inner_size_logical(&self, width: f32, height: f32) {
        let scale = self.scale_factor().max(0.5);
        self.set_inner_size_phys(
            (width.max(1.0) * scale).ceil() as u32,
            (height.max(1.0) * scale).ceil() as u32,
        );
    }

    /// Position, resize, and reveal a floating topmost popup window WITHOUT
    /// stealing keyboard focus from the user's active foreground application.
    pub fn show_popup_rect(&self, x: i32, y: i32, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        match &self.inner {
            WindowInner::Real { window, .. } => {
                #[cfg(target_os = "windows")]
                {
                    if win32_show_no_activate(window, x, y, w as i32, h as i32) {
                        window.request_redraw();
                        return;
                    }
                }
                let _ = window.request_inner_size(PhysicalSize::new(w, h));
                window.set_outer_position(PhysicalPosition::new(x, y));
                window.set_window_level(WindowLevel::AlwaysOnTop);
                window.set_visible(true);
                window.request_redraw();
            }
            WindowInner::Headless { state, .. } => {
                *state.position.lock().unwrap() = (x, y);
                *state.width.lock().unwrap() = w;
                *state.height.lock().unwrap() = h;
                state.always_on_top.store(true, Ordering::Relaxed);
                state.visible.store(true, Ordering::Relaxed);
                state.redraw_requests.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    /// Reliably hide a floating popup window (including Win32 `SWP_HIDEWINDOW`
    /// so a transparent topmost HWND never intercepts pointer input while hidden).
    pub fn hide_window(&self) {
        match &self.inner {
            WindowInner::Real { window, .. } => {
                #[cfg(target_os = "windows")]
                {
                    if win32_hide(window) {
                        return;
                    }
                }
                window.set_visible(false);
            }
            WindowInner::Headless { state, .. } => {
                state.visible.store(false, Ordering::Relaxed);
            }
        }
    }

    /// Query the primary monitor's usable work area (excluding OS taskbar / dock).
    pub fn primary_monitor_work_area(&self) -> Option<MonitorWorkArea> {
        match &self.inner {
            WindowInner::Real { window, .. } => {
                let scale = window
                    .primary_monitor()
                    .or_else(|| window.current_monitor())
                    .map(|m| m.scale_factor())
                    .unwrap_or_else(|| window.scale_factor());

                #[cfg(target_os = "windows")]
                {
                    if let Some((x, y, w, h)) = win32_primary_work_area() {
                        return Some(MonitorWorkArea {
                            x,
                            y,
                            width: w,
                            height: h,
                            scale_factor: scale,
                        });
                    }
                }

                let monitor = window
                    .primary_monitor()
                    .or_else(|| window.current_monitor())?;
                let pos = monitor.position();
                let size = monitor.size();
                Some(MonitorWorkArea {
                    x: pos.x,
                    y: pos.y,
                    width: size.width,
                    height: size.height,
                    scale_factor: monitor.scale_factor(),
                })
            }
            WindowInner::Headless { state, .. } => Some(*state.work_area.lock().unwrap()),
        }
    }

    /// Request application window close (honored by the event loop on the next tick).
    pub fn request_close(&self) {
        match &self.inner {
            WindowInner::Real {
                window,
                close_requested,
                ..
            } => {
                close_requested.store(true, Ordering::Relaxed);
                window.request_redraw();
            }
            WindowInner::Headless {
                close_requested, ..
            } => {
                close_requested.store(true, Ordering::Relaxed);
            }
        }
    }

    pub fn is_close_requested(&self) -> bool {
        match &self.inner {
            WindowInner::Real {
                close_requested, ..
            }
            | WindowInner::Headless {
                close_requested, ..
            } => close_requested.load(Ordering::Relaxed),
        }
    }

    pub fn set_ime_cursor_area(&self, x_logical: f32, y_logical: f32, w_logical: f32, h_logical: f32) {
        if let WindowInner::Real { window, .. } = &self.inner {
            window.set_ime_cursor_area(
                LogicalPosition::new(x_logical as f64, y_logical as f64),
                LogicalSize::new(w_logical.max(1.0) as f64, h_logical.max(1.0) as f64),
            );
        }
    }

    pub fn winit_window(&self) -> Option<Arc<Window>> {
        match &self.inner {
            WindowInner::Real { window, .. } => Some(window.clone()),
            WindowInner::Headless { .. } => None,
        }
    }

    /// Number of redraw requests observed (useful in headless tests).
    pub fn headless_redraw_count(&self) -> usize {
        match &self.inner {
            WindowInner::Real { .. } => 0,
            WindowInner::Headless { state, .. } => state.redraw_requests.load(Ordering::Relaxed),
        }
    }

    /// Number of window drag requests observed in headless mode.
    pub fn headless_drag_count(&self) -> usize {
        match &self.inner {
            WindowInner::Real { .. } => 0,
            WindowInner::Headless { state, .. } => state.drag_count.load(Ordering::Relaxed),
        }
    }

    /// Last cursor icon set (useful in headless tests).
    pub fn headless_cursor(&self) -> CursorIcon {
        match &self.inner {
            WindowInner::Real { .. } => CursorIcon::Default,
            WindowInner::Headless { state, .. } => state.cursor.lock().map(|c| *c).unwrap_or_default(),
        }
    }

    pub fn headless_is_visible(&self) -> bool {
        match &self.inner {
            WindowInner::Real { .. } => true,
            WindowInner::Headless { state, .. } => state.visible.load(Ordering::Relaxed),
        }
    }

    pub fn headless_position(&self) -> (i32, i32) {
        match &self.inner {
            WindowInner::Real { .. } => (0, 0),
            WindowInner::Headless { state, .. } => *state.position.lock().unwrap(),
        }
    }

    pub fn set_headless_work_area(&self, area: MonitorWorkArea) {
        if let WindowInner::Headless { state, .. } = &self.inner {
            *state.work_area.lock().unwrap() = area;
        }
    }
}

pub fn create_window(
    event_loop: &ActiveEventLoop,
    title: &str,
    width: u32,
    height: u32,
) -> WindowHandle {
    create_window_with_options(
        event_loop,
        &WindowOptions {
            title: title.to_string(),
            width,
            height,
            ..Default::default()
        },
    )
}

pub fn create_window_with_decorations(
    event_loop: &ActiveEventLoop,
    title: &str,
    width: u32,
    height: u32,
    decorations: bool,
) -> WindowHandle {
    create_window_with_options(
        event_loop,
        &WindowOptions {
            title: title.to_string(),
            width,
            height,
            decorations,
            ..Default::default()
        },
    )
}

pub fn create_window_with_options(
    event_loop: &ActiveEventLoop,
    options: &WindowOptions,
) -> WindowHandle {
    let mut attrs = WindowAttributes::default()
        .with_title(options.title.clone())
        .with_inner_size(LogicalSize::new(options.width.max(1), options.height.max(1)))
        .with_decorations(options.decorations)
        .with_transparent(options.transparent)
        .with_resizable(options.resizable)
        .with_visible(options.visible)
        .with_active(options.active_on_show)
        .with_window_level(if options.always_on_top {
            WindowLevel::AlwaysOnTop
        } else {
            WindowLevel::Normal
        });

    if let Some((x, y)) = options.initial_position {
        attrs = attrs.with_position(PhysicalPosition::new(x, y));
    }
    if let Some(ref ic) = options.icon {
        if let Some(wi) = ic.to_winit() {
            attrs = attrs.with_window_icon(Some(wi));
        }
    }

    #[cfg(target_os = "windows")]
    {
        use winit::platform::windows::WindowAttributesExtWindows;
        if let Some(ic) = options.taskbar_icon.as_ref().or(options.icon.as_ref()) {
            if let Some(wi) = ic.to_winit() {
                attrs = attrs.with_taskbar_icon(Some(wi));
            }
        }
        if options.skip_taskbar {
            attrs = attrs.with_skip_taskbar(true);
        }
        if options.transparent {
            // Avoid Win32 GDI redirection bitmap flicker behind transparent DX12/DirectComposition surfaces.
            attrs = attrs.with_no_redirection_bitmap(true);
        }
    }

    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::WindowAttributesExtMacOS;
        if options.transparent && !options.decorations {
            attrs = attrs.with_has_shadow(false);
        }
    }

    let window = Arc::new(
        event_loop
            .create_window(attrs)
            .expect("failed to create window"),
    );

    #[cfg(target_os = "windows")]
    {
        win32_configure_floating_styles(&window, options.skip_taskbar, !options.active_on_show);
    }

    WindowHandle::from_winit(window)
}

// ---------------------------------------------------------------------------
// Zero-dependency Win32 helpers for non-activating floating popups & work area
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
mod win32 {
    use std::ffi::c_void;
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winit::window::Window;

    type HWND = *mut c_void;
    type HMONITOR = *mut c_void;
    type HPOWERNOTIFY = *mut c_void;
    type BOOL = i32;
    type SUBCLASSPROC = unsafe extern "system" fn(
        hwnd: HWND,
        u_msg: u32,
        w_param: usize,
        l_param: isize,
        u_id_subclass: usize,
        dw_ref_data: usize,
    ) -> isize;

    const GWL_EXSTYLE: i32 = -20;
    const WS_EX_TOOLWINDOW: isize = 0x0000_0080;
    const WS_EX_NOACTIVATE: isize = 0x0800_0000;
    const HWND_TOPMOST: HWND = (-1isize) as HWND;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_FRAMECHANGED: u32 = 0x0020;
    const SWP_SHOWWINDOW: u32 = 0x0040;
    const SWP_HIDEWINDOW: u32 = 0x0080;
    const SWP_NOOWNERZORDER: u32 = 0x0200;
    const MONITOR_DEFAULTTOPRIMARY: u32 = 1;

    const WM_DISPLAYCHANGE: u32 = 0x007E;
    const WM_NCDESTROY: u32 = 0x0082;
    const WM_POWERBROADCAST: u32 = 0x0218;
    const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
    const WM_DWMCOMPOSITIONCHANGED: u32 = 0x031E;

    const PBT_APMRESUMESUSPEND: usize = 0x0007;
    const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;
    const PBT_POWERSETTINGCHANGE: usize = 0x8013;

    const WTS_CONSOLE_CONNECT: usize = 0x1;
    const WTS_REMOTE_CONNECT: usize = 0x3;
    const WTS_SESSION_UNLOCK: usize = 0x8;
    const NOTIFY_FOR_THIS_SESSION: u32 = 0;
    const DEVICE_NOTIFY_WINDOW_HANDLE: u32 = 0;
    const SURFACE_RECOVERY_SUBCLASS_ID: usize = 0x5758_5352;

    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Eq)]
    struct GUID {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    // GUID_CONSOLE_DISPLAY_STATE: {6FE69556-704A-47A0-8F24-C28D936FDA47}
    // Data: 0 = display off, 1 = display on, 2 = display dimmed.
    const GUID_CONSOLE_DISPLAY_STATE: GUID = GUID {
        data1: 0x6FE6_9556,
        data2: 0x704A,
        data3: 0x47A0,
        data4: [0x8F, 0x24, 0xC2, 0x8D, 0x93, 0x6F, 0xDA, 0x47],
    };

    #[repr(C)]
    struct POWERBROADCAST_SETTING {
        power_setting: GUID,
        data_length: u32,
        data: [u8; 1],
    }

    struct SurfaceRecoveryHook {
        invalidated: Arc<AtomicBool>,
        power_notify: HPOWERNOTIFY,
        wts_registered: bool,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct POINT {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct RECT {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct MONITORINFO {
        cb_size: u32,
        rc_monitor: RECT,
        rc_work: RECT,
        dw_flags: u32,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetWindowLongPtrW(hwnd: HWND, index: i32) -> isize;
        fn SetWindowLongPtrW(hwnd: HWND, index: i32, new_long: isize) -> isize;
        fn SetWindowPos(
            hwnd: HWND,
            hwnd_insert_after: HWND,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> BOOL;
        fn MonitorFromPoint(pt: POINT, flags: u32) -> HMONITOR;
        fn GetMonitorInfoW(hmonitor: HMONITOR, lpmi: *mut MONITORINFO) -> BOOL;
        fn InvalidateRect(hwnd: HWND, lp_rect: *const RECT, b_erase: BOOL) -> BOOL;
        fn RegisterPowerSettingNotification(
            h_recipient: HWND,
            power_setting_guid: *const GUID,
            flags: u32,
        ) -> HPOWERNOTIFY;
        fn UnregisterPowerSettingNotification(handle: HPOWERNOTIFY) -> BOOL;
    }

    #[link(name = "comctl32")]
    unsafe extern "system" {
        fn SetWindowSubclass(
            hwnd: HWND,
            pfn_subclass: SUBCLASSPROC,
            u_id_subclass: usize,
            dw_ref_data: usize,
        ) -> BOOL;
        fn DefSubclassProc(hwnd: HWND, u_msg: u32, w_param: usize, l_param: isize) -> isize;
        fn RemoveWindowSubclass(
            hwnd: HWND,
            pfn_subclass: SUBCLASSPROC,
            u_id_subclass: usize,
        ) -> BOOL;
    }

    #[link(name = "wtsapi32")]
    unsafe extern "system" {
        fn WTSRegisterSessionNotification(hwnd: HWND, dw_flags: u32) -> BOOL;
        fn WTSUnRegisterSessionNotification(hwnd: HWND) -> BOOL;
    }

    unsafe extern "system" fn surface_recovery_subclass_proc(
        hwnd: HWND,
        u_msg: u32,
        w_param: usize,
        l_param: isize,
        u_id_subclass: usize,
        dw_ref_data: usize,
    ) -> isize {
        if u_msg == WM_NCDESTROY {
            unsafe {
                let _ = RemoveWindowSubclass(hwnd, surface_recovery_subclass_proc, u_id_subclass);
                if dw_ref_data != 0 {
                    let state = Box::from_raw(dw_ref_data as *mut SurfaceRecoveryHook);
                    if state.wts_registered {
                        let _ = WTSUnRegisterSessionNotification(hwnd);
                    }
                    if !state.power_notify.is_null() {
                        let _ = UnregisterPowerSettingNotification(state.power_notify);
                    }
                }
                return DefSubclassProc(hwnd, u_msg, w_param, l_param);
            }
        }

        let should_recover = match u_msg {
            WM_DISPLAYCHANGE | WM_DWMCOMPOSITIONCHANGED => true,
            WM_WTSSESSION_CHANGE => matches!(
                w_param,
                WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT | WTS_SESSION_UNLOCK
            ),
            WM_POWERBROADCAST => match w_param {
                PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => true,
                PBT_POWERSETTINGCHANGE if l_param != 0 => unsafe {
                    let pbs = &*(l_param as *const POWERBROADCAST_SETTING);
                    pbs.power_setting == GUID_CONSOLE_DISPLAY_STATE
                        && pbs.data_length >= 1
                        && pbs.data[0] != 0
                },
                _ => false,
            },
            _ => false,
        };

        if should_recover && dw_ref_data != 0 {
            unsafe {
                let state = &*(dw_ref_data as *const SurfaceRecoveryHook);
                state.invalidated.store(true, Ordering::Release);
                let _ = InvalidateRect(hwnd, std::ptr::null(), 0);
            }
        }

        unsafe { DefSubclassProc(hwnd, u_msg, w_param, l_param) }
    }

    pub(super) fn install_surface_recovery_hook(window: &Window, invalidated: Arc<AtomicBool>) {
        let Some(hwnd) = window_hwnd(window) else {
            return;
        };
        unsafe {
            let wts_registered = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) != 0;
            let power_notify = RegisterPowerSettingNotification(
                hwnd,
                &GUID_CONSOLE_DISPLAY_STATE,
                DEVICE_NOTIFY_WINDOW_HANDLE,
            );
            let state = Box::new(SurfaceRecoveryHook {
                invalidated,
                power_notify,
                wts_registered,
            });
            let raw = Box::into_raw(state);
            let ok = SetWindowSubclass(
                hwnd,
                surface_recovery_subclass_proc,
                SURFACE_RECOVERY_SUBCLASS_ID,
                raw as usize,
            );
            if ok == 0 {
                let state = Box::from_raw(raw);
                if state.wts_registered {
                    let _ = WTSUnRegisterSessionNotification(hwnd);
                }
                if !state.power_notify.is_null() {
                    let _ = UnregisterPowerSettingNotification(state.power_notify);
                }
            }
        }
    }

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: HWND,
            dw_attribute: u32,
            pv_attribute: *const c_void,
            cb_attribute: u32,
        ) -> i32;
    }

    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;

    pub(super) fn set_dark_titlebar(window: &Window, dark: bool) {
        let Some(hwnd) = window_hwnd(window) else {
            return;
        };
        let value: BOOL = if dark { 1 } else { 0 };
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&value as *const BOOL).cast::<c_void>(),
                std::mem::size_of::<BOOL>() as u32,
            );
        }
    }

    fn window_hwnd(window: &Window) -> Option<HWND> {
        let handle = window.window_handle().ok()?;
        match handle.as_raw() {
            RawWindowHandle::Win32(win32) => Some(win32.hwnd.get() as HWND),
            _ => None,
        }
    }

    pub(super) fn configure_floating_styles(
        window: &Window,
        skip_taskbar: bool,
        no_activate: bool,
    ) {
        if !skip_taskbar && !no_activate {
            return;
        }
        let Some(hwnd) = window_hwnd(window) else {
            return;
        };
        unsafe {
            let mut ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            if skip_taskbar {
                ex |= WS_EX_TOOLWINDOW;
            }
            if no_activate {
                ex |= WS_EX_NOACTIVATE;
            }
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex);
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }

    pub(super) fn show_no_activate(window: &Window, x: i32, y: i32, w: i32, h: i32) -> bool {
        let Some(hwnd) = window_hwnd(window) else {
            return false;
        };
        unsafe {
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                x,
                y,
                w,
                h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER,
            ) != 0
        }
    }

    pub(super) fn hide(window: &Window) -> bool {
        let Some(hwnd) = window_hwnd(window) else {
            return false;
        };
        unsafe {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_HIDEWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
            ) != 0
        }
    }

    pub(super) fn primary_work_area() -> Option<(i32, i32, u32, u32)> {
        unsafe {
            let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
            if hmon.is_null() {
                return None;
            }
            let mut info = MONITORINFO {
                cb_size: std::mem::size_of::<MONITORINFO>() as u32,
                rc_monitor: RECT::default(),
                rc_work: RECT::default(),
                dw_flags: 0,
            };
            if GetMonitorInfoW(hmon, &mut info) == 0 {
                return None;
            }
            let w = (info.rc_work.right - info.rc_work.left).max(0) as u32;
            let h = (info.rc_work.bottom - info.rc_work.top).max(0) as u32;
            Some((info.rc_work.left, info.rc_work.top, w, h))
        }
    }
}

#[cfg(target_os = "windows")]
use win32::{
    configure_floating_styles as win32_configure_floating_styles, hide as win32_hide,
    install_surface_recovery_hook as win32_install_surface_recovery_hook,
    primary_work_area as win32_primary_work_area, set_dark_titlebar as win32_set_dark_titlebar,
    show_no_activate as win32_show_no_activate,
};
