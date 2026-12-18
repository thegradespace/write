use std::collections::BTreeSet;

use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use skrifa::string::StringId;
use skrifa::{FontRef, MetadataProvider};

use crate::{
    CharGroup, FontError, Handwriting, Library, LibraryError, MAX_HANDWRITINGS, Point, Sample, Stroke, Weight, build_font, charset, family_name,
    file_name, pad, sample_handwriting,
};

fn stroke(points: &[(f32, f32)]) -> Stroke {
    Stroke { points: points.iter().map(|&(x, y)| Point { x, y }).collect() }
}

fn sample(strokes: &[&[(f32, f32)]]) -> Sample {
    Sample { strokes: strokes.iter().map(|s| stroke(s)).collect() }
}

/// A straight stem from the top line to the baseline.
fn stem() -> Sample {
    sample(&[&[(0.5, pad::TOP), (0.5, pad::BASELINE)]])
}

/// A round letter between the middle line and the baseline, drawn as 40 pen positions.
fn round() -> Sample {
    let (cy, r) = ((pad::MIDDLE + pad::BASELINE) / 2.0, (pad::BASELINE - pad::MIDDLE) / 2.0);
    let points: Vec<(f32, f32)> = (0..=40)
        .map(|i| {
            let a = i as f32 / 40.0 * std::f32::consts::TAU;
            (0.5 + r * a.cos(), cy + r * a.sin())
        })
        .collect();
    sample(&[&points])
}

/// Three strokes with sharp corners, like a capital A.
fn pointed() -> Sample {
    sample(&[&[(0.3, pad::BASELINE), (0.5, pad::TOP), (0.7, pad::BASELINE)], &[(0.38, 0.55), (0.62, 0.55)]])
}

fn hand() -> Handwriting {
    let mut hw = Handwriting::new("my-hand", "My Hand");
    hw.glyphs.insert('l', stem());
    hw.glyphs.insert('o', round());
    hw.glyphs.insert('A', pointed());
    hw.glyphs.insert('.', sample(&[&[(0.5, 0.7)]]));
    hw
}

#[derive(Default)]
struct Count {
    contours: usize,
    segments: usize,
    cubics: usize,
}

impl OutlinePen for Count {
    fn move_to(&mut self, _: f32, _: f32) {
        self.contours += 1;
    }
    fn line_to(&mut self, _: f32, _: f32) {
        self.segments += 1;
    }
    fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {
        self.segments += 1;
    }
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {
        self.cubics += 1;
    }
    fn close(&mut self) {}
}

fn count(font: &FontRef, ch: char) -> Count {
    let gid = font.charmap().map(ch).unwrap_or_else(|| panic!("{ch:?} is not in the font"));
    let glyph = font.outline_glyphs().get(gid).expect("glyph has an outline");
    let mut pen = Count::default();
    glyph.draw(DrawSettings::unhinted(Size::unscaled(), LocationRef::default()), &mut pen).expect("glyph draws");
    pen
}

fn bounds(font: &FontRef, ch: char) -> (f32, f32, f32, f32) {
    let gid = font.charmap().map(ch).expect("mapped");
    let b = font.glyph_metrics(Size::unscaled(), LocationRef::default()).bounds(gid).expect("bounds");
    (b.x_min, b.y_min, b.x_max, b.y_max)
}

fn advance(font: &FontRef, ch: char) -> f32 {
    let gid = font.charmap().map(ch).expect("mapped");
    font.glyph_metrics(Size::unscaled(), LocationRef::default()).advance_width(gid).expect("advance")
}

fn string(font: &FontRef, id: StringId) -> String {
    font.localized_strings(id).english_or_first().expect("name record").chars().collect()
}

#[test]
fn setup_asks_for_94_characters_in_four_steps() {
    let sizes: Vec<usize> = CharGroup::ALL.iter().map(|g| g.chars().len()).collect();
    assert_eq!(sizes, [26, 26, 10, 32]);
    let all: Vec<char> = charset().collect();
    assert_eq!(all.len(), 94);
    assert_eq!(all.iter().collect::<BTreeSet<_>>().len(), 94, "no character is asked twice");
    assert_eq!(all[0], 'A');
    assert_eq!(CharGroup::of('7'), Some(CharGroup::Numbers));
    assert_eq!(CharGroup::of('?'), Some(CharGroup::Symbols));
    assert_eq!(CharGroup::of(' '), None);
}

