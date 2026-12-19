//! Gradespace Suite Convert: Word to PDF, PDF to Word, Slides to PDF, Sheet to PDF and the
//! other pairs the four editors can already do, behind one command.
//!
//! Nothing is converted here. Each editor (Write, PDF, Slides, Sheets) has a command-line tool
//! that reads and writes its own file types; this crate decides which tool owns a conversion
//! ([`plan`]) and runs it ([`run`]). The file type is read from the file's extension.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The editor whose command-line tool does a conversion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Write,
    Pdf,
    Slides,
    Sheets,
}

impl Tool {
    pub const ALL: [Tool; 4] = [Tool::Write, Tool::Pdf, Tool::Slides, Tool::Sheets];

    /// What people call the editor.
    pub fn label(self) -> &'static str {
        match self {
            Tool::Write => "Write",
            Tool::Pdf => "PDF",
            Tool::Slides => "Slides",
            Tool::Sheets => "Sheets",
        }
    }

    /// The tool's program file.
    pub fn program(self) -> &'static str {
        match self {
            Tool::Write => "wordcraft-cli",
            Tool::Pdf => "pdfcraft-cli",
            Tool::Slides => "deckcraft-cli",
            Tool::Sheets => "gridcraft-cli",
        }
    }

    /// The file types the tool opens.
    pub fn reads(self) -> &'static [&'static str] {
        match self {
            Tool::Write => &["docx", "doc", "odt", "rtf", "html", "htm", "md", "txt", "tex"],
            Tool::Pdf => &["pdf"],
            Tool::Slides => &["pptx", "ppsx", "potx"],
            Tool::Sheets => &["xlsx", "xlsm", "xls", "xlsb", "ods", "csv", "tsv"],
        }
    }

    /// The file types the tool writes.
    pub fn writes(self) -> &'static [&'static str] {
        match self {
            Tool::Write => &["pdf", "docx", "odt", "rtf", "html", "md", "txt", "tex", "png"],
            Tool::Pdf => &["docx", "pptx", "html", "rtf", "md", "txt"],
            Tool::Slides => &["pdf", "pptx", "png", "jpg", "gif", "txt", "md", "rtf"],
            Tool::Sheets => &["pdf", "xlsx", "csv", "tsv", "html"],
        }
    }

    /// The tool that opens files of type `ext`. A type two tools open (`txt`, `html`) goes to the
    /// first in [`Tool::ALL`], Write.
    pub fn for_input(ext: &str) -> Option<Tool> {
        Tool::ALL.into_iter().find(|t| t.reads().contains(&ext))
    }
}

/// One conversion, decided but not yet run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub tool: Tool,
    pub input: PathBuf,
    pub output: PathBuf,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ConvertError {
    /// The file name has no extension to tell its type by.
    NoType(PathBuf),
    /// No editor opens this type.
    CannotRead(String),
    /// The editor that opens the input does not write the output type.
    CannotWrite { tool: Tool, from: String, to: String },
    /// The input and the output are the same file.
    SameFile,
    /// The input is not there.
    Missing(PathBuf),
    /// The editor's tool is not installed beside this program.
    ToolMissing(Tool, PathBuf),
    /// The tool ran and reported a failure.
    Failed { tool: Tool, message: String },
    /// The tool reported success but the output is missing or empty.
    NoOutput(PathBuf),
}

impl std::fmt::Display for ConvertError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConvertError::NoType(p) => write!(f, "{}: the file name needs an ending such as .docx or .pdf to say what type it is", p.display()),
            ConvertError::CannotRead(ext) => write!(f, "no editor opens .{ext} files"),
            ConvertError::CannotWrite { tool, from, to } => {
                write!(f, ".{from} to .{to} is not a conversion {} can do. From .{from} it writes: .{}", tool.label(), tool.writes().join(", ."))
            }
            ConvertError::SameFile => write!(f, "the output would replace the input: give the output another name"),
            ConvertError::Missing(p) => write!(f, "{}: no such file", p.display()),
            ConvertError::ToolMissing(tool, p) => write!(f, "{} is not installed (looked for {})", tool.label(), p.display()),
            ConvertError::Failed { tool, message } => write!(f, "{} could not convert the file: {message}", tool.label()),
            ConvertError::NoOutput(p) => write!(f, "the conversion finished but wrote nothing to {}", p.display()),
        }
    }
}

