//! Tracked changes: accepting and rejecting revisions, turning tracking on
//! and off, and writing edits as revisions.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::docx::{self, is_history, revision_kind, RevisionKind, MAX_OPEN_MOVES};
use crate::xml::{escape_attr, Document, Element, Splice};

use super::docx_ops::{
    affected_range, check_range, field_depth_before, link_holding, pieces, run_content, run_xml,
    w_prefix, Piece, PieceKind, MARKERS, PPR_ORDER, RPR_ORDER,
};
use super::docx_table_ops::grid_cells;
use super::util::{rebuild_children, rel_base_of, Quoted};
use super::{check_text, invalid, precondition, unsupported, PatchError, Patcher};

/// A paragraph mark's own revisions, which come first in its `w:rPr`.
const MARK_REVISIONS: [&str; 4] = ["ins", "del", "moveFrom", "moveTo"];
const MOVE_RANGES: [&str; 4] = [
    "moveFromRangeStart",
    "moveFromRangeEnd",
    "moveToRangeStart",
    "moveToRangeEnd",
];

/// Whether an element marks an end of a range, or a point: no text, and
/// allowed between paragraphs as well as in one.
fn is_marker(name: &str) -> bool {
    MARKERS.contains(&name) || MOVE_RANGES.contains(&name)
}

/// `e` as written under another local name (`w:t` as `w:delText`).
fn renamed(e: &Element, local: &str, src: &str) -> String {
    let name = e.qualify(local);
    let after = e.start + 1 + e.name.len();
    if e.self_closing {
        return format!("<{name}{}", &src[after..e.end]);
    }
    format!(
        "<{name}{}</{name}{}",
        &src[after..e.close_start],
        &src[e.close_start + 2 + e.name.len()..e.end]
    )
}

// -- writing revisions --------------------------------------------------------

/// How an edit is recorded, as a patch gives it.
#[derive(Clone, Copy)]
pub(super) struct Tracking<'a> {
    pub on: bool,
    pub author: Option<&'a str>,
    pub date: Option<&'a str>,
}

/// Free `w:id`s: one past the highest, or the lowest unused once that is
/// past what Word reads.
pub(super) struct Ids {
    used: HashSet<i64>,
    next: i64,
}

impl Ids {
    pub(super) fn of<'a>(docs: impl IntoIterator<Item = &'a Document>) -> Self {
        let used: HashSet<i64> = docs
            .into_iter()
            .flat_map(|d| d.root.descendants())
            .flat_map(|e| &e.attrs)
            .filter(|a| a.name.ends_with(":id"))
            .filter_map(|a| a.value().trim().parse().ok())
            .collect();
        let next = used.iter().max().map_or(1, |m| m.saturating_add(1).max(1));
        Ids { used, next }
    }

    pub(super) fn take(&mut self) -> i64 {
        if self.next > i64::from(i32::MAX) {
            self.next = 1;
        }
        while !self.used.insert(self.next) {
            self.next += 1;
        }
        self.next
    }
}

/// An author as Word takes one.
pub(super) fn check_author(i: usize, author: &str) -> Result<(), PatchError> {
    if author.trim().is_empty() {
        return Err(invalid(i, "the author is empty"));
    }
    check_text(i, "author", author, 255)
}

/// An `xsd:dateTime`: Word calls a document with any other date corrupt.
pub(super) fn check_date(i: usize, date: &str) -> Result<(), PatchError> {
    let b = date.as_bytes();
    let num = |from: usize, to: usize| -> Option<u32> {
        let s = b.get(from..to)?;
        s.iter()
            .all(u8::is_ascii_digit)
            .then(|| s.iter().fold(0, |n, d| n * 10 + u32::from(d - b'0')))
    };
    let clock = |at: usize, most: u32| {
        num(at, at + 2).is_some_and(|h| h <= most)
            && b.get(at + 2) == Some(&b':')
            && num(at + 3, at + 5).is_some_and(|m| m < 60)
    };
    let days = |y: u32, m: u32| match m {
        2 if y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400)) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    let day = matches!((num(0, 4), num(5, 7), num(8, 10)), (Some(y), Some(m), Some(d))
        if y > 0 && (1..=12).contains(&m) && (1..=days(y, m)).contains(&d));
    let time = clock(11, 23) && num(17, 19).is_some_and(|s| s < 60);
    let marks = [(4, b'-'), (7, b'-'), (10, b'T'), (16, b':')]
        .iter()
        .all(|(at, c)| b.get(*at) == Some(c));
    let mut rest = b.get(19..).unwrap_or_default();
    let mut ok = day && time && marks;
    if let Some(f) = rest.strip_prefix(b".") {
        let n = f.iter().take_while(|c| c.is_ascii_digit()).count();
        ok &= (1..=9).contains(&n);
        rest = &f[n..];
    }
    ok &= match rest {
        b"" | b"Z" => true,
        // A zone is at most 14:00 from UTC.
        [b'+' | b'-', zone @ ..] => {
            zone.len() == 5 && clock(b.len() - 5, 14) && (zone[..2] != *b"14" || zone == b"14:00")
        }
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(invalid(
            i,
            format!("date must be like 2026-01-31T09:30:00Z, not {date:?}"),
        ))
    }
}

/// Writes revisions by one author.
pub(super) struct Track {
    w: String,
    author: String,
    who: String,
    ids: Ids,
}

impl Track {
    /// `inner` as a revision (`ins` or `del`); nothing for nothing.
    fn wrap(&mut self, name: &str, inner: &str) -> String {
        if inner.is_empty() {
            return String::new();
        }
        let w = &self.w;
        format!(
            "<{w}:{name} {w}:id=\"{}\"{}>{inner}</{w}:{name}>",
            self.ids.take(),
            self.who
        )
    }

    /// A paragraph mark's revision.
    pub(super) fn mark(&mut self, name: &str) -> String {
        let w = &self.w;
        format!("<{w}:{name} {w}:id=\"{}\"{}/>", self.ids.take(), self.who)
    }

    pub(super) fn insert(&mut self, runs: &str) -> String {
        self.wrap("ins", runs)
    }

    /// Whether revision `e` is by the same author.
    fn made(&self, e: &Element) -> bool {
        e.attr_prefixed("author") == Some(self.author.as_str())
    }
}

/// `p`'s properties with its mark a tracked insertion or deletion.
fn marked_ppr(p: &Element, src: &str, track: &mut Track, name: &'static str) -> String {
    let w = track.w.clone();
    let mark = track.mark(name);
    let ppr = p.child("pPr");
    let order: Vec<&str> = MARK_REVISIONS.into_iter().chain(RPR_ORDER).collect();
    let rpr = match ppr.and_then(|x| x.child("rPr")) {
        Some(r) => rebuild_children(r, src, &order, &[], vec![(name, mark)]),
        None => format!("<{w}:rPr>{mark}</{w}:rPr>"),
    };
    match ppr {
        Some(x) => rebuild_children(x, src, &PPR_ORDER, &["rPr"], vec![("rPr", rpr)]),
        None => format!("<{w}:pPr>{rpr}</{w}:pPr>"),
    }
}

/// What becomes of a paragraph's text: a span of it rewritten, or content
/// added at its end.
#[derive(Default)]
struct TextEdit {
    splice: Option<Splice>,
    append: String,
}

