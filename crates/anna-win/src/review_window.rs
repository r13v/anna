use std::cell::RefCell;
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use anna_core::{Note, PreviewCrop, render_preview_crop};
use uuid::Uuid;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, HBRUSH, HDC, HFONT,
    InvalidateRect, PAINTSTRUCT, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE, RedrawWindow,
    SetBkColor, SetTextColor,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    ICC_LISTVIEW_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx, LV_VIEW_DETAILS, LVCF_WIDTH,
    LVCOLUMNW, LVIF_TEXT, LVITEMW, LVIS_SELECTED, LVM_DELETEALLITEMS, LVM_INSERTCOLUMNW,
    LVM_INSERTITEMW, LVM_SETCOLUMNWIDTH, LVM_SETEXTENDEDLISTVIEWSTYLE, LVM_SETITEMSTATE,
    LVM_SETVIEW, LVN_ITEMCHANGED, LVS_EX_CHECKBOXES, LVS_EX_FULLROWSELECT, LVS_NOCOLUMNHEADER,
    LVS_REPORT, LVS_SHOWSELALWAYS, LVS_SINGLESEL, NMHDR, NMLISTVIEW, WC_LISTVIEWW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CreateWindowExW, DefWindowProcW, DestroyWindow, EN_CHANGE,
    ES_AUTOVSCROLL, ES_MULTILINE, ES_READONLY, ES_WANTRETURN, GetClientRect, GetWindowTextLengthW,
    GetWindowTextW, HICON, HMENU, ICON_BIG, ICON_SMALL, MB_ICONWARNING, MB_OKCANCEL, MessageBoxW,
    MoveWindow, PostMessageW, RegisterClassW, SW_HIDE, SW_SHOW, SendMessageW, SetForegroundWindow,
    SetWindowTextW, ShowWindow, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_CTLCOLORBTN,
    WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC, WM_ERASEBKGND, WM_GETMINMAXINFO, WM_NOTIFY, WM_PAINT,
    WM_SETFONT, WM_SETICON, WM_SETTINGCHANGE, WM_SIZE, WNDCLASSW, WS_BORDER, WS_CHILD,
    WS_OVERLAPPEDWINDOW, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};
use windows::core::PCWSTR;

use crate::capture::draw_rgba_fitted;
use crate::icon::{IconPhase, create_hicon};
use crate::theme::{
    ThemePalette, apply_control_theme, apply_listview_theme, apply_window_dark_mode,
};
use crate::win_util::{
    create_heading_font, create_ui_font, rect_height, rect_width, scale_px, wide, window_dpi,
};

const ID_BTN_NEW_SESSION: usize = 301;
const ID_BTN_COPY: usize = 302;
const ID_BTN_DELETE: usize = 303;
const ID_LIST_NOTES: usize = 304;
const ID_EDIT_COMMENT: usize = 305;
const ID_BTN_SELECT_ELEMENT: usize = 306;
const ID_BTN_SELECT_AREA: usize = 307;

const MIN_WIDTH: i32 = 720;
const MIN_HEIGHT: i32 = 480;
const HEADER_H: i32 = 46;
const STATUS_H: i32 = 26;
const SIDEBAR_W: i32 = 230;
const LVIS_STATE_IMAGE_MASK: u32 = 0xF000;
const LVIS_UNCHECKED: u32 = 1 << 12;
const LVIS_CHECKED: u32 = 2 << 12;

#[derive(Debug, Clone)]
pub enum ReviewAction {
    SelectElement,
    SelectArea,
    NewSession,
    CopyForAgent(Option<HashSet<Uuid>>),
    SelectNote(Uuid),
    EditComment(Uuid, String),
    DeleteNote(Uuid),
}

struct WindowControls {
    hwnd: HWND,
    header_label: HWND,
    btn_select_element: HWND,
    btn_select_area: HWND,
    btn_new_session: HWND,
    btn_copy: HWND,
    list_view: HWND,
    detail_title: HWND,
    detail_source: HWND,
    btn_delete: HWND,
    preview_box: HWND,
    comment_label: HWND,
    comment_edit: HWND,
    context_label: HWND,
    context_edit: HWND,
    empty_label: HWND,
    status_label: HWND,
}

