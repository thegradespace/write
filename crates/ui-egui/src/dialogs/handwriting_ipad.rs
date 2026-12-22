//! Write on iPad, in the handwriting setup: a QR code that opens a writing pad in the iPad's
//! browser, and the characters written there arriving here as if drawn on the Mac's pad.
//!
//! The server is `wordcraft_pairing`. It runs only while this panel is open: Stop, closing the
//! setup window (the form, and with it the last handle on the pairing, is dropped) or 15 minutes
//! without a request end it, and the port closes with it. Not on the web.

use std::net::IpAddr;
use std::sync::Arc;

use craft::theme::variant::Tone as NoticeTone;
use craft::ui::buttons::Button;
use craft::ui::contract::{Props as _, Show as _, ShowContainer as _};
use craft::ui::display::{Shade, Text};
use craft::ui::layout_components::{Row, Stack};
use craft::ui::notices::Notice;
use craft::ui::runtime::env::Label;
use craft::ui::style::TypeRole;
use egui::{Color32, Rect, Sense, Ui, vec2};
use wordcraft_handwriting::{CharGroup, Point, Sample, Stroke, pad};
use wordcraft_pairing::{End, Event, Notify, Options, PadSetup, Pairing, PenPoint, Qr, StartError, Words};

use crate::i18n::fmt;

/// The QR code's side, in points.
const QR_SIDE: f32 = 156.0;
/// How long the code is up without the iPad before the panel says what to check.
const WAIT_BEFORE_HELP: std::time::Duration = std::time::Duration::from_secs(20);
/// Light modules around the code, as a scanner expects.
const QUIET: usize = 3;

/// The Write on iPad panel of one setup window.
#[derive(Clone, Default)]
pub(crate) struct IpadPanel {
    pairing: Option<Arc<Pairing>>,
    qr: Option<Qr>,
    url: String,
    connected: bool,
    received: usize,
    /// When the code was put up, to say what to check if the iPad never arrives.
    since: Option<std::time::Instant>,
    /// The address listened on looks like a VPN's, which the iPad probably cannot reach.
    vpn: bool,
    /// Why the last pairing ended or could not start.
    note: Option<String>,
    /// Redrawing one letter: the iPad offers that letter alone.
    pub(crate) only: Option<char>,
}

impl PartialEq for IpadPanel {
    fn eq(&self, other: &Self) -> bool {
        let same = match (&self.pairing, &other.pairing) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        same && self.connected == other.connected && self.received == other.received && self.note == other.note
    }
}

fn label(text: impl Into<String>) -> Label {
    Label::from(text.into())
}

/// The address to listen on: this Mac's address on its network; the loopback in tests, which
/// play the iPad themselves.
fn listen_on() -> Option<IpAddr> {
    if cfg!(test) { Some(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)) } else { wordcraft_pairing::lan_address() }
}

/// What the iPad's page asks for and says, in the interface language.
pub(crate) fn pad_setup(pen: f32) -> PadSetup {
    let words = Words {
        title: tl!("Write your handwriting").to_string(),
        write: tl!("Write {character}").to_string(),
        hint: tl!("Stand it on the line. Tall letters reach the top line; tails drop to the tail line.").to_string(),
        clear: tl!("Clear").to_string(),
        undo: tl!("Undo stroke").to_string(),
        back: tl!("Back").to_string(),
        next: tl!("Next").to_string(),
        progress: tl!("{n} of {total}").to_string(),
        sending: tl!("Sending…").to_string(),
        saved: tl!("Saved on the Mac").to_string(),
        not_saved: tl!("Not saved. Check the Mac is still showing the QR code.").to_string(),
        full: tl!("That is as much as one character can hold. Tap Undo stroke or Clear to change it.").to_string(),
        cleared_saved: tl!("The Mac keeps the saved one until you write a new one.").to_string(),
        unsaved_list: tl!("Not saved yet: {characters}. Go back to them and tap Next.").to_string(),
        finished: tl!("That was the last character. Finish on the Mac.").to_string(),
        refused: tl!("This link is already in use on another device. Start a new pairing on the Mac.").to_string(),
        pad: tl!("Writing pad for {character}").to_string(),
    };
    PadSetup {
        groups: CharGroup::ALL.into_iter().map(|g| (tl!(g.label()).to_string(), g.chars())).collect(),
        guides: [pad::TOP, pad::MIDDLE, pad::BASELINE, pad::TAIL],
        pen,
        words,
    }
}

