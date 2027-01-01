//! Presentation operations: text ranges, transforms, shape styles, text
//! boxes, deleting shapes, and adding, duplicating, deleting and reordering
//! slides with their relationships kept whole.

use std::collections::BTreeSet;

use crate::package::{rels_part_name, resolve_target, sha256_hex};
use crate::pptx;
use crate::xml::{escape_attr, escape_text, Document, Element, Splice};

use super::docx_ops::{font_name, highlight, Highlight};
use super::util::{self, check_hash, prefix_for, q, quoted_pair, rebuild_element, sha256_str};
use super::{
    check_text, invalid, precondition, unsupported, Alignment, PatchError, Patcher, RunFormat,
    ShapeSelector, ShapeStyle,
};

pub(super) const A_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const P_NS: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// Largest coordinate DrawingML takes (`ST_Coordinate`).
pub(super) const MAX_COORD: i64 = 27_273_042_316_900;

/// `p:spPr` children in schema order.
const SPPR_ORDER: [&str; 15] = [
    "xfrm",
    "custGeom",
    "prstGeom",
    "noFill",
    "solidFill",
    "gradFill",
    "blipFill",
    "pattFill",
    "grpFill",
    "ln",
    "effectLst",
    "effectDag",
    "scene3d",
    "sp3d",
    "extLst",
];
const FILLS: [&str; 6] = [
    "noFill",
    "solidFill",
    "gradFill",
    "blipFill",
    "pattFill",
    "grpFill",
];
/// `a:ln` children in schema order.
const LN_ORDER: [&str; 12] = [
    "noFill",
    "solidFill",
    "gradFill",
    "pattFill",
    "prstDash",
    "custDash",
    "round",
    "bevel",
    "miter",
    "headEnd",
    "tailEnd",
    "extLst",
];
/// `a:rPr` (text character properties) children in schema order.
const TEXT_RPR_ORDER: [&str; 22] = [
    "ln",
    "noFill",
    "solidFill",
    "gradFill",
    "blipFill",
    "pattFill",
    "grpFill",
    "effectLst",
    "effectDag",
    "highlight",
    "uLnTx",
    "uLn",
    "uFillTx",
    "uFill",
    "latin",
    "ea",
    "cs",
    "sym",
    "hlinkClick",
    "hlinkMouseOver",
    "rtl",
    "extLst",
];

/// Relationship types a duplicated slide may share with its original.
const SHAREABLE: [&str; 7] = [
    "slideLayout",
    "image",
    "media",
    "video",
    "audio",
    "hyperlink",
    "slide",
];

impl Patcher {
    /// The original slide a current slide index came from.
    pub(super) fn slide_origin(&self, k: usize) -> Option<usize> {
        match &self.slide_map {
            Some(m) => m.get(k).copied().flatten(),
            None => Some(k),
        }
    }

    pub(super) fn mark_shape(&mut self, slide: usize, shape: usize) {
        let Some(os) = self.slide_origin(slide) else {
            return;
        };
        let origin = match self.shape_maps.get(&os) {
            Some(m) => m.get(shape).copied().flatten(),
            None => Some(shape),
        };
        if let Some(o) = origin {
            self.target_shapes.insert((os, o));
        }
    }

    pub(super) fn mark_notes(&mut self, slide: usize) {
        if let Some(os) = self.slide_origin(slide) {
            self.target_notes.insert(os);
        }
    }

    fn slide_map_mut(&mut self) -> Result<&mut Vec<Option<usize>>, PatchError> {
        if self.slide_map.is_none() {
            let n = pptx::load_deck(&self.work)?.slides.len();
            self.slide_map = Some((0..n).map(Some).collect());
        }
        Ok(self.slide_map.as_mut().expect("set above"))
    }

    /// The shape map of a current slide, made on first use; `None` for a
    /// slide this batch added (it has no original to compare with).
    pub(super) fn shape_map_mut(
        &mut self,
        slide: usize,
        count: usize,
    ) -> Option<&mut Vec<Option<usize>>> {
        let os = self.slide_origin(slide)?;
        Some(
            self.shape_maps
                .entry(os)
                .or_insert_with(|| (0..count).map(Some).collect()),
        )
    }

    /// Refuse a deck whose slide list a structural edit cannot keep
    /// whole: an entry with a missing, dangling, non-slide or repeated
    /// relationship id, or a repeated or unreadable slide id. Starts the
    /// slide map, which must then count every slide.
    fn check_deck(&mut self, i: usize) -> Result<(), PatchError> {
        let deck = pptx::load_deck(&self.work)?;
        let rels = self.work.rels_for(&deck.main)?;
        let refuse = |why: String| {
            unsupported(
                i,
                format!("the deck's slide list is damaged ({why}); repair it in PowerPoint"),
            )
        };
        let mut ids = BTreeSet::new();
        let mut rids = BTreeSet::new();
        let mut count = 0usize;
        if let Some(list) = deck.doc.root.child("sldIdLst") {
            for s in list.children_named("sldId") {
                count += 1;
                let id = s
                    .attr("id")
                    .and_then(|v| v.parse::<u32>().ok())
                    .ok_or_else(|| refuse("a slide without a readable id".into()))?;
                if !ids.insert(id) {
                    return Err(refuse(format!("slide id {id} appears twice")));
                }
                let rid = s
                    .attr_prefixed("id")
                    .ok_or_else(|| refuse(format!("slide {id} names no part")))?;
                if !rids.insert(rid.to_string()) {
                    return Err(refuse(format!("{rid} is listed twice")));
                }
                let ok = rels.iter().any(|r| {
                    r.id == rid
                        && !r.external
                        && r.rel_type.ends_with("/slide")
                        && self.work.part(&r.target).is_some()
                });
                if !ok {
                    return Err(refuse(format!(
                        "slide {id} points at {rid}, which is no slide"
                    )));
                }
            }
        }
        if count != deck.slides.len() {
            return Err(refuse("entries that resolve to no slide".into()));
        }
        let map = self.slide_map_mut()?;
        if map.len() != count {
            return Err(PatchError::Write(
                "the slide map no longer matches the deck".into(),
            ));
        }
        Ok(())
    }

    /// A slide's part, checked against its id.
    pub(super) fn slide_entry(
        &self,
        i: usize,
        slide_index: usize,
        slide_id: Option<u32>,
    ) -> Result<pptx::SlideEntry, PatchError> {
        let deck = pptx::load_deck(&self.work)?;
        let s = deck
            .slides
            .get(slide_index)
            .cloned()
            .ok_or_else(|| precondition(i, format!("slide {slide_index} does not exist")))?;
        if let Some(want) = slide_id {
            if s.slide_id != want {
                return Err(precondition(
                    i,
                    format!("slide {slide_index} has id {}, expected {want}", s.slide_id),
                ));
            }
        }
        Ok(s)
    }

    /// A shape's index on a slide, checked against the slide id and the
    /// shape's hash.
    pub(super) fn locate_shape(
        &self,
        i: usize,
        slide_index: usize,
        slide_id: Option<u32>,
        sel: &ShapeSelector,
        expected_hash: Option<&str>,
    ) -> Result<usize, PatchError> {
        let s = self.slide_entry(i, slide_index, slide_id)?;
        let doc = self.work.xml(&s.part)?;
        let tree = pptx::sp_tree(&doc).ok_or_else(|| unsupported(i, "slide has no shape tree"))?;
        let k = util::resolve_shape(tree, sel).ok_or_else(|| {
            precondition(
                i,
                format!("shape {sel:?} does not exist on slide {slide_index}"),
            )
        })?;
        let shape = pptx::top_shapes(tree)[k];
        check_hash(i, expected_hash, &sha256_str(shape.outer(&doc.src)))?;
        Ok(k)
    }

