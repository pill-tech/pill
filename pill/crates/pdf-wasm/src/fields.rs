//! What a form field's words are drawn in.
//!
//! Darkline draws a field in the form's own font as WinAnsi, and sets what
//! that lacks in one of the system's fonts. This build has none, so it drew
//! `?` for every such letter while the stored value stayed right. Here those
//! words are drawn in a face compiled in, through the hook Darkline has for a
//! field with a font file of its own (`/ReaderFontFile`): shaped, in reading
//! order, embedded as a subset with its ToUnicode map. The hook is on the
//! field only while it is drawn. Letters no face has are refused.

use crate::api::{edit_stream, invalid, text_string};
use crate::marks::{self, Face, Lines, hidden, mark};
use reader_ops::edit::forms::{FormField, Kind, Value};
use reader_ops::edit::{EditDoc, FontSpec, Op, StandardFont, measure_text};
use reader_ops::pdf::{Data, Dict, Obj, Ref, StreamObj};
use skrifa::{FontRef, MetadataProvider};
use std::sync::{Arc, OnceLock};

/// The faces, in the order they are tried. One draws all of a field's words,
/// so each has Latin too. Liberation Sans (Greek, Cyrillic, Hebrew) has Helvetica's
/// widths, the font most forms name; Vazirmatn (Arabic script) has a glyph
/// for each letter, so what is copied out of the page is what was typed.
const PACKED: [&[u8]; 2] = [
    include_bytes!("../assets/LiberationSans-Regular.ttf.z"),
    include_bytes!("../assets/Vazirmatn-Regular.ttf.z"),
];

/// Darkline's keys for a field's own font.
const HOOK: [&[u8]; 3] = [b"ReaderFontFile", b"ReaderFontIndex", b"ReaderFontFamily"];

/// What steers the letters by it and is itself not seen: a space of no width,
/// the joiners, the direction marks. Each is drawn as the space's glyph, of no
/// width.
const UNSEEN: [char; 5] = ['\u{200B}', '\u{200C}', '\u{200D}', '\u{200E}', '\u{200F}'];

/// Whether `c` is drawn as the space's glyph, of no width: those, a soft hyphen
/// and a mark that isn't seen.
fn blank(c: char) -> bool {
    UNSEEN.contains(&c) || c == '\u{AD}' || hidden(c)
}

/// Characters that only steer text or pick an emoji's look, which fonts lack:
/// left out of what is drawn (`tidy`).
fn left_out(c: char) -> bool {
    match c {
        '\t' | '\r' | '\n' => false,
        '\u{061C}' | '\u{FE0E}' | '\u{FE0F}' | '\u{FEFF}' => true,
        '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' => true,
        c => c.is_control(),
    }
}

/// Whether `c` is a mark that isn't seen, drawn or not.
fn unseen(c: char) -> bool {
    UNSEEN.contains(&c) || left_out(c)
}

/// `text` as far as its first `most` seen characters, with the marks by them:
/// a mark never costs a letter its place.
pub(crate) fn cut(text: &str, most: usize) -> String {
    let mut seen = 0;
    text.chars()
        .take_while(|&c| {
            seen += usize::from(!unseen(c));
            seen <= most
        })
        .collect()
}

/// `text` in `most` characters, as `/MaxLen` counts them, marks and all: other
/// readers cut a longer value at its end, so the marks there is no room for are
/// left out of it, not letters.
fn within(text: &str, most: usize) -> String {
    let seen = text.chars().filter(|&c| !unseen(c)).count();
    let room = most.saturating_sub(seen);
    let mut marks = 0;
    text.chars()
        .filter(|&c| {
            marks += usize::from(unseen(c));
            !unseen(c) || marks <= room
        })
        .collect()
}

type Apply<'a> = &'a mut dyn FnMut(&mut EditDoc, Op) -> Result<(), String>;

fn stream(dict: Dict, data: &[u8]) -> StreamObj {
    StreamObj {
        dict,
        data: Data::Bytes(data.into()),
    }
}

/// The faces, inflated once.
fn faces(d: &EditDoc) -> &'static [FontSpec; 2] {
    static FACES: OnceLock<[FontSpec; 2]> = OnceLock::new();
    FACES.get_or_init(|| {
        PACKED.map(|packed| {
            let mut dict = Dict::new();
            dict.set("Filter", Obj::name(b"FlateDecode"));
            let face = d.stream_decoded(&stream(dict, packed));
            FontSpec::embedded(face.expect("a face compiled in inflates"), 0)
        })
    })
}

