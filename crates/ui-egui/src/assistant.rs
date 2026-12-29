//! The Assistant pane: Assist and Gradespace Coach.
//!
//! **Assist** offers changes to the writer's text, and nothing reaches the page until the writer
//! accepts a card. **Coach** never changes the text: its fixes become comments, and Grow only
//! inserts what the writer typed. Requests run on a background job with the writer's own key
//! ([`wordcraft_assistant`]); nothing is sent before the writer has seen how much is going where,
//! unless they turned that question off in Options.

use std::sync::Arc;
use std::sync::mpsc::Receiver;

use craft::theme::variant::Tone as NoticeTone;
use craft::theme::{TypeRole, Variant};
use craft::ui::buttons::Button;
use craft::ui::choice::{Checkbox, Segmented};
use craft::ui::contract::{Bind, Entry, Props as _, Show as _, ShowContainer as _, Sizing};
use craft::ui::display::{Shade, Spinner, Text};
use craft::ui::layout_components::Row;
use craft::ui::notices::Notice;
use craft::ui::primitives::SubmitKey;
use craft::ui::runtime::env::Label;
use craft::ui::sections::Section;
use craft::ui::text::TextField;
use egui::{Color32, Ui};
use serde_json::{Value, json};
use wordcraft_assistant::{
    Error, Fix, GROW_QUESTIONS, KeyStore, Kind, Mode, Outcome, Provider, Request, Secret, Suggestion, Target, Task, Tone, Transport, ideas, memory,
};

use crate::WordApp;
use crate::dialogs::look::Look;
use crate::i18n::fmt;

/// The Coach tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CoachTab {
    #[default]
    Feedback,
    Grow,
    Ideas,
}

/// What was sent, so an answer can be put back in the right place.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Scope {
    /// The selection, by its two ends as `select.range` takes them.
    Selection { anchor: Value, focus: Value },
    /// The whole document by its two ends, for a new version of all of it.
    Whole { anchor: Value, focus: Value },
    /// The whole document: nothing was selected.
    Document,
    /// An empty document: something new to write.
    Blank,
}

impl Scope {
    /// The two ends of the part that was sent, when it is a part a rewrite can replace.
    fn range(&self) -> Option<(&Value, &Value)> {
        match self {
            Self::Selection { anchor, focus } | Self::Whole { anchor, focus } => Some((anchor, focus)),
            Self::Document | Self::Blank => None,
        }
    }
}

/// One answer on show.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Card {
    /// Check: a small change to a span.
    Suggestion(Suggestion),
    /// Shorten, Plainer and an instruction that changes the text: a new version of what was sent.
    Rewrite { task: Task, original: String, replacement: String, scope: Scope },
    /// What the Assistant says to the writer: text to read or copy. It has no way onto the page.
    Text { task: Task, text: String },
    /// Something new for the document, to insert where the cursor is.
    Draft { task: Task, text: String },
    /// A lesson pack's plan, to save as a deck, a worksheet and a mark book.
    Pack(wordcraft_assistant::pack::Pack),
}

/// A Coach fix and whether the writer kept it as a note.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FixCard {
    pub fix: Fix,
    pub accepted: bool,
}

/// A request waiting for the writer's go-ahead, or running.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Planned {
    pub request: Request,
    pub scope: Scope,
    pub provider: Provider,
    /// A connection test from Options, which shows its result there.
    pub test: bool,
    /// The document the text came from, so the answer can only land there.
    pub document: u64,
}

pub(crate) struct Running {
    pub planned: Planned,
    pub document: u64,
    pub done: Receiver<Result<Outcome, Error>>,
}

/// Grow: the questions asked so far with the writer's answers, and the one on show.
#[derive(Clone, Debug, Default)]
pub(crate) struct Grow {
    pub answers: Vec<(String, String)>,
    pub question: Option<String>,
    pub answer: String,
}

/// The saved key's last characters for each service, read once and kept so the keychain is not
/// asked on every frame.
#[derive(Clone, Debug, Default)]
pub(crate) struct Saved {
    pub read: bool,
    pub endings: [Option<String>; 2],
}

/// The pane's state.
pub(crate) struct AssistantPane {
    pub open: bool,
    pub coach_tab: CoachTab,
    /// The Assist box: what to do, or a question.
    pub input: String,
    pub planned: Option<Planned>,
    pub running: Option<Running>,
    pub cards: Vec<Card>,
    /// The text the cards are about, kept up with each accepted change, for the line round each one.
    pub source: String,
    /// The ideas that are not mistakes are unfolded.
    pub optional_open: bool,
    pub fixes: Vec<FixCard>,
    pub grow: Grow,
    /// A plain message under the controls.
    pub message: Option<String>,
    /// The last request's failure.
    pub error: Option<Error>,
    pub idea: String,
    pub bank: Option<ideas::Bank>,
    /// The Coach's memory, opened on first use.
    pub memory: Option<memory::Memory>,
    /// The memory's id for the notes on show, so a kept note is counted against its read.
    pub memory_read: Option<u64>,
    /// Options › Assistant: the key being typed for each service, and the last test's result.
    pub typed: [String; 2],
    pub test_result: Option<Result<(), Error>>,
    pub saved: Saved,
    pub transport: Arc<dyn Transport>,
    pub keys: Arc<dyn KeyStore>,
    /// Requests sent since the app started. Tests read it.
    pub sent: usize,
    /// The document and the part of it the cards and fixes on show are about.
    pub about: Option<(u64, Scope)>,
    /// The next change joins the previous one's undo step (Accept all, Insert below).
    pub join_next: bool,
    /// The tone the Coach's notes on show are worded in.
    pub fixes_tone: Option<Tone>,
    /// Lesson pack: the topic and who the lesson is for, as typed.
    pub lesson_topic: String,
    pub lesson_for: String,
    /// Lesson pack: the files being written, and the last pack saved.
    pub pack_saving: Option<Receiver<Result<crate::lesson_pack::Saved, String>>>,
    pub pack_saved: Option<crate::lesson_pack::Saved>,
    /// Where packs are saved and where the apps' tools are. Tests point both elsewhere.
    pub pack_home: Option<std::path::PathBuf>,
    pub pack_tools: std::path::PathBuf,
}

/// The pane's state that belongs to one window: what was typed, the question before sending, the request under way and
/// the answers on show. Held here while another window is drawn. The service, the keys, what Options shows and the
/// Coach's memory are the whole app's.
#[derive(Default)]
pub(crate) struct WindowAssistant {
    input: String,
    planned: Option<Planned>,
    running: Option<Running>,
    cards: Vec<Card>,
    source: String,
    optional_open: bool,
    fixes: Vec<FixCard>,
    fixes_tone: Option<Tone>,
    memory_read: Option<u64>,
    grow: Grow,
    message: Option<String>,
    error: Option<Error>,
    idea: String,
    about: Option<(u64, Scope)>,
    join_next: bool,
    lesson_topic: String,
    lesson_for: String,
    pack_saving: Option<Receiver<Result<crate::lesson_pack::Saved, String>>>,
    pack_saved: Option<crate::lesson_pack::Saved>,
}

impl AssistantPane {
    /// Exchanges the drawn window's part with `w`'s. Windows that shared it dropped each other's questions and answers,
    /// as each is about its own document.
    pub(crate) fn swap_window(&mut self, w: &mut WindowAssistant) {
        macro_rules! swap {
            ($($field:ident),* $(,)?) => {
                let WindowAssistant { $($field),* } = w;
                $(std::mem::swap(&mut self.$field, $field);)*
            };
        }
        swap!(
            input,
            planned,
            running,
            cards,
            source,
            optional_open,
            fixes,
            fixes_tone,
            memory_read,
            grow,
            message,
            error,
            idea,
            about,
            join_next,
            lesson_topic,
            lesson_for,
            pack_saving,
            pack_saved,
        );
    }
}

impl Default for AssistantPane {
    fn default() -> Self {
        Self {
            open: false,
            coach_tab: CoachTab::default(),
            input: String::new(),
            planned: None,
            running: None,
            cards: Vec::new(),
            source: String::new(),
            optional_open: false,
            fixes: Vec::new(),
            grow: Grow::default(),
            message: None,
            error: None,
            idea: String::new(),
            bank: None,
            memory: None,
            memory_read: None,
            typed: Default::default(),
            test_result: None,
            saved: Saved::default(),
            transport: live_transport(),
            keys: live_keys(),
            sent: 0,
            about: None,
            join_next: false,
            fixes_tone: None,
            lesson_topic: String::new(),
            lesson_for: String::new(),
            pack_saving: None,
            pack_saved: None,
            pack_home: crate::lesson_pack::home(),
            pack_tools: wordcraft_convert::tools_dir(),
        }
    }
}

#[cfg(all(not(target_arch = "wasm32"), not(test)))]
fn live_transport() -> Arc<dyn Transport> {
    Arc::new(wordcraft_assistant::Live)
}

#[cfg(all(not(target_arch = "wasm32"), not(test)))]
fn live_keys() -> Arc<dyn KeyStore> {
    Arc::new(wordcraft_assistant::keys::Keychain)
}

/// Tests never reach a service or the real keychain.
#[cfg(all(not(target_arch = "wasm32"), test))]
fn live_transport() -> Arc<dyn Transport> {
    Arc::new(Offline)
}

#[cfg(all(not(target_arch = "wasm32"), test))]
fn live_keys() -> Arc<dyn KeyStore> {
    Arc::new(MemoryKeys::default())
}

/// A transport that sends nothing: tests and sample screens.
pub(crate) struct Offline;

impl Transport for Offline {
    fn send(&self, _: Provider, _: &Secret, _: &wordcraft_assistant::Prompt) -> Result<String, Error> {
        Err(Error::Network(String::new()))
    }
}

/// Keys held in memory only: tests and sample screens.
#[derive(Default)]
pub(crate) struct MemoryKeys(std::sync::Mutex<[Option<Secret>; 2]>);

impl MemoryKeys {
    fn with<R>(&self, f: impl FnOnce(&mut [Option<Secret>; 2]) -> R) -> R {
        let mut held = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        f(&mut held)
    }
}

impl KeyStore for MemoryKeys {
    fn read(&self, provider: Provider) -> Result<Option<Secret>, String> {
        Ok(self.with(|held| held[slot(provider)].clone()))
    }
    fn store(&self, provider: Provider, key: &Secret) -> Result<(), String> {
        self.with(|held| held[slot(provider)] = Some(key.clone()));
        Ok(())
    }
    fn remove(&self, provider: Provider) -> Result<(), String> {
        self.with(|held| held[slot(provider)] = None);
        Ok(())
    }
}

/// The browser build has no keychain and sends nothing.
#[cfg(target_arch = "wasm32")]
fn live_transport() -> Arc<dyn Transport> {
    Arc::new(Offline)
}

#[cfg(target_arch = "wasm32")]
fn live_keys() -> Arc<dyn KeyStore> {
    Arc::new(MemoryKeys::default())
}

/// What the pane keeps between runs. No key is ever here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AssistantPrefs {
    /// Which service answers.
    pub provider: Provider,
    /// The half of the pane last used.
    pub mode: Mode,
    /// The coach's tone.
    pub tone: Tone,
    /// Show what will be sent, and wait for Send, before every request and not only the first.
    pub ask_every_time: bool,
    /// The services the writer has said yes to, by [`slot`]: each is asked about once.
    pub agreed: [bool; 2],
    /// Keep the kinds of problem the coach finds, on this computer, and send their counts with
    /// each read so it can tell what keeps coming back.
    pub remember: bool,
}

