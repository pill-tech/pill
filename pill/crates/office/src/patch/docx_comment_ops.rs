//! Margin comments: adding, answering, resolving and deleting them, across
//! `word/comments.xml`, `word/commentsExtended.xml` and their anchors.

use std::collections::HashSet;

use crate::docx;
use crate::xml::{escape_attr, Document, Element, Splice};

use super::docx_ops::table_cell;
use super::docx_ops::{check_range, field_depth_before, pieces, run_content, w_prefix};
use super::docx_track_ops::{check_author, check_date, Ids};
use super::util::{clipped, is_rtl_text, prefix_for, Quoted};
use super::{check_text, invalid, precondition, t_element, unsupported, PatchError, Patcher};

const W14_NS: &str = "http://schemas.microsoft.com/office/word/2010/wordml";
const W15_NS: &str = "http://schemas.microsoft.com/office/word/2012/wordml";
const MC_NS: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
const COMMENTS_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml";
const EXTENDED_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.commentsExtended+xml";
const EXTENDED_REL: &str =
    "http://schemas.microsoft.com/office/2011/relationships/commentsExtended";
/// Most paragraphs of one comment.
const MAX_COMMENT_LINES: usize = 1_000;

/// Who says what in a comment.
#[derive(Clone, Copy)]
pub(super) struct Said<'a> {
    pub author: &'a str,
    pub initials: Option<&'a str>,
    pub date: Option<&'a str>,
    pub text: &'a str,
}

/// The text a comment goes on.
#[derive(Clone, Copy)]
pub(super) struct Place<'a> {
    pub block: usize,
    pub para_id: Option<&'a str>,
    pub cell: (Option<usize>, Option<usize>),
    pub para_index: Option<usize>,
    pub range: (Option<usize>, Option<usize>),
    pub expect_text: Option<&'a str>,
}

/// Where one end of a comment's range goes.
enum Spot<'d> {
    Before(&'d Element),
    After(&'d Element),
    /// Inside a run, after so many of its characters.
    In(&'d Element, usize),
}

impl<'d> Spot<'d> {
    fn element(&self) -> &'d Element {
        match self {
            Spot::Before(e) | Spot::After(e) | Spot::In(e, _) => e,
        }
    }
}

/// The spot of character `want` of `e` (`at` is how many come before it):
/// ahead of that character, or, for a range's `end`, behind the one before.
/// Runs are split, in links and tracked insertions too; other content is
/// named as what is in the way.
fn spot<'d>(
    e: &'d Element,
    r_name: &str,
    at: &mut usize,
    want: usize,
    end: bool,
) -> Result<Spot<'d>, String> {
    for c in e.elements() {
        let len = docx::child_text(e, c).chars().count();
        let to = *at + len;
        let hit = if end {
            *at < want && want <= to
        } else {
            *at <= want && want < to
        };
        if !hit {
            *at = to;
            continue;
        }
        if want == to {
            return Ok(Spot::After(c));
        }
        if want == *at {
            return Ok(Spot::Before(c));
        }
        let inside = match c.local_name() {
            _ if c.name == r_name => return Ok(Spot::In(c, want - *at)),
            "hyperlink" | "smartTag" | "ins" | "moveTo" => Some(c),
            "sdt" if docx::sdt_guard(c).is_none() => c.child("sdtContent"),
            _ => None,
        };
        return match inside {
            Some(inner) => spot(inner, r_name, at, want, end),
            None => Err(c.name.clone()),
        };
    }
    Err("no text there".into())
}

