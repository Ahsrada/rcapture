#![windows_subsystem = "windows"]

mod bitmap;
mod capture;
mod dialog;
mod editor;
mod model;
mod render;
mod settings;
mod shortcut;
mod targets;
mod ui;

use std::{
    cell::{Cell, RefCell},
    sync::LazyLock,
};
use windows::{
    Wdk::System::SystemServices::RtlGetVersion,
    Win32::{
        Foundation::*,
        Graphics::{Dwm::DwmFlush, Gdi::*},
        System::{Com::*, LibraryLoader::GetModuleHandleW, SystemInformation::OSVERSIONINFOW},
        UI::{
            Controls::{
                Dialogs::{
                    CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW, CommDlgExtendedError,
                },
                WM_MOUSELEAVE,
            },
            HiDpi::*,
            Input::{Ime::ImmGetVirtualKey, KeyboardAndMouse::*},
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
    core::{Error, HSTRING, PCWSTR, Result, w},
};

use bitmap::Bitmap;
use capture::{Button, Capture, Mode};
use editor::{Action, Editor, Notice};
use settings::{AfterCapture, Language, Settings};
use shortcut::Shortcut;
use ui::RectExt;

const TRAY: u32 = WM_APP + 1;
const SHOW_EDITOR: u32 = WM_APP + 2;
const CLEAR_NOTICE: usize = 1;
const EDITOR_CLASS: PCWSTR = w!("RCapture.Editor");
static TASKBAR_CREATED: LazyLock<u32> =
    LazyLock::new(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });

enum CaptureEnd {
    Cancel,
    OpenEditor,
    Image(RECT),
}

struct App {
    window: HWND,
    overlay: HWND,
    icon: HICON,
    tray: NOTIFYICONDATAW,
    tray_active: bool,
    settings: Settings,
    shortcut: Option<Shortcut>,
    shortcut_label: Option<String>,
    capture: Option<Capture>,
    preview: Option<ui::Preview>,
    editor: Editor,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static THEME_CHANGED: Cell<bool> = const { Cell::new(false) };
    static TRAY_LOST: Cell<bool> = const { Cell::new(false) };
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
        if let Ok(existing) = FindWindowW(EDITOR_CLASS, w!("RCapture")) {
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
        let icon = ui::app_icon(instance, GetSystemMetrics(SM_CXICON))?;
        let small_icon = ui::app_icon(instance, GetSystemMetrics(SM_CXSMICON))?;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            hInstance: instance,
            hIcon: *icon,
            hIconSm: *small_icon,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: EDITOR_CLASS,
            lpfnWndProc: Some(window_proc),
            style: CS_DBLCLKS | CS_HREDRAW | CS_VREDRAW,
            ..Default::default()
        };
        if RegisterClassExW(&class) == 0 {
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
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED,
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
        let input = editor.input;
        editor.lang = settings.lang;
        editor.set_theme(settings.theme);
        let shortcut = Shortcut::install(window, settings.hotkey, 1);
        let shortcut_label = shortcut.as_ref().map(|_| settings.hotkey.to_string());
        let mut tray = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: TRAY,
            hIcon: *small_icon,
            ..Default::default()
        };
        set_tip(&mut tray, settings.lang, shortcut_label.as_deref());
        let tray_active = settings.show_tray && Shell_NotifyIconW(NIM_ADD, &tray).as_bool();
        let show_editor =
            !start_hidden || !tray_active && (settings.show_tray || shortcut.is_none());
        APP.set(Some(App {
            window,
            overlay,
            icon: *icon,
            tray,
            tray_active,
            settings,
            shortcut,
            shortcut_label,
            capture: None,
            preview: None,
            editor,
        }));
        if show_editor {
            let _ = ShowWindow(window, SW_SHOW);
        }
        let mut msg = MSG::default();
        loop {
            let result = GetMessageW(&mut msg, None, 0, 0).0;
            if result <= 0 {
                break;
            }
            if msg.message == WM_KEYDOWN
                && msg.hwnd == input
                && matches!(VIRTUAL_KEY(msg.wParam.0 as u16), VK_RETURN | VK_ESCAPE)
            {
                APP.with_borrow_mut(|state| {
                    if let Some(app) = state
                        && let Err(e) = app.editor.finish_text(msg.wParam.0 == VK_RETURN.0 as usize)
                    {
                        error_box(Some(window), e);
                    }
                });
                continue;
            }
            if msg.message == WM_KEYDOWN && (msg.hwnd == window || msg.hwnd == overlay) {
                msg.wParam.0 = editor_key(&msg);
            } else {
                let _ = TranslateMessage(&msg);
            }
            DispatchMessageW(&msg);
        }
        if let Some(app) = APP.take() {
            drop(app.preview);
            drop(app.shortcut);
            if app.tray_active {
                let _ = Shell_NotifyIconW(NIM_DELETE, &app.tray);
            }
            let _ = DestroyWindow(overlay);
            let _ = DestroyWindow(window);
        }
    }
    Ok(())
}

