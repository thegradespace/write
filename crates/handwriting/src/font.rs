//! Pen strokes to a TrueType font.
//!
//! Each stroke's centreline is cleaned, smoothed and then drawn with a round pen of the weight's
//! width; the pen's outline is the glyph. Strokes of one character overlap freely (the glyph is
//! flagged as overlapping), so nothing has to be merged.

use kurbo::{BezPath, Cap, Circle, CubicBez, Join, PathEl, Point as Pt, Shape, StrokeOpts, Vec2};
use write_fonts::FontBuilder;
use write_fonts::tables::cmap::Cmap;
use write_fonts::tables::glyf::{GlyfLocaBuilder, SimpleGlyph};
use write_fonts::tables::head::{Flags, Head, MacStyle};
use write_fonts::tables::hhea::Hhea;
use write_fonts::tables::hmtx::{Hmtx, LongMetric};
use write_fonts::tables::maxp::Maxp;
use write_fonts::tables::name::{Name, NameRecord};
use write_fonts::tables::os2::{Os2, SelectionFlags};
use write_fonts::tables::post::Post;
use write_fonts::types::{FWord, Fixed, GlyphId, LongDateTime, NameId, Tag, UfWord, Version16Dot16};

use crate::model::{Handwriting, Sample, Stroke, Weight, pad};

/// Font units to the em.
const UPM: u16 = 1000;
/// Height of the pad's top line above the baseline, in font units.
const CAP_HEIGHT: f64 = 700.0;
/// Space left of and right of every character's ink.
const BEARING: f64 = 38.0;
/// Width of the space character.
const SPACE_ADVANCE: u16 = 290;
/// Line metrics used unless the writing reaches further.
const ASCENT: i16 = 960;
const DESCENT: i16 = 320;
/// Points closer than this to the previous one are dropped (font units).
const MIN_STEP: f64 = 2.0;
/// The most a point is moved to take the hand's tremor out (font units).
const TREMOR: f64 = 3.0;
/// How far the simplified centreline may stray from the pen's path (font units).
const SIMPLIFY: f64 = 2.2;
/// A turn sharper than this (cosine of the angle between the two directions) stays a corner.
const CORNER_COS: f64 = 0.55;
/// A stroke shorter than this is a dot.
const DOT_LENGTH: f64 = 6.0;
/// How closely curves are followed when outlining and converting (font units).
const TOLERANCE: f64 = 0.4;
/// 2026-01-01 00:00 UTC in seconds since 1904: a fixed date, so the same strokes always give the
/// same bytes.
const FONT_DATE: i64 = 3_850_070_400;
/// The longest handwriting name carried into the font's family name.
pub const MAX_NAME_CHARS: usize = 24;

#[derive(Debug)]
pub enum FontError {
    /// No character has been written yet.
    Empty,
    /// A character's strokes could not be turned into an outline.
    Outline(char, String),
    /// The font tables could not be assembled.
    Build(String),
}

impl std::fmt::Display for FontError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FontError::Empty => write!(f, "Write at least one character first."),
            FontError::Outline(c, e) => write!(f, "The character {c:?} could not be used ({e}). Try writing it again."),
            FontError::Build(e) => write!(f, "The font could not be built: {e}"),
        }
    }
}

impl std::error::Error for FontError {}

fn build_err(e: impl std::fmt::Debug) -> FontError {
    FontError::Build(format!("{e:?}"))
}

/// The name a handwriting has in the font list at this weight. Regular and Bold share the
/// handwriting's name, so the Bold button switches between them. Thin and Marker are families of
/// their own ("Name Thin", "Name Marker"), because a font list offers no button for them.
pub fn family_name(hw: &Handwriting, weight: Weight) -> String {
    let base: String = hw.name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_NAME_CHARS).collect();
    let base = if base.trim().is_empty() { "Handwriting".to_string() } else { base.trim().to_string() };
    match weight {
        Weight::Regular | Weight::Bold => base,
        Weight::Thin | Weight::Marker => format!("{base} {}", weight.label()),
    }
}

/// The file name for a handwriting's font at this weight, such as `my-hand-bold.ttf`.
pub fn file_name(hw: &Handwriting, weight: Weight) -> String {
    format!("{}-{}.ttf", hw.id, weight.label().to_ascii_lowercase())
}

// ---------------------------------------------------------------------------------------------
// Strokes to outlines
// ---------------------------------------------------------------------------------------------

fn units_per_pad() -> f64 {
    CAP_HEIGHT / f64::from(pad::BASELINE - pad::TOP)
}

