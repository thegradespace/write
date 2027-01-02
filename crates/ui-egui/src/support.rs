//! The card that asks for a star on GitHub or a tip.
//!
//! It shows once for the whole Gradespace suite: after a save or an export, when a Gradespace app
//! has been used on [`DAYS`] different days. The apps share one small record on this computer
//! ([`shared_record`]); nothing is sent anywhere. Help ▸ Support Gradespace opens it at any time.

use std::path::{Path, PathBuf};

use craft::ui::buttons::Button;
use craft::ui::contract::{Bind, Props as _, Show as _, ShowContainer as _};
use craft::ui::dialog::Dialog;
use craft::ui::display::Text;
use craft::ui::layout_components::Row;
use egui::{Align2, Ui, vec2};
use serde_json::Value;

use crate::WordApp;

/// How many different days of use come before the card.
const DAYS: usize = 5;
/// Where a tip is left (a tip, never a donation: Stripe keeps donations for charities). Gradespace's own page, which leads to the payment service, so that service can change without
/// a new version of each app.
pub const TIP_URL: &str = "https://thegradespace.com/suite/support";

/// What the card keeps between passes. Without a record (tests, the web) it never shows by itself.
#[derive(Default)]
pub(crate) struct State {
    record: Option<PathBuf>,
    open: bool,
}

/// The record every Gradespace app shares: in `Gradespace` beside the app's own settings folder.
/// A settings folder chosen for an isolated run keeps a record of its own.
pub fn shared_record(settings: &Path, own_names: &[&str]) -> PathBuf {
    let own = settings.file_name().and_then(|n| n.to_str()).is_some_and(|n| own_names.contains(&n));
    let folder = if own { settings.with_file_name("Gradespace") } else { settings.to_path_buf() };
    folder.join("support.txt")
}

/// Notes a day of use, and says whether to ask now. It answers yes once: the answer is written
/// first, and a record that cannot be written means no card, so nobody is asked again and again.
fn ask_on(record: &Path, day: u64) -> bool {
    let text = match std::fs::read_to_string(record) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return false,
    };
    let mut lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.contains(&"asked") {
        return false;
    }
    let today = day.to_string();
    if !lines.contains(&today.as_str()) {
        lines.push(&today);
    }
    let ask = lines.len() >= DAYS;
    if ask {
        lines.push("asked");
    }
    let text = lines.join("\n") + "\n";
    if let Some(folder) = record.parent()
        && std::fs::create_dir_all(folder).is_err()
    {
        return false;
    }
    std::fs::write(record, text).is_ok() && ask
}

/// Whether a command's answer means a file was written.
fn wrote_file(id: &str, result: &Result<Value, String>) -> bool {
    let Ok(v) = result else { return false };
    match id {
        "file.save" | "file.saveAs" => v.get("saved").and_then(Value::as_bool) == Some(true),
        "file.exportPdf" | "file.exportPng" => v.get("path").is_some(),
        _ => false,
    }
}

/// After every command: a finished save or export may bring the card up.
pub(crate) fn after(app: &mut WordApp, id: &str, result: &Result<Value, String>) {
    if !wrote_file(id, result) {
        return;
    }
    if id.starts_with("file.save") {
        app.recent_share.saved();
    }
    let Some(record) = &app.support.record else { return };
    let day = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_secs() / 86_400);
    if ask_on(record, day) {
        app.support.open = true;
    }
}

/// Help ▸ Support Gradespace.
pub(crate) fn open(app: &mut WordApp) {
    app.support.open = true;
}

impl WordApp {
    /// Where the suite's record is; the desktop app sets it, so only it ever asks.
    pub fn set_support_record(&mut self, record: PathBuf) {
        self.recent_share.beside(&record);
        self.support.record = Some(record);
    }
}

