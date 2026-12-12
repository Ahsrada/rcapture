use crate::{
    Bitmap,
    settings::Language,
    targets::{self, WindowTarget},
    ui::{self, RectExt},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::Result,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Area,
    Window,
    Screen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Mode(Mode),
    OpenEditor,
}

impl Mode {
    pub fn key(key: VIRTUAL_KEY) -> Option<Self> {
        match key {
            VK_1 | VK_NUMPAD1 => Some(Self::Area),
            VK_2 | VK_NUMPAD2 => Some(Self::Window),
            VK_3 | VK_NUMPAD3 => Some(Self::Screen),
            _ => None,
        }
    }
}

pub struct Capture {
    pub screen: Bitmap,
    pub guide: ui::CaptureGuide,
    pub mode: Mode,
    pub hover: Option<Button>,
    pub region: Option<RECT>,
    pub origin: Option<POINT>,
    pub cursor: POINT,
    windows: Vec<WindowTarget>,
}

impl Capture {
    pub fn new(
        (screen, x, y): (Bitmap, i32, i32),
        pointer: POINT,
        editor: HWND,
        overlay: HWND,
    ) -> Self {
        let desktop = RECT {
            left: x,
            top: y,
            right: x + screen.width as i32,
            bottom: y + screen.height as i32,
        };
        // Match the frozen pixels even if a window moves while the overlay is open.
        let windows = targets::windows(editor, overlay, desktop);
        let guide = ui::CaptureGuide::new(pointer, x, y, &screen);
        let cursor = POINT {
            x: pointer.x - x,
            y: pointer.y - y,
        };
        Self {
            screen,
            guide,
            windows,
            cursor,
            mode: Mode::Area,
            hover: guide.button(cursor),
            region: None,
            origin: None,
        }
    }

    pub fn bounds(&self) -> RECT {
        RECT {
            left: 0,
            top: 0,
            right: self.screen.width as _,
            bottom: self.screen.height as _,
        }
    }

    pub fn update(&mut self, p: POINT, shift: bool) {
        if self.origin.is_some() && self.mode != Mode::Area {
            return;
        }
        self.cursor = p;
        self.hover = if self.origin.is_none() {
            self.guide.button(p)
        } else {
            None
        };
        self.region = match self.mode {
            Mode::Area => self.origin.and_then(|a| drag_rect(a, p, self.bounds())),
            Mode::Window if !self.guide.toolbar().contains(p) => {
                targets::hit(&self.windows, p, shift)
            }
            Mode::Window => None,
            Mode::Screen => Some(
                self.region
                    .filter(|r| r.contains(p))
                    .unwrap_or_else(|| self.guide.monitor(p, self.bounds())),
            ),
        };
    }

    pub fn set_mode(&mut self, mode: Mode, shift: bool) {
        if self.origin.is_none() {
            self.mode = mode;
            self.region = None;
            self.update(self.cursor, shift);
        }
    }

    // Only a press on the screenshot can start a selection. A toolbar click
    // must never commit the newly highlighted window or display on button-up.
    pub fn down(&mut self, p: POINT, shift: bool) -> bool {
        self.update(p, shift);
        if let Some(Button::Mode(mode)) = self.hover {
            self.set_mode(mode, shift);
            return false;
        }
        if self.guide.toolbar().contains(p) || (self.mode != Mode::Area && self.region.is_none()) {
            return false;
        }
        self.origin = Some(p);
        true
    }

    pub fn pointer_icon(&self) -> windows::core::PCWSTR {
        if self.origin.is_none()
            && self.hover.is_none()
            && self.guide.toolbar().contains(self.cursor)
        {
            IDC_ARROW
        } else if self.hover.is_some() || self.mode != Mode::Area && self.region.is_some() {
            IDC_HAND
        } else if self.mode == Mode::Area {
            IDC_CROSS
        } else {
            IDC_ARROW
        }
    }

    pub fn into_image(self, r: RECT) -> Bitmap {
        if r == self.bounds() {
            self.screen
        } else {
            self.screen
                .crop(r.left as _, r.top as _, r.width() as _, r.height() as _)
        }
    }

    pub fn present(
        &self,
        hwnd: HWND,
        x: i32,
        y: i32,
        lang: Language,
        palette: ui::Palette,
    ) -> Result<()> {
        // Populate the redirected surface before exposing the first frame.
        unsafe {
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA)?;
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                self.screen.width as i32,
                self.screen.height as i32,
                SWP_SHOWWINDOW | SWP_NOACTIVATE,
            )?;
            let dc = GetDC(Some(hwnd));
            if dc.is_invalid() {
                return Err(E_FAIL.into());
            }
            ui::overlay(dc, self, lang, palette, self.bounds());
            let flushed = GdiFlush();
            ReleaseDC(Some(hwnd), dc);
            flushed.ok()?;
            let _ = ValidateRect(Some(hwnd), None);
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)
        }
    }
}

fn drag_rect(a: POINT, cursor: POINT, bounds: RECT) -> Option<RECT> {
    let x = cursor.x.clamp(0, bounds.right - 1);
    let y = cursor.y.clamp(0, bounds.bottom - 1);
    let r = RECT {
        left: x.min(a.x),
        top: y.min(a.y),
        right: x.max(a.x) + 1,
        bottom: y.max(a.y) + 1,
    };
    (r.width() >= 2 && r.height() >= 2).then_some(r)
}

