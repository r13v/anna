use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW,
};
use windows::Win32::UI::Controls::{
    LVM_SETBKCOLOR, LVM_SETTEXTBKCOLOR, LVM_SETTEXTCOLOR, SetWindowTheme,
};
use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
use windows::core::PCWSTR;

use crate::win_util::wide;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemePalette {
    pub dark: bool,
    pub bg: COLORREF,
    pub surface: COLORREF,
    pub text: COLORREF,
    pub preview_bg: COLORREF,
}

impl ThemePalette {
    pub fn current() -> Self {
        if is_dark_mode() {
            Self::dark()
        } else {
            Self::light()
        }
    }

    pub fn light() -> Self {
        Self {
            dark: false,
            bg: COLORREF(0x00F9_F9F9),
            surface: COLORREF(0x00FF_FFFF),
            text: COLORREF(0x001A_1A1A),
            preview_bg: COLORREF(0x001E_1C1C),
        }
    }

    pub fn dark() -> Self {
        Self {
            dark: true,
            bg: COLORREF(0x0020_2020),
            surface: COLORREF(0x002B_2B2B),
            text: COLORREF(0x00F3_F3F3),
            preview_bg: COLORREF(0x0014_1414),
        }
    }
}

/// Reads Windows' `AppsUseLightTheme` preference (0 = dark mode).
pub fn is_dark_mode() -> bool {
    let subkey = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let value_name = wide("AppsUseLightTheme");
    let mut data: u32 = 1;
    let mut data_size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(value_name.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut _),
            Some(&mut data_size),
        )
    };

    status.is_ok() && data == 0
}

pub fn apply_window_dark_mode(hwnd: HWND, dark: bool) {
    let enabled: i32 = i32::from(dark);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &enabled as *const i32 as *const _,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

pub fn apply_control_theme(hwnd: HWND, dark: bool) {
    let theme = if dark {
        wide("DarkMode_Explorer")
    } else {
        wide("Explorer")
    };
    unsafe {
        let _ = SetWindowTheme(hwnd, PCWSTR(theme.as_ptr()), PCWSTR::null());
    }
}

pub fn apply_listview_theme(hwnd: HWND, palette: ThemePalette) {
    apply_control_theme(hwnd, palette.dark);
    unsafe {
        SendMessageW(hwnd, LVM_SETBKCOLOR, Some(WPARAM(0)), Some(LPARAM(palette.surface.0 as isize)));
        SendMessageW(
            hwnd,
            LVM_SETTEXTBKCOLOR,
            Some(WPARAM(0)),
            Some(LPARAM(palette.surface.0 as isize)),
        );
        SendMessageW(hwnd, LVM_SETTEXTCOLOR, Some(WPARAM(0)), Some(LPARAM(palette.text.0 as isize)));
    }
}
