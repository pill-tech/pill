//! Document operations: text ranges and run formatting that keep every
//! other run as written, paragraph styles, inserting and deleting
//! paragraphs, and table cell text.

use std::collections::HashMap;

use crate::docx;
use crate::xml::{escape_attr, Document, Element, Splice};

use super::docx_track_ops::Tracking;
use super::util::{self, check_hash, rebuild_children, sha256_str, Quoted};
use super::{
    check_text, invalid, precondition, t_element, unsupported, Alignment, ListNumbering,
    PatchError, Patcher, RunFormat,
};

/// `w:rPr` children in schema order (`CT_RPr`).
pub(crate) const RPR_ORDER: [&str; 40] = [
    "rStyle",
    "rFonts",
    "b",
    "bCs",
    "i",
    "iCs",
    "caps",
    "smallCaps",
    "strike",
    "dstrike",
    "outline",
    "shadow",
    "emboss",
    "imprint",
    "noProof",
    "snapToGrid",
    "vanish",
    "webHidden",
    "color",
    "spacing",
    "w",
    "kern",
    "position",
    "sz",
    "szCs",
    "highlight",
    "u",
    "effect",
    "bdr",
    "shd",
    "fitText",
    "vertAlign",
    "rtl",
    "cs",
    "em",
    "lang",
    "eastAsianLayout",
    "specVanish",
    "oMath",
    "rPrChange",
];

/// `w:pPr` children in schema order (`CT_PPr`).
pub(crate) const PPR_ORDER: [&str; 36] = [
    "pStyle",
    "keepNext",
    "keepLines",
    "pageBreakBefore",
    "framePr",
    "widowControl",
    "numPr",
    "suppressLineNumbers",
    "pBdr",
    "shd",
    "tabs",
    "suppressAutoHyphens",
    "kinsoku",
    "wordWrap",
    "overflowPunct",
    "topLinePunct",
    "autoSpaceDE",
    "autoSpaceDN",
    "bidi",
    "adjustRightInd",
    "snapToGrid",
    "spacing",
    "ind",
    "contextualSpacing",
    "mirrorIndents",
    "suppressOverlap",
    "jc",
    "textDirection",
    "textAlignment",
    "textboxTightWrap",
    "outlineLvl",
    "divId",
    "cnfStyle",
    "rPr",
    "sectPr",
    "pPrChange",
];

/// Zero-width paragraph children carried over when text around them is
/// rewritten.
pub(super) const MARKERS: [&str; 7] = [
    "bookmarkStart",
    "bookmarkEnd",
    "commentRangeStart",
    "commentRangeEnd",
    "permStart",
    "permEnd",
    "proofErr",
];

/// Children of a run this rewrites exactly.
fn is_plain_run(r: &Element) -> bool {
    r.local_name() == "r"
        && !docx::has_tracked_run_formatting(r)
        && r.elements().all(|e| match e.local_name() {
            "rPr" | "t" | "tab" | "cr" | "lastRenderedPageBreak" | "noBreakHyphen" => true,
            "br" => {
                e.attr_prefixed("clear").is_none()
                    && matches!(e.attr_prefixed("type"), None | Some("textWrapping"))
            }
            _ => false,
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PieceKind {
    Run,
    Marker,
    Other,
}

#[derive(Debug)]
pub(super) struct Piece<'d> {
    pub el: &'d Element,
    pub start: usize,
    pub text: Vec<char>,
    pub kind: PieceKind,
    /// Inside a complex field's result.
    pub opened: bool,
}

impl Piece<'_> {
    pub fn end(&self) -> usize {
        self.start + self.text.len()
    }

    /// A link with words in it, no part of a field's result.
    pub fn is_link(&self) -> bool {
        self.el.local_name() == "hyperlink" && !self.opened && !self.text.is_empty()
    }
}

/// A paragraph's children with their character spans in its text (as
/// [`docx::paragraph_text`] reads it).
///
/// A complex field's result (the runs between its `separate` and `end`,
/// which the next field update rewrites) is never plain text: `depth` is how
/// many fields are open where the paragraph starts ([`field_depth_before`]).
pub(super) fn pieces(p: &Element, mut depth: i32) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let mut at = 0;
    for c in p.elements() {
        if c.local_name() == "pPr" {
            continue;
        }
        let text: Vec<char> = docx::child_text(p, c).chars().collect();
        let opened = depth > 0;
        for f in c.descendants_named("fldChar") {
            match f.attr_prefixed("fldCharType") {
                Some("begin") => depth += 1,
                Some("end") => depth -= 1,
                _ => {}
            }
        }
        let kind = if is_plain_run(c) && !opened {
            PieceKind::Run
        } else if MARKERS.contains(&c.local_name()) {
            PieceKind::Marker
        } else {
            PieceKind::Other
        };
        let len = text.len();
        out.push(Piece {
            el: c,
            start: at,
            text,
            kind,
            opened,
        });
        at += len;
    }
    out
}

/// How many complex fields are open just before `p` (a field may span
/// paragraphs, as a table of contents does).
pub(super) fn field_depth_before(doc: &Document, p: &Element) -> i32 {
    let mut depth = 0;
    for f in doc.root.descendants_named("fldChar") {
        if f.start >= p.start {
            break;
        }
        match f.attr_prefixed("fldCharType") {
            Some("begin") => depth += 1,
            Some("end") => depth -= 1,
            _ => {}
        }
    }
    depth
}

/// A run's content for text: `w:t` or, struck, `w:delText` (`t` names it;
/// space-preserved when needed), tabs, breaks and non-breaking hyphens.
pub(super) fn run_content(w: &str, t: &str, text: &str) -> String {
    let mut out = String::new();
    let mut buf = String::new();
    let flush = |buf: &mut String, out: &mut String| {
        if !buf.is_empty() {
            out.push_str(&t_element(&format!("{w}:{t}"), buf));
            buf.clear();
        }
    };
    for ch in text.chars() {
        let special = match ch {
            '\t' => Some("tab"),
            '\n' => Some("br"),
            '\u{2011}' => Some("noBreakHyphen"),
            _ => None,
        };
        match special {
            Some(name) => {
                flush(&mut buf, &mut out);
                out.push_str(&format!("<{w}:{name}/>"));
            }
            None => buf.push(ch),
        }
    }
    flush(&mut buf, &mut out);
    out
}

/// A run like `like` (its attributes) with this formatting and text, or
/// nothing for no text.
pub(super) fn run_xml(like: &Element, w: &str, t: &str, rpr: &str, text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    format!(
        "{}{rpr}{}</{}>",
        like.rebuild_start_tag(&[], &[], false),
        run_content(w, t, text),
        like.name
    )
}

/// The `w` prefix the document's WordprocessingML elements use.
pub(super) fn w_prefix(i: usize, e: &Element) -> Result<String, PatchError> {
    e.prefix()
        .map(str::to_string)
        .ok_or_else(|| unsupported(i, "the document's elements carry no namespace prefix"))
}

/// `w:rPr` with the format applied.
pub(crate) fn formatted_rpr(
    i: usize,
    w: &str,
    existing: Option<(&Element, &str)>,
    fmt: &RunFormat,
) -> Result<String, PatchError> {
    let mut remove: Vec<&str> = Vec::new();
    let mut add: Vec<(&str, String)> = Vec::new();
    let on_off = |name: &'static str, on: bool| {
        if on {
            format!("<{w}:{name}/>")
        } else {
            format!("<{w}:{name} {w}:val=\"0\"/>")
        }
    };
    if let Some(b) = fmt.bold {
        remove.extend(["b", "bCs"]);
        add.push(("b", on_off("b", b)));
        add.push(("bCs", on_off("bCs", b)));
    }
    if let Some(v) = fmt.italic {
        remove.extend(["i", "iCs"]);
        add.push(("i", on_off("i", v)));
        add.push(("iCs", on_off("iCs", v)));
    }
    if let Some(v) = fmt.strike {
        remove.push("strike");
        add.push(("strike", on_off("strike", v)));
    }
    if let Some(v) = fmt.underline {
        remove.push("u");
        let val = if v { "single" } else { "none" };
        add.push(("u", format!("<{w}:u {w}:val=\"{val}\"/>")));
    }
    if let Some(c) = &fmt.color {
        let c = util::color(i, "color", c)?;
        remove.push("color");
        add.push(("color", format!("<{w}:color {w}:val=\"{c}\"/>")));
    }
    if let Some(pt) = fmt.size_pt {
        let half = (pt * 2.0).round();
        if !(2.0..=3276.0).contains(&half) || !pt.is_finite() {
            return Err(invalid(i, "size_pt must be between 1 and 1638"));
        }
        let half = half as u32;
        remove.extend(["sz", "szCs"]);
        add.push(("sz", format!("<{w}:sz {w}:val=\"{half}\"/>")));
        add.push(("szCs", format!("<{w}:szCs {w}:val=\"{half}\"/>")));
    }
    if let Some(name) = &fmt.font_family {
        let name = name.trim();
        font_name(i, name)?;
        // The Latin and complex-script fonts change; East Asian ones and
        // the hint stay. A theme font (`w:asciiTheme`) would win over the
        // name, so the matching theme attributes go.
        let set: Vec<(String, &str)> = ["ascii", "hAnsi", "cs"]
            .iter()
            .map(|a| (format!("{w}:{a}"), name))
            .collect();
        let drop: Vec<String> = ["asciiTheme", "hAnsiTheme", "cstheme"]
            .iter()
            .map(|a| format!("{w}:{a}"))
            .collect();
        let set: Vec<(&str, &str)> = set.iter().map(|(a, v)| (a.as_str(), *v)).collect();
        let drop: Vec<&str> = drop.iter().map(String::as_str).collect();
        remove.push("rFonts");
        add.push((
            "rFonts",
            match existing.and_then(|(r, _)| r.child("rFonts")) {
                Some(f) => f.rebuild_start_tag(&set, &drop, true),
                None => {
                    let attrs: String = set
                        .iter()
                        .map(|(a, v)| format!(" {a}=\"{}\"", escape_attr(v)))
                        .collect();
                    format!("<{w}:rFonts{attrs}/>")
                }
            },
        ));
    }
    if let Some(h) = &fmt.highlight_color {
        remove.extend(["highlight", "shd"]);
        match highlight(i, h)? {
            Highlight::None => {}
            Highlight::Named(v) => {
                add.push(("highlight", format!("<{w}:highlight {w}:val=\"{v}\"/>")))
            }
            Highlight::Rgb(c) => add.push((
                "shd",
                format!("<{w}:shd {w}:val=\"clear\" {w}:color=\"auto\" {w}:fill=\"{c}\"/>"),
            )),
        }
    }
    Ok(match existing {
        Some((rpr, src)) => rebuild_children(rpr, src, &RPR_ORDER, &remove, add),
        None => {
            let mut kids: Vec<(usize, String)> = add
                .into_iter()
                .map(|(n, x)| (RPR_ORDER.iter().position(|o| *o == n).unwrap_or(99), x))
                .collect();
            kids.sort_by_key(|(r, _)| *r);
            let body: String = kids.into_iter().map(|(_, x)| x).collect();
            format!("<{w}:rPr>{body}</{w}:rPr>")
        }
    })
}

