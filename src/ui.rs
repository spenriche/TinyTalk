use crate::native::{self, wide};
use crate::settings::{self, Activation, PasteMethod, Settings};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::Mutex;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::GdiPlus::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;

static SETTINGS_HWND: Mutex<isize> = Mutex::new(0);
static PANEL_HWND: Mutex<isize> = Mutex::new(0);
static OVERLAY_HWND: Mutex<isize> = Mutex::new(0);
static OVERLAY_TEXT: Mutex<String> = Mutex::new(String::new());
static STATUS: Mutex<String> = Mutex::new(String::new());
static SHORTCUT: Mutex<String> = Mutex::new(String::new());
static CAPTURE_NEXT: Mutex<bool> = Mutex::new(false);
static TOGGLES: Mutex<[bool; 7]> = Mutex::new([false; 7]);
static LEVEL: AtomicU32 = AtomicU32::new(0);
static SCROLL: AtomicI32 = AtomicI32::new(0);
static CONTENT_H: AtomicI32 = AtomicI32::new(0);
static DPI: AtomicU32 = AtomicU32::new(96);
static DARK: AtomicBool = AtomicBool::new(true);
static MICA: AtomicBool = AtomicBool::new(false);
static GDIPLUS: Mutex<usize> = Mutex::new(0);
static SPIN: AtomicU32 = AtomicU32::new(0);
static SPEECH: AtomicBool = AtomicBool::new(false);
static TEXT_SCROLL: Mutex<f32> = Mutex::new(0.0);
static COMBO_PROC: Mutex<isize> = Mutex::new(0);

const OVERLAY_W: i32 = 520;
const OVERLAY_H: i32 = 52;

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
const IDC_DOWNLOAD: i32 = 2017;
const IDC_PACK: i32 = 2018;
const IDC_FILE: i32 = 2020;
const IDC_HIDDEN: i32 = 2021;
const IDC_RESTORE: i32 = 2022;

const WM_REFRESH: u32 = WM_APP + 21;
const TIMER_OVERLAY: usize = 1;
const HEADER_H: i32 = 72;
const TOGGLE_IDS: [i32; 7] = [
    IDC_AUTOSTART,
    IDC_HIDDEN,
    IDC_SOUNDS,
    IDC_RESTORE,
    IDC_SPACE,
    IDC_OVERLAY,
    IDC_FILLER,
];

#[derive(Clone, Copy)]
struct Theme {
    bg: u32,
    card: u32,
    text: u32,
    muted: u32,
    accent: u32,
    accent_text: u32,
    border: u32,
    input: u32,
    selected: u32,
    ok: u32,
    bad: u32,
    track: u32,
}

#[derive(Clone)]
enum PaintItem {
    Card { x: i32, y: i32, w: i32, h: i32 },
    Section { x: i32, y: i32, text: &'static str },
    Label { x: i32, y: i32, w: i32, text: &'static str },
}

static PAINT: Mutex<Vec<PaintItem>> = Mutex::new(Vec::new());

fn theme() -> Theme {
    if DARK.load(Ordering::SeqCst) {
        Theme {
            bg: 0xFF1C1C1C,
            card: 0xFF2B2B2B,
            text: 0xFFF5F5F5,
            muted: 0xFFA6A6A6,
            accent: 0xFF2AA8B8,
            accent_text: 0xFFF7FCFD,
            border: 0xFF3D3D3D,
            input: 0xFF333333,
            selected: 0xFF1E454C,
            ok: 0xFF3DDC97,
            bad: 0xFFFF6B6B,
            track: 0xFF4A4A4A,
        }
    } else {
        Theme {
            bg: 0xFFF3F3F3,
            card: 0xFFFFFFFF,
            text: 0xFF1A1A1A,
            muted: 0xFF5C5C5C,
            accent: 0xFF0E8A9A,
            accent_text: 0xFFFFFFFF,
            border: 0xFFE2E2E2,
            input: 0xFFF7F7F7,
            selected: 0xFFD7F3F6,
            ok: 0xFF0F7B4C,
            bad: 0xFFC42B1C,
            track: 0xFFC8C8C8,
        }
    }
}

fn rgb(argb: u32) -> COLORREF {
    let r = (argb >> 16) & 0xff;
    let g = (argb >> 8) & 0xff;
    let b = argb & 0xff;
    COLORREF(r | (g << 8) | (b << 16))
}

fn scale(v: i32) -> i32 {
    let dpi = DPI.load(Ordering::SeqCst).max(96) as i32;
    (v * dpi + 48) / 96
}

fn system_dark() -> bool {
    unsafe {
        let sub = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        let name = wide("AppsUseLightTheme");
        let mut data = 1u32;
        let mut size = 4u32;
        let mut kind = REG_VALUE_TYPE::default();
        let status = RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_DWORD,
            Some(&mut kind),
            Some(&mut data as *mut u32 as *mut _),
            Some(&mut size),
        );
        if status.is_err() {
            true
        } else {
            data == 0
        }
    }
}

fn ensure_gdiplus() {
    let mut token = GDIPLUS.lock().unwrap();
    if *token != 0 {
        return;
    }
    unsafe {
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            ..Default::default()
        };
        let mut out = 0usize;
        if GdiplusStartup(&mut out, &input, std::ptr::null_mut()).0 == 0 {
            *token = out;
        }
    }
}

pub fn settings_hwnd() -> HWND {
    HWND(*SETTINGS_HWND.lock().unwrap() as *mut _)
}

fn panel_hwnd() -> HWND {
    HWND(*PANEL_HWND.lock().unwrap() as *mut _)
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
        ensure_gdiplus();
        DARK.store(system_dark(), Ordering::SeqCst);
        native::register_class(w!("TinyTalkSettings"), Some(settings_proc));
        native::register_class(w!("TinyTalkPanel"), Some(panel_proc));
        let hinst = GetModuleHandleW(None).unwrap();
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_THICKFRAME | WS_CLIPCHILDREN | WS_VSCROLL;
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("TinyTalkSettings"),
            w!("TinyTalk"),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            720,
            780,
            HWND::default(),
            HMENU::default(),
            hinst,
            None,
        )
        .unwrap_or_default();
        *SETTINGS_HWND.lock().unwrap() = hwnd.0 as isize;
        let dpi = GetDpiForWindow(hwnd);
        DPI.store(if dpi == 0 { 96 } else { dpi }, Ordering::SeqCst);
        apply_chrome(hwnd);
        set_window_icons(hwnd);

        let mut rc = RECT {
            left: 0,
            top: 0,
            right: scale(680),
            bottom: scale(760),
        };
        let _ = AdjustWindowRectEx(&mut rc, style, false, WINDOW_EX_STYLE::default());
        let mut work = RECT::default();
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut _ as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        let win_w = (rc.right - rc.left).min(work.right - work.left - 16);
        let win_h = (rc.bottom - rc.top).min(work.bottom - work.top - 16);
        let x = work.left + ((work.right - work.left) - win_w) / 2;
        let y = work.top + ((work.bottom - work.top) - win_h) / 2;
        let _ = SetWindowPos(hwnd, HWND::default(), x, y, win_w, win_h, SWP_NOZORDER);

        let panel = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("TinyTalkPanel"),
            w!(""),
            WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
            0,
            scale(HEADER_H),
            scale(680),
            scale(640),
            hwnd,
            HMENU::default(),
            hinst,
            None,
        )
        .unwrap_or_default();
        *PANEL_HWND.lock().unwrap() = panel.0 as isize;
        build_controls(panel);
        load_into_controls(panel);
        layout(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
        apply_chrome(hwnd);
        let _ = UpdateWindow(hwnd);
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
    *STATUS.lock().unwrap() = text.to_string();
    let hwnd = settings_hwnd();
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        let _ = PostMessageW(hwnd, WM_REFRESH, WPARAM(0), LPARAM(0));
    }
}

pub fn refresh_history() {
    let hwnd = settings_hwnd();
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        let _ = PostMessageW(hwnd, WM_REFRESH, WPARAM(1), LPARAM(0));
    }
}

