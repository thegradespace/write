//! The Assistant pane: nothing is sent before the writer says so, an accepted suggestion is one
//! undo step, the coach never changes the text, and no key reaches the saved settings.

use super::*;
use crate::assistant::{self, Card, MemoryKeys};
use egui_kittest::kittest::Queryable;
use wordcraft_assistant::{Error, KeyStore, Mode, Prompt, Provider, Secret, Task, Tone, Transport};

/// The made-up key the tests save. It is no service's key.
const KEY: &str = "test-key-never-sent-9z8y";

/// Answers every request with the same reply, and keeps what it was asked.
struct Scripted {
    reply: String,
    asked: std::sync::Mutex<Vec<String>>,
}

impl Transport for Scripted {
    fn send(&self, _: Provider, _: &Secret, prompt: &Prompt) -> Result<String, Error> {
        self.asked.lock().unwrap().push(prompt.user.clone());
        Ok(self.reply.clone())
    }
}

/// An app holding `text`, a saved key, and a service that answers `reply`.
fn app_with(text: &str, reply: &str) -> (WordApp, Arc<Scripted>) {
    let mut a = app();
    a.run("text.insert", json!({"text": text})).unwrap();
    let keys = MemoryKeys::default();
    keys.store(Provider::Claude, &Secret::new(KEY)).unwrap();
    a.assistant.keys = Arc::new(keys);
    let service = Arc::new(Scripted { reply: reply.to_owned(), asked: Default::default() });
    a.assistant.transport = service.clone();
    assistant::open(&mut a, &json!({"mode": "assist"}));
    (a, service)
}

fn text(a: &mut WordApp) -> String {
    a.run("document.text", json!({})).unwrap()["text"].as_str().unwrap().to_owned()
}

/// Waits for the request in flight to be answered.
fn settle(a: &mut WordApp) {
    for _ in 0..2000 {
        assistant::poll(a);
        if a.assistant.running.is_none() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the request was never answered");
}

const CHECK: &str = r#"[{"kind":"spelling","original":"recieve","replacement":"receive","why":"Spelling."}]"#;
const FIXES: &str = r#"[{"title":"Opening","note":"Say why it matters first.","quote":"recieve the parcel"},
{"title":"Detail","note":"Which parcel?","quote":""},{"title":"Ending","note":"It stops short.","quote":""}]"#;

#[test]
fn nothing_is_sent_before_send() {
    let (mut a, service) = app_with("I will recieve the parcel tomorrow.", CHECK);
    assert!(a.ui.assistant.ask_first, "asking first is the default");
    assistant::ask(&mut a, Task::Check, None);
    assert_eq!(a.assistant.sent, 0);
    assert!(a.assistant.running.is_none() && a.assistant.planned.is_some(), "the request waits for Send");
    std::thread::sleep(std::time::Duration::from_millis(30));
    assert!(service.asked.lock().unwrap().is_empty(), "nothing reached the service");

    // Cancel drops it; Send sends it, once.
    a.assistant.planned = None;
    assistant::confirm(&mut a, None);
    assert_eq!(a.assistant.sent, 0);
    assistant::ask(&mut a, Task::Check, None);
    assistant::confirm(&mut a, None);
    settle(&mut a);
    assert_eq!(a.assistant.sent, 1);
    let asked = service.asked.lock().unwrap();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].contains("recieve the parcel"), "the document's text is what was sent");
    assert!(!asked[0].contains(KEY), "the key is no part of the prompt");
}

#[test]
fn an_accepted_suggestion_changes_the_text_and_one_undo_restores_it() {
    let before = "I will recieve the parcel tomorrow.";
    let (mut a, _) = app_with(before, CHECK);
    a.ui.assistant.ask_first = false;
    assistant::ask(&mut a, Task::Check, None);
    settle(&mut a);
    assert!(matches!(a.assistant.cards.as_slice(), [Card::Suggestion(s)] if s.replacement == "receive"), "{:?}", a.assistant.cards);
    assert_eq!(text(&mut a).trim_end(), before, "a card alone changes nothing");

    assert!(assistant::accept(&mut a, 0));
    assert_eq!(text(&mut a).trim_end(), "I will receive the parcel tomorrow.");
    assert!(a.assistant.cards.is_empty(), "the accepted card goes");
    a.run("edit.undo", json!({})).unwrap();
    assert_eq!(text(&mut a).trim_end(), before, "one undo takes the whole change back");
}

