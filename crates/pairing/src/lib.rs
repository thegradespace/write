//! Write on iPad: the handwriting setup on the Mac shows a QR code, a tablet on the same network
//! opens the link in its browser, and each character written there is sent back here.
//!
//! The Mac is the server, and only while the pairing is open ([`Pairing::start`] to
//! [`Pairing::stop`], or until it has been idle for [`Options::idle`]). It listens on its own
//! local network address on a port the system picks, and answers only requests that carry the
//! pairing's one-time token in their path; every other request gets `404` and nothing else. The
//! first device to open the page claims the pairing with a cookie, and any other device is turned
//! away. A character arrives as a small JSON body, is checked number by number, and is handed to
//! the app as an [`Event::Character`]. Nothing is stored on the tablet and nothing goes to the
//! internet: the page carries its own styles and script and asks for nothing else.
//!
//! The page is plain HTTP: a certificate for an address on a home network is not something a
//! browser would trust. The token is what keeps other devices on the network out.
//!
//! This crate knows nothing of handwriting itself: the app gives it the characters to ask for,
//! the ruled lines and the words to show ([`PadSetup`]), and turns what comes back into strokes.

#![cfg(not(target_arch = "wasm32"))]

mod body;
mod http;
mod net;
mod page;
mod server;
mod token;

use std::fmt;
use std::io;
use std::net::{IpAddr, SocketAddr, TcpListener};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

pub use body::{MAX_BODY_BYTES, MAX_POINTS_PER_STROKE, MAX_STROKES, MAX_TOTAL_POINTS};
pub use net::{lan_address, may_be_vpn};

/// How long a pairing waits without a request before it closes by itself.
pub const IDLE: Duration = Duration::from_secs(15 * 60);

/// What the tablet's page asks for, and how it looks.
#[derive(Clone, Debug)]
pub struct PadSetup {
    /// The characters to write, in the order the setup asks them, by step: each step's name and
    /// its characters. Only these characters are accepted back.
    pub groups: Vec<(String, Vec<char>)>,
    /// The ruled lines, as fractions of the (square) pad's height from the top: top, middle,
    /// baseline and tail.
    pub guides: [f32; 4],
    /// The pen's width, as a fraction of the pad's height.
    pub pen: f32,
    /// The words the page shows.
    pub words: Words,
}

/// The page's words, given by the app in the person's language.
#[derive(Clone, Debug)]
pub struct Words {
    /// The page title, such as "Write your handwriting".
    pub title: String,
    /// The instruction above the pad; `{character}` is the character to write.
    pub write: String,
    /// How to write it.
    pub hint: String,
    pub clear: String,
    /// Takes away the last stroke drawn.
    pub undo: String,
    pub back: String,
    pub next: String,
    /// The progress line; `{n}` is the character's place and `{total}` the number of characters.
    pub progress: String,
    pub sending: String,
    pub saved: String,
    pub not_saved: String,
    /// Shown when a character has as much drawing as one can hold.
    pub full: String,
    /// Shown after Clear on a character the Mac already has.
    pub cleared_saved: String,
    /// Shown after the last character when some did not reach the Mac; `{characters}` lists them.
    pub unsaved_list: String,
    /// Shown after the last character.
    pub finished: String,
    /// The answer to a second device that opens the link.
    pub refused: String,
    /// The accessible name of the pad; `{character}` is the character to write.
    pub pad: String,
}

impl Default for Words {
    fn default() -> Self {
        Words {
            title: "Write your handwriting".into(),
            write: "Write {character}".into(),
            hint: "Stand it on the line. Tall letters reach the top line; tails drop to the tail line.".into(),
            clear: "Clear".into(),
            undo: "Undo stroke".into(),
            back: "Back".into(),
            next: "Next".into(),
            progress: "{n} of {total}".into(),
            sending: "Sending…".into(),
            saved: "Saved on the Mac".into(),
            not_saved: "Not saved. Check the Mac is still showing the QR code.".into(),
            full: "That is as much as one character can hold. Tap Undo stroke or Clear to change it.".into(),
            cleared_saved: "The Mac keeps the saved one until you write a new one.".into(),
            unsaved_list: "Not saved yet: {characters}. Go back to them and tap Next.".into(),
            finished: "That was the last character. Finish on the Mac.".into(),
            refused: "This link is already in use on another device. Start a new pairing on the Mac.".into(),
            pad: "Writing pad for {character}".into(),
        }
    }
}

/// How long the pairing waits, and for whom.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Closes the pairing after this long without a request that carries the token.
    pub idle: Duration,
    /// The most time one whole request may take, however slowly its bytes arrive, so a few slow
    /// connections cannot hold every slot.
    pub request_deadline: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Options { idle: IDLE, request_deadline: Duration::from_secs(15) }
    }
}

