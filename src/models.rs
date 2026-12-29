use std::io::Read;
use std::path::{Path, PathBuf};

pub const HF: &str = "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models";

pub struct Pack {
    pub file: &'static str,
    pub label: &'static str,
    pub languages: &'static [&'static str],
}

/// Language packs shipped by TinyASR. English lives in `en-ru-uk`.
pub const PACKS: &[Pack] = &[
    Pack { file: "en-ru-uk.tzf.gz", label: "English, Russian, Ukrainian", languages: &["en", "ru", "uk"] },
    Pack { file: "en-es-it-pt.tzf.gz", label: "English, Spanish, Italian, Portuguese", languages: &["en", "es", "it", "pt"] },
    Pack { file: "fr-de.tzf.gz", label: "French, German", languages: &["fr", "de"] },
    Pack { file: "zh.tzf.gz", label: "Chinese", languages: &["zh", "zh-Hant"] },
    Pack { file: "ja.tzf.gz", label: "Japanese", languages: &["ja"] },
    Pack { file: "ko.tzf.gz", label: "Korean", languages: &["ko"] },
    Pack { file: "hi-mr-ur.tzf.gz", label: "Hindi, Marathi, Urdu", languages: &["hi", "mr", "ur"] },
    Pack { file: "ar.tzf.gz", label: "Arabic", languages: &["ar"] },
    Pack { file: "tr-az.tzf.gz", label: "Turkish, Azerbaijani", languages: &["tr", "az"] },
    Pack { file: "pl-cs-sk.tzf.gz", label: "Polish, Czech, Slovak", languages: &["pl", "cs", "sk"] },
    Pack { file: "nl-sv-no-da-is-af.tzf.gz", label: "Dutch and Nordic", languages: &["nl", "sv", "no", "da", "is", "af"] },
    Pack { file: "id-ms.tzf.gz", label: "Indonesian, Malay", languages: &["id", "ms"] },
    Pack { file: "vi.tzf.gz", label: "Vietnamese", languages: &["vi"] },
    Pack { file: "th-lo.tzf.gz", label: "Thai, Lao", languages: &["th", "lo"] },
];

pub const SHARED: &[(&str, &str)] = &[
    ("silero_vad.onnx.gz", "silero_vad.onnx"),
    ("tinylid.bin.gz", "tinylid.bin"),
];

pub fn pack_for_language(lang: &str) -> Option<&'static Pack> {
    let lang = lang.trim();
    if lang.is_empty() || lang.eq_ignore_ascii_case("auto") {
        return PACKS.iter().find(|p| p.file == "en-ru-uk.tzf.gz");
    }
    PACKS.iter().find(|p| p.languages.iter().any(|l| l.eq_ignore_ascii_case(lang)))
}

pub fn gz_path(name: &str) -> PathBuf {
    crate::paths::models_dir().join(name)
}

pub fn plain_name(gz: &str) -> String {
    gz.strip_suffix(".gz").unwrap_or(gz).to_string()
}

pub fn plain_path(gz: &str) -> PathBuf {
    crate::paths::models_dir().join(plain_name(gz))
}

pub fn have(gz: &str) -> bool {
    plain_path(gz).is_file() || gz_path(gz).is_file()
}

pub fn english_ready() -> bool {
    have("en-ru-uk.tzf.gz") && have("silero_vad.onnx.gz")
}

pub fn ensure_plain(gz_name: &str) -> Result<PathBuf, String> {
    let plain = plain_path(gz_name);
    if plain.is_file() {
        return Ok(plain);
    }
    let gz = gz_path(gz_name);
    if !gz.is_file() {
        return Err(format!("missing {gz_name}"));
    }
    gunzip(&gz, &plain)?;
    Ok(plain)
}

pub fn gunzip(src: &Path, dest: &Path) -> Result<(), String> {
    let input = std::fs::File::open(src).map_err(|e| e.to_string())?;
    let mut decoder = flate2::read::GzDecoder::new(input);
    let mut bytes = Vec::new();
    decoder.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    let tmp = dest.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dest).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn download_file(name: &str, progress: impl FnMut(u64, u64)) -> Result<(), String> {
    crate::paths::ensure_dirs();
    let dest = gz_path(name);
    if dest.is_file() || plain_path(name).is_file() {
        return Ok(());
    }
    let url = format!("{HF}/{name}");
    crate::log::write(&format!("download {url}"));
    crate::download::fetch(&url, &dest, progress)?;
    ensure_plain(name)?;
    Ok(())
}

/// English pack + VAD. tinylid is fetched when Auto is used.
pub fn ensure_english(mut progress: impl FnMut(&str, u64, u64)) -> Result<(), String> {
    download_file("silero_vad.onnx.gz", |a, b| progress("VAD", a, b))?;
    download_file("en-ru-uk.tzf.gz", |a, b| progress("English model", a, b))?;
    Ok(())
}

pub fn ensure_lid(mut progress: impl FnMut(&str, u64, u64)) -> Result<(), String> {
    download_file("tinylid.bin.gz", |a, b| progress("Language ID", a, b))?;
    Ok(())
}

pub fn installed_packs() -> Vec<&'static Pack> {
    PACKS
        .iter()
        .filter(|p| !p.languages.is_empty() && have(p.file))
        .collect()
}

pub fn installed_languages() -> Vec<String> {
    let mut langs = Vec::new();
    for pack in installed_packs() {
        for lang in pack.languages {
            if !langs.iter().any(|l| l == lang) {
                langs.push((*lang).to_string());
            }
        }
    }
    langs
}

pub fn model_bytes_on_disk() -> u64 {
    let mut total = 0;
    if let Ok(rd) = std::fs::read_dir(crate::paths::models_dir()) {
        for e in rd.flatten() {
            total += e.metadata().map(|m| m.len()).unwrap_or(0);
        }
    }
    total
}
