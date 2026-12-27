//! Tells the person when the document holds something its file's format can't keep
//! ([`wordcraft_engine::format_loss`]): a bar once such a thing is added to an open RTF, Markdown,
//! web page or plain text file, and the words of the question Save As asks.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use wordcraft_engine::format_loss::{self, Kept};

use crate::WordApp;

/// How often a changed document is looked through again: typing in a long one isn't slowed.
const LOOK: Duration = Duration::from_secs(1);

/// What one open document's file can't keep.
pub(crate) struct Watch {
    path: PathBuf,
    rev: u64,
    at: Instant,
    /// What was there when the file was opened or first saved in this format: known, or asked.
    known: Vec<Kept>,
    /// What has been added since.
    pub(crate) added: Vec<Kept>,
}

pub(crate) type Watches = HashMap<u64, Watch>;

/// Per frame, for the shown document.
pub(crate) fn tick(app: &mut WordApp, ctx: &egui::Context) {
    let id = app.session.document_id();
    let session = &app.session;
    app.format_watch.retain(|doc, _| session.is_open(*doc));
    let Some(path) = app.session.path.clone() else {
        app.format_watch.remove(&id);
        return;
    };
    let (rev, now) = (app.session.rev(), Instant::now());
    let look = || format_loss::lost(&app.session.doc, &path.to_string_lossy());
    match app.format_watch.get_mut(&id) {
        Some(w) if w.path == path => {
            if w.rev == rev {
                return;
            }
            let wait = LOOK.saturating_sub(now.duration_since(w.at));
            if !wait.is_zero() {
                ctx.request_repaint_after(wait);
                return;
            }
            (w.rev, w.at) = (rev, now);
            w.added = look().into_iter().filter(|k| !w.known.contains(k)).collect();
        }
        _ => {
            let known = look();
            app.format_watch.insert(id, Watch { path, rev, at: now, known, added: Vec::new() });
        }
    }
}

/// What has been added to the shown document that its file can't keep.
pub(crate) fn added(app: &WordApp) -> &[Kept] {
    app.format_watch.get(&app.session.document_id()).map_or(&[], |w| &w.added)
}

fn name(k: Kept) -> &'static str {
    match k {
        Kept::Headers => tl!("Headers and footers"),
        Kept::Notes => tl!("Footnotes and endnotes (their words go at the end)"),
        Kept::Comments => tl!("Comments"),
        Kept::TrackedChanges => tl!("Tracked changes"),
        Kept::Pictures => tl!("Pictures and shapes"),
        Kept::Tables => tl!("Tables"),
        Kept::NestedTables => tl!("Tables inside tables"),
        Kept::Equations => tl!("Equations"),
        Kept::Controls => tl!("Check boxes, lists and other form controls"),
        Kept::Emphasis => tl!("Bold, italic, underline and links"),
        Kept::Look => tl!("Fonts, sizes and colours"),
    }
}

/// The things of `lost`, as a person names them.
pub(crate) fn names(lost: &[Kept]) -> Vec<String> {
    lost.iter().map(|k| name(*k).to_string()).collect()
}

/// The format of file `path` in the words around it: the bar's title, the question's, and its name.
pub(crate) fn format(path: &Path) -> (&'static str, &'static str, &'static str) {
    match path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).as_deref() {
        Some("rtf") => (tl!("This is an RTF file."), tl!("An RTF file can't hold everything here"), "RTF"),
        Some("md" | "markdown") => (tl!("This is a Markdown file."), tl!("A Markdown file can't hold everything here"), "Markdown"),
        Some("htm" | "html") => (tl!("This is a web page."), tl!("A web page can't hold everything here"), tl!("web page")),
        _ => (tl!("This is a plain text file."), tl!("A plain text file can't hold everything here"), tl!("plain text")),
    }
}

/// Saves the document as a Word file beside its own, under a name that is free, and goes on in
/// that one. The file it came from stays as it was last saved.
pub(crate) fn change_to_word(app: &mut WordApp) {
    let Some(path) = app.session.path.clone() else { return };
    let Some(word) = word_beside(&path) else { return };
    match app.run("file.save", serde_json::json!({"path": word})) {
        Ok(v) if v.get("saved").and_then(serde_json::Value::as_bool) == Some(true) => {
            let text = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            app.status(crate::i18n::fmt(
                tl!("You are now working in {word}. {name} is still there, without your latest changes."),
                &[("word", &text(&word)), ("name", &text(&path))],
            ));
        }
        Ok(_) => {}
        Err(e) => app.status(e),
    }
}

/// A free `.docx` name for the document at `path`.
pub(crate) fn word_beside(path: &Path) -> Option<PathBuf> {
    let stem = path.file_stem()?.to_string_lossy().to_string();
    wordcraft_engine::io::free_name(&path.with_extension("docx"), &stem)
}
