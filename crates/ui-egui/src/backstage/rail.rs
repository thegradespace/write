//! The File page's side menu, a quiet rail: one step darker than the page, a divider on its inner edge, and the page
//! shown marked by a panel-coloured row with an accent bar at its reading start. The rows are drawn here rather than as
//! framework side-menu buttons, whose look fills the rail with the accent colour and dims disabled rows by alpha
//! (about 2.6:1 on the dark accent); here every colour is a theme token and every text holds 4.5:1 on the rail.

use craft::theme::{ColorTokens, Rgba};
use craft::ui::primitives::{IconSpec, paint_icon};
use craft::ui::runtime::env::Env;
use craft::ui::style::{StyleColor, TypeRole, rgba_color};
use egui::accesskit::Role;
use egui::{Align2, Color32, CornerRadius, FontFamily, FontId, Id, Rect, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2};

use super::{MenuChoice, PAGES, works_without_document};

/// The rail's colours, all theme tokens: the rail's fill and its divider, the ink of a page row, of a page row that
/// needs a document while none is open, of the group heading, and the shown page's fill, ink and bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RailInk {
    /// The rail: one step from the page's background (the canvas tone).
    pub(crate) fill: Rgba,
    /// The line between the rail and the page.
    pub(crate) divider: Rgba,
    /// A page row's name and icon.
    pub(crate) item: Rgba,
    /// A row that cannot be used yet: the faint text, which still holds the text minimum on the rail.
    pub(crate) unavailable: Rgba,
    /// The "This document" heading.
    pub(crate) heading: Rgba,
    /// A row under the pointer.
    pub(crate) hover: Rgba,
    /// The shown page's row.
    pub(crate) selected_fill: Rgba,
    /// The shown page's name.
    pub(crate) selected_text: Rgba,
    /// The bar at the shown page's reading start.
    pub(crate) bar: Rgba,
    /// The keyboard focus ring.
    pub(crate) focus: Rgba,
}

impl RailInk {
    /// The rail's colours in `c`.
    pub(crate) fn of(c: &ColorTokens) -> RailInk {
        RailInk {
            fill: c.surface.canvas,
            divider: c.line.border,
            item: c.text.muted,
            unavailable: c.text.faint,
            heading: c.text.faint,
            hover: c.state.hover,
            selected_fill: c.surface.panel,
            selected_text: c.text.normal,
            bar: c.accent.solid,
            focus: c.line.focus,
        }
    }
}

/// One row of the rail.
struct RowSpec<'a> {
    id: Id,
    text: &'a str,
    icon: Option<IconSpec<'static>>,
    selected: bool,
    enabled: bool,
}

/// What every row of one pass reads: the colours, the sizes and the fonts.
struct Look {
    ink: RailInk,
    height: f32,
    side: f32,
    icon: f32,
    gap: f32,
    bar: f32,
    radius: f32,
    focus: f32,
    regular: FontId,
    strong: FontId,
    caption: FontId,
    rtl: bool,
}

impl Look {
    fn of(ui: &Ui) -> Look {
        let env = Env::of(ui);
        let t = &env.tokens;
        let body = t.typography.get(TypeRole::BodyLarge);
        let caption = t.typography.get(TypeRole::Caption);
        // The semibold face when the font stack has one (weight 600 for the page shown), else the regular face.
        let semibold = FontFamily::Name(craft::ui::fonts::SEMIBOLD.into());
        let strong_family = if ui.ctx().fonts(|f| f.families().contains(&semibold)) { semibold } else { FontFamily::Proportional };
        Look {
            ink: RailInk::of(&t.color),
            // Production's 38 pt rows: the line and the segment pad above and below it.
            height: body.line_height + 2.0 * t.space.pad.segment,
            side: t.space.pad.roomy,
            icon: t.size.icon.md,
            gap: t.space.gap.section,
            bar: t.stroke.heavy,
            radius: t.shape.radius.control,
            focus: t.stroke.focus,
            regular: FontId::new(body.size, FontFamily::Proportional),
            strong: FontId::new(body.size, strong_family),
            caption: FontId::new(caption.size, FontFamily::Proportional),
            rtl: crate::i18n::current().rtl(),
        }
    }
}

