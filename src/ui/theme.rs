use super::*;
use crate::settings::Theme;
use windows::Win32::{
    Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
    System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
    UI::Controls::SetWindowTheme,
};

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub surface: u32,
    pub canvas: u32,
    pub border: u32,
    pub ink: u32,
    pub muted: u32,
    pub tint: u32,
    pub accent: u32,
    pub hover: u32,
    pub selected: u32,
    pub disabled: u32,
}

impl Palette {
    pub const LIGHT: Self = Self {
        dark: false,
        surface: WHITE,
        canvas: 0xf1f4f8,
        border: 0xdde3ec,
        ink: INK,
        muted: 0x606c80,
        tint: 0xffedea,
        accent: ACCENT,
        hover: 0xf1f4f8,
        selected: 0xe5eaf2,
        disabled: 0x9ca7b7,
    };

    pub const DARK: Self = Self {
        dark: true,
        surface: 0x22262d,
        canvas: 0x171a20,
        border: 0x404751,
        ink: 0xf0f2f5,
        muted: 0xaeb7c5,
        tint: 0x482d30,
        accent: 0xff786e,
        hover: 0x30363f,
        selected: 0x414957,
        disabled: 0x808b9c,
    };

    pub fn resolve(theme: Theme) -> Self {
        match theme {
            Theme::System if system_dark() => Self::DARK,
            Theme::Dark => Self::DARK,
            _ => Self::LIGHT,
        }
    }
}

fn system_dark() -> bool {
    let mut light = 1u32;
    let mut bytes = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&mut bytes),
        )
    };
    status == ERROR_SUCCESS && bytes == 4 && light == 0
}

pub fn theme_title(hwnd: HWND, dark: bool) {
    let enabled = i32::from(dark);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const enabled).cast(),
            size_of::<i32>() as u32,
        );
    }
}

pub fn theme_control(hwnd: HWND, dark: bool) {
    let style = if dark {
        w!("DarkMode_Explorer")
    } else {
        w!("Explorer")
    };
    unsafe {
        let _ = SetWindowTheme(hwnd, style, PCWSTR::null());
    }
}
