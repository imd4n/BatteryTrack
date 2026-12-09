#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod battery;
mod graph;
mod icons;
mod measure;
mod model;
mod sampler;
mod startup;
mod store;
mod theme;
mod tray;

use std::{
    error::Error,
    fs::{self, File, OpenOptions, TryLockError},
    io,
    path::PathBuf,
    sync::{mpsc, Arc},
};

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, Context, FontId, Rect, Sense, ViewportBuilder,
    ViewportCommand,
};

use graph::Graph;
use model::BatterySample;
use sampler::Sampler;
use startup::Startup;
use store::SampleStore;
use theme::{AC_POWER, BATTERY, PANEL, SUBTLE};
use tray::{Action, Events, Tray};

const NAME: &str = "BatteryTrack";

fn main() -> Result<(), Box<dyn Error>> {
    let mut background = false;
    let mut open = false;
    for arg in std::env::args_os().skip(1) {
        background |= arg == "--background";
        open |= arg == "--open";
    }
    let data_dir = dirs::data_local_dir()
        .ok_or_else(|| io::Error::other("Could not locate the local application data directory"))?
        .join(NAME);
    fs::create_dir_all(&data_dir)?;
    let activation = data_dir.join("open-request");
    let locks = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(data_dir.join("instance.lock"))?;
    match locks.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            if open || !background {
                File::create(activation)?;
            }
            return Ok(());
        }
        Err(error) => return Err(error.into()),
    }

    let store = SampleStore::open(data_dir.join("samples.csv"))?;
    let options = eframe::NativeOptions {
        event_loop_builder: platform_event_loop(),
        centered: true,
        viewport: ViewportBuilder::default()
            .with_app_id("io.github.imd4n.BatteryTrack")
            // Match the WinForms client area inside its 920 × 620 frame.
            .with_inner_size([902.0, 573.0])
            .with_min_inner_size([622.0, 373.0])
            .with_icon(Arc::new(icons::window_icon())),
        ..Default::default()
    };
    eframe::run_native(
        NAME,
        options,
        Box::new(move |creation| Ok(Box::new(App::new(creation, store, activation, !open)?))),
    )?;
    Ok(())
}

struct App {
    graph: Graph,
    latest: Option<BatterySample>,
    sampling: Sampler,
    events: Events,
    actions: mpsc::Receiver<Action>,
    tray: Option<Tray>,
    tray_initialized: bool,
    can_hide_window: bool,
    start_in_tray: bool,
    battery_polled: bool,
    startup: Option<Startup>,
    autostart_enabled: Option<bool>,
    storage_error: Option<String>,
    desktop_notice: Option<String>,
    exiting: bool,
}

impl App {
    fn new(
        creation: &eframe::CreationContext<'_>,
        store: SampleStore,
        activation: PathBuf,
        start_in_tray: bool,
    ) -> io::Result<Self> {
        creation.egui_ctx.set_visuals(egui::Visuals::dark());
        theme::install_fonts(&creation.egui_ctx);
        #[cfg(windows)]
        dark_title_bar(creation);
        let graph = Graph::new(store.samples().to_vec());
        let (sender, actions) = mpsc::channel();
        let events = Events {
            sender,
            ctx: creation.egui_ctx.clone(),
        };
        let latest = store.latest().cloned();
        let sampling = Sampler::start(store, activation, events.clone())?;
        let startup = Startup::new().ok();
        let autostart_enabled = startup
            .as_ref()
            .and_then(|startup| startup.is_enabled().ok());
        Ok(Self {
            graph,
            latest,
            sampling,
            events,
            actions,
            tray: None,
            tray_initialized: false,
            can_hide_window: can_hide_window(creation),
            start_in_tray,
            battery_polled: false,
            startup,
            autostart_enabled,
            storage_error: None,
            desktop_notice: None,
            exiting: false,
        })
    }

    fn show_window(ctx: &Context) {
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }

    fn toggle_startup(&mut self) {
        let (Some(startup), Some(enabled)) = (&self.startup, self.autostart_enabled) else {
            return;
        };
        let result = if enabled {
            startup.disable()
        } else {
            startup.enable()
        };
        match result {
            Ok(()) => {
                self.autostart_enabled = Some(!enabled);
                self.desktop_notice = None;
            }
            Err(error) => {
                self.desktop_notice = Some(format!("Could not change start at login: {error}"))
            }
        }
        self.update_tray();
    }

    fn window_menu(&self, ui: &mut egui::Ui) {
        let mut enabled = self.autostart_enabled.unwrap_or(false);
        if ui
            .add_enabled(
                self.autostart_enabled.is_some(),
                egui::Checkbox::new(&mut enabled, tray::STARTUP_LABEL),
            )
            .changed()
        {
            self.events.send(Action::ToggleStartup);
            ui.close();
        }
        ui.separator();
        if ui.button("Exit").clicked() {
            self.events.send(Action::Exit);
            ui.close();
        }
    }