/// A stroke's pen positions in font units (x not yet shifted), cleaned of bad and repeated points.
fn to_units(stroke: &Stroke) -> Vec<Pt> {
    let s = units_per_pad();
    let mut out: Vec<Pt> = Vec::with_capacity(stroke.points.len());
    for p in &stroke.points {
        if !(p.x.is_finite() && p.y.is_finite()) {
            continue;
        }
        // The pad is 0..1 both ways; a little outside is kept (a tail that overshoots), far outside is not.
        let x = f64::from(p.x.clamp(-0.5, 1.5)) * s;
        let y = (f64::from(pad::BASELINE) - f64::from(p.y.clamp(-0.25, 1.25))) * s;
        let pt = Pt::new(x, y);
        if out.last().is_none_or(|last| last.distance(pt) >= MIN_STEP) {
            out.push(pt);
        }
    }
    out
}

/// Takes the hand's tremor out: each inner point moves a quarter of the way toward each neighbour,
/// but never further than [`TREMOR`]. Without that limit a corner between two long straight lines
/// (the point of an A) would be dragged far inside the letter.
fn relax(points: &[Pt]) -> Vec<Pt> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut out = Vec::with_capacity(points.len());
    out.push(points[0]);
    for w in points.windows(3) {
        let target = Pt::new((w[0].x + 2.0 * w[1].x + w[2].x) / 4.0, (w[0].y + 2.0 * w[1].y + w[2].y) / 4.0);
        let pull = target - w[1];
        let reach = pull.hypot();
        out.push(if reach > TREMOR { w[1] + pull * (TREMOR / reach) } else { target });
    }
    out.push(points[points.len() - 1]);
    out
}

fn distance_to_segment(p: Pt, a: Pt, b: Pt) -> f64 {
    let ab = b - a;
    let len2 = ab.hypot2();
    if len2 <= f64::EPSILON {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// Ramer-Douglas-Peucker: keeps the points that matter to the shape. Iterative, so a very long
/// stroke cannot exhaust the stack.
fn simplify(points: &[Pt], eps: f64) -> Vec<Pt> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    let mut spans = vec![(0usize, points.len() - 1)];
    while let Some((a, b)) = spans.pop() {
        let mut worst = (0.0_f64, a);
        for i in a + 1..b {
            let d = distance_to_segment(points[i], points[a], points[b]);
            if d > worst.0 {
                worst = (d, i);
            }
        }
        if worst.0 > eps {
            keep[worst.1] = true;
            spans.push((a, worst.1));
            spans.push((worst.1, b));
        }
    }
    points.iter().zip(keep).filter_map(|(p, k)| k.then_some(*p)).collect()
}

fn unit(v: Vec2) -> Option<Vec2> {
    let len = v.hypot();
    (len > f64::EPSILON).then(|| v / len)
}

/// The direction the pen is travelling at each point, or `None` where it turns a sharp corner.
fn tangents(points: &[Pt]) -> Vec<Option<Vec2>> {
    let n = points.len();
    (0..n)
        .map(|i| {
            if i == 0 || i + 1 == n {
                return None;
            }
            let before = unit(points[i] - points[i - 1])?;
            let after = unit(points[i + 1] - points[i])?;
            if before.dot(after) < CORNER_COS {
                return None;
            }
            unit(points[i + 1] - points[i - 1])
        })
        .collect()
}

/// A smooth curve through the points, turning sharply only where the pen did.
fn smooth_path(points: &[Pt]) -> BezPath {
    let tangents = tangents(points);
    let mut path = BezPath::new();
    path.move_to(points[0]);
    for i in 0..points.len() - 1 {
        let (a, b) = (points[i], points[i + 1]);
        let along = b - a;
        let third = along.hypot() / 3.0;
        let straight = unit(along).unwrap_or(Vec2::ZERO);
        let c1 = a + tangents[i].unwrap_or(straight) * third;
        let c2 = b - tangents[i + 1].unwrap_or(straight) * third;
        path.curve_to(c1, c2, b);
    }
    path
}

fn length(points: &[Pt]) -> f64 {
    points.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// TrueType outlines hold lines and quadratic curves only.
fn to_quadratics(path: &BezPath) -> BezPath {
    let mut out = BezPath::new();
    let mut last = Pt::ZERO;
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                out.move_to(p);
                last = p;
            }
            PathEl::LineTo(p) => {
                out.line_to(p);
                last = p;
            }
            PathEl::QuadTo(c, p) => {
                out.quad_to(c, p);
                last = p;
            }
            PathEl::CurveTo(c1, c2, p) => {
                for (_, _, q) in CubicBez::new(last, c1, c2, p).to_quads(TOLERANCE) {
                    out.quad_to(q.p1, q.p2);
                }
                last = p;
            }
            PathEl::ClosePath => out.close_path(),
        }
    }
    out
}

