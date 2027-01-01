// Words hidden for a screen reader never run a pane sideways (itm_01MAD6GRTMFQCXKPPY37XC44KN). A fresh notice's title
// ends in `<span class="sr">, new</span>`; the desktop's Inbox cuts that title to one line (`white-space:nowrap`). Its
// `.sr` is absolutely placed, and with no inline inset it stood at its place in the line, the end of the whole uncut
// title (2589px in a 1122px pane): placed by `.akno-w`, not by the title that cuts it, so nothing cut it, and the
// Inbox's pane (a scroller, app.css) scrolled sideways under a trackpad or a finger. Every screen-reader utility, found
// by its shape (absolute, 1px by 1px, clipped away), is held at its placing box's start edge (`inset-inline-start:0`, its
// block position left where the words are), but the parts' own words named in EXEMPT; the boards' `.sr` (pulled whole
// by tools/boards.py, never edited) by one hand-owned `.bd .sr` in app.css. The Inbox's cut lines hold what they
// hide themselves. The page is measured in inbox-sr-overflow-e2e.test.mjs, the selection menu in selection-menu-sr-e2e.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { appSheets } from "./app-sheets.mjs";
import { balanced, splitList } from "./css-selectors.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const strip = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "");
const read = (p) => strip(readFileSync(resolve(SRC, p), "utf8"));

/** Every style rule of a sheet, inside @scope, @container, @media and @layer too, as [selectors, declarations]. */
function rules(css) {
  const out = [];
  let depth = 0;
  let start = 0;
  let sel = "";
  for (let i = 0; i < css.length; i++) {
    const c = css[i];
    if (c === "{") {
      if (depth === 0) {
        sel = css.slice(start, i).trim();
        start = i + 1;
      }
      depth++;
    } else if (c === "}") {
      depth--;
      if (depth === 0) {
        const body = css.slice(start, i);
        if (sel.startsWith("@")) out.push(...rules(body));
        else out.push([sel, body]);
        start = i + 1;
      }
    }
  }
  return out;
}
const decls = (body) => body.split(";").map((d) => d.replace(/\s+/g, "").toLowerCase()).filter(Boolean);
const declsOf = (css, selector) => rules(css).filter(([s]) => splitList(s).map((x) => x.replace(/\s+/g, " ").trim()).includes(selector)).flatMap(([, d]) => decls(d));

function sheets(dir, out = []) {
  for (const n of readdirSync(dir)) {
    const p = join(dir, n);
    if (statSync(p).isDirectory()) sheets(p, out);
    else if (n.endsWith(".css")) out.push(p);
  }
  return out;
}

/** Sheets pulled from the boards (tools/boards.py rewrites them whole): their first line says so, and nothing is held there. */
const GENERATED = /^\/\* Pulled from the boards by tools\/boards\.py\. Do not edit/;

/** A rule draws words for a screen reader alone: placed absolutely, one pixel each way, clipped away. */
const hidden = (d) => d.includes("position:absolute") && d.includes("width:1px") && d.includes("height:1px") && d.some((x) => x === "clip-path:inset(50%)" || x.startsWith("clip:rect(0"));