impl Default for AssistantPrefs {
    fn default() -> Self {
        Self {
            provider: Provider::default(),
            mode: Mode::default(),
            tone: Tone::default(),
            ask_every_time: false,
            agreed: [false; 2],
            remember: true,
        }
    }
}

impl AssistantPrefs {
    /// Whether a request to the chosen service waits for Send.
    fn asks(&self) -> bool {
        self.ask_every_time || !self.agreed[slot(self.provider)]
    }
}

fn label(text: impl Into<String>) -> Label {
    Label::from(text.into())
}

fn slot(provider: Provider) -> usize {
    match provider {
        Provider::Claude => 0,
        Provider::OpenAi => 1,
    }
}

/// Opens the pane; `{"mode": "assist" | "coach"}` picks the half.
pub(crate) fn open(app: &mut WordApp, params: &Value) {
    match params.get("mode").and_then(Value::as_str) {
        Some("coach") => app.ui.assistant.mode = Mode::Coach,
        Some("assist") => app.ui.assistant.mode = Mode::Assist,
        _ => {}
    }
    app.assistant.open = true;
    refresh_saved(app);
}

/// Reads which services have a key saved.
pub(crate) fn refresh_saved(app: &mut WordApp) {
    let keys = Arc::clone(&app.assistant.keys);
    for provider in Provider::ALL {
        app.assistant.saved.endings[slot(provider)] = keys.read(provider).ok().flatten().map(|key| key.ending());
    }
    app.assistant.saved.read = true;
}

fn connected(app: &WordApp) -> bool {
    app.assistant.saved.endings[slot(app.ui.assistant.provider)].is_some()
}

/// The text a request is about: the selection, or the whole document when nothing is selected.
fn subject(app: &mut WordApp) -> (String, Scope) {
    let selection = app.run("document.selection", json!({})).unwrap_or_default();
    let text = selection.get("text").and_then(Value::as_str).unwrap_or_default();
    if !text.trim().is_empty() {
        let scope = Scope::Selection { anchor: selection["anchor"].clone(), focus: selection["focus"].clone() };
        return (text.to_owned(), scope);
    }
    let document = app.run("document.text", json!({})).unwrap_or_default();
    (document.get("text").and_then(Value::as_str).unwrap_or_default().to_owned(), Scope::Document)
}

/// The text between two positions, and their ends as `select.range` takes them. The writer's
/// selection is left as it was.
fn span(app: &mut WordApp, start: wordcraft_doc::Pos, end: wordcraft_doc::Pos) -> (String, Value, Value) {
    let kept = app.session.sel.clone();
    app.session.sel = wordcraft_engine::Selection { anchor: start, focus: end };
    let found = app.run("document.selection", json!({})).unwrap_or_default();
    app.session.sel = kept;
    let text = found.get("text").and_then(Value::as_str).unwrap_or_default().to_owned();
    (text, found["anchor"].clone(), found["focus"].clone())
}

/// Whether a rewrite of the whole document would keep it whole: only paragraphs of text, with no
/// tables, pictures or fields that a plain-text version would lose.
fn plain_body(app: &WordApp) -> bool {
    app.session.doc.body.iter().all(|block| match &**block {
        wordcraft_doc::Block::Para(p) => p.objects.is_empty(),
        _ => false,
    })
}

/// All of the document's text, and its two ends.
fn whole(app: &mut WordApp) -> Option<(String, Scope)> {
    let story = wordcraft_doc::StoryRef::Body;
    let (start, end) = (app.session.doc.start_of(story), app.session.doc.end_of(story));
    let (text, anchor, focus) = span(app, start, end);
    (!text.is_empty()).then_some((text, Scope::Whole { anchor, focus }))
}

/// The paragraph the cursor is in, empty on an empty line.
fn cursor_paragraph(app: &mut WordApp) -> Option<String> {
    let at = app.session.sel.focus.clone();
    let length = app.session.doc.para_at(&at).map(wordcraft_doc::Paragraph::len)?;
    let (start, end) = (wordcraft_doc::Pos { off: 0, ..at.clone() }, wordcraft_doc::Pos { off: length, ..at });
    Some(span(app, start, end).0)
}

/// An instruction as a request: about the selection or, with nothing selected, about the whole
/// document, whatever the words. Where the cursor is goes with it. In an empty document it is
/// something new to write.
fn instruct(app: &mut WordApp, instruction: String) -> (Request, Scope) {
    let (text, scope) = subject(app);
    if matches!(scope, Scope::Selection { .. }) {
        return (Request::new(Task::Instruct { instruction, target: Target::Selection }, text), scope);
    }
    if text.trim().is_empty() {
        return (Request::new(Task::Instruct { instruction, target: Target::Blank }, String::new()), Scope::Blank);
    }
    let near = cursor_paragraph(app);
    // A new version of everything goes back only over plain paragraphs, and not over a long piece.
    let plain = plain_body(app).then(|| whole(app)).flatten().map(|(text, _)| text);
    let rewritable = plain.as_deref().is_some_and(|t| wordcraft_assistant::word_count(t) <= wordcraft_assistant::MAX_REWRITE_WORDS);
    let mut request = Request::new(Task::Instruct { instruction, target: Target::Document }, plain.unwrap_or(text));
    request.near = near;
    request.rewritable = rewritable;
    (request, Scope::Document)
}

/// Go: plans what the writer typed in the Assist box.
pub(crate) fn go(app: &mut WordApp, ctx: Option<&egui::Context>) {
    let instruction = app.assistant.input.trim().to_owned();
    if instruction.is_empty() {
        return;
    }
    // The target is settled in `ask`, from the selection as it is now.
    ask(app, Task::Instruct { instruction, target: Target::Document }, ctx);
}

/// Plans `task` on the current selection or document. It is sent at once when the writer has
/// turned the question off; otherwise the pane shows what would go and waits for Send.
pub(crate) fn ask(app: &mut WordApp, task: Task, ctx: Option<&egui::Context>) {
    let st = &mut app.assistant;
    st.message = None;
    st.error = None;
    if st.running.is_some() {
        return;
    }
    let (mut request, scope) = match task {
        Task::Instruct { instruction, .. } => instruct(app, instruction),
        task => {
            let (text, scope) = subject(app);
            (Request::new(task, text), scope)
        }
    };
    if request.text.trim().is_empty() && scope != Scope::Blank {
        app.assistant.message = Some(tl!("There is no text to send yet.").to_string());
        return;
    }
    if matches!(request.task, Task::Shorten | Task::Plainer) && scope == Scope::Document {
        app.assistant.message = Some(tl!("Select the text to rewrite first.").to_string());
        return;
    }
    let document = app.session.document_id();
    if matches!(request.task, Task::Feedback(_)) {
        request.history = history(app);
    }
    let planned = Planned { request, scope, provider: app.ui.assistant.provider, test: false, document };
    if app.ui.assistant.asks() {
        app.assistant.planned = Some(planned);
    } else {
        send(app, planned, ctx);
    }
}

/// Plans a lesson pack on the topic typed. Only the topic and who the lesson is for are sent:
/// nothing from the document.
pub(crate) fn plan_pack(app: &mut WordApp, ctx: Option<&egui::Context>) {
    let st = &mut app.assistant;
    st.message = None;
    st.error = None;
    let (topic, audience) = (st.lesson_topic.trim().to_owned(), st.lesson_for.trim().to_owned());
    if st.running.is_some() || topic.is_empty() {
        return;
    }
    let audience = if audience.is_empty() { "A general class".to_owned() } else { audience };
    let document = app.session.document_id();
    let request = Request::new(Task::LessonPack { topic, audience }, "");
    let planned = Planned { request, scope: Scope::Document, provider: app.ui.assistant.provider, test: false, document };
    if app.ui.assistant.asks() {
        app.assistant.planned = Some(planned);
    } else {
        send(app, planned, ctx);
    }
}

/// Saves the pack on show as three files, off the interface's thread: each is made by its own
/// app's tool, which takes a moment.
pub(crate) fn save_pack(app: &mut WordApp, pack: wordcraft_assistant::pack::Pack, ctx: Option<&egui::Context>) {
    if app.assistant.pack_saving.is_some() {
        return;
    }
    let Some(home) = app.assistant.pack_home.clone() else {
        app.assistant.message = Some(tl!("Your Documents folder could not be found, so the pack was not saved.").to_string());
        return;
    };
    let font = crate::widgets::font_box::handwriting_families(app).first().cloned();
    let tools = app.assistant.pack_tools.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    let wake = ctx.cloned();
    app.host.jobs().spawn(
        "lesson-pack",
        Box::new(move || {
            let _ = tx.send(crate::lesson_pack::save(&pack, &home, &tools, font.as_deref()));
            if let Some(ctx) = &wake {
                ctx.request_repaint();
            }
        }),
    );
    app.assistant.pack_saving = Some(rx);
}

/// Plans the notes on show again in the chosen tone. Only the notes are sent, not the writing.
pub(crate) fn retone(app: &mut WordApp, ctx: Option<&egui::Context>) {
    let st = &mut app.assistant;
    st.message = None;
    st.error = None;
    if st.running.is_some() || st.fixes.is_empty() {
        return;
    }
    let fixes: Vec<Fix> = st.fixes.iter().map(|c| c.fix.clone()).collect();
    // What goes is the notes, so that is what the question before sending counts.
    let text = fixes.iter().map(|f| format!("{} {}", f.title, f.note)).collect::<Vec<_>>().join("\n");
    let (document, scope) = st.about.clone().unwrap_or((app.session.document_id(), Scope::Document));
    let task = Task::Retone { tone: app.ui.assistant.tone, fixes };
    let planned = Planned { request: Request::new(task, text), scope, provider: app.ui.assistant.provider, test: false, document };
    if app.ui.assistant.asks() {
        app.assistant.planned = Some(planned);
    } else {
        send(app, planned, ctx);
    }
}

/// Send, on the question the pane shows before a request. That service is not asked about again.
pub(crate) fn confirm(app: &mut WordApp, ctx: Option<&egui::Context>) {
    if let Some(planned) = app.assistant.planned.take() {
        app.ui.assistant.agreed[slot(planned.provider)] = true;
        send(app, planned, ctx);
    }
}

fn send(app: &mut WordApp, planned: Planned, ctx: Option<&egui::Context>) {
    use std::sync::mpsc::channel;
    let key = match app.assistant.keys.read(planned.provider) {
        Ok(Some(key)) => key,
        _ => {
            finish(app, &planned, Err(Error::NoKey));
            return;
        }
    };
    let (done_tx, done_rx) = channel();
    let transport = Arc::clone(&app.assistant.transport);
    let (provider, request) = (planned.provider, planned.request.clone());
    let wake = ctx.cloned();
    app.host.jobs().spawn(
        "assistant",
        Box::new(move || {
            let result = wordcraft_assistant::run(&*transport, provider, Some(&key), &request);
            let _ = done_tx.send(result);
            if let Some(ctx) = &wake {
                ctx.request_repaint();
            }
        }),
    );
    app.assistant.sent += 1;
    // The document the text was taken from, not the one on show when Send was pressed.
    let document = planned.document;
    app.assistant.running = Some(Running { planned, document, done: done_rx });
}

/// Stop: the answer, when it comes, is thrown away.
pub(crate) fn stop(app: &mut WordApp) {
    app.assistant.running = None;
    app.assistant.planned = None;
}

