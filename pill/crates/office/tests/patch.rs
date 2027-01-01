//! Precondition-checked, non-destructive patching.

mod common;

use common::*;
use pill_office::{
    apply_patches, audit_package, blank_docx, inspect_docx, inspect_pptx, inspect_xlsx, read_range,
    verify_preservation, CellExpectation, CellValue, OfficeKind, OfficePatch, PatchError,
    PreservationExpectations, SheetSelector,
};
use serde_json::json;

fn sales() -> SheetSelector {
    SheetSelector::Name("Sales".into())
}

fn set(
    cell: &str,
    value: Option<CellValue>,
    formula: Option<&str>,
    expect: Option<CellExpectation>,
) -> OfficePatch {
    OfficePatch::XlsxSetCell {
        sheet: sales(),
        cell: cell.into(),
        value,
        formula: formula.map(str::to_string),
        expect,
    }
}

fn cell(bytes: &[u8], sheet: SheetSelector, a: &str) -> pill_office::CellSnapshot {
    read_range(bytes, &sheet, a, 1).unwrap().cells.remove(0)
}

/// Every entry not reported as modified must be byte-identical, compressed
/// bytes and CRC included.
fn assert_raw_preserved(before: &[u8], after: &[u8], touched: &[String]) {
    for name in entry_names(before) {
        if touched.contains(&name) {
            continue;
        }
        assert_eq!(
            raw_entry(before, &name),
            raw_entry(after, &name),
            "{name} was not copied raw"
        );
    }
}

