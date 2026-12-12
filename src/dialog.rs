use std::cell::{Cell, RefCell};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{
            Controls::{
                BST_CHECKED, BST_UNCHECKED, COMBOBOXINFO, CheckDlgButton, EM_SETSEL,
                GetComboBoxInfo, IsDlgButtonChecked, SetWindowTheme, WM_MOUSELEAVE,
            },
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{
                EnableWindow, IsWindowEnabled, MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN, SetFocus,
                TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
            },
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, Error, HSTRING, Owned, PCWSTR, Result, w},
};

use crate::{
    App,
    editor::{Action, TOOLS},
    error_box,
    settings::{AfterCapture, Language, MAX_PREVIEW_MS, Settings, Theme},
    shortcut::{self, Hotkey},
    ui::{self, RectExt},
};

const MODIFIERS: [(u32, &str); 4] = [
    (MOD_WIN.0, "Win"),
    (MOD_CONTROL.0, "Ctrl"),
    (MOD_ALT.0, "Alt"),
    (MOD_SHIFT.0, "Shift"),
];
const AFTER_CAPTURE_CHOICES: [(AfterCapture, &str, &str); 3] = [
    (AfterCapture::Editor, "Open editor", "편집기 열기"),
    (AfterCapture::Preview, "Show preview", "미리보기 알림 표시"),
    (
        AfterCapture::Clipboard,
        "Copy to clipboard only",
        "클립보드에만 복사",
    ),
];
const THEME_CHOICES: [(Theme, &str, &str); 3] = [
    (Theme::System, "Use system setting", "기기 설정에 따르기"),
    (Theme::Light, "Light", "라이트"),
    (Theme::Dark, "Dark", "다크"),
];
const KEY: i32 = 10;
const RESET: i32 = 11;
const LANGUAGE: i32 = 12;
const STARTUP: i32 = 13;
const PREVIEW: i32 = 14;
const SHORTCUT_LABEL: i32 = 15;
const LANGUAGE_LABEL: i32 = 16;
const SHOW_TRAY: i32 = 17;
const AFTER_CAPTURE: i32 = 18;
const EXIT: i32 = 19;
const FIRST_MOD: i32 = 20;
const BACKGROUND_HINT: i32 = 24;
const DEFAULT_TOOL: i32 = 25;
const DEFAULT_TOOL_LABEL: i32 = 26;
const AFTER_CAPTURE_LABEL: i32 = 27;
const THEME: i32 = 28;
const THEME_LABEL: i32 = 29;
const PREVIEW_DURATION: i32 = 30;
const PREVIEW_DURATION_LABEL: i32 = 31;
const COMBOS: [i32; 5] = [KEY, LANGUAGE, THEME, DEFAULT_TOOL, AFTER_CAPTURE];
const PUSH_BUTTONS: [i32; 4] = [IDOK.0, IDCANCEL.0, EXIT, RESET];

// An empty Win32 dialog template has three zero words for menu, class and title.
#[repr(C, align(4))]
struct Template(DLGTEMPLATE, [u16; 3]);

struct Dialog<'a> {
    app: RefCell<&'a mut App>,
    help: bool,
    font: Owned<HFONT>,
    bold: Owned<HFONT>,
    theme: Cell<Theme>,
    colors: RefCell<DialogColors>,
}

struct DialogColors {
    palette: ui::Palette,
    background: Owned<HBRUSH>,
    field: Owned<HBRUSH>,
}

