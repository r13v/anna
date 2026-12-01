use std::cell::RefCell;

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, FillRect, GetMonitorInfoW, HBRUSH, HDC, HFONT,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, SetBkColor,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetKeyState, SetFocus, VK_ESCAPE, VK_RETURN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CallWindowProcW, CreateWindowExW, DefWindowProcW,
    DestroyWindow, EN_CHANGE, ES_AUTOVSCROLL, ES_MULTILINE, ES_WANTRETURN, GWLP_WNDPROC,
    GetClientRect, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, HMENU, PostMessageW,
    RegisterClassW, SW_SHOW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SendMessageW,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, WM_CLOSE, WM_COMMAND,
    WM_CTLCOLORSTATIC, WM_ERASEBKGND, WM_KEYDOWN, WM_SETFONT, WNDCLASSW, WNDPROC, WS_BORDER,
    WS_CAPTION, WS_CHILD, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_SYSMENU,
    WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};
use windows::core::PCWSTR;

use crate::win_util::{create_ui_font, exclude_from_capture, scale_px, wide, window_dpi};

const PANEL_BG: COLORREF = COLORREF(0x00F9_F9F9);

const ID_COMMENT_EDIT: usize = 101;
const ID_COMMENT_ADD: usize = 102;
const ID_COMMENT_CANCEL: usize = 103;
const ID_UNDO_BUTTON: usize = 201;

const COMMENT_W: i32 = 380;
const COMMENT_H: i32 = 175;
const UNDO_W: i32 = 220;
const UNDO_H: i32 = 44;

struct CommentState {
    notify_hwnd: HWND,
    msg_submit: u32,
    edit_hwnd: HWND,
    add_hwnd: HWND,
    bg_brush: HBRUSH,
    orig_edit_proc: WNDPROC,
}

thread_local! {
    static COMMENT_STATE: RefCell<Option<CommentState>> = const { RefCell::new(None) };
    static COMMENT_RESULT: RefCell<Option<Option<String>>> = const { RefCell::new(None) };
    static UNDO_NOTIFY: RefCell<Option<(HWND, u32)>> = const { RefCell::new(None) };
}

pub struct CommentPanel {
    hwnd: HWND,
    font: HFONT,
    bg_brush: HBRUSH,
}

impl CommentPanel {
    pub fn show(near: POINT, notify_hwnd: HWND, msg_submit: u32) -> Result<Self, String> {
        let class_name = wide("AnnaCommentPanelClass");
        let hinstance: HINSTANCE = unsafe { GetModuleHandleW(None) }
            .map_err(|_| "Could not get module handle.".to_owned())?
            .into();

        let bg_brush = unsafe { CreateSolidBrush(PANEL_BG) };
        let wc = WNDCLASSW {
            lpfnWndProc: Some(comment_wnd_proc),
            hInstance: hinstance,
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        unsafe {
            let _ = RegisterClassW(&wc);
        }

        let (x, y) = place_near_point(near, COMMENT_W, COMMENT_H);
        let title = wide("Anna — Add Note");
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST,
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_POPUP | WS_CAPTION | WS_SYSMENU,
                x,
                y,
                COMMENT_W,
                COMMENT_H,
                None,
                None,
                Some(hinstance),
                None,
            )
        }
        .map_err(|_| "Could not create comment panel.".to_owned())?;
        exclude_from_capture(hwnd);

