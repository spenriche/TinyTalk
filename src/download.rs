use std::io::Write;
use std::path::Path;
use windows::core::PCWSTR;
use windows::Win32::Networking::WinHttp::*;

pub fn fetch(url: &str, dest: &Path, mut progress: impl FnMut(u64, u64)) -> Result<(), String> {
    let wide_url = wide(url);
    let agent = wide("TinyTalk/0.1");
    unsafe {
        let session = WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            return Err("WinHttpOpen failed".into());
        }
        let result = fetch_with(session, &wide_url, dest, &mut progress);
        let _ = WinHttpCloseHandle(session);
        result
    }
}

unsafe fn fetch_with(
    session: *mut core::ffi::c_void,
    url: &[u16],
    dest: &Path,
    progress: &mut impl FnMut(u64, u64),
) -> Result<(), String> {
    let mut host = [0u16; 256];
    let mut path = [0u16; 2048];
    let mut extra = [0u16; 2048];
    let mut parts = URL_COMPONENTS {
        dwStructSize: std::mem::size_of::<URL_COMPONENTS>() as u32,
        lpszHostName: windows::core::PWSTR(host.as_mut_ptr()),
        dwHostNameLength: host.len() as u32,
        lpszUrlPath: windows::core::PWSTR(path.as_mut_ptr()),
        dwUrlPathLength: path.len() as u32,
        lpszExtraInfo: windows::core::PWSTR(extra.as_mut_ptr()),
        dwExtraInfoLength: extra.len() as u32,
        ..Default::default()
    };
    let url_slice = &url[..url.len().saturating_sub(1)];
    WinHttpCrackUrl(url_slice, 0, &mut parts).map_err(|e| e.to_string())?;
    let host_len = parts.dwHostNameLength as usize;
    let host_name = String::from_utf16_lossy(&host[..host_len]);
    let mut object = String::from_utf16_lossy(&path[..parts.dwUrlPathLength as usize]);
    object.push_str(&String::from_utf16_lossy(&extra[..parts.dwExtraInfoLength as usize]));
    let host_w = wide(&host_name);
    let object_w = wide(&object);
    let https = parts.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS;
    let port = if parts.nPort == 0 {
        if https { 443 } else { 80 }
    } else {
        parts.nPort
    };

    let connect = WinHttpConnect(session, PCWSTR(host_w.as_ptr()), port, 0);
    if connect.is_null() {
        return Err(format!("connect failed: {host_name}"));
    }
    let flags = if https { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
    let request = WinHttpOpenRequest(
        connect,
        windows::core::w!("GET"),
        PCWSTR(object_w.as_ptr()),
        PCWSTR::null(),
        PCWSTR::null(),
        std::ptr::null_mut(),
        flags,
    );
    if request.is_null() {
        let _ = WinHttpCloseHandle(connect);
        return Err("open request failed".into());
    }

    let sent = WinHttpSendRequest(request, None, None, 0, 0, 0);
    if sent.is_err() || WinHttpReceiveResponse(request, std::ptr::null_mut()).is_err() {
        let _ = WinHttpCloseHandle(request);
        let _ = WinHttpCloseHandle(connect);
        return Err("request failed".into());
    }

    let mut status = 0u32;
    let mut status_len = std::mem::size_of::<u32>() as u32;
    let _ = WinHttpQueryHeaders(
        request,
        WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
        PCWSTR::null(),
        Some(&mut status as *mut u32 as *mut _),
        &mut status_len,
        std::ptr::null_mut(),
    );
    if status != 200 {
        let _ = WinHttpCloseHandle(request);
        let _ = WinHttpCloseHandle(connect);
        return Err(format!("HTTP {status}"));
    }

    let mut total = 0u64;
    let mut len_buf = [0u16; 32];
    let mut len_size = (len_buf.len() * 2) as u32;
    if WinHttpQueryHeaders(
        request,
        WINHTTP_QUERY_CONTENT_LENGTH,
        PCWSTR::null(),
        Some(len_buf.as_mut_ptr() as *mut _),
        &mut len_size,
        std::ptr::null_mut(),
    )
    .is_ok()
    {
        let s = String::from_utf16_lossy(&len_buf)
            .trim_end_matches('\0')
            .trim()
            .to_string();
        total = s.parse().unwrap_or(0);
    }

    if let Some(parent) = dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = dest.with_extension("part");
    let mut file = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    let mut got = 0u64;
    loop {
        let mut avail = 0u32;
        if WinHttpQueryDataAvailable(request, &mut avail).is_err() {
            break;
        }
        if avail == 0 {
            break;
        }
        let mut buf = vec![0u8; avail as usize];
        let mut read = 0u32;
        if WinHttpReadData(request, buf.as_mut_ptr() as *mut _, avail, &mut read).is_err() {
            let _ = std::fs::remove_file(&tmp);
            let _ = WinHttpCloseHandle(request);
            let _ = WinHttpCloseHandle(connect);
            return Err("read failed".into());
        }
        if read == 0 {
            break;
        }
        file.write_all(&buf[..read as usize]).map_err(|e| e.to_string())?;
        got += read as u64;
        progress(got, total);
    }
    drop(file);
    let _ = WinHttpCloseHandle(request);
    let _ = WinHttpCloseHandle(connect);
    if got == 0 {
        let _ = std::fs::remove_file(&tmp);
        return Err("empty download".into());
    }
    std::fs::rename(&tmp, dest).map_err(|e| e.to_string())?;
    Ok(())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
