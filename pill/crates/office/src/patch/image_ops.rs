//! Inserting pictures: a base64 PNG, JPEG or GIF, checked by its magic
//! bytes and header dimensions, placed on a slide (`pptx_insert_image`) or
//! in its own paragraph of a document (`docx_insert_image`). A document's
//! pictures are then resized, given alt text (`docx_update_image`) or
//! deleted (`docx_delete_image`).

use std::collections::HashMap;

use crate::docx;
use crate::package::sha256_hex;
use crate::pptx;
use crate::xml::{escape_attr, Document, Element, Splice};

use super::docx_ops::{field_depth_before, removal_hazard};
use super::pptx_ops::MAX_COORD;
use super::util::{self, check_hash, prefix_for, Quoted};
use super::{check_text, invalid, precondition, unsupported, PatchError, Patcher};

/// The most decoded image bytes taken (10 MiB).
pub(crate) const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;
/// The longest base64 text taken (14 MiB), refused before decoding.
pub(crate) const MAX_IMAGE_BASE64: usize = 14 * 1024 * 1024;
/// The widest or tallest image taken, in pixels.
pub(crate) const MAX_IMAGE_PIXELS: u32 = 16_384;
/// EMU per pixel at 96 DPI.
const EMU_PER_PX: i64 = 9_525;
/// EMU per twip.
const EMU_PER_TWIP: i64 = 635;
/// A slide picture's natural size is scaled down to fit 7.5 × 5 in.
const SLIDE_MAX: (i64, i64) = (6_858_000, 4_572_000);
/// A document picture's natural height is held to 9 in.
const DOC_MAX_HEIGHT: i64 = 8_229_600;

const A_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const A_NS_STRICT: &str = "http://purl.oclc.org/ooxml/drawingml/main";
const R_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const R_NS_STRICT: &str = "http://purl.oclc.org/ooxml/officeDocument/relationships";
const WP_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const WP_NS_STRICT: &str = "http://purl.oclc.org/ooxml/drawingml/wordprocessingDrawing";
const PIC_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";
const PIC_NS_STRICT: &str = "http://purl.oclc.org/ooxml/drawingml/picture";
const STRICT_NS_START: &str = "http://purl.oclc.org/ooxml/";

/// A decoded, checked image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Image {
    pub bytes: Vec<u8>,
    pub ext: &'static str,
    pub content_type: &'static str,
    /// Natural size in pixels.
    pub width: u32,
    pub height: u32,
}

/// Decode standard base64 (RFC 4648, `=` padding required, ASCII
/// whitespace ignored).
pub(crate) fn decode_base64(i: usize, s: &str) -> Result<Vec<u8>, PatchError> {
    if s.len() > MAX_IMAGE_BASE64 {
        return Err(invalid(
            i,
            format!("data_base64 is longer than {MAX_IMAGE_BASE64} characters"),
        ));
    }
    let bad = |why: &str| invalid(i, format!("data_base64 is not valid base64: {why}"));
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let mut quad = [0u8; 4];
    let mut n = 0usize;
    let mut pad = 0usize;
    let mut done = false;
    for b in s.bytes() {
        if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            continue;
        }
        if done {
            return Err(bad("text after the padding"));
        }
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                // Padding fills the last two places of a quantum only.
                if n < 2 {
                    return Err(bad("misplaced padding"));
                }
                pad += 1;
                0
            }
            _ => return Err(bad("a character outside the alphabet")),
        };
        if pad > 0 && b != b'=' {
            return Err(bad("text after the padding"));
        }
        quad[n] = v;
        n += 1;
        if n == 4 {
            let bits = (u32::from(quad[0]) << 18)
                | (u32::from(quad[1]) << 12)
                | (u32::from(quad[2]) << 6)
                | u32::from(quad[3]);
            let bytes = [(bits >> 16) as u8, (bits >> 8) as u8, bits as u8];
            // The bits padding stands in for must be zero.
            let keep = 3 - pad;
            if (pad == 1 && quad[2] & 0b11 != 0) || (pad == 2 && quad[1] & 0b1111 != 0) {
                return Err(bad("non-zero bits before the padding"));
            }
            out.extend_from_slice(&bytes[..keep]);
            if out.len() > MAX_IMAGE_BYTES {
                return Err(invalid(
                    i,
                    format!("the image is larger than {MAX_IMAGE_BYTES} bytes"),
                ));
            }
            done = pad > 0;
            n = 0;
        }
    }
    if n != 0 {
        return Err(bad("a truncated last group (padding missing?)"));
    }
    if out.is_empty() {
        return Err(invalid(i, "data_base64 holds no image"));
    }
    Ok(out)
}

