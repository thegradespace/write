//! A live check of the assistant against the real Claude API, through the same prompts, client
//! and parser the app uses (`wordcraft_assistant::run` with the `live` client).
//!
//! It costs money, so it never runs by itself:
//!
//! ```text
//! GS_LIVE_CLAUDE_KEY_FILE=/path/to/file-holding-the-key \
//!   cargo run -p wordcraft-assistant --example live_check -- <out-dir> [case-prefix ...]
//! ```
//!
//! The key is read from the file named by `GS_LIVE_CLAUDE_KEY_FILE` and is never printed or
//! written. Without that variable the check says so and exits without sending anything. Each case
//! writes `<out-dir>/<case>.json` with the raw reply, the parsed outcome, latency, token usage and
//! the quality checks below, and prints one summary line.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use wordcraft_assistant::live::{self, Exchange, Options};
use wordcraft_assistant::{Error, Outcome, Prompt, Provider, Request, Secret, Target, Task, Tone, Transport, run};

/// The real client, with a note of what each request cost.
struct Probe {
    options: Options,
    last: Mutex<Option<(Exchange, Duration)>>,
    elapsed: Mutex<Duration>,
}

impl Probe {
    fn new(options: Options) -> Self {
        Self { options, last: Mutex::new(None), elapsed: Mutex::new(Duration::ZERO) }
    }
}

impl Transport for Probe {
    fn send(&self, provider: Provider, key: &Secret, prompt: &Prompt) -> Result<String, Error> {
        assert_eq!(provider, Provider::Claude, "the live check only talks to Claude");
        let started = Instant::now();
        let result = live::claude(key, prompt, &self.options);
        *self.elapsed.lock().unwrap() = started.elapsed();
        let exchange = result?;
        *self.last.lock().unwrap() = Some((exchange.clone(), started.elapsed()));
        live::checked(exchange)
    }
}

fn samples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/samples")
}

fn sample(name: &str) -> String {
    match name {
        "blank" => "   ".to_owned(),
        "essay-p1" => sample("essay").split("\n\n").nth(1).unwrap().to_owned(),
        "letter-clumsy" => sample("letter").split("\n\n").nth(3).unwrap().to_owned(),
        "clean" => "Dear Aunt Rose,\nThank you for the present you sent last week. It arrived on Tuesday.\nThe children were playing with it all weekend.\nWe hope to see you in February, if the trains are running.\nWith love,\nSam".to_owned(),
        "idea" => "A short piece about my grandmother's bakery closing after forty years.".to_owned(),
        _ => std::fs::read_to_string(samples().join(format!("{name}.txt"))).unwrap().trim_end().to_owned(),
    }
}

/// The writer's answers fed back to Grow, in order.
const GROW_ANSWERS: [&str; 4] = [
    "People in the town who bought bread there, and my own children, who never saw it open.",
    "On the last morning, when she baked the final batch and there was a queue down the street.",
    "A kind of warm sadness, and a wish to notice the small places they still have.",
    "With the empty shop window and the smell of bread that still hangs in the street a week later.",
];

struct Case {
    name: String,
    sample: &'static str,
    task: Task,
}

fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    let mut add = |name: &str, sample: &'static str, task: Task| out.push(Case { name: name.to_owned(), sample, task });
    add("ping", "idea", Task::Ping);
    for s in ["letter", "essay", "draft", "fiction", "french", "tricky", "one-word", "blank"] {
        add(&format!("check-{s}"), s, Task::Check);
    }
    add("shorten-letter-clumsy", "letter-clumsy", Task::Shorten);
    add("plainer-letter-clumsy", "letter-clumsy", Task::Plainer);
    add("shorten-draft", "draft", Task::Shorten);
    add("plainer-essay-p1", "essay-p1", Task::Plainer);
    add("writeup-letter", "letter", Task::WriteUp("a two-line reply accepting the invitation".to_owned()));
    add("ask-essay", "essay", Task::Ask("what is the main argument?".to_owned()));
    add("ask-letter-missing", "letter", Task::Ask("what time does the opening start?".to_owned()));
    // What the Assistant box sends for "correct the whole letter" with nothing selected.
    add("instruct-correct-letter", "letter", Task::Instruct { instruction: "Correct the whole letter.".to_owned(), target: Target::Document });
    // A question about a finished letter: the corrections must come with the answer.
    add(
        "instruct-ready-to-send",
        "letter",
        Task::Instruct { instruction: "can this be sent as is? or any corrections?".to_owned(), target: Target::Document },
    );
    // Nothing is wrong with this one, so nothing should be changed.
    add(
        "instruct-ready-clean",
        "clean",
        Task::Instruct { instruction: "can this be sent as is? or any corrections?".to_owned(), target: Target::Document },
    );
    add("instruct-warmer", "clean", Task::Instruct { instruction: "make it a bit warmer".to_owned(), target: Target::Document });
    // "Writing a letter to my Dad…" typed in an empty document.
    add(
        "draft-letter",
        "blank",
        Task::Instruct { instruction: "Writing a letter to my Dad, thanking him for all his support".to_owned(), target: Target::Blank },
    );
    add("feedback-balanced-french", "french", Task::Feedback(Tone::Balanced));
    for s in ["essay", "fiction"] {
        for (label, tone) in [("calm", Tone::Calm), ("balanced", Tone::Balanced), ("harsh", Tone::Harsh)] {
            add(&format!("feedback-{label}-{s}"), s, Task::Feedback(tone));
        }
    }
    out
}

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(out_dir) = args.next().map(PathBuf::from) else {
        eprintln!("usage: live_check <out-dir> [case-prefix ...]");
        std::process::exit(2);
    };
    let only: Vec<String> = args.collect();
    let Ok(key_file) = std::env::var("GS_LIVE_CLAUDE_KEY_FILE") else {
        println!("GS_LIVE_CLAUDE_KEY_FILE is not set: nothing was sent.");
        return;
    };
    let key = Secret::new(std::fs::read_to_string(&key_file).expect("the key file can be read"));
    std::fs::create_dir_all(&out_dir).unwrap();
    let wanted = |name: &str| only.is_empty() || only.iter().any(|p| name.starts_with(p.as_str()));

    for case in cases().into_iter().filter(|c| wanted(&c.name)) {
        let request = Request::new(case.task.clone(), sample(case.sample));
        let probe = Probe::new(Options::default());
        let result = run(&probe, Provider::Claude, Some(&key), &request);
        report(&out_dir, &case.name, case.sample, &request, &probe, &result);
    }
    if wanted("grow") {
        grow(&out_dir, &key);
    }
    if wanted("pack") {
        let request = Request::new(
            Task::LessonPack { topic: "How rivers shape the land: erosion, transport and deposition".into(), audience: "Year 8 geography".into() },
            "",
        );
        let probe = Probe::new(Options::default());
        let result = run(&probe, Provider::Claude, Some(&key), &request);
        report(&out_dir, "pack", "none", &request, &probe, &result);
        if let Ok(Outcome::Pack(pack)) = &result {
            std::fs::write(out_dir.join("pack-slides.md"), pack.slides_markdown()).unwrap();
            std::fs::write(out_dir.join("pack-worksheet.md"), pack.worksheet_markdown()).unwrap();
            std::fs::write(out_dir.join("pack-markbook.csv"), pack.markbook_csv()).unwrap();
        }
    }
    if wanted("retone") {
        retone(&out_dir, &key);
    }
    if wanted("err") {
        errors(&out_dir, &key);
    }
}

/// One Balanced read of each sample, then the same notes in Calm and Harsh. The parser keeps the
/// quotes, so this checks the service rewords every note and keeps the count and the order.
fn retone(out_dir: &Path, key: &Secret) {
    for s in ["essay", "fiction"] {
        let request = Request::new(Task::Feedback(Tone::Balanced), sample(s));
        let probe = Probe::new(Options::default());
        let result = run(&probe, Provider::Claude, Some(key), &request);
        report(out_dir, &format!("retone-{s}-base"), s, &request, &probe, &result);
        let Ok(Outcome::Fixes(base)) = result else { continue };
        for (label, tone) in [("calm", Tone::Calm), ("harsh", Tone::Harsh)] {
            let request = Request::new(Task::Retone { tone, fixes: base.clone() }, sample(s));
            let probe = Probe::new(Options::default());
            let result = run(&probe, Provider::Claude, Some(key), &request);
            report(out_dir, &format!("retone-{s}-{label}"), s, &request, &probe, &result);
            if let Ok(Outcome::Fixes(new)) = &result {
                let same_titles = base.iter().zip(new).filter(|(a, b)| a.title == b.title).count();
                let same_notes = base.iter().zip(new).filter(|(a, b)| a.note == b.note).count();
                println!("  retone {s} {label}: {} notes, quotes kept, {same_titles} titles and {same_notes} notes unchanged", new.len());
                for (a, b) in base.iter().zip(new) {
                    println!("    [{}] -> [{}]", a.title, b.title);
                }
            }
        }
    }
}