/// A character from the iPad as the Mac's pad would have kept it. The model keeps centrelines
/// only, so the pen's pressure is not stored.
pub(crate) fn sample_of(strokes: Vec<Vec<PenPoint>>) -> Sample {
    Sample { strokes: strokes.into_iter().map(|s| Stroke { points: s.into_iter().map(|p| Point { x: p.x, y: p.y }).collect() }).collect() }
}

/// Where the context keeps the panel's open pairing, for [`pairing_open`].
fn open_id() -> egui::Id {
    egui::Id::unique("write-on-ipad-pairing")
}

/// Whether the handwriting setup's Write on iPad is listening in this app: an iPad may be in the
/// middle of writing, so a close asks first. The panel keeps the pairing; closing the setup, Stop
/// or the idle limit ends it, and this turns false then.
pub(crate) fn pairing_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<std::sync::Weak<Pairing>>(open_id())).and_then(|w| w.upgrade()).is_some_and(|p| !p.is_closed())
}

impl IpadPanel {
    pub(crate) fn is_open(&self) -> bool {
        self.pairing.is_some()
    }

    /// The link the iPad opens (tests play the iPad with it).
    #[cfg(test)]
    pub(crate) fn url(&self) -> &str {
        &self.url
    }

    /// Opens a pairing; `pen` is the Regular pen's width in pad heights.
    pub(crate) fn start(&mut self, ctx: &egui::Context, pen: f32) {
        self.stop();
        self.note = None;
        let wake = ctx.clone();
        let notify: Notify = Arc::new(move || wake.request_repaint());
        let started = match listen_on() {
            Some(ip) => {
                self.vpn = !cfg!(test) && wordcraft_pairing::may_be_vpn(ip);
                let mut setup = pad_setup(pen);
                if let Some(c) = self.only {
                    // The letter being redrawn comes first, on its own; the rest follow in
                    // their usual steps, so the person can go on to others without starting
                    // again from the Mac (John, 22/12: "it didn't let me add another").
                    for group in &mut setup.groups {
                        group.1.retain(|&other| other != c);
                    }
                    setup.groups.retain(|group| !group.1.is_empty());
                    setup.groups.insert(0, (tl!("Redraw").to_string(), vec![c]));
                }
                Pairing::start_at(ip, setup, Options::default(), notify)
            }
            None => Err(StartError::NoNetwork),
        };
        match started {
            Ok(pairing) => {
                self.qr = pairing.qr();
                self.url = pairing.url().to_string();
                log::info!("Write on iPad: pairing started on {}", pairing.address().ip());
                let pairing = Arc::new(pairing);
                let weak = Arc::downgrade(&pairing);
                ctx.data_mut(|d| d.insert_temp(open_id(), weak));
                self.pairing = Some(pairing);
                self.since = Some(std::time::Instant::now());
            }
            Err(StartError::NoNetwork) => {
                self.note = Some(tl!("This Mac is not on a network. Join the same Wi-Fi as the iPad, then try again.").to_string());
            }
            Err(StartError::Io(e)) => {
                self.note = Some(fmt(tl!("Write on iPad could not start: {error}"), &[("error", &e.to_string())]));
            }
        }
    }

    /// Ends the pairing; the port is closed when this returns.
    pub(crate) fn stop(&mut self) {
        if let Some(pairing) = self.pairing.take() {
            pairing.stop();
        }
        self.qr = None;
        self.url.clear();
        self.connected = false;
        self.received = 0;
        self.since = None;
    }

    /// True once the code has been up this long with no word from the iPad, when the likely
    /// cause is a firewall or a different network rather than a slow person.
    fn overdue(&self) -> bool {
        !self.connected && self.since.is_some_and(|t| t.elapsed() >= WAIT_BEFORE_HELP)
    }

