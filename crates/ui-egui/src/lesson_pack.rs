//! Saving a lesson pack: the Assistant's plan becomes three files in one folder, each made by the
//! app that owns its type. Slides makes the deck, Write the worksheet (in the teacher's handwriting
//! font when they have one) and Sheets the mark book. An app that isn't installed is not an error:
//! its file is kept in the plain form that app opens (Markdown, CSV), and the note says so.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use wordcraft_assistant::pack::Pack;
use wordcraft_convert::{Plan, Tool, program_path};

/// What was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Saved {
    pub folder: PathBuf,
    /// The deck, the worksheet and the mark book, in that order.
    pub files: Vec<PathBuf>,
    /// Plain lines for the teacher: what was saved in a simpler form and why.
    pub notes: Vec<String>,
}

/// A file or folder name from `title`: its letters, digits and spaces, without the characters a
/// file system refuses, and not too long.
pub(crate) fn file_name(title: &str) -> String {
    let kept: String = title.chars().map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '\'' | ',' | '(' | ')') { c } else { ' ' }).collect();
    let name = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = name.chars().take(60).collect();
    if name.trim().is_empty() { "Lesson".to_owned() } else { name.trim().to_owned() }
}

/// `parent/name`, or `parent/name (2)`, `(3)`… when that is taken: a pack never writes into a
/// folder that is already there.
fn free_folder(parent: &Path, name: &str) -> PathBuf {
    let first = parent.join(name);
    if !first.exists() {
        return first;
    }
    (2..).map(|n| parent.join(format!("{name} ({n})"))).find(|p| !p.exists()).unwrap_or(first)
}

fn ran(mut command: Command, output: &Path) -> Result<(), String> {
    let out = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        let text = if out.stderr.is_empty() { &out.stdout } else { &out.stderr };
        return Err(String::from_utf8_lossy(text).lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("no message").trim().to_owned());
    }
    if std::fs::metadata(output).map(|m| m.len()).unwrap_or(0) == 0 {
        return Err("nothing was written".to_owned());
    }
    Ok(())
}

/// Makes `output` from `source` with `tool`, by `make`. On success the plain source is removed and
/// the output is the file; otherwise the source stays as the file, with a note saying why.
fn made(tool: Tool, tools: &Path, source: PathBuf, output: PathBuf, notes: &mut Vec<String>, make: impl FnOnce(&Path) -> Command) -> PathBuf {
    let program = program_path(tool, tools);
    let plain = source.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if !program.is_file() {
        notes.push(format!("Gradespace {} isn't installed here, so “{plain}” is saved in the plain form it opens.", tool.label()));
        return source;
    }
    match ran(make(&program), &output) {
        Ok(()) => {
            let _ = std::fs::remove_file(&source);
            output
        }
        Err(why) => {
            let _ = std::fs::remove_file(&output);
            notes.push(format!("Gradespace {} could not make its file ({why}), so “{plain}” is saved in the plain form it opens.", tool.label()));
            source
        }
    }
}

/// Writes `pack` into a new folder under `parent`, using the apps' tools in `tools`. `font` is the
/// teacher's handwriting font for the worksheet, when they have one.
pub(crate) fn save(pack: &Pack, parent: &Path, tools: &Path, font: Option<&str>) -> Result<Saved, String> {
    let folder = free_folder(parent, &file_name(&pack.title));
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let write = |name: &str, text: String| -> Result<PathBuf, String> {
        let path = folder.join(name);
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
    };
    let mut notes = Vec::new();

    let deck_md = write("Slides.md", pack.slides_markdown())?;
    let deck = made(Tool::Slides, tools, deck_md.clone(), folder.join("Slides.pptx"), &mut notes, |program| {
        let plan = Plan { tool: Tool::Slides, input: deck_md.clone(), output: folder.join("Slides.pptx") };
        let mut c = Command::new(program);
        c.arg("convert").arg(&plan.input).arg(&plan.output);
        c
    });

    let sheet_md = write("Worksheet.md", pack.worksheet_markdown())?;
    let docx = folder.join("Worksheet.docx");
    let worksheet = made(Tool::Write, tools, sheet_md.clone(), docx.clone(), &mut notes, |program| {
        let mut c = Command::new(program);
        match font {
            Some(font) => {
                c.arg("run").arg("--file").arg(&sheet_md).arg("--cmd").arg("select.all={}");
                c.arg("--cmd").arg(format!("format.font={}", serde_json::json!({"name": font}))).arg("--save").arg(&docx);
            }
            None => {
                c.arg("convert").arg(&sheet_md).arg(&docx);
            }
        }
        c
    });

    let book_csv = write("Mark book.csv", pack.markbook_csv())?;
    let steps = write("Mark book steps.jsonl", pack.markbook_steps())?;
    let xlsx = folder.join("Mark book.xlsx");
    let markbook = made(Tool::Sheets, tools, book_csv.clone(), xlsx.clone(), &mut notes, |program| {
        let mut c = Command::new(program);
        c.arg("run").arg("--in").arg(&book_csv).arg("--script").arg(&steps).arg("--quiet").arg("--out").arg(&xlsx);
        c
    });
    let _ = std::fs::remove_file(&steps);
    if markbook == book_csv {
        notes.push("The mark book's Total column is empty: totals are added when Gradespace Sheets makes the file.".to_owned());
    }
    Ok(Saved { folder, files: vec![deck, worksheet, markbook], notes })
}