fn be16(b: &[u8], at: usize) -> u32 {
    u32::from(u16::from_be_bytes([b[at], b[at + 1]]))
}

fn be32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// A JPEG's `(width, height)` from its first frame header.
fn jpeg_size(b: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    loop {
        if *b.get(at)? != 0xFF {
            return None;
        }
        while *b.get(at)? == 0xFF {
            at += 1;
        }
        let marker = *b.get(at)?;
        at += 1;
        match marker {
            // Standalone markers carry no length.
            0x00 | 0x01 | 0xD0..=0xD8 => continue,
            // End of image or start of scan before any frame header.
            0xD9 | 0xDA => return None,
            _ => {}
        }
        if at + 2 > b.len() {
            return None;
        }
        let len = be16(b, at) as usize;
        if len < 2 || at + len > b.len() {
            return None;
        }
        let sof = matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
        if sof {
            if len < 7 {
                return None;
            }
            let height = be16(b, at + 3);
            let width = be16(b, at + 5);
            return Some((width, height));
        }
        at += len;
    }
}

/// Check decoded bytes are a PNG, JPEG or GIF within the pixel bounds.
pub(crate) fn sniff_image(i: usize, bytes: Vec<u8>) -> Result<Image, PatchError> {
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
    let unsupported_format = || {
        invalid(
            i,
            "the image is not a PNG, JPEG or GIF (those are the formats taken)",
        )
    };
    let corrupt = |what: &str| invalid(i, format!("the {what} image is truncated or corrupt"));
    let (ext, content_type, width, height) = if bytes.starts_with(PNG) {
        if bytes.len() < 24 || be32(&bytes, 8) != 13 || &bytes[12..16] != b"IHDR" {
            return Err(corrupt("PNG"));
        }
        ("png", "image/png", be32(&bytes, 16), be32(&bytes, 20))
    } else if bytes.starts_with(b"\xFF\xD8") {
        let (w, h) = jpeg_size(&bytes).ok_or_else(|| corrupt("JPEG"))?;
        ("jpg", "image/jpeg", w, h)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        if bytes.len() < 10 {
            return Err(corrupt("GIF"));
        }
        let le = |at: usize| u32::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]));
        ("gif", "image/gif", le(6), le(8))
    } else {
        return Err(unsupported_format());
    };
    if !(1..=MAX_IMAGE_PIXELS).contains(&width) || !(1..=MAX_IMAGE_PIXELS).contains(&height) {
        return Err(invalid(
            i,
            format!(
                "the image is {width} × {height} px; each side must be 1 to {MAX_IMAGE_PIXELS}"
            ),
        ));
    }
    Ok(Image {
        bytes,
        ext,
        content_type,
        width,
        height,
    })
}

/// Decode and check an image.
pub(crate) fn decode_image(i: usize, data_base64: &str) -> Result<Image, PatchError> {
    sniff_image(i, decode_base64(i, data_base64)?)
}

/// `a * b / c`, rounded, held to `1..=MAX_COORD`.
fn scale(a: i64, b: i64, c: i64) -> i64 {
    let (a, b, c) = (i128::from(a), i128::from(b), i128::from(c.max(1)));
    let v = (a * b + c / 2) / c;
    v.clamp(1, i128::from(MAX_COORD)) as i64
}

/// The size to draw an image at, in EMU: both sides as given, one side
/// given and the other kept in proportion, or (neither given) its natural
/// size at 96 DPI scaled down to fit `fit`.
pub(crate) fn picture_size(
    i: usize,
    img: &Image,
    (cx, cy): (Option<i64>, Option<i64>),
    (cx_name, cy_name): (&str, &str),
    fit: (i64, i64),
) -> Result<(i64, i64), PatchError> {
    for (v, name) in [(cx, cx_name), (cy, cy_name)] {
        if let Some(v) = v {
            if !(1..=MAX_COORD).contains(&v) {
                return Err(invalid(i, format!("{name} must be 1 to {MAX_COORD} EMU")));
            }
        }
    }
    let (pw, ph) = (i64::from(img.width), i64::from(img.height));
    Ok(match (cx, cy) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, scale(w, ph, pw)),
        (None, Some(h)) => (scale(h, pw, ph), h),
        (None, None) => {
            let (w, h) = (pw * EMU_PER_PX, ph * EMU_PER_PX);
            let (fw, fh) = (fit.0.max(1), fit.1.max(1));
            if w <= fw && h <= fh {
                (w, h)
            } else if i128::from(w) * i128::from(fh) >= i128::from(h) * i128::from(fw) {
                // Wider than the box: its width limits.
                (fw, scale(h, fw, w))
            } else {
                (scale(w, fh, h), fh)
            }
        }
    })
}

