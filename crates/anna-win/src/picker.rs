use std::cell::RefCell;

use anna_core::{Capture, Frame, Point, Snapshot};
use chrono::Utc;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreatePen, CreateSolidBrush, DeleteObject, EndPaint, FillRect, GetMonitorInfoW,
    GetStockObject, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    NULL_BRUSH, PAINTSTRUCT, PS_SOLID, Rectangle, SelectObject,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationTextPattern,
    IUIAutomationValuePattern, UIA_ButtonControlTypeId, UIA_CheckBoxControlTypeId,
    UIA_ComboBoxControlTypeId, UIA_DataItemControlTypeId, UIA_DocumentControlTypeId,
    UIA_EditControlTypeId, UIA_GroupControlTypeId, UIA_HyperlinkControlTypeId,
    UIA_ImageControlTypeId, UIA_ListControlTypeId, UIA_ListItemControlTypeId,
    UIA_MenuBarControlTypeId, UIA_MenuControlTypeId, UIA_MenuItemControlTypeId,
    UIA_PaneControlTypeId, UIA_RadioButtonControlTypeId, UIA_ScrollBarControlTypeId,
    UIA_SliderControlTypeId, UIA_StatusBarControlTypeId, UIA_TabControlTypeId,
    UIA_TabItemControlTypeId, UIA_TextControlTypeId, UIA_TextPatternId, UIA_ToolBarControlTypeId,
    UIA_TreeControlTypeId, UIA_TreeItemControlTypeId, UIA_ValuePatternId, UIA_WindowControlTypeId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, GA_ROOT, GetAncestor,
    GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindowRect, HHOOK, IDC_CROSS,
    KBDLLHOOKSTRUCT, LWA_ALPHA, LWA_COLORKEY, LoadCursorW, MSLLHOOKSTRUCT, PostMessageW,
    RegisterClassW, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetCursor,
    SetLayeredWindowAttributes, SetWindowPos, SetWindowsHookExW, ShowWindow, UnhookWindowsHookEx,
    WH_KEYBOARD_LL, WH_MOUSE_LL, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONDOWN, WM_SETCURSOR, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    WindowFromPoint,
};
use windows::core::{Interface, PCWSTR};

use crate::capture::capture_screen_rect;
use crate::win_util::{
    exclude_from_capture, friendly_app_name, intersect_rect, process_exe_name, rect_contains,
    rect_height, rect_width, wide, window_process_id, window_title,
};

const METADATA_LIMIT: usize = 500;
const OUTLINE_COLORKEY: COLORREF = COLORREF(0x00FF_00FF);
const ANNA_BLUE: COLORREF = COLORREF(0x00EB_7A1F); // BGR for #1F7AEB

#[derive(Debug, Clone)]
pub struct NativeTarget {
    pub app: String,
    pub title: Option<String>,
    pub role: Option<String>,
    pub label: Option<String>,
    pub selected_text: Option<String>,
    pub context_note: Option<String>,
    pub target: RECT,
    pub context: RECT,
    pub click: Option<POINT>,
}

impl NativeTarget {
    pub fn capture(&self) -> Result<Snapshot, String> {
        let png = capture_screen_rect(self.context)?;
        let ctx_w = rect_width(self.context) as f64;
        let ctx_h = rect_height(self.context) as f64;
        if ctx_w <= 0.0 || ctx_h <= 0.0 {
            return Err("Capture region is empty.".to_owned());
        }

        let frame = Frame {
            x: (self.target.left - self.context.left) as f64 / ctx_w,
            y: (self.target.top - self.context.top) as f64 / ctx_h,
            width: rect_width(self.target) as f64 / ctx_w,
            height: rect_height(self.target) as f64 / ctx_h,
        };
        let click = self.click.map(|pt| Point {
            x: ((pt.x - self.context.left) as f64 / ctx_w).clamp(0.0, 1.0),
            y: ((pt.y - self.context.top) as f64 / ctx_h).clamp(0.0, 1.0),
        });

        let capture = Capture {
            app: self.app.clone(),
            title: self.title.clone(),
            url: None,
            role: self.role.clone(),
            label: self.label.clone(),
            selector: None,
            selected_text: self.selected_text.clone(),
            context_note: self.context_note.clone(),
            frame,
            click,
            captured_at: Utc::now(),
        };

        Ok(Snapshot { capture, png })
    }
}

pub struct TargetOutline {
    hwnd: HWND,
}