/// The outline a round pen of width `pen` leaves along one stroke, wound clockwise (the TrueType
/// convention, with y up), so that overlapping strokes add up instead of cutting holes.
fn pen_outline(points: &[Pt], pen: f64) -> BezPath {
    let outline = if points.len() < 2 || length(points) < DOT_LENGTH {
        Circle::new(points[0], pen / 2.0).to_path(TOLERANCE)
    } else {
        let style = kurbo::Stroke::new(pen).with_caps(Cap::Round).with_join(Join::Round);
        kurbo::stroke(smooth_path(points), &style, &StrokeOpts::default(), TOLERANCE)
    };
    let quads = to_quadratics(&outline);
    if quads.area() > 0.0 { quads.reverse_subpaths() } else { quads }
}

/// One character's outline and advance width, or `None` if nothing usable was drawn.
fn glyph_outline(sample: &Sample, pen: f64) -> Option<(BezPath, f64)> {
    let lines: Vec<Vec<Pt>> = sample.strokes.iter().map(|s| simplify(&relax(&to_units(s)), SIMPLIFY)).filter(|l| !l.is_empty()).collect();
    let xs = || lines.iter().flatten().map(|p| p.x);
    let min_x = xs().reduce(f64::min)?;
    let max_x = xs().reduce(f64::max)?;
    // The leftmost ink (the pen's edge, not its centre) sits one bearing in from the origin.
    let shift = Vec2::new(BEARING + pen / 2.0 - min_x, 0.0);
    let mut outline = BezPath::new();
    for line in &lines {
        let moved: Vec<Pt> = line.iter().map(|p| *p + shift).collect();
        outline.extend(pen_outline(&moved, pen));
    }
    Some((outline, (max_x - min_x) + pen + 2.0 * BEARING))
}

// ---------------------------------------------------------------------------------------------
// Glyphs to tables
// ---------------------------------------------------------------------------------------------

struct Glyph {
    ch: Option<char>,
    shape: SimpleGlyph,
    advance: u16,
}

impl Glyph {
    fn points(&self) -> usize {
        self.shape.contours.iter().map(|c| c.len()).sum()
    }
}

/// The box shown for a character the font does not have.
fn notdef() -> Result<Glyph, FontError> {
    let mut path = BezPath::new();
    let rect = |path: &mut BezPath, x0: f64, y0: f64, x1: f64, y1: f64, clockwise: bool| {
        let mut corners = [(x0, y0), (x0, y1), (x1, y1), (x1, y0)];
        if !clockwise {
            corners.reverse();
        }
        path.move_to(corners[0]);
        for c in &corners[1..] {
            path.line_to(*c);
        }
        path.close_path();
    };
    rect(&mut path, 60.0, 0.0, 440.0, CAP_HEIGHT, true);
    rect(&mut path, 100.0, 40.0, 400.0, CAP_HEIGHT - 40.0, false);
    let shape = SimpleGlyph::from_bezpath(&path).map_err(build_err)?;
    Ok(Glyph { ch: None, shape, advance: 500 })
}

fn written_glyph(ch: char, sample: &Sample, pen: f64) -> Result<Option<Glyph>, FontError> {
    let Some((outline, advance)) = glyph_outline(sample, pen) else {
        return Ok(None);
    };
    let mut shape = SimpleGlyph::from_bezpath(&outline).map_err(|e| FontError::Outline(ch, format!("{e:?}")))?;
    shape.overlaps = true;
    Ok(Some(Glyph { ch: Some(ch), shape, advance: advance.round().clamp(1.0, 4000.0) as u16 }))
}

/// Glyph 0 is the missing-character box, glyph 1 the space, then the written characters in
/// code-point order.
fn glyphs(hw: &Handwriting, weight: Weight) -> Result<Vec<Glyph>, FontError> {
    let mut out = vec![notdef()?, Glyph { ch: Some(' '), shape: SimpleGlyph::default(), advance: SPACE_ADVANCE }];
    for (&ch, sample) in &hw.glyphs {
        if ch.is_control() || ch.is_whitespace() {
            continue;
        }
        if let Some(g) = written_glyph(ch, sample, weight.pen_width())? {
            out.push(g);
        }
    }
    if out.len() == 2 {
        return Err(FontError::Empty);
    }
    Ok(out)
}

