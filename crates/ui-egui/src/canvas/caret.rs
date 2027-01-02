//! The caret and the input method's composition, painted after the tool host ran, so this
//! pass's press and keys have moved the caret before it is looked at. The marks are an app
//! canvas control, so they paint through the pipeline's `Draw` with theme stroke widths.

use craft::behavior::kurbo::Point;
use craft::behavior::motion::MotionMode;
use craft::behavior::{Input, Metrics};
use craft::pages::ui::{PageBody, PlacedPage};
use craft::ui::canvas::ToolPass;
use craft::ui::contract::{Access, Common, Component, Cx, MeasureCx, NoValue, Outcome, PaintUi, Props as _, Role, Show as _};
use craft::ui::fonts::FaceBytes;
use craft::ui::primitives::{FaceRun, PaintShape, StrokeWidth, TextRun};
use craft::ui::runtime::env::Label;
use craft::ui::style::{ComponentStyle, DataColor, StyleColor, StyleCx};
use egui::{Color32, CornerRadius, Pos2, Rect, Response, Ui, pos2, vec2};
use wordcraft_layout::DocLayout;

use super::cursor::{caret_color_at, preedit_cursor_chars};
use super::story::dims_body;
use super::{WordApp, preview_sel};
use crate::caret_glide::{Bar, Look, LookRequest, animates, blink_fading, look};

/// Where the caret stands on screen in this pass's placement, and what the painters need of it.
struct Placement {
    /// The caret's bar, pixel-snapped.
    bar: Bar,
    /// The page the caret is on.
    page: usize,
    /// The page point whose paper colour the caret contrasts with.
    probe: (f32, f32),
    /// The caret's height on screen.
    height: f32,
    /// The caret's left edge before snapping: where a composition starts.
    left: f32,
    /// The caret's bottom edge.
    bottom: f32,
    /// The caret is inside the equation being edited.
    in_equation: bool,
    /// The selection is collapsed, so a caret is drawn.
    collapsed: bool,
    /// The face, size and baseline on screen text typed at the caret takes, which a composition is drawn in. `None`
    /// in an equation, in turned text and without a style run.
    typing: Option<TypingFace>,
    /// The caret's line on screen: the left and right edges text may run between, and the line's height. A long
    /// composition wraps inside it. `None` in an equation and in turned text.
    line_room: Option<(f32, f32, f32)>,
}

/// The face text typed at the caret asks for, its size and its baseline on screen (`DocLayout::typing_style`).
#[derive(Clone, Copy)]
struct TypingFace {
    /// The face the run's font resolves to, not a fallback face that drew the character before the caret.
    face: wordcraft_fonts::FaceRef,
    /// The run's size times the page's scale on screen.
    size: f32,
    /// The run's baseline on screen.
    baseline: f32,
}

/// The one rule for where the caret is, for the candidate window and the painter alike. `None`
/// without a caret on a placed page.
fn place(app: &WordApp, doc: &DocLayout, pages: &[PlacedPage]) -> Option<Placement> {
    if let Some(m) = app.session.math.clone()
        && let Some(bx) = doc.equation_box(&m.at, app.session.page_hint)
        && let Some(pr) = pages.iter().find(|p| p.page == bx.page)
        && let Some(slot) = bx.math.slot(&m.pos.path, m.pos.off)
    {
        let s = pr.scale as f32;
        let x = (pr.rect.min.x + (bx.x + slot.x) * s).round() + 0.5;
        let y0 = pr.rect.min.y + (bx.base - slot.y - slot.a) * s;
        let y1 = pr.rect.min.y + (bx.base - slot.y + slot.d) * s;
        return Some(Placement {
            bar: [pos2(x, y0), pos2(x, y1)],
            page: bx.page,
            probe: (bx.x + slot.x, bx.base - slot.y + (slot.d - slot.a) / 2.0),
            height: y1 - y0,
            left: x,
            bottom: y1,
            in_equation: true,
            collapsed: true,
            typing: None,
            line_room: None,
        });
    }
    let sel = preview_sel(app).unwrap_or(&app.session.sel);
    place_at(app, doc, pages, &sel.focus, sel.is_collapsed())
}