impl DialogColors {
    fn new(palette: ui::Palette) -> Self {
        unsafe {
            Self {
                palette,
                background: Owned::new(CreateSolidBrush(ui::rgb(palette.surface))),
                field: Owned::new(CreateSolidBrush(ui::rgb(palette.canvas))),
            }
        }
    }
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
    let theme = app.settings.theme;
    unsafe {
        let size = (GetDpiForWindow(owner) as i32 * 15) / 96;
        let dialog = Dialog {
            app: RefCell::new(app),
            help: action == Action::Help,
            font: ui::font(size, false),
            bold: ui::font(size, true),
            theme: Cell::new(theme),
            colors: RefCell::new(DialogColors::new(ui::Palette::resolve(theme))),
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
            } else {
                state.theme_windows(hwnd);
            }
            return 1;
        }
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Dialog;
        if ptr.is_null() {
            return 0;
        }
        let state = &*ptr;
        match msg {
            WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT
            | WM_CTLCOLORLISTBOX => {
                return state.control_color(msg, HDC(wp.0 as _), HWND(lp.0 as _));
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED if state.theme.get() == Theme::System => {
                state.set_theme(hwnd, Theme::System);
                return 0;
            }
            WM_COMMAND => {}
            _ => return 0,
        }
        let id = (wp.0 & 0xffff) as i32;
        let notification = (wp.0 >> 16) as u32;
        let result = match id {
            1 if state.help => EndDialog(hwnd, IDOK.0 as isize),
            1 => state.save(hwnd),
            2 => EndDialog(hwnd, IDCANCEL.0 as isize),
            EXIT if !state.help => EndDialog(hwnd, EXIT as isize),
            RESET => set_hotkey(hwnd, Hotkey::default()),
            LANGUAGE if notification == CBN_SELCHANGE => translate(hwnd, language(hwnd)),
            THEME if notification == CBN_SELCHANGE => {
                if let Some(theme) = choice(hwnd, THEME, &THEME_CHOICES) {
                    state.set_theme(hwnd, theme);
                }
                Ok(())
            }
            AFTER_CAPTURE if notification == CBN_SELCHANGE => update_duration_enabled(hwnd),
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

unsafe extern "system" fn theme_child(hwnd: HWND, data: LPARAM) -> BOOL {
    unsafe {
        let dark = data.0 != 0;
        let id = GetDlgCtrlID(hwnd);
        if (FIRST_MOD..FIRST_MOD + 4).contains(&id) || matches!(id, STARTUP | SHOW_TRAY) {
            // Classic check boxes use the colors returned by WM_CTLCOLORBTN.
            if dark {
                let _ = SetWindowTheme(hwnd, w!(""), w!(""));
            } else {
                ui::theme_control(hwnd, dark);
            }
        } else if COMBOS.contains(&id) {
            ui::theme_control(hwnd, dark);
            let mut list = COMBOBOXINFO {
                cbSize: size_of::<COMBOBOXINFO>() as u32,
                ..Default::default()
            };
            if GetComboBoxInfo(hwnd, &mut list).is_ok() && !list.hwndList.is_invalid() {
                ui::theme_control(list.hwndList, dark);
            }
        } else if id == PREVIEW_DURATION || PUSH_BUTTONS.contains(&id) {
            ui::theme_control(hwnd, dark);
        }
        TRUE
    }
}

// Keep the native BUTTON styles and messages for dialog keyboard navigation.
unsafe extern "system" fn push_button_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    unsafe {
        let dialog = &*(data as *const Dialog);
        let palette = dialog.colors.borrow().palette;
        if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(push_button_proc), id);
        } else if palette.dark {
            match msg {
                WM_PAINT => {
                    let mut paint = PAINTSTRUCT::default();
                    let dc = BeginPaint(hwnd, &mut paint);
                    draw_push_button(hwnd, dc, palette, !dialog.help);
                    let _ = EndPaint(hwnd, &paint);
                    return LRESULT(0);
                }
                WM_PRINTCLIENT => {
                    draw_push_button(hwnd, HDC(wp.0 as _), palette, !dialog.help);
                    return LRESULT(0);
                }
                WM_ERASEBKGND => return LRESULT(1),
                WM_MOUSEMOVE => {
                    let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        ..Default::default()
                    });
                }
                _ => {}
            }
        }
        let result = DefSubclassProc(hwnd, msg, wp, lp);
        if palette.dark
            && matches!(
                msg,
                WM_MOUSEMOVE
                    | WM_MOUSELEAVE
                    | WM_SETFOCUS
                    | WM_KILLFOCUS
                    | WM_ENABLE
                    | WM_SETTEXT
                    | BM_SETSTATE
                    | BM_SETSTYLE
            )
        {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        result
    }
}

