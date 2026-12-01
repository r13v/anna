use std::ffi::OsStr;
use std::io::Cursor;
use std::os::windows::ffi::OsStrExt;

use image::{ImageFormat, RgbaImage};
use windows::Win32::Foundation::{GlobalFree, HGLOBAL, HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    CLEARTYPE_QUALITY, CreateFontW, DEFAULT_CHARSET, DEFAULT_PITCH, FF_SWISS, HFONT,
    OUT_DEFAULT_PRECIS,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, SetWindowDisplayAffinity,
    WDA_EXCLUDEFROMCAPTURE,
};
use windows::core::PCWSTR;

pub fn wide(text: &str) -> Vec<u16> {
    OsStr::new(text)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub fn window_title(hwnd: HWND) -> Option<String> {
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return None;
    }
    let mut buf = vec![0u16; (len + 1) as usize];
    let copied = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if copied <= 0 {
        return None;
    }
    let title = String::from_utf16_lossy(&buf[..copied as usize]);
    if title.is_empty() {
        return None;
    }

    Some(title)
}

pub fn window_process_id(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }

    pid
}

pub fn process_exe_name(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buf = [0u16; 512];
    let mut len = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    };
    let _ = unsafe { windows::Win32::Foundation::CloseHandle(handle) };
    if ok.is_err() || len == 0 {
        return None;
    }

    let full_path = String::from_utf16_lossy(&buf[..len as usize]);
    let name = full_path.rsplit('\\').next().unwrap_or(&full_path);
    if name.is_empty() {
        return None;
    }

    Some(name.to_owned())
}

pub fn friendly_app_name(exe: Option<&str>) -> String {
    let Some(exe) = exe else {
        return "Application".to_owned();
    };
    let lower = exe.to_ascii_lowercase();
    if lower == "chrome.exe" {
        return "Google Chrome".to_owned();
    }
    if lower == "msedge.exe" {
        return "Microsoft Edge".to_owned();
    }
    let stem = exe
        .strip_suffix(".exe")
        .or_else(|| exe.strip_suffix(".EXE"))
        .unwrap_or(exe);
    if stem.is_empty() {
        return "Application".to_owned();
    }

    stem.to_owned()
}

pub fn is_chrome_exe(exe: Option<&str>) -> bool {
    exe.is_some_and(|name| {
        name.eq_ignore_ascii_case("chrome.exe") || name.eq_ignore_ascii_case("msedge.exe")
    })
}

pub fn window_dpi(hwnd: HWND) -> i32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) } as i32;
    if dpi > 0 { dpi } else { 96 }
}

pub fn scale_px(px: i32, dpi: i32) -> i32 {
    (px * dpi + 48) / 96
}

pub fn create_ui_font(dpi: i32) -> HFONT {
    create_font(dpi, 9, 400)
}

pub fn create_heading_font(dpi: i32) -> HFONT {
    create_font(dpi, 12, 600)
}

fn create_font(dpi: i32, pt: i32, weight: i32) -> HFONT {
    let height = -((pt * dpi + 36) / 72);
    let face = wide("Segoe UI");
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            windows::Win32::Graphics::Gdi::CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
            PCWSTR(face.as_ptr()),
        )
    }
}

pub fn exclude_from_capture(hwnd: HWND) {
    let _ = unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) };
}

pub fn copy_text_to_clipboard(hwnd: HWND, text: &str) -> Result<(), String> {
    let utf16 = wide(text);
    let byte_len = utf16.len() * std::mem::size_of::<u16>();

    unsafe {
        OpenClipboard(Some(hwnd)).map_err(|_| "Could not open the clipboard.".to_owned())?;
        if EmptyClipboard().is_err() {
            let _ = CloseClipboard();

            return Err("Could not clear the clipboard.".to_owned());
        }

        let mem = match GlobalAlloc(GMEM_MOVEABLE, byte_len) {
            Ok(m) => m,
            Err(_) => {
                let _ = CloseClipboard();

                return Err("Could not allocate clipboard memory.".to_owned());
            }
        };

        let ptr = GlobalLock(mem) as *mut u16;
        if ptr.is_null() {
            let _ = GlobalFree(Some(mem));
            let _ = CloseClipboard();

            return Err("Could not lock clipboard memory.".to_owned());
        }
        std::ptr::copy_nonoverlapping(utf16.as_ptr(), ptr, utf16.len());
        let _ = GlobalUnlock(mem);

        let handle = windows::Win32::Foundation::HANDLE(mem.0);
        if SetClipboardData(CF_UNICODETEXT.0 as u32, Some(handle)).is_err() {
            let _ = GlobalFree(Some(HGLOBAL(handle.0)));
            let _ = CloseClipboard();

            return Err("Could not copy the agent prompt.".to_owned());
        }
        let _ = CloseClipboard();
    }

    Ok(())
}

pub fn rect_width(r: RECT) -> i32 {
    (r.right - r.left).max(0)
}

pub fn rect_height(r: RECT) -> i32 {
    (r.bottom - r.top).max(0)
}

pub fn rect_contains(r: RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

pub fn intersect_rect(a: RECT, b: RECT) -> Option<RECT> {
    let left = a.left.max(b.left);
    let top = a.top.max(b.top);
    let right = a.right.min(b.right);
    let bottom = a.bottom.min(b.bottom);
    if right <= left || bottom <= top {
        return None;
    }

    Some(RECT {
        left,
        top,
        right,
        bottom,
    })
}

pub fn encode_bgra_to_png(bgra: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let mut rgba = vec![0u8; (width * height * 4) as usize];
    let (dst_chunks, _) = rgba.as_chunks_mut::<4>();
    let (src_chunks, _) = bgra.as_chunks::<4>();
    for (dst, src) in dst_chunks.iter_mut().zip(src_chunks.iter()) {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
        dst[3] = 255;
    }

    let img = RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| "Could not create screenshot image.".to_owned())?;
    let mut buffer = Cursor::new(Vec::new());
    img.write_to(&mut buffer, ImageFormat::Png)
        .map_err(|_| "Could not encode the screenshot.".to_owned())?;

    Ok(buffer.into_inner())
}