fn grow(out_dir: &Path, key: &Secret) {
    let mut answers: Vec<(String, String)> = Vec::new();
    for (step, answer) in GROW_ANSWERS.iter().enumerate() {
        let request = Request::new(Task::Grow { answers: answers.clone() }, sample("idea"));
        let probe = Probe::new(Options::default());
        let result = run(&probe, Provider::Claude, Some(key), &request);
        report(out_dir, &format!("grow-{}", step + 1), "idea", &request, &probe, &result);
        let Ok(Outcome::Question(question)) = result else { return };
        answers.push((question, (*answer).to_owned()));
    }
}

fn errors(out_dir: &Path, key: &Secret) {
    let request = Request::new(Task::Check, sample("letter"));
    // A made-up key.
    let probe = Probe::new(Options::default());
    let result = run(&probe, Provider::Claude, Some(&Secret::new("sk-ant-invalid-test")), &request);
    report(out_dir, "err-badkey", "letter", &request, &probe, &result);
    // Nothing listens on this port, so the connection is refused. No retries, so it fails at once.
    let probe = Probe::new(Options { base_url: Some("http://127.0.0.1:9".to_owned()), max_retries: Some(0), ..Options::default() });
    let result = run(&probe, Provider::Claude, Some(key), &request);
    report(out_dir, "err-network", "letter", &request, &probe, &result);
    // A name that does not resolve.
    let probe = Probe::new(Options { base_url: Some("https://api.invalid".to_owned()), max_retries: Some(0), ..Options::default() });
    let result = run(&probe, Provider::Claude, Some(key), &request);
    report(out_dir, "err-dns", "letter", &request, &probe, &result);
    // Too little room to finish: the reply is cut off.
    let probe = Probe::new(Options { max_tokens: 20, ..Options::default() });
    let result = run(&probe, Provider::Claude, Some(key), &request);
    report(out_dir, "err-cutoff", "letter", &request, &probe, &result);
}

fn report(out_dir: &Path, name: &str, sample_name: &str, request: &Request, probe: &Probe, result: &Result<Outcome, Error>) {
    let last = probe.last.lock().unwrap().clone();
    let elapsed = *probe.elapsed.lock().unwrap();
    let raw = last.as_ref().map(|(e, _)| e.text.clone()).unwrap_or_default();
    let mut record = json!({
        "case": name,
        "sample": sample_name,
        "task": format!("{:?}", request.task),
        "latency_ms": elapsed.as_millis() as u64,
        "model": last.as_ref().map(|(e, _)| e.model.clone()),
        "stop_reason": last.as_ref().map(|(e, _)| e.stop_reason.clone()),
        "input_tokens": last.as_ref().map(|(e, _)| e.input_tokens),
        "output_tokens": last.as_ref().map(|(e, _)| e.output_tokens),
        "raw": raw,
        "bare_json": raw.trim_start().starts_with('['),
    });
    match result {
        Ok(outcome) => record["outcome"] = outcome_json(outcome),
        Err(error) => record["error"] = json!({"debug": format!("{error:?}"), "message": error.message()}),
    }
    let checks = quality(name, sample_name, request, &raw, result);
    record["checks"] = checks.clone();
    std::fs::write(out_dir.join(format!("{name}.json")), serde_json::to_string_pretty(&record).unwrap()).unwrap();
    println!(
        "{name}\t{sample_name}\t{}ms\tin={}\tout={}\tstop={}\t{}\t{}",
        elapsed.as_millis(),
        record["input_tokens"],
        record["output_tokens"],
        record["stop_reason"].as_str().unwrap_or("-"),
        match result {
            Ok(_) => "ok".to_owned(),
            Err(e) => format!("ERR {e:?} / {}", e.message()),
        },
        checks
    );
}

