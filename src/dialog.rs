use std::cell::RefCell;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::HFONT,
        UI::{
            Controls::{BST_CHECKED, BST_UNCHECKED, CheckDlgButton, IsDlgButtonChecked},
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN},
            WindowsAndMessaging::*,
        },
    },
    core::{Error, HSTRING, Owned, PCWSTR, Result, w},
};

use crate::{
    App,
    editor::{Action, TOOLS, Tool},
    error_box,
    settings::{Language, Settings},
    shortcut::{self, Hotkey},
    ui,
};

const MODIFIERS: [(u32, &str); 4] = [
    (MOD_WIN.0, "Win"),
    (MOD_CONTROL.0, "Ctrl"),
    (MOD_ALT.0, "Alt"),
    (MOD_SHIFT.0, "Shift"),
];
const KEY: i32 = 10;
const RESET: i32 = 11;
const LANGUAGE: i32 = 12;
const STARTUP: i32 = 13;
const PREVIEW: i32 = 14;
const SHORTCUT_LABEL: i32 = 15;
const LANGUAGE_LABEL: i32 = 16;
const SHOW_TRAY: i32 = 17;
const OPEN_AFTER_CAPTURE: i32 = 18;
const EXIT: i32 = 19;
const FIRST_MOD: i32 = 20;
const BACKGROUND_HINT: i32 = 24;
const DEFAULT_TOOL: i32 = 25;
const DEFAULT_TOOL_LABEL: i32 = 26;

// An empty Win32 dialog template has three zero words for menu, class and title.
#[repr(C, align(4))]
struct Template(DLGTEMPLATE, [u16; 3]);

struct Dialog<'a> {
    app: RefCell<&'a mut App>,
    help: bool,
    font: Owned<HFONT>,
    bold: Owned<HFONT>,
}

pub fn show(app: &mut App, action: Action) -> Result<()> {
    let template = Template(
        DLGTEMPLATE {
            style: (WS_POPUP | WS_CAPTION | WS_SYSMENU).0 | (DS_MODALFRAME | DS_CENTER) as u32,
            cx: 245,
            cy: 170,
            ..Default::default()
        },
        [0; 3],
    );
    let owner = app.window;
    unsafe {
        let size = (GetDpiForWindow(owner) as i32 * 15) / 96;
        let dialog = Dialog {
            app: RefCell::new(app),
            help: action == Action::Help,
            font: ui::font(size, false),
            bold: ui::font(size, true),
        };
        let result = DialogBoxIndirectParamW(
            None,
            &template.0,
            Some(owner),
            Some(dialog_proc),
            LPARAM(&raw const dialog as isize),
        );
        if result <= 0 {
            return Err(Error::from_thread());
        }
        if result == EXIT as isize {
            dialog.app.borrow_mut().quit()?;
        }
    }
    Ok(())
}

unsafe extern "system" fn dialog_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    unsafe {
        if msg == WM_INITDIALOG {
            // DialogBoxIndirectParamW runs synchronously, so the state outlives all messages.
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, lp.0);
            let state = &*(lp.0 as *const Dialog);
            if let Err(err) = state.init(hwnd) {
                error_box(Some(hwnd), err);
                let _ = EndDialog(hwnd, IDCANCEL.0 as isize);
            }
            return 1;
        }
        if msg != WM_COMMAND {
            return 0;
        }
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Dialog;
        if ptr.is_null() {
            return 0;
        }
        let state = &*ptr;
        let id = (wp.0 & 0xffff) as i32;
        let notification = (wp.0 >> 16) as u32;
        let result = match id {
            1 if state.help => EndDialog(hwnd, IDOK.0 as isize),
            1 => state.save(hwnd),
            2 => EndDialog(hwnd, IDCANCEL.0 as isize),
            EXIT if !state.help => EndDialog(hwnd, EXIT as isize),
            RESET => set_hotkey(hwnd, Hotkey::default()),
            LANGUAGE if notification == CBN_SELCHANGE => {
                translate(hwnd, language(hwnd), default_tool(hwnd))
            }
            KEY if notification == CBN_SELCHANGE => update_preview(hwnd),
            _ if (FIRST_MOD..FIRST_MOD + 4).contains(&id) => update_preview(hwnd),
            _ => return 0,
        };
        if let Err(err) = result {
            error_box(Some(hwnd), err);
        }
        1
    }
}

