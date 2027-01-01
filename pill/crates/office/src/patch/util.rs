//! Helpers shared by the surgical operations: target hashes, preconditions,
//! colors, text direction and schema-ordered child edits.

use crate::a1::CellRef;
use crate::docx;
use crate::package::{sha256_hex, OfficePackage};
use crate::pptx;
use crate::xlsx;
use crate::xml::{Document, Element};
use crate::OfficeError;

use super::{invalid, precondition, PatchError, Patcher, ShapeSelector, Target};
use crate::package::{relative_target, rels_part_name};
use crate::xml::{escape_attr, Splice};

/// The start of a precondition failure's reason when an `expected_hash` no
/// longer matches (what [`crate::Refusal`] reports as `stale_hash`).
pub(crate) const STALE: &str = "stale target:";

/// The most characters a reason quotes of one text. Two such quotes and the
/// words around them stay within the 256 the hub says of a refusal
/// (`clipped_plain`), so neither pushes the other out.
const QUOTED_CHARS: usize = 64;

/// Of two texts that differ late, how many of those characters are of what
/// they share just before, so the place is known.
const SHARED_CHARS: usize = 24;

/// The fewest of those characters two texts said from their starts have left
/// for where they differ: with fewer, both are said from near there instead.
const DIFFERING_CHARS: usize = 16;

/// How long `c` is as a reason writes it: as its escape, where `{:?}` of a
/// string has one (it leaves a `'` as it is).
fn said_len(c: char) -> usize {
    if c == '\'' {
        1
    } else {
        c.escape_debug().len()
    }
}

/// How much of `text` is said in `most` characters, each counted as long as
/// its escape: all of it (`None`), or up to the byte where they are spent.
fn end_within(text: &str, most: usize) -> Option<usize> {
    let mut left = most;
    text.char_indices()
        .find_map(|(at, c)| match left.checked_sub(said_len(c)) {
            Some(after) => {
                left = after;
                None
            }
            None => Some(at),
        })
}

/// What a reason says of a text, no more than [`QUOTED_CHARS`] characters.
struct Excerpt<'a> {
    /// Whether there was more before it, and after it: a `…` says so.
    before: bool,
    said: &'a str,
    after: bool,
}

impl<'a> Excerpt<'a> {
    /// `text` from byte `from` on. The `…` before it takes the place of a
    /// character, so one from the middle is no longer than one from the start.
    fn new(text: &'a str, from: usize) -> Self {
        let (before, rest) = (from > 0, &text[from..]);
        let end = end_within(rest, QUOTED_CHARS - usize::from(before));
        Excerpt {
            before,
            said: &rest[..end.unwrap_or(rest.len())],
            after: end.is_some(),
        }
    }

    /// `said`, the excerpt as it is written, with a `…` for what was cut.
    fn marked(&self, said: &str) -> String {
        let mark = |cut| if cut { "…" } else { "" };
        format!("{}{said}{}", mark(self.before), mark(self.after))
    }

    /// Written by `{:?}` as a string is, each `…` inside the quotes.
    fn quoted(&self) -> String {
        let said = format!("{:?}", self.said);
        format!("\"{}\"", self.marked(&said[1..said.len() - 1]))
    }

    fn plain(&self) -> String {
        self.marked(self.said)
    }
}

/// The byte two different texts are both said from: their start, unless they
/// share so much of it that the excerpts would not show where they differ.
/// Then [`SHARED_CHARS`] before that place. It is between two characters of
/// both, as all before it is the same in both.
fn said_from(a: &str, b: &str) -> usize {
    if end_within(a, QUOTED_CHARS).is_none() && end_within(b, QUOTED_CHARS).is_none() {
        return 0;
    }
    let differ = a
        .char_indices()
        .zip(b.chars())
        .find(|((_, x), y)| x != y)
        .map_or(a.len().min(b.len()), |((at, _), _)| at);
    let shared = &a[..differ];
    if end_within(shared, QUOTED_CHARS - DIFFERING_CHARS).is_none() {
        return 0;
    }
    let mut left = SHARED_CHARS;
    shared
        .char_indices()
        .rev()
        .take_while(|(_, c)| match left.checked_sub(said_len(*c)) {
            Some(after) => {
                left = after;
                true
            }
            None => false,
        })
        .last()
        .map_or(differ, |(at, _)| at)
}