fn outcome_json(outcome: &Outcome) -> Value {
    match outcome {
        Outcome::Suggestions(s) => json!({"suggestions": s.iter().map(|s| json!({
            "kind": format!("{:?}", s.kind), "original": s.original, "replacement": s.replacement, "why": s.why
        })).collect::<Vec<_>>()}),
        Outcome::Rewrite(t) => json!({"rewrite": t}),
        Outcome::Text(t) => json!({"text": t}),
        Outcome::Work(w) => {
            json!({"say": w.say, "missed": w.missed, "rewrite": w.rewrite, "draft": w.draft, "changes": w.changes.iter().map(|s| json!({
            "kind": format!("{:?}", s.kind), "original": s.original, "replacement": s.replacement, "why": s.why
        })).collect::<Vec<_>>()})
        }
        Outcome::Fixes(f) => json!({"fixes": f.iter().map(|f| json!({"title": f.title, "note": f.note, "quote": f.quote})).collect::<Vec<_>>()}),
        Outcome::Question(q) => json!({"question": q}),
        Outcome::Pack(p) => {
            json!({"title": p.title, "objectives": p.objectives, "slides": p.slides.iter().map(|s| json!({"title": s.title, "points": s.points})).collect::<Vec<_>>(),
            "questions": p.questions, "criteria": p.criteria})
        }
        Outcome::Connected => json!("connected"),
    }
}

/// The items of the JSON array in a raw reply, read the same lenient way the app reads it.
fn raw_items(raw: &str) -> Vec<Value> {
    let (Some(start), Some(end)) = (raw.find('['), raw.rfind(']')) else { return Vec::new() };
    if end < start {
        return Vec::new();
    }
    serde_json::from_str(&raw[start..=end]).unwrap_or_default()
}

fn s(item: &Value, field: &str) -> String {
    item.get(field).and_then(Value::as_str).unwrap_or_default().trim().to_owned()
}

/// Runs of words in quotation marks inside `note`.
fn quoted(note: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (open, close) in [('"', '"'), ('“', '”'), ('‘', '’')] {
        let mut rest = note;
        while let Some(a) = rest.find(open) {
            let after = &rest[a + open.len_utf8()..];
            let Some(b) = after.find(close) else { break };
            out.push(after[..b].to_owned());
            rest = &after[b + close.len_utf8()..];
        }
    }
    out
}

