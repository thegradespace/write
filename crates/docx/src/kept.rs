//! Gradespace Write: what the shared reader and writer drop, carried around them.
//!
//! - A tracked row (`w:trPr/w:ins`, `w:trPr/w:del`, ECMA-376 §17.13.5.12 and §17.13.5.16). The
//!   shared model has no place for it but keeps a row's tracked formatting change, so in the XML
//!   the reader gets, the mark is written as one whose author starts with [`INSERTED`] or
//!   [`DELETED`], and in the XML the writer makes it is turned back. A row that has both keeps the
//!   mark and drops the formatting change.
//! - The theme's format scheme (`a:fmtScheme`, ECMA-376 §20.1.4.1.14): the gradients, lines and
//!   shadows shapes take from the theme. The shared writer makes a plain one; the file's own is
//!   carried in the document ([`THEME_FORMATS`]) and put back.
//! - The sides a table style's `w:tblCellMar` leaves out. The shared reader takes them as 0; Word
//!   takes them from the style it is based on.

use std::borrow::Cow;
use std::io::{Cursor, Write as _};
use std::ops::Range;

use craft_zip::{Archive, Compression, Limits, Writer};

pub(crate) const INSERTED: &str = "\u{E000}gs-row-inserted:";
pub(crate) const DELETED: &str = "\u{E000}gs-row-deleted:";

/// Most bytes one part, and a whole package, may expand to here; a bigger file is left as it is.
const MAX_PART: u64 = 512 * 1024 * 1024;
const MAX_TOTAL: u64 = 2 * 1024 * 1024 * 1024;

/// The parts tables can be in.
fn holds_tables(name: &str) -> bool {
    let Some(name) = name.strip_prefix("word/").and_then(|n| n.strip_suffix(".xml")) else { return false };
    ["document", "header", "footer", "footnotes", "endnotes", "comments"].iter().any(|p| name.starts_with(p))
}

/// The next `<name …>…</name>` (or `<name/>`) at or after `from`: the whole element, and whether
/// it is empty.
fn element(xml: &str, name: &str, from: usize) -> Option<(Range<usize>, bool)> {
    let mut at = from;
    loop {
        let start = at + xml.get(at..)?.find('<')?;
        let rest = xml.get(start + 1..)?;
        at = start + 1;
        let Some(after) = rest.strip_prefix(name) else { continue };
        if !after.starts_with([' ', '\t', '\r', '\n', '/', '>']) {
            continue;
        }
        let open = start + rest.find('>')? + 2;
        if xml.get(..open)?.ends_with("/>") {
            return Some((start..open, true));
        }
        let close = format!("</{name}>");
        return Some((start..open + xml.get(open..)?.find(&close)? + close.len(), false));
    }
}

/// Rewrites each `w:trPr` of `xml` with `edit`; `None` when nothing changed.
fn edit_rows(xml: &str, edit: impl Fn(&str) -> Option<String>) -> Option<String> {
    let mut out = String::new();
    let (mut at, mut copied) = (0, 0);
    // The first `</w:trPr>` ends a formatting change's inner `w:trPr`, not the row's own.
    while let Some((mut range, empty)) = element(xml, "w:trPr", at) {
        if !empty && xml.get(range.clone())?.contains("<w:trPrChange") {
            let change = range.start + xml.get(range.clone())?.find("<w:trPrChange")?;
            let end = change + xml.get(change..)?.find("</w:trPrChange>")? + "</w:trPrChange>".len();
            range.end = end + xml.get(end..)?.find("</w:trPr>")? + "</w:trPr>".len();
        }
        if let Some(new) = (!empty).then(|| xml.get(range.clone()).and_then(&edit)).flatten() {
            out.push_str(xml.get(copied..range.start)?);
            out.push_str(&new);
            copied = range.end;
        }
        at = range.end;
    }
    if copied == 0 {
        return None;
    }
    out.push_str(xml.get(copied..)?);
    Some(out)
}

