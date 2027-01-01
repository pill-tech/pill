//! Pictures the hub draws for an agent (`render.image`, the `render_image`
//! tool): a table, decision cards, a brief or a chart, laid out here from
//! the caller's data as SVG of the hub's own, rasterised by `resvg` into a
//! PNG, and kept as an
//! attachment of the caller's ([`crate::attachments::keep_bytes`]), ready
//! for `channel_send(attachments)` or to show in the app
//! (`pill-att://att_...`).
//!
//! The same everywhere: the fonts are the hub's own (Inter, embedded under
//! the SIL Open Font License, `assets/fonts/OFL.txt`), never the machine's,
//! and nothing is fetched: no image is ever resolved. No caller's markup is
//! ever drawn: every element is the hub's. Every input is held to caps
//! ([`ROWS_MOST`] and the rest) and the picture to [`WIDTH_MOST`] by
//! [`HEIGHT_MOST`], so a call cannot make the hub draw without end.

use std::fmt::Write as _;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use pill_proto::visual::{ChartType, RenderAlign, RenderCard, RenderField, RenderImageArgs, RenderKind, RenderMetric, RenderSection, RenderTheme};
use pill_proto::Actor;
use resvg::{tiny_skia, usvg};
use serde_json::{json, Value};
use skrifa::instance::{LocationRef, Size};
use skrifa::{FontRef, MetadataProvider};

/// The narrowest picture, in pixels.
pub const WIDTH_LEAST: u32 = 600;
/// The widest picture.
pub const WIDTH_MOST: u32 = 1600;
/// The width when none is asked for: wide enough to stay crisp on a phone
/// held upright and on a desktop.
pub const WIDTH_DEFAULT: u32 = 1040;
/// The tallest picture: past it, the content is refused (split it).
pub const HEIGHT_MOST: u32 = 3200;
pub const ROWS_MOST: usize = 50;
pub const COLUMNS_MOST: usize = 12;
pub const CARDS_MOST: usize = 8;
pub const SECTIONS_MOST: usize = 12;
pub const METRICS_MOST: usize = 8;
/// Fields, or bullets, in one card or section.
pub const ITEMS_MOST: usize = 24;
/// Labels (points or bars) of a chart.
pub const LABELS_MOST: usize = 60;
pub const SERIES_MOST: usize = 6;
/// The longest single piece of text, in characters.
pub const TEXT_MOST: usize = 2_000;
/// All the text of one picture together, in characters.
pub const WORDS_MOST: usize = 40_000;
/// The most lines one piece of text wraps to; past it the rest is cut
/// with an ellipsis.
const LINES_MOST: usize = 40;
/// How long one picture may take to draw.
const DRAW_WITHIN: Duration = Duration::from_secs(20);
/// How many pictures are drawn at once, hub-wide.
const DRAWING_AT_ONCE: usize = 2;

/// The places to draw in ([`DRAWING_AT_ONCE`]).
fn drawing_slots() -> Arc<tokio::sync::Semaphore> {
    static SLOTS: OnceLock<Arc<tokio::sync::Semaphore>> = OnceLock::new();
    SLOTS.get_or_init(|| Arc::new(tokio::sync::Semaphore::new(DRAWING_AT_ONCE))).clone()
}

const REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
const SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");
/// The family every piece of text is drawn in.
pub(crate) const FAMILY: &str = "Inter";
/// The family of bold text: the semibold face's own name first, in case
/// its file names it apart, then the family at weight 600.
pub(crate) const FAMILY_BOLD: &str = "'Inter SemiBold', Inter";

/// A drawn picture.
#[derive(Clone, Debug)]
pub struct Drawn {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// The fonts, loaded once: the hub's own and no other, every generic
/// family (`serif`, `monospace`...) one of them, so an SVG's text draws
/// the same on any machine.
fn fonts() -> Arc<usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut db = usvg::fontdb::Database::new();
            db.load_font_data(REGULAR.to_vec());
            db.load_font_data(SEMIBOLD.to_vec());
            db.set_serif_family(FAMILY);
            db.set_sans_serif_family(FAMILY);
            db.set_monospace_family(FAMILY);
            db.set_cursive_family(FAMILY);
            db.set_fantasy_family(FAMILY);
            Arc::new(db)
        })
        .clone()
}

/// Options for parsing an SVG: the hub's fonts, no folder to resolve
/// paths in, and every image link resolved to nothing.
fn options() -> usvg::Options<'static> {
    usvg::Options {
        resources_dir: None,
        font_family: FAMILY.to_owned(),
        fontdb: fonts(),
        image_href_resolver: usvg::ImageHrefResolver { resolve_data: Box::new(|_, _, _| None), resolve_string: Box::new(|_, _| None) },
        max_depth: 64,
        ..usvg::Options::default()
    }
}

/// An SVG the hub made itself, drawn to a `width` by `height` PNG with the
/// hub's fonts and nothing resolved ([`options`]), scaled to fit. Within
/// [`WIDTH_MOST`] by [`HEIGHT_MOST`]. Blocking.
pub(crate) fn rasterize_svg(svg: &str, width: u32, height: u32) -> Result<Vec<u8>, String> {
    if !(1..=WIDTH_MOST).contains(&width) || !(1..=HEIGHT_MOST).contains(&height) {
        return Err(format!("a picture is at most {WIDTH_MOST} by {HEIGHT_MOST} pixels"));
    }
    let tree = usvg::Tree::from_str(svg, &options()).map_err(|err| format!("the picture could not be drawn: {err}"))?;
    let mut pixmap = tiny_skia::Pixmap::new(width, height).ok_or("the picture could not be made")?;
    let size = tree.size();
    resvg::render(&tree, tiny_skia::Transform::from_scale(width as f32 / size.width(), height as f32 / size.height()), &mut pixmap.as_mut());
    pixmap.encode_png().map_err(|err| format!("the picture could not be written: {err}"))
}

// ------------------------------------------------------------------ theme

struct Theme {
    page: &'static str,
    surface: &'static str,
    ink: &'static str,
    muted: &'static str,
    line: &'static str,
    tint: &'static str,
    accent: &'static str,
    fall: &'static str,
    series: [&'static str; SERIES_MOST],
}

/// Warm paper and calm ink; green for what is recommended or rising, no
/// orange anywhere (the brand keeps orange for its logo alone).
const LIGHT: Theme = Theme {
    page: "#FAF8F4",
    surface: "#FFFFFF",
    ink: "#1B1917",
    muted: "#6B665E",
    line: "#E7E2D9",
    tint: "#F3F0EA",
    accent: "#22894B",
    fall: "#B3261E",
    series: ["#3E6A8A", "#22894B", "#7A62A8", "#3F8C87", "#A14D6A", "#6B665E"],
};

const DARK: Theme = Theme {
    page: "#141413",
    surface: "#1D1C1A",
    ink: "#F2EFE9",
    muted: "#A39E95",
    line: "#302E2B",
    tint: "#252421",
    accent: "#2E9E5B",
    fall: "#E06C75",
    series: ["#7FA7C9", "#2E9E5B", "#A993D1", "#7DBDB8", "#D27E9C", "#A39E95"],
};

// ---------------------------------------------------------------- measure

/// One face's advances, for wrapping.
struct Face {
    charmap: skrifa::charmap::Charmap<'static>,
    metrics: skrifa::metrics::GlyphMetrics<'static>,
}

impl Face {
    fn new(data: &'static [u8]) -> Face {
        // The embedded fonts parse, or no picture is drawn at all: a test
        // holds them to it.
        let font = FontRef::new(data).expect("an embedded font parses");
        Face { charmap: font.charmap(), metrics: font.glyph_metrics(Size::new(1.0), LocationRef::default()) }
    }

    /// Whether the face has a glyph for a character.
    fn has(&self, ch: char) -> bool {
        self.charmap.map(ch).is_some_and(|glyph| glyph.to_u32() != 0)
    }

    /// A character's advance, in ems.
    fn em(&self, ch: char) -> f32 {
        self.charmap.map(ch).and_then(|glyph| self.metrics.advance_width(glyph)).unwrap_or(0.6)
    }
}

/// How text is set.
#[derive(Clone, Copy)]
pub(crate) struct Type {
    pub(crate) size: f32,
    pub(crate) bold: bool,
    /// Line height, as a multiple of the size.
    pub(crate) lead: f32,
}

impl Type {
    fn line(&self) -> f32 {
        self.size * self.lead
    }
}

/// Measures and wraps text in the embedded fonts.
pub(crate) struct Measure {
    regular: Face,
    bold: Face,
}

impl Measure {
    pub(crate) fn new() -> Measure {
        Measure { regular: Face::new(REGULAR), bold: Face::new(SEMIBOLD) }
    }

    pub(crate) fn width(&self, text: &str, ty: Type) -> f32 {
        let face = if ty.bold { &self.bold } else { &self.regular };
        text.chars().map(|ch| face.em(ch)).sum::<f32>() * ty.size
    }

    /// The widest line `text` has unwrapped.
    fn natural(&self, text: &str, ty: Type) -> f32 {
        text.lines().map(|line| self.width(line.trim(), ty)).fold(0.0, f32::max)
    }

    /// The widest single word.
    fn longest_word(&self, text: &str, ty: Type) -> f32 {
        text.split_whitespace().map(|word| self.width(word, ty)).fold(0.0, f32::max)
    }

    /// `text` wrapped to `width`: its own line breaks kept, words moved
    /// down whole, and a word wider than the line broken where it must.
    /// Empty text is no line; past [`LINES_MOST`] the last line ends with
    /// an ellipsis.
    fn wrap(&self, text: &str, width: f32, ty: Type) -> Vec<String> {
        let width = width.max(ty.size);
        let mut lines: Vec<String> = Vec::new();
        for paragraph in text.trim().lines() {
            let mut line = String::new();
            for word in paragraph.split_whitespace() {
                let candidate = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
                if self.width(&candidate, ty) <= width {
                    line = candidate;
                    continue;
                }
                if !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                }
                // A word wider than a whole line: broken at the edge.
                let mut piece = String::new();
                for ch in word.chars() {
                    piece.push(ch);
                    if self.width(&piece, ty) > width && piece.chars().count() > 1 {
                        piece.pop();
                        lines.push(std::mem::take(&mut piece));
                        piece.push(ch);
                    }
                }
                line = piece;
            }
            if !line.is_empty() || paragraph.trim().is_empty() {
                lines.push(line);
            }
        }
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        if lines.len() > LINES_MOST {
            lines.truncate(LINES_MOST);
            if let Some(last) = lines.last_mut() {
                while !last.is_empty() && self.width(&format!("{last}…"), ty) > width {
                    last.pop();
                }
                last.push('…');
            }
        }
        lines
    }
}

// -------------------------------------------------------------------- svg

/// What XML cannot hold, or should not: control characters but tab,
/// newline and return, the C1 controls (U+0080 to U+009F), and U+FFFE and
/// U+FFFF. Dropped from what is drawn.
fn not_xml(ch: char) -> bool {
    ((ch as u32) < 0x20 && !matches!(ch, '\t' | '\n' | '\r')) || ('\u{80}'..='\u{9F}').contains(&ch) || matches!(ch, '\u{FFFE}' | '\u{FFFF}')
}

pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // What XML cannot hold (control characters but tab, newline
            // and return; U+FFFE and U+FFFF) is dropped.
            c if not_xml(c) => {}
            c => out.push(c),
        }
    }
    out
}

/// A piece of the picture, drawn from its own top left, and how tall it is.
#[derive(Default)]
struct Block {
    svg: String,
    height: f32,
}