struct ReviewUiState {
    notify_hwnd: HWND,
    msg_action: u32,
    controls: WindowControls,
    palette: ThemePalette,
    bg_brush: HBRUSH,
    surface_brush: HBRUSH,
    notes: Vec<Note>,
    selected: Option<Uuid>,
    excluded: HashSet<Uuid>,
    preview: Option<PreviewCrop>,
    suppress_events: bool,
    pending_actions: Vec<ReviewAction>,
}

impl Drop for ReviewUiState {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.bg_brush.into());
            let _ = DeleteObject(self.surface_brush.into());
        }
    }
}

thread_local! {
    static REVIEW_UI: RefCell<Option<ReviewUiState>> = const { RefCell::new(None) };
}

pub struct ReviewWindow {
    hwnd: HWND,
    font: HFONT,
    heading_font: HFONT,
    icon_small: Option<HICON>,
    icon_big: Option<HICON>,
}

impl ReviewWindow {
    pub fn create(notify_hwnd: HWND, msg_action: u32) -> Result<Self, String> {
        unsafe {
            let icc = INITCOMMONCONTROLSEX {
                dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_LISTVIEW_CLASSES,
            };
            let _ = InitCommonControlsEx(&icc);
        }

        let hinstance: HINSTANCE = unsafe { GetModuleHandleW(None) }
            .map_err(|_| "Could not get module handle.".to_owned())?
            .into();

        let preview_class = wide("AnnaPreviewCanvasClass");
        let preview_wc = WNDCLASSW {
            lpfnWndProc: Some(preview_wnd_proc),
            hInstance: hinstance,
            lpszClassName: PCWSTR(preview_class.as_ptr()),
            ..Default::default()
        };
        unsafe {
            let _ = RegisterClassW(&preview_wc);
        }

        let palette = ThemePalette::current();
        let bg_brush = unsafe { CreateSolidBrush(palette.bg) };
        let surface_brush = unsafe { CreateSolidBrush(palette.surface) };
        let class_name = wide("AnnaReviewWindowClass");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(review_wnd_proc),
            hInstance: hinstance,
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        unsafe {
            let _ = RegisterClassW(&wc);
        }

        let title = wide("Anna");
        let hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPEDWINDOW,
                160,
                100,
                820,
                620,
                None,
                None,
                Some(hinstance),
                None,
            )
        }
        .map_err(|_| "Could not create Review window.".to_owned())?;

        let dpi = window_dpi(hwnd);
        let font = create_ui_font(dpi);
        let heading_font = create_heading_font(dpi);
        let static_cls = wide("STATIC");
        let btn_cls = wide("BUTTON");
        let edit_cls = wide("EDIT");

        let make_child = |cls: &[u16], text: &str, style: WINDOW_STYLE, ex: u32, id: usize| -> Result<HWND, String> {
            let t = wide(text);
            let child = unsafe {
                CreateWindowExW(
                    windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(ex),
                    PCWSTR(cls.as_ptr()),
                    PCWSTR(t.as_ptr()),
                    WS_CHILD | WS_VISIBLE | style,
                    0,
                    0,
                    10,
                    10,
                    Some(hwnd),
                    if id != 0 { Some(HMENU(id as *mut _)) } else { None },
                    Some(hinstance),
                    None,
                )
            }
            .map_err(|_| format!("Could not create control {text}."))?;
            unsafe {
                SendMessageW(child, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
            }
            Ok(child)
        };

        let header_label = make_child(&static_cls, "Review · 0", WINDOW_STYLE(0), 0, 0)?;
        unsafe {
            SendMessageW(
                header_label,
                WM_SETFONT,
                Some(WPARAM(heading_font.0 as usize)),
                Some(LPARAM(1)),
            );
        }
        let btn_select_element = make_child(
            &btn_cls,
            "Select Element",
            WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
            0,
            ID_BTN_SELECT_ELEMENT,
        )?;
        let btn_select_area = make_child(
            &btn_cls,
            "Select Area",
            WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
            0,
            ID_BTN_SELECT_AREA,
        )?;
        let btn_new_session = make_child(
            &btn_cls,
            "New Session...",
            WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
            0,
            ID_BTN_NEW_SESSION,
        )?;
        let btn_copy = make_child(
            &btn_cls,
            "Copy for Agent",
            WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32),
            0,
            ID_BTN_COPY,
        )?;

        let list_view = unsafe {
            CreateWindowExW(
                Default::default(),
                WC_LISTVIEWW,
                PCWSTR::null(),
                WS_CHILD
                    | WS_VISIBLE
                    | WS_TABSTOP
                    | WINDOW_STYLE(
                        LVS_REPORT | LVS_SINGLESEL | LVS_SHOWSELALWAYS | LVS_NOCOLUMNHEADER,
                    ),
                0,
                0,
                10,
                10,
                Some(hwnd),
                Some(HMENU(ID_LIST_NOTES as *mut _)),
                Some(hinstance),
                None,
            )
        }
        .map_err(|_| "Could not create note list.".to_owned())?;

        unsafe {
            SendMessageW(list_view, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
            SendMessageW(
                list_view,
                LVM_SETEXTENDEDLISTVIEWSTYLE,
                Some(WPARAM((LVS_EX_CHECKBOXES | LVS_EX_FULLROWSELECT) as usize)),
                Some(LPARAM((LVS_EX_CHECKBOXES | LVS_EX_FULLROWSELECT) as isize)),
            );
            SendMessageW(list_view, LVM_SETVIEW, Some(WPARAM(LV_VIEW_DETAILS as usize)), Some(LPARAM(0)));
            let mut col = LVCOLUMNW {
                mask: LVCF_WIDTH,
                cx: SIDEBAR_W - 24,
                ..Default::default()
            };
            SendMessageW(
                list_view,
                LVM_INSERTCOLUMNW,
                Some(WPARAM(0)),
                Some(LPARAM(&mut col as *mut _ as isize)),
            );
        }

        let detail_title = make_child(&static_cls, "", WINDOW_STYLE(0), 0, 0)?;
        let detail_source = make_child(&static_cls, "", WINDOW_STYLE(0), 0, 0)?;
        let btn_delete = make_child(
            &btn_cls,
            "Delete Note",
            WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
            0,
            ID_BTN_DELETE,
        )?;
        let preview_box = make_child(&preview_class, "", WS_BORDER, 0, 0)?;
        let comment_label = make_child(&static_cls, "Comment", WINDOW_STYLE(0), 0, 0)?;
        let comment_edit = make_child(
            &edit_cls,
            "",
            WS_TABSTOP
                | WS_BORDER
                | WS_VSCROLL
                | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32),
            0,
            ID_EDIT_COMMENT,
        )?;
        let context_label = make_child(&static_cls, "Exported context", WINDOW_STYLE(0), 0, 0)?;
        let context_edit = make_child(
            &edit_cls,
            "",
            WS_BORDER
                | WS_VSCROLL
                | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_READONLY) as u32),
            0,
            0,
        )?;
        let empty_label = make_child(
            &static_cls,
            "No notes yet. Use the Anna tray menu or press Ctrl+Shift+A to capture an element.",
            WINDOW_STYLE(0),
            0,
            0,
        )?;
        let status_label = make_child(&static_cls, "", WINDOW_STYLE(0), 0, 0)?;

        let controls = WindowControls {
            hwnd,
            header_label,
            btn_select_element,
            btn_select_area,
            btn_new_session,
            btn_copy,
            list_view,
            detail_title,
            detail_source,
            btn_delete,
            preview_box,
            comment_label,
            comment_edit,
            context_label,
            context_edit,
            empty_label,
            status_label,
        };

        set_detail_visible(&controls, false);
        apply_controls_theme(&controls, palette);
        REVIEW_UI.with(|cell| {
            *cell.borrow_mut() = Some(ReviewUiState {
                notify_hwnd,
                msg_action,
                controls,
                palette,
                bg_brush,
                surface_brush,
                notes: Vec::new(),
                selected: None,
                excluded: HashSet::new(),
                preview: None,
                suppress_events: false,
                pending_actions: Vec::new(),
            });
        });

        let icon_small = create_hicon(16, IconPhase::App);
        let icon_big = create_hicon(32, IconPhase::App);
        unsafe {
            if let Some(icon) = icon_small {
                SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(ICON_SMALL as usize)),
                    Some(LPARAM(icon.0 as isize)),
                );
            }
            if let Some(icon) = icon_big {
                SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(ICON_BIG as usize)),
                    Some(LPARAM(icon.0 as isize)),
                );
            }
        }

        layout_controls();

        Ok(Self {
            hwnd,
            font,
            heading_font,
            icon_small,
            icon_big,
        })
    }

    pub fn show(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    pub fn sync(
        &self,
        notes: &[Note],
        selected: Option<Uuid>,
        status: &str,
        busy: bool,
        image_path_for: impl Fn(Uuid) -> PathBuf,
    ) {
        REVIEW_UI.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let Some(state) = borrow.as_mut() else {
                return;
            };

            state.suppress_events = true;

            let valid_ids: HashSet<Uuid> = notes.iter().map(|n| n.id).collect();
            state.excluded.retain(|id| valid_ids.contains(id));

            let list_changed = state.notes.len() != notes.len()
                || state
                    .notes
                    .iter()
                    .zip(notes.iter())
                    .any(|(a, b)| a.id != b.id || a.text != b.text);
            let selection_changed = state.selected != selected;

            state.notes = notes.to_vec();
            state.selected = selected;

            let c = &state.controls;
            set_text(c.header_label, &format!("Review · {}", notes.len()));
            set_text(c.status_label, status);

            let selected_for_export = notes.len().saturating_sub(state.excluded.len());
            let all_selected = selected_for_export == notes.len();
            set_text(
                c.btn_copy,
                if all_selected {
                    "Copy for Agent"
                } else {
                    "Copy Selected for Agent"
                },
            );
            unsafe {
                let _ = EnableWindow(c.btn_new_session, !notes.is_empty() && !busy);
                let _ = EnableWindow(c.btn_copy, selected_for_export > 0);
            }

            if list_changed {
                unsafe {
                    SendMessageW(c.list_view, LVM_DELETEALLITEMS, Some(WPARAM(0)), Some(LPARAM(0)));
                }
                for (idx, note) in notes.iter().enumerate() {
                    let preview_text = if note.text.is_empty() {
                        "Add a comment"
                    } else {
                        note.text.lines().next().unwrap_or("")
                    };
                    let label = format!("{}. {} — {}", idx + 1, preview_text, note.capture.source_label());
                    let mut wide_label = wide(&label);
                    let mut item = LVITEMW {
                        mask: LVIF_TEXT,
                        iItem: idx as i32,
                        pszText: windows::core::PWSTR(wide_label.as_mut_ptr()),
                        ..Default::default()
                    };
                    unsafe {
                        SendMessageW(
                            c.list_view,
                            LVM_INSERTITEMW,
                            Some(WPARAM(0)),
                            Some(LPARAM(&mut item as *mut _ as isize)),
                        );
                        let checked = !state.excluded.contains(&note.id);
                        set_listview_checked(c.list_view, idx as i32, checked);
                    }
                }
            }

            if let Some(sel_id) = selected
                && let Some(pos) = notes.iter().position(|n| n.id == sel_id)
            {
                let mut item = LVITEMW {
                    stateMask: LVIS_SELECTED,
                    state: LVIS_SELECTED,
                    ..Default::default()
                };
                unsafe {
                    SendMessageW(
                        c.list_view,
                        LVM_SETITEMSTATE,
                        Some(WPARAM(pos)),
                        Some(LPARAM(&mut item as *mut _ as isize)),
                    );
                }
            }

            if list_changed || selection_changed {
                update_detail_pane(state, &image_path_for);
            }

            state.suppress_events = false;
        });
    }

    pub fn take_actions() -> Vec<ReviewAction> {
        REVIEW_UI.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let Some(state) = borrow.as_mut() else {
                return Vec::new();
            };

            std::mem::take(&mut state.pending_actions)
        })
    }

    pub fn confirm_new_session(&self) -> bool {
        let title = wide("Start a new session?");
        let body = wide(
            "This clears the current notes and screenshots. Saved exports stay available.",
        );
        let result = unsafe {
            MessageBoxW(
                Some(self.hwnd),
                PCWSTR(body.as_ptr()),
                PCWSTR(title.as_ptr()),
                MB_OKCANCEL | MB_ICONWARNING,
            )
        };

        result == windows::Win32::UI::WindowsAndMessaging::IDOK
    }
}

