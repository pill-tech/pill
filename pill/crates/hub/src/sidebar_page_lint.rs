//! The publish-time linter of a Sidebar Page (`sidebar_page.upsert`): a
//! deterministic look at one pre-bundled `index.html` before the hub keeps
//! it. A page that breaks a rule is not published; the agent is told every
//! problem with its line, what was found, and how to fix it.
//!
//! The rules hold a page to Pill's own craft, and to what its sandbox
//! allows anyway (the iframe's CSP refuses inline handlers, `eval` and
//! every connection; the linter says so before the page ever runs):
//!
//! The rule ids are the canonical twenty-six ([`RULES`]), the same as the
//! app's own linter's: the core twelve, six on the page's structure, one on
//! the SDK, then Kit 2's six (the SDK's surface, its typed ports, and what
//! a person needs to use the page), and last the one on a View's settings.
//!
//! - `raw-color`: a hex color, `rgb()`/`hsl()` and kin, or a named CSS
//!   color (a `var(--x, …)` fallback and an SVG paint attribute, quoted or
//!   not, too), where the kit's tokens (`var(--u-…)`) or `currentColor`
//!   belong. Also a `var(--u-…)` no kit has (it draws nothing), a `--u-…` of
//!   the page's own, and one of kit 3's inks as a ground.
//! - `shadow`: `box-shadow`, `text-shadow`, `drop-shadow()`, a canvas
//!   shadow.
//! - `gradient`: any CSS, SVG (`<linearGradient>`, `<radialGradient>`) or
//!   canvas gradient.
//! - `radius`: a `border-radius` other than `var(--u-r)`, `var(--u-r-s)`,
//!   `var(--u-r-pill)`, `0`, `6px`, `8px`, `12px`, `16px`, `999px`,
//!   `9999px` or `50%`.
//! - `font`: `@font-face`, or a family that is not the kit's, in a
//!   `font-family` or a `font`, beside a `var()` or as its fallback too.
//! - `emoji`: an emoji anywhere in the page's markup, styles or script, as
//!   itself or escaped (`&#x2705;`, `\2705`, `\u2705`). A symbol drawn as
//!   text (`✓`, `★`) is none.
//! - `h1`: an `<h1>` (the host bar is the page's title).
//! - `position-fixed`: `position: fixed`.
//! - `viewport-height`: `100vh` (and `dvh`, `svh`, `lvh`).
//! - `inline-handler`: an `on…=` attribute, or a `javascript:` URL.
//! - `eval`: `eval(` or `new Function(`.
//! - `external-url`: an `http(s)://`, `ws(s)://` or `//` URL a page would
//!   load or call: in `src`, `href`, `srcset`, `imagesrcset`, `action`, CSS `url()` and
//!   `@import`, and `fetch`, XHR, `WebSocket`, `EventSource`, `import()`;
//!   a `<meta http-equiv="refresh">`; `location.reload`, `.assign`,
//!   `.replace` and `location.href =`.
//! - `empty`: no page at all. `size`: over 2 MiB.
//! - `script-src`: a `<script src>`, or SVG's `<script href>`.
//! - `stylesheet-link`: a `<link rel="stylesheet">`.
//! - `embed`: an `<iframe>`, `<frame>`, `<object>`, `<embed>` or kin.
//! - `icon`: a `<pill-icon>` whose name is not one of the kit's: the page
//!   icons, and under kit 3 the 54 more it draws inside a page.
//! - `clipboard-api`: `navigator.clipboard.writeText`, `.readText`,
//!   `.write` or `.read` in a script: the frame's origin is opaque, so the
//!   browser refuses them; `pill.clipboard.write(text)` copies.
//! - `kit-api`: a `pill.<member>` (or `pill.<namespace>.<method>`) the SDK
//!   does not have ([`KIT_API`], the frame's own `window.pill`).
//! - `undeclared-port`: `pill.contract.call` / `.subscribe` with a slot
//!   name, as a string literal, that is no slot's name at all, or (when the
//!   View declares its contracts) none of the slots it declares.
//! - `port-escape`: a script that reaches round the typed Data Contract
//!   port: `pill.call` of `view_contract.*`, `view_offer.*`,
//!   `integration(s).*`, `secrets.*` or `sidebar_page.contract_store_*`, or
//!   a frame escape (`parent.postMessage`, `top.postMessage`, `window.top`).
//! - `unlabelled-control`: an icon-only `<button>` or `<a href>` with no
//!   `aria-label`, `aria-labelledby` or `title`; an `<input>`, `<select>` or
//!   `<textarea>` with no name a person hears (no `aria-label`,
//!   `aria-labelledby`, `placeholder` or `title`, no `<label>` round it and
//!   none `for` its `id`).
//! - `status-dot`: a decorative status dot: a `status-dot`, `dot-indicator`
//!   or `state-dot` class, a `data-dot` attribute, or an empty (or
//!   `aria-hidden`) `<span>`, `<i>` or `<div>` drawn as a circle 12px or
//!   less across, inline or by a class of the page's own.
//! - `drag-only`: `draggable="true"` with no keyboard way to move (no
//!   `aria-keyshortcuts` on it, and no move or reorder control or
//!   `pill.menu` in the page), or a `dragstart` listener with no `keydown`
//!   one.
//! - `customize`: a `pill-customize` block that declares no settings Pill
//!   can draw: not in its own tag to the letter, after another script, a
//!   second one, or not as [`crate::sidebar_page_customize`] reads it. On
//!   either kit, and whether or not the hub offers settings, so a View made
//!   now has them when it does.
//!
//! Comments are not looked at. The scanner reads HTML, CSS and script as
//! text, never runs anything, and is linear in the page's size.
//!
//! A page is held to the kit its hub offers ([`check_with_slots`]'s `kit`):
//! where that is 2, kit 3's icons, helpers and tokens are refused as any
//! other name the kit lacks. Which kit a page needs is [`kit_needed`]'s.

use std::sync::LazyLock;

use regex::Regex;

/// One problem a page has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    /// The rule it breaks (`raw-color`, `shadow`, ...).
    pub rule: &'static str,
    /// Its line in the page, from 1.
    pub line: usize,
    /// What was found, cut short.
    pub found: String,
}

/// How to fix what breaks each rule, on a hub that offers `kit`: kit 2's
/// words name nothing kit 2 lacks.
pub fn fix_of(rule: &str, kit: u32) -> &'static str {
    match rule {
        "raw-color" if kit >= 3 => "use the kit's color tokens or `currentColor`: a page is warm monochrome and follows Dark and Light by itself. Surfaces `var(--u-ground)`, `var(--u-panel)`, `var(--u-step)`; lines `var(--u-rule)`; words `var(--u-text)`, `var(--u-text-2)`, `var(--u-text-3)`; an ink says a state, `var(--u-ok)`, `var(--u-warn)`, `var(--u-fault)`, `var(--u-info)`, `var(--u-merged)`, `var(--u-added)`, `var(--u-deleted)`; an ink is for words and icons, a ground takes its tint, `var(--u-tint-ok)`, `var(--u-tint-warn)`, `var(--u-tint-fault)`, `var(--u-tint-info)`, `var(--u-tint-merged)`, `var(--u-tint-added)`, `var(--u-tint-deleted)`. No other `--u-…` name is there, and a page sets none of its own",
        "raw-color" => "use the kit's color tokens or `currentColor`: a page is warm monochrome and follows Dark and Light by itself. Surfaces `var(--u-ground)`, `var(--u-panel)`, `var(--u-step)`; lines `var(--u-rule)`; words `var(--u-text)`, `var(--u-text-2)`; a state `var(--u-ok)`, `var(--u-fault)`. A `--u-…` name the kit lacks draws nothing, and a page sets none of its own",
        "shadow" => "no shadows: step surfaces with the kit's tone tokens (at most two steps)",
        "gradient" => "no gradients: surfaces are flat and tone-stepped",
        "radius" => "a radius is `var(--u-r)`, `var(--u-r-s)`, `var(--u-r-pill)`, or 0, 6px, 8px, 12px, 16px, 999px, 9999px or 50%",
        "font" => "fonts are the kit's (`var(--u-sans)`, `var(--u-mono)`): no @font-face and no other family",
        "emoji" => "no emoji: use `<pill-icon name=\"…\">` or words",
        "h1" => "no <h1>: the host bar shows the page's title; start at <h2>",
        "position-fixed" => "no `position: fixed`: put actions in `.u-actionbar`, which the host keeps above the keyboard and safe areas",
        "viewport-height" => "no `100vh`: the page is one scroll container the host sizes",
        "inline-handler" => "no inline `on…=` handlers or `javascript:` URLs: add listeners in your page's <script>",
        "eval" => "no `eval`, `new Function` or string timers (`setTimeout(\"…\")`): the page's CSP refuses them",
        "external-url" => "no external URLs, refreshes or `location` moves: inline assets as `data:` URIs, read data through `pill.call`, `pill.data` or `pill.actions`, and open Pill with `pill.open`. An `open(…)` that is not Pill's reads as the browser's: if the page has an `open` or a `pill` of its own, give it another name",
        "empty" => "send the whole page: one pre-bundled `index.html`",
        "size" => "a page's bundle holds at most 2 MiB: inline less, or read data through a dataset",
        "script-src" => "no `<script src>` or SVG `<script href>`: inline every script in the page",
        "stylesheet-link" => "no `<link rel=\"stylesheet\">`: the kit is loaded for you; put the page's own styles in a `<style>`",
        "embed" => "no `<iframe>`, `<frame>`, `<object>`, `<embed>`, `<fencedframe>` or `<base>`: a page is one document",
        "icon" if kit >= 3 => "a `<pill-icon>` names one of the kit's icons (`icons` and `kit_icons` in `sidebar_page_guide`)",
        "icon" => "a `<pill-icon>` names one of the page icons (`sidebar_page_guide`)",
        "clipboard-api" => "no `navigator.clipboard`: the View's frame has an opaque origin, so the browser refuses `writeText` and `readText`; copy with `pill.clipboard.write(text)`",
        "kit-api" => "call only what `window.pill` has (`sidebar_page_guide` declares it): there is no `pill.fetch`, `pill.http`, `pill.shell` or `pill.window`, and a Data Contract is `pill.contract.call(slot, op, input?)` or `pill.contract.subscribe(slot, cb)`; a variable of the page's own named `pill` reads as the SDK too: name it something else",
        "undeclared-port" => "name a slot the View declares in `contracts`, as written there: lowercase letters, digits and `_`, starting with a letter, at most 32 characters",
        "port-escape" => "read and write through the View's own ports (`pill.contract`, `pill.data`, `pill.store`, `pill.actions`): never `pill.call` of `view_contract.*`, `view_offer.*`, `integration(s).*`, `secrets.*` or `sidebar_page.contract_store_*` (nor their tool names, `view_contract_*` and the rest), and never `parent`/`top` or `postMessage` out of the frame",
        "unlabelled-control" => "name every control: an icon-only button or link takes `aria-label` (or `title`), and an input, select or textarea takes `aria-label`, a `placeholder`, or a `<label>` round it or `for` its `id`",
        "status-dot" if kit >= 3 => "no status dots: say the state with a `<pill-icon data-tone>` and its label, or in words with `.u-chip`",
        "status-dot" => "no status dots: say the state in words with `.u-chip` (and `data-tone`), so it reads without colour",
        "customize" => "a View's settings are one `<script type=\"application/json\" id=\"pill-customize\">`, to the letter, before the page's first script, with no `<` in it: `{\"v\":1,\"live\":true,\"controls\":[{\"id\":\"start\",\"at\":\"show\",\"type\":\"choice\",\"label\":\"Opens on\",\"options\":[[\"all\",\"All\"]],\"default\":\"all\"}]}`. At most 12 controls and 16 KiB; `id` and each earlier id in `was` once; `at` show, layout or badge; `type` choice, set, toggle, number or text; `label` of at most 40 characters; a choice or a set has `options` (24 at most) or `from` ({slot, field} or {dataset, field}); a set may have `order`, a number `min`, `max` and `unit`; every control has a `default` it takes. `live` is the block's, for a page that listens for `pill:customize`",
        "drag-only" => "dragging needs a keyboard way too: give the draggable `aria-keyshortcuts` and handle `keydown`, or add a Move control (`data-move`, an `aria-label` that says move or reorder, or `pill.menu`); `pill.ui.kanban` does both",
        _ => "see `sidebar_page_guide`",
    }
}

/// The canonical rule ids, shared with the app's own linter (S3,
/// `client/app/src/sidebar-pages/lint.ts` `RULE_IDS`, in the same order):
/// the core twelve, the six on the page's structure, `clipboard-api`, Kit
/// 2's six, then `customize`.
pub const RULES: &[&str] = &[
    "raw-color",
    "shadow",
    "gradient",
    "radius",
    "font",
    "emoji",
    "h1",
    "position-fixed",
    "viewport-height",
    "inline-handler",
    "eval",
    "external-url",
    "empty",
    "size",
    "script-src",
    "stylesheet-link",
    "embed",
    "icon",
    "clipboard-api",
    "kit-api",
    "undeclared-port",
    "port-escape",
    "unlabelled-control",
    "status-dot",
    "drag-only",
    "customize",
];

/// `window.pill` as the frame makes it (`client/app/src/sidebar-pages/frame.ts`,
/// the guide's `declare const pill`): each member, and a namespace's own
/// members (none: a method or a value). The app's `KIT_API` is the same,
/// in the same order (`test/sidebar-views-sdk-parity.test.mjs`). The
/// newest kit's: [`KIT3_HELPERS`] are not kit 2's.
pub const KIT_API: &[(&str, &[&str])] = &[
    ("kit", &[]),
    ("ready", &[]),
    ("dirty", &[]),
    ("saved", &[]),
    ("call", &[]),
    ("data", &["list", "subscribe"]),
    ("files", &["list", "read", "pick"]),
    ("actions", &["cached", "run", "subscribe"]),
    ("store", &["get", "set", "delete", "subscribe"]),
    ("auth", &["status", "connect", "disconnect", "subscribe"]),
    ("contract", &["call", "subscribe"]),
    ("export", &["csv"]),
    ("clipboard", &["write"]),
    ("route", &["get", "set", "subscribe"]),
    ("open", &[]),
    ("menu", &[]),
    ("confirm", &[]),
    ("select", &[]),
    ("toast", &[]),
    ("badge", &["set", "clear"]),
    ("discuss", &[]),
    ("charts", &["bar", "stackedBar", "line", "sparkline", "render", "readout", "format", "MAX_SERIES"]),
    ("ui", &["num", "windowOf", "shownColumns", "virtualTable", "kanban", "filterBar", "dataGrid", "splitPane", "diffViewer", "timeline", "groupedList", "tabs", "splitButton", "checksLedger", "agentActivity", "patchViewer", "ago"]),
    ("icons", &[]),
];

/// What kit 3 adds to `pill.ui`, last in [`KIT_API`]'s `ui`.
pub const KIT3_HELPERS: &[&str] = &["groupedList", "tabs", "splitButton", "checksLedger", "agentActivity", "patchViewer", "ago"];

/// Every token a page may use under kit 2 (the app's `TOKEN_NAMES`), without
/// its `--u-`.
pub const KIT_TOKENS: &[&str] = &[
    "ground", "panel", "step", "rule", "text", "text-2", "fault", "ok", "focus", "select", "safe-b", "kb", "gutter", "row", "tap", "fs", "fs-input", "sans",
    "mono", "r", "r-s", "r-pill",
];

/// The tokens kit 3 adds, without their `--u-`.
pub const KIT3_TOKENS: &[&str] = &[
    "warn", "info", "merged", "added", "deleted", "text-3", "tint-ok", "tint-warn", "tint-fault", "tint-info", "tint-merged", "tint-added", "tint-deleted",
];

/// Kit 3's inks that have a tint for a ground: never a ground themselves.
/// `fault` and `ok` are not here: stock Views paint small marks with them.
const KIT3_INKS: &[&str] = &["warn", "info", "merged", "added", "deleted"];

/// The classes kit 3's stylesheet adds. None is in a View from before it.
pub const KIT3_CLASSES: &[&str] = &[
    "u-acts", "u-add", "u-agent", "u-agent-a", "u-agent-c", "u-agent-h", "u-agent-k", "u-agent-n", "u-agent-s", "u-ago", "u-avatar", "u-bar",
    "u-bar-back", "u-bar-q", "u-bar-t", "u-del", "u-diffstat", "u-dim", "u-file", "u-file-b", "u-file-h", "u-file-p", "u-group-b", "u-group-h",
    "u-group-n", "u-group-t", "u-hunk", "u-ib", "u-isec", "u-isec-h", "u-isec-t", "u-ledger", "u-ln", "u-lrow", "u-lrow-d", "u-lrow-s", "u-pair",
    "u-pane", "u-pane-body", "u-patch", "u-prose", "u-sep", "u-split-btn", "u-tabs", "u-tally", "u-tone", "u-wb", "u-wrow", "u-wrow-e", "u-wrow-m",
    "u-wrow-t",
];

/// What `pill.call` must never be handed from a View: the host's own
/// contract, offer, integration and secret calls, round the typed port.
/// Each by its own name (`view_contract.read`) and by the name a tool gives
/// it (`view_contract_read`), as the bridge resolves either.
const PORT_ESCAPES: &[&str] = &[
    "view_contract.",
    "view_offer.",
    "integration.",
    "integrations.",
    "secrets.",
    "sidebar_page.contract_store_",
    "view_contract_",
    "view_offer_",
    "integration_",
    "integrations_",
    "secrets_",
    "sidebar_page_contract_store_",
];

/// The most problems told for one rule, and in all.
const PER_RULE_MOST: usize = 5;
const TOLD_MOST: usize = 30;

/// What a page was found to have: the problems kept to tell (at most
/// [`PER_RULE_MOST`] of each rule, in order of where they are) and how many
/// there were in all.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Linted {
    pub issues: Vec<Issue>,
    pub total: usize,
}

/// Every problem a page has that is kept to tell, in order of where it is.
pub fn lint(html: &str) -> Vec<Issue> {
    check(html).issues
}

/// The linter with no slots declared, under the newest kit: a slot name is
/// held to a slot's syntax alone.
pub fn check(html: &str) -> Linted {
    check_with_slots(html, None, pill_proto::SIDEBAR_PAGE_KIT_VERSION)
}

/// The linter, in one pass over the page: every region read once, each
/// problem counted, at most [`PER_RULE_MOST`] of a rule kept, and lines
/// worked out only for those, by a binary search of the page's line starts.
/// `declared_slots`: the View's contract slots, when it declares any; a
/// `pill.contract` call names one of them. `kit`: the newest kit the page
/// may use, its hub's.
pub fn check_with_slots(html: &str, declared_slots: Option<&[&str]>, kit: u32) -> Linted {
    let mut found = Found { kit, ..Found::default() };
    let mut kit2 = Kit2::default();
    if html.trim().is_empty() {
        found.at("empty", 0, "");
    } else if html.len() > pill_proto::SIDEBAR_PAGE_BUNDLE_MOST {
        found.at("size", 0, &format!("{} bytes", html.len()));
    } else {
        let regions = regions(html);
        if !regions.iter().any(|region| has_content(region, html)) {
            found.at("empty", 0, &html.trim().chars().take(120).collect::<String>());
        }
        // Scripts share one global scope: a `pill` of the page's own in any
        // of them may be what another calls.
        let own = regions.iter().any(|region| region.kind == Kind::Script && own_pill(&html[region.start..region.end], region.module));
        for region in regions {
            let text = &html[region.start..region.end];
            match region.kind {
                Kind::Comment | Kind::Raw => {}
                Kind::Markup => {
                    markup(&mut found, text, region.start);
                    kit2.markup(&mut found, text, region.start);
                }
                Kind::Style => {
                    emoji(&mut found, text, region.start, Escapes::Css);
                    css(&mut found, text, region.start, false);
                    kit2.style(text);
                }
                Kind::Script => {
                    emoji(&mut found, text, region.start, Escapes::Js { module: region.module });
                    script(&mut found, text, region.start, own, region.module);
                    kit2.script(&mut found, text, region.start, declared_slots, region.module);
                }
                Kind::Text => {
                    emoji(&mut found, text, region.start, Escapes::Html);
                    kit2.text(&mut found, text);
                }
            }
        }
        kit2.finish(&mut found);
        customize(&mut found, html);
    }
    let starts: Vec<usize> = std::iter::once(0).chain(html.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(at, _)| at + 1)).collect();
    let mut issues: Vec<Issue> = found
        .kept
        .into_iter()
        .map(|(rule, offset, found)| Issue { rule, line: starts.partition_point(|start| *start <= offset.min(html.len())), found })
        .collect();
    issues.sort_by_key(|issue| issue.line);
    Linted { issues, total: found.total }
}

/// The problems as the agent is told them on a hub that offers `kit`, or
/// none.
pub fn report(linted: &Linted, kit: u32) -> Option<String> {
    if linted.total == 0 {
        return None;
    }
    // How to fix a rule's problems is said once, at the first of them.
    let mut fixes = std::collections::HashSet::new();
    let told: Vec<String> = linted
        .issues
        .iter()
        .take(TOLD_MOST)
        .map(|issue| {
            // A page empty or too large is wrong as a whole, not at a line.
            let whole = matches!(issue.rule, "empty" | "size");
            let at = if issue.line > 0 && !whole { format!("line {}", issue.line) } else { "the page".to_owned() };
            let found = if issue.found.is_empty() { String::new() } else { format!(" `{}`", issue.found) };
            let fix = if fixes.insert(issue.rule) { format!(": {}", fix_of(issue.rule, kit)) } else { String::new() };
            format!("- {at} [{}]{found}{fix}", issue.rule)
        })
        .collect();
    let more = linted.total.saturating_sub(told.len());
    let mut text = format!(
        "the page was not published: {} lint problem{} (fix each and publish again; a rule's fix is said once; `sidebar_page_guide` has every rule)\n{}",
        linted.total,
        if linted.total == 1 { "" } else { "s" },
        told.join("\n")
    );
    if more > 0 {
        text.push_str(&format!("\n- and {more} more like these"));
    }
    Some(text)
}

/// What the scan found so far: every problem counted, the first few of
/// each rule kept with where they are.
#[derive(Default)]
struct Found {
    kept: Vec<(&'static str, usize, String)>,
    per_rule: std::collections::HashMap<&'static str, usize>,
    total: usize,
    /// The newest kit the page may use.
    kit: u32,
}

impl Found {
    /// A problem at a byte offset of the page: counted, and kept only while
    /// its rule has room.
    fn at(&mut self, rule: &'static str, offset: usize, found: &str) {
        self.total += 1;
        let n = self.per_rule.entry(rule).or_default();
        *n += 1;
        if *n > PER_RULE_MOST {
            return;
        }
        let found = found.split_whitespace().collect::<Vec<_>>().join(" ");
        let found = match found.char_indices().nth(60) {
            Some((cut, _)) => format!("{}…", &found[..cut]),
            None => found,
        };
        self.kept.push((rule, offset, found));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Markup,
    Comment,
    Style,
    Script,
    /// What a `<title>` or a `<textarea>` holds: words, whatever they look
    /// like.
    Text,
    /// What any other element whose body is no markup holds (`<xmp>`,
    /// `<noscript>`): passed over.
    Raw,
}

pub(crate) struct Region {
    pub(crate) kind: Kind,
    pub(crate) start: usize,
    pub(crate) end: usize,
    /// Of a script, whether it runs as a module, which has no HTML-like
    /// comments: `a<!--b` compares there.
    module: bool,
}

/// Where `needle` (ASCII, lowercase) is in `hay` from `from`, any case.
fn find_ci(hay: &str, needle: &str, from: usize) -> Option<usize> {
    let hay = hay.as_bytes();
    let needle = needle.as_bytes();
    if needle.is_empty() || from >= hay.len() || hay.len() < needle.len() {
        return None;
    }
    (from..=hay.len().saturating_sub(needle.len())).find(|&i| hay[i..i + needle.len()].iter().zip(needle).all(|(h, n)| h.to_ascii_lowercase() == *n))
}

/// Where a comment whose body starts at `from` (just past `<!--`) ends, as
/// HTML ends it: an abrupt `<!-->` or `<!--->`, else the first `-->` or
/// `--!>`, else the end of the page.
pub(crate) fn comment_end(html: &str, from: usize) -> usize {
    let rest = &html[from..];
    if rest.starts_with('>') {
        return from + 1;
    }
    if rest.starts_with("->") {
        return from + 2;
    }
    // Each `--` looked at once, and none past the one that ends it: a page of
    // many comments is read in one pass.
    let mut at = from;
    while let Some(found) = html[at..].find("--") {
        let dashes = at + found;
        let after = &html[dashes + 2..];
        if after.starts_with('>') {
            return dashes + 3;
        }
        if after.starts_with("!>") {
            return dashes + 4;
        }
        at = dashes + 1;
    }
    html.len()
}

/// Where the end tag of an element whose body is no markup (`</script`,
/// `</style`, `</title`, `</textarea`) is from
/// `from`, as HTML finds it: the name whole, then whitespace, `/` or `>`
/// (`</scriptx>` ends nothing).
pub(crate) fn end_tag(html: &str, close: &str, from: usize) -> Option<usize> {
    let bytes = html.as_bytes();
    let mut at = from;
    while let Some(found) = find_ci(html, close, at) {
        match bytes.get(found + close.len()) {
            None => return Some(found),
            Some(b) if b.is_ascii_whitespace() || *b == b'/' || *b == b'>' => return Some(found),
            Some(_) => at = found + 1,
        }
    }
    None
}

/// Where the name of a tag that starts at `at` (`<`) ends, as HTML ends it:
/// at whitespace, `/` or `>`.
pub(crate) fn tag_name_end(bytes: &[u8], at: usize) -> usize {
    bytes[at + 1..].iter().position(|b| b.is_ascii_whitespace() || matches!(b, b'/' | b'>')).map_or(bytes.len(), |end| at + 1 + end)
}

/// The end of a start tag at `at` (`<`), as HTML ends it: just past the
/// first `>` that is in no attribute's quoted value. A quote opens a value
/// only right after `=`, so a stray one (`<p it's>`) hides nothing of the
/// page after it; a value left open runs to the page's end. The app's
/// `tagEnd` ends it alike, and the smoke check stamps scripts by it.
pub(crate) fn tag_end(html: &str, at: usize) -> usize {
    let bytes = html.as_bytes();
    let space = |i: usize| bytes.get(i).is_some_and(u8::is_ascii_whitespace);
    let mut i = tag_name_end(bytes, at);
    while i < bytes.len() {
        if bytes[i] == b'>' {
            return i + 1;
        }
        if space(i) || bytes[i] == b'/' {
            i += 1;
            continue;
        }
        // An attribute's name, whose first character may be anything.
        i += 1;
        while i < bytes.len() && !space(i) && !matches!(bytes[i], b'/' | b'>' | b'=') {
            i += 1;
        }
        let mut j = i;
        while space(j) {
            j += 1;
        }
        if bytes.get(j) != Some(&b'=') {
            continue;
        }
        j += 1;
        while space(j) {
            j += 1;
        }
        i = match bytes.get(j).copied() {
            Some(quote @ (b'"' | b'\'')) => match bytes[j + 1..].iter().position(|b| *b == quote) {
                Some(close) => j + 1 + close + 1,
                None => return bytes.len(),
            },
            _ => {
                while j < bytes.len() && !space(j) && bytes[j] != b'>' {
                    j += 1;
                }
                j
            }
        };
    }
    bytes.len()
}

/// Whether the script whose start tag is `tag` runs as a module, its `type`
/// read as HTML reads it. The app's `isModule`.
fn is_module(tag: &str) -> bool {
    let tag = tag.strip_suffix('>').unwrap_or(tag);
    let kind = attributes(&tag[tag_name_end(tag.as_bytes(), 0)..], 0).into_iter().find(|(name, ..)| name.eq_ignore_ascii_case("type")).and_then(|(_, value, _)| value);
    kind.is_some_and(|kind| html_unescape(kind).trim_matches(|c: char| c.is_ascii_whitespace()).eq_ignore_ascii_case("module"))
}

/// The elements whose body is no markup, each by its end tag and what its
/// body is. The app's `RAW_BODY` and `TEXT_BODY`, and what the smoke check's
/// stamp passes over.
const BODIES: [(&str, Kind); 10] = [
    ("</script", Kind::Script),
    ("</style", Kind::Style),
    ("</title", Kind::Text),
    ("</textarea", Kind::Text),
    ("</xmp", Kind::Raw),
    ("</iframe", Kind::Raw),
    ("</noembed", Kind::Raw),
    ("</noframes", Kind::Raw),
    ("</noscript", Kind::Raw),
    ("</plaintext", Kind::Raw),
];

/// The page split into markup, comments, the inside of its `<style>` and
/// `<script>` elements, that of its `<title>`s and `<textarea>`s, and that of
/// the other elements whose body is no markup (`<xmp>`, `<noscript>`). A tag
/// is passed over whole: a `<script>` in an attribute's value opens nothing.
pub(crate) fn regions(html: &str) -> Vec<Region> {
    let mut out = Vec::new();
    let bytes = html.as_bytes();
    let mut markup_from = 0;
    let mut i = 0;
    let push = |out: &mut Vec<Region>, kind, start, end, module| {
        if end > start {
            out.push(Region { kind, start, end, module });
        }
    };
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        if html[i..].starts_with("<!--") {
            push(&mut out, Kind::Markup, markup_from, i, false);
            let end = comment_end(html, i + 4);
            push(&mut out, Kind::Comment, i, end, false);
            markup_from = end;
            i = end;
            continue;
        }
        if !bytes.get(i + 1).is_some_and(u8::is_ascii_alphabetic) {
            i += 1;
            continue;
        }
        // By its whole name: a `<script-box>` is no script.
        let name = &bytes[i + 1..tag_name_end(bytes, i)];
        let open_end = tag_end(html, i);
        let element = BODIES
            .iter()
            .copied()
            .find(|(close, _)| name.eq_ignore_ascii_case(&close.as_bytes()[2..]))
            // An SVG's `<title/>` holds nothing, and what follows is markup.
            .filter(|(_, kind)| *kind != Kind::Text || !html[..open_end].ends_with("/>"));
        let Some((close, kind)) = element else {
            i = open_end;
            continue;
        };
        push(&mut out, Kind::Markup, markup_from, open_end, false);
        let body_end = end_tag(html, close, open_end).unwrap_or(bytes.len());
        push(&mut out, kind, open_end, body_end, kind == Kind::Script && is_module(&html[i..open_end]));
        markup_from = body_end;
        i = body_end;
    }
    push(&mut out, Kind::Markup, markup_from, bytes.len(), false);
    out
}

/// The elements that are no content of their own: a page of only these
/// (with no text), comments, a doctype and whitespace is empty, as the
/// app's lint's `FRAME_TAGS` reads it.
const FRAME_TAGS: &[&str] = &["html", "head", "body", "meta", "title"];

/// Whether a region holds anything of a page: a style or a script, any
/// element but the document's frame, or text. What a `<title>` or a
/// `<textarea>` holds is none by itself: the tag, in the markup before it,
/// says.
fn has_content(region: &Region, html: &str) -> bool {
    let text = &html[region.start..region.end];
    match region.kind {
        Kind::Comment | Kind::Text | Kind::Raw => false,
        Kind::Style | Kind::Script => true,
        Kind::Markup => {
            let bytes = text.as_bytes();
            let mut i = 0;
            while i < bytes.len() {
                if bytes[i] != b'<' {
                    if !bytes[i].is_ascii_whitespace() {
                        return true;
                    }
                    i += 1;
                    continue;
                }
                let next = bytes.get(i + 1).copied().unwrap_or(b' ');
                // A doctype, an end tag, a processing instruction: to its `>`.
                if matches!(next, b'!' | b'?' | b'/') {
                    i = text[i..].find('>').map_or(bytes.len(), |end| i + end + 1);
                    continue;
                }
                if !next.is_ascii_alphabetic() {
                    return true;
                }
                let name = text[i + 1..tag_name_end(bytes, i)].to_ascii_lowercase();
                if !FRAME_TAGS.contains(&name.as_str()) {
                    return true;
                }
                i = tag_end(text, i).min(bytes.len()).max(i + 1);
            }
            false
        }
    }
}

/// An emoji: one drawn as one, a pictograph with VS16, or a keycap's enclosing
/// mark. The app's lint's `EMOJI`, as written (`sidebar-views-sdk-parity`
/// holds the two equal). A symbol drawn as text (`✓`, `★`, a bare `▶`) is
/// none; a title takes none of those either (`pill_proto::is_emoji`).
static EMOJI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Extended_Pictographic}\u{FE0F}|\p{Emoji_Presentation}|\u{20E3}").expect("the emoji pattern"));

/// The escapes a text may write a character with, besides the character.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Escapes {
    /// Markup's and a title's: `&#x2705;`, `&#9654;&#xFE0F;`.
    Html,
    /// A style's: `\2705`.
    Css,
    /// A script's: `\u2705`, `\u{1F680}`, `\uD83D\uDE80`. `module`: it is one.
    Js { module: bool },
}

