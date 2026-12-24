//! Compares pen lines with and without the positions Windows merges into one message.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use egui::{Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use naru_platform::PenPoint;

/// About 25 seconds of drawing. Every point is drawn again in each frame, and slow frames
/// make Windows merge more positions.
const MAX_POINTS: usize = 5_000;

pub struct PenTrace {
    waiting: Rc<Cell<Vec<PenPoint>>>,
    strokes: Vec<Vec<PenPoint>>,
    contact: Contact,
    /// Where lines can start, in physical pixels. Unknown until the first frame.
    area: Option<Rect>,
}

enum Contact {
    Lifted,
    Drawing,
    /// The pen went down outside the area, for example on a button.
    Ignored,
}

impl PenTrace {
    pub fn new(waiting: Rc<Cell<Vec<PenPoint>>>) -> Self {
        Self {
            waiting,
            strokes: Vec::new(),
            contact: Contact::Lifted,
            area: None,
        }
    }

    pub fn update(&mut self, visible: bool) {
        let points = self.waiting.take();
        if visible {
            self.add(points);
        } else {
            self.contact = Contact::Lifted;
            self.area = None;
        }
    }

    fn count(&self) -> usize {
        self.strokes.iter().map(Vec::len).sum()
    }

    fn add(&mut self, points: Vec<PenPoint>) {
        let mut count = self.count();
        for point in points {
            if !point.contact {
                self.contact = Contact::Lifted;
                continue;
            }
            if matches!(self.contact, Contact::Lifted) {
                let [x, y] = point.position.map(|v| v as f32);
                let inside = self.area.is_some_and(|area| area.contains(Pos2::new(x, y)));
                if inside && count < MAX_POINTS {
                    self.contact = Contact::Drawing;
                    self.strokes.push(Vec::new());
                } else {
                    self.contact = Contact::Ignored;
                }
            }
            if matches!(self.contact, Contact::Drawing)
                && count < MAX_POINTS
                && let Some(stroke) = self.strokes.last_mut()
            {
                stroke.push(point);
                count += 1;
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        ui.label(
            "左の枠に、ペンで丸や波線を速く描いてください。右の枠に、途中の点を捨てた線が出ます。",
        );
        let stats = Stats::of(&self.strokes);
        ui.label(stats.to_string());
        ui.horizontal(|ui| {
            if ui.button("結果をコピー").clicked() {
                ui.ctx().copy_text(format!(
                    "NARu-paint {} ペンの線\n{stats}",
                    env!("CARGO_PKG_VERSION")
                ));
            }
            if ui.button("消す").clicked() {
                self.strokes.clear();
                self.contact = Contact::Lifted;
            }
            if self.count() >= MAX_POINTS {
                ui.label("記録がいっぱいです。「消す」を押すと続けられます。");
            }
        });

        // Sensing drags keeps the pen from moving anything else.
        let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::drag());
        let (left, right) = response.rect.split_left_right_at_fraction(0.5);
        let scale = ui.ctx().pixels_per_point();
        self.area = Some(left * scale);
        let color = ui.visuals().strong_text_color();
        for (area, all) in [(left, true), (right, false)] {
            let area = area.shrink(2.0);
            let painter = painter.with_clip_rect(area);
            painter.rect_filled(area, 0.0, ui.visuals().extreme_bg_color);
            let shift = Vec2::new(if all { 0.0 } else { right.min.x - left.min.x }, 0.0);
            for stroke in &self.strokes {
                let points = line(stroke, all, scale, shift);
                for point in &points {
                    painter.circle_filled(*point, 1.5, Color32::from_rgb(230, 120, 40));
                }
                painter.line(points, Stroke::new(1.0, color));
            }
        }
    }
}

fn line(stroke: &[PenPoint], all: bool, scale: f32, shift: Vec2) -> Vec<Pos2> {
    stroke
        .iter()
        .filter(|point| all || !point.merged)
        .map(|point| {
            let [x, y] = if all {
                point.position.map(|v| v as f32)
            } else {
                point.pixel.map(|v| v as f32)
            };
            Pos2::new(x / scale, y / scale) + shift
        })
        .collect()
}

#[derive(Debug, Default, PartialEq)]
struct Stats {
    strokes: usize,
    points: usize,
    messages: usize,
    drawing_ms: u32,
    /// Smallest movement along one axis between two points, in pixels.
    smallest_step: Option<f64>,
    /// Largest distance from the position rounded by Windows, along one axis.
    largest_offset: f64,
}

impl Stats {
    fn of(strokes: &[Vec<PenPoint>]) -> Self {
        let mut stats = Self {
            strokes: strokes.len(),
            ..Self::default()
        };
        for stroke in strokes {
            stats.points += stroke.len();
            stats.messages += stroke.iter().filter(|point| !point.merged).count();
            if let (Some(first), Some(last)) = (stroke.first(), stroke.last()) {
                stats.drawing_ms += last.time_ms.wrapping_sub(first.time_ms);
            }
            for point in stroke {
                for (fine, pixel) in point.position.iter().zip(point.pixel) {
                    stats.largest_offset =
                        stats.largest_offset.max((fine - f64::from(pixel)).abs());
                }
            }
            for pair in stroke.windows(2) {
                for (from, to) in pair[0].position.iter().zip(pair[1].position) {
                    let step = (to - from).abs();
                    if step > 0.0 {
                        stats.smallest_step =
                            Some(stats.smallest_step.map_or(step, |old| old.min(step)));
                    }
                }
            }
        }
        stats
    }
}

impl fmt::Display for Stats {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let per_second = |count: usize| {
            if self.drawing_ms == 0 {
                0.0
            } else {
                count as f64 * 1000.0 / f64::from(self.drawing_ms)
            }
        };
        writeln!(
            f,
            "線 {} 本、点 {} 個 (毎秒 {:.0})、途中を捨てると {} 個 (毎秒 {:.0})",
            self.strokes,
            self.points,
            per_second(self.points),
            self.messages,
            per_second(self.messages),
        )?;
        let step = self
            .smallest_step
            .map_or_else(|| "なし".to_owned(), |step| format!("{step:.3} px"));
        write!(
            f,
            "最小の動き {step}、整数位置との差 最大 {:.2} px",
            self.largest_offset
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trace() -> PenTrace {
        let mut trace = PenTrace::new(Rc::default());
        trace.area = Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(200.0)));
        trace
    }