    pub(super) fn shape_text(
        &self,
        i: usize,
        slide_index: usize,
        at: usize,
    ) -> Result<String, PatchError> {
        let part = self.slide_part(i, slide_index)?;
        let doc = self.work.xml(&part)?;
        let tree = pptx::sp_tree(&doc).ok_or_else(|| unsupported(i, "slide has no shape tree"))?;
        let shape = pptx::top_shapes(tree)[at];
        shape
            .child("txBody")
            .map(pptx::text_body_text)
            .ok_or_else(|| unsupported(i, format!("shape {at} has no text frame")))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn pptx_replace_range(
        &mut self,
        i: usize,
        slide_index: usize,
        at: usize,
        paragraph_index: usize,
        (start, end): (usize, usize),
        expect_text: &str,
        new_text: &str,
    ) -> Result<(), PatchError> {
        // `\u{b}` (a soft line break) is not XML-safe as a character; it is
        // written as `a:br`, so it is checked as the line break it becomes.
        check_text(i, "new text", &new_text.replace('\u{b}', "\n"), 1_000_000)?;
        if new_text.contains('\n') {
            return Err(invalid(
                i,
                "a range edit stays in its paragraph: use \\u{b} for a line break",
            ));
        }
        let part = self.slide_part(i, slide_index)?;
        let doc = self.work.xml(&part)?;
        let tree = pptx::sp_tree(&doc).ok_or_else(|| unsupported(i, "slide has no shape tree"))?;
        let shape = pptx::top_shapes(tree)[at];
        let tx = shape
            .child("txBody")
            .ok_or_else(|| unsupported(i, format!("shape {at} has no text frame")))?;
        let p = tx.children_named("p").nth(paragraph_index).ok_or_else(|| {
            precondition(i, format!("shape {at} has no paragraph {paragraph_index}"))
        })?;
        let a = p.prefix().unwrap_or("a").to_string();
        let src = &doc.src;
        // Runs and line breaks, with their spans.
        let mut pieces: Vec<(&Element, usize, Vec<char>, bool)> = Vec::new();
        let mut pos = 0;
        for c in p.elements() {
            let (text, plain): (Vec<char>, bool) = match c.local_name() {
                "r" => (
                    c.child("t")
                        .map(|t| t.text())
                        .unwrap_or_default()
                        .chars()
                        .collect(),
                    c.elements().all(|e| matches!(e.local_name(), "rPr" | "t")),
                ),
                "br" => (vec!['\u{b}'], true),
                "fld" => (
                    c.child("t")
                        .map(|t| t.text())
                        .unwrap_or_default()
                        .chars()
                        .collect(),
                    false,
                ),
                "pPr" | "endParaRPr" => continue,
                // Anything else (an inline equation, an extension) holds no
                // text this reads, and is never rewritten: a range that
                // reaches across it is refused.
                _ => (Vec::new(), false),
            };
            let n = text.len();
            pieces.push((c, pos, text, plain));
            pos += n;
        }
        let text: Vec<char> = pieces.iter().flat_map(|x| x.2.iter().copied()).collect();
        if start > end {
            return Err(invalid(i, format!("range {start}..{end} runs backwards")));
        }
        if end > text.len() {
            return Err(precondition(
                i,
                format!(
                    "range {start}..{end} is outside paragraph {paragraph_index}'s {} characters",
                    text.len()
                ),
            ));
        }
        let have: String = text[start..end].iter().collect();
        if have != expect_text {
            let [have, expect_text] = quoted_pair(&have, expect_text);
            return Err(precondition(
                i,
                format!(
                    "paragraph {paragraph_index} reads {have} at {start}..{end}, expected {expect_text}"
                ),
            ));
        }
        if start == end && new_text.is_empty() {
            return Ok(());
        }
        let rpr_of = |e: &Element| {
            e.child("rPr")
                .map(|r| r.outer(src).to_string())
                .unwrap_or_default()
        };
        let edit = if text.is_empty() {
            // New text is formatted like the paragraph's end mark, without
            // the mark's hyperlink (which would turn the text into a link).
            let rpr = p
                .child("endParaRPr")
                .map(|e| super::end_mark_as_rpr(e, src, &["hlinkClick", "hlinkMouseOver"]))
                .unwrap_or_default();
            let at_pos = p.child("endParaRPr").map_or(p.close_start, |e| e.start);
            if p.self_closing {
                Splice::replace(
                    p.start,
                    p.end,
                    format!(
                        "{}{}</{}>",
                        p.rebuild_start_tag(&[], &[], false),
                        runs_xml(&a, &rpr, new_text),
                        p.name
                    ),
                )
            } else {
                Splice::insert(at_pos, runs_xml(&a, &rpr, new_text))
            }
        } else {
            let hit: Vec<usize> = if start == end {
                let k = pieces
                    .iter()
                    .position(|x| {
                        x.0.local_name() == "r" && x.1 < start && start <= x.1 + x.2.len()
                    })
                    .or_else(|| {
                        pieces
                            .iter()
                            .position(|x| x.0.local_name() == "r" && x.1 == start)
                    })
                    .ok_or_else(|| unsupported(i, "no run at that position"))?;
                vec![k]
            } else {
                pieces
                    .iter()
                    .enumerate()
                    .filter(|(_, x)| !x.2.is_empty() && x.1 < end && x.1 + x.2.len() > start)
                    .map(|(k, _)| k)
                    .collect()
            };
            let (f, l) = (hit[0], *hit.last().expect("non-empty"));
            if let Some(x) = pieces[f..=l].iter().find(|x| !x.3) {
                return Err(unsupported(
                    i,
                    format!(
                        "the text holds {} there; edit it in the full editor",
                        x.0.name
                    ),
                ));
            }
            let first = &pieces[f];
            let last = &pieces[l];
            // New text takes the first run's formatting (a break's own, when
            // the range starts at one).
            let anchor = pieces[f..=l]
                .iter()
                .find(|x| x.0.local_name() == "r")
                .unwrap_or(first);
            let prefix: String = first.2[..start.saturating_sub(first.1).min(first.2.len())]
                .iter()
                .collect();
            let suffix: String = last.2[end.saturating_sub(last.1).min(last.2.len())..]
                .iter()
                .collect();
            let out = format!(
                "{}{}{}",
                runs_xml(&a, &rpr_of(first.0), &prefix),
                runs_xml(&a, &rpr_of(anchor.0), new_text),
                runs_xml(&a, &rpr_of(last.0), &suffix)
            );
            Splice::replace(first.0.start, last.0.end, out)
        };
        let bytes = doc.splice(vec![edit])?;
        self.set_part(&part, bytes)
    }

    pub(super) fn pptx_set_transform(
        &mut self,
        i: usize,
        slide_index: usize,
        at: usize,
        [x, y, cx, cy]: [Option<i64>; 4],
        rot: Option<i64>,
    ) -> Result<(), PatchError> {
        if [x, y, cx, cy, rot].iter().all(Option::is_none) {
            return Err(invalid(i, "the transform sets nothing"));
        }
        for v in [x, y].into_iter().flatten() {
            // A range check, not `abs()`: `i64::MIN` has no absolute value.
            if !(-MAX_COORD..=MAX_COORD).contains(&v) {
                return Err(invalid(i, "positions are at most 27273042316900 EMUs"));
            }
        }
        for v in [cx, cy].into_iter().flatten() {
            if !(0..=MAX_COORD).contains(&v) {
                return Err(invalid(i, "sizes are 0 to 27273042316900 EMUs"));
            }
        }
        if rot.is_some_and(|r| i32::try_from(r).is_err()) {
            return Err(invalid(i, "rot is out of range"));
        }
        let part = self.slide_part(i, slide_index)?;
        let doc = self.work.xml(&part)?;
        let tree = pptx::sp_tree(&doc).ok_or_else(|| unsupported(i, "slide has no shape tree"))?;
        let shape = pptx::top_shapes(tree)[at];
        require_editable(i, shape, Media::Movable)?;
        let src = &doc.src;
        let a = prefix_for(&doc.root, A_NS).unwrap_or_else(|| "a".into());
        if !matches!(shape.local_name(), "sp" | "cxnSp" | "pic") {
            return Err(unsupported(
                i,
                format!("a {} cannot be moved here", shape.local_name()),
            ));
        }
        let sp_pr = shape.child("spPr");
        let xfrm = sp_pr.and_then(|p| p.child("xfrm"));
        let qualify = |name: &str| xfrm.map_or_else(|| q(&a, name), |xf| xf.qualify(name));
        // A transform may carry only some of its pieces (a tool that set a
        // placeholder's position alone writes no extent; the rest is still
        // the layout's), or none at all (a placeholder placed wholly by its
        // layout): a missing piece is written whole, so it needs both of
        // its values.
        let mut add: Vec<(&str, String)> = Vec::new();
        let mut remove: Vec<&str> = Vec::new();
        if x.is_some() || y.is_some() {
            let own = xfrm.and_then(|xf| xf.child("off"));
            let tag = xfrm_piece(i, own, &qualify("off"), "offset", [("x", x), ("y", y)])?;
            remove.push("off");
            add.push(("off", tag));
        }
        if cx.is_some() || cy.is_some() {
            let own = xfrm.and_then(|xf| xf.child("ext"));
            let tag = xfrm_piece(i, own, &qualify("ext"), "extent", [("cx", cx), ("cy", cy)])?;
            remove.push("ext");
            add.push(("ext", tag));
        }
        // A box left half written (an offset with no extent, or the other
        // way round) is completed from what the placeholder inherits, so it
        // is whole in the file: a renderer that does not merge a partial
        // transform with the layout's (office-engine draws an offset alone
        // as 0x0) then draws it where the canvas boxes it.
        let own = |name: &str| xfrm.and_then(|xf| xf.child(name)).is_some();
        let has_off = own("off") || add.iter().any(|(n, _)| *n == "off");
        let has_ext = own("ext") || add.iter().any(|(n, _)| *n == "ext");
        if has_off != has_ext {
            // Only the missing piece is taken: a layout may give an extent
            // alone, with no master placeholder to give the offset.
            let inherited = pptx::inherited_parts(&self.work, &part, shape).unwrap_or_default();
            match (inherited.off, inherited.ext) {
                (_, Some((ext_cx, ext_cy))) if has_off => add.push((
                    "ext",
                    format!("<{} cx=\"{ext_cx}\" cy=\"{ext_cy}\"/>", qualify("ext")),
                )),
                (Some((off_x, off_y)), _) if has_ext => add.insert(
                    0,
                    (
                        "off",
                        format!("<{} x=\"{off_x}\" y=\"{off_y}\"/>", qualify("off")),
                    ),
                ),
                // A partial transform the file already had stays its own.
                _ if own("off") || own("ext") => {}
                _ => {
                    return Err(invalid(
                        i,
                        "the shape has no box to take the rest from: give x, y, cx and cy",
                    ))
                }
            }
        }
        let edit = match xfrm {
            Some(xf) => {
                let rot_s = rot.map(|r| r.to_string());
                let set: Vec<(&str, &str)> = rot_s.iter().map(|r| ("rot", r.as_str())).collect();
                Splice::replace(
                    xf.start,
                    xf.end,
                    rebuild_element(
                        xf,
                        src,
                        &set,
                        &[],
                        &["off", "ext", "chOff", "chExt"],
                        &remove,
                        add,
                    ),
                )
            }
            None => {
                // No transform of its own: one is written with what is
                // given, as an empty `a:xfrm` would be filled.
                let rot_attr = rot.map(|r| format!(" rot=\"{r}\"")).unwrap_or_default();
                let body: String = add.into_iter().map(|(_, t)| t).collect();
                let xfrm = if body.is_empty() {
                    format!("<{a}:xfrm{rot_attr}/>")
                } else {
                    format!("<{a}:xfrm{rot_attr}>{body}</{a}:xfrm>")
                };
                match sp_pr {
                    Some(sp_pr) => Splice::replace(
                        sp_pr.start,
                        sp_pr.end,
                        rebuild_element(
                            sp_pr,
                            src,
                            &[],
                            &[],
                            &SPPR_ORDER,
                            &[],
                            vec![("xfrm", xfrm)],
                        ),
                    ),
                    // No shape properties at all (a placeholder the layout
                    // places): they go in at their schema slot.
                    None => insert_sp_pr(i, shape, &xfrm)?,
                }
            }
        };
        let bytes = doc.splice(vec![edit])?;
        self.set_part(&part, bytes)
    }

    pub(super) fn pptx_set_shape_style(
        &mut self,
        i: usize,
        slide_index: usize,
        at: usize,
        style: &ShapeStyle,
    ) -> Result<(), PatchError> {
        // An empty text format sets nothing; the rest of the style may.
        let effective = ShapeStyle {
            text: style.text.clone().filter(|t| !t.is_empty()),
            ..style.clone()
        };
        if effective == ShapeStyle::default() {
            return Err(invalid(i, "the style sets nothing"));
        }
        let style = &effective;
        let fill = style
            .fill
            .as_deref()
            .map(|c| color_or_none(i, "fill", c))
            .transpose()?;
        let line = style
            .line_color
            .as_deref()
            .map(|c| color_or_none(i, "line_color", c))
            .transpose()?;
        if style
            .line_width
            .is_some_and(|w| !(0..=20_116_800).contains(&w))
        {
            return Err(invalid(i, "line_width is 0 to 20116800 EMUs"));
        }
        let part = self.slide_part(i, slide_index)?;
        let doc = self.work.xml(&part)?;
        let tree = pptx::sp_tree(&doc).ok_or_else(|| unsupported(i, "slide has no shape tree"))?;
        let shape = pptx::top_shapes(tree)[at];
        // Media and other kept objects are locked in the canvas: an agent
        // may not restyle what a person cannot.
        require_editable(i, shape, Media::Locked)?;
        let src = &doc.src;
        let a = prefix_for(&doc.root, A_NS).unwrap_or_else(|| "a".into());
        let mut edits = Vec::new();
        let outline = fill.is_some() || line.is_some() || style.line_width.is_some();
        if outline {
            if !matches!(shape.local_name(), "sp" | "cxnSp" | "pic") {
                return Err(unsupported(
                    i,
                    format!("a {} has no fill or outline of its own", shape.name),
                ));
            }
            let sp_pr = shape.child("spPr");
            let mut remove: Vec<&str> = Vec::new();
            let mut add: Vec<(&str, String)> = Vec::new();
            if let Some(f) = &fill {
                remove.extend(FILLS);
                add.push(fill_xml(&a, f.as_deref()));
            }
            if line.is_some() || style.line_width.is_some() {
                remove.push("ln");
                let w = style.line_width.map(|w| w.to_string());
                let set: Vec<(&str, &str)> = w.iter().map(|w| ("w", w.as_str())).collect();
                let (lremove, ladd): (Vec<&str>, Vec<(&str, String)>) = match &line {
                    Some(c) => (
                        vec!["noFill", "solidFill", "gradFill", "pattFill"],
                        vec![fill_xml(&a, c.as_deref())],
                    ),
                    None => (Vec::new(), Vec::new()),
                };
                let ln = match sp_pr.and_then(|p| p.child("ln")) {
                    Some(ln) => rebuild_element(ln, src, &set, &[], &LN_ORDER, &lremove, ladd),
                    None => {
                        let w_attr = w.map(|w| format!(" w=\"{w}\"")).unwrap_or_default();
                        let body: String = ladd.into_iter().map(|(_, x)| x).collect();
                        format!("<{a}:ln{w_attr}>{body}</{a}:ln>")
                    }
                };
                add.push(("ln", ln));
            }
            edits.push(match sp_pr {
                Some(sp_pr) => Splice::replace(
                    sp_pr.start,
                    sp_pr.end,
                    rebuild_element(sp_pr, src, &[], &[], &SPPR_ORDER, &remove, add),
                ),
                // No shape properties (a placeholder its layout dresses):
                // they go in at their schema slot, fill before outline.
                None => {
                    add.sort_by_key(|(n, _)| SPPR_ORDER.iter().position(|o| o == n));
                    let body: String = add.into_iter().map(|(_, x)| x).collect();
                    insert_sp_pr(i, shape, &body)?
                }
            });
        }
        // The shape-wide font joins the text format.
        let text_fmt = match (&style.text, &style.font_family) {
            (t, None) => t.clone(),
            (t, Some(f)) => {
                let mut t = t.clone().unwrap_or_default();
                t.font_family.get_or_insert_with(|| f.clone());
                Some(t)
            }
        };
        let tx = shape.child("txBody");
        if text_fmt.is_some() || style.alignment.is_some() {
            tx.ok_or_else(|| unsupported(i, format!("shape {at} has no text frame")))?;
        }
        if let (Some(tx), Some(al)) = (tx, style.alignment) {
            let v = match al {
                Alignment::Left => "l",
                Alignment::Center => "ctr",
                Alignment::Right => "r",
                Alignment::Justify => "just",
            };
            for p in tx.children_named("p") {
                edits.push(match p.child("pPr") {
                    Some(ppr) => Splice::replace(
                        ppr.start,
                        ppr.open_end,
                        ppr.rebuild_start_tag(&[("algn", v)], &[], ppr.self_closing),
                    ),
                    None if p.self_closing => Splice::replace(
                        p.start,
                        p.end,
                        format!(
                            "{}<{a}:pPr algn=\"{v}\"/></{}>",
                            p.rebuild_start_tag(&[], &[], false),
                            p.name
                        ),
                    ),
                    None => Splice::insert(p.open_end, format!("<{a}:pPr algn=\"{v}\"/>")),
                });
            }
        }
        if let Some(fmt) = &text_fmt {
            let tx = tx.ok_or_else(|| unsupported(i, format!("shape {at} has no text frame")))?;
            let (set, remove, add) = text_props(i, &a, fmt)?;
            let set_ref: Vec<(&str, &str)> = set.iter().map(|(n, v)| (*n, v.as_str())).collect();
            for p in tx.children_named("p") {
                for c in p.elements() {
                    match c.local_name() {
                        "r" | "fld" | "br" => match c.child("rPr") {
                            Some(r) => edits.push(Splice::replace(
                                r.start,
                                r.end,
                                rebuild_element(
                                    r,
                                    src,
                                    &set_ref,
                                    &[],
                                    &TEXT_RPR_ORDER,
                                    &remove,
                                    add.clone(),
                                ),
                            )),
                            None if !c.self_closing => {
                                let attrs: String =
                                    set.iter().map(|(n, v)| format!(" {n}=\"{v}\"")).collect();
                                let body: String = add.iter().map(|(_, x)| x.as_str()).collect();
                                let rpr = if body.is_empty() {
                                    format!("<{a}:rPr{attrs}/>")
                                } else {
                                    format!("<{a}:rPr{attrs}>{body}</{a}:rPr>")
                                };
                                edits.push(Splice::insert(c.open_end, rpr));
                            }
                            None => {}
                        },
                        "endParaRPr" => edits.push(Splice::replace(
                            c.start,
                            c.end,
                            rebuild_element(
                                c,
                                src,
                                &set_ref,
                                &[],
                                &TEXT_RPR_ORDER,
                                &remove,
                                add.clone(),
                            ),
                        )),
                        _ => {}
                    }
                }
            }
        }
        if edits.is_empty() {
            return Ok(());
        }
        let bytes = doc.splice(edits)?;
        self.set_part(&part, bytes)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn pptx_add_text_box(
        &mut self,
        i: usize,
        slide_index: usize,
        slide_id: Option<u32>,
        [x, y, cx, cy]: [i64; 4],
        text: &str,
        name: Option<&str>,
        rtl: Option<bool>,
        expected_hash: Option<&str>,
    ) -> Result<(), PatchError> {
        check_text(i, "text", &text.replace('\u{b}', "\n"), 1_000_000)?;
        if !(-MAX_COORD..=MAX_COORD).contains(&x)
            || !(-MAX_COORD..=MAX_COORD).contains(&y)
            || !(0..=MAX_COORD).contains(&cx)
            || !(0..=MAX_COORD).contains(&cy)
        {
            return Err(invalid(i, "the box is off the coordinate range"));
        }
        if let Some(n) = name {
            check_text(i, "name", n, 255)?;
        }
        let rtl = rtl.unwrap_or_else(|| util::is_rtl_text(text));
        self.insert_new_shape(i, slide_index, slide_id, expected_hash, |p, a, decl, id| {
            let name = name.map_or_else(
                || format!("TextBox {}", id.saturating_sub(1)),
                str::to_string,
            );
            let ppr = if rtl {
                format!("<{a}:pPr algn=\"r\" rtl=\"1\"/>")
            } else {
                String::new()
            };
            let mut paras = String::new();
            for line in text.split('\n') {
                paras.push_str(&format!("<{a}:p>{ppr}{}</{a}:p>", runs_xml(a, "", line)));
            }
            format!(
                "<{p}:sp{decl}><{p}:nvSpPr><{p}:cNvPr id=\"{id}\" name=\"{}\"/><{p}:cNvSpPr txBox=\"1\"/><{p}:nvPr/></{p}:nvSpPr><{p}:spPr><{a}:xfrm><{a}:off x=\"{x}\" y=\"{y}\"/><{a}:ext cx=\"{cx}\" cy=\"{cy}\"/></{a}:xfrm><{a}:prstGeom prst=\"rect\"><{a}:avLst/></{a}:prstGeom><{a}:noFill/></{p}:spPr><{p}:txBody><{a}:bodyPr wrap=\"square\" rtlCol=\"{}\"><{a}:spAutoFit/></{a}:bodyPr><{a}:lstStyle/>{paras}</{p}:txBody></{p}:sp>",
                escape_attr(&name),
                if rtl { "1" } else { "0" }
            )
        })
    }

    /// Add a shape at the top of a slide's stack: `build` writes it from
    /// the slide's `p` and `a` prefixes, the `xmlns:a` declaration it needs
    /// (when the slide declares none) and a free shape id.
    pub(super) fn insert_new_shape(
        &mut self,
        i: usize,
        slide_index: usize,
        slide_id: Option<u32>,
        expected_hash: Option<&str>,
        build: impl FnOnce(&str, &str, &str, u32) -> String,
    ) -> Result<(), PatchError> {
        let entry = self.slide_entry(i, slide_index, slide_id)?;
        check_hash(
            i,
            expected_hash,
            &self
                .work
                .part(&entry.part)
                .map(sha256_hex)
                .unwrap_or_default(),
        )?;
        let doc = self.work.xml(&entry.part)?;
        let tree = pptx::sp_tree(&doc).ok_or_else(|| unsupported(i, "slide has no shape tree"))?;
        let count = pptx::top_shapes(tree).len();
        let p = tree.prefix().unwrap_or("p").to_string();
        let (a, decl) = match prefix_for(&doc.root, A_NS) {
            Some(a) => (a, String::new()),
            None => ("a".to_string(), format!(" xmlns:a=\"{A_NS}\"")),
        };
        let id = doc
            .root
            .descendants()
            .into_iter()
            .filter(|e| e.local_name() == "cNvPr")
            .filter_map(|e| e.attr("id").and_then(|v| v.parse::<u32>().ok()))
            .max()
            .unwrap_or(1)
            .checked_add(1)
            .ok_or_else(|| unsupported(i, "the slide has no free shape id"))?;
        if tree.self_closing {
            return Err(unsupported(i, "the shape tree is empty"));
        }
        let xml = build(&p, &a, &decl, id);
        let at = tree.child("extLst").map_or(tree.close_start, |e| e.start);
        let bytes = doc.splice(vec![Splice::insert(at, xml)])?;
        self.set_part(&entry.part, bytes)?;
        if let Some(m) = self.shape_map_mut(slide_index, count) {
            m.push(None);
        }
        Ok(())
    }

    pub(super) fn pptx_delete_shape(
        &mut self,
        i: usize,
        slide_index: usize,
        at: usize,
    ) -> Result<(), PatchError> {
        let part = self.slide_part(i, slide_index)?;
        let doc = self.work.xml(&part)?;
        let tree = pptx::sp_tree(&doc).ok_or_else(|| unsupported(i, "slide has no shape tree"))?;
        let shapes = pptx::top_shapes(tree);
        let count = shapes.len();
        let shape = shapes[at];
        require_editable(i, shape, Media::Locked)?;
        // Animations (wherever their timing sits, inside alternate content
        // too) and connectors name shapes by id: a dangling one makes
        // PowerPoint repair the file.
        let ids: BTreeSet<String> = std::iter::once(shape)
            .chain(shape.descendants())
            .filter(|e| e.local_name() == "cNvPr")
            .filter_map(|e| e.attr("id").map(str::to_string))
            .collect();
        let all = doc.root.descendants();
        let outside = all
            .iter()
            .filter(|e| e.start < shape.start || e.start >= shape.end);
        for e in outside {
            if e.attr("spid").is_some_and(|v| ids.contains(v)) {
                return Err(unsupported(
                    i,
                    "the shape is animated; delete it in the full editor",
                ));
            }
            if matches!(e.local_name(), "stCxn" | "endCxn")
                && e.attr("id").is_some_and(|v| ids.contains(v))
            {
                return Err(unsupported(
                    i,
                    "a connector is attached to the shape; delete it in the full editor",
                ));
            }
        }
        let bytes = doc.splice(vec![Splice::replace(shape.start, shape.end, "")])?;
        self.set_part(&part, bytes)?;
        if let Some(m) = self.shape_map_mut(slide_index, count) {
            if at < m.len() {
                m.remove(at);
            }
        }
        Ok(())
    }

    pub(super) fn pptx_duplicate_slide(
        &mut self,
        i: usize,
        slide_index: usize,
        slide_id: Option<u32>,
        position: Option<usize>,
        expected_hash: Option<&str>,
    ) -> Result<(), PatchError> {
        // The deck must be whole, and the map counts the slides as they are
        // before this edit.
        self.check_deck(i)?;
        let entry = self.slide_entry(i, slide_index, slide_id)?;
        let bytes = self
            .work
            .part(&entry.part)
            .ok_or_else(|| unsupported(i, "the slide part is missing"))?
            .to_vec();
        check_hash(i, expected_hash, &sha256_hex(&bytes))?;
        let deck = pptx::load_deck(&self.work)?;
        let count = deck.slides.len();
        let position = position.unwrap_or(slide_index + 1);
        if position > count {
            return Err(invalid(
                i,
                format!("position {position} is past the {count} slides"),
            ));
        }
        let main = deck.main.clone();
        let pres_rels = self.work.rels_for(&main)?;
        let slide_rel_type = pres_rels
            .iter()
            .find(|r| r.id == entry.rel_id)
            .map(|r| r.rel_type.clone())
            .ok_or_else(|| unsupported(i, "the slide's relationship is missing"))?;

        // Every relationship must be one a copy can share or clone.
        let rels = self.work.rels_for(&entry.part)?;
        let mut notes: Option<String> = None;
        for r in &rels {
            let t = r.rel_type.rsplit('/').next().unwrap_or_default();
            if r.external || SHAREABLE.contains(&t) {
                continue;
            }
            if t == "notesSlide" {
                notes = Some(r.target.clone());
                continue;
            }
            return Err(unsupported(
                i,
                format!("the slide holds a {t} part, which cannot be copied safely; duplicate it in the full editor"),
            ));
        }
        // The copy sits beside its original (its rels are re-pointed from
        // there in any case).
        let stem = |part: &str, name: &str| match part.rsplit_once('/') {
            Some((dir, _)) => format!("{dir}/{name}"),
            None => name.to_string(),
        };
        let new_part = self.fresh_part_name(&stem(&entry.part, "slide"), ".xml");

        // The copy's own notes page, pointing back at the copy.
        let mut new_notes = None;
        if let Some(n) = &notes {
            for r in self.work.rels_for(n)? {
                let t = r.rel_type.rsplit('/').next().unwrap_or_default();
                if !(r.external || matches!(t, "notesMaster" | "slide" | "image" | "hyperlink")) {
                    return Err(unsupported(
                        i,
                        format!("the slide's notes hold a {t} part, which cannot be copied safely"),
                    ));
                }
            }
            let nn = self.fresh_part_name(&stem(n, "notesSlide"), ".xml");
            let nbytes = self
                .work
                .part(n)
                .ok_or_else(|| unsupported(i, "the notes part is missing"))?
                .to_vec();
            let nbytes = fresh_creation_ids(&nn, &nbytes, &self.work.limits)?;
            let nrels = retarget_rels(
                &self.work.xml(&rels_part_name(n))?,
                n,
                &nn,
                Some((&entry.part, &new_part)),
            )?;
            self.add_part(&nn, nbytes)?;
            self.add_part(&rels_part_name(&nn), nrels)?;
            let ct = self.work.content_type_of(n).unwrap_or_else(|| {
                "application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml".into()
            });
            self.add_override(&nn, &ct)?;
            new_notes = Some((n.clone(), nn));
        }

        // The copy and its relationships.
        let copy = fresh_creation_ids(&new_part, &bytes, &self.work.limits)?;
        self.add_part(&new_part, copy)?;
        if let Some(rdoc) = self.work.xml_opt(&rels_part_name(&entry.part))? {
            let swap = new_notes
                .as_ref()
                .map(|(old_n, new_n)| (old_n.as_str(), new_n.as_str()));
            let rels_bytes = retarget_rels(&rdoc, &entry.part, &new_part, swap)?;
            self.add_part(&rels_part_name(&new_part), rels_bytes)?;
        }
        let ct = self.work.content_type_of(&entry.part).unwrap_or_else(|| {
            "application/vnd.openxmlformats-officedocument.presentationml.slide+xml".into()
        });
        self.add_override(&new_part, &ct)?;

        // presentation.xml: the new slide in the list (and its section).
        let rid = self.add_relationship(&main, &slide_rel_type, &new_part)?;
        let pres = self.work.xml(&main)?;
        let list = pres
            .root
            .child("sldIdLst")
            .ok_or_else(|| unsupported(i, "the deck has no slide list"))?;
        let items: Vec<&Element> = list.children_named("sldId").collect();
        let new_id = items
            .iter()
            .filter_map(|s| s.attr("id").and_then(|v| v.parse::<u32>().ok()))
            .max()
            .unwrap_or(255)
            .max(255)
            // Never wraps: past the last valid id it is refused below.
            .saturating_add(1);
        if new_id >= 2_147_483_648 {
            return Err(unsupported(i, "the deck has no free slide id"));
        }
        let id_attr = items
            .first()
            .and_then(|s| {
                s.attrs
                    .iter()
                    .find(|a| a.name.ends_with(":id") && !a.name.starts_with("xmlns"))
            })
            .map_or_else(|| "r:id".to_string(), |a| a.name.clone());
        let el = format!(
            "<{} id=\"{new_id}\" {id_attr}=\"{rid}\"/>",
            list.qualify("sldId")
        );
        let mut pedits = vec![match items.get(position) {
            Some(s) => Splice::insert(s.start, el),
            None if list.self_closing => Splice::replace(
                list.start,
                list.end,
                format!(
                    "{}{el}</{}>",
                    list.rebuild_start_tag(&[], &[], false),
                    list.name
                ),
            ),
            None => Splice::insert(list.close_start, el),
        }];
        let source_id = entry.slide_id.to_string();
        let sections = sections(&pres);
        if !sections.is_empty() {
            if position != slide_index + 1 {
                return Err(unsupported(
                    i,
                    "the deck has sections: a copy goes right after its slide",
                ));
            }
            let src_el = sections
                .iter()
                .flat_map(|s| s.iter())
                .find(|e| e.attr("id") == Some(source_id.as_str()))
                .ok_or_else(|| unsupported(i, "the slide is in no section"))?;
            pedits.push(Splice::insert(
                src_el.end,
                format!("<{} id=\"{new_id}\"/>", src_el.name),
            ));
        }
        let pbytes = pres.splice(pedits)?;
        self.set_part(&main, pbytes)?;
        let map = self.slide_map_mut()?;
        if position > map.len() {
            return Err(PatchError::Write(
                "the slide map no longer matches the deck".into(),
            ));
        }
        map.insert(position, None);
        Ok(())
    }

    pub(super) fn pptx_add_slide(
        &mut self,
        i: usize,
        position: Option<usize>,
        expected_hash: Option<&str>,
    ) -> Result<(), PatchError> {
        // The deck must be whole, and the map counts the slides as they are
        // before this edit.
        self.check_deck(i)?;
        let deck = pptx::load_deck(&self.work)?;
        let main = deck.main.clone();
        check_hash(
            i,
            expected_hash,
            &self.work.part(&main).map(sha256_hex).unwrap_or_default(),
        )?;
        let count = deck.slides.len();
        let position = position.unwrap_or(count);
        if position > count {
            return Err(invalid(
                i,
                format!("position {position} is past the {count} slides"),
            ));
        }
        // The slide it follows (the first one when it goes first): its
        // master is searched first, and its layout is the fallback.
        let reference = deck.slides.get(position.saturating_sub(1)).cloned();
        let (layout, layout_rel_type) =
            self.new_slide_layout(i, &main, reference.as_ref().map(|s| s.part.as_str()))?;

        // presentation.xml is planned whole before anything is written: a
        // deck with sections needs a slide to anchor the new one to.
        let secs = sections(&deck.doc);
        let section_anchor = if secs.is_empty() {
            None
        } else {
            let (anchor, after) = match position.checked_sub(1) {
                Some(k) => (deck.slides.get(k), true),
                None => (deck.slides.first(), false),
            };
            let anchor = anchor.ok_or_else(|| {
                unsupported(
                    i,
                    "the deck has sections but no slide to place a new one by",
                )
            })?;
            let id = anchor.slide_id.to_string();
            if !secs
                .iter()
                .flat_map(|s| s.iter())
                .any(|e| e.attr("id") == Some(id.as_str()))
            {
                return Err(unsupported(
                    i,
                    format!("slide {} is in no section", anchor.slide_id),
                ));
            }
            Some((id, after))
        };
        let pres_rels = self.work.rels_for(&main)?;
        let slide_rel_type = deck
            .slides
            .first()
            .and_then(|s| pres_rels.iter().find(|r| r.id == s.rel_id))
            .map_or_else(|| format!("{REL_NS}/slide"), |r| r.rel_type.clone());
        let slide_ct = deck
            .slides
            .first()
            .and_then(|s| self.work.content_type_of(&s.part))
            .filter(|ct| ct.ends_with(".slide+xml"))
            .unwrap_or_else(|| {
                "application/vnd.openxmlformats-officedocument.presentationml.slide+xml".into()
            });

        // The slide, beside the one it follows, on its layout.
        let stem = match &reference {
            Some(r) => match r.part.rsplit_once('/') {
                Some((dir, _)) => format!("{dir}/slide"),
                None => "slide".to_string(),
            },
            None => match main.rsplit_once('/') {
                Some((dir, _)) => format!("{dir}/slides/slide"),
                None => "slides/slide".to_string(),
            },
        };
        let new_part = self.fresh_part_name(&stem, ".xml");
        let xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<p:sld xmlns:a=\"{A_NS}\" xmlns:r=\"{REL_NS}\" xmlns:p=\"{P_NS}\"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"
        );
        self.add_part(&new_part, xml.into_bytes())?;
        self.add_relationship(&new_part, &layout_rel_type, &layout)?;
        self.add_override(&new_part, &slide_ct)?;

        // presentation.xml: the new slide in the list (and its section).
        let rid = self.add_relationship(&main, &slide_rel_type, &new_part)?;
        let pres = self.work.xml(&main)?;
        let list = pres.root.child("sldIdLst");
        let items: Vec<&Element> = list
            .map(|l| l.children_named("sldId").collect())
            .unwrap_or_default();
        let new_id = items
            .iter()
            .filter_map(|s| s.attr("id").and_then(|v| v.parse::<u32>().ok()))
            .max()
            .unwrap_or(255)
            .max(255)
            // Never wraps: past the last valid id it is refused below.
            .saturating_add(1);
        if new_id >= 2_147_483_648 {
            return Err(unsupported(i, "the deck has no free slide id"));
        }
        // The relationship id attribute: as the list writes it, else under
        // the prefix the part binds to relationships, else declared here.
        let id_attr = items
            .iter()
            .flat_map(|s| s.attrs.iter())
            .find(|a| a.name.ends_with(":id") && !a.name.starts_with("xmlns"))
            .map(|a| a.name.clone())
            .or_else(|| {
                pres.root
                    .attrs
                    .iter()
                    .find(|a| a.name.starts_with("xmlns:") && a.value() == REL_NS)
                    .map(|a| format!("{}:id", &a.name["xmlns:".len()..]))
            });
        let rid_attr = match id_attr {
            Some(name) => format!("{name}=\"{rid}\""),
            None => format!("xmlns:r=\"{REL_NS}\" r:id=\"{rid}\""),
        };
        let el = format!(
            "<{} id=\"{new_id}\" {rid_attr}/>",
            pres.root.qualify("sldId")
        );
        let mut pedits = vec![match (list, items.get(position)) {
            (Some(_), Some(s)) => Splice::insert(s.start, el),
            (Some(l), None) if l.self_closing => Splice::replace(
                l.start,
                l.end,
                format!("{}{el}</{}>", l.rebuild_start_tag(&[], &[], false), l.name),
            ),
            (Some(l), None) => Splice::insert(l.close_start, el),
            (None, _) => {
                // No list yet: it goes after the master lists, where the
                // schema has it.
                if pres.root.self_closing {
                    return Err(unsupported(i, "the presentation part is empty"));
                }
                let at = pres
                    .root
                    .elements()
                    .filter(|e| {
                        matches!(
                            e.local_name(),
                            "sldMasterIdLst" | "notesMasterIdLst" | "handoutMasterIdLst"
                        )
                    })
                    .map(|e| e.end)
                    .last()
                    .unwrap_or(pres.root.open_end);
                let name = pres.root.qualify("sldIdLst");
                Splice::insert(at, format!("<{name}>{el}</{name}>"))
            }
        }];
        if let Some((anchor_id, after)) = section_anchor {
            let anchor = sections(&pres)
                .into_iter()
                .flatten()
                .find(|e| e.attr("id") == Some(anchor_id.as_str()))
                .ok_or_else(|| unsupported(i, "the slide is in no section"))?;
            let entry = format!("<{} id=\"{new_id}\"/>", anchor.name);
            pedits.push(if after {
                Splice::insert(anchor.end, entry)
            } else {
                Splice::insert(anchor.start, entry)
            });
        }
        let pbytes = pres.splice(pedits)?;
        self.set_part(&main, pbytes)?;
        let map = self.slide_map_mut()?;
        if position > map.len() {
            return Err(PatchError::Write(
                "the slide map no longer matches the deck".into(),
            ));
        }
        map.insert(position, None);
        Ok(())
    }

    /// The layout a new slide takes, and the relationship type to it: a
    /// blank layout (`type="blank"`), the master of `reference` searched
    /// first; else `reference`'s own layout; else the first layout of any
    /// master. Only parts that read as a slide layout count.
    fn new_slide_layout(
        &self,
        i: usize,
        main: &str,
        reference: Option<&str>,
    ) -> Result<(String, String), PatchError> {
        let is_layout = |part: &str| -> Option<bool> {
            let doc = self.work.xml_opt(part).ok().flatten()?;
            (doc.root.local_name() == "sldLayout").then_some(doc.root.attr("type") == Some("blank"))
        };
        let related = |part: &str, kind: &str| -> Vec<(String, String, String)> {
            self.work
                .rels_for(part)
                .unwrap_or_default()
                .into_iter()
                .filter(|r| !r.external && r.rel_type.ends_with(kind))
                .filter_map(|r| {
                    let name = self.work.canonical_name(&r.target)?;
                    Some((r.id, name, r.rel_type))
                })
                .collect()
        };
        // A part's related parts of a kind, in the order its own id list
        // (`list`/`item`) gives, then any it lists nowhere.
        let ordered = |part: &str, kind: &str, list: &str, item: &str| {
            let rels = related(part, kind);
            let listed: Vec<String> = self
                .work
                .xml_opt(part)
                .ok()
                .flatten()
                .and_then(|d| {
                    d.root.child(list).map(|l| {
                        l.children_named(item)
                            .filter_map(|e| e.attr_prefixed("id").map(str::to_string))
                            .collect()
                    })
                })
                .unwrap_or_default();
            let mut out: Vec<(String, String)> = Vec::new();
            let mut push = |name: &str, ty: &str| {
                if !out.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
                    out.push((name.to_string(), ty.to_string()));
                }
            };
            for id in &listed {
                if let Some((_, name, ty)) = rels.iter().find(|(rid, _, _)| rid == id) {
                    push(name, ty);
                }
            }
            for (_, name, ty) in &rels {
                push(name, ty);
            }
            out
        };
        let reference_layout = reference
            .and_then(|r| related(r, "/slideLayout").into_iter().next())
            .filter(|(_, name, _)| is_layout(name).is_some());
        let mut masters: Vec<String> = Vec::new();
        if let Some((_, layout, _)) = &reference_layout {
            if let Some((_, m, _)) = related(layout, "/slideMaster").into_iter().next() {
                masters.push(m);
            }
        }
        for (m, _) in ordered(main, "/slideMaster", "sldMasterIdLst", "sldMasterId") {
            if !masters.iter().any(|x| x.eq_ignore_ascii_case(&m)) {
                masters.push(m);
            }
        }
        let layouts: Vec<(String, String, bool)> = masters
            .iter()
            .flat_map(|m| ordered(m, "/slideLayout", "sldLayoutIdLst", "sldLayoutId"))
            .filter_map(|(name, ty)| is_layout(&name).map(|blank| (name, ty, blank)))
            .collect();
        if let Some((name, ty, _)) = layouts.iter().find(|l| l.2) {
            return Ok((name.clone(), ty.clone()));
        }
        if let Some((_, name, ty)) = reference_layout {
            return Ok((name, ty));
        }
        layouts
            .into_iter()
            .next()
            .map(|(name, ty, _)| (name, ty))
            .ok_or_else(|| unsupported(i, "the deck has no slide layout"))
    }