/// A run cut after each of `cuts` characters (rising, inside its text): each
/// piece a run with the same formatting. Only its plain text is cut within;
/// anything else with text of its own (phonetic guides) is cut around, and a
/// cut inside it names it.
fn cut_run(r: &Element, src: &str, cuts: &[usize]) -> Result<Vec<String>, String> {
    let rpr = r.child("rPr").map(|x| x.outer(src)).unwrap_or_default();
    let mut parts = vec![String::new()];
    let mut cuts = cuts.iter().copied().peekable();
    let mut at = 0;
    for c in r.elements().filter(|c| c.local_name() != "rPr") {
        let text: Vec<char> = docx::child_text(r, c).chars().collect();
        let mut from = 0;
        while let Some(cut) = cuts.next_if(|cut| *cut < at + text.len()) {
            let to = cut - at;
            if to > 0 && !matches!(c.local_name(), "t" | "delText") {
                return Err(c.name.clone());
            }
            if to > from {
                let s: String = text[from..to].iter().collect();
                let part = parts.last_mut().expect("one at least");
                part.push_str(&t_element(&c.name, &s));
            }
            parts.push(String::new());
            from = to;
        }
        let part = parts.last_mut().expect("one at least");
        if from == 0 {
            part.push_str(c.outer(src));
        } else {
            let s: String = text[from..].iter().collect();
            part.push_str(&t_element(&c.name, &s));
        }
        at += text.len();
    }
    Ok(parts
        .into_iter()
        .map(|p| format!("{}{rpr}{p}</{}>", &src[r.start..r.open_end], r.name))
        .collect())
}

/// The splices adding `xml` at the end of `root`, with these attributes set
/// on it.
fn append_child(root: &Element, set: &[(String, String)], xml: &str) -> Vec<Splice> {
    let set: Vec<(&str, &str)> = set.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let open = root.rebuild_start_tag(&set, &[], false);
    if root.self_closing {
        let whole = format!("{open}{xml}</{}>", root.name);
        return vec![Splice::replace(root.start, root.end, whole)];
    }
    let mut out = Vec::new();
    if !set.is_empty() {
        out.push(Splice::replace(root.start, root.open_end, open));
    }
    if !xml.is_empty() {
        out.push(Splice::insert(root.close_start, xml));
    }
    out
}

/// The prefix `root` binds to Word's extension namespace `uri`, or a free
/// one with the attributes that declare it (and tell older readers they may
/// ignore it).
fn extension(root: &Element, want: &str, uri: &str) -> (String, Vec<(String, String)>) {
    if let Some(p) = prefix_for(root, uri) {
        return (p, Vec::new());
    }
    let free = |p: &String| root.attr(&format!("xmlns:{p}")).is_none();
    let pick = |want: &str| {
        std::iter::once(want.to_string())
            .chain((1..).map(|n| format!("{want}x{n}")))
            .find(free)
            .expect("some prefix is free")
    };
    let p = pick(want);
    let mut set = vec![(format!("xmlns:{p}"), uri.to_string())];
    let mc = prefix_for(root, MC_NS).unwrap_or_else(|| {
        let mc = pick("mc");
        set.push((format!("xmlns:{mc}"), MC_NS.to_string()));
        mc
    });
    let ignorable = format!("{mc}:Ignorable");
    let all = match root.attr(&ignorable) {
        Some(old) if !old.trim().is_empty() => format!("{old} {p}"),
        _ => p.clone(),
    };
    set.push((ignorable, all));
    (p, set)
}

fn id_of(e: &Element) -> &str {
    e.attr_prefixed("id").unwrap_or_default()
}

/// The runs in `doc` holding a comment's reference, with the comment's id.
fn reference_runs(doc: &Document) -> Vec<(&Element, &str)> {
    doc.root
        .descendants()
        .into_iter()
        .filter(|r| r.local_name() == "r")
        .flat_map(|r| {
            r.children_named("commentReference")
                .map(move |c| (r, id_of(c)))
        })
        .collect()
}

fn check_said(i: usize, s: &Said) -> Result<(), PatchError> {
    check_author(i, s.author)?;
    if let Some(n) = s.initials {
        check_text(i, "initials", n, 9)?;
    }
    if let Some(d) = s.date {
        check_date(i, d)?;
    }
    if s.text.trim().is_empty() {
        return Err(invalid(i, "the comment's text is empty"));
    }
    check_text(i, "comment", s.text, 100_000)?;
    if s.text.split('\n').count() > MAX_COMMENT_LINES {
        return Err(invalid(
            i,
            format!("a comment takes at most {MAX_COMMENT_LINES} lines"),
        ));
    }
    Ok(())
}

