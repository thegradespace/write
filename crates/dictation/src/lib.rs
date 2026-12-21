//! Gradespace Write: Dictate.
//!
//! The Mac already has dictation: it listens, turns speech into text on the computer, and types
//! the words into the focused window as an input method does. This crate asks the Mac to start
//! it, the same request the "Start Dictation…" item of an Edit menu sends. Write never touches
//! the microphone or the sound itself, so it needs no microphone permission.
//!
//! On other systems there is nothing to start yet, and [`start`] says so.

/// Why dictation did not start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unavailable {
    /// This operating system has no dictation Write can start.
    NotOnThisSystem,
    /// Called off the main thread, where the Mac's interface cannot be reached.
    NotOnMainThread,
    /// This version of macOS does not answer the request.
    NotAnswered,
    /// Write is not the app in front, or nothing in its window is taking typing, so the Mac has
    /// nowhere to put the words. Asking it to listen anyway crashed the app (2026-12-21).
    NothingToTypeInto,
}

impl Unavailable {
    /// What to tell the person, in plain words, with the way out.
    pub fn message(self) -> &'static str {
        match self {
            Unavailable::NotOnThisSystem => {
                "Dictate works on a Mac for now. On this computer, use the system's own dictation: on Windows, press the Windows key and H."
            }
            Unavailable::NothingToTypeInto => {
                "Dictate needs somewhere to type. Click in the page where the words should go, then press Dictate again."
            }
            Unavailable::NotOnMainThread | Unavailable::NotAnswered => {
                "The Mac did not start dictation. Turn it on in System Settings, Keyboard, Dictation, then press its shortcut while the page has the cursor."
            }
        }
    }
}

/// Whether [`start`] can do anything on this system.
pub fn available() -> bool {
    cfg!(target_os = "macos")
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

#[cfg(not(target_os = "macos"))]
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
        assert_eq!(available(), cfg!(target_os = "macos"));
    }

    /// Tests run off the main thread, so the Mac is never actually asked to listen here.
    #[test]
    fn start_off_the_main_thread_is_refused_not_a_crash() {
        let got = std::thread::spawn(start).join().expect("no panic");
        if cfg!(target_os = "macos") {
            assert_eq!(got, Err(Unavailable::NotOnMainThread));
        } else {
            assert_eq!(got, Err(Unavailable::NotOnThisSystem));
        }
    }
}
