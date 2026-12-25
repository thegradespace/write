//! The Gradespace Write assistant.
//!
//! Two modes share one request path. **Assist** may change the writer's text: it checks spelling
//! and grammar, shortens, makes plainer, or does what the writer types (correct or rewrite a part,
//! answer a question, draft something new). **Coach** never
//! does: it returns notes about the writer's own words and questions for the writer to answer, and
//! its reply types have no field that could carry replacement text.
//!
//! The crate has no interface code. [`run`] builds the prompt, sends it through a [`Transport`]
//! and parses the reply; tests pass a fake transport, the app passes [`Live`].

pub mod ideas;
#[cfg(not(target_arch = "wasm32"))]
pub mod keys;
#[cfg(not(target_arch = "wasm32"))]
pub mod live;
pub mod memory;
pub mod pack;
pub mod prompt;
pub mod reply;

#[cfg(not(target_arch = "wasm32"))]
pub use live::Live;
pub use prompt::Prompt;
pub use reply::{Fix, Kind, Suggestion};

/// Who answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    #[default]
    Claude,
    #[serde(rename = "openai")]
    OpenAi,
}

impl Provider {
    pub const ALL: [Self; 2] = [Self::Claude, Self::OpenAi];

    /// The name people know the service by.
    pub fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::OpenAi => "OpenAI",
        }
    }

    /// The keychain account and settings value.
    pub fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::OpenAi => "openai",
        }
    }
}

/// Which half of the panel is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Assist,
    Coach,
}

/// How the coach words its notes. The problems it names are the same in every tone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Calm,
    #[default]
    Balanced,
    Harsh,
}

/// How many questions Grow asks about one piece.
pub const GROW_QUESTIONS: usize = 4;

/// One thing to ask for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Task {
    /// Assist: spelling, grammar and clearer wording, as separate suggestions.
    Check,
    /// Assist: the same meaning in fewer words.
    Shorten,
    /// Assist: the same meaning in plainer words.
    Plainer,
    /// Assist: a draft from an instruction, with the text as background.
    WriteUp(String),
    /// Assist: an answer to a question about the text.
    Ask(String),
    /// Assist: whatever the writer typed, about `target`. The service either answers (a question,
    /// or new text to write) or rewrites the whole text that was sent.
    Instruct { instruction: String, target: Target },
    /// Coach: the three fixes that matter most, as notes.
    Feedback(Tone),
    /// Coach: the same notes as before, worded in another tone. Only the notes are sent, not the
    /// writing, and each note keeps its problem, place and quote whatever the reply says.
    Retone { tone: Tone, fixes: Vec<Fix> },
    /// Coach: the next question, given the questions already asked and the writer's answers.
    Grow { answers: Vec<(String, String)> },
    /// A lesson planned as a slide deck, a worksheet and a mark book that agree with each other.
    /// Nothing from the document is sent: only the topic and who the lesson is for.
    LessonPack { topic: String, audience: String },
    /// A tiny request that proves the key works.
    Ping,
}

impl Task {
    /// Whether this is a Coach task, which must never produce text for the document.
    pub fn is_coach(&self) -> bool {
        matches!(self, Self::Feedback(_) | Self::Retone { .. } | Self::Grow { .. })
    }
}

/// What an [`Task::Instruct`] request's text is, so the prompt can say so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// The writer's selection.
    Selection,
    /// The paragraph the cursor is in.
    Paragraph,
    /// The whole document.
    Document,
    /// Nothing: the cursor is on an empty line, so the writer wants something new there. What is
    /// sent is the rest of the document, as background, and may be empty.
    Blank,
}

/// The longest document an instruction may rewrite whole, in words. A longer one is too slow to
/// come back and too much to check in one card; the writer selects a part instead.
pub const MAX_REWRITE_WORDS: usize = 3000;

/// Whether `instruction` is about the whole document ("correct the whole thing", "check the
/// entire letter") rather than the part the cursor is in.
pub fn about_whole_document(instruction: &str) -> bool {
    let lower = format!(" {} ", instruction.to_lowercase());
    const WHOLE: [&str; 12] = [
        " whole ",
        " entire ",
        " entirely",
        " all of it",
        " everything",
        " throughout",
        " every paragraph",
        " all paragraphs",
        " all the text",
        " the document",
        " this document",
        " the full ",
    ];
    WHOLE.iter().any(|w| lower.contains(w))
}