/// Once per frame: takes a finished request's answer.
pub(crate) fn poll(app: &mut WordApp) {
    if let Some(saving) = app.assistant.pack_saving.as_ref() {
        match saving.try_recv() {
            Ok(Ok(saved)) => {
                app.assistant.pack_saved = Some(saved);
                app.assistant.pack_saving = None;
            }
            Ok(Err(why)) => {
                app.assistant.message = Some(fmt(tl!("The lesson pack could not be saved: {why}"), &[("why", &why)]));
                app.assistant.pack_saving = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => app.assistant.pack_saving = None,
        }
    }
    let Some(running) = app.assistant.running.as_ref() else { return };
    let result = match running.done.try_recv() {
        Ok(result) => result,
        Err(std::sync::mpsc::TryRecvError::Empty) => return,
        Err(std::sync::mpsc::TryRecvError::Disconnected) => Err(Error::Network(String::new())),
    };
    let Some(running) = app.assistant.running.take() else { return };
    // An answer about another document must not land in this one.
    if !running.planned.test && running.document != app.session.document_id() {
        return;
    }
    finish(app, &running.planned, result);
}

fn finish(app: &mut WordApp, planned: &Planned, result: Result<Outcome, Error>) {
    let st = &mut app.assistant;
    if planned.test {
        st.test_result = Some(result.map(|_| ()));
        return;
    }
    let task = planned.request.task.clone();
    if result.is_ok() {
        st.source = planned.request.text.clone();
        st.optional_open = false;
        st.about = Some((planned.document, planned.scope.clone()));
    }
    match result {
        Err(error) => st.error = Some(error),
        Ok(Outcome::Suggestions(found)) => {
            if found.is_empty() {
                st.message = Some(tl!("Nothing to change.").to_string());
            } else if found.iter().all(|s| s.kind.optional()) {
                st.message = Some(tl!("No mistakes found.").to_string());
            }
            st.cards = found.into_iter().map(Card::Suggestion).collect();
        }
        Ok(Outcome::Rewrite(replacement)) => {
            if replacement.trim() == planned.request.text.trim() {
                st.cards.clear();
                st.message = Some(tl!("Nothing to change.").to_string());
                return;
            }
            st.cards = vec![Card::Rewrite { task, original: planned.request.text.clone(), replacement, scope: planned.scope.clone() }];
        }
        Ok(Outcome::Text(text)) => st.cards = vec![Card::Text { task, text }],
        Ok(Outcome::Work(work)) => worked(app, planned, work),
        Ok(Outcome::Fixes(fixes)) => {
            let (tone, reworded) = match &task {
                Task::Retone { tone, .. } => (Some(*tone), true),
                Task::Feedback(tone) => (Some(*tone), false),
                _ => (None, false),
            };
            // Reworded notes are the same notes: one already kept as a comment stays kept.
            let kept: Vec<bool> = if reworded { st.fixes.iter().map(|c| c.accepted).collect() } else { Vec::new() };
            st.fixes = fixes.into_iter().enumerate().map(|(at, fix)| FixCard { fix, accepted: kept.get(at).copied().unwrap_or(false) }).collect();
            st.fixes_tone = tone;
            if !reworded {
                let areas: Vec<memory::Area> = st.fixes.iter().map(|c| c.fix.area).collect();
                remember(app, &areas);
            }
        }
        Ok(Outcome::Question(question)) => {
            st.grow.question = Some(question);
            st.grow.answer.clear();
        }
        Ok(Outcome::Pack(pack)) => {
            st.pack_saved = None;
            st.cards = vec![Card::Pack(pack)];
        }
        Ok(Outcome::Connected) => {}
    }
}

/// Puts an instruction's reply on show: what was said, then what may go into the document.
fn worked(app: &mut WordApp, planned: &Planned, work: wordcraft_assistant::Work) {
    let task = planned.request.task.clone();
    let sent = &planned.request.text;
    let quiet = work.say.is_empty();
    let mut cards = Vec::new();
    if !quiet {
        cards.push(Card::Text { task: task.clone(), text: work.say });
    }
    let mut message = None;
    if work.missed > 0 {
        let n = work.missed.to_string();
        message = Some(fmt(tl!("{n} of the changes did not match your text, so they were left out. Press Go again to look for them."), &[("n", &n)]));
    }
    cards.extend(work.changes.into_iter().map(Card::Suggestion));
    if let Some(replacement) = work.rewrite.filter(|r| r.trim() != sent.trim()) {
        let scope = match &planned.scope {
            Scope::Document => whole(app).filter(|(text, _)| text == sent && plain_body(app)).map(|(_, scope)| scope),
            scope => Some(scope.clone()),
        };
        match scope {
            // Line by line where the lines still match, so each one can be taken or left.
            Some(_) if by_line(sent, &replacement).is_some() => {
                cards.extend(by_line(sent, &replacement).unwrap_or_default().into_iter().map(Card::Suggestion));
            }
            Some(scope) => cards.push(Card::Rewrite { task: task.clone(), original: sent.clone(), replacement, scope }),
            None => message = Some(changed()),
        }
    }
    if let Some(text) = work.draft {
        cards.push(Card::Draft { task, text });
    }
    if cards.is_empty() && message.is_none() {
        message = Some(tl!("Nothing to change.").to_string());
    }
    app.assistant.cards = cards;
    app.assistant.message = message;
}

/// A new version as one change for each paragraph that differs. `None` when paragraphs were added,
/// removed or repeat, so that a change could not be put back in its own place.
fn by_line(sent: &str, replacement: &str) -> Option<Vec<Suggestion>> {
    let (before, after): (Vec<&str>, Vec<&str>) = (sent.lines().collect(), replacement.trim_end().lines().collect());
    if before.len() != after.len() {
        return None;
    }
    let mut out = Vec::new();
    for (before, after) in before.into_iter().zip(after).filter(|(b, a)| b != a) {
        if before.trim().is_empty() || after.trim().is_empty() || sent.matches(before).count() != 1 {
            return None;
        }
        out.push(Suggestion { kind: Kind::Edit, original: before.to_owned(), replacement: after.to_owned(), why: String::new() });
    }
    (!out.is_empty()).then_some(out)
}

/// Whether a card is a change the text needs or the writer asked for, and not an extra idea.
fn needed(card: &Card) -> bool {
    matches!(card, Card::Suggestion(s) if !s.kind.optional())
}

/// Takes card `at` away. After the last correction, what was said about them is out of date, so it
/// goes too.
fn take_away(app: &mut WordApp, at: usize) {
    let st = &mut app.assistant;
    let was = st.cards.remove(at);
    if needed(&was) && !st.cards.iter().any(needed) {
        st.cards.retain(|c| !matches!(c, Card::Text { .. }));
        st.message = Some(tl!("Nothing left to correct.").to_string());
    }
}

/// The end of the part that was sent, when it was only a part, and whether that is the anchor (a
/// selection made backwards).
fn sent_end(app: &mut WordApp) -> Option<(wordcraft_doc::Pos, bool)> {
    let (anchor, focus) = app.assistant.about.as_ref()?.1.range().map(|(a, f)| (a.clone(), f.clone()))?;
    let kept = app.session.sel.clone();
    let found = app.run("select.range", json!({"anchor": anchor, "focus": focus})).is_ok().then(|| {
        let end = app.session.sel.ordered().1.clone();
        let backwards = app.session.sel.anchor == end;
        (end, backwards)
    });
    app.session.sel = kept;
    found
}

/// Moves the end of the part that was sent after a change inside it, so that the changes still to
/// come near its end are found. `end` is where it was, `was` where the changed words ended; the
/// caret is where they end now.
fn move_end(app: &mut WordApp, end: &wordcraft_doc::Pos, backwards: bool, was: &wordcraft_doc::Pos) {
    let now = app.session.sel.focus.clone();
    if end.path != was.path || now.path != was.path {
        return;
    }
    let off = (end.off + now.off).saturating_sub(was.off);
    let Some((_, Scope::Selection { anchor, focus })) = app.assistant.about.as_mut() else { return };
    let last = if backwards { anchor } else { focus };
    last["off"] = json!(off);
}

/// The message when the page no longer holds what an answer was about.
fn changed() -> String {
    tl!("This part of the document has changed. Run the check again.").to_string()
}

/// When the document on show is not the one the cards are about, forgets them, so nothing
/// from one document can be put into another. `true` when what is on show belongs here.
pub(crate) fn same_document(app: &mut WordApp) -> bool {
    let here = app.session.document_id();
    let planned_elsewhere = app.assistant.planned.as_ref().is_some_and(|p| p.document != here && !p.test);
    let about_elsewhere = app.assistant.about.as_ref().is_some_and(|(document, _)| *document != here);
    if planned_elsewhere {
        app.assistant.planned = None;
    }
    if about_elsewhere {
        let st = &mut app.assistant;
        st.cards.clear();
        st.fixes.clear();
        st.grow = Grow::default();
        st.message = None;
        st.error = None;
        st.about = None;
    }
    !(planned_elsewhere || about_elsewhere)
}

/// Selects the first place `text` appears, exactly as written, inside the part of the document
/// the answer is about. `false` when it is not there. None of the Find dialog's options apply,
/// and the Find dialog keeps what the writer last searched for.
fn select_text(app: &mut WordApp, text: &str) -> bool {
    // Where to look: the part that was sent.
    let range = app.assistant.about.as_ref().and_then(|(_, scope)| scope.range().map(|(a, f)| (a.clone(), f.clone())));
    let within = match range {
        Some((anchor, focus)) => {
            if app.run("select.range", json!({"anchor": anchor, "focus": focus})).is_err() {
                return false;
            }
            Some(app.session.sel.ordered())
        }
        None => None,
    };
    match &within {
        Some((start, _)) => app.session.sel = wordcraft_engine::Selection::caret(start.clone()),
        // The whole document's text is the body's, so the search starts at the body's top.
        None => app.session.sel = wordcraft_engine::Selection::caret(wordcraft_doc::Pos::body(0, 0)),
    }
    let kept = app.session.find.clone();
    let exact = json!({
        "text": text, "matchCase": true, "special": false, "regex": false, "wildcards": false, "wholeWord": false,
        "matchPrefix": false, "matchSuffix": false, "ignorePunct": false, "ignoreSpace": false,
    });
    let found = app.run("edit.find", exact).ok().and_then(|f| f.get("count").and_then(Value::as_u64)).unwrap_or(0) > 0;
    app.session.find = kept;
    if !found || app.session.selected_text() != text {
        return false;
    }
    // edit.find wraps round to the first match in the story; it must lie inside what was sent.
    match within {
        Some((start, end)) => {
            let (a, b) = app.session.sel.ordered();
            a >= start && b <= end
        }
        None => true,
    }
}

/// Puts `text` in place of the selection, whatever Options says typing does to a selection.
fn insert(app: &mut WordApp, text: &str) -> bool {
    let paragraphs = text.contains('\n');
    let typing_replaces = app.session.prefs.typing_replaces_selection;
    app.session.prefs.typing_replaces_selection = true;
    if std::mem::take(&mut app.assistant.join_next) {
        app.session.join_next_undo();
    } else {
        // A change from the assistant is its own undo step, never part of the writer's typing.
        app.session.close_typing();
    }
    let done = app.run("text.insert", json!({"text": text, "raw": true, "paragraphs": paragraphs})).is_ok();
    app.session.prefs.typing_replaces_selection = typing_replaces;
    done
}

/// Accept on card `at`: the change goes into the document as one undo step, and the card goes.
/// When the words it was about are no longer there, nothing changes and the pane says so.
pub(crate) fn accept(app: &mut WordApp, at: usize) -> bool {
    if !same_document(app) {
        return false;
    }
    let Some(card) = app.assistant.cards.get(at).cloned() else { return false };
    let done = match &card {
        Card::Suggestion(s) => {
            let end = sent_end(app);
            select_text(app, &s.original) && {
                let was = app.session.sel.ordered().1.clone();
                let done = insert(app, &s.replacement);
                if done && let Some((end, backwards)) = end {
                    move_end(app, &end, backwards, &was);
                }
                done
            }
        }
        Card::Rewrite { original, replacement, scope, .. } if scope.range().is_some() => {
            let (anchor, focus) = scope.range().unwrap_or((&Value::Null, &Value::Null));
            let kept = app.session.sel.clone();
            let fits = app.run("select.range", json!({"anchor": anchor, "focus": focus})).is_ok() && app.session.selected_text() == *original;
            if !fits {
                // The writer's selection stays where it was.
                app.session.sel = kept;
            }
            fits && insert(app, replacement)
        }
        Card::Rewrite { .. } | Card::Text { .. } | Card::Draft { .. } | Card::Pack(_) => false,
    };
    if done {
        if let Card::Suggestion(s) = &card {
            app.assistant.source = app.assistant.source.replacen(&s.original, &s.replacement, 1);
        }
        app.assistant.message = None;
        take_away(app, at);
    } else {
        app.assistant.message = Some(changed());
    }
    done
}

/// Accept all: every correction that still fits, as one undo step. Optional ideas are left alone.
pub(crate) fn accept_all(app: &mut WordApp) {
    let mut at = 0;
    let mut first = true;
    while at < app.assistant.cards.len() {
        // Each change after the first joins the first one's undo step, right before it goes in.
        app.assistant.join_next = !first;
        if needed(&app.assistant.cards[at]) && accept(app, at) {
            first = false;
        } else {
            at += 1;
        }
    }
    app.assistant.join_next = false;
}

/// Insert below: the text goes in as new paragraphs after the caret's paragraph, or on the caret's
/// own line when that is empty, as one undo step. When it cannot, the document is put back as it was.
fn insert_below(app: &mut WordApp, text: &str) -> bool {
    if !same_document(app) {
        return false;
    }
    let snapshot = app.session.edit_snapshot();
    let _ = app.run("caret.paragraphEnd", json!({}));
    let empty = app.session.doc.para_at(&app.session.sel.focus).is_some_and(wordcraft_doc::Paragraph::is_empty);
    let made = empty || app.run("text.newParagraph", json!({})).is_ok();
    app.assistant.join_next = !empty;
    if made && insert(app, text) {
        return true;
    }
    app.session.restore(snapshot);
    false
}

/// Accept on Coach fix `at`: the note becomes a comment on the words it quotes. The document's
/// text does not change.
pub(crate) fn accept_fix(app: &mut WordApp, at: usize) {
    if !same_document(app) {
        return;
    }
    let Some(card) = app.assistant.fixes.get(at).cloned() else { return };
    let before = app.run("document.selection", json!({})).unwrap_or_default();
    if !card.fix.quote.is_empty() && !select_text(app, &card.fix.quote) {
        // The note must not be pinned to whatever happens to be under the caret.
        if before.get("anchor").is_some() {
            let _ = app.run("select.range", json!({"anchor": before["anchor"], "focus": before["focus"]}));
        }
        app.assistant.message = Some(tl!("The words this note is about are no longer in the document, so it was not added.").to_string());
        return;
    }
    let note = format!("{}: {}", card.fix.title, card.fix.note);
    match app.run("review.newComment", json!({"text": note})) {
        Ok(_) => {
            app.assistant.fixes[at].accepted = true;
            if let Some(id) = app.assistant.memory_read
                && let Some(memory) = coach_memory(app)
                && let Err(error) = memory.keep(id, at)
            {
                app.assistant.message = Some(error);
            }
        }
        Err(error) => app.assistant.message = Some(error),
    }
    if before.get("anchor").is_some() {
        let _ = app.run("select.range", json!({"anchor": before["anchor"], "focus": before["focus"]}));
    }
}

/// Add to outline: the writer's own answer goes into the document as a line. The coach's
/// question never does.
pub(crate) fn add_to_outline(app: &mut WordApp, ctx: Option<&egui::Context>) {
    let answer = app.assistant.grow.answer.trim().to_owned();
    if answer.is_empty() {
        return;
    }
    if !insert_below(app, &answer) {
        app.assistant.message = Some(tl!("The answer could not be added here. Try again with the caret in the document.").to_string());
        return;
    }
    next_question(app, answer, ctx);
}

/// Records the answer (empty for Skip) and asks for the next question, up to the limit.
pub(crate) fn next_question(app: &mut WordApp, answer: String, ctx: Option<&egui::Context>) {
    if let Some(question) = app.assistant.grow.question.take() {
        app.assistant.grow.answers.push((question, answer));
    }
    app.assistant.grow.answer.clear();
    if app.assistant.grow.answers.len() >= GROW_QUESTIONS {
        app.assistant.message = Some(tl!("That was the last question. The outline is in your document, in your words.").to_string());
        return;
    }
    let answers = app.assistant.grow.answers.clone();
    ask(app, Task::Grow { answers }, ctx);
}

fn bank(app: &mut WordApp) -> Option<&mut ideas::Bank> {
    if app.assistant.bank.is_none() {
        let folder = profile_folder()?;
        match ideas::Bank::open(&folder) {
            Ok(bank) => app.assistant.bank = Some(bank),
            Err(error) => {
                app.assistant.message = Some(error);
                return None;
            }
        }
    }
    app.assistant.bank.as_mut()
}

/// The Coach's memory, or None when the writer has turned it off or it cannot be read. Without a
/// profile folder (tests) it lives in memory only.
pub(crate) fn coach_memory(app: &mut WordApp) -> Option<&mut memory::Memory> {
    if !app.ui.assistant.remember {
        return None;
    }
    if app.assistant.memory.is_none() {
        let opened = match profile_folder() {
            Some(folder) => memory::Memory::open(&folder),
            None => Ok(memory::Memory::default()),
        };
        match opened {
            Ok(memory) => app.assistant.memory = Some(memory),
            Err(error) => {
                app.assistant.message = Some(error);
                return None;
            }
        }
    }
    app.assistant.memory.as_mut()
}

/// Counts of the kinds of problem earlier reads found, to send with a new read.
fn history(app: &mut WordApp) -> Vec<memory::Trend> {
    let today = memory::day_of(now());
    coach_memory(app).map(|m| m.trends(today)).unwrap_or_default()
}

/// Keeps the kinds of a new read's notes, with nothing of the writing or the notes themselves.
fn remember(app: &mut WordApp, areas: &[memory::Area]) {
    app.assistant.memory_read = None;
    let day = memory::day_of(now());
    let Some(memory) = coach_memory(app) else { return };
    match memory.record(day, areas) {
        Ok(id) => app.assistant.memory_read = Some(id),
        Err(error) => app.assistant.message = Some(error),
    }
}

/// Options › Assistant › Forget: empties the memory and removes its file.
pub(crate) fn forget_progress(app: &mut WordApp) {
    app.assistant.memory_read = None;
    let result = match app.assistant.memory.as_mut() {
        Some(memory) => memory.forget(),
        None => match profile_folder() {
            Some(folder) => memory::Memory::open(&folder).and_then(|mut m| m.forget()),
            None => Ok(()),
        },
    };
    app.assistant.memory = None;
    app.assistant.message = Some(match result {
        Ok(()) => tl!("The coach has forgotten your progress.").to_string(),
        Err(error) => error,
    });
}

#[cfg(all(not(target_arch = "wasm32"), not(test)))]
fn profile_folder() -> Option<std::path::PathBuf> {
    wordcraft_control_key::settings_dir()
}

#[cfg(any(target_arch = "wasm32", test))]
fn profile_folder() -> Option<std::path::PathBuf> {
    None
}

fn now() -> i64 {
    let seconds = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    i64::try_from(seconds).unwrap_or(0)
}

/// The pane body. The pane area scrolls it.
pub(crate) fn show(app: &mut WordApp, ui: &mut Ui) {
    if cfg!(target_arch = "wasm32") {
        Text::new(tl!("The assistant is not available in the browser yet.")).show(ui);
        return;
    }
    same_document(app);
    if !app.assistant.saved.read {
        refresh_saved(app);
    }
    header(app, ui);
    let modes = [Entry::new(Mode::Coach, tl!("Coach")), Entry::new(Mode::Assist, tl!("Assist"))];
    if let Some(mode) = Segmented::new(tl!("Mode").to_string(), Bind::given(app.ui.assistant.mode), &modes).show(ui).value().copied() {
        app.ui.assistant.mode = mode;
        app.assistant.planned = None;
        app.assistant.message = None;
    }
    ready_to_send(app, ui);
    if !connected(app) {
        Notice::new(NoticeTone::Info, tl!("Add a key in Options > Assistant.").to_string()).show(ui);
        if Button::new(tl!("Open Options")).show(ui).clicked() {
            let _ = app.run("ui.backstage", json!({"value": true, "page": "options", "pane": "assistant"}));
        }
    }
    match app.ui.assistant.mode {
        Mode::Assist => assist(app, ui),
        Mode::Coach => coach(app, ui),
    }
    if app.ui.assistant.mode == Mode::Coach {
        Text::new(tl!("Coach mode: your text is never changed")).role(TypeRole::Caption).shade(Shade::Faint).show(ui);
    }
}

fn header(app: &WordApp, ui: &mut Ui) {
    let provider = app.ui.assistant.provider;
    let state =
        if connected(app) { fmt(tl!("{provider} · connected"), &[("provider", provider.label())]) } else { tl!("Not connected").to_string() };
    Text::new(state).role(TypeRole::Caption).shade(Shade::Faint).show(ui);
}

/// What the pane has to say now: the question before sending, the spinner, a notice or an error.
/// Drawn under the buttons and above the cards, so it is in view whatever the cards' length.
fn status(app: &mut WordApp, ui: &mut Ui) {
    progress(app, ui);
    if let Some(message) = app.assistant.message.clone() {
        Notice::new(NoticeTone::Info, message).show(ui);
    }
    if let Some(error) = app.assistant.error.clone() {
        let text = if error == Error::NoKey { tl!("Add a key in Options > Assistant.") } else { tl!(error.message()) };
        Notice::new(NoticeTone::Bad, text.to_string()).show(ui);
    }
}

/// The question before sending, as a card at the top of the pane: what will go, how much of it
/// and where to, with Send. Nothing leaves this computer until Send is pressed.
fn ready_to_send(app: &mut WordApp, ui: &mut Ui) {
    let Some(planned) = app.assistant.planned.clone() else { return };
    let mut go = None;
    Section::fixed(tl!("Ready to send").to_string()).show(ui, |ui, _| {
        Text::new(sending(&planned)).show(ui);
        if let Task::Instruct { instruction, .. } = &planned.request.task {
            Text::new(format!("“{instruction}”")).italic().shade(Shade::Faint).show(ui);
        }
        Row::new().show(ui, |ui, _| {
            if Button::new(tl!("Send")).variant(Variant::PRIMARY).show(ui).clicked() {
                go = Some(true);
            }
            if Button::new(tl!("Cancel")).show(ui).clicked() {
                go = Some(false);
            }
        });
        let after = if app.ui.assistant.ask_every_time {
            tl!("You can stop asking every time in Options > Assistant.").to_string()
        } else {
            fmt(tl!("You are asked this once. After that, requests go to {provider} straight away."), &[("provider", planned.provider.label())])
        };
        Text::new(after).role(TypeRole::Caption).shade(Shade::Faint).show(ui);
    });
    match go {
        Some(true) => confirm(app, Some(ui.ctx())),
        Some(false) => app.assistant.planned = None,
        None => {}
    }
}

/// The spinner while waiting, and Stop.
fn progress(app: &mut WordApp, ui: &mut Ui) {
    if app.assistant.running.as_ref().is_some_and(|r| !r.planned.test) {
        let mut halt = false;
        Row::new().show(ui, |ui, _| {
            Spinner::new().show(ui);
            Text::new(tl!("Thinking…")).show(ui);
            halt = Button::new(tl!("Stop")).show(ui).clicked();
        });
        if halt {
            stop(app);
        }
    }
}

fn assist(app: &mut WordApp, ui: &mut Ui) {
    let busy = app.assistant.running.is_some();
    let mut task = None;
    Row::new().show(ui, |ui, _| {
        if Button::new(tl!("Check")).enabled(!busy).show(ui).clicked() {
            task = Some(Task::Check);
        }
        if Button::new(tl!("Shorten")).enabled(!busy).show(ui).clicked() {
            task = Some(Task::Shorten);
        }
        if Button::new(tl!("Plainer")).enabled(!busy).show(ui).clicked() {
            task = Some(Task::Plainer);
        }
    });
    let field = TextField::new(label(tl!("Tell it what to do, or ask a question")), Bind::bound(&mut app.assistant.input))
        .placeholder(label(tl!("For example: is this ready to send? Or: write a thank-you letter")))
        .lines(3)
        .wraps()
        .submits()
        .submit_key(SubmitKey::Enter)
        .sizing(Sizing::FillWidth)
        .show(ui);
    let typed = !app.assistant.input.trim().is_empty();
    let clicked = Button::new(tl!("Go")).variant(Variant::PRIMARY).enabled(!busy && typed).show(ui).clicked();
    let go_clicked = clicked || (field.submitted && !busy && typed);
    Text::new(tl!("Enter sends it. Shift+Enter starts a new line.")).role(TypeRole::Caption).shade(Shade::Faint).show(ui);
    Text::new(tl!("Reads the whole document, or only the part you select. Nothing in it changes until you accept or insert."))
        .role(TypeRole::Caption)
        .shade(Shade::Faint)
        .show(ui);
    // Above the lesson planner, so what Go gives is in view and not under another tool.
    status(app, ui);
    cards(app, ui);
    let mut plan = false;
    Section::fixed(tl!("Plan a lesson").to_string()).show(ui, |ui, _| {
        Text::new(tl!("Topic")).role(TypeRole::Caption).shade(Shade::Faint).show(ui);
        TextField::new(label(tl!("Topic")), Bind::bound(&mut app.assistant.lesson_topic))
            .placeholder(label(tl!("For example: how rivers shape the land")))
            .sizing(Sizing::FillWidth)
            .show(ui);
        Text::new(tl!("Who it is for")).role(TypeRole::Caption).shade(Shade::Faint).show(ui);
        TextField::new(label(tl!("Who it is for")), Bind::bound(&mut app.assistant.lesson_for))
            .placeholder(label(tl!("For example: Year 8 geography")))
            .sizing(Sizing::FillWidth)
            .show(ui);
        let ready = !busy && !app.assistant.lesson_topic.trim().is_empty();
        plan = Button::new(tl!("Plan lesson pack")).enabled(ready).show(ui).clicked();
        Text::new(tl!("Plans a slide deck, a worksheet and a mark book that match, and saves them in Documents > Lesson packs. Only the topic and who it is for are sent."))
            .role(TypeRole::Caption)
            .shade(Shade::Faint)
            .show(ui);
    });
    if let Some(task) = task {
        ask(app, task, Some(ui.ctx()));
    } else if go_clicked {
        go(app, Some(ui.ctx()));
    } else if plan {
        plan_pack(app, Some(ui.ctx()));
    }
}

fn kind_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Spelling => "Spelling",
        Kind::Grammar => "Grammar",
        Kind::Punctuation => "Punctuation",
        Kind::Capital => "Capital letter",
        Kind::Clearer => "Optional",
        Kind::Edit => "Change",
    }
}

