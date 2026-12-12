use crate::{
    Bitmap, Capture,
    capture::{Button, Mode},
    editor::{Action, Editor, Notice, TOOLS, Tool},
    model::{Kind, Point},
    settings::Language,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{
            HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::*,
        },
    },
    core::{Owned, PCWSTR, Result, w},
};

mod preview;
mod theme;
pub use preview::Preview;
pub use theme::{Palette, theme_control, theme_title};

const INK: u32 = 0x182334;
const WHITE: u32 = 0xffffff;
const ACCENT: u32 = 0xe34239;
pub const COLORS: [u32; 6] = [0xf43e42, 0xff9c16, 0x0ba875, 0x2276ee, 0x9350e8, 0x202631];
pub const WIDTHS: [u8; 3] = [3, 6, 10];

pub trait RectExt {
    fn width(&self) -> i32;
    fn height(&self) -> i32;
    fn contains(&self, p: POINT) -> bool;
    fn inset(&self, n: i32) -> RECT;
}
impl RectExt for RECT {
    fn width(&self) -> i32 {
        self.right - self.left
    }
    fn height(&self) -> i32 {
        self.bottom - self.top
    }
    fn contains(&self, p: POINT) -> bool {
        p.x >= self.left && p.x < self.right && p.y >= self.top && p.y < self.bottom
    }
    fn inset(&self, n: i32) -> RECT {
        RECT {
            left: self.left + n,
            top: self.top + n,
            right: self.right - n,
            bottom: self.bottom - n,
        }
    }
}
fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

pub struct Layout {
    pub client: RECT,
    pub canvas: RECT,
    pub image: RECT,
    pub scale: f32,
    dpi: f32,
    history_len: usize,
    active: usize,
}
impl Layout {
    pub fn new(
        hwnd: HWND,
        b: &Bitmap,
        zoom: u16,
        focus: Point,
        history_len: usize,
        active: usize,
    ) -> Self {
        let mut client = RECT::default();
        let dpi = unsafe {
            let _ = GetClientRect(hwnd, &mut client);
            GetDpiForWindow(hwnd) as f32 / 96.0
        };
        let mut l = Self {
            client,
            canvas: RECT::default(),
            image: RECT::default(),
            scale: zoom as f32 / 100.,
            dpi,
            history_len,
            active,
        };
        if b.width > 0 {
            let left = l.px(76) + 1;
            let top = l.px(62) + 1;
            l.canvas = RECT {
                left,
                top,
                right: client.right.max(left),
                bottom: (client.bottom - l.px(56)).max(top),
            };
            let width = (b.width as f32 * l.scale).round().max(1.) as i32;
            let height = (b.height as f32 * l.scale).round().max(1.) as i32;
            let origin = |start: i32, end: i32, size: i32, at: f32| {
                if size <= end - start && zoom <= 100 {
                    start + (end - start - size) / 2
                } else {
                    let far = end - size;
                    ((start + end) / 2 - (at * l.scale).round() as i32)
                        .clamp(start.min(far), start.max(far))
                }
            };
            l.image = rect(
                origin(l.canvas.left, l.canvas.right, width, focus.x),
                origin(l.canvas.top, l.canvas.bottom, height, focus.y),
                width,
                height,
            );
        }
        l
    }

    pub fn px(&self, v: i32) -> i32 {
        (v as f32 * self.dpi).round() as i32
    }
    pub fn center(&self) -> POINT {
        POINT {
            x: (self.canvas.left + self.canvas.right) / 2,
            y: (self.canvas.top + self.canvas.bottom) / 2,
        }
    }
    pub fn on_image(&self, p: POINT) -> bool {
        self.canvas.contains(p) && self.image.contains(p)
    }
    pub fn can_pan(&self) -> bool {
        self.scale > 1.
            || self.image.width() > self.canvas.width()
            || self.image.height() > self.canvas.height()
    }
    pub fn screen(&self, p: Point) -> POINT {
        POINT {
            x: self.image.left + (p.x * self.scale).round() as i32,
            y: self.image.top + (p.y * self.scale).round() as i32,
        }
    }
    pub fn source(&self, p: POINT) -> Point {
        Point {
            x: (p.x - self.image.left) as f32 / self.scale,
            y: (p.y - self.image.top) as f32 / self.scale,
        }
    }
    pub fn visible_bounds(&self) -> (Point, Point) {
        (
            self.source(POINT {
                x: self.canvas.left.max(self.image.left),
                y: self.canvas.top.max(self.image.top),
            }),
            self.source(POINT {
                x: self.canvas.right.min(self.image.right),
                y: self.canvas.bottom.min(self.image.bottom),
            }),
        )
    }

    pub fn text_field(&self) -> RECT {
        rect(
            self.px(135),
            self.client.bottom - self.px(48),
            (self.client.width() - self.px(335)).max(1),
            self.px(40),
        )
    }

    fn tool_step(&self) -> i32 {
        // Reserve space for all three captures, even in a short window.
        let available = self.client.height() - self.px(72 + 140);
        (available / TOOLS.len() as i32).clamp(self.px(48), self.px(59))
    }

    fn history_divider(&self) -> i32 {
        self.px(72 + 4) + self.tool_step() * TOOLS.len() as i32
    }

