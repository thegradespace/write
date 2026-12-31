//! The dialogs' shared look, the one File › Options has: a muted line under the title saying what the dialog is for,
//! tabs as a row of segments (the shown one on the soft accent with an accent edge), settings and lists in rounded
//! cards with hairlines between their rows, forms as a label column beside a control column, search fields with the
//! search glyph, and a shaded footer band with the secondary actions at its start and Cancel and the primary action at
//! its end. Every colour and size is a theme token, so light and dark both follow the theme.
//!
//! The dialog frame is the framework's: these parts only draw inside the body and the footer it gives, and shape the
//! frame through its public builder ([`shape`]).

use craft::ui::contract::{Bind, Props as _, Show as _, Sizing};
use craft::ui::dialog::Dialog;
use craft::ui::runtime::env::{Env, Label};
use craft::ui::style::{TypeRole, rgba_color};
use craft::ui::text::TextField;
use egui::accesskit::Role;
use egui::{
    Align, Color32, CornerRadius, FontFamily, FontId, Id, Layout, Rect, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};

/// A card's corner radius, as the Options page's cards.
const CARD_RADIUS: u8 = 10;
/// The room between a card's edge and its rows' content, across and down.
const ROW_PAD: egui::Vec2 = egui::Vec2::new(14.0, 9.0);
/// A list row's room above and below its text.
const LIST_PAD: f32 = 7.0;
/// The least width of a form's label column, and the share of the card it takes.
const LABEL_LEAST: f32 = 96.0;
const LABEL_SHARE: f32 = 0.34;

/// The colours and fonts one pass reads, all theme tokens.
#[derive(Clone)]
pub(crate) struct Look {
    pub(crate) panel: Color32,
    pub(crate) sunken: Color32,
    pub(crate) border: Color32,
    pub(crate) divider: Color32,
    pub(crate) soft: Color32,
    pub(crate) accent: Color32,
    pub(crate) normal: Color32,
    pub(crate) muted: Color32,
    pub(crate) faint: Color32,
    pub(crate) hover: Color32,
    pub(crate) focus: Color32,
    pub(crate) focus_width: f32,
    pub(crate) control_radius: f32,
    pub(crate) window_radius: f32,
    pub(crate) body: FontId,
    pub(crate) strong: FontId,
    pub(crate) caption: FontId,
    pub(crate) mono: FontId,
    pub(crate) line_height: f32,
    pub(crate) rtl: bool,
}

impl Look {
    pub(crate) fn of(ui: &Ui) -> Look {
        let env = Env::of(ui);
        let t = &env.tokens;
        let c = &t.color;
        let body = t.typography.get(TypeRole::Body);
        let caption = t.typography.get(TypeRole::Caption);
        let semibold = FontFamily::Name(craft::ui::fonts::SEMIBOLD.into());
        let strong_family = if ui.ctx().fonts(|f| f.families().contains(&semibold)) { semibold } else { FontFamily::Proportional };
        Look {
            panel: rgba_color(c.surface.panel),
            sunken: rgba_color(c.surface.sunken),
            border: rgba_color(c.line.border),
            divider: rgba_color(c.line.divider),
            soft: rgba_color(c.accent.soft),
            accent: rgba_color(c.accent.solid),
            normal: rgba_color(c.text.normal),
            muted: rgba_color(c.text.muted),
            faint: rgba_color(c.text.faint),
            hover: rgba_color(c.state.hover),
            focus: rgba_color(c.line.focus),
            focus_width: t.stroke.focus,
            control_radius: t.shape.radius.control,
            window_radius: t.shape.radius.window,
            body: FontId::new(body.size, FontFamily::Proportional),
            strong: FontId::new(body.size, strong_family),
            caption: FontId::new(caption.size, FontFamily::Proportional),
            mono: FontId::new(body.size, FontFamily::Monospace),
            line_height: body.line_height,
            rtl: crate::i18n::current().rtl(),
        }
    }