/// Every emoji in `text`, written as itself or with `escapes`, which are
/// drawn alike: where each starts, and as it is written. One in a style's or
/// a script's comment is none, either way: nothing draws it. The app's lint
/// blanks the same comments first.
fn emojis(text: &str, escapes: Escapes) -> Vec<(usize, &str)> {
    let escape = match escapes {
        Escapes::Html => "&#",
        Escapes::Css => "\\",
        Escapes::Js { .. } => "\\u",
    };
    // No emoji is ASCII, and most pages are.
    if text.is_ascii() && !text.contains(escape) {
        return Vec::new();
    }
    // What is drawn, each offset the same as in `text`.
    let drawn: std::borrow::Cow<'_, str> = match escapes {
        Escapes::Html => text.into(),
        Escapes::Css => without_css_comments(text).into(),
        Escapes::Js { module } => blank_js(text, true, module).into(),
    };
    let read = AsRead::of(&drawn, |put| match escapes {
        Escapes::Html => {
            for (at, _) in drawn.match_indices(escape) {
                if let Some((c, used)) = numeric_reference(&drawn[at + 1..]) {
                    put(at, c, at + 1 + used);
                }
            }
        }
        Escapes::Css => css_escapes(&drawn, put),
        Escapes::Js { .. } => js_escapes(&drawn, put),
    });
    if read.text.is_ascii() {
        return Vec::new();
    }
    EMOJI
        .find_iter(&read.text)
        .map(|m| {
            let (start, end) = (read.written_at(m.start()), read.written_at(m.end()));
            (start, &text[start..end])
        })
        .collect()
}

/// A text with its escapes read, and where each of them ends: in it, and in
/// the text as written.
struct AsRead {
    text: String,
    ends: Vec<(usize, usize)>,
}

impl AsRead {
    /// `escapes` hands over each escape of `written`, in order: where it
    /// starts, its character, where it ends.
    fn of(written: &str, escapes: impl FnOnce(&mut dyn FnMut(usize, char, usize))) -> Self {
        let (mut text, mut ends, mut from) = (String::with_capacity(written.len()), vec![(0, 0)], 0);
        escapes(&mut |at, c, end| {
            text.push_str(&written[from..at]);
            text.push(c);
            from = end;
            ends.push((text.len(), end));
        });
        text.push_str(&written[from..]);
        Self { text, ends }
    }

    /// Where what is at `at` in `text` is written.
    fn written_at(&self, at: usize) -> usize {
        let (there, here) = self.ends[self.ends.partition_point(|(there, _)| *there <= at) - 1];
        here + (at - there)
    }
}

/// Each hex escape of a style (`\2705 `, its space or line break with it), as
/// [`css_unescape`] reads it: where it starts, its character, where it ends.
fn css_escapes(text: &str, mut put: impl FnMut(usize, char, usize)) {
    static ESCAPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)\\(?:([0-9A-Fa-f]{1,6})(?:\r\n|[ \t\n\x0C\r])?|.)").expect("the CSS escape pattern"));
    for m in ESCAPE.captures_iter(text) {
        let Some(c) = m.get(1).and_then(|hex| u32::from_str_radix(hex.as_str(), 16).ok()).and_then(char::from_u32) else { continue };
        let whole = m.get_match();
        put(whole.start(), c, whole.end());
    }
}

/// Each `\u` escape of a script, a surrogate pair as its one character. The
/// ends of a range (`/[\u2700-\u27BF]/`) are none, nor is a keycap's mark with
/// no key before it (`c === "\u20E3"`): a script looks for them, and draws
/// nothing. The app's `jsUnescape` reads the same.
fn js_escapes(text: &str, mut put: impl FnMut(usize, char, usize)) {
    static ESCAPE: LazyLock<Regex> = LazyLock::new(|| {
        let pattern = r"(?s)\\(?:u([Dd][89ABab][0-9A-Fa-f]{2})\\u([Dd][C-Fc-f][0-9A-Fa-f]{2})|u([0-9A-Fa-f]{4})|u\{0*([0-9A-Fa-f]{1,6})\}|.)";
        Regex::new(pattern).expect("the script escape pattern")
    });
    // Where a range that began goes on, and where the last one read ended.
    let (mut to, mut last) = (None, 0);
    for m in ESCAPE.captures_iter(text) {
        let hex = |n: usize| m.get(n).and_then(|hex| u32::from_str_radix(hex.as_str(), 16).ok());
        let code = match (hex(1), hex(2)) {
            (Some(high), Some(low)) => Some(0x1_0000 + ((high - 0xD800) << 10) + (low - 0xDC00)),
            _ => hex(3).or_else(|| hex(4)),
        };
        let whole = m.get_match();
        let ends_one = to == Some(whole.start());
        to = (code.is_some() && !ends_one && text[whole.end()..].starts_with("-\\u")).then_some(whole.end() + 1);
        let keyed = || last == whole.start() || text[..whole.start()].ends_with(|c: char| matches!(c, '0'..='9' | '#' | '*' | '\u{FE0F}'));
        if let Some(c) = code.and_then(char::from_u32).filter(|c| !ends_one && to.is_none() && (*c != '\u{20E3}' || keyed())) {
            put(whole.start(), c, whole.end());
            last = whole.end();
        }
    }
}

/// Tells every emoji in `text` ([`emojis`]).
fn emoji(found: &mut Found, text: &str, base: usize, escapes: Escapes) {
    for (at, written) in emojis(text, escapes) {
        found.at("emoji", base + at, written);
    }
}

/// The attributes that load or go to a URL.
const URL_ATTRS: &[&str] = &["src", "href", "srcset", "imagesrcset", "action", "formaction", "poster", "data", "xlink:href", "background", "manifest", "ping"];
/// The attributes that paint a color (SVG's presentation attributes, old HTML's).
const COLOR_ATTRS: &[&str] = &["fill", "stroke", "stop-color", "flood-color", "lighting-color", "color", "bgcolor"];

/// The head of a URL as a browser reads it: what it starts with, without
/// leading spaces and control characters, with every tab and line break
/// inside taken out, `\` read as `/`, lowercase. Only its first few
/// characters: enough to tell its scheme, however long the URL.
fn url_head(url: &str) -> String {
    url.trim_start_matches(|c: char| c.is_whitespace() || c.is_control())
        .chars()
        .filter(|c| !matches!(*c, '\t' | '\n' | '\r'))
        .take(24)
        .map(|c| if c == '\\' { '/' } else { c.to_ascii_lowercase() })
        .collect()
}

/// Whether a URL is one a page would reach outside itself with.
fn external(url: &str) -> bool {
    let head = url_head(url);
    ["http:", "https:", "ws:", "wss:", "//", "ftp:"].iter().any(|p| head.starts_with(p))
}

/// Whether a URL runs script when followed.
fn script_url(url: &str) -> bool {
    let head = url_head(url);
    head.starts_with("javascript:") || head.starts_with("vbscript:")
}

/// The numeric character reference `after` starts with, past its `&`
/// (`#35;`, `#x23`): its character, and how many bytes it takes.
fn numeric_reference(after: &str) -> Option<(char, usize)> {
    let num = after.strip_prefix('#')?;
    let (digits, radix) = match num.strip_prefix(['x', 'X']) {
        Some(hex) => (hex, 16),
        None => (num, 10),
    };
    let len = digits.bytes().take_while(|b| if radix == 16 { b.is_ascii_hexdigit() } else { b.is_ascii_digit() }).count();
    if len == 0 {
        return None;
    }
    let c = u32::from_str_radix(&digits[..len.min(8)], radix).ok().and_then(char::from_u32).unwrap_or('\u{fffd}');
    let used = 1 + (num.len() - digits.len()) + len;
    Some((c, if after[used..].starts_with(';') { used + 1 } else { used }))
}

/// HTML's character references in an attribute's value, decoded
/// ([`references`]).
pub(crate) fn html_unescape(value: &str) -> std::borrow::Cow<'_, str> {
    if !value.contains('&') {
        return std::borrow::Cow::Borrowed(value);
    }
    std::borrow::Cow::Owned(AsRead::of(value, |put| references(value, put)).text)
}

/// Each character reference in an attribute's value: where it starts, its
/// character, where it ends. Numeric ones (`&#35;`, `&#x23;`, with or without
/// `;`) and the named ones that can spell a scheme, a colour or a path.
fn references(value: &str, put: &mut dyn FnMut(usize, char, usize)) {
    const NAMED: &[(&str, char)] = &[
        ("amp", '&'), ("lt", '<'), ("gt", '>'), ("quot", '"'), ("apos", '\''), ("colon", ':'), ("tab", '\t'), ("newline", '\n'), ("num", '#'),
        ("sol", '/'), ("bsol", '\\'), ("lpar", '('), ("rpar", ')'), ("period", '.'), ("comma", ','), ("semi", ';'), ("excl", '!'), ("quest", '?'),
        ("equals", '='), ("percnt", '%'), ("nbsp", '\u{a0}'),
    ];
    let mut from = 0;
    while let Some(amp) = value[from..].find('&').map(|at| from + at) {
        from = amp + 1;
        let after = &value[from..];
        let taken = if after.starts_with('#') {
            numeric_reference(after)
        } else {
            let len = after.bytes().take_while(u8::is_ascii_alphanumeric).count();
            let name = after[..len].to_ascii_lowercase();
            let used = if after[len..].starts_with(';') { len + 1 } else { len };
            NAMED.iter().find(|(n, _)| *n == name).map(|(_, c)| (*c, used))
        };
        if let Some((c, used)) = taken {
            from += used;
            put(amp, c, from);
        }
    }
}

/// The markup between the page's styles and scripts: its tags and text.
fn markup(found: &mut Found, text: &str, base: usize) {
    // The `style`s with a comment in them: what those draw, `tag` tells.
    let mut told: Vec<std::ops::Range<usize>> = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'<' || i + 1 >= bytes.len() || !bytes[i + 1].is_ascii_alphabetic() {
            i += 1;
            continue;
        }
        let end = tag_end(text, i).min(bytes.len());
        tag(found, &text[i..end], base + i, &mut told);
        i = end.max(i + 1);
    }
    for (at, written) in emojis(text, Escapes::Html) {
        let at = base + at;
        if !told.get(told.partition_point(|style| style.end <= at)).is_some_and(|style| style.contains(&at)) {
            found.at("emoji", at, written);
        }
    }
}

/// One attribute: its name in lower case, its value as read, then as written,
/// and where it starts.
type ReadAttr<'a> = (String, Option<std::borrow::Cow<'a, str>>, Option<&'a str>, usize);

/// One start tag: its name and attributes, each value read as the browser
/// reads it (its character references decoded). `told`: where each `style` is
/// whose every emoji is told here, for the comments in it.
fn tag(found: &mut Found, tag: &str, base: usize, told: &mut Vec<std::ops::Range<usize>>) {
    let inner = tag.trim_start_matches('<').trim_end_matches('>').trim_end_matches('/');
    // A name ends at ASCII whitespace or `/`: `<script/src=…>` is a script,
    // and one with a no-break space after its name is none.
    let name_end = inner.find(|c: char| c.is_ascii_whitespace() || c == '/').unwrap_or(inner.len());
    let name = inner[..name_end].to_ascii_lowercase();
    match name.as_str() {
        "h1" => found.at("h1", base, "<h1>"),
        "iframe" | "frame" | "frameset" | "object" | "embed" | "applet" | "portal" | "fencedframe" | "base" => found.at("embed", base, &format!("<{name}>")),
        "lineargradient" | "radialgradient" => found.at("gradient", base, &format!("<{}>", &inner[..name_end])),
        _ => {}
    }
    let attrs: Vec<ReadAttr<'_>> = attributes(&inner[name_end..], base + 1 + name_end)
        .into_iter()
        .inspect(|(attr, value, _)| {
            if let Some(value) = value.filter(|value| attr.eq_ignore_ascii_case("style") && html_unescape(value).contains("/*")) {
                let from = base + (value.as_ptr() as usize - tag.as_ptr() as usize);
                told.push(from..from + value.len());
            }
        })
        .map(|(attr, value, at)| (attr.to_ascii_lowercase(), value.map(html_unescape), value, at))
        .collect();
    let value_of = |wanted: &str| attrs.iter().find(|(attr, ..)| attr == wanted).and_then(|(_, value, ..)| value.as_deref());
    // A script from elsewhere, HTML's or SVG's: every script is inline.
    let script_from = name == "script" && ["src", "href", "xlink:href"].iter().any(|attr| value_of(attr).is_some());
    if script_from {
        found.at("script-src", base, snippet(tag, 0, 60));
    }
    // A stylesheet linked: the kit is the page's only one.
    let stylesheet = name == "link" && value_of("rel").is_some_and(|rel| rel.split_whitespace().any(|word| word.eq_ignore_ascii_case("stylesheet")));
    if stylesheet {
        found.at("stylesheet-link", base, snippet(tag, 0, 60));
    }
    // A page that sends itself elsewhere.
    if name == "meta" && value_of("http-equiv").is_some_and(|equiv| equiv.trim().to_ascii_lowercase().starts_with("refresh")) {
        found.at("external-url", base, "<meta http-equiv=\"refresh\">");
    }
    if name == "pill-icon" {
        // As written: ` check ` draws nothing.
        let icon = value_of("name").unwrap_or_default();
        if !pill_proto::SIDEBAR_PAGE_ICONS.contains(&icon) && !(found.kit >= 3 && pill_proto::SIDEBAR_PAGE_KIT_ICONS.contains(&icon)) {
            found.at("icon", base, &format!("<pill-icon name=\"{icon}\">"));
        }
    }
    for (attr, value, raw, at) in &attrs {
        let at = *at;
        if attr.len() > 2 && attr.starts_with("on") && attr[2..].bytes().all(|b| b.is_ascii_alphabetic()) {
            found.at("inline-handler", at, &format!("{attr}="));
        }
        let Some(value) = value.as_deref() else { continue };
        if script_url(value) {
            found.at("inline-handler", at, value);
        }
        if URL_ATTRS.contains(&attr.as_str()) && !script_from && !stylesheet {
            let urls: Vec<&str> = if matches!(attr.as_str(), "srcset" | "imagesrcset") { value.split(',').collect() } else { vec![value] };
            if urls.iter().any(|url| external(url)) {
                found.at("external-url", at, &format!("{attr}=\"{value}\""));
            }
        }
        if attr == "style" {
            css(found, value, at, true);
            // One written as itself is told with the markup's, but where a
            // comment may hold it. Each is told where the page has it: past
            // the references and the lines before it.
            let commented = value.contains("/*");
            let mut drawn = emojis(value, Escapes::Css);
            drawn.retain(|(_, written)| commented || written.contains('\\'));
            if !drawn.is_empty() {
                let raw = raw.unwrap_or_default();
                let from = base + (raw.as_ptr() as usize - tag.as_ptr() as usize);
                let read = AsRead::of(raw, |put| references(raw, put));
                for (at, written) in drawn {
                    found.at("emoji", from + read.written_at(at), written);
                }
            }
        } else {
            kit_tokens(found, value, |_| at);
        }
        if COLOR_ATTRS.contains(&attr.as_str()) && color_in(value).is_some() {
            found.at("raw-color", at, &format!("{attr}=\"{value}\""));
        }
    }
}

/// A tag's attributes after its name: each name, its value when it has one
/// (quotes off), and the offset of its name.
pub(crate) fn attributes(text: &str, base: usize) -> Vec<(&str, Option<&str>, usize)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i == bytes.len() {
            break;
        }
        // Its first character may be anything, as [`tag_end`] has it: an `=`
        // there is part of the name (`=type`).
        let start = i;
        i += 1;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' && bytes[i] != b'/' {
            i += 1;
        }
        let name = &text[start..i];
        let mut j = i;
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if j < bytes.len() && bytes[j] == b'=' {
            j += 1;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            let (value, next) = if j < bytes.len() && (bytes[j] == b'"' || bytes[j] == b'\'') {
                let q = bytes[j];
                let close = text[j + 1..].find(q as char).map_or(bytes.len(), |e| j + 1 + e);
                (&text[(j + 1).min(close)..close], (close + 1).min(bytes.len()))
            } else {
                let end = text[j..].find(|c: char| c.is_ascii_whitespace()).map_or(bytes.len(), |e| j + e);
                (&text[j..end], end)
            };
            out.push((name, Some(value), base + start));
            i = next;
        } else {
            out.push((name, None, base + start));
        }
    }
    out
}

/// Each element of a page that has the settings block's `id`, by where its
/// tag starts, and whether a script comes before it. Its `id` is read as the
/// browser reads it; what is in a comment, a style, a script, a `<title>` or
/// a `<textarea>` is none.
fn customize_tags(html: &str) -> Vec<(usize, bool)> {
    let mut out = Vec::new();
    let mut script_seen = false;
    for region in regions(html).into_iter().filter(|region| region.kind == Kind::Markup) {
        let text = &html[region.start..region.end];
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] != b'<' || !bytes.get(i + 1).is_some_and(u8::is_ascii_alphabetic) {
                i += 1;
                continue;
            }
            let end = tag_end(text, i).min(bytes.len());
            let inner = text[i + 1..end].trim_end_matches('>');
            let name_end = inner.find(|c: char| c.is_ascii_whitespace() || c == '/').unwrap_or(inner.len());
            let id = attributes(&inner[name_end..], 0).into_iter().find(|(name, ..)| name.eq_ignore_ascii_case("id")).and_then(|(_, value, _)| value);
            if id.is_some_and(|id| html_unescape(id) == crate::sidebar_page_customize::BLOCK_ID) {
                out.push((region.start + i, script_seen));
            }
            script_seen |= inner[..name_end].eq_ignore_ascii_case("script");
            i = end.max(i + 1);
        }
    }
    out
}

/// The text of a page's settings block, when it has one a publish takes: one
/// alone, in its own tag, before every other script. None for a page with
/// none, and for one published before the rule with one that breaks it.
pub fn customize_text(html: &str) -> Option<&str> {
    match customize_tags(html).as_slice() {
        [(at, false)] => crate::sidebar_page_customize::text_at(html, *at).ok(),
        _ => None,
    }
}

/// The settings block (`customize`): each problem told at its tag.
fn customize(found: &mut Found, html: &str) {
    for (n, (at, after_script)) in customize_tags(html).into_iter().enumerate() {
        if n > 0 {
            found.at("customize", at, "a second block");
            continue;
        }
        if after_script {
            found.at("customize", at, "after the page's first script");
            continue;
        }
        match crate::sidebar_page_customize::text_at(html, at).map_err(|why| vec![why]).and_then(crate::sidebar_page_customize::parse) {
            Ok(_) => {}
            Err(problems) => problems.iter().for_each(|why| found.at("customize", at, why)),
        }
    }
}

/// Text with every CSS comment blanked, offsets kept. One begins nowhere
/// inside a quoted string (`content: '/* x */'`, which a line's end closes too,
/// unless an escape takes it) nor at an escaped `/`. The app's `blankComments`
/// reads alike.
pub(crate) fn without_css_comments(text: &str) -> String {
    if !text.contains("/*") {
        return text.to_owned();
    }
    let bytes = text.as_bytes();
    // Past the `\` at `i` and what it escapes: a character, or up to six hex
    // digits and a space after them. A line break is one of either, CRLF too.
    let escaped = |i: usize| {
        let hex = bytes[i + 1..].iter().take(6).take_while(|b| b.is_ascii_hexdigit()).count();
        let at = i + 1 + hex;
        if bytes[at..].starts_with(b"\r\n") {
            at + 2
        } else if hex == 0 || bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
            at + 1
        } else {
            at
        }
    };
    let mut out = Blanked::of(text);
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i = escaped(i),
            quote @ (b'"' | b'\'') => {
                i += 1;
                while i < bytes.len() && !matches!(bytes[i], b'\n' | b'\r' | b'\x0C') && bytes[i] != quote {
                    i = if bytes[i] == b'\\' { escaped(i) } else { i + 1 };
                }
                i += 1;
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                let end = text[i + 2..].find("*/").map_or(bytes.len(), |end| i + 2 + end + 2);
                out.blank(i, end);
                i = end;
            }
            _ => i += 1,
        }
    }
    out.text()
}

/// A text some of which is blanked: each byte a space, every line break kept,
/// so an offset in it is the same offset in the text.
struct Blanked(Vec<u8>);

impl Blanked {
    fn of(text: &str) -> Self {
        Self(text.as_bytes().to_vec())
    }

    /// Blanks `from..to`, which cuts no character.
    fn blank(&mut self, from: usize, to: usize) {
        self.0[from..to].iter_mut().filter(|b| **b != b'\n').for_each(|b| *b = b' ');
    }

    fn text(self) -> String {
        String::from_utf8(self.0).expect("whole characters blanked")
    }
}

/// At most `most` bytes of `text` from `at`, cut on characters' edges.
fn snippet(text: &str, at: usize, most: usize) -> &str {
    let mut start = at.min(text.len());
    while !text.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = (start + most).min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[start..end]
}

/// Text with what is inside quotes blanked, offsets kept.
fn without_strings(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut quote: Option<char> = None;
    for c in text.chars() {
        match quote {
            Some(q) if c == q => {
                quote = None;
                out.push(c);
            }
            Some(_) => out.extend(std::iter::repeat_n(' ', c.len_utf8())),
            None => {
                if c == '"' || c == '\'' {
                    quote = Some(c);
                }
                out.push(c);
            }
        }
    }
    out
}

/// The CSS named colors (and `currentcolor`'s kin are not among them), in
/// order ([`named_color`]).
const NAMED_COLORS: &[&str] = &[
    "aliceblue", "antiquewhite", "aqua", "aquamarine", "azure", "beige", "bisque", "black", "blanchedalmond", "blue", "blueviolet", "brown", "burlywood",
    "cadetblue", "chartreuse", "chocolate", "coral", "cornflowerblue", "cornsilk", "crimson", "cyan", "darkblue", "darkcyan", "darkgoldenrod", "darkgray",
    "darkgreen", "darkgrey", "darkkhaki", "darkmagenta", "darkolivegreen", "darkorange", "darkorchid", "darkred", "darksalmon", "darkseagreen",
    "darkslateblue", "darkslategray", "darkslategrey", "darkturquoise", "darkviolet", "deeppink", "deepskyblue", "dimgray", "dimgrey", "dodgerblue",
    "firebrick", "floralwhite", "forestgreen", "fuchsia", "gainsboro", "ghostwhite", "gold", "goldenrod", "gray", "green", "greenyellow", "grey",
    "honeydew", "hotpink", "indianred", "indigo", "ivory", "khaki", "lavender", "lavenderblush", "lawngreen", "lemonchiffon", "lightblue", "lightcoral",
    "lightcyan", "lightgoldenrodyellow", "lightgray", "lightgreen", "lightgrey", "lightpink", "lightsalmon", "lightseagreen", "lightskyblue",
    "lightslategray", "lightslategrey", "lightsteelblue", "lightyellow", "lime", "limegreen", "linen", "magenta", "maroon", "mediumaquamarine",
    "mediumblue", "mediumorchid", "mediumpurple", "mediumseagreen", "mediumslateblue", "mediumspringgreen", "mediumturquoise", "mediumvioletred",
    "midnightblue", "mintcream", "mistyrose", "moccasin", "navajowhite", "navy", "oldlace", "olive", "olivedrab", "orange", "orangered", "orchid",
    "palegoldenrod", "palegreen", "paleturquoise", "palevioletred", "papayawhip", "peachpuff", "peru", "pink", "plum", "powderblue", "purple",
    "rebeccapurple", "red", "rosybrown", "royalblue", "saddlebrown", "salmon", "sandybrown", "seagreen", "seashell", "sienna", "silver", "skyblue",
    "slateblue", "slategray", "slategrey", "snow", "springgreen", "steelblue", "tan", "teal", "thistle", "tomato", "turquoise", "violet", "wheat",
    "white", "whitesmoke", "yellow", "yellowgreen",
];

/// Whether `word`, lowercase, is one of [`NAMED_COLORS`].
fn named_color(word: &str) -> bool {
    NAMED_COLORS.binary_search(&word).is_ok()
}

/// The color functions that make a raw color.
const COLOR_FUNCTIONS: &[&str] = &["rgb(", "rgba(", "hsl(", "hsla(", "hwb(", "lab(", "lch(", "oklab(", "oklch(", "color("];

fn ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

/// The first raw color in a CSS value (strings already blanked): a hex
/// color, a color function, or a named color. Its offset in `value`.
fn color_in(value: &str) -> Option<(usize, String)> {
    let bytes = value.as_bytes();
    // A hex color: `#` and 3, 4, 6 or 8 hex digits, then no more of a name.
    for (at, _) in value.match_indices('#') {
        // `url(#id)` names an element of the page, not a color: told from
        // the few bytes before it, read in place.
        let mut back = at;
        while back > 0 && at - back < 4 && matches!(bytes[back - 1], b'"' | b'\'' | b' ') {
            back -= 1;
        }
        if back >= 4 && bytes[back - 4..back].eq_ignore_ascii_case(b"url(") {
            continue;
        }
        let digits = bytes[at + 1..].iter().take_while(|b| b.is_ascii_hexdigit()).count();
        let after = bytes.get(at + 1 + digits).copied();
        if [3, 4, 6, 8].contains(&digits) && !after.is_some_and(ident_byte) {
            return Some((at, value[at..at + 1 + digits].to_owned()));
        }
    }
    let lower = value.to_ascii_lowercase();
    for function in COLOR_FUNCTIONS {
        for (at, _) in lower.match_indices(function) {
            if at == 0 || !ident_byte(bytes[at - 1]) {
                return Some((at, function.trim_end_matches('(').to_owned() + "()"));
            }
        }
    }
    let mut start = None;
    for (i, b) in lower.bytes().chain(std::iter::once(b' ')).enumerate() {
        match (start, ident_byte(b)) {
            (None, true) => start = Some(i),
            (Some(s), false) => {
                let word = &lower[s..i];
                // Inside `var(--…)` a name is a token's, never a color.
                if !word.starts_with("--") && (named_color(word) || SYSTEM_COLORS.contains(&word) || word.starts_with("-apple-system-")) && !(s > 0 && bytes[s - 1] == b'.') {
                    return Some((s, word.to_owned()));
                }
                start = None;
            }
            _ => {}
        }
    }
    None
}

/// CSS's system colors, which paint with the operating system's own
/// accent and highlight (the orange leak the kit resets): never a page's.
const SYSTEM_COLORS: &[&str] = &[
    "accentcolor", "accentcolortext", "activetext", "buttonborder", "buttonface", "buttontext", "canvas", "canvastext", "field", "fieldtext", "graytext",
    "highlight", "highlighttext", "linktext", "mark", "marktext", "selecteditem", "selecteditemtext", "visitedtext",
    // WebKit's own, Apple's accent orange among them (and every
    // `-apple-system-…` color, matched by its prefix).
    "-webkit-focus-ring-color", "-webkit-link", "-webkit-activelink", "-webkit-text",
];

/// CSS's backslash escapes decoded (`\6f ` is `o`, `\i` is `i`), as a
/// browser reads them before it reads a property or a value.
fn css_unescape(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains('\\') {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let mut hex = String::new();
        while hex.len() < 6 && chars.peek().is_some_and(char::is_ascii_hexdigit) {
            hex.push(chars.next().unwrap_or_default());
        }
        if hex.is_empty() {
            match chars.next() {
                Some('\n') | None => {}
                Some(other) => out.push(other),
            }
            continue;
        }
        if chars.next_if(char::is_ascii_whitespace) == Some('\r') {
            chars.next_if_eq(&'\n');
        }
        out.push(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).unwrap_or('\u{fffd}'));
    }
    std::borrow::Cow::Owned(out)
}

/// A property without its vendor's prefix: `-webkit-box-shadow` is
/// `box-shadow`.
fn unprefixed(prop: &str) -> &str {
    ["-webkit-", "-moz-", "-ms-", "-o-"].iter().find_map(|vendor| prop.strip_prefix(vendor)).unwrap_or(prop)
}

/// The properties whose values hold names, never colors.
const NAMES_NOT_COLORS: &[&str] = &[
    "content", "font-family", "font", "grid-template-areas", "grid-area", "grid-row", "grid-column", "animation", "animation-name", "transition",
    "transition-property", "will-change", "counter-reset", "counter-increment", "counter-set", "quotes", "list-style-type", "list-style", "view-transition-name",
    "container-name", "container", "anchor-name", "position-anchor", "font-feature-settings", "font-variation-settings",
];

/// Whether a radius value is the kit's: tokens, 0, 8px, 12px, 16px,
/// 9999px, 50%, or the words that inherit.
fn radius_ok(value: &str) -> bool {
    let value = value.trim().trim_end_matches("!important").trim().to_ascii_lowercase();
    value.split(|c: char| c.is_whitespace() || c == '/').filter(|w| !w.is_empty()).all(radius_word)
}

/// One word of a radius: a kit token, a literal of its scale, or a word
/// that inherits.
fn radius_word(word: &str) -> bool {
    matches!(
        word,
        "var(--u-r)" | "var(--u-r-s)" | "var(--u-r-pill)" | "0" | "0px" | "6px" | "8px" | "12px" | "16px" | "999px" | "9999px" | "50%" | "inherit" | "initial" | "unset" | "revert"
    )
}

/// Whether every family of a lowercase `font-family` is the kit's. A `var()`
/// with a fallback is split at its comma, and so refused, as the app's is.
fn family_ok(value: &str) -> bool {
    value.trim().trim_end_matches("!important").trim().split(',').all(family_name_ok)
}

/// [`family_ok`] of a script's string. A kit token whose name the script puts
/// in (`var(--u-${face})`) is not written whole, so it passes, as `kit_vars`
/// leaves it out; what is beside it is held to the same.
fn script_family_ok(value: &str) -> bool {
    static PUT_IN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"var\(\s*--u-[a-z0-9-]*(?:\$\{[^{}]*\}[a-z0-9-]*)+\s*\)").expect("the put-in token pattern"));
    family_ok(&PUT_IN.replace_all(value, "var(--u-sans)"))
}

/// One family of a list: the kit's own (by token or by name), a generic
/// family, or a CSS-wide keyword, quoted or not, as the app's lint's
/// `FAMILY_OK` reads it.
fn family_name_ok(name: &str) -> bool {
    let name = name.trim();
    let name = ['"', '\''].iter().find_map(|q| name.strip_prefix(*q).and_then(|n| n.strip_suffix(*q))).unwrap_or(name).trim().to_ascii_lowercase();
    matches!(
        name.as_str(),
        "var(--u-sans)" | "var(--u-mono)" | "inherit" | "initial" | "unset" | "revert" | "instrument sans" | "jetbrains mono" | "ui-sans-serif" | "ui-monospace" | "system-ui" | "sans-serif" | "monospace"
    )
}

/// A `font:` shorthand's word that is no family: a size, a line height, a
/// weight or a style (the app's lint's `FONT_WORD`).
fn font_word(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    let digits = lower.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
    if digits.len() < lower.len() && digits.chars().all(|c| c.is_ascii_lowercase() || c == '%') {
        return true;
    }
    let stretch = ["ultra-", "extra-", "semi-"].iter().find_map(|p| lower.strip_prefix(p)).unwrap_or(&lower);
    let size = ["xx-", "x-"].iter().find_map(|p| lower.strip_prefix(p)).unwrap_or(&lower);
    matches!(stretch, "condensed" | "expanded")
        || matches!(size, "small" | "large")
        || matches!(
            lower.as_str(),
            "normal" | "italic" | "oblique" | "bold" | "bolder" | "lighter" | "small-caps" | "medium" | "larger" | "smaller" | "xxx-large" | "inherit" | "initial" | "unset" | "revert" | "caption" | "icon" | "menu" | "message-box" | "small-caption" | "status-bar"
        )
}

/// A lowercase value with each `calc()`, `clamp()`, `min()` and `max()` taken
/// out, whatever is inside: a size or a line height, never a family. None
/// when one has no end. The app's `withoutMath` reads the same.
fn without_math(value: &str) -> Option<String> {
    let mut out = String::with_capacity(value.len());
    let mut depth = 0usize;
    for c in value.chars() {
        match c {
            '(' if depth > 0 => depth += 1,
            ')' if depth > 0 => depth -= 1,
            _ if depth > 0 => {}
            '(' => {
                let name = out.rsplit(|c: char| c.is_ascii() && !c.is_ascii_alphanumeric() && c != '-' && c != '_').next().unwrap_or_default().len();
                let at = out.len() - name;
                if matches!(&out[at..], "calc" | "clamp" | "min" | "max") {
                    out.truncate(at);
                    out.push(' ');
                    depth = 1;
                } else {
                    out.push(c);
                }
            }
            _ => out.push(c),
        }
    }
    (depth == 0).then_some(out)
}

