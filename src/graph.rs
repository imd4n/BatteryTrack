use chrono::{DateTime, Local, TimeDelta};
use eframe::egui::{
    pos2, vec2, Align2, Color32, CursorIcon, FontId, Painter, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, Ui,
};

use crate::{
    measure::{DragTarget, MeasureOverlay},
    model::{format_duration, format_rate, BatterySample, MAX_GAP, MIN_VIEW_SPAN, MIN_WINDOW},
};

const PRESETS: [(&str, i64); 4] = [("4 hr", 4), ("12 hr", 12), ("24 hr", 24), ("7 days", 168)];
pub const BATTERY: Color32 = Color32::from_rgb(78, 201, 223);
pub const AC_POWER: Color32 = Color32::from_rgb(240, 140, 200);
pub const TEMPERATURE: Color32 = Color32::from_rgb(232, 212, 139);
const MARKER: Color32 = Color32::from_rgb(120, 230, 160);
const SURFACE: Color32 = Color32::from_rgb(21, 23, 27);
const GRID: Color32 = Color32::from_rgb(49, 54, 62);
const AXIS: Color32 = Color32::from_rgb(170, 179, 192);
const AXIS_FONT_SIZE: f32 = 12.0;

pub struct Graph {
    samples: Vec<BatterySample>,
    span: TimeDelta,
    fixed_end: Option<DateTime<Local>>,
    overlay: MeasureOverlay,
    drag: Option<MarkerDrag>,
}

struct MarkerDrag {
    target: DragTarget,
    x: f32,
    left: DateTime<Local>,
    right: DateTime<Local>,
}

#[derive(Clone, Copy)]
struct Plot {
    rect: Rect,
    start: DateTime<Local>,
    end: DateTime<Local>,
}

impl Plot {
    fn x(self, time: DateTime<Local>) -> f32 {
        let span = (self.end - self.start).num_milliseconds() as f64;
        let fraction = (time - self.start).num_milliseconds() as f64 / span;
        self.rect.left() + fraction as f32 * self.rect.width()
    }

    fn duration(self, fraction: f32) -> TimeDelta {
        TimeDelta::milliseconds(
            ((self.end - self.start).num_milliseconds() as f64 * f64::from(fraction)) as i64,
        )
    }

    fn y(self, fraction: f32) -> f32 {
        self.rect.bottom() - fraction * self.rect.height()
    }

    fn x_fraction(self, x: f32) -> f32 {
        (x - self.rect.left()) / self.rect.width()
    }
}

impl Graph {
    pub fn new(samples: Vec<BatterySample>) -> Self {
        let mut graph = Self {
            samples: Vec::new(),
            span: TimeDelta::hours(4),
            fixed_end: None,
            overlay: MeasureOverlay::default(),
            drag: None,
        };
        graph.set_samples(samples);
        graph
    }

    pub fn set_samples(&mut self, samples: Vec<BatterySample>) {
        self.overlay.set_samples(&samples);
        self.samples = samples;
    }

