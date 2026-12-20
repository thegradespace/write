//! Gradespace Write: the Handwriting screens.
//!
//! `handwriting` lists a person's handwritings (up to five) and opens `handwritingSetup`, where
//! they write one character at a time on a ruled pad. Saving runs `handwriting.save`, which keeps
//! the strokes and builds the fonts, so a script gets the same result without the screens.

use craft::ui::buttons::Button;
use craft::ui::contract::{Bind, Props as _, Show as _, ShowContainer as _};
use craft::ui::dialog::DialogId;
use craft::ui::display::{Shade, Text};
use craft::ui::layout_components::{Row, Stack};
use craft::ui::patterns::form_dialogs::{FormButtons, FormCx};
use craft::ui::runtime::env::Label;
use craft::ui::style::TypeRole;
use craft::ui::text::TextField;
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, StrokeKind, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use wordcraft_handwriting::{CharGroup, Handwriting, MAX_HANDWRITINGS, Point, Sample, Stroke, Weight, charset, pad};

use super::host::{Asks, WordForm, open_form};
use crate::WordApp;
use crate::i18n::{fmt, fmt_plain};

/// The pad's side, in points.
const PAD: f32 = 320.0;
/// One cell of the character strip.
const CELL: egui::Vec2 = vec2(23.0, 26.0);
/// Cells to a row of the strip (the alphabet fits one row).
const STRIP_COLUMNS: usize = 26;
/// A weight preview's side, in points.
const PREVIEW: f32 = 100.0;
/// Font units to the pad's height: what `wordcraft_handwriting` maps a pad to, so the pen drawn
/// here is as thick as the Regular font will be.
const UNITS_PER_PAD: f32 = 700.0 / (pad::BASELINE - pad::TOP);
/// How many passes the list is shown before it is read from disk again.
const REFRESH_EVERY: u8 = 30;

fn label(text: impl Into<String>) -> Label {
    Label::from(text.into())
}

/// Opens `handwriting` (the list) or `handwritingSetup` (the pad; `{"id"}` to change one, none for a new one).
pub(crate) fn open(app: &mut WordApp, name: &str, params: &Value, parent: Option<DialogId>) -> Option<DialogId> {
    match name {
        "handwriting" => Some(open_form(app, parent, HandwritingsForm::default())),
        "handwritingSetup" => {
            let mut form = SetupForm::read(app, params.get("id").and_then(Value::as_str))?;
            // `{"char"}`: redraw that one letter, on the pad here or on the iPad.
            let one = params.get("char").and_then(Value::as_str).and_then(|s| {
                let mut chars = s.chars();
                chars.next().filter(|_| chars.next().is_none())
            });
            if let Some(c) = one
                && let Some(at) = all_chars().iter().position(|x| *x == c)
            {
                form.at = at;
                #[cfg(not(target_arch = "wasm32"))]
                {
                    form.ipad.only = Some(c);
                }
            }
            Some(open_form(app, parent, form))
        }
        _ => None,
    }
}

/// What Redraw this letter works on: the handwriting whose font the text at the selection is in,
/// and the letter, the one selected or, with nothing selected, the one just before the cursor.
/// `None` when the text isn't in one of the person's handwriting fonts or isn't one letter of it.
pub(crate) fn redraw_target(app: &mut WordApp) -> Option<(String, char)> {
    let font = wordcraft_engine::cmd::format::cached_state(&app.session).get("font").and_then(Value::as_str)?.to_string();
    let listed = app.session.run("handwriting.list", &json!({})).ok()?;
    let id = listed["handwritings"]
        .as_array()?
        .iter()
        .find(|h| h["families"].as_array().is_some_and(|f| f.iter().any(|x| x.as_str() == Some(font.as_str()))))?["id"]
        .as_str()?
        .to_string();
    let chars = all_chars();
    let one = |text: String| {
        let mut it = text.chars();
        match (it.next(), it.next()) {
            (Some(c), None) if chars.contains(&c) => Some(c),
            _ => None,
        }
    };
    let (a, b) = app.session.sel.ordered();
    let ch = if a != b {
        one(app.session.selected_text())
    } else if b.off > 0 {
        let mut before = b.clone();
        before.off -= 1;
        one(app.session.doc.copy_range(&before, &b).plain_text())
    } else {
        None
    }?;
    Some((id, ch))
}

// ---------------------------------------------------------------------------------------------
// The list
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Default, PartialEq)]
struct Item {
    id: String,
    name: String,
    written: u64,
    of: u64,
    families: Vec<String>,
}