impl TargetOutline {
    pub fn new() -> Result<Self, String> {
        let class_name = wide("AnnaTargetOutlineClass");
        let hinstance: HINSTANCE = unsafe { GetModuleHandleW(None) }
            .map_err(|_| "Could not get module handle.".to_owned())?
            .into();

        let wc = WNDCLASSW {
            lpfnWndProc: Some(outline_wnd_proc),
            hInstance: hinstance,
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        unsafe {
            let _ = RegisterClassW(&wc);
        }

        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE,
                PCWSTR(class_name.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(hinstance),
                None,
            )
        }
        .map_err(|_| "Could not create outline window.".to_owned())?;

        unsafe {
            let _ = SetLayeredWindowAttributes(hwnd, OUTLINE_COLORKEY, 0, LWA_COLORKEY);
        }
        exclude_from_capture(hwnd);

        Ok(Self { hwnd })
    }

    pub fn show(&self, rect: Option<RECT>) {
        let Some(rect) = rect else {
            self.hide();
            return;
        };
        let w = rect_width(rect);
        let h = rect_height(rect);
        if w <= 0 || h <= 0 {
            self.hide();
            return;
        }
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(windows::Win32::UI::WindowsAndMessaging::HWND_TOPMOST),
                rect.left,
                rect.top,
                w,
                h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = InvalidateRect(Some(self.hwnd), None, true);
        }
    }

    pub fn hide(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }
}

impl Drop for TargetOutline {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

unsafe extern "system" fn outline_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            let mut client = RECT::default();
            let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut client) };
            unsafe {
                let bg = CreateSolidBrush(OUTLINE_COLORKEY);
                FillRect(hdc, &client, bg);
                let _ = DeleteObject(bg.into());

                let pen = CreatePen(PS_SOLID, 3, ANNA_BLUE);
                let old_pen = SelectObject(hdc, pen.into());
                let old_brush = SelectObject(hdc, GetStockObject(NULL_BRUSH));
                let _ = Rectangle(hdc, 1, 1, client.right - 1, client.bottom - 1);
                let _ = SelectObject(hdc, old_brush);
                let _ = SelectObject(hdc, old_pen);
                let _ = DeleteObject(pen.into());
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// Thread-local hook state for WH_MOUSE_LL / WH_KEYBOARD_LL (hooks run on the main UI thread).
struct HookState {
    notify_hwnd: HWND,
    msg_click: u32,
    msg_cancel: u32,
    consume_mouse_up: bool,
    mouse_hook: HHOOK,
    key_hook: HHOOK,
}

thread_local! {
    static HOOK_STATE: RefCell<Option<HookState>> = const { RefCell::new(None) };
}

pub struct NativePicker {
    automation: IUIAutomation,
    outline: TargetOutline,
    source_pid: u32,
    app_name: String,
}

impl NativePicker {
    pub fn start(
        source_hwnd: HWND,
        notify_hwnd: HWND,
        msg_click: u32,
        msg_cancel: u32,
    ) -> Result<Self, String> {
        let automation: IUIAutomation =
            unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
                .map_err(|_| "Could not initialize Windows UI Automation.".to_owned())?;

        let source_pid = window_process_id(source_hwnd);
        let exe = process_exe_name(source_pid);
        let app_name = friendly_app_name(exe.as_deref());
        let outline = TargetOutline::new()?;

        let mouse_hook = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), None, 0) }
            .map_err(|_| "Could not install mouse hook for element selection.".to_owned())?;
        let key_hook = match unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_hook_proc), None, 0) }
        {
            Ok(h) => h,
            Err(_) => {
                let _ = unsafe { UnhookWindowsHookEx(mouse_hook) };

                return Err("Could not install keyboard hook for element selection.".to_owned());
            }
        };

        HOOK_STATE.with(|cell| {
            *cell.borrow_mut() = Some(HookState {
                notify_hwnd,
                msg_click,
                msg_cancel,
                consume_mouse_up: false,
                mouse_hook,
                key_hook,
            });
        });

        let picker = Self {
            automation,
            outline,
            source_pid,
            app_name,
        };
        picker.hover();

        Ok(picker)
    }

    pub fn hover(&self) {
        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt) }.is_err() {
            return;
        }
        let target = self.element_at(pt).map(|t| t.target);
        self.outline.show(target);
    }

    pub fn element_at(&self, pt: POINT) -> Option<NativeTarget> {
        let win_hwnd = unsafe { WindowFromPoint(pt) };
        // Calling UI Automation on our own UI thread's HWND deadlocks via synchronous WM_GETOBJECT.
        if !win_hwnd.is_invalid() && window_process_id(win_hwnd) == unsafe { GetCurrentProcessId() } {
            return None;
        }

        let element = unsafe { self.automation.ElementFromPoint(pt) }.ok()?;
        let rect = unsafe { element.CurrentBoundingRectangle() }.ok()?;
        if rect_width(rect) <= 0 || rect_height(rect) <= 0 || !rect_contains(rect, pt.x, pt.y) {
            return None;
        }

        let monitor_rect = monitor_rect_at(pt)?;
        let root_hwnd = if !win_hwnd.is_invalid() {
            let ancestor = unsafe { GetAncestor(win_hwnd, GA_ROOT) };
            if !ancestor.is_invalid() { ancestor } else { win_hwnd }
        } else {
            unsafe { GetForegroundWindow() }
        };

        let mut win_rect = RECT::default();
        let raw_context = if !root_hwnd.is_invalid()
            && unsafe { GetWindowRect(root_hwnd, &mut win_rect) }.is_ok()
            && rect_width(win_rect) > 0
            && rect_height(win_rect) > 0
        {
            win_rect
        } else {
            rect
        };

        let context = intersect_rect(raw_context, monitor_rect)?;
        let visible = intersect_rect(rect, context)?;
        if !rect_contains(visible, pt.x, pt.y) {
            return None;
        }

        let control_type = unsafe { element.CurrentControlType() }.ok();
        let role = control_type.map(control_type_name).map(str::to_owned);
        let is_password = unsafe { element.CurrentIsPassword() }
            .map(|b| b.as_bool())
            .unwrap_or(false);

        let mut label = None;
        let mut selected_text = None;
        if !is_password {
            let name = unsafe { element.CurrentName() }
                .ok()
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty());
            let value = read_value_pattern(&element);
            label = name
                .or(value)
                .map(|s| s.chars().take(METADATA_LIMIT).collect());
            selected_text = read_selected_text(&element)
                .map(|s| s.chars().take(METADATA_LIMIT).collect());
        }

        let elem_pid = unsafe { element.CurrentProcessId() }
            .ok()
            .and_then(|p| u32::try_from(p).ok())
            .unwrap_or(self.source_pid);
        let app = if elem_pid != self.source_pid {
            friendly_app_name(process_exe_name(elem_pid).as_deref())
        } else {
            self.app_name.clone()
        };
        let title = if !root_hwnd.is_invalid() {
            window_title(root_hwnd)
        } else {
            None
        };

        Some(NativeTarget {
            app,
            title,
            role: role.clone(),
            label,
            selected_text,
            context_note: if role.is_none() {
                Some("UI Automation did not return an element role.".to_owned())
            } else {
                None
            },
            target: visible,
            context,
            click: Some(pt),
        })
    }

    pub fn stop(&mut self) {
        self.outline.hide();
        HOOK_STATE.with(|cell| {
            if let Some(state) = cell.borrow_mut().take() {
                unsafe {
                    let _ = UnhookWindowsHookEx(state.mouse_hook);
                    let _ = UnhookWindowsHookEx(state.key_hook);
                }
            }
        });
    }
}

