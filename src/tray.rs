//! Tray icon, context menu and "Start with Windows" registration.

use std::sync::{Arc, Mutex};

use windows::{
    core::w,
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        System::Registry::{
            RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
            HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
        },
        UI::{
            Shell::{Shell_NotifyIconW, NOTIFYICONDATAW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY},
            WindowsAndMessaging::{
                AppendMenuW, CheckMenuItem, CreatePopupMenu, DestroyMenu, GetCursorPos,
                SetForegroundWindow, TrackPopupMenu, HICON, HMENU, MF_CHECKED, MF_SEPARATOR,
                MF_STRING, MF_UNCHECKED, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_COMMAND, WM_RBUTTONUP,
            },
        },
    },
};

use crate::{
    icons,
    model::BatterySample,
    store::SampleStore,
};

pub const WM_TRAY_ICON: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;
pub const WM_TRAY_UPDATE: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 2;
pub const WM_SHOW_GRAPH: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 3;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APP_NAME: &str = "BatteryTrack";
const MENU_OPEN: usize = 1;
const MENU_STARTUP: usize = 2;
const MENU_EXIT: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    None,
    OpenGraph,
}

pub struct TrayState {
    pub hwnd: HWND,
    pub icons: [HICON; 11],
    pub menu: HMENU,
    pub store: Arc<SampleStore>,
    pub latest: Arc<Mutex<Option<BatterySample>>>,
    pub graph_hwnd: Option<HWND>,
    pub exiting: bool,
}

impl TrayState {
    pub fn new(hwnd: HWND, store: Arc<SampleStore>, latest: Arc<Mutex<Option<BatterySample>>>) -> Self {
        let icons = std::array::from_fn(|index| {
            icons::create_battery_icon(index as i32 * 10).unwrap_or(HICON::default())
        });

        unsafe {
            let menu = CreatePopupMenu().expect("create tray menu");
            AppendMenuW(menu, MF_STRING, MENU_OPEN, w!("Open graph")).expect("menu item");
            AppendMenuW(menu, MF_SEPARATOR, 0, w!("")).expect("menu separator");
            AppendMenuW(menu, MF_STRING, MENU_STARTUP, w!("Start with Windows")).expect("menu item");
            AppendMenuW(menu, MF_SEPARATOR, 0, w!("")).expect("menu separator");
            AppendMenuW(menu, MF_STRING, MENU_EXIT, w!("Exit")).expect("menu item");
            update_startup_check(menu);

            let mut data = notify_data(hwnd);
            data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            data.uCallbackMessage = WM_TRAY_ICON;
            data.hIcon = icons[10];
            set_tip(&mut data, "BatteryTrack — collecting…");
            Shell_NotifyIconW(NIM_ADD, &data);

            Self {
                hwnd,
                icons,
                menu,
                store,
                latest,
                graph_hwnd: None,
                exiting: false,
            }
        }
    }

    pub fn update_text(&self, sample: Option<&BatterySample>) {
        let (text, index) = tray_text(sample);
        unsafe {
            let mut data = notify_data(self.hwnd);
            data.uFlags = NIF_ICON | NIF_TIP;
            data.hIcon = self.icons[index];
            set_tip(&mut data, &text);
            Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }

    /// Returns the action the window procedure should carry out. Graph
    /// creation lives on the UI thread, so it is handled by the caller.
    pub fn on_command(&mut self, command: usize) -> MenuAction {
        match command {
            MENU_OPEN => MenuAction::OpenGraph,
            MENU_STARTUP => {
                unsafe {
                    let enabled = is_startup_enabled();
                    set_startup_enabled(!enabled);
                    update_startup_check(self.menu);
                }
                MenuAction::None
            }
            MENU_EXIT => {
                self.exit();
                MenuAction::None
            }
            _ => MenuAction::None,
        }
    }

    pub fn on_tray_icon(&self, message: u32) {
        match message {
            WM_RBUTTONUP => unsafe {
                let mut point = windows::Win32::Foundation::POINT::default();
                if GetCursorPos(&mut point).is_ok() {
                    let _ = SetForegroundWindow(self.hwnd);
                    let command = TrackPopupMenu(
                        self.menu,
                        TPM_RIGHTBUTTON | TPM_RETURNCMD,
                        point.x,
                        point.y,
                        None,
                        self.hwnd,
                        None,
                    );
                    if command > 0 {
                        PostMenuCommand(self.hwnd, command as u32);
                    }
                }
            },
            windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONDBLCLK => {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    Some(self.hwnd),
                    WM_SHOW_GRAPH,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
            _ => {}
        }
    }

    pub fn exit(&mut self) {
        self.exiting = true;
        unsafe {
            if let Some(graph) = self.graph_hwnd.take() {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    Some(graph),
                    windows::Win32::UI::WindowsAndMessaging::WM_CLOSE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
            let mut data = notify_data(self.hwnd);
            Shell_NotifyIconW(NIM_DELETE, &data);
            for icon in self.icons {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyIcon(icon);
            }
            let _ = DestroyMenu(self.menu);
        }
        windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0);
    }
}

impl Drop for TrayState {
    fn drop(&mut self) {
        if self.exiting {
            return;
        }
        unsafe {
            let mut data = notify_data(self.hwnd);
            Shell_NotifyIconW(NIM_DELETE, &data);
            for icon in self.icons {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyIcon(icon);
            }
            if !self.menu.is_invalid() {
                let _ = DestroyMenu(self.menu);
            }
        }
    }
}

fn PostMenuCommand(hwnd: HWND, command: u32) {
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
            Some(hwnd),
            WM_COMMAND,
            WPARAM(command as usize),
            LPARAM(0),
        );
    }
}