/// The splices giving paragraph `p` new properties and text.
fn paragraph_splices(p: &Element, ppr: Option<String>, text: TextEdit) -> Vec<Splice> {
    if p.self_closing {
        let ppr = ppr.unwrap_or_default();
        if ppr.is_empty() && text.append.is_empty() {
            return Vec::new();
        }
        let open = p.rebuild_start_tag(&[], &[], false);
        return vec![Splice::replace(
            p.start,
            p.end,
            format!("{open}{ppr}{}</{}>", text.append, p.name),
        )];
    }
    let mut out = Vec::new();
    if let Some(ppr) = ppr {
        out.push(match p.child("pPr") {
            Some(x) => Splice::replace(x.start, x.end, ppr),
            None => Splice::insert(p.open_end, ppr),
        });
    }
    out.extend(text.splice);
    if !text.append.is_empty() {
        out.push(Splice::insert(p.close_start, text.append));
    }
    out
}

/// Where text typed at `at` goes when its author struck words there, in a
/// link or at one's edge, so that a replacement withdrawn and typed again
/// lands where it was: after the paragraph's own words struck there, else in
/// the link, after its own. With the look of the first run struck. What
/// someone else struck says nothing of it: a link they took out stays out.
fn beside_struck(
    doc: &Document,
    ps: &[Piece],
    at: usize,
    track: &Track,
) -> Option<(usize, String)> {
    let struck = |ps: &[Piece], at: usize| {
        let d = ps
            .iter()
            .rfind(|d| d.start == at && d.el.local_name() == "del" && track.made(d.el))?;
        let rpr = d.el.child("r").and_then(|r| r.child("rPr"));
        let look = rpr.map(|r| super::outer_without(r, &doc.src, &["rPrChange"]));
        Some((d.el.end, look.unwrap_or_default()))
    };
    let mut links = ps
        .iter()
        .filter(|x| x.el.local_name() == "hyperlink" && !x.opened)
        .filter(|x| x.start <= at && at <= x.end())
        .peekable();
    links.peek()?;
    struck(ps, at).or_else(|| {
        links.find_map(|x| {
            let inner = pieces(x.el, field_depth_before(doc, x.el));
            struck(&inner, at - x.start)
        })
    })
}

/// Words being struck: what is written so far, each unbroken stretch of runs
/// one deletion.
#[derive(Default)]
struct Striking<'d> {
    out: String,
    open: String,
    /// The first run of the stretch open now.
    first: Option<&'d Element>,
    /// Where the last stretch closed ends in `out`, and its first run.
    last: Option<(usize, &'d Element)>,
}

impl<'d> Striking<'d> {
    /// Strike the characters `lo..hi` of run `x`, keeping those before; what
    /// is left after them.
    fn run(&mut self, x: &Piece<'d>, (lo, hi): (usize, usize), src: &str, w: &str) -> String {
        let look = x.el.child("rPr").map_or("", |r| r.outer(src));
        let part = |t: &str, from: usize, to: usize| {
            run_xml(
                x.el,
                w,
                t,
                look,
                &x.text[from..to].iter().collect::<String>(),
            )
        };
        self.out.push_str(&part("t", 0, lo));
        self.open.push_str(&part("delText", lo, hi));
        self.first.get_or_insert(x.el);
        part("t", hi, x.text.len())
    }

    fn close(&mut self, track: &mut Track) {
        if let Some(first) = self.first.take() {
            let struck = std::mem::take(&mut self.open);
            self.out.push_str(&track.wrap("del", &struck));
            self.last = Some((self.out.len(), first));
        }
    }

    fn keep(&mut self, xml: &str, track: &mut Track) {
        self.close(track);
        self.out.push_str(xml);
    }

    /// `text` put in after the last words struck, with their look.
    fn put(&mut self, text: &str, src: &str, track: &mut Track) {
        self.close(track);
        if let Some((at, like)) = self.last {
            let look = like.child("rPr").map_or("", |r| r.outer(src));
            let run = run_xml(like, &track.w, "t", look, text);
            self.out.insert_str(at, &track.insert(&run));
        }
    }
}

/// Link `x` with its characters `start..end` struck, and `put` after them.
fn struck_link(
    i: usize,
    what: &str,
    doc: &Document,
    x: &Piece,
    (start, end): (usize, usize),
    put: &str,
    track: &mut Track,
) -> Result<String, PatchError> {
    let src = doc.src.as_str();
    let w = track.w.clone();
    let mut to = Striking::default();
    for y in &pieces(x.el, field_depth_before(doc, x.el)) {
        if y.end() <= start || end <= y.start {
            to.keep(y.el.outer(src), track);
        } else if y.kind == PieceKind::Run && !y.text.is_empty() {
            let lo = start.saturating_sub(y.start);
            let hi = (end - y.start).min(y.text.len());
            let rest = to.run(y, (lo, hi), src, &w);
            if !rest.is_empty() {
                to.keep(&rest, track);
            }
        } else if y.text.is_empty() && !MARK_REVISIONS.contains(&y.el.local_name()) {
            to.keep(y.el.outer(src), track);
        } else {
            return Err(held(i, what, y));
        }
    }
    to.put(put, src, track);
    Ok(format!(
        "{}{}{}",
        &src[x.el.start..x.el.open_end],
        to.out,
        &src[x.el.close_start..x.el.end]
    ))
}

/// Why a range that takes in `x` is refused.
fn held(i: usize, what: &str, x: &Piece) -> PatchError {
    unsupported(
        i,
        format!(
            "{what} holds {} in that range; edit it in the full editor",
            x.el.name
        ),
    )
}

