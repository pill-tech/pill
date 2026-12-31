//! Tracked changes and margin comments: inspection, accepting and rejecting,
//! edits written as revisions, and the comment lifecycle.

mod common;

use common::*;
use pill_office::docx::{CommentAnchor, MAX_QUOTED_CHARS, MAX_TRACKED_REVISIONS};
use pill_office::{
    apply_operations, apply_patches, diff_packages, inspect_docx, DocumentSummary, OfficeChange,
    OfficePatch, OperationBatch, PatchError, RefusalCode, RevisionKind as K, TrackedRevision,
};
use serde_json::{json, Value};

const DOC: &str = "word/document.xml";
const STRICT: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";
const SECT: &str = r#"<w:sectPr><w:pgSz w:w="12240" w:h="15840"/></w:sectPr>"#;

/// A package around `body` and more parts, each with its relationship type.
fn parts_with(body: &str, more: &[(&str, &str, String)]) -> Parts {
    let mut types = vec![(
        "/word/document.xml".to_string(),
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml",
    )];
    let mut links = Vec::new();
    let mut parts = vec![part(
        "_rels/.rels",
        &rels(&[("rId1", "officeDocument", "word/document.xml")]),
    )];
    for (n, (name, kind, xml)) in more.iter().enumerate() {
        types.push((format!("/word/{name}"), "application/xml"));
        links.push((format!("rId{}", n + 10), *kind, *name));
        parts.push(part(&format!("word/{name}"), xml));
    }
    let types: Vec<(&str, &str)> = types.iter().map(|(a, b)| (a.as_str(), *b)).collect();
    let links: Vec<(&str, &str, &str)> =
        links.iter().map(|(a, b, c)| (a.as_str(), *b, *c)).collect();
    parts.push(part("[Content_Types].xml", &content_types(&types)));
    parts.push(part("word/_rels/document.xml.rels", &rels(&links)));
    parts.push(part(
        DOC,
        &format!(
            r#"<w:document xmlns:w="{W}" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" xmlns:r="{REL}" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" mc:Ignorable="w14"><w:body>{body}{SECT}</w:body></w:document>"#
        ),
    ));
    parts
}

fn doc(body: &str) -> Vec<u8> {
    zip_of(&parts_with(body, &[]))
}

fn ops(v: Value) -> Vec<OfficePatch> {
    serde_json::from_value(v).unwrap()
}

fn run(bytes: &[u8], op: Value) -> Result<Vec<u8>, PatchError> {
    let list = if op.is_array() { op } else { json!([op]) };
    apply_patches(bytes, &ops(list)).map(|r| r.bytes)
}

fn look(bytes: &[u8]) -> DocumentSummary {
    inspect_docx(bytes).unwrap()
}

fn texts(bytes: &[u8]) -> Vec<String> {
    look(bytes).blocks.into_iter().map(|b| b.text).collect()
}

/// The body's XML, less its section.
fn body(bytes: &[u8]) -> String {
    let xml = entry_text(bytes, DOC);
    let from = xml.find("<w:body>").unwrap() + 8;
    xml[from..xml.find(SECT).unwrap()].to_string()
}

fn code(e: &PatchError) -> &'static str {
    match e {
        PatchError::Unsupported { .. } => "unsupported",
        PatchError::PreconditionFailed { .. } => "precondition",
        PatchError::InvalidPatch { .. } => "invalid",
        PatchError::TargetNotFound { .. } => "not_found",
        _ => "other",
    }
}

fn accept_all() -> Value {
    json!({ "op": "docx_accept_revisions", "all": true })
}

fn reject_all() -> Value {
    json!({ "op": "docx_reject_revisions", "all": true })
}

fn p(inner: &str) -> String {
    format!("<w:p>{inner}</w:p>")
}