impl std::error::Error for ConvertError {}

fn type_of(path: &Path) -> Result<String, ConvertError> {
    path.extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty())
        .map(str::to_ascii_lowercase)
        .ok_or_else(|| ConvertError::NoType(path.to_path_buf()))
}

/// Decides which editor converts `input` to `output`, by their file types. Nothing is read or run.
pub fn plan(input: &Path, output: &Path) -> Result<Plan, ConvertError> {
    let (from, to) = (type_of(input)?, type_of(output)?);
    if input == output {
        return Err(ConvertError::SameFile);
    }
    let tool = Tool::for_input(&from).ok_or_else(|| ConvertError::CannotRead(from.clone()))?;
    if !tool.writes().contains(&to.as_str()) {
        return Err(ConvertError::CannotWrite { tool, from, to });
    }
    Ok(Plan { tool, input: input.to_path_buf(), output: output.to_path_buf() })
}

/// Where the editors' tools are: the folder named by `GRADESPACE_TOOLS`, else the folder this
/// program is in.
pub fn tools_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("GRADESPACE_TOOLS").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)).unwrap_or_default()
}

/// The program for `tool`: the one in `tools` when it is there, else the one inside the editor's own
/// app beside this one (`Gradespace Sheets.app` next to `Gradespace Write.app`), so a converter
/// started from one app finds the others installed in the same folder.
pub fn program_path(tool: Tool, tools: &Path) -> PathBuf {
    let here = tools.join(tool.program());
    if here.is_file() {
        return here;
    }
    // tools = …/<Some>.app/Contents/MacOS: the apps' folder is three levels up.
    let in_bundle = tools.file_name().is_some_and(|n| n == "MacOS") && tools.parent().and_then(Path::file_name).is_some_and(|n| n == "Contents");
    if in_bundle && let Some(apps) = tools.ancestors().nth(3) {
        let sibling = apps.join(format!("Gradespace {}.app", tool.label())).join("Contents/MacOS").join(tool.program());
        if sibling.is_file() {
            return sibling;
        }
    }
    here
}

/// The command that carries out `plan` with the tools in `tools`. The PDF tool takes its steps as a
/// script file: when the second value is `Some`, it is the script to put at `script` before the
/// command runs.
pub fn command(plan: &Plan, tools: &Path, script: &Path) -> (Command, Option<String>) {
    let mut cmd = Command::new(program_path(plan.tool, tools));
    match plan.tool {
        Tool::Write | Tool::Slides | Tool::Sheets => {
            cmd.arg("convert").arg(&plan.input).arg(&plan.output);
            (cmd, None)
        }
        Tool::Pdf => {
            let export = if type_of(&plan.output).as_deref() == Ok("txt") { "doc_export_text" } else { "doc_export_office" };
            let steps = serde_json::json!([
                {"tool": "doc_open", "args": {"path": plan.input}},
                {"tool": export, "args": {"doc": 1, "path": plan.output}},
            ]);
            cmd.arg("run").arg("--script").arg(script);
            (cmd, Some(steps.to_string()))
        }
    }
}

/// A file name for this run's script that no other run uses.
fn script_path() -> PathBuf {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    std::env::temp_dir().join(format!("gradespace-convert-{}-{stamp}.json", std::process::id()))
}

/// A path the tools can use whatever folder they run in.
fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

fn last_line(text: &[u8]) -> String {
    String::from_utf8_lossy(text).lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("no message").trim().to_string()
}

