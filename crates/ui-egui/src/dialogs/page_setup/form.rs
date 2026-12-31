//! The Page Setup form: Margins, Orientation, Pages and Paper, Document Grid, Headers and footers,
//! from the library's fields and words. It follows the library's own `PageSetupDialog` (craft-libs,
//! MIT), which cuts the right edge of the Bottom and Right margins; [`pairs`] is what differs.

use std::ops::RangeInclusive;

use craft::behavior::{ColumnWidth, EditEvent, NumberCodec};
use craft::pages::setup::{MAX_PAGE_SIDE, MIN_PAGE_SIDE, PAPER_SIZES, paper_named};
use craft::pages::ui::setup::{MARGIN_SCRUB_STEP, PageSetupDialogWords};
use craft::pages::{DocumentGrid, GridKind, MAX_GRID_COUNT, Orientation, PageSetup, PageVerticalAlign};
use craft::theme::variant::Tone;
use craft::ui::choice::{Checkbox, Radio, RadioGroup};
use craft::ui::contract::{Bind, EditResponse, Entry, FieldLayout, Props as _, Remember as _, Show as _, ShowContainer as _, SideLabel};
use craft::ui::dialog::HeldAnswer;
use craft::ui::display::Text;
use craft::ui::form::{Field, FieldGroup};
use craft::ui::layout::GridFit;
use craft::ui::layout_components::{Grid, Row};
use craft::ui::notices::{Notice, NoticeLayout};
use craft::ui::patterns::form_dialogs::{FormCx, FormDialog, FormOutput};
use craft::ui::pickers::Select;
use craft::ui::runtime::env::{Env, Label, UnitKind, Units};
use craft::ui::runtime::words::CommonWords;
use craft::ui::sections::{GroupBox, HeaderStrength, TitleRow};
use craft::ui::text::NumberField;
use egui::Ui;

/// Shows Page Setup over `setup`, its lengths in `unit`. OK files the setup in `held`.
pub(super) fn show(ui: &mut Ui, setup: &mut PageSetup, unit: UnitKind, held: &mut HeldAnswer<PageSetup>) -> FormOutput<PageSetup> {
    let env = Env::of(ui);
    let (words, common) = (env.words::<PageSetupDialogWords>(), env.words::<CommonWords>());
    let rows = Rows { words: &words, common: &common, units: env.units(), unit };
    FormDialog::new(words.title.clone(), Bind::bound(setup)).outer_gesture(true).held(held).show(ui, |ui, form, setup| {
        let margins = rows.margins(ui, form, setup);
        rows.orientation(ui, setup);
        let pages = rows.pages(ui, form, setup);
        let grid = rows.grid(ui, form, setup);
        rows.layout(ui, setup);
        margins && pages && grid
    })
}

/// Which row of the paper list is chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PaperChoice {
    Named(usize),
    Custom,
}

/// Whether Custom size stays chosen while the numbers match a paper name.
#[derive(Clone, Default)]
struct CustomSize(bool);

/// The setup from before the length gesture that is running, so a cancel restores everything the gesture touched (a
/// width typed past the height turns the orientation too).
#[derive(Clone, Default)]
struct Before(Option<PageSetup>);

/// `value` rounded to `places` decimals.
fn rounded(value: f64, places: usize) -> f64 {
    let scale = 10f64.powi(i32::try_from(places).unwrap_or(0));
    (value * scale).round() / scale
}

/// `points` in `unit`, treating a point as a pixel at 72 pixels per inch.
fn in_unit(unit: UnitKind, points: f64) -> f64 {
    unit.from_pixels(points, 0.0, UnitKind::POINTS_PER_INCH, UnitKind::POINTS_PER_INCH).unwrap_or(points)
}

/// `value` in `unit` as points.
fn to_points(unit: UnitKind, value: f64) -> f64 {
    unit.to_pixels(value, 0.0, UnitKind::POINTS_PER_INCH, UnitKind::POINTS_PER_INCH).unwrap_or(value)
}