/// Whether a standard font has `c` as Darkline sets it: by the character's own
/// code in Symbol and ZapfDingbats, else as WinAnsi.
pub(crate) fn standard_has(font: StandardFont, c: char) -> bool {
    if font.own_encoding() {
        return matches!(c, ' '..='\u{FF}');
    }
    matches!(c, ' '..='~' | '\u{A0}'..='\u{FF}') || "€•–—‘’“”…™".contains(c)
}

/// Whether `font` itself has `c`. `measure_text` alone can't say: Darkline also
/// takes what a font lacks from its bundled faces, which the browser has only
/// once something was stamped, and what a field takes must not turn on that.
fn has(font: &FontSpec, c: char) -> bool {
    match font {
        FontSpec::Embedded { bytes, index, .. } => FontRef::from_index(bytes.as_slice(), *index)
            .is_ok_and(|face| face.charmap().map(c).is_some()),
        FontSpec::Standard(f) => standard_has(*f, c),
        // This build has no system fonts.
        FontSpec::System(_) => false,
    }
}

/// The first character of `words` that `font` lacks.
fn missing(font: &FontSpec, words: &str) -> Option<char> {
    let lacks =
        |c: &char| !has(font, *c) || measure_text(font, c.encode_utf8(&mut [0; 4]), 1.0).is_err();
    words
        .split('\n')
        .filter(|line| {
            !line.chars().all(|c| has(font, c)) || measure_text(font, line, 1.0).is_err()
        })
        .find_map(|line| line.chars().find(lacks))
}

/// The face that has all of `words`; else the refusal's words, which say when
/// the letters are the document's own (`labels`), not what was typed.
fn face_for(d: &EditDoc, words: &str, labels: bool) -> Result<Arc<Vec<u8>>, String> {
    let faces = faces(d);
    let mut lacked = Vec::new();
    for face in faces {
        match (missing(face, words), face) {
            (None, FontSpec::Embedded { bytes, .. }) => return Ok(bytes.clone()),
            (c, _) => lacked.extend(c),
        }
    }
    let nowhere = words
        .chars()
        .filter(|&c| c != '\n')
        .find(|&c| faces.iter().all(|f| missing(f, &c.to_string()).is_some()));
    let (letters, together) = match (nowhere, lacked.as_slice()) {
        (None, [a, b]) => (format!("“{b}” and “{a}”"), " together"),
        (c, _) => {
            let c = c.or(lacked.first().copied()).unwrap_or('?');
            (format!("“{c}”"), "")
        }
    };
    Err(if labels {
        format!("This field's choices have {letters}, which can't be drawn{together}.")
    } else {
        format!("A form field can't hold {letters}{together}.")
    })
}

/// A field's words as they are drawn: a tab is a space, a line break too where
/// there is one line, a hyphen that doesn't break is a hyphen (Liberation Sans
/// lacks its own, and Darkline breaks lines at spaces alone), and characters
/// that only steer text or pick an emoji's look (which fonts lack) are left out.
/// The Arabic letter mark is a right-to-left mark, which the faces have, by
/// Arabic digits: it puts a negative number's minus on its right.
fn tidy(text: &str, multiline: bool) -> String {
    let digits = text.contains(|c| matches!(c, '\u{660}'..='\u{669}' | '\u{6F0}'..='\u{6F9}'));
    text.replace("\r\n", "\n")
        .chars()
        .filter_map(|c| match c {
            '\r' | '\n' | '\u{2028}' | '\u{2029}' => Some(if multiline { '\n' } else { ' ' }),
            '\t' => Some(' '),
            '\u{2011}' => Some('-'),
            '\u{061C}' if digits => Some('\u{200F}'),
            c if left_out(c) => None,
            c => Some(c),
        })
        .collect()
}