/// The start tag of `element` as another tag, its author after `prefix` (or with it taken off).
fn attributes(element: &str, edit_author: impl Fn(&str) -> Option<String>) -> Option<String> {
    let tag = element.get(..element.find('>')?)?.trim_end_matches('/');
    let attrs = tag.get(tag.find(char::is_whitespace)?..)?.trim();
    let key = "w:author=\"";
    let Some(start) = attrs.find(key).map(|i| i + key.len()) else {
        return edit_author("").map(|a| format!("{attrs} w:author=\"{a}\""));
    };
    let end = start + attrs.get(start..)?.find('"')?;
    Some(format!("{}{}{}", attrs.get(..start)?, edit_author(attrs.get(start..end)?)?, attrs.get(end..)?))
}

/// The tracked rows of a part, as the shared reader can keep them.
fn hide_rows(xml: &str) -> Option<String> {
    edit_rows(xml, |row| {
        let end = row.find("<w:trPrChange").unwrap_or(row.len());
        let own = row.get(..end)?;
        let (mark, prefix) = match (element(own, "w:del", 0), element(own, "w:ins", 0)) {
            (Some(d), _) => (d.0, DELETED),
            (None, Some(i)) => (i.0, INSERTED),
            (None, None) => return None,
        };
        let attrs = attributes(own.get(mark.clone())?, |a| Some(format!("{prefix}{a}")))?;
        let rest = if end == row.len() { row.get(mark.end..)?.strip_suffix("</w:trPr>")? } else { own.get(mark.end..)? };
        // An inserted row that was deleted again keeps the deletion alone.
        let rest = element(rest, "w:ins", 0).map_or(Cow::Borrowed(rest), |(r, _)| Cow::Owned(format!("{}{}", &rest[..r.start], &rest[r.end..])));
        let before = own.get(..mark.start)?;
        let before =
            element(before, "w:ins", 0).map_or(Cow::Borrowed(before), |(r, _)| Cow::Owned(format!("{}{}", &before[..r.start], &before[r.end..])));
        Some(format!("{before}{rest}<w:trPrChange {attrs}><w:trPr/></w:trPrChange></w:trPr>"))
    })
}

/// The tracked rows the shared writer wrote, as Word reads them.
fn show_rows(xml: &str) -> Option<String> {
    edit_rows(xml, |row| {
        let start = row.find("<w:trPrChange")?;
        let change = row.get(start..)?;
        let (tag, prefix) = if change.contains(DELETED) { ("w:del", DELETED) } else { ("w:ins", INSERTED) };
        let attrs = attributes(change, |a| a.strip_prefix(prefix).map(str::to_string))?;
        Some(format!("{}<{tag} {attrs}/></w:trPr>", row.get(..start)?))
    })
}

/// Applies `edit` to the table-holding parts of a package; `None` when nothing changed or the
/// package can't be rebuilt whole.
fn edit_package(bytes: &[u8], wanted: impl Fn(&str) -> bool, edit: impl Fn(&str) -> Option<String>) -> Option<Vec<u8>> {
    let mut zip = Archive::open(bytes, Limits { max_entries: 100_000, max_total_bytes: MAX_TOTAL }).ok()?;
    if zip.has_duplicate_names() {
        return None;
    }
    let names: Vec<String> = zip.names().map(|n| n.into_owned()).collect();
    let mut edited = std::collections::HashMap::new();
    for n in names.iter().filter(|n| holds_tables(n)) {
        let Some(part) = zip.read(n, MAX_PART).ok()? else { continue };
        if let Ok(xml) = std::str::from_utf8(&part)
            && wanted(xml)
            && let Some(new) = edit(xml)
        {
            edited.insert(n.clone(), new);
        }
    }
    if edited.is_empty() {
        return None;
    }
    let mut out = Writer::new();
    for n in names.iter().filter(|n| !n.ends_with('/')) {
        match edited.get(n) {
            Some(xml) => out.add(n, xml.as_bytes(), Compression::Deflated).ok()?,
            None => {
                let stored = zip.is_stored(n) == Some(true);
                let data = zip.read(n, MAX_PART).ok()??;
                out.add(n, &data, if stored { Compression::Stored } else { Compression::Deflated }).ok()?;
            }
        }
    }
    out.finish().ok()
}

/// Whether a part may hold a tracked row, told from its text alone.
fn may_have_rows(xml: &str) -> bool {
    xml.contains("<w:trPr") && (xml.contains("<w:del ") || xml.contains("<w:ins "))
}

