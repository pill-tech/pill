//! The JSON boundary the WebAssembly exports wrap, exercised natively: each
//! operation round-trips through bytes and is read back by Darkline's own
//! readers (inspect, text extraction).

use pill_pdf_wasm::api;
use reader_ops::Bytes;
use reader_ops::edit::{self, Op, TextBox, annots, forms};
use reader_ops::pdf::{Data, Dict, Obj, Ref, SaveOptions, StreamObj};
use serde_json::{Value, json};
use std::sync::Arc;

fn parse(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}

/// `n` Letter pages, page i saying "Page i+1 alpha SECRET-i+1" in Helvetica.
fn text_pdf(n: usize) -> Vec<u8> {
    let mut d = edit::new_blank(n, [612.0, 792.0]).unwrap();
    for i in 0..n {
        let item = TextBox {
            text: format!("Page {} alpha SECRET{}", i + 1, i + 1),
            rect: [72.0, 72.0, 540.0, 110.0],
            size: 18.0,
            ..TextBox::default()
        };
        d.apply(Op::AddText { page: i, item }).unwrap();
    }
    d.to_bytes(&SaveOptions::default()).unwrap()
}

fn reopen(bytes: &[u8]) -> edit::EditDoc {
    edit::open(Arc::new(Bytes::Owned(bytes.to_vec())), None, None).unwrap()
}

fn page_text(bytes: &[u8], page: usize) -> String {
    let doc = reader_core::Document::from_bytes(bytes.to_vec(), None).unwrap();
    doc.text_page(page).unwrap().text()
}

fn inspect(bytes: &[u8]) -> Value {
    parse(&api::inspect_pdf_json(bytes).unwrap())
}

fn apply(bytes: &[u8], ops: Value) -> (Vec<u8>, Value) {
    let (out, outcome) = api::apply_pdf_ops_json(bytes, &ops.to_string()).unwrap();
    (out, parse(&outcome))
}

fn refusal(r: Result<impl std::fmt::Debug, String>) -> Value {
    parse(&r.expect_err("refused"))
}

/// The bytes with each trailer's `/ID[<…> <…>]` blanked.
fn without_id(b: &[u8]) -> Vec<u8> {
    let mut out = b.to_vec();
    let mut at = 0;
    while let Some(k) = out[at..].windows(4).position(|w| w == b"/ID[") {
        let start = at + k + 4;
        let end = start + out[start..].iter().position(|c| *c == b']').unwrap_or(0);
        for c in &mut out[start..end] {
            *c = b'.';
        }
        at = end.max(start);
    }
    out
}

