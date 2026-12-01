use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, PathBuilder, Pixmap,
    Point, SpreadMode, Stroke, Transform,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPV5HEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, GetDC,
    ReleaseDC,
};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconPhase {
    App,
    Idle,
    Starting,
    Selecting,
}

/// Renders Anna's "Focus A" icon (viewfinder frame + monogram) into BGRA pixels.
pub fn render_bgra(size: u32, phase: IconPhase) -> Vec<u8> {
    let mut pixmap = Pixmap::new(size, size).expect("icon size > 0");
    let s = size as f32;
    let sc = s / 128.0;

    let (grad_start, grad_end) = match phase {
        IconPhase::App | IconPhase::Idle => (
            Color::from_rgba8(43, 134, 255, 255),
            Color::from_rgba8(19, 84, 198, 255),
        ),
        IconPhase::Starting => (
            Color::from_rgba8(245, 158, 11, 255),
            Color::from_rgba8(180, 83, 9, 255),
        ),
        IconPhase::Selecting => (
            Color::from_rgba8(34, 197, 94, 255),
            Color::from_rgba8(21, 128, 61, 255),
        ),
    };

    let mut bg_paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    if let Some(shader) = LinearGradient::new(
        Point::from_xy(0.0, 0.0),
        Point::from_xy(s, s),
        vec![
            GradientStop::new(0.0, grad_start),
            GradientStop::new(1.0, grad_end),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        bg_paint.shader = shader;
    } else {
        bg_paint.set_color(grad_start);
    }

    let r = 28.0 * sc;
    let k = r * 0.552_284_8;
    let mut bg_pb = PathBuilder::new();
    bg_pb.move_to(r, 0.0);
    bg_pb.line_to(s - r, 0.0);
    bg_pb.cubic_to(s - r + k, 0.0, s, r - k, s, r);
    bg_pb.line_to(s, s - r);
    bg_pb.cubic_to(s, s - r + k, s - r + k, s, s - r, s);
    bg_pb.line_to(r, s);
    bg_pb.cubic_to(r - k, s, 0.0, s - r + k, 0.0, s - r);
    bg_pb.line_to(0.0, r);
    bg_pb.cubic_to(0.0, r - k, r - k, 0.0, r, 0.0);
    bg_pb.close();
    if let Some(bg_path) = bg_pb.finish() {
        pixmap.fill_path(&bg_path, &bg_paint, FillRule::Winding, Transform::identity(), None);
    }

    // Viewfinder corner brackets (in 128x128 design space).
    let mut frame_paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    frame_paint.set_color(Color::from_rgba8(255, 255, 255, 145));

    let corner_r = 4.0 * sc;
    let corner_k = corner_r * 0.552_284_8;
    let p = |v: f32| v * sc;
    let mut frame = PathBuilder::new();
    // Top-left
    frame.move_to(p(28.0), p(44.0));
    frame.line_to(p(28.0), p(32.0));
    frame.cubic_to(p(28.0), p(32.0) - corner_k, p(32.0) - corner_k, p(28.0), p(32.0), p(28.0));
    frame.line_to(p(44.0), p(28.0));
    // Top-right
    frame.move_to(p(84.0), p(28.0));
    frame.line_to(p(96.0), p(28.0));
    frame.cubic_to(p(96.0) + corner_k, p(28.0), p(100.0), p(32.0) - corner_k, p(100.0), p(32.0));
    frame.line_to(p(100.0), p(44.0));
    // Bottom-right
    frame.move_to(p(100.0), p(84.0));
    frame.line_to(p(100.0), p(96.0));
    frame.cubic_to(p(100.0), p(96.0) + corner_k, p(96.0) + corner_k, p(100.0), p(96.0), p(100.0));
    frame.line_to(p(84.0), p(100.0));
    // Bottom-left
    frame.move_to(p(44.0), p(100.0));
    frame.line_to(p(32.0), p(100.0));
    frame.cubic_to(p(32.0) - corner_k, p(100.0), p(28.0), p(96.0) + corner_k, p(28.0), p(96.0));
    frame.line_to(p(28.0), p(84.0));

    if let Some(frame_path) = frame.finish() {
        let stroke = Stroke {
            width: (6.0 * sc).max(1.2),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&frame_path, &frame_paint, &stroke, Transform::identity(), None);
    }

    // Center "A" monogram with inner counter cutout.
    let mut white = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    white.set_color(Color::WHITE);

    let mut letter = PathBuilder::new();
    letter.move_to(p(44.0), p(86.0));
    letter.line_to(p(61.0), p(40.0));
    letter.line_to(p(67.0), p(40.0));
    letter.line_to(p(84.0), p(86.0));
    letter.line_to(p(74.5), p(86.0));
    letter.line_to(p(70.9), p(75.0));
    letter.line_to(p(57.1), p(75.0));
    letter.line_to(p(53.5), p(86.0));
    letter.close();

    letter.move_to(p(59.8), p(67.0));
    letter.line_to(p(68.2), p(67.0));
    letter.line_to(p(64.0), p(53.5));
    letter.close();

    if let Some(letter_path) = letter.finish() {
        pixmap.fill_path(&letter_path, &white, FillRule::EvenOdd, Transform::identity(), None);
    }

    // Convert premultiplied RGBA to BGRA for Win32 DIB.
    let mut bgra = vec![0u8; pixmap.data().len()];
    let (dst_chunks, _) = bgra.as_chunks_mut::<4>();
    let (src_chunks, _) = pixmap.data().as_chunks::<4>();
    for (dst, src) in dst_chunks.iter_mut().zip(src_chunks.iter()) {
        let a = src[3];
        if a == 0 {
            *dst = [0, 0, 0, 0];
        } else if a == 255 {
            *dst = [src[2], src[1], src[0], 255];
        } else {
            let a_u16 = a as u16;
            dst[0] = ((src[2] as u16 * 255) / a_u16).min(255) as u8;
            dst[1] = ((src[1] as u16 * 255) / a_u16).min(255) as u8;
            dst[2] = ((src[0] as u16 * 255) / a_u16).min(255) as u8;
            dst[3] = a;
        }
    }

    bgra
}

pub fn create_hicon(size: i32, phase: IconPhase) -> Option<HICON> {
    let pixels = render_bgra(size as u32, phase);

    unsafe {
        let mut bi = BITMAPV5HEADER {
            bV5Size: std::mem::size_of::<BITMAPV5HEADER>() as u32,
            bV5Width: size,
            bV5Height: -size,
            bV5Planes: 1,
            bV5BitCount: 32,
            bV5Compression: BI_RGB,
            bV5RedMask: 0x00FF_0000,
            bV5GreenMask: 0x0000_FF00,
            bV5BlueMask: 0x0000_00FF,
            bV5AlphaMask: 0xFF00_0000,
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let hdc = GetDC(Some(HWND::default()));
        let color_bmp = CreateDIBSection(
            Some(hdc),
            &mut bi as *mut _ as *const _,
            DIB_RGB_COLORS,
            &mut bits,
            None,
            0,
        );
        let _ = ReleaseDC(Some(HWND::default()), hdc);
        let color_bmp = color_bmp.ok()?;
        if !bits.is_null() {
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u8, pixels.len());
        }
        let mask_bmp = CreateBitmap(size, size, 1, 1, None);
        let ii = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let icon = CreateIconIndirect(&ii).ok();
        let _ = DeleteObject(color_bmp.into());
        let _ = DeleteObject(mask_bmp.into());

        icon
    }
}