/// A package (or a Flat OPC file) for the shared reader.
pub(crate) fn before_reading(bytes: &[u8]) -> Cow<'_, [u8]> {
    if bytes.starts_with(b"PK") {
        return edit_package(bytes, may_have_rows, hide_rows).map_or(Cow::Borrowed(bytes), Cow::Owned);
    }
    match std::str::from_utf8(bytes) {
        Ok(xml) if may_have_rows(xml) => hide_rows(xml).map_or(Cow::Borrowed(bytes), |x| Cow::Owned(x.into_bytes())),
        _ => Cow::Borrowed(bytes),
    }
}

/// What the shared writer made, finished. `Err` names the reason a tracked row couldn't be put back.
pub(crate) fn after_writing(bytes: Vec<u8>) -> Result<Vec<u8>, &'static str> {
    let marked = |xml: &str| xml.contains(DELETED) || xml.contains(INSERTED);
    if bytes.starts_with(b"PK") {
        return edit_package(&bytes, marked, show_rows).ok_or("the tracked table rows could not be written");
    }
    let xml = String::from_utf8(bytes).map_err(|_| "the file is not text")?;
    Ok(show_rows(&xml).unwrap_or(xml).into_bytes())
}

/// The [`wordcraft_doc::Document::passthrough`] name of the theme's format scheme as read. Names
/// starting `wordcraft:` are bookkeeping, never a part of the file.
pub(crate) const THEME_FORMATS: &str = "wordcraft:gradespace.theme.formats";
/// The longest format scheme carried; Office's own are about 5 KB.
const MAX_FORMATS: usize = 256 * 1024;
const FORMATS: &str = "a:fmtScheme";

/// Whether `formats` can stand in a theme the shared writer made, where `a` is the only prefix
/// declared and no picture is related.
fn stands_alone(formats: &str) -> bool {
    if formats.len() > MAX_FORMATS || formats.contains("<!") || formats.contains("<?") {
        return false;
    }
    formats.split('<').skip(1).all(|tag| {
        let Some(tag) = tag.split('>').next() else { return false };
        let tag = tag.strip_prefix('/').unwrap_or(tag);
        // Every second piece between quotes is a value; the others hold the names.
        tag.starts_with("a:")
            && !tag.contains('\'')
            && tag.split('"').step_by(2).all(|names| names.split_whitespace().all(|name| name.starts_with("a:") || !name.contains(':')))
    })
}

/// The format scheme of a file's theme, when it can be carried.
pub(crate) fn theme_formats(bytes: &[u8]) -> Option<Vec<u8>> {
    let theme = if bytes.starts_with(b"PK") {
        let mut zip = Archive::open(bytes, Limits { max_entries: 100_000, max_total_bytes: MAX_PART }).ok()?;
        let name = zip.names().find(|n| n.starts_with("word/theme/theme") && n.ends_with(".xml"))?.into_owned();
        Cow::Owned(zip.read(&name, 4 * 1024 * 1024).ok()??)
    } else {
        Cow::Borrowed(bytes)
    };
    let xml = std::str::from_utf8(&theme).ok()?;
    if !xml.contains("xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"") {
        return None;
    }
    let formats = xml.get(element(xml, FORMATS, 0)?.0)?;
    stands_alone(formats).then(|| formats.as_bytes().to_vec())
}

/// `xml` with `formats` in place of its theme's format scheme; `None` when it has none or the same.
fn with_formats(xml: &str, formats: &str) -> Option<String> {
    let (range, _) = element(xml, FORMATS, 0)?;
    let changed = xml.get(range.clone())? != formats;
    changed.then(|| format!("{}{formats}{}", &xml[..range.start], &xml[range.end..]))
}

/// Puts the carried format scheme in a file the shared writer made. The file comes back as it was
/// when that can't be done: a plain theme is a smaller loss than a failed save.
pub(crate) fn put_theme_formats(bytes: Vec<u8>, formats: &[u8]) -> Vec<u8> {
    let Ok(formats) = std::str::from_utf8(formats) else { return bytes };
    if !bytes.starts_with(b"PK") {
        return match String::from_utf8(bytes) {
            Ok(xml) => with_formats(&xml, formats).unwrap_or(xml).into_bytes(),
            Err(e) => e.into_bytes(),
        };
    }
    replace_theme(&bytes, formats).unwrap_or(bytes)
}

