//! The engine's calls over JSON strings: what the WebAssembly exports wrap,
//! and what native tests drive. CONTRACT.md is the boundary they keep.
//!
//! Every error is a refusal as JSON: `{"code", "op_index", "message"}`.

use base64::Engine as _;
use reader_core::compare;
use reader_ops::edit::annots::{self, Markup, Shape};
use reader_ops::edit::stamps::{Border, Look};
use reader_ops::edit::{
    self, AssembleOptions, EditDoc, FontSpec, Op, OpResult, PageGeom, StandardFont, forms, redact,
    sign,
};
use reader_ops::inspect::Inspector;
use reader_ops::pdf::{Data, Obj, Ref, SaveOptions, StreamObj};
use reader_ops::{Bytes, ErrorKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The largest document the engine takes: 256 MiB.
pub const BYTES_MOST: usize = 256 << 20;

/// The most operations one call applies.
pub const OPS_MOST: usize = 2_000;

/// What a new annotation is dated when the caller gives no date: the engine
/// reads no clock, so the same operations always make the same bytes.
pub const DEFAULT_DATE: &str = "D:20000101000000Z";

#[derive(Serialize)]
struct Refusal<'a> {
    code: &'a str,
    op_index: Option<usize>,
    message: String,
}

fn refuse(code: &str, op_index: Option<usize>, message: impl Into<String>) -> String {
    serde_json::to_string(&Refusal {
        code,
        op_index,
        message: message.into(),
    })
    .unwrap_or_default()
}

pub(crate) fn invalid(op_index: Option<usize>, message: impl Into<String>) -> String {
    refuse("invalid", op_index, message)
}

/// The browser build: Darkline's engine reads the fourteen standard fonts
/// and the CMaps from what the page installs (native builds compile them in).
/// Pill compiles the same files into the module and installs them once,
/// before any call, so nothing is fetched beside it (assets/SOURCES.txt).
#[cfg(target_arch = "wasm32")]
fn ready() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        reader_core::install_web_standard_fonts(include_bytes!("../assets/standard-fonts.bin"));
        reader_core::install_web_cmaps(include_bytes!("../assets/cmaps.brotli"));
    });
}

#[cfg(not(target_arch = "wasm32"))]
fn ready() {}

/// A panic inside the engine is a refusal, never the end of the caller.
fn guarded<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    ready();
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|p| {
        let why = p
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| p.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown".into());
        Err(refuse(
            "engine_bug",
            None,
            format!("The PDF engine stopped on this file ({why})."),
        ))
    })
}

fn sized(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() > BYTES_MOST {
        return Err(refuse(
            "too_large",
            None,
            format!(
                "This PDF is {} MB; editing takes files up to {} MB.",
                bytes.len() >> 20,
                BYTES_MOST >> 20
            ),
        ));
    }
    Ok(())
}

fn to_json<T: Serialize>(v: &T) -> Result<String, String> {
    serde_json::to_string(v).map_err(|e| refuse("engine_bug", None, e.to_string()))
}

fn id_of(r: Ref) -> String {
    format!("{} {}", r.num, r.gn)
}

fn parse_id(s: &str, i: usize) -> Result<Ref, String> {
    let mut it = s.split_whitespace();
    let num = it.next().and_then(|n| n.parse::<u32>().ok());
    let gn = it.next().map_or(Some(0), |g| g.parse::<u16>().ok());
    match (num, gn, it.next()) {
        (Some(num), Some(gn), None) => Ok(Ref { src: 0, num, gn }),
        _ => Err(invalid(
            Some(i),
            format!("{s:?} is not a mark id (\"12 0\")"),
        )),
    }
}

fn r2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn rect_json(r: [f64; 4]) -> [f64; 4] {
    r.map(r2)
}

// ---------------------------------------------------------------- inspect

#[derive(Serialize)]
struct PageOut {
    index: usize,
    width: f64,
    height: f64,
    rotation: i32,
}

