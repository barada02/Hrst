//! The conversation with the AI, and what it is doing right now.

use crate::project::{Entry, Project};
use crate::theme;
use crate::worker::{Run, Stage};
use eframe::egui::{
    self, Align, Button, CollapsingHeader, Color32, Frame, Id, Key, KeyboardShortcut, Layout, Margin, Modifiers, Panel,
    RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, vec2,
};
use hrst_doc::RoomSpec;
use hrst_geom::room_color;

/// Something to start from.
const BRIEFS: [(&str, &str); 3] = [
    (
        "A small house for two",
        "A small house for a couple on a 12 x 15 m plot with the street in the south. Kitchen and living room open \
         to each other, one bedroom with its own bathroom, and a study.",
    ),
    (
        "A family house",
        "A house for a family of five on a 17 x 15 m plot. Three bedrooms, one with its own bathroom, and a second \
         bathroom. The living room faces north to the garden, and the kitchen is next to the dining room.",
    ),
    (
        "3 BHK, facing east",
        "3 BHK on a 40 x 60 ft plot, street in the east. Pooja room in the north-east, kitchen in the south-east, \
         two bathrooms with one attached to the main bedroom, and a store next to the kitchen.",
    ),
];

/// What the client asked for by clicking or typing.
pub enum Wish {
    Send(String),
    Stop,
    /// Show another house.
    Show(usize),
    Settings,
    Example,
}

#[derive(Default)]
pub struct Chat {
    draft: String,
    /// Put the cursor into the text box as soon as it is there.
    focus: bool,
}

/// What the conversation is about.
pub struct Topic<'a> {
    pub project: &'a Project,
    pub run: Option<&'a Run>,
    /// The name of the model, if one is set up.
    pub model: Option<&'a str>,
    /// The example house is being made.
    pub busy: bool,
}

impl Chat {
    /// Puts text into the box, unless the client is already writing something else.
    pub fn suggest(&mut self, text: &str) {
        if self.draft.trim().is_empty() {
            self.draft = text.into();
        }
        self.focus = true;
    }

