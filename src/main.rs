#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod battery;
mod graph;
mod icons;
mod measure;
mod model;
mod sampler;
mod store;
mod tray;

use std::{
    error::Error,
    fs::{self, File, OpenOptions, TryLockError},
    io,
    path::PathBuf,
    sync::{mpsc, Arc},
};

use auto_launch::{AutoLaunch, AutoLaunchBuilder};
use eframe::egui::{self, Color32, Context, Frame, RichText, ViewportBuilder, ViewportCommand};

use graph::{Graph, AC_POWER, BATTERY, TEMPERATURE};
use model::BatterySample;
use sampler::Sampler;
use store::SampleStore;
use tray::{Action, Events, Tray};

const NAME: &str = "BatteryTrack";

fn main() -> Result<(), Box<dyn Error>> {
    let background = std::env::args_os().skip(1).any(|arg| arg == "--background");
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
            if !background {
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
            .with_inner_size([904.0, 580.0])
            .with_min_inner_size([624.0, 380.0])
            .with_icon(Arc::new(icons::window_icon())),
        ..Default::default()
    };
    eframe::run_native(
        NAME,
        options,
        Box::new(move |creation| Ok(Box::new(App::new(creation, store, activation, background)?))),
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
    startup: Option<AutoLaunch>,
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
        let startup = startup().ok();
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
        Frame::new()
            .fill(Color32::from_rgb(28, 31, 37))
            .inner_margin(16)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let power = self.latest.as_ref().map(|sample| {
                        (
                            format!("{}%", sample.percent),
                            if sample.ac_online { AC_POWER } else { BATTERY },
                        )
                    });
                    if let Some((percent, color)) = power {
                        ui.label(RichText::new(percent).size(27.0).strong().color(color));
                    } else {
                        ui.label(RichText::new("—").size(27.0).strong());
                    }
                    if let Some(sample) = &self.latest {
                        ui.label(tray::power_label(sample));
                        if let Some(temperature) = sample.temperature_c {
                            ui.label(
                                RichText::new(format!("{temperature:.1}°C")).color(TEMPERATURE),
                            );
                        }
                    } else {
                        ui.label("Battery data unavailable");
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.menu_button("Settings", |ui| {
                            if let Some(mut startup) = self.autostart_enabled {
                                if ui.checkbox(&mut startup, "Start at login").changed() {
                                    self.events.send(Action::ToggleStartup);
                                }
                            }
                            if ui.button("Exit").clicked() {
                                self.events.send(Action::Exit);
                            }
                        });
                    });
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| self.graph.controls(ui));
                if let Some(error) = &self.storage_error {
                    ui.colored_label(
                        Color32::LIGHT_RED,
                        format!("Could not save battery history: {error}"),
                    );
                } else if let Some(notice) = &self.desktop_notice {
                    ui.label(RichText::new(notice).weak());
                }
                ui.add_space(8.0);
                self.graph.show(ui);
            });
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

fn startup() -> Result<AutoLaunch, Box<dyn Error>> {
    let executable = std::env::current_exe()?;
    let path = executable
        .to_str()
        .ok_or_else(|| io::Error::other("Application path is not UTF-8"))?;
    let mut builder = AutoLaunchBuilder::new();
    builder
        .set_app_name(NAME)
        .set_app_path(path)
        .set_args(&["--background"]);
    #[cfg(target_os = "macos")]
    builder.set_macos_launch_mode(auto_launch::MacOSLaunchMode::LaunchAgent);
    Ok(builder.build()?)
}
