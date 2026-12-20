//! File › Options drawn as settings in cards: a column with the title, the search field and the page list (an icon per
//! page, the shown page on the soft accent), and beside it the shown page: its title, a line saying what it holds,
//! Reset this page, and each group as a heading over a rounded card of rows. A row has its label (and its help in a
//! muted line under it) at the reading start and its control at the end: a switch for an on/off setting, segments for
//! a choice of up to three, the library's drop-down, number and text fields for the rest. Rows the host draws
//! ([`PreferencesModel::custom_row`]) and whole pages it draws ([`PreferencesModel::custom_page`]) keep the host's
//! drawing.
//!
//! Only the framework's public preferences model is used: the pages, the search rule ([`list_pages`], [`row_shown`],
//! [`shown_position`]), [`PreferencesModel::set`] and [`PreferencesModel::reset_page`], and the [`PreferencesState`]
//! that holds the search text and the page picked. Edits and Reset reach the model once, after the page's real run.

use craft::i18n::matcher::Matcher;
use craft::theme::variant::Tone;
use craft::theme::{Emphasis, Variant};
use craft::ui::buttons::Button;
use craft::ui::choice::{Segmented, Switch};
use craft::ui::contract::{Bind, Entry, FieldLayout, Props as _, Show as _, ShowContainer as _, Sizing};
use craft::ui::display::{Shade, Text};
use craft::ui::form::Field;
use craft::ui::layout_components::Stack;
use craft::ui::patterns::preferences::{
    Listed, PageSpec, PrefValue, PreferencesModel, PreferencesState, PreferencesWords, RowKind, RowSpec, list_pages, row_shown, shown_position,
};
use craft::ui::pickers::Select;
use craft::ui::primitives::{IconSpec, paint_icon};
use craft::ui::runtime::env::{Env, LengthUnits};
use craft::ui::style::{StyleColor, TypeRole, rgba_color};
use craft::ui::text::{NumberField, TextField};
use egui::accesskit::Role;
use egui::{
    Align, Align2, CornerRadius, FontFamily, FontId, Id, Layout, Rect, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use std::ops::RangeInclusive;

/// The inner column's width: the title, the search field and the page list.
const COLUMN: f32 = 210.0;
/// The widest the shown page's cards grow, so a row's label and its control stay within one glance.
const CONTENT_MOST: f32 = 860.0;
/// A card's corner radius.
const CARD_RADIUS: u8 = 12;
/// The room between a card's edge and its rows' text, across and down.
const ROW_PAD: egui::Vec2 = egui::Vec2::new(18.0, 12.0);
/// The least room between a row's label and its control.
const ROW_GAP: f32 = 24.0;
/// The most of a row's width its label and help take, so a long help line wraps as a paragraph.
const LABEL_MOST: f32 = 0.68;
/// A choice of this many options or fewer shows as segments.
const SEGMENTS_MAX: usize = 3;
/// A control's size before its first pass, so a row starts near its final height.
const CONTROL_GUESS: egui::Vec2 = egui::Vec2::new(44.0, 24.0);

/// How a row of the host's lays out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowLook {
    /// The label at the reading start, the control at the end.
    Inline,
    /// The label and help over the control, which takes the card's width: a list, or text that is the row's value.
    Block,
}

/// What the host tells the page beyond its model: a page's icon and its one-line description, and how a row it
/// draws lays out.
pub(crate) trait CardsHost: PreferencesModel {
    /// The icon of the page `id` in the page list.
    fn page_icon(&self, id: &str) -> &'static str;
    /// The line under the page's title saying what it holds.
    fn page_description(&self, id: &str) -> Option<&'static str>;
    /// How the [`RowKind::Custom`] row `key` lays out.
    fn custom_look(&self, key: &str) -> RowLook;
}

/// One entry of the page list.
#[derive(Clone, Debug)]
pub(crate) struct PageEntry {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) dimmed: bool,
}

/// What a row edits, copied from the host's model so the host can be borrowed again to draw its own rows.
#[derive(Clone, Debug)]
pub(crate) enum Kind {
    Bool(bool),
    Choice {
        value: String,
        options: Vec<Entry<String>>,
    },
    Int {
        value: i64,
        range: RangeInclusive<i64>,
    },
    Float {
        value: f64,
        range: RangeInclusive<f64>,
        decimals: u8,
        step: Option<f64>,
    },
    Length {
        value: f64,
        range: RangeInclusive<f64>,
        lengths: LengthUnits,
    },
    Text {
        value: String,
        placeholder: Option<String>,
    },
    /// The host draws the control.
    Custom,
    /// The host draws whole rows, labels included.
    CustomRows,
}

