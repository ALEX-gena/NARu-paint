use std::error::Error;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Wake, Waker};
use std::thread::Thread;
use std::time::Instant;

use egui::{FontDefinitions, ViewportId};
use egui_wgpu::winit::Painter;
use egui_wgpu::{RendererOptions, WgpuConfiguration, WgpuSetupCreateNew};
use naru_platform::InputWatch;
use naru_update::{State, Updater};
use wgpu::Backends;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::window::{Window, WindowId};

use crate::diagnostics::{Diagnostics, PenTest};
use crate::gpu_bench::Bench;
use crate::pen_trace::PenTrace;

const BACKGROUND: [f32; 4] = [0.02, 0.02, 0.02, 1.0];

/// Asks the event loop to redraw from another thread.
#[derive(Debug)]
pub struct Redraw;

type UpdaterResult = Option<Result<Updater, naru_update::Error>>;

pub struct App {
    fonts: FontDefinitions,
    updater: UpdaterResult,
    input_watch: Option<InputWatch>,
    state: Option<Running>,
    error: Option<Box<dyn Error>>,
}

impl App {
    pub fn new(
        fonts: FontDefinitions,
        updater: UpdaterResult,
        input_watch: Option<InputWatch>,
    ) -> Self {
        Self {
            fonts,
            updater,
            input_watch,
            state: None,
            error: None,
        }
    }

    pub fn into_result(self) -> Result<(), Box<dyn Error>> {
        self.error.map_or(Ok(()), Err)
    }
}