fn excerpts<'a>(a: &'a str, b: &'a str) -> [Excerpt<'a>; 2] {
    let from = said_from(a, b);
    [Excerpt::new(a, from), Excerpt::new(b, from)]
}

/// A text of the document's or the caller's as a reason quotes it: written
/// by `{:?}` as a string is, but no more than [`QUOTED_CHARS`] characters of
/// it, with a `…` before the closing quote where there was more. Two texts
/// that were to be the same: [`quoted_pair`].
pub(crate) struct Quoted<'a>(pub(crate) &'a str);

impl std::fmt::Debug for Quoted<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&Excerpt::new(self.0, 0).quoted())
    }
}

/// What is there and what was expected, each quoted as [`Quoted`] does; but
/// where they differ only past a long start they share, both from just
/// before that place, with a `…` after the opening quote too.
pub(crate) fn quoted_pair(there: &str, expected: &str) -> [String; 2] {
    excerpts(there, expected).map(|x| x.quoted())
}

/// `text` said without quotes (a formula, a list of ids), cut as
/// [`Quoted`] cuts it.
pub(crate) fn clipped(text: &str) -> String {
    Excerpt::new(text, 0).plain()
}

/// Two texts said without quotes, cut as [`quoted_pair`] cuts them.
pub(crate) fn clipped_pair(there: &str, expected: &str) -> [String; 2] {
    excerpts(there, expected).map(|x| x.plain())
}

pub(crate) fn sha256_str(s: &str) -> String {
    sha256_hex(s.as_bytes())
}

/// Compare an expected hash (any case, surrounding space ignored) with the
/// target's current one.
pub(crate) fn check_hash(i: usize, expected: Option<&str>, actual: &str) -> Result<(), PatchError> {
    let Some(want) = expected else {
        return Ok(());
    };
    let want = want.trim().to_ascii_lowercase();
    if want.len() != 64 || !want.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(invalid(i, "expected_hash must be 64 hex digits (SHA-256)"));
    }
    if want != actual {
        return Err(precondition(
            i,
            format!("{STALE} it changed since it was read (hash {actual}, expected {want})"),
        ));
    }
    Ok(())
}

/// A worksheet's `<c>` at a position, honoring omitted `r`.
pub(crate) fn find_cell(doc: &Document, at: CellRef) -> Option<&Element> {
    let data = doc.root.child("sheetData")?;
    let mut prev = 0;
    for row in data.children_named("row") {
        let r = xlsx::row_number(row, prev);
        prev = r;
        if r != at.row {
            if r > at.row {
                return None;
            }
            continue;
        }
        let mut prev_col = 0;
        for c in row.children_named("c") {
            let Some(pos) = xlsx::cell_position(c, at.row, prev_col) else {
                continue;
            };
            prev_col = pos.col;
            if pos.col == at.col {
                return Some(c);
            }
        }
        return None;
    }
    None
}

/// The index of a shape among a slide's top-level shapes.
pub(crate) fn resolve_shape(tree: &Element, sel: &ShapeSelector) -> Option<usize> {
    let shapes = pptx::top_shapes(tree);
    match sel {
        ShapeSelector::Index(k) => (*k < shapes.len()).then_some(*k),
        ShapeSelector::Id(id) => shapes.iter().position(|s| pptx::shape_id(s) == Some(*id)),
    }
}