fn draw_push_button(hwnd: HWND, dc: HDC, palette: ui::Palette, settings: bool) {
    unsafe {
        let mut rect = RECT::default();
        if GetClientRect(hwnd, &mut rect).is_err() {
            return;
        }
        let dpi = GetDpiForWindow(hwnd) as i32;
        let px = |n: i32| (n * dpi + 48) / 96;
        let state = SendMessageW(hwnd, BM_GETSTATE, None, None).0 as u32;
        let focused = state & BST_FOCUS != 0;
        let pressed = state & BST_PUSHED != 0;
        let mut cursor = POINT::default();
        let hovered = GetCursorPos(&mut cursor).is_ok()
            && ScreenToClient(hwnd, &mut cursor).as_bool()
            && rect.contains(cursor);
        let primary = GetDlgCtrlID(hwnd) == IDOK.0 && settings;
        let background = match (primary, pressed, hovered) {
            (true, true, _) => 0xa82b25,
            (true, false, true) => 0xd03b34,
            (true, false, false) => 0xc4362f,
            (false, true, _) => palette.tint,
            (false, false, true) => palette.hover,
            _ => palette.canvas,
        };
        let stroke = if focused {
            palette.accent
        } else {
            palette.border
        };
        let ink = if primary { 0xffffff } else { palette.ink };
        let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
        SetDCBrushColor(dc, ui::rgb(palette.surface));
        FillRect(dc, &rect, brush);
        ui::rounded(dc, rect.inset(1), px(4), stroke);
        ui::rounded(dc, rect.inset(2), px(3), background);
        let mut text = [0; 128];
        let len = GetWindowTextW(hwnd, &mut text) as usize;
        ui::label(
            dc,
            rect.inset(px(4)),
            &String::from_utf16_lossy(&text[..len]),
            px(15),
            ink,
            false,
        );
    }
}