impl Dialog<'_> {
    fn init(&self, hwnd: HWND) -> Result<()> {
        let current = self.app.borrow().settings;
        unsafe {
            let dpi = GetDpiForWindow(hwnd) as i32;
            let px = |n: i32| (n * dpi + 48) / 96;
            let mut outer = RECT::default();
            let mut client = RECT::default();
            GetWindowRect(hwnd, &mut outer)?;
            GetClientRect(hwnd, &mut client)?;
            let (w, h) = if self.help { (650, 442) } else { (468, 419) };
            let width = px(w) + outer.right - outer.left - client.right;
            let height = px(h) + outer.bottom - outer.top - client.bottom;
            SetWindowPos(
                hwnd,
                None,
                (outer.left + outer.right - width) / 2,
                (outer.top + outer.bottom - height) / 2,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )?;
            let control = |id: i32,
                           class: PCWSTR,
                           title: &str,
                           style: WINDOW_STYLE,
                           [x, y, w, h]: [i32; 4],
                           bold: bool|
             -> Result<()> {
                let child = CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    class,
                    &HSTRING::from(title),
                    WS_CHILD | WS_VISIBLE | style,
                    px(x),
                    px(y),
                    px(w),
                    px(h),
                    Some(hwnd),
                    Some(HMENU(id as usize as _)),
                    None,
                    None,
                )?;
                let font = if bold { &self.bold } else { &self.font };
                SendMessageW(child, WM_SETFONT, Some(WPARAM(font.0 as usize)), None);
                Ok(())
            };
            let label = WINDOW_STYLE::default();
            if self.help {
                let lang = current.lang;
                SetWindowTextW(
                    hwnd,
                    &HSTRING::from(
                        lang.t("RCapture · Keyboard shortcuts", "RCapture · 단축키 도움말"),
                    ),
                )?;
                let heading =
                    |x, y, title| control(-1, w!("STATIC"), title, label, [x, y, 272, 24], true);
                let row_height = 21;
                let row = |x, y, key: &str, name: &str| -> Result<()> {
                    control(-1, w!("STATIC"), key, label, [x, y, 150, row_height], true)?;
                    control(
                        -1,
                        w!("STATIC"),
                        name,
                        label,
                        [x + 154, y, 146, row_height],
                        false,
                    )
                };
                let rows = |x, y, items: &[(&str, &'static str, &'static str)]| -> Result<()> {
                    for (i, &(key, en, ko)) in items.iter().enumerate() {
                        row(x, y + i as i32 * row_height, key, lang.t(en, ko))?;
                    }
                    Ok(())
                };

                heading(24, 16, lang.t("Start capture", "캡처 시작"))?;
                let app = self.app.borrow();
                let global = app
                    .shortcut_label
                    .as_deref()
                    .unwrap_or(lang.t("Unavailable", "사용 불가"));
                rows(
                    24,
                    40,
                    &[
                        (global, "Global capture", "전역 캡처"),
                        ("Ctrl+N", "New capture", "새 캡처"),
                    ],
                )?;

                heading(24, 90, lang.t("During capture", "캡처 중"))?;
                rows(
                    24,
                    114,
                    &[
                        ("1", "Area (default)", "영역 (기본값)"),
                        ("2", "Window client area", "창 내용 영역"),
                        ("3", "Full screen", "전체 화면"),
                        (
                            lang.t("Shift + click", "Shift + 클릭"),
                            "Title bar + frame",
                            "제목 표시줄·테두리",
                        ),
                        ("Shift+Enter", "All monitors", "모든 모니터"),
                        ("E", "Open editor", "편집기 열기"),
                        (
                            lang.t("Esc / Right-click", "Esc / 우클릭"),
                            "Cancel",
                            "취소",
                        ),
                    ],
                )?;

                heading(24, 269, lang.t("Editor view", "편집기 보기"))?;
                rows(
                    24,
                    293,
                    &[
                        ("+  /  −", "Zoom in / out", "확대 / 축소"),
                        ("1", "Actual size", "원본 크기"),
                        (
                            lang.t("Wheel", "마우스 휠"),
                            "Zoom at cursor",
                            "커서 기준 확대·축소",
                        ),
                        (lang.t("Space + drag", "Space + 드래그"), "Pan", "화면 이동"),
                    ],
                )?;

                heading(326, 16, lang.t("Tools", "도구"))?;
                for (i, (_, key, en, ko)) in TOOLS.iter().enumerate() {
                    row(
                        326,
                        40 + i as i32 * row_height,
                        &char::from(*key).to_string(),
                        lang.t(en, ko),
                    )?;
                }
                row(
                    326,
                    40 + TOOLS.len() as i32 * row_height,
                    lang.t("Shift + drag", "Shift + 드래그"),
                    lang.t("Square, circle, 45°", "정사각형, 원, 45°"),
                )?;

                heading(326, 193, lang.t("Editor", "편집기"))?;
                rows(
                    326,
                    217,
                    &[
                        ("Ctrl+C", "Copy image", "이미지 복사"),
                        ("Ctrl+S", "Save PNG", "PNG 저장"),
                        ("Ctrl+Z", "Undo", "실행 취소"),
                        ("Ctrl+Y/Ctrl+Shift+Z", "Redo", "다시 실행"),
                        ("Delete", "Delete selection", "선택 항목 삭제"),
                        ("Enter", "Confirm text", "텍스트 입력 완료"),
                        ("Esc", "Cancel", "취소"),
                        ("Ctrl+,", "Settings", "설정"),
                        ("?  /  F1", "Keyboard shortcuts", "단축키 도움말"),
                    ],
                )?;
                control(
                    -1,
                    w!("STATIC"),
                    lang.t(
                        "Editor shortcuts pause while you type.",
                        "텍스트 입력 중에는 편집 단축키가 작동하지 않습니다.",
                    ),
                    label,
                    [24, 411, 470, row_height],
                    false,
                )?;
                return control(
                    IDOK.0,
                    w!("BUTTON"),
                    lang.t("Close", "닫기"),
                    WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32),
                    [526, 406, 100, 30],
                    false,
                );
            }
            let checkbox = WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32);
            let combo = WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE(CBS_DROPDOWNLIST as u32);
            control(
                SHORTCUT_LABEL,
                w!("STATIC"),
                "",
                label,
                [24, 24, 300, 24],
                true,
            )?;
            control(
                RESET,
                w!("BUTTON"),
                "",
                WS_TABSTOP,
                [332, 17, 112, 30],
                false,
            )?;
            for (i, (_, title)) in MODIFIERS.iter().enumerate() {
                control(
                    FIRST_MOD + i as i32,
                    w!("BUTTON"),
                    title,
                    checkbox,
                    [24 + 72 * i as i32, 62, 70, 26],
                    false,
                )?;
            }
            control(KEY, w!("COMBOBOX"), "", combo, [322, 60, 122, 270], false)?;
            for (_, name) in shortcut::keys() {
                add_choice(hwnd, KEY, &name)?;
            }
            control(PREVIEW, w!("STATIC"), "", label, [24, 99, 420, 26], false)?;
            control(
                LANGUAGE_LABEL,
                w!("STATIC"),
                "",
                label,
                [24, 145, 196, 26],
                true,
            )?;
            control(
                LANGUAGE,
                w!("COMBOBOX"),
                "",
                combo,
                [236, 140, 208, 110],
                false,
            )?;
            add_choice(hwnd, LANGUAGE, "English")?;
            add_choice(hwnd, LANGUAGE, "한국어")?;
            select(
                hwnd,
                LANGUAGE,
                usize::from(current.lang == Language::Korean),
            );
            control(
                DEFAULT_TOOL_LABEL,
                w!("STATIC"),
                "",
                label,
                [24, 179, 196, 26],
                true,
            )?;
            control(
                DEFAULT_TOOL,
                w!("COMBOBOX"),
                "",
                combo,
                [236, 174, 208, 160],
                false,
            )?;
            for (id, y, enabled) in [
                (OPEN_AFTER_CAPTURE, 212, current.open_after_capture),
                (STARTUP, 240, current.startup),
                (SHOW_TRAY, 268, current.show_tray),
            ] {
                control(id, w!("BUTTON"), "", checkbox, [24, y, 420, 26], false)?;
                set_checked(hwnd, id, enabled)?;
            }
            control(
                BACKGROUND_HINT,
                w!("STATIC"),
                "",
                label,
                [24, 296, 420, 65],
                false,
            )?;
            control(
                EXIT,
                w!("BUTTON"),
                "",
                WS_TABSTOP,
                [24, 363, 128, 35],
                false,
            )?;
            control(
                IDCANCEL.0,
                w!("BUTTON"),
                "",
                WS_TABSTOP,
                [234, 363, 100, 35],
                false,
            )?;
            control(
                IDOK.0,
                w!("BUTTON"),
                "",
                WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32),
                [344, 363, 100, 35],
                false,
            )?;
            SendMessageW(hwnd, DM_SETDEFID, Some(WPARAM(IDOK.0 as usize)), None);
            set_hotkey(hwnd, current.hotkey)?;
            translate(hwnd, current.lang, current.default_tool)
        }
    }

    fn save(&self, hwnd: HWND) -> Result<()> {
        let lang = language(hwnd);
        let hotkey = hotkey(hwnd);
        if !hotkey.valid() {
            let message=lang.t("Choose a shortcut with Ctrl, Alt or Win, or use a function key or Print Screen. Avoid editor shortcuts.",
                "Ctrl, Alt, Win 중 하나를 조합하거나 기능 키 또는 Print Screen을 선택하세요. 편집 단축키는 사용할 수 없습니다.");
            unsafe {
                MessageBoxW(
                    Some(hwnd),
                    &HSTRING::from(message),
                    w!("RCapture"),
                    MB_ICONWARNING,
                );
            }
            return Ok(());
        }
        let next = Settings {
            lang,
            hotkey,
            startup: checked(hwnd, STARTUP),
            show_tray: checked(hwnd, SHOW_TRAY),
            open_after_capture: checked(hwnd, OPEN_AFTER_CAPTURE),
            default_tool: default_tool(hwnd),
            ..self.app.borrow().settings
        };
        self.app.borrow_mut().apply_settings(next)?;
        unsafe { EndDialog(hwnd, IDOK.0 as isize) }
    }
}

