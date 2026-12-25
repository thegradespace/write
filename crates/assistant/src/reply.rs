//! Reading the service's answer. Replies are checked against the text that was sent, so a
//! suggestion about words that are not in the document never reaches the page.

use crate::{Error, Outcome, Request, Target, Task};

/// What a Check suggestion is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Spelling,
    Grammar,
    Clearer,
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
        Task::Check => Ok(Outcome::Suggestions(suggestions(&request.text, reply)?)),
        Task::Shorten | Task::Plainer => non_empty(reply).map(|t| Outcome::Rewrite(unwrap_text(t))),
        Task::WriteUp(_) | Task::Ask(_) => non_empty(reply).map(|t| Outcome::Text(unwrap_text(t))),
        Task::Instruct { target: Target::Blank, .. } => instructed(reply).map(drafted),
        Task::Instruct { .. } => instructed(reply),
        Task::Feedback(_) => Ok(Outcome::Fixes(fixes(&request.text, reply)?)),
        Task::Retone { fixes: before, .. } => Ok(Outcome::Fixes(retoned(before, reply)?)),
        Task::Grow { .. } => non_empty(reply).map(|t| Outcome::Question(first_line(t))),
        Task::LessonPack { .. } => crate::pack::Pack::parse(reply).map(Outcome::Pack).ok_or_else(|| Error::BadReply("not a lesson pack".to_owned())),
        Task::Ping => non_empty(reply).map(|_| Outcome::Connected),
    }
}

/// An instruction's reply: `<rewrite>…</rewrite>` or `<answer>…</answer>`, whichever comes
/// first. Anything else, an unclosed tag or an empty one is a bad reply, so a half-read answer
/// never becomes a change to the text.
fn instructed(reply: &str) -> Result<Outcome, Error> {
    let at = |tag: &str| reply.find(&format!("<{tag}>"));
    let (tag, start) = match (at("rewrite"), at("answer")) {
        (Some(r), Some(a)) if a < r => ("answer", a),
        (Some(r), _) => ("rewrite", r),
        (None, Some(a)) => ("answer", a),
        (None, None) => return Err(Error::BadReply("neither a rewrite nor an answer".to_owned())),
    };
    let body = &reply[start + tag.len() + 2..];
    let end = body.find(&format!("</{tag}>")).ok_or_else(|| Error::BadReply("unfinished".to_owned()))?;
    let inner = non_empty(body[..end].trim())?;
    Ok(if tag == "rewrite" { Outcome::Rewrite(unwrap_text(inner)) } else { Outcome::Text(unwrap_text(inner)) })
}

/// Something new for an empty line. There was no text to rewrite, so it is always text to insert,
/// and its empty lines go: each would become an empty paragraph on the page.
fn drafted(outcome: Outcome) -> Outcome {
    match outcome {
        Outcome::Rewrite(text) | Outcome::Text(text) => {
            Outcome::Text(text.lines().map(str::trim_end).filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n"))
        }
        other => other,
    }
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

fn suggestions(text: &str, reply: &str) -> Result<Vec<Suggestion>, Error> {
    let mut out: Vec<Suggestion> = Vec::new();
    // Where each kept suggestion sits in the text, as the panel will find it: the first match.
    let mut taken: Vec<std::ops::Range<usize>> = Vec::new();
    for item in array(reply)? {
        let kind = match field(&item, "kind").to_lowercase().as_str() {
            "spelling" => Kind::Spelling,
            "grammar" => Kind::Grammar,
            _ => Kind::Clearer,
        };
        let (original, replacement) = (field(&item, "original"), field(&item, "replacement"));
        // Words that are not in the text cannot be replaced, and a change to nothing is no change.
        if original.is_empty() || original == replacement {
            continue;
        }
        let Some(start) = text.find(&original) else { continue };
        let replacement = same_apostrophes(text, &replacement);
        let (original, replacement, start) = take_space_before(text, original, replacement, start);
        let span = start..start + original.len();
        // Two suggestions about the same words cannot both be accepted: the first one wins.
        if taken.iter().any(|t| t.start < span.end && span.start < t.end) {
            continue;
        }
        taken.push(span);
        out.push(Suggestion { kind, original, replacement, why: field(&item, "why") });
    }
    Ok(out)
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