/// The hash of a target, as `expected_hash` compares it.
pub(crate) fn target_hash_in(pkg: &OfficePackage, t: &Target) -> Result<String, OfficeError> {
    let not_found = |what: String| OfficeError::NotFound(what);
    match t {
        Target::Part { part } => pkg
            .part(part)
            .map(sha256_hex)
            .ok_or_else(|| not_found(format!("part {part}"))),
        Target::Sheet { sheet } => {
            let wb = xlsx::load_workbook(pkg)?;
            let (_, s) = wb.worksheet(sheet)?;
            pkg.part(&s.part)
                .map(sha256_hex)
                .ok_or_else(|| OfficeError::MissingPart(s.part.clone()))
        }
        Target::Cell { sheet, cell } => {
            let at = CellRef::parse(cell)?;
            let wb = xlsx::load_workbook(pkg)?;
            let (_, s) = wb.worksheet(sheet)?;
            let doc = pkg.xml(&s.part)?;
            Ok(sha256_str(
                find_cell(&doc, at).map_or("", |c| c.outer(&doc.src)),
            ))
        }
        Target::Block { block_index } => {
            let loaded = docx::load_document(pkg)?;
            let blocks = docx::body_blocks(docx::body(&loaded.doc)?);
            let b = blocks
                .get(*block_index)
                .ok_or_else(|| not_found(format!("block {block_index}")))?;
            Ok(sha256_str(b.outer(&loaded.doc.src)))
        }
        Target::TableCell {
            block_index,
            row,
            col,
        } => {
            let loaded = docx::load_document(pkg)?;
            let blocks = docx::body_blocks(docx::body(&loaded.doc)?);
            let tc = blocks
                .get(*block_index)
                .filter(|b| b.local_name() == "tbl")
                .and_then(|t| t.children_named("tr").nth(*row))
                .and_then(|tr| tr.children_named("tc").nth(*col))
                .ok_or_else(|| not_found(format!("table cell {block_index}/{row}/{col}")))?;
            Ok(sha256_str(tc.outer(&loaded.doc.src)))
        }
        Target::Slide { slide_index } => {
            let deck = pptx::load_deck(pkg)?;
            let s = deck
                .slides
                .get(*slide_index)
                .ok_or_else(|| not_found(format!("slide {slide_index}")))?;
            pkg.part(&s.part)
                .map(sha256_hex)
                .ok_or_else(|| OfficeError::MissingPart(s.part.clone()))
        }
        Target::Shape { slide_index, shape } => {
            let deck = pptx::load_deck(pkg)?;
            let s = deck
                .slides
                .get(*slide_index)
                .ok_or_else(|| not_found(format!("slide {slide_index}")))?;
            let doc = pkg.xml(&s.part)?;
            let tree = pptx::sp_tree(&doc).ok_or_else(|| not_found("shape tree".into()))?;
            let k = resolve_shape(tree, shape)
                .ok_or_else(|| not_found(format!("shape {shape:?} on slide {slide_index}")))?;
            Ok(sha256_str(pptx::top_shapes(tree)[k].outer(&doc.src)))
        }
    }
}

/// A `RRGGBB` color, uppercased.
pub(crate) fn color(i: usize, what: &str, s: &str) -> Result<String, PatchError> {
    let t = s.trim().trim_start_matches('#');
    if t.len() == 6 && t.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(t.to_ascii_uppercase())
    } else {
        Err(invalid(i, format!("{what} must be RRGGBB hex, not {s:?}")))
    }
}

/// Whether text reads right to left: its first strongly directional
/// character is Hebrew, Arabic, Syriac, Thaana, N'Ko or another RTL script.
pub(crate) fn is_rtl_text(s: &str) -> bool {
    for c in s.chars() {
        let u = c as u32;
        let rtl = matches!(u,
            0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF);
        if rtl && c.is_alphabetic() {
            return true;
        }
        if c.is_alphabetic() {
            return false;
        }
    }
    false
}

/// An element rebuilt with some children (by local name) removed and others
/// added at their place in `order` (a schema sequence; unknown children
/// rank last, so known ones go before extensions). Attributes and every
/// kept child are copied as written; whitespace between children is not.
pub(crate) fn rebuild_children(
    e: &Element,
    src: &str,
    order: &[&str],
    remove: &[&str],
    add: Vec<(&str, String)>,
) -> String {
    rebuild_element(e, src, &[], &[], order, remove, add)
}