/// [`place`] for a caret at `focus`, drawn when `collapsed`.
fn place_at(app: &WordApp, doc: &DocLayout, pages: &[PlacedPage], focus: &wordcraft_doc::Pos, collapsed: bool) -> Option<Placement> {
    let c = doc.caret_on(focus, app.session.page_hint)?;
    // A caret whose page is scrolled out of view still has a place: the input method keeps its context and
    // surroundings there (production placed it from every laid page), from the page's rect in the whole layout.
    let unplaced;
    let pr = match pages.iter().find(|p| p.page == c.page) {
        Some(pr) => pr,
        None => {
            let rect = *app.canvas.shown.laid.get(c.page)?;
            let scale = match pages.first() {
                Some(p) => p.scale,
                None => f64::from(rect.width() / doc.pages.get(c.page)?.w.max(1.0)),
            };
            unplaced = PlacedPage::new(c.page, rect, scale, (0.0, rect.height()));
            &unplaced
        }
    };
    let scale = pr.scale as f32;
    let x = pr.rect.min.x + c.x * scale;
    let y0 = pr.rect.min.y + c.top * scale;
    let y1 = y0 + c.height * scale;
    let bar = if c.width > 0.0 {
        // Turned text (a table cell's text direction): the caret lies across the page.
        [pos2(x, y0.round() + 0.5), pos2(x + c.width * scale, y0.round() + 0.5)]
    } else {
        [pos2(x.round() + 0.5, y0), pos2(x.round() + 0.5, y1)]
    };
    // Word draws a composition in the font and size of the text it goes into; not in turned text, whose lines aren't
    // horizontal.
    let typing = if c.width > 0.0 {
        None
    } else {
        doc.typing_style(focus, app.session.page_hint)
            .filter(|(run, base)| run.size.is_finite() && run.size > 0.0 && base.is_finite())
            .map(|(run, base)| TypingFace { face: run.requested_face, size: run.size * scale, baseline: pr.rect.min.y + base * scale })
    };
    Some(Placement {
        bar,
        page: c.page,
        probe: (c.x + c.width / 2.0, c.top + c.height / 2.0),
        height: y1 - y0,
        left: x,
        bottom: y1,
        in_equation: false,
        collapsed,
        typing,
        line_room: if c.width > 0.0 {
            None
        } else {
            doc.line_room_on(focus, app.session.page_hint).map(|(l, r, h)| (pr.rect.min.x + l * scale, pr.rect.min.x + r * scale, h * scale))
        },
    })
}

/// The candidate window's rect for a caret bar: at least a point across each way.
fn report_rect(bar: Bar) -> Rect {
    let r = Rect::from_two_pos(bar[0], bar[1]);
    Rect::from_min_max(r.min, pos2(r.max.x.max(r.min.x + 1.0), r.max.y.max(r.min.y + 1.0)))
}

fn step(app: &mut WordApp, request: LookRequest) -> Look {
    let mut glide = std::mem::take(&mut app.canvas.glide);
    let l = look(&mut glide, app, request);
    app.canvas.glide = glide;
    l
}