/// The Office highlight colors (`ST_HighlightColor`), as written.
pub(crate) const HIGHLIGHTS: [&str; 16] = [
    "black",
    "blue",
    "cyan",
    "green",
    "magenta",
    "red",
    "yellow",
    "white",
    "darkBlue",
    "darkCyan",
    "darkGreen",
    "darkMagenta",
    "darkRed",
    "darkYellow",
    "darkGray",
    "lightGray",
];

/// A highlight a run format asks for.
pub(crate) enum Highlight {
    None,
    /// One of [`HIGHLIGHTS`].
    Named(&'static str),
    /// `RRGGBB`.
    Rgb(String),
}

pub(crate) fn highlight(i: usize, s: &str) -> Result<Highlight, PatchError> {
    let t = s.trim();
    if t.eq_ignore_ascii_case("none") {
        return Ok(Highlight::None);
    }
    if let Some(n) = HIGHLIGHTS.iter().find(|n| n.eq_ignore_ascii_case(t)) {
        return Ok(Highlight::Named(n));
    }
    util::color(i, "highlight_color", t)
        .map(Highlight::Rgb)
        .map_err(|_| {
            invalid(
                i,
                format!(
                    "highlight_color must be an Office highlight name, RRGGBB or none, not {s:?}"
                ),
            )
        })
}

/// A font name, checked and escaped for an attribute.
pub(crate) fn font_name(i: usize, name: &str) -> Result<String, PatchError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(invalid(i, "the font name is empty"));
    }
    check_text(i, "font name", name, 255)?;
    Ok(escape_attr(name))
}

/// What `docx_set_paragraph_style` changes.
pub(crate) struct ParagraphChange<'a> {
    pub style_id: Option<&'a str>,
    pub alignment: Option<Alignment>,
    pub bidi: Option<bool>,
    pub numbering: Option<ListNumbering>,
    pub line_spacing: Option<f64>,
    pub indent_left_pt: Option<f64>,
}

impl Patcher {
    /// The original block a current block index came from.
    fn block_origin(&self, k: usize) -> Option<usize> {
        match &self.block_map {
            Some(m) => m.get(k).copied().flatten(),
            None => Some(k),
        }
    }

    pub(super) fn mark_block(&mut self, k: usize) {
        if let Some(o) = self.block_origin(k) {
            self.target_blocks.insert(o);
        }
    }

    pub(super) fn block_map_mut(&mut self) -> Result<&mut Vec<Option<usize>>, PatchError> {
        if self.block_map.is_none() {
            let loaded = docx::load_document(&self.work)?;
            let n = docx::body_blocks(docx::body(&loaded.doc)?).len();
            self.block_map = Some((0..n).map(Some).collect());
        }
        Ok(self.block_map.as_mut().expect("set above"))
    }