fn notify_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW::default();
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = 1;
    data
}

fn set_tip(data: &mut NOTIFYICONDATAW, text: &str) {
    let chars: Vec<u16> = text.encode_utf16().collect();
    let count = chars.len().min(data.szTip.len() - 1);
    data.szTip[..count].copy_from_slice(&chars[..count]);
    data.szTip[count] = 0;
}

pub fn tray_text(sample: Option<&BatterySample>) -> (String, usize) {
    let Some(sample) = sample else {
        return ("BatteryTrack — collecting…".to_string(), 10);
    };
    let temperature = sample
        .temperature_c
        .map(|temp| format!(" · {:.1}°C", crate::model::round1(temp)))
        .unwrap_or_default();
    let state = if sample.charging {
        "charging"
    } else if sample.ac_online {
        "plugged"
    } else {
        "discharging"
    };
    let text = format!("BatteryTrack: {}%{} ({})", sample.percent, temperature, state);
    let index = (sample.percent / 10).clamp(0, 10) as usize;
    (text, index)
}

fn update_startup_check(menu: HMENU) {
    unsafe {
        let flag = if is_startup_enabled() { MF_CHECKED } else { MF_UNCHECKED };
        CheckMenuItem(menu, MENU_STARTUP as u32, flag);
    }
}

fn is_startup_enabled() -> bool {
    unsafe {
        let mut key = HKEY(std::ptr::null_mut());
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!(RUN_KEY), None, KEY_READ, &mut key) != 0 {
            return false;
        }
        let mut kind = Default::default();
        let mut bytes: u32 = 0;
        let result = RegQueryValueExW(
            key,
            w!(APP_NAME),
            None,
            Some(&mut kind),
            None,
            Some(&mut bytes),
        );
        let _ = windows::Win32::System::Registry::RegCloseKey(key);
        result.0 == 0
    }
}

fn set_startup_enabled(enabled: bool) {
    unsafe {
        let mut key = HKEY(std::ptr::null_mut());
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!(RUN_KEY), None, KEY_WRITE, &mut key) != 0 {
            return;
        }
        if enabled {
            let command = std::env::current_exe()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let command = format!("\"{command}\"");
            let bytes: Vec<u8> = command.encode_utf16().flat_map(|unit| unit.to_le_bytes()).collect();
            let _ = RegSetValueExW(key, w!(APP_NAME), None, REG_SZ, Some(&bytes));
        } else {
            let _ = RegDeleteValueW(key, w!(APP_NAME));
        }
        let _ = windows::Win32::System::Registry::RegCloseKey(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Local;

    fn sample(percent: i32, temperature: Option<f64>, charging: bool, ac: bool) -> BatterySample {
        BatterySample {
            timestamp: Local::now(),
            percent,
            temperature_c: temperature,
            ac_online: ac,
            charging,
        }
    }

    #[test]
    fn tray_text_matches_states() {
        assert_eq!(tray_text(None).0, "BatteryTrack — collecting…");
        assert_eq!(tray_text(None).1, 10);
        assert_eq!(
            tray_text(Some(&sample(78, Some(42.1), false, false))),
            ("BatteryTrack: 78% · 42.1°C (discharging)".to_string(), 7)
        );
        assert_eq!(
            tray_text(Some(&sample(100, None, true, true))).0,
            "BatteryTrack: 100% (charging)"
        );
        assert_eq!(tray_text(Some(&sample(5, None, false, true))).1, 0);
    }
}