    fn update_tray(&self) {
        if let Some(tray) = &self.tray {
            tray.update(self.latest.as_ref(), self.autostart_enabled);
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        if !self.tray_initialized {
            self.tray_initialized = true;
            match Tray::new(self.events.clone(), self.autostart_enabled) {
                Ok(tray) => {
                    self.tray = Some(tray);
                    self.update_tray();
                    if self.start_in_tray && self.can_hide_window {
                        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                    }
                }
                Err(error) => {
                    self.desktop_notice = Some(format!("System tray unavailable: {error}"))
                }
            }
        }

        while let Ok(update) = self.sampling.updates.try_recv() {
            if let Some(history) = update.history {
                self.graph.set_samples(history);
            }
            self.battery_polled = true;
            self.latest = update.reading;
            self.storage_error = update.storage_error;
            self.update_tray();
        }

        while let Ok(action) = self.actions.try_recv() {
            match action {
                Action::Open => Self::show_window(ctx),
                Action::ToggleStartup => self.toggle_startup(),
                Action::Exit => {
                    self.exiting = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                #[cfg(target_os = "linux")]
                Action::Unavailable => {
                    self.tray = None;
                    self.desktop_notice = Some("The desktop system tray is unavailable.".into());
                    Self::show_window(ctx);
                }
            }
        }

        if !self.exiting
            && self.tray.is_some()
            && self.can_hide_window
            && ctx.input(|input| input.viewport().close_requested())
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let window = ui.max_rect();
        let header = Rect::from_min_size(window.min, vec2(window.width(), 72.0));
        let toolbar = Rect::from_min_size(header.left_bottom(), vec2(window.width(), 36.0));
        let chart = Rect::from_min_max(toolbar.left_bottom(), window.max);
        ui.painter().rect_filled(header.union(toolbar), 0, PANEL);

        let header_response = ui.interact(header, ui.id().with("header"), Sense::click());
        header_response.context_menu(|ui| self.window_menu(ui));

        self.graph.controls(ui, toolbar);
        let measurement = self.graph.show(ui, chart);
        let (status, color) = match &self.latest {
            Some(sample) => {
                let mut status = format!(
                    "Current: {}%  ({})",
                    sample.percent,
                    tray::power_label(sample)
                );
                if let Some(temperature) = sample.temperature_c {
                    status.push_str(&format!("  ·  {temperature:.1}°C"));
                }
                (status, if sample.ac_online { AC_POWER } else { BATTERY })
            }
            None if self.battery_polled => ("Battery data unavailable".into(), BATTERY),
            None => ("Collecting battery data…".into(), BATTERY),
        };
        let painter = ui.painter().with_clip_rect(header);
        painter.text(
            header.min + vec2(16.0, 9.0),
            Align2::LEFT_TOP,
            status,
            theme::header_font(),
            color,
        );
        painter.text(
            header.min + vec2(15.0, 46.0),
            Align2::LEFT_TOP,
            graph::readout(measurement.as_ref()),
            FontId::proportional(14.5),
            SUBTLE,
        );
        let notice = self
            .storage_error
            .as_ref()
            .map(|error| {
                (
                    format!("Could not save battery history: {error}"),
                    Color32::LIGHT_RED,
                )
            })
            .or_else(|| {
                self.desktop_notice
                    .as_ref()
                    .map(|notice| (notice.clone(), SUBTLE))
            });
        if let Some((notice, color)) = notice {
            let notice_area =
                Rect::from_min_max(header.min, pos2(header.right() - 96.0, header.bottom()));
            painter.with_clip_rect(notice_area).text(
                header.min + vec2(15.0, 32.0),
                Align2::LEFT_TOP,
                notice,
                FontId::proportional(11.0),
                color,
            );
        }
        if self.tray.is_none() {
            let settings = Rect::from_min_size(
                pos2(header.right() - 88.0, header.top() + 10.0),
                vec2(76.0, 24.0),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(settings), |ui| {
                ui.menu_button("Settings", |ui| self.window_menu(ui));
            });
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::BACKGROUND.to_normalized_gamma_f32()
    }
}

#[cfg(windows)]
fn dark_title_bar(creation: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};

    if let Ok(handle) = creation.window_handle() {
        if let RawWindowHandle::Win32(handle) = handle.as_raw() {
            let hwnd = handle.hwnd.get() as _;
            let enabled = 1i32;
            // DWM reads a BOOL from this pointer during each call.
            unsafe {
                let value = (&enabled as *const i32).cast();
                if DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, value, 4) < 0 {
                    DwmSetWindowAttribute(hwnd, 19, value, 4);
                }
            }
        }
    }
}

fn platform_event_loop() -> Option<eframe::EventLoopBuilderHook> {
    #[cfg(target_os = "linux")]
    if std::env::var_os("DISPLAY").is_some_and(|display| !display.is_empty()) {
        use winit::platform::x11::EventLoopBuilderExtX11;

        // Wayland's winit backend cannot hide and restore an existing window.
        return Some(Box::new(|builder| {
            builder.with_x11();
        }));
    }
    None
}

fn can_hide_window(_creation: &eframe::CreationContext<'_>) -> bool {
    #[cfg(target_os = "linux")]
    {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

        _creation.window_handle().is_ok_and(|handle| {
            matches!(
                handle.as_raw(),
                RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_)
            )
        })
    }
    #[cfg(not(target_os = "linux"))]
    true
}
