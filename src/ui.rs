use crate::{
    Bitmap, Capture,
    editor::{Action, Editor, TOOLS, Tool},
    model::{Kind, Point},
    settings::Language,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
    core::{Owned, PCWSTR, Result, w},
};

const INK: u32 = 0x182334;
const MUTED: u32 = 0x606c80;
const LIGHT: u32 = 0xf1f4f8;
const BORDER: u32 = 0xdde3ec;
const WHITE: u32 = 0xffffff;
const ACCENT: u32 = 0xe34239;
const TINT: u32 = 0xffedea;
pub const COLORS: [u32; 6] = [0xf43e42, 0xff9c16, 0x0ba875, 0x2276ee, 0x9350e8, 0x202631];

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
}
impl Layout {
    pub fn new(hwnd: HWND, b: &Bitmap, zoom: u16, focus: Point) -> Self {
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
        for (i, (tool, ..)) in TOOLS.iter().enumerate() {
            button(
                Action::Tool(*tool),
                rect(s(9), s(72 + i as i32 * 59), s(58), s(54)),
            );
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
        let start = ((w + s(76)) / 2 - s(177)).max(s(218));
        for (i, color) in COLORS.iter().enumerate() {
            button(
                Action::Color(*color),
                rect(start + s(i as i32 * 34), h - s(46), s(32), s(36)),
            );
        }
        for (i, width) in [3, 6, 10].into_iter().enumerate() {
            button(
                Action::Width(width),
                rect(start + s(228 + i as i32 * 43), h - s(45), s(40), s(34)),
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

fn rgb(n: u32) -> COLORREF {
    COLORREF(n.swap_bytes() >> 8)
}

pub fn cursor(name: PCWSTR) {
    unsafe {
        if let Ok(cursor) = LoadCursorW(None, name) {
            SetCursor(Some(cursor));
        }
    }
}

pub fn app_icon(instance: HINSTANCE) -> Result<HICON> {
    let mut pixels = [0u32; 32 * 32];
    let mut mask = [0xffu8; 128];
    for y in 0..32i32 {
        for x in 0..32i32 {
            let dx = x.min(31 - x);
            let dy = y.min(31 - y);
            if (7 - dx).max(0).pow(2) + (7 - dy).max(0).pow(2) > 49 {
                continue;
            }
            let i = ((31 - y) * 32 + x) as usize;
            mask[i / 8] &= !(128 >> (i % 8));
            let white = ((6..=8).contains(&dx) && (6..=12).contains(&dy))
                || ((6..=8).contains(&dy) && (6..=12).contains(&dx))
                || (2 * x - 31).pow(2) + (2 * y - 31).pow(2) <= 55;
            pixels[i] = 0xff000000 | if white { WHITE } else { ACCENT };
        }
    }
    unsafe {
        CreateIcon(
            Some(instance),
            32,
            32,
            1,
            32,
            mask.as_ptr(),
            pixels.as_ptr().cast(),
        )
    }
}

pub fn paint(hwnd: HWND, draw: impl FnOnce(HDC, RECT)) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        let mut r = RECT::default();
        let _ = GetClientRect(hwnd, &mut r);
        if r.width() > 0 && r.height() > 0 {
            let mem = CreateCompatibleDC(Some(dc));
            let buffer = CreateCompatibleBitmap(dc, r.width(), r.height());
            if mem.is_invalid() || buffer.is_invalid() {
                draw(dc, r);
            } else {
                let old = SelectObject(mem, buffer.into());
                draw(mem, r);
                let _ = BitBlt(dc, 0, 0, r.width(), r.height(), Some(mem), 0, 0, SRCCOPY);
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

fn rounded(dc: HDC, r: RECT, radius: i32, color: u32) {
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

fn label(dc: HDC, mut r: RECT, text: &str, size: i32, color: u32, bold: bool) {
    let mut text: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        let font = font(size, bold);
        let old = SelectObject(dc, (*font).into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, rgb(color));
        DrawTextW(
            dc,
            &mut text,
            &mut r,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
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

pub fn overlay(dc: HDC, c: &Capture, hwnd: HWND, lang: Language) {
    let (w, h) = (c.screen.width as i32, c.screen.height as i32);
    let s = |v: i32| v * unsafe { GetDpiForWindow(hwnd) } as i32 / 96;
    let screen = rect(0, 0, w, h);
    image(dc, screen, &c.screen, screen);
    let region = c.region();
    let r = region.unwrap_or_default();
    unsafe {
        let shade = CreateCompatibleDC(Some(dc));
        let pixel = CreateCompatibleBitmap(dc, 1, 1);
        let old = SelectObject(shade, pixel.into());
        fill(shade, rect(0, 0, 1, 1), 0x0b1323);
        for part in [
            rect(0, 0, w, r.top),
            rect(0, r.top, r.left, r.height()),
            rect(r.right, r.top, w - r.right, r.height()),
            rect(0, r.bottom, w, h - r.bottom),
        ] {
            if part.width() > 0 && part.height() > 0 {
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
        frame(dc, r.inset(-1), WHITE);
        frame(dc, r.inset(-2), ACCENT);
        let size = format!("{} × {}", r.width(), r.height());
        let badge = rect(
            r.left.min((w - s(132)).max(0)),
            (r.top - s(37)).max(0),
            s(132),
            s(29),
        );
        rounded(dc, badge, s(6), INK);
        label(dc, badge, &size, s(13), WHITE, true);
    } else {
        let hint = rect((w - s(356)) / 2, s(32), s(356), s(42));
        rounded(dc, hint, s(10), INK);
        label(
            dc,
            hint,
            lang.t(
                "Drag to select an area     ·     Esc to cancel",
                "드래그로 영역 선택     ·     Esc로 취소",
            ),
            s(15),
            WHITE,
            true,
        );
    }
}

fn tool_icon(dc: HDC, l: &Layout, r: RECT, tool: Tool, color: u32) {
    let s = |v| l.px(v);
    let center = (r.left + r.right) / 2;
    let y = r.top + s(17);
    let p = |x, v| POINT {
        x: center + s(x),
        y: y + s(v),
    };
    let pen = s(2).max(1);
    match tool {
        Tool::Arrow | Tool::Line => {
            line(dc, &[p(-9, 8), p(8, -8)], color, pen);
            if tool == Tool::Arrow {
                line(dc, &[p(-2, -8), p(8, -8), p(8, 2)], color, pen);
            }
        }
        Tool::Select => line(
            dc,
            &[
                p(-6, -10),
                p(-5, 8),
                p(-1, 3),
                p(4, 10),
                p(7, 8),
                p(2, 1),
                p(9, 0),
                p(-6, -10),
            ],
            color,
            pen,
        ),
        Tool::Rect | Tool::Oval => unsafe {
            let brush = SelectObject(dc, GetStockObject(HOLLOW_BRUSH));
            let stroke = CreatePen(PS_SOLID, pen, rgb(color));
            let old = SelectObject(dc, stroke.into());
            if tool == Tool::Rect {
                let _ = Rectangle(dc, center - s(10), y - s(7), center + s(10), y + s(7));
            } else {
                let _ = Ellipse(dc, center - s(10), y - s(8), center + s(10), y + s(8));
            }
            SelectObject(dc, old);
            SelectObject(dc, brush);
            let _ = DeleteObject(stroke.into());
        },
        Tool::Text => label(
            dc,
            rect(r.left, y - s(16), r.width(), s(30)),
            "T",
            s(23),
            color,
            true,
        ),
    }
}

fn welcome(dc: HDC, l: &Layout, hotkey: Option<&str>, tray: bool, lang: Language) {
    let s = |v| l.px(v);
    let x = l.client.width() / 2;
    let y = l.client.height() / 2;
    let panel = |a, b, w, h| rect(x + s(a), y + s(b), s(w), s(h));
    rounded(dc, panel(-85, -155, 170, 109), s(13), 0xdce3ef);
    rounded(dc, panel(-85, -159, 170, 109), s(13), WHITE);
    rounded(dc, panel(-74, -132, 148, 71), s(6), 0xe9eef7);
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
    line(dc, &[p(89, -47), p(23, -98)], WHITE, s(12));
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
        INK,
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
    label(dc, panel(-305, 109, 610, 32), &hint, s(14), MUTED, false);
    if tray {
        label(
            dc,
            rect(0, l.client.bottom - s(53), l.client.width(), s(30)),
            lang.t(
                "Closing the window keeps RCapture in the system tray. Right-click the tray icon to exit.",
                "창을 닫아도 트레이에서 대기합니다. 종료하려면 트레이 아이콘을 우클릭하세요.",
            ),
            s(12),
            MUTED,
            false,
        );
    }
}

pub fn editor(dc: HDC, l: &Layout, e: &Editor, icon: HICON, hotkey: Option<&str>, tray: bool) {
    let s = |v| l.px(v);
    let (w, h) = (l.client.width(), l.client.height());
    let ready = e.base.width != 0;
    let lang = e.lang;
    fill(dc, l.client, LIGHT);
    fill(dc, rect(0, 0, w, s(62)), WHITE);
    fill(dc, rect(0, s(62), w, 1), BORDER);
    unsafe {
        let _ = DrawIconEx(dc, s(21), s(16), icon, s(30), s(30), 0, None, DI_NORMAL);
    }
    label(
        dc,
        rect(s(55), 0, s(94), s(60)),
        "RCapture",
        s(18),
        INK,
        true,
    );
    if ready {
        fill(dc, rect(0, s(63), s(76), h), WHITE);
        fill(dc, rect(s(76), s(63), 1, h), BORDER);
        fill(dc, rect(s(76), h - s(56), w, s(56)), WHITE);
        fill(dc, rect(s(76), h - s(56), w, 1), BORDER);
        let saved = unsafe {
            let c = l.canvas;
            let saved = SaveDC(dc);
            IntersectClipRect(dc, c.left, c.top, c.right, c.bottom);
            saved
        };
        let r = l.image;
        fill(dc, r.inset(-2), 0xd7dfe9);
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
            rounded(dc, field.inset(s(1)), s(7), WHITE);
        } else {
            if w >= s(940) {
                label(
                    dc,
                    rect(s(216), h - s(56), s(112), s(56)),
                    &format!("{} × {}", e.base.width, e.base.height),
                    s(12),
                    MUTED,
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
                    Action::Tool(tool) => {
                        let &(_, key, en, ko) = TOOLS.iter().find(|(t, ..)| *t == tool).unwrap();
                        tool_hint = format!("{}   {}", lang.t(en, ko), char::from(key));
                        &tool_hint
                    }
                    Action::Width(_) => lang.t("Line width / text size", "굵기 / 글자 크기"),
                    Action::Color(_) => lang.t("Change color", "색상 변경"),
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
            if w >= s(824) {
                label(
                    dc,
                    rect(w - s(193), h - s(56), s(185), s(56)),
                    status,
                    s(12),
                    MUTED,
                    false,
                );
            }
        }
        if !e.notice.is_empty() {
            let text_width = s(e.notice.chars().count() as i32 * 16);
            let width = text_width + s(52);
            let toast = rect((w + s(76) - width) / 2, h - s(108), width, s(40));
            rounded(dc, toast, s(10), INK);
            let check = |x, y| POINT {
                x: toast.left + s(22 + x),
                y: toast.top + s(20 + y),
            };
            line(
                dc,
                &[check(-6, 0), check(-2, 4), check(6, -4)],
                0x8ce8ba,
                s(2),
            );
            label(
                dc,
                rect(toast.left + s(36), toast.top, text_width, toast.height()),
                e.notice,
                s(15),
                WHITE,
                true,
            );
        }
    } else {
        welcome(dc, l, hotkey, tray, lang);
    }

    l.buttons(e.editing_text(), |a, r| {
        let hovered = e.hover == Some(a);
        let x = (r.left + r.right) / 2;
        let y = (r.top + r.bottom) / 2;
        match a {
            Action::Tool(tool) => {
                let active = tool == e.tool;
                let color = if active { ACCENT } else { INK };
                if active || hovered {
                    rounded(dc, r, s(8), if active { TINT } else { LIGHT });
                }
                tool_icon(dc, l, r, tool, color);
                if let Some(&(_, _, en, ko)) = TOOLS.iter().find(|(t, ..)| *t == tool) {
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
            Action::Color(color) => {
                let d = if hovered { s(12) } else { s(10) };
                if color == e.color {
                    rounded(
                        dc,
                        rect(x - s(14), y - s(14), 2 * s(14), 2 * s(14)),
                        s(14),
                        color,
                    );
                    rounded(
                        dc,
                        rect(x - s(12), y - s(12), 2 * s(12), 2 * s(12)),
                        s(12),
                        WHITE,
                    );
                }
                rounded(dc, rect(x - d, y - d, 2 * d, 2 * d), d, color);
            }
            Action::Width(width) => {
                if width == e.width || hovered {
                    rounded(dc, r, s(7), if width == e.width { 0xe5eaf2 } else { LIGHT });
                }
                let t = s(width as i32);
                rounded(dc, rect(x - s(11), y - t / 2, s(22), t), t / 2, INK);
            }
            Action::ZoomOut | Action::ActualSize | Action::ZoomIn => {
                if a == Action::ZoomOut {
                    let group = rect(r.left, r.top, s(120), r.height());
                    rounded(dc, group, s(8), BORDER);
                    rounded(dc, group.inset(1), s(7), WHITE);
                }
                if hovered {
                    rounded(dc, r.inset(1), s(7), LIGHT);
                }
                if a == Action::ActualSize {
                    label(dc, r, &format!("{:.0}%", l.scale * 100.), s(13), INK, true);
                } else {
                    let bar = |dx, dy| rect(x - dx, y - dy, 2 * dx, 2 * dy);
                    fill(dc, bar(s(6), s(1)), INK);
                    if a == Action::ZoomIn {
                        fill(dc, bar(s(1), s(6)), INK);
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
                    rounded(dc, r, s(8), BORDER);
                    rounded(dc, r.inset(1), s(7), if hovered { LIGHT } else { WHITE });
                } else if hovered {
                    rounded(dc, r, s(6), LIGHT);
                }
                let color = if primary {
                    WHITE
                } else if a == Action::Delete && e.doc.selected.is_none() {
                    0x9ca7b7
                } else {
                    INK
                };
                label(dc, r, text, s(sz), color, true);
            }
        }
    });
}