/// Replace characters `start..end` of `p` by tracked revisions: the old text
/// struck run by run (each keeping its formatting), then the new text,
/// formatted like the first run struck. Everything else in the range that
/// has no text (markers, comment references, pictures) stays; text that is
/// not in plain runs, other revisions among it, is refused.
///
/// `p` may be a link in a paragraph: an edit within one is made there. An
/// edit across a link strikes the words it takes of it, and the new text
/// goes after the paragraph's own words struck last.
#[allow(clippy::too_many_arguments)]
fn tracked_range(
    i: usize,
    what: &str,
    doc: &Document,
    p: &Element,
    (start, end): (usize, usize),
    expect_text: &str,
    new_text: &str,
    track: &mut Track,
) -> Result<TextEdit, PatchError> {
    let src = doc.src.as_str();
    let w = track.w.clone();
    let ps = pieces(p, field_depth_before(doc, p));
    let empty = check_range(i, what, &ps, (start, end), expect_text)? == 0;
    let mut edit = TextEdit::default();
    if expect_text == new_text {
        return Ok(edit);
    }
    if start == end {
        if let Some((at, look)) = beside_struck(doc, &ps, start, track) {
            let run = format!("<{w}:r>{look}{}</{w}:r>", run_content(&w, "t", new_text));
            edit.splice = Some(Splice::insert(at, track.insert(&run)));
            return Ok(edit);
        }
    }
    // Text put at a link's end goes in it only to carry on a word some of
    // which was put in there: withdrawn and typed again, nothing else would
    // say on which side of the edge it stood.
    let carried_on = |x: &&Piece| {
        let inner = pieces(x.el, field_depth_before(doc, x.el));
        let mut worded = inner.iter().filter(|y| !y.text.is_empty());
        // The first piece from the end that was put in, or starts the word.
        let last = worded.clone().next_back();
        last.is_some_and(|y| !y.opened)
            && worded
                .rfind(|y| {
                    y.el.local_name() == "ins" || !y.text.iter().all(|c| c.is_alphanumeric())
                })
                .is_some_and(|y| y.el.local_name() == "ins")
    };
    let within = link_holding(&ps, (start, end), new_text)
        .filter(|x| start < end || start < x.end() || carried_on(x));
    if let Some(x) = within {
        let range = (start - x.start, end - x.start);
        return tracked_range(i, what, doc, x.el, range, expect_text, new_text, track);
    }
    let rpr = |e: &Element| {
        e.child("rPr")
            .map(|r| r.outer(src).to_string())
            .unwrap_or_default()
    };
    if empty {
        // Formatted like the paragraph mark, whose own revisions are not the
        // text's.
        let drop = ["rPrChange", "ins", "del", "moveFrom", "moveTo"];
        let rpr = p
            .path(&["pPr", "rPr"])
            .map(|r| super::outer_without(r, src, &drop))
            .unwrap_or_default();
        edit.append = track.insert(&format!(
            "<{w}:r>{rpr}{}</{w}:r>",
            run_content(&w, "t", new_text)
        ));
        return Ok(edit);
    }
    let part = |x: &Piece, from: usize, to: usize| x.text[from..to].iter().collect::<String>();
    if start == end {
        let place = affected_range(&ps, start, end).map(|(k, _)| &ps[k]);
        let Some(x) = place else {
            // No plain run to continue: beside what ends or starts there.
            let edge = ps
                .iter()
                .filter(|x| !x.text.is_empty() && !x.opened)
                .find_map(|x| {
                    (x.end() == start)
                        .then_some((x, x.el.end))
                        .or((x.start == start).then_some((x, x.el.start)))
                });
            let (x, at) = edge.ok_or_else(|| {
                unsupported(
                    i,
                    format!("{what} has no plain run at {start}; edit it in the full editor"),
                )
            })?;
            let like =
                x.el.descendants()
                    .into_iter()
                    .rfind(|e| e.name == format!("{w}:r"))
                    .and_then(|r| r.child("rPr"))
                    .map(|r| super::outer_without(r, src, &["rPrChange"]))
                    .unwrap_or_default();
            let run = format!("<{w}:r>{like}{}</{w}:r>", run_content(&w, "t", new_text));
            edit.splice = Some(Splice::insert(at, track.insert(&run)));
            return Ok(edit);
        };
        let new = track.insert(&run_xml(x.el, &w, "t", &rpr(x.el), new_text));
        let at = start - x.start;
        edit.splice = Some(if at == 0 {
            Splice::insert(x.el.start, new)
        } else if at == x.text.len() {
            Splice::insert(x.el.end, new)
        } else {
            let keep = rpr(x.el);
            let (a, b) = (part(x, 0, at), part(x, at, x.text.len()));
            Splice::replace(
                x.el.start,
                x.el.end,
                format!(
                    "{}{new}{}",
                    run_xml(x.el, &w, "t", &keep, &a),
                    run_xml(x.el, &w, "t", &keep, &b)
                ),
            )
        });
        return Ok(edit);
    }
    let (a, b) = affected_range(&ps, start, end)
        .ok_or_else(|| precondition(i, format!("{what} has no text at {start}..{end}")))?;
    let range = &ps[a..=b];
    let links = range.iter().any(Piece::is_link);
    // New text goes in a link only where the edit is of links alone.
    let words = |x: &Piece| x.kind == PieceKind::Run && !x.text.is_empty();
    let mut in_link = if range.iter().any(words) {
        ""
    } else {
        new_text
    };
    let (mut to, mut tail) = (Striking::default(), String::new());
    for x in range {
        let lo = start.saturating_sub(x.start);
        let hi = (end - x.start).min(x.text.len());
        if words(x) {
            tail = to.run(x, (lo, hi), src, &w);
        } else if x.text.is_empty() && !MARK_REVISIONS.contains(&x.el.local_name()) {
            to.keep(x.el.outer(src), track);
        } else if x.is_link() {
            let put = std::mem::take(&mut in_link);
            to.keep(&struck_link(i, what, doc, x, (lo, hi), put, track)?, track);
        } else {
            return Err(held(i, what, x));
        }
    }
    let first = ps[a].el;
    if !links {
        to.close(track);
        let new = run_xml(first, &w, "t", &rpr(first), new_text);
        to.out.push_str(&track.insert(&new));
    } else if range.iter().any(words) {
        to.put(new_text, src, track);
    }
    let mut out = to.out;
    out.push_str(&tail);
    edit.splice = Some(Splice::replace(first.start, ps[b].el.end, out));
    Ok(edit)
}

/// Strike the runs in `e` (a paragraph, or a link or insertion in one), each
/// unbroken stretch as one deletion. Comment references stay, so the comment
/// does too.
fn strike(
    i: usize,
    k: usize,
    e: &Element,
    src: &str,
    track: &mut Track,
    out: &mut Vec<Splice>,
) -> Result<(), PatchError> {
    let mut open: Option<(usize, usize, String)> = None;
    let close = |open: &mut Option<(usize, usize, String)>, track: &mut Track| {
        open.take()
            .map(|(from, to, runs)| Splice::replace(from, to, track.wrap("del", &runs)))
    };
    for c in e.elements() {
        let name = c.local_name();
        let struck = name == "r"
            && c.elements().any(|x| {
                !matches!(
                    x.local_name(),
                    "rPr" | "commentReference" | "annotationRef" | "lastRenderedPageBreak"
                )
            });
        if struck {
            let mut run = String::new();
            let mut cur = c.start;
            for x in c.elements() {
                let to = match x.local_name() {
                    "t" => "delText",
                    "instrText" => "delInstrText",
                    _ => continue,
                };
                run.push_str(&src[cur..x.start]);
                run.push_str(&renamed(x, to, src));
                cur = x.end;
            }
            run.push_str(&src[cur..c.end]);
            let at = open.get_or_insert((c.start, c.end, String::new()));
            at.1 = c.end;
            at.2.push_str(&run);
            continue;
        }
        out.extend(close(&mut open, track));
        match name {
            "pPr" | "r" | "del" | "moveFrom" => {}
            n if MARKERS.contains(&n) => {}
            "hyperlink" | "smartTag" | "ins" | "moveTo" => strike(i, k, c, src, track, out)?,
            _ => {
                return Err(unsupported(
                    i,
                    format!("block {k} holds {}; delete it in the full editor", c.name),
                ))
            }
        }
    }
    out.extend(close(&mut open, track));
    Ok(())
}

impl Patcher {
    /// The writer of an edit's revisions; `None` when it is not tracked.
    pub(super) fn track(
        &self,
        i: usize,
        doc: &Document,
        t: Tracking,
    ) -> Result<Option<Track>, PatchError> {
        if !t.on {
            if t.author.is_some() || t.date.is_some() {
                return Err(invalid(i, "author and date need track_changes: true"));
            }
            return Ok(None);
        }
        let author = t.author.unwrap_or("Pill");
        check_author(i, author)?;
        let w = w_prefix(i, docx::body(doc)?)?;
        let mut who = format!(" {w}:author=\"{}\"", escape_attr(author));
        if let Some(date) = t.date {
            check_date(i, date)?;
            who.push_str(&format!(" {w}:date=\"{date}\""));
        }
        let main = self.work.require(crate::OfficeKind::Docx)?;
        let comments = docx::related(&self.work.rels_for(&main)?, "comments")
            .map(|p| self.work.xml_opt(&p))
            .transpose()?
            .flatten();
        Ok(Some(Track {
            w,
            author: author.to_string(),
            who,
            ids: Ids::of(std::iter::once(doc).chain(&comments)),
        }))
    }