    pub(super) fn pptx_delete_slide(
        &mut self,
        i: usize,
        slide_index: usize,
        slide_id: Option<u32>,
        expected_hash: Option<&str>,
    ) -> Result<(), PatchError> {
        // The deck must be whole, and the map counts the slides as they are
        // before this edit.
        self.check_deck(i)?;
        let entry = self.slide_entry(i, slide_index, slide_id)?;
        check_hash(
            i,
            expected_hash,
            &self
                .work
                .part(&entry.part)
                .map(sha256_hex)
                .unwrap_or_default(),
        )?;
        let deck = pptx::load_deck(&self.work)?;
        let main = deck.main.clone();
        let notes = pptx::notes_part(&self.work, &entry.part)?;
        // Nothing else may point at the slide (links from other slides,
        // custom shows).
        let own: BTreeSet<String> = [rels_part_name(&main), rels_part_name(&entry.part)]
            .into_iter()
            .chain(notes.iter().map(|n| rels_part_name(n)))
            .map(|n| n.to_ascii_lowercase())
            .collect();
        let names: Vec<String> = self.work.part_names().map(str::to_string).collect();
        for name in names {
            let lower = name.to_ascii_lowercase();
            if !lower.ends_with(".rels") || own.contains(&lower) {
                continue;
            }
            let source = crate::package::source_of_rels(&name);
            for r in self.work.rels_for(&source)? {
                if !r.external && r.target.eq_ignore_ascii_case(&entry.part) {
                    return Err(unsupported(
                        i,
                        format!("{source} links to the slide; delete it in the full editor"),
                    ));
                }
            }
        }
        let pres = self.work.xml(&main)?;
        if pres.root.child("custShowLst").is_some_and(|c| {
            c.descendants()
                .into_iter()
                .any(|e| e.attr_prefixed("id") == Some(entry.rel_id.as_str()))
        }) {
            return Err(unsupported(i, "the slide is in a custom show"));
        }
        let list = pres
            .root
            .child("sldIdLst")
            .ok_or_else(|| unsupported(i, "the deck has no slide list"))?;
        let mut pedits = Vec::new();
        for s in list.children_named("sldId") {
            if s.attr_prefixed("id") == Some(entry.rel_id.as_str()) {
                pedits.push(Splice::replace(s.start, s.end, ""));
            }
        }
        let id = entry.slide_id.to_string();
        for section in sections(&pres) {
            for e in section {
                if e.attr("id") == Some(id.as_str()) {
                    pedits.push(Splice::replace(e.start, e.end, ""));
                }
            }
        }
        let pbytes = pres.splice(pedits)?;
        self.set_part(&main, pbytes)?;
        self.remove_relationships_to(&main, &entry.part)?;
        for part in std::iter::once(entry.part.clone()).chain(notes) {
            self.remove_override(&part)?;
            let rels = rels_part_name(&part);
            if self.work.canonical_name(&rels).is_some() {
                self.remove_part(&rels);
            }
            self.remove_part(&part);
        }
        let map = self.slide_map_mut()?;
        if slide_index < map.len() {
            map.remove(slide_index);
        }
        Ok(())
    }

