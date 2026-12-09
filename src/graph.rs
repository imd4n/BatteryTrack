use chrono::{DateTime, Local, TimeDelta};
use eframe::egui::{
    pos2, vec2, Align2, Color32, CursorIcon, Event, FontId, Galley, Mesh, MouseWheelUnit, Painter,
    PointerButton, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui,
};
use std::sync::Arc;

use crate::{
    measure::{nearest, DragTarget, MeasureOverlay, Measurement},
    model::{format_duration, format_rate, BatterySample, MAX_GAP, MIN_VIEW_SPAN, MIN_WINDOW},
    theme::{
        AC_POWER, BACKGROUND, BATTERY, GRID, MARKER, PANEL, SELECTION, SUBTLE, TEMPERATURE, TEXT,
    },
};

const PRESETS: [(&str, i64, f32); 4] = [
    ("4 hours", 4, 83.0),
    ("12 hours", 12, 91.0),
    ("24 hours", 24, 91.0),
    ("7 days", 168, 77.0),
];
const LEFT_MARGIN: f32 = 58.0;
const RIGHT_MARGIN: f32 = 64.0;
const TOP_MARGIN: f32 = 30.0;
const BOTTOM_MARGIN: f32 = 82.0;
const LABEL_FONT_SIZE: f32 = 14.5;
const ZOOM_STEP: f64 = 1.25;

pub struct Graph {
    samples: Vec<BatterySample>,
    view: TimeRange,
    preset: Option<TimeDelta>,
    overlay: MeasureOverlay,
    drag: Option<MarkerDrag>,
}

struct MarkerDrag {
    target: DragTarget,
    anchor: TimeDelta,
}

#[derive(Clone, Copy)]
struct TimeRange {
    start: DateTime<Local>,
    end: DateTime<Local>,
}

impl TimeRange {
    fn span(self) -> TimeDelta {
        self.end - self.start
    }

    fn fraction(self, time: DateTime<Local>) -> f64 {
        (time - self.start).as_seconds_f64() / self.span().as_seconds_f64()
    }

    fn time(self, fraction: f64) -> DateTime<Local> {
        self.start + scale(self.span(), fraction)
    }
}

fn scale(span: TimeDelta, fraction: f64) -> TimeDelta {
    TimeDelta::microseconds((span.as_seconds_f64() * 1_000_000.0 * fraction).round() as i64)
}

#[derive(Clone, Copy)]
struct Plot {
    rect: Rect,
    time: TimeRange,
}

impl Plot {
    fn x(self, time: DateTime<Local>) -> f32 {
        self.rect.left()
            + (self.time.fraction(time) * f64::from(self.rect.width())).round_ties_even() as f32
    }

    fn time_at(self, x: f32) -> DateTime<Local> {
        let fraction = ((x - self.rect.left()) / self.rect.width()).clamp(0.0, 1.0);
        self.time.time(f64::from(fraction))
    }

    fn y(self, fraction: f64) -> f32 {
        self.rect.bottom()
            - (fraction.clamp(0.0, 1.0) * f64::from(self.rect.height())).round_ties_even() as f32
    }

    fn percent_y(self, percent: i32) -> f32 {
        self.y(f64::from(percent) / 100.0)
    }
}

impl Graph {
    pub fn new(samples: Vec<BatterySample>) -> Self {
        let end = Local::now();
        let span = TimeDelta::hours(24);
        let mut graph = Self {
            samples: Vec::new(),
            view: TimeRange {
                start: end - span,
                end,
            },
            preset: Some(span),
            overlay: MeasureOverlay::default(),
            drag: None,
        };
        graph.set_samples(samples);
        graph
    }

    pub fn set_samples(&mut self, samples: Vec<BatterySample>) {
        let followed_latest = self
            .samples
            .last()
            .is_none_or(|sample| self.view.end >= sample.timestamp);
        self.samples = samples;
        self.overlay.set_samples(&self.samples);
        if followed_latest {
            if let Some(span) = self.preset {
                self.set_preset(span);
                return;
            }
        }
        if let Some(history) = self.history_range() {
            let span = self.view.span().min(history.span());
            let end = if followed_latest {
                history.end
            } else {
                self.view.end.clamp(history.start + span, history.end)
            };
            self.view = TimeRange {
                start: end - span,
                end,
            };
        } else {
            self.set_preset(self.preset.unwrap_or(TimeDelta::hours(24)));
        }
        self.overlay.clamp(self.view.start, self.view.end);
    }

