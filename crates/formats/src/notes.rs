//! Footnotes and endnotes in the text formats. Plain text, Markdown and web pages have no notes of
//! their own, so a copy in one of them marks each note's place with its number, `[1]`, and lists
//! the notes at the end. Without this the mark and the note's words were both lost.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use wordcraft_doc::para::{InlineObject, OBJ};
use wordcraft_doc::{Block, CharProps, Document, Paragraph, StoryRef};

/// `doc` with its notes written out as text; the document itself when it has none.
pub fn written_out(doc: &Document) -> Cow<'_, Document> {
    let mut out: Option<Document> = None;
    // The number of each note in the text, in reading order; a note referred to twice has one.
    let mut numbers: HashMap<u32, String> = HashMap::new();
    let mut listed: Vec<(String, u32)> = Vec::new();
    for path in doc.para_paths(StoryRef::Body) {
        let Some(p) = doc.para(StoryRef::Body, &path) else { continue };
        if !p.objects.iter().any(|o| matches!(o, InlineObject::NoteRef { .. })) {
            continue;
        }
        let mut marks: Vec<(usize, String, CharProps)> = Vec::new();
        for ((at, _), object) in p.text.char_indices().filter(|(_, c)| *c == OBJ).zip(p.objects.iter()) {
            let InlineObject::NoteRef { id, custom, .. } = object else { continue };
            let mark = numbers.entry(*id).or_insert_with(|| {
                let mark = if custom.trim().is_empty() { (listed.len() + 1).to_string() } else { custom.trim().to_string() };
                listed.push((mark.clone(), *id));
                mark
            });
            marks.push((at, format!("[{mark}]"), CharProps { style: None, ..p.props_of_char(at).clone() }));
        }
        let new = out.get_or_insert_with(|| doc.clone());
        let Ok(para) = new.para_mut(StoryRef::Body, &path) else { continue };
        // From the end, so the places before stay where they are.
        for (at, mark, props) in marks.into_iter().rev() {
            if para.delete(at, at + OBJ.len_utf8()).is_ok() {
                let _ = para.insert_text(at, &mark, &props);
            }
        }
        para.touch();
    }
    let Some(mut out) = out else { return Cow::Borrowed(doc) };
    let mut add = |p: Paragraph| out.body.push(Arc::new(Block::Para(p)));
    add(Paragraph::with_text("Notes", CharProps { bold: Some(true), ..CharProps::default() }));
    for (mark, id) in listed {
        let words = doc.plain_text(StoryRef::Part(id)).split_whitespace().collect::<Vec<_>>().join(" ");
        add(Paragraph::with_text(&format!("[{mark}] {words}"), CharProps::default()));
    }
    Cow::Owned(out)
}
