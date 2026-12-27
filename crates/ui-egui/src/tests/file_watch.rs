//! The open document's file going while it is open: the bar under the ribbon says so and offers
//! Save and Save As; Save puts the file back and the bar goes. Another program's owner file asks
//! first. Everything happens in a folder of its own under the temp folder.

use super::*;

/// A scratch folder for documents and the open-file records, removed (locks cleared) on drop.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("wordcraft-ui-file-watch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("docs")).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A failed test may leave a file locked; macOS' `chflags` clears it so the folder goes.
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("/usr/bin/chflags").args(["-R", "nouchg"]).arg(&self.0).status();
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const MESSAGE: &str = "This document's file was deleted or moved. Save it again?";

#[test]
fn a_deleted_file_shows_the_bar_and_save_puts_it_back() {
    let d = Scratch::new("bar");
    let path = d.0.join("docs").join("Field notes.txt");
    std::fs::write(&path, "Field notes").unwrap();
    let mut a = app();
    a.session.enable_file_protection(&d.0.join("record")).unwrap();
    a.open_file(&path.to_string_lossy(), None).unwrap();
    let mut h = harness(a);
    h.run_steps(2);
    assert!(h.query_by_label_contains(MESSAGE).is_none(), "no bar while the file is there");

    // Deleted anyway: a lock cleared first stands in for a drive that keeps no flags.
    #[cfg(target_os = "macos")]
    std::process::Command::new("/usr/bin/chflags").arg("nouchg").arg(&path).status().unwrap();
    std::fs::remove_file(&path).unwrap();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !h.state().session.file_missing() {
        assert!(std::time::Instant::now() < end, "the deleted file was never noticed");
        std::thread::sleep(std::time::Duration::from_millis(50));
        h.run_steps(1);
    }
    h.run_steps(2);
    // The bar, and the live region that reads it out.
    assert!(h.query_all_by_label_contains(MESSAGE).count() >= 1, "the bar says the file went");
    assert!(h.state().session.dirty, "the document is unsaved, so closing asks");
    assert!(h.query_by_label("Save As…").is_some(), "the bar offers Save As");

    // The bar's Save: the last one drawn (the ribbon's Quick Access Save comes first).
    h.query_all_by_label("Save").last().expect("the bar offers Save").click();
    h.run_steps(3);
    assert!(path.exists(), "Save wrote the file back");
    assert!(!h.state().session.file_missing());
    assert!(h.query_by_label("Save As…").is_none(), "the bar is gone once saved");
}

#[test]
fn another_programs_owner_file_asks_before_opening() {
    let d = Scratch::new("in-use");
    let path = d.0.join("docs").join("Shared minutes.txt");
    std::fs::write(&path, "Minutes").unwrap();
    let owner = wordcraft_engine::file_guard::owner_file_path(&path).unwrap();
    std::fs::write(&owner, wordcraft_engine::file_guard::owner_file_bytes("Sam Other")).unwrap();
    let mut a = app();
    a.session.enable_file_protection(&d.0.join("record")).unwrap();
    a.user_origin = true;
    let r = a.open_file(&path.to_string_lossy(), None).unwrap();
    a.user_origin = false;
    assert_eq!(r["opened"], false);
    let mut h = harness(a);
    h.run_steps(2);
    assert!(h.query_by_label_contains("is open by Sam Other").is_some(), "the prompt names who has it open");
    h.get_by_label("Open Read-Only").click();
    h.run_steps(3);
    assert_eq!(h.state().session.path.as_deref(), Some(path.as_path()));
    assert!(h.state().session.file_read_only());
    assert!(owner.exists(), "the other program's owner file stays");
}

/// Another program writes the file: the lock is cleared first, as on a drive that keeps none.
fn write_outside(path: &std::path::Path, text: &str) {
    #[cfg(target_os = "macos")]
    std::process::Command::new("/usr/bin/chflags").arg("nouchg").arg(path).status().unwrap();
    std::fs::write(path, text).unwrap();
}

/// Steps until `done`, or fails after five seconds.
fn until(h: &mut egui_kittest::Harness<'_, WordApp>, what: &str, done: impl Fn(&WordApp) -> bool) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !done(h.state()) {
        assert!(std::time::Instant::now() < end, "never happened: {what}");
        std::thread::sleep(std::time::Duration::from_millis(50));
        h.run_steps(1);
    }
    h.run_steps(2);
}

