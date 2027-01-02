// The publish-time lint for a Page's bundle, as the app's tests and any client-side check run it, with the 26
// rule ids of the spec (wiki `architecture/sidebar-pages` v2, section 4): the core 12, the structural 6, the SDK's
// `clipboard-api`, then Kit 2's 6 (`kit-api`, `undeclared-port`, `port-escape`, `unlabelled-control`, `status-dot`,
// `drag-only`: the SDK's surface, its typed ports, and what a person needs to use the Page), and last `customize`, a
// View's settings (customize.ts). The hub's `sidebar_page_upsert` names its findings by the same ids (test/sidebar-views-sdk-parity
// checks the two lists are one). test/fixtures/sidebar-pages-lint.json is written to be shared by both. Each finding
// says what to do instead, in words an agent acts on. A Page is held to the kit its hub offers (`LintOpts.kit`): where
// that is 2, kit 3's icons, helpers and tokens are refused as any other name the kit lacks. Which kit a Page needs is
// `kitNeeded`'s.
//
// It runs in time linear in the bundle: one pass splits it into tags, text, styles and scripts as the HTML parser
// would (an unclosed `<style`, `<script` or `<!--` runs to the end once, never again for each one after it), lines are
// found by binary search, and no rule reports more than a few findings.

import { ICON_NAMES, KIT_ICON_NAMES } from "./icons";
import { BUNDLE_MOST } from "./cache";
import { BLOCK_ID, blockAt, blockProblems } from "./customize";
import { TEXT_BODY, asciiLower, attrsOf, bodyEnd, commentEnd, decode, isSpace, tagEnd, tagName, writtenAt, writtenIn } from "./tags";
import type { Attr } from "./tags";
import { TOKEN_NAMES } from "./tokens";
import { KIT_LEAST, KIT_VERSION } from "./types";

/** The rule ids, in the spec's order: the core 12, then the structural 6, then the SDK's own, then Kit 2's 6, then a View's settings. */
export const RULE_IDS = [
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
] as const;
export type Rule = (typeof RULE_IDS)[number];

export interface Finding {
  rule: Rule;
  message: string;
  line: number;
  excerpt: string;
}

/** The most findings one rule reports, and the most in all: enough to act on, never a flood. */
export const MOST_PER_RULE = 5;
export const MOST_FINDINGS = 30;

/** What each rule says, under the newest kit. */
export const RULES: Record<Rule, string> = {
  "raw-color":
    "No raw colours: use the kit's tokens. Surfaces var(--u-ground), var(--u-panel), var(--u-step); lines var(--u-rule); words var(--u-text), var(--u-text-2), var(--u-text-3); an ink says a state, var(--u-ok), var(--u-warn), var(--u-fault), var(--u-info), var(--u-merged), var(--u-added), var(--u-deleted); an ink is for words and icons, a ground takes its tint, var(--u-tint-ok), var(--u-tint-warn), var(--u-tint-fault), var(--u-tint-info), var(--u-tint-merged), var(--u-tint-added), var(--u-tint-deleted). No other --u-* name is there, and a Page sets none of its own. A var() fallback is drawn too: give it none, or another token.",
  shadow: "No shadows: a surface is one tone step (.u-panel, var(--u-step)), never lifted.",
  gradient: "No gradients, in CSS or SVG (<linearGradient>, <radialGradient>): flat tone steps only.",
  radius: "Radii come from the kit: var(--u-r), var(--u-r-s), var(--u-r-pill), or 0, 6px, 8px, 12px, 16px, 999px, 9999px or 50%.",
  font: "Fonts are the kit's: var(--u-sans) or var(--u-mono). No @font-face and no other families.",
  emoji: "No emoji in a Page: use <pill-icon name=\"...\"> or words.",
  h1: "No <h1>: the app's bar shows the Page's title. Start sections with .u-h2.",
  "position-fixed": "No position: fixed: use .u-actionbar (sticky) for a bottom bar; the app owns overlays (pill.menu, pill.confirm).",
  "viewport-height": "No 100vh, 100dvh, 100svh or 100lvh: the frame is the viewport; let the page flow, and use var(--u-safe-b) / var(--u-kb) for the bottom.",
  "inline-handler": "No inline on* handlers or javascript: URLs: add listeners in a <script> (the policy runs only the Page's own nonce'd scripts).",
  eval: "No eval, new Function or string timers: write the code out.",
  "external-url": "Nothing from the network and no leaving the Page: no http(s) or // URL loaded or called, no @import, no meta refresh, no location changes. Inline pictures as data: URIs, read data through window.pill, and change what the Page shows with pill.route.set. An open(…) that is not Pill's reads as the browser's: if the Page has an open or a pill of its own, give it another name.",
  empty: "A Page needs content: this bundle is empty, or holds only whitespace, comments and a doctype.",
  size: `A bundle is one index.html of at most ${BUNDLE_MOST} bytes, its pictures inlined as data: URIs.`,
  "script-src": "No script from a URL (<script src>, an SVG <script href>): the bundle is one file; put the script inline.",
  "stylesheet-link": "No <link>: put styles in a <style> block.",
  embed: "No <iframe>, <object>, <embed> or <base> in a Page.",
  icon: `Icons are the kit's: ${KIT_ICON_NAMES.join(", ")}.`,
  "clipboard-api": "No navigator.clipboard: a View's frame has an opaque origin, so the browser refuses it (writeText and readText always fail). Copy with pill.clipboard.write(text).",
  "kit-api": "Call only what window.pill has (sidebar_page_guide declares it): there is no pill.fetch, pill.http, pill.shell or pill.window, and a Data Contract is pill.contract.call(slot, op, input?) or pill.contract.subscribe(slot, cb). A variable of the Page's own named pill reads as the SDK too: name it something else.",
  "undeclared-port": "Name a slot the View declares in contracts, as written there: lowercase letters, digits and _, starting with a letter, at most 32 characters.",
  "port-escape": "Read and write through the View's own ports (pill.contract, pill.data, pill.store, pill.actions): never pill.call of view_contract.*, view_offer.*, integration(s).*, secrets.* or sidebar_page.contract_store_* (nor their tool names, view_contract_* and the rest), and never parent/top or postMessage out of the frame.",
  "unlabelled-control": "Name every control: an icon-only button or link takes aria-label (or title); an input, select or textarea takes aria-label, a placeholder, or a <label> round it or for its id.",
  "status-dot": "No status dots: say the state with a <pill-icon data-tone> and its label, or in words with .u-chip.",
  "drag-only": "Dragging needs a keyboard way too: give the draggable aria-keyshortcuts and handle keydown, or add a Move control (data-move, an aria-label that says move or reorder, or pill.menu); pill.ui.kanban does both.",
  customize: 'A View\'s settings are one <script type="application/json" id="pill-customize">, to the letter, before the Page\'s first script, with no "<" in it: {"v":1,"live":true,"controls":[{"id":"start","at":"show","type":"choice","label":"Opens on","options":[["all","All"]],"default":"all"}]}. At most 12 controls and 16 KiB; id and each earlier id in was once; at show, layout or badge; type choice, set, toggle, number or text; label of at most 40 characters; a choice or a set has options (24 at most) or from ({slot, field} or {dataset, field}); a set may have order, a number min, max and unit; every control has a default it takes. live is the block\'s, for a Page that listens for pill:customize.',
};

/** What a rule says on a hub that offers kit 2, where kit 3's words would name what is not there. */
const KIT2_RULES: Partial<Record<Rule, string>> = {
  "raw-color": "No raw colours: use the kit's tokens. Surfaces var(--u-ground), var(--u-panel), var(--u-step); lines var(--u-rule); words var(--u-text), var(--u-text-2); a state var(--u-ok), var(--u-fault). A --u-* name the kit lacks draws nothing, and a Page sets none of its own. A var() fallback is drawn too: give it none, or another token.",
  icon: `Icons are the kit's: ${ICON_NAMES.join(", ")}.`,
  "status-dot": "No status dots: say the state in words with .u-chip (and data-tone), so it reads without colour.",
};

/** What a rule says on a hub that offers `kit`. */
export const ruleSays = (rule: Rule, kit: number = KIT_VERSION): string => (kit < 3 ? (KIT2_RULES[rule] ?? RULES[rule]) : RULES[rule]);

/**
 * `window.pill` as the frame makes it (frame.ts, the guide's `declare const pill`): each member, and a namespace's own
 * members (none: a method or a value). The hub's `KIT_API` (sidebar_page_lint.rs) is the same, in the same order. The
 * newest kit's: `KIT3_HELPERS` are not kit 2's.
 */
export const KIT_API: Readonly<Record<string, readonly string[]>> = {
  kit: [],
  ready: [],
  dirty: [],
  saved: [],
  call: [],
  data: ["list", "subscribe"],
  files: ["list", "read", "pick"],
  actions: ["cached", "run", "subscribe"],
  store: ["get", "set", "delete", "subscribe"],
  auth: ["status", "connect", "disconnect", "subscribe"],
  contract: ["call", "subscribe"],
  export: ["csv"],
  clipboard: ["write"],
  route: ["get", "set", "subscribe"],
  open: [],
  menu: [],
  confirm: [],
  select: [],
  toast: [],
  badge: ["set", "clear"],
  discuss: [],
  charts: ["bar", "stackedBar", "line", "sparkline", "render", "readout", "format", "MAX_SERIES"],
  ui: ["num", "windowOf", "shownColumns", "virtualTable", "kanban", "filterBar", "dataGrid", "splitPane", "diffViewer", "timeline", "groupedList", "tabs", "splitButton", "checksLedger", "agentActivity", "patchViewer", "ago"],
  icons: [],
};

/** What kit 3 adds to `pill.ui`, last in `KIT_API.ui`. */
export const KIT3_HELPERS: readonly string[] = ["groupedList", "tabs", "splitButton", "checksLedger", "agentActivity", "patchViewer", "ago"];

/** The tokens kit 3 adds. */
export const KIT3_TOKENS: readonly string[] = [
  "--u-warn", "--u-info", "--u-merged", "--u-added", "--u-deleted", "--u-text-3",
  "--u-tint-ok", "--u-tint-warn", "--u-tint-fault", "--u-tint-info", "--u-tint-merged", "--u-tint-added", "--u-tint-deleted",
];

/** Every token a Page may use under kit 2: the frame's own (`TOKEN_NAMES`), but what kit 3 adds. */
export const KIT_TOKENS: readonly string[] = TOKEN_NAMES.filter((t) => !KIT3_TOKENS.includes(t));

/** Kit 3's inks that have a tint for a ground. Not `--u-fault` or `--u-ok`: stock Views paint small marks with them. */
const KIT3_INKS: readonly string[] = ["--u-warn", "--u-info", "--u-merged", "--u-added", "--u-deleted"];

/** The classes kit 3's stylesheet adds. None is in a View from before it. */
export const KIT3_CLASSES: ReadonlySet<string> = new Set([
  "u-acts", "u-add", "u-agent", "u-agent-a", "u-agent-c", "u-agent-h", "u-agent-k", "u-agent-n", "u-agent-s", "u-ago",
  "u-avatar", "u-bar", "u-bar-back", "u-bar-q", "u-bar-t", "u-del", "u-diffstat", "u-dim", "u-file", "u-file-b",
  "u-file-h", "u-file-p", "u-group-b", "u-group-h", "u-group-n", "u-group-t", "u-hunk", "u-ib", "u-isec", "u-isec-h",
  "u-isec-t", "u-ledger", "u-ln", "u-lrow", "u-lrow-d", "u-lrow-s", "u-pair", "u-pane", "u-pane-body", "u-patch",
  "u-prose", "u-sep", "u-split-btn", "u-tabs", "u-tally", "u-tone", "u-wb", "u-wrow", "u-wrow-e", "u-wrow-m",
  "u-wrow-t",
]);

/** What `pill.call` must never be handed from a View: the host's own contract, offer, integration and secret calls. */
const PORT_ESCAPES = [
  "view_contract.",
  "view_offer.",
  "integration.",
  "integrations.",
  "secrets.",
  "sidebar_page.contract_store_",
  // The same, by the name a tool gives each: the bridge resolves either.
  "view_contract_",
  "view_offer_",
  "integration_",
  "integrations_",
  "secrets_",
  "sidebar_page_contract_store_",
];

/** A slot's name as the hub holds one (`pill_proto::sidebar_page_slot`). */
const SLOT = /^[a-z][a-z0-9_]{0,31}$/;

export interface LintOpts {
  /** The View's contract slots, when it declares any: a `pill.contract` call names one of them. */
  declaredSlots?: readonly string[];
  /** The newest kit the Page may use, its hub's: this app's own when left out. */
  kit?: number;
}

/**
 * A script that sets `position` to `fixed`, its comments blanked: in the CSS it writes, by a style's `position`, or by
 * `setProperty`; at once or as one side of a `?`, `||`, `??` or `&&` within 40 characters, spaces not counted, over however
 * many lines. One that only compares (`position === 'fixed'`) sets nothing, nor does a word `fixed` starts (`'fixed-top'`).
 * Missed, and left so: a choice past a comma (`position = f(a, b) ? 'fixed' : ''`), which could as well be the next key's;
 * a `('fixed')` in brackets; and CSS joined from parts (`'position:' + 'fixed'`). Past a name and a comma, a `:` before any
 * `?` is an object's next key (`{ key: 'position', width: 'fixed' }`), so a choice there is read up to its `?` and then
 * within 40 characters more. Each run of spaces, and of `=`, is matched one way alone, so a page is read in linear time.
 * The hub's `SETS_FIXED`, kept the same.
 */
const SETS_FIXED = (() => {
  const space = "[\\s\\uFEFF]*";
  const not = "\\s\\uFEFF;,{}=";
  const quote = "[\"'`]";
  const whole = `${quote}${space}fixed${space}${quote}`;
  const side = `(?:[^>${not}]|\\$\\{)(?:${space}(?:[^${not}]|\\$\\{|===?(?!=)|[!<>]=(?!=))){0,40}${space}[?:|&]${space}${whole}`;
  const asks = `(?:[^>:?${not}]|\\$\\{)(?:${space}(?:[^:?${not}]|\\$\\{|===?(?!=)|[!<>]=(?!=))){0,40}${space}(?:[|&]|\\?(?:(?:${space}(?:[^${not}]|\\$\\{|===?(?!=)|[!<>]=(?!=))){0,40}${space}[?:|&])?)${space}${whole}`;
  const plain = `(?:${quote}${space})?fixed(?:[^0-9A-Za-z_-]|$)`;
  const sets = "(?:[:=]|\\|\\|=|\\?\\?=|&&=)";
  const set = `${quote}?${space}(?:\\]${space})?${sets}${space}(?:${side}|${plain})`;
  return new RegExp(`position(?:${set}|${quote}${space},${space}(?:${asks}|${whole}))`, "gi");
})();

/** `navigator.clipboard`'s own methods, reached through the global `navigator` (`window.navigator` too, `?.` or not). */
export const CLIPBOARD_API = /(?<![\w$])navigator\s*\??\.\s*clipboard\s*\??\.\s*(?:writeText|readText|write|read)(?![\w$])/g;