/// A row of the shown page.
#[derive(Clone, Debug)]
pub(crate) struct ShownRow {
    pub(crate) key: String,
    pub(crate) label: String,
    pub(crate) help: Option<String>,
    pub(crate) enabled: bool,
    pub(crate) pills: Option<bool>,
    pub(crate) kind: Kind,
}

/// A group of the shown page: its heading and the rows the search keeps.
#[derive(Clone, Debug)]
pub(crate) struct ShownGroup {
    pub(crate) title: Option<String>,
    pub(crate) rows: Vec<ShownRow>,
}

/// The page to draw.
#[derive(Clone, Debug)]
pub(crate) struct ShownPage {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) custom: bool,
    pub(crate) resettable: bool,
    pub(crate) footnote: Option<String>,
    pub(crate) groups: Vec<ShownGroup>,
}

/// The host's pages under the search: the pages listed and the page shown.
#[derive(Clone, Debug)]
pub(crate) struct Snapshot {
    pub(crate) list: Vec<PageEntry>,
    pub(crate) shown: Option<ShownPage>,
    pub(crate) searching: bool,
}

/// `options` with owned ids.
fn owned(options: &[Entry<&str>]) -> Vec<Entry<String>> {
    options
        .iter()
        .map(|option| match option.value() {
            Some(id) => Entry::new((*id).to_owned(), option.label().clone()).enabled(option.is_enabled()),
            None => Entry::separator(),
        })
        .collect()
}

impl ShownRow {
    fn of(row: &RowSpec<'_>) -> ShownRow {
        let kind = match &row.kind {
            RowKind::Bool(value) => Kind::Bool(*value),
            RowKind::Choice { value, options, .. } => Kind::Choice { value: (*value).to_owned(), options: owned(options) },
            RowKind::Int { value, range, .. } => Kind::Int { value: *value, range: range.clone() },
            RowKind::Float { value, range, decimals, .. } => Kind::Float { value: *value, range: range.clone(), decimals: *decimals, step: row.step },
            RowKind::Length { value, range, lengths, .. } => Kind::Length { value: *value, range: range.clone(), lengths: *lengths },
            RowKind::Text(text) => Kind::Text { value: (*text).to_owned(), placeholder: row.placeholder.map(str::to_owned) },
            RowKind::CustomRows => Kind::CustomRows,
            // A custom row, and a colour row (Write has none), are the host's to draw.
            _ => Kind::Custom,
        };
        ShownRow {
            key: row.key.to_owned(),
            label: row.label.to_owned(),
            help: row.help.map(str::to_owned),
            enabled: row.enabled,
            pills: row.pills,
            kind,
        }
    }
}

fn shown_page(matcher: &Matcher, listed: &Listed, page: &PageSpec<'_>) -> ShownPage {
    let groups = page
        .groups
        .iter()
        .filter_map(|group| {
            let rows: Vec<ShownRow> = group.rows.iter().filter(|row| row_shown(matcher, listed, row)).map(ShownRow::of).collect();
            (!rows.is_empty()).then(|| ShownGroup { title: group.title.map(str::to_owned), rows })
        })
        .collect();
    ShownPage {
        id: page.id.to_owned(),
        title: page.title.to_owned(),
        custom: page.custom,
        resettable: page.resettable,
        footnote: page.footnote.map(str::to_owned),
        groups,
    }
}

/// The listed pages of `host` under `matcher`, and the part of the page picked (`selected`) that the search keeps, or
/// of the first listed page when the search hides the picked one: the framework's own search rule.
pub(crate) fn snapshot<H: PreferencesModel + ?Sized>(host: &H, matcher: &Matcher, selected: &str) -> Snapshot {
    let pages = host.pages();
    let listed = list_pages(&pages, matcher);
    let list =
        listed.iter().map(|l| PageEntry { id: pages[l.index].id.to_owned(), title: pages[l.index].title.to_owned(), dimmed: l.dimmed }).collect();
    let shown = shown_position(&listed, &pages, selected).map(|at| shown_page(matcher, &listed[at], &pages[listed[at].index]));
    Snapshot { list, shown, searching: !matcher.is_empty() }
}