/// A picture's name and alt text, checked, as attributes for `cNvPr` /
/// `docPr`.
fn names(
    i: usize,
    name: Option<&str>,
    alt_text: Option<&str>,
) -> Result<(Option<String>, String), PatchError> {
    if let Some(n) = name {
        check_text(i, "name", n, 255)?;
    }
    if let Some(a) = alt_text {
        check_text(i, "alt_text", a, 1024)?;
    }
    let descr = alt_text
        .filter(|a| !a.is_empty())
        .map(|a| format!(" descr=\"{}\"", escape_attr(a)))
        .unwrap_or_default();
    Ok((name.map(str::to_string), descr))
}

/// Whether a root element's own namespace is a strict OOXML one.
fn is_strict(root: &Element) -> bool {
    let ns = match root.prefix() {
        Some(p) => root.attr(&format!("xmlns:{p}")),
        None => root.attr("xmlns"),
    };
    ns.is_some_and(|ns| ns.starts_with(STRICT_NS_START))
}

/// The largest numeric `docPr` / `cNvPr` id in a part.
fn max_drawing_id(root: &Element) -> u32 {
    std::iter::once(root)
        .chain(root.descendants())
        .filter(|e| matches!(e.local_name(), "docPr" | "cNvPr"))
        .filter_map(|e| e.attr("id").and_then(|v| v.trim().parse::<u32>().ok()))
        .max()
        .unwrap_or(0)
}

impl Patcher {
    /// The largest drawing id in the document and the stories beside it
    /// (headers, footers, notes, comments): Word wants them unique across
    /// all of them.
    fn drawing_id_max(&self, main: &str, doc: &crate::xml::Document) -> Result<u32, PatchError> {
        let mut top = max_drawing_id(&doc.root);
        for r in self.work.rels_for(main)? {
            let story = ["/header", "/footer", "/footnotes", "/endnotes", "/comments"]
                .iter()
                .any(|t| r.rel_type.ends_with(t));
            if r.external || !story {
                continue;
            }
            if let Some(part) = self.work.xml_opt(&r.target)? {
                top = top.max(max_drawing_id(&part.root));
            }
        }
        Ok(top)
    }