    fn point(x: f64, time_ms: u32, merged: bool, contact: bool) -> PenPoint {
        PenPoint {
            merged,
            contact,
            time_ms,
            position: [x, 10.0],
            pixel: [x as i32, 10],
        }
    }

    #[test]
    fn lifting_the_pen_starts_another_line() {
        let mut trace = trace();
        trace.waiting.set(vec![
            point(0.0, 0, false, false),
            point(1.0, 10, false, true),
            point(1.25, 15, true, true),
            point(2.0, 20, false, true),
            point(2.0, 30, false, false),
            point(5.0, 40, false, true),
        ]);
        trace.update(true);
        assert_eq!(
            Stats::of(&trace.strokes),
            Stats {
                strokes: 2,
                points: 4,
                messages: 3,
                drawing_ms: 10,
                smallest_step: Some(0.25),
                largest_offset: 0.25,
            }
        );
        assert_eq!(line(&trace.strokes[0], false, 1.0, Vec2::ZERO).len(), 2);
    }

    #[test]
    fn a_line_that_starts_outside_is_ignored() {
        let mut trace = trace();
        trace.waiting.set(vec![
            point(300.0, 0, false, true),
            point(100.0, 5, false, true),
            point(100.0, 10, false, false),
            point(100.0, 15, false, true),
            point(300.0, 20, false, true),
        ]);
        trace.update(true);
        assert_eq!(trace.strokes.len(), 1);
        assert_eq!(trace.strokes[0].len(), 2);
    }

    #[test]
    fn recording_stops_when_full() {
        let mut trace = trace();
        let mut points = vec![point(1.0, 0, false, true); MAX_POINTS + 5];
        points.push(point(1.0, 5, false, false));
        points.push(point(1.0, 10, false, true));
        trace.waiting.set(points);
        trace.update(true);
        assert_eq!(trace.count(), MAX_POINTS);
        assert_eq!(trace.strokes.len(), 1);
    }

    #[test]
    fn points_are_dropped_while_hidden() {
        let mut trace = trace();
        trace.waiting.set(vec![point(1.0, 0, false, true)]);
        trace.update(false);
        trace.update(true);
        assert!(trace.strokes.is_empty());
    }

    #[test]
    fn both_areas_fit_in_the_first_window() {
        let mut trace = trace();
        trace.waiting.set(vec![
            point(100.0, 0, false, true),
            point(150.0, 5, false, true),
        ]);
        trace.update(true);
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(720.0, 480.0));
        let input = egui::RawInput {
            screen_rect: Some(screen),
            ..egui::RawInput::default()
        };
        let context = egui::Context::default();
        let mut output = context.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| trace.show(ui));
        });
        output.textures_delta.clear();
        let areas: Vec<Rect> = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Rect(shape) if shape.rect.height() > 200.0 => Some(shape.rect),
                _ => None,
            })
            .filter(|rect| rect.width() < 400.0)
            .collect();
        assert_eq!(areas.len(), 2, "{areas:?}");
        assert!(areas.iter().all(|area| screen.contains_rect(*area)));
        let dots: Vec<f32> = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Circle(circle) => Some(circle.center.x),
                _ => None,
            })
            .collect();
        assert_eq!(dots.len(), 4);
        assert_eq!(dots[..2], [100.0, 150.0]);
        assert!(areas[1].x_range().contains(dots[2]));
    }
}
