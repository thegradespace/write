//! The Assistant pane: nothing is sent before the writer says so, an accepted suggestion is one
//! undo step, the coach never changes the text, and no key reaches the saved settings.

use super::*;
use crate::assistant::{self, Card, MemoryKeys};
use egui_kittest::kittest::Queryable;
use wordcraft_assistant::{Error, KeyStore, Mode, Prompt, Provider, Secret, Target, Task, Tone, Transport};

/// The made-up key the tests save. It is no service's key.
const KEY: &str = "test-key-never-sent-9z8y";

/// Answers every request with the same reply, and keeps what it was asked.
struct Scripted {
    reply: String,
    asked: std::sync::Mutex<Vec<String>>,
    systems: std::sync::Mutex<Vec<String>>,
}

impl Transport for Scripted {
    fn send(&self, _: Provider, _: &Secret, prompt: &Prompt) -> Result<String, Error> {
        self.asked.lock().unwrap().push(prompt.user.clone());
        self.systems.lock().unwrap().push(prompt.system.clone());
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
    let service = Arc::new(Scripted { reply: reply.to_owned(), asked: Default::default(), systems: Default::default() });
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
    assert_eq!(a.ui.assistant.agreed, [false; 2], "nobody has said yes yet");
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
    a.ui.assistant.agreed = [true; 2];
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
    a.ui.assistant.agreed = [true; 2];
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
    a.ui.assistant.agreed = [true; 2];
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
    a.ui.assistant.agreed = [true; 2];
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
    assert!(h.query_by_label("Tone").is_some());
}

#[test]
fn shorten_needs_a_selection() {
    let (mut a, _) = app_with("One long sentence that could be shorter.", "Shorter.");
    a.ui.assistant.agreed = [true; 2];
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
    a.ui.assistant.agreed = [true; 2];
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
    a.ui.assistant.agreed = [true; 2];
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
        let optional = |c: &Card| matches!(c, Card::Suggestion(s) if s.kind.optional());
        assert!(a.assistant.cards.iter().all(optional), "every correction fitted: {:?} of {count} left", a.assistant.cards);
        // The ideas are left for the writer, and each still fits.
        while !a.assistant.cards.is_empty() {
            assert!(assistant::accept(&mut a, 0), "{:?}", a.assistant.cards);
        }
        let after = text(&mut a);
        assert!(!after.contains(" . ") && !after.contains("recieve"), "{after}");
    }
    // The draft's run-on split reads as a sentence, and the tricky text keeps its curly apostrophes.
    let mut a = app_with_paragraphs(LIVE[2].0, LIVE[2].1);
    assistant::ask(&mut a, Task::Check, None);
    settle(&mut a);
    while !a.assistant.cards.is_empty() {
        assert!(assistant::accept(&mut a, 0));
    }
    assert!(text(&mut a).contains("by March. Nobody really knew"), "{}", text(&mut a));
    let mut a = app_with_paragraphs(LIVE[1].0, LIVE[1].1);
    assistant::ask(&mut a, Task::Check, None);
    settle(&mut a);
    while !a.assistant.cards.is_empty() {
        assert!(assistant::accept(&mut a, 0));
    }
    let after = text(&mut a);
    assert!(after.starts_with("\u{201c}It\u{2019}s a beautiful morning") && after.contains("12\u{a0}kg") && after.contains('\u{1F381}'), "{after}");
}

#[test]
fn the_question_before_sending_says_what_leaves_and_counts_all_of_it() {
    let (mut a, _) = app_with("One two three four five.", CHECK);
    assistant::ask(&mut a, Task::Ask("what comes next".into()), None);
    let asked = assistant::sending(a.assistant.planned.as_ref().unwrap());
    assert!(asked.contains("whole document") && asked.contains("Claude"), "{asked}");
    // The five words of text and the three of the question: eight in all, not five.
    assert!(asked.contains("8 words"), "{asked}");

    a.assistant.planned = None;
    a.run("select.all", json!({})).unwrap();
    assistant::ask(&mut a, Task::Check, None);
    let asked = assistant::sending(a.assistant.planned.as_ref().unwrap());
    assert!(asked.contains("your selection") && !asked.contains("whole document"), "{asked}");
}

#[test]
fn reset_on_the_assistant_page_puts_back_asking_once_and_keeps_the_key() {
    let (mut a, _) = app_with("Text.", CHECK);
    a.ui.assistant.ask_every_time = true;
    a.ui.assistant.provider = Provider::OpenAi;
    {
        use craft::ui::patterns::preferences::PreferencesModel as _;
        crate::options::OptionsModel::new(&mut a, 1.0, true).reset_page("assistant");
    }
    assert!(!a.ui.assistant.ask_every_time);
    assert_eq!(a.ui.assistant.provider, Provider::Claude);
    assert!(a.assistant.keys.read(Provider::Claude).unwrap().is_some(), "the saved key stays");
}

fn select(a: &mut WordApp, from: usize, to: usize) {
    a.session.sel = wordcraft_engine::Selection { anchor: wordcraft_doc::Pos::body(0, from), focus: wordcraft_doc::Pos::body(0, to) };
}

const TEH: &str = r#"[{"kind":"spelling","original":"teh","replacement":"the","why":"Spelling."}]"#;

#[test]
fn a_suggestion_changes_the_words_in_what_was_sent_not_an_earlier_copy() {
    let (mut a, _) = app_with("", TEH);
    a.run("text.insert", json!({"text": "Keep teh first. Fix teh second.", "raw": true})).unwrap();
    a.ui.assistant.agreed = [true; 2];
    // Only the second sentence is sent.
    select(&mut a, 16, 31);
    assert_eq!(a.session.selected_text(), "Fix teh second.");
    assistant::ask(&mut a, Task::Check, None);
    settle(&mut a);
    assert!(assistant::accept(&mut a, 0));
    assert_eq!(text(&mut a).trim_end(), "Keep teh first. Fix the second.", "the earlier copy outside the selection is left alone");
}

