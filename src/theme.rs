use windows::core::w;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_DWORD,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemeMode {
    Light,
    Dark,
}

impl ThemeMode {
    pub fn toggle(self) -> Self {
        match self {
            ThemeMode::Light => ThemeMode::Dark,
            ThemeMode::Dark => ThemeMode::Light,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ThemePalette {
    pub canvas_bg: D2D1_COLOR_F,
    pub toolbar_bg: D2D1_COLOR_F,
    pub toolbar_border: D2D1_COLOR_F,
    pub sidebar_bg: D2D1_COLOR_F,
    pub surface_bg: D2D1_COLOR_F,
    pub button_hover: D2D1_COLOR_F,
    pub button_active: D2D1_COLOR_F,
    pub text_primary: D2D1_COLOR_F,
    pub text_muted: D2D1_COLOR_F,
    pub accent: D2D1_COLOR_F,
    pub accent_text: D2D1_COLOR_F,
    pub page_shadow: D2D1_COLOR_F,
    pub danger: D2D1_COLOR_F,
}

const fn rgba(r: u8, g: u8, b: u8, a: u8) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: a as f32 / 255.0,
    }
}

pub const LIGHT_PALETTE: ThemePalette = ThemePalette {
    canvas_bg: rgba(235, 237, 240, 255),
    toolbar_bg: rgba(247, 248, 250, 255),
    toolbar_border: rgba(218, 221, 227, 255),
    sidebar_bg: rgba(242, 243, 246, 255),
    surface_bg: rgba(255, 255, 255, 255),
    button_hover: rgba(226, 229, 235, 255),
    button_active: rgba(0, 122, 255, 36),
    text_primary: rgba(28, 28, 30, 255),
    text_muted: rgba(110, 110, 118, 255),
    accent: rgba(0, 122, 255, 255),
    accent_text: rgba(255, 255, 255, 255),
    page_shadow: rgba(0, 0, 0, 28),
    danger: rgba(220, 38, 38, 255),
};

pub const DARK_PALETTE: ThemePalette = ThemePalette {
    canvas_bg: rgba(22, 22, 24, 255),
    toolbar_bg: rgba(34, 34, 38, 255),
    toolbar_border: rgba(54, 54, 60, 255),
    sidebar_bg: rgba(28, 28, 31, 255),
    surface_bg: rgba(42, 42, 47, 255),
    button_hover: rgba(58, 58, 65, 255),
    button_active: rgba(10, 132, 255, 64),
    text_primary: rgba(245, 245, 247, 255),
    text_muted: rgba(152, 152, 160, 255),
    accent: rgba(10, 132, 255, 255),
    accent_text: rgba(255, 255, 255, 255),
    page_shadow: rgba(0, 0, 0, 110),
    danger: rgba(239, 68, 68, 255),
};

impl ThemePalette {
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Light => LIGHT_PALETTE,
            ThemeMode::Dark => DARK_PALETTE,
        }
    }
}

pub fn d2d_to_colorref(c: D2D1_COLOR_F) -> u32 {
    let r = (c.r.clamp(0.0, 1.0) * 255.0).round() as u32;
    let g = (c.g.clamp(0.0, 1.0) * 255.0).round() as u32;
    let b = (c.b.clamp(0.0, 1.0) * 255.0).round() as u32;
    r | (g << 8) | (b << 16)
}

/// Reads Windows' AppsUseLightTheme registry key so the viewer matches the OS theme on startup.
pub fn detect_windows_theme() -> ThemeMode {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey, 0, KEY_READ, &mut hkey).is_ok() {
            let mut val: u32 = 1;
            let mut val_size: u32 = std::mem::size_of::<u32>() as u32;
            let mut reg_type = REG_DWORD;
            let ok = RegQueryValueExW(
                hkey,
                w!("AppsUseLightTheme"),
                None,
                Some(&mut reg_type),
                Some(&mut val as *mut u32 as *mut u8),
                Some(&mut val_size),
            )
            .is_ok();
            let _ = RegCloseKey(hkey);
            if ok && val == 0 {
                return ThemeMode::Dark;
            }
        }
    }
    ThemeMode::Light
}
