//! The files this app opened or saved, listed for Gradespace Suite's Home page.
//!
//! Suite can't look inside each app, so every Gradespace app keeps one small list beside the
//! suite's shared record: `Gradespace/recent/<app>.json`, newest first, each file with the time it
//! was last used. It follows the app's own recent list, so a file taken off that list leaves this
//! one too. It stays on this computer. Without a folder (tests, the web) nothing is written.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// This app's name in Suite's catalog.
const APP: &str = "write";
/// How many files the list keeps.
const MAX: usize = 50;

/// What is known between passes.
#[derive(Default)]
pub(crate) struct State {
    folder: Option<PathBuf>,
    /// The recent list as it was last written, and whether it has been written at all.
    seen: Vec<String>,
    written: bool,
    /// The file in use at the last pass.
    current: Option<String>,
    /// The file in use was opened or saved since the list was written.
    used: bool,
}

impl State {
    /// Keeps the list beside the suite's shared record.
    pub(crate) fn beside(&mut self, record: &Path) {
        self.folder = record.parent().map(|folder| folder.join("recent"));
    }

    /// The file in use was saved again.
    pub(crate) fn saved(&mut self) {
        self.used = true;
    }

    /// Notes the file in use; gives it back when it is another one than at the last pass.
    pub(crate) fn moved_to(&mut self, current: Option<&str>) -> Option<String> {
        if self.current.as_deref() == current {
            return None;
        }
        self.current = current.map(str::to_owned);
        self.used = self.current.is_some();
        self.current.clone()
    }

    /// Writes the list when `files` (the app's recent list, newest first) changed or the file in
    /// use was opened or saved. A list that can't be written is tried again at the next change.
    pub(crate) fn sync<'a>(&mut self, files: impl Iterator<Item = &'a str> + Clone, now: i64) {
        let Some(folder) = &self.folder else { return };
        if self.written && !self.used && files.clone().eq(self.seen.iter().map(String::as_str)) {
            return;
        }
        let list = folder.join(format!("{APP}.json"));
        let known = read(&list);
        let used = if self.used { self.current.as_deref() } else { None };
        let times: HashMap<&str, i64> = known.iter().map(|(path, at)| (path.as_str(), *at)).collect();
        let mut rows: Vec<(String, i64)> = Vec::new();
        for path in files.clone() {
            let at = if used == Some(path) {
                now
            } else if let Some(at) = times.get(path) {
                *at
            } else if self.written {
                now
            } else {
                // From before this list was kept: when the file last changed is the nearest time.
                modified(path).unwrap_or(0).min(now)
            };
            rows.push((path.to_owned(), at));
        }
        // Another window of this app, running on its own, may have added files this one never listed.
        for (path, at) in &known {
            if !rows.iter().any(|(p, _)| p == path) && !self.seen.contains(path) {
                rows.push((path.clone(), *at));
            }
        }
        rows.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
        rows.truncate(MAX);
        self.seen = files.map(str::to_owned).collect();
        self.written = true;
        self.used = false;
        let text = Value::Array(rows.iter().map(|(path, at)| json!({"path": path, "at": at})).collect()).to_string();
        // Written beside it and moved into place, so Suite never reads half a list.
        let part = folder.join(format!("{APP}.{}.part", std::process::id()));
        if std::fs::create_dir_all(folder).is_ok() && std::fs::write(&part, text).is_ok() && std::fs::rename(&part, &list).is_err() {
            let _ = std::fs::remove_file(&part);
        }
    }
}

/// The list at `path`; empty when there is none or it can't be read.
fn read(path: &Path) -> Vec<(String, i64)> {
    let rows = std::fs::read(path).ok().and_then(|text| serde_json::from_slice::<Value>(&text).ok());
    let row = |row: &Value| Some((row.get("path")?.as_str()?.to_owned(), row.get("at")?.as_i64()?));
    rows.as_ref().and_then(Value::as_array).map(|rows| rows.iter().filter_map(row).collect()).unwrap_or_default()
}

