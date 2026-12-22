//! The handwriting screens: writing a character on the pad with the pointer, and saving it as fonts.

use super::*;
use egui_kittest::kittest::Queryable;

/// Up to five handwritings are kept, so the list offers a new one until then; the pad takes a
/// stroke drawn with the pointer, shows it counted on its step, and Save turns it into fonts.
#[test]
fn a_character_drawn_on_the_pad_is_saved_as_fonts() {
    use egui::accesskit::Role;
    let mut a = app();
    a.run("ui.dialog", json!({"name": "handwritingSetup"})).unwrap();
    let mut h = harness(a);
    h.run_steps(4);
    assert!(h.query_by_label("Capitals 0/26").is_some(), "nothing is written yet");
    let pad = h.get_by_label("Writing pad for A").rect();
    assert!(pad.width() > 200.0 && (pad.width() - pad.height()).abs() < 1.0, "the pad is a square to write in: {pad:?}");

    // One stroke: down the left leg of an A.
    let at = |x: f32, y: f32| pad.min + egui::vec2(pad.width() * x, pad.height() * y);
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    h.event(egui::Event::PointerMoved(at(0.5, 0.22)));
    h.event(button(at(0.5, 0.22), true));
    h.step();
    for n in 1..=8 {
        let t = n as f32 / 8.0;
        h.event(egui::Event::PointerMoved(at(0.5 - 0.2 * t, 0.22 + 0.49 * t)));
        h.step();
    }
    h.event(button(at(0.3, 0.71), false));
    h.run_steps(3);
    assert!(h.query_by_label("Capitals 1/26").is_some(), "the stroke is kept and A counts as written");
    assert!(h.query_by_label("Writing pad for A").is_some(), "the pad stays on the character until Next");

    h.get_by_role_and_label(Role::Button, "Next").click();
    h.run_steps(2);
    assert!(h.query_by_label("Writing pad for B").is_some(), "Next moves to the following character");

    h.get_by_role_and_label(Role::Button, "Save handwriting").click();
    h.run_steps(4);
    let list = h.state_mut().run("handwriting.list", json!({})).unwrap();
    let saved = list["handwritings"].as_array().unwrap().iter().find(|x| x["name"] == "My Handwriting").cloned().expect("it is saved");
    assert_eq!(saved["written"], 1, "{saved}");
    assert_eq!(saved["families"], json!(["My Handwriting", "My Handwriting Thin", "My Handwriting Marker"]));
    let got = h.state_mut().run("handwriting.get", json!({"id": saved["id"]})).unwrap();
    let points = got["handwriting"]["glyphs"]["A"]["strokes"][0]["points"].as_array().map(Vec::len).unwrap_or(0);
    assert!(points >= 5, "the stroke keeps its shape, not only its ends: {points} points");
    h.state_mut().run("handwriting.remove", json!({"id": saved["id"]})).unwrap();
}

// ---------------------------------------------------------------------------------------------
// Write on iPad: the tests play the iPad over real loopback sockets.
// ---------------------------------------------------------------------------------------------