/// What the dialog's rows share in one pass.
struct Rows<'a> {
    words: &'a PageSetupDialogWords,
    common: &'a CommonWords,
    units: Units,
    unit: UnitKind,
}

/// The columns of a grid of number rows: a caption and its field, twice ("Top: [ ]  Bottom: [ ]").
const PAIRS: [ColumnWidth; 4] = [ColumnWidth::Content; 4];

/// A grid of number rows as wide as its widest captions together. The library's dialog lets the grid
/// size itself by its widest row, and cuts the last field when two captions wider than that row's
/// stand in different rows ("Gutter:" and "Bottom:").
fn pairs() -> Grid {
    Grid::new(&PAIRS).fit(GridFit::Fixed)
}

/// One length of the setup: where it is and which values it takes (points).
#[derive(Clone)]
struct Length {
    key: &'static str,
    label: Label,
    get: fn(&PageSetup) -> f64,
    set: fn(&mut PageSetup, f64),
    range: RangeInclusive<f64>,
}

/// Runs the events of a number field of the dialog in order: `write` puts their values into the setup. A `Begin`
/// remembers the setup; a `Cancel` puts the remembered setup back.
fn apply(form: &mut FormCx<'_, '_>, setup: &mut PageSetup, edit: &EditResponse<Option<f64>>, write: impl Fn(&mut PageSetup, f64)) {
    for event in &edit.events {
        match event {
            EditEvent::Begin { .. } => {
                form.memory::<Before>().0 = Some(setup.clone());
            }
            EditEvent::Cancel { .. } => {
                if let Some(before) = form.memory::<Before>().0.take() {
                    *setup = before;
                }
            }
            event => {
                if let Some(value) = event.value().copied().flatten() {
                    write(setup, value);
                }
                if matches!(event, EditEvent::Commit { .. } | EditEvent::Set { .. }) {
                    form.memory::<Before>().0 = None;
                }
            }
        }
    }
}

