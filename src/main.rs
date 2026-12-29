#![windows_subsystem = "windows"]

mod asr;
mod audio;
mod download;
mod history;
mod log;
mod models;
mod native;
mod paths;
mod settings;
mod textproc;
mod ui;

use settings::{PasteMethod, Settings};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone)]
enum Cmd {
    Toggle,
    KeyDown,
    KeyUp,
    Cancel,
    SettingsSaved,
    DownloadPack(usize),
    TranscribeFile(PathBuf),
    Quit,
}

struct Shared {
    settings: Mutex<Settings>,
    last_text: Mutex<String>,
    recording: AtomicBool,
    busy: AtomicBool,
    tx: Sender<Cmd>,
}

static APP: Mutex<Option<Arc<Shared>>> = Mutex::new(None);

fn app() -> Arc<Shared> {
    APP.lock().unwrap().clone().expect("app")
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--transcribe") {
        attach_console();
        let path = args.iter().position(|a| a == "--transcribe").and_then(|i| args.get(i + 1));
        let Some(path) = path else {
            eprintln!("usage: tinytalk --transcribe file.wav");
            std::process::exit(2);
        };
        match run_transcribe(path) {
            Ok(text) => {
                println!("{text}");
            }
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        return;
    }
    if args.iter().any(|a| a == "--download-models") {
        attach_console();
        match models::ensure_english(|name, got, total| {
            if total > 0 {
                eprint!("\r{name}: {}%", got * 100 / total);
            }
        }) {
            Ok(()) => {
                eprintln!("\nmodels ready in {}", paths::models_dir().display());
            }
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        return;
    }

    if !native::single_instance() {
        let hwnd = native::find_main();
        if !hwnd.0.is_null() {
            let msg = if args.iter().any(|a| a == "--toggle") { 10 } else { 11 };
            unsafe {
                let _ = PostMessageW(hwnd, native::WM_CMDMSG, WPARAM(msg), LPARAM(0));
            }
        }
        return;
    }

    paths::ensure_dirs();
    let first = !paths::settings_path().exists();
    let settings = Settings::load();
    native::set_shortcut(&settings.shortcut);
    native::set_autostart(settings.autostart);
    log::write("start");

    let (tx, rx) = mpsc::channel::<Cmd>();
    let shared = Arc::new(Shared {
        settings: Mutex::new(settings.clone()),
        last_text: Mutex::new(String::new()),
        recording: AtomicBool::new(false),
        busy: AtomicBool::new(false),
        tx: tx.clone(),
    });
    *APP.lock().unwrap() = Some(shared.clone());

    ui::init_controls();
    native::register_class(w!("TinyTalkMain"), Some(main_proc));
    let hwnd = native::create_message_window(w!("TinyTalkMain"));
    native::add_tray(hwnd);
    native::install_hook();

    let worker = shared.clone();
    std::thread::spawn(move || worker_loop(worker, rx));

    let hidden = args.iter().any(|a| a == "--hidden") || settings.start_hidden;
    if !hidden || first || !models::english_ready() {
        ui::show_settings();
    }
    if !models::english_ready() {
        let _ = tx.send(Cmd::DownloadPack(0));
    }
    if args.iter().any(|a| a == "--toggle") {
        let _ = tx.send(Cmd::Toggle);
    }
    if args.iter().any(|a| a == "--preview-overlay") {
        ui::show_overlay("Listening");
        native::set_tray_state(hwnd, native::TRAY_REC);
        std::thread::spawn(|| {
            let lines = [
                "Testing how the live text",
                "Testing how the live text follows the words",
                "Testing how the live text follows the words as the sentence keeps growing",
                "Testing how the live text follows the words as the sentence keeps growing across the pill",
            ];
            std::thread::sleep(Duration::from_millis(900));
            ui::note_speech();
            for line in lines {
                ui::request_overlay(Some(line));
                std::thread::sleep(Duration::from_millis(700));
            }
        });
    }

    // Unload the model after the idle timeout so tray RAM stays low.
    let idle = shared.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(30));
        let minutes = idle.settings.lock().unwrap().unload_minutes;
        if !idle.recording.load(Ordering::SeqCst) && !idle.busy.load(Ordering::SeqCst) {
            asr::maybe_unload(minutes);
        }
    });

    native::message_loop();
    native::remove_tray(hwnd);
}