impl Drop for ReviewWindow {
    fn drop(&mut self) {
        REVIEW_UI.with(|cell| *cell.borrow_mut() = None);
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            let _ = DeleteObject(self.font.into());
            let _ = DeleteObject(self.heading_font.into());
            if let Some(icon) = self.icon_small.take() {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyIcon(icon);
            }
            if let Some(icon) = self.icon_big.take() {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyIcon(icon);
            }
        }
    }
}

fn apply_controls_theme(c: &WindowControls, palette: ThemePalette) {
    apply_window_dark_mode(c.hwnd, palette.dark);
    apply_listview_theme(c.list_view, palette);
    for ctrl in [
        c.btn_select_element,
        c.btn_select_area,
        c.btn_new_session,
        c.btn_copy,
        c.btn_delete,
        c.comment_edit,
        c.context_edit,
    ] {
        apply_control_theme(ctrl, palette.dark);
    }
}

fn refresh_theme() {
    let next = ThemePalette::current();
    REVIEW_UI.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(state) = borrow.as_mut() else {
            return;
        };
        if state.palette == next {
            return;
        }

        unsafe {
            let _ = DeleteObject(state.bg_brush.into());
            let _ = DeleteObject(state.surface_brush.into());
            state.bg_brush = CreateSolidBrush(next.bg);
            state.surface_brush = CreateSolidBrush(next.surface);
        }
        state.palette = next;
        apply_controls_theme(&state.controls, next);
        unsafe {
            let _ = RedrawWindow(
                Some(state.controls.hwnd),
                None,
                None,
                RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
            );
        }
    });
}