#[derive(Serialize)]
struct WidgetOut {
    page: usize,
    rect: [f64; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    on_state: Option<String>,
}

#[derive(Serialize)]
struct ChoiceOut {
    export: String,
    display: String,
}

#[derive(Serialize)]
struct FieldOut {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    value: Value,
    options: Vec<String>,
    choices: Vec<ChoiceOut>,
    read_only: bool,
    multiline: bool,
    password: bool,
    max_len: Option<i32>,
    widgets: Vec<WidgetOut>,
}

#[derive(Serialize)]
struct AnnotOut {
    id: String,
    page: usize,
    subtype: String,
    rect: [f64; 4],
    contents: Option<String>,
    author: Option<String>,
    editable: bool,
}

#[derive(Serialize)]
struct Capabilities {
    level: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

#[derive(Serialize)]
struct InspectOut {
    engine_version: &'static str,
    page_count: usize,
    pages: Vec<PageOut>,
    form_fields: Vec<FieldOut>,
    annotations: Vec<AnnotOut>,
    encrypted: bool,
    signed: bool,
    capabilities: Capabilities,
}

const ENCRYPTED_REASON: &str =
    "This PDF is password-protected, so Pill shows it as it is and doesn't edit it.";
const SIGNED_REASON: &str = "This PDF is digitally signed. Editing it would break the signature, so Pill shows it as it is.";

fn readonly(code: &'static str, reason: &str) -> Capabilities {
    Capabilities {
        level: "readonly",
        code: Some(code),
        reason: Some(reason.into()),
    }
}

fn open_doc(bytes: &[u8]) -> Result<EditDoc, String> {
    edit::open(Arc::new(Bytes::Owned(bytes.to_vec())), None, None).map_err(|e| match e.kind {
        ErrorKind::Encrypted => refuse("readonly", None, ENCRYPTED_REASON),
        _ => refuse(
            "unreadable",
            None,
            format!("Pill can't read this PDF: {}", e.message),
        ),
    })
}

/// The displayed page's size and turn: the visible box, sides swapped when
/// the page is turned a quarter.
fn page_out(d: &EditDoc, i: usize) -> Result<PageOut, String> {
    let r = d
        .page(i)
        .map_err(|e| refuse("unreadable", None, e.message))?;
    let g = PageGeom::of(d, r);
    let v = g.visible();
    let (w, h) = (v[2] - v[0], v[3] - v[1]);
    let (w, h) = if g.rotate % 180 == 0 { (w, h) } else { (h, w) };
    Ok(PageOut {
        index: i,
        width: r2(w),
        height: r2(h),
        rotation: g.rotate,
    })
}

pub fn inspect_pdf_json(bytes: &[u8]) -> Result<String, String> {
    guarded(|| {
        sized(bytes)?;
        let shared = Arc::new(Bytes::Owned(bytes.to_vec()));
        let inspector = match Inspector::open(shared, None) {
            Ok(i) => i,
            Err(e) if e.kind == ErrorKind::Encrypted => {
                return to_json(&InspectOut {
                    engine_version: VERSION,
                    page_count: 0,
                    pages: vec![],
                    form_fields: vec![],
                    annotations: vec![],
                    encrypted: true,
                    signed: false,
                    capabilities: readonly("encrypted", ENCRYPTED_REASON),
                });
            }
            Err(e) => {
                return Err(refuse(
                    "unreadable",
                    None,
                    format!("Pill can't read this PDF: {}", e.message),
                ));
            }
        };
        let encrypted = inspector.security().is_some();
        let form = inspector.form();
        let d = open_doc(bytes);
        let signed = match &d {
            Ok(d) => d.signatures() > 0,
            Err(_) => false,
        } || form
            .fields
            .iter()
            .any(|f| f.kind == "signature" && f.signed == Some(true));
        let mut d = match d {
            Ok(d) => d,
            Err(_) if encrypted => {
                return to_json(&InspectOut {
                    engine_version: VERSION,
                    page_count: inspector.page_count(),
                    pages: vec![],
                    form_fields: vec![],
                    annotations: vec![],
                    encrypted,
                    signed,
                    capabilities: readonly("encrypted", ENCRYPTED_REASON),
                });
            }
            Err(e) => return Err(e),
        };
        let n = d.page_count();
        let pages = (0..n)
            .map(|i| page_out(&d, i))
            .collect::<Result<Vec<_>, _>>()?;
        let mut annotations = Vec::new();
        for p in 0..n {
            // The inspector's reading of each mark's words and author: what a
            // free text box or a stamp keeps outside the markup model.
            let read: Vec<_> = inspector.annotations(p).unwrap_or_default();
            // Pill's older text boxes read as the editable marks they are (in
            // memory only: inspecting never writes).
            for r in annots::refs(&d, p) {
                adopt_text_box(&mut d, r);
            }
            for a in annots::list(&d, p).unwrap_or_default() {
                if a.subtype == "Widget" {
                    continue;
                }
                let id = id_of(a.annot);
                let other = read.iter().find(|x| x.id.as_deref() == Some(id.as_str()));
                let (contents, author) = match &a.markup {
                    Some(m) => (m.contents.clone(), m.author.clone()),
                    None => (None, None),
                };
                let contents = contents.or_else(|| other.and_then(|x| x.contents.clone()));
                let author = author.or_else(|| other.and_then(|x| x.author.clone()));
                annotations.push(AnnotOut {
                    id,
                    page: p,
                    editable: a.markup.is_some() || a.subtype == "Stamp",
                    subtype: a.subtype,
                    rect: rect_json(a.rect),
                    contents,
                    author,
                });
            }
        }
        let passwords: HashSet<String> = forms::fields(&d)
            .into_iter()
            .filter(|f| matches!(f.kind, forms::Kind::Text { password: true, .. }))
            .map(|f| f.name)
            .collect();
        let form_fields = form
            .fields
            .into_iter()
            .map(|f| FieldOut {
                widgets: f
                    .widgets
                    .iter()
                    .filter_map(|w| {
                        Some(WidgetOut {
                            page: w.page?.checked_sub(1)?,
                            rect: rect_json(w.rect.map(f64::from)),
                            on_state: w.on_state.clone(),
                        })
                    })
                    .collect(),
                password: passwords.contains(&f.name),
                name: f.name,
                kind: f.kind,
                value: f.value.unwrap_or(Value::Null),
                options: f.options,
                choices: f
                    .choices
                    .into_iter()
                    .map(|c| ChoiceOut {
                        export: c.export,
                        display: c.display,
                    })
                    .collect(),
                read_only: f.read_only,
                multiline: f.multiline,
                max_len: f.max_len,
            })
            .collect();
        let capabilities = if encrypted {
            readonly("encrypted", ENCRYPTED_REASON)
        } else if signed {
            readonly("signed", SIGNED_REASON)
        } else {
            Capabilities {
                level: "editable",
                code: None,
                reason: None,
            }
        };
        to_json(&InspectOut {
            engine_version: VERSION,
            page_count: n,
            pages,
            form_fields,
            annotations,
            encrypted,
            signed,
            capabilities,
        })
    })
}

// ---------------------------------------------------------------- apply

type Rect = [f64; 4];
type Point = [f64; 2];
type Rgb = [f64; 3];

#[derive(Deserialize)]
struct AnnotRef {
    page: usize,
    id: String,
}

#[derive(Deserialize)]
struct Area {
    page: usize,
    rects: Vec<Rect>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum SigInk {
    Strokes {
        strokes: Vec<Vec<[f32; 2]>>,
        #[serde(default)]
        #[allow(dead_code)]
        pad: Option<[f32; 2]>,
        #[serde(default)]
        width: Option<f32>,
    },
    Image {
        png_base64: String,
    },
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum PillOp {
    Highlight {
        page: usize,
        rects: Vec<Rect>,
        color: Option<Rgb>,
        opacity: Option<f64>,
        contents: Option<String>,
    },
    Underline {
        page: usize,
        rects: Vec<Rect>,
        color: Option<Rgb>,
        opacity: Option<f64>,
        contents: Option<String>,
    },
    Strike {
        page: usize,
        rects: Vec<Rect>,
        color: Option<Rgb>,
        opacity: Option<f64>,
        contents: Option<String>,
    },
    Note {
        page: usize,
        at: Point,
        contents: String,
        color: Option<Rgb>,
    },
    Ink {
        page: usize,
        strokes: Vec<Vec<Point>>,
        color: Option<Rgb>,
        width: Option<f64>,
        opacity: Option<f64>,
    },
    Rect {
        page: usize,
        rect: Rect,
        color: Option<Rgb>,
        width: Option<f64>,
        fill: Option<Rgb>,
    },
    Arrow {
        page: usize,
        from: Point,
        to: Point,
        color: Option<Rgb>,
        width: Option<f64>,
    },
    TextBox {
        page: usize,
        rect: Rect,
        text: String,
        size: Option<f64>,
        color: Option<Rgb>,
        align: Option<u8>,
    },
    Stamp {
        page: usize,
        center: Point,
        width: f64,
        text: String,
        color: Option<Rgb>,
        angle: Option<f64>,
    },
    Signature {
        page: usize,
        rect: Rect,
        ink: SigInk,
        color: Option<Rgb>,
    },
    SetField {
        name: String,
        value: Value,
    },
    MoveAnnot {
        page: usize,
        id: String,
        rect: Rect,
    },
    EditNote {
        page: usize,
        id: String,
        contents: String,
    },
    DeleteAnnots {
        items: Vec<AnnotRef>,
    },
    Rotate {
        pages: Vec<usize>,
        degrees: i32,
    },
    Crop {
        page: usize,
        rect: Rect,
    },
    Uncrop {
        pages: Vec<usize>,
    },
    InsertBlank {
        at: usize,
        count: Option<usize>,
        size: Option<[f64; 2]>,
    },
    SetPages {
        order: Vec<usize>,
    },
    Redact {
        areas: Vec<Area>,
        fill: Option<Rgb>,
    },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Batch {
    List(Vec<Value>),
    Doc {
        ops: Vec<Value>,
        #[serde(default)]
        date: Option<String>,
        #[serde(default)]
        author: Option<String>,
    },
}

#[derive(Serialize)]
struct AppliedOut {
    mode: String,
    reason: String,
    page_count: usize,
    applied: usize,
    removes_data: Vec<String>,
}

/// FNV-1a over an operation's JSON: its annotation's unique name, so the
/// same operations always make the same objects.
fn fnv(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

struct Ctx<'a> {
    base: &'a [u8],
    view: Option<reader_core::Document>,
    date: String,
    author: Option<String>,
}

fn finite(v: &[f64]) -> bool {
    v.iter().all(|x| x.is_finite())
}

fn rect_ok(r: Rect, i: usize) -> Result<Rect, String> {
    if !finite(&r) {
        return Err(invalid(Some(i), "a box needs numbers"));
    }
    let r = [
        r[0].min(r[2]),
        r[1].min(r[3]),
        r[0].max(r[2]),
        r[1].max(r[3]),
    ];
    if r[2] - r[0] < 0.5 || r[3] - r[1] < 0.5 {
        return Err(invalid(Some(i), "a box needs some size"));
    }
    Ok(r)
}

fn page_ok(d: &EditDoc, page: usize, i: usize) -> Result<usize, String> {
    let n = d.page_count();
    if page >= n {
        return Err(invalid(
            Some(i),
            format!("there is no page {} (the document has {n})", page + 1),
        ));
    }
    // A repeated page is its own page object (Darkline copies it when the
    // page list picks it again), so a mark or a turn stays on that copy. A
    // list that still names one object twice would put it on both: refused.
    let r = d.page(page).map_err(|e| failed(i, e))?;
    if d.pages().iter().filter(|&&x| x == r).count() > 1 {
        return Err(invalid(
            Some(i),
            format!("page {} repeats another page: save, then edit it", page + 1),
        ));
    }
    Ok(page)
}

fn color(c: Option<Rgb>, default: Rgb) -> Rgb {
    c.filter(|c| finite(c))
        .map_or(default, |c| c.map(|v| v.clamp(0.0, 1.0)))
}

fn markup_on(
    shape: Shape,
    color: Rgb,
    opacity: f64,
    width: f64,
    contents: Option<String>,
    author: &Option<String>,
) -> Markup {
    Markup {
        shape,
        color,
        opacity: opacity.clamp(0.05, 1.0),
        width: width.clamp(0.25, 72.0),
        contents,
        author: author.clone(),
        ..Markup::default()
    }
}

fn failed(i: usize, e: reader_core::Error) -> String {
    let code = match e.kind {
        ErrorKind::InvalidArgument => "invalid",
        _ => "op_failed",
    };
    refuse(code, Some(i), e.message)
}

fn find_annot(d: &mut EditDoc, page: usize, r: Ref, i: usize) -> Result<annots::PageAnnot, String> {
    if annots::refs(d, page).contains(&r) {
        adopt_text_box(d, r);
    }
    annots::list(d, page)
        .map_err(|e| failed(i, e))?
        .into_iter()
        .find(|a| a.annot == r)
        .ok_or_else(|| invalid(Some(i), format!("that mark isn't on page {}", page + 1)))
}

// ---------------------------------------------------------------- text boxes

/// Whether `nm` is the name Pill gave its text boxes before they took
/// Darkline's `reader-` prefix: `pill-<op>-<16 hex>`.
fn legacy_pill_name(nm: &[u8]) -> bool {
    let Some(rest) = nm.strip_prefix(b"pill-") else {
        return false;
    };
    let Some(dash) = rest.iter().position(|&b| b == b'-') else {
        return false;
    };
    let (op, hash) = (&rest[..dash], &rest[dash + 1..]);
    !op.is_empty()
        && op.iter().all(u8::is_ascii_digit)
        && hash.len() == 16
        && hash.iter().all(u8::is_ascii_hexdigit)
}

/// A text box Pill made under its older name (`pill-…`), renamed `reader-pill-…`
/// so Darkline reads it back as one of its own, which it is: Darkline drew it,
/// plain text in Helvetica, no rich text. Another writer's text box stays as
/// it is (only removable).
fn adopt_text_box(d: &mut EditDoc, r: Ref) {
    let Some(mut a) = d.get_dict(r) else {
        return;
    };
    if a.name(b"Subtype") != Some(b"FreeText".as_slice()) || a.has(b"RC") {
        return;
    }
    let nm = match a.get(b"NM") {
        Some(Obj::Str(nm)) if legacy_pill_name(nm) => nm.clone(),
        _ => return,
    };
    let mut name = b"reader-".to_vec();
    name.extend_from_slice(&nm);
    a.set("NM", Obj::Str(name));
    d.set(r, Obj::Dict(a));
}

/// Windows-1252's characters (WinAnsi, what the standard fonts are drawn in)
/// that Darkline's table leaves out: each with its code and Helvetica's width.
/// (It has € • – — ‘ ’ “ ” … ™ and Latin-1.)
const WIN_ANSI_MORE: [(char, u8, u16); 17] = [
    ('\u{201A}', 0x82, 222),  // ‚
    ('\u{0192}', 0x83, 556),  // ƒ
    ('\u{201E}', 0x84, 333),  // „
    ('\u{2020}', 0x86, 556),  // †
    ('\u{2021}', 0x87, 556),  // ‡
    ('\u{02C6}', 0x88, 333),  // ˆ
    ('\u{2030}', 0x89, 1000), // ‰
    ('\u{0160}', 0x8A, 667),  // Š
    ('\u{2039}', 0x8B, 333),  // ‹
    ('\u{0152}', 0x8C, 1000), // Œ
    ('\u{017D}', 0x8E, 611),  // Ž
    ('\u{02DC}', 0x98, 333),  // ˜
    ('\u{0161}', 0x9A, 500),  // š
    ('\u{203A}', 0x9B, 333),  // ›
    ('\u{0153}', 0x9C, 944),  // œ
    ('\u{017E}', 0x9E, 500),  // ž
    ('\u{0178}', 0x9F, 667),  // Ÿ
];

/// Helvetica's widths of codes 0xA0–0xFF (Latin-1), from its AFM.
const HELVETICA_LATIN1: [u16; 96] = [
    278, 333, 556, 556, 556, 556, 260, 556, 333, 737, 370, 556, 584, 333, 737, 333, // A0
    400, 584, 333, 333, 333, 556, 537, 278, 333, 333, 365, 556, 834, 834, 834, 611, // B0
    667, 667, 667, 667, 667, 667, 1000, 722, 667, 667, 667, 667, 278, 278, 278, 278, // C0
    722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722, 722, 667, 667, 611, // D0
    556, 556, 556, 556, 556, 556, 889, 500, 556, 556, 556, 556, 278, 278, 278, 278, // E0
    556, 556, 556, 556, 556, 556, 556, 584, 611, 556, 556, 556, 556, 500, 556, 500, // F0
];

/// `text` with each Windows-1252 character Darkline's table lacks swapped for
/// a Latin-1 one the text doesn't use, the nearest in width (so lines break
/// and align as the real letters would), and the (stand-in, real) codes.
/// None when there is nothing to swap, or too few stand-ins are left.
fn win_ansi_swap(text: &str) -> Option<(String, Vec<(u8, u8)>)> {
    let wanted: Vec<(char, u8, u16)> = WIN_ANSI_MORE
        .iter()
        .copied()
        .filter(|(c, ..)| text.contains(*c))
        .collect();
    if wanted.is_empty() {
        return None;
    }
    // Not the no-break space or the soft hyphen: a reader may treat them apart.
    let mut free: Vec<u8> = (0xA1..=0xFF_u8)
        .filter(|&b| b != 0xAD && !text.contains(char::from(b)))
        .collect();
    let mut out = text.to_string();
    let mut pairs = Vec::with_capacity(wanted.len());
    for (c, code, width) in wanted {
        let (k, _) = free.iter().enumerate().min_by_key(|(_, b)| {
            (i32::from(HELVETICA_LATIN1[usize::from(**b - 0xA0)]) - i32::from(width)).abs()
        })?;
        let stand_in = free.remove(k);
        out = out.replace(c, char::from(stand_in).encode_utf8(&mut [0; 4]));
        pairs.push((stand_in, code));
    }
    Some((out, pairs))
}

/// The text box `op` draws, new or drawn again, and the standard font its words
/// are set in. None for any other operation, or a box in a font file or a
/// system font (which a browser never has).
fn text_box(op: &Op) -> Option<(StandardFont, &Markup)> {
    let (Op::AddMarkup { markup, .. } | Op::EditMarkup { markup, .. }) = op else {
        return None;
    };
    let Shape::FreeText { font, .. } = &markup.shape else {
        return None;
    };
    match font {
        None => Some((StandardFont::Helvetica, markup)),
        Some(FontSpec::Standard(f)) => Some((*f, markup)),
        Some(_) => None,
    }
}

/// The first letter of the text box `op` draws that its font lacks. Asked
/// before Darkline draws any (`run`), not left to it: it would also take the
/// letter from its bundled faces, which the browser has only once something was
/// stamped, and what a text box takes must not turn on that. A box saved with
/// such a letter couldn't be moved or edited once opened again, and unsaved
/// edits holding one couldn't be put back (pdfEditSession.ts, `open`).
fn text_box_lacks(op: &Op) -> Option<char> {
    let (font, m) = text_box(op)?;
    m.contents
        .as_deref()?
        .chars()
        .find(|&c| c != '\n' && !crate::fields::standard_has(font, c))
}

/// A swapped text box operation: what Darkline runs, the real words, and the
/// (stand-in, real) codes to put back.
type Swapped = (Op, String, Vec<(u8, u8)>);

/// A text box's add or edit with its words swapped (`win_ansi_swap`): the
/// operation Darkline runs, the real words, and the codes to put back. None
/// for any other operation, a text box in its own font (an embedded or
/// system face, Symbol, ZapfDingbats) or words with nothing to swap.
fn text_box_swap(op: &Op) -> Option<Swapped> {
    let (font, m) = text_box(op)?;
    if font.own_encoding() {
        return None;
    }
    let text = m.contents.clone()?;
    let (swapped, pairs) = win_ansi_swap(&text)?;
    let markup = Markup {
        contents: Some(swapped),
        ..m.clone()
    };
    let op = match op {
        Op::AddMarkup { page, id, date, .. } => Op::AddMarkup {
            page: *page,
            markup,
            id: id.clone(),
            date: date.clone(),
        },
        Op::EditMarkup {
            page, annot, date, ..
        } => Op::EditMarkup {
            page: *page,
            annot: *annot,
            markup,
            date: date.clone(),
        },
        _ => return None,
    };
    Some((op, text, pairs))
}

/// A PDF text string: PDFDocEncoding when printable ASCII, else UTF-16BE (as
/// Darkline writes `/Contents`).
pub(crate) fn text_string(s: &str) -> Vec<u8> {
    if s.chars().all(|c| (' '..='~').contains(&c)) {
        return s.as_bytes().to_vec();
    }
    let mut out = vec![0xFE, 0xFF];
    for u in s.encode_utf16() {
        out.extend_from_slice(&u.to_be_bytes());
    }
    out
}

/// A content stream with each stand-in code inside its strings, `(…)`, made
/// the real one (`pairs`: stand-in, real). Escapes are kept as escapes; what
/// is outside the strings is copied as it is.
fn unswap_strings(content: &[u8], pairs: &[(u8, u8)]) -> Vec<u8> {
    let real = |b: u8| pairs.iter().find(|(s, _)| *s == b).map(|(_, r)| *r);
    let mut out = Vec::with_capacity(content.len());
    let mut depth = 0usize;
    let mut i = 0;
    while i < content.len() {
        let c = content[i];
        if depth == 0 {
            if c == b'(' {
                depth = 1;
            }
            out.push(c);
            i += 1;
            continue;
        }
        match c {
            b'\\' => {
                let digits = content[i + 1..]
                    .iter()
                    .take(3)
                    .take_while(|d| (b'0'..=b'7').contains(d))
                    .count();
                if digits == 0 {
                    // `\(`, `\)`, `\\` and the rest: both bytes as they are.
                    out.extend_from_slice(&content[i..(i + 2).min(content.len())]);
                    i += 2;
                    continue;
                }
                let v = content[i + 1..i + 1 + digits]
                    .iter()
                    .fold(0u32, |a, d| a * 8 + u32::from(d - b'0'));
                match u8::try_from(v).ok().and_then(real) {
                    Some(r) => out.extend_from_slice(format!("\\{r:03o}").as_bytes()),
                    None => out.extend_from_slice(&content[i..i + 1 + digits]),
                }
                i += 1 + digits;
            }
            b'(' => {
                depth += 1;
                out.push(c);
                i += 1;
            }
            b')' => {
                depth -= 1;
                out.push(c);
                i += 1;
            }
            _ => {
                out.push(real(c).unwrap_or(c));
                i += 1;
            }
        }
    }
    out
}

/// After a swapped text box's add or edit: its `/Contents` the real words, and
/// its appearance showing the real codes (`pairs`) where the stand-ins were.
fn restore_text_box(
    d: &mut EditDoc,
    annot: Ref,
    text: &str,
    pairs: &[(u8, u8)],
    i: usize,
) -> Result<(), String> {
    let bug = |what: &str| {
        refuse(
            "engine_bug",
            Some(i),
            format!("the text box's {what} is missing"),
        )
    };
    let mut a = d.get_dict(annot).ok_or_else(|| bug("object"))?;
    a.set("Contents", Obj::Str(text_string(text)));
    let normal = match a.get(b"AP") {
        Some(Obj::Dict(ap)) => ap.get(b"N").and_then(Obj::as_ref),
        Some(Obj::Ref(r)) => d
            .get_dict(*r)
            .and_then(|ap| ap.get(b"N").and_then(Obj::as_ref)),
        _ => None,
    }
    .ok_or_else(|| bug("appearance"))?;
    d.set(annot, Obj::Dict(a));
    edit_stream(d, normal, |content| unswap_strings(content, pairs))
        .ok_or_else(|| bug("appearance"))
}

/// Stream `r` with its content put through `edit`; None if it isn't one.
pub(crate) fn edit_stream(d: &mut EditDoc, r: Ref, edit: impl Fn(&[u8]) -> Vec<u8>) -> Option<()> {
    let Some(Obj::Stream(s)) = d.get(r) else {
        return None;
    };
    let content = edit(&d.stream_decoded(&s)?);
    let mut dict = s.dict.clone();
    dict.remove(b"DecodeParms");
    dict.remove(b"Length");
    // Compressed past 1 KB, as Darkline writes them.
    let data = if content.len() > 1024 {
        dict.set("Filter", Obj::name(b"FlateDecode"));
        reader_ops::pdf::write::deflate(&content, 6)
    } else {
        dict.remove(b"Filter");
        content
    };
    d.set(
        r,
        Obj::Stream(Box::new(StreamObj {
            dict,
            data: Data::Bytes(data.into()),
        })),
    );
    Some(())
}

fn field_value(f: &forms::FormField, v: &Value, i: usize) -> Result<forms::Value, String> {
    let bad = |want: &str| invalid(Some(i), format!("{} takes {want}", f.name));
    Ok(match &f.kind {
        forms::Kind::Text { password, .. } => {
            let text = v
                .as_str()
                .map(str::to_string)
                .or_else(|| v.as_f64().map(|n| n.to_string()))
                .ok_or_else(|| bad("text"))?;
            let text: String = text.chars().take(10_000).collect();
            forms::Value::Text(match f.max_len {
                None => text,
                // Every character of a password is one, seen or not.
                Some(most) if *password => text.chars().take(most).collect(),
                Some(most) => crate::fields::cut(&text, most),
            })
        }
        forms::Kind::Check => match v {
            Value::Bool(false) | Value::Null => forms::Value::On(None),
            Value::String(s) if s == "Off" => forms::Value::On(None),
            Value::Bool(true) => forms::Value::On(Some(
                f.widgets
                    .iter()
                    .find_map(|w| w.on.clone())
                    .unwrap_or_else(|| "Yes".into()),
            )),
            Value::String(s) if f.widgets.iter().any(|w| w.on.as_deref() == Some(s)) => {
                forms::Value::On(Some(s.clone()))
            }
            _ => return Err(bad("true or false")),
        },
        forms::Kind::Radio => match v {
            Value::Null | Value::Bool(false) => forms::Value::On(None),
            Value::String(s) if s == "Off" => forms::Value::On(None),
            Value::String(s) if f.widgets.iter().any(|w| w.on.as_deref() == Some(s)) => {
                forms::Value::On(Some(s.clone()))
            }
            _ => {
                let names: Vec<String> = f.widgets.iter().filter_map(|w| w.on.clone()).collect();
                return Err(bad(&format!("one of {}", names.join(", "))));
            }
        },
        forms::Kind::Combo { .. } | forms::Kind::List { .. } => {
            let list: Vec<String> = match v {
                Value::String(s) => vec![s.clone()],
                Value::Array(a) => a
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect(),
                Value::Null => vec![],
                _ => return Err(bad("a choice, or a list of them")),
            };
            if matches!(f.kind, forms::Kind::List { .. })
                && !f.options.is_empty()
                && list.iter().any(|c| !f.options.iter().any(|(e, _)| e == c))
            {
                return Err(bad("one of its choices"));
            }
            forms::Value::Choice(list)
        }
        forms::Kind::PushButton | forms::Kind::Signature | forms::Kind::Unknown => {
            return Err(invalid(
                Some(i),
                format!("{} isn't a field to fill", f.name),
            ));
        }
    })
}

/// A text mark (highlight, underline, strike-through) over boxes of text.
#[allow(clippy::too_many_arguments)]
fn text_mark(
    d: &EditDoc,
    (page, i): (usize, usize),
    rects: Vec<Rect>,
    shape: fn(Vec<Rect>) -> Shape,
    color: Rgb,
    opacity: f64,
    contents: Option<String>,
    (id, date, author): (&str, &str, &Option<String>),
) -> Result<Op, String> {
    let page = page_ok(d, page, i)?;
    if rects.is_empty() || rects.len() > 5_000 {
        return Err(invalid(Some(i), "a text mark needs 1 to 5000 boxes"));
    }
    let rects = rects
        .into_iter()
        .map(|r| rect_ok(r, i))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Op::AddMarkup {
        page,
        markup: markup_on(shape(rects), color, opacity, 1.0, contents, author),
        id: id.to_string(),
        date: date.to_string(),
    })
}

/// Pill's operation as Darkline's, run on `d`; Darkline's operations recorded
/// for the save report.
fn run(
    d: &mut EditDoc,
    op: PillOp,
    i: usize,
    salt: u64,
    cx: &mut Ctx<'_>,
    done: &mut Vec<Op>,
) -> Result<(), String> {
    let id = format!("pill-{i}-{salt:016x}");
    let date = cx.date.clone();
    let author = cx.author.clone();
    let mut apply = |d: &mut EditDoc, op: Op| -> Result<(), String> {
        let swap = text_box_swap(&op);
        // Asked of the words Darkline is handed: with stand-ins where there are any.
        if let Some(c) = text_box_lacks(swap.as_ref().map_or(&op, |(swapped, ..)| swapped)) {
            return Err(refuse(
                "op_failed",
                Some(i),
                format!(
                    "no font on this system has {c:?} (U+{:04X}) for a text box",
                    u32::from(c)
                ),
            ));
        }
        match swap {
            None => {
                d.apply(op.clone()).map_err(|e| failed(i, e))?;
            }
            // Windows-1252 letters Darkline's table lacks: set in stand-ins,
            // then the real codes and words put back.
            Some((swapped, text, pairs)) => {
                let made = d.apply(swapped).map_err(|e| failed(i, e))?;
                let annot = match (&op, made) {
                    (Op::EditMarkup { annot, .. }, _) => *annot,
                    (_, OpResult::Annot(r)) => r,
                    _ => return Err(refuse("engine_bug", Some(i), "the text box wasn't made")),
                };
                restore_text_box(d, annot, &text, &pairs, i)?;
            }
        }
        done.push(op);
        Ok(())
    };
    match op {
        PillOp::Highlight {
            page,
            rects,
            color: c,
            opacity,
            contents,
        } => {
            let op = text_mark(
                d,
                (page, i),
                rects,
                Shape::Highlight,
                color(c, [1.0, 0.85, 0.2]),
                opacity.unwrap_or(0.4),
                contents,
                (&id, &date, &author),
            )?;
            apply(d, op)
        }
        PillOp::Underline {
            page,
            rects,
            color: c,
            opacity,
            contents,
        } => {
            let op = text_mark(
                d,
                (page, i),
                rects,
                Shape::Underline,
                color(c, [0.13, 0.45, 0.95]),
                opacity.unwrap_or(1.0),
                contents,
                (&id, &date, &author),
            )?;
            apply(d, op)
        }
        PillOp::Strike {
            page,
            rects,
            color: c,
            opacity,
            contents,
        } => {
            let op = text_mark(
                d,
                (page, i),
                rects,
                Shape::StrikeOut,
                color(c, [0.9, 0.2, 0.2]),
                opacity.unwrap_or(1.0),
                contents,
                (&id, &date, &author),
            )?;
            apply(d, op)
        }
        PillOp::Note {
            page,
            at,
            contents,
            color: c,
        } => {
            let page = page_ok(d, page, i)?;
            if !finite(&at) {
                return Err(invalid(Some(i), "a note needs a place"));
            }
            let m = markup_on(
                Shape::Note(at),
                color(c, [1.0, 0.8, 0.2]),
                1.0,
                1.0,
                Some(contents),
                &author,
            );
            apply(
                d,
                Op::AddMarkup {
                    page,
                    markup: m,
                    id,
                    date,
                },
            )
        }
        PillOp::Ink {
            page,
            strokes,
            color: c,
            width,
            opacity,
        } => {
            let page = page_ok(d, page, i)?;
            let strokes: Vec<Vec<Point>> = strokes
                .into_iter()
                .take(1_000)
                .map(|s| {
                    s.into_iter()
                        .filter(|p| finite(p))
                        .take(20_000)
                        .collect::<Vec<_>>()
                })
                .filter(|s| !s.is_empty())
                .collect();
            if strokes.is_empty() {
                return Err(invalid(Some(i), "nothing was drawn"));
            }
            let m = markup_on(
                Shape::Ink(strokes),
                color(c, [0.9, 0.2, 0.2]),
                opacity.unwrap_or(1.0),
                width.unwrap_or(2.0),
                None,
                &author,
            );
            apply(
                d,
                Op::AddMarkup {
                    page,
                    markup: m,
                    id,
                    date,
                },
            )
        }
        PillOp::Rect {
            page,
            rect,
            color: c,
            width,
            fill,
        } => {
            let page = page_ok(d, page, i)?;
            let rect = rect_ok(rect, i)?;
            let mut m = markup_on(
                Shape::Square(rect),
                color(c, [0.9, 0.2, 0.2]),
                1.0,
                width.unwrap_or(2.0),
                None,
                &author,
            );
            m.fill_color = fill
                .filter(|f| finite(f))
                .map(|f| f.map(|v| v.clamp(0.0, 1.0)));
            apply(
                d,
                Op::AddMarkup {
                    page,
                    markup: m,
                    id,
                    date,
                },
            )
        }
        PillOp::Arrow {
            page,
            from,
            to,
            color: c,
            width,
        } => {
            let page = page_ok(d, page, i)?;
            if !finite(&from) || !finite(&to) || ((from[0] - to[0]).hypot(from[1] - to[1]) < 1.0) {
                return Err(invalid(Some(i), "an arrow needs two different ends"));
            }
            let m = markup_on(
                Shape::Arrow(from, to),
                color(c, [0.9, 0.2, 0.2]),
                1.0,
                width.unwrap_or(2.0),
                None,
                &author,
            );
            apply(
                d,
                Op::AddMarkup {
                    page,
                    markup: m,
                    id,
                    date,
                },
            )
        }
        PillOp::TextBox {
            page,
            rect,
            text,
            size,
            color: c,
            align,
        } => {
            let page = page_ok(d, page, i)?;
            let rect = rect_ok(rect, i)?;
            if text.trim().is_empty() {
                return Err(invalid(Some(i), "a text box needs words"));
            }
            let size = size
                .filter(|s| s.is_finite())
                .unwrap_or(12.0)
                .clamp(4.0, 144.0);
            let shape = Shape::FreeText {
                rect,
                size,
                align: align.filter(|a| *a <= 2),
                border_color: None,
                fill_color: None,
                font: None,
                // Drawn at the size asked for, never smaller to fit the box.
                fit: false,
            };
            let m = markup_on(
                shape,
                color(c, [0.0, 0.0, 0.0]),
                1.0,
                1.0,
                Some(text),
                &author,
            );
            apply(
                d,
                Op::AddMarkup {
                    page,
                    markup: m,
                    // Darkline reads a text box back as editable only under
                    // its own prefix (plain text in a standard font).
                    id: format!("reader-{id}"),
                    date,
                },
            )
        }
        PillOp::Stamp {
            page,
            center,
            width,
            text,
            color: c,
            angle,
        } => {
            let page = page_ok(d, page, i)?;
            let lines: Vec<String> = text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .take(6)
                .collect();
            if lines.is_empty() || !finite(&center) || !width.is_finite() || width < 8.0 {
                return Err(invalid(Some(i), "a stamp needs words, a place and a width"));
            }
            let c = color(c, [0.8, 0.1, 0.1]).map(|v| v as f32);
            let look = Look::Text {
                lines,
                color: c,
                border: Border::Box,
                name: None,
                template: None,
            };
            apply(
                d,
                Op::AddStamp {
                    page,
                    center,
                    width: width.min(2_000.0),
                    angle: angle.filter(|a| a.is_finite()).unwrap_or(0.0),
                    look,
                    author: author.clone().unwrap_or_default(),
                    id,
                    date,
                },
            )
        }
        PillOp::Signature {
            page,
            rect,
            ink,
            color: c,
        } => {
            let page = page_ok(d, page, i)?;
            let rect = rect_ok(rect, i)?;
            let c = color(c, [0.05, 0.1, 0.35]).map(|v| v as f32);
            let sig = match ink {
                SigInk::Strokes { strokes, width, .. } => {
                    let strokes: Vec<Vec<[f32; 2]>> = strokes
                        .into_iter()
                        .take(1_000)
                        .map(|s| {
                            s.into_iter()
                                .filter(|p| p.iter().all(|v| v.is_finite()))
                                .take(20_000)
                                .collect::<Vec<_>>()
                        })
                        .filter(|s| !s.is_empty())
                        .collect();
                    sign::drawn(
                        &strokes,
                        width
                            .filter(|w| w.is_finite())
                            .unwrap_or(2.5)
                            .clamp(0.5, 24.0),
                        c,
                    )
                    .map_err(|e| failed(i, e))?
                }
                SigInk::Image { png_base64 } => {
                    let png = base64::engine::general_purpose::STANDARD
                        .decode(png_base64.trim())
                        .map_err(|_| invalid(Some(i), "the signature image isn't base64"))?;
                    if png.len() > 8 << 20 {
                        return Err(invalid(Some(i), "the signature image is too large"));
                    }
                    sign::image("signature.png", &png).map_err(|e| failed(i, e))?
                }
            };
            apply(
                d,
                Op::AddSignature {
                    page,
                    rect,
                    sig,
                    id,
                    date,
                },
            )
        }
        PillOp::SetField { name, value } => {
            let fields = forms::fields(d);
            let f = fields
                .iter()
                .find(|f| f.name == name)
                .ok_or_else(|| invalid(Some(i), format!("there is no field named {name:?}")))?;
            if f.read_only {
                return Err(invalid(Some(i), format!("{name} is read-only")));
            }
            let v = field_value(f, &value, i)?;
            crate::fields::set(d, f, v, i, &mut apply)
        }
        PillOp::MoveAnnot {
            page,
            id: annot,
            rect,
        } => {
            let page = page_ok(d, page, i)?;
            let rect = rect_ok(rect, i)?;
            let r = parse_id(&annot, i)?;
            let a = find_annot(d, page, r, i)?;
            match &a.markup {
                Some(m) => {
                    let shape = match &m.shape {
                        Shape::Note(_) => {
                            m.shape.shifted([rect[0] - a.rect[0], rect[1] - a.rect[1]])
                        }
                        s => s.fitted(a.rect, rect),
                    }
                    .ok_or_else(|| {
                        invalid(
                            Some(i),
                            "a text mark stays with its text: remove it and mark the text again",
                        )
                    })?;
                    let markup = Markup { shape, ..m.clone() };
                    apply(
                        d,
                        Op::EditMarkup {
                            page,
                            annot: r,
                            markup,
                            date,
                        },
                    )
                }
                None if a.subtype == "Stamp" => apply(
                    d,
                    Op::SetAnnotRect {
                        page,
                        annot: r,
                        rect,
                        date,
                    },
                ),
                None => Err(invalid(Some(i), "Pill can't move this kind of mark")),
            }
        }
        PillOp::EditNote {
            page,
            id: annot,
            contents,
        } => {
            let page = page_ok(d, page, i)?;
            let r = parse_id(&annot, i)?;
            let a = find_annot(d, page, r, i)?;
            let m = a
                .markup
                .ok_or_else(|| invalid(Some(i), "Pill can't change this kind of mark's words"))?;
            let markup = Markup {
                contents: Some(contents),
                ..m
            };
            apply(
                d,
                Op::EditMarkup {
                    page,
                    annot: r,
                    markup,
                    date,
                },
            )
        }
        PillOp::DeleteAnnots { items } => {
            if items.is_empty() {
                return Err(invalid(Some(i), "nothing to remove"));
            }
            let mut list = Vec::with_capacity(items.len());
            for it in items {
                let page = page_ok(d, it.page, i)?;
                let r = parse_id(&it.id, i)?;
                find_annot(d, page, r, i)?;
                list.push((page, r));
            }
            apply(d, Op::DeleteAnnots { items: list })
        }
        PillOp::Rotate { pages, degrees } => {
            if degrees % 90 != 0 || degrees % 360 == 0 {
                return Err(invalid(Some(i), "pages turn by 90, 180 or 270 degrees"));
            }
            if pages.is_empty() {
                return Err(invalid(Some(i), "no pages to turn"));
            }
            // On the page objects themselves, not the page list's turn: later
            // operations then see the page as it is shown (PageGeom reads it).
            for p in pages {
                let p = page_ok(d, p, i)?;
                let r = d.page(p).map_err(|e| failed(i, e))?;
                let cur = PageGeom::of(d, r).rotate;
                let mut dict = d
                    .get_dict(r)
                    .ok_or_else(|| refuse("op_failed", Some(i), "a page object is missing"))?;
                dict.set(
                    "Rotate",
                    Obj::Int(i64::from((cur + degrees).rem_euclid(360))),
                );
                d.set(r, Obj::Dict(dict));
            }
            Ok(())
        }
        PillOp::Crop { page, rect } => {
            let page = page_ok(d, page, i)?;
            let rect = rect_ok(rect, i)?;
            apply(
                d,
                Op::Crop {
                    boxes: vec![(page, rect)],
                },
            )
        }
        PillOp::Uncrop { pages } => {
            for p in &pages {
                page_ok(d, *p, i)?;
            }
            apply(d, Op::Uncrop { pages })
        }
        PillOp::InsertBlank { at, count, size } => {
            let n = d.page_count();
            if at > n {
                return Err(invalid(Some(i), format!("pages go in at 0 to {n}")));
            }
            let count = count.unwrap_or(1);
            if count == 0 || count > 100 {
                return Err(invalid(Some(i), "insert 1 to 100 pages"));
            }
            let size = match size {
                Some(s)
                    if finite(&s)
                        && s[0] >= 36.0
                        && s[1] >= 36.0
                        && s[0] <= 14_400.0
                        && s[1] <= 14_400.0 =>
                {
                    s
                }
                Some(_) => return Err(invalid(Some(i), "a page is 36 to 14400 points a side")),
                None if n > 0 => {
                    let p = page_out(d, at.saturating_sub(1).min(n - 1))?;
                    [p.width, p.height]
                }
                None => [612.0, 792.0],
            };
            apply(d, Op::InsertBlank { at, count, size })
        }
        PillOp::SetPages { order } => {
            if order.is_empty() {
                return Err(invalid(Some(i), "a document needs at least one page"));
            }
            if order.len() > 10_000 {
                return Err(invalid(Some(i), "too many pages"));
            }
            // Indices into the pages as the operations before left them.
            let current = d.picks();
            let picks = order
                .iter()
                .map(|&p| {
                    current.get(p).copied().ok_or_else(|| {
                        invalid(
                            Some(i),
                            format!(
                                "there is no page {} (the document has {})",
                                p + 1,
                                current.len()
                            ),
                        )
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            apply(
                d,
                Op::SetPages {
                    picks,
                    options: AssembleOptions::default(),
                },
            )
        }
        PillOp::Redact { areas, fill } => {
            let mut grouped: Vec<(usize, Vec<Rect>)> = Vec::new();
            for a in areas {
                let page = page_ok(d, a.page, i)?;
                let rects = a
                    .rects
                    .into_iter()
                    .map(|r| rect_ok(r, i))
                    .collect::<Result<Vec<_>, _>>()?;
                match grouped.iter_mut().find(|(p, _)| *p == page) {
                    Some((_, rs)) => rs.extend(rects),
                    None => grouped.push((page, rects)),
                }
            }
            grouped.retain(|(_, rs)| !rs.is_empty());
            if grouped.is_empty() {
                return Err(invalid(Some(i), "nothing to redact"));
            }
            // The text under the boxes, read as the document now looks, so
            // form values and alternate texts holding it go too.
            if cx.view.is_none() {
                cx.view = Some(
                    reader_core::Document::from_bytes(cx.base.to_vec(), None)
                        .map_err(|e| failed(i, e))?,
                );
            }
            let base = cx.view.as_ref().expect("opened above");
            let view = if d.has_overlay() {
                let o = d.overlay().map_err(|e| failed(i, e))?;
                base.with_overlay(o).map_err(|e| failed(i, e))?
            } else {
                base.clone()
            };
            let terms = redact::text_under(&view, &grouped).map_err(|e| failed(i, e))?;
            let images = redact::images_under(d, &grouped).map_err(|e| failed(i, e))?;
            apply(
                d,
                Op::Redact {
                    areas: grouped,
                    images,
                    fill: Some(color(fill, [0.0, 0.0, 0.0])),
                    terms,
                    remove_hidden: true,
                },
            )
        }
    }
}

/// The edited bytes and the outcome as JSON (without the bytes).
pub fn apply_pdf_ops_json(bytes: &[u8], ops_json: &str) -> Result<(Vec<u8>, String), String> {
    guarded(|| {
        sized(bytes)?;
        let batch: Batch = serde_json::from_str(ops_json)
            .map_err(|e| invalid(None, format!("unreadable operations: {e}")))?;
        let (ops, date, author) = match batch {
            Batch::List(ops) => (ops, None, None),
            Batch::Doc { ops, date, author } => (ops, date, author),
        };
        if ops.len() > OPS_MOST {
            return Err(invalid(
                None,
                format!("at most {OPS_MOST} operations a call"),
            ));
        }
        let parsed = ops
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let salt = fnv(&v.to_string());
                serde_json::from_value::<PillOp>(v.clone())
                    .map(|op| (op, salt))
                    .map_err(|e| invalid(Some(i), format!("unreadable operation: {e}")))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut d = open_doc(bytes)?;
        if d.signatures() > 0 {
            return Err(refuse("readonly", None, SIGNED_REASON));
        }
        if Inspector::open(Arc::new(Bytes::Owned(bytes.to_vec())), None)
            .is_ok_and(|x| x.security().is_some())
        {
            return Err(refuse("readonly", None, ENCRYPTED_REASON));
        }
        if parsed.is_empty() {
            let out = AppliedOut {
                mode: "unchanged".into(),
                reason: "no operations".into(),
                page_count: d.page_count(),
                applied: 0,
                removes_data: vec![],
            };
            return Ok((bytes.to_vec(), to_json(&out)?));
        }
        let date = date
            .filter(|s| !s.trim().is_empty())
            .map(|s| annots::pdf_date(&s))
            .unwrap_or_else(|| DEFAULT_DATE.to_string());
        let mut cx = Ctx {
            base: bytes,
            view: None,
            date,
            author: author
                .filter(|a| !a.trim().is_empty())
                .map(|a| a.chars().take(200).collect()),
        };
        let mut done = Vec::new();
        let applied = parsed.len();
        for (i, (op, salt)) in parsed.into_iter().enumerate() {
            run(&mut d, op, i, salt, &mut cx, &mut done)?;
        }
        let mut out = Vec::new();
        let report = d
            .save_to(&mut out, &SaveOptions::default())
            .map_err(|e| refuse("op_failed", None, format!("saving failed: {}", e.message)))?;
        let mut removes: Vec<String> = Vec::new();
        for op in &done {
            if let Some(why) = op.removes_data()
                && !removes.iter().any(|r| r == why)
            {
                removes.push(why.to_string());
            }
        }
        let page_count = d.page_count();
        let json = to_json(&AppliedOut {
            mode: report.mode,
            reason: report.reason,
            page_count,
            applied,
            removes_data: removes,
        })?;
        Ok((out, json))
    })
}

// ---------------------------------------------------------------- diff

#[derive(Serialize)]
struct PagePairOut {
    before: Option<usize>,
    after: Option<usize>,
    status: &'static str,
}

#[derive(Serialize)]
struct ChangeOut {
    kind: &'static str,
    change: &'static str,
    page_before: Option<usize>,
    page_after: Option<usize>,
    before: Option<String>,
    after: Option<String>,
    rect_before: Option<[f64; 4]>,
    rect_after: Option<[f64; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<String>,
}

#[derive(Serialize)]
struct SummaryOut {
    changed_pages: usize,
    added_pages: usize,
    removed_pages: usize,
    changes: usize,
}

#[derive(Serialize)]
struct DiffOut {
    pages_before: usize,
    pages_after: usize,
    pages: Vec<PagePairOut>,
    changes: Vec<ChangeOut>,
    summary: SummaryOut,
}

fn side_place(s: &Option<compare::Side>) -> (Option<usize>, Option<[f64; 4]>, Option<String>) {
    let Some(s) = s else {
        return (None, None, None);
    };
    let span = s.spans.first();
    let page = span.map(|sp| sp.page);
    let rect = span.and_then(|sp| {
        let mut it = sp.rects.iter();
        let f = it.next()?;
        let mut u = [f.x0, f.y0, f.x1, f.y1];
        for r in it {
            u = [
                u[0].min(r.x0),
                u[1].min(r.y0),
                u[2].max(r.x1),
                u[3].max(r.y1),
            ];
        }
        Some(rect_json(u.map(f64::from)))
    });
    (page, rect, Some(s.text.clone()))
}

fn open_view(bytes: &[u8], which: &str) -> Result<(reader_core::Document, compare::Data), String> {
    sized(bytes)?;
    let data = Inspector::open(Arc::new(Bytes::Owned(bytes.to_vec())), None)
        .map(|x| x.compare_data(true))
        .map_err(|e| match e.kind {
            ErrorKind::Encrypted => refuse(
                "readonly",
                None,
                format!("The {which} revision is password-protected."),
            ),
            _ => refuse(
                "unreadable",
                None,
                format!("Pill can't read the {which} revision: {}", e.message),
            ),
        })?;
    let doc = reader_core::Document::from_bytes(bytes.to_vec(), None).map_err(|e| {
        refuse(
            "unreadable",
            None,
            format!("Pill can't read the {which} revision: {}", e.message),
        )
    })?;
    Ok((doc, data))
}

pub fn diff_pdfs_json(before: &[u8], after: &[u8]) -> Result<String, String> {
    guarded(|| {
        let (a, da) = open_view(before, "earlier")?;
        let (b, db) = open_view(after, "later")?;
        let o = compare::Options {
            graphics: false,
            forms: true,
            annotations: true,
            threads: 1,
            ..compare::Options::default()
        };
        let diff = compare::compare(
            &a,
            &b,
            &da,
            &db,
            &o,
            &reader_core::CancelToken::new(),
            |_| {},
        )
        .map_err(|e| {
            refuse(
                "op_failed",
                None,
                format!("comparing failed: {}", e.message),
            )
        })?;
        let changes: Vec<ChangeOut> = diff
            .changes
            .iter()
            .map(|c| {
                let (pa, ra, ta) = side_place(&c.a);
                let (pb, rb, tb) = side_place(&c.b);
                ChangeOut {
                    kind: match c.on {
                        compare::Subject::Text => "text",
                        compare::Subject::Annotation => "annotation",
                        compare::Subject::Form => "form",
                        compare::Subject::Page | compare::Subject::Graphic => "page",
                    },
                    change: c.kind.name(),
                    page_before: pa,
                    page_after: pb.or(if c.b.is_some() { Some(c.page) } else { None }),
                    before: ta,
                    after: tb,
                    rect_before: ra,
                    rect_after: rb,
                    label: c.label.clone(),
                }
            })
            .collect();
        let mut summary = SummaryOut {
            changed_pages: 0,
            added_pages: 0,
            removed_pages: 0,
            changes: changes.len(),
        };
        let pages = diff
            .alignment
            .pages
            .iter()
            .map(|p| {
                let status = match (p.a, p.b) {
                    (Some(pa), Some(pb)) => {
                        let touched = diff.changes.iter().any(|c| {
                            (c.a.is_none() && c.b.is_none() && c.page == pb)
                                || c.a
                                    .as_ref()
                                    .is_some_and(|s| s.spans.iter().any(|sp| sp.page == pa))
                                || c.b
                                    .as_ref()
                                    .is_some_and(|s| s.spans.iter().any(|sp| sp.page == pb))
                        });
                        if touched {
                            summary.changed_pages += 1;
                            "changed"
                        } else {
                            "same"
                        }
                    }
                    (None, Some(_)) => {
                        summary.added_pages += 1;
                        "added"
                    }
                    (Some(_), None) => {
                        summary.removed_pages += 1;
                        "removed"
                    }
                    (None, None) => "same",
                };
                PagePairOut {
                    before: p.a,
                    after: p.b,
                    status,
                }
            })
            .collect();
        to_json(&DiffOut {
            pages_before: a.page_count(),
            pages_after: b.page_count(),
            pages,
            changes,
            summary,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_names_are_pills_own() {
        assert!(legacy_pill_name(b"pill-0-0123456789abcdef"));
        assert!(legacy_pill_name(b"pill-12-FEDCBA9876543210"));
        assert!(!legacy_pill_name(b"pill-0-0123"));
        assert!(!legacy_pill_name(b"pill--0123456789abcdef"));
        assert!(!legacy_pill_name(b"reader-pill-0-0123456789abcdef"));
        assert!(!legacy_pill_name(b"pillow-0-0123456789abcdef"));
    }

    #[test]
    fn swaps_take_unused_letters_of_the_nearest_width() {
        // Nothing to swap: Darkline's own table sets these.
        assert!(win_ansi_swap("Café € — “ok” …").is_none());
        let (s, pairs) = win_ansi_swap("Škoda œ").unwrap();
        assert_eq!(pairs.len(), 2);
        assert!(!s.contains('Š') && !s.contains('œ'));
        for (stand_in, real) in &pairs {
            assert!(*stand_in >= 0xA1 && *stand_in != 0xAD);
            assert!(s.contains(char::from(*stand_in)));
            assert!([0x8A, 0x9C].contains(real));
        }
        // Š (667) takes À, the first unused Latin-1 letter that wide.
        assert_eq!(pairs[0], (0xC0, 0x8A));
        // A stand-in is never a character the text has.
        let (_, pairs) = win_ansi_swap("ÀÁ Š").unwrap();
        assert_eq!(pairs, vec![(0xC2, 0x8A)]);
    }

    #[test]
    fn unswap_touches_only_string_codes() {
        let pairs = [(0xC0, 0x8A), (0xE6, 0x9C)];
        let content = b"BT /Helv 12 Tf (\\300koda \\346 \\\\300 \\(x\\)) Tj ET\n0 0 m";
        let out = unswap_strings(content, &pairs);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "BT /Helv 12 Tf (\\212koda \\234 \\\\300 \\(x\\)) Tj ET\n0 0 m"
        );
        // Raw bytes inside a string, and nested parentheses.
        let out = unswap_strings(b"((a\xC0)\xC0) \xC0", &pairs);
        assert_eq!(out, b"((a\x8A)\x8A) \xC0");
    }
}