impl Dialog<'_> {
    fn set_theme(&self, hwnd: HWND, theme: Theme) {
        self.theme.set(theme);
        let palette = ui::Palette::resolve(theme);
        if palette.dark != self.colors.borrow().palette.dark {
            self.colors.replace(DialogColors::new(palette));
            self.theme_windows(hwnd);
        }
    }

    fn theme_windows(&self, hwnd: HWND) {
        let dark = self.colors.borrow().palette.dark;
        ui::theme_title(hwnd, dark);
        unsafe {
            let _ = EnumChildWindows(Some(hwnd), Some(theme_child), LPARAM(isize::from(dark)));
            let _ = RedrawWindow(
                Some(hwnd),
                None,
                None,
                RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
            );
        }
    }

    fn control_color(&self, msg: u32, dc: HDC, control: HWND) -> isize {
        let colors = self.colors.borrow();
        let palette = colors.palette;
        unsafe {
            let id = GetDlgCtrlID(control);
            let field = matches!(msg, WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX)
                || matches!(id, PREVIEW_DURATION)
                || COMBOS.contains(&id);
            let text = if IsWindowEnabled(control).as_bool() {
                palette.ink
            } else {
                palette.muted
            };
            let (background, brush) = if field {
                (palette.canvas, &colors.field)
            } else {
                (palette.surface, &colors.background)
            };
            SetTextColor(dc, ui::rgb(text));
            SetBkColor(dc, ui::rgb(background));
            SetBkMode(dc, if field { OPAQUE } else { TRANSPARENT });
            brush.0 as isize
        }
    }

    fn init(&self, hwnd: HWND) -> Result<()> {
        let current = self.app.borrow().settings;
        unsafe {
            let dpi = GetDpiForWindow(hwnd) as i32;
            let px = |n: i32| (n * dpi + 48) / 96;
            let mut outer = RECT::default();
            let mut client = RECT::default();
            GetWindowRect(hwnd, &mut outer)?;
            GetClientRect(hwnd, &mut client)?;
            let (w, h) = if self.help { (650, 402) } else { (468, 400) };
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
            SendMessageW(hwnd, DM_REPOSITION, None, None);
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
                if PUSH_BUTTONS.contains(&id) {
                    SetWindowSubclass(
                        child,
                        Some(push_button_proc),
                        1,
                        self as *const Self as usize,
                    )
                    .ok()?;
                }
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
                let row_height = 19;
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

                heading(24, 12, lang.t("Start capture", "캡처 시작"))?;
                let app = self.app.borrow();
                let global = app
                    .shortcut_label
                    .as_deref()
                    .unwrap_or(lang.t("Unavailable", "사용 불가"));
                rows(
                    24,
                    34,
                    &[
                        (global, "Global capture", "전역 캡처"),
                        ("Ctrl+N", "New capture", "새 캡처"),
                    ],
                )?;

                heading(24, 80, lang.t("During capture", "캡처 중"))?;
                rows(
                    24,
                    102,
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

                heading(24, 242, lang.t("Editor view", "편집기 보기"))?;
                rows(
                    24,
                    264,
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

                heading(326, 12, lang.t("Tools", "도구"))?;
                for (i, (_, key, en, ko)) in TOOLS.iter().enumerate() {
                    row(
                        326,
                        34 + i as i32 * row_height,
                        &char::from(*key).to_string(),
                        lang.t(en, ko),
                    )?;
                }
                row(
                    326,
                    34 + TOOLS.len() as i32 * row_height,
                    lang.t("Shift + drag", "Shift + 드래그"),
                    lang.t("Square, circle, 45°", "정사각형, 원, 45°"),
                )?;

                heading(326, 172, lang.t("Editor", "편집기"))?;
                rows(
                    326,
                    194,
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
                    [24, 374, 470, row_height],
                    false,
                )?;
                return control(
                    IDOK.0,
                    w!("BUTTON"),
                    lang.t("Close", "닫기"),
                    WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32),
                    [526, 366, 100, 29],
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
                [24, 15, 300, 24],
                true,
            )?;
            control(
                RESET,
                w!("BUTTON"),
                "",
                WS_TABSTOP,
                [332, 10, 112, 28],
                false,
            )?;
            for (i, (_, title)) in MODIFIERS.iter().enumerate() {
                control(
                    FIRST_MOD + i as i32,
                    w!("BUTTON"),
                    title,
                    checkbox,
                    [24 + 72 * i as i32, 46, 70, 24],
                    false,
                )?;
            }
            control(KEY, w!("COMBOBOX"), "", combo, [322, 44, 122, 270], false)?;
            for (_, name) in shortcut::keys() {
                add_choice(hwnd, KEY, &name)?;
            }
            control(PREVIEW, w!("STATIC"), "", label, [24, 75, 420, 22], false)?;
            for (id, label_id, y, height) in [
                (LANGUAGE, LANGUAGE_LABEL, 104, 110),
                (THEME, THEME_LABEL, 132, 110),
                (DEFAULT_TOOL, DEFAULT_TOOL_LABEL, 160, 160),
                (AFTER_CAPTURE, AFTER_CAPTURE_LABEL, 188, 110),
            ] {
                control(
                    label_id,
                    w!("STATIC"),
                    "",
                    label,
                    [24, y + 4, 196, 24],
                    true,
                )?;
                control(id, w!("COMBOBOX"), "", combo, [236, y, 208, height], false)?;
            }
            add_choice(hwnd, LANGUAGE, "English")?;
            add_choice(hwnd, LANGUAGE, "한국어")?;
            select(
                hwnd,
                LANGUAGE,
                usize::from(current.lang == Language::Korean),
            );
            control(
                PREVIEW_DURATION_LABEL,
                w!("STATIC"),
                "",
                label,
                [24, 220, 196, 24],
                true,
            )?;
            let number = WS_TABSTOP | WS_BORDER | WINDOW_STYLE((ES_NUMBER | ES_AUTOHSCROLL) as u32);
            control(
                PREVIEW_DURATION,
                w!("EDIT"),
                "",
                number,
                [236, 216, 208, 24],
                false,
            )?;
            SetDlgItemInt(hwnd, PREVIEW_DURATION, current.preview_ms, false)?;
            for (id, y, enabled) in [
                (STARTUP, 246, current.startup),
                (SHOW_TRAY, 270, current.show_tray),
            ] {
                control(id, w!("BUTTON"), "", checkbox, [24, y, 420, 23], false)?;
                set_checked(hwnd, id, enabled)?;
            }
            control(
                BACKGROUND_HINT,
                w!("STATIC"),
                "",
                label,
                [24, 298, 420, 58],
                false,
            )?;
            control(
                EXIT,
                w!("BUTTON"),
                "",
                WS_TABSTOP,
                [24, 361, 128, 29],
                false,
            )?;
            control(
                IDCANCEL.0,
                w!("BUTTON"),
                "",
                WS_TABSTOP,
                [234, 361, 100, 29],
                false,
            )?;
            control(
                IDOK.0,
                w!("BUTTON"),
                "",
                WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32),
                [344, 361, 100, 29],
                false,
            )?;
            SendMessageW(hwnd, DM_SETDEFID, Some(WPARAM(IDOK.0 as usize)), None);
            set_hotkey(hwnd, current.hotkey)?;
            translate(hwnd, current.lang)?;
            if let Some(index) = TOOLS
                .iter()
                .position(|entry| entry.0 == current.default_tool)
            {
                select(hwnd, DEFAULT_TOOL, index);
            }
            if let Some(index) = AFTER_CAPTURE_CHOICES
                .iter()
                .position(|entry| entry.0 == current.after_capture)
            {
                select(hwnd, AFTER_CAPTURE, index);
            }
            if let Some(index) = THEME_CHOICES
                .iter()
                .position(|entry| entry.0 == current.theme)
            {
                select(hwnd, THEME, index);
            }
            update_duration_enabled(hwnd)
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
        let current = self.app.borrow().settings;
        let after_capture =
            choice(hwnd, AFTER_CAPTURE, &AFTER_CAPTURE_CHOICES).unwrap_or(current.after_capture);
        let preview_ms = match read_duration(hwnd)? {
            Some(value) => value,
            None if after_capture != AfterCapture::Preview => current.preview_ms,
            None => {
                let message = match lang {
                    Language::English => {
                        format!("Enter a preview duration from 1 to {MAX_PREVIEW_MS} ms.")
                    }
                    Language::Korean => {
                        format!("미리보기 표시 시간을 1~{MAX_PREVIEW_MS}ms로 입력하세요.")
                    }
                };
                unsafe {
                    MessageBoxW(
                        Some(hwnd),
                        &HSTRING::from(message),
                        w!("RCapture"),
                        MB_ICONWARNING,
                    );
                    let edit = GetDlgItem(Some(hwnd), PREVIEW_DURATION)?;
                    let _ = SetFocus(Some(edit));
                    SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                }
                return Ok(());
            }
        };
        let next = Settings {
            lang,
            hotkey,
            startup: checked(hwnd, STARTUP),
            show_tray: checked(hwnd, SHOW_TRAY),
            after_capture,
            preview_ms,
            theme: choice(hwnd, THEME, &THEME_CHOICES).unwrap_or(current.theme),
            default_tool: TOOLS
                .get(selected(hwnd, DEFAULT_TOOL))
                .map_or(current.default_tool, |entry| entry.0),
            ..current
        };
        self.app.borrow_mut().apply_settings(next)?;
        if self.app.borrow().shortcut.is_none() {
            let message = lang.t(
                "Settings saved, but the capture shortcut is still unavailable. Choose another shortcut or use Ctrl+N in the editor.",
                "설정은 저장했지만 캡처 단축키를 등록하지 못했습니다. 다른 단축키를 지정하거나 편집기에서 Ctrl+N을 누르세요.",
            );
            unsafe {
                MessageBoxW(
                    Some(hwnd),
                    &HSTRING::from(message),
                    w!("RCapture"),
                    MB_ICONWARNING,
                );
            }
        }
        unsafe { EndDialog(hwnd, IDOK.0 as isize) }
    }
}