mod ipad {
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpStream};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use craft::ui::dialog::dialog_id;
    use egui::accesskit::Role;
    use egui_kittest::kittest::Queryable;
    use serde_json::json;
    use wordcraft_handwriting::{Handwriting, Weight, build_font};
    use wordcraft_pairing::{Event, Options, Pairing};

    use crate::dialogs::handwriting::SetupForm;
    use crate::dialogs::handwriting_ipad::sample_of;
    use crate::dialogs::host::FormHost;

    /// The iPad: the address and path of a pairing link.
    struct Ipad {
        addr: SocketAddr,
        path: String,
        cookie: String,
    }

    fn request(addr: SocketAddr, raw: &str) -> (u16, String) {
        let mut s = TcpStream::connect(addr).expect("the pairing listens");
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        s.write_all(raw.as_bytes()).unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        let status = out.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
        (status, out)
    }

    impl Ipad {
        /// Opens the link as Safari would, and keeps the cookie the Mac gives the first device.
        fn open(url: &str) -> Ipad {
            let rest = url.strip_prefix("http://").expect("a plain local link");
            let (host, path) = rest.split_once('/').unwrap();
            let addr: SocketAddr = host.parse().unwrap();
            let path = format!("/{path}");
            let (status, reply) = request(addr, &format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n"));
            assert_eq!(status, 200, "{reply}");
            let cookie = reply.lines().find_map(|l| l.strip_prefix("Set-Cookie: ")).unwrap().split(';').next().unwrap().to_string();
            Ipad { addr, path, cookie }
        }

        /// Writes `ch` with `strokes` (pad coordinates) and taps Next.
        fn write(&self, ch: char, strokes: &[&[(f32, f32)]]) -> u16 {
            let strokes: Vec<Vec<[f32; 3]>> = strokes.iter().map(|s| s.iter().map(|(x, y)| [*x, *y, 0.5]).collect()).collect();
            let body = json!({"ch": ch.to_string(), "strokes": strokes}).to_string();
            let raw = format!(
                "POST {}char HTTP/1.1\r\nHost: {}\r\nCookie: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                self.path,
                self.addr,
                self.cookie,
                body.len()
            );
            request(self.addr, &raw).0
        }
    }

    fn form(h: &egui_kittest::Harness<'static, crate::WordApp>) -> Option<SetupForm> {
        h.state().dialog_host.get_by_id::<FormHost<SetupForm>>(dialog_id("handwritingSetup")).map(|host| host.form().clone())
    }

    fn port_closed(addr: SocketAddr) -> bool {
        TcpStream::connect_timeout(&addr, Duration::from_millis(500)).is_err()
    }

    /// Write on iPad shows a QR code; a character written on the iPad appears in the setup as if
    /// drawn on the Mac's pad; Stop closes the port.
    #[test]
    fn a_character_written_on_the_ipad_appears_in_the_setup() {
        let mut a = super::app();
        a.run("ui.dialog", json!({"name": "handwritingSetup"})).unwrap();
        let mut h = super::harness(a);
        h.run_steps(4);
        assert!(h.query_by_label("QR code for the iPad link").is_none(), "nothing listens until asked");
        h.get_by_role_and_label(Role::Button, "Write on iPad").click();
        h.run_steps(3);
        assert!(h.query_by_label("QR code for the iPad link").is_some(), "the QR code shows");
        assert!(h.query_by_label("Waiting for the iPad…").is_some());
        assert!(h.query_by_label("The iPad and this Mac need to be on the same Wi-Fi. Nothing is sent over the internet.").is_some());
        let url = form(&h).unwrap().ipad.url().to_string();
        assert!(h.query_by_label(&url).is_some(), "the link is written out");

        let ipad = Ipad::open(&url);
        assert_eq!(ipad.write('B', &[&[(0.35, 0.22), (0.35, 0.71)], &[(0.35, 0.22), (0.6, 0.35), (0.35, 0.46), (0.62, 0.6), (0.35, 0.71)]]), 200);
        let deadline = Instant::now() + Duration::from_secs(10);
        while h.query_by_label("iPad connected · 1 received").is_none() && Instant::now() < deadline {
            h.run_steps(1);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(h.query_by_label("iPad connected · 1 received").is_some(), "the count goes up");
        let got = form(&h).unwrap();
        let b = got.handwriting.glyphs.get(&'B').expect("B is in the form's samples");
        assert_eq!(b.strokes.len(), 2);
        assert_eq!(b.strokes[1].points.len(), 5);
        assert!(h.query_by_label("Capitals 1/26").is_some(), "B counts as written");
        assert!(h.query_by_label("Writing pad for B").is_some(), "the pad shows what arrived");

        let addr: SocketAddr = url["http://".len()..].split_once('/').unwrap().0.parse().unwrap();
        h.get_by_role_and_label(Role::Button, "Stop").click();
        h.run_steps(2);
        assert!(port_closed(addr), "Stop closes the port");
        assert!(h.query_by_label("QR code for the iPad link").is_none());
        assert!(form(&h).unwrap().handwriting.glyphs.contains_key(&'B'), "what arrived stays");
    }

    /// Closing the setup window ends the pairing too.
    #[test]
    fn closing_the_setup_window_closes_the_port() {
        let mut a = super::app();
        a.run("ui.dialog", json!({"name": "handwritingSetup"})).unwrap();
        let mut h = super::harness(a);
        h.run_steps(4);
        h.get_by_role_and_label(Role::Button, "Write on iPad").click();
        h.run_steps(3);
        let url = form(&h).unwrap().ipad.url().to_string();
        let addr: SocketAddr = url["http://".len()..].split_once('/').unwrap().0.parse().unwrap();
        assert!(!port_closed(addr));
        h.get_by_role_and_label(Role::Button, "Cancel").click();
        h.run_steps(4);
        assert!(form(&h).is_none(), "the window closed");
        assert!(port_closed(addr), "nothing listens once the setup window is gone");
    }

    /// Closing Write while an iPad may be writing holds once and says why, and closing again goes
    /// on. Once Write on iPad stops, a close goes straight through.
    #[test]
    fn closing_write_while_the_ipad_is_paired_asks_first() {
        let mut a = super::app();
        a.run("ui.dialog", json!({"name": "handwritingSetup"})).unwrap();
        let mut h = super::harness(a);
        h.run_steps(4);
        assert!(h.state_mut().close_requested(), "nothing is paired: the close goes on");
        h.get_by_role_and_label(Role::Button, "Write on iPad").click();
        h.run_steps(3);
        assert!(!h.state_mut().close_requested(), "the first close holds while the iPad may be writing");
        let said = h.state().status.as_ref().map(|s| s.text.clone()).unwrap_or_default();
        assert!(said.contains("Write on iPad is still open"), "{said}");
        assert!(h.state_mut().close_requested(), "a second close goes on");

        h.state_mut().ipad_close_held = None;
        h.get_by_role_and_label(Role::Button, "Stop").click();
        h.run_steps(2);
        assert!(h.state_mut().close_requested(), "stopped: the close goes on at once");
    }

    /// Redraw this letter: the letter before the cursor, in a handwriting font, names that
    /// handwriting and letter; the setup opens on it, and Write on iPad offers that letter first,
    /// then the others.
    #[test]
    fn a_letter_in_a_handwriting_font_is_redrawn_on_the_ipad() {
        let mut a = super::app();
        // Its own handwriting: other tests add and remove the shared sample at the same time.
        let mut hw = wordcraft_handwriting::sample_handwriting();
        hw.id = String::new();
        hw.name = "Redraw Test Hand".into();
        let saved = a.run("handwriting.save", json!({"handwriting": hw})).unwrap();
        let id = saved["id"].as_str().unwrap().to_string();
        assert!(crate::dialogs::handwriting::redraw_target(&mut a).is_none(), "the text isn't in a handwriting yet");
        a.run("format.font", json!({"name": "Redraw Test Hand"})).unwrap();
        a.run("text.insert", json!({"text": "Hag"})).unwrap();
        assert_eq!(crate::dialogs::handwriting::redraw_target(&mut a), Some((id.clone(), 'g')), "the letter before the cursor");

        a.run("ui.dialog", json!({"name": "handwritingSetup", "id": id, "char": "g"})).unwrap();
        let mut h = super::harness(a);
        h.run_steps(4);
        assert!(h.query_by_label("Writing pad for g").is_some(), "the setup opens on that letter");
        h.get_by_role_and_label(Role::Button, "Write on iPad").click();
        h.run_steps(3);
        let url = form(&h).unwrap().ipad.url().to_string();
        let ipad = Ipad::open(&url);
        assert_eq!(ipad.write('g', &[&[(0.5, 0.42), (0.5, 0.85)]]), 200);
        assert_eq!(ipad.write('A', &[&[(0.3, 0.22), (0.3, 0.71)]]), 200, "other letters can be written after it");
        let deadline = Instant::now() + Duration::from_secs(10);
        let is_new = |h: &egui_kittest::Harness<'static, crate::WordApp>| {
            form(h).unwrap().handwriting.glyphs.get(&'g').is_some_and(|g| {
                g.strokes.len() == 1 && g.strokes[0].points.first().is_some_and(|p| (p.x - 0.5).abs() < 0.01 && (p.y - 0.42).abs() < 0.01)
            })
        };
        while !is_new(&h) && Instant::now() < deadline {
            h.run_steps(1);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(is_new(&h), "the g written on the iPad replaces the old one");
        h.get_by_role_and_label(Role::Button, "Stop").click();
        h.run_steps(2);
        h.state_mut().run("handwriting.remove", json!({"id": id})).unwrap();
    }

    /// Characters posted through the server, then the setup's own save: a handwriting with fonts
    /// in all four weights.
    #[test]
    fn characters_from_the_ipad_save_as_four_weights() {
        let notify: wordcraft_pairing::Notify = Arc::new(|| {});
        let setup = crate::dialogs::handwriting_ipad::pad_setup(0.04);
        let pairing = Pairing::start_at(std::net::Ipv4Addr::LOCALHOST.into(), setup, Options::default(), notify).unwrap();
        let ipad = Ipad::open(pairing.url());
        let written: [(char, &[&[(f32, f32)]]); 4] = [
            ('H', &[&[(0.3, 0.22), (0.3, 0.71)], &[(0.6, 0.22), (0.6, 0.71)], &[(0.3, 0.46), (0.6, 0.46)]]),
            ('i', &[&[(0.45, 0.42), (0.45, 0.71)], &[(0.45, 0.3)]]),
            ('7', &[&[(0.3, 0.22), (0.62, 0.22), (0.4, 0.71)]]),
            ('?', &[&[(0.35, 0.3), (0.5, 0.22), (0.62, 0.32), (0.5, 0.5), (0.5, 0.6)], &[(0.5, 0.7)]]),
        ];
        for (ch, strokes) in written {
            assert_eq!(ipad.write(ch, strokes), 200, "{ch}");
        }
        let mut hw = Handwriting::new("", "Tablet Hand");
        let deadline = Instant::now() + Duration::from_secs(10);
        while hw.glyphs.len() < written.len() && Instant::now() < deadline {
            for event in pairing.events() {
                if let Event::Character { ch, strokes } = event {
                    hw.glyphs.insert(ch, sample_of(strokes));
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        pairing.stop();
        assert_eq!(hw.glyphs.keys().copied().collect::<String>(), "7?Hi", "all four arrived");

        let mut a = super::app();
        a.run("handwriting.save", json!({"handwriting": hw})).expect("the setup's save runs");
        let list = a.run("handwriting.list", json!({})).unwrap();
        let entry = list["handwritings"].as_array().unwrap().iter().find(|x| x["name"] == "Tablet Hand").cloned().expect("it is saved");
        assert_eq!(entry["written"], 4, "{entry}");
        assert_eq!(entry["families"], json!(["Tablet Hand", "Tablet Hand Thin", "Tablet Hand Marker"]), "Regular and Bold, Thin, Marker");
        let got = a.run("handwriting.get", json!({"id": entry["id"]})).unwrap();
        let stored: Handwriting = serde_json::from_value(got["handwriting"].clone()).unwrap();
        for weight in Weight::ALL {
            let font = build_font(&stored, weight).unwrap_or_else(|e| panic!("{weight:?}: {e}"));
            assert!(font.len() > 500, "{weight:?} is a real font");
        }
        a.run("handwriting.remove", json!({"id": entry["id"]})).unwrap();
    }
}
