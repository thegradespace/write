//! Gradespace Write: Dictate.
//!
//! The Mac already has dictation: it listens, turns speech into text on the computer, and types
//! the words into the focused window as an input method does. This crate asks the Mac to start
//! it, the same request the "Start Dictation…" item of an Edit menu sends. Write never touches
//! the microphone or the sound itself, so it needs no microphone permission.
//!
//! Windows has voice typing, opened with the Windows key and H. There this crate presses that
//! shortcut for the person, and the words arrive in the window the same way. Not yet tried on a
//! real Windows computer (2026-12-21).
//!
//! On other systems there is nothing to start yet, and [`start`] says so.

/// Why dictation did not start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unavailable {
    /// This operating system has no dictation Write can start.
    NotOnThisSystem,
    /// Called off the main thread, where the Mac's interface cannot be reached.
    NotOnMainThread,
    /// This version of macOS does not answer the request, or Windows did not take the shortcut.
    NotAnswered,
    /// Write is not the app in front, or nothing in its window is taking typing, so the system has
    /// nowhere to put the words. Asking it to listen anyway crashed the app (2026-12-21).
    NothingToTypeInto,
}

impl Unavailable {
    /// What to tell the person, in plain words, with the way out.
    pub fn message(self) -> &'static str {
        match self {
            Unavailable::NotOnThisSystem => {
                "Dictate works on a Mac and on Windows for now. On this computer, use the system's own dictation if it has one."
            }
            Unavailable::NothingToTypeInto => {
                "Dictate needs somewhere to type. Click in the page where the words should go, then press Dictate again."
            }
            Unavailable::NotOnMainThread | Unavailable::NotAnswered if cfg!(target_os = "windows") => {
                "Windows did not start voice typing. Click in the page, then press the Windows key and H together."
            }
            Unavailable::NotOnMainThread | Unavailable::NotAnswered => {
                "The Mac did not start dictation. Turn it on in System Settings, Keyboard, Dictation, then press its shortcut while the page has the cursor."
            }
        }
    }
}

/// Whether [`start`] can do anything on this system.
pub fn available() -> bool {
    cfg!(any(target_os = "macos", target_os = "windows"))
}

/// Ask the system to start listening. The words arrive in the focused window as typed text.
/// If dictation is switched off, the Mac itself asks the person whether to turn it on.
pub fn start() -> Result<(), Unavailable> {
    imp::start()
}

#[cfg(target_os = "macos")]
mod imp {
    use super::Unavailable;
    use objc2::runtime::{AnyObject, NSObjectProtocol};
    use objc2::{MainThreadMarker, msg_send, sel};
    use objc2_app_kit::{NSApplication, NSTextInputContext};

    pub(super) fn start() -> Result<(), Unavailable> {
        let mtm = MainThreadMarker::new().ok_or(Unavailable::NotOnMainThread)?;
        let app = NSApplication::sharedApplication(mtm);
        if !app.respondsToSelector(sel!(startDictation:)) {
            return Err(Unavailable::NotAnswered);
        }
        // The Mac sends dictated words to the active text input. With none (Write behind another
        // app, or nothing focused) `startDictation:` reads a missing input session inside the
        // system and the app dies, so refuse first.
        if !app.isActive() || NSTextInputContext::currentInputContext(mtm).is_none() {
            return Err(Unavailable::NothingToTypeInto);
        }
        // SAFETY: the application object answers `startDictation:` (checked above). It takes one
        // object argument, the sender, which may be nil, and returns nothing.
        #[allow(unsafe_code)]
        unsafe {
            let _: () = msg_send![&*app, startDictation: Option::<&AnyObject>::None];
        }
        Ok(())
    }
}

/// Windows: voice typing opens on the Windows key and H, and types into the window in front. The
/// shortcut is pressed for the person, only while Write is that window.
#[cfg(target_os = "windows")]
mod imp {
    use super::Unavailable;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_H, VK_LWIN};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

    fn key(vk: u16, up: bool) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: 0 } },
        }
    }

    pub(super) fn start() -> Result<(), Unavailable> {
        // The shortcut goes to whichever window is in front: sent while another app is there, it
        // would start voice typing into that app.
        let mut owner = 0u32;
        // SAFETY: `GetForegroundWindow` takes nothing and returns a handle or null;
        // `GetWindowThreadProcessId` is given that handle, checked for null, and a pointer to a
        // live `u32` it writes the owning process's id to.
        #[allow(unsafe_code)]
        let front = unsafe {
            let window = GetForegroundWindow();
            !window.is_null() && GetWindowThreadProcessId(window, &mut owner) != 0
        };
        if !front || owner != std::process::id() {
            return Err(Unavailable::NothingToTypeInto);
        }
        let keys = [key(VK_LWIN, false), key(VK_H, false), key(VK_H, true), key(VK_LWIN, true)];
        // SAFETY: `SendInput` reads `keys.len()` records of `size_of::<INPUT>()` bytes from a
        // live array of exactly that many, and keeps no pointer after it returns.
        #[allow(unsafe_code)]
        let sent = unsafe { SendInput(keys.len() as u32, keys.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
        if sent as usize == keys.len() { Ok(()) } else { Err(Unavailable::NotAnswered) }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod imp {
    pub(super) fn start() -> Result<(), super::Unavailable> {
        Err(super::Unavailable::NotOnThisSystem)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_reason_tells_the_person_what_to_do() {
        for reason in [Unavailable::NotOnThisSystem, Unavailable::NotOnMainThread, Unavailable::NotAnswered, Unavailable::NothingToTypeInto] {
            let text = reason.message();
            assert!(text.ends_with('.') && text.len() > 60, "{reason:?} needs a full sentence with a way out");
            assert!(!text.contains("error") && !text.contains("selector"), "{reason:?} must be in plain words");
        }
    }

    #[test]
    fn available_matches_the_system() {
        assert_eq!(available(), cfg!(any(target_os = "macos", target_os = "windows")));
    }

    /// Tests run off the main thread, so the Mac is never actually asked to listen here.
    #[test]
    fn start_off_the_main_thread_is_refused_not_a_crash() {
        let got = std::thread::spawn(start).join().expect("no panic");
        if cfg!(target_os = "macos") {
            assert_eq!(got, Err(Unavailable::NotOnMainThread));
        } else if cfg!(target_os = "windows") {
            // The test runner is not the window in front, so nothing is pressed.
            assert_eq!(got, Err(Unavailable::NothingToTypeInto));
        } else {
            assert_eq!(got, Err(Unavailable::NotOnThisSystem));
        }
    }
}