    /// A paragraph block, checked against its id and hash; refused inside a
    /// locked, data-bound or custom XML container.
    pub(super) fn paragraph<'d>(
        &self,
        i: usize,
        doc: &'d Document,
        k: usize,
        para_id: Option<&str>,
        expected_hash: Option<&str>,
    ) -> Result<&'d Element, PatchError> {
        let p = self.any_paragraph(i, doc, k, para_id, expected_hash)?;
        if docx::has_tracked_paragraph_mark(p) {
            return Err(unsupported(
                i,
                format!("block {k} holds a tracked paragraph mark"),
            ));
        }
        Ok(p)
    }

    /// [`Self::paragraph`], its mark tracked or not.
    pub(super) fn any_paragraph<'d>(
        &self,
        i: usize,
        doc: &'d Document,
        k: usize,
        para_id: Option<&str>,
        expected_hash: Option<&str>,
    ) -> Result<&'d Element, PatchError> {
        let blocks = docx::body_blocks_guarded(docx::body(doc)?);
        let (p, guard) = blocks
            .get(k)
            .copied()
            .ok_or_else(|| precondition(i, format!("block {k} does not exist")))?;
        if p.local_name() != "p" {
            return Err(precondition(
                i,
                format!("block {k} is a table, not a paragraph"),
            ));
        }
        if let Some(want) = para_id {
            let have = docx::para_id(p);
            if have.as_deref() != Some(want) {
                return Err(precondition(
                    i,
                    format!(
                        "block {k} has paragraph id {:?}, expected {:?}",
                        have.as_deref().map(Quoted),
                        Quoted(want)
                    ),
                ));
            }
        }
        check_hash(i, expected_hash, &sha256_str(p.outer(&doc.src)))?;
        if let Some(why) = guard {
            return Err(unsupported(
                i,
                format!("block {k} is inside {why}; edit it in the full editor"),
            ));
        }
        Ok(p)
    }

    pub(super) fn replace_paragraph_text(
        &mut self,
        i: usize,
        k: usize,
        para_id: Option<&str>,
        expect_text: Option<&str>,
        new_text: &str,
        expected_hash: Option<&str>,
    ) -> Result<(), PatchError> {
        let current = {
            let loaded = docx::load_document(&self.work)?;
            let p = self.paragraph(i, &loaded.doc, k, para_id, expected_hash)?;
            docx::paragraph_text(p)
        };
        if expect_text.is_none() && expected_hash.is_none() {
            return Err(invalid(i, "give expect_text or expected_hash"));
        }
        let expect = expect_text.map_or(current, str::to_string);
        self.mark_block(k);
        self.replace_paragraph(i, k, para_id, &expect, new_text)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn docx_replace_range(
        &mut self,
        i: usize,
        k: usize,
        para_id: Option<&str>,
        (start, end): (usize, usize),
        expect_text: &str,
        new_text: &str,
        expected_hash: Option<&str>,
        tracking: Tracking,
    ) -> Result<(), PatchError> {
        check_text(i, "new text", new_text, 1_000_000)?;
        let loaded = docx::load_document(&self.work)?;
        let doc = &loaded.doc;
        let what = format!("block {k}");
        if let Some(mut t) = self.track(i, doc, tracking)? {
            let p = self.any_paragraph(i, doc, k, para_id, expected_hash)?;
            let range = (start, end);
            return self.docx_track_range(
                i,
                k,
                &what,
                &loaded,
                p,
                range,
                expect_text,
                new_text,
                &mut t,
            );
        }
        let p = self.paragraph(i, doc, k, para_id, expected_hash)?;
        let Some(edit) = range_splice(i, &what, doc, p, (start, end), expect_text, new_text)?
        else {
            return Ok(());
        };
        let bytes = doc.splice(edit.splices)?;
        self.set_part(&loaded.main, bytes)?;
        if let Some(rid) = edit.unlinked {
            self.prune_hyperlink_relationship(&loaded.main, &rid)?;
        }
        self.mark_block(k);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn docx_set_run_format(
        &mut self,
        i: usize,
        k: usize,
        para_id: Option<&str>,
        (start, end): (Option<usize>, Option<usize>),
        expect_text: Option<&str>,
        fmt: &RunFormat,
        expected_hash: Option<&str>,
    ) -> Result<(), PatchError> {
        if fmt.is_empty() {
            return Err(invalid(i, "the format sets nothing"));
        }
        let loaded = docx::load_document(&self.work)?;
        let doc = &loaded.doc;
        let src = &doc.src;
        let p = self.paragraph(i, doc, k, para_id, expected_hash)?;
        let w = w_prefix(i, p)?;
        let ps = pieces(p, field_depth_before(doc, p));
        let total: usize = ps.iter().map(|x| x.text.len()).sum();
        let (s, e) = (start.unwrap_or(0), end.unwrap_or(total));
        if s >= e {
            return Err(invalid(
                i,
                format!("range {s}..{e} is empty or runs backwards"),
            ));
        }
        if e > total {
            return Err(precondition(
                i,
                format!("range {s}..{e} is empty or outside block {k}'s {total} characters"),
            ));
        }
        if let Some(want) = expect_text {
            let have: String = ps
                .iter()
                .flat_map(|x| x.text.iter().copied())
                .skip(s)
                .take(e - s)
                .collect();
            if have != want {
                return Err(precondition(
                    i,
                    format!(
                        "block {k} reads {:?} at {s}..{e}, expected {:?}",
                        Quoted(&have),
                        Quoted(want)
                    ),
                ));
            }
        }
        let mut edits = Vec::new();
        for x in ps
            .iter()
            .filter(|x| !x.text.is_empty() && x.start < e && x.end() > s)
        {
            if x.kind != PieceKind::Run {
                return Err(unsupported(
                    i,
                    format!(
                        "block {k} holds {} in that range; edit it in the full editor",
                        x.el.name
                    ),
                ));
            }
            let old_rpr = x.el.child("rPr");
            let new_rpr = formatted_rpr(i, &w, old_rpr.map(|r| (r, src.as_str())), fmt)?;
            let (a, b) = (s.max(x.start) - x.start, e.min(x.end()) - x.start);
            if a == 0 && b == x.text.len() {
                // The whole run: only its properties change.
                edits.push(match old_rpr {
                    Some(r) => Splice::replace(r.start, r.end, new_rpr),
                    None => {
                        if x.el.self_closing {
                            continue;
                        }
                        Splice::insert(x.el.open_end, new_rpr)
                    }
                });
            } else {
                let keep = old_rpr
                    .map(|r| r.outer(src).to_string())
                    .unwrap_or_default();
                let part = |from: usize, to: usize| -> String { x.text[from..to].iter().collect() };
                let out = format!(
                    "{}{}{}",
                    run_xml(x.el, &w, "t", &keep, &part(0, a)),
                    run_xml(x.el, &w, "t", &new_rpr, &part(a, b)),
                    run_xml(x.el, &w, "t", &keep, &part(b, x.text.len()))
                );
                edits.push(Splice::replace(x.el.start, x.el.end, out));
            }
        }
        if edits.is_empty() {
            return Ok(());
        }
        let bytes = doc.splice(edits)?;
        self.set_part(&loaded.main, bytes)
    }

    pub(super) fn docx_set_paragraph_style(
        &mut self,
        i: usize,
        k: usize,
        para_id: Option<&str>,
        change: ParagraphChange,
        expected_hash: Option<&str>,
    ) -> Result<(), PatchError> {
        if change.style_id.is_none()
            && change.alignment.is_none()
            && change.bidi.is_none()
            && change.numbering.is_none()
            && change.line_spacing.is_none()
            && change.indent_left_pt.is_none()
        {
            return Err(invalid(i, "the change sets nothing"));
        }
        if change
            .line_spacing
            .is_some_and(|l| !l.is_finite() || !(0.5..=10.0).contains(&l))
        {
            return Err(invalid(i, "line_spacing must be between 0.5 and 10"));
        }
        if change
            .indent_left_pt
            .is_some_and(|l| !l.is_finite() || !(-1584.0..=1584.0).contains(&l))
        {
            return Err(invalid(i, "indent_left_pt must be between -1584 and 1584"));
        }
        let loaded = docx::load_document(&self.work)?;
        let doc = &loaded.doc;
        let p = self.paragraph(i, doc, k, para_id, expected_hash)?;
        let w = w_prefix(i, p)?;
        if let Some(id) = change.style_id.filter(|s| !s.is_empty()) {
            self.require_style(i, &loaded.main, id)?;
        }
        if let Some(n) = change.numbering {
            if n.level > 8 {
                return Err(invalid(i, "list levels are 0 to 8"));
            }
            if n.num_id != 0 {
                self.require_numbering(i, &loaded.main, n.num_id)?;
            }
        }
        let ppr = p.child("pPr");
        if ppr.is_some_and(|x| x.child("pPrChange").is_some()) {
            return Err(unsupported(
                i,
                format!("block {k} has a tracked formatting change"),
            ));
        }
        let (remove, add) = paragraph_props(&w, &change, ppr.map(|x| (x, doc.src.as_str())));
        let edit = match ppr {
            Some(x) => Splice::replace(
                x.start,
                x.end,
                rebuild_children(x, &doc.src, &PPR_ORDER, &remove, add),
            ),
            None => {
                let mut add = add;
                add.sort_by_key(|(n, _)| PPR_ORDER.iter().position(|o| o == n).unwrap_or(99));
                let body: String = add.into_iter().map(|(_, x)| x).collect();
                insert_first(p, format!("<{w}:pPr>{body}</{w}:pPr>"))
            }
        };
        let bytes = doc.splice(vec![edit])?;
        self.set_part(&loaded.main, bytes)
    }

    /// Refuse a paragraph style the document does not define.
    fn require_style(&self, i: usize, main: &str, id: &str) -> Result<(), PatchError> {
        let rels = self.work.rels_for(main)?;
        let styles = rels
            .iter()
            .find(|r| r.rel_type.ends_with("/styles") && !r.external)
            .and_then(|r| self.work.xml_opt(&r.target).transpose())
            .transpose()?;
        let found = styles.is_some_and(|s| {
            s.root.children_named("style").any(|st| {
                st.attr_prefixed("styleId") == Some(id)
                    && st.attr_prefixed("type").unwrap_or("paragraph") == "paragraph"
            })
        });
        if !found {
            return Err(precondition(
                i,
                format!("the document defines no paragraph style {id:?}"),
            ));
        }
        Ok(())
    }

    fn require_numbering(&self, i: usize, main: &str, num_id: u32) -> Result<(), PatchError> {
        let rels = self.work.rels_for(main)?;
        let numbering = rels
            .iter()
            .find(|r| r.rel_type.ends_with("/numbering") && !r.external)
            .and_then(|r| self.work.xml_opt(&r.target).transpose())
            .transpose()?;
        let want = num_id.to_string();
        let found = numbering.is_some_and(|n| {
            n.root
                .children_named("num")
                .any(|x| x.attr_prefixed("numId") == Some(want.as_str()))
        });
        if !found {
            return Err(precondition(
                i,
                format!("the document defines no list {num_id}"),
            ));
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn docx_insert_paragraph(
        &mut self,
        i: usize,
        after: Option<usize>,
        text: &str,
        style_id: Option<&str>,
        bidi: Option<bool>,
        expected_hash: Option<&str>,
        tracking: Tracking,
    ) -> Result<(), PatchError> {
        check_text(i, "text", text, 1_000_000)?;
        let (loaded, at, w) = self.insertion_point(i, after, expected_hash)?;
        let doc = &loaded.doc;
        let mut track = self.track(i, doc, tracking)?;
        if let Some(id) = style_id.filter(|s| !s.is_empty()) {
            self.require_style(i, &loaded.main, id)?;
        }
        let rtl = bidi.unwrap_or_else(|| util::is_rtl_text(text));
        let mut ppr = String::new();
        if let Some(id) = style_id.filter(|s| !s.is_empty()) {
            ppr.push_str(&format!("<{w}:pStyle {w}:val=\"{}\"/>", escape_attr(id)));
        }
        if rtl {
            ppr.push_str(&format!("<{w}:bidi/>"));
        }
        if let Some(t) = &mut track {
            ppr.push_str(&format!("<{w}:rPr>{}</{w}:rPr>", t.mark("ins")));
        }
        let ppr = if ppr.is_empty() {
            String::new()
        } else {
            format!("<{w}:pPr>{ppr}</{w}:pPr>")
        };
        let run = if text.is_empty() {
            String::new()
        } else {
            let rpr = if rtl {
                format!("<{w}:rPr><{w}:rtl/></{w}:rPr>")
            } else {
                String::new()
            };
            format!("<{w}:r>{rpr}{}</{w}:r>", run_content(&w, "t", text))
        };
        let run = match &mut track {
            Some(t) => t.insert(&run),
            None => run,
        };
        let xml = format!("<{w}:p>{ppr}{run}</{w}:p>");
        let bytes = doc.splice(vec![Splice::insert(at, xml)])?;
        self.set_part(&loaded.main, bytes)?;
        self.note_inserted(after, 1)
    }

    /// Where blocks inserted after block `after` (at the start when `None`)
    /// go: the document, the offset and its `w` prefix. Starts the block
    /// map, which counts the blocks as they are before the edit.
    pub(super) fn insertion_point(
        &mut self,
        i: usize,
        after: Option<usize>,
        expected_hash: Option<&str>,
    ) -> Result<(docx::LoadedDocument, usize, String), PatchError> {
        self.block_map_mut()?;
        let loaded = docx::load_document(&self.work)?;
        let doc = &loaded.doc;
        let body = docx::body(doc)?;
        let w = w_prefix(i, body)?;
        let at = match after {
            Some(k) => {
                let blocks = docx::body_blocks_guarded(body);
                let (b, guard) = blocks
                    .get(k)
                    .copied()
                    .ok_or_else(|| precondition(i, format!("block {k} does not exist")))?;
                check_hash(i, expected_hash, &sha256_str(b.outer(&doc.src)))?;
                if let Some(why) = guard {
                    return Err(unsupported(
                        i,
                        format!("block {k} is inside {why}; edit it in the full editor"),
                    ));
                }
                b.end
            }
            None => {
                // The hash is of the block it goes after: with none, there
                // is nothing to check it against, and ignoring it would let
                // a stale edit through. (`expect_hash` guards the first
                // block, if that is what was meant.)
                if expected_hash.is_some() {
                    return Err(invalid(
                        i,
                        "expected_hash is the hash of block_index's block: give block_index, or use expect_hash",
                    ));
                }
                if body.self_closing {
                    return Err(unsupported(i, "the document body is empty"));
                }
                body.open_end
            }
        };
        Ok((loaded, at, w))
    }

    /// Record `count` blocks inserted after block `after`.
    pub(super) fn note_inserted(
        &mut self,
        after: Option<usize>,
        count: usize,
    ) -> Result<(), PatchError> {
        let pos = after.map_or(0, |k| k + 1);
        let map = self.block_map_mut()?;
        if pos > map.len() {
            return Err(PatchError::Write(
                "the block map no longer matches the document".into(),
            ));
        }
        for _ in 0..count {
            map.insert(pos, None);
        }
        Ok(())
    }

    pub(super) fn docx_delete_paragraph(
        &mut self,
        i: usize,
        k: usize,
        para_id: Option<&str>,
        expect_text: Option<&str>,
        expected_hash: Option<&str>,
        tracking: Tracking,
    ) -> Result<(), PatchError> {
        if expect_text.is_none() && expected_hash.is_none() {
            return Err(invalid(i, "give expect_text or expected_hash"));
        }
        self.block_map_mut()?;
        let loaded = docx::load_document(&self.work)?;
        let doc = &loaded.doc;
        let body = docx::body(doc)?;
        let track = self.track(i, doc, tracking)?;
        let p = if track.is_some() {
            self.any_paragraph(i, doc, k, para_id, expected_hash)?
        } else {
            self.paragraph(i, doc, k, para_id, expected_hash)?
        };
        if let Some(want) = expect_text {
            let have = docx::paragraph_text(p);
            if have != want {
                return Err(precondition(
                    i,
                    format!(
                        "block {k} reads {:?}, expected {:?}",
                        Quoted(&have),
                        Quoted(want)
                    ),
                ));
            }
        }
        if let Some(mut t) = track {
            return self.docx_track_delete(i, k, &loaded, p, &mut t);
        }
        let refuse =
            |why: &str| unsupported(i, format!("block {k} {why}; delete it in the full editor"));
        if !body.elements().any(|e| e.start == p.start) {
            return Err(refuse("is inside a content control"));
        }
        if p.path(&["pPr", "sectPr"]).is_some() {
            return Err(refuse("ends a section"));
        }
        let blocks = docx::body_blocks(body);
        if blocks.len() == 1 {
            return Err(refuse("is the document's only block"));
        }
        if k + 1 == blocks.len() && k > 0 && blocks[k - 1].local_name() == "tbl" {
            return Err(refuse("is the paragraph that must follow the last table"));
        }
        if field_depth_before(doc, p) != 0 {
            return Err(refuse("is inside a field's result"));
        }
        if let Some(why) = removal_hazard(p) {
            return Err(refuse(why));
        }
        let bytes = doc.splice(vec![Splice::replace(p.start, p.end, "")])?;
        self.set_part(&loaded.main, bytes)?;
        let map = self.block_map_mut()?;
        if k < map.len() {
            map.remove(k);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn docx_set_table_cell_text(
        &mut self,
        i: usize,
        k: usize,
        (row, col): (usize, usize),
        expect_text: Option<&str>,
        new_text: &str,
        expected_hash: Option<&str>,
        tracking: Tracking,
    ) -> Result<(), PatchError> {
        check_text(i, "new text", new_text, 1_000_000)?;
        if expect_text.is_none() && expected_hash.is_none() {
            return Err(invalid(i, "give expect_text or expected_hash"));
        }
        let loaded = docx::load_document(&self.work)?;
        let doc = &loaded.doc;
        let src = &doc.src;
        let track = self.track(i, doc, tracking)?;
        let (tbl, tc) = table_cell(i, doc, k, (row, col), expected_hash, track.is_some())?;
        let paras: Vec<&Element> = tc.children_named("p").collect();
        for p in paras.iter().filter(|_| track.is_none()) {
            for c in p.elements() {
                let ok = match c.local_name() {
                    "pPr" => true,
                    "r" => is_plain_run(c),
                    name => MARKERS.contains(&name),
                };
                if !ok {
                    return Err(unsupported(
                        i,
                        format!(
                            "table {k}: the cell holds {}; edit it in the full editor",
                            c.name
                        ),
                    ));
                }
            }
        }
        let current = paras
            .iter()
            .map(|p| docx::paragraph_text(p))
            .collect::<Vec<_>>()
            .join("\n");
        if let Some(want) = expect_text {
            if current != want {
                return Err(precondition(
                    i,
                    format!(
                        "cell {row}/{col} reads {:?}, expected {:?}",
                        Quoted(&current),
                        Quoted(want)
                    ),
                ));
            }
        }
        // Every line copies the paragraph's properties: bound the result
        // as it is built, not after the memory is spent.
        const MAX_CELL_LINES: usize = 10_000;
        let lines: Vec<&str> = new_text.split('\n').collect();
        if lines.len() > MAX_CELL_LINES {
            return Err(invalid(
                i,
                format!("a cell takes at most {MAX_CELL_LINES} lines"),
            ));
        }
        if let Some(mut t) = track {
            let what = format!("cell {row}/{col}");
            return self.docx_track_cell(i, k, &what, &loaded, tc, new_text, &mut t);
        }
        let first = paras.first().copied();
        let w = w_prefix(i, tbl)?;
        let ppr = first
            .and_then(|p| p.child("pPr"))
            .map(|e| e.outer(src).to_string())
            .unwrap_or_default();
        let rpr = first
            .and_then(|p| p.children_named("r").next())
            .and_then(|r| r.child("rPr"))
            .map(|e| e.outer(src).to_string())
            .unwrap_or_default();
        // What comes before the cell's properties is left in place.
        let from = tc.child("tcPr").map_or(tc.open_end, |x| x.end);
        let slots = cell_marker_slots(tc, src, from, lines.len());
        let limit = self.work.limits.max_entry_uncompressed as usize;
        let mut body = String::new();
        for (n, line) in lines.iter().enumerate() {
            if body.len() > limit {
                return Err(PatchError::Write(format!(
                    "the cell's text would outgrow {limit} bytes"
                )));
            }
            // The first paragraph keeps its identity; later ones get none
            // (two paragraphs may not share an id).
            let open = match first {
                Some(p) if n == 0 => p.rebuild_start_tag(&[], &[], false),
                Some(p) => {
                    let drop: Vec<&str> = p
                        .attrs
                        .iter()
                        .filter(|a| a.name.ends_with(":paraId") || a.name.ends_with(":textId"))
                        .map(|a| a.name.as_str())
                        .collect();
                    p.rebuild_start_tag(&[], &drop, false)
                }
                None => format!("<{w}:p>"),
            };
            let run = if line.is_empty() {
                String::new()
            } else {
                format!("<{w}:r>{rpr}{}</{w}:r>", run_content(&w, "t", line))
            };
            body.push_str(&slots.before[n]);
            body.push_str(&format!(
                "{open}{ppr}{}{run}{}</{w}:p>",
                slots.lead[n], slots.trail[n]
            ));
        }
        body.push_str(&slots.after);
        let edit = if tc.self_closing {
            Splice::replace(
                tc.start,
                tc.end,
                format!(
                    "{}{body}</{}>",
                    tc.rebuild_start_tag(&[], &[], false),
                    tc.name
                ),
            )
        } else {
            Splice::replace(from, tc.close_start, body)
        };
        let bytes = doc.splice(vec![edit])?;
        self.set_part(&loaded.main, bytes)?;
        self.mark_block(k);
        Ok(())
    }

    /// Replace the characters `start..end` of paragraph `para_index` of a
    /// table cell, as `docx_replace_text_range` does for a body paragraph:
    /// every other run keeps its formatting, every paragraph its
    /// properties, and markers stay.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn docx_replace_table_cell_range(
        &mut self,
        i: usize,
        k: usize,
        (row, col): (usize, usize),
        para_index: usize,
        (start, end): (usize, usize),
        expect_text: &str,
        new_text: &str,
        expected_hash: Option<&str>,
        tracking: Tracking,
    ) -> Result<(), PatchError> {
        check_text(i, "new text", new_text, 1_000_000)?;
        let loaded = docx::load_document(&self.work)?;
        let doc = &loaded.doc;
        // Only the range is rewritten: revisions elsewhere in the cell stay.
        let (_, tc) = table_cell(i, doc, k, (row, col), expected_hash, true)?;
        let count = tc.children_named("p").count();
        let p = tc.children_named("p").nth(para_index).ok_or_else(|| {
            precondition(
                i,
                format!("cell {row}/{col} has {count} paragraph(s), not {para_index}"),
            )
        })?;
        let what = format!("cell {row}/{col} paragraph {para_index}");
        if let Some(mut t) = self.track(i, doc, tracking)? {
            let range = (start, end);
            return self.docx_track_range(
                i,
                k,
                &what,
                &loaded,
                p,
                range,
                expect_text,
                new_text,
                &mut t,
            );
        }
        if docx::has_tracked_paragraph_mark(p) {
            return Err(unsupported(
                i,
                format!("{what} holds a tracked paragraph mark; give track_changes: true"),
            ));
        }
        let Some(edit) = range_splice(i, &what, doc, p, (start, end), expect_text, new_text)?
        else {
            return Ok(());
        };
        let bytes = doc.splice(edit.splices)?;
        self.set_part(&loaded.main, bytes)?;
        if let Some(rid) = edit.unlinked {
            self.prune_hyperlink_relationship(&loaded.main, &rid)?;
        }
        self.mark_block(k);
        Ok(())
    }
}

/// Where a rewritten cell's zero-width markers go, per new paragraph, so
/// none is lost and their document order holds: markers in old paragraph
/// `j` go to new paragraph `j` (the last one, once the new text has fewer
/// paragraphs), ahead of its text when they came before any text; markers
/// between paragraphs stay between them.
struct MarkerSlots {
    /// Cell-level markers before each new paragraph.
    before: Vec<String>,
    /// Markers inside each new paragraph, before its text.
    lead: Vec<String>,
    /// Markers inside each new paragraph, after its text.
    trail: Vec<String>,
    /// Cell-level markers after the last paragraph.
    after: String,
}

/// Children ending at or before `from` (a marker written ahead of
/// `w:tcPr`) stay where they are and are left out.
fn cell_marker_slots(tc: &Element, src: &str, from: usize, n: usize) -> MarkerSlots {
    let n = n.max(1);
    let mut s = MarkerSlots {
        before: vec![String::new(); n],
        lead: vec![String::new(); n],
        trail: vec![String::new(); n],
        after: String::new(),
    };
    let m = tc.children_named("p").count();
    let mut j = 0usize;
    for c in tc.elements().filter(|c| c.end > from) {
        match c.local_name() {
            "tcPr" => {}
            "p" => {
                let to = j.min(n - 1);
                let merged = j >= n;
                let mut seen_text = false;
                for x in c.elements() {
                    if x.local_name() == "r" {
                        seen_text |= !docx::child_text(c, x).is_empty();
                    } else if MARKERS.contains(&x.local_name()) {
                        let slot = if merged || seen_text {
                            &mut s.trail[to]
                        } else {
                            &mut s.lead[to]
                        };
                        slot.push_str(x.outer(src));
                    }
                }
                j += 1;
            }
            // A cell-level marker (the only other child `table_cell`
            // lets through).
            _ => {
                let xml = c.outer(src);
                if j < m && j < n {
                    s.before[j].push_str(xml);
                } else if m <= n {
                    s.after.push_str(xml);
                } else {
                    s.trail[n - 1].push_str(xml);
                }
            }
        }
    }
    s
}

/// Why content may not be removed: it holds tracked changes, a locked or
/// data-bound content control, comment or note anchors, or one end of a
/// bookmark, permission range or field.
pub(super) fn removal_hazard(el: &Element) -> Option<&'static str> {
    // Anything that pairs with or points at content elsewhere.
    let mut opened: HashMap<(String, String), i32> = HashMap::new();
    let mut fields = 0i32;
    for e in el.descendants() {
        let name = e.local_name();
        match name {
            "ins"
            | "del"
            | "moveFrom"
            | "moveTo"
            | "rPrChange"
            | "pPrChange"
            | "tblPrChange"
            | "trPrChange"
            | "tcPrChange"
            | "cellIns"
            | "cellDel"
            | "cellMerge"
            | "moveFromRangeStart"
            | "moveFromRangeEnd"
            | "moveToRangeStart"
            | "moveToRangeEnd"
            | "customXmlInsRangeStart"
            | "customXmlInsRangeEnd"
            | "customXmlDelRangeStart"
            | "customXmlDelRangeEnd"
            | "customXmlMoveFromRangeStart"
            | "customXmlMoveFromRangeEnd"
            | "customXmlMoveToRangeStart"
            | "customXmlMoveToRangeEnd" => return Some("holds tracked changes"),
            // An inline content control that is locked or bound to data may
            // not vanish with what holds it.
            "sdt" => {
                if let Some(pr) = e.child("sdtPr") {
                    if pr.child("lock").is_some() {
                        return Some("holds a locked content control");
                    }
                    if pr.child("dataBinding").is_some() {
                        return Some("holds a data-bound content control");
                    }
                }
            }
            "commentRangeStart" | "commentRangeEnd" | "commentReference" => {
                return Some("anchors a comment")
            }
            "footnoteReference" | "endnoteReference" => {
                return Some("holds a footnote or endnote reference")
            }
            "bookmarkStart" | "bookmarkEnd" | "permStart" | "permEnd" => {
                let kind = if name.starts_with("bookmark") {
                    "bookmark"
                } else {
                    "perm"
                };
                let id = e.attr_prefixed("id").unwrap_or_default().to_string();
                let d = if name.ends_with("Start") { 1 } else { -1 };
                *opened.entry((kind.into(), id)).or_default() += d;
            }
            "fldChar" => match e.attr_prefixed("fldCharType") {
                Some("begin") => fields += 1,
                Some("end") => fields -= 1,
                _ => {}
            },
            _ => {}
        }
    }
    if opened.values().any(|v| *v != 0) {
        return Some("holds one end of a bookmark or permission range");
    }
    if fields != 0 {
        return Some("holds part of a field");
    }
    None
}

/// Check that `start..end` of the pieces of `what` reads `expect_text`; how
/// many characters they have in all.
pub(super) fn check_range(
    i: usize,
    what: &str,
    ps: &[Piece],
    (start, end): (usize, usize),
    expect_text: &str,
) -> Result<usize, PatchError> {
    let total = ps.iter().map(|x| x.text.len()).sum();
    if start > end {
        return Err(invalid(i, format!("range {start}..{end} runs backwards")));
    }
    if end > total {
        return Err(precondition(
            i,
            format!("range {start}..{end} is outside {what}'s {total} characters"),
        ));
    }
    let have: String = ps
        .iter()
        .flat_map(|x| x.text.iter().copied())
        .skip(start)
        .take(end - start)
        .collect();
    if have != expect_text {
        return Err(precondition(
            i,
            format!(
                "{what} reads {:?} at {start}..{end}, expected {:?}",
                Quoted(&have),
                Quoted(expect_text)
            ),
        ));
    }
    Ok(total)
}

/// A letter or digit, or a mark on one (an accent, an Indic vowel sign or
/// virama, a joiner), of a script that puts spaces between its words.
fn in_word(c: char) -> bool {
    let mark = matches!(c, '\u{0300}'..='\u{036F}' | '\u{0900}'..='\u{0DFF}' | '\u{200C}' | '\u{200D}')
        && !matches!(c, '\u{0964}' | '\u{0965}');
    let unspaced = matches!(c, '\u{0E00}'..='\u{109F}' | '\u{1780}'..='\u{17FF}' | '\u{2E80}'..);
    mark || (c.is_alphanumeric() && !unspaced)
}

/// The link among `ps` that an edit of `start..end` is made in: the one
/// that holds the whole range, or the place new text goes in. New text at a
/// link's edge stands beside it, unless it is at its end and carries on the
/// link's own word there ("site" made "sites"). Never at its start: a word
/// put before the link cannot be told from letters put before its first.
pub(super) fn link_holding<'a, 'd>(
    ps: &'a [Piece<'d>],
    (start, end): (usize, usize),
    new_text: &str,
) -> Option<&'a Piece<'d>> {
    ps.iter().filter(|x| x.is_link()).find(|x| {
        if start < end {
            x.start <= start && end <= x.end()
        } else if start == x.end() {
            x.text.last().copied().is_some_and(in_word) && new_text.starts_with(in_word)
        } else {
            x.start < start && start < x.end()
        }
    })
}

/// The formatting of the words of link `h`, less what makes them look like
/// a link: for text put beside it.
fn look_beside(h: &Element, src: &str) -> String {
    let runs = h.descendants();
    let Some(rpr) = runs
        .into_iter()
        .rfind(|e| e.local_name() == "r")
        .and_then(|r| r.child("rPr"))
    else {
        return String::new();
    };
    let of_link = |e: &Element| match e.local_name() {
        "color" | "u" | "rPrChange" => true,
        "rStyle" => e
            .attr_prefixed("val")
            .is_some_and(|v| LINK_STYLES.contains(&v)),
        _ => false,
    };
    if rpr.elements().all(of_link) {
        return String::new();
    }
    let drop: Vec<&str> = rpr
        .elements()
        .filter(|e| of_link(e))
        .map(|e| e.local_name())
        .collect();
    super::outer_without(rpr, src, &drop)
}

/// What [`range_splice`] writes.
struct RangeEdit {
    splices: Vec<Splice>,
    /// The relationship of a link taken out with the last of its words.
    unlinked: Option<String>,
}

impl From<Splice> for RangeEdit {
    fn from(splice: Splice) -> Self {
        RangeEdit {
            splices: vec![splice],
            unlinked: None,
        }
    }
}

/// The edit replacing the characters `start..end` of paragraph `p` (what
/// error messages call `what`) with `new_text`, keeping every other run,
/// its formatting and the markers between them; `None` when it changes
/// nothing. The new text takes the formatting of the run it starts in.
///
/// `p` may be a link in a paragraph: an edit within one link is made there,
/// and a link left with nothing in it goes with its words. Of new text at a
/// link's end only what carries on its last word is the link's. A range across
/// a link's edge is refused, as one across a picture or a note's mark is.
fn range_splice(
    i: usize,
    what: &str,
    doc: &Document,
    p: &Element,
    (start, end): (usize, usize),
    expect_text: &str,
    new_text: &str,
) -> Result<Option<RangeEdit>, PatchError> {
    let w = w_prefix(i, p)?;
    let ps = pieces(p, field_depth_before(doc, p));
    let total = check_range(i, what, &ps, (start, end), expect_text)?;
    if start == end && new_text.is_empty() {
        return Ok(None);
    }
    let src = &doc.src;
    if total == 0 {
        // An empty paragraph: a new run, formatted like the paragraph mark.
        let rpr = p
            .path(&["pPr", "rPr"])
            // A revision of the paragraph mark's formatting belongs to the
            // mark, not to new text.
            .map(|r| super::outer_without(r, src, &["rPrChange"]))
            .unwrap_or_default();
        let run = format!("<{w}:r>{rpr}{}</{w}:r>", run_content(&w, "t", new_text));
        return Ok(Some(insert_into_paragraph(p, run).into()));
    }
    if let Some(x) = link_holding(&ps, (start, end), new_text) {
        let inner = pieces(x.el, field_depth_before(doc, x.el));
        let emptied = new_text.is_empty() && (start, end) == (x.start, x.end());
        if emptied && inner.iter().all(|y| y.kind != PieceKind::Other) {
            let markers: String = inner
                .iter()
                .filter(|y| y.kind == PieceKind::Marker)
                .map(|y| y.el.outer(src))
                .collect();
            return Ok(Some(RangeEdit {
                splices: vec![Splice::replace(x.el.start, x.el.end, markers)],
                unlinked: x.el.attr_prefixed("id").map(str::to_string),
            }));
        }
        let range = (start - x.start, end - x.start);
        if start < x.end() {
            return range_splice(i, what, doc, x.el, range, expect_text, new_text);
        }
        // At its end, where it ends in a plain run (else all goes beside it).
        if affected_range(&inner, range.0, range.1).is_some() {
            let word = new_text.find(|c| !in_word(c)).unwrap_or(new_text.len());
            let (word, rest) = new_text.split_at(word);
            let mut edit = range_splice(i, what, doc, x.el, range, "", word)?;
            let beside = range_splice(i, what, doc, p, (start, end), "", rest)?;
            if let (Some(edit), Some(beside)) = (&mut edit, beside) {
                edit.splices.extend(beside.splices);
            }
            return Ok(edit);
        }
    }
    let Some(affected) = affected_range(&ps, start, end) else {
        // No plain run to continue: beside the link that ends or starts there.
        let links = || ps.iter().filter(|x| start == end && x.is_link());
        let at = links()
            .find(|x| x.end() == start)
            .map(|x| (x, x.el.end))
            .or_else(|| links().find(|x| x.start == start).map(|x| (x, x.el.start)));
        let (x, at) = at.ok_or_else(|| {
            unsupported(
                i,
                format!("{what} has no plain run at {start}; edit it in the full editor"),
            )
        })?;
        let rpr = look_beside(x.el, src);
        let run = format!("<{w}:r>{rpr}{}</{w}:r>", run_content(&w, "t", new_text));
        return Ok(Some(Splice::insert(at, run).into()));
    };
    let (first, last) = (&ps[affected.0], &ps[affected.1]);
    let mut markers = String::new();
    for x in &ps[affected.0..=affected.1] {
        match x.kind {
            PieceKind::Run => {}
            PieceKind::Marker => markers.push_str(x.el.outer(src)),
            PieceKind::Other => {
                return Err(unsupported(
                    i,
                    format!(
                        "{what} holds {} in that range; edit it in the full editor",
                        x.el.name
                    ),
                ))
            }
        }
    }
    let rpr = |x: &Piece| {
        x.el.child("rPr")
            .map(|e| e.outer(src).to_string())
            .unwrap_or_default()
    };
    let prefix: String = first.text[..start.saturating_sub(first.start).min(first.text.len())]
        .iter()
        .collect();
    let suffix: String = last.text[end.saturating_sub(last.start).min(last.text.len())..]
        .iter()
        .collect();
    let out = if affected.0 == affected.1 {
        run_xml(
            first.el,
            &w,
            "t",
            &rpr(first),
            &format!("{prefix}{new_text}{suffix}"),
        )
    } else {
        format!(
            "{}{markers}{}",
            run_xml(
                first.el,
                &w,
                "t",
                &rpr(first),
                &format!("{prefix}{new_text}")
            ),
            run_xml(last.el, &w, "t", &rpr(last), &suffix)
        )
    };
    Ok(Some(
        Splice::replace(first.el.start, last.el.end, out).into(),
    ))
}

/// Table `k`'s cell `row`/`col`, as `(table, cell)`, checked against the
/// cell's hash. Refused when the table sits in a guarded content control,
/// rows or cells are wrapped (content controls, custom XML), the cell or
/// its row holds tracked changes (unless `tracked` says the edit leaves
/// them be), the cell continues a vertical merge, or the cell holds
/// anything but paragraphs and zero-width markers.
pub(super) fn table_cell<'d>(
    i: usize,
    doc: &'d Document,
    k: usize,
    (row, col): (usize, usize),
    expected_hash: Option<&str>,
    tracked: bool,
) -> Result<(&'d Element, &'d Element), PatchError> {
    let src = &doc.src;
    let blocks = docx::body_blocks_guarded(docx::body(doc)?);
    let (tbl, guard) = blocks
        .get(k)
        .copied()
        .ok_or_else(|| precondition(i, format!("block {k} does not exist")))?;
    if tbl.local_name() != "tbl" {
        return Err(precondition(
            i,
            format!("block {k} is a paragraph, not a table"),
        ));
    }
    if let Some(why) = guard {
        return Err(unsupported(i, format!("block {k} is inside {why}")));
    }
    let refuse =
        |why: String| unsupported(i, format!("table {k}: {why}; edit it in the full editor"));
    let marker = |e: &Element| MARKERS.contains(&e.local_name());
    let wrapped = tbl
        .elements()
        .any(|e| !marker(e) && !matches!(e.local_name(), "tblPr" | "tblGrid" | "tr"))
        || tbl.children_named("tr").any(|tr| {
            tr.elements()
                .any(|e| !marker(e) && !matches!(e.local_name(), "trPr" | "tblPrEx" | "tc"))
        });
    if wrapped {
        return Err(refuse("rows or cells sit in content controls".into()));
    }
    let tr = tbl
        .children_named("tr")
        .nth(row)
        .ok_or_else(|| precondition(i, format!("table {k} has no cell {row}/{col}")))?;
    let tc = tr
        .children_named("tc")
        .nth(col)
        .ok_or_else(|| precondition(i, format!("table {k} has no cell {row}/{col}")))?;
    check_hash(i, expected_hash, &sha256_str(tc.outer(src)))?;
    // Tracked revisions on the cell, its row or its paragraphs would be
    // copied onto every new line (duplicate revision ids) or dropped.
    let holds = !tracked
        && tr
            .child("trPr")
            .into_iter()
            .chain(tc.child("tcPr"))
            .chain(std::iter::once(tc))
            .flat_map(|e| e.descendants())
            .any(|e| {
                matches!(
                    e.local_name(),
                    "ins"
                        | "del"
                        | "moveFrom"
                        | "moveTo"
                        | "pPrChange"
                        | "rPrChange"
                        | "tcPrChange"
                        | "trPrChange"
                        | "cellIns"
                        | "cellDel"
                        | "cellMerge"
                )
            });
    if holds {
        return Err(refuse("the cell holds tracked changes".into()));
    }
    // A vertically merged continuation shows the merge's first cell: text
    // written here would be hidden.
    if tc
        .path(&["tcPr", "vMerge"])
        .is_some_and(|v| v.attr_prefixed("val").is_none_or(|x| x == "continue"))
    {
        return Err(refuse(
            "the cell continues a vertical merge; edit the merge's first cell".into(),
        ));
    }
    if let Some(e) = tc
        .elements()
        .find(|e| !marker(e) && !matches!(e.local_name(), "tcPr" | "p"))
    {
        return Err(refuse(format!("the cell holds {}", e.name)));
    }
    Ok((tbl, tc))
}

/// The pieces a range touches, as (first, last) indexes: every piece with
/// text inside it, or for an insertion the run it continues.
pub(super) fn affected_range(ps: &[Piece], start: usize, end: usize) -> Option<(usize, usize)> {
    if start == end {
        // Continue the run that ends at (or holds) the position, else start
        // the one that begins there.
        let k = ps
            .iter()
            .position(|x| x.kind == PieceKind::Run && x.start < start && start <= x.end())
            .or_else(|| {
                ps.iter().position(|x| {
                    x.kind == PieceKind::Run && x.start == start && !x.text.is_empty()
                })
            })?;
        return Some((k, k));
    }
    let hit: Vec<usize> = ps
        .iter()
        .enumerate()
        .filter(|(_, x)| !x.text.is_empty() && x.start < end && x.end() > start)
        .map(|(k, _)| k)
        .collect();
    Some((*hit.first()?, *hit.last()?))
}

/// Paragraph property edits: what to remove and add. Spacing and indents
/// keep the attributes the change does not set.
fn paragraph_props(
    w: &str,
    c: &ParagraphChange,
    existing: Option<(&Element, &str)>,
) -> (Vec<&'static str>, Vec<(&'static str, String)>) {
    let mut remove = Vec::new();
    let mut add = Vec::new();
    let own = |name: &str| existing.and_then(|(p, _)| p.child(name));
    if let Some(l) = c.line_spacing {
        let line = ((l * 240.0).round() as i64).to_string();
        let set = [
            (format!("{w}:line"), line),
            (format!("{w}:lineRule"), "auto".to_string()),
        ];
        let set: Vec<(&str, &str)> = set.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        remove.push("spacing");
        add.push((
            "spacing",
            match own("spacing") {
                Some(e) => e.rebuild_start_tag(&set, &[], true),
                None => format!(
                    "<{w}:spacing {w}:line=\"{}\" {w}:lineRule=\"auto\"/>",
                    set[0].1
                ),
            },
        ));
    }
    if let Some(pt) = c.indent_left_pt {
        let left = ((pt * 20.0).round() as i64).to_string();
        let attr = format!("{w}:left");
        // `w:start` (the newer name of `w:left`) and the character-unit
        // forms would win over it.
        let drop: Vec<String> = ["start", "leftChars", "startChars"]
            .iter()
            .map(|a| format!("{w}:{a}"))
            .collect();
        let drop: Vec<&str> = drop.iter().map(String::as_str).collect();
        remove.push("ind");
        add.push((
            "ind",
            match own("ind") {
                Some(e) => e.rebuild_start_tag(&[(attr.as_str(), left.as_str())], &drop, true),
                None => format!("<{w}:ind {w}:left=\"{left}\"/>"),
            },
        ));
    }
    if let Some(id) = c.style_id {
        remove.push("pStyle");
        if !id.is_empty() {
            add.push((
                "pStyle",
                format!("<{w}:pStyle {w}:val=\"{}\"/>", escape_attr(id)),
            ));
        }
    }
    if let Some(a) = c.alignment {
        remove.push("jc");
        let v = match a {
            Alignment::Left => "left",
            Alignment::Center => "center",
            Alignment::Right => "right",
            Alignment::Justify => "both",
        };
        add.push(("jc", format!("<{w}:jc {w}:val=\"{v}\"/>")));
    }
    if let Some(b) = c.bidi {
        remove.push("bidi");
        add.push((
            "bidi",
            if b {
                format!("<{w}:bidi/>")
            } else {
                format!("<{w}:bidi {w}:val=\"0\"/>")
            },
        ));
    }
    if let Some(n) = c.numbering {
        remove.push("numPr");
        add.push((
            "numPr",
            format!(
                "<{w}:numPr><{w}:ilvl {w}:val=\"{}\"/><{w}:numId {w}:val=\"{}\"/></{w}:numPr>",
                n.level, n.num_id
            ),
        ));
    }
    (remove, add)
}

