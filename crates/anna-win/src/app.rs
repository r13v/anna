use std::cell::RefCell;
use std::collections::HashSet;
use std::fs;

use anna_core::{BrowserCapture, ExportItem, Note, ReviewStore, Snapshot, agent_prompt};
use uuid::Uuid;
use windows::Win32::Foundation::{
    CloseHandle, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Storage::FileSystem::SYNCHRONIZE;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcessId, OpenMutexW};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    DestroyWindow, DispatchMessageW, EVENT_SYSTEM_FOREGROUND, FindWindowW, GetCursorPos,
    GetForegroundWindow, GetMessageW, HICON, IDYES, IsWindow, KillTimer, MB_ICONERROR,
    MB_ICONINFORMATION, MB_OK, MB_YESNO, MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG, MessageBoxW,
    PostMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow, SetTimer, TPM_BOTTOMALIGN,
    TPM_LEFTALIGN, TrackPopupMenu, TranslateMessage, WINEVENT_OUTOFCONTEXT, WM_APP, WM_COMMAND,
    WM_DESTROY, WM_HOTKEY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WM_TIMER,
    WNDCLASSW, WS_OVERLAPPED,
};
use windows::core::PCWSTR;

use crate::chrome_bridge::{ChromeBridge, ChromeEvent};
use crate::icon::{IconPhase, create_hicon};
use crate::panels::{CommentPanel, NoteUndoPanel};
use crate::picker::{NativePicker, NativeTarget, RegionPicker, TargetOutline};
use crate::review_window::{ReviewAction, ReviewWindow};
use crate::updater::{
    CURRENT_VERSION, UpdateOutcome, check_in_background, install_in_background, take_check_event,
    take_install_result,
};
use crate::win_util::{
    copy_text_to_clipboard, friendly_app_name, is_chrome_exe, process_exe_name, wide,
    window_process_id,
};

const WM_TRAY: u32 = WM_APP + 1;
const WM_PICKER_CLICK: u32 = WM_APP + 2;
const WM_PICKER_CANCEL: u32 = WM_APP + 3;
const WM_REGION_DONE: u32 = WM_APP + 4;
const WM_COMMENT_SUBMIT: u32 = WM_APP + 5;
const WM_UNDO_CLICK: u32 = WM_APP + 6;
const WM_REVIEW_ACTION: u32 = WM_APP + 7;
const WM_CHROME_EVENT: u32 = WM_APP + 8;
const WM_SHOW_REVIEW: u32 = WM_APP + 9;
const WM_SELECT_ELEMENT: u32 = WM_APP + 10;
const WM_UPDATE_CHECK: u32 = WM_APP + 11;
const WM_UPDATE_INSTALL: u32 = WM_APP + 12;

const HOTKEY_ID: i32 = 1;

const TIMER_HOVER: usize = 1;
const TIMER_UNDO: usize = 2;
const TIMER_PRUNE: usize = 3;
const TIMER_CHROME_START: usize = 4;
const TIMER_CHROME_SELECT: usize = 5;

const HOVER_INTERVAL_MS: u32 = 65;
const UNDO_WINDOW_MS: u32 = 5_000;
const PRUNE_INTERVAL_MS: u32 = 3_600_000;
const CHROME_START_TIMEOUT_MS: u32 = 5_000;
const CHROME_SELECT_TIMEOUT_MS: u32 = 55_000;
const MAX_CHROME_ERROR_CHARS: usize = 350;

const MENU_OPEN: usize = 1001;
const MENU_COPY: usize = 1002;
const MENU_SELECT_ELEMENT: usize = 1003;
const MENU_SELECT_AREA: usize = 1004;
const MENU_CHECK_UPDATES: usize = 1005;
const MENU_QUIT: usize = 1006;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SelectionMode {
    Element,
    Region,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SelectionPhase {
    Idle,
    Starting,
    Selecting,
}

impl SelectionPhase {
    fn tooltip(self) -> &'static str {
        match self {
            Self::Idle => "Anna — select element (Ctrl+Shift+A)",
            Self::Starting => "Anna — starting element selection",
            Self::Selecting => "Anna — ready to annotate",
        }
    }
}

struct PendingComment {
    snapshot: Snapshot,
    outline: Option<TargetOutline>,
    chrome_id: Option<Uuid>,
}