fn task_label(task: &Task) -> &'static str {
    match task {
        Task::Shorten => "Shorter version",
        Task::Plainer => "Plainer version",
        Task::WriteUp(_) => "Write-up",
        Task::Instruct { .. } => "Suggested rewrite",
        _ => "Answer",
    }
}

/// What a card's buttons asked for.
enum CardAction {
    Accept(usize),
    Dismiss(usize),
    Retry(Task),
    SavePack(wordcraft_assistant::pack::Pack),
    Open(std::path::PathBuf),
    InsertDraft(usize, String),
    Copy(String),
}

fn cards(app: &mut WordApp, ui: &mut Ui) {
    let shown = app.assistant.cards.clone();
    let mut all = false;
    let mut action = None;
    // What was said comes first, then the corrections, then ideas that are not mistakes.
    let first = shown.iter().position(|c| matches!(c, Card::Suggestion(_)));
    for (at, card) in shown.iter().enumerate() {
        match card {
            Card::Suggestion(_) => {
                if Some(at) == first {
                    corrections(app, ui, &shown, &mut all, &mut action);
                }
            }
            Card::Rewrite { task, original, replacement, .. } => {
                Section::fixed(tl!(task_label(task)).to_string()).show(ui, |ui, _| {
                    if matches!(task, Task::Instruct { .. }) {
                        // A correction can be a word or two in a long paragraph: show both.
                        Text::new(tl!("Before")).role(TypeRole::Caption).shade(Shade::Faint).show(ui);
                        Text::new(original.clone()).shade(Shade::Faint).show(ui);
                        Text::new(tl!("After")).role(TypeRole::Caption).shade(Shade::Faint).show(ui);
                    }
                    Text::new(replacement.clone()).show(ui);
                    let (from, to) =
                        (wordcraft_assistant::word_count(original).to_string(), wordcraft_assistant::word_count(replacement).to_string());
                    Text::new(fmt(tl!("{from} words, now {to}."), &[("from", &from), ("to", &to)]))
                        .role(TypeRole::Caption)
                        .shade(Shade::Faint)
                        .show(ui);
                    Row::new().show(ui, |ui, _| {
                        if Button::new(tl!("Accept")).show(ui).clicked() {
                            action = Some(CardAction::Accept(at));
                        }
                        let reject = if matches!(task, Task::Instruct { .. }) { tl!("Reject") } else { tl!("Dismiss") };
                        if Button::new(reject).show(ui).clicked() {
                            action = Some(CardAction::Dismiss(at));
                        }
                        if Button::new(tl!("Try again")).show(ui).clicked() {
                            action = Some(CardAction::Retry(task.clone()));
                        }
                    });
                });
            }
            // Said to the writer: it can be read and copied. Nothing here puts it in the document.
            Card::Text { text, .. } => {
                said(ui, |ui| {
                    paragraphs(ui, text);
                    if first.is_none() {
                        Row::new().show(ui, |ui, _| {
                            if Button::new(tl!("Copy")).show(ui).clicked() {
                                action = Some(CardAction::Copy(text.clone()));
                            }
                            if Button::new(tl!("Dismiss")).show(ui).clicked() {
                                action = Some(CardAction::Dismiss(at));
                            }
                        });
                    }
                });
            }
            Card::Draft { task, text } => {
                Section::fixed(tl!("Draft").to_string()).show(ui, |ui, _| {
                    paragraphs(ui, text);
                    Row::new().show(ui, |ui, _| {
                        if Button::new(tl!("Insert")).variant(Variant::PRIMARY).show(ui).clicked() {
                            action = Some(CardAction::InsertDraft(at, text.clone()));
                        }
                        if Button::new(tl!("Copy")).show(ui).clicked() {
                            action = Some(CardAction::Copy(text.clone()));
                        }
                        if Button::new(tl!("Try again")).show(ui).clicked() {
                            action = Some(CardAction::Retry(task.clone()));
                        }
                        if Button::new(tl!("Dismiss")).show(ui).clicked() {
                            action = Some(CardAction::Dismiss(at));
                        }
                    });
                    Text::new(tl!("Insert puts this in your document, after the paragraph your cursor is in."))
                        .role(TypeRole::Caption)
                        .shade(Shade::Faint)
                        .show(ui);
                });
            }
            Card::Pack(pack) => {
                Section::fixed(tl!("Lesson pack").to_string()).show(ui, |ui, _| {
                    Text::new(pack.title.clone()).role(TypeRole::BodyStrong).show(ui);
                    let (slides, questions, criteria) =
                        (pack.slides.len().to_string(), pack.questions.len().to_string(), pack.criteria.len().to_string());
                    Text::new(fmt(
                        tl!("{slides} slides, a worksheet of {questions} questions and a mark book with {criteria} things to mark."),
                        &[("slides", &slides), ("questions", &questions), ("criteria", &criteria)],
                    ))
                    .show(ui);
                    for slide in &pack.slides {
                        Text::new(format!("• {}", slide.title)).role(TypeRole::Caption).shade(Shade::Faint).show(ui);
                    }
                    Text::new(tl!("Read it through before you teach from it: the plan is a draft, and facts in it can be wrong."))
                        .role(TypeRole::Caption)
                        .shade(Shade::Faint)
                        .show(ui);
                    if let Some(saved) = app.assistant.pack_saved.clone() {
                        Notice::new(NoticeTone::Good, fmt(tl!("Saved in {folder}"), &[("folder", &saved.folder.display().to_string())])).show(ui);
                        for file in &saved.files {
                            let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            Text::new(format!("• {name}")).show(ui);
                        }
                        for note in &saved.notes {
                            Text::new(note.clone()).role(TypeRole::Caption).shade(Shade::Faint).show(ui);
                        }
                    }
                    Row::new().show(ui, |ui, _| {
                        let saving = app.assistant.pack_saving.is_some();
                        match app.assistant.pack_saved.as_ref().and_then(|s| s.files.get(1)).cloned() {
                            Some(worksheet) => {
                                if Button::new(tl!("Open worksheet")).variant(Variant::PRIMARY).show(ui).clicked() {
                                    action = Some(CardAction::Open(worksheet));
                                }
                            }
                            None if saving => {
                                Spinner::new().show(ui);
                                Text::new(tl!("Saving the three files…")).show(ui);
                            }
                            None => {
                                if Button::new(tl!("Save lesson pack")).variant(Variant::PRIMARY).show(ui).clicked() {
                                    action = Some(CardAction::SavePack(pack.clone()));
                                }
                            }
                        }
                        if !saving && Button::new(tl!("Dismiss")).show(ui).clicked() {
                            action = Some(CardAction::Dismiss(at));
                        }
                    });
                });
            }
        }
    }
    if all {
        accept_all(app);
    }
    match action {
        Some(CardAction::Accept(at)) => {
            accept(app, at);
        }
        Some(CardAction::Dismiss(at)) => {
            app.assistant.message = None;
            take_away(app, at);
        }
        Some(CardAction::Retry(task)) => ask(app, task, Some(ui.ctx())),
        Some(CardAction::SavePack(pack)) => save_pack(app, pack, Some(ui.ctx())),
        Some(CardAction::Open(path)) => {
            if let Err(why) = app.open_file(&path.to_string_lossy(), None) {
                app.assistant.message = Some(why);
            }
        }
        Some(CardAction::InsertDraft(at, text)) => {
            if insert_below(app, &text) {
                // Like Accept: once it is on the page the card goes, so it can't go in twice.
                app.assistant.cards.remove(at);
            } else {
                app.assistant.message = Some(changed());
            }
        }
        Some(CardAction::Copy(text)) => ui.ctx().copy_text(text),
        None => {}
    }
}

