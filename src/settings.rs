use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Activation {
    Toggle,
    PushToTalk,
    HoldOrToggle,
}

impl Default for Activation {
    fn default() -> Self {
        Activation::HoldOrToggle
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PasteMethod {
    Clipboard,
    Direct,
    None,
}

impl Default for PasteMethod {
    fn default() -> Self {
        PasteMethod::Clipboard
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub shortcut: String,
    pub activation: Activation,
    pub microphone: String,
    pub language: String,
    pub paste_method: PasteMethod,
    pub restore_clipboard: bool,
    pub sounds: bool,
    pub overlay: bool,
    pub autostart: bool,
    pub start_hidden: bool,
    pub append_space: bool,
    pub filler_removal: bool,
    pub custom_words: Vec<String>,
    pub replacements: Vec<Replacement>,
    pub history_limit: usize,
    pub threads: usize,
    pub unload_minutes: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Replacement {
    pub from: String,
    pub to: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            shortcut: "ctrl+space".into(),
            activation: Activation::HoldOrToggle,
            microphone: String::new(),
            language: "en".into(),
            paste_method: PasteMethod::Clipboard,
            restore_clipboard: true,
            sounds: false,
            overlay: true,
            autostart: false,
            start_hidden: true,
            append_space: false,
            filler_removal: true,
            custom_words: Vec::new(),
            replacements: Vec::new(),
            history_limit: 50,
            threads: 4,
            unload_minutes: 5,
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        let path = crate::paths::settings_path();
        match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
            Err(_) => {
                let s = Settings::default();
                let _ = s.save();
                s
            }
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        crate::paths::ensure_dirs();
        let path = crate::paths::settings_path();
        let text = serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".into());
        atomic_write(&path, text.as_bytes())
    }
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn parse_replacements(text: &str) -> Vec<Replacement> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let (from, to) = line.split_once("=>")?;
            let from = from.trim();
            if from.is_empty() {
                return None;
            }
            Some(Replacement {
                from: from.to_string(),
                to: to.trim().to_string(),
            })
        })
        .collect()
}

pub fn format_replacements(items: &[Replacement]) -> String {
    items
        .iter()
        .map(|r| format!("{} => {}", r.from, r.to))
        .collect::<Vec<_>>()
        .join("\r\n")
}
