//! Reading the service's answer. Replies are checked against the text that was sent, so a
//! suggestion about words that are not in the document never reaches the page.

use crate::{Error, Outcome, Request, Target, Task, Work};

/// What a Check suggestion is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Spelling,
    Grammar,
    Clearer,
    /// Anything else the writer asked for.
    Edit,
    /// A missing or wrong punctuation mark.
    Punctuation,
    /// A capital that is missing or out of place.
    Capital,
}

impl Kind {
    /// An idea about the wording, not a mistake: the writer looks at these only if they want to.
    pub fn optional(self) -> bool {
        self == Self::Clearer
    }
}

/// Assist: replace `original`, which is in the text at least once, with `replacement`. The
/// suggestions in one answer never overlap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub kind: Kind,
    pub original: String,
    pub replacement: String,
    pub why: String,
}

/// Coach: a note about the writer's own words. There is deliberately nowhere to put new wording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fix {
    pub title: String,
    pub note: String,
    /// Words copied from the writing, or empty when the service quoted something that is not there.
    pub quote: String,
    /// The kind of problem, for the Coach's memory. Other when the reply named none on the list.
    pub area: crate::memory::Area,
}

/// The reply to `request`, parsed and checked.
pub fn parse(request: &Request, reply: &str) -> Result<Outcome, Error> {
    let reply = reply.trim();
    match &request.task {
        Task::Check => Ok(Outcome::Suggestions(suggestions(&request.text, reply)?.0)),
        Task::Shorten | Task::Plainer => non_empty(reply).map(|t| Outcome::Rewrite(unwrap_text(t))),
        Task::WriteUp(_) | Task::Ask(_) => non_empty(reply).map(|t| Outcome::Text(unwrap_text(t))),
        Task::Instruct { target, .. } => work(request, *target, reply).map(Outcome::Work),
        Task::Feedback(_) => Ok(Outcome::Fixes(fixes(&request.text, reply)?)),
        Task::Retone { fixes: before, .. } => Ok(Outcome::Fixes(retoned(before, reply)?)),
        Task::Grow { .. } => non_empty(reply).map(|t| Outcome::Question(first_line(t))),
        Task::LessonPack { .. } => crate::pack::Pack::parse(reply).map(Outcome::Pack).ok_or_else(|| Error::BadReply("not a lesson pack".to_owned())),
        Task::Ping => non_empty(reply).map(|_| Outcome::Connected),
    }
}

/// An instruction's reply: `<answer>`, `<changes>`, `<rewrite>` and `<draft>`, one after another.
/// A reply with none of them, or with one left open, is a bad reply, so half an answer never
/// becomes a change to the text. Words outside the tags are ignored.
fn work(request: &Request, target: Target, reply: &str) -> Result<Work, Error> {
    let mut out = Work::default();
    let mut found = false;
    let mut rest = reply;
    // The first tag to open, and then what follows its end: a tag named inside another is text.
    while let Some((at, tag)) = ["answer", "changes", "rewrite", "draft"].iter().filter_map(|t| Some((rest.find(&format!("<{t}>"))?, *t))).min() {
        let body = &rest[at + tag.len() + 2..];
        let close = format!("</{tag}>");
        let end = body.find(&close).ok_or_else(|| Error::BadReply("unfinished".to_owned()))?;
        let inner = body[..end].trim();
        rest = &body[end + close.len()..];
        if inner.is_empty() {
            continue;
        }
        found = true;
        match tag {
            "answer" if out.say.is_empty() => out.say = unwrap_text(inner),
            "changes" => (out.changes, out.missed) = suggestions(&request.text, inner)?,
            // An empty document has nothing to rewrite: what came is something new.
            "rewrite" if target != Target::Blank => out.rewrite = Some(unwrap_text(inner)),
            "rewrite" | "draft" => out.draft = Some(without_empty_lines(&unwrap_text(inner))),
            _ => {}
        }
    }
    if !found {
        return Err(Error::BadReply("no answer".to_owned()));
    }
    // One kind of change at a time: separate changes are the easier to check.
    if !out.changes.is_empty() {
        out.rewrite = None;
    }
    Ok(out)
}

/// Each empty line would become an empty paragraph on the page.
fn without_empty_lines(text: &str) -> String {
    text.lines().map(str::trim_end).filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n")
}

fn non_empty(reply: &str) -> Result<&str, Error> {
    if reply.is_empty() { Err(Error::BadReply("empty".to_owned())) } else { Ok(reply) }
}

/// The reply without the tags the prompt used, in case the service echoed them.
fn unwrap_text(reply: &str) -> String {
    let inner = reply.strip_prefix("<text>").unwrap_or(reply);
    inner.strip_suffix("</text>").unwrap_or(inner).trim().to_owned()
}

fn first_line(reply: &str) -> String {
    reply.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default().to_owned()
}

/// The JSON array in `reply`: from its first `[` to its last `]`, so a reply wrapped in a code
/// fence or a sentence still reads.
fn array(reply: &str) -> Result<Vec<serde_json::Value>, Error> {
    let bad = || Error::BadReply("not a list".to_owned());
    let start = reply.find('[').ok_or_else(bad)?;
    let end = reply.rfind(']').filter(|end| *end > start).ok_or_else(bad)?;
    serde_json::from_str(&reply[start..=end]).map_err(|_| bad())
}

fn field(item: &serde_json::Value, name: &str) -> String {
    item.get(name).and_then(serde_json::Value::as_str).unwrap_or_default().trim().to_owned()
}