/// One pen position from the tablet, in the pad's coordinates (fractions of its height, `y`
/// down), with the pen's pressure when the tablet reports one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PenPoint {
    pub x: f32,
    pub y: f32,
    pub pressure: Option<f32>,
}

/// What happened in a pairing, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A device opened the page and claimed the pairing.
    Connected,
    /// A character was written on the tablet: its strokes, each a pen-down to pen-up run.
    Character { ch: char, strokes: Vec<Vec<PenPoint>> },
    /// The pairing closed; the port is no longer open.
    Ended(End),
}

/// Why a pairing closed.
#[derive(Clone, Debug, PartialEq)]
pub enum End {
    /// [`Pairing::stop`], or the pairing was dropped.
    Stopped,
    /// Nothing came for [`Options::idle`].
    Idle,
    /// The listening socket failed.
    Failed(String),
}

/// Why a pairing could not start.
#[derive(Debug)]
pub enum StartError {
    /// This computer has no local network address to listen on.
    NoNetwork,
    /// The random source or the socket failed.
    Io(io::Error),
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StartError::NoNetwork => write!(f, "this computer is not on a local network"),
            StartError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for StartError {}

impl From<io::Error> for StartError {
    fn from(e: io::Error) -> Self {
        StartError::Io(e)
    }
}

/// Called from the server's threads whenever there is a new [`Event`], so the window can redraw.
pub type Notify = Arc<dyn Fn() + Send + Sync>;

/// The QR code of a pairing's link: `width` × `width` modules, row by row, `true` for dark.
#[derive(Clone, Debug, PartialEq)]
pub struct Qr {
    pub width: usize,
    pub dark: Vec<bool>,
}

impl Qr {
    /// Whether the module at column `x`, row `y` is dark.
    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        x < self.width && self.dark.get(y * self.width + x).copied().unwrap_or(false)
    }
}

/// An open pairing. Dropping it stops it.
pub struct Pairing {
    url: String,
    address: SocketAddr,
    events: Mutex<Receiver<Event>>,
    stop: Arc<AtomicBool>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl fmt::Debug for Pairing {
    /// The link carries the token, so it is left out.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pairing").field("address", &self.address).finish_non_exhaustive()
    }
}

impl Pairing {
    /// Opens a pairing on this computer's local network address ([`lan_address`]).
    pub fn start(setup: PadSetup, options: Options, notify: Notify) -> Result<Pairing, StartError> {
        let ip = lan_address().ok_or(StartError::NoNetwork)?;
        Pairing::start_at(ip, setup, options, notify)
    }

    /// Opens a pairing on `ip` (tests use the loopback address), on a port the system picks.
    pub fn start_at(ip: IpAddr, setup: PadSetup, options: Options, notify: Notify) -> Result<Pairing, StartError> {
        let token = token::Secret::new()?;
        let listener = TcpListener::bind(SocketAddr::new(ip, 0))?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let host = match address {
            SocketAddr::V4(a) => format!("{}:{}", a.ip(), a.port()),
            SocketAddr::V6(a) => format!("[{}]:{}", a.ip(), a.port()),
        };
        let url = format!("http://{host}/{}/", token.as_str());
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let shared = server::Shared::new(token, &setup, format!("http://{host}"));
        let thread = server::spawn(listener, shared, options, stop.clone(), tx, notify)?;
        Ok(Pairing { url, address, events: Mutex::new(rx), stop, thread: Mutex::new(Some(thread)) })
    }

    /// The link the tablet opens. It carries the token: show it, never log it.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Where the pairing listens.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// The events since the last call, oldest first.
    pub fn events(&self) -> Vec<Event> {
        let rx = self.events.lock().unwrap_or_else(PoisonError::into_inner);
        rx.try_iter().collect()
    }

    /// The link as a QR code.
    pub fn qr(&self) -> Option<Qr> {
        let code = qrcode::QrCode::with_error_correction_level(self.url.as_bytes(), qrcode::EcLevel::M).ok()?;
        let dark = code.to_colors().into_iter().map(|c| c == qrcode::Color::Dark).collect();
        Some(Qr { width: code.width(), dark })
    }

    /// Stops listening and waits until the port is closed. Stopping twice is harmless.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        let thread = self.thread.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }

    /// Whether the pairing has closed (stopped, idle or failed).
    pub fn is_closed(&self) -> bool {
        self.thread.lock().unwrap_or_else(PoisonError::into_inner).as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for Pairing {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests;