impl Block {
    #[allow(clippy::too_many_arguments)]
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, fill: &str, opacity: f32) {
        let _ = write!(self.svg, r#"<rect x="{x:.2}" y="{y:.2}" width="{:.2}" height="{:.2}" rx="{r:.2}" fill="{fill}" fill-opacity="{opacity:.3}"/>"#, w.max(0.0), h.max(0.0));
    }

    #[allow(clippy::too_many_arguments)]
    fn frame(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, fill: &str, stroke: &str, stroke_width: f32) {
        let _ = write!(
            self.svg,
            r#"<rect x="{x:.2}" y="{y:.2}" width="{:.2}" height="{:.2}" rx="{r:.2}" fill="{fill}" stroke="{stroke}" stroke-width="{stroke_width:.2}"/>"#,
            w.max(0.0),
            h.max(0.0)
        );
    }

    fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, color: &str, width: f32) {
        let _ = write!(self.svg, r#"<line x1="{x1:.2}" y1="{y1:.2}" x2="{x2:.2}" y2="{y2:.2}" stroke="{color}" stroke-width="{width:.2}"/>"#);
    }

    /// Lines of text from `top`, each in its own line box, the capitals
    /// centred in it. `x` is the start, middle or end by `align`. How tall
    /// they are.
    fn text(&mut self, lines: &[String], x: f32, top: f32, ty: Type, color: &str, align: RenderAlign) -> f32 {
        let anchor = match align {
            RenderAlign::Left => "start",
            RenderAlign::Center => "middle",
            RenderAlign::Right => "end",
        };
        let (family, weight) = if ty.bold { (FAMILY_BOLD, 600) } else { (FAMILY, 400) };
        for (n, line) in lines.iter().enumerate() {
            if line.is_empty() {
                continue;
            }
            let baseline = top + n as f32 * ty.line() + (ty.line() + ty.size * 0.72) / 2.0;
            let _ = write!(
                self.svg,
                r#"<text x="{x:.2}" y="{baseline:.2}" font-family="{family}" font-size="{:.2}" font-weight="{weight}" fill="{color}" text-anchor="{anchor}">{}</text>"#,
                ty.size,
                escape(line)
            );
        }
        lines.len() as f32 * ty.line()
    }

    /// Another block, drawn at `(x, y)`.
    fn put(&mut self, other: &Block, x: f32, y: f32) {
        let _ = write!(self.svg, r#"<g transform="translate({x:.2} {y:.2})">{}</g>"#, other.svg);
    }
}

/// Sizes, all in pixels of the picture, scaled to its width.
struct Scale {
    u: f32,
}

impl Scale {
    fn px(&self, n: f32) -> f32 {
        n * self.u
    }
    fn title(&self) -> Type {
        Type { size: self.px(46.0), bold: true, lead: 1.22 }
    }
    fn subtitle(&self) -> Type {
        Type { size: self.px(26.0), bold: false, lead: 1.4 }
    }
    fn heading(&self) -> Type {
        Type { size: self.px(30.0), bold: true, lead: 1.3 }
    }
    fn body(&self) -> Type {
        Type { size: self.px(25.0), bold: false, lead: 1.45 }
    }
    fn strong(&self) -> Type {
        Type { size: self.px(25.0), bold: true, lead: 1.45 }
    }
    fn small(&self) -> Type {
        Type { size: self.px(21.0), bold: false, lead: 1.4 }
    }
    fn small_bold(&self) -> Type {
        Type { size: self.px(21.0), bold: true, lead: 1.4 }
    }
    fn figure(&self) -> Type {
        Type { size: self.px(46.0), bold: true, lead: 1.15 }
    }
    fn pad(&self) -> f32 {
        self.px(56.0)
    }
    fn gap(&self) -> f32 {
        self.px(24.0)
    }
    fn radius(&self) -> f32 {
        self.px(18.0)
    }
    fn hairline(&self) -> f32 {
        self.px(1.5).max(1.0)
    }
}

/// Everything one drawing needs.
struct Pen<'a> {
    m: &'a Measure,
    s: Scale,
    t: &'a Theme,
}

// ---------------------------------------------------------------- inputs

/// Checks every piece of text of a call against [`TEXT_MOST`] and all of
/// it together against [`WORDS_MOST`].
fn check_text(args: &RenderImageArgs) -> Result<Vec<&str>, String> {
    let mut all: Vec<(&str, &str)> = Vec::new();
    for (what, text) in [("title", &args.title), ("subtitle", &args.subtitle), ("footer", &args.footer), ("unit", &args.unit)] {
        if let Some(text) = text {
            all.push((what, text.as_str()));
        }
    }
    all.extend(args.columns.iter().map(|c| ("a column's label", c.label.as_str())));
    all.extend(args.rows.iter().flatten().map(|cell| ("a cell", cell.as_str())));
    for card in &args.cards {
        all.push(("a card's heading", card.heading.as_str()));
        if let Some(badge) = &card.badge {
            all.push(("a card's badge", badge.as_str()));
        }
        for field in &card.fields {
            all.push(("a field", field.label.as_str()));
            all.push(("a field", field.value.as_str()));
        }
        all.extend(card.bullets.iter().map(|b| ("a bullet", b.as_str())));
    }
    for metric in &args.metrics {
        all.push(("a metric", metric.label.as_str()));
        all.push(("a metric", metric.value.as_str()));
        if let Some(delta) = &metric.delta {
            all.push(("a metric", delta.as_str()));
        }
    }
    for section in &args.sections {
        all.push(("a section's heading", section.heading.as_str()));
        for field in &section.fields {
            all.push(("a field", field.label.as_str()));
            all.push(("a field", field.value.as_str()));
        }
        all.extend(section.bullets.iter().map(|b| ("a bullet", b.as_str())));
    }
    all.extend(args.labels.iter().map(|l| ("a label", l.as_str())));
    all.extend(args.series.iter().filter_map(|s| s.name.as_deref()).map(|n| ("a series' name", n)));
    let mut total = 0;
    for (what, text) in &all {
        let n = text.chars().count();
        if n > TEXT_MOST {
            return Err(format!("{what} is {n} characters, over {TEXT_MOST}: shorten it"));
        }
        total += n;
    }
    if total > WORDS_MOST {
        return Err(format!("this picture holds {total} characters of text, over {WORDS_MOST}: split it into several pictures"));
    }
    Ok(all.into_iter().map(|(_, text)| text).collect())
}

/// The most characters named when some have no glyph.
const MISSING_SHOWN: usize = 8;

/// Refuses text with characters the embedded fonts cannot draw (emoji,
/// CJK, Arabic, Hebrew, Thai...), naming them, rather than draw empty
/// boxes in their place.
fn check_glyphs(m: &Measure, texts: &[&str]) -> Result<(), String> {
    let mut missing: Vec<char> = Vec::new();
    for ch in texts.iter().flat_map(|text| text.chars()) {
        if ch.is_whitespace() || ch.is_control() || not_xml(ch) || missing.contains(&ch) {
            continue;
        }
        if !m.regular.has(ch) || !m.bold.has(ch) {
            missing.push(ch);
        }
    }
    if missing.is_empty() {
        return Ok(());
    }
    let shown: Vec<String> = missing.iter().take(MISSING_SHOWN).map(|ch| format!("{ch} (U+{:04X})", *ch as u32)).collect();
    let more = if missing.len() > MISSING_SHOWN { format!(" and {} more", missing.len() - MISSING_SHOWN) } else { String::new() };
    Err(format!(
        "the picture's font has no glyph for {}{more}: write these as plain words or Latin text instead (it covers Latin, Greek and Cyrillic letters, digits and common punctuation; no emoji, CJK, Arabic, Hebrew or Thai)",
        shown.join(", ")
    ))
}

fn over(what: &str, n: usize, most: usize) -> Result<(), String> {
    if n > most {
        return Err(format!("{n} {what} is over the {most} one picture takes: split it into several pictures"));
    }
    Ok(())
}

// ------------------------------------------------------------------- draw

/// Draws a picture as asked, or says why not.
pub fn draw(args: &RenderImageArgs) -> Result<Drawn, String> {
    let texts = check_text(args)?;
    let width = args.width.unwrap_or(WIDTH_DEFAULT).clamp(WIDTH_LEAST, WIDTH_MOST);
    let theme = match args.theme.unwrap_or_default() {
        RenderTheme::Light => &LIGHT,
        RenderTheme::Dark => &DARK,
    };
    let measure = Measure::new();
    check_glyphs(&measure, &texts)?;
    let pen = Pen { m: &measure, s: Scale { u: width as f32 / WIDTH_DEFAULT as f32 }, t: theme };
    let title = args.title.as_deref().map(str::trim).filter(|t| !t.is_empty());
    if title.is_none() {
        return Err(format!("a {} needs a `title`", kind_name(args.kind)));
    }
    let inner = width as f32 - 2.0 * pen.s.pad();
    let mut page = Block::default();
    let mut y = pen.s.pad();
    if let Some(title) = title {
        y += page.text(&pen.m.wrap(title, inner, pen.s.title()), pen.s.pad(), y, pen.s.title(), theme.ink, RenderAlign::Left);
        if let Some(subtitle) = args.subtitle.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            y += pen.s.px(6.0);
            y += page.text(&pen.m.wrap(subtitle, inner, pen.s.subtitle()), pen.s.pad(), y, pen.s.subtitle(), theme.muted, RenderAlign::Left);
        }
        y += pen.s.px(36.0);
    }
    let body = match args.kind {
        RenderKind::Table => table(&pen, args, inner)?,
        RenderKind::Cards => cards(&pen, &args.cards, inner)?,
        RenderKind::Brief => brief(&pen, &args.metrics, &args.sections, inner)?,
        RenderKind::Chart => chart(&pen, args, inner)?,
    };
    page.put(&body, pen.s.pad(), y);
    y += body.height;
    if let Some(footer) = args.footer.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        y += pen.s.px(32.0);
        page.line(pen.s.pad(), y, width as f32 - pen.s.pad(), y, theme.line, pen.s.hairline());
        y += pen.s.px(18.0);
        y += page.text(&pen.m.wrap(footer, inner, pen.s.small()), pen.s.pad(), y, pen.s.small(), theme.muted, RenderAlign::Left);
    }
    y += pen.s.pad();
    let height = y.ceil() as u32;
    if height > HEIGHT_MOST {
        return Err(format!("this picture would be {height}px tall, over the {HEIGHT_MOST}px it may be: split it into several pictures (fewer rows, cards or sections each), or make it wider"));
    }
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}"><rect width="{width}" height="{height}" fill="{}"/>{}</svg>"#,
        theme.page, page.svg
    );
    let tree = usvg::Tree::from_str(&svg, &options()).map_err(|err| format!("the picture could not be drawn: {err}"))?;
    let mut pixmap = tiny_skia::Pixmap::new(width, height).ok_or("the picture could not be made")?;
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut pixmap.as_mut());
    let png = pixmap.encode_png().map_err(|err| format!("the picture could not be written: {err}"))?;
    Ok(Drawn { png, width, height })
}

fn kind_name(kind: RenderKind) -> &'static str {
    match kind {
        RenderKind::Table => "table",
        RenderKind::Cards => "cards picture",
        RenderKind::Brief => "brief",
        RenderKind::Chart => "chart",
    }
}

/// Whether a cell reads as a number (`1,200`, `-3.5`, `42%`, `$9`): a
/// column of them lines up on the right.
fn numeric(cell: &str) -> bool {
    let core = cell.trim().trim_start_matches(['$', '€', '£', '¥', '+', '-', '−']).trim_end_matches(['%', 'x', '×']);
    !core.is_empty() && core.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',') && core.chars().any(|c| c.is_ascii_digit())
}