    fn history_range(&self) -> Option<TimeRange> {
        let start = self.samples.first()?.timestamp;
        let end = self.samples.last()?.timestamp;
        (start < end).then_some(TimeRange { start, end })
    }

    fn set_preset(&mut self, span: TimeDelta) {
        let end = self
            .samples
            .last()
            .map_or_else(Local::now, |sample| sample.timestamp);
        let start = end - span;
        self.view = TimeRange {
            start: self
                .history_range()
                .map_or(start, |history| start.max(history.start)),
            end,
        };
        self.preset = Some(span);
        self.overlay.clamp(self.view.start, self.view.end);
    }

    pub fn controls(&mut self, ui: &mut Ui, toolbar: Rect) {
        let mut x = toolbar.left() + 11.0;
        for (label, hours, width) in PRESETS {
            let span = TimeDelta::hours(hours);
            let active = self.preset.map_or_else(
                || (self.view.span() - span).abs() <= TimeDelta::seconds(1),
                |selected| selected == span,
            );
            let rect = Rect::from_min_size(pos2(x, toolbar.top() + 7.0), vec2(width, 36.0));
            let response =
                ui.interact(rect.intersect(toolbar), ui.id().with(hours), Sense::click());
            response.widget_info(|| {
                eframe::egui::WidgetInfo::selected(
                    eframe::egui::WidgetType::Button,
                    true,
                    active,
                    label,
                )
            });
            let hovered = response.hovered();
            let pressed = response.is_pointer_button_down_on();
            let (fill, border, foreground) = if active {
                let fill = match (pressed, hovered) {
                    (true, _) => Color32::from_rgb(52, 78, 88),
                    (_, true) => Color32::from_rgb(44, 66, 74),
                    _ => Color32::from_rgb(36, 54, 60),
                };
                (fill, BATTERY, BATTERY)
            } else {
                let fill = match (pressed, hovered) {
                    (true, _) => GRID,
                    (_, true) => Color32::from_rgb(42, 42, 48),
                    _ => PANEL,
                };
                (fill, GRID, TEXT)
            };
            let painter = ui.painter().with_clip_rect(toolbar);
            painter.rect(rect, 6, fill, Stroke::new(1.0, border), StrokeKind::Inside);
            painter.text(
                rect.center() + vec2(0.0, 1.0),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(LABEL_FONT_SIZE),
                foreground,
            );
            if response.clicked() {
                self.drag = None;
                self.set_preset(span);
                ui.ctx().request_repaint();
            }
            x += width + 6.0;
        }
    }

