//! Handwritings (`handwriting.*`): saving one builds its four fonts and puts them in the font list.
//!
//! One test: the handwritings kept for the session are one list for the whole test program.

use serde_json::{Value, json};
use wordcraft_doc::Pos;

use crate::Session;

fn families(s: &mut Session) -> Vec<String> {
    let list = s.run("font.list", &json!({"all": true})).unwrap();
    list["families"].as_array().unwrap().iter().filter_map(|f| f.as_str().map(str::to_string)).collect()
}

fn end_x(s: &mut Session, font: &str, text: &str) -> f32 {
    s.run("document.setText", &json!({"text": text})).unwrap();
    s.run("select.all", &json!({})).unwrap();
    s.run("format.font", &json!({"name": font})).unwrap();
    s.layout().caret_on(&Pos::body(0, text.len()), 0).unwrap().x
}

fn names(list: &Value) -> Vec<String> {
    list["handwritings"].as_array().unwrap().iter().filter_map(|h| h["name"].as_str().map(str::to_string)).collect()
}

/// A name is one font family, so it can be used once, and not for a font that exists.
fn names_are_used_once(s: &mut Session) {
    let twice = s.run("handwriting.save", &json!({"handwriting": {"name": "sample hand"}})).unwrap_err();
    assert!(twice.to_string().contains("already have a handwriting"), "{twice}");
    let taken = s.run("handwriting.save", &json!({"handwriting": {"name": "JetBrains Mono"}})).unwrap_err();
    assert!(taken.to_string().contains("already a font"), "{taken}");
    assert!(s.run("handwriting.save", &json!({"handwriting": {"name": "   "}})).is_err());
    // Its Thin and Marker fonts are names too: another handwriting may not take one, and so could never remove it.
    let thin = s.run("handwriting.save", &json!({"handwriting": {"name": "Sample Hand Thin"}})).unwrap_err();
    assert!(thin.to_string().contains("already a font called Sample Hand Thin"), "{thin}");
    // Only 24 characters reach the font's name, so a longer one is refused rather than cut.
    let long = s.run("handwriting.save", &json!({"handwriting": {"name": "A handwriting with a very long name"}})).unwrap_err();
    assert!(long.to_string().contains("24 characters"), "{long}");
    // Renaming to a font that exists is refused, and the handwriting keeps its name and fonts.
    let mut renamed = s.run("handwriting.get", &json!({"id": "sample-hand"})).unwrap()["handwriting"].clone();
    renamed["name"] = json!("JetBrains Mono");
    assert!(s.run("handwriting.save", &json!({"handwriting": renamed})).is_err());
    assert!(families(s).iter().any(|f| f == "Sample Hand Marker"), "its fonts are untouched");
    assert_eq!(s.run("handwriting.get", &json!({"id": "sample-hand"})).unwrap()["handwriting"]["name"], "Sample Hand");
    assert!(s.run("handwriting.save", &json!({})).is_err());
}

/// With `sample-hand` kept (renamed Other Hand), four more fit and a sixth does not.
fn five_are_kept_and_removing_makes_room(s: &mut Session) {
    // One with nothing written yet is kept, without fonts, and gets an id from its name.
    for n in 2..=5 {
        let saved = s.run("handwriting.save", &json!({"handwriting": {"name": format!("Hand {n}")}})).unwrap();
        assert_eq!(saved["id"], format!("hand-{n}"));
        assert_eq!(saved["families"], json!([]));
        assert_eq!(saved["written"], 0);
    }
    let sixth = s.run("handwriting.save", &json!({"handwriting": {"name": "Hand 6"}})).unwrap_err();
    assert!(sixth.to_string().contains('5'), "says the limit: {sixth}");
    assert_eq!(names(&s.run("handwriting.list", &json!({})).unwrap()).len(), 5);

    // Removed: gone from the list and from the fonts, and there is room for another.
    assert_eq!(s.run("handwriting.remove", &json!({"id": "sample-hand"})).unwrap()["removed"], "sample-hand");
    assert!(!families(s).iter().any(|f| f.starts_with("Other Hand")));
    assert!(s.run("handwriting.get", &json!({"id": "sample-hand"})).is_err());
    assert!(s.run("handwriting.remove", &json!({"id": "sample-hand"})).is_err());
    s.run("handwriting.save", &json!({"handwriting": {"name": "Hand 6"}})).unwrap();
    for id in ["hand-2", "hand-3", "hand-4", "hand-5", "hand-6"] {
        s.run("handwriting.remove", &json!({"id": id})).unwrap();
    }
    assert!(names(&s.run("handwriting.list", &json!({})).unwrap()).is_empty());
}

