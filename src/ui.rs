use crate::native::{self, wide};
use crate::settings::{self, Activation, PasteMethod, Settings};
use std::sync::Mutex;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;

static SETTINGS_HWND: Mutex<isize> = Mutex::new(0);
static OVERLAY_HWND: Mutex<isize> = Mutex::new(0);
static OVERLAY_TEXT: Mutex<String> = Mutex::new(String::new());
static CAPTURE_NEXT: Mutex<bool> = Mutex::new(false);

const IDC_SHORTCUT: i32 = 2001;
const IDC_MODE: i32 = 2002;
const IDC_MIC: i32 = 2003;
const IDC_LANG: i32 = 2004;
const IDC_PASTE: i32 = 2005;
const IDC_SOUNDS: i32 = 2006;
const IDC_OVERLAY: i32 = 2007;
const IDC_AUTOSTART: i32 = 2008;
const IDC_SPACE: i32 = 2009;
const IDC_FILLER: i32 = 2010;
const IDC_WORDS: i32 = 2011;
const IDC_REPL: i32 = 2012;
const IDC_HISTORY: i32 = 2013;
const IDC_COPY: i32 = 2014;
const IDC_CLEAR: i32 = 2015;
const IDC_SAVE: i32 = 2016;
const IDC_PACK: i32 = 2018;
const IDC_DOWNLOAD: i32 = 2017;
const IDC_STATUS: i32 = 2019;
const IDC_FILE: i32 = 2020;
const IDC_HIDDEN: i32 = 2021;
const IDC_RESTORE: i32 = 2022;

pub fn settings_hwnd() -> HWND {
    HWND(*SETTINGS_HWND.lock().unwrap() as *mut _)
}