fn run_transcribe(path: &str) -> Result<String, String> {
    paths::ensure_dirs();
    let s = Settings::load();
    if !models::english_ready() {
        models::ensure_english(|_, _, _| {})?;
    }
    let (text, lang) = asr::transcribe_wav(std::path::Path::new(path), &s.language, s.threads, &s.custom_words)?;
    let text = textproc::apply(&text, &s.custom_words, &s.replacements, s.filler_removal, s.append_space);
    history::push(&text, &lang, s.history_limit);
    Ok(text)
}

fn worker_loop(shared: Arc<Shared>, rx: mpsc::Receiver<Cmd>) {
    let mut capture: Option<audio::Capture> = None;
    let mut pcm: Vec<f32> = Vec::new();
    let mut pressed_at: Option<Instant> = None;
    let mut toggle_latched = false;
    let mut last_partial = Instant::now();

    loop {
        // Drain mic while recording.
        if let Some(cap) = capture.as_ref() {
            while let Ok(chunk) = cap.rx.try_recv() {
                let mono = audio::resample_to_16k(&chunk, cap.sample_rate);
                pcm.extend_from_slice(&mono);
            }
            if let Some(chunk) = pcm.get(pcm.len().saturating_sub(800)..) {
                if !chunk.is_empty() {
                    let mut sum = 0.0f32;
                    for s in chunk {
                        sum += s * s;
                    }
                    let rms = (sum / chunk.len() as f32).sqrt();
                    ui::set_level(rms * 4.0);
                    if rms > 0.018 {
                        ui::note_speech();
                    }
                }
            }
            if last_partial.elapsed() > Duration::from_millis(700) && pcm.len() > 8000 {
                last_partial = Instant::now();
                let settings = shared.settings.lock().unwrap().clone();
                let pack = models::pack_for_language(&settings.language).unwrap_or(&models::PACKS[0]);
                let lang = if settings.language == "auto" { "en" } else { settings.language.as_str() };
                if models::have(pack.file) {
                    let live = asr::Live::start(lang, pack.file, settings.threads);
                    // Partial pass is best-effort; the final text uses the full-context pass.
                    if let Ok(text) = asr::stream_partial(&live, &pcm, &settings.custom_words) {
                        let text = text.trim();
                        if !text.is_empty() {
                            ui::note_speech();
                            if settings.overlay {
                                ui_overlay(text);
                            }
                        }
                    }
                }
            }
        }

        let cmd = match rx.recv_timeout(Duration::from_millis(40)) {
            Ok(c) => c,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => break,
        };

        match cmd {
            Cmd::Quit => break,
            Cmd::SettingsSaved => {
                let s = Settings::load();
                native::set_shortcut(&s.shortcut);
                *shared.settings.lock().unwrap() = s;
            }
            Cmd::DownloadPack(idx) => {
                shared.busy.store(true, Ordering::SeqCst);
                ui_status("Downloading model…");
                let result = if idx == 0 {
                    models::ensure_english(|name, got, total| {
                        if total > 0 {
                            ui_status(&format!("{name} {}%", got * 100 / total));
                        }
                    })
                } else if let Some(pack) = models::PACKS.get(idx) {
                    models::download_file("silero_vad.onnx.gz", |_, _| {})
                        .and_then(|_| models::download_file(pack.file, |got, total| {
                            if total > 0 {
                                ui_status(&format!("{} {}%", pack.label, got * 100 / total));
                            }
                        }))
                } else {
                    Err("unknown pack".into())
                };
                match result {
                    Ok(()) => ui_status("Model ready"),
                    Err(e) => ui_status(&format!("Download failed: {e}")),
                }
                shared.busy.store(false, Ordering::SeqCst);
            }
            Cmd::TranscribeFile(path) => {
                shared.busy.store(true, Ordering::SeqCst);
                ui_status("Transcribing file…");
                let settings = shared.settings.lock().unwrap().clone();
                match asr::transcribe_wav(&path, &settings.language, settings.threads, &settings.custom_words) {
                    Ok((text, lang)) => {
                        let text = textproc::apply(&text, &settings.custom_words, &settings.replacements, settings.filler_removal, settings.append_space);
                        history::push(&text, &lang, settings.history_limit);
                        *shared.last_text.lock().unwrap() = text.clone();
                        native::clipboard_set(&text);
                        ui_status(&format!("File: {text}"));
                        ui::refresh_history();
                    }
                    Err(e) => ui_status(&format!("File failed: {e}")),
                }
                shared.busy.store(false, Ordering::SeqCst);
            }
            Cmd::Cancel => {
                if shared.recording.load(Ordering::SeqCst) {
                    capture = None;
                    pcm.clear();
                    shared.recording.store(false, Ordering::SeqCst);
                    toggle_latched = false;
                    ui::request_overlay(None);
                    native::request_tray(native::TRAY_IDLE);
                    log::write("cancel");
                }
            }
            Cmd::Toggle => {
                if shared.recording.load(Ordering::SeqCst) {
                    finish_recording(&shared, &mut capture, &mut pcm);
                    toggle_latched = false;
                } else {
                    start_recording(&shared, &mut capture, &mut pcm);
                    toggle_latched = true;
                }
            }
            Cmd::KeyDown => {
                let mode = shared.settings.lock().unwrap().activation;
                pressed_at = Some(Instant::now());
                match mode {
                    settings::Activation::Toggle => {
                        if shared.recording.load(Ordering::SeqCst) {
                            finish_recording(&shared, &mut capture, &mut pcm);
                        } else {
                            start_recording(&shared, &mut capture, &mut pcm);
                        }
                    }
                    settings::Activation::PushToTalk | settings::Activation::HoldOrToggle => {
                        if toggle_latched && shared.recording.load(Ordering::SeqCst) {
                            finish_recording(&shared, &mut capture, &mut pcm);
                            toggle_latched = false;
                        } else if !shared.recording.load(Ordering::SeqCst) {
                            start_recording(&shared, &mut capture, &mut pcm);
                        }
                    }
                }
            }
            Cmd::KeyUp => {
                let mode = shared.settings.lock().unwrap().activation;
                let held = pressed_at.map(|t| t.elapsed()).unwrap_or_default();
                pressed_at = None;
                match mode {
                    settings::Activation::Toggle => {}
                    settings::Activation::PushToTalk => {
                        if shared.recording.load(Ordering::SeqCst) {
                            finish_recording(&shared, &mut capture, &mut pcm);
                        }
                    }
                    settings::Activation::HoldOrToggle => {
                        if held < Duration::from_millis(300) {
                            // Tap: leave recording on until the next press.
                            toggle_latched = shared.recording.load(Ordering::SeqCst);
                        } else if shared.recording.load(Ordering::SeqCst) {
                            finish_recording(&shared, &mut capture, &mut pcm);
                            toggle_latched = false;
                        }
                    }
                }
            }
        }
    }
}