#[test]
fn the_find_dialogs_options_do_not_change_what_a_suggestion_matches_and_are_kept() {
    let (mut a, _) = app_with("I will recieve it.", CHECK);
    a.ui.assistant.agreed = [true; 2];
    // The writer last searched with regular expressions and whole words on.
    a.run("edit.find", json!({"text": "r.c", "regex": true, "wholeWord": true})).unwrap();
    assistant::ask(&mut a, Task::Check, None);
    settle(&mut a);
    assert!(assistant::accept(&mut a, 0));
    assert_eq!(text(&mut a).trim_end(), "I will receive it.");
    assert!(a.session.find.regex && a.session.find.whole_word && a.session.find.query == "r.c", "the Find dialog keeps the writer's search");
}

#[test]
fn a_suggestion_replaces_its_words_even_when_typing_does_not_replace_a_selection() {
    let (mut a, _) = app_with("I will recieve it.", CHECK);
    a.ui.assistant.agreed = [true; 2];
    a.session.prefs.typing_replaces_selection = false;
    assistant::ask(&mut a, Task::Check, None);
    settle(&mut a);
    assert!(assistant::accept(&mut a, 0));
    assert_eq!(text(&mut a).trim_end(), "I will receive it.", "no doubled word");
    assert!(!a.session.prefs.typing_replaces_selection, "the writer's option is put back");
}

#[test]
fn answers_about_one_document_never_land_in_another() {
    let (mut a, _) = app_with("I will recieve it.", CHECK);
    // Asked here: the new document's window starts without the question.
    assistant::ask(&mut a, Task::Check, None);
    let planned = a.assistant.planned.clone();
    assert!(planned.is_some());
    a.run("file.new", json!({})).unwrap();
    a.run("text.insert", json!({"text": "I will recieve it too."})).unwrap();
    assert!(a.assistant.planned.is_none(), "the new window has its own Assistant");
    // A question about another document that is still in the pane is dropped, not sent.
    a.assistant.planned = planned;
    assert!(!assistant::same_document(&mut a));
    assert!(a.assistant.planned.is_none(), "the question about the other document is gone");

    // Cards on show from another document are forgotten, and Accept does nothing.
    let (mut a, _) = app_with("I will recieve it.", CHECK);
    a.ui.assistant.agreed = [true; 2];
    assistant::ask(&mut a, Task::Check, None);
    settle(&mut a);
    a.run("file.new", json!({})).unwrap();
    a.run("text.insert", json!({"text": "I will recieve it too."})).unwrap();
    assert!(!assistant::accept(&mut a, 0));
    assert!(a.assistant.cards.is_empty());
    assert_eq!(text(&mut a).trim_end(), "I will recieve it too.");
}

#[test]
fn accept_all_and_insert_below_are_one_undo_step_each() {
    let two = r#"[{"kind":"spelling","original":"recieve","replacement":"receive","why":"Spelling."},
{"kind":"spelling","original":"tomorow","replacement":"tomorrow","why":"Spelling."}]"#;
    let (mut a, _) = app_with("I will recieve it tomorow.", two);
    a.ui.assistant.agreed = [true; 2];
    let before = text(&mut a);
    assistant::ask(&mut a, Task::Check, None);
    settle(&mut a);
    assistant::accept_all(&mut a);
    assert_eq!(text(&mut a).trim_end(), "I will receive it tomorrow.");
    a.run("edit.undo", json!({})).unwrap();
    assert_eq!(text(&mut a), before, "one undo takes back every accepted suggestion");

    // Add to outline puts the answer below as a new paragraph; one undo leaves no blank line.
    let (mut a, _) = app_with("Opening line.", r#"{"question":"Who is it for?"}"#);
    a.ui.assistant.agreed = [true; 2];
    let before = text(&mut a);
    a.assistant.grow.question = Some("Who is it for?".into());
    a.assistant.grow.answer = "Parents of Year 9.".into();
    assistant::add_to_outline(&mut a, None);
    assert!(text(&mut a).contains("Parents of Year 9."), "{}", text(&mut a));
    a.run("edit.undo", json!({})).unwrap();
    assert_eq!(text(&mut a), before, "one undo removes the answer and its paragraph");
}

#[test]
fn a_coach_note_whose_words_are_gone_is_not_pinned_elsewhere() {
    let (mut a, _) = app_with("I will recieve the parcel tomorrow.", FIXES);
    a.ui.assistant.agreed = [true; 2];
    assistant::ask(&mut a, Task::Feedback(Tone::Calm), None);
    settle(&mut a);
    a.run("select.all", json!({})).unwrap();
    a.run("text.insert", json!({"text": "Completely rewritten."})).unwrap();
    let comments = |a: &mut WordApp| a.run("review.comments", json!({})).unwrap().to_string();
    assistant::accept_fix(&mut a, 0);
    assert!(!a.assistant.fixes[0].accepted);
    assert!(!comments(&mut a).contains("Say why it matters first."), "no comment on unrelated words");
    assert!(a.assistant.message.is_some());
}

