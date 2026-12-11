use std::{os::windows::ffi::OsStrExt, path::Path};
use windows::{
    Win32::{
        Foundation::{
            ERROR_FILE_NOT_FOUND, ERROR_FILENAME_EXCED_RANGE, ERROR_INVALID_PARAMETER,
            ERROR_MORE_DATA, ERROR_NOT_ENOUGH_MEMORY, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS,
            ERROR_UNSUPPORTED_TYPE, WIN32_ERROR,
        },
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_BINARY,
            REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS, REG_SZ, REG_VALUE_TYPE, RRF_NOEXPAND,
            RRF_RT_ANY, RRF_RT_REG_BINARY, RegCreateKeyExW, RegDeleteValueW, RegGetValueW,
            RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
        },
    },
    core::{Owned, PCWSTR, Result, w},
};

use crate::{
    editor::{TOOLS, Tool},
    shortcut::Hotkey,
};

const PREFERENCES_KEY: PCWSTR = w!(r"Software\RCapture");
const PREFERENCES_VALUE: PCWSTR = w!("Preferences");
const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_VALUE: PCWSTR = w!("RCapture");
const LEGACY_PREFERENCES_SIZE: usize = 9;
const PREFERENCES_SIZE: usize = 19;
const HIDE_TRAY: u8 = 1;
const SKIP_EDITOR: u8 = 2;
const SHOW_PREVIEW: u8 = 4;
const LIGHT_THEME: u8 = 8;
const DARK_THEME: u8 = 16;
const RGB_MAX: u32 = 0xffffff;
const RUN_COMMAND_LIMIT: usize = 260;
const DEFAULT_PREVIEW_MS: u32 = 4_000;
pub const MAX_PREVIEW_MS: u32 = 2_147_483_647;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    English,
    Korean,
}

impl Language {
    pub fn t(self, en: &'static str, ko: &'static str) -> &'static str {
        match self {
            Self::English => en,
            Self::Korean => ko,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AfterCapture {
    Editor,
    Preview,
    Clipboard,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub lang: Language,
    pub hotkey: Hotkey,
    pub startup: bool,
    pub show_tray: bool,
    pub after_capture: AfterCapture,
    pub default_tool: Tool,
    pub custom_color: Option<u32>,
    pub theme: Theme,
    pub preview_ms: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            lang: Language::default(),
            hotkey: Hotkey::default(),
            startup: false,
            show_tray: true,
            after_capture: AfterCapture::Preview,
            default_tool: Tool::default(),
            custom_color: None,
            theme: Theme::default(),
            preview_ms: DEFAULT_PREVIEW_MS,
        }
    }
}

impl Settings {
    pub fn load() -> Result<Self> {
        Self::load_from(PREFERENCES_KEY, RUN_KEY)
    }

    pub fn save(self, previous: Self) -> Result<()> {
        self.save_to(previous, PREFERENCES_KEY, RUN_KEY)
    }