/// Runs `plan` with the tools in `tools`, and checks that the output was really written.
pub fn run(plan: &Plan, tools: &Path) -> Result<u64, ConvertError> {
    use std::process::Stdio;

    if !plan.input.is_file() {
        return Err(ConvertError::Missing(plan.input.clone()));
    }
    // The same file under two spellings ("a.docx" and "./a.docx", or another letter case on a Mac).
    if let (Ok(input), Ok(output)) = (std::fs::canonicalize(&plan.input), std::fs::canonicalize(&plan.output))
        && input == output
    {
        return Err(ConvertError::SameFile);
    }
    let program = program_path(plan.tool, tools);
    if !program.is_file() {
        return Err(ConvertError::ToolMissing(plan.tool, program));
    }
    let failed = |message: String| ConvertError::Failed { tool: plan.tool, message };
    let plan = Plan { tool: plan.tool, input: absolute(&plan.input), output: absolute(&plan.output) };
    // A stale output from an earlier run must not pass for this run's.
    let before = std::fs::metadata(&plan.output).and_then(|m| m.modified()).ok();
    let script = script_path();
    let (mut cmd, steps) = command(&plan, tools, &script);
    if let Some(steps) = &steps {
        // A new file only: never write through a name something else put there.
        use std::io::Write as _;
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&script).map_err(|e| failed(e.to_string()))?;
        file.write_all(steps.as_bytes()).map_err(|e| failed(e.to_string()))?;
    }
    let out = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).output();
    if steps.is_some() {
        let _ = std::fs::remove_file(&script);
    }
    let out = out.map_err(|e| failed(e.to_string()))?;
    if !out.status.success() {
        return Err(failed(last_line(if out.stderr.is_empty() { &out.stdout } else { &out.stderr })));
    }
    let written = std::fs::metadata(&plan.output).map_err(|_| ConvertError::NoOutput(plan.output.clone()))?;
    if written.len() == 0 || (before.is_some() && written.modified().ok() == before) {
        return Err(ConvertError::NoOutput(plan.output.clone()));
    }
    Ok(written.len())
}

/// Converts `input` to `output` with the installed tools; the size written, in bytes.
pub fn convert(input: &Path, output: &Path) -> Result<u64, ConvertError> {
    run(&plan(input, output)?, &tools_dir())
}