    pub fn controls(&mut self, ui: &mut Ui) {
        for (label, hours) in PRESETS {
            let span = TimeDelta::hours(hours);
            let active = self.fixed_end.is_none() && self.span == span;
            if ui.selectable_label(active, label).clicked() {
                self.span = span;
                self.fixed_end = None;
                self.drag = None;
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let size = ui.available_size() - vec2(0.0, 29.0);
        let (outer, _) = ui.allocate_exact_size(size.max(vec2(150.0, 120.0)), Sense::hover());
        let rect = Rect::from_min_max(
            outer.left_top() + vec2(47.0, 9.0),
            outer.right_bottom() - vec2(55.0, 25.0),
        );
        let now = Local::now();
        let end = self.fixed_end.unwrap_or(now).min(now);
        let mut plot = Plot {
            rect,
            start: end - self.span,
            end,
        };
        let response = ui.interact(rect, ui.id().with("battery-plot"), Sense::drag());
        if let Some(pointer) = response.hover_pos() {
            let (scroll, pinch) =
                ui.input(|input| (input.smooth_scroll_delta().y, input.zoom_delta()));
            if self.drag.is_none() && (scroll != 0.0 || pinch != 1.0) {
                let fraction = plot.x_fraction(pointer.x).clamp(0.0, 1.0);
                let anchor = plot.start + plot.duration(fraction);
                let factor = f64::from((-scroll * 0.0075).exp() / pinch);
                let millis = (self.span.num_milliseconds() as f64 * factor) as i64;
                self.span = TimeDelta::milliseconds(millis.clamp(
                    MIN_VIEW_SPAN.num_milliseconds(),
                    TimeDelta::days(7).num_milliseconds(),
                ));
                let tail = TimeDelta::milliseconds(
                    (self.span.num_milliseconds() as f64 * f64::from(1.0 - fraction)) as i64,
                );
                let end = (anchor + tail).clamp(now - TimeDelta::days(7) + self.span, now);
                self.fixed_end = Some(end);
                plot.start = end - self.span;
                plot.end = end;
            }
        }

        if !self.samples.is_empty() {
            self.overlay.clamp(plot.start, plot.end);
            self.handle_markers(ui, plot, &response);
        }

        let first = self
            .samples
            .partition_point(|sample| sample.timestamp < plot.start);
        let last = self
            .samples
            .partition_point(|sample| sample.timestamp <= plot.end);
        let visible = &self.samples[first.saturating_sub(1)..(last + 1).min(self.samples.len())];
        let range = temperature_range(visible);

        let painter = ui.painter();
        painter.rect_filled(rect, 5, SURFACE);
        draw_axes(painter, plot, range);
        let chart = painter.with_clip_rect(rect);
        if !visible.is_empty() {
            draw_series(&chart, plot, visible, range);
            draw_markers(&chart, plot, &self.overlay);
        }
        if first == last
            && !visible.windows(2).any(|pair| {
                pair[0].timestamp <= plot.start
                    && pair[1].timestamp >= plot.end
                    && pair[1].timestamp - pair[0].timestamp <= MAX_GAP
            })
        {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "No samples in this time range",
                FontId::proportional(14.0),
                AXIS,
            );
        }

        let details = if visible.is_empty() {
            None
        } else {
            self.overlay.compute()
        };
        if let Some(value) = details {
            let estimate = value
                .time_to_target
                .map(|eta| {
                    let target = if value.rate_percent_per_hour < 0.0 {
                        "empty"
                    } else {
                        "full"
                    };
                    format!("   ·   {} to {target}", format_duration(eta))
                })
                .unwrap_or_default();
            ui.label(format!(
                "{} to {}   ·   {}% to {}%   ·   {} %/h{estimate}",
                value.start.format("%H:%M:%S"),
                value.end.format("%H:%M:%S"),
                value.start_sample.percent,
                value.end_sample.percent,
                format_rate(value.rate_percent_per_hour),
            ));
        } else {
            ui.label("Drag the green markers to measure a time range.");
        }
    }

    fn handle_markers(&mut self, ui: &Ui, plot: Plot, response: &Response) {
        let target_at = |x: f32| {
            self.overlay.hit_test(
                x.round() as i32,
                plot.x(self.overlay.left_time).round() as i32,
                plot.x(self.overlay.right_time).round() as i32,
                8,
            )
        };
        if response.drag_started() {
            let start = ui.input(|input| input.pointer.press_origin());
            if let Some(start) = start {
                self.drag = Some(MarkerDrag {
                    target: target_at(start.x),
                    x: start.x,
                    left: self.overlay.left_time,
                    right: self.overlay.right_time,
                });
            }
        }

        let target = self
            .drag
            .as_ref()
            .map(|drag| drag.target)
            .or_else(|| response.hover_pos().map(|pos| target_at(pos.x)))
            .unwrap_or(DragTarget::None);
        match target {
            DragTarget::Left | DragTarget::Right => {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal)
            }
            DragTarget::Region => ui.ctx().set_cursor_icon(CursorIcon::Grab),
            DragTarget::None => {}
        }

        if let (Some(drag), Some(pointer)) = (&self.drag, response.interact_pointer_pos()) {
            let delta = plot.duration((pointer.x - drag.x) / plot.rect.width());
            match drag.target {
                DragTarget::Left => {
                    self.overlay.left_time =
                        (drag.left + delta).clamp(plot.start, self.overlay.right_time - MIN_WINDOW);
                }
                DragTarget::Right => {
                    self.overlay.right_time =
                        (drag.right + delta).clamp(self.overlay.left_time + MIN_WINDOW, plot.end);
                }
                DragTarget::Region => {
                    let delta = delta.clamp(plot.start - drag.left, plot.end - drag.right);
                    self.overlay.left_time = drag.left + delta;
                    self.overlay.right_time = drag.right + delta;
                    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                }
                DragTarget::None => {}
            }
        }
        if response.drag_stopped() {
            self.drag = None;
        }
    }
}

fn temperature_range(samples: &[BatterySample]) -> Option<(f64, f64)> {
    let mut temperatures = samples.iter().filter_map(|sample| sample.temperature_c);
    let first = temperatures.next()?;
    let (low, high) = temperatures.fold((first, first), |(low, high), value| {
        (low.min(value), high.max(value))
    });
    let bottom = (low / 5.0).floor() * 5.0 - 5.0;
    let top = (high / 5.0).ceil() * 5.0 + 5.0;
    Some((bottom, top))
}

