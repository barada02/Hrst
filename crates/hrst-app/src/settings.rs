//! Which model to use, and the page where the client chooses it.
//!
//! The address and the model go into a small file. The key goes into the
//! password store of the system, under the address of the server it is for,
//! so it can never be sent to another one.

use crate::project::data_folder;
use crate::theme;
use crate::worker::Job;
use eframe::egui::{Button, Margin, RichText, ScrollArea, TextEdit, Ui};
use hrst_agent::{Client, Probe, Settings};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Servers that follow OpenAI's interface.
const SERVERS: [(&str, &str); 10] = [
    ("OpenAI", "https://api.openai.com/v1"),
    ("OpenRouter", "https://openrouter.ai/api/v1"),
    ("Fireworks", "https://api.fireworks.ai/inference/v1"),
    ("Groq", "https://api.groq.com/openai/v1"),
    ("Together", "https://api.together.xyz/v1"),
    ("Mistral", "https://api.mistral.ai/v1"),
    ("DeepSeek", "https://api.deepseek.com/v1"),
    ("Google Gemini", "https://generativelanguage.googleapis.com/v1beta/openai"),
    ("Ollama, on this computer", "http://localhost:11434/v1"),
    ("LM Studio, on this computer", "http://localhost:1234/v1"),
];

const STORE: &str = if cfg!(windows) {
    "Windows Credential Manager"
} else if cfg!(target_os = "macos") {
    "macOS Keychain"
} else {
    "system keyring"
};

#[derive(Serialize, Deserialize)]
struct Saved {
    base_url: String,
    model: String,
}

/// A key that does not have to be typed again.
struct Known {
    key: String,
    /// In the password store, rather than in a `.env` file.
    stored: bool,
}

pub struct SettingsPage {
    now: Option<Settings>,
    /// Saved here in the app, rather than read from a `.env` file.
    saved: bool,
    env: Option<Settings>,

    url: String,
    model: String,
    /// What has been typed. Empty to use the known key.
    key: String,
    known: Option<Known>,

    listing: Option<Job<Result<Vec<String>, String>>>,
    names: Vec<String>,
    filter: String,
    testing: Option<Job<Result<Probe, String>>>,
    /// Good or bad news, shown under the buttons.
    news: Option<(bool, String)>,
}

fn file() -> PathBuf {
    data_folder().join("settings.json")
}

/// The address of a server, written in one way only.
fn server(url: &str) -> &str {
    url.trim().trim_end_matches('/').trim_end_matches("/chat/completions").trim_end_matches('/')
}

fn entry(url: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new("Hrst", server(url)).map_err(|e| e.to_string())
}

/// Whether nobody on the way could read a key sent to this address.
fn private(url: &str) -> bool {
    let Some(rest) = url.trim().strip_prefix("http://") else { return true };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or("");
    if host.starts_with("[::1]") {
        return true;
    }
    let host = host.split(':').next().unwrap_or("");
    match host.parse::<std::net::Ipv4Addr>() {
        Ok(ip) => ip.is_loopback() || ip.is_private(),
        Err(_) => host == "localhost" || host.ends_with(".localhost"),
    }
}

impl SettingsPage {
    pub fn load() -> SettingsPage {
        let saved = std::fs::read_to_string(file()).ok().and_then(|text| serde_json::from_str::<Saved>(&text).ok());
        let env = Settings::from_env().ok();
        let mut page = SettingsPage {
            now: None,
            saved: saved.is_some(),
            url: String::new(),
            model: String::new(),
            key: String::new(),
            known: None,
            listing: None,
            names: vec![],
            filter: String::new(),
            testing: None,
            news: None,
            env,
        };
        // Everything comes from one place. Mixing them could send a key to the wrong server.
        let start = saved
            .map(|s| (s.base_url, s.model))
            .or_else(|| page.env.as_ref().map(|e| (e.base_url.clone(), e.model.clone())));
        if let Some((url, model)) = start {
            (page.url, page.model) = (url, model);
            page.look_up_key();
            page.now = Some(page.form()).filter(|s| s.problem().is_none());
        }
        page
    }

    /// The settings in use, if there are any.
    pub fn now(&self) -> Option<&Settings> {
        self.now.as_ref()
    }

    /// Finds the key that belongs to the address in the form.
    fn look_up_key(&mut self) {
        let url = server(&self.url).to_string();
        let stored = entry(&url).ok().filter(|_| !url.is_empty()).and_then(|e| e.get_password().ok());
        let from_env = || self.env.as_ref().filter(|e| server(&e.base_url) == url)?.api_key.clone();
        self.known = match stored {
            Some(key) => Some(Known { key, stored: true }),
            None => from_env().map(|key| Known { key, stored: false }),
        };
    }

    /// The settings as the form has them.
    fn form(&self) -> Settings {
        let typed = self.key.trim();
        let api_key = if typed.is_empty() { self.known.as_ref().map(|k| k.key.clone()) } else { Some(typed.into()) };
        Settings { base_url: server(&self.url).into(), model: self.model.trim().into(), api_key }
    }