    fn buttons(&self, editing: bool, mut button: impl FnMut(Action, RECT)) {
        let s = |n| self.px(n);
        let (w, h) = (self.client.width(), self.client.height());
        button(Action::Settings, rect(w - s(94), s(12), s(76), s(38)));
        if self.image.width() == 0 {
            button(Action::Help, rect(w - s(142), s(12), s(38), s(38)));
            button(
                Action::Capture,
                rect(w / 2 - s(104), h / 2 + s(48), s(208), s(48)),
            );
            return;
        }
        button(Action::Capture, rect(s(158), s(12), s(104), s(38)));
        for (action, x, width) in [
            (Action::Undo, 402, 38),
            (Action::Redo, 360, 38),
            (Action::Delete, 318, 44),
            (Action::Save, 266, 78),
            (Action::Copy, 180, 78),
        ] {
            button(action, rect(w - s(x), s(12), s(width), s(38)));
        }
        let step = self.tool_step();
        for (i, (tool, ..)) in TOOLS.iter().enumerate() {
            button(
                Action::Tool(*tool),
                rect(s(9), s(72) + i as i32 * step, s(58), s(54).min(step)),
            );
        }
        let top = self.history_divider() + s(14);
        let height = ((h - top - s(28)) / 3).clamp(s(24), s(44));
        for i in 0..self.history_len {
            let y = top + i as i32 * (height + s(10));
            button(Action::RestoreHistory(i), rect(s(10), y, s(56), height));
            if i != self.active {
                button(
                    Action::RemoveHistory(i),
                    rect(s(52), y - s(6), s(20), s(20)),
                );
            }
        }
        if editing {
            button(
                Action::FinishText(false),
                rect(w - s(193), h - s(46), s(78), s(36)),
            );
            button(
                Action::FinishText(true),
                rect(w - s(108), h - s(46), s(92), s(36)),
            );
            return;
        }
        for (action, x, width) in [
            (Action::ZoomOut, 88, 32),
            (Action::ActualSize, 120, 56),
            (Action::ZoomIn, 176, 32),
        ] {
            button(action, rect(s(x), h - s(45), s(width), s(34)));
        }
        let start = ((w + s(76)) / 2 - s(194)).max(s(218));
        for (i, action) in COLORS
            .into_iter()
            .map(Action::Color)
            .chain([Action::CustomColor])
            .enumerate()
        {
            button(
                action,
                rect(start + s(i as i32 * 34), h - s(46), s(32), s(36)),
            );
        }
        for (i, width) in WIDTHS.into_iter().enumerate() {
            button(
                Action::Width(width),
                rect(start + s(262 + i as i32 * 43), h - s(45), s(40), s(34)),
            );
        }
    }

    pub fn action(&self, p: POINT, editing: bool) -> Option<Action> {
        let mut result = None;
        self.buttons(editing, |act, r| {
            if r.contains(p) {
                result = Some(act)
            }
        });
        result
    }
}

pub fn rgb(n: u32) -> COLORREF {
    COLORREF(n.swap_bytes() >> 8)
}

pub fn cursor(name: PCWSTR) {
    unsafe {
        if let Ok(cursor) = LoadCursorW(None, name) {
            SetCursor(Some(cursor));
        }
    }
}

pub fn app_icon(instance: HINSTANCE, size: i32) -> Result<Owned<HICON>> {
    unsafe {
        let icon = LoadImageW(
            Some(instance),
            PCWSTR(101 as _),
            IMAGE_ICON,
            size,
            size,
            IMAGE_FLAGS::default(),
        )?;
        Ok(Owned::new(HICON(icon.0)))
    }
}

#[test]
fn windows_loads_the_embedded_app_icon() -> Result<()> {
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    let instance = HINSTANCE(unsafe { GetModuleHandleW(None)? }.0);
    for size in [16, 20, 24, 32, 40, 48, 64, 96, 128, 256] {
        let icon = app_icon(instance, size)?;
        assert!(!icon.is_invalid());
    }
    Ok(())
}

pub fn paint(hwnd: HWND, draw: impl FnMut(HDC, RECT)) {
    paint_regions(hwnd, &[], draw);
}

fn paint_regions(hwnd: HWND, regions: &[RECT], mut draw: impl FnMut(HDC, RECT)) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        let regions = if regions.is_empty() {
            std::slice::from_ref(&ps.rcPaint)
        } else {
            regions
        };
        for &r in regions {
            if r.width() <= 0 || r.height() <= 0 {
                continue;
            }
            let mem = CreateCompatibleDC(Some(dc));
            let buffer = CreateCompatibleBitmap(dc, r.width(), r.height());
            if mem.is_invalid() || buffer.is_invalid() {
                draw(dc, r);
            } else {
                let old = SelectObject(mem, buffer.into());
                // Keep client coordinates while buffering only the invalid rectangle.
                if !old.is_invalid() && SetWindowOrgEx(mem, r.left, r.top, None).as_bool() {
                    draw(mem, r);
                    let _ = BitBlt(
                        dc,
                        r.left,
                        r.top,
                        r.width(),
                        r.height(),
                        Some(mem),
                        r.left,
                        r.top,
                        SRCCOPY,
                    );
                } else {
                    draw(dc, r);
                }
                SelectObject(mem, old);
            }
            let _ = DeleteObject(buffer.into());
            let _ = DeleteDC(mem);
        }
        let _ = EndPaint(hwnd, &ps);
    }
}

fn fill(dc: HDC, r: RECT, color: u32) {
    unsafe {
        SetDCBrushColor(dc, rgb(color));
        FillRect(dc, &r, HBRUSH(GetStockObject(DC_BRUSH).0));
    }
}

pub(crate) fn rounded(dc: HDC, r: RECT, radius: i32, color: u32) {
    unsafe {
        let pen = SelectObject(dc, GetStockObject(NULL_PEN));
        let brush = SelectObject(dc, GetStockObject(DC_BRUSH));
        SetDCBrushColor(dc, rgb(color));
        let _ = RoundRect(
            dc,
            r.left,
            r.top,
            r.right + 1,
            r.bottom + 1,
            radius * 2,
            radius * 2,
        );
        SelectObject(dc, brush);
        SelectObject(dc, pen);
    }
}

fn frame(dc: HDC, r: RECT, color: u32) {
    unsafe {
        SetDCBrushColor(dc, rgb(color));
        FrameRect(dc, &r, HBRUSH(GetStockObject(DC_BRUSH).0));
    }
}

fn line(dc: HDC, p: &[POINT], color: u32, thickness: i32) {
    unsafe {
        let pen = CreatePen(PS_SOLID, thickness, rgb(color));
        let old = SelectObject(dc, pen.into());
        let _ = Polyline(dc, p);
        SelectObject(dc, old);
        let _ = DeleteObject(pen.into());
    }
}

pub fn font(size: i32, bold: bool) -> Owned<HFONT> {
    unsafe {
        Owned::new(CreateFontW(
            -size,
            0,
            0,
            0,
            if bold { 700 } else { 400 },
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            w!("Malgun Gothic"),
        ))
    }
}

pub(crate) fn label(dc: HDC, mut r: RECT, text: &str, size: i32, color: u32, bold: bool) {
    draw_label(dc, &mut r, text, size, color, bold, DT_CENTER);
}