/// The conversions on offer, one line per editor, for help text.
pub fn summary() -> String {
    Tool::ALL
        .iter()
        .map(|t| format!("  {:<7} .{}\n          to .{}", t.label(), t.reads().join(" ."), t.writes().join(" .")))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(from: &str, to: &str) -> Result<Tool, ConvertError> {
        plan(Path::new(from), Path::new(to)).map(|p| p.tool)
    }

    #[test]
    fn the_four_named_conversions_go_to_the_editor_that_owns_the_input() {
        assert_eq!(tool("letter.docx", "letter.pdf"), Ok(Tool::Write));
        assert_eq!(tool("scan.pdf", "scan.docx"), Ok(Tool::Pdf));
        assert_eq!(tool("pitch.pptx", "pitch.pdf"), Ok(Tool::Slides));
        assert_eq!(tool("budget.xlsx", "budget.pdf"), Ok(Tool::Sheets));
    }

    #[test]
    fn the_type_is_read_from_the_ending_whatever_its_case() {
        assert_eq!(tool("/a b/LETTER.DOCX", "/a b/letter.Pdf"), Ok(Tool::Write));
        assert_eq!(tool("notes.md", "notes.docx"), Ok(Tool::Write));
        assert_eq!(tool("table.csv", "table.xlsx"), Ok(Tool::Sheets));
        assert_eq!(tool("deck.pdf", "deck.pptx"), Ok(Tool::Pdf));
    }

    #[test]
    fn what_cannot_be_done_is_refused_before_anything_runs() {
        assert_eq!(tool("letter", "letter.pdf"), Err(ConvertError::NoType("letter".into())));
        assert_eq!(tool("song.mp3", "song.pdf"), Err(ConvertError::CannotRead("mp3".into())));
        assert_eq!(tool("a.pdf", "a.pdf"), Err(ConvertError::SameFile));
        let refused = tool("budget.xlsx", "budget.docx").unwrap_err();
        assert_eq!(refused, ConvertError::CannotWrite { tool: Tool::Sheets, from: "xlsx".into(), to: "docx".into() });
        assert!(refused.to_string().contains("it writes: .pdf, .xlsx"), "{refused}");
    }

    #[test]
    fn the_same_file_under_another_spelling_is_refused_before_anything_runs() {
        let dir = std::env::temp_dir().join(format!("gradespace-convert-same-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let file = dir.join("a.docx");
        std::fs::write(&file, b"kept").unwrap();
        let other = dir.join("sub").join("..").join("a.docx");
        let plan = Plan { tool: Tool::Write, input: file.clone(), output: other };
        assert_eq!(run(&plan, &dir).unwrap_err(), ConvertError::SameFile);
        assert_eq!(std::fs::read(&file).unwrap(), b"kept");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_tool_missing_beside_the_converter_is_found_in_its_own_app_next_door() {
        let root = std::env::temp_dir().join(format!("gs-convert-apps-{}", std::process::id()));
        let write = root.join("Gradespace Write.app/Contents/MacOS");
        let sheets = root.join("Gradespace Sheets.app/Contents/MacOS");
        std::fs::create_dir_all(&write).unwrap();
        std::fs::create_dir_all(&sheets).unwrap();
        std::fs::write(write.join("wordcraft-cli"), b"").unwrap();
        std::fs::write(sheets.join("gridcraft-cli"), b"").unwrap();
        assert_eq!(program_path(Tool::Write, &write), write.join("wordcraft-cli"));
        assert_eq!(program_path(Tool::Sheets, &write), sheets.join("gridcraft-cli"));
        // Not installed anywhere: the path beside the converter, which the error then names.
        assert_eq!(program_path(Tool::Slides, &write), write.join("deckcraft-cli"));
        // A plain tools folder (GRADESPACE_TOOLS) is not an app bundle: no looking next door.
        let plain = root.join("tools");
        std::fs::create_dir_all(&plain).unwrap();
        assert_eq!(program_path(Tool::Sheets, &plain), plain.join("gridcraft-cli"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn every_readable_type_has_exactly_one_owner() {
        for t in Tool::ALL {
            for ext in t.reads() {
                assert_eq!(Tool::for_input(ext), Some(t), ".{ext}");
            }
        }
    }

    #[test]
    fn the_pdf_tool_gets_its_steps_as_a_script() {
        let p = plan(Path::new("in dir/a.pdf"), Path::new("out/a.docx")).unwrap();
        let (cmd, script) = command(&p, Path::new("/tools"), Path::new("/tmp/steps.json"));
        assert_eq!(cmd.get_program(), "/tools/pdfcraft-cli");
        assert_eq!(cmd.get_args().collect::<Vec<_>>(), ["run", "--script", "/tmp/steps.json"]);
        let steps: serde_json::Value = serde_json::from_str(&script.unwrap()).unwrap();
        assert_eq!(steps[0]["args"]["path"], "in dir/a.pdf");
        assert_eq!(steps[1]["tool"], "doc_export_office");
        assert_eq!(steps[1]["args"]["path"], "out/a.docx");
        let text = plan(Path::new("a.pdf"), Path::new("a.txt")).unwrap();
        assert!(command(&text, Path::new("/tools"), Path::new("s")).1.unwrap().contains("doc_export_text"));
        let (word, none) = command(&plan(Path::new("a.docx"), Path::new("a.pdf")).unwrap(), Path::new("/tools"), Path::new("s"));
        assert_eq!(word.get_args().collect::<Vec<_>>(), ["convert", "a.docx", "a.pdf"]);
        assert!(none.is_none());
    }

    #[test]
    fn a_missing_input_or_tool_is_said_plainly() {
        let dir = std::env::temp_dir();
        let p = plan(&dir.join("gs-convert-not-there.docx"), &dir.join("gs-convert-out.pdf")).unwrap();
        assert!(matches!(run(&p, &dir), Err(ConvertError::Missing(_))));
        let input = dir.join(format!("gs-convert-test-{}.docx", std::process::id()));
        std::fs::write(&input, b"x").unwrap();
        let p = plan(&input, &dir.join("gs-convert-out.pdf")).unwrap();
        assert!(matches!(run(&p, &dir.join("no-tools-here")), Err(ConvertError::ToolMissing(Tool::Write, _))));
        let _ = std::fs::remove_file(input);
    }
}
