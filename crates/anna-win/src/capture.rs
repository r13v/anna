use std::ffi::c_void;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
    StretchDIBits,
};

use crate::win_util::{encode_bgra_to_png, rect_height, rect_width};

pub fn capture_screen_rect(rect: RECT) -> Result<Vec<u8>, String> {
    let width = rect_width(rect);
    let height = rect_height(rect);
    if width <= 0 || height <= 0 {
        return Err("The selected capture region is empty.".to_owned());
    }

    unsafe {
        let screen_dc = GetDC(Some(HWND::default()));
        if screen_dc.is_invalid() {
            return Err("Could not access the screen device context.".to_owned());
        }

        let mem_dc = CreateCompatibleDC(Some(screen_dc));
        let bitmap = CreateCompatibleBitmap(screen_dc, width, height);
        if mem_dc.is_invalid() || bitmap.is_invalid() {
            if !bitmap.is_invalid() {
                let _ = DeleteObject(bitmap.into());
            }
            if !mem_dc.is_invalid() {
                let _ = DeleteDC(mem_dc);
            }
            let _ = ReleaseDC(Some(HWND::default()), screen_dc);

            return Err("Could not allocate screenshot bitmap.".to_owned());
        }

        let prev = SelectObject(mem_dc, bitmap.into());
        let blt_ok = BitBlt(
            mem_dc,
            0,
            0,
            width,
            height,
            Some(screen_dc),
            rect.left,
            rect.top,
            SRCCOPY,
        );

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bgra = vec![0u8; (width as usize) * (height as usize) * 4];
        let scanlines = if blt_ok.is_ok() {
            GetDIBits(
                mem_dc,
                bitmap,
                0,
                height as u32,
                Some(bgra.as_mut_ptr() as *mut c_void),
                &mut bmi,
                DIB_RGB_COLORS,
            )
        } else {
            0
        };

        let _ = SelectObject(mem_dc, prev);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(Some(HWND::default()), screen_dc);

        if blt_ok.is_err() || scanlines == 0 {
            return Err("Could not capture the screen.".to_owned());
        }

        encode_bgra_to_png(&bgra, width as u32, height as u32)
    }
}

pub fn draw_rgba_fitted(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    dest: RECT,
    src_w: u32,
    src_h: u32,
    rgba: &[u8],
) {
    if src_w == 0 || src_h == 0 {
        return;
    }

    let dest_w = rect_width(dest);
    let dest_h = rect_height(dest);
    if dest_w <= 0 || dest_h <= 0 {
        return;
    }

    let scale = (dest_w as f64 / src_w as f64).min(dest_h as f64 / src_h as f64);
    let draw_w = ((src_w as f64 * scale).round() as i32).max(1);
    let draw_h = ((src_h as f64 * scale).round() as i32).max(1);
    let draw_x = dest.left + (dest_w - draw_w) / 2;
    let draw_y = dest.top + (dest_h - draw_h) / 2;

    let mut bgra = vec![0u8; rgba.len()];
    let (dst_chunks, _) = bgra.as_chunks_mut::<4>();
    let (src_chunks, _) = rgba.as_chunks::<4>();
    for (dst, src) in dst_chunks.iter_mut().zip(src_chunks.iter()) {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
        dst[3] = src[3];
    }

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: src_w as i32,
            biHeight: -(src_h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    unsafe {
        let _ = windows::Win32::Graphics::Gdi::SetStretchBltMode(
            hdc,
            windows::Win32::Graphics::Gdi::HALFTONE,
        );
        StretchDIBits(
            hdc,
            draw_x,
            draw_y,
            draw_w,
            draw_h,
            0,
            0,
            src_w as i32,
            src_h as i32,
            Some(bgra.as_ptr() as *const c_void),
            &bmi,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
    }
}
