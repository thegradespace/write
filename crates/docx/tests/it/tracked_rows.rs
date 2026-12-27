//! Rows inserted or deleted with Track Changes, and table styles that give only some margins.
use super::fixtures::{docx, read_body, zip};
use craft_zip::{Archive, Limits};
use wordcraft_doc::{Block, Document, RevisionKind, table::Table};

fn table(d: &Document) -> &Table {
    d.body.iter().find_map(|b| if let Block::Table(t) = &**b { Some(t) } else { None }).expect("a table")
}

fn part(bytes: &[u8], name: &str) -> String {
    let mut z = Archive::open(bytes, Limits { max_entries: 1000, max_total_bytes: 1 << 28 }).unwrap();
    String::from_utf8(z.read(name, 1 << 27).unwrap().unwrap()).unwrap()
}

const ROWS: &str = r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid>
<w:tr><w:trPr><w:cantSplit/><w:del w:id="1" w:author="A &amp; B" w:date="2026-01-02T03:04:05Z"/></w:trPr><w:tc><w:p><w:del w:id="2" w:author="A &amp; B" w:date="2026-01-02T03:04:05Z"><w:r><w:delText>old</w:delText></w:r></w:del></w:p></w:tc></w:tr>
<w:tr><w:trPr><w:ins w:id="3" w:author="C" w:date="2026-01-02T03:04:06Z"/><w:trHeight w:val="400"/></w:trPr><w:tc><w:p><w:r><w:t>new</w:t></w:r></w:p></w:tc></w:tr>
<w:tr><w:trPr><w:tblHeader/><w:trPrChange w:id="4" w:author="D" w:date="2026-01-02T03:04:07Z"><w:trPr><w:cantSplit/></w:trPr></w:trPrChange></w:trPr><w:tc><w:p><w:r><w:t>kept</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>"#;

#[test]
fn inserted_and_deleted_rows_survive_two_saves() {
    let mut d = read_body(ROWS);
    for _ in 0..2 {
        let t = table(&d);
        let marks: Vec<_> = t
            .rows
            .iter()
            .map(|r| r.props.row_change.map(|c| (c.deleted, d.revisions[c.rev as usize].kind, d.revisions[c.rev as usize].author.clone())))
            .collect();
        assert_eq!(marks, [Some((true, RevisionKind::Delete, "A & B".to_string())), Some((false, RevisionKind::Insert, "C".to_string())), None]);
        assert!(t.rows[0].props.cant_split && t.rows[0].props.fmt_change.is_none());
        assert_eq!(t.rows[1].props.height, Some(20.0));
        assert!(t.rows[2].props.fmt_change.is_some(), "an ordinary formatting change stays one");
        let bytes = wordcraft_docx::write(&d).unwrap();
        let xml = part(&bytes, "word/document.xml");
        assert!(!xml.contains('\u{E000}'), "{xml}");
        assert!(xml.contains("<w:cantSplit/><w:del ") && xml.contains("A &amp; B"), "{xml}");
        assert_eq!(xml.matches("<w:trPrChange").count(), 1);
        d = wordcraft_docx::read(&bytes).unwrap();
        assert!(d.revisions.iter().all(|r| !r.author.contains('\u{E000}')));
    }
}

#[test]
fn other_formats_never_show_the_carrier() {
    let d = read_body(ROWS);
    let flat = String::from_utf8(wordcraft_docx::write_flat(&d).unwrap()).unwrap();
    assert!(!flat.contains('\u{E000}') && flat.contains("<w:del "));
    let back = wordcraft_docx::read_xml(flat.as_bytes()).unwrap();
    assert!(table(&back).rows[0].props.row_change.is_some_and(|c| c.deleted));
    assert!(!String::from_utf8_lossy(&wordcraft_docx::write_wordml2003(&d).unwrap()).contains('\u{E000}'));
}

#[test]
fn a_table_style_keeps_its_indent_and_inherits_the_margins_it_leaves_out() {
    let styles = r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:tblPr><w:tblCellMar><w:top w:w="20" w:type="dxa"/><w:left w:w="108" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style><w:style w:type="table" w:styleId="Defs"><w:name w:val="Defs"/><w:basedOn w:val="TableNormal"/><w:tblPr><w:tblInd w:w="624" w:type="dxa"/><w:tblCellMar><w:right w:w="0" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style></w:styles>"#;
    let body = r#"<w:tbl><w:tblPr><w:tblStyle w:val="Defs"/></w:tblPr><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl><w:p/>"#;
    let bytes = docx(body, &[("rIdS", "styles", "styles.xml")], &[("word/styles.xml", styles)]);
    let _ = zip;
    let mut d = wordcraft_docx::read(&bytes).unwrap();
    for _ in 0..2 {
        let p = d.styles.table_style("Defs").unwrap().parts;
        assert_eq!(p.indent, Some(31.2));
        assert_eq!(p.cell_margins, Some([1.0, 5.4, 0.0, 0.0]));
        d = wordcraft_docx::read(&wordcraft_docx::write(&d).unwrap()).unwrap();
    }
}
