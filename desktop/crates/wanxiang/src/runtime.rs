use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use pollster::block_on;
use taffy::prelude::*;
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::KeyCode as WinitKeyCode,
    window::WindowId,
};

use crate::{
    animation::AnimationClock,
    component::View,
    focus::{emit_focus_ring, FocusCommandQueue},
    graphics::GpuContext,
    input::{
        dispatch_ui_event, map_window_event, reconcile_focus, InputState, KeyCode, KeyEvent,
        KeyEventKind, Modifiers, MouseButton, Point, PointerEvent, PointerEventKind, UiEvent,
        WheelEvent,
    },
    layout::LayoutEngine,
    profiler::{DebugOverlay, FrameMetrics},
    reactive::{ReactiveRuntime, Signal},
    scene::{Scene, NO_CLIP},
    style::Color,
    text::TextSystem,
    theme::Theme,
    ui_update::{apply_ui_updates, DirtyFlags, UiUpdateHost, UiUpdateQueue},
    widget::{render_widget_tree, Widget, WidgetContext, WidgetTree},
    window::{create_window, create_window_with_options, WindowHandle, WindowIcon, WindowOptions},
};

/// Tracks OS window visibility, idle presentation age, and bounded swapchain recovery
/// so Windows DXGI Flip-Model / DWM surfaces never linger black after screen lock,
/// display sleep, virtual-display switches, or minimize/restore.
#[derive(Clone, Debug)]
struct SurfaceLifecycle {
    was_occluded_or_minimized: bool,
    needs_reconfigure: bool,
    retry_count: u8,
    retry_deadline: Option<Instant>,
    last_present: Instant,
}

impl SurfaceLifecycle {
    const IDLE_RECONFIGURE_THRESHOLD: Duration = Duration::from_secs(10);
    const MAX_SURFACE_RETRIES: u8 = 6;

    fn new(now: Instant) -> Self {
        Self {
            was_occluded_or_minimized: false,
            needs_reconfigure: false,
            retry_count: 0,
            retry_deadline: None,
            last_present: now,
        }
    }

    fn on_resumed(&mut self) -> bool {
        self.needs_reconfigure = true;
        true
    }

    fn on_occluded(&mut self, occluded: bool) -> bool {
        if occluded {
            self.was_occluded_or_minimized = true;
            false
        } else {
            self.was_occluded_or_minimized = false;
            self.needs_reconfigure = true;
            true
        }
    }

    fn on_focused(&mut self, focused: bool, now: Instant) -> bool {
        if !focused {
            return false;
        }
        if self.was_occluded_or_minimized
            || now.saturating_duration_since(self.last_present) >= Self::IDLE_RECONFIGURE_THRESHOLD
        {
            self.was_occluded_or_minimized = false;
            self.needs_reconfigure = true;
        }
        true
    }

    fn on_cursor_entered(&mut self, now: Instant) -> bool {
        if self.was_occluded_or_minimized
            || now.saturating_duration_since(self.last_present) >= Self::IDLE_RECONFIGURE_THRESHOLD
        {
            self.was_occluded_or_minimized = false;
            self.needs_reconfigure = true;
            true
        } else {
            false
        }
    }

    /// Returns `true` when resized to a valid non-zero surface; `false` when minimized (`0x0`).
    fn on_resized(&mut self, width: u32, height: u32) -> bool {
        if width == 0 || height == 0 {
            self.was_occluded_or_minimized = true;
            false
        } else {
            self.was_occluded_or_minimized = false;
            self.needs_reconfigure = false;
            true
        }
    }

    fn on_present_ok(&mut self, now: Instant) {
        self.retry_count = 0;
        self.retry_deadline = None;
        self.last_present = now;
    }

    fn on_surface_error(&mut self, now: Instant) -> bool {
        const BACKOFF_MS: [u64; 6] = [50, 100, 200, 400, 600, 800];
        self.needs_reconfigure = true;
        if self.retry_count < Self::MAX_SURFACE_RETRIES {
            let idx = (self.retry_count as usize).min(BACKOFF_MS.len() - 1);
            self.retry_count = self.retry_count.saturating_add(1);
            self.retry_deadline = Some(now + Duration::from_millis(BACKOFF_MS[idx]));
            true
        } else {
            self.retry_deadline = None;
            false
        }
    }

    fn poll_retry_deadline(&mut self, now: Instant) -> bool {
        if let Some(deadline) = self.retry_deadline {
            if now >= deadline {
                self.retry_deadline = None;
                return true;
            }
        }
        false
    }
}

/// Context passed to an application's root builder closure.
pub struct AppContext {
    pub runtime: ReactiveRuntime,
    pub theme: Signal<Theme>,
    pub animations: AnimationClock,
}

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub theme: Theme,
    pub debug_overlay: bool,
    pub decorations: bool,
    pub transparent: bool,
    /// When `true`, clears the GPU swapchain with `Color::TRANSPARENT` instead of
    /// `theme.bg_canvas`, allowing rounded floating windows and popups to composite
    /// cleanly over the OS desktop.
    pub transparent_background: bool,
    pub resizable: bool,
    pub visible: bool,
    pub always_on_top: bool,
    pub skip_taskbar: bool,
    /// When `false`, creating or showing the window avoids stealing focus from
    /// the user's active foreground application (ideal for notifications/toasts).
    pub active_on_show: bool,
    pub initial_position: Option<(i32, i32)>,
    /// Optional window titlebar / small icon (RGBA8).
    pub icon: Option<WindowIcon>,
    /// Optional high-resolution taskbar / Alt-Tab icon on Windows (falls back to `icon`).
    pub taskbar_icon: Option<WindowIcon>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            title: "Wanxiang".to_string(),
            width: 1024,
            height: 700,
            theme: Theme::dark(),
            debug_overlay: false,
            decorations: true,
            transparent: false,
            transparent_background: false,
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

impl AppConfig {
    pub fn window_options(&self) -> WindowOptions {
        WindowOptions {
            title: self.title.clone(),
            width: self.width,
            height: self.height,
            decorations: self.decorations,
            transparent: self.transparent,
            resizable: self.resizable,
            visible: self.visible,
            always_on_top: self.always_on_top,
            skip_taskbar: self.skip_taskbar,
            active_on_show: self.active_on_show,
            initial_position: self.initial_position,
            icon: self.icon.clone(),
            taskbar_icon: self.taskbar_icon.clone(),
        }
    }
}

/// Internal event envelope delivered across threads into a hosted Wanxiang event loop.
pub enum HostEvent<M> {
    User(M),
    Wakeup,
    Exit,
}

/// Thread-safe (`Send + Sync + Clone`) handle for sending messages into a running
/// hosted Wanxiang application from any background thread, Tokio task, or Tauri command.
pub struct AppProxy<M: 'static> {
    proxy: EventLoopProxy<HostEvent<M>>,
}

impl<M: 'static> Clone for AppProxy<M> {
    fn clone(&self) -> Self {
        Self {
            proxy: self.proxy.clone(),
        }
    }
}

impl<M: Send + 'static> AppProxy<M> {
    pub fn send(&self, message: M) -> Result<(), M> {
        self.proxy.send_event(HostEvent::User(message)).map_err(|e| match e.0 {
            HostEvent::User(m) => m,
            _ => unreachable!(),
        })
    }

    /// Wake the hosted event loop immediately (e.g. to re-evaluate wall-clock timer deadlines).
    pub fn wake(&self) {
        let _ = self.proxy.send_event(HostEvent::Wakeup);
    }

    /// Ask the hosted event loop to exit cleanly.
    pub fn request_exit(&self) {
        let _ = self.proxy.send_event(HostEvent::Exit);
    }
}

/// Mutable controller passed to [`HostedApp`] callbacks for reading measured layout,
/// scheduling 0%-CPU wall-clock wakeups, mutating theme/window state, and requesting exit.
pub struct HostController<'a> {
    pub runtime: &'a ReactiveRuntime,
    pub theme: &'a Signal<Theme>,
    pub window: &'a WindowHandle,
    pub ui_updates: &'a UiUpdateHost,
    layout_engine: &'a mut LayoutEngine,
    widget_tree: &'a mut WidgetTree,
    text_system: &'a mut TextSystem,
    scene: &'a mut Scene,
    ui_update_queue: &'a Rc<RefCell<UiUpdateQueue>>,
    input_state: &'a mut InputState,
    focus_commands: &'a FocusCommandQueue,
    wakeup_deadline: &'a mut Option<Instant>,
    exit_requested: &'a mut bool,
}