impl Drop for NativePicker {
    fn drop(&mut self) {
        self.stop();
    }
}

unsafe extern "system" fn mouse_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let msg = wparam.0 as u32;
        if msg == WM_LBUTTONDOWN || msg == WM_LBUTTONUP {
            let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
            let consumed = HOOK_STATE.with(|cell| {
                let mut borrow = cell.borrow_mut();
                let Some(state) = borrow.as_mut() else {
                    return false;
                };
                if msg == WM_LBUTTONDOWN {
                    state.consume_mouse_up = true;
                    return true;
                }
                if msg == WM_LBUTTONUP && state.consume_mouse_up {
                    state.consume_mouse_up = false;
                    let packed_x = info.pt.x as isize;
                    let packed_y = info.pt.y as isize;
                    unsafe {
                        let _ = PostMessageW(
                            Some(state.notify_hwnd),
                            state.msg_click,
                            WPARAM(packed_x as usize),
                            LPARAM(packed_y),
                        );
                    }
                    return true;
                }
                false
            });
            if consumed {
                return LRESULT(1);
            }
        }
    }

    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn key_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && wparam.0 as u32 == WM_KEYDOWN {
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if info.vkCode == VK_ESCAPE.0 as u32 {
            let consumed = HOOK_STATE.with(|cell| {
                let borrow = cell.borrow();
                let Some(state) = borrow.as_ref() else {
                    return false;
                };
                unsafe {
                    let _ = PostMessageW(
                        Some(state.notify_hwnd),
                        state.msg_cancel,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
                true
            });
            if consumed {
                return LRESULT(1);
            }
        }
    }

    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn read_value_pattern(element: &IUIAutomationElement) -> Option<String> {
    let pattern = unsafe { element.GetCurrentPattern(UIA_ValuePatternId) }.ok()?;
    let value_pattern: IUIAutomationValuePattern = pattern.cast().ok()?;
    let val = unsafe { value_pattern.CurrentValue() }.ok()?.to_string();
    if val.is_empty() {
        return None;
    }

    Some(val)
}

fn read_selected_text(element: &IUIAutomationElement) -> Option<String> {
    let pattern = unsafe { element.GetCurrentPattern(UIA_TextPatternId) }.ok()?;
    let text_pattern: IUIAutomationTextPattern = pattern.cast().ok()?;
    let selection = unsafe { text_pattern.GetSelection() }.ok()?;
    let len = unsafe { selection.Length() }.ok()?;
    if len <= 0 {
        return None;
    }
    let range = unsafe { selection.GetElement(0) }.ok()?;
    let text = unsafe { range.GetText(METADATA_LIMIT as i32) }
        .ok()?
        .to_string();
    if text.is_empty() {
        return None;
    }

    Some(text)
}

fn monitor_rect_at(pt: POINT) -> Option<RECT> {
    let monitor = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    if monitor.is_invalid() {
        return None;
    }
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return None;
    }

    Some(info.rcMonitor)
}

#[allow(non_upper_case_globals)]
fn control_type_name(id: windows::Win32::UI::Accessibility::UIA_CONTROLTYPE_ID) -> &'static str {
    match id {
        UIA_ButtonControlTypeId => "Button",
        UIA_CheckBoxControlTypeId => "CheckBox",
        UIA_ComboBoxControlTypeId => "ComboBox",
        UIA_DataItemControlTypeId => "DataItem",
        UIA_DocumentControlTypeId => "Document",
        UIA_EditControlTypeId => "Edit",
        UIA_GroupControlTypeId => "Group",
        UIA_HyperlinkControlTypeId => "Hyperlink",
        UIA_ImageControlTypeId => "Image",
        UIA_ListControlTypeId => "List",
        UIA_ListItemControlTypeId => "ListItem",
        UIA_MenuBarControlTypeId => "MenuBar",
        UIA_MenuControlTypeId => "Menu",
        UIA_MenuItemControlTypeId => "MenuItem",
        UIA_PaneControlTypeId => "Pane",
        UIA_RadioButtonControlTypeId => "RadioButton",
        UIA_ScrollBarControlTypeId => "ScrollBar",
        UIA_SliderControlTypeId => "Slider",
        UIA_StatusBarControlTypeId => "StatusBar",
        UIA_TabControlTypeId => "Tab",
        UIA_TabItemControlTypeId => "TabItem",
        UIA_TextControlTypeId => "Text",
        UIA_ToolBarControlTypeId => "ToolBar",
        UIA_TreeControlTypeId => "Tree",
        UIA_TreeItemControlTypeId => "TreeItem",
        UIA_WindowControlTypeId => "Window",
        _ => "Element",
    }
}

