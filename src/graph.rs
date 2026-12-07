//! The chart window: dark form header, preset toolbar and custom-painted plot.

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{atomic::AtomicBool, Arc},
};

use chrono::{DateTime, Local, TimeDelta};
use windows::{
    core::w,
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::DwmSetWindowAttribute,
            Gdi::{
                BeginPaint, EndPaint, GetDC, InvalidateRect, ReleaseDC, ScreenToClient,
            },
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::{ReleaseCapture, SetCapture},
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindowRect, KillTimer, SetTimer,
                SetWindowPos, ShowWindow, SW_HIDE,
                SW_RESTORE, SET_WINDOW_POS_FLAGS, WM_CLOSE, WM_DESTROY,
                WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT,
                WM_SIZE, WM_TIMER, WS_CHILD, WS_OVERLAPPEDWINDOW,
                WS_VISIBLE,
            },
        },
    },
};

use crate::{
    drawing::{rect, Align, Fonts, Painter},
    measure::{DragTarget, MeasureOverlay, Measurement},
    model::{
        format_duration, format_rate, BatterySample, Theme, MAX_GAP, MIN_VIEW_SPAN, MIN_WINDOW,
    },
    store::SampleStore,
};

const LEFT_MARGIN: i32 = 58;
const RIGHT_MARGIN: i32 = 64;
const TOP_MARGIN: i32 = 30;
const BOTTOM_MARGIN: i32 = 82;
const ZOOM_STEP: f64 = 1.25;
const TOOLBAR_HEIGHT: i32 = 36;
const HEADER_HEIGHT: i32 = 72;
const TIMER_ID: usize = 1;
const REFRESH_MS: u32 = 5000;
const SPANS: [(&str, TimeDelta); 4] = [
    ("4 hours", TimeDelta::hours(4)),
    ("12 hours", TimeDelta::hours(12)),
    ("24 hours", TimeDelta::hours(24)),
    ("7 days", TimeDelta::days(7)),
];

thread_local! {
    pub static GRAPH: RefCell<Option<Rc<RefCell<GraphState>>>> = const { RefCell::new(None) };
}

pub static EXITING: AtomicBool = AtomicBool::new(false);

struct Button {
    rect: RECT,
    hovered: bool,
    pressed: bool,
    active: bool,
}

pub struct GraphState {
    pub hwnd: HWND,
    pub canvas: HWND,
    pub store: Arc<SampleStore>,
    samples: Vec<BatterySample>,
    view_start: DateTime<Local>,
    view_end: DateTime<Local>,
    overlay: MeasureOverlay,
    drag: DragTarget,
    drag_anchor_ns: i64,
    buttons: [Button; 4],
    fonts: Fonts,
}

pub fn with_graph<R>(f: impl FnOnce(&mut GraphState) -> R) -> Option<R> {
    GRAPH.with(|slot| {
        let slot = slot.borrow();
        slot.as_ref().map(|graph| f(&mut graph.borrow_mut()))
    })
}

fn now() -> DateTime<Local> {
    Local::now()
}

impl GraphState {
    pub fn new(hwnd: HWND, canvas: HWND, store: Arc<SampleStore>) -> Self {
        let initial = store.snapshot();
        let end = initial.last().map(|s| s.timestamp).unwrap_or_else(now);
        let mut state = Self {
            hwnd,
            canvas,
            store,
            samples: Vec::new(),
            view_start: end - SPANS[2].1,
            view_end: end,
            overlay: MeasureOverlay::default(),
            drag: DragTarget::None,
            drag_anchor_ns: 0,
            buttons: std::array::from_fn(|_| Button {
                rect: RECT::default(),
                hovered: false,
                pressed: false,
                active: false,
            }),
            fonts: Fonts::new(),
        };
        state.set_data(&initial, SPANS[2].1);
        unsafe {
            SetTimer(Some(hwnd), TIMER_ID, REFRESH_MS, None);
            let dark: i32 = 1;
            DwmSetWindowAttribute(
                hwnd,
                windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(20),
                &dark as *const i32 as *const std::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            )
            .ok();
        }
        state
    }

    pub fn set_data(&mut self, samples: &[BatterySample], span: TimeDelta) {
        self.samples = samples.to_vec();
        if let (Some(first), Some(last)) = (samples.first(), samples.last()) {
            self.view_end = last.timestamp;
            self.view_start = last.timestamp - span;
            if self.view_start < first.timestamp {
                self.view_start = first.timestamp;
            }
            self.overlay.set_samples(samples);
            self.overlay.clamp(self.view_start, self.view_end);
        }
        self.update_buttons();
        self.invalidate();
    }

    pub fn update_data(&mut self, samples: &[BatterySample]) {
        self.samples = samples.to_vec();
        if let (Some(first), Some(last)) = (samples.first(), samples.last()) {
            let delta = last.timestamp - self.view_end;
            if delta > TimeDelta::zero() {
                self.view_end = last.timestamp;
                self.view_start += delta;
            }
            if self.view_start < first.timestamp {
                self.view_start = first.timestamp;
            }
            self.overlay.set_samples(samples);
            self.overlay.clamp(self.view_start, self.view_end);
        }
        self.invalidate();
    }