/** A selector's last compound, without `:where(...)`/`:is(...)` however deep they nest, e.g. `.sr` for `:where(.s10h) .sr`. */
function subject(sel) {
  let one = sel.trim().replace(/\s+/g, " ");
  for (const combinator of [" ", ">", "+", "~"]) one = splitList(one, combinator).at(-1) ?? "";
  for (let at; (at = one.search(/:(?:where|is)\(/)) >= 0; ) {
    let end = at;
    do {
      end = one.indexOf(")", end) + 1;
      assert.ok(end > 0, `${sel}: every parenthesis is closed`);
    } while (!balanced(one.slice(at, end)));
    one = one.slice(0, at) + one.slice(end);
  }
  return one;
}
/** Selector specificity [ids, classes, elements]: `:where()` weighs nothing, `:is/:not/:has` their heaviest argument. */
const add = (a, b) => [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
const cmp = (a, b) => a[0] - b[0] || a[1] - b[1] || a[2] - b[2];
function spec(sel) {
  let s = [0, 0, 0];
  let i = 0;
  while (i < sel.length) {
    const c = sel[i];
    if (c === "#" || c === ".") {
      s = add(s, c === "#" ? [1, 0, 0] : [0, 1, 0]);
      i++;
      while (i < sel.length && /[\w-]/.test(sel[i])) i++;
    } else if (c === "[") {
      s = add(s, [0, 1, 0]);
      i = sel.indexOf("]", i) + 1;
    } else if (c === ":") {
      const el = sel[i + 1] === ":";
      i += el ? 2 : 1;
      let name = "";
      while (i < sel.length && /[\w-]/.test(sel[i])) name += sel[i++];
      let arg = null;
      if (sel[i] === "(") {
        let depth = 0;
        const from = i + 1;
        for (; i < sel.length; i++) {
          if (sel[i] === "(") depth++;
          if (sel[i] === ")" && --depth === 0) break;
        }
        arg = sel.slice(from, i);
        i++;
      }
      if (el) s = add(s, [0, 0, 1]);
      else if (name === "where") continue;
      else if (["is", "not", "has"].includes(name)) s = add(s, splitList(arg).map(spec).sort(cmp).at(-1));
      else s = add(s, [0, 1, 0]);
    } else if (/[a-zA-Z]/.test(c)) {
      s = add(s, [0, 0, 1]);
      while (i < sel.length && /[\w-]/.test(sel[i])) i++;
    } else i++;
  }
  return s;
}

test("the selector readers weigh and split as the cascade does", () => {
  assert.equal(subject(":where(.s10h) .sr"), ".sr");
  assert.equal(subject(".sr:where(.th .ask)"), ".sr");
  assert.equal(subject(".onb .onb-vh"), ".onb-vh");
  assert.equal(subject(".a > .b:is(.c, .d)~.sr"), ".sr");
  assert.equal(subject(".sr:where(.bd :is(input,textarea)):where(:is(.s10h,.th .ask) *,:not(:is(.th,.s10h) *),:not(:is(.sh,.ask) *))"), ".sr", "a field's own: lists in lists, spaces in them");
  assert.deepEqual(spec(".bd .sr"), [0, 2, 0]);
  assert.deepEqual(spec(":where(.th .ask) .sr"), [0, 1, 0]);
  assert.ok(hidden(decls("position:absolute;width:1px;height:1px;overflow:hidden;clip:rect(0 0 0 0)")));
  assert.ok(!hidden(decls("position:absolute;width:1px;height:1px;overflow:hidden")), "never clipped: not hidden");
});

// Rules of that shape that are not a screen-reader utility: a part's own word, mark or heading put away at a width or a
// state (a toolbar's words beside their icons, a tab's label, a table's head, a header's title). Each stands at the
// start of a toolbar, tab, row or heading, never at the end of a line cut to one line, so it is left where it is.
// A rule of that shape not anchored and not named here fails: a new utility cannot slip in unanchored.
const EXEMPT = new Map([
  ["deliverables/adapters/adapters.css :: .dla-page-tools>.vsg.vsg-w .vtw", "a page-tools toggle's word beside its icon"],
  ["deliverables/adapters/adapters.css :: html[data-u-at=\"phone\"] .dla-page-tools>.vsg.vsg-w .vtw", "the same, in the phone's frame"],
  ["deliverables/adapters/adapters.css :: .dlv[data-placement=mobile][data-short-wide=true] .dla-page-tools>.vsg.vsg-w .vtw", "the same, in the one bar of a phone on its side"],
  ["deliverables/adapters/adapters.css :: .dlv:has(>.dlv-bar .dla-page-tools) .dlv-save:not(.is-error,.is-conflict,.is-uploading)", "a save state at rest, where a page's tools share the one bar of an iPad on its side"],
  ["deliverables/deliverables.css :: .dlv-bar .dlv-head-word", "the deliverable bar's word, icons only at a width"],
  ["deliverables/deliverables.css :: .dlv[data-placement=mobile][data-short-wide=true]>.dlv-bar :is(.dlv-head-word,.dlv-save:not(.is-error,.is-conflict,.is-uploading))", "the same word, and a save state at rest, in the bar of a phone on its side"],
  ['deliverables/deliverables.css :: .dlv[data-placement=mobile][data-short-wide=true]:not([data-adapter="builtin.pdf"],[data-adapter="builtin.data"]):has(.dlv-save-notice):not(:has(.dla-md:not([data-editing])))>.dlv-bar .dlv-save:is(.is-error,.is-conflict):not(.is-uploading)', "Save failed and Conflict there, while the line under the bar says so"],
  ["deliverables/deliverables.css :: .dlv-bar:has(.dlv-sig-btn):has(.dlv-proposal-pill,.dlv-head-btn) .dlv-head-word", "the same word, on a signed file's bar (NI-W6)"],
  ["deliverables/deliverables.css :: .dlv-bar:has(.dlv-sig-btn):has(.dlv-proposal-pill,.dlv-head-btn) .dlv-save:not(.is-error,.is-conflict,.is-uploading)", "the save state's word at rest, on a signed file's bar (NI-W6)"],
  ["deliverables/deliverables.css :: .dlv:not([data-placement=mobile])>.dlv-bar:not(:has(.dlv-sig-btn)):has(.dlv-head-btn) .dlv-save:not(.is-error,.is-conflict,.is-uploading)", "the save state's word at rest, on an older revision's bar with no signature"],
  ["deliverables/deliverables.css :: .dlv:not([data-placement=mobile])>.dlv-bar:not(:has(.dlv-sig-btn)):has(.dlv-save:is(.is-error,.is-conflict,.is-uploading)) .dlv-head-word", "the way back to the head's word, on the same bar beside a word that needs the member"],
  ["deliverables/deliverables.css :: .dlv:not([data-placement=mobile])>.dlv-bar:not(:has(.dlv-sig-btn)) .dlv-head-word", "and on that bar at its narrowest"],
  ['deliverables/deliverables.css :: .dlv-bar[data-steps="2"]:not(:has(.dlv-sig-btn)) .dlv-save:not(.is-error,.is-conflict,.is-uploading)', "the save state's word at rest, in the two lines of a narrow bar with steps"],
  ['deliverables/deliverables.css :: .dlv[data-placement=mobile]>.dlv-bar[data-steps="2"]:not(:has(.dlv-sig-btn)):has(.dlv-nav-tools>.pdfe-toggle):has(.dlv-nav-tools .dlv-tool-group)>.dlv-bar-slot[data-slot=left]>.dlv-title', "a PDF's name on the smallest phone, while its Edit, Undo and Redo are all in the bar"],
  ["deliverables/deliverables.css :: .dlv-prov-word:not(.dlv-prov-conflict,.is-busy,.is-conflict)", "the provider chip's word while at rest"],
  ['asks/ask-stage.css :: html[data-u-at="phone"] .bd article.ask .anote-o>.anote-ow', "a phone's Add a comment, its words beside its icon, in the button's own box"],
  ["deliverables/deliverables.css :: .dlv-save:not(.is-error):not(.is-conflict):not(.is-uploading),.dlv:not([data-placement=mobile])>.dlv-bar .dlv-save.is-uploading:not(.is-error,.is-conflict)", "the save state's word while it saves itself (#48240): said, never shown, but Save failed, Conflict and an upload on a phone"],
  ['deliverables/deliverables.css :: .dlv:has(.dlv-save-notice):not([data-placement=mobile][data-adapter="builtin.data"]):not(:has(.dla-md:not([data-editing])))>.dlv-bar .dlv-save:is(.is-error,.is-conflict):not(.is-uploading)', "Save failed and Conflict on a narrow surface, while the line under the bar says so"],
  ["deliverables/pdf/pdf-editor.css :: .dlv-bottom .pdfe-bar :is(.pdfe-tool,.pdfe-seg) .pdfe-tool-word", "the PDF editor's tool words (Review 1: left as they are)"],
  ["deliverables/pdf/pdf-editor.css :: .pdfe-groups .pdfe-tool-word,.pdfe-vh", "the PDF editor's tool words and `.pdfe-vh` (Review 1: left as they are)"],
  ["deliverables/pdf/pdf-editor.css :: .pdfe-pick-bar .pdfe-tool-word", "the PDF editor's tool words (Review 1: left as they are)"],
  ["deliverables/pdf/pdf-editor.css :: .pdfe-tool .pdfe-tool-word,.pdfe-seg .pdfe-tool-word", "the PDF editor's tool words (Review 1: left as they are)"],
  ["design/accounts.css :: .acx .acx-try:empty", "an empty retry slot"],
  ["design/assistant.css :: .asx.aphn.adet .adp>.adh h2", "the phone Assistant's detail heading"],
  ["design/assistant.css :: .asx.astk.adet .adp .adh.lnh h2", "the stacked Assistant's page heading, its bar naming it"],
  ["design/assistant.css :: .asx.aphn .atabs .atl-l", "the phone Assistant's tab labels"],
  ["design/board.css :: .phn .s10m .bnc span", "the phone board's count words"],
  ["design/canvas.css :: .vsg .vtw", "a segmented toggle's word beside its icon"],
  ["design/chat.css :: .s10k .rn[data-cont]>.by", "a continued message's sender, at its row's start"],
  ['design/composer-next.css :: .bd .app.r27>.th[data-pw~="le389.98"]:not([data-pw~="le359.98"])>.cmp>form.comp>.comp-bar:has(>.comp-r>.u-mp-chip)>.sendc>.snd-st>.snd-l', "a narrow pane's Steer beside a model's chip, its word given way to its arrow"],
  ["design/composer-superpowers.css :: .phn .pm-a>.pm-rm>span", "the phone paste editor's Remove, its word beside its icon"],
  ["design/mobile-bar-line.css :: .bd .app.r27.phn>.main.s10h>.pgh:not(.wrh)>.pgh-end[data-all]>.sy-st", "the narrowest phone's sync word on Home's Queue, before All projects, never at its bar's end"],
  ["design/places.css :: .plc .ppw", "Places' table words at a width"],
  ["design/places.css :: .plc .ptb:is(.nds,.dev) thead", "Places' table head at a width"],
  ["design/places.css :: .plc .ptb.sbx thead", "Places' table head at a width"],
  ["design/settings-next.css :: html[data-u-at=\"desk\"] .plc2 .pls-nodes .nds .ndf-k", "the machines' column names on each row, said once over them at a width"],
  ["design/settings2.css :: html[data-u-at=\"phone\"] .us-page .ppg .ppw", "a settings table's words on the phone"],
  ["design/settings2.css :: .us-page .ppg .ppw", "a settings table's words at a width"],
  ["design/settle-touch.css :: .bd .app .col li.trw:not([data-sw])>.ra.ra.ra.ra,.bd .app li.swr:not([data-sw])>.ra.ra.ra", "a row's actions kept for its swipe and a screen reader"],
  ["design/thread-tools.css :: .th .hdt>.hdt-c", "the thread header's title words"],
  ["onboarding/flow/flow.css :: .ofl .acx-one>.acx-said:empty", "an empty status line, kept for what it says next"],
  ['thread/actionUi/action-ui.css :: .th:not([data-pw~="ge600"]) .na-table thead', "a native action's table head on a narrow pane, its column names kept for a screen reader"],
  ['views/customize.css :: html[data-u-at="phone"] .vw-screen .u-bar:has(.sy-st:not([hidden]) ~ .vwc-btn) .u-cr-it[data-root] .u-cr-l', "a phone's View bar beside its sync state and Customize, the project's word given way to its mark"],
  ["runs/runs2.css :: .rt-col-runs > h2", "a routine's Runs heading, at its column's start, where the Runs / Setup choice over it says the word"],
]);

test("every screen-reader utility, found by its shape, is held at its placing box's start edge", () => {
  const anchored = [];
  const exempt = new Set();
  let generated = 0;
  for (const file of sheets(SRC)) {
    const raw = readFileSync(file, "utf8");
    const gen = GENERATED.test(raw);
    for (const [sel, body] of rules(strip(raw))) {
      const d = decls(body);
      if (!hidden(d)) continue;
      if (gen) {
        generated++;
        continue;
      }
      const key = `${relative(SRC, file)} :: ${sel.replace(/\s+/g, " ")}`;
      if (!d.includes("inset-inline-start:0")) {
        assert.ok(EXEMPT.has(key), `${key}: a screen-reader utility held at its start edge (inset-inline-start:0), or named in EXEMPT with why`);
        exempt.add(key);
        continue;
      }
      anchored.push(key);
      // Its block position stays the words' own: a screen reader's focus, and a scroll into view, follow it.
      for (const p of ["top", "bottom", "inset", "inset-block", "inset-block-start", "inset-block-end"]) {
        assert.ok(!d.some((x) => x.startsWith(`${p}:`)), `${key}: its block position is left where its words are (${p})`);
      }
    }
  }
  // Every exemption still names a rule (none stale), and the utilities the app has are all found anchored.
  assert.deepEqual([...EXEMPT.keys()].filter((k) => !exempt.has(k)), [], "every EXEMPT entry still names a rule");
  for (const u of [".u-sr", ".rlc-sr", ".wdc-sr", ".dla-vh", ".dlv-vh", ".limg-sr", ".onb .onb-vh"]) {
    assert.ok(anchored.some((k) => k.endsWith(` :: ${u}`)), `${u} anchored: ${JSON.stringify(anchored)}`);
  }
  assert.equal(anchored.filter((k) => k.endsWith(" :: .u-sr")).length, 2, "both `.u-sr` (unified.css, the sidebar pages' kit)");
  assert.ok(generated >= 6, `the boards' own (pulled) rules are read and left to the hand-owned anchor: ${generated}`);
  // The selection menu leaves out words in UNSEEN alone (thread/shownRect.ts): every anchored utility, held at its box's
  // start edge and so skewing a range's own box, is named there, a new one too.
  const unseen = new Set(splitList(unseenList()).map((x) => x.trim()));
  assert.ok(unseen.has(".sr"), "the boards' `.sr` (anchored by `.bd .sr`)");
  for (const key of anchored) {
    for (const one of splitList(key.slice(key.indexOf(" :: ") + 4))) {
      const classes = subject(one).match(/\.[\w-]+/g) ?? [];
      assert.ok(classes.some((c) => unseen.has(c)), `${key}: its class in shownRect.ts's UNSEEN (${[...unseen].join(", ")})`);
    }
  }
});

/** shownRect.ts's UNSEEN, the screen-reader utilities a selection's shown box leaves out, as written there. */
function unseenList() {
  const m = /export const UNSEEN = "([^"]+)";/.exec(readFileSync(resolve(SRC, "thread/shownRect.ts"), "utf8"));
  assert.ok(m, "thread/shownRect.ts exports UNSEEN as one string");
  return m[1];
}