fn draw_label(
    dc: HDC,
    r: &mut RECT,
    text: &str,
    size: i32,
    color: u32,
    bold: bool,
    align: DRAW_TEXT_FORMAT,
) {
    let mut text: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        let font = font(size, bold);
        let old = SelectObject(dc, (*font).into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, rgb(color));
        DrawTextW(
            dc,
            &mut text,
            r,
            align | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        SelectObject(dc, old);
    }
}

fn image(dc: HDC, r: RECT, b: &Bitmap, clip: RECT) {
    // Very wide zoomed destinations can exceed GDI's coordinate limits.
    // Only stretch the source pixels that intersect the canvas.
    let visible = |origin: i32, length: i32, pixels: u32, start: i32, end: i32| {
        let scale = length as f64 / pixels as f64;
        let first = ((start - origin).max(0) as f64 / scale).floor() as i32;
        let last = (((end - origin) as f64 / scale).ceil() as i32).min(pixels as i32);
        let offset = (first as f64 * scale).round() as i32;
        let extent = (last as f64 * scale).round() as i32 - offset;
        (origin + offset, extent, first, last - first)
    };
    let (x, width, sx, sw) = visible(r.left, r.width(), b.width, clip.left, clip.right);
    let (y, height, sy, sh) = visible(r.top, r.height(), b.height, clip.top, clip.bottom);
    if sw <= 0 || sh <= 0 {
        return;
    }
    let rows = &b.pixels[sy as usize * b.width as usize * 4..];
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: b.width as i32,
            biHeight: -sh,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        if r.width() < b.width as i32 || r.height() < b.height as i32 {
            SetStretchBltMode(dc, HALFTONE);
            let _ = SetBrushOrgEx(dc, 0, 0, None);
        } else {
            SetStretchBltMode(dc, COLORONCOLOR);
        }
        StretchDIBits(
            dc,
            x,
            y,
            width,
            height,
            sx,
            0,
            sw,
            sh,
            Some(rows.as_ptr().cast()),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
    }
}

#[test]
fn custom_swatch_fits_between_presets_and_stroke_widths() {
    for dpi in [1.0, 1.25, 1.5, 2.0] {
        for width in [680, 864, 1000] {
            let l = Layout {
                client: rect(0, 0, (width as f32 * dpi) as i32, (540. * dpi) as i32),
                image: rect(0, 0, 100, 100),
                canvas: RECT::default(),
                scale: 1.,
                dpi,
                history_len: 1,
                active: 0,
            };
            let mut last = 0;
            let mut count = 0;
            l.buttons(false, |action, r| {
                if matches!(
                    action,
                    Action::ZoomIn | Action::Color(_) | Action::CustomColor | Action::Width(_)
                ) {
                    assert!(r.left >= last && r.right <= l.client.right);
                    last = r.right;
                    if action == Action::CustomColor {
                        count += 1;
                        let p = POINT {
                            x: (r.left + r.right) / 2,
                            y: (r.top + r.bottom) / 2,
                        };
                        assert!(l.action(p, false) == Some(Action::CustomColor));
                        assert!(l.action(p, true) != Some(Action::CustomColor));
                    }
                }
            });
            assert_eq!(count, 1);
        }
    }
}

#[test]
fn three_history_items_and_two_close_buttons_fit_short_windows() {
    for dpi in [1.0, 1.25, 1.5, 2.0] {
        let l = Layout {
            client: rect(0, 0, (700. * dpi) as i32, (495. * dpi) as i32),
            image: rect(0, 0, 100, 100),
            canvas: RECT::default(),
            scale: 1.,
            dpi,
            history_len: 3,
            active: 1,
        };
        let mut hits = 0;
        l.buttons(false, |a, r| {
            if matches!(a, Action::RestoreHistory(_) | Action::RemoveHistory(_)) {
                assert!(a != Action::RemoveHistory(l.active));
                assert!(r.top > l.history_divider() && r.bottom <= l.client.bottom);
                let center = POINT {
                    x: (r.left + r.right) / 2,
                    y: (r.top + r.bottom) / 2,
                };
                assert!(l.action(center, false) == Some(a));
                assert!(l.action(center, true) == Some(a));
                hits += 1;
            }
        });
        assert_eq!(hits, 5);
    }
}

#[test]
fn large_zoom_draws_the_visible_source_rows_and_columns() {
    let mut bitmap = Bitmap {
        width: 5120,
        height: 12,
        pixels: [0, 0, 0, 255].repeat(5120 * 12),
    };
    let i = (2 * 5120 + 2001) * 4;
    bitmap.pixels[i..i + 3].copy_from_slice(&[0x11, 0x33, 0x77]);
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let buffer = Owned::new(CreateCompatibleBitmap(screen, 32, 32));
        ReleaseDC(None, screen);
        let old = SelectObject(dc, (*buffer).into());
        image(dc, rect(-16000, -8, 40960, 96), &bitmap, rect(0, 0, 32, 32));
        let color = GetPixel(dc, 12, 12);
        SelectObject(dc, old);
        let _ = DeleteDC(dc);
        assert_eq!(color, rgb(0x773311));
    }
}

fn monitor_at(pointer: POINT) -> Option<(MONITORINFO, u32)> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let (mut dpi, mut dpi_y) = (0, 0);
    unsafe {
        let monitor = MonitorFromPoint(pointer, MONITOR_DEFAULTTONEAREST);
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y).is_err() || dpi == 0 {
            dpi = USER_DEFAULT_SCREEN_DPI;
        }
    }
    Some((info, dpi))
}

#[derive(Clone, Copy)]
pub struct CaptureGuide {
    desktop_origin: POINT,
    bounds: RECT,
    dpi: u32,
}

impl CaptureGuide {
    pub fn new(pointer: POINT, x: i32, y: i32, screen: &Bitmap) -> Self {
        let desktop_origin = POINT { x, y };
        let desktop = rect(0, 0, screen.width as i32, screen.height as i32);
        Self::at(pointer, desktop_origin, desktop).unwrap_or(Self {
            desktop_origin,
            bounds: desktop,
            dpi: USER_DEFAULT_SCREEN_DPI,
        })
    }

    fn at(pointer: POINT, desktop_origin: POINT, desktop: RECT) -> Option<Self> {
        let (info, dpi) = monitor_at(pointer)?;
        Self::from_monitor(info.rcMonitor, desktop_origin, desktop, dpi)
    }