/// Whether a lowercase `font:` shorthand names only the kit's families: each
/// quoted family, and what is left of each comma part once its kit tokens,
/// sizes (`calc()` and its kin too) and keywords go (the app's lint's
/// `fontShorthandOk`). Any other `var()`, and one with a fallback, is refused.
fn font_shorthand_ok(value: &str) -> bool {
    static KIT_VAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"var\(\s*--u-[a-z0-9-]+\s*\)").expect("the kit token pattern"));
    let value = KIT_VAR.replace_all(value.trim().trim_end_matches("!important").trim(), " ");
    if value.contains("var(") {
        return false;
    }
    let mut rest = String::with_capacity(value.len());
    // Even parts are outside quotes, odd ones a quoted family.
    let mut inside = false;
    for part in value.split(['"', '\'']) {
        if inside {
            if !family_name_ok(part) {
                return false;
            }
            rest.push(' ');
        } else {
            rest.push_str(part);
        }
        inside = !inside;
    }
    let Some(rest) = without_math(&rest) else { return false };
    rest.split(',').all(|part| {
        let family: Vec<&str> = part.split(|c: char| c.is_whitespace() || c == '/').filter(|w| !w.is_empty() && !font_word(w)).collect();
        family.is_empty() || family_name_ok(&family.join(" "))
    })
}

/// Where a style's `image-set(` are that name an address outside the page in a
/// string before their first `)`, in order. `lower`: the style in lowercase. One
/// pass from its end, so that many with no `)` are read in linear time: what the
/// strings from a quote on name is that quote's string, or what those after it
/// do. The app's `farPictures`.
fn far_pictures(text: &str, lower: &str) -> Vec<usize> {
    let mut out = Vec::new();
    if !lower.contains("image-set(") {
        return out;
    }
    // The quotes since the last `)`, the last first: whether the strings from
    // each on name one. Which of them were the last `"` and the last `'`.
    let mut far: Vec<bool> = Vec::new();
    let mut ends: [Option<(usize, usize)>; 2] = [None; 2];
    let mut close = text.len();
    for (i, b) in text.bytes().enumerate().rev() {
        match b {
            b')' => {
                far.clear();
                (ends, close) = ([None; 2], i);
            }
            b'"' | b'\'' => {
                let end = &mut ends[usize::from(b == b'"')];
                let (to, after) = end.map_or((close, false), |(at, nth)| (at, nth > 0 && far[nth - 1]));
                *end = Some((i, far.len()));
                far.push(after || external(&text[i + 1..to]));
            }
            b'(' if lower[..i].ends_with("image-set") && far.last() == Some(&true) => out.push(i - "image-set".len()),
            _ => {}
        }
    }
    out.reverse();
    out
}

/// A stylesheet, or a `style` attribute (`inline`: its declarations alone).
fn css(found: &mut Found, text: &str, base: usize, inline: bool) {
    // Escapes decoded first, as the browser reads them: a property or a
    // value spelled with them is the same property or value.
    let text = css_unescape(&without_css_comments(text)).into_owned();
    let lower = text.to_ascii_lowercase();
    for (at, _) in lower.match_indices("@font-face") {
        found.at("font", base + at, "@font-face");
    }
    for (at, _) in lower.match_indices("@import") {
        found.at("external-url", base + at, snippet(&text, at, 60));
    }
    for (at, _) in lower.match_indices("url(") {
        let inside = text[at + 4..].trim_start().trim_start_matches(['"', '\'']);
        if external(inside) {
            found.at("external-url", base + at, snippet(&text, at, 60));
        }
    }
    // `image-set()` names its images in strings, no `url()` needed.
    for at in far_pictures(&text, &lower) {
        found.at("external-url", base + at, snippet(&text, at, 60));
    }
    for gradient in ["linear-gradient(", "radial-gradient(", "conic-gradient("] {
        for (at, _) in lower.match_indices(gradient) {
            found.at("gradient", base + at, gradient.trim_end_matches('('));
        }
    }
    for (at, _) in lower.match_indices("drop-shadow(") {
        found.at("shadow", base + at, "drop-shadow()");
    }
    for (at, written) in viewport_heights(&lower) {
        found.at("viewport-height", base + at, written);
    }
    kit_tokens(found, &text, |at| base + at);
    // Each declaration: a run between `{`, `}` and `;` that a `;`, a `}`
    // or the end closes (a run a `{` closes is a selector or an at-rule).
    let bare = without_strings(&text);
    let bytes = bare.as_bytes();
    let mut start = 0;
    for (i, b) in bytes.iter().copied().chain(std::iter::once(b';')).enumerate() {
        if !matches!(b, b'{' | b'}' | b';') {
            continue;
        }
        let run = &bare[start..i.min(bare.len())];
        let declares = b != b'{' || inline;
        if declares {
            if let Some(colon) = run.find(':') {
                let prop = run[..colon].trim().to_ascii_lowercase();
                let value_at = start + colon + 1;
                let value = &run[colon + 1..];
                if !prop.is_empty() && !prop.starts_with('@') && prop.bytes().all(ident_byte) {
                    // The kit's own tokens are the host's to set.
                    if let Some(token) = prop.strip_prefix("--u-") {
                        let rule = match token {
                            "r" | "r-s" | "r-pill" => "radius",
                            "sans" | "mono" | "fs" | "fs-input" => "font",
                            _ => "raw-color",
                        };
                        found.at(rule, base + value_at, &format!("{prop}: {}", snippet(&text, value_at, 40).trim()));
                    }
                    declaration(found, &prop, value, &text[value_at..(value_at + value.len()).min(text.len())], base + value_at);
                }
            }
        }
        start = i + 1;
    }
}

/// Every `var(--u-…)` in `text`: where it starts, and its name as written.
/// `--U-` too, which is no token: a custom property's case counts. One whose
/// name is not written whole (`var(--u-tint-${tone})`) is left out. The app's
/// `kitVars` reads the same.
fn kit_vars(text: &str) -> Vec<(usize, &str)> {
    let bytes = text.as_bytes();
    let blank = |b: &u8| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c);
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = find_ci(text, "var(", from) {
        from = at + 4;
        let name_at = from + bytes[from..].iter().take_while(|b| blank(b)).count();
        if !bytes[name_at..].get(..4).is_some_and(|said| said.eq_ignore_ascii_case(b"--u-")) {
            continue;
        }
        let end = name_at + bytes[name_at..].iter().take_while(|b| ident_byte(**b)).count();
        let after = end + bytes[end..].iter().take_while(|b| blank(b)).count();
        if matches!(bytes.get(after), Some(b')' | b',')) {
            out.push((at, &text[name_at..end]));
        }
    }
    out
}

/// The kit's tokens used in `text`, held to `raw-color`: a name the kit lacks
/// (a browser draws nothing for it, and nobody is told), and one of kit 3's
/// inks as a ground (`background: var(--u-merged)`), where its tint belongs.
/// `place`: where an offset of `text` is in the page.
fn kit_tokens(found: &mut Found, text: &str, place: impl Fn(usize) -> usize) {
    for (at, name) in kit_vars(text) {
        let token = name.strip_prefix("--u-").unwrap_or_default();
        if !KIT_TOKENS.contains(&token) && !(found.kit >= 3 && KIT3_TOKENS.contains(&token)) {
            found.at("raw-color", place(at), &format!("var({name})"));
        } else if KIT3_INKS.contains(&token) && as_ground(text, at) {
            found.at("raw-color", place(at), &format!("background: var({name})"));
        }
    }
}

/// Whether what is at `at` is in the value of a `background` or a
/// `background-color`: the declaration it is in, looked for a little way
/// back.
fn as_ground(text: &str, at: usize) -> bool {
    let bytes = text.as_bytes();
    let least = at.saturating_sub(240);
    let mut start = at;
    while start > least && !matches!(bytes[start - 1], b';' | b'{' | b'}' | b'"' | b'\'' | b'`' | b'<' | b'>') {
        start -= 1;
    }
    let run = &bytes[start..at];
    let word = run.iter().take_while(|b| b.is_ascii_whitespace()).count();
    let len = run[word..].iter().take_while(|b| ident_byte(**b)).count();
    let prop = &run[word..word + len];
    let colon = run[word + len..].iter().find(|b| !b.is_ascii_whitespace());
    colon == Some(&b':') && (prop.eq_ignore_ascii_case(b"background") || prop.eq_ignore_ascii_case(b"background-color"))
}

/// The kit a page needs on a hub that offers `offered`:
/// [`pill_proto::SIDEBAR_PAGE_KIT_VERSION`] when it uses anything of kit
/// 3's, else [`pill_proto::SIDEBAR_PAGE_KIT_LEAST`]. Where kit 3 is offered
/// any sign of it counts ([`kit3_sign`]): a 3 too many keeps the page from an
/// older app until it updates; a 2 too many draws it broken there. Where it
/// is not, a sign that may be the page's own does not
/// ([`kit3_sure_sign`]): the page is a kit 2 one, and the smoke check runs it
/// with kit 2's names alone.
pub fn kit_needed(html: &str, offered: u32) -> u32 {
    let sign = if offered >= 3 { kit3_sign(html) } else { kit3_sure_sign(html) };
    if sign.is_some() {
        3
    } else {
        pill_proto::SIDEBAR_PAGE_KIT_LEAST
    }
}

/// What a page says that is kit 3's and nothing else: a token by its whole
/// name, a class, a `<pill-icon>`'s own `name`, or `pill.ui.` and a helper.
/// A hub that offers kit 2 refuses a page for one of these, and no other.
pub fn kit3_sure_sign(html: &str) -> Option<String> {
    token_sign(html.as_bytes(), true).or_else(|| class_sign(html)).or_else(|| icon_tag_sign(html, true)).or_else(|| said_helper(html))
}

/// The first thing of kit 3's a page is found to use, as it is told to an
/// agent: a sure sign, else one it leans on, which may be the page's own (a
/// tone, an icon or a token put together by a script, a helper through
/// another name, a menu's anchor or rule). One look at the text, comments and
/// scripts too, linear in it. The app's `kit3Sign` finds the same
/// (`client/app/test/fixtures/sidebar-pages-lint.json`, `kits`). What only
/// running the page tells (`ICON[state]`, `pill.ui[name]`) the smoke check
/// refuses, which gives a kit 2 page kit 2's names alone.
pub fn kit3_sign(html: &str) -> Option<String> {
    kit3_sure_sign(html)
        .or_else(|| token_sign(html.as_bytes(), false))
        .or_else(|| icon_tag_sign(html, false))
        .or_else(|| icon_sign(html))
        .or_else(|| tone_sign(html))
        .or_else(|| helper_sign(html))
        .or_else(|| menu_sign(html))
}

/// The most of a tag, of a value or of a call that [`kit3_sign`] reads at
/// one place, and how much of it is read again where that was not its end.
const SIGN_LOOK_MOST: usize = 4096;
const SIGN_LOOK_AGAIN: usize = 256;

/// How many links of `a.b.c` are followed back to what it is given to.
const SIGN_LINKS_MOST: usize = 8;

/// The tones kit 3 adds to `data-tone`. `fault` is kit 2's too.
const KIT3_TONES: &[&str] = &["ok", "warn", "info", "merged", "muted"];

/// How many bytes the one space at `i` is, as a script reads it: U+2028 and a
/// no-break space too. 0: none is there, as where `i` is inside a character.
fn space_len(bytes: &[u8], i: usize) -> usize {
    match bytes.get(i) {
        // One byte tells of an ASCII one, as nearly all are.
        Some(b) if b.is_ascii() => usize::from(js_space(char::from(*b))),
        _ => (2..=3).find(|len| bytes.get(i..i + len).is_some_and(wide_space)).unwrap_or(0),
    }
}

/// Past the whitespace from `i`, and back over the whitespace before `i`, each
/// space as [`space_len`] has it.
fn past(bytes: &[u8], mut i: usize) -> usize {
    loop {
        match space_len(bytes, i) {
            0 => return i,
            len => i += len,
        }
    }
}

fn back(bytes: &[u8], mut i: usize) -> usize {
    loop {
        let len = match bytes[..i].last() {
            Some(b) if b.is_ascii() => usize::from(js_space(char::from(*b))),
            _ => (2..=3).find(|len| i.checked_sub(*len).is_some_and(|from| wide_space(&bytes[from..i]))).unwrap_or(0),
        };
        if len == 0 {
            return i;
        }
        i -= len;
    }
}

/// Whether `bytes` are one space of a script's past ASCII, whole ([`js_space`]).
fn wide_space(bytes: &[u8]) -> bool {
    !bytes[0].is_ascii() && std::str::from_utf8(bytes).is_ok_and(|c| c.chars().all(js_space))
}

/// Past the whitespace from `i` as HTML reads it, which is ASCII's alone.
fn past_html(bytes: &[u8], mut i: usize) -> usize {
    while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
        i += 1;
    }
    i
}

fn is_quote(b: Option<&u8>) -> bool {
    matches!(b, Some(b'"' | b'\'' | b'`'))
}

/// The run of a name's bytes from `at`.
fn run_of(bytes: &[u8], at: usize, name: fn(u8) -> bool) -> &[u8] {
    let rest = bytes.get(at..).unwrap_or_default();
    &rest[..rest.iter().take_while(|b| name(**b)).count()]
}

/// Each place `word` stands whole in `html`, by what its names are made of.
fn words<'a>(html: &'a str, word: &'a str, name: fn(u8) -> bool) -> impl Iterator<Item = usize> + 'a {
    let bytes = html.as_bytes();
    html.match_indices(word).map(|(at, _)| at).filter(move |at| (*at == 0 || !name(bytes[at - 1])) && !bytes.get(at + word.len()).is_some_and(|b| name(*b)))
}

/// How long the escape at `i` of a script's string is: its `\` and a byte of
/// what that takes, or a CRLF whole. The app's `escapeLength`.
fn escape_len(bytes: &[u8], i: usize) -> usize {
    if bytes[i + 1..].starts_with(b"\r\n") { 3 } else { 2 }
}

/// How long the line end at `i` is, as a script reads one: a U+2028 and a
/// U+2029 too. Nothing where there is none; a CRLF is two.
fn line_end_len(bytes: &[u8], i: usize) -> usize {
    match bytes.get(i) {
        Some(b'\n' | b'\r') => 1,
        Some(0xe2) if matches!(bytes.get(i + 1..i + 3), Some([0x80, 0xa8 | 0xa9])) => 3,
        _ => 0,
    }
}

/// Before where no `'`, and no `"`, closes what one opened: their line was
/// read to its end once. One pass keeps it, so as to take linear time.
type LeftOpen = [usize; 2];

/// Where the string a quote opens at `at` ends, and whether its closing quote
/// is what ends it: past that quote, at the line's end where a `'` or `"` is
/// left open, or at `stop`. A U+2028 and a U+2029 may stand in a string that
/// is closed, and end the line of one that is not. The app's `stringEnd`.
fn string_end(bytes: &[u8], at: usize, stop: usize, open: &mut LeftOpen) -> (usize, bool) {
    let quote = bytes[at];
    let template = quote == b'`';
    let open = &mut open[usize::from(quote == b'"')];
    // The first U+2028 or U+2029 in it.
    let mut wide = None;
    let mut i = at + 1;
    while i < stop {
        if bytes[i] == quote {
            return (i + 1, true);
        }
        if bytes[i] == b'\\' {
            i += escape_len(bytes, i);
            continue;
        }
        match line_end_len(bytes, i) {
            0 => {}
            _ if template => {}
            1 => break,
            _ if at < *open => return (i, false),
            _ => wide = wide.or(Some(i)),
        }
        i += 1;
    }
    // Nothing says what is past a `stop` short of the page's end.
    if template || (i >= stop && stop < bytes.len()) {
        return (stop, false);
    }
    let end = i.min(stop);
    *open = end;
    (wide.unwrap_or(end), false)
}

/// Where the string a quote opens at `at` between a page's scripts ends: past
/// its closing quote, or with its line, whatever its quote. The app's
/// `stringOnLine`.
fn string_on_line(bytes: &[u8], at: usize) -> usize {
    let mut i = at + 1;
    while i < bytes.len() && line_end_len(bytes, i) == 0 {
        if bytes[i] == bytes[at] {
            return i + 1;
        }
        i += if bytes[i] == b'\\' && line_end_len(bytes, i + 1) == 0 { 2 } else { 1 };
    }
    i.min(bytes.len())
}

/// The comments a page's scripts hold, in order, each by where it ends (its
/// line's spaces at the end left out) and where it starts: a script's as
/// [`read_js`] reads them, a `<!--` too where it is no module, and those of
/// what is between the scripts ([`comments_between`]), where a handler may
/// have some. One look at the whole page. The app's `commentsOf`.
fn comments_of(html: &str) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut from = 0;
    for script in regions(html).iter().filter(|region| region.kind == Kind::Script) {
        comments_between(&mut found, &html[..script.start], from);
        read_js(&html[script.start..script.end], script.module, |part, at, end| {
            if part == Part::Comment {
                found.push((back(html.as_bytes(), script.start + end), script.start + at));
            }
        });
        from = script.end;
    }
    comments_between(&mut found, html, from);
    found
}

/// The comments from `from` to the end of `html`, which is no script's, put
/// in `found`: its strings passed over. A string is taken to end with its
/// line at the latest, so an apostrophe in a page's words hides no more than
/// the rest of its line; the `//` of an address is none. A string's line and a
/// `//`'s end at each of a script's line ends.
fn comments_between(found: &mut Vec<(usize, usize)>, html: &str, from: usize) {
    let bytes = html.as_bytes();
    let (mut i, mut closes) = (from, true);
    while i < bytes.len() {
        let next = bytes.get(i + 1);
        if is_quote(bytes.get(i)) {
            i = string_on_line(bytes, i);
        } else if bytes[i] == b'\\' {
            i += 2;
        } else if bytes[i] == b'/' && next == Some(&b'/') && !bytes[..i].ends_with(b":") {
            let end = html[i..].find(line_end).map_or(bytes.len(), |end| i + end);
            found.push((back(bytes, end), i));
            i = end;
        } else if closes && bytes[i] == b'/' && next == Some(&b'*') {
            let close = bytes[i + 2..].windows(2).position(|two| two == b"*/").map(|at| i + at + 4);
            closes = close.is_some();
            found.extend(close.map(|close| (close, i)));
            i = close.unwrap_or(i + 2);
        } else {
            i += 1;
        }
    }
}

/// Back over the whitespace and the `comments` before `i`.
fn behind(bytes: &[u8], comments: &[(usize, usize)], mut i: usize) -> usize {
    loop {
        let at = back(bytes, i);
        match comments.binary_search_by_key(&at, |(end, _)| *end) {
            Ok(found) => i = comments[found].1,
            Err(_) => return at,
        }
    }
}

/// Where the script expression from `from` ends, and whether that is its
/// end: at the bracket that closes what it is in, or a `;`; and, unless it is
/// a call's (`args`), at a `,` or at the end of a line, each of a script's
/// own, that the next does not go on with.
fn expr_end(bytes: &[u8], from: usize, args: bool) -> (usize, bool) {
    let stop = bytes.len().min(from + SIGN_LOOK_MOST);
    let (mut i, mut depth, mut last, mut open) = (from, 0usize, 0u8, LeftOpen::default());
    while i < stop {
        let b = bytes[i];
        match b {
            b'"' | b'\'' | b'`' => {
                i = string_end(bytes, i, stop, &mut open).0;
                last = b;
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' if depth == 0 => return (i, true),
            b')' | b']' | b'}' => depth -= 1,
            b';' if depth == 0 => return (i, true),
            b',' if depth == 0 && !args => return (i, true),
            _ if depth == 0 && !args && last != 0 && line_end_len(bytes, i) > 0 => {
                let next = past(bytes, i);
                if !b"=?:&|+>.!".contains(&last) && !bytes.get(next).is_some_and(|b| b"?:&|+.".contains(b)) {
                    return (i, true);
                }
                i = next;
                continue;
            }
            _ => {}
        }
        match space_len(bytes, i) {
            0 => {
                last = b;
                i += 1;
            }
            space => i += space,
        }
    }
    (stop, stop == bytes.len())
}

/// One of `names` that a string from `from` to `to` says, or begins to where
/// a script puts the rest after a `-` (`"chevron-" + way`).
fn said(bytes: &[u8], from: usize, to: usize, names: &[&'static str]) -> Option<&'static str> {
    (from..to.min(bytes.len())).filter(|at| is_quote(bytes.get(*at))).find_map(|at| {
        let word = run_of(bytes, at + 1, ident_byte);
        let end = at + 1 + word.len();
        let closed = is_quote(bytes.get(end)) || bytes.get(end) == Some(&b'\\');
        if closed {
            if let Some(name) = names.iter().find(|name| name.as_bytes() == word) {
                return Some(*name);
            }
        }
        let goes_on = bytes[end..].starts_with(b"${") || (closed && bytes.get(past(bytes, end + 1)) == Some(&b'+'));
        names.iter().find(|name| goes_on && word.ends_with(b"-") && name.as_bytes().starts_with(word)).copied()
    })
}

/// The expressions one pass looks in for `names`, each part of the page
/// looked in once: one inside another already read is passed over.
struct Looks {
    names: &'static [&'static str],
    read: usize,
}

impl Looks {
    fn over(names: &'static [&'static str]) -> Self {
        Looks { names, read: 0 }
    }

    /// What the expression from `from` says of them, and where it ends when
    /// it was read and its end was seen.
    fn at(&mut self, bytes: &[u8], from: usize, args: bool) -> (Option<&'static str>, Option<usize>) {
        if from < self.read {
            return (None, None);
        }
        let (end, whole) = expr_end(bytes, from, args);
        self.read = if whole { end } else { end - SIGN_LOOK_AGAIN };
        (said(bytes, from, end, self.names), whole.then_some(end))
    }

    /// What the attribute's value from `at` says of them, looked in once too.
    fn value(&mut self, bytes: &[u8], at: usize) -> Option<&'static str> {
        if at < self.read {
            return None;
        }
        let value = value_at(bytes, at);
        let name = value_says(bytes, &value, self);
        self.read = self.read.max(value.to.saturating_sub(if value.to < at + SIGN_LOOK_MOST { 0 } else { SIGN_LOOK_AGAIN }));
        name
    }
}

/// An attribute's value, in the markup or in what a script writes.
struct Value {
    from: usize,
    to: usize,
    /// Where to read on.
    next: usize,
    /// The string it is in ends where it starts (`'name="' + name`): the
    /// rest of the expression, not a value.
    joined: bool,
}

/// The value of an attribute from just past its `=`: its quotes escaped or
/// not, a `${…}` in it kept whole.
fn value_at(bytes: &[u8], at: usize) -> Value {
    let mut i = past_html(bytes, at);
    let escaped = bytes.get(i) == Some(&b'\\') && is_quote(bytes.get(i + 1));
    if escaped {
        i += 1;
    }
    let quote = bytes.get(i).copied().filter(|b| matches!(b, b'"' | b'\''));
    if bytes.get(i) == Some(&b'`') {
        return Value { from: i + 1, to: i + 1, next: i + 1, joined: true };
    }
    if let Some(quote) = quote {
        i += 1;
        // Another quote ends the string only where a `+` goes on from it.
        if is_quote(bytes.get(i)) && (escaped || bytes[i] != quote) && bytes.get(past(bytes, i + 1)) == Some(&b'+') {
            return Value { from: i + 1, to: i + 1, next: i + 1, joined: true };
        }
        let on = past(bytes, i);
        if bytes.get(on) == Some(&b'+') {
            return Value { from: on, to: on, next: on, joined: true };
        }
    }
    let stop = bytes.len().min(at + SIGN_LOOK_MOST);
    let mut j = i;
    while j < stop {
        let b = bytes[j];
        if bytes[j..].starts_with(b"${") {
            j = expr_end(bytes, j + 2, true).0 + 1;
            continue;
        }
        match quote {
            Some(quote) if b == quote && (!escaped || bytes[j - 1] == b'\\') => return Value { from: i, to: if escaped { j - 1 } else { j }, next: j + 1, joined: false },
            None if b.is_ascii_whitespace() || matches!(b, b'>' | b']' | b'"' | b'\'' | b'`' | b'\\') => return Value { from: i, to: j, next: j, joined: false },
            _ => {}
        }
        j += 1;
    }
    let end = j.min(bytes.len());
    Value { from: i, to: end, next: end, joined: false }
}