#[test]
fn accepting_after_the_text_changed_does_nothing_and_says_so() {
    let (mut a, _) = app_with("I will recieve the parcel tomorrow.", CHECK);
    a.ui.assistant.ask_first = false;
    assistant::ask(&mut a, Task::Check, None);
    settle(&mut a);
    // The writer fixes the word by hand before pressing Accept.
    a.run("select.all", json!({})).unwrap();
    a.run("text.insert", json!({"text": "I will get the parcel tomorrow."})).unwrap();
    let edited = text(&mut a);

    assert!(!assistant::accept(&mut a, 0));
    assert_eq!(text(&mut a), edited, "nothing was changed");
    assert_eq!(a.assistant.message.as_deref(), Some("This part of the document has changed. Run the check again."));
    assert_eq!(a.assistant.cards.len(), 1, "the card stays for the writer to dismiss");
}

#[test]
fn a_coach_fix_becomes_a_comment_and_the_text_stays_as_it_was() {
    let (mut a, service) = app_with("I will recieve the parcel tomorrow.", FIXES);
    a.ui.assistant.ask_first = false;
    a.ui.assistant.mode = Mode::Coach;
    let before = text(&mut a);
    assistant::ask(&mut a, Task::Feedback(Tone::Harsh), None);
    settle(&mut a);
    assert_eq!(a.assistant.fixes.len(), 3);
    assert!(service.asked.lock().unwrap().len() == 1);
    assert!(a.assistant.cards.is_empty(), "the coach offers no replacement text");

    let comments = |a: &mut WordApp| a.run("review.comments", json!({})).unwrap().to_string();
    assert!(!comments(&mut a).contains("Say why it matters first."));
    assistant::accept_fix(&mut a, 0);
    assert!(a.assistant.fixes[0].accepted);
    assert!(comments(&mut a).contains("Say why it matters first."), "the note is kept as a comment: {}", comments(&mut a));
    assert_eq!(text(&mut a), before, "the document's text is byte for byte what the writer wrote");
    // A fix with no quote is kept at the caret, and still changes nothing.
    assistant::accept_fix(&mut a, 1);
    assert!(a.assistant.fixes[1].accepted);
    assert_eq!(text(&mut a), before);
}

#[test]
fn the_key_is_never_in_the_saved_settings() {
    let mut a = app();
    a.assistant.typed[0] = KEY.to_owned();
    assistant::save_key(&mut a, Provider::Claude);
    assert!(a.assistant.typed[0].is_empty(), "what was typed is forgotten once saved");
    assert_eq!(a.assistant.saved.endings[0].as_deref(), Some("9z8y"));
    assert_eq!(a.assistant.keys.read(Provider::Claude).unwrap().unwrap().expose(), KEY);
    let saved = serde_json::to_string(&a.ui).unwrap();
    assert!(saved.contains("\"assistant\""), "the pane's choices are saved");
    assert!(!saved.contains(KEY) && !saved.contains("9z8y"), "no key, nor its ending, is in the settings");

    assistant::remove_key(&mut a, Provider::Claude);
    assert_eq!(a.assistant.saved.endings[0], None);
}

#[test]
fn with_no_key_the_pane_points_at_options_and_sends_nothing() {
    let mut a = app();
    a.run("text.insert", json!({"text": "Some words."})).unwrap();
    a.ui.assistant.ask_first = false;
    assistant::ask(&mut a, Task::Check, None);
    assert_eq!(a.assistant.sent, 0);
    assert_eq!(a.assistant.error, Some(Error::NoKey));

    a.run("ui.dialog", json!({"name": "assistant", "mode": "coach"})).unwrap();
    let mut h = harness(a);
    h.run_steps(4);
    assert!(h.query_by_label("Not connected").is_some());
    assert!(h.query_all_by_label("Add a key in Options > Assistant.").next().is_some());
    assert!(h.query_by_label("Coach mode: your text is never changed").is_some());
    assert!(h.query_by_label("Read my writing").is_some());
    assert!(h.query_by_label("The same problems in every style. Only the tone changes.").is_some());
}

