//! The open document's file: watching it each frame ([`wordcraft_engine::file_guard`] holds it
//! so it can't be deleted or moved while open), and the bar under the ribbon that says what has
//! happened to it: it was deleted or moved, another program changed it, or it can't be written
//! to. Save asks about the last two if the person hasn't chosen by then ([`crate::dialogs::file_state`]).

use craft::theme::Variant;
use craft::ui::buttons::Button;
use craft::ui::contract::{BodyCx, Props as _, Show as _, clicked};
use craft::ui::primitives::paint_icon;
use craft::ui::runtime::env::Env;
use craft::ui::style::{StyleColor, TypeRole, rgba_color};
use egui::accesskit::Role;
use egui::text::{LayoutJob, TextFormat};
use egui::{Align, CornerRadius, FontFamily, FontId, Layout, Rect, Sense, Stroke, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use serde_json::json;

use crate::WordApp;

/// What is wrong with the shown document's file, the most pressing first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileState {
    /// It was deleted or moved while it was open.
    Missing,
    /// The document was brought back after a crash, and isn't saved yet.
    Recovered,
    /// Another program wrote it since it was opened or saved here.
    Changed,
    /// It can't be written to, or was opened read-only.
    ReadOnly,
    /// Something was added that its format can't keep ([`crate::format_watch`]).
    Format,
}

pub(crate) fn state(app: &WordApp) -> Option<FileState> {
    let s = &app.session;
    if s.file_missing() {
        Some(FileState::Missing)
    } else if s.recovered().is_some() {
        Some(FileState::Recovered)
    } else if s.file_changed() {
        Some(FileState::Changed)
    } else if s.file_read_only() || s.file_protected() {
        Some(FileState::ReadOnly)
    } else if !crate::format_watch::added(app).is_empty() {
        Some(FileState::Format)
    } else {
        None
    }
}

/// The local time the document's file was last written, as `14:32`; with its date when that
/// isn't today.
pub(crate) fn changed_at(app: &WordApp) -> Option<String> {
    Some(clock(chrono::DateTime::from(app.session.file_modified()?)))
}

/// `at` as a person reads it: `14:32`, with its date when that isn't today.
fn clock(at: chrono::DateTime<chrono::Local>) -> String {
    let today = at.date_naive() == chrono::Local::now().date_naive();
    at.format(if today { "%H:%M" } else { "%d/%m/%Y, %H:%M" }).to_string()
}

/// When a kept copy was made (`saved_at`, as the engine records it), in local time.
pub(crate) fn kept_at(saved_at: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(saved_at).map_or_else(|_| saved_at.to_string(), |at| clock(at.with_timezone(&chrono::Local)))
}

/// The bar's title and what it adds.
fn words(app: &WordApp, state: FileState) -> (Option<String>, String) {
    match state {
        FileState::Missing => (None, tl!("This document's file was deleted or moved. Save it again?").to_string()),
        FileState::Changed => {
            let title = match changed_at(app) {
                Some(time) => crate::i18n::fmt(tl!("This file changed at {time}."), &[("time", &time)]),
                None => tl!("This file changed.").to_string(),
            };
            let kept = if app.session.dirty {
                tl!("Another person or app saved it. Your changes are still here.")
            } else {
                tl!("Another person or app saved it.")
            };
            (Some(title), kept.to_string())
        }
        FileState::Recovered => {
            let time = app.session.recovered().map(|kept| kept_at(&kept.saved_at)).unwrap_or_default();
            let text = if app.session.path.is_none() {
                tl!("Write closed before you saved this. It is open again as it was at {time}.")
            } else if app.session.file_changed() {
                tl!("Write closed before you saved. Your changes from {time} are open now. Someone has since changed the saved file.")
            } else {
                tl!("Write closed before you saved. Your changes from {time} are open now, and your saved file hasn't changed.")
            };
            (Some(tl!("We kept your work.").to_string()), crate::i18n::fmt(text, &[("time", &time)]))
        }
        FileState::Format => {
            let format = app.session.path.as_deref().map(crate::format_watch::format);
            let things = crate::format_watch::names(crate::format_watch::added(app)).join(", ");
            (
                format.map(|(title, _, _)| title.to_string()),
                crate::i18n::fmt(tl!("It can't keep what you added: {things}. A Word file can."), &[("things", &things)]),
            )
        }
        FileState::ReadOnly => {
            (Some(tl!("This file is read-only.").to_string()), tl!("You can edit here, then save your changes as a copy.").to_string())
        }
    }
}