/// `words` for a face compiled in: where any of them may be shaped right to
/// left, a joiner that joins (U+200D) has a space of no width before it, through
/// which it still joins. Shaped as one with the character before it, it is drawn
/// before that there and took its text for its own glyph, the space's: every
/// space was copied as that character.
///
/// Which words those are is only known line by line, as Darkline breaks and
/// orders them, and a stretch read left to right is shaped right to left too if
/// a Persian digit starts it and it has letters. So one right-to-left character
/// anywhere is enough. By a right-to-left letter the shaping is sure; elsewhere
/// accents after the joiner go before it, onto their letter, or the space of no
/// width would take theirs where the shaping is left to right. With no such
/// character the joiner needs no space before it, only to follow the accents:
/// its own glyph would be copied between a letter and them.
///
/// Never for a font of the form's own, which may lack U+200B, or join letters by
/// U+200D that this would part (Sinhala's, Devanagari's).
fn apart(words: &str) -> String {
    use unicode_bidi::{BidiClass, bidi_class};
    // The blocks of right-to-left scripts, digits and marks too, that a face
    // may have, and the right-to-left mark.
    let rtl = |c| matches!(c, '\u{590}'..='\u{8FF}' | '\u{200F}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}');
    let joiner = if words.contains(rtl) {
        "\u{200B}\u{200D}"
    } else {
        "\u{200D}"
    };
    let mut out = String::with_capacity(words.len() * 2);
    let mut rest = words;
    while let Some(at) = rest.find('\u{200D}') {
        let (before, from) = rest.split_at(at);
        let end = from.find(|c| c != '\u{200D}' && !mark(c));
        let (joined, after) = from.split_at(end.unwrap_or(from.len()));
        out.push_str(before);
        let by = out.chars().rfind(|&c| !mark(c) && !UNSEEN.contains(&c));
        if !by.is_some_and(|c| matches!(bidi_class(c), BidiClass::R | BidiClass::AL)) {
            out.extend(joined.chars().filter(|&c| mark(c)));
            out.extend(joined.matches('\u{200D}').map(|_| joiner));
        } else {
            out.push_str(&joined.replace('\u{200D}', joiner));
        }
        rest = after;
    }
    out + rest
}

/// What fills each of a field's `cells` cells, from the left: right-to-left
/// words in the order they are seen, from the last cell. A letter's marks are in
/// its cell. What isn't seen, its work done, takes no cell, in words that only
/// read left to right too.
fn in_cells(text: &str, cells: usize) -> Vec<String> {
    let info = unicode_bidi::BidiInfo::new(text, None);
    let para = info.paragraphs.first().filter(|_| info.has_rtl());
    let filled = |run: &str| {
        let mut filled: Vec<String> = Vec::new();
        for c in run.chars().filter(|c| !UNSEEN.contains(c)) {
            match filled.last_mut() {
                Some(cell) if mark(c) => cell.push(c),
                _ => filled.push(c.into()),
            }
        }
        filled
    };
    let Some(para) = para else {
        return filled(text);
    };
    let mut seen = Vec::new();
    let (levels, runs) = info.visual_runs(para, para.range.clone());
    for run in runs {
        let rtl = levels[run.start].is_rtl();
        let mut run = filled(&text[run]);
        if rtl {
            run.reverse();
        }
        seen.append(&mut run);
    }
    if para.level.is_rtl() {
        let empty = cells.saturating_sub(seen.len());
        seen.splice(..0, std::iter::repeat_n(" ".into(), empty));
    }
    seen
}

/// A dictionary's entry that is a dictionary.
fn sub(d: &EditDoc, x: &Dict, k: &[u8]) -> Option<Dict> {
    d.dget(x, k).and_then(|o| o.as_dict().cloned())
}

/// The appearances `f`'s widgets were drawn in.
fn appearances(d: &EditDoc, f: &FormField) -> Vec<Ref> {
    let normal = |w: Ref| sub(d, &d.get_dict(w)?, b"AP")?.get(b"N")?.as_ref();
    f.widgets.iter().filter_map(|w| normal(w.annot)).collect()
}

/// An appearance's glyph strings, `<…>`, each closed: before a raised mark
/// (Arabic's vowels) Darkline ends the array with its string still open,
/// `[<0001] TJ`. In an embedded face there are no other strings.
fn close_strings(content: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(content.len() + 16);
    let mut open = false;
    for &b in content {
        if b == b']' && open {
            out.push(b'>');
        }
        open = b == b'<' || open && !matches!(b, b'>' | b']');
        out.push(b);
    }
    out
}

