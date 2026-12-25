//! Settings from environment variables, or a `.env` file for convenience.

use std::collections::HashMap;

/// Looks names up in the environment first, then in the nearest `.env` file
/// in this folder or one above it.
pub struct Env(HashMap<String, String>);

impl Env {
    pub fn load() -> Env {
        let here = std::env::current_dir().unwrap_or_default();
        let text = here.ancestors().find_map(|d| std::fs::read_to_string(d.join(".env")).ok());
        Env(parse(&text.unwrap_or_default()))
    }

    pub fn get(&self, name: &str) -> Option<String> {
        std::env::var(name).ok().or_else(|| self.0.get(name).cloned()).filter(|v| !v.trim().is_empty())
    }
}

fn parse(text: &str) -> HashMap<String, String> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let (name, value) = line.strip_prefix("export ").unwrap_or(line).split_once('=')?;
            let value = value.trim();
            let bare = ['"', '\'']
                .iter()
                .find_map(|&q| value.strip_prefix(q)?.strip_suffix(q))
                .unwrap_or(value);
            (!name.starts_with('#')).then(|| (name.trim().to_string(), bare.to_string()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_the_usual_forms() {
        let v = super::parse("\u{feff}A=1\r\n# B=2\n\nexport C = \"x=y\"\nD='z'\nnonsense\nE=");
        assert_eq!((v["A"].as_str(), v["C"].as_str(), v["D"].as_str(), v["E"].as_str()), ("1", "x=y", "z", ""));
        assert_eq!(v.len(), 4);
    }
}
