use std::mem::zeroed;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE, WM_HOTKEY,
};

const HOTKEY_ID: i32 = 1;

pub struct HotkeyHandle {
    active: Arc<AtomicBool>,
}

impl HotkeyHandle {
    pub fn spawn<F>(modifiers: u32, vk: u32, on_trigger: F) -> Option<Self>
    where
        F: Fn() + Send + Sync + 'static,
    {
        let active = Arc::new(AtomicBool::new(true));
        let active_clone = Arc::clone(&active);

        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let ok = unsafe { RegisterHotKey(std::ptr::null_mut(), HOTKEY_ID, modifiers, vk) } != 0;
            let _ = tx.send(ok);
            if !ok {
                return;
            }

            let mut msg: MSG = unsafe { zeroed() };
            while active_clone.load(Ordering::Relaxed) {
                unsafe {
                    while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                        if msg.message == WM_HOTKEY && msg.wParam as i32 == HOTKEY_ID {
                            on_trigger();
                        }
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }

            unsafe {
                UnregisterHotKey(std::ptr::null_mut(), HOTKEY_ID);
            }
        });

        match rx.recv() {
            Ok(true) => Some(Self { active }),
            _ => None,
        }
    }
}

impl Drop for HotkeyHandle {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Relaxed);
    }
}

pub fn available_modifiers() -> &'static [(u32, &'static str)] {
    &[
        (0x03, "CTRL + ALT"),
        (0x06, "CTRL + SHIFT"),
        (0x05, "SHIFT + ALT"),
    ]
}

pub fn available_keys() -> Vec<(u32, String)> {
    let mut keys = Vec::new();
    for code in 0x41u32..=0x5Au32 {
        let ch = (code as u8) as char;
        keys.push((code, ch.to_string()));
    }
    for f in 1u32..=12u32 {
        keys.push((0x70 + f - 1, format!("F{f}")));
    }
    keys
}