    pub(super) fn pptx_reorder_slides(
        &mut self,
        i: usize,
        order: &[u32],
        expected_hash: Option<&str>,
    ) -> Result<(), PatchError> {
        // The deck must be whole, and the map counts the slides as they are
        // before this edit.
        self.check_deck(i)?;
        let deck = pptx::load_deck(&self.work)?;
        let main = deck.main.clone();
        check_hash(
            i,
            expected_hash,
            &self.work.part(&main).map(sha256_hex).unwrap_or_default(),
        )?;
        let current: Vec<u32> = deck.slides.iter().map(|s| s.slide_id).collect();
        let mut a = current.clone();
        let mut b = order.to_vec();
        a.sort_unstable();
        b.sort_unstable();
        if a != b {
            return Err(precondition(
                i,
                "the order must name every slide id exactly once",
            ));
        }
        if current == order {
            return Ok(());
        }
        let pres = &deck.doc;
        let list = pres
            .root
            .child("sldIdLst")
            .ok_or_else(|| unsupported(i, "the deck has no slide list"))?;
        let items: Vec<&Element> = list.children_named("sldId").collect();
        if items.len() != current.len() {
            return Err(unsupported(
                i,
                "the slide list names slides the package lacks",
            ));
        }
        let by_id = |id: u32| {
            items
                .iter()
                .find(|s| s.attr("id").and_then(|v| v.parse::<u32>().ok()) == Some(id))
                .map(|s| s.outer(&pres.src).to_string())
        };
        let body: String = order.iter().filter_map(|id| by_id(*id)).collect();
        let mut edits = vec![Splice::replace(list.open_end, list.close_start, body)];
        let secs = sections(pres);
        if !secs.is_empty() {
            let mut k = 0;
            for sec in &secs {
                let want: BTreeSet<&str> = sec.iter().filter_map(|e| e.attr("id")).collect();
                let chunk = order.get(k..k + sec.len()).ok_or_else(|| {
                    unsupported(
                        i,
                        "the deck has sections: slides can only move within theirs",
                    )
                })?;
                let got: BTreeSet<String> = chunk.iter().map(u32::to_string).collect();
                if got.iter().map(String::as_str).collect::<BTreeSet<_>>() != want {
                    return Err(unsupported(
                        i,
                        "the deck has sections: slides can only move within theirs",
                    ));
                }
                if let (Some(first), Some(last)) = (sec.first(), sec.last()) {
                    let name = &first.name;
                    let items: String = chunk
                        .iter()
                        .map(|id| format!("<{name} id=\"{id}\"/>"))
                        .collect();
                    edits.push(Splice::replace(first.start, last.end, items));
                }
                k += sec.len();
            }
        }
        let bytes = pres.splice(edits)?;
        self.set_part(&main, bytes)?;
        let map = self.slide_map_mut()?;
        let old = map.clone();
        *map = order
            .iter()
            .map(|id| {
                current
                    .iter()
                    .position(|c| c == id)
                    .and_then(|k| old.get(k).copied().flatten())
            })
            .collect();
        Ok(())
    }
}