/// Which of `names` a value is, the whole of it.
fn value_is(bytes: &[u8], value: &Value, names: &[&'static str]) -> Option<&'static str> {
    names.iter().find(|name| !value.joined && name.as_bytes() == &bytes[value.from..value.to]).copied()
}

/// Which of the names looked for a value says: the whole of it, or in what
/// a script puts in it.
fn value_says(bytes: &[u8], value: &Value, looks: &mut Looks) -> Option<&'static str> {
    if value.joined {
        return looks.at(bytes, value.from, false).0;
    }
    value_is(bytes, value, looks.names).or_else(|| said(bytes, value.from.saturating_sub(1), value.to, looks.names))
}

/// A token of kit 3's, by its whole name wherever it is said (`var(…)`,
/// `getPropertyValue("--u-merged")`), or one a script puts together that may
/// be (`--u-${tone}`, `"--u-tint-" + tone`), which is not `sure`.
fn token_sign(bytes: &[u8], sure: bool) -> Option<String> {
    let mut from = 0;
    while let Some(at) = bytes[from..].windows(4).position(|said| said == b"--u-").map(|at| from + at) {
        from = at + 4;
        if at > 0 && ident_byte(bytes[at - 1]) {
            continue;
        }
        let name = run_of(bytes, from, ident_byte);
        let end = from + name.len();
        if let Some(token) = KIT3_TOKENS.iter().find(|token| token.as_bytes() == name) {
            return Some(format!("var(--u-{token})"));
        }
        if sure {
            continue;
        }
        let goes_on = bytes[end..].starts_with(b"${") || (is_quote(bytes.get(end)) && bytes.get(past(bytes, end + 1)) == Some(&b'+'));
        if name.starts_with(b"tint-") || (goes_on && KIT3_TOKENS.iter().any(|token| token.as_bytes().starts_with(name))) {
            return Some(format!("--u-{}…", String::from_utf8_lossy(name)));
        }
    }
    None
}

/// A class of kit 3's, as a whole word.
fn class_sign(html: &str) -> Option<String> {
    let bytes = html.as_bytes();
    html.match_indices("u-").filter(|(at, _)| *at == 0 || !ident_byte(bytes[at - 1])).find_map(|(at, _)| {
        let word = run_of(bytes, at, ident_byte);
        KIT3_CLASSES.iter().find(|class| class.as_bytes() == word).map(|class| format!(".{class}"))
    })
}

/// A `<pill-icon>` tag of kit 3's: one named for an icon it adds; or, not
/// `sure`, one a script chooses the name of, or with a tone, kit 3's alone.
fn icon_tag_sign(html: &str, sure: bool) -> Option<String> {
    let mut looks = Looks::over(pill_proto::SIDEBAR_PAGE_KIT_ICONS);
    let mut from = 0;
    while let Some(at) = find_ci(html, "<pill-icon", from) {
        let (sign, next) = icon_tag(html.as_bytes(), at + "<pill-icon".len(), &mut looks, sure);
        if sign.is_some() {
            return sign;
        }
        from = next;
    }
    None
}

/// An icon of kit 3's a script gives to something called an icon
/// (`icon("check")`, `icon: "check"`, what `iconOf(state) {…}` answers,
/// `h("pill-icon", { name: "check" })`), or sets as a `name`.
fn icon_sign(html: &str) -> Option<String> {
    let bytes = html.as_bytes();
    let mut looks = Looks::over(pill_proto::SIDEBAR_PAGE_KIT_ICONS);
    let mut from = 0;
    while let Some(at) = find_ci(html, "icon", from) {
        let end = at + 4 + run_of(bytes, at + 4, js_ident).len();
        from = end;
        let quoted = usize::from(is_quote(bytes.get(end)));
        let mut on = past(bytes, end + quoted);
        if quoted == 0 && bytes[on..].starts_with(b"?.") {
            on = past(bytes, on + 2);
        }
        let start = bytes[..at].iter().rposition(|b| !js_ident(*b)).filter(|_| at > 0);
        let before = start.map(|start| bytes[start]);
        let element = quoted == 1 && end == at + 4 && bytes[..at].ends_with(b"pill-") && at > 5 && is_quote(bytes.get(at - 6));
        let name = match bytes.get(on) {
            Some(b'(') if quoted == 0 => match looks.at(bytes, on + 1, true) {
                // A function of that name: what its body answers.
                (None, Some(close)) if bytes.get(close) == Some(&b')') && bytes.get(past(bytes, close + 1)) == Some(&b'{') => looks.at(bytes, past(bytes, close + 1) + 1, true).0,
                (name, _) => name,
            },
            Some(b',') if element => {
                let (name, close) = looks.at(bytes, on + 1, true);
                if name.is_none() && close.is_some_and(|close| find_in(&bytes[on..close], b"data-tone")) {
                    return Some("<pill-icon data-tone>".to_owned());
                }
                name
            }
            // Not a selector's (`.row-icon:hover`).
            Some(b':') if quoted == 1 || !matches!(before, Some(b'-' | b'.')) => looks.at(bytes, on + 1, false).0,
            Some(b'=') if !matches!(bytes.get(on + 1), Some(b'=' | b'>')) => {
                if is_quote(bytes.get(on + 1)) && bytes[on + 1] != b'`' {
                    looks.value(bytes, on + 1)
                } else {
                    looks.at(bytes, on + 1, false).0
                }
            }
            _ => None,
        };
        if let Some(name) = name {
            return Some(format!("<pill-icon name=\"{name}\">"));
        }
    }
    let mut looks = Looks::over(pill_proto::SIDEBAR_PAGE_KIT_ICONS);
    words(html, "name", ident_byte).find_map(|at| {
        let on = past(bytes, at + 5);
        let sets = is_quote(bytes.get(at + 4)) && bytes.get(on) == Some(&b',') && set_on(html, at).is_some();
        let name = sets.then(|| looks.at(bytes, on + 1, true).0).flatten()?;
        Some(format!("<pill-icon name=\"{name}\">"))
    })
}

fn find_in(bytes: &[u8], word: &[u8]) -> bool {
    bytes.windows(word.len()).any(|said| said == word)
}

/// What `setAttribute("…"` is called on, where the quoted word at `at` is
/// the attribute it names: its name, empty when it has none.
fn set_on(html: &str, at: usize) -> Option<&str> {
    let bytes = html.as_bytes();
    if at == 0 || !is_quote(bytes.get(at - 1)) {
        return None;
    }
    let open = back(bytes, at - 1);
    if open == 0 || bytes[open - 1] != b'(' {
        return None;
    }
    let end = back(bytes, open - 1);
    let start = ["setAttribute", "toggleAttribute"].iter().find(|word| bytes[..end].ends_with(word.as_bytes())).map(|word| end - word.len())?;
    Some(object_before(html, start).map_or("", |(name, _)| name))
}

/// What a `<pill-icon` tag has of kit 3's, from just past the word, and
/// where to look for the next: its quotes read as HTML reads them, so a `>`
/// or a `name=` in another attribute's value is that value's. `sure`: its
/// name alone, written out.
fn icon_tag(bytes: &[u8], from: usize, looks: &mut Looks, sure: bool) -> (Option<String>, usize) {
    if bytes.get(from).is_some_and(|b| ident_byte(*b)) {
        return (None, from);
    }
    let toned = || Some("<pill-icon data-tone>".to_owned());
    let stop = bytes.len().min(from + SIGN_LOOK_MOST);
    let parts = |b: u8| b.is_ascii_whitespace() || matches!(b, b'=' | b'/' | b'"' | b'\'' | b'`' | b'\\' | b'+' | b'(' | b')' | b'$');
    let mut i = from;
    while i < stop {
        if bytes[i] == b'>' {
            return (None, i + 1);
        }
        if bytes[i..].starts_with(b"${") {
            let end = expr_end(bytes, i + 2, true).0;
            if !sure && find_in(&bytes[i..end], b"data-tone") {
                return (toned(), end);
            }
            i = end + 1;
            continue;
        }
        if parts(bytes[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < stop && bytes[i] != b'>' && !parts(bytes[i]) {
            i += 1;
        }
        let name = &bytes[start..i];
        if !sure && name.eq_ignore_ascii_case(b"data-tone") {
            return (toned(), i);
        }
        let eq = past_html(bytes, i);
        if bytes.get(eq) == Some(&b'=') {
            let value = value_at(bytes, eq + 1);
            if name.eq_ignore_ascii_case(b"name") {
                let icon = if sure { value_is(bytes, &value, looks.names) } else { value_says(bytes, &value, looks) };
                if let Some(icon) = icon {
                    return (Some(format!("<pill-icon name=\"{icon}\">")), value.next);
                }
            }
            i = value.next;
        }
    }
    (None, if stop == bytes.len() { stop } else { stop - SIGN_LOOK_AGAIN })
}

/// A state said as kit 3 says it: `data-tint` or `data-spin`; `data-tone`
/// with a tone kit 3 adds; or any tone on an icon a script makes
/// (`const i = document.createElement("pill-icon")`, then `i`'s, close by).
fn tone_sign(html: &str) -> Option<String> {
    let bytes = html.as_bytes();
    if let Some(word) = ["data-tint", "data-spin"].into_iter().find(|word| words(html, word, ident_byte).next().is_some()) {
        return Some(word.to_owned());
    }
    // The names scripts give the icons they make, and where, in order.
    let made: Vec<(&[u8], usize)> = words(html, "pill-icon", ident_byte)
        .filter(|at| *at > 0 && is_quote(bytes.get(at - 1)) && is_quote(bytes.get(at + "pill-icon".len())))
        .filter_map(|at| {
            let least = at.saturating_sub(64);
            let mut start = at - 1;
            while start > least && (js_ident(bytes[start - 1]) || bytes[start - 1].is_ascii_whitespace() || matches!(bytes[start - 1], b'.' | b'(')) {
                start -= 1;
            }
            assigned_to(bytes, start).map(|name| (name, at))
        })
        .collect();
    let an_icon = |name: &str, at: usize| {
        let before = made.partition_point(|(_, made)| *made < at);
        made[..before].iter().rev().take_while(|(_, made)| at - made < 512).any(|(icon, _)| *icon == name.as_bytes())
    };
    let toned = || Some("<pill-icon data-tone>".to_owned());
    let mut looks = Looks::over(KIT3_TONES);
    for at in words(html, "data-tone", ident_byte) {
        if set_on(html, at).is_some_and(|name| an_icon(name, at)) {
            return toned();
        }
        let end = at + "data-tone".len();
        let quoted = usize::from(is_quote(bytes.get(end)));
        let on = past(bytes, end + quoted);
        let tone = match bytes.get(on) {
            Some(b'=') if quoted == 0 && bytes.get(on + 1) != Some(&b'=') => looks.value(bytes, on + 1),
            Some(b',') if quoted == 1 => looks.at(bytes, on + 1, true).0,
            Some(b':') if quoted == 1 => looks.at(bytes, on + 1, false).0,
            _ => None,
        };
        if let Some(tone) = tone {
            return Some(format!("data-tone=\"{tone}\""));
        }
    }
    let mut looks = Looks::over(KIT3_TONES);
    for at in words(html, "dataset", js_ident) {
        let Some((name, end)) = member_after(html, at + "dataset".len()) else { continue };
        let on = past(bytes, end);
        if matches!(name, "tint" | "spin") {
            return Some(format!("data-{name}"));
        }
        if name != "tone" || bytes.get(on) != Some(&b'=') || bytes.get(on + 1) == Some(&b'=') {
            continue;
        }
        if object_before(html, at).is_some_and(|(name, _)| an_icon(name, at)) {
            return toned();
        }
        if let Some(tone) = looks.at(bytes, on + 1, false).0 {
            return Some(format!("data-tone=\"{tone}\""));
        }
    }
    None
}

/// The name what starts at `at` is assigned to (`const u = pill.ui`).
fn assigned_to(bytes: &[u8], at: usize) -> Option<&[u8]> {
    let eq = back(bytes, at);
    if eq < 2 || bytes[eq - 1] != b'=' || matches!(bytes[eq - 2], b'=' | b'!' | b'<' | b'>') {
        return None;
    }
    let end = back(bytes, eq - 1);
    let start = bytes[..end].iter().rposition(|b| !js_ident(*b)).map_or(0, |at| at + 1);
    Some(&bytes[start..end]).filter(|name| !name.is_empty())
}

/// How the word from `at` to `end` is reached: where the object it is a
/// member of ends, and where what follows starts (`ui.tabs`, `ui?.tabs`,
/// `ui["tabs"]`). None: it stands bare, or is spread.
fn reached(bytes: &[u8], at: usize, end: usize) -> Option<(usize, usize)> {
    let optional = |i: usize| if bytes[..i].ends_with(b"?.") { back(bytes, i - 2) } else { i };
    if at > 0 && is_quote(bytes.get(at - 1)) && bytes.get(end) == bytes.get(at - 1) {
        let (open, close) = (back(bytes, at - 1), past(bytes, end + 1));
        if open == 0 || bytes[open - 1] != b'[' || bytes.get(close) != Some(&b']') {
            return None;
        }
        let object = optional(back(bytes, open - 1));
        let on_one = object > 0 && (js_ident(bytes[object - 1]) || matches!(bytes[object - 1], b')' | b']'));
        return on_one.then_some((object, close + 1));
    }
    let dot = back(bytes, at);
    if dot == 0 || bytes[dot - 1] != b'.' || (dot > 1 && bytes[dot - 2] == b'.') {
        return None;
    }
    let object = if dot > 1 && bytes[dot - 2] == b'?' { dot - 2 } else { dot - 1 };
    Some((back(bytes, object), end))
}

/// Where the name of the object that ends at `end` stands: `ui`, or
/// `x["ui"]`'s.
fn object_at(bytes: &[u8], end: usize) -> (usize, usize) {
    let mut end = end;
    if end > 0 && bytes[end - 1] == b']' {
        end = back(bytes, end - 1);
        if end == 0 || !is_quote(bytes.get(end - 1)) {
            return (end, end);
        }
        end -= 1;
    }
    (bytes[..end].iter().rposition(|b| !js_ident(*b)).map_or(0, |at| at + 1), end)
}

fn object_name(bytes: &[u8], end: usize) -> &[u8] {
    let (start, end) = object_at(bytes, end);
    &bytes[start..end]
}

/// The helpers of kit 3's with names a page may well have of its own.
const PLAIN_HELPERS: &[&str] = &["tabs", "ago"];

/// What scripts take out of an object by its name: `ui`, `menu`, or a helper
/// with a name a page may well have of its own.
#[derive(Clone, Copy, Default)]
struct Taken {
    ui: bool,
    menu: bool,
    helper: Option<&'static str>,
}

/// What `html` takes apart, in `const { ui: { tabs } } = pill`, and in a
/// function's one parameter (`({ tabs }) =>`). One pass, the braces of each
/// matched as they close, so nothing is too long to be seen.
fn taken_apart(html: &str) -> (Taken, Taken) {
    let bytes = html.as_bytes();
    let (mut assigned, mut given) = (Taken::default(), Taken::default());
    let mut open: Vec<(usize, Taken)> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'{' {
            open.push((i, Taken::default()));
        } else if b == b'}' {
            if let Some((start, taken)) = open.pop() {
                let on = past(bytes, i + 1);
                let into = match bytes.get(on) {
                    Some(b'=') if !matches!(bytes.get(on + 1), Some(b'=' | b'>')) => Some(&mut assigned),
                    Some(b')') => {
                        let body = past(bytes, on + 1);
                        let first = back(bytes, start);
                        let alone = first > 0 && bytes[first - 1] == b'(' && (bytes.get(body) == Some(&b'{') || bytes[body..].starts_with(b"=>"));
                        alone.then_some(&mut given)
                    }
                    _ => None,
                };
                for into in into.into_iter().chain(open.last_mut().map(|(_, outer)| outer)) {
                    into.ui |= taken.ui;
                    into.menu |= taken.menu;
                    into.helper = into.helper.or(taken.helper);
                }
            }
        } else if js_ident(b) {
            let word = run_of(bytes, i, js_ident);
            let end = i + word.len();
            let helper = PLAIN_HELPERS.iter().find(|name| name.as_bytes() == word).copied();
            if let Some((_, taken)) = open.last_mut().filter(|_| word == b"ui" || word == b"menu" || helper.is_some()) {
                let quoted = usize::from(i > 0 && is_quote(bytes.get(i - 1)) && bytes.get(end) == bytes.get(i - 1));
                let before = back(bytes, i - quoted);
                let key = matches!(bytes.get(past(bytes, end + quoted)), Some(b',' | b'}' | b':' | b'=')) && !(before > 0 && matches!(bytes[before - 1], b':' | b'=' | b'.'));
                taken.ui |= key && word == b"ui";
                taken.menu |= key && word == b"menu";
                taken.helper = taken.helper.or(helper.filter(|_| key));
            }
            i = end;
            continue;
        }
        i += 1;
    }
    (assigned, given)
}

/// Whether what ends before `at` is called there: `(`, or `?.(`.
fn called(bytes: &[u8], at: usize) -> bool {
    let on = past(bytes, at);
    bytes.get(on) == Some(&b'(') || (bytes[on..].starts_with(b"?.") && bytes.get(past(bytes, on + 2)) == Some(&b'('))
}

/// A helper of kit 3's said as `pill.ui.` and its name, in brackets or with
/// `?.` too.
fn said_helper(html: &str) -> Option<String> {
    let bytes = html.as_bytes();
    let of_pill = |name: &str, at: usize| {
        let (ui, ui_end) = object_at(bytes, reached(bytes, at, at + name.len())?.0);
        let pill = (&bytes[ui..ui_end] == b"ui").then(|| reached(bytes, ui, ui_end)).flatten()?.0;
        (object_name(bytes, pill) == b"pill").then_some(())
    };
    KIT3_HELPERS.iter().find(|name| words(html, name, js_ident).any(|at| of_pill(name, at).is_some())).map(|name| format!("pill.ui.{name}"))
}

/// A helper of kit 3's a page may reach. Five have names no page has by
/// chance: each counts wherever it is said. `tabs` and `ago` are names stock
/// Views give functions of their own, so each counts as `ui`'s (or as what
/// the page named `pill.ui`), taken out of an object, or, where the page
/// hands `ui` on as a value, called on anything, since who took it is not
/// followed.
fn helper_sign(html: &str) -> Option<String> {
    let bytes = html.as_bytes();
    if let Some(name) = KIT3_HELPERS.iter().find(|name| !PLAIN_HELPERS.contains(name) && words(html, name, js_ident).next().is_some()) {
        return Some(format!("pill.ui.{name}"));
    }
    let (assigned, given) = taken_apart(html);
    let mut value = assigned.ui || given.ui;
    let mut named = std::collections::HashSet::from([b"ui".as_slice()]);
    for at in words(html, "ui", js_ident) {
        let Some((object, after)) = reached(bytes, at, at + 2) else { continue };
        if member_after(html, after).is_some() || bytes.get(past(bytes, after)) == Some(&b'[') {
            continue;
        }
        value = true;
        // `const u = window.pill.ui`: from where the whole of it starts, a
        // few links back at most (each `ui` of `ui.1.ui.1.…` looks again).
        let mut start = object - object_name(bytes, object).len();
        for _ in 0..SIGN_LINKS_MOST {
            let Some((_, before)) = object_before(html, start).filter(|(_, before)| *before < start) else { break };
            start = before;
        }
        named.extend(assigned_to(bytes, start));
    }
    if let Some(name) = assigned.helper.or(given.helper.filter(|_| value)) {
        return Some(format!("{{ {name} }}"));
    }
    for name in PLAIN_HELPERS {
        for at in words(html, name, js_ident) {
            let Some((object, after)) = reached(bytes, at, at + name.len()) else { continue };
            if named.contains(object_name(bytes, object)) {
                return Some(format!("pill.ui.{name}"));
            }
            if value && (called(bytes, after) || member_after(html, after).is_some_and(|(by, end)| matches!(by, "call" | "apply" | "bind") && called(bytes, end))) {
                return Some(format!(".{name}("));
            }
        }
    }
    None
}

/// A menu as only kit 3's app opens it: under an `anchor`, or its items
/// parted by `"-"`. An older app refuses the whole call for an element as
/// its anchor (none can be sent to it) and for `"-"` (it is no item), so the
/// button does nothing. A plain `{ x, y, w, h }` it takes and passes over;
/// which one an `anchor` holds is not told here, so any is read as kit 3's.
/// Told where the page calls a `menu` of anything, names `pill.menu` or takes
/// `menu` out of an object, and somewhere says such an `anchor` or such a
/// `"-"`, since the options are often put together before the call. A comment
/// before either hides neither.
fn menu_sign(html: &str) -> Option<String> {
    let bytes = html.as_bytes();
    let comments = comments_of(html);
    let sign = if anchor_said(html, &comments) {
        "pill.menu({ anchor })"
    } else if rule_said(bytes, &comments) {
        "pill.menu([\"-\"])"
    } else {
        return None;
    };
    let asked = words(html, "menu", js_ident).any(|at| reached(bytes, at, at + 4).is_some_and(|(object, after)| object_name(bytes, object) == b"pill" || called(bytes, after)));
    let asks = asked || {
        let (assigned, given) = taken_apart(html);
        assigned.menu || given.menu
    };
    asks.then(|| sign.to_owned())
}

/// Whether a script puts an `anchor` beside `items`
/// (`{ items, anchor: button }`), or in what a `menu(` is given: a page may
/// well have an `anchor` of its own (a launch's date, a chart's
/// `anchor: "middle"`). One pass, as [`taken_apart`]'s.
fn anchor_said(html: &str, comments: &[(usize, usize)]) -> bool {
    #[derive(Default)]
    struct Holds {
        menu: bool,
        items: bool,
        anchor: bool,
    }
    let bytes = html.as_bytes();
    let mut open: Vec<Holds> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'{' {
            let paren = behind(bytes, comments, i);
            let mut of = if paren > 0 && bytes[paren - 1] == b'(' { behind(bytes, comments, paren - 1) } else { 0 };
            if bytes[..of].ends_with(b"?.") {
                of = behind(bytes, comments, of - 2);
            }
            let menu = bytes[..of].ends_with(b"menu") && !(of > 4 && js_ident(bytes[of - 5]));
            open.push(Holds { menu, ..Holds::default() });
        } else if b == b'}' {
            if open.pop().is_some_and(|holds| holds.anchor && (holds.menu || holds.items)) {
                return true;
            }
        } else if js_ident(b) {
            let word = run_of(bytes, i, js_ident);
            let end = i + word.len();
            if let Some(holds) = open.last_mut().filter(|_| word == b"items" || word == b"anchor") {
                let quoted = usize::from(is_quote(bytes.get(i - 1)) && bytes.get(end) == bytes.get(i - 1));
                let key = matches!(bytes[..behind(bytes, comments, i - quoted)].last(), Some(b'{' | b','));
                let on = past(bytes, end + quoted);
                let given = bytes.get(on) == Some(&b':');
                if key && (given || (quoted == 0 && matches!(bytes.get(on), Some(b',' | b'}')))) {
                    if word == b"items" {
                        holds.items = true;
                    } else {
                        holds.anchor |= !given || !is_quote(bytes.get(past(bytes, on + 1)));
                    }
                }
            }
            i = end;
            continue;
        }
        i += 1;
    }
    false
}

/// Whether a script has `"-"` in a list beside what may be a menu's items
/// (`[a, "-", b]`, `[a, late && "-", b]`), never beside words or figures
/// (`["", "-", "n/a"]`), or puts it at the end of one (`push("-")`).
fn rule_said(bytes: &[u8], comments: &[(usize, usize)]) -> bool {
    let quoted = |at: &usize| *at > 0 && bytes[*at] == b'-' && is_quote(bytes.get(at - 1)) && bytes.get(at + 1) == bytes.get(at - 1);
    (0..bytes.len()).filter(quoted).any(|at| {
        let start = behind(bytes, comments, at - 1);
        if start == 0 {
            return false;
        }
        let before = bytes[start - 1];
        let then = past(bytes, at + 2);
        let next = bytes.get(then).copied();
        let after = bytes.get(past(bytes, then + 1));
        let plain = is_quote(after) || after.is_some_and(u8::is_ascii_digit);
        // What is before the `[`, `,` or `(` it follows.
        let on = behind(bytes, comments, start - 1);
        let of = bytes[..on].last();
        let listed = match (before, next) {
            (_, Some(b',')) if plain => false,
            // Not a key (`marks["-"]`).
            (b'[', Some(b']')) => !of.is_some_and(|of| js_ident(*of) || matches!(of, b')' | b']')),
            (b'[', Some(b',')) => true,
            (b',', Some(b',' | b']')) => !is_quote(of),
            (b'&', Some(b',' | b']')) => bytes[..start].ends_with(b"&&"),
            _ => false,
        };
        // After an item (`push({ … }, "-")`), never what a
        // `replace(/ /g, "-")` puts in.
        let put = match (before, next) {
            (b',', Some(b')')) => of == Some(&b'}'),
            (b'(', Some(b',' | b')')) => bytes[..on].ends_with(b"push") || bytes[..on].ends_with(b"unshift"),
            _ => false,
        };
        listed || put
    })
}

/// Every full viewport height in lowercase text: a number of 100 or more
/// (`100`, `100.0`, `100.00`, `120`) right before `vh`, `dvh`, `svh` or
/// `lvh`, a word of its own. Each with its offset and as written. One pass.
fn viewport_heights(lower: &str) -> Vec<(usize, &str)> {
    let bytes = lower.as_bytes();
    let mut out = Vec::new();
    for (at, _) in lower.match_indices("vh") {
        if bytes.get(at + 2).is_some_and(|b| ident_byte(*b)) {
            continue;
        }
        let unit_at = if at > 0 && matches!(bytes[at - 1], b'd' | b's' | b'l') { at - 1 } else { at };
        let mut start = unit_at;
        while start > 0 && unit_at - start < 24 && (bytes[start - 1].is_ascii_digit() || bytes[start - 1] == b'.') {
            start -= 1;
        }
        if start == unit_at || (start > 0 && (ident_byte(bytes[start - 1]) || bytes[start - 1].is_ascii_digit() || bytes[start - 1] == b'.')) {
            continue;
        }
        if lower[start..unit_at].parse::<f64>().is_ok_and(|n| n >= 100.0) {
            out.push((start, &lower[start..at + 2]));
        }
    }
    out
}

/// One CSS declaration: its property, its value with strings blanked, and
/// as written.
fn declaration(found: &mut Found, prop: &str, value: &str, written: &str, at: usize) {
    let prop = unprefixed(prop);
    let trimmed = value.trim().trim_end_matches("!important").trim().to_ascii_lowercase();
    // Families are read as written: `value` has its quoted names blanked.
    let families = written.trim().trim_end_matches("!important").trim().to_ascii_lowercase();
    match prop {
        "box-shadow" | "text-shadow" if trimmed != "none" => found.at("shadow", at, &format!("{prop}: {}", written.trim())),
        "position" if trimmed == "fixed" => found.at("position-fixed", at, "position: fixed"),
        "font-family" if !family_ok(&families) => found.at("font", at, &format!("font-family: {}", written.trim())),
        "font" if !font_shorthand_ok(&families) => found.at("font", at, &format!("font: {}", written.trim())),
        _ => {}
    }
    let radius = prop == "border-radius" || (prop.starts_with("border-") && prop.ends_with("-radius"));
    if radius && !radius_ok(&trimmed) {
        found.at("radius", at, &format!("{prop}: {}", written.trim()));
    }
    // A custom property's value is checked as any other: a page defines no
    // colors of its own.
    if !NAMES_NOT_COLORS.contains(&prop) {
        if let Some((offset, color)) = color_in(value) {
            found.at("raw-color", at + offset, &color);
        }
    }
}

/// Whether the name at `at` (`len` bytes) in a script is the global one: a
/// word of its own (no part of a longer name), reached bare or through the
/// global object (`window.`, `globalThis.`, `self.`, `top.`, `parent.`,
/// `frames.`, `document.`), never as another object's property.
fn global_name(bytes: &[u8], at: usize, len: usize) -> bool {
    let ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'$';
    if bytes.get(at + len).is_some_and(|b| ident(*b)) {
        return false;
    }
    if at == 0 {
        return true;
    }
    let mut i = at;
    while i > 0 && bytes[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    if i == at && ident(bytes[at - 1]) {
        return false;
    }
    if i == 0 || bytes[i - 1] != b'.' {
        return true;
    }
    // Through an object: only the global one.
    let mut j = i - 1;
    while j > 0 && bytes[j - 1].is_ascii_whitespace() {
        j -= 1;
    }
    let end = j;
    while j > 0 && ident(bytes[j - 1]) {
        j -= 1;
    }
    let object = &bytes[j..end];
    let held = j > 0 && bytes[j - 1] == b'.';
    !held && [&b"window"[..], b"globalThis", b"self", b"top", b"parent", b"frames", b"document"].contains(&object)
}

/// The words before a URL in a script that load or call it. An `open(` does
/// too, but Pill's own ([`loads`]), and an `action` that is a name of its own
/// ([`says_load`]).
const LOADS: &[&str] = &["fetch", "websocket", "eventsource", "sendbeacon", "xmlhttprequest", "import(", "importscripts", "src", "href", "url(", "location", "srcset"];

/// Any of [`LOADS`], looked for at once: each address of a script asks.
static LOADS_ANY: LazyLock<Regex> = LazyLock::new(|| Regex::new(&LOADS.iter().map(|word| regex::escape(word)).collect::<Vec<_>>().join("|")).expect("the loading words pattern"));

/// The calls whose string is a selector: an id that reads as hex
/// (`querySelector('#bad')`) is not a color.
const SELECTS: &[&str] = &["queryselector(", "queryselectorall(", "closest(", "matches("];

/// The properties a color literal in a script paints with.
const PAINTS: &[&str] = &["color", "fill", "stroke", "background", "fillstyle", "strokestyle", "bordercolor", "outlinecolor"];

/// A string literal of a script: where it starts, inside its quotes, and its
/// text.
struct Literal<'a> {
    at: usize,
    text: &'a str,
    /// Whether [`read_js`] reads a string there too, and not what is after a
    /// template inside another.
    sure: bool,
    /// Whether it is in what a template puts in (`${…}`).
    put: bool,
}

/// The string literals of a script, in order: those its quotes make one after
/// the other, in `plain` (its comments and regexes blanked), and those
/// [`read_js`] tells that these pass over, which a template puts in. The first
/// alone see a tag in a template inside another. The app's `literals` reads
/// alike.
fn literals<'a>(text: &'a str, plain: &'a str, module: bool) -> Vec<Literal<'a>> {
    let mut sure: Vec<Literal> = Vec::new();
    let mut puts = 0_usize;
    read_js(text, module, |part, from, to| {
        if part != Part::String {
            return;
        }
        // Only a template has a `${` right past what is told of it, and only
        // what follows one in it starts past a `}`.
        let on = text[to..].starts_with("${");
        if text[..from].ends_with('}') {
            puts -= 1;
        } else {
            sure.push(Literal { at: from, text: &text[from..if on { to + 2 } else { to }], sure: true, put: puts > 0 });
        }
        puts += usize::from(on);
    });
    let mut sure = sure.into_iter().peekable();
    let mut out = Vec::new();
    for (at, text) in quoted(plain) {
        out.extend(std::iter::from_fn(|| sure.next_if(|literal| literal.at < at)));
        let same = sure.next_if(|literal| literal.at == at);
        out.push(Literal { at, text, sure: same.is_some(), put: false });
    }
    out.extend(sure);
    out
}

/// What is between the quotes of `text`, each taken with the next of its kind
/// wherever they stand, and where it starts.
fn quoted(text: &str) -> Vec<(usize, &str)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' || b == b'\'' || b == b'`' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] != b {
                if b != b'`' && bytes[j] == b'\n' {
                    break;
                }
                j += if bytes[j] == b'\\' { escape_len(bytes, j) } else { 1 };
            }
            let end = j.min(bytes.len());
            if text.is_char_boundary(i + 1) && text.is_char_boundary(end) {
                out.push((i + 1, &text[i + 1..end]));
            }
            i = end + 1;
            continue;
        }
        i += 1;
    }
    out
}

/// A string's text as its script reads it, the line ends it is written over
/// (a `\` and the line end after it) left out: they are no part of it. The
/// app's `joinedLines`.
fn joined_lines(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains('\\') {
        return text.into();
    }
    let (mut out, mut from, mut i) = (String::new(), 0, 0);
    while let Some(at) = text[i..].find('\\').map(|at| i + at) {
        let rest = &text[at + 1..];
        let escaped = rest.chars().next().map_or(0, char::len_utf8);
        i = at + 1 + if rest.starts_with("\r\n") { 2 } else { escaped };
        if rest.starts_with(line_end) {
            out.push_str(&text[from..at]);
            from = i;
        }
    }
    out.push_str(&text[from..]);
    out.into()
}

/// A script that sets `position` to `fixed`, its comments blanked: in the CSS
/// it writes, by a style's `position`, or by `setProperty`; at once or as one
/// side of a `?`, `||`, `??` or `&&` within 40 characters, spaces not counted,
/// over however many lines. One that only compares (`position === 'fixed'`)
/// sets nothing, nor does a word `fixed` starts (`'fixed-top'`). Missed, and
/// left so: a choice past a comma (`position = f(a, b) ? 'fixed' : ''`), which
/// could as well be the next key's; a `('fixed')` in brackets; and CSS joined
/// from parts (`'position:' + 'fixed'`). Past a name and a comma, a `:` before
/// any `?` is an object's next key (`{ key: 'position', width: 'fixed' }`), so
/// a choice there is read up to its `?` and then within 40 characters more.
/// Each run of spaces is matched one way alone, so a page is read in linear
/// time. The app's `SETS_FIXED`, kept the same.
static SETS_FIXED: LazyLock<Regex> = LazyLock::new(|| {
    const SPACE: &str = r"[\s\u{FEFF}]*";
    const NOT: &str = r"\s\u{FEFF};,{}=";
    let (quote, fixed) = (r#"["'`]"#, "(?-u:fixed)");
    let whole = format!("{quote}{SPACE}{fixed}{SPACE}{quote}");
    let side = format!(r"(?:[^>{NOT}]|\$\{{)(?:{SPACE}(?:[^{NOT}]|\$\{{|===?|[!<>]=)){{0,40}}{SPACE}[?:|&]{SPACE}{whole}");
    let asks = format!(r"(?:[^>:?{NOT}]|\$\{{)(?:{SPACE}(?:[^:?{NOT}]|\$\{{|===?|[!<>]=)){{0,40}}{SPACE}(?:[|&]|\?(?:(?:{SPACE}(?:[^{NOT}]|\$\{{|===?|[!<>]=)){{0,40}}{SPACE}[?:|&])?){SPACE}{whole}");
    let plain = format!(r"(?:{quote}{SPACE})?{fixed}(?:[^0-9A-Za-z_-]|$)");
    let sets = r"(?:[:=]|\|\|=|\?\?=|&&=)";
    let set = format!(r"{quote}?{SPACE}(?:\]{SPACE})?{sets}{SPACE}(?:{side}|{plain})");
    Regex::new(&format!("(?i)(?-u:position)(?:{set}|{quote}{SPACE},{SPACE}(?:{asks}|{whole}))")).expect("the fixed position pattern")
});

/// The text just before an offset on its line, lowercase, at most `most`
/// bytes back.
fn before(text: &str, at: usize, most: usize) -> String {
    let mut from = at.saturating_sub(most);
    while !text.is_char_boundary(from) {
        from += 1;
    }
    let line = text[from..at].rsplit('\n').next().unwrap_or_default();
    line.to_ascii_lowercase()
}

/// Whether a script's name is over at `c`: a space, one past ASCII too.
fn js_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

/// Whether `c` may be part of a name in a script: any letter past ASCII too
/// (`épill` is no `pill`), and a private name's `#`.
fn in_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '#') || (!c.is_ascii() && !js_space(c))
}

/// What a script says before `at`, the spaces before it left out.
fn upto(text: &str, at: usize) -> &str {
    text[..at].trim_end_matches(js_space)
}

/// The object `said` ends at the dot of (`pill.` or `pill?.`), without that
/// dot: none where it ends in no dot.
fn before_dot(said: &str) -> Option<&str> {
    let object = said.strip_suffix('.')?;
    Some(object.strip_suffix('?').unwrap_or(object).trim_end_matches(js_space))
}

/// Whether `said` ends in the global `pill`: no part of a longer name, and no
/// other object's. The app's `globalPill`.
fn global_pill(said: &str) -> bool {
    let Some(rest) = said.strip_suffix("pill") else { return false };
    if rest.ends_with(in_name) {
        return false;
    }
    let Some(object) = before_dot(rest.trim_end_matches(js_space)) else { return true };
    let held = object.trim_end_matches(in_name);
    matches!(&object[held.len()..], "window" | "globalThis" | "self") && !held.trim_end_matches(js_space).ends_with('.')
}

/// Whether `said` ends in one of `words`, whole and no property's name.
fn ends_in_word(said: &str, words: &[&str]) -> bool {
    words.iter().any(|word| said.strip_suffix(word).is_some_and(|rest| !rest.ends_with(in_name) && !rest.trim_end_matches(js_space).ends_with('.')))
}

/// What stands before a name `said` ends at, the `*` of a generator
/// (`function* pill`) left out.
fn before_star(said: &str) -> &str {
    said.strip_suffix('*').map_or(said, |said| said.trim_end_matches(js_space))
}

/// How far past a scheme is looked for what joins it, in bytes: a page of
/// schemes and comments with no end is read in linear time.
const JOIN_MOST: usize = 256;

/// Where the spaces and comments from `from`, which is past something on its
/// line, end: none if they are still going at `most`, short of the script's
/// own end. `module`: the script is one. The app's `pastGap`.
fn past_gap(text: &str, from: usize, most: usize, module: bool) -> Option<usize> {
    let ended = (most == text.len()).then_some(most);
    let (mut i, mut line_start) = (from, false);
    loop {
        if i >= most {
            return ended;
        }
        let next = most - text[i..most].trim_start_matches(js_space).len();
        line_start |= text[i..next].contains(line_end);
        i = next;
        let end = if text[i..].starts_with("//") || (!module && html_comment(&text[i..], line_start)) {
            text[i..most].find(line_end)
        } else if text[i..].starts_with("/*") {
            let end = text.get(i + 2..most).and_then(|inside| inside.find("*/")).map(|end| end + 4);
            line_start |= end.is_some_and(|end| text[i..i + end].contains(line_end));
            end
        } else if i < most {
            return Some(i);
        } else {
            None
        };
        match end {
            Some(end) => i += end,
            None => return ended,
        }
    }
}

/// Whether `rest` starts by setting what stands before it: `=`, `+=`, `??=`
/// and kin, or the `=>` of what a function takes; never `==`.
fn sets(rest: &str) -> bool {
    let after = ["**", "<<", ">>>", ">>", "&&", "||", "??", "-", "+", "*", "/", "%", "&", "|", "^"].iter().find_map(|op| rest.strip_prefix(op).filter(|after| after.starts_with('='))).unwrap_or(rest);
    after.starts_with('=') && !after.starts_with("==")
}

/// Whether `rest` starts with the `of` of a `for (… of …)`.
fn goes_through(rest: &str) -> bool {
    rest.strip_prefix("of").is_some_and(|after| !after.starts_with(|c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '$')))
}

/// Whether a script has a `pill` of its own, so that `pill.open(` in it may
/// be anything's: one it declares (`const pill`, `function pill`), sets
/// (`pill = …`, `[pill] = …`, `for (pill of …)`) or takes (`(pill) => …`,
/// `catch (pill)`). A `with (…)` may bring one too. One it only hands on
/// (`draw(pill)`, `{ pill }`) is the SDK. The app's `ownPill` answers the
/// same.
fn own_pill(text: &str, module: bool) -> bool {
    if !text.contains("pill") {
        return false;
    }
    let code = blank_js(text, false, module);
    let with = |at: usize| !code[..at].ends_with(in_name) && !upto(&code, at).ends_with('.') && code[at + 4..].trim_start_matches(js_space).starts_with('(');
    if code.match_indices("with").any(|(at, _)| with(at)) {
        return true;
    }
    let ats: Vec<usize> = code.match_indices("pill").map(|(at, _)| at).filter(|at| !code[..*at].ends_with(in_name) && !code[at + 4..].starts_with(in_name)).collect();
    // Worked out once, and only where one is needed.
    let mut nest: Option<Nest> = None;
    // The brackets looked at already: they made nothing of an earlier `pill`.
    let mut seen = std::collections::HashSet::new();
    for at in ats.iter().copied() {
        let said = upto(&code, at);
        // A property's name (`chip.pill`), but not what a spread takes
        // (`...pill`).
        if said.ends_with('.') && !said.ends_with("..") {
            continue;
        }
        if ends_in_word(before_star(said), &["let", "const", "var", "function", "class"]) {
            return true;
        }
        let rest = code[at + 4..].trim_start_matches(js_space);
        if sets(rest) || goes_through(rest) {
            return true;
        }
        if !rest.starts_with([',', ')', ']', '}']) {
            continue;
        }
        let nest = nest.get_or_insert_with(|| nest_of(&code, &ats));
        let mut open = nest.round.get(&at).copied();
        while let Some(bracket) = open.filter(|bracket| seen.insert(*bracket)) {
            let Some(close) = nest.closes.get(&bracket) else { break };
            let next = code[close + 1..].trim_start_matches(js_space);
            if code[bracket..].starts_with('(') {
                // What a function takes, or a `catch`: never what an
                // `if (…) {` asks.
                if next.starts_with("=>") || (next.starts_with('{') && !ends_in_word(upto(&code, bracket), &["if", "while", "for", "await", "switch", "with"])) {
                    return true;
                }
                break;
            }
            // Taken out of a list or an object.
            if (next.starts_with('=') && !next.starts_with("==") && !next.starts_with("=>")) || goes_through(next) {
                return true;
            }
            open = nest.round.get(&bracket).copied();
        }
    }
    false
}

/// The brackets of a script: which closes which, and what is right round each
/// place asked about and each bracket.
#[derive(Default)]
struct Nest {
    closes: std::collections::HashMap<usize, usize>,
    round: std::collections::HashMap<usize, usize>,
}

/// The brackets of `code` (strings and comments blanked), round each of `ats`.
fn nest_of(code: &str, ats: &[usize]) -> Nest {
    let mut nest = Nest::default();
    let mut stack: Vec<usize> = Vec::new();
    let mut ats = ats.iter().copied().peekable();
    for (i, b) in code.bytes().enumerate() {
        let asked = ats.next_if_eq(&i).is_some();
        let opens = matches!(b, b'(' | b'[' | b'{');
        if asked || opens {
            if let Some(round) = stack.last() {
                nest.round.insert(i, *round);
            }
        }
        if opens {
            stack.push(i);
        } else if matches!(b, b')' | b']' | b'}') {
            if let Some(open) = stack.pop() {
                nest.closes.insert(open, i);
            }
        }
    }
    nest
}