fn translate(hwnd: HWND, lang: Language, tool: Tool) -> Result<()> {
    unsafe {
        SetWindowTextW(
            hwnd,
            &HSTRING::from(lang.t("RCapture Settings", "RCapture 설정")),
        )?;
        for (id, en, ko) in [
            (SHORTCUT_LABEL, "Capture shortcut", "캡처 단축키"),
            (RESET, "Use default", "기본값 복원"),
            (LANGUAGE_LABEL, "Language", "언어"),
            (DEFAULT_TOOL_LABEL, "Default tool", "기본 도구"),
            (
                OPEN_AFTER_CAPTURE,
                "Open editor after capture",
                "캡처 후 편집기 열기",
            ),
            (
                STARTUP,
                "Start RCapture when I sign in",
                "Windows 로그인 시 RCapture 실행",
            ),
            (
                SHOW_TRAY,
                "Show icon in the system tray",
                "시스템 트레이에 아이콘 표시",
            ),
            (
                BACKGROUND_HINT,
                "Closing the editor keeps RCapture running.\r\nTo reopen it, press the capture shortcut, then E.\r\nYou can also run RCapture.exe again.",
                "창을 닫아도 RCapture는 계속 실행됩니다.\r\n캡처 단축키를 누른 뒤 E를 누르면 편집기가 열립니다.\r\nRCapture.exe를 다시 실행해도 됩니다.",
            ),
            (EXIT, "Exit RCapture", "RCapture 종료"),
            (IDCANCEL.0, "Cancel", "취소"),
            (IDOK.0, "Save", "저장"),
        ] {
            SetDlgItemTextW(hwnd, id, &HSTRING::from(lang.t(en, ko)))?;
        }
        SendDlgItemMessageW(hwnd, DEFAULT_TOOL, CB_RESETCONTENT, WPARAM(0), LPARAM(0));
    }
    for (_, key, en, ko) in TOOLS {
        let choice = format!("{} ({})", lang.t(en, ko), char::from(key));
        add_choice(hwnd, DEFAULT_TOOL, &choice)?;
    }
    if let Some(index) = TOOLS.iter().position(|&(item, ..)| item == tool) {
        select(hwnd, DEFAULT_TOOL, index);
    }
    update_preview(hwnd)
}

