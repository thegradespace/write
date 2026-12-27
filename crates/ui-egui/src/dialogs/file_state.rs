//! What Save asks when the document's file isn't its own to replace: another program changed it
//! while it was open here, or it can't be written to. Escape leaves everything as it is.

use craft::ui::contract::{Show as _, ShowContainer as _};
use craft::ui::dialog::{Dialog, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::runtime::env::Label;
use craft::ui::sections::{DialogRole, FooterButton};
use egui::Ui;

use super::host::{DialogHooks, Settle, open_with};
use super::look;
use crate::WordApp;
use crate::file_dialogs::AfterSave;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    /// Replace the file with this document.
    Mine,
    /// Open the file as it is now.
    Theirs,
    /// Save this document beside it.
    Both,
    /// Save As, for a file that can't be written to.
    Copy,
    /// Save in the format chosen, without what it can't hold.
    Anyway,
    /// Save as a Word document instead.
    Word,
    /// Give up the work kept after a crash for the file as it was last saved.
    GoBack,
    /// Carry on with the work kept after a crash.
    Keep,
}

pub(crate) struct FileStateDialog {
    key: &'static str,
    title: String,
    text: String,
    /// Listed under the text, one a line.
    items: Vec<String>,
    /// In footer order; the last is the safe choice, which Return presses.
    answers: Vec<(Answer, String, DialogRole)>,
}

impl StackDialog for FileStateDialog {
    type Result = Answer;

    fn id(&self) -> DialogId {
        dialog_id(self.key)
    }

    fn key(&self) -> Option<&str> {
        Some(self.key)
    }

    fn show(&mut self, ui: &mut Ui, _: &DialogStack) -> Option<DialogResult<Answer>> {
        let mut buttons: Vec<FooterButton> =
            self.answers.iter().map(|(_, label, role)| FooterButton::new(Label::from(label.clone()), *role)).collect();
        if !matches!(self.key, "fileChanged" | "goBack") {
            buttons.push(FooterButton::new(Label::from(tl!("Cancel")), DialogRole::Cancel));
        }
        let shown = look::shape(Dialog::new(Label::from(self.title.clone()))).buttons(buttons).show(ui, |ui, _| {
            look::footer_band(ui);
            look::purpose(ui, self.text.clone());
            for item in &self.items {
                let _ = craft::ui::display::Text::new(format!("•  {item}")).show(ui);
            }
        });
        if let Some((answer, _, _)) = shown.output.picked.and_then(|at| self.answers.get(at)) {
            return Some(DialogResult::Ok(*answer));
        }
        shown.output.closed.map(|_| DialogResult::Cancel)
    }
}