#[test]
fn progress_counts_written_characters_only() {
    let mut hw = Handwriting::new("h", "H");
    assert_eq!(hw.written(), 0);
    assert_eq!(hw.next_missing(), Some('A'));
    hw.glyphs.insert('A', pointed());
    hw.glyphs.insert('B', Sample::default());
    assert_eq!(hw.written(), 1, "a blank sample is not written");
    assert_eq!(hw.next_missing(), Some('B'));
}

#[test]
fn every_weight_builds_a_font_that_reads_back() {
    let hw = hand();
    for weight in Weight::ALL {
        let bytes = build_font(&hw, weight).expect("builds");
        let font = FontRef::new(&bytes).expect("parses");
        assert_eq!(font.head().expect("head").units_per_em(), 1000);
        // .notdef, space, and the four written characters.
        assert_eq!(font.maxp().expect("maxp").num_glyphs(), 6);
        for ch in ['l', 'o', 'A', '.'] {
            let c = count(&font, ch);
            assert!(c.contours >= 1 && c.segments >= 4, "{ch:?} at {weight:?} has an outline");
            assert_eq!(c.cubics, 0, "TrueType outlines hold no cubic curves");
        }
        assert_eq!(count(&font, 'A').contours, 2, "one outline per pen stroke");
        assert!(font.charmap().map('B').is_none(), "an unwritten character is left to the fallback font");
        assert_eq!(font.charmap().map(' '), font.charmap().map('\u{a0}'), "a no-break space is a space");
        assert!(advance(&font, ' ') > 100.0);
    }
}

#[test]
fn the_pad_lines_set_the_letter_heights() {
    let bytes = build_font(&hand(), Weight::Regular).expect("builds");
    let font = FontRef::new(&bytes).expect("parses");
    let half = Weight::Regular.pen_width() as f32 / 2.0;
    let (_, y_min, _, y_max) = bounds(&font, 'l');
    assert!((y_max - (700.0 + half)).abs() <= 2.0, "top line is 700 units up, plus half the pen: {y_max}");
    assert!((y_min + half).abs() <= 2.0, "the stem stands on the baseline: {y_min}");
    let (_, _, _, o_top) = bounds(&font, 'o');
    assert!((o_top - (414.0 + half)).abs() <= 6.0, "a small letter reaches the middle line: {o_top}");
    let os2 = font.os2().expect("os2");
    assert_eq!(os2.s_cap_height(), Some(700));
    assert_eq!(os2.sx_height(), Some(414));
}

#[test]
fn heavier_weights_are_thicker_and_wider() {
    let hw = hand();
    let widths: Vec<(f32, f32)> = Weight::ALL
        .iter()
        .map(|&w| {
            let bytes = build_font(&hw, w).expect("builds");
            let font = FontRef::new(&bytes).expect("parses");
            let (x_min, _, x_max, _) = bounds(&font, 'l');
            (x_max - x_min, advance(&font, 'l'))
        })
        .collect();
    for (i, w) in Weight::ALL.iter().enumerate() {
        assert!((widths[i].0 - w.pen_width() as f32).abs() <= 2.0, "a stem is as wide as the {w:?} pen: {}", widths[i].0);
    }
    assert!(widths.windows(2).all(|p| p[0].0 < p[1].0 && p[0].1 < p[1].1), "Thin < Regular < Bold < Marker: {widths:?}");
}

#[test]
fn ink_sits_inside_the_advance_width() {
    for weight in Weight::ALL {
        let bytes = build_font(&hand(), weight).expect("builds");
        let font = FontRef::new(&bytes).expect("parses");
        for ch in ['l', 'o', 'A', '.'] {
            let (x_min, _, x_max, _) = bounds(&font, ch);
            assert!(x_min >= 30.0 && x_max <= advance(&font, ch) - 30.0, "{ch:?} at {weight:?}: {x_min}..{x_max}");
        }
    }
}

