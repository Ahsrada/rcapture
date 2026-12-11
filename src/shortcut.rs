use std::{cell::Cell, fmt, ops::RangeInclusive, sync::mpsc, thread};
use windows::Win32::{
    Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
            MOD_WIN, RegisterHotKey, UnregisterHotKey, VIRTUAL_KEY, VK_CONTROL, VK_F1, VK_F11,
            VK_LWIN, VK_MENU, VK_RWIN, VK_S, VK_SHIFT, VK_SNAPSHOT,
        },
        WindowsAndMessaging::{
            CallNextHookEx, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_ALTDOWN, LLKHF_UP, MSG,
            PM_NOREMOVE, PeekMessageW, PostMessageW, PostThreadMessageW, SetWindowsHookExW,
            UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_HOTKEY, WM_QUIT, WM_USER,
        },
    },
};

const LETTERS: RangeInclusive<u32> = b'A' as u32..=b'Z' as u32;
const DIGITS: RangeInclusive<u32> = b'0' as u32..=b'9' as u32;
const FUNCTION_KEYS: RangeInclusive<u32> = VK_F1.0 as u32..=VK_F11.0 as u32;
const PRINT_SCREEN: u32 = VK_SNAPSHOT.0 as u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub modifiers: u32,
    pub key: u32,
}

impl Hotkey {
    const DEFAULT: Self = Self {
        modifiers: MOD_WIN.0 | MOD_SHIFT.0,
        key: VK_S.0 as u32,
    };

    pub fn valid(self) -> bool {
        let primary = (MOD_WIN | MOD_CONTROL | MOD_ALT).0;
        if self.modifiers & !(primary | MOD_SHIFT.0) != 0 {
            return false;
        }
        if FUNCTION_KEYS.contains(&self.key) || self.key == PRINT_SCREEN {
            return true;
        }
        if self.modifiers & primary == 0
            || !(LETTERS.contains(&self.key) || DIGITS.contains(&self.key))
        {
            return false;
        }
        let editor_command = self.modifiers == MOD_CONTROL.0
            && matches!(self.key as u8, b'C' | b'N' | b'S' | b'Y' | b'Z');
        let redo = self.modifiers == (MOD_CONTROL | MOD_SHIFT).0 && self.key == u32::from(b'Z');
        !editor_command && !redo
    }
}

impl Default for Hotkey {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (modifier, name) in [
            (MOD_WIN, "Win"),
            (MOD_CONTROL, "Ctrl"),
            (MOD_ALT, "Alt"),
            (MOD_SHIFT, "Shift"),
        ] {
            if self.modifiers & modifier.0 != 0 {
                write!(formatter, "{name}+")?;
            }
        }
        formatter.write_str(&key_name(self.key))
    }
}

pub fn keys() -> impl Iterator<Item = (u32, String)> {
    LETTERS
        .chain(DIGITS)
        .chain(FUNCTION_KEYS)
        .chain([PRINT_SCREEN])
        .map(|key| (key, key_name(key)))
}

fn key_name(key: u32) -> String {
    if LETTERS.contains(&key) || DIGITS.contains(&key) {
        return char::from(key as u8).to_string();
    }
    if FUNCTION_KEYS.contains(&key) {
        return format!("F{}", key - u32::from(VK_F1.0) + 1);
    }
    if key == PRINT_SCREEN {
        return "Print Screen".to_owned();
    }
    format!("Key {key}")
}

pub struct Shortcut {
    window: HWND,
    id: i32,
    hook: Option<(u32, thread::JoinHandle<()>)>,
}

thread_local! {
    static TARGET: Cell<(HWND, i32)> = const { Cell::new((HWND(std::ptr::null_mut()), 0)) };
    static S_PRESS: Cell<Press> = const { Cell::new(Press::Ready) };
}

impl Shortcut {
    pub fn id(&self) -> i32 {
        self.id
    }

    pub fn install(window: HWND, hotkey: Hotkey, id: i32) -> Option<Self> {
        if !hotkey.valid() {
            return None;
        }
        unsafe {
            if RegisterHotKey(
                Some(window),
                id,
                HOT_KEY_MODIFIERS(hotkey.modifiers) | MOD_NOREPEAT,
                hotkey.key,
            )
            .is_ok()
            {
                return Some(Self {
                    window,
                    id,
                    hook: None,
                });
            }
            if hotkey != Hotkey::DEFAULT {
                return None;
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
                    TARGET.set((HWND(target as _), id));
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
                Ok(thread_id) => Some(Self {
                    window,
                    id,
                    hook: Some((thread_id, worker)),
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
                let _ = UnregisterHotKey(Some(self.window), self.id);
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
                        let (window, id) = TARGET.get();
                        let hotkey = Hotkey::DEFAULT;
                        PostMessageW(
                            Some(window),
                            WM_HOTKEY,
                            WPARAM(id as usize),
                            LPARAM(((hotkey.key << 16) | hotkey.modifiers) as isize),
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
fn hotkeys_format_and_validate() {
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_F12;

    let default = Hotkey::default();
    assert_eq!(default.to_string(), "Win+Shift+S");
    assert!(default.valid());

    let hotkey = |modifiers, key| Hotkey { modifiers, key };
    let ctrl_shift = (MOD_CONTROL | MOD_SHIFT).0;
    assert!(!hotkey(MOD_SHIFT.0, u32::from(b'A')).valid());
    assert!(!hotkey(MOD_CONTROL.0, u32::from(b'S')).valid());
    assert!(!hotkey(ctrl_shift, u32::from(b'Z')).valid());
    assert!(hotkey(ctrl_shift, u32::from(b'1')).valid());
    assert!(hotkey(0, PRINT_SCREEN).valid());
    assert!(!hotkey(0, u32::from(VK_F12.0)).valid());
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