/// Shape properties written into a shape that has none (`p:sp`, `p:cxnSp`
/// or `p:pic`), at their schema slot: after the non-visual properties, and
/// after a picture's fill when it has one.
fn insert_sp_pr(i: usize, shape: &Element, body: &str) -> Result<Splice, PatchError> {
    let after: &[&str] = match shape.local_name() {
        "sp" => &["nvSpPr"],
        "cxnSp" => &["nvCxnSpPr"],
        "pic" => &["nvPicPr", "blipFill"],
        other => return Err(unsupported(i, format!("a {other} has no shape properties"))),
    };
    let at = shape
        .elements()
        .filter(|c| after.contains(&c.local_name()))
        .last()
        .map(|c| c.end)
        .ok_or_else(|| unsupported(i, "the shape has no non-visual properties"))?;
    let tag = shape.qualify("spPr");
    Ok(Splice::insert(
        at,
        if body.is_empty() {
            format!("<{tag}/>")
        } else {
            format!("<{tag}>{body}</{tag}>")
        },
    ))
}

/// One `a:off` or `a:ext` of a transform being set: the shape's own with the
/// given values changed, or, when it has none, written whole from both.
fn xfrm_piece(
    i: usize,
    own: Option<&Element>,
    qualified: &str,
    what: &str,
    [(n1, v1), (n2, v2)]: [(&str, Option<i64>); 2],
) -> Result<String, PatchError> {
    if let Some(e) = own {
        let (s1, s2) = (v1.map(|v| v.to_string()), v2.map(|v| v.to_string()));
        let set: Vec<(&str, &str)> = [(n1, &s1), (n2, &s2)]
            .into_iter()
            .filter_map(|(n, v)| v.as_deref().map(|v| (n, v)))
            .collect();
        return Ok(e.rebuild_start_tag(&set, &[], true));
    }
    match (v1, v2) {
        (Some(a), Some(b)) => Ok(format!("<{qualified} {n1}=\"{a}\" {n2}=\"{b}\"/>")),
        _ => Err(invalid(
            i,
            format!("the transform has no {what} of its own: give {n1} and {n2}"),
        )),
    }
}