    fn load_from(preferences_key: PCWSTR, run_key: PCWSTR) -> Result<Self> {
        let mut data = [0u8; PREFERENCES_SIZE];
        let mut size = data.len() as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                preferences_key,
                PREFERENCES_VALUE,
                RRF_RT_REG_BINARY,
                None,
                Some(data.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        let mut settings = match status {
            ERROR_SUCCESS => Self::decode_preferences(&data[..size as usize]),
            ERROR_FILE_NOT_FOUND
            | ERROR_PATH_NOT_FOUND
            | ERROR_MORE_DATA
            | ERROR_UNSUPPORTED_TYPE => Self::default(),
            error => return Err(error.into()),
        };

        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                run_key,
                RUN_VALUE,
                RRF_RT_ANY | RRF_NOEXPAND,
                None,
                None,
                Some(&mut size),
            )
        };
        if !missing(status) {
            status.ok()?;
            settings.startup = true;
        }
        Ok(settings)
    }

    fn save_to(self, previous: Self, preferences_key: PCWSTR, run_key: PCWSTR) -> Result<()> {
        if self.custom_color.is_some_and(|rgb| rgb > RGB_MAX)
            || !(1..=MAX_PREVIEW_MS).contains(&self.preview_ms)
        {
            return Err(ERROR_INVALID_PARAMETER.into());
        }
        let startup_changed = self.startup != previous.startup;
        let data = self.encode_preferences();
        if data == previous.encode_preferences() {
            if startup_changed {
                set_startup(run_key, self.startup)?;
            }
            return Ok(());
        }
        if !self.hotkey.valid() {
            return Err(ERROR_INVALID_PARAMETER.into());
        }

        let key = create_key(preferences_key, KEY_QUERY_VALUE | KEY_SET_VALUE)?;
        let original = if startup_changed {
            read_preferences(*key)?
        } else {
            None
        };
        unsafe {
            RegSetValueExW(*key, PREFERENCES_VALUE, None, REG_BINARY, Some(&data)).ok()?;
        }
        if startup_changed && let Err(error) = set_startup(run_key, self.startup) {
            match original {
                Some((kind, data)) => unsafe {
                    RegSetValueExW(*key, PREFERENCES_VALUE, None, kind, Some(&data)).ok()?
                },
                None => delete_value(*key, PREFERENCES_VALUE)?,
            }
            return Err(error);
        }
        Ok(())
    }

    fn encode_preferences(self) -> [u8; PREFERENCES_SIZE] {
        let mut data = [0; PREFERENCES_SIZE];
        data[0] = u8::from(self.lang == Language::Korean);
        data[1..5].copy_from_slice(&self.hotkey.modifiers.to_le_bytes());
        data[5..9].copy_from_slice(&self.hotkey.key.to_le_bytes());
        if !self.show_tray {
            data[9] |= HIDE_TRAY;
        }
        // Older releases see Preview as Clipboard.
        data[9] |= match self.after_capture {
            AfterCapture::Editor => 0,
            AfterCapture::Preview => SKIP_EDITOR | SHOW_PREVIEW,
            AfterCapture::Clipboard => SKIP_EDITOR,
        };
        data[9] |= match self.theme {
            Theme::System => 0,
            Theme::Light => LIGHT_THEME,
            Theme::Dark => DARK_THEME,
        };
        // Shortcut bytes are persisted as tool IDs.
        data[10] = TOOLS
            .iter()
            .find_map(|&(tool, key, ..)| (tool == self.default_tool).then_some(key))
            .unwrap_or_default();
        data[11..15].copy_from_slice(&self.custom_color.unwrap_or(u32::MAX).to_le_bytes());
        data[15..19].copy_from_slice(&self.preview_ms.to_le_bytes());
        data
    }

    fn decode_preferences(data: &[u8]) -> Self {
        if data.len() < LEGACY_PREFERENCES_SIZE {
            return Self::default();
        }
        let hotkey = Hotkey {
            modifiers: u32::from_le_bytes(data[1..5].try_into().unwrap()),
            key: u32::from_le_bytes(data[5..9].try_into().unwrap()),
        };
        let flags = data.get(9).copied().unwrap_or_default();
        let shortcut = data.get(10).copied().unwrap_or_default();
        let default_tool = TOOLS
            .iter()
            .find_map(|&(tool, key, ..)| (key == shortcut).then_some(tool))
            .unwrap_or_default();
        let custom_color = data
            .get(11..15)
            .map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap()))
            .filter(|&rgb| rgb <= RGB_MAX);
        let preview_ms = data
            .get(15..19)
            .map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap()))
            .filter(|ms| (1..=MAX_PREVIEW_MS).contains(ms))
            .unwrap_or(DEFAULT_PREVIEW_MS);
        Self {
            lang: if data[0] == 1 {
                Language::Korean
            } else {
                Language::English
            },
            hotkey: if hotkey.valid() {
                hotkey
            } else {
                Hotkey::default()
            },
            startup: false,
            show_tray: flags & HIDE_TRAY == 0,
            after_capture: if flags & SKIP_EDITOR == 0 {
                AfterCapture::Editor
            } else if flags & SHOW_PREVIEW != 0 {
                AfterCapture::Preview
            } else {
                AfterCapture::Clipboard
            },
            default_tool,
            custom_color,
            theme: match flags & (LIGHT_THEME | DARK_THEME) {
                LIGHT_THEME => Theme::Light,
                DARK_THEME => Theme::Dark,
                _ => Theme::System,
            },
            preview_ms,
        }
    }
}