// Normalize shortcuts for the editor and capture overlay, never the text field.
fn editor_key(msg: &MSG) -> usize {
    if msg.wParam.0 != VK_PROCESSKEY.0 as usize {
        return msg.wParam.0;
    }
    // ImmGetVirtualKey must run before TranslateMessage.
    let key = unsafe { ImmGetVirtualKey(msg.hwnd) };
    if key != 0 && key != u32::from(VK_PROCESSKEY.0) {
        return key as usize;
    }
    let scan = ((msg.lParam.0 >> 16) & 0xff) as u32;
    unsafe { MapVirtualKeyW(scan, MAPVK_VSC_TO_VK) as usize }
}

fn overlay_title(lang: Language) -> &'static str {
    lang.t("RCapture · Capture", "RCapture 화면 캡처")
}

fn choose_color(owner: HWND, initial: u32, lang: Language) -> Result<Option<u32>> {
    // The native picker requires space for 16 COLORREFs even for a single swatch.
    let mut colors = [COLORREF(0xffffff); 16];
    colors[0] = ui::rgb(initial);
    let mut picker = CHOOSECOLORW {
        lStructSize: size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: owner,
        rgbResult: colors[0],
        lpCustColors: colors.as_mut_ptr(),
        Flags: CC_RGBINIT | CC_FULLOPEN,
        ..Default::default()
    };
    if unsafe { ChooseColorW(&mut picker) }.as_bool() {
        Ok(Some(picker.rgbResult.0.swap_bytes() >> 8))
    } else if unsafe { CommDlgExtendedError() }.0 == 0 {
        Ok(None)
    } else {
        Err(Error::new(
            E_FAIL,
            lang.t(
                "Could not open the color picker.",
                "색상 선택 창을 열 수 없습니다.",
            ),
        ))
    }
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
    if msg == WM_CTLCOLOREDIT
        && let Some(palette) = APP.with(|cell| {
            let state = cell.try_borrow().ok()?;
            let app = state.as_ref()?;
            (hwnd == app.window && lp.0 == app.editor.input.0 as isize)
                .then_some(app.editor.palette)
        })
    {
        unsafe {
            let dc = HDC(wp.0 as _);
            SetTextColor(dc, ui::rgb(palette.ink));
            SetBkColor(dc, ui::rgb(palette.surface));
            SetDCBrushColor(dc, ui::rgb(palette.surface));
            return LRESULT(GetStockObject(DC_BRUSH).0 as isize);
        }
    }
    let handled = APP.with(|cell| {
        // A native dialog runs its own message loop while App is borrowed.
        // Coalesce system changes until the outer handler regains control.
        let Ok(mut state) = cell.try_borrow_mut() else {
            if matches!(msg, WM_SETTINGCHANGE | WM_THEMECHANGED) {
                THEME_CHANGED.set(true);
            } else if msg != 0 && msg == *TASKBAR_CREATED {
                TRAY_LOST.set(true);
            }
            return false;
        };
        let Some(app) = state.as_mut() else {
            return false;
        };
        let handled = match app.message(hwnd, msg, wp, lp) {
            Ok(handled) => handled,
            Err(error) => {
                error_box(Some(app.window), error);
                true
            }
        };
        if app.preview.is_some() && app.editor.latest_capture_changed() {
            // The popup shares its thumbnail with the latest history entry.
            app.preview = None;
        }
        if THEME_CHANGED.take() && app.settings.theme == settings::Theme::System {
            app.editor.set_theme(app.settings.theme);
            if let Some(preview) = &app.preview {
                refresh(preview.hwnd);
            }
            if app.capture.is_some() {
                refresh(app.overlay);
            }
        }
        if TRAY_LOST.take() && app.settings.show_tray {
            app.update_tray();
            if !app.tray_active && app.capture.is_none() {
                app.show();
            }
        }
        handled
    });
    if handled {
        LRESULT(0)
    } else {
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }
}