/// Whether the `open` at `at` reaches an address itself, as a bare `open(`,
/// `window.open(` and `xhr.open(` do. `pill.open(` does not: it asks Pill to
/// show something, a web page too. Nor does `function open(…)`, which only
/// names one. `code`: the script with its comments blanked, which are no part
/// of what is called; where that has blanked the `open` too (a `/*` in a
/// regular expression), the script as written.
fn opens(text: &str, code: &str, at: usize, own: bool) -> bool {
    let said = upto(if code[at..].starts_with(' ') { text } else { code }, at);
    // Part of a longer name (`reopen(`) is another function's.
    !text[..at].ends_with(in_name) && !ends_in_word(before_star(said), &["function"]) && (own || !before_dot(said).is_some_and(global_pill))
}

/// Whether `said`, lowercase, names what loads or calls an address: one of
/// [`LOADS`], in a longer name too, or a form's `action` or `formaction`, as a
/// whole name alone (`transaction(` and `pill.actions.run(` load none). `cut`:
/// the name it starts in may have started before it. The app's `saysLoad`.
fn says_load(said: &str, cut: bool) -> bool {
    let whole = |at: usize| {
        // What is past it first: a name of many is then read back once.
        if said[at + "action".len()..].starts_with(in_name) {
            return false;
        }
        let before = said[..at].trim_end_matches(in_name);
        matches!(&said[before.len()..at], "" | "form") && !(cut && before.is_empty())
    };
    LOADS_ANY.is_match(said) || said.match_indices("action").any(|(at, _)| whole(at))
}

/// Whether a script loads or calls what is at `at`: one of [`LOADS`] stands
/// just before it on its line, or an `open(` does ([`opens`]), or it is the
/// first thing an `open(` is given, on whatever line. `own`: the page has a
/// `pill` of its own, so none is taken for Pill's. `module`: the script is
/// one. The app's `loads`.
fn loads(text: &str, code: &str, at: usize, own: bool, module: bool) -> bool {
    let said = before(text, at, 80);
    let from = at - said.len();
    if says_load(&said, text[..from].ends_with(in_name)) {
        return true;
    }
    let called = |i: usize| {
        let gap = |i: usize| past_gap(text, i, at, module);
        let next = gap(i + "open".len()).and_then(|i| if text[i..].starts_with("?.") { gap(i + 2) } else { Some(i) });
        next.is_some_and(|i| text[i..].starts_with('('))
    };
    if said.match_indices("open").any(|(i, _)| called(from + i) && opens(text, code, from + i, own)) {
        return true;
    }
    let Some(call) = upto(code, at - 1).strip_suffix('(') else { return false };
    let call = call.trim_end_matches(js_space);
    let call = call.strip_suffix("?.").map_or(call, |call| call.trim_end_matches(js_space));
    let open = call.len().saturating_sub("open".len());
    call.get(open..).is_some_and(|name| name.eq_ignore_ascii_case("open")) && opens(text, code, open, own)
}

/// What a call makes of an address it is given.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Call {
    /// It loads or calls it: one of [`LOADS`], or an `open(` ([`opens`]).
    Loads,
    /// It is one of Pill's own (`pill.open(`), which loads none. A callback it
    /// is given may ([`expression_before`]).
    Pills,
    /// Its name says nothing.
    Other,
}

/// What loads or calls an address of a script from another line than its own.
/// The app's `Calls`.
struct Calls<'a> {
    text: &'a str,
    code: &'a str,
    own: bool,
    module: bool,
    /// The quotes of the addresses, in order.
    ats: Vec<usize>,
    /// The script with its comments, strings and regexes blanked, and its
    /// brackets: worked out once, and only where one is needed.
    nest: Option<(String, Nest)>,
    /// What each call looked at is, by its `(` or its first object's `{`.
    seen: std::collections::HashMap<usize, Call>,
}

impl Calls<'_> {
    /// Whether the address whose quote is at `at` is given to a call that
    /// loads it, wherever in its `(…)`, or one of [`LOADS`] stands just before
    /// it as if the lines its expression is written over were one.
    fn load(&mut self, at: usize) -> bool {
        let (text, module, ats) = (self.text, self.module, &self.ats);
        let (bare, nest) = self.nest.get_or_insert_with(|| {
            let bare = blank_parts(text, module, |_| true);
            let nest = nest_of(&bare, ats);
            (bare, nest)
        });
        let (code, own) = (self.code, self.own);
        let round = nest.round.get(&at).copied();
        let call = round.map_or(Call::Other, |open| {
            *self.seen.entry(open).or_insert_with(|| {
                if bare[open..].starts_with('(') {
                    return call_of(text, code, bare, open, own);
                }
                // An object a call is given first is the call's own
                // (`pill.open({ … })`).
                let given = upto(bare, open).strip_suffix('(').filter(|_| bare[open..].starts_with('{'));
                given.map(|said| call_of(text, code, bare, said.len(), own)).filter(|call| *call == Call::Pills).unwrap_or(Call::Other)
            })
        });
        let paren = round.filter(|open| bare[*open..].starts_with('('));
        call == Call::Loads || says_load(&expression_before(code, at, paren, (call == Call::Pills).then_some(bare.as_str())), false)
    }
}

/// What the call whose `(` is at `paren` is, by the name before it: `a.b` of
/// `a . b ?.(`. `bare`: the script with its comments, strings and regexes
/// blanked.
fn call_of(text: &str, code: &str, bare: &str, paren: usize, own: bool) -> Call {
    let called = upto(bare, paren);
    let called = called.strip_suffix("?.").map_or(called, |called| called.trim_end_matches(js_space));
    // Its name, and what each is reached through.
    let mut names = Vec::new();
    let mut said = Some(called);
    while let Some(name) = said {
        let rest = name.trim_end_matches(in_name);
        names.push(&name[rest.len()..]);
        said = before_dot(rest.trim_end_matches(js_space));
    }
    let open = names[0].eq_ignore_ascii_case("open") && opens(text, code, called.len() - "open".len(), own);
    names.reverse();
    let name = names.join(".").to_ascii_lowercase() + "(";
    if open || says_load(&name, false) {
        return Call::Loads;
    }
    let of_page = usize::from(matches!(names[0], "window" | "globalThis" | "self"));
    if !own && names.len() > of_page + 1 && names[of_page] == "pill" {
        return Call::Pills;
    }
    Call::Other
}

/// The code just before `at`, lowercase, at most 80 bytes back: back over a
/// line's end too where what is before it goes on past it, every run of spaces
/// as one. A `_` stands for the rest of a name it starts in. `paren`: the `(`
/// `at` is right in, if it is in one. `pills`: `at` is right in what a call of
/// Pill's own is given, whose word it is but for what a callback does with it
/// (`() => img.src = …`) and what it is set to on the way (`img.src = …`): that
/// alone, then, and the script with its comments, strings and regexes blanked.
/// The app's `expressionBefore`.
fn expression_before(code: &str, at: usize, paren: Option<usize>, pills: Option<&str>) -> String {
    let bytes = code.as_bytes();
    let (mut said, mut i, mut left) = (Vec::new(), at, 80_usize);
    // In a call of Pill's own: the brackets closed and not yet opened, and
    // where in `said` what is set starts.
    let (mut closed, mut set) = (0_usize, None);
    let mut callback = false;
    while left > 0 && i > 0 {
        let from = back(bytes, i);
        if from < i {
            let last = from.checked_sub(1).map_or(b' ', |last| bytes[last]);
            let goes_on = b"(=?:&|+>.!".contains(&last) || b"(=?:&|+.".contains(&bytes[i]) || (last == b',' && paren.is_some_and(|open| open < from)) || code[..from].ends_with("${");
            if !goes_on && code[from..i].contains(line_end) {
                break;
            }
            said.push(' ');
            left -= 1;
            i = from;
            continue;
        }
        if let Some(bare) = pills.map(str::as_bytes) {
            match bare[i - 1] {
                b')' | b']' | b'}' => closed += 1,
                // What it is given starts here.
                b'(' | b'[' | b'{' | b',' if closed == 0 => break,
                b'(' | b'[' | b'{' => closed -= 1,
                b'>' if closed == 0 && bare[..i].ends_with(b"=>") => {
                    callback = true;
                    break;
                }
                b'=' if closed == 0 && set.is_none() && !b"=>".contains(bare.get(i).unwrap_or(&b' ')) && !(i > 1 && b"=!<>".contains(&bare[i - 2])) => set = Some(said.len()),
                _ => {}
            }
        }
        let Some(c) = code[..i].chars().next_back().filter(|c| c.len_utf8() <= left) else { break };
        said.push(c.to_ascii_lowercase());
        left -= c.len_utf8();
        i -= c.len_utf8();
    }
    if code[..i].ends_with(in_name) {
        said.push('_');
    }
    let from = if pills.is_none() || callback { 0 } else { set.unwrap_or(said.len()) };
    said[from..].iter().rev().collect()
}

/// Whether a literal is a scheme and nothing after it, and nothing is joined
/// to it in the script from `from` (`url.protocol === "https:"`): it names no
/// address. One whose spaces and comments go on past [`JOIN_MOST`] is taken
/// for joined. `module`: the script is one. The app's `bareScheme`.
fn bare_scheme(value: &str, text: &str, from: usize, module: bool) -> bool {
    if !value.eq_ignore_ascii_case("https:") && !value.eq_ignore_ascii_case("http:") {
        return false;
    }
    if text.get(from..).is_none() {
        return true;
    }
    let mut most = (from + JOIN_MOST).min(text.len());
    while !text.is_char_boundary(most) {
        most -= 1;
    }
    let Some(next) = past_gap(text, from, most, module) else { return false };
    let rest = &text[next..];
    let Some(member) = rest.strip_prefix("?.").or_else(|| rest.strip_prefix('.')) else { return !rest.starts_with('+') };
    let Some(name) = past_gap(text, text.len() - member.len(), most, module) else { return false };
    !text[name..].strip_prefix("concat").is_some_and(|after| !after.starts_with(in_name))
}

/// A script: what it runs, loads and paints. `own`: the page has a `pill` of
/// its own ([`own_pill`]). `module`: this script is one.
fn script(found: &mut Found, text: &str, base: usize, own: bool, module: bool) {
    let bytes = text.as_bytes();
    let lower = text.to_ascii_lowercase();
    // `eval` itself, however reached (`eval(`, `(0, eval)(`, `window.eval`),
    // and the `Function` constructor, with `new` or without.
    for (at, _) in text.match_indices("eval") {
        if global_name(bytes, at, 4) {
            found.at("eval", base + at, "eval");
        }
    }
    // A timer given a string runs it as code (`setTimeout("go()", 10)`).
    for timer in ["setTimeout", "setInterval"] {
        for (at, _) in text.match_indices(timer) {
            let boundary = at == 0 || !(bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_' || bytes[at - 1] == b'$');
            let call = text[at + timer.len()..].trim_start();
            if boundary && call.strip_prefix('(').is_some_and(|args| args.trim_start().starts_with(['"', '\'', '`'])) {
                found.at("eval", base + at, timer);
            }
        }
    }
    for (at, _) in text.match_indices("Function") {
        if global_name(bytes, at, "Function".len()) && text[at + "Function".len()..].trim_start().starts_with('(') {
            found.at("eval", base + at, "Function(");
        }
    }
    for gradient in ["createlineargradient(", "createradialgradient(", "createconicgradient(", "linear-gradient(", "radial-gradient(", "conic-gradient("] {
        for (at, _) in lower.match_indices(gradient) {
            found.at("gradient", base + at, gradient.trim_end_matches('('));
        }
    }
    for shadow in ["boxshadow", "textshadow", "box-shadow", "text-shadow"] {
        for (at, _) in lower.match_indices(shadow) {
            let rest = lower[at + shadow.len()..].trim_start().trim_start_matches(['=', ':']).trim_start().trim_start_matches(['"', '\'', '`']);
            if !rest.starts_with("none") {
                found.at("shadow", base + at, shadow);
            }
        }
    }
    for shadow in ["shadowblur", "shadowcolor", "drop-shadow("] {
        for (at, _) in lower.match_indices(shadow) {
            found.at("shadow", base + at, shadow);
        }
    }
    for (at, written) in viewport_heights(&lower) {
        found.at("viewport-height", base + at, written);
    }
    // A page that sends itself elsewhere, or loads itself again: the
    // global `location` (or `window.`, `document.`, `self.` one) set, a
    // part of it that navigates set, or told to reload, assign or replace.
    for (at, _) in text.match_indices("location") {
        if !global_name(bytes, at, "location".len()) {
            continue;
        }
        // A name of the script's own (`let location = …`), as the app's
        // lint's `ownLocation` reads it.
        let declared = text[..at].trim_end();
        let word = declared.rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$')).next().unwrap_or_default();
        if matches!(word, "let" | "const" | "var") {
            continue;
        }
        let rest = text[at + "location".len()..].trim_start();
        let assigned = |rest: &str| rest.starts_with('=') && !rest.starts_with("==") && !rest.starts_with("=>");
        if assigned(rest) {
            found.at("external-url", base + at, "location =");
            continue;
        }
        let Some(member) = rest.strip_prefix('.') else { continue };
        let member = member.trim_start();
        let len = member.bytes().take_while(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'$').count();
        let (name, after) = (&member[..len], member[len..].trim_start());
        let moves = match name {
            "href" | "search" | "pathname" | "host" | "hostname" | "port" | "protocol" => assigned(after),
            "reload" | "assign" | "replace" => after.starts_with('('),
            _ => false,
        };
        if moves {
            found.at("external-url", base + at, &format!("location.{name}"));
        }
    }
    for (at, written) in clipboard_api(text) {
        found.at("clipboard-api", base + at, written);
    }
    // The styles it writes use the kit's tokens too.
    let code = blank_js(text, true, module);
    kit_tokens(found, &code, |at| base + at);
    // One only said in a comment fixes nothing.
    for set in SETS_FIXED.find_iter(&code) {
        found.at("position-fixed", base + set.start(), set.as_str());
    }
    for (at, _) in lower.match_indices("createelement(") {
        let rest = lower[at + "createelement(".len()..].trim_start().trim_start_matches(['"', '\'', '`']);
        if rest.starts_with("h1") && !rest[2..].starts_with(|c: char| c.is_ascii_alphanumeric()) {
            found.at("h1", base + at, "createElement('h1')");
        }
    }
    let plain = blank_parts(text, module, |part| part != Part::String);
    let literals = literals(text, &plain, module);
    let ats = literals.iter().filter(|literal| literal.sure && external(&joined_lines(literal.text))).map(|literal| literal.at - 1).collect();
    let mut calls = Calls { text, code: &code, own, module, ats, nest: None, seen: std::collections::HashMap::new() };
    for Literal { at, text: literal, sure, put } in literals {
        // A URL the script loads or calls.
        let address = joined_lines(literal);
        let address = address.trim();
        if external(address) && !bare_scheme(address, text, at + literal.len() + 1, module) && (loads(text, &code, at, own, module) || (sure && calls.load(at - 1))) {
            found.at("external-url", base + at, address);
        }
        // The rules on what it writes read the template it is put in.
        if put {
            continue;
        }
        let value = literal.trim();
        let lower_value = value.to_ascii_lowercase();
        if lower_value.starts_with("<h1") {
            found.at("h1", base + at, "<h1>");
        }
        if lower_value.contains("@font-face") {
            found.at("font", base + at, "@font-face");
        }
        // A color literal: one that is a color whole (never a selector's
        // id, `querySelector('#bad')`), or one a paint property is set to.
        let selector = || {
            let said = before(text, at, 40);
            let call = said.trim_end_matches(['"', '\'', '`']).trim_end();
            SELECTS.iter().any(|name| call.ends_with(name))
        };
        let whole = value.starts_with('#') && color_in(value).is_some_and(|(o, c)| o == 0 && c.len() == value.len()) && !selector();
        let function = COLOR_FUNCTIONS.iter().any(|f| lower_value.starts_with(f));
        let named = named_color(&lower_value) && PAINTS.iter().any(|p| before(text, at, 40).replace(['-', '_'], "").contains(p));
        if whole || function || named {
            found.at("raw-color", base + at, value);
        }
        // A radius the script sets.
        let set = before(text, at, 30).replace('-', "");
        if set.contains("borderradius") && !radius_ok(&lower_value) {
            found.at("radius", base + at, value);
        }
        if set.contains("fontfamily") && !script_family_ok(&lower_value) {
            found.at("font", base + at, value);
        }
    }
}

/// `navigator.clipboard`'s own methods reached through `navigator`
/// (`window.navigator` too, with `?.` or not): where each starts, and as
/// written. The app's `CLIPBOARD_API` reads the same.
fn clipboard_api(text: &str) -> Vec<(usize, &str)> {
    let ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'$';
    // `?.` or `.`, with any space around it: what follows it.
    let dot = |rest: &str| -> Option<usize> {
        let trimmed = rest.trim_start();
        let after = trimmed.strip_prefix('?').unwrap_or(trimmed);
        let after = after.strip_prefix('.')?;
        Some(rest.len() - after.trim_start().len())
    };
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    for (at, _) in text.match_indices("navigator") {
        if at > 0 && ident(bytes[at - 1]) {
            continue;
        }
        let mut i = at + "navigator".len();
        let Some(step) = dot(&text[i..]) else { continue };
        i += step;
        if !text[i..].starts_with("clipboard") {
            continue;
        }
        i += "clipboard".len();
        let Some(step) = dot(&text[i..]) else { continue };
        i += step;
        let len = text[i..].bytes().take_while(|b| ident(*b)).count();
        if matches!(&text[i..i + len], "writeText" | "readText" | "write" | "read") {
            out.push((at, &text[at..i + len]));
        }
    }
    out
}

/// The words an expression follows, so that a `/` after one opens a regex, and
/// those a name or a pattern does, so that a `{` after one opens no block. An
/// `of` is such a word in a `for (…)` alone, and an `await` and a `yield` where
/// they are no names ([`Words`]).
const BEFORE_REGEX: &[&str] = &["case", "const", "default", "delete", "do", "else", "extends", "in", "instanceof", "let", "new", "return", "throw", "typeof", "var", "void"];

/// Which words are an operator here and no name: an `await` in an `async`
/// function, a `yield` in a generator. In a module every `await` is one.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Words {
    awaits: bool,
    yields: bool,
}

/// What the word that came last says of what follows it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Said {
    /// Nothing, or what came last is no word.
    Nothing,
    /// Its `(…)` is no value: `if (a) /b/.test(c)`.
    Head,
    /// A `for`, whose `(…)` is none either, and may have an `of`.
    For,
    /// A `return` or a `yield`, which a line's end ends: a `{` on the next
    /// line opens a block.
    Ends,
    /// A `default`, after which a function or a class is declared.
    Default,
    /// A `=>`.
    Arrow,
    /// An `async` on this line, which a function may follow. `value`: where a
    /// value starts, so that the function is one.
    Async { value: bool },
    /// The `(…)` right after one: what an arrow takes, or a call's.
    Called,
    /// A function's head, up to its `{`: a `function`, or the `async` or `*`
    /// of a method, and what follows it.
    Function { words: Words, value: bool },
    /// A `class`, which its name, its `extends` or its `{` is right after.
    Class { value: bool },
}

impl Said {
    /// What it says past a name: an `async` is that of a method, or of an
    /// arrow that takes the name, and the head of a function goes on.
    fn named(self) -> Said {
        match self {
            Said::Async { .. } => Said::Function { words: Words { awaits: true, yields: false }, value: false },
            Said::Function { .. } => self,
            _ => Said::Nothing,
        }
    }
}

/// What a `{` opens in a script.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Brace {
    /// An object, or a pattern of one: a value, which a `/` after its `}`
    /// divides.
    Object,
    /// Statements, or the body of a function that is declared: a `/` after its
    /// `}` opens a regex.
    Block,
    /// The body of a function written as a value (`x = function () {}`), which
    /// a `/` after its `}` divides.
    Function,
    /// A class's. `value`: it is written as one too.
    Class { value: bool },
    /// A template's `${`.
    Put,
}

/// A script with its comments blanked and, unless `keep_strings`, what is
/// inside its string literals (`'…'`, `"…"`, `` `…` ``, escapes read)
/// blanked too: the same length, every line break kept, so an offset in
/// it is the same offset in the script. `module`: the script is one. The
/// app's `blankJs` reads alike.
fn blank_js(text: &str, keep_strings: bool, module: bool) -> String {
    blank_parts(text, module, |part| part == Part::Comment || (part == Part::String && !keep_strings))
}

/// The same, with the parts blanked that `blanks` says.
fn blank_parts(text: &str, module: bool, blanks: impl Fn(Part) -> bool) -> String {
    let mut out = Blanked::of(text);
    read_js(text, module, |part, from, to| {
        if blanks(part) {
            out.blank(from, to);
        }
    });
    out.text()
}

/// A `{` or a `${` still open: what it is, and the `asks` and the words around
/// it. `sets`: it is a class's, and past the `=` of a member, so that what comes
/// is a value and no member's name.
struct Open {
    brace: Brace,
    asks: usize,
    words: Words,
    sets: bool,
}

/// Whether a member of an object or a class is named where a script is: right
/// in its `{`, and not in what a class's member is set to. The app's
/// `namesMember`.
fn names_member(braces: &[Open], parens: &[(Said, usize, Words)]) -> bool {
    let body = braces.last().is_some_and(|open| matches!(open.brace, Brace::Object | Brace::Class { .. }) && !open.sets);
    body && parens.last().is_none_or(|round| round.1 < braces.len())
}

/// An arrow whose body is an expression still going: how many brackets are open
/// around it, and the `asks` and the words there.
struct Arrow {
    depth: usize,
    asks: usize,
    words: Words,
}

/// Ends the arrows that `over` says are, the innermost first: the words are
/// those around them again.
fn end_arrows(arrows: &mut Vec<Arrow>, words: &mut Words, over: impl Fn(&Arrow) -> bool) {
    while let Some(arrow) = arrows.last().filter(|arrow| over(arrow)) {
        *words = arrow.words;
        arrows.pop();
    }
}

/// What of a script is no code, as [`read_js`] tells it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Comment,
    /// The inside of a string literal, or of a template up to what it puts in.
    String,
    /// A regex whole, but for its flags.
    Regex,
}

/// One pass over a script that tells `told` each comment, each regex and the
/// inside of each string literal in order, by where it starts and ends. What a
/// template puts in (`${…}`) is code again. No comment or string begins in a
/// regex (`/[/*]/`). `module`: the script is one, and has no HTML-like
/// comments. The app's `readJs`.
fn read_js(text: &str, module: bool, mut told: impl FnMut(Part, usize, usize)) {
    let bytes = text.as_bytes();
    // Whether what came last is a value, which a `/` after it divides; whether
    // it is a `.` or a private name's `#`, so that a word after it is a
    // property's name; and which word it is.
    let (mut value, mut dot, mut said) = (false, false, Said::Nothing);
    // Whether a statement may start here, so that a `{` opens a block and no
    // object; and how many `?` in this `{…}` still wait for their `:`.
    let (mut statement, mut asks) = (true, 0_usize);
    // Each `(` and `[` still open: the word before it, how many `{` are open
    // around it, and the words there. Each `{` and `${` still open.
    let mut parens: Vec<(Said, usize, Words)> = Vec::new();
    let mut braces: Vec<Open> = Vec::new();
    // Each class whose `{` is still to come: whether it is a value, and how
    // many brackets are open around it.
    let mut classes: Vec<(bool, usize)> = Vec::new();
    let mut arrows: Vec<Arrow> = Vec::new();
    let mut words = Words { awaits: module, yields: false };
    // No regex closes before here: its line was read to the end once.
    let mut no_regex = 0;
    let mut open = LeftOpen::default();
    // Whether nothing but spaces and comments came since a line's end, or the
    // script's start.
    let mut line_start = true;
    let mut i = 0;
    while i < bytes.len() {
        let (b, next) = (bytes[i], bytes.get(i + 1).copied());
        let to_line_end = (b == b'/' && next == Some(b'/')) || (!module && matches!(b, b'<' | b'-') && html_comment(&text[i..], line_start));
        if to_line_end || (b == b'/' && next == Some(b'*')) {
            let end = if to_line_end {
                text[i..].find(line_end).map(|end| i + end)
            } else {
                // The `*` that opens it never closes it: `/*/` is still open.
                text[i + 2..].find("*/").map(|end| i + 2 + end + 2)
            };
            let end = end.unwrap_or(bytes.len());
            // One over lines ends a line.
            if !to_line_end && text[i..end].contains(line_end) {
                line_start = true;
                statement |= said == Said::Ends;
                if matches!(said, Said::Async { .. }) {
                    said = Said::Nothing;
                }
            }
            told(Part::Comment, i, end);
            i = end;
            continue;
        }
        let c = if b.is_ascii() { char::from(b) } else { text[i..].chars().next().unwrap_or(' ') };
        if js_space(c) {
            if line_end(c) {
                line_start = true;
                statement |= said == Said::Ends;
                if matches!(said, Said::Async { .. }) {
                    said = Said::Nothing;
                }
            }
            i += c.len_utf8();
            continue;
        }
        // Whether it is past a value on a new line, where a word or a string
        // starts a statement, or a class's next member.
        let past = std::mem::take(&mut line_start) && value && !dot;
        let depth = parens.len() + braces.len();
        let puts_end = b == b'}' && braces.last().is_some_and(|open| open.brace == Brace::Put);
        if matches!(b, b'"' | b'\'' | b'`') || puts_end {
            // A method's name may be a string.
            said = if matches!(b, b'"' | b'\'') { said.named() } else { Said::Nothing };
            if let Some(open) = braces.last_mut().filter(|_| past && matches!(b, b'"' | b'\'')) {
                open.sets = false;
            }
            (dot, statement) = (false, false);
            value = true;
            let from = i + 1;
            if matches!(b, b'"' | b'\'') {
                let (end, closed) = string_end(bytes, i, bytes.len(), &mut open);
                told(Part::String, from, end - usize::from(closed));
                i = end;
                continue;
            }
            if let Some(open) = braces.pop_if(|_| puts_end) {
                end_arrows(&mut arrows, &mut words, |arrow| arrow.depth >= depth);
                (asks, words) = (open.asks, open.words);
            }
            i = from;
            while i < bytes.len() && bytes[i] != b'`' {
                if bytes[i..].starts_with(b"${") {
                    braces.push(Open { brace: Brace::Put, asks: std::mem::take(&mut asks), words, sets: false });
                    value = false;
                    break;
                }
                i += if bytes[i] == b'\\' { escape_len(bytes, i) } else { 1 };
            }
            i = i.min(bytes.len());
            told(Part::String, from, i);
            i += if value { 1 } else { 2 };
            continue;
        }
        if b == b'/' && !value && i >= no_regex {
            match regex_end(text, i) {
                Ok(end) => {
                    told(Part::Regex, i, end);
                    (value, dot, said) = (true, false, Said::Nothing);
                    i = end;
                    continue;
                }
                Err(end) => no_regex = end,
            }
        }
        if js_ident(b) || b >= 0x80 {
            let end = text[i..].find(|c: char| !in_name(c) || c == '#').map_or(bytes.len(), |end| i + end);
            let word = &text[i..end];
            // `for (a of b)` has an `of` past what it sets; any other is a name.
            let of = word == "of" && value && parens.last().is_some_and(|round| round.0 == Said::For && round.1 == braces.len());
            let compares = matches!(word, "in" | "instanceof");
            if past && !compares {
                end_arrows(&mut arrows, &mut words, |arrow| arrow.depth >= depth);
                if let Some(open) = braces.last_mut() {
                    open.sets = false;
                }
            }
            let operator = match word {
                // `for await (…)` is a `for (…)`.
                "await" => module || words.awaits || said == Said::For,
                "yield" => words.yields,
                _ => of || BEFORE_REGEX.contains(&word),
            };
            // Whether a value starts here, and so a function's or a class's is
            // one.
            let starts = !value && (!statement || said == Said::Arrow) && said != Said::Default;
            if let (Said::Class { value }, false) = (said, dot) {
                classes.push((value, depth));
            }
            value = dot || !operator;
            statement = !dot && matches!(word, "do" | "else");
            said = match (word, said) {
                // Its name, a private one too.
                (_, Said::Function { .. }) => said,
                _ if dot || of => Said::Nothing,
                ("function", Said::Async { value }) => Said::Function { words: Words { awaits: true, yields: false }, value },
                ("function", _) => Said::Function { words: Words::default(), value: starts },
                // `async in b` compares a name, but for a method's (`async in() {}`).
                (_, Said::Async { .. }) if compares && !names_member(&braces, &parens) => Said::Nothing,
                (_, Said::Async { .. }) => said.named(),
                ("async", _) => Said::Async { value: starts },
                ("class", _) => Said::Class { value: starts },
                ("if" | "while" | "with", _) => Said::Head,
                ("for", _) | ("await", Said::For) => Said::For,
                ("return", _) => Said::Ends,
                ("yield", _) if operator => Said::Ends,
                ("default", _) => Said::Default,
                _ => Said::Nothing,
            };
            dot = false;
            i = end;
            continue;
        }
        // `a++ / b` divides and `++/a/.lastIndex` does not: as before it.
        if matches!(b, b'+' | b'-') && next == Some(b) {
            said = Said::Nothing;
            i += 2;
            continue;
        }
        if bytes[i..].starts_with(b"...") {
            (value, dot, said, statement) = (false, false, Said::Nothing, false);
            i += 3;
            continue;
        }
        if b == b'?' && next == Some(b'?') {
            (value, dot, said, statement) = (false, false, Said::Nothing, false);
            i += 2;
            continue;
        }
        if b == b'=' && next == Some(b'>') {
            arrows.push(Arrow { depth, asks, words });
            let awaits = said == Said::Called || matches!(said, Said::Function { words, .. } if words.awaits);
            words = Words { awaits, yields: false };
            // Its `{` opens its body.
            (value, dot, said, statement) = (false, false, Said::Arrow, true);
            i += 2;
            continue;
        }
        let in_body = braces.last().is_some_and(|open| matches!(open.brace, Brace::Object | Brace::Class { .. }));
        let member = names_member(&braces, &parens);
        let in_class = member && braces.last().is_some_and(|open| open.brace != Brace::Object);
        let after = match b {
            b'#' => said.named(),
            b'*' => match said {
                // Anywhere but where a member is named, an `async` is a name.
                Said::Async { .. } if !member => Said::Nothing,
                Said::Async { .. } => Said::Function { words: Words { awaits: true, yields: true }, value: false },
                Said::Function { words, value } => Said::Function { words: Words { yields: true, ..words }, value },
                // A method's: in a class (`x` and, on the next line, `*g() {}`),
                // and where nothing is there to multiply.
                _ if in_class || !(value || said == Said::Ends || bytes[..i].ends_with(b"*")) => Said::Function { words: Words { awaits: false, yields: true }, value: false },
                _ => Said::Nothing,
            },
            _ => Said::Nothing,
        };
        let before = std::mem::replace(&mut said, after);
        (value, statement) = match b {
            b'(' => {
                parens.push((before, braces.len(), words));
                // What a function takes is read with its own words.
                if let Said::Function { words: own, .. } = before {
                    words = own;
                }
                (false, false)
            }
            b'[' => {
                parens.push((before.named(), braces.len(), words));
                (false, false)
            }
            b')' | b']' => {
                let closed = parens.pop();
                end_arrows(&mut arrows, &mut words, |arrow| arrow.depth >= depth);
                let (round, _, around) = closed.unwrap_or((Said::Nothing, 0, words));
                words = around;
                // What a function takes, or its name worked out (`[a]() {}`).
                said = if matches!(round, Said::Async { .. }) { Said::Called } else { round.named() };
                let head = b == b')' && matches!(round, Said::Head | Said::For);
                (!head, head)
            }
            b'{' => {
                let around = words;
                while classes.last().is_some_and(|class| class.1 > depth) {
                    classes.pop();
                }
                let mut open = Open { brace: Brace::Block, asks: std::mem::take(&mut asks), words: around, sets: false };
                match before {
                    Said::Function { words: own, value: written } if value => {
                        open.brace = if written { Brace::Function } else { Brace::Block };
                        words = own;
                    }
                    Said::Arrow => open.words = arrows.pop().map_or(around, |arrow| arrow.words),
                    Said::Class { value } => open.brace = Brace::Class { value },
                    _ if value && classes.last().is_some_and(|class| class.1 == depth) => open.brace = Brace::Class { value: classes.pop().is_some_and(|class| class.0) },
                    // A method's body.
                    _ if value && in_body => words = Words::default(),
                    // A block on a new line, past what an arrow gives back.
                    _ if value => {
                        end_arrows(&mut arrows, &mut words, |arrow| arrow.depth >= depth);
                        open.words = words;
                    }
                    _ if statement => {}
                    _ => open.brace = Brace::Object,
                }
                let object = open.brace == Brace::Object;
                braces.push(open);
                (false, !object)
            }
            b'}' => {
                end_arrows(&mut arrows, &mut words, |arrow| arrow.depth >= depth);
                let open = braces.pop().unwrap_or(Open { brace: Brace::Block, asks: 0, words, sets: false });
                (asks, words) = (open.asks, open.words);
                let value = matches!(open.brace, Brace::Object | Brace::Function | Brace::Class { value: true });
                (value, !value)
            }
            b'?' => {
                // `a?.b` asks nothing, and `a?.5:b` does.
                if next != Some(b'.') || bytes.get(i + 2).is_some_and(u8::is_ascii_digit) {
                    asks += 1;
                }
                (false, false)
            }
            // A `?`'s, a property's, or a label's and a `case`'s.
            b':' => {
                end_arrows(&mut arrows, &mut words, |arrow| arrow.depth >= depth && arrow.asks >= asks);
                let asked = asks > 0;
                asks -= usize::from(asked);
                (false, !asked && braces.last().is_none_or(|open| open.brace != Brace::Object))
            }
            b',' | b';' => {
                end_arrows(&mut arrows, &mut words, |arrow| arrow.depth >= depth);
                (false, b == b';')
            }
            b'.' => (true, false),
            _ => (false, false),
        };
        // A `;`, the body of a method or of an arrow, or a private name on a
        // new line: what a member is set to is over.
        if let Some(open) = braces.last_mut() {
            if statement || (b == b'#' && past) {
                open.sets = false;
            } else if b == b'=' && in_class {
                open.sets = true;
            }
        }
        dot = matches!(b, b'.' | b'#');
        i += 1;
    }
}