impl Patcher {
    /// The part `kind` names, when the document has it.
    fn docx_part(&self, main: &str, kind: &str) -> Result<Option<(String, Document)>, PatchError> {
        let part = docx::related(&self.work.rels_for(main)?, kind)
            .and_then(|p| self.work.canonical_name(&p));
        Ok(match part {
            Some(p) => self.work.xml_opt(&p)?.map(|d| (p, d)),
            None => None,
        })
    }

    /// The comments part, holding comment `id`.
    fn comments_with(
        &self,
        i: usize,
        main: &str,
        id: &str,
    ) -> Result<(String, Document), PatchError> {
        self.docx_part(main, "comments")?
            .filter(|(_, d)| d.root.children_named("comment").any(|c| id_of(c) == id))
            .ok_or_else(|| PatchError::TargetNotFound {
                patch_index: i,
                reason: format!("the document has no comment {id:?}"),
            })
    }

    /// A paragraph id no paragraph of the document or its comments has.
    fn fresh_para_id(&self, main: &str) -> Result<String, PatchError> {
        let mut used = HashSet::new();
        let mut note = |d: &Document| {
            for e in d.root.descendants() {
                for name in ["paraId", "paraIdParent"] {
                    used.extend(e.attr_prefixed(name).map(str::to_ascii_uppercase));
                }
            }
        };
        note(&self.work.xml(main)?);
        for kind in ["comments", "commentsExtended"] {
            if let Some((_, d)) = self.docx_part(main, kind)? {
                note(&d);
            }
        }
        // `w14:paraId` stays below 0x80000000.
        Ok((0x1000_0001u32..0x8000_0000)
            .map(|n| format!("{n:08X}"))
            .find(|id| !used.contains(id))
            .expect("more ids than a document has paragraphs"))
    }

    /// Add a comment to the comments part; its id and its paragraph's.
    fn write_comment(
        &mut self,
        main: &str,
        doc: &Document,
        said: &Said,
    ) -> Result<(String, String), PatchError> {
        let part = self.ensure_docx_part(main, "comments", None, COMMENTS_TYPE, |ns| {
            format!(
                "<w:comments xmlns:w=\"{ns}\" xmlns:r=\"{}\" xmlns:w14=\"{W14_NS}\" xmlns:mc=\"{MC_NS}\" mc:Ignorable=\"w14\"></w:comments>",
                if ns.starts_with("http://purl.oclc.org/") {
                    "http://purl.oclc.org/ooxml/officeDocument/relationships"
                } else {
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
                }
            )
        })?;
        let comments = self.work.xml(&part)?;
        let id = Ids::of([doc, &comments]).take().to_string();
        let para = self.fresh_para_id(main)?;
        let root = &comments.root;
        let w = root
            .prefix()
            .ok_or_else(|| PatchError::Write("the comments carry no namespace prefix".into()))?;
        let (w14, set) = extension(root, "w14", W14_NS);
        let mut attrs = format!(
            "{w}:id=\"{id}\" {w}:author=\"{}\"",
            escape_attr(said.author)
        );
        for (name, v) in [("date", said.date), ("initials", said.initials)] {
            if let Some(v) = v {
                attrs.push_str(&format!(" {w}:{name}=\"{}\"", escape_attr(v)));
            }
        }
        let mut body = String::new();
        let mut lines = said.text.split('\n').peekable();
        while let Some(line) = lines.next() {
            let line = line.strip_suffix('\r').unwrap_or(line);
            let key = if lines.peek().is_none() {
                format!(" {w14}:paraId=\"{para}\"")
            } else {
                String::new()
            };
            let (ppr, rpr) = if is_rtl_text(line) {
                (
                    format!("<{w}:pPr><{w}:bidi/></{w}:pPr>"),
                    format!("<{w}:rPr><{w}:rtl/></{w}:rPr>"),
                )
            } else {
                Default::default()
            };
            let run = if line.is_empty() {
                String::new()
            } else {
                format!("<{w}:r>{rpr}{}</{w}:r>", run_content(w, "t", line))
            };
            body.push_str(&format!("<{w}:p{key}>{ppr}{run}</{w}:p>"));
        }
        let xml = format!("<{w}:comment {attrs}>{body}</{w}:comment>");
        let bytes = comments.splice(append_child(root, &set, &xml))?;
        self.set_part(&part, bytes)?;
        Ok((id, para))
    }