/// Paints the caret, its glide and fade, and the composition, over the pages of `body`; reports
/// the editor to the input method with this pass's final caret.
pub(crate) fn paint_caret(app: &mut WordApp, ui: &mut Ui, pass: &ToolPass, body: &PageBody<'_>, motion: MotionMode) {
    let ctx = ui.ctx().clone();
    let focused = app.canvas.focused(&ctx);
    crate::dialogs_smart_art::end_typing_run(app, focused);
    // The page keeps the keyboard focus while another window is active, but the caret shows and blinks only in the
    // active window: a window in the background asks for no frames to blink it (#7674).
    let active = focused && ctx.input(|input| input.focused);
    // A composition laid out in the text has its caret in the copy's layout, not the document's.
    let composed = super::pages::composition_layout(app);
    let doc = composed.clone().unwrap_or_else(|| app.session.layout());
    let Some(pl) = place(app, &doc, body.pages) else { return };

    let zoom_key = body.view.zoom.to_bits();
    // The glide runs in content space: where the document's origin lands on screen.
    let content_origin = body.view.to_screen(Point::ZERO);
    let now = craft::ui::runtime::pointer::frame(&ctx).time;
    let since_ms = app.canvas.glide.since_restart_ms(craft::platform::clock::monotonic_ms());
    // Each blink redraws every open window. Without a graphics chip that alone can keep the processor behind, so the
    // caret stays steady there unless the person turned animations on.
    let steady = app.caret_steady();
    let on = steady || ((since_ms / 530.0) as u64).is_multiple_of(2);
    let dim_body = dims_body(app, &doc);
    let frame_nr = ctx.cumulative_frame_nr();
    let keys = !pass.editor_input.is_empty();
    // PLAN: assumed `ToolPass::press.phase` readable here (`PressPhase::Idle` when no button is involved).
    let pointer = !matches!(pass.press.phase, craft::behavior::press::PressPhase::Idle);
    // The view this pass shows: the page view reports its view on every pass, changed or not, so the glide compares
    // where the document lies on screen and at what zoom with the last pass's.
    let view = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (zoom_key, content_origin.x.to_bits(), content_origin.y.to_bits()).hash(&mut h);
        h.finish()
    };
    let request = |target: Bar, shown: bool| LookRequest {
        content_origin,
        target,
        shown,
        since_ms,
        on,
        now,
        frame_nr,
        viewport: pass.rect,
        keys,
        pointer,
        motion,
        view,
    };
    let ink = |app: &mut WordApp| caret_color_at(app, &doc, pl.page, pl.probe.0, pl.probe.1, zoom_key, dim_body);

    let shown = pl.collapsed && active;
    let mut bars: Vec<(Bar, Color32)> = Vec::new();
    let mut composition = None;
    let mut underlines: Vec<(Bar, Color32)> = Vec::new();
    let mut report = report_rect(pl.bar);
    if composed.is_some() && !pl.in_equation {
        // The composition is part of the page's text, which has made room for it: only its underline and the input
        // method's cursor are drawn here. The caret is steady inside it, so the glide stands down.
        app.canvas.glide.reset();
        let text = app.canvas.composition_previewed.clone().unwrap_or_default();
        // This pass's keys changed the composition after the page was laid out: show the new one.
        if text != app.canvas.ime_preedit {
            ctx.request_repaint();
        }
        let color = ink(app);
        let start = app.session.sel.ordered().0;
        let end = preview_sel(app).map_or_else(|| start.clone(), |s| s.focus.clone());
        let cursor = preedit_cursor_chars(&text, app.canvas.ime_preedit_range.as_ref());
        // The input method's cursor inside the composition (a clause being converted), where the copy holds the
        // composition whole in one paragraph; at its end otherwise, where the copy's caret is.
        let inside = (cursor < text.chars().count() && start.story == end.story && start.path == end.path && end.off == start.off + text.len())
            .then(|| {
                let bytes: usize = text.chars().take(cursor).map(char::len_utf8).sum();
                wordcraft_doc::Pos::new(start.story, start.path.clone(), start.off + bytes)
            })
            .and_then(|at| place_at(app, &doc, body.pages, &at, true));
        let bar = inside.as_ref().map_or(pl.bar, |p| p.bar);
        if focused {
            bars.push((bar, color));
            for (page, r) in wordcraft_engine::cmd::table_mouse::selection_rects(&doc, super::page_doc(app), &start, &end, app.session.page_hint) {
                let Some(pr) = body.pages.iter().find(|p| p.page == page) else { continue };
                let scale = pr.scale as f32;
                let y = (pr.rect.min.y + (r.y + r.h) * scale).round() - 0.5;
                underlines.push(([pos2(pr.rect.min.x + r.x * scale, y), pos2(pr.rect.min.x + (r.x + r.w) * scale, y)], color));
            }
        }
        report = report_rect(bar);
    } else if focused && !pl.in_equation && !app.canvas.ime_preedit.is_empty() {
        // The caret is steady inside the composition, so the glide stands down while it shows.
        app.canvas.glide.reset();
        let text = app.canvas.ime_preedit.clone();
        let cursor = preedit_cursor_chars(&text, app.canvas.ime_preedit_range.as_ref());
        composition = Some(Composition {
            left: pl.left,
            bottom: pl.bottom,
            height: pl.height,
            room: (pass.rect.right() - pl.left).max(0.0),
            text,
            cursor,
            color: ink(app),
            typing: pl.typing,
            line_room: pl.line_room,
            under: lines_under(app, &doc, body.pages, &pl),
        });
    } else {
        let look = step(app, request(pl.bar, shown));
        if shown && look.opacity > 0.0 {
            bars.push((look.bar, ink(app).gamma_multiply(look.opacity)));
        }
        if look.moving {
            ctx.request_repaint();
        } else if shown && animates(app, motion) && blink_fading(since_ms / 1000.0, app.canvas.glide.secs()) {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        } else if shown && !steady {
            ctx.request_repaint_after(std::time::Duration::from_millis(530 - (since_ms as u64 % 530)));
        }
    }
    if !bars.is_empty() || composition.is_some() {
        // Over the whole view, as the other marks on the page: the marks measure nothing, so a flow placement would give
        // them an empty rect that clips their strokes away.
        let out = CaretMarks::new(tl!("Text cursor").to_string(), bars, underlines, composition).show_at(ui, pass.rect);
        // The candidate window sits at the input method's cursor inside the composition, as production placed it.
        if let Some(x) = out.composition_caret {
            report = Rect::from_min_max(pos2(x, report.min.y), pos2(x + 1.0, report.max.y));
        }
    }
    // Reported after the marks, which lay the composition out: this pass's final caret for the input method.
    crate::keys::report_editor(app, pass, &ctx, report);
}