/// What an operation may do to a media picture the canvas keeps as it is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Media {
    Movable,
    Locked,
}

/// Refuse a shape the capability map does not call editable: groups,
/// charts, tables, SmartArt, embedded objects, ink and alternate content
/// keep parts and relationships these operations would orphan or garble.
/// Media pictures may be moved (`Media::Movable`) but are neither deleted
/// nor restyled (`Media::Locked`): the canvas locks them.
pub(super) fn require_editable(i: usize, shape: &Element, media: Media) -> Result<(), PatchError> {
    let (feature, level, reason) = crate::capabilities::classify_shape(shape);
    let movable_media = media == Media::Movable && feature == "media";
    if level != crate::CapabilityLevel::Editable && !movable_media {
        return Err(unsupported(
            i,
            format!(
                "{} ({feature})",
                reason.unwrap_or("this object is kept as it is")
            ),
        ));
    }
    Ok(())
}

/// The deck's sections (`p14:sectionLst`): each section's `sldId` elements.
fn sections(pres: &Document) -> Vec<Vec<&Element>> {
    pres.root
        .descendants()
        .into_iter()
        .filter(|e| e.local_name() == "section")
        .map(|s| {
            s.child("sldIdLst")
                .map(|l| l.children_named("sldId").collect())
                .unwrap_or_default()
        })
        .collect()
}

