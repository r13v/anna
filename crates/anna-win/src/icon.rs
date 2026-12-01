use windows::Win32::Foundation::HINSTANCE;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{HICON, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW};
use windows::core::PCWSTR;

const ICON_ID_DEFAULT: usize = 1;
const ICON_ID_STARTING: usize = 2;
const ICON_ID_SELECTING: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconPhase {
    App,
    Idle,
    Starting,
    Selecting,
}

/// Loads one of the pre-rendered Focus A `.ico` resources embedded by `anna.rc`.
pub fn create_hicon(size: i32, phase: IconPhase) -> Option<HICON> {
    let resource_id = match phase {
        IconPhase::App | IconPhase::Idle => ICON_ID_DEFAULT,
        IconPhase::Starting => ICON_ID_STARTING,
        IconPhase::Selecting => ICON_ID_SELECTING,
    };

    let hinstance: HINSTANCE = unsafe { GetModuleHandleW(None) }.ok()?.into();
    let handle = unsafe {
        LoadImageW(
            Some(hinstance),
            PCWSTR(resource_id as *const u16),
            IMAGE_ICON,
            size,
            size,
            LR_DEFAULTCOLOR,
        )
    }
    .ok()?;

    Some(HICON(handle.0))
}