#[test]
fn regular_and_bold_share_a_family_thin_and_marker_have_their_own() {
    let hw = hand();
    let names: Vec<(String, String, u16, bool)> = Weight::ALL
        .iter()
        .map(|&w| {
            let bytes = build_font(&hw, w).expect("builds");
            let font = FontRef::new(&bytes).expect("parses");
            let bold = font.head().expect("head").mac_style().bits() & 1 == 1;
            (string(&font, StringId::FAMILY_NAME), string(&font, StringId::SUBFAMILY_NAME), font.os2().expect("os2").us_weight_class(), bold)
        })
        .collect();
    assert_eq!(names[0], ("My Hand Thin".to_string(), "Regular".to_string(), 400, false));
    assert_eq!(names[1], ("My Hand".to_string(), "Regular".to_string(), 400, false));
    assert_eq!(names[2], ("My Hand".to_string(), "Bold".to_string(), 700, true));
    assert_eq!(names[3], ("My Hand Marker".to_string(), "Regular".to_string(), 400, false));
    assert_eq!(family_name(&hw, Weight::Thin), "My Hand Thin");
    assert_eq!(file_name(&hw, Weight::Bold), "my-hand-bold.ttf");
}

#[test]
fn postscript_name_is_plain_ascii_whatever_the_handwriting_is_called() {
    for (name, expected) in [("José's Hand", "JossHand-Regular"), ("手書き", "Handwriting-Regular"), ("  ", "Handwriting-Regular")] {
        let mut hw = hand();
        hw.name = name.to_string();
        let bytes = build_font(&hw, Weight::Regular).expect("builds");
        let font = FontRef::new(&bytes).expect("parses");
        assert_eq!(string(&font, StringId::POSTSCRIPT_NAME), expected);
    }
}

#[test]
fn the_same_strokes_give_the_same_bytes() {
    assert_eq!(build_font(&hand(), Weight::Bold).expect("builds"), build_font(&hand(), Weight::Bold).expect("builds"));
}

#[test]
fn nothing_written_is_an_error_not_an_empty_font() {
    let mut hw = Handwriting::new("h", "H");
    assert!(matches!(build_font(&hw, Weight::Regular), Err(FontError::Empty)));
    hw.glyphs.insert('a', Sample::default());
    hw.glyphs.insert('b', sample(&[&[(f32::NAN, 0.5), (0.5, f32::INFINITY)]]));
    assert!(matches!(build_font(&hw, Weight::Regular), Err(FontError::Empty)), "blank and unusable samples count as unwritten");
}

/// A small fixed-seed generator: the scribbles are the same on every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 40) as f32) / ((1u64 << 24) as f32)
    }
}

#[test]
fn any_scribble_builds() {
    let mut rng = Rng(7);
    let mut hw = Handwriting::new("scribble", "Scribble");
    for ch in charset() {
        let strokes = 1 + (rng.next() * 4.0) as usize;
        let mut sample = Sample::default();
        for _ in 0..strokes {
            let n = (rng.next() * 60.0) as usize;
            let (mut x, mut y) = (rng.next(), rng.next());
            let mut s = Stroke::default();
            for _ in 0..n {
                // Small steps with the odd jump, repeats and reversals: what a shaky hand produces.
                let jump = if rng.next() > 0.95 { 0.4 } else { 0.03 };
                x += (rng.next() - 0.5) * jump;
                y += (rng.next() - 0.5) * jump;
                s.points.push(Point { x, y });
                if rng.next() > 0.9 {
                    s.points.push(Point { x, y });
                }
            }
            sample.strokes.push(s);
        }
        hw.glyphs.insert(ch, sample);
    }
    for weight in Weight::ALL {
        let bytes = build_font(&hw, weight).unwrap_or_else(|e| panic!("{weight:?}: {e}"));
        let font = FontRef::new(&bytes).expect("parses");
        for ch in charset().filter(|c| !hw.glyphs[c].is_blank()) {
            assert_eq!(count(&font, ch).cubics, 0);
        }
    }
}

