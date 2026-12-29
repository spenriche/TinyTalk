use std::io::Write;
use std::sync::Mutex;

static LOCK: Mutex<()> = Mutex::new(());

pub fn write(msg: &str) {
    let _guard = LOCK.lock();
    crate::paths::ensure_dirs();
    let line = format!(
        "{} {}\n",
        chrono_stamp(),
        msg.replace('\n', " ")
    );
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(crate::paths::log_path())
    {
        let _ = f.write_all(line.as_bytes());
    }
}

fn chrono_stamp() -> String {
    // Local time without pulling in chrono.
    use windows::Win32::System::SystemInformation::GetLocalTime;
    unsafe {
        let t = GetLocalTime();
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        )
    }
}