/// The handwritings, and what stands in the way of showing all of them: the reason the list could
/// not be read, or the stored files that are damaged.
fn items(app: &mut WordApp) -> (Vec<Item>, Vec<String>) {
    let listed = match app.session.run("handwriting.list", &json!({})) {
        Ok(listed) => listed,
        Err(e) => return (Vec::new(), vec![e.to_string()]),
    };
    let trouble = listed["damaged"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let items = listed["handwritings"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|v| Item {
            id: text(v, "id"),
            name: text(v, "name"),
            written: v["written"].as_u64().unwrap_or(0),
            of: v["of"].as_u64().unwrap_or(0),
            families: v["families"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect(),
        })
        .collect();
    (items, trouble)
}

/// The list of handwritings.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct HandwritingsForm {
    #[serde(skip)]
    items: Vec<Item>,
    /// Why some handwritings are not shown (see [`items`]).
    #[serde(skip)]
    trouble: Vec<String>,
    /// The handwriting whose Remove was pressed once: a second press removes it.
    #[serde(skip)]
    removing: Option<String>,
    #[serde(skip)]
    refresh_in: u8,
}

impl HandwritingsForm {
    fn row(&mut self, ui: &mut Ui, item: &Item, asks: &mut Vec<Asks>) {
        Row::new().show(ui, |ui, _| {
            Stack::new().show(ui, |ui, _| {
                Text::new(label(item.name.clone())).role(TypeRole::Heading).show(ui);
                let (written, of) = (item.written.to_string(), item.of.to_string());
                let words = if item.families.is_empty() {
                    fmt(tl!("{written} of {of} characters written · no font yet: write a character and save"), &[("written", &written), ("of", &of)])
                } else {
                    fmt(
                        tl!("{written} of {of} characters written · in the font list as {fonts}"),
                        &[("written", &written), ("of", &of), ("fonts", &item.families.join(", "))],
                    )
                };
                Text::new(label(words)).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
            });
            if Button::new(label(tl!("Write with it"))).id_salt(("handwriting-use", &item.id)).enabled(!item.families.is_empty()).show(ui).clicked() {
                asks.push(Asks::Run("format.font".into(), json!({"name": item.name})));
            }
            if Button::new(label(tl!("Edit…"))).id_salt(("handwriting-edit", &item.id)).show(ui).clicked() {
                asks.push(Asks::Open("handwritingSetup".into(), json!({"id": item.id})));
            }
            let sure = self.removing.as_deref() == Some(item.id.as_str());
            let words = if sure { tl!("Remove for good?") } else { tl!("Remove") };
            if Button::new(label(words)).id_salt(("handwriting-remove", &item.id)).show(ui).clicked() {
                if sure {
                    asks.push(Asks::Run("handwriting.remove".into(), json!({"id": item.id})));
                    self.removing = None;
                    self.refresh_in = 0;
                } else {
                    self.removing = Some(item.id.clone());
                }
            }
        });
    }
}

impl WordForm for HandwritingsForm {
    fn key(&self) -> &'static str {
        "handwriting"
    }

    fn title(&self) -> Label {
        label(tl!("Handwriting"))
    }

    fn purpose(&self) -> Option<Label> {
        Some(Label::from(tl!("The handwriting fonts you have made, ready to type with.")))
    }

    fn buttons(&self) -> FormButtons {
        FormButtons::Close
    }

    fn prepare_mut(&mut self, app: &mut WordApp) {
        if self.refresh_in == 0 {
            (self.items, self.trouble) = items(app);
            self.refresh_in = REFRESH_EVERY;
        } else {
            self.refresh_in -= 1;
        }
    }

    fn body(&mut self, ui: &mut Ui, _cx: &mut FormCx<'_, '_>, asks: &mut Vec<Asks>) -> bool {
        ui.set_min_width(560.0);
        Text::new(label(tl!("Write each character once, and type in your own handwriting: Thin, Regular, Bold and Marker."))).show(ui);
        if self.items.is_empty() && self.trouble.is_empty() {
            Text::new(label(tl!("You have no handwriting yet."))).shade(Shade::Muted).show(ui);
        }
        if !self.trouble.is_empty() {
            Text::new(label(tl!("Some handwriting could not be read. Nothing was deleted; the files are left as they are:"))).show(ui);
            for line in &self.trouble {
                Text::new(label(line.clone())).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
            }
        }
        for item in self.items.clone() {
            self.row(ui, &item, asks);
        }
        let room = self.items.len() < MAX_HANDWRITINGS;
        Row::new().show(ui, |ui, _| {
            if Button::new(label(tl!("New handwriting…"))).enabled(room).show(ui).clicked() {
                asks.push(Asks::Open("handwritingSetup".into(), json!({})));
            }
            let has_sample = self.items.iter().any(|i| i.id == "sample-hand");
            if Button::new(label(tl!("Add a sample to try"))).enabled(room && !has_sample).show(ui).clicked() {
                asks.push(Asks::Run("handwriting.addSample".into(), json!({})));
                self.refresh_in = 0;
            }
        });
        let count = if room {
            fmt(tl!("{n} of {max} handwritings"), &[("n", &self.items.len().to_string()), ("max", &MAX_HANDWRITINGS.to_string())])
        } else {
            fmt(tl!("You have {max} handwritings, the most you can keep. Remove one to add another."), &[("max", &MAX_HANDWRITINGS.to_string())])
        };
        Text::new(label(count)).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
        true
    }

    fn answer(&mut self, _answer: super::host::ChildAnswer) {
        // A handwriting was saved in the setup screen: show it at once.
        self.refresh_in = 0;
    }

    fn commands(&self) -> Vec<(String, Value)> {
        Vec::new()
    }
}