/// [`rebuild_children`], also setting and removing attributes.
pub(crate) fn rebuild_element(
    e: &Element,
    src: &str,
    set_attrs: &[(&str, &str)],
    remove_attrs: &[&str],
    order: &[&str],
    remove: &[&str],
    add: Vec<(&str, String)>,
) -> String {
    let rank = |name: &str| order.iter().position(|o| *o == name).unwrap_or(order.len());
    let mut kids: Vec<(usize, String)> = e
        .elements()
        .filter(|c| !remove.contains(&c.local_name()))
        .map(|c| (rank(c.local_name()), c.outer(src).to_string()))
        .collect();
    for (name, xml) in add {
        let r = rank(name);
        let at = kids.iter().position(|(k, _)| *k > r).unwrap_or(kids.len());
        kids.insert(at, (r, xml));
    }
    let body: String = kids.into_iter().map(|(_, x)| x).collect();
    if body.is_empty() {
        e.rebuild_start_tag(set_attrs, remove_attrs, true)
    } else {
        format!(
            "{}{body}</{}>",
            e.rebuild_start_tag(set_attrs, remove_attrs, false),
            e.name
        )
    }
}

/// The prefix bound to a namespace on an element (`a` for DrawingML).
pub(crate) fn prefix_for(root: &Element, uri: &str) -> Option<String> {
    root.attrs
        .iter()
        .find(|a| a.value() == uri && a.name.starts_with("xmlns:"))
        .map(|a| a.name["xmlns:".len()..].to_string())
}

/// `pfx:name`, or `name` when the prefix is empty.
pub(crate) fn q(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_string()
    } else {
        format!("{prefix}:{name}")
    }
}

/// The relationship type base (`…/officeDocument/2006/relationships`) a
/// package's relationships use: transitional or strict.
pub(crate) fn rel_base_of(types: impl IntoIterator<Item = String>) -> String {
    // Only the two officeDocument bases count: Microsoft's own
    // (`…/office/2007/relationships/media`, `…/2018/10/relationships/…`)
    // would give a type no reader knows.
    types
        .into_iter()
        .find_map(|t| {
            let (b, _) = t.rsplit_once('/')?;
            [REL_BASE, REL_BASE_STRICT].into_iter().find(|c| *c == b)
        })
        .unwrap_or(REL_BASE)
        .to_string()
}

/// The officeDocument relationship type bases: transitional and strict.
const REL_BASE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const REL_BASE_STRICT: &str = "http://purl.oclc.org/ooxml/officeDocument/relationships";

impl Patcher {
    /// The first `{stem}{n}{ext}` with no part and no relationships part.
    /// Names this batch removed are not reused: a name both removed and
    /// added would read as neither.
    pub(crate) fn fresh_part_name(&self, stem: &str, ext: &str) -> String {
        let taken = |name: &str| {
            self.work.canonical_name(name).is_some()
                || self.removed.iter().any(|r| r.eq_ignore_ascii_case(name))
        };
        let mut n = 1u32;
        loop {
            let candidate = format!("{stem}{n}{ext}");
            if !taken(&candidate) && !taken(&rels_part_name(&candidate)) {
                return candidate;
            }
            n += 1;
        }
    }

