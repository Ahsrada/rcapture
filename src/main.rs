#![windows_subsystem = "windows"]

mod bitmap;
mod dialog;
mod editor;
mod model;
mod render;
mod settings;
mod shortcut;
mod ui;

use std::cell::RefCell;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::DwmFlush, Gdi::*},
        System::{Com::*, LibraryLoader::GetModuleHandleW},
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
    core::{Error, HSTRING, Result, w},
};

use bitmap::Bitmap;
use editor::{Action, Editor};
use settings::{Language, Settings};
use shortcut::Shortcut;
use ui::{Layout, RectExt};

const TRAY: u32 = WM_APP + 1;
const SHOW_EDITOR: u32 = WM_APP + 2;
const CLEAR_NOTICE: usize = 1;

struct Capture {
    screen: Bitmap,
    origin: Option<POINT>,
    cursor: POINT,
    restore: bool,
}

struct App {
    window: HWND,
    overlay: HWND,
    tray: NOTIFYICONDATAW,
    tray_active: bool,
    taskbar_created: u32,
    settings: Settings,
    shortcut: Option<Shortcut>,
    shortcut_label: Option<String>,
    capture: Option<Capture>,
    editor: Editor,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn refresh(hwnd: HWND) {
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

fn error_box(owner: Option<HWND>, error: Error) {
    unsafe {
        MessageBoxW(
            owner,
            &HSTRING::from(error.to_string()),
            w!("RCapture"),
            MB_ICONERROR,
        );
    }
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if let Err(e) = CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok() {
            return error_box(None, e);
        }
        if let Err(e) = run() {
            error_box(None, e);
        }
        CoUninitialize();
    }
}

fn run() -> Result<()> {
    unsafe {
        let start_hidden = std::env::args_os().skip(1).any(|arg| arg == "--tray");
        if let Ok(existing) = FindWindowW(w!("RCapture.Editor"), w!("RCapture")) {
            if !start_hidden {
                PostMessageW(Some(existing), SHOW_EDITOR, WPARAM(0), LPARAM(0))?;
            }
            return Ok(());
        }
        let settings = Settings::load().unwrap_or_else(|error| {
            error_box(None, error);
            Settings::default()
        });
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let icon = ui::app_icon(instance)?;
        let class = WNDCLASSW {
            hInstance: instance,
            hIcon: icon,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: w!("RCapture.Editor"),
            lpfnWndProc: Some(window_proc),
            style: CS_DBLCLKS | CS_HREDRAW | CS_VREDRAW,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(Error::from_thread());
        }
        let dpi = GetDpiForSystem() as i32;
        let w = (1040 * dpi / 96).min(GetSystemMetrics(SM_CXSCREEN) * 9 / 10);
        let h = (740 * dpi / 96).min(GetSystemMetrics(SM_CYSCREEN) * 9 / 10);
        let window = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class.lpszClassName,
            w!("RCapture"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            (GetSystemMetrics(SM_CXSCREEN) - w) / 2,
            (GetSystemMetrics(SM_CYSCREEN) - h) / 2,
            w,
            h,
            None,
            None,
            Some(instance),
            None,
        )?;
        let overlay = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class.lpszClassName,
            &HSTRING::from(overlay_title(settings.lang)),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )?;
        let mut editor = Editor::new(window)?;
        editor.lang = settings.lang;
        let shortcut = Shortcut::install(window, settings.hotkey, 1);
        let shortcut_label = shortcut.as_ref().map(|_| settings.hotkey.to_string());
        let mut tray = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: TRAY,
            hIcon: icon,
            ..Default::default()
        };
        set_tip(&mut tray, settings.lang, shortcut_label.as_deref());
        let tray_active = Shell_NotifyIconW(NIM_ADD, &tray).as_bool();
        let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
        APP.set(Some(App {
            window,
            overlay,
            tray,
            tray_active,
            taskbar_created,
            settings,
            shortcut,
            shortcut_label,
            capture: None,
            editor,
        }));
        if !start_hidden || !tray_active {
            let _ = ShowWindow(window, SW_SHOW);
        }
        let mut msg = MSG::default();
        loop {
            let result = GetMessageW(&mut msg, None, 0, 0).0;
            if result <= 0 {
                break;
            }
            if msg.message == WM_KEYDOWN
                && APP.with_borrow_mut(|state| {
                    let Some(app) = state else { return false };
                    if msg.hwnd != app.editor.input {
                        return false;
                    }
                    let key = msg.wParam.0;
                    let command = GetKeyState(VK_CONTROL.0 as i32) < 0
                        && (matches!(key as u8, b'S' | b'N') || key == VK_OEM_COMMA.0 as usize);
                    if command || key == VK_RETURN.0 as usize || key == VK_ESCAPE.0 as usize {
                        let result = app
                            .editor
                            .finish_text(key != VK_ESCAPE.0 as usize)
                            .and_then(|()| {
                                if !command {
                                    Ok(())
                                } else if key as u8 == b'N' {
                                    app.start_capture()
                                } else if key == VK_OEM_COMMA.0 as usize {
                                    app.open_settings()
                                } else {
                                    app.editor.act(Action::Save)
                                }
                            });
                        if let Err(e) = result {
                            error_box(Some(window), e);
                        }
                        return true;
                    }
                    false
                })
            {
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if let Some(app) = APP.take() {
            drop(app.shortcut);
            let _ = Shell_NotifyIconW(NIM_DELETE, &app.tray);
            let _ = DestroyWindow(overlay);
            let _ = DestroyWindow(window);
            let _ = DestroyIcon(icon);
        }
    }
    Ok(())
}

fn overlay_title(lang: Language) -> &'static str {
    lang.t("RCapture · Select a region", "RCapture 영역 선택")
}