fn paragraphs(ui: &mut Ui, text: &str) {
    for paragraph in text.lines().filter(|line| !line.trim().is_empty()) {
        Text::new(paragraph.to_owned()).show(ui);
    }
}

/// The box holding what the Assistant says to the writer, marked as not part of the document.
fn said(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    let look = Look::of(ui);
    egui::Frame::new().fill(look.divider).corner_radius(10).inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        Text::new(tl!("Assistant, to you only")).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
        body(ui);
    });
}

/// The colours that tell what goes, what comes and what is only an idea: (behind, words).
struct Marks {
    gone: (Color32, Color32),
    come: (Color32, Color32),
    idea: (Color32, Color32),
}

impl Marks {
    /// Each pair is at least 4.5:1, in the light and the dark theme.
    fn of(look: &Look) -> Self {
        let c = Color32::from_rgb;
        if look.panel.r() < 128 {
            Self {
                gone: (c(0x43, 0x20, 0x2A), c(0xFF, 0xB4, 0xB4)),
                come: (c(0x17, 0x3D, 0x2C), c(0x9F, 0xE8, 0xBF)),
                idea: (c(0x25, 0x30, 0x5C), c(0xBC, 0xCA, 0xFF)),
            }
        } else {
            Self {
                gone: (c(0xFD, 0xE8, 0xE8), c(0xA3, 0x15, 0x15)),
                come: (c(0xDF, 0xF5, 0xE6), c(0x0B, 0x5C, 0x33)),
                idea: (c(0xE6, 0xEB, 0xFF), c(0x2A, 0x3B, 0xB0)),
            }
        }
    }
}