fn missing(status: WIN32_ERROR) -> bool {
    matches!(status, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND)
}

fn create_key(path: PCWSTR, access: REG_SAM_FLAGS) -> Result<Owned<HKEY>> {
    let mut key = HKEY::default();
    unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            path,
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            access,
            None,
            &mut key,
            None,
        )
        .ok()?;
        Ok(Owned::new(key))
    }
}

fn read_preferences(key: HKEY) -> Result<Option<(REG_VALUE_TYPE, Vec<u8>)>> {
    let mut size = 0;
    let status =
        unsafe { RegQueryValueExW(key, PREFERENCES_VALUE, None, None, None, Some(&mut size)) };
    if missing(status) {
        return Ok(None);
    }
    status.ok()?;

    let mut kind = REG_VALUE_TYPE::default();
    let mut data = Vec::new();
    data.try_reserve_exact(size as usize)
        .map_err(|_| ERROR_NOT_ENOUGH_MEMORY)?;
    data.resize(size as usize, 0);
    let status = unsafe {
        RegQueryValueExW(
            key,
            PREFERENCES_VALUE,
            None,
            Some(&mut kind),
            Some(data.as_mut_ptr()),
            Some(&mut size),
        )
    };
    if missing(status) {
        return Ok(None);
    }
    status.ok()?;
    data.truncate(size as usize);
    Ok(Some((kind, data)))
}

fn delete_value(key: HKEY, name: PCWSTR) -> Result<()> {
    let status = unsafe { RegDeleteValueW(key, name) };
    if missing(status) { Ok(()) } else { status.ok() }
}

fn set_startup(path: PCWSTR, enabled: bool) -> Result<()> {
    if enabled {
        let command = startup_command(&std::env::current_exe()?)?;
        let key = create_key(path, KEY_SET_VALUE)?;
        return unsafe { RegSetValueExW(*key, RUN_VALUE, None, REG_SZ, Some(&command)).ok() };
    }

    let mut key = HKEY::default();
    let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path, None, KEY_SET_VALUE, &mut key) };
    if missing(status) {
        return Ok(());
    }
    status.ok()?;
    let key = unsafe { Owned::new(key) };
    delete_value(*key, RUN_VALUE)
}