#[test]
fn changing_the_tone_rewords_the_same_notes_and_sends_only_the_notes() {
    let (mut a, service) = app_with("I will recieve the parcel tomorrow.", FIXES);
    a.ui.assistant.agreed = [true; 2];
    a.ui.assistant.mode = Mode::Coach;
    a.ui.assistant.tone = Tone::Calm;
    assistant::ask(&mut a, Task::Feedback(Tone::Calm), None);
    settle(&mut a);
    assistant::accept_fix(&mut a, 0);
    let quotes: Vec<String> = a.assistant.fixes.iter().map(|c| c.fix.quote.clone()).collect();

    let reworded = r#"[{"title":"Opening","note":"Lead with why. Now.","quote":"x"},{"title":"Detail","note":"Which parcel? Say it.","quote":""},
{"title":"Ending","note":"It stops. Finish it.","quote":""}]"#;
    let service2 = Arc::new(Scripted { reply: reworded.into(), asked: Default::default(), systems: Default::default() });
    a.assistant.transport = service2.clone();
    a.ui.assistant.tone = Tone::Harsh;
    assistant::retone(&mut a, None);
    settle(&mut a);
    assert_eq!(a.assistant.fixes[0].fix.note, "Lead with why. Now.");
    assert_eq!(a.assistant.fixes.iter().map(|c| c.fix.quote.clone()).collect::<Vec<_>>(), quotes, "same problems, same places");
    assert!(a.assistant.fixes[0].accepted, "a note already kept stays kept");
    assert_eq!(a.assistant.fixes_tone, Some(Tone::Harsh));
    let asked = service2.asked.lock().unwrap();
    assert!(!asked[0].contains("recieve the parcel tomorrow"), "the writing is not sent again: {}", asked[0]);
    drop(service);
}

const CORRECTED: &str = "<rewrite>I will receive the parcel.</rewrite>";
const WHOLE: &str = "<answer>Corrected.</answer><rewrite>Dear Sam, I will receive the parcel.\nBest wishes.</rewrite>";

/// An app holding three paragraphs, a saved key, and a service that answers `reply`.
fn three_paragraphs(reply: &str) -> (WordApp, Arc<Scripted>) {
    let (mut a, service) = app_with("", reply);
    a.run("text.insert", json!({"text": "Dear Sam,\nI will recieve teh parcel.\nBest wishes.", "raw": true, "paragraphs": true})).unwrap();
    (a, service)
}

fn caret_in(a: &mut WordApp, paragraph: usize, at: usize) {
    a.session.sel = wordcraft_engine::Selection::caret(wordcraft_doc::Pos::body(paragraph, at));
}

#[test]
fn go_with_a_selection_waits_for_send_then_accept_replaces_exactly_the_selection() {
    let (mut a, service) = app_with("", CORRECTED);
    a.run("text.insert", json!({"text": "Keep this. I will recieve teh parcel. Keep that.", "raw": true})).unwrap();
    select(&mut a, 11, 37);
    assert_eq!(a.session.selected_text(), "I will recieve teh parcel.");
    let before = text(&mut a);
    a.assistant.input = "correct this".into();
    assistant::go(&mut a, None);
    let planned = a.assistant.planned.clone().expect("Go waits for Send while asking first is on");
    assert_eq!(a.assistant.sent, 0);
    assert!(matches!(planned.request.task, Task::Instruct { target: Target::Selection, .. }), "{:?}", planned.request.task);
    assert!(assistant::sending(&planned).contains("your selection"));

    assistant::confirm(&mut a, None);
    settle(&mut a);
    let asked = service.asked.lock().unwrap().clone();
    assert!(asked[0].contains("I will recieve teh parcel.") && !asked[0].contains("Keep this"), "only the selection is sent: {}", asked[0]);
    assert!(asked[0].contains("The writer's instruction: correct this"));
    assert!(
        matches!(a.assistant.cards.as_slice(), [Card::Suggestion(s)] if s.original == "I will recieve teh parcel." && s.replacement == "I will receive the parcel."),
        "{:?}",
        a.assistant.cards
    );
    assert_eq!(text(&mut a), before, "the card alone changes nothing");

    assert!(assistant::accept(&mut a, 0));
    assert_eq!(text(&mut a).trim_end(), "Keep this. I will receive the parcel. Keep that.");
    assert!(a.assistant.cards.is_empty());
    a.run("edit.undo", json!({})).unwrap();
    assert_eq!(text(&mut a), before, "one undo takes the rewrite back");
}

const READY: &str = r#"<answer>Not yet. It needs two corrections first.</answer>
<changes>[{"kind":"spelling","original":"recieve","replacement":"receive","why":"Spelling."},
{"kind":"spelling","original":"teh parcel","replacement":"the parcel","why":"Spelling."}]</changes>"#;

/// "Can this be sent?" reads the whole letter wherever the cursor is, brings the corrections with
/// the answer, and only the corrections can reach the letter.
#[test]
fn asking_if_a_letter_is_ready_brings_the_corrections_and_never_puts_the_answer_in_it() {
    let (mut a, service) = three_paragraphs(READY);
    a.run("ui.dialog", json!({"name": "assistant", "mode": "assist"})).unwrap();
    a.ui.assistant.agreed = [true; 2];
    caret_in(&mut a, 0, 3);
    let before = text(&mut a);
    a.assistant.input = "can this be sent as is? or any corrections?".into();
    assistant::go(&mut a, None);
    settle(&mut a);
    let asked = service.asked.lock().unwrap().clone();
    assert!(asked[0].contains("<text>\nDear Sam,\nI will recieve teh parcel.\nBest wishes.\n</text>"), "all of it is sent: {}", asked[0]);
    assert!(asked[0].contains("<cursor>\nDear Sam,\n</cursor>"), "{}", asked[0]);
    assert!(matches!(a.assistant.cards.as_slice(), [Card::Text { .. }, Card::Suggestion(_), Card::Suggestion(_)]), "{:?}", a.assistant.cards);
    assert_eq!(text(&mut a), before);

    let mut h = harness(a);
    h.run_steps(4);
    assert!(h.query_by_label_contains("Not yet.").is_some());
    assert!(h.query_by_label("Insert below").is_none());
    assert!(h.query_by_role_and_label(egui::accesskit::Role::Button, "Insert").is_none(), "an answer has no way into the letter");
    assert!(h.query_by_label("Needs correcting · 2").is_some(), "the answer is not counted as a correction");
    h.get_by_label("Accept all 2").click();
    h.run_steps(3);
    assert_eq!(text(h.state_mut()), "Dear Sam,\nI will receive the parcel.\nBest wishes.");
    h.state_mut().run("edit.undo", json!({})).unwrap();
    assert_eq!(text(h.state_mut()), before, "one undo takes them all back");
}