/// The corrections with Accept all, then the ideas that are not mistakes, folded away.
fn corrections(app: &mut WordApp, ui: &mut Ui, shown: &[Card], all: &mut bool, action: &mut Option<CardAction>) {
    let list = |optional: bool| -> Vec<(usize, &Suggestion)> {
        let found = shown.iter().enumerate().filter_map(|(at, card)| match card {
            Card::Suggestion(s) => Some((at, s)),
            _ => None,
        });
        found.filter(|(_, s)| s.kind.optional() == optional).collect()
    };
    let (needed, ideas) = (list(false), list(true));
    if !needed.is_empty() {
        let n = needed.len().to_string();
        // Changes the writer asked for are not faults of theirs.
        let heading = if needed.iter().all(|(_, s)| s.kind == Kind::Edit) { tl!("Changes · {n}") } else { tl!("Needs correcting · {n}") };
        Row::new().show(ui, |ui, _| {
            Text::new(fmt(heading, &[("n", &n)])).role(TypeRole::BodyStrong).show(ui);
            if needed.len() > 1 && Button::new(fmt(tl!("Accept all {n}"), &[("n", &n)])).show(ui).clicked() {
                *all = true;
            }
        });
        for (at, s) in needed {
            correction(ui, &app.assistant.source, at, s, action);
        }
    }
    if ideas.is_empty() {
        return;
    }
    let open = app.assistant.optional_open;
    let n = ideas.len().to_string();
    Row::new().show(ui, |ui, _| {
        let text = if ideas.len() == 1 {
            tl!("1 optional idea, not a mistake").to_string()
        } else {
            fmt(tl!("{n} optional ideas, not mistakes"), &[("n", &n)])
        };
        Text::new(text).show(ui);
        if Button::new(if open { tl!("Hide") } else { tl!("Show") }).show(ui).clicked() {
            app.assistant.optional_open = !open;
        }
    });
    if open {
        for (at, s) in ideas {
            correction(ui, &app.assistant.source, at, s, action);
        }
    }
}

/// One change: its tag, the writer's line, the new line, why, and the writer's choice.
fn correction(ui: &mut Ui, source: &str, at: usize, s: &Suggestion, action: &mut Option<CardAction>) {
    let look = Look::of(ui);
    let marks = Marks::of(&look);
    let (before, after) = around(source, &s.original);
    let (gone, come) = difference(&s.original, &s.replacement);
    let frame = egui::Frame::new().stroke(egui::Stroke::new(1.0, look.border)).corner_radius(10).inner_margin(egui::Margin::same(12));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        let (behind, ink) = if s.kind.optional() { marks.idea } else { marks.gone };
        egui::Frame::new().fill(behind).corner_radius(5).inner_margin(egui::Margin::symmetric(7, 2)).show(ui, |ui| {
            ui.label(egui::RichText::new(tl!(kind_label(s.kind))).font(look.caption.clone()).color(ink));
        });
        line(ui, &look, tl!("Yours"), &before, &gone, &after, marks.gone, true);
        line(ui, &look, tl!("New"), &before, &come, &after, marks.come, false);
        if !s.why.is_empty() {
            Text::new(s.why.clone()).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
        }
        Row::new().show(ui, |ui, _| {
            if Button::new(tl!("Accept")).id_salt(("gs-accept", at)).variant(Variant::PRIMARY).show(ui).clicked() {
                *action = Some(CardAction::Accept(at));
            }
            if Button::new(tl!("Keep mine")).id_salt(("gs-keep", at)).show(ui).clicked() {
                *action = Some(CardAction::Dismiss(at));
            }
        });
    });
}

/// "Yours" or "New" and its line, the words that differ marked.
#[allow(clippy::too_many_arguments)]
fn line(ui: &mut Ui, look: &Look, name: &str, before: &str, words: &[(String, bool)], after: &str, mark: (Color32, Color32), struck: bool) {
    let plain = egui::TextFormat { font_id: look.body.clone(), color: look.normal, ..Default::default() };
    let mut marked = egui::TextFormat { font_id: look.body.clone(), color: mark.1, background: mark.0, ..Default::default() };
    if struck {
        marked.strikethrough = egui::Stroke::new(1.0, mark.1);
    } else {
        marked.font_id = look.strong.clone();
    }
    let mut job = egui::text::LayoutJob::default();
    job.append(before, 0.0, plain.clone());
    for (text, changed) in words {
        // The mark stops at the last word, not after the space that follows it.
        let word = if *changed { text.trim_end() } else { "" };
        job.append(word, 0.0, marked.clone());
        job.append(&text[word.len()..], 0.0, plain.clone());
    }
    job.append(after, 0.0, plain);
    ui.horizontal_top(|ui| {
        let name = ui.painter().layout_no_wrap(name.to_owned(), look.caption.clone(), look.muted);
        // Both lines start at one place, whichever of the two names is longer.
        let width = name.size().x.max(38.0);
        let (rect, named) = ui.allocate_exact_size(egui::vec2(width, look.line_height), egui::Sense::hover());
        named.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, name.text()));
        let top = rect.center().y - name.size().y / 2.0;
        let left = if look.rtl { rect.right() - name.size().x } else { rect.left() };
        ui.painter().galley(egui::pos2(left, top), name.clone(), look.muted);
        ui.add(egui::Label::new(job).wrap());
    });
}

/// The rest of the sentence round `words`, cut to a readable length. Empty when they are not there.
pub(crate) fn around(source: &str, words: &str) -> (String, String) {
    const MOST: usize = 48;
    let Some(at) = source.find(words) else { return Default::default() };
    let end = at + words.len();
    let para = source[..at].rfind('\n').map_or(0, |n| n + 1);
    let close = source[end..].find('\n').map_or(source.len(), |n| end + n);
    let stops = [". ", "! ", "? "];
    let from = stops.iter().filter_map(|s| source[para..at].rfind(s).map(|n| para + n + s.len())).max().unwrap_or(para);
    let done = words.trim_end().ends_with(['.', '!', '?']);
    let to = if done { end } else { stops.iter().filter_map(|s| source[end..close].find(s).map(|n| end + n + 1)).min().unwrap_or(close) };
    let (mut before, mut after) = (source[from..at].to_owned(), source[end..to].to_owned());
    if before.chars().count() > MOST {
        let tail: String = before.chars().skip(before.chars().count() - MOST).collect();
        before = format!("…{}", tail.split_once(' ').map_or(tail.as_str(), |(_, rest)| rest));
    }
    if after.chars().count() > MOST {
        let head: String = after.chars().take(MOST).collect();
        after = format!("{}…", head.rsplit_once(' ').map_or(head.as_str(), |(rest, _)| rest));
    }
    (before, after)
}

/// Runs of words, and whether each is only on this side.
pub(crate) type Runs = Vec<(String, bool)>;

/// The words of both versions, marked where they differ.
pub(crate) fn difference(old: &str, new: &str) -> (Runs, Runs) {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.split_inclusive(' ').collect(), new.split_inclusive(' ').collect());
    if a.len() * b.len() > 60_000 {
        return (vec![(old.to_owned(), true)], vec![(new.to_owned(), true)]);
    }
    let same = |i: usize, j: usize| a[i].trim_end() == b[j].trim_end();
    // The longest run of words both keep, from each pair of places on.
    let mut kept = vec![vec![0u16; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            kept[i][j] = if same(i, j) { kept[i + 1][j + 1] + 1 } else { kept[i + 1][j].max(kept[i][j + 1]) };
        }
    }
    fn push(runs: &mut Runs, word: &str, changed: bool) {
        match runs.last_mut() {
            Some((text, was)) if *was == changed => text.push_str(word),
            _ => runs.push((word.to_owned(), changed)),
        }
    }
    let (mut left, mut right) = (Runs::new(), Runs::new());
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && same(i, j) {
            push(&mut left, a[i], false);
            push(&mut right, b[j], false);
            (i, j) = (i + 1, j + 1);
        } else if j == b.len() || (i < a.len() && kept[i + 1][j] >= kept[i][j + 1]) {
            push(&mut left, a[i], true);
            i += 1;
        } else {
            push(&mut right, b[j], true);
            j += 1;
        }
    }
    (left, right)
}

fn coach(app: &mut WordApp, ui: &mut Ui) {
    let tabs = [Entry::new(CoachTab::Feedback, tl!("Feedback")), Entry::new(CoachTab::Grow, tl!("Grow")), Entry::new(CoachTab::Ideas, tl!("Ideas"))];
    if let Some(tab) = Segmented::new(tl!("Coach").to_string(), Bind::given(app.assistant.coach_tab), &tabs).show(ui).value().copied() {
        app.assistant.coach_tab = tab;
        app.assistant.planned = None;
        app.assistant.message = None;
    }
    match app.assistant.coach_tab {
        CoachTab::Feedback => feedback(app, ui),
        CoachTab::Grow => {
            grow(app, ui);
            status(app, ui);
        }
        CoachTab::Ideas => {
            idea_bank(app, ui);
            status(app, ui);
        }
    }
}