fn startup_command(exe: &Path) -> Result<Vec<u8>> {
    let mut command = Vec::from([u16::from(b'"')]);
    command.extend(exe.as_os_str().encode_wide());
    command.extend("\" --tray".encode_utf16());
    if command.len() > RUN_COMMAND_LIMIT {
        return Err(ERROR_FILENAME_EXCED_RANGE.into());
    }
    command.push(0);
    Ok(command.into_iter().flat_map(u16::to_le_bytes).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    use windows::{Win32::System::Registry::RegDeleteTreeW, core::HSTRING};

    #[test]
    fn after_capture_modes_round_trip_independently_of_tray_visibility() {
        assert_eq!(
            Settings::decode_preferences(&[]).after_capture,
            AfterCapture::Preview
        );
        for show_tray in [false, true] {
            for (after_capture, flags) in [
                (AfterCapture::Editor, 0),
                (AfterCapture::Preview, SKIP_EDITOR | SHOW_PREVIEW),
                (AfterCapture::Clipboard, SKIP_EDITOR),
            ] {
                let settings = Settings {
                    show_tray,
                    after_capture,
                    ..Settings::default()
                };
                let data = settings.encode_preferences();
                assert_eq!(data[9], u8::from(!show_tray) | flags);
                assert_eq!(Settings::decode_preferences(&data), settings);
            }
        }
    }

    #[test]
    fn editor_preferences_round_trip() {
        for (default_tool, shortcut, ..) in TOOLS {
            for custom_color in [None, Some(0), Some(0x123456), Some(RGB_MAX)] {
                let settings = Settings {
                    default_tool,
                    custom_color,
                    ..Settings::default()
                };
                let data = settings.encode_preferences();
                assert_eq!(data[10], shortcut);
                assert_eq!(Settings::decode_preferences(&data), settings);
            }
        }
    }

    #[test]
    fn legacy_preferences_keep_existing_values() {
        let mut data = [1, 2, 0, 0, 0, b'K', 0, 0, 0, 0, b'Q', 0x56, 0x34, 0x12, 0];
        let settings = Settings {
            lang: Language::Korean,
            hotkey: Hotkey {
                modifiers: 2,
                key: u32::from(b'K'),
            },
            after_capture: AfterCapture::Editor,
            ..Settings::default()
        };
        assert_eq!(Settings::decode_preferences(&data[..9]), settings);
        for (after_capture, flags) in [(AfterCapture::Editor, 0), (AfterCapture::Clipboard, 2)] {
            data[9] = HIDE_TRAY | flags;
            let settings = Settings {
                show_tray: false,
                after_capture,
                ..settings
            };
            assert_eq!(Settings::decode_preferences(&data[..10]), settings);
            assert_eq!(
                Settings::decode_preferences(&data),
                Settings {
                    default_tool: Tool::Arrow,
                    custom_color: Some(0x123456),
                    ..settings
                }
            );
        }
        data[9] = HIDE_TRAY | SKIP_EDITOR | SHOW_PREVIEW;
        assert_eq!(
            Settings::decode_preferences(&data),
            Settings {
                show_tray: false,
                after_capture: AfterCapture::Preview,
                default_tool: Tool::Arrow,
                custom_color: Some(0x123456),
                ..settings
            }
        );
    }

    #[test]
    fn incomplete_or_invalid_editor_preferences_fall_back_individually() {
        let settings = Settings {
            show_tray: false,
            default_tool: Tool::Text,
            custom_color: Some(0x123456),
            ..Settings::default()
        };
        let mut data = settings.encode_preferences();
        for size in 11..15 {
            assert_eq!(
                Settings::decode_preferences(&data[..size]),
                Settings {
                    custom_color: None,
                    ..settings
                }
            );
        }
        data[10] = b'?';
        let settings = Settings {
            default_tool: Tool::default(),
            ..settings
        };
        assert_eq!(Settings::decode_preferences(&data), settings);
        data[11..15].copy_from_slice(&(RGB_MAX + 1).to_le_bytes());
        assert_eq!(
            Settings::decode_preferences(&data),
            Settings {
                custom_color: None,
                ..settings
            }
        );
    }

    #[test]
    fn theme_and_preview_duration_round_trip() {
        let defaults = Settings::default();
        assert_eq!(
            (defaults.theme, defaults.preview_ms),
            (Theme::System, 4_000)
        );
        for theme in [Theme::System, Theme::Light, Theme::Dark] {
            for preview_ms in [1, 4_000, 12_345, MAX_PREVIEW_MS] {
                let settings = Settings {
                    show_tray: false,
                    default_tool: Tool::Text,
                    custom_color: Some(0x00cafe),
                    theme,
                    preview_ms,
                    ..defaults
                };
                assert_eq!(
                    Settings::decode_preferences(&settings.encode_preferences()),
                    settings
                );
            }
        }
    }

    #[test]
    fn invalid_theme_or_preview_duration_falls_back_individually() {
        let defaults = Settings {
            theme: Theme::Dark,
            ..Settings::default()
        };
        let settings = Settings {
            preview_ms: 12_345,
            ..defaults
        };
        let mut data = settings.encode_preferences();
        for size in 16..PREFERENCES_SIZE {
            assert_eq!(Settings::decode_preferences(&data[..size]), defaults);
        }
        for preview_ms in [0, MAX_PREVIEW_MS + 1, u32::MAX] {
            let invalid = Settings {
                preview_ms,
                ..settings
            };
            assert_eq!(
                Settings::decode_preferences(&invalid.encode_preferences()),
                defaults
            );
            assert!(
                invalid
                    .save_to(invalid, PCWSTR::null(), PCWSTR::null())
                    .is_err()
            );
        }
        data[9] |= LIGHT_THEME;
        assert_eq!(
            Settings::decode_preferences(&data),
            Settings {
                theme: Theme::System,
                ..settings
            }
        );
    }

    #[test]
    fn startup_command_quotes_unicode_paths_and_checks_length() {
        let exe = Path::new(r"C:\Program Files\캡처\RCapture.exe");
        let expected: Vec<_> = "\"C:\\Program Files\\캡처\\RCapture.exe\" --tray\0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(startup_command(exe).unwrap(), expected);

        let limit = format!(r"C:\{}", "a".repeat(248));
        assert_eq!(startup_command(Path::new(&limit)).unwrap().len(), 2 * 261);
        let too_long = format!("{limit}a");
        assert!(startup_command(Path::new(&too_long)).is_err());
    }

    #[test]
    #[ignore = "writes isolated temporary HKCU registry keys"]
    fn preferences_round_trip_and_restore_after_failed_startup_save() {
        struct Cleanup(HSTRING);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                unsafe {
                    let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &self.0);
                }
            }
        }

        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temporary = format!(r"Software\RCapture-Tests-{}-{stamp}", std::process::id());
        let _cleanup = Cleanup(HSTRING::from(&temporary));
        let preferences = HSTRING::from(format!(r"{temporary}\Preferences"));
        let run = HSTRING::from(format!(r"{temporary}\Run"));
        let preferences = PCWSTR::from_raw(preferences.as_ptr());
        let run = PCWSTR::from_raw(run.as_ptr());

        let defaults = Settings::load_from(preferences, run).unwrap();
        assert_eq!(defaults, Settings::default());
        assert!(defaults.show_tray);
        let legacy = Settings {
            lang: Language::Korean,
            hotkey: Hotkey {
                modifiers: 2,
                key: u32::from(b'K'),
            },
            after_capture: AfterCapture::Editor,
            ..defaults
        };
        let key = create_key(preferences, KEY_SET_VALUE).unwrap();
        let legacy_data = [1, 2, 0, 0, 0, b'K', 0, 0, 0];
        unsafe {
            RegSetValueExW(
                *key,
                PREFERENCES_VALUE,
                None,
                REG_BINARY,
                Some(&legacy_data),
            )
        }
        .ok()
        .unwrap();
        assert_eq!(Settings::load_from(preferences, run).unwrap(), legacy);

        let hidden = Settings {
            show_tray: false,
            ..legacy
        };
        hidden.save_to(legacy, preferences, run).unwrap();
        assert_eq!(Settings::load_from(preferences, run).unwrap(), hidden);
        let preview = Settings {
            after_capture: AfterCapture::Preview,
            theme: Theme::Dark,
            preview_ms: 1_500,
            ..hidden
        };
        preview.save_to(hidden, preferences, run).unwrap();
        assert_eq!(Settings::load_from(preferences, run).unwrap(), preview);
        let quiet = Settings {
            after_capture: AfterCapture::Clipboard,
            default_tool: Tool::Oval,
            custom_color: Some(0x275da1),
            ..preview
        };
        quiet.save_to(preview, preferences, run).unwrap();
        assert_eq!(Settings::load_from(preferences, run).unwrap(), quiet);
        let chosen = Settings {
            startup: true,
            ..quiet
        };
        chosen.save_to(quiet, preferences, run).unwrap();
        assert_eq!(Settings::load_from(preferences, run).unwrap(), chosen);
        let disabled = Settings {
            startup: false,
            ..chosen
        };
        disabled.save_to(chosen, preferences, run).unwrap();
        assert_eq!(Settings::load_from(preferences, run).unwrap(), disabled);

        let invalid = HSTRING::from(format!(r"{temporary}\{}", "a".repeat(512)));
        let invalid = PCWSTR::from_raw(invalid.as_ptr());
        let change = Settings {
            startup: true,
            ..defaults
        };
        assert!(change.save_to(disabled, preferences, invalid).is_err());
        assert_eq!(Settings::load_from(preferences, run).unwrap(), disabled);
    }
}