fn fill_history() {
    unsafe {
        let panel = panel_hwnd();
        if panel.0.is_null() {
            return;
        }
        let list = GetDlgItem(panel, IDC_HISTORY).unwrap_or_default();
        let _ = SendMessageW(list, LB_RESETCONTENT, WPARAM(0), LPARAM(0));
        for entry in crate::history::load() {
            let line = format!("{}  {}", entry.when, entry.text.replace('\n', " "));
            let w = wide(&line);
            let _ = SendMessageW(list, LB_ADDSTRING, WPARAM(0), LPARAM(w.as_ptr() as isize));
        }
    }
}

pub fn set_level(rms: f32) {
    let v = (rms.clamp(0.0, 1.0) * 1000.0) as u32;
    LEVEL.store(v, Ordering::SeqCst);
    if rms > 0.018 {
        SPEECH.store(true, Ordering::SeqCst);
    }
}

pub fn note_speech() {
    SPEECH.store(true, Ordering::SeqCst);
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
    ensure_gdiplus();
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
                OVERLAY_W,
                OVERLAY_H,
                HWND::default(),
                HMENU::default(),
                hinst,
                None,
            )
            .unwrap_or_default();
            *slot = hwnd.0 as isize;
        }
        let hwnd = HWND(*slot as *mut _);
        place_overlay(hwnd);
        paint_overlay(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetTimer(hwnd, TIMER_OVERLAY, 33, None);
    }
}

pub fn overlay_text() -> String {
    OVERLAY_TEXT.lock().unwrap().clone()
}

pub fn hide_overlay() {
    unsafe {
        let slot = *OVERLAY_HWND.lock().unwrap();
        if slot != 0 {
            let hwnd = HWND(slot as *mut _);
            let _ = KillTimer(hwnd, TIMER_OVERLAY);
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
    LEVEL.store(0, Ordering::SeqCst);
    SPEECH.store(false, Ordering::SeqCst);
    *TEXT_SCROLL.lock().unwrap() = 0.0;
}

fn place_overlay(hwnd: HWND) {
    unsafe {
        let mut area = RECT::default();
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut area as *mut _ as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        let w = OVERLAY_W;
        let h = OVERLAY_H;
        let x = area.left + (area.right - area.left - w) / 2;
        let y = area.bottom - h - 28;
        let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
    }
}

unsafe fn apply_chrome(hwnd: HWND) {
    let dark = if DARK.load(Ordering::SeqCst) { 1i32 } else { 0i32 };
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        &dark as *const i32 as *const _,
        4,
    );
    // Windows 10 before 20H1 used attribute 19 for the same flag.
    let _ = DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(19), &dark as *const i32 as *const _, 4);
    let caption = if dark == 1 { 0x00202020u32 } else { 0x00F3F3F3u32 };
    let caption_text = if dark == 1 { 0x00F5F5F5u32 } else { 0x001A1A1Au32 };
    let _ = DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &caption as *const u32 as *const _, 4);
    let _ = DwmSetWindowAttribute(hwnd, DWMWA_TEXT_COLOR, &caption_text as *const u32 as *const _, 4);
    let corner = DWMWCP_ROUND;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_WINDOW_CORNER_PREFERENCE,
        &corner as *const _ as *const _,
        4,
    );
    let backdrop = DWMSBT_MAINWINDOW;
    let mica = DwmSetWindowAttribute(
        hwnd,
        DWMWA_SYSTEMBACKDROP_TYPE,
        &backdrop as *const _ as *const _,
        4,
    )
    .is_ok();
    if mica {
        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }
    MICA.store(mica, Ordering::SeqCst);
}

unsafe fn set_window_icons(hwnd: HWND) {
    let big = native::load_icon_id(1, 32);
    let small = native::load_icon_id(1, 16);
    let _ = SendMessageW(hwnd, WM_SETICON, WPARAM(ICON_BIG as usize), LPARAM(big.0 as isize));
    let _ = SendMessageW(hwnd, WM_SETICON, WPARAM(ICON_SMALL as usize), LPARAM(small.0 as isize));
}

