use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub when: String,
    pub text: String,
    pub language: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Store {
    entries: Vec<Entry>,
}

pub fn load() -> Vec<Entry> {
    let path = crate::paths::history_path();
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<Store>(&t).ok())
        .map(|s| s.entries)
        .unwrap_or_default()
}

pub fn push(text: &str, language: &str, limit: usize) {
    if text.trim().is_empty() {
        return;
    }
    let mut entries = load();
    entries.insert(
        0,
        Entry {
            when: stamp(),
            text: text.to_string(),
            language: language.to_string(),
        },
    );
    let limit = limit.max(1);
    entries.truncate(limit);
    let store = Store { entries };
    if let Ok(bytes) = serde_json::to_vec_pretty(&store) {
        let _ = crate::settings::atomic_write(&crate::paths::history_path(), &bytes);
    }
}

pub fn clear() {
    let _ = std::fs::remove_file(crate::paths::history_path());
}

fn stamp() -> String {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    unsafe {
        let t = GetLocalTime();
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute
        )
    }
}