fn file_name(app: &WordApp) -> String {
    app.session.path.as_deref().and_then(std::path::Path::file_name).map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

/// Another program changed the file: replace it, open it, or keep both.
pub(crate) fn open_changed(app: &mut WordApp) -> DialogId {
    let name = file_name(app);
    let text = match crate::file_watch::changed_at(app) {
        Some(time) => crate::i18n::fmt(
            tl!("Another person or app saved “{name}” at {time}. Saving now would replace what they did."),
            &[("name", &name), ("time", &time)],
        ),
        None => crate::i18n::fmt(tl!("Another person or app saved “{name}”. Saving now would replace what they did."), &[("name", &name)]),
    };
    let dialog = FileStateDialog {
        key: "fileChanged",
        title: tl!("This file changed while you had it open").to_string(),
        text,
        items: Vec::new(),
        answers: vec![
            (Answer::Mine, tl!("Replace it").to_string(), DialogRole::Destructive),
            (Answer::Theirs, tl!("Open their version").to_string(), DialogRole::Alternative),
            (Answer::Both, tl!("Keep both").to_string(), DialogRole::Accept),
        ],
    };
    open_with(app, None, dialog, DialogHooks { prepare: None, settle })
}

/// The file can't be written to: save the changes as a copy.
pub(crate) fn open_protected(app: &mut WordApp) -> DialogId {
    let dialog = FileStateDialog {
        key: "fileProtected",
        title: tl!("This file is read-only").to_string(),
        text: crate::i18n::fmt(
            tl!("Your changes can't go into “{name}”. Save them as a copy and the original stays as it is."),
            &[("name", &file_name(app))],
        ),
        items: Vec::new(),
        answers: vec![(Answer::Copy, tl!("Save a copy").to_string(), DialogRole::Accept)],
    };
    open_with(app, None, dialog, DialogHooks { prepare: None, settle })
}

/// Asks before the work kept after a crash gives way to the file as it was last saved.
pub(crate) fn open_go_back(app: &mut WordApp) -> DialogId {
    let dialog = FileStateDialog {
        key: "goBack",
        title: crate::i18n::fmt(tl!("Go back to {name} as you last saved it?"), &[("name", &file_name(app))]),
        text: tl!("The changes we kept will be deleted. This cannot be undone.").to_string(),
        items: Vec::new(),
        answers: vec![
            (Answer::GoBack, tl!("Go back").to_string(), DialogRole::Destructive),
            (Answer::Keep, tl!("Keep my changes").to_string(), DialogRole::Accept),
        ],
    };
    open_with(app, None, dialog, DialogHooks { prepare: None, settle })
}

fn settle(app: &mut WordApp, _ctx: &egui::Context, id: DialogId) -> Settle {
    let Some(result) = app.dialog_host.take_by_id::<FileStateDialog>(id) else {
        return Settle::Keep;
    };
    if let DialogResult::Ok(answer) = result {
        match answer {
            Answer::Mine => crate::file_watch::settle(app, "mine"),
            Answer::Theirs => crate::file_watch::settle(app, "theirs"),
            Answer::Both => crate::file_watch::settle(app, "both"),
            Answer::Copy => crate::file_watch::save(app, "file.saveAs"),
            Answer::GoBack => {
                if let Err(e) = app.execute("file.recover", serde_json::json!({"goBack": true})) {
                    app.status(e);
                }
            }
            Answer::Keep | Answer::Anyway | Answer::Word => {}
        }
    }
    Settle::Done
}

/// Save As was answered with `path`, whose format can't hold `lost`: save there anyway, save as
/// Word, or go back. The save goes on in [`WordApp::write_save_as`], `after` and all.
pub(crate) fn open_format(app: &mut WordApp, path: String, after: AfterSave, lost: &[wordcraft_engine::format_loss::Kept]) -> DialogId {
    let (_, title, format) = crate::format_watch::format(std::path::Path::new(&path));
    let dialog = FileStateDialog {
        key: "formatLoss",
        title: title.to_string(),
        text: crate::i18n::fmt(tl!("If you save as {format}, the file can't keep these:"), &[("format", format)]),
        items: crate::format_watch::names(lost),
        answers: vec![
            (Answer::Anyway, crate::i18n::fmt(tl!("Save as {format} anyway"), &[("format", format)]), DialogRole::Destructive),
            (Answer::Word, tl!("Save as Word instead").to_string(), DialogRole::Accept),
        ],
    };
    app.save_as_held.insert(app.session.document_id(), (path, after));
    open_with(app, None, dialog, DialogHooks { prepare: None, settle: settle_format })
}

fn settle_format(app: &mut WordApp, _ctx: &egui::Context, id: DialogId) -> Settle {
    let Some(result) = app.dialog_host.take_by_id::<FileStateDialog>(id) else {
        return Settle::Keep;
    };
    let Some((path, after)) = app.save_as_held.remove(&app.session.document_id()) else { return Settle::Done };
    let path = match result {
        DialogResult::Ok(Answer::Anyway) => Some(path),
        DialogResult::Ok(Answer::Word) => crate::format_watch::word_beside(std::path::Path::new(&path)).map(|p| p.to_string_lossy().to_string()),
        _ => None,
    };
    if let Err(e) = app.write_save_as(path, after) {
        app.status(e);
    }
    Settle::Done
}