unsafe fn build_controls(panel: HWND) {
    let hinst = GetModuleHandleW(None).unwrap();
    let font = ui_font(14, 400);
    let child = |class: PCWSTR, text: PCWSTR, style: u32, id: i32, ex: WINDOW_EX_STYLE| {
        let ctl = CreateWindowExW(
            ex,
            class,
            text,
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(style),
            0,
            0,
            10,
            10,
            panel,
            HMENU(id as *mut _),
            hinst,
            None,
        )
        .unwrap();
        let _ = SendMessageW(ctl, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
        if DARK.load(Ordering::SeqCst) {
            let theme_name = wide("DarkMode_Explorer");
            let _ = SetWindowTheme(ctl, PCWSTR(theme_name.as_ptr()), PCWSTR::null());
        }
        ctl
    };
    child(w!("BUTTON"), w!(""), BS_OWNERDRAW as u32, IDC_SHORTCUT, WINDOW_EX_STYLE::default());
    let combo = (CBS_DROPDOWNLIST | CBS_OWNERDRAWFIXED | CBS_HASSTRINGS | WS_VSCROLL.0 as i32) as u32;
    child(w!("COMBOBOX"), w!(""), combo, IDC_MODE, WINDOW_EX_STYLE::default());
    child(w!("COMBOBOX"), w!(""), combo, IDC_MIC, WINDOW_EX_STYLE::default());
    child(w!("COMBOBOX"), w!(""), combo, IDC_LANG, WINDOW_EX_STYLE::default());
    child(w!("COMBOBOX"), w!(""), combo, IDC_PASTE, WINDOW_EX_STYLE::default());
    child(w!("COMBOBOX"), w!(""), combo, IDC_PACK, WINDOW_EX_STYLE::default());
    for id in TOGGLE_IDS {
        child(w!("BUTTON"), w!(""), BS_OWNERDRAW as u32, id, WINDOW_EX_STYLE::default());
    }
    let edit = (ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32;
    child(w!("EDIT"), w!(""), edit, IDC_WORDS, WINDOW_EX_STYLE::default());
    child(w!("EDIT"), w!(""), edit, IDC_REPL, WINDOW_EX_STYLE::default());
    for id in [IDC_MODE, IDC_MIC, IDC_LANG, IDC_PASTE, IDC_PACK] {
        subclass_combo(GetDlgItem(panel, id).unwrap_or_default());
    }
    sync_edit_scroll(GetDlgItem(panel, IDC_WORDS).unwrap_or_default());
    sync_edit_scroll(GetDlgItem(panel, IDC_REPL).unwrap_or_default());
    let list = (LBS_NOTIFY | LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | WS_VSCROLL.0 as i32) as u32;
    child(w!("LISTBOX"), w!(""), list, IDC_HISTORY, WINDOW_EX_STYLE::default());
    child(w!("BUTTON"), w!("Download"), BS_OWNERDRAW as u32, IDC_DOWNLOAD, WINDOW_EX_STYLE::default());
    child(w!("BUTTON"), w!("Transcribe WAV"), BS_OWNERDRAW as u32, IDC_FILE, WINDOW_EX_STYLE::default());
    child(w!("BUTTON"), w!("Copy selected"), BS_OWNERDRAW as u32, IDC_COPY, WINDOW_EX_STYLE::default());
    child(w!("BUTTON"), w!("Clear history"), BS_OWNERDRAW as u32, IDC_CLEAR, WINDOW_EX_STYLE::default());
    child(w!("BUTTON"), w!("Save"), BS_OWNERDRAW as u32, IDC_SAVE, WINDOW_EX_STYLE::default());
}

unsafe fn ui_font(px: i32, weight: i32) -> HFONT {
    CreateFontW(
        -scale(px),
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        DEFAULT_CHARSET.0 as u32,
        OUT_DEFAULT_PRECIS.0 as u32,
        CLIP_DEFAULT_PRECIS.0 as u32,
        CLEARTYPE_QUALITY.0 as u32,
        (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
        w!("Segoe UI"),
    )
}

unsafe fn layout(hwnd: HWND) {
    let panel = panel_hwnd();
    if panel.0.is_null() {
        return;
    }
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let width = rc.right - rc.left;
    let height = rc.bottom - rc.top;
    let header = scale(HEADER_H);
    let view_h = (height - header).max(scale(120));
    let _ = SetWindowPos(panel, HWND::default(), 0, header, width, view_h, SWP_NOZORDER);

    let pad = scale(18);
    let card_x = pad;
    let card_w = (width - pad * 2).max(scale(280));
    let inner = card_x + scale(16);
    let inner_w = card_w - scale(32);
    let row_h = scale(36);
    let label_w = scale(150);
    let field_x = inner + label_w;
    let field_w = (inner_w - label_w).max(scale(140));
    let scroll = SCROLL.load(Ordering::SeqCst);

    let mut items = Vec::new();
    let mut y = scale(12);

    let place = |id: i32, x: i32, y: i32, w: i32, h: i32| {
        let ctl = GetDlgItem(panel, id).unwrap_or_default();
        let _ = MoveWindow(ctl, x, y - scroll, w, h, true);
    };

    let card = |items: &mut Vec<PaintItem>, y: &mut i32, title: &'static str, body: i32| {
        let h = scale(40) + body + scale(12);
        items.push(PaintItem::Card {
            x: card_x,
            y: *y,
            w: card_w,
            h,
        });
        items.push(PaintItem::Section {
            x: inner,
            y: *y + scale(12),
            text: title,
        });
        let top = *y;
        *y += h + scale(12);
        top
    };

    let general_top = card(&mut items, &mut y, "General", row_h * 3);
    let labels = ["Start at login", "Start hidden", "Sound cues"];
    for (i, label) in labels.iter().enumerate() {
        let ry = general_top + scale(40) + row_h * i as i32;
        items.push(PaintItem::Label {
            x: inner,
            y: ry + scale(8),
            w: inner_w - scale(56),
            text: label,
        });
        place(TOGGLE_IDS[i], inner + inner_w - scale(44), ry + scale(6), scale(44), scale(24));
    }

    let input_top = card(&mut items, &mut y, "Input", row_h * 4);
    let input_labels = ["Shortcut", "Activation", "Microphone", "Language"];
    let input_ids = [IDC_SHORTCUT, IDC_MODE, IDC_MIC, IDC_LANG];
    for (i, label) in input_labels.iter().enumerate() {
        let ry = input_top + scale(40) + row_h * i as i32;
        items.push(PaintItem::Label {
            x: inner,
            y: ry + scale(8),
            w: label_w,
            text: label,
        });
        let h = if input_ids[i] == IDC_SHORTCUT { scale(32) } else { scale(220) };
        place(input_ids[i], field_x, ry + scale(2), field_w, h);
    }

    let output_top = card(&mut items, &mut y, "Output", row_h * 5);
    items.push(PaintItem::Label {
        x: inner,
        y: output_top + scale(48),
        w: label_w,
        text: "Paste",
    });
    place(IDC_PASTE, field_x, output_top + scale(42), field_w, scale(220));
    let out_labels = [
        "Restore clipboard after paste",
        "Trailing space",
        "Show overlay",
        "Remove fillers",
    ];
    for (i, label) in out_labels.iter().enumerate() {
        let ry = output_top + scale(40) + row_h * (i as i32 + 1);
        items.push(PaintItem::Label {
            x: inner,
            y: ry + scale(8),
            w: inner_w - scale(56),
            text: label,
        });
        place(TOGGLE_IDS[i + 3], inner + inner_w - scale(44), ry + scale(6), scale(44), scale(24));
    }

    let vocab_top = card(&mut items, &mut y, "Vocabulary", scale(168));
    items.push(PaintItem::Label {
        x: inner,
        y: vocab_top + scale(40),
        w: inner_w,
        text: "Custom words",
    });
    place(IDC_WORDS, inner, vocab_top + scale(60), inner_w, scale(52));
    items.push(PaintItem::Label {
        x: inner,
        y: vocab_top + scale(118),
        w: inner_w,
        text: "Replacements (from => to)",
    });
    place(IDC_REPL, inner, vocab_top + scale(138), inner_w, scale(52));

    let model_top = card(&mut items, &mut y, "Model", scale(100));
    items.push(PaintItem::Label {
        x: inner,
        y: model_top + scale(48),
        w: label_w,
        text: "Language pack",
    });
    let dl_w = scale(108);
    place(IDC_PACK, field_x, model_top + scale(42), field_w - dl_w - scale(8), scale(220));
    place(IDC_DOWNLOAD, field_x + field_w - dl_w, model_top + scale(42), dl_w, scale(32));
    place(IDC_FILE, inner, model_top + scale(84), scale(150), scale(32));

    let hist_h = scale(168);
    let hist_top = card(&mut items, &mut y, "History", hist_h + scale(44));
    place(IDC_HISTORY, inner, hist_top + scale(40), inner_w, hist_h);
    place(IDC_COPY, inner, hist_top + scale(48) + hist_h, scale(130), scale(32));
    place(IDC_CLEAR, inner + scale(140), hist_top + scale(48) + hist_h, scale(130), scale(32));
    let _ = MoveWindow(
        GetDlgItem(panel, IDC_SAVE).unwrap_or_default(),
        inner + inner_w - scale(96),
        hist_top + scale(48) + hist_h - scroll,
        scale(96),
        scale(32),
        true,
    );

    y += scale(8);
    CONTENT_H.store(y, Ordering::SeqCst);
    let max_scroll = (y - view_h).max(0);
    if scroll > max_scroll {
        SCROLL.store(max_scroll, Ordering::SeqCst);
    }
    let mut si = SCROLLINFO {
        cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
        fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
        nMin: 0,
        nMax: y,
        nPage: view_h as u32,
        nPos: SCROLL.load(Ordering::SeqCst),
        ..Default::default()
    };
    let _ = SetScrollInfo(hwnd, SB_VERT, &mut si, true);
    *PAINT.lock().unwrap() = items;
    sync_edit_scroll(GetDlgItem(panel, IDC_WORDS).unwrap_or_default());
    sync_edit_scroll(GetDlgItem(panel, IDC_REPL).unwrap_or_default());
    let _ = InvalidateRect(panel, None, true);
    let _ = InvalidateRect(hwnd, None, true);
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

fn toggle_index(id: i32) -> Option<usize> {
    TOGGLE_IDS.iter().position(|x| *x == id)
}

fn toggle_get(id: i32) -> bool {
    toggle_index(id)
        .map(|i| TOGGLES.lock().unwrap()[i])
        .unwrap_or(false)
}

fn toggle_set(id: i32, on: bool) {
    if let Some(i) = toggle_index(id) {
        TOGGLES.lock().unwrap()[i] = on;
    }
}

unsafe fn load_into_controls(hwnd: HWND) {
    let s = Settings::load();
    let shown = native::Shortcut::parse(&s.shortcut)
        .map(|sc| sc.display())
        .unwrap_or(s.shortcut.clone());
    *SHORTCUT.lock().unwrap() = shown;

    for item in ["Hold or tap", "Push to talk", "Toggle"] {
        combo_add(hwnd, IDC_MODE, item);
    }
    combo_select(
        hwnd,
        IDC_MODE,
        match s.activation {
            Activation::HoldOrToggle => 0,
            Activation::PushToTalk => 1,
            Activation::Toggle => 2,
        },
    );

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
    combo_select(
        hwnd,
        IDC_PASTE,
        match s.paste_method {
            PasteMethod::Clipboard => 0,
            PasteMethod::Direct => 1,
            PasteMethod::None => 2,
        },
    );

    toggle_set(IDC_SOUNDS, s.sounds);
    toggle_set(IDC_OVERLAY, s.overlay);
    toggle_set(IDC_AUTOSTART, s.autostart);
    toggle_set(IDC_SPACE, s.append_space);
    toggle_set(IDC_FILLER, s.filler_removal);
    toggle_set(IDC_HIDDEN, s.start_hidden);
    toggle_set(IDC_RESTORE, s.restore_clipboard);
    set_edit(hwnd, IDC_WORDS, &s.custom_words.join("\r\n"));
    set_edit(hwnd, IDC_REPL, &settings::format_replacements(&s.replacements));

    for pack in crate::models::PACKS {
        let mark = if crate::models::have(pack.file) { "Ready  ·  " } else { "" };
        combo_add(hwnd, IDC_PACK, &format!("{mark}{}", pack.label));
    }
    combo_select(hwnd, IDC_PACK, 0);
    fill_history();
    let ready = if crate::models::english_ready() {
        "Model ready"
    } else {
        "Model not downloaded"
    };
    *STATUS.lock().unwrap() = ready.into();
}

unsafe fn read_settings(hwnd: HWND) -> Settings {
    let mut s = Settings::load();
    let shown = SHORTCUT.lock().unwrap().clone();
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
    s.sounds = toggle_get(IDC_SOUNDS);
    s.overlay = toggle_get(IDC_OVERLAY);
    s.autostart = toggle_get(IDC_AUTOSTART);
    s.append_space = toggle_get(IDC_SPACE);
    s.filler_removal = toggle_get(IDC_FILLER);
    s.start_hidden = toggle_get(IDC_HIDDEN);
    s.restore_clipboard = toggle_get(IDC_RESTORE);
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
    if sc.ctrl {
        parts.push("ctrl");
    }
    if sc.alt {
        parts.push("alt");
    }
    if sc.shift {
        parts.push("shift");
    }
    if sc.win {
        parts.push("win");
    }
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

unsafe fn handle_command(hwnd: HWND, id: i32, code: u32) {
    let panel = panel_hwnd();
    if id == IDC_SHORTCUT && code == BN_CLICKED {
        *CAPTURE_NEXT.lock().unwrap() = true;
        native::set_capturing(true);
        *SHORTCUT.lock().unwrap() = "Press shortcut".into();
        let _ = InvalidateRect(GetDlgItem(panel, IDC_SHORTCUT).unwrap_or_default(), None, true);
        let _ = SetFocus(settings_hwnd());
    } else if let Some(_) = toggle_index(id) {
        if code == BN_CLICKED {
            toggle_set(id, !toggle_get(id));
            let _ = InvalidateRect(GetDlgItem(panel, id).unwrap_or_default(), None, true);
        }
    } else if id == IDC_SAVE && code == BN_CLICKED {
        let s = read_settings(panel);
        let _ = s.save();
        native::set_autostart(s.autostart);
        native::set_shortcut(&s.shortcut);
        set_status("Saved");
        let main = native::find_main();
        let _ = PostMessageW(main, native::WM_CMDMSG, WPARAM(1), LPARAM(0));
    } else if id == IDC_DOWNLOAD && code == BN_CLICKED {
        let idx = SendMessageW(GetDlgItem(panel, IDC_PACK).unwrap(), CB_GETCURSEL, WPARAM(0), LPARAM(0)).0;
        if idx >= 0 {
            set_status("Downloading…");
            let main = native::find_main();
            let _ = PostMessageW(main, native::WM_CMDMSG, WPARAM(2), LPARAM(idx));
        }
    } else if id == IDC_FILE && code == BN_CLICKED {
        if let Some(path) = pick_wav(settings_hwnd()) {
            let main = native::find_main();
            let leaked = Box::into_raw(Box::new(path));
            let _ = PostMessageW(main, native::WM_CMDMSG, WPARAM(3), LPARAM(leaked as isize));
        }
    } else if (id == IDC_COPY && code == BN_CLICKED) || (id == IDC_HISTORY && code == LBN_DBLCLK) {
        copy_selected();
    } else if id == IDC_CLEAR && code == BN_CLICKED {
        crate::history::clear();
        fill_history();
        set_status("History cleared");
    }
    let _ = hwnd;
}

unsafe fn copy_selected() {
    let list = GetDlgItem(panel_hwnd(), IDC_HISTORY).unwrap_or_default();
    let idx = SendMessageW(list, LB_GETCURSEL, WPARAM(0), LPARAM(0)).0;
    let entries = crate::history::load();
    if idx >= 0 {
        if let Some(entry) = entries.get(idx as usize) {
            native::clipboard_set(&entry.text);
            set_status("Copied");
        }
    } else {
        set_status("Select a transcript");
    }
}

unsafe fn capture_key(vk: u32) -> bool {
    if !*CAPTURE_NEXT.lock().unwrap() {
        return false;
    }
    if vk == 0x1B {
        *CAPTURE_NEXT.lock().unwrap() = false;
        native::set_capturing(false);
        let s = Settings::load();
        *SHORTCUT.lock().unwrap() = native::Shortcut::parse(&s.shortcut)
            .map(|sc| sc.display())
            .unwrap_or(s.shortcut);
        let _ = InvalidateRect(GetDlgItem(panel_hwnd(), IDC_SHORTCUT).unwrap_or_default(), None, true);
        return true;
    }
    if ![0x10, 0x11, 0x12, 0x5B, 0x5C].contains(&vk) {
        let sc = native::Shortcut {
            ctrl: GetKeyState(0x11) < 0,
            alt: GetKeyState(0x12) < 0,
            shift: GetKeyState(0x10) < 0,
            win: GetKeyState(0x5B) < 0 || GetKeyState(0x5C) < 0,
            vk,
        };
        *SHORTCUT.lock().unwrap() = sc.display();
        *CAPTURE_NEXT.lock().unwrap() = false;
        native::set_capturing(false);
        let _ = InvalidateRect(GetDlgItem(panel_hwnd(), IDC_SHORTCUT).unwrap_or_default(), None, true);
    }
    true
}

unsafe extern "system" fn settings_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint_header(hwnd);
            LRESULT(0)
        }
        WM_SIZE => {
            layout(hwnd);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xffff) as i16 as i32;
            scroll_by(-delta / 4);
            LRESULT(0)
        }
        WM_VSCROLL => {
            let code = (wparam.0 & 0xffff) as u32;
            let step = match code {
                x if x == SB_LINEUP.0 as u32 => -scale(36),
                x if x == SB_LINEDOWN.0 as u32 => scale(36),
                x if x == SB_PAGEUP.0 as u32 => -scale(240),
                x if x == SB_PAGEDOWN.0 as u32 => scale(240),
                x if x == SB_THUMBTRACK.0 as u32 || x == SB_THUMBPOSITION.0 as u32 => {
                    let pos = ((wparam.0 >> 16) & 0xffff) as i32;
                    pos - SCROLL.load(Ordering::SeqCst)
                }
                _ => 0,
            };
            if step != 0 {
                scroll_by(step);
            }
            LRESULT(0)
        }
        WM_REFRESH => {
            if wparam.0 == 1 {
                fill_history();
            }
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xffff) as i32;
            let code = ((wparam.0 >> 16) & 0xffff) as u32;
            handle_command(hwnd, id, code);
            LRESULT(0)
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            if capture_key(wparam.0 as u32) {
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_SETTINGCHANGE => {
            DARK.store(system_dark(), Ordering::SeqCst);
            apply_chrome(hwnd);
            apply_control_themes(panel_hwnd());
            layout(hwnd);
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = ShowWindow(hwnd, SW_HIDE);
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let info = &mut *(lparam.0 as *mut MINMAXINFO);
            info.ptMinTrackSize.x = scale(560);
            info.ptMinTrackSize.y = scale(480);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn panel_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint_panel(hwnd);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xffff) as i16 as i32;
            scroll_by(-delta / 4);
            LRESULT(0)
        }
        WM_COMMAND | WM_DRAWITEM | WM_MEASUREITEM | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            // Controls are children of the panel, so their notifications arrive here.
            if msg == WM_COMMAND {
                let id = (wparam.0 & 0xffff) as i32;
                let code = ((wparam.0 >> 16) & 0xffff) as u32;
                if (id == IDC_WORDS || id == IDC_REPL) && code == EN_CHANGE {
                    sync_edit_scroll(GetDlgItem(hwnd, id).unwrap_or_default());
                }
                handle_command(hwnd, id, code);
                LRESULT(0)
            } else if msg == WM_MEASUREITEM {
                let mi = &mut *(lparam.0 as *mut MEASUREITEMSTRUCT);
                mi.itemHeight = if mi.CtlID == IDC_HISTORY as u32 {
                    scale(46) as u32
                } else {
                    scale(28) as u32
                };
                LRESULT(1)
            } else if msg == WM_DRAWITEM {
                let di = &*(lparam.0 as *const DRAWITEMSTRUCT);
                draw_item(di);
                LRESULT(1)
            } else {
                color_ctl(wparam, lparam)
            }
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            if capture_key(wparam.0 as u32) {
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn color_ctl(wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let hdc = HDC(wparam.0 as *mut _);
    let t = theme();
    SetTextColor(hdc, rgb(t.text));
    SetBkColor(hdc, rgb(t.input));
    let brush = CreateSolidBrush(rgb(t.input));
    // Brush lives for the life of the process; a handful of them is fine.
    let _ = lparam;
    LRESULT(brush.0 as isize)
}

fn scroll_by(delta: i32) {
    let hwnd = settings_hwnd();
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let view = (rc.bottom - rc.top - scale(HEADER_H)).max(1);
        let max_scroll = (CONTENT_H.load(Ordering::SeqCst) - view).max(0);
        let next = (SCROLL.load(Ordering::SeqCst) + delta).clamp(0, max_scroll);
        SCROLL.store(next, Ordering::SeqCst);
        layout(hwnd);
    }
}

unsafe fn paint_header(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let t = theme();
    let mem = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, rc.right, scale(HEADER_H));
    let old = SelectObject(mem, bmp);
    let header = RECT {
        left: 0,
        top: 0,
        right: rc.right,
        bottom: scale(HEADER_H),
    };
    if MICA.load(Ordering::SeqCst) {
        let black = CreateSolidBrush(COLORREF(0));
        FillRect(mem, &header, black);
        let _ = DeleteObject(black);
    } else {
        let brush = CreateSolidBrush(rgb(t.bg));
        FillRect(mem, &header, brush);
        let _ = DeleteObject(brush);
    }
    draw_header_content(mem, rc.right, t);
    let _ = BitBlt(hdc, 0, 0, rc.right, scale(HEADER_H), mem, 0, 0, SRCCOPY);
    SelectObject(mem, old);
    let _ = DeleteObject(bmp);
    let _ = DeleteDC(mem);
    let _ = EndPaint(hwnd, &ps);
}

unsafe fn draw_header_content(hdc: HDC, width: i32, t: Theme) {
    let mut g = std::ptr::null_mut();
    if GdipCreateFromHDC(hdc, &mut g).0 != 0 {
        return;
    }
    let _ = GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
    let _ = GdipSetTextRenderingHint(g, TextRenderingHintClearTypeGridFit);
    let header_h = scale(HEADER_H);
    let icon_size = scale(32);
    let icon_x = scale(18);
    let icon_y = (header_h - icon_size) / 2;
    let icon = native::load_icon_id(1, icon_size);
    let mut bmp = std::ptr::null_mut();
    if GdipCreateBitmapFromHICON(icon, &mut bmp).0 == 0 {
        let _ = GdipDrawImageRectI(g, bmp as *mut GpImage, icon_x, icon_y, icon_size, icon_size);
        let _ = GdipDisposeImage(bmp as *mut GpImage);
    }
    let text_x = icon_x + icon_size + scale(12);
    let title_h = scale(22);
    let sub_h = scale(16);
    let block_h = title_h + sub_h;
    let block_y = (header_h - block_h) / 2;
    draw_text(g, "TinyTalk", text_x, block_y, scale(220), title_h, 18.0, true, t.text);
    draw_text(g, "Offline dictation", text_x, block_y + title_h, scale(220), sub_h, 12.0, false, t.muted);
    let status = STATUS.lock().unwrap().clone();
    let pill_w = scale(168).min(width / 2);
    let pill_h = scale(28);
    let pill_x = width - pill_w - scale(18);
    let pill_y = (header_h - pill_h) / 2;
    let color = if status.to_ascii_lowercase().contains("fail") || status.to_ascii_lowercase().contains("not ") {
        t.bad
    } else if status.to_ascii_lowercase().contains("ready") || status == "Saved" || status == "Copied" {
        t.ok
    } else {
        t.accent
    };
    fill_round(g, pill_x, pill_y, pill_w, pill_h, pill_h / 2, with_alpha(color, 40));
    let dot = scale(8);
    fill_ellipse(g, pill_x + scale(12), pill_y + (pill_h - dot) / 2, dot, dot, color);
    draw_text_vcenter(
        g,
        &status,
        pill_x + scale(26),
        pill_y,
        pill_w - scale(36),
        pill_h,
        12.0,
        false,
        t.text,
    );
    let _ = GdipDeleteGraphics(g);
}

unsafe fn paint_panel(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let t = theme();
    let mem = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, rc.right.max(1), rc.bottom.max(1));
    let old = SelectObject(mem, bmp);
    if MICA.load(Ordering::SeqCst) {
        let black = CreateSolidBrush(COLORREF(0));
        FillRect(mem, &rc, black);
        let _ = DeleteObject(black);
    } else {
        let brush = CreateSolidBrush(rgb(t.bg));
        FillRect(mem, &rc, brush);
        let _ = DeleteObject(brush);
    }
    let scroll = SCROLL.load(Ordering::SeqCst);
    let items = PAINT.lock().unwrap().clone();
    let mut g = std::ptr::null_mut();
    if GdipCreateFromHDC(mem, &mut g).0 == 0 {
        let _ = GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        let _ = GdipSetTextRenderingHint(g, TextRenderingHintClearTypeGridFit);
        for item in items {
            match item {
                PaintItem::Card { x, y, w, h } => {
                    fill_round(g, x, y - scroll, w, h, scale(10), t.card);
                    stroke_round(g, x, y - scroll, w, h, scale(10), t.border);
                }
                PaintItem::Section { x, y, text } => {
                    draw_text(g, text, x, y - scroll, scale(240), scale(22), 13.0, true, t.accent);
                }
                PaintItem::Label { x, y, w, text } => {
                    draw_text(g, text, x, y - scroll, w, scale(22), 14.0, false, t.text);
                }
            }
        }
        let _ = GdipDeleteGraphics(g);
    }
    let _ = BitBlt(hdc, 0, 0, rc.right, rc.bottom, mem, 0, 0, SRCCOPY);
    SelectObject(mem, old);
    let _ = DeleteObject(bmp);
    let _ = DeleteDC(mem);
    let _ = EndPaint(hwnd, &ps);
}