fn t(text: &str) -> String {
    format!(r#"<w:r><w:t xml:space="preserve">{text}</w:t></w:r>"#)
}

fn ins(id: u32, who: &str, text: &str) -> String {
    format!(
        r#"<w:ins w:id="{id}" w:author="{who}" w:date="2026-01-01T00:00:00Z">{}</w:ins>"#,
        t(text)
    )
}

fn del(id: u32, who: &str, text: &str) -> String {
    format!(
        r#"<w:del w:id="{id}" w:author="{who}"><w:r><w:rPr><w:b/></w:rPr><w:delText xml:space="preserve">{text}</w:delText></w:r></w:del>"#
    )
}

/// A paragraph whose mark is a revision.
fn marked(name: &str, id: u32, inner: &str) -> String {
    p(&format!(
        r#"<w:pPr><w:pStyle w:val="Heading1"/><w:rPr><w:{name} w:id="{id}" w:author="Ann"/></w:rPr></w:pPr>{inner}"#
    ))
}

fn find(d: &DocumentSummary, id: &str) -> TrackedRevision {
    let all = &d.tracked_changes.revisions;
    all.iter().find(|r| r.id == id).unwrap().clone()
}

// -- inspection ---------------------------------------------------------------

#[test]
fn every_revision_is_listed_with_its_text_and_place() {
    let body = [
        p(&t("Plain")),
        p(&format!("{}{}{}{}", t("Pay "), del(1, "Ann", "30\u{a0}days"), ins(2, "Bob", "45 days"), t(" net"))),
        // A deletion inside another author's insertion; tabs and breaks.
        p(&format!(
            r#"<w:ins w:id="3" w:author="Ann">{}<w:del w:id="4" w:author="Bob"><w:r><w:delText>cut</w:delText><w:tab/><w:br/><w:noBreakHyphen/></w:r></w:del>{}</w:ins>"#,
            t("ab"),
            t("cd")
        )),
        // A writer that leaves w:t in a deletion.
        p(&format!(r#"<w:del w:id="5" w:author="Ann">{}</w:del>"#, t("odd"))),
    ]
    .concat();
    let d = look(&doc(&body));
    let c = &d.tracked_changes;
    assert_eq!((c.insertions_count, c.deletions_count), (2, 3));
    assert_eq!(c.authors, ["Ann", "Bob"]);
    assert!(!c.revisions_truncated && !c.track_revisions_enabled);
    let seen: Vec<_> = c
        .revisions
        .iter()
        .map(|r| {
            (
                r.id.as_str(),
                r.kind,
                r.text.as_str(),
                r.location.block_index,
                r.location.char_offset,
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("1", K::Deletion, "30\u{a0}days", Some(1), Some(4)),
            ("2", K::Insertion, "45 days", Some(1), Some(4)),
            ("3", K::Insertion, "abcd", Some(2), Some(0)),
            ("4", K::Deletion, "cut\t\n\u{2011}", Some(2), Some(2)),
            ("5", K::Deletion, "odd", Some(3), Some(0)),
        ]
    );
    // The current text is what it always was.
    assert_eq!(d.blocks[1].text, "Pay 45 days net");
    assert_eq!(find(&d, "2").date.as_deref(), Some("2026-01-01T00:00:00Z"));
    assert_eq!(find(&d, "1").date, None);
}

#[test]
fn formatting_table_and_mark_revisions_have_their_kinds() {
    let a = r#"w:author="Ann""#;
    let body = format!(
        r#"{}<w:tbl><w:tblPr><w:tblPrChange w:id="10" {a}><w:tblPr/></w:tblPrChange></w:tblPr><w:tblGrid><w:gridCol/><w:tblGridChange w:id="11"><w:tblGrid/></w:tblGridChange></w:tblGrid><w:tr><w:trPr><w:ins w:id="12" {a}/><w:trPrChange w:id="13" {a}><w:trPr/></w:trPrChange></w:trPr><w:tc><w:tcPr><w:cellIns w:id="14" {a}/><w:tcPrChange w:id="15" {a}><w:tcPr/></w:tcPrChange></w:tcPr>{}</w:tc><w:tc><w:tcPr><w:cellDel w:id="16" {a}/></w:tcPr>{}{}</w:tc><w:tc><w:tcPr><w:cellMerge w:id="17" {a}/></w:tcPr><w:p/></w:tc></w:tr></w:tbl>{}<w:p><w:pPr><w:sectPr><w:sectPrChange w:id="20" {a}><w:sectPr/></w:sectPrChange></w:sectPr><w:pPrChange w:id="21" {a}><w:pPr/></w:pPrChange></w:pPr><w:r><w:rPr><w:b/><w:rPrChange w:id="22" {a}><w:rPr/></w:rPrChange></w:rPr><w:t>x</w:t></w:r></w:p>"#,
        marked("ins", 1, &t("one")),
        p(&t("a")),
        p(&t("b")),
        p(&format!("{}{}", t("b2"), ins(18, "Bob", "!"))),
        marked("del", 2, ""),
    );
    let d = look(&doc(&body));
    let kinds: Vec<_> = d
        .tracked_changes
        .revisions
        .iter()
        .map(|r| (r.id.as_str(), r.kind))
        .collect();
    assert_eq!(
        kinds,
        [
            ("1", K::ParagraphMarkInsertion),
            ("10", K::TableFormatChange),
            ("11", K::TableGridChange),
            ("12", K::Insertion),
            ("13", K::TableRowFormatChange),
            ("14", K::CellInsertion),
            ("15", K::TableCellFormatChange),
            ("16", K::CellDeletion),
            ("18", K::Insertion),
            ("17", K::CellMerge),
            ("2", K::ParagraphMarkDeletion),
            ("20", K::SectionFormatChange),
            ("21", K::ParagraphFormatChange),
            ("22", K::RunFormatChange),
        ]
    );
    let c = &d.tracked_changes;
    assert_eq!(
        (
            c.insertions_count,
            c.deletions_count,
            c.formatting_changes_count
        ),
        (4, 2, 8)
    );
    let at = find(&d, "18").location;
    assert_eq!(
        (
            at.block_index,
            at.row,
            at.col,
            at.para_index,
            at.char_offset
        ),
        (Some(1), Some(0), Some(1), Some(1), Some(2))
    );
    let row = find(&d, "12").location;
    assert_eq!((row.row, row.col), (Some(0), None));
    // A mark stands after its paragraph's text.
    assert_eq!(find(&d, "1").location.char_offset, Some(3));
    assert_eq!(find(&d, "21").location.char_offset, None);
}

const MOVED: &str = r#"<w:p><w:pPr><w:rPr><w:moveFrom w:id="1" w:author="Ann"/></w:rPr></w:pPr><w:moveFromRangeStart w:id="2" w:author="Ann" w:name="move1"/><w:moveFrom w:id="3" w:author="Ann"><w:r><w:t>Clause</w:t></w:r></w:moveFrom></w:p><w:moveFromRangeEnd w:id="2"/><w:p><w:r><w:t>Middle</w:t></w:r></w:p><w:p><w:pPr><w:rPr><w:moveTo w:id="4" w:author="Ann"/></w:rPr></w:pPr><w:moveToRangeStart w:id="5" w:author="Ann" w:name="move1"/><w:moveTo w:id="6" w:author="Ann"><w:r><w:t>Clause</w:t></w:r></w:moveTo></w:p><w:moveToRangeEnd w:id="5"/><w:p><w:r><w:t>End</w:t></w:r></w:p>"#;

#[test]
fn moves_are_paired_by_name_and_settle_without_markers() {
    let before = doc(MOVED);
    let d = look(&before);
    assert_eq!(d.tracked_changes.moves_count, 4);
    for (id, kind) in [
        ("1", K::ParagraphMarkMoveFrom),
        ("3", K::MoveFrom),
        ("4", K::ParagraphMarkMoveTo),
        ("6", K::MoveTo),
    ] {
        let r = find(&d, id);
        assert_eq!(
            (r.kind, r.move_name.as_deref()),
            (kind, Some("move1")),
            "{id}"
        );
    }
    assert_eq!(
        (find(&d, "3").text.as_str(), find(&d, "6").text.as_str()),
        ("Clause", "Clause")
    );

    let done = run(&before, accept_all()).unwrap();
    assert_eq!(texts(&done), ["Middle", "Clause", "End"]);
    let undone = run(&before, reject_all()).unwrap();
    assert_eq!(texts(&undone), ["Clause", "Middle", "End"]);
    for out in [done, undone] {
        assert!(!body(&out).contains("move"), "{}", body(&out));
    }
    // Half a move settled: its own markers go, the other half's stay.
    let half = run(
        &before,
        json!({ "op": "docx_accept_revisions", "revision_ids": ["6"] }),
    )
    .unwrap();
    assert!(!body(&half).contains("moveToRange") && body(&half).contains("moveFromRangeStart"));
}

#[test]
fn revisions_outside_the_body_and_the_setting_are_read_and_settled() {
    let hdr = format!(
        r#"<w:hdr xmlns:w="{W}">{}</w:hdr>"#,
        p(&format!("{}{}", t("Draft "), ins(1, "Zoe", "v2")))
    );
    let notes = format!(
        r#"<w:footnotes xmlns:w="{W}"><w:footnote w:id="1">{}</w:footnote></w:footnotes>"#,
        p(&del(2, "Ann", "gone"))
    );
    let settings = format!(
        r#"<w:settings xmlns:w="{W}"><w:zoom w:percent="100"/><w:trackRevisions/></w:settings>"#
    );
    let before = zip_of(&parts_with(
        &p(&ins(1, "Ann", "body")),
        &[
            ("header1.xml", "header", hdr),
            ("footnotes.xml", "footnotes", notes),
            ("settings.xml", "settings", settings),
        ],
    ));
    let d = look(&before);
    let c = &d.tracked_changes;
    assert!(c.track_revisions_enabled);
    assert_eq!((c.insertions_count, c.deletions_count), (2, 1));
    let places: Vec<_> = c
        .revisions
        .iter()
        .map(|r| {
            (
                r.location.part.as_deref(),
                r.location.block_index,
                r.location.char_offset,
                r.text.as_str(),
            )
        })
        .collect();
    assert_eq!(
        places,
        [
            (None, Some(0), Some(0), "body"),
            (Some("word/header1.xml"), None, Some(6), "v2"),
            (Some("word/footnotes.xml"), None, Some(0), "gone"),
        ]
    );
    // By id, the body's alone; for all, every part's.
    let one = run(
        &before,
        json!({ "op": "docx_reject_revisions", "revision_ids": ["1"] }),
    )
    .unwrap();
    assert_eq!(
        raw_entry(&before, "word/header1.xml"),
        raw_entry(&one, "word/header1.xml")
    );
    let err = run(
        &before,
        json!({ "op": "docx_accept_revisions", "revision_ids": ["2"] }),
    )
    .unwrap_err();
    assert_eq!(code(&err), "not_found");
    let all = run(&before, accept_all()).unwrap();
    assert!(look(&all).tracked_changes.revisions.is_empty());
    assert!(entry_text(&all, "word/header1.xml").contains("v2"));
    let zoe = run(
        &before,
        json!({ "op": "docx_reject_revisions", "author": "Zoe" }),
    )
    .unwrap();
    assert!(!entry_text(&zoe, "word/header1.xml").contains("v2"));
    assert_eq!(raw_entry(&before, DOC), raw_entry(&zoe, DOC));
}

#[test]
fn off_values_of_the_setting_are_off() {
    for (val, on) in [
        ("", true),
        (r#" w:val="1""#, true),
        (r#" w:val="0""#, false),
        (r#" w:val="false""#, false),
        (r#" w:val="off""#, false),
    ] {
        let xml = format!(r#"<w:settings xmlns:w="{W}"><w:trackRevisions{val}/></w:settings>"#);
        let b = zip_of(&parts_with(&p(""), &[("settings.xml", "settings", xml)]));
        assert_eq!(
            look(&b).tracked_changes.track_revisions_enabled,
            on,
            "{val}"
        );
    }
}

#[test]
fn text_boxes_and_fallbacks_are_not_mistaken_for_the_paragraph() {
    let inner = |id| {
        format!(
            "<w:txbxContent>{}</w:txbxContent>",
            p(&ins(id, "Ann", "box"))
        )
    };
    let body = p(&format!(
        r#"{}<w:r><mc:AlternateContent><mc:Choice Requires="wps"><w:drawing>{}</w:drawing></mc:Choice><mc:Fallback><w:pict>{}</w:pict></mc:Fallback></mc:AlternateContent></w:r>{}"#,
        t("ab"),
        inner(1),
        inner(1),
        ins(2, "Ann", "cd")
    ));
    let b = doc(&body);
    let d = look(&b);
    // Both copies are counted, as before; the revision is listed once.
    assert_eq!(d.tracked_changes.insertions_count, 3);
    let ids: Vec<_> = d
        .tracked_changes
        .revisions
        .iter()
        .map(|r| (r.id.as_str(), r.location.char_offset))
        .collect();
    assert_eq!(ids, [("1", None), ("2", Some(2))]);
    // Settling it settles both copies.
    let out = run(
        &b,
        json!({ "op": "docx_reject_revisions", "revision_ids": ["1"] }),
    )
    .unwrap();
    assert_eq!(look(&out).tracked_changes.insertions_count, 1);
    assert!(!entry_text(&out, DOC).contains("box"));
}

#[test]
fn long_lists_are_cut_and_say_so() {
    let many: String = (0..MAX_TRACKED_REVISIONS as u32 + 5)
        .map(|n| ins(n, if n % 2 == 0 { "Ann" } else { "Bob" }, "x"))
        .collect();
    let d = look(&doc(&p(&many)));
    let c = &d.tracked_changes;
    assert_eq!(c.revisions.len(), MAX_TRACKED_REVISIONS);
    assert!(c.revisions_truncated);
    assert_eq!(c.insertions_count, MAX_TRACKED_REVISIONS + 5);
    assert_eq!(c.authors, ["Ann", "Bob"]);
}

#[test]
fn old_json_still_reads() {
    let old = json!({ "insertions_count": 1, "deletions_count": 0, "moves_count": 0, "formatting_changes_count": 0, "authors": ["A"] });
    let c: pill_office::TrackedChangesSummary = serde_json::from_value(old).unwrap();
    assert!(c.revisions.is_empty() && !c.track_revisions_enabled);
    let old = json!({ "id": "1", "author": null, "initials": null, "date": null, "text": "hi" });
    let c: pill_office::Comment = serde_json::from_value(old).unwrap();
    assert!(!c.resolved && c.anchor.is_none());
}

// -- comments, read -----------------------------------------------------------

const W14: &str = "http://schemas.microsoft.com/office/word/2010/wordml";
const W15: &str = "http://schemas.microsoft.com/office/word/2012/wordml";

fn comments(list: &[(&str, &str, &str)]) -> String {
    let all: String = list
        .iter()
        .map(|(id, para, text)| {
            let key = if para.is_empty() {
                String::new()
            } else {
                format!(r#" w14:paraId="{para}""#)
            };
            format!(
                r#"<w:comment w:id="{id}" w:author="Dana"><w:p{key}>{}</w:p></w:comment>"#,
                t(text)
            )
        })
        .collect();
    format!(r#"<w:comments xmlns:w="{W}" xmlns:w14="{W14}">{all}</w:comments>"#)
}

fn anchored(id: &str, inner: &str) -> String {
    format!(
        r#"<w:commentRangeStart w:id="{id}"/>{inner}<w:commentRangeEnd w:id="{id}"/><w:r><w:commentReference w:id="{id}"/></w:r>"#
    )
}

fn anchor(d: &DocumentSummary, id: &str) -> CommentAnchor {
    let c = d.comments.iter().find(|c| c.id == id).unwrap();
    c.anchor
        .clone()
        .unwrap_or_else(|| panic!("{id} has no anchor"))
}

#[test]
fn comments_have_places_threads_and_states() {
    let body = format!(
        r#"{}{}<w:tbl><w:tblPr/><w:tr><w:tc>{}</w:tc><w:tc>{}{}</w:tc></w:tr></w:tbl><w:commentRangeStart w:id="5"/>{}{}<w:commentRangeEnd w:id="5"/>"#,
        p(&format!(
            "{}{}{}",
            t("See "),
            anchored("1", &format!("{}{}", t("the "), ins(9, "Ann", "clause"))),
            r#"<w:r><w:commentReference w:id="2"/></w:r>"#
        )),
        p(&format!(
            r#"{}<w:commentRangeStart w:id="3"/>{}"#,
            t("aa"),
            t("bb")
        )),
        p(&t("x")),
        p(&t("y")),
        p(&format!(
            r#"{}<w:commentRangeEnd w:id="3"/><w:r><w:commentReference w:id="3"/></w:r>{}"#,
            t("zz"),
            anchored("4", &t("cell"))
        )),
        p(&t("first")),
        p(&t("second")),
    );
    let ex = format!(
        r#"<w15:commentsEx xmlns:w15="{W15}"><w15:commentEx w15:paraId="0000000A" w15:done="1"/><w15:commentEx w15:paraId="0000000B" w15:paraIdParent="0000000a" w15:done="0"/></w15:commentsEx>"#
    );
    let list = comments(&[
        ("1", "0000000A", "root"),
        ("2", "0000000b", "reply"),
        ("3", "", "long"),
        ("4", "0000000D", "in a cell"),
        ("5", "", "between"),
        ("6", "", "lost"),
    ]);
    let mut parts = parts_with(
        &body,
        &[
            ("comments.xml", "comments", list),
            ("commentsExtended.xml", "PLACEHOLDER", ex),
        ],
    );
    for (name, data) in &mut parts {
        if name == "word/_rels/document.xml.rels" {
            let s = String::from_utf8(data.clone()).unwrap();
            let own = s
                .split('"')
                .find(|x| x.ends_with("/PLACEHOLDER"))
                .unwrap()
                .to_string();
            *data = s
                .replace(
                    &own,
                    "http://schemas.microsoft.com/office/2011/relationships/commentsExtended",
                )
                .into_bytes();
        }
    }
    let d = look(&zip_of(&parts));
    let state: Vec<_> = d
        .comments
        .iter()
        .map(|c| (c.id.as_str(), c.parent_id.as_deref(), c.resolved))
        .collect();
    assert_eq!(
        state,
        [
            ("1", None, true),
            ("2", Some("1"), false),
            ("3", None, false),
            ("4", None, false),
            ("5", None, false),
            ("6", None, false)
        ]
    );

    let a = anchor(&d, "1");
    assert_eq!(
        (
            a.block_index,
            a.start,
            a.end,
            a.end_block_index,
            a.quoted_text.as_str()
        ),
        (0, 4, 14, None, "the clause")
    );
    // A reply with only a reference: a point.
    let a = anchor(&d, "2");
    assert_eq!(
        (a.block_index, a.start, a.end, a.quoted_text.as_str()),
        (0, 14, 14, "")
    );
    // Across blocks, into a cell.
    let a = anchor(&d, "3");
    assert_eq!(
        (a.block_index, a.start, a.end, a.end_block_index),
        (1, 2, 2, Some(2))
    );
    assert_eq!(a.quoted_text, "bb\nx\ny\nzz");
    let a = anchor(&d, "4");
    assert_eq!(
        (
            a.block_index,
            a.row,
            a.col,
            a.para_index,
            a.start,
            a.end,
            a.quoted_text.as_str()
        ),
        (2, Some(0), Some(1), Some(1), 2, 6, "cell")
    );
    // A range opened and closed between paragraphs.
    let a = anchor(&d, "5");
    assert_eq!(
        (
            a.block_index,
            a.start,
            a.end,
            a.end_block_index,
            a.quoted_text.as_str()
        ),
        (3, 0, 6, Some(4), "first\nsecond")
    );
    assert!(d.comments[5].anchor.is_none());
}

#[test]
fn quoted_text_is_bounded() {
    let long = "é".repeat(MAX_QUOTED_CHARS + 10);
    let b = zip_of(&parts_with(
        &p(&anchored("1", &t(&long))),
        &[("comments.xml", "comments", comments(&[("1", "", "x")]))],
    ));
    let a = anchor(&look(&b), "1");
    assert_eq!(
        (a.end, a.quoted_text.chars().count()),
        (MAX_QUOTED_CHARS + 10, MAX_QUOTED_CHARS)
    );
}

// -- accepting and rejecting ------------------------------------------------------

#[test]
fn revisions_are_accepted_and_rejected_in_place() {
    let line = format!(
        "{}{}{}{}",
        t("Pay "),
        del(1, "Ann", "30 "),
        ins(2, "Bob", "45 "),
        t("days")
    );
    let before = doc(&format!("{}{}", p(&line), p(&t("Kept"))));
    let yes = run(&before, accept_all()).unwrap();
    assert_eq!(
        body(&yes),
        format!(
            "{}{}",
            p(&format!("{}{}{}", t("Pay "), t("45 "), t("days"))),
            p(&t("Kept"))
        )
    );
    // Rejecting gives struck text back with its formatting and spacing.
    let no = run(&before, reject_all()).unwrap();
    let back = r#"<w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">30 </w:t></w:r>"#;
    assert_eq!(
        body(&no),
        format!(
            "{}{}",
            p(&format!("{}{back}{}", t("Pay "), t("days"))),
            p(&t("Kept"))
        )
    );
    // One author's, or one revision; the rest stays as written.
    let ann = run(
        &before,
        json!({ "op": "docx_accept_revisions", "author": "Ann" }),
    )
    .unwrap();
    assert_eq!(body(&ann), body(&before).replace(&del(1, "Ann", "30 "), ""));
    let one = run(
        &before,
        json!({ "op": "docx_reject_revisions", "revision_ids": ["2"] }),
    )
    .unwrap();
    assert_eq!(body(&one), body(&before).replace(&ins(2, "Bob", "45 "), ""));
    for name in entry_names(&before) {
        if name != DOC {
            assert_eq!(raw_entry(&before, &name), raw_entry(&yes, &name), "{name}");
        }
    }
}

#[test]
fn what_to_settle_must_be_said_and_be_there() {
    let b = doc(&p(&format!("{}{}", ins(1, "Ann", "a"), ins(2, "Bob", "b"))));
    for (op, want) in [
        (json!({}), "precondition"),
        (json!({ "revision_ids": [] }), "precondition"),
        (json!({ "author": " " }), "precondition"),
        (json!({ "all": true, "author": "Ann" }), "precondition"),
        (
            json!({ "all": true, "revision_ids": ["1"] }),
            "precondition",
        ),
        (json!({ "revision_ids": ["1", "7"] }), "not_found"),
        (json!({ "author": "Cy" }), "not_found"),
        (
            json!({ "revision_ids": ["1"], "author": "Bob" }),
            "precondition",
        ),
    ] {
        for name in ["docx_accept_revisions", "docx_reject_revisions"] {
            let mut o = op.clone();
            o["op"] = json!(name);
            assert_eq!(code(&run(&b, o).unwrap_err()), want, "{name} {op}");
        }
    }
    let batch: OperationBatch = serde_json::from_value(
        json!({ "ops": [{ "op": "docx_accept_revisions", "revision_ids": ["7"] }] }),
    )
    .unwrap();
    let refused = apply_operations(&b, &batch).unwrap_err();
    assert_eq!(
        (refused.code, refused.op_index),
        (RefusalCode::TargetNotFound, Some(0))
    );
    // Nothing tracked: accepting all changes nothing.
    let plain = doc(&p(&t("a")));
    assert_eq!(run(&plain, accept_all()).unwrap(), plain);
}

#[test]
fn nested_revisions_settle_alone_or_together() {
    let nested = format!(
        r#"<w:ins w:id="1" w:author="Ann">{}<w:del w:id="2" w:author="Bob"><w:r><w:delText>bad</w:delText></w:r></w:del></w:ins>"#,
        t("good")
    );
    let b = doc(&p(&format!("{}{nested}", t("x"))));
    assert_eq!(
        body(&run(&b, accept_all()).unwrap()),
        p(&format!("{}{}", t("x"), t("good")))
    );
    assert_eq!(texts(&run(&b, reject_all()).unwrap()), ["x"]);
    let outer = run(
        &b,
        json!({ "op": "docx_accept_revisions", "revision_ids": ["1"] }),
    )
    .unwrap();
    assert!(
        body(&outer).contains(r#"<w:del w:id="2" w:author="Bob"><w:r><w:delText>bad"#)
            && !body(&outer).contains("w:ins")
    );
    let inner = run(
        &b,
        json!({ "op": "docx_reject_revisions", "revision_ids": ["2"] }),
    )
    .unwrap();
    assert!(
        body(&inner).contains(r#"<w:r><w:t>bad</w:t></w:r></w:ins>"#),
        "{}",
        body(&inner)
    );
    // Undoing the inner of two deletions leaves the text struck.
    let twice = r#"<w:del w:id="1" w:author="Ann"><w:del w:id="2" w:author="Bob"><w:r><w:delText>z</w:delText></w:r></w:del></w:del>"#;
    let out = run(
        &doc(&p(twice)),
        json!({ "op": "docx_reject_revisions", "revision_ids": ["2"] }),
    )
    .unwrap();
    assert_eq!(
        body(&out),
        p(r#"<w:del w:id="1" w:author="Ann"><w:r><w:delText>z</w:delText></w:r></w:del>"#)
    );
}

#[test]
fn rejected_formatting_goes_back_and_keeps_what_was_not_recorded() {
    let a = r#"w:author="Ann""#;
    let body_xml = format!(
        r#"<w:p><w:pPr><w:jc w:val="center"/><w:rPr><w:ins w:id="1" w:author="Bob"/><w:b/><w:rPrChange w:id="2" {a}><w:rPr><w:i/></w:rPr></w:rPrChange></w:rPr><w:sectPr><w:headerReference w:type="default" r:id="rId9"/><w:cols w:num="2"/><w:sectPrChange w:id="3" {a}><w:sectPr><w:cols w:num="1"/></w:sectPr></w:sectPrChange></w:sectPr><w:pPrChange w:id="4" {a}><w:pPr><w:jc w:val="left"/></w:pPr></w:pPrChange></w:pPr><w:r><w:rPr><w:b/><w:rPrChange w:id="5" {a}><w:rPr/></w:rPrChange></w:rPr><w:t>x</w:t></w:r></w:p>{}"#,
        p(&t("y"))
    );
    let b = doc(&body_xml);
    let no = run(
        &b,
        json!({ "op": "docx_reject_revisions", "author": "Ann" }),
    )
    .unwrap();
    assert_eq!(
        body(&no),
        format!(
            r#"<w:p><w:pPr><w:jc w:val="left"/><w:rPr><w:ins w:id="1" w:author="Bob"/><w:i/></w:rPr><w:sectPr><w:headerReference w:type="default" r:id="rId9"/><w:cols w:num="1"/></w:sectPr></w:pPr><w:r><w:t>x</w:t></w:r></w:p>{}"#,
            p(&t("y"))
        )
    );
    let yes = run(
        &b,
        json!({ "op": "docx_accept_revisions", "author": "Ann" }),
    )
    .unwrap();
    assert_eq!(
        body(&yes),
        format!(
            r#"<w:p><w:pPr><w:jc w:val="center"/><w:rPr><w:ins w:id="1" w:author="Bob"/><w:b/></w:rPr><w:sectPr><w:headerReference w:type="default" r:id="rId9"/><w:cols w:num="2"/></w:sectPr></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t>x</w:t></w:r></w:p>{}"#,
            p(&t("y"))
        )
    );
    // Properties with nothing recorded before them go.
    let bare = format!(
        r#"<w:p><w:pPr><w:jc w:val="center"/><w:pPrChange w:id="1" {a}/></w:pPr>{}</w:p>"#,
        t("x")
    );
    assert_eq!(body(&run(&doc(&bare), reject_all()).unwrap()), p(&t("x")));
    // A list put on, then taken back off.
    let list = format!(
        r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/><w:ins w:id="1" {a}/></w:numPr></w:pPr>{}</w:p>"#,
        t("x")
    );
    assert_eq!(body(&run(&doc(&list), reject_all()).unwrap()), p(&t("x")));
    assert!(body(&run(&doc(&list), accept_all()).unwrap())
        .contains(r#"<w:numId w:val="1"/></w:numPr>"#));
}

#[test]
fn table_revisions_settle() {
    let a = r#"w:author="Ann""#;
    let row = |pr: &str, cells: &str| format!("<w:tr>{pr}{cells}</w:tr>");
    let cell = |pr: &str, text: &str| format!("<w:tc>{pr}{}</w:tc>", p(&t(text)));
    let table = |rows: &str| format!("<w:tbl><w:tblPr/>{rows}</w:tbl>{}", p(""));
    let ins_row = format!(r#"<w:trPr><w:ins w:id="1" {a}/></w:trPr>"#);
    let del_row = format!(r#"<w:trPr><w:del w:id="2" {a}/></w:trPr>"#);
    let b = doc(&table(
        &[
            row("", &cell("", "a")),
            row(&ins_row, &cell("", "b")),
            row(&del_row, &cell("", "c")),
        ]
        .concat(),
    ));
    assert_eq!(texts(&run(&b, accept_all()).unwrap())[0], "a\nb");
    assert_eq!(texts(&run(&b, reject_all()).unwrap())[0], "a\nc");
    let cells = [
        cell("", "a"),
        cell(
            &format!(r#"<w:tcPr><w:cellIns w:id="1" {a}/></w:tcPr>"#),
            "b",
        ),
        cell(
            &format!(r#"<w:tcPr><w:cellDel w:id="2" {a}/></w:tcPr>"#),
            "c",
        ),
    ]
    .concat();
    let b = doc(&table(&row("", &cells)));
    assert_eq!(texts(&run(&b, accept_all()).unwrap())[0], "a\tb");
    assert_eq!(texts(&run(&b, reject_all()).unwrap())[0], "a\tc");
    // The only row, or cell, stays: refused.
    for rows in [
        row(&del_row, &cell("", "a")),
        row(
            "",
            &cell(
                &format!(r#"<w:tcPr><w:cellDel w:id="2" {a}/></w:tcPr>"#),
                "c",
            ),
        ),
    ] {
        let b = doc(&table(&rows));
        assert_eq!(code(&run(&b, accept_all()).unwrap_err()), "unsupported");
        assert!(run(&b, reject_all()).is_ok());
    }
    // A merge would lose its first cell.
    let merge = |v: &str| format!(r#"<w:tcPr><w:vMerge{v}/></w:tcPr>"#);
    let b = doc(&table(
        &[
            row(&del_row, &cell(&merge(r#" w:val="restart""#), "a")),
            row("", &cell(&merge(""), "")),
        ]
        .concat(),
    ));
    assert_eq!(code(&run(&b, accept_all()).unwrap_err()), "unsupported");
    // Grids and table formatting.
    let grid = format!(
        r#"<w:tbl><w:tblPr><w:tblW w:w="5"/><w:tblPrChange w:id="1" {a}><w:tblPr/></w:tblPrChange></w:tblPr><w:tblGrid><w:gridCol w:w="2"/><w:tblGridChange w:id="2"><w:tblGrid><w:gridCol w:w="1"/></w:tblGrid></w:tblGridChange></w:tblGrid>{}</w:tbl>{}"#,
        row("", &cell("", "a")),
        p("")
    );
    let out = body(&run(&doc(&grid), reject_all()).unwrap());
    assert!(
        out.starts_with(r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="1"/></w:tblGrid>"#),
        "{out}"
    );
    let out = body(&run(&doc(&grid), accept_all()).unwrap());
    assert!(out.starts_with(r#"<w:tbl><w:tblPr><w:tblW w:w="5"/></w:tblPr><w:tblGrid><w:gridCol w:w="2"/></w:tblGrid>"#), "{out}");
}

#[test]
fn a_paragraph_whose_mark_goes_joins_the_next() {
    let next = r#"<w:p w14:paraId="0000000B"><w:pPr><w:jc w:val="right"/></w:pPr><w:r><w:t>two</w:t></w:r></w:p>"#;
    let last = p(&t("three"));
    let b = doc(&format!("{}{next}{last}", marked("del", 1, &t("one "))));
    let out = run(&b, accept_all()).unwrap();
    // It has text: it keeps its own formatting.
    assert_eq!(
        body(&out),
        format!(
            r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr>{}<w:r><w:t>two</w:t></w:r></w:p>{last}"#,
            t("one ")
        )
    );
    assert_eq!(
        body(&run(&b, reject_all()).unwrap()),
        format!(
            r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr>{}</w:p>{next}{last}"#,
            t("one ")
        )
    );
    // Wholly deleted, it goes, and the next keeps its own.
    let b = doc(&format!(
        "{}{next}{last}",
        marked("del", 1, &del(2, "Ann", "one"))
    ));
    let out = run(&b, accept_all()).unwrap();
    assert_eq!(body(&out), format!("{next}{last}"));
    // Three in a row, and a wholly inserted one undone.
    let b = doc(&format!(
        "{}{}{}{last}",
        marked("del", 1, &t("a")),
        marked("del", 2, &t("b")),
        marked("ins", 3, &ins(4, "Ann", "new"))
    ));
    assert_eq!(texts(&run(&b, accept_all()).unwrap()), ["abnew", "three"]);
    assert_eq!(texts(&run(&b, reject_all()).unwrap()), ["a", "b", "three"]);
    // Later operations count the blocks that are left.
    let out = run(&b, json!([accept_all(), { "op": "docx_replace_text_range", "block_index": 1, "start": 0, "end": 5, "expect_text": "three", "new_text": "last" }])).unwrap();
    assert_eq!(texts(&out), ["abnew", "last"]);
}

#[test]
fn a_mark_with_nothing_to_join_is_refused_or_goes_with_its_paragraph() {
    // Text left and no paragraph after it.
    for after in [
        "",
        "<w:tbl><w:tblPr/><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl><w:p/>",
    ] {
        let b = doc(&format!(
            "{}{}{after}",
            p(&t("a")),
            marked("del", 1, &t("b"))
        ));
        let err = run(&b, accept_all()).unwrap_err();
        assert_eq!(code(&err), "unsupported", "{err}");
    }
    // Nothing left: the paragraph goes.
    let b = doc(&format!(
        "{}{}",
        p(&t("a")),
        marked("ins", 1, &ins(2, "Ann", "b"))
    ));
    assert_eq!(body(&run(&b, reject_all()).unwrap()), p(&t("a")));
    // Between two tables it keeps them apart, unless it was put there.
    let tbl = "<w:tbl><w:tblPr/><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl>";
    let b = doc(&format!("{tbl}{}{tbl}<w:p/>", marked("del", 1, "")));
    assert_eq!(look(&run(&b, accept_all()).unwrap()).blocks.len(), 4);
    let b = doc(&format!("{tbl}{}{tbl}<w:p/>", marked("ins", 1, "")));
    assert_eq!(look(&run(&b, reject_all()).unwrap()).blocks.len(), 3);
    // The one paragraph a cell must have stays, empty.
    let cell = format!(
        "<w:tbl><w:tblPr/><w:tr><w:tc>{}</w:tc></w:tr></w:tbl><w:p/>",
        marked("del", 1, &del(2, "Ann", "b"))
    );
    let out = body(&run(&doc(&cell), accept_all()).unwrap());
    assert!(
        out.contains(r#"<w:tc><w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr></w:p></w:tc>"#),
        "{out}"
    );
    // A section break is not dropped with a mark.
    let sect = r#"<w:p><w:pPr><w:rPr><w:del w:id="1" w:author="A"/></w:rPr><w:sectPr/></w:pPr></w:p><w:p/>"#;
    assert_eq!(
        code(&run(&doc(sect), accept_all()).unwrap_err()),
        "unsupported"
    );
    let into = format!(
        "{}<w:p><w:pPr><w:sectPr/></w:pPr></w:p><w:p/>",
        marked("del", 1, &t("a"))
    );
    assert_eq!(
        code(&run(&doc(&into), accept_all()).unwrap_err()),
        "unsupported"
    );
}

/// The names of what stands directly in the body or a cell but may not.
fn strays(bytes: &[u8]) -> Vec<String> {
    let xml = entry_text(bytes, DOC);
    let mut open: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for tag in xml.split('<').skip(1) {
        let name = tag.split([' ', '>', '/']).next().unwrap().to_string();
        if tag.starts_with('/') {
            open.pop();
            continue;
        }
        let within = open.last().map_or("", String::as_str);
        if matches!(within, "w:body" | "w:tc")
            && matches!(name.as_str(), "w:r" | "w:hyperlink" | "w:t")
        {
            out.push(format!("{name} in {within}"));
        }
        if !tag.split('>').next().unwrap().ends_with('/') {
            open.push(name);
        }
    }
    out
}

#[test]
fn a_paragraph_that_goes_leaves_only_range_markers_behind() {
    let bare = r#"<w:r><w:rPr><w:rtl w:val="0"/></w:rPr></w:r>"#;
    let link = r#"<w:hyperlink r:id="rId1"><w:bookmarkStart w:id="7" w:name="b"/></w:hyperlink>"#;
    let end = r#"<w:bookmarkEnd w:id="7"/>"#;
    let start = r#"<w:bookmarkStart w:id="7" w:name="b"/>"#;
    let tbl = "<w:tbl><w:tblPr/><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl><w:p/>";
    let cell =
        |inner: &str| format!("<w:tbl><w:tblPr/><w:tr><w:tc>{inner}</w:tc></w:tr></w:tbl><w:p/>");
    let kept = p(&t("kept"));
    for (left, stays) in [
        (bare.to_string(), String::new()),
        (format!("{link}{end}"), format!("{start}{end}")),
        (format!("{bare}{link}{bare}{end}"), format!("{start}{end}")),
    ] {
        for (mark, content, op) in [
            ("del", del(2, "Ann", "gone"), accept_all()),
            ("ins", ins(2, "Ann", "gone"), reject_all()),
        ] {
            let gone = marked(mark, 1, &format!("{content}{left}"));
            for (before, want) in [
                (format!("{kept}{gone}"), format!("{kept}{stays}")),
                (format!("{kept}{gone}{tbl}"), format!("{kept}{stays}{tbl}")),
                (
                    cell(&format!("{kept}{gone}")),
                    cell(&format!("{kept}{stays}")),
                ),
            ] {
                let out = run(&doc(&before), op.clone()).unwrap();
                assert_eq!(strays(&out), Vec::<String>::new(), "{before}");
                assert_eq!(body(&out), want, "{before}");
            }
        }
    }
    // As our own tracked deletion leaves it.
    let line = p(&format!("{bare}{}{link}{end}", t("last")));
    let b = doc(&format!("{kept}{line}"));
    let op = json!({ "op": "docx_delete_paragraph", "block_index": 1, "expect_text": "last" });
    let out = run(&b, json!([tracked(&op), accept_all()])).unwrap();
    assert_eq!(body(&out), format!("{kept}{start}{end}"));
}

#[test]
fn a_joined_paragraph_does_not_take_on_the_first_ones_mark() {
    // Bob inserts "one¶"; Ann deletes that mark.
    let first = format!(
        r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/><w:rPr><w:ins w:id="1" w:author="Bob"/><w:del w:id="2" w:author="Ann"/></w:rPr></w:pPr>{}</w:p>"#,
        ins(3, "Bob", "one ")
    );
    let by = |op: &str, who: &str| json!({ "op": op, "author": who });
    let b = doc(&format!("{first}{}{}", p(&t("two")), p(&t("three"))));
    let joined = run(&b, by("docx_accept_revisions", "Ann")).unwrap();
    assert_eq!(texts(&joined), ["one two", "three"]);
    assert_eq!(
        look(&joined).tracked_changes.revisions.len(),
        1,
        "Bob's text alone"
    );
    assert!(body(&joined).contains(r#"<w:pStyle w:val="Heading1"/>"#));
    let out = run(&joined, by("docx_reject_revisions", "Bob")).unwrap();
    assert_eq!(texts(&out), ["two", "three"]);
    // Through a chain of such marks.
    let second = first
        .replace("one ", "and ")
        .replace(r#"w:id="1""#, r#"w:id="4""#);
    let b = doc(&format!(
        "{first}{second}{}{}",
        p(&t("two")),
        p(&t("three"))
    ));
    let joined = run(&b, by("docx_accept_revisions", "Ann")).unwrap();
    assert_eq!(texts(&joined), ["one and two", "three"]);
    let out = run(&joined, by("docx_reject_revisions", "Bob")).unwrap();
    assert_eq!(texts(&out), ["two", "three"]);
}

#[test]
fn a_rejected_move_gives_struck_text_back() {
    let moved = r#"<w:moveFrom w:id="1" w:author="Ann"><w:r><w:delText xml:space="preserve">a </w:delText><w:delInstrText>PAGE</w:delInstrText></w:r></w:moveFrom>"#;
    let b = doc(&p(moved));
    assert_eq!(
        body(&run(&b, reject_all()).unwrap()),
        p(r#"<w:r><w:t xml:space="preserve">a </w:t><w:instrText>PAGE</w:instrText></w:r>"#)
    );
    assert_eq!(body(&run(&b, accept_all()).unwrap()), p(""));
}

#[test]
fn removed_text_leaves_no_half_of_a_range_or_field() {
    let half = format!(
        r#"{}<w:del w:id="1" w:author="A"><w:bookmarkStart w:id="7" w:name="b"/><w:bookmarkStart w:id="8" w:name="c"/><w:r><w:delText>x</w:delText></w:r><w:bookmarkEnd w:id="8"/></w:del>{}<w:bookmarkEnd w:id="7"/>"#,
        t("a"),
        t("b")
    );
    let out = body(&run(&doc(&p(&half)), accept_all()).unwrap());
    assert_eq!(
        out,
        p(&format!(
            r#"{}<w:bookmarkStart w:id="7" w:name="b"/>{}<w:bookmarkEnd w:id="7"/>"#,
            t("a"),
            t("b")
        ))
    );
    let field = r#"<w:del w:id="1" w:author="A"><w:r><w:fldChar w:fldCharType="begin"/></w:r></w:del><w:del w:id="2" w:author="A"><w:r><w:delInstrText>PAGE</w:delInstrText></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:del>"#;
    let b = doc(&p(field));
    assert_eq!(
        code(
            &run(
                &b,
                json!({ "op": "docx_accept_revisions", "revision_ids": ["1"] })
            )
            .unwrap_err()
        ),
        "unsupported"
    );
    assert_eq!(body(&run(&b, accept_all()).unwrap()), p(""));
    assert!(body(&run(&b, reject_all()).unwrap()).contains("<w:instrText>PAGE</w:instrText>"));
}

#[test]
fn locked_content_is_not_rejected_into() {
    let b = doc(&format!(
        r#"<w:sdt><w:sdtPr><w:lock w:val="contentLocked"/></w:sdtPr><w:sdtContent>{}</w:sdtContent></w:sdt>"#,
        p(&format!("{}{}", t("a"), ins(1, "Ann", "b")))
    ));
    assert_eq!(code(&run(&b, reject_all()).unwrap_err()), "unsupported");
    assert_eq!(texts(&run(&b, accept_all()).unwrap()), ["ab"]);
}

// -- edits written as revisions ------------------------------------------------------

const BY: &str = r#"w:author="Pill" w:date="2026-03-04T05:06:07Z""#;

/// The op, tracked.
fn tracked(op: &Value) -> Value {
    let mut o = op.clone();
    o["track_changes"] = json!(true);
    o["date"] = json!("2026-03-04T05:06:07Z");
    o
}

#[test]
fn a_tracked_edit_undone_is_the_original_and_done_is_the_plain_edit() {
    let cell = |inner: &str| format!("<w:tc>{inner}</w:tc>");
    let body_xml = format!(
        r#"{}<w:p><w:pPr><w:jc w:val="both"/></w:pPr><w:bookmarkStart w:id="4" w:name="i"/><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">Revenue grew </w:t></w:r><w:proofErr w:type="spellStart"/><w:r><w:t>12%.</w:t></w:r><w:bookmarkEnd w:id="4"/></w:p><w:p/><w:tbl><w:tblPr/><w:tr>{}{}</w:tr></w:tbl>{}"#,
        p(&t("Title")),
        cell(&p(&t("Gulf"))),
        cell(&format!("{}{}", p(&t("one")), p(&t("two")))),
        p(&t("End")),
    );
    let before = doc(&body_xml);
    for op in [
        json!({ "op": "docx_replace_paragraph", "block_index": 1, "expect_text": "Revenue grew 12%.", "new_text": "Flat\tyear" }),
        json!({ "op": "docx_replace_text_range", "block_index": 1, "start": 8, "end": 15, "expect_text": "grew 12", "new_text": "rose 15" }),
        json!({ "op": "docx_replace_text_range", "block_index": 1, "start": 8, "end": 13, "expect_text": "grew ", "new_text": "" }),
        json!({ "op": "docx_replace_text_range", "block_index": 0, "start": 2, "end": 2, "expect_text": "", "new_text": "\n" }),
        json!({ "op": "docx_replace_text_range", "block_index": 0, "start": 0, "end": 0, "expect_text": "", "new_text": "The " }),
        json!({ "op": "docx_replace_text_range", "block_index": 2, "start": 0, "end": 0, "expect_text": "", "new_text": "Filled" }),
        json!({ "op": "docx_insert_paragraph_after", "block_index": 0, "text": "New" }),
        json!({ "op": "docx_insert_paragraph_after", "text": "مرحبا" }),
        json!({ "op": "docx_insert_paragraph_after", "block_index": 4, "text": "Last" }),
        json!({ "op": "docx_delete_paragraph", "block_index": 0, "expect_text": "Title" }),
        json!({ "op": "docx_delete_paragraph", "block_index": 1, "expect_text": "Revenue grew 12%." }),
        json!({ "op": "docx_set_table_cell_text", "block_index": 3, "row": 0, "col": 0, "expect_text": "Gulf", "new_text": "GCC\n\nregion" }),
        json!({ "op": "docx_set_table_cell_text", "block_index": 3, "row": 0, "col": 1, "expect_text": "one\ntwo", "new_text": "one" }),
        json!({ "op": "docx_set_table_cell_text", "block_index": 3, "row": 0, "col": 1, "expect_text": "one\ntwo", "new_text": "" }),
        json!({ "op": "docx_replace_table_cell_text_range", "block_index": 3, "row": 0, "col": 1, "para_index": 1, "start": 1, "end": 3, "expect_text": "wo", "new_text": "en" }),
    ] {
        let plain = run(&before, op.clone()).unwrap();
        let made = run(&before, tracked(&op)).unwrap();
        let d = look(&made);
        assert!(!d.tracked_changes.revisions.is_empty(), "{op}");
        assert_eq!(d.tracked_changes.authors, ["Pill"]);
        let mut ids: Vec<_> = d
            .tracked_changes
            .revisions
            .iter()
            .map(|r| r.id.clone())
            .collect();
        ids.sort();
        ids.dedup();
        assert_eq!(
            ids.len(),
            d.tracked_changes.revisions.len(),
            "unique ids: {op}"
        );
        assert!(
            !ids.contains(&"4".to_string()),
            "a bookmark's id is not reused"
        );
        assert_eq!(
            texts(&run(&made, reject_all()).unwrap()),
            texts(&before),
            "undone: {op}"
        );
        assert_eq!(
            texts(&run(&made, accept_all()).unwrap()),
            texts(&plain),
            "done: {op}"
        );
    }
}

#[test]
fn tracked_edits_strike_and_insert_run_by_run() {
    let b = doc(&p(
        r#"<w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">Pay in </w:t></w:r><w:r><w:rPr><w:i/></w:rPr><w:t>30 days</w:t></w:r>"#,
    ));
    let out = run(&b, tracked(&json!({ "op": "docx_replace_text_range", "block_index": 0, "start": 4, "end": 9, "expect_text": "in 30", "new_text": "within 45" }))).unwrap();
    let rb = "<w:rPr><w:b/></w:rPr>";
    let ri = "<w:rPr><w:i/></w:rPr>";
    assert_eq!(
        body(&out),
        p(&format!(
            r#"<w:r>{rb}<w:t xml:space="preserve">Pay </w:t></w:r><w:del w:id="1" {BY}><w:r>{rb}<w:delText xml:space="preserve">in </w:delText></w:r><w:r>{ri}<w:delText>30</w:delText></w:r></w:del><w:ins w:id="2" {BY}><w:r>{rb}<w:t>within 45</w:t></w:r></w:ins><w:r>{ri}<w:t xml:space="preserve"> days</w:t></w:r>"#
        ))
    );
    // A second edit elsewhere in the paragraph, by someone else.
    let again = run(&out, json!({ "op": "docx_replace_text_range", "block_index": 0, "start": 14, "end": 18, "expect_text": "days", "new_text": "", "track_changes": true, "author": "A & \"B\"" })).unwrap();
    assert!(
        body(&again).contains(r#"<w:del w:id="3" w:author="A &amp; &quot;B&quot;"><w:r>"#),
        "{}",
        body(&again)
    );
    assert_eq!(texts(&again), ["Pay within 45 "]);
    // Text already inserted is not rewritten here.
    let err = run(&out, tracked(&json!({ "op": "docx_replace_text_range", "block_index": 0, "start": 4, "end": 10, "expect_text": "within", "new_text": "x" }))).unwrap_err();
    assert_eq!(code(&err), "unsupported");
}

#[test]
fn a_tracked_edit_goes_where_a_plain_one_may_not() {
    // Beside a tracked mark, and after a tracked insertion ending the line.
    let b = doc(&format!(
        "{}{}",
        marked("ins", 1, &t("mark")),
        p(&ins(2, "Ann", "all new"))
    ));
    let range = |k: usize, at: usize| json!({ "op": "docx_replace_text_range", "block_index": k, "start": at, "end": at, "expect_text": "", "new_text": "!" });
    for (k, at) in [(0, 4), (1, 7)] {
        assert_eq!(code(&run(&b, range(k, at)).unwrap_err()), "unsupported");
        let out = run(&b, tracked(&range(k, at))).unwrap();
        assert!(texts(&out)[k].ends_with('!'));
    }
    assert_eq!(
        code(&run(&b, tracked(&range(1, 3))).unwrap_err()),
        "unsupported"
    );
    // A cell with revisions: its whole text only as revisions, and only
    // where they do not cover it.
    let tbl = format!(
        "<w:tbl><w:tblPr/><w:tr><w:tc>{}{}</w:tc></w:tr></w:tbl><w:p/>",
        p(&t("a")),
        p(&format!("{}{}", t("b"), del(1, "Ann", "c")))
    );
    let set = |new: &str| json!({ "op": "docx_set_table_cell_text", "block_index": 0, "row": 0, "col": 0, "expect_text": "a\nb", "new_text": new });
    assert_eq!(
        code(&run(&doc(&tbl), set("z\nb")).unwrap_err()),
        "unsupported"
    );
    assert_eq!(
        texts(&run(&doc(&tbl), tracked(&set("z\nb"))).unwrap())[0],
        "z\nb"
    );
}

#[test]
fn deleting_strikes_links_and_insertions_and_keeps_comments() {
    let line = p(&format!(
        r#"{}<w:hyperlink r:id="rId1">{}</w:hyperlink>{}{}<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>PAGE</w:instrText></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#,
        anchored("1", &t("a")),
        t("link"),
        ins(2, "Ann", "b"),
        del(3, "Ann", "c"),
    ));
    let b = doc(&format!("{}{line}{}", p(&t("top")), p(&t("next"))));
    let op = json!({ "op": "docx_delete_paragraph", "block_index": 1, "expect_text": "alinkb" });
    assert_eq!(code(&run(&b, op.clone()).unwrap_err()), "unsupported");
    let out = run(&b, tracked(&op)).unwrap();
    let xml = body(&out);
    assert_eq!(texts(&out), ["top", "", "next"]);
    assert!(
        xml.contains("<w:delInstrText>PAGE</w:delInstrText>")
            && xml.contains(r#"<w:r><w:commentReference w:id="1"/></w:r>"#)
    );
    assert!(xml.contains(r#"<w:hyperlink r:id="rId1"><w:del w:id="#) && !xml.contains("<w:t>a"));
    assert_eq!(look(&out).tracked_changes.deletions_count, 6);
    assert_eq!(
        texts(
            &run(
                &out,
                json!({ "op": "docx_reject_revisions", "author": "Pill" })
            )
            .unwrap()
        ),
        texts(&b)
    );
    // What cannot be struck is refused.
    for inner in [
        r#"<m:oMath><m:r><m:t>x</m:t></m:r></m:oMath>"#,
        r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r>"#,
    ] {
        let b = doc(&format!("{}{}", p(inner), p("")));
        let hash =
            pill_office::target_hash(&b, &pill_office::Target::Block { block_index: 0 }).unwrap();
        let err = run(
            &b,
            tracked(
                &json!({ "op": "docx_delete_paragraph", "block_index": 0, "expected_hash": hash }),
            ),
        )
        .unwrap_err();
        assert_eq!(code(&err), "unsupported", "{inner}");
    }
}

#[test]
fn authors_and_dates_are_checked() {
    let b = doc(&p(&t("a")));
    let op = |more: Value| {
        let mut o = json!({ "op": "docx_replace_paragraph", "block_index": 0, "expect_text": "a", "new_text": "b", "track_changes": true });
        for (k, v) in more.as_object().unwrap() {
            o[k] = v.clone();
        }
        o
    };
    for date in [
        "2026-01-31T09:30:00Z",
        "2024-02-29T23:59:59",
        "2026-01-31T09:30:00.123+05:30",
        "2026-01-31T09:30:00+14:00",
        "2026-01-31T09:30:00-14:00",
    ] {
        assert!(run(&b, op(json!({ "date": date }))).is_ok(), "{date}");
    }
    for bad in [
        json!({ "date": "yesterday" }),
        json!({ "date": "2026-01-31" }),
        json!({ "date": "2026-02-29T00:00:00Z" }),
        json!({ "date": "2026-13-01T00:00:00Z" }),
        json!({ "date": "2026-01-31T24:30:00Z" }),
        json!({ "date": "2026-01-31T09:30:00z\"" }),
        json!({ "date": "2026-01-31T09:30:00+5" }),
        json!({ "date": "2026-01-31T09:30:00+14:01" }),
        json!({ "date": "2026-01-31T09:30:00-14:30" }),
        json!({ "date": "٢٠٢٦-01-31T09:30:00Z" }),
        json!({ "author": "  " }),
        json!({ "author": "a\u{1}" }),
        json!({ "author": "x".repeat(256) }),
        json!({ "track_changes": false, "author": "Ann" }),
    ] {
        assert_eq!(
            code(&run(&b, op(bad.clone())).unwrap_err()),
            "invalid",
            "{bad}"
        );
    }
    let err = run(&b, op(json!({ "expect_text": "z" }))).unwrap_err();
    assert_eq!(code(&err), "precondition");
    // No date given, none written: the engine reads no clock.
    assert!(!body(&run(&b, op(json!({}))).unwrap()).contains("w:date"));
}

#[test]
fn the_setting_is_turned_on_and_off_in_place() {
    let on = json!({ "op": "docx_set_track_revisions", "enabled": true });
    let off = json!({ "op": "docx_set_track_revisions", "enabled": false });
    let bare = doc(&p(""));
    assert_eq!(run(&bare, off.clone()).unwrap(), bare);
    let made = apply_patches(&bare, &ops(json!([on]))).unwrap();
    assert_eq!(made.added_parts, ["word/settings.xml"]);
    assert!(look(&made.bytes).tracked_changes.track_revisions_enabled);
    assert!(entry_text(&made.bytes, "[Content_Types].xml").contains(r#"PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml""#));
    let with = |inner: &str| {
        let xml = format!(r#"<w:settings xmlns:w="{W}">{inner}</w:settings>"#);
        zip_of(&parts_with(&p(""), &[("settings.xml", "settings", xml)]))
    };
    for (was, want) in [
        (
            r#"<w:zoom w:percent="90"/><w:defaultTabStop w:val="720"/>"#,
            r#"<w:zoom w:percent="90"/><w:trackRevisions/><w:defaultTabStop w:val="720"/>"#,
        ),
        (
            r#"<w:trackRevisions w:val="0"/><w:trackRevisions w:val="off"/>"#,
            "<w:trackRevisions/>",
        ),
        ("<w:compat/>", "<w:trackRevisions/><w:compat/>"),
    ] {
        let out = run(&with(was), on.clone()).unwrap();
        assert!(
            entry_text(&out, "word/settings.xml").contains(&format!(">{want}</w:settings>")),
            "{was}"
        );
        let back = run(&out, off.clone()).unwrap();
        assert!(!entry_text(&back, "word/settings.xml").contains("trackRevisions"));
    }
    let already = with("<w:trackRevisions/>");
    assert_eq!(run(&already, on).unwrap(), already);
}

// -- comments, written -------------------------------------------------------------

fn add(more: Value) -> Value {
    let mut o =
        json!({ "op": "docx_add_comment", "block_index": 0, "author": "Dana", "text": "Why?" });
    for (k, v) in more.as_object().unwrap() {
        o[k] = v.clone();
    }
    o
}

#[test]
fn a_first_comment_makes_its_part_and_lands_on_its_text() {
    let b = doc(&p(&format!("{}{}", t("Pay in 30 days"), t(" net"))));
    let made = apply_patches(&b, &ops(json!([add(json!({ "start": 7, "end": 9, "expect_text": "30", "initials": "D", "date": "2026-01-02T03:04:05Z", "text": "Why?\nSay <more>" }))]))).unwrap();
    assert_eq!(made.added_parts, ["word/comments.xml"]);
    let out = made.bytes;
    let mark = |id: u32| {
        format!(
            r#"<w:r><w:rPr><w:rStyle w:val="CommentReference"/></w:rPr><w:commentReference w:id="{id}"/></w:r>"#
        )
    };
    assert_eq!(
        body(&out),
        p(&format!(
            r#"<w:r><w:t xml:space="preserve">Pay in </w:t></w:r><w:commentRangeStart w:id="1"/><w:r><w:t>30</w:t></w:r><w:commentRangeEnd w:id="1"/>{}<w:r><w:t xml:space="preserve"> days</w:t></w:r>{}"#,
            mark(1),
            t(" net")
        ))
    );
    let xml = entry_text(&out, "word/comments.xml");
    assert!(xml.contains(r#"<w:comment w:id="1" w:author="Dana" w:date="2026-01-02T03:04:05Z" w:initials="D"><w:p><w:r><w:t>Why?</w:t></w:r></w:p><w:p w14:paraId="10000001"><w:r><w:t>Say &lt;more&gt;</w:t></w:r></w:p></w:comment>"#), "{xml}");
    let d = look(&out);
    assert_eq!(
        (
            d.comments[0].text.as_str(),
            d.comments[0].para_id.as_deref()
        ),
        ("Why?\nSay <more>", Some("10000001"))
    );
    let a = anchor(&d, "1");
    assert_eq!((a.start, a.end, a.quoted_text.as_str()), (7, 9, "30"));
    // The whole paragraph, across runs, on top of the first.
    let out = run(
        &out,
        json!([
            add(json!({})),
            add(json!({ "start": 10, "end": 16, "expect_text": "days n" }))
        ]),
    )
    .unwrap();
    let d = look(&out);
    assert_eq!(anchor(&d, "2").quoted_text, "Pay in 30 days net");
    assert_eq!(anchor(&d, "3").quoted_text, "days n");
    assert_eq!(texts(&out), texts(&b));
    let keys: std::collections::HashSet<_> = d
        .comments
        .iter()
        .map(|c| c.para_id.clone().unwrap())
        .collect();
    assert_eq!(keys.len(), 3);
}

#[test]
fn comments_go_on_cells_empty_lines_links_and_insertions() {
    let cell = format!(
        "<w:tbl><w:tblPr/><w:tr><w:tc>{}{}</w:tc></w:tr></w:tbl>",
        p(&t("x")),
        p(&t("cell text"))
    );
    let line = p(&format!(
        r#"{}<w:hyperlink r:id="rId1">{}</w:hyperlink>{}"#,
        ins(1, "Ann", "new text"),
        t("link"),
        t("end")
    ));
    let b = doc(&format!("{cell}{line}<w:p/>"));
    let out = run(
        &b,
        json!([
            add(json!({ "row": 0, "col": 0, "para_index": 1, "start": 0, "end": 4, "expect_text": "cell" })),
            add(json!({ "block_index": 1, "start": 4, "end": 8, "expect_text": "text" })),
            add(json!({ "block_index": 1, "start": 0, "end": 12, "expect_text": "new textlink" })),
            add(json!({ "block_index": 2 })),
        ]),
    )
    .unwrap();
    let d = look(&out);
    let a = anchor(&d, "2");
    assert_eq!(
        (
            a.block_index,
            a.row,
            a.col,
            a.para_index,
            a.quoted_text.as_str()
        ),
        (0, Some(0), Some(0), Some(1), "cell")
    );
    assert_eq!(anchor(&d, "3").quoted_text, "text");
    assert_eq!(anchor(&d, "4").quoted_text, "new textlink");
    assert_eq!((anchor(&d, "5").block_index, anchor(&d, "5").end), (2, 0));
    assert_eq!(texts(&out), texts(&b));
    // The references are outside the insertion: undoing it keeps them.
    let undone = run(&out, reject_all()).unwrap();
    assert_eq!(
        look(&undone)
            .comments
            .iter()
            .filter(|c| c.anchor.is_some())
            .count(),
        4
    );
}

#[test]
fn comments_are_refused_where_they_cannot_go() {
    let cell = format!(
        "<w:tbl><w:tblPr/><w:tr><w:tc>{}</w:tc></w:tr></w:tbl>",
        p(&t("x"))
    );
    let math = p(&format!(
        "{}<m:oMath><m:r><m:t>abc</m:t></m:r></m:oMath>",
        t("f=")
    ));
    let b = doc(&format!("{}{cell}{math}", p(&t("abc"))));
    for (more, want) in [
        (json!({ "block_index": 9 }), "precondition"),
        (json!({ "para_id": "00000009" }), "precondition"),
        (json!({ "expect_text": "abd" }), "precondition"),
        (json!({ "start": 1, "end": 9 }), "precondition"),
        (json!({ "row": 0, "col": 0 }), "precondition"),
        (
            json!({ "block_index": 1, "row": 0, "col": 4 }),
            "precondition",
        ),
        (
            json!({ "block_index": 1, "row": 0, "col": 0, "para_index": 3 }),
            "precondition",
        ),
        (json!({ "block_index": 1 }), "invalid"),
        (json!({ "start": 1 }), "invalid"),
        (json!({ "start": 1, "end": 1 }), "invalid"),
        (json!({ "start": 2, "end": 1 }), "invalid"),
        (json!({ "author": "" }), "invalid"),
        (json!({ "text": " \n" }), "invalid"),
        (json!({ "initials": "TOOLONGINI" }), "invalid"),
        (json!({ "date": "now" }), "invalid"),
        (
            json!({ "block_index": 2, "start": 0, "end": 3 }),
            "unsupported",
        ),
    ] {
        let err = run(&b, add(more.clone())).unwrap_err();
        assert_eq!(code(&err), want, "{more}: {err}");
    }
    let whole = run(&b, add(json!({ "block_index": 2, "start": 0, "end": 5 }))).unwrap();
    assert_eq!(anchor(&look(&whole), "1").quoted_text, "f=abc");
}

#[test]
fn a_phonetic_guide_is_commented_around_and_never_cut() {
    let ruby = r#"<w:ruby><w:rubyPr/><w:rt><w:r><w:t>かん</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>漢</w:t></w:r></w:rubyBase></w:ruby>"#;
    let b = doc(&p(&format!("<w:r><w:t>ab</w:t>{ruby}<w:t>cd</w:t></w:r>")));
    assert_eq!(texts(&b), ["abかん漢cd"]);
    for (start, end) in [(3, 5), (0, 3), (4, 7), (3, 4)] {
        let err = run(&b, add(json!({ "start": start, "end": end }))).unwrap_err();
        assert_eq!(code(&err), "unsupported", "{start}..{end}");
        assert!(err.to_string().contains("w:ruby"), "{err}");
    }
    for (start, end, quoted) in [
        (2, 5, "かん漢"),
        (1, 6, "bかん漢c"),
        (0, 2, "ab"),
        (5, 7, "cd"),
    ] {
        let out = run(&b, add(json!({ "start": start, "end": end }))).unwrap();
        assert!(body(&out).contains(ruby), "{start}..{end}: {}", body(&out));
        assert_eq!(texts(&out), texts(&b));
        assert_eq!(anchor(&look(&out), "1").quoted_text, quoted);
    }
}

#[test]
fn a_deleted_comments_ids_are_each_matched_in_their_own_part() {
    let ids = r#"<x:commentsIds xmlns:x="urn:ids"><x:commentId x:paraId="0000000A" x:durableId="0000000C"/><x:commentId x:paraId="0000000B" x:durableId="0000000D"/></x:commentsIds>"#;
    // The kept comment's durable id is the deleted one's paragraph id.
    let ext = r#"<y:commentsExtensible xmlns:y="urn:ext"><y:commentExtensible y:durableId="0000000C"/><y:commentExtensible y:durableId="0000000A"/></y:commentsExtensible>"#;
    let list = comments(&[("1", "0000000A", "goes"), ("2", "0000000B", "stays")]);
    let b = zip_of(&parts_with(
        &p(&t("x")),
        &[
            ("comments.xml", "comments", list),
            ("commentsIds.xml", "commentsIds", ids.into()),
            ("commentsExtensible.xml", "commentsExtensible", ext.into()),
        ],
    ));
    let out = run(
        &b,
        json!({ "op": "docx_delete_comment", "comment_id": "1" }),
    )
    .unwrap();
    let left = entry_text(&out, "word/commentsIds.xml");
    assert!(
        !left.contains("0000000A") && left.contains("0000000B"),
        "{left}"
    );
    let left = entry_text(&out, "word/commentsExtensible.xml");
    assert!(
        !left.contains("0000000C") && left.contains("0000000A"),
        "{left}"
    );
}

#[test]
fn replies_thread_resolve_and_go_together() {
    // A comment from a writer that gives no paragraph ids.
    let list = format!(
        r#"<w:comments xmlns:w="{W}"><w:comment w:id="0" w:author="Old"><w:p>{}</w:p></w:comment></w:comments>"#,
        t("root")
    );
    let b = zip_of(&parts_with(
        &p(&anchored("0", &t("text"))),
        &[("comments.xml", "comments", list)],
    ));
    let reply = |to: &str, text: &str| json!({ "op": "docx_reply_comment", "parent_comment_id": to, "author": "Dana", "text": text });
    let made = apply_patches(
        &b,
        &ops(json!([
            reply("0", "first"),
            reply("0", "second"),
            reply("1", "nested")
        ])),
    )
    .unwrap();
    assert_eq!(made.added_parts, ["word/commentsExtended.xml"]);
    let out = made.bytes;
    let d = look(&out);
    let threads: Vec<_> = d
        .comments
        .iter()
        .map(|c| (c.id.as_str(), c.parent_id.as_deref(), c.text.as_str()))
        .collect();
    assert_eq!(
        threads,
        [
            ("0", None, "root"),
            ("1", Some("0"), "first"),
            ("2", Some("0"), "second"),
            ("3", Some("1"), "nested")
        ]
    );
    assert!(d.comments.iter().all(|c| c.anchor.is_some() && !c.resolved));
    let xml = entry_text(&out, "word/comments.xml");
    assert!(
        xml.contains(r#"mc:Ignorable="w14""#) && xml.contains("xmlns:w14="),
        "{xml}"
    );
    let at = |id: u32| {
        body(&out)
            .find(&format!(r#"commentReference w:id="{id}""#))
            .unwrap()
    };
    assert!(at(0) < at(1) && at(1) < at(2), "replies stand in order");
    let types = entry_text(&out, "[Content_Types].xml");
    assert!(types.contains("wordprocessingml.commentsExtended+xml"));
    let rels_xml = entry_text(&out, "word/_rels/document.xml.rels");
    assert!(rels_xml
        .contains("http://schemas.microsoft.com/office/2011/relationships/commentsExtended"));

    // Resolved and reopened, the thread kept.
    let state = |id: &str, on: bool| json!({ "op": "docx_resolve_comment", "comment_id": id, "resolved": on });
    let done = run(&out, json!([state("0", true), state("1", true)])).unwrap();
    let d = look(&done);
    assert_eq!(
        d.comments.iter().map(|c| c.resolved).collect::<Vec<_>>(),
        [true, true, false, false]
    );
    assert_eq!(d.comments[1].parent_id.as_deref(), Some("0"));
    assert_eq!(raw_entry(&out, DOC), raw_entry(&done, DOC));
    let diff = diff_packages(&out, &done).unwrap();
    assert!(diff.changes.contains(&OfficeChange::CommentUpdated {
        id: "0".into(),
        author: Some("Old".into()),
        resolved: true
    }));
    assert_eq!(diff.summary, "2 comments resolved");
    let open = run(&done, json!([state("0", false), state("1", false)])).unwrap();
    assert!(look(&open).comments.iter().all(|c| !c.resolved));
    assert_eq!(run(&out, state("2", false)).unwrap(), out);

    // Deleted: alone when it has no replies, else only with them.
    let drop = |id: &str, cascade: bool| json!({ "op": "docx_delete_comment", "comment_id": id, "cascade": cascade });
    let err = run(&out, drop("0", false)).unwrap_err();
    assert_eq!(code(&err), "precondition");
    assert!(err.to_string().contains("1, 2, 3"), "{err}");
    let less = run(&out, drop("2", false)).unwrap();
    assert_eq!(look(&less).comments.len(), 3);
    assert_eq!(
        entry_text(&less, "word/commentsExtended.xml")
            .matches("<w15:commentEx ")
            .count(),
        3
    );
    let none = run(&out, drop("0", true)).unwrap();
    assert!(look(&none).comments.is_empty());
    assert_eq!(body(&none), p(&t("text")));
    assert!(!entry_text(&none, "word/commentsExtended.xml").contains("<w15:commentEx "));

    for op in [reply("9", "x"), state("9", true), drop("9", true)] {
        assert_eq!(
            code(&run(&out, op.clone()).unwrap_err()),
            "not_found",
            "{op}"
        );
        assert_eq!(
            code(&run(&doc(&p("")), op.clone()).unwrap_err()),
            "not_found",
            "{op}"
        );
    }
}

// -- fidelity -------------------------------------------------------------------

#[test]
fn strict_and_utf16_documents_stay_so() {
    let b = doc(&p(&format!("{}{}", t("añb "), del(1, "Ann", "é"))));
    let strict = edit(parts_with(&p(&t("Pay 30")), &[]), DOC, |s| {
        s.replace(W, STRICT)
    });
    let out = run(
        &zip_of(&strict),
        json!([
            tracked(&json!({ "op": "docx_replace_text_range", "block_index": 0, "start": 4, "end": 6, "expect_text": "30", "new_text": "45" })),
            add(json!({ "start": 0, "end": 3 })),
            { "op": "docx_set_track_revisions", "enabled": true },
        ]),
    )
    .unwrap();
    for name in ["word/comments.xml", "word/settings.xml"] {
        assert!(entry_text(&out, name).contains(STRICT), "{name}");
    }
    let d = look(&out);
    assert_eq!((d.blocks[0].text.as_str(), d.comments.len()), ("Pay 45", 1));
    assert!(d.tracked_changes.track_revisions_enabled);

    let wide: Parts = parts_with(&body(&b), &[])
        .into_iter()
        .map(|(n, d)| {
            if n == DOC {
                (n, utf16le(std::str::from_utf8(&d).unwrap(), true))
            } else {
                (n, d)
            }
        })
        .collect();
    let out = run(
        &zip_of(&wide),
        json!([
            reject_all(),
            add(json!({ "start": 1, "end": 2, "expect_text": "ñ" }))
        ]),
    )
    .unwrap();
    assert!(raw_entry(&out, DOC).0 != raw_entry(&zip_of(&wide), DOC).0);
    let d = look(&out);
    assert_eq!(d.blocks[0].text, "añb é");
    assert_eq!(anchor(&d, "1").quoted_text, "ñ");
}

#[test]
fn ids_past_what_word_reads_are_not_given() {
    let b = doc(&p(&format!(
        "{}{}",
        t("a"),
        ins(i32::MAX as u32, "Ann", "b")
    )));
    let out = run(&b, tracked(&json!({ "op": "docx_replace_text_range", "block_index": 0, "start": 0, "end": 1, "expect_text": "a", "new_text": "c" }))).unwrap();
    let ids: Vec<String> = look(&out)
        .tracked_changes
        .revisions
        .into_iter()
        .map(|r| r.id)
        .collect();
    assert_eq!(ids, ["1", "2", "2147483647"]);
}

#[test]
fn malformed_redlines_are_read_and_settled_without_a_panic() {
    for inner in [
        r#"<w:ins/>"#,
        r#"<w:ins><w:r><w:t>x</w:t></w:r></w:ins><w:del/>"#,
        r#"<w:moveFromRangeEnd w:id="1"/><w:moveTo w:id="1"/><w:moveToRangeStart/>"#,
        r#"<w:commentRangeEnd w:id="1"/><w:commentRangeStart w:id="1"/>"#,
        r#"<w:r><w:rPr><w:ins w:id="1"/><w:rPrChange/></w:rPr></w:r>"#,
        r#"<w:pPr><w:rPr><w:del/><w:ins/></w:rPr></w:pPr>"#,
    ] {
        let b = doc(&format!("{}{}", p(inner), p(&t("end"))));
        look(&b);
        for op in [accept_all(), reject_all()] {
            let out = run(&b, op).unwrap_or_else(|e| panic!("{inner}: {e}"));
            assert!(look(&out).tracked_changes.revisions.is_empty(), "{inner}");
        }
    }
}

#[test]
fn a_change_of_revisions_alone_is_a_change() {
    let moved = doc(MOVED);
    let d = diff_packages(
        &moved,
        &run(
            &moved,
            json!({ "op": "docx_accept_revisions", "revision_ids": ["6"] }),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(d.changes.iter().any(|c| matches!(
        c,
        OfficeChange::TrackedChangesDelta {
            insertions_before: 0,
            insertions_after: 0,
            deletions_before: 0,
            deletions_after: 0
        }
    )));
    assert_eq!(d.summary, "Tracked changes updated");
}

#[test]
fn tracked_edits_in_and_across_links_strike_and_put_back() {
    let look = r#"<w:rPr><w:rStyle w:val="Hyperlink"/></w:rPr>"#;
    let line = p(&format!(
        r#"{}<w:hyperlink r:id="rId1"><w:r>{look}<w:t>our</w:t></w:r><w:r>{look}<w:t xml:space="preserve"> site</w:t></w:r></w:hyperlink><w:r><w:drawing/></w:r>{}<w:hyperlink w:anchor="a">{}</w:hyperlink><w:hyperlink w:anchor="b">{}</w:hyperlink>{}"#,
        t("See "),
        t(" or "),
        t("top"),
        t("end"),
        t(" now"),
    ));
    let b = doc(&format!("{line}{}", p(&t("last"))));
    let text: Vec<char> = texts(&b)[0].chars().collect();
    assert_eq!(
        text.iter().collect::<String>(),
        "See our site or topend now"
    );
    let mine = || json!({ "op": "docx_reject_revisions", "author": "Pill" });
    let count = |xml: &str, what: &str| xml.matches(what).count();
    for start in 0..=text.len() {
        for end in start..=text.len() {
            for new in ["", "x", " new "] {
                let old: String = text[start..end].iter().collect();
                if old == new {
                    continue;
                }
                let what = format!("{start}..{end} {new:?}");
                let want: String = text[..start]
                    .iter()
                    .copied()
                    .chain(new.chars())
                    .chain(text[end..].iter().copied())
                    .collect();
                let op = json!({ "op": "docx_replace_text_range", "block_index": 0, "start": start, "end": end, "expect_text": old, "new_text": new });
                let out = run(&b, tracked(&op)).unwrap_or_else(|e| panic!("{what}: {e}"));
                assert_eq!(texts(&out)[0], want, "{what}");
                let xml = body(&out);
                assert_eq!(
                    (count(&xml, "<w:hyperlink "), count(&xml, "<w:drawing/>")),
                    (3, 1),
                    "{what}: {xml}"
                );
                assert_eq!(texts(&run(&out, accept_all()).unwrap())[0], want, "{what}");
                let back = run(&out, mine()).unwrap();
                assert_eq!(texts(&back), texts(&b), "{what}");
                assert_eq!(count(&body(&back), "<w:hyperlink "), 3, "{what}");

                // Withdrawn and typed again at its place, it lands where it was.
                let typed: Vec<TrackedRevision> = look_for(&out, K::Insertion);
                if let [one] = typed.as_slice() {
                    let less = run(
                        &out,
                        json!({ "op": "docx_reject_revisions", "revision_ids": [one.id] }),
                    )
                    .unwrap();
                    let again = json!({ "op": "docx_replace_text_range", "block_index": 0, "start": start, "end": start, "expect_text": "", "new_text": new });
                    let again = run(&less, tracked(&again)).unwrap();
                    if start < end {
                        assert_eq!(put_at(&body(&again)), put_at(&xml), "{what}");
                    }
                }
            }
        }
    }
}

#[test]
fn tracked_words_at_a_links_edge_stay_on_their_side_of_it() {
    let b = doc(&p(&format!(
        r#"{}<w:hyperlink r:id="rId1">{}</w:hyperlink>{}"#,
        t("See "),
        t("our site"),
        t(" now")
    )));
    let put = |b: &[u8], start: usize, end: usize, old: &str, new: &str| {
        let op = json!({ "op": "docx_replace_text_range", "block_index": 0, "start": start, "end": end, "expect_text": old, "new_text": new });
        run(b, tracked(&op)).unwrap()
    };
    let link = |b: &[u8]| {
        let xml = body(b);
        let from = xml.find("<w:hyperlink ").unwrap();
        let inner = &xml[from..xml.find("</w:hyperlink>").unwrap()];
        let words = inner.split("<w:t").skip(1);
        words
            .filter_map(|x| x.split_once('>')?.1.split('<').next())
            .collect::<String>()
    };
    // Beside it, a letter of its word or not, so it is there again once
    // withdrawn and typed again.
    for (at, new) in [(4, "draft "), (4, "draft"), (12, "s"), (12, ", ok")] {
        assert_eq!(link(&put(&b, at, at, "", new)), "our site", "{at} {new:?}");
    }
    // But words begun in it are gone on with in it.
    let begun = put(&b, 8, 12, "site", "pag");
    assert_eq!(link(&begun), "our pag");
    let on = put(&begun, 11, 11, "", "es");
    assert_eq!(link(&on), "our pages");
    assert_eq!(texts(&on)[0], "See our pages now");
    assert_eq!(link(&put(&on, 13, 13, "", " and maps")), "our pages");
    // Also where the word's last letter was there before.
    let begun = put(&b, 8, 11, "sit", "pag");
    assert_eq!(link(&begun), "our page");
    assert_eq!(link(&put(&begun, 12, 12, "", "s")), "our pages");
    assert_eq!(link(&put(&begun, 12, 12, "", ", ok")), "our page");
}

#[test]
fn tracked_words_never_bring_back_a_link_someone_else_struck() {
    let line = |inner: &str| {
        doc(&p(&format!(
            r#"{}<w:hyperlink r:id="rId1">{inner}</w:hyperlink>{}"#,
            t("See "),
            t(" now")
        )))
    };
    let accepted = |b: &[u8], new: &str| {
        let op = json!({ "op": "docx_replace_text_range", "block_index": 0, "start": 4, "end": 4, "expect_text": "", "new_text": new });
        let out = run(&run(b, tracked(&op)).unwrap(), accept_all()).unwrap();
        let xml = body(&out);
        let link = xml.split_once("<w:hyperlink ").map_or(String::new(), |x| {
            let inner = x.1.split_once("</w:hyperlink>").unwrap().0;
            let words = inner.split("<w:t").skip(1);
            words
                .filter_map(|x| x.split_once('>')?.1.split('<').next())
                .collect()
        });
        (texts(&out)[0].clone(), link)
    };
    // All of it struck, by Maya: the words typed there are no link.
    let theirs = line(&del(1, "Maya", "our site"));
    assert_eq!(
        accepted(&theirs, "the shop"),
        ("See the shop now".into(), String::new())
    );
    // Its first word struck: words typed before it stay before it.
    let first = line(&format!("{}{}", del(1, "Maya", "our "), t("site")));
    assert_eq!(
        accepted(&first, "also "),
        ("See also site now".into(), "site".into())
    );
    // Struck by whoever types there: a replacement, and the link's.
    let own = line(&del(1, "Pill", "our site"));
    assert_eq!(
        accepted(&own, "the shop"),
        ("See the shop now".into(), "the shop".into())
    );
}

fn look_for(bytes: &[u8], kind: K) -> Vec<TrackedRevision> {
    let all = look(bytes).tracked_changes.revisions;
    all.into_iter().filter(|r| r.kind == kind).collect()
}

/// What stands before the words put in: the links opened and closed, and
/// the pictures.
fn put_at(xml: &str) -> [usize; 3] {
    let before = &xml[..xml.find("<w:ins ").unwrap()];
    ["<w:hyperlink ", "</w:hyperlink>", "<w:drawing/>"].map(|x| before.matches(x).count())
}
