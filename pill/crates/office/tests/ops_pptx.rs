//! Presentation surgical operations: shape text, transforms, styles, text
//! boxes, and duplicating, deleting and reordering slides.

mod common;

use common::*;
use pill_office::pptx::FieldSpan;
use pill_office::{apply_patches, inspect_pptx, OfficeChange, OfficePatch, PatchError};
use serde_json::json;

fn ops(v: serde_json::Value) -> Vec<OfficePatch> {
    serde_json::from_value(v).unwrap()
}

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

fn refused(err: PatchError) -> String {
    match err {
        PatchError::Unsupported { reason, .. } | PatchError::PreconditionFailed { reason, .. } => {
            reason
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn shape_text_by_id_and_range_keep_formatting() {
    let before = pptx();
    let out = apply_patches(
        &before,
        &ops(json!([
            { "op": "pptx_replace_text_range", "slide_index": 0, "slide_id": 256, "shape": { "id": 3 }, "paragraph_index": 1, "start": 6, "end": 9, "expect_text": "two", "new_text": "اثنان" },
            { "op": "pptx_replace_shape_text", "slide_index": 0, "shape": { "id": 2 }, "expect_text": "Welcome", "new_text": "مرحبا" },
        ])),
    )
    .unwrap();
    let deck = inspect_pptx(&out.bytes).unwrap();
    assert_eq!(deck.slides[0].shapes[1].text, "Point one\nPoint اثنان");
    assert_eq!(deck.slides[0].title.as_deref(), Some("مرحبا"));
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(r#"<a:r><a:rPr lang="en-US" sz="2400" b="1"/><a:t>Point اثنان</a:t></a:r>"#),
        "{slide}"
    );
    assert_raw_preserved(&before, &out.bytes, &out.modified_parts);
    // A wrong slide id is a stale target.
    let err = apply_patches(
        &before,
        &ops(json!([{ "op": "pptx_replace_shape_text", "slide_index": 0, "slide_id": 999, "shape": { "id": 2 }, "new_text": "x" }])),
    )
    .unwrap_err();
    assert!(refused(err).contains("expected 999"));
}

#[test]
fn transform_and_style_edit_shape_properties_in_order() {
    let before = pptx();
    let out = apply_patches(
        &before,
        &ops(json!([
            { "op": "pptx_set_shape_transform", "slide_index": 0, "shape": { "id": 4 }, "x": 100, "cy": 2000, "rot": 5400000 },
            { "op": "pptx_set_shape_style", "slide_index": 0, "shape": { "id": 3 }, "style": { "fill": "ff0000", "line_color": "00FF00", "line_width": 12700, "text": { "bold": false, "color": "0000FF", "size_pt": 20 } } },
        ])),
    )
    .unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(slide.contains(r#"<a:xfrm rot="5400000"><a:off x="100" y="4000000"/><a:ext cx="1000000" cy="2000"/></a:xfrm>"#), "{slide}");
    assert!(slide.contains(r#"</a:xfrm><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill><a:ln w="12700"><a:solidFill><a:srgbClr val="00FF00"/></a:solidFill></a:ln></p:spPr>"#), "{slide}");
    assert!(slide.contains(r#"<a:rPr lang="en-US" sz="2000" b="0"><a:solidFill><a:srgbClr val="0000FF"/></a:solidFill></a:rPr><a:t>Point one</a:t>"#), "{slide}");
    let deck = inspect_pptx(&out.bytes).unwrap();
    assert_eq!(deck.slides[0].shapes[2].bounds.unwrap().x, 100);
    assert_eq!(deck.slides[0].shapes[1].text, "Point one\nPoint two");
    assert_raw_preserved(&before, &out.bytes, &out.modified_parts);
}

#[test]
fn text_boxes_are_added_and_shapes_deleted() {
    let before = pptx();
    let out = apply_patches(
        &before,
        &ops(json!([
            { "op": "pptx_add_text_box", "slide_index": 1, "x": 914400, "y": 914400, "cx": 3000000, "cy": 600000, "text": "שלום עולם" },
            { "op": "pptx_delete_shape", "slide_index": 1, "shape": { "id": 4 } },
            { "op": "pptx_replace_shape_text", "slide_index": 1, "shape": { "id": 3 }, "new_text": "Still here" },
        ])),
    )
    .unwrap();
    assert!(out.preservation.ok, "{:?}", out.preservation.issues);
    let deck = inspect_pptx(&out.bytes).unwrap();
    let texts: Vec<&str> = deck.slides[1]
        .shapes
        .iter()
        .map(|s| s.text.as_str())
        .collect();
    assert_eq!(texts, ["Numbers", "Still here", "שלום עולם"]);
    assert_eq!(deck.slides[1].shapes[2].shape_id, Some(5));
    let slide = entry_text(&out.bytes, "ppt/slides/slide2.xml");
    assert!(slide.contains(r#"<a:pPr algn="r" rtl="1"/>"#), "{slide}");
    assert!(slide.contains(r#"<p:cNvSpPr txBox="1"/>"#));
}

#[test]
fn duplicate_reorder_and_delete_slides() {
    let before = pptx();
    let out = apply_patches(
        &before,
        &ops(json!([
            { "op": "pptx_duplicate_slide", "slide_index": 0 },
            { "op": "pptx_replace_shape_text", "slide_index": 1, "shape": { "id": 2 }, "new_text": "Copy" },
        ])),
    )
    .unwrap();
    assert!(out.preservation.ok, "{:?}", out.preservation.issues);
    let deck = inspect_pptx(&out.bytes).unwrap();
    let ids: Vec<u32> = deck.slides.iter().map(|s| s.slide_id).collect();
    assert_eq!(ids, [256, 258, 257]);
    assert_eq!(deck.slides[1].title.as_deref(), Some("Copy"));
    assert_eq!(deck.slides[0].title.as_deref(), Some("Welcome"));
    // The copy has its own notes, pointing back at it.
    assert_eq!(deck.slides[1].notes.as_deref(), Some("Say hello"));
    let copy_rels = entry_text(&out.bytes, "ppt/slides/_rels/slide3.xml.rels");
    assert!(
        copy_rels.contains("../notesSlides/notesSlide2.xml"),
        "{copy_rels}"
    );
    assert!(copy_rels.contains("../media/image1.png"));
    let notes_rels = entry_text(&out.bytes, "ppt/notesSlides/_rels/notesSlide2.xml.rels");
    assert!(notes_rels.contains("../slides/slide3.xml"), "{notes_rels}");
    let ct = entry_text(&out.bytes, "[Content_Types].xml");
    assert!(
        ct.contains("/ppt/slides/slide3.xml") && ct.contains("/ppt/notesSlides/notesSlide2.xml")
    );
    // Masters, layouts and media are untouched.
    assert_raw_preserved(&before, &out.bytes, &out.modified_parts);

    let moved = apply_patches(
        &out.bytes,
        &ops(json!([
            { "op": "pptx_reorder_slides", "slide_ids": [257, 258, 256] },
            { "op": "pptx_delete_slide", "slide_index": 2, "slide_id": 256 },
        ])),
    )
    .unwrap();
    assert!(moved.preservation.ok, "{:?}", moved.preservation.issues);
    let deck = inspect_pptx(&moved.bytes).unwrap();
    let ids: Vec<u32> = deck.slides.iter().map(|s| s.slide_id).collect();
    assert_eq!(ids, [257, 258]);
    let names = entry_names(&moved.bytes);
    assert!(!names.contains(&"ppt/slides/slide1.xml".to_string()));
    assert!(!names.contains(&"ppt/notesSlides/notesSlide1.xml".to_string()));
    assert!(names.contains(&"ppt/media/image1.png".to_string()));
    let ct = entry_text(&moved.bytes, "[Content_Types].xml");
    assert!(!ct.contains("/ppt/slides/slide1.xml"));
    let diff = pill_office::diff_packages(&out.bytes, &moved.bytes).unwrap();
    assert!(diff
        .changes
        .iter()
        .any(|c| matches!(c, OfficeChange::SlideRemoved { .. })));
}

#[test]
fn slide_operations_fail_closed_on_unsafe_relationships() {
    // A chart on the slide: a copy would share the chart part.
    let parts = edit(pptx_parts(), "ppt/slides/_rels/slide2.xml.rels", |s| {
        s.replace(
            "</Relationships>",
            r#"<Relationship Id="rId7" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart" Target="../charts/chart1.xml"/></Relationships>"#,
        )
    });
    let mut parts = parts;
    parts.push(part(
        "ppt/charts/chart1.xml",
        r#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"/>"#,
    ));
    let err = apply_patches(
        &zip_of(&parts),
        &ops(json!([{ "op": "pptx_duplicate_slide", "slide_index": 1 }])),
    )
    .unwrap_err();
    assert!(refused(err).contains("chart"));
    // Another slide links to slide 1: deleting it would leave a dangling link.
    let parts = edit(pptx_parts(), "ppt/slides/_rels/slide2.xml.rels", |s| {
        s.replace(
            "</Relationships>",
            r#"<Relationship Id="rId8" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slide1.xml"/></Relationships>"#,
        )
    });
    let err = apply_patches(
        &zip_of(&parts),
        &ops(json!([{ "op": "pptx_delete_slide", "slide_index": 0 }])),
    )
    .unwrap_err();
    assert!(refused(err).contains("links to the slide"));
    // Reordering must name every slide once.
    let err = apply_patches(
        &pptx(),
        &ops(json!([{ "op": "pptx_reorder_slides", "slide_ids": [256, 256] }])),
    )
    .unwrap_err();
    assert!(matches!(err, PatchError::PreconditionFailed { .. }));
    // An animated shape is not deleted.
    let parts = edit(pptx_parts(), "ppt/slides/slide2.xml", |s| {
        s.replace(
            "</p:sld>",
            r#"<p:timing><p:tnLst><p:par><p:cTn id="1"><p:childTnLst><p:anim><p:cBhvr><p:tgtEl><p:spTgt spid="4"/></p:tgtEl></p:cBhvr></p:anim></p:childTnLst></p:cTn></p:par></p:tnLst></p:timing></p:sld>"#,
        )
    });
    let err = apply_patches(
        &zip_of(&parts),
        &ops(json!([{ "op": "pptx_delete_shape", "slide_index": 1, "shape": { "id": 4 } }])),
    )
    .unwrap_err();
    assert!(refused(err).contains("animated"));
}

#[test]
fn an_inherited_placeholder_takes_a_transform_of_its_own() {
    let before = pill_office::blank_pptx();
    let layout_title = (1_524_000, 1_122_363, 9_144_000, 2_387_600);
    let layout_subtitle = (1_524_000, 3_602_038, 9_144_000, 1_655_762);
    let tuple = |b: pill_office::pptx::Bounds| (b.x, b.y, b.cx, b.cy);
    let deck = inspect_pptx(&before).unwrap();
    assert_eq!(
        deck.slides[0].shapes[0].bounds.map(tuple),
        Some(layout_title)
    );
    // Half a piece is refused: the shape has no offset of its own yet.
    let err = apply_patches(
        &before,
        &ops(json!([{ "op": "pptx_set_shape_transform", "slide_index": 0, "shape": { "id": 2 }, "x": 914400 }])),
    )
    .unwrap_err();
    assert!(err.to_string().contains("give x and y"), "{err}");
    // An offset alone: its own place, the layout's size, written whole so
    // a renderer that merges no partial transform draws it there too.
    let out = apply_patches(
        &before,
        &ops(json!([{ "op": "pptx_set_shape_transform", "slide_index": 0, "shape": { "id": 2 }, "x": 914400, "y": 457200 }])),
    )
    .unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(r#"<p:spPr><a:xfrm><a:off x="914400" y="457200"/><a:ext cx="9144000" cy="2387600"/></a:xfrm></p:spPr>"#),
        "{slide}"
    );
    assert_eq!(
        inspect_pptx(&out.bytes).unwrap().slides[0].shapes[0]
            .bounds
            .map(tuple),
        Some((914400, 457200, layout_title.2, layout_title.3))
    );
    assert_raw_preserved(&before, &out.bytes, &out.modified_parts);
    // A rotation alone is kept on a transform with no pieces.
    let out = apply_patches(
        &before,
        &ops(json!([{ "op": "pptx_set_shape_transform", "slide_index": 0, "shape": { "id": 2 }, "rot": 60000 }])),
    )
    .unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(r#"<p:spPr><a:xfrm rot="60000"/></p:spPr>"#),
        "{slide}"
    );
    assert_eq!(
        inspect_pptx(&out.bytes).unwrap().slides[0].shapes[0]
            .bounds
            .map(tuple),
        Some(layout_title)
    );
    let out = apply_patches(
        &before,
        &ops(json!([{ "op": "pptx_set_shape_transform", "slide_index": 0, "slide_id": 256, "shape": { "id": 2 }, "x": 914400, "y": 457200, "cx": 5486400, "cy": 1371600 }])),
    )
    .unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(slide.contains(r#"<p:spPr><a:xfrm><a:off x="914400" y="457200"/><a:ext cx="5486400" cy="1371600"/></a:xfrm></p:spPr>"#), "{slide}");
    let deck = inspect_pptx(&out.bytes).unwrap();
    assert_eq!(
        deck.slides[0].shapes[0].bounds.map(tuple),
        Some((914400, 457200, 5486400, 1371600))
    );
    // The untouched subtitle still takes its layout's place.
    assert_eq!(
        deck.slides[0].shapes[1].bounds.map(tuple),
        Some(layout_subtitle)
    );
    assert_raw_preserved(&before, &out.bytes, &out.modified_parts);
}

#[test]
fn a_partial_transform_gets_its_missing_pieces() {
    let parts = blank_parts();
    let tuple = |b: pill_office::pptx::Bounds| (b.x, b.y, b.cx, b.cy);
    let with_title = |sp_pr: &str| {
        zip_of(&edit(parts.clone(), "ppt/slides/slide1.xml", |s| {
            s.replacen("<p:spPr/>", sp_pr, 1)
        }))
    };
    let set = |bytes: &[u8], v: serde_json::Value| {
        let mut op =
            json!({ "op": "pptx_set_shape_transform", "slide_index": 0, "shape": { "id": 2 } });
        op.as_object_mut()
            .unwrap()
            .extend(v.as_object().unwrap().clone());
        apply_patches(bytes, &ops(json!([op])))
    };

    // An offset alone (the layout's size): the canvas's whole box adds the
    // extent; the box lands where it was dropped.
    let before = with_title("<p:spPr><a:xfrm><a:off x=\"10\" y=\"20\"/></a:xfrm></p:spPr>");
    assert_eq!(
        inspect_pptx(&before).unwrap().slides[0].shapes[0]
            .bounds
            .map(tuple),
        Some((10, 20, 9_144_000, 2_387_600))
    );
    let out = set(&before, json!({ "x": 30, "y": 40, "cx": 50, "cy": 60 })).unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(r#"<a:xfrm><a:off x="30" y="40"/><a:ext cx="50" cy="60"/></a:xfrm>"#),
        "{slide}"
    );
    assert_eq!(
        inspect_pptx(&out.bytes).unwrap().slides[0].shapes[0]
            .bounds
            .map(tuple),
        Some((30, 40, 50, 60))
    );
    assert_raw_preserved(&before, &out.bytes, &out.modified_parts);
    // A move alone fills in the layout's extent: the box is whole in the
    // file.
    let out = set(&before, json!({ "x": 30, "y": 40 })).unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(
            r#"<a:xfrm><a:off x="30" y="40"/><a:ext cx="9144000" cy="2387600"/></a:xfrm>"#
        ),
        "{slide}"
    );
    // Half an extent cannot be written.
    let err = set(&before, json!({ "cx": 50 })).unwrap_err();
    assert!(err.to_string().contains("give cx and cy"), "{err}");

    // An empty transform (rotation kept): both pieces are added, in order.
    let before = with_title("<p:spPr><a:xfrm rot=\"60000\"/></p:spPr>");
    let out = set(&before, json!({ "x": 1, "y": 2, "cx": 3, "cy": 4 })).unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide
            .contains(r#"<a:xfrm rot="60000"><a:off x="1" y="2"/><a:ext cx="3" cy="4"/></a:xfrm>"#),
        "{slide}"
    );
    let err = set(&before, json!({ "x": 1 })).unwrap_err();
    assert!(err.to_string().contains("give x and y"), "{err}");

    // An extent alone: a move adds the offset before it.
    let before = with_title("<p:spPr><a:xfrm><a:ext cx=\"5\" cy=\"6\"/></a:xfrm></p:spPr>");
    let out = set(&before, json!({ "x": 1, "y": 2 })).unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(r#"<a:xfrm><a:off x="1" y="2"/><a:ext cx="5" cy="6"/></a:xfrm>"#),
        "{slide}"
    );
}

#[test]
fn a_placeholder_with_no_shape_properties_is_moved() {
    let parts = blank_parts();
    let layout_title = (1_524_000, 1_122_363, 9_144_000, 2_387_600);
    let layout_subtitle = (1_524_000, 3_602_038, 9_144_000, 1_655_762);
    let tuple = |b: pill_office::pptx::Bounds| (b.x, b.y, b.cx, b.cy);
    let set = |bytes: &[u8], id: u32, v: serde_json::Value| {
        let mut op =
            json!({ "op": "pptx_set_shape_transform", "slide_index": 0, "shape": { "id": id } });
        op.as_object_mut()
            .unwrap()
            .extend(v.as_object().unwrap().clone());
        apply_patches(bytes, &ops(json!([op])))
    };
    let bounds = |bytes: &[u8], at: usize| {
        inspect_pptx(bytes).unwrap().slides[0].shapes[at]
            .bounds
            .map(tuple)
    };
    let slide_with = |shape: &str| {
        zip_of(&edit(parts.clone(), "ppt/slides/slide1.xml", |s| {
            s.replacen("</p:spTree>", &format!("{shape}</p:spTree>"), 1)
        }))
    };

    // The centred title with no `p:spPr` at all: placed by its layout.
    let before = zip_of(&edit(parts.clone(), "ppt/slides/slide1.xml", |s| {
        s.replacen("<p:spPr/>", "", 1)
    }));
    assert!(entry_text(&before, "ppt/slides/slide1.xml")
        .contains(r#"<p:ph type="ctrTitle"/></p:nvPr></p:nvSpPr><p:txBody>"#));
    assert_eq!(bounds(&before, 0), Some(layout_title));
    // A whole box: shape properties go in after the non-visual ones.
    let out = set(&before, 2, json!({ "x": 1, "y": 2, "cx": 3, "cy": 4 })).unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(r#"</p:nvSpPr><p:spPr><a:xfrm><a:off x="1" y="2"/><a:ext cx="3" cy="4"/></a:xfrm></p:spPr><p:txBody>"#),
        "{slide}"
    );
    assert_eq!(bounds(&out.bytes, 0), Some((1, 2, 3, 4)));
    assert_eq!(bounds(&out.bytes, 1), Some(layout_subtitle));
    assert_raw_preserved(&before, &out.bytes, &out.modified_parts);
    // An offset alone, with rotation: the layout's size, written whole.
    let out = set(&before, 2, json!({ "x": 5, "y": 6, "rot": 120000 })).unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(r#"</p:nvSpPr><p:spPr><a:xfrm rot="120000"><a:off x="5" y="6"/><a:ext cx="9144000" cy="2387600"/></a:xfrm></p:spPr>"#),
        "{slide}"
    );
    assert_eq!(
        bounds(&out.bytes, 0),
        Some((5, 6, layout_title.2, layout_title.3))
    );
    // An extent alone: the layout's place, written first.
    let out = set(&before, 2, json!({ "cx": 7, "cy": 8 })).unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(r#"<p:spPr><a:xfrm><a:off x="1524000" y="1122363"/><a:ext cx="7" cy="8"/></a:xfrm></p:spPr>"#),
        "{slide}"
    );
    // Half a piece is still refused.
    let err = set(&before, 2, json!({ "cy": 4 })).unwrap_err();
    assert!(err.to_string().contains("give cx and cy"), "{err}");

    // A picture placeholder with none: after its picture fill.
    let before = slide_with("<p:pic><p:nvPicPr><p:cNvPr id=\"4\" name=\"Picture 3\"/><p:cNvPicPr/><p:nvPr><p:ph type=\"pic\" idx=\"1\"/></p:nvPr></p:nvPicPr><p:blipFill/></p:pic>");
    assert_eq!(bounds(&before, 2), Some(layout_subtitle));
    let out = set(&before, 4, json!({ "x": 7, "y": 8 })).unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(r#"<p:blipFill/><p:spPr><a:xfrm><a:off x="7" y="8"/><a:ext cx="9144000" cy="1655762"/></a:xfrm></p:spPr></p:pic>"#),
        "{slide}"
    );
    assert_eq!(
        bounds(&out.bytes, 2),
        Some((7, 8, layout_subtitle.2, layout_subtitle.3))
    );
    assert_raw_preserved(&before, &out.bytes, &out.modified_parts);

    // A shape that is no placeholder has nothing to take the rest from: a
    // box of its own needs all four.
    let before = slide_with("<p:sp><p:nvSpPr><p:cNvPr id=\"9\" name=\"Box\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/></p:sp>");
    let err = set(&before, 9, json!({ "x": 1, "y": 2 })).unwrap_err();
    assert!(err.to_string().contains("give x, y, cx and cy"), "{err}");
    let out = set(&before, 9, json!({ "x": 1, "y": 2, "cx": 3, "cy": 4 })).unwrap();
    assert_eq!(bounds(&out.bytes, 2), Some((1, 2, 3, 4)));
    // While a partial transform it already has stays its own.
    let before = slide_with("<p:sp><p:nvSpPr><p:cNvPr id=\"9\" name=\"Box\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"1\" y=\"2\"/></a:xfrm></p:spPr></p:sp>");
    let out = set(&before, 9, json!({ "x": 5, "y": 6 })).unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(r#"<a:xfrm><a:off x="5" y="6"/></a:xfrm>"#),
        "{slide}"
    );
}

/// The blank deck's parts, to edit.
fn blank_parts() -> Parts {
    use std::io::{Cursor, Read};
    let mut a = zip::ZipArchive::new(Cursor::new(pill_office::blank_pptx())).unwrap();
    (0..a.len())
        .map(|i| {
            let mut f = a.by_index(i).unwrap();
            let mut v = Vec::new();
            f.read_to_end(&mut v).unwrap();
            (f.name().unwrap().into_owned(), v)
        })
        .collect()
}

/// One operation on slide 0's shape `id`, with `v`'s fields.
fn on_shape(
    bytes: &[u8],
    op: &str,
    id: u32,
    v: serde_json::Value,
) -> Result<pill_office::PatchResult, PatchError> {
    let mut o = json!({ "op": op, "slide_index": 0, "shape": { "id": id } });
    o.as_object_mut()
        .unwrap()
        .extend(v.as_object().unwrap().clone());
    apply_patches(bytes, &ops(json!([o])))
}

fn slide_bounds(bytes: &[u8], at: usize) -> Option<(i64, i64, i64, i64)> {
    inspect_pptx(bytes).unwrap().slides[0].shapes[at]
        .bounds
        .map(|b| (b.x, b.y, b.cx, b.cy))
}

#[test]
fn a_connector_or_picture_with_no_shape_properties_takes_them_at_their_slot() {
    let parts = blank_parts();
    let slide_with = |shape: &str| {
        zip_of(&edit(parts.clone(), "ppt/slides/slide1.xml", |s| {
            s.replacen("</p:spTree>", &format!("{shape}</p:spTree>"), 1)
        }))
    };
    let set = |b: &[u8], id, v| on_shape(b, "pptx_set_shape_transform", id, v);

    // A connector with no `p:spPr`: no placeholder, so a box needs all four,
    // written after its non-visual properties.
    let before = slide_with("<p:cxnSp><p:nvCxnSpPr><p:cNvPr id=\"9\" name=\"Connector 8\"/><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr></p:cxnSp>");
    let err = set(&before, 9, json!({ "x": 1, "y": 2 })).unwrap_err();
    assert!(err.to_string().contains("give x, y, cx and cy"), "{err}");
    let out = set(&before, 9, json!({ "x": 1, "y": 2, "cx": 3, "cy": 4 })).unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(r#"</p:nvCxnSpPr><p:spPr><a:xfrm><a:off x="1" y="2"/><a:ext cx="3" cy="4"/></a:xfrm></p:spPr></p:cxnSp>"#),
        "{slide}"
    );
    assert_eq!(slide_bounds(&out.bytes, 2), Some((1, 2, 3, 4)));
    assert_raw_preserved(&before, &out.bytes, &out.modified_parts);

    // A picture placeholder with no picture fill either: right after its
    // non-visual properties, the layout's size filled in.
    let before = slide_with("<p:pic><p:nvPicPr><p:cNvPr id=\"4\" name=\"Picture 3\"/><p:cNvPicPr/><p:nvPr><p:ph type=\"pic\" idx=\"1\"/></p:nvPr></p:nvPicPr></p:pic>");
    let out = set(&before, 4, json!({ "x": 7, "y": 8 })).unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(r#"</p:nvPicPr><p:spPr><a:xfrm><a:off x="7" y="8"/><a:ext cx="9144000" cy="1655762"/></a:xfrm></p:spPr></p:pic>"#),
        "{slide}"
    );
    assert_eq!(
        slide_bounds(&out.bytes, 2),
        Some((7, 8, 9_144_000, 1_655_762))
    );
}

#[test]
fn a_rotation_alone_keeps_the_placeholders_box() {
    let parts = blank_parts();
    let layout_title = (1_524_000, 1_122_363, 9_144_000, 2_387_600);
    let set = |b: &[u8], v| on_shape(b, "pptx_set_shape_transform", 2, v);

    // A partial transform of its own (an offset alone): the rotation lands
    // and the box is completed from the layout, so it is whole in the file.
    let before = zip_of(&edit(parts.clone(), "ppt/slides/slide1.xml", |s| {
        s.replacen(
            "<p:spPr/>",
            "<p:spPr><a:xfrm><a:off x=\"10\" y=\"20\"/></a:xfrm></p:spPr>",
            1,
        )
    }));
    let out = set(&before, json!({ "rot": 60000 })).unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(r#"<a:xfrm rot="60000"><a:off x="10" y="20"/><a:ext cx="9144000" cy="2387600"/></a:xfrm>"#),
        "{slide}"
    );
    assert_eq!(
        slide_bounds(&out.bytes, 0),
        Some((10, 20, layout_title.2, layout_title.3))
    );
    // An extent alone: the layout's place goes in first.
    let before = zip_of(&edit(parts.clone(), "ppt/slides/slide1.xml", |s| {
        s.replacen(
            "<p:spPr/>",
            "<p:spPr><a:xfrm><a:ext cx=\"5\" cy=\"6\"/></a:xfrm></p:spPr>",
            1,
        )
    }));
    let out = set(&before, json!({ "rot": 60000 })).unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(
            r#"<a:xfrm rot="60000"><a:off x="1524000" y="1122363"/><a:ext cx="5" cy="6"/></a:xfrm>"#
        ),
        "{slide}"
    );

    // No `p:spPr` at all: an empty rotated transform goes in at its slot,
    // and the box is still the layout's.
    let before = zip_of(&edit(parts.clone(), "ppt/slides/slide1.xml", |s| {
        s.replacen("<p:spPr/>", "", 1)
    }));
    let out = set(&before, json!({ "rot": 60000 })).unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(r#"</p:nvSpPr><p:spPr><a:xfrm rot="60000"/></p:spPr><p:txBody>"#),
        "{slide}"
    );
    assert_eq!(slide_bounds(&out.bytes, 0), Some(layout_title));
    assert_raw_preserved(&before, &out.bytes, &out.modified_parts);
}

#[test]
fn a_placeholder_completes_only_the_piece_it_lacks() {
    let parts = blank_parts();
    // A date placeholder: neither the layout nor the master has one.
    let date = |sp_pr: &str| {
        format!("<p:sp><p:nvSpPr><p:cNvPr id=\"9\" name=\"Date 8\"/><p:cNvSpPr/><p:nvPr><p:ph type=\"dt\" idx=\"10\"/></p:nvPr></p:nvSpPr>{sp_pr}</p:sp>")
    };
    let on_slide = |parts: Parts, sp_pr: &str| {
        zip_of(&edit(parts, "ppt/slides/slide1.xml", |s| {
            s.replacen("</p:spTree>", &format!("{}</p:spTree>", date(sp_pr)), 1)
        }))
    };
    let set = |b: &[u8], v| on_shape(b, "pptx_set_shape_transform", 9, v);

    // A placeholder with nothing to inherit has no box to take the rest from.
    let before = on_slide(parts.clone(), "<p:spPr/>");
    assert_eq!(slide_bounds(&before, 2), None);
    let err = set(&before, json!({ "x": 1, "y": 2 })).unwrap_err();
    assert!(err.to_string().contains("give x, y, cx and cy"), "{err}");
    let out = set(&before, json!({ "x": 1, "y": 2, "cx": 3, "cy": 4 })).unwrap();
    assert_eq!(slide_bounds(&out.bytes, 2), Some((1, 2, 3, 4)));
    // With no `p:spPr` at all, the same.
    let before = on_slide(parts.clone(), "");
    let err = set(&before, json!({ "cx": 3, "cy": 4 })).unwrap_err();
    assert!(err.to_string().contains("give x, y, cx and cy"), "{err}");

    // Its layout gives an extent alone, and no master placeholder gives an
    // offset: an offset written onto it takes the layout's extent.
    let with_layout = edit(parts.clone(), "ppt/slideLayouts/slideLayout1.xml", |s| {
        s.replacen(
            "</p:spTree>",
            &format!(
                "{}</p:spTree>",
                date("<p:spPr><a:xfrm><a:ext cx=\"2743200\" cy=\"365125\"/></a:xfrm></p:spPr>")
            ),
            1,
        )
    });
    let before = on_slide(
        with_layout.clone(),
        "<p:spPr><a:xfrm><a:off x=\"1\" y=\"2\"/></a:xfrm></p:spPr>",
    );
    assert_eq!(slide_bounds(&before, 2), Some((1, 2, 2_743_200, 365_125)));
    let out = set(&before, json!({ "x": 5, "y": 6 })).unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(r#"<a:xfrm><a:off x="5" y="6"/><a:ext cx="2743200" cy="365125"/></a:xfrm>"#),
        "{slide}"
    );
    assert_eq!(
        slide_bounds(&out.bytes, 2),
        Some((5, 6, 2_743_200, 365_125))
    );
    assert_raw_preserved(&before, &out.bytes, &out.modified_parts);
    // From no transform of its own: an offset takes the layout's extent too,
    // while an extent has no offset to take.
    let before = on_slide(with_layout, "<p:spPr/>");
    let out = set(&before, json!({ "x": 5, "y": 6 })).unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(r#"<p:spPr><a:xfrm><a:off x="5" y="6"/><a:ext cx="2743200" cy="365125"/></a:xfrm></p:spPr>"#),
        "{slide}"
    );
    let err = set(&before, json!({ "cx": 3, "cy": 4 })).unwrap_err();
    assert!(err.to_string().contains("give x, y, cx and cy"), "{err}");
}

#[test]
fn a_style_on_a_shape_with_no_shape_properties_adds_them_at_their_slot() {
    let parts = blank_parts();
    let style = |b: &[u8], id, v| on_shape(b, "pptx_set_shape_style", id, json!({ "style": v }));

    // The centred title with no `p:spPr`: fill and outline go in after its
    // non-visual properties, in schema order.
    let before = zip_of(&edit(parts.clone(), "ppt/slides/slide1.xml", |s| {
        s.replacen("<p:spPr/>", "", 1)
    }));
    let out = style(
        &before,
        2,
        json!({ "line_width": 12700, "line_color": "00ff00", "fill": "ff0000" }),
    )
    .unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(r#"</p:nvSpPr><p:spPr><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill><a:ln w="12700"><a:solidFill><a:srgbClr val="00FF00"/></a:solidFill></a:ln></p:spPr><p:txBody>"#),
        "{slide}"
    );
    assert_eq!(
        slide_bounds(&out.bytes, 0),
        Some((1_524_000, 1_122_363, 9_144_000, 2_387_600))
    );
    assert_raw_preserved(&before, &out.bytes, &out.modified_parts);
    // A transform after it in the same batch lands before the fill.
    let out = apply_patches(
        &before,
        &ops(json!([
            { "op": "pptx_set_shape_style", "slide_index": 0, "shape": { "id": 2 }, "style": { "fill": "none" } },
            { "op": "pptx_set_shape_transform", "slide_index": 0, "shape": { "id": 2 }, "x": 1, "y": 2, "cx": 3, "cy": 4 },
        ])),
    )
    .unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(r#"</p:nvSpPr><p:spPr><a:xfrm><a:off x="1" y="2"/><a:ext cx="3" cy="4"/></a:xfrm><a:noFill/></p:spPr><p:txBody>"#),
        "{slide}"
    );

    // A connector with none: an outline alone.
    let before = zip_of(&edit(parts.clone(), "ppt/slides/slide1.xml", |s| {
        s.replacen("</p:spTree>", "<p:cxnSp><p:nvCxnSpPr><p:cNvPr id=\"9\" name=\"Connector 8\"/><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr></p:cxnSp></p:spTree>", 1)
    }));
    let out = style(&before, 9, json!({ "line_color": "0000ff" })).unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(r#"</p:nvCxnSpPr><p:spPr><a:ln><a:solidFill><a:srgbClr val="0000FF"/></a:solidFill></a:ln></p:spPr></p:cxnSp>"#),
        "{slide}"
    );
}

#[test]
fn a_media_picture_moves_but_is_not_restyled_or_deleted() {
    let video = r#"<p:pic><p:nvPicPr><p:cNvPr id="9" name="Video 1"/><p:cNvPicPr/><p:nvPr><a:videoFile r:link="rId8"/></p:nvPr></p:nvPicPr><p:blipFill/><p:spPr/></p:pic>"#;
    let parts = edit(blank_parts(), "ppt/slides/slide1.xml", |s| {
        s.replacen("</p:spTree>", &format!("{video}</p:spTree>"), 1)
    });
    let parts = edit(parts, "ppt/slides/_rels/slide1.xml.rels", |s| {
        s.replacen(
            "</Relationships>",
            r#"<Relationship Id="rId8" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/video" Target="https://example.com/clip.mp4" TargetMode="External"/></Relationships>"#,
            1,
        )
    });
    let before = zip_of(&parts);

    // The canvas locks it: an agent may not restyle it either.
    for style in [
        json!({ "fill": "ff0000" }),
        json!({ "line_color": "00ff00", "line_width": 12700 }),
        json!({ "fill": "none" }),
    ] {
        let err = on_shape(
            &before,
            "pptx_set_shape_style",
            9,
            json!({ "style": style }),
        )
        .unwrap_err();
        assert!(
            matches!(err, PatchError::Unsupported { .. }),
            "{style}: {err:?}"
        );
        assert!(err.to_string().contains("media"), "{err}");
    }
    let err = on_shape(&before, "pptx_delete_shape", 9, json!({})).unwrap_err();
    assert!(matches!(err, PatchError::Unsupported { .. }), "{err:?}");

    // It still moves.
    let out = on_shape(
        &before,
        "pptx_set_shape_transform",
        9,
        json!({ "x": 1, "y": 2, "cx": 3, "cy": 4 }),
    )
    .unwrap();
    assert_eq!(slide_bounds(&out.bytes, 2), Some((1, 2, 3, 4)));
}

// -- new text in an empty, styled paragraph takes its end mark's format -----

const WELCOME: &str = r#"<a:p><a:pPr algn="l"/><a:r><a:rPr lang="en-US" sz="2400" b="1"/><a:t>Welcome</a:t></a:r><a:endParaRPr lang="en-US"/></a:p>"#;

/// The fixture deck with its slide-1 title holding one empty paragraph that
/// ends with `end_mark`.
fn deck_with_empty_title(end_mark: &str) -> Vec<u8> {
    zip_of(&edit(pptx_parts(), "ppt/slides/slide1.xml", |s| {
        s.replacen(
            WELCOME,
            &format!(r#"<a:p><a:pPr algn="ctr"/>{end_mark}</a:p>"#),
            1,
        )
    }))
}

/// Every element of `xml` closes in order (a well-formed fragment).
fn assert_balanced(xml: &str) {
    let mut open: Vec<&str> = Vec::new();
    let mut rest = xml;
    while let Some(at) = rest.find('<') {
        let tag_end = rest[at..].find('>').unwrap() + at;
        let tag = &rest[at + 1..tag_end];
        if let Some(name) = tag.strip_prefix('/') {
            assert_eq!(open.pop(), Some(name.trim_end()), "{xml}");
        } else if !tag.ends_with('/') && !tag.starts_with('?') {
            open.push(tag.split_whitespace().next().unwrap());
        }
        rest = &rest[tag_end + 1..];
    }
    assert!(open.is_empty(), "unclosed {open:?} in {xml}");
}

#[test]
fn shape_text_in_an_empty_paragraph_inherits_its_end_mark() {
    const END: &str = r#"<a:endParaRPr sz="2800" b="1" u="dbl" cap="all"><a:solidFill><a:schemeClr val="accent1"/></a:solidFill><a:latin typeface="+mj-lt"/></a:endParaRPr>"#;
    const RPR: &str = r#"<a:rPr sz="2800" b="1" u="dbl" cap="all"><a:solidFill><a:schemeClr val="accent1"/></a:solidFill><a:latin typeface="+mj-lt"/></a:rPr>"#;
    let before = deck_with_empty_title(END);
    let deck = inspect_pptx(&before).unwrap();
    assert_eq!(deck.slides[0].shapes[0].text, "");
    let out = apply_patches(
        &before,
        &ops(json!([{ "op": "pptx_replace_shape_text", "slide_index": 0, "shape": { "id": 2 }, "expect_text": "", "new_text": "Quarterly Review" }])),
    )
    .unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    // Every attribute and child of the end mark is the new run's; the end
    // mark itself stays as it was.
    let want = format!(
        r#"<a:p><a:pPr algn="ctr"/><a:r>{RPR}<a:t>Quarterly Review</a:t></a:r>{END}</a:p>"#
    );
    assert!(slide.contains(&want), "{slide}");
    assert_eq!(slide.matches(END).count(), 1, "{slide}");
    assert_balanced(&slide);
    assert_raw_preserved(&before, &out.bytes, &out.modified_parts);

    // It reads back as a styled run, and edits again by its text.
    let shape = &inspect_pptx(&out.bytes).unwrap().slides[0].shapes[0];
    assert_eq!(shape.text, "Quarterly Review");
    assert_eq!(shape.font_size_pt, Some(28.0));
    assert_eq!(shape.bold, Some(true));
    assert_eq!(shape.underline, Some(true));
    let again = apply_patches(
        &out.bytes,
        &ops(json!([{ "op": "pptx_replace_shape_text", "slide_index": 0, "shape": { "id": 2 }, "expect_text": "Quarterly Review", "new_text": "Q4 Review" }])),
    )
    .unwrap();
    let slide = entry_text(&again.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(&format!("<a:r>{RPR}<a:t>Q4 Review</a:t></a:r>{END}")),
        "{slide}"
    );
}

#[test]
fn end_mark_inheritance_covers_every_property_but_a_link() {
    // Theme fonts, scheme colour, spacing, caps, baseline, strike, italic,
    // East Asian and complex-script fonts: all carry over, in their order;
    // the end mark's hyperlink does not (the text would become a link).
    const END: &str = r#"<a:endParaRPr lang="ja-JP" altLang="en-US" sz="1800" i="1" u="dbl" strike="sngStrike" cap="small" spc="150" baseline="30000" dirty="0"><a:ln w="9525"><a:solidFill><a:srgbClr val="1F4E79"/></a:solidFill></a:ln><a:solidFill><a:schemeClr val="tx2"><a:lumMod val="75000"/></a:schemeClr></a:solidFill><a:latin typeface="+mn-lt"/><a:ea typeface="+mn-ea"/><a:cs typeface="Arial"/><a:hlinkClick r:id="rId9"/></a:endParaRPr>"#;
    const RPR: &str = r#"<a:rPr lang="ja-JP" altLang="en-US" sz="1800" i="1" u="dbl" strike="sngStrike" cap="small" spc="150" baseline="30000" dirty="0"><a:ln w="9525"><a:solidFill><a:srgbClr val="1F4E79"/></a:solidFill></a:ln><a:solidFill><a:schemeClr val="tx2"><a:lumMod val="75000"/></a:schemeClr></a:solidFill><a:latin typeface="+mn-lt"/><a:ea typeface="+mn-ea"/><a:cs typeface="Arial"/></a:rPr>"#;
    let before = deck_with_empty_title(END);
    // Two paragraphs, a line break in the first: each run and the break
    // take the end mark's properties.
    let out = apply_patches(
        &before,
        &ops(json!([{ "op": "pptx_replace_shape_text", "slide_index": 0, "shape": { "id": 2 }, "expect_text": "", "new_text": "東京\u{b}Tokyo\nOsaka" }])),
    )
    .unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    let end_no_link = END.replace(r#"<a:hlinkClick r:id="rId9"/>"#, "");
    let want = format!(
        r#"<a:p><a:pPr algn="ctr"/><a:r>{RPR}<a:t>東京</a:t></a:r><a:br>{RPR}</a:br><a:r>{RPR}<a:t>Tokyo</a:t></a:r>{end_no_link}</a:p><a:p><a:pPr algn="ctr"/><a:r>{RPR}<a:t>Osaka</a:t></a:r>{end_no_link}</a:p>"#
    );
    assert!(slide.contains(&want), "{slide}");
    assert!(!slide.contains("hlinkClick"), "{slide}");
    assert_balanced(&slide);
    assert_eq!(
        inspect_pptx(&out.bytes).unwrap().slides[0].shapes[0].text,
        "東京\u{b}Tokyo\nOsaka"
    );

    // A bare end mark gives a bare run, as before.
    let before = deck_with_empty_title(r#"<a:endParaRPr lang="en-US"/>"#);
    let out = apply_patches(
        &before,
        &ops(json!([{ "op": "pptx_replace_shape_text", "slide_index": 0, "shape": { "id": 2 }, "expect_text": "", "new_text": "Hi" }])),
    )
    .unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(slide.contains(r#"<a:p><a:pPr algn="ctr"/><a:r><a:rPr lang="en-US"/><a:t>Hi</a:t></a:r><a:endParaRPr lang="en-US"/></a:p>"#), "{slide}");

    // A paragraph with a run of its own keeps that run's format, never
    // the end mark's.
    let before = zip_of(&edit(pptx_parts(), "ppt/slides/slide1.xml", |s| {
        s.replacen(
            WELCOME,
            &WELCOME.replace(r#"<a:endParaRPr lang="en-US"/>"#, END),
            1,
        )
    }));
    let out = apply_patches(
        &before,
        &ops(json!([{ "op": "pptx_replace_shape_text", "slide_index": 0, "shape": { "id": 2 }, "expect_text": "Welcome", "new_text": "Hello" }])),
    )
    .unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(&format!(
            r#"<a:r><a:rPr lang="en-US" sz="2400" b="1"/><a:t>Hello</a:t></a:r>{end_no_link}</a:p>"#
        )),
        "{slide}"
    );
}

#[test]
fn shape_text_takes_the_first_run_in_the_body_over_an_empty_lines_end_mark() {
    // A deliberate small spacer line above the styled text: new text is
    // formatted like the text, not like the spacer's end mark.
    let spacer = r#"<a:p><a:endParaRPr lang="en-US" sz="800"/></a:p>"#;
    let styled = r#"<a:p><a:r><a:rPr lang="en-US" sz="2400" b="1"/><a:t>Welcome</a:t></a:r><a:endParaRPr lang="en-US" sz="2400"/></a:p>"#;
    let before = zip_of(&edit(pptx_parts(), "ppt/slides/slide1.xml", |s| {
        s.replacen(WELCOME, &format!("{spacer}{styled}"), 1)
    }));
    assert_eq!(
        inspect_pptx(&before).unwrap().slides[0].shapes[0].text,
        "\nWelcome"
    );
    let out = apply_patches(
        &before,
        &ops(json!([{ "op": "pptx_replace_shape_text", "slide_index": 0, "shape": { "id": 2 }, "expect_text": "\nWelcome", "new_text": "Hello" }])),
    )
    .unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(r#"<a:r><a:rPr lang="en-US" sz="2400" b="1"/><a:t>Hello</a:t></a:r>"#),
        "{slide}"
    );
    assert!(
        !slide.contains(r#"<a:rPr lang="en-US" sz="800"/>"#),
        "{slide}"
    );
    assert_eq!(
        inspect_pptx(&out.bytes).unwrap().slides[0].shapes[0].font_size_pt,
        Some(24.0)
    );
}

#[test]
fn an_end_mark_closed_with_a_space_converts_cleanly() {
    // `</a:endParaRPr >` is legal XML: the new run's properties close as
    // `</a:rPr>`, for the whole-shape and the range edit alike.
    const END: &str = r#"<a:endParaRPr sz="2800" b="1"><a:latin typeface="+mj-lt"/><a:hlinkClick r:id="rId9"/></a:endParaRPr >"#;
    const RPR: &str = r#"<a:rPr sz="2800" b="1"><a:latin typeface="+mj-lt"/></a:rPr>"#;
    let before = deck_with_empty_title(END);
    let out = apply_patches(
        &before,
        &ops(json!([{ "op": "pptx_replace_shape_text", "slide_index": 0, "shape": { "id": 2 }, "expect_text": "", "new_text": "Title" }])),
    )
    .unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(&format!("<a:r>{RPR}<a:t>Title</a:t></a:r>")),
        "{slide}"
    );
    assert_balanced(&slide);
    assert_eq!(
        inspect_pptx(&out.bytes).unwrap().slides[0].shapes[0].font_size_pt,
        Some(28.0)
    );

    let out = apply_patches(
        &before,
        &ops(json!([{ "op": "pptx_replace_text_range", "slide_index": 0, "shape": { "id": 2 }, "paragraph_index": 0, "start": 0, "end": 0, "expect_text": "", "new_text": "Title" }])),
    )
    .unwrap();
    let slide = entry_text(&out.bytes, "ppt/slides/slide1.xml");
    assert!(
        slide.contains(&format!("<a:r>{RPR}<a:t>Title</a:t></a:r>")),
        "{slide}"
    );
}

// -- pptx_add_slide ----------------------------------------------------------

fn slide_ids(bytes: &[u8]) -> Vec<u32> {
    inspect_pptx(bytes)
        .unwrap()
        .slides
        .iter()
        .map(|s| s.slide_id)
        .collect()
}

/// Every part of a package whose parts are all text, as `Parts`.
fn parts_of(bytes: &[u8]) -> Parts {
    entry_names(bytes)
        .into_iter()
        .map(|n| {
            let t = entry_text(bytes, &n);
            part(&n, &t)
        })
        .collect()
}

fn layout_of(bytes: &[u8], slide_part: &str) -> String {
    let (dir, file) = slide_part.rsplit_once('/').unwrap();
    entry_text(bytes, &format!("{dir}/_rels/{file}.rels"))
}

#[test]
fn add_slide_appends_and_inserts_empty_slides() {
    let before = pptx();
    // Appended: after the last slide, on that slide's layout (the deck has
    // no master to search).
    let out = apply_patches(&before, &ops(json!([{ "op": "pptx_add_slide" }]))).unwrap();
    assert!(out.preservation.ok, "{:?}", out.preservation.issues);
    assert_eq!(slide_ids(&out.bytes), [256, 257, 258]);
    let deck = inspect_pptx(&out.bytes).unwrap();
    assert_eq!(deck.slides[2].part_path, "ppt/slides/slide3.xml");
    assert!(deck.slides[2].shapes.is_empty());
    assert_eq!(deck.slides[2].notes, None);
    let slide = entry_text(&out.bytes, "ppt/slides/slide3.xml");
    assert!(slide.contains(r#"<p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree>"#), "{slide}");
    assert!(slide.contains("<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"));
    let rels = layout_of(&out.bytes, "ppt/slides/slide3.xml");
    assert_eq!(rels.matches("<Relationship ").count(), 1, "{rels}");
    assert!(
        rels.contains(r#"/relationships/slideLayout" Target="../slideLayouts/slideLayout1.xml""#),
        "{rels}"
    );
    let ct = entry_text(&out.bytes, "[Content_Types].xml");
    assert!(ct.contains(r#"<Override PartName="/ppt/slides/slide3.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/>"#), "{ct}");
    let pres_rels = entry_text(&out.bytes, "ppt/_rels/presentation.xml.rels");
    assert!(
        pres_rels.contains(r#"Target="slides/slide3.xml""#),
        "{pres_rels}"
    );
    let mut touched = out.modified_parts.clone();
    touched.extend(out.added_parts.iter().cloned());
    assert_raw_preserved(&before, &out.bytes, &touched);
    let diff = pill_office::diff_packages(&before, &out.bytes).unwrap();
    assert!(diff.changes.iter().any(|c| matches!(
        c,
        OfficeChange::SlideAdded {
            slide_id: 258,
            slide_index: 2,
            ..
        }
    )));

    // First, then in the middle, then at the end, in one batch.
    let out = apply_patches(
        &before,
        &ops(json!([
            { "op": "pptx_add_slide", "position": 0 },
            { "op": "pptx_add_slide", "position": 2 },
            { "op": "pptx_add_slide", "position": 4 },
            { "op": "pptx_replace_shape_text", "slide_index": 1, "slide_id": 256, "shape": { "id": 2 }, "expect_text": "Welcome", "new_text": "Hello" },
        ])),
    )
    .unwrap();
    assert!(out.preservation.ok, "{:?}", out.preservation.issues);
    assert_eq!(slide_ids(&out.bytes), [258, 256, 259, 257, 260]);
    let deck = inspect_pptx(&out.bytes).unwrap();
    assert_eq!(deck.slides[1].title.as_deref(), Some("Hello"));
    assert_eq!(deck.slides[3].title.as_deref(), Some("Numbers"));
    for k in [0, 2, 4] {
        assert!(deck.slides[k].shapes.is_empty(), "slide {k}");
    }
    // Each in its own part, and the deck reads back whole in a later batch.
    let parts: std::collections::BTreeSet<&str> =
        deck.slides.iter().map(|s| s.part_path.as_str()).collect();
    assert_eq!(parts.len(), 5);
    let again = apply_patches(
        &out.bytes,
        &ops(json!([
            { "op": "pptx_add_slide", "position": 1 },
            { "op": "pptx_delete_slide", "slide_index": 0, "slide_id": 258 },
        ])),
    )
    .unwrap();
    assert!(again.preservation.ok, "{:?}", again.preservation.issues);
    assert_eq!(slide_ids(&again.bytes), [261, 256, 259, 257, 260]);
}

#[test]
fn add_slide_takes_follow_up_ops_in_the_same_batch() {
    let before = pptx();
    let out = apply_patches(
        &before,
        &ops(json!([
            { "op": "pptx_add_slide", "position": 1 },
            { "op": "pptx_add_text_box", "slide_index": 1, "x": 914400, "y": 914400, "cx": 4000000, "cy": 800000, "text": "Agenda" },
            { "op": "pptx_set_shape_style", "slide_index": 1, "shape": { "index": 0 }, "style": { "fill": "DDEBF7", "text": { "bold": true } } },
            { "op": "pptx_set_slide_background", "slide_index": 1, "color": "1F4E79" },
            { "op": "pptx_set_speaker_notes", "slide_index": 0, "expect_text": "Say hello", "new_text": "Say hi" },
        ])),
    )
    .unwrap();
    assert!(out.preservation.ok, "{:?}", out.preservation.issues);
    let deck = inspect_pptx(&out.bytes).unwrap();
    assert_eq!(
        deck.slides.iter().map(|s| s.slide_id).collect::<Vec<_>>(),
        [256, 258, 257]
    );
    let new = &deck.slides[1];
    assert_eq!(new.shapes.len(), 1);
    assert_eq!(new.shapes[0].text, "Agenda");
    assert_eq!(new.shapes[0].fill.as_deref(), Some("DDEBF7"));
    assert_eq!(new.shapes[0].bold, Some(true));
    assert_eq!(new.background.as_deref(), Some("1F4E79"));
    assert_eq!(deck.slides[0].notes.as_deref(), Some("Say hi"));
    assert_eq!(deck.slides[2].title.as_deref(), Some("Numbers"));
}

#[test]
fn add_slide_works_when_no_slide_could_be_copied() {
    // Every slide holds something a copy cannot take: an animation and a
    // table on one, a group and a chart on the other.
    let table = r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="9" name="Table 8"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="0" y="0"/><a:ext cx="100" cy="100"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblGrid><a:gridCol w="100"/></a:tblGrid><a:tr h="100"><a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:t>cell</a:t></a:r></a:p></a:txBody></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>"#;
    let group = r#"<p:grpSp><p:nvGrpSpPr><p:cNvPr id="10" name="Group 9"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="11" name="In group"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/></p:sp></p:grpSp><p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="12" name="Chart 11"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="0" y="0"/><a:ext cx="100" cy="100"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" r:id="rId7"/></a:graphicData></a:graphic></p:graphicFrame>"#;
    let timing = r#"<p:timing><p:tnLst><p:par><p:cTn id="1"><p:childTnLst><p:anim><p:cBhvr><p:tgtEl><p:spTgt spid="3"/></p:tgtEl></p:cBhvr></p:anim></p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>"#;
    let parts = edit(pptx_parts(), "ppt/slides/slide1.xml", |s| {
        s.replace("</p:spTree>", &format!("{table}</p:spTree>"))
            .replace("</p:sld>", &format!("{timing}</p:sld>"))
    });
    let parts = edit(parts, "ppt/slides/slide2.xml", |s| {
        s.replace("</p:spTree>", &format!("{group}</p:spTree>"))
            .replace("</p:sld>", &format!("{timing}</p:sld>"))
    });
    let mut parts = edit(parts, "ppt/slides/_rels/slide2.xml.rels", |s| {
        s.replace(
            "</Relationships>",
            r#"<Relationship Id="rId7" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart" Target="../charts/chart1.xml"/><Relationship Id="rId8" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/tags" Target="../tags/tag1.xml"/></Relationships>"#,
        )
    });
    parts.push(part(
        "ppt/charts/chart1.xml",
        r#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"/>"#,
    ));
    parts.push(part(
        "ppt/tags/tag1.xml",
        r#"<p:tagLst xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"/>"#,
    ));
    let before = zip_of(&parts);
    let err = apply_patches(
        &before,
        &ops(json!([{ "op": "pptx_duplicate_slide", "slide_index": 1 }])),
    )
    .unwrap_err();
    assert!(refused(err).contains("chart"));
    for position in [0, 1, 2] {
        let out = apply_patches(
            &before,
            &ops(json!([{ "op": "pptx_add_slide", "position": position }])),
        )
        .unwrap();
        assert!(out.preservation.ok, "{:?}", out.preservation.issues);
        let deck = inspect_pptx(&out.bytes).unwrap();
        assert_eq!(deck.slides.len(), 3);
        assert!(deck.slides[position].shapes.is_empty());
        // The new slide shares nothing but its layout.
        let rels = layout_of(&out.bytes, &deck.slides[position].part_path);
        assert_eq!(rels.matches("<Relationship ").count(), 1, "{rels}");
        let mut touched = out.modified_parts.clone();
        touched.extend(out.added_parts.iter().cloned());
        assert_raw_preserved(&before, &out.bytes, &touched);
    }
}

#[test]
fn add_slide_prefers_a_blank_layout() {
    // The blank deck has no blank layout: the slide it follows gives its
    // own (here Title and Content, which is not the master's first).
    let parts = edit(
        parts_of(&pill_office::blank_pptx()),
        "ppt/slides/_rels/slide1.xml.rels",
        |s| s.replace("slideLayout1.xml", "slideLayout2.xml"),
    );
    let before = zip_of(&parts);
    let out = apply_patches(&before, &ops(json!([{ "op": "pptx_add_slide" }]))).unwrap();
    assert!(out.preservation.ok, "{:?}", out.preservation.issues);
    assert_eq!(slide_ids(&out.bytes), [256, 257]);
    let rels = layout_of(&out.bytes, "ppt/slides/slide2.xml");
    assert!(
        rels.contains(r#"Target="../slideLayouts/slideLayout2.xml""#),
        "{rels}"
    );
    // The untouched blank deck: its one slide's layout.
    let out = apply_patches(
        &pill_office::blank_pptx(),
        &ops(json!([{ "op": "pptx_add_slide", "position": 0 }])),
    )
    .unwrap();
    assert!(out.preservation.ok, "{:?}", out.preservation.issues);
    let deck = inspect_pptx(&out.bytes).unwrap();
    assert_eq!(deck.slides[0].slide_id, 257);
    assert!(deck.slides[0].shapes.is_empty());
    let rels = layout_of(&out.bytes, &deck.slides[0].part_path);
    assert!(
        rels.contains(r#"Target="../slideLayouts/slideLayout1.xml""#),
        "{rels}"
    );

    // A blank layout on the master wins over the slide's own.
    let blank = edit(
        parts_of(&pill_office::blank_pptx()),
        "ppt/slideLayouts/slideLayout2.xml",
        |s| s.replace(r#"type="obj""#, r#"type="blank""#),
    );
    let out = apply_patches(&zip_of(&blank), &ops(json!([{ "op": "pptx_add_slide" }]))).unwrap();
    assert!(out.preservation.ok, "{:?}", out.preservation.issues);
    let rels = layout_of(&out.bytes, "ppt/slides/slide2.xml");
    assert!(
        rels.contains(r#"Target="../slideLayouts/slideLayout2.xml""#),
        "{rels}"
    );
    assert_eq!(rels.matches("<Relationship ").count(), 1, "{rels}");
}

#[test]
fn add_slide_into_an_empty_slide_list() {
    let blank = parts_of(&pill_office::blank_pptx());
    let empty_list = |to: &str| {
        let p = edit(blank.clone(), "ppt/presentation.xml", |s| {
            s.replace(
                r#"<p:sldIdLst><p:sldId id="256" r:id="rId2"/></p:sldIdLst>"#,
                to,
            )
        });
        edit(p, "ppt/_rels/presentation.xml.rels", |s| {
            s.replace(
                r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide1.xml"/>"#,
                "",
            )
        })
    };
    for list in ["<p:sldIdLst/>", "<p:sldIdLst></p:sldIdLst>", ""] {
        let before = zip_of(&empty_list(list));
        assert!(slide_ids(&before).is_empty());
        let out = apply_patches(
            &before,
            &ops(json!([
                { "op": "pptx_add_slide" },
                { "op": "pptx_add_slide", "position": 0 },
            ])),
        )
        .unwrap();
        assert!(out.preservation.ok, "{list}: {:?}", out.preservation.issues);
        assert_eq!(slide_ids(&out.bytes), [257, 256], "{list}");
        let pres = entry_text(&out.bytes, "ppt/presentation.xml");
        assert!(
            pres.contains(r#"</p:sldMasterIdLst><p:sldIdLst><p:sldId id="257" r:id="#),
            "{list}: {pres}"
        );
        // A master but no slide: its first layout.
        let deck = inspect_pptx(&out.bytes).unwrap();
        for s in &deck.slides {
            assert!(
                layout_of(&out.bytes, &s.part_path).contains("../slideLayouts/slideLayout1.xml")
            );
        }
    }
    // No slide and no master: there is no layout to take.
    let parts = edit(pptx_parts(), "ppt/presentation.xml", |s| {
        s.replace(
            r#"<p:sldIdLst><p:sldId id="256" r:id="rId2"/><p:sldId id="257" r:id="rId3"/></p:sldIdLst>"#,
            "<p:sldIdLst/>",
        )
    });
    let parts = edit(parts, "ppt/_rels/presentation.xml.rels", |s| {
        s.replace(
            r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide1.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide2.xml"/>"#,
            "",
        )
    });
    let err =
        apply_patches(&zip_of(&parts), &ops(json!([{ "op": "pptx_add_slide" }]))).unwrap_err();
    assert!(refused(err).contains("no slide layout"));
}

fn sectioned(parts: Parts) -> Parts {
    edit(parts, "ppt/presentation.xml", |s| {
        s.replace(
            "</p:presentation>",
            r#"<p:extLst><p:ext uri="{521415D9-36F7-43E2-AB2F-B90AF26B5E84}"><p14:sectionLst xmlns:p14="http://schemas.microsoft.com/office/powerpoint/2010/main"><p14:section name="Intro" id="{11111111-1111-1111-1111-111111111111}"><p14:sldIdLst><p14:sldId id="256"/></p14:sldIdLst></p14:section><p14:section name="Data" id="{22222222-2222-2222-2222-222222222222}"><p14:sldIdLst><p14:sldId id="257"/></p14:sldIdLst></p14:section></p14:sectionLst></p:ext></p:extLst></p:presentation>"#,
        )
    })
}

#[test]
fn add_slide_keeps_sections_whole() {
    let before = zip_of(&sectioned(pptx_parts()));
    let cases = [
        (
            0,
            r#"<p14:sldIdLst><p14:sldId id="258"/><p14:sldId id="256"/></p14:sldIdLst></p14:section><p14:section name="Data""#,
        ),
        (
            1,
            r#"<p14:sldIdLst><p14:sldId id="256"/><p14:sldId id="258"/></p14:sldIdLst></p14:section><p14:section name="Data""#,
        ),
        (
            2,
            r#"<p14:sldIdLst><p14:sldId id="257"/><p14:sldId id="258"/></p14:sldIdLst>"#,
        ),
    ];
    for (position, want) in cases {
        let out = apply_patches(
            &before,
            &ops(json!([{ "op": "pptx_add_slide", "position": position }])),
        )
        .unwrap();
        assert!(out.preservation.ok, "{:?}", out.preservation.issues);
        let pres = entry_text(&out.bytes, "ppt/presentation.xml");
        assert!(pres.contains(want), "{position}: {pres}");
        assert_eq!(pres.matches(r#"<p14:sldId id="258"/>"#).count(), 1);
        // The deck stays editable: the sections still match the slide list.
        let moved = apply_patches(
            &out.bytes,
            &ops(json!([{ "op": "pptx_add_slide", "position": position }])),
        )
        .unwrap();
        assert!(moved.preservation.ok);
    }
    // A slide in no section has nothing to place the new one by.
    let parts = edit(sectioned(pptx_parts()), "ppt/presentation.xml", |s| {
        s.replace(r#"<p14:sldId id="257"/>"#, "")
    });
    let err =
        apply_patches(&zip_of(&parts), &ops(json!([{ "op": "pptx_add_slide" }]))).unwrap_err();
    assert!(refused(err).contains("in no section"));
}

#[test]
fn add_slide_refuses_a_bad_position_or_a_stale_deck() {
    let before = pptx();
    let err = apply_patches(
        &before,
        &ops(json!([{ "op": "pptx_add_slide", "position": 3 }])),
    )
    .unwrap_err();
    assert!(
        matches!(&err, PatchError::InvalidPatch { reason, .. } if reason.contains("past the 2 slides")),
        "{err:?}"
    );
    let err = apply_patches(
        &before,
        &ops(json!([{ "op": "pptx_add_slide", "expected_hash": "0".repeat(64) }])),
    )
    .unwrap_err();
    assert!(
        matches!(err, PatchError::PreconditionFailed { .. }),
        "{err:?}"
    );
    // Unknown fields are refused.
    assert!(serde_json::from_value::<OfficePatch>(
        json!({ "op": "pptx_add_slide", "slide_index": 0 })
    )
    .is_err());
    let caps = pill_office::inspect_capabilities(&before)
        .unwrap()
        .operations;
    assert!(caps.iter().any(|o| o == "pptx_add_slide"));
}

// -- field spans -------------------------------------------------------------

fn field_parts() -> Parts {
    let shapes = concat!(
        // A slide number placeholder.
        r#"<p:sp><p:nvSpPr><p:cNvPr id="20" name="Slide Number 19"/><p:cNvSpPr/><p:nvPr><p:ph type="sldNum" idx="12"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:fld id="{B6F15528-21DE-4FAA-801E-634DDDAF4B2B}" type="slidenum"><a:rPr lang="en-US"/><a:t>‹#›</a:t></a:fld><a:endParaRPr lang="en-US"/></a:p></p:txBody></p:sp>"#,
        // A date placeholder that updates.
        r#"<p:sp><p:nvSpPr><p:cNvPr id="21" name="Date Placeholder 20"/><p:cNvSpPr/><p:nvPr><p:ph type="dt" sz="half" idx="10"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:fld id="{1D8BD707-D9CF-40AE-B4C6-C98DA3205C09}" type="datetime1"><a:rPr lang="en-US"/><a:t>12/20/2026</a:t></a:fld><a:endParaRPr lang="en-US"/></a:p></p:txBody></p:sp>"#,
        // A date placeholder with fixed text.
        r#"<p:sp><p:nvSpPr><p:cNvPr id="22" name="Date Placeholder 21"/><p:cNvSpPr/><p:nvPr><p:ph type="dt" sz="half" idx="10"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US"/><a:t>Q4 2026</a:t></a:r></a:p></p:txBody></p:sp>"#,
        // A text box: an empty field between runs, then text with a
        // multi-byte character and an emoji, a line break, and a field.
        r#"<p:sp><p:nvSpPr><p:cNvPr id="23" name="TextBox 22"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="100" cy="100"/></a:xfrm></p:spPr><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US"/><a:t>Hi</a:t></a:r><a:fld id="{2C2C2C2C-2C2C-2C2C-2C2C-2C2C2C2C2C2C}" type="datetime"/><a:r><a:rPr lang="en-US"/><a:t>!</a:t></a:r></a:p><a:p><a:r><a:rPr lang="en-US"/><a:t>Café 🎉</a:t></a:r><a:br><a:rPr lang="en-US"/></a:br><a:r><a:rPr lang="en-US"/><a:t>x</a:t></a:r><a:fld id="{3D3D3D3D-3D3D-3D3D-3D3D-3D3D3D3D3D3D}" type="slidenum"><a:rPr lang="en-US"/><a:t>7</a:t></a:fld><a:r><a:rPr lang="en-US"/><a:t> end</a:t></a:r></a:p></p:txBody></p:sp>"#,
    );
    edit(pptx_parts(), "ppt/slides/slide2.xml", |s| {
        s.replace("</p:spTree>", &format!("{shapes}</p:spTree>"))
    })
}

fn span(paragraph_index: usize, start: usize, end: usize, ty: &str) -> FieldSpan {
    FieldSpan {
        paragraph_index,
        start,
        end,
        field_type: Some(ty.to_string()),
    }
}

#[test]
fn field_spans_mark_slide_numbers_and_dates() {
    let deck = inspect_pptx(&zip_of(&field_parts())).unwrap();
    let shapes = &deck.slides[1].shapes;
    assert_eq!(shapes[3].field_spans, [span(0, 0, 3, "slidenum")]);
    assert_eq!(shapes[3].text, "‹#›");
    assert_eq!(shapes[4].field_spans, [span(0, 0, 10, "datetime1")]);
    // Fixed text is no field, and the key is left out.
    assert!(shapes[5].field_spans.is_empty());
    let v = serde_json::to_value(&shapes[5]).unwrap();
    assert!(v.get("field_spans").is_none(), "{v}");
    assert!(serde_json::to_value(&shapes[0])
        .unwrap()
        .get("field_spans")
        .is_none());
    // Counted as the range edit counts: code points, a break one.
    assert_eq!(shapes[6].text, "Hi!\nCafé 🎉\u{b}x7 end");
    assert_eq!(
        shapes[6].field_spans,
        [span(0, 2, 2, "datetime"), span(1, 8, 9, "slidenum")]
    );
    let v = serde_json::to_value(&shapes[6]).unwrap();
    assert_eq!(
        v["field_spans"],
        json!([
            { "paragraph_index": 0, "start": 2, "end": 2, "field_type": "datetime" },
            { "paragraph_index": 1, "start": 8, "end": 9, "field_type": "slidenum" },
        ])
    );
    // Old payloads with no spans read as before; a field with no type
    // leaves it out.
    let back: pill_office::pptx::ShapeSummary = serde_json::from_value(v).unwrap();
    assert_eq!(back.field_spans, shapes[6].field_spans);
    let untyped = FieldSpan {
        field_type: None,
        ..span(0, 1, 1, "x")
    };
    assert_eq!(
        serde_json::to_value(&untyped).unwrap(),
        json!({ "paragraph_index": 0, "start": 1, "end": 1 })
    );
}

#[test]
fn range_edits_beside_fields_apply_and_into_them_are_refused() {
    let before = zip_of(&field_parts());
    let range = |p: usize, start: usize, end: usize, expect: &str, new: &str| json!({ "op": "pptx_replace_text_range", "slide_index": 1, "shape": { "id": 23 }, "paragraph_index": p, "start": start, "end": end, "expect_text": expect, "new_text": new });
    // Beside a field: the run before it, the run after it, the text before
    // an empty field.
    let out = apply_patches(
        &before,
        &ops(json!([
            range(1, 9, 13, " end", " fin"),
            range(1, 7, 8, "x", "xyz"),
            range(0, 0, 2, "Hi", "Hey"),
        ])),
    )
    .unwrap();
    assert!(out.preservation.ok, "{:?}", out.preservation.issues);
    let shape = &inspect_pptx(&out.bytes).unwrap().slides[1].shapes[6];
    assert_eq!(shape.text, "Hey!\nCafé 🎉\u{b}xyz7 fin");
    // The fields moved with the text, and are still fields.
    assert_eq!(
        shape.field_spans,
        [span(0, 3, 3, "datetime"), span(1, 10, 11, "slidenum")]
    );
    // Into a field, across one, or across an empty one: refused.
    for (p, start, end, expect) in [
        (1, 8, 9, "7"),
        (1, 7, 10, "x7 "),
        (1, 5, 9, "🎉\u{b}x7"),
        (0, 1, 3, "i!"),
    ] {
        let err =
            apply_patches(&before, &ops(json!([range(p, start, end, expect, "-")]))).unwrap_err();
        assert!(refused(err).contains("a field"), "{p} {start}..{end}");
    }
}
