//! The 3D view: the picture, moving around in it, and what is written on top.

use crate::camera::{Camera, Pose};
use crate::gpu::{Look, Renderer};
use crate::project::Design;
use crate::reveal::{Phase, rooms_at};
use crate::scene::{House, Scene, blocks};
use crate::theme;
use eframe::egui::emath::GuiRounding;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Id, Key, PointerButton, Pos2, Rect, Sense, Slider, Stroke,
    TextureId, Ui, pos2, vec2,
};
use hrst_doc::{Building, RoomKind, Side};

/// Radians turned for every point the hand moves.
const TURN: f32 = 0.008;

pub struct View3d {
    gpu: Renderer,
    camera: Camera,
    /// The plot and the street the camera was set up for.
    place: Option<(hrst_doc::Rect, Side)>,
    /// How much of the walls to show, in metres.
    walls: f32,
    names: bool,
    shown: Shown,
    /// Counts the scenes, to know when the picture is out of date.
    scenes: u64,
    picture: Option<(Shot, TextureId)>,
    /// The client has found out how to move around.
    moved: bool,
}

/// What is on the graphics card.
enum Shown {
    Nothing,
    /// A moment of the search.
    Search,
    House { design: u64, cut: i32, house: Box<Result<House, String>> },
}

/// Everything the picture depends on.
#[derive(Clone, Copy, PartialEq)]
struct Shot {
    scene: u64,
    size: [u32; 2],
    look: Look,
}

fn plot_size(b: &Building) -> [f32; 2] {
    [(b.plot.x1 - b.plot.x0) as f32 / 1000.0, (b.plot.y1 - b.plot.y0) as f32 / 1000.0]
}

impl View3d {
    pub fn new(gpu: Renderer) -> View3d {
        View3d {
            gpu,
            camera: Camera::at(Pose::from_street(Side::South, [14.0, 12.0], 1.5)),
            place: None,
            walls: 1.2,
            names: true,
            shown: Shown::Nothing,
            scenes: 0,
            picture: None,
            moved: false,
        }
    }

    /// The buttons that belong to this view, from right to left.
    pub fn tools(&mut self, ui: &mut Ui, design: &Design) {
        let (street, plot) = (design.building.street, plot_size(&design.building));
        let aspect = self.aspect();
        // Letters typed into the chat are not meant for the camera.
        let pressed = |ui: &Ui, key| !ui.ctx().egui_wants_keyboard_input() && ui.input(|i| i.key_pressed(key));
        if ui.button("Top").on_hover_text("Look straight down (T)").clicked() || pressed(ui, Key::T) {
            self.camera.go(Pose::from_above(plot, aspect));
        }
        let street_button = ui.button("Street").on_hover_text("See the whole house from the street (F)");
        if street_button.clicked() || pressed(ui, Key::F) {
            self.camera.go(Pose::from_street(street, plot, aspect));
        }
        ui.toggle_value(&mut self.names, "Names").on_hover_text("Show the name and size of every room");
        let height = design.building.storeys[0].height as f32 / 1000.0;
        self.walls = self.walls.min(height);
        ui.spacing_mut().slider_width = 90.0;
        ui.add(Slider::new(&mut self.walls, 0.1..=height).show_value(false))
            .on_hover_text(format!("Walls are cut at {:.1} m, so that you can look inside", self.walls));
        ui.label(theme::muted("Walls"));
    }

    fn aspect(&self) -> f32 {
        self.picture.as_ref().map_or(1.5, |(shot, _)| shot.size[0] as f32 / shot.size[1] as f32)
    }