    pub fn set_view_span(&mut self, span: TimeDelta) {
        if self.samples.is_empty() {
            return;
        }
        self.view_end = self.samples.last().unwrap().timestamp;
        self.view_start = self.view_end - span;
        if self.view_start < self.samples[0].timestamp {
            self.view_start = self.samples[0].timestamp;
        }
        self.overlay.clamp(self.view_start, self.view_end);
        self.update_buttons();
        self.invalidate();
    }

    pub fn refresh(&mut self) {
        let samples = self.store.snapshot();
        self.update_data(&samples);
    }

    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.canvas), None, true);
            let _ = InvalidateRect(Some(self.hwnd), None, true);
        }
    }

    fn client_size(&self, hwnd: HWND) -> (i32, i32) {
        let mut rect = RECT::default();
        unsafe { GetClientRect(hwnd, &mut rect).ok() };
        (rect.right, rect.bottom)
    }

    fn plot_size(&self) -> (i32, i32) {
        let (width, height) = self.client_size(self.canvas);
        (
            (width - LEFT_MARGIN - RIGHT_MARGIN).max(1),
            (height - TOP_MARGIN - BOTTOM_MARGIN).max(1),
        )
    }

    fn time_to_x(&self, time: DateTime<Local>) -> i32 {
        let span = (self.view_end - self.view_start).num_nanoseconds().unwrap_or(0);
        if span <= 0 {
            return LEFT_MARGIN;
        }
        let ratio = (time - self.view_start).num_nanoseconds().unwrap_or(0) as f64 / span as f64;
        LEFT_MARGIN + (ratio * self.plot_size().0 as f64).round() as i32
    }

    fn x_to_time(&self, x: i32) -> DateTime<Local> {
        let span = (self.view_end - self.view_start).num_nanoseconds().unwrap_or(0);
        let ratio = ((x - LEFT_MARGIN) as f64 / self.plot_size().0 as f64).clamp(0.0, 1.0);
        self.view_start + TimeDelta::nanoseconds((span as f64 * ratio) as i64)
    }

    fn percent_y(&self, percent: i32) -> i32 {
        TOP_MARGIN + self.plot_size().1 - (f64::from(percent) / 100.0 * self.plot_size().1 as f64).round() as i32
    }

    fn temp_to_y(&self, temperature: f64, min: f64, max: f64) -> i32 {
        let ratio = ((temperature - min) / (max - min)).clamp(0.0, 1.0);
        TOP_MARGIN + self.plot_size().1 - (ratio * self.plot_size().1 as f64).round() as i32
    }

    fn update_buttons(&mut self) {
        let current = (self.view_end - self.view_start)
            .num_nanoseconds()
            .unwrap_or(i64::MAX);
        for (button, (_, span)) in self.buttons.iter_mut().zip(SPANS.iter()) {
            button.active = (current - span.num_nanoseconds().unwrap_or(i64::MIN)).abs() <= 1_000_000_000;
        }
    }

    // -----------------------------------------------------------------------
    // Form: header, readout and preset buttons.
    // -----------------------------------------------------------------------

    pub unsafe fn paint_form(&self, painter: &Painter<'_>) {
        let (width, height) = self.client_size(self.hwnd);
        painter.fill_rect(rect(0, 0, width, height), Theme::BACKGROUND);
        painter.fill_rect(rect(0, 0, width, HEADER_HEIGHT), Theme::PANEL);
        painter.fill_rect(
            rect(0, HEADER_HEIGHT, width, HEADER_HEIGHT + TOOLBAR_HEIGHT),
            Theme::PANEL,
        );

        let (header, color) = match self.samples.last() {
            None => ("Collecting battery data…".to_string(), Theme::BATTERY_LINE),
            Some(last) => {
                let state = if last.charging {
                    "charging"
                } else if last.ac_online {
                    "plugged in"
                } else {
                    "on battery"
                };
                let temperature = last
                    .temperature_c
                    .map(|temp| format!("  ·  {:.1}°C", crate::model::round1(temp)))
                    .unwrap_or_default();
                let color = if last.ac_online {
                    Theme::CHARGING_LINE
                } else {
                    Theme::BATTERY_LINE
                };
                (
                    format!("Current: {}%  ({state}){temperature}", last.percent),
                    color,
                )
            }
        };
        painter.text(&header, 12, 10, color, self.fonts.bold, Align::Left);

        let readout = match self.overlay.compute() {
            None => "Drag either vertical line (or the shaded area) to measure a period.".to_string(),
            Some(measurement) => measurement_text(&measurement),
        };
        unsafe {
            painter.text(
                &readout,
                12,
                50,
                Theme::SUBTLE_TEXT,
                self.fonts.small,
                Align::Left,
            );
        }

        for (button, (label, _)) in self.buttons.iter().zip(SPANS.iter()) {
            let (face, border, fore) = if button.active {
                let face = if button.pressed {
                    Theme::BUTTON_ACTIVE_PRESSED
                } else if button.hovered {
                    Theme::BUTTON_ACTIVE_HOVER
                } else {
                    Theme::BUTTON_ACTIVE
                };
                (face, Theme::BATTERY_LINE, Theme::BATTERY_LINE)
            } else {
                let face = if button.pressed {
                    Theme::GRID
                } else if button.hovered {
                    Theme::BUTTON_HOVER
                } else {
                    Theme::PANEL
                };
                (face, Theme::GRID, Theme::TEXT)
            };
            unsafe {
                let rect = button.rect;
                painter.rounded_box(rect, 6, face, border);
                let height = painter.font_height(self.fonts.normal);
                painter.text(
                    label,
                    (rect.left + rect.right) / 2,
                    rect.top + (rect.bottom - rect.top - height) / 2,
                    fore,
                    self.fonts.normal,
                    Align::Center,
                );
            }
        }
    }

    pub fn layout_buttons(&mut self) {
        let mut x = 8;
        let painter = Painter {
            hdc: unsafe { GetDC(Some(self.hwnd)) },
            fonts: &self.fonts,
        };
        for (button, (label, _)) in self.buttons.iter_mut().zip(SPANS.iter()) {
            let width = unsafe { painter.measure(label, self.fonts.normal).cx } + 16;
            button.rect = rect(x, HEADER_HEIGHT + 4, x + width, HEADER_HEIGHT + 32);
            x += width + 6;
        }
        unsafe {
            ReleaseDC(Some(self.hwnd), painter.hdc);
        }
    }

    pub fn button_hit_test(&self, x: i32, y: i32) -> Option<usize> {
        self.buttons
            .iter()
            .position(|button| point_in_rect(x, y, button.rect))
    }

    pub fn set_button_hover(&mut self, index: Option<usize>) {
        for (i, button) in self.buttons.iter_mut().enumerate() {
            button.hovered = Some(i) == index;
            if index != Some(i) {
                button.pressed = false;
            }
        }
        unsafe { let _ = InvalidateRect(Some(self.hwnd), None, true) };
    }

    pub fn press_button(&mut self, index: usize) {
        self.buttons[index].pressed = true;
        unsafe { let _ = InvalidateRect(Some(self.hwnd), None, true) };
    }

    pub fn release_button(&mut self, x: i32, y: i32) {
        let clicked = self.button_hit_test(x, y);
        for button in &mut self.buttons {
            button.pressed = false;
        }
        if let Some(index) = clicked {
            self.set_view_span(SPANS[index].1);
        }
        unsafe { let _ = InvalidateRect(Some(self.hwnd), None, true) };
    }

    // -----------------------------------------------------------------------
    // Canvas: grid, series and measurement markers.
    // -----------------------------------------------------------------------

    pub unsafe fn paint_canvas(&self, painter: &Painter<'_>) {
        let (width, height) = self.client_size(self.canvas);
        painter.fill_rect(rect(0, 0, width, height), Theme::BACKGROUND);

        let visible: Vec<&BatterySample> = self
            .samples
            .iter()
            .filter(|sample| sample.timestamp >= self.view_start && sample.timestamp <= self.view_end)
            .collect();
        let temperatures: Vec<f64> = visible.iter().filter_map(|s| s.temperature_c).collect();
        let has_temp = !temperatures.is_empty();
        let (mut t_min, mut t_max) = (20.0, 40.0);
        if has_temp {
            t_min = temperatures.iter().copied().fold(f64::INFINITY, f64::min);
            t_max = temperatures.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            if t_max - t_min < 10.0 {
                let mid = (t_min + t_max) / 2.0;
                t_min = mid - 5.0;
                t_max = mid + 5.0;
            }
            t_min -= 2.0;
            t_max += 2.0;
        }

        self.draw_grid(painter, width, height, t_min, t_max, has_temp);

        if self.samples.is_empty() {
            unsafe {
                painter.text(
                    "No samples yet — collecting every 30 seconds…",
                    LEFT_MARGIN + 12,
                    TOP_MARGIN + 20,
                    Theme::SUBTLE_TEXT,
                    self.fonts.normal,
                    Align::Left,
                );
            }
            return;
        }
        if visible.is_empty() {
            return;
        }

        self.draw_selection(painter, height);
        self.draw_battery(painter, &visible);
        if has_temp {
            let with_temp: Vec<&BatterySample> = visible.iter().filter(|s| s.temperature_c.is_some()).copied().collect();
            self.draw_temperature(painter, &with_temp, t_min, t_max);
        }
        self.draw_markers(painter, &visible, height);
    }

    fn draw_grid(&self, painter: &Painter<'_>, width: i32, height: i32, t_min: f64, t_max: f64, has_temp: bool) {
        let plot_width = (width - LEFT_MARGIN - RIGHT_MARGIN).max(1);
        let plot_height = (height - TOP_MARGIN - BOTTOM_MARGIN).max(1);
        let font_height = unsafe { painter.font_height(self.fonts.small) };

        for percent in (0..=100).step_by(20) {
            let y = self.percent_y(percent);
            painter.line(LEFT_MARGIN, y, LEFT_MARGIN + plot_width, y, Theme::GRID, 1);
            unsafe {
                painter.text(
                    &format!("{percent}%"),
                    6,
                    y - font_height / 2,
                    Theme::SUBTLE_TEXT,
                    self.fonts.small,
                    Align::Left,
                );
            }
        }

        painter.line(LEFT_MARGIN, TOP_MARGIN, LEFT_MARGIN, TOP_MARGIN + plot_height, Theme::SUBTLE_TEXT, 1);
        painter.line(
            LEFT_MARGIN + plot_width,
            TOP_MARGIN,
            LEFT_MARGIN + plot_width,
            TOP_MARGIN + plot_height,
            Theme::SUBTLE_TEXT,
            1,
        );
        painter.line(
            LEFT_MARGIN,
            TOP_MARGIN + plot_height,
            LEFT_MARGIN + plot_width,
            TOP_MARGIN + plot_height,
            Theme::SUBTLE_TEXT,
            1,
        );

        let ticks = 6;
        let span_ns = (self.view_end - self.view_start).num_nanoseconds().unwrap_or(0);
        for i in 0..=ticks {
            let time = self.view_start + TimeDelta::nanoseconds(span_ns * i / ticks);
            let x = self.time_to_x(time);
            painter.line(x, TOP_MARGIN, x, TOP_MARGIN + plot_height, Theme::GRID, 1);
            let local = time;
            unsafe {
                painter.text(
                    &local.format("%H:%M").to_string(),
                    x,
                    TOP_MARGIN + plot_height + 5,
                    Theme::SUBTLE_TEXT,
                    self.fonts.small,
                    Align::Center,
                );
                if i == 0 || i == ticks {
                    painter.text(
                        &local.format("%d.%m").to_string(),
                        x,
                        TOP_MARGIN + plot_height + 20,
                        Theme::SUBTLE_TEXT,
                        self.fonts.small,
                        Align::Center,
                    );
                }
            }
        }

        if has_temp {
            for i in 0..=5 {
                let value = t_min + (t_max - t_min) * i as f64 / 5.0;
                let y = self.temp_to_y(value, t_min, t_max);
                unsafe {
                    painter.text(
                        &format!("{:.0}°C", value),
                        LEFT_MARGIN + plot_width + 6,
                        y - font_height / 2,
                        Theme::SUBTLE_TEXT,
                        self.fonts.small,
                        Align::Left,
                    );
                }
            }
            unsafe {
                painter.text(
                    "Temp",
                    LEFT_MARGIN + plot_width + 6,
                    TOP_MARGIN + 28,
                    Theme::SUBTLE_TEXT,
                    self.fonts.small,
                    Align::Left,
                );
            }
        }
    }

    fn draw_selection(&self, painter: &Painter<'_>, height: i32) {
        let left_x = self.time_to_x(self.overlay.left_time);
        let right_x = self.time_to_x(self.overlay.right_time);
        painter.fill_rect(
            rect(
                left_x,
                TOP_MARGIN,
                left_x + (right_x - left_x).max(1),
                TOP_MARGIN + (height - TOP_MARGIN - BOTTOM_MARGIN).max(1),
            ),
            Theme::SELECTION_FILL,
        );
    }

    fn draw_battery(&self, painter: &Painter<'_>, visible: &[&BatterySample]) {
        for segment in split_segments(visible, true) {
            if segment.len() < 2 {
                continue;
            }
            let on_power = segment.last().unwrap().ac_online;
            let points: Vec<POINT> = segment
                .iter()
                .map(|sample| POINT {
                    x: self.time_to_x(sample.timestamp),
                    y: self.percent_y(sample.percent),
                })
                .collect();
            let mut polygon = Vec::with_capacity(points.len() + 2);
            polygon.push(POINT { x: points[0].x, y: TOP_MARGIN + self.plot_size().1 });
            polygon.extend_from_slice(&points);
            polygon.push(POINT {
                x: points[points.len() - 1].x,
                y: TOP_MARGIN + self.plot_size().1,
            });
            unsafe {
                painter.polygon(&polygon, if on_power { Theme::CHARGING_FILL } else { Theme::BATTERY_FILL });
                painter.lines(&points, if on_power { Theme::CHARGING_LINE } else { Theme::BATTERY_LINE }, 2);
            }
        }
    }

    fn draw_temperature(&self, painter: &Painter<'_>, samples: &[&BatterySample], min: f64, max: f64) {
        for segment in split_segments(samples, false) {
            if segment.len() < 2 {
                continue;
            }
            let points: Vec<POINT> = segment
                .iter()
                .map(|sample| POINT {
                    x: self.time_to_x(sample.timestamp),
                    y: self.temp_to_y(sample.temperature_c.unwrap(), min, max),
                })
                .collect();
            unsafe { painter.lines(&points, Theme::TEMP_LINE, 2) };
        }
    }

    fn draw_markers(&self, painter: &Painter<'_>, visible: &[&BatterySample], height: i32) {
        let plot_height = (height - TOP_MARGIN - BOTTOM_MARGIN).max(1);
        let left_x = self.time_to_x(self.overlay.left_time);
        let right_x = self.time_to_x(self.overlay.right_time);

        painter.line(left_x, TOP_MARGIN, left_x, TOP_MARGIN + plot_height, Theme::MARKER, 2);
        painter.line(right_x, TOP_MARGIN, right_x, TOP_MARGIN + plot_height, Theme::MARKER, 2);

        let left = nearest(visible, self.overlay.left_time);
        let right = nearest(visible, self.overlay.right_time);
        let mut left_box = RECT::default();
        let mut right_box = RECT::default();

        if let Some(sample) = left {
            let y = self.percent_y(sample.percent);
            painter.ellipse(left_x - 5, y - 5, 10, 10, Theme::MARKER);
            left_box = self.percent_label_box(painter, left_x, y, &format!("{}%", sample.percent));
        }
        if let Some(sample) = right {
            let y = self.percent_y(sample.percent);
            painter.ellipse(right_x - 5, y - 5, 10, 10, Theme::MARKER);
            right_box = self.percent_label_box(painter, right_x, y, &format!("{}%", sample.percent));
        }

        if crate::drawing::intersects(left_box, right_box) {
            let height = right_box.bottom - right_box.top;
            right_box.top = left_box.bottom + 4;
            if right_box.top + height > TOP_MARGIN + plot_height - 2 {
                right_box.top = left_box.top - height - 4;
            }
            right_box.bottom = right_box.top + height;
        }

        if let Some(sample) = left {
            self.draw_box(painter, left_box, &format!("{}%", sample.percent), Theme::PANEL, Theme::TEXT);
        }
        if let Some(sample) = right {
            self.draw_box(painter, right_box, &format!("{}%", sample.percent), Theme::PANEL, Theme::TEXT);
        }

        if let Some(measurement) = self.overlay.compute() {
            let rate = format!("{} %/h", format_rate(measurement.rate_percent_per_hour));
            let mut rate_box = self.measure_box(painter, (left_x + right_x) / 2, TOP_MARGIN + 16, &rate);
            if crate::drawing::intersects(rate_box, left_box) || crate::drawing::intersects(rate_box, right_box) {
                let below = left_box.bottom.max(right_box.bottom) + 4;
                let limit = TOP_MARGIN + plot_height - 2 - (rate_box.bottom - rate_box.top);
                rate_box.top = below.min(limit);
                let box_height = rate_box.bottom - rate_box.top;
                rate_box.bottom = rate_box.top + box_height;
            }
            self.draw_box(painter, rate_box, &rate, Theme::MARKER_FILL, Theme::MARKER);
        }

        let left_time = self.overlay.left_time.format("%H:%M:%S").to_string();
        let right_time = self.overlay.right_time.format("%H:%M:%S").to_string();
        let left_date = self.overlay.left_time.format("%d.%m.%y").to_string();
        let right_date = self.overlay.right_time.format("%d.%m.%y").to_string();
        self.draw_bottom_pair(painter, left_x, right_x, &left_time, &right_time, TOP_MARGIN + plot_height + 46, Theme::TEXT);
        self.draw_bottom_pair(painter, left_x, right_x, &left_date, &right_date, TOP_MARGIN + plot_height + 68, Theme::SUBTLE_TEXT);
    }

    fn draw_bottom_pair(
        &self,
        painter: &Painter<'_>,
        left_x: i32,
        right_x: i32,
        left_text: &str,
        right_text: &str,
        y: i32,
        foreground: u32,
    ) {
        let plot_width = self.plot_size().0;
        let left_width = unsafe { painter.measure(left_text, self.fonts.small).cx } + 12;
        let right_width = unsafe { painter.measure(right_text, self.fonts.small).cx } + 12;
        let widest = left_width.max(right_width);
        let min_center = LEFT_MARGIN + widest / 2;
        let max_center = LEFT_MARGIN + plot_width - widest / 2;
        let separation = left_width / 2 + right_width / 2 + 6;

        let mut left_center = left_x.clamp(min_center, max_center);
        let mut right_center = right_x.clamp(min_center, max_center);
        if right_center - left_center < separation {
            right_center = left_center + separation;
            if right_center > max_center {
                right_center = max_center;
                left_center = right_center - separation;
            }
            if left_center < min_center {
                left_center = min_center;
            }
        }

        let left_box = self.measure_box(painter, left_center, y, left_text);
        let right_box = self.measure_box(painter, right_center, y, right_text);
        self.draw_box(painter, left_box, left_text, Theme::PANEL, foreground);
        self.draw_box(painter, right_box, right_text, Theme::PANEL, foreground);
    }

    fn percent_label_box(&self, painter: &Painter<'_>, marker_x: i32, dot_y: i32, text: &str) -> RECT {
        let mut box_rect = self.measure_box(painter, marker_x, dot_y - 17, text);
        if box_rect.top < TOP_MARGIN + 2 {
            box_rect = self.measure_box(painter, marker_x, dot_y + 17, text);
        }
        let min_y = TOP_MARGIN + 2;
        let max_y = min_y.max(TOP_MARGIN + self.plot_size().1 - 2 - (box_rect.bottom - box_rect.top));
        let height = box_rect.bottom - box_rect.top;
        box_rect.top = box_rect.top.clamp(min_y, max_y);
        box_rect.bottom = box_rect.top + height;
        box_rect
    }

    fn measure_box(&self, painter: &Painter<'_>, center_x: i32, center_y: i32, text: &str) -> RECT {
        let size = unsafe { painter.measure(text, self.fonts.small) };
        let width = size.cx + 12;
        let height = size.cy + 6;
        let plot_width = self.plot_size().0;
        let mut min_x = LEFT_MARGIN + width / 2;
        let mut max_x = LEFT_MARGIN + plot_width - width / 2;
        if max_x < min_x {
            min_x = LEFT_MARGIN + plot_width / 2;
            max_x = min_x;
        }
        let x = center_x.clamp(min_x, max_x);
        rect(x - width / 2, center_y - height / 2, x - width / 2 + width, center_y - height / 2 + height)
    }

    fn draw_box(&self, painter: &Painter<'_>, box_rect: RECT, text: &str, background: u32, foreground: u32) {
        unsafe {
            painter.rounded_box(box_rect, 5, background, foreground);
            let height = painter.font_height(self.fonts.small);
            painter.text(
                text,
                (box_rect.left + box_rect.right) / 2,
                box_rect.top + (box_rect.bottom - box_rect.top - height) / 2,
                foreground,
                self.fonts.small,
                Align::Center,
            );
        }
    }

    // -----------------------------------------------------------------------
    // Input.
    // -----------------------------------------------------------------------

    pub fn on_wheel(&mut self, x: i32, delta: i32) {
        if self.samples.len() < 2 {
            return;
        }
        let span_ns = (self.view_end - self.view_start).num_nanoseconds().unwrap_or(0);
        if span_ns <= 0 {
            return;
        }

        let anchor = self.x_to_time(x);
        let ratio = ((anchor - self.view_start).num_nanoseconds().unwrap_or(0) as f64 / span_ns as f64).clamp(0.0, 1.0);
        let first = self.samples[0].timestamp;
        let last = self.samples[self.samples.len() - 1].timestamp;
        let max_ns = (last - first).num_nanoseconds().unwrap_or(0);
        let min_ns = MIN_VIEW_SPAN.num_nanoseconds().unwrap_or(0).min(max_ns);
        let factor = if delta > 0 { 1.0 / ZOOM_STEP } else { ZOOM_STEP };
        let ticks = ((span_ns as f64 * factor).round() as i64).clamp(min_ns, max_ns);
        if ticks == span_ns {
            return;
        }

        let mut new_start = anchor - TimeDelta::nanoseconds((ticks as f64 * ratio).round() as i64);
        let mut new_end = new_start + TimeDelta::nanoseconds(ticks);
        if new_start < first {
            new_start = first;
            new_end = new_start + TimeDelta::nanoseconds(ticks);
        }
        if new_end > last {
            new_end = last;
            new_start = new_end - TimeDelta::nanoseconds(ticks);
        }

        self.view_start = new_start;
        self.view_end = new_end;
        self.overlay.clamp(self.view_start, self.view_end);
        self.update_buttons();
        self.invalidate();
    }

    pub fn on_mouse_down(&mut self, x: i32) {
        if self.samples.is_empty() {
            return;
        }
        let left_x = self.time_to_x(self.overlay.left_time);
        let right_x = self.time_to_x(self.overlay.right_time);
        self.drag = self.overlay.hit_test(x, left_x, right_x, 8);
        if self.drag == DragTarget::None {
            return;
        }
        if self.drag == DragTarget::Region {
            self.drag_anchor_ns = (self.x_to_time(x) - self.overlay.left_time)
                .num_nanoseconds()
                .unwrap_or(0);
        }
        unsafe { SetCapture(self.canvas) };
    }

    pub fn on_mouse_move(&mut self, x: i32) {
        if self.drag == DragTarget::None {
            return;
        }
        let mut time = self.x_to_time(x);
        let min_window = MIN_WINDOW.num_nanoseconds().unwrap_or(0);
        match self.drag {
            DragTarget::Left => {
                if time < self.view_start {
                    time = self.view_start;
                }
                if time.timestamp_nanos_opt().unwrap_or(0) > self.overlay.right_time.timestamp_nanos_opt().unwrap_or(0) - min_window {
                    time = self.overlay.right_time - MIN_WINDOW;
                }
                self.overlay.left_time = time;
            }
            DragTarget::Right => {
                if time > self.view_end {
                    time = self.view_end;
                }
                if time.timestamp_nanos_opt().unwrap_or(0) < self.overlay.left_time.timestamp_nanos_opt().unwrap_or(0) + min_window {
                    time = self.overlay.left_time + MIN_WINDOW;
                }
                self.overlay.right_time = time;
            }
            DragTarget::Region => {
                let width = (self.overlay.right_time - self.overlay.left_time).num_nanoseconds().unwrap_or(0);
                let mut new_left = time.timestamp_nanos_opt().unwrap_or(0) - self.drag_anchor_ns;
                if new_left < self.view_start.timestamp_nanos_opt().unwrap_or(0) {
                    new_left = self.view_start.timestamp_nanos_opt().unwrap_or(0);
                }
                if new_left + width > self.view_end.timestamp_nanos_opt().unwrap_or(0) {
                    new_left = self.view_end.timestamp_nanos_opt().unwrap_or(0) - width;
                }
                self.overlay.left_time = self.view_start + TimeDelta::nanoseconds(new_left - self.view_start.timestamp_nanos_opt().unwrap_or(0));
                self.overlay.right_time = self.overlay.left_time + TimeDelta::nanoseconds(width);
            }
            DragTarget::None => {}
        }
        self.invalidate();
    }

    pub fn on_mouse_up(&mut self) {
        self.drag = DragTarget::None;
        unsafe { ReleaseCapture().ok() };
    }
}

