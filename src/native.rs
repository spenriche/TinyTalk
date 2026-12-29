#![allow(non_snake_case)]

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Mutex;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_TRAY: u32 = WM_APP + 1;
pub const WM_UI: u32 = WM_APP + 2;
pub const WM_KEYEV: u32 = WM_APP + 3;
pub const WM_CMDMSG: u32 = WM_APP + 4;
pub const WM_TRAYSTATE: u32 = WM_APP + 5;

pub const TRAY_IDLE: usize = 0;
pub const TRAY_REC: usize = 1;
pub const TRAY_BUSY: usize = 2;

pub const KEY_DOWN: usize = 1;
pub const KEY_UP: usize = 2;
pub const KEY_ESC: usize = 3;

static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
static HOOK: AtomicIsize = AtomicIsize::new(0);
static CAPTURING: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug)]
pub struct Shortcut {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub vk: u32,
}

impl Shortcut {
    pub fn parse(text: &str) -> Option<Self> {
        let mut s = Shortcut {
            ctrl: false,
            alt: false,
            shift: false,
            win: false,
            vk: 0,
        };
        for part in text.split('+') {
            match part.trim().to_ascii_lowercase().as_str() {
                "ctrl" | "control" => s.ctrl = true,
                "alt" => s.alt = true,
                "shift" => s.shift = true,
                "win" | "super" | "meta" => s.win = true,
                "space" => s.vk = VK_SPACE.0 as u32,
                "escape" | "esc" => s.vk = VK_ESCAPE.0 as u32,
                "tab" => s.vk = VK_TAB.0 as u32,
                other if other.len() == 1 => {
                    let c = other.chars().next().unwrap().to_ascii_uppercase();
                    s.vk = c as u32;
                }
                other if other.starts_with('f') => {
                    if let Ok(n) = other[1..].parse::<u32>() {
                        if (1..=24).contains(&n) {
                            s.vk = VK_F1.0 as u32 + n - 1;
                        }
                    }
                }
                _ => {}
            }
        }
        if s.vk == 0 { None } else { Some(s) }
    }

    pub fn display(&self) -> String {
        let mut parts = Vec::new();
        if self.ctrl { parts.push("Ctrl"); }
        if self.alt { parts.push("Alt"); }
        if self.shift { parts.push("Shift"); }
        if self.win { parts.push("Win"); }
        parts.push(vk_name(self.vk));
        parts.join("+")
    }
}

fn vk_name(vk: u32) -> &'static str {
    match vk {
        x if x == VK_SPACE.0 as u32 => "Space",
        x if x == VK_ESCAPE.0 as u32 => "Esc",
        x if x == VK_TAB.0 as u32 => "Tab",
        x if (VK_F1.0 as u32..=VK_F24.0 as u32).contains(&x) => {
            const NAMES: [&str; 24] = [
                "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
                "F13", "F14", "F15", "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
            ];
            NAMES[(x - VK_F1.0 as u32) as usize]
        }
        x if (b'A' as u32..=b'Z' as u32).contains(&x) => {
            const LETTERS: [&str; 26] = [
                "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M",
                "N", "O", "P", "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z",
            ];
            LETTERS[(x - b'A' as u32) as usize]
        }
        _ => "Key",
    }
}

fn key_down(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(vk.0 as i32) as u16 & 0x8000 != 0 }
}

fn modifiers_match(sc: &Shortcut) -> bool {
    key_down(VK_CONTROL) == sc.ctrl
        && key_down(VK_MENU) == sc.alt
        && key_down(VK_SHIFT) == sc.shift
        && (key_down(VK_LWIN) || key_down(VK_RWIN)) == sc.win
}

static CURRENT: Mutex<Option<Shortcut>> = Mutex::new(None);
static HELD: AtomicBool = AtomicBool::new(false);

pub fn set_shortcut(text: &str) {
    *CURRENT.lock().unwrap() = Shortcut::parse(text);
    HELD.store(false, Ordering::SeqCst);
}

pub fn set_capturing(on: bool) {
    CAPTURING.store(on, Ordering::SeqCst);
}