/// An input method's composition drawn from the caret.
struct Composition {
    left: f32,
    bottom: f32,
    height: f32,
    /// The width from `left` to the canvas's right edge.
    room: f32,
    text: String,
    /// Where the caret stands in the composition, in characters from its start.
    cursor: usize,
    color: Color32,
    /// The face, size and baseline it is drawn in; without them, the interface font from the caret's bottom.
    typing: Option<TypingFace>,
    /// The caret's line: left edge, right edge and height on screen. A composition longer than the line wraps inside
    /// it (John, 2026-12-21: a dictated sentence ran off the page in one line until dictation stopped).
    line_room: Option<(f32, f32, f32)>,
    /// The top and bottom on screen of the document's lines under the caret's line, so a wrapped composition covers
    /// each one whole and never cuts through its letters.
    under: Vec<(f32, f32)>,
}

/// The document's lines under the caret's line, as (top, bottom) on screen, for as far as a long composition may
/// reach. Found by asking the layout what lies at points down the caret's column.
fn lines_under(app: &WordApp, doc: &DocLayout, pages: &[PlacedPage], pl: &Placement) -> Vec<(f32, f32)> {
    let (Some((left, _, pitch)), Some(pr)) = (pl.line_room, pages.iter().find(|p| p.page == pl.page)) else { return Vec::new() };
    let scale = pr.scale as f32;
    if scale <= 0.0 || pitch <= 0.0 {
        return Vec::new();
    }
    let story = app.session.sel.focus.story;
    let mut out: Vec<(f32, f32)> = Vec::new();
    for k in 1..=36 {
        let y = pl.bottom + pitch * k as f32 / 3.0;
        let Some(pos) = doc.hit(pl.page, (left + 2.0 - pr.rect.min.x) / scale, (y - pr.rect.min.y) / scale, story) else { continue };
        let Some(c) = doc.caret_on(&pos, pl.page) else { continue };
        if c.page != pl.page || c.width > 0.0 {
            continue;
        }
        let line = (pr.rect.min.y + c.top * scale, pr.rect.min.y + (c.top + c.height) * scale);
        if line.0 > pl.bottom - 1.0 && !out.iter().any(|o| (o.0 - line.0).abs() < 0.5) {
            out.push(line);
        }
    }
    out
}