fn add_choice(hwnd: HWND, id: i32, name: &str) -> Result<()> {
    let text = HSTRING::from(name);
    let index = unsafe {
        SendDlgItemMessageW(
            hwnd,
            id,
            CB_ADDSTRING,
            WPARAM(0),
            LPARAM(text.as_ptr() as isize),
        )
    };
    if index.0 < 0 {
        return Err(E_OUTOFMEMORY.into());
    }
    Ok(())
}

fn select(hwnd: HWND, id: i32, index: usize) {
    unsafe {
        SendDlgItemMessageW(hwnd, id, CB_SETCURSEL, WPARAM(index), LPARAM(0));
    }
}
fn selected(hwnd: HWND, id: i32) -> usize {
    unsafe { SendDlgItemMessageW(hwnd, id, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0 as usize }
}
fn checked(hwnd: HWND, id: i32) -> bool {
    unsafe { IsDlgButtonChecked(hwnd, id) == BST_CHECKED.0 }
}
fn set_checked(hwnd: HWND, id: i32, on: bool) -> Result<()> {
    unsafe { CheckDlgButton(hwnd, id, if on { BST_CHECKED } else { BST_UNCHECKED }) }
}
fn language(hwnd: HWND) -> Language {
    if selected(hwnd, LANGUAGE) == 1 {
        Language::Korean
    } else {
        Language::English
    }
}
fn default_tool(hwnd: HWND) -> Tool {
    TOOLS
        .get(selected(hwnd, DEFAULT_TOOL))
        .map(|entry| entry.0)
        .unwrap_or_default()
}
fn hotkey(hwnd: HWND) -> Hotkey {
    let mut modifiers = 0;
    for (i, (flag, _)) in MODIFIERS.iter().enumerate() {
        if checked(hwnd, FIRST_MOD + i as i32) {
            modifiers |= flag;
        }
    }
    let key = shortcut::keys()
        .nth(selected(hwnd, KEY))
        .map_or(0, |(k, _)| k);
    Hotkey { modifiers, key }
}
fn set_hotkey(hwnd: HWND, value: Hotkey) -> Result<()> {
    for (i, (flag, _)) in MODIFIERS.iter().enumerate() {
        set_checked(hwnd, FIRST_MOD + i as i32, value.modifiers & flag != 0)?;
    }
    if let Some(index) = shortcut::keys().position(|(key, _)| key == value.key) {
        select(hwnd, KEY, index);
    }
    update_preview(hwnd)
}
fn update_preview(hwnd: HWND) -> Result<()> {
    let key = hotkey(hwnd);
    let text = if key.valid() {
        key.to_string()
    } else {
        language(hwnd)
            .t(
                "Choose a different key combination.",
                "다른 키 조합을 선택하세요.",
            )
            .to_owned()
    };
    unsafe { SetDlgItemTextW(hwnd, PREVIEW, &HSTRING::from(text)) }
}