        let dpi = window_dpi(hwnd);
        let font = create_ui_font(dpi);
        let s = |v: i32| scale_px(v, dpi);
        let (x, y) = place_near_point(near, s(COMMENT_W), s(COMMENT_H));
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                Some(windows::Win32::UI::WindowsAndMessaging::HWND_TOPMOST),
                x,
                y,
                s(COMMENT_W),
                s(COMMENT_H),
                SWP_SHOWWINDOW,
            );
        }

        let edit_class = wide("EDIT");
        let edit_hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                PCWSTR(edit_class.as_ptr()),
                PCWSTR::null(),
                WS_CHILD
                    | WS_VISIBLE
                    | WS_BORDER
                    | WS_VSCROLL
                    | WS_TABSTOP
                    | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(
                        (ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32,
                    ),
                s(12),
                s(12),
                s(COMMENT_W - 40),
                s(84),
                Some(hwnd),
                Some(HMENU(ID_COMMENT_EDIT as *mut _)),
                Some(hinstance),
                None,
            )
        }
        .map_err(|_| "Could not create comment input.".to_owned())?;

        let static_class = wide("STATIC");
        let hint_text = wide("Shift+Enter: New line");
        let hint_hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                PCWSTR(static_class.as_ptr()),
                PCWSTR(hint_text.as_ptr()),
                WS_CHILD | WS_VISIBLE,
                s(12),
                s(108),
                s(150),
                s(22),
                Some(hwnd),
                None,
                Some(hinstance),
                None,
            )
        }
        .ok();

        let btn_class = wide("BUTTON");
        let cancel_text = wide("Cancel");
        let cancel_hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                PCWSTR(btn_class.as_ptr()),
                PCWSTR(cancel_text.as_ptr()),
                WS_CHILD
                    | WS_VISIBLE
                    | WS_TABSTOP
                    | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(BS_PUSHBUTTON as u32),
                s(COMMENT_W - 196),
                s(104),
                s(80),
                s(26),
                Some(hwnd),
                Some(HMENU(ID_COMMENT_CANCEL as *mut _)),
                Some(hinstance),
                None,
            )
        }
        .map_err(|_| "Could not create cancel button.".to_owned())?;

        let add_text = wide("Add");
        let add_hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                PCWSTR(btn_class.as_ptr()),
                PCWSTR(add_text.as_ptr()),
                WS_CHILD
                    | WS_VISIBLE
                    | WS_TABSTOP
                    | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(
                        BS_DEFPUSHBUTTON as u32,
                    ),
                s(COMMENT_W - 108),
                s(104),
                s(80),
                s(26),
                Some(hwnd),
                Some(HMENU(ID_COMMENT_ADD as *mut _)),
                Some(hinstance),
                None,
            )
        }
        .map_err(|_| "Could not create add button.".to_owned())?;

        unsafe {
            SendMessageW(edit_hwnd, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
            if let Some(h) = hint_hwnd {
                SendMessageW(h, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
            }
            SendMessageW(cancel_hwnd, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
            SendMessageW(add_hwnd, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
            let _ = EnableWindow(add_hwnd, false);
        }

        let prev_proc = unsafe {
            SetWindowLongPtrW(edit_hwnd, GWLP_WNDPROC, comment_edit_proc as *const () as isize)
        };
        let orig_edit_proc: WNDPROC = unsafe { std::mem::transmute(prev_proc) };

        COMMENT_RESULT.with(|r| *r.borrow_mut() = None);
        COMMENT_STATE.with(|s| {
            *s.borrow_mut() = Some(CommentState {
                notify_hwnd,
                msg_submit,
                edit_hwnd,
                add_hwnd,
                bg_brush,
                orig_edit_proc,
            });
        });

        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(edit_hwnd));
        }

        Ok(Self {
            hwnd,
            font,
            bg_brush,
        })
    }

    pub fn focus(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
        }
        COMMENT_STATE.with(|s| {
            if let Some(state) = s.borrow().as_ref() {
                unsafe {
                    let _ = SetFocus(Some(state.edit_hwnd));
                }
            }
        });
    }

    pub fn frame(&self) -> Option<RECT> {
        let mut rect = RECT::default();
        unsafe { GetWindowRect(self.hwnd, &mut rect) }.ok()?;

        Some(rect)
    }

    pub fn take_result() -> Option<Option<String>> {
        COMMENT_RESULT.with(|r| r.borrow_mut().take())
    }
}

impl Drop for CommentPanel {
    fn drop(&mut self) {
        // Destroy the window before clearing COMMENT_STATE so subclassed edit_hwnd gets WM_NCDESTROY.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            let _ = DeleteObject(self.font.into());
            let _ = DeleteObject(self.bg_brush.into());
        }
        COMMENT_STATE.with(|s| *s.borrow_mut() = None);
    }
}