    fn radius(r: f32) -> CornerRadius {
        CornerRadius::same(r.round().clamp(0.0, 255.0) as u8)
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

/// The widest a dialog's cards, lists and tab row grow: the room a dialog offers its body is the window's, so parts
/// that fill it would stretch the dialog across the window.
const CONTENT_MOST: f32 = 540.0;

/// The width a part that fills its row takes: the room offered, at most [`CONTENT_MOST`].
pub(crate) fn room(ui: &Ui) -> f32 {
    ui.available_width().clamp(1.0, CONTENT_MOST)
}

/// Whether this run of the body only measures it: the framework runs a dialog's body once to size it and again to
/// show it in the same pass, and only the second may make widgets with fixed ids.
fn measuring(ui: &Ui) -> bool {
    craft::ui::runtime::measure::active(ui.ctx())
}

/// A form label as a card row shows it: without the colon a field label ends with, which the row's own column makes
/// needless.
pub(crate) fn visible_label(label: &str) -> String {
    let trimmed = label.trim_end();
    trimmed.strip_suffix(':').or_else(|| trimmed.strip_suffix('：')).unwrap_or(trimmed).trim_end().to_owned()
}

/// The frame settings every dialog takes: no rule under the title, since the purpose line and the first card head the
/// body.
pub(crate) fn shape(dialog: Dialog<'_>) -> Dialog<'_> {
    dialog.title_rule(false)
}

/// The muted line under the title saying what the dialog is for: the body's first line, since the frame has no
/// subtitle of its own.
pub(crate) fn purpose(ui: &mut Ui, text: impl Into<Label>) {
    let look = Look::of(ui);
    let text: Label = text.into();
    let width = room(ui);
    let galley = ui.painter().layout(text.as_str().to_owned(), look.body.clone(), look.muted, width);
    let (rect, response) = ui.allocate_exact_size(vec2(width.min(galley.size().x.max(1.0)), galley.size().y), Sense::hover());
    let name = text.as_str().to_owned();
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, name.clone()));
    let x = if look.rtl { ui.max_rect().right() - galley.size().x } else { rect.left() };
    ui.painter().galley(pos2(x, rect.top()), galley, look.muted);
    ui.add_space(6.0);
}

/// A row of segments over `labels`, `shown` the picked one: the dialog's tabs, or a short choice in a form row. The
/// picked segment sits on the soft accent with an accent edge, the others on the card's fill. Each segment is a tab
/// for assistive tools, named by its label. `fill` stretches the row across the room. Returns the segment picked this
/// pass.
pub(crate) fn segments(ui: &mut Ui, salt: impl std::hash::Hash + std::fmt::Debug, labels: &[Label], shown: usize, fill: bool) -> Option<usize> {
    let look = Look::of(ui);
    let pad = 3.0;
    let height = look.line_height + 12.0;
    let gap = 2.0;
    let widths: Vec<f32> = labels
        .iter()
        .enumerate()
        .map(|(at, label)| {
            let font = if at == shown { look.strong.clone() } else { look.body.clone() };
            ui.painter().layout_no_wrap(label.as_str().to_owned(), font, look.normal).size().x + 28.0
        })
        .collect();
    let natural: f32 = widths.iter().sum::<f32>() + gap * (labels.len().saturating_sub(1)) as f32 + 2.0 * pad;
    let width = if fill { room(ui).max(natural) } else { natural };
    let (outer, _) = ui.allocate_exact_size(vec2(width, height + 2.0 * pad), Sense::hover());
    // A measuring run only takes the size: the real run that follows in the same pass makes the segments.
    if measuring(ui) {
        return None;
    }
    let painter = ui.painter_at(outer.expand(look.focus_width + 1.0));
    painter.rect(outer, Look::radius(look.control_radius + pad), look.panel, Stroke::new(1.0, look.border), StrokeKind::Inside);
    // Under `fill` the room each segment gains is shared out evenly.
    let extra = ((width - natural) / labels.len().max(1) as f32).max(0.0);
    let mut x = outer.left() + pad;
    let mut picked = None;
    let base = Id::unique(("gs-segments", format!("{salt:?}")));
    for (at, label) in labels.iter().enumerate() {
        let w = widths[at] + extra;
        let rect = mirrored(Rect::from_min_size(pos2(x, outer.top() + pad), vec2(w, height)), outer, look.rtl);
        x += w + gap;
        let response = ui.interact(rect, base.with(at), Sense::click());
        let name = label.as_str().to_owned();
        let selected = at == shown;
        response.widget_info(|| WidgetInfo::selected(Role::Tab, true, selected, name.clone()));
        let corners = Look::radius(look.control_radius);
        if selected {
            painter.rect(rect, corners, look.soft, Stroke::new(1.0, look.accent), StrokeKind::Inside);
        } else if response.hovered() {
            painter.rect_filled(rect, corners, look.hover);
        }
        if response.has_focus() {
            painter.rect_stroke(rect.expand(1.0), corners, Stroke::new(look.focus_width, look.focus), StrokeKind::Outside);
        }
        let (font, ink) = if selected { (look.strong.clone(), look.normal) } else { (look.body.clone(), look.muted) };
        painter.text(rect.center(), egui::Align2::CENTER_CENTER, label.as_str(), font, ink);
        if response.clicked() && !selected {
            picked = Some(at);
        }
    }
    picked
}

/// The dialog's tabs as a row of segments across the body, then the room before the shown page.
pub(crate) fn tabs(ui: &mut Ui, labels: &[Label], shown: &mut usize) -> bool {
    let picked = segments(ui, "tabs", labels, *shown, true);
    ui.add_space(10.0);
    if let Some(at) = picked {
        *shown = at;
        return true;
    }
    false
}

/// A search field with the search glyph and a faint placeholder, across the room.
pub(crate) fn search(ui: &mut Ui, label: impl Into<Label>, placeholder: impl Into<Label>, text: &mut String) -> bool {
    let before = text.clone();
    TextField::search(label, Bind::bound(text)).keeps_on_escape().placeholder(placeholder).sizing(Sizing::FillWidth).show(ui);
    *text != before
}

/// A rounded card whose rows [`Card::row`] adds, hairlines between them.
pub(crate) struct Card<'u> {
    ui: &'u mut Ui,
    look: Look,
    background: egui::layers::ShapeIdx,
    left: f32,
    width: f32,
    top: f32,
    y: f32,
    lines: Vec<f32>,
    rows: usize,
    salt: Id,
}