/// The card, at the bottom end of the page area. It waits while another dialog or File is open.
pub(crate) fn show(app: &mut WordApp, ui: &mut Ui) {
    if !app.support.open || app.ui.backstage || !app.dialog_host.is_empty() {
        return;
    }
    let pad = f32::from(ui.style().spacing.window_margin.left);
    let area = app.canvas.canvas_rect().unwrap_or_else(|| ui.ctx().content_rect());
    let at = area.right_bottom() + vec2(-pad, -pad);
    let mut open = true;
    let mut link = None;
    let mut done = false;
    Dialog::new(tl!("Support Gradespace")).modeless().first_place(at, Align2::RIGHT_BOTTOM).opened(Bind::bound(&mut open)).show(ui, |ui, _| {
        Text::new(tl!("Enjoying Gradespace Write? It is free, and made by a small team. A star on GitHub or a tip helps us keep improving it."))
            .show(ui);
        Row::new().show(ui, |ui, _| {
            let star = Button::new(tl!("Star on GitHub")).variant(craft::theme::Variant::PRIMARY).icon(crate::icons::spec("setDefault"));
            if star.show(ui).clicked() {
                link = Some(crate::brand::SOURCE_URL);
            }
            if Button::new(tl!("Leave a tip")).icon(crate::icons::spec("heart")).show(ui).clicked() {
                link = Some(TIP_URL);
            }
            if Button::new(tl!("No thanks")).show(ui).clicked() {
                done = true;
            }
        });
    });
    if let Some(url) = link {
        app.canvas.open_url = Some(url.to_string());
    }
    if done || link.is_some() || !open {
        app.support.open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gs-support-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn asks_on_the_fifth_day_and_never_again() {
        let dir = folder("days");
        let record = dir.join("Gradespace/support.txt");
        // The same day many times is one day.
        let asked: Vec<bool> = [1, 1, 1, 1, 1, 2, 3, 4, 4, 9, 9, 10, 11].iter().map(|d| ask_on(&record, *d)).collect();
        assert_eq!(asked.iter().position(|a| *a), Some(9), "{asked:?}");
        assert_eq!(asked.iter().filter(|a| **a).count(), 1, "{asked:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_record_that_cannot_be_written_never_asks() {
        let dir = folder("blocked");
        std::fs::create_dir_all(&dir).expect("folder");
        std::fs::write(dir.join("file"), "x").expect("file");
        let record = dir.join("file/support.txt");
        assert!((0..20).all(|d| !ask_on(&record, d)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_apps_share_one_record_and_an_isolated_run_keeps_its_own() {
        let names = ["Gradespace Write", "gradespace-write"];
        assert_eq!(shared_record(Path::new("/s/Gradespace Write"), &names), Path::new("/s/Gradespace/support.txt"));
        assert_eq!(shared_record(Path::new("/tmp/run"), &names), Path::new("/tmp/run/support.txt"));
    }

    #[test]
    fn only_a_finished_save_or_export_counts() {
        assert!(wrote_file("file.save", &Ok(json!({"saved": true}))));
        assert!(wrote_file("file.exportPdf", &Ok(json!({"path": "a.pdf"}))));
        assert!(!wrote_file("file.save", &Ok(json!({"saved": false}))));
        assert!(!wrote_file("file.save", &Err("disk full".into())));
        assert!(!wrote_file("file.exportPdf", &Ok(json!({"exported": false}))));
        assert!(!wrote_file("edit.copy", &Ok(json!({"saved": true}))));
    }

    /// The whole way in the app: a real save on the fifth day brings the card, a later one does not.
    #[test]
    fn a_save_on_the_fifth_day_opens_the_card() {
        let dir = folder("app");
        std::fs::create_dir_all(&dir).expect("folder");
        let record = dir.join("support.txt");
        std::fs::write(&record, "1\n2\n3\n4\n").expect("record");
        let mut app = WordApp::new(wordcraft_engine::Session::new(wordcraft_doc::Document::new()), crate::Services::default());
        app.set_support_record(record);
        let path = dir.join("a.docx").to_string_lossy().into_owned();
        app.execute("file.save", json!({"path": path})).expect("saves");
        assert!(app.support.open);
        app.support.open = false;
        app.execute("file.save", json!({"path": path})).expect("saves again");
        assert!(!app.support.open);
        app.execute("help.support", json!({})).expect("opens from Help");
        assert!(app.support.open);
        let _ = std::fs::remove_dir_all(dir);
    }
}
