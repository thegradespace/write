//! Gradespace Write: handwriting fonts. A person writes each character once (the interface's
//! Handwriting screen, or a script), and `handwriting.save` turns the strokes into four fonts,
//! Thin, Regular, Bold and Marker, that join the font list like any added font (`font.add`).
//!
//! The strokes are the source and are kept, so a character can be rewritten later: one JSON file
//! per handwriting in a `Handwriting` folder beside the user font folder. Without a user font
//! folder (a script, the web) handwritings last for the session. A person keeps at most
//! [`MAX_HANDWRITINGS`].

use std::path::PathBuf;
use std::sync::Mutex;

use serde_json::{Value, json};
use wordcraft_fonts::FontDb;
use wordcraft_handwriting::{
    FontError, Handwriting, Library, LibraryError, MAX_HANDWRITINGS, MAX_NAME_CHARS, Weight, build_font, charset, family_name, file_name,
    sample_handwriting,
};

use crate::{CmdError, CmdResult, CommandSpec, Session, p};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("handwriting.open", "Handwriting…", "Home › Font", open).pure(),
        CommandSpec::new("handwriting.list", "My Handwritings", "Home › Font", list)
            .params(r#"{} → {"handwritings": [{"id": string, "name": string, "written": number, "of": number, "families": [string]}], "max": number, "folder": string | null, "damaged": [string]}"#)
            .pure(),
        CommandSpec::new("handwriting.get", "Handwriting Strokes", "Home › Font", get)
            .params(r#"{"id": string} → {"handwriting": {"id", "name", "glyphs": {char: {"strokes": [{"points": [{"x", "y"}]}]}}}} — pen positions are fractions of a square pad, y down; the top line is at 0.22, the middle line 0.42, the baseline 0.71"#)
            .pure(),
        CommandSpec::new("handwriting.save", "Save Handwriting", "Home › Font", save)
            .params(r#"{"handwriting": {"id"?: string (omit for a new one), "name": string, "glyphs": {…}}} — keeps the strokes and builds its fonts: "<name>" (Regular and Bold), "<name> Thin" and "<name> Marker""#)
            .pure(),
        CommandSpec::new("handwriting.remove", "Remove Handwriting", "Home › Font", remove).params(r#"{"id": string}"#).pure(),
        CommandSpec::new("handwriting.addSample", "Add the Sample Handwriting", "Home › Font", add_sample).pure(),
    ]
}

/// Handwritings kept for the session when there is no folder to keep them in.
static SESSION: Mutex<Vec<Handwriting>> = Mutex::new(Vec::new());

fn session() -> std::sync::MutexGuard<'static, Vec<Handwriting>> {
    SESSION.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The folder handwritings are kept in: `Handwriting`, beside the user font folder.
fn folder() -> Option<PathBuf> {
    FontDb::global().user_font_dir().and_then(|fonts| fonts.parent().map(|settings| settings.join("Handwriting")))
}

fn failed(e: impl std::fmt::Display) -> CmdError {
    CmdError::Failed(e.to_string())
}

/// Automation confined to a write root may change the stores only when they are inside it, as for `font.add`.
fn check_stores() -> Result<(), CmdError> {
    for dir in [folder(), FontDb::global().user_font_dir()].into_iter().flatten() {
        crate::file_access::check_write(&dir.to_string_lossy()).map_err(CmdError::Failed)?;
    }
    Ok(())
}

fn all() -> Result<Vec<Handwriting>, CmdError> {
    match folder() {
        Some(dir) => Library::new(dir).list_readable().map(|(good, _)| good).map_err(failed),
        None => Ok(session().clone()),
    }
}

/// The stored files that could not be read, a line each. They are left alone and count towards the limit.
fn damaged() -> Vec<String> {
    folder().and_then(|dir| Library::new(dir).list_readable().ok()).map(|(_, damaged)| damaged).unwrap_or_default()
}

fn find(id: &str) -> Result<Option<Handwriting>, CmdError> {
    Ok(all()?.into_iter().find(|h| h.id == id))
}

fn keep(hw: &Handwriting) -> Result<(), CmdError> {
    match folder() {
        Some(dir) => Library::new(dir).save(hw).map_err(failed),
        None => {
            let mut kept = session();
            match kept.iter().position(|h| h.id == hw.id) {
                Some(at) => kept[at] = hw.clone(),
                None if kept.len() >= MAX_HANDWRITINGS => return Err(failed(LibraryError::Full)),
                None => kept.push(hw.clone()),
            }
            Ok(())
        }
    }
}

fn forget(id: &str) -> Result<(), CmdError> {
    match folder() {
        Some(dir) => Library::new(dir).remove(id).map_err(failed),
        None => {
            session().retain(|h| h.id != id);
            Ok(())
        }
    }
}

/// The families a handwriting's fonts carry, each once: "Name", "Name Thin", "Name Marker".
fn families(hw: &Handwriting) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for weight in [Weight::Regular, Weight::Bold, Weight::Thin, Weight::Marker] {
        let family = family_name(hw, weight);
        if !out.contains(&family) {
            out.push(family);
        }
    }
    out
}

/// The font families of every handwriting that can be read.
pub(super) fn all_families() -> Vec<String> {
    all().map(|kept| kept.iter().flat_map(families).collect()).unwrap_or_default()
}

fn remove_fonts(hw: &Handwriting) {
    for family in families(hw) {
        // Not installed (nothing was written yet, or the font folder was emptied by hand) is fine.
        let _ = FontDb::global().remove_user_font(&family);
    }
}

/// The four font files of `hw`, named; none when nothing is written yet, so there is no font to build.
fn build_fonts(hw: &Handwriting) -> Result<Vec<(String, Vec<u8>)>, CmdError> {
    let mut built = Vec::new();
    for weight in Weight::ALL {
        match build_font(hw, weight) {
            Ok(bytes) => built.push((file_name(hw, weight), bytes)),
            Err(FontError::Empty) => return Ok(Vec::new()),
            Err(e) => return Err(failed(e)),
        }
    }
    Ok(built)
}

fn install_fonts(fonts: &[(String, Vec<u8>)]) -> Result<(), CmdError> {
    for (file, bytes) in fonts {
        FontDb::global().install_font(file, bytes).map_err(failed)?;
    }
    Ok(())
}

/// The first of `hw`'s font families that a font other than `own` already has: a handwriting only
/// ever replaces and removes fonts under names that were free when it took them.
fn family_taken(hw: &Handwriting, own: &[String]) -> Option<String> {
    let taken = FontDb::global().families();
    families(hw).into_iter().find(|f| !own.iter().any(|o| o.eq_ignore_ascii_case(f)) && taken.iter().any(|t| t.eq_ignore_ascii_case(f)))
}

/// A file-safe identifier from the name, different from the ones taken: "My Hand" gives `my-hand`, then `my-hand-2`.
fn new_id(name: &str, taken: &[Handwriting]) -> String {
    let mut slug = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug: String = slug.trim_matches('-').chars().take(40).collect();
    let slug = if slug.is_empty() { "handwriting".to_string() } else { slug };
    let free = |id: &str| !taken.iter().any(|h| h.id == id);
    if free(&slug) {
        return slug;
    }
    (2..).map(|n| format!("{slug}-{n}")).find(|id| free(id)).unwrap_or(slug)
}

fn summary(hw: &Handwriting) -> Value {
    let db = FontDb::global();
    let installed: Vec<String> =
        families(hw).into_iter().filter(|family| db.user_fonts().iter().any(|f| f.families().iter().any(|x| x == family))).collect();
    json!({"id": hw.id, "name": hw.name, "written": hw.written(), "of": charset().count(), "families": installed})
}

fn open(s: &mut Session, _: &Value) -> CmdResult {
    s.push_ui_request(json!({"open": "handwriting"}));
    Ok(json!({"pending": true}))
}

fn list(_: &mut Session, _: &Value) -> CmdResult {
    Ok(json!({
        "handwritings": all()?.iter().map(summary).collect::<Vec<_>>(),
        "max": MAX_HANDWRITINGS,
        "damaged": damaged(),
        "folder": folder().map(|p| p.to_string_lossy().to_string()),
    }))
}

fn required_id(v: &Value) -> Result<&str, CmdError> {
    p::str(v, "id").map(str::trim).filter(|id| !id.is_empty()).ok_or_else(|| CmdError::Params("id is required".into()))
}

fn get(_: &mut Session, v: &Value) -> CmdResult {
    let id = required_id(v)?;
    let hw = find(id)?.ok_or_else(|| CmdError::Failed(format!("there is no handwriting {id:?}")))?;
    Ok(json!({"handwriting": hw}))
}

/// The name tidied and checked: one to 24 characters, since that much of it becomes the font family.
fn checked_name(name: &str) -> Result<String, CmdError> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err(CmdError::Params("the handwriting needs a name".into()));
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(CmdError::Params(format!("keep the handwriting's name to {MAX_NAME_CHARS} characters")));
    }
    Ok(name)
}