unsafe fn draw_item(di: &DRAWITEMSTRUCT) {
    let t = theme();
    let id = di.CtlID as i32;
    let rc = di.rcItem;
    if di.CtlType == ODT_BUTTON {
        draw_button(di.hDC, rc, id, di.itemState.0 & ODS_SELECTED.0 != 0, t);
    } else if di.CtlType == ODT_COMBOBOX {
        draw_combo(di, t);
    } else if di.CtlType == ODT_LISTBOX {
        draw_history(di, t);
    }
}

unsafe fn draw_button(hdc: HDC, rc: RECT, id: i32, pressed: bool, t: Theme) {
    // Owner-draw buttons erase to white. Paint the card first so rounded edges
    // blend into the card instead of leaving a white box or halo.
    let card = CreateSolidBrush(rgb(t.card));
    FillRect(hdc, &rc, card);
    let _ = DeleteObject(card);
    let mut g = std::ptr::null_mut();
    if GdipCreateFromHDC(hdc, &mut g).0 != 0 {
        return;
    }
    let _ = GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
    let w = rc.right - rc.left;
    let h = rc.bottom - rc.top;
    if toggle_index(id).is_some() {
        let on = toggle_get(id);
        let track = if on { t.accent } else { t.track };
        let track_h = (h - 6).max(12);
        let track_y = rc.top + (h - track_h) / 2;
        fill_round(g, rc.left, track_y, w, track_h, track_h / 2, track);
        let knob = track_h - 4;
        let ky = track_y + 2;
        let kx = if on { rc.right - knob - 3 } else { rc.left + 3 };
        fill_ellipse(g, kx, ky, knob, knob, 0xFFF4F4F4);
    } else if id == IDC_SHORTCUT {
        let bg = CreateSolidBrush(rgb(t.card));
        FillRect(hdc, &rc, bg);
        let _ = DeleteObject(bg);
        fill_round(g, rc.left, rc.top, w, h, scale(8), t.input);
        stroke_round(g, rc.left, rc.top, w, h, scale(8), if *CAPTURE_NEXT.lock().unwrap() { t.accent } else { t.border });
        let text = SHORTCUT.lock().unwrap().clone();
        draw_keycaps(g, &text, rc, t);
    } else {
        let bg = CreateSolidBrush(rgb(t.card));
        FillRect(hdc, &rc, bg);
        let _ = DeleteObject(bg);
        let primary = id == IDC_SAVE;
        let fill = if primary {
            if pressed { with_alpha(t.accent, 220) } else { t.accent }
        } else if pressed {
            t.selected
        } else {
            t.input
        };
        fill_round(g, rc.left, rc.top, w, h, scale(8), fill);
        if !primary {
            stroke_round(g, rc.left, rc.top, w, h, scale(8), t.border);
        }
        let label = match id {
            IDC_SAVE => "Save",
            IDC_DOWNLOAD => "Download",
            IDC_FILE => "Transcribe WAV",
            IDC_COPY => "Copy selected",
            IDC_CLEAR => "Clear history",
            _ => "",
        };
        let color = if primary { t.accent_text } else { t.text };
        draw_text_center(g, label, rc, 13.0, true, color);
    }
    let _ = GdipDeleteGraphics(g);
}

