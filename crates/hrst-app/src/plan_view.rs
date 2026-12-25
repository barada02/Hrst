//! The floor plan on the screen, drawn from the same marks as the exported file.

use crate::project::Design;
use crate::reveal::{Phase, rooms_at};
use crate::theme;
use eframe::egui::epaint::TextShape;
use eframe::egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2,
};
use hrst_doc::RoomSpec;
use hrst_render::{MARGIN, Mark};

/// Letters smaller than this are not worth drawing.
const SMALLEST: f32 = 5.0;

pub struct PlanView {
    /// How much larger than when the whole plan just fits.
    zoom: f32,
    /// The spot in the middle of the view, in mm.
    middle: [f32; 2],
    plot: Option<hrst_doc::Rect>,
}

/// Where the plan is on the screen.
#[derive(Clone, Copy)]
struct Sheet {
    /// Points on the screen for one mm.
    scale: f32,
    /// The spot in mm that is at `centre`.
    middle: [f32; 2],
    centre: Pos2,
}

impl Sheet {
    fn place(&self, p: [f32; 2]) -> Pos2 {
        self.centre + vec2(p[0] - self.middle[0], self.middle[1] - p[1]) * self.scale
    }

    fn spot(&self, p: Pos2) -> [f32; 2] {
        let d = (p - self.centre) / self.scale;
        [self.middle[0] + d.x, self.middle[1] - d.y]
    }

    fn area(&self, r: [f32; 4]) -> Rect {
        Rect::from_two_pos(self.place([r[0], r[1]]), self.place([r[2], r[3]]))
    }
}

fn paper(plot: &hrst_doc::Rect) -> [f32; 4] {
    [plot.x0 - MARGIN, plot.y0 - MARGIN, plot.x1 + MARGIN, plot.y1 + MARGIN].map(|v| v as f32)
}

impl PlanView {
    pub fn new() -> PlanView {
        PlanView { zoom: 1.0, middle: [0.0; 2], plot: None }
    }

    fn fit(&mut self, plot: &hrst_doc::Rect) {
        self.zoom = 1.0;
        self.middle = [(plot.x0 + plot.x1) as f32 / 2.0, (plot.y0 + plot.y1) as f32 / 2.0];
        self.plot = Some(*plot);
    }

    /// The buttons that belong to this view.
    pub fn tools(&mut self, ui: &mut Ui, design: &Design) {
        if ui.button("Fit").on_hover_text("Show the whole plan (or double-click it)").clicked() {
            self.fit(&design.building.plot);
        }
    }

    pub fn show(&mut self, ui: &mut Ui, design: &Design, phase: Phase, selected: &mut Option<usize>) {
        let (rect, hand) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let plot = design.building.plot;
        if self.plot != Some(plot) || hand.double_clicked() {
            self.fit(&plot);
        }
        let paper = paper(&plot);
        let fits = (rect.width() / (paper[2] - paper[0])).min(rect.height() / (paper[3] - paper[1])) * 0.98;
        let fits = fits.max(1e-4);
        let sheet = |view: &PlanView| Sheet { scale: fits * view.zoom, middle: view.middle, centre: rect.center() };

        if let Some(p) = hand.hover_pos() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta()));
            let factor = (scroll * 0.0035).exp() * pinch;
            if factor != 1.0 {
                let under = sheet(self).spot(p);
                self.zoom = (self.zoom * factor).clamp(0.5, 20.0);
                // Whatever is under the pointer stays there.
                let now = sheet(self).spot(p);
                self.middle = [self.middle[0] + under[0] - now[0], self.middle[1] + under[1] - now[1]];
            }
        }
        if hand.dragged() {
            let step = hand.drag_delta() / (fits * self.zoom);
            self.middle = [self.middle[0] - step.x, self.middle[1] + step.y];
        }
        // Never lose the plan out of sight.
        self.middle = [self.middle[0].clamp(paper[0], paper[2]), self.middle[1].clamp(paper[1], paper[3])];
        let sheet = sheet(self);

        let mut painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::ZERO, theme::BACK);
        painter.rect_filled(sheet.area(paper), CornerRadius::same(3), Color32::WHITE);
        if let Phase::Search(t) = phase {
            draw_search(&painter, &sheet, design, t);
            return;
        }

        let under = |p: Pos2| room_at(&design.plan, sheet.spot(p));
        let hovered = hand.hover_pos().filter(|_| !hand.dragged()).and_then(under);
        if hand.clicked() {
            *selected = hand.interact_pointer_pos().and_then(under);
        }
        if hovered.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        painter.set_opacity(if let Phase::Rise(h) = phase { h } else { 1.0 });
        draw(&painter, &sheet, &design.plan, *selected, hovered);
    }
}