    pub(crate) fn from_monitor(
        monitor: RECT,
        desktop_origin: POINT,
        desktop: RECT,
        dpi: u32,
    ) -> Option<Self> {
        let bounds = RECT {
            left: (monitor.left - desktop_origin.x).max(desktop.left),
            top: (monitor.top - desktop_origin.y).max(desktop.top),
            right: (monitor.right - desktop_origin.x).min(desktop.right),
            bottom: (monitor.bottom - desktop_origin.y).min(desktop.bottom),
        };
        (bounds.width() > 0 && bounds.height() > 0).then_some(Self {
            desktop_origin,
            bounds,
            dpi,
        })
    }

    fn px(&self, v: i32) -> i32 {
        v * self.dpi as i32 / USER_DEFAULT_SCREEN_DPI as i32
    }

    pub fn toolbar(&self) -> RECT {
        let b = self.bounds;
        let width = self.px(516).min(b.width());
        let height = self.px(76).min(b.height());
        rect(
            b.left + (b.width() - width) / 2,
            b.top + self.px(32).min(b.height() - height),
            width,
            height,
        )
    }

    fn buttons(&self) -> [(Button, RECT); 4] {
        let r = self.toolbar();
        let left = r.left + self.px(6);
        let width = r.width() - self.px(12);
        let btn = |a, b| {
            rect(
                left + width * a / 100,
                r.top + self.px(6),
                width * b / 100 - width * a / 100,
                self.px(38),
            )
        };
        [
            (Button::Mode(Mode::Area), btn(0, 20)),
            (Button::Mode(Mode::Window), btn(20, 42)),
            (Button::Mode(Mode::Screen), btn(42, 70)),
            (Button::OpenEditor, btn(71, 100)),
        ]
    }

    pub fn button(&self, p: POINT) -> Option<Button> {
        self.buttons()
            .into_iter()
            .find(|(_, r)| r.contains(p))
            .map(|(button, _)| button)
    }

    pub fn monitor(&self, p: POINT, desktop: RECT) -> RECT {
        self.at_point(p, desktop).bounds
    }

    pub fn screen_point(&self, p: POINT) -> POINT {
        POINT {
            x: p.x + self.desktop_origin.x,
            y: p.y + self.desktop_origin.y,
        }
    }

    fn at_point(self, p: POINT, desktop: RECT) -> Self {
        if self.bounds.contains(p) {
            return self;
        }
        Self::at(self.screen_point(p), self.desktop_origin, desktop).unwrap_or(self)
    }

    fn badge(&self, r: RECT) -> RECT {
        let b = self.bounds;
        let width = self.px(132).min(b.width());
        let height = self.px(29).min(b.height());
        rect(
            r.left.clamp(b.left, b.right - width),
            (r.top - self.px(37)).clamp(b.top, b.bottom - height),
            width,
            height,
        )
    }
}

#[test]
fn capture_hint_centers_on_each_monitor_at_its_own_scale() {
    let origin = POINT { x: -1920, y: -1440 };
    let desktop = rect(0, 0, 4480, 2520);
    for (monitor, dpi, hint) in [
        (rect(-1920, -240, 1920, 1080), 96, rect(702, 1232, 516, 76)),
        (rect(640, -1440, 1920, 1440), 144, rect(3133, 48, 774, 114)),
        (rect(0, 0, 2560, 1080), 120, rect(2877, 1480, 645, 95)),
    ] {
        let guide = CaptureGuide::from_monitor(monitor, origin, desktop, dpi).unwrap();
        assert_eq!(guide.toolbar(), hint);
        for (button, r) in guide.buttons() {
            let p = POINT {
                x: (r.left + r.right) / 2,
                y: (r.top + r.bottom) / 2,
            };
            assert_eq!(guide.button(p), Some(button));
            assert_eq!(guide.monitor(p, desktop), guide.bounds);
        }
    }
}

#[test]
fn capture_size_badge_stays_on_the_monitor_near_the_selection_edge() {
    let origin = POINT { x: -1920, y: -1440 };
    let desktop = rect(0, 0, 4480, 2520);
    let monitor = rect(640, -1440, 1920, 1440);
    let guide = CaptureGuide::from_monitor(monitor, origin, desktop, 144).unwrap();
    let selection = rect(4450, 14, 30, 1600);
    assert_eq!(guide.badge(selection), rect(4282, 0, 198, 43));
}

fn capture_toolbar(dc: HDC, c: &Capture, lang: Language, palette: Palette) {
    let guide = c.guide;
    let s = |n| guide.px(n);
    let bar = guide.toolbar();
    rounded(dc, bar, s(12), palette.surface);
    for (button, r) in guide.buttons() {
        let (key, name) = match button {
            Button::Mode(Mode::Area) => ("1", lang.t("Area", "영역")),
            Button::Mode(Mode::Window) => ("2", lang.t("Window", "창")),
            Button::Mode(Mode::Screen) => ("3", lang.t("Full screen", "전체 화면")),
            Button::OpenEditor => {
                fill(
                    dc,
                    rect(r.left - s(3), r.top + s(7), s(1), s(24)),
                    palette.selected,
                );
                ("E", lang.t("Open editor", "편집기 열기"))
            }
        };
        let active = button == Button::Mode(c.mode);
        if active || c.hover == Some(button) {
            rounded(
                dc,
                r.inset(s(1)),
                s(7),
                if active { ACCENT } else { palette.hover },
            );
        }
        let keycap = rect(
            r.left + s(11),
            r.top + (r.height() - s(20)) / 2,
            s(20),
            s(20),
        );
        rounded(
            dc,
            keycap,
            s(4),
            if active { WHITE } else { palette.selected },
        );
        label(
            dc,
            keycap,
            key,
            s(13),
            if active { ACCENT } else { palette.ink },
            true,
        );
        let text = rect(
            keycap.right,
            r.top,
            r.right - keycap.right - s(5),
            r.height(),
        );
        label(
            dc,
            text,
            name,
            s(14),
            if active { WHITE } else { palette.ink },
            true,
        );
    }
    let hint = match c.mode {
        Mode::Area => lang.t(
            "Drag to select an area    ·    Esc to cancel",
            "드래그로 영역 선택    ·    Esc 취소",
        ),
        Mode::Window => lang.t(
            "Click a window   ·   Shift to include frame   ·   Esc to cancel",
            "클릭으로 창 내부 선택   ·   Shift로 테두리 포함   ·   Esc 취소",
        ),
        Mode::Screen => lang.t(
            "Click a display   ·   Shift+Enter for all   ·   Esc to cancel",
            "모니터 클릭   ·   Shift+Enter 전체 모니터   ·   Esc 취소",
        ),
    };
    label(
        dc,
        rect(bar.left + s(4), bar.top + s(44), bar.width() - s(8), s(29)),
        hint,
        s(13),
        palette.muted,
        false,
    );
}