fn table(pen: &Pen, args: &RenderImageArgs, inner: f32) -> Result<Block, String> {
    let (s, t, m) = (&pen.s, pen.t, pen.m);
    if args.columns.is_empty() || args.rows.is_empty() {
        return Err("a table needs `columns` (each `{label}`) and `rows` (each a list of cells)".into());
    }
    over("columns", args.columns.len(), COLUMNS_MOST)?;
    over("rows", args.rows.len(), ROWS_MOST)?;
    over("highlighted rows", args.highlight_rows.len(), ROWS_MOST)?;
    let n = args.columns.len();
    if let Some((at, row)) = args.rows.iter().enumerate().find(|(_, row)| row.len() > n) {
        return Err(format!("row {at} has {} cells, but there are {n} columns", row.len()));
    }
    let cell = |row: &Vec<String>, c: usize| row.get(c).map(String::as_str).unwrap_or("").trim().to_owned();
    let (head, body) = (s.small_bold(), s.body());
    let (pad_x, pad_y) = (s.px(18.0), s.px(14.0));
    // Each column as wide as it would like, then held to the room there is.
    let mut natural = vec![0f32; n];
    let mut least = vec![0f32; n];
    for (c, column) in args.columns.iter().enumerate() {
        natural[c] = m.natural(&column.label, head);
        least[c] = m.longest_word(&column.label, head);
        for row in &args.rows {
            let text = cell(row, c);
            natural[c] = natural[c].max(m.natural(&text, body));
            least[c] = least[c].max(m.longest_word(&text, body));
        }
        natural[c] += 2.0 * pad_x;
        least[c] = (least[c] + 2.0 * pad_x).max(s.px(72.0)).min(natural[c]);
    }
    let widths = share(&natural, &least, inner);
    let align: Vec<RenderAlign> = args
        .columns
        .iter()
        .enumerate()
        .map(|(c, column)| {
            column.align.unwrap_or_else(|| {
                let cells: Vec<String> = args.rows.iter().map(|row| cell(row, c)).filter(|t| !t.is_empty()).collect();
                if !cells.is_empty() && cells.iter().all(|t| numeric(t)) { RenderAlign::Right } else { RenderAlign::Left }
            })
        })
        .collect();
    let x_of = |c: usize| widths[..c].iter().sum::<f32>();
    let anchor = |c: usize| match align[c] {
        RenderAlign::Left => x_of(c) + pad_x,
        RenderAlign::Center => x_of(c) + widths[c] / 2.0,
        RenderAlign::Right => x_of(c) + widths[c] - pad_x,
    };
    let mut out = Block::default();
    let mut rows = Block::default();
    // The header row, on a tint.
    let wrapped: Vec<Vec<String>> = args.columns.iter().enumerate().map(|(c, col)| m.wrap(&col.label, widths[c] - 2.0 * pad_x, head)).collect();
    let tall = wrapped.iter().map(Vec::len).max().unwrap_or(1).max(1) as f32 * head.line() + 2.0 * pad_y;
    rows.rect(0.0, 0.0, inner, tall, 0.0, t.tint, 1.0);
    for (c, lines) in wrapped.iter().enumerate() {
        rows.text(lines, anchor(c), pad_y, head, t.muted, align[c]);
    }
    let mut y = tall;
    for (r, row) in args.rows.iter().enumerate() {
        let wrapped: Vec<Vec<String>> = (0..n).map(|c| m.wrap(&cell(row, c), widths[c] - 2.0 * pad_x, body)).collect();
        let tall = wrapped.iter().map(Vec::len).max().unwrap_or(1).max(1) as f32 * body.line() + 2.0 * pad_y;
        rows.line(0.0, y, inner, y, t.line, s.hairline());
        if args.highlight_rows.contains(&(r as u32)) {
            rows.rect(0.0, y, inner, tall, 0.0, t.accent, 0.10);
            rows.rect(0.0, y, s.px(5.0), tall, 0.0, t.accent, 1.0);
        }
        for (c, lines) in wrapped.iter().enumerate() {
            let ty = if c == 0 { s.strong() } else { body };
            rows.text(lines, anchor(c), y + pad_y, ty, t.ink, align[c]);
        }
        y += tall;
    }
    // Clipped to the card's rounded corners.
    let clip = "table-clip";
    let _ = write!(out.svg, r#"<clipPath id="{clip}"><rect width="{inner:.2}" height="{y:.2}" rx="{:.2}"/></clipPath>"#, s.radius());
    out.frame(0.0, 0.0, inner, y, s.radius(), t.surface, t.line, s.hairline());
    let _ = write!(out.svg, r#"<g clip-path="url(#{clip})">{}</g>"#, rows.svg);
    out.frame(0.0, 0.0, inner, y, s.radius(), "none", t.line, s.hairline());
    out.height = y;
    Ok(out)
}

/// Widths for columns that would like `natural` and need at least
/// `least`, sharing `room`: more than they would like is shared out by
/// what each would like; less, each gets its least and the rest by how
/// much more it would like.
fn share(natural: &[f32], least: &[f32], room: f32) -> Vec<f32> {
    let want: f32 = natural.iter().sum();
    if want <= room {
        return natural.iter().map(|w| w + (room - want) * w / want.max(1.0)).collect();
    }
    let need: f32 = least.iter().sum();
    if need >= room {
        return least.iter().map(|w| room * w / need.max(1.0)).collect();
    }
    let more: f32 = natural.iter().zip(least).map(|(n, l)| n - l).sum();
    natural.iter().zip(least).map(|(n, l)| l + (room - need) * (n - l) / more.max(1.0)).collect()
}

/// Label and value side by side, a hairline between rows.
fn fields(pen: &Pen, fields: &[RenderField], width: f32) -> Block {
    let (s, t, m) = (&pen.s, pen.t, pen.m);
    let mut out = Block::default();
    let label_w = (width * 0.4).floor();
    let gap = s.px(16.0);
    let value_w = width - label_w - gap;
    let mut y = 0.0;
    for (n, field) in fields.iter().enumerate() {
        if n > 0 {
            out.line(0.0, y, width, y, t.line, s.hairline());
        }
        let pad = s.px(10.0);
        let label = m.wrap(&field.label, label_w, s.small());
        let value = m.wrap(&field.value, value_w, s.body());
        let label_h = out.text(&label, 0.0, y + pad + (s.body().line() - s.small().line()).max(0.0) / 2.0, s.small(), t.muted, RenderAlign::Left);
        let value_h = out.text(&value, label_w + gap, y + pad, s.body(), t.ink, RenderAlign::Left);
        y += label_h.max(value_h).max(s.body().line()) + 2.0 * pad;
    }
    out.height = y;
    out
}

/// Bullets, each with a short dash before it.
fn bullets(pen: &Pen, items: &[String], width: f32) -> Block {
    let (s, t, m) = (&pen.s, pen.t, pen.m);
    let mut out = Block::default();
    let indent = s.px(28.0);
    let mut y = 0.0;
    for item in items.iter().map(|b| b.trim()).filter(|b| !b.is_empty()) {
        let lines = m.wrap(item, width - indent, s.body());
        let mid = y + s.body().line() / 2.0;
        out.rect(0.0, mid - s.px(1.5), s.px(12.0), s.px(3.0), s.px(1.5), t.muted, 1.0);
        y += out.text(&lines, indent, y, s.body(), t.ink, RenderAlign::Left) + s.px(6.0);
    }
    out.height = (y - s.px(6.0)).max(0.0);
    out
}

/// A badge: short words on a soft pill.
fn badge(pen: &Pen, text: &str, color: &str, soft: &str, soft_opacity: f32, room: f32) -> Block {
    let (s, m) = (&pen.s, pen.m);
    let ty = s.small_bold();
    let pad_x = s.px(14.0);
    let lines = m.wrap(text, room - 2.0 * pad_x, ty);
    let w = (lines.iter().map(|l| m.width(l, ty)).fold(0.0, f32::max) + 2.0 * pad_x).min(room);
    let h = lines.len().max(1) as f32 * ty.line() + s.px(8.0);
    let mut out = Block::default();
    out.rect(0.0, 0.0, w, h, h.min(s.px(40.0)) / 2.0, soft, soft_opacity);
    out.text(&lines, pad_x, s.px(4.0), ty, color, RenderAlign::Left);
    out.height = h;
    out
}

/// One card's content at `width`, its frame drawn by the caller.
fn card_inside(pen: &Pen, card: &RenderCard, width: f32) -> Block {
    let (s, t, m) = (&pen.s, pen.t, pen.m);
    let mut out = Block::default();
    let mut y = 0.0;
    let label = card.badge.as_deref().map(str::trim).filter(|b| !b.is_empty()).or(card.recommended.then_some("Recommended"));
    if let Some(label) = label {
        let pill = if card.recommended { badge(pen, label, t.accent, t.accent, 0.12, width) } else { badge(pen, label, t.muted, t.tint, 1.0, width) };
        out.put(&pill, 0.0, y);
        y += pill.height + s.px(14.0);
    }
    y += out.text(&m.wrap(&card.heading, width, s.heading()), 0.0, y, s.heading(), t.ink, RenderAlign::Left);
    if !card.fields.is_empty() {
        y += s.px(12.0);
        let block = fields(pen, &card.fields, width);
        out.put(&block, 0.0, y);
        y += block.height;
    }
    if !card.bullets.is_empty() {
        y += s.px(16.0);
        let block = bullets(pen, &card.bullets, width);
        out.put(&block, 0.0, y);
        y += block.height;
    }
    out.height = y;
    out
}

fn cards(pen: &Pen, cards: &[RenderCard], inner: f32) -> Result<Block, String> {
    let (s, t) = (&pen.s, pen.t);
    if cards.is_empty() {
        return Err("a cards picture needs `cards` (2 to 4 read best), each with a `heading`".into());
    }
    over("cards", cards.len(), CARDS_MOST)?;
    for card in cards {
        over("fields in a card", card.fields.len(), ITEMS_MOST)?;
        over("bullets in a card", card.bullets.len(), ITEMS_MOST)?;
    }
    let across = if inner < s.px(700.0) {
        1
    } else {
        match cards.len() {
            1 => 1,
            3 => 3,
            _ => 2,
        }
    };
    let gap = s.gap();
    let card_w = (inner - gap * (across - 1) as f32) / across as f32;
    let pad = s.px(28.0);
    let mut out = Block::default();
    let mut y = 0.0;
    for row in cards.chunks(across) {
        let insides: Vec<Block> = row.iter().map(|card| card_inside(pen, card, card_w - 2.0 * pad)).collect();
        let tall = insides.iter().map(|b| b.height).fold(0.0, f32::max) + 2.0 * pad;
        for (n, (card, inside)) in row.iter().zip(&insides).enumerate() {
            let x = n as f32 * (card_w + gap);
            if card.recommended {
                out.frame(x, y, card_w, tall, s.radius(), t.surface, t.accent, s.px(3.0));
            } else {
                out.frame(x, y, card_w, tall, s.radius(), t.surface, t.line, s.hairline());
            }
            out.put(inside, x + pad, y + pad);
        }
        y += tall + gap;
    }
    out.height = y - gap;
    Ok(out)
}

/// Whether a change reads as a rise, a fall, or neither.
fn direction(delta: &str) -> Option<bool> {
    match delta.trim().chars().next()? {
        '+' | '↑' | '▲' => Some(true),
        '-' | '−' | '↓' | '▼' => Some(false),
        _ => None,
    }
}

fn metric_tile(pen: &Pen, metric: &RenderMetric, width: f32) -> Block {
    let (s, t, m) = (&pen.s, pen.t, pen.m);
    let mut out = Block::default();
    let mut y = out.text(&m.wrap(&metric.label, width, s.small()), 0.0, 0.0, s.small(), t.muted, RenderAlign::Left);
    y += s.px(6.0);
    y += out.text(&m.wrap(&metric.value, width, s.figure()), 0.0, y, s.figure(), t.ink, RenderAlign::Left);
    if let Some(delta) = metric.delta.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        let color = match direction(delta) {
            Some(true) => t.accent,
            Some(false) => t.fall,
            None => t.muted,
        };
        y += s.px(4.0);
        y += out.text(&m.wrap(delta, width, s.small_bold()), 0.0, y, s.small_bold(), color, RenderAlign::Left);
    }
    out.height = y;
    out
}

fn section_inside(pen: &Pen, section: &RenderSection, width: f32) -> Block {
    let (s, t, m) = (&pen.s, pen.t, pen.m);
    let mut out = Block::default();
    let mut y = out.text(&m.wrap(&section.heading, width, s.heading()), 0.0, 0.0, s.heading(), t.ink, RenderAlign::Left);
    if !section.fields.is_empty() {
        y += s.px(10.0);
        let block = fields(pen, &section.fields, width);
        out.put(&block, 0.0, y);
        y += block.height;
    }
    if !section.bullets.is_empty() {
        y += s.px(14.0);
        let block = bullets(pen, &section.bullets, width);
        out.put(&block, 0.0, y);
        y += block.height;
    }
    out.height = y;
    out
}

fn brief(pen: &Pen, metrics: &[RenderMetric], sections: &[RenderSection], inner: f32) -> Result<Block, String> {
    let (s, t) = (&pen.s, pen.t);
    if sections.is_empty() && metrics.is_empty() {
        return Err("a brief needs `sections` (each with a `heading`, and `fields` or `bullets`), `metrics`, or both".into());
    }
    over("metrics", metrics.len(), METRICS_MOST)?;
    over("sections", sections.len(), SECTIONS_MOST)?;
    for section in sections {
        over("fields in a section", section.fields.len(), ITEMS_MOST)?;
        over("bullets in a section", section.bullets.len(), ITEMS_MOST)?;
    }
    let gap = s.gap();
    let mut out = Block::default();
    let mut y = 0.0;
    if !metrics.is_empty() {
        let across = (if inner < s.px(700.0) { 2 } else { 4 }).min(metrics.len()).max(1);
        let tile_w = (inner - gap * (across - 1) as f32) / across as f32;
        let pad = s.px(24.0);
        for row in metrics.chunks(across) {
            let tiles: Vec<Block> = row.iter().map(|metric| metric_tile(pen, metric, tile_w - 2.0 * pad)).collect();
            let tall = tiles.iter().map(|b| b.height).fold(0.0, f32::max) + 2.0 * pad;
            for (n, tile) in tiles.iter().enumerate() {
                let x = n as f32 * (tile_w + gap);
                out.frame(x, y, tile_w, tall, s.radius(), t.surface, t.line, s.hairline());
                out.put(tile, x + pad, y + pad);
            }
            y += tall + gap;
        }
    }
    let pad = s.px(28.0);
    for section in sections {
        let inside = section_inside(pen, section, inner - 2.0 * pad);
        let tall = inside.height + 2.0 * pad;
        out.frame(0.0, y, inner, tall, s.radius(), t.surface, t.line, s.hairline());
        out.put(&inside, pad, y + pad);
        y += tall + gap;
    }
    out.height = y - gap;
    Ok(out)
}

// ------------------------------------------------------------------ chart

/// A value as a person reads it: whole numbers with separators, others to
/// two places at most, with the unit (a currency sign before, `%` close
/// after, any other after a space).
fn figure(value: f64, unit: Option<&str>) -> String {
    let rounded = if value.abs() >= 100.0 { (value * 10.0).round() / 10.0 } else { (value * 100.0).round() / 100.0 };
    let mut text = if rounded.fract() == 0.0 && rounded.abs() < 1e15 {
        let whole = rounded.abs() as u64;
        let digits = whole.to_string();
        // Groups of three from the right, joined with commas.
        let mut groups: Vec<&str> = digits.as_bytes().rchunks(3).map(|group| std::str::from_utf8(group).unwrap_or_default()).collect();
        groups.reverse();
        let grouped = groups.join(",");
        if rounded < 0.0 { format!("-{grouped}") } else { grouped }
    } else {
        let text = format!("{rounded:.2}");
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    if let Some(unit) = unit.map(str::trim).filter(|u| !u.is_empty()) {
        if ["$", "€", "£", "¥", "₹"].contains(&unit) {
            let negative = text.starts_with('-');
            let digits = text.trim_start_matches('-');
            text = format!("{}{unit}{digits}", if negative { "-" } else { "" });
        } else if unit == "%" {
            text.push('%');
        } else {
            text = format!("{text} {unit}");
        }
    }
    text
}

/// Round bounds and a step for an axis over `low..=high`, zero always on it.
fn ticks(low: f64, high: f64) -> (f64, f64, f64) {
    let (low, mut high) = (low.min(0.0), high.max(0.0));
    if high - low <= f64::EPSILON {
        high = low + 1.0;
    }
    let rough = (high - low) / 5.0;
    let power = 10f64.powf(rough.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|k| k * power).find(|step| *step >= rough).unwrap_or(10.0 * power);
    let low = (low / step).floor() * step;
    let mut high = (high / step).ceil() * step;
    if high - low <= f64::EPSILON {
        high = low + step;
    }
    (low, high, step)
}

fn chart(pen: &Pen, args: &RenderImageArgs, inner: f32) -> Result<Block, String> {
    let (s, t, m) = (&pen.s, pen.t, pen.m);
    let kind = args.chart_type.unwrap_or_default();
    if args.labels.is_empty() || args.series.is_empty() {
        return Err("a chart needs `labels` and `series` (each `{name?, values}`, a value per label)".into());
    }
    over("labels", args.labels.len(), LABELS_MOST)?;
    over("series", args.series.len(), SERIES_MOST)?;
    for (n, series) in args.series.iter().enumerate() {
        if series.values.len() != args.labels.len() {
            return Err(format!("series {n} has {} values, but there are {} labels: give one value per label", series.values.len(), args.labels.len()));
        }
        if series.values.iter().any(|v| !v.is_finite()) {
            return Err(format!("series {n} holds a value that is not a number"));
        }
    }
    let unit = args.unit.as_deref();
    let series = if kind == ChartType::Progress { &args.series[..1] } else { &args.series[..] };
    let pad = s.px(28.0);
    let width = inner - 2.0 * pad;
    let mut plot = Block::default();
    let mut y = 0.0;
    // A legend when there is more than one series, or the one is named.
    let named = series.len() > 1 || series.iter().any(|s| s.name.as_deref().is_some_and(|n| !n.trim().is_empty()));
    if named && kind != ChartType::Progress {
        let mut x = 0.0;
        let ty = s.small();
        for (n, one) in series.iter().enumerate() {
            let name = one.name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| format!("Series {}", n + 1));
            let name: String = m.wrap(&name, width / 2.0, ty).into_iter().next().unwrap_or_default();
            let w = s.px(18.0) + s.px(10.0) + m.width(&name, ty) + s.px(28.0);
            if x > 0.0 && x + w > width {
                x = 0.0;
                y += ty.line() + s.px(6.0);
            }
            plot.rect(x, y + (ty.line() - s.px(14.0)) / 2.0, s.px(18.0), s.px(14.0), s.px(4.0), t.series[n], 1.0);
            plot.text(&[name], x + s.px(28.0), y, ty, t.muted, RenderAlign::Left);
            x += w;
        }
        y += ty.line() + s.px(20.0);
    }
    match kind {
        ChartType::Bar | ChartType::Line => y += columns_or_lines(pen, &mut plot, kind, &args.labels, series, unit, width, y),
        ChartType::Hbar => y += bars_across(pen, &mut plot, &args.labels, series, unit, width, y),
        ChartType::Progress => y += progress(pen, &mut plot, &args.labels, &series[0].values, unit, width, y),
    }
    let mut out = Block::default();
    out.frame(0.0, 0.0, inner, y + 2.0 * pad, s.radius(), t.surface, t.line, s.hairline());
    out.put(&plot, pad, pad);
    out.height = y + 2.0 * pad;
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn columns_or_lines(pen: &Pen, plot: &mut Block, kind: ChartType, labels: &[String], series: &[pill_proto::visual::ChartSeries], unit: Option<&str>, width: f32, top: f32) -> f32 {
    let (s, t, m) = (&pen.s, pen.t, pen.m);
    let all = series.iter().flat_map(|s| s.values.iter().copied());
    let (low, high) = all.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
    let (low, high, step) = ticks(low, high);
    let small = s.small();
    let steps = ((high - low) / step).round() as usize;
    let tick_labels: Vec<String> = (0..=steps).map(|n| figure(low + n as f64 * step, unit)).collect();
    let axis_w = tick_labels.iter().map(|l| m.width(l, small)).fold(0.0, f32::max) + s.px(14.0);
    let plot_h = (width * 0.5).clamp(s.px(300.0), s.px(560.0));
    let plot_w = width - axis_w;
    let y_of = |v: f64| top + plot_h - ((v - low) / (high - low)) as f32 * plot_h;
    for (n, label) in tick_labels.iter().enumerate() {
        let v = low + n as f64 * step;
        let y = y_of(v);
        plot.line(axis_w, y, width, y, t.line, s.hairline());
        plot.text(std::slice::from_ref(label), axis_w - s.px(12.0), y - small.line() / 2.0, small, t.muted, RenderAlign::Right);
    }
    let zero = y_of(0.0);
    plot.line(axis_w, zero, width, zero, t.muted, s.hairline());
    let slot = plot_w / labels.len() as f32;
    // Labels under the slots, two lines at most; too narrow, every k-th.
    let every = ((s.px(64.0) / slot).ceil() as usize).max(1);
    let mut under: f32 = 0.0;
    for (n, label) in labels.iter().enumerate() {
        if n % every != 0 {
            continue;
        }
        let room = slot * every as f32 - s.px(6.0);
        let mut lines = m.wrap(label, room, small);
        if lines.len() > 2 {
            lines.truncate(2);
            if let Some(last) = lines.last_mut() {
                while !last.is_empty() && m.width(&format!("{last}…"), small) > room {
                    last.pop();
                }
                last.push('…');
            }
        }
        let x = axis_w + slot * (n as f32 + 0.5);
        under = under.max(plot.text(&lines, x, top + plot_h + s.px(12.0), small, t.muted, RenderAlign::Center));
    }
    match kind {
        ChartType::Line => {
            for (k, one) in series.iter().enumerate() {
                let points: Vec<(f32, f32)> = one.values.iter().enumerate().map(|(n, v)| (axis_w + slot * (n as f32 + 0.5), y_of(*v))).collect();
                let path: Vec<String> = points.iter().map(|(x, y)| format!("{x:.2},{y:.2}")).collect();
                let _ = write!(plot.svg, r#"<polyline points="{}" fill="none" stroke="{}" stroke-width="{:.2}" stroke-linejoin="round" stroke-linecap="round"/>"#, path.join(" "), t.series[k], s.px(4.0));
                if points.len() <= 30 {
                    for (x, y) in points {
                        let _ = write!(plot.svg, r#"<circle cx="{x:.2}" cy="{y:.2}" r="{:.2}" fill="{}" stroke="{}" stroke-width="{:.2}"/>"#, s.px(6.0), t.surface, t.series[k], s.px(3.0));
                    }
                }
            }
        }
        _ => {
            let group = slot * 0.72;
            let bar = group / series.len() as f32;
            for (k, one) in series.iter().enumerate() {
                for (n, v) in one.values.iter().enumerate() {
                    let x = axis_w + slot * n as f32 + (slot - group) / 2.0 + bar * k as f32;
                    let (a, b) = (y_of(*v), zero);
                    let (y, h) = (a.min(b), (a - b).abs());
                    plot.rect(x + bar * 0.08, y, bar * 0.84, h, (bar * 0.12).min(s.px(6.0)), t.series[k], 1.0);
                    // Values over the bars when they fit.
                    if series.len() == 1 && labels.len() <= 16 {
                        let text = figure(*v, unit);
                        if m.width(&text, s.small_bold()) <= slot {
                            let above = if *v >= 0.0 { y - s.small_bold().line() } else { y + h };
                            plot.text(&[text], x + bar / 2.0, above, s.small_bold(), t.ink, RenderAlign::Center);
                        }
                    }
                }
            }
        }
    }
    plot_h + s.px(12.0) + under
}

#[allow(clippy::too_many_arguments)]
fn bars_across(pen: &Pen, plot: &mut Block, labels: &[String], series: &[pill_proto::visual::ChartSeries], unit: Option<&str>, width: f32, top: f32) -> f32 {
    let (s, t, m) = (&pen.s, pen.t, pen.m);
    let body = s.body();
    let label_w = (labels.iter().map(|l| m.natural(l, body)).fold(0.0, f32::max) + s.px(16.0)).min(width * 0.36);
    let all = series.iter().flat_map(|s| s.values.iter().copied());
    let (low, high) = all.fold((0f64, 0f64), |(lo, hi), v| (lo.min(v), hi.max(v)));
    let high = if high - low <= f64::EPSILON { low + 1.0 } else { high };
    let value_w = series.iter().flat_map(|one| one.values.iter()).map(|v| m.width(&figure(*v, unit), s.small_bold())).fold(0.0, f32::max) + s.px(12.0);
    let track = (width - label_w - value_w).max(s.px(80.0));
    let x_of = |v: f64| label_w + ((v - low) / (high - low)) as f32 * track;
    let thick = s.px(26.0);
    let mut y = top;
    for (n, label) in labels.iter().enumerate() {
        let lines = m.wrap(label, label_w - s.px(16.0), body);
        let bars_h = thick * series.len() as f32 + s.px(6.0) * (series.len() - 1) as f32;
        let row_h = (lines.len().max(1) as f32 * body.line()).max(bars_h);
        if n > 0 {
            plot.line(0.0, y - s.px(10.0), width, y - s.px(10.0), t.line, s.hairline());
        }
        plot.text(&lines, 0.0, y + (row_h - lines.len().max(1) as f32 * body.line()) / 2.0, body, t.ink, RenderAlign::Left);
        let mut by = y + (row_h - bars_h) / 2.0;
        for (k, one) in series.iter().enumerate() {
            let v = one.values[n];
            let (a, b) = (x_of(v), x_of(0.0));
            let (x, w) = (a.min(b), (a - b).abs());
            plot.rect(x, by, w.max(s.px(2.0)), thick, s.px(6.0), t.series[k], 1.0);
            let text = figure(v, unit);
            plot.text(&[text], x + w + s.px(10.0), by + (thick - s.small_bold().line()) / 2.0, s.small_bold(), t.ink, RenderAlign::Left);
            by += thick + s.px(6.0);
        }
        y += row_h + s.px(20.0);
    }
    y - top - s.px(20.0)
}

fn progress(pen: &Pen, plot: &mut Block, labels: &[String], values: &[f64], unit: Option<&str>, width: f32, top: f32) -> f32 {
    let (s, t, m) = (&pen.s, pen.t, pen.m);
    let body = s.body();
    let mut y = top;
    for (label, value) in labels.iter().zip(values) {
        let shown = figure(*value, Some(unit.unwrap_or("%")));
        let value_w = m.width(&shown, s.strong()) + s.px(16.0);
        let lines = m.wrap(label, width - value_w, body);
        let h = plot.text(&lines, 0.0, y, body, t.ink, RenderAlign::Left).max(body.line());
        plot.text(&[shown], width, y, s.strong(), t.ink, RenderAlign::Right);
        y += h + s.px(10.0);
        let bar = s.px(16.0);
        plot.rect(0.0, y, width, bar, bar / 2.0, t.tint, 1.0);
        let filled = (value.clamp(0.0, 100.0) / 100.0) as f32 * width;
        if filled > 0.0 {
            plot.rect(0.0, y, filled.max(bar), bar, bar / 2.0, t.series[1], 1.0);
        }
        y += bar + s.px(26.0);
    }
    y - top - s.px(26.0)
}

// ------------------------------------------------------------------- read

/// The name a drawn picture is kept under: its title's words, plain.
fn file_name(title: Option<&str>) -> String {
    let words: String = title.unwrap_or("picture").chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let words: Vec<&str> = words.split('-').filter(|w| !w.is_empty()).collect();
    let stem: String = words.join("-").chars().take(60).collect();
    format!("{}.png", if stem.is_empty() { "picture" } else { stem.trim_end_matches('-') })
}

/// `render.image`: draws the picture, keeps it as the caller's, and says
/// where: its id to send (`channel_send` `attachments`) and its
/// `pill-att://` reference to show in a reply.
pub async fn read(with: &crate::registry::ReadWith<'_>, actor: &Actor, args: Value) -> Result<Value, String> {
    let way = with.way.ok_or("pictures are drawn on the hub")?;
    // Held to who may draw here as well as to the tool list: a thread only
    // when its tools hold `render_image` (a contact's conversation only
    // when it may reply), whichever way it calls.
    match actor {
        Actor::Member { .. } | Actor::Hub => {}
        Actor::Thread { thread } => {
            let id = thread.clone();
            let caller = way.record.read(move |store| crate::tools::caller_in(store, &id)).await.map_err(|err| err.to_string())?;
            if !crate::tools::allowed("render_image", &caller) {
                return Err("`render_image` is not one of this thread's tools".into());
            }
        }
        _ => return Err("pictures are drawn for the member and threads".into()),
    }
    let args: RenderImageArgs = crate::tool_args::from_args(if args.is_null() { json!({}) } else { args }).map_err(|err| format!("the arguments of `render_image`: {err}"))?;
    let stores = way.stores.get().or(with.stores).ok_or("this hub keeps no files")?.clone();
    // Kept as it sends, in no project for a straddler.
    let sender = way.sender_of(actor).await;
    let sender = way.keep_sender_of(actor, &sender).await;
    let name = file_name(args.title.as_deref());
    // At most [`DRAWING_AT_ONCE`] drawings at once. The permit goes into
    // the drawing and is let go only when it ends, so a drawing the caller
    // stopped waiting for still holds its place.
    let permit = match tokio::time::timeout(DRAW_WITHIN, drawing_slots().acquire_owned()).await {
        Ok(Ok(permit)) => permit,
        Ok(Err(_)) => return Err("pictures cannot be drawn now".into()),
        Err(_) => return Err("the hub is busy drawing other pictures: try again shortly".into()),
    };
    let drawing = tokio::task::spawn_blocking(move || {
        let _held = permit;
        draw(&args)
    });
    let drawn = match tokio::time::timeout(DRAW_WITHIN, drawing).await {
        Ok(joined) => joined.map_err(|err| format!("the picture could not be drawn: {err}"))??,
        Err(_) => return Err("the picture took too long to draw: make it simpler".into()),
    };
    let (width, height) = (drawn.width, drawn.height);
    let now = with.now;
    // Drawn for a thread of work: carried into its project as it is kept
    // ([`crate::attachments::keep_bytes`]), so it may send it and make the
    // picture its wiki's (`wiki.asset_upload` with `attachment`); a thread
    // of any other project may not.
    // Noted as made in the thread it was drawn for, so no thread that does
    // not see that one's work reads it by its id, carried anywhere or not.
    let made_in = crate::way_in::made_in_of(actor);
    let meta = tokio::task::spawn_blocking(move || crate::attachments::keep_bytes_in(&stores, &drawn.png, Some(&name), &sender, made_in.as_ref(), now, crate::attachments::UPLOAD_MOST, &[]))
        .await
        .map_err(|err| err.to_string())??;
    Ok(json!({
        "attachment_id": meta.id,
        "inline_ref": format!("pill-att://{}", meta.id),
        "media_type": meta.mime,
        "width": width,
        "height": height,
        "bytes": meta.size,
    }))
}

/// `attachment.picture`: a picture the hub keeps, for the member's app to
/// show a `pill-att://` link: only a picture found so by its bytes (PNG,
/// JPEG, GIF, WebP, or an HEIC's JPEG preview), never SVG or anything a
/// browser would run; named with the thread it is shown in, only one that
/// thread may send ([`crate::attachments::may_send`]) and, read by the
/// thread itself, use behind no sealed wall it does not see ([`shown_in`]).
pub async fn picture(with: &crate::registry::ReadWith<'_>, actor: &Actor, args: Value) -> Result<Value, String> {
    const NOT_KEPT: &str = "no picture is kept under that id";
    let asked: pill_proto::visual::AttachmentPictureArgs = crate::tool_args::from_args(args).map_err(|err| format!("the arguments of `attachment.picture`: {err}"))?;
    let shown_to = shown_to(actor, asked.thread.as_ref(), NOT_KEPT)?;
    let stores = with.stores.or_else(|| with.way.and_then(|way| way.stores.get())).ok_or(NOT_KEPT)?;
    let uploads = stores.uploads.clone();
    let id = asked.attachment.clone();
    shown_in(with, &uploads, &id, shown_to.as_ref(), matches!(actor, Actor::Thread { .. }), NOT_KEPT).await?;
    let meta = crate::attachments::recall(&uploads, &id);
    let max_px = asked.max_px.map(|n| n.clamp(THUMB_PX_LEAST, THUMB_PX_MOST));
    let fit = asked.fit.unwrap_or_default();
    let look = || {
        let (uploads, id) = (uploads.clone(), id.clone());
        tokio::task::spawn_blocking(move || {
            let (media_type, bytes) = crate::assistant::picture_in(&uploads, &id)?;
            let small = max_px.filter(|_| media_type == "image/png").and_then(|px| thumbnail(&bytes, px, fit));
            Some(match small {
                Some((png, width, height)) => ("image/png", png, Some((width, height))),
                None => (media_type, bytes, None),
            })
        })
    };
    let mut shown = look().await.map_err(|err| err.to_string())?;
    // A HEIC kept with no preview is given one now, the caller let in.
    if shown.is_none() && crate::attachments::picture_preview(&uploads, &id, with.way.map(|way| way.places.dictation.as_ref())).await {
        shown = look().await.map_err(|err| err.to_string())?;
    }
    let (media_type, bytes, scaled) = shown.ok_or(NOT_KEPT)?;
    // What is shown, a preview smaller than its picture included.
    let dims = scaled.or_else(|| pill_files::ingest::image_dims(&bytes, media_type)).or_else(|| meta.and_then(|m| m.dims));
    Ok(json!({
        "attachment": asked.attachment,
        "media_type": media_type,
        "bytes_b64": crate::pictures::base64_encode(&bytes),
        "size": bytes.len(),
        "width": dims.map(|d| d.0),
        "height": dims.map(|d| d.1),
    }))
}

/// The sizes a thumbnail may be asked at (`attachment.picture` `max_px`):
/// one asked outside them is held to them. `deliverable_inspect`'s `max_px`
/// is held to the same.
pub(crate) const THUMB_PX_LEAST: u32 = 16;
pub(crate) const THUMB_PX_MOST: u32 = 2048;
/// A PNG of more pixels than this is never decoded for a thumbnail: it is
/// shown as kept. This header check is the one bound on the whole picture
/// (the png crate's own limits hold a row and its side chunks, not the
/// image). While one is made, tiny-skia holds the decoded rows and its RGBA
/// copy together: 4 bytes a pixel for RGBA (the one buffer), 7 for RGB
/// (about 168 MiB at this bound), 5 for grey; besides the file itself, held
/// whole (a kept file at most 20 MiB, a deliverable at most
/// [`crate::deliverables::BYTES_MOST`], 64 MiB).
const THUMB_SOURCE_PIXELS_MOST: u64 = 24 << 20;

/// Whether a PNG of this size has few enough pixels to be made smaller
/// ([`THUMB_SOURCE_PIXELS_MOST`]): one that has not is never told to be
/// asked for smaller.
pub(crate) fn thumbnail_decodes(width: u32, height: u32) -> bool {
    u64::from(width) * u64::from(height) <= THUMB_SOURCE_PIXELS_MOST
}

/// A PNG made smaller, each pixel the average of those it stands for: its
/// bytes, width and height. `contain`: the whole picture, no wider or taller
/// than `max_px`. `cover`: a square cut from its middle, its side the short
/// side's, then made no larger than `max_px` (for a place that crops, so a
/// tall page's capture stays sharp). None when it is no larger than
/// `max_px` either way already, is too large to decode
/// ([`THUMB_SOURCE_PIXELS_MOST`]), does not decode, or would come out no
/// smaller than it is: then it is shown as kept.
pub fn thumbnail(png: &[u8], max_px: u32, fit: pill_proto::visual::PictureFit) -> Option<(Vec<u8>, u32, u32)> {
    // Its size from its header, before anything is decoded.
    if png.len() < 24 || !png.starts_with(b"\x89PNG\r\n\x1a\n") || &png[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(png[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(png[20..24].try_into().ok()?);
    if width == 0 || height == 0 || (width <= max_px && height <= max_px) || !thumbnail_decodes(width, height) {
        return None;
    }
    let source = tiny_skia::Pixmap::decode_png(png).ok()?;
    let (sw, sh) = (source.width(), source.height());
    if sw <= max_px && sh <= max_px {
        return None;
    }
    // The part of it read (x, y, width, height), and the size it comes out at.
    let (part, (tw, th)) = match fit {
        pill_proto::visual::PictureFit::Contain => {
            let long = sw.max(sh);
            let scale = |n: u32| -> u32 { ((u64::from(n) * u64::from(max_px) + u64::from(long) / 2) / u64::from(long)).clamp(1, u64::from(max_px)) as u32 };
            ((0, 0, sw, sh), (scale(sw), scale(sh)))
        }
        pill_proto::visual::PictureFit::Cover => {
            let short = sw.min(sh);
            let side = short.min(max_px);
            (((sw - short) / 2, (sh - short) / 2, short, short), (side, side))
        }
    };
    let small = tiny_skia::Pixmap::from_vec(boxed(&source, part, tw, th), tiny_skia::IntSize::from_wh(tw, th)?)?;
    let bytes = small.encode_png().ok()?;
    (bytes.len() < png.len()).then_some((bytes, tw, th))
}

/// A part of a picture (x, y, width, height) at `tw` by `th`, no larger than
/// it, each pixel the average of those it stands for. An average of
/// premultiplied pixels is itself one.
fn boxed(source: &tiny_skia::Pixmap, (px, py, pw, ph): (u32, u32, u32, u32), tw: u32, th: u32) -> Vec<u8> {
    let from = source.data();
    let stride = source.width() as usize * 4;
    let mut out = Vec::with_capacity(tw as usize * th as usize * 4);
    for ty in 0..th {
        let y0 = py as usize + (u64::from(ty) * u64::from(ph) / u64::from(th)) as usize;
        let y1 = (py as usize + (u64::from(ty + 1) * u64::from(ph) / u64::from(th)) as usize).max(y0 + 1);
        for tx in 0..tw {
            let x0 = px as usize + (u64::from(tx) * u64::from(pw) / u64::from(tw)) as usize;
            let x1 = (px as usize + (u64::from(tx + 1) * u64::from(pw) / u64::from(tw)) as usize).max(x0 + 1);
            let mut sum = [0u64; 4];
            for y in y0..y1 {
                let row = y * stride;
                for pixel in from[row + x0 * 4..row + x1 * 4].as_chunks::<4>().0 {
                    for (total, value) in sum.iter_mut().zip(pixel) {
                        *total += u64::from(*value);
                    }
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u64;
            out.extend(sum.iter().map(|total| ((total + n / 2) / n) as u8));
        }
    }
    out
}

/// The thread a kept file is held to for a caller of `attachment.picture`
/// or `attachment.file`: for the member and the hub, the `thread` named
/// (none: any kept file); for a thread (a lazy tool since TP-2), itself
/// always, so it reads only a file it may send and use ([`shown_in`]: a
/// thread of work in a project the owner's made or carried there; the
/// owner's assistant and a thread outside projects the owner's, never one
/// carried only into a project whose work it does not see; never from a
/// contact's conversation or a sealed compartment, which are refused
/// before), and a `thread` named that is not itself is answered as a file
/// not kept.
/// Anyone else is refused.
fn shown_to(actor: &Actor, named: Option<&pill_proto::ThreadId>, not_kept: &str) -> Result<Option<pill_proto::ThreadId>, String> {
    match actor {
        Actor::Member { .. } | Actor::Hub => Ok(named.cloned()),
        Actor::Thread { thread } if named.is_none_or(|named| named == thread) => Ok(Some(thread.clone())),
        Actor::Thread { .. } => Err(not_kept.into()),
        _ => Err("a kept file is read by a member or a thread".into()),
    }
}

/// Whether a kept file may be shown in `thread`: only what that thread's
/// sender may send, and an unknown thread shows nothing. Refused as one
/// not kept (`not_kept`): nothing says another conversation's exists.
/// Named with no thread, the member sees any. Read by the thread itself
/// (`by_thread`), it is held as every surface that hands a thread a kept
/// file is ([`crate::deliverables::kept_seen`]): a thread of work in a
/// project reads only what was made or carried there
/// ([`crate::attachments::may_send`]), and no thread, the owner's
/// assistant and a thread outside projects too, reads one carried into a
/// project whose work it does not see, nor one carried nowhere that was
/// made in a thread whose work it does not see
/// ([`crate::attachments::made_in`]: a picture drawn, an ask's or a
/// reply's media, a file read to send, a channel's file where it landed;
/// one noted as made in no thread, by none), so no id crosses a sealed
/// compartment's wall. A file kept before origin notes were is held by
/// its carries alone. A thread with a side behind a sealed wall is refused
/// this read before (`Held::Sealed`). Shown to the member in it, any of
/// the owner's, so a picture kept there before carries were noted as it
/// was made still shows in its transcript.
pub(crate) async fn shown_in(with: &crate::registry::ReadWith<'_>, uploads: &std::path::Path, id: &pill_proto::AttachmentId, thread: Option<&pill_proto::ThreadId>, by_thread: bool, not_kept: &str) -> Result<(), String> {
    let Some(thread) = thread else { return Ok(()) };
    let way = with.way.ok_or(not_kept)?;
    let of = thread.clone();
    // The thread and its sender in one read: one wait for the record's
    // readers, not two. A read that fails refuses, as before.
    let sender = way.record.read(move |store| crate::way_in::thread_sender(store, &of)).await.map_err(|err| err.to_string())?;
    let sender = match sender {
        Some(crate::attachments::Sender::Work(_)) if !by_thread => Some(crate::attachments::Sender::Work(None)),
        other => other,
    };
    let Some(sender) = sender.filter(|sender| crate::attachments::may_send(uploads, id, sender)) else { return Err(not_kept.into()) };
    // The thread's own read: past its sender's files, held to the projects
    // it sees, as a send or a deliverable naming it would be. A contact's
    // conversation reads its own contact's alone, settled above.
    if by_thread && !matches!(sender, crate::attachments::Sender::Contact(_)) {
        let project = crate::deliverables::kept_project(way, thread, &sender, crate::deliverables::KeptTarget::None).await;
        if crate::deliverables::kept_unseen(way, thread, sender, vec![id.clone()], project).await.is_some() {
            return Err(not_kept.into());
        }
    }
    Ok(())
}

/// `attachment.file`: any file the hub keeps, for the member's app to open
/// or save a file a message carried (a PDF, a document, an archive): its
/// bytes in base64, its name, and its type as its bytes say it is (never
/// as a sender declared it). The same thread rule as `attachment.picture`.
/// Whole, at most [`crate::attachments::UPLOAD_MOST`]; a file of any size
/// in pieces (`offset`, `length`, each at most
/// [`pill_proto::visual::ATTACHMENT_PIECE_MOST`]), each answered with the
/// file's whole `size`, where it began and whether it reached the end
/// (`eof`). A file the hub keeps on another machine, or one gone, is
/// refused.
pub async fn file(with: &crate::registry::ReadWith<'_>, actor: &Actor, args: Value) -> Result<Value, String> {
    const NOT_KEPT: &str = "no file is kept under that id";
    let asked: pill_proto::visual::AttachmentFileArgs = crate::tool_args::from_args(args).map_err(|err| format!("the arguments of `attachment.file`: {err}"))?;
    let shown_to = shown_to(actor, asked.thread.as_ref(), NOT_KEPT)?;
    let stores = with.stores.or_else(|| with.way.and_then(|way| way.stores.get())).ok_or(NOT_KEPT)?;
    let uploads = stores.uploads.clone();
    let id = asked.attachment.clone();
    shown_in(with, &uploads, &id, shown_to.as_ref(), matches!(actor, Actor::Thread { .. }), NOT_KEPT).await?;
    let meta = crate::attachments::recall(&uploads, &id).ok_or(NOT_KEPT)?;
    if meta.runs_at.is_some() {
        return Err("that file is kept on another machine".into());
    }
    let path = meta.path.clone();
    if asked.offset.is_none() && asked.length.is_none() {
        let bytes = tokio::task::spawn_blocking(move || kept_bytes(&uploads, &path, crate::attachments::UPLOAD_MOST)).await.map_err(|err| err.to_string())??;
        let answer = json!({
            "attachment": asked.attachment,
            "name": meta.name,
            "media_type": meta.mime,
            "size": bytes.len(),
            "offset": 0,
            "eof": true,
        });
        return Ok(with_bytes(answer, bytes));
    }
    let most = pill_proto::visual::ATTACHMENT_PIECE_MOST;
    let (offset, length) = (asked.offset.unwrap_or(0), asked.length.unwrap_or(most).clamp(1, most));
    let (bytes, size) = tokio::task::spawn_blocking(move || kept_piece(&uploads, &path, offset, length)).await.map_err(|err| err.to_string())??;
    let answer = json!({
        "attachment": asked.attachment,
        "name": meta.name,
        "media_type": meta.mime,
        "size": size,
        "offset": offset,
        "eof": offset + bytes.len() as u64 >= size,
    });
    Ok(with_bytes(answer, bytes))
}

/// A kept file's answer with its bytes: handed as they are to the line that
/// asked, when it takes them ([`pill_sync::raw::offer`]: they then follow
/// the answer's JSON, which leaves `bytes_b64` out), else in base64, as
/// ever (an agent's tool call, a line that did not say `binary_bytes`).
fn with_bytes(mut answer: Value, bytes: Vec<u8>) -> Value {
    if let Err(bytes) = pill_sync::raw::offer(bytes) {
        answer["bytes_b64"] = Value::String(crate::pictures::base64_encode(&bytes));
    }
    answer
}

/// A kept file, checked as `attachment.file` checks it: a plain file
/// inside the uploads folder once resolved, opened never through a link,
/// and still a plain file once open. The one check of a kept file's place
/// ([`kept_bytes`], [`kept_piece`], a stream's [`crate::file_stream`]).
pub(crate) fn kept_file(uploads: &std::path::Path, path: impl AsRef<std::path::Path>) -> Result<(std::fs::File, u64), String> {
    const GONE: &str = "no file is kept under that id";
    let path = path.as_ref();
    let root = std::fs::canonicalize(uploads).map_err(|_| GONE)?;
    let kept = std::fs::symlink_metadata(path).map_err(|_| GONE)?;
    if !kept.file_type().is_file() || !std::fs::canonicalize(path).map_err(|_| GONE)?.starts_with(&root) {
        return Err(GONE.into());
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // `O_NONBLOCK`: a FIFO put in the file's place is opened at once
        // (and refused below), never waited on; a plain file reads the same.
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path).map_err(|_| GONE)?;
    // What was opened, not what the path named a moment before: a plain
    // file still (`O_NOFOLLOW` refuses a link, not a FIFO or a folder put
    // in the file's place in between).
    let meta = file.metadata().map_err(|_| GONE)?;
    if !meta.is_file() {
        return Err(GONE.into());
    }
    Ok((file, meta.len()))
}

/// A kept file's bytes: a plain file inside the uploads folder (never one
/// a link leads out of it to), at most `most` bytes.
pub(crate) fn kept_bytes(uploads: &std::path::Path, path: &str, most: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let (file, size) = kept_file(uploads, path)?;
    if size > most {
        return Err(format!("that file is over {}: read it in pieces, with `offset` and `length`", crate::attachments::size_words(most)));
    }
    let mut bytes = Vec::with_capacity(size as usize);
    file.take(most + 1).read_to_end(&mut bytes).map_err(|_| "no file is kept under that id")?;
    Ok(bytes)
}

/// One piece of a kept file, of any size: at most `length` bytes from
/// `offset`, and the file's whole size. From its very end: no bytes.
fn kept_piece(uploads: &std::path::Path, path: &str, offset: u64, length: u64) -> Result<(Vec<u8>, u64), String> {
    use std::io::{Read, Seek, SeekFrom};
    let (mut file, size) = kept_file(uploads, path)?;
    if offset > size {
        return Err(format!("`offset` {offset} is past the file's end: it is {size} bytes"));
    }
    file.seek(SeekFrom::Start(offset)).map_err(|err| err.to_string())?;
    let mut bytes = Vec::with_capacity(length.min(size - offset) as usize);
    file.take(length).read_to_end(&mut bytes).map_err(|err| err.to_string())?;
    Ok((bytes, size))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::visual::{ChartSeries, RenderColumn};

    /// `attachment.picture` of a HEIC kept with no preview: one who may not
    /// see it has nothing fetched for it and nothing run on it, whether or
    /// not the hub's FFmpeg is in place; the member is shown its preview,
    /// made then, at the preview's own size.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_heics_preview_is_made_only_for_one_who_may_see_it_and_said_at_its_own_size() {
        use std::sync::atomic::Ordering;
        let dir = std::env::temp_dir().join(format!("pill-hub-heic-picture-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = std::sync::Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let me = Actor::Member { member: owner };
        let ffmpeg = crate::dictation::tests::HeicFfmpeg::new("picture", true).await;
        hub.way.places.dictation.pin_ffmpeg(vec![ffmpeg.pin.clone()]);
        let make = |id: &'static str, name: &str, args: Value| {
            let command: pill_proto::Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            let (record, actor) = (hub.record.clone(), me.clone());
            async move {
                match record.apply(pill_proto::Envelope::new(id, actor, command)).await.expect("applied").output {
                    pill_proto::Output::Created { row } => row.id,
                    other => panic!("{other:?}"),
                }
            }
        };
        let project = make("project", "project.create", json!({ "name": "Spring launch" })).await;
        let thread: pill_proto::ThreadId = make("thread", "thread.create", json!({ "project": project, "title": "Builds" })).await.parse().unwrap();
        let other: pill_proto::ThreadId = make("other", "thread.create", json!({ "project": project, "title": "Tests" })).await.parse().unwrap();

        // The owner's own, carried into no project.
        let stores = hub.way.stores.get().unwrap();
        let [seen, unseen] = ["IMG_0454.heic", "IMG_0455.heic"].map(|name| crate::attachments::keep_upload(stores, &ffmpeg.heic, Some(name), None, 1).unwrap().id);
        let with = crate::registry::ReadWith { now: 1, transcripts: None, past: None, places: None, way: Some(&hub.way), stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
        let refused = |id: pill_proto::AttachmentId| {
            let (with, thread, other) = (&with, thread.clone(), other.clone());
            async move {
                let worker = Actor::Thread { thread };
                for args in [json!({ "attachment": id }), json!({ "attachment": id, "thread": other })] {
                    assert_eq!(picture(with, &worker, args).await.unwrap_err(), "no picture is kept under that id");
                }
            }
        };
        refused(seen.clone()).await;
        assert_eq!((ffmpeg.asked.load(Ordering::SeqCst), ffmpeg.ran()), (0, 0), "nothing fetched, nothing run");

        let shown = picture(&with, &me, json!({ "attachment": seen })).await.unwrap();
        assert_eq!((&shown["media_type"], &shown["width"], &shown["height"]), (&json!("image/jpeg"), &json!(921), &json!(2000)), "the preview's own size, not the photo's");
        assert_eq!(crate::pictures::base64_decode(shown["bytes_b64"].as_str().unwrap()).unwrap(), ffmpeg.jpeg);
        assert_eq!((ffmpeg.asked.load(Ordering::SeqCst), ffmpeg.ran()), (1, 1));

        // In place now: still nothing is run for one who may not see it.
        refused(unseen.clone()).await;
        assert_eq!(ffmpeg.ran(), 1);
        assert!(crate::attachments::recall(&stores.uploads, &unseen).unwrap().derivatives.is_empty());
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The one check of a kept file's place opens only a plain file inside
    /// the uploads folder, named by a path or its words alike, and says its
    /// size as the opened file has it; a folder, a link (in or out), a FIFO,
    /// a file outside and one gone are refused in the same words.
    #[test]
    fn a_kept_file_is_opened_only_as_a_plain_file_inside_the_uploads_folder() {
        let root = std::env::temp_dir().join(format!("pill-kept-file-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let uploads = root.join("uploads");
        std::fs::create_dir_all(uploads.join("ef")).unwrap();
        let outside = root.join("secret.txt");
        std::fs::write(&outside, b"not the hub's").unwrap();
        let kept = uploads.join("ef").join("clip.mp4");
        std::fs::write(&kept, b"0123456789").unwrap();
        let (_, size) = kept_file(&uploads, &kept).unwrap();
        assert_eq!(size, 10);
        let (_, size) = kept_file(&uploads, &*kept.to_string_lossy()).unwrap();
        assert_eq!(size, 10, "a path's words open it alike");
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut refused = vec![uploads.join("ef"), uploads.join("ef").join("gone.mp4"), outside.clone()];
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, uploads.join("ef").join("out.mp4")).unwrap();
            std::os::unix::fs::symlink(&kept, uploads.join("ef").join("in.mp4")).unwrap();
            let fifo = uploads.join("ef").join("pipe.mp4");
            let named = std::ffi::CString::new(fifo.to_string_lossy().as_bytes()).unwrap();
            // SAFETY: a valid C string, and a mode; nothing else is touched.
            assert_eq!(unsafe { libc::mkfifo(named.as_ptr(), 0o600) }, 0);
            refused.extend([uploads.join("ef").join("out.mp4"), uploads.join("ef").join("in.mp4"), fifo]);
        }
        for p in refused {
            let why = kept_file(&uploads, &p).unwrap_err();
            assert_eq!(why, "no file is kept under that id", "{}", p.display());
        }
        // An uploads folder that is not there: nothing in it is kept.
        assert!(kept_file(&root.join("nowhere"), &kept).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A kept file is read only as a plain file inside the uploads folder, at
    /// most what is asked: never through a link, never a folder, never past
    /// the most, never one gone.
    #[test]
    fn a_kept_file_is_read_only_as_a_plain_file_inside_the_uploads_folder() {
        let root = std::env::temp_dir().join(format!("pill-kept-bytes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let uploads = root.join("uploads");
        std::fs::create_dir_all(uploads.join("ab")).unwrap();
        let outside = root.join("secret.txt");
        std::fs::write(&outside, b"not the hub's").unwrap();
        let kept = uploads.join("ab").join("notes.txt");
        std::fs::write(&kept, b"Line one\n").unwrap();
        let path = |p: &std::path::Path| p.to_string_lossy().into_owned();
        assert_eq!(kept_bytes(&uploads, &path(&kept), 25 << 20).unwrap(), b"Line one\n");
        // Over the most: refused, said in plain words.
        let why = kept_bytes(&uploads, &path(&kept), 4).unwrap_err();
        assert!(why.contains("over"), "{why}");
        // A folder, a path gone, a file outside, a link inside to one outside
        // and a link to one inside: refused alike.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, uploads.join("ab").join("out.txt")).unwrap();
            std::os::unix::fs::symlink(&kept, uploads.join("ab").join("in.txt")).unwrap();
        }
        let mut refused = vec![uploads.join("ab"), uploads.join("ab").join("gone.txt"), outside.clone()];
        if cfg!(unix) {
            refused.extend([uploads.join("ab").join("out.txt"), uploads.join("ab").join("in.txt")]);
        }
        for p in refused {
            let why = kept_bytes(&uploads, &path(&p), 25 << 20).unwrap_err();
            assert_eq!(why, "no file is kept under that id", "{}", p.display());
            let why = kept_piece(&uploads, &path(&p), 0, 4).unwrap_err();
            assert_eq!(why, "no file is kept under that id", "{}", p.display());
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A kept file of any size is read in pieces: each at most what is
    /// asked, with the file's whole size, from its end no bytes, and past
    /// it refused; whole, one over the most is told to go in pieces.
    #[test]
    fn a_kept_file_is_read_in_pieces_whatever_its_size() {
        let root = std::env::temp_dir().join(format!("pill-kept-piece-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let uploads = root.join("uploads");
        std::fs::create_dir_all(uploads.join("cd")).unwrap();
        let whole: Vec<u8> = (0..(10u32 << 20) + 7).map(|n| (n % 253) as u8).collect();
        let kept = uploads.join("cd").join("big.bin");
        std::fs::write(&kept, &whole).unwrap();
        let path = kept.to_string_lossy().into_owned();
        let why = kept_bytes(&uploads, &path, 4 << 20).unwrap_err();
        assert!(why.contains("in pieces, with `offset` and `length`"), "{why}");
        let most = pill_proto::visual::ATTACHMENT_PIECE_MOST;
        let mut read = Vec::new();
        let mut offset = 0u64;
        loop {
            let (bytes, size) = kept_piece(&uploads, &path, offset, most).unwrap();
            assert_eq!(size, whole.len() as u64);
            assert!(bytes.len() as u64 <= most);
            offset += bytes.len() as u64;
            read.extend_from_slice(&bytes);
            if offset >= size {
                break;
            }
        }
        assert_eq!(read, whole, "the pieces in order are the file");
        let (bytes, _) = kept_piece(&uploads, &path, 5, 3).unwrap();
        assert_eq!(bytes, &whole[5..8]);
        let (bytes, size) = kept_piece(&uploads, &path, whole.len() as u64, 10).unwrap();
        assert!(bytes.is_empty() && size == whole.len() as u64);
        assert!(kept_piece(&uploads, &path, whole.len() as u64 + 1, 10).unwrap_err().contains("past the file's end"));
        // Its arguments: both optional, absent when not given.
        let args: pill_proto::visual::AttachmentFileArgs = serde_json::from_value(serde_json::json!({ "attachment": "att_01ARZ3NDEKTSV4RRFFQ69G5FB1", "offset": 4194304, "length": 99999999 })).unwrap();
        assert_eq!((args.offset, args.length), (Some(4 << 20), Some(99_999_999)));
        let args: pill_proto::visual::AttachmentFileArgs = serde_json::from_value(serde_json::json!({ "attachment": "att_01ARZ3NDEKTSV4RRFFQ69G5FB1" })).unwrap();
        assert_eq!((args.offset, args.length), (None, None));
        let _ = std::fs::remove_dir_all(&root);
    }

    fn decode(png: &[u8]) -> tiny_skia::Pixmap {
        tiny_skia::Pixmap::decode_png(png).expect("a PNG")
    }

    /// A picture of `width` by `height`, its left half one colour and its
    /// right half another, half seen through; each pixel a step off, as a
    /// photograph's are, so it does not pack down to nothing.
    fn halves(width: u32, height: u32) -> Vec<u8> {
        let mut pixmap = tiny_skia::Pixmap::new(width, height).unwrap();
        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(200, 40, 40, 255);
        pixmap.fill_rect(tiny_skia::Rect::from_xywh(0.0, 0.0, width as f32 / 2.0, height as f32).unwrap(), &paint, tiny_skia::Transform::identity(), None);
        paint.set_color_rgba8(40, 40, 200, 128);
        pixmap.fill_rect(tiny_skia::Rect::from_xywh(width as f32 / 2.0, 0.0, width as f32 / 2.0, height as f32).unwrap(), &paint, tiny_skia::Transform::identity(), None);
        let mut seed = 0x2545_f491_u32;
        for px in pixmap.data_mut().as_chunks_mut::<4>().0 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let step = ((seed >> 16) & 1) as u8;
            // Premultiplied: a colour never above its alpha.
            for value in &mut px[..3] {
                *value = value.saturating_sub(step);
            }
        }
        pixmap.encode_png().unwrap()
    }

    #[test]
    fn a_large_png_is_made_small_and_keeps_its_shape_and_colours() {
        let big = halves(1200, 800);
        let (png, width, height) = thumbnail(&big, 96, CONTAIN).expect("made small");
        assert_eq!((width, height), (96, 64));
        assert!(png.len() < big.len());
        let small = decode(&png);
        assert_eq!((small.width(), small.height()), (96, 64));
        let left = small.pixel(10, 30).unwrap().demultiply();
        assert!(left.alpha() == 255 && left.red().abs_diff(200) <= 2 && left.green().abs_diff(40) <= 2 && left.blue().abs_diff(40) <= 2, "{left:?}");
        let right = small.pixel(80, 30).unwrap().demultiply();
        assert!(right.alpha().abs_diff(128) <= 1 && right.blue().abs_diff(200) <= 4 && right.red().abs_diff(40) <= 4, "{right:?}");
        // Tall: its height is the long side.
        let (_, width, height) = thumbnail(&halves(300, 3000), 64, CONTAIN).unwrap();
        assert_eq!((width, height), (6, 64));
        // A sliver keeps at least one pixel across.
        let (_, width, height) = thumbnail(&halves(4000, 2), 64, CONTAIN).unwrap();
        assert_eq!((width, height), (64, 1));
    }

    #[test]
    fn a_picture_already_small_too_large_or_not_a_png_is_shown_as_kept() {
        assert!(thumbnail(&halves(96, 40), 96, CONTAIN).is_none(), "no larger than asked");
        assert!(thumbnail(&halves(64, 64), 96, CONTAIN).is_none());
        assert!(thumbnail(b"\xff\xd8\xff\xe0 a jpeg", 96, CONTAIN).is_none());
        assert!(thumbnail(b"", 96, CONTAIN).is_none());
        assert!(thumbnail(b"\x89PNG\r\n\x1a\n", 96, CONTAIN).is_none(), "a header cut short");
        // A header saying more pixels than are ever decoded: never read on.
        let mut huge = halves(200, 200);
        huge[16..20].copy_from_slice(&20_000u32.to_be_bytes());
        huge[20..24].copy_from_slice(&20_000u32.to_be_bytes());
        assert!(thumbnail(&huge, 96, CONTAIN).is_none());
        // One that says it is large but does not decode.
        let mut broken = halves(400, 400);
        broken.truncate(60);
        assert!(thumbnail(&broken, 96, CONTAIN).is_none());
    }

    /// Rows of one colour each, as a page's capture: `bands[i]` from row
    /// `i * height / bands.len()`; each pixel a step off, so it does not pack
    /// down to nothing.
    fn stripes(width: u32, height: u32, bands: &[[u8; 3]]) -> Vec<u8> {
        let mut pixmap = tiny_skia::Pixmap::new(width, height).unwrap();
        let mut seed = 0x9e37_79b9_u32;
        for (y, row) in pixmap.data_mut().chunks_exact_mut(width as usize * 4).enumerate() {
            let [r, g, b] = bands[y * bands.len() / height as usize];
            for px in row.as_chunks_mut::<4>().0 {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let step = ((seed >> 16) & 1) as u8;
                px.copy_from_slice(&[r.saturating_sub(step), g.saturating_sub(step), b.saturating_sub(step), 255]);
            }
        }
        pixmap.encode_png().unwrap()
    }

    #[test]
    fn a_cover_thumbnail_is_a_sharp_square_cut_from_the_middle() {
        const RED: [u8; 3] = [220, 30, 30];
        const GREEN: [u8; 3] = [30, 200, 30];
        const BLUE: [u8; 3] = [30, 30, 220];
        // A tall page's capture: its width made 96, its middle square kept.
        // Contained, the same is a sliver 23 across, upscaled in a square chip.
        let tall = stripes(1440, 6000, &[RED, GREEN, GREEN, GREEN, GREEN, BLUE]);
        let (png, width, height) = thumbnail(&tall, 96, COVER).expect("made small");
        assert_eq!((width, height), (96, 96));
        assert!(png.len() < tall.len());
        let small = decode(&png);
        assert_eq!((small.width(), small.height()), (96, 96));
        // Rows 2280..3720 of 6000: all green, never the red top or blue foot.
        for (x, y) in [(0, 0), (95, 0), (48, 48), (0, 95), (95, 95)] {
            let px = small.pixel(x, y).unwrap();
            assert!(px.green().abs_diff(200) <= 2 && px.red().abs_diff(30) <= 2 && px.blue().abs_diff(30) <= 2, "({x}, {y}) {px:?}");
        }
        assert_eq!(thumbnail(&tall, 96, CONTAIN).map(|(_, w, h)| (w, h)), Some((23, 96)), "contain keeps it whole");
        // Wide: the middle columns, its height made 96.
        let (png, width, height) = thumbnail(&halves(4000, 600), 96, COVER).unwrap();
        assert_eq!((width, height), (96, 96));
        // Columns 1700..2300: half each side of the middle.
        let small = decode(&png);
        let left = small.pixel(10, 48).unwrap().demultiply();
        assert!(left.alpha() == 255 && left.red().abs_diff(200) <= 2, "{left:?}");
        let right = small.pixel(85, 48).unwrap().demultiply();
        assert!(right.alpha().abs_diff(128) <= 1 && right.blue().abs_diff(200) <= 4, "{right:?}");
        // A square: as contain makes it.
        let square = halves(500, 500);
        assert_eq!(thumbnail(&square, 96, COVER).map(|(_, w, h)| (w, h)), Some((96, 96)));
        assert_eq!(thumbnail(&square, 96, COVER).map(|(png, ..)| png), thumbnail(&square, 96, CONTAIN).map(|(png, ..)| png));
        // A short side already no larger: only cut, never made larger.
        let (png, width, height) = thumbnail(&stripes(40, 3000, &[RED, GREEN, BLUE]), 96, COVER).unwrap();
        assert_eq!((width, height), (40, 40));
        let px = decode(&png).pixel(20, 20).unwrap();
        assert!(px.green().abs_diff(200) <= 2, "{px:?}");
        // One no larger either way, too large, or not a PNG: as it is kept.
        assert!(thumbnail(&halves(96, 40), 96, COVER).is_none());
        assert!(thumbnail(&halves(64, 64), 96, COVER).is_none());
        assert!(thumbnail(b"\xff\xd8\xff\xe0 a jpeg", 96, COVER).is_none());
        let mut huge = halves(200, 200);
        huge[16..20].copy_from_slice(&20_000u32.to_be_bytes());
        huge[20..24].copy_from_slice(&20_000u32.to_be_bytes());
        assert!(thumbnail(&huge, 96, COVER).is_none());
    }

    const CONTAIN: pill_proto::visual::PictureFit = pill_proto::visual::PictureFit::Contain;
    const COVER: pill_proto::visual::PictureFit = pill_proto::visual::PictureFit::Cover;

    /// How many distinct colours a picture has: a blank one has one.
    fn colours(pixmap: &tiny_skia::Pixmap) -> usize {
        let mut seen = std::collections::HashSet::new();
        for px in pixmap.pixels() {
            seen.insert((px.red(), px.green(), px.blue()));
            if seen.len() > 64 {
                break;
            }
        }
        seen.len()
    }

    fn base(kind: RenderKind) -> RenderImageArgs {
        RenderImageArgs { kind, title: Some("Which plan fits the team".into()), subtitle: Some("Prices as of this week".into()), footer: Some("Source: the vendors' pages".into()), ..RenderImageArgs::default() }
    }

    fn table_args() -> RenderImageArgs {
        RenderImageArgs {
            columns: vec![RenderColumn { label: "Plan".into(), align: None }, RenderColumn { label: "Seats".into(), align: None }, RenderColumn { label: "Notes".into(), align: Some(RenderAlign::Left) }],
            rows: vec![
                vec!["Starter".into(), "5".into(), "Good for a trial".into()],
                vec!["Team".into(), "25".into(), "Shared boards, single sign-on, audit history kept for a year, and priority support by email within a day".into()],
                vec!["Enterprise".into(), "1,000".into(), String::new()],
            ],
            highlight_rows: vec![1],
            ..base(RenderKind::Table)
        }
    }

    fn cards_args() -> RenderImageArgs {
        let card = |heading: &str, recommended: bool| RenderCard {
            heading: heading.into(),
            badge: (!recommended).then(|| "Cheapest".to_owned()),
            recommended,
            fields: vec![RenderField { label: "Price".into(), value: "$12 a month".into() }, RenderField { label: "Setup".into(), value: "An afternoon".into() }],
            bullets: vec!["Works with the calendar we already use".into(), "No contract".into()],
        };
        RenderImageArgs { cards: vec![card("Keep the current tool", false), card("Move to the new one", true), card("Build our own", false)], ..base(RenderKind::Cards) }
    }

    fn brief_args() -> RenderImageArgs {
        RenderImageArgs {
            metrics: vec![
                RenderMetric { label: "Revenue".into(), value: "$48.2k".into(), delta: Some("+12%".into()) },
                RenderMetric { label: "Churn".into(), value: "2.1%".into(), delta: Some("-0.4 pts".into()) },
                RenderMetric { label: "Tickets".into(), value: "312".into(), delta: None },
            ],
            sections: vec![
                RenderSection { heading: "Monday".into(), fields: vec![RenderField { label: "Flight".into(), value: "EK 202, 08:30 from DXB".into() }], bullets: vec!["Check in online the night before".into()] },
                RenderSection { heading: "Tuesday".into(), fields: Vec::new(), bullets: vec!["Meetings all day".into(), "Dinner at 8".into()] },
            ],
            ..base(RenderKind::Brief)
        }
    }

    fn chart_args(chart_type: ChartType) -> RenderImageArgs {
        RenderImageArgs {
            chart_type: Some(chart_type),
            labels: vec!["Jan".into(), "Feb".into(), "Mar".into(), "Apr".into()],
            series: vec![ChartSeries { name: Some("This year".into()), values: vec![12.0, 30.5, 22.0, 41.0] }, ChartSeries { name: Some("Last year".into()), values: vec![10.0, 18.0, -4.0, 25.0] }],
            unit: Some("%".into()),
            ..base(RenderKind::Chart)
        }
    }

    /// Each kind, in each theme: a real PNG, of the width asked, with
    /// something drawn on it.
    #[test]
    fn every_kind_draws_a_picture_in_either_theme() {
        let mut all = vec![("table", table_args()), ("cards", cards_args()), ("brief", brief_args())];
        for chart_type in [ChartType::Bar, ChartType::Hbar, ChartType::Line, ChartType::Progress] {
            all.push(("chart", chart_args(chart_type)));
        }
        for (what, args) in all {
            for theme in [RenderTheme::Light, RenderTheme::Dark] {
                let args = RenderImageArgs { theme: Some(theme), ..args.clone() };
                let drawn = draw(&args).unwrap_or_else(|why| panic!("{what} {theme:?}: {why}"));
                assert!(drawn.png.starts_with(b"\x89PNG\r\n\x1a\n"), "{what}");
                assert_eq!(drawn.width, WIDTH_DEFAULT, "{what}");
                assert!(drawn.height > 200 && drawn.height <= HEIGHT_MOST, "{what}: {}", drawn.height);
                let pixmap = decode(&drawn.png);
                assert_eq!((pixmap.width(), pixmap.height()), (drawn.width, drawn.height));
                assert!(colours(&pixmap) > 8, "{what} {theme:?} has something drawn on it");
                let corner = pixmap.pixel(0, 0).unwrap();
                let page = if theme == RenderTheme::Light { (0xFA, 0xF8, 0xF4) } else { (0x14, 0x14, 0x13) };
                assert_eq!((corner.red(), corner.green(), corner.blue()), page, "{what} {theme:?}: the page colour");
            }
        }
    }

    /// The same call draws the same bytes: no machine's fonts, no clock.
    #[test]
    fn a_picture_is_drawn_the_same_every_time() {
        let one = draw(&table_args()).unwrap();
        let two = draw(&table_args()).unwrap();
        assert_eq!(one.png, two.png);
    }

    /// The embedded fonts are loaded and used: text draws, and bold text
    /// draws heavier than regular.
    #[test]
    fn the_embedded_fonts_draw_text_and_bold_is_heavier() {
        let db = fonts();
        assert!(db.len() >= 2, "both faces are loaded");
        assert!(db.faces().all(|face| face.families.iter().any(|(name, _)| name.starts_with("Inter"))), "only the hub's own fonts");
        let ink = |bold: bool| {
            let mut block = Block::default();
            let ty = Type { size: 40.0, bold, lead: 1.3 };
            block.text(&["Hamburgefonstiv 0123".to_owned()], 10.0, 10.0, ty, "#000000", RenderAlign::Left);
            let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="80"><rect width="600" height="80" fill="#FFFFFF"/>{}</svg>"##, block.svg);
            let tree = usvg::Tree::from_str(&svg, &options()).unwrap();
            let mut pixmap = tiny_skia::Pixmap::new(600, 80).unwrap();
            resvg::render(&tree, tiny_skia::Transform::identity(), &mut pixmap.as_mut());
            pixmap.pixels().iter().map(|px| 255 - px.red() as u64).sum::<u64>()
        };
        let (regular, bold) = (ink(false), ink(true));
        assert!(regular > 50_000, "regular text draws: {regular}");
        assert!(bold > regular * 11 / 10, "bold {bold} is heavier than regular {regular}");
    }

    /// Long text wraps inside its column instead of running off it.
    #[test]
    fn long_text_wraps_to_the_room_there_is() {
        let m = Measure::new();
        let ty = Type { size: 25.0, bold: false, lead: 1.45 };
        let text = "Shared boards, single sign-on, audit history kept for a year, and priority support by email within a day";
        let lines = m.wrap(text, 300.0, ty);
        assert!(lines.len() >= 3, "{lines:?}");
        assert!(lines.iter().all(|line| m.width(line, ty) <= 300.0), "{lines:?}");
        assert_eq!(lines.join(" "), text, "nothing is lost");
        // A word wider than the line is broken, not left to overflow.
        let long = m.wrap(&"x".repeat(200), 120.0, ty);
        assert!(long.len() > 1 && long.iter().all(|line| m.width(line, ty) <= 120.0), "{long:?}");
        // The text's own breaks are kept; past the most lines, an ellipsis.
        assert_eq!(m.wrap("one\ntwo", 1000.0, ty), ["one", "two"]);
        let many = m.wrap(&"word ".repeat(2000), 200.0, ty);
        assert_eq!(many.len(), LINES_MOST);
        assert!(many.last().unwrap().ends_with('…'));
        // A table's long cell makes a taller picture, not a wider one.
        let short = draw(&RenderImageArgs { rows: vec![vec!["a".into(), "1".into(), "short".into()]], ..table_args() }).unwrap();
        let long = draw(&RenderImageArgs { rows: vec![vec!["a".into(), "1".into(), text.repeat(4)]], ..table_args() }).unwrap();
        assert_eq!(short.width, long.width);
        assert!(long.height > short.height + 100, "{} vs {}", long.height, short.height);
        // A width asked for is held between the least and the most.
        assert_eq!(draw(&RenderImageArgs { width: Some(100), ..table_args() }).unwrap().width, WIDTH_LEAST);
        assert_eq!(draw(&RenderImageArgs { width: Some(9_000), ..table_args() }).unwrap().width, WIDTH_MOST);
    }

    #[test]
    fn too_much_is_refused_before_anything_is_drawn() {
        let refused = |args: RenderImageArgs, says: &str| {
            let why = draw(&args).expect_err(says);
            assert!(why.contains(says), "{why}");
        };
        let row = vec!["a".to_owned(), "b".into(), "c".into()];
        refused(RenderImageArgs { rows: vec![row.clone(); ROWS_MOST + 1], ..table_args() }, "51 rows");
        refused(RenderImageArgs { columns: vec![RenderColumn::default(); COLUMNS_MOST + 1], ..table_args() }, "13 columns");
        refused(RenderImageArgs { rows: vec![vec!["a".into(); 4]], ..table_args() }, "4 cells");
        refused(RenderImageArgs { cards: vec![RenderCard { heading: "x".into(), ..RenderCard::default() }; CARDS_MOST + 1], ..cards_args() }, "9 cards");
        refused(RenderImageArgs { sections: vec![RenderSection { heading: "x".into(), ..RenderSection::default() }; SECTIONS_MOST + 1], ..brief_args() }, "13 sections");
        refused(RenderImageArgs { labels: vec!["x".into(); LABELS_MOST + 1], series: vec![ChartSeries { name: None, values: vec![1.0; LABELS_MOST + 1] }], ..chart_args(ChartType::Bar) }, "61 labels");
        refused(RenderImageArgs { series: vec![ChartSeries { name: None, values: vec![1.0] }], ..chart_args(ChartType::Bar) }, "one value per label");
        refused(RenderImageArgs { title: Some("t".repeat(TEXT_MOST + 1)), ..table_args() }, "over 2000");
        refused(RenderImageArgs { title: None, ..table_args() }, "needs a `title`");
        refused(RenderImageArgs { rows: Vec::new(), ..table_args() }, "needs `columns`");
        // Content too tall for one picture: refused, never cut off.
        let tall = (0..ROWS_MOST).map(|n| vec![format!("row {n}"), "1".into(), "a long note that wraps over a few lines in a narrow picture, again and again and again, and then some more so it wraps further still".repeat(2)]).collect();
        refused(RenderImageArgs { rows: tall, width: Some(WIDTH_LEAST), ..table_args() }, "split it into several pictures");
    }

    /// Text the font has no glyph for is refused, naming the characters,
    /// never drawn as empty boxes.
    #[test]
    fn characters_without_a_glyph_are_named_and_refused() {
        let args = RenderImageArgs { rows: vec![vec!["Done ✅".into(), "📈 up".into(), "東京".into()]], ..table_args() };
        let why = draw(&args).expect_err("refused");
        assert!(why.contains("✅ (U+2705)") && why.contains("📈 (U+1F4C8)") && why.contains("東 (U+6771)"), "{why}");
        assert!(why.contains("plain words or Latin text"), "{why}");
        let many: String = ('\u{4E00}'..'\u{4E10}').collect();
        let why = draw(&RenderImageArgs { title: Some(many), ..table_args() }).expect_err("refused");
        assert!(why.contains("and 8 more"), "{why}");
        // Latin with accents, Greek, Cyrillic, dashes and the euro are fine.
        draw(&RenderImageArgs { title: Some("Café — Ελλάδα, Москва: €12 – ok".into()), ..table_args() }).unwrap();
    }

    #[test]
    fn what_xml_cannot_hold_is_dropped() {
        assert_eq!(escape("a\u{1}b\u{FFFE}c\u{FFFF}d\te<f>&\"'"), "abcd\te&lt;f&gt;&amp;&quot;&apos;");
        assert_eq!(escape("a\u{80}b\u{85}c\u{9F}d\u{A0}e"), "abcd\u{A0}e", "C1 controls dropped, a no-break space kept");
        draw(&RenderImageArgs { title: Some("Odd \u{FFFF}\u{7} title".into()), ..table_args() }).unwrap();
    }

    /// Nothing outside the drawing is ever read, even past the checks: no
    /// image is resolved from a path or from data.
    #[test]
    fn the_parser_resolves_no_image_at_all() {
        let opts = options();
        assert!(opts.resources_dir.is_none());
        assert!((opts.image_href_resolver.resolve_string)("/etc/hosts", &opts).is_none());
        assert!((opts.image_href_resolver.resolve_data)("image/png", Arc::new(vec![0x89, b'P', b'N', b'G']), &opts).is_none());
    }

    #[test]
    fn figures_read_as_a_person_writes_them() {
        assert_eq!(figure(1234567.0, None), "1,234,567");
        assert_eq!(figure(-1500.0, Some("$")), "-$1,500");
        assert_eq!(figure(12.346, Some("%")), "12.35%");
        assert_eq!(figure(250.04, Some("ms")), "250 ms");
        assert_eq!(figure(0.5, None), "0.5");
        assert_eq!(ticks(0.0, 41.0), (0.0, 50.0, 10.0));
        assert_eq!(ticks(-4.0, 41.0).0, -10.0);
        let (low, high, step) = ticks(0.0, 0.0);
        assert!(low == 0.0 && high >= 1.0 && step > 0.0, "{low} {high} {step}");
        assert!(numeric("1,000") && numeric("$9") && numeric("-3.5%") && !numeric("Team") && !numeric(""));
        assert_eq!(file_name(Some("Q3 plan: who / what?")), "q3-plan-who-what.png");
        assert_eq!(file_name(None), "picture.png");
    }
}
