//! Track 4E `.docx` parity: zero-width markers in rewritten table cells,
//! per-run table cell range replacement, and hyperlinks set and removed.

mod common;

use std::io::{Cursor, Read};

use common::*;
use pill_office::{
    apply_operations, apply_patches, blank_docx, inspect_capabilities, inspect_document,
    inspect_document_with_options, inspect_docx, target_hash, InspectOptions, LinkSpan,
    OfficePatch, OperationBatch, PackageLimits, PatchError, RefusalCode, Target,
};
use serde_json::json;

const DOC: &str = "word/document.xml";
const RELS: &str = "word/_rels/document.xml.rels";
const STYLES: &str = "word/styles.xml";
const HYPERLINK_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";

fn ops(v: serde_json::Value) -> Vec<OfficePatch> {
    serde_json::from_value(v).unwrap()
}

fn parts_of(bytes: &[u8]) -> Parts {
    let mut a = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..a.len())
        .map(|i| {
            let mut f = a.by_index(i).unwrap();
            let mut v = Vec::new();
            f.read_to_end(&mut v).unwrap();
            (f.name().unwrap().to_string(), v)
        })
        .collect()
}

/// A blank document whose body is `body` (then its section properties).
fn doc_with(body: &str) -> Vec<u8> {
    zip_of(&edit(parts_of(&blank_docx()), DOC, |s| {
        s.replace("<w:body><w:p/>", &format!("<w:body>{body}"))
    }))
}

/// A one-row table whose cells are `cells` (each the inside of a `w:tc`),
/// followed by the paragraph a table needs after it.
fn table(cells: &[&str]) -> String {
    let tcs: String = cells.iter().map(|c| format!("<w:tc>{c}</w:tc>")).collect();
    format!("<w:tbl><w:tblPr/><w:tblGrid/><w:tr>{tcs}</w:tr></w:tbl><w:p/>")
}

