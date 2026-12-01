use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread;

use anna_core::{ChromeCommand, ChromeWire};
use serde_json::Value;
use uuid::Uuid;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, GetLastError, HANDLE, HLOCAL, HWND,
    LPARAM, LocalFree, WPARAM,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, OpenProcessToken,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{PCWSTR, PWSTR};

use crate::win_util::wide;

const MAX_PEERS: usize = 16;

#[derive(Debug)]
pub enum ChromeEvent {
    Message { peer: Uuid, payload: Value },
    Disconnected { peer: Uuid },
}

struct PipeHandle(HANDLE);
unsafe impl Send for PipeHandle {}
unsafe impl Sync for PipeHandle {}

impl Drop for PipeHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CancelIoEx(self.0, None);
            let _ = DisconnectNamedPipe(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

#[derive(Clone, Copy)]
struct SendHwnd(HWND);
unsafe impl Send for SendHwnd {}
unsafe impl Sync for SendHwnd {}

pub struct ChromeBridge {
    peers: Arc<Mutex<HashMap<Uuid, Arc<PipeHandle>>>>,
    events: Arc<Mutex<Vec<ChromeEvent>>>,
}

impl ChromeBridge {
    pub fn start(notify_hwnd: HWND, notify_msg: u32) -> Self {
        let peers = Arc::new(Mutex::new(HashMap::new()));
        let events = Arc::new(Mutex::new(Vec::new()));

        let pipe_name = ChromeWire::windows_pipe_name();
        let peers_bg = Arc::clone(&peers);
        let events_bg = Arc::clone(&events);
        let hwnd = SendHwnd(notify_hwnd);

        thread::spawn(move || {
            accept_loop(&pipe_name, peers_bg, events_bg, hwnd, notify_msg);
        });

        Self { peers, events }
    }

    pub fn drain_events(&self) -> Vec<ChromeEvent> {
        let mut guard = self.events.lock().unwrap();

        std::mem::take(&mut *guard)
    }

    pub fn send(&self, kind: &str, id: Uuid) -> Result<(), String> {
        let handles: Vec<(Uuid, Arc<PipeHandle>)> = {
            let guard = self.peers.lock().unwrap();
            if guard.is_empty() {
                return Err(
                    "Chrome companion is disconnected. Load or reload Anna in chrome://extensions."
                        .to_owned(),
                );
            }
            guard.iter().map(|(&k, v)| (k, Arc::clone(v))).collect()
        };

        let command = ChromeCommand {
            kind: kind.to_owned(),
            id,
        };
        let payload = serde_json::to_vec(&command).map_err(|e| e.to_string())?;
        let framed = ChromeWire::frame(&payload).map_err(|e| e.to_string())?;

        for (peer, handle) in handles {
            if write_all_overlapped(handle.0, &framed).is_err() {
                self.peers.lock().unwrap().remove(&peer);
            }
        }

        Ok(())
    }
}

struct UserOnlySecurityDescriptor(PSECURITY_DESCRIPTOR);

impl Drop for UserOnlySecurityDescriptor {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            unsafe {
                let _ = LocalFree(Some(HLOCAL(self.0.0)));
            }
        }
    }
}

impl UserOnlySecurityDescriptor {
    fn for_current_user() -> Option<Self> {
        let mut token = HANDLE::default();
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.ok()?;

        let mut needed = 0u32;
        let _ = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut needed) };
        if needed == 0 {
            unsafe {
                let _ = CloseHandle(token);
            }

            return None;
        }

        let mut buffer = vec![0usize; (needed as usize).div_ceil(std::mem::size_of::<usize>())];
        let info_ok = unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                Some(buffer.as_mut_ptr() as *mut _),
                needed,
                &mut needed,
            )
        };
        unsafe {
            let _ = CloseHandle(token);
        }
        info_ok.ok()?;

        let token_user = unsafe { &*(buffer.as_ptr() as *const TOKEN_USER) };
        let mut sid_ptr = PWSTR::null();
        unsafe { ConvertSidToStringSidW(token_user.User.Sid, &mut sid_ptr) }.ok()?;
        let sid_string = unsafe { sid_ptr.to_string() }.ok();
        unsafe {
            let _ = LocalFree(Some(HLOCAL(sid_ptr.0 as *mut _)));
        }
        let sid = sid_string?;

        // Protected DACL granting GENERIC_ALL strictly to the current user SID.
        let sddl = wide(&format!("D:P(A;;GA;;;{sid})"));
        let mut sd = PSECURITY_DESCRIPTOR::default();
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(sddl.as_ptr()),
                SDDL_REVISION_1,
                &mut sd,
                None,
            )
        }
        .ok()?;

        Some(Self(sd))
    }

    fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0.0,
            bInheritHandle: false.into(),
        }
    }
}