impl Drop for GraphState {
    fn drop(&mut self) {
        unsafe {
            KillTimer(Some(self.hwnd), TIMER_ID).ok();
        }
    }
}

fn point_in_rect(x: i32, y: i32, rect: RECT) -> bool {
    x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
}

fn measurement_text(measurement: &Measurement) -> String {
    let rate = format_rate(measurement.rate_percent_per_hour);
    let eta = measurement
        .time_to_target
        .map(format_duration)
        .unwrap_or_else(|| "—".to_string());
    let direction = if measurement.rate_percent_per_hour < 0.0 {
        "to empty"
    } else {
        "to full"
    };
    format!(
        "{} → {}   ·   {}% → {}%   ·   {} %/h   ·   {} {}",
        measurement.start.format("%H:%M:%S"),
        measurement.end.format("%H:%M:%S"),
        measurement.start_sample.percent,
        measurement.end_sample.percent,
        rate,
        eta,
        direction
    )
}

fn nearest<'a>(samples: &[&'a BatterySample], target: DateTime<Local>) -> Option<&'a BatterySample> {
    samples
        .iter()
        .copied()
        .min_by_key(|sample| (sample.timestamp - target).num_nanoseconds().unwrap_or(i64::MAX).abs())
}

fn split_segments<'a>(samples: &[&'a BatterySample], split_by_power: bool) -> Vec<Vec<&'a BatterySample>> {
    let mut result: Vec<Vec<&BatterySample>> = Vec::new();
    for sample in samples {
        let needs_gap = result
            .last()
            .and_then(|current| current.last())
            .map(|last| sample.timestamp - last.timestamp > MAX_GAP)
            .unwrap_or(true);
        if needs_gap {
            result.push(vec![sample]);
        } else if split_by_power && result.last().unwrap().last().unwrap().ac_online != sample.ac_online {
            let previous = result.last().unwrap().last().unwrap();
            result.push(vec![previous, sample]);
        } else {
            result.last_mut().unwrap().push(sample);
        }
    }
    result
}