fn refusal(err: PatchError) -> (&'static str, String) {
    match err {
        PatchError::Unsupported { reason, .. } => ("unsupported", reason),
        PatchError::PreconditionFailed { reason, .. } => ("precondition", reason),
        PatchError::InvalidPatch { reason, .. } => ("invalid", reason),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// Every cell of the table at block `block`, as the editor reads them.
fn cells(bytes: &[u8], block: usize) -> Vec<Vec<String>> {
    inspect_document_with_options(
        bytes,
        &PackageLimits::default(),
        InspectOptions { full_tables: true },
    )
    .unwrap()
    .document
    .expect("a document")
    .tables
    .into_iter()
    .find(|t| t.block_index == block)
    .and_then(|t| t.cells)
    .expect("full cells")
}

/// The zero-width markers (`w:bookmarkStart` …) in `xml`, in order.
fn markers(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(at) = rest.find('<') {
        rest = &rest[at..];
        let end = rest.find('>').unwrap() + 1;
        let tag = &rest[..end];
        let name = tag[1..]
            .split(|c: char| c.is_whitespace() || c == '/' || c == '>')
            .next()
            .unwrap();
        if [
            "w:bookmarkStart",
            "w:bookmarkEnd",
            "w:commentRangeStart",
            "w:commentRangeEnd",
            "w:permStart",
            "w:permEnd",
            "w:proofErr",
        ]
        .contains(&name)
        {
            out.push(tag.to_string());
        }
        rest = &rest[end..];
    }
    out
}

/// The inside of the first `w:tbl`.
fn table_xml(bytes: &[u8]) -> String {
    let doc = entry_text(bytes, DOC);
    let a = doc.find("<w:tbl>").unwrap();
    let b = doc.find("</w:tbl>").unwrap();
    doc[a..b].to_string()
}

// -- 1. markers in table cells ---------------------------------------------

const GOBACK: &str = r#"<w:bookmarkStart w:id="0" w:name="_GoBack"/><w:bookmarkEnd w:id="0"/>"#;

#[test]
fn a_goback_bookmark_in_a_cell_no_longer_refuses_the_batch() {
    let cell = format!(
        r#"<w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr><w:p w14:paraId="0A0B0C0D" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml"><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:i/></w:rPr><w:t>Gulf</w:t></w:r>{GOBACK}</w:p>"#
    );
    let before = doc_with(&table(&[cell.as_str()]));
    let out = apply_patches(
        &before,
        &ops(json!([{ "op": "docx_set_table_cell_text", "block_index": 0, "row": 0, "col": 0, "expect_text": "Gulf", "new_text": "Levant" }])),
    )
    .unwrap();
    let t = table_xml(&out.bytes);
    assert!(
        t.contains(&format!(
            r#"<w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:i/></w:rPr><w:t>Levant</w:t></w:r>{GOBACK}</w:p>"#
        )),
        "{t}"
    );
    assert!(
        t.contains(r#"<w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr>"#),
        "{t}"
    );
    assert_eq!(cells(&out.bytes, 0)[0][0], "Levant");
}

#[test]
fn markers_at_every_level_survive_in_document_order() {
    // A bookmark around the text, a permission range and a proofing mark
    // inside the paragraphs, a bookmark around the paragraphs (cell level),
    // and a bookmark around the cell (row level).
    let cell = concat!(
        r#"<w:tcPr/><w:bookmarkStart w:id="3" w:name="cellwide"/>"#,
        r#"<w:p><w:bookmarkStart w:id="1" w:name="first"/><w:r><w:t>North</w:t></w:r><w:bookmarkEnd w:id="1"/><w:proofErr w:type="spellStart"/></w:p>"#,
        r#"<w:p><w:permStart w:id="7" w:edGrp="everyone"/><w:r><w:t>East</w:t></w:r><w:permEnd w:id="7"/></w:p>"#,
        r#"<w:p><w:r><w:t>West</w:t></w:r><w:commentRangeStart w:id="9"/><w:commentRangeEnd w:id="9"/></w:p>"#,
        r#"<w:bookmarkEnd w:id="3"/>"#,
    );
    let body = format!(
        r#"<w:tbl><w:tblPr/><w:tblGrid/><w:bookmarkStart w:id="5" w:name="tbl"/><w:tr><w:bookmarkStart w:id="4" w:name="row"/><w:tc>{cell}</w:tc><w:tc><w:p><w:r><w:t>B</w:t></w:r></w:p></w:tc><w:bookmarkEnd w:id="4"/></w:tr><w:bookmarkEnd w:id="5"/></w:tbl><w:p/>"#
    );
    let before = doc_with(&body);
    let original = markers(&table_xml(&before));
    assert_eq!(original.len(), 13);
    for new_text in [
        "One",
        "One\nTwo",
        "One\nTwo\nThree",
        "One\nTwo\nThree\nFour",
        "",
    ] {
        let out = apply_patches(
            &before,
            &ops(json!([{ "op": "docx_set_table_cell_text", "block_index": 0, "row": 0, "col": 0, "expect_text": "North\nEast\nWest", "new_text": new_text }])),
        )
        .unwrap_or_else(|e| panic!("{new_text:?}: {e:?}"));
        let t = table_xml(&out.bytes);
        assert_eq!(markers(&t), original, "{new_text:?}: {t}");
        assert_eq!(
            cells(&out.bytes, 0)[0],
            vec![new_text.to_string(), "B".to_string()]
        );
    }
    // One line: the bookmark around the first paragraph's text still
    // surrounds the new text; the rest follows it inside the paragraph.
    let out = apply_patches(
        &before,
        &ops(json!([{ "op": "docx_set_table_cell_text", "block_index": 0, "row": 0, "col": 0, "expect_text": "North\nEast\nWest", "new_text": "All" }])),
    )
    .unwrap();
    let t = table_xml(&out.bytes);
    assert!(
        t.contains(r#"<w:tcPr/><w:bookmarkStart w:id="3" w:name="cellwide"/><w:p><w:bookmarkStart w:id="1" w:name="first"/><w:r><w:t>All</w:t></w:r><w:bookmarkEnd w:id="1"/><w:proofErr w:type="spellStart"/><w:permStart w:id="7" w:edGrp="everyone"/><w:permEnd w:id="7"/><w:commentRangeStart w:id="9"/><w:commentRangeEnd w:id="9"/><w:bookmarkEnd w:id="3"/></w:p></w:tc>"#),
        "{t}"
    );
    // As many lines: each paragraph keeps its own markers, around its text
    // as before, and the cell-level ones stay outside the paragraphs.
    let out = apply_patches(
        &before,
        &ops(json!([{ "op": "docx_set_table_cell_text", "block_index": 0, "row": 0, "col": 0, "expect_text": "North\nEast\nWest", "new_text": "N\nE\nW" }])),
    )
    .unwrap();
    let t = table_xml(&out.bytes);
    assert!(
        t.contains(r#"<w:tcPr/><w:bookmarkStart w:id="3" w:name="cellwide"/><w:p><w:bookmarkStart w:id="1" w:name="first"/><w:r><w:t>N</w:t></w:r><w:bookmarkEnd w:id="1"/><w:proofErr w:type="spellStart"/></w:p><w:p><w:permStart w:id="7" w:edGrp="everyone"/><w:r><w:t>E</w:t></w:r><w:permEnd w:id="7"/></w:p><w:p><w:r><w:t>W</w:t></w:r><w:commentRangeStart w:id="9"/><w:commentRangeEnd w:id="9"/></w:p><w:bookmarkEnd w:id="3"/></w:tc>"#),
        "{t}"
    );
}

#[test]
fn cells_still_refuse_revisions_merges_controls_and_objects() {
    let cases = [
        // Tracked insertion.
        r#"<w:p><w:ins w:id="1" w:author="A"><w:r><w:t>x</w:t></w:r></w:ins></w:p>"#,
        // Tracked run formatting.
        r#"<w:p><w:r><w:rPr><w:b/><w:rPrChange w:id="2" w:author="A"><w:rPr/></w:rPrChange></w:rPr><w:t>x</w:t></w:r></w:p>"#,
        // Vertical merge continuation.
        r#"<w:tcPr><w:vMerge/></w:tcPr><w:p><w:r><w:t>x</w:t></w:r></w:p>"#,
        // A content control in the cell.
        r#"<w:sdt><w:sdtContent><w:p><w:r><w:t>x</w:t></w:r></w:p></w:sdtContent></w:sdt>"#,
        // A drawing.
        r#"<w:p><w:r><w:t>x</w:t></w:r><w:r><w:drawing/></w:r></w:p>"#,
        // A field.
        r#"<w:p><w:fldSimple w:instr="PAGE"><w:r><w:t>x</w:t></w:r></w:fldSimple></w:p>"#,
        // A comment reference (its run is not plain).
        r#"<w:p><w:commentRangeStart w:id="1"/><w:r><w:t>x</w:t></w:r><w:commentRangeEnd w:id="1"/><w:r><w:commentReference w:id="1"/></w:r></w:p>"#,
    ];
    for cell in cases {
        let err = apply_patches(
            &doc_with(&table(&[cell])),
            &ops(json!([{ "op": "docx_set_table_cell_text", "block_index": 0, "row": 0, "col": 0, "expect_text": "x", "new_text": "y" }])),
        )
        .unwrap_err();
        assert!(
            matches!(err, PatchError::Unsupported { .. }),
            "{cell}: {err:?}"
        );
    }
    // Rows wrapped in a content control.
    let wrapped = r#"<w:tbl><w:tblPr/><w:sdt><w:sdtContent><w:tr><w:tc><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc></w:tr></w:sdtContent></w:sdt></w:tbl><w:p/>"#;
    let err = apply_patches(
        &doc_with(wrapped),
        &ops(json!([{ "op": "docx_set_table_cell_text", "block_index": 0, "row": 0, "col": 0, "expect_text": "x", "new_text": "y" }])),
    )
    .unwrap_err();
    assert!(matches!(err, PatchError::Unsupported { .. }), "{err:?}");
}

// -- 2. per-run table cell range replacement -------------------------------

const MIXED: &str = r#"<w:p><w:pPr><w:jc w:val="right"/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t>Gulf:</w:t></w:r><w:r><w:t xml:space="preserve"> 120</w:t></w:r></w:p>"#;

#[test]
fn a_range_in_a_mixed_format_cell_keeps_the_bold_label() {
    let before = doc_with(&table(&[MIXED, "<w:p><w:r><w:t>Other</w:t></w:r></w:p>"]));
    let out = apply_patches(
        &before,
        &ops(json!([{ "op": "docx_replace_table_cell_text_range", "block_index": 0, "row": 0, "col": 0, "para_index": 0, "start": 6, "end": 9, "expect_text": "120", "new_text": "140" }])),
    )
    .unwrap();
    let t = table_xml(&out.bytes);
    assert!(
        t.contains(r#"<w:p><w:pPr><w:jc w:val="right"/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t>Gulf:</w:t></w:r><w:r><w:t xml:space="preserve"> 140</w:t></w:r></w:p>"#),
        "{t}"
    );
    assert!(t.contains("<w:t>Other</w:t>"), "{t}");
    assert_eq!(cells(&out.bytes, 0)[0], vec!["Gulf: 140", "Other"]);
    // Only the document changed.
    assert_eq!(out.modified_parts, vec![DOC.to_string()]);
    assert!(out.added_parts.is_empty());
    assert!(out.preservation.ok);
}

#[test]
fn a_range_in_a_multi_paragraph_cell_touches_one_paragraph() {
    let list = r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:rPr><w:i/></w:rPr><w:t xml:space="preserve">Oil </w:t></w:r><w:bookmarkStart w:id="2" w:name="mid"/><w:r><w:rPr><w:color w:val="C00000"/></w:rPr><w:t>up 4%</w:t></w:r><w:bookmarkEnd w:id="2"/></w:p>"#;
    let first = r#"<w:p><w:pPr><w:spacing w:after="0"/></w:pPr><w:r><w:t>Header</w:t></w:r></w:p>"#;
    let cell = format!("<w:tcPr/>{first}{list}");
    let before = doc_with(&table(&[cell.as_str()]));
    assert_eq!(cells(&before, 0)[0][0], "Header\nOil up 4%");
    // Across the marker: "Oil up" → "Gas down".
    let out = apply_patches(
        &before,
        &ops(json!([{ "op": "docx_replace_table_cell_text_range", "block_index": 0, "row": 0, "col": 0, "para_index": 1, "start": 0, "end": 6, "expect_text": "Oil up", "new_text": "Gas down" }])),
    )
    .unwrap();
    let t = table_xml(&out.bytes);
    assert!(t.contains(first), "{t}");
    assert!(
        t.contains(r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:rPr><w:i/></w:rPr><w:t>Gas down</w:t></w:r><w:bookmarkStart w:id="2" w:name="mid"/><w:r><w:rPr><w:color w:val="C00000"/></w:rPr><w:t xml:space="preserve"> 4%</w:t></w:r><w:bookmarkEnd w:id="2"/></w:p>"#),
        "{t}"
    );
    assert_eq!(cells(&out.bytes, 0)[0][0], "Header\nGas down 4%");
    // An insertion at the end of a run continues it.
    let out = apply_patches(
        &before,
        &ops(json!([{ "op": "docx_replace_table_cell_text_range", "block_index": 0, "row": 0, "col": 0, "para_index": 0, "start": 6, "end": 6, "expect_text": "", "new_text": " row" }])),
    )
    .unwrap();
    assert_eq!(cells(&out.bytes, 0)[0][0], "Header row\nOil up 4%");
    // A no-op changes nothing.
    let out = apply_patches(
        &before,
        &ops(json!([{ "op": "docx_replace_table_cell_text_range", "block_index": 0, "row": 0, "col": 0, "para_index": 0, "start": 2, "end": 2, "expect_text": "", "new_text": "" }])),
    )
    .unwrap();
    assert_eq!(entry_text(&out.bytes, DOC), entry_text(&before, DOC));
}

#[test]
fn a_cell_range_in_an_empty_cell_takes_the_mark_format() {
    let cell = r#"<w:p><w:pPr><w:rPr><w:b/></w:rPr></w:pPr></w:p>"#;
    let before = doc_with(&table(&[cell]));
    let out = apply_patches(
        &before,
        &ops(json!([{ "op": "docx_replace_table_cell_text_range", "block_index": 0, "row": 0, "col": 0, "para_index": 0, "start": 0, "end": 0, "expect_text": "", "new_text": "New" }])),
    )
    .unwrap();
    assert!(
        table_xml(&out.bytes).contains(r#"<w:r><w:rPr><w:b/></w:rPr><w:t>New</w:t></w:r></w:p>"#)
    );
}

#[test]
fn cell_ranges_check_hashes_and_refuse_what_they_cannot_keep() {
    let before = doc_with(&table(&[MIXED]));
    let hash = target_hash(
        &before,
        &Target::TableCell {
            block_index: 0,
            row: 0,
            col: 0,
        },
    )
    .unwrap();
    let op = |extra: serde_json::Value| {
        let mut o = json!({ "op": "docx_replace_table_cell_text_range", "block_index": 0, "row": 0, "col": 0, "para_index": 0, "start": 6, "end": 9, "expect_text": "120", "new_text": "140" });
        for (k, v) in extra.as_object().unwrap() {
            o[k] = v.clone();
        }
        ops(json!([o]))
    };
    // The cell's hash, fresh and stale.
    assert!(apply_patches(&before, &op(json!({ "expected_hash": hash }))).is_ok());
    let (kind, why) = refusal(
        apply_patches(&before, &op(json!({ "expected_hash": "0".repeat(64) }))).unwrap_err(),
    );
    assert_eq!(kind, "precondition");
    assert!(why.starts_with("stale target:"), "{why}");
    // Wrong text, a missing paragraph, a missing cell, a paragraph block.
    let (kind, why) =
        refusal(apply_patches(&before, &op(json!({ "expect_text": "130" }))).unwrap_err());
    assert_eq!(kind, "precondition");
    assert!(why.contains("cell 0/0 paragraph 0 reads \"120\""), "{why}");
    let (kind, _) = refusal(apply_patches(&before, &op(json!({ "para_index": 1 }))).unwrap_err());
    assert_eq!(kind, "precondition");
    let (kind, _) = refusal(apply_patches(&before, &op(json!({ "col": 3 }))).unwrap_err());
    assert_eq!(kind, "precondition");
    let (kind, _) = refusal(apply_patches(&before, &op(json!({ "block_index": 1 }))).unwrap_err());
    assert_eq!(kind, "precondition");
    let (kind, _) =
        refusal(apply_patches(&before, &op(json!({ "start": 9, "end": 6 }))).unwrap_err());
    assert_eq!(kind, "invalid");
    let (kind, _) = refusal(apply_patches(&before, &op(json!({ "end": 99 }))).unwrap_err());
    assert_eq!(kind, "precondition");
    // Cells it may not touch.
    for cell in [
        r#"<w:tcPr><w:vMerge w:val="continue"/></w:tcPr><w:p><w:r><w:t>Gulf: 120</w:t></w:r></w:p>"#,
        r#"<w:sdt><w:sdtContent><w:p><w:r><w:t>Gulf: 120</w:t></w:r></w:p></w:sdtContent></w:sdt>"#,
    ] {
        let (kind, why) =
            refusal(apply_patches(&doc_with(&table(&[cell])), &op(json!({}))).unwrap_err());
        assert_eq!(kind, "unsupported", "{cell}: {why}");
    }
    // A tracked change beside the range stays; one inside it refuses.
    let ins = r#"<w:ins w:id="1" w:author="A"><w:r><w:t>!</w:t></w:r></w:ins>"#;
    let b = doc_with(&table(&[&format!(
        "<w:p><w:r><w:t>Gulf: 120</w:t></w:r>{ins}</w:p>"
    )]));
    let out = apply_patches(&b, &op(json!({}))).unwrap();
    assert!(table_xml(&out.bytes).contains(&format!("<w:t>Gulf: 140</w:t></w:r>{ins}")));
    let over = op(json!({ "end": 10, "expect_text": "120!" }));
    let (kind, why) = refusal(apply_patches(&b, &over).unwrap_err());
    assert_eq!(kind, "unsupported");
    assert!(why.contains("w:ins"), "{why}");
    // A non-plain run outside the range stays; inside it, it refuses.
    let drawing = r#"<w:p><w:r><w:t xml:space="preserve">Gulf: 120 </w:t></w:r><w:r><w:drawing/></w:r><w:r><w:t>!</w:t></w:r></w:p>"#;
    let b = doc_with(&table(&[drawing]));
    let out = apply_patches(&b, &op(json!({}))).unwrap();
    assert!(table_xml(&out.bytes).contains("<w:r><w:drawing/></w:r>"));
    let (kind, why) = refusal(
        apply_patches(
            &b,
            &op(json!({ "start": 6, "end": 11, "expect_text": "120 !" })),
        )
        .unwrap_err(),
    );
    assert_eq!(kind, "unsupported", "{why}");
    assert!(why.contains("w:r"), "{why}");
    // A field's result in a cell paragraph refuses.
    let field = r#"<w:p><w:r><w:t xml:space="preserve">Page </w:t></w:r><w:fldSimple w:instr="PAGE"><w:r><w:t>3</w:t></w:r></w:fldSimple></w:p>"#;
    let (kind, _) = refusal(
        apply_patches(
            &doc_with(&table(&[field])),
            &op(json!({ "start": 5, "end": 6, "expect_text": "3", "new_text": "4" })),
        )
        .unwrap_err(),
    );
    assert_eq!(kind, "unsupported");
}

#[test]
fn cell_ranges_run_through_the_engine_with_outcomes() {
    let before = doc_with(&table(&[MIXED]));
    let inspection = inspect_document(&before).unwrap();
    let batch: OperationBatch = serde_json::from_value(json!({
        "base_hash": inspection.base_hash,
        "ops": [{ "op": "docx_replace_table_cell_text_range", "block_index": 0, "row": 0, "col": 0, "para_index": 0, "start": 0, "end": 4, "expect_text": "Gulf", "new_text": "Gulf region" }]
    }))
    .unwrap();
    let out = apply_operations(&before, &batch).unwrap();
    assert_eq!(out.modified_parts, vec![DOC.to_string()]);
    assert!(!out.changes.changes.is_empty());
    assert_eq!(cells(&out.bytes, 0)[0][0], "Gulf region: 120");
    let refused = apply_operations(
        &before,
        &serde_json::from_value(json!({ "ops": [{ "op": "docx_replace_table_cell_text_range", "block_index": 0, "row": 0, "col": 0, "para_index": 0, "start": 0, "end": 4, "expect_text": "Gulp", "new_text": "x" }] })).unwrap(),
    )
    .unwrap_err();
    assert_eq!(refused.code, RefusalCode::PreconditionFailed);
    assert_eq!(refused.op_index, Some(0));
}

// -- 3. hyperlinks -----------------------------------------------------------

/// "Revenue grew 12%." = bold "Revenue grew " + proofing mark + "12%."
const PARA: &str = r#"<w:p><w:pPr><w:jc w:val="both"/></w:pPr><w:bookmarkStart w:id="0" w:name="intro"/><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">Revenue grew </w:t></w:r><w:proofErr w:type="spellStart"/><w:r><w:t>12%.</w:t></w:r><w:bookmarkEnd w:id="0"/></w:p>"#;

fn set_link(
    bytes: &[u8],
    start: usize,
    end: usize,
    expect: &str,
    url: &str,
) -> Result<Vec<u8>, PatchError> {
    apply_patches(
        bytes,
        &ops(json!([{ "op": "docx_set_hyperlink", "block_index": 0, "start": start, "end": end, "expect_text": expect, "url": url }])),
    )
    .map(|r| r.bytes)
}

fn remove_link(bytes: &[u8], start: usize, end: usize) -> Result<Vec<u8>, PatchError> {
    apply_patches(
        bytes,
        &ops(json!([{ "op": "docx_remove_hyperlink", "block_index": 0, "start": start, "end": end }])),
    )
    .map(|r| r.bytes)
}

fn links(bytes: &[u8], block: usize) -> Vec<LinkSpan> {
    inspect_docx(bytes).unwrap().blocks[block]
        .format
        .as_ref()
        .map(|f| f.links.clone())
        .unwrap_or_default()
}

fn hyperlink_rels(bytes: &[u8]) -> Vec<String> {
    let rels = entry_text(bytes, RELS);
    rels.split("<Relationship ")
        .skip(1)
        .filter(|r| r.contains(HYPERLINK_TYPE))
        .map(|r| format!("<Relationship {}", r.split("/>").next().unwrap()))
        .collect()
}

#[test]
fn a_link_across_runs_keeps_formatting_and_markers() {
    let before = doc_with(PARA);
    let text = inspect_docx(&before).unwrap().blocks[0].text.clone();
    let res = apply_patches(
        &before,
        &ops(json!([{ "op": "docx_set_hyperlink", "block_index": 0, "start": 8, "end": 15, "expect_text": "grew 12", "url": "https://pill.dev/q3?a=1&b=2" }])),
    )
    .unwrap();
    let out = res.bytes;
    let doc = entry_text(&out, DOC);
    let rid = {
        let rels = hyperlink_rels(&out);
        assert_eq!(rels.len(), 1, "{rels:?}");
        assert!(
            rels[0].contains(r#"Target="https://pill.dev/q3?a=1&amp;b=2""#),
            "{rels:?}"
        );
        assert!(rels[0].contains(r#"TargetMode="External""#), "{rels:?}");
        rels[0]
            .split("Id=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
            .to_string()
    };
    assert!(
        doc.contains(&format!(
            r#"<w:bookmarkStart w:id="0" w:name="intro"/><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">Revenue </w:t></w:r><w:hyperlink r:id="{rid}" w:history="1"><w:r><w:rPr><w:rStyle w:val="Hyperlink"/><w:b/></w:rPr><w:t xml:space="preserve">grew </w:t></w:r><w:proofErr w:type="spellStart"/><w:r><w:rPr><w:rStyle w:val="Hyperlink"/></w:rPr><w:t>12</w:t></w:r></w:hyperlink><w:r><w:t>%.</w:t></w:r><w:bookmarkEnd w:id="0"/>"#
        )),
        "{doc}"
    );
    // The text reads the same; the link reads back with its address.
    assert_eq!(inspect_docx(&out).unwrap().blocks[0].text, text);
    assert_eq!(
        links(&out, 0),
        vec![LinkSpan {
            start: 8,
            end: 15,
            url: Some("https://pill.dev/q3?a=1&b=2".into()),
            anchor: None
        }]
    );
    // Word's link style was added to the styles.
    let styles = entry_text(&out, STYLES);
    assert!(
        styles.contains(
            r#"<w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/>"#
        ),
        "{styles}"
    );
    let mut modified = res.modified_parts.clone();
    modified.sort();
    assert_eq!(
        modified,
        vec![RELS.to_string(), DOC.to_string(), STYLES.to_string()]
    );
    assert!(res.preservation.ok);

    // Removing it (by the caret) gives back the runs, less the link style,
    // and drops the relationship.
    let back = remove_link(&out, 10, 10).unwrap();
    let doc = entry_text(&back, DOC);
    assert!(
        doc.contains(r#"<w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">Revenue </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">grew </w:t></w:r><w:proofErr w:type="spellStart"/><w:r><w:t>12</w:t></w:r><w:r><w:t>%.</w:t></w:r>"#),
        "{doc}"
    );
    assert!(!doc.contains("hyperlink"), "{doc}");
    assert!(hyperlink_rels(&back).is_empty());
    assert!(links(&back, 0).is_empty());
    assert_eq!(inspect_docx(&back).unwrap().blocks[0].text, text);
    // The existing style is reused, never doubled.
    let again = set_link(&back, 0, 7, "Revenue", "mailto:cfo@pill.dev").unwrap();
    assert_eq!(
        entry_text(&again, STYLES)
            .matches(r#"w:styleId="Hyperlink""#)
            .count(),
        1
    );
}

#[test]
fn one_address_shares_one_relationship_until_its_last_link_goes() {
    let before = doc_with(PARA);
    let url = "https://pill.dev/";
    let one = set_link(&before, 0, 7, "Revenue", url).unwrap();
    let two = set_link(&one, 13, 16, "12%", url).unwrap();
    assert_eq!(hyperlink_rels(&two).len(), 1);
    let spans = links(&two, 0);
    assert_eq!(spans.len(), 2);
    assert_eq!(spans[0].url, spans[1].url);
    // A range touching both is ambiguous.
    let (kind, why) = refusal(remove_link(&two, 0, 16).unwrap_err());
    assert_eq!(kind, "invalid", "{why}");
    // The first goes, the relationship stays for the second.
    let less = remove_link(&two, 0, 7).unwrap();
    assert_eq!(hyperlink_rels(&less).len(), 1);
    assert_eq!(links(&less, 0).len(), 1);
    // The second goes, and with it the relationship.
    let none = remove_link(&less, 14, 14).unwrap();
    assert!(hyperlink_rels(&none).is_empty());
    // Nothing left to remove.
    let (kind, _) = refusal(remove_link(&none, 14, 14).unwrap_err());
    assert_eq!(kind, "precondition");
}

#[test]
fn a_document_with_no_relationships_or_r_prefix_gets_them() {
    // No `xmlns:r` on the root, no relationships part, no styles.
    let parts: Parts = edit(parts_of(&doc_with(PARA)), DOC, |s| {
        s.replace(
            r#" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#,
            "",
        )
    })
    .into_iter()
    .filter(|(n, _)| n != RELS)
    .collect();
    let before = zip_of(&parts);
    let res = apply_patches(
        &before,
        &ops(json!([{ "op": "docx_set_hyperlink", "block_index": 0, "start": 0, "end": 7, "expect_text": "Revenue", "url": "http://example.com" }])),
    )
    .unwrap();
    assert_eq!(res.added_parts, vec![RELS.to_string()]);
    let doc = entry_text(&res.bytes, DOC);
    assert!(
        doc.contains(
            r#"xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#
        ),
        "{doc}"
    );
    assert!(
        doc.contains(r#"<w:hyperlink r:id="rId1" w:history="1">"#),
        "{doc}"
    );
    // No styles part: the link keeps its runs' own formatting.
    assert!(doc.contains(r#"<w:hyperlink r:id="rId1" w:history="1"><w:r><w:rPr><w:b/></w:rPr><w:t>Revenue</w:t></w:r></w:hyperlink>"#), "{doc}");
    assert_eq!(
        links(&res.bytes, 0)[0].url.as_deref(),
        Some("http://example.com")
    );
    // A root whose `r` prefix means something else gets another prefix.
    let parts = edit(parts, DOC, |s| {
        s.replace("<w:document ", r#"<w:document xmlns:r="urn:other" "#)
    });
    let out = apply_patches(
        &zip_of(&parts),
        &ops(json!([{ "op": "docx_set_hyperlink", "block_index": 0, "start": 0, "end": 7, "expect_text": "Revenue", "url": "http://example.com" }])),
    )
    .unwrap();
    let doc = entry_text(&out.bytes, DOC);
    assert!(
        doc.contains(
            r#"xmlns:r1="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#
        ),
        "{doc}"
    );
    assert!(doc.contains(r#"<w:hyperlink r1:id="rId1""#), "{doc}");
    assert_eq!(
        links(&out.bytes, 0)[0].url.as_deref(),
        Some("http://example.com")
    );
}

#[test]
fn link_addresses_are_checked_strictly() {
    let before = doc_with(PARA);
    for url in [
        "",
        "   ",
        "javascript:alert(1)",
        "JavaScript:alert(1)",
        "data:text/html,<b>x</b>",
        "file:///etc/passwd",
        "ftp://example.com",
        "vbscript:x",
        "//example.com",
        "example.com",
        "https://",
        "https:///path",
        "http://?q",
        "mailto:",
        "https://exa mple.com",
        " https://example.com",
        "https://example.com/\n",
        "https://example.com/\u{0007}",
        "https://example.com/\u{202E}gpj.exe",
        "https://example.com/\u{200B}",
        "https://example.com/\u{061C}path",
        "https://example.com/soft\u{00AD}hyphen",
        "https://example.com/\u{180E}",
        "https://example.com/tag\u{E0041}\u{E007F}",
    ] {
        let (kind, why) = refusal(set_link(&before, 0, 7, "Revenue", url).unwrap_err());
        assert_eq!(kind, "invalid", "{url:?}: {why}");
    }
    let long = format!("https://example.com/{}", "a".repeat(8192));
    assert_eq!(
        refusal(set_link(&before, 0, 7, "Revenue", &long).unwrap_err()).0,
        "invalid"
    );
    for url in [
        "https://example.com",
        "HTTPS://EXAMPLE.COM/A?b=c#d",
        "http://localhost:8080/x",
        "mailto:someone@example.com?subject=Hi%20there",
        "https://例え.jp/パス",
    ] {
        set_link(&before, 0, 7, "Revenue", url).unwrap_or_else(|e| panic!("{url}: {e:?}"));
    }
}

#[test]
fn links_refuse_empty_ranges_stale_text_and_what_they_would_break() {
    let before = doc_with(PARA);
    assert_eq!(
        refusal(set_link(&before, 3, 3, "", "https://a.example").unwrap_err()).0,
        "invalid"
    );
    assert_eq!(
        refusal(set_link(&before, 5, 3, "", "https://a.example").unwrap_err()).0,
        "invalid"
    );
    assert_eq!(
        refusal(set_link(&before, 0, 7, "Revenu", "https://a.example").unwrap_err()).0,
        "precondition"
    );
    assert_eq!(
        refusal(set_link(&before, 0, 99, "Revenue", "https://a.example").unwrap_err()).0,
        "precondition"
    );
    // Overlapping an existing link.
    let linked = set_link(&before, 0, 7, "Revenue", "https://a.example").unwrap();
    let (kind, why) = refusal(set_link(&linked, 5, 10, "ue gr", "https://b.example").unwrap_err());
    assert_eq!(kind, "unsupported");
    assert!(why.contains("a link"), "{why}");
    // Next to it is fine.
    set_link(&linked, 8, 12, "grew", "https://b.example").unwrap();
    // Fields, tracked changes, objects and field results.
    let cases = [
        (
            r#"<w:p><w:r><w:t xml:space="preserve">Page </w:t></w:r><w:fldSimple w:instr="PAGE"><w:r><w:t>3</w:t></w:r></w:fldSimple></w:p>"#,
            "a field",
        ),
        (
            r#"<w:p><w:r><w:t xml:space="preserve">Page </w:t></w:r><w:ins w:id="1" w:author="A"><w:r><w:t>3</w:t></w:r></w:ins></w:p>"#,
            "a tracked change",
        ),
        (
            r#"<w:p><w:r><w:t xml:space="preserve">Page </w:t></w:r><w:r><w:drawing/></w:r><w:r><w:t>3</w:t></w:r></w:p>"#,
            "an object",
        ),
        (
            r#"<w:p><w:r><w:t xml:space="preserve">Page </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>PAGE</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>3</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#,
            "a field",
        ),
    ];
    for (p, what) in cases {
        let (kind, why) =
            refusal(set_link(&doc_with(p), 0, 6, "Page 3", "https://a.example").unwrap_err());
        assert_eq!(kind, "unsupported", "{p}");
        assert!(why.contains(what), "{p}: {why}");
        // The plain text before it still links.
        set_link(&doc_with(p), 0, 4, "Page", "https://a.example").unwrap();
    }
    // A table is not a paragraph.
    let (kind, _) = refusal(
        set_link(
            &doc_with(&table(&["<w:p/>"])),
            0,
            1,
            "x",
            "https://a.example",
        )
        .unwrap_err(),
    );
    assert_eq!(kind, "precondition");
}

#[test]
fn links_check_paragraph_ids_and_hashes() {
    let before = docx(false);
    // Block 1 of the fixture: "Revenue grew 12%." with paraId 2B3C4D5E.
    let hash = target_hash(&before, &Target::Block { block_index: 1 }).unwrap();
    let ok = apply_patches(
        &before,
        &ops(json!([{ "op": "docx_set_hyperlink", "block_index": 1, "para_id": "2B3C4D5E", "start": 0, "end": 7, "expect_text": "Revenue", "url": "https://pill.dev", "expected_hash": hash }])),
    )
    .unwrap();
    let rels = entry_text(&ok.bytes, RELS);
    // A fresh id past the four the fixture uses.
    assert!(rels.contains(r#"<Relationship Id="rId5" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://pill.dev" TargetMode="External"/>"#), "{rels}");
    let (kind, _) = refusal(
        apply_patches(
            &before,
            &ops(json!([{ "op": "docx_set_hyperlink", "block_index": 1, "para_id": "FFFFFFFF", "start": 0, "end": 7, "expect_text": "Revenue", "url": "https://pill.dev" }])),
        )
        .unwrap_err(),
    );
    assert_eq!(kind, "precondition");
    let (kind, why) = refusal(
        apply_patches(
            &ok.bytes,
            &ops(json!([{ "op": "docx_remove_hyperlink", "block_index": 1, "start": 0, "end": 7, "expected_hash": hash }])),
        )
        .unwrap_err(),
    );
    assert_eq!(kind, "precondition");
    assert!(why.starts_with("stale target:"), "{why}");
    let (kind, _) = refusal(
        apply_patches(
            &ok.bytes,
            &ops(json!([{ "op": "docx_remove_hyperlink", "block_index": 1, "start": 0, "end": 7, "expect_text": "Revenux" }])),
        )
        .unwrap_err(),
    );
    assert_eq!(kind, "precondition");
    let gone = apply_patches(
        &ok.bytes,
        &ops(json!([{ "op": "docx_remove_hyperlink", "block_index": 1, "para_id": "2B3C4D5E", "start": 0, "end": 7, "expect_text": "Revenue" }])),
    )
    .unwrap();
    assert!(!entry_text(&gone.bytes, RELS).contains("hyperlink"));
}

#[test]
fn word_authored_links_unwrap_cleanly() {
    // A Word link: `FollowedHyperlink` alone in one run's properties, the
    // style with direct bold in another, a bookmark inside; and a link to
    // a bookmark (no relationship).
    let p = r#"<w:p><w:r><w:t xml:space="preserve">See </w:t></w:r><w:hyperlink r:id="rId9" w:history="1"><w:r><w:rPr><w:rStyle w:val="FollowedHyperlink"/></w:rPr><w:t xml:space="preserve">the </w:t></w:r><w:bookmarkStart w:id="4" w:name="b"/><w:r><w:rPr><w:rStyle w:val="Hyperlink"/><w:b/></w:rPr><w:t>plan</w:t></w:r><w:bookmarkEnd w:id="4"/></w:hyperlink><w:r><w:t xml:space="preserve"> or </w:t></w:r><w:hyperlink w:anchor="intro"><w:r><w:rPr><w:rStyle w:val="Strong"/></w:rPr><w:t>intro</w:t></w:r></w:hyperlink></w:p>"#;
    let parts = edit(parts_of(&doc_with(p)), RELS, |s| {
        s.replace(
            "</Relationships>",
            &format!(r#"<Relationship Id="rId9" Type="{HYPERLINK_TYPE}" Target="https://old.example/" TargetMode="External"/></Relationships>"#),
        )
    });
    let before = zip_of(&parts);
    assert_eq!(
        links(&before, 0),
        vec![
            LinkSpan {
                start: 4,
                end: 12,
                url: Some("https://old.example/".into()),
                anchor: None
            },
            LinkSpan {
                start: 16,
                end: 21,
                url: None,
                anchor: Some("intro".into())
            },
        ]
    );
    let out = remove_link(&before, 4, 12).unwrap();
    let doc = entry_text(&out, DOC);
    assert!(
        doc.contains(r#"<w:r><w:t xml:space="preserve">See </w:t></w:r><w:r><w:t xml:space="preserve">the </w:t></w:r><w:bookmarkStart w:id="4" w:name="b"/><w:r><w:rPr><w:b/></w:rPr><w:t>plan</w:t></w:r><w:bookmarkEnd w:id="4"/><w:r><w:t xml:space="preserve"> or </w:t></w:r>"#),
        "{doc}"
    );
    assert!(hyperlink_rels(&out).is_empty());
    // The bookmark link: other run styles stay.
    let out = remove_link(&out, 18, 18).unwrap();
    let doc = entry_text(&out, DOC);
    assert!(
        doc.contains(
            r#"<w:r><w:rPr><w:rStyle w:val="Strong"/></w:rPr><w:t>intro</w:t></w:r></w:p>"#
        ),
        "{doc}"
    );
    assert_eq!(
        inspect_docx(&out).unwrap().blocks[0].text,
        "See the plan or intro"
    );
    // A link holding a field is refused.
    let field = r#"<w:p><w:hyperlink r:id="rId9"><w:fldSimple w:instr="PAGE"><w:r><w:t>3</w:t></w:r></w:fldSimple></w:hyperlink></w:p>"#;
    let (kind, _) = refusal(remove_link(&doc_with(field), 0, 1).unwrap_err());
    assert_eq!(kind, "unsupported");
}

#[test]
fn a_strict_document_links_with_the_strict_namespace() {
    let strict_w = "http://purl.oclc.org/ooxml/wordprocessingml/main";
    let parts = edit(parts_of(&doc_with(PARA)), DOC, |s| {
        s.replace(W, strict_w).replace(
            r#" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#,
            "",
        )
    });
    let bytes = zip_of(&parts);
    let out = set_link(&bytes, 0, 7, "Revenue", "https://pill.dev").unwrap();
    let doc = entry_text(&out, DOC);
    assert!(
        doc.contains(r#"xmlns:r="http://purl.oclc.org/ooxml/officeDocument/relationships""#),
        "{doc}"
    );
}

#[test]
fn hyperlink_and_cell_ops_compose_in_one_batch() {
    let body = format!("{PARA}{}", table(&[MIXED]));
    let before = doc_with(&body);
    let out = apply_patches(
        &before,
        &ops(json!([
            { "op": "docx_set_hyperlink", "block_index": 0, "start": 0, "end": 7, "expect_text": "Revenue", "url": "https://pill.dev/r" },
            { "op": "docx_replace_table_cell_text_range", "block_index": 1, "row": 0, "col": 0, "para_index": 0, "start": 6, "end": 9, "expect_text": "120", "new_text": "140" },
            { "op": "docx_set_table_cell_text", "block_index": 1, "row": 0, "col": 0, "expect_text": "Gulf: 140", "new_text": "Gulf: 150" },
            { "op": "docx_remove_hyperlink", "block_index": 0, "start": 3, "end": 3, "expect_text": "" },
            { "op": "docx_set_hyperlink", "block_index": 0, "start": 13, "end": 16, "expect_text": "12%", "url": "https://pill.dev/r" },
        ])),
    )
    .unwrap();
    assert!(out.preservation.ok);
    let summary = inspect_docx(&out.bytes).unwrap();
    assert_eq!(summary.blocks[0].text, "Revenue grew 12%.");
    assert_eq!(links(&out.bytes, 0).len(), 1);
    assert_eq!(hyperlink_rels(&out.bytes).len(), 1);
    assert_eq!(summary.tables[0].preview[0][0], "Gulf: 150");
    // The capability map lists the new operations.
    let caps = inspect_capabilities(&before).unwrap();
    for op in [
        "docx_replace_table_cell_text_range",
        "docx_set_hyperlink",
        "docx_remove_hyperlink",
    ] {
        assert!(caps.operations.iter().any(|o| o == op), "{op}");
    }
}

// -- Step 4 fix round ----------------------------------------------------------

#[test]
fn a_marker_ahead_of_the_cell_properties_stays_once_in_place() {
    let cell = r#"<w:bookmarkStart w:id="8" w:name="pre"/><w:tcPr><w:tcW w:w="900" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>x</w:t></w:r></w:p><w:bookmarkEnd w:id="8"/>"#;
    let before = doc_with(&table(&[cell]));
    let out = apply_patches(
        &before,
        &ops(json!([{ "op": "docx_set_table_cell_text", "block_index": 0, "row": 0, "col": 0, "expect_text": "x", "new_text": "y\nz" }])),
    )
    .unwrap();
    let t = table_xml(&out.bytes);
    assert_eq!(t.matches(r#"w:name="pre""#).count(), 1, "{t}");
    assert!(
        t.contains(r#"<w:tc><w:bookmarkStart w:id="8" w:name="pre"/><w:tcPr><w:tcW w:w="900" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>y</w:t></w:r></w:p><w:p><w:r><w:t>z</w:t></w:r></w:p><w:bookmarkEnd w:id="8"/></w:tc>"#),
        "{t}"
    );
    assert_eq!(markers(&t), markers(&table_xml(&before)));
}

#[test]
fn a_wrapped_link_is_unsupported_not_missing() {
    for (wrap, name) in [
        (
            r#"<w:ins w:id="1" w:author="A"><w:hyperlink w:anchor="plan"><w:r><w:t>plan</w:t></w:r></w:hyperlink></w:ins>"#,
            "w:ins",
        ),
        (
            r#"<w:sdt><w:sdtPr/><w:sdtContent><w:hyperlink w:anchor="plan"><w:r><w:t>plan</w:t></w:r></w:hyperlink></w:sdtContent></w:sdt>"#,
            "w:sdt",
        ),
    ] {
        let p = format!(r#"<w:p><w:r><w:t xml:space="preserve">See </w:t></w:r>{wrap}</w:p>"#);
        let before = doc_with(&p);
        // Inspection still lists it.
        assert_eq!(
            links(&before, 0),
            vec![LinkSpan {
                start: 4,
                end: 8,
                url: None,
                anchor: Some("plan".into())
            }]
        );
        for (s, e) in [(4, 8), (5, 5)] {
            let (kind, why) = refusal(remove_link(&before, s, e).unwrap_err());
            assert_eq!(kind, "unsupported", "{name} {s}..{e}: {why}");
            assert!(why.contains(&format!("inside <{name}>")), "{why}");
        }
        // Plain text next to it has no link at all.
        let (kind, _) = refusal(remove_link(&before, 1, 1).unwrap_err());
        assert_eq!(kind, "precondition");
    }
}

#[test]
fn a_caret_between_two_links_removes_the_one_it_ends() {
    let p = r#"<w:p><w:hyperlink w:anchor="a"><w:r><w:t>foo</w:t></w:r></w:hyperlink><w:hyperlink w:anchor="b"><w:r><w:t>bar</w:t></w:r></w:hyperlink></w:p>"#;
    let before = doc_with(p);
    let out = remove_link(&before, 3, 3).unwrap();
    let doc = entry_text(&out, DOC);
    assert!(
        doc.contains(r#"<w:p><w:r><w:t>foo</w:t></w:r><w:hyperlink w:anchor="b"><w:r><w:t>bar</w:t></w:r></w:hyperlink></w:p>"#),
        "{doc}"
    );
    assert_eq!(
        links(&out, 0),
        vec![LinkSpan {
            start: 3,
            end: 6,
            url: None,
            anchor: Some("b".into())
        }]
    );
    assert_eq!(inspect_docx(&out).unwrap().blocks[0].text, "foobar");
    // A range across both is still ambiguous.
    let (kind, why) = refusal(remove_link(&before, 2, 4).unwrap_err());
    assert_eq!(kind, "invalid", "{why}");
}

// -- 4. words in and beside a link -------------------------------------------

/// `See [our site][top] now`, a picture and a note's mark after it: a link
/// of two runs to an address, and one to a place in the file.
const RICH: &str = r#"<w:p><w:r><w:t xml:space="preserve">See </w:t></w:r><w:hyperlink r:id="rId9" w:history="1"><w:r><w:rPr><w:rStyle w:val="Hyperlink"/><w:sz w:val="18"/></w:rPr><w:t xml:space="preserve">our </w:t></w:r><w:r><w:rPr><w:rStyle w:val="Hyperlink"/><w:b/></w:rPr><w:t>site</w:t></w:r></w:hyperlink><w:hyperlink w:anchor="top"><w:r><w:t>top</w:t></w:r></w:hyperlink><w:r><w:t xml:space="preserve"> now</w:t></w:r><w:r><w:drawing/></w:r><w:r><w:footnoteReference w:id="2"/></w:r></w:p>"#;

/// A one-cell table of `para`, whose `rId9` is a link's address.
fn linked_cell(para: &str) -> Vec<u8> {
    let parts = parts_of(&doc_with(&table(&[para])));
    zip_of(&edit(parts, RELS, |s| {
        s.replace(
            "</Relationships>",
            &format!(r#"<Relationship Id="rId9" Type="{HYPERLINK_TYPE}" Target="https://old.example/" TargetMode="External"/></Relationships>"#),
        )
    }))
}

/// `start..end` of the cell's paragraph made `new`.
fn type_in(before: &[u8], start: usize, end: usize, new: &str) -> Result<Vec<u8>, PatchError> {
    let have: String = cells(before, 0)[0][0]
        .chars()
        .skip(start)
        .take(end - start)
        .collect();
    apply_patches(
        before,
        &ops(json!([{ "op": "docx_replace_table_cell_text_range", "block_index": 0, "row": 0, "col": 0, "para_index": 0, "start": start, "end": end, "expect_text": have, "new_text": new }])),
    )
    .map(|r| r.bytes)
}

/// The cell as its file has it: `[`…`]` round each link's words, `#` for a
/// picture, `^` for a note's mark.
fn shape(bytes: &[u8]) -> String {
    shape_of(&table_xml(bytes))
}

fn shape_of(xml: &str) -> String {
    let mut out = String::new();
    for tag in xml.split('<').skip(1) {
        let (name, text) = tag.split_once('>').unwrap_or((tag, ""));
        match name.split([' ', '/']).find(|s| !s.is_empty()) {
            Some("w:hyperlink") => out.push(if name.starts_with('/') { ']' } else { '[' }),
            Some("w:drawing") => out.push('#'),
            Some("w:footnoteReference") => out.push('^'),
            Some("w:t") if !name.starts_with('/') => out.push_str(text),
            _ => {}
        }
    }
    out
}

#[test]
fn words_in_a_link_are_rewritten_in_it_and_words_at_its_edge_beside_it() {
    let before = linked_cell(RICH);
    assert_eq!(cells(&before, 0)[0][0], "See our sitetop now");
    assert_eq!(shape(&before), "See [our site][top] now#^");
    for (start, end, new, want) in [
        // Inside: across its runs, and at a caret.
        (6, 11, "r pag", "See [our page][top] now#^"),
        (4, 12, "the plan", "See [the plan][top] now#^"),
        (7, 7, " own", "See [our own site][top] now#^"),
        // Its start: always beside it. "y" may be the start of a word.
        (4, 4, "all ", "See all [our site][top] now#^"),
        (4, 4, "y", "See y[our site][top] now#^"),
        // Its end: beside it, but for what carries on its last word.
        (12, 12, "s", "See [our sites][top] now#^"),
        (12, 12, "s and ", "See [our sites] and [top] now#^"),
        (15, 15, "s, right", "See [our site][tops], right now#^"),
        (15, 15, "s見る", "See [our site][tops]見る now#^"),
        (15, 15, "e\u{301}e!", "See [our site][tope\u{301}e]! now#^"),
        (15, 15, ".", "See [our site][top]. now#^"),
        (15, 15, "ic", "See [our site][topic] now#^"),
        // Between two links there is no other run to go on.
        (12, 12, ", ", "See [our site], [top] now#^"),
        // Words of a script that leaves no spaces never join it.
        (15, 15, "見る", "See [our site][top]見る now#^"),
        // Emptied, a link goes; what holds no words stays.
        (4, 12, "", "See [top] now#^"),
        (16, 19, "", "See [our site][top] #^"),
    ] {
        let out = type_in(&before, start, end, new).unwrap_or_else(|e| panic!("{want}: {e}"));
        assert_eq!(shape(&out), want, "{start}..{end} {new:?}");
    }
    // Its runs keep their look, and the words beside a link take none of its.
    let xml = table_xml(&type_in(&before, 9, 12, "ong").unwrap());
    assert!(
        xml.contains(r#"<w:rPr><w:rStyle w:val="Hyperlink"/><w:b/></w:rPr><w:t>song</w:t>"#),
        "{xml}"
    );
    let xml = table_xml(&type_in(&before, 12, 12, ", ").unwrap());
    assert!(
        xml.contains(r#"</w:hyperlink><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">, </w:t></w:r><w:hyperlink w:anchor="top">"#),
        "{xml}"
    );
    // The address goes with the last link to it, and only then.
    assert_eq!(
        hyperlink_rels(&type_in(&before, 4, 11, "").unwrap()).len(),
        1
    );
    assert!(hyperlink_rels(&type_in(&before, 4, 12, "").unwrap()).is_empty());
    // Across an edge of one, as across a picture: refused, nothing written.
    for (start, end) in [(2, 6), (10, 14), (13, 17), (0, 19)] {
        let (kind, why) = refusal(type_in(&before, start, end, "x").unwrap_err());
        assert_eq!(kind, "unsupported", "{start}..{end}: {why}");
        assert!(why.contains("w:hyperlink"), "{why}");
    }
}

#[test]
fn a_cell_that_is_only_a_link_takes_words_before_in_and_after_it() {
    let link = |look: &str| {
        format!(
            r#"<w:p><w:hyperlink r:id="rId9"><w:r>{look}<w:t>Plan</w:t></w:r></w:hyperlink></w:p>"#
        )
    };
    let before = linked_cell(&link(
        r#"<w:rPr><w:rFonts w:ascii="Arial"/><w:color w:val="1155CC"/><w:u w:val="single"/></w:rPr>"#,
    ));
    for (start, end, new, want) in [
        (0, 0, "The ", "The [Plan]"),
        (4, 4, " B", "[Plan] B"),
        (4, 4, "s", "[Plans]"),
        (0, 4, "Map", "[Map]"),
        (0, 4, "", ""),
    ] {
        assert_eq!(shape(&type_in(&before, start, end, new).unwrap()), want);
    }
    let xml = table_xml(&type_in(&before, 4, 4, " B").unwrap());
    assert!(
        xml.contains(r#"</w:hyperlink><w:r><w:rPr><w:rFonts w:ascii="Arial"/></w:rPr><w:t xml:space="preserve"> B</w:t></w:r></w:p>"#),
        "{xml}"
    );
    let plain = linked_cell(&link(r#"<w:rPr><w:rStyle w:val="Hyperlink"/></w:rPr>"#));
    let xml = table_xml(&type_in(&plain, 4, 4, " B").unwrap());
    assert!(
        xml.contains(r#"<w:r><w:t xml:space="preserve"> B</w:t></w:r></w:p>"#),
        "{xml}"
    );
}

#[test]
fn what_a_link_holds_beside_words_is_kept() {
    let link = |inner: &str| {
        linked_cell(&format!(
            r#"<w:p><w:r><w:t xml:space="preserve">A </w:t></w:r><w:hyperlink r:id="rId9">{inner}</w:hyperlink></w:p>"#
        ))
    };
    // A picture in it: its words go, the link stays round the picture.
    let b = link("<w:r><w:drawing/></w:r><w:r><w:t>cap</w:t></w:r>");
    assert_eq!(shape(&type_in(&b, 2, 5, "").unwrap()), "A [#]");
    assert_eq!(hyperlink_rels(&type_in(&b, 2, 5, "").unwrap()).len(), 1);
    // A bookmark in it: the link goes, the bookmark stays.
    let b = link(
        r#"<w:bookmarkStart w:id="3" w:name="b"/><w:r><w:t>cap</w:t></w:r><w:bookmarkEnd w:id="3"/>"#,
    );
    let xml = table_xml(&type_in(&b, 2, 5, "").unwrap());
    assert!(
        xml.contains(r#"<w:bookmarkStart w:id="3" w:name="b"/><w:bookmarkEnd w:id="3"/></w:p>"#)
            && !xml.contains("w:hyperlink"),
        "{xml}"
    );
    // A field's result, or a tracked change, in it is still not rewritten.
    for inner in [
        r#"<w:fldSimple w:instr="PAGE"><w:r><w:t>123</w:t></w:r></w:fldSimple>"#,
        r#"<w:ins w:id="1" w:author="A"><w:r><w:t>123</w:t></w:r></w:ins>"#,
    ] {
        let (kind, why) = refusal(type_in(&link(inner), 2, 4, "x").unwrap_err());
        assert_eq!(kind, "unsupported", "{why}");
    }
    // Nor is a link that is a field's result (a table of contents).
    let toc = r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>TOC</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:hyperlink w:anchor="a"><w:r><w:t>One</w:t></w:r></w:hyperlink><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#;
    let (kind, _) = refusal(type_in(&linked_cell(toc), 1, 2, "x").unwrap_err());
    assert_eq!(kind, "unsupported");
}

/// `See [our site] now` as a paragraph of its own; `inner` is the link's.
fn linked_line(inner: &str) -> Vec<u8> {
    doc_with(&format!(
        r#"<w:p><w:r><w:t xml:space="preserve">See </w:t></w:r><w:hyperlink w:anchor="top">{inner}</w:hyperlink><w:r><w:t xml:space="preserve"> now</w:t></w:r></w:p>"#
    ))
}

/// `new` typed at `at` of block 0.
fn type_at(before: &[u8], at: usize, new: &str) -> Result<Vec<u8>, PatchError> {
    apply_patches(
        before,
        &ops(json!([{ "op": "docx_replace_text_range", "block_index": 0, "start": at, "end": at, "expect_text": "", "new_text": new }])),
    )
    .map(|r| r.bytes)
}

fn line_shape(bytes: &[u8]) -> String {
    let xml = entry_text(bytes, DOC);
    shape_of(&xml[..xml.find("</w:p>").unwrap()])
}

#[test]
fn a_pause_never_moves_words_typed_beside_a_link_into_it() {
    let run = "<w:r><w:t>our site</w:t></w:r>";
    let line = linked_line(run);
    let cell = linked_cell(&format!(
        r#"<w:p><w:hyperlink r:id="rId9">{run}</w:hyperlink></w:p>"#
    ));
    assert_eq!(line_shape(&line), "See [our site] now");
    // Saved at any point while it is typed, or letter by letter: the same.
    let pauses = |new: &str| -> Vec<Vec<String>> {
        let letters: Vec<char> = new.chars().collect();
        let mut out = vec![letters.iter().map(char::to_string).collect()];
        for k in 1..=letters.len() {
            let (a, b) = letters.split_at(k);
            out.push(vec![a.iter().collect(), b.iter().collect()]);
        }
        out
    };
    for (at, new, want) in [
        (4, "all ", "See all [our site] now"),
        (4, "every page of ", "See every page of [our site] now"),
        (12, "s and more", "See [our sites] and more now"),
        (12, " for all", "See [our site] for all now"),
        (12, ", then", "See [our site], then now"),
    ] {
        for parts in pauses(new) {
            let (mut b, mut at) = (line.clone(), at);
            for part in parts.iter().filter(|x| !x.is_empty()) {
                b = type_at(&b, at, part).unwrap();
                at += part.chars().count();
            }
            assert_eq!(line_shape(&b), want, "{parts:?}");
        }
    }
    for (at, new, want) in [
        (0, "Go to ", "Go to [our site]"),
        (8, "s and more", "[our sites] and more"),
    ] {
        for parts in pauses(new) {
            let (mut b, mut at) = (cell.clone(), at);
            for part in parts.iter().filter(|x| !x.is_empty()) {
                b = type_in(&b, at, at, part).unwrap();
                at += part.chars().count();
            }
            assert_eq!(shape(&b), want, "{parts:?}");
        }
    }
}

#[test]
fn a_letter_after_a_link_that_ends_in_no_plain_run_goes_beside_it() {
    for inner in [
        r#"<w:ins w:id="1" w:author="Maya"><w:r><w:t>site</w:t></w:r></w:ins>"#,
        r#"<w:smartTag w:element="x"><w:r><w:t>site</w:t></w:r></w:smartTag>"#,
        r#"<w:r><w:t xml:space="preserve">page </w:t></w:r><w:fldSimple w:instr="PAGE"><w:r><w:t>12</w:t></w:r></w:fldSimple>"#,
        r#"<w:r><w:t>site</w:t><w:softHyphen/></w:r>"#,
    ] {
        let b = linked_line(inner);
        let was = line_shape(&b);
        let (link, _) = was.split_once(" now").unwrap();
        let end = link.chars().filter(|c| !"[]".contains(*c)).count();
        for new in ["s", "s and more"] {
            let out = type_at(&b, end, new).unwrap_or_else(|e| panic!("{inner}: {e}"));
            assert_eq!(line_shape(&out), format!("{link}{new} now"), "{inner}");
        }
        let out = type_at(&b, 4, "all").unwrap_or_else(|e| panic!("{inner}: {e}"));
        assert_eq!(line_shape(&out), was.replace("See ", "See all"), "{inner}");
    }
}