/// Per frame: follows documents opened, closed and saved, looks at their files once a second,
/// and says so through the live region when something happens to the shown document's file.
pub(crate) fn tick(app: &mut WordApp, ctx: &egui::Context) {
    let before = (app.session.document_id(), state(app));
    app.session.file_guard_tick();
    crate::format_watch::tick(app, ctx);
    let now = state(app);
    if let Some(state) = now
        && before != (app.session.document_id(), now)
    {
        let (title, text) = words(app, state);
        crate::announce::say(app, title.map_or_else(|| text.clone(), |title| format!("{title} {text}")));
    }
    if let Some(wait) = app.session.file_guard_wait() {
        // Waking redraws every window, which is dear when the processor does the drawing.
        let wait = if app.software_drawing { wait.max(std::time::Duration::from_secs(5)) } else { wait };
        ctx.request_repaint_after(wait);
    }
}

/// Whether the bar shows.
pub(crate) fn bar_offer(app: &mut WordApp) -> bool {
    state(app).is_some()
}

/// The bar, with what can be done about it.
pub(crate) fn bar(ui: &mut Ui, _cx: &mut BodyCx<'_>, app: &mut WordApp) {
    let Some(state) = state(app) else { return };
    let (title, message) = words(app, state);
    let actions: &[&str] = match state {
        FileState::Missing => &[tl!("Save As…"), tl!("Save")],
        FileState::Recovered if app.session.path.is_some() => &[tl!("Go back to the saved file"), tl!("Save these changes")],
        FileState::Recovered => &[tl!("Save As…")],
        FileState::Changed if app.session.dirty => &[tl!("Open their version"), tl!("Keep both")],
        FileState::Changed => &[tl!("Open their version")],
        FileState::Format => &[tl!("Change to Word")],
        FileState::ReadOnly => &[tl!("Save a copy")],
    };
    let pressed = strip(ui, state, title.as_deref(), &message, actions);
    match (state, pressed) {
        (FileState::Missing, Some(1)) => save(app, "file.save"),
        (FileState::Recovered, Some(0)) if app.session.path.is_some() => {
            let _ = crate::dialogs::file_state::open_go_back(app);
        }
        (FileState::Recovered, Some(1)) => save(app, "file.save"),
        (FileState::Missing | FileState::ReadOnly | FileState::Recovered, Some(_)) => save(app, "file.saveAs"),
        (FileState::Changed, Some(0)) => settle(app, "theirs"),
        (FileState::Changed, Some(_)) => settle(app, "both"),
        (FileState::Format, Some(_)) => crate::format_watch::change_to_word(app),
        (_, None) => {}
    }
}