/// What one run of the page asks of the host.
#[derive(Default, Debug)]
pub(crate) struct Asked {
    /// The values the rows edited, in order.
    pub(crate) edits: Vec<(String, PrefValue)>,
    /// The page whose Reset this page was pressed.
    pub(crate) reset: Option<String>,
}

/// The colours and sizes one pass reads, all theme tokens.
struct Look {
    panel: egui::Color32,
    border: egui::Color32,
    divider: egui::Color32,
    soft: egui::Color32,
    accent_text: egui::Color32,
    normal: egui::Color32,
    muted: egui::Color32,
    faint: egui::Color32,
    hover: egui::Color32,
    focus: egui::Color32,
    focus_width: f32,
    item_height: f32,
    icon: f32,
    item_side: f32,
    item_gap: f32,
    item_radius: f32,
    regular: FontId,
    strong: FontId,
    rtl: bool,
}

impl Look {
    fn of(ui: &Ui) -> Look {
        let env = Env::of(ui);
        let t = &env.tokens;
        let c = &t.color;
        let body = t.typography.get(TypeRole::Body);
        let semibold = FontFamily::Name(craft::ui::fonts::SEMIBOLD.into());
        let strong_family = if ui.ctx().fonts(|f| f.families().contains(&semibold)) { semibold } else { FontFamily::Proportional };
        Look {
            panel: rgba_color(c.surface.panel),
            border: rgba_color(c.line.border),
            divider: rgba_color(c.line.divider),
            soft: rgba_color(c.accent.soft),
            accent_text: rgba_color(c.accent.text),
            normal: rgba_color(c.text.normal),
            muted: rgba_color(c.text.muted),
            faint: rgba_color(c.text.faint),
            hover: rgba_color(c.state.hover),
            focus: rgba_color(c.line.focus),
            focus_width: t.stroke.focus,
            // The File page's rail rows: the line with the segment pad, and its standard icons.
            item_height: (body.line_height + 2.0 * t.space.pad.segment).max(t.size.icon.md + t.space.pad.segment),
            icon: t.size.icon.md,
            item_side: t.space.pad.regular,
            item_gap: t.space.gap.section,
            item_radius: t.shape.radius.control,
            regular: FontId::new(body.size, FontFamily::Proportional),
            strong: FontId::new(body.size, strong_family),
            rtl: crate::i18n::current().rtl(),
        }
    }
}

/// The size a part had in the last pass, so this pass can place it before drawing it.
fn remembered(ui: &Ui, id: Id) -> Option<egui::Vec2> {
    ui.ctx().data(|d| d.get_temp::<egui::Vec2>(id))
}

/// Keeps a part's size for the next pass; a change asks for one more pass so the row settles.
fn remember(ui: &Ui, id: Id, size: egui::Vec2) {
    let before = remembered(ui, id);
    ui.ctx().data_mut(|d| d.insert_temp(id, size));
    if before.is_none_or(|b| (b - size).length() > 0.5) {
        ui.ctx().request_repaint();
    }
}

/// `rect`'s horizontal span mirrored within `within` under a right-to-left interface.
fn mirrored(rect: Rect, within: Rect, rtl: bool) -> Rect {
    if !rtl {
        return rect;
    }
    let left = within.left() + (within.right() - rect.right());
    Rect::from_min_size(pos2(left, rect.top()), rect.size())
}

/// Shows the page over `host` in the room `ui` offers, `state` holding the search and the page picked, and applies
/// what the rows asked for once the page has run for real.
pub(crate) fn show<H: CardsHost + ?Sized>(ui: &mut Ui, state: &mut PreferencesState, host: &mut H) {
    // Coming back to the page starts it with no search, as the framework's page does.
    let pass = ui.ctx().cumulative_pass_nr();
    let seen_id = Id::unique("gs-options-cards-pass");
    let last: Option<u64> = ui.ctx().data(|d| d.get_temp(seen_id));
    ui.ctx().data_mut(|d| d.insert_temp(seen_id, pass));
    if last.is_none_or(|last| last + 1 < pass) {
        state.search.clear();
        state.error = None;
    }
    let mut shown = Stack::new().fill().show(ui, |ui, _| {
        let mut work = state.clone();
        let mut asked = Asked::default();
        body(ui, &mut *host, &mut work, &mut asked);
        (work, asked)
    });
    let _ = shown.settle(|_, (work, asked)| {
        for (key, value) in std::mem::take(&mut asked.edits) {
            host.set(&key, value);
        }
        if let Some(page) = asked.reset.take() {
            host.reset_page(&page);
        }
        *state = std::mem::take(work);
    });
}