fn accept_loop(
    pipe_name: &str,
    peers: Arc<Mutex<HashMap<Uuid, Arc<PipeHandle>>>>,
    events: Arc<Mutex<Vec<ChromeEvent>>>,
    notify_hwnd: SendHwnd,
    notify_msg: u32,
) {
    let Some(user_sd) = UserOnlySecurityDescriptor::for_current_user() else {
        return;
    };
    let sa = user_sd.attributes();
    let wide_name = wide(pipe_name);
    let mut first_instance = true;
    loop {
        let open_mode = if first_instance {
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED
        };
        let pipe = unsafe {
            CreateNamedPipeW(
                PCWSTR(wide_name.as_ptr()),
                open_mode,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                64 * 1024,
                64 * 1024,
                0,
                Some(&sa),
            )
        };
        if pipe.is_invalid() {
            thread::sleep(std::time::Duration::from_millis(500));
            continue;
        }
        first_instance = false;

        let handle = Arc::new(PipeHandle(pipe));
        if !connect_overlapped(handle.0) {
            continue;
        }

        let peer = Uuid::new_v4();
        {
            let mut guard = peers.lock().unwrap();
            if guard.len() >= MAX_PEERS {
                continue;
            }
            guard.insert(peer, Arc::clone(&handle));
        }

        let peers_reader = Arc::clone(&peers);
        let events_reader = Arc::clone(&events);
        thread::spawn(move || {
            peer_read_loop(peer, handle, peers_reader, events_reader, notify_hwnd, notify_msg);
        });
    }
}

fn connect_overlapped(handle: HANDLE) -> bool {
    let Ok(event) = (unsafe { CreateEventW(None, true, false, None) }) else {
        return false;
    };
    let mut overlapped = OVERLAPPED {
        hEvent: event,
        ..Default::default()
    };
    let connected = match unsafe { ConnectNamedPipe(handle, Some(&mut overlapped)) } {
        Ok(()) => true,
        Err(err) if err.code() == ERROR_PIPE_CONNECTED.to_hresult() => true,
        Err(err) if err.code() == ERROR_IO_PENDING.to_hresult() => {
            let mut transferred = 0u32;
            unsafe { GetOverlappedResult(handle, &overlapped, &mut transferred, true) }.is_ok()
        }
        Err(_) => false,
    };
    unsafe {
        let _ = CloseHandle(event);
    }

    connected
}

fn peer_read_loop(
    peer: Uuid,
    handle: Arc<PipeHandle>,
    peers: Arc<Mutex<HashMap<Uuid, Arc<PipeHandle>>>>,
    events: Arc<Mutex<Vec<ChromeEvent>>>,
    notify_hwnd: SendHwnd,
    notify_msg: u32,
) {
    loop {
        let mut header = [0u8; 4];
        if read_exact_overlapped(handle.0, &mut header).is_err() {
            break;
        }
        let Some(length) = ChromeWire::decode_length(header) else {
            break;
        };
        let mut body = vec![0u8; length];
        if read_exact_overlapped(handle.0, &mut body).is_err() {
            break;
        }
        let Ok(payload) = serde_json::from_slice::<Value>(&body) else {
            break;
        };

        events
            .lock()
            .unwrap()
            .push(ChromeEvent::Message { peer, payload });
        unsafe {
            let _ = PostMessageW(Some(notify_hwnd.0), notify_msg, WPARAM(0), LPARAM(0));
        }
    }

    peers.lock().unwrap().remove(&peer);
    events
        .lock()
        .unwrap()
        .push(ChromeEvent::Disconnected { peer });
    unsafe {
        let _ = PostMessageW(Some(notify_hwnd.0), notify_msg, WPARAM(0), LPARAM(0));
    }
}

fn read_exact_overlapped(handle: HANDLE, mut buf: &mut [u8]) -> Result<(), ()> {
    let event = unsafe { CreateEventW(None, true, false, None) }.map_err(|_| ())?;
    while !buf.is_empty() {
        let mut overlapped = OVERLAPPED {
            hEvent: event,
            ..Default::default()
        };
        let mut read = 0u32;
        let res = unsafe { ReadFile(handle, Some(buf), Some(&mut read), Some(&mut overlapped)) };
        if res.is_err() {
            if unsafe { GetLastError() } != ERROR_IO_PENDING {
                let _ = unsafe { CloseHandle(event) };

                return Err(());
            }
            if unsafe { GetOverlappedResult(handle, &overlapped, &mut read, true) }.is_err() {
                let _ = unsafe { CloseHandle(event) };

                return Err(());
            }
        }
        if read == 0 {
            let _ = unsafe { CloseHandle(event) };

            return Err(());
        }
        buf = &mut buf[read as usize..];
    }
    let _ = unsafe { CloseHandle(event) };

    Ok(())
}

fn write_all_overlapped(handle: HANDLE, mut buf: &[u8]) -> Result<(), ()> {
    let event = unsafe { CreateEventW(None, true, false, None) }.map_err(|_| ())?;
    while !buf.is_empty() {
        let mut overlapped = OVERLAPPED {
            hEvent: event,
            ..Default::default()
        };
        let mut written = 0u32;
        let res = unsafe { WriteFile(handle, Some(buf), Some(&mut written), Some(&mut overlapped)) };
        if res.is_err() {
            if unsafe { GetLastError() } != ERROR_IO_PENDING {
                let _ = unsafe { CloseHandle(event) };

                return Err(());
            }
            if unsafe { GetOverlappedResult(handle, &overlapped, &mut written, true) }.is_err() {
                let _ = unsafe { CloseHandle(event) };

                return Err(());
            }
        }
        if written == 0 {
            let _ = unsafe { CloseHandle(event) };

            return Err(());
        }
        buf = &buf[written as usize..];
    }
    let _ = unsafe { CloseHandle(event) };

    Ok(())
}