pub fn show_settings() {
    unsafe {
        let existing = settings_hwnd();
        if !existing.0.is_null() {
            let _ = ShowWindow(existing, SW_SHOW);
            let _ = SetForegroundWindow(existing);
            refresh_history();
            return;
        }
        native::register_class(w!("TinyTalkSettings"), Some(settings_proc));
        let hinst = GetModuleHandleW(None).unwrap();
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("TinyTalkSettings"),
            w!("TinyTalk"),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            560,
            720,
            HWND::default(),
            HMENU::default(),
            hinst,
            None,
        )
        .unwrap_or_default();
        *SETTINGS_HWND.lock().unwrap() = hwnd.0 as isize;
        build_controls(hwnd);
        load_into_controls(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
}

pub fn hide_settings() {
    unsafe {
        let hwnd = settings_hwnd();
        if !hwnd.0.is_null() {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

pub fn set_status(text: &str) {
    unsafe {
        let hwnd = settings_hwnd();
        if hwnd.0.is_null() {
            return;
        }
        let label = GetDlgItem(hwnd, IDC_STATUS).unwrap_or_default();
        let w = wide(text);
        let _ = SetWindowTextW(label, PCWSTR(w.as_ptr()));
    }
}

pub fn refresh_history() {
    unsafe {
        let hwnd = settings_hwnd();
        if hwnd.0.is_null() {
            return;
        }
        let list = GetDlgItem(hwnd, IDC_HISTORY).unwrap_or_default();
        let _ = SendMessageW(list, LB_RESETCONTENT, WPARAM(0), LPARAM(0));
        for entry in crate::history::load() {
            let line = format!("{}  {}", entry.when, entry.text.replace('\n', " "));
            let w = wide(&line);
            let _ = SendMessageW(list, LB_ADDSTRING, WPARAM(0), LPARAM(w.as_ptr() as isize));
        }
    }
}

pub fn request_overlay(text: Option<&str>) {
    let hwnd = native::find_main();
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        match text {
            Some(t) => {
                *OVERLAY_TEXT.lock().unwrap() = t.to_string();
                let _ = PostMessageW(hwnd, native::WM_UI, WPARAM(1), LPARAM(0));
            }
            None => {
                let _ = PostMessageW(hwnd, native::WM_UI, WPARAM(2), LPARAM(0));
            }
        }
    }
}

pub fn show_overlay(text: &str) {
    *OVERLAY_TEXT.lock().unwrap() = text.to_string();
    unsafe {
        let mut slot = OVERLAY_HWND.lock().unwrap();
        if *slot == 0 {
            native::register_class(w!("TinyTalkOverlay"), Some(overlay_proc));
            let hinst = GetModuleHandleW(None).unwrap();
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
                w!("TinyTalkOverlay"),
                w!("TinyTalk overlay"),
                WS_POPUP,
                0,
                0,
                420,
                64,
                HWND::default(),
                HMENU::default(),
                hinst,
                None,
            )
            .unwrap_or_default();
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 235, LWA_ALPHA);
            *slot = hwnd.0 as isize;
        }
        let hwnd = HWND(*slot as *mut _);
        place_overlay(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = InvalidateRect(hwnd, None, true);
    }
}

pub fn overlay_text() -> String {
    OVERLAY_TEXT.lock().unwrap().clone()
}

pub fn hide_overlay() {
    unsafe {
        let slot = *OVERLAY_HWND.lock().unwrap();
        if slot != 0 {
            let _ = ShowWindow(HWND(slot as *mut _), SW_HIDE);
        }
    }
}

fn place_overlay(hwnd: HWND) {
    unsafe {
        let mut area = RECT::default();
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut area as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        let w = 420;
        let h = 64;
        let x = area.left + (area.right - area.left - w) / 2;
        let y = area.bottom - h - 24;
        let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
    }
}

unsafe extern "system" fn overlay_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let brush = CreateSolidBrush(COLORREF(0x00201810));
            FillRect(hdc, &rc, brush);
            let _ = DeleteObject(brush);
            SetBkMode(hdc, TRANSPARENT);
            SetTextColor(hdc, COLORREF(0x00F2F2F2));
            let text = OVERLAY_TEXT.lock().unwrap().clone();
            let mut wide_text = wide(&text);
            rc.left += 16;
            rc.right -= 16;
            DrawTextW(hdc, &mut wide_text, &mut rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn build_controls(hwnd: HWND) {
    let hinst = GetModuleHandleW(None).unwrap();
    let font = CreateFontW(16, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET.0 as u32, OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32, CLEARTYPE_QUALITY.0 as u32, (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32, w!("Segoe UI"));
    let mut y = 12;
    let label = |text: PCWSTR, y: i32| {
        let h = CreateWindowExW(WINDOW_EX_STYLE::default(), w!("STATIC"), text, WS_CHILD | WS_VISIBLE, 16, y, 160, 20, hwnd, HMENU::default(), hinst, None).unwrap();
        let _ = SendMessageW(h, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
    };
    let child = |class: PCWSTR, text: PCWSTR, style: u32, x: i32, y: i32, w: i32, h: i32, id: i32| {
        let ctl = CreateWindowExW(WS_EX_CLIENTEDGE, class, text, WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style), x, y, w, h, hwnd, HMENU(id as *mut _), hinst, None).unwrap();
        let _ = SendMessageW(ctl, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
        ctl
    };

    label(w!("Shortcut"), y);
    child(w!("BUTTON"), w!("Ctrl+Space"), WS_TABSTOP.0, 180, y - 2, 220, 26, IDC_SHORTCUT);
    y += 32;
    label(w!("Activation"), y);
    child(w!("COMBOBOX"), w!(""), (CBS_DROPDOWNLIST as u32) | WS_TABSTOP.0 | WS_VSCROLL.0, 180, y - 2, 340, 160, IDC_MODE);
    y += 32;
    label(w!("Microphone"), y);
    child(w!("COMBOBOX"), w!(""), (CBS_DROPDOWNLIST as u32) | WS_TABSTOP.0 | WS_VSCROLL.0, 180, y - 2, 340, 200, IDC_MIC);
    y += 32;
    label(w!("Language"), y);
    child(w!("COMBOBOX"), w!(""), (CBS_DROPDOWNLIST as u32) | WS_TABSTOP.0 | WS_VSCROLL.0, 180, y - 2, 340, 240, IDC_LANG);
    y += 32;
    label(w!("Paste"), y);
    child(w!("COMBOBOX"), w!(""), (CBS_DROPDOWNLIST as u32) | WS_TABSTOP.0 | WS_VSCROLL.0, 180, y - 2, 220, 140, IDC_PASTE);
    y += 34;
    child(w!("BUTTON"), w!("Sound cues"), (BS_AUTOCHECKBOX as u32) | WS_TABSTOP.0, 16, y, 160, 22, IDC_SOUNDS);
    child(w!("BUTTON"), w!("Overlay"), (BS_AUTOCHECKBOX as u32) | WS_TABSTOP.0, 190, y, 120, 22, IDC_OVERLAY);
    child(w!("BUTTON"), w!("Start at login"), (BS_AUTOCHECKBOX as u32) | WS_TABSTOP.0, 320, y, 160, 22, IDC_AUTOSTART);
    y += 26;
    child(w!("BUTTON"), w!("Trailing space"), (BS_AUTOCHECKBOX as u32) | WS_TABSTOP.0, 16, y, 160, 22, IDC_SPACE);
    child(w!("BUTTON"), w!("Remove fillers"), (BS_AUTOCHECKBOX as u32) | WS_TABSTOP.0, 190, y, 150, 22, IDC_FILLER);
    child(w!("BUTTON"), w!("Start hidden"), (BS_AUTOCHECKBOX as u32) | WS_TABSTOP.0, 350, y, 140, 22, IDC_HIDDEN);
    y += 26;
    child(w!("BUTTON"), w!("Restore clipboard after paste"), (BS_AUTOCHECKBOX as u32) | WS_TABSTOP.0, 16, y, 280, 22, IDC_RESTORE);
    y += 30;
    label(w!("Custom words"), y);
    y += 20;
    child(w!("EDIT"), w!(""), (ES_MULTILINE as u32) | (ES_AUTOVSCROLL as u32) | WS_VSCROLL.0 | WS_TABSTOP.0, 16, y, 510, 54, IDC_WORDS);
    y += 60;
    label(w!("Replacements  (from => to)"), y);
    y += 20;
    child(w!("EDIT"), w!(""), (ES_MULTILINE as u32) | (ES_AUTOVSCROLL as u32) | WS_VSCROLL.0 | WS_TABSTOP.0, 16, y, 510, 54, IDC_REPL);
    y += 62;
    label(w!("Language pack"), y);
    child(w!("COMBOBOX"), w!(""), (CBS_DROPDOWNLIST as u32) | WS_VSCROLL.0 | WS_TABSTOP.0, 180, y - 2, 230, 200, IDC_PACK);
    child(w!("BUTTON"), w!("Download"), WS_TABSTOP.0, 420, y - 2, 106, 26, IDC_DOWNLOAD);
    y += 34;
    child(w!("BUTTON"), w!("Transcribe WAV…"), WS_TABSTOP.0, 16, y, 150, 26, IDC_FILE);
    child(w!("BUTTON"), w!("Save"), WS_TABSTOP.0, 430, y, 96, 26, IDC_SAVE);
    y += 34;
    let status = CreateWindowExW(WINDOW_EX_STYLE::default(), w!("STATIC"), w!(""), WS_CHILD | WS_VISIBLE, 16, y, 510, 20, hwnd, HMENU(IDC_STATUS as *mut _), hinst, None).unwrap();
    let _ = SendMessageW(status, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
    y += 24;
    label(w!("History"), y);
    y += 20;
    child(w!("LISTBOX"), w!(""), (LBS_NOTIFY as u32) | WS_VSCROLL.0 | WS_TABSTOP.0, 16, y, 510, 90, IDC_HISTORY);
    y += 96;
    child(w!("BUTTON"), w!("Copy selected"), WS_TABSTOP.0, 16, y, 130, 26, IDC_COPY);
    child(w!("BUTTON"), w!("Clear history"), WS_TABSTOP.0, 156, y, 130, 26, IDC_CLEAR);
}

unsafe fn combo_add(hwnd: HWND, id: i32, text: &str) {
    let ctl = GetDlgItem(hwnd, id).unwrap_or_default();
    let w = wide(text);
    let _ = SendMessageW(ctl, CB_ADDSTRING, WPARAM(0), LPARAM(w.as_ptr() as isize));
}

unsafe fn combo_select(hwnd: HWND, id: i32, index: usize) {
    let ctl = GetDlgItem(hwnd, id).unwrap_or_default();
    let _ = SendMessageW(ctl, CB_SETCURSEL, WPARAM(index), LPARAM(0));
}

unsafe fn combo_text(hwnd: HWND, id: i32) -> String {
    let ctl = GetDlgItem(hwnd, id).unwrap_or_default();
    let idx = SendMessageW(ctl, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0;
    if idx < 0 {
        return String::new();
    }
    let len = SendMessageW(ctl, CB_GETLBTEXTLEN, WPARAM(idx as usize), LPARAM(0)).0;
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; len as usize + 1];
    let _ = SendMessageW(ctl, CB_GETLBTEXT, WPARAM(idx as usize), LPARAM(buf.as_mut_ptr() as isize));
    String::from_utf16_lossy(&buf[..len as usize])
}

unsafe fn set_check(hwnd: HWND, id: i32, on: bool) {
    let ctl = GetDlgItem(hwnd, id).unwrap_or_default();
    let _ = SendMessageW(ctl, BM_SETCHECK, WPARAM(if on { 1 } else { 0 }), LPARAM(0));
}

unsafe fn checked(hwnd: HWND, id: i32) -> bool {
    let ctl = GetDlgItem(hwnd, id).unwrap_or_default();
    SendMessageW(ctl, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 == 1
}

unsafe fn edit_text(hwnd: HWND, id: i32) -> String {
    let ctl = GetDlgItem(hwnd, id).unwrap_or_default();
    let len = GetWindowTextLengthW(ctl);
    let mut buf = vec![0u16; len as usize + 1];
    let _ = GetWindowTextW(ctl, &mut buf);
    String::from_utf16_lossy(&buf[..len as usize])
}

unsafe fn set_edit(hwnd: HWND, id: i32, text: &str) {
    let ctl = GetDlgItem(hwnd, id).unwrap_or_default();
    let w = wide(text);
    let _ = SetWindowTextW(ctl, PCWSTR(w.as_ptr()));
}

unsafe fn load_into_controls(hwnd: HWND) {
    let s = Settings::load();
    let btn = GetDlgItem(hwnd, IDC_SHORTCUT).unwrap_or_default();
    let shown = native::Shortcut::parse(&s.shortcut).map(|sc| sc.display()).unwrap_or(s.shortcut.clone());
    let wtxt = wide(&shown);
    let _ = SetWindowTextW(btn, PCWSTR(wtxt.as_ptr()));

    for item in ["Hold or tap", "Push to talk", "Toggle"] {
        combo_add(hwnd, IDC_MODE, item);
    }
    combo_select(hwnd, IDC_MODE, match s.activation {
        Activation::HoldOrToggle => 0,
        Activation::PushToTalk => 1,
        Activation::Toggle => 2,
    });

    combo_add(hwnd, IDC_MIC, "System default");
    let mut mic_index = 0;
    for (i, name) in crate::audio::input_devices().into_iter().enumerate() {
        if name == s.microphone {
            mic_index = i + 1;
        }
        combo_add(hwnd, IDC_MIC, &name);
    }
    combo_select(hwnd, IDC_MIC, mic_index);

    combo_add(hwnd, IDC_LANG, "auto");
    combo_add(hwnd, IDC_LANG, "en");
    let mut lang_index = if s.language == "auto" { 0 } else { 1 };
    for lang in crate::models::installed_languages() {
        if lang == "en" {
            continue;
        }
        let next = SendMessageW(GetDlgItem(hwnd, IDC_LANG).unwrap(), CB_GETCOUNT, WPARAM(0), LPARAM(0)).0 as usize;
        if lang == s.language {
            lang_index = next;
        }
        combo_add(hwnd, IDC_LANG, &lang);
    }
    combo_select(hwnd, IDC_LANG, lang_index);

    for item in ["Clipboard paste", "Type text", "History only"] {
        combo_add(hwnd, IDC_PASTE, item);
    }
    combo_select(hwnd, IDC_PASTE, match s.paste_method {
        PasteMethod::Clipboard => 0,
        PasteMethod::Direct => 1,
        PasteMethod::None => 2,
    });

    set_check(hwnd, IDC_SOUNDS, s.sounds);
    set_check(hwnd, IDC_OVERLAY, s.overlay);
    set_check(hwnd, IDC_AUTOSTART, s.autostart);
    set_check(hwnd, IDC_SPACE, s.append_space);
    set_check(hwnd, IDC_FILLER, s.filler_removal);
    set_check(hwnd, IDC_HIDDEN, s.start_hidden);
    set_check(hwnd, IDC_RESTORE, s.restore_clipboard);
    set_edit(hwnd, IDC_WORDS, &s.custom_words.join("\r\n"));
    set_edit(hwnd, IDC_REPL, &settings::format_replacements(&s.replacements));

    for pack in crate::models::PACKS {
        let mark = if crate::models::have(pack.file) { "✓ " } else { "" };
        combo_add(hwnd, IDC_PACK, &format!("{mark}{}", pack.label));
    }
    combo_select(hwnd, IDC_PACK, 0);
    refresh_history();
    let ready = if crate::models::english_ready() { "English model ready" } else { "English model not downloaded yet" };
    set_status(ready);
}

unsafe fn read_settings(hwnd: HWND) -> Settings {
    let mut s = Settings::load();
    let btn = GetDlgItem(hwnd, IDC_SHORTCUT).unwrap_or_default();
    let len = GetWindowTextLengthW(btn);
    let mut buf = vec![0u16; len as usize + 1];
    let _ = GetWindowTextW(btn, &mut buf);
    let shown = String::from_utf16_lossy(&buf[..len as usize]);
    if let Some(sc) = native::Shortcut::parse(&shown.replace(' ', "").to_ascii_lowercase()) {
        s.shortcut = format_shortcut(&sc);
    }
    s.activation = match SendMessageW(GetDlgItem(hwnd, IDC_MODE).unwrap(), CB_GETCURSEL, WPARAM(0), LPARAM(0)).0 {
        1 => Activation::PushToTalk,
        2 => Activation::Toggle,
        _ => Activation::HoldOrToggle,
    };
    let mic = combo_text(hwnd, IDC_MIC);
    s.microphone = if mic == "System default" { String::new() } else { mic };
    s.language = combo_text(hwnd, IDC_LANG);
    if s.language.is_empty() {
        s.language = "en".into();
    }
    s.paste_method = match SendMessageW(GetDlgItem(hwnd, IDC_PASTE).unwrap(), CB_GETCURSEL, WPARAM(0), LPARAM(0)).0 {
        1 => PasteMethod::Direct,
        2 => PasteMethod::None,
        _ => PasteMethod::Clipboard,
    };
    s.sounds = checked(hwnd, IDC_SOUNDS);
    s.overlay = checked(hwnd, IDC_OVERLAY);
    s.autostart = checked(hwnd, IDC_AUTOSTART);
    s.append_space = checked(hwnd, IDC_SPACE);
    s.filler_removal = checked(hwnd, IDC_FILLER);
    s.start_hidden = checked(hwnd, IDC_HIDDEN);
    s.restore_clipboard = checked(hwnd, IDC_RESTORE);
    s.custom_words = edit_text(hwnd, IDC_WORDS)
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    s.replacements = settings::parse_replacements(&edit_text(hwnd, IDC_REPL));
    s
}

fn format_shortcut(sc: &native::Shortcut) -> String {
    let mut parts = Vec::new();
    if sc.ctrl { parts.push("ctrl"); }
    if sc.alt { parts.push("alt"); }
    if sc.shift { parts.push("shift"); }
    if sc.win { parts.push("win"); }
    let key = match sc.vk {
        x if x == 0x20 => "space".to_string(),
        x if (0x70..=0x87).contains(&x) => format!("f{}", x - 0x70 + 1),
        x => char::from_u32(x).unwrap_or('?').to_ascii_lowercase().to_string(),
    };
    let mut out = parts.join("+");
    if !out.is_empty() {
        out.push('+');
    }
    out.push_str(&key);
    out
}

unsafe extern "system" fn settings_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = (wparam.0 & 0xffff) as i32;
            let code = ((wparam.0 >> 16) & 0xffff) as u32;
            if id == IDC_SHORTCUT && code == BN_CLICKED {
                *CAPTURE_NEXT.lock().unwrap() = true;
                native::set_capturing(true);
                let btn = GetDlgItem(hwnd, IDC_SHORTCUT).unwrap_or_default();
                let _ = SetWindowTextW(btn, w!("Press shortcut…"));
                let _ = SetFocus(hwnd);
            } else if id == IDC_SAVE && code == BN_CLICKED {
                let s = read_settings(hwnd);
                let _ = s.save();
                native::set_autostart(s.autostart);
                native::set_shortcut(&s.shortcut);
                set_status("Saved");
                let main = native::find_main();
                let _ = PostMessageW(main, native::WM_CMDMSG, WPARAM(1), LPARAM(0));
            } else if id == IDC_DOWNLOAD && code == BN_CLICKED {
                let idx = SendMessageW(GetDlgItem(hwnd, IDC_PACK).unwrap(), CB_GETCURSEL, WPARAM(0), LPARAM(0)).0;
                if idx >= 0 {
                    let pack = crate::models::PACKS[idx as usize].file;
                    set_status("Downloading…");
                    let main = native::find_main();
                    let _ = PostMessageW(main, native::WM_CMDMSG, WPARAM(2), LPARAM(idx));
                    let _ = pack;
                }
            } else if id == IDC_FILE && code == BN_CLICKED {
                if let Some(path) = pick_wav(hwnd) {
                    let main = native::find_main();
                    // Path is passed through a leaked string consumed by the main window.
                    let leaked = Box::into_raw(Box::new(path));
                    let _ = PostMessageW(main, native::WM_CMDMSG, WPARAM(3), LPARAM(leaked as isize));
                }
            } else if id == IDC_COPY && code == BN_CLICKED {
                let list = GetDlgItem(hwnd, IDC_HISTORY).unwrap_or_default();
                let idx = SendMessageW(list, LB_GETCURSEL, WPARAM(0), LPARAM(0)).0;
                let entries = crate::history::load();
                if idx >= 0 {
                    if let Some(entry) = entries.get(idx as usize) {
                        native::clipboard_set(&entry.text);
                        set_status("Copied");
                    }
                }
            } else if id == IDC_CLEAR && code == BN_CLICKED {
                crate::history::clear();
                refresh_history();
            }
            LRESULT(0)
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            if *CAPTURE_NEXT.lock().unwrap() {
                let vk = wparam.0 as u32;
                if ![0x10, 0x11, 0x12, 0x5B, 0x5C].contains(&vk) {
                    let sc = native::Shortcut {
                        ctrl: GetKeyState(0x11) < 0,
                        alt: GetKeyState(0x12) < 0,
                        shift: GetKeyState(0x10) < 0,
                        win: GetKeyState(0x5B) < 0 || GetKeyState(0x5C) < 0,
                        vk,
                    };
                    let btn = GetDlgItem(hwnd, IDC_SHORTCUT).unwrap_or_default();
                    let text = wide(&sc.display());
                    let _ = SetWindowTextW(btn, PCWSTR(text.as_ptr()));
                    *CAPTURE_NEXT.lock().unwrap() = false;
                    native::set_capturing(false);
                }
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CLOSE => {
            let _ = ShowWindow(hwnd, SW_HIDE);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn pick_wav(owner: HWND) -> Option<String> {
    use windows::Win32::UI::Controls::Dialogs::*;
    unsafe {
        let mut file = [0u16; 1024];
        let filter = wide("WAV files\0*.wav\0\0");
        let mut ofn = OPENFILENAMEW {
            lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: owner,
            lpstrFilter: PCWSTR(filter.as_ptr()),
            lpstrFile: windows::core::PWSTR(file.as_mut_ptr()),
            nMaxFile: file.len() as u32,
            Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST,
            ..Default::default()
        };
        if GetOpenFileNameW(&mut ofn).as_bool() {
            let len = file.iter().position(|c| *c == 0).unwrap_or(0);
            Some(String::from_utf16_lossy(&file[..len]))
        } else {
            None
        }
    }
}

pub fn init_controls() {
    unsafe {
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES | ICC_WIN95_CLASSES,
        };
        let _ = InitCommonControlsEx(&icc);
    }
}