/// Runs a command as a click or a key would.
fn as_user(h: &mut egui_kittest::Harness<'_, WordApp>, id: &str) {
    h.state_mut().user_origin = true;
    let r = h.state_mut().run(id, json!({}));
    h.state_mut().user_origin = false;
    r.unwrap();
    h.run_steps(3);
}

#[test]
fn a_file_changed_elsewhere_shows_the_bar_and_save_asks() {
    let d = Scratch::new("changed");
    let path = d.0.join("docs").join("Trip letter.txt");
    std::fs::write(&path, "First").unwrap();
    let mut a = app();
    a.session.enable_file_protection(&d.0.join("record")).unwrap();
    a.open_file(&path.to_string_lossy(), None).unwrap();
    a.run("text.insert", json!({"text": "Mine "})).unwrap();
    let mut h = harness(a);
    h.run_steps(2);
    write_outside(&path, "Theirs, longer");
    until(&mut h, "the change is noticed", |a| a.session.file_changed());
    assert!(h.query_all_by_label_contains("This file changed at").count() >= 1, "the bar says so before any save");
    assert!(h.query_by_label("Open their version").is_some() && h.query_by_label("Keep both").is_some());

    // Save asks; Escape leaves both sides as they are.
    as_user(&mut h, "file.save");
    assert!(h.query_by_label("Replace it").is_some(), "save asks first");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(h.query_by_label("Replace it").is_none());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "Theirs, longer");
    assert!(h.state().session.dirty);

    // Return presses the safe answer: both are kept.
    as_user(&mut h, "file.save");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    let copy = path.with_file_name("Trip letter (my version).txt");
    assert!(std::fs::read_to_string(&copy).unwrap().contains("Mine First"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "Theirs, longer");
}

#[test]
fn replacing_a_changed_file_is_a_choice_and_clears_the_bar() {
    let d = Scratch::new("replace");
    let path = d.0.join("docs").join("Trip letter.txt");
    std::fs::write(&path, "First").unwrap();
    let mut a = app();
    a.session.enable_file_protection(&d.0.join("record")).unwrap();
    a.open_file(&path.to_string_lossy(), None).unwrap();
    a.run("text.insert", json!({"text": "Mine "})).unwrap();
    let mut h = harness(a);
    h.run_steps(2);
    write_outside(&path, "Theirs, longer");
    as_user(&mut h, "file.save");
    h.get_by_label("Replace it").click();
    h.run_steps(3);
    assert!(std::fs::read_to_string(&path).unwrap().contains("Mine First"));
    assert!(!h.state().session.file_changed() && !h.state().session.dirty);
    assert!(h.query_by_label("Keep both").is_none(), "nothing left to choose");
}

#[test]
fn autosave_pauses_while_the_file_differs() {
    let d = Scratch::new("autosave");
    let path = d.0.join("docs").join("Trip letter.docx");
    let mut a = app();
    a.session.enable_file_protection(&d.0.join("record")).unwrap();
    a.run("text.insert", json!({"text": "First"})).unwrap();
    a.run("file.save", json!({"path": path.to_string_lossy()})).unwrap();
    assert!(a.autosaves());
    let theirs = std::fs::read(&path).unwrap();
    let mut h = harness(a);
    h.run_steps(2);
    // The same file with more after it: only its size and time matter here.
    write_outside(&path, "someone else's bytes");
    until(&mut h, "the change is noticed", |a| a.session.file_changed());
    assert_eq!(h.state().autosave_block(), Some(crate::AutoSaveBlock::ChangedElsewhere));
    assert!(!h.state().autosaves());
    h.state_mut().run("text.insert", json!({"text": " more"})).unwrap();
    let now = craft::platform::clock::monotonic_ms() + 60_000.0;
    h.state_mut().autosave_tick(now);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "someone else's bytes");
    write_outside(&path, "");
    std::fs::write(&path, theirs).unwrap();
}