    pub(super) fn docx_add_comment(
        &mut self,
        i: usize,
        at: Place,
        said: Said,
    ) -> Result<(), PatchError> {
        check_said(i, &said)?;
        let docx::LoadedDocument { main, doc } = docx::load_document(&self.work)?;
        let k = at.block;
        let is_table = docx::body_blocks(docx::body(&doc)?)
            .get(k)
            .is_some_and(|b| b.local_name() == "tbl");
        let (p, what) = match (is_table, at.cell) {
            (true, (Some(row), Some(col))) => {
                if at.para_id.is_some() {
                    return Err(invalid(
                        i,
                        "para_id is a block's: name a cell by row and col",
                    ));
                }
                let (_, tc) = table_cell(i, &doc, k, (row, col), None, true)?;
                let n = at.para_index.unwrap_or(0);
                let what = format!("cell {row}/{col} paragraph {n}");
                let p = tc
                    .children_named("p")
                    .nth(n)
                    .ok_or_else(|| precondition(i, format!("{what} does not exist")))?;
                (p, what)
            }
            (true, _) => {
                return Err(invalid(
                    i,
                    format!("block {k} is a table: give row and col"),
                ));
            }
            (false, (None, None)) if at.para_index.is_none() => (
                self.any_paragraph(i, &doc, k, at.para_id, None)?,
                format!("block {k}"),
            ),
            _ => {
                return Err(precondition(
                    i,
                    format!("block {k} is not a table: leave out row, col and para_index"),
                ));
            }
        };
        let range = match at.range {
            (Some(s), Some(e)) if s < e => Some((s, e)),
            (None, None) => None,
            (Some(s), Some(e)) => {
                return Err(invalid(
                    i,
                    format!("range {s}..{e} is empty or runs backwards"),
                ))
            }
            _ => return Err(invalid(i, "give both start and end, or neither")),
        };
        let text = docx::paragraph_text(p);
        let (s, e) = range.unwrap_or((0, text.chars().count()));
        let read: String = text.chars().skip(s).take(e.saturating_sub(s)).collect();
        let ps = pieces(p, field_depth_before(&doc, p));
        check_range(i, &what, &ps, (s, e), at.expect_text.unwrap_or(&read))?;

        let w = w_prefix(i, p)?;
        let src = doc.src.as_str();
        let inside = |x: String| {
            unsupported(
                i,
                format!("{what}: the range starts or ends inside {x}; comment on it in Word"),
            )
        };
        let ends = range
            .map(|(s, e)| {
                let r_name = format!("{w}:r");
                Ok((
                    spot(p, &r_name, &mut 0, s, false)?,
                    spot(p, &r_name, &mut 0, e, true)?,
                ))
            })
            .transpose()
            .map_err(inside)?;
        let (id, _) = self.write_comment(&main, &doc, &said)?;
        let open = format!("<{w}:commentRangeStart {w}:id=\"{id}\"/>");
        let close = format!("<{w}:commentRangeEnd {w}:id=\"{id}\"/>");
        let mark = reference_run(&w, &id);
        let mut edits = Vec::new();
        match ends {
            None if p.self_closing => {
                let tag = p.rebuild_start_tag(&[], &[], false);
                edits.push(Splice::replace(
                    p.start,
                    p.end,
                    format!("{tag}{open}{close}{mark}</{}>", p.name),
                ));
            }
            None => {
                let from = p.child("pPr").map_or(p.open_end, |x| x.end);
                edits.push(Splice::insert(from, open));
                edits.push(Splice::insert(p.close_start, format!("{close}{mark}")));
            }
            Some((from, to)) => {
                // The reference stays out of a link or an insertion, which
                // could take the comment with it.
                let end = to.element();
                let top = p
                    .elements()
                    .find(|c| c.start <= end.start && end.end <= c.end)
                    .unwrap_or(end);
                let (close, late) = if top.start == end.start {
                    (format!("{close}{mark}"), None)
                } else {
                    (close, Some(Splice::insert(top.end, mark)))
                };
                match (from, to) {
                    (Spot::In(r, a), Spot::In(q, b)) if r.start == q.start => {
                        let x = cut_run(r, src, &[a, b]).map_err(inside)?;
                        let out = format!("{}{open}{}{close}{}", x[0], x[1], x[2]);
                        edits.push(Splice::replace(r.start, r.end, out));
                    }
                    (from, to) => {
                        for (spot, xml) in [(from, open), (to, close)] {
                            edits.push(match spot {
                                Spot::Before(c) => Splice::insert(c.start, xml),
                                Spot::After(c) => Splice::insert(c.end, xml),
                                Spot::In(r, n) => {
                                    let x = cut_run(r, src, &[n]).map_err(inside)?;
                                    let out = format!("{}{xml}{}", x[0], x[1]);
                                    Splice::replace(r.start, r.end, out)
                                }
                            });
                        }
                    }
                }
                edits.extend(late);
            }
        }
        let bytes = doc.splice(edits)?;
        self.set_part(&main, bytes)?;
        self.mark_block(k);
        Ok(())
    }