/// A rels part of `source` copied for `new_source`: every internal target
/// is re-pointed relative to `new_source` (the copy may live in another
/// folder), and the one to `swap.0` points at `swap.1` instead.
fn retarget_rels(
    rels: &Document,
    source: &str,
    new_source: &str,
    swap: Option<(&str, &str)>,
) -> Result<Vec<u8>, PatchError> {
    let mut edits = Vec::new();
    for r in rels.root.children_named("Relationship") {
        if matches!(r.attr("TargetMode"), Some("External")) {
            continue;
        }
        let Some(t) = r.attr("Target") else { continue };
        let mut target = resolve_target(source, t);
        if let Some((old, new)) = swap {
            if target.eq_ignore_ascii_case(old) {
                target = new.to_string();
            }
        }
        // Still the same part from the new source: keep the target as
        // written (its percent-encoding and fragment included).
        if resolve_target(new_source, t) == target {
            continue;
        }
        let mut rel = crate::package::relative_target(new_source, &target);
        if let Some((_, fragment)) = t.split_once('#') {
            rel = format!("{rel}#{fragment}");
        }
        if rel != t {
            edits.push(Splice::replace(
                r.start,
                r.open_end,
                r.rebuild_start_tag(&[("Target", &rel)], &[], r.self_closing),
            ));
        }
    }
    Ok(rels.splice(edits)?)
}