/// Where packs go: `Lesson packs` in the person's Documents folder.
pub(crate) fn home() -> Option<PathBuf> {
    let base = if cfg!(windows) { std::env::var_os("USERPROFILE") } else { std::env::var_os("HOME") }?;
    Some(PathBuf::from(base).join("Documents").join("Lesson packs"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPLY: &str = r#"{"title": "Rivers: erosion / transport?", "objectives": ["Name three kinds of erosion"],
        "slides": [{"title": "What a river does", "points": ["It wears land away"]}],
        "questions": ["What is erosion?"], "criteria": ["Key terms", "Diagram"]}"#;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gs-pack-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_title_becomes_a_safe_folder_name() {
        assert_eq!(file_name("Rivers: erosion / transport?"), "Rivers erosion transport");
        assert_eq!(file_name("../../etc"), "etc");
        assert_eq!(file_name(" :/ "), "Lesson");
        assert_eq!(file_name(&"a".repeat(200)).chars().count(), 60);
    }

    #[test]
    fn without_the_other_apps_the_pack_is_saved_in_plain_forms_and_says_so() {
        let (home, tools) = (scratch("plain-home"), scratch("plain-tools"));
        let pack = Pack::parse(REPLY).unwrap();
        let saved = save(&pack, &home, &tools, None).unwrap();
        assert_eq!(saved.folder, home.join("Rivers erosion transport"));
        let names: Vec<String> = saved.files.iter().map(|f| f.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["Slides.md", "Worksheet.md", "Mark book.csv"]);
        assert!(saved.files.iter().all(|f| f.is_file()));
        assert!(!saved.folder.join("Mark book steps.jsonl").exists(), "the steps file is not left behind");
        assert_eq!(saved.notes.len(), 4, "{:?}", saved.notes);
        assert!(saved.notes[0].contains("Gradespace Slides isn't installed"), "{:?}", saved.notes);
        // A second save never writes into the first one's folder.
        let again = save(&pack, &home, &tools, None).unwrap();
        assert_eq!(again.folder, home.join("Rivers erosion transport (2)"));
        let _ = std::fs::remove_dir_all(&home);
        let _ = std::fs::remove_dir_all(&tools);
    }

    /// Stand-ins for the three tools: each writes the arguments it was given to its last
    /// argument, the output file.
    #[cfg(unix)]
    #[test]
    fn each_file_is_made_by_its_own_app_and_the_worksheet_takes_the_handwriting_font() {
        use std::os::unix::fs::PermissionsExt as _;
        let (home, tools) = (scratch("made-home"), scratch("made-tools"));
        for tool in [Tool::Slides, Tool::Write, Tool::Sheets] {
            let path = tools.join(tool.program());
            std::fs::write(&path, "#!/bin/sh\nfor a; do last=\"$a\"; done\nprintf '%s\\n' \"$*\" > \"$last\"\n").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let pack = Pack::parse(REPLY).unwrap();
        let saved = save(&pack, &home, &tools, Some("Miss Hand")).unwrap();
        let names: Vec<String> = saved.files.iter().map(|f| f.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["Slides.pptx", "Worksheet.docx", "Mark book.xlsx"]);
        assert!(saved.notes.is_empty(), "{:?}", saved.notes);
        let left: Vec<String> = std::fs::read_dir(&saved.folder).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(left.len(), 3, "the plain sources are removed: {left:?}");
        let how = |at: usize| std::fs::read_to_string(&saved.files[at]).unwrap();
        assert!(how(0).starts_with("convert ") && how(0).contains("Slides.md"), "{}", how(0));
        assert!(how(1).contains(r#"format.font={"name":"Miss Hand"}"#) && how(1).contains("select.all={}"), "{}", how(1));
        assert!(how(2).starts_with("run --in ") && how(2).contains("Mark book steps.jsonl"), "{}", how(2));
        let _ = std::fs::remove_dir_all(&home);
        let _ = std::fs::remove_dir_all(&tools);
    }

    /// The real thing, with the installed apps' own tools: set `GS_PACK_TOOLS` to a folder that
    /// holds them (an app's `Contents/MacOS` finds the apps beside it) and `GS_PACK_OUT` to a
    /// folder to write in.
    #[test]
    #[ignore = "needs the installed apps"]
    fn the_installed_apps_make_a_real_pack() {
        let (Ok(tools), Ok(out)) = (std::env::var("GS_PACK_TOOLS"), std::env::var("GS_PACK_OUT")) else { return };
        let pack = Pack::parse(REPLY).unwrap();
        let saved = save(&pack, Path::new(&out), Path::new(&tools), std::env::var("GS_PACK_FONT").ok().as_deref()).unwrap();
        println!("{saved:#?}");
        let names: Vec<String> = saved.files.iter().map(|f| f.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["Slides.pptx", "Worksheet.docx", "Mark book.xlsx"], "{:?}", saved.notes);
        assert!(saved.notes.is_empty(), "{:?}", saved.notes);
    }
}