/// Draws the bar: a rounded strip with what happened at its start and the buttons at its end, the
/// safe one last and filled. Work brought back is good news, so it takes the accent rather than
/// the warning colours. Returns the button pressed.
fn strip(ui: &mut Ui, state: FileState, title: Option<&str>, message: &str, actions: &[&str]) -> Option<usize> {
    let env = Env::of(ui);
    let t = &env.tokens;
    let (fill, line, mark) = if state == FileState::Recovered {
        (t.color.surface.panel, t.color.accent.solid, t.color.accent.text)
    } else {
        (t.color.status.warn.bg, t.color.status.warn.border, t.color.status.warn.fg)
    };
    let rtl = crate::i18n::current().rtl();
    let (gap, side) = (t.space.gap.section, t.size.icon.md);
    let mut pressed = None;
    egui::Frame::new()
        .fill(rgba_color(fill))
        .stroke(Stroke::new(t.stroke.thin, rgba_color(line)))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(egui::Margin::symmetric(12, 7))
        .outer_margin(egui::Margin { left: 8, right: 8, top: 6, bottom: 6 })
        .show(ui, |ui| {
            let room = ui.available_width();
            // The buttons take what they took in the last pass; the words wrap in the rest. The first
            // pass gives them ample room, so no label is measured cut short.
            let id = ui.scope_id().with(("fileStateButtons", state as u8, actions));
            let kept = ui.ctx().data(|d| d.get_temp::<egui::Vec2>(id));
            let buttons = kept.unwrap_or(vec2((room * 0.7).max(120.0), 28.0));
            let body = t.typography.get(TypeRole::Body);
            let semibold = FontFamily::Name(craft::ui::fonts::SEMIBOLD.into());
            let strong = if ui.ctx().fonts(|f| f.families().contains(&semibold)) { semibold } else { FontFamily::Proportional };
            let ink = rgba_color(t.color.text.normal);
            let mut job = LayoutJob::default();
            if let Some(title) = title {
                job.append(title, 0.0, TextFormat::simple(FontId::new(body.size, strong), ink));
                job.append(" ", 0.0, TextFormat::simple(FontId::new(body.size, FontFamily::Proportional), ink));
            }
            job.append(message, 0.0, TextFormat::simple(FontId::new(body.size, FontFamily::Proportional), ink));
            job.wrap.max_width = (room - buttons.x - side - 2.0 * gap).max(120.0);
            let said = job.text.clone();
            let words = ui.fonts_mut(|f| f.layout_job(job));
            let (_, rect) = ui.allocate_space(vec2(room, words.size().y.max(buttons.y)));
            let mirrored = |r: Rect| {
                if rtl {
                    Rect::from_x_y_ranges((rect.left() + rect.right() - r.right())..=(rect.left() + rect.right() - r.left()), r.y_range())
                } else {
                    r
                }
            };

            let icon = mirrored(Rect::from_center_size(pos2(rect.left() + side / 2.0, rect.center().y), vec2(side, side)));
            let direction = if rtl { craft::i18n::Direction::Rtl } else { craft::i18n::Direction::Ltr };
            let glyph = crate::icons::spec(if state == FileState::Recovered { "recover" } else { "warning" }).color(StyleColor(rgba_color(mark)));
            paint_icon(&ui.painter_at(rect), t, direction, icon, &glyph);

            let text = mirrored(Rect::from_min_size(pos2(rect.left() + side + gap, rect.center().y - words.size().y / 2.0), words.size()));
            let label = ui.interact(text, id.with("text"), Sense::hover());
            label.widget_info(|| WidgetInfo::labeled(Role::Label, true, said.clone()));
            ui.painter().galley(text.min, words, ink);

            let place =
                mirrored(Rect::from_min_max(pos2(rect.right() - buttons.x, rect.center().y - buttons.y / 2.0), pos2(rect.right(), rect.bottom())));
            let mut end = ui.new_child(UiBuilder::new().max_rect(place).layout(Layout::left_to_right(Align::Min)).id_salt("fileStateActions"));
            end.spacing_mut().item_spacing.x = t.space.gap.tight.max(8.0);
            let order: Vec<usize> = if rtl { (0..actions.len()).rev().collect() } else { (0..actions.len()).collect() };
            for at in order {
                let Some(action) = actions.get(at) else { continue };
                let variant = if at + 1 == actions.len() { Variant::PRIMARY } else { Variant::SECONDARY };
                if clicked(&Button::new((*action).to_string()).variant(variant).id_salt(("fileState", at)).show(&mut end)) {
                    pressed = Some(at);
                }
            }
            let took = end.min_rect().size();
            if kept.is_none_or(|k| (k - took).length() > 0.5) {
                ui.ctx().data_mut(|d| d.insert_temp(id, took));
                ui.ctx().request_discard("the file bar's buttons were measured");
            }
        });
    pressed
}

/// Runs the bar's Save (`file.save`) or Save As (`file.saveAs`), as the ribbon's would.
pub(crate) fn save(app: &mut WordApp, id: &str) {
    if let Err(e) = app.run(id, json!({})) {
        app.status(e);
    }
}

/// Settles a file changed elsewhere as `keep` says (`file.settleChange`), and says where things
/// went: a copy beside it, or the unsaved text in a window of its own.
pub(crate) fn settle(app: &mut WordApp, keep: &str) {
    let name = |path: &str| std::path::Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().to_string());
    match app.run("file.settleChange", json!({"keep": keep})) {
        Ok(v) => {
            let text = |key: &str| v.get(key).and_then(serde_json::Value::as_str);
            match (keep, text("mine"), text("path")) {
                ("theirs", Some(mine), _) => {
                    app.status(crate::i18n::fmt(tl!("Your changes are still open as {name}. They are not saved yet."), &[("name", mine)]))
                }
                ("both", _, Some(path)) => {
                    app.status(crate::i18n::fmt(tl!("Your version is saved as {name}. Their file hasn't changed."), &[("name", &name(path))]));
                }
                _ => {}
            }
        }
        Err(e) => app.status(e),
    }
}