/// The column and the shown page, side by side in the room `ui` offers.
fn body<H: CardsHost + ?Sized>(ui: &mut Ui, host: &mut H, state: &mut PreferencesState, asked: &mut Asked) {
    let env = Env::of(ui);
    let words = env.words::<PreferencesWords>();
    let look = Look::of(ui);
    let room = ui.available_rect_before_wrap();
    let room = Rect::from_min_max(room.min, pos2(room.right(), room.bottom().max(room.top() + 200.0)));
    let column_width = COLUMN.min(room.width() * 0.4);
    let column = mirrored(Rect::from_min_size(room.min, vec2(column_width, room.height())), room, look.rtl);
    let content = mirrored(Rect::from_min_max(pos2(room.left() + column_width, room.top()), room.max), room, look.rtl);

    // The column's divider on its inner edge.
    let edge = if look.rtl { column.left() + 0.5 } else { column.right() - 0.5 };
    ui.painter().vline(edge, column.y_range(), Stroke::new(1.0, look.border));

    let matcher = Matcher::new(&env.folder(), state.search.trim());
    let snap = snapshot(&*host, &matcher, &state.selected);

    let pad = env.tokens.space.pad.roomy;
    let mut col = ui.new_child(
        UiBuilder::new()
            .id_salt("gs-options-column")
            .max_rect(column.shrink2(vec2(env.tokens.space.pad.regular, pad)))
            .layout(Layout::top_down(if look.rtl { Align::Max } else { Align::Min })),
    );
    col.spacing_mut().item_spacing.y = env.tokens.space.gap.tight;
    crate::app::fonts::display(&mut col, tl!("Options"));
    col.add_space(env.tokens.space.gap.section);
    TextField::search(words.search_label.clone(), Bind::bound(&mut state.search))
        .keeps_on_escape()
        .placeholder(words.search_placeholder.clone())
        .sizing(Sizing::FillWidth)
        .show(&mut col);
    col.add_space(env.tokens.space.gap.section);
    let list_room = Rect::from_min_max(col.cursor().min, col.max_rect().max);
    let mut list = col.new_child(UiBuilder::new().id_salt("gs-options-pages").max_rect(list_room).layout(Layout::top_down(Align::Min)));
    egui::ScrollArea::vertical().id_salt("gs-options-pages-scroll").auto_shrink([false, false]).show(&mut list, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        let shown_id = snap.shown.as_ref().map(|page| page.id.as_str());
        for entry in &snap.list {
            if page_item(ui, &look, host.page_icon(&entry.id), entry, shown_id == Some(entry.id.as_str())).clicked() {
                state.selected.clone_from(&entry.id);
            }
        }
    });

    let mut right = ui.new_child(UiBuilder::new().id_salt("gs-options-content").max_rect(content).layout(Layout::top_down(Align::Min)));
    egui::ScrollArea::vertical().id_salt("gs-options-content-scroll").auto_shrink([false, false]).show(&mut right, |ui| {
        let across = env.tokens.space.pad.dialog.max(32.0);
        let room = ui.available_width();
        let width = (room - 2.0 * across).clamp(160.0, CONTENT_MOST);
        let left = ui.max_rect().left() + ((room - width) / 2.0).max(0.0);
        let top = ui.cursor().top() + pad;
        let inner = Rect::from_min_max(pos2(left, top), pos2(left + width, f32::INFINITY));
        let mut page_ui = ui.new_child(UiBuilder::new().id_salt("gs-options-page").max_rect(inner).layout(Layout::top_down(Align::Min)));
        match &snap.shown {
            Some(page) => show_page(&mut page_ui, host, page, snap.searching, &look, &words, asked),
            None => {
                Text::new(words.no_matches.clone()).shade(Shade::Muted).show(&mut page_ui);
            }
        }
        let used = page_ui.min_rect();
        ui.advance_cursor_after_rect(Rect::from_min_max(ui.max_rect().min, pos2(ui.max_rect().right(), used.bottom() + pad)));
    });
    ui.advance_cursor_after_rect(room);
}