/// Whether `instruction` reads as a question about the text ("what is the main argument?")
/// rather than something to do to it ("can you make this shorter?"). With nothing selected, a
/// question is about the whole document.
pub fn is_question(instruction: &str) -> bool {
    let trimmed = instruction.trim();
    let first = trimmed.split_whitespace().next().unwrap_or_default().to_lowercase();
    const ASKS: [&str; 7] = ["can", "could", "would", "will", "please", "may", "pls"];
    const QUESTIONS: [&str; 12] = ["what", "what's", "whats", "why", "how", "who", "when", "where", "which", "summarise", "summarize", "explain"];
    QUESTIONS.contains(&first.as_str()) || (trimmed.ends_with('?') && !ASKS.contains(&first.as_str()))
}

/// A task and the text it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub task: Task,
    pub text: String,
    /// Feedback only: how often each kind of problem came up in this writer's earlier reads, as
    /// counts. Empty when the writer has turned the Coach's memory off or has no earlier reads.
    pub history: Vec<memory::Trend>,
}

impl Request {
    /// A request with no history.
    pub fn new(task: Task, text: impl Into<String>) -> Self {
        Self { task, text: text.into(), history: Vec::new() }
    }
}

/// What came back, already checked against the text that was sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Check: each names a span of the sent text and its replacement.
    Suggestions(Vec<Suggestion>),
    /// Shorten, Plainer and an instruction that changes the text: a new version of the whole text
    /// that was sent.
    Rewrite(String),
    /// Write-up, Ask and an instruction that is answered: text to read, insert below or copy.
    /// Never replaces anything by itself.
    Text(String),
    /// Coach feedback: notes only.
    Fixes(Vec<Fix>),
    /// Coach Grow: one question for the writer.
    Question(String),
    /// Lesson pack: the plan for the three files.
    Pack(pack::Pack),
    /// Ping: the service answered.
    Connected,
}

/// Why a request gave nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// No key is saved for the chosen service.
    NoKey,
    /// The service refused the key.
    Unauthorised,
    /// Too many requests, or the account is out of credit.
    RateLimited,
    /// The service declined to answer this request.
    Refused,
    /// The request did not get there or back.
    Network(String),
    /// The answer ran out of room before it was finished. Trying again with the same text will
    /// usually end the same way.
    CutOff,
    /// The answer could not be used.
    BadReply(String),
}

impl Error {
    /// A sentence for the panel. Details from the service are not shown: they can be long, and
    /// they are not written for the person reading the panel.
    pub fn message(&self) -> &'static str {
        match self {
            Self::NoKey => "No key is saved for this service.",
            Self::Unauthorised => "The service did not accept the key. Check it in Options.",
            Self::RateLimited => "The service is busy or the account has reached its limit. Try again in a minute.",
            Self::Refused => "The service declined to answer this request.",
            Self::Network(_) => "Could not reach the service. Check the internet connection and try again.",
            Self::BadReply(_) => "The answer could not be read. Try again.",
            Self::CutOff => "The answer was too long and was cut off. Try a shorter piece of text.",
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Network(detail) | Self::BadReply(detail) if !detail.is_empty() => write!(f, "{} ({detail})", self.message()),
            _ => f.write_str(self.message()),
        }
    }
}

impl std::error::Error for Error {}

/// An API key. It is never printed: `Debug` shows a placeholder, and there is no `Display`.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into().trim().to_owned())
    }

    /// The key itself, for the request header only.
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The last four characters, so a saved key can be told from another without showing it.
    pub fn ending(&self) -> String {
        let chars: Vec<char> = self.0.chars().collect();
        if chars.len() < 12 {
            return String::new();
        }
        chars[chars.len() - 4..].iter().collect()
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(…)")
    }
}

/// Sends one prompt and returns the reply's text.
pub trait Transport: Send + Sync {
    fn send(&self, provider: Provider, key: &Secret, prompt: &Prompt) -> Result<String, Error>;
}

/// Where keys are kept. The app uses the operating system's keychain ([`keys::Keychain`]); tests
/// use one in memory.
pub trait KeyStore: Send + Sync {
    fn read(&self, provider: Provider) -> Result<Option<Secret>, String>;
    fn store(&self, provider: Provider, key: &Secret) -> Result<(), String>;
    fn remove(&self, provider: Provider) -> Result<(), String>;
}

/// Runs one request: prompt, send, parse. `key` is the saved key for `provider`, if there is one.
pub fn run(transport: &dyn Transport, provider: Provider, key: Option<&Secret>, request: &Request) -> Result<Outcome, Error> {
    let key = key.filter(|k| !k.is_empty()).ok_or(Error::NoKey)?;
    let prompt = prompt::build(request);
    let text = transport.send(provider, key, &prompt)?;
    reply::parse(request, &text)
}

/// The words in `text`, as the panel counts them before sending.
pub fn word_count(text: &str) -> usize {
    text.split_whitespace().count()
}

#[cfg(test)]
mod tests;
