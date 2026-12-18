//! Reading the service's answer. Replies are checked against the text that was sent, so a
//! suggestion about words that are not in the document never reaches the page.

use crate::{Error, Outcome, Request, Task};

/// What a Check suggestion is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Spelling,
    Grammar,
    Clearer,
}

/// Assist: replace `original`, which is in the text exactly once or more, with `replacement`.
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
}

/// The reply to `request`, parsed and checked.
pub fn parse(request: &Request, reply: &str) -> Result<Outcome, Error> {
    let reply = reply.trim();
    match &request.task {
        Task::Check => Ok(Outcome::Suggestions(suggestions(&request.text, reply)?)),
        Task::Shorten | Task::Plainer => non_empty(reply).map(|t| Outcome::Rewrite(unwrap_text(t))),
        Task::WriteUp(_) | Task::Ask(_) => non_empty(reply).map(|t| Outcome::Text(unwrap_text(t))),
        Task::Feedback(_) => Ok(Outcome::Fixes(fixes(&request.text, reply)?)),
        Task::Grow { .. } => non_empty(reply).map(|t| Outcome::Question(first_line(t))),
        Task::Ping => non_empty(reply).map(|_| Outcome::Connected),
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
    for item in array(reply)? {
        let kind = match field(&item, "kind").to_lowercase().as_str() {
            "spelling" => Kind::Spelling,
            "grammar" => Kind::Grammar,
            _ => Kind::Clearer,
        };
        let (original, replacement) = (field(&item, "original"), field(&item, "replacement"));
        // Words that are not in the text cannot be replaced, and a change to nothing is no change.
        if original.is_empty() || original == replacement || !text.contains(&original) {
            continue;
        }
        if out.iter().any(|s| s.original == original) {
            continue;
        }
        out.push(Suggestion { kind, original, replacement, why: field(&item, "why") });
    }
    Ok(out)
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
        out.push(Fix { title, note, quote });
    }
    if out.is_empty() { Err(Error::BadReply("no notes".to_owned())) } else { Ok(out) }
}
