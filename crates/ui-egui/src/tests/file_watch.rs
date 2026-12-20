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