fn selection_badge(c: &Capture, r: RECT) -> RECT {
    c.guide
        .at_point(
            POINT {
                x: r.left,
                y: r.top,
            },
            c.bounds(),
        )
        .badge(r)
        .inset(-1)
}

// On small selections another paint buffer costs more than redrawing the center.
fn large_selection(r: RECT) -> bool {
    i64::from(r.width()) * i64::from(r.height()) >= 512 * 512
}

pub fn overlay_damage(
    c: &Capture,
    previous: Option<RECT>,
    toolbar_changed: bool,
    mut invalidate: impl FnMut(RECT),
) {
    if previous != c.region
        && c.mode == Mode::Area
        && !toolbar_changed
        && let (Some(old), Some(new)) = (previous, c.region)
    {
        let mut common = RECT::default();
        unsafe {
            let _ = IntersectRect(&mut common, &old, &new);
        }
        if large_selection(common) {
            let mut bounds = RECT::default();
            unsafe {
                let _ = UnionRect(&mut bounds, &old, &new);
            }
            // In area mode one corner is fixed. Include both two-pixel borders.
            let outer = bounds.inset(-2);
            if bounds.left != common.left {
                invalidate(RECT {
                    right: common.left + 2,
                    ..outer
                });
            } else if bounds.right != common.right {
                invalidate(RECT {
                    left: common.right - 2,
                    ..outer
                });
            }
            if bounds.top != common.top {
                invalidate(RECT {
                    bottom: common.top + 2,
                    ..outer
                });
            } else if bounds.bottom != common.bottom {
                invalidate(RECT {
                    top: common.bottom - 2,
                    ..outer
                });
            }
            let (before, after) = (selection_badge(c, old), selection_badge(c, new));
            if before != after {
                invalidate(before);
            }
            invalidate(after);
            return;
        }
    }
    let mut area = if toolbar_changed {
        c.guide.toolbar().inset(-1)
    } else {
        RECT::default()
    };
    if previous != c.region {
        for r in [previous, c.region].into_iter().flatten() {
            for part in [r.inset(-2), selection_badge(c, r)] {
                let old = area;
                unsafe {
                    let _ = UnionRect(&mut area, &old, &part);
                }
            }
        }
    }
    if area.width() > 0 {
        invalidate(area);
    }
}

pub fn paint_overlay(hwnd: HWND, c: &Capture, lang: Language, palette: Palette) {
    // BeginPaint reports just the bounding box. Keep separate strips so we
    // don't allocate and copy the middle of a large selection on every move.
    #[repr(C)]
    #[derive(Default)]
    struct Damage {
        header: RGNDATAHEADER,
        rects: [RECT; 16],
    }
    let mut damage = Damage::default();
    let mut regions: &[RECT] = &[];
    if c.mode == Mode::Area && c.region.is_some_and(large_selection) {
        unsafe {
            let region = Owned::new(CreateRectRgn(0, 0, 0, 0));
            if !region.is_invalid()
                && GetUpdateRgn(hwnd, *region, false) == COMPLEXREGION
                && GetRegionData(
                    *region,
                    size_of::<Damage>() as u32,
                    Some((&raw mut damage).cast()),
                ) != 0
            {
                // Fall back to rcPaint if many mouse moves accumulated.
                regions = damage
                    .rects
                    .get(..damage.header.nCount as usize)
                    .unwrap_or_default();
            }
        }
    }
    paint_regions(hwnd, regions, |dc, clip| {
        overlay(dc, c, lang, palette, clip)
    });
}

pub fn overlay(dc: HDC, c: &Capture, lang: Language, palette: Palette, clip: RECT) {
    let (w, h) = (c.screen.width as i32, c.screen.height as i32);
    let screen = rect(0, 0, w, h);
    image(dc, screen, &c.screen, clip);
    let region = c.region;
    let r = region.unwrap_or_default();
    unsafe {
        let shade = CreateCompatibleDC(Some(dc));
        let pixel = CreateCompatibleBitmap(dc, 1, 1);
        let old = SelectObject(shade, pixel.into());
        fill(shade, rect(0, 0, 1, 1), 0x0b1323);
        for candidate in [
            rect(0, 0, w, r.top),
            rect(0, r.top, r.left, r.height()),
            rect(r.right, r.top, w - r.right, r.height()),
            rect(0, r.bottom, w, h - r.bottom),
        ] {
            let mut part = RECT::default();
            if IntersectRect(&mut part, &candidate, &clip).as_bool() {
                let _ = GdiAlphaBlend(
                    dc,
                    part.left,
                    part.top,
                    part.width(),
                    part.height(),
                    shade,
                    0,
                    0,
                    1,
                    1,
                    BLENDFUNCTION {
                        SourceConstantAlpha: 100,
                        ..Default::default()
                    },
                );
            }
        }
        SelectObject(shade, old);
        let _ = DeleteObject(pixel.into());
        let _ = DeleteDC(shade);
    }
    if region.is_some() {
        let guide = c.guide.at_point(
            POINT {
                x: r.left,
                y: r.top,
            },
            screen,
        );
        if c.mode == Mode::Area {
            frame(dc, r.inset(-1), WHITE);
            frame(dc, r.inset(-2), ACCENT);
        } else {
            // A display or maximized window can touch every outer edge.
            for n in 0..guide.px(3) {
                frame(dc, r.inset(n), ACCENT);
            }
        }
        let size = format!("{} × {}", r.width(), r.height());
        let badge = guide.badge(r);
        rounded(dc, badge, guide.px(6), palette.surface);
        label(dc, badge, &size, guide.px(13), palette.ink, true);
    }
    if c.origin.is_none() {
        capture_toolbar(dc, c, lang, palette);
    }
}