fn update_detail_pane(state: &mut ReviewUiState, image_path_for: &impl Fn(Uuid) -> PathBuf) {
    let c = &state.controls;
    let found = state.selected.and_then(|id| {
        state
            .notes
            .iter()
            .enumerate()
            .find(|(_, note)| note.id == id)
            .map(|(i, note)| (i + 1, note.clone()))
    });

    let Some((number, note)) = found else {
        state.preview = None;
        let msg = if state.notes.is_empty() {
            "No notes yet. Use the Anna tray menu or press Ctrl+Shift+A to capture an element."
        } else {
            "Select a note"
        };
        set_text(c.empty_label, msg);
        set_detail_visible(c, false);
        unsafe {
            let _ = ShowWindow(c.empty_label, SW_SHOW);
        }
        return;
    };

    unsafe {
        let _ = ShowWindow(c.empty_label, SW_HIDE);
    }
    set_detail_visible(c, true);

    let title = note
        .capture
        .title
        .as_deref()
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| note.capture.source_label());
    set_text(c.detail_title, &title);
    set_text(c.detail_source, &note.capture.source_label());

    let current_edit = read_edit_text(c.comment_edit);
    if current_edit != note.text {
        set_text(c.comment_edit, &note.text.replace('\n', "\r\n"));
    }

    let context_text = note
        .capture
        .displayed_context()
        .into_iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    set_text(c.context_edit, &context_text);

    let png_path = image_path_for(note.id);
    state.preview = fs::read(png_path)
        .ok()
        .and_then(|bytes| render_preview_crop(&note.capture, &bytes, number, 1600));
    unsafe {
        let _ = InvalidateRect(Some(c.preview_box), None, true);
    }
}

