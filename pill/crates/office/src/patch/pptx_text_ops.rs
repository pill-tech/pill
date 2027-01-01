//! Editing a shape's words in place: characters of one paragraph, or from
//! one paragraph into another, replaced with new ones. Lines are split,
//! joined, added and taken away this way, every run and paragraph the edit
//! does not touch kept as it is.

use crate::pptx;
use crate::xml::{escape_text, Attr, Element, Splice};

use super::util::quoted_pair;
use super::{
    check_text, invalid, precondition, text_props_as, unsupported, PatchError, Patcher, LINKS,
};

/// What a paragraph holds: a run, a line break (one character), a field, or
/// something else (an inline equation, an extension), which holds no text
/// this reads.
struct Piece<'a> {
    e: &'a Element,
    /// Its first character's place in the paragraph.
    at: usize,
    text: Vec<char>,
    /// Text alone, so it may be written again.
    plain: bool,
}

impl<'a> Piece<'a> {
    fn end(&self) -> usize {
        self.at + self.text.len()
    }

    fn is_run(&self) -> bool {
        self.e.local_name() == "r"
    }

    fn rpr(&self) -> Option<&'a Element> {
        self.e.child("rPr")
    }

    /// Its formatting as written.
    fn look(&self, src: &str) -> String {
        self.rpr()
            .map(|r| r.outer(src).to_string())
            .unwrap_or_default()
    }

    /// Its links as written; empty for none.
    fn link(&self, src: &str) -> String {
        self.rpr()
            .into_iter()
            .flat_map(Element::elements)
            .filter(|e| LINKS.contains(&e.local_name()))
            .map(|e| e.outer(src))
            .collect()
    }
}

struct Line<'a> {
    p: &'a Element,
    pieces: Vec<Piece<'a>>,
}

impl<'a> Line<'a> {
    fn of(p: &'a Element) -> Self {
        let mut pieces = Vec::new();
        let mut at = 0;
        for e in p.elements() {
            let words = || -> Vec<char> {
                e.child("t")
                    .map(|t| t.text().chars().collect())
                    .unwrap_or_default()
            };
            let (text, plain) = match e.local_name() {
                "pPr" | "endParaRPr" => continue,
                "r" => (
                    words(),
                    e.elements().all(|c| matches!(c.local_name(), "rPr" | "t")),
                ),
                "br" => (vec!['\u{b}'], true),
                "fld" => (words(), false),
                _ => (Vec::new(), false),
            };
            let piece = Piece { e, at, text, plain };
            at = piece.end();
            pieces.push(piece);
        }
        Line { p, pieces }
    }

    fn len(&self) -> usize {
        self.pieces.last().map_or(0, Piece::end)
    }

    fn mark(&self) -> Option<&'a Element> {
        self.p.child("endParaRPr")
    }

    /// The start tag, open.
    fn open(&self, src: &str) -> String {
        if self.p.self_closing {
            self.p.rebuild_start_tag(&[], &[], false)
        } else {
            src[self.p.start..self.p.open_end].to_string()
        }
    }

    /// Everything after the start tag up to the first `n` pieces' end: the
    /// paragraph's properties, and those pieces.
    fn head<'s>(&self, src: &'s str, n: usize) -> &'s str {
        let end = match n.checked_sub(1) {
            Some(k) => self.pieces[k].e.end,
            None => self.p.child("pPr").map_or(self.p.open_end, |e| e.end),
        };
        &src[self.p.open_end..end]
    }

    /// The pieces from `n` on.
    fn tail<'s>(&self, src: &'s str, n: usize) -> &'s str {
        match (self.pieces.get(n), self.pieces.last()) {
            (Some(x), Some(last)) => &src[x.e.start..last.e.end],
            _ => "",
        }
    }
}

/// New text on its way into a paragraph.
enum Bit {
    Run { rpr: String, text: String },
    Break { rpr: String },
}