    fn problem(&self) -> Option<&'static str> {
        if !self.key.trim().chars().all(|c| c.is_ascii_graphic()) {
            return Some("the key has characters in it that cannot be right");
        }
        self.form().problem()
    }

    fn save(&mut self) -> Result<(), String> {
        let form = self.form();
        let kept = |k: &Known| k.stored && Some(&k.key) == form.api_key.as_ref();
        if let Some(key) = &form.api_key
            && !self.known.as_ref().is_some_and(kept)
        {
            entry(&form.base_url)?.set_password(key).map_err(|e| format!("could not keep the key: {e}"))?;
        }
        let saved = Saved { base_url: form.base_url.clone(), model: form.model.clone() };
        let text = serde_json::to_string_pretty(&saved).map_err(|e| e.to_string())?;
        let fail = |e: std::io::Error| format!("could not save the settings: {e}");
        std::fs::create_dir_all(data_folder()).map_err(fail)?;
        std::fs::write(file(), text).map_err(fail)?;
        (self.url, self.model) = (form.base_url.clone(), form.model.clone());
        self.key.clear();
        self.saved = true;
        self.now = Some(form);
        self.look_up_key();
        Ok(())
    }

    fn forget_key(&mut self) {
        match entry(&self.url).and_then(|e| e.delete_credential().map_err(|e| e.to_string())) {
            Ok(()) => {
                self.look_up_key();
                // The server in use loses it too.
                if let Some(now) = self.now.as_mut().filter(|now| server(&now.base_url) == server(&self.url)) {
                    now.api_key = self.known.as_ref().map(|k| k.key.clone());
                }
                self.news = Some((true, format!("The key is gone from the {STORE}.")));
            }
            Err(e) => self.news = Some((false, format!("Could not remove the key: {e}"))),
        }
    }

    fn collect(&mut self) {
        if let Some(result) = self.listing.as_ref().and_then(Job::poll) {
            self.listing = None;
            match result.flatten() {
                Ok(names) if names.is_empty() => self.news = Some((false, "The server lists no models.".into())),
                Ok(names) => {
                    self.names = names;
                    self.filter.clear();
                }
                Err(e) => self.news = Some((false, format!("Could not list the models: {e}"))),
            }
        }
        if let Some(result) = self.testing.as_ref().and_then(Job::poll) {
            self.testing = None;
            self.news = Some(match result.flatten() {
                Ok(probe) => (true, describe(&probe)),
                Err(e) => (false, format!("It does not work: {e}")),
            });
        }
    }

    /// Shows the page. Returns true when other settings have come into use.
    pub fn show(&mut self, ui: &mut Ui) -> bool {
        self.collect();
        let mut changed = false;
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let width = (ui.available_width() - 48.0).min(560.0);
            let left = ((ui.available_width() - width) / 2.0).max(0.0);
            ui.horizontal_top(|ui| {
                ui.add_space(left);
                ui.vertical(|ui| {
                    ui.set_width(width);
                    changed = self.page(ui);
                });
            });
        });
        changed
    }

    fn page(&mut self, ui: &mut Ui) -> bool {
        ui.add_space(28.0);
        ui.heading("Your model");
        ui.label(theme::muted(
            "Hrst works with any server that follows OpenAI's interface. What you write goes to this server and \
             nowhere else.",
        ));
        if !self.saved && self.now.is_some() {
            ui.label(theme::muted("Right now these settings come from your .env file."));
        }

        let gap = |ui: &mut Ui| ui.add_space(14.0);
        gap(ui);
        theme::caption(ui, "Server address");
        let before = server(&self.url).to_string();
        ui.horizontal(|ui| {
            let menu = 88.0;
            let width = ui.available_width() - menu;
            ui.add(field(&mut self.url).desired_width(width - 28.0).hint_text("https://api.openai.com/v1"));
            ui.menu_button("Choose", |ui| {
                for (name, url) in SERVERS {
                    if ui.button(name).on_hover_text(url).clicked() {
                        self.url = url.into();
                    }
                }
            });
        });
        if before != server(&self.url) {
            // Whatever we knew was about another server.
            self.look_up_key();
            (self.listing, self.testing, self.news) = (None, None, None);
            self.names.clear();
        }

        gap(ui);
        theme::caption(ui, "API key");
        let hint = match &self.known {
            Some(k) if k.stored => format!("Kept in the {STORE}. Type to replace it"),
            Some(_) => "Taken from your .env file".into(),
            None => "Leave empty if the server needs none".into(),
        };
        ui.add(field(&mut self.key).password(true).desired_width(f32::INFINITY).hint_text(hint));
        ui.horizontal(|ui| {
            ui.label(theme::muted(format!("Saved in the {STORE}, for this address only.")).small());
            if self.known.as_ref().is_some_and(|k| k.stored) && ui.link(RichText::new("Remove it").small()).clicked() {
                self.forget_key();
            }
        });
        if !private(&self.url) && self.form().api_key.is_some() {
            let warning = "This address starts with http://, so others on the way could read your key.";
            ui.colored_label(theme::WARN, warning);
        }

        gap(ui);
        theme::caption(ui, "Model");
        ui.horizontal(|ui| {
            let width = ui.available_width() - 116.0;
            ui.add(field(&mut self.model).desired_width(width - 28.0).hint_text("The name of the model"));
            let busy = self.listing.is_some();
            let label = if busy { "Asking..." } else { "List models" };
            let form = self.form();
            // Listing works before a model is chosen, so only the address matters.
            let ready = !busy && Settings { model: "any".into(), ..form.clone() }.problem().is_none();
            if ui.add_enabled(ready, Button::new(label)).clicked() {
                self.names.clear();
                self.news = None;
                self.listing = Some(Job::start(ui.ctx(), move || Client::new(form).models()));
            }
        });
        self.model_list(ui);

        gap(ui);
        let problem = self.problem();
        let mut changed = false;
        ui.horizontal(|ui| {
            let new = !self.saved || self.now.as_ref() != Some(&self.form());
            if ui.add_enabled(problem.is_none() && new, theme::primary("Save")).clicked() {
                match self.save() {
                    Ok(()) => {
                        changed = true;
                        self.news = Some((true, "Saved.".into()));
                    }
                    Err(e) => self.news = Some((false, e)),
                }
            }
            let busy = self.testing.is_some();
            let label = if busy { "Testing..." } else { "Test connection" };
            if ui.add_enabled(problem.is_none() && !busy, Button::new(label)).clicked() {
                let form = self.form();
                self.news = None;
                self.testing = Some(Job::start(ui.ctx(), move || Client::new(form).probe()));
            }
            if let Some(problem) = problem.filter(|_| !self.url.is_empty()) {
                ui.label(theme::muted(format!("Not yet: {problem}.")));
            }
        });
        if let Some((good, text)) = &self.news {
            ui.add_space(4.0);
            ui.colored_label(if *good { theme::GOOD } else { theme::BAD }, text.as_str());
        }
        ui.add_space(28.0);
        changed
    }

    fn model_list(&mut self, ui: &mut Ui) {
        if self.names.is_empty() {
            return;
        }
        let mut chosen = None;
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            let hint = format!("Search {} models", self.names.len());
            ui.add(TextEdit::singleline(&mut self.filter).hint_text(hint).desired_width(f32::INFINITY));
            let wanted = self.filter.trim().to_lowercase();
            let names: Vec<&String> = self.names.iter().filter(|n| n.to_lowercase().contains(&wanted)).collect();
            if names.is_empty() {
                ui.label(theme::muted("No model has that in its name."));
            }
            let height = ui.spacing().interact_size.y;
            ScrollArea::vertical().id_salt("models").max_height(190.0).show_rows(ui, height, names.len(), |ui, rows| {
                ui.set_width(ui.available_width());
                for name in &names[rows] {
                    let row = Button::selectable(**name == self.model, name.as_str()).truncate();
                    if ui.add(row).clicked() {
                        chosen = Some(name.to_string());
                    }
                }
            });
        });
        if let Some(name) = chosen {
            self.model = name;
            self.names.clear();
        }
    }
}

