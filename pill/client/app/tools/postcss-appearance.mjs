// What the build does to the app's own stylesheets for the Appearance choices (wiki design/appearance-and-theming), so
// the sheets stay written as they are drawn at the defaults, and a rule written tomorrow follows every choice with
// nothing to remember. Two passes over each sheet of `src/`:
//
// Text size (`scaleType`). A size of type said in px (`font:500 13px/20px …`, `font-size:12px`, a `--t-…` or `--u-t-…`
// shorthand, the px line under one) is read as a token of the type scale (`src/appearance/typeScale.ts`), its px left as
// the token's fallback: at 100% the page is the same to the pixel. Code takes the code size, what is read the reading
// size, the rest the text size. What must not move is listed in FIXED, each with why.
//
// Motion (`motionChoice`). CSS cannot be told to answer `prefers-reduced-motion` another way, so every such block is said
// twice: as it is, but not where the member chose the other way, and once more with no query where they chose this one.
// The choice stands on the root (`html[data-u-motion="full" | "reduced"]`; System says nothing) and is asked by a
// `:where()` on the rule's own subject, which adds no weight and reaches the root itself, a rule inside an `@scope` and
// a pseudo-element: the cascade is as it was. Done here and not by rewriting `document.styleSheets` as the page runs:
// a sheet that comes late, a shadow root or a web view's own scheme cannot be missed.
//
// A sheet read as text (`?raw`: a Page's kit, whose frame has a root of its own) is not a stylesheet to the build and is
// left alone.

import { CHANNELS, LINES, SIZES, floorOf, lineFloorOf, nameOf, typeScaleDecls } from "../src/appearance/typeScale.ts";

// ------------------------------------------------------------------------------------------------------ text size

/**
 * Type that never scales, by its sheet and its selector, with why. Icons, marks and avatars are drawings; a document's
 * paper has its own zoom. Every entry must match a rule (`appearance-css.test.mjs`): one that no longer does is taken out.
 */
export const FIXED = [
  // A document, a slide, a sheet and a PDF are paper: their size is the file's, and the view's own zoom draws it.
  ["deliverables/office/css/document.css", /^\.dlv-office-doc$/],
  ["deliverables/office/docs-parity.css", /\.dlv-office-doc$|^\.dlv-docs-ruler-n$/],
  ["deliverables/office/css/deck.css", /^\.dlv-od-edit$/],
  ["deliverables/office/sheets-parity.css", /\.dlv-grid td$|^\.dlv-tool-glyph>span$/],
  ["deliverables/office/slides-parity.css", /\.dlv-sp-case>span$/],
  ["deliverables/deliverables.css", /^\.dlv-grid$|^\.dlv-doc$|\.dlv-marker$|^\.dlv-icon-btn$/],
  ["deliverables/adapters/adapters.css", /^\.dla-pin-n$|^\.dla-cell-note$|^\.dla-grid-in$/],
  ["deliverables/pdf/pdf-editor.css", /^\.pdfe-thumb-n$|^\.pdfe-face$/],
  // A letter in an avatar, a project's icon or a chip's mark: as big as the mark it is in.
  ["deliverables/library.css", /\.dlx-pi\.dlx-pi$/],
  ["design/app.css", /\.pic\.ltr$/],
  ["design/asks-focus.css", /\.akp-i$/],
  ["design/assistant.css", /^\.apic\.aplg$/],
  ["design/in-app.css", /\.ntp-pic\.ltr$|^\.iac-tap-n$|^\.oo-lead \.pic/],
  ["design/inline-composer.css", /\.icqm$/],
  ["design/mentions.css", /\.mna$|\.mnp-ic$/],
  ["onboarding/onboarding.css", /\.onb-av$/],
  ["search/search.css", /\.pic\.ltr\.pi$/],
  ["shell/dock.css", /\.u-more-pic$|^\.u-dock-n$/],
  // A drawing: a chart's words are laid out with its marks, a glyph is an icon, a numbered pin a mark.
  // A file in the Library is one, drawn as wide as its tile: its words are as large as the tile has room for.
  ["deliverables/library/showcase.css", /^\.sp-/],
  ["design/canvas.css", /^\.viz text|^\.rvn$|^\.rvln$/],
  ["design/files-native.css", /-drag-handle$/],
  ["wiki/wiki.css", /\.wk-swa$/],
];