/// Puts things back after `hw`'s fonts could not be installed: its part-installed fonts go, and
/// the handwriting it replaced (if any) returns with its fonts.
fn undo_store(hw: &Handwriting, before: Option<&Handwriting>) {
    remove_fonts(hw);
    match before {
        Some(before) => {
            let _ = keep(before);
            if let Ok(fonts) = build_fonts(before) {
                let _ = install_fonts(&fonts);
            }
        }
        None => {
            let _ = forget(&hw.id);
        }
    }
}

/// Keeps `hw` and puts its fonts in place of the ones it had before (under its old name, if it was renamed).
fn store(s: &mut Session, mut hw: Handwriting) -> CmdResult {
    check_stores()?;
    let kept = all()?;
    hw.name = checked_name(&hw.name)?;
    if hw.id.trim().is_empty() {
        hw.id = new_id(&hw.name, &kept);
    }
    let before = kept.iter().find(|h| h.id == hw.id);
    // Two handwritings with one name would be one font family: the second would silently not install.
    if kept.iter().any(|h| h.id != hw.id && h.name.eq_ignore_ascii_case(&hw.name)) {
        return Err(CmdError::Failed(format!("You already have a handwriting called {}. Give this one another name.", hw.name)));
    }
    let own = before.map(families).unwrap_or_default();
    if let Some(family) = family_taken(&hw, &own) {
        return Err(CmdError::Failed(format!("There is already a font called {family}. Give your handwriting another name.")));
    }
    // Built before anything changes: strokes that cannot become fonts leave everything as it was.
    let fonts = build_fonts(&hw)?;
    keep(&hw)?;
    if let Some(before) = before {
        remove_fonts(before);
    }
    if let Err(e) = install_fonts(&fonts) {
        undo_store(&hw, before);
        return Err(e);
    }
    // Text already set in the handwriting takes the new shapes.
    s.relayout();
    s.status = if fonts.is_empty() { format!("Saved {}", hw.name) } else { format!("Saved {}: choose it in the font list", hw.name) };
    Ok(summary(&hw))
}

fn save(s: &mut Session, v: &Value) -> CmdResult {
    let raw = v.get("handwriting").ok_or_else(|| CmdError::Params("handwriting is required".into()))?;
    let mut raw = raw.clone();
    if let Some(map) = raw.as_object_mut() {
        map.entry("id").or_insert_with(|| json!(""));
        map.entry("glyphs").or_insert_with(|| json!({}));
    }
    let hw: Handwriting = serde_json::from_value(raw).map_err(|e| CmdError::Params(format!("handwriting: {e}")))?;
    store(s, hw)
}

fn remove(s: &mut Session, v: &Value) -> CmdResult {
    let id = required_id(v)?;
    check_stores()?;
    let hw = find(id)?.ok_or_else(|| CmdError::Failed(format!("there is no handwriting {id:?}")))?;
    remove_fonts(&hw);
    forget(id)?;
    s.relayout();
    s.status = format!("Removed {}", hw.name);
    Ok(json!({"removed": hw.id}))
}

fn add_sample(s: &mut Session, _: &Value) -> CmdResult {
    store(s, sample_handwriting())
}