// ---------------------------------------------------------------------------
// Window procedures.
// ---------------------------------------------------------------------------

pub unsafe extern "system" fn graph_wndproc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    unsafe {
        match message {
            WM_SIZE => {
                with_graph(|graph| {
                    unsafe {
                        SetWindowPos(
                            graph.canvas,
                            None,
                            0,
                            0,
                            (lparam.0 as i32) & 0xffff,
                            ((lparam.0 as i32) >> 16) & 0xffff,
                            SET_WINDOW_POS_FLAGS(0),
                        )
                        .ok();
                    }
                    graph.invalidate();
                });
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
            WM_PAINT => {
                let mut paint = std::mem::zeroed();
                let hdc = BeginPaint(hwnd, &mut paint);
                with_graph(|graph| {
                    let painter = Painter { hdc, fonts: &graph.fonts };
                    graph.paint_form(&painter);
                });
                let _ = EndPaint(hwnd, &paint);
                windows::Win32::Foundation::LRESULT(0)
            }
            WM_TIMER if wparam.0 == TIMER_ID => {
                with_graph(GraphState::refresh);
                windows::Win32::Foundation::LRESULT(0)
            }
            WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP => {
                let x = x_of(lparam);
                let y = y_of(lparam);
                if message == WM_LBUTTONDOWN {
                    with_graph(|graph| {
                        if let Some(index) = graph.button_hit_test(x, y) {
                            graph.press_button(index);
                        }
                    });
                } else if message == WM_MOUSEMOVE {
                    with_graph(|graph| graph.set_button_hover(graph.button_hit_test(x, y)));
                } else {
                    with_graph(|graph| graph.release_button(x, y));
                }
                windows::Win32::Foundation::LRESULT(0)
            }
            WM_CLOSE => {
                if EXITING.load(std::sync::atomic::Ordering::Relaxed) {
                    with_graph(|graph| {
                        let _ = DestroyWindow(graph.canvas);
                    });
                    GRAPH.with(|slot| slot.borrow_mut().take());
                    let _ = DestroyWindow(hwnd);
                } else {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
                windows::Win32::Foundation::LRESULT(0)
            }
            WM_DESTROY => {
                KillTimer(Some(hwnd), TIMER_ID).ok();
                windows::Win32::Foundation::LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

pub unsafe extern "system" fn canvas_wndproc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    unsafe {
        match message {
            WM_PAINT => {
                let mut paint = std::mem::zeroed();
                let hdc = BeginPaint(hwnd, &mut paint);
                with_graph(|graph| {
                    let painter = Painter { hdc, fonts: &graph.fonts };
                    graph.paint_canvas(&painter);
                });
                let _ = EndPaint(hwnd, &paint);
                windows::Win32::Foundation::LRESULT(0)
            }
            WM_ERASEBKGND => windows::Win32::Foundation::LRESULT(1),
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xffff) as i16 as i32;
                let mut point = POINT { x: x_of(lparam), y: y_of(lparam) };
                let _ = ScreenToClient(hwnd, &mut point);
                with_graph(|graph| graph.on_wheel(point.x, delta));
                windows::Win32::Foundation::LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                with_graph(|graph| graph.on_mouse_down(x_of(lparam)));
                windows::Win32::Foundation::LRESULT(0)
            }
            WM_MOUSEMOVE => {
                with_graph(|graph| graph.on_mouse_move(x_of(lparam)));
                windows::Win32::Foundation::LRESULT(0)
            }
            WM_LBUTTONUP => {
                with_graph(GraphState::on_mouse_up);
                windows::Win32::Foundation::LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

fn x_of(lparam: LPARAM) -> i32 {
    ((lparam.0 as i32) & 0xffff) as i16 as i32
}

fn y_of(lparam: LPARAM) -> i32 {
    (((lparam.0 as i32) >> 16) & 0xffff) as i16 as i32
}

pub fn open_graph(state: &Rc<RefCell<GraphState>>) {
    GRAPH.with(|slot| *slot.borrow_mut() = Some(Rc::clone(state)));
    let state = state.borrow();
    unsafe {
        let _ = ShowWindow(state.hwnd, SW_RESTORE);
        windows::Win32::UI::WindowsAndMessaging::BringWindowToTop(state.hwnd).ok();
        windows::Win32::UI::WindowsAndMessaging::let _ = SetForegroundWindow(state.hwnd);
    }
}

pub fn create_graph_window(store: Arc<SampleStore>) -> windows::Win32::Foundation::HWND {
    unsafe {
        let hwnd = CreateWindowExW(
            windows::Win32::UI::WindowsAndMessaging::WS_EX_WINDOWEDGE,
            w!("BatteryTrackGraph"),
            w!("BatteryTrack"),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            920,
            620,
            None,
            None,
            GetModuleHandleW(None)
                .ok()
                .map(|module| windows::Win32::Foundation::HINSTANCE(module.0)),
            None,
        )
        .expect("create graph window");

        let canvas = CreateWindowExW(
            windows::Win32::UI::WindowsAndMessaging::WS_EX_CLIENTEDGE,
            w!("BatteryTrackCanvas"),
            w!(""),
            WS_CHILD | WS_VISIBLE,
            0,
            HEADER_HEIGHT + TOOLBAR_HEIGHT,
            0,
            0,
            Some(hwnd),
            None,
            GetModuleHandleW(None)
                .ok()
                .map(|module| windows::Win32::Foundation::HINSTANCE(module.0)),
            None,
        )
        .expect("create graph canvas");

        let mut graph = GraphState::new(hwnd, canvas, store);
        graph.layout_buttons();
        let graph = Rc::new(RefCell::new(graph));
        GRAPH.with(|slot| *slot.borrow_mut() = Some(graph));
        center_window(hwnd);
        hwnd
    }
}

fn center_window(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SetWindowPos, SWP_NOZORDER, SM_CXSCREEN, SM_CYSCREEN};
    unsafe {
        let mut rect = RECT::default();
        GetWindowRect(hwnd, &mut rect).ok();
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        let x = (GetSystemMetrics(SM_CXSCREEN) - width) / 2;
        let y = (GetSystemMetrics(SM_CYSCREEN) - height) / 2;
        SetWindowPos(hwnd, None, x, y, 0, 0, SWP_NOZORDER | windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE).ok();
    }
}