/** A shorthand kept as a token of the app's own: `--t-ui`, `--u-t-read`, `--upn-title`, a diff's own size. */
const SHORTHAND = /^--(?:u-)?t-[\w-]+$|^--upn-[\w-]+$/;
const DIFFS = /^--diffs-(font-size|line-height)$/;
const READ_SHEETS = /(?:^|\/)design\/pierre\.css$/;
const CODE_PART = /\[data-markdown=["']?code["']?\]|\.mono\b|\bcode$|-(?:sha|hash)$/;

const sizeOf = (px, ch) => {
  const n = Number(px);
  if (SIZES.includes(n)) return `var(${CHANNELS[ch].size}${nameOf(n)},${px}px)`;
  const floor = floorOf(n);
  const v = `calc(${px}px * var(${CHANNELS[ch].scale},1))`;
  return floor ? `max(${floor}px,${v})` : v;
};
const lineOf = (px, ch) => {
  const n = Number(px);
  if (LINES.includes(n)) return `var(${CHANNELS[ch].line}${nameOf(n)},${px}px)`;
  const floor = lineFloorOf(n);
  const v = `calc(${px}px * var(${CHANNELS[ch].scale},1))`;
  return floor ? `max(${floor}px,${v})` : v;
};

const PX = "(\\d*\\.?\\d+)px";
/** `13px/20px`, `13px/1.25` or a lone `11px`, where a shorthand has its size: after a space, a `,` or the start. */
const PAIR = new RegExp(`(^|[\\s,(])${PX}(?:\\s*/\\s*(?:${PX}|([\\d.]+)))?(?=\\s|$)`, "g");

/** A `font` value with its size, and its line's when that is px, as tokens. */
export function scaledFont(value, ch) {
  return value.replace(PAIR, (_all, lead, size, line, bare) => `${lead}${sizeOf(size, ch)}${line ? `/${lineOf(line, ch)}` : bare ? `/${bare}` : ""}`);
}

const LONE = new RegExp(`^${PX}(\\s*!important)?$`);
/** `var(--diffs-font-size,13px)`: a token of the app's own and its fallback, which follows the size too. */
const HELD = new RegExp(`^(var\\(--diffs-[\\w-]+,\\s*)${PX}\\)$`);

/** A rule's selector as the lists above read it: one line, single spaces. */
const flat = (s) => s.replace(/\s+/g, " ").trim();

/** Which size a declaration follows. */
function channelOf(file, rule, decl) {
  if (/mono/.test(decl.value) || DIFFS.test(decl.prop)) return "mono";
  if (/^--(?:u-)?t-read$/.test(decl.prop)) return "read";
  if (HELD.test(decl.value)) return "mono";
  if (rule.selectors?.every((s) => CODE_PART.test(flat(s)))) return "mono";
  if (rule.nodes?.some((d) => d.type === "decl" && d.prop === "font-family" && /mono/.test(d.value))) return "mono";
  if (READ_SHEETS.test(file)) return "read";
  return "ui";
}

/** The file as FIXED names it: its path under `src/`. Null for a package's sheet, which may stand under a `src/` of its own. */
const under = (from) => {
  const at = (from ?? "").replaceAll("\\", "/").split("?")[0];
  if (at.includes("/node_modules/")) return null;
  const i = at.lastIndexOf("/src/");
  return i < 0 ? null : at.slice(i + 5);
};

/** The rules of FIXED this rule is under, by index. */
export const fixedBy = (file, rule) => FIXED.flatMap(([sheet, sel], i) => (sheet === file && rule.selectors?.some((s) => sel.test(flat(s))) ? [i] : []));

function scaleType(root, file) {
  root.walkDecls((d) => {
    const prop = d.prop.toLowerCase();
    const short = prop === "font" || SHORTHAND.test(prop);
    if (!short && prop !== "font-size" && prop !== "line-height" && !DIFFS.test(prop)) return;
    if (!d.value.includes("px")) return;
    const rule = d.parent;
    if (rule?.type !== "rule") return;
    // A face's own descriptors and a keyframe's steps are no text of ours.
    if (rule.parent?.type === "atrule" && /keyframes$/i.test(rule.parent.name)) return;
    if (fixedBy(file, rule).length) return;
    const ch = channelOf(file, rule, d);
    if (short) {
      const next = scaledFont(d.value, ch);
      // What is read has a typeface of its own: the interface's, until one is chosen.
      d.value = /^--(?:u-)?t-read$/.test(prop) ? next.replace(/var\((--(?:pd|u)-sans)\)/, "var(--u-read-font,var($1))") : next;
      return;
    }
    const lone = LONE.exec(d.value);
    const held = HELD.exec(d.value);
    if (prop === "font-size" || prop === "--diffs-font-size") {
      if (lone) d.value = sizeOf(lone[1], ch) + (lone[2] ?? "");
      else if (held) d.value = `${held[1]}${sizeOf(held[2], ch)})`;
      return;
    }
    if (held) return void (d.value = `${held[1]}${lineOf(held[2], ch)})`);
    if (!lone) return;
    // A line as tall as its box centres one line of words in it: it goes with the box, not the words.
    const sized = rule.nodes.some((x) => x.type === "decl" && (x.prop === "font-size" || x.prop === "font") && /var\(--u-(?:f|scale|read-scale|mono-scale)/.test(x.value));
    const boxed = rule.nodes.some((x) => x.type === "decl" && x.prop === "height" && /^\d+px$/.test(x.value));
    if (!sized && (boxed || Number(lone[1]) > 24)) return;
    d.value = lineOf(lone[1], ch) + (lone[2] ?? "");
  });
}

/** `@pill-type-scale;`, once in `appearance/appearance.css`: the scale's tokens, said on the rule it stands in. */
function typeScale(root, helpers) {
  root.walkAtRules("pill-type-scale", (at) => {
    const rule = at.parent;
    const decls = (rounded) => Object.keys(CHANNELS).flatMap((ch) => typeScaleDecls(ch, rounded).map(([prop, value]) => helpers.decl({ prop, value })));
    const supports = helpers.atRule({ name: "supports", params: "(width: round(nearest, 1px, 1px))" });
    supports.append(helpers.rule({ selector: rule.selector, nodes: decls(true) }));
    rule.after(supports);
    at.replaceWith(decls(false));
  });
}

// ------------------------------------------------------------------------------------------------------ motion

const QUERY = /^\(\s*prefers-reduced-motion\s*:\s*(reduce|no-preference)\s*\)$/i;
/** Where a rule's subject stands under a root that says `is`, or does not say `not`. No weight of its own. */
const said = (is) => `:where(html[data-u-motion="${is}"],html[data-u-motion="${is}"] *)`;
const unsaid = (is) => `:where(html:not([data-u-motion="${is}"]),html:not([data-u-motion="${is}"]) *)`;

/** Splits a selector at its top-level commas. */
export function branches(selector) {
  const out = [];
  let from = 0;
  scan(selector, (c, i, depth) => {
    if (c === "," && depth === 0) {
      out.push(selector.slice(from, i));
      from = i + 1;
    }
  });
  out.push(selector.slice(from));
  return out.map((s) => s.trim()).filter(Boolean);
}

/** Walks a selector's characters, strings and escapes skipped, telling how deep in brackets each stands. */
function scan(s, f) {
  let depth = 0;
  for (let i = 0; i < s.length; i++) {
    const c = s[i];
    if (c === "\\") {
      i++;
      continue;
    }
    if (c === '"' || c === "'") {
      for (i++; i < s.length && s[i] !== c; i++) if (s[i] === "\\") i++;
      continue;
    }
    if (c === ")" || c === "]") depth--;
    f(c, i, depth);
    if (c === "(" || c === "[") depth++;
  }
}

/** One selector with `guard` on its subject: before its pseudo-element, where it has one. */
export function guarded(one, guard) {
  let at = one.length;
  let cut = false;
  scan(one, (c, i, depth) => {
    if (depth > 0) return;
    // A new compound: whatever pseudo-element stood before was not the subject's.
    if (/[\s>+~]/.test(c)) {
      cut = false;
      at = one.length;
      return;
    }
    if (cut || c !== ":") return;
    if (one[i + 1] === ":" || /^:(?:before|after|first-line|first-letter)(?![\w-])/i.test(one.slice(i))) {
      cut = true;
      at = i;
    }
  });
  return one.slice(0, at) + guard + one.slice(at);
}

/** Every outermost style rule under `box`, its selector guarded. */
function guardAll(box, guard, fail, still) {
  for (const node of box.nodes ?? []) {
    if (node.type === "rule") node.selector = branches(node.selector).map((s) => guarded(s, guard)).join(",");
    else if (node.type === "decl") throw fail(node, "a declaration straight in a reduced-motion block nested in a rule: write the block round the rule");
    else if (node.type === "atrule" && !/^(?:-\w+-)?keyframes$|^property$|^font-face$/i.test(node.name)) guardAll(node, guard, fail, still);
    // Said with no query round it, a keyframe of this name would be every device's.
    else if (still && node.type === "atrule") throw fail(node, `"@${node.name}" in a block for less motion: say it outside, or point the rule at none`);
  }
}

function motionChoice(root) {
  const blocks = [];
  root.walkAtRules("media", (m) => {
    if (/prefers-reduced-motion/i.test(m.params)) blocks.push(m);
  });
  const fail = (node, why) => node.error(`pill-appearance: ${why}`);
  for (const m of blocks) {
    const q = QUERY.exec(m.params.trim());
    // One feature alone is every query the app has; another is refused rather than read wrong.
    if (!q) throw fail(m, `"@media ${m.params}": say prefers-reduced-motion alone, and put any other query in a block round it`);
    const [mine, other] = q[1].toLowerCase() === "reduce" ? ["reduced", "full"] : ["full", "reduced"];
    const again = m.clone();
    guardAll(m, unsaid(other), fail, mine === "reduced");
    guardAll(again, said(mine), fail, mine === "reduced");
    // The same rules with no query round them, right after: the same place in the order of the sheet. Its keyframes are
    // said once more, outside, so a member who chose Full has them on a device that asks for less.
    m.after(again.nodes);
  }
}

// ------------------------------------------------------------------------------------------------------ the plugin

/** The build's plugin (`vite.config.ts`, `css.postcss.plugins`). Only the app's own sheets, under `src/`. */
export function pillAppearance() {
  return {
    postcssPlugin: "pill-appearance",
    Once(root, helpers) {
      const file = under(root.source?.input.file ?? root.source?.input.from);
      if (file === null) return;
      typeScale(root, helpers);
      scaleType(root, file);
      motionChoice(root);
    },
  };
}
