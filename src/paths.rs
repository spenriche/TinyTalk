use std::path::PathBuf;

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("TinyTalk")
}

pub fn models_dir() -> PathBuf {
    data_dir().join("models")
}

pub fn settings_path() -> PathBuf {
    data_dir().join("settings.json")
}

pub fn history_path() -> PathBuf {
    data_dir().join("history.json")
}

pub fn log_path() -> PathBuf {
    data_dir().join("tinytalk.log")
}

pub fn ensure_dirs() {
    let _ = std::fs::create_dir_all(models_dir());
}