/// Just past the regex that opens at `at` (its flags are a word after it), or
/// where its line ends when nothing closes it: no regex, then.
fn regex_end(text: &str, at: usize) -> Result<usize, usize> {
    let mut class = false;
    let mut escaped = false;
    for (i, c) in text[at + 1..].char_indices() {
        let i = at + 1 + i;
        match c {
            _ if line_end(c) => return Err(i),
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '[' => class = true,
            ']' => class = false,
            '/' if !class => return Ok(i + 1),
            _ => {}
        }
    }
    Err(text.len())
}

/// Whether an HTML-like comment opens `rest` of a script that is no module,
/// which reads to the line's end as a `//` does: `<!--` anywhere, and `-->`
/// where nothing but spaces and comments is before it on its line. The app's
/// `htmlComment`.
fn html_comment(rest: &str, line_start: bool) -> bool {
    rest.starts_with("<!--") || (line_start && rest.starts_with("-->"))
}

/// Whether `c` ends a line of a script.
fn line_end(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

fn js_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

/// The member a script reaches after `at` (`.name` or `?.name`, spaces
/// round the dot): its name and where it ends.
fn member_after(code: &str, at: usize) -> Option<(&str, usize)> {
    let bytes = code.as_bytes();
    let mut i = at;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if bytes.get(i) == Some(&b'?') && bytes.get(i + 1) == Some(&b'.') {
        i += 1;
    }
    if bytes.get(i) != Some(&b'.') {
        return None;
    }
    i += 1;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    let start = i;
    if !bytes.get(i).is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_' || *b == b'$') {
        return None;
    }
    while i < bytes.len() && js_ident(bytes[i]) {
        i += 1;
    }
    Some((&code[start..i], i))
}