impl Card<'_> {
    /// One row: `add` draws in the room inside the card's padding.
    pub(crate) fn row<R>(&mut self, add: impl FnOnce(&mut Ui) -> R) -> R {
        self.row_padded(ROW_PAD, add)
    }

    fn row_padded<R>(&mut self, pad: egui::Vec2, add: impl FnOnce(&mut Ui) -> R) -> R {
        if self.rows > 0 {
            self.lines.push(self.y);
        }
        let inner = Rect::from_min_max(pos2(self.left + pad.x, self.y + pad.y), pos2(self.left + self.width - pad.x, self.y + pad.y + 10_000.0));
        let mut child = self.ui.new_child(
            UiBuilder::new().id_salt(self.salt.with(("row", self.rows))).max_rect(inner).layout(Layout::top_down(if self.look.rtl {
                Align::Max
            } else {
                Align::Min
            })),
        );
        let out = add(&mut child);
        let height = child.min_rect().height().max(0.0);
        self.y += height + 2.0 * pad.y;
        self.rows += 1;
        out
    }

    /// A form row: `label` in the label column, the control `add` draws in the control column. The control gets the
    /// label to name itself by, so the painted label adds no second node.
    pub(crate) fn field<R>(&mut self, label: impl Into<Label>, add: impl FnOnce(Label, &mut Ui) -> R) -> R {
        let label: Label = label.into();
        let look = self.look.clone();
        let salt = self.salt.with(("field", self.rows));
        self.row(|ui| {
            let room = ui.max_rect();
            let label_width = (room.width() * LABEL_SHARE).max(LABEL_LEAST).min(room.width() * 0.5);
            // The control's height from the last pass centres the label on it.
            let height_id = salt.with("height");
            let control_height: f32 = ui.ctx().data(|d| d.get_temp(height_id)).unwrap_or(look.line_height + 8.0);
            let label_rect = mirrored(Rect::from_min_size(room.min, vec2(label_width - 8.0, control_height.max(look.line_height))), room, look.rtl);
            let shown = visible_label(label.as_str());
            let galley = ui.painter().layout(shown, look.body.clone(), look.normal, label_rect.width().max(1.0));
            let top = label_rect.top() + ((label_rect.height() - galley.size().y) / 2.0).max(0.0);
            let x = if look.rtl { label_rect.right() - galley.size().x } else { label_rect.left() };
            let label_height = galley.size().y;
            ui.painter().galley(pos2(x, top), galley, look.normal);
            let control_room =
                mirrored(Rect::from_min_max(pos2(room.left() + label_width, room.top()), pos2(room.right(), room.top() + 10_000.0)), room, look.rtl);
            let mut control =
                ui.new_child(UiBuilder::new().id_salt(salt.with("control")).max_rect(control_room).layout(Layout::top_down(if look.rtl {
                    Align::Max
                } else {
                    Align::Min
                })));
            let out = add(label.clone(), &mut control);
            let used = control.min_rect().height().max(0.0);
            if (used - control_height).abs() > 0.5 {
                ui.ctx().data_mut(|d| d.insert_temp(height_id, used));
                ui.ctx().request_repaint();
            }
            ui.advance_cursor_after_rect(Rect::from_min_size(room.min, vec2(room.width(), used.max(label_height))));
            out
        })
    }

    fn finish(self) {
        let rect = Rect::from_min_max(pos2(self.left, self.top), pos2(self.left + self.width, self.y.max(self.top + 1.0)));
        self.ui.painter().set(
            self.background,
            Shape::Rect(egui::epaint::RectShape::new(
                rect,
                CornerRadius::same(CARD_RADIUS),
                self.look.panel,
                Stroke::new(1.0, self.look.border),
                StrokeKind::Inside,
            )),
        );
        for line in &self.lines {
            self.ui.painter().hline((self.left + 1.0)..=(self.left + self.width - 1.0), *line, Stroke::new(1.0, self.look.divider));
        }
        self.ui.advance_cursor_after_rect(rect);
    }
}

