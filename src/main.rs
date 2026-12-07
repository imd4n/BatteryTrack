//! BatteryTrack — a Windows tray app that records and charts battery state.
//!
//! Rust port of the original C#/WinForms app. All windows are raw Win32, the
//! chart is custom-painted with GDI, and the CSV/temperature logic is shared
//! with the C# version's data format.

mod battery;
mod drawing;
mod graph;
mod icons;
mod measure;
mod model;
mod store;
mod tray;

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use windows::{
    core::w,
    Win32::{
        Foundation::{
            CloseHandle, GetLastError, HANDLE, HWND, LPARAM, POINT, RECT, WPARAM,
            ERROR_ALREADY_EXISTS, HBRUSH,
        },
        System::{
            LibraryLoader::GetModuleHandleW,
            Threading::{
                CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject,
                EVENT_MODIFY_STATE, INFINITE, WAIT_OBJECT_0,
            },
        },
        UI::{
            Controls::IDC_ARROW,
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, GetCursorPos, GetMessageW, GetWindowLongPtrW,
                HWND_MESSAGE, LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassExW,
                SetWindowLongPtrW, TranslateMessage, DispatchMessageW, CS_HREDRAW, CS_VREDRAW,
                GWLP_USERDATA, MSG, WNDCLASSEXW, WM_COMMAND, WM_DESTROY,
            },
        },
    },
};

use crate::{
    battery::BatteryReader,
    graph::{create_graph_window, graph_wndproc, canvas_wndproc, open_graph, EXITING, WM_SHOW_GRAPH},
    model::{BatterySample, Theme},
    store::SampleStore,
    tray::{tray_text, MenuAction, TrayState, WM_TRAY_ICON, WM_TRAY_UPDATE},
};

const MUTEX_NAME: &str = r"Local\BatteryTrack.SingleInstance";
const SHOW_EVENT_NAME: &str = r"Local\BatteryTrack.ShowGraph";
const TRAY_CLASS: &str = "BatteryTrackTray";
const SAMPLE_INTERVAL: Duration = Duration::from_secs(30);
const FIRST_SAMPLE_DELAY: Duration = Duration::from_secs(2);

thread_local! {
    static TRAY: RefCell<Option<Rc<RefCell<TrayState>>>> = const { RefCell::new(None) };
}

fn main() {
    let running = Arc::new(AtomicBool::new(true));

    // A second launch only signals the first instance to show its graph.
    let mutex = unsafe { CreateMutexW(None, true, w!(MUTEX_NAME)) }.expect("single-instance mutex");
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        if let Ok(event) = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, w!(SHOW_EVENT_NAME)) } {
            unsafe { SetEvent(event).ok() };
            unsafe { CloseHandle(event).ok() };
        }
        unsafe { CloseHandle(mutex).ok() };
        return;
    }

    let show_event = unsafe { CreateEventW(None, false, false, w!(SHOW_EVENT_NAME)) }
        .expect("show-graph event");
    let instance = App::new(mutex, show_event, running);
    instance.run();
}

struct App {
    mutex: HANDLE,
    show_event: HANDLE,
    running: Arc<AtomicBool>,
    store: Arc<SampleStore>,
    latest: Arc<Mutex<Option<BatterySample>>>,
    tray_hwnd: HWND,
    hinstance: windows::Win32::Foundation::HINSTANCE,
}

impl App {
    fn new(mutex: HANDLE, show_event: HANDLE, running: Arc<AtomicBool>) -> Self {
        let hinstance = unsafe { GetModuleHandleW(None) }.expect("module handle");
        register_classes(hinstance);

        let store = Arc::new(SampleStore::new().expect("sample store"));
        let latest = Arc::new(Mutex::new(store.latest()));
        let tray_hwnd = unsafe {
            CreateWindowExW(
                windows::Win32::UI::WindowsAndMessaging::WS_EX_NOREDIRECTIONBITMAP,
                w!(TRAY_CLASS),
                w!(""),
                windows::Win32::UI::WindowsAndMessaging::WS_OVERLAPPEDWINDOW,
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(hinstance),
                None,
            )
            .expect("tray message window")
        };

        let tray = Rc::new(RefCell::new(TrayState::new(tray_hwnd, Arc::clone(&store), Arc::clone(&latest))));
        TRAY.with(|slot| *slot.borrow_mut() = Some(tray));
        unsafe {
            let (text, _) = tray_text(latest.lock().unwrap().as_ref());
            let state = TRAY.with(|slot| slot.borrow().as_ref().unwrap().clone());
            state.borrow().update_text(latest.lock().unwrap().as_ref());
            let _ = text;
            let (_, index) = tray_text(latest.lock().unwrap().as_ref());
            let _ = index;
        }

        Self {
            mutex,
            show_event,
            running,
            store,
            latest,
            tray_hwnd,
            hinstance,
        }
    }

