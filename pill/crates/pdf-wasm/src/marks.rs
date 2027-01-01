//! Letters with marks (Hebrew's points, Arabic's vowels, accents) in a field's
//! words drawn in an embedded face.
//!
//! A mark is shaped with its letter, and Darkline gives the text of both to
//! whichever of their glyphs is drawn first: the mark's, where words read right
//! to left. One glyph draws a mark on every letter and reads as one thing, so
//! each letter with that mark was copied as the first, and the letters' own
//! glyphs as nothing. Here the words are shaped as Darkline shapes them, to say
//! of each glyph which characters are its own (`reads`), and to draw a comb
//! field's letters with their marks on them, a cell each (`seat`), where
//! Darkline gives every character a cell.

use skrifa::MetadataProvider;
use skrifa::instance::{LocationRef, Size};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

/// Whether `c` is a mark set on the letter before it.
pub(crate) fn mark(c: char) -> bool {
    unicode_bidi::bidi_class(c) == unicode_bidi::BidiClass::NSM
}

/// Whether `c` is a mark that isn't seen, such as the grapheme joiner: shaped
/// with its letter like any other, then drawn as the space's glyph, of no width.
pub(crate) fn hidden(c: char) -> bool {
    matches!(c, '\u{34F}' | '\u{17B4}' | '\u{17B5}' | '\u{180B}'..='\u{180D}'
        | '\u{FE00}'..='\u{FE0F}' | '\u{E0100}'..='\u{E01EF}')
}

/// A glyph as it is shaped, its measures in thousandths of an em.
struct Glyph {
    gid: u16,
    /// How far it moves on here, and by its own width.
    adv: f64,
    width: f64,
    dx: f64,
    dy: f64,
    /// The characters that are its own.
    text: String,
}

/// A face the words are drawn in.
pub(crate) struct Face<'a> {
    font: harfrust::FontRef<'a>,
    shaping: harfrust::ShaperData,
    metrics: skrifa::FontRef<'a>,
    /// Thousandths of an em in its unit.
    unit: f64,
}

impl<'a> Face<'a> {
    /// None for a font Darkline can't embed as a subset, having neither of these
    /// outlines: it draws that one's glyphs by other codes, of one byte.
    pub(crate) fn new(bytes: &'a [u8], index: u32) -> Option<Self> {
        let font = harfrust::FontRef::from_index(bytes, index).ok()?;
        let metrics = skrifa::FontRef::from_index(bytes, index).ok()?;
        [b"glyf", b"CFF "]
            .iter()
            .find_map(|tag| metrics.table_data(skrifa::Tag::new(tag)))?;
        let upem = metrics.metrics(Size::unscaled(), LocationRef::default());
        Some(Self {
            shaping: harfrust::ShaperData::new(&font),
            unit: 1000.0 / f64::from(upem.units_per_em.max(16)),
            font,
            metrics,
        })
    }

    /// `line`'s glyphs, left to right, as Darkline shapes them (its `lay`).
    fn lay(&self, line: &str) -> Vec<Glyph> {
        let info = unicode_bidi::BidiInfo::new(line, None);
        let mut out = Vec::new();
        for para in &info.paragraphs {
            let (levels, runs) = info.visual_runs(para, para.range.clone());
            for run in runs {
                let rtl = levels[run.start].is_rtl();
                out.extend(self.shape(&line[run], rtl));
            }
        }
        out
    }

