//! The open document's file: watching it each frame ([`wordcraft_engine::file_guard`] holds it
//! so it can't be deleted or moved while open), and the bar under the ribbon when it goes anyway:
//! "This document's file was deleted or moved. Save it again?" with Save and Save As.

use craft::theme::variant::Tone;
use craft::ui::contract::{BodyCx, Props as _, Show as _, ShowContainer as _};
use craft::ui::layout_components::Row;
use craft::ui::notices::{Notice, NoticeAction};
use egui::Ui;
use serde_json::json;

use crate::WordApp;

/// Per frame: follows documents opened, closed and saved, looks at their files once a second,
/// and says so through the live region when the shown document's file goes.
pub(crate) fn tick(app: &mut WordApp, ctx: &egui::Context) {
    let was_missing = app.session.file_missing();
    let document = app.session.document_id();
    app.session.file_guard_tick();
    if app.session.file_missing() && !(was_missing && document == app.session.document_id()) {
        crate::announce::say(app, tl!("This document's file was deleted or moved. Save it again?").to_string());
    }
    if let Some(wait) = app.session.file_guard_wait() {
        ctx.request_repaint_after(wait);
    }
}

/// Whether the bar shows: the shown document's file went while it was open.
pub(crate) fn bar_offer(app: &mut WordApp) -> bool {
    app.session.file_missing()
}

/// The bar: Save writes the document back where it was, Save As asks where.
pub(crate) fn missing_bar(ui: &mut Ui, _cx: &mut BodyCx<'_>, app: &mut WordApp) {
    if !app.session.file_missing() {
        return;
    }
    let message = tl!("This document's file was deleted or moved. Save it again?").to_string();
    let shown = Row::new().show(ui, |ui, _| {
        Notice::new(Tone::Warn, message.clone())
            .id_salt("fileMissing")
            .action(NoticeAction::new(tl!("Save").to_string()))
            .action(NoticeAction::new(tl!("Save As…").to_string()))
            .show(ui)
            .action
    });
    match shown.inner.flatten() {
        Some(0) => save(app, "file.save"),
        Some(1) => save(app, "file.saveAs"),
        _ => {}
    }
}

/// Runs the bar's Save (`file.save`) or Save As (`file.saveAs`), as the ribbon's would.
pub(crate) fn save(app: &mut WordApp, id: &str) {
    if let Err(e) = app.run(id, json!({})) {
        app.status(e);
    }
}