pub fn install_hook() {
    unsafe {
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), HINSTANCE::default(), 0);
        if let Ok(h) = hook {
            HOOK.store(h.0 as isize, Ordering::SeqCst);
        }
    }
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && !CAPTURING.load(Ordering::SeqCst) {
        let info = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        let down = wparam.0 == WM_KEYDOWN as usize || wparam.0 == WM_SYSKEYDOWN as usize;
        let up = wparam.0 == WM_KEYUP as usize || wparam.0 == WM_SYSKEYUP as usize;
        let hwnd = HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _);
        if info.vkCode == VK_ESCAPE.0 as u32 && down {
            let _ = PostMessageW(hwnd, WM_KEYEV, WPARAM(KEY_ESC), LPARAM(0));
        }
        let current = CURRENT.lock().ok().and_then(|g| g.clone());
        if let Some(sc) = current {
            if info.vkCode == sc.vk {
                if down && modifiers_match(&sc) {
                    if !HELD.swap(true, Ordering::SeqCst) {
                        let _ = PostMessageW(hwnd, WM_KEYEV, WPARAM(KEY_DOWN), LPARAM(0));
                    }
                    return LRESULT(1);
                }
                if up && HELD.swap(false, Ordering::SeqCst) {
                    let _ = PostMessageW(hwnd, WM_KEYEV, WPARAM(KEY_UP), LPARAM(0));
                    return LRESULT(1);
                }
            }
        }
    }
    CallNextHookEx(HHOOK::default(), code, wparam, lparam)
}

pub fn modifiers_released() -> bool {
    !key_down(VK_CONTROL) && !key_down(VK_MENU) && !key_down(VK_SHIFT) && !key_down(VK_LWIN) && !key_down(VK_RWIN)
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn load_icon() -> HICON {
    load_icon_id(1, 32)
}

pub fn load_icon_id(id: u16, size: i32) -> HICON {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let handle = LoadImageW(
            hinst,
            PCWSTR(id as usize as *const u16),
            IMAGE_ICON,
            size,
            size,
            LR_DEFAULTCOLOR,
        );
        match handle {
            Ok(h) if !h.0.is_null() => HICON(h.0),
            _ => LoadIconW(HINSTANCE::default(), IDI_APPLICATION).unwrap_or_default(),
        }
    }
}

pub fn tray_icon(state: usize) -> HICON {
    let id = match state {
        TRAY_REC => 2,
        TRAY_BUSY => 3,
        _ => 1,
    };
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
    load_icon_id(id, size)
}

pub fn set_tray_state(hwnd: HWND, state: usize) {
    unsafe {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_TIP,
            hIcon: tray_icon(state),
            ..Default::default()
        };
        let tip = wide(match state {
            TRAY_REC => "TinyTalk — recording",
            TRAY_BUSY => "TinyTalk — transcribing",
            _ => "TinyTalk",
        });
        for (i, c) in tip.iter().take(nid.szTip.len()).enumerate() {
            nid.szTip[i] = *c;
        }
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

pub fn request_tray(state: usize) {
    let hwnd = find_main();
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        let _ = PostMessageW(hwnd, WM_TRAYSTATE, WPARAM(state), LPARAM(0));
    }
}

pub fn register_class(name: PCWSTR, proc: WNDPROC) {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap();
        let wc = WNDCLASSW {
            lpfnWndProc: proc,
            hInstance: hinst.into(),
            lpszClassName: name,
            hCursor: LoadCursorW(HINSTANCE::default(), IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as *mut _),
            hIcon: load_icon_id(1, 32),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    }
}

pub fn create_message_window(proc_class: PCWSTR) -> HWND {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap();
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            proc_class,
            w!("TinyTalk"),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            HWND::default(),
            HMENU::default(),
            hinst,
            None,
        )
        .unwrap_or_default();
        MAIN_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
        hwnd
    }
}

pub fn add_tray(hwnd: HWND) {
    unsafe {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: tray_icon(TRAY_IDLE),
            ..Default::default()
        };
        let tip = wide("TinyTalk");
        for (i, c) in tip.iter().take(nid.szTip.len()).enumerate() {
            nid.szTip[i] = *c;
        }
        if !Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
            crate::log::write("tray icon failed");
        } else {
            crate::log::write("tray icon added");
        }
    }
}