test("the boards' own `.sr` is held by one hand-owned rule a board pull never writes over", () => {
  // Never in a pulled sheet: tools/boards.py rewrites them whole (sidebar-resize-smooth.test.mjs's rule).
  // In app.css: unified.css reaches the kit's own classes alone (unified-tokens.test.mjs, Base 1).
  const anchor = declsOf(read("design/app.css"), ".bd .sr");
  assert.deepEqual(declsOf(read("design/unified.css"), ".bd .sr"), [], "never in the kit's sheet");
  assert.deepEqual(anchor, ["inset-inline-start:0"], "`.bd .sr` says the start edge and nothing else");
  // It outweighs every board's `.sr` (each (0,1,0), `:where()` weighing nothing, inside its `@scope (.bd)`): a later
  // origin's heavier selector wins over scope proximity, and app.css stands after the boards (main.tsx, chunks.ts).
  const boards = ["design/board9a.css", "design/board9c.css", "design/ask.css", "design/screens.css"];
  let found = 0;
  for (const p of boards) {
    const raw = readFileSync(resolve(SRC, p), "utf8");
    assert.ok(GENERATED.test(raw), `${p} is pulled whole`);
    for (const [sel, body] of rules(strip(raw))) {
      if (!splitList(sel).some((x) => subject(x) === ".sr") || !hidden(decls(body))) continue;
      found++;
      // Whatever a board pull brings (another screen's root, a `.sr` of its own already anchored), `.bd .sr` still wins.
      for (const one of splitList(sel)) assert.ok(cmp(spec(".bd .sr"), spec(one)) > 0, `${p}: .bd .sr outweighs ${one}`);
    }
  }
  assert.ok(found >= 1, `the boards' \`.sr\` rules are found and read: ${found}`);
  const order = appSheets();
  const at = (p) => order.indexOf(`design/${p}`);
  for (const p of ["board9a.css", "board9c.css", "ask.css", "screens.css"]) assert.ok(at(p) >= 0 && at(p) < at("app.css"), `app.css stands after ${p}`);
});