impl ApplicationHandler<Redraw> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        match Running::new(event_loop, self.fonts.clone(), self.input_watch.clone()) {
            Ok(state) => self.state = Some(state),
            Err(error) => {
                self.error = Some(error);
                event_loop.exit();
            }
        }
    }

    fn new_events(&mut self, _: &ActiveEventLoop, cause: StartCause) {
        if let (StartCause::ResumeTimeReached { .. }, Some(state)) = (cause, &self.state) {
            state.window.request_redraw();
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, _: Redraw) {
        if let Some(state) = &self.state {
            state.window.request_redraw();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if let Some(state) = &mut self.state {
            state.handle(event_loop, &event, &self.updater);
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        if let Some(mut state) = self.state.take() {
            state.painter.destroy();
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Info,
    Pen,
    Gpu,
}

struct Running {
    window: Arc<Window>,
    context: egui::Context,
    input: egui_winit::State,
    painter: Painter,
    diagnostics: Diagnostics,
    pen_trace: Option<PenTrace>,
    bench: Bench,
    tab: Tab,
    confirmed: bool,
}

impl Running {
    fn new(
        event_loop: &ActiveEventLoop,
        fonts: FontDefinitions,
        input_watch: Option<InputWatch>,
    ) -> Result<Self, Box<dyn Error>> {
        let attributes = Window::default_attributes()
            .with_title("NARu-paint")
            .with_inner_size(LogicalSize::new(720.0, 480.0));
        let window = Arc::new(event_loop.create_window(attributes)?);
        let context = egui::Context::default();
        context.set_fonts(fonts);

        let mut painter = block_on(Painter::new(
            context.clone(),
            WgpuConfiguration {
                wgpu_setup: gpu_setup(event_loop).into(),
                ..WgpuConfiguration::default()
            },
            false,
            RendererOptions::default(),
        ));
        block_on(painter.set_window(ViewportId::ROOT, Some(window.clone())))?;
        let render_state = painter
            .render_state()
            .ok_or("the GPU was not initialized")?;
        let diagnostics = Diagnostics::new(
            render_state.adapter.get_info(),
            painter.surface_config().present_mode,
            input_watch
                .as_ref()
                .map(|watch| PenTest::new(watch.log.clone())),
        );
        let input = egui_winit::State::new(
            context.clone(),
            ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            window.theme(),
            painter.max_texture_side(),
        );
        window.request_redraw();
        Ok(Self {
            window,
            context,
            input,
            painter,
            diagnostics,
            pen_trace: input_watch.map(|watch| PenTrace::new(watch.points)),
            bench: Bench::Idle,
            tab: Tab::Info,
            confirmed: false,
        })
    }

    fn handle(
        &mut self,
        event_loop: &ActiveEventLoop,
        event: &WindowEvent,
        updater: &UpdaterResult,
    ) {
        match event {
            WindowEvent::RedrawRequested => return self.draw(event_loop, updater),
            WindowEvent::CloseRequested => return event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let (Ok(width), Ok(height)) = (size.width.try_into(), size.height.try_into()) {
                    self.painter
                        .on_window_resized(ViewportId::ROOT, width, height);
                }
            }
            WindowEvent::Touch(touch) => self.diagnostics.last_touch = Some(*touch),
            _ => {}
        }
        if self.input.on_window_event(&self.window, event).repaint {
            self.window.request_redraw();
        }
    }

    fn draw(&mut self, event_loop: &ActiveEventLoop, updater: &UpdaterResult) {
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            // An expired WaitUntil would keep waking a minimized window.
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }
        let input = self.input.take_egui_input(&self.window);
        let status = match updater {
            None => None,
            Some(Ok(updater)) => Some(updater.state()),
            Some(Err(error)) => Some(State::Failed(error.to_string())),
        };
        let mut install = false;
        let mut output = self.context.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                self.diagnostics.update(ui);
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.tab, Tab::Info, "情報と更新");
                    if self.pen_trace.is_some() {
                        ui.selectable_value(&mut self.tab, Tab::Pen, "ペンの線");
                    }
                    ui.selectable_value(&mut self.tab, Tab::Gpu, "GPU の計測");
                });
                if let Some(trace) = &mut self.pen_trace {
                    trace.update(self.tab == Tab::Pen);
                    if self.tab == Tab::Pen {
                        return trace.show(ui);
                    }
                }
                if self.tab == Tab::Gpu {
                    return self.bench.show(ui, self.diagnostics.adapter.backend.into());
                }
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        install = self.diagnostics.show_update(ui, status.as_ref());
                        ui.separator();
                        self.diagnostics
                            .show(ui, self.window.scale_factor(), size.into());
                    });
            });
        });
        self.input
            .handle_platform_output(&self.window, output.platform_output);

        let mut surface = self.painter.surface_config();
        if surface.present_mode != self.diagnostics.present_mode {
            surface.present_mode = self.diagnostics.present_mode;
            self.painter.set_surface_config(surface);
        }
        let primitives = self
            .context
            .tessellate(output.shapes, output.pixels_per_point);
        self.painter.paint_and_update_textures(
            ViewportId::ROOT,
            output.pixels_per_point,
            BACKGROUND,
            &primitives,
            &mut output.textures_delta,
            Vec::new(),
            &self.window,
        );

        if !self.confirmed
            && let Some(Ok(updater)) = updater
        {
            self.confirmed = true;
            if let Err(error) = updater.confirm_started() {
                self.diagnostics.update_error = Some(error.to_string());
            }
        }
        if install && let Some(Ok(updater)) = updater {
            return self.install(event_loop, updater);
        }
        let delay = output
            .viewport_output
            .get(&ViewportId::ROOT)
            .map(|viewport| viewport.repaint_delay);
        match delay {
            Some(delay) if delay.is_zero() => self.window.request_redraw(),
            Some(delay) => event_loop.set_control_flow(
                Instant::now()
                    .checked_add(delay)
                    .map_or(ControlFlow::Wait, ControlFlow::WaitUntil),
            ),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }
}

impl Running {
    fn install(&mut self, event_loop: &ActiveEventLoop, updater: &Updater) {
        self.window.set_visible(false);
        match updater.install().and_then(naru_update::Installed::launch) {
            Ok(()) => event_loop.exit(),
            Err(error) => {
                self.diagnostics.update_error = Some(error.to_string());
                self.window.set_visible(true);
                self.window.request_redraw();
            }
        }
    }
}

fn gpu_setup(event_loop: &ActiveEventLoop) -> WgpuSetupCreateNew {
    let mut setup = WgpuSetupCreateNew::from_display_handle(event_loop.owned_display_handle());
    setup.instance_descriptor.backends = backends();
    setup
}

pub fn backends() -> Backends {
    let usable = if cfg!(windows) {
        // Old Intel Vulkan drivers crash the process (igvk64.dll 27.20.100.8478),
        // so Vulkan is only touched when WGPU_BACKEND asks for it.
        Backends::DX12 | Backends::GL
    } else {
        Backends::PRIMARY | Backends::GL
    };
    usable.with_env()
}

struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

pub fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut context = TaskContext::from_waker(&waker);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => return output,
            Poll::Pending => std::thread::park(),
        }
    }
}