/// The rooms finding their places.
fn draw_search(painter: &Painter, sheet: &Sheet, design: &Design, t: f32) {
    let p = design.building.plot;
    let plot = [p.x0, p.y0, p.x1, p.y1].map(|v| v as f32);
    painter.rect_filled(sheet.area(plot), CornerRadius::ZERO, Color32::from_rgb(238, 242, 232));
    for (room, r) in design.building.storeys[0].rooms.iter().zip(rooms_at(&design.trace, t)) {
        let area = sheet.area(r).shrink(1.0);
        painter.rect_filled(area, CornerRadius::same(2), pale(room.kind));
        painter.text(area.center(), Align2::CENTER_CENTER, &room.name, theme::bold(12.0), Color32::from_gray(60));
    }
}

/// The colour of a room on paper.
fn pale(kind: hrst_doc::RoomKind) -> Color32 {
    let c = hrst_geom::room_color(kind).map(|v| ((v * 0.55 + 0.45) * 255.0) as u8);
    Color32::from_rgb(c[0], c[1], c[2])
}

fn draw(painter: &Painter, sheet: &Sheet, marks: &[Mark], selected: Option<usize>, hovered: Option<usize>) {
    let rgb = |c: &[u8; 3]| Color32::from_rgb(c[0], c[1], c[2]);
    let list = |points: &[[f32; 2]]| points.iter().map(|p| sheet.place(*p)).collect::<Vec<_>>();
    for mark in marks {
        match mark {
            Mark::Fill { points, color, room } => {
                painter.add(Shape::convex_polygon(list(points), rgb(color), Stroke::NONE));
                let tint = match room {
                    Some(r) if Some(*r) == selected => 0.55,
                    Some(r) if Some(*r) == hovered => 0.22,
                    _ => continue,
                };
                painter.add(Shape::convex_polygon(list(points), theme::ACCENT.gamma_multiply(tint), Stroke::NONE));
            }
            Mark::Line { points, color, width, dashed } => {
                let stroke = Stroke::new((width * sheet.scale).max(0.8), rgb(color));
                if *dashed {
                    let (dash, gap) = ((140.0 * sheet.scale).max(3.0), (80.0 * sheet.scale).max(2.0));
                    painter.extend(Shape::dashed_line(&list(points), stroke, dash, gap));
                } else {
                    painter.line(list(points), stroke);
                }
            }
            Mark::Text { at, text, size, color, bold, turn } => {
                // Half sizes only, or zooming would fill the memory for letters.
                let size = (size * sheet.scale * 2.0).round() / 2.0;
                if size < SMALLEST {
                    continue;
                }
                let size = size.min(140.0);
                let font = if *bold { theme::bold(size) } else { FontId::proportional(size) };
                let letters = painter.layout_no_wrap(text.clone(), font, rgb(color));
                let corner = sheet.place(*at) - letters.size() / 2.0;
                let shape = TextShape::new(corner, letters, rgb(color));
                painter.add(shape.with_angle_and_anchor(turn.to_radians(), Align2::CENTER_CENTER));
            }
        }
    }
}

/// A plan small enough for a button: floors and walls only.
pub fn thumbnail(painter: &Painter, area: Rect, marks: &[Mark]) {
    let Some(Mark::Fill { points: plot, .. }) = marks.first() else { return };
    let range = |i: usize| {
        let (lo, hi) = (f32::INFINITY, f32::NEG_INFINITY);
        plot.iter().fold((lo, hi), |(lo, hi), p| (lo.min(p[i]), hi.max(p[i])))
    };
    let ((x0, x1), (y0, y1)) = (range(0), range(1));
    let sheet = Sheet {
        scale: (area.width() / (x1 - x0)).min(area.height() / (y1 - y0)),
        middle: [(x0 + x1) / 2.0, (y0 + y1) / 2.0],
        centre: area.center(),
    };
    for mark in marks {
        let Mark::Fill { points, color, .. } = mark else { continue };
        // The arrow to the north lies outside the plot.
        if points.iter().all(|p| p[0] >= x0 && p[0] <= x1 && p[1] >= y0 && p[1] <= y1) {
            let color = Color32::from_rgb(color[0], color[1], color[2]);
            let points = points.iter().map(|p| sheet.place(*p)).collect();
            painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
        }
    }
}