/// The fonts the first paragraph shows in: each run's, then its mark's.
fn shown(s: &Session) -> Vec<String> {
    let para = s.doc.para_at(&Pos::body(0, 0)).unwrap();
    let props = para.run_ranges().map(|(_, c)| c).chain(std::iter::once(&para.mark));
    props.map(|c| s.doc.styles.resolve_char(para.props.style.as_deref(), c).font.to_string()).collect()
}

fn size(s: &Session) -> f32 {
    let para = s.doc.para_at(&Pos::body(0, 0)).unwrap();
    s.doc.styles.resolve_char(para.props.style.as_deref(), para.props_at(1)).size
}

/// A heading in a handwritten letter keeps the handwriting and takes the heading's size; other fonts and styles with
/// a font of their own do as before.
fn headings_keep_the_handwriting() {
    const HAND: &str = "Sample Hand";
    let all_in = |s: &Session, font: &str| shown(s).iter().all(|f| f == font);
    // The whole page is in the handwriting: the document's own font.
    for (what, select) in [("a caret", false), ("the whole line", true)] {
        let mut s = Session::new(wordcraft_doc::Document::new());
        s.run("format.setDefault", &json!({"props": {"font": HAND}, "scope": "document"})).unwrap();
        s.run("text.insert", &json!({"text": "Dear Dad,"})).unwrap();
        if select {
            s.run("select.all", &json!({})).unwrap();
        }
        let body = size(&s);
        s.run("para.style", &json!({"style": "Heading1"})).unwrap();
        assert!(all_in(&s, HAND), "{what}: {:?}", shown(&s));
        assert!(size(&s) > body, "{what}: the heading's size");
        s.run("edit.undo", &json!({})).unwrap();
        assert_eq!(size(&s), body, "{what}: one undo takes the heading off");
        assert!(all_in(&s, HAND), "{what}: {:?}", shown(&s));
    }
    // Part of a line takes the heading's linked character style, in the handwriting.
    let mut s = Session::new(wordcraft_doc::Document::new());
    s.run("format.setDefault", &json!({"props": {"font": HAND}, "scope": "document"})).unwrap();
    s.run("text.insert", &json!({"text": "Dear Dad,"})).unwrap();
    s.sel = crate::Selection { anchor: Pos::body(0, 0), focus: Pos::body(0, 4) };
    s.run("para.style", &json!({"style": "Heading1"})).unwrap();
    assert!(all_in(&s, HAND), "part of a line: {:?}", shown(&s));
    // A heading chosen before anything is written.
    let mut s = Session::new(wordcraft_doc::Document::new());
    s.run("format.setDefault", &json!({"props": {"font": HAND}, "scope": "document"})).unwrap();
    s.run("para.style", &json!({"style": "Heading1"})).unwrap();
    s.run("text.insert", &json!({"text": "Dear Dad,"})).unwrap();
    assert!(all_in(&s, HAND), "an empty line: {:?}", shown(&s));
    // Handwriting set on the text itself, in an ordinary document: there and back to Normal.
    let mut s = Session::new(wordcraft_doc::Document::new());
    s.run("text.insert", &json!({"text": "Dear Dad,"})).unwrap();
    s.run("select.all", &json!({})).unwrap();
    s.run("format.font", &json!({"name": HAND})).unwrap();
    for style in ["Heading1", "Normal"] {
        s.run("para.style", &json!({"style": style})).unwrap();
        assert!(all_in(&s, HAND), "{style}: {:?}", shown(&s));
    }
    // A style with a font of its own brings it.
    s.run("styles.modify", &json!({"style": "Heading2", "chr": {"font": "JetBrains Mono"}})).unwrap();
    s.run("para.style", &json!({"style": "Heading2"})).unwrap();
    assert!(all_in(&s, "JetBrains Mono"), "{:?}", shown(&s));
    // Any other font the person chose stays too, with the heading's size; Normal takes it off, as in Word.
    s.run("para.style", &json!({"style": "Normal"})).unwrap();
    s.run("select.all", &json!({})).unwrap();
    s.run("format.font", &json!({"name": "JetBrains Mono"})).unwrap();
    let body = size(&s);
    s.run("para.style", &json!({"style": "Heading1"})).unwrap();
    assert!(all_in(&s, "JetBrains Mono"), "{:?}", shown(&s));
    assert!(size(&s) > body, "the heading's size");
    s.run("para.style", &json!({"style": "Normal"})).unwrap();
    assert!(!shown(&s).iter().any(|f| f == "JetBrains Mono"), "{:?}", shown(&s));
    // A font from a style of the person's own is one they chose.
    s.run("styles.create", &json!({"name": "My letter", "fromSelection": false})).unwrap();
    s.run("styles.modify", &json!({"style": "My letter", "chr": {"font": "JetBrains Mono"}})).unwrap();
    s.run("para.style", &json!({"style": "My letter"})).unwrap();
    s.run("para.style", &json!({"style": "Heading1"})).unwrap();
    assert!(all_in(&s, "JetBrains Mono"), "{:?}", shown(&s));
}

