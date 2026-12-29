use crate::models;
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;
use tinyasr::lid::Model as Lid;
use tinyasr::{Event, Models, Options, Session, Transcription};

pub struct Engine {
    models: Models,
    pack: String,
    lid: Option<Lid>,
    vad_bytes: Vec<u8>,
    threads: usize,
}

static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);
static LAST_USE: Mutex<Option<Instant>> = Mutex::new(None);

pub fn unload() {
    if let Ok(mut slot) = ENGINE.lock() {
        *slot = None;
    }
}

pub fn maybe_unload(minutes: u32) {
    if minutes == 0 {
        return;
    }
    let idle = LAST_USE
        .lock()
        .ok()
        .and_then(|t| *t)
        .map(|t| t.elapsed().as_secs() >= minutes as u64 * 60)
        .unwrap_or(false);
    if idle {
        unload();
    }
}

fn touch() {
    if let Ok(mut t) = LAST_USE.lock() {
        *t = Some(Instant::now());
    }
}

fn load_engine(pack_file: &str, threads: usize) -> Result<Engine, String> {
    let asr = models::ensure_plain(pack_file)?;
    let vad = models::ensure_plain("silero_vad.onnx.gz")?;
    let vad_bytes = std::fs::read(&vad).map_err(|e| e.to_string())?;
    let mut loaded = Models::load_file(&asr, &vad).map_err(|e| e.to_string())?;
    loaded.set_threads(threads.max(1));
    Ok(Engine {
        models: loaded,
        pack: pack_file.to_string(),
        lid: None,
        vad_bytes,
        threads,
    })
}

fn with_engine<R>(pack_file: &str, threads: usize, f: impl FnOnce(&mut Engine) -> Result<R, String>) -> Result<R, String> {
    touch();
    let mut slot = ENGINE.lock().map_err(|_| "engine lock".to_string())?;
    let reload = match slot.as_ref() {
        Some(e) => e.pack != pack_file || e.threads != threads,
        None => true,
    };
    if reload {
        crate::log::write(&format!("load model {pack_file}"));
        *slot = Some(load_engine(pack_file, threads)?);
    }
    let engine = slot.as_mut().unwrap();
    let result = f(engine);
    touch();
    result
}

fn ensure_lid(engine: &mut Engine) -> Result<(), String> {
    if engine.lid.is_some() {
        return Ok(());
    }
    models::ensure_lid(|_, _, _| {})?;
    let path = models::ensure_plain("tinylid.bin.gz")?;
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut lid = Lid::from_bytes(&bytes).map_err(|e| e.to_string())?;
    lid.set_vad(&engine.vad_bytes).map_err(|e| e.to_string())?;
    lid.set_threads(engine.threads.max(1));
    engine.lid = Some(lid);
    Ok(())
}

pub fn resolve_language(requested: &str, pcm: &[f32], pack_file: &str, threads: usize) -> Result<String, String> {
    if !requested.eq_ignore_ascii_case("auto") {
        return Ok(requested.to_string());
    }
    with_engine(pack_file, threads, |engine| {
        ensure_lid(engine)?;
        let langs = engine.models.langs();
        let owned: Vec<String> = langs.iter().map(|s| s.to_string()).collect();
        let refs: Vec<&str> = owned.iter().map(|s| s.as_str()).collect();
        let lid = engine.lid.as_ref().unwrap();
        Ok(lid
            .detect(pcm, &refs)
            .map(|(lang, _)| lang)
            .unwrap_or_else(|| "en".into()))
    })
}

pub fn transcribe_pcm(pcm: &[f32], language: &str, pack_file: &str, threads: usize, hotwords: &[String]) -> Result<String, String> {
    let pcm = crate::audio::trim_silence(pcm);
    if pcm.len() < 1600 {
        return Ok(String::new());
    }
    let lang = resolve_language(language, &pcm, pack_file, threads)?;
    with_engine(pack_file, threads, |engine| {
        let mut job = Transcription::new(&engine.models, &lang, tinyasr::DEFAULT_BEAM).map_err(|e| e)?;
        if !hotwords.is_empty() {
            let refs: Vec<&str> = hotwords.iter().map(|s| s.as_str()).collect();
            job.set_context_phrases(&refs, 0.0);
        }
        for chunk in pcm.chunks(16_000) {
            job.push(chunk);
        }
        job.finish();
        let mut words = Vec::new();
        for piece in job.by_ref() {
            words.extend(piece);
        }
        Ok(strip_open_ellipsis(&crate::textproc::join_words(&words)))
    })
}

/// TinyASR marks an unfinished last sentence with a trailing "...". Drop that marker before paste.
fn strip_open_ellipsis(text: &str) -> String {
    let t = text.trim_end();
    t.strip_suffix("...").unwrap_or(t).trim_end().to_string()
}

pub fn transcribe_wav(path: &Path, language: &str, threads: usize, hotwords: &[String]) -> Result<(String, String), String> {
    let pcm = crate::audio::read_wav_16k(path)?;
    let pack = models::pack_for_language(language).ok_or_else(|| format!("no pack for {language}"))?;
    if language.eq_ignore_ascii_case("auto") {
        models::ensure_lid(|_, _, _| {})?;
    }
    models::ensure_english(|_, _, _| {})?;
    if !models::have(pack.file) {
        models::download_file(pack.file, |_, _| {})?;
    }
    let lang = if language.eq_ignore_ascii_case("auto") {
        resolve_language("auto", &pcm, pack.file, threads)?
    } else {
        language.to_string()
    };
    let text = transcribe_pcm(&pcm, &lang, pack.file, threads, hotwords)?;
    Ok((text, lang))
}

/// Live session used while the mic is open. Created after the language is known.
pub struct Live {
    pack: String,
    lang: String,
    threads: usize,
}

impl Live {
    pub fn start(language: &str, pack: &str, threads: usize) -> Self {
        Self {
            pack: pack.to_string(),
            lang: language.to_string(),
            threads,
        }
    }
}

pub fn stream_partial(live: &Live, pcm: &[f32], hotwords: &[String]) -> Result<String, String> {
    with_engine(&live.pack, live.threads, |engine| {
        let mut session = Session::new(
            &engine.models,
            &live.lang,
            Options {
                beam: 1,
                ..Default::default()
            },
        )
        .map_err(|e| e)?;
        if !hotwords.is_empty() {
            let refs: Vec<&str> = hotwords.iter().map(|s| s.as_str()).collect();
            session.set_context_phrases(&refs, 0.0);
        }
        let mut words = Vec::new();
        let mut partial = String::new();
        for chunk in pcm.chunks(3200) {
            for ev in session.push(chunk) {
                apply_event(&ev, &mut words, &mut partial);
            }
        }
        for ev in session.finish() {
            apply_event(&ev, &mut words, &mut partial);
        }
        if partial.is_empty() {
            Ok(crate::textproc::join_words(&words))
        } else {
            let mut all = crate::textproc::join_words(&words);
            if !all.is_empty() {
                all.push(' ');
            }
            all.push_str(&partial);
            Ok(all)
        }
    })
}

fn apply_event(ev: &Event, words: &mut Vec<tinyasr::Word>, partial: &mut String) {
    match ev {
        Event::Commit(w) => {
            words.extend(w.iter().cloned());
            partial.clear();
        }
        Event::Replace(w) => {
            *words = w.clone();
            partial.clear();
        }
        Event::Partial { open, tail } => {
            let mut p = open.clone();
            p.extend(tail.iter().cloned());
            *partial = crate::textproc::join_words(&p);
        }
        Event::Eou { .. } => {}
    }
}