/// A rounded card across the room, its rows added by `add`; then the room before the next part.
pub(crate) fn card<R>(ui: &mut Ui, salt: impl std::hash::Hash + std::fmt::Debug, add: impl FnOnce(&mut Card<'_>) -> R) -> R {
    let look = Look::of(ui);
    let left = ui.max_rect().left();
    let width = room(ui);
    let top = ui.cursor().top();
    let background = ui.painter().add(Shape::Noop);
    let salt = ui.scope_id().with(("gs-card", salt));
    let mut card = Card { ui, look, background, left, width, top, y: top, lines: Vec::new(), rows: 0, salt };
    let out = add(&mut card);
    card.finish();
    out
}

/// The space between two cards, or a card and the line after it.
pub(crate) fn gap(ui: &mut Ui) {
    ui.add_space(10.0);
}

/// One row of a [`list`]: its key and the text of its columns.
pub(crate) struct ListRow<'a> {
    pub(crate) key: &'a str,
    pub(crate) cells: Vec<&'a str>,
}

/// How a [`list`] shows.
pub(crate) struct ListLook<'a> {
    /// The column headings, and the share of the width each column takes.
    pub(crate) columns: &'a [(&'a str, f32)],
    /// A table of names and the symbols they give: the first column in the monospace face (names typed as they are,
    /// such as `\alpha`) and the rest in the [`MATH`](crate::app::fonts::MATH) family, so a symbol a text face also has (Inter's ϝ looks like
    /// an F) draws in its mathematical form.
    pub(crate) symbols: bool,
    /// The most rows shown before the list scrolls.
    pub(crate) max_rows: usize,
    /// Rows can be picked.
    pub(crate) selectable: bool,
    /// The text when there are no rows.
    pub(crate) empty: &'a str,
}