#[test]
fn a_saved_handwriting_becomes_fonts_and_at_most_five_are_kept() {
    const TEXT: &str = "A quick note, written by hand: 0123456789";
    let mut s = Session::new(wordcraft_doc::Document::new());
    let list = s.run("handwriting.list", &json!({})).unwrap();
    assert_eq!(list["max"], 5);
    assert_eq!(list["damaged"], json!([]));
    assert!(names(&list).is_empty(), "{list}");
    let missing = end_x(&mut s, "Sample Hand", TEXT);

    // Saving builds the fonts: a family with Regular and Bold, and one each for Thin and Marker.
    let saved = s.run("handwriting.addSample", &json!({})).unwrap();
    assert_eq!(saved["id"], "sample-hand");
    assert_eq!(saved["written"], saved["of"]);
    assert_eq!(saved["families"], json!(["Sample Hand", "Sample Hand Thin", "Sample Hand Marker"]));
    let fonts = families(&mut s);
    for family in ["Sample Hand", "Sample Hand Thin", "Sample Hand Marker"] {
        assert!(fonts.iter().any(|f| f == family), "{family} is in the font list: {fonts:?}");
    }
    // Text already set in it takes the handwriting's shapes, and the weights differ in width.
    let regular = s.layout().caret_on(&Pos::body(0, TEXT.len()), 0).unwrap().x;
    assert!((regular - missing).abs() > 1.0, "laid out in the handwriting: {regular} vs {missing}");
    let marker = end_x(&mut s, "Sample Hand Marker", TEXT);
    assert!(marker > regular, "the marker pen is wider: {marker} vs {regular}");
    assert!(crate::io::save_bytes("out.pdf", &s.doc).unwrap().starts_with(b"%PDF"));

    // The whole handwriting comes back for editing.
    let got = s.run("handwriting.get", &json!({"id": "sample-hand"})).unwrap();
    assert_eq!(got["handwriting"]["name"], "Sample Hand");
    assert!(got["handwriting"]["glyphs"]["A"]["strokes"].as_array().is_some_and(|strokes| !strokes.is_empty()), "the strokes of A are kept");

    names_are_used_once(&mut s);
    headings_keep_the_handwriting();

    // Renamed: the fonts move to the new name and the old families are gone.
    let mut renamed = got["handwriting"].clone();
    renamed["name"] = json!("Other Hand");
    let saved = s.run("handwriting.save", &json!({"handwriting": renamed})).unwrap();
    assert_eq!(saved["id"], "sample-hand");
    let fonts = families(&mut s);
    assert!(fonts.iter().any(|f| f == "Other Hand Thin") && !fonts.iter().any(|f| f.starts_with("Sample Hand")), "{fonts:?}");

    five_are_kept_and_removing_makes_room(&mut s);
}