struct AppState {
    hwnd: HWND,
    store: ReviewStore,
    notes: Vec<Note>,
    selected: Option<Uuid>,
    status: String,
    mode: Option<SelectionMode>,
    phase: SelectionPhase,
    request_id: Option<Uuid>,
    last_external_hwnd: Option<HWND>,
    picker: Option<NativePicker>,
    region_picker: Option<RegionPicker>,
    region_app_name: String,
    composer: Option<CommentPanel>,
    pending_comment: Option<PendingComment>,
    undo_panel: Option<NoteUndoPanel>,
    undo_note_id: Option<Uuid>,
    review_window: Option<ReviewWindow>,
    chrome: ChromeBridge,
    chrome_request: Option<Uuid>,
    chrome_peer: Option<Uuid>,
    chrome_app_name: String,
    tray_icon: Option<HICON>,
    win_event_hook: Option<HWINEVENTHOOK>,
}

thread_local! {
    static APP: RefCell<Option<AppState>> = const { RefCell::new(None) };
    static LAST_EXTERNAL: RefCell<Option<HWND>> = const { RefCell::new(None) };
}

pub fn run(open_on_start: bool, select_element_on_start: bool) -> Result<(), String> {
    let mutex_name = wide("Local\\AnnaSingleInstance");
    if let Ok(existing_mutex) = unsafe {
        OpenMutexW(
            windows::Win32::System::Threading::SYNCHRONIZATION_ACCESS_RIGHTS(SYNCHRONIZE.0),
            false,
            PCWSTR(mutex_name.as_ptr()),
        )
    } {
        unsafe {
            let _ = CloseHandle(existing_mutex);
        }
        let class_name = wide("AnnaMainAppClass");
        if let Ok(existing) = unsafe { FindWindowW(PCWSTR(class_name.as_ptr()), PCWSTR::null()) }
            && !existing.is_invalid()
        {
            let msg = if select_element_on_start {
                WM_SELECT_ELEMENT
            } else {
                WM_SHOW_REVIEW
            };
            unsafe {
                let _ = PostMessageW(Some(existing), msg, WPARAM(0), LPARAM(0));
            }
        }

        return Ok(());
    }

    let instance_mutex = unsafe { CreateMutexW(None, false, PCWSTR(mutex_name.as_ptr())) }
        .map_err(|_| "Could not create single-instance lock.".to_owned())?;

    let store = ReviewStore::standard().map_err(|e| e.to_string())?;
    let mut status = String::new();
    let notes = match store.read_draft() {
        Ok(draft) => {
            if let Some(set_aside) = draft.set_aside {
                status = format!("Could not read the draft. Moved it to {}.", set_aside.display());
            }
            draft.notes
        }
        Err(error) => {
            status = format!("Could not read the draft. {error}");
            Vec::new()
        }
    };
    let _ = store.prune_exports();

    let hinstance: HINSTANCE = unsafe { GetModuleHandleW(None) }
        .map_err(|_| "Could not get module handle.".to_owned())?
        .into();

    let class_name = wide("AnnaMainAppClass");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(main_wnd_proc),
        hInstance: hinstance,
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    unsafe {
        let _ = RegisterClassW(&wc);
    }

    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            PCWSTR(class_name.as_ptr()),
            PCWSTR::null(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinstance),
            None,
        )
    }
    .map_err(|_| "Could not create Anna message window.".to_owned())?;

    let chrome = ChromeBridge::start(hwnd, WM_CHROME_EVENT);

    let hotkey_ok = unsafe {
        RegisterHotKey(
            Some(hwnd),
            HOTKEY_ID,
            MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT,
            b'A' as u32,
        )
    }
    .is_ok();
    if !hotkey_ok && status.is_empty() {
        status = "The shortcut Ctrl+Shift+A is unavailable. Use the Anna tray menu.".to_owned();
    }

    let win_event_hook = unsafe {
        let hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(foreground_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        (!hook.is_invalid()).then_some(hook)
    };

    record_initial_foreground();

    let tray_icon = create_tray_icon(SelectionPhase::Idle);
    add_tray_icon(hwnd, tray_icon, SelectionPhase::Idle);

    unsafe {
        SetTimer(Some(hwnd), TIMER_PRUNE, PRUNE_INTERVAL_MS, None);
    }

    let selected = notes.first().map(|n| n.id);
    APP.with(|cell| {
        *cell.borrow_mut() = Some(AppState {
            hwnd,
            store,
            notes,
            selected,
            status,
            mode: None,
            phase: SelectionPhase::Idle,
            request_id: None,
            last_external_hwnd: LAST_EXTERNAL.with(|e| *e.borrow()),
            picker: None,
            region_picker: None,
            region_app_name: "Application".to_owned(),
            composer: None,
            pending_comment: None,
            undo_panel: None,
            undo_note_id: None,
            review_window: None,
            chrome,
            chrome_request: None,
            chrome_peer: None,
            chrome_app_name: "Google Chrome".to_owned(),
            tray_icon,
            win_event_hook,
        });
    });

    if open_on_start {
        with_app(|app| app.show_review());
    } else if select_element_on_start {
        with_app(|app| app.toggle_selection(SelectionMode::Element));
    }

    check_in_background(hwnd, WM_UPDATE_CHECK, false);

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    with_app(|app| app.cleanup());
    APP.with(|cell| *cell.borrow_mut() = None);
    unsafe {
        let _ = CloseHandle(instance_mutex);
    }

    Ok(())
}