/// The font's overall extents and widths, gathered once for the header tables.
struct Extents {
    x_min: i16,
    y_min: i16,
    x_max: i16,
    y_max: i16,
    advance_max: u16,
    advance_avg: i16,
    min_lsb: i16,
    min_rsb: i16,
    max_extent: i16,
    ascent: i16,
    descent: i16,
}

fn extents(glyphs: &[Glyph]) -> Extents {
    let inked = || glyphs.iter().filter(|g| !g.shape.contours.is_empty());
    let fold = |f: fn(&Glyph) -> i16, pick: fn(i16, i16) -> i16| inked().map(f).reduce(pick).unwrap_or(0);
    let y_min = fold(|g| g.shape.bbox.y_min, i16::min);
    let y_max = fold(|g| g.shape.bbox.y_max, i16::max);
    let total: u32 = glyphs.iter().map(|g| u32::from(g.advance)).sum();
    Extents {
        x_min: fold(|g| g.shape.bbox.x_min, i16::min),
        y_min,
        x_max: fold(|g| g.shape.bbox.x_max, i16::max),
        y_max,
        advance_max: glyphs.iter().map(|g| g.advance).max().unwrap_or(0),
        advance_avg: (total / glyphs.len().max(1) as u32) as i16,
        min_lsb: fold(|g| g.shape.bbox.x_min, i16::min),
        min_rsb: fold(|g| (i32::from(g.advance) - i32::from(g.shape.bbox.x_max)).clamp(-32768, 32767) as i16, i16::min),
        max_extent: fold(|g| g.shape.bbox.x_max, i16::max),
        // Tall or deep writing widens the line rather than being clipped.
        ascent: y_max.max(ASCENT),
        descent: (-y_min).max(DESCENT),
    }
}

fn head(e: &Extents, weight: Weight, loca_format: i16) -> Head {
    Head {
        font_revision: Fixed::from_f64(1.0),
        flags: Flags::BASELINE_AT_Y_0,
        units_per_em: UPM,
        created: LongDateTime::new(FONT_DATE),
        modified: LongDateTime::new(FONT_DATE),
        x_min: e.x_min,
        y_min: e.y_min,
        x_max: e.x_max,
        y_max: e.y_max,
        mac_style: if weight == Weight::Bold { MacStyle::BOLD } else { MacStyle::empty() },
        lowest_rec_ppem: 8,
        index_to_loc_format: loca_format,
        ..Default::default()
    }
}

fn hhea(e: &Extents, count: u16) -> Hhea {
    Hhea {
        ascender: FWord::new(e.ascent),
        descender: FWord::new(-e.descent),
        line_gap: FWord::new(0),
        advance_width_max: UfWord::new(e.advance_max),
        min_left_side_bearing: FWord::new(e.min_lsb),
        min_right_side_bearing: FWord::new(e.min_rsb),
        x_max_extent: FWord::new(e.max_extent),
        caret_slope_rise: 1,
        caret_slope_run: 0,
        caret_offset: 0,
        number_of_h_metrics: count,
    }
}

fn maxp(glyphs: &[Glyph]) -> Maxp {
    let most = |f: fn(&Glyph) -> usize| glyphs.iter().map(f).max().unwrap_or(0).min(usize::from(u16::MAX)) as u16;
    Maxp {
        num_glyphs: glyphs.len() as u16,
        max_points: Some(most(Glyph::points)),
        max_contours: Some(most(|g| g.shape.contours.len())),
        max_composite_points: Some(0),
        max_composite_contours: Some(0),
        max_zones: Some(1),
        max_twilight_points: Some(0),
        max_storage: Some(0),
        max_function_defs: Some(0),
        max_instruction_defs: Some(0),
        max_stack_elements: Some(0),
        max_size_of_instructions: Some(0),
        max_component_elements: Some(0),
        max_component_depth: Some(0),
    }
}