impl<'a> HostController<'a> {
    /// Apply all queued reactive/tree/text/layout updates immediately and compute
    /// the root widget's exact intrinsic logical `(width, height)` constrained to `width_logical`.
    ///
    /// Crucial for hidden auto-sized floating popups: measures final height BEFORE
    /// revealing the OS window so it appears in one flicker-free step.
    pub fn measure_content_size(&mut self, width_logical: f32) -> Option<(f32, f32)> {
        let _ = apply_ui_updates(
            self.ui_update_queue,
            self.layout_engine,
            self.widget_tree,
            self.text_system,
            self.scene,
        );
        reconcile_focus(self.input_state, self.focus_commands, self.widget_tree);
        self.layout_engine
            .compute_layout_with_text(width_logical.max(1.0), 10_000.0, self.text_system);
        let root_id = self.widget_tree.root()?;
        let layout_id = self.widget_tree.get(root_id)?.layout_node?;
        let rect = self.layout_engine.layout(layout_id)?;
        Some((rect.width, rect.height))
    }

    /// Read the most recently computed logical `(width, height)` of the root widget.
    pub fn content_size_logical(&self) -> Option<(f32, f32)> {
        let root_id = self.widget_tree.root()?;
        let layout_id = self.widget_tree.get(root_id)?.layout_node?;
        let rect = self.layout_engine.layout(layout_id)?;
        Some((rect.width, rect.height))
    }

    /// Schedule a wall-clock wakeup (`ControlFlow::WaitUntil(deadline)`), or `None`
    /// to sleep at 0% CPU until the next OS or [`AppProxy`] event.
    pub fn set_wakeup(&mut self, deadline: Option<Instant>) {
        *self.wakeup_deadline = deadline;
    }

    /// Request graceful shutdown of the hosted event loop.
    pub fn request_exit(&mut self) {
        *self.exit_requested = true;
    }
}

/// Application trait for hosted / embedded Wanxiang windows controlled across
/// threads via [`AppProxy<M>`] with 0%-CPU wall-clock timers and content-size measurement.
pub trait HostedApp<M: Send + 'static>: 'static {
    type Root: View + 'static;

    /// Build the declarative root view once when the window initializes.
    fn build(&mut self, ctx: &AppContext, proxy: AppProxy<M>) -> Self::Root;