    /// A fresh `{dir}/image{n}.{ext}`: the first `n` whose stem
    /// `{dir}/image{n}.` no part (nor relationships part) holds or this
    /// batch removed, whatever its extension.
    pub(crate) fn fresh_media_part_name(&self, dir: &str, ext: &str) -> String {
        // A content type override names a part too, even one that is gone:
        // a new part under its name would take its type, not the default.
        let overrides: Vec<String> = self
            .work
            .xml_opt("[Content_Types].xml")
            .ok()
            .flatten()
            .map(|ct| {
                ct.root
                    .children_named("Override")
                    .filter_map(|o| o.attr("PartName").map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let stems: std::collections::HashSet<String> = self
            .work
            .part_names()
            .map(str::to_string)
            .chain(self.removed.iter().cloned())
            .chain(overrides)
            .filter_map(|name| {
                let lower = name.trim_start_matches('/').to_ascii_lowercase();
                // `ppt/media/image3.png` and `ppt/media/_rels/image3.png.rels`
                // both take stem 3.
                let file = lower.strip_prefix(&format!("{}/", dir.to_ascii_lowercase()))?;
                let file = file.strip_prefix("_rels/").unwrap_or(file);
                let n = file.strip_prefix("image")?.split('.').next()?;
                (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                    .then(|| n.trim_start_matches('0').to_string())
            })
            .collect();
        let mut n = 1u32;
        loop {
            if !stems.contains(&n.to_string()) {
                return format!("{dir}/image{n}.{ext}");
            }
            n += 1;
        }
    }

    /// Make sure `[Content_Types].xml` gives `part` the type
    /// `content_type`: an extension default when the package has none for
    /// `ext`, or a part override when its default says something else.
    pub(crate) fn ensure_default_content_type(
        &mut self,
        part: &str,
        ext: &str,
        content_type: &str,
    ) -> Result<(), PatchError> {
        let ct = self.work.xml("[Content_Types].xml")?;
        let existing = ct.root.children_named("Default").find(|d| {
            d.attr("Extension")
                .is_some_and(|e| e.eq_ignore_ascii_case(ext))
        });
        if let Some(d) = existing {
            let same = d
                .attr("ContentType")
                .is_some_and(|t| t.trim().eq_ignore_ascii_case(content_type));
            return if same {
                Ok(())
            } else {
                self.add_override(part, content_type)
            };
        }
        let xml = format!(
            r#"<Default Extension="{}" ContentType="{}"/>"#,
            escape_attr(ext),
            escape_attr(content_type)
        );
        let root = &ct.root;
        let edit = if root.self_closing {
            Splice::replace(
                root.start,
                root.end,
                format!(
                    "{}{xml}</{}>",
                    root.rebuild_start_tag(&[], &[], false),
                    root.name
                ),
            )
        } else {
            // Defaults go first, before any override.
            let at = root
                .children_named("Override")
                .next()
                .map_or(root.close_start, |o| o.start);
            Splice::insert(at, xml)
        };
        let bytes = ct.splice(vec![edit])?;
        self.set_part("[Content_Types].xml", bytes)
    }

    /// Add a relationship from `source` to the part `target`; its new id.
    pub(crate) fn add_relationship(
        &mut self,
        source: &str,
        rel_type: &str,
        target: &str,
    ) -> Result<String, PatchError> {
        let target = relative_target(source, target);
        self.add_relationship_xml(source, |id| {
            format!(
                r#"<Relationship Id="{id}" Type="{}" Target="{}"/>"#,
                escape_attr(rel_type),
                escape_attr(&target)
            )
        })
    }

    /// Add an external relationship (`TargetMode="External"`) from `source`
    /// to the address `target`, kept as written; its new id.
    pub(crate) fn add_external_relationship(
        &mut self,
        source: &str,
        rel_type: &str,
        target: &str,
    ) -> Result<String, PatchError> {
        self.add_relationship_xml(source, |id| {
            format!(
                r#"<Relationship Id="{id}" Type="{}" Target="{}" TargetMode="External"/>"#,
                escape_attr(rel_type),
                escape_attr(target)
            )
        })
    }

    /// Add the relationship `rel(id)` writes under a fresh id of `source`,
    /// creating its relationships part if needed; the id.
    fn add_relationship_xml(
        &mut self,
        source: &str,
        rel: impl FnOnce(&str) -> String,
    ) -> Result<String, PatchError> {
        let rels_name = rels_part_name(source);
        let mut used: std::collections::HashSet<String> = self
            .work
            .rels_for(source)?
            .into_iter()
            .map(|r| r.id)
            .collect();
        // Ids the source already names (a dangling `r:id` among them) are
        // taken too: reusing one would bring a broken reference to life.
        let lower_name = source.to_ascii_lowercase();
        if lower_name.ends_with(".xml") {
            if let Some(doc) = self.work.xml_opt(source)? {
                for e in std::iter::once(&doc.root).chain(doc.root.descendants()) {
                    for a in &e.attrs {
                        if a.name.contains(':') && !a.name.starts_with("xmlns") {
                            used.insert(a.value().to_string());
                        }
                    }
                }
            }
        }
        // Ids are compared case-sensitively but some readers do not: avoid
        // any case-insensitive clash too.
        let lower: std::collections::HashSet<String> =
            used.iter().map(|u| u.to_ascii_lowercase()).collect();
        let mut k = 1u32;
        let id = loop {
            let id = format!("rId{k}");
            if !lower.contains(&id.to_ascii_lowercase()) {
                break id;
            }
            k += 1;
        };
        let rel = rel(&id);
        match self.work.xml_opt(&rels_name)? {
            Some(doc) => {
                let edit = if doc.root.self_closing {
                    Splice::replace(
                        doc.root.start,
                        doc.root.end,
                        format!(
                            "{}{rel}</{}>",
                            doc.root.rebuild_start_tag(&[], &[], false),
                            doc.root.name
                        ),
                    )
                } else {
                    Splice::insert(doc.root.close_start, rel)
                };
                let bytes = doc.splice(vec![edit])?;
                self.set_part(&rels_name, bytes)?;
            }
            None => {
                let xml = format!(
                    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rel}</Relationships>"#
                );
                self.add_part(&rels_name, xml.into_bytes())?;
            }
        }
        Ok(id)
    }

    /// Remove every relationship of `source` whose target is `target`.
    pub(crate) fn remove_relationships_to(
        &mut self,
        source: &str,
        target: &str,
    ) -> Result<(), PatchError> {
        let rels_name = rels_part_name(source);
        let Some(doc) = self.work.xml_opt(&rels_name)? else {
            return Ok(());
        };
        let edits: Vec<Splice> = doc
            .root
            .children_named("Relationship")
            .filter(|r| {
                !matches!(r.attr("TargetMode"), Some("External"))
                    && r.attr("Target")
                        .map(|t| crate::package::resolve_target(source, t))
                        .is_some_and(|t| t.eq_ignore_ascii_case(target))
            })
            .map(|r| Splice::replace(r.start, r.end, ""))
            .collect();
        if !edits.is_empty() {
            let bytes = doc.splice(edits)?;
            self.set_part(&rels_name, bytes)?;
        }
        Ok(())
    }

    /// Declare a part's content type.
    pub(crate) fn add_override(
        &mut self,
        part: &str,
        content_type: &str,
    ) -> Result<(), PatchError> {
        let ct = self.work.xml("[Content_Types].xml")?;
        let xml = format!(
            r#"<Override PartName="/{}" ContentType="{}"/>"#,
            escape_attr(part),
            escape_attr(content_type)
        );
        // A stale override for the name (a part removed earlier) is
        // replaced, never doubled.
        let target = format!("/{}", part.trim_start_matches('/'));
        let existing = ct.root.children_named("Override").find(|o| {
            o.attr("PartName")
                .is_some_and(|p| p.eq_ignore_ascii_case(&target))
        });
        let edit = match existing {
            Some(o) => Splice::replace(o.start, o.end, xml),
            None => Splice::insert(ct.root.close_start, xml),
        };
        let bytes = ct.splice(vec![edit])?;
        self.set_part("[Content_Types].xml", bytes)
    }

    /// Remove a part's content type override, if it has one.
    pub(crate) fn remove_override(&mut self, part: &str) -> Result<(), PatchError> {
        let ct = self.work.xml("[Content_Types].xml")?;
        let target = format!("/{}", part.trim_start_matches('/'));
        let edits: Vec<Splice> = ct
            .root
            .children_named("Override")
            .filter(|o| {
                o.attr("PartName")
                    .is_some_and(|p| p.eq_ignore_ascii_case(&target))
            })
            .map(|o| Splice::replace(o.start, o.end, ""))
            .collect();
        if !edits.is_empty() {
            let bytes = ct.splice(edits)?;
            self.set_part("[Content_Types].xml", bytes)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rtl_detection() {
        assert!(is_rtl_text("مرحبا بالعالم"));
        assert!(is_rtl_text("  123 שלום"));
        assert!(!is_rtl_text("Hello مرحبا"));
        assert!(!is_rtl_text("123"));
    }

    #[test]
    fn rel_bases_are_the_office_document_ones_only() {
        let t = |v: &[&str]| rel_base_of(v.iter().map(|s| s.to_string()));
        let ms = "http://schemas.microsoft.com/office/2018/10/relationships/comments";
        let ms2 = "http://schemas.microsoft.com/office/2007/relationships/media";
        let tr = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout";
        let st = "http://purl.oclc.org/ooxml/officeDocument/relationships/slideLayout";
        assert_eq!(t(&[ms, ms2, tr]), REL_BASE);
        assert_eq!(t(&[ms, st]), REL_BASE_STRICT);
        assert_eq!(t(&[st, tr]), REL_BASE_STRICT);
        assert_eq!(t(&[ms, ms2]), REL_BASE);
        assert_eq!(t(&[]), REL_BASE);
        // A base that merely starts like one is not one.
        assert_eq!(
            t(&["http://schemas.openxmlformats.org/officeDocument/2006/relationships/x/y"]),
            REL_BASE
        );
        assert_eq!(
            t(&[
                "http://purl.oclc.org/ooxml/officeDocument/relationships/x/y",
                st
            ]),
            REL_BASE_STRICT
        );
    }

    #[test]
    fn a_dangling_override_holds_its_media_stem() {
        let mut pkg = OfficePackage::from_bytes(&crate::blank::blank_pptx()).unwrap();
        let fresh =
            |pkg: OfficePackage| Patcher::new(pkg).fresh_media_part_name("ppt/media", "png");
        assert_eq!(fresh(pkg.clone()), "ppt/media/image1.png");
        let ct = String::from_utf8(pkg.part("[Content_Types].xml").unwrap().to_vec()).unwrap();
        let ct = ct.replace(
            "</Types>",
            r#"<Override PartName="/ppt/media/image1.png" ContentType="image/x-other"/><Override PartName="/PPT/Media/IMAGE2.gif" ContentType="image/gif"/></Types>"#,
        );
        pkg.set_part_data("[Content_Types].xml", ct.into_bytes())
            .unwrap();
        assert_eq!(fresh(pkg), "ppt/media/image3.png");
    }

    #[test]
    fn colors() {
        assert_eq!(color(0, "c", "#ff00aa").unwrap(), "FF00AA");
        assert!(color(0, "c", "red").is_err());
    }

    #[test]
    fn a_quote_is_whole_when_short_and_cut_when_long() {
        for short in [
            "",
            "it's \"so\"\n",
            "é🙂\u{2028}",
            &"x".repeat(QUOTED_CHARS),
        ] {
            assert_eq!(format!("{:?}", Quoted(short)), format!("{short:?}"));
            assert_eq!(clipped(short), short);
        }
        let x = "x".repeat(QUOTED_CHARS);
        assert_eq!(
            format!("{:?}", Quoted(&"x".repeat(100_000))),
            format!("\"{x}…\"")
        );
        assert_eq!(clipped(&"x".repeat(100_000)), format!("{x}…"));
        // An escape counts as long as it is written, and is never split.
        for (c, escape) in [
            ("\n", "\\n"),
            ("\"", "\\\""),
            ("\\", "\\\\"),
            ("\u{1b}", "\\u{1b}"),
            ("\u{2028}", "\\u{2028}"),
        ] {
            assert_eq!(
                format!("{:?}", Quoted(&c.repeat(1_000))),
                format!("\"{}…\"", escape.repeat(QUOTED_CHARS / escape.len()))
            );
        }
        assert_eq!(
            format!("{:?}", Quoted(&"🙂".repeat(1_000))),
            format!("\"{}…\"", "🙂".repeat(QUOTED_CHARS))
        );
    }

    #[test]
    fn two_texts_that_differ_late_are_quoted_where_they_do() {
        let pair = |a: &str, b: &str| quoted_pair(a, b).map(|q| q.trim_matches('"').to_owned());
        let shared = "s".repeat(1_000);
        let lead = "s".repeat(SHARED_CHARS);
        // Past what the `…`, and what they share, leave of an excerpt.
        let rest = QUOTED_CHARS - 1 - SHARED_CHARS;
        let (a, b) = (
            format!("{shared}30 days"),
            format!("{shared}45{}", "x".repeat(500)),
        );
        assert_eq!(
            pair(&a, &b),
            [
                format!("…{lead}30 days"),
                format!("…{lead}45{}…", "x".repeat(rest - 2))
            ]
        );
        assert_eq!(
            clipped_pair(&a, &b),
            pair(&a, &b),
            "the same without the quotes"
        );
        // One that ends where the other goes on.
        assert_eq!(
            pair(&shared, &a),
            [format!("…{lead}"), format!("…{lead}30 days")]
        );
        // Characters of several bytes that share their first ones.
        assert_eq!(
            pair(
                &format!("{}é", "🙂".repeat(100)),
                &format!("{}è", "🙂".repeat(100))
            ),
            ["é", "è"].map(|c| format!("…{}{c}", "🙂".repeat(SHARED_CHARS)))
        );
        // An escape before the place they differ is whole or not there.
        for c in ["\n", "\"", "\u{1b}", "\u{2028}"] {
            let escape = c.escape_debug().to_string();
            let lead = escape.repeat(SHARED_CHARS / escape.len());
            let [a, b] = ["a", "b"].map(|end| format!("{}{end}", c.repeat(200)));
            assert_eq!(
                quoted_pair(&a, &b),
                ["a", "b"].map(|end| format!("\"…{lead}{end}\""))
            );
        }
    }

    #[test]
    fn two_texts_are_quoted_from_their_start_where_that_shows_the_difference() {
        let long = "x".repeat(500);
        let most = QUOTED_CHARS - DIFFERING_CHARS;
        for (a, b) in [
            // Both whole, however late they differ.
            (
                format!("{}a", "s".repeat(QUOTED_CHARS - 1)),
                format!("{}b", "s".repeat(QUOTED_CHARS - 1)),
            ),
            ("".to_owned(), long.clone()),
            (format!("a{long}"), format!("b{long}")),
            // The most they share and are still said from there.
            (
                format!("{}a{long}", "s".repeat(most)),
                format!("{}b{long}", "s".repeat(most)),
            ),
        ] {
            let heads = [&a, &b].map(|t| format!("{:?}", Quoted(t)));
            assert_eq!(quoted_pair(&a, &b), heads);
            assert_eq!(clipped_pair(&a, &b), [clipped(&a), clipped(&b)]);
        }
        let s = "s".repeat(most + 1);
        let [a, _] = quoted_pair(&format!("{s}a{long}"), &format!("{s}b{long}"));
        assert!(a.starts_with("\"…"), "{a}");
    }

    #[test]
    fn two_excerpts_differ_and_stay_within_their_characters() {
        let fills = ["s", "é", "🙂", "\n", "'", "\u{2028}", "e\u{301}"];
        for fill in fills {
            for n in 0..150 {
                let shared = fill.repeat(n);
                for (a, b) in [("a", "b"), ("", "b"), ("a", ""), ("\u{1b}", "é")] {
                    for tail in ["", "t", &"t".repeat(200)] {
                        let (a, b) = (format!("{shared}{a}{tail}"), format!("{shared}{b}{tail}"));
                        if a == b {
                            continue;
                        }
                        let [x, y] = quoted_pair(&a, &b);
                        assert_ne!(x, y, "{fill:?} {n}");
                        for said in [x, y] {
                            // The quotes, and the `…` at the end.
                            assert!(said.chars().count() <= QUOTED_CHARS + 3, "{said}");
                        }
                    }
                }
            }
        }
    }
}