#[cfg(unix)]
#[test]
fn a_read_only_file_says_so_when_it_opens_and_save_offers_a_copy() {
    use std::os::unix::fs::PermissionsExt;
    let d = Scratch::new("read-only");
    let path = d.0.join("docs").join("Policy.txt");
    std::fs::write(&path, "Policy").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).unwrap();
    let mut a = app();
    a.session.enable_file_protection(&d.0.join("record")).unwrap();
    a.open_file(&path.to_string_lossy(), None).unwrap();
    let mut h = harness(a);
    h.run_steps(2);
    assert!(h.query_all_by_label_contains("This file is read-only.").count() >= 1, "known before any typing");
    h.state_mut().run("text.insert", json!({"text": "Mine "})).unwrap();
    as_user(&mut h, "file.save");
    assert!(h.query_by_label_contains("the original stays as it is").is_some());
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "Policy");
    assert!(h.state().session.dirty);
}

/// A copy a crash left in `root`, of the document at `path` (none: never saved), and the app
/// started on it. Stops once it has opened.
fn after_crash(d: &Scratch, path: Option<&std::path::Path>, open_first: Option<&std::path::Path>) -> egui_kittest::Harness<'static, WordApp> {
    let id = "0123456789abcdef0123456789abcdef";
    let root = d.0.join("recovery");
    std::fs::create_dir_all(root.join(id)).unwrap();
    let mut info = json!({"id": id, "name": "Field notes.txt", "savedAt": chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()});
    if let Some(path) = path {
        info["path"] = json!(path);
        info["stamp"] = serde_json::to_value(wordcraft_engine::io::file_stamp(path)).unwrap();
    }
    let snapshot = json!({"version": 1, "generation": 1, "info": info, "document": wordcraft_doc::Document::from_text("Kept words")});
    std::fs::write(root.join(id).join("snapshot-00000000000000000001.json"), serde_json::to_vec(&snapshot).unwrap()).unwrap();
    let mut a = app();
    a.session.enable_file_protection(&d.0.join("record")).unwrap();
    if let Some(open) = open_first {
        a.open_file(&open.to_string_lossy(), None).unwrap();
    }
    a.session.enable_recovery(root, Arc::new(|| {})).unwrap();
    let mut h = harness(a);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !h.state().session.recovery_ready() || !h.state().session.recovery_documents().is_empty() {
        assert!(std::time::Instant::now() < end, "the kept work never opened");
        std::thread::sleep(std::time::Duration::from_millis(5));
        h.run_steps(1);
    }
    h.run_steps(3);
    h
}

fn words(h: &egui_kittest::Harness<'_, WordApp>) -> String {
    h.state().session.doc.plain_text(wordcraft_doc::StoryRef::Body)
}

#[test]
fn work_kept_after_a_crash_opens_with_its_bar_and_saves_to_its_file() {
    let d = Scratch::new("kept");
    let path = d.0.join("docs").join("Field notes.txt");
    std::fs::write(&path, "Field notes").unwrap();
    let mut h = after_crash(&d, Some(&path), None);
    assert_eq!(words(&h), "Kept words");
    assert!(!h.state().ui.backstage, "the document shows, not the File page");
    assert!(h.query_all_by_label_contains("We kept your work.").count() >= 1);
    assert!(h.query_all_by_label_contains("Recovered").count() >= 1, "the title says so");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "Field notes", "nothing is written until asked");
    h.get_by_label("Save these changes").click();
    h.run_steps(3);
    assert!(std::fs::read_to_string(&path).unwrap().contains("Kept words"));
    assert!(h.query_by_label("Save these changes").is_none(), "the bar goes");
}

#[test]
fn going_back_to_the_saved_file_asks_first() {
    let d = Scratch::new("go-back");
    let path = d.0.join("docs").join("Field notes.txt");
    std::fs::write(&path, "Field notes").unwrap();
    let mut h = after_crash(&d, Some(&path), None);
    h.get_by_label("Go back to the saved file").click();
    h.run_steps(4);
    assert_eq!(words(&h), "Kept words", "nothing goes before the answer");
    h.get_by_label("Keep my changes").click();
    h.run_steps(4);
    assert_eq!(words(&h), "Kept words");
    h.get_by_label("Go back to the saved file").click();
    h.run_steps(4);
    h.get_by_label("Go back").click();
    h.run_steps(4);
    assert_eq!(words(&h).trim(), "Field notes");
    assert!(!h.state().session.dirty);
    assert!(h.query_by_label("Go back to the saved file").is_none());
}

#[test]
fn work_never_saved_comes_back_with_only_save_as() {
    let d = Scratch::new("never-saved");
    let h = after_crash(&d, None, None);
    assert_eq!(words(&h), "Kept words");
    assert!(h.query_by_label("Go back to the saved file").is_none(), "there is no saved file");
    assert!(h.query_by_label("Save As…").is_some());
}