pub fn remove_tray(hwnd: HWND) {
    unsafe {
        let nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            ..Default::default()
        };
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

pub fn tray_menu(hwnd: HWND) {
    unsafe {
        let menu = CreatePopupMenu().unwrap();
        let _ = AppendMenuW(menu, MF_STRING, 1001, w!("Settings"));
        let _ = AppendMenuW(menu, MF_STRING, 1002, w!("Start / stop dictation"));
        let _ = AppendMenuW(menu, MF_STRING, 1003, w!("Copy last transcript"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, 1004, w!("Quit"));
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenu(menu, TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, None);
        let _ = DestroyMenu(menu);
    }
}

pub fn single_instance() -> bool {
    unsafe {
        let name = wide("Local\\TinyTalkSingleton");
        let handle = CreateMutexW(None, true, PCWSTR(name.as_ptr()));
        match handle {
            Ok(_) => GetLastError() != ERROR_ALREADY_EXISTS,
            Err(_) => true,
        }
    }
}

pub fn find_main() -> HWND {
    unsafe { FindWindowW(w!("TinyTalkMain"), w!("TinyTalk")).unwrap_or_default() }
}

pub fn set_autostart(enabled: bool) {
    unsafe {
        let sub = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), 0, KEY_SET_VALUE, &mut key).is_err() {
            return;
        }
        let value = wide("TinyTalk");
        if enabled {
            let exe = std::env::current_exe().unwrap_or_default();
            let cmd = format!("\"{}\" --hidden", exe.display());
            let data = wide(&cmd);
            let bytes = std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 2);
            let _ = RegSetValueExW(key, PCWSTR(value.as_ptr()), 0, REG_SZ, Some(bytes));
        } else {
            let _ = RegDeleteValueW(key, PCWSTR(value.as_ptr()));
        }
        let _ = RegCloseKey(key);
    }
}

pub fn clipboard_get() -> Option<String> {
    unsafe {
        if OpenClipboard(HWND::default()).is_err() {
            return None;
        }
        let result = (|| {
            let handle = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
            let ptr = GlobalLock(HGLOBAL(handle.0)) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0;
            while *ptr.add(len) != 0 {
                len += 1;
            }
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            let _ = GlobalUnlock(HGLOBAL(handle.0));
            Some(text)
        })();
        let _ = CloseClipboard();
        result
    }
}

pub fn clipboard_set(text: &str) -> bool {
    unsafe {
        if OpenClipboard(HWND::default()).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let data = wide(text);
        let bytes = data.len() * 2;
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes).unwrap_or_default();
        if h.0.is_null() {
            let _ = CloseClipboard();
            return false;
        }
        let ptr = GlobalLock(h) as *mut u16;
        std::ptr::copy_nonoverlapping(data.as_ptr(), ptr, data.len());
        let _ = GlobalUnlock(h);
        let ok = SetClipboardData(CF_UNICODETEXT.0 as u32, HANDLE(h.0)).is_ok();
        let _ = CloseClipboard();
        ok
    }
}

fn send_vk(vk: VIRTUAL_KEY, up: bool) {
    unsafe {
        let mut input = INPUT {
            r#type: INPUT_KEYBOARD,
            ..Default::default()
        };
        input.Anonymous.ki = KEYBDINPUT {
            wVk: vk,
            dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
            ..Default::default()
        };
        SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
    }
}

pub fn paste_clipboard() {
    send_vk(VK_CONTROL, false);
    send_vk(VK_V, false);
    send_vk(VK_V, true);
    send_vk(VK_CONTROL, true);
}

pub fn type_text(text: &str) {
    for unit in text.encode_utf16() {
        unsafe {
            let mut down = INPUT {
                r#type: INPUT_KEYBOARD,
                ..Default::default()
            };
            down.Anonymous.ki = KEYBDINPUT {
                wScan: unit,
                dwFlags: KEYEVENTF_UNICODE,
                ..Default::default()
            };
            let mut up = down;
            up.Anonymous.ki.dwFlags = KEYEVENTF_UNICODE | KEYEVENTF_KEYUP;
            SendInput(&[down, up], std::mem::size_of::<INPUT>() as i32);
        }
    }
}

pub fn play_cue(start: bool) {
    let wav = cue_wav(start);
    unsafe {
        let _ = windows::Win32::Media::Audio::PlaySoundW(
            PCWSTR(wav.as_ptr() as *const u16),
            None,
            windows::Win32::Media::Audio::SND_MEMORY
                | windows::Win32::Media::Audio::SND_ASYNC
                | windows::Win32::Media::Audio::SND_NODEFAULT,
        );
    }
    // Keep the buffer alive until the async sound finishes.
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(250));
        drop(wav);
    });
}

fn cue_wav(start: bool) -> Vec<u8> {
    let rate = 16_000u32;
    let ms = 90u32;
    let n = rate * ms / 1000;
    let freq = if start { 880.0 } else { 520.0 };
    let mut pcm = Vec::with_capacity(n as usize);
    for i in 0..n {
        let t = i as f32 / rate as f32;
        let env = 1.0 - (i as f32 / n as f32);
        let s = (t * freq * std::f32::consts::TAU).sin() * 0.25 * env;
        pcm.push((s * 32767.0) as i16);
    }
    let data_len = (pcm.len() * 2) as u32;
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in pcm {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

pub fn message_loop() {
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).into() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