fn subtypes(i: &Value) -> Vec<String> {
    i["annotations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["subtype"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn inspect_reports_pages_and_editable() {
    let pdf = text_pdf(2);
    let i = inspect(&pdf);
    assert_eq!(i["page_count"], 2);
    assert_eq!(i["pages"][0]["width"], 612.0);
    assert_eq!(i["pages"][0]["height"], 792.0);
    assert_eq!(i["pages"][1]["rotation"], 0);
    assert_eq!(i["capabilities"]["level"], "editable");
    assert_eq!(i["encrypted"], false);
    assert_eq!(i["signed"], false);
    assert!(i["engine_version"].is_string());
    assert!(page_text(&pdf, 0).contains("SECRET1"));
}

#[test]
fn markup_round_trip() {
    let pdf = text_pdf(1);
    let ops = json!({ "date": "2026-12-18T10:00:00Z", "author": "Pill", "ops": [
        { "op": "highlight", "page": 0, "rects": [[72, 72, 300, 100]] },
        { "op": "underline", "page": 0, "rects": [[72, 72, 300, 100]], "color": [0, 0, 1] },
        { "op": "strike", "page": 0, "rects": [[72, 72, 300, 100]] },
        { "op": "note", "page": 0, "at": [400, 300], "contents": "Check this" },
        { "op": "ink", "page": 0, "strokes": [[[100, 400], [150, 420], [200, 410]]], "width": 3 },
        { "op": "rect", "page": 0, "rect": [100, 500, 250, 600] },
        { "op": "arrow", "page": 0, "from": [300, 500], "to": [400, 600] },
        { "op": "text_box", "page": 0, "rect": [300, 650, 540, 700], "text": "Reviewed", "size": 14 },
    ]});
    let (out, outcome) = apply(&pdf, ops.clone());
    assert_eq!(outcome["applied"], 8);
    assert!(out.len() > pdf.len());
    let i = inspect(&out);
    let kinds = subtypes(&i);
    for k in [
        "Highlight",
        "Underline",
        "StrikeOut",
        "Text",
        "Ink",
        "Square",
        "Line",
        "FreeText",
    ] {
        assert!(kinds.iter().any(|s| s == k), "{k} missing in {kinds:?}");
    }
    let note = i["annotations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["subtype"] == "Text")
        .unwrap();
    assert_eq!(note["contents"], "Check this");
    assert_eq!(note["editable"], true);
    assert_eq!(note["author"], "Pill");
    let text_box = i["annotations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["subtype"] == "FreeText")
        .unwrap();
    assert_eq!(text_box["contents"], "Reviewed");
    // Deterministic: the same operations make the same bytes, but for the
    // trailer's second /ID, which each save makes new (as PDF asks).
    let (again, _) = apply(&pdf, ops);
    assert_eq!(out.len(), again.len());
    assert_eq!(without_id(&out), without_id(&again));
    // The page's own text is untouched.
    assert!(page_text(&out, 0).contains("SECRET1"));
}

#[test]
fn stamp_and_drawn_signature() {
    let pdf = text_pdf(1);
    let (out, _) = apply(
        &pdf,
        json!([
            { "op": "stamp", "page": 0, "center": [300, 400], "width": 160, "text": "APPROVED" },
            { "op": "signature", "page": 0, "rect": [350, 600, 550, 660],
              "ink": { "kind": "strokes", "pad": [400, 160], "strokes": [[[10, 80], [60, 40], [120, 90], [200, 50]], [[220, 60], [300, 100]]] } },
        ]),
    );
    let i = inspect(&out);
    let stamps: Vec<&Value> = i["annotations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["subtype"] == "Stamp")
        .collect();
    assert_eq!(stamps.len(), 2, "{i}");
    assert!(stamps.iter().all(|s| s["editable"] == true));
    let sig = stamps
        .iter()
        .find(|s| s["rect"][0].as_f64().unwrap() > 340.0)
        .unwrap();
    let r = sig["rect"].as_array().unwrap();
    assert!(
        r[0].as_f64().unwrap() >= 349.0 && r[2].as_f64().unwrap() <= 551.0,
        "{sig}"
    );
}

/// A text field and a check box on page 1.
fn form_pdf() -> Vec<u8> {
    let mut d = reopen(&text_pdf(1));
    let op: Op = serde_json::from_value(json!({ "AddFields": { "specs": [
        { "name": "applicant", "page": 0, "rect": [72, 200, 300, 222], "kind": { "text": {} } },
        { "name": "agree", "page": 0, "rect": [72, 240, 86, 254], "kind": { "check": { "on_state": "Yes" } } },
    ]}}))
    .unwrap();
    d.apply(op).unwrap();
    d.to_bytes(&SaveOptions::default()).unwrap()
}

#[test]
fn form_fill() {
    let pdf = form_pdf();
    let i = inspect(&pdf);
    let fields = i["form_fields"].as_array().unwrap();
    let name = fields.iter().find(|f| f["name"] == "applicant").unwrap();
    assert_eq!(name["type"], "text");
    assert_eq!(name["widgets"][0]["page"], 0);
    let r = name["widgets"][0]["rect"].as_array().unwrap();
    assert!(
        (r[0].as_f64().unwrap() - 72.0).abs() < 1.0 && (r[1].as_f64().unwrap() - 200.0).abs() < 1.0,
        "{name}"
    );
    let (out, _) = apply(
        &pdf,
        json!([
            { "op": "set_field", "name": "applicant", "value": "Ada Lovelace" },
            { "op": "set_field", "name": "agree", "value": true },
        ]),
    );
    let i = inspect(&out);
    let fields = i["form_fields"].as_array().unwrap();
    assert_eq!(
        fields.iter().find(|f| f["name"] == "applicant").unwrap()["value"],
        "Ada Lovelace"
    );
    let agree = fields.iter().find(|f| f["name"] == "agree").unwrap();
    assert_eq!(agree["value"], "Yes", "{agree}");
    // A field that isn't there is a typed refusal with its index.
    let r = refusal(api::apply_pdf_ops_json(
        &pdf,
        &json!([{ "op": "set_field", "name": "nope", "value": "x" }]).to_string(),
    ));
    assert_eq!(r["code"], "invalid");
    assert_eq!(r["op_index"], 0);
}

#[test]
fn page_ops_rotate_reorder_delete_duplicate_insert() {
    let pdf = text_pdf(3);
    // Turn page 1, put page 3 first, drop page 2, show page 1 twice, then a
    // blank page at the end.
    let (out, outcome) = apply(
        &pdf,
        json!([
            { "op": "rotate", "pages": [0], "degrees": 90 },
            { "op": "set_pages", "order": [2, 0, 0] },
            { "op": "insert_blank", "at": 3 },
        ]),
    );
    assert_eq!(outcome["page_count"], 4);
    assert_eq!(outcome["mode"], "rewrite");
    let i = inspect(&out);
    assert_eq!(i["page_count"], 4);
    assert!(page_text(&out, 0).contains("SECRET3"));
    assert!(page_text(&out, 1).contains("SECRET1"));
    assert!(page_text(&out, 2).contains("SECRET1"));
    assert!(page_text(&out, 3).trim().is_empty());
    assert_eq!(i["pages"][1]["rotation"], 90);
    assert_eq!(i["pages"][1]["width"], 792.0);
    assert_eq!(i["pages"][0]["rotation"], 0);
    // The blank page takes the size of the page before it (turned: 792 wide).
    assert_eq!(i["pages"][3]["width"], 792.0);
    for p in 0..4 {
        assert!(!page_text(&out, p).contains("SECRET2"));
    }
}

#[test]
fn page_indices_follow_earlier_page_ops() {
    // A highlight on page 1 after the pages were swapped lands on the page
    // the user saw there: the one that was page 0.
    let pdf = text_pdf(2);
    let (out, _) = apply(
        &pdf,
        json!([
            { "op": "set_pages", "order": [1, 0] },
            { "op": "highlight", "page": 1, "rects": [[72, 72, 300, 100]] },
        ]),
    );
    assert!(page_text(&out, 1).contains("SECRET1"));
    let i = inspect(&out);
    let hl: Vec<&Value> = i["annotations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["subtype"] == "Highlight")
        .collect();
    assert_eq!(hl.len(), 1);
    assert_eq!(hl[0]["page"], 1);
    // set_pages composes: indices are the current order's.
    let (out, _) = apply(
        &pdf,
        json!([
            { "op": "set_pages", "order": [1, 0] },
            { "op": "set_pages", "order": [1] },
        ]),
    );
    assert_eq!(inspect(&out)["page_count"], 1);
    assert!(page_text(&out, 0).contains("SECRET1"));
}

#[test]
fn crop_and_uncrop() {
    let pdf = text_pdf(1);
    let (out, _) = apply(
        &pdf,
        json!([{ "op": "crop", "page": 0, "rect": [36, 36, 336, 436] }]),
    );
    let i = inspect(&out);
    assert_eq!(i["pages"][0]["width"], 300.0);
    assert_eq!(i["pages"][0]["height"], 400.0);
    let (back, _) = apply(&out, json!([{ "op": "uncrop", "pages": [0] }]));
    assert_eq!(inspect(&back)["pages"][0]["width"], 612.0);
}

#[test]
fn move_edit_and_delete_marks() {
    let pdf = text_pdf(1);
    let (marked, _) = apply(
        &pdf,
        json!([
            { "op": "rect", "page": 0, "rect": [100, 500, 200, 600] },
            { "op": "note", "page": 0, "at": [400, 300], "contents": "Before" },
            { "op": "stamp", "page": 0, "center": [300, 300], "width": 120, "text": "DRAFT" },
        ]),
    );
    let i = inspect(&marked);
    let find = |i: &Value, st: &str| {
        i["annotations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["subtype"] == st)
            .unwrap()
            .clone()
    };
    let (square, note, stamp) = (find(&i, "Square"), find(&i, "Text"), find(&i, "Stamp"));
    let (out, _) = apply(
        &marked,
        json!([
            { "op": "move_annot", "page": 0, "id": square["id"], "rect": [300, 500, 400, 600] },
            { "op": "move_annot", "page": 0, "id": stamp["id"], "rect": [50, 650, 170, 700] },
            { "op": "edit_note", "page": 0, "id": note["id"], "contents": "After" },
        ]),
    );
    let i2 = inspect(&out);
    let moved = find(&i2, "Square");
    assert!(moved["rect"][0].as_f64().unwrap() > 290.0, "{moved}");
    let st = find(&i2, "Stamp");
    assert!((st["rect"][0].as_f64().unwrap() - 50.0).abs() < 1.0, "{st}");
    assert_eq!(find(&i2, "Text")["contents"], "After");
    // Delete two of them.
    let (gone, outcome) = apply(
        &out,
        json!([
            { "op": "delete_annots", "items": [{ "page": 0, "id": find(&i2, "Square")["id"] }, { "page": 0, "id": find(&i2, "Stamp")["id"] }] },
        ]),
    );
    assert_eq!(outcome["removes_data"], json!(["removing annotations"]));
    assert_eq!(subtypes(&inspect(&gone)), vec!["Text".to_string()]);
    // A text mark can't be moved off its text.
    let (hl, _) = apply(
        &pdf,
        json!([{ "op": "highlight", "page": 0, "rects": [[72, 72, 300, 100]] }]),
    );
    let h = find(&inspect(&hl), "Highlight");
    let r = refusal(api::apply_pdf_ops_json(
        &hl,
        &json!([{ "op": "move_annot", "page": 0, "id": h["id"], "rect": [10, 10, 100, 40] }])
            .to_string(),
    ));
    assert_eq!(r["code"], "invalid");
}

#[test]
fn true_redaction_removes_the_text() {
    let pdf = text_pdf(2);
    assert!(page_text(&pdf, 0).contains("SECRET1"));
    let (out, outcome) = apply(
        &pdf,
        json!([
            { "op": "redact", "areas": [{ "page": 0, "rects": [[60, 60, 560, 120]] }] },
        ]),
    );
    assert_eq!(outcome["mode"], "rewrite");
    assert_eq!(outcome["removes_data"], json!(["redaction"]));
    let text = page_text(&out, 0);
    assert!(
        !text.contains("SECRET1"),
        "redacted text still extractable: {text:?}"
    );
    assert!(!text.contains("alpha"), "{text:?}");
    // Nowhere in the file's bytes either (streams decoded by the extractor
    // above; a raw search catches an uncompressed leftover).
    assert!(!out.windows(7).any(|w| w == b"SECRET1"));
    // The other page keeps its text.
    assert!(page_text(&out, 1).contains("SECRET2"));
}

/// `pages` Letter pages, each filled by one and the same grey picture, as a
/// scan whose pages share an image is.
fn scan_pdf(pages: usize) -> Vec<u8> {
    let (w, h) = (20, 20);
    let mut objs: Vec<Vec<u8>> = vec![
        b"<</Type/Catalog/Pages 2 0 R>>".to_vec(),
        format!(
            "<</Type/Pages/Count {pages}/Kids[{}]>>",
            (0..pages)
                .map(|i| format!("{} 0 R ", i + 5))
                .collect::<String>()
        )
        .into_bytes(),
        [
            format!("<</Type/XObject/Subtype/Image/Width {w}/Height {h}/ColorSpace/DeviceRGB/BitsPerComponent 8/Length {}>>\nstream\n", w * h * 3).into_bytes(),
            vec![200; w * h * 3],
            b"\nendstream".to_vec(),
        ]
        .concat(),
        b"<</Length 29>>\nstream\nq 612 0 0 792 0 0 cm /Im Do Q\nendstream".to_vec(),
    ];
    for _ in 0..pages {
        objs.push(b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</XObject<</Im 3 0 R>>>>/Contents 4 0 R>>".to_vec());
    }
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut at = vec![];
    for (i, o) in objs.iter().enumerate() {
        at.push(out.len());
        out.extend(format!("{} 0 obj\n", i + 1).bytes());
        out.extend(o);
        out.extend(b"\nendobj\n");
    }
    let xref = out.len();
    let size = objs.len() + 1;
    out.extend(format!("xref\n0 {size}\n0000000000 65535 f \n").bytes());
    for a in at {
        out.extend(format!("{a:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<</Size {size}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n").bytes());
    out
}

/// Whether the picture on `page` is black in its top and in its bottom half.
fn blacked_halves(bytes: &[u8], page: usize) -> [bool; 2] {
    let d = reopen(bytes);
    let whole = [(page, vec![[0.0, 0.0, 612.0, 792.0]])];
    let images = edit::redact::images_under(&d, &whole).unwrap();
    assert_eq!(images.len(), 1, "one picture on page {page}");
    let data = &images[0].data;
    let (top, bottom) = data.split_at(data.len() / 2);
    [top, bottom].map(|half| {
        let black = half.iter().filter(|v| **v == 0).count();
        assert!(
            black == 0 || black == half.len(),
            "page {page}: {black} of {} black",
            half.len()
        );
        black > 0
    })
}

#[test]
fn redacting_a_scan_blacks_out_each_page_where_it_was_asked() {
    let pdf = scan_pdf(3);
    assert_eq!(blacked_halves(&pdf, 0), [false, false]);
    let (out, outcome) = apply(
        &pdf,
        json!([
            { "op": "redact", "areas": [
                { "page": 0, "rects": [[0, 0, 612, 396]] },
                { "page": 1, "rects": [[0, 396, 612, 792]] },
            ] },
        ]),
    );
    assert_eq!(outcome["mode"], "rewrite");
    // The pages share one picture: each loses its own area, never another's.
    assert_eq!(blacked_halves(&out, 0), [true, false]);
    assert_eq!(blacked_halves(&out, 1), [false, true]);
    assert_eq!(blacked_halves(&out, 2), [false, false]);
}

#[test]
fn diff_finds_text_and_added_pages() {
    let pdf = text_pdf(2);
    // "Page 1 alpha " is about 111 pt wide at 18 pt Helvetica from x 72:
    // the box takes "SECRET1" and leaves the words before it.
    let (out, _) = apply(
        &pdf,
        json!([
            { "op": "redact", "areas": [{ "page": 0, "rects": [[178, 60, 560, 120]] }] },
            { "op": "insert_blank", "at": 2 },
        ]),
    );
    let d = parse(&api::diff_pdfs_json(&pdf, &out).unwrap());
    assert_eq!(d["pages_before"], 2);
    assert_eq!(d["pages_after"], 3);
    assert!(d["summary"]["added_pages"].as_u64().unwrap() >= 1, "{d}");
    assert!(d["summary"]["changed_pages"].as_u64().unwrap() >= 1, "{d}");
    let changes = d["changes"].as_array().unwrap();
    assert!(
        changes
            .iter()
            .any(|c| c["kind"] == "text"
                && c["before"].as_str().is_some_and(|t| t.contains("SECRET1"))),
        "{d}"
    );
    // Identical revisions: nothing changed.
    let same = parse(&api::diff_pdfs_json(&pdf, &pdf).unwrap());
    assert_eq!(same["summary"]["changes"], 0);
    assert!(
        same["pages"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["status"] == "same")
    );
    // Annotations count as changes.
    let (marked, _) = apply(
        &pdf,
        json!([{ "op": "note", "page": 1, "at": [100, 100], "contents": "Hi" }]),
    );
    let d = parse(&api::diff_pdfs_json(&pdf, &marked).unwrap());
    assert!(
        d["changes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["kind"] == "annotation"),
        "{d}"
    );
}

#[test]
fn encrypted_is_read_only() {
    let d = reopen(&text_pdf(1));
    let o = SaveOptions {
        encrypt: Some(edit::EncryptOptions {
            user_password: "open-sesame".into(),
            owner_password: "owner".into(),
            print: true,
            print_high_quality: true,
            modify: true,
            copy: true,
            annotate: true,
            fill_forms: true,
            accessibility: true,
            assemble: true,
            encrypt_metadata: true,
        }),
        ..SaveOptions::default()
    };
    let locked = d.to_bytes(&o).unwrap();
    let i = inspect(&locked);
    assert_eq!(i["encrypted"], true);
    assert_eq!(i["capabilities"]["level"], "readonly");
    assert_eq!(i["capabilities"]["code"], "encrypted");
    assert!(
        i["capabilities"]["reason"]
            .as_str()
            .unwrap()
            .contains("password")
    );
    let r = refusal(api::apply_pdf_ops_json(
        &locked,
        &json!([{ "op": "rotate", "pages": [0], "degrees": 90 }]).to_string(),
    ));
    assert_eq!(r["code"], "readonly");
    // Encrypted with an empty open password: it opens, still read-only.
    let o = SaveOptions {
        encrypt: Some(edit::EncryptOptions {
            user_password: String::new(),
            owner_password: "owner".into(),
            print: true,
            print_high_quality: true,
            modify: false,
            copy: true,
            annotate: false,
            fill_forms: true,
            accessibility: true,
            assemble: false,
            encrypt_metadata: true,
        }),
        ..SaveOptions::default()
    };
    let open = d.to_bytes(&o).unwrap();
    let i = inspect(&open);
    assert_eq!(i["encrypted"], true);
    assert_eq!(i["page_count"], 1);
    assert_eq!(i["capabilities"]["level"], "readonly");
    let r = refusal(api::apply_pdf_ops_json(
        &open,
        &json!([{ "op": "rotate", "pages": [0], "degrees": 90 }]).to_string(),
    ));
    assert_eq!(r["code"], "readonly");
}

#[test]
fn signed_is_read_only() {
    let mut d = reopen(&text_pdf(1));
    let op: Op = serde_json::from_value(json!({ "AddFields": { "specs": [
        { "name": "sig", "page": 0, "rect": [300, 600, 500, 650], "kind": "signature" },
    ]}}))
    .unwrap();
    d.apply(op).unwrap();
    let field = forms::fields(&d)
        .into_iter()
        .find(|f| f.name == "sig")
        .unwrap()
        .field;
    let mut v = Dict::new();
    v.set("Type", Obj::name(b"Sig"));
    v.set("Filter", Obj::name(b"Adobe.PPKLite"));
    let vr = d.add(Obj::Dict(v));
    let mut fd = d.get_dict(field).unwrap();
    fd.set("V", Obj::Ref(vr));
    d.set(field, Obj::Dict(fd));
    let signed = d.to_bytes(&SaveOptions::default()).unwrap();
    let i = inspect(&signed);
    assert_eq!(i["signed"], true, "{i}");
    assert_eq!(i["capabilities"]["level"], "readonly");
    assert_eq!(i["capabilities"]["code"], "signed");
    let r = refusal(api::apply_pdf_ops_json(
        &signed,
        &json!([{ "op": "highlight", "page": 0, "rects": [[72, 72, 300, 100]] }]).to_string(),
    ));
    assert_eq!(r["code"], "readonly");
}

#[test]
fn refusals_are_typed() {
    let pdf = text_pdf(1);
    let bad = |ops: &str| refusal(api::apply_pdf_ops_json(&pdf, ops));
    assert_eq!(bad("not json")["code"], "invalid");
    let r = bad(r#"[{"op":"rotate","pages":[0],"degrees":90},{"op":"wobble"}]"#);
    assert_eq!(r["code"], "invalid");
    assert_eq!(r["op_index"], 1);
    let r = bad(r#"[{"op":"highlight","page":7,"rects":[[0,0,10,10]]}]"#);
    assert_eq!(r["code"], "invalid");
    assert!(r["message"].as_str().unwrap().contains("page 8"));
    assert_eq!(
        bad(r#"[{"op":"rotate","pages":[0],"degrees":45}]"#)["code"],
        "invalid"
    );
    assert_eq!(bad(r#"[{"op":"set_pages","order":[]}]"#)["code"], "invalid");
    assert_eq!(
        bad(r#"[{"op":"rect","page":0,"rect":[10,10,10,10]}]"#)["code"],
        "invalid"
    );
    let many: Vec<Value> = (0..=api::OPS_MOST)
        .map(|_| json!({ "op": "rotate", "pages": [0], "degrees": 90 }))
        .collect();
    assert_eq!(bad(&Value::Array(many).to_string())["code"], "invalid");
    // Not a PDF.
    let r = refusal(api::inspect_pdf_json(b"hello, not a pdf"));
    assert_eq!(r["code"], "unreadable");
    // No operations: the bytes come back as they were.
    let (same, outcome) = apply(&pdf, json!({ "ops": [] }));
    assert_eq!(same, pdf);
    assert_eq!(outcome["mode"], "unchanged");
}

#[test]
fn too_large_is_refused_before_reading() {
    let huge = vec![b' '; api::BYTES_MOST + 1];
    assert_eq!(refusal(api::inspect_pdf_json(&huge))["code"], "too_large");
    assert_eq!(
        refusal(api::apply_pdf_ops_json(&huge, "[]"))["code"],
        "too_large"
    );
    assert_eq!(
        refusal(api::diff_pdfs_json(&huge, b"x"))["code"],
        "too_large"
    );
}

#[test]
fn a_garbled_pdf_never_panics_out() {
    // Truncations and byte flips of a real PDF: every call returns (Ok or a
    // typed refusal); a panic would fail the test.
    let pdf = text_pdf(2);
    for cut in [10, pdf.len() / 3, pdf.len() / 2, pdf.len() - 20] {
        let part = &pdf[..cut];
        if let Err(e) = api::inspect_pdf_json(part) {
            let code = parse(&e)["code"].as_str().unwrap().to_string();
            assert!(["unreadable", "readonly"].contains(&code.as_str()), "{e}");
        }
        no_crash(api::apply_pdf_ops_json(
            part,
            r#"[{"op":"rotate","pages":[0],"degrees":90}]"#,
        ));
    }
    let mut flipped = pdf.clone();
    for i in (0..flipped.len()).step_by(97) {
        flipped[i] ^= 0x5a;
    }
    no_crash(api::inspect_pdf_json(&flipped));
    no_crash(api::diff_pdfs_json(&pdf, &flipped));
}

/// A caught panic is `engine_bug` natively, but the browser build aborts on a
/// panic: none may happen.
fn no_crash<T>(r: Result<T, String>) {
    if let Err(e) = r {
        assert_ne!(parse(&e)["code"], "engine_bug", "{e}");
    }
}

#[test]
fn a_repeated_page_turns_on_its_own() {
    let pdf = text_pdf(2);
    // Repeat page 2, then turn the copy (page 3): page 2 stays upright.
    let (out, _) = apply(
        &pdf,
        json!([
            { "op": "set_pages", "order": [0, 1, 1] },
            { "op": "rotate", "pages": [2], "degrees": 90 },
        ]),
    );
    let i = inspect(&out);
    assert_eq!(i["page_count"], 3);
    assert_eq!(i["pages"][1]["rotation"], 0, "{i}");
    assert_eq!(i["pages"][2]["rotation"], 90, "{i}");
    // And the other way: the original turns, its copy doesn't, also after a
    // later reorder.
    let (out, _) = apply(
        &pdf,
        json!([
            { "op": "set_pages", "order": [0, 1, 1] },
            { "op": "set_pages", "order": [2, 0, 1] },
            { "op": "rotate", "pages": [2], "degrees": 180 },
        ]),
    );
    let i = inspect(&out);
    assert_eq!(i["pages"][0]["rotation"], 0, "{i}");
    assert_eq!(i["pages"][2]["rotation"], 180, "{i}");
}

#[test]
fn a_mark_on_a_repeated_page_stays_on_that_copy() {
    let pdf = text_pdf(2);
    let (out, _) = apply(
        &pdf,
        json!([
            { "op": "set_pages", "order": [0, 1, 1] },
            { "op": "stamp", "page": 2, "center": [300, 400], "width": 160, "text": "APPROVED" },
            { "op": "rect", "page": 2, "rect": [100, 500, 200, 560] },
            { "op": "redact", "areas": [{ "page": 2, "rects": [[60, 60, 560, 120]] }] },
        ]),
    );
    let i = inspect(&out);
    let pages: Vec<i64> = i["annotations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["subtype"] == "Stamp" || a["subtype"] == "Square")
        .map(|a| a["page"].as_i64().unwrap())
        .collect();
    assert_eq!(pages, vec![2, 2], "{i}");
    // The redaction took the copy's words, not the page it repeats.
    assert!(page_text(&out, 1).contains("SECRET2"));
    assert!(!page_text(&out, 2).contains("SECRET2"));
}

#[test]
fn a_check_box_takes_only_its_own_values() {
    // True or false (or its own on-state), never any word.
    let e = refusal(api::apply_pdf_ops_json(
        &form_pdf(),
        &json!([{ "op": "set_field", "name": "agree", "value": "Banana" }]).to_string(),
    ));
    assert_eq!(e["code"], "invalid", "{e}");
}

/// The decoded appearance stream (`/AP /N`) of mark `id` ("12 0").
fn appearance(bytes: &[u8], id: &str) -> Vec<u8> {
    let d = reopen(bytes);
    let mut it = id.split_whitespace();
    let r = Ref {
        src: 0,
        num: it.next().unwrap().parse().unwrap(),
        gn: it.next().unwrap().parse().unwrap(),
    };
    let a = d.get_dict(r).unwrap();
    let n = match a.get(b"AP").unwrap() {
        Obj::Dict(ap) => ap.get(b"N").and_then(Obj::as_ref).unwrap(),
        o => panic!("no appearance dictionary: {o:?}"),
    };
    let Some(Obj::Stream(s)) = d.get(n) else {
        panic!("no appearance stream")
    };
    d.stream_decoded(&s).unwrap()
}

/// A WinAnsi code as its character.
fn win_ansi_char(b: u8) -> char {
    match b {
        0x80 => '€',
        0x82 => '‚',
        0x83 => 'ƒ',
        0x84 => '„',
        0x85 => '…',
        0x86 => '†',
        0x87 => '‡',
        0x88 => 'ˆ',
        0x89 => '‰',
        0x8A => 'Š',
        0x8B => '‹',
        0x8C => 'Œ',
        0x8E => 'Ž',
        0x91 => '‘',
        0x92 => '’',
        0x93 => '“',
        0x94 => '”',
        0x95 => '•',
        0x96 => '–',
        0x97 => '—',
        0x98 => '˜',
        0x99 => '™',
        0x9A => 'š',
        0x9B => '›',
        0x9C => 'œ',
        0x9E => 'ž',
        0x9F => 'Ÿ',
        b => char::from(b),
    }
}

/// What an appearance shows: each top-level string `(…)` read as WinAnsi,
/// the strings joined by a space (one a line, for the boxes here).
fn shown(content: &[u8]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < content.len() {
        if content[i] != b'(' {
            i += 1;
            continue;
        }
        i += 1;
        let mut s = String::new();
        let mut depth = 1;
        while i < content.len() {
            let c = content[i];
            i += 1;
            match c {
                b'\\' => {
                    let digits = content[i..]
                        .iter()
                        .take(3)
                        .take_while(|d| (b'0'..=b'7').contains(d))
                        .count();
                    if digits == 0 {
                        s.push(char::from(content[i]));
                        i += 1;
                    } else {
                        let v = content[i..i + digits]
                            .iter()
                            .fold(0u32, |a, d| a * 8 + u32::from(d - b'0'));
                        s.push(win_ansi_char(v as u8));
                        i += digits;
                    }
                }
                b'(' => {
                    depth += 1;
                    s.push('(');
                }
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    s.push(')');
                }
                c => s.push(win_ansi_char(c)),
            }
        }
        out.push(s);
    }
    out.join(" ")
}

fn annot_of(i: &Value, subtype: &str) -> Value {
    i["annotations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["subtype"] == subtype)
        .unwrap_or_else(|| panic!("no {subtype} in {i}"))
        .clone()
}

fn near(r: &Value, want: [f64; 4]) {
    for (k, w) in want.iter().enumerate() {
        let got = r[k].as_f64().unwrap();
        assert!((got - w).abs() < 1.0, "rect {r} isn't {want:?}");
    }
}

#[test]
fn a_saved_text_box_stays_editable() {
    let pdf = text_pdf(1);
    let (saved, _) = apply(
        &pdf,
        json!({ "author": "Pill", "ops": [
            { "op": "text_box", "page": 0, "rect": [100, 600, 400, 650], "text": "Reviewed", "size": 14 },
        ]}),
    );
    // Read back from the saved bytes: editable, its words and box.
    let i = inspect(&saved);
    let tb = annot_of(&i, "FreeText");
    assert_eq!(tb["editable"], true, "{tb}");
    assert_eq!(tb["contents"], "Reviewed");
    assert_eq!(tb["author"], "Pill");
    near(&tb["rect"], [100.0, 600.0, 400.0, 650.0]);
    assert_eq!(
        shown(&appearance(&saved, tb["id"].as_str().unwrap())),
        "Reviewed"
    );

    // Moved and resized, then its words changed: both drawn again.
    let (edited, outcome) = apply(
        &saved,
        json!([
            { "op": "move_annot", "page": 0, "id": tb["id"], "rect": [200, 300, 520, 380] },
            { "op": "edit_note", "page": 0, "id": tb["id"], "contents": "Approved by legal" },
        ]),
    );
    assert_eq!(outcome["applied"], 2);
    let i2 = inspect(&edited);
    let tb2 = annot_of(&i2, "FreeText");
    assert_eq!(tb2["id"], tb["id"]);
    assert_eq!(tb2["editable"], true);
    assert_eq!(tb2["contents"], "Approved by legal");
    assert_eq!(tb2["author"], "Pill");
    near(&tb2["rect"], [200.0, 300.0, 520.0, 380.0]);
    let ap = appearance(&edited, tb2["id"].as_str().unwrap());
    assert_eq!(shown(&ap), "Approved by legal");
    // Its size kept through the move.
    assert!(String::from_utf8_lossy(&ap).contains(" 14.00 Tf"));

    // Moved again on its own, its words stay drawn.
    let (moved, _) = apply(
        &edited,
        json!([{ "op": "move_annot", "page": 0, "id": tb["id"], "rect": [50, 50, 370, 130] }]),
    );
    let tb3 = annot_of(&inspect(&moved), "FreeText");
    near(&tb3["rect"], [50.0, 50.0, 370.0, 130.0]);
    assert_eq!(tb3["contents"], "Approved by legal");
    assert_eq!(
        shown(&appearance(&moved, tb3["id"].as_str().unwrap())),
        "Approved by legal"
    );

    // Removed cleanly.
    let (gone, outcome) = apply(
        &moved,
        json!([{ "op": "delete_annots", "items": [{ "page": 0, "id": tb["id"] }] }]),
    );
    assert_eq!(outcome["removes_data"], json!(["removing annotations"]));
    assert!(subtypes(&inspect(&gone)).is_empty());
    assert!(page_text(&gone, 0).contains("SECRET1"));
}

fn free_text(text: &str) -> annots::Markup {
    annots::Markup {
        shape: annots::Shape::FreeText {
            rect: [100.0, 600.0, 400.0, 650.0],
            size: 12.0,
            align: None,
            border_color: None,
            fill_color: None,
            font: None,
            fit: false,
        },
        color: [0.0; 3],
        opacity: 1.0,
        width: 1.0,
        contents: Some(text.into()),
        ..annots::Markup::default()
    }
}

#[test]
fn an_older_pill_text_box_is_editable_too() {
    // What Pill saved before its text boxes took Darkline's `reader-` name.
    let mut d = reopen(&text_pdf(1));
    for (text, id) in [
        ("Legacy", "pill-0-0123456789abcdef"),
        ("Foreign", "acrobat-1"),
    ] {
        d.apply(Op::AddMarkup {
            page: 0,
            markup: free_text(text),
            id: id.into(),
            date: "D:20000101000000Z".into(),
        })
        .unwrap();
    }
    let old = d.to_bytes(&SaveOptions::default()).unwrap();
    // Darkline alone reads neither as its own.
    assert!(
        annots::list(&reopen(&old), 0)
            .unwrap()
            .iter()
            .all(|a| a.markup.is_none())
    );
    let i = inspect(&old);
    let boxes: Vec<&Value> = i["annotations"].as_array().unwrap().iter().collect();
    assert_eq!(boxes.len(), 2);
    let (legacy, foreign) = (boxes[0], boxes[1]);
    assert_eq!(legacy["contents"], "Legacy");
    assert_eq!(legacy["editable"], true);
    // Another writer's text box stays as it is: removable only.
    assert_eq!(foreign["contents"], "Foreign");
    assert_eq!(foreign["editable"], false);
    let r = refusal(api::apply_pdf_ops_json(
        &old,
        &json!([{ "op": "edit_note", "page": 0, "id": foreign["id"], "contents": "x" }])
            .to_string(),
    ));
    assert_eq!(r["code"], "invalid");

    let (edited, _) = apply(
        &old,
        json!([{ "op": "edit_note", "page": 0, "id": legacy["id"], "contents": "Legacy, edited" }]),
    );
    let i2 = inspect(&edited);
    let e = &i2["annotations"][0];
    assert_eq!(e["contents"], "Legacy, edited");
    assert_eq!(e["editable"], true);
    assert_eq!(
        shown(&appearance(&edited, e["id"].as_str().unwrap())),
        "Legacy, edited"
    );
    // Saved under Darkline's name now, so any Darkline reader edits it.
    let d2 = reopen(&edited);
    let a = annots::list(&d2, 0).unwrap();
    assert!(a[0].markup.is_some());
    let nm = d2.get_dict(a[0].annot).unwrap();
    assert!(matches!(nm.get(b"NM"), Some(Obj::Str(s)) if s.starts_with(b"reader-pill-0-")));
}

/// Windows-1252 beyond ASCII: what Darkline's table lacked (š ž œ Š Ž Œ Ÿ and
/// the rest of 0x80–0x9F), what it had (€ — – “ ” ‘ ’ • …) and Latin-1.
const WIN_ANSI: &str = "š ž œ Š Ž Œ Ÿ € — – “ ” ‘ ’ • … é ü ñ";
const WIN_ANSI_REST: &str = "‚ƒ„†‡ˆ‰‹˜›™ Škoda Œuvre";

#[test]
fn win_ansi_text_round_trips() {
    let pdf = text_pdf(1);
    let ops = json!({ "author": "Šárka Dvořák", "ops": [
        { "op": "text_box", "page": 0, "rect": [72, 600, 560, 650], "text": WIN_ANSI, "size": 12 },
        { "op": "note", "page": 0, "at": [400, 300], "contents": WIN_ANSI },
        { "op": "stamp", "page": 0, "center": [300, 400], "width": 200, "text": "ŠKODA – €" },
        { "op": "highlight", "page": 0, "rects": [[72, 72, 300, 100]], "contents": WIN_ANSI },
    ]});
    let (out, outcome) = apply(&pdf, ops.clone());
    assert_eq!(outcome["applied"], 4);
    let i = inspect(&out);
    let tb = annot_of(&i, "FreeText");
    assert_eq!(tb["contents"], WIN_ANSI);
    assert_eq!(tb["editable"], true);
    assert_eq!(tb["author"], "Šárka Dvořák");
    // Drawn in Helvetica's own WinAnsi codes: every letter as typed.
    let ap = appearance(&out, tb["id"].as_str().unwrap());
    assert_eq!(shown(&ap), WIN_ANSI);
    for code in [
        "\\232", "\\236", "\\234", "\\212", "\\216", "\\214", "\\237", "\\200", "\\227",
    ] {
        assert!(
            ap.windows(4).any(|w| w == code.as_bytes()),
            "{code} missing"
        );
    }
    assert_eq!(annot_of(&i, "Text")["contents"], WIN_ANSI);
    assert_eq!(annot_of(&i, "Highlight")["contents"], WIN_ANSI);
    annot_of(&i, "Stamp");
    // Deterministic, as every operation is.
    let (again, _) = apply(&pdf, ops);
    assert_eq!(without_id(&out), without_id(&again));

    // Edited to the rest of 0x80–0x9F, then moved: still exact.
    let (edited, _) = apply(
        &out,
        json!([
            { "op": "edit_note", "page": 0, "id": tb["id"], "contents": WIN_ANSI_REST },
            { "op": "edit_note", "page": 0, "id": annot_of(&i, "Text")["id"], "contents": WIN_ANSI_REST },
        ]),
    );
    let (moved, _) = apply(
        &edited,
        json!([{ "op": "move_annot", "page": 0, "id": tb["id"], "rect": [100, 200, 588, 250] }]),
    );
    let i2 = inspect(&moved);
    let tb2 = annot_of(&i2, "FreeText");
    assert_eq!(tb2["contents"], WIN_ANSI_REST);
    near(&tb2["rect"], [100.0, 200.0, 588.0, 250.0]);
    assert_eq!(
        shown(&appearance(&moved, tb2["id"].as_str().unwrap())),
        WIN_ANSI_REST
    );
    assert_eq!(annot_of(&i2, "Text")["contents"], WIN_ANSI_REST);
}

#[test]
fn a_text_box_breaks_win_ansi_lines_like_ascii() {
    // A narrow box: the swapped letters wrap where the words do.
    let pdf = text_pdf(1);
    let text = "Šta žena œuvre Žalm Ÿves";
    let (out, _) = apply(
        &pdf,
        json!([{ "op": "text_box", "page": 0, "rect": [72, 500, 150, 700], "text": text, "size": 12 }]),
    );
    let tb = annot_of(&inspect(&out), "FreeText");
    assert_eq!(tb["contents"], text);
    let ap = appearance(&out, tb["id"].as_str().unwrap());
    let lines = ap.windows(3).filter(|w| w == b" Tj").count();
    assert!(lines >= 3, "{}", String::from_utf8_lossy(&ap));
    // Each line's words as typed, nothing lost at the breaks.
    assert_eq!(shown(&ap), text);
}

#[test]
fn text_outside_win_ansi_is_refused_plainly() {
    let pdf = text_pdf(1);
    let r = refusal(api::apply_pdf_ops_json(
        &pdf,
        &json!([{ "op": "text_box", "page": 0, "rect": [72, 600, 560, 650], "text": "Ω 漢字 š" }])
            .to_string(),
    ));
    assert_eq!(r["op_index"], 0);
    assert!(r["code"] == "invalid" || r["code"] == "op_failed", "{r}");
    // Native builds have the stamps' faces in, as the browser has after a stamp:
    // a text box doesn't take their letters then either, new, edited or moved.
    let (saved, _) = apply(
        &pdf,
        json!([
            { "op": "text_box", "page": 0, "rect": [72, 600, 560, 650], "text": "Reviewed" },
            { "op": "note", "page": 0, "at": [400, 300], "contents": "Reviewed" },
        ]),
    );
    let i = inspect(&saved);
    let (tb, note) = (annot_of(&i, "FreeText"), annot_of(&i, "Text"));
    let every_latin1: String = ('\u{A1}'..='\u{FF}').collect();
    for (text, first) in [
        ("Привет", "'П' (U+041F)"),
        ("100 ₸", "'₸' (U+20B8)"),
        ("a → b", "'→' (U+2192)"),
        ("příteľ", "'ř' (U+0159)"),
        // Every stand-in is taken: nothing left to set œ by.
        (&format!("{every_latin1} œ"), "'œ' (U+0153)"),
    ] {
        // A box that has them already, as another Darkline can have saved it.
        let mut d = reopen(&pdf);
        d.apply(Op::AddMarkup {
            page: 0,
            markup: free_text(text),
            id: "reader-1".into(),
            date: "D:20000101000000Z".into(),
        })
        .unwrap();
        let has_them = d.to_bytes(&SaveOptions::default()).unwrap();
        let theirs = annot_of(&inspect(&has_them), "FreeText");
        assert_eq!(theirs["contents"], *text);
        for (bytes, op) in [
            (
                &pdf,
                json!({ "op": "text_box", "page": 0, "rect": [72, 600, 560, 650], "text": text }),
            ),
            (
                &saved,
                json!({ "op": "edit_note", "page": 0, "id": tb["id"], "contents": text }),
            ),
            (
                &has_them,
                json!({ "op": "move_annot", "page": 0, "id": theirs["id"], "rect": [72, 500, 560, 550] }),
            ),
        ] {
            let r = refusal(api::apply_pdf_ops_json(bytes, &json!([op]).to_string()));
            assert_eq!(
                r,
                json!({
                    "code": "op_failed",
                    "op_index": 0,
                    "message": format!("no font on this system has {first} for a text box"),
                }),
                "{op}"
            );
        }
        // Words it has put it right, and a note takes any.
        let (out, _) = apply(
            &has_them,
            json!([{ "op": "edit_note", "page": 0, "id": theirs["id"], "contents": "OK š" }]),
        );
        assert_eq!(annot_of(&inspect(&out), "FreeText")["contents"], "OK š");
        let (out, _) = apply(
            &saved,
            json!([{ "op": "edit_note", "page": 0, "id": note["id"], "contents": text }]),
        );
        assert_eq!(annot_of(&inspect(&out), "Text")["contents"], *text);
    }
}

#[test]
fn a_symbol_text_box_takes_its_own_codes_alone() {
    // Another Darkline's box in Symbol: its letters are its codes (`a` draws α).
    let mut d = reopen(&text_pdf(1));
    let mut markup = free_text("a \u{D7} b");
    if let annots::Shape::FreeText { font, .. } = &mut markup.shape {
        *font = Some(edit::FontSpec::Standard(edit::StandardFont::Symbol));
    }
    d.apply(Op::AddMarkup {
        page: 0,
        markup,
        id: "reader-1".into(),
        date: "D:20000101000000Z".into(),
    })
    .unwrap();
    let pdf = d.to_bytes(&SaveOptions::default()).unwrap();
    let id = annot_of(&inspect(&pdf), "FreeText")["id"].clone();
    let (out, _) = apply(
        &pdf,
        json!([
            { "op": "move_annot", "page": 0, "id": id, "rect": [72, 500, 372, 550] },
            { "op": "edit_note", "page": 0, "id": id, "contents": "a \u{D7} g" },
        ]),
    );
    let tb = annot_of(&inspect(&out), "FreeText");
    assert_eq!(tb["contents"], "a \u{D7} g");
    near(&tb["rect"], [72.0, 500.0, 372.0, 550.0]);
    // WinAnsi's own euro and dash aren't Symbol's, nor is a Greek letter as typed.
    for text in ["€", "a – b", "α", "š"] {
        let r = refusal(api::apply_pdf_ops_json(
            &pdf,
            &json!([{ "op": "edit_note", "page": 0, "id": id, "contents": text }]).to_string(),
        ));
        assert_eq!(r["code"], "op_failed", "{text}: {r}");
    }
}

// ---------------------------------------------------------------- form fields' words

/// One field, `f`, of `kind`, in Helvetica unless `font` (a font dictionary
/// the form's resources name `Own`) is given.
fn field_pdf(kind: Value, font: Option<Dict>) -> Vec<u8> {
    let mut d = reopen(&text_pdf(1));
    let op: Op = serde_json::from_value(json!({ "AddFields": { "specs": [
        { "name": "f", "page": 0, "rect": [72, 200, 400, 260], "kind": kind },
    ]}}))
    .unwrap();
    d.apply(op).unwrap();
    if let Some(font) = font {
        let field = forms::fields(&d)[0].field;
        let (mut fonts, mut res) = (Dict::new(), Dict::new());
        fonts.set("Own", Obj::Dict(font));
        res.set("Font", Obj::Dict(fonts));
        let mut fd = d.get_dict(field).unwrap();
        fd.set("DR", Obj::Dict(res));
        fd.set("DA", Obj::Str(b"/Own 12 Tf 0 g".to_vec()));
        d.set(field, Obj::Dict(fd));
    }
    d.to_bytes(&SaveOptions::default()).unwrap()
}

fn text_field() -> Vec<u8> {
    field_pdf(json!({ "text": {} }), None)
}

fn fill(pdf: &[u8], value: impl Into<Value>) -> Vec<u8> {
    let value: Value = value.into();
    apply(
        pdf,
        json!([{ "op": "set_field", "name": "f", "value": value }]),
    )
    .0
}

fn stored(pdf: &[u8]) -> Value {
    inspect(pdf)["form_fields"][0]["value"].clone()
}

/// What field `f`'s saved appearance draws, left to right: each glyph's
/// (font, code, text), the text of an embedded font by its ToUnicode map.
fn glyphs(pdf: &[u8]) -> Vec<(String, u16, String)> {
    let d = reopen(pdf);
    let field = &forms::fields(&d)[0];
    let w = d.get_dict(field.widgets[0].annot).unwrap();
    let ap = d.dget(&w, b"AP").unwrap();
    let Some(Obj::Stream(n)) = d.dget(ap.as_dict().unwrap(), b"N") else {
        panic!("no appearance")
    };
    let res = d.dget(&n.dict, b"Resources").unwrap();
    let fonts = d.dget(res.as_dict().unwrap(), b"Font").unwrap();
    let content = d.stream_decoded(&n).unwrap();
    let content: String = content.iter().map(|&b| char::from(b)).collect();
    let mut out = Vec::new();
    let mut font = String::new();
    let mut map = std::collections::HashMap::new();
    let mut rest = content.as_str();
    while let Some(at) = rest.find(['/', '<', '(']) {
        let tail = &rest[at + 1..];
        match rest.as_bytes()[at] {
            b'/' => {
                let name = tail.split_whitespace().next().unwrap();
                rest = &tail[name.len()..];
                let Some(f) = d.dget(fonts.as_dict().unwrap(), name.as_bytes()) else {
                    continue; // `/Tx BMC`
                };
                let f = f.as_dict().unwrap().clone();
                font = String::from_utf8_lossy(f.name(b"BaseFont").unwrap()).into_owned();
                map.clear();
                let Some(Obj::Stream(cmap)) = d.dget(&f, b"ToUnicode") else {
                    continue;
                };
                let cmap = String::from_utf8(d.stream_decoded(&cmap).unwrap()).unwrap();
                for block in cmap.split("beginbfchar").skip(1) {
                    let block = block.split("endbfchar").next().unwrap();
                    let hex: Vec<&str> = block
                        .split(['<', '>'])
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .collect();
                    for pair in hex.chunks(2) {
                        let units: Vec<u16> = (0..pair[1].len() / 4)
                            .map(|i| u16::from_str_radix(&pair[1][i * 4..i * 4 + 4], 16).unwrap())
                            .collect();
                        map.insert(
                            u16::from_str_radix(pair[0], 16).unwrap(),
                            String::from_utf16(&units).unwrap(),
                        );
                    }
                }
            }
            b'<' => {
                let hex = tail.split('>').next().unwrap();
                rest = &tail[hex.len()..];
                for i in 0..hex.len() / 4 {
                    let code = u16::from_str_radix(&hex[i * 4..i * 4 + 4], 16).unwrap();
                    let text = map.get(&code).cloned().unwrap_or_default();
                    out.push((font.clone(), code, text));
                }
            }
            _ => {
                let end = tail.find(") Tj").unwrap();
                for c in shown(format!("({})", &tail[..end]).as_bytes()).chars() {
                    out.push((font.clone(), c as u16, c.to_string()));
                }
                rest = &tail[end..];
            }
        }
    }
    out
}

/// The text `glyphs` draws, left to right.
fn drawn(pdf: &[u8]) -> String {
    glyphs(pdf).into_iter().map(|(_, _, t)| t).collect()
}

fn reversed(s: &str) -> String {
    s.chars().rev().collect()
}

/// Every glyph is in the embedded face named `face`.
#[track_caller]
fn all_in(pdf: &[u8], face: &str) {
    for (font, code, text) in glyphs(pdf) {
        assert!(font.ends_with(face), "{text:?} in {font}");
        assert_ne!(code, 0, "{text:?} has no glyph");
    }
}

#[test]
fn a_field_keeps_the_forms_font_for_what_it_has() {
    for text in ["Northwind LLC", "Café – 12 € “ok”?"] {
        let out = fill(&text_field(), text);
        assert_eq!(stored(&out), text);
        assert_eq!(drawn(&out), text);
        assert!(glyphs(&out).iter().all(|(f, ..)| f == "Helvetica"));
        assert!(!out.windows(9).any(|w| w == b"FontFile2"));
    }
}

#[test]
fn a_field_draws_cyrillic_greek_and_more_latin() {
    for text in ["Привет, ООО «Ромашка» № 5", "Αθήνα", "Škoda Łódź œuvre"]
    {
        let out = fill(&text_field(), text);
        assert_eq!(stored(&out), text);
        assert_eq!(drawn(&out), text);
        all_in(&out, "+LiberationSans");
    }
}

#[test]
fn a_field_draws_arabic_joined_and_right_to_left() {
    // The issue's own value: the Latin word stays readable between the Arabic.
    let out = fill(&text_field(), "شركة ABC للتجارة");
    assert_eq!(stored(&out), "شركة ABC للتجارة");
    all_in(&out, "+Vazirmatn-Regular");
    let seen = drawn(&out);
    let abc = seen.find("ABC").expect("the Latin word in its own order");
    assert!(
        seen.find('ش').unwrap() > abc,
        "first word rightmost: {seen}"
    );
    assert!(seen.find('ج').unwrap() < abc, "last word leftmost: {seen}");
    // One letter thrice is three shapes: its last, middle and first forms.
    let g = glyphs(&fill(&text_field(), "ههه"));
    let codes: std::collections::HashSet<u16> = g.iter().map(|(_, c, _)| *c).collect();
    assert_eq!(codes.len(), 3, "{g:?}");
    // Persian and Urdu letters, a joiner between words' parts, and the digits.
    // Each letter reads back as itself, and by spaces the joiner as one.
    let letters = |s: &str| {
        let mut l: Vec<char> = s.chars().collect();
        l.sort_unstable();
        l
    };
    for text in [
        "بيت ثابت في دبي، الإمارات",
        "می\u{200C}خواهم ۱۲۳",
        "ہے ٹھیک",
        "٤٥٦",
    ] {
        let out = fill(&text_field(), text);
        assert_eq!(stored(&out), text);
        let copied = text.replace('\u{200C}', " ");
        assert_eq!(letters(&drawn(&out)), letters(&copied), "{text}");
        all_in(&out, "+Vazirmatn-Regular");
    }
    // Vowels are raised marks: the page's strings stay whole around them
    // (`glyphs` reads each), and every letter and mark is there.
    let text = "بِسْمِ اللَّهِ";
    let out = fill(&text_field(), text);
    assert_eq!(stored(&out), text);
    assert!(
        glyphs(&out).len() >= text.chars().count() - 3,
        "less a ligature"
    );
    all_in(&out, "+Vazirmatn-Regular");
}

#[test]
fn spaces_by_joiners_are_copied_as_spaces() {
    // Each is drawn as the space's glyph, of no width, and came before any
    // space as the line is drawn. U+200D is drawn as two such glyphs where words
    // read right to left. A mark after it stays the mark's.
    for (text, copied) in [
        ("کتاب را می\u{200C}خواهم", "کتاب را می خواهم"),
        ("کتاب را می\u{200B}خواهم", "کتاب را می خواهم"),
        ("کتاب را ه\u{200D}", "کتاب را ه  "),
        ("می\u{200C}خواهم ه\u{200D} را", "می خواهم ه   را"),
        ("کتاب را ه\u{200D}\u{64E}", "کتاب را ه  \u{64E}"),
    ] {
        let out = fill(&text_field(), text);
        assert_eq!(stored(&out), text);
        assert_eq!(drawn(&out), reversed(copied), "{text:?}");
        all_in(&out, "+Vazirmatn-Regular");
    }
    for (text, copied) in [
        ("При\u{200B}вет, мир", "При вет, мир"),
        ("При\u{200C}вет, мир", "При вет, мир"),
        ("При\u{200D}вет, мир", "При вет, мир"),
        ("Пр\u{200D}\u{301}ивет, мы", "Пр\u{301} ивет, мы"),
        ("При\u{AD}вет, мир", "При вет, мир"),
    ] {
        let out = fill(&text_field(), text);
        assert_eq!(stored(&out), text);
        assert_eq!(drawn(&out), copied, "{text:?}");
        all_in(&out, "+LiberationSans");
    }
    // With no space to be taken for it, a joiner is copied as itself.
    for (text, copied) in [
        ("می\u{200C}خواهم", "می\u{200C}خواهم"),
        ("ه\u{200D}", "ه\u{200D}\u{200D}"),
    ] {
        assert_eq!(drawn(&fill(&text_field(), text)), reversed(copied));
    }
    // It still joins: the letter before it has its first form, as in a word.
    let codes = |text: &str| -> Vec<u16> {
        let g = glyphs(&fill(&text_field(), text));
        g.into_iter().map(|(_, code, _)| code).collect()
    };
    let g = codes("هه ه\u{200D}");
    assert_eq!((g.len(), g[2]), (6, g[5]), "{g:?}");
    let g = codes("هه ه");
    assert_ne!(g[0], g[3], "{g:?}");

    // The first line's joiner comes before the next line's space.
    let many = field_pdf(json!({ "text": { "multiline": true } }), None);
    let out = fill(&many, "می\u{200C}خواهم\nکتاب را");
    assert_eq!(stored(&out), "می\u{200C}خواهم\nکتاب را");
    let lines = reversed("می خواهم") + &reversed("کتاب را");
    assert_eq!(drawn(&out), lines);
    // So does one choice's before another's.
    let options = json!([
        { "export": "a", "display": "می\u{200C}خواهم" },
        { "export": "b", "display": "کتاب را" },
    ]);
    let list = field_pdf(json!({ "list": { "options": options } }), None);
    let out = fill(&list, "a");
    assert_eq!(drawn(&out), lines);
    assert_eq!(entry(&out, b"Opt"), entry(&list, b"Opt"));
}

#[test]
fn spaces_by_joiners_after_digits_and_latin_are_copied_as_spaces() {
    // A stretch read left to right is shaped right to left where a Persian digit
    // starts it and it has letters: U+200D took the text of what it follows.
    for (text, copied) in [
        ("۲\u{200D} ABC x", "۲   ABC x"),
        ("۱۲ AB\u{200D}C x", "۱۲ AB  C x"),
        ("۱۲ AB\u{200D}\u{200D}C x", "۱۲ AB    C x"),
        // No letters: shaped left to right.
        ("۲\u{200D} ۳", "۲   ۳"),
        // Alone it reads as itself, as elsewhere.
        ("۲\u{200D}AB", "۲\u{200D}\u{200D}AB"),
    ] {
        let out = fill(&text_field(), text);
        assert_eq!(stored(&out), text);
        assert_eq!(drawn(&out), copied, "{text:?}");
        all_in(&out, "+Vazirmatn-Regular");
    }
    // An accent after it is the letter's, whichever way the letters are shaped:
    // left to right without the digit (U+200F is by the end), else not.
    let out = fill(&text_field(), "Пр\u{200D}\u{301}ивет, мы \u{200F}");
    assert_eq!(drawn(&out), "Пр\u{301}  ивет, мы  ");
    let out = drawn(&fill(&text_field(), "۲ ABe\u{200D}\u{301}C x"));
    assert_eq!(out.matches(' ').count(), 4, "{out:?}");
    assert_eq!(out.matches('\u{301}').count(), 1, "{out:?}");

    // A line is ordered by itself: the second reads right to left, from U+200F,
    // though the words as a whole read left to right.
    let many = field_pdf(json!({ "text": { "multiline": true } }), None);
    let long = "Щ".repeat(28);
    let text = format!("{long} \u{200F}/\u{200D}мирмир да");
    let out = fill(&many, text.as_str());
    assert_eq!(stored(&out), text);
    assert_eq!(drawn(&out), format!("{long}мирмир да  / "));
    all_in(&out, "+LiberationSans");
}

#[test]
fn a_joiner_in_a_fields_own_font_is_drawn_as_given() {
    // The faces compiled in, as a form's own: U+200D gets no U+200B before it,
    // which such a font may lack, and which parts letters U+200D joins.
    let faces: [(&[u8], _, _, _, _); 5] = [
        (
            include_bytes!("../assets/LiberationSans-Regular.ttf.z"),
            "ab\u{200D}c",
            "ab\u{200D}c",
            4,
            4,
        ),
        (
            include_bytes!("../assets/Vazirmatn-Regular.ttf.z"),
            "ه\u{200D} را",
            // The space is drawn first, and the letter's glyph reads as nothing.
            "ار  ",
            5,
            6,
        ),
        (
            include_bytes!("../assets/Vazirmatn-Regular.ttf.z"),
            "سال ۱۴۰۳ ه\u{200D}.ش",
            // The joiner is, and its glyph, the space's, reads as the two.
            "ش.ه\u{200D}ه\u{200D}۱۴۰۳ه\u{200D}لاس",
            13,
            14,
        ),
        // Left to right, but a stretch a Persian digit starts is shaped as
        // right-to-left words are.
        (
            include_bytes!("../assets/Vazirmatn-Regular.ttf.z"),
            "۲\u{200D} ABC x",
            "۲\u{200D}۲\u{200D}ABC۲\u{200D}x",
            8,
            9,
        ),
        (
            include_bytes!("../assets/Vazirmatn-Regular.ttf.z"),
            "۱۲ AB\u{200D}C x",
            "۱۲ A C x",
            9,
            10,
        ),
    ];
    for (face, text, copied, own, compiled_in) in faces {
        let pdf = with_own_font(&text_field(), face);
        let out = fill(&pdf, text);
        assert_eq!(stored(&out), text);
        assert_eq!(glyphs(&out).len(), own, "{:?}", glyphs(&out));
        assert!(entry(&out, b"ReaderFontFile").is_some());
        assert_eq!(drawn(&out), copied);
        assert_eq!(glyphs(&fill(&text_field(), text)).len(), compiled_in);
    }
}

#[test]
fn a_field_filled_again_goes_back_to_the_forms_font() {
    let out = fill(&fill(&text_field(), "Привет"), "Hello");
    assert_eq!(
        (stored(&out), drawn(&out)),
        (json!("Hello"), "Hello".into())
    );
    assert!(glyphs(&out).iter().all(|(f, ..)| f == "Helvetica"));
    // Nothing of how it was drawn stays on the field.
    let d = reopen(&fill(&text_field(), "Привет"));
    let field = d.get_dict(forms::fields(&d)[0].field).unwrap();
    assert!(!field.iter().any(|(k, _)| k.starts_with(b"Reader")));
}

#[test]
fn choices_draw_their_labels() {
    let options = json!([
        { "export": "ru", "display": "Россия" },
        { "export": "ae", "display": "UAE" },
    ]);
    let combo = field_pdf(json!({ "combo": { "options": options } }), None);
    let out = fill(&combo, "ru");
    assert_eq!((stored(&out), drawn(&out)), (json!("ru"), "Россия".into()));
    let out = fill(&combo, "ae");
    assert_eq!(drawn(&out), "UAE");
    let list = field_pdf(json!({ "list": { "options": options } }), None);
    let out = fill(&list, "ae");
    assert_eq!(drawn(&out), "РоссияUAE", "a list draws every choice");
}

/// Field `f`'s own dictionary's `k`, as text.
fn entry(pdf: &[u8], k: &[u8]) -> Option<String> {
    let d = reopen(pdf);
    let field = d.get_dict(forms::fields(&d)[0].field).unwrap();
    field.get(k).map(|o| format!("{:?}", d.resolve(o)))
}

#[test]
fn choices_draw_their_labels_tidied_and_keep_them_as_they_are() {
    let options = json!([
        { "export": "ru", "display": "Россия\t(RU)" },
        { "export": "a\te", "display": "U\u{2011}AE\u{061C}\t1" },
    ]);
    let combo = field_pdf(json!({ "combo": { "options": options } }), None);
    let list = field_pdf(json!({ "list": { "options": options } }), None);
    for (pdf, value, words) in [
        (&combo, "ru", "Россия (RU)"),
        (&combo, "a\te", "U-AE 1"),
        (&list, "a\te", "Россия (RU)U-AE 1"),
    ] {
        let out = fill(pdf, value);
        assert_eq!(stored(&out), value);
        assert_eq!(drawn(&out), words);
        assert_eq!(entry(&out, b"Opt"), entry(pdf, b"Opt"));
        assert_eq!(
            inspect(&out)["form_fields"][0]["options"],
            inspect(pdf)["form_fields"][0]["options"]
        );
    }
    assert_eq!(
        entry(&fill(&list, "a\te"), b"I"),
        Some("Array([Int(1)])".into())
    );

    // Choices that are their own labels, and a value typed over a drop-down's.
    let mut d = reopen(&combo);
    let field = forms::fields(&d)[0].field;
    let mut fd = d.get_dict(field).unwrap();
    fd.set("Opt", Obj::Array(vec![Obj::Str(b"one\ttwo".to_vec())]));
    d.set(field, Obj::Dict(fd.clone()));
    let bare = d.to_bytes(&SaveOptions::default()).unwrap();
    fd.remove(b"Opt");
    d.set(field, Obj::Dict(fd));
    let none = d.to_bytes(&SaveOptions::default()).unwrap();
    for pdf in [&bare, &none] {
        let out = fill(pdf, "one\ttwo");
        assert_eq!(stored(&out), "one\ttwo");
        assert_eq!(drawn(&out), "one two");
        assert_eq!(entry(&out, b"Opt"), entry(pdf, b"Opt"));
    }
}

/// `text` as a UTF-16 string object, as `entry` shows one.
fn utf16(text: &str) -> String {
    let units = text.encode_utf16().flat_map(u16::to_be_bytes);
    let bytes: Vec<u8> = [0xFE, 0xFF].into_iter().chain(units).collect();
    format!("{:?}", Obj::Str(bytes))
}

#[test]
fn a_value_typed_over_choices_is_drawn_tidied_and_kept_as_typed() {
    // "one two" is another choice's export, which the drawn words aren't.
    let options = json!([
        { "export": "a", "display": "Alpha" },
        { "export": "one two", "display": "Other" },
    ]);
    let combo = field_pdf(json!({ "combo": { "options": options } }), None);
    for (typed, words) in [
        ("one\ttwo", "one two"),
        ("one\ttwo ", "one two "),
        (" one\ttwo", " one two"),
        ("a\u{2011}b ", "a-b "),
        ("a\rb", "a b"),
        ("a\r\n", "a "),
        ("a\r", "a "),
        ("Санкт\u{2011}Петербург ", "Санкт-Петербург "),
    ] {
        let out = fill(&combo, typed);
        assert_eq!(drawn(&out), words, "{typed:?}");
        assert_eq!(entry(&out, b"V"), Some(utf16(typed)), "{typed:?}");
        assert_eq!(entry(&out, b"Opt"), entry(&combo, b"Opt"));
    }
    // Of several values the first is drawn, and all are kept.
    let out = fill(&combo, json!(["a\tb ", "a"]));
    assert_eq!(drawn(&out), "a b ");
    let kept = format!("Array([{}, {:?}])", utf16("a\tb "), Obj::Str(b"a".to_vec()));
    assert_eq!(entry(&out, b"V"), Some(kept));
    // One with nothing to tidy is drawn as it is, and one cleared is gone.
    assert_eq!(drawn(&fill(&combo, "typed ")), "typed ");
    let out = fill(&fill(&combo, "a\tb "), json!([]));
    assert_eq!((drawn(&out), entry(&out, b"V")), (String::new(), None));
}

#[test]
fn choices_a_parent_field_holds_are_drawn_tidied_and_stay_there() {
    let options = json!([
        { "export": "ru", "display": "Россия\t(RU)" },
        { "export": "ae", "display": "U\u{2011}AE" },
    ]);
    let opt = |pdf: &[u8]| {
        let d = reopen(pdf);
        let field = d.get_dict(forms::fields(&d)[0].field).unwrap();
        let parent = field.get(b"Parent").and_then(|p| p.as_ref()).unwrap();
        let parent = d.get_dict(parent).unwrap();
        [&field, &parent].map(|x| x.get(b"Opt").map(|o| format!("{o:?}")))
    };
    for (kind, value, words) in [
        ("combo", "ru", "Россия (RU)"),
        ("combo", "typed\tover ", "typed over "),
        ("list", "ae", "Россия (RU)U-AE"),
    ] {
        // The field under one that holds its choices (and has no name, so the
        // field's stays `f`).
        let mut d = reopen(&field_pdf(json!({ kind: { "options": options } }), None));
        let field = forms::fields(&d)[0].field;
        let mut fd = d.get_dict(field).unwrap();
        let mut parent = Dict::new();
        parent.set("Opt", fd.remove(b"Opt").unwrap());
        parent.set("Kids", Obj::Array(vec![Obj::Ref(field)]));
        let parent = d.add(Obj::Dict(parent));
        fd.set("Parent", Obj::Ref(parent));
        d.set(field, Obj::Dict(fd));
        let root = d.root().unwrap();
        let mut cat = d.get_dict(root).unwrap();
        let mut form = d
            .dget(&cat, b"AcroForm")
            .unwrap()
            .as_dict()
            .unwrap()
            .clone();
        form.set("Fields", Obj::Array(vec![Obj::Ref(parent)]));
        cat.set("AcroForm", Obj::Dict(form));
        d.set(root, Obj::Dict(cat));
        let pdf = d.to_bytes(&SaveOptions::default()).unwrap();
        let before = opt(&pdf);
        assert!(before[0].is_none() && before[1].is_some(), "{before:?}");

        let out = fill(&pdf, value);
        assert_eq!(drawn(&out), words);
        let kept = match value {
            "typed\tover " => utf16(value),
            _ => format!("{:?}", Obj::Str(value.into())),
        };
        assert_eq!(entry(&out, b"V"), Some(kept));
        assert_eq!(opt(&out), before, "{kind}");
        if kind == "list" {
            assert_eq!(entry(&out, b"I"), Some("Array([Int(1)])".into()));
        }
    }
}

#[test]
fn a_choice_that_cant_be_drawn_is_said_to_be_the_documents() {
    let refused = |kind: &str, labels: [&str; 2]| {
        let options = json!([
            { "export": "a", "display": labels[0] },
            { "export": "b", "display": labels[1] },
        ]);
        let pdf = field_pdf(json!({ kind: { "options": options } }), None);
        let ops = json!([{ "op": "set_field", "name": "f", "value": "a" }]);
        let r = refusal(api::apply_pdf_ops_json(&pdf, &ops.to_string()));
        assert_eq!(r["code"], "invalid");
        r["message"].as_str().unwrap().to_string()
    };
    let one = "This field's choices have “日”, which can't be drawn.";
    assert_eq!(refused("list", ["English", "日本語"]), one);
    assert_eq!(refused("combo", ["日本語", "English"]), one);
    assert_eq!(
        refused("list", ["Русский", "العربية"]),
        "This field's choices have “Р” and “ا”, which can't be drawn together."
    );
}

#[test]
fn letters_no_face_has_are_refused_by_name() {
    let refused = |value: &str| {
        let ops = json!([
            { "op": "set_field", "name": "f", "value": "fine" },
            { "op": "set_field", "name": "f", "value": value },
        ]);
        let r = refusal(api::apply_pdf_ops_json(&text_field(), &ops.to_string()));
        assert_eq!((&r["code"], &r["op_index"]), (&json!("invalid"), &json!(1)));
        r["message"].as_str().unwrap().to_string()
    };
    assert_eq!(refused("Tokyo 東京"), "A form field can't hold “東”.");
    assert_eq!(refused("ok 👍"), "A form field can't hold “👍”.");
    assert_eq!(
        refused("Привет شركة"),
        "A form field can't hold “П” and “ش” together."
    );
    // Of the two faces only Vazirmatn has the rouble; neither has the tenge.
    assert_eq!(
        refused("Итого: 100 ₽"),
        "A form field can't hold “И” and “₽” together."
    );
    assert_eq!(refused("100 ₸"), "A form field can't hold “₸”.");
    all_in(&fill(&text_field(), "100 ₽"), "+Vazirmatn-Regular");
}

#[test]
fn a_field_draws_no_marks_for_tabs_breaks_and_direction_marks() {
    let text = "a\tb\r\nc\u{2067}d\u{2069}";
    let out = fill(&text_field(), text);
    // Stored as given (reading a value back leaves its `\r` out).
    assert_eq!(stored(&out), text.replace('\r', ""));
    assert_eq!(drawn(&out), "a b cd");
    // An Arabic-locale negative number as pasted, and emoji's variation marks.
    for (text, words) in [
        ("\u{061C}-12", "-12"),
        ("1\u{FE0F}2\u{FE0E}", "12"),
        ("a\u{2011}b", "a-b"),
    ] {
        let out = fill(&text_field(), text);
        assert_eq!(stored(&out), text);
        assert_eq!(drawn(&out), words);
        assert!(glyphs(&out).iter().all(|(f, ..)| f == "Helvetica"));
    }
    // By Arabic digits the mark puts the minus on their right, as it does where
    // the number was copied; a Latin word by them keeps its place. The mark is
    // a space of no width, so the spaces by it still read as spaces.
    for (text, words) in [
        ("-٤٥", "-٤٥"),
        ("\u{061C}-٤٥", "٤٥- "),
        ("\u{061C}-۴۵", "۴۵- "),
        ("USD \u{061C}-٤٥", "USD ٤٥- "),
        ("عدد \u{061C}-٤٥", "٤٥-  ددع"),
        ("عدد \u{200F}-٤٥", "٤٥-  ددع"),
    ] {
        let out = fill(&text_field(), text);
        assert_eq!(stored(&out), text);
        assert_eq!(drawn(&out), words, "{text:?}");
        all_in(&out, "+Vazirmatn-Regular");
    }
    let options = json!([{ "export": "a", "display": "\u{061C}-٤٥" }]);
    let combo = field_pdf(json!({ "combo": { "options": options } }), None);
    assert_eq!(drawn(&fill(&combo, "a")), "٤٥- ");
    let out = fill(&text_field(), "Санкт\u{2011}Петербург");
    assert_eq!(stored(&out), "Санкт\u{2011}Петербург");
    assert_eq!(drawn(&out), "Санкт-Петербург");
    all_in(&out, "+LiberationSans");
    let many = field_pdf(json!({ "text": { "multiline": true } }), None);
    let out = fill(&many, "Привет\r\nмир");
    assert_eq!(stored(&out), "Привет\nмир");
    assert_eq!(drawn(&out), "Приветмир");
    all_in(&out, "+LiberationSans");
}

#[test]
fn hebrew_is_drawn_in_liberation_sans() {
    // Reader-ops' cut-down copy of the face has no Hebrew; its publisher's has.
    let out = fill(&text_field(), "שלום");
    assert_eq!(stored(&out), "שלום");
    assert_eq!(drawn(&out), reversed("שלום"));
    all_in(&out, "+LiberationSans");
    let comb = field_pdf(json!({ "text": { "comb": true, "max_len": 8 } }), None);
    let out = fill(&comb, "שלום");
    assert_eq!(drawn(&out), format!("    {}", reversed("שלום")));
}

#[test]
fn pointed_hebrew_is_drawn_in_liberation_sans() {
    // Every point and mark the face has, each on a letter: Reader-ops'
    // cut-down copy had none of them.
    let points =
        ('\u{5B0}'..='\u{5BD}').chain("\u{5BF}\u{5C1}\u{5C2}\u{5C4}\u{5C5}\u{5C7}".chars());
    for point in points {
        let text = format!("\u{5D1}{point}");
        let out = fill(&text_field(), text.as_str());
        assert_eq!(stored(&out), text, "{point:?}");
        // The point's glyph reads as the point, the letter's as the letter; the
        // two drawn as one glyph, as typed.
        let seen = drawn(&out);
        assert!(
            seen == text || seen == reversed(&text),
            "{point:?}: {seen:?}"
        );
        all_in(&out, "+LiberationSans");
    }
    // Shalom, its shin's vowel before its dot (as Unicode orders them) and after
    // (as typed): the shin and its dot are one glyph, and so are the vav and its.
    for text in [
        "\u{5E9}\u{5B8}\u{5C1}\u{5DC}\u{5D5}\u{5B9}\u{5DD}",
        "\u{5E9}\u{5C1}\u{5B8}\u{5DC}\u{5D5}\u{5B9}\u{5DD}",
    ] {
        let out = fill(&text_field(), text);
        assert_eq!(stored(&out), text);
        assert_eq!(
            drawn(&out),
            "\u{5DD}\u{5D5}\u{5B9}\u{5DC}\u{5B8}\u{5E9}\u{5C1}"
        );
        all_in(&out, "+LiberationSans");

        // In cells each letter has its points with it, right to left from the
        // last one, as without points.
        let comb = field_pdf(json!({ "text": { "comb": true, "max_len": 8 } }), None);
        let out = fill(&comb, text);
        assert_eq!(stored(&out), text);
        all_in(&out, "+LiberationSans");
        let want = [
            (0, " "),
            (1, " "),
            (2, " "),
            (3, " "),
            (4, "\u{5DD}"),
            (5, "\u{5D5}\u{5B9}"),
            (6, "\u{5DC}"),
            (7, "\u{5B8}\u{5E9}\u{5C1}"),
        ];
        assert_eq!(seats(&out, 8), want.map(|(i, t)| (i, t.to_string())));
    }
}

/// What each of a comb field's `cells` cells shows: the cell its words start in
/// and their text, left to right.
fn seats(pdf: &[u8], cells: usize) -> Vec<(usize, String)> {
    let widget = forms::fields(&reopen(pdf))[0].widgets[0].annot;
    let content = appearance(pdf, &format!("{} {}", widget.num, widget.gn));
    let content = String::from_utf8(content).unwrap();
    let mut glyphs = glyphs(pdf).into_iter();
    let mut x = 0.0;
    let mut out = Vec::new();
    for line in content.lines() {
        let Some((at, ops)) = line.split_once(" Td ") else {
            continue;
        };
        x += at.split(' ').next().unwrap().parse::<f64>().unwrap();
        let codes = ops.split('<').skip(1).map(|s| s.find('>').unwrap() / 4);
        let text = glyphs.by_ref().take(codes.sum()).map(|(_, _, t)| t);
        out.push(((x / (328.0 / cells as f64)) as usize, text.collect()));
    }
    out
}

/// Melekh ("king"), pointed, and its glyphs' text left to right. The face has one
/// glyph for the final kaf with its point.
const MELEKH: &str = "\u{5DE}\u{5B6}\u{5DC}\u{5B6}\u{5DA}\u{5B0}";
const MELEKH_SEEN: &str = "\u{5DA}\u{5B0}\u{5B6}\u{5DC}\u{5B6}\u{5DE}";

/// Letters that share a mark, and the same letters without one, are each copied
/// as themselves: a mark's glyph was the first letter it was on.
#[test]
fn letters_that_share_a_mark_are_copied_as_themselves() {
    // Its mem was read as its lamed.
    let out = fill(&text_field(), MELEKH);
    assert_eq!(stored(&out), MELEKH);
    assert_eq!(drawn(&out), MELEKH_SEEN);
    all_in(&out, "+LiberationSans");
    // Letters with a point and without; Arabic's vowels; an accent on letters
    // there is no one glyph for.
    for (text, face) in [
        (
            "\u{5DE}\u{5B6}\u{5DC}\u{5B6} \u{5DE}\u{5DC} \u{5DC}\u{5B0}",
            "+LiberationSans",
        ),
        (
            "\u{628}\u{650}\u{633}\u{652}\u{645}\u{650} \u{628}\u{633}",
            "+Vazirmatn-Regular",
        ),
    ] {
        let out = fill(&text_field(), text);
        assert_eq!(stored(&out), text);
        assert_eq!(drawn(&out), reversed(text), "{text:?}");
        all_in(&out, face);
    }
    let text = "р\u{301} р о\u{301} м\u{301}";
    let out = fill(&text_field(), text);
    assert_eq!(drawn(&out), text);
    all_in(&out, "+LiberationSans");

    // Line by line, where Darkline breaks them, and in a list's choices.
    let many = field_pdf(json!({ "text": { "multiline": true } }), None);
    let text = format!("{}\n\n {MELEKH}  {MELEKH}", [MELEKH; 30].join(" "));
    let out = fill(&many, text.as_str());
    assert_eq!(stored(&out), text);
    let seen = drawn(&out).replace(' ', "");
    assert_eq!(seen, MELEKH_SEEN.repeat(32));
    let options = json!([
        { "export": "a", "display": "\u{5DC}\u{5B6}" },
        { "export": "b", "display": MELEKH },
    ]);
    let list = field_pdf(json!({ "list": { "options": options } }), None);
    assert_eq!(
        drawn(&fill(&list, "b")),
        format!("\u{5B6}\u{5DC}{MELEKH_SEEN}")
    );
}

/// `pdf` with its field's own font the face `packed`, as Darkline keeps one.
fn with_own_font(pdf: &[u8], packed: &[u8]) -> Vec<u8> {
    let mut d = reopen(pdf);
    let field = forms::fields(&d)[0].field;
    let mut dict = Dict::new();
    dict.set("Filter", Obj::name(b"FlateDecode"));
    let data = Data::Bytes(packed.into());
    let file = d.add(Obj::Stream(Box::new(StreamObj { dict, data })));
    let mut fd = d.get_dict(field).unwrap();
    fd.set("ReaderFontFile", Obj::Ref(file));
    d.set(field, Obj::Dict(fd));
    d.to_bytes(&SaveOptions::default()).unwrap()
}

#[test]
fn marks_in_a_fields_own_font_are_drawn_and_copied_alike() {
    let liberation = include_bytes!("../assets/LiberationSans-Regular.ttf.z");
    let comb = field_pdf(json!({ "text": { "comb": true, "max_len": 8 } }), None);
    for field in [text_field(), comb] {
        let out = fill(&with_own_font(&field, liberation), MELEKH);
        assert_eq!(stored(&out), MELEKH);
        assert!(entry(&out, b"ReaderFontFile").is_some());
        assert_eq!(drawn(&out).trim_start(), MELEKH_SEEN);
        assert_eq!(glyphs(&out), glyphs(&fill(&field, MELEKH)));
    }
}

#[test]
fn a_letters_marks_share_its_cell() {
    let comb = field_pdf(json!({ "text": { "comb": true, "max_len": 8 } }), None);
    for (text, want) in [
        (
            MELEKH,
            vec![
                (5, "\u{5DA}\u{5B0}"),
                (6, "\u{5B6}\u{5DC}"),
                (7, "\u{5B6}\u{5DE}"),
            ],
        ),
        // Arabic's vowels, and a mark where words read left to right.
        (
            "\u{628}\u{650}\u{633}\u{650}",
            vec![(6, "\u{650}\u{633}"), (7, "\u{650}\u{628}")],
        ),
        (
            "р\u{301}ом\u{301}",
            vec![(0, "р\u{301}"), (1, "о"), (2, "м\u{301}")],
        ),
        // A letter drawn as one glyph with its mark, which no word of the line
        // has alone, or joined alone: Persian's khaneh-ye, Quran, Ahmad.
        (
            "خانه\u{654}",
            vec![(4, "ه\u{654}"), (5, "ن"), (6, "ا"), (7, "خ")],
        ),
        (
            "قرا\u{653}ن",
            vec![(4, "ن"), (5, "ا\u{653}"), (6, "ر"), (7, "ق")],
        ),
        (
            "ا\u{654}حمد",
            vec![(4, "د"), (5, "م"), (6, "ح"), (7, "ا\u{654}")],
        ),
        // A bracket, which is the other one in a line read right to left.
        (
            "\u{5E9}\u{5B8}(\u{5DD}",
            vec![(5, "\u{5DD}"), (6, "("), (7, "\u{5B8}\u{5E9}")],
        ),
        // `/MaxLen` counts marks: the last letter is the ninth character.
        (
            "\u{5DE}\u{5B6}\u{5DC}\u{5B6}\u{5DE}\u{5B6}\u{5DC}\u{5B6}\u{5DC}",
            vec![
                (4, "\u{5B6}\u{5DC}"),
                (5, "\u{5B6}\u{5DE}"),
                (6, "\u{5B6}\u{5DC}"),
                (7, "\u{5B6}\u{5DE}"),
            ],
        ),
    ] {
        let out = fill(&comb, text);
        let kept: String = text.chars().take(8).collect();
        assert_eq!(stored(&out), kept);
        let seen = seats(&out, 8);
        let seen: Vec<_> = seen.iter().map(|(i, t)| (*i, t.as_str())).collect();
        let blank = seen.iter().filter(|(_, t)| *t == " ").count();
        assert_eq!(seen[blank..], want, "{text:?}");
        assert!(blank == 0 || blank + want.len() == 8, "{seen:?}");
    }
}

/// Letters the face draws as one glyph with a mark, where the line has no glyph
/// of theirs alone: a comb field refused each.
#[test]
fn a_letter_that_is_one_glyph_with_its_mark_fills_a_cell() {
    let comb = field_pdf(json!({ "text": { "comb": true, "max_len": 8 } }), None);
    let hamza_above = "اهويہےە".chars().map(|c| (c, '\u{654}'));
    let hamza_below = "اآأ".chars().map(|c| (c, '\u{655}'));
    for (letter, mark) in hamza_above.chain(hamza_below).chain([('ا', '\u{653}')]) {
        for text in [format!("ن{letter}{mark}ن"), format!("{letter}{mark}")] {
            let out = fill(&comb, text.as_str());
            assert_eq!(stored(&out), text);
            all_in(&out, "+Vazirmatn-Regular");
            let sorted = |t: &str| {
                let mut t: Vec<char> = t.chars().collect();
                t.sort_unstable();
                t
            };
            let seen = seats(&out, 8);
            let seen = seen.iter().filter(|(_, t)| t != " ");
            let seen: Vec<_> = seen.map(|(i, t)| (*i, sorted(t))).collect();
            let cell = sorted(&format!("{letter}{mark}"));
            let want = match text.starts_with('ن') {
                true => vec![(5, vec!['ن']), (6, cell), (7, vec!['ن'])],
                false => vec![(7, cell)],
            };
            assert_eq!(seen, want, "{text:?}");
        }
    }
}

/// A list is drawn from the choice it is scrolled to (`/TI`), and copied as the
/// choices in view, however alike the others are.
#[test]
fn a_scrolled_list_is_copied_as_the_choices_in_view() {
    let latin = ["1", "2", "3", "4", "5", "6", "7", "р\u{301}"];
    let hebrew = [
        "יום א׳",
        "יום ב׳",
        "יום ג׳",
        "יום ד׳",
        "יום ה׳",
        "\u{5E9}\u{5B7}\u{5D1}",
    ];
    for (labels, rtl) in [(&latin[..], false), (&hebrew[..], true)] {
        let options: Vec<Value> = labels
            .iter()
            .enumerate()
            .map(|(i, label)| json!({ "export": i.to_string(), "display": label }))
            .collect();
        let list = field_pdf(json!({ "list": { "options": options } }), None);
        for top in 0..labels.len() + 2 {
            let mut d = reopen(&list);
            let field = forms::fields(&d)[0].field;
            let mut fd = d.get_dict(field).unwrap();
            fd.set("TI", Obj::Int(top as i64));
            d.set(field, Obj::Dict(fd));
            let scrolled = d.to_bytes(&SaveOptions::default()).unwrap();
            // Three have room.
            let view = labels.iter().skip(top).take(3);
            let view = view.map(|l| if rtl { reversed(l) } else { l.to_string() });
            let out = fill(&scrolled, "0");
            assert_eq!(drawn(&out), view.collect::<String>(), "{top}");
        }
    }
}

/// The grapheme joiner (U+034F), a mark that isn't seen, is drawn as the space's
/// glyph: every space was copied as it. It reads as a space, as the joiners do,
/// and as itself where there is no space.
#[test]
fn spaces_by_a_mark_not_seen_are_copied_as_spaces() {
    for (text, want) in [
        ("a\u{34F}\u{301} b c", "a \u{301} b c"),
        ("a\u{34F}\u{301}b", "a\u{34F}\u{301}b"),
        ("a b\u{34F} c", "a b  c"),
    ] {
        let out = fill(&text_field(), text);
        assert_eq!(stored(&out), text);
        assert_eq!(drawn(&out), want, "{text:?}");
        all_in(&out, "+LiberationSans");
    }
    // As the Bible spells Jerusalem: its lamed has two vowels, kept in order by
    // the joiner between them.
    let yerushalaim = "\u{5D9}\u{5B0}\u{5E8}\u{5D5}\u{5BC}\u{5E9}\u{5B8}\u{5C1}\u{5DC}\u{5B7}\u{34F}\u{5B4}\u{5DD}";
    let text = format!("עיר {yerushalaim}");
    let out = fill(&text_field(), text.as_str());
    assert_eq!(stored(&out), text);
    let sorted = |t: &str| {
        let mut t: Vec<char> = t.chars().collect();
        t.sort_unstable();
        t
    };
    let seen = drawn(&out);
    assert_eq!(sorted(&seen), sorted(&text.replace('\u{34F}', " ")));
    assert!(seen.ends_with(&reversed("עיר ")), "{seen:?}");
    // In cells too, where the empty ones are spaces.
    let comb = field_pdf(json!({ "text": { "comb": true, "max_len": 16 } }), None);
    let out = fill(&comb, yerushalaim);
    assert_eq!(stored(&out), yerushalaim);
    let seen = seats(&out, 16);
    assert!(seen[..10].iter().all(|(_, t)| t == " "), "{seen:?}");
    let lamed = sorted("\u{5DC}\u{5B7} \u{5B4}");
    assert_eq!((seen[11].0, sorted(&seen[11].1)), (11, lamed));
    assert!(!drawn(&out).contains('\u{34F}'));
}

/// A font with only CFF2 outlines is drawn by other codes, of one byte: letters
/// with marks can't be put in cells by them, so that is refused, not misdrawn.
#[test]
fn marks_in_cells_are_refused_in_a_font_of_one_byte_codes() {
    let liberation = include_bytes!("../assets/LiberationSans-Regular.ttf.z");
    let comb = field_pdf(json!({ "text": { "comb": true, "max_len": 8 } }), None);
    let cff2 = |pdf: &[u8]| {
        let mut d = reopen(&with_own_font(pdf, liberation));
        let field = d.get_dict(forms::fields(&d)[0].field).unwrap();
        let file = field.get(b"ReaderFontFile").unwrap().as_ref().unwrap();
        let Some(Obj::Stream(s)) = d.get(file) else {
            panic!("no font")
        };
        // Its outlines' table by the other's name, in its place in the order.
        let mut face = d.stream_decoded(&s).unwrap();
        let tables = usize::from(u16::from_be_bytes([face[4], face[5]]));
        let directory = &mut face[12..12 + 16 * tables];
        let mut records: Vec<Vec<u8>> = directory.chunks(16).map(<[u8]>::to_vec).collect();
        let outlines = records.iter_mut().find(|r| r.starts_with(b"glyf"));
        outlines.unwrap()[..4].copy_from_slice(b"CFF2");
        records.sort();
        directory.copy_from_slice(&records.concat());
        let data = Data::Bytes(face.as_slice().into());
        let dict = Dict::new();
        d.set(file, Obj::Stream(Box::new(StreamObj { dict, data })));
        d.to_bytes(&SaveOptions::default()).unwrap()
    };
    let ops = json!([{ "op": "set_field", "name": "f", "value": MELEKH }]);
    let r = refusal(api::apply_pdf_ops_json(&cff2(&comb), &ops.to_string()));
    assert_eq!(r["code"], "invalid");
    let why = r["message"].as_str().unwrap();
    assert!(why.contains("letters with marks in its cells"), "{why}");
    // Without cells, or without marks, it is drawn as Darkline draws it.
    assert_eq!(stored(&fill(&cff2(&text_field()), MELEKH)), MELEKH);
    assert_eq!(stored(&fill(&cff2(&comb), "שלום")), "שלום");
}

#[test]
fn cells_fill_from_the_right_for_arabic() {
    let comb = field_pdf(json!({ "text": { "comb": true, "max_len": 8 } }), None);
    let out = fill(&comb, "شركة");
    assert_eq!(stored(&out), "شركة");
    assert_eq!(drawn(&out), format!("    {}", reversed("شركة")));
    // A direction mark orders the cells and fills none.
    for text in ["\u{061C}-٤٥", "\u{200F}-٤٥"] {
        let out = fill(&comb, text);
        assert_eq!(stored(&out), text);
        assert_eq!(drawn(&out), "     ٤٥-");
    }
    // So does one before a number that only reads left to right, as Hebrew,
    // Urdu and Persian locales write a negative; Latin keeps the form's font.
    for (text, words, face) in [
        ("\u{200E}-45", "-45", "Helvetica"),
        ("\u{200E}AB 12", "AB 12", "Helvetica"),
        ("\u{200E}\u{2212}۴۵", "\u{2212}۴۵", "+Vazirmatn-Regular"),
    ] {
        let out = fill(&comb, text);
        assert_eq!(entry(&out, b"V"), Some(utf16(text)));
        assert_eq!(drawn(&out), words, "{text:?}");
        all_in(&out, face);
    }
    // Nor does a joiner, which has nothing to join there.
    for joiner in ['\u{200B}', '\u{200C}', '\u{200D}'] {
        let text = format!("می{joiner}خواهم");
        let out = fill(&comb, text.as_str());
        assert_eq!(stored(&out), text);
        assert_eq!(drawn(&out), format!(" {}", reversed("میخواهم")));
    }
    assert_eq!(drawn(&fill(&comb, "AB12")), "AB12");
    assert_eq!(drawn(&fill(&comb, "Мир")), "Мир");
}

#[test]
fn marks_not_seen_cost_no_letter_its_place() {
    let comb = field_pdf(json!({ "text": { "comb": true, "max_len": 8 } }), None);
    let line = field_pdf(json!({ "text": { "max_len": 8 } }), None);
    // (given, kept in `/V`, drawn in the cells): never more than eight
    // characters are kept, where another reader would cut the last letter.
    for (text, kept, cells) in [
        ("\u{200E}ABCDEFGH", "ABCDEFGH", "ABCDEFGH"),
        ("\u{200E}ABCDEFGHI", "ABCDEFGH", "ABCDEFGH"),
        ("\u{2067}ABCDEFGH\u{2069}", "ABCDEFGH", "ABCDEFGH"),
        ("ABCDEFGHI", "ABCDEFGH", "ABCDEFGH"),
        // A soft hyphen is seen: Helvetica draws it as a hyphen.
        ("При\u{AD}ветАВГ", "При\u{AD}ветА", "При\u{AD}ветА"),
        // Those there is room for stay, the first ones first.
        ("\u{200E}ABCDEFG", "\u{200E}ABCDEFG", "ABCDEFG"),
        ("\u{200E}A\u{200E}BCDEFG", "\u{200E}ABCDEFG", "ABCDEFG"),
        // One that is left out has still done its work: the minus on the right.
        ("\u{200F}-٤٥٦٧٨٩٠", "-٤٥٦٧٨٩٠", "٤٥٦٧٨٩٠-"),
        ("\u{061C}-٤٥٦٧٨٩٠", "-٤٥٦٧٨٩٠", "٤٥٦٧٨٩٠-"),
        ("می\u{200C}خواهمت", "میخواهمت", "تمهاوخیم"),
    ] {
        let out = fill(&comb, text);
        assert_eq!(stored(&out), kept, "{text:?}");
        assert_eq!(drawn(&out), cells, "{text:?}");
        assert_eq!(stored(&fill(&line, text)), kept, "{text:?}");
    }
    // Without cells the marks are drawn, as they are where there is no limit.
    let marked = "\u{200F}-٤٥٦٧٨٩٠";
    let free = drawn(&fill(&text_field(), marked));
    assert_eq!(drawn(&fill(&line, marked)), free);
    // A password's characters all count, and are kept as they are.
    let secret = field_pdf(json!({ "text": { "password": true, "max_len": 4 } }), None);
    let password = |pdf: &[u8]| inspect(pdf)["form_fields"][0]["password"].clone();
    assert_eq!(
        (password(&secret), password(&line)),
        (json!(true), json!(false))
    );
    let out = fill(&secret, "a\u{200D}bcd");
    assert_eq!(
        (stored(&out), drawn(&out)),
        (json!("a\u{200D}bc"), "••••".into())
    );
}

#[test]
fn a_password_is_drawn_masked_in_any_script() {
    let secret = field_pdf(json!({ "text": { "password": true } }), None);
    let out = fill(&secret, "東京Мир");
    assert_eq!(stored(&out), "東京Мир");
    assert_eq!(drawn(&out), "•••••");
}

#[test]
fn a_form_in_a_composite_font_draws_its_words() {
    // Darkline writes no codes for a Type0 font: even "Ada" came out "???".
    let mut font = Dict::new();
    font.set("Type", Obj::name(b"Font"));
    font.set("Subtype", Obj::name(b"Type0"));
    font.set("BaseFont", Obj::name(b"Own"));
    font.set("Encoding", Obj::name(b"Identity-H"));
    let pdf = field_pdf(json!({ "text": {} }), Some(font));
    for text in ["Ada", "Привет"] {
        let out = fill(&pdf, text);
        assert_eq!((stored(&out), drawn(&out)), (json!(text), text.into()));
        all_in(&out, "+LiberationSans");
    }
}