// ---------------------------------------------------------------------------------------------
// The pad
// ---------------------------------------------------------------------------------------------

/// Writing one handwriting, a character at a time.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SetupForm {
    /// The handwriting as written so far.
    pub handwriting: Handwriting,
    /// Which character of the setup is on the pad (its place in `charset()`).
    pub at: usize,
    /// The stroke being drawn.
    #[serde(skip)]
    live: Vec<Point>,
    /// Write on iPad: the QR code and the characters arriving from the iPad.
    #[cfg(not(target_arch = "wasm32"))]
    #[serde(skip)]
    pub(crate) ipad: super::handwriting_ipad::IpadPanel,
}

/// The colours the pad is drawn in, from the interface theme.
struct Inks {
    paper: Color32,
    edge: Color32,
    guide: Color32,
    ghost: Color32,
    ink: Color32,
    muted: Color32,
    accent: Color32,
}

impl Inks {
    fn of(ui: &Ui) -> Inks {
        let color = craft::ui::runtime::env::Env::of(ui).tokens.color;
        let paint = |c: craft::theme::Rgba| Color32::from(craft::theme::Srgba::from(c));
        let ink = paint(color.text.normal);
        Inks {
            paper: paint(color.surface.sunken),
            edge: paint(color.line.border),
            guide: paint(color.text.faint).gamma_multiply(0.6),
            ghost: ink.gamma_multiply(0.10),
            ink,
            muted: paint(color.text.muted),
            accent: paint(color.accent.solid),
        }
    }
}

/// Room for something drawn by hand here, `name` telling the areas of the screen apart. `None` while
/// the framework is only measuring: it lays a row out more than once in a pass, and an area that
/// took the pointer in each of them would count one pen stroke several times.
fn area(ui: &mut Ui, size: egui::Vec2, sense: Sense, name: &'static str) -> Option<(Rect, egui::Response)> {
    let (_, rect) = ui.allocate_space(size);
    if craft::ui::runtime::measure::active(ui.ctx()) {
        return None;
    }
    let response = ui.interact(rect, egui::Id::unique(("gradespace-handwriting", name)), sense);
    Some((rect, response))
}

fn all_chars() -> Vec<char> {
    charset().collect()
}

/// A stroke's pen positions on screen, inside `rect` (a square pad).
fn on_screen(stroke: &Stroke, rect: Rect) -> Vec<Pos2> {
    stroke.points.iter().map(|p| pos2(rect.left() + p.x * rect.width(), rect.top() + p.y * rect.height())).collect()
}

/// Draws strokes as a round pen `width` wide would leave them.
fn draw_strokes<'a>(painter: &egui::Painter, strokes: impl Iterator<Item = &'a Stroke>, rect: Rect, width: f32, color: Color32) {
    for stroke in strokes {
        let points = on_screen(stroke, rect);
        // Round ends, and a dot for a stroke that is one point.
        for end in [points.first(), points.last()].into_iter().flatten() {
            painter.circle_filled(*end, width / 2.0, color);
        }
        if points.len() > 1 {
            painter.line(points, egui::Stroke::new(width, color));
        }
    }
}

