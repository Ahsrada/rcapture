use std::{cell::Cell, sync::mpsc, thread};
use windows::Win32::{
    Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey, UnregisterHotKey,
            VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_S, VK_SHIFT,
        },
        WindowsAndMessaging::{
            CallNextHookEx, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_ALTDOWN, LLKHF_UP, MSG,
            PM_NOREMOVE, PeekMessageW, PostMessageW, PostThreadMessageW, SetWindowsHookExW,
            UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_HOTKEY, WM_QUIT, WM_USER,
        },
    },
};

pub struct Shortcut {
    window: HWND,
    hook: Option<(u32, thread::JoinHandle<()>)>,
}

thread_local! {
    static WINDOW: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static S_PRESS: Cell<Press> = const { Cell::new(Press::Ready) };
}

impl Shortcut {
    pub const ID: i32 = 2;

    pub fn install(window: HWND) -> Option<Self> {
        unsafe {
            if RegisterHotKey(
                Some(window),
                Self::ID,
                MOD_WIN | MOD_SHIFT | MOD_NOREPEAT,
                VK_S.0.into(),
            )
            .is_ok()
            {
                return Some(Self { window, hook: None });
            }

            // The hook callback runs on this worker even if the editor is busy.
            let target = window.0 as usize;
            let (ready, started) = mpsc::channel();
            let worker = thread::Builder::new()
                .spawn(move || {
                    let Ok(module) = GetModuleHandleW(None) else {
                        return;
                    };
                    let mut message = MSG::default();
                    // Create the queue before exposing the ID used to stop this worker.
                    let _ = PeekMessageW(&mut message, None, WM_USER, WM_USER, PM_NOREMOVE);
                    WINDOW.set(HWND(target as _));
                    let Ok(hook) = SetWindowsHookExW(
                        WH_KEYBOARD_LL,
                        Some(keyboard_proc),
                        Some(HINSTANCE(module.0)),
                        0,
                    ) else {
                        return;
                    };
                    if key_down(VK_S) {
                        S_PRESS.set(Press::Passed);
                    }
                    if ready.send(GetCurrentThreadId()).is_ok() {
                        while GetMessageW(&mut message, None, 0, 0).0 > 0 {}
                    }
                    let _ = UnhookWindowsHookEx(hook);
                })
                .ok()?;
            match started.recv() {
                Ok(id) => Some(Self {
                    window,
                    hook: Some((id, worker)),
                }),
                Err(_) => {
                    let _ = worker.join();
                    None
                }
            }
        }
    }
}

impl Drop for Shortcut {
    fn drop(&mut self) {
        unsafe {
            if let Some((id, worker)) = self.hook.take() {
                if worker.is_finished()
                    || PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0)).is_ok()
                {
                    let _ = worker.join();
                }
            } else {
                let _ = UnregisterHotKey(Some(self.window), Self::ID);
            }
        }
    }
}

fn key_down(key: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(key.0.into()) < 0 }
}

unsafe extern "system" fn keyboard_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let event = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        if event.vkCode == u32::from(VK_S.0) {
            let mut press = S_PRESS.get();
            let swallow = press.update(event.flags.contains(LLKHF_UP), || {
                key_down(VK_SHIFT)
                    && (key_down(VK_LWIN) || key_down(VK_RWIN))
                    && !key_down(VK_CONTROL)
                    && !key_down(VK_MENU)
                    && !event.flags.contains(LLKHF_ALTDOWN)
                    && unsafe {
                        PostMessageW(
                            Some(WINDOW.get()),
                            WM_HOTKEY,
                            WPARAM(Shortcut::ID as usize),
                            LPARAM(((u32::from(VK_S.0) << 16) | (MOD_WIN | MOD_SHIFT).0) as isize),
                        )
                    }
                    .is_ok()
            });
            S_PRESS.set(press);
            if swallow {
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Press {
    Ready,
    Passed,
    Captured,
}

impl Press {
    fn update(&mut self, released: bool, capture: impl FnOnce() -> bool) -> bool {
        if released {
            return std::mem::replace(self, Self::Ready) == Self::Captured;
        }
        if *self == Self::Ready {
            *self = if capture() {
                Self::Captured
            } else {
                Self::Passed
            };
        }
        *self == Self::Captured
    }
}

#[test]
fn s_press_keeps_its_first_decision_until_release() {
    let mut press = Press::Ready;
    assert!(!press.update(false, || false));
    assert!(!press.update(false, || panic!("repeat must pass through")));
    assert!(!press.update(true, || panic!("unmatched release must pass through")));
    assert!(press.update(false, || true));
    assert!(press.update(false, || panic!("repeat must not trigger another capture")));
    assert!(press.update(true, || panic!("captured press must swallow its release")));
    assert!(!press.update(false, || false));
}