    pub fn show(&mut self, ui: &mut Ui, topic: &Topic, selected: &mut Option<usize>) -> Option<Wish> {
        let mut wish = None;
        if topic.model.is_some() {
            let frame = Frame::new().inner_margin(Margin { left: 12, right: 12, top: 8, bottom: 12 });
            Panel::bottom("message").frame(frame).resizable(false).show_separator_line(false).show(ui, |ui| {
                wish = self.message(ui, topic, selected);
            });
        }
        ScrollArea::vertical().id_salt("chat").auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
            let margin = Margin { left: 12, right: 14, top: 12, bottom: 4 };
            Frame::new().inner_margin(margin).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 8.0;
                let said = self.history(ui, topic);
                wish = said.or(wish.take());
            });
        });
        wish
    }

    fn history(&mut self, ui: &mut Ui, topic: &Topic) -> Option<Wish> {
        let mut wish = None;
        if topic.model.is_none() {
            theme::card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Connect a model first").font(theme::bold(14.5)));
                ui.label(theme::muted("Hrst works with the AI model you bring. Tell it where that model is."));
                if ui.add(theme::primary("Open settings")).clicked() {
                    wish = Some(Wish::Settings);
                }
            });
        }
        if topic.project.chat.is_empty() && topic.run.is_none() {
            wish = self.welcome(ui, topic).or(wish);
        }
        for entry in &topic.project.chat {
            match entry {
                Entry::Client(text) => client(ui, text),
                Entry::Answer(text) => {
                    ui.label(plain(text));
                }
                Entry::House(i) => {
                    if house(ui, topic.project, *i) {
                        wish = Some(Wish::Show(*i));
                    }
                }
                Entry::Trouble(text) => {
                    outlined(theme::BAD.gamma_multiply(0.6)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(plain(text));
                    });
                }
            }
        }
        if let Some(run) = topic.run {
            if live(ui, run) {
                wish = Some(Wish::Stop);
            }
            Run::keep_moving(ui.ctx());
        }
        wish
    }

    fn welcome(&mut self, ui: &mut Ui, topic: &Topic) -> Option<Wish> {
        let mut wish = None;
        ui.add_space(6.0);
        ui.heading("What shall we build?");
        ui.label(theme::muted(
            "Describe a one-storey house in your own words: rooms, sizes, sides, and what should be next to what.",
        ));
        if topic.model.is_some() {
            ui.add_space(2.0);
            theme::caption(ui, "Start from one of these");
            for (name, brief) in BRIEFS {
                let button = Button::new((RichText::new(name), egui::Atom::grow()));
                let button = button.min_size(vec2(ui.available_width(), 32.0));
                if ui.add(button).on_hover_text(brief).clicked() {
                    self.draft = brief.into();
                    self.focus = true;
                }
            }
        }
        ui.add_space(2.0);
        let label = if topic.busy { "Making it..." } else { "See an example house, no AI needed" };
        if ui.add_enabled(!topic.busy, egui::Link::new(label)).clicked() {
            wish = Some(Wish::Example);
        }
        wish
    }

    /// The box to write in.
    fn message(&mut self, ui: &mut Ui, topic: &Topic, selected: &mut Option<usize>) -> Option<Wish> {
        let mut wish = None;
        let room = selected.and_then(|i| topic.project.house()?.program.rooms.get(i));
        if let Some(room) = room {
            ui.horizontal(|ui| {
                ui.label(theme::muted("About").small());
                let chip = Button::new(RichText::new(format!("{}  ×", room.name)).small()).small();
                let help = "The AI will know that you mean this room. Click to let go of it.";
                if ui.add(chip).on_hover_text(help).clicked() {
                    *selected = None;
                }
            });
        }
        let id = Id::unique("message text");
        let new_line = KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter);
        let first = topic.project.houses.is_empty();
        let hint = if first { "Describe your house" } else { "Ask for a change, or ask a question" };
        let written = ScrollArea::vertical().id_salt("message").max_height(170.0).show(ui, |ui| {
            let edit = TextEdit::multiline(&mut self.draft)
                .id(id)
                .hint_text(hint)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .margin(Margin::symmetric(10, 8))
                .return_key(new_line);
            ui.add(edit)
        });
        let edit = written.inner;
        if std::mem::take(&mut self.focus) {
            edit.request_focus();
        }
        let enter = edit.has_focus() && ui.input(|i| i.key_pressed(Key::Enter) && i.modifiers.is_none());
        let ready = topic.run.is_none() && !self.draft.trim().is_empty();
        ui.horizontal(|ui| {
            // The part after the last slash is what people call the model.
            let model = topic.model.unwrap_or_default();
            let short = model.rsplit('/').next().unwrap_or(model);
            let send_space = 74.0;
            let name = Button::new(theme::muted(short).small()).frame(false).truncate();
            let area = vec2(ui.available_width() - send_space, ui.spacing().interact_size.y);
            ui.allocate_ui_with_layout(area, Layout::left_to_right(Align::Center), |ui| {
                ui.set_width(area.x);
                if ui.add(name).on_hover_text(format!("{model}\nClick to change")).clicked() {
                    wish = Some(Wish::Settings);
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let help = "Enter sends, Shift+Enter starts a new line";
                let send = ui.add_enabled(ready, theme::primary("Send")).on_hover_text(help);
                if ready && (send.clicked() || enter) {
                    wish = Some(Wish::Send(std::mem::take(&mut self.draft).trim().into()));
                }
            });
        });
        wish
    }
}

fn client(ui: &mut Ui, text: &str) {
    ui.add_space(4.0);
    theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(text);
    });
}

/// A house in the conversation. Returns true if the client wants to see it.
fn house(ui: &mut Ui, project: &Project, i: usize) -> bool {
    let Some(house) = project.houses.get(i) else { return false };
    let shown = project.shown.is_some_and(|(h, _)| h == i);
    let mut wanted = false;
    let edge = if shown { theme::ACCENT.gamma_multiply(0.7) } else { theme::EDGE };
    outlined(edge).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("House {}", i + 1)).font(theme::bold(14.5)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if shown {
                    ui.label(theme::muted("On screen").small());
                } else {
                    wanted = ui.button("Show").clicked();
                }
            });
        });
        let (rooms, layouts) = (house.program.rooms.len(), house.designs.len());
        let failed = house.designs.first().map_or(0, |d| d.report.failures().count());
        ui.label(theme::muted(format!("{}, {}", count(rooms, "room"), count(layouts, "layout"))));
        if failed == 0 {
            ui.colored_label(theme::GOOD, "Every check passes");
        } else {
            ui.colored_label(theme::BAD, format!("{} not right yet", count(failed, "thing")));
        }
        for text in &house.program.unsupported {
            ui.colored_label(theme::WARN, format!("Not possible yet: {}", plain(text)));
        }
        if !house.program.assumptions.is_empty() {
            let title = theme::muted(count(house.program.assumptions.len(), "assumption"));
            CollapsingHeader::new(title).id_salt(("assumed", i)).default_open(true).show(ui, |ui| {
                for text in &house.program.assumptions {
                    ui.label(theme::muted(plain(text)));
                }
            });
        }
        if !house.story.is_empty() {
            CollapsingHeader::new(theme::muted("How it was made")).id_salt(("story", i)).show(ui, |ui| {
                for line in &house.story {
                    ui.label(theme::muted(line));
                }
            });
        }
    });
    wanted
}