fn temp_library(tag: &str) -> Library {
    let dir = std::env::temp_dir().join(format!("gs-handwriting-test-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    Library::new(dir)
}

#[test]
fn a_person_keeps_at_most_five_handwritings() {
    let lib = temp_library("limit");
    assert!(lib.list().expect("a missing folder is an empty library").is_empty());
    for i in 0..MAX_HANDWRITINGS {
        lib.save(&Handwriting::new(format!("hand-{i}"), format!("Hand {i}"))).expect("saves");
    }
    assert_eq!(MAX_HANDWRITINGS, 5);
    assert!(matches!(lib.save(&Handwriting::new("hand-extra", "Extra")), Err(LibraryError::Full)));
    assert_eq!(lib.ids().expect("lists").len(), 5, "the refused one was not stored");

    let mut changed = hand();
    changed.id = "hand-2".to_string();
    lib.save(&changed).expect("changing an existing handwriting is not adding one");
    assert_eq!(lib.load("hand-2").expect("loads"), changed, "strokes come back exactly as saved");

    lib.remove("hand-0").expect("removes");
    lib.remove("hand-0").expect("removing twice is fine");
    lib.save(&Handwriting::new("hand-extra", "Extra")).expect("room again after removing one");
    assert_eq!(lib.ids().expect("lists").len(), 5);
    let _ = std::fs::remove_dir_all(lib.dir());
}

#[test]
fn identifiers_cannot_leave_the_library_folder() {
    let lib = temp_library("ids");
    for bad in ["", "../escape", "a/b", "a.b", "has space"] {
        assert!(matches!(lib.save(&Handwriting::new(bad, "X")), Err(LibraryError::BadId(_))), "{bad:?}");
        assert!(matches!(lib.load(bad), Err(LibraryError::BadId(_))), "{bad:?}");
        assert!(matches!(lib.remove(bad), Err(LibraryError::BadId(_))), "{bad:?}");
    }
    let _ = std::fs::remove_dir_all(lib.dir());
}

#[test]
fn a_damaged_file_is_reported_not_dropped() {
    let lib = temp_library("damaged");
    lib.save(&hand()).expect("saves");
    std::fs::write(lib.dir().join("broken.json"), "{ not json").expect("writes");
    assert!(matches!(lib.list(), Err(LibraryError::Corrupt(..))));
    // The readable ones are still offered, with the damaged file named and left in place.
    let (good, damaged) = lib.list_readable().expect("lists");
    assert_eq!(good, vec![hand()]);
    assert!(damaged.len() == 1 && damaged[0].contains("broken.json"), "{damaged:?}");
    assert!(lib.dir().join("broken.json").exists());
    assert_eq!(lib.load("my-hand").expect("the good one still loads"), hand());
    let _ = std::fs::remove_dir_all(lib.dir());
}

#[test]
fn the_sample_handwriting_has_every_character_of_the_setup() {
    let hw = sample_handwriting();
    assert_eq!(hw.written(), 94);
    assert_eq!(hw.next_missing(), None);
    assert_eq!(hw, sample_handwriting(), "it is the same every time");
    let bytes = build_font(&hw, Weight::Regular).expect("builds");
    let font = FontRef::new(&bytes).expect("parses");
    for ch in charset() {
        assert!(count(&font, ch).segments >= 4, "{ch:?} has an outline");
    }
    assert!(bytes.len() < 200_000, "a handwriting font stays small: {} bytes", bytes.len());
}

#[test]
fn corners_between_long_straight_lines_keep_their_point() {
    // Three pen positions only: a fast, straight-lined A. The point must still reach the top line.
    let bytes = build_font(&hand(), Weight::Regular).expect("builds");
    let font = FontRef::new(&bytes).expect("parses");
    let half = Weight::Regular.pen_width() as f32 / 2.0;
    let (x_min, y_min, x_max, y_max) = bounds(&font, 'A');
    assert!((y_max - (700.0 + half)).abs() <= 4.0, "the point of the A reaches the top line: {y_max}");
    assert!((y_min + half).abs() <= 4.0, "its feet stand on the baseline: {y_min}");
    let wide = 0.4 * 700.0 / (pad::BASELINE - pad::TOP) + 2.0 * half;
    // The stored box includes the curve handles of the round pen ends, a few units outside the ink.
    assert!(((x_max - x_min) - wide).abs() <= 8.0, "and it is as wide as it was drawn: {}", x_max - x_min);
}