/// Insert as the paragraph's first child (rebuilding a self-closing one).
fn insert_first(p: &Element, xml: String) -> Splice {
    if p.self_closing {
        Splice::replace(
            p.start,
            p.end,
            format!("{}{xml}</{}>", p.rebuild_start_tag(&[], &[], false), p.name),
        )
    } else {
        Splice::insert(p.open_end, xml)
    }
}

/// Insert content at the end of a paragraph.
fn insert_into_paragraph(p: &Element, xml: String) -> Splice {
    if p.self_closing {
        Splice::replace(
            p.start,
            p.end,
            format!("{}{xml}</{}>", p.rebuild_start_tag(&[], &[], false), p.name),
        )
    } else {
        Splice::insert(p.close_start, xml)
    }
}

// -- hyperlinks ------------------------------------------------------------

/// The longest link address taken, in bytes.
pub(crate) const MAX_URL_BYTES: usize = 8192;

/// The relationships namespaces (transitional, strict) and the strict
/// WordprocessingML namespace's start.
const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const REL_NS_STRICT: &str = "http://purl.oclc.org/ooxml/officeDocument/relationships";
const STRICT_NS_START: &str = "http://purl.oclc.org/ooxml/";

/// Character styles a link's runs carry for its look, dropped when the
/// link is removed.
const LINK_STYLES: [&str; 2] = ["Hyperlink", "FollowedHyperlink"];