/// A new version with the same paragraphs comes as one card for each line that changes.
#[test]
fn a_rewrite_is_offered_line_by_line_and_the_writer_can_keep_a_line() {
    let (mut a, _) = three_paragraphs("<answer>Warmer.</answer><rewrite>Dearest Sam,\nI will recieve teh parcel.\nAll my love.</rewrite>");
    a.run("ui.dialog", json!({"name": "assistant", "mode": "assist"})).unwrap();
    a.ui.assistant.agreed = [true; 2];
    a.assistant.input = "make it warmer".into();
    assistant::go(&mut a, None);
    settle(&mut a);
    let mut h = harness(a);
    h.run_steps(4);
    assert!(h.query_by_label("Changes · 2").is_some());
    h.query_all_by_label("Keep mine").next().unwrap().click();
    h.run_steps(3);
    h.get_by_label("Accept").click();
    h.run_steps(3);
    assert_eq!(text(h.state_mut()), "Dear Sam,\nI will recieve teh parcel.\nAll my love.");
    assert!(h.query_by_label_contains("Warmer.").is_none(), "what was said goes with the last change");
    assert!(h.query_by_label_contains("Nothing left to correct.").is_some());
}

#[test]
fn a_correction_is_shown_in_its_sentence_with_only_the_changed_words_marked() {
    let source = "Dear Rose,\nIt came on Tuesday. The children was playing with it. Thank you.";
    let around = |words: &str| assistant::around(source, words);
    assert_eq!(around("was"), ("The children ".into(), " playing with it.".into()));
    assert_eq!(around("Dear Rose"), (String::new(), ",".into()));
    assert_eq!(around("not there"), (String::new(), String::new()));
    let (old, new) = assistant::difference("The children was playing", "The children were playing");
    let run = |text: &str, changed| (text.to_owned(), changed);
    assert_eq!(old, [run("The children ", false), run("was ", true), run("playing", false)]);
    assert_eq!(new, [run("The children ", false), run("were ", true), run("playing", false)]);
}

/// Ideas are not mistakes: they are folded away, and Accept all never takes them.
#[test]
fn optional_ideas_are_folded_and_left_out_of_accept_all() {
    let reply = r#"<answer>Not yet.</answer><changes>[{"kind":"spelling","original":"recieve","replacement":"receive","why":"x"},
{"kind":"spelling","original":"teh","replacement":"the","why":"x"},{"kind":"optional","original":"Best wishes","replacement":"With love","why":"x"}]</changes>"#;
    let (mut a, _) = three_paragraphs(reply);
    a.run("ui.dialog", json!({"name": "assistant", "mode": "assist"})).unwrap();
    a.ui.assistant.agreed = [true; 2];
    a.assistant.input = "any corrections?".into();
    assistant::go(&mut a, None);
    settle(&mut a);
    let mut h = harness(a);
    h.run_steps(4);
    assert_eq!(h.query_all_by_label("Keep mine").count(), 2, "the idea is folded away");
    h.get_by_label("Accept all 2").click();
    h.run_steps(3);
    assert_eq!(text(h.state_mut()), "Dear Sam,\nI will receive the parcel.\nBest wishes.");
    h.get_by_label("Show").click();
    h.run_steps(3);
    assert!(h.query_by_label("Optional").is_some());
    assert_eq!(h.query_all_by_label("Keep mine").count(), 1);
}

/// Changes that make a selection longer still leave the ones near its end inside it.
#[test]
fn every_correction_in_a_selection_can_be_accepted_when_the_text_grows() {
    let reply = r#"<answer>Two.</answer><changes>[{"kind":"edit","original":"parcel","replacement":"enormous brown paper parcel","why":"x"},
{"kind":"spelling","original":"tomorow","replacement":"tomorrow","why":"Spelling."}]</changes>"#;
    for backwards in [false, true] {
        let (mut a, _) = app_with("", reply);
        a.run("text.insert", json!({"text": "Keep this. A parcel comes tomorow Keep that.", "raw": true})).unwrap();
        a.ui.assistant.agreed = [true; 2];
        if backwards {
            select(&mut a, 33, 11)
        } else {
            select(&mut a, 11, 33)
        }
        assert_eq!(a.session.selected_text(), "A parcel comes tomorow");
        a.assistant.input = "correct this".into();
        assistant::go(&mut a, None);
        settle(&mut a);
        assistant::accept_all(&mut a);
        assert_eq!(text(&mut a).trim_end(), "Keep this. A enormous brown paper parcel comes tomorrow Keep that.", "backwards: {backwards}");
    }
}

#[test]
fn the_question_before_sending_says_the_whole_document_goes_and_counts_the_instruction() {
    let (mut a, _) = three_paragraphs(CORRECTED);
    caret_in(&mut a, 1, 0);
    a.assistant.input = "correct this".into();
    assistant::go(&mut a, None);
    let asked = assistant::sending(a.assistant.planned.as_ref().unwrap());
    // Nine words of letter and two of instruction.
    assert!(asked.contains("the whole document") && asked.contains("11 words"), "{asked}");
}