/// When the file at `path` last changed, in Unix seconds.
fn modified(path: &str) -> Option<i64> {
    let at = std::fs::metadata(path).ok()?.modified().ok()?;
    i64::try_from(at.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs()).ok()
}

impl crate::WordApp {
    /// Keeps the list up to date: after every pass, and once more as the app closes.
    pub fn share_recent(&mut self) {
        if self.recent_share.folder.is_none() {
            return;
        }
        let current = self.session.path.as_deref().and_then(Path::to_str);
        self.recent_share.moved_to(current);
        let now = i64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_secs())).unwrap_or(0);
        self.recent_share.sync(self.ui.recent.iter().map(String::as_str), now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(name: &str) -> (State, PathBuf) {
        let dir = std::env::temp_dir().join(format!("gs-recent-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut state = State::default();
        state.beside(&dir.join("support.txt"));
        (state, dir)
    }
    fn list(dir: &Path) -> Vec<(String, i64)> {
        read(&dir.join(format!("recent/{APP}.json")))
    }
    fn rows(rows: &[(&str, i64)]) -> Vec<(String, i64)> {
        rows.iter().map(|(p, at)| ((*p).to_owned(), *at)).collect()
    }

    #[test]
    fn opening_and_saving_note_the_time_and_removing_takes_it_off() {
        let (mut s, dir) = state("times");
        s.sync(["/gone/old"].into_iter(), 100);
        assert_eq!(list(&dir), rows(&[("/gone/old", 0)]), "a file from before the list has no better time");
        assert_eq!(s.moved_to(Some("/a")), Some("/a".to_owned()));
        s.sync(["/a", "/gone/old"].into_iter(), 200);
        assert_eq!(list(&dir), rows(&[("/a", 200), ("/gone/old", 0)]));
        assert_eq!(s.moved_to(Some("/a")), None, "the same file is not news");
        s.sync(["/a", "/gone/old"].into_iter(), 300);
        assert_eq!(list(&dir)[0].1, 200, "nothing happened to it");
        s.saved();
        s.sync(["/a", "/gone/old"].into_iter(), 400);
        assert_eq!(list(&dir)[0].1, 400, "a save counts");
        s.sync(["/a"].into_iter(), 500);
        assert_eq!(list(&dir), rows(&[("/a", 400)]), "taken off the app's own list");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_second_run_keeps_the_times_and_another_windows_files() {
        let (mut first, dir) = state("runs");
        first.moved_to(Some("/a"));
        first.sync(["/a"].into_iter(), 100);
        let mut second = State::default();
        second.beside(&dir.join("support.txt"));
        second.moved_to(Some("/b"));
        second.sync(["/b"].into_iter(), 200);
        assert_eq!(list(&dir), rows(&[("/b", 200), ("/a", 100)]));
        first.saved();
        first.sync(["/a"].into_iter(), 300);
        assert_eq!(list(&dir), rows(&[("/a", 300), ("/b", 200)]));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The whole way in the app: a file saved under a new name is listed here and in the app itself.
    #[test]
    fn a_saved_file_is_listed() {
        let (_, dir) = state("app");
        std::fs::create_dir_all(&dir).expect("folder");
        let mut app = crate::WordApp::new(wordcraft_engine::Session::new(wordcraft_doc::Document::new()), crate::Services::default());
        app.set_support_record(dir.join("support.txt"));
        app.share_recent();
        assert_eq!(list(&dir), rows(&[]));
        let path = dir.join("a.docx").to_string_lossy().into_owned();
        app.execute("file.saveAs", json!({"path": path})).expect("saves");
        app.share_recent();
        assert_eq!(list(&dir).iter().map(|(p, _)| p.clone()).collect::<Vec<_>>(), std::slice::from_ref(&path));
        assert!(list(&dir)[0].1 > 1_700_000_000, "with the time it was saved");
        assert_eq!(app.ui.recent, [path]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn without_a_folder_nothing_is_written() {
        let mut s = State::default();
        s.moved_to(Some("/a"));
        s.sync(["/a"].into_iter(), 1);
        assert!(!s.written);
    }
}