/// Puts text at the end of a line, in one run with what is there when it
/// looks the same.
fn push(line: &mut Vec<Bit>, look: &str, more: &str) {
    if more.is_empty() {
        return;
    }
    match line.last_mut() {
        Some(Bit::Run { rpr, text }) if rpr == look => text.push_str(more),
        _ => line.push(Bit::Run {
            rpr: look.to_string(),
            text: more.to_string(),
        }),
    }
}

/// Writes text from the last of `lines` on: `\n` starts another, `\u{b}`
/// breaks one.
fn write(lines: &mut Vec<Vec<Bit>>, look: &str, text: &str) {
    for (k, para) in text.split('\n').enumerate() {
        if k > 0 {
            lines.push(Vec::new());
        }
        let line = lines.last_mut().expect("never empty");
        for (k, seg) in para.split('\u{b}').enumerate() {
            if k > 0 {
                line.push(Bit::Break {
                    rpr: look.to_string(),
                });
            }
            push(line, look, seg);
        }
    }
}

fn bits_xml(p: &Element, line: &[Bit]) -> String {
    let [r, t, br] = ["r", "t", "br"].map(|n| p.qualify(n));
    line.iter()
        .map(|bit| match bit {
            Bit::Run { rpr, text } => {
                format!("<{r}>{rpr}<{t}>{}</{t}></{r}>", escape_text(text))
            }
            Bit::Break { rpr } if rpr.is_empty() => format!("<{br}/>"),
            Bit::Break { rpr } => format!("<{br}>{rpr}</{br}>"),
        })
        .collect()
}

/// A letter that carries a word on, as the editor's own `IN_WORD`: scripts
/// written with no spaces between words have none.
fn in_word(c: char) -> bool {
    !matches!(c, '\u{964}' | '\u{965}' | '\u{e00}'..='\u{109f}' | '\u{1780}'..='\u{17ff}' | '\u{2e80}'..)
        && (c.is_alphanumeric()
            || matches!(c, '\u{300}'..='\u{36f}' | '\u{900}'..='\u{dff}' | '\u{200c}' | '\u{200d}'))
}

/// Whether text properties say how text looks, not only its language and
/// its proofing.
fn says_look(e: &Element) -> bool {
    const QUIET: [&str; 9] = [
        "lang", "altLang", "dirty", "err", "noProof", "smtClean", "smtId", "bmk", "kumimoji",
    ];
    e.attrs
        .iter()
        .any(|a| !QUIET.contains(&a.name.as_str()) && !a.name.starts_with("xmlns"))
        || e.elements()
            .any(|c| c.local_name() != "extLst" && !LINKS.contains(&c.local_name()))
}

/// Whether an end mark was left by plain words ([`plain_mark`]), so the next
/// ones are plain too: it says nothing at all (`<a:endParaRPr/>`), or its
/// language alone in two tags with nothing between and a space before the
/// first one's `>`. Most blank lines say their language, in one tag, and
/// nothing of how they look; so does a mark in two tags with no such space,
/// which is what taking a link out of one leaves (`pptx_replace_text`, whose
/// bytes must stay as they are: `Blank::AsFirst`).
fn says_plain(e: &Element, src: &str) -> bool {
    let spelled = if e.attrs.is_empty() {
        e.self_closing
    } else {
        e.open_end == e.close_start && src[..e.open_end].ends_with(" >")
    };
    spelled && !says_look(e)
}

/// The end mark of a line whose plain words (`e`, their properties) are
/// gone, as [`says_plain`] reads it. Any program reads it as it does the one
/// tag; written again by another, it is a blank line's as any other.
fn plain_mark(e: &Element, src: &str) -> String {
    let close = e.open_end - if e.self_closing { 2 } else { 1 };
    let attrs = src[e.start + 1 + e.name.len()..close].trim_end();
    let name = e.qualify("endParaRPr");
    match attrs {
        "" => format!("<{name}/>"),
        _ => format!("<{name}{attrs} ></{name}>"),
    }
}