const COLOR_FN = /\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch|color)\s*\(/i;
const HEX = /#[0-9a-f]{3,8}\b/i;
const NAMED = /(?<![\w-])(red|orange|yellow|green|blue|purple|pink|brown|black|white|gray|grey|cyan|magenta|lime|olive|maroon|navy|teal|aqua|fuchsia|silver|gold|coral|salmon|tomato|crimson|indigo|violet|orangered|darkorange|chocolate|tan|beige|ivory|khaki|lavender|plum|orchid|turquoise|skyblue|steelblue|firebrick|sienna|peru)(?![\w-])/i;
/** CSS's system colours, and WebKit's own: the operating system's accent and highlight, never a Page's (the hub's `SYSTEM_COLORS`). */
const SYSTEM = /(?<![\w-])(?:accentcolor|accentcolortext|activetext|buttonborder|buttonface|buttontext|canvas|canvastext|field|fieldtext|graytext|highlight|highlighttext|linktext|mark|marktext|selecteditem|selecteditemtext|visitedtext|-webkit-focus-ring-color|-webkit-link|-webkit-activelink|-webkit-text|-apple-system-[\w-]*)(?![\w-])/i;
const COLOR_PROPS = /^(?:color|background(?:-color)?|border(?:-(?:top|right|bottom|left|block|inline)(?:-(?:start|end))?)?(?:-color)?|outline(?:-color)?|fill|stroke|stop-color|flood-color|lighting-color|caret-color|accent-color|text-decoration(?:-color)?|column-rule(?:-color)?|scrollbar-color|-webkit-text-fill-color|-webkit-tap-highlight-color)$/i;
const RADIUS_OK = /^(?:0|0px|6px|8px|12px|16px|999px|9999px|50%|var\(--u-r(?:-s|-pill)?\)|inherit|initial|unset|revert)$/i;
const FAMILY_OK = /^(?:var\(--u-(?:sans|mono)\)|inherit|initial|unset|revert|Instrument Sans|JetBrains Mono|ui-sans-serif|ui-monospace|system-ui|sans-serif|monospace)$/i;
/** Words a `font:` shorthand may hold besides its families: styles, weights, stretches, sizes and system fonts. */
const FONT_WORD = /^(?:[\d.]+[a-z%]*|normal|italic|oblique|bold|bolder|lighter|small-caps|(?:ultra-|extra-|semi-)?(?:condensed|expanded)|(?:xx?-)?(?:small|large)|medium|larger|smaller|xxx-large|inherit|initial|unset|revert|caption|icon|menu|message-box|small-caption|status-bar)$/i;
/** An emoji: one drawn as one, a pictograph with VS16, or a keycap's enclosing mark (`1\uFE0F\u20E3`, as the hub's lint). */
const EMOJI = /\p{Extended_Pictographic}\uFE0F|\p{Emoji_Presentation}|\u20E3/u;
const EMOJIS = new RegExp(EMOJI, "gu");
/** A colour attribute's values that draw nothing of the Page's own choosing. */
const PAINT_OK = /^(?:|none|currentcolor|transparent|inherit|context-fill|context-stroke|var\(--u-[a-z0-9-]+\)|url\(#[^)]*\))$/i;
const PAINT_ATTRS = new Set(["fill", "stroke", "stop-color", "flood-color", "lighting-color", "color", "bgcolor", "text", "link", "vlink", "alink"]);
/** The attributes that load or go to a URL, as the hub's lint has them. */
const URL_ATTRS = new Set(["src", "href", "srcset", "imagesrcset", "action", "formaction", "poster", "data", "xlink:href", "background", "manifest", "ping"]);
/** Of those, the ones that hold a list of addresses. */
const SRCSETS = new Set(["srcset", "imagesrcset"]);
/** The attributes a reader is shown or told. An emoji in any other (`class`, `data-*`) is the hub's alone to refuse. */
const WORD_ATTRS = new Set(["title", "aria-label", "alt", "placeholder", "label", "value"]);
const EMBEDS = new Set(["iframe", "object", "embed", "base", "frame", "frameset", "portal", "fencedframe"]);
const GRADIENTS = new Set(["lineargradient", "radialgradient", "meshgradient"]);
/** Elements that are not content on their own: a bundle of only these (and text-less) is empty. */
const FRAME_TAGS = new Set(["html", "head", "body", "meta", "title"]);

interface Tag {
  name: string;
  at: number;
  attrs: Attr[];
}

interface Part {
  text: string;
  at: number;
  /** Offsets inside `text` are not offsets in the bundle (a value with its references read): findings point at `at`. */
  fixed?: boolean;
  /** The attribute a `fixed` one is the value of: an emoji in it points at its own line. */
  attr?: Attr;
}

interface Script extends Part {
  /** Whether it runs as a module, which has no HTML-like comments: `a<!--b` compares there. */
  module: boolean;
  /** What {@link readOnce} keeps. */
  read?: Read;
}

interface Parsed {
  tags: Tag[];
  texts: Part[];
  styles: Part[];
  scripts: Script[];
  /** Anything a person would see or the Page would run: an element, or text that is not blank. */
  content: boolean;
  /** The markup in order: start tags, end tags and text (Kit 2's rules read what is inside what). */
  events: Event[];
}

type Event = { kind: "start"; tag: Tag } | { kind: "end"; name: string } | { kind: "text"; text: string };

/** Whether a `<script>` with these attributes runs as a module, its `type` read as HTML reads it. The hub's `is_module`. */
const isModule = (attrs: readonly Attr[]) => /^[ \t\n\r\f]*module[ \t\n\r\f]*$/i.test(attrs.find((a) => a.name === "type")?.value ?? "");

/** One pass over the bundle: its tags, its text, its style and script bodies. */
function parse(html: string): Parsed {
  const lower = asciiLower(html);
  const n = html.length;
  const out: Parsed = { tags: [], texts: [], styles: [], scripts: [], content: false, events: [] };
  const text = (from: number, to: number, counts = true) => {
    if (to <= from) return;
    const t = html.slice(from, to);
    if (counts && !out.content && /\S/.test(t)) out.content = true;
    out.texts.push({ text: t, at: from });
    out.events.push({ kind: "text", text: t });
  };
  let i = 0;
  while (i < n) {
    const lt = html.indexOf("<", i);
    if (lt < 0) {
      text(i, n);
      break;
    }
    text(i, lt);
    if (html.startsWith("<!--", lt)) {
      i = commentEnd(html, lt + 4);
      continue;
    }
    const c = html[lt + 1];
    // A doctype, a CDATA section, a processing instruction or an end tag: passed over to its `>`.
    if (c === "!" || c === "?" || c === "/") {
      const end = html.indexOf(">", lt + 2);
      if (c === "/") {
        const ended = tagName(html, lt + 2);
        if (ended && (end < 0 || lt + 2 + ended.length <= end)) out.events.push({ kind: "end", name: asciiLower(ended) });
      }
      i = end < 0 ? n : end + 1;
      continue;
    }
    const written = tagName(html, lt + 1);
    if (!written) {
      text(lt, lt + 1);
      i = lt + 1;
      continue;
    }
    const name = asciiLower(written);
    const nameEnd = lt + 1 + written.length;
    const end = tagEnd(html, nameEnd);
    const tag = { name, at: lt, attrs: attrsOf(html, nameEnd, end) };
    out.tags.push(tag);
    out.events.push({ kind: "start", tag });
    if (!FRAME_TAGS.has(name)) out.content = true;
    i = bodyEnd(lower, name, end);
    if (name === "script") out.scripts.push({ text: html.slice(end, i), at: end, module: isModule(tag.attrs) });
    else if (name === "style") out.styles.push({ text: html.slice(end, i), at: end });
    else if (TEXT_BODY.has(name)) text(end, i, false);
  }
  return out;
}

/**
 * CSS with its comments blanked out (offsets and line breaks kept); an unclosed comment runs to the end. One begins nowhere
 * inside a quoted string (`content: '/* x *\/'`, which a line's end closes too, unless an escape takes it) nor at an
 * escaped `/`. The hub's `without_css_comments` reads alike.
 */
function blankComments(css: string): string {
  if (!css.includes("/*")) return css;
  const n = css.length;
  // Past the `\` at `i` and what it escapes: a character, or up to six hex digits and a space after them. A line break is
  // one of either, CRLF too.
  const escaped = (i: number) => {
    let at = i + 1;
    while (at < i + 7 && /[0-9a-f]/i.test(css[at] ?? "")) at++;
    if (css[at] === "\r" && css[at + 1] === "\n") return at + 2;
    return at === i + 1 || /[ \t\n\f\r]/.test(css[at] ?? "") ? at + 1 : at;
  };
  let out = "";
  let from = 0;
  let i = 0;
  while (i < n) {
    const c = css[i]!;
    if (c === "\\") i = escaped(i);
    else if (c === '"' || c === "'") {
      i++;
      while (i < n && css[i] !== c && css[i] !== "\n" && css[i] !== "\r" && css[i] !== "\f") i = css[i] === "\\" ? escaped(i) : i + 1;
      i++;
    } else if (c === "/" && css[i + 1] === "*") {
      const e = css.indexOf("*/", i + 2);
      const stop = e < 0 ? n : e + 2;
      out += css.slice(from, i) + css.slice(i, stop).replace(/[^\n]/g, " ");
      from = i = stop;
    } else i++;
  }
  return out + css.slice(from);
}

/**
 * CSS's backslash escapes read (`\68 ` is `h`, `\i` is `i`), as a browser reads them before it reads an address. The hub's
 * `css_unescape` reads the same.
 */
const cssUnescape = (css: string) => (css.includes("\\") ? css.replace(CSS_ESCAPE, escapeSays) : css);
const CSS_ESCAPE = /\\(?:([0-9a-f]{1,6})(?:\r\n|[ \t\n\f\r])?|([^]?))/giu;
/** What one of CSS_ESCAPE spells. */
function escapeSays(_: string, hex: string | undefined, other: string | undefined): string {
  if (hex === undefined) return other === "\n" ? "" : (other ?? "");
  const cp = parseInt(hex, 16);
  return cp <= 0x10ffff && !(cp >= 0xd800 && cp <= 0xdfff) ? String.fromCodePoint(cp) : "\ufffd";
}

/**
 * A script's `\u` escapes read, for an emoji drawn with one; a pair of surrogates is its one character. The ends of a range
 * (`/[\u2700-\u27BF]/`) are left as they are, as is a keycap's mark with no key before it (`c === "\u20E3"`): a script looks
 * for them, and draws nothing. The hub's `js_escapes` reads the same.
 */
function jsUnescape(js: string): string {
  if (!js.includes("\\u")) return js;
  // Where a range that began goes on, and where the last one read ended.
  let to = -1;
  let last = 0;
  return js.replace(/\\(?:u(d[89ab][0-9a-f]{2})\\u(d[c-f][0-9a-f]{2})|u([0-9a-f]{4})|u\{0*([0-9a-f]{1,6})\}|[^])/gi, (all: string, high: string | undefined, low: string | undefined, four: string | undefined, braced: string | undefined, at: number) => {
    const hex = four ?? braced;
    const ends = to === at;
    const end = at + all.length;
    to = (high || hex) && !ends && js.startsWith("-\\u", end) ? end + 1 : -1;
    if (ends || to >= 0) return all;
    const cp = high && low ? 0x10000 + ((parseInt(high, 16) - 0xd800) << 10) + (parseInt(low, 16) - 0xdc00) : hex ? parseInt(hex, 16) : -1;
    if (cp < 0 || cp > 0x10ffff || (cp >= 0xd800 && cp <= 0xdfff)) return all;
    if (cp === 0x20e3 && last !== at && !/[0-9#*\uFE0F]/.test(js[at - 1] ?? "")) return all;
    last = end;
    return String.fromCodePoint(cp);
  });
}

const DECL = /(^|[{;\s])(-{0,2}[a-zA-Z][a-zA-Z0-9_-]*)\s*:\s*([^;{}]+)/g;

/** Each declaration in some CSS, with its offset. A selector's pseudo-class (`a:hover {`) is not one. */
function declarations(clean: string): { prop: string; value: string; at: number }[] {
  const out: { prop: string; value: string; at: number }[] = [];
  for (const m of clean.matchAll(DECL)) {
    if (clean[m.index! + m[0].length] === "{") continue;
    out.push({ prop: m[2]!.toLowerCase(), value: m[3]!.trim(), at: m.index! + m[1]!.length });
  }
  return out;
}

/** A value with every `var(--name` opening taken out: what is left is the fallbacks (and the rest of the value). */
const unvar = (v: string) => v.replace(/var\(\s*--[a-zA-Z0-9_-]+\s*(?:\)|,)/g, " ");

/**
 * A value with each `calc()`, `clamp()`, `min()` and `max()` taken out, whatever is inside: a size or a line height, never a
 * family. Null when one has no end. The hub's `without_math` reads the same.
 */
function withoutMath(v: string): string | null {
  let out = "";
  let depth = 0;
  // The next `(` or `)`, with the name before a `(`.
  let from = 0;
  for (const m of v.matchAll(/(?<![\w\u0080-\uffff-])([\w\u0080-\uffff-]*)\(|\)/g)) {
    if (depth > 0) depth += m[0] === ")" ? -1 : 1;
    else if (m[1] !== undefined && /^(?:calc|clamp|min|max)$/i.test(m[1])) {
      out += `${v.slice(from, m.index)} `;
      depth = 1;
    } else continue;
    from = m.index! + m[0].length;
  }
  return depth > 0 ? null : out + v.slice(from);
}

/** Whether a `font:` shorthand names only the kit's families. */
function fontShorthandOk(v: string): boolean {
  let ok = true;
  const unquoted = v.replace(/var\(\s*--u-[a-z0-9-]+\s*\)/gi, " ").replace(/"([^"]*)"|'([^']*)'/g, (_, a: string | undefined, b: string | undefined) => {
    if (!FAMILY_OK.test((a ?? b ?? "").trim())) ok = false;
    return " ";
  });
  if (!ok || /var\(/i.test(unquoted)) return false;
  const rest = withoutMath(unquoted);
  if (rest === null) return false;
  // Families written out without quotes: what is left of each comma part once its sizes and keywords go.
  return rest
    .split(",")
    .map((f) => f.split(/[\s/]+/).filter((w) => w && !FONT_WORD.test(w)).join(" "))
    .every((f) => !f || FAMILY_OK.test(f));
}

/** The lines `html` starts each of, for finding a line by binary search. */
function lineStarts(html: string): number[] {
  const out = [0];
  for (let i = html.indexOf("\n"); i >= 0; i = html.indexOf("\n", i + 1)) out.push(i + 1);
  return out;
}

/**
 * Every `var(--u-…)` in `text`: where it starts, and its name as written. `--U-` too, which is no token: a custom
 * property's case counts. One whose name is not written whole (`var(--u-tint-${tone})`) is left out. The hub's
 * `kit_vars` reads the same.
 */
function kitVars(text: string): { at: number; name: string }[] {
  return [...text.matchAll(/var\([ \t\n\r\f]*(--u-[A-Za-z0-9_-]*)(?![A-Za-z0-9_-])[ \t\n\r\f]*(?=[),])/gi)].map((m) => ({ at: m.index!, name: m[1]! }));
}

/** Whether what is at `at` is in the value of a `background` or a `background-color`, looked for a little way back. */
function asGround(text: string, at: number): boolean {
  const run = /[^;{}"'`<>]*$/.exec(text.slice(Math.max(0, at - 240), at))![0];
  return /^\s*background(?:-color)?\s*:/i.test(run);
}

/** The most of a tag, of a value or of a call that {@link kit3Sign} reads at one place, and how much of it is read again where that was not its end. */
const SIGN_LOOK_MOST = 4096;
const SIGN_LOOK_AGAIN = 256;
/** How many links of `a.b.c` are followed back to what it is given to. */
const SIGN_LINKS_MOST = 8;

/** The tones kit 3 adds to `data-tone`. `fault` is kit 2's too. */
const KIT3_TONES = ["ok", "warn", "info", "merged", "muted"];
/** The icons kit 3 adds. */
const KIT3_ICONS = KIT_ICON_NAMES.filter((n) => !ICON_NAMES.includes(n));

/** Which of ASCII `of` has: a look-up, since a hostile Page has millions of characters to ask about and a RegExp each is slow. */
const asciiOf = (of: RegExp) => Uint8Array.from({ length: 128 }, (_, i) => (of.test(String.fromCharCode(i)) ? 1 : 0));
const IDENT = asciiOf(/[A-Za-z0-9_-]/);
const isIdent = (c: string | undefined) => c !== undefined && IDENT[c.charCodeAt(0)] === 1;
const isQuote = (c: string | undefined) => c === '"' || c === "'" || c === "`";

/** Past the whitespace from `i`, and back over the whitespace before `i`, as a script reads it: U+2028 and a no-break space too. */
const past = (s: string, i: number): number => pastJs(s, i);
const back = (s: string, i: number): number => backJs(s, i);

/** Past the whitespace from `i` as HTML reads it, which is ASCII's alone. */
function pastHtml(s: string, i: number): number {
  while (isSpace(s[i])) i++;
  return i;
}

/**
 * The comments a Page's scripts hold, each by where it ends (its line's spaces at the end left out) and where it starts: a
 * script's as {@link readJs} reads them, a `<!--` too where it is no module, and those of what is between the scripts
 * ({@link commentsBetween}), where a handler may have some. One look at the whole Page. The hub's `comments_of`.
 */
function commentsOf(html: string): Map<number, number> {
  const found = new Map<number, number>();
  let from = 0;
  for (const s of parse(html).scripts) {
    if (!s.text) continue;
    commentsBetween(found, html.slice(0, s.at), from);
    readJs(s.text, s.module, (part, at, end) => {
      if (part === "comment") found.set(back(html, s.at + end), s.at + at);
    });
    from = s.at + s.text.length;
  }
  commentsBetween(found, html, from);
  return found;
}

/**
 * The comments from `from` to the end of `s`, which is no script's, put in `found`: its strings passed over. A string is
 * taken to end with its line at the latest, so an apostrophe in a Page's words hides no more than the rest of its line; the
 * `//` of an address is none. A string's line and a `//`'s end at each of a script's line ends. The hub's `comments_between`.
 */
function commentsBetween(found: Map<number, number>, s: string, from: number): void {
  let closes = true;
  for (let i = from; i < s.length; ) {
    if (isQuote(s[i])) i = stringOnLine(s, i);
    else if (s[i] === "\\") i += 2;
    else if (s[i] === "/" && s[i + 1] === "/" && s[i - 1] !== ":") {
      const end = lineEnd(s, i, s.length);
      found.set(back(s, end), i);
      i = end;
    } else if (closes && s[i] === "/" && s[i + 1] === "*") {
      const close = s.indexOf("*/", i + 2);
      closes = close >= 0;
      if (closes) found.set(close + 2, i);
      i = closes ? close + 2 : i + 2;
    } else i++;
  }
}

/** Back over the whitespace and the `comments` before `i`. */
function behind(s: string, comments: Map<number, number>, i: number): number {
  for (;;) {
    const at = back(s, i);
    const start = comments.get(at);
    if (start === undefined) return at;
    i = start;
  }
}

/** The run of a name's characters from `at`. */
function runOf(s: string, at: number, name: (c: string | undefined) => boolean): string {
  let i = at;
  while (name(s[i])) i++;
  return s.slice(at, i);
}

/** Each place `word` stands whole in `s`, by what its names are made of. */
function* words(s: string, word: string, name: (c: string | undefined) => boolean): Generator<number> {
  for (let at = s.indexOf(word); at >= 0; at = s.indexOf(word, at + word.length)) if (!name(s[at - 1]) && !name(s[at + word.length])) yield at;
}

/** How long the escape at `i` of a script's string is: its `\` and what that takes, a CRLF whole. The hub's `escape_len`. */
const escapeLength = (s: string, i: number) => (s[i + 1] === "\r" && s[i + 2] === "\n" ? 3 : 2);

/** Before where no `'`, and no `"`, closes what one opened: their line was read to its end once. One pass keeps it, so as to take linear time. */
type LeftOpen = { "'": number; '"': number };
const leftOpen = (): LeftOpen => ({ "'": 0, '"': 0 });

/**
 * Where the string a quote opens at `at` ends, and whether its closing quote is what ends it: past that quote, at the line's
 * end where a `'` or `"` is left open, or at `stop`. A U+2028 and a U+2029 may stand in a string that is closed, and end the
 * line of one that is not. The hub's `string_end`.
 */
function stringEnd(s: string, at: number, stop: number, open: LeftOpen): { end: number; closed: boolean } {
  const quote = s[at] as "'" | '"' | "`";
  /** The first U+2028 or U+2029 in it. */
  let wide = -1;
  let i = at + 1;
  for (; i < stop; i++) {
    const c = s[i]!;
    if (c === quote) return { end: i + 1, closed: true };
    if (c === "\\") i += escapeLength(s, i) - 1;
    else if (quote === "`" || !isLineEnd(c)) continue;
    else if (c === "\n" || c === "\r") break;
    else if (at < open[quote]) return { end: i, closed: false };
    else if (wide < 0) wide = i;
  }
  // Nothing says what is past a `stop` short of the Page's end.
  if (quote === "`" || (i >= stop && stop < s.length)) return { end: stop, closed: false };
  const end = Math.min(i, stop);
  open[quote] = end;
  return { end: wide < 0 ? end : wide, closed: false };
}

/** Where the string a quote opens at `at` between a Page's scripts ends: past its closing quote, or with its line, whatever its quote. The hub's `string_on_line`. */
function stringOnLine(s: string, at: number): number {
  let i = at + 1;
  while (i < s.length && !isLineEnd(s[i])) {
    if (s[i] === s[at]) return i + 1;
    i += s[i] === "\\" && !isLineEnd(s[i + 1]) ? 2 : 1;
  }
  return Math.min(i, s.length);
}

/**
 * Where the script expression from `from` ends, and whether that is its end: at the bracket that closes what it is in,
 * or a `;`; and, unless it is a call's (`args`), at a `,` or at the end of a line, each of a script's own, that the next
 * does not go on with.
 */
function exprEnd(s: string, from: number, args: boolean): { end: number; whole: boolean } {
  const stop = Math.min(s.length, from + SIGN_LOOK_MOST);
  let depth = 0;
  let last = "";
  const open = leftOpen();
  let i = from;
  while (i < stop) {
    const c = s[i]!;
    if (isQuote(c)) {
      i = stringEnd(s, i, stop, open).end;
      last = c;
      continue;
    }
    if (c === "(" || c === "[" || c === "{") depth++;
    else if (c === ")" || c === "]" || c === "}") {
      if (!depth) return { end: i, whole: true };
      depth--;
    } else if (!depth && (c === ";" || (c === "," && !args))) return { end: i, whole: true };
    else if (isLineEnd(c) && !depth && !args && last) {
      const next = past(s, i);
      if (!"=?:&|+>.!".includes(last) && !(next < s.length && "?:&|+.".includes(s[next]!))) return { end: i, whole: true };
      i = next;
      continue;
    }
    if (!isJsSpace(c) && !isWide(c)) last = c;
    i++;
  }
  return { end: stop, whole: stop === s.length };
}

/** One of `names` that a string from `from` to `to` says, or begins to where a script puts the rest after a `-` (`"chevron-" + way`). */
function said(s: string, from: number, to: number, names: readonly string[]): string | null {
  for (let at = from; at < to && at < s.length; at++) {
    if (!isQuote(s[at])) continue;
    const word = runOf(s, at + 1, isIdent);
    const end = at + 1 + word.length;
    const closed = isQuote(s[end]) || s[end] === "\\";
    if (closed && names.includes(word)) return word;
    if (!word.endsWith("-") || !(s.startsWith("${", end) || (closed && s[past(s, end + 1)] === "+"))) continue;
    const name = names.find((n) => n.startsWith(word));
    if (name) return name;
  }
  return null;
}

/** The expressions one pass looks in for `names`, each part of the Page looked in once: one inside another already read is passed over. */
class Looks {
  readonly names: readonly string[];
  private read = 0;

  constructor(names: readonly string[]) {
    this.names = names;
  }

  /** What the expression from `from` says of them, and where it ends when it was read and its end was seen. */
  at(s: string, from: number, args: boolean): { name: string | null; close: number | null } {
    if (from < this.read) return { name: null, close: null };
    const { end, whole } = exprEnd(s, from, args);
    this.read = whole ? end : end - SIGN_LOOK_AGAIN;
    return { name: said(s, from, end, this.names), close: whole ? end : null };
  }

  /** What the attribute's value from `at` says of them, looked in once too. */
  value(s: string, at: number): string | null {
    if (at < this.read) return null;
    const v = valueAt(s, at);
    const name = valueSays(s, v, this);
    this.read = Math.max(this.read, v.to < at + SIGN_LOOK_MOST ? v.to : v.to - SIGN_LOOK_AGAIN);
    return name;
  }
}

/** An attribute's value, in the markup or in what a script writes; `next`: where to read on. */
interface Value {
  from: number;
  to: number;
  next: number;
  /** The string it is in ends where it starts (`'name="' + name`): the rest of the expression, not a value. */
  joined: boolean;
}

/** The value of an attribute from just past its `=`: its quotes escaped or not, a `${…}` in it kept whole. */
function valueAt(s: string, at: number): Value {
  const joined = (i: number): Value => ({ from: i, to: i, next: i, joined: true });
  let i = pastHtml(s, at);
  const escaped = s[i] === "\\" && isQuote(s[i + 1]);
  if (escaped) i++;
  if (s[i] === "`") return joined(i + 1);
  const quote = s[i] === '"' || s[i] === "'" ? s[i]! : null;
  if (quote) {
    i++;
    // Another quote ends the string only where a `+` goes on from it.
    if (isQuote(s[i]) && (escaped || s[i] !== quote) && s[past(s, i + 1)] === "+") return joined(i + 1);
    const on = past(s, i);
    if (s[on] === "+") return joined(on);
  }
  const stop = Math.min(s.length, at + SIGN_LOOK_MOST);
  let j = i;
  while (j < stop) {
    const c = s[j]!;
    if (c === "$" && s[j + 1] === "{") {
      j = exprEnd(s, j + 2, true).end + 1;
      continue;
    }
    if (quote ? c === quote && (!escaped || s[j - 1] === "\\") : isSpace(c) || c === ">" || c === "]" || c === "\\" || isQuote(c)) return { from: i, to: quote && escaped ? j - 1 : j, next: quote ? j + 1 : j, joined: false };
    j++;
  }
  const end = Math.min(j, s.length);
  return { from: i, to: end, next: end, joined: false };
}

/** Which of `names` a value is, the whole of it. */
function valueIs(s: string, v: Value, names: readonly string[]): string | null {
  const whole = s.slice(v.from, v.to);
  return !v.joined && names.includes(whole) ? whole : null;
}

/** Which of the names looked for a value says: the whole of it, or in what a script puts in it. */
function valueSays(s: string, v: Value, looks: Looks): string | null {
  if (v.joined) return looks.at(s, v.from, false).name;
  return valueIs(s, v, looks.names) ?? said(s, Math.max(0, v.from - 1), v.to, looks.names);
}

/**
 * A token of kit 3's, by its whole name wherever it is said (`var(…)`, `getPropertyValue("--u-merged")`), or one a
 * script puts together that may be (`--u-${tone}`, `"--u-tint-" + tone`), which is not `sure`.
 */
function tokenSign(s: string, sure: boolean): string | null {
  for (let at = s.indexOf("--u-"); at >= 0; at = s.indexOf("--u-", at + 4)) {
    if (isIdent(s[at - 1])) continue;
    const name = `--u-${runOf(s, at + 4, isIdent)}`;
    const end = at + name.length;
    if (KIT3_TOKENS.includes(name)) return `var(${name})`;
    if (sure) continue;
    const goesOn = s.startsWith("${", end) || (isQuote(s[end]) && s[past(s, end + 1)] === "+");
    if (name.startsWith("--u-tint-") || (goesOn && KIT3_TOKENS.some((t) => t.startsWith(name)))) return `${name}…`;
  }
  return null;
}

/** What `setAttribute("…"` is called on, where the quoted word at `at` is the attribute it names: its name, empty when it has none. */
function setOn(s: string, at: number): string | null {
  if (!isQuote(s[at - 1])) return null;
  const open = back(s, at - 1);
  if (s[open - 1] !== "(") return null;
  const end = back(s, open - 1);
  const word = ["setAttribute", "toggleAttribute"].find((w) => end >= w.length && s.startsWith(w, end - w.length));
  return word ? (objectBefore(s, end - word.length)?.name ?? "") : null;
}

const tagPart = (c: string) => isSpace(c) || isQuote(c) || "=/\\+()$".includes(c);
const TONED = "<pill-icon data-tone>";

/**
 * What a `<pill-icon` tag has of kit 3's, from just past the word, and where to look for the next: its quotes read as
 * HTML reads them, so a `>` or a `name=` in another attribute's value is that value's. `sure`: its name alone, written
 * out.
 */
function iconTag(s: string, from: number, looks: Looks, sure: boolean): { sign: string | null; next: number } {
  if (isIdent(s[from])) return { sign: null, next: from };
  const stop = Math.min(s.length, from + SIGN_LOOK_MOST);
  let i = from;
  while (i < stop) {
    const c = s[i]!;
    if (c === ">") return { sign: null, next: i + 1 };
    if (c === "$" && s[i + 1] === "{") {
      const { end } = exprEnd(s, i + 2, true);
      if (!sure && s.slice(i, end).includes("data-tone")) return { sign: TONED, next: end };
      i = end + 1;
      continue;
    }
    if (tagPart(c)) {
      i++;
      continue;
    }
    const start = i;
    while (i < stop && s[i] !== ">" && !tagPart(s[i]!)) i++;
    const name = s.slice(start, i).toLowerCase();
    if (!sure && name === "data-tone") return { sign: TONED, next: i };
    const eq = pastHtml(s, i);
    if (s[eq] !== "=") continue;
    const value = valueAt(s, eq + 1);
    const icon = name !== "name" ? null : sure ? valueIs(s, value, looks.names) : valueSays(s, value, looks);
    if (icon) return { sign: `<pill-icon name="${icon}">`, next: value.next };
    i = value.next;
  }
  return { sign: null, next: stop === s.length ? stop : stop - SIGN_LOOK_AGAIN };
}

/**
 * A `<pill-icon>` tag of kit 3's: one named for an icon it adds; or, not `sure`, one a script chooses the name of, or
 * with a tone, kit 3's alone. `lower`: the Page in lowercase, its offsets the same.
 */
function iconTagSign(s: string, lower: string, sure: boolean): string | null {
  const looks = new Looks(KIT3_ICONS);
  for (let at = lower.indexOf("<pill-icon"); at >= 0; ) {
    const { sign, next } = iconTag(s, at + "<pill-icon".length, looks, sure);
    if (sign) return sign;
    at = lower.indexOf("<pill-icon", next);
  }
  return null;
}

/**
 * An icon of kit 3's a script gives to something called an icon (`icon("check")`, `icon: "check"`, what
 * `iconOf(state) {…}` answers, `h("pill-icon", { name: "check" })`), or sets as a `name`.
 */
function iconSign(s: string, lower: string): string | null {
  let looks = new Looks(KIT3_ICONS);
  for (let at = lower.indexOf("icon"), end = 0; at >= 0; at = lower.indexOf("icon", end)) {
    end = at + 4 + runOf(s, at + 4, isJsIdent).length;
    const quoted = isQuote(s[end]);
    let on = past(s, end + (quoted ? 1 : 0));
    if (!quoted && s.startsWith("?.", on)) on = past(s, on + 2);
    let start = at;
    while (isJsIdent(s[start - 1])) start--;
    const before = s[start - 1];
    let name: string | null = null;
    if (s[on] === "(" && !quoted) {
      const args = looks.at(s, on + 1, true);
      name = args.name;
      // A function of that name: what its body answers.
      if (!name && args.close !== null && s[args.close] === ")") {
        const body = past(s, args.close + 1);
        if (s[body] === "{") name = looks.at(s, body + 1, true).name;
      }
    } else if (s[on] === "," && quoted && end === at + 4 && s.startsWith("pill-", at - 5) && isQuote(s[at - 6])) {
      const args = looks.at(s, on + 1, true);
      name = args.name;
      if (!name && args.close !== null && s.slice(on, args.close).includes("data-tone")) return TONED;
    } else if (s[on] === ":" && (quoted || (before !== "-" && before !== "."))) {
      // Not a selector's (`.row-icon:hover`).
      name = looks.at(s, on + 1, false).name;
    } else if (s[on] === "=" && s[on + 1] !== "=" && s[on + 1] !== ">") {
      name = s[on + 1] === '"' || s[on + 1] === "'" ? looks.value(s, on + 1) : looks.at(s, on + 1, false).name;
    }
    if (name) return `<pill-icon name="${name}">`;
  }
  looks = new Looks(KIT3_ICONS);
  for (const at of words(s, "name", isIdent)) {
    const on = past(s, at + 5);
    if (!isQuote(s[at + 4]) || s[on] !== "," || setOn(s, at) === null) continue;
    const { name } = looks.at(s, on + 1, true);
    if (name) return `<pill-icon name="${name}">`;
  }
  return null;
}

/** The name what starts at `at` is assigned to (`const u = pill.ui`). */
function assignedTo(s: string, at: number): string | null {
  const eq = back(s, at);
  if (eq < 2 || s[eq - 1] !== "=" || "=!<>".includes(s[eq - 2]!)) return null;
  const end = back(s, eq - 1);
  let start = end;
  while (isJsIdent(s[start - 1])) start--;
  return s.slice(start, end) || null;
}

/**
 * A state said as kit 3 says it: `data-tint` or `data-spin`; `data-tone` with a tone kit 3 adds; or any tone on an icon
 * a script makes (`const i = document.createElement("pill-icon")`, then `i`'s, close by).
 */
function toneSign(s: string): string | null {
  for (const word of ["data-tint", "data-spin"]) for (const _ of words(s, word, isIdent)) return word;
  // Where scripts make icons, by the names they give them, in order.
  const made: { name: string; at: number }[] = [];
  for (const at of words(s, "pill-icon", isIdent)) {
    if (!isQuote(s[at - 1]) || !isQuote(s[at + "pill-icon".length])) continue;
    const least = Math.max(0, at - 64);
    let start = at - 1;
    while (start > least && (isJsIdent(s[start - 1]) || isSpace(s[start - 1]) || s[start - 1] === "." || s[start - 1] === "(")) start--;
    const name = assignedTo(s, start);
    if (name) made.push({ name, at });
  }
  const anIcon = (name: string, at: number) => {
    let [lo, hi] = [0, made.length];
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (made[mid]!.at < at) lo = mid + 1;
      else hi = mid;
    }
    while (lo > 0 && at - made[lo - 1]!.at < 512) if (made[--lo]!.name === name) return true;
    return false;
  };
  let looks = new Looks(KIT3_TONES);
  for (const at of words(s, "data-tone", isIdent)) {
    const on0 = setOn(s, at);
    if (on0 !== null && anIcon(on0, at)) return TONED;
    const end = at + "data-tone".length;
    const quoted = isQuote(s[end]);
    const on = past(s, end + (quoted ? 1 : 0));
    let tone: string | null = null;
    if (s[on] === "=" && !quoted && s[on + 1] !== "=") tone = looks.value(s, on + 1);
    else if (quoted && (s[on] === "," || s[on] === ":")) tone = looks.at(s, on + 1, s[on] === ",").name;
    if (tone) return `data-tone="${tone}"`;
  }
  looks = new Looks(KIT3_TONES);
  for (const at of words(s, "dataset", isJsIdent)) {
    const m = memberAfter(s, at + "dataset".length);
    if (!m) continue;
    if (m.name === "tint" || m.name === "spin") return `data-${m.name}`;
    const on = past(s, m.end);
    if (m.name !== "tone" || s[on] !== "=" || s[on + 1] === "=") continue;
    const of = objectBefore(s, at);
    if (of && anIcon(of.name, at)) return TONED;
    const tone = looks.at(s, on + 1, false).name;
    if (tone) return `data-tone="${tone}"`;
  }
  return null;
}

/**
 * How the word from `at` to `end` is reached: where the object it is a member of ends, and where what follows starts
 * (`ui.tabs`, `ui?.tabs`, `ui["tabs"]`). Null: it stands bare, or is spread.
 */
function reached(s: string, at: number, end: number): { object: number; after: number } | null {
  if (isQuote(s[at - 1]) && s[end] === s[at - 1]) {
    const open = back(s, at - 1);
    const close = past(s, end + 1);
    if (s[open - 1] !== "[" || s[close] !== "]") return null;
    let object = back(s, open - 1);
    if (object > 1 && s.startsWith("?.", object - 2)) object = back(s, object - 2);
    return isJsIdent(s[object - 1]) || s[object - 1] === ")" || s[object - 1] === "]" ? { object, after: close + 1 } : null;
  }
  const dot = back(s, at);
  if (s[dot - 1] !== "." || s[dot - 2] === ".") return null;
  return { object: back(s, s[dot - 2] === "?" ? dot - 2 : dot - 1), after: end };
}

/** Where the name of the object that ends at `end` stands: `ui`, or `x["ui"]`'s. */
function objectAt(s: string, end: number): { start: number; end: number } {
  if (s[end - 1] === "]") {
    end = back(s, end - 1);
    if (!isQuote(s[end - 1])) return { start: end, end };
    end--;
  }
  let start = end;
  while (isJsIdent(s[start - 1])) start--;
  return { start, end };
}

function objectName(s: string, end: number): string {
  const at = objectAt(s, end);
  return s.slice(at.start, at.end);
}

/** What scripts take out of an object by its name: `ui`, `menu`, or a helper with a name a Page may well have of its own. */
interface Taken {
  ui: boolean;
  menu: boolean;
  helper: string | null;
}

/** The helpers of kit 3's with names a Page may well have of its own. */
const PLAIN_HELPERS = ["tabs", "ago"];

/**
 * What a Page takes apart, in `const { ui: { tabs } } = pill` (`assigned`), and in a function's one parameter
 * (`({ tabs }) =>`, `given`). One pass, the braces of each matched as they close, so nothing is too long to be seen.
 */
function takenApart(s: string): { assigned: Taken; given: Taken } {
  const assigned: Taken = { ui: false, menu: false, helper: null };
  const given: Taken = { ui: false, menu: false, helper: null };
  const open: { at: number; taken: Taken }[] = [];
  const WORD = /[{}]|[A-Za-z0-9_$]+/g;
  for (let m = WORD.exec(s); m; m = WORD.exec(s)) {
    const at = m.index;
    const word = m[0];
    if (word === "{") open.push({ at, taken: { ui: false, menu: false, helper: null } });
    else if (word === "}") {
      const closed = open.pop();
      if (!closed) continue;
      const on = past(s, at + 1);
      const into: Taken[] = open.length ? [open[open.length - 1]!.taken] : [];
      if (s[on] === "=" && s[on + 1] !== "=" && s[on + 1] !== ">") into.push(assigned);
      else if (s[on] === ")") {
        const body = past(s, on + 1);
        if (s[back(s, closed.at) - 1] === "(" && (s[body] === "{" || s.startsWith("=>", body))) into.push(given);
      }
      for (const t of into) {
        t.ui ||= closed.taken.ui;
        t.menu ||= closed.taken.menu;
        t.helper ??= closed.taken.helper;
      }
    } else if (open.length && (word === "ui" || word === "menu" || PLAIN_HELPERS.includes(word))) {
      const end = at + word.length;
      const quoted = isQuote(s[at - 1]) && s[end] === s[at - 1] ? 1 : 0;
      const next = s[past(s, end + quoted)];
      const before = s[back(s, at - quoted) - 1];
      if (!(next === "," || next === "}" || next === ":" || next === "=") || before === ":" || before === "=" || before === ".") continue;
      const { taken } = open[open.length - 1]!;
      if (word === "ui") taken.ui = true;
      else if (word === "menu") taken.menu = true;
      else taken.helper ??= word;
    }
  }
  return { assigned, given };
}

/** Whether what ends before `at` is called there: `(`, or `?.(`. */
function called(s: string, at: number): boolean {
  const on = past(s, at);
  return s[on] === "(" || (s.startsWith("?.", on) && s[past(s, on + 2)] === "(");
}

/** A helper of kit 3's said as `pill.ui.` and its name, in brackets or with `?.` too. */
function saidHelper(s: string): string | null {
  const ofPill = (h: string, at: number) => {
    const by = reached(s, at, at + h.length);
    const ui = by && objectAt(s, by.object);
    const pill = ui && s.slice(ui.start, ui.end) === "ui" ? reached(s, ui.start, ui.end) : null;
    return !!pill && objectName(s, pill.object) === "pill";
  };
  for (const h of KIT3_HELPERS) for (const at of words(s, h, isJsIdent)) if (ofPill(h, at)) return `pill.ui.${h}`;
  return null;
}

/**
 * A helper of kit 3's a Page may reach. Five have names no Page has by chance: each counts wherever it is said. `tabs`
 * and `ago` are names stock Views give functions of their own, so each counts as `ui`'s (or as what the Page named
 * `pill.ui`), taken out of an object, or, where the Page hands `ui` on as a value, called on anything, since who took
 * it is not followed.
 */
function helperSign(s: string): string | null {
  for (const h of KIT3_HELPERS) if (!PLAIN_HELPERS.includes(h)) for (const _ of words(s, h, isJsIdent)) return `pill.ui.${h}`;
  const { assigned, given } = takenApart(s);
  let value = assigned.ui || given.ui;
  const named = new Set(["ui"]);
  for (const at of words(s, "ui", isJsIdent)) {
    const m = reached(s, at, at + 2);
    if (!m || memberAfter(s, m.after) || s[past(s, m.after)] === "[") continue;
    value = true;
    // `const u = window.pill.ui`: from where the whole of it starts, a few links back at most (each `ui` of
    // `ui.1.ui.1.…` looks again).
    let start = m.object - objectName(s, m.object).length;
    for (let n = 0; n < SIGN_LINKS_MOST; n++) {
      const o = objectBefore(s, start);
      if (!o || o.start >= start) break;
      start = o.start;
    }
    const name = assignedTo(s, start);
    if (name) named.add(name);
  }
  const taken = assigned.helper ?? (value ? given.helper : null);
  if (taken) return `{ ${taken} }`;
  for (const h of PLAIN_HELPERS) {
    for (const at of words(s, h, isJsIdent)) {
      const m = reached(s, at, at + h.length);
      if (!m) continue;
      if (named.has(objectName(s, m.object))) return `pill.ui.${h}`;
      const by = memberAfter(s, m.after);
      if (value && (called(s, m.after) || (by && ["call", "apply", "bind"].includes(by.name) && called(s, by.end)))) return `.${h}(`;
    }
  }
  return null;
}

/**
 * A menu as only kit 3's app opens it: under an `anchor`, or its items parted by `"-"`. An older app refuses the whole call
 * for an element as its anchor (none can be sent to it) and for `"-"` (it is no item), so the button does nothing. A plain
 * `{ x, y, w, h }` it takes and passes over; which one an `anchor` holds is not told here, so any is read as kit 3's. Told
 * where the Page calls a `menu` of anything, names `pill.menu` or takes `menu` out of an object, and somewhere says such an
 * `anchor` or such a `"-"`, since the options are often put together before the call. A comment before either hides neither.
 */
function menuSign(s: string): string | null {
  const asks = () => {
    for (const at of words(s, "menu", isJsIdent)) {
      const m = reached(s, at, at + 4);
      if (m && (objectName(s, m.object) === "pill" || called(s, m.after))) return true;
    }
    const { assigned, given } = takenApart(s);
    return assigned.menu || given.menu;
  };
  const comments = commentsOf(s);
  const sign = anchorSaid(s, comments) ? "pill.menu({ anchor })" : ruleSaid(s, comments) ? 'pill.menu(["-"])' : null;
  return sign && asks() ? sign : null;
}

/**
 * Whether a script puts an `anchor` beside `items` (`{ items, anchor: button }`), or in what a `menu(` is given: a Page may
 * well have an `anchor` of its own (a launch's date, a chart's `anchor: "middle"`). One pass, as {@link takenApart}'s.
 */
function anchorSaid(s: string, comments: Map<number, number>): boolean {
  const open: { menu: boolean; items: boolean; anchor: boolean }[] = [];
  const WORD = /[{}]|[A-Za-z0-9_$]+/g;
  for (let m = WORD.exec(s); m; m = WORD.exec(s)) {
    const at = m.index;
    const word = m[0];
    if (word === "{") {
      const paren = behind(s, comments, at) - 1;
      let of = s[paren] === "(" ? behind(s, comments, paren) : 0;
      if (of > 1 && s.startsWith("?.", of - 2)) of = behind(s, comments, of - 2);
      open.push({ menu: of > 3 && s.startsWith("menu", of - 4) && !isJsIdent(s[of - 5]), items: false, anchor: false });
    } else if (word === "}") {
      const closed = open.pop();
      if (closed?.anchor && (closed.menu || closed.items)) return true;
    } else if (open.length && (word === "items" || word === "anchor")) {
      const end = at + word.length;
      const quoted = isQuote(s[at - 1]) && s[end] === s[at - 1] ? 1 : 0;
      const before = s[behind(s, comments, at - quoted) - 1];
      const on = past(s, end + quoted);
      if ((before !== "{" && before !== ",") || !(s[on] === ":" || (!quoted && (s[on] === "," || s[on] === "}")))) continue;
      const holds = open[open.length - 1]!;
      if (word === "items") holds.items = true;
      else holds.anchor ||= s[on] !== ":" || !isQuote(s[past(s, on + 1)]);
    }
  }
  return false;
}

/**
 * Whether a script has `"-"` in a list beside what may be a menu's items (`[a, "-", b]`, `[a, late && "-", b]`), never
 * beside words or figures (`["", "-", "n/a"]`), or puts it at the end of one (`push("-")`).
 */
function ruleSaid(s: string, comments: Map<number, number>): boolean {
  const plain = (c: string | undefined) => isQuote(c) || (c !== undefined && c >= "0" && c <= "9");
  for (let at = s.indexOf("-"); at >= 0; at = s.indexOf("-", at + 1)) {
    if (!isQuote(s[at - 1]) || s[at + 1] !== s[at - 1]) continue;
    const start = behind(s, comments, at - 1);
    const before = s[start - 1];
    const then = past(s, at + 2);
    const next = s[then];
    // What is before the `[`, `,` or `(` it follows.
    const on = behind(s, comments, start - 1);
    const of = s[on - 1];
    if ((next === "," && !plain(s[past(s, then + 1)])) || next === "]") {
      // Not a key (`marks["-"]`).
      if (before === "[" && (next === "," || !(isJsIdent(of) || of === ")" || of === "]"))) return true;
      if ((before === "," && !isQuote(of)) || (before === "&" && s[start - 2] === "&")) return true;
    }
    // After an item (`push({ … }, "-")`), never what a `replace(/ /g, "-")` puts in.
    if (before === "," && next === ")" && of === "}") return true;
    if (before === "(" && (next === "," || next === ")") && ["push", "unshift"].some((w) => on >= w.length && s.startsWith(w, on - w.length))) return true;
  }
  return false;
}

/** The Page in lowercase, its offsets the same. */
const lowered = (html: string) => html.replace(/[A-Z]+/g, (w) => w.toLowerCase());

/**
 * What a Page says that is kit 3's and nothing else: a token by its whole name, a class, a `<pill-icon>`'s own `name`,
 * or `pill.ui.` and a helper. A hub that offers kit 2 refuses a Page for one of these, and no other. The hub's
 * `kit3_sure_sign` finds the same.
 */
export function kit3SureSign(html: string): string | null {
  const cls = () => {
    for (const m of html.matchAll(/(?<![A-Za-z0-9_-])u-[A-Za-z0-9_-]*/g)) if (KIT3_CLASSES.has(m[0])) return `.${m[0]}`;
    return null;
  };
  return tokenSign(html, true) ?? cls() ?? iconTagSign(html, lowered(html), true) ?? saidHelper(html);
}

/**
 * The first thing of kit 3's a Page is found to use: a sure sign, else one it leans on, which may be the Page's own (a
 * tone, an icon or a token put together by a script, a helper through another name, a menu's anchor or rule). One look at the text, comments and
 * scripts too, linear in it. The hub's `kit3_sign` finds the same. What only running the Page tells (`ICON[state]`,
 * `pill.ui[name]`) the hub's smoke check refuses.
 */
export function kit3Sign(html: string): string | null {
  const sure = kit3SureSign(html);
  if (sure) return sure;
  const lower = lowered(html);
  return tokenSign(html, false) ?? iconTagSign(html, lower, false) ?? iconSign(html, lower) ?? toneSign(html) ?? helperSign(html) ?? menuSign(html);
}

/**
 * The kit a Page needs on a hub that offers `offered`: 3 when it uses anything of kit 3's, else 2. Where kit 3 is
 * offered any sign of it counts: a 3 too many keeps the Page from an older app until it updates; a 2 too many draws it
 * broken there. Where it is not, only a sure sign does. The hub's `kit_needed` answers the same.
 */
export function kitNeeded(html: string, offered: number = KIT_VERSION): number {
  return (offered >= 3 ? kit3Sign(html) : kit3SureSign(html)) === null ? KIT_LEAST : 3;
}

const LOCATION = /\blocation\s*(?:\.\s*(?:reload|assign|replace)\s*\(|(?:\.\s*(?:href|pathname|search|protocol|host|hostname|port|origin))?\s*=(?!=))/g;

/** Whether the `location` at `at` in `js` is the document's own (not a property of something else, not a new name). */
function ownLocation(js: string, at: number): boolean {
  const before = js.slice(Math.max(0, at - 40), at);
  if (/\b(?:let|const|var)\s+$/.test(before)) return false;
  return !/[\w$.]\s*$/.test(before) || /\b(?:window|self|globalThis|document)\s*\.\s*$/.test(before);
}

/** Whether a URL is one a Page would reach outside itself with, its head read as a browser reads it. The hub's `external`. */
function external(url: string): boolean {
  const head = url.replace(/^[\p{White_Space}\p{Cc}]+/u, "").slice(0, 200).replace(/[\t\n\r]/g, "").replace(/\\/g, "/");
  return /^(?:https?:|wss?:|ftp:|\/\/)/i.test(head);
}

/**
 * Where a style's `image-set(` are that name an address outside the Page in a string before their first `)`, in order, and
 * the first such address of each. One pass from its end, so that many with no `)` are read in linear time: what the strings
 * from a quote on name is that quote's string, or what those after it do. The hub's `far_pictures`.
 */
function farPictures(css: string): { at: number; far: string }[] {
  const out: { at: number; far: string }[] = [];
  if (!/image-set\(/i.test(css)) return out;
  /** The quotes since the last `)`, the last first: where the first address that the strings from each on name starts and ends. */
  let far: ([number, number] | null)[] = [];
  /** Which of them were the last `"` and the last `'`. */
  let ends = new Map<string, { at: number; nth: number }>();
  let close = css.length;
  for (let i = css.length - 1; i >= 0; i--) {
    const c = css[i]!;
    if (c === ")") {
      far = [];
      ends = new Map();
      close = i;
    } else if (c === '"' || c === "'") {
      const end = ends.get(c);
      const to = end?.at ?? close;
      ends.set(c, { at: i, nth: far.length });
      far.push(external(css.slice(i + 1, to)) ? [i + 1, to] : end ? (far[end.nth - 1] ?? null) : null);
    } else if (c === "(" && far.length && /^image-set$/i.test(css.slice(Math.max(0, i - 9), i))) {
      const first = far[far.length - 1];
      if (first) out.push({ at: i - 9, far: css.slice(...first) });
    }
  }
  return out.reverse();
}

/** A string literal of a script: where it starts, inside its quotes, and its text. `sure`: whether {@link readJs} reads a string there too, and not what is after a template inside another. */
type Literal = { text: string; at: number; sure: boolean };

/**
 * The string literals of a script, in order: those its quotes make one after the other, its comments and regexes blanked,
 * and those {@link readJs} tells that these pass over, which a template puts in. The first alone see a tag in a template
 * inside another. The hub's `literals` reads alike.
 */
function literals(s: Script): Literal[] {
  const js = s.text;
  const sure: Literal[] = [];
  const { parts, ends } = readOnce(s);
  for (let p = 0; p < parts.length; p++) {
    const from = ends[2 * p]!;
    const to = ends[2 * p + 1]!;
    // What follows a `${…}` in a template starts past its `}`, and only a template has a `${` right past what is told of it.
    if (parts[p] === "string" && js[from - 1] !== "}") sure.push({ text: js.slice(from, js.startsWith("${", to) ? to + 2 : to), at: from, sure: true });
  }
  const out: Literal[] = [];
  let k = 0;
  for (const l of quoted(blankParts(s, "comment regex"))) {
    while (k < sure.length && sure[k]!.at < l.at) out.push(sure[k++]!);
    const same = sure[k]?.at === l.at;
    if (same) k++;
    out.push({ ...l, sure: same });
  }
  while (k < sure.length) out.push(sure[k++]!);
  return out;
}

/** What is between the quotes of `js`, each taken with the next of its kind wherever they stand, and where it starts. */
function* quoted(js: string): Generator<{ text: string; at: number }> {
  const n = js.length;
  for (let i = 0; i < n; i++) {
    const q = js[i];
    if (q !== '"' && q !== "'" && q !== "`") continue;
    let j = i + 1;
    while (j < n && js[j] !== q) {
      if (q !== "`" && js[j] === "\n") break;
      j += js[j] === "\\" ? escapeLength(js, j) : 1;
    }
    const end = Math.min(j, n);
    yield { text: js.slice(i + 1, end), at: i + 1 };
    i = end;
  }
}

/** A string's text as its script reads it, the line ends it is written over (a `\` and the line end after it) left out: they are no part of it. The hub's `joined_lines`. */
const joinedLines = (text: string) => (text.includes("\\") ? text.replace(/\\(\r\n|[^])/g, (all, c: string) => (isLineEnd(c[0]) ? "" : all)) : text);

/** The words before a URL in a script that load or call it. An `open(` does too, but Pill's own ({@link loads}), and an `action` that is a name of its own ({@link saysLoad}). */
const LOADS = /fetch|websocket|eventsource|sendbeacon|xmlhttprequest|import\(|importscripts|src|href|url\(|location/i;
/** What {@link saysLoad} may say yes to: one look that most of what it is asked never gets past. */
const MAY_LOAD = new RegExp(`${LOADS.source}|action`, "i");

/** The words just before `at` on its line, at most 80 bytes of them, as the hub counts. */
function before(js: string, at: number): string {
  let from = at;
  for (let left = 80; from > 0 && js[from - 1] !== "\n"; ) {
    const c = js.charCodeAt(from - 1);
    const pair = c >= 0xdc00 && c <= 0xdfff && from > 1;
    left -= c < 0x80 ? 1 : c < 0x800 ? 2 : pair ? 4 : 3;
    if (left < 0) break;
    from -= pair ? 2 : 1;
  }
  return js.slice(from, at);
}

/** Whether `c` may be part of a name in a script: any letter past ASCII too (`\u00e9pill` is no `pill`), and a private name's `#`. */
const inName = (c: string | undefined) => c !== undefined && (c > "\x7f" ? !isWide(c) : IN_NAME[c.charCodeAt(0)] === 1);
const IN_NAME = asciiOf(/[A-Za-z0-9_$#]/);
/** The spaces past ASCII, which end a name. The hub's `wide_space`. */
const isWide = (c: string) => c > "\x7f" && /[\p{White_Space}\ufeff]/u.test(c);

/** Back over the spaces before `i`, and over the spaces from `i`. */
function backJs(js: string, i: number): number {
  while (i > 0 && (isJsSpace(js[i - 1]) || isWide(js[i - 1]!))) i--;
  return i;
}
function pastJs(js: string, i: number): number {
  while (i < js.length && (isJsSpace(js[i]) || isWide(js[i]!))) i++;
  return i;
}

/** Whether one of `words` (a RegExp's alternatives) ends at `end` in `js`, whole and no property's name. The hub's `ends_in_word`. */
function endsInWord(js: string, end: number, words: RegExp): boolean {
  let at = end;
  while (at > 0 && end - at < 10 && /[a-z]/.test(js[at - 1]!)) at--;
  return words.test(js.slice(at, end)) && !inName(js[at - 1]) && js[backJs(js, at) - 1] !== ".";
}

/** What stands before a name that starts after `end`, the `*` of a generator (`function* pill`) left out. The hub's `before_star`. */
const beforeStar = (js: string, end: number) => (js[end - 1] === "*" ? backJs(js, end - 1) : end);

/** How far past a scheme is looked for what joins it, in bytes, as the hub counts. */
const JOIN_MOST = 256;

/**
 * Where the spaces and comments from `from`, which is past something on its line, end: null if they are still going at
 * `most`, short of the script's own end. `module`: the script is one. The hub's `past_gap`.
 */
function pastGap(js: string, from: number, most: number, module: boolean): number | null {
  const ended = most === js.length ? most : null;
  let lineStart = false;
  let i = from;
  for (;;) {
    for (; i < most && (isJsSpace(js[i]) || isWide(js[i]!)); i++) lineStart ||= isLineEnd(js[i]);
    if (i >= most) return ended;
    if (js.startsWith("//", i) || (!module && htmlComment(js, i, lineStart))) {
      i = lineEnd(js, i, most);
      continue;
    }
    if (!js.startsWith("/*", i)) return i;
    const end = js.slice(i + 2, most).indexOf("*/");
    if (end < 0) return ended;
    lineStart ||= LINE_END.test(js.slice(i, i + end + 4));
    i += end + 4;
  }
}

/** Whether the `pill` that ends at `end` is the global one: no part of a longer name, and no other object's. The hub's `global_pill`. */
function globalPill(js: string, end: number): boolean {
  const at = end - 4;
  if (at < 0 || js.slice(at, end) !== "pill" || inName(js[at - 1])) return false;
  const dot = backJs(js, at);
  if (js[dot - 1] !== ".") return true;
  const last = backJs(js, js[dot - 2] === "?" ? dot - 2 : dot - 1);
  let j = last;
  while (j > 0 && inName(js[j - 1])) j--;
  return /^(?:window|globalThis|self)$/.test(js.slice(j, last)) && js[backJs(js, j) - 1] !== ".";
}

/**
 * Whether a script has a `pill` of its own, so that `pill.open(` in it may be anything's: one it declares (`const pill`,
 * `function pill`), sets (`pill = …`, `[pill] = …`, `for (pill of …)`) or takes (`(pill) => …`, `catch (pill)`). A `with (…)`
 * may bring one too. One it only hands on (`draw(pill)`, `{ pill }`) is the SDK. The hub's `own_pill` answers the same.
 */
function ownPill(s: Script): boolean {
  if (!s.text.includes("pill")) return false;
  const code = blankJs(s, false);
  for (const { index: at } of code.matchAll(/with/g)) if (!inName(code[at - 1]) && code[backJs(code, at) - 1] !== "." && code[pastJs(code, at + 4)] === "(") return true;
  /** Each opening bracket's closing one, and each place's innermost bracket: worked out once, and only where one is needed. */
  let nest: ReturnType<typeof nestOf> | null = null;
  /** The brackets looked at already: they made nothing of an earlier `pill`. */
  const seen = new Set<number>();
  const ats = [...code.matchAll(/pill/g)].map((m) => m.index!).filter((at) => !inName(code[at - 1]) && !inName(code[at + 4]));
  for (const at of ats) {
    const from = backJs(code, at);
    // A property's name (`chip.pill`), but not what a spread takes (`...pill`).
    if (code[from - 1] === "." && code[from - 2] !== ".") continue;
    if (endsInWord(code, beforeStar(code, from), /^(?:let|const|var|function|class)$/)) return true;
    const to = pastJs(code, at + 4);
    if (/^(?:(?:\*\*|<<|>>>?|&&|\|\||\?\?|[-+*/%&|^])?=(?!=)|of(?![\w$]))/.test(code.slice(to, to + 5))) return true;
    if (!/[,)\]}]/.test(code[to] ?? "")) continue;
    nest ??= nestOf(code, ats);
    let open = nest.round[at]!;
    while (open >= 0 && !seen.has(open)) {
      seen.add(open);
      const close = nest.closes[open]!;
      if (close < 0) break;
      const next = pastJs(code, close + 1);
      if (code[open] === "(") {
        // What a function takes, or a `catch`: never what an `if (…) {` asks.
        if (code.startsWith("=>", next) || (code[next] === "{" && !endsInWord(code, backJs(code, open), /^(?:if|while|for|await|switch|with)$/))) return true;
        break;
      }
      // Taken out of a list or an object.
      if (/^(?:=(?![=>])|of(?![\w$]))/.test(code.slice(next, next + 3))) return true;
      open = nest.round[open]!;
    }
  }
  return false;
}

/** The brackets of `code` (strings and comments blanked): by where it is, which closes which, and what is right round each of `ats` and each bracket; -1 for none. */
function nestOf(code: string, ats: readonly number[]): { closes: Int32Array; round: Int32Array } {
  const closes = new Int32Array(code.length).fill(-1);
  const round = new Int32Array(code.length).fill(-1);
  const stack: number[] = [];
  let k = 0;
  for (let i = 0; i < code.length; i++) {
    const c = code[i]!;
    if (i === ats[k]) {
      if (stack.length) round[i] = stack[stack.length - 1]!;
      k++;
    } else if (c === "(" || c === "[" || c === "{") {
      if (stack.length) round[i] = stack[stack.length - 1]!;
      stack.push(i);
    } else if ((c === ")" || c === "]" || c === "}") && stack.length) closes[stack.pop()!] = i;
  }
  return { closes, round };
}

/**
 * Whether the `open` at `at` reaches an address itself, as a bare `open(`, `window.open(` and `xhr.open(` do. `pill.open(`
 * does not: it asks Pill to show something, a web page too. Nor does `function open(…)`, which only names one. `code`: the
 * script with its comments blanked, which are no part of what is called; where that has blanked the `open` too (a `/*` in
 * a regular expression), the script as written. The hub's `opens` answers the same.
 */
function opens(js: string, code: string, at: number, own: boolean): boolean {
  const read = code[at] === " " ? js : code;
  const end = backJs(read, at);
  // Part of a longer name (`reopen(`) is another function's.
  if (inName(js[at - 1]) || endsInWord(read, beforeStar(read, end), /^function$/)) return false;
  // `pill?.open(` too.
  return own || read[end - 1] !== "." || !globalPill(read, backJs(read, read[end - 2] === "?" ? end - 2 : end - 1));
}

/**
 * Whether `said` names what loads or calls an address: one of {@link LOADS}, in a longer name too, or a form's `action` or
 * `formaction`, as a whole name alone (`transaction(` and `pill.actions.run(` load none). `cut`: the name it starts in may
 * have started before it. The hub's `says_load`.
 */
function saysLoad(said: string, cut: boolean): boolean {
  if (!MAY_LOAD.test(said)) return false;
  if (LOADS.test(said)) return true;
  for (const { index: at } of said.matchAll(/action/gi)) {
    if (inName(said[at + 6])) continue;
    let from = at;
    while (from > 0 && inName(said[from - 1])) from--;
    if (/^(?:form)?$/i.test(said.slice(from, at)) && !(cut && from === 0)) return true;
  }
  return false;
}

/**
 * Whether a script loads or calls the URL at `at`: one of {@link LOADS} stands just before it on its line, or an `open(`
 * does ({@link opens}), or it is the first thing an `open(` is given, on whatever line. `own`: the Page has a `pill` of its
 * own, so none is taken for Pill's. The hub's `loads` answers the same.
 */
function loads({ text: js, module }: Script, code: string, at: number, own: boolean): boolean {
  const said = before(js, at);
  const from = at - said.length;
  if (saysLoad(said, inName(js[from - 1]))) return true;
  for (const m of said.matchAll(/open/gi)) {
    const open = from + m.index!;
    let next = pastGap(js, open + 4, at, module);
    if (next !== null && js.startsWith("?.", next)) next = pastGap(js, next + 2, at, module);
    if (next !== null && js[next] === "(" && opens(js, code, open, own)) return true;
  }
  let end = backJs(code, at - 1);
  if (code[end - 1] !== "(") return false;
  end = backJs(code, end - 1);
  if (code.slice(Math.max(0, end - 2), end) === "?.") end = backJs(code, end - 2);
  return end >= 4 && /^open$/i.test(code.slice(end - 4, end)) && opens(js, code, end - 4, own);
}

/**
 * What a call makes of an address it is given: it `loads` or calls it, it is one of `pill`'s own (`pill.open(`), which loads
 * none, though a callback it is given may ({@link expressionBefore}), or its name says nothing.
 */
type Call = "loads" | "pill" | "";

/** What loads or calls an address of a script from another line than its own. The hub's `Calls`. */
class Calls {
  private readonly s: Script;
  private readonly code: string;
  private readonly own: boolean;
  /** The quotes of the addresses, in order. */
  private readonly ats: readonly number[];
  /** The script with its comments, strings and regexes blanked, and what is round each of `ats`: worked out once, and only where one is needed. */
  private nest: { bare: string; round: Int32Array } | null = null;
  /** What each call looked at is, by its `(` or its first object's `{`. */
  private readonly seen = new Map<number, Call>();

  constructor(s: Script, code: string, own: boolean, ats: readonly number[]) {
    this.s = s;
    this.code = code;
    this.own = own;
    this.ats = ats;
  }

  /**
   * Whether the address whose quote is at `at` is given to a call that loads it, wherever in its `(…)`, or one of
   * {@link LOADS} stands just before it as if the lines its expression is written over were one.
   */
  load(at: number): boolean {
    if (!this.nest) {
      const bare = blankParts(this.s, "comment string regex");
      this.nest = { bare, round: nestOf(bare, this.ats).round };
    }
    const { bare, round } = this.nest;
    const open = round[at] ?? -1;
    let call: Call | undefined = "";
    if (open >= 0) {
      call = this.seen.get(open);
      if (call === undefined) this.seen.set(open, (call = this.round(bare, open)));
    }
    return call === "loads" || saysLoad(expressionBefore(this.code, at, open >= 0 && bare[open] === "(" ? open : null, call === "pill" ? bare : null), false);
  }

  /** What the bracket at `open` makes of an address right in it. */
  private round(bare: string, open: number): Call {
    if (bare[open] === "(") return callOf(this.s.text, this.code, bare, open, this.own);
    // An object a call is given first is the call's own (`pill.open({ … })`).
    const before = backJs(bare, open) - 1;
    return bare[open] === "{" && bare[before] === "(" && callOf(this.s.text, this.code, bare, before, this.own) === "pill" ? "pill" : "";
  }
}

/** What the call whose `(` is at `paren` is, by the name before it: `a.b` of `a . b ?.(`. `bare`: the script with its comments, strings and regexes blanked. The hub's `call_of`. */
function callOf(js: string, code: string, bare: string, paren: number, own: boolean): Call {
  let end = backJs(bare, paren);
  if (bare.slice(Math.max(0, end - 2), end) === "?.") end = backJs(bare, end - 2);
  /** Its name, and what each is reached through. */
  const names: string[] = [];
  for (let to = end; ; ) {
    let from = to;
    while (from > 0 && inName(bare[from - 1])) from--;
    names.push(bare.slice(from, to));
    const dot = backJs(bare, from);
    if (bare[dot - 1] !== ".") break;
    to = backJs(bare, bare[dot - 2] === "?" ? dot - 2 : dot - 1);
  }
  const open = /^open$/i.test(names[0]!) && opens(js, code, end - 4, own);
  names.reverse();
  if (open || saysLoad(`${names.join(".")}(`, false)) return "loads";
  const ofPage = /^(?:window|globalThis|self)$/.test(names[0]!) ? 1 : 0;
  return !own && names.length > ofPage + 1 && names[ofPage] === "pill" ? "pill" : "";
}

/**
 * The code just before `at`, at most 80 bytes back, as the hub counts: back over a line's end too where what is before it
 * goes on past it, every run of spaces counted as one (and left as it is: no word {@link saysLoad} looks for has one in
 * it). A `_` stands for the rest of a name it starts in. `paren`: the `(` `at` is right in, if it is in one. `pills`: `at` is right in what a call of Pill's own is given, whose word it is but for what a
 * callback does with it (`() => img.src = …`) and what it is set to on the way (`img.src = …`): that alone, then, and the
 * script with its comments, strings and regexes blanked. The hub's `expression_before`.
 */
function expressionBefore(code: string, at: number, paren: number | null, pills: string | null): string {
  let i = at;
  /** In a call of Pill's own: the brackets closed and not yet opened, where what is set ends, and whether a callback starts it. */
  let closed = 0;
  let set: number | null = null;
  let callback = false;
  for (let left = 80; left > 0 && i > 0; ) {
    const c = code.charCodeAt(i - 1);
    // No character from `!` to the end of ASCII is a space: most are told from one at once.
    const from = c > 0x20 && c < 0x80 ? i : backJs(code, i);
    if (from < i) {
      const last = from > 0 ? code[from - 1]! : " ";
      const goesOn = "(=?:&|+>.!".includes(last) || "(=?:&|+.".includes(code[i]!) || (last === "," && paren !== null && paren < from) || (last === "{" && code[from - 2] === "$");
      if (!goesOn && LINE_END.test(code.slice(from, i))) break;
      left--;
      i = from;
      continue;
    }
    if (pills !== null) {
      const b = pills[i - 1]!;
      if (b === ")" || b === "]" || b === "}") closed++;
      else if (b === "(" || b === "[" || b === "{") {
        // What it is given starts here.
        if (closed-- === 0) break;
      } else if (closed === 0 && b === ",") break;
      else if (closed === 0 && b === ">" && pills[i - 2] === "=") {
        callback = true;
        break;
      } else if (closed === 0 && b === "=" && set === null && pills[i] !== "=" && pills[i] !== ">" && !(i > 1 && "=!<>".includes(pills[i - 2]!))) set = i;
    }
    const pair = c >= 0xdc00 && c <= 0xdfff && i > 1;
    left -= c < 0x80 ? 1 : c < 0x800 ? 2 : pair ? 4 : 3;
    if (left < 0) break;
    i -= pair ? 2 : 1;
  }
  const to = pills === null || callback ? at : set;
  return to === null ? "" : (inName(code[i - 1]) ? "_" : "") + code.slice(i, to);
}

/**
 * Whether a literal is a scheme and nothing after it, and nothing is joined to it (`url.protocol === "https:"`): it names no
 * address. One whose spaces and comments go on past {@link JOIN_MOST} is taken for joined. The hub's `bare_scheme`.
 */
function bareScheme({ text: js, module }: Script, l: Literal): boolean {
  if (!/^\p{White_Space}*https?:\p{White_Space}*$/iu.test(joinedLines(l.text))) return false;
  const from = l.at + l.text.length + 1;
  if (from > js.length) return true;
  // As many characters as bytes, unless one is past ASCII.
  const ascii = !/[^\0-\x7f]/.test(js.slice(from, from + JOIN_MOST));
  let most = ascii ? Math.min(from + JOIN_MOST, js.length) : from;
  for (let left = JOIN_MOST; !ascii && most < js.length; ) {
    const c = js.codePointAt(most)!;
    left -= c < 0x80 ? 1 : c < 0x800 ? 2 : c < 0x10000 ? 3 : 4;
    if (left < 0) break;
    most += c < 0x10000 ? 1 : 2;
  }
  const next = pastGap(js, from, most, module);
  if (next === null) return false;
  const dot = js.startsWith("?.", next) ? 2 : js[next] === "." ? 1 : 0;
  if (!dot) return js[next] !== "+";
  const name = pastGap(js, next + dot, most, module);
  return name !== null && !(js.startsWith("concat", name) && !inName(js[name + 6]));
}

/** Lints a Page's `index.html`. An empty list is a Page the kit accepts. */
export function lintPage(html: string, opts: LintOpts = {}): Finding[] {
  const kit = opts.kit ?? KIT_VERSION;
  const found: Finding[] = [];
  const seen = new Set<string>();
  const per = new Map<Rule, number>();
  const starts = lineStarts(html);
  const lineOf = (at: number) => {
    let lo = 0;
    let hi = starts.length - 1;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (starts[mid]! <= at) lo = mid;
      else hi = mid - 1;
    }
    return lo + 1;
  };
  const done = () => found.length >= MOST_FINDINGS;
  const full = (rule: Rule) => done() || (per.get(rule) ?? 0) >= MOST_PER_RULE;
  const add = (rule: Rule, at: number, excerpt: string, extra = "") => {
    if (full(rule)) return;
    const line = lineOf(at);
    const ex = excerpt.trim().slice(0, 120);
    const key = `${rule}:${line}:${ex}`;
    if (seen.has(key)) return;
    seen.add(key);
    per.set(rule, (per.get(rule) ?? 0) + 1);
    found.push({ rule, message: extra ? `${ruleSays(rule, kit)} ${extra}` : ruleSays(rule, kit), line, excerpt: ex });
  };
  const result = () => found.sort((a, b) => a.line - b.line || a.rule.localeCompare(b.rule));

  const bytes = new TextEncoder().encode(html).length;
  if (bytes > BUNDLE_MOST) add("size", 0, `${bytes} bytes`);

  const doc = parse(html);
  if (!doc.content) add("empty", 0, html.trim().slice(0, 120) || "(nothing)");
  // First of the rules, so its problems are told however many others the Page has: the hub counts each rule by itself.
  customize(html, doc, add);

  /** The kit's tokens used in `text`, held to `raw-color`: a name the kit lacks, and an ink of kit 3's as a ground. */
  const tokens = (text: string, where: (i: number) => number) => {
    if (full("raw-color") || !/var\(/i.test(text)) return;
    for (const v of kitVars(text)) {
      if (full("raw-color")) return;
      if (!KIT_TOKENS.includes(v.name) && !(kit >= 3 && KIT3_TOKENS.includes(v.name))) add("raw-color", where(v.at), `var(${v.name})`, `No token named "${v.name}": it draws nothing.`);
      else if (KIT3_INKS.includes(v.name) && asGround(text, v.at)) add("raw-color", where(v.at), `background: var(${v.name})`, `An ink is for words and icons; a ground takes its tint, var(${v.name.replace("--u-", "--u-tint-")}).`);
    }
  };

  // CSS: each style block, and each style attribute (its references read).
  const css: Part[] = [...doc.styles];
  for (const t of doc.tags) for (const a of t.attrs) if (a.name === "style") css.push({ text: a.value, at: a.at, fixed: true, attr: a });
  for (const part of css) {
    if (done()) return result();
    const clean = blankComments(part.text);
    const where = (i: number) => (part.fixed ? part.at : part.at + i);
    // Read with its escapes, as the browser reads it: `@\69mport` and `url(\68ttps://…)` are what they spell.
    const plain = cssUnescape(clean);
    const fontAt = plain.search(/@font-face/i);
    if (fontAt >= 0) add("font", where(fontAt), "@font-face");
    // A stylesheet from elsewhere, whatever it names: the hub's rule for it too.
    for (const m of plain.matchAll(/@import/gi)) {
      if (full("external-url")) break;
      add("external-url", where(m.index!), plain.slice(m.index!, m.index! + 60));
    }
    for (const m of plain.matchAll(/url\(\s*["']*/gi)) {
      if (full("external-url")) break;
      const to = m.index! + m[0].length;
      if (external(plain.slice(to, to + 200))) add("external-url", where(m.index!), plain.slice(m.index!, m.index! + 60));
    }
    // `image-set()` names its pictures in strings, no `url()` needed.
    for (const { at, far } of farPictures(plain)) {
      if (full("external-url")) break;
      add("external-url", where(at), far);
    }
    tokens(clean, where);
    // An emoji anywhere but in a comment, a selector too: told at the line it is written on, once for each. A line's end
    // that an escape takes as its own (`\25B6` before one) is not read, and still ends a line.
    if (!full("emoji") && /[^\0-\x7f]/.test(plain)) {
      const { attr } = part;
      const unescaped = writtenIn(clean, CSS_ESCAPE, escapeSays);
      const written = attr && writtenAt(attr.raw);
      let last = 0;
      for (const m of plain.matchAll(EMOJIS)) {
        if (full("emoji")) break;
        const i = unescaped(m.index);
        const at = written ? attr.from + written(i) : where(i);
        const line = lineOf(at);
        if (line === last) continue;
        last = line;
        const before = plain.slice(Math.max(0, m.index - 20), m.index).split("\n").pop()!;
        add("emoji", at, before + plain.slice(m.index, m.index + 20).split("\n")[0]!);
      }
    }
    for (const d of declarations(clean)) {
      if (done()) return result();
      const at = where(d.at);
      const v = d.value.replace(/!important\s*$/i, "").trim();
      const said = `${d.prop}: ${v}`;
      const fallbacks = unvar(v);
      // The kit's own tokens are the app's to set.
      if (d.prop.startsWith("--u-")) add(/^--u-r(?:-s|-pill)?$/.test(d.prop) ? "radius" : /^--u-(?:sans|mono|fs|fs-input)$/.test(d.prop) ? "font" : "raw-color", at, said);
      if (!full("shadow") && ((/^(?:box-shadow|-webkit-box-shadow|text-shadow)$/.test(d.prop) && !/^none$/i.test(v)) || (d.prop === "filter" && /drop-shadow\s*\(/i.test(v)))) add("shadow", at, said);
      if (!full("gradient") && /(?:repeating-)?(?:linear|radial|conic)-gradient\s*\(/i.test(v)) add("gradient", at, said);
      if (!full("radius") && /^border(?:-(?:top|bottom|start|end)-(?:left|right|start|end))?-radius$/.test(d.prop) && !v.split(/\s+\/\s+|\s+/).every((x) => RADIUS_OK.test(x))) add("radius", at, said);
      if (!full("font") && d.prop === "font-family" && !v.split(",").every((f) => FAMILY_OK.test(f.trim().replace(/^(["'])(.*)\1$/, "$2")))) add("font", at, said);
      if (!full("font") && d.prop === "font" && !fontShorthandOk(v)) add("font", at, said);
      if (!full("position-fixed") && d.prop === "position" && /^fixed$/i.test(v)) add("position-fixed", at, said);
      if (!full("viewport-height") && /(?:^|[\s(,*+/-])100[dsl]?vh\b/i.test(v)) add("viewport-height", at, said);
      if (!full("raw-color") && (HEX.test(fallbacks) || COLOR_FN.test(fallbacks) || ((COLOR_PROPS.test(d.prop) || d.prop.startsWith("--")) && (NAMED.test(fallbacks) || SYSTEM.test(fallbacks))))) add("raw-color", at, said);
    }
  }

  // Tags and their attributes.
  for (const t of doc.tags) {
    if (done()) return result();
    if (t.name === "h1") add("h1", t.at, "<h1>");
    if (GRADIENTS.has(t.name)) add("gradient", t.at, `<${t.name}>`);
    if (t.name === "link") add("stylesheet-link", t.at, "<link>");
    if (EMBEDS.has(t.name)) add("embed", t.at, `<${t.name}>`);
    if (t.name === "pill-icon") {
      const n = t.attrs.find((a) => a.name === "name")?.value ?? "";
      if (!(kit >= 3 ? KIT_ICON_NAMES : ICON_NAMES).includes(n)) add("icon", t.at, `<pill-icon name="${n}">`, n ? `No icon named "${n}".` : "Name the icon.");
    }
    if (t.name === "meta" && t.attrs.some((a) => a.name === "http-equiv" && a.value.trim().toLowerCase() === "refresh")) add("external-url", t.at, '<meta http-equiv="refresh">');
    // A script or a stylesheet from elsewhere is refused by its own rule, as the hub's lint has it.
    const elsewhere = (t.name === "script" && t.attrs.some((a) => /^(?:src|href|xlink:href)$/.test(a.name))) || (t.name === "link" && t.attrs.some((a) => a.name === "rel" && /(?:^|\s)stylesheet(?:\s|$)/i.test(a.value)));
    for (const a of t.attrs) {
      if (a.name.length > 2 && a.name.startsWith("on")) add("inline-handler", a.at, a.name);
      // The URL parser drops tabs and newlines, and leading spaces and controls: so does this.
      if (/^(?:javascript|vbscript):/i.test(a.value.replace(/[\u0000- ]+/g, ""))) add("inline-handler", a.at, `${a.name}="${a.raw}"`);
      if (t.name === "script" && (a.name === "src" || a.name === "href" || a.name === "xlink:href")) add("script-src", t.at, `<script ${a.name}>`);
      if (PAINT_ATTRS.has(a.name) && !PAINT_OK.test(a.value.trim())) add("raw-color", a.at, `${a.name}=${a.raw}`);
      if (URL_ATTRS.has(a.name) && !elsewhere && (SRCSETS.has(a.name) ? a.value.split(",") : [a.value]).some(external)) add("external-url", a.at, `${a.name}="${a.raw}"`);
      if (WORD_ATTRS.has(a.name) && EMOJI.test(a.value)) add("emoji", a.at, a.value.slice(0, 40));
      if (a.name !== "style") tokens(a.value, () => a.at);
    }
  }

  // Scripts share one global scope: a `pill` of the Page's own in any of them may be what another calls.
  const own = doc.scripts.some(ownPill);
  for (const s of doc.scripts) {
    if (done()) return result();
    const code = blankJs(s, true);
    const scan = (rule: Rule, re: RegExp, text = s.text) => {
      for (const m of text.matchAll(re)) {
        if (full(rule)) break;
        add(rule, s.at + m.index!, m[0]);
      }
    };
    scan("eval", /\beval\s*\(|\bnew\s+Function\s*\(|(?<![\w$.])Function\s*\(\s*["'`]|\bset(?:Timeout|Interval)\s*\(\s*["'`]/g);
    // One only said in a comment fixes nothing. The other rules read the script as written, as the hub's `script` does.
    scan("position-fixed", SETS_FIXED, code);
    scan("viewport-height", /\b100[dsl]?vh\b/g);
    scan("shadow", /(?:boxShadow|textShadow)\s*=|(?:box|text)-shadow\s*:/g);
    scan("gradient", /(?:linear|radial|conic)-gradient\s*\(|create(?:Linear|Radial|Conic)Gradient\s*\(/g);
    scan("clipboard-api", CLIPBOARD_API);
    // The styles it writes use the kit's tokens too.
    tokens(code, (i) => s.at + i);
    // An emoji it draws, as itself or escaped: told at its line, once for each.
    if (!full("emoji")) {
      let at = s.at;
      for (const line of code.split("\n")) {
        if (full("emoji")) break;
        const text = jsUnescape(line);
        const m = EMOJI.exec(text);
        if (m) add("emoji", at, text.slice(Math.max(0, m.index - 20), m.index + 20));
        at += line.length + 1;
      }
    }
    for (const m of s.text.matchAll(LOCATION)) {
      if (full("external-url")) break;
      if (ownLocation(s.text, m.index!)) add("external-url", s.at + m.index!, m[0]);
    }
    // An address the script loads or calls. One it shows, copies or hands to `pill.open` is words, as is a scheme alone.
    const urls = literals(s).filter((l) => external(joinedLines(l.text)));
    const calls = new Calls(s, code, own, urls.filter((l) => l.sure).map((l) => l.at - 1));
    for (const l of urls) {
      if (full("external-url")) break;
      if (!bareScheme(s, l) && (loads(s, code, l.at, own) || (l.sure && calls.load(l.at - 1)))) add("external-url", s.at + l.at, joinedLines(l.text));
    }
  }

  for (const t of doc.texts) {
    if (full("emoji")) break;
    const text = decode(t.text);
    const m = EMOJI.exec(text);
    if (m) add("emoji", t.at, text.slice(Math.max(0, m.index - 20), m.index + 20));
  }

  if (!done()) kit2(doc, add, kit, opts.declaredSlots);

  return result();
}

/** The settings block: each problem told at its tag, as the hub's `customize` does. */
function customize(html: string, doc: Parsed, add: (rule: Rule, at: number, excerpt: string) => void): void {
  let blocks = 0;
  let scriptSeen = false;
  for (const t of doc.tags) {
    if (t.attrs.find((a) => a.name === "id")?.value === BLOCK_ID) {
      const read = blockAt(html, t.at);
      if (blocks++ > 0) add("customize", t.at, "a second block");
      else if (scriptSeen) add("customize", t.at, "after the page's first script");
      else if ("why" in read) add("customize", t.at, read.why);
      else for (const why of blockProblems(read.text)) add("customize", t.at, why);
    }
    scriptSeen ||= t.name === "script";
  }
}

/** The spec's name for {@link lintPage}. */
export const lintHtml = lintPage;


/**
 * The words an expression follows, so that a `/` after one opens a regex, and those a name or a pattern does, so that a `{`
 * after one opens no block. An `of` is such a word in a `for (…)` alone, and an `await` and a `yield` where they are no
 * names ({@link Words}). The hub's `BEFORE_REGEX`.
 */
const BEFORE_REGEX = new Set(["case", "const", "default", "delete", "do", "else", "extends", "in", "instanceof", "let", "new", "return", "throw", "typeof", "var", "void"]);

/** Which words are an operator here and no name: an `await` in an `async` function, a `yield` in a generator. In a module every `await` is one. The hub's `Words`. */
type Words = { readonly awaits: boolean; readonly yields: boolean };
const NO_WORDS: Words = { awaits: false, yields: false };

/**
 * What the word that came last says of what follows it. A `head`'s `(…)` is no value (`if (a) /b/.test(c)`), nor is a
 * `for`'s, which may have an `of`. What `ends` (a `return`, a `yield`) a line's end ends: a `{` on the next line opens a
 * block. After a `default` a function or a class is declared. An `arrow` is a `=>`. A function may follow an `async` on its
 * line, `called` is the `(…)` right after one (what an arrow takes, or a call's), and a {@link Head} is a function's up to
 * its `{`. A `class` is one that its name, its `extends` or its `{` is right after. Where a value starts, so that the
 * function or the class is one, it is an `async value` or a `class value`. The hub's `Said`.
 */
type Said = "" | "head" | "for" | "ends" | "default" | "arrow" | "async" | "async value" | "called" | "class" | "class value" | Head;
/** A function's head: a `function`, or the `async` or `*` of a method, and what follows it. `value`: it is written as a value. */
type Head = { readonly words: Words; readonly value: boolean };
const SAID = new Map<string, Said>([["if", "head"], ["while", "head"], ["with", "head"], ["for", "for"], ["return", "ends"], ["default", "default"]]);
const isAsync = (said: Said) => said === "async" || said === "async value";
/** What it says past a name: an `async` is that of a method, or of an arrow that takes the name, and the head of a function goes on. The hub's `Said::named`. */
const named = (said: Said): Said => (typeof said === "object" ? said : isAsync(said) ? { words: { awaits: true, yields: false }, value: false } : "");
const LINE_END = /[\n\r\u2028\u2029]/;
const isLineEnd = (c: string | undefined) => c === "\n" || c === "\r" || c === "\u2028" || c === "\u2029";

/** Where the line `from` is on ends, as a script's `//` reads it: at any of its line ends, or at `most`. */
function lineEnd(js: string, from: number, most: number): number {
  let i = from;
  while (i < most && !isLineEnd(js[i])) i++;
  return i;
}

/**
 * Whether an HTML-like comment opens at `i` of a script that is no module, which reads to the line's end as a `//` does:
 * `<!--` anywhere, and `-->` where nothing but spaces and comments is before it on its line. The hub's `html_comment`.
 */
const htmlComment = (js: string, i: number, lineStart: boolean) => js.startsWith("<!--", i) || (lineStart && js.startsWith("-->", i));

/**
 * What a `{` opens in a script: an `object` (or a pattern of one) is a value, which a `/` after its `}` divides, as do the
 * body of a `function` written as one (`x = function () {}`) and a `class value`'s; after a `block`'s, statements or the body
 * of a function that is declared, and a `class`'s, a `/` opens a regex; a `put` is a template's `${`. The hub's `Brace`.
 */
type Brace = "object" | "block" | "function" | "class" | "class value" | "put";

/** An arrow whose body is an expression still going: how many brackets are open around it, and the `asks` and the words there. The hub's `Arrow`. */
type Arrow = { readonly depth: number; readonly asks: number; readonly words: Words };

/**
 * A script with its comments blanked and, unless `keepStrings`, what is inside its string literals ('…', "…", `…`,
 * escapes read) blanked too: the same length, every line break kept, so an offset in it is the same offset in the
 * script. The hub's `blank_js` reads alike.
 */
function blankJs(s: Script, keepStrings: boolean): string {
  return blankParts(s, keepStrings ? "comment" : "comment string");
}

/** The same, with the parts blanked that `blanks` names. */
function blankParts(s: Script, blanks: Blanks): string {
  const read = readOnce(s);
  const known = read.blanked[blanks];
  if (known !== undefined) return known;
  const js = s.text;
  const { parts, ends } = read;
  const named = blanks.split(" ");
  let out = "";
  let done = 0;
  for (let k = 0; k < parts.length; k++) {
    const from = ends[2 * k]!;
    const to = ends[2 * k + 1]!;
    if (from === to || !named.includes(parts[k]!)) continue;
    out += js.slice(done, from) + js.slice(from, to).replace(/[^\n]/g, " ");
    done = to;
  }
  out += js.slice(done);
  read.blanked[blanks] = out;
  return out;
}

/** The parts {@link blankParts} blanks. */
type Blanks = "comment" | "comment string" | "comment regex" | "comment string regex";

/** What {@link readJs} tells of a script: each part, where each starts and ends by turns, and the script with some of them blanked as it is asked for. */
type Read = { readonly parts: JsPart[]; readonly ends: number[]; readonly blanked: { [blanks in Blanks]?: string } };

/** What {@link readJs} tells of `s`, which is walked once however many rules ask: the walk is most of what a lint takes. */
function readOnce(s: Script): Read {
  if (!s.read) {
    const parts: JsPart[] = [];
    const ends: number[] = [];
    readJs(s.text, s.module, (part, from, to) => {
      parts.push(part);
      ends.push(from, to);
    });
    s.read = { parts, ends, blanked: {} };
  }
  return s.read;
}

/** What of a script is no code, as {@link readJs} tells it: of a template, a `string` is up to what it puts in; a `regex` is whole, but for its flags. */
type JsPart = "comment" | "string" | "regex";

/**
 * One pass over a script that tells `told` each comment, each regex and the inside of each string literal in order, by where
 * it starts and ends. What a template puts in (`${…}`) is code again. No comment or string begins in a regex (`/[/*]/`).
 * `module`: the script is one, and has no HTML-like comments. The hub's `read_js`.
 */
function readJs(js: string, module: boolean, told: (part: JsPart, from: number, to: number) => void): void {
  const n = js.length;
  // Whether what came last is a value, which a `/` after it divides; whether it is a `.` or a private name's `#`, so
  // that a word after it is a property's name; and which word it is.
  let value = false;
  let dot = false;
  let said: Said = "";
  /** Each `(` and `[` still open: the word before it, how many `{` are open around it, and the words there. Three lists and no objects: a hostile script opens a million. */
  const rounds: Said[] = [];
  const withins: number[] = [];
  const outer: Words[] = [];
  /** Whether a statement may start here, so that a `{` opens a block and no object. */
  let statement = true;
  /** How many `?` in this `{…}` still wait for their `:`. */
  let asks = 0;
  /** Each `{` and `${` still open: what it is, and the `asks` and the words around it. Lists and no objects, as the `(` and `[` are. */
  const braces: Brace[] = [];
  const asked: number[] = [];
  const arounds: Words[] = [];
  /** Whether the innermost `{` is a class's, and past the `=` of a member, so that what comes is a value and no member's name; and, in `setsOut`, each one's around it. */
  let sets = false;
  const setsOut: boolean[] = [];
  const open = (brace: Brace, around: Words) => {
    braces.push(brace);
    asked.push(asks);
    arounds.push(around);
    setsOut.push(sets);
    asks = 0;
    sets = false;
  };
  /** Closes the innermost `{`, with the `asks` and the words around it again. */
  const shut = (): Brace | undefined => {
    asks = asked.pop() ?? 0;
    words = arounds.pop() ?? words;
    sets = setsOut.pop() ?? false;
    return braces.pop();
  };
  const push = (round: Said) => {
    rounds.push(round);
    withins.push(braces.length);
    outer.push(words);
  };
  /** Whether the innermost `{` is an object's or a class's, where a name before a `(` is a method's. */
  const inBody = () => {
    const within = braces.length > 0 ? braces[braces.length - 1]! : "";
    return within === "object" || within === "class" || within === "class value";
  };
  /** Whether a member of an object or a class is named here: right in its `{`, and not in what a class's member is set to. The hub's `names_member`. */
  const namesMember = () => !sets && inBody() && (withins.length === 0 || withins[withins.length - 1]! < braces.length);
  /** What a class's member is set to starts, or is over. */
  const setTo = (to: boolean) => {
    sets = to && braces.length > 0;
  };
  /** Each class whose `{` is still to come: whether it is a value, and how many brackets are open around it. */
  const classes: { brace: "class" | "class value"; depth: number }[] = [];
  const arrows: Arrow[] = [];
  let words: Words = { awaits: module, yields: false };
  /** Ends the arrows right in `depth` brackets or more, those of them alone that had `least` `asks`, the innermost first: the words are those around them again. */
  const endArrows = (depth: number, least = 0) => {
    while (arrows.length > 0) {
      const a = arrows[arrows.length - 1]!;
      if (a.depth < depth || a.asks < least) return;
      words = a.words;
      arrows.pop();
    }
  };
  /** No regex closes before here: its line was read to the end once. */
  let noRegex = 0;
  const left = leftOpen();
  /** Whether nothing but spaces and comments came since a line's end, or the script's start. */
  let lineStart = true;
  let i = 0;
  while (i < n) {
    const c = js[i]!;
    const next = js[i + 1];
    const toLineEnd = (c === "/" && next === "/") || (!module && htmlComment(js, i, lineStart));
    if (toLineEnd || (c === "/" && next === "*")) {
      // The `*` that opens it never closes it: `/*/` is still open.
      const close = toLineEnd ? -1 : js.indexOf("*/", i + 2);
      const end = toLineEnd ? lineEnd(js, i, n) : close < 0 ? n : close + 2;
      // One over lines ends a line.
      if (!toLineEnd && LINE_END.test(js.slice(i, end))) {
        lineStart = true;
        if (said === "ends") statement = true;
        if (isAsync(said)) said = "";
      }
      told("comment", i, end);
      i = end;
      continue;
    }
    if (isJsSpace(c) || isWide(c)) {
      if (isLineEnd(c)) {
        lineStart = true;
        if (said === "ends") statement = true;
        if (isAsync(said)) said = "";
      }
      i++;
      continue;
    }
    /** Whether it is past a value on a new line, where a word or a string starts a statement, or a class's next member. */
    const past = lineStart && value && !dot;
    lineStart = false;
    const depth = rounds.length + braces.length;
    const putsEnd = c === "}" && braces[braces.length - 1] === "put";
    if (c === '"' || c === "'" || c === "`" || putsEnd) {
      if (past && (c === '"' || c === "'")) setTo(false);
      dot = statement = false;
      // A method's name may be a string.
      said = c === '"' || c === "'" ? named(said) : "";
      value = true;
      if (c === '"' || c === "'") {
        const { end, closed } = stringEnd(js, i, n, left);
        told("string", i + 1, closed ? end - 1 : end);
        i = end;
        continue;
      }
      if (putsEnd) {
        endArrows(depth);
        shut();
      }
      const from = ++i;
      while (i < n && js[i] !== "`") {
        if (js[i] === "$" && js[i + 1] === "{") {
          open("put", words);
          value = false;
          break;
        }
        i += js[i] === "\\" ? escapeLength(js, i) : 1;
      }
      i = Math.min(i, n);
      told("string", from, i);
      i += value ? 1 : 2;
      continue;
    }
    if (c === "/" && !value && i >= noRegex) {
      const r = regexEnd(js, i);
      if (r.closed) {
        told("regex", i, r.end);
        value = true;
        dot = false;
        said = "";
        i = r.end;
        continue;
      }
      noRegex = r.end;
    }
    if (c !== "#" && inName(c)) {
      const from = i;
      while (i < n && js[i] !== "#" && inName(js[i])) i++;
      const word = js.slice(from, i);
      // `for (a of b)` has an `of` past what it sets; any other is a name.
      const of: boolean = word === "of" && value && rounds[rounds.length - 1] === "for" && withins[withins.length - 1] === braces.length;
      const compares = word === "in" || word === "instanceof";
      if (past && !compares) {
        endArrows(depth);
        setTo(false);
      }
      // `for await (…)` is a `for (…)`.
      const operator: boolean = word === "await" ? module || words.awaits || said === "for" : word === "yield" ? words.yields : of || BEFORE_REGEX.has(word);
      /** Whether a value starts here, and so a function's or a class's is one. */
      const starts: boolean = !value && (!statement || said === "arrow") && said !== "default";
      if ((said === "class" || said === "class value") && !dot) classes.push({ brace: said, depth });
      value = dot || !operator;
      statement = !dot && (word === "do" || word === "else");
      // A function's name keeps its head, a private one too.
      if (typeof said !== "object") {
        if (dot || of) said = "";
        else if (word === "function") said = { words: isAsync(said) ? { awaits: true, yields: false } : NO_WORDS, value: isAsync(said) ? said === "async value" : starts };
        // `async in b` compares a name, but for a method's (`async in() {}`).
        else if (isAsync(said)) said = compares && !namesMember() ? "" : named(said);
        else if (word === "async") said = starts ? "async value" : "async";
        else if (word === "class") said = starts ? "class value" : "class";
        else if (word === "await" && said === "for") said = "for";
        else if (word === "yield" && operator) said = "ends";
        else said = SAID.get(word) ?? "";
      }
      dot = false;
      continue;
    }
    // `a++ / b` divides and `++/a/.lastIndex` does not: as before it.
    if ((c === "+" || c === "-") && next === c) {
      said = "";
      i += 2;
      continue;
    }
    if (js.startsWith("...", i)) {
      value = dot = statement = false;
      said = "";
      i += 3;
      continue;
    }
    if (c === "?" && next === "?") {
      value = dot = statement = false;
      said = "";
      i += 2;
      continue;
    }
    if (c === "=" && next === ">") {
      arrows.push({ depth, asks, words });
      words = { awaits: said === "called" || (typeof said === "object" && said.words.awaits), yields: false };
      value = dot = false;
      // Its `{` opens its body.
      statement = true;
      said = "arrow";
      i += 2;
      continue;
    }
    const wasValue = value;
    const wasStatement = statement;
    const was: Said = said;
    const member = namesMember();
    const inClass = member && braces[braces.length - 1] !== "object";
    said = "";
    if (c === "#") said = named(was);
    else if (c === "*") {
      // Anywhere but where a member is named, an `async` is a name.
      if (isAsync(was)) said = member ? { words: { awaits: true, yields: true }, value: false } : "";
      else if (typeof was === "object") said = { words: { awaits: was.words.awaits, yields: true }, value: was.value };
      // A method's: in a class (`x` and, on the next line, `*g() {}`), and where nothing is there to multiply.
      else if (inClass || !(value || was === "ends" || js[i - 1] === "*")) said = { words: { awaits: false, yields: true }, value: false };
    }
    value = c === ".";
    statement = c === ";";
    if (c === "(") {
      push(was);
      // What a function takes is read with its own words.
      if (typeof was === "object") words = was.words;
    } else if (c === "[") push(named(was));
    else if (c === ")" || c === "]") {
      const round = rounds.pop() ?? "";
      withins.pop();
      endArrows(depth);
      words = outer.pop() ?? words;
      // What a function takes, or its name worked out (`[a]() {}`).
      said = isAsync(round) ? "called" : named(round);
      statement = c === ")" && (round === "head" || round === "for");
      value = !statement;
    } else if (c === "{") {
      while (classes.length && classes[classes.length - 1]!.depth > depth) classes.pop();
      let around = words;
      let brace: Brace = "block";
      if (typeof was === "object" && wasValue) {
        if (was.value) brace = "function";
        words = was.words;
      } else if (was === "arrow") around = arrows.pop()?.words ?? words;
      else if (was === "class" || was === "class value") brace = was;
      else if (wasValue && classes[classes.length - 1]?.depth === depth) brace = classes.pop()!.brace;
      // A method's body.
      else if (wasValue && inBody()) words = NO_WORDS;
      // A block on a new line, past what an arrow gives back.
      else if (wasValue) {
        endArrows(depth);
        around = words;
      } else if (!wasStatement) brace = "object";
      open(brace, around);
      statement = brace !== "object";
    } else if (c === "}") {
      endArrows(depth);
      const closed = shut();
      value = closed === "object" || closed === "function" || closed === "class value";
      statement = !value;
    } else if (c === "," || c === ";") endArrows(depth);
    else if (c === "?") {
      // `a?.b` asks nothing, and `a?.5:b` does.
      if (next !== "." || /[0-9]/.test(js[i + 2] ?? "")) asks++;
    } else if (c === ":") {
      // A `?`'s, a property's, or a label's and a `case`'s.
      endArrows(depth, asks);
      if (asks > 0) asks--;
      else statement = braces[braces.length - 1] !== "object";
    }
    // A `;`, the body of a method or of an arrow, or a private name on a new line: what a member is set to is over.
    if (statement || (c === "#" && past)) setTo(false);
    else if (c === "=" && inClass) setTo(true);
    dot = c === "." || c === "#";
    i++;
  }
}

/**
 * Just past the regex that opens at `at` (its flags are a word after it), or where its line ends when nothing closes it: no
 * regex, then. The hub's `regex_end`.
 */
function regexEnd(js: string, at: number): { end: number; closed: boolean } {
  let inClass = false;
  for (let i = at + 1; i < js.length; i++) {
    const c = js[i]!;
    if (isLineEnd(c)) return { end: i, closed: false };
    if (c === "\\") {
      // What it escapes, but never the line's end.
      if (!isLineEnd(js[i + 1])) i++;
    } else if (c === "[") inClass = true;
    else if (c === "]") inClass = false;
    else if (c === "/" && !inClass) return { end: i + 1, closed: true };
  }
  return { end: js.length, closed: false };
}

const JS_IDENT = asciiOf(/[A-Za-z0-9_$]/);
const isJsIdent = (c: string | undefined) => c !== undefined && JS_IDENT[c.charCodeAt(0)] === 1;
const isJsSpace = (c: string | undefined) => c === " " || c === "\n" || c === "\t" || c === "\r" || c === "\f" || c === "\v";

/** The member a script reaches after `at` (`.name` or `?.name`, spaces round the dot): its name and where it ends. */
function memberAfter(code: string, at: number): { name: string; end: number } | null {
  let i = at;
  while (i < code.length && isJsSpace(code[i])) i++;
  if (code[i] === "?" && code[i + 1] === ".") i++;
  if (code[i] !== ".") return null;
  i++;
  while (i < code.length && isJsSpace(code[i])) i++;
  const start = i;
  if (!/[A-Za-z_$]/.test(code[i] ?? "")) return null;
  while (i < code.length && isJsIdent(code[i])) i++;
  return { name: code.slice(start, i), end: i };
}

/** The object a name at `at` is reached through (`object.name`, spaces round the dot): its name and start; null: bare. */
function objectBefore(code: string, at: number): { name: string; start: number } | null {
  let i = at;
  while (i > 0 && isJsSpace(code[i - 1])) i--;
  if (i === 0 || code[i - 1] !== ".") return null;
  i--;
  if (i > 0 && code[i - 1] === "?") i--;
  while (i > 0 && isJsSpace(code[i - 1])) i--;
  const end = i;
  while (i > 0 && isJsIdent(code[i - 1])) i--;
  return { name: code.slice(i, end), start: i };
}

/** Whether a name at `at` is the global window's own: bare, or reached through a bare `window`, `self` or `globalThis`. */
function throughGlobal(code: string, at: number): boolean {
  const o = objectBefore(code, at);
  return !o || (/^(?:window|self|globalThis)$/.test(o.name) && !objectBefore(code, o.start));
}

/** The string literal a call whose `(` follows `from` is handed first, as written; null when it is no plain literal. */
function firstLiteral(raw: string, code: string, from: number): string | null {
  let i = from;
  while (i < code.length && isJsSpace(code[i])) i++;
  if (code[i] !== "(") return null;
  i++;
  while (i < raw.length && isJsSpace(raw[i])) i++;
  const q = raw[i];
  if (q !== '"' && q !== "'" && q !== "`") return null;
  const close = raw.indexOf(q, i + 1);
  if (close < 0) return null;
  const lit = raw.slice(i + 1, close);
  if (lit.includes("\\") || lit.includes("\n") || lit.includes("${")) return null;
  return lit;
}

/** A run of CSS declarations that draws a dot: a width and a height of 12px or less, and a round border-radius. */
function dotStyle(decls: string): boolean {
  const small = (v: string) => {
    const m = /^(\d[\d.]*)px$/.exec(v);
    if (!m || (m[1]!.match(/\./g)?.length ?? 0) > 1) return false;
    const n = Number(m[1]);
    return n > 0 && n <= 12;
  };
  let width = false;
  let height = false;
  let round = false;
  for (const d of decls.split(";")) {
    const colon = d.indexOf(":");
    if (colon < 0) continue;
    const prop = d.slice(0, colon).trim().toLowerCase();
    const value = d.slice(colon + 1).trim().toLowerCase().replace(/(?:!important)+$/, "").trim();
    if (prop === "width") width = small(value);
    else if (prop === "height") height = small(value);
    else if (prop === "border-radius") round = value === "50%" || value === "999px" || value === "9999px";
  }
  return width && height && round;
}

interface Control {
  name: "button" | "a";
  at: number;
  labelled: boolean;
  named: boolean;
  icon: boolean;
}

interface DotTag {
  name: string;
  at: number;
  classes: string[];
  inline: boolean;
  hidden: boolean;
  empty: boolean;
}

/**
 * Kit 2's six rules, as the hub's `Kit2` reads them: the SDK's surface and its ports (each script), the controls a
 * person needs named, status dots, and dragging with no keyboard way. Each finding points where the hub's does.
 */
function kit2(doc: Parsed, add: (rule: Rule, at: number, excerpt: string) => void, kit: number, declaredSlots?: readonly string[]): void {
  // The page's own classes that draw a dot: a rule whose selectors are each one class alone.
  const dotClasses = new Set<string>();
  for (const part of doc.styles) {
    const css = blankComments(part.text);
    let from = 0;
    for (let i = 0; i < css.length; i++) {
      const c = css[i];
      if (c === "{") {
        let end = i + 1;
        while (end < css.length && css[end] !== "{" && css[end] !== "}") end++;
        if (css[end] === "}" && dotStyle(css.slice(i + 1, end))) {
          for (const sel of css.slice(from, i).split(",")) {
            const m = /^\.([A-Za-z_-][A-Za-z0-9_-]*)$/.exec(sel.trim());
            if (m) dotClasses.add(m[1]!);
          }
        }
        from = i + 1;
      } else if (c === "}" || c === ";") from = i + 1;
    }
  }

  // Scripts: what of window.pill they reach, their ports, their ways out of the frame, how they drag.
  let moveControl = false;
  let keydown = false;
  const dragstarts: number[] = [];
  const later: [Rule, number, string][] = [];
  for (const s of doc.scripts) {
    const raw = s.text;
    const code = blankJs(s, false);
    for (let at = code.indexOf("pill"); at >= 0; at = code.indexOf("pill", at + 1)) {
      // The global pill: bare, or window.pill, self.pill, globalThis.pill; never another object's.
      if ((at > 0 && isJsIdent(code[at - 1])) || !throughGlobal(code, at)) continue;
      if (isJsIdent(code[at + 4])) continue;
      const m = memberAfter(code, at + 4);
      if (!m) continue;
      const inner = Object.prototype.hasOwnProperty.call(KIT_API, m.name) ? KIT_API[m.name]! : null;
      if (!inner) {
        later.push(["kit-api", s.at + at, `pill.${m.name}`]);
        continue;
      }
      if (m.name === "menu") moveControl = true;
      if (m.name === "call") {
        const tool = firstLiteral(raw, code, m.end);
        if (tool !== null && PORT_ESCAPES.some((p) => tool.startsWith(p))) later.push(["port-escape", s.at + at, `pill.call("${tool}")`]);
        continue;
      }
      if (!inner.length) continue;
      const n = memberAfter(code, m.end);
      if (!n) continue;
      if (!inner.includes(n.name) || (kit < 3 && m.name === "ui" && KIT3_HELPERS.includes(n.name))) {
        later.push(["kit-api", s.at + at, `pill.${m.name}.${n.name}`]);
        continue;
      }
      if (m.name === "contract") {
        const slot = firstLiteral(raw, code, n.end);
        if (slot !== null && (!SLOT.test(slot) || (declaredSlots !== undefined && !declaredSlots.includes(slot)))) later.push(["undeclared-port", s.at + at, `pill.contract.${n.name}("${slot}")`]);
      }
    }
    for (let at = code.indexOf("postMessage"); at >= 0; at = code.indexOf("postMessage", at + 1)) {
      if (isJsIdent(code[at + "postMessage".length])) continue;
      const o = objectBefore(code, at);
      if (!o) continue;
      const escapes = o.name === "parent" ? throughGlobal(code, o.start) : o.name === "top" ? !objectBefore(code, o.start) : false;
      if (escapes) later.push(["port-escape", s.at + o.start, `${o.name}.postMessage`]);
    }
    for (let at = code.indexOf("top"); at >= 0; at = code.indexOf("top", at + 1)) {
      if ((at > 0 && isJsIdent(code[at - 1])) || isJsIdent(code[at + 3])) continue;
      const o = objectBefore(code, at);
      if (o && /^(?:window|self|globalThis)$/.test(o.name) && !objectBefore(code, o.start)) later.push(["port-escape", s.at + at, `${o.name}.top`]);
    }
    const lower = blankJs(s, true).toLowerCase();
    if (lower.includes("keydown")) keydown = true;
    for (let at = lower.indexOf("dragstart"); at >= 0; at = lower.indexOf("dragstart", at + 1)) dragstarts.push(s.at + at);
  }

  // The markup, in order.
  const controls: Control[] = [];
  let labelDepth = 0;
  const labelFor = new Set<string>();
  const inputs: { at: number; name: string; id: string }[] = [];
  let pending: DotTag | null = null;
  const dots: DotTag[] = [];
  const draggables: number[] = [];
  const marks: [Rule, number, string][] = [];
  const settle = (empty: boolean) => {
    if (!pending) return;
    pending.empty = empty;
    if (pending.empty || pending.hidden) dots.push(pending);
    pending = null;
  };
  const close = () => {
    const c = controls.pop();
    if (!c) return;
    if (c.icon && !c.named && !c.labelled) marks.push(["unlabelled-control", c.at, `<${c.name}>`]);
    const outer = controls[controls.length - 1];
    if (outer) {
      outer.named ||= c.named;
      outer.icon ||= c.icon;
    }
  };
  for (const ev of doc.events) {
    if (ev.kind === "text" && !/\S/.test(decode(ev.text))) continue;
    if (ev.kind === "end" && pending && (pending as DotTag).name === ev.name) settle(true);
    else settle(false);
    if (ev.kind === "text") {
      const top = controls[controls.length - 1];
      if (top) top.named = true;
      continue;
    }
    if (ev.kind === "end") {
      if (ev.name === "label") labelDepth = Math.max(0, labelDepth - 1);
      else if (controls[controls.length - 1]?.name === ev.name) close();
      continue;
    }
    const t = ev.tag;
    const value = (name: string) => t.attrs.find((a) => a.name === name)?.value;
    const said = (name: string) => /\S/.test(value(name) ?? "");
    const top = controls[controls.length - 1];
    if (top) {
      if (t.name === "svg" || t.name === "pill-icon") top.icon = true;
      // A name inside it names it: aria-label, alt or aria-labelledby on anything, a kit icon's label, an SVG's title.
      if (said("aria-label") || said("alt") || said("aria-labelledby") || (t.name === "pill-icon" && said("label")) || (t.name === "svg" && said("title"))) top.named = true;
    }
    if (t.name === "label") {
      labelDepth++;
      const target = (value("for") ?? "").trim();
      if (target) labelFor.add(target);
    }
    const labelled = said("aria-label") || said("aria-labelledby") || said("title");
    if (t.name === "button" || (t.name === "a" && value("href") !== undefined)) controls.push({ name: t.name === "button" ? "button" : "a", at: t.at, labelled, named: false, icon: false });
    const field = t.name === "input" ? !/^(?:hidden|submit|button|reset)$/.test((value("type") ?? "").trim().toLowerCase()) : t.name === "select" || t.name === "textarea";
    if (field && !labelled && !said("placeholder") && labelDepth === 0) inputs.push({ at: t.at, name: t.name, id: (value("id") ?? "").trim() });
    const classes = (value("class") ?? "").split(/\s+/).filter(Boolean);
    const dotNamed = classes.some((c) => /status-dot|dot-indicator|state-dot/.test(c.toLowerCase()));
    if (dotNamed || value("data-dot") !== undefined) marks.push(["status-dot", t.at, `<${t.name}>`]);
    else if (t.name === "span" || t.name === "i" || t.name === "div") {
      const inline = dotStyle(value("style") ?? "");
      const hidden = (value("aria-hidden") ?? "").trim().toLowerCase() === "true";
      if (inline || classes.length) pending = { name: t.name, at: t.at, classes, inline, hidden, empty: false };
    }
    if ((value("draggable") ?? "").trim().toLowerCase() === "true" && !said("aria-keyshortcuts")) draggables.push(t.at);
    const label = value("aria-label");
    if ((label !== undefined && label.split(/[^A-Za-z]+/).some((w) => /^(?:move|reorder)/i.test(w))) || value("data-move") !== undefined) moveControl = true;
  }
  settle(false);
  while (controls.length) close();
  for (const f of inputs) if (!f.id || !labelFor.has(f.id)) marks.push(["unlabelled-control", f.at, `<${f.name}>`]);
  for (const d of dots) if (d.inline || d.classes.some((c) => dotClasses.has(c))) marks.push(["status-dot", d.at, `<${d.name}>`]);
  if (!moveControl) for (const at of draggables) marks.push(["drag-only", at, 'draggable="true"']);
  if (!keydown) for (const at of dragstarts) marks.push(["drag-only", at, "dragstart"]);
  for (const [rule, at, excerpt] of [...marks, ...later]) add(rule, at, excerpt);
}