    /// Makes sure the right things are on the graphics card.
    fn load(&mut self, design: &Design, phase: Phase, aspect: f32) {
        let b = &design.building;
        if self.place != Some((b.plot, b.street)) {
            // Another plot: look at all of it. Otherwise keep the view, to compare layouts.
            self.camera = Camera::at(Pose::from_street(b.street, plot_size(b), aspect));
            self.place = Some((b.plot, b.street));
        }
        if let Phase::Search(t) = phase {
            let kinds: Vec<RoomKind> = b.storeys[0].rooms.iter().map(|r| r.kind).collect();
            self.gpu.load(&blocks(&b.plot, &kinds, &rooms_at(&design.trace, t)));
            self.scenes += 1;
            self.shown = Shown::Search;
            return;
        }
        let want = ((self.walls * 20.0).round() * 50.0) as i32;
        if matches!(&self.shown, Shown::House { design: id, cut, .. } if (*id, *cut) == (design.id, want)) {
            return;
        }
        let house = House::new(b, want.max(100));
        match &house {
            Ok(house) => self.gpu.load(&house.scene),
            Err(_) => self.gpu.load(&Scene { plot: plot_size(b), ..Scene::default() }),
        }
        self.scenes += 1;
        self.shown = Shown::House { design: design.id, cut: want, house: Box::new(house) };
    }

    fn house(&self) -> Option<&House> {
        let Shown::House { house, .. } = &self.shown else { return None };
        (**house).as_ref().ok()
    }

    /// Why the house cannot be shown.
    fn trouble(&self) -> Option<&String> {
        let Shown::House { house, .. } = &self.shown else { return None };
        (**house).as_ref().err()
    }

    pub fn show(&mut self, ui: &mut Ui, design: &Design, phase: Phase, selected: &mut Option<usize>) {
        let (rect, hand) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let scale = ui.pixels_per_point();
        // One pixel of the picture for one pixel of the screen, or it would be blurred.
        let rect = rect.round_to_pixels(scale);
        let size = [rect.width(), rect.height()].map(|v| (v * scale).round().max(1.0) as u32);
        let aspect = size[0] as f32 / size[1] as f32;
        self.load(design, phase, aspect);

        // From points on the screen to (-1, -1) bottom left and (1, 1) top right.
        let (middle, half) = (rect.center(), rect.size() / 2.0);
        let at = |p: Pos2| [(p.x - middle.x) / half.x, (middle.y - p.y) / half.y];
        self.follow_hand(ui, &hand, &at, aspect);
        if self.camera.step(ui.input(|i| i.stable_dt)) {
            ui.ctx().request_repaint();
        }

        let pose = self.camera.now;
        let under = |p: Pos2| self.house()?.pick(pose.eye(), pose.ray(at(p), aspect));
        let hovered = hand.hover_pos().filter(|_| !hand.dragged()).and_then(under);
        if hand.clicked() {
            *selected = hand.interact_pointer_pos().and_then(under);
        }
        if hovered.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }

        let rise = if let Phase::Rise(h) = phase { h } else { 1.0 };
        let look = Look { pose, rise, selected: *selected, hovered, accent: theme::ACCENT };
        let shot = Shot { scene: self.scenes, size, look };
        let id = match self.picture {
            Some((old, id)) if old == shot => id,
            _ => self.gpu.draw(size, &look),
        };
        self.picture = Some((shot, id));

        let mut painter = ui.painter_at(rect);
        painter.image(id, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        if let Some(why) = self.trouble() {
            let text = format!("This house cannot be shown in 3D.\n{why}");
            painter.text(middle, Align2::CENTER_CENTER, text, FontId::proportional(14.0), theme::TEXT);
        }
        compass(&painter, rect, pose.yaw);
        if !self.moved && phase == Phase::Done {
            let hint = "Drag to turn, right-drag to move, scroll to zoom, click a room";
            let below = rect.center_bottom() - vec2(0.0, 18.0);
            painter.text(below, Align2::CENTER_CENTER, hint, FontId::proportional(12.5), theme::MUTED);
        }

        // Names appear once the walls stand.
        let visible = ui.ctx().animate_bool_with_time(Id::unique("room names"), phase == Phase::Done, 0.25);
        painter.set_opacity(visible);
        let place = |p| pose.project(p, aspect).map(|[x, y]| middle + vec2(x * half.x, -y * half.y));
        self.labels(&painter, place, *selected, hovered);
    }