    fn shape(&self, run: &str, rtl: bool) -> Vec<Glyph> {
        use harfrust::Direction::{LeftToRight, RightToLeft};
        let mut buffer = harfrust::UnicodeBuffer::new();
        buffer.push_str(run);
        buffer.set_direction(if rtl { RightToLeft } else { LeftToRight });
        buffer.guess_segment_properties();
        let shaper = self.shaping.shaper(&self.font).build();
        let shaped = shaper.shape(buffer, harfrust::ShapeOptions::new());
        let widths = self
            .metrics
            .glyph_metrics(Size::unscaled(), LocationRef::default());
        let mut clusters: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut out = Vec::new();
        for (g, p) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
            clusters
                .entry(g.cluster as usize)
                .or_default()
                .push(out.len());
            let adv = f64::from(p.x_advance);
            let own = widths.advance_width(skrifa::GlyphId::new(g.glyph_id));
            out.push(Glyph {
                gid: g.glyph_id as u16,
                adv: adv * self.unit,
                width: own.map_or(adv, f64::from) * self.unit,
                dx: f64::from(p.x_offset) * self.unit,
                dy: f64::from(p.y_offset) * self.unit,
                text: String::new(),
            });
        }
        let ends = clusters.keys().skip(1).copied().chain([run.len()]);
        for ((&start, glyphs), end) in clusters.iter().zip(ends) {
            self.share(&run[start..end], glyphs, rtl, &mut out);
        }
        out
    }

    /// Give `text`'s characters to `glyphs` of `all`, which are shaped from it
    /// together. Without marks the first drawn has them all, as Darkline has it.
    fn share(&self, text: &str, glyphs: &[usize], rtl: bool, all: &mut [Glyph]) {
        if !text.contains(mark) {
            all[glyphs[0]].text = text.into();
            return;
        }
        // In the order they are read.
        let mut free = glyphs.to_vec();
        if rtl {
            free.reverse();
        }
        let first = free[0];
        let charmap = self.metrics.charmap();
        // A character drawn by the glyph the face has for it, then the rest: a
        // letter in a joined form, or characters drawn as one glyph.
        let mut rest = Vec::new();
        let mut letter = None;
        for c in text.chars() {
            let gid = charmap.map(c).map(|g| g.to_u32() as u16);
            match free.iter().position(|&i| Some(all[i].gid) == gid) {
                Some(at) => {
                    let i = free.remove(at);
                    all[i].text.push(c);
                    if !mark(c) {
                        letter.get_or_insert(i);
                    }
                }
                None => rest.push(c),
            }
        }
        // A mark's glyph takes no width. Nor does the space's, where it stands for
        // a mark that isn't seen: no other's, or every space would read as it.
        let space = charmap.map(' ').map(|g| g.to_u32() as u16);
        let blank = |g: &Glyph| g.adv == 0.0 && Some(g.gid) == space;
        let mut raised = None;
        for c in rest {
            let (of_marks, unseen) = (mark(c), hidden(c));
            if let Some(at) = free.iter().position(|&i| unseen && blank(&all[i])) {
                all[free.remove(at)].text.push(c);
                continue;
            }
            let like = |&i: &usize| (all[i].adv == 0.0) == of_marks && !blank(&all[i]);
            let next = free.iter().position(like).map(|at| free.remove(at));
            let i = if of_marks {
                raised = next.or(raised);
                raised.or(letter)
            } else {
                letter = next.or(letter).or_else(|| free.pop());
                letter
            };
            all[i.unwrap_or(first)].text.push(c);
        }
    }
}

/// The glyph codes a line of an appearance shows, if it shows words: two bytes
/// each, as Darkline writes a subset's.
fn shown(line: &str) -> Option<Vec<u16>> {
    let (_, ops) = line.split_once(" Td ")?;
    let strings = ops.split('<').skip(1).filter_map(|s| s.split_once('>'));
    let digits: String = strings.map(|(hex, _)| hex).collect();
    let codes = digits.as_bytes().chunks(4);
    codes
        .map(|code| u16::from_str_radix(std::str::from_utf8(code).ok()?, 16).ok())
        .collect()
}

/// A comb field's `cells` as words Darkline takes: each cell's first character,
/// which it gives a cell each, then every cell whole, which has no cell left.
/// Those it still shapes, so the embedded subset has their glyphs.
pub(crate) fn to_seat(cells: &[String]) -> String {
    let firsts = cells.iter().filter_map(|cell| cell.chars().next());
    firsts.collect::<String>() + " " + &cells.join(" ")
}

/// `content`, the appearance drawn of `to_seat(cells)`, with each cell's marks
/// on its letter, and nothing after the last cell. None if it isn't as
/// Darkline draws one.
pub(crate) fn seat(content: &str, face: &Face, cells: &[String]) -> Option<String> {
    // A subset numbers its glyphs as they are first used: in the words as one
    // line, then in each cell's character alone, which may have a glyph the line
    // doesn't (a letter joined to the next there, and one with its mark after).
    let letter = |cell: &String| cell.chars().take(1).collect::<String>();
    let mut codes = HashMap::from([(0, 0)]);
    for line in std::iter::once(to_seat(cells)).chain(cells.iter().map(letter)) {
        for g in face.lay(&line) {
            let next = codes.len() as u16;
            codes.entry(g.gid).or_insert(next);
        }
    }
    let code = |g: &Glyph| codes.get(&g.gid).copied();
    let mut out = String::with_capacity(content.len() * 2);
    let mut left = cells.iter();
    for line in content.split_inclusive('\n') {
        let Some(drawn) = shown(line) else {
            out.push_str(line);
            continue;
        };
        let Some(cell) = left.next() else {
            continue;
        };
        let letter = letter(cell);
        let bare = face.lay(&letter);
        if bare.iter().map(code).collect::<Option<Vec<u16>>>()? != drawn {
            return None;
        }
        if letter == *cell {
            out.push_str(line);
            continue;
        }
        // `x y Td /face size Tf [<…>] TJ /font size Tf`
        let (at, ops) = line.split_once(" Td ")?;
        let (font, rest) = ops.split_once(" Tf ")?;
        let size: f64 = font.rsplit(' ').next()?.parse().ok()?;
        let after = &rest[rest.rfind(" /")?..];
        let _ = write!(out, "{at} Td {font} Tf");
        let glyphs = face.lay(cell);
        // The letter was centred by its own width.
        let wide = |glyphs: &[Glyph]| glyphs.iter().map(|g| g.adv).sum::<f64>();
        let mut kern = (wide(&bare) - wide(&glyphs)) / 2.0;
        for g in &glyphs {
            kern += g.dx;
            let back = if kern.abs() > 0.005 {
                format!("{:.2}", -kern)
            } else {
                String::new()
            };
            let show = format!("[{back}<{:04X}>] TJ", code(g)?);
            let _ = match g.dy {
                0.0 => write!(out, " {show}"),
                dy => write!(out, " {:.2} Ts {show} 0 Ts", dy * size / 1000.0),
            };
            kern = g.adv - g.dx - g.width;
        }
        out.push_str(after);
    }
    left.next().is_none().then_some(out)
}