impl Rows<'_> {
    /// The caption cell of a grid row: `label` with the language's colon, dimmed while the field is disabled.
    fn caption(&self, ui: &mut Ui, label: &Label, enabled: bool) {
        Text::new(Label::from(self.common.caption.fill(&[("caption", label.as_str())]))).enabled(enabled).show(ui);
    }

    /// A length in the dialog's unit over the setup's value, as two grid cells (its caption and its field), which an
    /// edit changes (clamped to the range). A value that rounds to what the field showed changes nothing, so an
    /// untouched length keeps its exact value. `false` while the field's text is not a number.
    fn length(&self, ui: &mut Ui, form: &mut FormCx<'_, '_>, setup: &mut PageSetup, length: Length) -> bool {
        let Length { key, label, get, set, range } = length;
        let unit = self.unit;
        let places = *unit.decimals().end();
        let exact = get(setup);
        let shown = rounded(in_unit(unit, exact), places);
        let codec = NumberCodec::new(self.units.reader(Some(unit)), places);
        self.caption(ui, &label, true);
        let field = NumberField::new(label.clone(), Bind::given(Some(shown)))
            .id_salt(key)
            .codec(codec)
            .range(in_unit(unit, *range.start())..=in_unit(unit, *range.end()))
            .step(in_unit(unit, MARGIN_SCRUB_STEP))
            .unit(self.units.symbol(unit))
            .show(ui);
        apply(form, setup, &field.edit, |next, value| {
            let points = if rounded(value, places) == shown { exact } else { to_points(unit, value).clamp(*range.start(), *range.end()) };
            set(next, points);
        });
        !field.edit.unparsed
    }

    /// The Margins section: Top and Bottom, Left and Right, then the gutter, two to a line; the notice under them while
    /// the margins do not fit.
    fn margins(&self, ui: &mut Ui, form: &mut FormCx<'_, '_>, setup: &mut PageSetup) -> bool {
        let words = self.words;
        let (left, right) = if setup.mirrored { (&words.inside, &words.outside) } else { (&words.left, &words.right) };
        let side = 0.0..=MAX_PAGE_SIDE;
        let (left, right) = (left.clone(), right.clone());
        section(ui, &words.margins, |ui| {
            let mut valid = true;
            pairs().show(ui, |ui, _| {
                let mut side_cells = |ui: &mut Ui, key: &'static str, label: Label, get: fn(&PageSetup) -> f64, set: fn(&mut PageSetup, f64)| {
                    valid &= self.length(ui, form, setup, Length { key, label, get, set, range: side.clone() });
                };
                side_cells(ui, "top", words.top.clone(), |s| s.margins.top, |s, v| s.margins.top = v);
                side_cells(ui, "bottom", words.bottom.clone(), |s| s.margins.bottom, |s, v| s.margins.bottom = v);
                side_cells(ui, "left", left.clone(), |s| s.margins.left, |s, v| s.margins.left = v);
                side_cells(ui, "right", right.clone(), |s| s.margins.right, |s, v| s.margins.right = v);
                side_cells(ui, "gutter", words.gutter.clone(), |s| s.gutter, |s, v| s.gutter = v);
            });
            valid && self.fit_notice(ui, setup)
        })
        .unwrap_or(true)
    }

    /// The notice under the margins while they do not fit; `false` then.
    fn fit_notice(&self, ui: &mut Ui, setup: &PageSetup) -> bool {
        let fits = setup.margins.fit(setup.width, setup.height, setup.gutter);
        if !fits {
            Notice::new(Tone::Bad, self.words.margins_dont_fit.clone()).layout(NoticeLayout::Inline).show(ui);
        }
        fits
    }

    /// The Orientation section.
    fn orientation(&self, ui: &mut Ui, setup: &mut PageSetup) {
        let words = self.words;
        section(ui, &words.orientation, |ui| {
            let after = SideLabel::new().layout(FieldLayout::After);
            let group = RadioGroup::new(words.orientation.clone(), Bind::given(setup.orientation)).show(ui, |ui, cx| {
                Row::new().show(ui, |ui, _| {
                    cx.labelled(ui, "portrait", words.portrait.clone(), after.clone(), Radio::new(Orientation::Portrait));
                    cx.labelled(ui, "landscape", words.landscape.clone(), after.clone(), Radio::new(Orientation::Landscape));
                });
            });
            if let Some(orientation) = group.output.value().copied() {
                setup.set_orientation(orientation);
            }
        });
    }

    /// The Pages section: Mirror margins, then the Paper rows under their own heading.
    fn pages(&self, ui: &mut Ui, form: &mut FormCx<'_, '_>, setup: &mut PageSetup) -> bool {
        let words = self.words;
        let title = &words.pages;
        // The check box stands at the section's start, outside the field group, whose label column
        // (Paper size:) would set it in the field column.
        GroupBox::new(title.clone(), None)
            .show(ui, |ui, _| {
                let check = Checkbox::new(Bind::given(setup.mirrored)).label(words.mirror_margins.clone()).show(ui);
                if let Some(on) = check.value().copied() {
                    setup.mirrored = on;
                }
                TitleRow::new(words.paper.clone()).strength(HeaderStrength::Section).show(ui);
                FieldGroup::new(title.clone()).show(ui, |ui, _| self.paper_rows(ui, form, setup)).inner
            })
            .inner
            .flatten()
            .unwrap_or(true)
    }

    /// The Paper rows: the list of papers plus Custom size, then Width and Height on one line.
    fn paper_rows(&self, ui: &mut Ui, form: &mut FormCx<'_, '_>, setup: &mut PageSetup) -> bool {
        let (words, papers) = (self.words, PAPER_SIZES);
        let named = paper_named(papers, setup.width, setup.height).and_then(|paper| papers.iter().position(|other| other == paper));
        let custom = form.memory::<CustomSize>().0;
        let choice = match named {
            Some(index) if !custom => PaperChoice::Named(index),
            _ => PaperChoice::Custom,
        };
        let mut entries: Vec<Entry<PaperChoice>> =
            papers.iter().enumerate().map(|(index, paper)| Entry::new(PaperChoice::Named(index), words.paper_name(paper))).collect();
        entries.push(Entry::new(PaperChoice::Custom, words.custom_size.clone()));
        Field::new(words.paper_size.clone()).id_salt("paper").show(ui, |ui, _| {
            let picked = Select::new(words.paper_size.clone(), Bind::given(choice), &entries).show(ui);
            match picked.value().copied() {
                Some(PaperChoice::Named(index)) => {
                    if let Some(paper) = papers.get(index) {
                        let (width, height) = setup.orientation.turn((paper.width, paper.height));
                        setup.set_size(width, height);
                    }
                    form.memory::<CustomSize>().0 = false;
                }
                Some(PaperChoice::Custom) => form.memory::<CustomSize>().0 = true,
                None => {}
            }
        });
        let sides = MIN_PAGE_SIDE..=MAX_PAGE_SIDE;
        let width = Length { key: "width", label: words.width.clone(), get: |s| s.width, set: |s, v| s.set_size(v, s.height), range: sides.clone() };
        let height = Length { key: "height", label: words.height.clone(), get: |s| s.height, set: |s, v| s.set_size(s.width, v), range: sides };
        let mut valid = true;
        pairs().show(ui, |ui, _| {
            let wide = self.length(ui, form, setup, width.clone());
            valid = self.length(ui, form, setup, height.clone()) && wide;
        });
        valid
    }

    /// The Document Grid section: the kinds in a wrapping row, the two counts the kind enables on one
    /// line, then the section direction and the vertical alignment. `false` while a count's text is
    /// not a number.
    fn grid(&self, ui: &mut Ui, form: &mut FormCx<'_, '_>, setup: &mut PageSetup) -> bool {
        let words = self.words;
        let Some(grid) = setup.grid else { return true };
        section(ui, &words.grid, |ui| {
            let after = SideLabel::new().layout(FieldLayout::After);
            let group = RadioGroup::new(words.grid.clone(), Bind::given(grid.kind)).show(ui, |ui, cx| {
                Row::new().wrap(true).show(ui, |ui, _| {
                    cx.labelled(ui, "none", words.grid_none.clone(), after.clone(), Radio::new(GridKind::None));
                    cx.labelled(ui, "lines", words.grid_lines.clone(), after.clone(), Radio::new(GridKind::Lines));
                    cx.labelled(ui, "linesAndChars", words.grid_lines_and_chars.clone(), after.clone(), Radio::new(GridKind::LinesAndChars));
                    cx.labelled(ui, "snapToChars", words.grid_snap_to_chars.clone(), after.clone(), Radio::new(GridKind::SnapToChars));
                });
            });
            if let (Some(kind), Some(grid)) = (group.output.value().copied(), setup.grid.as_mut()) {
                grid.kind = kind;
            }
            let kind = setup.grid.map_or(grid.kind, |grid| grid.kind);
            let mut valid = true;
            pairs().show(ui, |ui, _| {
                let chars = self.count(
                    ui,
                    form,
                    setup,
                    ("chars", words.chars_per_line.clone(), kind.chars_enabled()),
                    |grid| grid.chars_per_line,
                    |grid, count| grid.chars_per_line = count,
                );
                let lines = self.count(
                    ui,
                    form,
                    setup,
                    ("lines", words.lines_per_page.clone(), kind.lines_enabled()),
                    |grid| grid.lines_per_page,
                    |grid, count| grid.lines_per_page = count,
                );
                valid = chars && lines;
            });
            self.direction_row(ui, setup);
            self.vertical_row(ui, setup);
            valid
        })
        .unwrap_or(true)
    }

    /// One count of the grid as two grid cells (its caption and its field), a whole number from 1 to
    /// [`MAX_GRID_COUNT`] that `enabled` lets the user edit; `key`, `label` and `enabled` are given as one tuple.
    /// `false` while the field's text is not a number.
    fn count(
        &self,
        ui: &mut Ui,
        form: &mut FormCx<'_, '_>,
        setup: &mut PageSetup,
        (key, label, enabled): (&'static str, Label, bool),
        get: fn(&DocumentGrid) -> u32,
        set: fn(&mut DocumentGrid, u32),
    ) -> bool {
        let Some(grid) = setup.grid else { return true };
        let shown = f64::from(get(&grid));
        let codec = NumberCodec::new(self.units.reader(None), 0);
        self.caption(ui, &label, enabled);
        let field = NumberField::new(label.clone(), Bind::given(Some(shown)))
            .id_salt(key)
            .codec(codec)
            .range(1.0..=f64::from(MAX_GRID_COUNT))
            .enabled(enabled)
            .show(ui);
        apply(form, setup, &field.edit, |next, value| {
            if let Some(grid) = next.grid.as_mut() {
                set(grid, value.round().clamp(1.0, f64::from(MAX_GRID_COUNT)) as u32);
            }
        });
        !field.edit.unparsed
    }

    /// The Vertical alignment row.
    fn vertical_row(&self, ui: &mut Ui, setup: &mut PageSetup) {
        let words = self.words;
        let entries = [
            Entry::new(PageVerticalAlign::Top, words.align_top.clone()),
            Entry::new(PageVerticalAlign::Center, words.align_center.clone()),
            Entry::new(PageVerticalAlign::Justify, words.align_justified.clone()),
            Entry::new(PageVerticalAlign::Bottom, words.align_bottom.clone()),
        ];
        Field::new(words.vertical_alignment.clone()).id_salt("vertical").show(ui, |ui, _| {
            let picked = Select::new(words.vertical_alignment.clone(), Bind::given(setup.vertical_align), &entries).show(ui);
            if let Some(align) = picked.value().copied() {
                setup.vertical_align = align;
            }
        });
    }

    /// The Headers and footers section: odd and even pages and first page.
    fn layout(&self, ui: &mut Ui, setup: &mut PageSetup) {
        let words = self.words;
        section(ui, &words.headers_and_footers, |ui| {
            let odd_even = Checkbox::new(Bind::given(setup.different_odd_even)).label(words.different_odd_even.clone()).show(ui);
            if let Some(on) = odd_even.value().copied() {
                setup.different_odd_even = on;
            }
            let first = Checkbox::new(Bind::given(setup.different_first)).label(words.different_first.clone()).show(ui);
            if let Some(on) = first.value().copied() {
                setup.different_first = on;
            }
        });
    }

    /// The Section direction row: its caption, then Left-to-right and Right-to-left on the same line.
    fn direction_row(&self, ui: &mut Ui, setup: &mut PageSetup) {
        let words = self.words;
        Row::new().show(ui, |ui, _| {
            self.caption(ui, &words.section_direction, true);
            let after = SideLabel::new().layout(FieldLayout::After);
            let group = RadioGroup::new(words.section_direction.clone(), Bind::given(setup.right_to_left)).show(ui, |ui, cx| {
                Row::new().show(ui, |ui, _| {
                    cx.labelled(ui, "ltr", words.left_to_right.clone(), after.clone(), Radio::new(false));
                    cx.labelled(ui, "rtl", words.right_to_left.clone(), after.clone(), Radio::new(true));
                });
            });
            if let Some(on) = group.output.value().copied() {
                setup.right_to_left = on;
            }
        });
    }
}

/// A section of the dialog: a framed box titled `title` over a field group, so the section's fields share one label
/// column.
fn section<R>(ui: &mut Ui, title: &Label, mut body: impl FnMut(&mut Ui) -> R) -> Option<R> {
    GroupBox::new(title.clone(), None).show(ui, |ui, _| FieldGroup::new(title.clone()).show(ui, |ui, _| body(ui)).inner).inner.flatten()
}