/// A change for words that are not in the letter is left out, and the pane says so.
#[test]
fn a_correction_that_does_not_fit_is_said_not_hidden() {
    let (mut a, _) =
        three_paragraphs(r#"<answer>One.</answer><changes>[{"kind":"edit","original":"not there","replacement":"x","why":"?"}]</changes>"#);
    a.ui.assistant.agreed = [true; 2];
    a.assistant.input = "correct this".into();
    assistant::go(&mut a, None);
    settle(&mut a);
    assert!(a.assistant.message.as_deref().is_some_and(|m| m.contains("left out")), "{:?}", a.assistant.message);
}

#[test]
fn a_request_about_the_whole_document_rewrites_all_of_it() {
    let reply = "<rewrite>Dear Sam, I will receive the parcel.\nBest wishes.</rewrite>";
    let (mut a, service) = three_paragraphs(reply);
    a.ui.assistant.agreed = [true; 2];
    caret_in(&mut a, 0, 0);
    let before = text(&mut a);
    a.assistant.input = "correct the whole thing".into();
    assistant::go(&mut a, None);
    settle(&mut a);
    assert!(service.asked.lock().unwrap()[0].contains("Best wishes."), "the whole document is sent");
    assert!(matches!(a.assistant.cards.as_slice(), [Card::Rewrite { scope: assistant::Scope::Whole { .. }, .. }]), "{:?}", a.assistant.cards);
    assert!(assistant::accept(&mut a, 0));
    assert_eq!(text(&mut a), "Dear Sam, I will receive the parcel.\nBest wishes.");
    a.run("edit.undo", json!({})).unwrap();
    assert_eq!(text(&mut a), before, "one undo restores every paragraph");
}

#[test]
fn a_rewrite_whose_text_moved_on_is_refused_and_says_so() {
    let (mut a, _) = three_paragraphs(WHOLE);
    a.ui.assistant.agreed = [true; 2];
    caret_in(&mut a, 1, 0);
    a.assistant.input = "correct this".into();
    assistant::go(&mut a, None);
    settle(&mut a);
    // The writer types into the paragraph before pressing Accept.
    caret_in(&mut a, 1, 0);
    a.run("text.insert", json!({"text": "So, "})).unwrap();
    let edited = text(&mut a);
    assert!(!assistant::accept(&mut a, 1));
    assert_eq!(text(&mut a), edited, "nothing was changed");
    assert_eq!(a.assistant.message.as_deref(), Some("This part of the document has changed. Run the check again."));
    assert_eq!(a.assistant.cards.len(), 2);
}

#[test]
fn a_question_with_nothing_selected_is_answered_about_the_whole_document() {
    let (mut a, service) = three_paragraphs("<answer>Sam.</answer>");
    a.ui.assistant.agreed = [true; 2];
    caret_in(&mut a, 1, 0);
    let before = text(&mut a);
    a.assistant.input = "who is the letter to?".into();
    assistant::go(&mut a, None);
    settle(&mut a);
    assert!(service.asked.lock().unwrap()[0].contains("Dear Sam,"), "the document is sent for a question");
    assert!(matches!(a.assistant.cards.as_slice(), [Card::Text { text, .. }] if text == "Sam."), "{:?}", a.assistant.cards);
    assert_eq!(text(&mut a), before);
}

#[test]
fn a_rewrite_that_changes_nothing_shows_no_card() {
    let (mut a, _) = three_paragraphs("<rewrite>Dear Sam,\nI will recieve teh parcel.\nBest wishes.</rewrite>");
    a.ui.assistant.agreed = [true; 2];
    caret_in(&mut a, 2, 0);
    a.assistant.input = "correct this".into();
    assistant::go(&mut a, None);
    settle(&mut a);
    assert!(a.assistant.cards.is_empty());
    assert_eq!(a.assistant.message.as_deref(), Some("Nothing to change."));
}

/// With a table in it the document can't be replaced in one go, so separate corrections are asked for.
#[test]
fn a_document_with_a_table_is_corrected_in_places() {
    let (mut a, service) = three_paragraphs(READY);
    a.ui.assistant.agreed = [true; 2];
    a.run("insert.table", json!({"rows": 2, "cols": 2})).unwrap();
    a.assistant.input = "correct the whole document".into();
    assistant::go(&mut a, None);
    settle(&mut a);
    assert!(service.systems.lock().unwrap()[0].contains("do not use <rewrite>"));
    assistant::accept_all(&mut a);
    assert!(text(&mut a).contains("I will receive the parcel."), "{}", text(&mut a));
}

#[test]
fn the_pane_shows_go_and_a_send_card_and_accept_lands_in_the_document() {
    let (mut a, _) = three_paragraphs(WHOLE);
    a.run("ui.dialog", json!({"name": "assistant", "mode": "assist"})).unwrap();
    caret_in(&mut a, 1, 2);
    a.assistant.input = "correct this".into();
    let mut h = harness(a);
    h.run_steps(4);
    assert!(h.query_by_label("Tell it what to do, or ask a question").is_some());
    assert!(h.query_by_label("Ask").is_none() && h.query_by_label("Write-up").is_none(), "the old buttons are gone");
    h.get_by_label("Go").click();
    h.run_steps(3);
    assert!(h.query_all_by_label("Ready to send").next().is_some(), "the question before sending is on show");
    assert_eq!(h.state().assistant.sent, 0);
    h.get_by_label("Send").click();
    for _ in 0..400 {
        h.run_steps(1);
        if !h.state().assistant.cards.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    h.run_steps(3);
    assert!(h.query_all_by_label("Suggested rewrite").next().is_some(), "the rewrite card is on show");
    h.get_by_label("Accept").click();
    h.run_steps(3);
    assert_eq!(text(h.state_mut()), "Dear Sam, I will receive the parcel.\nBest wishes.");
}

const KINDS: &str = r#"[{"title":"Opening","note":"Say why it matters first.","quote":"recieve the parcel","kind":"purpose"},
{"title":"Detail","note":"Which parcel?","quote":"","kind":"evidence"},{"title":"Ending","note":"It stops short.","quote":"","kind":"clarity"}]"#;

#[test]
fn the_coach_remembers_kinds_sends_only_counts_and_shows_progress() {
    let (mut a, service) = app_with("I will recieve the parcel tomorrow.", KINDS);
    a.ui.assistant.agreed = [true; 2];
    a.ui.assistant.mode = Mode::Coach;
    assistant::ask(&mut a, Task::Feedback(Tone::Balanced), None);
    settle(&mut a);
    assert!(!service.systems.lock().unwrap()[0].contains("earlier reads"), "a first read has no history");
    assistant::accept_fix(&mut a, 0);
    let memory = a.assistant.memory.as_ref().expect("a read is remembered");
    assert_eq!(memory.reads().len(), 1);
    assert_eq!(memory.kept(), (1, 3));

    // The second read carries counts of the first one's kinds, and the writing goes as before.
    assistant::ask(&mut a, Task::Feedback(Tone::Balanced), None);
    settle(&mut a);
    let system = service.systems.lock().unwrap()[1].clone();
    assert!(system.contains("purpose: 1 in the last 30 days"), "{system}");
    assert!(!system.contains("Say why it matters first."), "no earlier note is sent");
    let asked = service.asked.lock().unwrap().clone();
    assert_eq!(asked[1], asked[0]);

    let lines = assistant::progress_lines(&a.assistant.memory.as_ref().unwrap().trends(wordcraft_assistant::memory::day_of(now_seconds())));
    assert_eq!(lines.len(), 3);
    assert!(lines[0].ends_with("2 in the last 30 days"), "{lines:?}");

    a.run("ui.dialog", json!({"name": "assistant", "mode": "coach"})).unwrap();
    let mut h = harness(a);
    h.run_steps(4);
    assert!(h.query_all_by_label("Your progress").next().is_some());
    assert!(h.query_all_by_label_contains("You kept 1 of 6 notes").next().is_some());
}

#[test]
fn with_memory_off_nothing_is_kept_or_sent_and_forget_clears_it() {
    let (mut a, service) = app_with("I will recieve the parcel tomorrow.", KINDS);
    a.ui.assistant.agreed = [true; 2];
    assistant::ask(&mut a, Task::Feedback(Tone::Balanced), None);
    settle(&mut a);
    assert_eq!(a.assistant.memory.as_ref().map(|m| m.reads().len()), Some(1));
    assistant::forget_progress(&mut a);
    a.ui.assistant.remember = false;
    assistant::ask(&mut a, Task::Feedback(Tone::Balanced), None);
    settle(&mut a);
    assert!(a.assistant.memory.is_none(), "nothing is opened or kept while it is off");
    a.ui.assistant.remember = true;
    assistant::ask(&mut a, Task::Feedback(Tone::Balanced), None);
    settle(&mut a);
    assert!(!service.systems.lock().unwrap()[2].contains("earlier reads"), "forgotten reads are not counted");

    // The question before sending says counts go with a read that has history.
    a.ui.assistant.ask_every_time = true;
    assistant::ask(&mut a, Task::Feedback(Tone::Balanced), None);
    let planned = a.assistant.planned.clone().expect("waiting for Send");
    assert!(assistant::sending(&planned).contains("counts of the kinds of problem"), "{}", assistant::sending(&planned));
}

fn now_seconds() -> i64 {
    i64::try_from(web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).unwrap().as_secs()).unwrap()
}