/// The lines words are drawn in.
pub(crate) enum Lines<'a> {
    /// These, a line each, as many of them as there is room for.
    Each(Vec<&'a str>),
    /// These, broken at spaces to fit.
    Broken(Vec<&'a str>),
}

/// What each glyph code of `content`, drawn in `face`, reads as: the characters
/// it was first drawn for. None if `content` doesn't show `lines`.
pub(crate) fn reads(content: &str, face: &Face, lines: &Lines) -> Option<BTreeMap<u16, String>> {
    let shown: Vec<Vec<u16>> = content.lines().filter_map(shown).collect();
    match lines {
        Lines::Each(lines) => {
            let lines = lines.get(..shown.len())?;
            let laid: Vec<Vec<Glyph>> = lines.iter().map(|line| face.lay(line)).collect();
            paired(&shown, &laid)
        }
        Lines::Broken(paras) => {
            let mut laid = Vec::new();
            for para in paras {
                let mut words = para.split(' ').peekable();
                while let Some(word) = words.next() {
                    // As Darkline joins them: no space where a line is empty.
                    let room = shown.get(laid.len())?.len();
                    let mut line = word.to_string();
                    let mut long = face.lay(word).len();
                    while let Some(&word) = words.peek() {
                        let space = usize::from(!line.is_empty());
                        long += space + face.lay(word).len();
                        if long > room {
                            break;
                        }
                        line.push_str(&" "[..space]);
                        line.push_str(word);
                        words.next();
                    }
                    laid.push(face.lay(&line));
                }
            }
            paired(&shown, &laid)
        }
    }
}

/// The text of each code of `shown`, line by line the glyphs `laid`: None unless
/// each code is one glyph throughout.
fn paired(shown: &[Vec<u16>], laid: &[Vec<Glyph>]) -> Option<BTreeMap<u16, String>> {
    let lengths = shown.iter().map(Vec::len);
    if !lengths.eq(laid.iter().map(Vec::len)) {
        return None;
    }
    let (mut gids, mut codes) = (HashMap::new(), HashMap::new());
    let mut out: BTreeMap<u16, String> = BTreeMap::new();
    for (&code, g) in shown.iter().flatten().zip(laid.iter().flatten()) {
        if *gids.entry(code).or_insert(g.gid) != g.gid
            || *codes.entry(g.gid).or_insert(code) != code
        {
            return None;
        }
        let text = out.entry(code).or_default();
        if text.is_empty() {
            text.clone_from(&g.text);
        }
    }
    Some(out)
}

/// A ToUnicode map's line `<code> <text>`, as Darkline writes it: the code as
/// written and its text.
pub(crate) fn entry(line: &str) -> Option<(&str, String)> {
    let (code, hex) = line
        .strip_prefix('<')?
        .strip_suffix(">\n")?
        .split_once("> <")?;
    // Two-byte codes, as Darkline writes them.
    let (units, []) = hex.as_bytes().as_chunks::<4>() else {
        return None;
    };
    let unit = |u: &[u8; 4]| u16::from_str_radix(std::str::from_utf8(u).ok()?, 16).ok();
    let units = units.iter().map(unit).collect::<Option<Vec<u16>>>()?;
    Some((code, String::from_utf16(&units).ok()?))
}

/// The line `entry` reads.
pub(crate) fn entry_line(code: &str, text: &str) -> String {
    let hex: String = text.encode_utf16().map(|u| format!("{u:04X}")).collect();
    format!("<{code}> <{hex}>\n")
}

/// The ToUnicode map `map` where its codes read as `reads` says; one that isn't
/// there stays as it is.
pub(crate) fn mapped(map: &[u8], reads: &BTreeMap<u16, String>) -> Vec<u8> {
    let map = String::from_utf8_lossy(map);
    let mut texts = reads.clone();
    let mut around = [String::new(), String::new()];
    let (mut within, mut after) = (false, false);
    for line in map.split_inclusive('\n') {
        after |= line.starts_with("endcmap");
        if line.ends_with("beginbfchar\n") {
            within = true;
        } else if line == "endbfchar\n" {
            within = false;
        } else if !within {
            around[usize::from(after)].push_str(line);
        } else if let Some((code, text)) = entry(line)
            && let Ok(code) = u16::from_str_radix(code, 16)
        {
            texts.entry(code).or_insert(text);
        }
    }
    let [mut out, after] = around;
    texts.retain(|_, text| !text.is_empty());
    let texts: Vec<(u16, String)> = texts.into_iter().collect();
    // At most 100 to a block.
    for block in texts.chunks(100) {
        let _ = writeln!(out, "{} beginbfchar", block.len());
        for (code, text) in block {
            out.push_str(&entry_line(&format!("{code:04X}"), text));
        }
        out.push_str("endbfchar\n");
    }
    (out + &after).into_bytes()
}