impl App {
    fn open_dialog(&mut self, action: Action) -> Result<()> {
        if self.capture.is_some() || self.editor.dragging() {
            return Ok(());
        }
        self.preview = None;
        self.editor.finish_text(true)?;
        dialog::show(self, action)?;
        self.editor.set_theme(self.settings.theme);
        refresh(self.window);
        Ok(())
    }

    fn apply_settings(&mut self, next: Settings) -> Result<()> {
        // Register first so a conflict or a failed write leaves the old shortcut active.
        let change = next.hotkey != self.settings.hotkey;
        let replacement = if change || self.shortcut.is_none() {
            let id = self.shortcut.as_ref().map_or(1, |current| 3 - current.id());
            Shortcut::install(self.window, next.hotkey, id)
        } else {
            None
        };
        if change && replacement.is_none() {
            return Err(Error::new(
                E_FAIL,
                next.lang.t(
                    "This shortcut is unavailable. Choose a different combination.",
                    "이 단축키는 사용할 수 없습니다. 다른 조합을 선택하세요.",
                ),
            ));
        }
        next.save(self.settings)?;
        if let Some(new) = replacement {
            self.shortcut = Some(new);
            self.shortcut_label = Some(next.hotkey.to_string());
        }
        self.settings = next;
        self.editor.lang = next.lang;
        self.editor.notice = None;
        set_tip(&mut self.tray, next.lang, self.shortcut_label.as_deref());
        unsafe {
            let _ = SetWindowTextW(self.overlay, &HSTRING::from(overlay_title(next.lang)));
        }
        self.update_tray();
        Ok(())
    }

    fn update_tray(&mut self) {
        unsafe {
            if self.settings.show_tray {
                self.tray_active = (self.tray_active
                    && Shell_NotifyIconW(NIM_MODIFY, &self.tray).as_bool())
                    || Shell_NotifyIconW(NIM_ADD, &self.tray).as_bool();
            } else if self.tray_active {
                let _ = Shell_NotifyIconW(NIM_DELETE, &self.tray);
                self.tray_active = false;
            }
        }
    }