#[test]
fn a_file_opened_first_stays_in_front_of_work_kept_after_a_crash() {
    let d = Scratch::new("front");
    let (path, other) = (d.0.join("docs").join("Field notes.txt"), d.0.join("docs").join("Other.txt"));
    std::fs::write(&path, "Field notes").unwrap();
    std::fs::write(&other, "Asked for").unwrap();
    let h = after_crash(&d, Some(&path), Some(&other));
    assert_eq!(words(&h).trim(), "Asked for");
    assert_eq!(h.state().session.documents().len(), 2);
    drop(h);
    // Its own file: the kept work shows in its place, not beside it.
    let d = Scratch::new("front-same");
    let path = d.0.join("docs").join("Field notes.txt");
    std::fs::write(&path, "Field notes").unwrap();
    let h = after_crash(&d, Some(&path), Some(&path));
    assert_eq!(words(&h), "Kept words");
    assert_eq!(h.state().session.documents().len(), 1);
}

#[test]
fn a_header_added_to_an_rtf_file_shows_the_bar_and_changes_to_word() {
    let d = Scratch::new("rtf");
    let path = d.0.join("docs").join("Letter.rtf");
    std::fs::write(&path, wordcraft_engine::io::save_bytes("Letter.rtf", &wordcraft_doc::Document::from_text("Dear all")).unwrap()).unwrap();
    // The Word name is taken, so a free one is used and nothing is written over.
    let taken = d.0.join("docs").join("Letter.docx");
    std::fs::write(&taken, "someone's").unwrap();
    let mut a = app();
    a.open_file(&path.to_string_lossy(), None).unwrap();
    let mut h = harness(a);
    h.run_steps(3);
    assert!(h.query_by_label("Change to Word").is_none(), "nothing added yet");
    h.state_mut().run("insert.header", json!({"text": "Gradespace"})).unwrap();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while h.query_by_label("Change to Word").is_none() {
        assert!(std::time::Instant::now() < end, "the bar never showed");
        std::thread::sleep(std::time::Duration::from_millis(50));
        h.run_steps(1);
    }
    assert!(h.query_all_by_label_contains("Headers and footers").count() >= 1, "it says what won't be kept");
    h.get_by_label("Change to Word").click();
    h.run_steps(3);
    assert_eq!(h.state().session.path.as_deref(), Some(d.0.join("docs").join("Letter 2.docx").as_path()));
    assert_eq!(std::fs::read_to_string(&taken).unwrap(), "someone's");
    assert!(h.query_by_label("Change to Word").is_none());
}

#[test]
fn save_as_says_what_the_format_cannot_hold() {
    use crate::file_dialogs::{AfterPick, AfterSave};
    let d = Scratch::new("format");
    let ask = |h: &mut egui_kittest::Harness<'_, WordApp>, name: &str| {
        let after = AfterPick::SaveAs { after: AfterSave::Nothing, document: h.state().session.document_id() };
        let path = d.0.join("docs").join(name);
        h.state_mut().finish_pick(after, Some(path.to_string_lossy().to_string())).unwrap();
        h.run_steps(4);
        path
    };
    let mut a = app();
    a.session.set_document(wordcraft_doc::Document::from_text("Dear all"));
    let mut h = harness(a);
    h.run_steps(2);
    let plain = ask(&mut h, "Plain.rtf");
    assert!(plain.exists(), "nothing to lose, nothing to ask");
    h.state_mut().run("insert.header", json!({"text": "Gradespace"})).unwrap();

    let path = ask(&mut h, "Letter.rtf");
    assert!(!path.exists(), "nothing is written before the answer");
    assert!(h.query_all_by_label_contains("Headers and footers").count() >= 1);
    h.get_by_label("Cancel").click();
    h.run_steps(4);
    assert!(!path.exists());
    ask(&mut h, "Letter.rtf");
    h.get_by_label("Save as RTF anyway").click();
    h.run_steps(4);
    assert!(path.exists());
    ask(&mut h, "Other.rtf");
    h.get_by_label("Save as Word instead").click();
    h.run_steps(4);
    assert!(d.0.join("docs").join("Other.docx").exists() && !d.0.join("docs").join("Other.rtf").exists());
}
