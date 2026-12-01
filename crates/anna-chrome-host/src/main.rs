#[cfg(windows)]
mod win {
    use std::io::{self, Read, Write};
    use std::os::windows::ffi::OsStrExt;
    use std::process::ExitCode;
    use std::sync::Arc;
    use std::thread;

    use anna_core::ChromeWire;
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE, OPEN_EXISTING, ReadFile, WriteFile,
    };
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows::Win32::System::Threading::CreateEventW;
    use windows::core::PCWSTR;

    struct PipeHandle(HANDLE);
    unsafe impl Send for PipeHandle {}
    unsafe impl Sync for PipeHandle {}

    impl Drop for PipeHandle {
        fn drop(&mut self) {
            unsafe {
                let _ = CancelIoEx(self.0, None);
                let _ = CloseHandle(self.0);
            }
        }
    }

    fn open_pipe(name: &str) -> Result<Arc<PipeHandle>, String> {
        let wide: Vec<u16> = std::ffi::OsStr::new(name)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let handle = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                None,
            )
        }
        .map_err(|_| "Open Anna and try again.".to_owned())?;

        Ok(Arc::new(PipeHandle(handle)))
    }

    fn overlapped_write_all(handle: HANDLE, mut buf: &[u8]) -> Result<(), ()> {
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

    fn overlapped_read(handle: HANDLE, buf: &mut [u8]) -> Result<usize, ()> {
        let event = unsafe { CreateEventW(None, true, false, None) }.map_err(|_| ())?;
        let mut overlapped = OVERLAPPED {
            hEvent: event,
            ..Default::default()
        };
        let mut count = 0u32;
        let res = unsafe { ReadFile(handle, Some(buf), Some(&mut count), Some(&mut overlapped)) };
        if res.is_err() {
            if unsafe { GetLastError() } != ERROR_IO_PENDING {
                let _ = unsafe { CloseHandle(event) };

                return Err(());
            }
            if unsafe { GetOverlappedResult(handle, &overlapped, &mut count, true) }.is_err() {
                let _ = unsafe { CloseHandle(event) };

                return Err(());
            }
        }
        let _ = unsafe { CloseHandle(event) };

        Ok(count as usize)
    }

    pub fn run() -> ExitCode {
        let pipe_name = ChromeWire::windows_pipe_name();
        let pipe = match open_pipe(&pipe_name) {
            Ok(h) => h,
            Err(message) => {
                let _ = writeln!(io::stderr(), "Anna Chrome host: {message}");

                return ExitCode::FAILURE;
            }
        };

        let tx_pipe = Arc::clone(&pipe);
        thread::spawn(move || {
            let mut stdin = io::stdin().lock();
            let mut buf = [0u8; 32 * 1024];
            loop {
                match stdin.read(&mut buf) {
                    Ok(0) => std::process::exit(0),
                    Ok(count) => {
                        if overlapped_write_all(tx_pipe.0, &buf[..count]).is_err() {
                            std::process::exit(1);
                        }
                    }
                    Err(_) => std::process::exit(1),
                }
            }
        });

        let mut stdout = io::stdout().lock();
        let mut buf = [0u8; 32 * 1024];
        loop {
            let Ok(count) = overlapped_read(pipe.0, &mut buf) else {
                return ExitCode::SUCCESS;
            };
            if count == 0 {
                return ExitCode::SUCCESS;
            }
            if stdout.write_all(&buf[..count]).is_err() || stdout.flush().is_err() {
                return ExitCode::FAILURE;
            }
        }
    }
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    win::run()
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("anna-chrome-host Rust binary is built for Windows; macOS uses ChromeHost/main.swift.");

    std::process::ExitCode::FAILURE
}