/// Text properties as another element ([`text_props_as`]), without their
/// links. With nothing left inside it is one tag, so that what looks the
/// same is written the same; but for an end mark that said a link alone,
/// which in one would say its line is plain ([`says_plain`]).
fn look_as(e: &Element, src: &str, local: &str) -> String {
    if e.self_closing || e.elements().any(|c| !LINKS.contains(&c.local_name())) {
        return text_props_as(e, src, local, &LINKS);
    }
    let attrs = src[e.start + 1 + e.name.len()..e.open_end - 1].trim_end();
    let name = e.qualify(local);
    match (attrs, local) {
        ("", "endParaRPr") => format!("<{name}></{name}>"),
        _ => format!("<{name}{attrs}/>"),
    }
}

/// The start tag of two lines joined: the first's, with the namespaces the
/// last one declares for what is kept of it. None where one name stands for
/// two namespaces, or the last says how it is read by programs that do not
/// know all of it (`mc:Ignorable`) and the first does not say the same.
fn joined_open(root: &Element, src: &str, first: &Line, last: &Line) -> Option<String> {
    let is_ns = |name: &str| name == "xmlns" || name.starts_with("xmlns:");
    // What a name stands for around both lines.
    let mut around: Vec<&Attr> = Vec::new();
    let mut at = Some(root);
    while let Some(e) = at.filter(|e| e.start != first.p.start) {
        around.extend(e.attrs.iter().filter(|a| is_ns(&a.name)));
        at = e
            .elements()
            .find(|c| c.start <= first.p.start && first.p.end <= c.end);
    }
    let meant = |l: &Line<'_>, name: &str| {
        let outer = || {
            around
                .iter()
                .rev()
                .find(|a| a.name == name)
                .map(|a| a.value())
        };
        l.p.attr(name).or_else(outer).map(str::to_string)
    };
    let mut add = Vec::new();
    for a in first.p.attrs.iter().chain(&last.p.attrs) {
        let name = a.name.as_str();
        if is_ns(name) {
            match (meant(first, name), meant(last, name)) {
                (None, Some(uri)) => add.push((name, uri)),
                (Some(one), Some(other)) if one != other => return None,
                _ => {}
            }
        } else if matches!(
            name.rsplit(':').next(),
            Some("Ignorable" | "ProcessContent" | "MustUnderstand")
        ) && first.p.attr(name) != last.p.attr(name)
        {
            return None;
        }
    }
    if add.is_empty() {
        return Some(first.open(src));
    }
    let add: Vec<(&str, &str)> = add.iter().map(|(n, v)| (*n, v.as_str())).collect();
    Some(first.p.rebuild_start_tag(&add, &[], false))
}

/// What a run looks like: its properties, when it has any.
type Look<'a> = Option<&'a Element>;

/// The look of words put in `body[n]` after its first `left` pieces, where
/// no run touches them: the nearest run's in the line, before them first;
/// in a line with none, what the line itself says (a field, a break or its
/// end mark); in one that says nothing, the nearest line's. A break or an
/// end mark with its language alone says nothing, as most blank lines', but
/// for a mark plain words left ([`says_plain`]).
/// None when the body says nothing at all.
fn nearby<'a>(body: &[Line<'a>], src: &str, n: usize, left: usize) -> Option<Look<'a>> {
    let worded = |x: &&Piece<'a>| x.is_run() && !x.text.is_empty();
    let (before, after) = body[n].pieces.split_at(left);
    let beside = || before.iter().rev().chain(after);
    if let Some(run) = beside().find(worded) {
        return Some(run.rpr());
    }
    let says = |x: &&Piece| x.e.local_name() == "fld" || x.rpr().is_some_and(says_look);
    let mark = body[n].mark();
    let own = beside()
        .filter(says)
        .find_map(Piece::rpr)
        .or_else(|| mark.filter(|m| says_look(m) || says_plain(m, src)));
    if let Some(own) = own {
        return Some(Some(own));
    }
    let above = body[..n].iter().rev();
    above
        .filter_map(|l| l.pieces.iter().rev().find(worded))
        .chain(
            body[n + 1..]
                .iter()
                .filter_map(|l| l.pieces.iter().find(worded)),
        )
        .map(Piece::rpr)
        .next()
        // No words anywhere: the line's language is still its own.
        .or_else(|| beside().find_map(Piece::rpr).or(mark).map(Some))
}

