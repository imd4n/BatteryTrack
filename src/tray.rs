use std::sync::mpsc::Sender;

use eframe::egui::Context;

use crate::{icons, model::BatterySample};

#[derive(Clone, Copy)]
pub enum Action {
    Open,
    ToggleStartup,
    Exit,
    #[cfg(target_os = "linux")]
    Unavailable,
}

#[derive(Clone)]
pub struct Events {
    pub sender: Sender<Action>,
    pub ctx: Context,
}

impl Events {
    pub fn send(&self, action: Action) {
        if self.sender.send(action).is_ok() {
            self.ctx.request_repaint();
        }
    }
}

pub const STARTUP_LABEL: &str = if cfg!(windows) {
    "Start with Windows"
} else {
    "Start at login"
};

pub fn power_label(sample: &BatterySample) -> &'static str {
    if sample.charging {
        "charging"
    } else if sample.ac_online {
        "plugged in"
    } else {
        "on battery"
    }
}

fn description(sample: Option<&BatterySample>) -> String {
    let Some(sample) = sample else {
        return "Battery data unavailable".into();
    };
    let mut label = format!("{}%", sample.percent);
    if let Some(temperature) = sample.temperature_c {
        label.push_str(&format!(" · {temperature:.1}°C"));
    }
    let state = if sample.charging {
        "charging"
    } else if sample.ac_online {
        "plugged"
    } else {
        "discharging"
    };
    label.push_str(&format!(" ({state})"));
    label
}

#[cfg(target_os = "linux")]
mod platform {
    use ksni::{
        blocking::{Handle, TrayMethods},
        menu::{CheckmarkItem, StandardItem},
        Icon, MenuItem, ToolTip,
    };

    use super::*;

    pub struct Tray(Handle<Indicator>);

    struct Indicator {
        events: Events,
        level: Option<i32>,
        description: String,
        startup: Option<bool>,
    }

    impl Tray {
        pub fn new(events: Events, startup: Option<bool>) -> Result<Self, ksni::Error> {
            Indicator {
                events,
                level: None,
                description: description(None),
                startup,
            }
            .spawn()
            .map(Self)
        }

        pub fn update(&self, sample: Option<&BatterySample>, startup: Option<bool>) {
            self.0.update(|indicator| {
                indicator.level = sample.map(|sample| sample.percent);
                indicator.description = description(sample);
                indicator.startup = startup;
            });
        }
    }

    impl Drop for Tray {
        fn drop(&mut self) {
            self.0.shutdown().wait();
        }
    }

    impl ksni::Tray for Indicator {
        fn id(&self) -> String {
            "BatteryTrack".into()
        }

        fn title(&self) -> String {
            "BatteryTrack".into()
        }

        fn icon_pixmap(&self) -> Vec<Icon> {
            let mut data = icons::battery_rgba(self.level);
            for pixel in data.chunks_exact_mut(4) {
                pixel.rotate_right(1);
            }
            vec![Icon {
                width: icons::SIZE as i32,
                height: icons::SIZE as i32,
                data,
            }]
        }

        fn tool_tip(&self) -> ToolTip {
            ToolTip {
                title: self.title(),
                description: self.description.clone(),
                ..Default::default()
            }
        }

        fn activate(&mut self, _x: i32, _y: i32) {
            self.events.send(Action::Open);
        }

        fn watcher_offline(&self, _reason: ksni::OfflineReason) -> bool {
            self.events.send(Action::Unavailable);
            false
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            vec![
                StandardItem {
                    label: "Open graph".into(),
                    activate: Box::new(|tray: &mut Self| tray.events.send(Action::Open)),
                    ..Default::default()
                }
                .into(),
                MenuItem::Separator,
                CheckmarkItem {
                    label: STARTUP_LABEL.into(),
                    checked: self.startup.unwrap_or(false),
                    enabled: self.startup.is_some(),
                    activate: Box::new(|tray: &mut Self| tray.events.send(Action::ToggleStartup)),
                    ..Default::default()
                }
                .into(),
                MenuItem::Separator,
                StandardItem {
                    label: "Exit".into(),
                    activate: Box::new(|tray: &mut Self| tray.events.send(Action::Exit)),
                    ..Default::default()
                }
                .into(),
            ]
        }
    }
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
mod platform {
    use std::sync::Arc;

    use tray_icon::{
        menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem},
        Icon, MouseButton, TrayIcon, TrayIconBuilder, TrayIconEvent,
    };

    use super::*;

    pub struct Tray {
        icon: TrayIcon,
        startup: CheckMenuItem,
    }

    impl Tray {
        pub fn new(
            events: Events,
            startup: Option<bool>,
        ) -> Result<Self, Box<dyn std::error::Error>> {
            let menu = Menu::new();
            let open = MenuItem::new("Open graph", true, None);
            let startup_item = CheckMenuItem::new(
                STARTUP_LABEL,
                startup.is_some(),
                startup.unwrap_or(false),
                None,
            );
            let exit = MenuItem::new("Exit", true, None);
            menu.append_items(&[
                &open,
                &PredefinedMenuItem::separator(),
                &startup_item,
                &PredefinedMenuItem::separator(),
                &exit,
            ])?;

            let icon = TrayIconBuilder::new()
                .with_tooltip(format!("BatteryTrack: {}", description(None)))
                .with_icon(Icon::from_rgba(
                    icons::battery_rgba(None),
                    icons::SIZE,
                    icons::SIZE,
                )?)
                .with_menu(Box::new(menu))
                .with_menu_on_left_click(cfg!(target_os = "macos"))
                .build()?;
            let open_id = open.id().clone();
            let startup_id = startup_item.id().clone();
            let exit_id = exit.id().clone();
            let menu_events = events.clone();
            MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
                if event.id == open_id {
                    menu_events.send(Action::Open);
                } else if event.id == startup_id {
                    menu_events.send(Action::ToggleStartup);
                } else if event.id == exit_id {
                    menu_events.send(Action::Exit);
                }
            })));
            TrayIconEvent::set_event_handler(Some(move |event| {
                if let TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                } = event
                {
                    events.send(Action::Open);
                }
            }));
            Ok(Self {
                icon,
                startup: startup_item,
            })
        }

        pub fn update(&self, sample: Option<&BatterySample>, startup: Option<bool>) {
            let percent = sample.map(|sample| sample.percent);
            if let Ok(icon) =
                Icon::from_rgba(icons::battery_rgba(percent), icons::SIZE, icons::SIZE)
            {
                let _ = self.icon.set_icon(Some(icon));
            }
            let _ = self
                .icon
                .set_tooltip(Some(format!("BatteryTrack: {}", description(sample))));
            self.startup.set_checked(startup.unwrap_or(false));
            self.startup.set_enabled(startup.is_some());
        }
    }
}

pub use platform::Tray;