#[test]
fn reverse_drag_includes_both_screen_edges() {
    let bounds = RECT {
        left: 0,
        top: 0,
        right: 120,
        bottom: 80,
    };
    let a = POINT { x: 119, y: 79 };
    assert_eq!(drag_rect(a, POINT { x: -1, y: 0 }, bounds), Some(bounds));
    assert!(drag_rect(a, a, bounds).is_none());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Capture {
        let screen = Bitmap {
            width: 1600,
            height: 600,
            pixels: vec![255; 1600 * 600 * 4],
        };
        let bounds = RECT {
            left: 0,
            top: 0,
            right: 1600,
            bottom: 600,
        };
        let monitor = RECT {
            left: 0,
            top: 0,
            right: 800,
            bottom: 600,
        };
        let window = WindowTarget {
            frame: RECT {
                left: 80,
                top: 160,
                right: 720,
                bottom: 560,
            },
            client: RECT {
                left: 88,
                top: 196,
                right: 712,
                bottom: 552,
            },
        };
        Capture {
            screen,
            guide: ui::CaptureGuide::from_monitor(monitor, POINT::default(), bounds, 96).unwrap(),
            mode: Mode::Area,
            hover: None,
            region: None,
            origin: None,
            cursor: POINT { x: 100, y: 200 },
            windows: vec![window],
        }
    }

    #[test]
    fn toolbar_click_switches_mode_without_starting_a_capture() {
        let mut c = example();
        for (x, mode) in [(300, Mode::Window), (430, Mode::Screen), (204, Mode::Area)] {
            assert!(!c.down(POINT { x, y: 55 }, false));
            assert_eq!(c.mode, mode);
            assert!(c.origin.is_none());
        }
        assert!(c.down(POINT { x: 700, y: 380 }, false));
        c.set_mode(Mode::Screen, false);
        c.update(POINT { x: 1039, y: 499 }, false);
        let r = c.region.unwrap();
        assert_eq!((r.width(), r.height()), (340, 120));
    }

    #[test]
    fn open_editor_is_a_command_and_never_selects_a_region() {
        let mut c = example();
        let p = POINT { x: 578, y: 55 };
        for mode in [Mode::Area, Mode::Window, Mode::Screen] {
            c.set_mode(mode, false);
            assert!(!c.down(p, false));
            assert_eq!(c.hover, Some(Button::OpenEditor));
            assert_eq!(c.mode, mode);
            assert!(c.origin.is_none());
        }
    }

    #[test]
    fn shift_changes_the_window_preview_and_click_uses_that_preview() {
        let mut c = example();
        c.set_mode(Mode::key(VK_2).unwrap(), false);
        assert_eq!(c.region, Some(c.windows[0].client));
        c.update(c.cursor, true);
        assert_eq!(c.region, Some(c.windows[0].frame));
        assert!(c.down(c.cursor, true));
        c.update(c.cursor, false);
        let r = c.region.unwrap();
        let image = c.into_image(r);
        assert_eq!((image.width, image.height), (640, 400));
    }

    #[test]
    fn damage_clears_old_borders_and_badges_without_repainting_the_desktop() {
        let damage = |c: &Capture, previous, toolbar| {
            let mut area = None;
            ui::overlay_damage(c, previous, toolbar, |r| assert!(area.replace(r).is_none()));
            area
        };
        let mut c = example();
        let toolbar = c.guide.toolbar();
        assert_eq!(damage(&c, None, false), None);
        assert_eq!(damage(&c, None, true), Some(toolbar.inset(-1)));
        assert!(c.down(POINT { x: 780, y: 450 }, false));
        c.update(POINT { x: 790, y: 470 }, false);
        let previous = c.region;
        c.update(POINT { x: 725, y: 310 }, false);
        let changed = damage(&c, previous, false).unwrap();
        // The old badge extends left of both selections, the new one above them.
        assert_eq!(
            changed,
            RECT {
                left: 667,
                top: 272,
                right: 801,
                bottom: 473
            }
        );
        assert_eq!(damage(&c, c.region, false), None);
        let previous = c.region;
        c.update(c.origin.unwrap(), false);
        assert!(c.region.is_none());
        assert!(
            damage(&c, previous, false)
                .unwrap()
                .contains(POINT { x: 668, y: 273 })
        );
    }

    #[test]
    fn large_drag_repaints_both_edges_and_badge_but_skips_the_center() {
        let mut c = example();
        assert!(c.down(POINT { x: 20, y: 150 }, false));
        c.update(POINT { x: 770, y: 560 }, false);
        let old = c.region;
        c.update(POINT { x: 788, y: 537 }, false);
        let mut parts = Vec::new();
        ui::overlay_damage(&c, old, false, |r| parts.push(r));
        let painted = |x, y| parts.iter().any(|r| r.contains(POINT { x, y }));
        assert!(painted(771, 154) && painted(790, 154));
        assert!(painted(42, 540) && painted(42, 562));
        assert!(painted(32, 120));
        assert!(!painted(400, 350));
    }

    #[test]
    fn display_mode_selects_one_monitor_and_all_displays_reuse_the_snapshot() {
        let mut c = example();
        c.set_mode(Mode::Window, false);
        assert_eq!(c.region, Some(c.windows[0].client));
        c.set_mode(Mode::key(VK_NUMPAD3).unwrap(), false);
        let single = c.region.unwrap();
        assert_eq!((single.width(), single.height()), (800, 600));
        let all = c.bounds();
        let source = c.screen.pixels.as_ptr();
        let image = c.into_image(all);
        assert_eq!(image.pixels.as_ptr(), source);
        assert_eq!((image.width, image.height), (1600, 600));
    }
}