fn start_recording(shared: &Shared, capture: &mut Option<audio::Capture>, pcm: &mut Vec<f32>) {
    if shared.busy.load(Ordering::SeqCst) {
        return;
    }
    let settings = shared.settings.lock().unwrap().clone();
    if !models::english_ready() {
        ui_status("Model is still downloading");
        let _ = shared.tx.send(Cmd::DownloadPack(0));
        return;
    }
    match audio::start(&settings.microphone) {
        Ok(cap) => {
            pcm.clear();
            *capture = Some(cap);
            shared.recording.store(true, Ordering::SeqCst);
            if settings.sounds {
                native::play_cue(true);
            }
            if settings.overlay {
                ui_overlay("Listening");
            }
            native::request_tray(native::TRAY_REC);
            log::write("record start");
        }
        Err(e) => {
            log::write(&format!("mic failed: {e}"));
            ui_status(&format!("Microphone: {e}"));
            native::request_tray(native::TRAY_IDLE);
            if settings.overlay {
                ui_overlay("No microphone");
                std::thread::spawn(|| {
                    std::thread::sleep(Duration::from_millis(1600));
                    ui::request_overlay(None);
                });
            }
        }
    }
}

fn finish_recording(shared: &Shared, capture: &mut Option<audio::Capture>, pcm: &mut Vec<f32>) {
    let Some(cap) = capture.take() else { return };
    while let Ok(chunk) = cap.rx.try_recv() {
        pcm.extend(audio::resample_to_16k(&chunk, cap.sample_rate));
    }
    drop(cap);
    shared.recording.store(false, Ordering::SeqCst);
    let settings = shared.settings.lock().unwrap().clone();
    if settings.sounds {
        native::play_cue(false);
    }
    if settings.overlay {
        ui_overlay("Transcribing");
    }
    native::request_tray(native::TRAY_BUSY);
    shared.busy.store(true, Ordering::SeqCst);
    let audio = std::mem::take(pcm);
    let pack = models::pack_for_language(&settings.language).unwrap_or(&models::PACKS[0]);
    if !models::have(pack.file) {
        let _ = models::download_file(pack.file, |_, _| {});
    }
    let lang = settings.language.clone();
    let result = asr::transcribe_pcm(&audio, &lang, pack.file, settings.threads, &settings.custom_words);
    shared.busy.store(false, Ordering::SeqCst);
    ui::request_overlay(None);
    native::request_tray(native::TRAY_IDLE);
    match result {
        Ok(raw) => {
            let text = textproc::apply(&raw, &settings.custom_words, &settings.replacements, settings.filler_removal, settings.append_space);
            log::write(&format!("transcript: {text}"));
            if text.trim().is_empty() {
                return;
            }
            history::push(&text, &lang, settings.history_limit);
            *shared.last_text.lock().unwrap() = text.clone();
            deliver(&settings, &text);
            ui::refresh_history();
        }
        Err(e) => {
            log::write(&format!("transcribe failed: {e}"));
            ui_status(&format!("Transcribe failed: {e}"));
        }
    }
}

