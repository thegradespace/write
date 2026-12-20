//! A lesson pack: one topic planned as a slide deck, a worksheet and a mark book, so the three
//! agree with each other. The plan is text only; the apps turn it into files.

use serde::Deserialize;

/// The most of each part a pack keeps, whatever the reply held.
pub const MAX_SLIDES: usize = 12;
pub const MAX_POINTS: usize = 6;
pub const MAX_QUESTIONS: usize = 12;
pub const MAX_CRITERIA: usize = 6;
/// The blank pupil rows a mark book starts with.
pub const PUPIL_ROWS: usize = 30;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Slide {
    pub title: String,
    #[serde(default)]
    pub points: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Pack {
    pub title: String,
    #[serde(default)]
    pub objectives: Vec<String>,
    pub slides: Vec<Slide>,
    pub questions: Vec<String>,
    pub criteria: Vec<String>,
}

/// One line of plain text: no line breaks, and none of the marks that would start a heading, a
/// list or a table when the line is read back as Markdown.
fn line(text: &str) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let bare = joined.trim_start_matches(['#', '-', '*', '>', '|', ' ']);
    // A number the reply put in front ("1. ", "2) "): the files number their own lines.
    let digits = bare.chars().take_while(char::is_ascii_digit).count();
    let bare = match bare[digits..].strip_prefix(['.', ')']) {
        Some(rest) if digits > 0 && rest.starts_with(' ') => rest,
        _ => bare,
    };
    bare.trim().to_owned()
}

fn lines(items: Vec<String>, most: usize) -> Vec<String> {
    items.iter().map(|i| line(i)).filter(|i| !i.is_empty()).take(most).collect()
}

impl Pack {
    /// The pack in `reply`: the JSON object in it, tidied and cut to size. `None` when there is
    /// no object, or it lacks a title, a slide, a question or a criterion.
    pub fn parse(reply: &str) -> Option<Pack> {
        let (start, end) = (reply.find('{')?, reply.rfind('}')?);
        let raw: Pack = serde_json::from_str(reply.get(start..=end)?).ok()?;
        let slides: Vec<Slide> = raw
            .slides
            .into_iter()
            .map(|s| Slide { title: line(&s.title), points: lines(s.points, MAX_POINTS) })
            .filter(|s| !s.title.is_empty())
            .take(MAX_SLIDES)
            .collect();
        let pack = Pack {
            title: line(&raw.title),
            objectives: lines(raw.objectives, MAX_POINTS),
            slides,
            questions: lines(raw.questions, MAX_QUESTIONS),
            criteria: lines(raw.criteria, MAX_CRITERIA),
        };
        (!pack.title.is_empty() && !pack.slides.is_empty() && !pack.questions.is_empty() && !pack.criteria.is_empty()).then_some(pack)
    }

    /// The deck as Markdown, as Slides reads it: each `#` heading a slide, its bullets the text.
    pub fn slides_markdown(&self) -> String {
        let mut out = format!("# {}\n\n", self.title);
        for o in &self.objectives {
            out.push_str(&format!("- {o}\n"));
        }
        for s in &self.slides {
            out.push_str(&format!("\n# {}\n\n", s.title));
            for p in &s.points {
                out.push_str(&format!("- {p}\n"));
            }
        }
        out
    }

    /// The worksheet as Markdown: name and date lines, what the lesson is for, then the questions
    /// numbered, each with room to answer.
    pub fn worksheet_markdown(&self) -> String {
        let mut out = format!("# {}\n\nName: ______________________    Date: ______________\n", self.title);
        if !self.objectives.is_empty() {
            out.push_str("\n## What you will learn\n\n");
            for o in &self.objectives {
                out.push_str(&format!("- {o}\n"));
            }
        }
        out.push_str("\n## Questions\n");
        for (n, q) in self.questions.iter().enumerate() {
            out.push_str(&format!(
                "\n{}. {q}\n\n______________________________________________\n\n______________________________________________\n",
                n + 1
            ));
        }
        out
    }

    /// The mark book as CSV: a heading row (Pupil, each criterion, Total, Comment). CSV holds no
    /// formulas, so Total is for the teacher to fill in unless Sheets adds them ([`Pack::markbook_steps`]).
    pub fn markbook_csv(&self) -> String {
        let cell = |text: &str| if text.contains([',', '"']) { format!("\"{}\"", text.replace('"', "\"\"")) } else { text.to_owned() };
        let mut heads = vec!["Pupil".to_owned()];
        heads.extend(self.criteria.iter().map(|c| cell(c)));
        heads.extend(["Total".to_owned(), "Comment".to_owned()]);
        heads.join(",") + "\n"
    }

    /// The steps Sheets runs on the opened CSV to finish the mark book, one command per line: a
    /// Total for each of [`PUPIL_ROWS`] pupil rows that adds the row's marks, a bold heading row
    /// that stays in view, and columns as wide as their headings.
    pub fn markbook_steps(&self) -> String {
        let n = self.criteria.len();
        let (last, total, end) = (column(n), column(n + 1), column(n + 2));
        let sums: Vec<serde_json::Value> = (2..PUPIL_ROWS + 2).map(|row| serde_json::json!([format!("=SUM(B{row}:{last}{row})")])).collect();
        let steps = [
            ("range.setValues", serde_json::json!({"range": format!("{total}2"), "values": sums})),
            ("selection.set", serde_json::json!({"range": format!("A1:{end}1")})),
            ("home.bold", serde_json::json!({})),
            ("selection.set", serde_json::json!({"range": format!("A:{end}")})),
            ("home.autofitColumnWidth", serde_json::json!({})),
            ("view.freezePanes", serde_json::json!({"cell": "B2"})),
            ("selection.set", serde_json::json!({"range": "A2"})),
        ];
        steps.iter().map(|(id, params)| format!("{id}={params}\n")).collect()
    }
}

/// The letter of the `n`th column counted from A as 0 (criteria never pass Z).
fn column(n: usize) -> char {
    char::from(b'A' + n.min(25) as u8)
}