    /// Replace `start..end` of paragraph `p` (in block `k`) by revisions.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn docx_track_range(
        &mut self,
        i: usize,
        k: usize,
        what: &str,
        loaded: &docx::LoadedDocument,
        p: &Element,
        range: (usize, usize),
        expect_text: &str,
        new_text: &str,
        track: &mut Track,
    ) -> Result<(), PatchError> {
        let doc = &loaded.doc;
        let edit = tracked_range(i, what, doc, p, range, expect_text, new_text, track)?;
        self.edit_blocks(loaded, k, paragraph_splices(p, None, edit))
    }

    /// Replace the whole text of a paragraph by revisions.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn docx_track_paragraph(
        &mut self,
        i: usize,
        k: usize,
        para_id: Option<&str>,
        expect_text: &str,
        new_text: &str,
        tracking: Tracking,
    ) -> Result<(), PatchError> {
        check_text(i, "new text", new_text, 1_000_000)?;
        let loaded = docx::load_document(&self.work)?;
        let Some(mut t) = self.track(i, &loaded.doc, tracking)? else {
            return Ok(());
        };
        let p = self.any_paragraph(i, &loaded.doc, k, para_id, None)?;
        let current = docx::paragraph_text(p);
        if current != expect_text {
            return Err(precondition(
                i,
                format!(
                    "block {k} reads {:?}, expected {:?}",
                    Quoted(&current),
                    Quoted(expect_text)
                ),
            ));
        }
        let all = (0, current.chars().count());
        let what = format!("block {k}");
        self.docx_track_range(i, k, &what, &loaded, p, all, &current, new_text, &mut t)
    }

    fn edit_blocks(
        &mut self,
        loaded: &docx::LoadedDocument,
        k: usize,
        edits: Vec<Splice>,
    ) -> Result<(), PatchError> {
        if edits.is_empty() {
            return Ok(());
        }
        let bytes = loaded.doc.splice(edits)?;
        self.set_part(&loaded.main, bytes)?;
        self.mark_block(k);
        Ok(())
    }

    /// Strike paragraph `p` and its mark: it stays until the deletion is
    /// accepted.
    pub(super) fn docx_track_delete(
        &mut self,
        i: usize,
        k: usize,
        loaded: &docx::LoadedDocument,
        p: &Element,
        track: &mut Track,
    ) -> Result<(), PatchError> {
        let src = loaded.doc.src.as_str();
        let refuse =
            |why: &str| unsupported(i, format!("block {k} {why}; delete it in the full editor"));
        if p.path(&["pPr", "sectPr"]).is_some() {
            return Err(refuse("ends a section"));
        }
        let fields: i32 = p.descendants_named("fldChar").map(field_step).sum();
        if fields != 0 || field_depth_before(&loaded.doc, p) != 0 {
            return Err(refuse("holds part of a field"));
        }
        let mut edits = Vec::new();
        strike(i, k, p, src, track, &mut edits)?;
        let gone = p
            .path(&["pPr", "rPr"])
            .is_some_and(|r| r.child("del").is_some() || r.child("moveFrom").is_some());
        if !gone {
            let ppr = marked_ppr(p, src, track, "del");
            edits.extend(paragraph_splices(p, Some(ppr), TextEdit::default()));
        }
        self.edit_blocks(loaded, k, edits)
    }

    /// Rewrite a table cell's paragraphs, one per line of `new_text`, by
    /// revisions. Between the last paragraph both have and the last one, the
    /// marks are what is inserted or deleted: a cell's last mark never is.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn docx_track_cell(
        &mut self,
        i: usize,
        k: usize,
        what: &str,
        loaded: &docx::LoadedDocument,
        tc: &Element,
        new_text: &str,
        track: &mut Track,
    ) -> Result<(), PatchError> {
        let doc = &loaded.doc;
        let src = doc.src.as_str();
        let paras: Vec<&Element> = tc.children_named("p").collect();
        let lines: Vec<&str> = new_text.split('\n').collect();
        let Some(first) = paras.first() else {
            return Err(unsupported(i, format!("{what} has no paragraph")));
        };
        let both = paras.len().min(lines.len());
        let mark = if lines.len() > paras.len() {
            "ins"
        } else {
            "del"
        };
        let mut edits = Vec::new();
        for (j, p) in paras.iter().enumerate() {
            let old = docx::paragraph_text(p);
            let new = lines.get(j).copied().unwrap_or_default();
            let what = format!("{what} paragraph {j}");
            let all = (0, old.chars().count());
            let text = tracked_range(i, &what, doc, p, all, &old, new, track)?;
            let turns = (both - 1..paras.len().max(lines.len()) - 1).contains(&j);
            if turns && docx::has_tracked_paragraph_mark(p) {
                return Err(unsupported(
                    i,
                    format!("{what} holds a tracked paragraph mark"),
                ));
            }
            let ppr = turns.then(|| marked_ppr(p, src, track, mark));
            edits.extend(paragraph_splices(p, ppr, text));
        }
        // Added lines, shaped like the cell's first paragraph.
        let w = track.w.clone();
        let mut added = String::new();
        let drop = ["rPr", "pPrChange", "sectPr"];
        let ppr = first
            .child("pPr")
            .map(|x| super::outer_without(x, src, &drop));
        let rpr = first
            .children_named("r")
            .next()
            .and_then(|r| r.child("rPr"))
            .map(|r| super::outer_without(r, src, &["rPrChange"]))
            .unwrap_or_default();
        for (j, line) in lines.iter().enumerate().skip(paras.len()) {
            let mut ppr = ppr.clone().unwrap_or_default();
            if j + 1 < lines.len() {
                let rpr = format!("<{w}:rPr>{}</{w}:rPr>", track.mark("ins"));
                let end = format!("</{w}:pPr>");
                ppr = match ppr.strip_suffix(end.as_str()) {
                    Some(open) => format!("{open}{rpr}{end}"),
                    None => format!("<{w}:pPr>{rpr}{end}"),
                };
            }
            let run = if line.is_empty() {
                String::new()
            } else {
                track.insert(&format!(
                    "<{w}:r>{rpr}{}</{w}:r>",
                    run_content(&w, "t", line)
                ))
            };
            added.push_str(&format!("<{w}:p>{ppr}{run}</{w}:p>"));
        }
        if !added.is_empty() {
            edits.push(Splice::insert(paras[paras.len() - 1].end, added));
        }
        self.edit_blocks(loaded, k, edits)
    }
}

fn field_step(f: &Element) -> i32 {
    match f.attr_prefixed("fldCharType") {
        Some("begin") => 1,
        Some("end") => -1,
        _ => 0,
    }
}

// -- accepting and rejecting --------------------------------------------------