    pub fn show(&mut self, ui: &mut Ui, outer: Rect) -> Option<Measurement> {
        let rect = Rect::from_min_max(
            outer.left_top() + vec2(LEFT_MARGIN, TOP_MARGIN),
            outer.right_bottom() - vec2(RIGHT_MARGIN, BOTTOM_MARGIN),
        );
        let response = ui.interact(outer, ui.id().with("battery-plot"), Sense::drag());
        let mut plot = Plot {
            rect,
            time: self.view,
        };
        if self.drag.is_none() {
            if let Some(pointer) = response.hover_pos() {
                let (wheel, pinch) = ui.input(|input| {
                    let wheel: f64 = input
                        .events
                        .iter()
                        .filter_map(|event| match event {
                            Event::MouseWheel {
                                unit,
                                delta,
                                modifiers,
                                ..
                            } if !modifiers.ctrl && !modifiers.command => Some(
                                f64::from(delta.y)
                                    / match unit {
                                        MouseWheelUnit::Line | MouseWheelUnit::Page => 1.0,
                                        MouseWheelUnit::Point => 40.0,
                                    },
                            ),
                            _ => None,
                        })
                        .sum();
                    (wheel, f64::from(input.zoom_delta()))
                });
                if wheel != 0.0 || pinch != 1.0 {
                    self.zoom(plot.time_at(pointer.x), ZOOM_STEP.powf(-wheel) / pinch);
                    plot.time = self.view;
                    ui.ctx().request_repaint();
                }
            }
        }

        if !self.samples.is_empty() {
            self.handle_markers(ui, plot, &response);
        }

        let first = self
            .samples
            .partition_point(|sample| sample.timestamp < self.view.start);
        let last = self
            .samples
            .partition_point(|sample| sample.timestamp <= self.view.end);
        let visible = &self.samples[first..last];
        let temperature = temperature_range(visible);
        let painter = ui.painter().with_clip_rect(outer);
        painter.rect_filled(outer, 0, BACKGROUND);
        draw_axes(&painter, plot, temperature);
        if self.samples.is_empty() {
            painter.text(
                rect.left_top() + vec2(12.0, 20.0),
                Align2::LEFT_TOP,
                "No samples yet — collecting every 30 seconds…",
                FontId::proportional(13.0),
                SUBTLE,
            );
        }

        let mut measurement = None;
        if !visible.is_empty() {
            let chart = painter.with_clip_rect(rect);
            let left = plot.x(self.overlay.left_time);
            let right = plot.x(self.overlay.right_time);
            chart.rect_filled(
                Rect::from_min_max(
                    pos2(left, rect.top()),
                    pos2(right.max(left + 1.0), rect.bottom()),
                ),
                0,
                SELECTION,
            );
            draw_battery(&chart, plot, visible);
            if let Some(range) = temperature {
                draw_temperature(&chart, plot, visible, range);
            }
            measurement = self.overlay.compute(&self.samples);
            draw_markers(&painter, plot, visible, &self.overlay, measurement.as_ref());
        }
        measurement
    }

    fn zoom(&mut self, anchor: DateTime<Local>, factor: f64) {
        let Some(history) = self.history_range() else {
            return;
        };
        let span = self.view.span();
        let max = history.span();
        let next = scale(span, factor).clamp(MIN_VIEW_SPAN.min(max), max);
        if next == span {
            return;
        }
        let fraction = self.view.fraction(anchor).clamp(0.0, 1.0);
        let start = (anchor - scale(next, fraction)).clamp(history.start, history.end - next);
        self.view = TimeRange {
            start,
            end: start + next,
        };
        self.preset = None;
        self.overlay.clamp(self.view.start, self.view.end);
    }