    fn show(&mut self) {
        self.preview = None;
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

    fn capture_screen(&self, editor_visible: bool) -> Result<(Bitmap, i32, i32)> {
        if !editor_visible {
            return Bitmap::capture();
        }
        unsafe {
            // Older builds interpret EXCLUDEFROMCAPTURE as a black rectangle.
            let mut os = OSVERSIONINFOW {
                dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
                ..Default::default()
            };
            if RtlGetVersion(&mut os).is_ok()
                && os.dwBuildNumber >= 19041
                && SetWindowDisplayAffinity(self.window, WDA_EXCLUDEFROMCAPTURE).is_ok()
            {
                let result = DwmFlush().and_then(|_| Bitmap::capture());
                SetWindowDisplayAffinity(self.window, WDA_NONE)?;
                if result.is_ok() {
                    return result;
                }
            }
            let _ = ShowWindow(self.window, SW_HIDE);
            let _ = DwmFlush();
            Bitmap::capture()
        }
    }

    fn start_capture(&mut self) -> Result<()> {
        if self.capture.is_some() || self.editor.dragging() {
            return Ok(());
        }
        unsafe {
            let mut pointer = POINT::default();
            let _ = GetCursorPos(&mut pointer);
            self.editor.finish_text(true)?;
            let editor_visible =
                IsWindowVisible(self.window).as_bool() && !IsIconic(self.window).as_bool();
            // A visible editor already requires a compositor flush in capture_screen.
            if self.preview.take().is_some() && !editor_visible {
                let _ = DwmFlush();
            }
            let result = (|| {
                let snapshot = self.capture_screen(editor_visible)?;
                let (_, x, y) = snapshot;
                let capture = Capture::new(snapshot, pointer, self.window, self.overlay);
                capture.present(self.overlay, x, y, self.settings.lang, self.editor.palette)?;
                self.capture = Some(capture);
                let _ = SetForegroundWindow(self.overlay);
                Ok(())
            })();
            // The legacy path hides the editor only until the overlay covers it.
            if editor_visible && !IsWindowVisible(self.window).as_bool() {
                let _ = ShowWindow(self.window, SW_SHOWNA);
            }
            if result.is_err() {
                let _ = ShowWindow(self.overlay, SW_HIDE);
            }
            result
        }
    }

    fn finish_capture(&mut self, end: CaptureEnd) {
        let Some(capture) = self.capture.take() else {
            return;
        };
        unsafe {
            let _ = ReleaseCapture();
        }
        let captured_at = match end {
            CaptureEnd::Cancel => None,
            CaptureEnd::OpenEditor => {
                self.show();
                None
            }
            CaptureEnd::Image(r) => {
                let pointer = capture.guide.screen_point(capture.cursor);
                self.editor
                    .load(capture.into_image(r), self.settings.default_tool);
                if self.settings.after_capture == AfterCapture::Editor {
                    self.show();
                }
                Some(pointer)
            }
        };
        unsafe {
            let _ = ShowWindow(self.overlay, SW_HIDE);
        }
        let Some(pointer) = captured_at else {
            return;
        };
        // A fresh capture has no annotations. Publish it before preparing any UI.
        if self.editor.base.copy(self.window).is_err() {
            if self.settings.after_capture != AfterCapture::Editor {
                self.show();
            }
            self.editor.notify(Notice::CopyFailed);
        } else if self.settings.after_capture == AfterCapture::Preview {
            self.editor.prepare_capture_preview();
            self.preview =
                ui::Preview::show(pointer, &self.editor.base, self.settings.preview_ms).ok();
        }
    }

    fn tray_menu(&mut self) -> Result<()> {
        self.preview = None;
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
                4 => self.open_dialog(Action::Settings)?,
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
        if let Some(preview) = &mut self.preview
            && hwnd == preview.hwnd
        {
            match msg {
                WM_PAINT => preview.paint(
                    self.editor.history_preview(0),
                    self.icon,
                    self.settings.lang,
                    self.editor.palette,
                ),
                WM_MOUSEMOVE => preview.hover(p),
                WM_MOUSELEAVE => {
                    if !preview.resume() {
                        self.preview = None;
                    }
                }
                WM_TIMER => {
                    if !preview.tick() {
                        self.preview = None;
                    }
                }
                WM_LBUTTONUP => {
                    let open = !preview.close_button().contains(p);
                    self.preview = None;
                    if open {
                        self.editor.finish_text(true)?;
                        self.editor.act(Action::RestoreHistory(0))?;
                        self.show();
                    }
                }
                WM_CLOSE | WM_DISPLAYCHANGE | WM_DPICHANGED => self.preview = None,
                _ => return Ok(false),
            }
            return Ok(true);
        }
        if hwnd != self.overlay && hwnd != self.window {
            return Ok(false);
        }
        if hwnd == self.overlay {
            let Some(c) = self.capture.as_mut() else {
                return Ok(false);
            };
            let shift = || unsafe { GetKeyState(VK_SHIFT.0.into()) < 0 };
            let key = VIRTUAL_KEY(wp.0 as u16);
            let region = c.region;
            let hover = c.hover;
            let redraw = |c: &Capture, toolbar_changed| {
                ui::overlay_damage(c, region, toolbar_changed, |area| unsafe {
                    let _ = InvalidateRect(Some(hwnd), Some(&area), false);
                });
            };
            match msg {
                WM_PAINT => ui::paint_overlay(hwnd, c, self.settings.lang, self.editor.palette),
                WM_SETCURSOR => ui::cursor(c.pointer_icon()),
                WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                    if c.down(p, shift()) {
                        unsafe {
                            SetCapture(hwnd);
                        }
                        redraw(c, true);
                    } else if c.hover == Some(Button::OpenEditor) {
                        self.finish_capture(CaptureEnd::OpenEditor);
                    } else {
                        refresh(hwnd);
                    }
                }
                WM_MOUSEMOVE => {
                    c.update(p, shift());
                    redraw(c, hover != c.hover);
                    ui::cursor(c.pointer_icon());
                }
                WM_LBUTTONUP if c.origin.is_some() => {
                    c.update(p, shift());
                    let end = c.region.map_or(CaptureEnd::Cancel, CaptureEnd::Image);
                    self.finish_capture(end);
                }
                WM_KEYDOWN if key == VK_RETURN && shift() => {
                    let all = c.bounds();
                    self.finish_capture(CaptureEnd::Image(all));
                }
                WM_KEYDOWN if key == VK_E && c.origin.is_none() => {
                    self.finish_capture(CaptureEnd::OpenEditor);
                }
                WM_KEYDOWN if key == VK_ESCAPE => self.finish_capture(CaptureEnd::Cancel),
                WM_KEYDOWN | WM_KEYUP if key == VK_SHIFT => {
                    c.update(c.cursor, msg == WM_KEYDOWN);
                    redraw(c, hover != c.hover);
                }
                WM_KEYDOWN => {
                    if let Some(mode) = Mode::key(key) {
                        c.set_mode(mode, shift());
                        ui::cursor(c.pointer_icon());
                        refresh(hwnd);
                    }
                }
                WM_RBUTTONDOWN | WM_CLOSE | WM_CANCELMODE | WM_DISPLAYCHANGE
                | WM_CAPTURECHANGED => self.finish_capture(CaptureEnd::Cancel),
                WM_ACTIVATEAPP if wp.0 == 0 => self.finish_capture(CaptureEnd::Cancel),
                _ => return Ok(false),
            }
            return Ok(true);
        }
        let e = &mut self.editor;
        let action = match msg {
            WM_SETTINGCHANGE | WM_THEMECHANGED => {
                THEME_CHANGED.set(true);
                return Ok(false);
            }
            WM_PAINT => {
                let layout = e.layout();
                let image_ok = e.render();
                ui::paint(hwnd, |dc, _| {
                    ui::editor(
                        dc,
                        &layout,
                        e,
                        self.icon,
                        self.shortcut_label.as_deref(),
                        self.tray_active,
                        self.settings.custom_color,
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
            WM_MBUTTONDOWN | WM_MBUTTONDBLCLK => {
                e.begin_pan(p, true);
                None
            }
            WM_MBUTTONUP => {
                e.end_pan(p, true);
                None
            }
            WM_MOUSEWHEEL => {
                let mut at = p;
                if unsafe { ScreenToClient(hwnd, &mut at) }.as_bool() {
                    e.wheel(at, (wp.0 >> 16) as i16 as i32);
                }
                None
            }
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
            WM_KEYDOWN | WM_KEYUP if matches!(VIRTUAL_KEY(wp.0 as u16), VK_SPACE | VK_SHIFT) => {
                if msg == WM_KEYUP || lp.0 & (1 << 30) == 0 {
                    e.modifier_changed(VIRTUAL_KEY(wp.0 as u16), msg == WM_KEYDOWN);
                }
                None
            }
            WM_KEYDOWN => e.key(wp.0),
            WM_KILLFOCUS => {
                e.cancel_drag();
                None
            }
            WM_CLOSE => {
                e.cancel_drag();
                unsafe {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
                None
            }
            SHOW_EDITOR => {
                if self.capture.is_some() {
                    self.finish_capture(CaptureEnd::OpenEditor);
                } else {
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
                let key = self.settings.hotkey;
                let focused = unsafe { GetForegroundWindow() } == self.window;
                if focused && e.editing_text() {
                    None
                } else if focused && key.modifiers == 0 && key.key == u32::from(VK_F1.0) {
                    Some(Action::Help)
                } else {
                    Some(Action::Capture)
                }
            }
            WM_TIMER if wp.0 == CLEAR_NOTICE => {
                unsafe {
                    let _ = KillTimer(Some(hwnd), CLEAR_NOTICE);
                }
                e.notice = None;
                refresh(hwnd);
                None
            }
            TRAY if self.tray_active => {
                match lp.0 as u32 {
                    WM_LBUTTONUP if self.capture.is_none() => self.show(),
                    WM_RBUTTONUP => self.tray_menu()?,
                    _ => {}
                }
                None
            }
            _ if msg != 0 && msg == *TASKBAR_CREATED => {
                TRAY_LOST.set(true);
                None
            }
            _ => return Ok(false),
        };
        if let Some(action) = action {
            match action {
                Action::Capture => self.start_capture()?,
                Action::Settings | Action::Help => self.open_dialog(action)?,
                Action::Copy | Action::Save | Action::RemoveHistory(0) => {
                    self.preview = None;
                    self.editor.act(action)?;
                }
                Action::CustomColor => {
                    if msg != WM_LBUTTONDBLCLK
                        && let Some(color) = self.settings.custom_color
                    {
                        self.editor.select_swatch(color);
                        return Ok(true);
                    }
                    self.preview = None;
                    let initial = self.settings.custom_color.unwrap_or(self.editor.color);
                    if let Some(color) = choose_color(hwnd, initial, self.settings.lang)? {
                        let next = Settings {
                            custom_color: Some(color),
                            ..self.settings
                        };
                        next.save(self.settings)?;
                        self.settings = next;
                        self.editor.act(Action::Color(color))?;
                        refresh(hwnd);
                    }
                }
                _ => self.editor.act(action)?,
            }
        }
        Ok(true)
    }
}
