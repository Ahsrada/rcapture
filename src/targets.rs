use std::ptr::from_mut;

use windows::Win32::{
    Foundation::{ERROR_SUCCESS, GetLastError, HWND, LPARAM, POINT, RECT, SetLastError},
    Graphics::{
        Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
        Gdi::MapWindowPoints,
    },
    UI::WindowsAndMessaging::{
        EnumWindows, GWL_EXSTYLE, GetClassNameW, GetClientRect, GetShellWindow, GetWindowLongW,
        GetWindowRect, IsIconic, IsWindowVisible, WS_EX_TRANSPARENT,
    },
};
use windows::core::BOOL;

use crate::ui::RectExt;

pub(crate) struct WindowTarget {
    pub(crate) frame: RECT,
    pub(crate) client: RECT,
}

pub(crate) fn windows(editor: HWND, overlay: HWND, desktop: RECT) -> Vec<WindowTarget> {
    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
        // EnumWindows invokes the callback synchronously, front to back.
        unsafe {
            if IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() {
                (*(data.0 as *mut Vec<HWND>)).push(hwnd);
            }
        }
        BOOL(1)
    }
    let excluded = unsafe { [editor, overlay, GetShellWindow()] };
    let mut handles = Vec::<HWND>::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(from_mut(&mut handles) as isize));
    }
    handles
        .into_iter()
        .filter(|hwnd| !excluded.contains(hwnd))
        .filter_map(|hwnd| target(hwnd, desktop))
        .collect()
}

pub(crate) fn hit(windows: &[WindowTarget], p: POINT, frame: bool) -> Option<RECT> {
    let target = windows.iter().find(|target| target.frame.contains(p))?;
    let bounds = if frame { target.frame } else { target.client };
    (bounds.width() > 0 && bounds.height() > 0).then_some(bounds)
}

fn target(hwnd: HWND, desktop: RECT) -> Option<WindowTarget> {
    let mut cloaked = 0u32;
    unsafe {
        if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0
            || shell_background(hwnd)
        {
            return None;
        }
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            from_mut(&mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
        .is_ok()
            && cloaked != 0
        {
            return None;
        }
    }

    let frame = intersect(frame_bounds(hwnd)?, desktop)?;
    let client = client_bounds(hwnd)
        .and_then(|bounds| intersect(bounds, frame))
        .map(|bounds| local(bounds, desktop))
        .unwrap_or_default();
    Some(WindowTarget {
        frame: local(frame, desktop),
        client,
    })
}

fn shell_background(hwnd: HWND) -> bool {
    let mut class = [0; 32];
    let length = unsafe { GetClassNameW(hwnd, &mut class) } as usize;
    ["Progman", "WorkerW"]
        .into_iter()
        .any(|name| class[..length].iter().copied().eq(name.encode_utf16()))
}

fn frame_bounds(hwnd: HWND) -> Option<RECT> {
    let mut bounds = RECT::default();
    unsafe {
        let visible = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            from_mut(&mut bounds).cast(),
            size_of::<RECT>() as u32,
        );
        if visible.is_err() || bounds.left >= bounds.right || bounds.top >= bounds.bottom {
            GetWindowRect(hwnd, &mut bounds).ok()?;
        }
    }
    Some(bounds)
}

fn client_bounds(hwnd: HWND) -> Option<RECT> {
    let mut bounds = RECT::default();
    unsafe { GetClientRect(hwnd, &mut bounds) }.ok()?;
    let mut corners = [
        POINT {
            x: bounds.left,
            y: bounds.top,
        },
        POINT {
            x: bounds.right,
            y: bounds.bottom,
        },
    ];
    unsafe {
        // Mapping exactly two points lets Windows preserve left/right order for RTL windows.
        SetLastError(ERROR_SUCCESS);
        if MapWindowPoints(Some(hwnd), None, &mut corners) == 0 && GetLastError() != ERROR_SUCCESS {
            return None;
        }
    }
    let [top_left, bottom_right] = corners;
    Some(RECT {
        left: top_left.x,
        top: top_left.y,
        right: bottom_right.x,
        bottom: bottom_right.y,
    })
}

fn intersect(rect: RECT, bounds: RECT) -> Option<RECT> {
    let rect = RECT {
        left: rect.left.max(bounds.left),
        top: rect.top.max(bounds.top),
        right: rect.right.min(bounds.right),
        bottom: rect.bottom.min(bounds.bottom),
    };
    (rect.left < rect.right && rect.top < rect.bottom).then_some(rect)
}

fn local(rect: RECT, desktop: RECT) -> RECT {
    RECT {
        left: rect.left - desktop.left,
        top: rect.top - desktop.top,
        right: rect.right - desktop.left,
        bottom: rect.bottom - desktop.top,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn front_frame_controls_selection_even_over_its_title_bar() {
        let windows = [
            WindowTarget {
                frame: rect(20, 20, 80, 80),
                client: rect(24, 30, 76, 76),
            },
            WindowTarget {
                frame: rect(0, 0, 100, 100),
                client: rect(4, 10, 96, 96),
            },
        ];
        let title = POINT { x: 40, y: 25 };
        assert_eq!(hit(&windows, title, false), Some(windows[0].client));
        assert_eq!(hit(&windows, title, true), Some(windows[0].frame));
        assert_eq!(
            hit(&windows, POINT { x: 80, y: 50 }, false),
            Some(windows[1].client)
        );
        assert_eq!(hit(&windows, POINT { x: 100, y: 50 }, false), None);
    }

    #[test]
    fn clipping_and_translation_work_with_a_negative_desktop_origin() {
        let desktop = rect(-1920, -240, 1920, 1080);
        let frame = intersect(rect(-2000, -300, -1720, 80), desktop).unwrap();
        let client = intersect(rect(-1990, -220, -1710, 70), frame).unwrap();
        assert_eq!(local(frame, desktop), rect(0, 0, 200, 320));
        assert_eq!(local(client, desktop), rect(0, 20, 200, 310));
        assert_eq!(intersect(rect(-2100, -240, -1920, 80), desktop), None);
    }
}
