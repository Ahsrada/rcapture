use super::*;
use std::time::{Duration, Instant};
use windows::{
    Win32::{
        System::LibraryLoader::GetModuleHandleW,
        UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent},
    },
    core::Error,
};

const TIMER: usize = 1;
const FRAME: Duration = Duration::from_millis(16);

fn fade_duration(ms: u32) -> Duration {
    let mut enabled = 0i32;
    let animated = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS::default(),
        )
    };
    if animated.is_ok() && enabled != 0 && ms >= 200 {
        Duration::from_millis(u64::from(140.min(ms / 3)))
    } else {
        Duration::ZERO
    }
}

// Only animation frames need frequent ticks. Sleep through the steady part.
fn frame(elapsed: Duration, left: Duration, fade: Duration) -> (u8, Duration) {
    if fade.is_zero() {
        return (255, left);
    }
    let progress = if elapsed < fade {
        elapsed
    } else if left <= fade {
        left
    } else {
        return (255, left - fade);
    };
    let t = progress.as_secs_f32() / fade.as_secs_f32();
    let alpha = (255. * t * (2. - t)).round() as u8;
    (alpha.max(1), FRAME.min(left))
}

// The most recent capture stays in history slot 0 until removed or replaced.
pub struct Preview {
    pub hwnd: HWND,
    scale: f32,
    dimensions: String,
    remaining: Duration,
    started: Option<Instant>,
    fade: Duration,
    opening: bool,
    close_hovered: bool,
}

impl Drop for Preview {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn placement(work: RECT, dpi: u32) -> (RECT, f32) {
    let scale = (dpi as f32 / 96.)
        .min(work.width() as f32 / 364.)
        .min(work.height() as f32 / 274.);
    let px = |n: i32| (n as f32 * scale).round() as i32;
    let (w, h) = (px(332), px(242));
    let bounds = rect(work.right - px(16) - w, work.bottom - px(16) - h, w, h);
    (bounds, scale)
}

impl Preview {
    pub fn show(pointer: POINT, base: &Bitmap, preview_ms: u32) -> Result<Self> {
        let (monitor, dpi) = monitor_at(pointer).ok_or_else(Error::from_thread)?;
        let (r, scale) = placement(monitor.rcWork, dpi);
        let fade = fade_duration(preview_ms);
        let mut style = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        if !fade.is_zero() {
            style |= WS_EX_LAYERED;
        }
        unsafe {
            // An owned popup would be hidden along with a minimized editor.
            let hwnd = CreateWindowExW(
                style,
                crate::EDITOR_CLASS,
                w!("RCapture · Preview"),
                WS_POPUP,
                r.left,
                r.top,
                r.width(),
                r.height(),
                None,
                None,
                Some(HINSTANCE(GetModuleHandleW(None)?.0)),
                None,
            )?;
            let mut preview = Self {
                hwnd,
                scale,
                dimensions: format!("{} × {}", base.width, base.height),
                remaining: Duration::from_millis(preview_ms.into()),
                started: None,
                fade,
                opening: true,
                close_hovered: false,
            };
            let d = preview.px(24);
            let region = CreateRoundRectRgn(0, 0, r.width() + 1, r.height() + 1, d, d);
            // SetWindowRgn owns the region only on success.
            if !region.is_invalid() && SetWindowRgn(hwnd, Some(region), false) == 0 {
                let _ = DeleteObject(region.into());
            }
            if !preview.resume() {
                return Err(Error::from_thread());
            }
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            Ok(preview)
        }
    }

    fn px(&self, n: i32) -> i32 {
        (n as f32 * self.scale).round() as i32
    }

    pub fn close_button(&self) -> RECT {
        let s = |n| self.px(n);
        rect(s(292), s(5), s(32), s(32))
    }

    pub fn hover(&mut self, p: POINT) {
        cursor(IDC_HAND);
        if let Some(started) = self.started {
            let mut tracking = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                ..Default::default()
            };
            unsafe {
                if TrackMouseEvent(&mut tracking).is_ok() {
                    let _ = KillTimer(Some(self.hwnd), TIMER);
                    self.remaining = self.remaining.saturating_sub(started.elapsed());
                    self.started = None;
                    self.opening = false;
                    self.set_opacity(255);
                }
            }
        }
        let close = self.close_button().contains(p);
        if close != self.close_hovered {
            self.close_hovered = close;
            crate::refresh(self.hwnd);
        }
    }