fn with_app(f: impl FnOnce(&mut AppState)) {
    APP.with(|cell| {
        if let Some(app) = cell.borrow_mut().as_mut() {
            f(app);
        }
    });
}

fn record_initial_foreground() {
    let fg = unsafe { GetForegroundWindow() };
    let self_pid = unsafe { GetCurrentProcessId() };
    if !fg.is_invalid() && window_process_id(fg) != self_pid {
        LAST_EXTERNAL.with(|cell| *cell.borrow_mut() = Some(fg));
    }
}

unsafe extern "system" fn foreground_event_proc(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    let self_pid = unsafe { GetCurrentProcessId() };
    if !hwnd.is_invalid() && window_process_id(hwnd) != self_pid {
        LAST_EXTERNAL.with(|cell| *cell.borrow_mut() = Some(hwnd));
    }
}

impl AppState {
    fn cleanup(&mut self) {
        self.dismiss_undo();
        self.close_comment();
        self.cancel_selection(false);
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_PRUNE);
            let _ = UnregisterHotKey(Some(self.hwnd), HOTKEY_ID);
            if let Some(hook) = self.win_event_hook.take() {
                let _ = UnhookWinEvent(hook);
            }
        }
        remove_tray_icon(self.hwnd);
        if let Some(icon) = self.tray_icon.take() {
            unsafe {
                let _ = DestroyIcon(icon);
            }
        }
        self.review_window = None;
    }

    fn set_phase(&mut self, phase: SelectionPhase) {
        if self.phase == phase {
            return;
        }
        self.phase = phase;
        let new_icon = create_tray_icon(phase);
        update_tray_icon(self.hwnd, new_icon, phase);
        if let Some(old) = std::mem::replace(&mut self.tray_icon, new_icon) {
            unsafe {
                let _ = DestroyIcon(old);
            }
        }
    }

    fn sync_review_window(&self) {
        if let Some(win) = self.review_window.as_ref() {
            let store = &self.store;
            win.sync(&self.notes, self.selected, &self.status, self.mode.is_some(), |id| {
                store.image_path(id)
            });
        }
    }

    fn show_review(&mut self) {
        if self.review_window.is_none() {
            match ReviewWindow::create(self.hwnd, WM_REVIEW_ACTION) {
                Ok(win) => self.review_window = Some(win),
                Err(err) => {
                    self.status = err;
                    return;
                }
            }
        }
        if self.selected.is_none() {
            self.selected = self.notes.first().map(|n| n.id);
        }
        self.sync_review_window();
        if let Some(win) = self.review_window.as_ref() {
            win.show();
        }
    }

    fn show_tray_menu(&mut self) {
        let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
            return;
        };

        let add = |flags, id, label: &str| {
            let w = wide(label);
            unsafe {
                let _ = AppendMenuW(menu, flags, id, PCWSTR(w.as_ptr()));
            }
        };

        add(MF_STRING, MENU_OPEN, "Open");
        add(
            if self.notes.is_empty() {
                MF_STRING | MF_GRAYED
            } else {
                MF_STRING
            },
            MENU_COPY,
            "Copy for Agent",
        );
        if !self.status.is_empty() {
            add(MF_STRING | MF_GRAYED, 0, &self.status);
        }
        unsafe {
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        }
        add(
            MF_STRING,
            MENU_SELECT_ELEMENT,
            if self.mode.is_none() {
                "Select Element\tCtrl+Shift+A"
            } else {
                "Cancel Selection"
            },
        );
        add(
            if self.mode.is_none() {
                MF_STRING
            } else {
                MF_STRING | MF_GRAYED
            },
            MENU_SELECT_AREA,
            "Select Area",
        );
        unsafe {
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        }
        add(MF_STRING, MENU_CHECK_UPDATES, "Check for Updates...");
        add(MF_STRING, MENU_QUIT, "Quit Anna");

        let mut pt = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pt) };
        unsafe {
            let _ = SetForegroundWindow(self.hwnd);
            let _ = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                Some(0),
                self.hwnd,
                None,
            );
            let _ = PostMessageW(Some(self.hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);
        }
    }

    fn resolve_source_window(&mut self) -> Option<HWND> {
        let self_pid = unsafe { GetCurrentProcessId() };
        let fg = unsafe { GetForegroundWindow() };
        if !fg.is_invalid() && window_process_id(fg) != self_pid {
            self.last_external_hwnd = Some(fg);
            return Some(fg);
        }
        let tracked = LAST_EXTERNAL.with(|e| *e.borrow()).or(self.last_external_hwnd);
        tracked.filter(|&h| !h.is_invalid() && unsafe { IsWindow(Some(h)) }.as_bool())
    }

    fn toggle_selection(&mut self, mode: SelectionMode) {
        if let Some(composer) = self.composer.as_ref() {
            composer.focus();
            return;
        }
        if self.mode.is_some() {
            self.cancel_selection(false);
            self.sync_review_window();
            return;
        }
        self.dismiss_undo();

        let source = self.resolve_source_window();
        let Some(source) = source else {
            self.status = "Open the site or application you want to review.".to_owned();
            self.sync_review_window();
            return;
        };

        // Bring the target window forward when selection is triggered from Anna's own Review window.
        let fg = unsafe { GetForegroundWindow() };
        if fg != source {
            unsafe {
                let _ = SetForegroundWindow(source);
            }
        }

        let id = Uuid::new_v4();
        self.request_id = Some(id);
        self.mode = Some(mode);
        self.status.clear();
        self.set_phase(SelectionPhase::Starting);

        let pid = window_process_id(source);
        let exe = process_exe_name(pid);

        if mode == SelectionMode::Element && is_chrome_exe(exe.as_deref()) {
            self.chrome_app_name = friendly_app_name(exe.as_deref());
            self.start_chrome_selection(id);
            self.sync_review_window();
            return;
        }

        if mode == SelectionMode::Region {
            self.region_app_name = friendly_app_name(exe.as_deref());
            match RegionPicker::start(self.hwnd, WM_REGION_DONE) {
                Ok(picker) => {
                    self.region_picker = Some(picker);
                    self.set_phase(SelectionPhase::Selecting);
                }
                Err(err) => self.selection_failed(id, err),
            }
            self.sync_review_window();
            return;
        }

        match NativePicker::start(source, self.hwnd, WM_PICKER_CLICK, WM_PICKER_CANCEL) {
            Ok(picker) => {
                self.picker = Some(picker);
                unsafe {
                    SetTimer(Some(self.hwnd), TIMER_HOVER, HOVER_INTERVAL_MS, None);
                }
                self.set_phase(SelectionPhase::Selecting);
            }
            Err(err) => self.selection_failed(id, err),
        }
        self.sync_review_window();
    }

    fn start_chrome_selection(&mut self, id: Uuid) {
        self.chrome_request = Some(id);
        self.chrome_peer = None;
        if let Err(err) = self.chrome.send("start", id) {
            self.selection_failed(id, err);
            return;
        }
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_CHROME_START, CHROME_START_TIMEOUT_MS, None);
        }
    }

    fn cancel_selection(&mut self, keep_browser_outline: bool) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_HOVER);
            let _ = KillTimer(Some(self.hwnd), TIMER_CHROME_START);
            let _ = KillTimer(Some(self.hwnd), TIMER_CHROME_SELECT);
        }
        if let Some(mut picker) = self.picker.take() {
            picker.stop();
        }
        self.region_picker = None;
        if let Some(chrome_id) = self.chrome_request.take()
            && !keep_browser_outline
        {
            let _ = self.chrome.send("stop", chrome_id);
        }
        self.chrome_peer = None;
        self.request_id = None;
        self.mode = None;
        self.set_phase(SelectionPhase::Idle);
    }

    fn selection_failed(&mut self, id: Uuid, message: String) {
        if self.request_id != Some(id) {
            return;
        }
        self.cancel_selection(false);
        self.status = message;
        self.sync_review_window();
    }

    fn handle_picker_click(&mut self, x: i32, y: i32) {
        let pt = POINT { x, y };
        let target = self.picker.as_ref().and_then(|p| p.element_at(pt));
        self.cancel_selection(false);
        let Some(target) = target else {
            self.status = "Selection cancelled or no element found.".to_owned();
            self.sync_review_window();
            return;
        };
        self.finish_native(target);
    }

    fn handle_region_done(&mut self) {
        let rect = RegionPicker::take_result();
        let app_name = self.region_app_name.clone();
        self.cancel_selection(false);
        let Some(rect) = rect else {
            self.status = "Selection cancelled.".to_owned();
            self.sync_review_window();
            return;
        };
        let target = NativeTarget {
            app: app_name,
            title: None,
            role: None,
            label: None,
            selected_text: None,
            context_note: Some("Manual area. No element metadata.".to_owned()),
            target: rect,
            context: rect,
            click: None,
        };
        self.finish_native(target);
    }

    fn finish_native(&mut self, target: NativeTarget) {
        let snapshot = match target.capture() {
            Ok(s) => s,
            Err(err) => {
                self.status = err;
                self.sync_review_window();
                return;
            }
        };

        let outline = TargetOutline::new().ok();
        if let Some(ref o) = outline {
            o.show(Some(target.target));
        }
        let anchor = POINT {
            x: target.target.right,
            y: (target.target.top + target.target.bottom) / 2,
        };
        self.open_comment(snapshot, anchor, outline, None);
    }

    fn open_comment(
        &mut self,
        snapshot: Snapshot,
        anchor: POINT,
        outline: Option<TargetOutline>,
        chrome_id: Option<Uuid>,
    ) {
        self.close_comment();
        match CommentPanel::show(anchor, self.hwnd, WM_COMMENT_SUBMIT) {
            Ok(panel) => {
                self.composer = Some(panel);
                self.pending_comment = Some(PendingComment {
                    snapshot,
                    outline,
                    chrome_id,
                });
            }
            Err(err) => {
                if let Some(id) = chrome_id {
                    let _ = self.chrome.send("stop", id);
                }
                self.status = err;
                self.sync_review_window();
            }
        }
    }

    fn handle_comment_submit(&mut self) {
        let Some(result) = CommentPanel::take_result() else {
            return;
        };
        let frame = self.composer.as_ref().and_then(|c| c.frame());
        let Some(pending) = self.pending_comment.take() else {
            self.close_comment();
            return;
        };

        let Some(text) = result else {
            if let Some(id) = pending.chrome_id {
                let _ = self.chrome.send("stop", id);
            }
            self.close_comment();
            return;
        };

        let note = Note::new(text, pending.snapshot.capture);
        let note_id = note.id;
        match self.store.add(note, &pending.snapshot.png, &self.notes) {
            Ok(updated) => {
                self.notes = updated;
                self.selected = Some(note_id);
                self.status.clear();
            }
            Err(err) => {
                self.status = format!("Could not save the note. {err}");
                if let Some(id) = pending.chrome_id {
                    let _ = self.chrome.send("stop", id);
                }
                self.close_comment();
                self.sync_review_window();
                return;
            }
        }

        if let Some(id) = pending.chrome_id {
            let _ = self.chrome.send("stop", id);
        }
        self.close_comment();
        if let Some(rect) = frame {
            self.show_undo(note_id, rect);
        }
        self.sync_review_window();
    }

    fn close_comment(&mut self) {
        self.composer = None;
        if let Some(pending) = self.pending_comment.take() {
            if let Some(id) = pending.chrome_id {
                let _ = self.chrome.send("stop", id);
            }
            drop(pending.outline);
        }
    }

    fn show_undo(&mut self, note_id: Uuid, near_frame: RECT) {
        self.dismiss_undo();
        if let Ok(panel) = NoteUndoPanel::show(self.notes.len(), near_frame, self.hwnd, WM_UNDO_CLICK)
        {
            self.undo_panel = Some(panel);
            self.undo_note_id = Some(note_id);
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_UNDO, UNDO_WINDOW_MS, None);
            }
        }
    }

    fn dismiss_undo(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_UNDO);
        }
        self.undo_panel = None;
        self.undo_note_id = None;
    }

    fn handle_undo(&mut self) {
        let Some(id) = self.undo_note_id else {
            return;
        };
        if self.delete_note(id) {
            self.dismiss_undo();
        }
    }

    fn delete_note(&mut self, id: Uuid) -> bool {
        let Some(index) = self.notes.iter().position(|n| n.id == id) else {
            return true;
        };
        match self.store.remove(id, &self.notes) {
            Ok(updated) => {
                self.notes = updated;
                if self.selected == Some(id) {
                    self.selected = if self.notes.is_empty() {
                        None
                    } else {
                        Some(self.notes[index.min(self.notes.len() - 1)].id)
                    };
                }
                self.sync_review_window();
                true
            }
            Err(err) => {
                self.status = format!("Could not save the draft. {err}");
                self.sync_review_window();
                false
            }
        }
    }

    fn edit_note(&mut self, id: Uuid, text: String) {
        let Some(pos) = self.notes.iter().position(|n| n.id == id) else {
            return;
        };
        let mut next = self.notes.clone();
        next[pos].text = text;
        match self.store.save_draft(&next) {
            Ok(()) => self.notes = next,
            Err(err) => {
                self.status = format!("Could not save the draft. {err}");
                self.sync_review_window();
            }
        }
    }

    fn new_session(&mut self) {
        if self.mode.is_some() {
            return;
        }
        let confirmed = self
            .review_window
            .as_ref()
            .is_some_and(ReviewWindow::confirm_new_session);
        if !confirmed {
            return;
        }
        match self.store.clear_draft() {
            Ok(()) => {
                self.notes.clear();
                self.selected = None;
                self.status = "New session started.".to_owned();
                self.dismiss_undo();
                self.close_comment();
                self.sync_review_window();
            }
            Err(err) => {
                self.status = format!("Could not clear the draft. {err}");
                self.sync_review_window();
            }
        }
    }

    fn copy_for_agent(&mut self, selection: Option<HashSet<Uuid>>) {
        let batch: Vec<Note> = match selection {
            Some(ids) => self
                .notes
                .iter()
                .filter(|n| ids.contains(&n.id))
                .cloned()
                .collect(),
            None => self.notes.clone(),
        };
        let mut raw_pngs = Vec::with_capacity(batch.len());
        for note in &batch {
            match fs::read(self.store.image_path(note.id)) {
                Ok(bytes) => raw_pngs.push(bytes),
                Err(err) => {
                    self.status = err.to_string();
                    self.sync_review_window();
                    return;
                }
            }
        }

        let items: Vec<ExportItem<'_>> = batch
            .iter()
            .zip(raw_pngs.iter())
            .map(|(note, png)| ExportItem { note, png })
            .collect();

        match self.store.export(&items) {
            Ok(id) => {
                let prompt = agent_prompt(&id);
                match copy_text_to_clipboard(self.hwnd, &prompt) {
                    Ok(()) => self.status = format!("Copied · anna get {id}"),
                    Err(err) => self.status = err,
                }
            }
            Err(err) => self.status = err.to_string(),
        }
        self.sync_review_window();
    }

    fn handle_review_actions(&mut self) {
        for action in ReviewWindow::take_actions() {
            match action {
                ReviewAction::SelectElement => self.toggle_selection(SelectionMode::Element),
                ReviewAction::SelectArea => self.toggle_selection(SelectionMode::Region),
                ReviewAction::NewSession => self.new_session(),
                ReviewAction::CopyForAgent(sel) => self.copy_for_agent(sel),
                ReviewAction::SelectNote(id) => {
                    self.selected = Some(id);
                    self.sync_review_window();
                }
                ReviewAction::EditComment(id, text) => self.edit_note(id, text),
                ReviewAction::DeleteNote(id) => {
                    self.delete_note(id);
                }
            }
        }
    }

    fn handle_update_check(&mut self) {
        let Some(event) = take_check_event() else {
            return;
        };

        let title = wide("Anna Update");
        match event.outcome {
            UpdateOutcome::Available(info) => {
                let msg = wide(&format!(
                    "Anna v{} is available (you have v{CURRENT_VERSION}).\n\nDownload and install now?",
                    info.version
                ));
                let choice = unsafe {
                    MessageBoxW(
                        Some(self.hwnd),
                        PCWSTR(msg.as_ptr()),
                        PCWSTR(title.as_ptr()),
                        MB_YESNO | MB_ICONINFORMATION,
                    )
                };
                if choice != IDYES {
                    return;
                }

                self.status = format!("Downloading Anna v{}...", info.version);
                self.sync_review_window();
                install_in_background(info, self.hwnd, WM_UPDATE_INSTALL);
            }
            UpdateOutcome::UpToDate if event.manual => {
                let msg = wide(&format!("Anna v{CURRENT_VERSION} is up to date."));
                unsafe {
                    MessageBoxW(
                        Some(self.hwnd),
                        PCWSTR(msg.as_ptr()),
                        PCWSTR(title.as_ptr()),
                        MB_OK | MB_ICONINFORMATION,
                    );
                }
            }
            UpdateOutcome::Error(err) if event.manual => {
                let msg = wide(&format!("Could not check for updates: {err}"));
                unsafe {
                    MessageBoxW(
                        Some(self.hwnd),
                        PCWSTR(msg.as_ptr()),
                        PCWSTR(title.as_ptr()),
                        MB_OK | MB_ICONERROR,
                    );
                }
            }
            UpdateOutcome::UpToDate | UpdateOutcome::Error(_) => {}
        }
    }

    fn handle_update_install(&mut self) {
        let Some(result) = take_install_result() else {
            return;
        };

        match result {
            Ok(()) => unsafe {
                let _ = DestroyWindow(self.hwnd);
            },
            Err(err) => {
                self.status = format!("Update failed: {err}");
                self.sync_review_window();
                let title = wide("Anna Update");
                let err_w = wide(&format!("Update failed: {err}"));
                unsafe {
                    MessageBoxW(
                        Some(self.hwnd),
                        PCWSTR(err_w.as_ptr()),
                        PCWSTR(title.as_ptr()),
                        MB_OK | MB_ICONERROR,
                    );
                }
            }
        }
    }

    fn handle_chrome_events(&mut self) {
        for event in self.chrome.drain_events() {
            match event {
                ChromeEvent::Disconnected { peer } => {
                    if self.chrome_peer == Some(peer)
                        && let Some(id) = self.chrome_request
                    {
                        self.selection_failed(
                            id,
                            "Chrome companion disconnected during selection.".to_owned(),
                        );
                    }
                }
                ChromeEvent::Message { peer, payload } => {
                    let Some(id) = self.chrome_request else {
                        continue;
                    };
                    let msg_id = payload
                        .get("id")
                        .and_then(|v| v.as_str())
                        .and_then(|s| Uuid::parse_str(s).ok());
                    if msg_id != Some(id)
                        || (self.chrome_peer.is_some() && self.chrome_peer != Some(peer))
                    {
                        continue;
                    }

                    if payload.get("ready").and_then(|v| v.as_bool()) == Some(true) {
                        self.chrome_peer = Some(peer);
                        self.set_phase(SelectionPhase::Selecting);
                        unsafe {
                            let _ = KillTimer(Some(self.hwnd), TIMER_CHROME_START);
                            SetTimer(
                                Some(self.hwnd),
                                TIMER_CHROME_SELECT,
                                CHROME_SELECT_TIMEOUT_MS,
                                None,
                            );
                        }
                    } else if let Some(err) = payload.get("error").and_then(|v| v.as_str()) {
                        self.selection_failed(
                            id,
                            err.chars().take(MAX_CHROME_ERROR_CHARS).collect(),
                        );
                    } else {
                        match BrowserCapture::decode(&payload, &self.chrome_app_name) {
                            Ok((snapshot, anchor)) => {
                                self.cancel_selection(true);
                                let pt = POINT {
                                    x: anchor.x.round() as i32,
                                    y: anchor.y.round() as i32,
                                };
                                self.open_comment(snapshot, pt, None, Some(id));
                            }
                            Err(err) => self.selection_failed(id, err.to_string()),
                        }
                    }
                }
            }
        }
    }
}