impl SetupForm {
    /// The handwriting `id` as stored, or a new one with a name not taken yet.
    fn read(app: &mut WordApp, id: Option<&str>) -> Option<SetupForm> {
        let handwriting = match id {
            Some(id) => {
                let got = app.session.run("handwriting.get", &json!({"id": id})).ok()?;
                serde_json::from_value(got.get("handwriting")?.clone()).ok()?
            }
            None => {
                let taken: Vec<String> = items(app).0.into_iter().map(|i| i.name).collect();
                let base = tl!("My Handwriting");
                let name = std::iter::once(base.to_string())
                    .chain((2..).map(|n| format!("{base} {n}")))
                    .find(|name| !taken.iter().any(|t| t.eq_ignore_ascii_case(name)))?;
                Handwriting::new("", name)
            }
        };
        let chars = all_chars();
        let at = handwriting.next_missing().and_then(|c| chars.iter().position(|x| *x == c)).unwrap_or(0);
        Some(SetupForm { handwriting, at, ..SetupForm::default() })
    }

    /// The Regular pen's width, in pad heights.
    fn pen() -> f32 {
        Weight::Regular.pen_width() as f32 / UNITS_PER_PAD
    }

    /// Takes the characters that arrived from the iPad, as if drawn here. The pad moves to the
    /// latest one unless a stroke is being drawn on it.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn take_from_ipad(&mut self) {
        let chars = all_chars();
        for (ch, sample) in self.ipad.poll() {
            self.handwriting.glyphs.insert(ch, sample);
            if self.live.is_empty()
                && let Some(at) = chars.iter().position(|c| *c == ch)
            {
                self.at = at;
            }
        }
    }

    fn current(&self) -> char {
        all_chars().get(self.at).copied().unwrap_or('A')
    }

    fn sample(&mut self) -> &mut Sample {
        let ch = self.current();
        self.handwriting.glyphs.entry(ch).or_default()
    }

    fn is_written(&self, ch: char) -> bool {
        self.handwriting.glyphs.get(&ch).is_some_and(|s| !s.is_blank())
    }

    fn step(&mut self, by: isize) {
        let last = all_chars().len().saturating_sub(1);
        self.at = self.at.saturating_add_signed(by).min(last);
        self.live.clear();
    }

    /// The ruled pad: the guide lines, a faint copy of the character to write, and the strokes.
    fn pad(&mut self, ui: &mut Ui) {
        let Some((rect, response)) = area(ui, vec2(PAD, PAD), Sense::click_and_drag(), "pad") else { return };
        let ch = self.current();
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Canvas, true, fmt_plain(tl!("Writing pad for {character}"), &[("character", &ch.to_string())]))
        });
        let inks = Inks::of(ui);
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 8.0, inks.paper);
        painter.rect_stroke(rect, 8.0, egui::Stroke::new(1.0, inks.edge), StrokeKind::Inside);
        for (at, name, strong) in
            [(pad::TOP, tl!("top"), true), (pad::MIDDLE, tl!("middle"), false), (pad::BASELINE, tl!("line"), true), (pad::TAIL, tl!("tail"), false)]
        {
            let y = rect.top() + at * PAD;
            let width = if strong { 1.5 } else { 1.0 };
            painter.line_segment([pos2(rect.left() + 10.0, y), pos2(rect.right() - 10.0, y)], egui::Stroke::new(width, inks.guide));
            painter.text(pos2(rect.right() - 12.0, y - 2.0), Align2::RIGHT_BOTTOM, name, FontId::proportional(10.0), inks.muted);
        }
        // The character to write, faint, standing on the line and reaching the top line.
        let size = (pad::BASELINE - pad::TOP) * PAD / 0.72;
        let foot = pos2(rect.center().x, rect.top() + pad::BASELINE * PAD + size * 0.235);
        painter.text(foot, Align2::CENTER_BOTTOM, self.current(), FontId::proportional(size), inks.ghost);

        self.take_pen(ui, &response, rect);

        let pen = Self::pen() * PAD;
        let ch = self.current();
        if let Some(sample) = self.handwriting.glyphs.get(&ch) {
            draw_strokes(&painter, sample.strokes.iter(), rect, pen, inks.ink);
        }
        if !self.live.is_empty() {
            let live = Stroke { points: self.live.clone() };
            draw_strokes(&painter, std::iter::once(&live), rect, pen, inks.ink);
        }
        if response.dragged() {
            ui.ctx().request_repaint();
        }
    }

    /// Follows the pen: every position the pointer reported this pass, not only the last, so a
    /// fast stroke keeps its shape.
    fn take_pen(&mut self, ui: &Ui, response: &egui::Response, rect: Rect) {
        let to_pad = |p: Pos2| Point { x: ((p.x - rect.left()) / PAD).clamp(-0.02, 1.02), y: ((p.y - rect.top()) / PAD).clamp(-0.02, 1.02) };
        if response.drag_started() {
            self.live.clear();
            if let Some(origin) = ui.input(|i| i.pointer.press_origin()) {
                self.live.push(to_pad(origin));
            }
        }
        if response.dragged() {
            let moves: Vec<Pos2> = ui.input(|i| {
                i.events
                    .iter()
                    .filter_map(|e| match e {
                        egui::Event::PointerMoved(p) => Some(*p),
                        _ => None,
                    })
                    .collect()
            });
            for p in moves.into_iter().chain(response.interact_pointer_pos()) {
                let p = to_pad(p);
                if self.live.last() != Some(&p) {
                    self.live.push(p);
                }
            }
        }
        if response.drag_stopped() {
            let points = std::mem::take(&mut self.live);
            if !points.is_empty() {
                self.sample().strokes.push(Stroke { points });
            }
        } else if response.clicked()
            && let Some(p) = response.interact_pointer_pos()
        {
            // A tap: the dot of an i, a full stop.
            self.sample().strokes.push(Stroke { points: vec![to_pad(p)] });
        }
    }

    /// The character on the pad in each of the four weights.
    fn weights(&self, ui: &mut Ui) {
        let inks = Inks::of(ui);
        let empty = Sample::default();
        let sample = self.handwriting.glyphs.get(&self.current()).unwrap_or(&empty);
        Row::new().show(ui, |ui, _| {
            for weight in Weight::ALL {
                let (_, rect) = ui.allocate_space(vec2(PREVIEW, PREVIEW + 16.0));
                let square = Rect::from_min_size(rect.min, vec2(PREVIEW, PREVIEW));
                let painter = ui.painter_at(rect);
                painter.rect_filled(square, 6.0, inks.paper);
                painter.rect_stroke(square, 6.0, egui::Stroke::new(1.0, inks.edge), StrokeKind::Inside);
                let pen = weight.pen_width() as f32 / UNITS_PER_PAD * PREVIEW;
                draw_strokes(&painter, sample.strokes.iter(), square, pen, inks.ink);
                painter.text(
                    pos2(rect.center().x, rect.bottom()),
                    Align2::CENTER_BOTTOM,
                    tl!(weight.label()),
                    FontId::proportional(11.0),
                    inks.muted,
                );
            }
        });
    }

    /// The characters of the current step: written ones filled in, the one on the pad ringed. A click goes to one.
    fn strip(&mut self, ui: &mut Ui) {
        let chars = all_chars();
        let Some(group) = CharGroup::of(self.current()) else { return };
        let members: Vec<(usize, char)> = chars.iter().copied().enumerate().filter(|(_, c)| CharGroup::of(*c) == Some(group)).collect();
        let rows = members.len().div_ceil(STRIP_COLUMNS);
        let Some((rect, response)) = area(ui, vec2(CELL.x * STRIP_COLUMNS as f32, CELL.y * rows as f32), Sense::click(), "strip") else { return };
        let inks = Inks::of(ui);
        let painter = ui.painter_at(rect);
        let cell_of = |n: usize| Rect::from_min_size(rect.min + vec2((n % STRIP_COLUMNS) as f32 * CELL.x, (n / STRIP_COLUMNS) as f32 * CELL.y), CELL);
        for (n, (index, ch)) in members.iter().enumerate() {
            let cell = cell_of(n).shrink(1.5);
            let written = self.is_written(*ch);
            if written {
                painter.rect_filled(cell, 4.0, inks.accent.gamma_multiply(0.16));
            }
            let edge = if *index == self.at { egui::Stroke::new(2.0, inks.accent) } else { egui::Stroke::new(1.0, inks.edge) };
            painter.rect_stroke(cell, 4.0, edge, StrokeKind::Inside);
            painter.text(cell.center(), Align2::CENTER_CENTER, *ch, FontId::proportional(13.0), if written { inks.ink } else { inks.muted });
        }
        if response.clicked()
            && let Some(p) = response.interact_pointer_pos()
        {
            let n = ((p.y - rect.top()) / CELL.y) as usize * STRIP_COLUMNS + ((p.x - rect.left()) / CELL.x) as usize;
            if let Some((index, _)) = members.get(n) {
                self.at = *index;
                self.live.clear();
            }
        }
    }

    /// The four steps, each with how much of it is written; a click goes to its first unwritten character.
    fn steps(&mut self, ui: &mut Ui) {
        let chars = all_chars();
        let current = CharGroup::of(self.current());
        Row::new().show(ui, |ui, _| {
            for group in CharGroup::ALL {
                let members = group.chars();
                let done = members.iter().filter(|c| self.is_written(**c)).count();
                let words = format!("{} {done}/{}", tl!(group.label()), members.len());
                if Button::new(label(words)).id_salt(("handwriting-step", group.label())).selected(current == Some(group)).show(ui).clicked() {
                    let target = members.iter().find(|c| !self.is_written(**c)).or(members.first());
                    if let Some(at) = target.and_then(|c| chars.iter().position(|x| x == c)) {
                        self.at = at;
                        self.live.clear();
                    }
                }
            }
        });
    }

    fn side(&mut self, ui: &mut Ui) {
        let total = all_chars().len();
        Stack::new().show(ui, |ui, _| {
            Text::new(label(fmt(tl!("Write {character}"), &[("character", &self.current().to_string())]))).role(TypeRole::Heading).show(ui);
            Text::new(label(fmt(
                tl!("Character {n} of {total}. Stand it on the line; tall letters reach the top line, tails drop to the tail line."),
                &[("n", &(self.at + 1).to_string()), ("total", &total.to_string())],
            )))
            .role(TypeRole::Caption)
            .shade(Shade::Muted)
            .show(ui);
            self.weights(ui);
            let has_ink = self.is_written(self.current());
            Row::new().show(ui, |ui, _| {
                if Button::new(label(tl!("Undo stroke"))).enabled(has_ink).show(ui).clicked() {
                    self.sample().strokes.pop();
                }
                if Button::new(label(tl!("Clear"))).enabled(has_ink).show(ui).clicked() {
                    self.sample().strokes.clear();
                }
            });
            Row::new().show(ui, |ui, _| {
                if Button::new(label(tl!("Back"))).enabled(self.at > 0).show(ui).clicked() {
                    self.step(-1);
                }
                if Button::new(label(tl!("Next"))).enabled(self.at + 1 < total).show(ui).clicked() {
                    self.step(1);
                }
            });
            #[cfg(not(target_arch = "wasm32"))]
            self.ipad.show(ui, Self::pen());
        });
    }
}