/// A ToUnicode map of a face that drew `words`, where what isn't seen is a
/// space. It is drawn as the space's glyph, which reads as whichever came first
/// in the words: a joiner before a space, and every space was copied as the
/// joiner. With no space in the words a joiner reads as itself. In a face
/// compiled in (`faced`) a letter's glyph reads as the letter alone, without the
/// joiner it was shaped with; a form's own font may need the two together.
fn unseen_as_spaces(map: &[u8], words: &str, faced: bool) -> Vec<u8> {
    let spaced = words.contains(' ');
    let reads = |text: &str| -> String {
        let seen = text.replace(blank, "");
        match text {
            "\u{200E}" | "\u{200F}" => " ".into(),
            _ if !spaced => text.replace("\u{200B}\u{200D}", "\u{200D}"),
            _ if seen.trim_matches(' ').is_empty() => " ".into(),
            _ if faced => seen,
            _ => text.into(),
        }
    };
    let line = |line: &str| -> Option<String> {
        let (code, text) = marks::entry(line)?;
        Some(marks::entry_line(code, &reads(&text)))
    };
    let map = String::from_utf8_lossy(map);
    let map: String = map
        .split_inclusive('\n')
        .map(|l| line(l).unwrap_or_else(|| l.into()))
        .collect();
    map.into_bytes()
}

/// The ToUnicode maps of the faces Darkline embedded for appearance `n`, by the
/// name it gives them: the form's own font is beside them, and stays as it is.
fn face_maps(d: &EditDoc, n: Ref) -> Vec<Ref> {
    let fonts = d
        .get_dict(n)
        .and_then(|n| sub(d, &n, b"Resources"))
        .and_then(|r| sub(d, &r, b"Font"));
    let fonts = fonts.iter().flat_map(Dict::iter);
    fonts
        .filter(|(name, _)| name.starts_with(b"RdrU"))
        .filter_map(|(_, font)| d.resolve(font).as_dict()?.get(b"ToUnicode")?.as_ref())
        .collect()
}

/// Whether a widget of `f` was drawn in a Type0 font: Darkline doesn't write
/// its codes, so every character came out `?`.
fn drawn_in_type0(d: &EditDoc, f: &FormField) -> bool {
    appearances(d, f).iter().any(|&n| {
        d.get_dict(n)
            .and_then(|n| sub(d, &n, b"Resources"))
            .and_then(|r| sub(d, &r, b"Font"))
            .is_some_and(|fonts| {
                fonts.iter().any(|(_, font)| {
                    d.resolve(font)
                        .as_dict()
                        .is_some_and(|font| font.name(b"Subtype") == Some(b"Type0"))
                })
            })
    })
}

fn field_dict(d: &EditDoc, field: Ref, i: usize) -> Result<Dict, String> {
    d.get_dict(field)
        .ok_or_else(|| invalid(Some(i), "the field's object is missing"))
}

/// A field's value as it is drawn.
struct Drawn {
    value: Value,
    /// The words that takes.
    words: String,
    /// What fills each cell of a comb field, where a letter has marks.
    cells: Option<Vec<String>>,
    /// `/V`, where it isn't `value`.
    stored: Option<Obj>,
    /// The choices as drawn, where that isn't as the document has them.
    choices: Option<Vec<(String, String)>>,
    /// Whether the words are the document's own.
    labels: bool,
}