/// Where a composition's lines break: `(start, end)` in characters for each line. `xs` holds every character's
/// left edge in the unbroken run plus its end (one more than the characters), `first` the room on the caret's line
/// and `rest` on the lines under it. A line breaks after its last space, or mid-word when one word is wider than
/// the line.
pub(crate) fn wrap_composition(chars: &[char], xs: &[f32], first: f32, rest: f32) -> Vec<(usize, usize)> {
    let n = chars.len().min(xs.len().saturating_sub(1));
    let mut lines = Vec::new();
    let (mut start, mut after_space) = (0, None);
    let mut i = 0;
    while i < n {
        let room = if lines.is_empty() { first } else { rest };
        // A space may hang past the edge, as typed spaces do.
        if xs[i + 1] - xs[start] > room && !chars[i].is_whitespace() && i > start {
            let cut = after_space.filter(|&b| b > start).unwrap_or(i);
            lines.push((start, cut));
            start = cut;
            after_space = None;
            i = i.max(cut);
            continue;
        }
        if chars[i].is_whitespace() {
            after_space = Some(i + 1);
        }
        i += 1;
    }
    lines.push((start, n));
    lines
}

/// The style of the caret marks: the composition's ink.
#[derive(Clone, Debug, PartialEq, ComponentStyle)]
#[non_exhaustive]
pub(crate) struct CaretMarksStyle {
    #[style(metrics)]
    metrics: Metrics,
    /// The composition's text.
    ink: StyleColor,
}

/// The caret bars and the composition underline, which contrast with the paper they lie on.
#[derive(craft::ui::contract::Component, craft::ui::contract::Props)]
#[component(canvas_control)]
pub(crate) struct CaretMarks {
    #[common]
    common: Common,
    bars: Vec<(Bar, Color32)>,
    /// The underline of a composition laid out in the page's text: one stroke under each of its lines.
    underlines: Vec<(Bar, Color32)>,
    composition: Option<Composition>,
    /// Where the paint put the caret inside the composition (screen x), measured from the laid-out text.
    composition_caret: Option<f32>,
}

impl CaretMarks {
    /// The marks named `label`: caret bars in screen points with their colours, and a composition.
    fn new(label: impl Into<Label>, bars: Vec<(Bar, Color32)>, underlines: Vec<(Bar, Color32)>, composition: Option<Composition>) -> Self {
        CaretMarks { common: Common::new(), bars, underlines, composition, composition_caret: None }.label(label)
    }
}

/// What the marks report: the caret's place inside the composition they drew, for the candidate window.
pub(crate) struct CaretMarksOutput {
    response: Response,
    composition_caret: Option<f32>,
}

impl Outcome for CaretMarksOutput {
    type Value = NoValue;

    fn response(&self) -> &Response {
        &self.response
    }
}

/// The key a document face is drawn under among the context's document faces: one per loaded face, whose id is unique
/// in the process and stands for its file, index and variation setting.
pub(crate) fn face_key(face: wordcraft_fonts::FaceRef) -> String {
    format!("wordcraft-face:{}", face.id())
}

/// The bytes, index and variation setting of `face`, read the first time it is drawn. The framework's document-face
/// registry keeps the faces within its byte budget.
fn face_bytes(face: wordcraft_fonts::FaceRef) -> Option<FaceBytes> {
    let data = face.data();
    Some(FaceBytes::new(std::sync::Arc::from(data), face.index()).coords(face.coords.iter().copied()))
}