unsafe fn draw_keycaps(g: *mut GpGraphics, text: &str, rc: RECT, t: Theme) {
    if text == "Press shortcut" {
        draw_text_center(g, text, rc, 13.0, false, t.accent);
        return;
    }
    let parts: Vec<&str> = text.split('+').collect();
    let mut x = rc.left + scale(8);
    let y = rc.top + scale(5);
    let h = (rc.bottom - rc.top) - scale(10);
    for (i, part) in parts.iter().enumerate() {
        let tw = scale(20) + part.chars().count() as i32 * scale(8);
        fill_round(g, x, y, tw, h, scale(6), t.card);
        stroke_round(g, x, y, tw, h, scale(6), t.border);
        draw_text_center(
            g,
            part,
            RECT {
                left: x,
                top: y,
                right: x + tw,
                bottom: y + h,
            },
            12.0,
            true,
            t.text,
        );
        x += tw + scale(8);
        if i + 1 < parts.len() {
            draw_text(g, "+", x, y + scale(2), scale(12), h, 12.0, false, t.muted);
            x += scale(14);
        }
    }
}

unsafe fn draw_combo(di: &DRAWITEMSTRUCT, t: Theme) {
    let hdc = di.hDC;
    let rc = di.rcItem;
    let selected = di.itemState.0 & ODS_SELECTED.0 != 0;
    let bg = if selected { t.selected } else { t.input };
    let brush = CreateSolidBrush(rgb(bg));
    FillRect(hdc, &rc, brush);
    let _ = DeleteObject(brush);
    let mut text = String::new();
    if di.itemID != u32::MAX {
        let len = SendMessageW(di.hwndItem, CB_GETLBTEXTLEN, WPARAM(di.itemID as usize), LPARAM(0)).0;
        if len > 0 {
            let mut buf = vec![0u16; len as usize + 1];
            let _ = SendMessageW(di.hwndItem, CB_GETLBTEXT, WPARAM(di.itemID as usize), LPARAM(buf.as_mut_ptr() as isize));
            text = String::from_utf16_lossy(&buf[..len as usize]);
        }
    }
    let mut g = std::ptr::null_mut();
    if GdipCreateFromHDC(hdc, &mut g).0 == 0 {
        let _ = GdipSetTextRenderingHint(g, TextRenderingHintClearTypeGridFit);
        draw_text(
            g,
            &text,
            rc.left + scale(8),
            rc.top + scale(4),
            rc.right - rc.left - scale(24),
            rc.bottom - rc.top,
            13.0,
            false,
            t.text,
        );
        let _ = GdipDeleteGraphics(g);
    }
}