/// A rail row: the shown page in the panel colour with its bar, others in the muted ink, a row that needs a document
/// in the faint ink with no hover, no focus stop and the disabled state for assistive technology. Returns the row's
/// response; only an enabled row is clicked.
fn row(ui: &mut Ui, look: &Look, spec: &RowSpec<'_>) -> Response {
    let width = ui.available_width();
    let (_, rect) = ui.allocate_space(vec2(width, look.height));
    let sense = if spec.enabled { Sense::click() } else { Sense::hover() };
    let response = ui.interact(rect, spec.id, sense);
    let (text, enabled, selected) = (spec.text.to_owned(), spec.enabled, spec.selected);
    response.widget_info(|| WidgetInfo::selected(Role::Button, enabled, selected, text.clone()));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let ink = &look.ink;
    let painter = ui.painter_at(rect.expand(look.focus));
    let corners = CornerRadius::same(look.radius.round().clamp(0.0, 255.0) as u8);
    if spec.selected {
        painter.rect_filled(rect, corners, rgba_color(ink.selected_fill));
        // The accent bar at the reading start, the full height of the row.
        let bar = if look.rtl {
            Rect::from_min_max(pos2(rect.right() - look.bar, rect.top()), rect.right_bottom())
        } else {
            Rect::from_min_max(rect.left_top(), pos2(rect.left() + look.bar, rect.bottom()))
        };
        painter.rect_filled(bar, CornerRadius::same(1), rgba_color(ink.bar));
    } else if spec.enabled && response.hovered() {
        painter.rect_filled(rect, corners, rgba_color(ink.hover));
    }
    if response.has_focus() {
        painter.rect_stroke(rect, corners, Stroke::new(look.focus, rgba_color(ink.focus)), StrokeKind::Inside);
    }
    let color: Color32 = rgba_color(if spec.selected {
        ink.selected_text
    } else if spec.enabled {
        ink.item
    } else {
        ink.unavailable
    });
    let font = if spec.selected { look.strong.clone() } else { look.regular.clone() };
    let direction = if look.rtl { craft::i18n::Direction::Rtl } else { craft::i18n::Direction::Ltr };
    let mut at = if look.rtl { rect.right() - look.side } else { rect.left() + look.side };
    if let Some(icon) = &spec.icon {
        let side = look.icon;
        let center = if look.rtl { at - side / 2.0 } else { at + side / 2.0 };
        let icon_rect = Rect::from_center_size(pos2(center, rect.center().y), vec2(side, side));
        let env = Env::of(ui);
        paint_icon(&painter, &env.tokens, direction, icon_rect, &icon.clone().color(StyleColor(color)));
    }
    // A row with no icon keeps the icon's room, so every name starts in one column.
    at = if look.rtl { at - look.icon - look.gap } else { at + look.icon + look.gap };
    let anchor = if look.rtl { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
    painter.text(pos2(at, rect.center().y), anchor, spec.text, font, color);
    response
}

/// The small capitals heading over a group of rows.
fn group_heading(ui: &mut Ui, look: &Look, text: &str) {
    let width = ui.available_width();
    let (id, rect) = ui.allocate_space(vec2(width, look.height * 0.8));
    let response = ui.interact(rect, id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    let x = if look.rtl { rect.right() - look.side } else { rect.left() + look.side };
    let anchor = if look.rtl { Align2::RIGHT_BOTTOM } else { Align2::LEFT_BOTTOM };
    ui.painter_at(rect).text(
        pos2(x, rect.bottom() - look.height * 0.15),
        anchor,
        text.to_uppercase(),
        look.caption.clone(),
        rgba_color(look.ink.heading),
    );
}

/// What the rail shows this pass.
pub(super) struct RailFacts<'a> {
    /// The window's move band over the top of the rail.
    pub(super) band: f32,
    /// The page shown.
    pub(super) current: &'a str,
    pub(super) has_document: bool,
    pub(super) show_discord: bool,
}

/// Paints the rail in `rect` of `ui` and reports the rows chosen in `choice`. Back to document leads (with a document
/// open), then Home, New and Open, the "This document" group, and Options, the community link and Help at the foot.
pub(super) fn show(ui: &mut Ui, rect: Rect, facts: &RailFacts<'_>, choice: &MenuChoice) {
    let look = Look::of(ui);
    let env = Env::of(ui);
    let t = &env.tokens;
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, rgba_color(look.ink.fill));
    let edge = if look.rtl { rect.left() + 0.5 } else { rect.right() - 0.5 };
    painter.vline(edge, rect.y_range(), Stroke::new(t.stroke.thin, rgba_color(look.ink.divider)));
    let inner = rect.shrink2(vec2(t.space.gap.tight, t.space.pad.regular));
    let top = inner.top() + facts.band;
    let gap = t.space.gap.tight;
    let footer_rows = 2.0 + f32::from(facts.show_discord);
    let footer_height = footer_rows * look.height + (footer_rows - 1.0) * gap;
    let footer = Rect::from_min_max(pos2(inner.left(), (inner.bottom() - footer_height).max(top)), inner.right_bottom());
    let pages = Rect::from_min_max(pos2(inner.left(), top), pos2(inner.right(), (footer.top() - gap).max(top)));
    let unavailable = tl!("Open or create a document to use this.");

    let mut body = ui.new_child(UiBuilder::new().max_rect(pages).id_salt("backstage-rail-pages"));
    body.spacing_mut().item_spacing.y = gap;
    egui::ScrollArea::vertical().id_salt("backstage-rail-scroll").auto_shrink([false, false]).show(&mut body, |ui| {
        ui.spacing_mut().item_spacing.y = gap;
        if facts.has_document {
            let back = RowSpec {
                id: Id::unique("backstage-back"),
                text: tl!("Back to document"),
                icon: Some(IconSpec::svg(craft::behavior::IconId::new("chevronLeft"))),
                selected: false,
                enabled: true,
            };
            if row(ui, &look, &back).clicked() {
                choice.back.set(true);
            }
        }
        let mut headed = false;
        for (id, name, icon) in PAGES {
            if id == "options" {
                continue;
            }
            if !headed && !works_without_document(id) {
                group_heading(ui, &look, tl!("This document"));
                headed = true;
            }
            let enabled = facts.has_document || works_without_document(id);
            let spec = RowSpec {
                id: Id::unique(("backstage-page", id)),
                text: tl!(name),
                icon: Some(crate::icons::spec(icon)),
                selected: facts.current == id,
                enabled,
            };
            let response = row(ui, &look, &spec);
            if !enabled {
                // Not colour alone: the row says why it cannot be used.
                let _ = response.on_hover_text(unavailable);
            } else if response.clicked() {
                *choice.page.borrow_mut() = Some(id);
            }
        }
    });

    let mut foot = ui.new_child(UiBuilder::new().max_rect(footer).id_salt("backstage-rail-foot"));
    foot.spacing_mut().item_spacing.y = gap;
    let options = RowSpec {
        id: Id::unique(("backstage-page", "options")),
        text: tl!("Options"),
        icon: Some(crate::icons::spec("options")),
        selected: facts.current == "options",
        enabled: true,
    };
    if row(&mut foot, &look, &options).clicked() {
        *choice.page.borrow_mut() = Some("options");
    }
    if facts.show_discord {
        let spec = RowSpec { id: Id::unique("backstage-discord"), text: tl!("Discord community"), icon: None, selected: false, enabled: true };
        if row(&mut foot, &look, &spec).clicked() {
            choice.discord.set(true);
        }
    }
    let help = RowSpec {
        id: Id::unique(("backstage-page", "help")),
        text: tl!("Help and privacy"),
        icon: Some(crate::icons::spec("help")),
        selected: facts.current == "help",
        enabled: true,
    };
    if row(&mut foot, &look, &help).clicked() {
        *choice.page.borrow_mut() = Some("help");
    }
}