fn read_comment_text(edit_hwnd: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(edit_hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len + 1) as usize];
    let copied = unsafe { GetWindowTextW(edit_hwnd, &mut buf) };
    if copied <= 0 {
        return String::new();
    }

    String::from_utf16_lossy(&buf[..copied as usize])
        .replace("\r\n", "\n")
        .trim()
        .to_owned()
}

fn submit_comment(value: Option<String>) {
    COMMENT_RESULT.with(|r| *r.borrow_mut() = Some(value));
    let notify = COMMENT_STATE.with(|s| s.borrow().as_ref().map(|st| (st.notify_hwnd, st.msg_submit)));
    if let Some((target, msg)) = notify {
        unsafe {
            let _ = PostMessageW(Some(target), msg, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe extern "system" fn comment_edit_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_KEYDOWN {
        if wparam.0 == VK_ESCAPE.0 as usize {
            submit_comment(None);
            return LRESULT(0);
        }
        if wparam.0 == VK_RETURN.0 as usize {
            let shift_down = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
            if !shift_down {
                let text = read_comment_text(hwnd);
                if !text.is_empty() {
                    submit_comment(Some(text));
                }
                return LRESULT(0);
            }
        }
    }

    let orig = COMMENT_STATE.with(|s| s.borrow().as_ref().and_then(|st| st.orig_edit_proc));
    unsafe { CallWindowProcW(orig, hwnd, msg, wparam, lparam) }
}

unsafe extern "system" fn comment_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => {
            let hdc = HDC(wparam.0 as *mut _);
            let brush = COMMENT_STATE.with(|s| s.borrow().as_ref().map(|st| st.bg_brush));
            if let Some(b) = brush {
                let mut rc = RECT::default();
                let _ = unsafe { GetClientRect(hwnd, &mut rc) };
                unsafe {
                    FillRect(hdc, &rc, b);
                }

                return LRESULT(1);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CTLCOLORSTATIC => {
            let hdc = HDC(wparam.0 as *mut _);
            unsafe {
                SetBkColor(hdc, PANEL_BG);
            }
            let brush = COMMENT_STATE.with(|s| s.borrow().as_ref().map(|st| st.bg_brush));
            if let Some(b) = brush {
                return LRESULT(b.0 as isize);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            if id == ID_COMMENT_EDIT && code == EN_CHANGE {
                COMMENT_STATE.with(|s| {
                    if let Some(st) = s.borrow().as_ref() {
                        let non_empty = !read_comment_text(st.edit_hwnd).is_empty();
                        let _ = unsafe { EnableWindow(st.add_hwnd, non_empty) };
                    }
                });
                return LRESULT(0);
            }
            if id == ID_COMMENT_ADD {
                let text = COMMENT_STATE
                    .with(|s| s.borrow().as_ref().map(|st| read_comment_text(st.edit_hwnd)))
                    .unwrap_or_default();
                if !text.is_empty() {
                    submit_comment(Some(text));
                }
                return LRESULT(0);
            }
            if id == ID_COMMENT_CANCEL {
                submit_comment(None);
                return LRESULT(0);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            submit_comment(None);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// ---------------------------------------------------------------------------
// NoteUndoPanel: 5-second toast with Undo button.
// ---------------------------------------------------------------------------

pub struct NoteUndoPanel {
    hwnd: HWND,
    font: HFONT,
    bg_brush: HBRUSH,
}

impl NoteUndoPanel {
    pub fn show(
        number: usize,
        near_frame: RECT,
        notify_hwnd: HWND,
        msg_undo: u32,
    ) -> Result<Self, String> {
        let class_name = wide("AnnaUndoPanelClass");
        let hinstance: HINSTANCE = unsafe { GetModuleHandleW(None) }
            .map_err(|_| "Could not get module handle.".to_owned())?
            .into();

        let bg_brush = unsafe { CreateSolidBrush(PANEL_BG) };
        let wc = WNDCLASSW {
            lpfnWndProc: Some(undo_wnd_proc),
            hInstance: hinstance,
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        unsafe {
            let _ = RegisterClassW(&wc);
        }

        UNDO_NOTIFY.with(|n| *n.borrow_mut() = Some((notify_hwnd, msg_undo)));

        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                PCWSTR(class_name.as_ptr()),
                PCWSTR::null(),
                WS_POPUP | WS_BORDER,
                near_frame.left,
                near_frame.top,
                UNDO_W,
                UNDO_H,
                None,
                None,
                Some(hinstance),
                None,
            )
        }
        .map_err(|_| "Could not create undo panel.".to_owned())?;
        exclude_from_capture(hwnd);

        let dpi = window_dpi(hwnd);
        let s = |v: i32| scale_px(v, dpi);
        let font = create_ui_font(dpi);
        let static_class = wide("STATIC");
        let label = wide(&format!("Note {number} added"));
        if let Ok(lbl) = unsafe {
            CreateWindowExW(
                Default::default(),
                PCWSTR(static_class.as_ptr()),
                PCWSTR(label.as_ptr()),
                WS_CHILD | WS_VISIBLE,
                s(12),
                s(13),
                s(118),
                s(20),
                Some(hwnd),
                None,
                Some(hinstance),
                None,
            )
        } {
            unsafe {
                SendMessageW(lbl, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
            }
        }

        let btn_class = wide("BUTTON");
        let undo_text = wide("Undo");
        if let Ok(btn) = unsafe {
            CreateWindowExW(
                Default::default(),
                PCWSTR(btn_class.as_ptr()),
                PCWSTR(undo_text.as_ptr()),
                WS_CHILD
                    | WS_VISIBLE
                    | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(BS_PUSHBUTTON as u32),
                s(138),
                s(8),
                s(68),
                s(26),
                Some(hwnd),
                Some(HMENU(ID_UNDO_BUTTON as *mut _)),
                Some(hinstance),
                None,
            )
        } {
            unsafe {
                SendMessageW(btn, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
            }
        }

        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(
                hwnd,
                Some(windows::Win32::UI::WindowsAndMessaging::HWND_TOPMOST),
                near_frame.left,
                near_frame.top,
                s(UNDO_W),
                s(UNDO_H),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }

        Ok(Self {
            hwnd,
            font,
            bg_brush,
        })
    }
}

impl Drop for NoteUndoPanel {
    fn drop(&mut self) {
        UNDO_NOTIFY.with(|n| *n.borrow_mut() = None);
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            let _ = DeleteObject(self.font.into());
            let _ = DeleteObject(self.bg_brush.into());
        }
    }
}

unsafe extern "system" fn undo_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_ERASEBKGND {
        let hdc = HDC(wparam.0 as *mut _);
        let mut rc = RECT::default();
        let _ = unsafe { GetClientRect(hwnd, &mut rc) };
        unsafe {
            let brush = CreateSolidBrush(PANEL_BG);
            FillRect(hdc, &rc, brush);
            let _ = DeleteObject(brush.into());
        }

        return LRESULT(1);
    }
    if msg == WM_COMMAND && (wparam.0 & 0xFFFF) == ID_UNDO_BUTTON {
        let notify = UNDO_NOTIFY.with(|n| *n.borrow());
        if let Some((target, undo_msg)) = notify {
            unsafe {
                let _ = PostMessageW(Some(target), undo_msg, WPARAM(0), LPARAM(0));
            }
        }
        return LRESULT(0);
    }

    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn place_near_point(pt: POINT, w: i32, h: i32) -> (i32, i32) {
    let monitor = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !monitor.is_invalid() && unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        let work = info.rcWork;
        let right = pt.x + 12;
        let x = if right + w <= work.right {
            right
        } else {
            pt.x - 12 - w
        };
        let y = pt.y + 12;
        let clamped_x = x.clamp(work.left, (work.right - w).max(work.left));
        let clamped_y = y.clamp(work.top, (work.bottom - h).max(work.top));

        return (clamped_x, clamped_y);
    }

    (pt.x + 12, pt.y + 12)
}