fn field(text: &mut String) -> TextEdit<'_> {
    TextEdit::singleline(text).margin(Margin::symmetric(10, 7))
}

fn describe(p: &Probe) -> String {
    let mut text = format!("It works. The model answered in {:.1} seconds.", p.seconds);
    if !p.tools {
        text += " It did not use the tool it was offered. Hrst can do without, but results may be worse.";
    }
    if !p.streams {
        text += " Its answers arrive in one piece, so you will not see it write.";
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_server_has_one_address() {
        for end in ["", "/", " ", "/chat/completions", "/chat/completions/"] {
            assert_eq!(server(&format!(" https://a.b/v1{end}")), "https://a.b/v1");
        }
        // Another path or name is another server, with another key.
        assert_ne!(server("https://a.b/v2"), server("https://a.b/v1"));
    }

    #[test]
    fn knows_when_a_key_could_be_read_on_the_way() {
        let safe = ["https://a.b/v1", "http://localhost:11434/v1", "http://127.0.0.1:80", "http://[::1]:80/v1"];
        for url in safe.into_iter().chain(["http://192.168.1.7/v1", ""]) {
            assert!(private(url), "{url}");
        }
        for url in ["http://a.b/v1", "http://localhost@a.b/v1", "http://localhost.a.b", "http://8.8.8.8/v1"] {
            assert!(!private(url), "{url}");
        }
    }

    #[test]
    fn a_form_uses_the_typed_key_first() {
        let mut page = SettingsPage {
            now: None,
            saved: false,
            env: None,
            url: "https://a.b/v1/".into(),
            model: " m ".into(),
            key: String::new(),
            known: Some(Known { key: "old".into(), stored: true }),
            listing: None,
            names: vec![],
            filter: String::new(),
            testing: None,
            news: None,
        };
        assert_eq!((page.form().api_key.as_deref(), page.form().model.as_str()), (Some("old"), "m"));
        page.key = " new ".into();
        assert_eq!(page.form().api_key.as_deref(), Some("new"));
        assert!(page.problem().is_none());
        page.key = "a b".into();
        assert!(page.problem().is_some());
    }
}