fn set_detail_visible(c: &WindowControls, visible: bool) {
    let cmd = if visible { SW_SHOW } else { SW_HIDE };
    unsafe {
        let _ = ShowWindow(c.detail_title, cmd);
        let _ = ShowWindow(c.detail_source, cmd);
        let _ = ShowWindow(c.btn_delete, cmd);
        let _ = ShowWindow(c.preview_box, cmd);
        let _ = ShowWindow(c.comment_label, cmd);
        let _ = ShowWindow(c.comment_edit, cmd);
        let _ = ShowWindow(c.context_label, cmd);
        let _ = ShowWindow(c.context_edit, cmd);
    }
}

fn layout_controls() {
    REVIEW_UI.with(|cell| {
        let borrow = cell.borrow();
        let Some(state) = borrow.as_ref() else {
            return;
        };
        let c = &state.controls;
        let mut rc = RECT::default();
        if unsafe { GetClientRect(c.hwnd, &mut rc) }.is_err() {
            return;
        }
        let dpi = window_dpi(c.hwnd);
        let s = |v: i32| scale_px(v, dpi);
        let w = rect_width(rc);
        let h = rect_height(rc);
        let header_h = s(HEADER_H);
        let status_h = s(STATUS_H);
        let sidebar_w = s(SIDEBAR_W);
        let body_y = header_h;
        let body_h = (h - header_h - status_h).max(s(120));

        unsafe {
            let _ = MoveWindow(c.header_label, s(14), s(14), s(140), s(22), true);
            let _ = MoveWindow(c.btn_select_element, w - s(516), s(9), s(112), s(28), true);
            let _ = MoveWindow(c.btn_select_area, w - s(396), s(9), s(100), s(28), true);
            let _ = MoveWindow(c.btn_new_session, w - s(288), s(9), s(116), s(28), true);
            let _ = MoveWindow(c.btn_copy, w - s(164), s(9), s(152), s(28), true);

            let _ = MoveWindow(c.list_view, 0, body_y, sidebar_w, body_h, true);
            SendMessageW(
                c.list_view,
                LVM_SETCOLUMNWIDTH,
                Some(WPARAM(0)),
                Some(LPARAM((sidebar_w - s(24)).max(s(100)) as isize)),
            );

            let rx = sidebar_w + s(14);
            let rw = (w - rx - s(14)).max(s(180));
            let _ = MoveWindow(c.empty_label, rx, body_y + s(40), rw, s(44), true);

            let _ = MoveWindow(c.detail_title, rx, body_y + s(10), rw - s(96), s(20), true);
            let _ = MoveWindow(c.detail_source, rx, body_y + s(30), rw - s(96), s(18), true);
            let _ = MoveWindow(c.btn_delete, rx + rw - s(88), body_y + s(12), s(88), s(26), true);

            let preview_y = body_y + s(54);
            let preview_h = ((body_h - s(270)).max(s(140))).min(s(340));
            let _ = MoveWindow(c.preview_box, rx, preview_y, rw, preview_h, true);

            let comment_lbl_y = preview_y + preview_h + s(10);
            let _ = MoveWindow(c.comment_label, rx, comment_lbl_y, rw, s(18), true);
            let _ = MoveWindow(c.comment_edit, rx, comment_lbl_y + s(20), rw, s(72), true);

            let ctx_lbl_y = comment_lbl_y + s(100);
            let _ = MoveWindow(c.context_label, rx, ctx_lbl_y, rw, s(18), true);
            let ctx_h = (body_y + body_h - (ctx_lbl_y + s(20)) - s(8)).max(s(64));
            let _ = MoveWindow(c.context_edit, rx, ctx_lbl_y + s(20), rw, ctx_h, true);

            let _ = MoveWindow(c.status_label, s(12), h - status_h + s(4), w - s(24), s(20), true);
        }
    });
}