    /// Store an image as a fresh media part under `dir`, declare its
    /// content type, and relate `source` to it; the relationship id.
    fn add_image_part(
        &mut self,
        source: &str,
        dir: &str,
        img: Image,
    ) -> Result<String, PatchError> {
        let part = self.fresh_media_part_name(dir, img.ext);
        // The bytes move into the package (up to 10 MiB: never copied).
        self.add_part(&part, img.bytes)?;
        self.ensure_default_content_type(&part, img.ext, img.content_type)?;
        let base = util::rel_base_of(self.work.rels_for(source)?.into_iter().map(|r| r.rel_type));
        self.add_relationship(source, &format!("{base}/image"), &part)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn pptx_insert_image(
        &mut self,
        i: usize,
        slide_index: usize,
        slide_id: Option<u32>,
        data_base64: &str,
        (x, y): (i64, i64),
        size: (Option<i64>, Option<i64>),
        name: Option<&str>,
        alt_text: Option<&str>,
        expected_hash: Option<&str>,
    ) -> Result<(), PatchError> {
        if !(-MAX_COORD..=MAX_COORD).contains(&x) || !(-MAX_COORD..=MAX_COORD).contains(&y) {
            return Err(invalid(i, "the picture is off the coordinate range"));
        }
        let (name, descr) = names(i, name, alt_text)?;
        let img = decode_image(i, data_base64)?;
        let (cx, cy) = picture_size(i, &img, size, ("cx", "cy"), SLIDE_MAX)?;
        // The slide and its hash are checked before anything is written.
        let entry = self.slide_entry(i, slide_index, slide_id)?;
        let slide_hash = self
            .work
            .part(&entry.part)
            .map(sha256_hex)
            .unwrap_or_default();
        check_hash(i, expected_hash, &slide_hash)?;
        let doc = self.work.xml(&entry.part)?;
        let tree = pptx::sp_tree(&doc).ok_or_else(|| unsupported(i, "slide has no shape tree"))?;
        if tree.self_closing {
            return Err(unsupported(i, "the shape tree is empty"));
        }
        let strict = is_strict(&doc.root);
        let (a_uri, r_uri) = if strict {
            (A_NS_STRICT, R_NS_STRICT)
        } else {
            (A_NS, R_NS)
        };
        let mut decl = String::new();
        let mut bind = |uri: &str, want: &str| match prefix_for(&doc.root, uri) {
            Some(p) => p,
            None => {
                decl.push_str(&format!(" xmlns:{want}=\"{uri}\""));
                want.to_string()
            }
        };
        let a = bind(a_uri, "a");
        let r = bind(r_uri, "r");
        drop(doc);
        let rid = self.add_image_part(&entry.part, "ppt/media", img)?;
        self.insert_new_shape(i, slide_index, slide_id, expected_hash, |p, _, _, id| {
            let name = name.unwrap_or_else(|| format!("Picture {}", id.saturating_sub(1)));
            format!(
                "<{p}:pic{decl}><{p}:nvPicPr><{p}:cNvPr id=\"{id}\" name=\"{}\"{descr}/><{p}:cNvPicPr><{a}:picLocks noChangeAspect=\"1\"/></{p}:cNvPicPr><{p}:nvPr/></{p}:nvPicPr><{p}:blipFill><{a}:blip {r}:embed=\"{}\"/><{a}:stretch><{a}:fillRect/></{a}:stretch></{p}:blipFill><{p}:spPr><{a}:xfrm><{a}:off x=\"{x}\" y=\"{y}\"/><{a}:ext cx=\"{cx}\" cy=\"{cy}\"/></{a}:xfrm><{a}:prstGeom prst=\"rect\"><{a}:avLst/></{a}:prstGeom></{p}:spPr></{p}:pic>",
                escape_attr(&name),
                escape_attr(&rid),
            )
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn docx_insert_image(
        &mut self,
        i: usize,
        after: Option<usize>,
        data_base64: &str,
        size: (Option<i64>, Option<i64>),
        name: Option<&str>,
        alt_text: Option<&str>,
        expected_hash: Option<&str>,
    ) -> Result<(), PatchError> {
        let (name, descr) = names(i, name, alt_text)?;
        let img = decode_image(i, data_base64)?;
        // The block, its hash and its container are checked first.
        let (loaded, at, w) = self.insertion_point(i, after, expected_hash)?;
        let doc = &loaded.doc;
        let body = docx::body(doc)?;
        let fit = (
            super::docx_table_ops::text_width(body).saturating_mul(EMU_PER_TWIP),
            DOC_MAX_HEIGHT,
        );
        let (cx, cy) = picture_size(i, &img, size, ("width_emu", "height_emu"), fit)?;
        let top = self.drawing_id_max(&loaded.main, doc)?;
        let ids = top.checked_add(1).zip(top.checked_add(2));
        let (doc_pr_id, pic_id) =
            ids.ok_or_else(|| unsupported(i, "the document has no free drawing id"))?;
        let name = name.unwrap_or_else(|| format!("Picture {doc_pr_id}"));
        let (wp, a, pic, r) = if is_strict(&doc.root) {
            (WP_NS_STRICT, A_NS_STRICT, PIC_NS_STRICT, R_NS_STRICT)
        } else {
            (WP_NS, A_NS, PIC_NS, R_NS)
        };
        let rid = self.add_image_part(&loaded.main, "word/media", img)?;
        let name = escape_attr(&name);
        let xml = format!(
            "<{w}:p><{w}:r><{w}:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\" xmlns:wp=\"{wp}\" xmlns:a=\"{a}\" xmlns:pic=\"{pic}\" xmlns:r=\"{r}\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/><wp:docPr id=\"{doc_pr_id}\" name=\"{name}\"{descr}/><wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect=\"1\"/></wp:cNvGraphicFramePr><a:graphic><a:graphicData uri=\"{pic}\"><pic:pic><pic:nvPicPr><pic:cNvPr id=\"{pic_id}\" name=\"{name}\"{descr}/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"{}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></{w}:drawing></{w}:r></{w}:p>",
            escape_attr(&rid),
        );
        let bytes = doc.splice(vec![Splice::insert(at, xml)])?;
        self.set_part(&loaded.main, bytes)?;
        self.note_inserted(after, 1)
    }
}

/// A drawing of a paragraph and the elements it sits in, from the
/// paragraph's child down to its parent.
struct Drawing<'d> {
    el: &'d Element,
    chain: Vec<&'d Element>,
}

/// A paragraph's drawings in document order, a fallback's copy
/// (`mc:Fallback`) and a drawing within a drawing left out.
fn drawings<'d>(e: &'d Element, chain: &mut Vec<&'d Element>, out: &mut Vec<Drawing<'d>>) {
    for c in e.elements() {
        match c.local_name() {
            "Fallback" => {}
            "drawing" => out.push(Drawing {
                el: c,
                chain: chain.clone(),
            }),
            _ => {
                chain.push(c);
                drawings(c, chain, out);
                chain.pop();
            }
        }
    }
}

/// The descendants of `e` named `name`, in document order, none from a
/// fallback's copy.
fn named_outside_fallback<'d>(e: &'d Element, name: &str, out: &mut Vec<&'d Element>) {
    for c in e.elements() {
        if c.local_name() == "Fallback" {
            continue;
        }
        if c.local_name() == name {
            out.push(c);
        }
        named_outside_fallback(c, name, out);
    }
}

/// A number as the editor reads one (`Number`, finite), else 0.
fn js_number(v: Option<&str>) -> f64 {
    v.map(str::trim)
        .filter(|v| !v.is_empty())
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(0.0)
}

/// The part a drawing shows when the editor counts it as a picture
/// (`docModel.ts` `parseDocxDrawings`): it has a positive size
/// (`wp:extent`) and its first `blip` embedding a part of the package
/// (`internal`: the document's relationship ids to the parts inside it,
/// lower case) names it. Its format is not looked at.
fn shown_picture_part<'m>(d: &Element, internal: &'m HashMap<String, String>) -> Option<&'m str> {
    let mut found = Vec::new();
    named_outside_fallback(d, "extent", &mut found);
    let (mut cx, mut cy) = (0.0, 0.0);
    for e in &found {
        if cx == 0.0 {
            cx = js_number(e.attr("cx"));
            cy = js_number(e.attr("cy"));
        }
    }
    if cx <= 0.0 || cy <= 0.0 {
        return None;
    }
    found.clear();
    named_outside_fallback(d, "blip", &mut found);
    found.iter().find_map(|b| {
        let id = b.attr_prefixed("embed").or_else(|| b.attr("embed"))?;
        internal.get(id).map(String::as_str)
    })
}