test("the Inbox's cut lines hold what they hide, and its pane scrolls down only", () => {
  const focus = read("design/asks-focus.css");
  const mobile = read("asks/mobile-inbox.css");
  // The desktop's and the tablet's rows: a notice's title (`, new`) and an ask's who-asked line
  // (anything it hides), as an ask's title (`.l1`) already did.
  assert.ok(declsOf(focus, ".bd .akr>.ar>.l1").includes("position:relative"), "an ask's title, as it was");
  assert.ok(declsOf(focus, ".bd .akno-w>.akno-t").includes("position:relative"), "a notice's title");
  assert.ok(declsOf(focus, ".bd .akr>.ar>.l2").includes("position:relative"), "an ask's who-asked line");
  // Both still cut what they cannot show.
  assert.ok(declsOf(focus, ".bd .akno-w>.akno-t").includes("overflow:hidden"));
  assert.ok(declsOf(focus, ".bd .akr>.ar>.l2").includes("overflow:hidden"));
  // The phone's rows: line 1 (anything it hides) and the title (`, new`), swiped to one line or not.
  assert.ok(declsOf(mobile, ".bd .mbi .mbi-m").includes("position:relative"), "the phone's line 1");
  assert.ok(declsOf(mobile, ".bd .mbi .mbi-face > .mbi-t").includes("position:relative"), "the phone's title");
  // The row's face stays unplaced: its ::after is the whole row's target, placed by the row (`li`), never by the face.
  assert.ok(declsOf(mobile, ".bd .mbi .mbi-r > .mbi-face").includes("position:static"), "the face's ::after still spans the row");
  // The pane: down, never sideways, on the desktop, the tablet and the phone alike (its own `.main.akn`), and only
  // the Inbox's list (an open ask and Notice Focus are `.akv`, never `.akn`).
  assert.ok(declsOf(focus, ".bd .app.r27>.main.akn").includes("overflow-x:hidden"), "the Inbox's pane never scrolls sideways");
  assert.ok(!declsOf(focus, ".bd .app.r27>.main.akn").some((d) => d.startsWith("overflow-y:") || d.startsWith("overflow:")), "its down scroll is app.css's, untouched");
  assert.ok(read("design/app.css").includes(".app.r27>.main{overflow-y:auto;"), "app.css's pane scrolls down");
  const tsx = (p) => readFileSync(resolve(SRC, p), "utf8");
  assert.match(tsx("asks/NeedsYou.tsx"), /<div class="main akn"[^>]*>/);
  assert.match(tsx("asks/MobileInbox.tsx"), /<div class="main akn mbi">/);
  // `akn-focus` (Notice Focus) is a class of its own, not `akn`.
  for (const p of ["asks/AskView.tsx", "asks/NoticeView.tsx"]) assert.ok(![...tsx(p).matchAll(/class="(main\b[^"]*)"/g)].some((m) => m[1].split(/\s+/).includes("akn")), `${p} is not the Inbox's list`);
});
