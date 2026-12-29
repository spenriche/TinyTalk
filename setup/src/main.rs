#![windows_subsystem = "windows"]

use std::path::PathBuf;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const EXE: &[u8] = include_bytes!(env!("TINYTALK_EXE"));

fn main() {
    let uninstall = std::env::args().any(|a| a == "/uninstall" || a == "--uninstall");
    let dir = install_dir();
    if uninstall {
        let _ = std::fs::remove_dir_all(&dir);
        remove_shortcut();
        remove_uninstall_key();
        unsafe {
            MessageBoxW(HWND::default(), w!("TinyTalk was removed. Settings in %APPDATA%\\TinyTalk were left in place."), w!("TinyTalk"), MB_OK);
        }
        return;
    }
    if let Err(e) = install(&dir) {
        let text = native_wide(&format!("Install failed: {e}"));
        unsafe {
            MessageBoxW(HWND::default(), PCWSTR(text.as_ptr()), w!("TinyTalk"), MB_OK | MB_ICONERROR);
        }
        return;
    }
    let exe = dir.join("tinytalk.exe");
    let _ = std::process::Command::new(&exe).spawn();
}

fn install_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("Programs").join("TinyTalk")
}

fn install(dir: &PathBuf) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let exe = dir.join("tinytalk.exe");
    std::fs::write(&exe, EXE).map_err(|e| e.to_string())?;
    let setup_src = std::env::current_exe().map_err(|e| e.to_string())?;
    let setup_dst = dir.join("tinytalk-setup.exe");
    if setup_src != setup_dst {
        let _ = std::fs::copy(&setup_src, &setup_dst);
    }
    create_shortcut(&exe)?;
    write_uninstall_key(dir, &setup_dst)?;
    Ok(())
}

fn create_shortcut(exe: &PathBuf) -> Result<(), String> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().map_err(|e| e.to_string())?;
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| e.to_string())?;
        let exe_w = wide(&exe.to_string_lossy());
        link.SetPath(PCWSTR(exe_w.as_ptr())).map_err(|e| e.to_string())?;
        let persist: IPersistFile = windows::core::Interface::cast(&link).map_err(|e| e.to_string())?;
        let path = shortcut_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let path_w = wide(&path.to_string_lossy());
        persist.Save(PCWSTR(path_w.as_ptr()), true).map_err(|e| e.to_string())?;
        CoUninitialize();
    }
    Ok(())
}

fn shortcut_path() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("Microsoft\\Windows\\Start Menu\\Programs\\TinyTalk.lnk")
}

fn remove_shortcut() {
    let _ = std::fs::remove_file(shortcut_path());
}

fn write_uninstall_key(dir: &PathBuf, setup: &PathBuf) -> Result<(), String> {
    unsafe {
        let sub = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\TinyTalk");
        let mut key = HKEY::default();
        let status = RegCreateKeyW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), &mut key);
        if status.0 != 0 {
            return Err(format!("registry {}", status.0));
        }
        set_sz(key, "DisplayName", "TinyTalk");
        set_sz(key, "DisplayVersion", "0.1.0");
        set_sz(key, "Publisher", "TinyTalk");
        set_sz(key, "InstallLocation", &dir.to_string_lossy());
        set_sz(key, "UninstallString", &format!("\"{}\" /uninstall", setup.display()));
        set_sz(key, "DisplayIcon", &dir.join("tinytalk.exe").to_string_lossy());
        let _ = RegCloseKey(key);
    }
    Ok(())
}

fn remove_uninstall_key() {
    unsafe {
        let sub = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\TinyTalk");
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()));
    }
}

unsafe fn set_sz(key: HKEY, name: &str, value: &str) {
    let n = wide(name);
    let v = wide(value);
    let bytes = std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2);
    let _ = RegSetValueExW(key, PCWSTR(n.as_ptr()), 0, REG_SZ, Some(bytes));
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn native_wide(s: &str) -> Vec<u16> {
    wide(s)
}
