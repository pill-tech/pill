// UI/UX Audit Wave E1 (waves/active #32976): a Deliverable over the window clears the device's safe area (UX-52), the
// Notes rail keeps to its width (UX-51), the sent notes' heading only under "Ready to send" (UX-44), and the Notes hint
// in tokens with no mid-dot, by Office kind too (UX-09).
//
// The heading is read from NotesOverlay rendered on the server through the app's own Vite and Solid; the sheets are read
// as source (the rendered geometry is `ux-audit-wave-e1-shots.mjs`'s, in a real Chrome).

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { atRuleHolding } from "./css-selectors.mjs";
import { load } from "./ts.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src");
const read = (p) => readFileSync(resolve(SRC, p), "utf8");
const notes = await load("deliverables/notes/notesModel");

// A sheet's style-rule selectors, one per entry: comments out (a quoted `/*` stays), balanced `{…}` blocks rather than
// lines, into the grouping at-rules that hold style rules (`@media`, `@supports`, …) at any depth and any layout, past
// statement at-rules (`@import …;`) and block at-rules whose body is no style rule (`@keyframes`, `@font-face`, …), each
// list split on its top-level commas (`:is(.a,.b)`, `[x="a,b"]` stay whole).
const GROUPING = new Set(["media", "supports", "container", "layer", "scope", "document", "starting-style"]);
const skipString = (css, i) => {
  const q = css[i];
  for (i++; i < css.length && css[i] !== q; i++) if (css[i] === "\\") i++;
  return i; // at the closing quote (or the end)
};
const stripComments = (css) => {
  let out = "";
  for (let i = 0; i < css.length; i++) {
    const c = css[i];
    if (c === '"' || c === "'") {
      const end = skipString(css, i);
      out += css.slice(i, end + 1);
      i = end;
    } else if (c === "/" && css[i + 1] === "*") {
      const end = css.indexOf("*/", i + 2);
      out += " ";
      i = end < 0 ? css.length : end + 1;
    } else out += c;
  }
  return out;
};
const splitTopLevel = (list) => {
  const parts = [];
  let depth = 0;
  let from = 0;
  for (let i = 0; i < list.length; i++) {
    const c = list[i];
    if (c === '"' || c === "'") i = skipString(list, i);
    else if (c === "(" || c === "[") depth++;
    else if (c === ")" || c === "]") depth--;
    else if (c === "," && depth === 0) {
      parts.push(list.slice(from, i));
      from = i + 1;
    }
  }
  parts.push(list.slice(from));
  return parts.map((p) => p.trim()).filter(Boolean);
};
const ruleSelectors = (css, out) => {
  let from = 0;
  for (let i = 0; i < css.length; i++) {
    const c = css[i];
    if (c === '"' || c === "'") i = skipString(css, i);
    else if (c === ";" || c === "}") from = i + 1; // a statement (`@import …;`) or a stray close: nothing to keep
    else if (c === "{") {
      const prelude = css.slice(from, i).trim();
      let depth = 1;
      let j = i + 1;
      for (; j < css.length && depth > 0; j++) {
        if (css[j] === '"' || css[j] === "'") j = skipString(css, j);
        else if (css[j] === "{") depth++;
        else if (css[j] === "}") depth--;
      }
      const body = css.slice(i + 1, j - 1);
      if (prelude.startsWith("@")) {
        if (GROUPING.has(/^@([\w-]+)/.exec(prelude)?.[1]?.toLowerCase())) ruleSelectors(body, out);
      } else if (prelude) out.push(...splitTopLevel(prelude));
      i = j - 1;
      from = j;
    }
  }
  return out;
};
const styleRuleSelectors = (css) => ruleSelectors(stripComments(css), []);