    /// The key of comment `id`'s thread and state: its last paragraph's id,
    /// given one if it has none.
    fn comment_para_id(&mut self, i: usize, main: &str, id: &str) -> Result<String, PatchError> {
        let (part, doc) = self.comments_with(i, main, id)?;
        let p = doc
            .root
            .children_named("comment")
            .find(|c| id_of(c) == id)
            .and_then(docx::comment_key)
            .ok_or_else(|| unsupported(i, format!("comment {id:?} has no paragraph")))?;
        if let Some(have) = docx::para_id(p) {
            return Ok(have);
        }
        let fresh = self.fresh_para_id(main)?;
        let (w14, set) = extension(&doc.root, "w14", W14_NS);
        let name = format!("{w14}:paraId");
        let tag = p.rebuild_start_tag(&[(name.as_str(), fresh.as_str())], &[], p.self_closing);
        let mut edits = append_child(&doc.root, &set, "");
        edits.push(Splice::replace(p.start, p.open_end, tag));
        let bytes = doc.splice(edits)?;
        self.set_part(&part, bytes)?;
        Ok(fresh)
    }

    /// Record a comment's thread (`parent`) and state (`done`) in
    /// `word/commentsExtended.xml`; what is left out stays as it is.
    fn extend_comment(
        &mut self,
        main: &str,
        para: &str,
        parent: Option<&str>,
        done: Option<bool>,
    ) -> Result<(), PatchError> {
        let part = self.ensure_docx_part(
            main,
            "commentsExtended",
            Some(EXTENDED_REL),
            EXTENDED_TYPE,
            |_| format!("<w15:commentsEx xmlns:w15=\"{W15_NS}\"></w15:commentsEx>"),
        )?;
        let doc = self.work.xml(&part)?;
        let own = doc.root.children_named("commentEx").find(|e| {
            e.attr_prefixed("paraId")
                .is_some_and(|p| p.eq_ignore_ascii_case(para))
        });
        let flag = |on: bool| if on { "1" } else { "0" };
        let edits = match (own, done) {
            (Some(_), None) => return Ok(()),
            (Some(e), Some(on)) => {
                let name = e
                    .attrs
                    .iter()
                    .find(|a| a.name.ends_with(":done"))
                    .map_or_else(|| e.qualify("done"), |a| a.name.clone());
                let tag = e.rebuild_start_tag(&[(name.as_str(), flag(on))], &[], e.self_closing);
                vec![Splice::replace(e.start, e.open_end, tag)]
            }
            (None, _) => {
                let (w15, set) = extension(&doc.root, "w15", W15_NS);
                let parent = parent
                    .map(|p| format!(" {w15}:paraIdParent=\"{}\"", escape_attr(p)))
                    .unwrap_or_default();
                let xml = format!(
                    "<{w15}:commentEx {w15}:paraId=\"{}\"{parent} {w15}:done=\"{}\"/>",
                    escape_attr(para),
                    flag(done.unwrap_or(false))
                );
                append_child(&doc.root, &set, &xml)
            }
        };
        let bytes = doc.splice(edits)?;
        self.set_part(&part, bytes)
    }