/// A link address: `https://`, `http://` (with a host) or `mailto:` (with
/// an address), with no spaces, control or invisible direction characters.
pub(crate) fn check_url(i: usize, url: &str) -> Result<(), PatchError> {
    if url.trim().is_empty() {
        return Err(invalid(i, "the link address is empty"));
    }
    if url.len() > MAX_URL_BYTES {
        return Err(invalid(
            i,
            format!("the link address is longer than {MAX_URL_BYTES} bytes"),
        ));
    }
    let hidden = |c: char| {
        c.is_whitespace()
            || c.is_control()
            || matches!(
                c,
                '\u{00AD}'
                    | '\u{061C}'
                    | '\u{180E}'
                    | '\u{200B}'..='\u{200F}'
                    | '\u{202A}'..='\u{202E}'
                    | '\u{2060}'..='\u{206F}'
                    | '\u{FEFF}'
                    | '\u{E0000}'..='\u{E007F}'
            )
    };
    if url.chars().any(hidden) || !crate::xml::is_xml_safe(url) {
        return Err(invalid(
            i,
            "the link address holds spaces, control or invisible characters (encode them)",
        ));
    }
    let lower = url.to_ascii_lowercase();
    let host = ["https://", "http://"]
        .iter()
        .find_map(|s| lower.strip_prefix(s))
        .map(|rest| rest.split(['/', '?', '#']).next().unwrap_or(""));
    match host {
        Some(h) if h.is_empty() || h.starts_with('@') || h.contains('\\') => Err(invalid(
            i,
            format!("the link address {:?} has no host", Quoted(url)),
        )),
        Some(_) => Ok(()),
        None => match lower.strip_prefix("mailto:") {
            Some(rest) if !rest.is_empty() => Ok(()),
            Some(_) => Err(invalid(i, "the mailto: link has no address")),
            None => Err(invalid(
                i,
                "links may only be https://, http:// or mailto: addresses",
            )),
        },
    }
}