/// A list in a card: a muted header row, then a row per entry with hairlines between them, the `selected` row on the
/// soft accent. Each row is a list item named by its cells. Returns the key of the row picked this pass.
pub(crate) fn list(
    ui: &mut Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    how: &ListLook<'_>,
    rows: &[ListRow<'_>],
    selected: Option<&str>,
) -> Option<String> {
    let look = Look::of(ui);
    let row_height = look.line_height + 2.0 * LIST_PAD;
    let left = ui.max_rect().left();
    let width = room(ui);
    let top = ui.cursor().top();
    let base = Id::unique(("gs-list", format!("{salt:?}")));
    let background = ui.painter().add(Shape::Noop);
    let column_x = |at: usize| -> (f32, f32) {
        let start: f32 = how.columns[..at].iter().map(|(_, s)| s).sum();
        let x0 = left + ROW_PAD.x + start * (width - 2.0 * ROW_PAD.x);
        let x1 = left + ROW_PAD.x + (start + how.columns[at].1) * (width - 2.0 * ROW_PAD.x);
        (x0, x1)
    };
    let within = Rect::from_min_size(pos2(left, top), vec2(width, 1.0));
    // The header.
    let header = Rect::from_min_size(pos2(left, top), vec2(width, look.line_height + 2.0 * LIST_PAD - 2.0));
    for (at, (title, _)) in how.columns.iter().enumerate() {
        let (x0, x1) = column_x(at);
        let cell = mirrored(Rect::from_x_y_ranges(x0..=x1, header.y_range()), within, look.rtl);
        let anchor = if look.rtl { egui::Align2::RIGHT_CENTER } else { egui::Align2::LEFT_CENTER };
        let x = if look.rtl { cell.right() } else { cell.left() };
        ui.painter().text(pos2(x, cell.center().y), anchor, *title, look.caption.clone(), look.muted);
    }
    ui.advance_cursor_after_rect(header);
    let mut picked = None;
    let header_line = header.bottom();
    let shown_rows = rows.len().clamp(1, how.max_rows.max(1));
    let body_height = shown_rows as f32 * row_height;
    let body_top = header.bottom();
    // A measuring run only takes the size: the scroll area and the rows' ids belong to the real run.
    if measuring(ui) {
        ui.advance_cursor_after_rect(Rect::from_min_size(pos2(left, top), vec2(width, body_top - top + body_height)));
        return None;
    }
    let mut body = ui.new_child(
        UiBuilder::new()
            .id_salt(base.with("body"))
            .max_rect(Rect::from_min_size(pos2(left, body_top), vec2(width, body_height)))
            .layout(Layout::top_down(Align::Min)),
    );
    egui::ScrollArea::vertical().id_salt(base.with("scroll")).max_height(body_height).auto_shrink([false, true]).show(&mut body, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if rows.is_empty() {
            let (rect, _) = ui.allocate_exact_size(vec2(width, row_height), Sense::hover());
            let x = if look.rtl { rect.right() - ROW_PAD.x } else { rect.left() + ROW_PAD.x };
            let anchor = if look.rtl { egui::Align2::RIGHT_CENTER } else { egui::Align2::LEFT_CENTER };
            ui.painter().text(pos2(x, rect.center().y), anchor, how.empty, look.body.clone(), look.faint);
            return;
        }
        let corners = CornerRadius { nw: 0, ne: 0, sw: 0, se: 0 };
        for (n, row) in rows.iter().enumerate() {
            let (rect, _) = ui.allocate_exact_size(vec2(width, row_height), Sense::hover());
            let sense = if how.selectable { Sense::click() } else { Sense::hover() };
            let response = ui.interact(rect, base.with(("row", row.key)), sense);
            let is_selected = selected == Some(row.key);
            let name = row.cells.join(" ");
            response.widget_info(|| WidgetInfo::selected(Role::ListItem, how.selectable, is_selected, name.clone()));
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let fill_rect = rect.shrink2(vec2(1.0, 0.0));
            if is_selected {
                ui.painter().rect_filled(fill_rect, corners, look.soft);
            } else if how.selectable && response.hovered() {
                ui.painter().rect_filled(fill_rect, corners, look.hover);
            }
            if response.has_focus() {
                ui.painter().rect_stroke(
                    rect.shrink(1.0),
                    Look::radius(look.control_radius),
                    Stroke::new(look.focus_width, look.focus),
                    StrokeKind::Inside,
                );
            }
            if n > 0 {
                ui.painter().hline((left + 1.0)..=(left + width - 1.0), rect.top(), Stroke::new(1.0, look.divider));
            }
            for (at, text) in row.cells.iter().enumerate().take(how.columns.len()) {
                let (x0, x1) = column_x(at);
                let cell = mirrored(Rect::from_x_y_ranges(x0..=x1, rect.y_range()), within, look.rtl);
                let font = match (at, how.symbols) {
                    (0, true) => look.mono.clone(),
                    (_, true) => FontId::new(look.body.size, FontFamily::Name(crate::app::fonts::MATH.into())),
                    _ => look.body.clone(),
                };
                let galley = ui.painter().layout_no_wrap((*text).to_owned(), font, look.normal);
                let x = if look.rtl { cell.right() - galley.size().x } else { cell.left() };
                let painter = ui.painter_at(cell.intersect(ui.clip_rect()));
                painter.galley(pos2(x, cell.center().y - galley.size().y / 2.0), galley, look.normal);
            }
            if response.clicked() {
                picked = Some(row.key.to_owned());
            }
        }
    });
    let used = body.min_rect().height().max(row_height);
    let rect = Rect::from_min_max(pos2(left, top), pos2(left + width, body_top + used));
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
    ui.painter().hline((left + 1.0)..=(left + width - 1.0), header_line, Stroke::new(1.0, look.divider));
    ui.advance_cursor_after_rect(rect);
    picked
}