unsafe fn draw_history(di: &DRAWITEMSTRUCT, t: Theme) {
    if di.itemID == u32::MAX {
        return;
    }
    let hdc = di.hDC;
    let rc = di.rcItem;
    let selected = di.itemState.0 & ODS_SELECTED.0 != 0;
    let brush = CreateSolidBrush(rgb(if selected { t.selected } else { t.card }));
    FillRect(hdc, &rc, brush);
    let _ = DeleteObject(brush);
    let len = SendMessageW(di.hwndItem, LB_GETTEXTLEN, WPARAM(di.itemID as usize), LPARAM(0)).0;
    if len <= 0 {
        return;
    }
    let mut buf = vec![0u16; len as usize + 1];
    let _ = SendMessageW(di.hwndItem, LB_GETTEXT, WPARAM(di.itemID as usize), LPARAM(buf.as_mut_ptr() as isize));
    let line = String::from_utf16_lossy(&buf[..len as usize]);
    let (when, text) = line.split_once("  ").unwrap_or(("", line.as_str()));
    let mut g = std::ptr::null_mut();
    if GdipCreateFromHDC(hdc, &mut g).0 == 0 {
        let _ = GdipSetTextRenderingHint(g, TextRenderingHintClearTypeGridFit);
        draw_text(g, when, rc.left + scale(10), rc.top + scale(4), rc.right - rc.left - scale(16), scale(16), 11.0, false, t.muted);
        draw_text(g, text, rc.left + scale(10), rc.top + scale(20), rc.right - rc.left - scale(16), scale(22), 14.0, false, t.text);
        let _ = GdipDeleteGraphics(g);
    }
}

unsafe fn paint_overlay(hwnd: HWND) {
    let w = OVERLAY_W;
    let h = OVERLAY_H;
    let screen = GetDC(HWND::default());
    let mem = CreateCompatibleDC(screen);
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0 as u32,
            ..Default::default()
        },
        ..Default::default()
    };
    let dib = CreateDIBSection(mem, &bmi, DIB_RGB_COLORS, &mut bits, HANDLE::default(), 0).unwrap_or_default();
    let old = SelectObject(mem, dib);
    if !bits.is_null() {
        std::ptr::write_bytes(bits as *mut u8, 0, (w * h * 4) as usize);
    }
    let mut bmp = std::ptr::null_mut();
    // PixelFormat32bppPARGB
    if GdipCreateBitmapFromScan0(w, h, w * 4, 925707, Some(bits as *const u8), &mut bmp).0 == 0 {
        let mut g = std::ptr::null_mut();
        if GdipGetImageGraphicsContext(bmp as *mut GpImage, &mut g).0 == 0 {
            let _ = GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
            let _ = GdipSetTextRenderingHint(g, TextRenderingHintAntiAlias);
            let _ = GdipGraphicsClear(g, 0x00000000);
            fill_round(g, 1, 1, w - 2, h - 2, 25, 0xF21C1C1C);
            stroke_round(g, 1, 1, w - 2, h - 2, 25, 0xFF2AA8B8);
            let text = OVERLAY_TEXT.lock().unwrap().clone();
            let busy = text.to_ascii_lowercase().contains("transcrib");
            let failed = text.to_ascii_lowercase().contains("no microphone");
            let listening = text.is_empty() || text.eq_ignore_ascii_case("listening");
            let speaking = SPEECH.load(Ordering::SeqCst) || (!listening && !busy && !failed);
            if busy {
                draw_spinner(g, 24, h / 2);
            } else if failed {
                fill_ellipse(g, 16, h / 2 - 8, 16, 16, 0xFFFF6B6B);
            } else {
                draw_wave(g, 14, h / 2);
            }
            let text_x = 46;
            let text_w = w - text_x - 16;
            if busy || failed || (listening && !speaking) {
                let label = if text.is_empty() { "Listening" } else { text.as_str() };
                draw_text_vcenter(g, label, text_x, 0, text_w, h, 14.0, true, 0xFFF5F5F5);
            } else if !listening {
                draw_live_text(g, &text, text_x, text_w, h);
            }
            let _ = GdipDeleteGraphics(g);
        }
        // Copy GDI+ bitmap pixels into the DIB. Scan0 already points at the DIB, so the draw landed there.
        let _ = GdipDisposeImage(bmp as *mut GpImage);
    }
    let size = SIZE { cx: w, cy: h };
    let src = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let _ = UpdateLayeredWindow(
        hwnd,
        screen,
        None,
        Some(&size),
        mem,
        Some(&src),
        COLORREF(0),
        Some(&blend),
        ULW_ALPHA,
    );
    SelectObject(mem, old);
    let _ = DeleteObject(dib);
    let _ = DeleteDC(mem);
    let _ = ReleaseDC(HWND::default(), screen);
}

