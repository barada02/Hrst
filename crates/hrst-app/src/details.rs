//! Facts about the house on the screen, or about one of its rooms.

use crate::chat::{color, count};
use crate::project::{Design, House, Project};
use crate::theme;
use eframe::egui::{Align, Button, CollapsingHeader, Grid, Layout, RichText, ScrollArea, Ui, vec2};
use hrst_doc::{OpeningKind, Side};
use hrst_solve::{Check, check::Facts};

pub fn show(ui: &mut Ui, project: &Project, selected: &mut Option<usize>) {
    let (Some(house), Some(design), Some((h, layout))) = (project.house(), project.design(), project.shown) else {
        return;
    };
    ScrollArea::vertical().id_salt("details").auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        // Another layout can have fewer rooms than the last one, if it is another house.
        match selected.filter(|&i| i < house.program.rooms.len()) {
            Some(room) => one_room(ui, house, design, room, selected),
            None => overview(ui, house, design, (h, layout), selected),
        }
        ui.add_space(12.0);
    });
}

fn metres(mm: i32) -> f64 {
    mm as f64 / 1000.0
}

fn overview(ui: &mut Ui, house: &House, design: &Design, (h, layout): (usize, usize), selected: &mut Option<usize>) {
    let s = &design.building.storeys[0];
    let facts = Facts::new(s);
    ui.heading(format!("House {}", h + 1));
    ui.label(theme::muted(format!("Layout {} of {}", layout + 1, house.designs.len())));
    ui.add_space(4.0);

    let (size, plot) = (s.bounds(), design.building.plot);
    let total: f64 = (0..s.rooms.len()).map(|i| facts.area(i)).sum();
    Grid::new("house").num_columns(2).spacing(vec2(14.0, 5.0)).show(ui, |ui| {
        let across = |x: i32, y: i32| format!("{:.1} × {:.1} m", metres(x), metres(y));
        row(ui, "Outside", &across(size.x1 - size.x0, size.y1 - size.y0));
        row(ui, "Plot", &across(plot.x1 - plot.x0, plot.y1 - plot.y0));
        row(ui, "Rooms", &format!("{total:.0} m² in total"));
        row(ui, "Street", side_name(design.building.street));
    });

    ui.add_space(8.0);
    theme::caption(ui, "Rooms");
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        for (i, room) in s.rooms.iter().enumerate() {
            let failed = design.report.failures().any(|c| c.rooms.contains(&i));
            let name = if failed { RichText::new(&room.name).color(theme::BAD) } else { RichText::new(&room.name) };
            let button = Button::selectable(false, (RichText::new("■").color(color(room.kind)), name))
                .right_text(theme::muted(format!("{:.1} m²", facts.area(i))))
                .min_size(vec2(ui.available_width(), 24.0));
            if ui.add(button).clicked() {
                *selected = Some(i);
            }
        }
    });

    ui.add_space(8.0);
    theme::caption(ui, "Checks");
    checks(ui, design.report.checks.iter().collect());
    list(ui, "Not possible yet", &house.program.unsupported);
    list(ui, "Assumed", &house.program.assumptions);
}

fn one_room(ui: &mut Ui, house: &House, design: &Design, i: usize, selected: &mut Option<usize>) {
    let s = &design.building.storeys[0];
    let facts = Facts::new(s);
    let (Some(room), Some(spec)) = (s.rooms.get(i), house.program.rooms.get(i)) else { return };
    ui.horizontal(|ui| {
        ui.heading(&room.name);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("×").on_hover_text("Back to the whole house (Esc)").clicked() {
                *selected = None;
            }
        });
    });
    ui.horizontal(|ui| {
        ui.label(RichText::new("■").color(color(room.kind)));
        ui.label(theme::muted(room.kind.to_string()));
    });
    ui.add_space(4.0);

    let area = facts.area(i);
    let (w, d) = facts.face(i).map_or((0, 0), |f| s.net_size(f));
    let sides: Vec<&str> = Side::ALL.into_iter().filter(|&side| facts.faces_side(i, side)).map(side_name).collect();
    let glass: f64 = facts
        .openings_of(i)
        .filter(|(o, _)| o.kind == OpeningKind::Window)
        .map(|(o, _)| metres(o.width) * metres(o.height))
        .sum();
    let sides = if sides.is_empty() { "None".into() } else { sides.join(", ") };
    let share = glass / area.max(0.01) * 100.0;
    let windows = if glass > 0.0 { format!("{glass:.1} m², {share:.0}% of floor") } else { "None".into() };
    Grid::new("room").num_columns(2).spacing(vec2(14.0, 5.0)).show(ui, |ui| {
        row(ui, "Area", &format!("{area:.1} m²"));
        row(ui, "Asked for", &format!("{:.1} m²", spec.area_m2));
        row(ui, "Size", &format!("{:.2} × {:.2} m", metres(w), metres(d)));
        row(ui, "Outside walls", &sides);
        row(ui, "Windows", &windows);
    });

    let next: Vec<usize> = (0..s.rooms.len()).filter(|&j| facts.ways(i, j).next().is_some()).collect();
    if !next.is_empty() {
        ui.add_space(8.0);
        theme::caption(ui, "Opens into");
        ui.horizontal_wrapped(|ui| {
            for j in next {
                if ui.button(&s.rooms[j].name).clicked() {
                    *selected = Some(j);
                }
            }
        });
    }

    ui.add_space(8.0);
    theme::caption(ui, "Checks");
    checks(ui, design.report.checks.iter().filter(|c| c.rooms.contains(&i)).collect());
}

fn row(ui: &mut Ui, name: &str, value: &str) {
    ui.label(theme::muted(name));
    ui.label(value);
    ui.end_row();
}

fn side_name(side: Side) -> &'static str {
    match side {
        Side::North => "North",
        Side::East => "East",
        Side::South => "South",
        Side::West => "West",
    }
}

/// What failed in full, and the rest on request.
fn checks(ui: &mut Ui, checks: Vec<&Check>) {
    let failed: Vec<_> = checks.iter().filter(|c| !c.ok).collect();
    if failed.is_empty() {
        ui.colored_label(theme::GOOD, format!("All {} pass", count(checks.len(), "check")));
    } else {
        ui.colored_label(theme::BAD, format!("{} of {} fail", failed.len(), count(checks.len(), "check")));
        for c in failed {
            ui.colored_label(theme::BAD, sentence(c));
        }
    }
    CollapsingHeader::new(theme::muted("See what was checked")).show(ui, |ui| {
        for c in checks.iter().filter(|c| c.ok) {
            ui.label(theme::muted(sentence(c)).small());
        }
    });
}

fn sentence(c: &Check) -> String {
    let mut rule = c.rule.chars();
    let first = rule.next().map(|f| f.to_uppercase().to_string()).unwrap_or_default();
    format!("{first}{}: {}", rule.as_str(), c.detail)
}

fn list(ui: &mut Ui, title: &str, texts: &[String]) {
    if texts.is_empty() {
        return;
    }
    ui.add_space(8.0);
    theme::caption(ui, title);
    for text in texts {
        ui.label(theme::muted(text));
    }
}