fn draw_axes(painter: &Painter, plot: Plot, range: Option<(f64, f64)>) {
    let font = FontId::monospace(AXIS_FONT_SIZE);
    let rect = plot.rect;
    for tick in 0..=4 {
        let fraction = tick as f32 / 4.0;
        let y = plot.y(fraction);
        painter.hline(rect.x_range(), y, Stroke::new(1.0, GRID));
        painter.text(
            pos2(rect.left() - 7.0, y),
            Align2::RIGHT_CENTER,
            format!("{}%", tick * 25),
            font.clone(),
            AXIS,
        );
        if let Some((low, high)) = range {
            painter.text(
                pos2(rect.right() + 7.0, y),
                Align2::LEFT_CENTER,
                format!("{:.0}°C", low + (high - low) * f64::from(fraction)),
                font.clone(),
                TEMPERATURE,
            );
        }
    }

    let ticks = (rect.width() / 120.0).floor().clamp(2.0, 8.0) as u32;
    let span = plot.end - plot.start;
    let format = if span < TimeDelta::minutes(10) {
        "%H:%M:%S"
    } else if span <= TimeDelta::hours(24) {
        "%H:%M"
    } else {
        "%d %b %H:%M"
    };
    for tick in 0..=ticks {
        let fraction = tick as f32 / ticks as f32;
        let time = plot.start + plot.duration(fraction);
        let x = plot.x(time);
        painter.vline(x, rect.y_range(), Stroke::new(1.0, GRID));
        let align = match tick {
            0 => Align2::LEFT_TOP,
            tick if tick == ticks => Align2::RIGHT_TOP,
            _ => Align2::CENTER_TOP,
        };
        painter.text(
            pos2(x, rect.bottom() + 6.0),
            align,
            time.format(format).to_string(),
            font.clone(),
            AXIS,
        );
    }
    painter.rect_stroke(rect, 5, Stroke::new(1.0, GRID), StrokeKind::Inside);
}

fn draw_series(
    painter: &Painter,
    plot: Plot,
    samples: &[BatterySample],
    range: Option<(f64, f64)>,
) {
    let battery_point = |sample: &BatterySample| {
        pos2(
            plot.x(sample.timestamp),
            plot.y(sample.percent.clamp(0, 100) as f32 / 100.0),
        )
    };
    let temperature_point = |sample: &BatterySample| {
        range
            .zip(sample.temperature_c)
            .map(|((low, high), temperature)| {
                pos2(
                    plot.x(sample.timestamp),
                    plot.y(((temperature - low) / (high - low)) as f32),
                )
            })
    };
    let battery_color = |sample: &BatterySample| if sample.ac_online { AC_POWER } else { BATTERY };

    for pair in samples.windows(2) {
        let [previous, sample] = [&pair[0], &pair[1]];
        if sample.timestamp - previous.timestamp > MAX_GAP {
            continue;
        }
        let start = battery_point(previous);
        let end = battery_point(sample);
        let color = battery_color(sample);
        if start.x < end.x {
            let baseline = plot.rect.bottom();
            painter.add(Shape::convex_polygon(
                vec![start, end, pos2(end.x, baseline), pos2(start.x, baseline)],
                color.gamma_multiply(0.12),
                Stroke::NONE,
            ));
        }
        painter.line_segment([start, end], Stroke::new(2.0, color));
        if let (Some(start), Some(end)) = (temperature_point(previous), temperature_point(sample)) {
            painter.line_segment([start, end], Stroke::new(1.5, TEMPERATURE));
        }
    }
    for sample in samples {
        painter.circle_filled(battery_point(sample), 2.4, battery_color(sample));
        if let Some(point) = temperature_point(sample) {
            painter.circle_filled(point, 2.0, TEMPERATURE);
        }
    }
}

fn draw_markers(painter: &Painter, plot: Plot, overlay: &MeasureOverlay) {
    let left = plot.x(overlay.left_time);
    let right = plot.x(overlay.right_time);
    painter.rect_filled(
        Rect::from_min_max(pos2(left, plot.rect.top()), pos2(right, plot.rect.bottom())),
        0,
        MARKER.gamma_multiply(0.13),
    );
    for x in [left, right] {
        painter.vline(x, plot.rect.y_range(), Stroke::new(1.5, MARKER));
        painter.circle_filled(pos2(x, plot.rect.top() + 7.0), 4.0, MARKER);
    }
}