    fn follow_hand(&mut self, ui: &Ui, hand: &egui::Response, at: &impl Fn(Pos2) -> [f32; 2], aspect: f32) {
        let step = hand.drag_delta();
        let shift = ui.input(|i| i.modifiers.shift);
        let slides = [PointerButton::Secondary, PointerButton::Middle].iter().any(|b| hand.dragged_by(*b));
        if slides || (hand.dragged() && shift) {
            if let Some(to) = hand.interact_pointer_pos() {
                self.camera.hold(|pose| pose.slide(at(to - step), at(to), aspect));
                self.moved = true;
            }
        } else if hand.dragged() && step != egui::Vec2::ZERO {
            self.camera.hold(|pose| pose.turn(step.x * TURN, step.y * TURN));
            self.moved = true;
        }
        if let Some(p) = hand.hover_pos() {
            // Two fingers on a touchpad pinch, a wheel scrolls.
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta()));
            let factor = (-scroll * 0.0035).exp() / pinch.max(0.01);
            if factor != 1.0 {
                self.camera.hold(|pose| pose.zoom(factor, at(p), aspect));
                self.moved = true;
            }
        }
    }

    /// Room names, the important ones first. Those that would cover another one are left out.
    fn labels(
        &self,
        painter: &egui::Painter,
        place: impl Fn([f32; 3]) -> Option<Pos2>,
        selected: Option<usize>,
        hovered: Option<usize>,
    ) {
        let Some(house) = self.house() else { return };
        let marked = |room: usize| Some(room) == selected || Some(room) == hovered;
        let mut labels: Vec<_> = house.labels.iter().filter(|l| self.names || marked(l.room)).collect();
        labels.sort_by(|a, b| marked(b.room).cmp(&marked(a.room)).then(b.area.total_cmp(&a.area)));
        let mut taken: Vec<Rect> = vec![];
        for label in labels {
            let Some(spot) = place(label.at) else { continue };
            let color = if Some(label.room) == selected { theme::BACK } else { Color32::WHITE };
            let name = painter.layout_no_wrap(label.name.clone(), theme::bold(13.0), color);
            let area = format!("{:.1} m²", label.area);
            let area = painter.layout_no_wrap(area, FontId::proportional(12.0), color.gamma_multiply(0.8));
            let inside = vec2(name.size().x.max(area.size().x), name.size().y + area.size().y);
            let pill = Rect::from_center_size(spot, inside + vec2(14.0, 6.0));
            if taken.iter().any(|t| t.intersects(pill)) {
                continue;
            }
            let fill = if Some(label.room) == selected { theme::ACCENT } else { Color32::from_black_alpha(150) };
            painter.rect_filled(pill, CornerRadius::same(6), fill);
            let left = |width: f32| spot.x - width / 2.0;
            painter.galley(pos2(left(name.size().x), pill.top() + 3.0), name.clone(), color);
            painter.galley(pos2(left(area.size().x), pill.top() + 3.0 + name.size().y), area, color);
            taken.push(pill.expand(2.0));
        }
    }

    /// The picture as it is on the screen, but sharper. Returns its size and its pixels.
    pub fn export(&mut self, design: &Design) -> Result<([u32; 2], Vec<u8>), String> {
        let aspect = self.aspect();
        self.load(design, Phase::Done, aspect);
        if let Some(why) = self.trouble() {
            return Err(why.clone());
        }
        let long = 2400.0;
        let size = if aspect > 1.0 { [long, long / aspect] } else { [long * aspect, long] };
        let size = size.map(|v| v.round().max(1.0) as u32);
        let look = Look { pose: self.camera.now, rise: 1.0, selected: None, hovered: None, accent: theme::ACCENT };
        Ok((size, self.gpu.pixels(size, &look)?))
    }
}

fn compass(painter: &egui::Painter, view: Rect, yaw: f32) {
    let middle = view.left_bottom() + vec2(34.0, -34.0);
    let north = vec2(yaw.sin(), -yaw.cos());
    painter.circle(middle, 21.0, Color32::from_black_alpha(110), Stroke::new(1.0, theme::EDGE));
    let side = vec2(-north.y, north.x) * 4.5;
    let needle = vec![middle + north * 10.0, middle + side - north * 9.0, middle - side - north * 9.0];
    painter.add(egui::Shape::convex_polygon(needle, theme::MUTED, Stroke::NONE));
    painter.text(middle + north * 15.5, Align2::CENTER_CENTER, "N", theme::bold(10.0), theme::TEXT);
}