unsafe extern "system" fn main_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            if wparam.0 as i32 == HOTKEY_ID {
                with_app(|app| app.toggle_selection(SelectionMode::Element));
            }
            LRESULT(0)
        }
        WM_TRAY => {
            let event = (lparam.0 & 0xFFFF) as u32;
            if event == WM_RBUTTONUP || event == WM_LBUTTONUP {
                with_app(|app| app.show_tray_menu());
            } else if event == WM_LBUTTONDBLCLK {
                with_app(|app| app.show_review());
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            match wparam.0 & 0xFFFF {
                MENU_OPEN => with_app(|app| app.show_review()),
                MENU_COPY => with_app(|app| app.copy_for_agent(None)),
                MENU_SELECT_ELEMENT => {
                    with_app(|app| app.toggle_selection(SelectionMode::Element));
                }
                MENU_SELECT_AREA => with_app(|app| app.toggle_selection(SelectionMode::Region)),
                MENU_CHECK_UPDATES => check_in_background(hwnd, WM_UPDATE_CHECK, true),
                MENU_QUIT => unsafe {
                    let _ = DestroyWindow(hwnd);
                },
                _ => {}
            }
            LRESULT(0)
        }
        WM_TIMER => {
            match wparam.0 {
                TIMER_HOVER => with_app(|app| {
                    if let Some(picker) = app.picker.as_ref() {
                        picker.hover();
                    }
                }),
                TIMER_UNDO => with_app(|app| app.dismiss_undo()),
                TIMER_PRUNE => with_app(|app| {
                    if let Err(err) = app.store.prune_exports() {
                        app.status = format!("Could not remove expired exports. {err}");
                        app.sync_review_window();
                    }
                }),
                TIMER_CHROME_START => with_app(|app| {
                    if let Some(id) = app.chrome_request
                        && app.phase != SelectionPhase::Selecting
                    {
                        app.selection_failed(
                            id,
                            "Chrome did not start element selection. Check Anna's access to this tab."
                                .to_owned(),
                        );
                    }
                }),
                TIMER_CHROME_SELECT => with_app(|app| {
                    if let Some(id) = app.chrome_request {
                        app.selection_failed(id, "Chrome element selection timed out.".to_owned());
                    }
                }),
                _ => {}
            }
            LRESULT(0)
        }
        WM_PICKER_CLICK => {
            let x = wparam.0 as isize as i32;
            let y = lparam.0 as i32;
            with_app(|app| app.handle_picker_click(x, y));
            LRESULT(0)
        }
        WM_PICKER_CANCEL => {
            with_app(|app| {
                app.cancel_selection(false);
                app.status = "Selection cancelled.".to_owned();
                app.sync_review_window();
            });
            LRESULT(0)
        }
        WM_REGION_DONE => {
            with_app(|app| app.handle_region_done());
            LRESULT(0)
        }
        WM_COMMENT_SUBMIT => {
            with_app(|app| app.handle_comment_submit());
            LRESULT(0)
        }
        WM_UNDO_CLICK => {
            with_app(|app| app.handle_undo());
            LRESULT(0)
        }
        WM_REVIEW_ACTION => {
            with_app(|app| app.handle_review_actions());
            LRESULT(0)
        }
        WM_CHROME_EVENT => {
            with_app(|app| app.handle_chrome_events());
            LRESULT(0)
        }
        WM_SHOW_REVIEW => {
            with_app(|app| app.show_review());
            LRESULT(0)
        }
        WM_SELECT_ELEMENT => {
            with_app(|app| app.toggle_selection(SelectionMode::Element));
            LRESULT(0)
        }
        WM_UPDATE_CHECK => {
            with_app(|app| app.handle_update_check());
            LRESULT(0)
        }
        WM_UPDATE_INSTALL => {
            with_app(|app| app.handle_update_install());
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn add_tray_icon(hwnd: HWND, icon: Option<HICON>, phase: SelectionPhase) {
    let nid = make_nid(hwnd, icon, phase);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

fn update_tray_icon(hwnd: HWND, icon: Option<HICON>, phase: SelectionPhase) {
    let nid = make_nid(hwnd, icon, phase);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

fn remove_tray_icon(hwnd: HWND) {
    let nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    };
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

fn make_nid(hwnd: HWND, icon: Option<HICON>, phase: SelectionPhase) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_TIP | if icon.is_some() { NIF_ICON } else { Default::default() },
        uCallbackMessage: WM_TRAY,
        hIcon: icon.unwrap_or_default(),
        ..Default::default()
    };
    let tip = wide(phase.tooltip());
    let len = tip.len().min(nid.szTip.len() - 1);
    nid.szTip[..len].copy_from_slice(&tip[..len]);

    nid
}

fn create_tray_icon(phase: SelectionPhase) -> Option<HICON> {
    let icon_phase = match phase {
        SelectionPhase::Idle => IconPhase::Idle,
        SelectionPhase::Starting => IconPhase::Starting,
        SelectionPhase::Selecting => IconPhase::Selecting,
    };

    create_hicon(32, icon_phase)
}