/// Which revisions to settle, as a patch gives it.
#[derive(Clone, Copy)]
pub(super) struct Chosen<'a> {
    pub ids: Option<&'a [String]>,
    pub author: Option<&'a str>,
    pub all: bool,
}

/// A move's range: its markers' offsets, and how many of the moved pieces in
/// it there are and are settled.
struct MoveRange<'d> {
    from: bool,
    id: &'d str,
    name: &'d str,
    ours: bool,
    marks: Vec<usize>,
    pieces: usize,
    settled: usize,
}

/// The revisions of one part.
#[derive(Default)]
struct Scan<'d> {
    found: Vec<&'d Element>,
    ranges: Vec<MoveRange<'d>>,
    /// The ranges open where the scan is.
    open: Vec<usize>,
}

impl<'d> Scan<'d> {
    /// `whole` settles a range by who made it, even with nothing in it.
    fn read(
        &mut self,
        e: &'d Element,
        up: [&'d str; 2],
        whole: bool,
        picks: &dyn Fn(&Element) -> bool,
    ) {
        let up = [e.local_name(), up[0]];
        for c in e.elements() {
            let name = c.local_name();
            if MOVE_RANGES.contains(&name) {
                let from = name.starts_with("moveFrom");
                let id = c.attr_prefixed("id").unwrap_or_default();
                let start = name.ends_with("Start");
                let ranges = &mut self.ranges;
                let open = self
                    .open
                    .iter()
                    .rposition(|k| !start && ranges[*k].from == from && ranges[*k].id == id);
                if let Some(at) = open {
                    ranges[self.open.remove(at)].marks.push(c.start);
                    continue;
                }
                if start {
                    // Word opens one or two at a time.
                    if self.open.len() == MAX_OPEN_MOVES {
                        self.open.remove(0);
                    }
                    self.open.push(ranges.len());
                }
                ranges.push(MoveRange {
                    from,
                    id,
                    name: c.attr_prefixed("name").unwrap_or_default(),
                    ours: whole && picks(c),
                    marks: vec![c.start],
                    pieces: 0,
                    settled: 0,
                });
            }
            if let Some(kind) = revision_kind(c, up) {
                self.found.push(c);
                if matches!(kind, RevisionKind::MoveFrom | RevisionKind::MoveTo) {
                    let (from, picked) = (kind == RevisionKind::MoveFrom, picks(c));
                    for k in &self.open {
                        let r = &mut self.ranges[*k];
                        if r.from == from {
                            r.pieces += 1;
                            r.settled += usize::from(picked);
                        }
                    }
                }
            }
            if !is_history(name) {
                self.read(c, up, whole, picks);
            }
        }
    }

    /// The markers of the ranges with no moved piece left to settle.
    fn spent_ranges(&self) -> Vec<usize> {
        let done = |r: &MoveRange| r.settled == r.pieces && (r.pieces > 0 || r.ours);
        let names: HashSet<&str> = self
            .ranges
            .iter()
            .filter(|r| done(r) && !r.name.is_empty())
            .map(|r| r.name)
            .collect();
        self.ranges
            .iter()
            .filter(|r| done(r) || (r.pieces == 0 && names.contains(r.name)))
            .flat_map(|r| r.marks.iter().copied())
            .collect()
    }
}

/// Whether text is under a deletion that stays, one being undone, or none.
#[derive(Clone, Copy, PartialEq)]
enum Under {
    Nothing,
    Deletion,
    Undone,
}

/// What a paragraph still holds once its revisions are settled.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Holds {
    Nothing,
    /// Comment references alone.
    References,
    Content,
}

/// A paragraph as it will be written.
struct Para<'d> {
    open: String,
    ppr: String,
    /// The properties once its mark is gone: without what other revisions
    /// say of that mark. Given for one that joins the next.
    bare: Option<String>,
    body: String,
    /// The range markers of `body` alone: what may stand between blocks.
    /// Given for one that joins the next.
    marks: String,
    name: &'d str,
    start: usize,
    holds: Holds,
    /// Its mark goes: it joins the next paragraph.
    joins: bool,
    section: bool,
    /// What would be lost with its properties.
    keeps: Option<&'static str>,
}

struct Settler<'d> {
    i: usize,
    src: &'d str,
    accept: bool,
    /// The offsets of everything settled: revisions and move range markers.
    picked: BTreeSet<usize>,
    /// The paragraphs that go, by offset.
    gone: HashSet<usize>,
    /// Field characters removed: begins less ends.
    fields: i32,
    /// Leave out every revision of the paragraph mark being written.
    bare: bool,
}

impl<'d> Settler<'d> {
    fn refuse(&self, why: impl std::fmt::Display) -> PatchError {
        let verb = if self.accept { "accept" } else { "reject" };
        unsupported(self.i, format!("{why}; {verb} it in Word"))
    }

    fn picks(&self, e: &Element) -> bool {
        self.picked.contains(&e.start)
    }

    fn touches(&self, e: &Element) -> bool {
        self.picked.range(e.start..e.end).next().is_some()
    }

    /// Whether settling revision `e` takes away what it covers.
    fn takes(&self, e: &Element) -> bool {
        self.picks(e)
            && match e.local_name() {
                "ins" | "moveTo" | "cellIns" => !self.accept,
                "del" | "moveFrom" | "cellDel" => self.accept,
                _ => false,
            }
    }

    /// Whether a row or cell goes with the revision in its properties.
    fn unit_goes(&self, e: &Element) -> bool {
        let pr = match e.local_name() {
            "tr" => e.child("trPr"),
            "tc" => e.child("tcPr"),
            _ => None,
        };
        pr.is_some_and(|p| p.elements().any(|c| self.takes(c)))
    }

    /// Leave `e` out, but for the ends of ranges that go on outside it.
    fn remove(&mut self, e: &Element, out: &mut String) {
        self.fields += e.descendants_named("fldChar").map(field_step).sum::<i32>();
        self.half_ranges(e, out);
    }

    /// The ends of ranges (bookmarks, comments, permissions, moves) in `e`
    /// whose other end is outside it.
    fn half_ranges(&self, e: &Element, out: &mut String) {
        let mut ends: HashMap<(&str, &str), (i32, &Element)> = HashMap::new();
        let mut order = Vec::new();
        for d in e.descendants() {
            let name = d.local_name();
            let side = name
                .strip_suffix("Start")
                .map(|k| (k, 1))
                .or(name.strip_suffix("End").map(|k| (k, -1)));
            if let (Some((kind, step)), true, false) = (side, is_marker(name), self.picks(d)) {
                let key = (kind, d.attr_prefixed("id").unwrap_or_default());
                ends.entry(key).or_insert((0, d)).0 += step;
                order.push(key);
            }
        }
        for key in order {
            if let Some((n, d)) = ends.remove(&key) {
                if n != 0 {
                    out.push_str(d.outer(self.src));
                }
            }
        }
    }

    /// The range markers `e` leaves once settled, out of the runs, links and
    /// revisions around them.
    fn markers(&self, e: &Element, out: &mut String) {
        if self.takes(e) {
            self.half_ranges(e, out);
        } else if !is_marker(e.local_name()) {
            for c in e.elements() {
                self.markers(c, out);
            }
        } else if !self.picks(e) {
            out.push_str(e.outer(self.src));
        }
    }