    fn handle_markers(&mut self, ui: &Ui, plot: Plot, response: &Response) {
        let target_at = |x: f32| {
            self.overlay.hit_test(
                x.round() as i32,
                plot.x(self.overlay.left_time) as i32,
                plot.x(self.overlay.right_time) as i32,
                8,
            )
        };
        if response.drag_started_by(PointerButton::Primary) {
            if let Some(start) = ui.input(|input| input.pointer.press_origin()) {
                self.drag = Some(MarkerDrag {
                    target: target_at(start.x),
                    anchor: plot.time_at(start.x) - self.overlay.left_time,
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
            DragTarget::Region => ui.ctx().set_cursor_icon(if self.drag.is_some() {
                CursorIcon::Grabbing
            } else {
                CursorIcon::Grab
            }),
            DragTarget::None => {}
        }

        if let (Some(drag), Some(pointer)) = (&self.drag, response.interact_pointer_pos()) {
            let time = plot.time_at(pointer.x);
            let minimum = MIN_WINDOW.min(plot.time.span());
            match drag.target {
                DragTarget::Left => {
                    self.overlay.left_time =
                        time.clamp(plot.time.start, self.overlay.right_time - minimum);
                }
                DragTarget::Right => {
                    self.overlay.right_time =
                        time.clamp(self.overlay.left_time + minimum, plot.time.end);
                }
                DragTarget::Region => {
                    let width = self.overlay.right_time - self.overlay.left_time;
                    self.overlay.left_time =
                        (time - drag.anchor).clamp(plot.time.start, plot.time.end - width);
                    self.overlay.right_time = self.overlay.left_time + width;
                }
                DragTarget::None => {}
            }
        }
        if response.drag_stopped() {
            self.drag = None;
        }
    }
}

pub fn readout(measurement: Option<&Measurement>) -> String {
    let Some(value) = measurement else {
        return "Drag either vertical line (or the shaded area) to measure a period.".into();
    };
    let estimate = value
        .time_to_target
        .map(format_duration)
        .unwrap_or_else(|| "—".into());
    let target = if value.rate_percent_per_hour < 0.0 {
        "empty"
    } else {
        "full"
    };
    format!(
        "{} → {}   ·   {}% → {}%   ·   {} %/h   ·   {} to {}",
        value.start.with_timezone(&Local).format("%H:%M:%S"),
        value.end.with_timezone(&Local).format("%H:%M:%S"),
        value.start_sample.percent,
        value.end_sample.percent,
        format_rate(value.rate_percent_per_hour),
        estimate,
        target,
    )
}

fn temperature_range(samples: &[BatterySample]) -> Option<(f64, f64)> {
    let mut temperatures = samples.iter().filter_map(|sample| sample.temperature_c);
    let first = temperatures.next()?;
    let (low, high) = temperatures.fold((first, first), |(low, high), value| {
        (low.min(value), high.max(value))
    });
    let center = (low + high) / 2.0;
    Some((low.min(center - 5.0) - 2.0, high.max(center + 5.0) + 2.0))
}

fn draw_axes(painter: &Painter, plot: Plot, temperature: Option<(f64, f64)>) {
    let font = FontId::proportional(LABEL_FONT_SIZE);
    let rect = plot.rect;
    for percent in (0..=100).step_by(20) {
        let y = plot.percent_y(percent);
        painter.hline(rect.x_range(), y, Stroke::new(1.0, GRID));
        painter.text(
            pos2(rect.left() - LEFT_MARGIN + 8.0, y + 2.0),
            Align2::LEFT_CENTER,
            format!("{percent}%"),
            font.clone(),
            SUBTLE,
        );
    }

    let axis = Stroke::new(1.0, SUBTLE);
    painter.vline(rect.left(), rect.y_range(), axis);
    painter.vline(rect.right(), rect.y_range(), axis);
    painter.hline(rect.x_range(), rect.bottom(), axis);
    for tick in 0..=6 {
        let time = plot.time.time(f64::from(tick) / 6.0).with_timezone(&Local);
        let x = rect.left() + (rect.width() * tick as f32 / 6.0).round_ties_even();
        painter.vline(x, rect.y_range(), Stroke::new(1.0, GRID));
        painter.text(
            pos2(x, rect.bottom() + 5.0),
            Align2::CENTER_TOP,
            time.format("%H:%M").to_string(),
            font.clone(),
            SUBTLE,
        );
        if tick == 0 || tick == 6 {
            painter.text(
                pos2(x, rect.bottom() + 20.0),
                Align2::CENTER_TOP,
                time.format("%d.%m").to_string(),
                font.clone(),
                SUBTLE,
            );
        }
    }

    if let Some((low, high)) = temperature {
        let x = rect.right() + 8.0;
        for tick in 0..=5 {
            let fraction = f64::from(tick) / 5.0;
            let y = plot.y(fraction);
            painter.text(
                pos2(x, y + 2.0),
                Align2::LEFT_CENTER,
                format!("{:.0}°C", low + (high - low) * fraction),
                font.clone(),
                SUBTLE,
            );
        }
        let legend_y = if rect.height() < 245.0 {
            rect.top() - 22.0
        } else {
            rect.top() + 28.0
        };
        painter.text(pos2(x, legend_y), Align2::LEFT_TOP, "Temp", font, SUBTLE);
    }
}

fn draw_battery(painter: &Painter, plot: Plot, samples: &[BatterySample]) {
    let mut mesh = Mesh::default();
    let mut lines = Vec::new();
    let mut points = Vec::new();
    let mut power = None;
    let point =
        |sample: &BatterySample| pos2(plot.x(sample.timestamp), plot.percent_y(sample.percent));
    let mut finish = |points: &mut Vec<_>, power: Option<bool>| {
        if points.len() < 2 {
            points.clear();
            return;
        }
        let color = if power == Some(true) {
            AC_POWER
        } else {
            BATTERY
        };
        let [r, g, b, _] = color.to_array();
        let fill = Color32::from_rgba_unmultiplied(r, g, b, 45);
        let first = mesh.vertices.len() as u32;
        for (index, top) in points.iter().copied().enumerate() {
            mesh.colored_vertex(top, fill);
            mesh.colored_vertex(pos2(top.x, plot.rect.bottom()), fill);
            if index > 0 {
                let i = first + index as u32 * 2;
                mesh.add_triangle(i - 2, i - 1, i);
                mesh.add_triangle(i, i - 1, i + 1);
            }
        }
        lines.push(Shape::line(std::mem::take(points), Stroke::new(2.0, color)));
    };
    for pair in samples.windows(2) {
        let [previous, current] = [&pair[0], &pair[1]];
        let connected = current.timestamp - previous.timestamp <= MAX_GAP;
        if !connected || power != Some(current.ac_online) {
            finish(&mut points, power);
        }
        if connected {
            if points.is_empty() {
                points.push(point(previous));
            }
            points.push(point(current));
        }
        power = Some(current.ac_online);
    }
    finish(&mut points, power);
    if !lines.is_empty() {
        painter.add(mesh);
        painter.extend(lines);
    }
}

fn draw_temperature(
    painter: &Painter,
    plot: Plot,
    samples: &[BatterySample],
    (low, high): (f64, f64),
) {
    let mut points = Vec::new();
    let mut previous = None;
    let finish = |points: &mut Vec<_>| {
        if points.len() > 1 {
            painter.add(Shape::line(
                std::mem::take(points),
                Stroke::new(1.6, TEMPERATURE),
            ));
        }
        points.clear();
    };
    for sample in samples
        .iter()
        .filter(|sample| sample.temperature_c.is_some())
    {
        if previous.is_some_and(|time| sample.timestamp - time > MAX_GAP) {
            finish(&mut points);
        }
        let temperature = sample.temperature_c.unwrap();
        points.push(pos2(
            plot.x(sample.timestamp),
            plot.y((temperature - low) / (high - low)),
        ));
        previous = Some(sample.timestamp);
    }
    finish(&mut points);
}

struct LabelBox {
    rect: Rect,
    text: Arc<Galley>,
}

impl LabelBox {
    fn new(painter: &Painter, plot: Rect, x: f32, y: f32, text: String, color: Color32) -> Self {
        let text = painter.layout_no_wrap(text, FontId::proportional(LABEL_FONT_SIZE), color);
        let size = text.size().ceil() + vec2(12.0, 6.0);
        let half = size.x.min(plot.width()) / 2.0;
        let x = x.clamp(plot.left() + half, plot.right() - half);
        Self {
            rect: Rect::from_center_size(pos2(x, y), size),
            text,
        }
    }

    fn set_top(&mut self, y: f32) {
        self.rect = self.rect.translate(vec2(0.0, y - self.rect.top()));
    }

    fn draw(self, painter: &Painter, background: Color32, foreground: Color32) {
        painter.rect(
            self.rect,
            5,
            background,
            Stroke::new(1.0, foreground),
            StrokeKind::Inside,
        );
        painter.galley(
            self.rect.center() - self.text.size() / 2.0,
            self.text,
            foreground,
        );
    }
}

fn overlaps(first: Rect, second: Rect) -> bool {
    first.expand(2.0).intersects(second)
}

fn draw_markers(
    painter: &Painter,
    plot: Plot,
    samples: &[BatterySample],
    overlay: &MeasureOverlay,
    measurement: Option<&Measurement>,
) {
    let times = [overlay.left_time, overlay.right_time];
    let x = times.map(|time| plot.x(time));
    let chart = painter.with_clip_rect(plot.rect);
    let mut labels = [0, 1].map(|index| {
        let sample = nearest(samples, times[index]).expect("visible samples");
        let y = plot.percent_y(sample.percent);
        painter.vline(x[index], plot.rect.y_range(), Stroke::new(1.5, MARKER));
        painter.circle_filled(pos2(x[index], y), 5.0, MARKER);
        let mut label = LabelBox::new(
            painter,
            plot.rect,
            x[index],
            y - 17.0,
            format!("{}%", sample.percent),
            TEXT,
        );
        let top = if label.rect.top() < plot.rect.top() + 2.0 {
            label.rect.top() + 34.0
        } else {
            label.rect.top()
        };
        label.set_top(top.clamp(
            plot.rect.top() + 2.0,
            plot.rect.bottom() - label.rect.height() - 2.0,
        ));
        label
    });
    let left = labels[0].rect;
    let right = &mut labels[1];
    if overlaps(left, right.rect) {
        let below = left.bottom() + 4.0;
        right.set_top(if below + right.rect.height() <= plot.rect.bottom() - 2.0 {
            below
        } else {
            left.top() - right.rect.height() - 4.0
        });
    }
    if let Some(value) = measurement {
        let mut rate = LabelBox::new(
            painter,
            plot.rect,
            (x[0] + x[1]) / 2.0,
            plot.rect.top() + 16.0,
            format!("{} %/h", format_rate(value.rate_percent_per_hour)),
            MARKER,
        );
        while let Some(collision) = labels.iter().find(|label| overlaps(label.rect, rate.rect)) {
            rate.set_top(collision.rect.bottom() + 4.0);
        }
        rate.draw(
            &chart,
            Color32::from_rgba_unmultiplied(120, 230, 160, 45),
            MARKER,
        );
    }
    for label in labels {
        label.draw(&chart, PANEL, TEXT);
    }

    let local = times.map(|time| time.with_timezone(&Local));
    for (offset, format, color) in [(46.0, "%H:%M:%S", TEXT), (68.0, "%d.%m.%y", SUBTLE)] {
        let y = plot.rect.bottom() + offset;
        let [mut left, mut right] = [0, 1].map(|i| {
            LabelBox::new(
                painter,
                plot.rect,
                x[i],
                y,
                local[i].format(format).to_string(),
                color,
            )
        });
        let overlap = left.rect.right() + 6.0 - right.rect.left();
        if overlap > 0.0 {
            let shift_right = overlap.min(plot.rect.right() - right.rect.right());
            right.rect = right.rect.translate(vec2(shift_right, 0.0));
            left.rect = left.rect.translate(vec2(shift_right - overlap, 0.0));
        }
        left.draw(painter, PANEL, color);
        right.draw(painter, PANEL, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(timestamp: DateTime<Local>) -> BatterySample {
        BatterySample {
            timestamp,
            percent: 80,
            temperature_c: None,
            ac_online: false,
            charging: false,
        }
    }

    #[test]
    fn default_range_is_the_last_24_hours_of_history() {
        let end = Local::now() - TimeDelta::hours(3);
        let graph = Graph::new(vec![sample(end - TimeDelta::days(2)), sample(end)]);
        assert_eq!(graph.view.span(), TimeDelta::hours(24));
        assert_eq!(graph.view.end, end);
    }

    #[test]
    fn wheel_zoom_preserves_pointer_time_and_older_view_on_new_samples() {
        let end = Local::now() - TimeDelta::hours(1);
        let start = end - TimeDelta::days(2);
        let mut graph = Graph::new(vec![sample(start), sample(end)]);
        let anchor = graph.view.time(0.25);
        graph.zoom(anchor, 1.0 / ZOOM_STEP);
        assert_eq!(graph.view.time(0.25), anchor);
        assert_eq!(graph.view.span(), TimeDelta::minutes(24 * 60 * 4 / 5));

        let zoomed = graph.view;
        graph.set_samples(vec![
            sample(start),
            sample(end),
            sample(end + TimeDelta::minutes(2)),
        ]);
        assert_eq!(graph.view.start, zoomed.start);
        assert_eq!(graph.view.end, zoomed.end);
    }

    #[test]
    fn short_history_presets_expand_as_samples_arrive() {
        let start = Local::now() - TimeDelta::hours(1);
        let mut graph = Graph::new(vec![sample(start)]);
        graph.set_preset(TimeDelta::hours(4));
        let end = start + TimeDelta::seconds(10);
        graph.set_samples(vec![sample(start), sample(end)]);
        assert_eq!(graph.view.start, start);
        assert_eq!(graph.view.end, end);
        assert_eq!(graph.overlay.left_time, start);
        assert_eq!(graph.overlay.right_time, end);
    }
}