fn welcome(
    dc: HDC,
    l: &Layout,
    hotkey: Option<&str>,
    tray: bool,
    lang: Language,
    palette: Palette,
) {
    let s = |v| l.px(v);
    let x = l.client.width() / 2;
    let y = l.client.height() / 2;
    let panel = |a, b, w, h| rect(x + s(a), y + s(b), s(w), s(h));
    rounded(dc, panel(-85, -155, 170, 109), s(13), palette.border);
    rounded(dc, panel(-85, -159, 170, 109), s(13), palette.surface);
    rounded(dc, panel(-74, -132, 148, 71), s(6), palette.hover);
    for (i, color) in [0xf76e62, 0xffbe59, 0x47c892].into_iter().enumerate() {
        rounded(dc, panel(-71 + i as i32 * 10, -149, 6, 6), s(3), color);
    }
    for (dx, dy, sx, sy) in [
        (-56, -120, 1, 1),
        (42, -120, -1, 1),
        (-56, -74, 1, -1),
        (42, -74, -1, -1),
    ] {
        let p = |a, b| POINT {
            x: x + s(a),
            y: y + s(b),
        };
        line(
            dc,
            &[p(dx + sx * 15, dy), p(dx, dy), p(dx, dy + sy * 12)],
            0x7990ae,
            s(3),
        );
    }
    let p = |a, b| POINT {
        x: x + s(a),
        y: y + s(b),
    };
    line(dc, &[p(89, -47), p(23, -98)], palette.surface, s(12));
    line(dc, &[p(89, -47), p(23, -98)], ACCENT, s(8));
    line(dc, &[p(32, -68), p(23, -98), p(54, -97)], ACCENT, s(8));
    label(
        dc,
        panel(-270, -24, 540, 44),
        lang.t(
            "Capture any area of your screen",
            "원하는 영역을 캡처하세요",
        ),
        s(25),
        palette.ink,
        true,
    );
    let hint = match hotkey {
        Some(key) => format!(
            "{key}  ·  {}",
            lang.t("Capture from any screen", "어느 화면에서나 캡처")
        ),
        None => lang
            .t(
                "Global shortcut unavailable. Press Ctrl+N in this window.",
                "전역 단축키를 사용할 수 없습니다. 이 창에서 Ctrl+N을 누르세요.",
            )
            .to_owned(),
    };
    label(
        dc,
        panel(-305, 109, 610, 32),
        &hint,
        s(14),
        palette.muted,
        false,
    );
    let background = if tray {
        lang.t(
            "RCapture keeps running when you close the window. Right-click the tray icon to exit.",
            "창을 닫아도 RCapture는 계속 실행됩니다. 종료하려면 트레이 아이콘을 우클릭하세요.",
        )
    } else {
        lang.t(
            "Closing hides the editor. Run RCapture.exe again to reopen it.",
            "창을 닫아도 앱은 계속 실행됩니다. 편집기를 다시 열려면 RCapture.exe를 실행하세요.",
        )
    };
    label(
        dc,
        rect(0, l.client.bottom - s(53), l.client.width(), s(30)),
        background,
        s(12),
        palette.muted,
        false,
    );
}