/// `f`'s `value` as it is drawn, in a face compiled in if `faced`.
fn as_drawn(f: &FormField, value: Value, faced: bool) -> Drawn {
    let text = |s: &str| Obj::Str(text_string(s));
    let tidy = |s: &str, multiline: bool| match tidy(s, multiline) {
        words if faced => apart(&words),
        words => words,
    };
    let mut choices = None;
    let mut cells = None;
    let mut labels = false;
    let (value, words, stored) = match (&f.kind, value) {
        (Kind::Text { password: true, .. }, Value::Text(t)) => {
            let mask = if t.is_empty() { "" } else { "•" };
            (Value::Text(t), mask.to_string(), None)
        }
        (
            Kind::Text {
                multiline, comb, ..
            },
            Value::Text(t),
        ) => {
            let mut drawn = tidy(&t, *multiline);
            if let (true, false, Some(most)) = (comb, multiline, f.max_len) {
                let mut filled = in_cells(&drawn, most);
                if filled.iter().any(|cell| cell.chars().nth(1).is_some()) {
                    filled.truncate(most);
                    drawn = marks::to_seat(&filled);
                    cells = Some(filled);
                } else {
                    drawn = filled.concat();
                }
            }
            let kept = f.max_len.map_or_else(|| t.clone(), |most| within(&t, most));
            let stored = (drawn != kept).then(|| text(&kept));
            (Value::Text(drawn.clone()), drawn, stored)
        }
        // A list draws its choices, a drop-down the one chosen.
        (Kind::List { .. }, v) => {
            labels = true;
            let tidied = f.options.iter().map(|(e, l)| (e.clone(), tidy(l, false)));
            let tidied: Vec<(String, String)> = tidied.collect();
            let words: Vec<&str> = tidied.iter().map(|(_, l)| l.as_str()).collect();
            let words = words.join("\n");
            choices = (tidied != f.options).then_some(tidied);
            (v, words, None)
        }
        (_, Value::Choice(c)) => {
            let known = f.options.iter().find(|(e, _)| c.first() == Some(e));
            labels = known.is_some();
            let label = known.map(|(_, label)| label).or(c.first()).cloned();
            let label = label.unwrap_or_default();
            let words = tidy(&label, false);
            if words == label {
                (Value::Choice(c), words, None)
            } else {
                // The words are the value while it is drawn, with no choices
                // it could be taken for: Darkline reads those trimmed, so a
                // value typed with a space at its end would match none.
                choices = Some(Vec::new());
                let stored = match c.as_slice() {
                    [one] => text(one),
                    many => Obj::Array(many.iter().map(|c| text(c)).collect()),
                };
                (Value::Choice(vec![words.clone()]), words, Some(stored))
            }
        }
        (_, v) => (v, String::new(), None),
    };
    Drawn {
        value,
        words,
        cells,
        stored,
        choices,
        labels,
    }
}

/// Put right how `drawn` is drawn and copied where its letters have marks, in
/// each of `f`'s appearances in the face `bytes` (`marks`).
fn set_marks(d: &mut EditDoc, f: &FormField, drawn: &Drawn, (bytes, index): (&[u8], u32)) -> bool {
    let Some(face) = Face::new(bytes, index) else {
        return false;
    };
    let words = drawn.words.as_str();
    let lines = match (&drawn.cells, &f.kind) {
        (Some(cells), _) => Lines::Each(cells.iter().map(String::as_str).collect()),
        (
            _,
            Kind::Text {
                multiline: true, ..
            },
        ) => Lines::Broken(words.split('\n').collect()),
        (_, Kind::Text { comb: true, .. }) if f.max_len.is_some() => {
            Lines::Each(words.split("").filter(|c| !c.is_empty()).collect())
        }
        // A list's choices, from the one it is scrolled to.
        (_, Kind::List { .. }) => {
            let top = f.top_index.unwrap_or(0);
            Lines::Each(words.split('\n').skip(top).collect())
        }
        _ => Lines::Each(vec![words]),
    };
    for n in appearances(d, f) {
        let Some(Obj::Stream(s)) = d.get(n) else {
            return false;
        };
        let content = d.stream_decoded(&s).map(String::from_utf8);
        let Some(Ok(mut content)) = content else {
            return false;
        };
        if let Some(cells) = &drawn.cells {
            let Some(seated) = marks::seat(&content, &face, cells) else {
                return false;
            };
            content = seated;
            edit_stream(d, n, |_| content.clone().into_bytes());
        }
        if let (Some(reads), [map]) = (
            marks::reads(&content, &face, &lines),
            face_maps(d, n).as_slice(),
        ) {
            edit_stream(d, *map, |map| marks::mapped(map, &reads));
        }
    }
    true
}