fn os2(e: &Extents, glyphs: &[Glyph], weight: Weight) -> Os2 {
    let codes = || glyphs.iter().filter_map(|g| g.ch).map(|c| (c as u32).min(0xFFFF) as u16);
    let x_height = (f64::from(pad::BASELINE - pad::MIDDLE) * units_per_pad()).round() as i16;
    Os2 {
        x_avg_char_width: e.advance_avg,
        us_weight_class: weight.class(),
        us_width_class: 5,
        // Installable embedding: the person's own handwriting may travel inside their documents.
        fs_type: 0,
        y_subscript_x_size: 650,
        y_subscript_y_size: 600,
        y_subscript_y_offset: 75,
        y_superscript_x_size: 650,
        y_superscript_y_size: 600,
        y_superscript_y_offset: 350,
        y_strikeout_size: 50,
        y_strikeout_position: x_height / 2,
        // Latin script, handwritten.
        panose_10: [3, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        ul_unicode_range_1: 1,
        ach_vend_id: Tag::new(b"GRSP"),
        fs_selection: if weight == Weight::Bold { SelectionFlags::BOLD } else { SelectionFlags::REGULAR },
        us_first_char_index: codes().min().unwrap_or(0x20),
        us_last_char_index: codes().max().unwrap_or(0x20),
        s_typo_ascender: e.ascent,
        s_typo_descender: -e.descent,
        s_typo_line_gap: 0,
        us_win_ascent: e.ascent.max(0) as u16,
        us_win_descent: e.descent.max(0) as u16,
        ul_code_page_range_1: Some(1),
        ul_code_page_range_2: Some(0),
        sx_height: Some(x_height),
        s_cap_height: Some(CAP_HEIGHT as i16),
        us_default_char: Some(0),
        us_break_char: Some(0x20),
        us_max_context: Some(0),
        ..Default::default()
    }
}

fn post(weight: Weight) -> Post {
    Post {
        // Version 3: no glyph names, which a handwriting font has no use for.
        version: Version16Dot16::VERSION_3_0,
        underline_position: FWord::new(-110),
        underline_thickness: FWord::new((weight.pen_width() * 0.8).round() as i16),
        ..Default::default()
    }
}

fn postscript_name(family: &str, style: &str) -> String {
    let ascii: String = family.chars().filter(char::is_ascii_alphanumeric).take(40).collect();
    let ascii = if ascii.is_empty() { "Handwriting".to_string() } else { ascii };
    format!("{ascii}-{style}")
}

fn name(hw: &Handwriting, weight: Weight) -> Name {
    let family = family_name(hw, weight);
    let style = if weight == Weight::Bold { "Bold" } else { "Regular" };
    let full = if weight == Weight::Bold { format!("{family} Bold") } else { family.clone() };
    // Windows, Unicode BMP, English (US): the one platform every reader looks at. Records must be
    // in name-ID order.
    let record = |id: u16, text: String| NameRecord::new(3, 1, 0x409, NameId::new(id), text.into());
    Name::new(vec![
        record(1, family.clone()),
        record(2, style.to_string()),
        record(3, format!("Gradespace Write handwriting {} {}", hw.id, weight.label())),
        record(4, full),
        record(5, "Version 1.000".to_string()),
        record(6, postscript_name(&family, style)),
        record(8, "Gradespace Write".to_string()),
    ])
}

/// Builds the TrueType font for one weight of a handwriting. The same strokes always give the
/// same bytes.
pub fn build_font(hw: &Handwriting, weight: Weight) -> Result<Vec<u8>, FontError> {
    let glyphs = glyphs(hw, weight)?;
    if glyphs.len() > usize::from(u16::MAX) {
        return Err(FontError::Build("too many characters".to_string()));
    }
    let e = extents(&glyphs);

    let mut outlines = GlyfLocaBuilder::new();
    for g in &glyphs {
        outlines.add_glyph(&g.shape).map_err(build_err)?;
    }
    let (glyf, loca, loca_format) = outlines.build();

    let mut mappings: Vec<(char, GlyphId)> = glyphs.iter().enumerate().filter_map(|(i, g)| Some((g.ch?, GlyphId::new(i as u32)))).collect();
    // A no-break space is a space.
    mappings.push(('\u{a0}', GlyphId::new(1)));
    let cmap = Cmap::from_mappings(mappings).map_err(build_err)?;

    let hmtx = Hmtx {
        h_metrics: glyphs.iter().map(|g| LongMetric { advance: g.advance, side_bearing: g.shape.bbox.x_min }).collect(),
        left_side_bearings: Vec::new(),
    };

    let mut font = FontBuilder::new();
    font.add_table(&head(&e, weight, loca_format as i16)).map_err(build_err)?;
    font.add_table(&hhea(&e, glyphs.len() as u16)).map_err(build_err)?;
    font.add_table(&maxp(&glyphs)).map_err(build_err)?;
    font.add_table(&os2(&e, &glyphs, weight)).map_err(build_err)?;
    font.add_table(&hmtx).map_err(build_err)?;
    font.add_table(&cmap).map_err(build_err)?;
    font.add_table(&loca).map_err(build_err)?;
    font.add_table(&glyf).map_err(build_err)?;
    font.add_table(&name(hw, weight)).map_err(build_err)?;
    font.add_table(&post(weight)).map_err(build_err)?;
    Ok(font.build())
}