    /// Handle a message sent from another thread via [`AppProxy::send`].
    fn on_message(&mut self, _msg: M, _host: &mut HostController<'_>) {}

    /// Called when a wakeup deadline expires or when woken by [`AppProxy::wake`].
    fn on_timer(&mut self, _now: Instant, _host: &mut HostController<'_>) {}

    /// Called after layout recomputes (e.g. to resize/reposition an auto-sized popup).
    fn on_layout(&mut self, _content_size: (f32, f32), _host: &mut HostController<'_>) {}
}

/// Run the minimal foundation demo window.
pub fn run() {
    struct FoundationApp {
        window: Option<WindowHandle>,
        gpu: Option<GpuContext>,
        layout_engine: LayoutEngine,
        text_system: TextSystem,
        root: crate::layout::LayoutNodeId,
        child: crate::layout::LayoutNodeId,
        scene: Scene,
    }

    impl ApplicationHandler for FoundationApp {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            if self.window.is_some() {
                return;
            }
            let config = AppConfig {
                title: "Wanxiang Foundation Demo".to_string(),
                width: 800,
                height: 600,
                theme: Theme::dark(),
                debug_overlay: false,
                ..Default::default()
            };
            let window = create_window(event_loop, &config.title, config.width, config.height);
            let gpu = block_on(GpuContext::new(
                window.winit_window().expect("real window"),
                self.text_system.atlas(),
            ));
            window.request_redraw();
            self.window = Some(window);
            self.gpu = Some(gpu);
        }

        fn window_event(
            &mut self,
            event_loop: &ActiveEventLoop,
            _window_id: WindowId,
            event: WindowEvent,
        ) {
            let (Some(window), Some(gpu)) = (self.window.as_ref(), self.gpu.as_mut()) else {
                return;
            };
            match event {
                WindowEvent::CloseRequested => event_loop.exit(),
                WindowEvent::Resized(new_size) => {
                    gpu.resize(new_size);
                    window.request_redraw();
                }
                WindowEvent::RedrawRequested => {
                    let (lw, lh) = window.logical_size();
                    let scale = window.scale_factor();
                    self.layout_engine.compute_layout(lw, lh);
                    self.scene.clear();

                    if let Some(rect) = self.layout_engine.layout(self.root) {
                        self.scene.push_rect(
                            rect.x,
                            rect.y,
                            rect.width,
                            rect.height,
                            Color::rgb(0.2, 0.2, 0.2),
                            NO_CLIP,
                            scale,
                        );
                    }
                    if let Some(rect) = self.layout_engine.layout(self.child) {
                        self.scene.push_rect(
                            rect.x,
                            rect.y,
                            rect.width,
                            rect.height,
                            Color::rgb(0.2, 0.4, 0.8),
                            NO_CLIP,
                            scale,
                        );
                    }

                    match gpu.render(&self.scene, self.text_system.atlas_mut()) {
                        Ok(()) => {}
                        Err(wgpu::SurfaceError::Lost) => gpu.resize(window.inner_size()),
                        Err(wgpu::SurfaceError::OutOfMemory) => event_loop.exit(),
                        Err(_) => {}
                    }
                }
                _ => {}
            }
        }
    }

    let mut layout_engine = LayoutEngine::new();
    let root = layout_engine.new_node(
        Style {
            size: Size {
                width: Dimension::Percent(1.0),
                height: Dimension::Percent(1.0),
            },
            justify_content: Some(JustifyContent::Center),
            align_items: Some(AlignItems::Center),
            ..Default::default()
        },
        &[],
    );
    let child = layout_engine.new_node(
        Style {
            size: Size {
                width: Dimension::Percent(0.5),
                height: Dimension::Length(100.0),
            },
            ..Default::default()
        },
        &[],
    );
    layout_engine.add_child(root, child);
    layout_engine.set_root(root);

    let event_loop = EventLoop::new().expect("failed to create event loop");
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut app = FoundationApp {
        window: None,
        gpu: None,
        layout_engine,
        text_system: TextSystem::new(),
        root,
        child,
        scene: Scene::default(),
    };
    event_loop.run_app(&mut app).expect("event loop error");
}

/// Run an application built with the widget system using the default [`AppConfig`].
pub fn run_app<V, F>(build: F)
where
    V: View + 'static,
    F: FnOnce(&ReactiveRuntime) -> V,
{
    run_app_with_context(AppConfig::default(), move |ctx| build(&ctx.runtime));
}

/// Run an application built with custom [`AppConfig`].
pub fn run_app_with_config<V, F>(config: AppConfig, build: F)
where
    V: View + 'static,
    F: FnOnce(&ReactiveRuntime) -> V,
{
    run_app_with_context(config, move |ctx| build(&ctx.runtime));
}

/// Run an application with access to [`ReactiveRuntime`], reactive [`Theme`], and [`AnimationClock`].
pub fn run_app_with_context<V, F>(config: AppConfig, build: F)
where
    V: View + 'static,
    F: FnOnce(&AppContext) -> V,
{
    struct AppRunner<V, F> {
        config: AppConfig,
        build: Option<F>,
        _marker: std::marker::PhantomData<V>,
        state: Option<RunningApp>,
    }

    struct RunningApp {
        window: WindowHandle,
        gpu: GpuContext,
        layout_engine: LayoutEngine,
        scene: Scene,
        widget_tree: WidgetTree,
        reactive_runtime: ReactiveRuntime,
        theme: Signal<Theme>,
        animations: AnimationClock,
        focus_commands: FocusCommandQueue,
        input_state: InputState,
        text_system: TextSystem,
        ui_update_queue: Rc<RefCell<UiUpdateQueue>>,
        ui_update_host: UiUpdateHost,
        layout_initialized: bool,
        last_frame_time: Instant,
        surface_lifecycle: SurfaceLifecycle,
        metrics: FrameMetrics,
        debug_overlay: DebugOverlay,
    }

    impl<V, F> ApplicationHandler for AppRunner<V, F>
    where
        V: View + 'static,
        F: FnOnce(&AppContext) -> V,
    {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            if let Some(app) = self.state.as_mut() {
                if app.surface_lifecycle.on_resumed() {
                    app.window.request_redraw();
                }
                return;
            }
            let Some(build) = self.build.take() else {
                return;
            };

            // Create window initially hidden when visible=true so we can initialize the
            // GPU swapchain and present Frame 1 BEFORE revealing — preventing the classic
            // Win32 white background flash on startup!
            let mut win_opts = self.config.window_options();
            let reveal_after_first_frame = win_opts.visible;
            win_opts.visible = false;

            let window = create_window_with_options(event_loop, &win_opts);
            window.set_dark_titlebar(self.config.theme.is_dark);
            let mut text_system = TextSystem::new();
            let mut gpu = block_on(GpuContext::new_with_options(
                window.winit_window().expect("real window"),
                text_system.atlas(),
                self.config.transparent,
            ));
            let mut layout_engine = LayoutEngine::new();
            let mut scene = Scene::default();
            let mut widget_tree = WidgetTree::new();
            let reactive_runtime = ReactiveRuntime::new();
            let theme = reactive_runtime.create_signal(self.config.theme);
            let ui_update_queue = Rc::new(RefCell::new(UiUpdateQueue::new()));
            let ui_update_host = UiUpdateHost::new(ui_update_queue.clone(), window.clone());
            let animations = AnimationClock::new(reactive_runtime.clone(), ui_update_host.clone());
            let focus_commands = FocusCommandQueue::new();

            let mut layout_initialized = false;
            {
                let root_scope = reactive_runtime.root_scope();
                let app_scope = reactive_runtime.create_child_scope(root_scope.id());
                // Sync native OS titlebar dark/light chrome with reactive theme!
                {
                    let theme_watch = theme.clone();
                    let win_watch = window.clone();
                    app_scope.create_effect(move || {
                        win_watch.set_dark_titlebar(theme_watch.get().is_dark);
                    });
                }
                let app_ctx = AppContext {
                    runtime: reactive_runtime.clone(),
                    theme: theme.clone(),
                    animations: animations.clone(),
                };
                let app = reactive_runtime.with_scope(app_scope.id(), || build(&app_ctx));
                let root_widget = reactive_runtime.with_scope(app_scope.id(), || app.body());

                let mut ctx = WidgetContext {
                    layout: &mut layout_engine,
                    scene: &mut scene,
                    runtime: &reactive_runtime,
                    scope: app_scope.clone(),
                    theme: theme.clone(),
                    animations: animations.clone(),
                    focus_commands: focus_commands.clone(),
                    tree: &mut widget_tree,
                    parent: None,
                    window: window.clone(),
                    text_system: &mut text_system,
                    ui_updates: ui_update_host.clone(),
                };

                let root_id = reactive_runtime
                    .with_scope(app_scope.id(), || Widget::mount(&root_widget, &mut ctx));

                if let Some(node) = widget_tree.node(root_id).layout_node {
                    layout_engine.set_root(node);
                }

                // Pre-render Frame 1 while hidden so the window appears already painted (zero white flash!).
                if reveal_after_first_frame {
                    let _ = apply_ui_updates(
                        &ui_update_queue,
                        &mut layout_engine,
                        &mut widget_tree,
                        &mut text_system,
                        &mut scene,
                    );
                    let cur_size = window.inner_size();
                    if cur_size.width > 0 && cur_size.height > 0 {
                        if cur_size != gpu.size() {
                            gpu.resize(cur_size);
                        }
                        let (lw, lh) = window.logical_size();
                        let scale = window.scale_factor();
                        layout_engine.compute_layout_with_text(lw, lh, &mut text_system);
                        layout_initialized = true;
                        scene.clear();
                        scene.clear_color = if self.config.transparent_background {
                            Color::TRANSPARENT
                        } else {
                            theme.get().bg_canvas
                        };
                        render_widget_tree(
                            &widget_tree,
                            &layout_engine,
                            &mut text_system,
                            &mut scene,
                            (lw, lh),
                            scale,
                        );
                        let _ = gpu.render(&scene, text_system.atlas_mut());
                    }
                    window.set_visible(true);
                    window.request_redraw();
                }
            }

            self.state = Some(RunningApp {
                window,
                gpu,
                layout_engine,
                scene,
                widget_tree,
                reactive_runtime,
                theme,
                animations,
                focus_commands,
                input_state: InputState::default(),
                text_system,
                ui_update_queue,
                ui_update_host,
                layout_initialized,
                last_frame_time: Instant::now(),
                surface_lifecycle: SurfaceLifecycle::new(Instant::now()),
                metrics: FrameMetrics::default(),
                debug_overlay: DebugOverlay::new(self.config.debug_overlay),
            });
        }

        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            let Some(app) = self.state.as_mut() else {
                return;
            };
            let now = Instant::now();
            if app.surface_lifecycle.poll_retry_deadline(now) {
                app.window.request_redraw();
            }
            if let Some(deadline) = app.surface_lifecycle.retry_deadline {
                event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
            } else {
                event_loop.set_control_flow(ControlFlow::Wait);
            }
        }

        fn window_event(
            &mut self,
            event_loop: &ActiveEventLoop,
            _window_id: WindowId,
            event: WindowEvent,
        ) {
            let Some(app) = self.state.as_mut() else {
                return;
            };

            if app.window.is_close_requested() {
                event_loop.exit();
                return;
            }

            match event {
                WindowEvent::CloseRequested => event_loop.exit(),
                WindowEvent::Occluded(occluded) => {
                    if app.surface_lifecycle.on_occluded(occluded) {
                        app.window.request_redraw();
                    }
                }
                WindowEvent::Moved(_) => {
                    app.window.request_redraw();
                }
                WindowEvent::Resized(new_size) => {
                    if app.surface_lifecycle.on_resized(new_size.width, new_size.height) {
                        app.gpu.resize(new_size);
                        app.ui_update_host.request_relayout();
                        app.window.request_redraw();
                    }
                }
                WindowEvent::ScaleFactorChanged { .. } => {
                    let cur_size = app.window.inner_size();
                    if app.surface_lifecycle.on_resized(cur_size.width, cur_size.height) {
                        app.gpu.resize(cur_size);
                        app.ui_update_host.request_relayout();
                        app.window.request_redraw();
                    }
                }
                WindowEvent::RedrawRequested => {
                    let cur_size = app.window.inner_size();
                    if cur_size.width == 0 || cur_size.height == 0 {
                        app.surface_lifecycle.on_resized(0, 0);
                        return;
                    }
                    if app.window.take_surface_invalidated() {
                        app.surface_lifecycle.needs_reconfigure = true;
                    }
                    if cur_size != app.gpu.size() {
                        app.gpu.resize(cur_size);
                        app.surface_lifecycle.needs_reconfigure = false;
                    } else if app.surface_lifecycle.needs_reconfigure {
                        app.gpu.reconfigure();
                        app.surface_lifecycle.needs_reconfigure = false;
                    }
                    let frame_start = Instant::now();
                    let dt = frame_start
                        .duration_since(app.last_frame_time)
                        .as_secs_f32()
                        .clamp(0.0, 0.05);
                    app.last_frame_time = frame_start;

                    let still_animating = app.animations.tick(dt);

                    let t_upd = Instant::now();
                    let dirty = apply_ui_updates(
                        &app.ui_update_queue,
                        &mut app.layout_engine,
                        &mut app.widget_tree,
                        &mut app.text_system,
                        &mut app.scene,
                    );
                    reconcile_focus(&mut app.input_state, &app.focus_commands, &app.widget_tree);
                    let update_ms = t_upd.elapsed().as_secs_f32() * 1000.0;

                    let (lw, lh) = app.window.logical_size();
                    let scale = app.window.scale_factor();

                    let t_lay = Instant::now();
                    let need_layout = !app.layout_initialized
                        || dirty.intersects(DirtyFlags::LAYOUT | DirtyFlags::TREE);
                    if need_layout {
                        app.layout_engine
                            .compute_layout_with_text(lw, lh, &mut app.text_system);
                        app.layout_initialized = true;
                        app.metrics.layout_passes += 1;
                    }
                    let layout_ms = t_lay.elapsed().as_secs_f32() * 1000.0;

                    let t_scn = Instant::now();
                    app.scene.clear();
                    app.scene.clear_color = if self.config.transparent_background {
                        Color::TRANSPARENT
                    } else {
                        app.theme.get().bg_canvas
                    };
                    app.scene.pointer_phys = app
                        .input_state
                        .pointer_position
                        .map(|p| [p.x * scale, p.y * scale]);
                    render_widget_tree(
                        &app.widget_tree,
                        &app.layout_engine,
                        &mut app.text_system,
                        &mut app.scene,
                        (lw, lh),
                        scale,
                    );
                    if app.input_state.focus_visible {
                        if let Some(focused_id) = app.input_state.focused_widget {
                            if let Some(rect) =
                                app.widget_tree.global_rect(focused_id, &app.layout_engine)
                            {
                                let t = app.theme.get();
                                emit_focus_ring(rect, &t, scale, &mut app.scene);
                            }
                        }
                    }
                    let scene_ms = t_scn.elapsed().as_secs_f32() * 1000.0;

                    // Populate telemetry before emitting optional F12 Debug HUD.
                    app.metrics.frame_count += 1;
                    app.metrics.skipped_layout = !need_layout;
                    app.metrics.update_ms = update_ms;
                    app.metrics.layout_ms = layout_ms;
                    app.metrics.scene_ms = scene_ms;
                    app.metrics.quad_count = app.scene.quads.len();
                    app.metrics.widget_count = app.widget_tree.live_node_count();
                    app.metrics.text_layout_count = app.text_system.live_layout_count();
                    app.metrics.signal_count = app.reactive_runtime.live_signal_count();
                    app.metrics.effect_count = app.reactive_runtime.live_effect_count();
                    app.metrics.scope_count = app.reactive_runtime.live_scope_count();
                    app.metrics.active_animations = app.animations.active_count();
                    app.metrics.atlas_size = (
                        app.text_system.atlas().width(),
                        app.text_system.atlas().height(),
                    );

                    if app.debug_overlay.enabled {
                        let hovered = app
                            .input_state
                            .hovered_path
                            .last()
                            .copied()
                            .and_then(|id| {
                                app.widget_tree
                                    .global_rect(id, &app.layout_engine)
                                    .map(|r| (id, r))
                            });
                        app.debug_overlay.emit(
                            &app.metrics,
                            hovered,
                            (lw, lh),
                            scale,
                            &mut app.text_system,
                            &mut app.scene,
                        );
                    }

                    let t_gpu = Instant::now();
                    match app.gpu.render(&app.scene, app.text_system.atlas_mut()) {
                        Ok(()) => {
                            app.surface_lifecycle.on_present_ok(Instant::now());
                        }
                        Err(
                            wgpu::SurfaceError::Lost
                            | wgpu::SurfaceError::Outdated
                            | wgpu::SurfaceError::Timeout,
                        ) => {
                            app.gpu.resize(app.window.inner_size());
                            // Schedule bounded backoff via `about_to_wait` (`ControlFlow::WaitUntil`)
                            // instead of hammering immediate redraws while the display adapter wakes.
                            let _ = app.surface_lifecycle.on_surface_error(Instant::now());
                        }
                        Err(wgpu::SurfaceError::OutOfMemory) => event_loop.exit(),
                    }
                    app.metrics.gpu_ms = t_gpu.elapsed().as_secs_f32() * 1000.0;
                    app.metrics.total_ms = frame_start.elapsed().as_secs_f32() * 1000.0;

                    if still_animating {
                        app.window.request_redraw();
                    }
                }
                other => {
                    let now = Instant::now();
                    match &other {
                        WindowEvent::Focused(focused) => {
                            if app.surface_lifecycle.on_focused(*focused, now) {
                                app.window.request_redraw();
                            }
                        }
                        WindowEvent::CursorEntered { .. } => {
                            if app.surface_lifecycle.on_cursor_entered(now) {
                                app.window.request_redraw();
                            }
                        }
                        _ => {}
                    }
                    let scale = app.window.scale_factor();
                    let events = map_window_event(&other, &mut app.input_state, scale);
                    for ui_event in events {
                        // Global F12 shortcut toggles the live Debug Profiler HUD.
                        if let UiEvent::Key(ref ke) = ui_event {
                            if ke.kind == KeyEventKind::Down
                                && ke.key_code.0 == WinitKeyCode::F12
                            {
                                app.debug_overlay.toggle();
                                app.ui_update_host.request_redraw();
                                continue;
                            }
                        }

                        dispatch_ui_event(
                            &ui_event,
                            &mut app.input_state,
                            &app.layout_engine,
                            &app.widget_tree,
                            &app.window,
                        );
                        reconcile_focus(
                            &mut app.input_state,
                            &app.focus_commands,
                            &app.widget_tree,
                        );

                        if app.debug_overlay.enabled {
                            if let UiEvent::Pointer(ref pe) = ui_event {
                                if pe.kind == PointerEventKind::Move {
                                    app.ui_update_host.request_redraw();
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let event_loop = EventLoop::new().expect("failed to create event loop");
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut runner = AppRunner {
        config,
        build: Some(build),
        _marker: std::marker::PhantomData,
        state: None,
    };
    event_loop.run_app(&mut runner).expect("event loop error");
}

/// Run a [`HostedApp`] on the current thread with cross-thread [`AppProxy`] messaging,
/// 0%-CPU wall-clock wakeup timers (`ControlFlow::WaitUntil`), and transparent/floating
/// window support.
///
/// On macOS, when `config.skip_taskbar` is `true`, the process uses
/// `ActivationPolicy::Accessory` so auxiliary popups do not create a Dock icon.
pub fn run_hosted_app<M, A>(
    config: AppConfig,
    app: A,
    on_proxy_ready: impl FnOnce(AppProxy<M>) + 'static,
) -> Result<(), String>
where
    M: Send + 'static,
    A: HostedApp<M>,
{
    let mut builder = EventLoop::<HostEvent<M>>::with_user_event();
    #[cfg(target_os = "macos")]
    if config.skip_taskbar {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        builder.with_activation_policy(ActivationPolicy::Accessory);
    }
    let event_loop = builder
        .build()
        .map_err(|e| format!("failed to build hosted event loop: {e}"))?;
    run_hosted_event_loop(event_loop, config, app, on_proxy_ready)
}

/// Spawn a [`HostedApp`] on a dedicated background OS UI thread (supported natively
/// on Windows and Linux via `winit` `with_any_thread(true)`), returning an [`AppProxy<M>`]
/// for instant cross-thread control from Tauri commands, Tokio tasks, or worker threads.
#[cfg(any(target_os = "windows", target_os = "linux"))]
pub fn spawn_hosted_app<M, A, F>(config: AppConfig, make_app: F) -> Result<AppProxy<M>, String>
where
    M: Send + 'static,
    A: HostedApp<M>,
    F: FnOnce() -> A + Send + 'static,
{
    let (tx, rx) = std::sync::mpsc::sync_channel::<Result<AppProxy<M>, String>>(1);
    let thread_name = format!("wanxiang-host-{}", config.title);
    std::thread::Builder::new()
        .name(thread_name)
        .spawn(move || {
            let mut builder = EventLoop::<HostEvent<M>>::with_user_event();
            #[cfg(target_os = "windows")]
            {
                use winit::platform::windows::EventLoopBuilderExtWindows;
                builder.with_any_thread(true);
            }
            #[cfg(target_os = "linux")]
            {
                use winit::platform::wayland::EventLoopBuilderExtWayland;
                use winit::platform::x11::EventLoopBuilderExtX11;
                EventLoopBuilderExtX11::with_any_thread(&mut builder, true);
                EventLoopBuilderExtWayland::with_any_thread(&mut builder, true);
            }
            let event_loop = match builder.build() {
                Ok(el) => el,
                Err(err) => {
                    let _ = tx.send(Err(format!("failed to build hosted event loop: {err}")));
                    return;
                }
            };
            let app = make_app();
            let send_tx = tx.clone();
            if let Err(err) = run_hosted_event_loop(event_loop, config, app, move |proxy| {
                let _ = send_tx.send(Ok(proxy));
            }) {
                let _ = tx.send(Err(err));
            }
        })
        .map_err(|e| format!("failed to spawn hosted UI thread: {e}"))?;

    rx.recv()
        .map_err(|_| "hosted UI thread exited before initializing".to_string())?
}

fn run_hosted_event_loop<M, A>(
    event_loop: EventLoop<HostEvent<M>>,
    config: AppConfig,
    app: A,
    on_proxy_ready: impl FnOnce(AppProxy<M>) + 'static,
) -> Result<(), String>
where
    M: Send + 'static,
    A: HostedApp<M>,
{
    struct HostedRunning<A> {
        handler: A,
        window: WindowHandle,
        gpu: GpuContext,
        layout_engine: LayoutEngine,
        scene: Scene,
        widget_tree: WidgetTree,
        reactive_runtime: ReactiveRuntime,
        theme: Signal<Theme>,
        animations: AnimationClock,
        focus_commands: FocusCommandQueue,
        input_state: InputState,
        text_system: TextSystem,
        ui_update_queue: Rc<RefCell<UiUpdateQueue>>,
        ui_update_host: UiUpdateHost,
        layout_initialized: bool,
        last_frame_time: Instant,
        last_content_size: Option<(f32, f32)>,
        wakeup_deadline: Option<Instant>,
        surface_lifecycle: SurfaceLifecycle,
        still_animating: bool,
        exit_requested: bool,
        metrics: FrameMetrics,
        debug_overlay: DebugOverlay,
    }

    impl<A> HostedRunning<A> {
        fn with_controller<R>(&mut self, f: impl FnOnce(&mut A, &mut HostController<'_>) -> R) -> R {
            let mut ctrl = HostController {
                runtime: &self.reactive_runtime,
                theme: &self.theme,
                window: &self.window,
                ui_updates: &self.ui_update_host,
                layout_engine: &mut self.layout_engine,
                widget_tree: &mut self.widget_tree,
                text_system: &mut self.text_system,
                scene: &mut self.scene,
                ui_update_queue: &self.ui_update_queue,
                input_state: &mut self.input_state,
                focus_commands: &self.focus_commands,
                wakeup_deadline: &mut self.wakeup_deadline,
                exit_requested: &mut self.exit_requested,
            };
            f(&mut self.handler, &mut ctrl)
        }
    }

    struct HostedRunner<M: 'static, A> {
        config: AppConfig,
        proxy: AppProxy<M>,
        pending_app: Option<A>,
        on_proxy_ready: Option<Box<dyn FnOnce(AppProxy<M>)>>,
        state: Option<HostedRunning<A>>,
    }

    impl<M: Send + 'static, A: HostedApp<M>> ApplicationHandler<HostEvent<M>>
        for HostedRunner<M, A>
    {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            if let Some(app) = self.state.as_mut() {
                if app.surface_lifecycle.on_resumed() {
                    app.window.request_redraw();
                }
                return;
            }
            let Some(mut handler) = self.pending_app.take() else {
                return;
            };

            // Create window initially hidden when visible=true so Frame 1 presents before reveal (zero white flash!).
            let mut win_opts = self.config.window_options();
            let reveal_after_first_frame = win_opts.visible;
            win_opts.visible = false;

            let window = create_window_with_options(event_loop, &win_opts);
            window.set_dark_titlebar(self.config.theme.is_dark);
            let mut text_system = TextSystem::new();
            let mut gpu = block_on(GpuContext::new_with_options(
                window.winit_window().expect("real window"),
                text_system.atlas(),
                self.config.transparent,
            ));
            let mut layout_engine = LayoutEngine::new();
            let mut scene = Scene::default();
            let mut widget_tree = WidgetTree::new();
            let reactive_runtime = ReactiveRuntime::new();
            let theme = reactive_runtime.create_signal(self.config.theme);
            let ui_update_queue = Rc::new(RefCell::new(UiUpdateQueue::new()));
            let ui_update_host = UiUpdateHost::new(ui_update_queue.clone(), window.clone());
            let animations = AnimationClock::new(reactive_runtime.clone(), ui_update_host.clone());
            let focus_commands = FocusCommandQueue::new();

            let mut layout_initialized = false;
            {
                let root_scope = reactive_runtime.root_scope();
                let app_scope = reactive_runtime.create_child_scope(root_scope.id());
                {
                    let theme_watch = theme.clone();
                    let win_watch = window.clone();
                    app_scope.create_effect(move || {
                        win_watch.set_dark_titlebar(theme_watch.get().is_dark);
                    });
                }
                let app_ctx = AppContext {
                    runtime: reactive_runtime.clone(),
                    theme: theme.clone(),
                    animations: animations.clone(),
                };
                let root_view =
                    reactive_runtime.with_scope(app_scope.id(), || handler.build(&app_ctx, self.proxy.clone()));
                let root_widget = reactive_runtime.with_scope(app_scope.id(), || root_view.body());

                let mut ctx = WidgetContext {
                    layout: &mut layout_engine,
                    scene: &mut scene,
                    runtime: &reactive_runtime,
                    scope: app_scope.clone(),
                    theme: theme.clone(),
                    animations: animations.clone(),
                    focus_commands: focus_commands.clone(),
                    tree: &mut widget_tree,
                    parent: None,
                    window: window.clone(),
                    text_system: &mut text_system,
                    ui_updates: ui_update_host.clone(),
                };
                let root_id = reactive_runtime
                    .with_scope(app_scope.id(), || Widget::mount(&root_widget, &mut ctx));
                if let Some(node) = widget_tree.node(root_id).layout_node {
                    layout_engine.set_root(node);
                }
            }

            if reveal_after_first_frame {
                let _ = apply_ui_updates(
                    &ui_update_queue,
                    &mut layout_engine,
                    &mut widget_tree,
                    &mut text_system,
                    &mut scene,
                );
                let cur_size = window.inner_size();
                if cur_size.width > 0 && cur_size.height > 0 {
                    if cur_size != gpu.size() {
                        gpu.resize(cur_size);
                    }
                    let (lw, lh) = window.logical_size();
                    let scale = window.scale_factor();
                    layout_engine.compute_layout_with_text(lw, lh, &mut text_system);
                    layout_initialized = true;
                    scene.clear();
                    scene.clear_color = if self.config.transparent_background {
                        Color::TRANSPARENT
                    } else {
                        theme.get().bg_canvas
                    };
                    render_widget_tree(
                        &widget_tree,
                        &layout_engine,
                        &mut text_system,
                        &mut scene,
                        (lw, lh),
                        scale,
                    );
                    let _ = gpu.render(&scene, text_system.atlas_mut());
                }
                window.set_visible(true);
                window.request_redraw();
            }

            self.state = Some(HostedRunning {
                handler,
                window,
                gpu,
                layout_engine,
                scene,
                widget_tree,
                reactive_runtime,
                theme,
                animations,
                focus_commands,
                input_state: InputState::default(),
                text_system,
                ui_update_queue,
                ui_update_host,
                layout_initialized,
                last_frame_time: Instant::now(),
                last_content_size: None,
                wakeup_deadline: None,
                surface_lifecycle: SurfaceLifecycle::new(Instant::now()),
                still_animating: false,
                exit_requested: false,
                metrics: FrameMetrics::default(),
                debug_overlay: DebugOverlay::new(self.config.debug_overlay),
            });

            if let Some(cb) = self.on_proxy_ready.take() {
                cb(self.proxy.clone());
            }
        }

        fn user_event(&mut self, event_loop: &ActiveEventLoop, event: HostEvent<M>) {
            let Some(app) = self.state.as_mut() else {
                return;
            };
            match event {
                HostEvent::User(msg) => {
                    app.with_controller(|handler, ctrl| handler.on_message(msg, ctrl));
                }
                HostEvent::Wakeup => {
                    let now = Instant::now();
                    app.with_controller(|handler, ctrl| handler.on_timer(now, ctrl));
                }
                HostEvent::Exit => {
                    event_loop.exit();
                    return;
                }
            }

            if app.exit_requested || app.window.is_close_requested() {
                event_loop.exit();
                return;
            }

            app.window.request_redraw();
        }

        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            let Some(app) = self.state.as_mut() else {
                return;
            };

            let now = Instant::now();
            if app.surface_lifecycle.poll_retry_deadline(now) {
                app.window.request_redraw();
            }
            if let Some(deadline) = app.wakeup_deadline {
                if now >= deadline {
                    app.wakeup_deadline = None;
                    app.with_controller(|handler, ctrl| handler.on_timer(now, ctrl));
                    if app.exit_requested || app.window.is_close_requested() {
                        event_loop.exit();
                        return;
                    }
                    app.window.request_redraw();
                }
            }

            let next_deadline = match (app.wakeup_deadline, app.surface_lifecycle.retry_deadline) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            if app.still_animating {
                app.window.request_redraw();
                event_loop.set_control_flow(ControlFlow::Wait);
            } else if let Some(deadline) = next_deadline {
                event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
            } else {
                event_loop.set_control_flow(ControlFlow::Wait);
            }
        }

        fn window_event(
            &mut self,
            event_loop: &ActiveEventLoop,
            _window_id: WindowId,
            event: WindowEvent,
        ) {
            let Some(app) = self.state.as_mut() else {
                return;
            };

            if app.exit_requested || app.window.is_close_requested() {
                event_loop.exit();
                return;
            }

            match event {
                WindowEvent::CloseRequested => event_loop.exit(),
                WindowEvent::Occluded(occluded) => {
                    if app.surface_lifecycle.on_occluded(occluded) {
                        app.window.request_redraw();
                    }
                }
                WindowEvent::Moved(_) => {
                    app.window.request_redraw();
                }
                WindowEvent::Resized(new_size) => {
                    if app.surface_lifecycle.on_resized(new_size.width, new_size.height) {
                        app.gpu.resize(new_size);
                        app.ui_update_host.request_relayout();
                        app.window.request_redraw();
                    }
                }
                WindowEvent::ScaleFactorChanged { .. } => {
                    let cur_size = app.window.inner_size();
                    if app.surface_lifecycle.on_resized(cur_size.width, cur_size.height) {
                        app.gpu.resize(cur_size);
                        app.ui_update_host.request_relayout();
                        app.window.request_redraw();
                    }
                }
                WindowEvent::RedrawRequested => {
                    let cur_size = app.window.inner_size();
                    if cur_size.width == 0 || cur_size.height == 0 {
                        app.surface_lifecycle.on_resized(0, 0);
                        return;
                    }
                    if app.window.take_surface_invalidated() {
                        app.surface_lifecycle.needs_reconfigure = true;
                    }
                    if cur_size != app.gpu.size() {
                        app.gpu.resize(cur_size);
                        app.surface_lifecycle.needs_reconfigure = false;
                    } else if app.surface_lifecycle.needs_reconfigure {
                        app.gpu.reconfigure();
                        app.surface_lifecycle.needs_reconfigure = false;
                    }
                    let frame_start = Instant::now();
                    let dt = frame_start
                        .duration_since(app.last_frame_time)
                        .as_secs_f32()
                        .clamp(0.0, 0.05);
                    app.last_frame_time = frame_start;

                    app.still_animating = app.animations.tick(dt);

                    let dirty = apply_ui_updates(
                        &app.ui_update_queue,
                        &mut app.layout_engine,
                        &mut app.widget_tree,
                        &mut app.text_system,
                        &mut app.scene,
                    );
                    reconcile_focus(&mut app.input_state, &app.focus_commands, &app.widget_tree);

                    let (lw, lh) = app.window.logical_size();
                    let scale = app.window.scale_factor();

                    let need_layout = !app.layout_initialized
                        || dirty.intersects(DirtyFlags::LAYOUT | DirtyFlags::TREE);
                    if need_layout {
                        app.layout_engine
                            .compute_layout_with_text(lw, lh, &mut app.text_system);
                        app.layout_initialized = true;
                        app.metrics.layout_passes += 1;

                        let measured = app
                            .widget_tree
                            .root()
                            .and_then(|rid| app.widget_tree.get(rid))
                            .and_then(|n| n.layout_node)
                            .and_then(|lid| app.layout_engine.layout(lid))
                            .map(|r| (r.width, r.height));
                        if let Some(sz) = measured {
                            if app
                                .last_content_size
                                .map(|prev| (prev.0 - sz.0).abs() > 0.5 || (prev.1 - sz.1).abs() > 0.5)
                                .unwrap_or(true)
                            {
                                app.last_content_size = Some(sz);
                                app.with_controller(|handler, ctrl| handler.on_layout(sz, ctrl));
                            }
                        }
                    }

                    app.scene.clear();
                    app.scene.clear_color = if self.config.transparent_background {
                        Color::TRANSPARENT
                    } else {
                        app.theme.get().bg_canvas
                    };
                    app.scene.pointer_phys = app
                        .input_state
                        .pointer_position
                        .map(|p| [p.x * scale, p.y * scale]);
                    render_widget_tree(
                        &app.widget_tree,
                        &app.layout_engine,
                        &mut app.text_system,
                        &mut app.scene,
                        (lw, lh),
                        scale,
                    );
                    if app.input_state.focus_visible {
                        if let Some(focused_id) = app.input_state.focused_widget {
                            if let Some(rect) =
                                app.widget_tree.global_rect(focused_id, &app.layout_engine)
                            {
                                let t = app.theme.get();
                                emit_focus_ring(rect, &t, scale, &mut app.scene);
                            }
                        }
                    }

                    app.metrics.frame_count += 1;
                    app.metrics.skipped_layout = !need_layout;
                    app.metrics.quad_count = app.scene.quads.len();
                    app.metrics.widget_count = app.widget_tree.live_node_count();
                    app.metrics.active_animations = app.animations.active_count();

                    if app.debug_overlay.enabled {
                        let hovered = app
                            .input_state
                            .hovered_path
                            .last()
                            .copied()
                            .and_then(|id| {
                                app.widget_tree
                                    .global_rect(id, &app.layout_engine)
                                    .map(|r| (id, r))
                            });
                        app.debug_overlay.emit(
                            &app.metrics,
                            hovered,
                            (lw, lh),
                            scale,
                            &mut app.text_system,
                            &mut app.scene,
                        );
                    }

                    match app.gpu.render(&app.scene, app.text_system.atlas_mut()) {
                        Ok(()) => {
                            app.surface_lifecycle.on_present_ok(Instant::now());
                        }
                        Err(
                            wgpu::SurfaceError::Lost
                            | wgpu::SurfaceError::Outdated
                            | wgpu::SurfaceError::Timeout,
                        ) => {
                            app.gpu.resize(app.window.inner_size());
                            // Schedule bounded backoff via `about_to_wait` (`ControlFlow::WaitUntil`)
                            // instead of hammering immediate redraws while the display adapter wakes.
                            let _ = app.surface_lifecycle.on_surface_error(Instant::now());
                        }
                        Err(wgpu::SurfaceError::OutOfMemory) => event_loop.exit(),
                    }

                    if app.still_animating {
                        app.window.request_redraw();
                    }
                }
                other => {
                    let now = Instant::now();
                    match &other {
                        WindowEvent::Focused(focused) => {
                            if app.surface_lifecycle.on_focused(*focused, now) {
                                app.window.request_redraw();
                            }
                        }
                        WindowEvent::CursorEntered { .. } => {
                            if app.surface_lifecycle.on_cursor_entered(now) {
                                app.window.request_redraw();
                            }
                        }
                        _ => {}
                    }
                    let scale = app.window.scale_factor();
                    let events = map_window_event(&other, &mut app.input_state, scale);
                    for ui_event in events {
                        if let UiEvent::Key(ref ke) = ui_event {
                            if ke.kind == KeyEventKind::Down
                                && ke.key_code.0 == WinitKeyCode::F12
                            {
                                app.debug_overlay.toggle();
                                app.ui_update_host.request_redraw();
                                continue;
                            }
                        }

                        dispatch_ui_event(
                            &ui_event,
                            &mut app.input_state,
                            &app.layout_engine,
                            &app.widget_tree,
                            &app.window,
                        );
                        reconcile_focus(
                            &mut app.input_state,
                            &app.focus_commands,
                            &app.widget_tree,
                        );
                    }
                    if app.exit_requested || app.window.is_close_requested() {
                        event_loop.exit();
                    }
                }
            }
        }
    }

    event_loop.set_control_flow(ControlFlow::Wait);
    let proxy = AppProxy {
        proxy: event_loop.create_proxy(),
    };
    let mut runner = HostedRunner {
        config,
        proxy,
        pending_app: Some(app),
        on_proxy_ready: Some(Box::new(on_proxy_ready)),
        state: None,
    };
    event_loop
        .run_app(&mut runner)
        .map_err(|e| format!("hosted event loop error: {e}"))
}

/// Headless application test harness for mounting views, advancing animations,
/// computing layout, rendering into a [`Scene`], and simulating user input
/// without an OS window.
pub struct TestHarness {
    window: WindowHandle,
    layout_engine: LayoutEngine,
    scene: Scene,
    widget_tree: WidgetTree,
    runtime: ReactiveRuntime,
    theme: Signal<Theme>,
    animations: AnimationClock,
    focus_commands: FocusCommandQueue,
    input_state: InputState,
    text_system: TextSystem,
    ui_update_queue: Rc<RefCell<UiUpdateQueue>>,
    layout_initialized: bool,
    layout_passes: usize,
    paint_passes: usize,
    metrics: FrameMetrics,
    debug_overlay: DebugOverlay,
}

impl TestHarness {
    pub fn new<V, F>(width: u32, height: u32, scale: f32, build: F) -> Self
    where
        V: View + 'static,
        F: FnOnce(&AppContext) -> V,
    {
        crate::clipboard::set_in_memory_override(true);
        let window = WindowHandle::headless(
            (width as f32 * scale) as u32,
            (height as f32 * scale) as u32,
            scale,
        );
        let mut layout_engine = LayoutEngine::new();
        let mut scene = Scene::default();
        let mut widget_tree = WidgetTree::new();
        let runtime = ReactiveRuntime::new();
        let theme = runtime.create_signal(Theme::dark());
        let mut text_system = TextSystem::new();
        let ui_update_queue = Rc::new(RefCell::new(UiUpdateQueue::new()));
        let ui_update_host = UiUpdateHost::new(ui_update_queue.clone(), window.clone());
        let animations = AnimationClock::new(runtime.clone(), ui_update_host.clone());
        let focus_commands = FocusCommandQueue::new();

        {
            let root_scope = runtime.root_scope();
            let app_scope = runtime.create_child_scope(root_scope.id());
            let app_ctx = AppContext {
                runtime: runtime.clone(),
                theme: theme.clone(),
                animations: animations.clone(),
            };
            let app = runtime.with_scope(app_scope.id(), || build(&app_ctx));
            let root_widget = runtime.with_scope(app_scope.id(), || app.body());

            let mut ctx = WidgetContext {
                layout: &mut layout_engine,
                scene: &mut scene,
                runtime: &runtime,
                scope: app_scope.clone(),
                theme: theme.clone(),
                animations: animations.clone(),
                focus_commands: focus_commands.clone(),
                tree: &mut widget_tree,
                parent: None,
                window: window.clone(),
                text_system: &mut text_system,
                ui_updates: ui_update_host,
            };

            let root_id = runtime.with_scope(app_scope.id(), || Widget::mount(&root_widget, &mut ctx));
            if let Some(node) = widget_tree.node(root_id).layout_node {
                layout_engine.set_root(node);
            }
        }

        let mut harness = Self {
            window,
            layout_engine,
            scene,
            widget_tree,
            runtime,
            theme,
            animations,
            focus_commands,
            input_state: InputState::default(),
            text_system,
            ui_update_queue,
            layout_initialized: false,
            layout_passes: 0,
            paint_passes: 0,
            metrics: FrameMetrics::default(),
            debug_overlay: DebugOverlay::new(false),
        };
        harness.tick();
        harness
    }

    /// Advance active animations by `dt_secs` and run a frame tick.
    pub fn advance_time(&mut self, dt_secs: f32) -> bool {
        let active = self.animations.tick(dt_secs);
        self.tick();
        active
    }

    /// Toggle the built-in F12 Debug HUD overlay.
    pub fn toggle_debug_overlay(&mut self) {
        self.debug_overlay.toggle();
        self.tick();
    }

    /// Flush queued UI updates, recompute layout only when `LAYOUT|TREE` is dirty,
    /// and rebuild [`Scene`].
    pub fn tick(&mut self) {
        let dirty = apply_ui_updates(
            &self.ui_update_queue,
            &mut self.layout_engine,
            &mut self.widget_tree,
            &mut self.text_system,
            &mut self.scene,
        );
        reconcile_focus(
            &mut self.input_state,
            &self.focus_commands,
            &self.widget_tree,
        );

        let (lw, lh) = self.window.logical_size();
        let scale = self.window.scale_factor();

        let need_layout =
            !self.layout_initialized || dirty.intersects(DirtyFlags::LAYOUT | DirtyFlags::TREE);
        if need_layout {
            self.layout_engine
                .compute_layout_with_text(lw, lh, &mut self.text_system);
            self.layout_initialized = true;
            self.layout_passes += 1;
            self.metrics.layout_passes += 1;
        }

        self.scene.clear();
        self.scene.clear_color = self.theme.get().bg_canvas;
        self.scene.pointer_phys = self
            .input_state
            .pointer_position
            .map(|p| [p.x * scale, p.y * scale]);
        render_widget_tree(
            &self.widget_tree,
            &self.layout_engine,
            &mut self.text_system,
            &mut self.scene,
            (lw, lh),
            scale,
        );
        if self.input_state.focus_visible {
            if let Some(focused_id) = self.input_state.focused_widget {
                if let Some(rect) = self
                    .widget_tree
                    .global_rect(focused_id, &self.layout_engine)
                {
                    let t = self.theme.get();
                    emit_focus_ring(rect, &t, scale, &mut self.scene);
                }
            }
        }

        self.paint_passes += 1;
        self.metrics.frame_count += 1;
        self.metrics.skipped_layout = !need_layout;
        self.metrics.quad_count = self.scene.quads.len();
        self.metrics.widget_count = self.widget_tree.live_node_count();
        self.metrics.text_layout_count = self.text_system.live_layout_count();
        self.metrics.signal_count = self.runtime.live_signal_count();
        self.metrics.effect_count = self.runtime.live_effect_count();
        self.metrics.scope_count = self.runtime.live_scope_count();
        self.metrics.active_animations = self.animations.active_count();
        self.metrics.atlas_size = (
            self.text_system.atlas().width(),
            self.text_system.atlas().height(),
        );

        if self.debug_overlay.enabled {
            let hovered = self
                .input_state
                .hovered_path
                .last()
                .copied()
                .and_then(|id| {
                    self.widget_tree
                        .global_rect(id, &self.layout_engine)
                        .map(|r| (id, r))
                });
            self.debug_overlay.emit(
                &self.metrics,
                hovered,
                (lw, lh),
                scale,
                &mut self.text_system,
                &mut self.scene,
            );
        }
    }

    pub fn layout_passes(&self) -> usize {
        self.layout_passes
    }

    pub fn paint_passes(&self) -> usize {
        self.paint_passes
    }

    pub fn metrics(&self) -> FrameMetrics {
        self.metrics
    }

    pub fn animations(&self) -> &AnimationClock {
        &self.animations
    }

    pub fn pointer_move(&mut self, x: f32, y: f32) {
        let ev = UiEvent::Pointer(PointerEvent {
            kind: PointerEventKind::Move,
            position: Point { x, y },
            button: None,
            modifiers: self.input_state.modifiers,
        });
        dispatch_ui_event(
            &ev,
            &mut self.input_state,
            &self.layout_engine,
            &self.widget_tree,
            &self.window,
        );
        self.tick();
    }

    pub fn pointer_down(&mut self, x: f32, y: f32) {
        let ev = UiEvent::Pointer(PointerEvent {
            kind: PointerEventKind::Down,
            position: Point { x, y },
            button: Some(MouseButton::Left),
            modifiers: self.input_state.modifiers,
        });
        dispatch_ui_event(
            &ev,
            &mut self.input_state,
            &self.layout_engine,
            &self.widget_tree,
            &self.window,
        );
        self.tick();
    }

    pub fn pointer_up(&mut self, x: f32, y: f32) {
        let ev = UiEvent::Pointer(PointerEvent {
            kind: PointerEventKind::Up,
            position: Point { x, y },
            button: Some(MouseButton::Left),
            modifiers: self.input_state.modifiers,
        });
        dispatch_ui_event(
            &ev,
            &mut self.input_state,
            &self.layout_engine,
            &self.widget_tree,
            &self.window,
        );
        self.tick();
    }

    pub fn click(&mut self, x: f32, y: f32) {
        self.pointer_move(x, y);
        self.pointer_down(x, y);
        self.pointer_up(x, y);
    }

    pub fn right_click(&mut self, x: f32, y: f32) {
        self.pointer_move(x, y);
        let down = UiEvent::Pointer(PointerEvent {
            kind: PointerEventKind::Down,
            position: Point { x, y },
            button: Some(MouseButton::Right),
            modifiers: self.input_state.modifiers,
        });
        dispatch_ui_event(
            &down,
            &mut self.input_state,
            &self.layout_engine,
            &self.widget_tree,
            &self.window,
        );
        let up = UiEvent::Pointer(PointerEvent {
            kind: PointerEventKind::Up,
            position: Point { x, y },
            button: Some(MouseButton::Right),
            modifiers: self.input_state.modifiers,
        });
        dispatch_ui_event(
            &up,
            &mut self.input_state,
            &self.layout_engine,
            &self.widget_tree,
            &self.window,
        );
        self.tick();
    }

    pub fn wheel(&mut self, x: f32, y: f32, delta_y: f32) {
        let ev = UiEvent::Wheel(WheelEvent {
            delta_x: 0.0,
            delta_y,
            position: Point { x, y },
            modifiers: self.input_state.modifiers,
        });
        dispatch_ui_event(
            &ev,
            &mut self.input_state,
            &self.layout_engine,
            &self.widget_tree,
            &self.window,
        );
        self.tick();
    }

    pub fn type_text(&mut self, text: &str) {
        let ev = UiEvent::TextInput(text.to_string());
        dispatch_ui_event(
            &ev,
            &mut self.input_state,
            &self.layout_engine,
            &self.widget_tree,
            &self.window,
        );
        self.tick();
    }

    pub fn press_key(&mut self, code: WinitKeyCode, modifiers: Modifiers) {
        let down = UiEvent::Key(KeyEvent {
            kind: KeyEventKind::Down,
            key_code: KeyCode(code),
            modifiers,
        });
        dispatch_ui_event(
            &down,
            &mut self.input_state,
            &self.layout_engine,
            &self.widget_tree,
            &self.window,
        );
        let up = UiEvent::Key(KeyEvent {
            kind: KeyEventKind::Up,
            key_code: KeyCode(code),
            modifiers,
        });
        dispatch_ui_event(
            &up,
            &mut self.input_state,
            &self.layout_engine,
            &self.widget_tree,
            &self.window,
        );
        self.tick();
    }

    pub fn runtime(&self) -> &ReactiveRuntime {
        &self.runtime
    }

    pub fn theme(&self) -> &Signal<Theme> {
        &self.theme
    }

    pub fn widget_tree(&self) -> &WidgetTree {
        &self.widget_tree
    }

    pub fn layout_engine(&self) -> &LayoutEngine {
        &self.layout_engine
    }

    pub fn text_system(&self) -> &TextSystem {
        &self.text_system
    }

    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    pub fn input_state(&self) -> &InputState {
        &self.input_state
    }

    pub fn window(&self) -> &WindowHandle {
        &self.window
    }

    /// Measure the exact intrinsic logical `(width, height)` of the mounted root widget
    /// constrained to `width_logical` (matching [`HostController::measure_content_size`]).
    pub fn measure_content_size(&mut self, width_logical: f32) -> Option<(f32, f32)> {
        let _ = apply_ui_updates(
            &self.ui_update_queue,
            &mut self.layout_engine,
            &mut self.widget_tree,
            &mut self.text_system,
            &mut self.scene,
        );
        self.layout_engine
            .compute_layout_with_text(width_logical.max(1.0), 10_000.0, &mut self.text_system);
        let root_id = self.widget_tree.root()?;
        let layout_id = self.widget_tree.get(root_id)?.layout_node?;
        let rect = self.layout_engine.layout(layout_id)?;
        Some((rect.width, rect.height))
    }

    /// Render the current headless scene on the local GPU (supporting single-pass
    /// SDF UI and multi-pass Dual Kawase + Liquid Glass) and save a crisp PNG to `path`.
    pub fn render_to_png(&self, path: impl AsRef<std::path::Path>) -> Result<(), String> {
        let phys = self.window.inner_size();
        let rgba = crate::graphics::render_scene_to_rgba(
            &self.scene,
            self.text_system.atlas(),
            phys.width,
            phys.height,
        )?;
        let png = crate::graphics::encode_rgba_png(phys.width, phys.height, &rgba);
        std::fs::write(path, png).map_err(|e| format!("failed to write png: {e}"))
    }
}

#[cfg(test)]
mod surface_lifecycle_tests {
    use super::*;

    #[test]
    fn occluded_and_idle_focus_trigger_surface_reconfigure_and_redraw() {
        let t0 = Instant::now();
        let mut lc = SurfaceLifecycle::new(t0);

        // Minimize (0x0) must skip relayout and mark occluded
        assert!(!lc.on_resized(0, 0));
        assert!(lc.was_occluded_or_minimized);

        // Restore via Occluded(false) requests reconfigure + redraw
        assert!(lc.on_occluded(false));
        assert!(lc.needs_reconfigure);
        assert!(!lc.was_occluded_or_minimized);

        // Healthy present clears flags
        lc.needs_reconfigure = false;
        lc.on_present_ok(t0);

        // Sitting idle beyond threshold and regaining focus or pointer entry forces reconfigure + redraw
        let t_idle = t0 + Duration::from_secs(30);
        assert!(lc.on_focused(true, t_idle));
        assert!(lc.needs_reconfigure);

        lc.needs_reconfigure = false;
        lc.on_present_ok(t_idle);
        assert!(!lc.on_cursor_entered(t_idle + Duration::from_secs(1)));
        assert!(lc.on_cursor_entered(t_idle + Duration::from_secs(20)));
        assert!(lc.needs_reconfigure);
    }

    #[test]
    fn surface_error_backoff_is_bounded_and_resets_on_present_ok() {
        let t0 = Instant::now();
        let mut lc = SurfaceLifecycle::new(t0);
        for i in 1..=SurfaceLifecycle::MAX_SURFACE_RETRIES {
            assert!(lc.on_surface_error(t0));
            assert_eq!(lc.retry_count, i);
            assert!(lc.retry_deadline.is_some());
        }
        // Must stop scheduling unbounded retries after max attempts
        assert!(!lc.on_surface_error(t0));
        assert!(lc.retry_deadline.is_none());

        // Successful present resets retry budget completely
        lc.on_present_ok(t0 + Duration::from_secs(1));
        assert_eq!(lc.retry_count, 0);
        assert!(lc.on_surface_error(t0 + Duration::from_secs(2)));
        assert!(lc.poll_retry_deadline(t0 + Duration::from_secs(3)));
    }
}