/// Set `f` to `value` through `apply` (one `SetFields`), drawn in a font that
/// has its words. Refused, nothing is set.
pub(crate) fn set(
    d: &mut EditDoc,
    f: &FormField,
    value: Value,
    i: usize,
    apply: Apply<'_>,
) -> Result<(), String> {
    let mut drawn = as_drawn(f, value.clone(), false);
    let was = field_dict(d, f.field, i)?;
    let words = &drawn.words;
    let own = HOOK.iter().any(|k| was.has(k));
    // The face the words are drawn in, and its place in its file.
    let mut face: Option<(Arc<Vec<u8>>, u32)> = None;
    let has_words = match was.get(b"ReaderFontFile").map(|o| d.resolve(o)) {
        _ if words.is_empty() => true,
        Some(Obj::Stream(s)) if !was.has(b"ReaderFontFamily") => {
            let index = was
                .get(b"ReaderFontIndex")
                .and_then(|o| d.resolve(o).as_f64());
            let own = d.stream_decoded(&s);
            let own = own.map(|b| FontSpec::embedded(b, index.unwrap_or(0.0) as u32));
            own.is_some_and(|own| {
                if let FontSpec::Embedded { bytes, index, .. } = &own {
                    face = Some((bytes.clone(), *index));
                }
                missing(&own, words).is_none()
            })
        }
        _ => !own && missing(&FontSpec::Standard(StandardFont::Helvetica), words).is_none(),
    };
    // Darkline draws the labels it reads in the document, so they are the
    // tidied ones while it does.
    let mut draw = |d: &mut EditDoc, drawn: &Drawn| {
        let text = |s: &str| Obj::Str(text_string(s));
        if let Some(choices) = &drawn.choices {
            let pair =
                |(export, label): &(String, String)| Obj::Array(vec![text(export), text(label)]);
            let mut field = field_dict(d, f.field, i)?;
            field.set("Opt", Obj::Array(choices.iter().map(pair).collect()));
            d.set(f.field, Obj::Dict(field));
        }
        let values = vec![(f.field, drawn.value.clone())];
        apply(d, Op::SetFields { values })
    };
    if has_words {
        draw(d, &drawn)?;
    }
    let faced = !has_words || (!words.is_empty() && !own && drawn_in_type0(d, f));
    if faced {
        drawn = as_drawn(f, value, true);
        let packed = face_for(d, &drawn.words, drawn.labels);
        let packed = packed.map_err(|why| invalid(Some(i), why))?;
        let mut hooked = field_dict(d, f.field, i)?;
        for k in HOOK {
            hooked.remove(k);
        }
        hooked.set(
            "ReaderFontFile",
            Obj::Stream(Box::new(stream(Dict::new(), &packed))),
        );
        d.set(f.field, Obj::Dict(hooked));
        draw(d, &drawn)?;
        let mut field = field_dict(d, f.field, i)?;
        for k in HOOK {
            field.remove(k);
            if let Some(v) = was.get(k) {
                field.set(k, v.clone());
            }
        }
        d.set(f.field, Obj::Dict(field));
        face = Some((packed, 0));
    }
    if faced || own {
        for n in appearances(d, f) {
            edit_stream(d, n, close_strings);
        }
        if drawn.words.contains(mark) {
            let set = face.is_some_and(|(b, index)| set_marks(d, f, &drawn, (&b, index)));
            if !set && drawn.cells.is_some() {
                let why = "this field's font can't draw letters with marks in its cells";
                return Err(invalid(Some(i), why));
            }
        }
        let words = drawn.cells.as_ref().map(|cells| cells.concat());
        let words = words.as_ref().unwrap_or(&drawn.words);
        for n in appearances(d, f) {
            if words.contains(blank) {
                for map in face_maps(d, n) {
                    edit_stream(d, map, |map| unseen_as_spaces(map, words, faced));
                }
            }
        }
    }
    if drawn.choices.is_some() {
        let mut field = field_dict(d, f.field, i)?;
        match was.get(b"Opt") {
            Some(own) => field.set("Opt", own.clone()),
            None => drop(field.remove(b"Opt")),
        }
        d.set(f.field, Obj::Dict(field));
    }
    if let Some(stored) = drawn.stored {
        let mut field = field_dict(d, f.field, i)?;
        field.set("V", stored);
        d.set(f.field, Obj::Dict(field));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::close_strings;

    #[test]
    fn strings_left_open_are_closed_and_the_rest_kept() {
        let open = b"/F 9 Tf [<0001>-2.00<0002] TJ 1.20 Ts [<0003>] TJ 0 Ts [<0004>5.00<0005>] TJ";
        let closed =
            b"/F 9 Tf [<0001>-2.00<0002>] TJ 1.20 Ts [<0003>] TJ 0 Ts [<0004>5.00<0005>] TJ";
        assert_eq!(close_strings(open), closed);
        assert_eq!(close_strings(closed), closed);
    }
}