fn feedback(app: &mut WordApp, ui: &mut Ui) {
    let tones = [Entry::new(Tone::Calm, tl!("Calm")), Entry::new(Tone::Balanced, tl!("Balanced")), Entry::new(Tone::Harsh, tl!("Harsh"))];
    if let Some(tone) = Segmented::new(tl!("Tone").to_string(), Bind::given(app.ui.assistant.tone), &tones).show(ui).value().copied() {
        app.ui.assistant.tone = tone;
    }
    let busy = app.assistant.running.is_some();
    let tone = app.ui.assistant.tone;
    let other_tone = !app.assistant.fixes.is_empty() && app.assistant.fixes_tone.is_some_and(|t| t != tone);
    if other_tone {
        Text::new(tl!("Same notes, new tone: only the wording changes. Each note keeps its problem and its place."))
            .role(TypeRole::Caption)
            .shade(Shade::Faint)
            .show(ui);
        if Button::new(tl!("Say these notes in this tone")).enabled(!busy).show(ui).clicked() {
            retone(app, Some(ui.ctx()));
        }
    } else {
        Text::new(tl!("The tone changes how the notes are put, not how strict the coach is. Each new read is a fresh look."))
            .role(TypeRole::Caption)
            .shade(Shade::Faint)
            .show(ui);
    }
    if Button::new(tl!("Read my writing")).enabled(!busy).show(ui).clicked() {
        ask(app, Task::Feedback(tone), Some(ui.ctx()));
    }
    status(app, ui);
    let shown = app.assistant.fixes.clone();
    if shown.is_empty() {
        your_progress(app, ui);
        return;
    }
    Text::new(tl!("Top 3 fixes")).role(TypeRole::BodyStrong).show(ui);
    let mut action = None;
    for (at, card) in shown.iter().enumerate() {
        Section::fixed(card.fix.title.clone()).show(ui, |ui, _| {
            if !card.fix.quote.is_empty() {
                Text::new(format!("“{}”", card.fix.quote)).italic().shade(Shade::Faint).show(ui);
            }
            Text::new(card.fix.note.clone()).show(ui);
            if card.accepted {
                Text::new(tl!("Accepted")).role(TypeRole::Caption).shade(Shade::Faint).show(ui);
                return;
            }
            Row::new().show(ui, |ui, _| {
                if Button::new(tl!("Accept")).show(ui).clicked() {
                    action = Some((at, true));
                }
                if Button::new(tl!("Not for me")).show(ui).clicked() {
                    action = Some((at, false));
                }
            });
        });
    }
    match action {
        Some((at, true)) => accept_fix(app, at),
        Some((at, false)) => {
            app.assistant.fixes.remove(at);
        }
        None => {}
    }
    Text::new(tl!("Accept a fix to keep it as a note on the page, revise in your own words, then send it back for another read."))
        .role(TypeRole::Caption)
        .shade(Shade::Faint)
        .show(ui);
    your_progress(app, ui);
}

/// The lines of the progress card: what keeps coming up and what has eased, most first. Pure, so
/// tests can read it without drawing.
pub(crate) fn progress_lines(trends: &[memory::Trend]) -> Vec<String> {
    let days = memory::WINDOW_DAYS.to_string();
    trends
        .iter()
        .filter(|t| t.recent > 0 || t.easing())
        .take(3)
        .map(|t| {
            let area = tl!(t.area.label()).to_string();
            let recent = t.recent.to_string();
            let before = t.before.to_string();
            let values = [("area", area.as_str()), ("n", recent.as_str()), ("before", before.as_str()), ("days", days.as_str())];
            if t.easing() {
                fmt(tl!("{area}: {n} in the last {days} days, down from {before}"), &values)
            } else {
                fmt(tl!("{area}: {n} in the last {days} days"), &values)
            }
        })
        .collect()
}

/// Your progress: the kinds of problem the coach keeps finding, from the memory on this computer.
fn your_progress(app: &mut WordApp, ui: &mut Ui) {
    let today = memory::day_of(now());
    let Some(memory) = coach_memory(app) else { return };
    if memory.reads().is_empty() {
        return;
    }
    let trends = memory.trends(today);
    let (kept, given) = memory.kept();
    let lines = progress_lines(&trends);
    let focus = trends.iter().find(|t| t.recent > 0).map(|t| t.area);
    Section::fixed(tl!("Your progress").to_string()).show(ui, |ui, _| {
        if lines.is_empty() {
            Text::new(tl!("No reads in the last two months yet.")).shade(Shade::Faint).show(ui);
        }
        for line in &lines {
            Text::new(line.clone()).show(ui);
        }
        if let Some(area) = focus {
            Text::new(fmt(tl!("To try next: {tip}"), &[("tip", tl!(area.tip()))])).italic().show(ui);
        }
        let (kept, given) = (kept.to_string(), given.to_string());
        Text::new(fmt(tl!("You kept {kept} of {given} notes as comments."), &[("kept", &kept), ("given", &given)]))
            .role(TypeRole::Caption)
            .shade(Shade::Faint)
            .show(ui);
        Text::new(tl!("Kept on this computer. Only these counts go with a read, never earlier writing or notes."))
            .role(TypeRole::Caption)
            .shade(Shade::Faint)
            .show(ui);
    });
}

fn grow(app: &mut WordApp, ui: &mut Ui) {
    Text::new(tl!("The coach asks and suggests the order. It never writes the sentences.")).role(TypeRole::Caption).shade(Shade::Faint).show(ui);
    let busy = app.assistant.running.is_some();
    let Some(question) = app.assistant.grow.question.clone() else {
        let asked = app.assistant.grow.answers.len();
        let start = if asked == 0 { tl!("Ask me the first question") } else { tl!("Start again") };
        if Button::new(start).enabled(!busy).show(ui).clicked() {
            app.assistant.grow = Grow::default();
            ask(app, Task::Grow { answers: Vec::new() }, Some(ui.ctx()));
        }
        return;
    };
    let number = (app.assistant.grow.answers.len() + 1).to_string();
    Text::new(fmt(tl!("Question {n} of {total}"), &[("n", &number), ("total", &GROW_QUESTIONS.to_string())]))
        .role(TypeRole::Caption)
        .shade(Shade::Faint)
        .show(ui);
    Text::new(question).role(TypeRole::BodyStrong).show(ui);
    let field = TextField::new(label(tl!("Your answer")), Bind::bound(&mut app.assistant.grow.answer))
        .lines(3)
        .wraps()
        .submits()
        .submit_key(SubmitKey::Enter)
        .sizing(Sizing::FillWidth)
        .show(ui);
    let mut step = None;
    let answered = !app.assistant.grow.answer.trim().is_empty();
    Row::new().show(ui, |ui, _| {
        if Button::new(tl!("Skip")).enabled(!busy).show(ui).clicked() {
            step = Some(false);
        }
        let clicked = Button::new(tl!("Add to outline")).enabled(!busy && answered).show(ui).clicked();
        if clicked || (field.submitted && !busy && answered) {
            step = Some(true);
        }
    });
    match step {
        Some(true) => add_to_outline(app, Some(ui.ctx())),
        Some(false) => next_question(app, String::new(), Some(ui.ctx())),
        None => {}
    }
}

fn idea_bank(app: &mut WordApp, ui: &mut Ui) {
    Text::new(tl!("Nothing here is written for you.")).role(TypeRole::Caption).shade(Shade::Faint).show(ui);
    let field = TextField::new(label(tl!("New idea")), Bind::bound(&mut app.assistant.idea))
        .placeholder(label(tl!("Type a thought, a line you overheard, a memory...")))
        .lines(3)
        .wraps()
        .submits()
        .submit_key(SubmitKey::Enter)
        .sizing(Sizing::FillWidth)
        .show(ui);
    let typed = app.assistant.idea.trim().to_owned();
    let clicked = Button::new(tl!("Add idea")).enabled(!typed.is_empty()).show(ui).clicked();
    if clicked || (field.submitted && !typed.is_empty()) {
        add_idea(app, &typed);
    }
    let listed: Vec<ideas::Idea> = bank(app).map(|b| b.list().to_vec()).unwrap_or_default();
    let mut remove = None;
    for idea in &listed {
        Section::fixed(label("")).show(ui, |ui, _| {
            Text::new(idea.text.clone()).show(ui);
            if Button::new(tl!("Remove")).show(ui).clicked() {
                remove = Some(idea.id);
            }
        });
    }
    if let Some(id) = remove
        && let Some(bank) = bank(app)
        && let Err(error) = bank.remove(id)
    {
        app.assistant.message = Some(error);
    }
}

/// Add idea: keeps `text` in the idea bank, in the profile folder.
pub(crate) fn add_idea(app: &mut WordApp, text: &str) {
    let saved = match bank(app) {
        Some(bank) => bank.add(text, now()).map(|_| ()),
        None => Err(tl!("Ideas can't be saved on this device.").to_string()),
    };
    match saved {
        Ok(()) => app.assistant.idea.clear(),
        Err(error) => app.assistant.message = Some(error),
    }
}

/// Options › Assistant. Returns whether a setting changed.
pub(crate) fn options_page(app: &mut WordApp, ui: &mut Ui) -> bool {
    if cfg!(target_arch = "wasm32") {
        Text::new(tl!("The assistant is not available in the browser yet.")).show(ui);
        return false;
    }
    if !app.assistant.saved.read {
        refresh_saved(app);
    }
    let mut changed = false;
    Text::new(tl!("Choose who answers. The assistant is off until one of these is connected.")).show(ui);
    if let Some(on) =
        Checkbox::new(Bind::given(app.ui.assistant.ask_every_time)).label(tl!("Ask every time before anything is sent")).show(ui).value().copied()
    {
        app.ui.assistant.ask_every_time = on;
        changed = true;
    }
    if let Some(on) =
        Checkbox::new(Bind::given(app.ui.assistant.remember)).label(tl!("Let the coach remember what it finds")).show(ui).value().copied()
    {
        app.ui.assistant.remember = on;
        app.assistant.memory = None;
        changed = true;
    }
    Row::new().show(ui, |ui, _| {
        Text::new(tl!("The kinds of problem each read finds stay on this computer, and only their counts are sent."))
            .role(TypeRole::Caption)
            .shade(Shade::Faint)
            .show(ui);
        if Button::new(tl!("Forget my progress")).show(ui).clicked() {
            forget_progress(app);
        }
    });
    let who = [Entry::new(Provider::Claude, tl!("Claude")), Entry::new(Provider::OpenAi, tl!("OpenAI"))];
    if let Some(provider) = Segmented::new(tl!("Who answers").to_string(), Bind::given(app.ui.assistant.provider), &who).show(ui).value().copied() {
        app.ui.assistant.provider = provider;
        app.assistant.test_result = None;
        changed = true;
    }
    for provider in Provider::ALL {
        provider_keys(app, ui, provider);
    }
    Text::new(tl!("Keys stay in this device's keychain. They are never synced or sent to Gradespace."))
        .role(TypeRole::Caption)
        .shade(Shade::Faint)
        .show(ui);
    Text::new(tl!("What you send goes straight from this computer to the service you chose, under your own account with it and its terms. Gradespace does not see it."))
        .role(TypeRole::Caption)
        .shade(Shade::Faint)
        .show(ui);
    changed
}

fn provider_keys(app: &mut WordApp, ui: &mut Ui, provider: Provider) {
    let at = slot(provider);
    Section::fixed(tl!(provider.label()).to_string()).show(ui, |ui, _| {
        let how = match provider {
            Provider::Claude => tl!(
                "Claude does not allow signing in with a Claude plan inside other apps, so a key is needed. Make one under API keys in the Claude Console; use is billed there, apart from any Claude plan."
            ),
            Provider::OpenAi => tl!(
                "A ChatGPT plan does not include use from other apps, so a key is needed. Make one under API keys on OpenAI's API platform; use is billed there, apart from any ChatGPT plan."
            ),
        };
        Text::new(how).role(TypeRole::Caption).shade(Shade::Faint).show(ui);
        match app.assistant.saved.endings[at].clone() {
            Some(ending) => saved_key(app, ui, provider, &ending),
            None => {
                TextField::new(label(tl!("API key")), Bind::bound(&mut app.assistant.typed[at])).placeholder(label(tl!("API key"))).masked().show(ui);
                let typed = !app.assistant.typed[at].trim().is_empty();
                if Button::new(tl!("Save")).enabled(typed).show(ui).clicked() {
                    save_key(app, provider);
                }
            }
        }
    });
}