#[test]
fn shorten_needs_a_selection() {
    let (mut a, _) = app_with("One long sentence that could be shorter.", "Shorter.");
    a.ui.assistant.ask_first = false;
    assistant::ask(&mut a, Task::Shorten, None);
    assert_eq!(a.assistant.sent, 0);
    assert_eq!(a.assistant.message.as_deref(), Some("Select the text to rewrite first."));

    a.run("select.all", json!({})).unwrap();
    let before = text(&mut a);
    assistant::ask(&mut a, Task::Shorten, None);
    settle(&mut a);
    assert!(matches!(a.assistant.cards.as_slice(), [Card::Rewrite { replacement, .. }] if replacement == "Shorter."), "{:?}", a.assistant.cards);
    assert_eq!(text(&mut a), before);
    assert!(assistant::accept(&mut a, 0));
    assert_eq!(text(&mut a).trim_end(), "Shorter.");
    a.run("edit.undo", json!({})).unwrap();
    assert_eq!(text(&mut a), before);
}

#[test]
fn an_answer_for_another_document_is_dropped() {
    let (mut a, _) = app_with("I will recieve the parcel tomorrow.", CHECK);
    a.ui.assistant.ask_first = false;
    assistant::ask(&mut a, Task::Check, None);
    a.run("file.new", json!({})).unwrap();
    settle(&mut a);
    assert!(a.assistant.cards.is_empty(), "the answer was about the other document");
}

/// Real Check answers from the live check of 2026-12-19, saved as they came (no key is in them),
/// with the sample each was about.
const LIVE: [(&str, &str); 3] = [
    (include_str!("../../../assistant/tests/samples/letter.txt"), include_str!("fixtures/live-check-letter.json")),
    (include_str!("../../../assistant/tests/samples/tricky.txt"), include_str!("fixtures/live-check-tricky.json")),
    (include_str!("../../../assistant/tests/samples/draft.txt"), include_str!("fixtures/live-check-draft.json")),
];

/// An app holding `sample` as paragraphs, with the service answering `reply`.
fn app_with_paragraphs(sample: &str, reply: &str) -> WordApp {
    let (mut a, _) = app_with("", reply);
    a.run("text.insert", json!({"text": sample.trim_end(), "raw": true, "paragraphs": true})).unwrap();
    a.ui.assistant.ask_first = false;
    a
}

#[test]
fn each_real_suggestion_changes_exactly_its_words_and_one_undo_restores_them() {
    for (sample, reply) in LIVE {
        let mut a = app_with_paragraphs(sample, reply);
        let before = text(&mut a);
        assistant::ask(&mut a, Task::Check, None);
        settle(&mut a);
        let cards = a.assistant.cards.clone();
        assert!(!cards.is_empty(), "{:?} {:?}", a.assistant.error, a.assistant.message);
        for card in cards {
            let Card::Suggestion(s) = card else { panic!("only suggestions from Check") };
            assert!(assistant::accept(&mut a, 0), "{s:?} could not be accepted in {before:?}");
            assert_eq!(text(&mut a), before.replacen(&s.original, &s.replacement, 1), "only {:?} changed", s.original);
            a.run("edit.undo", json!({})).unwrap();
            assert_eq!(text(&mut a), before, "one undo restores the text after {:?}", s.original);
        }
    }
}

#[test]
fn accept_all_applies_every_real_suggestion_with_no_leftovers() {
    for (sample, reply) in LIVE {
        let mut a = app_with_paragraphs(sample, reply);
        assistant::ask(&mut a, Task::Check, None);
        settle(&mut a);
        let count = a.assistant.cards.len();
        assistant::accept_all(&mut a);
        assert!(a.assistant.cards.is_empty(), "every suggestion fitted: {:?} of {count} left", a.assistant.cards);
        let after = text(&mut a);
        assert!(!after.contains(" . ") && !after.contains("recieve"), "{after}");
    }
    // The draft's run-on split reads as a sentence, and the tricky text keeps its curly apostrophes.
    let mut a = app_with_paragraphs(LIVE[2].0, LIVE[2].1);
    assistant::ask(&mut a, Task::Check, None);
    settle(&mut a);
    assistant::accept_all(&mut a);
    assert!(text(&mut a).contains("by March. Nobody really knew"), "{}", text(&mut a));
    let mut a = app_with_paragraphs(LIVE[1].0, LIVE[1].1);
    assistant::ask(&mut a, Task::Check, None);
    settle(&mut a);
    assistant::accept_all(&mut a);
    let after = text(&mut a);
    assert!(after.starts_with("\u{201c}It\u{2019}s a beautiful morning") && after.contains("12\u{a0}kg") && after.contains('\u{1F381}'), "{after}");
}