impl Component for CaretMarks {
    const ROLE: Role = Role::GRAPHICS_OBJECT;
    const ALT_ROLES: &'static [Role] = &[Role::None];
    const INPUT: Input = Input::Display;
    const PARTS: bool = false;
    const STOPS: bool = false;
    const OVERLAYS: bool = false;
    type Style = CaretMarksStyle;
    type Output = CaretMarksOutput;

    fn style(cx: &StyleCx<'_>, _: CaretMarksStyleKey) -> CaretMarksStyle {
        // Without a typing face the composition is an interface text run, which takes a theme colour: its glyphs use the
        // overlay ink while its underline and caret use the paper contrast.
        CaretMarksStyle { metrics: Metrics::new(), ink: cx.color(cx.tokens.color.overlay.stroke) }
    }

    fn measure(&mut self, _: &MeasureCx<'_, Self>) -> egui::Vec2 {
        egui::Vec2::ZERO
    }

    fn paint(&mut self, ui: &mut PaintUi<'_>, cx: &Cx<'_, Self>) {
        let draw = ui.draw();
        for (bar, color) in &self.bars {
            draw.stroke(&PaintShape::Path(bar.to_vec()), StrokeWidth::Medium, DataColor::new(*color));
        }
        for (line, color) in &self.underlines {
            draw.stroke(&PaintShape::Path(line.to_vec()), StrokeWidth::Thin, DataColor::new(*color));
        }
        let Some(c) = &self.composition else { return };
        let color = DataColor::new(c.color);
        // A composition longer than its line (a dictated sentence) wraps inside the line's edges, in the text's own
        // face, over paper-coloured bands that cover the text it will push along once it is committed.
        if let (Some(t), Some((left, right, pitch))) = (&c.typing, c.line_room)
            && right - left > t.size
        {
            let key = face_key(t.face);
            let chars: Vec<char> = c.text.chars().collect();
            let measured = std::cell::RefCell::new(Vec::new());
            draw.clipped(Rect::from_min_size(pos2(c.left, t.baseline), vec2(0.0, 0.0)), |d| {
                let whole = d.face_run(pos2(c.left, t.baseline), &FaceRun::new(c.text.as_str(), &key, t.size, color), || face_bytes(t.face));
                *measured.borrow_mut() = (0..=chars.len()).map(|i| whole.char_x(i)).collect();
            });
            let xs = measured.into_inner();
            let lines = wrap_composition(&chars, &xs, (right - c.left).max(t.size), right - left);
            if lines.len() > 1 {
                // The caret contrasts with the paper, so the paper is its opposite.
                let dark_ink = u32::from(c.color.r()) + u32::from(c.color.g()) + u32::from(c.color.b()) < 384;
                let paper = DataColor::new(if dark_ink { Color32::WHITE } else { Color32::from_rgb(24, 24, 24) });
                let mut caret = None;
                for (n, &(a, b)) in lines.iter().enumerate() {
                    let x0 = if n == 0 { c.left } else { left };
                    let base = t.baseline + pitch * n as f32;
                    let text: String = chars[a..b].iter().collect();
                    let top = base - t.size;
                    let bottom = base + t.size * 0.3;
                    // A document line the band's lower edge would cut through is covered whole.
                    let cover =
                        c.under.iter().filter(|(t, b)| *t < bottom + 1.0 && *b > bottom + 1.0).map(|(_, b)| *b + 1.0).fold(bottom + 1.0, f32::max);
                    let band = Rect::from_min_max(pos2(x0, top.min(base - pitch * 0.8)), pos2(right.max(x0), cover));
                    draw.data_fill(&PaintShape::Rect(band, CornerRadius::ZERO), paper);
                    let laid = draw.face_run(pos2(x0, base), &FaceRun::new(text.as_str(), &key, t.size, color), || face_bytes(t.face));
                    let width = laid.size().x;
                    draw.stroke(&PaintShape::Path(vec![pos2(x0, bottom), pos2(x0 + width, bottom)]), StrokeWidth::Thin, color);
                    let last = n + 1 == lines.len();
                    if caret.is_none() && (c.cursor < b || last) {
                        let x = (x0 + laid.char_x(c.cursor.clamp(a, b) - a)).round() + 0.5;
                        draw.stroke(&PaintShape::Path(vec![pos2(x, top), pos2(x, bottom)]), StrokeWidth::Medium, color);
                        caret = Some(x);
                    }
                }
                self.composition_caret = caret;
                return;
            }
        }
        let (layout, top, bottom) = match &c.typing {
            // In the text's own face and size, its first baseline on the line's, as typed text would sit. Characters the
            // face lacks (CJK in a Latin font) come from the interface fonts; a size past the font atlas is capped.
            Some(t) => {
                let key = face_key(t.face);
                let layout = draw.face_run(pos2(c.left, t.baseline), &FaceRun::new(c.text.as_str(), &key, t.size, color), || face_bytes(t.face));
                let top = t.baseline - layout.first_baseline;
                let bottom = top + layout.size().y;
                (layout, top, bottom)
            }
            None => {
                let rect = Rect::from_min_size(pos2(c.left, c.bottom - c.height), vec2(c.room, c.height));
                (draw.text(rect, &TextRun::new(c.text.as_str()).color(cx.style.ink)), c.bottom - c.height, c.bottom)
            }
        };
        let width = layout.size().x;
        let underline: Vec<Pos2> = vec![pos2(c.left, bottom), pos2(c.left + width, bottom)];
        draw.stroke(&PaintShape::Path(underline), StrokeWidth::Thin, color);
        let x = (c.left + layout.char_x(c.cursor)).round() + 0.5;
        draw.stroke(&PaintShape::Path(vec![pos2(x, top), pos2(x, bottom)]), StrokeWidth::Medium, color);
        self.composition_caret = Some(x);
    }