fn outlined(color: Color32) -> Frame {
    Frame::new().stroke(Stroke::new(1.0, color)).corner_radius(8).inner_margin(10)
}

/// What the AI is doing now. Returns true if the client wants it to stop.
fn live(ui: &mut Ui, run: &Run) -> bool {
    let mut stop = false;
    theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 5.0;
        ui.horizontal(|ui| {
            let (dot, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
            let beat = ui.input(|i| (i.time * 4.0).sin() as f32 * 0.5 + 0.5);
            ui.painter().circle_filled(dot.center(), 4.0, theme::ACCENT.gamma_multiply(0.35 + 0.65 * beat));
            let doing = match run.stage {
                Stage::Waiting => "Waiting for the model",
                Stage::Thinking => "The model is thinking",
                Stage::Writing if run.rooms.is_empty() => "The model is writing",
                Stage::Writing => "Choosing rooms",
                Stage::Arranging => "Arranging the rooms",
            };
            ui.label(RichText::new(doing).font(theme::bold(13.5)));
            ui.label(theme::muted(format!("{:.0} s", run.seconds())));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| stop = ui.button("Stop").clicked());
        });
        for line in &run.story {
            ui.label(theme::muted(line));
        }
        if run.stage == Stage::Thinking {
            ui.label(theme::muted(last_words(&run.thinking, 220)).small());
        }
        if !run.words.trim().is_empty() {
            ui.label(plain(run.words.trim()));
        }
        if !run.rooms.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
                for room in &run.rooms {
                    room_chip(ui, room);
                }
            });
        }
    });
    stop
}

fn room_chip(ui: &mut Ui, room: &RoomSpec) {
    let dot = RichText::new("■").color(color(room.kind)).small();
    let text = RichText::new(format!("{}  {:.0} m²", room.name, room.area_m2)).small();
    ui.add(Button::new((dot, text)).fill(theme::BACK).small().sense(Sense::hover()));
}

/// The colour a kind of room has everywhere in the app.
pub fn color(kind: hrst_doc::RoomKind) -> Color32 {
    let c = room_color(kind).map(|v| (v * 255.0) as u8);
    Color32::from_rgb(c[0], c[1], c[2])
}

/// "1 room", "2 rooms".
pub fn count(n: usize, what: &str) -> String {
    if n == 1 { format!("1 {what}") } else { format!("{n} {what}s") }
}

/// Models like to write bold text and code, which would only show as signs here.
fn plain(text: &str) -> String {
    text.replace("**", "").replace('`', "")
}

/// The end of a text, starting with a whole word.
fn last_words(text: &str, most: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let length = text.chars().count();
    if length <= most {
        return text;
    }
    let end: String = text.chars().skip(length - most).collect();
    let start = end.find(' ').map_or(0, |i| i + 1);
    format!("... {}", &end[start..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_thoughts_are_cut_between_words() {
        assert_eq!(last_words("a short\n thought", 20), "a short thought");
        assert_eq!(last_words("the kitchen faces the garden", 15), "... the garden");
        assert_eq!(last_words("größere Küche für Gäste", 8), "... Gäste");
    }

    #[test]
    fn counts_in_words() {
        assert_eq!([0, 1, 12].map(|n| count(n, "room")), ["0 rooms", "1 room", "12 rooms"]);
        assert_eq!(plain("The **kitchen** is `10 m²`"), "The kitchen is 10 m²");
    }
}