fn translate(hwnd: HWND, lang: Language) -> Result<()> {
    unsafe {
        SetWindowTextW(
            hwnd,
            &HSTRING::from(lang.t("RCapture Settings", "RCapture 설정")),
        )?;
        for (id, en, ko) in [
            (SHORTCUT_LABEL, "Capture shortcut", "캡처 단축키"),
            (RESET, "Use default", "기본값 복원"),
            (LANGUAGE_LABEL, "Language", "언어"),
            (THEME_LABEL, "Theme", "테마"),
            (DEFAULT_TOOL_LABEL, "Default tool", "기본 도구"),
            (AFTER_CAPTURE_LABEL, "After capture", "캡처 후 동작"),
            (
                PREVIEW_DURATION_LABEL,
                "Preview duration (ms)",
                "미리보기 표시 시간(ms)",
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
    }
    replace_choices(
        hwnd,
        DEFAULT_TOOL,
        TOOLS
            .into_iter()
            .map(|(_, key, en, ko)| format!("{} ({})", lang.t(en, ko), char::from(key))),
    )?;
    replace_choices(
        hwnd,
        AFTER_CAPTURE,
        AFTER_CAPTURE_CHOICES
            .into_iter()
            .map(|(_, en, ko)| lang.t(en, ko)),
    )?;
    replace_choices(
        hwnd,
        THEME,
        THEME_CHOICES.into_iter().map(|(_, en, ko)| lang.t(en, ko)),
    )?;
    update_preview(hwnd)
}

fn replace_choices(
    hwnd: HWND,
    id: i32,
    choices: impl IntoIterator<Item = impl AsRef<str>>,
) -> Result<()> {
    let index = selected(hwnd, id);
    unsafe {
        SendDlgItemMessageW(hwnd, id, CB_RESETCONTENT, WPARAM(0), LPARAM(0));
    }
    for choice in choices {
        add_choice(hwnd, id, choice.as_ref())?;
    }
    select(hwnd, id, index);
    Ok(())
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
fn choice<T: Copy>(hwnd: HWND, id: i32, choices: &[(T, &str, &str)]) -> Option<T> {
    choices.get(selected(hwnd, id)).map(|entry| entry.0)
}
fn update_duration_enabled(hwnd: HWND) -> Result<()> {
    let enabled =
        choice(hwnd, AFTER_CAPTURE, &AFTER_CAPTURE_CHOICES) == Some(AfterCapture::Preview);
    unsafe {
        for id in [PREVIEW_DURATION_LABEL, PREVIEW_DURATION] {
            let _ = EnableWindow(GetDlgItem(Some(hwnd), id)?, enabled);
        }
    }
    Ok(())
}
fn read_duration(hwnd: HWND) -> Result<Option<u32>> {
    let edit = unsafe { GetDlgItem(Some(hwnd), PREVIEW_DURATION)? };
    let mut text = vec![0; unsafe { GetWindowTextLengthW(edit) } as usize + 1];
    let len = unsafe { GetWindowTextW(edit, &mut text) } as usize;
    let value = String::from_utf16_lossy(&text[..len]);
    Ok(value.parse::<u32>().ok().filter(|ms| {
        value.bytes().all(|digit| digit.is_ascii_digit()) && (1..=MAX_PREVIEW_MS).contains(ms)
    }))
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