/// Why a piece may not be linked or sit inside a new link.
fn link_hazard(x: &Piece) -> String {
    if x.opened {
        return "a field's result".into();
    }
    let has = |names: &[&str]| {
        x.el.descendants()
            .iter()
            .any(|e| names.contains(&e.local_name()))
    };
    match x.el.local_name() {
        "hyperlink" => "a link (remove it first)".into(),
        "fldSimple" => "a field".into(),
        "ins" | "del" | "moveFrom" | "moveTo" => "a tracked change".into(),
        "r" if has(&["fldChar", "instrText"]) => "a field".into(),
        "r" if has(&["drawing", "pict", "object"]) => "an object".into(),
        "r" if docx::has_tracked_run_formatting(x.el) => "a tracked formatting change".into(),
        "r" if has(&["footnoteReference", "endnoteReference", "commentReference"]) => {
            "a note or comment reference".into()
        }
        _ => x.el.name.clone(),
    }
}

impl Patcher {
    /// Link the characters `start..end` of a paragraph to `url`: the runs
    /// are split at the edges and wrapped in a `w:hyperlink`, keeping their
    /// formatting and the markers between them.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn docx_set_hyperlink(
        &mut self,
        i: usize,
        k: usize,
        para_id: Option<&str>,
        (start, end): (usize, usize),
        expect_text: &str,
        url: &str,
        expected_hash: Option<&str>,
    ) -> Result<(), PatchError> {
        check_url(i, url)?;
        if start >= end {
            return Err(invalid(
                i,
                format!("range {start}..{end} is empty or runs backwards"),
            ));
        }
        let loaded = docx::load_document(&self.work)?;
        let doc = &loaded.doc;
        let src = &doc.src;
        let p = self.paragraph(i, doc, k, para_id, expected_hash)?;
        let w = w_prefix(i, p)?;
        let ps = pieces(p, field_depth_before(doc, p));
        let total: usize = ps.iter().map(|x| x.text.len()).sum();
        if end > total {
            return Err(precondition(
                i,
                format!("range {start}..{end} is outside block {k}'s {total} characters"),
            ));
        }
        let have: String = ps
            .iter()
            .flat_map(|x| x.text.iter().copied())
            .skip(start)
            .take(end - start)
            .collect();
        if have != expect_text {
            return Err(precondition(
                i,
                format!(
                    "block {k} reads {:?} at {start}..{end}, expected {:?}",
                    Quoted(&have),
                    Quoted(expect_text)
                ),
            ));
        }
        let (a, b) = affected_range(&ps, start, end)
            .ok_or_else(|| precondition(i, format!("block {k} has no text at {start}..{end}")))?;
        if let Some(x) = ps[a..=b].iter().find(|x| x.kind == PieceKind::Other) {
            return Err(unsupported(
                i,
                format!(
                    "block {k} holds {} in {start}..{end}; edit it in the full editor",
                    link_hazard(x)
                ),
            ));
        }
        let prefix = rel_prefix(&doc.root);
        let rid = self.hyperlink_relationship(&loaded.main, url)?;
        let styled = self.hyperlink_style(&loaded.main)?;
        let keep = |x: &Piece| {
            x.el.child("rPr")
                .map(|e| e.outer(src).to_string())
                .unwrap_or_default()
        };
        let linked = |x: &Piece| match x.el.child("rPr") {
            _ if !styled => keep(x),
            Some(r) if r.child("rStyle").is_some() => keep(x),
            Some(r) => rebuild_children(
                r,
                src,
                &RPR_ORDER,
                &[],
                vec![("rStyle", format!("<{w}:rStyle {w}:val=\"Hyperlink\"/>"))],
            ),
            None => format!("<{w}:rPr><{w}:rStyle {w}:val=\"Hyperlink\"/></{w}:rPr>"),
        };
        let (mut before, mut inner, mut after) = (String::new(), String::new(), String::new());
        for x in &ps[a..=b] {
            if x.kind != PieceKind::Run || x.text.is_empty() {
                inner.push_str(x.el.outer(src));
                continue;
            }
            let lo = start.saturating_sub(x.start).min(x.text.len());
            let hi = end.saturating_sub(x.start).min(x.text.len());
            let part = |from: usize, to: usize| -> String { x.text[from..to].iter().collect() };
            before.push_str(&run_xml(x.el, &w, "t", &keep(x), &part(0, lo)));
            inner.push_str(&run_xml(x.el, &w, "t", &linked(x), &part(lo, hi)));
            after.push_str(&run_xml(x.el, &w, "t", &keep(x), &part(hi, x.text.len())));
        }
        let (r, ns_edit) = match prefix {
            RelPrefix::Bound(r) => (r, None),
            RelPrefix::Declare(r, uri) => {
                let attr = format!("xmlns:{r}");
                let tag =
                    doc.root
                        .rebuild_start_tag(&[(attr.as_str(), uri)], &[], doc.root.self_closing);
                (
                    r,
                    Some(Splice::replace(doc.root.start, doc.root.open_end, tag)),
                )
            }
        };
        let link = format!(
            "{before}<{w}:hyperlink {r}:id=\"{}\" {w}:history=\"1\">{inner}</{w}:hyperlink>{after}",
            escape_attr(&rid)
        );
        let mut edits = vec![Splice::replace(ps[a].el.start, ps[b].el.end, link)];
        edits.extend(ns_edit);
        let bytes = doc.splice(edits)?;
        self.set_part(&loaded.main, bytes)?;
        self.mark_block(k);
        Ok(())
    }

    /// Unwrap the one link a paragraph's `start..end` touches (the one
    /// holding the caret when `start == end`) back into plain runs, keeping
    /// their text, formatting (but the link character style) and markers,
    /// and drop its relationship when nothing else uses it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn docx_remove_hyperlink(
        &mut self,
        i: usize,
        k: usize,
        para_id: Option<&str>,
        (start, end): (usize, usize),
        expect_text: Option<&str>,
        expected_hash: Option<&str>,
    ) -> Result<(), PatchError> {
        if start > end {
            return Err(invalid(i, format!("range {start}..{end} runs backwards")));
        }
        let loaded = docx::load_document(&self.work)?;
        let doc = &loaded.doc;
        let src = &doc.src;
        let p = self.paragraph(i, doc, k, para_id, expected_hash)?;
        let ps = pieces(p, field_depth_before(doc, p));
        let total: usize = ps.iter().map(|x| x.text.len()).sum();
        if end > total {
            return Err(precondition(
                i,
                format!("range {start}..{end} is outside block {k}'s {total} characters"),
            ));
        }
        if let Some(want) = expect_text {
            let have: String = ps
                .iter()
                .flat_map(|x| x.text.iter().copied())
                .skip(start)
                .take(end - start)
                .collect();
            if have != want {
                return Err(precondition(
                    i,
                    format!(
                        "block {k} reads {:?} at {start}..{end}, expected {:?}",
                        Quoted(&have),
                        Quoted(want)
                    ),
                ));
            }
        }
        let touched = |x: &&Piece| {
            !x.text.is_empty()
                && if start < end {
                    x.start < end && x.end() > start
                } else {
                    x.start <= start && start <= x.end()
                }
        };
        let links: Vec<&Piece> = ps
            .iter()
            .filter(|x| x.el.local_name() == "hyperlink")
            .filter(touched)
            .collect();
        let h = match links.as_slice() {
            [] => {
                // A link wrapped in a revision, content control, smart tag
                // or field is there, just not this op's to unwrap.
                if let Some(w) = ps.iter().filter(touched).find(|x| {
                    x.el.local_name() != "hyperlink"
                        && x.el.descendants_named("hyperlink").next().is_some()
                }) {
                    return Err(unsupported(
                        i,
                        format!(
                            "block {k}: the link is inside <{}>; edit it in the full editor",
                            w.el.name
                        ),
                    ));
                }
                return Err(precondition(
                    i,
                    format!("block {k} has no link at {start}..{end}"),
                ));
            }
            [h] => *h,
            // A caret on the edge between two links: the one it ends.
            [a, b] if start == end && a.end() == start && b.start == start => *a,
            many => {
                return Err(invalid(
                    i,
                    format!(
                        "range {start}..{end} touches {} links; remove one at a time",
                        many.len()
                    ),
                ))
            }
        };
        if h.opened {
            return Err(unsupported(
                i,
                format!("block {k}: the link is part of a field's result (a table of contents?); edit it in the full editor"),
            ));
        }
        let mut inner = String::new();
        for c in h.el.elements() {
            if MARKERS.contains(&c.local_name()) {
                inner.push_str(c.outer(src));
                continue;
            }
            if !is_plain_run(c) {
                return Err(unsupported(
                    i,
                    format!(
                        "block {k}: the link holds {}; edit it in the full editor",
                        c.name
                    ),
                ));
            }
            inner.push_str(&without_link_style(c, src));
        }
        let rid = h.el.attr_prefixed("id").map(str::to_string);
        let bytes = doc.splice(vec![Splice::replace(h.el.start, h.el.end, inner)])?;
        self.set_part(&loaded.main, bytes)?;
        if let Some(rid) = rid {
            self.prune_hyperlink_relationship(&loaded.main, &rid)?;
        }
        self.mark_block(k);
        Ok(())
    }

    /// The id of an external hyperlink relationship of `main` to `url`: an
    /// existing one, or a new one.
    fn hyperlink_relationship(&mut self, main: &str, url: &str) -> Result<String, PatchError> {
        let rels = self.work.rels_for(main)?;
        if let Some(r) = rels
            .iter()
            .find(|r| r.external && r.rel_type.ends_with("/hyperlink") && r.target == url)
        {
            return Ok(r.id.clone());
        }
        let base = util::rel_base_of(rels.into_iter().map(|r| r.rel_type));
        self.add_external_relationship(main, &format!("{base}/hyperlink"), url)
    }

    /// Drop `main`'s hyperlink relationship `rid` when no attribute of the
    /// part names it any more.
    fn prune_hyperlink_relationship(&mut self, main: &str, rid: &str) -> Result<(), PatchError> {
        let doc = self.work.xml(main)?;
        let used = std::iter::once(&doc.root)
            .chain(doc.root.descendants())
            .flat_map(|e| e.attrs.iter())
            .any(|a| a.name.contains(':') && !a.name.starts_with("xmlns") && a.value() == rid);
        if used {
            return Ok(());
        }
        let rels_name = crate::package::rels_part_name(main);
        let Some(rels) = self.work.xml_opt(&rels_name)? else {
            return Ok(());
        };
        let edits: Vec<Splice> = rels
            .root
            .children_named("Relationship")
            .filter(|r| {
                r.attr("Id") == Some(rid)
                    && r.attr("Type").is_some_and(|t| t.ends_with("/hyperlink"))
            })
            .map(|r| Splice::replace(r.start, r.end, ""))
            .collect();
        if !edits.is_empty() {
            let bytes = rels.splice(edits)?;
            self.set_part(&rels_name, bytes)?;
        }
        Ok(())
    }

    /// Make sure the document's styles define the `Hyperlink` character
    /// style (adding Word's when missing); whether links can use it.
    fn hyperlink_style(&mut self, main: &str) -> Result<bool, PatchError> {
        let rels = self.work.rels_for(main)?;
        let Some(part) = rels
            .iter()
            .find(|r| r.rel_type.ends_with("/styles") && !r.external)
            .map(|r| r.target.clone())
        else {
            return Ok(false);
        };
        let Some(styles) = self.work.xml_opt(&part)? else {
            return Ok(false);
        };
        if let Some(st) = styles
            .root
            .children_named("style")
            .find(|s| s.attr_prefixed("styleId") == Some("Hyperlink"))
        {
            return Ok(st.attr_prefixed("type") == Some("character"));
        }
        let Some(w) = styles.root.prefix().map(str::to_string) else {
            return Ok(false);
        };
        let style = format!(
            "<{w}:style {w}:type=\"character\" {w}:styleId=\"Hyperlink\"><{w}:name {w}:val=\"Hyperlink\"/><{w}:uiPriority {w}:val=\"99\"/><{w}:unhideWhenUsed/><{w}:rPr><{w}:color {w}:val=\"0563C1\" {w}:themeColor=\"hyperlink\"/><{w}:u {w}:val=\"single\"/></{w}:rPr></{w}:style>"
        );
        let root = &styles.root;
        let edit = if root.self_closing {
            Splice::replace(
                root.start,
                root.end,
                format!(
                    "{}{style}</{}>",
                    root.rebuild_start_tag(&[], &[], false),
                    root.name
                ),
            )
        } else {
            Splice::insert(root.close_start, style)
        };
        let bytes = styles.splice(vec![edit])?;
        self.set_part(&part, bytes)?;
        Ok(true)
    }
}