pub fn editor(
    dc: HDC,
    l: &Layout,
    e: &mut Editor,
    icon: HICON,
    hotkey: Option<&str>,
    tray: bool,
    custom_color: Option<u32>,
) {
    let s = |v| l.px(v);
    let (w, h) = (l.client.width(), l.client.height());
    let ready = e.base.width != 0;
    let lang = e.lang;
    let palette = e.palette;
    fill(dc, l.client, palette.canvas);
    fill(dc, rect(0, 0, w, s(62)), palette.surface);
    fill(dc, rect(0, s(62), w, 1), palette.border);
    unsafe {
        let _ = DrawIconEx(dc, s(20), s(15), icon, s(32), s(32), 0, None, DI_NORMAL);
    }
    label(
        dc,
        rect(s(55), 0, s(94), s(60)),
        "RCapture",
        s(18),
        palette.ink,
        true,
    );
    if ready {
        fill(dc, rect(0, s(63), s(76), h), palette.surface);
        fill(dc, rect(s(76), s(63), 1, h), palette.border);
        fill(dc, rect(s(76), h - s(56), w, s(56)), palette.surface);
        fill(dc, rect(s(76), h - s(56), w, 1), palette.border);
        fill(
            dc,
            rect(s(12), l.history_divider(), s(52), 1),
            palette.border,
        );
        let saved = unsafe {
            let c = l.canvas;
            let saved = SaveDC(dc);
            IntersectClipRect(dc, c.left, c.top, c.right, c.bottom);
            saved
        };
        let r = l.image;
        fill(dc, r.inset(-2), palette.border);
        image(dc, r, e.image(), l.canvas);
        if let Some(anchor) = e.empty_text_anchor() {
            let pos = l.screen(anchor);
            let height = ((16. + 2. * e.width as f32) * l.scale).round().max(10.) as i32;
            let caret = rect(pos.x - s(3), pos.y + s(2), s(2), height);
            fill(dc, caret.inset(-1), WHITE);
            fill(dc, caret, e.color);
        } else if let Some(i) = e.doc.selected.filter(|_| !e.editing_text()) {
            let mark = &e.doc.marks[i];
            let (a, b) = (l.screen(mark.a), l.screen(mark.b));
            if !matches!(mark.kind, Kind::Arrow | Kind::Line) {
                let bounds = rect(
                    a.x.min(b.x),
                    a.y.min(b.y),
                    (a.x - b.x).abs(),
                    (a.y - b.y).abs(),
                );
                frame(dc, bounds.inset(-s(4)), 0x4686ec);
            }
            if !matches!(mark.kind, Kind::Text(_)) {
                for p in [a, b] {
                    let handle = rect(p.x - s(5), p.y - s(5), s(10), s(10));
                    rounded(dc, handle, s(5), 0x286be6);
                    rounded(dc, handle.inset(s(2)), s(4), WHITE);
                }
            }
        }
        unsafe {
            let _ = RestoreDC(dc, saved);
        }
        if e.editing_text() {
            let field = l.text_field();
            label(
                dc,
                rect(s(78), h - s(56), s(57), s(56)),
                "T",
                s(21),
                e.color,
                true,
            );
            rounded(dc, field, s(8), 0x6090e5);
            rounded(dc, field.inset(s(1)), s(7), palette.surface);
        } else {
            if w >= s(996) {
                label(
                    dc,
                    rect(s(216), h - s(56), s(112), s(56)),
                    &format!("{} × {}", e.base.width, e.base.height),
                    s(12),
                    palette.muted,
                    false,
                );
            }
            let tool_hint;
            let status = if let Some(hover) = e.hover {
                match hover {
                    Action::Capture => lang.t("New capture   Ctrl+N", "새 캡처   Ctrl+N"),
                    Action::Settings => lang.t("Settings   Ctrl+,", "설정   Ctrl+,"),
                    Action::Help => lang.t("Keyboard shortcuts   F1", "단축키 도움말   F1"),
                    Action::Undo => lang.t("Undo   Ctrl+Z", "실행 취소   Ctrl+Z"),
                    Action::Redo => lang.t("Redo   Ctrl+Y", "다시 실행   Ctrl+Y"),
                    Action::Delete => lang.t("Delete   Del", "삭제   Del"),
                    Action::Save => lang.t("Save PNG   Ctrl+S", "PNG 저장   Ctrl+S"),
                    Action::Copy => lang.t("Copy image   Ctrl+C", "비트맵 복사   Ctrl+C"),
                    Action::ZoomOut => lang.t("Zoom out   −", "축소   −"),
                    Action::ZoomIn => lang.t("Zoom in   +", "확대   +"),
                    Action::ActualSize => lang.t("Actual size   1", "원본 크기   1"),
                    Action::RestoreHistory(i) if i == l.active => {
                        lang.t("Current capture", "현재 작업")
                    }
                    Action::RestoreHistory(_) => lang.t("Open capture", "캡처 열기"),
                    Action::RemoveHistory(_) => lang.t("Remove from history", "히스토리에서 제거"),
                    Action::Tool(tool) => {
                        let &(_, key, en, ko) = TOOLS.iter().find(|(t, ..)| *t == tool).unwrap();
                        tool_hint = format!("{}   {}", lang.t(en, ko), char::from(key));
                        &tool_hint
                    }
                    Action::Width(_) => lang.t("Line width / text size", "굵기 / 글자 크기"),
                    Action::Color(_) => lang.t("Change color", "색상 변경"),
                    Action::CustomColor if custom_color.is_some() => {
                        lang.t("Double-click to change color", "더블클릭으로 색상 변경")
                    }
                    Action::CustomColor => lang.t("Choose a custom color", "사용자 지정 색상 선택"),
                    Action::FinishText(_) => "",
                }
            } else if e
                .doc
                .selected
                .is_some_and(|i| matches!(e.doc.marks[i].kind, Kind::Text(_)))
            {
                lang.t(
                    "Drag moves · Double-click edits",
                    "드래그로 이동 · 더블클릭으로 수정",
                )
            } else if e.doc.selected.is_some() {
                lang.t(
                    "Drag to move · Del to delete",
                    "드래그로 이동   ·   Del로 삭제",
                )
            } else if l.can_pan() {
                lang.t("Space + drag to pan", "Space + 드래그로 이동")
            } else {
                match e.tool {
                    Tool::Select => lang.t("Click an item to edit it", "편집할 요소를 클릭하세요"),
                    Tool::Text => lang.t("Click to add text", "클릭해서 글자 입력"),
                    _ => lang.t("Drag to draw", "드래그해서 그리기"),
                }
            };
            if w >= s(864) {
                label(
                    dc,
                    rect(w - s(193), h - s(56), s(185), s(56)),
                    status,
                    s(12),
                    palette.muted,
                    false,
                );
            }
        }
        if let Some(notice) = e.notice {
            let message = match notice {
                Notice::Copied => lang.t("Copied", "복사됨"),
                Notice::Saved => lang.t("Saved as PNG", "PNG로 저장했습니다"),
                Notice::CopyFailed => lang.t(
                    "Copy failed. Press Ctrl+C to retry.",
                    "복사 실패 · Ctrl+C로 다시 시도하세요",
                ),
            };
            let mut measured = l.client;
            draw_label(dc, &mut measured, message, s(15), WHITE, true, DT_CALCRECT);
            let text_width = (measured.width() + s(8)).min(w - s(140)).max(s(54));
            let width = text_width + s(52);
            let toast = rect((w + s(76) - width) / 2, h - s(108), width, s(40));
            rounded(
                dc,
                toast,
                s(10),
                if palette.dark { palette.selected } else { INK },
            );
            let check = |x, y| POINT {
                x: toast.left + s(22 + x),
                y: toast.top + s(20 + y),
            };
            if notice == Notice::CopyFailed {
                label(
                    dc,
                    rect(toast.left + s(10), toast.top, s(24), toast.height()),
                    "!",
                    s(21),
                    0xff938b,
                    true,
                );
            } else {
                line(
                    dc,
                    &[check(-6, 0), check(-2, 4), check(6, -4)],
                    0x8ce8ba,
                    s(2),
                );
            }
            label(
                dc,
                rect(toast.left + s(36), toast.top, text_width, toast.height()),
                message,
                s(15),
                WHITE,
                true,
            );
        }
    } else {
        welcome(dc, l, hotkey, tray, lang, palette);
    }

    l.buttons(e.editing_text(), |a, r| {
        let hovered = e.hover == Some(a);
        let x = (r.left + r.right) / 2;
        let y = (r.top + r.bottom) / 2;
        match a {
            Action::RestoreHistory(i) => {
                let preview = e.history_preview(i);
                let active = i == l.active;
                let outline = if active {
                    palette.accent
                } else if hovered {
                    palette.muted
                } else {
                    palette.border
                };
                rounded(dc, r, s(6), outline);
                rounded(
                    dc,
                    r.inset(if active { s(2) } else { 1 }),
                    s(5),
                    if active { palette.tint } else { palette.hover },
                );
                if active {
                    rounded(dc, rect(s(2), y - s(8), s(4), s(16)), s(2), palette.accent);
                }
                let area = r.inset(s(3));
                let scale = (area.width() as f32 / preview.width as f32)
                    .min(area.height() as f32 / preview.height as f32);
                let width = (preview.width as f32 * scale).round().max(1.) as i32;
                let height = (preview.height as f32 * scale).round().max(1.) as i32;
                let bounds = rect(x - width / 2, y - height / 2, width, height);
                image(dc, bounds, preview, bounds);
            }
            Action::RemoveHistory(_) => {
                rounded(dc, r, s(10), palette.surface);
                rounded(
                    dc,
                    r.inset(s(2)),
                    s(8),
                    if hovered { ACCENT } else { palette.muted },
                );
                let glyph = rect(r.left, r.top - s(1), r.width(), r.height());
                label(
                    dc,
                    glyph,
                    "×",
                    s(15),
                    if palette.dark && !hovered { INK } else { WHITE },
                    true,
                );
            }
            Action::Tool(tool) => {
                let active = tool == e.tool;
                let color = if active { palette.accent } else { palette.ink };
                let bg = if active {
                    palette.tint
                } else if hovered {
                    palette.hover
                } else {
                    palette.surface
                };
                if active || hovered {
                    rounded(dc, r, s(8), bg);
                }
                let y = r.top + s(17);
                if let Some(&(_, key, en, ko)) = TOOLS.iter().find(|(t, ..)| *t == tool) {
                    if tool != Tool::Text
                        && let Ok(icon) = e.tool_icon(tool, l.dpi, color, bg)
                    {
                        let half = icon.width as i32 / 2;
                        let bounds = rect(x - half, y - half, 2 * half, 2 * half);
                        image(dc, bounds, icon, bounds);
                    } else {
                        label(
                            dc,
                            rect(r.left, y - s(16), r.width(), s(30)),
                            char::from(key).encode_utf8(&mut [0; 4]),
                            s(23),
                            color,
                            true,
                        );
                    }
                    label(
                        dc,
                        rect(r.left, r.top + s(30), r.width(), s(20)),
                        lang.t(en, ko),
                        s(12),
                        color,
                        active,
                    );
                }
            }
            Action::Color(_) | Action::CustomColor => {
                let custom = a == Action::CustomColor;
                let (color, selected) = match a {
                    Action::Color(value) => (value, value == e.color),
                    _ => (
                        custom_color.unwrap_or(palette.surface),
                        custom_color == Some(e.color),
                    ),
                };
                let d = if hovered { s(12) } else { s(10) };
                let dot = |radius, fill| {
                    rounded(
                        dc,
                        rect(x - radius, y - radius, 2 * radius, 2 * radius),
                        radius,
                        fill,
                    )
                };
                let light = 299 * (color >> 16) + 587 * ((color >> 8) & 255) + 114 * (color & 255)
                    > 150_000;
                let needs_outline = if palette.dark {
                    !light && (custom || color == COLORS[5])
                } else {
                    custom && light
                };
                if selected {
                    dot(s(14), if needs_outline { palette.ink } else { color });
                    dot(s(12), palette.surface);
                }
                if needs_outline {
                    dot(d + 1, if hovered { palette.ink } else { palette.muted });
                }
                dot(d, color);
                if custom {
                    let ink = if light { INK } else { WHITE };
                    let t = s(1);
                    let len = s(5);
                    fill(dc, rect(x - len, y - t, 2 * len + 1, 2 * t + 1), ink);
                    fill(dc, rect(x - t, y - len, 2 * t + 1, 2 * len + 1), ink);
                }
            }
            Action::Width(width) => {
                if width == e.width || hovered {
                    rounded(
                        dc,
                        r,
                        s(7),
                        if width == e.width {
                            palette.selected
                        } else {
                            palette.hover
                        },
                    );
                }
                let t = s(width as i32);
                rounded(dc, rect(x - s(11), y - t / 2, s(22), t), t / 2, palette.ink);
            }
            Action::ZoomOut | Action::ActualSize | Action::ZoomIn => {
                if a == Action::ZoomOut {
                    let group = rect(r.left, r.top, s(120), r.height());
                    rounded(dc, group, s(8), palette.border);
                    rounded(dc, group.inset(1), s(7), palette.surface);
                }
                if hovered {
                    rounded(dc, r.inset(1), s(7), palette.hover);
                }
                if a == Action::ActualSize {
                    label(
                        dc,
                        r,
                        &format!("{:.0}%", l.scale * 100.),
                        s(13),
                        palette.ink,
                        true,
                    );
                } else {
                    let bar = |dx, dy| rect(x - dx, y - dy, 2 * dx, 2 * dy);
                    fill(dc, bar(s(6), s(1)), palette.ink);
                    if a == Action::ZoomIn {
                        fill(dc, bar(s(1), s(6)), palette.ink);
                    }
                }
            }
            _ => {
                let primary = matches!(a, Action::Copy | Action::FinishText(true))
                    || a == Action::Capture && !ready;
                let (text, sz) = match a {
                    Action::Capture if !ready => (lang.t("＋   New capture", "＋   새 캡처"), 17),
                    Action::Capture => (lang.t("New capture", "＋ 새 캡처"), 14),
                    Action::Help => ("?", 17),
                    Action::Settings => (lang.t("Settings", "설정"), 14),
                    Action::Undo => ("↶", 24),
                    Action::Redo => ("↷", 24),
                    Action::Delete => (lang.t("Delete", "삭제"), 12),
                    Action::Save => (lang.t("Save", "저장"), 14),
                    Action::Copy => (lang.t("Copy", "복사"), 14),
                    Action::FinishText(true) => (lang.t("Done  Enter", "완료  Enter"), 13),
                    Action::FinishText(false) => (lang.t("Cancel  Esc", "취소  Esc"), 13),
                    _ => unreachable!(),
                };
                if primary {
                    rounded(dc, r, s(8), if hovered { 0xc93630 } else { ACCENT });
                } else if matches!(
                    a,
                    Action::Save | Action::Capture | Action::Settings | Action::Help
                ) {
                    rounded(dc, r, s(8), palette.border);
                    rounded(
                        dc,
                        r.inset(1),
                        s(7),
                        if hovered {
                            palette.hover
                        } else {
                            palette.surface
                        },
                    );
                } else if hovered {
                    rounded(dc, r, s(6), palette.hover);
                }
                let color = if primary {
                    WHITE
                } else if a == Action::Delete && e.doc.selected.is_none() {
                    palette.disabled
                } else {
                    palette.ink
                };
                label(dc, r, text, s(sz), color, true);
            }
        }
    });
}