fn set_tip(tray: &mut NOTIFYICONDATAW, lang: Language, shortcut: Option<&str>) {
    let capture = lang.t("New capture", "새 캡처");
    let mut title = format!("RCapture  ·  {capture}");
    if let Some(keys) = shortcut {
        title.push_str(&format!(" ({keys})"));
    }
    tray.szTip.fill(0);
    for (out, ch) in tray.szTip.iter_mut().zip(title.encode_utf16()) {
        *out = ch;
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    let handled = APP.with(|cell| {
        // Win32 can dispatch nested messages during a dialog or a focus change.
        let Ok(mut state) = cell.try_borrow_mut() else {
            return false;
        };
        let Some(app) = state.as_mut() else {
            return false;
        };
        match app.message(hwnd, msg, wp, lp) {
            Ok(handled) => handled,
            Err(error) => {
                error_box(Some(app.window), error);
                true
            }
        }
    });
    if handled {
        LRESULT(0)
    } else {
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }
}

impl App {
    fn open_settings(&mut self) -> Result<()> {
        if self.capture.is_some() || self.editor.dragging() {
            return Ok(());
        }
        self.editor.finish_text(true)?;
        dialog::show(self)?;
        refresh(self.window);
        Ok(())
    }

    fn apply_settings(&mut self, next: Settings) -> Result<()> {
        // Register first so a conflict or a failed write leaves the old shortcut active.
        let change = next.hotkey != self.settings.hotkey || self.shortcut.is_none();
        let replacement = if change {
            let id = self.shortcut.as_ref().map_or(1, |current| 3 - current.id());
            let new = Shortcut::install(self.window, next.hotkey, id).ok_or_else(|| {
                Error::new(
                    E_FAIL,
                    next.lang.t(
                        "This shortcut is unavailable. Choose a different combination.",
                        "이 단축키는 사용할 수 없습니다. 다른 조합을 선택하세요.",
                    ),
                )
            })?;
            Some(new)
        } else {
            None
        };
        next.save(self.settings)?;
        if let Some(new) = replacement {
            self.shortcut = Some(new);
            self.shortcut_label = Some(next.hotkey.to_string());
        }
        self.settings = next;
        self.editor.lang = next.lang;
        self.editor.notice = "";
        set_tip(&mut self.tray, next.lang, self.shortcut_label.as_deref());
        unsafe {
            let _ = SetWindowTextW(self.overlay, &HSTRING::from(overlay_title(next.lang)));
            let _ = Shell_NotifyIconW(NIM_MODIFY, &self.tray);
        }
        Ok(())
    }

    fn show(&self) {
        unsafe {
            let _ = ShowWindow(
                self.window,
                if IsIconic(self.window).as_bool() {
                    SW_RESTORE
                } else {
                    SW_SHOW
                },
            );
            let _ = SetForegroundWindow(self.window);
            if self.editor.editing_text() {
                let _ = SetFocus(Some(self.editor.input));
            }
            refresh(self.window);
        }
    }

    fn start_capture(&mut self) -> Result<()> {
        if self.capture.is_some() || self.editor.dragging() {
            return Ok(());
        }
        self.editor.finish_text(true)?;
        if !self.editor.may_discard()? {
            return Ok(());
        }
        unsafe {
            let restore = IsWindowVisible(self.window).as_bool();
            let _ = ShowWindow(self.window, SW_HIDE);
            let _ = DwmFlush();
            let result = (|| {
                let (screen, x, y) = Bitmap::capture()?;
                let (w, h) = (screen.width as i32, screen.height as i32);
                self.capture = Some(Capture {
                    screen,
                    origin: None,
                    cursor: POINT::default(),
                    restore,
                });
                SetWindowPos(self.overlay, Some(HWND_TOPMOST), x, y, w, h, SWP_SHOWWINDOW)?;
                let _ = SetForegroundWindow(self.overlay);
                refresh(self.overlay);
                Ok(())
            })();
            if result.is_err() {
                self.capture = None;
                self.show();
            }
            result
        }
    }

    fn finish_capture(&mut self, commit: bool) {
        let Some(capture) = self.capture.take() else {
            return;
        };
        unsafe {
            let _ = ReleaseCapture();
            let _ = ShowWindow(self.overlay, SW_HIDE);
        }
        if commit && let Some(r) = capture.region() {
            self.editor.load(capture.screen.crop(
                r.left as _,
                r.top as _,
                r.width() as _,
                r.height() as _,
            ));
            self.show();
        } else if capture.restore {
            self.show();
        }
    }

    fn tray_menu(&mut self) -> Result<()> {
        unsafe {
            let menu = CreatePopupMenu()?;
            let lang = self.settings.lang;
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                1,
                &HSTRING::from(lang.t("New capture", "새 캡처")),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                2,
                &HSTRING::from(lang.t("Open editor", "편집기 열기")),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                4,
                &HSTRING::from(lang.t("Settings", "설정")),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            let _ = AppendMenuW(menu, MF_STRING, 3, &HSTRING::from(lang.t("Exit", "종료")));
            let mut pos = POINT::default();
            let _ = GetCursorPos(&mut pos);
            let _ = SetForegroundWindow(self.window);
            let id = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                pos.x,
                pos.y,
                None,
                self.window,
                None,
            )
            .0;
            let _ = DestroyMenu(menu);
            let _ = PostMessageW(Some(self.window), WM_NULL, WPARAM(0), LPARAM(0));
            match id {
                1 => self.start_capture()?,
                2 => self.show(),
                3 => self.quit()?,
                4 => self.open_settings()?,
                _ => {}
            }
        }
        Ok(())
    }

    fn quit(&mut self) -> Result<()> {
        self.editor.finish_text(true)?;
        if self.editor.doc.modified() {
            self.show();
        }
        if self.editor.may_discard()? {
            unsafe {
                PostQuitMessage(0);
            }
        }
        Ok(())
    }

    fn message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Result<bool> {
        let p = POINT {
            x: lp.0 as i16 as i32,
            y: (lp.0 >> 16) as i16 as i32,
        };
        if hwnd == self.overlay {
            let Some(c) = self.capture.as_mut() else {
                return Ok(false);
            };
            match msg {
                WM_PAINT => ui::paint(hwnd, |dc, _| ui::overlay(dc, c, hwnd, self.settings.lang)),
                WM_SETCURSOR => ui::cursor(IDC_CROSS),
                WM_LBUTTONDOWN => {
                    c.origin = Some(p);
                    c.cursor = p;
                    unsafe {
                        SetCapture(hwnd);
                    }
                    refresh(hwnd);
                }
                WM_MOUSEMOVE | WM_LBUTTONUP if c.origin.is_some() => {
                    c.cursor = p;
                    if msg == WM_LBUTTONUP {
                        self.finish_capture(true);
                    } else {
                        refresh(hwnd);
                    }
                }
                WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => self.finish_capture(false),
                WM_RBUTTONDOWN | WM_CLOSE | WM_CANCELMODE | WM_DISPLAYCHANGE
                | WM_CAPTURECHANGED => self.finish_capture(false),
                WM_ACTIVATEAPP if wp.0 == 0 => self.finish_capture(false),
                _ => return Ok(false),
            }
            return Ok(true);
        }
        let e = &mut self.editor;
        let action = match msg {
            WM_PAINT => {
                let layout = Layout::new(hwnd, &e.base);
                let image_ok = e.render();
                ui::paint(hwnd, |dc, _| {
                    ui::editor(
                        dc,
                        &layout,
                        e,
                        self.tray.hIcon,
                        self.shortcut_label.as_deref(),
                        self.tray_active,
                    )
                });
                image_ok?;
                None
            }
            WM_GETMINMAXINFO => {
                unsafe {
                    let dpi = GetDpiForWindow(hwnd) as i32;
                    (*(lp.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT {
                        x: 700 * dpi / 96,
                        y: 540 * dpi / 96,
                    };
                }
                None
            }
            WM_DPICHANGED => {
                unsafe {
                    let r = &*(lp.0 as *const RECT);
                    SetWindowPos(
                        hwnd,
                        None,
                        r.left,
                        r.top,
                        r.width(),
                        r.height(),
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    )?;
                }
                e.layout_input()?;
                refresh(hwnd);
                None
            }
            WM_SIZE if wp.0 == SIZE_MINIMIZED as usize && self.tray_active => {
                unsafe {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
                None
            }
            WM_SIZE => {
                e.layout_input()?;
                None
            }
            WM_COMMAND if lp.0 == e.input.0 as isize && (wp.0 >> 16) as u32 == EN_CHANGE => {
                e.preview_text()?;
                None
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => e.down(p, msg == WM_LBUTTONDBLCLK)?,
            WM_MOUSEMOVE => {
                e.motion(p);
                None
            }
            WM_LBUTTONUP => {
                e.up(p);
                None
            }
            WM_CAPTURECHANGED | WM_CANCELMODE => {
                e.cancel_drag();
                None
            }
            WM_KEYDOWN => e.key(wp.0),
            WM_CLOSE if self.tray_active => {
                e.cancel_drag();
                unsafe {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
                None
            }
            WM_CLOSE => {
                self.quit()?;
                None
            }
            SHOW_EDITOR => {
                if self.capture.is_none() {
                    self.show();
                }
                None
            }
            WM_HOTKEY
                if self
                    .shortcut
                    .as_ref()
                    .is_some_and(|s| wp.0 == s.id() as usize) =>
            {
                Some(Action::Capture)
            }
            WM_TIMER if wp.0 == CLEAR_NOTICE => {
                unsafe {
                    let _ = KillTimer(Some(hwnd), CLEAR_NOTICE);
                }
                e.notice = "";
                refresh(hwnd);
                None
            }
            TRAY => {
                match lp.0 as u32 {
                    WM_LBUTTONUP => self.start_capture()?,
                    WM_RBUTTONUP => self.tray_menu()?,
                    _ => {}
                }
                None
            }
            _ if msg == self.taskbar_created && msg != 0 => {
                self.tray_active = unsafe { Shell_NotifyIconW(NIM_ADD, &self.tray).as_bool() };
                if !self.tray_active && self.capture.is_none() {
                    self.show();
                }
                None
            }
            _ => return Ok(false),
        };
        if let Some(action) = action {
            match action {
                Action::Capture => self.start_capture()?,
                Action::Settings => self.open_settings()?,
                _ => self.editor.act(action)?,
            }
        }
        Ok(true)
    }
}

impl Capture {
    fn region(&self) -> Option<RECT> {
        let a = self.origin?;
        let x = self.cursor.x.clamp(0, self.screen.width as i32 - 1);
        let y = self.cursor.y.clamp(0, self.screen.height as i32 - 1);
        let r = RECT {
            left: x.min(a.x),
            top: y.min(a.y),
            right: x.max(a.x) + 1,
            bottom: y.max(a.y) + 1,
        };
        (r.width() >= 2 && r.height() >= 2).then_some(r)
    }
}

#[test]
fn reverse_drag_includes_both_screen_edges() {
    let mut capture = Capture {
        screen: Bitmap {
            width: 120,
            height: 80,
            ..Default::default()
        },
        origin: Some(POINT { x: 119, y: 79 }),
        cursor: POINT { x: -1, y: 0 },
        restore: false,
    };
    let region = capture.region().unwrap();
    assert_eq!(
        (region.left, region.top, region.width(), region.height()),
        (0, 0, 120, 80)
    );
    capture.cursor = capture.origin.unwrap();
    assert!(capture.region().is_none());
}