    pub(super) fn docx_reply_comment(
        &mut self,
        i: usize,
        parent: &str,
        said: Said,
    ) -> Result<(), PatchError> {
        check_said(i, &said)?;
        let docx::LoadedDocument { main, doc } = docx::load_document(&self.work)?;
        let parent_para = self.comment_para_id(i, &main, parent)?;
        // The reply's reference goes after the thread's last one beside the
        // parent's, so replies stand in the order they were made.
        let runs = reference_runs(&doc);
        let at = match runs.iter().find(|(_, id)| *id == parent) {
            Some((r, _)) => {
                let all = docx::comments_of(&self.work, &main)?;
                let thread = thread_of(&all, parent);
                let mut end = r.end;
                for (n, id) in runs.iter().filter(|(n, _)| n.start >= r.start) {
                    let gap = doc.src.get(end..n.start).unwrap_or_default();
                    if gap.trim().is_empty() && thread.contains(*id) {
                        end = n.end;
                    }
                }
                end
            }
            None => doc
                .root
                .descendants_named("commentRangeEnd")
                .find(|e| id_of(e) == parent)
                .map(|e| e.end)
                .ok_or_else(|| {
                    unsupported(
                        i,
                        format!(
                            "comment {parent:?} is not on the document's body; answer it in Word"
                        ),
                    )
                })?,
        };
        let (id, para) = self.write_comment(&main, &doc, &said)?;
        let w = w_prefix(i, docx::body(&doc)?)?;
        let bytes = doc.splice(vec![Splice::insert(at, reference_run(&w, &id))])?;
        self.set_part(&main, bytes)?;
        self.extend_comment(&main, &parent_para, None, None)?;
        self.extend_comment(&main, &para, Some(&parent_para), Some(false))
    }

    pub(super) fn docx_resolve_comment(
        &mut self,
        i: usize,
        id: &str,
        resolved: bool,
    ) -> Result<(), PatchError> {
        let main = self.work.require(crate::OfficeKind::Docx)?;
        self.comments_with(i, &main, id)?;
        let state = docx::comments_of(&self.work, &main)?
            .into_iter()
            .find(|c| c.id == id)
            .is_some_and(|c| c.resolved);
        if state == resolved {
            return Ok(());
        }
        let para = self.comment_para_id(i, &main, id)?;
        self.extend_comment(&main, &para, None, Some(resolved))
    }