fn saved_key(app: &mut WordApp, ui: &mut Ui, provider: Provider, ending: &str) {
    let text = if ending.is_empty() { tl!("Saved").to_string() } else { fmt(tl!("Saved (ends in {ending})"), &[("ending", ending)]) };
    Text::new(text).show(ui);
    let busy = app.assistant.running.is_some();
    let (mut test, mut remove) = (false, false);
    Row::new().show(ui, |ui, _| {
        test = Button::new(tl!("Test")).enabled(!busy).show(ui).clicked();
        remove = Button::new(tl!("Remove")).enabled(!busy).show(ui).clicked();
    });
    if test {
        app.assistant.test_result = None;
        let request = Request::new(Task::Ping, String::new());
        let document = app.session.document_id();
        send(app, Planned { request, scope: Scope::Document, provider, test: true, document }, Some(ui.ctx()));
    }
    if remove {
        remove_key(app, provider);
    }
    let testing = app.assistant.running.as_ref().is_some_and(|r| r.planned.test && r.planned.provider == provider);
    if testing {
        Row::new().show(ui, |ui, _| {
            Spinner::new().show(ui);
            Text::new(tl!("Testing…")).show(ui);
        });
    } else if app.ui.assistant.provider == provider {
        match app.assistant.test_result.clone() {
            Some(Ok(())) => {
                Notice::new(NoticeTone::Good, tl!("Connected").to_string()).show(ui);
            }
            Some(Err(error)) => {
                Notice::new(NoticeTone::Bad, tl!(error.message()).to_string()).show(ui);
            }
            None => {}
        }
    }
}

/// Saves the typed key for `provider` in the keychain and forgets what was typed.
pub(crate) fn save_key(app: &mut WordApp, provider: Provider) {
    let at = slot(provider);
    let key = Secret::new(std::mem::take(&mut app.assistant.typed[at]));
    match app.assistant.keys.store(provider, &key) {
        Ok(()) => {
            app.ui.assistant.provider = provider;
            app.assistant.test_result = None;
        }
        Err(error) => app.assistant.message = Some(error),
    }
    refresh_saved(app);
}

pub(crate) fn remove_key(app: &mut WordApp, provider: Provider) {
    if let Err(error) = app.assistant.keys.remove(provider) {
        app.assistant.message = Some(error);
    }
    app.ui.assistant.agreed[slot(provider)] = false;
    app.assistant.test_result = None;
    refresh_saved(app);
}

/// Sample answers for screenshots and the wording audit. Nothing is sent and no service is named
/// as having answered; no command reaches this.
#[doc(hidden)]
pub fn show_samples(app: &mut WordApp) {
    // A made-up key in memory, and a transport that sends nothing: a sample screen reaches neither
    // the keychain nor a service.
    let keys = MemoryKeys::default();
    let _ = keys.store(Provider::Claude, &Secret::new("sample-key-not-real-4f2a"));
    app.assistant.keys = Arc::new(keys);
    app.assistant.transport = Arc::new(Offline);
    refresh_saved(app);
    let st = &mut app.assistant;
    st.cards = vec![
        Card::Suggestion(Suggestion {
            kind: Kind::Spelling,
            original: "recieve".to_owned(),
            replacement: "receive".to_owned(),
            why: "Spelling: i before e here.".to_owned(),
        }),
        Card::Suggestion(Suggestion {
            kind: Kind::Grammar,
            original: "Their going".to_owned(),
            replacement: "They are going".to_owned(),
            why: "“Their” shows ownership; this needs “they are”.".to_owned(),
        }),
        Card::Suggestion(Suggestion {
            kind: Kind::Clearer,
            original: "is the obvious reason".to_owned(),
            replacement: "is the reason people give first".to_owned(),
            why: "“Obvious” can sound short with the reader.".to_owned(),
        }),
    ];
    // What Go says first, above the corrections it brings.
    st.cards.insert(
        0,
        Card::Text {
            task: Task::Instruct { instruction: "can this be sent as is?".to_owned(), target: Target::Document },
            text: "Not yet. It needs two corrections first, both below. Nothing else is wrong.".to_owned(),
        },
    );
    // What Go gives when most of a paragraph changes: the before and the after.
    st.cards.insert(
        0,
        Card::Rewrite {
            task: Task::Instruct { instruction: "correct this".to_owned(), target: Target::Document },
            original: "Rent is the obvious reason, but its not the best one. A shared room put your work next to work you would never of seen otherwise."
                .to_owned(),
            replacement: "Rent is the obvious reason, but it’s not the best one. A shared room puts your work next to work you would never have seen otherwise."
                .to_owned(),
            scope: Scope::Document,
        },
    );
    st.source = "Every Thursday evening the studio fills up. We recieve people from six streets away. Their going to share the room because rent is the obvious reason.".to_owned();
    st.optional_open = true;
    st.input = "correct this".to_owned();
    st.fixes = vec![
        FixCard {
            fix: Fix {
                title: "Opening".to_owned(),
                note: "The first paragraph describes the room before we know why it matters. Think about what a reader needs to care about first."
                    .to_owned(),
                quote: "Every Thursday evening".to_owned(),
                area: memory::Area::Structure,
            },
            accepted: true,
        },
        FixCard {
            fix: Fix {
                title: "Show, don't tell".to_owned(),
                note: "You tell us the cross-talk is the point. Is there a moment you saw that would let the reader see it too?".to_owned(),
                quote: "The cross-talk is the point.".to_owned(),
                area: memory::Area::Evidence,
            },
            accepted: false,
        },
        FixCard {
            fix: Fix {
                title: "Tense".to_owned(),
                note: "The piece moves between present and past. Decide which one the reader should stay in.".to_owned(),
                quote: String::new(),
                area: memory::Area::Grammar,
            },
            accepted: false,
        },
    ];
    st.grow.question = Some("What should the reader feel when they finish?".to_owned());
    st.grow.answers = vec![(String::new(), String::new()); 2];
    // A few earlier reads, held in memory only: the person's own memory file is not read or written.
    let today = memory::day_of(now());
    let mut remembered = memory::Memory::default();
    use memory::Area::{Clarity, Evidence, Grammar, LongSentences, Purpose, Structure};
    for (ago, areas) in [
        (50, [Structure, LongSentences, Grammar]),
        (41, [Structure, Clarity, LongSentences]),
        (33, [Structure, Evidence, Grammar]),
        (12, [Clarity, Evidence, Purpose]),
        (3, [Clarity, Structure, Evidence]),
    ] {
        let _ = remembered.record(today - ago, &areas);
    }
    let _ = remembered.keep(4, 0);
    let _ = remembered.keep(5, 1);
    st.memory = Some(remembered);
    // The notes were read in Balanced and Harsh is now chosen, so the pane offers to reword them.
    st.fixes_tone = Some(Tone::Balanced);
    app.ui.assistant.tone = Tone::Harsh;
    // An instruction waiting for Send, so the question before sending is on show.
    let text = "Rent is the obvious reason, but its not the best one. A shared room put your work next to work you would never of seen otherwise."
        .to_owned();
    let document = app.session.document_id();
    let task = Task::Instruct { instruction: "correct this".to_owned(), target: Target::Document };
    let scope = Scope::Document;
    app.assistant.planned = Some(Planned { request: Request::new(task, text), scope, provider: Provider::Claude, test: false, document });
}

/// The question before sending: what will leave this computer, how much of it, and where to.
/// The count is of all the writer's words that go: the text and any question, instruction or
/// A lesson pack on show in the Assist tab, saved, for screenshots. Nothing is sent or written.
pub fn show_pack_sample(app: &mut WordApp) {
    // A made-up key in memory and a transport that sends nothing, set before the pane opens: a
    // sample screen must reach neither the keychain (which would stop to ask) nor a service.
    let keys = MemoryKeys::default();
    let _ = keys.store(Provider::Claude, &Secret::new("sample-key-not-real-4f2a"));
    app.assistant.keys = Arc::new(keys);
    app.assistant.transport = Arc::new(Offline);
    open(app, &json!({"mode": "assist"}));
    let st = &mut app.assistant;
    st.planned = None;
    st.lesson_topic = "How rivers shape the land".to_owned();
    st.lesson_for = "Year 8 geography".to_owned();
    let reply = r#"{"title": "How rivers shape the land", "objectives": ["Name the four kinds of erosion"],
        "slides": [{"title": "Rivers at work", "points": ["a"]}, {"title": "Erosion: how rivers wear land away", "points": ["a"]},
        {"title": "Transport: how rivers carry their load", "points": ["a"]}, {"title": "Deposition: when rivers drop their load", "points": ["a"]},
        {"title": "Landforms along the river", "points": ["a"]}, {"title": "Recap", "points": ["a"]}],
        "questions": ["a", "b", "c", "d", "e", "f", "g", "h"], "criteria": ["Key terms", "Processes", "Explanations", "Landforms"]}"#;
    if let Some(pack) = wordcraft_assistant::pack::Pack::parse(reply) {
        st.cards = vec![Card::Pack(pack)];
    }
    st.pack_saved = Some(crate::lesson_pack::Saved {
        folder: "Documents/Lesson packs/How rivers shape the land".into(),
        files: vec!["Slides.pptx".into(), "Worksheet.docx".into(), "Mark book.xlsx".into()],
        notes: Vec::new(),
    });
}

/// earlier answers, not only the selection.
pub(crate) fn sending(planned: &Planned) -> String {
    use wordcraft_assistant::word_count;
    let request = &planned.request;
    let theirs = match &request.task {
        Task::Ask(extra) | Task::WriteUp(extra) | Task::Instruct { instruction: extra, .. } => word_count(extra),
        Task::Grow { answers } => answers.iter().map(|(q, a)| word_count(q) + word_count(a)).sum(),
        _ => 0,
    };
    if let Task::LessonPack { topic, audience } = &request.task {
        let words = (word_count(topic) + word_count(audience)).to_string();
        return fmt(
            tl!("This sends the topic and who the lesson is for to {provider}: {n} words in all. Nothing from your document is sent."),
            &[("n", words.as_str()), ("provider", planned.provider.label())],
        );
    }
    let words = (word_count(&request.text) + theirs).to_string();
    let values = [("n", words.as_str()), ("provider", planned.provider.label())];
    if matches!(request.task, Task::Retone { .. }) {
        return fmt(tl!("This sends the coach's notes, not your writing, to {provider}: {n} words in all."), &values);
    }
    let what = match planned.scope {
        Scope::Selection { .. } => fmt(tl!("This sends your selection to {provider}: {n} words in all."), &values),
        Scope::Whole { .. } => fmt(tl!("This sends the whole document to {provider}: {n} words in all."), &values),
        Scope::Blank => {
            fmt(tl!("This sends what you asked for to {provider}: {n} words in all. Your document is empty, so nothing else goes."), &values)
        }
        Scope::Document => fmt(tl!("Nothing is selected, so this sends the whole document to {provider}: {n} words in all."), &values),
    };
    if request.history.is_empty() {
        return what;
    }
    format!("{what} {}", tl!("With it go counts of the kinds of problem earlier reads found, never earlier writing or notes."))
}