    /// What `e`, in a paragraph, leaves in it.
    fn holds(&self, e: &Element) -> Holds {
        let most = |of: &mut dyn Iterator<Item = Holds>| {
            of.fold(Holds::Nothing, |a, b| if b > a { b } else { a })
        };
        match e.local_name() {
            _ if self.takes(e) => Holds::Nothing,
            "pPr" => Holds::Nothing,
            n if is_marker(n) => Holds::Nothing,
            "r" => most(&mut e.elements().map(|c| match c.local_name() {
                "rPr" | "lastRenderedPageBreak" => Holds::Nothing,
                "commentReference" | "annotationRef" => Holds::References,
                _ => Holds::Content,
            })),
            "ins" | "del" | "moveFrom" | "moveTo" | "hyperlink" | "smartTag" => {
                most(&mut e.elements().map(|c| self.holds(c)))
            }
            _ => Holds::Content,
        }
    }

    /// Write `e` with its revisions settled.
    fn element(
        &mut self,
        e: &'d Element,
        up: [&'d str; 2],
        under: Under,
        out: &mut String,
    ) -> Result<(), PatchError> {
        let src = self.src;
        let name = e.local_name();
        if self.bare && up == ["rPr", "pPr"] && MARK_REVISIONS.contains(&name) {
            return Ok(());
        }
        if under != Under::Undone && !self.touches(e) {
            out.push_str(e.outer(src));
            return Ok(());
        }
        if self.picks(e) {
            let covers = matches!(name, "ins" | "del" | "moveFrom" | "moveTo")
                && !matches!(up[0], "rPr" | "trPr" | "numPr");
            if name == "cellMerge" && !self.accept {
                return Err(self.refuse("a tracked cell merge"));
            }
            if !covers {
                // A marker: what it stands for is its parent's to settle.
                return Ok(());
            }
            if self.takes(e) {
                if up[0] == "ctrlPr" {
                    return Err(self.refuse("a tracked change within an equation"));
                }
                self.remove(e, out);
                return Ok(());
            }
            let inner = match (name, under) {
                ("del" | "moveFrom", Under::Nothing) => Under::Undone,
                _ => under,
            };
            return self.children(e, up, inner, out);
        }
        match name {
            "delText" if under == Under::Undone => {
                out.push_str(&renamed(e, "t", src));
                return Ok(());
            }
            "delInstrText" if under == Under::Undone => {
                out.push_str(&renamed(e, "instrText", src));
                return Ok(());
            }
            // The list the paragraph was put in, or taken out of.
            "numPr" if e.elements().any(|c| self.takes(c)) => return Ok(()),
            "sdt" if !self.accept => {
                if let Some(why) = docx::sdt_guard(e) {
                    return Err(self.refuse(format!("a tracked change is inside {why}")));
                }
            }
            _ => {}
        }
        let under = if name == "del" {
            Under::Deletion
        } else {
            under
        };
        if !self.accept {
            let change = e
                .elements()
                .find(|c| is_history(c.local_name()) && self.picks(c));
            if let Some(change) = change {
                return self.restore(e, change, up, under, out);
            }
        }
        if e.self_closing {
            out.push_str(e.outer(src));
            return Ok(());
        }
        let at = out.len();
        out.push_str(&src[e.start..e.open_end]);
        let inner = out.len();
        self.children(e, up, under, out)?;
        // Nothing is left of properties or of a wrapper: neither is it.
        let optional = matches!(
            name,
            "rPr"
                | "pPr"
                | "trPr"
                | "tcPr"
                | "tblPrEx"
                | "ins"
                | "del"
                | "moveFrom"
                | "moveTo"
                | "hyperlink"
                | "smartTag"
        );
        if optional && !out[inner..].contains('<') && e.elements().next().is_some() {
            out.truncate(at);
        } else {
            out.push_str(&src[e.close_start..e.end]);
        }
        Ok(())
    }

    /// Give properties `e` back what `change` says they were. What the
    /// change does not record (a paragraph's mark and section, a section's
    /// headers and footers, a row's and cell's own revisions) stays.
    fn restore(
        &mut self,
        e: &'d Element,
        change: &'d Element,
        up: [&'d str; 2],
        under: Under,
        out: &mut String,
    ) -> Result<(), PatchError> {
        let name = e.local_name();
        let (before, after): (&[&str], &[&str]) = match name {
            "rPr" => (&MARK_REVISIONS, &[]),
            "sectPr" => (&["headerReference", "footerReference"], &[]),
            "pPr" => (&[], &["rPr", "sectPr"]),
            "trPr" => (&[], &["ins", "del"]),
            "tcPr" => (&[], &["cellIns", "cellDel", "cellMerge"]),
            _ => (&[], &[]),
        };
        let up = [name, up[0]];
        let mut inner = String::new();
        for c in e.elements().filter(|c| before.contains(&c.local_name())) {
            self.element(c, up, under, &mut inner)?;
        }
        for c in change.child(name).iter().flat_map(|old| old.elements()) {
            if !before.contains(&c.local_name()) && !after.contains(&c.local_name()) {
                inner.push_str(c.outer(self.src));
            }
        }
        for c in e.elements().filter(|c| after.contains(&c.local_name())) {
            self.element(c, up, under, &mut inner)?;
        }
        if !inner.is_empty() {
            out.push_str(&self.src[e.start..e.open_end]);
            out.push_str(&inner);
            out.push_str(&self.src[e.close_start..e.end]);
        } else if matches!(name, "tblPr" | "tblGrid" | "sectPr") {
            out.push_str(&e.rebuild_start_tag(&[], &[], true));
        }
        Ok(())
    }

    /// Write `e`'s content with its revisions settled.
    fn children(
        &mut self,
        e: &'d Element,
        up: [&'d str; 2],
        under: Under,
        out: &mut String,
    ) -> Result<(), PatchError> {
        let src = self.src;
        let up = [e.local_name(), up[0]];
        // The paragraph whose mark went, until the next one takes it in; and
        // what was last written before it.
        let mut open: Option<Para> = None;
        let mut last = "";
        let mut cur = e.open_end;
        let (mut left, mut cut) = (0, false);
        // The grid columns where rows that went started a vertical merge.
        let mut merges: Vec<u64> = Vec::new();
        let merge = |tc: &Element| {
            tc.path(&["tcPr", "vMerge"])
                .map(|v| v.attr_prefixed("val") == Some("restart"))
        };
        for c in e.elements() {
            let name = c.local_name();
            let gap = &src[cur..c.start];
            cur = c.end;
            open.as_mut()
                .map_or(&mut *out, |p| &mut p.body)
                .push_str(gap);
            if name == "p" {
                if open.is_none() && under != Under::Undone && !self.touches(c) {
                    out.push_str(c.outer(src));
                } else {
                    let mut p = self.paragraph(c, up, under)?;
                    if let Some(first) = open.take() {
                        p = self.join(first, p)?;
                    }
                    if p.joins {
                        open = Some(p);
                        continue;
                    }
                    write_para(&p, out);
                }
                last = name;
                continue;
            }
            if is_marker(name) {
                let to = open.as_mut().map_or(&mut *out, |p| {
                    self.markers(c, &mut p.marks);
                    &mut p.body
                });
                self.element(c, up, under, to)?;
                continue;
            }
            if let Some(p) = open.take() {
                self.leave(p, last, name, out)?;
            }
            if matches!(name, "tr" | "tc") {
                if self.unit_goes(c) {
                    cut = true;
                    if name == "tr" {
                        let cells = grid_cells(c);
                        let starts = cells.iter().filter(|(_, tc)| merge(tc) == Some(true));
                        merges.extend(starts.map(|(g, _)| *g));
                    }
                    self.remove(c, out);
                    continue;
                }
                left += 1;
                let started: HashSet<u64> = std::mem::take(&mut merges).into_iter().collect();
                let cuts = !started.is_empty()
                    && grid_cells(c)
                        .iter()
                        .any(|(g, tc)| started.contains(g) && merge(tc) == Some(false));
                if cuts {
                    return Err(self.refuse("a row that starts a vertical merge"));
                }
            }
            self.element(c, up, under, out)?;
            last = name;
        }
        if cut && left == 0 {
            return Err(self.refuse("that would leave a table or row with nothing in it"));
        }
        if let Some(p) = open.take() {
            self.leave(p, last, "", out)?;
        }
        out.push_str(&src[cur..e.close_start]);
        Ok(())
    }

    fn paragraph(
        &mut self,
        p: &'d Element,
        up: [&'d str; 2],
        under: Under,
    ) -> Result<Para<'d>, PatchError> {
        let src = self.src;
        let up = ["p", up[0]];
        let ppr = p.child("pPr");
        let mark = |f: &dyn Fn(&Element) -> bool| {
            ppr.and_then(|x| x.child("rPr"))
                .is_some_and(|r| r.elements().any(f))
        };
        let section = ppr.is_some_and(|x| x.child("sectPr").is_some());
        let joins = mark(&|c| self.takes(c));
        let mut out = Para {
            open: if p.self_closing {
                p.rebuild_start_tag(&[], &[], false)
            } else {
                src[p.start..p.open_end].to_string()
            },
            ppr: String::new(),
            bare: None,
            body: String::new(),
            marks: String::new(),
            name: &p.name,
            start: p.start,
            holds: Holds::Nothing,
            joins,
            section,
            keeps: if section {
                Some("ends a section")
            } else if !joins
                && mark(&|c| MARK_REVISIONS.contains(&c.local_name()) && !self.picks(c))
            {
                Some("holds a tracked paragraph mark")
            } else if ppr
                .and_then(|x| x.child("pPrChange"))
                .is_some_and(|c| !self.picks(c))
            {
                Some("has a tracked formatting change")
            } else {
                None
            },
        };
        if p.self_closing {
            return Ok(out);
        }
        let mut cur = p.open_end;
        for c in p.elements() {
            out.body.push_str(&src[cur..c.start]);
            cur = c.end;
            if c.local_name() == "pPr" {
                self.element(c, up, under, &mut out.ppr)?;
                if joins {
                    self.bare = true;
                    let done = self.element(c, up, under, out.bare.insert(String::new()));
                    self.bare = false;
                    done?;
                }
                continue;
            }
            if joins {
                self.markers(c, &mut out.marks);
            }
            let holds = self.holds(c);
            if holds > out.holds {
                out.holds = holds;
            }
            self.element(c, up, under, &mut out.body)?;
        }
        out.body.push_str(&src[cur..p.close_start]);
        Ok(out)
    }

    /// Join `first`, whose mark went, with the paragraph after it. It keeps
    /// its own formatting while it has content; one left empty gives way to
    /// the next paragraph whole. The mark left is the second's either way.
    fn join(&mut self, mut first: Para<'d>, second: Para<'d>) -> Result<Para<'d>, PatchError> {
        if first.section {
            return Err(self.refuse("a paragraph that ends a section"));
        }
        // Appended to, never copied: a chain of joins stays linear.
        first.body.push_str(&second.body);
        first.marks.push_str(&second.marks);
        let holds = if first.holds > second.holds {
            first.holds
        } else {
            second.holds
        };
        if first.holds == Holds::Content {
            if let Some(why) = second.keeps {
                return Err(self.refuse(format!("the paragraph after a tracked one {why}")));
            }
            self.gone.insert(second.start);
            if let Some(bare) = first.bare.take() {
                first.ppr = bare;
            }
            (first.holds, first.joins) = (holds, second.joins);
            return Ok(first);
        }
        self.gone.insert(first.start);
        Ok(Para {
            body: first.body,
            marks: first.marks,
            holds,
            ..second
        })
    }

    /// Settle a paragraph whose mark went with no paragraph after it: left
    /// empty it goes, unless a cell or a body needs one there, or two tables
    /// would run together that never did.
    fn leave(
        &mut self,
        p: Para<'d>,
        last: &str,
        next: &str,
        out: &mut String,
    ) -> Result<(), PatchError> {
        if p.section {
            return Err(self.refuse("a paragraph that ends a section"));
        }
        if p.holds != Holds::Nothing {
            return Err(self.refuse("a tracked paragraph mark with no paragraph after it"));
        }
        let needed = match next {
            "" | "sectPr" => last != "p",
            "tbl" => self.accept && last == "tbl",
            _ => false,
        };
        if needed {
            write_para(&p, out);
        } else {
            // Only a range's ends may stand outside a paragraph: a run or a
            // link left with nothing in it goes too.
            self.gone.insert(p.start);
            out.push_str(&p.marks);
        }
        Ok(())
    }
}

fn id_of(e: &Element) -> &str {
    e.attr_prefixed("id").unwrap_or_default()
}

fn write_para(p: &Para, out: &mut String) {
    for s in [p.open.as_str(), &p.ppr, &p.body, "</", p.name, ">"] {
        out.push_str(s);
    }
}

impl Patcher {
    /// Accept or reject the chosen revisions: those of the document's body,
    /// and by author or for all of them its headers, footers and notes too.
    pub(super) fn docx_settle_revisions(
        &mut self,
        i: usize,
        accept: bool,
        chosen: Chosen,
    ) -> Result<(), PatchError> {
        let ids: Option<HashSet<&str>> = chosen
            .ids
            .filter(|v| !v.is_empty())
            .map(|v| v.iter().map(String::as_str).collect());
        let author = chosen.author.filter(|a| !a.trim().is_empty());
        if chosen.all && (ids.is_some() || author.is_some()) {
            return Err(precondition(
                i,
                "give all, or revision_ids and author, not both",
            ));
        }
        if !chosen.all && ids.is_none() && author.is_none() {
            return Err(precondition(i, "give revision_ids, author or all"));
        }
        let by = |e: &Element| author.is_none_or(|a| e.attr_prefixed("author") == Some(a));
        let picks = |e: &Element| by(e) && ids.as_ref().is_none_or(|v| v.contains(id_of(e)));

        let docx::LoadedDocument { main, doc } = docx::load_document(&self.work)?;
        let mut parts = vec![(main.clone(), doc)];
        if ids.is_none() {
            for part in docx::story_parts(&self.work, &self.work.rels_for(&main)?) {
                if let Some(doc) = self.work.xml_opt(&part)? {
                    parts.push((part, doc));
                }
            }
        }
        let mut any = false;
        for (part, doc) in &parts {
            let mut scan = Scan::default();
            scan.read(&doc.root, ["", ""], ids.is_none(), &picks);
            if let Some(ids) = &ids {
                let there: HashSet<&str> = scan.found.iter().map(|e| id_of(e)).collect();
                let ours: HashSet<&str> = scan
                    .found
                    .iter()
                    .filter(|e| by(e))
                    .map(|e| id_of(e))
                    .collect();
                let mut wanted: Vec<&str> = ids.iter().copied().collect();
                wanted.sort_unstable();
                if let Some(id) = wanted.iter().find(|id| !there.contains(*id)) {
                    return Err(PatchError::TargetNotFound {
                        patch_index: i,
                        reason: format!("the document's body has no tracked change {id:?}"),
                    });
                }
                if let Some(id) = wanted.iter().find(|id| !ours.contains(*id)) {
                    return Err(precondition(
                        i,
                        format!(
                            "tracked change {:?} is not by {:?}",
                            Quoted(id),
                            Quoted(author.unwrap_or(""))
                        ),
                    ));
                }
            }
            let mut picked: BTreeSet<usize> = scan
                .found
                .iter()
                .filter(|e| picks(e))
                .map(|e| e.start)
                .collect();
            picked.extend(scan.spent_ranges());
            if picked.is_empty() {
                continue;
            }
            any = true;
            let mut s = Settler {
                i,
                src: &doc.src,
                accept,
                picked,
                gone: HashSet::new(),
                fields: 0,
                bare: false,
            };
            let mut out = String::with_capacity(doc.src.len());
            s.element(&doc.root, ["", ""], Under::Nothing, &mut out)?;
            if s.fields != 0 {
                return Err(s.refuse("a tracked change that holds part of a field"));
            }
            if *part == main {
                let blocks = docx::body_blocks(docx::body(doc)?);
                let mut gone = HashSet::new();
                for (k, b) in blocks.iter().enumerate() {
                    if s.touches(b) {
                        self.mark_block(k);
                    }
                    if s.gone.contains(&b.start) {
                        gone.insert(k);
                    }
                }
                if !gone.is_empty() {
                    let mut k = 0;
                    self.block_map_mut()?.retain(|_| {
                        k += 1;
                        !gone.contains(&(k - 1))
                    });
                }
            }
            let bytes = doc.splice(vec![Splice::replace(doc.root.start, doc.root.end, out)])?;
            self.set_part(part, bytes)?;
        }
        match author {
            Some(a) if !any => Err(PatchError::TargetNotFound {
                patch_index: i,
                reason: format!("the document has no tracked changes by {a:?}"),
            }),
            _ => Ok(()),
        }
    }
}

// -- settings -----------------------------------------------------------------

/// `w:settings` children that come before `w:trackRevisions`
/// (`CT_Settings`).
const BEFORE_TRACK_REVISIONS: [&str; 31] = [
    "writeProtection",
    "view",
    "zoom",
    "removePersonalInformation",
    "removeDateAndTime",
    "doNotDisplayPageBoundaries",
    "displayBackgroundShape",
    "printPostScriptOverText",
    "printFractionalCharacterWidth",
    "printFormsData",
    "embedTrueTypeFonts",
    "embedSystemFonts",
    "saveSubsetFonts",
    "saveFormsData",
    "mirrorMargins",
    "alignBordersAndEdges",
    "bordersDoNotSurroundHeader",
    "bordersDoNotSurroundFooter",
    "gutterAtTop",
    "hideSpellingErrors",
    "hideGrammaticalErrors",
    "activeWritingStyle",
    "proofState",
    "formsDesign",
    "attachedTemplate",
    "linkStyles",
    "stylePaneFormatFilter",
    "stylePaneSortMethod",
    "documentType",
    "mailMerge",
    "revisionView",
];

impl Patcher {
    /// A part of the document found by its relationship, or added beside it
    /// (`file` names it, `root` gives its XML for the document's
    /// WordprocessingML namespace).
    pub(super) fn ensure_docx_part(
        &mut self,
        main: &str,
        kind: &str,
        rel_type: Option<&str>,
        content_type: &str,
        root: impl FnOnce(&str) -> String,
    ) -> Result<String, PatchError> {
        let rels = self.work.rels_for(main)?;
        let known = docx::related(&rels, kind);
        if let Some(part) = known.as_ref().and_then(|p| self.work.canonical_name(p)) {
            return Ok(part);
        }
        let doc = self.work.xml(main)?;
        let ns = doc
            .root
            .prefix()
            .and_then(|p| doc.root.attr(&format!("xmlns:{p}")))
            .unwrap_or(docx::W_NS);
        let xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n{}",
            root(&escape_attr(ns))
        );
        let part = match &known {
            Some(p) => p.clone(),
            None => {
                let dir = main.rsplit_once('/').map_or("", |(d, _)| d);
                let stem = format!("{dir}{}{kind}", if dir.is_empty() { "" } else { "/" });
                let name = format!("{stem}.xml");
                let taken = self.work.canonical_name(&name).is_some()
                    || self.removed.iter().any(|r| r.eq_ignore_ascii_case(&name));
                if taken {
                    self.fresh_part_name(&stem, ".xml")
                } else {
                    name
                }
            }
        };
        self.add_part(&part, xml.into_bytes())?;
        self.add_override(&part, content_type)?;
        if known.is_none() {
            let of_office = || {
                let base = rel_base_of(rels.iter().map(|r| r.rel_type.clone()));
                format!("{base}/{kind}")
            };
            let rel_type = rel_type.map_or_else(of_office, str::to_string);
            self.add_relationship(main, &rel_type, &part)?;
        }
        Ok(part)
    }

    /// Turn on or off Word's recording of new edits as tracked changes.
    pub(super) fn docx_set_track_revisions(
        &mut self,
        i: usize,
        enabled: bool,
    ) -> Result<(), PatchError> {
        let main = self.work.require(crate::OfficeKind::Docx)?;
        let known = docx::related(&self.work.rels_for(&main)?, "settings")
            .and_then(|p| self.work.canonical_name(&p));
        if known.is_none() && !enabled {
            return Ok(());
        }
        let part = self.ensure_docx_part(
            &main,
            "settings",
            None,
            "application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml",
            |ns| format!("<w:settings xmlns:w=\"{ns}\"></w:settings>"),
        )?;
        let doc = self.work.xml(&part)?;
        let root = &doc.root;
        let own: Vec<&Element> = root.children_named("trackRevisions").collect();
        if enabled && own.first().is_some_and(|e| docx::is_on(e)) {
            return Ok(());
        }
        let on = format!("<{}/>", root.qualify("trackRevisions"));
        let mut edits: Vec<Splice> = own
            .iter()
            .map(|e| Splice::replace(e.start, e.end, ""))
            .collect();
        if enabled {
            if let Some(first) = edits.first_mut() {
                first.text = on;
            } else if root.self_closing {
                w_prefix(i, root)?;
                let open = root.rebuild_start_tag(&[], &[], false);
                edits.push(Splice::replace(
                    root.start,
                    root.end,
                    format!("{open}{on}</{}>", root.name),
                ));
            } else {
                let at = root
                    .elements()
                    .filter(|c| BEFORE_TRACK_REVISIONS.contains(&c.local_name()))
                    .last()
                    .map_or(root.open_end, |c| c.end);
                edits.push(Splice::insert(at, on));
            }
        }
        if edits.is_empty() {
            return Ok(());
        }
        let bytes = doc.splice(edits)?;
        self.set_part(&part, bytes)
    }
}
