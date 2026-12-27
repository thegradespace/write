//! Holding open documents' files: locks and owner files around open, save, Save As, rename and
//! close, a crashed run's leftovers, a lock the person set, another program's owner file, and a
//! file that goes while open. Everything happens in folders of its own under the temp folder.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};

use super::*;

/// A scratch folder: `docs` for documents, `record` for the records. Dropping it clears any flag
/// a failed test left, so the folder can be removed.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Scratch {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!("wordcraft-file-guard-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("docs")).unwrap();
        Scratch(dir)
    }
    fn doc(&self, name: &str) -> PathBuf {
        self.0.join("docs").join(name)
    }
    fn record(&self) -> PathBuf {
        self.0.join("record")
    }
    /// A session holding files, with `user` as its user name.
    fn session(&self, user: &str) -> Session {
        let mut s = Session::new(wordcraft_doc::Document::new());
        s.author = user.into();
        s.enable_file_protection(&self.record()).unwrap();
        s
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Ok(list) = fs::read_dir(self.0.join("docs")) {
            for item in list.flatten() {
                let _ = os::set_locked(&item.path(), false);
            }
        }
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(s: &mut Session, id: &str, v: Value) -> Value {
    s.run(id, &v).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn open(s: &mut Session, path: &Path) -> Value {
    run(s, "file.open", json!({"path": path.to_string_lossy()}))
}

fn owner(path: &Path) -> PathBuf {
    owner_file_path(path).unwrap()
}

/// Whether the file can't be deleted or renamed from outside now: locked on macOS (Windows'
/// handle can't be seen from here; other systems hold nothing).
fn locked(path: &Path) -> bool {
    os::is_locked(path)
}

/// What a platform locks: on macOS the file is locked while open, elsewhere it never is.
const LOCKS: bool = cfg!(target_os = "macos");

fn records(dir: &Path) -> usize {
    fs::read_dir(dir).map(|l| l.flatten().count()).unwrap_or(0)
}

#[test]
fn owner_file_names_follow_words_rule() {
    // Eight characters or more before the extension: the first two give way.
    assert_eq!(owner_file_name("Document.docx"), "~$cument.docx");
    assert_eq!(owner_file_name("Quarterly report.docx"), "~$arterly report.docx");
    // Seven: the first one.
    assert_eq!(owner_file_name("Report1.docx"), "~$eport1.docx");
    // Shorter: nothing does.
    assert_eq!(owner_file_name("notes.docx"), "~$notes.docx");
    assert_eq!(owner_file_name("a.rtf"), "~$a.rtf");
    // Characters, not bytes.
    assert_eq!(owner_file_name("Ñandúes ñ.docx"), "~$ndúes ñ.docx");
    // A name that starts with a dot has no extension: it is all stem.
    assert_eq!(owner_file_name(".notes"), "~$.notes");
    assert!(is_owner_file_name(&owner_file_name("Document.docx")));
    assert!(!is_owner_file_name("Document.docx"));
}

#[test]
fn owner_file_bytes_are_words_layout_and_read_back() {
    for name in ["Alex Example", "Zoë Ångström", "李小龍", "Ada 🦋 Lovelace"] {
        let bytes = owner_file_bytes(name);
        assert_eq!(bytes.len(), OWNER_FILE_LEN);
        assert_eq!(owner_of_bytes(&bytes).as_deref(), Some(name));
    }
    // A long name is cut, both copies still inside the file.
    let long = "x".repeat(300);
    let bytes = owner_file_bytes(&long);
    assert_eq!(bytes.len(), OWNER_FILE_LEN);
    assert!(owner_of_bytes(&bytes).is_some_and(|n| n.len() < long.len() && !n.is_empty()));
    // An owner file with only the single-byte copy (older writers) still names its user.
    let mut old = vec![b' '; OWNER_FILE_LEN];
    old[0] = 4;
    old[1..5].copy_from_slice(b"Sam ");
    old[54] = 0;
    old[55] = 0;
    assert_eq!(owner_of_bytes(&old).as_deref(), Some("Sam"));
    assert_eq!(owner_of_bytes(&[]), None);
}

#[test]
fn a_file_is_held_while_open_and_through_saves_and_let_go_on_close() {
    let d = Scratch::new();
    let path = d.doc("Quarterly report.docx");
    {
        let mut plain = Session::new(wordcraft_doc::Document::new());
        run(&mut plain, "text.insert", json!({"text": "First"}));
        run(&mut plain, "file.save", json!({"path": path.to_string_lossy()}));
    }
    assert!(!locked(&path), "a session without protection holds nothing");

    let mut s = d.session("Alex Example");
    open(&mut s, &path);
    assert_eq!(locked(&path), LOCKS);
    assert_eq!(owner_of(&path).as_deref(), Some("Alex Example"));
    // This session's own owner file doesn't count as another program's.
    assert_eq!(s.foreign_owner(&path), None);

    // Save replaces the file (temporary file and rename): it is let go of for that, and the new
    // file is held again after.
    run(&mut s, "text.insert", json!({"text": "Second "}));
    let r = run(&mut s, "file.save", json!({}));
    assert_eq!(r["saved"], true);
    assert_eq!(locked(&path), LOCKS, "the saved file is held again");
    assert!(owner(&path).exists());
    let reread = crate::io::open_path_in(&path, None, &s.region()).unwrap().0;
    assert!(reread.plain_text(wordcraft_doc::StoryRef::Body).contains("Second"));

    // Save As: the old file is let go of, the new one held.
    let other = d.doc("Final.docx");
    run(&mut s, "file.saveAs", json!({"path": other.to_string_lossy()}));
    assert!(!locked(&path), "Save As lets go of the old file");
    assert!(!owner(&path).exists());
    assert_eq!(locked(&other), LOCKS);
    assert!(owner(&other).exists());

    // Rename moves the file: allowed although it is held, and held under its new name.
    run(&mut s, "file.rename", json!({"name": "Renamed"}));
    let renamed = d.doc("Renamed.docx");
    assert!(renamed.exists() && !other.exists());
    assert!(!owner(&other).exists());
    assert_eq!(locked(&renamed), LOCKS);
    assert!(owner(&renamed).exists());

    // Closing lets go.
    run(&mut s, "file.closeDocument", json!({"force": true}));
    assert!(!locked(&renamed));
    assert!(!owner(&renamed).exists());
    fs::remove_file(&renamed).expect("a closed document's file can be deleted");
}

#[test]
fn replacing_and_quitting_let_go_and_leave_no_record() {
    let d = Scratch::new();
    let one = d.doc("one.txt");
    let two = d.doc("two.txt");
    fs::write(&one, "One").unwrap();
    fs::write(&two, "Two").unwrap();
    let mut s = d.session("Alex");
    open(&mut s, &one);
    open(&mut s, &two);
    assert_eq!((locked(&one), locked(&two)), (LOCKS, LOCKS));
    assert_eq!(records(&d.record()), 1);
    // A document closed outside a command (the window's own close) is let go of at the next tick.
    let id = s.document_id();
    s.close_document(id).unwrap();
    s.file_guard_tick();
    assert!(!locked(&two) && !owner(&two).exists());
    assert!(owner(&one).exists());
    drop(s);
    assert!(!locked(&one) && !owner(&one).exists(), "quitting lets go of every file");
    assert_eq!(records(&d.record()), 0, "a run that ends removes its record");
}

#[test]
fn a_lock_the_person_set_is_left_alone() {
    let d = Scratch::new();
    let path = d.doc("mine.txt");
    fs::write(&path, "Mine").unwrap();
    if os::set_locked(&path, true).is_err() {
        return; // No flags here: nothing to leave alone.
    }
    let mut s = d.session("Alex");
    open(&mut s, &path);
    assert!(locked(&path));
    run(&mut s, "text.insert", json!({"text": "x"}));
    // The save is refused, as it was before: the file is locked.
    assert_eq!(run(&mut s, "file.save", json!({}))["readOnly"], true, "it counts as read-only: save asks for another file");
    assert!(locked(&path), "a failed save leaves the person's lock");
    run(&mut s, "file.closeDocument", json!({"force": true}));
    assert!(locked(&path), "closing leaves the person's lock");
    drop(s);
    assert!(locked(&path), "quitting leaves the person's lock");
}

#[test]
fn a_crashed_runs_locks_and_owner_files_are_undone_at_start() {
    let d = Scratch::new();
    let path = d.doc("Crashed document.docx");
    fs::write(&path, b"x").unwrap();
    let owner_file = owner(&path);
    fs::write(&owner_file, owner_file_bytes("Alex")).unwrap();
    let flagged = os::set_locked(&path, true).is_ok();
    fs::create_dir_all(d.record()).unwrap();
    let record = json!({"files": [{"path": path, "locked": flagged, "owner": owner_file}]});
    fs::write(d.record().join("1-1.json"), serde_json::to_vec(&record).unwrap()).unwrap();
    // A running copy's record (still locked) is left as it is, and what it holds too.
    let live_doc = d.doc("Live.docx");
    fs::write(&live_doc, b"x").unwrap();
    let live_owner = owner(&live_doc);
    fs::write(&live_owner, owner_file_bytes("Sam")).unwrap();
    let live_path = d.record().join("2-2.json");
    fs::write(&live_path, serde_json::to_vec(&json!({"files": [{"path": live_doc, "owner": live_owner}]})).unwrap()).unwrap();
    let live = OpenOptions::new().read(true).write(true).open(&live_path).unwrap();
    // Another open file description of the same process conflicts with this lock as another
    // process would.
    live.try_lock().unwrap();

    let s = d.session("Alex");
    assert!(!locked(&path), "the crashed run's lock is cleared");
    assert!(!owner_file.exists(), "the crashed run's owner file is removed");
    assert!(!d.record().join("1-1.json").exists());
    assert!(live_owner.exists() && live_path.exists(), "a running copy's record is left");
    drop(s);
    drop(live);
}

#[test]
fn another_programs_owner_file_asks_and_read_only_or_anyway_open_as_told() {
    let d = Scratch::new();
    let path = d.doc("Shared minutes.docx");
    {
        let mut plain = Session::new(wordcraft_doc::Document::new());
        run(&mut plain, "text.insert", json!({"text": "Minutes"}));
        run(&mut plain, "file.save", json!({"path": path.to_string_lossy()}));
    }
    let before = fs::read(&path).unwrap();
    let theirs = owner(&path);
    fs::write(&theirs, owner_file_bytes("Sam Other")).unwrap();
    let mut s = d.session("Alex");

    // Asked first: nothing opens, and the window is asked to say who has it.
    let r = open(&mut s, &path);
    assert_eq!(r["opened"], false);
    assert_eq!(r["inUse"]["by"], "Sam Other");
    assert!(s.path.is_none());
    assert!(s.ui_requests.iter().any(|q| q["open"] == "fileInUse" && q["by"] == "Sam Other"));

    // Read-only: opened, nothing held, and Save asks for another file.
    run(&mut s, "file.open", json!({"path": path.to_string_lossy(), "inUse": "readOnly"}));
    assert_eq!(s.path.as_deref(), Some(path.as_path()));
    assert!(s.file_read_only());
    assert!(!locked(&path));
    assert_eq!(owner_of(&path).as_deref(), Some("Sam Other"));
    run(&mut s, "text.insert", json!({"text": "Edit "}));
    let r = run(&mut s, "file.save", json!({}));
    assert_eq!((r["saved"].as_bool(), r["readOnly"].as_bool()), (Some(false), Some(true)));
    assert_eq!(fs::read(&path).unwrap(), before, "the other program's file is untouched");
    assert!(s.run("file.save", &json!({"ifUnchanged": true})).is_err(), "AutoSave doesn't write it either");
    // Saved as another file, it is an ordinary document again.
    let copy = d.doc("My minutes.docx");
    run(&mut s, "file.saveAs", json!({"path": copy.to_string_lossy()}));
    assert!(!s.file_read_only());
    assert_eq!(locked(&copy), LOCKS);
    run(&mut s, "file.closeDocument", json!({"force": true}));

    // Anyway: opened, but the other program keeps its owner file and can still save.
    run(&mut s, "file.open", json!({"path": path.to_string_lossy(), "inUse": "anyway"}));
    assert!(!s.file_read_only());
    assert!(!locked(&path));
    assert_eq!(owner_of(&path).as_deref(), Some("Sam Other"));
    run(&mut s, "file.closeDocument", json!({"force": true}));
    assert!(theirs.exists(), "another program's owner file is never removed");
}

#[test]
fn a_read_only_folder_opens_without_an_owner_file() {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let d = Scratch::new();
        let path = d.doc("notes.txt");
        fs::write(&path, "Notes").unwrap();
        let folder = d.0.join("docs");
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
        // Root writes anyway: nothing to check then.
        let writable = fs::write(folder.join("probe"), "").is_ok();
        let mut s = d.session("Alex");
        let r = open(&mut s, &path);
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(r["alreadyOpen"], false);
        assert_eq!(s.path.as_deref(), Some(path.as_path()));
        if !writable {
            assert!(!owner(&path).exists());
        }
    }
}

#[test]
fn a_file_that_goes_while_open_marks_the_document_unsaved_and_save_puts_it_back() {
    let d = Scratch::new();
    let path = d.doc("Gone soon.txt");
    fs::write(&path, "Text").unwrap();
    let mut s = d.session("Alex");
    open(&mut s, &path);
    s.file_guard_tick();
    assert!(!s.file_missing() && !s.dirty);
    assert!(s.file_guard_wait().is_some());

    // Deleted anyway (a drive without flags, or the lock cleared first).
    let _ = os::set_locked(&path, false);
    fs::remove_file(&path).unwrap();
    // The next look, a poll interval on.
    s.file_guards.as_mut().unwrap().last_poll = None;
    s.file_guard_tick();
    assert!(s.file_missing());
    assert!(s.dirty, "the document is marked unsaved, so closing asks");

    // Save writes it back, and it is held again.
    let r = run(&mut s, "file.save", json!({}));
    assert_eq!(r["saved"], true);
    assert!(path.exists());
    assert!(!s.file_missing());
    assert_eq!(locked(&path), LOCKS);
}

#[test]
fn a_parked_documents_file_that_goes_marks_that_document_unsaved() {
    let d = Scratch::new();
    let one = d.doc("one.txt");
    let two = d.doc("two.txt");
    fs::write(&one, "One").unwrap();
    fs::write(&two, "Two").unwrap();
    let mut s = d.session("Alex");
    open(&mut s, &one);
    let first = s.document_id();
    open(&mut s, &two);
    let _ = os::set_locked(&one, false);
    fs::remove_file(&one).unwrap();
    s.file_guards.as_mut().unwrap().last_poll = None;
    s.file_guard_tick();
    assert!(!s.file_missing(), "the shown document's file is still there");
    assert!(s.document_dirty(first));
    s.activate(first).unwrap();
    assert!(s.file_missing());
}

#[test]
fn a_template_saved_over_its_own_file_is_let_go_of_and_held_again() {
    let d = Scratch::new();
    let path = d.doc("Letterhead.dotx");
    {
        let mut plain = Session::new(wordcraft_doc::Document::new());
        run(&mut plain, "text.insert", json!({"text": "Head"}));
        run(&mut plain, "file.saveTemplate", json!({"path": path.to_string_lossy()}));
    }
    let mut s = d.session("Alex");
    open(&mut s, &path);
    assert_eq!(locked(&path), LOCKS);
    run(&mut s, "text.insert", json!({"text": "New "}));
    run(&mut s, "file.saveTemplate", json!({"path": path.to_string_lossy()}));
    assert_eq!(locked(&path), LOCKS, "held again after the template is written over it");
    assert!(owner(&path).exists());
}

/// Another program writes the file while it is open here: the lock is cleared first, as on a
/// drive that keeps none.
fn write_outside(path: &Path, text: &str) {
    let _ = os::set_locked(path, false);
    fs::write(path, text).unwrap();
}

fn look_again(s: &mut Session) {
    s.file_guards.as_mut().unwrap().last_poll = None;
    s.file_guard_tick();
}

fn type_text(s: &mut Session, text: &str) {
    run(s, "text.insert", json!({"text": text}));
}

#[test]
fn a_save_over_a_file_changed_elsewhere_asks_and_writes_nothing() {
    let d = Scratch::new();
    let path = d.doc("Trip letter.txt");
    fs::write(&path, "First").unwrap();
    let mut s = d.session("Alex");
    open(&mut s, &path);
    look_again(&mut s);
    assert!(!s.file_changed());
    type_text(&mut s, "Mine ");
    write_outside(&path, "Theirs, longer");
    // Even before the change has been noticed, the save itself looks.
    let r = run(&mut s, "file.save", json!({}));
    assert_eq!((r["saved"].as_bool(), r["changed"].as_bool()), (Some(false), Some(true)));
    assert!(s.ui_requests.iter().any(|q| q["open"] == "fileChanged"));
    assert_eq!(fs::read_to_string(&path).unwrap(), "Theirs, longer");
    assert!(s.dirty);
    look_again(&mut s);
    assert!(s.file_changed() && s.file_modified().is_some());
    // AutoSave writes nothing either.
    assert!(s.run("file.save", &json!({"ifUnchanged": true})).is_err());

    let r = run(&mut s, "file.settleChange", json!({"keep": "mine"}));
    assert_eq!(r["saved"], true);
    assert!(fs::read_to_string(&path).unwrap().contains("Mine First"));
    assert!(!s.file_changed());
    look_again(&mut s);
    assert!(!s.file_changed() && !s.dirty);
    assert_eq!(run(&mut s, "file.save", json!({}))["saved"], true, "the next save has nothing to ask");
}

#[test]
fn keeping_both_saves_beside_the_changed_file_under_a_free_name() {
    let d = Scratch::new();
    let path = d.doc("Trip letter.txt");
    fs::write(&path, "First").unwrap();
    fs::write(d.doc("Trip letter (my version).txt"), "Older copy").unwrap();
    let mut s = d.session("Alex");
    open(&mut s, &path);
    type_text(&mut s, "Mine ");
    write_outside(&path, "Theirs, longer");
    let r = run(&mut s, "file.settleChange", json!({"keep": "both"}));
    let copy = d.doc("Trip letter (my version) 2.txt");
    assert_eq!(r["path"].as_str().map(PathBuf::from), Some(copy.clone()));
    assert_eq!(fs::read_to_string(&path).unwrap(), "Theirs, longer");
    assert_eq!(fs::read_to_string(d.doc("Trip letter (my version).txt")).unwrap(), "Older copy");
    assert!(fs::read_to_string(&copy).unwrap().contains("Mine First"));
    assert_eq!(s.path.as_deref(), Some(copy.as_path()), "the document goes on in its own file");
    look_again(&mut s);
    assert!(!s.file_changed() && !s.dirty);
    assert!(!os::is_locked(&path), "theirs is let go of");
}

#[test]
fn opening_their_version_keeps_my_unsaved_changes_open() {
    let d = Scratch::new();
    let path = d.doc("Trip letter.txt");
    fs::write(&path, "First").unwrap();
    let mut s = d.session("Alex");
    open(&mut s, &path);
    let mine = s.document_id();
    type_text(&mut s, "Mine ");
    write_outside(&path, "Theirs, longer");
    let r = run(&mut s, "file.settleChange", json!({"keep": "theirs"}));
    assert_eq!(r["mine"], "Trip letter (my version)");
    assert_eq!(s.path.as_deref(), Some(path.as_path()));
    assert!(s.doc.plain_text(wordcraft_doc::StoryRef::Body).contains("Theirs, longer") && !s.dirty);
    look_again(&mut s);
    assert!(!s.file_changed());
    s.activate(mine).unwrap();
    assert!(s.doc.plain_text(wordcraft_doc::StoryRef::Body).contains("Mine First") && s.dirty);
    assert_eq!((s.path.clone(), s.file_name.as_deref()), (None, Some("Trip letter (my version)")));

    // With nothing unsaved, the file is read again in place.
    drop(s);
    let mut s = d.session("Alex");
    open(&mut s, &path);
    write_outside(&path, "Newer still, and longer");
    let r = run(&mut s, "file.settleChange", json!({"keep": "theirs"}));
    assert!(r["mine"].is_null());
    assert_eq!(s.documents().len(), 1);
    assert!(s.doc.plain_text(wordcraft_doc::StoryRef::Body).contains("Newer still"));
}

#[test]
fn their_version_that_cannot_be_read_leaves_the_document_as_it_was() {
    let d = Scratch::new();
    let path = d.doc("Trip letter.docx");
    let mut s = d.session("Alex");
    type_text(&mut s, "Mine");
    run(&mut s, "file.save", json!({"path": path.to_string_lossy()}));
    type_text(&mut s, " and more");
    write_outside(&path, "not a Word file");
    assert!(s.run("file.settleChange", &json!({"keep": "theirs"})).is_err());
    assert_eq!(s.path.as_deref(), Some(path.as_path()));
    assert!(s.dirty && s.documents().len() == 1);
}

#[cfg(unix)]
#[test]
fn a_read_only_file_is_known_when_opened_and_never_written_to() {
    use std::os::unix::fs::PermissionsExt;
    let d = Scratch::new();
    let path = d.doc("Policy.txt");
    fs::write(&path, "Policy").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    let mut s = d.session("Alex");
    open(&mut s, &path);
    assert!(s.file_protected());
    type_text(&mut s, "Mine ");
    let r = run(&mut s, "file.save", json!({}));
    assert_eq!((r["saved"].as_bool(), r["readOnly"].as_bool()), (Some(false), Some(true)));
    assert!(s.ui_requests.iter().any(|q| q["open"] == "fileProtected"));
    assert!(s.run("file.save", &json!({"ifUnchanged": true})).is_err(), "AutoSave writes nothing");
    assert!(s.run("file.save", &json!({"path": path.to_string_lossy(), "copy": true})).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "Policy");
    look_again(&mut s);
    assert!(s.file_protected(), "still so while it is held here");

    run(&mut s, "file.saveAs", json!({"path": d.doc("Policy copy.txt").to_string_lossy()}));
    assert_eq!(fs::read_to_string(&path).unwrap(), "Policy");

    // Opened again once it may be written to, it is an ordinary file.
    drop(s);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    let mut s = d.session("Alex");
    open(&mut s, &path);
    assert!(!s.file_protected());

    // With nothing held (the command line), a read-only file is refused too.
    drop(s);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    let mut s = Session::new(wordcraft_doc::Document::new());
    open(&mut s, &path);
    let e = s.run("file.save", &json!({})).unwrap_err().to_string();
    assert!(e.contains("read-only"), "{e}");
    assert_eq!(fs::read_to_string(&path).unwrap(), "Policy");
}
