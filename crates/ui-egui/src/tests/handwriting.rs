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