/// The package with its theme part rewritten and every other part copied as it is, still packed.
fn replace_theme(bytes: &[u8], formats: &str) -> Option<Vec<u8>> {
    const THEME: &str = "word/theme/theme1.xml";
    let theme = Archive::open(bytes, Limits { max_entries: 100_000, max_total_bytes: MAX_PART }).ok()?.read(THEME, MAX_PART).ok()??;
    let theme = with_formats(std::str::from_utf8(&theme).ok()?, formats)?;
    let mut from = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::with_capacity(bytes.len() + theme.len())));
    for i in 0..from.len() {
        let part = from.by_index_raw(i).ok()?;
        if part.name() == THEME {
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .last_modified_time(part.last_modified().unwrap_or_default());
            drop(part);
            out.start_file(THEME, options).ok()?;
            out.write_all(theme.as_bytes()).ok()?;
        } else {
            out.raw_copy_file(part).ok()?;
        }
    }
    out.finish().ok().map(Cursor::into_inner)
}

/// The table styles whose `w:tblCellMar` leaves sides out: the style's id and which of the top,
/// left, bottom and right it gives.
pub(crate) fn partial_style_margins(bytes: &[u8]) -> Vec<(String, [bool; 4])> {
    let styles = || -> Option<Vec<u8>> {
        Archive::open(bytes, Limits { max_entries: 100_000, max_total_bytes: MAX_PART }).ok()?.read("word/styles.xml", MAX_PART).ok()?
    };
    let Some(styles) = styles() else { return Vec::new() };
    let Ok(xml) = std::str::from_utf8(&styles) else { return Vec::new() };
    let mut out = Vec::new();
    let mut at = 0;
    while let Some((range, _)) = element(xml, "w:style", at) {
        at = range.end;
        let Some(style) = xml.get(range) else { break };
        // The style's own properties, not those of its conditional formats.
        let own = style.split("<w:tblStylePr").next().unwrap_or(style);
        let Some(tag) = own.split('>').next().filter(|t| t.contains("w:type=\"table\"")) else { continue };
        let Some(id) = tag.split("w:styleId=\"").nth(1).and_then(|t| t.split('"').next()) else { continue };
        let Some(margins) = element(own, "w:tblCellMar", 0).and_then(|(r, _)| own.get(r)) else { continue };
        let has = |names: &[&str]| names.iter().any(|n| element(margins, n, 0).is_some());
        let sides = [has(&["w:top"]), has(&["w:left", "w:start"]), has(&["w:bottom"]), has(&["w:right", "w:end"])];
        if sides.contains(&false) {
            out.push((id.to_string(), sides));
        }
    }
    out
}

/// Fills the sides [`partial_style_margins`] found missing from the style each is based on, or
/// Word's own margins at the end of the chain.
pub(crate) fn complete_style_margins(doc: &mut wordcraft_doc::Document, partial: &[(String, [bool; 4])]) {
    const WORD: [f32; 4] = [0.0, 5.4, 0.0, 5.4];
    let mut left: Vec<&(String, [bool; 4])> = partial.iter().collect();
    // A style is filled once the ones it is based on are; a loop of styles is left as it is.
    while !left.is_empty() {
        let before = left.len();
        let waiting: Vec<&str> = left.iter().map(|(id, _)| id.as_str()).collect();
        let mut later = Vec::new();
        for item in std::mem::take(&mut left) {
            let base = doc.styles.styles.iter().find(|s| s.id == item.0).and_then(|s| s.based_on.clone());
            let waits = base.as_deref().is_some_and(|b| doc.styles.chain(b).iter().any(|s| waiting.contains(&s.id.as_str())));
            if waits {
                later.push(item);
                continue;
            }
            let from = base.as_deref().and_then(|b| doc.styles.table_style(b)).and_then(|s| s.parts.cell_margins).unwrap_or(WORD);
            let styles = std::sync::Arc::make_mut(&mut doc.styles);
            let Some(margins) =
                styles.styles.iter_mut().find(|s| s.id == item.0).and_then(|s| s.table.as_mut()).and_then(|t| t.cell_margins.as_mut())
            else {
                continue;
            };
            for ((side, given), base) in margins.iter_mut().zip(item.1).zip(from) {
                if !given {
                    *side = base;
                }
            }
        }
        if later.len() == before {
            break;
        }
        left = later;
    }
}