const PACK: &str = r#"{"title": "How rivers shape the land", "objectives": ["Name three kinds of erosion"],
"slides": [{"title": "What a river does", "points": ["It wears land away"]}, {"title": "Erosion", "points": ["Abrasion"]}],
"questions": ["What is erosion?", "Name two kinds."], "criteria": ["Key terms", "Diagram"]}"#;

#[test]
fn a_lesson_pack_sends_only_the_topic_and_saves_three_files() {
    let (mut a, service) = app_with("A private note about a pupil called Sam.", PACK);
    a.assistant.lesson_topic = "How rivers shape the land".into();
    a.assistant.lesson_for = "Year 8 geography".into();
    assistant::plan_pack(&mut a, None);
    assert_eq!(a.assistant.sent, 0, "it waits for Send like every request");
    let asked = assistant::sending(a.assistant.planned.as_ref().unwrap());
    assert!(asked.contains("the topic and who the lesson is for") && asked.contains("Nothing from your document"), "{asked}");
    assert!(asked.contains("8 words"), "{asked}");
    assistant::confirm(&mut a, None);
    settle(&mut a);
    let sent = service.asked.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].contains("How rivers shape the land") && sent[0].contains("Year 8 geography"));
    assert!(!sent[0].contains("Sam") && !sent[0].contains("private note"), "nothing of the document goes: {}", sent[0]);
    assert_eq!(text(&mut a), "A private note about a pupil called Sam.", "the document is not touched");
    let Some(assistant::Card::Pack(pack)) = a.assistant.cards.first().cloned() else { panic!("no pack card: {:?}", a.assistant.cards) };
    assert_eq!(pack.slides.len(), 2);

    // Saved to a folder of its own, with no other app's tool to hand.
    let home = std::env::temp_dir().join(format!("gs-pack-ui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    a.assistant.pack_home = Some(home.clone());
    a.assistant.pack_tools = home.join("no-tools");
    assistant::save_pack(&mut a, pack, None);
    for _ in 0..2000 {
        assistant::poll(&mut a);
        if a.assistant.pack_saving.is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let saved = a.assistant.pack_saved.clone().expect("the pack was saved");
    assert_eq!(saved.folder, home.join("How rivers shape the land"));
    assert_eq!(saved.files.len(), 3);
    assert!(saved.files.iter().all(|f| f.is_file()));
    assert!(std::fs::read_to_string(&saved.files[1]).unwrap().contains("1. What is erosion?"));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn the_lesson_pack_card_shows_the_plan_and_where_it_was_saved() {
    let (mut a, _) = app_with("Notes.", PACK);
    a.ui.assistant.agreed = [true; 2];
    a.assistant.lesson_topic = "Rivers".into();
    assistant::plan_pack(&mut a, None);
    settle(&mut a);
    a.run("ui.dialog", json!({"name": "assistant", "mode": "assist"})).unwrap();
    let mut h = harness(a);
    h.run_steps(4);
    assert!(h.query_all_by_label("Lesson pack").next().is_some());
    assert!(h.query_all_by_label_contains("2 slides, a worksheet of 2 questions").next().is_some());
    assert!(h.query_by_label("Save lesson pack").is_some() && h.query_by_label("Open worksheet").is_none());
    h.state_mut().assistant.pack_saved = Some(crate::lesson_pack::Saved {
        folder: "/Users/t/Documents/Lesson packs/Rivers".into(),
        files: vec!["/x/Slides.pptx".into(), "/x/Worksheet.docx".into(), "/x/Mark book.xlsx".into()],
        notes: vec![],
    });
    h.run_steps(3);
    assert!(h.query_all_by_label_contains("Saved in /Users/t/Documents/Lesson packs/Rivers").next().is_some());
    assert!(h.query_by_label("Open worksheet").is_some() && h.query_by_label("Save lesson pack").is_none());
}

const LETTER: &str = "<draft>Dear Dad,\n\nThank you for everything.\n\nWith love,\n[your name]</draft>";
const ASKED: &str = "Writing a letter to my Dad, thanking him for all his support";

#[test]
fn go_in_an_empty_document_writes_something_new_and_insert_puts_it_on_the_page() {
    let (mut a, service) = app_with("", LETTER);
    a.assistant.input = ASKED.into();
    a.run("ui.dialog", json!({"name": "assistant", "mode": "assist"})).unwrap();
    let before = text(&mut a);
    let mut h = harness(a);
    h.run_steps(4);
    h.get_by_label("Go").click();
    h.run_steps(3);
    let planned = h.state().assistant.planned.clone().expect("Go asks before sending; it does not refuse an empty page");
    assert!(matches!(planned.request.task, Task::Instruct { target: Target::Blank, .. }));
    let asked = assistant::sending(&planned);
    assert!(asked.contains("12 words") && asked.contains("nothing else goes"), "{asked}");
    h.get_by_label("Send").click();
    for _ in 0..400 {
        h.run_steps(1);
        if !h.state().assistant.cards.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    h.run_steps(3);
    assert!(service.asked.lock().unwrap()[0].contains(ASKED));
    assert_eq!(text(h.state_mut()), before, "the draft alone changes nothing");
    let (insert, lesson) = (h.get_by_role_and_label(egui::accesskit::Role::Button, "Insert").rect(), h.get_by_label("Plan lesson pack").rect());
    assert!(insert.bottom() < lesson.top(), "the draft is above the lesson planner");
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Insert").click();
    h.run_steps(3);
    assert_eq!(text(h.state_mut()), "Dear Dad,\nThank you for everything.\nWith love,\n[your name]", "no empty first line or gaps");
    assert!(h.state().assistant.cards.is_empty(), "it can't go in twice");
    h.state_mut().run("edit.undo", json!({})).unwrap();
    assert_eq!(text(h.state_mut()), before, "one undo takes the draft back");
}

#[test]
fn go_on_an_empty_line_sends_the_document_and_fills_that_line() {
    let (mut a, service) = app_with("", "<draft>See you on Friday.</draft>");
    a.run("text.insert", json!({"text": "Dear Sam,\n\nBest wishes.", "raw": true, "paragraphs": true})).unwrap();
    caret_in(&mut a, 1, 0);
    a.assistant.input = "write a line saying I'll see him on Friday".into();
    assistant::go(&mut a, None);
    let asked = assistant::sending(a.assistant.planned.as_ref().unwrap());
    assert!(asked.contains("the whole document"), "{asked}");
    assistant::confirm(&mut a, None);
    settle(&mut a);
    assert!(service.asked.lock().unwrap()[0].contains("Best wishes."));
    assert!(service.asked.lock().unwrap()[0].contains("on an empty line"));
    assert!(matches!(a.assistant.cards.as_slice(), [Card::Draft { text, .. }] if text == "See you on Friday."), "{:?}", a.assistant.cards);
}

#[test]
fn questions_and_whole_document_requests_also_work_on_an_empty_page() {
    for typed in ["what should I say to my dad?", "write the whole letter for me", "thank my dad for everything"] {
        let (mut a, _) = app_with("", LETTER);
        a.assistant.input = typed.into();
        assistant::go(&mut a, None);
        assert!(a.assistant.planned.is_some(), "{typed}: {:?}", a.assistant.message);
    }
    // Check, which needs text, still says why it can't.
    let (mut a, _) = app_with("", CHECK);
    assistant::ask(&mut a, Task::Check, None);
    assert_eq!(a.assistant.message.as_deref(), Some("There is no text to send yet."));
}

fn wheel(h: &mut egui_kittest::Harness<'static, WordApp>, by: f32) {
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, by),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Default::default(),
    });
    h.run_steps(2);
}

/// A long answer runs past the bottom of the pane: the wheel over it brings the buttons under it
/// into view.
#[test]
fn a_long_answer_scrolls_to_its_buttons() {
    let long =
        (0..40).map(|n| format!("Paragraph {n} of a long letter that goes on for a good few words more than one line holds.")).collect::<Vec<_>>();
    let (mut a, _) = app_with("Dear Dad,", "");
    a.run("ui.dialog", json!({"name": "assistant", "mode": "assist"})).unwrap();
    a.assistant.cards =
        vec![Card::Draft { task: Task::Instruct { instruction: "write a letter".into(), target: Target::Document }, text: long.join("\n") }];
    let mut h = harness(a);
    h.run_steps(4);
    let window = h.ctx.content_rect();
    let start = h.get_by_role_and_label(egui::accesskit::Role::Button, "Insert").rect();
    assert!(start.top() > window.bottom(), "the answer is longer than the pane: {start:?}");
    let over = h.get_by_label_contains("Paragraph 0 of").rect().center();
    h.event(egui::Event::PointerMoved(over));
    h.run_steps(2);
    for _ in 0..80 {
        wheel(&mut h, -120.0);
    }
    h.run_steps(10);
    // The last thing in the pane, so everything above it could be reached on the way.
    let end = h.get_by_label_contains("Plans a slide deck").rect();
    assert!(end.height() > 20.0 && end.bottom() <= window.bottom(), "the pane scrolled to its end: {end:?} in {window:?}");
    for _ in 0..80 {
        if h.get_by_role_and_label(egui::accesskit::Role::Button, "Insert").rect().top() > window.top() + 200.0 {
            break;
        }
        wheel(&mut h, 60.0);
    }
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Insert").click();
    h.run_steps(3);
    assert!(text(h.state_mut()).contains("Paragraph 39 of"), "and the button works there");
}

/// Two windows, each on its own document: the Assistant's question, request and answer in one are untouched while the
/// other is drawn, and each window has its own.
#[test]
fn each_window_keeps_its_own_assistant_question_and_answer() {
    let (mut a, service) = app_with("I will recieve it.", CHECK);
    let first = a.windows.shown();
    a.assistant.input = "is this ready to send?".into();
    assistant::ask(&mut a, Task::Check, None);
    assert!(a.assistant.planned.is_some(), "the question before sending");

    a.new_window();
    let second = a.windows.shown();
    a.run("file.new", json!({})).unwrap();
    assert!(assistant::same_document(&mut a), "nothing here belongs to the other window");
    assert!(a.assistant.planned.is_none() && a.assistant.input.is_empty(), "this window has its own Assistant");

    a.show_window(first);
    assert!(assistant::same_document(&mut a));
    assert!(a.assistant.planned.is_some(), "the question is still there");
    assert_eq!(a.assistant.input, "is this ready to send?");
    assistant::confirm(&mut a, None);

    // The answer comes while the other window is drawn, and waits for its own.
    a.show_window(second);
    for _ in 0..40 {
        assistant::poll(&mut a);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(a.assistant.cards.is_empty());
    a.show_window(first);
    for _ in 0..400 {
        assistant::poll(&mut a);
        if a.assistant.running.is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(assistant::same_document(&mut a));
    assert_eq!(service.asked.lock().unwrap().len(), 1);
    assert_eq!(a.assistant.cards.len(), 1, "the answer is on show in its window: {:?} {:?}", a.assistant.message, a.assistant.error);
}

/// The pane at rest asks for no redraws of its own, so an open Assistant does not keep the processor busy.
#[test]
fn the_pane_at_rest_does_not_keep_redrawing() {
    for open in [false, true] {
        let (mut a, _) = app_with("I will recieve it.", CHECK);
        a.assistant.open = open;
        let mut h = crate::test_harness::builder().with_size(egui::vec2(1200.0, 800.0)).with_step_dt(1.0 / 60.0).build_ui_state(
            |ui, app: &mut WordApp| {
                let ctx = ui.ctx().clone();
                app.logic(&ctx);
                app.ui(ui);
            },
            a,
        );
        for _ in 0..240 {
            h.step();
        }
        let mut asked = 0;
        let mut causes = std::collections::BTreeSet::new();
        for _ in 0..60 {
            h.step();
            if h.output().viewport_output.values().any(|v| v.repaint_delay.is_zero()) {
                asked += 1;
                causes.extend(h.ctx.repaint_causes().iter().map(ToString::to_string));
            }
        }
        assert!(asked < 10, "Assistant open: {open}: {asked} of 60 frames asked for another at once: {causes:#?}");
    }
}

#[test]
fn enter_sends_shift_enter_does_not_and_each_service_is_asked_about_once() {
    let (mut a, service) = app_with("I will recieve the parcel.", CHECK);
    a.assistant.input = "is this ready".into();
    let mut h = harness(a);
    h.run_steps(4);
    let press = |h: &mut egui_kittest::Harness<'_, WordApp>, modifiers: egui::Modifiers| {
        h.key_press_modifiers(modifiers, egui::Key::Enter);
        h.run_steps(3);
    };
    h.get_by_label("Tell it what to do, or ask a question").click();
    h.run_steps(3);
    press(&mut h, egui::Modifiers::SHIFT);
    assert!(h.state().assistant.input.contains('\n'), "Shift+Enter starts a new line: {:?}", h.state().assistant.input);
    assert!(h.state().assistant.planned.is_none(), "Shift+Enter does not send");
    press(&mut h, egui::Modifiers::NONE);
    assert!(h.state().assistant.planned.is_some(), "the first request waits for Send");
    let a = h.state_mut();
    assistant::confirm(a, None);
    settle(a);
    assistant::ask(a, Task::Check, None);
    assert!(a.assistant.planned.is_none() && a.assistant.running.is_some(), "the next one goes straight away");
    settle(a);
    assert_eq!(service.asked.lock().unwrap().len(), 2);
    a.ui.assistant.provider = Provider::OpenAi;
    assistant::ask(a, Task::Check, None);
    assert!(a.assistant.planned.is_some(), "another service is asked about on its own");
    assistant::remove_key(a, Provider::Claude);
    assert_eq!(a.ui.assistant.agreed, [false; 2], "removing a key takes the yes back");
}