/// Where the footer stood in the last pass, by dialog: the band behind it is painted from the body, under everything
/// the dialog draws after it.
fn footer_key(dialog: Id) -> Id {
    dialog.with("gs-footer-top")
}

/// Notes the top of the footer `ui` draws in, for [`footer_band`]. Call it from the dialog's footer content.
pub(crate) fn note_footer(ui: &Ui) {
    let ctx = ui.ctx();
    if measuring(ui) {
        return;
    }
    let Some(dialog) = craft::ui::runtime::overlay::drawing_parent(ctx) else { return };
    let top = ui.max_rect().top();
    let key = footer_key(dialog);
    let before: Option<f32> = ctx.data(|d| d.get_temp(key));
    ctx.data_mut(|d| d.insert_temp(key, top));
    if before.is_none_or(|b| (b - top).abs() > 0.5) {
        ctx.request_repaint();
    }
}

/// Shades the footer band of the dialog whose body `ui` draws in: from a little above the footer's content to the
/// dialog's bottom edge, a hairline at its top. Call it first in the body, so the band lies under the footer's
/// buttons and nothing in the body reaches it.
pub(crate) fn footer_band(ui: &Ui) {
    let ctx = ui.ctx();
    if craft::ui::runtime::measure::active(ctx) {
        return;
    }
    let Some(dialog) = craft::ui::runtime::overlay::drawing_parent(ctx) else { return };
    let Some(entry) = craft::ui::runtime::overlay::entry(ctx, dialog) else { return };
    let Some(top) = ctx.data(|d| d.get_temp::<f32>(footer_key(dialog))) else { return };
    let look = Look::of(ui);
    let frame = entry.rect;
    let pad = Env::of(ui).tokens.space.pad.dialog;
    let band_top = (top - pad * 0.75).max(frame.top());
    if band_top >= frame.bottom() - 4.0 {
        return;
    }
    // The overlay's rect can be wider than the frame drawn (Customise Ribbon), so the band ends with the body's room.
    let right = frame.right().min(ui.max_rect().right() + pad);
    let band = Rect::from_min_max(pos2(frame.left() + 1.0, band_top), pos2(right - 1.0, frame.bottom() - 1.0));
    let r = (look.window_radius - 1.0).round().clamp(0.0, 255.0) as u8;
    let painter = ui.ctx().layer_painter(ui.layer_id()).with_clip_rect(frame);
    painter.rect_filled(band, CornerRadius { nw: 0, ne: 0, sw: r, se: r }, look.sunken);
    painter.hline(band.x_range(), band.top(), Stroke::new(1.0, look.divider));
}