    fn access(&self, access: &mut Access, _: &Cx<'_, Self>) {
        access.role(Role::None);
    }

    fn finish(self, cx: Cx<'_, Self>) -> CaretMarksOutput {
        CaretMarksOutput { response: cx.response.clone(), composition_caret: self.composition_caret }
    }
}

#[cfg(test)]
mod wrap_tests {
    use super::wrap_composition;

    /// Every character 10 wide, so widths read as character counts.
    fn lines(text: &str, first: f32, rest: f32) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        let xs: Vec<f32> = (0..=chars.len()).map(|i| i as f32 * 10.0).collect();
        wrap_composition(&chars, &xs, first, rest).into_iter().map(|(a, b)| chars[a..b].iter().collect()).collect()
    }

    /// John, 2026-12-21: a dictated sentence ran off the page in one line and only wrapped when dictation stopped.
    #[test]
    fn a_dictated_sentence_wraps_at_spaces_inside_the_line() {
        assert_eq!(lines("the quick brown fox jumps", 100.0, 120.0), ["the quick ", "brown fox ", "jumps"]);
        // The caret's line has less room than the lines under it.
        assert_eq!(lines("the quick brown fox", 40.0, 200.0), ["the ", "quick brown fox"]);
    }

    #[test]
    fn a_short_composition_stays_on_one_line_and_a_long_word_breaks_inside() {
        assert_eq!(lines("nihao", 100.0, 100.0), ["nihao"]);
        assert_eq!(lines("", 100.0, 100.0), [""]);
        assert_eq!(lines("abcdefghijkl", 50.0, 50.0), ["abcde", "fghij", "kl"]);
        // Nothing is lost or repeated.
        let text = "one two  three four five six seven";
        assert_eq!(lines(text, 70.0, 90.0).concat(), text);
    }
}