impl WordForm for SetupForm {
    fn key(&self) -> &'static str {
        "handwritingSetup"
    }

    fn title(&self) -> Label {
        label(tl!("Write Your Handwriting"))
    }

    fn purpose(&self) -> Option<Label> {
        Some(Label::from(tl!("Write each letter once to make a font of your handwriting.")))
    }

    fn ok_label(&self) -> Option<Label> {
        Some(label(tl!("Save handwriting")))
    }

    fn body(&mut self, ui: &mut Ui, _cx: &mut FormCx<'_, '_>, _asks: &mut Vec<Asks>) -> bool {
        ui.set_min_width(CELL.x * STRIP_COLUMNS as f32 + 8.0);
        #[cfg(not(target_arch = "wasm32"))]
        self.take_from_ipad();
        Row::new().show(ui, |ui, _| {
            Text::new(label(tl!("Name:"))).show(ui);
            TextField::new(label(tl!("Name:")), Bind::bound(&mut self.handwriting.name)).limit(Some(24)).show(ui);
            let written = self.handwriting.written();
            Text::new(label(fmt(
                tl!("{written} of {total} written. You can save at any point and carry on later."),
                &[("written", &written.to_string()), ("total", &all_chars().len().to_string())],
            )))
            .role(TypeRole::Caption)
            .shade(Shade::Muted)
            .show(ui);
        });
        self.steps(ui);
        Row::new().show(ui, |ui, _| {
            self.pad(ui);
            self.side(ui);
        });
        self.strip(ui);
        !self.handwriting.name.trim().is_empty()
    }

    fn commands(&self) -> Vec<(String, Value)> {
        // Blank samples (a character cleared again) are not worth storing.
        let mut handwriting = self.handwriting.clone();
        handwriting.glyphs.retain(|_, sample| !sample.is_blank());
        vec![("handwriting.save".into(), json!({"handwriting": handwriting}))]
    }
}