/// A page in the list: its icon and name, the shown page on the soft accent with its icon in the accent. Returns the
/// item's response.
fn page_item(ui: &mut Ui, look: &Look, icon: &'static str, entry: &PageEntry, selected: bool) -> egui::Response {
    let width = ui.available_width();
    let (_, rect) = ui.allocate_space(vec2(width, look.item_height));
    let response = ui.interact(rect, Id::unique(("gs-options-page", entry.id.as_str())), Sense::click());
    let name = entry.title.clone();
    response.widget_info(|| WidgetInfo::selected(Role::ListItem, true, selected, name.clone()));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter_at(rect.expand(look.focus_width));
    let corners = CornerRadius::same(look.item_radius.round().clamp(0.0, 255.0) as u8);
    if selected {
        painter.rect_filled(rect, corners, look.soft);
    } else if response.hovered() {
        painter.rect_filled(rect, corners, look.hover);
    }
    if response.has_focus() {
        painter.rect_stroke(rect, corners, Stroke::new(look.focus_width, look.focus), StrokeKind::Inside);
    }
    let ink = if selected {
        look.normal
    } else if entry.dimmed {
        look.faint
    } else {
        look.muted
    };
    let icon_ink = if selected { look.accent_text } else { ink };
    let mut at = if look.rtl { rect.right() - look.item_side } else { rect.left() + look.item_side };
    let center = if look.rtl { at - look.icon / 2.0 } else { at + look.icon / 2.0 };
    let icon_rect = Rect::from_center_size(pos2(center, rect.center().y), vec2(look.icon, look.icon));
    let env = Env::of(ui);
    let direction = if look.rtl { craft::i18n::Direction::Rtl } else { craft::i18n::Direction::Ltr };
    let spec = IconSpec::svg(crate::icons::id(icon));
    paint_icon(&painter, &env.tokens, direction, icon_rect, &spec.color(StyleColor(icon_ink)));
    at = if look.rtl { at - look.icon - look.item_gap } else { at + look.icon + look.item_gap };
    let anchor = if look.rtl { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
    let font = if selected { look.strong.clone() } else { look.regular.clone() };
    painter.text(pos2(at, rect.center().y), anchor, &entry.title, font, ink);
    response
}

/// The page's title, its description and Reset this page, then its groups as cards.
fn show_page<H: CardsHost + ?Sized>(
    ui: &mut Ui,
    host: &mut H,
    page: &ShownPage,
    searching: bool,
    look: &Look,
    words: &PreferencesWords,
    asked: &mut Asked,
) {
    let env = Env::of(ui);
    let gap = env.tokens.space.gap.section;
    let width = ui.max_rect().width();
    let top = ui.cursor().top();
    let left = ui.max_rect().left();
    let resettable = page.resettable && !searching && (page.custom || !page.groups.is_empty());

    // Reset this page at the end of the title's line, placed by its size in the last pass.
    let reset_id = Id::unique(("gs-options-reset", page.id.as_str()));
    let reset_size = if resettable { remembered(ui, reset_id).unwrap_or(vec2(120.0, 28.0)) } else { egui::Vec2::ZERO };
    let full = Rect::from_min_max(pos2(left, top), pos2(left + width, top + 10_000.0));
    let title_rect =
        mirrored(Rect::from_min_max(pos2(left, top), pos2(left + (width - reset_size.x - gap).max(80.0), top + 10_000.0)), full, look.rtl);
    let mut head = ui.new_child(UiBuilder::new().id_salt("gs-options-head").max_rect(title_rect).layout(Layout::top_down(if look.rtl {
        Align::Max
    } else {
        Align::Min
    })));
    head.spacing_mut().item_spacing.y = 2.0;
    Text::new(page.title.clone()).role(TypeRole::Heading).show(&mut head);
    if let Some(description) = host.page_description(&page.id) {
        Text::new(description).shade(Shade::Muted).show(&mut head);
    }
    let head_rect = head.min_rect();
    let mut bottom = head_rect.bottom();
    if resettable {
        let room = Rect::from_min_max(pos2(left, top), pos2(left + width, top + 40.0));
        let layout = if look.rtl { Layout::left_to_right(Align::Min) } else { Layout::right_to_left(Align::Min) };
        let mut end = ui.new_child(UiBuilder::new().id_salt("gs-options-reset").max_rect(room).layout(layout));
        let pressed = Button::new(tl!("Reset this page"))
            .variant(Variant::look(Emphasis::Ghost, Tone::Accent))
            .id_salt("reset")
            .automation_key("options.reset")
            .show(&mut end)
            .clicked();
        if pressed {
            asked.reset = Some(page.id.clone());
        }
        let size = end.min_rect().size();
        remember(ui, reset_id, size);
        bottom = bottom.max(end.min_rect().bottom());
    }
    ui.advance_cursor_after_rect(Rect::from_min_max(pos2(left, top), pos2(left + width, bottom)));
    ui.add_space(gap * 1.5);

    // The page's content is one group named by the page, as the framework's page names it.
    if page.custom {
        Stack::new().fill_width().label(page.title.clone()).show(ui, |ui, _| {
            let _ = host.custom_page(ui, &page.id);
        });
        ui.add_space(gap);
    } else if page.groups.is_empty() && !searching {
        Text::new(words.empty_page.clone()).shade(Shade::Muted).show(ui);
    }
    for (at, group) in page.groups.iter().enumerate() {
        if let Some(title) = &group.title {
            ui.add_space(2.0);
            let mut heading = ui.new_child(
                UiBuilder::new()
                    .id_salt(("gs-options-heading", at))
                    .max_rect(Rect::from_min_max(pos2(left + 4.0, ui.cursor().top()), pos2(left + width - 4.0, ui.cursor().top() + 200.0)))
                    .layout(Layout::top_down(if look.rtl { Align::Max } else { Align::Min })),
            );
            Text::new(title.clone()).role(TypeRole::BodyStrong).show(&mut heading);
            let h = heading.min_rect();
            ui.advance_cursor_after_rect(h);
            ui.add_space(6.0);
        }
        card(ui, host, (&page.id, at, group.title.as_deref()), &group.rows, look, asked);
        ui.add_space(gap * 1.4);
    }
    if let Some(note) = &page.footnote {
        Text::new(note.clone()).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
    }
}

/// One group's rows in a rounded card, hairlines between them.
fn card<H: CardsHost + ?Sized>(
    ui: &mut Ui,
    host: &mut H,
    (page, at, heading): (&str, usize, Option<&str>),
    rows: &[ShownRow],
    look: &Look,
    asked: &mut Asked,
) {
    let left = ui.max_rect().left();
    let width = ui.max_rect().width();
    let top = ui.cursor().top();
    // The card is painted under its rows once their height is known.
    let background = ui.painter().add(Shape::Noop);
    let mut y = top;
    let mut lines = Vec::new();
    for (n, row) in rows.iter().enumerate() {
        if n > 0 {
            lines.push(y);
        }
        let inner = Rect::from_min_max(pos2(left + ROW_PAD.x, y + ROW_PAD.y), pos2(left + width - ROW_PAD.x, y + ROW_PAD.y));
        let height = show_row(ui, host, (page, at, heading), row, inner, look, asked);
        y += height + 2.0 * ROW_PAD.y;
    }
    let rect = Rect::from_min_max(pos2(left, top), pos2(left + width, y));
    ui.painter().set(
        background,
        Shape::Rect(egui::epaint::RectShape::new(
            rect,
            CornerRadius::same(CARD_RADIUS),
            look.panel,
            Stroke::new(1.0, look.border),
            StrokeKind::Inside,
        )),
    );
    for line in lines {
        ui.painter().hline((left + 1.0)..=(left + width - 1.0), line, Stroke::new(1.0, look.divider));
    }
    ui.advance_cursor_after_rect(rect);
}

/// Shows `row` with its content starting at `inner`'s top, across `inner`'s width, and returns the height of its
/// content.
fn show_row<H: CardsHost + ?Sized>(
    ui: &mut Ui,
    host: &mut H,
    (page, group, heading): (&str, usize, Option<&str>),
    row: &ShownRow,
    inner: Rect,
    look: &Look,
    asked: &mut Asked,
) -> f32 {
    let key = row.key.as_str();
    let start = if look.rtl { Align::Max } else { Align::Min };
    let label = visible_label(&row.label);
    let tall = inner.top() + 10_000.0;
    let block = match row.kind {
        Kind::CustomRows => {
            // The host draws the rows and their labels; the row's help and enabled state apply to them.
            let mut part = ui.new_child(
                UiBuilder::new()
                    .id_salt(("gs-options-rows", page, group, key))
                    .max_rect(Rect::from_min_max(inner.min, pos2(inner.right(), tall)))
                    .layout(Layout::top_down(start)),
            );
            Stack::new().id_salt(key).enabled(row.enabled).show(&mut part, |ui, _| {
                let _ = host.custom_row(ui, key);
                if let Some(help) = &row.help {
                    Text::new(help.clone()).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
                }
            });
            return part.min_rect().height().max(0.0);
        }
        Kind::Custom => host.custom_look(key) == RowLook::Block,
        _ => false,
    };
    if block {
        let mut part = ui.new_child(
            UiBuilder::new()
                .id_salt(("gs-options-block", page, group, key))
                .max_rect(Rect::from_min_max(inner.min, pos2(inner.right(), tall)))
                .layout(Layout::top_down(start)),
        );
        part.spacing_mut().item_spacing.y = 4.0;
        // A row that only repeats its group's heading shows its help alone.
        if heading.is_some_and(|heading| visible_label(heading) == label) {
            if let Some(help) = &row.help {
                Text::new(help.clone()).role(TypeRole::Caption).shade(Shade::Muted).show(&mut part);
                part.add_space(6.0);
            }
        } else {
            label_lines(&mut part, &label, row.help.as_deref(), row.enabled);
            part.add_space(6.0);
        }
        Stack::new().fill_width().id_salt(key).enabled(row.enabled).show(&mut part, |ui, _| {
            let _ = host.custom_row(ui, key);
        });
        return part.min_rect().height().max(0.0);
    }

    // The label at the start and the control at the end, the shorter one centred on the taller.
    let control_id = Id::unique(("gs-options-control", key));
    let guess = remembered(ui, control_id).unwrap_or(CONTROL_GUESS);
    let most_control = (inner.width() * 0.6).max(120.0);
    let label_width = (inner.width() - guess.x.min(most_control) - ROW_GAP).clamp(inner.width() * 0.35, inner.width() * LABEL_MOST);
    // The label sits lower by half of what the control is taller, so it centres on the control.
    let label_id = Id::unique(("gs-options-label", key));
    let label_guess = remembered(ui, label_id).unwrap_or(guess);
    let drop = ((guess.y - label_guess.y) / 2.0).max(0.0);
    let label_rect = mirrored(Rect::from_min_max(pos2(inner.left(), inner.top() + drop), pos2(inner.left() + label_width, tall)), inner, look.rtl);
    let mut text =
        ui.new_child(UiBuilder::new().id_salt(("gs-options-label", page, group, key)).max_rect(label_rect).layout(Layout::top_down(start)));
    text.spacing_mut().item_spacing.y = 2.0;
    if matches!(row.kind, Kind::Custom) {
        label_lines(&mut text, &label, row.help.as_deref(), row.enabled);
    } else {
        // The control is named by the row's label, so the label is painted, not a second node of the same name.
        painted_label(&mut text, &label, if row.enabled { look.normal } else { look.faint });
        if let Some(help) = &row.help {
            Text::new(help.clone()).role(TypeRole::Caption).shade(Shade::Muted).show(&mut text);
        }
    }
    let text_height = text.min_rect().height().max(0.0);
    remember(ui, label_id, text.min_rect().size());
    let control_top = inner.top() + (text_height.max(guess.y) - guess.y) / 2.0;
    let control_room = Rect::from_min_max(pos2(inner.right() - most_control, control_top), pos2(inner.right(), control_top + 400.0));
    let control_room = mirrored(control_room, inner, look.rtl);
    let layout = if look.rtl { Layout::left_to_right(Align::Min) } else { Layout::right_to_left(Align::Min) };
    let mut end = ui.new_child(UiBuilder::new().id_salt(("gs-options-ctl", page, group, key)).max_rect(control_room).layout(layout));
    if let Some(value) = control(&mut end, host, row) {
        asked.edits.push((row.key.clone(), value));
    }
    let used = end.min_rect().size().max(egui::Vec2::ZERO);
    remember(ui, control_id, used);
    // The text was placed for the control's remembered height; the row takes whichever is taller now.
    (drop + text_height).max(used.y)
}

/// The row's label in body type and its help in a muted caption under it.
fn label_lines(ui: &mut Ui, label: &str, help: Option<&str>, enabled: bool) {
    Text::new(label.to_owned()).shade(if enabled { Shade::Normal } else { Shade::Faint }).show(ui);
    if let Some(help) = help {
        Text::new(help.to_owned()).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
    }
}

/// `label` in body type, wrapped at the room's width, painted with no access node of its own.
fn painted_label(ui: &mut Ui, label: &str, color: egui::Color32) {
    let body = Env::of(ui).tokens.typography.get(TypeRole::Body);
    let font = FontId::new(body.size, FontFamily::Proportional);
    let galley = ui.painter().layout(label.to_owned(), font, color, ui.available_width().max(1.0));
    let (rect, _) = ui.allocate_exact_size(egui::vec2(galley.size().x, galley.size().y.max(body.line_height)), Sense::hover());
    let top = rect.top() + (rect.height() - galley.size().y) / 2.0;
    ui.painter().galley(pos2(rect.left(), top), galley, color);
}

/// A row's label as the card shows it: without the colon a form's field label ends with, which the card's own line
/// makes needless.
pub(crate) fn visible_label(label: &str) -> String {
    let trimmed = label.trim_end();
    trimmed.strip_suffix(':').or_else(|| trimmed.strip_suffix('：')).unwrap_or(trimmed).trim_end().to_owned()
}

/// The row's control; returns the value it edited this pass.
fn control<H: CardsHost + ?Sized>(ui: &mut Ui, host: &mut H, row: &ShownRow) -> Option<PrefValue> {
    // The control keeps the row's own label as its name, as the framework's page names it.
    let label = row.label.clone();
    let enabled = row.enabled;
    match &row.kind {
        Kind::Bool(on) => {
            // The field names the switch without showing its label: the row's own text is the label.
            let mut next = None;
            Field::new(label).id_salt(row.key.as_str()).layout(FieldLayout::Inside).sizing(Sizing::Content).enabled(enabled).show(ui, |ui, _| {
                next = Switch::new(Bind::given(*on)).enabled(enabled).show(ui).events.landed().copied();
            });
            next.map(PrefValue::Bool)
        }
        Kind::Choice { value, options } => {
            let plain = options.iter().all(|option| !option.is_separator());
            let segments = match row.pills {
                Some(want) => want && plain && options.len() >= 2,
                None => plain && (2..=SEGMENTS_MAX).contains(&options.len()),
            };
            let next = if segments {
                Segmented::new(label, Bind::given(value.clone()), options).enabled(enabled).show(ui).value().cloned()
            } else {
                Select::new(label, Bind::given(value.clone()), options).enabled(enabled).show(ui).events.landed().cloned()
            };
            next.map(PrefValue::Choice)
        }
        Kind::Int { value, range } => {
            let field = NumberField::new(label, Bind::given(Some(*value as f64)))
                .range(*range.start() as f64..=*range.end() as f64)
                .step(1.0)
                .commit_decimals(0)
                .enabled(enabled);
            field.show(ui).value().copied().flatten().map(|v| PrefValue::Int(v.round() as i64))
        }
        Kind::Float { value, range, decimals, step } => {
            let decimals = *decimals;
            let step = step.unwrap_or(if decimals == 0 || range.end() - range.start() >= 10.0 { 1.0 } else { 10f64.powi(-i32::from(decimals)) });
            let field = NumberField::new(label, Bind::given(Some(*value)))
                .range(range.clone())
                .step(step)
                .commit_decimals(usize::from(decimals))
                .enabled(enabled);
            field.show(ui).value().copied().flatten().map(PrefValue::Float)
        }
        Kind::Length { value, range, lengths } => {
            let field = NumberField::length(label, Bind::given(Some(*value)), *lengths).range(range.clone()).enabled(enabled);
            field.show(ui).value().copied().flatten().map(PrefValue::Float)
        }
        Kind::Text { value, placeholder } => {
            let mut field = TextField::new(label, Bind::given(value.clone())).enabled(enabled);
            if let Some(placeholder) = placeholder {
                field = field.placeholder(placeholder.clone());
            }
            field.show(ui).events.landed().cloned().map(PrefValue::Text)
        }
        Kind::Custom | Kind::CustomRows => {
            Stack::new().id_salt(row.key.as_str()).enabled(enabled).show(ui, |ui, _| {
                let _ = host.custom_row(ui, &row.key);
            });
            None
        }
    }
}