fn push_action(action: ReviewAction) {
    let notify = REVIEW_UI.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let state = borrow.as_mut()?;
        state.pending_actions.push(action);
        Some((state.notify_hwnd, state.msg_action))
    });
    if let Some((target, msg)) = notify {
        unsafe {
            let _ = PostMessageW(Some(target), msg, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe extern "system" fn review_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => {
            let hdc = HDC(wparam.0 as *mut _);
            let brush = REVIEW_UI.with(|c| c.borrow().as_ref().map(|s| s.bg_brush));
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
            let child = HWND(lparam.0 as *mut _);
            let styled = REVIEW_UI.with(|c| {
                c.borrow().as_ref().map(|s| {
                    let is_readonly_edit = child == s.controls.context_edit;
                    let bg = if is_readonly_edit {
                        s.palette.surface
                    } else {
                        s.palette.bg
                    };
                    let brush = if is_readonly_edit {
                        s.surface_brush
                    } else {
                        s.bg_brush
                    };
                    (bg, s.palette.text, brush)
                })
            });
            if let Some((bg, text, brush)) = styled {
                unsafe {
                    SetBkColor(hdc, bg);
                    SetTextColor(hdc, text);
                }

                return LRESULT(brush.0 as isize);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CTLCOLOREDIT => {
            let hdc = HDC(wparam.0 as *mut _);
            let styled = REVIEW_UI.with(|c| {
                c.borrow()
                    .as_ref()
                    .map(|s| (s.palette.surface, s.palette.text, s.surface_brush))
            });
            if let Some((bg, text, brush)) = styled {
                unsafe {
                    SetBkColor(hdc, bg);
                    SetTextColor(hdc, text);
                }

                return LRESULT(brush.0 as isize);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CTLCOLORBTN => {
            let brush = REVIEW_UI.with(|c| c.borrow().as_ref().map(|s| s.bg_brush));
            if let Some(b) = brush {
                return LRESULT(b.0 as isize);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_SETTINGCHANGE => {
            refresh_theme();
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let dpi = window_dpi(hwnd);
            let info = unsafe {
                &mut *(lparam.0 as *mut windows::Win32::UI::WindowsAndMessaging::MINMAXINFO)
            };
            info.ptMinTrackSize.x = scale_px(MIN_WIDTH, dpi);
            info.ptMinTrackSize.y = scale_px(MIN_HEIGHT, dpi);
            LRESULT(0)
        }
        WM_SIZE => {
            layout_controls();
            LRESULT(0)
        }
        WM_CLOSE => {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            let suppressed = REVIEW_UI.with(|c| c.borrow().as_ref().is_some_and(|s| s.suppress_events));
            if suppressed {
                return LRESULT(0);
            }

            if id == ID_BTN_SELECT_ELEMENT {
                push_action(ReviewAction::SelectElement);
                return LRESULT(0);
            }
            if id == ID_BTN_SELECT_AREA {
                push_action(ReviewAction::SelectArea);
                return LRESULT(0);
            }
            if id == ID_BTN_NEW_SESSION {
                push_action(ReviewAction::NewSession);
                return LRESULT(0);
            }
            if id == ID_BTN_COPY {
                let selection = REVIEW_UI.with(|cell| {
                    let borrow = cell.borrow();
                    let state = borrow.as_ref()?;
                    if state.excluded.is_empty() {
                        return Some(None);
                    }
                    let included: HashSet<Uuid> = state
                        .notes
                        .iter()
                        .map(|n| n.id)
                        .filter(|id| !state.excluded.contains(id))
                        .collect();
                    Some(Some(included))
                });
                if let Some(sel) = selection {
                    push_action(ReviewAction::CopyForAgent(sel));
                }
                return LRESULT(0);
            }
            if id == ID_BTN_DELETE {
                let selected = REVIEW_UI.with(|c| c.borrow().as_ref().and_then(|s| s.selected));
                if let Some(note_id) = selected {
                    push_action(ReviewAction::DeleteNote(note_id));
                }
                return LRESULT(0);
            }
            if id == ID_EDIT_COMMENT && code == EN_CHANGE {
                let edit = REVIEW_UI.with(|c| {
                    let borrow = c.borrow();
                    let state = borrow.as_ref()?;
                    let note_id = state.selected?;
                    let text = read_edit_text(state.controls.comment_edit);
                    Some((note_id, text))
                });
                if let Some((note_id, text)) = edit {
                    push_action(ReviewAction::EditComment(note_id, text));
                }
                return LRESULT(0);
            }
            LRESULT(0)
        }
        WM_NOTIFY => {
            let hdr = unsafe { &*(lparam.0 as *const NMHDR) };
            if hdr.idFrom == ID_LIST_NOTES && hdr.code == LVN_ITEMCHANGED {
                let suppressed =
                    REVIEW_UI.with(|c| c.borrow().as_ref().is_some_and(|s| s.suppress_events));
                if suppressed {
                    return LRESULT(0);
                }
                let nmlv = unsafe { &*(lparam.0 as *const NMLISTVIEW) };
                let idx = nmlv.iItem as usize;
                let selected_changed =
                    (nmlv.uNewState & LVIS_SELECTED.0) != 0 && (nmlv.uOldState & LVIS_SELECTED.0) == 0;
                let check_changed =
                    (nmlv.uNewState & LVIS_STATE_IMAGE_MASK) != (nmlv.uOldState & LVIS_STATE_IMAGE_MASK);

                if check_changed {
                    REVIEW_UI.with(|cell| {
                        let mut borrow = cell.borrow_mut();
                        let Some(state) = borrow.as_mut() else {
                            return;
                        };
                        if let Some(note) = state.notes.get(idx) {
                            let checked = (nmlv.uNewState & LVIS_STATE_IMAGE_MASK) == LVIS_CHECKED;
                            if checked {
                                state.excluded.remove(&note.id);
                            } else {
                                state.excluded.insert(note.id);
                            }
                            let selected_count = state.notes.len().saturating_sub(state.excluded.len());
                            let all_selected = selected_count == state.notes.len();
                            set_text(
                                state.controls.btn_copy,
                                if all_selected {
                                    "Copy for Agent"
                                } else {
                                    "Copy Selected for Agent"
                                },
                            );
                            unsafe {
                                let _ = EnableWindow(state.controls.btn_copy, selected_count > 0);
                            }
                        }
                    });
                }

                if selected_changed {
                    let note_id = REVIEW_UI.with(|cell| {
                        cell.borrow()
                            .as_ref()
                            .and_then(|s| s.notes.get(idx))
                            .map(|n| n.id)
                    });
                    if let Some(id) = note_id {
                        push_action(ReviewAction::SelectNote(id));
                    }
                }
                return LRESULT(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

unsafe extern "system" fn preview_wnd_proc(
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
            let mut rc = RECT::default();
            let _ = unsafe { GetClientRect(hwnd, &mut rc) };
            let preview_bg = REVIEW_UI
                .with(|c| c.borrow().as_ref().map(|s| s.palette.preview_bg))
                .unwrap_or(ThemePalette::light().preview_bg);
            unsafe {
                let bg = CreateSolidBrush(preview_bg);
                FillRect(hdc, &rc, bg);
                let _ = DeleteObject(bg.into());
            }
            let inset = RECT {
                left: rc.left + 8,
                top: rc.top + 8,
                right: (rc.right - 8).max(rc.left + 8),
                bottom: (rc.bottom - 8).max(rc.top + 8),
            };
            REVIEW_UI.with(|cell| {
                if let Some(state) = cell.borrow().as_ref()
                    && let Some(preview) = state.preview.as_ref()
                {
                    draw_rgba_fitted(hdc, inset, preview.width, preview.height, &preview.rgba);
                }
            });
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn set_text(hwnd: HWND, text: &str) {
    let w = wide(text);
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(w.as_ptr()));
    }
}

fn read_edit_text(hwnd: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len + 1) as usize];
    let copied = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if copied <= 0 {
        return String::new();
    }

    String::from_utf16_lossy(&buf[..copied as usize]).replace("\r\n", "\n")
}

unsafe fn set_listview_checked(list_view: HWND, index: i32, checked: bool) {
    let state_bits = if checked { LVIS_CHECKED } else { LVIS_UNCHECKED };
    let mut item = LVITEMW {
        stateMask: windows::Win32::UI::Controls::LIST_VIEW_ITEM_STATE_FLAGS(LVIS_STATE_IMAGE_MASK),
        state: windows::Win32::UI::Controls::LIST_VIEW_ITEM_STATE_FLAGS(state_bits),
        ..Default::default()
    };
    unsafe {
        let _ = SendMessageW(
            list_view,
            LVM_SETITEMSTATE,
            Some(WPARAM(index as usize)),
            Some(LPARAM(&mut item as *mut _ as isize)),
        );
    }
}