/// How a new `r:id` gets its prefix.
enum RelPrefix<'a> {
    /// Already bound on the root.
    Bound(String),
    /// To declare on the root, bound to this namespace.
    Declare(String, &'a str),
}

/// The prefix the document's root binds to the relationships namespace
/// (strict for a strict document), or a free one to declare.
fn rel_prefix(root: &Element) -> RelPrefix<'static> {
    let strict = root
        .prefix()
        .and_then(|p| root.attr(&format!("xmlns:{p}")))
        .is_some_and(|ns| ns.starts_with(STRICT_NS_START));
    let uri = if strict { REL_NS_STRICT } else { REL_NS };
    if let Some(p) = util::prefix_for(root, uri) {
        return RelPrefix::Bound(p);
    }
    let free = |p: &str| root.attr(&format!("xmlns:{p}")).is_none();
    let p = std::iter::once("r".to_string())
        .chain((1..).map(|n| format!("r{n}")))
        .find(|p| free(p))
        .expect("some prefix is free");
    RelPrefix::Declare(p, uri)
}

/// A run as written, less a link character style in its `w:rPr` (and the
/// `w:rPr` itself when that was all it held).
fn without_link_style(r: &Element, src: &str) -> String {
    let Some(rpr) = r.child("rPr") else {
        return r.outer(src).to_string();
    };
    let linked = rpr
        .child("rStyle")
        .and_then(|s| s.attr_prefixed("val"))
        .is_some_and(|v| LINK_STYLES.contains(&v));
    if !linked {
        return r.outer(src).to_string();
    }
    let kept = rebuild_children(rpr, src, &RPR_ORDER, &["rStyle"], Vec::new());
    let kept = if rpr.elements().count() == 1 && rpr.attrs.is_empty() {
        String::new()
    } else {
        kept
    };
    format!("{}{kept}{}", &src[r.start..rpr.start], &src[rpr.end..r.end])
}