/// A copy of a slide or notes part with fresh `p14:creationId`s: two parts
/// may not share one.
fn fresh_creation_ids(
    new_part: &str,
    bytes: &[u8],
    limits: &crate::PackageLimits,
) -> Result<Vec<u8>, PatchError> {
    let doc = crate::xml::parse(new_part, bytes, limits.bounds())?;
    let mut edits = Vec::new();
    for e in doc.root.descendants() {
        if e.local_name() != "creationId" {
            continue;
        }
        let Some(v) = e.attr("val") else { continue };
        let h = sha256_str(&format!("{new_part}:{v}"));
        let mut n = u32::from_str_radix(&h[..8], 16).unwrap_or(1).max(1);
        if n.to_string() == v {
            n = n.wrapping_add(1).max(1);
        }
        edits.push(Splice::replace(
            e.start,
            e.open_end,
            e.rebuild_start_tag(&[("val", &n.to_string())], &[], e.self_closing),
        ));
    }
    if edits.is_empty() {
        return Ok(bytes.to_vec());
    }
    Ok(doc.splice(edits)?)
}

pub(super) fn color_or_none(i: usize, what: &str, c: &str) -> Result<Option<String>, PatchError> {
    if c.eq_ignore_ascii_case("none") {
        Ok(None)
    } else {
        util::color(i, what, c).map(Some)
    }
}

pub(super) fn fill_xml(a: &str, c: Option<&str>) -> (&'static str, String) {
    match c {
        None => ("noFill", format!("<{a}:noFill/>")),
        Some(c) => (
            "solidFill",
            format!("<{a}:solidFill><{a}:srgbClr val=\"{c}\"/></{a}:solidFill>"),
        ),
    }
}

/// DrawingML text properties: attributes to set, children to remove and
/// add.
#[allow(clippy::type_complexity)]
fn text_props(
    i: usize,
    a: &str,
    fmt: &RunFormat,
) -> Result<
    (
        Vec<(&'static str, String)>,
        Vec<&'static str>,
        Vec<(&'static str, String)>,
    ),
    PatchError,
> {
    let mut set = Vec::new();
    let mut remove = Vec::new();
    let mut add = Vec::new();
    let flag = |v: bool| if v { "1" } else { "0" }.to_string();
    if let Some(v) = fmt.bold {
        set.push(("b", flag(v)));
    }
    if let Some(v) = fmt.italic {
        set.push(("i", flag(v)));
    }
    if let Some(v) = fmt.underline {
        set.push(("u", if v { "sng" } else { "none" }.to_string()));
    }
    if let Some(v) = fmt.strike {
        set.push((
            "strike",
            if v { "sngStrike" } else { "noStrike" }.to_string(),
        ));
    }
    if let Some(pt) = fmt.size_pt {
        let sz = (pt * 100.0).round();
        if !pt.is_finite() || !(100.0..=400_000.0).contains(&sz) {
            return Err(invalid(i, "size_pt must be between 1 and 4000"));
        }
        set.push(("sz", (sz as u32).to_string()));
    }
    if let Some(c) = &fmt.color {
        let c = util::color(i, "color", c)?;
        remove.extend(FILLS);
        add.push(fill_xml(a, Some(&c)));
    }
    // Pushed in schema order: a run without properties gets them as listed.
    if let Some(h) = &fmt.highlight_color {
        remove.push("highlight");
        let rgb = match highlight(i, h)? {
            Highlight::None => None,
            Highlight::Rgb(c) => Some(c),
            Highlight::Named(n) => Some(highlight_rgb(n).to_string()),
        };
        if let Some(c) = rgb {
            add.push((
                "highlight",
                format!("<{a}:highlight><{a}:srgbClr val=\"{c}\"/></{a}:highlight>"),
            ));
        }
    }
    if let Some(name) = &fmt.font_family {
        let name = font_name(i, name)?;
        remove.push("latin");
        add.push(("latin", format!("<{a}:latin typeface=\"{name}\"/>")));
    }
    Ok((set, remove, add))
}

/// DrawingML runs for text, `\u{b}` breaking lines, each with `rpr`.
pub(super) fn runs_xml(a: &str, rpr: &str, text: &str) -> String {
    let mut out = String::new();
    for (k, seg) in text.split('\u{b}').enumerate() {
        if k > 0 {
            if rpr.is_empty() {
                out.push_str(&format!("<{a}:br/>"));
            } else {
                out.push_str(&format!("<{a}:br>{rpr}</{a}:br>"));
            }
        }
        if !seg.is_empty() {
            out.push_str(&format!(
                "<{a}:r>{rpr}<{a}:t>{}</{a}:t></{a}:r>",
                escape_text(seg)
            ));
        }
    }
    out
}

/// The color of an Office highlight name (Word's palette).
fn highlight_rgb(name: &str) -> &'static str {
    match name {
        "black" => "000000",
        "blue" => "0000FF",
        "cyan" => "00FFFF",
        "green" => "00FF00",
        "magenta" => "FF00FF",
        "red" => "FF0000",
        "white" => "FFFFFF",
        "darkBlue" => "000080",
        "darkCyan" => "008080",
        "darkGreen" => "008000",
        "darkMagenta" => "800080",
        "darkRed" => "800000",
        "darkYellow" => "808000",
        "darkGray" => "808080",
        "lightGray" => "C0C0C0",
        _ => "FFFF00",
    }
}