unsafe fn draw_wave(g: *mut GpGraphics, x: i32, cy: i32) {
    let level = LEVEL.load(Ordering::SeqCst) as f32 / 1000.0;
    let tick = SPIN.load(Ordering::SeqCst) as f32;
    for i in 0..4 {
        let phase = tick * 0.35 + i as f32 * 0.8;
        let wobble = (phase.sin() * 0.5 + 0.5) * 0.65 + 0.35;
        let amp = (0.18 + level * 1.6).clamp(0.18, 1.0) * wobble;
        let bh = (6.0 + amp * 16.0) as i32;
        let bx = x + i * 6;
        fill_round(g, bx, cy - bh / 2, 3, bh, 2, 0xFF2AA8B8);
    }
}

unsafe fn draw_live_text(g: *mut GpGraphics, text: &str, x: i32, view_w: i32, h: i32) {
    let width = measure_text(g, text, 14.0, true) + 6.0;
    let target = (width - view_w as f32).max(0.0);
    let mut scroll = TEXT_SCROLL.lock().unwrap();
    let delta = target - *scroll;
    if delta.abs() < 0.4 {
        *scroll = target;
    } else if delta > 0.0 {
        // Catch the newest words quickly, then ease the last pixels.
        *scroll += delta * 0.55;
    } else {
        *scroll += delta * 0.35;
    }
    let offset = *scroll;
    drop(scroll);
    let _ = GdipSetClipRectI(g, x, 4, view_w, h - 8, CombineModeReplace);
    draw_text_vcenter(g, text, x - offset as i32, 0, width as i32 + 8, h, 14.0, true, 0xFFF5F5F5);
    let _ = GdipResetClip(g);
    if offset > 1.0 {
        let fade_w = 28;
        let rect = RectF {
            X: x as f32,
            Y: 2.0,
            Width: fade_w as f32,
            Height: (h - 4) as f32,
        };
        let mut brush = std::ptr::null_mut();
        if GdipCreateLineBrushFromRect(
            &rect,
            0xF21C1C1C,
            0x001C1C1C,
            LinearGradientModeHorizontal,
            WrapModeTile,
            &mut brush,
        )
        .0 == 0
        {
            let _ = GdipFillRectangle(g, brush as *mut GpBrush, rect.X, rect.Y, rect.Width, rect.Height);
            let _ = GdipDeleteBrush(brush as *mut GpBrush);
        }
    }
}

unsafe fn measure_text(g: *mut GpGraphics, text: &str, size: f32, bold: bool) -> f32 {
    let mut family = std::ptr::null_mut();
    let name = wide("Segoe UI");
    if GdipCreateFontFamilyFromName(PCWSTR(name.as_ptr()), std::ptr::null_mut(), &mut family).0 != 0 {
        return text.len() as f32 * size * 0.55;
    }
    let mut font = std::ptr::null_mut();
    let style = if bold { FontStyleBold.0 } else { FontStyleRegular.0 };
    let mut width = text.len() as f32 * size * 0.55;
    if GdipCreateFont(family, size, style, UnitPixel, &mut font).0 == 0 {
        let layout = RectF {
            X: 0.0,
            Y: 0.0,
            Width: 4000.0,
            Height: 40.0,
        };
        let mut bounds = RectF::default();
        let wide_text = wide(text);
        let _ = GdipMeasureString(
            g,
            PCWSTR(wide_text.as_ptr()),
            -1,
            font,
            &layout,
            std::ptr::null(),
            &mut bounds,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        width = bounds.Width;
        let _ = GdipDeleteFont(font);
    }
    let _ = GdipDeleteFontFamily(family);
    width
}

unsafe fn draw_spinner(g: *mut GpGraphics, cx: i32, cy: i32) {
    let angle = (SPIN.load(Ordering::SeqCst) * 12) as f32;
    let mut pen = std::ptr::null_mut();
    if GdipCreatePen1(0xFF3DDCFF, 3.0, UnitPixel, &mut pen).0 == 0 {
        let _ = GdipDrawArc(g, pen, (cx - 10) as f32, (cy - 10) as f32, 20.0, 20.0, angle, 270.0);
        let _ = GdipDeletePen(pen);
    }
}

unsafe extern "system" fn overlay_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            SPIN.fetch_add(1, Ordering::SeqCst);
            paint_overlay(hwnd);
            LRESULT(0)
        }
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn with_alpha(argb: u32, alpha: u32) -> u32 {
    (argb & 0x00FFFFFF) | (alpha << 24)
}

unsafe fn fill_round(g: *mut GpGraphics, x: i32, y: i32, w: i32, h: i32, r: i32, color: u32) {
    if w <= 0 || h <= 0 {
        return;
    }
    let mut path = std::ptr::null_mut();
    if GdipCreatePath(FillModeAlternate, &mut path).0 != 0 {
        return;
    }
    add_round(path, x, y, w, h, r);
    let mut brush = std::ptr::null_mut();
    if GdipCreateSolidFill(color, &mut brush).0 == 0 {
        let _ = GdipFillPath(g, brush as *mut GpBrush, path);
        let _ = GdipDeleteBrush(brush as *mut GpBrush);
    }
    let _ = GdipDeletePath(path);
}

unsafe fn stroke_round(g: *mut GpGraphics, x: i32, y: i32, w: i32, h: i32, r: i32, color: u32) {
    let mut path = std::ptr::null_mut();
    if GdipCreatePath(FillModeAlternate, &mut path).0 != 0 {
        return;
    }
    add_round(path, x, y, w, h, r);
    let mut pen = std::ptr::null_mut();
    if GdipCreatePen1(color, 1.0, UnitPixel, &mut pen).0 == 0 {
        let _ = GdipDrawPath(g, pen, path);
        let _ = GdipDeletePen(pen);
    }
    let _ = GdipDeletePath(path);
}

unsafe fn add_round(path: *mut GpPath, x: i32, y: i32, w: i32, h: i32, r: i32) {
    let r = r.min(w / 2).min(h / 2).max(1);
    let d = r * 2;
    let _ = GdipAddPathArcI(path, x, y, d, d, 180.0, 90.0);
    let _ = GdipAddPathArcI(path, x + w - d, y, d, d, 270.0, 90.0);
    let _ = GdipAddPathArcI(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
    let _ = GdipAddPathArcI(path, x, y + h - d, d, d, 90.0, 90.0);
    let _ = GdipClosePathFigure(path);
}

unsafe fn fill_ellipse(g: *mut GpGraphics, x: i32, y: i32, w: i32, h: i32, color: u32) {
    let mut brush = std::ptr::null_mut();
    if GdipCreateSolidFill(color, &mut brush).0 == 0 {
        let _ = GdipFillEllipseI(g, brush as *mut GpBrush, x, y, w, h);
        let _ = GdipDeleteBrush(brush as *mut GpBrush);
    }
}

unsafe fn draw_text(g: *mut GpGraphics, text: &str, x: i32, y: i32, w: i32, h: i32, size: f32, bold: bool, color: u32) {
    let mut family = std::ptr::null_mut();
    let name = wide("Segoe UI");
    if GdipCreateFontFamilyFromName(PCWSTR(name.as_ptr()), std::ptr::null_mut(), &mut family).0 != 0 {
        return;
    }
    let mut font = std::ptr::null_mut();
    let style = if bold { FontStyleBold.0 } else { FontStyleRegular.0 };
    let px = size * DPI.load(Ordering::SeqCst).max(96) as f32 / 96.0;
    if GdipCreateFont(family, px, style, UnitPixel, &mut font).0 == 0 {
        let mut format = std::ptr::null_mut();
        let _ = GdipCreateStringFormat(0, 0, &mut format);
        let _ = GdipSetStringFormatTrimming(format, StringTrimmingEllipsisCharacter);
        let mut brush = std::ptr::null_mut();
        if GdipCreateSolidFill(color, &mut brush).0 == 0 {
            let rect = RectF {
                X: x as f32,
                Y: y as f32,
                Width: w as f32,
                Height: h as f32,
            };
            let wide_text = wide(text);
            let _ = GdipDrawString(
                g,
                PCWSTR(wide_text.as_ptr()),
                -1,
                font,
                &rect,
                format,
                brush as *const GpBrush,
            );
            let _ = GdipDeleteBrush(brush as *mut GpBrush);
        }
        let _ = GdipDeleteStringFormat(format);
        let _ = GdipDeleteFont(font);
    }
    let _ = GdipDeleteFontFamily(family);
}

unsafe fn draw_text_vcenter(
    g: *mut GpGraphics,
    text: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    size: f32,
    bold: bool,
    color: u32,
) {
    let mut family = std::ptr::null_mut();
    let name = wide("Segoe UI");
    if GdipCreateFontFamilyFromName(PCWSTR(name.as_ptr()), std::ptr::null_mut(), &mut family).0 != 0 {
        return;
    }
    let mut font = std::ptr::null_mut();
    let style = if bold { FontStyleBold.0 } else { FontStyleRegular.0 };
    let px = size * DPI.load(Ordering::SeqCst).max(96) as f32 / 96.0;
    if GdipCreateFont(family, px, style, UnitPixel, &mut font).0 == 0 {
        let mut format = std::ptr::null_mut();
        let _ = GdipCreateStringFormat(0, 0, &mut format);
        let _ = GdipSetStringFormatLineAlign(format, StringAlignmentCenter);
        let _ = GdipSetStringFormatTrimming(format, StringTrimmingEllipsisCharacter);
        let mut brush = std::ptr::null_mut();
        if GdipCreateSolidFill(color, &mut brush).0 == 0 {
            let rect = RectF {
                X: x as f32,
                Y: y as f32,
                Width: w as f32,
                Height: h as f32,
            };
            let wide_text = wide(text);
            let _ = GdipDrawString(g, PCWSTR(wide_text.as_ptr()), -1, font, &rect, format, brush as *const GpBrush);
            let _ = GdipDeleteBrush(brush as *mut GpBrush);
        }
        let _ = GdipDeleteStringFormat(format);
        let _ = GdipDeleteFont(font);
    }
    let _ = GdipDeleteFontFamily(family);
}

unsafe fn subclass_combo(hwnd: HWND) {
    if hwnd.0.is_null() {
        return;
    }
    let prev = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, combo_proc as *const () as isize);
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, prev);
    let mut slot = COMBO_PROC.lock().unwrap();
    if *slot == 0 {
        *slot = prev;
    }
}