    pub(super) fn docx_delete_comment(
        &mut self,
        i: usize,
        id: &str,
        cascade: bool,
    ) -> Result<(), PatchError> {
        let main = self.work.require(crate::OfficeKind::Docx)?;
        let (part, comments) = self.comments_with(i, &main, id)?;
        let all = docx::comments_of(&self.work, &main)?;
        let gone = thread_of(&all, id);
        if gone.len() > 1 && !cascade {
            let replies: Vec<&str> = all
                .iter()
                .filter(|c| c.id != id && gone.contains(&c.id))
                .map(|c| c.id.as_str())
                .collect();
            return Err(precondition(
                i,
                format!(
                    "comment {:?} has replies ({}): give cascade: true to delete them too",
                    Quoted(id),
                    clipped(&replies.join(", "))
                ),
            ));
        }
        let cut = |e: &Element| Splice::replace(e.start, e.end, "");
        let edits = comments
            .root
            .children_named("comment")
            .filter(|c| gone.contains(id_of(c)))
            .map(cut)
            .collect();
        let bytes = comments.splice(edits)?;
        self.set_part(&part, bytes)?;

        // Their anchors, in the body and in the notes.
        let rels = self.work.rels_for(&main)?;
        let mut stories = docx::story_parts(&self.work, &rels);
        stories.insert(0, main.clone());
        for story in stories {
            let Some(doc) = self.work.xml_opt(&story)? else {
                continue;
            };
            let mut edits = Vec::new();
            for e in doc.root.descendants() {
                match e.local_name() {
                    "commentRangeStart" | "commentRangeEnd" if gone.contains(id_of(e)) => {
                        edits.push(cut(e));
                    }
                    "r" => {
                        let refs: Vec<&Element> = e
                            .children_named("commentReference")
                            .filter(|c| gone.contains(id_of(c)))
                            .collect();
                        let others = e.elements().filter(|c| c.local_name() != "rPr").count();
                        if !refs.is_empty() && refs.len() == others {
                            edits.push(cut(e));
                        } else {
                            edits.extend(refs.into_iter().map(cut));
                        }
                    }
                    _ => {}
                }
            }
            if !edits.is_empty() {
                let bytes = doc.splice(edits)?;
                self.set_part(&story, bytes)?;
            }
        }

        // What the other comment parts say of them, each by its own key.
        let paras: HashSet<String> = all
            .iter()
            .filter(|c| gone.contains(&c.id))
            .filter_map(|c| Some(c.para_id.as_ref()?.to_ascii_uppercase()))
            .collect();
        let mut durable: HashSet<String> = HashSet::new();
        for (kind, attr) in [
            ("commentsExtended", "paraId"),
            ("commentsIds", "paraId"),
            ("commentsExtensible", "durableId"),
        ] {
            let keys = if attr == "paraId" { &paras } else { &durable };
            let Some((part, doc)) = self.docx_part(&main, kind)? else {
                continue;
            };
            let has = |e: &&Element| {
                e.attr_prefixed(attr)
                    .is_some_and(|v| keys.contains(&v.to_ascii_uppercase()))
            };
            let own: Vec<&Element> = doc.root.elements().filter(has).collect();
            if own.is_empty() {
                continue;
            }
            let bytes = doc.splice(own.iter().map(|e| cut(e)).collect())?;
            let more: Vec<String> = own
                .iter()
                .filter_map(|e| e.attr_prefixed("durableId"))
                .map(str::to_ascii_uppercase)
                .collect();
            durable.extend(more);
            self.set_part(&part, bytes)?;
        }
        Ok(())
    }
}

/// The run that shows a comment's place.
fn reference_run(w: &str, id: &str) -> String {
    format!(
        "<{w}:r><{w}:rPr><{w}:rStyle {w}:val=\"CommentReference\"/></{w}:rPr><{w}:commentReference {w}:id=\"{id}\"/></{w}:r>"
    )
}

/// Comment `id` and every reply under it.
fn thread_of(all: &[docx::Comment], id: &str) -> HashSet<String> {
    let mut thread = HashSet::from([id.to_string()]);
    let mut next = vec![id];
    while let Some(parent) = next.pop() {
        for c in all {
            if c.parent_id.as_deref() == Some(parent) && thread.insert(c.id.clone()) {
                next.push(&c.id);
            }
        }
    }
    thread
}