// --------------------------------------------------------------------------------------------- UX-09: the hint
describe("the Notes hint (UX-09)", () => {
  const KINDS = ["pdf", "image", "video", "audio", "office", "document", "spreadsheet", "presentation", "code", "diff", "data", "model3d", "markdown", "html"];
  test("tokens joined by commas: never a mid-dot, never a sentence, at either pointer", () => {
    for (const k of KINDS)
      for (const coarse of [false, true]) {
        const h = notes.notesHint(k, coarse);
        assert.ok(h.length > 0 && h.length <= 64, `${k}: ${h}`);
        assert.doesNotMatch(h, /[·•]/, `${k}: no mid-dot`);
        assert.doesNotMatch(h, /\.$/, `${k}: no sentence`);
      }
    assert.equal(notes.notesHint("pdf"), "Highlight text, click a page to pin, drag to box");
    assert.equal(notes.notesHint("image", true), "Tap to pin, drag to box");
  });
  test("an Office file says what its own kind anchors on; `office` still names all three", () => {
    assert.equal(notes.notesHint("office"), "Select cells, text or a slide to anchor");
    assert.equal(notes.notesHint("document"), "Select text to anchor");
    assert.equal(notes.notesHint("spreadsheet"), "Select cells to anchor");
    assert.equal(notes.notesHint("presentation"), "Select a slide or text to anchor");
    assert.equal(notes.notesHint("presentation", true), "Tap a slide or select text to anchor");
  });
  test("the surface asks by the Office file's own kind, `office` until its name or type says it (N1)", () => {
    assert.equal(notes.notesHintKind("office", "document"), "document");
    assert.equal(notes.notesHintKind("office", "spreadsheet"), "spreadsheet");
    assert.equal(notes.notesHintKind("office", "presentation"), "presentation");
    assert.equal(notes.notesHintKind("office", null), "office");
    assert.equal(notes.notesHintKind("pdf", null), "pdf");
    assert.equal(notes.notesHintKind("pdf", "document"), "pdf");
    assert.equal(notes.notesHintKind(undefined, null), undefined);
    assert.equal(notes.notesHint(notes.notesHintKind("office", "spreadsheet")), "Select cells to anchor");
    assert.equal(notes.notesHint(notes.notesHintKind("office", "presentation"), true), "Tap a slide or select text to anchor");
    const surface = read("deliverables/DeliverableSurface.tsx");
    assert.match(surface, /hint=\{notesHint\(notesHintKind\(adapter\(\)\.kind, officeKind\(\)\), coarsePointer\(\)\)\}/);
    assert.match(surface, /const officeKind = createMemo\(\(\) => officeKindOf\(props\.deliverable\.media_type, deliverableExt\(props\.deliverable\)\)\)/);
    assert.doesNotMatch(surface, /notesHint\(adapter\(\)\.kind/);
  });
  test("under a finger: no Click, no key a finger has not", () => {
    for (const k of KINDS) assert.doesNotMatch(notes.notesHint(k, true), /Click|click|Space|I \/ O/, k);
    assert.equal(notes.notesHint(undefined), "");
    assert.equal(notes.notesHint("nope", true), "");
  });
});

// --------------------------------------------------------------------------------------- UX-44: the heading
describe("the sent notes' heading (UX-44), rendered", () => {
  let out;
  let src;
  let mod;

  before(async () => {
    const { build } = await import("vite");
    const solid = (await import("@solidjs/vite-plugin")).default;
    src = mkdtempSync(join(here, ".ux-e1-ssr-src-"));
    out = mkdtempSync(join(APP, "node_modules", ".ux-e1-ssr-"));
    writeFileSync(join(src, "sync-stub.ts"), "export function read() { return Promise.reject(new Error('no hub in a server render')); }\n");
    writeFileSync(
      join(src, "entry.tsx"),
      `import { renderToString } from "@solidjs/web";
import { NotesOverlay } from ${JSON.stringify(resolve(SRC, "deliverables/notes/NotesOverlay.tsx"))};
export function overlay(props: any) {
  return renderToString(() => <NotesOverlay notes={[]} openCount={0} resolvedCount={0} numbers={new Map()} filter="open" onFilter={() => {}} selectedNoteId={null} onSelect={() => {}} {...props} />, { manifest: {} as any });
}
`,
    );
    await build({
      configFile: false,
      root: src,
      logLevel: "warn",
      plugins: [solid()],
      define: { __PILL_APP_VERSION__: JSON.stringify("") },
      resolve: { alias: [{ find: /^\.\.\/\.\.\/sync$/, replacement: join(src, "sync-stub.ts") }, ...SYNC_ALIAS] },
      ssr: { noExternal: [/^@ui-sdk\//] },
      build: { ssr: join(src, "entry.tsx"), outDir: out, emptyOutDir: true, target: "node22", sourcemap: false },
    });
    writeFileSync(join(out, "package.json"), '{"type":"module"}\n');
    const entry = ["entry.mjs", "entry.js"].map((f) => join(out, f)).find((f) => existsSync(f));
    assert.ok(entry, "the server bundle was written");
    mod = await import(pathToFileURL(entry).href);
  });

  after(() => {
    for (const dir of [out, src]) if (dir && existsSync(dir)) rmSync(dir, { recursive: true, force: true });
  });

  const AGENT = { kind: "thread", thread: "thr_a" };
  const ME = { kind: "member", member: "mem_1" };
  const note = (over = {}) => ({ id: "dnt_1", deliverable: "del_1", revision: "rev_1", selector: { kind: "whole" }, body: "Check this against the ledger.", author: AGENT, batch_state: "sent", sent_at: 1, status: "open", remap_state: "exact", created_at: 1, updated_at: 1, ...over });
  const draft = note({ id: "dnt_2", batch_state: "draft", author: ME, sent_at: undefined, body: "Tighten the wording." });
  const sec = (html) => [...html.matchAll(/<h3 class="dlv-sec"[^>]*>([\s\S]*?)<\/h3>/g)].map((m) => m[1].replace(/<!--[\s\S]*?-->/g, "").trim());
  const numbers = new Map([["dnt_1", 1], ["dnt_2", 2]]);

  test("no drafts, no replies, no edits: the list under the tabs has no second Open", () => {
    const html = mod.overlay({ notes: [note()], openCount: 1, numbers });
    assert.match(html, /Check this against the ledger/);
    assert.match(html, /aria-label="Open"/, "the section still names itself for a reader");
    assert.deepEqual(sec(html), []);
  });
  test("Resolved alone: no second Resolved under its tab", () => {
    const html = mod.overlay({ notes: [note({ status: "resolved" })], filter: "resolved", resolvedCount: 1, numbers });
    assert.deepEqual(sec(html), []);
  });
  test("with Ready to send above: both headings, so the two lists stay apart", () => {
    assert.deepEqual(sec(mod.overlay({ notes: [note()], drafts: [draft], openCount: 1, numbers })), ["Ready to send", "Open"]);
    // A reply that waits stands inside the card it answers (#36396): nothing above the list, so no headings.
    assert.deepEqual(sec(mod.overlay({ notes: [note()], replies: new Map([["dnt_1", "On it."]]), openCount: 1, numbers })), []);
    const edits = { fromRevision: "rev_4", fromSeq: 4, toRevision: "rev_6", toSeq: 6, editRevisionIds: ["rev_5", "rev_6"], headline: "Your edits (rev 4 → 6)" };
    assert.deepEqual(sec(mod.overlay({ notes: [note()], edits, openCount: 1, numbers })), ["Ready to send", "Open"]);
  });
  test("Resolved never has Ready to send above it: no heading, drafts or not", () => {
    assert.deepEqual(sec(mod.overlay({ notes: [note({ status: "resolved" })], drafts: [draft], filter: "resolved", resolvedCount: 1, numbers })), []);
  });
});

// --------------------------------------------------------------------------------------- UX-51: the rail
describe("the Notes rail keeps to its width (UX-51)", () => {
  const rail = read("deliverables/notes/notes-rail.css");
  const DEEPER = /^\.dlv-(?:body|notes|notes-list)(?:>|\s)\S/;
  test("NotesOverlay brings its sheet", () => {
    assert.match(read("deliverables/notes/NotesOverlay.tsx"), /\nimport "\.\/notes-rail\.css";\n/);
  });
  test("one track that never outgrows the list, rows and words that give way", () => {
    assert.match(rail, /\.dlv-notes-list :is\(\.dlv-note-rows,\.dlv-replies\)\{grid-template-columns:minmax\(0,1fr\);min-width:0\}/);
    assert.match(rail, /\.dlv-notes-list :is\(\.dlv-note,\.dlv-reply\)\{min-width:0;max-width:100%;box-sizing:border-box\}/);
    assert.match(rail, /\.dlv-notes-list>\.dlv-notes-scroll\{overflow-x:hidden\}/);
    assert.match(rail, /\.dlv-notes-list \.dlv-place\{[^}]*min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap\}/);
    assert.match(rail, /\.dlv-notes-list :is\(\.dlv-note-body,\.dlv-note-by,\.dlv-reply>span\)\{min-width:0;overflow-wrap:anywhere\}/);
  });
  test("every rule a class deeper than the surface's: it wins whichever sheet the bundle puts first", () => {
    // DeliverableView imports the surface (and so NotesOverlay and this sheet) before deliverables.css.
    const view = read("deliverables/DeliverableView.tsx");
    assert.ok(view.indexOf('from "./DeliverableSurface"') < view.indexOf('import "./deliverables.css"'));
    const selectors = styleRuleSelectors(rail);
    assert.ok(selectors.length > 0, "the sheet's rules were read");
    // The coarse pointer's rule sits inside `@media`: read too, never skipped (nor its prelude read as a selector).
    assert.ok(selectors.includes('.dlv-notes-list :is(.dlv-note,.dlv-reply)>:is(.me-dict,[data-slot="popover-trigger"])'), "the @media rule's selector was read");
    for (const one of selectors) assert.match(one, DEEPER, one);
  });
  test("the selector reader: rules in @media and @supports on one line or many, comments and strings with { and , skipped", () => {
    const css = String.raw`/* .x{a:1} a comment, with { and } */
@charset "utf-8";
@import url("x{,}.css");
.dlv-notes>.a{content:"{,}"}
.dlv-notes>.g::before{content:"\"{,/*"}
@media (pointer:coarse){.dlv-notes-list .b,.dlv-body>.c{x:1}}
@supports (display:grid) {
  @media (min-width: 600px) {
    .dlv-notes .d[data-x="a,b"],
    .dlv-notes-list :is(.e,.f) > [data-y='p,q'] { y: 2 }
  }
}
@keyframes k{from{opacity:0}to{opacity:1}}
@font-face{font-family:"x"}
@layer base;
@media (max-width: 1px) { .dlv-note { z: 3 } }
`;
    const got = styleRuleSelectors(css);
    assert.deepEqual(got, [
      ".dlv-notes>.a",
      ".dlv-notes>.g::before",
      ".dlv-notes-list .b",
      ".dlv-body>.c",
      '.dlv-notes .d[data-x="a,b"]',
      ".dlv-notes-list :is(.e,.f) > [data-y='p,q']",
      ".dlv-note",
    ]);
    // The rule under `@media` a class short of the surface's is found, so the check above would fail on it.
    assert.deepEqual(got.filter((one) => !DEEPER.test(one)), [".dlv-note"]);
  });
  test("the sent list alone under the tabs keeps 4px of air; Ready to send above it keeps its own", () => {
    assert.match(rail, /\n\.dlv-notes-list>\.dlv-notes-scroll>section:first-child:not\(\.dlv-ready\)\{padding-top:4px\}/);
  });
  test("a reply's author stands on its own line over its words", () => {
    assert.match(rail, /\n\.dlv-notes-list \.dlv-reply\{display:grid;grid-template-columns:minmax\(0,1fr\);gap:2px\}/);
  });
  test("no mid-dot and no focus ring of its own", () => {
    assert.doesNotMatch(rail, /·/);
    assert.doesNotMatch(rail, /outline/);
  });
});

// ---------------------------------------------------------------------------------- UX-52: the safe area
describe("a Deliverable over the window clears the safe area (UX-52)", () => {
  const ask = read("asks/ask-view.css");
  const dlo = read("deliverables/DeliverableOverlay.css");
  const OVER = String.raw`\.akp-file:is\(\[data-placement="compare"\],\[data-placement="fullpage"\]\)`;
  test("Expanded and Compare (an ask's pin, Notice Focus): top and sides in the box, the foot over the home indicator", () => {
    assert.match(ask, new RegExp(`\\n${OVER}\\{position:fixed;[^}]*box-sizing:border-box;padding:var\\(--u-safe-t,0px\\) var\\(--u-safe-r,0px\\) 0 var\\(--u-safe-l,0px\\)\\}`));
    assert.match(ask, new RegExp(`\\n${OVER} \\.dlv-host-foot\\{padding-bottom:max\\(8px,var\\(--u-safe-b,0px\\)\\)\\}`));
  });
  test("with no host foot, Compare's decision or the tray clears the home indicator, once (a phone's surface has its own; no Steer foot, #38561)", () => {
    assert.match(ask, new RegExp(`\\n${OVER} \\.dlv:not\\(\\[data-placement=mobile\\]\\)>\\.dlv-decide\\{padding-bottom:max\\(12px,var\\(--u-safe-b,0px\\)\\)\\}`));
    // Nothing at the foot (nothing to answer, decide or send): the surface's own end clears it (#40228 P2-1).
    assert.match(ask, new RegExp(`\\n${OVER} \\.dlv:not\\(\\[data-placement=mobile\\]\\):not\\(:has\\(>\\.dlv-foot\\)\\)\\{box-sizing:border-box;padding-bottom:var\\(--u-safe-b,0px\\)\\}`));
    // The tray clears it in its own box; nothing pads the foot around it too (never twice).
    assert.match(ask, new RegExp(`\\n${OVER} \\.dlv>\\.dlv-foot:not\\(\\.dlv-host-foot\\)>\\.dlv-tray-foot\\{padding-bottom:max\\(8px,var\\(--u-safe-b,0px\\)\\)\\}`));
    assert.doesNotMatch(ask, new RegExp(`${OVER} \\.dlv[^{]*>\\.dlv-foot:not\\(\\.dlv-host-foot\\)\\{`));
    assert.doesNotMatch(ask, /dlv-steer/);
    assert.doesNotMatch(read("deliverables/deliverables.css"), /\.dlv-steer/);
    assert.match(read("deliverables/deliverables.css"), /\n\.dlv\[data-placement=mobile\]>\.dlv-foot:not\(\.dlv-host-foot\)>\.dlv-tray-foot\{padding-bottom:max\(8px,var\(--u-safe-b\)\)\}/);
  });
  test("the Deliverable Overlay: the same, on the box inset in it (an absolute box ignores its parent's padding)", () => {
    assert.match(dlo, new RegExp(`\\n\\.dlo>${OVER}\\{box-sizing:border-box;padding:var\\(--u-safe-t,0px\\) var\\(--u-safe-r,0px\\) 0 var\\(--u-safe-l,0px\\)\\}`));
    assert.match(dlo, /\n\.dlo \.dlv-host-foot\{padding-bottom:max\(8px,var\(--u-safe-b,0px\)\)\}/);
    // `.dlo` itself stays at the window's edges, in the ground's colour: the band over the bar is never bare.
    assert.match(dlo, /\n\.dlo\{position:fixed;inset:var\(--vv-top,0px\) 0 auto 0;[^}]*background:var\(--u-ground\)/);
  });
  test("a phone's surface clears the top itself: the box adds nothing under it (never twice)", () => {
    assert.match(read("deliverables/deliverables.css"), /\n\.dlv\[data-placement=mobile\]\{position:fixed;[^}]*padding-top:var\(--u-safe-t\)\}/);
    assert.match(ask, new RegExp(`\\n${OVER}:has\\(\\[data-placement="mobile"\\]\\)\\{padding:0\\}`));
    assert.match(dlo, new RegExp(`\\n\\.dlo>${OVER}:has\\(\\[data-placement="mobile"\\]\\)\\{padding:0\\}`));
    // The overlay frames its file Expanded only (a phone's surface inside it): a `mobile` box there is never drawn.
    assert.match(read("deliverables/DeliverableOverlay.tsx"), /<PinFrame placement="fullpage"/);
    assert.doesNotMatch(read("deliverables/DeliverableOverlay.tsx"), /<PinFrame placement=\{/);
    assert.doesNotMatch(stripComments(dlo), /\.akp-file\[data-placement="mobile"\]/);
  });
});

describe("a proposal's decisions and Compare (UX Audit Wave E2 polish)", () => {
  const css = stripComments(read("deliverables/deliverables.css"));
  // The finger's block the bar's own pills are set in, by what it holds: later features append blocks of their own.
  const { start, text: coarse } = atRuleHolding(css, "@media (pointer:coarse)", ".dlv-bar .dlv-btn{");
  const base = css.slice(0, start);
  test("Reject and Accept are pills, under a mouse and under a finger (Polish 1)", () => {
    assert.match(base, /\n\.dlv-proposal-actions \.dlv-btn\{border-radius:var\(--u-r-pill\)\}/);
    assert.match(base, /\n\.dlv-decide \.dlv-btn\{padding-inline:14px\}/);
    assert.match(base, /\n@media not \(pointer:coarse\)\{\.dlv-decide \.dlv-proposal-actions\{gap:8px\}\}/);
    assert.match(coarse, /\.dlv-proposal-actions \.dlv-btn\{box-sizing:border-box;border:6px solid transparent;border-radius:var\(--u-r-pill\);background-clip:padding-box;padding-inline:8px\}\s*\.dlv-decide \.dlv-btn\{padding-inline:12px\}/);
    assert.doesNotMatch(css, /\.dlv-proposal-actions \.dlv-btn\{[^}]*border-radius:calc\(/, "never a soft square on a decision");
  });
  test("Compare hides the quoted notes' chips, so both sides start level (Polish 2)", () => {
    assert.match(css, /\n\.dlv-compare \.dla-quotes\{display:none\}/);
  });
  test("Compare's side heads sit on the surface's gutter (Polish 3)", () => {
    assert.match(css, /\n\.dlv-cmp-head\{[^}]*padding:6px var\(--u-gutter\);/);
  });
  test("Compare's side heads are one line each, the summary alone giving way (waves/active #77180)", () => {
    const rule = (sel) => css.match(new RegExp(`\\n${sel.replace(/[.]/g, "\\$&")}\\{([^}]*)\\}`))?.[1].split(";") ?? [];
    const has = (sel, ...want) => assert.deepEqual(want.filter((d) => !rule(sel).includes(d)), [], sel);
    const cut = ["min-width:0", "overflow:hidden", "text-overflow:ellipsis", "white-space:nowrap"];
    has(".dlv-side", "grid-template-columns:minmax(0,1fr)");
    has(".dlv-cmp-head", "min-width:0", "overflow:hidden", "white-space:nowrap");
    has(".dlv-cmp-head strong", "flex:none", "white-space:nowrap");
    has(".dlv-cmp-who", "flex:0 1 auto", ...cut);
    has(".dlv-cmp-what", "flex:1 1 0", "margin-inline-start:8px", ...cut);
    const view = read("deliverables/CompareView.tsx");
    assert.match(view, /<span class="dlv-cmp-who">\{h\(\)\.line\}<\/span>/);
    assert.match(view, /<span class="dlv-cmp-what" title=\{props\.what\}>\{props\.what\}<\/span>/);
  });
  test("Compare's word in the bar keeps 12px either side under a finger, where there is room (Polish 4)", () => {
    assert.match(coarse, /@container dlv \(min-width:440px\)\{\.dlv-bar \.dlv-compare-btn\{padding-inline:12px\}\}/);
    // After the bar's own 6px, so it wins at the same weight.
    assert.ok(coarse.indexOf(".dlv-bar .dlv-compare-btn{padding-inline:12px}") > coarse.indexOf(".dlv-bar .dlv-btn{padding-inline:6px}"));
  });
});