/// The object a name at `at` is reached through (`object.name` or
/// `object?.name`, spaces round the dot): the object's name and where it
/// starts. None: the name stands bare.
fn object_before(code: &str, at: usize) -> Option<(&str, usize)> {
    let bytes = code.as_bytes();
    let mut i = at;
    while i > 0 && bytes[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    if i == 0 || bytes[i - 1] != b'.' {
        return None;
    }
    i -= 1;
    if i > 0 && bytes[i - 1] == b'?' {
        i -= 1;
    }
    while i > 0 && bytes[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    let end = i;
    while i > 0 && js_ident(bytes[i - 1]) {
        i -= 1;
    }
    Some((&code[i..end], i))
}

/// Whether a name at `at` is the global window's own: bare, or reached
/// through `window`, `self` or `globalThis` standing bare.
fn through_global(code: &str, at: usize) -> bool {
    match object_before(code, at) {
        None => true,
        Some((through, start)) => matches!(through, "window" | "self" | "globalThis") && object_before(code, start).is_none(),
    }
}

/// The string literal a call at `open` (its `(`) is handed first, as
/// written in the script: none when its first argument is no plain literal.
fn first_literal(raw: &str, code: &str, from: usize) -> Option<String> {
    let bytes = code.as_bytes();
    let mut i = from;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if bytes.get(i) != Some(&b'(') {
        return None;
    }
    i += 1;
    let raw_bytes = raw.as_bytes();
    while i < raw_bytes.len() && raw_bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    let quote = *raw_bytes.get(i).filter(|b| matches!(b, b'"' | b'\'' | b'`'))?;
    let close = raw[i + 1..].find(quote as char)? + i + 1;
    let literal = &raw[i + 1..close];
    if literal.contains('\\') || literal.contains('\n') || literal.contains("${") {
        return None;
    }
    Some(literal.to_owned())
}

/// A slot's name as the record holds one: `^[a-z][a-z0-9_]{0,31}$`.
fn slot_name(name: &str) -> bool {
    pill_proto::sidebar_page_slot(name).is_ok()
}

/// A run of CSS declarations that draws a dot: a `width` and a `height` of
/// 12px or less, and a round `border-radius`.
fn dot_style(declarations: &str) -> bool {
    let small = |value: &str| {
        let Some(number) = value.strip_suffix("px") else { return false };
        let fine = number.bytes().next().is_some_and(|b| b.is_ascii_digit()) && number.bytes().all(|b| b.is_ascii_digit() || b == b'.') && number.matches('.').count() <= 1;
        fine && number.parse::<f64>().is_ok_and(|n| n > 0.0 && n <= 12.0)
    };
    let (mut width, mut height, mut round) = (false, false, false);
    for declaration in declarations.split(';') {
        let Some((prop, value)) = declaration.split_once(':') else { continue };
        let prop = prop.trim().to_ascii_lowercase();
        let value = value.trim().to_ascii_lowercase();
        let value = value.trim_end_matches("!important").trim();
        match prop.as_str() {
            "width" => width = small(value),
            "height" => height = small(value),
            "border-radius" => round = matches!(value, "50%" | "999px" | "9999px"),
            _ => {}
        }
    }
    width && height && round
}

/// An open `<button>` or `<a href>`: whether it is named by its attributes,
/// by what is in it, and whether an icon is in it.
struct Control {
    name: &'static str,
    at: usize,
    labelled: bool,
    named: bool,
    icon: bool,
}

/// A `<span>`, `<i>` or `<div>` that may be a dot: decided once what
/// follows it is read and the page's own classes are known.
struct DotTag {
    name: String,
    at: usize,
    classes: Vec<String>,
    inline: bool,
    hidden: bool,
    empty: bool,
}

/// What Kit 2's rules gather as the page is read, told once it is all read
/// ([`Kit2::finish`]): a label `for` an input may come after it, a page's
/// own dot class after the dot, a Move control after what drags.
#[derive(Default)]
struct Kit2 {
    controls: Vec<Control>,
    label_depth: usize,
    label_for: std::collections::HashSet<String>,
    inputs: Vec<(usize, String, String)>,
    pending_dot: Option<DotTag>,
    dots: Vec<DotTag>,
    dot_classes: std::collections::HashSet<String>,
    draggables: Vec<usize>,
    move_control: bool,
    dragstarts: Vec<usize>,
    keydown: bool,
}

/// One thing in the markup, in order: a start tag, an end tag, or text.
enum Event<'a> {
    Start { name: String, attrs: Vec<(String, Option<std::borrow::Cow<'a, str>>)>, at: usize },
    End { name: String },
    Text { blank: bool },
}

impl Kit2 {
    /// A markup region: its tags and text, in order.
    fn markup(&mut self, found: &mut Found, text: &str, base: usize) {
        let bytes = text.as_bytes();
        let mut i = 0;
        let mut text_from = 0;
        while i < bytes.len() {
            if bytes[i] != b'<' {
                i += 1;
                continue;
            }
            let next = bytes.get(i + 1).copied();
            let end = match next {
                Some(b) if b.is_ascii_alphabetic() => {
                    self.text(found, &text[text_from..i]);
                    let end = tag_end(text, i).min(bytes.len());
                    let inner = text[i..end].trim_start_matches('<').trim_end_matches('>').trim_end_matches('/');
                    let name_end = inner.find(|c: char| c.is_ascii_whitespace() || c == '/').unwrap_or(inner.len());
                    let name = inner[..name_end].to_ascii_lowercase();
                    let attrs = attributes(&inner[name_end..], 0).into_iter().map(|(attr, value, _)| (attr.to_ascii_lowercase(), value.map(html_unescape))).collect();
                    self.event(found, Event::Start { name, attrs, at: base + i });
                    end
                }
                Some(b'/') if bytes.get(i + 2).is_some_and(u8::is_ascii_alphabetic) => {
                    self.text(found, &text[text_from..i]);
                    let end = text[i..].find('>').map_or(bytes.len(), |e| i + e + 1);
                    let name_end = text[i + 2..end].find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>').map_or(end, |e| i + 2 + e);
                    self.event(found, Event::End { name: text[i + 2..name_end].to_ascii_lowercase() });
                    end
                }
                Some(b'!' | b'?') => {
                    self.text(found, &text[text_from..i]);
                    text[i..].find('>').map_or(bytes.len(), |e| i + e + 1)
                }
                _ => {
                    i += 1;
                    continue;
                }
            };
            i = end.max(i + 1);
            text_from = i.min(bytes.len());
        }
        self.text(found, &text[text_from..]);
    }

    fn text(&mut self, found: &mut Found, text: &str) {
        if !text.is_empty() {
            let blank = html_unescape(text).trim().is_empty();
            self.event(found, Event::Text { blank });
        }
    }

    fn settle_dot(&mut self, empty: bool) {
        if let Some(mut dot) = self.pending_dot.take() {
            dot.empty = empty;
            if dot.empty || dot.hidden {
                self.dots.push(dot);
            }
        }
    }

    /// A control closed (or the page ended): told if it is an icon alone
    /// with no name; what names it names the one round it too.
    fn close_control(&mut self, found: &mut Found) {
        let Some(control) = self.controls.pop() else { return };
        if control.icon && !control.named && !control.labelled {
            found.at("unlabelled-control", control.at, &format!("<{}>", control.name));
        }
        if let Some(outer) = self.controls.last_mut() {
            outer.named |= control.named;
            outer.icon |= control.icon;
        }
    }

    fn event(&mut self, found: &mut Found, event: Event<'_>) {
        match &event {
            Event::Text { blank: true } => return,
            Event::End { name } if self.pending_dot.as_ref().is_some_and(|dot| &dot.name == name) => self.settle_dot(true),
            _ => self.settle_dot(false),
        }
        match event {
            Event::Text { .. } => {
                if let Some(control) = self.controls.last_mut() {
                    control.named = true;
                }
            }
            Event::End { name } => {
                if name == "label" {
                    self.label_depth = self.label_depth.saturating_sub(1);
                } else if self.controls.last().is_some_and(|control| control.name == name) {
                    self.close_control(found);
                }
            }
            Event::Start { name, attrs, at } => {
                let value = |wanted: &str| attrs.iter().find(|(attr, _)| attr == wanted).map(|(_, value)| value.as_deref().unwrap_or_default());
                let said = |wanted: &str| value(wanted).is_some_and(|v| !v.trim().is_empty());
                if let Some(control) = self.controls.last_mut() {
                    if name == "svg" || name == "pill-icon" {
                        control.icon = true;
                    }
                    // A name inside it names it: `aria-label`, `alt` or
                    // `aria-labelledby` on anything, a kit icon's `label`
                    // (its `aria-label`), an SVG's `title`.
                    let inner_name = said("aria-label") || said("alt") || said("aria-labelledby") || (name == "pill-icon" && said("label")) || (name == "svg" && said("title"));
                    if inner_name {
                        control.named = true;
                    }
                }
                if name == "label" {
                    self.label_depth += 1;
                    if let Some(target) = value("for").map(str::trim).filter(|t| !t.is_empty()) {
                        self.label_for.insert(target.to_owned());
                    }
                }
                let labelled = said("aria-label") || said("aria-labelledby") || said("title");
                if name == "button" || (name == "a" && value("href").is_some()) {
                    let name = if name == "button" { "button" } else { "a" };
                    self.controls.push(Control { name, at, labelled, named: false, icon: false });
                }
                let field = match name.as_str() {
                    "input" => !matches!(value("type").unwrap_or_default().trim().to_ascii_lowercase().as_str(), "hidden" | "submit" | "button" | "reset"),
                    "select" | "textarea" => true,
                    _ => false,
                };
                if field && !labelled && !said("placeholder") && self.label_depth == 0 {
                    self.inputs.push((at, name.clone(), value("id").unwrap_or_default().trim().to_owned()));
                }
                // A dot, said by its class or attribute; else perhaps one by
                // how it is drawn.
                let classes: Vec<String> = value("class").unwrap_or_default().split_whitespace().map(str::to_owned).collect();
                let dot_named = classes.iter().any(|class| {
                    let class = class.to_ascii_lowercase();
                    ["status-dot", "dot-indicator", "state-dot"].iter().any(|dot| class.contains(dot))
                });
                if dot_named || value("data-dot").is_some() {
                    found.at("status-dot", at, &format!("<{name}>"));
                } else if matches!(name.as_str(), "span" | "i" | "div") {
                    let inline = value("style").is_some_and(dot_style);
                    let hidden = value("aria-hidden").is_some_and(|v| v.trim().eq_ignore_ascii_case("true"));
                    if inline || !classes.is_empty() {
                        self.pending_dot = Some(DotTag { name: name.clone(), at, classes, inline, hidden, empty: false });
                    }
                }
                if value("draggable").is_some_and(|v| v.trim().eq_ignore_ascii_case("true")) && !said("aria-keyshortcuts") {
                    self.draggables.push(at);
                }
                let moves = value("aria-label").is_some_and(|label| {
                    label.split(|c: char| !c.is_ascii_alphabetic()).any(|word| {
                        let word = word.to_ascii_lowercase();
                        word.starts_with("move") || word.starts_with("reorder")
                    })
                });
                if moves || value("data-move").is_some() {
                    self.move_control = true;
                }
            }
        }
    }

    /// A style block: the page's own classes that draw a dot (a rule whose
    /// selectors are each one class alone).
    fn style(&mut self, text: &str) {
        let css = without_css_comments(text);
        let bytes = css.as_bytes();
        let mut selector_from = 0;
        for (i, b) in bytes.iter().enumerate() {
            match b {
                b'{' => {
                    let body_end = css[i + 1..].find(['{', '}']).map(|e| i + 1 + e);
                    if let Some(end) = body_end.filter(|end| bytes[*end] == b'}') {
                        if dot_style(&css[i + 1..end]) {
                            for selector in css[selector_from..i].split(',') {
                                let selector = selector.trim();
                                let Some(class) = selector.strip_prefix('.') else { continue };
                                let simple = class.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_' || b == b'-')
                                    && class.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
                                if simple {
                                    self.dot_classes.insert(class.to_owned());
                                }
                            }
                        }
                    }
                    selector_from = i + 1;
                }
                b'}' | b';' => selector_from = i + 1,
                _ => {}
            }
        }
    }

    /// A script: what of `window.pill` it reaches, its ports, its ways out
    /// of the frame, and how it drags. `module`: it is one.
    fn script(&mut self, found: &mut Found, raw: &str, base: usize, declared_slots: Option<&[&str]>, module: bool) {
        let code = blank_js(raw, false, module);
        let bytes = code.as_bytes();
        for (at, _) in code.match_indices("pill") {
            // The global `pill`: bare, or `window.pill`, `self.pill`,
            // `globalThis.pill`; never another object's.
            if (at > 0 && js_ident(bytes[at - 1])) || !through_global(&code, at) {
                continue;
            }
            if bytes.get(at + 4).is_some_and(|b| js_ident(*b)) {
                continue;
            }
            let Some((member, end)) = member_after(&code, at + 4) else { continue };
            let Some((_, inner)) = KIT_API.iter().find(|(name, _)| *name == member) else {
                found.at("kit-api", base + at, &format!("pill.{member}"));
                continue;
            };
            if member == "menu" {
                self.move_control = true;
            }
            if member == "call" {
                if let Some(tool) = first_literal(raw, &code, end) {
                    if PORT_ESCAPES.iter().any(|escape| tool.starts_with(escape)) {
                        found.at("port-escape", base + at, &format!("pill.call(\"{tool}\")"));
                    }
                }
                continue;
            }
            if inner.is_empty() {
                continue;
            }
            let Some((method, end)) = member_after(&code, end) else { continue };
            if !inner.contains(&method) || (found.kit < 3 && member == "ui" && KIT3_HELPERS.contains(&method)) {
                found.at("kit-api", base + at, &format!("pill.{member}.{method}"));
                continue;
            }
            if member == "contract" {
                if let Some(slot) = first_literal(raw, &code, end) {
                    let declared = declared_slots.is_none_or(|slots| slots.contains(&slot.as_str()));
                    if !slot_name(&slot) || !declared {
                        found.at("undeclared-port", base + at, &format!("pill.contract.{method}(\"{slot}\")"));
                    }
                }
            }
        }
        // Out of the frame: `parent` or `top` told to post, or the top
        // window reached.
        for (at, _) in code.match_indices("postMessage") {
            if bytes.get(at + "postMessage".len()).is_some_and(|b| js_ident(*b)) {
                continue;
            }
            let Some((object, start)) = object_before(&code, at) else { continue };
            let escapes = match object {
                "parent" => through_global(&code, start),
                "top" => object_before(&code, start).is_none(),
                _ => false,
            };
            if escapes {
                found.at("port-escape", base + start, &format!("{object}.postMessage"));
            }
        }
        for (at, _) in code.match_indices("top") {
            if (at > 0 && js_ident(bytes[at - 1])) || bytes.get(at + 3).is_some_and(|b| js_ident(*b)) {
                continue;
            }
            if let Some((through, start)) = object_before(&code, at) {
                if matches!(through, "window" | "self" | "globalThis") && object_before(&code, start).is_none() {
                    found.at("port-escape", base + at, &format!("{through}.top"));
                }
            }
        }
        let lower = blank_js(raw, true, module).to_ascii_lowercase();
        if lower.contains("keydown") {
            self.keydown = true;
        }
        for (at, _) in lower.match_indices("dragstart") {
            self.dragstarts.push(base + at);
        }
    }

    /// The page read whole: what waited on the rest of it is told.
    fn finish(&mut self, found: &mut Found) {
        self.settle_dot(false);
        while !self.controls.is_empty() {
            self.close_control(found);
        }
        for (at, name, id) in std::mem::take(&mut self.inputs) {
            if id.is_empty() || !self.label_for.contains(&id) {
                found.at("unlabelled-control", at, &format!("<{name}>"));
            }
        }
        for dot in std::mem::take(&mut self.dots) {
            if dot.inline || dot.classes.iter().any(|class| self.dot_classes.contains(class)) {
                found.at("status-dot", dot.at, &format!("<{}>", dot.name));
            }
        }
        if !self.move_control {
            for at in std::mem::take(&mut self.draggables) {
                found.at("drag-only", at, "draggable=\"true\"");
            }
        }
        if !self.keydown {
            for at in std::mem::take(&mut self.dragstarts) {
                found.at("drag-only", at, "dragstart");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(html: &str) -> Vec<&'static str> {
        lint(html).into_iter().map(|issue| issue.rule).collect()
    }

    /// A page as the guide says to write one passes whole.
    const GOOD: &str = r##"<!doctype html>
<html><head><meta charset="utf-8">
<style>
  .u-page { padding: var(--u-gutter); color: var(--u-text); background: transparent; }
  .board { display: grid; gap: 12px; border-radius: var(--u-r); }
  .card { border: 1px solid var(--u-rule); border-radius: 8px; }
  .tag { border-radius: 6px; } .pill { border-radius: 999px; }
  .pill { border-radius: 9999px; font-family: var(--u-mono); }
  .avatar { border-radius: 50%; color: currentColor; box-shadow: none; }
  #add { min-height: 0; }
  h2 { font: inherit; }
</style></head>
<body><main class="u-page">
  <h2>Release board</h2>
  <!-- A comment may say 100vh, #fff, <h1> and an emoji 🚀. -->
  <a href="#open">Open</a>
  <img src="data:image/png;base64,iVBORw0KGgo=" alt="">
  <svg viewBox="0 0 10 10"><path d="M0 0L10 10" stroke="currentColor" fill="none"/></svg>
  <pill-icon name="kanban"></pill-icon>
  <link rel="icon" href="data:image/png;base64,iVBORw0KGgo=">
  <button class="u-btn" data-action="refresh">Refresh</button>
</main>
<script>
  const rows = await pill.call('item.list', {});
  document.querySelector('button').addEventListener('click', () => pill.route.set({ tab: 'prs' }));
  const link = 'https://github.com/pill-tech/pill/pull/1';
  el.style.borderRadius = '12px';
  el.style.position = 'sticky';
  status === 'red' ? 1 : 0;
</script>
</body></html>"##;

    #[test]
    fn a_page_built_with_the_kit_passes() {
        assert_eq!(lint(GOOD), vec![], "{:?}", report(&check(GOOD), 3));
        assert_eq!(report(&Linted::default(), 3), None);
        // Under either kit, and needing no newer one.
        assert_eq!(check_with_slots(GOOD, None, 2), Linted::default());
        assert_eq!((kit_needed(GOOD, 3), kit3_sign(GOOD)), (2, None));
    }

    /// The app's own `ok` and `bad` pages (read by
    /// `sidebar-pages-lint.test.mjs` too): every bad page found under its
    /// rule with a line and a fix, every good page clean. The two linters
    /// are held to one suite; [`kit2_fixtures_are_found_at_the_same_lines`]
    /// and the tests after it read the rest of the file.
    #[test]
    fn the_apps_shared_fixtures_lint_the_same_here() {
        let fixtures: serde_json::Value = serde_json::from_str(include_str!("../../../client/app/test/fixtures/sidebar-pages-lint.json")).unwrap();
        let field = |f: &serde_json::Value, key: &str| f[key].as_str().unwrap_or_else(|| panic!("a fixture's `{key}`: {f}")).to_owned();
        let good = fixtures["ok"].as_array().unwrap();
        assert!(!good.is_empty());
        // Every drift at once, not the first alone.
        let mut drift = Vec::new();
        for f in good {
            let (name, html) = (field(f, "name"), field(f, "html"));
            let found = lint(&html);
            if !found.is_empty() {
                drift.push(format!("{name}: should pass clean, found {found:?}"));
            }
        }
        let mut covered = std::collections::BTreeSet::new();
        for f in fixtures["bad"].as_array().unwrap() {
            let (name, rule, html) = (field(f, "name"), field(f, "rule"), field(f, "html"));
            assert!(RULES.contains(&rule.as_str()), "{name}: `{rule}` is a rule");
            let found = lint(&html);
            match found.iter().find(|issue| issue.rule == rule) {
                Some(it) => {
                    assert!(it.line >= 1, "{name}");
                    assert!(!fix_of(it.rule, pill_proto::SIDEBAR_PAGE_KIT_VERSION).starts_with("see "), "{name}: {rule} says how to fix it");
                }
                None => drift.push(format!("{name}: expected {rule}, found {found:?}")),
            }
            covered.insert(rule);
        }
        assert!(drift.is_empty(), "the hub's lint and the app's fixtures disagree:\n{}", drift.join("\n"));
        // Every rule from before Kit 2 but `size` (2 MiB is not a fixture)
        // has a bad page; Kit 2's and `customize` have lists of their own.
        for rule in RULES[..19].iter().filter(|r| **r != "size") {
            assert!(covered.contains(*rule), "a bad fixture for {rule}");
        }
    }

    #[test]
    fn every_rule_refuses_what_it_names() {
        let cases: &[(&str, &str)] = &[
            ("<style>.a { color: #ff0000; }</style>", "raw-color"),
            ("<style>.a { background: rgb(0, 0, 0); }</style>", "raw-color"),
            ("<style>.a { border-color: hsla(0, 0%, 0%, .5); }</style>", "raw-color"),
            ("<style>.a { color: red; }</style>", "raw-color"),
            ("<style>:root { --brand: #e8590c; }</style>", "raw-color"),
            ("<div style=\"color: white\">x</div>", "raw-color"),
            ("<svg><rect fill=\"#fff\"/></svg>", "raw-color"),
            ("<script>ctx.fillStyle = '#333';</script>", "raw-color"),
            ("<script>const brand = '#bad'; select('#fff');</script>", "raw-color"),
            ("<script>el.style.color = 'orange';</script>", "raw-color"),
            ("<style>.a { box-shadow: 0 1px 2px var(--u-line); }</style>", "shadow"),
            ("<script>el.style.boxShadow = '0 0 4px';</script>", "shadow"),
            ("<script>ctx.shadowBlur = 4;</script>", "shadow"),
            ("<style>.a { background: linear-gradient(var(--a), var(--b)); }</style>", "gradient"),
            ("<style>.a { background-image: radial-gradient(circle, var(--a), var(--b)); }</style>", "gradient"),
            ("<script>const g = ctx.createLinearGradient(0, 0, 1, 1);</script>", "gradient"),
            ("<style>.a { border-radius: 4px; }</style>", "radius"),
            ("<style>.a { border-radius: 10px 24px; }</style>", "radius"),
            ("<style>.a { border-radius: var(--my-radius); }</style>", "radius"),
            ("<style>.a { border-top-left-radius: 4px; }</style>", "radius"),
            ("<script>el.style.borderRadius = '3px';</script>", "radius"),
            ("<style>@font-face { font-family: X; src: url(data:font/woff2;base64,AA); }</style>", "font"),
            ("<style>body { font-family: Inter, sans-serif; }</style>", "font"),
            ("<style>body { font: 600 13px Inter, sans-serif; }</style>", "font"),
            ("<script>window.setTimeout('go()', 10); setInterval(`tick()`, 5);</script>", "eval"),
            ("<base href=\"/\"><main>x</main>", "embed"),
            ("<p>Done &#x2705;</p>", "emoji"),
            ("<title>Done &#x2705;</title><main>x</main>", "emoji"),
            ("<!doctype html>\n<html><head><title>Board</title><meta charset=\"utf-8\"></head><body>\n<!-- soon --></body></html>", "empty"),
            ("<style>body { font: 400 1em/1.4 \"Comic Sans MS\"; }</style>", "font"),
            ("<p>Shipped \u{1F680}</p>", "emoji"),
            ("<button title=\"Done \u{2705}\">x</button>", "emoji"),
            ("<script>toast('Saved \u{1F389}');</script>", "emoji"),
            ("<h1>Release board</h1>", "h1"),
            ("<H1 class=\"x\">Release board</H1>", "h1"),
            ("<script>document.createElement('h1');</script>", "h1"),
            ("<style>.bar { position: fixed; bottom: 0; }</style>", "position-fixed"),
            ("<script>el.style.position = 'fixed';</script>", "position-fixed"),
            ("<style>.a { min-height: 100vh; }</style>", "viewport-height"),
            ("<div style=\"height:100dvh\"></div>", "viewport-height"),
            ("<button onclick=\"go()\">Go</button>", "inline-handler"),
            ("<img src=\"data:,\" onerror=\"x()\">", "inline-handler"),
            ("<a href=\"javascript:void(0)\">x</a>", "inline-handler"),
            ("<script>eval('1+1');</script>", "eval"),
            ("<script>const f = new Function('a', 'return a');</script>", "eval"),
            ("<script src=\"https://cdn.example.com/lib.js\"></script>", "script-src"),
            ("<script src=\"app.js\"></script>", "script-src"),
            ("<svg><script href=\"data:text/javascript,1\"/></svg>", "script-src"),
            ("<link rel=\"stylesheet\" href=\"https://fonts.example.com/css\">", "stylesheet-link"),
            ("<link rel=\"preload stylesheet\" href=\"kit.css\">", "stylesheet-link"),
            ("<link rel=\"icon\" href=\"https://example.com/favicon.ico\">", "external-url"),
            ("<iframe src=\"data:text/html,x\"></iframe>", "embed"),
            ("<object data=\"data:,x\"></object>", "embed"),
            ("<pill-icon name=\"rocket\"></pill-icon>", "icon"),
            ("<meta http-equiv=\"refresh\" content=\"0;url=https://example.com\">", "external-url"),
            ("<script>location.reload();</script>", "external-url"),
            ("<script>window.location.href = '/x';</script>", "external-url"),
            ("<script>location.assign(next);</script>", "external-url"),
            ("<svg><defs><linearGradient id=\"g\"></linearGradient></defs></svg>", "gradient"),
            ("<style>.a { color: var(--u-text, #333); }</style>", "raw-color"),
            ("<svg><rect fill=#fff /></svg>", "raw-color"),
            ("<img src=\"//cdn.example.com/a.png\">", "external-url"),
            ("<img srcset=\"a.png 1x, https://x.example/b.png 2x\">", "external-url"),
            ("<style>.a { background: url(https://example.com/a.png); }</style>", "external-url"),
            ("<style>@import url(data:text/css,a);</style>", "external-url"),
            ("<script>fetch('https://api.example.com/x');</script>", "external-url"),
            ("<script>const ws = new WebSocket(\"wss://example.com/live\");</script>", "external-url"),
            ("<script>xhr.open('GET', 'http://example.com/a');</script>", "external-url"),
            ("<script>img.src = `https://example.com/a.png`;</script>", "external-url"),
            ("<script>navigator.clipboard.writeText(url);</script>", "clipboard-api"),
            ("<script>await window.navigator.clipboard.readText();</script>", "clipboard-api"),
            ("<script>navigator.clipboard?.writeText(url).catch(() => {});</script>", "clipboard-api"),
            ("<script>navigator . clipboard\n  .write([item]);</script>", "clipboard-api"),
            ("<script type=\"application/json\" id=\"pill-customize\">{}</script>", "customize"),
            ("", "empty"),
        ];
        let huge = format!("<main>{}</main>", "x".repeat(pill_proto::SIDEBAR_PAGE_BUNDLE_MOST));
        assert_eq!(rules(&huge), vec!["size"]);
        // Every rule a page can break is one of the canonical twenty-six.
        for (_, rule) in cases {
            assert!(RULES.contains(rule), "{rule}");
        }
        assert_eq!(RULES.len(), 26);
        for rule in RULES {
            for kit in [2, 3] {
                assert_ne!(fix_of(rule, kit), fix_of("no-such-rule", kit), "{rule} says its own fix");
            }
        }
        for (html, rule) in cases {
            let found = rules(html);
            assert!(found.contains(rule), "{html}: wanted {rule}, found {found:?}");
        }
    }

    #[test]
    fn what_only_looks_like_a_problem_passes() {
        for html in [
            // An id selector that reads as hex, and a fragment link.
            "<style>#add { min-height: 0; } #face .x { gap: 8px; }</style><a href=\"#cafe\">x</a>",
            // Names that are colors, where they are names.
            "<style>.a { grid-template-areas: \"red blue\"; animation-name: orange; content: 'white'; }</style>",
            // A token of the page's own, named for a color.
            "<style>.a { color: var(--red-ink); }</style>",
            // A displayed URL, a method call named eval, a word with eval in it.
            "<script>const url = 'https://example.com'; obj.eval(1); retrieval(2); medieval(3);</script>",
            // Relative and data URLs.
            "<img src=\"./a.png\"><img src=\"data:image/svg+xml,%3Csvg%3E\"><style>.a{background:url('data:image/png;base64,AA')}</style>",
            // Radii the kit allows, and a shadow that is none.
            "<style>.a{border-radius:0}.b{border-radius:16px 16px 0 0}.c{border-radius:var(--u-r-s) 8px}.d{text-shadow:none}.e{border-radius:var(--u-r-pill)}</style>",
            // Text that names things.
            "<p>Set position to fixed in the config; height 100 vh; #123 issues.</p>",
            // An `on` word that is no handler attribute.
            "<input name=\"one\" aria-label=\"One\" data-on=\"x\" content=\"onboarding\">",
            // The SDK's own copy, a clipboard of the page's own, and the API named in text.
            "<script>pill.clipboard.write(url); myNavigator.clipboard.writeText(1); navigator.clipboardy.writeText(2); navigator.clipboard.writeTextual(3);</script><p>navigator.clipboard.writeText is refused</p>",
            // The kit's fonts by name, in a list or a `font:` shorthand.
            "<style>.e { font: 600 13px \"Instrument Sans\", sans-serif; } .f { font-family: 'JetBrains Mono', monospace; } h2 { font: inherit; } .g { font: italic bold 12px/30px system-ui; }</style>",
            // An id that reads as hex, where a selector names it (the app's
            // shared fixtures say the same).
            "<script>document.querySelector('#bad').hidden = true; document.querySelectorAll( \"#add\" ); el.closest(`#cafe`); el.matches('#fff');</script>",
        ] {
            assert_eq!(rules(html), Vec::<&str>::new(), "{html}");
        }
    }

    /// The guide teaches `pill.open` for a web page, so its address may be
    /// written in the call; the browser's own ways to open or fetch one stay
    /// refused, beside it on a line too. The app's lint has the same cases.
    #[test]
    fn a_web_page_is_opened_through_pill_and_no_other_way() {
        let page = |js: &str| format!("<main>x</main><script>{js}</script>");
        for js in [
            r#"pill.open({ kind: "url", id: "https://example.com" });"#,
            r#"b.onclick = () => window.pill.open({ kind: 'url', id: 'https://example.com/a?b=1' });"#,
            r#"pill?.open({ kind: "url", id: `https://example.com` });"#,
            // Past the 80 bytes looked back over, whose edge cuts `pill` in two.
            &format!(r#"pill.open({{ kind: "url",{}id: "https://example.com" }});"#, " ".repeat(80 - 26)),
            r#"if (address.protocol === "https:") el.href = address.href; el.href = ["https:", "", "example.com"].join("/");"#,
        ] {
            assert_eq!(rules(&page(js)), Vec::<&str>::new(), "{js}");
        }
        for js in [
            r#"window.open("https://example.com");"#,
            r#"xhr.open("GET", "https://example.com/data");"#,
            r#"spill.open("https://example.com");"#,
            r#"other.pill.open("https://example.com");"#,
            r#"pill.open({ kind: "url", id: here }); window.open("https://example.com");"#,
            r#"xhr.open("GET", there); pill.open({ kind: "url", id: "https://example.com" });"#,
            r#"pill.open(fetch("https://example.com"));"#,
        ] {
            assert_eq!(rules(&page(js)), vec!["external-url"], "{js}");
        }
        // The scheme it is joined from and the address after it: each is told.
        let joined = r#"img.src = "https:" + "//example.com/a.png";"#;
        assert_eq!(rules(&page(joined)), vec!["external-url"; 2], "{joined}");
    }

    #[test]
    fn problems_say_their_line_and_how_to_fix_them() {
        let html = "<!doctype html>\n<style>\n.a { color: #fff; }\n</style>\n<h1>Title</h1>\n";
        let issues = lint(html);
        assert_eq!(issues.iter().map(|i| (i.rule, i.line)).collect::<Vec<_>>(), vec![("raw-color", 3), ("h1", 5)]);
        let told = report(&check(html), 3).unwrap();
        assert!(told.starts_with("the page was not published: 2 lint problems"), "{told}");
        assert!(told.contains("line 3 [raw-color] `#fff`: use the kit's color tokens"), "{told}");
        assert!(told.contains("line 5 [h1]"), "{told}");
        // Many of one kind are told five at a time, and counted.
        let many: String = (0..12).map(|n| format!("<p style=\"color:#00000{}\">x</p>\n", n % 10)).collect();
        let linted = check(&many);
        assert_eq!((linted.issues.len(), linted.total), (5, 12), "five kept, every one counted");
        let told = report(&linted, 3).unwrap();
        assert_eq!(told.matches("[raw-color]").count(), 5, "{told}");
        assert!(told.contains("and 7 more"), "{told}");
        // A page empty or too large is told as a whole.
        for whole in [String::new(), format!("<main>{}</main>", "x".repeat(pill_proto::SIDEBAR_PAGE_BUNDLE_MOST))] {
            let told = report(&check(&whole), 3).unwrap();
            assert!(told.contains("- the page [") && !told.contains("line 1"), "{}", &told[..told.len().min(300)]);
        }
    }

    /// A comment ends at the first of its two ends, however many dashes come
    /// before it, and nowhere else.
    #[test]
    fn a_comment_ends_at_its_first_end() {
        for (comment, rest) in [
            ("<!-->", "-->"), ("<!--->", "-->"), ("<!---->", "x"), ("<!--a-->", "--!>"), ("<!--a--!>", "-->"), ("<!--a--->", "x"), ("<!--a---!>", "x"),
            ("<!--a--!b-->", "x"), ("<!--a--b--c->d-->", "-->"), ("<!--é--é-->", "é"), ("<!-->", ""), ("<!--a--!", ""), ("<!--a--", ""), ("<!--a-", ""), ("<!--", ""),
        ] {
            assert_eq!(comment_end(&format!("{comment}{rest}"), 4), comment.len(), "{comment}{rest}");
        }
    }

    /// Review 1's tokenizer differentials (#9044 P2-1): each one is caught.
    #[test]
    fn what_the_browser_reads_another_way_is_still_caught() {
        let cases: &[(&str, &str)] = &[
            // Tag names end at `/` too.
            ("<script/src=\"https://cdn.example.com/x.js\"></script>", "script-src"),
            ("<iframe/srcdoc=\"x\"></iframe>", "embed"),
            ("<h1/class=x>Title</h1>", "h1"),
            ("<img/src=https://cdn.example.com/a.png>", "external-url"),
            ("<button/onclick=\"go()\">Go</button>", "inline-handler"),
            ("<meta/http-equiv=refresh content=\"0;url=https://example.com\">", "external-url"),
            // Comments end as HTML ends them; raw text ends only at its own end tag.
            ("<!--><h1>Title</h1>", "h1"),
            ("<!---><h1>Title</h1>", "h1"),
            ("<!-- x --!><h1>Title</h1>", "h1"),
            ("<script>let s = '</scriptx>'; eval('1');</script>", "eval"),
            // CSS escapes are read through.
            ("<style>.a { pos\\ition: fixed; }</style>", "position-fixed"),
            ("<style>.a { box-shad\\ow: 0 0 2px var(--u-rule); }</style>", "shadow"),
            ("<style>.a { col\\or: orange; }</style>", "raw-color"),
            ("<style>.a { border-rad\\ius: 3px; }</style>", "radius"),
            ("<style>.a { color: \\6f range; }</style>", "raw-color"),
            // Character references and URL whitespace are read through.
            ("<svg><rect fill=\"&#35;f80\"/></svg>", "raw-color"),
            ("<meta http-equiv=\"&#114;efresh\" content=\"0\">", "external-url"),
            ("<a href=\"java&#115;cript:go()\">x</a>", "inline-handler"),
            ("<a href=\"java\tscript:go()\">x</a>", "inline-handler"),
            ("<img src=\"ht\ntps://example.com/a.png\">", "external-url"),
            ("<img src=\"\\\\cdn.example.com\\a.png\">", "external-url"),
            ("<style>.a { background-image: image-set(\"https://example.com/a.png\" 1x); }</style>", "external-url"),
            // System colors, vendor prefixes, the kit's own tokens.
            ("<style>.a { color: AccentColor; }</style>", "raw-color"),
            ("<style>.a { background: Highlight; }</style>", "raw-color"),
            ("<style>.a { color: LinkText; outline-color: Mark; }</style>", "raw-color"),
            ("<style>.a { -webkit-border-radius: 3px; }</style>", "radius"),
            ("<style>.a { -webkit-box-shadow: 0 1px 2px var(--u-rule); }</style>", "shadow"),
            ("<style>:root { --u-r: 3px; }</style>", "radius"),
            ("<style>:root { --u-sans: Papyrus; }</style>", "font"),
            // Script reaching eval, Function or location another way.
            ("<script>window.eval('1');</script>", "eval"),
            ("<script>(0, eval)('1');</script>", "eval"),
            ("<script>Function('return 1')();</script>", "eval"),
            ("<script>location = 'https://example.com';</script>", "external-url"),
            ("<script>location.search = '?x';</script>", "external-url"),
            // Review 2: Apple WebKit's own colors, and a viewport height
            // written with decimals.
            ("<style>.a { color: -apple-system-orange; }</style>", "raw-color"),
            ("<style>.a { outline-color: -webkit-focus-ring-color; }</style>", "raw-color"),
            ("<style>a { color: -webkit-link; }</style>", "raw-color"),
            ("<style>.a { min-height: 100.0vh; }</style>", "viewport-height"),
            ("<div style=\"height:100.00dvh\"></div>", "viewport-height"),
            ("<style>.a { height: 120svh; }</style>", "viewport-height"),
            ("<script>el.style.height = '100.0lvh';</script>", "viewport-height"),
        ];
        for (html, rule) in cases {
            let found = rules(html);
            assert!(found.contains(rule), "{html}: wanted {rule}, found {found:?}");
        }
        // And what reads alike but is not those passes.
        for html in [
            "<script>obj.location = 2; x.eval(3); const f = Function.prototype; if (a == b) {} const go = (a) => a;</script>",
            "<script>location.hash = 'top';</script>",
            "<style>.a { color: var(--u-text); } .b { container-type: inline-size; }</style>",
            "<style>.a { max-height: 50vh; min-height: 99.5dvh; }</style>",
        ] {
            assert_eq!(rules(html), Vec::<&str>::new(), "{html}");
        }
    }

    /// The app's linter refuses the same addresses and the same system
    /// colors: one list of cases, read by both.
    #[test]
    fn addresses_and_system_colors_are_refused_as_the_app_refuses_them() {
        let fixtures: serde_json::Value = serde_json::from_str(include_str!("../../../client/app/test/fixtures/sidebar-pages-lint.json")).unwrap();
        let has = |html: &str, rule: &str| rules(html).contains(&rule);
        for case in fixtures["urls"].as_array().unwrap() {
            assert_eq!(has(case["html"].as_str().unwrap(), "external-url"), case["refused"].as_bool().unwrap(), "{}", case["name"]);
        }
        for case in fixtures["system_colors"].as_array().unwrap() {
            let value = case["value"].as_str().unwrap();
            assert_eq!(color_in(value).is_some(), case["refused"].as_bool().unwrap(), "{value}");
        }
    }

    /// The app's linter finds `position: fixed` in a script at the same lines:
    /// one list of cases, read by both, none for what only a comment says.
    #[test]
    fn a_position_fixed_in_a_script_is_found_where_the_app_finds_it() {
        let fixtures: serde_json::Value = serde_json::from_str(include_str!("../../../client/app/test/fixtures/sidebar-pages-lint.json")).unwrap();
        for case in fixtures["position"].as_array().unwrap() {
            let found: Vec<u64> = check(case["html"].as_str().unwrap()).issues.iter().filter(|issue| issue.rule == "position-fixed").map(|issue| issue.line as u64).collect();
            let lines: Vec<u64> = case["lines"].as_array().unwrap().iter().map(|line| line.as_u64().unwrap()).collect();
            assert_eq!(found, lines, "{}", case["name"]);
        }
    }

    /// A `=` where an attribute's name starts is part of it, as HTML reads it.
    #[test]
    fn an_attributes_name_may_start_with_an_equals_sign() {
        for (tag, read) in [
            (" =type=module", vec![("=type", Some("module"), 1)]),
            (" = type=module", vec![("=", None, 1), ("type", Some("module"), 3)]),
            (" ==a b", vec![("=", Some("a"), 1), ("b", None, 5)]),
            ("/=\u{e9}=1/", vec![("=\u{e9}", Some("1/"), 1)]),
            (" \u{e9}=1 =", vec![("\u{e9}", Some("1"), 1), ("=", None, 6)]),
            (" / ", vec![]),
        ] {
            assert_eq!(attributes(tag, 0), read, "{tag}");
        }
    }

    /// The app's linter holds a `var()`'s families and a symbol to the same:
    /// one list of cases, read by both.
    #[test]
    fn fonts_and_emoji_are_refused_as_the_app_refuses_them() {
        let fixtures: serde_json::Value = serde_json::from_str(include_str!("../../../client/app/test/fixtures/sidebar-pages-lint.json")).unwrap();
        let has = |html: &str, rule: &str| rules(html).contains(&rule);
        for case in fixtures["fonts"].as_array().unwrap() {
            let (css, refused) = (case["css"].as_str().unwrap(), case["refused"].as_bool().unwrap());
            assert_eq!(has(&format!("<style>.a {{ {css}; }}</style>"), "font"), refused, "{css}");
        }
        for case in fixtures["emoji"].as_array().unwrap() {
            let (text, refused) = (case["text"].as_str().unwrap(), case["refused"].as_bool().unwrap());
            for html in [format!("<p>{text}</p>"), format!("<button title=\"{text}\">x</button>"), format!("<title>{text}</title><main>x</main>")] {
                assert_eq!(has(&html, "emoji"), refused, "{html}");
            }
        }
        for case in fixtures["emoji_escapes"].as_array().unwrap() {
            let (html, refused) = (case["html"].as_str().unwrap(), case["refused"].as_bool().unwrap());
            assert_eq!(has(html, "emoji"), refused, "{html}");
        }
        // And told at the line it is on.
        for case in fixtures["emoji_lines"].as_array().unwrap() {
            let html = case["html"].as_str().unwrap();
            let told: Vec<u64> = check(html).issues.iter().filter(|issue| issue.rule == "emoji").map(|issue| issue.line as u64).collect();
            let wanted: Vec<u64> = case["lines"].as_array().map_or_else(|| vec![&case["line"]], |lines| lines.iter().collect()).into_iter().map(|line| line.as_u64().unwrap()).collect();
            assert_eq!(told, wanted, "{}: {html}", case["name"]);
        }
        // A family a script sets is held to the same; one whose token it puts in is not written whole.
        for (js, refused) in [
            ("el.style.fontFamily = 'var(--u-mono)';", false),
            ("el.style.fontFamily = `var(--u-${face})`;", false),
            ("el.style.fontFamily = `var( --u-${mono ? 'mono' : 'sans'} )`;", false),
            ("el.style.fontFamily = `var(--u-${pick(a, b)}), monospace`;", false),
            ("el.style.fontFamily = `var(--u-m${rest})`;", false),
            ("el.style.fontFamily = `var(--brand), ${x}`;", true),
            ("el.style.fontFamily = `var(--brand-${x})`;", true),
            ("el.style.fontFamily = `var(${x})`;", true),
            ("el.style.fontFamily = `var(--u-${face}), ${x}`;", true),
            ("el.style.fontFamily = `var(--u-${face}), Papyrus`;", true),
            ("el.style.fontFamily = `var(--u-${face}, Papyrus)`;", true),
            ("el.style.fontFamily = `var(--u-sans), var(--brand-${x})`;", true),
            ("el.style.fontFamily = 'var(--brand-font)';", true),
            ("el.style.fontFamily = 'var(--u-sans), Papyrus';", true),
        ] {
            assert_eq!(has(&format!("<script>{js}</script>"), "font"), refused, "{js}");
        }
    }

    /// An emoji is told where it is written, as written: its reference whole,
    /// its selector with it, and its line past other references.
    #[test]
    fn an_emoji_is_told_as_it_is_written() {
        let linted = check("<main>&#169; A &amp; B\n<p>&#9654;&#xFE0F; then \u{1F680}</p>\n&#10003; \u{25B6}&#xFE0F;</main><script>\nlet s = '&#x2705; \u{2714}\u{FE0F}';</script>");
        let told: Vec<(usize, &str)> = linted.issues.iter().map(|issue| (issue.line, issue.found.as_str())).collect();
        // A script's text is never read as HTML: its reference stays words.
        assert_eq!(told, [(2, "&#9654;&#xFE0F;"), (2, "\u{1F680}"), (3, "\u{25B6}&#xFE0F;"), (4, "\u{2714}\u{FE0F}")]);
        assert!(linted.issues.iter().all(|issue| issue.rule == "emoji"));
    }

    /// An escaped one too, once: a style's, its comments' none; a style
    /// attribute's, whether or not one beside it is written as itself; and a
    /// script's, a pair of surrogates as one.
    #[test]
    fn an_escaped_emoji_is_told_once_as_it_is_written() {
        // Two pages: five of a rule are told of each.
        for (html, expected) in [
            (
                "<style>/* \\2705 */\n.a::before { content: \"\u{e9} \\2705 x\\25b6\\FE0F\"; }\n.b::before { content: \"\u{2705}\"; }</style>\n<p style=\"--a:'\\2705'; --b:'\u{1F680}'\">x</p>",
                vec![(2, "\\25b6\\FE0F"), (2, "\\2705"), (3, "\u{2705}"), (4, "\\2705"), (4, "\u{1F680}")],
            ),
            ("<script>// \\u2705\nlet s = '\u{e9}\\u{1F680} \\uD83D\\uDE80\\\\u2705';</script>", vec![(2, "\\uD83D\\uDE80"), (2, "\\u{1F680}")]),
        ] {
            let linted = check(html);
            let mut told: Vec<(usize, &str)> = linted.issues.iter().map(|issue| (issue.line, issue.found.as_str())).collect();
            told.sort_unstable();
            assert_eq!(told, expected);
            assert_eq!(linted.total, expected.len(), "each once");
            assert!(linted.issues.iter().all(|issue| issue.rule == "emoji"));
        }
    }

    /// One in a style's or a script's comment is not told, as itself or
    /// escaped; one drawn past it is, at its own line.
    #[test]
    fn an_emoji_in_a_comment_is_not_told() {
        for (html, expected) in [
            ("<style>/* \u{2705}\n\u{1F680} */\n.a::before { content: \"\u{2705}\"; }</style>", (3, "\u{2705}")),
            ("<script>// \u{2705} \\u2705\n/* \u{1F680}\n\u{25B6}\u{FE0F} */ let s = 'a // \u{1F389}'; // \u{2705}</script>", (3, "\u{1F389}")),
            ("<p style=\"/* \u{2705} \\2705 &#x2705; */\n--a:'/* \u{1F680} */'\">x</p>", (2, "\u{1F680}")),
            ("<script>let u = v.replace(/\\/*$/, '');\nlet w = `${u}\u{1F389}`; /* \u{2705} */</script>", (2, "\u{1F389}")),
        ] {
            let linted = check(html);
            assert_eq!(linted.issues.iter().map(|issue| (issue.line, issue.found.as_str())).collect::<Vec<_>>(), [expected], "{html}");
            assert_eq!(linted.total, 1, "{html}");
        }
    }

    /// A string's text is read with no line end it is written over, each `\`
    /// with what it escapes.
    #[test]
    fn a_string_is_read_as_if_on_one_line() {
        for (text, read) in [
            ("", ""),
            ("a\nb", "a\nb"),
            ("ht\\\ntps:", "https:"),
            ("ht\\\rtps:", "https:"),
            ("ht\\\r\ntps:", "https:"),
            ("ht\\\u{2028}tps:", "https:"),
            ("ht\\\u{2029}tps:", "https:"),
            ("\\\n\\\n//\u{e9}\\\n", "//\u{e9}"),
            // The `\` before this line's end is one that is escaped.
            ("a\\\\\nb", "a\\\\\nb"),
            ("a\\\\\\\nb", "a\\\\b"),
            ("a\\n\\\u{e9}\\", "a\\n\\\u{e9}\\"),
        ] {
            assert_eq!(joined_lines(text), read, "{text:?}");
        }
    }

    /// What is blanked keeps every offset and line break, and only a comment
    /// (or, unless kept, a string's inside) is.
    #[test]
    fn comments_are_blanked_around_strings_and_regexes() {
        for (css, clean) in [
            ("a/*\u{2705}\n'*/b", "a     \n   b"),
            ("'/*a*/'/*b*/", "'/*a*/'     "),
            ("'\\'/*a*/'/*b*/", "'\\'/*a*/'     "),
            ("\\'/*b*/'", "\\'     '"),
            ("'a\n/*b*/", "'a\n     "),
            ("'a\\\r\n/*b*/'", "'a\\\r\n/*b*/'"),
            ("\"a/*", "\"a/*"),
            ("/*/a", "    "),
            ("/**/\\", "    \\"),
            // A line's end an escape takes closes no string; the next one does.
            ("'\\25B6\n/*a*/'/*b*/", "'\\25B6\n/*a*/'     "),
            ("'\\25B6\r\n/*a*/'/*b*/", "'\\25B6\r\n/*a*/'     "),
            ("'\\25B6 \n/*b*/", "'\\25B6 \n     "),
            ("'\\0025B6a\n/*b*/", "'\\0025B6a\n     "),
            ("'\\2", "'\\2"),
        ] {
            assert_eq!(without_css_comments(css), clean, "{css}");
        }
        for (js, kept, blanked) in [
            ("r(/\\/*$/,'a')//b", "r(/\\/*$/,'a')   ", "r(/\\/*$/,' ')   "),
            ("/[/*]/g/*\u{2705}*/", "/[/*]/g       ", "/[/*]/g       "),
            ("a/b/*c*/", "a/b     ", "a/b     "),
            ("(/[\n/*c*/", "(/[\n     ", "(/[\n     "),
            ("`a${b/*c*/}d${`'`}`//e", "`a${b     }d${`'`}`   ", "` ${b     } ${` `}`   "),
            ("'\u{e9}\\", "'\u{e9}\\", "'   "),
            // An object's `}` is divided; a block's, a body's and a label's is not.
            ("a={b:1}/2;'/'//c", "a={b:1}/2;'/'   ", "a={b:1}/2;' '   "),
            ("a=b?{c:{}}/2:{}/2//d", "a=b?{c:{}}/2:{}/2   ", "a=b?{c:{}}/2:{}/2   "),
            ("`${{a:1}/2}`/2//b", "`${{a:1}/2}`/2   ", "`${{a:1}/2}`/2   "),
            ("a??{}/2//b", "a??{}/2   ", "a??{}/2   "),
            ("a?.b;c:{}/'/.d//e", "a?.b;c:{}/'/.d   ", "a?.b;c:{}/'/.d   "),
            ("case a?.5:b:{}/'/.c//d", "case a?.5:b:{}/'/.c   ", "case a?.5:b:{}/'/.c   "),
            ("{}/'/.a//b", "{}/'/.a   ", "{}/'/.a   "),
            ("if(a){}/'/.b//c", "if(a){}/'/.b   ", "if(a){}/'/.b   "),
            ("else{}/'/.b//c", "else{}/'/.b   ", "else{}/'/.b   "),
            ("a=()=>{}\n/'/.b//c", "a=()=>{}\n/'/.b   ", "a=()=>{}\n/'/.b   "),
            ("}}/'/.a//b", "}}/'/.a   ", "}}/'/.a   "),
            // `for await (…)` is a `for (…)`; `await (…)` is a value.
            ("for await(a of b)/'/.c//d", "for await(a of b)/'/.c   ", "for await(a of b)/'/.c   "),
            ("await(a)/2//'", "await(a)/2   ", "await(a)/2   "),
            // A line's end ends a `return`: a `{` after it opens a block.
            ("return\n{}/'/.a//b", "return\n{}/'/.a   ", "return\n{}/'/.a   "),
            ("yield/*\n*/{}/'/.a//b", "yield  \n  {}/'/.a   ", "yield  \n  {}/'/.a   "),
            ("return\u{2028}{}/'/.a//b", "return\u{2028}{}/'/.a   ", "return\u{2028}{}/'/.a   "),
            ("return/**/{a:1}/2//'", "return    {a:1}/2   ", "return    {a:1}/2   "),
            ("return[\n{a:1}/2]//'", "return[\n{a:1}/2]   ", "return[\n{a:1}/2]   "),
            // Any of a script's line ends ends a `//`.
            ("//a\rb//c", "   \rb   ", "   \rb   "),
            ("//a\r\nb//c", "   \r\nb   ", "   \r\nb   "),
            ("//\u{e9}\u{2028}b//c", "    \u{2028}b   ", "    \u{2028}b   "),
            ("//a\u{2029}'b'//c", "   \u{2029}'b'   ", "   \u{2029}' '   "),
            ("return//a\u{2028}{}/'/.b//c", "return   \u{2028}{}/'/.b   ", "return   \u{2028}{}/'/.b   "),
            // So does any of them a `<!--`, and a `-->` that starts a line.
            ("a<!--/*\nb//c", "a      \nb   ", "a      \nb   "),
            ("<!--'\r\nb//c", "     \r\nb   ", "     \r\nb   "),
            ("a\r-->/*\rb//c", "a\r     \rb   ", "a\r     \rb   "),
            ("-->\u{e9}\u{2028}b//c", "     \u{2028}b   ", "     \u{2028}b   "),
            ("a\u{2029}/**/ -->'\u{2029}b//c", "a\u{2029}         \u{2029}b   ", "a\u{2029}         \u{2029}b   "),
            ("a/*\n*/-->b\nc", "a  \n      \nc", "a  \n      \nc"),
            ("a-->b/*c*/", "a-->b     ", "a-->b     "),
            ("a\n'b'-->c/*d*/", "a\n'b'-->c     ", "a\n' '-->c     "),
            ("a\nb-->c/*d*/", "a\nb-->c     ", "a\nb-->c     "),
            ("'<!--'//a", "'<!--'   ", "'    '   "),
            ("(/<!--/)//a", "(/<!--/)   ", "(/<!--/)   "),
            ("`\n-->${\n-->a\n}`//b", "`\n-->${\n    \n}`   ", "`\n   ${\n    \n}`   "),
            ("return<!--a\n{}/'/.b//c", "return     \n{}/'/.b   ", "return     \n{}/'/.b   "),
            // A CRLF is one line end, which an escape takes whole.
            ("'a\\\r\nb/*'//c", "'a\\\r\nb/*'   ", "'   \n   '   "),
            ("\"a\\\r\nb/*\"//c", "\"a\\\r\nb/*\"   ", "\"   \n   \"   "),
            ("'a\\\nb'//c", "'a\\\nb'   ", "'  \n '   "),
            ("'a\\\r\n", "'a\\\r\n", "'   \n"),
            // Any line end but a U+2028 or a U+2029 ends a string left open; these
            // may stand in one that is closed, and end the line of one that is not.
            ("'a\rb//c", "'a\rb   ", "' \rb   "),
            ("\"a\r\nb//c", "\"a\r\nb   ", "\" \r\nb   "),
            ("'a\u{2028}b//c", "'a\u{2028}b   ", "' \u{2028}b   "),
            ("'a\u{2029}b//c\n'/*'//d", "'a\u{2029}b   \n'/*'   ", "' \u{2029}b   \n'  '   "),
            ("'a\u{2028}/*'//c", "'a\u{2028}/*'   ", "'      '   "),
            ("'a\\\u{2029}/*'//c", "'a\\\u{2029}/*'   ", "'       '   "),
            // `of` is a name but where a `for (…)` has one.
            ("a\nof/2//'", "a\nof/2   ", "a\nof/2   "),
            ("for(const{a}of/'/.b);//c", "for(const{a}of/'/.b);   ", "for(const{a}of/'/.b);   "),
            ("for(const of of/'/.b);//c", "for(const of of/'/.b);   ", "for(const of of/'/.b);   "),
            ("for(a=()=>{b\nof/2};;);//'", "for(a=()=>{b\nof/2};;);   ", "for(a=()=>{b\nof/2};;);   "),
            // A private name is a name, whatever word it is.
            ("a.#if(b)/2//'", "a.#if(b)/2   ", "a.#if(b)/2   "),
            ("#return/2//'", "#return/2   ", "#return/2   "),
        ] {
            assert_eq!(blank_js(js, true, false), kept, "{js}");
            assert_eq!(blank_js(js, false, false), blanked, "{js}");
        }
        // A module has no HTML-like comments.
        for js in ["a<!--b", "a\n-->b", "-->b"] {
            assert_eq!(blank_js(js, true, true), js);
        }
    }

    /// The Pull requests View, whole, as its own test in the app lints it
    /// (`pull-requests-view.test.mjs`).
    #[test]
    fn sidebar_page_pull_requests_view_passes() {
        let linted = check_with_slots(include_str!("../../../client/app/demo/views/pull-requests/index.html"), None, 3);
        assert_eq!(linted, Linted::default());
    }

    /// The fixtures the app's linter reads too
    /// (`client/app/test/fixtures/sidebar-pages-lint.json`): the same rule
    /// ids in the same order, each Kit 2 case found under its rule at
    /// exactly the app's line and nowhere else, and each Kit 2 negative
    /// clean of Kit 2's rules.
    #[test]
    fn kit2_fixtures_are_found_at_the_same_lines() {
        let fixtures: serde_json::Value = serde_json::from_str(include_str!("../../../client/app/test/fixtures/sidebar-pages-lint.json")).unwrap();
        let ids: Vec<&str> = fixtures["rules"].as_array().unwrap().iter().map(|rule| rule.as_str().unwrap()).collect();
        assert_eq!(ids, RULES, "the shared fixtures name the same ids, in order");
        let kit2 = &RULES[19..25];
        assert_eq!(kit2, ["kit-api", "undeclared-port", "port-escape", "unlabelled-control", "status-dot", "drag-only"]);
        let slots_of = |case: &serde_json::Value| -> Option<Vec<String>> { case["declaredSlots"].as_array().map(|slots| slots.iter().map(|slot| slot.as_str().unwrap().to_owned()).collect()) };
        let lint_case = |case: &serde_json::Value| {
            let slots = slots_of(case);
            let slots: Option<Vec<&str>> = slots.as_ref().map(|slots| slots.iter().map(String::as_str).collect());
            check_with_slots(case["html"].as_str().unwrap(), slots.as_deref(), 3)
        };
        let cases = fixtures["kit2"].as_array().unwrap();
        for rule in kit2 {
            assert!(cases.iter().filter(|case| case["rule"] == *rule).count() >= 2, "two fixtures for {rule}");
        }
        for case in cases {
            let rule = case["rule"].as_str().unwrap();
            let linted = lint_case(case);
            let lines: Vec<usize> = linted.issues.iter().filter(|issue| issue.rule == rule).map(|issue| issue.line).collect();
            assert_eq!(lines, vec![case["line"].as_u64().unwrap() as usize], "{}: {:?}", case["name"], linted.issues);
            assert!(report(&linted, 3).unwrap().contains(fix_of(rule, 3)), "{}", case["name"]);
        }
        for case in fixtures["kit2_ok"].as_array().unwrap() {
            let linted = lint_case(case);
            let kit2_found: Vec<&Issue> = linted.issues.iter().filter(|issue| kit2.contains(&issue.rule)).collect();
            assert!(kit2_found.is_empty(), "{}: {kit2_found:?}", case["name"]);
        }
        // The page the guide's kit is built on passes Kit 2's rules too, and
        // so does every good fixture.
        for case in fixtures["ok"].as_array().unwrap() {
            let linted = check(case["html"].as_str().unwrap());
            assert!(linted.issues.iter().all(|issue| !kit2.contains(&issue.rule)), "{}: {:?}", case["name"], linted.issues);
        }
    }

    /// Kit 3's cases of the same fixtures: found at the app's line, passed
    /// clean, held to kit 2 where the hub offers no more, and each needing
    /// the kit the app's `kitNeeded` says. Every case from before kit 3
    /// needs none newer, and breaks its rule under either.
    #[test]
    fn sidebar_page_kit3_fixtures_are_found_alike_under_either_kit() {
        let fixtures: serde_json::Value = serde_json::from_str(include_str!("../../../client/app/test/fixtures/sidebar-pages-lint.json")).unwrap();
        assert_eq!(fixtures["kit"], pill_proto::SIDEBAR_PAGE_KIT_VERSION);
        let list = |name: &str| fixtures[name].as_array().unwrap().clone();
        let html = |case: &serde_json::Value| case["html"].as_str().unwrap().to_owned();
        let at = |html: &str, kit: u32| -> Vec<(String, u64)> { check_with_slots(html, None, kit).issues.iter().map(|issue| (issue.rule.to_owned(), issue.line as u64)).collect() };
        for case in list("kit3") {
            let (page, name) = (html(&case), &case["name"]);
            let wanted = vec![(case["rule"].as_str().unwrap().to_owned(), case["line"].as_u64().unwrap())];
            for kit in [2, 3] {
                assert_eq!(at(&page, kit), wanted, "{name} under kit {kit}");
            }
            assert_eq!(u64::from(kit_needed(&page, 3)), case["needs"].as_u64().unwrap(), "{name}: {:?}", kit3_sign(&page));
        }
        for case in list("kit3_ok") {
            let (page, name) = (html(&case), &case["name"]);
            assert_eq!(at(&page, 3), vec![], "{name}");
            let under2: Vec<(String, u64)> = case["kit2"].as_array().unwrap().iter().map(|found| (found[0].as_str().unwrap().to_owned(), found[1].as_u64().unwrap())).collect();
            assert_eq!(at(&page, 2), under2, "{name} under kit 2");
            assert_eq!(u64::from(kit_needed(&page, 3)), case["needs"].as_u64().unwrap(), "{name}: {:?}", kit3_sign(&page));
        }
        for case in ["ok", "bad", "kit2", "kit2_ok"].into_iter().flat_map(list) {
            let page = html(&case);
            assert_eq!(check_with_slots(&page, None, 2), check_with_slots(&page, None, 3), "{}", case["name"]);
            assert_eq!(kit3_sign(&page), None, "{}", case["name"]);
        }
        for case in list("kits") {
            let page = html(&case);
            assert_eq!(u64::from(kit_needed(&page, 3)), case["kit"].as_u64().unwrap(), "{}: {:?}", case["name"], kit3_sign(&page));
            // Refused where kit 2 is offered only for what is surely kit 3's.
            let sure = case["kit"] == 3 && case["sure"].as_bool().unwrap();
            assert_eq!((kit_needed(&page, 2), kit3_sure_sign(&page).is_some()), (if sure { 3 } else { 2 }, sure), "{}: {:?}", case["name"], kit3_sure_sign(&page));
        }
    }

    /// A View's settings (`customize`), as the app's linter finds them: each
    /// bad block's problems at its line and in the same words, and each good
    /// one passed, on either kit, needing no newer one for it.
    #[test]
    fn sidebar_page_customize_fixtures_are_found_alike_under_either_kit() {
        let fixtures: serde_json::Value = serde_json::from_str(include_str!("../../../client/app/test/fixtures/sidebar-pages-lint.json")).unwrap();
        let list = |name: &str| fixtures[name].as_array().unwrap().clone();
        assert!(list("customize").len() >= 30 && list("customize_ok").len() >= 4);
        for case in list("customize") {
            let (page, name) = (case["html"].as_str().unwrap(), &case["name"]);
            let wanted: Vec<(&str, usize, &str)> = case["found"].as_array().unwrap().iter().map(|found| ("customize", case["line"].as_u64().unwrap() as usize, found.as_str().unwrap())).collect();
            for kit in [2, 3] {
                let linted = check_with_slots(page, None, kit);
                assert_eq!(linted.issues.iter().map(|issue| (issue.rule, issue.line, issue.found.as_str())).collect::<Vec<_>>(), wanted, "{name} under kit {kit}");
                assert!(report(&linted, kit).unwrap().contains(fix_of("customize", kit)), "{name}");
            }
            assert_eq!(kit_needed(page, 3), 2, "{name}");
        }
        for case in list("customize_ok") {
            let (page, name) = (case["html"].as_str().unwrap(), &case["name"]);
            let needs = case["needs"].as_u64().unwrap() as u32;
            assert_eq!(kit_needed(page, 3), needs, "{name}");
            for kit in needs..=3 {
                assert_eq!(check_with_slots(page, None, kit), Linted::default(), "{name} under kit {kit}");
            }
            // What the lint takes is what the hub reads.
            let read = customize_text(page).map(|text| crate::sidebar_page_customize::parse(text).unwrap().controls().len());
            assert_eq!(read, case["controls"].as_u64().map(|n| n as usize), "{name}");
        }
    }

    /// A tag ends where HTML ends it, so nothing an earlier one says hides
    /// what follows from the rules on scripts.
    #[test]
    fn a_tag_ends_where_html_ends_it_and_hides_no_script() {
        for (tag, rest) in [
            ("<p>", ">"), ("<p a='>' b=\">\">", ">"), ("<p a = '>'>", ">"), ("<p it's>", "'>"), ("<p a=b\"c>", "\">"), ("<p a==\"b>", "\">"), ("<p =\"b>", "\">"),
            ("<p a/=\"b>", "\">"), ("<p a=>", ">"), ("<p\"a>", "\">"), ("<p/a='>'/>", ">"),
        ] {
            assert_eq!(tag_end(&format!("{tag}{rest}"), 0), tag.len(), "{tag}");
        }
        for open in ["<p a=\"b>c", "<p a='", "<p a=", "<p a", "<p", "<"] {
            assert_eq!(tag_end(open, 0), open.len(), "{open}");
        }
        let eval = "<script>eval(\"1\"); pill.ready();</script>";
        for before in ["<p it's>x</p>", "<div title=\"<script>\"></div>", "<script-box></script-box>", "<textarea aria-label=\"a\">'</textarea>", "<svg><title/></svg>", "<title>a</title>"] {
            let linted = check(&format!("{before}{eval}"));
            assert_eq!(linted.issues.iter().map(|issue| issue.rule).collect::<Vec<_>>(), ["eval"], "{before}");
        }
        // What a title or a textarea holds is words: no tag, and still held
        // to those on words.
        let linted = check("<textarea aria-label=\"a\"><h1>\u{1F680}</h1></textarea><script>pill.ready();</script>");
        assert_eq!(linted.issues.iter().map(|issue| issue.rule).collect::<Vec<_>>(), ["emoji"]);
    }

    /// A rule's fix is said once however many break it; and a bad block is
    /// told however much else is wrong (the app's `lint: a bad settings block
    /// is told however much else is wrong before it`).
    #[test]
    fn a_bad_settings_block_is_told_however_much_else_is_wrong() {
        let block = |controls: &str| format!("{}{{\"v\":1,\"controls\":[{controls}]}}</script>\n<script>pill.ready();</script>", crate::sidebar_page_customize::BLOCK_OPEN);
        let linted = check(&block("{\"id\":\"a\"},{\"id\":\"b\"},{\"id\":\"c\"}"));
        let told = report(&linted, 3).unwrap();
        assert_eq!((linted.total, told.matches("[customize]").count(), told.matches(fix_of("customize", 3)).count()), (3, 3, 1), "{told}");
        assert!(told.lines().last().unwrap().ends_with("[customize] `c: `at` is show, layout or badge`"), "{told}");
        // Each rule has its own.
        let two = report(&check("<h1>A</h1><h1>B</h1><iframe></iframe><script>pill.ready();</script>"), 3).unwrap();
        assert_eq!((two.matches(fix_of("h1", 3)).count(), two.matches(fix_of("embed", 3)).count()), (1, 1), "{two}");
        let more = "<h1>A</h1><iframe></iframe><p onclick=\"a()\" style=\"box-shadow: 0 0 1px; border-radius: 3px; position: fixed\">x</p><a href=\"https://a.example\">x</a><button><svg></svg></button>\n".repeat(6);
        let linted = check(&format!("{more}{}", block("1")));
        assert!(linted.total > TOLD_MOST);
        assert_eq!(linted.issues.iter().filter(|issue| issue.rule == "customize").map(|issue| issue.found.as_str()).collect::<Vec<_>>(), ["control 1: not an object"]);
    }

    /// Kit 3's names, each enough by itself; and the words of a rule name
    /// none of them where the hub offers kit 2.
    #[test]
    fn sidebar_page_kit3_names_each_need_kit_3_and_kit_2s_words_name_none() {
        assert_eq!((KIT3_HELPERS.len(), KIT3_TOKENS.len(), KIT3_CLASSES.len(), KIT_TOKENS.len()), (7, 13, 51, 22));
        for name in KIT3_HELPERS {
            assert_eq!(kit3_sure_sign(&format!("<script>pill.ui.{name}(el, {{}})</script>")), Some(format!("pill.ui.{name}")));
        }
        for name in KIT3_TOKENS {
            assert_eq!(kit3_sure_sign(&format!("<style>.a{{color:var(--u-{name})}}</style>")), Some(format!("var(--u-{name})")));
            assert!(fix_of("raw-color", 3).contains(&format!("`var(--u-{name})`")), "{name}");
            assert!(!fix_of("raw-color", 2).contains(&format!("--u-{name}")), "{name}");
        }
        for name in KIT3_CLASSES {
            assert_eq!(kit3_sure_sign(&format!("<p class=\"{name}\"></p>")), Some(format!(".{name}")));
        }
        for name in pill_proto::SIDEBAR_PAGE_KIT_ICONS {
            assert_eq!(kit3_sure_sign(&format!("<pill-icon name=\"{name}\"></pill-icon>")), Some(format!("<pill-icon name=\"{name}\">")));
        }
        assert!(!fix_of("icon", 2).contains("kit_icons") && !fix_of("status-dot", 2).contains("pill-icon data-tone"));
    }

    /// Every stock View this release ships needs the kit its manifest says,
    /// no newer and no older, so an app that has that kit opens it, and passes
    /// under that one and each after it.
    #[test]
    fn sidebar_page_stock_views_need_the_kit_they_say_and_pass_under_it_and_later() {
        let newest = pill_proto::SIDEBAR_PAGE_KIT_VERSION;
        assert_eq!(crate::stock_views::STOCK_VIEWS.len(), 56);
        for spec in crate::stock_views::STOCK_VIEWS {
            assert!((pill_proto::SIDEBAR_PAGE_KIT_LEAST..=newest).contains(&spec.kit), "{}: kit {}", spec.template_id, spec.kit);
            assert_eq!(kit_needed(spec.html, newest), spec.kit, "{}: {:?}", spec.template_id, kit3_sign(spec.html));
            for kit in spec.kit..=newest {
                assert_eq!(check_with_slots(spec.html, None, kit), Linted::default(), "{} under kit {kit}", spec.template_id);
            }
        }
    }

    #[test]
    fn kit2_rules_keep_five_of_a_rule_and_tell_thirty_in_all() {
        let calls: String = (0..12).map(|n| format!("pill.nothing{n}();\n")).collect();
        let linted = check(&format!("<main class=\"u-page\"><h2>A</h2></main><script>\n{calls}pill.ready();\n</script>"));
        assert_eq!((linted.issues.len(), linted.total), (5, 12), "five kept, every one counted");
        assert!(linted.issues.iter().all(|issue| issue.rule == "kit-api"));
        assert!(report(&linted, 3).unwrap().contains("and 7 more"));
        // Every Kit 2 rule at once, many times over: at most 5 of each kept,
        // at most 30 told.
        let row = "<button><svg></svg></button><input><span class=\"status-dot\"></span><li draggable=\"true\">x</li>\n";
        let script = "pill.fetch(); pill.contract.call('Bad', 'list'); parent.postMessage(1, '*');\n";
        let html = format!("<main class=\"u-page\">{}</main><script>{}</script>", row.repeat(20), script.repeat(20));
        let linted = check(&html);
        for rule in &RULES[19..25] {
            let kept = linted.issues.iter().filter(|issue| issue.rule == *rule).count();
            assert!(kept <= PER_RULE_MOST, "{rule}: {kept}");
        }
        let told = report(&linted, 3).unwrap();
        assert!(told.lines().filter(|line| line.starts_with("- line")).count() <= TOLD_MOST, "{told}");
        assert_eq!(linted.total, 20 * 7, "{told}");
        // Slots: a literal's syntax alone, or the declared slots too.
        let page = |call: &str| format!("<main class=\"u-page\"><h2>A</h2></main><script>pill.ready(); {call}</script>");
        let ports = |html: &str, slots: Option<&[&str]>| check_with_slots(html, slots, 3).issues.iter().filter(|issue| issue.rule == "undeclared-port").count();
        assert_eq!(ports(&page("pill.contract.call('', 'list');"), None), 1);
        assert_eq!(ports(&page(&format!("pill.contract.call('{}', 'list');", "a".repeat(33))), None), 1);
        assert_eq!(ports(&page("pill.contract.call('ledger', 'list');"), Some(&["limits"][..])), 1);
        assert_eq!(ports(&page("pill.contract.call('ledger', 'list');"), Some(&["ledger"][..])), 0);
        assert_eq!(ports(&page("pill.contract.call(`led${x}`, 'list');"), Some(&["ledger"][..])), 0, "a template with a hole is no literal");
        assert_eq!(check(&page("pill.contract.call('ledger', 'list');")), check_with_slots(&page("pill.contract.call('ledger', 'list');"), None, 3));
    }

    /// An expression goes on over a line's end after `=` or `?`, whatever
    /// spaces stand between them.
    #[test]
    fn sidebar_page_kit_signs_are_read_past_the_spaces_at_a_lines_end() {
        for space in ["", " ", "\t", "\r", " \t ", "\u{a0}", "\u{2028}", "\u{feff}", "\u{3000} "] {
            for page in [format!("<script>el.dataset.tone ={space}\n'merged'</script>"), format!("<script>el.dataset.tone = done ?{space}\n'merged' : 'fault'</script>")] {
                assert_eq!(kit_needed(&page, 3), 3, "{page:?}");
            }
        }
        assert_eq!(kit_needed("<script>el.dataset.tone = done \n'merged'</script>", 3), 2);
    }

    /// [`named_color`] finds a word only in a list in order.
    #[test]
    fn sidebar_page_named_colors_are_in_order() {
        assert!(NAMED_COLORS.is_sorted());
        assert!(NAMED_COLORS.iter().all(|color| named_color(color)));
        assert!(!named_color("") && !named_color("blu") && !named_color("currentcolor"));
    }

    /// This thread's CPU time so far: the lint's own cost, with none of the
    /// time a loaded machine kept it waiting for a CPU.
    #[cfg(unix)]
    fn cpu_time() -> std::time::Duration {
        let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: a valid timespec for the call to fill.
        let ok = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) };
        assert_eq!(ok, 0, "the thread's CPU clock");
        std::time::Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
    }

    /// No thread CPU clock here: the time since the first ask of it.
    #[cfg(not(unix))]
    fn cpu_time() -> std::time::Duration {
        static FIRST: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        FIRST.get_or_init(std::time::Instant::now).elapsed()
    }

    /// A page of one shape, as many bytes long as it is asked to be, or near it.
    type Shape<'a> = &'a dyn Fn(usize) -> String;

    /// How many times as long as its part each whole page is.
    const PARTS: usize = 8;

    /// How many times its part's CPU time a whole page may take. In linear time
    /// that is [`PARTS`]; in quadratic time, 64. Both are timed on the same
    /// machine, so how fast it is does not matter. Noise on a busy one has taken
    /// a linear page to 13 in a single try, so a case over this is timed again
    /// ([`TRIES`]). What slows a whole page to less than some twice its linear
    /// time can pass.
    const TIMES_MOST: f64 = 16.0;

    /// How often a case is timed before it is held to be over [`TIMES_MOST`].
    const TRIES: usize = 3;

    /// The CPU time a whole page may take at all, for what costs more at every
    /// size. Far past what any takes in a test build on a busy machine, which
    /// is no fault of the lint's.
    const TIME_MOST: std::time::Duration = std::time::Duration::from_secs(30);

    /// The CPU time it takes to lint `html`, a page of `what`.
    fn lint_time(what: &str, html: &str) -> std::time::Duration {
        assert!(html.len() <= pill_proto::SIDEBAR_PAGE_BUNDLE_MOST, "{what}: {}", html.len());
        let began = cpu_time();
        let linted = check(html);
        let _ = kit_needed(html, 3);
        let took = cpu_time() - began;
        assert!(linted.issues.len() <= PER_RULE_MOST * RULES.len());
        took
    }

    /// Lints each of `cases` at 2 MiB, or near it, and at an eighth of that,
    /// and holds the CPU time of the one to the other's: a lint that reads a
    /// page again for each thing on it takes far more than eight times as long.
    /// Of a case timed again, the least time of each size counts, not the least
    /// ratio: one slow try of the part would pass for a fast whole.
    fn linted_in_linear_time(cases: &[(&str, Shape)]) {
        let most = pill_proto::SIDEBAR_PAGE_BUNDLE_MOST - 64;
        for (what, page) in cases {
            let (part, whole) = (page(most / PARTS), page(most));
            let (mut part_took, mut took) = (std::time::Duration::MAX, std::time::Duration::MAX);
            let mut times = f64::INFINITY;
            for tried in 1..=TRIES {
                part_took = part_took.min(lint_time(what, &part));
                took = took.min(lint_time(what, &whole));
                times = took.as_secs_f64() / part_took.as_secs_f64();
                eprintln!("{what}: {} bytes in {part_took:?} of CPU, {} in {took:?}: {times:.1} times, try {tried}", part.len(), whole.len());
                if times < TIMES_MOST {
                    break;
                }
            }
            assert!(times < TIMES_MOST, "{what}: {} bytes took {part_took:?} and {} took {took:?}, {times:.1} times as long", part.len(), whole.len());
            assert!(took < TIME_MOST, "{what} took {took:?}");
        }
    }

    // Review 1's worst cases (#9044 P1-3) and those since, in tests of their
    // own that run side by side.

    #[test]
    fn a_two_mebibyte_page_of_controls_and_the_sdk_is_linted_in_linear_time() {
        linted_in_linear_time(&[
            ("h1 x 500k", &|most| "<h1>".repeat(most / 4)),
            ("hash runs", &|most| format!("<style>a{{--x:{}}}</style>", "#g".repeat((most - 32) / 2))),
            ("url( x 500k", &|most| format!("<style>a{{b:{}}}</style>", "url(".repeat((most - 32) / 4))),
            ("inline colors", &|most| (0..most / 29).map(|_| "<p style=\"color:#ccc\">x</p>\n").collect::<String>()),
            // Kit 2's (Review 1 m4): controls left open, icon buttons, the
            // SDK reached through itself, contract calls and drags.
            ("unclosed icon buttons", &|most| "<button><svg>".repeat(most / 13)),
            ("icon buttons", &|most| "<button><svg></svg></button>\n".repeat(most / 30)),
            ("pill.pill.pill", &|most| format!("<script>{}</script>", "pill.".repeat((most - 32) / 5))),
            ("contract calls", &|most| format!("<script>{}</script>", "pill.contract.call('x',".repeat((most - 32) / 23))),
            ("drags and dots", &|most| "<div draggable=\"true\" class=\"d\"></div><span data-dot></span>\n".repeat(most / 61)),
            // Kit 3's: tokens with no end, grounds with no start, icons with
            // no name, the SDK taken apart, helpers called on nothing.
            ("tokens", &|most| format!("<style>.a{{b:{}}}</style>", "var(--u-merged".repeat((most - 32) / 14))),
            ("grounds", &|most| format!("<style>.a{{background:{}}}</style>", "var(--u-merged) ".repeat((most - 48) / 16))),
            ("nameless icons", &|most| format!("<script>'{}'</script>", "<pill-icon name ".repeat((most - 32) / 16))),
            ("classes", &|most| format!("<p class=\"{}\">x</p>", "u-bar-x u- ".repeat((most - 32) / 11))),
            ("taken apart", &|most| format!("<script>pill.ui;{}</script>", "{{}={ui}=pill ".repeat((most - 48) / 14))),
            ("helpers called on nothing", &|most| format!("<script>pill.ui;{}</script>", ". \n tabs ?. ".repeat((most - 48) / 13))),
        ]);
    }

    #[test]
    fn a_two_mebibyte_page_of_icons_and_names_is_linted_in_linear_time() {
        linted_in_linear_time(&[
            // Calls, values and tags with no end, each inside the one before.
            ("icons called for ever", &|most| format!("<script>{}</script>", "icon(".repeat((most - 32) / 5))),
            ("icons in values with no end", &|most| format!("<script>{}</script>", "icon=\"${".repeat((most - 32) / 8))),
            ("icons joined for ever", &|most| format!("<script>'{}</script>", "<pill-icon name=\"' + ".repeat((most - 32) / 21))),
            ("tones of tones", &|most| format!("<script>{}</script>", "data-tone=".repeat((most - 32) / 10))),
            ("icons made and toned", &|most| format!("<script>{}</script>", "i=\"pill-icon\";i.setAttribute(\"data-tone\",".repeat((most - 32) / 42))),
            ("braces with no end", &|most| format!("<script>{}</script>", "{ui".repeat((most - 32) / 3))),
            // `ui` for ever, each a link of the one before; and as many names
            // for it, each new, with a helper called on none of them.
            ("ui.1.ui.1", &|most| format!("<script>{}</script>", "ui.1.".repeat((most - 32) / 5))),
            ("ui aliases", &|most| format!("<script>{}</script>", (0..most / 14).map(|n| format!("a{n}=b.ui;")).collect::<String>())),
            // Menus of anything, and anchors and rules that are none.
            ("menus and anchors", &|most| format!("<script>{}</script>", "a.menu ;, anchor ; ( \"-\" ;".repeat((most - 32) / 28))),
        ]);
    }

    #[test]
    fn a_two_mebibyte_page_of_comments_is_linted_in_linear_time() {
        linted_in_linear_time(&[
            // Comments before nothing, with no end, and one after another.
            ("comments and rules", &|most| format!("<script>{}</script>", "*/{ // {\n\"-\" /*".repeat((most - 32) / 16))),
            ("comments with no end", &|most| format!("<script>{}</script>", "/* {\"-\"".repeat((most - 32) / 7))),
            ("comments ended by carriage returns", &|most| format!("<script>{}</script>", "//\r".repeat((most - 32) / 3))),
            ("comments ended by U+2028", &|most| format!("<script>{}</script>", "//\u{2028}".repeat((most - 32) / 5))),
            ("HTML-like comments", &|most| format!("<script>{}</script>", "<!--'\n-->/*\r".repeat((most - 32) / 12))),
            ("counts down", &|most| format!("<script>{}</script>", "a-->".repeat((most - 32) / 4))),
            // Comments with no end between scripts, each read on its own.
            ("comments with no end between scripts", &|most| "/*<script>a</script>".repeat(most / 20)),
            ("modules that compare", &|most| "<script type=module>a<!--b</script>".repeat(most / 35)),
            ("spaces past ASCII", &|most| format!("<script>{{{}anchor</script>", "\u{2028}\u{a0}".repeat((most - 48) / 5))),
            ("strings over lines", &|most| format!("<script>{}</script>", "'\\\r\n".repeat((most - 32) / 4))),
            ("comments in a row", &|most| format!("<script>{}{{ anchor</script>", "/**/ //\n".repeat((most - 48) / 8))),
            ("menus never closed", &|most| format!("<script>[\"-\", 1];{}</script>", "{ menu ".repeat((most - 48) / 7))),
        ]);
    }

    #[test]
    fn a_two_mebibyte_page_of_schemes_and_opens_is_linted_in_linear_time() {
        linted_in_linear_time(&[
            // A scheme, and an `open`, each before a comment with no end or
            // spaces that go on.
            ("schemes before comments", &|most| format!("<script>{}</script>", "src\"https:\"/*".repeat((most - 32) / 13))),
            ("schemes before HTML-like comments", &|most| format!("<script>{}</script>", "src\"https:\"<!--\n".repeat((most - 32) / 16))),
            ("schemes in calls of concat", &|most| format!("<script>{}</script>", "src\"https:\"./*".repeat((most - 32) / 14))),
            ("opens before comments", &|most| format!("<script>pill;{}</script>", "open/*\"https:\"".repeat((most - 48) / 14))),
            ("opens over lines", &|most| format!("<script>pill;{}</script>", "with open/**/(\n\"//\"".repeat((most - 48) / 19))),
            ("spaces before an address", &|most| format!("<script>pill.open({}\"https:\"{}</script>", " ".repeat(most / 2), "\"https:\" ".repeat(most / 20))),
            ("settings blocks", &|most| "<i id=\"pill-customize\">".repeat(most / 23)),
            ("a settings block with no end", &|most| format!("<script type=\"application/json\" id=\"pill-customize\">{}", "[".repeat(most - 64))),
        ]);
    }

    #[test]
    fn a_two_mebibyte_page_of_emoji_and_escapes_is_linted_in_linear_time() {
        linted_in_linear_time(&[
            // Emoji, and text past ASCII that is none: as themselves, and
            // with each kind of escape, whole and with no end.
            ("emoji", &|most| format!("<p>{}</p>", "\u{2705}".repeat((most - 32) / 3))),
            ("text past ASCII", &|most| format!("<p>{}</p>", "\u{e9}\u{2713} ".repeat((most - 32) / 6))),
            ("emoji references", &|most| format!("<p>{}</p>", "&#x2705;".repeat((most - 32) / 8))),
            ("references past ASCII", &|most| format!("<p>{}</p>", "&#x2713;\u{e9}".repeat((most - 32) / 10))),
            ("references with no end", &|most| format!("<p>\u{e9}{}</p>", "&#x".repeat((most - 32) / 3))),
            ("a reference of zeros", &|most| format!("<p>\u{e9}&#x{}</p>", "0".repeat(most - 48))),
            ("emoji in a style", &|most| format!("<style>.a{{--b:'{}'}}</style>", "\\2705 ".repeat((most - 32) / 6))),
            ("emoji in a style attribute", &|most| format!("<p style=\"--b:'{}'\">x</p>", "\\2705 \u{2705}".repeat((most - 32) / 9))),
            ("emoji in a script", &|most| format!("<script>'{}'</script>", "\\u2705\\u{1F680}\\uD83D\\uDE80".repeat((most - 32) / 27))),
            ("emoji in comments", &|most| format!("<script>{}</script>", "/*\u{2705}*/".repeat((most - 32) / 7))),
            ("ranges in a script", &|most| format!("<script>'{}'</script>", "\\u2705-".repeat((most - 32) / 7))),
            ("script escapes with no end", &|most| format!("<script>'\u{e9}{}'</script>", "\\u{0".repeat((most - 32) / 4))),
            ("a script escape of zeros", &|most| format!("<script>'\u{e9}\\u{{{}'</script>", "0".repeat(most - 48))),
        ]);
    }

    #[test]
    fn a_two_mebibyte_page_of_strings_and_regexes_is_linted_in_linear_time() {
        linted_in_linear_time(&[
            // Strings, escapes and comments in a style, whole and with no
            // end; regexes, divisions and templates likewise.
            ("strings in a style", &|most| format!("<style>/**/{}</style>", "'/*'\"\\\"*/\" ".repeat((most - 32) / 11))),
            ("strings with no end in a style", &|most| format!("<style>/**/{}</style>", "'/*\n".repeat((most - 32) / 4))),
            ("escapes and comments in a style", &|most| format!("<style>{}</style>", "\\'/**/".repeat((most - 32) / 6))),
            ("style attributes with comments", &|most| "<p style=\"/*\u{2705}*/--a:'\u{2705}'\">".repeat(most / 30)),
            ("regexes", &|most| format!("<script>{}</script>", "=/[/*]/g;".repeat((most - 32) / 9))),
            ("regexes with no end", &|most| format!("<script>{}</script>", "(/[".repeat((most - 32) / 3))),
            ("regexes with no end on many lines", &|most| format!("<script>{}</script>", "=/[/*\n".repeat((most - 32) / 6))),
            ("divisions", &|most| format!("<script>{}</script>", "a/".repeat((most - 32) / 2))),
            ("templates in templates", &|most| format!("<script>{}</script>", "`${".repeat((most - 32) / 3))),
            ("braces in templates", &|most| format!("<script>`${{{}</script>", "{`}`}".repeat((most - 48) / 5))),
        ]);
    }

    #[test]
    fn a_two_mebibyte_page_of_addresses_is_linted_in_linear_time() {
        linted_in_linear_time(&[
            // Addresses on other lines than what calls them: many in one call,
            // in one object and in one chain, each in a call of its own, and each
            // after spaces that go on.
            ("addresses in one call", &|most| format!("<script>a({}</script>", "\n\"//a\",".repeat((most - 32) / 7))),
            ("addresses in one object", &|most| format!("<script>a({}{{{}</script>", " ".repeat(most / 2), "b:\n\"//a\",".repeat(most / 18))),
            ("addresses that go on", &|most| format!("<script>{}</script>", "?\n\"//a\"".repeat((most - 32) / 7))),
            ("addresses over lines", &|most| format!("<script>{}</script>", "a(\n\"//a\")\n".repeat((most - 32) / 10))),
            ("addresses after gaps", &|most| format!("<script>{}</script>", format!("a({}\"//a\")", "\n".repeat(1000)).repeat((most - 32) / 1008))),
            ("a long name that calls", &|most| format!("<script>{}(\n{}</script>", "a.".repeat(most / 4), "\"//a\",\n".repeat(most / 18))),
            ("names that call in calls", &|most| format!("<script>{}</script>", "a.b?.(\n\"//a\",".repeat((most - 32) / 13))),
        ]);
    }

    #[test]
    fn a_two_mebibyte_page_of_addresses_in_strings_is_linted_in_linear_time() {
        linted_in_linear_time(&[
            // Strings in what templates put in, those written over lines, and
            // those that a U+2028 or a carriage return is in.
            ("addresses in templates", &|most| format!("<script>{}</script>", "`${\n\"//a\"}`".repeat((most - 32) / 11))),
            ("addresses in templates in templates", &|most| format!("<script>{}</script>", "`${\"//a\"+".repeat((most - 32) / 9))),
            ("an address over lines", &|most| format!("<script>fetch(\"{}//a\")</script>", "\\\n".repeat((most - 48) / 2))),
            ("addresses over lines of their own", &|most| format!("<script>{}</script>", "fetch(\"ht\\\ntps://a\")\n".repeat((most - 32) / 21))),
            ("strings ended by carriage returns", &|most| format!("<script>{}</script>", "'\r".repeat((most - 32) / 2))),
            ("strings ended by U+2028", &|most| format!("<script>{}</script>", "'\u{2028}".repeat((most - 32) / 4))),
            ("strings with no end past U+2028", &|most| format!("<script>{}</script>", "'\u{2028}\\".repeat((most - 32) / 5))),
            ("both quotes with no end past U+2028", &|most| format!("<script>{}</script>", "'\u{2028}\"\u{2029}a=".repeat((most - 32) / 10))),
            ("regexes that hold quotes", &|most| format!("<script>{}</script>", "a(/\"/g,\n\"//a\")".repeat((most - 32) / 14))),
        ]);
    }

    #[test]
    fn a_two_mebibyte_page_of_sizes_and_pictures_is_linted_in_linear_time() {
        linted_in_linear_time(&[
            // Sizes, and tokens put in, each inside the one before.
            ("sizes with no end", &|most| format!("<style>.a{{font:{}}}</style>", "calc(".repeat((most - 32) / 5))),
            ("sizes", &|most| format!("<style>.a{{font:{} var(--u-sans)}}</style>", "max(1px,min(2px,3px))/".repeat((most - 48) / 22))),
            ("families put in with no end", &|most| format!("<script>a.fontFamily=`{}`</script>", "var(--u-${a}".repeat((most - 48) / 12))),
            ("ui aliases and helpers", &|most| format!("<script>{}</script>", (0..most / 22).map(|n| format!("a{n}=b.ui;z.tabs;")).collect::<String>())),
            // Pictures with no end, each address looking for the name it is in.
            ("pictures with no end", &|most| format!("<style>.a{{b:{}</style>", "image-set('".repeat((most - 32) / 11))),
            ("pictures and far addresses", &|most| format!("<style>.a{{b:{}</style>", "image-set(\n'//a' ".repeat((most - 32) / 17))),
        ]);
    }

    #[test]
    fn a_two_mebibyte_page_of_functions_and_callbacks_is_linted_in_linear_time() {
        linted_in_linear_time(&[
            // Names that end as one that loads does, and callbacks handed to Pill.
            ("names that end in action", &|most| format!("<script>{}</script>", "action".repeat((most - 48) / 6))),
            ("actions of actions", &|most| format!("<script>{}</script>", "action.".repeat((most - 48) / 7))),
            ("callbacks handed to Pill", &|most| format!("<script>{}</script>", "pill.x(()=>a=\n\"//a\",".repeat((most - 48) / 20))),
            ("callbacks in one call", &|most| format!("<script>pill.x({}</script>", "()=>a=\n\"//a\",".repeat((most - 48) / 13))),
            // Functions, classes and arrows, each inside the one before.
            ("functions in functions", &|most| format!("<script>{}</script>", "async function*a(b=".repeat((most - 48) / 19))),
            ("bodies in bodies", &|most| format!("<script>{}</script>", "x=function(){".repeat((most - 48) / 13))),
            ("classes with no body", &|most| format!("<script>{}</script>", "class a extends ".repeat((most - 48) / 16))),
            ("generators after fields", &|most| format!("<script>class a{{{}</script>", "x=async in b\ny\n*g(){}".repeat((most - 48) / 21))),
            ("classes in fields", &|most| format!("<script>{}</script>", "class a{x\n*g(){}y=".repeat((most - 48) / 18))),
            ("arrows that give arrows", &|most| format!("<script>{}</script>", "async a=>".repeat((most - 48) / 9))),
        ]);
    }

    /// What [`SETS_FIXED`] looks past, and elements whose body is words, each
    /// 2 MiB or near it, as the test above holds the rest.
    #[test]
    fn a_two_mebibyte_page_of_positions_or_words_is_linted_in_linear_time() {
        let script = |most: usize, unit: &str| format!("<script>{}</script>", unit.repeat((most - 32) / unit.len()));
        linted_in_linear_time(&[
            ("positions", &|most| script(most, "position=")),
            ("positions of choices", &|most| script(most, "position:a?b:")),
            ("positions before spaces", &|most| script(most, &format!("position:a{}", " ".repeat(1000)))),
            ("a position before spaces", &|most| format!("<script>position:{}</script>", " ".repeat(most - 32))),
            ("a position before equals signs", &|most| format!("<script>position=a{}</script>", "=".repeat(most - 32))),
            ("positions before comments", &|most| script(most, "position=//\n")),
            ("positions by name", &|most| script(most, "'position', ")),
            ("positions by name, of choices", &|most| script(most, "'position',a?b:")),
            ("positions by name before spaces", &|most| script(most, &format!("'position',a{}", " ".repeat(1000)))),
            ("positions by name, of choices in choices", &|most| script(most, &format!("'position',{}?{}", "a ".repeat(40), "b ?".repeat(39)))),
            ("positions set when nothing else is", &|most| script(most, "position||=a||")),
            ("words in elements", &|most| "<xmp><script></xmp><noscript><style></noscript>".repeat(most / 47)),
            ("words with no end", &|most| "<xmp><script></xmpx>".repeat(most / 20)),
        ]);
    }

    #[test]
    fn a_large_page_is_linted_in_one_pass() {
        let body: String = (0..20_000).map(|n| format!("<div class=\"u-row\" data-n=\"{n}\">Row {n}</div>\n")).collect();
        let html = format!("<style>.u-row{{padding:8px}}</style>{body}<script>pill.ready();</script>");
        assert!(html.len() > 500_000);
        let started = std::time::Instant::now();
        assert_eq!(lint(&html), vec![]);
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "{:?}", started.elapsed());
    }
}