impl Patcher {
    /// Replace the characters from `from` to `to` (paragraph, character) of
    /// a shape's text.
    ///
    /// - New words take the look of the first run they replace, else of the
    ///   run they are put in or after. Put at a link's edge they stay out of
    ///   it, but for letters that carry its last word on.
    /// - A line added takes the properties of the one it is split from. Of
    ///   two lines joined, the first's stand (its attributes too), unless
    ///   nothing of it is left.
    /// - A line left with no words keeps their look on its end mark, for the
    ///   next ones.
    /// - New text and the runs it touches are one run where they look the
    ///   same, so saving as one types does not pile runs up.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn pptx_replace_range(
        &mut self,
        i: usize,
        slide_index: usize,
        at: usize,
        from: (usize, usize),
        to: (usize, usize),
        expect_text: &str,
        new_text: &str,
    ) -> Result<(), PatchError> {
        // `\u{b}` (a soft line break) is not XML-safe as a character; it is
        // written as `a:br`, so it is checked as the line break it becomes.
        check_text(i, "new text", &new_text.replace('\u{b}', "\n"), 1_000_000)?;
        let part = self.slide_part(i, slide_index)?;
        let doc = self.work.xml(&part)?;
        let tree = pptx::sp_tree(&doc).ok_or_else(|| unsupported(i, "slide has no shape tree"))?;
        let shape = pptx::top_shapes(tree)[at];
        let tx = shape
            .child("txBody")
            .ok_or_else(|| unsupported(i, format!("shape {at} has no text frame")))?;
        let src = &doc.src;
        let body: Vec<Line> = tx.children_named("p").map(Line::of).collect();

        // The range, and that it reads as expected.
        let multi = from.0 != to.0;
        let span = if multi {
            format!("{}..{}:{}", from.1, to.0, to.1)
        } else {
            format!("{}..{}", from.1, to.1)
        };
        for n in [from.0, to.0] {
            if n >= body.len() {
                return Err(precondition(i, format!("shape {at} has no paragraph {n}")));
            }
        }
        if from > to {
            return Err(invalid(i, format!("range {span} runs backwards")));
        }
        for (n, c) in [from, to] {
            if c > body[n].len() {
                return Err(precondition(
                    i,
                    format!(
                        "range {span} is outside paragraph {n}'s {} characters",
                        body[n].len()
                    ),
                ));
            }
        }
        let mut have = String::new();
        for (n, line) in body.iter().enumerate().take(to.0 + 1).skip(from.0) {
            if n > from.0 {
                have.push('\n');
            }
            let start = if n == from.0 { from.1 } else { 0 };
            let end = if n == to.0 { to.1 } else { line.len() };
            let text = line.pieces.iter().flat_map(|x| &x.text);
            have.extend(text.skip(start).take(end - start));
        }
        if have != expect_text {
            let [have, expect_text] = quoted_pair(&have, expect_text);
            return Err(precondition(
                i,
                format!(
                    "paragraph {} reads {have} at {span}, expected {expect_text}",
                    from.0
                ),
            ));
        }
        if from == to && new_text.is_empty() {
            return Ok(());
        }

        // What stays: the first line's pieces before `left`, the last one's
        // from `right` on, and what is cut of the pieces at either end.
        let (first, last) = (&body[from.0], &body[to.0]);
        let (mut left, mut right) = if from == to {
            let at = from.1;
            let runs = || first.pieces.iter().enumerate().filter(|(_, x)| x.is_run());
            let in_or_after = runs().find(|(_, x)| x.at < at && at <= x.end());
            match in_or_after {
                Some((k, x)) if at < x.end() => (k, k + 1),
                Some((k, _)) => (k + 1, k + 1),
                None => match runs().find(|(_, x)| x.at == at) {
                    Some((k, _)) => (k, k),
                    None => {
                        let k = first.pieces.partition_point(|x| x.end() <= at);
                        let cut = first.pieces.get(k).is_some_and(|x| x.at < at);
                        (k, k + usize::from(cut))
                    }
                },
            }
        } else {
            (
                first.pieces.partition_point(|x| x.end() <= from.1),
                last.pieces.partition_point(|x| x.at < to.1),
            )
        };
        let cut_left = first.pieces.get(left).filter(|x| x.at < from.1);
        let cut_right = right
            .checked_sub(1)
            .map(|k| &last.pieces[k])
            .filter(|x| x.end() > to.1);
        let gone: Vec<&Piece> = if multi {
            first.pieces[left..]
                .iter()
                .chain(body[from.0 + 1..to.0].iter().flat_map(|l| &l.pieces))
                .chain(&last.pieces[..right])
                .collect()
        } else {
            first.pieces[left..right].iter().collect()
        };
        if let Some(x) = gone.iter().find(|x| !x.plain) {
            let what = match x.e.local_name() {
                "fld" => "a field",
                _ => &x.e.name,
            };
            return Err(unsupported(
                i,
                format!("the text holds {what} there; edit it in the full editor"),
            ));
        }
        let left_over = right < last.pieces.len() || cut_right.is_some();

        // The new text's look, and how many of its letters are a link's.
        let replaced = gone.iter().find(|x| x.is_run() && !x.text.is_empty());
        let (look, linked): (Option<Look>, usize) = match replaced {
            Some(run) if from != to => (Some(run.rpr()), usize::MAX),
            _ => {
                let before = cut_left.or_else(|| first.pieces[..left].last());
                let after = cut_right.or_else(|| last.pieces.get(right));
                match (before.filter(|x| x.is_run()), after.filter(|x| x.is_run())) {
                    (Some(run), after) => {
                        let link = run.link(src);
                        let carried = run.text.last().is_some_and(|c| in_word(*c));
                        let inside = after.is_some_and(|x| x.link(src) == link);
                        let linked = if link.is_empty() || inside {
                            usize::MAX
                        } else if carried {
                            new_text.chars().take_while(|c| in_word(*c)).count()
                        } else {
                            0
                        };
                        (Some(run.rpr()), linked)
                    }
                    (None, Some(run)) => (Some(run.rpr()), 0),
                    (None, None) => (nearby(&body, src, from.0, left), 0),
                }
            }
        };
        let rpr = |keep_link: bool| match look.flatten() {
            Some(e) if keep_link && e.local_name() == "rPr" => e.outer(src).to_string(),
            Some(e) => look_as(e, src, "rPr"),
            None => String::new(),
        };

        // The lines written: what is cut on the left, the new text, what is
        // cut on the right.
        let mut lines: Vec<Vec<Bit>> = vec![Vec::new()];
        if let Some(x) = cut_left {
            let kept: String = x.text[..from.1 - x.at].iter().collect();
            push(&mut lines[0], &x.look(src), &kept);
        }
        let own = new_text
            .char_indices()
            .nth(linked)
            .map_or(new_text.len(), |(k, _)| k);
        write(&mut lines, &rpr(true), &new_text[..own]);
        write(&mut lines, &rpr(false), &new_text[own..]);
        if let Some(x) = cut_right {
            let kept: String = x.text[to.1 - x.at..].iter().collect();
            push(lines.last_mut().expect("never empty"), &x.look(src), &kept);
        }
        let count = lines.len();
        // Lines taken away with nothing put in their place: where nothing of
        // the first is left, the last is the one that stays.
        let last_stays = multi
            && new_text.is_empty()
            && left == 0
            && cut_left.is_none()
            && (left_over || to.1 == 0);

        // Runs side by side that look the same become one.
        let plain = |x: &Piece| x.is_run() && x.plain;
        while let Some(x) = left.checked_sub(1).map(|k| &first.pieces[k]) {
            let look = x.look(src);
            let same = plain(x)
                && match lines[0].first() {
                    Some(Bit::Run { rpr, .. }) => *rpr == look,
                    Some(Bit::Break { .. }) => false,
                    None => {
                        count == 1
                            && last
                                .pieces
                                .get(right)
                                .is_some_and(|y| plain(y) && y.look(src) == look)
                    }
                };
            if !same {
                break;
            }
            let words: String = x.text.iter().collect();
            match lines[0].first_mut() {
                Some(Bit::Run { text, .. }) => text.insert_str(0, &words),
                _ => lines[0].push(Bit::Run {
                    rpr: look,
                    text: words,
                }),
            }
            left -= 1;
        }
        while let Some(x) = last.pieces.get(right).filter(|x| plain(x)) {
            let Some(Bit::Run { rpr, text }) = lines[count - 1].last_mut() else {
                break;
            };
            if *rpr != x.look(src) {
                break;
            }
            text.extend(&x.text);
            right += 1;
        }

        let joined = match multi && count == 1 && left_over && !last_stays {
            true => Some(
                joined_open(&doc.root, src, first, last)
                    .ok_or_else(|| unsupported(i, "the two paragraphs cannot be joined"))?,
            ),
            false => None,
        };
        // Whether what is there says words are plain: a shape with none at
        // all says nothing of them.
        let worded = body
            .iter()
            .flat_map(|l| &l.pieces)
            .any(|x| matches!(x.e.local_name(), "r" | "fld") && !x.text.is_empty());
        let plain_words = |e: &Element| says_plain(e, src) || worded && !says_look(e);

        let mut out = String::new();
        for (k, line) in lines.iter().enumerate() {
            let (top, end) = (k == 0, k == count - 1);
            let start_of = if top && !last_stays || !end {
                first
            } else {
                last
            };
            let kept = if top && !last_stays { left } else { 0 };
            let tail = if end { last.tail(src, right) } else { "" };
            // Its end mark: its own, or the look its words had.
            let whose = if end && (left_over || last_stays || !multi || count > 1) {
                last
            } else {
                first
            };
            let mark = whose.mark();
            let was_empty = if end && !top { last } else { start_of };
            let keeps = was_empty.pieces.is_empty() && mark.is_some();
            let empty = kept == 0 && line.is_empty() && tail.is_empty();
            let mark = match look {
                Some(Some(e)) if empty && !keeps && plain_words(e) => plain_mark(e, src),
                Some(Some(e)) if empty && !keeps => look_as(e, src, "endParaRPr"),
                // Words with no properties of their own: the line's language
                // is still its mark's.
                Some(None) if empty && !keeps => match mark.filter(|m| !says_look(m)) {
                    Some(m) => plain_mark(m, src),
                    None => format!("<{}/>", whose.p.qualify("endParaRPr")),
                },
                _ => mark
                    .map(|e| match end {
                        true => e.outer(src).to_string(),
                        false if says_plain(e, src) => plain_mark(e, src),
                        false => look_as(e, src, "endParaRPr"),
                    })
                    .unwrap_or_default(),
            };
            match &joined {
                Some(open) => out.push_str(open),
                None => out.push_str(&start_of.open(src)),
            }
            out.push_str(start_of.head(src, kept));
            out.push_str(&bits_xml(start_of.p, line));
            out.push_str(tail);
            out.push_str(&mark);
            out.push_str(&format!("</{}>", start_of.p.name));
        }
        let bytes = doc.splice(vec![Splice::replace(first.p.start, last.p.end, out)])?;
        self.set_part(&part, bytes)
    }
}