    fn run(&self) {
        // Second-instance notification thread.
        let show_thread = {
            let event = self.show_event;
            let hwnd = self.tray_hwnd;
            let running = Arc::clone(&self.running);
            std::thread::spawn(move || loop {
                let result = unsafe { WaitForSingleObject(event, INFINITE) };
                if result != WAIT_OBJECT_0 || !running.load(Ordering::Relaxed) {
                    break;
                }
                if unsafe { PostMessageW(Some(hwnd), WM_SHOW_GRAPH, WPARAM(0), LPARAM(0)) }.is_err() {
                    break;
                }
            })
        };

        // Sampler thread: change-only persistence, tray text on every read.
        let sampler = {
            let store = Arc::clone(&self.store);
            let latest = Arc::clone(&self.latest);
            let hwnd = self.tray_hwnd;
            let running = Arc::clone(&self.running);
            std::thread::spawn(move || {
                let reader = BatteryReader::new();
                std::thread::sleep(FIRST_SAMPLE_DELAY);
                while running.load(Ordering::Relaxed) {
                    let sample = reader.read();
                    let changed = {
                        let mut latest = latest.lock().unwrap();
                        let changed = latest.as_ref().map_or(true, |previous| {
                            previous.percent != sample.percent
                                || previous.ac_online != sample.ac_online
                                || previous.charging != sample.charging
                        });
                        *latest = Some(sample.clone());
                        changed
                    };
                    if changed {
                        let _ = store.append(&sample);
                    }
                    if PostMessageW(
                        Some(hwnd),
                        WM_TRAY_UPDATE,
                        WPARAM(0),
                        LPARAM(0),
                    )
                    .is_err()
                    {
                        break;
                    }
                    std::thread::sleep(SAMPLE_INTERVAL);
                }
            })
        };

        // Standard Win32 message loop.
        let mut message = MSG::default();
        while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }

        EXITING.store(true, Ordering::Relaxed);
        self.running.store(false, Ordering::Relaxed);
        unsafe { SetEvent(self.show_event).ok() };
        let _ = show_thread.join();
        let _ = sampler.join();

        TRAY.with(|slot| slot.borrow_mut().take());
        unsafe {
            CloseHandle(self.show_event).ok();
            CloseHandle(self.mutex).ok();
        }
    }
}

fn register_classes(hinstance: windows::Win32::Foundation::HINSTANCE) {
    unsafe {
        let hcursor = LoadCursorW(None, IDC_ARROW).ok();
        register_class(
            hinstance,
            w!(TRAY_CLASS),
            Some(tray_wndproc),
            hcursor,
        );
        register_class(
            hinstance,
            w!("BatteryTrackGraph"),
            Some(graph_wndproc),
            hcursor,
        );
        register_class(
            hinstance,
            w!("BatteryTrackCanvas"),
            Some(canvas_wndproc),
            hcursor,
        );
    }
}

unsafe fn register_class(
    hinstance: windows::Win32::Foundation::HINSTANCE,
    name: windows::core::PCWSTR,
    procedure: Option<unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> windows::Win32::Foundation::LRESULT>,
    cursor: windows::Win32::UI::WindowsAndMessaging::HCURSOR,
) {
    unsafe {
        let class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: procedure,
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: Default::default(),
            hCursor: cursor.unwrap_or_default(),
            hbrBackground: HBRUSH::default(),
            lpszMenuName: windows::core::PCWSTR::null(),
            lpszClassName: name,
            hIconSm: Default::default(),
        };
        let atom = RegisterClassExW(&class);
        if atom == 0 && GetLastError() != windows::Win32::Foundation::ERROR_CLASS_ALREADY_EXISTS {
            panic!("failed to register window class");
        }
    }
}

unsafe extern "system" fn tray_wndproc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    unsafe {
        match message {
            WM_TRAY_ICON => {
                TRAY.with(|slot| {
                    if let Some(tray) = slot.borrow().as_ref() {
                        tray.borrow().on_tray_icon((lparam.0 as u32 & 0xffff) + WM_APP_BASE);
                    }
                });
                windows::Win32::Foundation::LRESULT(0)
            }
            WM_TRAY_UPDATE => {
                TRAY.with(|slot| {
                    if let Some(tray) = slot.borrow().as_ref() {
                        let tray = tray.borrow();
                        let latest = tray.latest.lock().unwrap();
                        tray.update_text(latest.as_ref());
                    }
                });
                windows::Win32::Foundation::LRESULT(0)
            }
            WM_SHOW_GRAPH => {
                show_graph();
                windows::Win32::Foundation::LRESULT(0)
            }
            WM_COMMAND => {
                let command = wparam.0 & 0xffff;
                let action = TRAY.with(|slot| {
                    slot.borrow()
                        .as_ref()
                        .map(|tray| tray.borrow_mut().on_command(command))
                        .unwrap_or(MenuAction::None)
                });
                if action == MenuAction::OpenGraph {
                    show_graph();
                }
                windows::Win32::Foundation::LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                windows::Win32::Foundation::LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

const WM_APP_BASE: u32 = 0;

fn show_graph() {
    TRAY.with(|slot| {
        let Some(tray) = slot.borrow().as_ref().cloned() else {
            return;
        };
        let mut state = tray.borrow_mut();
        let hwnd = state.graph_hwnd;
        let valid = hwnd.map(|hwnd| unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(hwnd).as_bool() }).unwrap_or(false);
        if !valid {
            drop(state);
            let graph_hwnd = create_graph_window(Arc::clone(&{
                // Clone through the tray state without holding the borrow.
                TRAY.with(|slot| slot.borrow().as_ref().unwrap().borrow().store.clone())
            }));
            state = tray.borrow_mut();
            state.graph_hwnd = Some(graph_hwnd);
        }
        if let Some(hwnd) = state.graph_hwnd {
            drop(state);
            let graph_rc = graph::GRAPH.with(|slot| slot.borrow().as_ref().cloned());
            if let Some(graph_rc) = graph_rc {
                open_graph(&graph_rc);
            }
            unsafe { PostMessageW(Some(hwnd), WM_SHOW_GRAPH, WPARAM(0), LPARAM(0)).ok() };
        }
    });
}