/// Rooms the AI has chosen but that have no place yet, as squares of the right size.
pub fn waiting_rooms(painter: &Painter, area: Rect, rooms: &[RoomSpec]) {
    let gap = 6.0;
    let sides: Vec<f32> = rooms.iter().map(|r| r.area_m2.clamp(1.0, 400.0).sqrt()).collect();
    // Fill rows until they get too long, and use the largest scale at which everything fits.
    let rows = |scale: f32| {
        let mut rows: Vec<(Vec<usize>, f32, f32)> = vec![];
        for (i, side) in sides.iter().enumerate() {
            let side = side * scale;
            match rows.last_mut() {
                Some((list, width, height)) if *width + gap + side <= area.width() => {
                    list.push(i);
                    (*width, *height) = (*width + gap + side, height.max(side));
                }
                _ => rows.push((vec![i], side, side)),
            }
        }
        rows
    };
    let tall = |rows: &[(Vec<usize>, f32, f32)]| rows.iter().map(|r| r.2 + gap).sum::<f32>() - gap;
    let mut scale = 34.0;
    while scale > 6.0 && tall(&rows(scale)) > area.height() {
        scale *= 0.93;
    }
    let rows = rows(scale);
    let mut y = area.center().y - tall(&rows) / 2.0;
    for (list, width, height) in rows {
        let mut x = area.center().x - width / 2.0;
        for i in list {
            let side = sides[i] * scale;
            let square = Rect::from_min_size(pos2(x, y + height - side), vec2(side, side));
            painter.rect_filled(square, CornerRadius::same(4), pale(rooms[i].kind));
            let name = painter.layout(rooms[i].name.clone(), theme::bold(12.0), Color32::from_gray(50), side - 6.0);
            if name.size().y < side {
                painter.galley(square.center() - name.size() / 2.0, name, Color32::BLACK);
            }
            x += side + gap;
        }
        y += height + gap;
    }
}

/// The room at a spot in mm.
fn room_at(marks: &[Mark], [x, y]: [f32; 2]) -> Option<usize> {
    marks.iter().find_map(|mark| match mark {
        Mark::Fill { points, room: Some(room), .. } => {
            let mut inside = false;
            for (i, a) in points.iter().enumerate() {
                let b = points[(i + 1) % points.len()];
                if (a[1] > y) != (b[1] > y) && x < a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1]) {
                    inside = !inside;
                }
            }
            inside.then_some(*room)
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sheet_turns_mm_into_points_and_back() {
        let sheet = Sheet { scale: 0.05, middle: [5000.0, 4000.0], centre: pos2(300.0, 200.0) };
        assert_eq!(sheet.place([5000.0, 4000.0]), pos2(300.0, 200.0));
        // North is up.
        assert_eq!(sheet.place([6000.0, 6000.0]), pos2(350.0, 100.0));
        let [x, y] = sheet.spot(pos2(350.0, 100.0));
        assert!((x - 6000.0).abs() < 0.1 && (y - 6000.0).abs() < 0.1);
    }

    #[test]
    fn clicks_find_the_room() {
        let square = |x: f32, room| Mark::Fill {
            points: vec![[x, 0.0], [x + 10.0, 0.0], [x + 10.0, 10.0], [x, 10.0]],
            color: [0; 3],
            room,
        };
        let marks = [square(0.0, None), square(0.0, Some(0)), square(10.0, Some(1))];
        assert_eq!(room_at(&marks, [5.0, 5.0]), Some(0));
        assert_eq!(room_at(&marks, [15.0, 5.0]), Some(1));
        assert_eq!(room_at(&marks, [25.0, 5.0]), None);
    }
}