#[test]
fn set_number_with_precondition_preserves_everything_else() {
    let before = xlsx();
    let expect = CellExpectation {
        value: Some(CellValue::Number(100.0)),
        formula: Some(String::new()),
    };
    let out = apply_patches(
        &before,
        &[set(
            "B2",
            Some(CellValue::Number(125.0)),
            None,
            Some(expect),
        )],
    )
    .unwrap();

    assert_eq!(
        cell(&out.bytes, sales(), "B2").value,
        CellValue::Number(125.0)
    );
    assert_eq!(
        cell(&out.bytes, sales(), "B2").style_index,
        Some(1),
        "style kept"
    );
    assert_eq!(
        out.modified_parts,
        vec![
            "xl/workbook.xml".to_string(),
            "xl/worksheets/sheet1.xml".to_string()
        ]
    );
    assert!(out.added_parts.is_empty() && out.removed_parts.is_empty());
    assert!(
        out.recalc_on_load,
        "the workbook has formulas depending on values"
    );
    assert!(out.preservation.ok);
    assert_eq!(
        out.preservation.untouched_verified,
        entry_names(&before).len() - 2
    );
    assert_raw_preserved(&before, &out.bytes, &out.modified_parts);

    // The chart, drawing, media, custom XML and shared strings survive raw.
    for name in [
        "xl/charts/chart1.xml",
        "xl/drawings/drawing1.xml",
        "xl/media/image1.png",
        "customXml/item1.xml",
        "xl/sharedStrings.xml",
    ] {
        assert_eq!(raw_entry(&before, name), raw_entry(&out.bytes, name));
    }
    // Entry order is kept.
    assert_eq!(entry_names(&before), entry_names(&out.bytes));

    // Unknown attributes, namespaces and extension content survive in the
    // rewritten part; only the cell changed.
    let s1 = entry_text(&out.bytes, "xl/worksheets/sheet1.xml");
    assert!(s1.contains(r#"x14ac:custom="keep-me""#));
    assert!(s1.contains(r#"<x14:unknownThing keep="yes"/>"#));
    assert!(s1.contains(r#"<row r="2" spans="1:3" x14ac:dyDescent="0.25">"#));
    assert!(s1.contains(r#"<c r="B2" s="1"><v>125</v></c>"#));
    assert_eq!(
        s1.replace(
            r#"<c r="B2" s="1"><v>125</v></c>"#,
            r#"<c r="B2" s="1"><v>100</v></c>"#
        ),
        SHEET1
    );

    let wb = entry_text(&out.bytes, "xl/workbook.xml");
    assert!(
        wb.contains(r#"<calcPr calcId="191029" fullCalcOnLoad="1"/>"#),
        "{wb}"
    );
    assert!(inspect_xlsx(&out.bytes).unwrap().full_calc_on_load);
}

#[test]
fn failed_precondition_changes_nothing() {
    let before = xlsx();
    let wrong = CellExpectation {
        value: Some(CellValue::Number(99.0)),
        formula: None,
    };
    let err = apply_patches(
        &before,
        &[set("B2", Some(CellValue::Number(1.0)), None, Some(wrong))],
    )
    .unwrap_err();
    assert!(
        matches!(err, PatchError::PreconditionFailed { patch_index: 0, ref reason } if reason.contains("100")),
        "{err:?}"
    );

    let wrong_formula = CellExpectation {
        value: None,
        formula: Some("=SUM(B2:B9)".into()),
    };
    let err = apply_patches(
        &before,
        &[set(
            "B4",
            Some(CellValue::Number(1.0)),
            None,
            Some(wrong_formula),
        )],
    )
    .unwrap_err();
    assert!(
        matches!(err, PatchError::PreconditionFailed { .. }),
        "{err:?}"
    );

    // A batch is atomic: a later failure means no output at all.
    let ok = set("B2", Some(CellValue::Number(1.0)), None, None);
    let bad = set(
        "B3",
        Some(CellValue::Number(1.0)),
        None,
        Some(CellExpectation {
            value: Some(CellValue::Text("x".into())),
            formula: None,
        }),
    );
    let err = apply_patches(&before, &[ok, bad]).unwrap_err();
    assert!(
        matches!(err, PatchError::PreconditionFailed { patch_index: 1, .. }),
        "{err:?}"
    );
}

#[test]
fn text_goes_inline_and_new_rows_and_cells_land_in_order() {
    let before = plain_xlsx();
    let out = apply_patches(
        &before,
        &[
            set(
                "D2",
                Some(CellValue::Text("  note <&> ".into())),
                None,
                Some(CellExpectation {
                    value: Some(CellValue::Empty),
                    formula: None,
                }),
            ),
            set("B9", Some(CellValue::Bool(false)), None, None),
            set("A7", Some(CellValue::Number(-1.5e-7)), None, None),
            set("C4", Some(CellValue::Error("#N/A".into())), None, None),
        ],
    )
    .unwrap();
    let s1 = entry_text(&out.bytes, "xl/worksheets/sheet1.xml");
    assert!(s1.contains(r#"<c r="D2" t="inlineStr"><is><t xml:space="preserve">  note &lt;&amp;&gt; </t></is></c></row>"#), "{s1}");
    assert!(
        s1.contains(r#"<row r="2" x14ac:dyDescent="0.25">"#),
        "stale spans dropped: {s1}"
    );
    let r7 = s1.find(r#"<row r="7">"#).unwrap();
    let r9 = s1.find(r#"<row r="9">"#).unwrap();
    assert!(s1.find(r#"<row r="5">"#).unwrap() < r7 && r7 < r9);
    assert!(s1.contains(r#"<dimension ref="A1:D9"/>"#), "{s1}");
    assert_eq!(
        entry_text(&out.bytes, "xl/sharedStrings.xml"),
        entry_text(&before, "xl/sharedStrings.xml")
    );

    assert_eq!(
        cell(&out.bytes, sales(), "D2").value,
        CellValue::Text("  note <&> ".into())
    );
    assert_eq!(
        cell(&out.bytes, sales(), "B9").value,
        CellValue::Bool(false)
    );
    assert_eq!(
        cell(&out.bytes, sales(), "A7").value,
        CellValue::Number(-1.5e-7)
    );
    assert_eq!(
        cell(&out.bytes, sales(), "C4").value,
        CellValue::Error("#N/A".into())
    );
    // Untouched neighbours read the same.
    assert_eq!(
        cell(&out.bytes, sales(), "A3").value,
        CellValue::Text("South".into())
    );
}

#[test]
fn formulas_drop_the_stale_cache_and_force_recalc() {
    let before = plain_xlsx();
    let out = apply_patches(&before, &[set("B6", None, Some("=B4*1.1"), None)]).unwrap();
    let c = cell(&out.bytes, sales(), "B6");
    assert_eq!(c.formula.as_deref(), Some("B4*1.1"));
    assert_eq!(c.value, CellValue::Empty);
    assert!(out.recalc_on_load);
    let s1 = entry_text(&out.bytes, "xl/worksheets/sheet1.xml");
    assert!(
        s1.contains(r#"<row r="6"><c r="B6"><f>B4*1.1</f></c></row>"#),
        "{s1}"
    );

    // Replacing a formula with a formula plus a known result keeps that result.
    let out = apply_patches(
        &before,
        &[set(
            "B4",
            Some(CellValue::Number(351.0)),
            Some("SUM(B2:B3)+0.5"),
            Some(CellExpectation {
                value: None,
                formula: Some("SUM(B2:B3)".into()),
            }),
        )],
    )
    .unwrap();
    let c = cell(&out.bytes, sales(), "B4");
    assert_eq!(
        (c.formula.as_deref(), c.value.clone()),
        (Some("SUM(B2:B3)+0.5"), CellValue::Number(351.0))
    );
    assert!(entry_text(&out.bytes, "xl/workbook.xml").contains(r#"fullCalcOnLoad="1""#));
    assert!(out.removed_parts.is_empty());
    assert_eq!(
        entry_text(&out.bytes, "xl/calcChain.xml"),
        entry_text(&before, "xl/calcChain.xml"),
        "still a formula cell"
    );
}

#[test]
fn values_only_in_a_formula_free_workbook_do_not_force_recalc() {
    let mut parts = xlsx_parts(&XlsxOpts {
        chart: false,
        ..XlsxOpts::default()
    });
    let simple = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData/></worksheet>"#;
    for p in parts.iter_mut() {
        if p.0.starts_with("xl/worksheets/sheet") {
            p.1 = simple.as_bytes().to_vec();
        }
    }
    let before = zip_of(&parts);
    let out = apply_patches(
        &before,
        &[set("A1", Some(CellValue::Number(5.0)), None, None)],
    )
    .unwrap();
    assert!(!out.recalc_on_load);
    assert_eq!(
        out.modified_parts,
        vec!["xl/worksheets/sheet1.xml".to_string()]
    );
    assert!(entry_text(&out.bytes, "xl/worksheets/sheet1.xml")
        .contains(r#"<sheetData><row r="1"><c r="A1"><v>5</v></c></row></sheetData>"#));
}

#[test]
fn clearing_a_formula_prunes_the_calc_chain() {
    let before = plain_xlsx();
    let out = apply_patches(
        &before,
        &[OfficePatch::XlsxClearCell {
            sheet: sales(),
            cell: "B4".into(),
            expect: Some(CellExpectation {
                value: Some(CellValue::Number(350.5)),
                formula: Some("SUM(B2:B3)".into()),
            }),
        }],
    )
    .unwrap();
    let c = cell(&out.bytes, sales(), "B4");
    assert_eq!(
        (c.value.clone(), c.formula.clone(), c.style_index),
        (CellValue::Empty, None, Some(1))
    );
    let s1 = entry_text(&out.bytes, "xl/worksheets/sheet1.xml");
    assert!(
        s1.contains(r#"<c r="B4" s="1"/>"#),
        "formatting shell kept: {s1}"
    );
    let chain = entry_text(&out.bytes, "xl/calcChain.xml");
    assert!(!chain.contains(r#"r="B4""#), "{chain}");
    assert!(
        chain.contains(r#"<c r="C2" i="1"/><c r="C3"/><c r="A5"/><c r="A1" i="4"/>"#),
        "{chain}"
    );
}

#[test]
fn clearing_every_formula_removes_the_calc_chain_cleanly() {
    let before = plain_xlsx();
    let clear = |sheet: SheetSelector, cell: &str| OfficePatch::XlsxClearCell {
        sheet,
        cell: cell.into(),
        expect: None,
    };
    let summary = SheetSelector::Id(4);
    // C2 anchors a shared formula and is refused; use a fixture without
    // the shared pair to clear every formula.
    let err = apply_patches(&before, &[clear(sales(), "C2")]).unwrap_err();
    assert!(matches!(err, PatchError::Unsupported { .. }), "{err:?}");

    let parts: Parts = xlsx_parts(&XlsxOpts {
        chart: false,
        ..XlsxOpts::default()
    })
    .into_iter()
    .map(|(n, d)| {
        if n == "xl/worksheets/sheet1.xml" {
            let s = String::from_utf8(d).unwrap();
            let s = s
                .replace(
                    r#"<c r="C2"><f t="shared" ref="C2:C3" si="0">B2*2</f><v>200</v></c>"#,
                    "",
                )
                .replace(r#"<c r="C3"><f t="shared" si="0"/><v>501</v></c>"#, "");
            (n, s.into_bytes())
        } else if n == "xl/calcChain.xml" {
            let s = String::from_utf8(d).unwrap().replace(
                r#"<c r="C2" i="1"/><c r="C3"/><c r="B4"/>"#,
                r#"<c r="B4" i="1"/>"#,
            );
            (n, s.into_bytes())
        } else {
            (n, d)
        }
    })
    .collect();
    let before = zip_of(&parts);
    let out = apply_patches(
        &before,
        &[
            clear(sales(), "B4"),
            clear(sales(), "A5"),
            clear(summary.clone(), "A1"),
            clear(summary, "A2"),
        ],
    )
    .unwrap();
    assert_eq!(out.removed_parts, vec!["xl/calcChain.xml".to_string()]);
    assert!(!entry_names(&out.bytes).contains(&"xl/calcChain.xml".to_string()));
    assert!(!entry_text(&out.bytes, "[Content_Types].xml").contains("calcChain"));
    assert!(!entry_text(&out.bytes, "xl/_rels/workbook.xml.rels").contains("calcChain"));
    assert!(out.preservation.ok);
    let wb = inspect_xlsx(&out.bytes).unwrap();
    assert_eq!(wb.total_formula_count, 0);
    assert!(!wb.has_calc_chain);
    assert!(wb.full_calc_on_load);
}

#[test]
fn shared_formula_anchor_is_protected() {
    let err = apply_patches(
        &plain_xlsx(),
        &[set("C2", Some(CellValue::Number(1.0)), None, None)],
    )
    .unwrap_err();
    assert!(
        matches!(err, PatchError::Unsupported { ref reason, .. } if reason.contains("C2:C3")),
        "{err:?}"
    );
}

#[test]
fn invalid_patches_are_refused() {
    let b = plain_xlsx();
    for p in [
        set("B2", Some(CellValue::Number(f64::NAN)), None, None),
        set("B2", Some(CellValue::Error("#OOPS".into())), None, None),
        set("B2", Some(CellValue::Text("bell\u{7}".into())), None, None),
        set("ZZZZ1", Some(CellValue::Number(1.0)), None, None),
        set("B2", None, None, None),
    ] {
        assert!(
            matches!(
                apply_patches(&b, std::slice::from_ref(&p)),
                Err(PatchError::InvalidPatch { .. })
            ),
            "{p:?}"
        );
    }
    let rename = |n: &str| OfficePatch::XlsxRenameSheet {
        sheet: sales(),
        new_name: n.into(),
    };
    assert!(matches!(
        apply_patches(&b, &[rename("summary")]),
        Err(PatchError::InvalidPatch { .. })
    ));
    assert!(matches!(
        apply_patches(&b, &[rename("a/b")]),
        Err(PatchError::InvalidPatch { .. })
    ));
    let docx_patch = OfficePatch::DocxReplaceParagraph {
        block_index: 0,
        para_id: None,
        expect_text: String::new(),
        new_text: String::new(),
        track_changes: false,
        author: None,
        date: None,
    };
    assert!(matches!(
        apply_patches(&b, &[docx_patch]),
        Err(PatchError::KindMismatch {
            expected: OfficeKind::Docx,
            found: OfficeKind::Xlsx,
            ..
        })
    ));
    let missing = OfficePatch::XlsxSetCell {
        sheet: SheetSelector::Name("Nope".into()),
        cell: "A1".into(),
        value: Some(CellValue::Bool(true)),
        formula: None,
        expect: None,
    };
    assert!(matches!(
        apply_patches(&b, &[missing]),
        Err(PatchError::PreconditionFailed { .. })
    ));
}

#[test]
fn rename_sheet_rewrites_every_reference() {
    let before = xlsx();
    let out = apply_patches(
        &before,
        &[OfficePatch::XlsxRenameSheet {
            sheet: SheetSelector::Id(1),
            new_name: "Q1 Sales".into(),
        }],
    )
    .unwrap();
    let wb = inspect_xlsx(&out.bytes).unwrap();
    assert_eq!(wb.sheets[0].name, "Q1 Sales");
    assert_eq!(wb.sheets[0].sheet_id, 1);
    assert_eq!(wb.defined_names[0].refers_to, "'Q1 Sales'!$B$4");
    let summary = read_range(&out.bytes, &SheetSelector::Id(4), "A1:A2", 10).unwrap();
    assert_eq!(summary.cells[0].formula.as_deref(), Some("'Q1 Sales'!B4*2"));
    assert_eq!(
        summary.cells[1].formula.as_deref(),
        Some("'Q1 Sales'!B2+\"Sales!B2\""),
        "string literal untouched"
    );
    let s2 = entry_text(&out.bytes, "xl/worksheets/sheet2.xml");
    assert!(s2.contains(r#"location="'Q1 Sales'!A1""#), "{s2}");
    let chart = entry_text(&out.bytes, "xl/charts/chart1.xml");
    assert!(
        chart.contains("<c:f>'Q1 Sales'!$B$2:$B$3</c:f>")
            && chart.contains("<c:f>'Q1 Sales'!$A$2:$A$3</c:f>"),
        "{chart}"
    );
    assert!(entry_text(&out.bytes, "docProps/app.xml").contains("<vt:lpstr>Q1 Sales</vt:lpstr>"));
    assert_eq!(
        raw_entry(&before, "xl/worksheets/sheet1.xml"),
        raw_entry(&out.bytes, "xl/worksheets/sheet1.xml"),
        "no references inside it"
    );
    assert!(out.preservation.ok);
    assert_raw_preserved(&before, &out.bytes, &out.modified_parts);
}

#[test]
fn verify_preservation_catches_unexpected_changes() {
    let before = plain_xlsx();
    let out = apply_patches(
        &before,
        &[set("B2", Some(CellValue::Number(1.0)), None, None)],
    )
    .unwrap();
    let report =
        verify_preservation(&before, &out.bytes, &PreservationExpectations::default()).unwrap();
    assert!(!report.ok);
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.contains("xl/worksheets/sheet1.xml changed unexpectedly")),
        "{:?}",
        report.issues
    );

    // A dropped entry is caught.
    let parts: Parts = xlsx_parts(&XlsxOpts {
        chart: false,
        ..XlsxOpts::default()
    })
    .into_iter()
    .filter(|(n, _)| n != "customXml/item1.xml")
    .collect();
    let report = verify_preservation(
        &before,
        &zip_of(&parts),
        &PreservationExpectations::default(),
    )
    .unwrap();
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.contains("customXml/item1.xml vanished")),
        "{:?}",
        report.issues
    );

    // A newly broken reference is caught.
    let parts: Parts = xlsx_parts(&XlsxOpts {
        chart: false,
        ..XlsxOpts::default()
    })
    .into_iter()
    .map(|(n, d)| {
        if n == "xl/worksheets/sheet2.xml" {
            (
                n,
                String::from_utf8(d)
                    .unwrap()
                    .replace("Sales!B4*2", "#REF!*2")
                    .into_bytes(),
            )
        } else {
            (n, d)
        }
    })
    .collect();
    let mut exp = PreservationExpectations::default();
    exp.modified.insert("xl/worksheets/sheet2.xml".into());
    let report = verify_preservation(&before, &zip_of(&parts), &exp).unwrap();
    assert!(
        report.issues.iter().any(|i| i.contains("#REF!")),
        "{:?}",
        report.issues
    );

    let same = verify_preservation(&before, &before, &PreservationExpectations::default()).unwrap();
    assert!(same.ok);
    assert_eq!(same.untouched_verified, entry_names(&before).len());
}

#[test]
fn docx_replace_paragraph_keeps_formatting_and_anchors() {
    let before = docx(false);
    let out = apply_patches(
        &before,
        &[OfficePatch::DocxReplaceParagraph {
            block_index: 1,
            para_id: Some("2B3C4D5E".into()),
            expect_text: "Revenue grew 12%.".into(),
            new_text: "Revenue grew 15%\tyear on year.\nSee appendix.".into(),
            track_changes: false,
            author: None,
            date: None,
        }],
    )
    .unwrap();
    assert_eq!(out.modified_parts, vec!["word/document.xml".to_string()]);
    assert_raw_preserved(&before, &out.bytes, &out.modified_parts);
    let d = inspect_docx(&out.bytes).unwrap();
    assert_eq!(
        d.blocks[1].text,
        "Revenue grew 15%\tyear on year.\nSee appendix."
    );
    assert_eq!(d.blocks[1].para_id.as_deref(), Some("2B3C4D5E"));
    let xml = entry_text(&out.bytes, "word/document.xml");
    assert!(xml.contains(r#"<w:p w14:paraId="2B3C4D5E"><w:pPr><w:jc w:val="both"/></w:pPr><w:bookmarkStart w:id="0" w:name="intro"/><w:r><w:rPr><w:b/></w:rPr><w:t>Revenue grew 15%</w:t><w:tab/><w:t>year on year.</w:t><w:br/><w:t>See appendix.</w:t></w:r><w:bookmarkEnd w:id="0"/></w:p>"#), "{xml}");
    // Everything else in the part is untouched.
    assert_eq!(d.blocks[0].text, "Quarterly Plan");
    assert_eq!(d.outline.len(), 2);

    // Comment anchors survive.
    let out = apply_patches(
        &before,
        &[OfficePatch::DocxReplaceParagraph {
            block_index: 3,
            para_id: None,
            expect_text: "Supply is tight.".into(),
            new_text: "Supply is easing.".into(),
            track_changes: false,
            author: None,
            date: None,
        }],
    )
    .unwrap();
    let xml = entry_text(&out.bytes, "word/document.xml");
    assert!(xml.contains(r#"<w:commentRangeStart w:id="1"/><w:r><w:t>Supply is easing.</w:t></w:r><w:commentRangeEnd w:id="1"/><w:r><w:rPr><w:rStyle w:val="CommentReference"/></w:rPr><w:commentReference w:id="1"/></w:r>"#), "{xml}");
    assert_eq!(inspect_docx(&out.bytes).unwrap().comments.len(), 1);
}

#[test]
fn docx_preconditions_and_refusals() {
    let b = docx(true);
    let rp = |block_index, para_id: Option<&str>, expect: &str| OfficePatch::DocxReplaceParagraph {
        block_index,
        para_id: para_id.map(str::to_string),
        expect_text: expect.into(),
        new_text: "x".into(),
        track_changes: false,
        author: None,
        date: None,
    };
    for (p, want_precondition) in [
        (rp(1, None, "Revenue grew 11%."), true),
        (rp(1, Some("DEADBEEF"), "Revenue grew 12%."), true),
        (rp(4, None, ""), true),
        (rp(99, None, ""), true),
        (rp(5, None, "Old text added"), false),
    ] {
        let err = apply_patches(&b, std::slice::from_ref(&p)).unwrap_err();
        if want_precondition {
            assert!(
                matches!(err, PatchError::PreconditionFailed { .. }),
                "{p:?}: {err:?}"
            );
        } else {
            assert!(
                matches!(err, PatchError::Unsupported { .. }),
                "{p:?}: {err:?}"
            );
        }
    }
}

#[test]
fn pptx_replace_text_and_notes() {
    let before = pptx();
    let out = apply_patches(
        &before,
        &[
            OfficePatch::PptxReplaceText {
                slide_index: 0,
                shape_index: 1,
                expect_text: "Point one\nPoint two".into(),
                new_text: "First\nSecond & more\nThird".into(),
            },
            OfficePatch::PptxSetSpeakerNotes {
                slide_index: 0,
                expect_text: Some("Say hello".into()),
                new_text: "Say hello warmly".into(),
            },
        ],
    )
    .unwrap();
    assert_eq!(
        out.modified_parts,
        vec![
            "ppt/notesSlides/notesSlide1.xml".to_string(),
            "ppt/slides/slide1.xml".to_string()
        ]
    );
    assert_raw_preserved(&before, &out.bytes, &out.modified_parts);
    let deck = inspect_pptx(&out.bytes).unwrap();
    assert_eq!(deck.slides[0].shapes[1].text, "First\nSecond & more\nThird");
    assert_eq!(deck.slides[0].shapes[0].text, "Welcome");
    assert_eq!(deck.slides[0].notes.as_deref(), Some("Say hello warmly"));
    let xml = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(xml.contains(r#"<p:txBody><a:bodyPr wrap="square"/><a:lstStyle/><a:p><a:pPr algn="l"/><a:r><a:rPr lang="en-US" sz="2400" b="1"/><a:t>First</a:t></a:r><a:endParaRPr lang="en-US"/></a:p>"#), "{xml}");
    assert!(xml.contains("<a:t>Second &amp; more</a:t>"));

    let err = apply_patches(
        &before,
        &[OfficePatch::PptxReplaceText {
            slide_index: 0,
            shape_index: 1,
            expect_text: "stale".into(),
            new_text: "x".into(),
        }],
    )
    .unwrap_err();
    assert!(matches!(err, PatchError::PreconditionFailed { .. }));
    let err = apply_patches(
        &before,
        &[OfficePatch::PptxReplaceText {
            slide_index: 0,
            shape_index: 2,
            expect_text: String::new(),
            new_text: "x".into(),
        }],
    )
    .unwrap_err();
    assert!(
        matches!(err, PatchError::Unsupported { .. }),
        "a picture has no text frame: {err:?}"
    );
    let err = apply_patches(
        &before,
        &[OfficePatch::PptxSetSpeakerNotes {
            slide_index: 0,
            expect_text: Some("nope".into()),
            new_text: "x".into(),
        }],
    )
    .unwrap_err();
    assert!(matches!(err, PatchError::PreconditionFailed { .. }));
}

/// The hub keeps an agent's proposal as its patches and the hash of the file
/// they gave, and applies them again on each read: what the two slide ops it
/// offers write for a text may never change, blank lines and all.
#[test]
fn slide_ops_offered_to_agents_write_the_same_bytes_as_ever() {
    const BOLD: &str = r#"<a:r><a:rPr lang="en-US" b="1"/><a:t>Plan</a:t></a:r>"#;
    const LANG: &str = r#"<a:endParaRPr lang="en-US"/>"#;
    const TITLE: &str = r#"<a:p><a:pPr algn="l"/><a:r><a:rPr lang="en-US" sz="2400" b="1"/><a:t>Welcome</a:t></a:r><a:endParaRPr lang="en-US"/></a:p>"#;
    const NOTES: &str = r#"<a:p><a:r><a:rPr lang="en-US"/><a:t>Say hello</a:t></a:r></a:p>"#;
    let p = |inside: &str| format!("<a:p>{inside}</a:p>");
    let details = BOLD.replace("Plan", "Details");
    let linked = r#"<a:endParaRPr lang="en-US"><a:hlinkClick r:id="rId9"/></a:endParaRPr>"#;
    let open = r#"<a:endParaRPr lang="en-US" b="1"></a:endParaRPr>"#;
    for (body, old, new, want) in [
        // A blank line, and a text emptied: the first paragraph's end mark, or none.
        (
            p(&format!("{BOLD}{LANG}")),
            "Plan",
            "Plan\n\nDetails",
            format!(
                "{}{}{}",
                p(&format!("{BOLD}{LANG}")),
                p(LANG),
                p(&format!("{details}{LANG}"))
            ),
        ),
        (
            p(BOLD),
            "Plan",
            "Plan\n\nDetails",
            format!("{}{}{}", p(BOLD), p(""), p(&details)),
        ),
        (p(&format!("{BOLD}{LANG}")), "Plan", "", p(LANG)),
        (p(BOLD), "Plan", "", p("")),
        // First words by an end mark with nothing in it but a link, or nothing at all.
        (
            p(linked),
            "",
            "New",
            p(
                r#"<a:r><a:rPr lang="en-US"></a:rPr><a:t>New</a:t></a:r><a:endParaRPr lang="en-US"></a:endParaRPr>"#,
            ),
        ),
        (
            p(open),
            "",
            "New\n",
            format!(
                "{}{}",
                p(&format!(
                    r#"<a:r><a:rPr lang="en-US" b="1"></a:rPr><a:t>New</a:t></a:r>{open}"#
                )),
                p(open)
            ),
        ),
    ] {
        let parts = edit(pptx_parts(), "ppt/slides/slide1.xml", |s| {
            s.replacen(TITLE, &body, 1)
        });
        let parts = edit(parts, "ppt/notesSlides/notesSlide1.xml", |s| {
            s.replacen(NOTES, &body, 1)
        });
        let ops = [
            OfficePatch::PptxReplaceText {
                slide_index: 0,
                shape_index: 0,
                expect_text: old.into(),
                new_text: new.into(),
            },
            OfficePatch::PptxSetSpeakerNotes {
                slide_index: 0,
                expect_text: Some(old.into()),
                new_text: new.into(),
            },
        ];
        let before = zip_of(&parts);
        let out = apply_patches(&before, &ops).unwrap();
        for part in ["ppt/slides/slide1.xml", "ppt/notesSlides/notesSlide1.xml"] {
            assert_eq!(
                entry_text(&out.bytes, part),
                entry_text(&before, part).replacen(&body, &want, 1),
                "{part}: {body} given {new:?}"
            );
        }
    }
}

#[test]
fn pptx_notes_are_created_when_missing() {
    let before = pptx();
    let out = apply_patches(
        &before,
        &[OfficePatch::PptxSetSpeakerNotes {
            slide_index: 1,
            expect_text: Some(String::new()),
            new_text: "Walk through the numbers".into(),
        }],
    )
    .unwrap();
    assert_eq!(
        out.added_parts,
        vec![
            "ppt/notesSlides/notesSlide2.xml".to_string(),
            "ppt/notesSlides/_rels/notesSlide2.xml.rels".to_string()
        ]
    );
    assert_eq!(
        out.modified_parts,
        vec![
            "[Content_Types].xml".to_string(),
            "ppt/slides/_rels/slide2.xml.rels".to_string()
        ]
    );
    assert!(out.preservation.ok);
    assert_raw_preserved(&before, &out.bytes, &out.modified_parts);
    let deck = inspect_pptx(&out.bytes).unwrap();
    assert_eq!(
        deck.slides[1].notes.as_deref(),
        Some("Walk through the numbers")
    );
    assert_eq!(deck.slides[0].notes.as_deref(), Some("Say hello"));
    assert!(entry_text(&out.bytes, "[Content_Types].xml")
        .contains(r#"PartName="/ppt/notesSlides/notesSlide2.xml""#));
    let rels = entry_text(&out.bytes, "ppt/notesSlides/_rels/notesSlide2.xml.rels");
    assert!(
        rels.contains(r#"Target="../notesMasters/notesMaster1.xml""#)
            && rels.contains(r#"Target="../slides/slide2.xml""#),
        "{rels}"
    );
    assert!(audit_package(&out.bytes).is_ok());

    let err = apply_patches(
        &before,
        &[OfficePatch::PptxSetSpeakerNotes {
            slide_index: 1,
            expect_text: Some("something".into()),
            new_text: "x".into(),
        }],
    )
    .unwrap_err();
    assert!(matches!(err, PatchError::PreconditionFailed { .. }));
}

#[test]
fn empty_batch_is_a_no_op() {
    let before = plain_xlsx();
    let out = apply_patches(&before, &[]).unwrap();
    assert!(out.modified_parts.is_empty());
    assert!(out.preservation.ok);
    assert_raw_preserved(&before, &out.bytes, &[]);
}

fn plain_parts() -> Parts {
    xlsx_parts(&XlsxOpts {
        chart: false,
        ..XlsxOpts::default()
    })
}

#[test]
fn data_tables_and_array_interiors_are_refused() {
    let parts = edit(plain_parts(), "xl/worksheets/sheet1.xml", |s| {
        s.replace(
            r#"<v>200</v></c></row>"#,
            r#"<v>200</v></c><c r="E2"><f t="dataTable" ref="E2:F3" dt2D="0" dtr="0" r1="B2"/><v>1</v></c><c r="G2"><f t="array" ref="G2:G3">B2:B3*2</f><v>200</v></c></row>"#,
        )
        .replace(
            r#"<f t="shared" si="0"/><v>501</v></c></row>"#,
            r#"<f t="shared" si="0"/><v>501</v></c><c r="F3"><v>2</v></c><c r="G3"><v>501</v></c></row>"#,
        )
    });
    let b = zip_of(&parts);
    for (cell, want) in [
        ("E2", "data table"),
        ("F3", "data table"),
        ("G2", "array formula"),
        ("G3", "array formula"),
    ] {
        for p in [
            set(cell, Some(CellValue::Number(1.0)), None, None),
            OfficePatch::XlsxClearCell {
                sheet: sales(),
                cell: cell.into(),
                expect: None,
            },
        ] {
            let err = apply_patches(&b, std::slice::from_ref(&p)).unwrap_err();
            assert!(
                matches!(err, PatchError::Unsupported { ref reason, .. } if reason.contains(want)),
                "{cell}: {err:?}"
            );
        }
    }
    // A data table anchor reads as a formula cell with no formula text.
    let anchor = cell(&b, sales(), "E2");
    assert_eq!(anchor.formula, None);
    let err = apply_patches(
        &b,
        &[set(
            "E2",
            Some(CellValue::Number(1.0)),
            None,
            Some(CellExpectation {
                value: None,
                formula: Some(String::new()),
            }),
        )],
    )
    .unwrap_err();
    assert!(
        matches!(err, PatchError::PreconditionFailed { .. }),
        "{err:?}"
    );
    // Outside them, edits still work.
    assert!(apply_patches(&b, &[set("H2", Some(CellValue::Number(1.0)), None, None)]).is_ok());
}

#[test]
fn clearing_keeps_later_cells_without_r_in_place() {
    let parts = edit(plain_parts(), "xl/worksheets/sheet1.xml", |s| {
        s.replace(
            "</sheetData>",
            r#"<row r="7"><c><v>1</v></c><c><v>2</v></c><c><v>3</v></c></row></sheetData>"#,
        )
    });
    let b = zip_of(&parts);
    assert_eq!(cell(&b, sales(), "C7").value, CellValue::Number(3.0));
    let out = apply_patches(
        &b,
        &[OfficePatch::XlsxClearCell {
            sheet: sales(),
            cell: "B7".into(),
            expect: Some(CellExpectation {
                value: Some(CellValue::Number(2.0)),
                formula: None,
            }),
        }],
    )
    .unwrap();
    assert_eq!(cell(&out.bytes, sales(), "B7").value, CellValue::Empty);
    assert_eq!(
        cell(&out.bytes, sales(), "C7").value,
        CellValue::Number(3.0),
        "C7 must not slide left"
    );
    assert_eq!(
        cell(&out.bytes, sales(), "A7").value,
        CellValue::Number(1.0)
    );
    assert!(entry_text(&out.bytes, "xl/worksheets/sheet1.xml")
        .contains(r#"<c><v>1</v></c><c r="B7"/><c><v>3</v></c>"#));
}

#[test]
fn table_header_and_totals_cells_are_refused() {
    let mut parts = plain_parts();
    parts.push(part(
        "xl/worksheets/_rels/sheet1.xml.rels",
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table1.xml"/></Relationships>"#,
    ));
    parts.push(part(
        "xl/tables/table1.xml",
        r#"<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="Table1" displayName="SalesTable" ref="A1:B4" totalsRowCount="1"><autoFilter ref="A1:B3"/><tableColumns count="2"><tableColumn id="1" name="Region"/><tableColumn id="2" name="Amount" totalsRowFunction="sum"/></tableColumns></table>"#,
    ));
    let b = zip_of(&parts);
    for (c, want) in [
        ("A1", "header"),
        ("B1", "header"),
        ("B4", "totals"),
        ("A4", "totals"),
    ] {
        let err = apply_patches(&b, &[set(c, Some(CellValue::Text("x".into())), None, None)])
            .unwrap_err();
        assert!(
            matches!(err, PatchError::Unsupported { ref reason, .. } if reason.contains(want) && reason.contains("SalesTable")),
            "{c}: {err:?}"
        );
    }
    assert!(apply_patches(&b, &[set("B2", Some(CellValue::Number(5.0)), None, None)]).is_ok());
}

#[test]
fn new_cells_inherit_row_and_column_styles() {
    let parts = edit(plain_parts(), "xl/worksheets/sheet1.xml", |s| {
        s.replace("<sheetData>", r#"<cols><col min="4" max="5" width="12" style="1" customWidth="1"/></cols><sheetData>"#)
            .replace(r#"<row r="5">"#, r#"<row r="5" s="1" customFormat="1">"#)
    });
    let b = zip_of(&parts);
    let out = apply_patches(
        &b,
        &[
            set("E9", Some(CellValue::Number(45000.0)), None, None),
            set("C5", Some(CellValue::Number(1.0)), None, None),
            set("F9", Some(CellValue::Number(2.0)), None, None),
        ],
    )
    .unwrap();
    assert_eq!(
        cell(&out.bytes, sales(), "E9").style_index,
        Some(1),
        "column style"
    );
    assert_eq!(
        cell(&out.bytes, sales(), "C5").style_index,
        Some(1),
        "row style"
    );
    assert_eq!(cell(&out.bytes, sales(), "F9").style_index, None);
    assert_eq!(
        cell(&out.bytes, sales(), "E9").number_format.as_deref(),
        Some("0.00\" USD\"")
    );
}

#[test]
fn rename_handles_ranges_tables_and_refuses_vml_links() {
    let mut parts = edit(
        xlsx_parts(&XlsxOpts::default()),
        "xl/worksheets/sheet2.xml",
        |s| {
            s.replace(
            r#"<row r="3">"#,
            r#"<row r="4"><c r="A4"><f>SUM(Sales!B2:Sales!B3)+IFERROR(#REF!,0)</f></c></row><row r="3">"#,
        )
        },
    );
    // Keep rows sorted: move row 4 after row 3.
    parts = edit(parts, "xl/worksheets/sheet2.xml", |s| {
        let row4 =
            r#"<row r="4"><c r="A4"><f>SUM(Sales!B2:Sales!B3)+IFERROR(#REF!,0)</f></c></row>"#;
        s.replace(row4, "")
            .replace("</sheetData>", &format!("{row4}</sheetData>"))
    });
    parts.push(part(
        "xl/tables/table9.xml",
        r#"<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="9" name="T" displayName="T" ref="H1:H3"><tableColumns count="1"><tableColumn id="1" name="Twice"><calculatedColumnFormula>Sales!B2*2</calculatedColumnFormula></tableColumn></tableColumns></table>"#,
    ));
    let b = zip_of(&parts);
    let rename = |n: &str| OfficePatch::XlsxRenameSheet {
        sheet: SheetSelector::Id(1),
        new_name: n.into(),
    };
    let out = apply_patches(&b, &[rename("Q1 Sales")]).unwrap();
    let s2 = entry_text(&out.bytes, "xl/worksheets/sheet2.xml");
    assert!(
        s2.contains("<f>SUM('Q1 Sales'!B2:'Q1 Sales'!B3)+IFERROR(#REF!,0)</f>"),
        "{s2}"
    );
    assert!(entry_text(&out.bytes, "xl/tables/table9.xml")
        .contains("<calculatedColumnFormula>'Q1 Sales'!B2*2</calculatedColumnFormula>"));

    // A sheet called Ref does not turn #REF! into something else.
    let out = apply_patches(
        &out.bytes,
        &[OfficePatch::XlsxRenameSheet {
            sheet: SheetSelector::Id(4),
            new_name: "Ref".into(),
        }],
    )
    .unwrap();
    let out = apply_patches(
        &out.bytes,
        &[OfficePatch::XlsxRenameSheet {
            sheet: SheetSelector::Id(4),
            new_name: "Other".into(),
        }],
    )
    .unwrap();
    assert!(entry_text(&out.bytes, "xl/worksheets/sheet2.xml").contains("IFERROR(#REF!,0)"));

    // A form control linked through VML cannot be rewritten: refused.
    let mut parts = xlsx_parts(&XlsxOpts::default());
    parts.push(part("xl/drawings/vmlDrawing1.vml", r#"<xml xmlns:x="urn:schemas-microsoft-com:office:excel"><x:ClientData ObjectType="Checkbox"><x:FmlaLink>Sales!$A$1</x:FmlaLink></x:ClientData></xml>"#));
    let err = apply_patches(&zip_of(&parts), &[rename("Data")]).unwrap_err();
    assert!(
        matches!(err, PatchError::Unsupported { ref reason, .. } if reason.contains("vmlDrawing1.vml")),
        "{err:?}"
    );
}

fn docx_with(extra_blocks: &str) -> Vec<u8> {
    zip_of(&edit(docx_parts(false), "word/document.xml", |s| {
        s.replace("<w:sectPr>", &format!("{extra_blocks}<w:sectPr>"))
    }))
}

#[test]
fn docx_refuses_content_it_cannot_carry_over() {
    let b = docx_with(concat!(
        r#"<w:p><w:r><w:t>Before</w:t><w:br w:type="page"/><w:t>After</w:t></w:r></w:p>"#,
        r#"<w:sdt><w:sdtPr><w:lock w:val="contentLocked"/></w:sdtPr><w:sdtContent><w:p><w:r><w:t>Locked</w:t></w:r></w:p></w:sdtContent></w:sdt>"#,
        r#"<w:sdt><w:sdtPr><w:dataBinding w:xpath="/a"/></w:sdtPr><w:sdtContent><w:p><w:r><w:t>Bound</w:t></w:r></w:p></w:sdtContent></w:sdt>"#,
        r#"<w:p><w:r><w:t>Eq </w:t></w:r><mc:AlternateContent><mc:Choice Requires="w14"><w:r><w:t>x</w:t></w:r></mc:Choice></mc:AlternateContent></w:p>"#,
        r#"<w:p><w:r><w:t>Note</w:t><w:commentReference w:id="1"/></w:r></w:p>"#,
        r#"<w:p><w:dir w:val="rtl"><w:r><w:t>Dir</w:t></w:r></w:dir></w:p>"#,
        r#"<w:p><w:r><w:t>Plain</w:t></w:r></w:p>"#,
    ));
    let d = inspect_docx(&b).unwrap();
    let rp = |k: usize| OfficePatch::DocxReplaceParagraph {
        block_index: k,
        para_id: None,
        expect_text: d.blocks[k].text.clone(),
        new_text: "changed".into(),
        track_changes: false,
        author: None,
        date: None,
    };
    for (k, want) in [
        (6, "page or column break"),
        (7, "locked content control"),
        (8, "data-bound"),
        (9, "AlternateContent"),
        (10, "comment reference run with text"),
        (11, "w:dir"),
    ] {
        let err = apply_patches(&b, &[rp(k)]).unwrap_err();
        assert!(
            matches!(err, PatchError::Unsupported { ref reason, .. } if reason.contains(want)),
            "block {k}: {err:?}"
        );
    }
    let out = apply_patches(&b, &[rp(12)]).unwrap();
    assert_eq!(inspect_docx(&out.bytes).unwrap().blocks[12].text, "changed");
}

#[test]
fn docx_style_comes_from_a_text_run_not_the_comment_reference() {
    let b = docx_with(
        r#"<w:p><w:commentRangeStart w:id="1"/><w:commentRangeEnd w:id="1"/><w:r><w:rPr><w:rStyle w:val="CommentReference"/></w:rPr><w:commentReference w:id="1"/></w:r></w:p>"#,
    );
    let out = apply_patches(
        &b,
        &[OfficePatch::DocxReplaceParagraph {
            block_index: 6,
            para_id: None,
            expect_text: String::new(),
            new_text: "Now with text".into(),
            track_changes: false,
            author: None,
            date: None,
        }],
    )
    .unwrap();
    let xml = entry_text(&out.bytes, "word/document.xml");
    assert!(xml.contains(r#"<w:commentRangeStart w:id="1"/><w:r><w:t>Now with text</w:t></w:r><w:commentRangeEnd w:id="1"/><w:r><w:rPr><w:rStyle w:val="CommentReference"/></w:rPr><w:commentReference w:id="1"/></w:r>"#), "{xml}");
}

#[test]
fn pptx_refuses_linked_text_keeps_formatting_and_refuses_equations() {
    let replace = |shape_index: usize, expect: &str| OfficePatch::PptxReplaceText {
        slide_index: 1,
        shape_index,
        expect_text: expect.into(),
        new_text: "One\nTwo".into(),
    };
    // A shape whose only run is a link: refused, never silently unlinked.
    let linked = zip_of(&edit(pptx_parts(), "ppt/slides/slide2.xml", |s| {
        s.replace(
            r#"<a:rPr lang="en-US" sz="2400" b="1"/><a:t>Overlapping box</a:t>"#,
            r#"<a:rPr lang="en-US" sz="2400" b="1"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill><a:hlinkClick r:id="rId9"/></a:rPr><a:t>Overlapping box</a:t>"#,
        )
    }));
    let err = apply_patches(&linked, &[replace(1, "Overlapping box")]).unwrap_err();
    assert!(
        matches!(err, PatchError::Unsupported { ref reason, .. } if reason.contains("hyperlink")),
        "{err:?}"
    );

    // Formatting is carried over; a link on the end-of-paragraph
    // properties (which hold no text) is dropped.
    let parts = edit(pptx_parts(), "ppt/slides/slide2.xml", |s| {
        s.replace(
            r#"<a:rPr lang="en-US" sz="2400" b="1"/><a:t>Overlapping box</a:t></a:r><a:endParaRPr lang="en-US"/>"#,
            r#"<a:rPr lang="en-US" sz="2400" b="1"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></a:rPr><a:t>Overlapping box</a:t></a:r><a:endParaRPr lang="en-US"><a:hlinkClick r:id="rId9"/></a:endParaRPr>"#,
        )
        .replace(
            r#"<a:t>Off the edge</a:t></a:r>"#,
            r#"<a:t>Off the edge</a:t></a:r><mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice Requires="a14"><a:r><a:t>x</a:t></a:r></mc:Choice></mc:AlternateContent>"#,
        )
    });
    let b = zip_of(&parts);
    let out = apply_patches(&b, &[replace(1, "Overlapping box")]).unwrap();
    let xml = entry_text(&out.bytes, "ppt/slides/slide2.xml");
    assert!(!xml.contains("hlinkClick"), "{xml}");
    assert!(xml.contains(r#"<a:r><a:rPr lang="en-US" sz="2400" b="1"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></a:rPr><a:t>One</a:t></a:r><a:endParaRPr lang="en-US"></a:endParaRPr>"#), "{xml}");
    let err = apply_patches(&b, &[replace(2, "Off the edge")]).unwrap_err();
    assert!(
        matches!(err, PatchError::Unsupported { ref reason, .. } if reason.contains("AlternateContent")),
        "{err:?}"
    );
}

#[test]
fn notes_text_body_goes_before_ext_lst() {
    let parts = edit(pptx_parts(), "ppt/notesSlides/notesSlide1.xml", |s| {
        s.replace(
            r#"<p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US"/><a:t>Say hello</a:t></a:r></a:p></p:txBody></p:sp>"#,
            r#"<p:spPr/><p:extLst><p:ext uri="{00000000-0000-0000-0000-000000000009}"/></p:extLst></p:sp>"#,
        )
    });
    let out = apply_patches(
        &zip_of(&parts),
        &[OfficePatch::PptxSetSpeakerNotes {
            slide_index: 0,
            expect_text: Some(String::new()),
            new_text: "Hi".into(),
        }],
    )
    .unwrap();
    let xml = entry_text(&out.bytes, "ppt/notesSlides/notesSlide1.xml");
    assert!(xml.contains(r#"<p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>Hi</a:t></a:r></a:p></p:txBody><p:extLst>"#), "{xml}");
    assert_eq!(
        inspect_pptx(&out.bytes).unwrap().slides[0].notes.as_deref(),
        Some("Hi")
    );
}

#[test]
fn new_notes_skip_names_whose_rels_already_exist() {
    let mut parts = pptx_parts();
    parts.push(part(
        "ppt/notesSlides/_rels/notesSlide2.xml.rels",
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"/>"#,
    ));
    let out = apply_patches(
        &zip_of(&parts),
        &[OfficePatch::PptxSetSpeakerNotes {
            slide_index: 1,
            expect_text: None,
            new_text: "x".into(),
        }],
    )
    .unwrap();
    assert!(
        out.added_parts
            .contains(&"ppt/notesSlides/notesSlide3.xml".to_string()),
        "{:?}",
        out.added_parts
    );
}

#[test]
fn verify_preservation_catches_untargeted_cells_blocks_and_shapes() {
    let before = plain_xlsx();
    let out = apply_patches(
        &before,
        &[set("B2", Some(CellValue::Number(1.0)), None, None)],
    )
    .unwrap();
    let base = PreservationExpectations {
        modified: out.modified_parts.iter().cloned().collect(),
        ..PreservationExpectations::default()
    };
    let ok = PreservationExpectations {
        cells: Some([(1, "B2".to_string())].into()),
        ..base.clone()
    };
    assert!(verify_preservation(&before, &out.bytes, &ok).unwrap().ok);
    let wrong = PreservationExpectations {
        cells: Some([(1, "Z9".to_string())].into()),
        ..base
    };
    let report = verify_preservation(&before, &out.bytes, &wrong).unwrap();
    assert!(!report.ok);
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.contains("Sales!B2 changed but was not targeted")),
        "{:?}",
        report.issues
    );

    let before = docx(false);
    let out = apply_patches(
        &before,
        &[OfficePatch::DocxReplaceParagraph {
            block_index: 1,
            para_id: None,
            expect_text: "Revenue grew 12%.".into(),
            new_text: "x".into(),
            track_changes: false,
            author: None,
            date: None,
        }],
    )
    .unwrap();
    let exp = PreservationExpectations {
        modified: out.modified_parts.iter().cloned().collect(),
        blocks: Some([3].into()),
        ..PreservationExpectations::default()
    };
    let report = verify_preservation(&before, &out.bytes, &exp).unwrap();
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.contains("block 1 changed but was not targeted")),
        "{:?}",
        report.issues
    );

    let before = pptx();
    let out = apply_patches(
        &before,
        &[OfficePatch::PptxReplaceText {
            slide_index: 0,
            shape_index: 0,
            expect_text: "Welcome".into(),
            new_text: "Hello".into(),
        }],
    )
    .unwrap();
    let exp = PreservationExpectations {
        modified: out.modified_parts.iter().cloned().collect(),
        shapes: Some([(0, 1)].into()),
        ..PreservationExpectations::default()
    };
    let report = verify_preservation(&before, &out.bytes, &exp).unwrap();
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.contains("slide 0 shape 0 changed but was not targeted")),
        "{:?}",
        report.issues
    );
}

#[test]
fn utf16_parts_are_patched_in_their_own_encoding() {
    let parts: Parts = plain_parts()
        .into_iter()
        .map(|(n, d)| {
            if n == "xl/worksheets/sheet2.xml" {
                let s = String::from_utf8(d)
                    .unwrap()
                    .replace(r#"encoding="UTF-8""#, r#"encoding="UTF-16""#);
                (n, utf16le(&s, true))
            } else {
                (n, d)
            }
        })
        .collect();
    let b = zip_of(&parts);
    let summary = SheetSelector::Id(4);
    let out = apply_patches(
        &b,
        &[OfficePatch::XlsxSetCell {
            sheet: summary.clone(),
            cell: "B1".into(),
            value: Some(CellValue::Number(7.0)),
            formula: None,
            expect: None,
        }],
    )
    .unwrap();
    assert_eq!(
        cell(&out.bytes, summary.clone(), "B1").value,
        CellValue::Number(7.0)
    );
    assert_eq!(
        cell(&out.bytes, summary, "A1").formula.as_deref(),
        Some("Sales!B4*2")
    );
    let (raw, _) = raw_entry(&out.bytes, "xl/worksheets/sheet2.xml");
    assert!(!raw.is_empty());
    let mut a = zip::ZipArchive::new(std::io::Cursor::new(out.bytes.as_slice())).unwrap();
    let mut f = a.by_name("xl/worksheets/sheet2.xml").unwrap();
    let mut data = Vec::new();
    std::io::Read::read_to_end(&mut f, &mut data).unwrap();
    assert_eq!(
        &data[..4],
        &[0xFF, 0xFE, b'<', 0],
        "still UTF-16LE with its BOM"
    );
}

#[test]
fn docx_refuses_paragraphs_whose_mark_is_a_tracked_change() {
    let b = docx_with(concat!(
        r#"<w:p><w:pPr><w:rPr><w:ins w:id="9" w:author="Alex" w:date="2026-01-01T00:00:00Z"/></w:rPr></w:pPr><w:r><w:t>Inserted mark</w:t></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:jc w:val="center"/><w:rPr><w:b/><w:del w:id="10" w:author="Sam" w:date="2026-01-01T00:00:00Z"/></w:rPr></w:pPr><w:r><w:t>Deleted mark</w:t></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:rPr><w:moveTo w:id="11" w:author="Sam" w:date="2026-01-01T00:00:00Z"/></w:rPr></w:pPr><w:r><w:t>Moved mark</w:t></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:rPr><w:b/></w:rPr></w:pPr><w:r><w:t>Bold mark</w:t></w:r></w:p>"#,
    ));
    let d = inspect_docx(&b).unwrap();
    let rp = |k: usize| OfficePatch::DocxReplaceParagraph {
        block_index: k,
        para_id: None,
        expect_text: d.blocks[k].text.clone(),
        new_text: "changed".into(),
        track_changes: false,
        author: None,
        date: None,
    };
    for k in [6, 7, 8] {
        let err = apply_patches(&b, &[rp(k)]).unwrap_err();
        assert!(
            matches!(err, PatchError::Unsupported { ref reason, .. } if reason.contains("tracked paragraph mark")),
            "block {k}: {err:?}"
        );
    }
    // Paragraph-mark formatting that is not a revision stays editable.
    let out = apply_patches(&b, &[rp(9)]).unwrap();
    assert_eq!(inspect_docx(&out.bytes).unwrap().blocks[9].text, "changed");
    assert!(entry_text(&out.bytes, "word/document.xml").contains(
        r#"<w:p><w:pPr><w:rPr><w:b/></w:rPr></w:pPr><w:r><w:t>changed</w:t></w:r></w:p>"#
    ));
}

#[test]
fn docx_refuses_paragraphs_whose_runs_carry_tracked_formatting() {
    let b = docx_with(concat!(
        // On the first run: it would be copied onto the merged run.
        r#"<w:p><w:r><w:rPr><w:b/><w:rPrChange w:id="20" w:author="Alex" w:date="2026-01-01T00:00:00Z"><w:rPr/></w:rPrChange></w:rPr><w:t>First run</w:t></w:r></w:p>"#,
        // On a later run: it would be dropped.
        r#"<w:p><w:r><w:t>Plain </w:t></w:r><w:r><w:rPr><w:i/><w:rPrChange w:id="21" w:author="Sam" w:date="2026-01-01T00:00:00Z"><w:rPr><w:b/></w:rPr></w:rPrChange></w:rPr><w:t>later run</w:t></w:r></w:p>"#,
        // Run formatting that is not a revision stays editable.
        r#"<w:p><w:r><w:rPr><w:i/></w:rPr><w:t>Italic</w:t></w:r></w:p>"#,
        // A second `w:rPr` (schema-invalid, but accepted) holding one.
        r#"<w:p><w:r><w:rPr><w:i/></w:rPr><w:rPr><w:rPrChange w:id="22" w:author="Sam" w:date="2026-01-01T00:00:00Z"><w:rPr/></w:rPrChange></w:rPr><w:t>Second props</w:t></w:r></w:p>"#,
    ));
    let d = inspect_docx(&b).unwrap();
    assert_eq!(d.tracked_changes.formatting_changes_count, 3);
    let rp = |k: usize| OfficePatch::DocxReplaceParagraph {
        block_index: k,
        para_id: None,
        expect_text: d.blocks[k].text.clone(),
        new_text: "changed".into(),
        track_changes: false,
        author: None,
        date: None,
    };
    for k in [6, 7, 9] {
        let err = apply_patches(&b, &[rp(k)]).unwrap_err();
        assert!(
            matches!(err, PatchError::Unsupported { ref reason, .. } if reason.contains("tracked formatting change")),
            "block {k}: {err:?}"
        );
    }
    let out = apply_patches(&b, &[rp(8)]).unwrap();
    assert!(entry_text(&out.bytes, "word/document.xml")
        .contains(r#"<w:p><w:r><w:rPr><w:i/></w:rPr><w:t>changed</w:t></w:r></w:p>"#));
}

#[test]
fn pptx_refuses_hyperlinks_on_runs_it_would_flatten() {
    let replace = |expect: &str| OfficePatch::PptxReplaceText {
        slide_index: 1,
        shape_index: 1,
        expect_text: expect.into(),
        new_text: "Flat".into(),
    };
    // A link on a later run of the same paragraph.
    let later_run = zip_of(&edit(pptx_parts(), "ppt/slides/slide2.xml", |s| {
        s.replace(
            r#"<a:t>Overlapping box</a:t></a:r>"#,
            r#"<a:t>Overlapping </a:t></a:r><a:r><a:rPr lang="en-US"><a:hlinkClick r:id="rId9"/></a:rPr><a:t>box</a:t></a:r>"#,
        )
    }));
    // A hover link on the first run of a later paragraph.
    let later_para = zip_of(&edit(pptx_parts(), "ppt/slides/slide2.xml", |s| {
        s.replace(
            r#"<a:t>Overlapping box</a:t></a:r><a:endParaRPr lang="en-US"/></a:p>"#,
            r#"<a:t>Overlapping box</a:t></a:r><a:endParaRPr lang="en-US"/></a:p><a:p><a:r><a:rPr lang="en-US"><a:hlinkMouseOver r:id="rId9"/></a:rPr><a:t>more</a:t></a:r></a:p>"#,
        )
    }));
    for (b, expect) in [
        (&later_run, "Overlapping box"),
        (&later_para, "Overlapping box\nmore"),
    ] {
        let err = apply_patches(b, &[replace(expect)]).unwrap_err();
        assert!(
            matches!(err, PatchError::Unsupported { ref reason, .. } if reason.contains("hyperlink")),
            "{expect:?}: {err:?}"
        );
    }
}

#[test]
fn value_edits_force_recalc_when_formulas_hide_behind_another_prefix_or_utf16() {
    let simple = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData/></worksheet>"#;
    let prefixed = |s: &str| {
        s.replace("</", "\u{0}")
            .replace('<', "<ns0:")
            .replace('\u{0}', "</ns0:")
            .replace("<ns0:?xml", "<?xml")
            .replace("xmlns=\"", "xmlns:ns0=\"")
    };
    for variant in ["ns0", "utf16"] {
        let parts: Parts = plain_parts()
            .into_iter()
            .map(|(n, d)| match n.as_str() {
                "xl/worksheets/sheet1.xml" => (n, simple.as_bytes().to_vec()),
                "xl/worksheets/sheet2.xml" => {
                    let s = String::from_utf8(d).unwrap();
                    let d = if variant == "ns0" {
                        prefixed(&s).into_bytes()
                    } else {
                        utf16le(
                            &s.replace(r#"encoding="UTF-8""#, r#"encoding="UTF-16""#),
                            true,
                        )
                    };
                    (n, d)
                }
                _ => (n, d),
            })
            .collect();
        let b = zip_of(&parts);
        let out = apply_patches(&b, &[set("A1", Some(CellValue::Number(5.0)), None, None)])
            .unwrap_or_else(|e| panic!("{variant}: {e:?}"));
        assert!(out.recalc_on_load, "{variant}");
        assert!(
            entry_text(&out.bytes, "xl/workbook.xml").contains(r#"fullCalcOnLoad="1""#),
            "{variant}"
        );
    }
}

#[test]
fn a_commented_out_ext_lst_does_not_hide_later_formulas() {
    let simple = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData/></worksheet>"#;
    let parts: Parts = plain_parts()
        .into_iter()
        .map(|(n, d)| match n.as_str() {
            "xl/worksheets/sheet1.xml" => (n, simple.as_bytes().to_vec()),
            "xl/worksheets/sheet2.xml" => {
                let s = String::from_utf8(d)
                    .unwrap()
                    .replace("<sheetData>", "<!-- <extLst> --><sheetData>");
                (n, s.into_bytes())
            }
            _ => (n, d),
        })
        .collect();
    let out = apply_patches(
        &zip_of(&parts),
        &[set("A1", Some(CellValue::Number(5.0)), None, None)],
    )
    .unwrap();
    assert!(out.recalc_on_load);
    assert!(entry_text(&out.bytes, "xl/workbook.xml").contains(r#"fullCalcOnLoad="1""#));
}

/// Every operation that says a text it found is not the one expected: the file
/// it is for, one that puts `long` (or the formula `sum`) there, and it,
/// expecting `wrong` (or `wrong_sum`).
fn mismatches(
    long: &str,
    wrong: &str,
    sum: &str,
    wrong_sum: &str,
) -> Vec<(Vec<u8>, serde_json::Value, serde_json::Value)> {
    let paragraph = json!({ "op": "docx_insert_paragraph_after", "text": long });
    let cell = json!({ "op": "docx_set_table_cell_text", "block_index": 4, "row": 0, "col": 0, "expect_text": "Q1", "new_text": long });
    let text = json!({ "type": "text", "value": long });
    let value = json!({ "op": "xlsx_set_cell_value", "sheet": { "name": "Sales" }, "cell": "H9", "value": text });
    let formula = json!({ "op": "xlsx_set_cell_formula", "sheet": { "name": "Sales" }, "cell": "H9", "formula": sum });
    let shape = json!({ "op": "pptx_replace_text", "slide_index": 0, "shape_index": 1, "expect_text": "Point one\nPoint two", "new_text": long });
    let notes = json!({ "op": "pptx_set_speaker_notes", "slide_index": 0, "new_text": long });
    let (word, table, book, deck) = (blank_docx(), docx(false), xlsx(), pptx());
    let cases = [
        (
            &word,
            &paragraph,
            json!({ "op": "docx_replace_paragraph", "block_index": 0, "expect_text": wrong, "new_text": "z" }),
        ),
        (
            &word,
            &paragraph,
            json!({ "op": "docx_replace_paragraph", "block_index": 0, "expect_text": wrong, "new_text": "z", "track_changes": true, "author": "Ada" }),
        ),
        (
            &word,
            &paragraph,
            json!({ "op": "docx_replace_text_range", "block_index": 0, "start": 0, "end": 10_000, "expect_text": wrong, "new_text": "z" }),
        ),
        (
            &word,
            &paragraph,
            json!({ "op": "docx_set_run_format", "block_index": 0, "start": 0, "end": 10_000, "expect_text": wrong, "format": { "bold": true } }),
        ),
        (
            &word,
            &paragraph,
            json!({ "op": "docx_set_hyperlink", "block_index": 0, "start": 0, "end": 10_000, "expect_text": wrong, "url": "https://pill.dev" }),
        ),
        (
            &word,
            &paragraph,
            json!({ "op": "docx_remove_hyperlink", "block_index": 0, "start": 0, "end": 10_000, "expect_text": wrong }),
        ),
        (
            &word,
            &paragraph,
            json!({ "op": "docx_delete_paragraph", "block_index": 0, "expect_text": wrong }),
        ),
        (
            &word,
            &paragraph,
            json!({ "op": "docx_add_comment", "block_index": 0, "start": 0, "end": 10_000, "expect_text": wrong, "author": "Ada", "text": "Why?" }),
        ),
        (
            &table,
            &cell,
            json!({ "op": "docx_set_table_cell_text", "block_index": 4, "row": 0, "col": 0, "expect_text": wrong, "new_text": "z" }),
        ),
        (
            &book,
            &value,
            json!({ "op": "xlsx_set_cell_value", "sheet": { "name": "Sales" }, "cell": "H9", "value": { "type": "empty" }, "expect": { "value": { "type": "text", "value": wrong } } }),
        ),
        (
            &book,
            &formula,
            json!({ "op": "xlsx_set_cell_value", "sheet": { "name": "Sales" }, "cell": "H9", "value": { "type": "empty" }, "expect": { "formula": wrong_sum } }),
        ),
        (
            &deck,
            &shape,
            json!({ "op": "pptx_replace_text", "slide_index": 0, "shape_index": 1, "expect_text": wrong, "new_text": "z" }),
        ),
        (
            &deck,
            &shape,
            json!({ "op": "pptx_replace_text_range", "slide_index": 0, "shape": { "index": 1 }, "paragraph_index": 0, "start": 0, "end": 10_000, "expect_text": wrong, "new_text": "z" }),
        ),
        (
            &deck,
            &notes,
            json!({ "op": "pptx_set_speaker_notes", "slide_index": 0, "expect_text": wrong, "new_text": "z" }),
        ),
    ];
    cases
        .into_iter()
        .map(|(before, put, op)| (before.clone(), put.clone(), op))
        .collect()
}

/// Why `op` is refused after `put`, in no more than the 256 characters the hub
/// says of it.
fn refused(before: &[u8], put: &serde_json::Value, op: &serde_json::Value) -> String {
    let batch: Vec<OfficePatch> = serde_json::from_value(json!([put, op])).unwrap();
    let err = apply_patches(before, &batch).unwrap_err();
    let why = err.to_string();
    assert!(
        matches!(err, PatchError::PreconditionFailed { patch_index: 1, .. }),
        "{}: {}",
        op["op"],
        why.chars().take(500).collect::<String>()
    );
    assert!(why.chars().count() <= 256, "{}: {why}", op["op"]);
    why
}

/// A refusal says what is there and what was expected, each cut to its first
/// characters, however long both are: never one pushed out by the other.
#[test]
fn a_mismatch_quotes_both_texts_and_stays_short() {
    let (long, wrong) = ("y".repeat(30_000), "x".repeat(100_000));
    let sum = vec!["1"; 2_000].join("+");
    for (before, put, op) in mismatches(&long, &wrong, &sum, &wrong) {
        let why = refused(&before, &put, &op);
        let there = if put["formula"].is_string() {
            &sum
        } else {
            &long
        };
        for text in [there, &wrong] {
            let quote = format!("{}…", &text[..64]);
            assert!(why.contains(&quote), "{}: {why}", op["op"]);
        }
    }
}

/// Two texts that begin alike are both said from just before the place they
/// differ, not from a start that reads the same in both.
#[test]
fn a_mismatch_past_a_long_shared_start_quotes_where_the_texts_differ() {
    let text = |days: &str| {
        format!(
            "{}within {days} days of{}",
            "s".repeat(9_000),
            "t".repeat(9_000)
        )
    };
    let sum = |cell: &str| format!("{}+{cell}+2", vec!["1"; 2_000].join("+"));
    let cases = mismatches(&text("30"), &text("45"), &sum("A1"), &sum("B2"));
    for (before, put, op) in cases {
        let why = refused(&before, &put, &op);
        let quotes = if put["formula"].is_string() {
            ["A1", "B2"].map(|cell| format!("=…{}{cell}+2", "1+".repeat(12)))
        } else {
            ["30", "45"].map(|days| {
                let shared = "s".repeat(17);
                format!("\"…{shared}within {days} days of{}…\"", "t".repeat(29))
            })
        };
        for quote in quotes {
            assert!(why.contains(&quote), "{}: {why}, not {quote}", op["op"]);
        }
    }
    // Short texts are said whole, however late they differ.
    let [there, expected] = ["30", "45"].map(|days| format!("{}{days}", "s".repeat(60)));
    let put = json!({ "op": "docx_insert_paragraph_after", "text": there });
    let op = json!({ "op": "docx_delete_paragraph", "block_index": 0, "expect_text": expected });
    let why = refused(&blank_docx(), &put, &op);
    assert!(
        why.ends_with(&format!("reads \"{there}\", expected \"{expected}\"")),
        "{why}"
    );
}

/// A picture's part and the one expected, compared with no leading `/` and in
/// lower case, are quoted so too: from just before the place they differ,
/// however the caller wrote the name.
#[test]
fn a_picture_mismatch_past_a_long_shared_name_quotes_where_the_parts_differ() {
    let shared = "p".repeat(100);
    let parts = edit(docx_parts(false), "word/_rels/document.xml.rels", |s| {
        s.replace("media/image1.png", &format!("media/{shared}north.png"))
    });
    let mut parts = edit(parts, "word/document.xml", |s| {
        s.replace(
            "<w:body>",
            r#"<w:body><w:p><w:r><w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><wp:extent cx="200" cy="100"/><wp:docPr id="1" name="Picture 1"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="1" name="Picture 1"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rId4"/></pic:blipFill><pic:spPr/></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#,
        )
    });
    for (name, _) in &mut parts {
        if name == "word/media/image1.png" {
            *name = format!("word/media/{shared}north.png");
        }
    }
    let before = zip_of(&parts);
    let quote = |end: &str| format!("\"…{}{end}.png\"", "p".repeat(24));
    let expected = format!("word/media/{shared}south.png");
    for want in [
        expected.clone(),
        format!("/{expected}"),
        format!("/{}", expected.to_ascii_uppercase()),
    ] {
        for op in [
            json!({ "op": "docx_update_image", "block_index": 0, "alt_text": "x", "expect_part": want }),
            json!({ "op": "docx_delete_image", "block_index": 0, "expect_part": want }),
        ] {
            let batch: Vec<OfficePatch> = serde_json::from_value(json!([op])).unwrap();
            let err = apply_patches(&before, &batch).unwrap_err();
            let PatchError::PreconditionFailed { reason, .. } = err else {
                panic!("{want}: {err:?}");
            };
            assert_eq!(
                reason,
                format!(
                    "picture 0 of block 0 shows {}, expected {}",
                    quote("north"),
                    quote("south")
                ),
                "{want}"
            );
        }
    }
}