// ---------------------------------------------------------------------------
// RegionPicker: full virtual-screen translucent overlay for manual drag area.
// ---------------------------------------------------------------------------

struct RegionState {
    notify_hwnd: HWND,
    msg_done: u32,
    origin_x: i32,
    origin_y: i32,
    dragging: bool,
    start: POINT,
    current: POINT,
}

thread_local! {
    static REGION_STATE: RefCell<Option<RegionState>> = const { RefCell::new(None) };
    static REGION_RESULT: RefCell<Option<RECT>> = const { RefCell::new(None) };
}

pub struct RegionPicker {
    hwnd: HWND,
}

impl RegionPicker {
    pub fn start(notify_hwnd: HWND, msg_done: u32) -> Result<Self, String> {
        let class_name = wide("AnnaRegionPickerClass");
        let hinstance: HINSTANCE = unsafe { GetModuleHandleW(None) }
            .map_err(|_| "Could not get module handle.".to_owned())?
            .into();

        let wc = WNDCLASSW {
            lpfnWndProc: Some(region_wnd_proc),
            hInstance: hinstance,
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        unsafe {
            let _ = RegisterClassW(&wc);
        }

        let vx = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
        let vy = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
        let vw = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
        let vh = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };

        REGION_RESULT.with(|r| *r.borrow_mut() = None);
        REGION_STATE.with(|s| {
            *s.borrow_mut() = Some(RegionState {
                notify_hwnd,
                msg_done,
                origin_x: vx,
                origin_y: vy,
                dragging: false,
                start: POINT::default(),
                current: POINT::default(),
            });
        });

        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
                PCWSTR(class_name.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                vx,
                vy,
                vw,
                vh,
                None,
                None,
                Some(hinstance),
                None,
            )
        }
        .map_err(|_| "Could not create region overlay.".to_owned())?;