    /// The characters that arrived since the last call, in order.
    pub(crate) fn poll(&mut self) -> Vec<(char, Sample)> {
        let Some(pairing) = &self.pairing else { return Vec::new() };
        let mut arrived = Vec::new();
        let mut ended = None;
        for event in pairing.events() {
            match event {
                Event::Connected => {
                    if !self.connected {
                        log::info!("Write on iPad: the iPad connected");
                    }
                    self.connected = true;
                }
                Event::Character { ch, strokes } => {
                    self.received += 1;
                    arrived.push((ch, sample_of(strokes)));
                }
                Event::Ended(end) => ended = Some(end),
            }
        }
        if let Some(end) = ended {
            log::info!("Write on iPad: pairing ended ({end:?}) after {} characters", self.received);
            self.stop();
            self.note = Some(match end {
                End::Idle => tl!("Write on iPad stopped after 15 minutes without use.").to_string(),
                End::Stopped => tl!("Write on iPad has stopped.").to_string(),
                End::Failed(e) => fmt(tl!("Write on iPad stopped: {error}"), &[("error", &e)]),
            });
        }
        arrived
    }

    /// The button, or the panel while pairing. `pen` is as for [`start`](Self::start).
    pub(crate) fn show(&mut self, ui: &mut Ui, pen: f32) {
        if !self.is_open() {
            if Button::new(label(tl!("Write on iPad"))).icon(crate::icons::id("pen")).show(ui).clicked() {
                self.start(ui.ctx(), pen);
            }
            if let Some(note) = &self.note {
                Text::new(label(note.clone())).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
            }
            return;
        }
        Row::new().show(ui, |ui, _| {
            self.code(ui);
            Stack::new().show(ui, |ui, _| {
                let status = if self.connected {
                    fmt(tl!("iPad connected · {n} received"), &[("n", &self.received.to_string())])
                } else {
                    tl!("Waiting for the iPad…").to_string()
                };
                Text::new(label(status)).role(TypeRole::Heading).show(ui);
                Text::new(label(tl!("Scan the code with the iPad's camera and write in Safari."))).role(TypeRole::Caption).show(ui);
                if Button::new(label(tl!("Stop"))).id_salt("handwriting-ipad-stop").show(ui).clicked() {
                    self.stop();
                }
            });
        });
        Text::new(label(self.url.clone())).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
        Text::new(label(tl!("The iPad and this Mac need to be on the same Wi-Fi. Nothing is sent over the internet.")))
            .role(TypeRole::Caption)
            .shade(Shade::Muted)
            .show(ui);
        Text::new(label(tl!("If macOS asks whether to accept incoming connections, choose Allow.")))
            .role(TypeRole::Caption)
            .shade(Shade::Muted)
            .show(ui);
        Text::new(label(tl!("The link is not encrypted, so use it on a Wi-Fi you trust, such as at home, not on public Wi-Fi.")))
            .role(TypeRole::Caption)
            .shade(Shade::Muted)
            .show(ui);
        if self.vpn {
            Notice::new(NoticeTone::Warn, tl!("This Mac seems to be on a VPN, so the iPad may not reach it. Turn the VPN off while you write on the iPad, then press Stop and Write on iPad again.").to_string())
                .show(ui);
        }
        if self.overdue() {
            Notice::new(
                NoticeTone::Warn,
                tl!("Nothing from the iPad yet. Check that both are on the same Wi-Fi. If the page does not open on the iPad, this Mac's firewall may be blocking it: in System Settings > Network > Firewall > Options, allow Gradespace Write and turn off stealth mode, or ask whoever looks after this Mac.").to_string(),
            )
            .show(ui);
        } else if !self.connected {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        }
    }

    /// The QR code, dark on white whatever the theme, so a camera reads it.
    fn code(&self, ui: &mut Ui) {
        let (rect, response) = ui.allocate_exact_size(vec2(QR_SIDE, QR_SIDE), Sense::hover());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, tl!("QR code for the iPad link")));
        let Some(qr) = &self.qr else { return };
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 6.0, Color32::WHITE);
        let modules = qr.width + 2 * QUIET;
        let size = (QR_SIDE / modules as f32).floor().max(1.0);
        let origin = rect.center() - vec2(size * qr.width as f32, size * qr.width as f32) / 2.0;
        let ink = Color32::from_rgb(0x14, 0x16, 0x2B);
        for y in 0..qr.width {
            for x in 0..qr.width {
                if qr.is_dark(x, y) {
                    painter.rect_filled(Rect::from_min_size(origin + vec2(x as f32 * size, y as f32 * size), vec2(size, size)), 0.0, ink);
                }
            }
        }
    }
}