fn deliver(settings: &Settings, text: &str) {
    // Wait for the shortcut keys to come up so Ctrl+V is not Ctrl+Space+V.
    let start = Instant::now();
    while !native::modifiers_released() && start.elapsed() < Duration::from_millis(800) {
        std::thread::sleep(Duration::from_millis(15));
    }
    match settings.paste_method {
        PasteMethod::None => {
            native::clipboard_set(text);
        }
        PasteMethod::Direct => native::type_text(text),
        PasteMethod::Clipboard => {
            let previous = if settings.restore_clipboard { native::clipboard_get() } else { None };
            native::clipboard_set(text);
            std::thread::sleep(Duration::from_millis(40));
            native::paste_clipboard();
            if let Some(prev) = previous {
                std::thread::sleep(Duration::from_millis(180));
                native::clipboard_set(&prev);
            }
        }
    }
}

fn ui_status(text: &str) {
    ui::set_status(text);
}

fn ui_overlay(text: &str) {
    ui::request_overlay(Some(text));
}

unsafe extern "system" fn main_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        native::WM_TRAY => {
            let event = lparam.0 as u32;
            if event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
                native::tray_menu(hwnd);
            } else if event == WM_LBUTTONUP || event == WM_LBUTTONDBLCLK {
                ui::show_settings();
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xffff) as u32;
            let shared = app();
            match id {
                1001 => ui::show_settings(),
                1002 => {
                    let _ = shared.tx.send(Cmd::Toggle);
                }
                1003 => {
                    let text = shared.last_text.lock().unwrap().clone();
                    if !text.is_empty() {
                        native::clipboard_set(&text);
                    }
                }
                1004 => {
                    let _ = shared.tx.send(Cmd::Quit);
                    PostQuitMessage(0);
                }
                _ => {}
            }
            LRESULT(0)
        }
        native::WM_UI => {
            if wparam.0 == 1 {
                ui::show_overlay(&ui::overlay_text());
            } else if wparam.0 == 2 {
                ui::hide_overlay();
            }
            LRESULT(0)
        }
        native::WM_TRAYSTATE => {
            native::set_tray_state(hwnd, wparam.0);
            LRESULT(0)
        }
        native::WM_KEYEV => {
            let shared = app();
            let cmd = match wparam.0 {
                native::KEY_DOWN => Cmd::KeyDown,
                native::KEY_UP => Cmd::KeyUp,
                native::KEY_ESC => Cmd::Cancel,
                _ => return LRESULT(0),
            };
            let _ = shared.tx.send(cmd);
            LRESULT(0)
        }
        native::WM_CMDMSG => {
            let shared = app();
            match wparam.0 {
                1 => {
                    let _ = shared.tx.send(Cmd::SettingsSaved);
                }
                2 => {
                    let _ = shared.tx.send(Cmd::DownloadPack(lparam.0 as usize));
                }
                3 => {
                    let ptr = lparam.0 as *mut String;
                    if !ptr.is_null() {
                        let path = *Box::from_raw(ptr);
                        let _ = shared.tx.send(Cmd::TranscribeFile(PathBuf::from(path)));
                    }
                }
                10 => {
                    let _ = shared.tx.send(Cmd::Toggle);
                }
                11 => ui::show_settings(),
                _ => {}
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn attach_console() {
    unsafe {
        let _ = windows::Win32::System::Console::AttachConsole(windows::Win32::System::Console::ATTACH_PARENT_PROCESS);
    }
}