        unsafe {
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 85, LWA_ALPHA);
        }
        exclude_from_capture(hwnd);

        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(
                hwnd,
                Some(windows::Win32::UI::WindowsAndMessaging::HWND_TOPMOST),
                vx,
                vy,
                vw,
                vh,
                SWP_SHOWWINDOW,
            );
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(hwnd));
        }

        Ok(Self { hwnd })
    }

    pub fn take_result() -> Option<RECT> {
        REGION_RESULT.with(|r| r.borrow_mut().take())
    }
}

impl Drop for RegionPicker {
    fn drop(&mut self) {
        REGION_STATE.with(|s| *s.borrow_mut() = None);
        unsafe {
            let _ = ReleaseCapture();
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

unsafe extern "system" fn region_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_SETCURSOR => {
            if let Ok(cursor) = unsafe { LoadCursorW(None, IDC_CROSS) } {
                unsafe {
                    SetCursor(Some(cursor));
                }
            }
            LRESULT(1)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            REGION_STATE.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut() {
                    state.dragging = true;
                    state.start = POINT { x, y };
                    state.current = POINT { x, y };
                }
            });
            unsafe {
                SetCapture(hwnd);
                let _ = InvalidateRect(Some(hwnd), None, true);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let redraw = REGION_STATE.with(|cell| {
                if let Some(state) = cell.borrow_mut().as_mut()
                    && state.dragging
                {
                    state.current = POINT { x, y };
                    return true;
                }
                false
            });
            if redraw {
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, true);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let _ = unsafe { ReleaseCapture() };
            let notify = REGION_STATE.with(|cell| {
                let mut borrow = cell.borrow_mut();
                let state = borrow.as_mut()?;
                if !state.dragging {
                    return None;
                }
                state.dragging = false;
                state.current = POINT { x, y };
                let left = state.start.x.min(state.current.x);
                let top = state.start.y.min(state.current.y);
                let right = state.start.x.max(state.current.x);
                let bottom = state.start.y.max(state.current.y);
                let result = if right - left >= 4 && bottom - top >= 4 {
                    Some(RECT {
                        left: state.origin_x + left,
                        top: state.origin_y + top,
                        right: state.origin_x + right,
                        bottom: state.origin_y + bottom,
                    })
                } else {
                    None
                };
                REGION_RESULT.with(|r| *r.borrow_mut() = result);
                Some((state.notify_hwnd, state.msg_done))
            });
            if let Some((target, done_msg)) = notify {
                unsafe {
                    let _ = PostMessageW(Some(target), done_msg, WPARAM(0), LPARAM(0));
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            finish_region_cancel();
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 == VK_ESCAPE.0 as usize {
                finish_region_cancel();
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            let mut client = RECT::default();
            let _ = unsafe {
                windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut client)
            };
            unsafe {
                let bg = CreateSolidBrush(COLORREF(0x0010_1010));
                FillRect(hdc, &client, bg);
                let _ = DeleteObject(bg.into());

                let sel = REGION_STATE.with(|cell| {
                    let borrow = cell.borrow();
                    let state = borrow.as_ref()?;
                    state.dragging.then_some(RECT {
                        left: state.start.x.min(state.current.x),
                        top: state.start.y.min(state.current.y),
                        right: state.start.x.max(state.current.x),
                        bottom: state.start.y.max(state.current.y),
                    })
                });
                if let Some(sel) = sel {
                    let fill = CreateSolidBrush(COLORREF(0x00D0_7020));
                    FillRect(hdc, &sel, fill);
                    let _ = DeleteObject(fill.into());
                    let pen = CreatePen(PS_SOLID, 2, ANNA_BLUE);
                    let old_pen = SelectObject(hdc, pen.into());
                    let old_brush = SelectObject(hdc, GetStockObject(NULL_BRUSH));
                    let _ = Rectangle(hdc, sel.left, sel.top, sel.right, sel.bottom);
                    let _ = SelectObject(hdc, old_brush);
                    let _ = SelectObject(hdc, old_pen);
                    let _ = DeleteObject(pen.into());
                }
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn finish_region_cancel() {
    REGION_RESULT.with(|r| *r.borrow_mut() = None);
    let notify = REGION_STATE.with(|cell| {
        let borrow = cell.borrow();
        borrow.as_ref().map(|s| (s.notify_hwnd, s.msg_done))
    });
    if let Some((target, done_msg)) = notify {
        unsafe {
            let _ = PostMessageW(Some(target), done_msg, WPARAM(0), LPARAM(0));
        }
    }
}