/// The changes in `reply` that fit `text`, and how many did not.
fn suggestions(text: &str, reply: &str) -> Result<(Vec<Suggestion>, usize), Error> {
    let mut out: Vec<Suggestion> = Vec::new();
    let mut missed = 0;
    // Where each kept suggestion sits in the text, as the panel will find it: the first match.
    let mut taken: Vec<std::ops::Range<usize>> = Vec::new();
    for item in array(reply)?.iter().flat_map(by_paragraph) {
        let kind = match field(&item, "kind").to_lowercase().as_str() {
            "spelling" => Kind::Spelling,
            "grammar" => Kind::Grammar,
            "punctuation" => Kind::Punctuation,
            "capital" => Kind::Capital,
            "edit" => Kind::Edit,
            _ => Kind::Clearer,
        };
        let (original, replacement) = (field(&item, "original"), field(&item, "replacement"));
        // Words that are not in the text cannot be replaced, and a change to nothing is no change.
        if original.is_empty() || original == replacement {
            continue;
        }
        // A change is found and made inside one paragraph.
        let Some(start) = text.find(&original).filter(|_| !original.contains('\n')) else {
            missed += 1;
            continue;
        };
        let replacement = same_apostrophes(text, &replacement);
        let (original, replacement, start) = take_space_before(text, original, replacement, start);
        let span = start..start + original.len();
        // Two suggestions about the same words cannot both be accepted: the first one wins.
        if taken.iter().any(|t| t.start < span.end && span.start < t.end) {
            missed += 1;
            continue;
        }
        taken.push(span);
        out.push(Suggestion { kind, original, replacement, why: field(&item, "why") });
    }
    Ok((out, missed))
}

/// A change that runs over several paragraphs as one change for each, when it keeps them apart.
fn by_paragraph(item: &serde_json::Value) -> Vec<serde_json::Value> {
    let (original, replacement) = (field(item, "original"), field(item, "replacement"));
    let (before, after): (Vec<&str>, Vec<&str>) = (original.lines().collect(), replacement.lines().collect());
    if before.len() < 2 || before.len() != after.len() {
        return vec![item.clone()];
    }
    before
        .into_iter()
        .zip(after)
        .map(|(before, after)| serde_json::json!({"kind": field(item, "kind"), "why": field(item, "why"), "original": before, "replacement": after}))
        .collect()
}

/// A replacement in the text's own apostrophes: a text written with curly ones gets curly ones,
/// so "Its" becomes "It’s" and not "It's".
fn same_apostrophes(text: &str, replacement: &str) -> String {
    if !text.contains('\u{2019}') || text.contains('\'') {
        return replacement.to_owned();
    }
    let chars: Vec<char> = replacement.chars().collect();
    let mut out = String::with_capacity(replacement.len());
    for (i, &c) in chars.iter().enumerate() {
        let between_letters = i > 0 && chars[i - 1].is_alphabetic() && chars.get(i + 1).is_some_and(|n| n.is_alphabetic());
        out.push(if c == '\'' && between_letters { '\u{2019}' } else { c });
    }
    out
}

/// A replacement that starts with punctuation, such as ". Nobody" for "and nobody", would leave
/// a space before the full stop. The space before the original goes with it, so the result reads
/// "March. Nobody" and not "March . Nobody".
fn take_space_before(text: &str, original: String, replacement: String, start: usize) -> (String, String, usize) {
    let starts_with_stop = replacement.starts_with(['.', ',', ';', ':', '!', '?']) && !original.starts_with(['.', ',', ';', ':', '!', '?']);
    let space = text[..start].chars().next_back().filter(|c| *c == ' ');
    match (starts_with_stop, space) {
        (true, Some(space)) => {
            let start = start - space.len_utf8();
            (text[start..start + space.len_utf8() + original.len()].to_owned(), replacement, start)
        }
        _ => (original, replacement, start),
    }
}

/// The notes `before`, reworded by `reply`. The problems cannot change: the reply must word the
/// same number of notes, and each keeps its quote, so it is pinned to the same words. A note the
/// reply leaves empty keeps its old wording.
fn retoned(before: &[Fix], reply: &str) -> Result<Vec<Fix>, Error> {
    let items = array(reply)?;
    if items.len() != before.len() {
        return Err(Error::BadReply("a different number of notes".to_owned()));
    }
    Ok(before
        .iter()
        .zip(items)
        .map(|(old, item)| {
            let (title, note) = (field(&item, "title"), field(&item, "note"));
            Fix {
                title: if title.is_empty() { old.title.clone() } else { title },
                note: if note.is_empty() { old.note.clone() } else { note },
                quote: old.quote.clone(),
                area: old.area,
            }
        })
        .collect())
}

fn fixes(text: &str, reply: &str) -> Result<Vec<Fix>, Error> {
    let mut out = Vec::new();
    for item in array(reply)?.into_iter().take(3) {
        let (title, note) = (field(&item, "title"), field(&item, "note"));
        if title.is_empty() || note.is_empty() {
            continue;
        }
        let quote = field(&item, "quote");
        let quote = if text.contains(&quote) { quote } else { String::new() };
        let area = crate::memory::Area::parse(&field(&item, "kind"));
        out.push(Fix { title, note, quote, area });
    }
    if out.is_empty() { Err(Error::BadReply("no notes".to_owned())) } else { Ok(out) }
}