unsafe extern "system" fn combo_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let prev = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    let call = || {
        CallWindowProcW(
            std::mem::transmute::<isize, WNDPROC>(prev),
            hwnd,
            msg,
            wparam,
            lparam,
        )
    };
    match msg {
        WM_PAINT => {
            paint_combo(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        _ => call(),
    }
}

unsafe fn paint_combo(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let t = theme();
    let card = CreateSolidBrush(rgb(t.card));
    FillRect(hdc, &rc, card);
    let _ = DeleteObject(card);
    let mut g = std::ptr::null_mut();
    if GdipCreateFromHDC(hdc, &mut g).0 == 0 {
        let _ = GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        let _ = GdipSetTextRenderingHint(g, TextRenderingHintClearTypeGridFit);
        fill_round(g, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, scale(6), t.input);
        stroke_round(g, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, scale(6), t.border);
        let idx = SendMessageW(hwnd, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0;
        let mut text = String::new();
        if idx >= 0 {
            let len = SendMessageW(hwnd, CB_GETLBTEXTLEN, WPARAM(idx as usize), LPARAM(0)).0;
            if len > 0 {
                let mut buf = vec![0u16; len as usize + 1];
                let _ = SendMessageW(hwnd, CB_GETLBTEXT, WPARAM(idx as usize), LPARAM(buf.as_mut_ptr() as isize));
                text = String::from_utf16_lossy(&buf[..len as usize]);
            }
        }
        draw_text_vcenter(g, &text, rc.left + scale(10), rc.top, rc.right - rc.left - scale(36), rc.bottom - rc.top, 13.0, false, t.text);
        let cx = rc.right - scale(16);
        let cy = (rc.top + rc.bottom) / 2;
        let mut pen = std::ptr::null_mut();
        if GdipCreatePen1(t.muted, 1.6, UnitPixel, &mut pen).0 == 0 {
            let _ = GdipDrawLineI(g, pen, cx - scale(4), cy - scale(2), cx, cy + scale(3));
            let _ = GdipDrawLineI(g, pen, cx, cy + scale(3), cx + scale(4), cy - scale(2));
            let _ = GdipDeletePen(pen);
        }
        let _ = GdipDeleteGraphics(g);
    }
    let _ = EndPaint(hwnd, &ps);
    theme_combo_list(hwnd);
}

unsafe fn theme_combo_list(hwnd: HWND) {
    let mut info = COMBOBOXINFO {
        cbSize: std::mem::size_of::<COMBOBOXINFO>() as u32,
        ..Default::default()
    };
    if GetComboBoxInfo(hwnd, &mut info).is_ok() && !info.hwndList.0.is_null() {
        let name = if DARK.load(Ordering::SeqCst) {
            wide("DarkMode_Explorer")
        } else {
            wide("")
        };
        let _ = SetWindowTheme(info.hwndList, PCWSTR(name.as_ptr()), PCWSTR::null());
    }
}

unsafe fn apply_control_themes(panel: HWND) {
    if panel.0.is_null() {
        return;
    }
    let dark = DARK.load(Ordering::SeqCst);
    let name = wide(if dark { "DarkMode_Explorer" } else { "" });
    for id in [IDC_WORDS, IDC_REPL, IDC_HISTORY, IDC_MODE, IDC_MIC, IDC_LANG, IDC_PASTE, IDC_PACK] {
        let ctl = GetDlgItem(panel, id).unwrap_or_default();
        if !ctl.0.is_null() {
            let _ = SetWindowTheme(ctl, PCWSTR(name.as_ptr()), PCWSTR::null());
        }
    }
}

unsafe fn sync_edit_scroll(hwnd: HWND) {
    if hwnd.0.is_null() {
        return;
    }
    let lines = SendMessageW(hwnd, EM_GETLINECOUNT, WPARAM(0), LPARAM(0)).0;
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let line_h = scale(18).max(1);
    let visible = ((rc.bottom - rc.top) / line_h).max(1);
    let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
    let want = if lines > visible as isize {
        style | WS_VSCROLL.0
    } else {
        style & !WS_VSCROLL.0
    };
    if want != style {
        SetWindowLongPtrW(hwnd, GWL_STYLE, want as isize);
        let _ = SetWindowPos(
            hwnd,
            HWND::default(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED,
        );
    }
    let name = wide(if DARK.load(Ordering::SeqCst) { "DarkMode_Explorer" } else { "" });
    let _ = SetWindowTheme(hwnd, PCWSTR(name.as_ptr()), PCWSTR::null());
}

unsafe fn draw_text_center(g: *mut GpGraphics, text: &str, rc: RECT, size: f32, bold: bool, color: u32) {
    let mut family = std::ptr::null_mut();
    let name = wide("Segoe UI");
    if GdipCreateFontFamilyFromName(PCWSTR(name.as_ptr()), std::ptr::null_mut(), &mut family).0 != 0 {
        return;
    }
    let mut font = std::ptr::null_mut();
    let style = if bold { FontStyleBold.0 } else { FontStyleRegular.0 };
    let px = size * DPI.load(Ordering::SeqCst).max(96) as f32 / 96.0;
    if GdipCreateFont(family, px, style, UnitPixel, &mut font).0 == 0 {
        let mut format = std::ptr::null_mut();
        let _ = GdipCreateStringFormat(0, 0, &mut format);
        let _ = GdipSetStringFormatAlign(format, StringAlignmentCenter);
        let _ = GdipSetStringFormatLineAlign(format, StringAlignmentCenter);
        let mut brush = std::ptr::null_mut();
        if GdipCreateSolidFill(color, &mut brush).0 == 0 {
            let rect = RectF {
                X: rc.left as f32,
                Y: rc.top as f32,
                Width: (rc.right - rc.left) as f32,
                Height: (rc.bottom - rc.top) as f32,
            };
            let wide_text = wide(text);
            let _ = GdipDrawString(g, PCWSTR(wide_text.as_ptr()), -1, font, &rect, format, brush as *const GpBrush);
            let _ = GdipDeleteBrush(brush as *mut GpBrush);
        }
        let _ = GdipDeleteStringFormat(format);
        let _ = GdipDeleteFont(font);
    }
    let _ = GdipDeleteFontFamily(family);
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
