#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod capture;
#[cfg(windows)]
mod chrome_bridge;
#[cfg(windows)]
mod icon;
#[cfg(windows)]
mod panels;
#[cfg(windows)]
mod picker;
#[cfg(windows)]
mod review_window;
#[cfg(windows)]
mod theme;
#[cfg(any(windows, test))]
mod updater;
#[cfg(windows)]
mod win_util;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    };

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    let args: Vec<String> = std::env::args().collect();
    let select_element = args.iter().any(|arg| arg == "--select-element");
    let open_on_start = !args.iter().any(|arg| arg == "--background") && !select_element;
    let result = app::run(open_on_start, select_element);

    unsafe {
        CoUninitialize();
    }

    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Anna: {error}");

            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("Anna native Win32 client is built for Windows; macOS uses Anna.xcodeproj.");
    std::process::ExitCode::FAILURE
}