    pub fn resume(&mut self) -> bool {
        self.close_hovered = false;
        self.started = Some(Instant::now());
        crate::refresh(self.hwnd);
        self.tick()
    }

    fn set_opacity(&self, alpha: u8) {
        if !self.fade.is_zero() {
            unsafe {
                let _ = SetLayeredWindowAttributes(self.hwnd, COLORREF(0), alpha, LWA_ALPHA);
            }
        }
    }

    pub fn tick(&self) -> bool {
        // A tick may arrive early or have been queued before the pointer entered.
        let Some(started) = self.started else {
            return true;
        };
        let elapsed = started.elapsed();
        let left = self.remaining.saturating_sub(elapsed);
        if left.is_zero() {
            return false;
        }
        let elapsed = if self.opening { elapsed } else { self.fade };
        let (alpha, delay) = frame(elapsed, left, self.fade);
        self.set_opacity(alpha);
        let ms = delay.as_micros().div_ceil(1000) as u32;
        unsafe { SetTimer(Some(self.hwnd), TIMER, ms, None) != 0 }
    }

    pub fn paint(&self, thumbnail: &Bitmap, icon: HICON, lang: Language, palette: Palette) {
        let s = |n| self.px(n);
        let area = |x, y, w, h| rect(s(x), s(y), s(w), s(h));
        paint(self.hwnd, |dc, _| {
            let card = area(0, 0, 332, 242);
            fill(dc, card, palette.border);
            rounded(dc, card.inset(1), s(12), palette.surface);
            unsafe {
                let _ = DrawIconEx(dc, s(16), s(12), icon, s(18), s(18), 0, None, DI_NORMAL);
            }
            draw_label(
                dc,
                &mut area(42, 0, 180, 42),
                "RCapture",
                s(14),
                palette.ink,
                true,
                DT_LEFT,
            );
            let close = self.close_button();
            if self.close_hovered {
                rounded(dc, close.inset(s(2)), s(7), palette.hover);
            }
            label(dc, close, "×", s(21), palette.muted, false);

            let panel = area(14, 42, 304, 136);
            rounded(dc, panel, s(8), palette.canvas);
            let (w, h) = (thumbnail.width as f32, thumbnail.height as f32);
            let fit = ((panel.width() - s(8)) as f32 / w).min((panel.height() - s(8)) as f32 / h);
            let (w, h) = ((w * fit).round() as i32, (h * fit).round() as i32);
            let dest = rect(
                panel.left + (panel.width() - w) / 2,
                panel.top + (panel.height() - h) / 2,
                w.max(1),
                h.max(1),
            );
            image(dc, dest, thumbnail, panel);

            draw_label(
                dc,
                &mut area(16, 187, 206, 22),
                lang.t("Copied to clipboard", "클립보드에 복사됨"),
                s(15),
                palette.ink,
                true,
                DT_LEFT,
            );
            draw_label(
                dc,
                &mut area(16, 209, 206, 19),
                &self.dimensions,
                s(12),
                palette.muted,
                false,
                DT_LEFT,
            );
            let edit = area(230, 193, 88, 34);
            rounded(dc, edit, s(8), ACCENT);
            label(dc, edit, lang.t("Edit", "편집하기"), s(14), WHITE, true);
        });
    }
}

#[test]
fn preview_fades_within_its_lifetime_and_sleeps_between_transitions() {
    let ms = Duration::from_millis;
    let fade = ms(140);
    let at = |t| frame(ms(t), ms(850 - t), fade);
    assert!(at(0).0 < at(70).0 && at(70).0 < at(140).0);
    assert_eq!(at(140), (255, ms(570)));
    assert_eq!(at(710).0, 255);
    assert!(at(780).0 < at(710).0 && at(849).0 < at(780).0);
    assert_eq!(at(849).1, ms(1));
    assert_eq!(frame(ms(0), ms(850), Duration::ZERO), (255, ms(850)));
}

#[test]
fn preview_fits_the_active_work_area_including_negative_coordinates() {
    for (work, dpi) in [
        (rect(-1920, -200, 1920, 1040), 96),
        (rect(1920, 48, 2560, 1392), 144),
        (rect(0, -600, 600, 440), 192),
    ] {
        let (r, scale) = placement(work, dpi);
        assert!(r.left >= work.left && r.top >= work.top);
        let margin = (16. * scale).round() as i32;
        assert_eq!(r.right, work.right - margin);
        assert_eq!(r.bottom, work.bottom - margin);
    }
}