/// A part name as the editor compares them: no leading `/`, lower case.
fn part_key(name: &str) -> String {
    name.trim_start_matches('/').to_ascii_lowercase()
}

/// A start tag rewritten with `set` attributes and without `remove` ones.
fn retag(e: &Element, set: &[(&str, &str)], remove: &[&str]) -> Splice {
    Splice::replace(
        e.start,
        e.open_end,
        e.rebuild_start_tag(set, remove, e.self_closing),
    )
}

/// One picture of a body paragraph, found and checked for editing.
struct DocPicture<'d> {
    p: &'d Element,
    drawing: &'d Element,
    /// From the paragraph's child down to the drawing's parent.
    chain: Vec<&'d Element>,
    /// `wp:inline` or `wp:anchor`.
    frame: &'d Element,
    /// `pic:pic`.
    pic: &'d Element,
}

impl Patcher {
    /// Picture `n` of body paragraph `k`, counted as the editor counts
    /// them and showing `expect_part` when that is given; refused in a
    /// field's result, a tracked change or a locked or data-bound content
    /// control, and where it is not a plain picture.
    #[allow(clippy::too_many_arguments)]
    fn docx_picture<'d>(
        &self,
        i: usize,
        doc: &'d Document,
        main: &str,
        (k, n): (usize, usize),
        expect_part: Option<&str>,
        para_id: Option<&str>,
        expected_hash: Option<&str>,
    ) -> Result<DocPicture<'d>, PatchError> {
        let p = self.paragraph(i, doc, k, para_id, expected_hash)?;
        let refuse = |why: &str| {
            unsupported(
                i,
                format!("picture {n} of block {k} {why}; edit it in the full editor"),
            )
        };
        if field_depth_before(doc, p) != 0 {
            return Err(refuse("is inside a field's result"));
        }
        let internal: HashMap<String, String> = self
            .work
            .rels_for(main)?
            .into_iter()
            .filter(|r| !r.external)
            .map(|r| (r.id, part_key(&r.target)))
            .collect();
        let mut all = Vec::new();
        drawings(p, &mut Vec::new(), &mut all);
        let shown: Vec<(Drawing<'d>, &str)> = all
            .into_iter()
            .filter_map(|d| shown_picture_part(d.el, &internal).map(|part| (d, part)))
            .collect();
        let count = shown.len();
        let Some((Drawing { el: drawing, chain }, part)) = shown.into_iter().nth(n) else {
            return Err(precondition(
                i,
                format!("block {k} has {count} pictures; there is no picture {n}"),
            ));
        };
        if let Some(want) = expect_part {
            if part_key(want) != part {
                return Err(precondition(
                    i,
                    format!(
                        "picture {n} of block {k} shows {:?}, expected {:?}",
                        Quoted(part),
                        Quoted(want)
                    ),
                ));
            }
        }
        for e in &chain {
            match e.local_name() {
                "ins" | "del" | "moveFrom" | "moveTo" => {
                    return Err(refuse("is a tracked change"));
                }
                "fldSimple" => return Err(refuse("is inside a field's result")),
                "sdt" => {
                    if let Some(pr) = e.child("sdtPr") {
                        if pr.child("lock").is_some() || pr.child("dataBinding").is_some() {
                            return Err(refuse("is inside a locked or data-bound content control"));
                        }
                    }
                }
                _ => {}
            }
        }
        // A field opened before the picture, in this paragraph, and not
        // yet closed: the picture is its result.
        let mut depth = 0i32;
        for f in p.descendants_named("fldChar") {
            if f.start >= drawing.start {
                break;
            }
            match f.attr_prefixed("fldCharType") {
                Some("begin") => depth += 1,
                Some("end") => depth -= 1,
                _ => {}
            }
        }
        if depth != 0 {
            return Err(refuse("is inside a field's result"));
        }
        let frame = drawing
            .elements()
            .find(|e| matches!(e.local_name(), "inline" | "anchor"))
            .ok_or_else(|| refuse("is not an inline or anchored picture"))?;
        let pic = frame
            .path(&["graphic", "graphicData", "pic"])
            .ok_or_else(|| refuse("is not a plain picture"))?;
        if frame.descendants_named("drawing").next().is_some() {
            return Err(refuse("holds another drawing"));
        }
        Ok(DocPicture {
            p,
            drawing,
            chain,
            frame,
            pic,
        })
    }

    /// Resize picture `n` of block `k` (one side given keeps its
    /// proportions) and set or clear its alt text.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn docx_update_image(
        &mut self,
        i: usize,
        (k, n): (usize, usize),
        (width, height): (Option<i64>, Option<i64>),
        alt_text: Option<&str>,
        expect_part: Option<&str>,
        para_id: Option<&str>,
        expected_hash: Option<&str>,
    ) -> Result<(), PatchError> {
        if width.is_none() && height.is_none() && alt_text.is_none() {
            return Err(invalid(i, "give width_emu, height_emu or alt_text"));
        }
        for (v, name) in [(width, "width_emu"), (height, "height_emu")] {
            if let Some(v) = v {
                if !(1..=MAX_COORD).contains(&v) {
                    return Err(invalid(i, format!("{name} must be 1 to {MAX_COORD} EMU")));
                }
            }
        }
        if let Some(a) = alt_text {
            check_text(i, "alt_text", a, 1024)?;
        }
        let loaded = docx::load_document(&self.work)?;
        let doc = &loaded.doc;
        let t = self.docx_picture(
            i,
            doc,
            &loaded.main,
            (k, n),
            expect_part,
            para_id,
            expected_hash,
        )?;
        let refuse = |why: &str| {
            unsupported(
                i,
                format!("picture {n} of block {k} {why}; edit it in the full editor"),
            )
        };
        let mut edits = Vec::new();
        if width.is_some() || height.is_some() {
            let extent = t
                .frame
                .child("extent")
                .ok_or_else(|| refuse("has no size"))?;
            let side = |name: &str| {
                extent
                    .attr(name)
                    .and_then(|v| v.trim().parse::<i64>().ok())
                    .filter(|v| *v > 0)
                    .ok_or_else(|| refuse("has no whole, positive size to scale"))
            };
            let (cx, cy) = match (width, height) {
                (Some(w), Some(h)) => (w, h),
                (Some(w), None) => (w, scale(w, side("cy")?, side("cx")?)),
                (None, Some(h)) => (scale(h, side("cx")?, side("cy")?), h),
                (None, None) => unreachable!("one side is given"),
            };
            let (cx, cy) = (cx.to_string(), cy.to_string());
            let set = [("cx", cx.as_str()), ("cy", cy.as_str())];
            edits.push(retag(extent, &set, &[]));
            if let Some(ext) = t.pic.path(&["spPr", "xfrm", "ext"]) {
                edits.push(retag(ext, &set, &[]));
            }
        }
        if let Some(a) = alt_text {
            let doc_pr = t
                .frame
                .child("docPr")
                .ok_or_else(|| refuse("has no drawing properties"))?;
            let c_nv_pr = t.pic.path(&["nvPicPr", "cNvPr"]);
            for e in std::iter::once(doc_pr).chain(c_nv_pr) {
                edits.push(if a.is_empty() {
                    retag(e, &[], &["descr"])
                } else {
                    retag(e, &[("descr", a)], &[])
                });
            }
        }
        let bytes = doc.splice(edits)?;
        self.set_part(&loaded.main, bytes)?;
        self.mark_block(k);
        Ok(())
    }

    /// Delete picture `n` of block `k`: its paragraph too when that holds
    /// nothing else and may go, else just the picture (and its run when the
    /// run holds nothing else).
    pub(super) fn docx_delete_image(
        &mut self,
        i: usize,
        (k, n): (usize, usize),
        expect_part: Option<&str>,
        para_id: Option<&str>,
        expected_hash: Option<&str>,
    ) -> Result<(), PatchError> {
        self.block_map_mut()?;
        let loaded = docx::load_document(&self.work)?;
        let doc = &loaded.doc;
        let body = docx::body(doc)?;
        let t = self.docx_picture(
            i,
            doc,
            &loaded.main,
            (k, n),
            expect_part,
            para_id,
            expected_hash,
        )?;
        let refuse = |why: &str| {
            unsupported(
                i,
                format!("picture {n} of block {k} {why}; delete it in the full editor"),
            )
        };
        let run_at = t
            .chain
            .iter()
            .rposition(|e| e.local_name() == "r")
            .ok_or_else(|| refuse("is not in a run"))?;
        let run = t.chain[run_at];
        // What goes from the run: the drawing, or the alternate content
        // (its choice and fallback) it is the choice of.
        let unit = match t.chain.get(run_at + 1) {
            None => t.drawing,
            Some(e) if e.local_name() == "AlternateContent" => *e,
            Some(_) => return Err(refuse("is wrapped in content this editor does not take")),
        };
        let run_only = run
            .elements()
            .all(|c| c.local_name() == "rPr" || c.start == unit.start);
        let p = t.p;
        let blocks = docx::body_blocks(body);
        let whole = run_only
            && run_at == 0
            && p.elements()
                .all(|c| c.local_name() == "pPr" || c.start == run.start)
            && docx::paragraph_text(p).is_empty()
            && body.elements().any(|e| e.start == p.start)
            && p.path(&["pPr", "sectPr"]).is_none()
            && blocks.len() > 1
            && !(k + 1 == blocks.len() && k > 0 && blocks[k - 1].local_name() == "tbl")
            && removal_hazard(p).is_none();
        if whole {
            let bytes = doc.splice(vec![Splice::replace(p.start, p.end, "")])?;
            self.set_part(&loaded.main, bytes)?;
            let map = self.block_map_mut()?;
            if k < map.len() {
                map.remove(k);
            }
            return Ok(());
        }
        let gone = if run_only { run } else { unit };
        if let Some(why) = removal_hazard(gone) {
            return Err(refuse(why));
        }
        let bytes = doc.splice(vec![Splice::replace(gone.start, gone.end, "")])?;
        self.set_part(&loaded.main, bytes)?;
        self.mark_block(k);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(bytes: &[u8]) -> String {
        const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut s = String::new();
        for c in bytes.chunks(3) {
            let n = (u32::from(c[0]) << 16)
                | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
                | u32::from(*c.get(2).unwrap_or(&0));
            for k in 0..4 {
                if k <= c.len() {
                    s.push(A[(n >> (18 - 6 * k) & 63) as usize] as char);
                } else {
                    s.push('=');
                }
            }
        }
        s
    }

    #[test]
    fn base64_round_trips_and_refuses_what_is_not() {
        for v in [
            &b"f"[..],
            b"fo",
            b"foo",
            b"foob",
            b"fooba",
            b"foobar",
            &[0u8, 255, 128],
        ] {
            assert_eq!(decode_base64(0, &b64(v)).unwrap(), v);
        }
        assert_eq!(decode_base64(0, " Zm9v\r\nYmFy\t").unwrap(), b"foobar");
        for bad in [
            "", "   ", "Zm9", "Zm9v=", "Z===", "Zg=a", "Zm9v!", "Zg==Zg==", "Zh==", "Zm9=", "=Zm9",
        ] {
            assert!(decode_base64(0, bad).is_err(), "{bad:?}");
        }
        assert_eq!(decode_base64(0, "Zm8=").unwrap(), b"fo");
    }

    #[test]
    fn sizes_keep_the_aspect_ratio() {
        let img = Image {
            bytes: vec![],
            ext: "png",
            content_type: "image/png",
            width: 200,
            height: 100,
        };
        let s = |cx, cy| picture_size(0, &img, (cx, cy), ("cx", "cy"), SLIDE_MAX);
        assert_eq!(s(Some(10), Some(10)).unwrap(), (10, 10));
        assert_eq!(s(Some(1000), None).unwrap(), (1000, 500));
        assert_eq!(s(None, Some(1000)).unwrap(), (2000, 1000));
        assert_eq!(s(None, None).unwrap(), (200 * 9525, 100 * 9525));
        assert_eq!(s(Some(1), None).unwrap(), (1, 1));
        assert!(s(Some(0), None).is_err());
        assert!(s(None, Some(-5)).is_err());
        assert!(s(Some(MAX_COORD + 1), None).is_err());
        assert_eq!(
            s(Some(MAX_COORD), None).unwrap(),
            (MAX_COORD, MAX_COORD / 2)
        );
        let wide = Image {
            width: 16_000,
            height: 100,
            ..img.clone()
        };
        let (cx, cy) = picture_size(0, &wide, (None, None), ("cx", "cy"), SLIDE_MAX).unwrap();
        assert_eq!(cx, SLIDE_MAX.0);
        assert_eq!(
            cy,
            (100 * 9525 * SLIDE_MAX.0 + 16_000 * 9525 / 2) / (16_000 * 9525)
        );
        let tall = Image {
            width: 100,
            height: 16_000,
            ..img
        };
        let (cx, cy) = picture_size(0, &tall, (None, None), ("cx", "cy"), SLIDE_MAX).unwrap();
        assert_eq!(cy, SLIDE_MAX.1);
        assert!(cx >= 1 && cx < SLIDE_MAX.0);
    }

    #[test]
    fn jpeg_headers_are_scanned_to_the_frame() {
        // SOI, APP0 (len 4), fill bytes, a standalone RST0, SOF0 120 × 80.
        let j = [
            0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00, 0xFF, 0xFF, 0xD0, 0xFF, 0xC0, 0x00,
            0x0B, 0x08, 0x00, 0x50, 0x00, 0x78, 0x01, 0x01, 0x11, 0x00,
        ];
        assert_eq!(jpeg_size(&j), Some((120, 80)));
        // A DHT (0xC4) is no frame header; SOS before any frame refuses.
        let j = [0xFF, 0xD8, 0xFF, 0xC4, 0x00, 0x02, 0xFF, 0xDA, 0x00, 0x02];
        assert_eq!(jpeg_size(&j), None);
        assert_eq!(jpeg_size(&[0xFF, 0xD8, 0xFF, 0xC0, 0x00]), None);
        assert_eq!(jpeg_size(&[0xFF, 0xD8, 0x12]), None);
    }
}