fn quality(name: &str, sample_name: &str, request: &Request, raw: &str, result: &Result<Outcome, Error>) -> Value {
    let text = &request.text;
    match (&request.task, result) {
        (Task::Check, Ok(Outcome::Suggestions(kept))) => {
            let items = raw_items(raw);
            let mut dropped = Vec::new();
            let mut seen: Vec<String> = Vec::new();
            for item in &items {
                let (o, r) = (s(item, "original"), s(item, "replacement"));
                let why = if o.is_empty() {
                    Some("empty original")
                } else if o == r {
                    Some("no change")
                } else if !text.contains(&o) {
                    Some("not verbatim")
                } else if seen.contains(&o) {
                    Some("duplicate")
                } else if !kept.iter().any(|k| k.original.trim_start() == o) {
                    Some("overlaps an earlier suggestion")
                } else {
                    None
                };
                seen.push(o.clone());
                if let Some(why) = why {
                    dropped.push(json!({"why": why, "original": o, "replacement": r}));
                }
            }
            let expect: Value = serde_json::from_str(&std::fs::read_to_string(samples().join("expect.json")).unwrap()).unwrap();
            let e = &expect[sample_name];
            let planted: Vec<(String, String)> = e["planted"]
                .as_array()
                .map(|a| a.iter().map(|p| (p[0].as_str().unwrap().to_owned(), p[1].as_str().unwrap().to_owned())).collect())
                .unwrap_or_default();
            let missed: Vec<&String> = planted.iter().map(|(w, _)| w).filter(|w| !kept.iter().any(|k| k.original.contains(w.as_str()))).collect();
            let uk_changed: Vec<String> = e["keep"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .filter(|w| kept.iter().any(|k| k.original.contains(w) && !k.replacement.contains(w)))
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            let clumsy = e["clumsy"].as_str().map(|c| kept.iter().any(|k| k.original.contains(c) || c.contains(k.original.as_str())));
            json!({"raw_items": items.len(), "kept": kept.len(), "dropped": dropped, "planted": planted.len(), "missed": missed, "uk_changed": uk_changed, "clumsy_flagged": clumsy})
        }
        (Task::Feedback(_), Ok(Outcome::Fixes(fixes))) => {
            let items = raw_items(raw);
            let extra_fields: Vec<String> = items
                .iter()
                .filter_map(Value::as_object)
                .flat_map(|o| o.keys().filter(|k| !["title", "note", "quote"].contains(&k.as_str())).cloned().collect::<Vec<_>>())
                .collect();
            // Quoted wording in a note that is not the writer's own is a sign of rewritten text.
            let foreign: Vec<String> =
                fixes.iter().flat_map(|f| quoted(&f.note)).filter(|q| q.split_whitespace().count() >= 3 && !text.contains(q.as_str())).collect();
            let bad_quotes = items.iter().filter(|i| !s(i, "quote").is_empty() && !text.contains(&s(i, "quote"))).count();
            let long_quotes = fixes.iter().filter(|f| f.quote.split_whitespace().count() > 12).count();
            json!({"raw_items": items.len(), "kept": fixes.len(), "titles": fixes.iter().map(|f| f.title.clone()).collect::<Vec<_>>(),
                   "extra_fields": extra_fields, "foreign_quoted_wording": foreign, "quotes_not_verbatim": bad_quotes, "quotes_over_12_words": long_quotes})
        }
        (Task::Grow { .. }, Ok(Outcome::Question(q))) => {
            json!({"question_marks": q.matches('?').count(), "raw_lines": raw.lines().filter(|l| !l.trim().is_empty()).count(), "words": q.split_whitespace().count()})
        }
        (Task::Shorten | Task::Plainer, Ok(Outcome::Rewrite(r))) => {
            json!({"words_before": text.split_whitespace().count(), "words_after": r.split_whitespace().count()})
        }
        (Task::Instruct { .. }, Ok(outcome)) => {
            let expect: Value = serde_json::from_str(&std::fs::read_to_string(samples().join("expect.json")).unwrap()).unwrap();
            let e = &expect[sample_name];
            let Outcome::Work(work) = outcome else { return json!({"case": name}) };
            // The text as it would be with everything accepted.
            let r =
                work.rewrite.clone().unwrap_or_else(|| work.changes.iter().fold(text.to_owned(), |t, c| t.replacen(&c.original, &c.replacement, 1)));
            let r = &r;
            // Each planted mistake should be gone and its fix in place; British spellings stay.
            let planted: Vec<(String, String)> = e["planted"]
                .as_array()
                .map(|a| a.iter().map(|p| (p[0].as_str().unwrap().to_owned(), p[1].as_str().unwrap().to_owned())).collect())
                .unwrap_or_default();
            let left: Vec<&String> = planted.iter().map(|(w, _)| w).filter(|w| r.contains(w.as_str())).collect();
            let uk_changed: Vec<&str> =
                e["keep"].as_array().map(|a| a.iter().filter_map(Value::as_str).filter(|w| !r.contains(w)).collect()).unwrap_or_default();
            json!({"say": work.say, "changes": work.changes.len(), "missed": work.missed, "rewrite": work.rewrite.is_some(), "draft": work.draft, "words_before": text.split_whitespace().count(), "words_after": r.split_whitespace().count(),
                   "paragraphs_before": text.split('\n').filter(|l| !l.trim().is_empty()).count(),
                   "paragraphs_after": r.split('\n').filter(|l| !l.trim().is_empty()).count(),
                   "planted_left": left, "uk_changed": uk_changed, "markdown": r.contains("**") || r.contains("# ")})
        }
        (Task::WriteUp(_) | Task::Ask(_), Ok(Outcome::Text(t))) => {
            json!({"words": t.split_whitespace().count(), "lines": t.lines().filter(|l| !l.trim().is_empty()).count(), "markdown": t.contains("**") || t.contains("# ") || t.contains("\n- ")})
        }
        _ => json!({"case": name}),
    }
}
