//! What a document holds that its file's format can't: Word keeps everything, other formats don't.
//! The app says so while the person can still choose, on opening the Save As answer and in a bar
//! once the document has something its own file will drop.
//!
//! [`lost`] answers from a table of what each writer leaves out. The table is held to the
//! writers by a test that saves and reopens one document of each kind.

use wordcraft_doc::{Block, Blocks, Document, InlineObject, Paragraph};

/// Something a format may not keep.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kept {
    Headers,
    Notes,
    Comments,
    TrackedChanges,
    Pictures,
    Tables,
    NestedTables,
    Equations,
    Controls,
    /// Bold, italic, underline, links.
    Emphasis,
    /// Fonts, sizes, colours and highlighting.
    Look,
}

impl Kept {
    pub const ALL: [Kept; 11] = [
        Kept::Headers,
        Kept::Notes,
        Kept::Comments,
        Kept::TrackedChanges,
        Kept::Pictures,
        Kept::Tables,
        Kept::NestedTables,
        Kept::Equations,
        Kept::Controls,
        Kept::Emphasis,
        Kept::Look,
    ];
}

/// What the writer for file extension `ext` leaves out; nothing for a format that keeps the
/// document, or one that isn't a document's own file (a PDF, a page image).
fn left_out(ext: &str) -> &'static [Kept] {
    use Kept::*;
    match ext {
        "rtf" => &[Headers, NestedTables, Equations, Controls],
        "odt" | "ott" | "fodt" => &[],
        "md" | "markdown" => &[Headers, Notes, Comments, TrackedChanges, Pictures, NestedTables, Equations, Controls, Look],
        "html" | "htm" => &[Headers, Notes, Comments, TrackedChanges, Controls],
        "txt" | "text" => &[Headers, Notes, Comments, TrackedChanges, Pictures, Tables, NestedTables, Equations, Controls, Emphasis, Look],
        _ => &[],
    }
}

/// What `doc` holds that a file called `name` wouldn't, in the order a person is told.
pub fn lost(doc: &Document, name: &str) -> Vec<Kept> {
    let ext = std::path::Path::new(name).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let out = left_out(&ext);
    if out.is_empty() {
        return Vec::new();
    }
    let has = held(doc);
    // A table inside a table goes with the tables.
    out.iter().copied().filter(|k| has.contains(k) && !(*k == Kept::NestedTables && out.contains(&Kept::Tables))).collect()
}

/// Everything of [`Kept`] that `doc` holds.
fn held(doc: &Document) -> Vec<Kept> {
    let mut seen = Seen::default();
    seen.blocks(&doc.body, 0);
    for (_, section) in doc.sections() {
        for set in [&section.headers, &section.footers] {
            for id in [set.default, set.first, set.even].into_iter().flatten() {
                if doc.parts.get(&id).is_some_and(|part| part.blocks.iter().any(|b| b.as_para().is_none_or(|p| !p.text.trim().is_empty()))) {
                    seen.add(Kept::Headers);
                }
            }
        }
    }
    if !doc.comments.is_empty() {
        seen.add(Kept::Comments);
    }
    seen.0
}

#[derive(Default)]
struct Seen(Vec<Kept>);

impl Seen {
    fn add(&mut self, k: Kept) {
        if !self.0.contains(&k) {
            self.0.push(k);
        }
    }

    fn blocks(&mut self, blocks: &Blocks, depth: usize) {
        for b in blocks {
            match &**b {
                Block::Para(p) => self.para(p),
                Block::Table(t) => {
                    self.add(if depth == 0 { Kept::Tables } else { Kept::NestedTables });
                    // Deeper than this is a table inside a table already.
                    if depth < 2 {
                        t.rows.iter().flat_map(|r| &r.cells).for_each(|c| self.blocks(&c.blocks, depth + 1));
                    }
                }
            }
        }
    }

    fn para(&mut self, p: &Paragraph) {
        for o in &p.objects {
            match o {
                InlineObject::NoteRef { .. } => self.add(Kept::Notes),
                InlineObject::Equation { .. } => self.add(Kept::Equations),
                InlineObject::ControlStart { .. } => self.add(Kept::Controls),
                o if o.is_drawing() => self.add(Kept::Pictures),
                _ => {}
            }
        }
        for r in &p.runs {
            let c = &r.props;
            if c.ins.is_some() || c.del.is_some() {
                self.add(Kept::TrackedChanges);
            }
            if c.bold == Some(true) || c.italic == Some(true) || c.underline.is_some() || c.link.is_some() {
                self.add(Kept::Emphasis);
            }
            if c.font.is_some() || c.size.is_some() || c.color.is_some() || c.highlight.is_some() {
                self.add(Kept::Look);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Session;
    use serde_json::json;

    /// A document that holds `k`, made with the app's own commands.
    fn with(k: Kept) -> Document {
        let mut s = Session::new(Document::new());
        let mut run = |id: &str, v: serde_json::Value| {
            s.run(id, &v).unwrap_or_else(|e| panic!("{k:?} {id}: {e}"));
        };
        run("text.insert", json!({"text": "Some words"}));
        match k {
            Kept::Headers => run("insert.header", json!({"text": "At the top"})),
            Kept::Notes => run("references.footnote", json!({"text": "The note"})),
            Kept::Comments => {
                run("select.all", json!({}));
                run("review.newComment", json!({"text": "Why?"}));
            }
            Kept::TrackedChanges => {
                run("review.trackChanges", json!({"value": true}));
                run("text.insert", json!({"text": " added"}));
            }
            Kept::Pictures => {
                const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
                run("insert.picture", json!({"data": PNG}));
            }
            Kept::Tables => run("insert.table", json!({"rows": 2, "cols": 2})),
            Kept::NestedTables => {
                run("insert.table", json!({"rows": 1, "cols": 1}));
                run("insert.table", json!({"rows": 1, "cols": 1}));
            }
            Kept::Equations => run("insert.equation", json!({"linear": "x^2", "edit": false})),
            Kept::Controls => run("developer.checkBox", json!({})),
            Kept::Emphasis => {
                run("select.all", json!({}));
                run("format.bold", json!({}));
            }
            Kept::Look => {
                run("select.all", json!({}));
                run("format.size", json!({"size": 24}));
            }
        }
        assert!(held(&s.doc).contains(&k), "{k:?} isn't in the document made for it: {:?}", held(&s.doc));
        s.doc
    }

    #[test]
    fn what_each_format_leaves_out_is_what_its_files_really_lack() {
        let mut wrong = Vec::new();
        for k in Kept::ALL {
            let doc = with(k);
            for ext in ["docx", "odt", "rtf", "md", "html", "txt"] {
                let name = format!("a.{ext}");
                let bytes = crate::io::save_bytes(&name, &doc).unwrap();
                let back = crate::io::open_bytes(&name, &bytes).unwrap();
                let goes = !held(&back).contains(&k);
                if goes != left_out(ext).contains(&k) {
                    wrong.push(format!("{ext}: {k:?} {}", if goes { "goes" } else { "stays" }));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn only_what_the_document_has_is_named() {
        let plain = Document::from_text("Words");
        for ext in ["rtf", "md", "html", "txt", "docx", "pdf", ""] {
            assert!(lost(&plain, &format!("a.{ext}")).is_empty(), "{ext}");
        }
        assert_eq!(lost(&with(Kept::Headers), "Letter.RTF"), [Kept::Headers]);
        assert!(lost(&with(Kept::Headers), "Letter.docx").is_empty());
    }
}
