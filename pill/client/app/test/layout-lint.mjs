#!/usr/bin/env node
// Automated spacing & alignment linter for the pill.dev client app.
//
// Usage:
//   CHROME=/path/to/chrome node client/app/test/layout-lint.mjs
//   CHROME=/path/to/chrome node client/app/test/layout-lint.mjs --build          (builds dist first when it is stale)
//   CHROME=/path/to/chrome node client/app/test/layout-lint.mjs --url http://127.0.0.1:8790/
//   CHROME=/path/to/chrome node client/app/test/layout-lint.mjs --shots /tmp/pill-lint-shots
//     (a capsule ring comes out empty in every shot, STILL_CAPSULES: never visual evidence for capsules)
//   ... --modes ink,paper (default both)   --allow-stale (lint an old dist anyway, said loudly)
//   ... --write-tablet-baseline (prune layout-lint.tablet-targets.json to what this run still finds; see TABLET_DEBT)
//   ... --write-tablet-baseline --allow-tablet-baseline-growth (add this run's new tablet finger targets too, each said)
//
// Each mode (Ink, Paper) walks desktop (1440), tablet (1024), split view / iPad mini (640), phone (390) and iPad
// portrait (834), the system Settings parts at each width and a project's settings. Besides spacing and alignment it
// holds the floors the owner's rules set: no horizontal overflow in the document or any inner scroller, finger targets
// of 44px (38px for a segmented control's parts), text contrast 4.5:1 (3:1 for large text) and icons 3:1, no orange
// outside the brand's lockup, and no status dots, positioned ones included (one exception the owner approved: the phone
// dock's More carries a dot while Health is not well, `.u-dock-b[data-tab=more] > .u-dock-dot`). Which pointer each width is measured with
// is POINTER_POLICY's, never guessed from the width: 390 and 834 with a finger, 1440 with a mouse, 640 and 1024 with
// each in turn (see there). Every finger pass holds the 44px floor on every target a finger is shown, a row's Copy ID
// that a mouse reveals on hover among them. What the app hides from a finger by design stays hidden and unmeasured (a
// row's actions, kept for its swipe and a screen reader; a word's time). A tablet finger pass (640, 834, 1024) holds
// every rule as hard as a phone's but the target floor, which it holds against a committed baseline (TABLET_DEBT).

import { execFileSync, spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, readdirSync, realpathSync, rmSync, statSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { DSF_FLAGS, HOVER_FLAGS, PHONE_MAX, WAKE_ROOM, asSent, cdpError, evalInSession, openApp, pageScripts } from "./browser.mjs";
import { FOUR, LAYER } from "./resets.mjs";
import { LAYER as ACCOUNT_LAYER, signedOpenCode } from "./account-layer.mjs";
import { cmd as hubCmd, hubRead, rows as hubRows, seedTextDeliverable, shipped } from "./deliverables-seed.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";
import { HEALTH_WELL, homeServerUp } from "./home-server-up.mjs";
import { liveNode, missing as noLiveNode, withHubEnv } from "./integrations-live-node.mjs";
import { keptAway, liveSandbox, withSandboxHub } from "./live-sandbox.mjs";
import { reload as onMac, setRow as setMacRow, standIn as standInMac } from "./mac-layer.mjs";
import { CLAUDE, CODEX, NODE as FOUND_ON, OPENCODE, folder, machine, reload as withSessions, sessionsIn } from "./memory-layer.mjs";
import { TEAM } from "./np-team.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");

// Run as a program (`node test/layout-lint.mjs`), or imported for its pure parts (layout-lint-uux.test.mjs reads the
// UUX ratchet's helpers and the page expressions): imported, it reads no flags, checks no dist, writes nothing and
// starts no Chrome.
const isMain = (() => {
  try {
    return !!process.argv[1] && pathToFileURL(realpathSync(process.argv[1])).href === pathToFileURL(realpathSync(fileURLToPath(import.meta.url))).href;
  } catch {
    return false;
  }
})();

const args = isMain ? process.argv.slice(2) : [];
const argVal = (flag) => {
  const i = args.indexOf(flag);
  return i >= 0 ? args[i + 1] : null;
};
const externalUrl = argVal("--url");
// Where shots are written (--shots); a test points it at a folder of its own (lintShotsTo).
let shotsDir = argVal("--shots");
if (isMain && shotsDir) mkdirSync(shotsDir, { recursive: true });
const modes = (argVal("--modes") || "ink,paper").split(",").map((m) => m.trim()).filter(Boolean);
// The layout and the pointer are two things. PHONE_MAX (browser.mjs, the app's `(max-width: 600px)`) says only which
// layout a width draws: the phone's stack (a settings nav that a part replaces, Places' drawers as screens of their
// own, the `.phn` Connection row) or the wider columns. Which pointer measures it, and so whether the finger's target
// floor holds, is POINTER_POLICY's alone: the app sizes its targets on `(pointer: coarse)` and shows or hides its
// hover controls on `(any-hover: none)` at any width, so a tablet's finger is held to the same floor as a phone's.
// The finger's floor: every target 44px each way, a segmented control's part 38px (WCAG 2.5.5, the owner's rule). The
// page's own measure (FLOORS_EXPR) writes them out; FLOORS_SAME_AS holds it to these.
const TARGET_MIN = 44;
const SEG_TARGET_MIN = 38;
// Every width the lint visits and the pointer(s) it is measured with there, first the one setViewport takes when
// none is named. A width not listed here, or a pointer its entry does not name, fails the run (setViewport): no
// width-only guess can measure a tablet with the wrong rules quietly.
//   390  finger         a phone.
//   640  mouse, finger  paired: a desktop window narrowed to a split view's width, and an iPad in split view / an
//                       iPad mini in portrait, the same layout under each pointer. The mouse pass walks every view
//                       there; the finger pass walks Home, the system and project settings and the Assistant again.
//   834  finger         an iPad in portrait: only ever a finger in practice (a pointer device on an iPad is the
//                       exception), so no mouse pass; a narrow desktop window either side of it is 760's and 1024's.
//   1024 mouse, finger  paired: a small laptop, and an iPad in landscape. The finger pass walks the same views as the
//                       mouse pass (the system settings, Usage, Queue) plus Home and Needs you.
//   1194 finger         an 11-inch iPad in landscape: the agent board wide (its board 863, the tree beside the stream,
//                       Inspect's inspector a drawer), every target a finger's, no debt (boardViews).
//   1440 mouse          a desktop.
//   601, 700, 760 mouse the band between the phone's stack and the desktop's columns, a desktop window narrowed.
// A finger pass is touch emulation with a `mobile` page (overlay scrollbars, as a touch device draws them), read back
// as `(any-hover: none) (pointer: coarse)`; a mouse pass is openApp's `hover`, touch off, `(any-hover: hover)
// (pointer: fine)`. A finger pass wider than a phone is labelled `<w>x<h> finger` in findings and shots.
const POINTER_POLICY = [
  { widths: [390], pointers: ["finger"] },
  { widths: [640], pointers: ["mouse", "finger"] },
  { widths: [834], pointers: ["finger"] },
  { widths: [1024], pointers: ["mouse", "finger"] },
  { widths: [1194], pointers: ["finger"] },
  { widths: [1440], pointers: ["mouse"] },
  { widths: [601, 700, 760], pointers: ["mouse"] },
];
const pointersAt = (width) => POINTER_POLICY.find((p) => p.widths.includes(width))?.pointers ?? [];
// The pointer the page is measured with now (setViewport keeps it): a finger pass holds the target floor.
let POINTER = "mouse";
// Whether the tab measured now has had touch emulation turned on (setViewport): a fresh tab has not.
let TOUCHED = false;

// The tablet target floor's known debt. The app sizes its primitives (a sidebar row, an icon button, a button, a chip,
// a select, a switch) to the finger's 44px only in the phone's layout (`.phn`, `(max-width: 600px)`); at a tablet's
// width a finger meets them at their desktop size. Raising them there changes the Desktop Compact frame's density on
// every touch tablet, a design decision for the Unified Desktop & Mobile Web UX Redesign (UX Consolidation Routing),
// not a lint fix. Until it lands, a tablet finger pass (wider than PHONE_MAX) holds every other rule as hard as a
// phone's, and its touch-target findings against this baseline, by width, view and control (the target's tag and
// first two classes): one the baseline names is debt, counted and printed on every run, never silent; any other (a
// new control, or a view that had none) fails the run. An entry no run finds any more is printed as cleared, to be
// removed. The ratchet only turns one way: --write-tablet-baseline keeps only the entries this run still finds (the
// baseline it read, less what cleared), and a new target still fails the run. Adding debt (or seeding a missing file)
// takes --allow-tablet-baseline-growth as well, and every entry it adds is printed. Either writes only from a whole run:
// Ink and Paper both, a project walked, the lint's own fresh dist (no --url, no --allow-stale), and nothing else held.
const TABLET_DEBT = join(APP, "test", "layout-lint.tablet-targets.json");
const writeTabletDebt = args.includes("--write-tablet-baseline");
const growTabletDebt = args.includes("--allow-tablet-baseline-growth");
if (isMain && growTabletDebt && !writeTabletDebt) {
  console.error("layout-lint: --allow-tablet-baseline-growth only goes with --write-tablet-baseline");
  process.exit(2);
}
if (isMain && writeTabletDebt) {
  const partial = [!(modes.includes("ink") && modes.includes("paper")) && `--modes ${modes.join(",")} (needs ink and paper)`, externalUrl && "--url (another hub's app and data)", args.includes("--allow-stale") && "--allow-stale"].filter(Boolean);
  if (partial.length) {
    console.error(`layout-lint: refusing --write-tablet-baseline on a partial run: ${partial.join("; ")}`);
    process.exit(2);
  }
}
// The modes whose walk opened a project (its settings, Roles, wiki and routine are views the baseline names).
const projectWalked = new Set();
// The baseline as committed, its shape checked before anything runs: width (a tablet finger width) -> view -> the
// controls' keys, each a word. A hand edit that breaks it fails at once, never turns `.includes` into a substring
// match (a string where a list belongs) or quietly holds nothing. Null when there is no file.
function readTabletDebt() {
  if (!existsSync(TABLET_DEBT)) return null;
  const where = TABLET_DEBT.split("/").pop();
  let raw;
  try {
    raw = JSON.parse(readFileSync(TABLET_DEBT, "utf8"));
  } catch (err) {
    throw new Error(`${where} is not JSON: ${err.message}`);
  }
  const plain = (o) => o !== null && typeof o === "object" && Object.getPrototypeOf(o) === Object.prototype;
  if (!plain(raw)) throw new Error(`${where}: the top level must be an object of widths`);
  for (const [w, views] of Object.entries(raw)) {
    if (!/^\d+$/.test(w) || Number(w) <= PHONE_MAX || !pointersAt(Number(w)).includes("finger")) throw new Error(`${where}: "${w}" is not a tablet width measured with a finger (POINTER_POLICY)`);
    if (!plain(views)) throw new Error(`${where}: ${w} must be an object of views`);
    for (const [v, controls] of Object.entries(views)) {
      if (!Array.isArray(controls) || !controls.length || !controls.every((c) => typeof c === "string" && c.trim() === c && c !== "")) throw new Error(`${where}: ${w} "${v}" must be a list of control keys (non-empty strings)`);
      if (new Set(controls).size !== controls.length) throw new Error(`${where}: ${w} "${v}" names a control twice`);
    }
  }
  return raw;
}
let BASE_DEBT = null;
if (isMain) {
  try {
    BASE_DEBT = readTabletDebt();
  } catch (err) {
    console.error(`layout-lint: ${err.message}`);
    process.exit(2);
  }
}
if (isMain && writeTabletDebt && !BASE_DEBT && !growTabletDebt) {
  console.error(`layout-lint: there is no ${TABLET_DEBT.split("/").pop()} to prune: seeding one adds debt, so it takes --allow-tablet-baseline-growth too`);
  process.exit(2);
}
// ------------------------------------------------------------------ the UUX ratchet (UI Quality Gate L1)
// Seven structural and craft rules for the Unified UX (UUX_RULES; measured in the page by UUX_EXPR and GLOSSARY_FLOOR):
// legacy containers and tables, edge clearance, horizontal strips that overflow downwards, sibling spacing rhythm, the
// locked glossary, cross-surface duplication, and a tooltip on every icon. They are held against a committed baseline of what origin/main
// already shows (UUX_DEBT), by rule, width, view and a key that names the element, never a pixel count, so the same
// fault keys the same on every run. One the baseline names is debt, counted and printed on every run, never silent; any
// other fails the run. An entry no run finds any more is printed as cleared. As TABLET_DEBT's ratchet, it only turns one
// way: --write-uux-baseline keeps only the entries this run still finds; adding any (or seeding a missing file) takes
// --allow-uux-baseline-growth as well, and every entry it adds is printed. Either writes only from a whole run: Ink and
// Paper both, a project walked in each, the lint's own fresh dist (no --url, no --allow-stale), and no other finding held.
// AUDIT_EXPR and FLOORS_EXPR stay free of these rules: eight suites read them out of this file and hold them at [] with
// no baseline (layout-lint-uux.test.mjs names them).
export const UUX_RULES = Object.freeze(["uux-legacy-container", "uux-edge-clearance", "uux-strip-vertical-overflow", "uux-spacing-rhythm", "uux-glossary", "uux-cross-surface-dedup", "uux-icon-tip"]);
// Every width the lint measures (POINTER_POLICY): the only widths a baseline entry can name.
export const UUX_WIDTHS = Object.freeze(POINTER_POLICY.flatMap((p) => p.widths).sort((a, b) => a - b));
// The committed baseline; LAYOUT_LINT_UUX_DEBT names another file (layout-lint-uux.test.mjs reads a malformed one).
const UUX_DEBT = process.env.LAYOUT_LINT_UUX_DEBT ? resolve(process.env.LAYOUT_LINT_UUX_DEBT) : join(APP, "test", "layout-lint.uux-debt.json");
const writeUuxDebt = args.includes("--write-uux-baseline");
const growUuxDebt = args.includes("--allow-uux-baseline-growth");

/**
 * A UUX baseline's text, its shape checked: rule (UUX_RULES) -> width (UUX_WIDTHS) -> view -> its keys, each a word,
 * none twice, in sorted order. Anything else throws, saying where, so a hand edit that breaks it fails before any run.
 */
export function parseUuxDebt(text, where = "layout-lint.uux-debt.json") {
  let raw;
  try {
    raw = JSON.parse(text);
  } catch (err) {
    throw new Error(`${where} is not JSON: ${err.message}`);
  }
  const plain = (o) => o !== null && typeof o === "object" && Object.getPrototypeOf(o) === Object.prototype;
  if (!plain(raw)) throw new Error(`${where}: the top level must be an object of rules`);
  for (const [rule, widths] of Object.entries(raw)) {
    if (!UUX_RULES.includes(rule)) throw new Error(`${where}: "${rule}" is not a UUX rule (${UUX_RULES.join(", ")})`);
    if (!plain(widths)) throw new Error(`${where}: ${rule} must be an object of widths`);
    for (const [w, views] of Object.entries(widths)) {
      if (!/^\d+$/.test(w) || !UUX_WIDTHS.includes(Number(w))) throw new Error(`${where}: ${rule} "${w}" is not a width the lint measures (${UUX_WIDTHS.join(", ")})`);
      if (!plain(views)) throw new Error(`${where}: ${rule} ${w} must be an object of views`);
      for (const [v, keys] of Object.entries(views)) {
        if (!v.trim() || v.trim() !== v) throw new Error(`${where}: ${rule} ${w} has a view with no name or with spaces at its ends`);
        if (!Array.isArray(keys) || !keys.length) throw new Error(`${where}: ${rule} ${w} "${v}" must be a non-empty list of keys`);
        if (!keys.every((k) => typeof k === "string" && k !== "" && k.trim() === k)) throw new Error(`${where}: ${rule} ${w} "${v}" must hold keys that are non-empty strings`);
        if (new Set(keys).size !== keys.length) throw new Error(`${where}: ${rule} ${w} "${v}" names a key twice`);
        if (keys.some((k, i) => i > 0 && keys[i - 1] > k)) throw new Error(`${where}: ${rule} ${w} "${v}" must list its keys in sorted order`);
      }
    }
  }
  return raw;
}

/** The committed UUX baseline, its shape checked (parseUuxDebt); null when there is no file. */
export function readUuxDebt(path = UUX_DEBT) {
  if (!existsSync(path)) return null;
  return parseUuxDebt(readFileSync(path, "utf8"), basename(path));
}

/**
 * A finding as the UUX baseline keys it ({ rule, width, view, key }), or null for any other finding, and for one whose
 * width the lint does not measure or whose view has no name (it could never be written into a baseline that reads back).
 */
export function uuxFinding(f) {
  if (!f || !UUX_RULES.includes(f.rule) || typeof f.key !== "string" || !f.key || !f.uux) return null;
  if (!UUX_WIDTHS.includes(Number(f.uux.width)) || typeof f.uux.view !== "string" || !f.uux.view.trim()) return null;
  return { rule: f.rule, width: String(Number(f.uux.width)), view: f.uux.view, key: f.key };
}
const uuxId = (e) => JSON.stringify([e.rule, e.width, e.view, e.key]);
const uuxEntries = (debt) => {
  const out = [];
  for (const rule of Object.keys(debt ?? {})) for (const w of Object.keys(debt[rule])) for (const v of Object.keys(debt[rule][w])) for (const key of debt[rule][w][v]) out.push({ rule, width: w, view: v, key });
  return out;
};
const uuxWords = (e) => `${e.rule} ${e.width} ${e.view}: ${e.key}`;

/**
 * The findings that still fail the run once the UUX baseline's known debt is taken out. `held`: every finding but the
 * UUX ones the baseline names (with `grow`, every UUX finding is taken out, and the new ones are `added`). `seen`: how
 * many findings each baseline entry took (by uuxId); `cleared`: the baseline's entries this run never found. Pure.
 */
export function applyUuxDebt(findings, base, { grow = false } = {}) {
  const debt = base ?? {};
  const known = (e) => !!debt[e.rule]?.[e.width]?.[e.view]?.includes(e.key);
  const seen = new Map();
  const added = new Map();
  const held = [];
  for (const f of findings) {
    const e = uuxFinding(f);
    if (!e || !(known(e) || grow)) {
      held.push(f);
      continue;
    }
    const id = uuxId(e);
    seen.set(id, (seen.get(id) ?? 0) + 1);
    if (!known(e)) added.set(id, e);
  }
  const cleared = uuxEntries(debt).filter((e) => !seen.has(uuxId(e)));
  return { held, seen, added: [...added.values()].sort((a, b) => (uuxId(a) < uuxId(b) ? -1 : 1)), cleared };
}

/**
 * What --write-uux-baseline writes, from applyUuxDebt's result: the entries this run found, as a file's text (rules in
 * UUX_RULES' order, widths rising, views and keys sorted), and what it prunes and adds. Refused (`refusal`) when the run
 * was not whole: a mode that walked no project, a partial run's flags (`partial`), or any other finding still held
 * (`otherHeld`: a view that did not open leaves its entries unseen, and so pruned). Growth takes `grow`. Pure.
 */
export function planUuxWrite(base, result, { grow = false, missingModes = [], partial = [], otherHeld = 0 } = {}) {
  const why = [
    ...partial,
    missingModes.length && `no project was walked in ${missingModes.join(", ")}`,
    otherHeld && `${otherHeld} other finding(s) held (a partial walk prunes what it never saw)`,
    !base && !grow && "there is no baseline to prune: seeding one adds debt, so it takes --allow-uux-baseline-growth too",
  ].filter(Boolean);
  if (why.length) return { refusal: why.join("; ") };
  const out = {};
  for (const id of result.seen.keys()) {
    const [rule, w, v, key] = JSON.parse(id);
    (((out[rule] ??= {})[w] ??= {})[v] ??= []).push(key);
  }
  const ordered = {};
  for (const rule of UUX_RULES) {
    if (!out[rule]) continue;
    ordered[rule] = {};
    for (const w of Object.keys(out[rule]).sort((a, b) => a - b)) {
      ordered[rule][w] = {};
      for (const v of Object.keys(out[rule][w]).sort()) ordered[rule][w][v] = [...new Set(out[rule][w][v])].sort();
    }
  }
  const body = `${JSON.stringify(ordered, null, 2)}\n`;
  // What it writes must read back: a key the page made malformed refuses the write, never lands in the file.
  try {
    parseUuxDebt(body, "the baseline it would write");
  } catch (err) {
    return { refusal: `it would write an invalid baseline: ${err.message}` };
  }
  return { body, pruned: result.cleared, added: result.added };
}

/** The flags that walk one area alone, of a demo of its own (main). */
const ONE_AREA = ["--wave-b-only", "--terminal-only", "--permissions-only", "--setup-guide-only", "--past-sessions-only", "--mobile-ota-only", "--low-bandwidth-only", "--overview-only"];

/** The UUX debt said, per rule, every run: its entries and views by width, and how many findings they took. */
export function uuxSummary(debt, seen) {
  return UUX_RULES.map((rule) => {
    const widths = debt?.[rule] ?? {};
    let views = 0, entries = 0, found = 0;
    const by = [];
    for (const w of Object.keys(widths).sort((a, b) => a - b)) {
      const vs = Object.keys(widths[w]);
      const n = vs.reduce((s, v) => s + widths[w][v].length, 0);
      views += vs.length;
      entries += n;
      by.push(`${w} ${n}`);
    }
    for (const [id, n] of seen ?? []) if (JSON.parse(id)[0] === rule) found += n;
    return `layout-lint: uux debt ${rule}: ${entries} entries in ${views} views, ${found} findings this run${by.length ? `; by width (entries): ${by.join(", ")}` : ""}`;
  });
}

if (isMain && growUuxDebt && !writeUuxDebt) {
  console.error("layout-lint: --allow-uux-baseline-growth only goes with --write-uux-baseline");
  process.exit(2);
}
if (isMain && writeUuxDebt) {
  const partial = [!(modes.includes("ink") && modes.includes("paper")) && `--modes ${modes.join(",")} (needs ink and paper)`, externalUrl && "--url (another hub's app and data)", args.includes("--allow-stale") && "--allow-stale", ...ONE_AREA.filter((a) => args.includes(a)).map((a) => `${a} (one area alone)`)].filter(Boolean);
  if (partial.length) {
    console.error(`layout-lint: refusing --write-uux-baseline on a partial run: ${partial.join("; ")}`);
    process.exit(2);
  }
}
let BASE_UUX = null;
if (isMain && process.env.LAYOUT_LINT_UUX_DEBT) console.log(`layout-lint: using custom UUX baseline from LAYOUT_LINT_UUX_DEBT=${UUX_DEBT}`);
if (isMain) {
  try {
    BASE_UUX = readUuxDebt();
  } catch (err) {
    console.error(`layout-lint: ${err.message}`);
    process.exit(2);
  }
}
if (isMain && writeUuxDebt && !BASE_UUX && !growUuxDebt) {
  console.error(`layout-lint: there is no ${basename(UUX_DEBT)} to prune: seeding one adds debt, so it takes --allow-uux-baseline-growth too`);
  process.exit(2);
}

// A view's size as findings and shots name it: a finger pass wider than a phone says so (`834x1112 finger`), so a
// paired width's two passes never read as one.
const vpOf = (w, h) => `${w}x${h}${POINTER === "finger" && w > PHONE_MAX ? " finger" : ""}`;

// ------------------------------------------------------------------ a fresh dist
// The lint reads what dist serves. Linting a dist older than its sources passes on code that is no longer there
// (Review 2 found exactly that), so a stale or missing dist is built (--build) or refused.
const newest = (dir) => {
  let at = 0;
  if (!existsSync(dir)) return 0;
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    if (e.name === "node_modules" || e.name.startsWith(".")) continue;
    const p = join(dir, e.name);
    at = Math.max(at, e.isDirectory() ? newest(p) : statSync(p).mtimeMs);
  }
  return at;
};
function distState() {
  const index = join(APP, "dist", "index.html");
  if (!existsSync(index)) return { fresh: false, why: "client/app/dist has no index.html" };
  const built = statSync(index).mtimeMs;
  const inputs = [join(APP, "src"), join(APP, "public"), join(APP, "index.html"), join(APP, "vite.config.ts"), join(APP, "chunks.ts"), join(APP, "vite.config.mjs"), join(APP, "../sync/src")];
  const src = Math.max(...inputs.map((p) => (!existsSync(p) ? 0 : statSync(p).isDirectory() ? newest(p) : statSync(p).mtimeMs)));
  return src > built ? { fresh: false, why: `client/app/dist (built ${new Date(built).toISOString()}) is older than its sources (changed ${new Date(src).toISOString()})` } : { fresh: true };
}
if (isMain && !externalUrl) {
  let d = distState();
  if (!d.fresh && args.includes("--build")) {
    console.error(`layout-lint: ${d.why}; building`);
    const b = spawnSync("npm", ["run", "build"], { cwd: APP, stdio: "inherit" });
    if (b.status !== 0) {
      console.error("layout-lint: the build failed");
      process.exit(3);
    }
    d = distState();
  }
  if (!d.fresh) {
    console.error(`\nlayout-lint: STALE BUILD: ${d.why}.\n  Run \`npm run build\` (or pass --build) first; a stale dist lints code that is not there.\n`);
    if (!args.includes("--allow-stale")) process.exit(3);
    console.error("layout-lint: --allow-stale given: linting the old dist anyway; this result says nothing about the sources\n");
  }
}

// The most one page evaluation may take. The page's own waits are seconds (a loop of 50 x 100 ms, an animation's
// 3 s); one that awaits the hub (`send(...).answer`) answers in under a minute when the hub is well. Past this the run
// fails, naming the expression, never sits until an outer timeout kills it with nothing said.
const RUN_MOST = 300_000;
/**
 * `app` (openApp's or connectExternal's), its `run` and `until` bounded, and the run ended as soon as the demo's hub
 * stops. A page call that awaits a command's answer (`__pill.the().send(...).answer`) waits for ever once the hub is
 * gone: the page is still there, its line down, the command kept to send again. Seen as a 900 s hang after
 * spacingViews when the stand-in hub (built at opt-level 0) overflowed a worker's stack on `api_provider.test`. Now
 * the hub's last words are said and the run exits 2 within a second, and any other page call that never answers is
 * an error naming it after RUN_MOST. Changes `app` in place: the walks hold it and its other parts (`renew`, `shot`).
 * `untilMs`: the `until` default of the `app` it guards (openApp's 10 s, connectExternal's 15 s).
 */
function guarded(app, untilMs) {
  const { run, close } = app;
  let watch = null;
  if (typeof app.demoLog === "function") {
    watch = setInterval(() => {
      const log = app.demoLog();
      if (!/^the hub stopped/m.test(log)) return;
      clearInterval(watch);
      const tail = log.split("\n").filter((l) => /^\[hub\]|^the hub stopped|overflowed its stack|fatal runtime error|panicked/.test(l)).slice(-25).join("\n");
      console.error(`layout-lint: the demo's hub stopped mid-walk; nothing after this was audited. Its last words:\n${tail}`);
      const closing = Promise.race([close().catch(() => {}), new Promise((r) => setTimeout(r, 5_000))]);
      closing.then(() => process.exit(2));
    }, 500);
    watch.unref();
  }
  app.run = async (expression) => {
    let timer;
    // Stops the page call's own wait (a promise polled till it settles) once this one gives up, or once it is done.
    const stop = new AbortController();
    const late = new Promise((_, reject) => {
      timer = setTimeout(() => reject(new Error(`the page did not answer in ${RUN_MOST / 1000}s: ${String(expression).replace(/\s+/g, " ").slice(0, 300)}`)), RUN_MOST);
    });
    try {
      return await Promise.race([run(expression, { signal: stop.signal }), late]);
    } finally {
      clearTimeout(timer);
      stop.abort();
    }
  };
  // openApp's `until` calls its own `run`, never this one: the same wait, on the bounded `run`.
  app.until = async (expression, ms = untilMs) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await app.run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expression}`);
      await sleep(50);
    }
  };
  app.close = async () => {
    if (watch) clearInterval(watch);
    return close();
  };
  return app;
}

async function connectExternal(url, width = 1440, height = 900) {
  const chrome = process.env.CHROME;
  if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome or chrome-headless-shell");
  const profile = await mkdtemp(join(tmpdir(), "pill-lint-chrome-"));
  const browser = spawn(
    "nice",
    [
      "-n", "10", chrome,
      "--headless", "--remote-debugging-port=0",
      `--user-data-dir=${profile}`,
      "--no-first-run", `--window-size=${width},${height}`,
      // A mouse, as openApp's `hover` gives: the lint's own Chrome either way, so the same pointer (setViewport).
      ...HOVER_FLAGS,
      // A 2x screen as openApp's: said at launch, so a sandboxed frame is not zoomed (browser.mjs DSF).
      ...DSF_FLAGS,
      "--no-sandbox", "about:blank",
    ],
    { stdio: ["ignore", "ignore", "pipe"] }
  );
  const wsUrl = await new Promise((res, rej) => {
    let text = "";
    browser.stderr.on("data", (d) => {
      text += d;
      const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
      if (m) res(m[1]);
    });
    browser.on("exit", (c) => rej(new Error(`browser exited (${c})`)));
  });
  const ws = new WebSocket(wsUrl);
  await new Promise((r) => (ws.onopen = r));
  let n = 0;
  const waiting = new Map();
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    const w = waiting.get(m.id);
    if (!w) return;
    waiting.delete(m.id);
    m.error ? w.reject(cdpError(w.method, m.error, w.origin)) : w.resolve(m.result);
  };
  ws.onclose = () => {
    for (const w of waiting.values()) w.reject(cdpError(w.method, { message: "the browser's debugging socket closed" }, w.origin));
    waiting.clear();
  };
  const send = (method, params = {}, sessionId) =>
    new Promise((resolve, reject) => {
      if (ws.readyState !== WebSocket.OPEN) return reject(new Error(`${method}: the browser's debugging socket is closed`));
      const id = ++n;
      // Made here, before it goes: a reply's error is thrown with the caller's stack, not the socket handler's.
      waiting.set(id, { resolve, reject, method, origin: new Error() });
      ws.send(JSON.stringify({ id, method, params: asSent(method, params), ...(sessionId ? { sessionId } : {}) }));
    });
  let { targetId } = await send("Target.createTarget", { url: "about:blank" });
  let { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= PHONE_MAX }, sessionId);
  // The app's debug hooks (`window.__pill`) are only there for a test harness.
  await send("Page.enable", {}, sessionId);
  await send("Page.addScriptToEvaluateOnNewDocument", { source: "globalThis.__PILL_TEST__ = true;" }, sessionId);
  await send("Page.navigate", { url }, sessionId);
  // The page's own exception keeps its details (a script or a selector that threw, not a page that did not answer);
  // a promise is held by the page till it settles, never only by CDP (evalInSession).
  const run = (expression, opts) => evalInSession(send, sessionId, expression, { signal: opts?.signal });
  const until = async (expression, ms = 15_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`timeout waiting for: ${expression}`);
      await new Promise((r) => setTimeout(r, 60));
    }
  };
  const shot = async (path) => {
    const g = await send("Page.captureScreenshot", { format: "png" }, sessionId);
    writeFileSync(path, Buffer.from(g.data, "base64"));
  };
  await until("!!document.querySelector('.col')", 20_000);
  const scripts = pageScripts(send, () => sessionId);
  return {
    run,
    until,
    shot,
    send: scripts.send,
    /**
     * The page again, in a tab of its own at the same address (the profile, its pairing and the hub kept), the old tab
     * closed: for a Chrome that drops the launch flags' mouse once touch emulation is turned off (Chrome 151 headless),
     * a fresh tab starts with them again. What the page held in memory starts over; its storage stays, and so do the
     * scripts `send` added to it (pageScripts).
     */
    renew: async () => {
      const href = await run("location.href").catch(() => null);
      const was = targetId;
      ({ targetId } = await send("Target.createTarget", { url: "about:blank" }));
      ({ sessionId } = await send("Target.attachToTarget", { targetId, flatten: true }));
      await send("Page.enable", {}, sessionId);
      await send("Page.addScriptToEvaluateOnNewDocument", { source: "globalThis.__PILL_TEST__ = true;" }, sessionId);
      await scripts.again();
      await send("Page.navigate", { url: href || "about:blank" }, sessionId);
      await send("Target.closeTarget", { targetId: was }).catch(() => {});
      await until("!!document.querySelector('.col')", 30_000);
    },
    async close() {
      ws.close();
      browser.kill("SIGKILL");
      await new Promise((r) => setTimeout(r, 200));
      await rm(profile, { recursive: true, force: true });
    },
  };
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
/**
 * At rest before a read: what a scroll or a click set off has started and every finite animation has run out. Two frames
 * first, so a handler a scroll queued for its next frame (SyncChromeHost's measure, mounting the fixed offline bar that
 * fades in) and the frame that one queues (markOffFoot) have run and started what they draw, even on a loaded CI box;
 * then every running finite animation is waited out, one frame more, and again while another has started. A spinner
 * never ends, so an infinite one never counts; and never more than 3s in all, so frames that stall or an animation that
 * will not end cannot hold the lint. True once at rest, false at the 3s bound; null when the page did not answer or
 * the wait itself threw.
 */
// An animation that runs out in time: on the document's timeline, its end a number short of Infinity. A spinner never
// ends; a scroll-driven one (the phone rail's rail-fade, `animation-timeline: scroll(self inline)`, sidebar-ux.css) ends
// only where its scroller does, its end a CSSUnitValue (100%), and a rail that fits holds it running and pending for
// good, so neither is waited on (settleAnimations held 3s on every step of phone Home for it).
const TIMED_FINITE = "(a) => a.playState === 'running' && !!a.effect && a.timeline === document.timeline && Number.isFinite(a.effect.getComputedTiming().endTime)";
const SETTLE_EXPR = `new Promise((done) => {
  let stop = false;
  const timer = setTimeout(() => { stop = true; done(false); }, 3000);
  const frame = () => new Promise((r) => requestAnimationFrame(() => r()));
  const finite = () => document.getAnimations().filter(${TIMED_FINITE});
  (async () => {
    await frame();
    await frame();
    for (let running = finite(); running.length && !stop; running = finite()) {
      await Promise.all(running.map((a) => a.finished.catch(() => null)));
      await frame();
    }
  })().then(() => { clearTimeout(timer); done(true); }, () => { clearTimeout(timer); done(null); });
})`;
export const settleAnimations = (app) => app.run(SETTLE_EXPR).catch(() => null);
/**
 * Whether anything moved while a step was read: how many animations and transitions have started on the page (counted
 * from the first ask, capture listeners on the document), and whether a finite one runs now. settleAnimations waits out
 * what has started, but not what starts after it returns: SyncChromeHost measures again 250 and 800ms after offline is
 * put up and on its scroll handler's frame, and a measure that fixes the offline bar to the foot mounts it fading in
 * (.sy-fix, isg-in .2s). Read inside that fade, its words were 4.40:1 on Inbox + update + offline [834x1112 finger
 * paper], 15.02:1 at rest. A read that something started under, or that ends with a finite animation running, is
 * thrown away and taken again at rest (acrossScroll): never a looser measure, only one of what is drawn when still.
 */
export const MOVES_EXPR = `(() => {
  const m = (window.__lintMoves ??= (() => {
    const s = { n: 0 };
    for (const t of ["animationstart", "transitionstart"]) document.addEventListener(t, () => s.n++, true);
    return s;
  })());
  return { n: m.n, running: document.getAnimations().some(${TIMED_FINITE}) };
})()`;
/**
 * The capsules' WebGL paints nothing here: what is measured is where their stage stands, never its pixels. boat.dev's
 * Chrome draws in software and names an Intel GPU, so it gives them the context they ask for only of a real one
 * (`failIfMajorPerformanceCaveat`, craft/engine.ts), and each frame of New project's ring then held the page 0.2 to 3s.
 * An 80ms fade never got its first frame inside settleAnimations' 3s bound, and Create, enabled, was read at its
 * disabled .45 (2.95:1 Ink, 4.22:1 Paper). The ring still mounts and holds its place. Only a context asked for that way
 * is stilled: no other one here asks so (a Pal's, a 3D file's), and those draw as they do.
 */
export const STILL_CAPSULES = `(() => {
  const P = globalThis.WebGL2RenderingContext?.prototype;
  if (!P || P.__lintStill) return false;
  P.__lintStill = true;
  const own = P.drawArrays;
  P.drawArrays = function (...a) {
    if (this.getContextAttributes()?.failIfMajorPerformanceCaveat) return;
    return own.apply(this, a);
  };
  return true;
})()`;
/** Stills them on the page as it is and on every load after, a `renew`ed tab's too (pageScripts). */
async function stillCapsules(app) {
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STILL_CAPSULES });
  await app.run(STILL_CAPSULES);
}
/** What a finding says besides when the read it stands on was past settleAnimations' bound, still moving (auditView). */
export const UNSETTLED = " (the page was not at rest after 3s: this may be read mid-animation)";
/** Reads that something moved under, taken again at rest, before the last one stands as it is (acrossScroll). */
const MOVED_REREADS = 3;
/**
 * A view opened by a click is read once it is at rest, not after a fixed wait: `sel` drawn, its box the same across two
 * frames, and no finite animation running in it or its dialog (a spinner never ends, so it does not count). Polled up
 * to `ms`. Says why it is not at rest, for a finding: "never drew" (`sel` not there) or "drew but never came to rest";
 * null once it is. Each poll gives up on its frames after 500ms, so a page that draws no frames cannot hold the lint.
 */
async function unsettled(app, sel, ms = 5_000) {
  const atRest = `new Promise((done) => {
    const el = document.querySelector(${JSON.stringify(sel)});
    if (!el) return done(false);
    const box = () => { const r = el.getBoundingClientRect(); return [r.left, r.top, r.width, r.height].join(); };
    const moving = () => (el.closest('[role="dialog"]') ?? el).getAnimations({ subtree: true }).some(${TIMED_FINITE});
    const first = box();
    setTimeout(() => done(false), 500);
    requestAnimationFrame(() => requestAnimationFrame(() => done(el.isConnected && box() === first && !moving())));
  })`;
  if (await app.until(atRest, ms).then(() => true, () => false)) return null;
  return (await app.run(`!!document.querySelector(${JSON.stringify(sel)})`).catch(() => false)) ? "drew but never came to rest" : "never drew";
}

const AUDIT_EXPR = `(() => {
  const issues = [];
  const vis = (el) => {
    if (!el || !(el instanceof Element)) return false;
    const s = getComputedStyle(el);
    if (s.display === 'none' || s.visibility === 'hidden' || parseFloat(s.opacity) === 0) return false;
    const r = el.getBoundingClientRect();
    return r.width > 0.5 && r.height > 0.5;
  };
  // What takes a tap at a point. The question docked over a discussion lets a finger through, so a swipe that begins on
  // it scrolls the messages, and takes the tap that lands on them where it stands, 4px past its line (ReadingDock.tsx).
  const tapAt = (x, y) => {
    const h = document.elementFromPoint(x, y);
    const q = h && h.closest('.msgs') ? h.closest('.th')?.querySelector(':scope > .rdk .rdk-q') : null;
    if (!q || getComputedStyle(q).pointerEvents !== 'none') return h;
    const r = q.getBoundingClientRect();
    return x >= r.left && x <= r.right && y >= r.top - 4 && y <= r.bottom + 4 ? q : h;
  };
  const labelOf = (el) => {
    const t = (el.textContent || '').trim().replace(/\\s+/g, ' ').slice(0, 48);
    const cls = typeof el.className === 'string' ? '.' + el.className.trim().split(/\\s+/).slice(0, 2).join('.') : '';
    return el.tagName.toLowerCase() + cls + (t ? ' ("' + t + '")' : '');
  };

  // 1. Horizontal overflow on document
  const docOverflow = document.documentElement.scrollWidth - document.documentElement.clientWidth;
  if (docOverflow > 2) {
    issues.push({ rule: 'horizontal-overflow', detail: 'document scrollWidth exceeds clientWidth by ' + Math.round(docOverflow) + 'px' });
  }

  // 2. Sibling .sec cards must have >= 12px vertical gap (no touching cards)
  const secs = [...document.querySelectorAll('.sec')].filter(vis);
  const byParent = new Map();
  for (const s of secs) {
    const p = s.parentElement;
    if (!p) continue;
    if (!byParent.has(p)) byParent.set(p, []);
    byParent.get(p).push(s);
  }
  for (const [parent, list] of byParent.entries()) {
    if (list.length < 2) continue;
    for (let i = 0; i < list.length - 1; i++) {
      const a = list[i].getBoundingClientRect();
      const b = list[i + 1].getBoundingClientRect();
      // Only compare vertically stacked siblings
      if (Math.abs(a.left - b.left) < 40) {
        const gap = b.top - a.bottom;
        if (gap < 11) {
          issues.push({
            rule: 'touching-cards',
            detail: 'gap=' + Math.round(gap) + 'px (<12px) between ' + labelOf(list[i]) + ' and ' + labelOf(list[i + 1]) + ' inside ' + labelOf(parent),
          });
        }
      }
    }
  }

  // 3. Form row control left-edge alignment (.stfr rows inside a .sec)
  for (const sec of secs) {
    const rows = [...sec.querySelectorAll(':scope > .stfr, :scope > .stf > .stfr')].filter(vis);
    if (rows.length >= 2) {
      const controlXs = [];
      for (const row of rows) {
        const kids = [...row.children].filter(vis);
        if (kids.length >= 2) {
          const r0 = kids[0].getBoundingClientRect();
          const r1 = kids[1].getBoundingClientRect();
          // Only check horizontal label+control rows (not stacked mobile rows)
          if (Math.abs(r0.top - r1.top) < 30 && r1.left > r0.left + 20) {
            controlXs.push({ x: r1.left, row: labelOf(row) });
          }
        }
      }
      if (controlXs.length >= 2) {
        const minX = Math.min(...controlXs.map((c) => c.x));
        const maxX = Math.max(...controlXs.map((c) => c.x));
        if (maxX - minX > 3) {
          issues.push({
            rule: 'form-control-alignment',
            detail: 'control left-edges vary by ' + Math.round(maxX - minX) + 'px: ' + controlXs.map((c) => Math.round(c.x) + 'px ' + c.row).join('; '),
          });
        }
      }
    }
  }

  // 4. Overlapping visible interactive elements in each active surface (the modal if one is open, else .main and the sidebar)
  // A confirm is a modal too (ui-sdk gives it role alertdialog): the page's controls under it are not its surface.
  // A sheet is \`.sheet\` (laid over its pane). Never \`.sh\`: that is the sidebar's header (\`.app > .sh\`),
  // drawn beside the page whenever the sidebar is open, and taken for a modal it hid every overlap in .main and .col. A
  // dialog that says it is not modal (the enlarged computer-use view, \`.cua-big\`, aria-modal="false") leaves the page
  // live under it: it is a floating layer (below), never the one surface.
  const activeModal = [...document.querySelectorAll('.sheet, [role="dialog"]:not([aria-modal="false"]), [role="alertdialog"], dialog:modal')].find(vis);
  // With no modal the page's surfaces are its panes (\`.main\`, or a thread's or Home's \`.app > .th\`) and the sidebar's
  // parts (its header, rail, column and foot), each read on its own: a pair is two
  // controls of one surface. One inside another is read as part of it.
  const panes = [...document.querySelectorAll('.main, .app > .th')];
  const parts = panes.length ? [...panes, ...document.querySelectorAll('.app > :is(.sh, .rail, .col, .sft)')] : [document.body];
  const surfaces = activeModal ? [activeModal] : parts.filter((el, i) => !parts.some((o, j) => j !== i && o !== el && o.contains(el)));
  // What of an element can be seen: its box cut by the viewport and by every ancestor that clips (a scroller
  // scrolled part-way hides what passed under its edge, though the box still reports it).
  const clipOf = (el) => {
    let c = { left: 0, top: 0, right: innerWidth, bottom: innerHeight };
    for (let e = el.parentElement; e && e !== document.body && e !== document.documentElement; e = e.parentElement) {
      const s = getComputedStyle(e);
      if (s.overflowX === 'visible' && s.overflowY === 'visible' && s.contain.indexOf('paint') < 0) continue;
      const b = e.getBoundingClientRect();
      c = { left: Math.max(c.left, b.left), top: Math.max(c.top, b.top), right: Math.min(c.right, b.right), bottom: Math.min(c.bottom, b.bottom) };
    }
    // A Settings page's bar stays at the top of a phone's pane, opaque (settings-surfaces.css): what scrolls under it is
    // cut at its foot, as at a scroller's edge.
    const bar = el.closest('.us-page, .pjp')?.querySelector(':scope > .u-bar');
    if (bar && !bar.contains(el) && getComputedStyle(bar).position === 'sticky') c.top = Math.max(c.top, bar.getBoundingClientRect().bottom);
    return c;
  };
  const cut = (el, r) => { const c = clipOf(el); return { left: Math.max(r.left, c.left), top: Math.max(r.top, c.top), right: Math.min(r.right, c.right), bottom: Math.min(r.bottom, c.bottom) }; };
  const seenPart = (el, r) => { const k = cut(el, r); return k.right - k.left > 0.5 && k.bottom - k.top > 0.5; };
  const wholeIn = (el, r) => { const c = clipOf(el); return r.left >= c.left - 1 && r.top >= c.top - 1 && r.right <= c.right + 1 && r.bottom <= c.bottom + 1; };
  for (const surface of surfaces) {
    const interactives = [...surface.querySelectorAll('button, a, input, select, textarea')].filter((el) => {
      if (!vis(el)) return false;
      const r = el.getBoundingClientRect();
      return r.top >= 0 && r.bottom <= window.innerHeight && r.left >= 0 && r.right <= window.innerWidth && seenPart(el, r);
    });
    for (let i = 0; i < interactives.length; i++) {
      for (let j = i + 1; j < interactives.length; j++) {
        const aEl = interactives[i];
        const bEl = interactives[j];
        if (aEl.contains(bEl) || bEl.contains(aEl)) continue;
        // A row that is wholly a choice (the phone's Settings row: its native select laid over the row, drawn at opacity 0)
        // under a control drawn above it (the row's help mark): nothing is drawn over anything, and a press on the visible
        // one reaches it. Held only when the visible one is what a press at the middle of its seen part meets.
        const clear = (el) => { for (let e = el; e; e = e.parentElement) if (parseFloat(getComputedStyle(e).opacity) === 0) return true; return false; };
        const over = (top) => { const r = cut(top, top.getBoundingClientRect()); const h = document.elementFromPoint((r.left + r.right) / 2, (r.top + r.bottom) / 2); return !!h && (h === top || top.contains(h)); };
        if ((clear(aEl) && !clear(bEl) && over(bEl)) || (clear(bEl) && !clear(aEl) && over(aEl))) continue;
        // A control laid into the room another keeps clear for it (an Outcome's rank in the end padding of its row,
        // \`ol.ord li.og > .ogh\` over \`.row\`): it lies wholly in the other's box and meets none of what the other draws
        // (its content box, inside its padding), so nothing is drawn over anything.
        // Held only while the other is not what a press at the middle of the inlaid one's seen part meets (a row painted
        // on top of its rank buries it; a third layer laid over both, a toast or a drawer, blames neither), and while the
        // other draws anything at all (a box all padding is no room).
        const inlaid = (inner, outer) => {
          const r = inner.getBoundingClientRect();
          const o = outer.getBoundingClientRect();
          if (r.left < o.left - 4 || r.top < o.top - 4 || r.right > o.right + 4 || r.bottom > o.bottom + 4) return false;
          const s = getComputedStyle(outer);
          const px = (v) => parseFloat(v) || 0;
          const c = {
            left: o.left + px(s.borderLeftWidth) + px(s.paddingLeft),
            top: o.top + px(s.borderTopWidth) + px(s.paddingTop),
            right: o.right - px(s.borderRightWidth) - px(s.paddingRight),
            bottom: o.bottom - px(s.borderBottomWidth) - px(s.paddingBottom),
          };
          if (c.right <= c.left || c.bottom <= c.top) return false;
          if (!(Math.min(r.right, c.right) - Math.max(r.left, c.left) <= 0 || Math.min(r.bottom, c.bottom) - Math.max(r.top, c.top) <= 0)) return false;
          const k = cut(inner, r);
          const h = document.elementFromPoint((k.left + k.right) / 2, (k.top + k.bottom) / 2);
          return !!h && !(h === outer || outer.contains(h));
        };
        if (inlaid(aEl, bEl) || inlaid(bEl, aEl)) continue;
        // A link wrapped in running text is drawn as a box a line, never as the one box round them all, which takes in
        // the words and the links beside its ends: it meets another only where a line of it does.
        const lines = (el) => (getComputedStyle(el).display === 'inline' ? [...el.getClientRects()] : [el.getBoundingClientRect()]);
        const aLines = lines(aEl);
        const bLines = lines(bEl);
        if ((aLines.length > 1 || bLines.length > 1) && !aLines.some((p) => bLines.some((q) => Math.min(p.right, q.right) - Math.max(p.left, q.left) > 4 && Math.min(p.bottom, q.bottom) - Math.max(p.top, q.top) > 4))) continue;
        // What can be seen of each: a row scrolled under a scroller's edge does not meet the header above it.
        const a = cut(aEl, aEl.getBoundingClientRect());
        const b = cut(bEl, bEl.getBoundingClientRect());
        const ox = Math.min(a.right, b.right) - Math.max(a.left, b.left);
        const oy = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
        if (ox > 4 && oy > 4) {
          // Two layers, not two controls: a named floating layer round one (a popover or dialog in the top layer, a kit
          // popover, menu or dialog open, the toasts' host, Inspect's drawer) that holds not the other and is what is drawn
          // where they meet. What lies under it is under it, never a target there. Never a see-through positioned box of
          // any other kind, and never when the other sits in a floating layer of its own: two layers that collide are said.
          // Inspect (\`.ab-insp\`) is a layer only as the drawer laid over the page (absolute), never as the pane docked
          // beside it. An ask's or a notice's answer bar (\`.akb\`, \`.akn-foot\`, the secret bar \`.um-secret-bar\`) is one
          // only while docked sticky on its pane's foot, opaque over the questions that scroll under it; laid in the flow
          // (a phone's static bar) nothing passes under it, and two controls in it still meet. The rebuilt setup guide's
          // foot (\`.ofl-acts\`) is the same: sticky on its page's foot, over the rows that scroll under it; and so is a Settings
          // page's bar where it stays while the page scrolls (the theme builder's, which holds Save). The Desk's band while the
          // reader is scrolled away (\`.desk-band.over\`) is one only as laid over the thread's foot (absolute), opaque over
          // the turns that scroll under it; kept in its row (at the end too) it is not. So is the
          // question docked over a discussion's messages (\`.rdk-in\`, thread/ReadingDock.tsx), and over nothing but them: they
          // fade out under it. Meeting anything else of the pane (a preview's stop, moved there) is said. A phone's bar over an
          // outcome, a task, the Roles or a project's Overview (\`.main.s10e > .pgh\`) is one while it is sticky, opaque over
          // the page that scrolls under it (outcome-ledger.css).
          const FLOATING = ':popover-open, dialog[open], [role="dialog"], [role="alertdialog"], [data-slot=popover-content][data-open], [data-slot=menu-content][data-open], [data-slot=dialog-content][data-open], .u-toasts';
          const floating = (e, other) => {
            try {
              if (e.matches(FLOATING)) return true;
              if (e.matches('.ab-insp')) return getComputedStyle(e).position === 'absolute';
              if (e.matches('.rdk-in')) return getComputedStyle(e).position === 'absolute' && !!other.closest('.msgs');
              if (e.matches('.desk-band.over')) return getComputedStyle(e).position === 'absolute';
              if (e.matches('.main.s10e > .pgh')) return getComputedStyle(e).position === 'sticky' && e.parentElement.scrollTop > 0 && !!other.closest('.main') && e.parentElement.contains(other);
              if (e.matches(':is(.akb, .akn-foot, .um-secret-bar, .ofl-acts, .us-page > .u-bar)')) return getComputedStyle(e).position === 'sticky';
              return false;
            } catch { return false; }
          };
          const hit = tapAt((Math.max(a.left, b.left) + Math.min(a.right, b.right)) / 2, (Math.max(a.top, b.top) + Math.min(a.bottom, b.bottom)) / 2);
          const layered = (topEl, under) => {
            if (!hit) return false;
            let layer = null;
            for (let e = topEl.parentElement; e && e !== document.body; e = e.parentElement) {
              if (e.contains(under)) return false;
              if (floating(e, under)) { layer = e; break; }
            }
            if (!layer || !layer.contains(hit)) return false;
            // The other's own layers, up to where the two meet: one there and the two layers collide.
            for (let e = under.parentElement; e && !e.contains(layer); e = e.parentElement) if (floating(e, topEl)) return false;
            return true;
          };
          if (layered(aEl, bEl) || layered(bEl, aEl)) continue;
          issues.push({
            rule: 'overlapping-controls',
            detail: 'overlap ' + Math.round(ox) + 'x' + Math.round(oy) + 'px between ' + labelOf(aEl) + ' and ' + labelOf(bEl),
          });
        }
      }
    }
  }

  // 5. Card padding / clipping: check no .sec child sticks outside .sec right edge
  for (const sec of secs) {
    const sr = sec.getBoundingClientRect();
    const sStyle = getComputedStyle(sec);
    if (sStyle.overflowX === 'auto' || sStyle.overflowX === 'scroll') continue;
    for (const child of [...sec.children].filter(vis)) {
      const cr = child.getBoundingClientRect();
      if (cr.right > sr.right + 4) {
        issues.push({
          rule: 'card-overflow',
          detail: labelOf(child) + ' overflows right edge of ' + labelOf(sec) + ' by ' + Math.round(cr.right - sr.right) + 'px',
        });
      }
    }
  }

  // 6. No squished text inputs or textareas inside settings cards (< 60px wide; numeric inputs < 30px)
  for (const sec of secs) {
    const inputs = [...sec.querySelectorAll('input:not([type="checkbox"]):not([type="radio"]):not([type="hidden"]):not([type="range"]), textarea')].filter(vis);
    for (const inp of inputs) {
      const r = inp.getBoundingClientRect();
      const isShortNumeric = inp.type === 'number' || inp.inputMode === 'numeric' || inp.closest('.ao, .sni');
      const minW = isShortNumeric ? 30 : 60;
      if (r.width < minW) {
        issues.push({
          rule: 'squished-input',
          detail: labelOf(inp) + ' is only ' + Math.round(r.width) + 'px wide inside ' + labelOf(sec),
        });
      }
    }
  }

  // 7. Expanded rows (10g lists): every detail row's label on one left edge with the row's name, every value's text
  //    on one left edge, and each value on its label's baseline. A chip or pill behind a value breaks both.
  const textBox = (el) => {
    const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT, { acceptNode: (n) => (n.textContent.trim() ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_REJECT) });
    const n = walker.nextNode();
    if (!n) return null;
    const r = document.createRange();
    r.selectNodeContents(n);
    const b = [...r.getClientRects()][0];
    return b ? { left: b.left, bottom: b.bottom } : null;
  };
  for (const ad of [...document.querySelectorAll('.s10g .ad.lv')].filter(vis)) {
    const li = ad.closest('li');
    const name = li && li.querySelector(':scope > .tr .an .one');
    const kvs = [...ad.querySelectorAll(':scope > .kv')].filter(vis).filter((kv) => kv.children.length >= 2 && kv.children[1].matches('.vt'));
    if (kvs.length < 1) continue;
    const what = labelOf(name || ad);
    const labels = kvs.map((kv) => ({ kv, l: kv.children[0].getBoundingClientRect().left, t: textBox(kv.children[0]), v: textBox(kv.children[1]) })).filter((x) => x.t && x.v);
    if (name) {
      const nx = name.getBoundingClientRect().left;
      const off = labels.filter((x) => Math.abs(x.l - nx) > 1.5);
      if (off.length) issues.push({ rule: 'detail-alignment', detail: what + ': detail labels start at ' + Math.round(off[0].l) + 'px, the row name at ' + Math.round(nx) + 'px' });
    }
    const vx = labels.map((x) => x.v.left);
    if (vx.length >= 2 && Math.max(...vx) - Math.min(...vx) > 1.5) {
      issues.push({ rule: 'detail-alignment', detail: what + ': value text left edges vary by ' + Math.round(Math.max(...vx) - Math.min(...vx)) + 'px (' + labels.map((x) => x.kv.children[0].textContent.trim() + ' ' + Math.round(x.v.left)).join(', ') + ')' });
    }
    for (const x of labels) {
      if (Math.abs(x.v.bottom - x.t.bottom) > 2) issues.push({ rule: 'detail-baseline', detail: what + ': ' + x.kv.children[0].textContent.trim() + ' value sits ' + Math.round(x.v.bottom - x.t.bottom) + 'px off its label' });
    }
  }

  // 8. Lists in a detail (an account's Models): the list's label on the row name's
  //    edge; each item's name, and the add field under them, on the value column's edge (where Plan or Kind's
  //    value starts); each item's switch on one edge and its remove on one edge, so the controls read as columns.
  const spread = (xs) => (xs.length >= 2 ? Math.max(...xs) - Math.min(...xs) : 0);
  for (const ad of [...document.querySelectorAll('.s10g .ad.lv')].filter(vis)) {
    const li = ad.closest('li');
    const name = li && li.querySelector(':scope > .tr .an .one');
    const what = labelOf(name || ad);
    const valueEls = [...ad.querySelectorAll(':scope > .kv')].filter(vis).filter((kv) => kv.children.length >= 2 && kv.children[1].matches('.vt')).map((kv) => kv.children[1]);
    const valueEdge = valueEls.map((v) => textBox(v)).filter(Boolean).map((b) => b.left)[0];
    // Values whose words sit inset in their box (Places > a node): a field lines up by its words too, not its edge.
    const byText = valueEls.length > 0 && valueEdge !== undefined && valueEdge - valueEls[0].getBoundingClientRect().left > 1.5;
    for (const list of [...ad.querySelectorAll(':scope > .kv.ntk')].filter(vis)) {
      const label = list.querySelector(':scope > .kl');
      const title = (label?.textContent || 'a list').trim();
      if (name && label && Math.abs(label.getBoundingClientRect().left - name.getBoundingClientRect().left) > 1.5)
        issues.push({ rule: 'list-alignment', detail: what + ': ' + title + ' starts at ' + Math.round(label.getBoundingClientRect().left) + 'px, the row name at ' + Math.round(name.getBoundingClientRect().left) + 'px' });
      const items = [...list.querySelectorAll('.ntl > .ntr:not(.nta)')].filter(vis);
      const add = [...list.querySelectorAll('.ntl > .ntr.nta input')].filter(vis)[0];
      const lefts = items.map((r) => textBox(r.querySelector(':scope > .one'))).filter(Boolean).map((b) => b.left);
      // A field is a pill: its edge, not the words inset in it, lines up with the names.
      // Where values are inset, the field's words line up with the names instead.
      if (add) lefts.push((byText ? add : add.closest('.fld') || add).getBoundingClientRect().left);
      if (spread(lefts) > 1.5) issues.push({ rule: 'list-alignment', detail: what + ': ' + title + ' item left edges vary by ' + Math.round(spread(lefts)) + 'px' });
      if (valueEdge !== undefined && lefts.length && Math.abs(lefts[0] - valueEdge) > 1.5)
        issues.push({ rule: 'list-alignment', detail: what + ': ' + title + ' items start at ' + Math.round(lefts[0]) + 'px, the values above at ' + Math.round(valueEdge) + 'px' });
      for (const [sel, part] of [['[role=switch]', 'switches'], [':scope > .ib', 'remove buttons'], [':scope > .ntt', 'name fields']]) {
        const rights = items.map((r) => r.querySelector(sel)).filter((e) => e && vis(e)).map((e) => e.getBoundingClientRect().right);
        if (spread(rights) > 1.5) issues.push({ rule: 'list-alignment', detail: what + ': ' + title + ' ' + part + ' end on edges ' + Math.round(spread(rights)) + 'px apart' });
      }
    }
  }

  // 9. A card's head in a thread (an integration's setup or access request), at any width: its icon before the title and its
  //    chevron after it, each level with the title's first line however many it wraps to, never on a line of its own.
  for (const head of [...document.querySelectorAll('.um-int-card > .ue-card-h')].filter(vis)) {
    const title = head.querySelector('.ue-card-t');
    if (!title) continue;
    const t = title.getBoundingClientRect();
    const first = t.top + parseFloat(getComputedStyle(title).lineHeight) / 2;
    for (const [sel, part] of [['.ue-card-i', 'icon'], ['.ue-chev', 'chevron']]) {
      const el = head.querySelector(sel);
      if (!el || !vis(el)) continue;
      const r = el.getBoundingClientRect();
      const off = Math.round(r.top + r.height / 2 - first);
      if (Math.abs(off) > 2) issues.push({ rule: 'card-head-alignment', detail: labelOf(title) + ': its ' + part + ' stands ' + off + "px off its title's first line" });
      const over = part === 'icon' ? r.right > t.left + 0.5 : r.left < t.right - 0.5;
      if (over) issues.push({ rule: 'card-head-alignment', detail: labelOf(title) + ': its ' + part + ' is not beside its title' });
    }
  }

  return issues;
})()`;

// The owner's floors, measured in the page. `phone`: a finger pass (POINTER_POLICY), at any width, where every target
// is a finger's: a control a mouse reveals on hover is shown to the finger and held to the floor too; what the app hides
// from a finger by design is not drawn, so not measured. The parameter keeps its name, and the body interpolates nothing
// else, because asks-v2-focus and peer-consult-cards read this expression out of this file by its text and build it with
// `phone` alone in scope; so the floors in it are written out (44 and 38) and FLOORS_SAME_AS holds them to TARGET_MIN.
const FLOORS_EXPR = (phone) => `(() => {
  const FINGER = ${phone ? "true" : "false"};
  const issues = [];
  // The finger targets this step measured, and those it could not because a clip's edge cut their tap area: each by a
  // key its element keeps for the whole walk, so the walk can say which were never measured at any step.
  const taps = { measured: [], cut: [] };
  const keys = window.__lintTapKeys || (window.__lintTapKeys = new WeakMap());
  const keyOf = (el) => { if (!keys.has(el)) keys.set(el, 't' + (window.__lintTapN = (window.__lintTapN || 0) + 1)); return keys.get(el); };
  // The classes of what a target stands in: its detail names the target alone (a bar's button is a plain button.btn), and
  // a suite that keeps the findings of its own part of the page knows that part by these.
  const within = (el) => { const all = []; for (let e = el.parentElement; e && e !== document.body; e = e.parentElement) all.push(...e.classList); return all.join(' '); };
  const seen = new Set();
  const say = (rule, detail) => { const k = rule + detail; if (!seen.has(k)) { seen.add(k); issues.push({ rule, detail }); } };
  // A box a screen reader reads and nothing draws: clipped away whole (clip-path: inset(50%), the app's idiom, as a
  // row's actions under a finger keep their 1px for a screen reader, settle-touch.css). It and all it holds are hidden,
  // whatever their size. Each element is read once per measure: its own clip, else its parent's answer.
  const srBox = new Map();
  const srClipped = (el) => {
    if (!el || el === document.documentElement) return false;
    if (srBox.has(el)) return srBox.get(el);
    const v = /^inset\\(50%(?:\\s+50%){0,3}\\)$/.test(getComputedStyle(el).clipPath) || srClipped(el.parentElement);
    srBox.set(el, v);
    return v;
  };
  const vis = (el) => {
    if (!el || !(el instanceof Element)) return false;
    if (el.closest('.sr, [inert]')) return false;
    const s = getComputedStyle(el);
    if (s.display === 'none' || s.visibility === 'hidden' || parseFloat(s.opacity) === 0) return false;
    const r = el.getBoundingClientRect();
    return r.width > 0.5 && r.height > 0.5 && !srClipped(el);
  };
  const shown = (el) => { for (let e = el; e && e !== document.documentElement; e = e.parentElement) { const s = getComputedStyle(e); if (s.display === 'none' || s.visibility === 'hidden' || parseFloat(s.opacity) === 0) return false; } return !srClipped(el); };
  const inView = (r, el) => r.bottom > 0 && r.top < innerHeight && r.right > 0 && r.left < innerWidth && (!el || seenPart(el, r));
  // What of an element can be seen: its box cut by the viewport and by every ancestor that clips (a scroller
  // scrolled part-way hides what passed under its edge, though the box still reports it).
  const clipOf = (el) => {
    let c = { left: 0, top: 0, right: innerWidth, bottom: innerHeight };
    for (let e = el.parentElement; e && e !== document.body && e !== document.documentElement; e = e.parentElement) {
      const s = getComputedStyle(e);
      if (s.overflowX === 'visible' && s.overflowY === 'visible' && s.contain.indexOf('paint') < 0) continue;
      // It clips inside its border: a tap area that reaches the border is cut there, and a probe on it hits the scroller.
      const b = e.getBoundingClientRect(), edge = (side) => parseFloat(s['border' + side + 'Width']) || 0;
      c = { left: Math.max(c.left, b.left + edge('Left')), top: Math.max(c.top, b.top + edge('Top')), right: Math.min(c.right, b.right - edge('Right')), bottom: Math.min(c.bottom, b.bottom - edge('Bottom')) };
    }
    // A Settings page's bar stays at the top of a phone's pane, opaque (settings-surfaces.css): what scrolls under it is
    // cut at its foot, as at a scroller's edge.
    const bar = el.closest('.us-page, .pjp')?.querySelector(':scope > .u-bar');
    if (bar && !bar.contains(el) && getComputedStyle(bar).position === 'sticky') c.top = Math.max(c.top, bar.getBoundingClientRect().bottom);
    return c;
  };
  const cut = (el, r) => { const c = clipOf(el); return { left: Math.max(r.left, c.left), top: Math.max(r.top, c.top), right: Math.min(r.right, c.right), bottom: Math.min(r.bottom, c.bottom) }; };
  const seenPart = (el, r) => { const k = cut(el, r); return k.right - k.left > 0.5 && k.bottom - k.top > 0.5; };
  const wholeIn = (el, r) => { const c = clipOf(el); return r.left >= c.left - 1 && r.top >= c.top - 1 && r.right <= c.right + 1 && r.bottom <= c.bottom + 1; };
  const labelOf = (el) => {
    const t = (el.getAttribute('aria-label') || el.textContent || '').trim().replace(/\\s+/g, ' ').slice(0, 40);
    const cls = typeof el.className === 'string' && el.className.trim() ? '.' + el.className.trim().split(/\\s+/).slice(0, 2).join('.') : '';
    return el.tagName.toLowerCase() + cls + (t ? ' ("' + t + '")' : '');
  };
  // What takes a tap at a point, as AUDIT_EXPR reads it (each is run alone). The question docked over a discussion lets a finger through, so a swipe that begins on
  // it scrolls the messages, and takes the tap that lands on them where it stands, 4px past its line (ReadingDock.tsx).
  const tapAt = (x, y) => {
    const h = document.elementFromPoint(x, y);
    const q = h && h.closest('.msgs') ? h.closest('.th')?.querySelector(':scope > .rdk .rdk-q') : null;
    if (!q || getComputedStyle(q).pointerEvents !== 'none') return h;
    const r = q.getBoundingClientRect();
    return x >= r.left && x <= r.right && y >= r.top - 4 && y <= r.bottom + 4 ? q : h;
  };
  // Any CSS colour to sRGB 0-255 and alpha 0-1, through a canvas (it takes color-mix, oklch, color(srgb ..)).
  const cv = document.createElement('canvas'); cv.width = cv.height = 1;
  const cx = cv.getContext('2d', { willReadFrequently: true });
  const cache = new Map();
  const rgba = (c) => {
    if (!c || c === 'transparent') return [0, 0, 0, 0];
    if (cache.has(c)) return cache.get(c);
    cx.clearRect(0, 0, 1, 1); cx.fillStyle = '#000'; cx.fillStyle = c; cx.fillRect(0, 0, 1, 1);
    const d = cx.getImageData(0, 0, 1, 1).data;
    const v = [d[0], d[1], d[2], d[3] / 255];
    cache.set(c, v); return v;
  };
  const over = (top, under) => { const a = top[3]; return [top[0] * a + under[0] * (1 - a), top[1] * a + under[1] * (1 - a), top[2] * a + under[2] * (1 - a), 1]; };
  const lum = (c) => { const f = (v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }; return 0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2]); };
  const ratio = (a, b) => { const x = lum(a), y = lum(b); return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05); };
  // What a colour is drawn on: each ancestor's fill down to the first opaque one, composited. Null under a picture.
  const groundOf = (el) => {
    const layers = [];
    for (let e = el; e; e = e.parentElement) {
      const s = getComputedStyle(e);
      if (s.backgroundImage && s.backgroundImage !== 'none' && !/gradient/.test(s.backgroundImage)) return null;
      const c = rgba(s.backgroundColor);
      if (c[3] > 0) { layers.push(c); if (c[3] >= 0.99) break; }
    }
    let g = rgba(getComputedStyle(document.querySelector('.pd') || document.body).backgroundColor);
    if (g[3] < 0.99) g = [255, 255, 255, 1];
    for (let i = layers.length - 1; i >= 0; i--) g = over(layers[i], g);
    return g;
  };
  const fade = (el) => { let o = 1; for (let e = el; e; e = e.parentElement) o *= parseFloat(getComputedStyle(e).opacity); return o; };
  const disabled = (el) => !!el.closest(':disabled, [aria-disabled="true"], [data-disabled]');
  // Pill's own lockup, pictures, and third-party logos: an integration's brand mark in its own colours, on its Settings
  // tile (.um-int-ic) or beside a thread's action (svg.int-ic), is the vendor's, never a colour or a dot of Pill's.
  // The setup guide's flat capsules (.ofl-flats) are the same picture as its canvas, where that cannot be drawn.
  const brand = (el) => !!el.closest('.wmk, svg.pg, img, picture, video, canvas, .pic, .um-int-ic, svg.int-ic, .ofl-flats');

  // 1. Inner scrollers: no part of a screen scrolls sideways (the document's own overflow is the spacing lint's).
  for (const el of document.querySelectorAll('body *')) {
    if (!vis(el) || el.matches('pre, code, textarea, input, select')) continue;
    if (el.closest('pre, [data-scroll-x]')) continue;
    const s = getComputedStyle(el);
    if (!/(auto|scroll)/.test(s.overflowX)) continue;
    const extra = el.scrollWidth - el.clientWidth;
    if (extra <= 2) continue;
    // What runs past its edge: the descendant reaching furthest, so the finding names the part to fix.
    const edge = el.getBoundingClientRect().left + el.clientWidth - el.scrollLeft;
    let far = null, most = 2;
    for (const k of el.querySelectorAll('*')) { const r = k.getBoundingClientRect(); if (r.width && r.right - edge > most) { most = r.right - edge; far = k; } }
    // No box reaches past it: a run of words that does (its parent named), or a drawn ::before or ::after that may.
    let why = '';
    if (!far) {
      const w = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
      for (let t = w.nextNode(); t && !why; t = w.nextNode()) {
        const rg = document.createRange(); rg.selectNodeContents(t);
        for (const r of rg.getClientRects()) if (r.width && r.right - edge > 2) {
          // The words' own box and each box up to the scroller: its width, white-space and transform, to name what holds the line.
          const up = []; for (let a = t.parentElement; a && a !== el && up.length < 6; a = a.parentElement) { const cs = getComputedStyle(a); const b = a.getBoundingClientRect(); up.push(labelOf(a).slice(0, 24) + ' [' + Math.round(b.left) + '-' + Math.round(b.right) + ' ' + cs.display + ' ' + cs.whiteSpace + (cs.transform !== 'none' ? ' ' + cs.transform : '') + ']'); }
          why = ' (words past it: ' + labelOf(t.parentElement) + ', to ' + Math.round(r.right - edge) + 'px; edge ' + Math.round(edge) + '; ' + up.join(' < ') + ')'; break;
        }
      }
      if (!why) {
        const pseudo = [];
        for (const k of el.querySelectorAll('*')) for (const ps of ['::before', '::after']) { const c = getComputedStyle(k, ps); if (c.content !== 'none' && c.content !== 'normal' && c.position !== 'static') pseudo.push(labelOf(k) + ps + ' ' + c.position + ' inset ' + c.inset + ' w ' + c.width); }
        if (pseudo.length) why = ' (drawn pseudo parts: ' + pseudo.slice(0, 4).join('; ') + ')';
      }
    }
    say('inner-overflow', labelOf(el) + ' scrolls sideways by ' + Math.round(extra) + 'px' + (far ? ' (furthest: ' + labelOf(far) + ', ' + Math.round(far.getBoundingClientRect().width) + 'px wide)' : why));
  }

  // 2. Status dots: small filled rounds with no words, anywhere, positioned or not.
  for (const el of document.querySelectorAll('body *')) {
    // A spinner's orbiting mark (.run) moves, and so does a ring that turns forever (Updating the hub's): neither is
    // a resting status dot. (A turning ring's box only reads as a dot at some angles, so it was said now and then.)
    // The kit's switch draws its knob as an element (.u-switch > i): the switch's own state. So does the one drawn as a
    // picture, with no role of its own, in Appearance's preview.
    if (el.matches('input, [role=switch] > *, .ap-pv .u-switch > *') || el instanceof SVGElement || el.closest('.sr, .run') || brand(el) || !shown(el)) continue;
    // The one dot allowed: More's on the phone's dock while Health is not well,
    // its words in More's name and in the sheet's Health row; none while well. Exactly this element, nowhere else.
    if (el.matches('.u-dock-b[data-tab=more] > .u-dock-dot')) continue;
    if (el.getAnimations().some((a) => a.playState === 'running' && a.effect && a.effect.getComputedTiming().iterations === Infinity)) continue;
    const r = el.getBoundingClientRect();
    if (r.width < 3 || r.width > 16 || Math.abs(r.width - r.height) > 2 || !inView(r, el)) continue;
    if ((el.textContent || '').trim()) continue;
    const s = getComputedStyle(el);
    const rad = parseFloat(s.borderTopLeftRadius) || 0;
    if (rad < r.width / 2 - 1.5) continue;
    const fill = rgba(s.backgroundColor);
    const ring = (parseFloat(s.borderTopWidth) || 0) > 0 ? rgba(s.borderTopColor) : [0, 0, 0, 0];
    if (fill[3] < 0.2 && ring[3] < 0.2) continue;
    say('status-dot', labelOf(el) + ' is a ' + Math.round(r.width) + 'px dot at ' + Math.round(r.left) + ',' + Math.round(r.top) + ' (position: ' + s.position + ')');
  }
  // 2b. The same dot drawn by a ::before or ::after (an element with words can still carry one).
  const round = (v, w) => { const n = parseFloat(v) || 0; return /%$/.test(String(v).trim().split(' ')[0]) ? n >= 45 : n >= w * 0.45; };
  for (const el of document.querySelectorAll('body *')) {
    // A switch's knob is drawn by its ::after: the switch's own state, not a status dot.
    // Nor is an option's ring or tick (Options.tsx, .aop-m), drawn in place of its own radio or checkbox: the control's state.
    if (el instanceof SVGElement || el.matches('[role=switch], [data-slot=switch], .aop-o > input ~ .aop-m') || el.closest('.sr, .run') || brand(el) || !shown(el)) continue;
    const r = el.getBoundingClientRect();
    if (!inView(r, el)) continue;
    for (const pe of ['::before', '::after']) {
      const s = getComputedStyle(el, pe);
      const c = s.content;
      if (!c || c === 'none' || c === 'normal' || s.display === 'none' || s.visibility === 'hidden') continue;
      // Words drawn by the pseudo-element are text, not a dot.
      if (/^["'].*\S.*["']$/.test(c)) continue;
      const w = parseFloat(s.width), h = parseFloat(s.height);
      if (!(w >= 3 && w <= 16 && Math.abs(w - h) <= 2)) continue;
      if (!round(s.borderTopLeftRadius, w)) continue;
      const fill = rgba(s.backgroundColor);
      const ring = (parseFloat(s.borderTopWidth) || 0) > 0 ? rgba(s.borderTopColor) : [0, 0, 0, 0];
      if (fill[3] < 0.2 && ring[3] < 0.2) continue;
      say('status-dot', labelOf(el) + pe + ' is a ' + Math.round(w) + 'px dot');
    }
  }
  // 2c. And by a small solid SVG circle (or round rect): a spinner's orbit (.run) aside.
  for (const el of document.querySelectorAll('svg circle, svg ellipse, svg rect')) {
    if (el.closest('.sr, .run') || brand(el) || !shown(el)) continue;
    const r = el.getBoundingClientRect();
    if (r.width < 3 || r.width > 16 || Math.abs(r.width - r.height) > 2 || !inView(r, el)) continue;
    if (el.tagName.toLowerCase() === 'rect') {
      const rx = parseFloat(getComputedStyle(el).rx) || parseFloat(el.getAttribute('rx')) || 0;
      const box = el.getBBox ? el.getBBox().width : 0;
      if (!box || rx < box * 0.45) continue;
    }
    const s = getComputedStyle(el);
    if (!s.fill || s.fill === 'none' || /url/.test(s.fill)) continue;
    const f = rgba(s.fill);
    if (f[3] * (parseFloat(s.fillOpacity) || 0) < 0.2) continue;
    say('status-dot', 'svg ' + el.tagName.toLowerCase() + ' in ' + labelOf(el.closest('svg').parentElement || el) + ' is a ' + Math.round(r.width) + 'px dot');
  }

  // 3. Orange: no orange hue anywhere but the brand's lockup (third-party logos and pictures aside).
  const hsl = (c) => {
    const [r, g, b] = c.slice(0, 3).map((v) => v / 255);
    const mx = Math.max(r, g, b), mn = Math.min(r, g, b), l = (mx + mn) / 2, d = mx - mn;
    if (d < 1e-6) return { h: 0, s: 0, l };
    const s = d / (1 - Math.abs(2 * l - 1));
    let h = mx === r ? ((g - b) / d) % 6 : mx === g ? (b - r) / d + 2 : (r - g) / d + 4;
    h *= 60; if (h < 0) h += 360;
    return { h, s, l };
  };
  const orange = (c) => { if (c[3] < 0.15) return false; const { h, s, l } = hsl(c); return h >= 8 && h <= 50 && s >= 0.45 && l >= 0.22 && l <= 0.82; };
  // Every colour a shadow list names (box-shadow, text-shadow): each layer's, whatever its order or form.
  const shadowColours = (v) => (!v || v === 'none' ? [] : v.match(/(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch|color)\\([^()]*\\)|#[0-9a-f]{3,8}\\b/gi) || []);
  const borderOn = (s, side) => (parseFloat(s['border' + side + 'Width']) || 0) > 0 && s['border' + side + 'Style'] !== 'none';
  // The colours one box draws: its own, or a ::before / ::after's (whose words are its content).
  const partsOf = (s, hasText, isSvg) => [
    ['background', s.backgroundColor, true],
    ['text', s.color, hasText],
    ...['Top', 'Right', 'Bottom', 'Left'].map((side) => ['border', s['border' + side + 'Color'], borderOn(s, side)]),
    ['outline', s.outlineColor, s.outlineStyle !== 'none' && (parseFloat(s.outlineWidth) || 0) > 0],
    ['text decoration', s.textDecorationColor, hasText && s.textDecorationLine !== 'none'],
    ['fill', s.fill, isSvg && s.fill !== 'none' && !/url/.test(s.fill)],
    ['stroke', s.stroke, isSvg && s.stroke !== 'none' && !/url/.test(s.stroke)],
    ...shadowColours(s.boxShadow).map((c) => ['box-shadow', c, true]),
    ...shadowColours(s.textShadow).map((c) => ['text-shadow', c, hasText]),
  ];
  // A pseudo-element is drawn only with a content and a box that is shown.
  const pseudoDrawn = (s) => s.content && s.content !== 'none' && s.content !== 'normal' && s.display !== 'none' && s.visibility !== 'hidden' && parseFloat(s.opacity) !== 0;
  const sayOrange = (where, s, hasText, isSvg) => {
    const said = new Set();
    for (const [what, c, on] of partsOf(s, hasText, isSvg)) {
      if (!on || said.has(what) || !orange(rgba(c))) continue;
      said.add(what);
      say('orange', where + ' has an orange ' + what + ' (' + c + ')');
    }
  };
  for (const el of document.querySelectorAll('body *')) {
    if (brand(el) || !vis(el)) continue;
    // A theme's own colors, shown to choose or to edit it (Appearance): content, as a picture's are, never Pill's own.
    if (el.closest('.ap-cap, .ap-acc-c, .ap-well-c, .ap-cust-f, .ap-pv')) continue;
    const s = getComputedStyle(el);
    const hasText = [...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim());
    const isSvg = el instanceof SVGElement;
    sayOrange(labelOf(el), s, hasText, isSvg);
    if (isSvg) continue;
    for (const pseudo of ['::before', '::after']) {
      const p = getComputedStyle(el, pseudo);
      if (!pseudoDrawn(p)) continue;
      // Words it adds: a quoted string that is not empty, or a counter or attribute.
      const words = /^(?:"[^"]+"|'[^']+')$/.test(p.content.trim()) || /counter|attr\\(/.test(p.content);
      sayOrange(labelOf(el) + pseudo, p, words, false);
    }
  }

  // 4. Contrast: words 4.5:1 (3:1 when large), icons 3:1, on what they are drawn on.
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT, { acceptNode: (n) => (n.textContent.trim() ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_REJECT) });
  const textEls = new Set();
  for (let n = walker.nextNode(); n; n = walker.nextNode()) if (n.parentElement) textEls.add(n.parentElement);
  for (const el of textEls) {
    if (el.closest('svg, .sr, .wmk, option, select, script, style, [data-contrast-skip]') || disabled(el) || !vis(el)) continue;
    const r = el.getBoundingClientRect();
    if (!inView(r, el)) continue;
    // Drawn at all: an ancestor at opacity 0 (a row's hover-revealed control at rest) paints nothing to measure, and
    // its words would read as their own ground (1:1). Any opacity above 0 is measured, faded as it is drawn.
    const f = fade(el);
    if (f === 0) continue;
    const s = getComputedStyle(el);
    const g = groundOf(el);
    if (!g) continue;
    const c = rgba(s.color);
    const text = over([c[0], c[1], c[2], c[3] * f], g);
    const size = parseFloat(s.fontSize), bold = parseInt(s.fontWeight, 10) >= 700;
    const need = size >= 24 || (size >= 18.66 && bold) ? 3 : 4.5;
    const got = ratio(text, g);
    if (got + 0.005 < need) say('contrast', labelOf(el) + ' text is ' + got.toFixed(2) + ':1 (needs ' + need + ':1)');
  }
  for (const el of document.querySelectorAll('svg.ic')) {
    if (brand(el) || disabled(el) || !vis(el) || el.closest('.sr, [data-contrast-skip]')) continue;
    const r = el.getBoundingClientRect();
    if (!inView(r, el)) continue;
    const f = fade(el);
    if (f === 0) continue;
    let g = groundOf(el.parentElement || el);
    if (!g) continue;
    // An option's tick is drawn on its mark's own disc (.aop-m::before, asks-fixes.css), not on the row under the mark.
    const mark = el.parentElement && el.parentElement.matches('.aop-o > input ~ .aop-m') ? rgba(getComputedStyle(el.parentElement, '::before').backgroundColor) : null;
    if (mark && mark[3] > 0) g = over(mark, g);
    const c = rgba(getComputedStyle(el).color);
    const icon = over([c[0], c[1], c[2], c[3] * f], g);
    const got = ratio(icon, g);
    if (got + 0.005 < 3) say('contrast', labelOf(el.closest('button, a, [role]') || el) + ' icon is ' + got.toFixed(2) + ':1 (needs 3:1)');
  }

  // 5. Finger targets: 44px each way (38px for a segmented control's parts), the area that takes the tap.
  if (FINGER) {
    // The box a link's stretched ::after fills, when something between the two clips the link itself; else null.
    const stretchedPast = (el) => {
      if (!el.matches('a[href]') || getComputedStyle(el).position !== 'static') return null;
      const a = getComputedStyle(el, '::after');
      if (a.content === 'none' || a.position !== 'absolute' || [a.top, a.right, a.bottom, a.left].some((v) => v !== '0px')) return null;
      let clips = false;
      for (let e = el.parentElement; e && e !== document.body; e = e.parentElement) {
        const s = getComputedStyle(e);
        if (s.position !== 'static') return clips ? e : null;
        if (s.overflowX !== 'visible' || s.overflowY !== 'visible') clips = true;
      }
      return null;
    };
    const sel = 'button, a[href], select, summary, input:not([type=hidden]), [role=button], [role=switch], [role=tab], [role=menuitem], [role=radio], [role=checkbox], [data-slot=segmented-control-item]';
    for (const el of document.querySelectorAll(sel)) {
      if (!vis(el) || disabled(el) || el.closest('.sr')) continue;
      // An inline link in running text is exempt (WCAG 2.5.8); a field's bare input is measured by its pill. A board
      // message's #channel mention (\`a.ab-chl\`, Row.tsx \`Words\`) is such a link wherever its words are drawn.
      if (el.matches('a') && getComputedStyle(el).display === 'inline' && (el.closest('p, .md, .pz-w') || el.matches('a.ab-chl'))) continue;
      // A link whose press is its whole row's (an absolute ::after laid over the row) inside a clipped name: the clip is
      // not the ::after's, whose box is the row, so the row is what is measured, and the link is what must take the tap.
      const row = stretchedPast(el);
      const t = row || (el.matches('input, textarea') ? el.closest('.fld, .comp, label') || el : el);
      const r = t.getBoundingClientRect();
      if (row && inView(r, row) && wholeIn(row, r)) {
        const x = el.getBoundingClientRect().left + 4;
        for (const y of [r.top + 2, r.top + r.height / 2, r.bottom - 2]) {
          const h = tapAt(x, y);
          if (h !== el && !el.contains(h)) { say('touch-target', labelOf(el) + ' does not take a press on its row at ' + Math.round(y - r.top) + 'px of ' + Math.round(r.height) + (h ? '; ' + labelOf(h) + ' does' : '')); break; }
        }
      }
      // Measured only when the whole of it can be seen (a scroller's walk brings each one fully in view).
      if (!inView(r, t) || !wholeIn(t, r)) continue;
      const seg = el.matches('[data-slot=segmented-control-item], .seg *');
      const need = seg ? 38 : 44;
      // The tap area may reach past the box (negative margins, a ::before): probe it at the floor's distance.
      const cxp = r.left + r.width / 2, cyp = r.top + r.height / 2;
      // And only where that whole area can be seen: a row the walk leaves at a scroller's edge has its tap area cut by
      // the edge for that step only (the probe would land outside the scroller); the next step sees it whole.
      // One cut at every step it shows (a strip lower than the floor, a row at a scroller's end) is said by the walk.
      const area = { left: Math.min(r.left, cxp - need / 2), top: Math.min(r.top, cyp - need / 2), right: Math.max(r.right, cxp + need / 2), bottom: Math.max(r.bottom, cyp + need / 2) };
      // wholeIn lets the area pass an edge by 1px of rounding, never a probe: a point on a clip's right or bottom edge
      // is already past it, and what lies beyond would answer for the target. A side its box fills is not probed.
      const tall = r.height + 0.5 >= need, wide = r.width + 0.5 >= need, c = clipOf(t);
      const past = (!tall && cyp + need / 2 - 1 >= c.bottom) || (!wide && cxp + need / 2 - 1 >= c.right);
      if (past || !wholeIn(t, area)) {
        const k = cut(t, area);
        taps.cut.push({ key: keyOf(t), within: within(t), detail: labelOf(el) + ' has its tap area cut to ' + Math.round(Math.min(k.right - k.left, need)) + 'x' + Math.round(Math.min(k.bottom - k.top, need)) + 'px at every scroll step (needs ' + need + 'x' + need + ' on screen)' });
        continue;
      }
      taps.measured.push(keyOf(t));
      // Only the target itself (or what it holds, or its own ::before) takes the tap: a padded ancestor does not.
      // What took a probe that missed, when it is not one of the target's own ancestors: something drawn over the tap
      // area (a later positioned box, an overlay) rather than the area simply ending at the target's edge. Said with
      // the finding, so a target that a cover takes now and then names its cover.
      let over = null;
      const hits = (x, y) => { const h = tapAt(x, y); const ok = !!h && (h === t || t.contains(h)); if (!ok && h && !over && !h.contains(t)) over = labelOf(h); return ok; };
      const okH = tall || (hits(cxp, cyp - need / 2 + 1) && hits(cxp, cyp + need / 2 - 1));
      const okW = wide || (hits(cxp - need / 2 + 1, cyp) && hits(cxp + need / 2 - 1, cyp));
      if (!okH || !okW) say('touch-target', labelOf(el) + ' is ' + Math.round(r.width) + 'x' + Math.round(r.height) + 'px (needs ' + need + 'x' + need + ')' + (over ? '; its tap area is covered by ' + over : ''));
    }
  }

  // 6. The lockup: one drawing shown, the one for the ground's own tone (Ink's first, Paper's last), at least the brand's 120px, and
  // every gradient it paints with resolving inside that same drawing. Both drawings sit in the DOM at once, so a
  // shared or repeated id would paint the shown one with the hidden one's defs (or none). A sidebar header too narrow for
  // the lockup shows neither drawing and draws the buddy alone (its ::before, the brand's small cut), at least 16px; never
  // the buddy and a drawing at once.
  for (const w of document.querySelectorAll('.wmk')) {
    if (!vis(w)) continue;
    const svgs = [...w.querySelectorAll(':scope > svg')];
    const shownSvgs = svgs.filter((s) => getComputedStyle(s).display !== 'none');
    const mode = document.documentElement.dataset.ground === 'paper' ? 'paper' : 'ink';
    const buddy = getComputedStyle(w, '::before');
    if (buddy.content !== 'none' && shownSvgs.length > 0) { say('lockup', labelOf(w) + ' shows the buddy and a lockup drawing'); continue; }
    if (svgs.length === 2 && shownSvgs.length === 0 && buddy.content !== 'none') {
      if (!/^url\\(/.test(buddy.backgroundImage) || parseFloat(buddy.width) + 0.5 < 16) say('lockup', labelOf(w) + ' shows its buddy alone, ' + Math.round(parseFloat(buddy.width)) + 'px wide and drawn from ' + buddy.backgroundImage.slice(0, 24) + ' (needs a drawing, at least 16px)');
      continue;
    }
    if (svgs.length !== 2 || shownSvgs.length !== 1) { say('lockup', labelOf(w) + ' shows ' + shownSvgs.length + ' of ' + svgs.length + ' lockup drawings (needs 1 of 2)'); continue; }
    const s = shownSvgs[0];
    if (s !== (mode === 'paper' ? svgs[1] : svgs[0])) say('lockup', labelOf(w) + ' shows the ' + (mode === 'paper' ? 'Ink' : 'Paper') + ' drawing in ' + mode);
    const wd = s.getBoundingClientRect().width;
    if (wd + 0.5 < 120) say('lockup', labelOf(w) + ' is ' + Math.round(wd) + 'px wide (the brand minimum is 120)');
    for (const el of s.querySelectorAll('*')) {
      for (const at of ['fill', 'stroke', 'clip-path', 'mask', 'filter']) {
        const v = el.getAttribute(at) || '';
        const i = v.indexOf('url(#');
        if (i < 0) continue;
        const id = v.slice(i + 5, v.indexOf(')', i));
        const all = document.querySelectorAll('[id="' + id + '"]');
        if (all.length !== 1) say('lockup', labelOf(w) + ': id ' + id + ' is in the document ' + all.length + ' times');
        else if (!s.contains(all[0])) say('lockup', labelOf(w) + ': ' + at + ' url(#' + id + ') resolves outside the shown drawing');
      }
    }
  }
  return { issues, taps };
})()`;
// The floors written out in the page are the ones TARGET_MIN and SEG_TARGET_MIN say: a change to either that misses the
// page fails at once.
const FLOORS_SAME_AS = `const need = seg ? ${SEG_TARGET_MIN} : ${TARGET_MIN};`;
if (!FLOORS_EXPR(true).includes(FLOORS_SAME_AS)) throw new Error(`layout-lint: FLOORS_EXPR's floors are not TARGET_MIN/SEG_TARGET_MIN (${FLOORS_SAME_AS})`);

// The pointer is said, never left to the browser: headless Chrome's own changed under the lint (159 answered no
// pointer and nothing hovers, 160 a mouse), and with it which of the app's rules each pass measured. Which one each
// width gets is POINTER_POLICY's. A finger is touch emulation on a `mobile` page, so the page is `(any-hover: none)`
// and `(pointer: coarse)`: what a mouse reveals on hover and a finger is shown (a row's Copy ID) is drawn and held to
// the 44px floor; a thread's times are drawn too, read for contrast and overflow (a `<time>` is not a target); what the
// app hides from a finger by design stays hidden (a row's actions, for its swipe and a screen reader; a word's time).
// A mouse is openApp's `hover`, touch off, so a run measures the same rules on any Chrome: hover-revealed controls at
// rest as a mouse leaves them, never shown. Every call reads the pointer back, so one that did not take fails the run,
// never measures the wrong rules quietly.
const POINTER_EXPR = `['(any-hover: hover)', '(any-hover: none)', '(pointer: fine)', '(pointer: coarse)'].filter((q) => matchMedia(q).matches).join(' ')`;
const POINTER_MEDIA = { finger: "(any-hover: none) (pointer: coarse)", mouse: "(any-hover: hover) (pointer: fine)" };

async function setViewport(app, width, height, pointer) {
  const allowed = pointersAt(width);
  if (!allowed.length) throw new Error(`layout-lint: ${width} is not in POINTER_POLICY: say which pointer measures it`);
  if (pointer === undefined) {
    if (allowed.length > 1) throw new Error(`layout-lint: ${width} is measured with ${allowed.join(" and ")} (POINTER_POLICY): name the pass's pointer`);
    pointer = allowed[0];
  }
  if (!allowed.includes(pointer)) throw new Error(`layout-lint: ${width} is not measured with a ${pointer} (POINTER_POLICY: ${allowed.join(", ")})`);
  const finger = pointer === "finger";
  WHERE.viewport = `${width}x${height} ${pointer}`;
  await app.send("Emulation.setDeviceMetricsOverride", {
    width,
    height,
    deviceScaleFactor: 2,
    mobile: finger,
  });
  // Touch is turned off only on a tab that turned it on: on Chrome 151 the call alone drops the launch flags' mouse.
  if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  else if (TOUCHED) await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
  TOUCHED = finger || TOUCHED;
  await sleep(180);
  const want = POINTER_MEDIA[pointer];
  let got = await app.run(POINTER_EXPR);
  // Chrome 151 (headless, boat.dev): turning touch emulation off drops the launch flags' mouse with it, and the page
  // reads no pointer at all (`(any-hover: none) (hover: none) (pointer: none)`), off a finger or not; no CDP call says
  // a mouse again (`setEmulatedMedia` takes no hover or pointer). A fresh tab starts with the flags' mouse: the mouse
  // pass moves to one at the same address, with what its walk stood in on the page (pageScripts), read back as ever, so
  // one that does not take still fails the run.
  if (!finger && got !== want && app.renew) {
    await app.renew();
    TOUCHED = false;
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: false });
    await sleep(180);
    got = await app.run(POINTER_EXPR);
  }
  if (got !== want) throw new Error(`layout-lint: the pointer did not take at ${width}x${height}: ${got || "none"} (wanted ${want})`);
  POINTER = pointer;
  return got;
}

// Every check runs on what is on screen, so a view that scrolls is walked: each scroller (the document's included) is
// stepped through to its end and checked at every step, then put back. Issues seen at several steps are said once.
// Never a kit sheet's host (ui-sdk's scroll-snap sheet driver: a scroller snapping mandatory on y that holds the sheet
// marked data-driver="scroll-snap"; any other mandatory y snap, a carousel or a wheel, is walked as usual; a picker
// presented as a sheet on the phone): its scroll is the sheet's place, and walking it to its top is the swipe that
// dismisses the sheet (sheet-scroll-snap's onVisibility), so the picker the view is of closed under the audit and the
// next Escape reached the sheet below it (New project's icon picker, 390). What the sheet holds scrolls in its own
// scrollers, walked as any other.
export const SCROLLERS_EXPR = `(() => {
  const SHEET_DRIVER = '[data-driver="scroll-snap"]';
  for (const el of document.querySelectorAll('[data-lint-scroll]')) el.removeAttribute('data-lint-scroll');
  const out = [];
  const doc = document.scrollingElement || document.documentElement;
  for (const el of [doc, ...document.querySelectorAll('body *')]) {
    const isDoc = el === doc;
    const s = getComputedStyle(el);
    if (!isDoc && !/(auto|scroll)/.test(s.overflowY)) continue;
    if (!isDoc && s.scrollSnapType.indexOf('y mandatory') === 0 && (el.matches(SHEET_DRIVER) || el.querySelector(SHEET_DRIVER))) continue;
    const max = el.scrollHeight - el.clientHeight;
    if (max < 8) continue;
    if (!isDoc) {
      const r = el.getBoundingClientRect();
      if (r.width < 40 || r.height < 40 || s.visibility === 'hidden' || r.bottom <= 0 || r.top >= innerHeight) continue;
      if (el.closest('[inert], .sr')) continue;
    }
    const i = out.length;
    el.setAttribute('data-lint-scroll', String(i));
    out.push({ i, max, step: Math.max(120, Math.floor(Math.min(el.clientHeight, innerHeight) * 0.8)), top: el.scrollTop });
  }
  return out;
})()`;
const scrollTo = (i, top) =>
  `(() => { const el = document.querySelector('[data-lint-scroll="${i}"]'); if (el) el.scrollTo({ top: ${top}, behavior: 'instant' }); return !!el; })()`;
const MAX_STEPS = 24;
/**
 * What the walk found, as an array, with `cover` (the spacing rule's preconditions met), `unsettled` (its findings seen
 * only in reads taken past settleAnimations' 3s bound), `readUnsettled` (whether any read that stood was) and
 * `afterUnsettled` (whether the view is still moving as the walk leaves it). `initialUnsettled`: the caller's own settle
 * gave up at the bound, which is the first read's state unless the walk settles the view again before it.
 */
async function acrossScroll(app, finger, initialUnsettled = false) {
  const all = [];
  /** Each finding's place in `all`, by what makes it the same one. */
  const seen = new Map();
  const unsettled = new Set();
  let readUnsettled = false;
  // Targets measured at some step, and the first word on those whose tap area a clip cut (from a read at rest, if any).
  const measured = new Set();
  const cut = new Map();
  // The spacing rule's preconditions met at any step (UUX_EXPR's window.__lintUuxCover).
  const cover = new Set();
  const take = (list, moving) => {
    for (const it of list) {
      // A dot's place moves as the view scrolls; it is the same dot. A UUX finding is the same by its key, whatever
      // each step measured. Never by UNSETTLED, which auditView adds: one fault read moving and at rest is one finding.
      const k = it.key ? `${it.rule}|key|${it.key}` : it.rule + "|" + String(it.detail).replace(/ at -?\d+,-?\d+/, "");
      const at = seen.get(k);
      if (at === undefined) {
        seen.set(k, all.length);
        all.push(it);
        if (moving) unsettled.add(it);
      } else if (!moving && unsettled.delete(all[at])) {
        // Said from a moving read, and there at rest too: a real fault, said as it was measured at rest.
        all[at] = it;
      }
    }
  };
  /** One step read; `stepUnsettled`: its settle gave up at the bound. Whether the read that stood was not at rest. */
  const once = async (stepUnsettled) => {
    let audit, floors, uux, cov;
    let moving = stepUnsettled;
    // Read at rest: a read that an animation or a transition started under (MOVES_EXPR) is taken again once settled.
    for (let tries = 0, capped = false; ; tries++) {
      const before = await app.run(MOVES_EXPR);
      audit = await app.run(AUDIT_EXPR);
      floors = await app.run(FLOORS_EXPR(finger));
      uux = await app.run(UUX_EXPR);
      cov = await app.run("window.__lintUuxCover || null");
      const after = await app.run(MOVES_EXPR);
      if (capped || tries >= MOVED_REREADS || (!after?.running && after?.n === before?.n)) break;
      // An animation that outlasts settleAnimations' 3s bound (false) outlasts the next tries too: another read is no
      // stiller, only 3s more each. One read more, taken past the bound, stands: never the read from before it, which
      // a short transition overlapping the long animation may have moved under.
      // The next read is what this settle left: at rest, though the one before was not, or past the bound.
      moving = (await settleAnimations(app)) === false;
      if (moving) capped = true;
    }
    if (moving) readUnsettled = true;
    for (const [k, met] of Object.entries(cov ?? {})) if (met) cover.add(k);
    take([...audit, ...floors.issues, ...uux], moving);
    for (const k of floors.taps.measured) measured.add(k);
    for (const c of floors.taps.cut) if (!cut.has(c.key) || (cut.get(c.key).moving && !moving)) cut.set(c.key, { detail: c.detail, moving });
    return moving;
  };
  // Every step is read at rest (settleAnimations), not 60ms after its scroll: a scroll can mount what fades in (the
  // offline bar SyncChromeHost fixes to the foot once the header scrolls away, animated in over .2s), and read mid-fade
  // its words were 2.37:1 on Inbox + update + offline [834x1112 finger paper].
  // From the top, whatever scroll a view was left at: every scroller is measured at 0 first, then stepped down from
  // there, so the steps are the same on every run. The settings dialog keeps one scroller for all its parts, and a
  // part inherits the scroll the one before left (an item's page closing focuses its row and scrolls to it): Places
  // opened 20px down at 640 and 1024 in one pass and 26px down in another, never at its top, so the Hub's info mark
  // sat on the scroller's edge (its tap area cut at every step, said) or just past it (not measured, not said), and
  // button.inf came and went from the tablet debt run by run. Each scroller is put back once the walk is done.
  const scrollers = await app.run(SCROLLERS_EXPR);
  /** Whether the view is not at rest at its top: the walk's own settle where it scrolled there, else the caller's. */
  const atTop = async () => {
    let moved = false;
    for (const sc of scrollers) if ((await app.run(`document.querySelector('[data-lint-scroll="${sc.i}"]')?.scrollTop ?? 0`)) > 0) moved = (await app.run(scrollTo(sc.i, 0))) || moved;
    if (!moved) return initialUnsettled;
    await sleep(60);
    return (await settleAnimations(app)) === false;
  };
  let afterUnsettled = await once(await atTop());
  for (const sc of scrollers) {
    let steps = 0;
    for (let top = sc.step; steps < MAX_STEPS; top += sc.step) {
      const at = Math.min(top, sc.max);
      if (!(await app.run(scrollTo(sc.i, at)))) break;
      await sleep(60);
      await once((await settleAnimations(app)) === false);
      steps++;
      if (at >= sc.max) break;
    }
    await app.run(scrollTo(sc.i, 0));
  }
  for (const sc of scrollers) if (sc.top > 0) await app.run(scrollTo(sc.i, sc.top));
  if (scrollers.length) {
    await sleep(60);
    afterUnsettled = (await settleAnimations(app)) === false;
  }
  // Cut at every step it showed, never once measured whole: its tap area is never all on screen.
  for (const [k, { detail, moving }] of cut) if (!measured.has(k)) take([{ rule: "touch-target", detail }], moving);
  return Object.assign(all, { cover, unsettled, readUnsettled, afterUnsettled });
}
// How many audited views met each of uux-spacing-rhythm's preconditions, said every run (uuxDebt).
const UUX_COVER = { "settled-gap": 0, "pin-rule": 0, "open-fold": 0 };

let MODE = "ink";
// Where the walk is, for a run that fails part way (main's catch): the viewport set last, the view audited last, and
// whether that view's first settle gave up at its 3s bound (`unsettled`): auditView says so only once a view is read, and
// a page that stalls may fail before that.
const WHERE = { viewport: null, view: null, since: 0, unsettled: false };
/** Where the walk was when it failed, in a line. */
export function failedAt() {
  const ago = WHERE.since ? ` (${Math.round((Date.now() - WHERE.since) / 1000)}s before it failed)` : "";
  return `layout-lint: failed in mode ${MODE} at viewport ${WHERE.viewport ?? "(none set)"}; the view audited last: ${WHERE.view ?? "(none yet)"}${ago}${WHERE.unsettled ? ", not at rest after 3s before its first read" : ""}`;
}

// ------------------------------------------------------------------ where a step landed
// A step that clicks a row or goes to an address can land somewhere else (a retired button that no longer exists, a
// row folded out of sight, a page that never drew), and the audit after it would then measure, and its shot show, the
// screen it was left on under the name of the one it meant: "Queue" was the Inbox for weeks, and its debt was the
// Inbox's. So every audited view says where it must be (`want`): `hash`, the address it is at (a RegExp, or its
// source); `el`, a selector for a landmark the screen draws, shown (a box, not display: none, not hidden); `text`, a
// pattern its words match, where the selector alone could be another screen's. A view not there within `ms` (10s) is a
// `missing-view` finding saying what was wanted and what was found, and is neither audited nor shot (an earlier run's
// shot under its name is removed too), so a wrong screen can never be measured or captured as the right one.
const patternOf = (p) => (p instanceof RegExp ? { source: p.source, flags: p.flags } : { source: String(p), flags: "" });
/** The expression a page answers `want` with: `{ hash, route, landmark, drawn }` (`drawn`: how many match `el` at all). */
export function landingExpr(want) {
  if (!want || want.hash == null || typeof want.el !== "string" || !want.el.trim()) throw new Error(`layout-lint: a landing names its address (hash) and a landmark (el): ${JSON.stringify(want)}`);
  const hash = patternOf(want.hash);
  const text = want.text == null ? null : patternOf(want.text);
  return `(() => {
  const hash = location.hash;
  const route = new RegExp(${JSON.stringify(hash.source)}, ${JSON.stringify(hash.flags)}).test(hash);
  const shown = (e) => { const r = e.getBoundingClientRect(), s = getComputedStyle(e); return r.width > 0 && r.height > 0 && s.display !== 'none' && s.visibility !== 'hidden'; };
  const all = [...document.querySelectorAll(${JSON.stringify(want.el)})];
  const words = ${text ? `new RegExp(${JSON.stringify(text.source)}, ${JSON.stringify(text.flags)})` : "null"};
  const landmark = all.some((e) => shown(e) && (!words || words.test((e.textContent || '').trim())));
  return { hash, route, landmark, drawn: all.length };
})()`;
}
/** What `want` asks for, in words, for a finding. */
export const landingWords = (want) => `${patternOf(want.hash).source} with ${want.el}${want.text == null ? "" : ` saying ${patternOf(want.text).source}`}`;
/**
 * Whether the page is where `want` says (landingExpr), asked until it is or `ms` pass. Not there: a `missing-view`
 * finding for `view`, naming what was wanted and what was there, and false.
 */
export async function landed(app, want, view, findings, { ms = want?.ms ?? 10_000, every = 100 } = {}) {
  const expr = landingExpr(want);
  const end = Date.now() + ms;
  let got = null;
  for (;;) {
    got = await app.run(expr).catch((e) => (e?.exceptionDetails ? { threw: threwWords(e.exceptionDetails) } : { error: String(e?.message ?? e).split("\n")[0].slice(0, 200) }));
    if (got?.route && got?.landmark) return true;
    if (Date.now() >= end) break;
    await sleep(every);
  }
  const at = got?.threw ? `the landing threw (${got.threw})` : got?.error ? `the page did not answer (${got.error})` : `at ${JSON.stringify(got?.hash ?? null)}, ${got?.route ? "the address right" : "the address wrong"}, ${got?.landmark ? "the landmark shown" : got?.drawn ? `the landmark drawn ${got.drawn}x but not shown or not saying it` : "no landmark"}`;
  findings.push({ view, rule: "missing-view", detail: `not on the view it names (wanted ${landingWords(want)}; ${at}): not audited, no shot` });
  return false;
}
/** A page exception (CDP `exceptionDetails`) in words: its first line, the exception's own where it has one. */
const threwWords = (d) => String(d?.exception?.description ?? d?.exception?.value ?? d?.text ?? "an exception").split("\n")[0].slice(0, 200);
/** An earlier run's shots under these names (this mode's), removed: a view not reached this run is never shot. */
export function dropShots(...shotNames) {
  if (!shotsDir) return;
  for (const s of shotNames) if (s) rmSync(join(shotsDir, `${MODE}-${s}.png`), { force: true });
}
/**
 * Every shot an earlier run left for `mode` (`<mode>-<prefix>*.png`), removed as a walk starts that mode: a view
 * this run does not reach, by any skip (an area that never opened and the pages under it, a step that threw), is
 * never left in a reused --shots folder as if it had been shot. `prefix`: only the views that walk takes (Wave B's
 * `10b-int-` alone, so --wave-b-only keeps the rest of the walk's shots).
 */
export function clearModeShots(mode, prefix = "") {
  if (!shotsDir || !existsSync(shotsDir)) return;
  const head = `${mode}-${prefix}`;
  for (const f of readdirSync(shotsDir)) if (f.startsWith(head) && f.endsWith(".png")) rmSync(join(shotsDir, f), { force: true });
}
/**
 * A view the walk could not reach before auditing it (a row that never opened, a page that never drew): a
 * `missing-view` finding for `view` saying why, and the shots it (and any view the walk then skips) would have taken
 * removed (dropShots), as auditView does for a landing that fails. 0, as auditView's count of what it found.
 */
export function missingView(findings, view, detail, ...shotNames) {
  findings.push({ view, rule: "missing-view", detail });
  dropShots(...shotNames);
  return 0;
}
/** For the tests: where auditView writes its shots (null: none). */
export function lintShotsTo(dir) {
  shotsDir = dir;
}

/**
 * The view on screen measured as `name` at `vpLabel`, and shot as `shotName`, once it is where `want` says (landed):
 * never otherwise. Every call names its landing; one that does not is a mistake in the lint and stops it. `after`: a
 * view's own checks (`async (view) => findings`, `view` its label), run only once it has landed, so they never read a
 * wrong screen as it.
 */
export async function auditView(app, name, vpLabel, findings, shotName, want, { after } = {}) {
  if (!want) throw new Error(`layout-lint: auditView("${name}") names no landing (want: its address and a landmark), so a wrong screen could be measured as it`);
  WHERE.view = `${name} [${vpLabel} ${MODE}]`;
  WHERE.since = Date.now();
  WHERE.unsettled = false;
  if (!(await landed(app, want, `${name} [${vpLabel} ${MODE}]`, findings))) {
    dropShots(shotName);
    return 0;
  }
  await sleep(200);
  // At rest: a drawer or sheet still fading in reads as text on its own background (settleAnimations). Not at rest at the
  // 3s bound: said once for the view, and on what was read so (UNSETTLED), so a page that stalls is not taken for a
  // contrast fault (New project's Create was, STILL_CAPSULES): each layout, floor and UUX finding by the read it stands
  // on, never this first settle alone (acrossScroll), and `after`'s findings where the view the walk left was still
  // moving. The copy and glossary floors read words alone, the same mid-animation, so theirs never carry it.
  const initialUnsettled = (await settleAnimations(app)) === false;
  WHERE.unsettled = initialUnsettled;
  const issues = await acrossScroll(app, POINTER === "finger", initialUnsettled);
  if (issues.readUnsettled || issues.afterUnsettled) console.log(`layout-lint: ${WHERE.view} was not at rest after 3s: read as it was`);
  for (const k of issues.cover ?? []) UUX_COVER[k] = (UUX_COVER[k] ?? 0) + 1;
  // What the UUX baseline keys a finding by: the width (a paired width's two pointers are one) and the view's name.
  const uux = { width: Number.parseInt(vpLabel, 10), view: name };
  vpLabel = `${vpLabel} ${MODE}`;
  if (shotName) shotName = `${MODE}-${shotName}`;
  if (shotsDir && shotName) {
    await app.shot(join(shotsDir, `${shotName}.png`));
  }
  for (const issue of issues) {
    findings.push({ view: `${name} [${vpLabel}]`, ...issue, ...(issues.unsettled.has(issue) ? { detail: issue.detail + UNSETTLED } : {}), ...(issue.key ? { uux } : {}) });
  }
  // The copy floor, on whatever is drawn: no mid-dot, no Held by, no Ink or Paper for a theme, no Program
  // for a harness, no Default badge. System's "Default model" line (owner, 30 Nov) is the one Default that stays.
  // A licence's own text is its writer's (the GPL's "the Program"), given to the letter.
  for (const bad of await app.run(COPY_FLOOR)) findings.push({ view: `${name} [${vpLabel}]`, rule: "copy-floor", detail: bad });
  // The trails: their targets, their line, their edge, and no back glyph in a header.
  for (const t of await app.run(CRUMBS_EXPR(POINTER === "finger"))) findings.push({ view: `${name} [${vpLabel}]`, ...t });
  // The locked glossary (UUX, held against UUX_DEBT): no retired name drawn anywhere on the view.
  for (const g of await app.run(GLOSSARY_FLOOR)) findings.push({ view: `${name} [${vpLabel}]`, ...g, uux });
  if (after) {
    for (const f of await after(`${name} [${vpLabel}]`)) findings.push(issues.afterUnsettled && f.detail && typeof f.detail === "string" && !f.detail.endsWith(UNSETTLED) ? { ...f, detail: f.detail + UNSETTLED } : f);
  }
  return issues.length;
}

// Landings the walk shares (auditView's `want`). An address's words are matched whole (`exactly`); a project's or a
// thread's id escaped (`reEsc`).
const reEsc = (s) => String(s).replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
const exactly = (s) => new RegExp(`^${reEsc(s)}$`);
/** A project's address, its screen's part after it (`p/<id>/<rest>`); any project's when `project` is null. */
const inProject = (project, rest = "") => new RegExp(`^#/p/${project ? reEsc(encodeURIComponent(project)) : "[^/]+"}${rest}`);
const AT = {
  // Home: its threads beside the sidebar; on a phone, the column (Home is its root screen there).
  home: { hash: /^#\/?$/, el: ".app:not(.phn) .home-th, .app.phn > .col" },
  inbox: { hash: /^#\/inbox$/, el: ".main.akn" },
  /** Inbox History, its list read: a row drawn, never the bars it waits behind. */
  history: { hash: /^#\/inbox\/history$/, el: ".main.ih .ih-row" },
  queue: { hash: /^#\/queue$/, el: ".main.s10h h1", text: /^Queue$/ },
  usage: { hash: /^#\/usage(\/|$)/, el: ".uu .uu-num", text: /\$[0-9,]+/ },
  /** One ask open on its own (`#/inbox/<ask>`, or the older `#/needs/<ask>`). */
  ask: (id) => ({ hash: new RegExp(`^#/(inbox|needs)/${reEsc(encodeURIComponent(id))}$`), el: `.main.akv[data-ask=${JSON.stringify(id)}]` }),
  /** A Settings page (`#/settings/<path>`) by the title its bar says. */
  settings: (title, path = "") => ({ hash: new RegExp(`^#/settings/${path}`), el: ".us-page #us-t", text: exactly(title) }),
  /** A thread open (`#/t/<id>`, in a project or not). */
  thread: (id) => ({ hash: new RegExp(`^#/(p/[^/]+/)?t/${reEsc(encodeURIComponent(id))}(/|$)`), el: ".th" }),
};
// The banner a newer app puts up (`showUpdate`), in the top-right toast deck.
const UPDATE_BANNER = ".u-toast-item:not([data-leaving]) .u-toast-card[data-update]";

// An ask's row in the Inbox, by its title's words: a button holding the ask's id (`data-ask`).
const ASK_ROW = (title) => `[...document.querySelectorAll('.main.akn button.ar[data-ask]')].find((b) => (b.querySelector('.pal-t')?.textContent ?? '').includes(${JSON.stringify(title)}))`;
/**
 * Opens an ask from its row in the Inbox, as the member does. A busy Inbox (--realistic) folds a group, or shows its
 * first rows and "Show N more" (`button.lk.sa.num`): when the row is not drawn, every folded group is opened and every
 * Show more pressed first (`unfolded` says so). `id`: the ask the row opened, or null with the titles that were there.
 */
async function openAskRow(app, title) {
  const drawn = () => app.until(`!!${ASK_ROW(title)}`, 3_000).then(() => true, () => false);
  let unfolded = false;
  if (!(await drawn())) {
    unfolded = (await app.run(`(() => { let n = 0; for (const b of document.querySelectorAll('.main.akn section.gp > h2 > button.fw[aria-expanded="false"]')) (b.click(), n++); return n; })()`)) > 0;
    await sleep(150);
    unfolded = (await app.run(`(() => { let n = 0; for (const b of document.querySelectorAll('.main.akn button.lk.sa.num')) (b.click(), n++); return n; })()`)) > 0 || unfolded;
    await drawn();
  }
  const id = await app.run(`(() => { const b = ${ASK_ROW(title)}; if (!b) return null; b.scrollIntoView({ block: 'center' }); b.click(); return b.dataset.ask || null; })()`);
  const titles = id ? null : await app.run(`[...document.querySelectorAll('.main.akn button.ar[data-ask] .pal-t')].map((t) => t.textContent.trim()).slice(0, 20)`);
  return { id, unfolded, titles };
}
/**
 * Up to the Inbox from an open ask: by its trail (beside the Inbox's list it has none, and closes), or the Inbox's
 * address where neither leads there.
 */
async function backToInbox(app) {
  await app.run(`([...document.querySelectorAll('.main.akv nav.u-cr a.u-cr-a')].find((a) => a.textContent.trim() === 'Inbox') ?? document.querySelector('.main.akv .akv-nav > .akv-x'))?.click()`);
  if (!(await app.until(`location.hash === '#/inbox' && !!document.querySelector('.main.akn')`, 5_000).then(() => true, () => false))) await app.run(`window.__pill.go({ project: null, screen: { kind: "needs" } })`);
  await sleep(200);
}

/** Where a mid-dot may part two facts of a row's metadata (design-system-and-ux §1, dec_01MAKQ0SYQGXTGWN81XQRSBY6R): what
 *  tells a place to start a terminal from another (its pill, its line in the grouped menu), and a phone's row of a
 *  provider's sandboxes; and in low-bandwidth mode (wiki design/low-bandwidth-mode §4, §5) Health's row, its mode and the
 *  line's figure, and a held picture's tile, its dimensions and its size.
 *  Named one by one, so one anywhere else, or one that parts nothing, is still a finding.
 *  A past sessions' row in the setup guide has them too (wiki design/onboarding-memory-import), drawn after each fact
 *  as text of its own, so COPY_FLOOR takes `.ofl-fact` by itself; Settings' same rows never have one. */
const DOTTED_FACTS = ".tm-start-q, .u-menu-gp .u-menu-s, .sbxl .us-rows .us-row-s, .sbxl .us-rows .us-row-v, [data-low-bandwidth] > .v, .limg-err[data-spared] .limg-err-s";

/**
 * The trails on screen (kit/Crumbs.tsx; wiki ux/structured-breadcrumbs), each finding `{ rule, detail }`, never known debt:
 * - `crumb-target`: a crumb and `…` are 44 by 44 under a finger, 24 high with a mouse;
 * - `crumb-line`: one line, inside its header, over none of its controls nor its title;
 * - `crumb-edge`: a trail over its title starts where the title's first letter does (0.5px), and the ground under a crumb
 *   (6px past its words) stays 8px inside the pane;
 * - `crumb-title`: the title a trail stands beside or over keeps 72px, or all of its words where they are shorter ("Wiki"
 *   is never "W…"); a file's name, its stem;
 * - `crumb-current`: the title a trail leads to says it is the page the reader is on (`aria-current="page"`; in Files' path
 *   bar the last item), one for each trail, and no heading says so without one;
 * - `header-back`: no header, bar or file bar draws a back glyph, the sprite's, a plain arrow the same way, or the boards'
 *   own (a file bar's Previous file, a revision's way back, a shape's step, a Quick review's previous ask and the setup
 *   guide's previous step are none).
 */
export const CRUMBS_EXPR = (finger) => `(() => {
  const out = [];
  const bad = (rule, detail) => out.push({ rule, detail });
  const box = (e) => e.getBoundingClientRect();
  const drawn = (e) => { const r = box(e); return r.width > 0 && r.height > 0 && getComputedStyle(e).visibility !== 'hidden' && !e.closest('[inert]'); };
  // A title's words as drawn: never those for a screen reader alone (\`.sr\`), clipped to a dot somewhere beside them.
  const text = (e) => {
    const all = [];
    const walk = document.createTreeWalker(e, NodeFilter.SHOW_TEXT);
    for (let t = walk.nextNode(); t; t = walk.nextNode()) {
      if (!t.textContent.trim() || t.parentElement.closest('.sr')) continue;
      const g = document.createRange();
      g.selectNodeContents(t);
      all.push(g.getBoundingClientRect());
    }
    if (!all.length) return box(e);
    const at = (f, k) => f(...all.map((r) => r[k]));
    return { left: at(Math.min, 'left'), top: at(Math.min, 'top'), right: at(Math.max, 'right'), bottom: at(Math.max, 'bottom') };
  };
  const px = (n) => String(Math.round(n * 10) / 10);
  const HEAD = 'header, [data-trail-host], .mh, .akv-nav, .dlv-bar, .u-sheet-h';
  for (const nav of document.querySelectorAll('nav.u-cr')) {
    if (!drawn(nav)) continue;
    // A trail with a row of its own over a head that is no \`<header>\` (an outcome's \`.mh\`): that head, never the whole pane.
    const next = nav.nextElementSibling;
    const head = nav.closest('header, [data-trail-host]') ?? (next && next.matches('.mh') ? next : nav.parentElement);
    const items = [...nav.querySelectorAll('.u-cr-a')].filter(drawn);
    const n = box(nav), h = box(head);
    const rtl = getComputedStyle(nav).direction === 'rtl';
    const says = (e) => JSON.stringify(e.textContent.trim().slice(0, 40));
    for (const e of items) {
      const r = box(e);
      if (${finger ? "r.width < 43.5 || r.height < 43.5" : "r.height < 23.5"}) bad('crumb-target', says(e) + ' is ' + px(r.width) + 'x' + px(r.height) + ' (needs ${finger ? "44x44" : "24 high"})');
      if (Math.abs(r.top - box(items[0]).top) > 1) bad('crumb-line', says(e) + ' stands on another line than the first');
      const ground = box(e.querySelector('.u-cr-g') ?? e);
      // (What is drawn: \`…\` first in the row has a finger's target reaching back over the gutter.)
      if (ground.left < h.left - 0.5 || ground.right > h.right + 0.5 || (rtl ? r.left < h.left - 0.5 : r.right > h.right + 0.5)) bad('crumb-line', says(e) + ' runs out of its header');
      const pane = box(nav.closest('.main, .th, .dlv, .u-sheet, .app') ?? document.body);
      if (ground.left - 6 < pane.left + 7.5 || ground.right + 6 > pane.right - 7.5) bad('crumb-edge', 'the ground under ' + says(e) + ' comes within 8px of the pane');
    }
    const title = [...head.querySelectorAll('h1, h2')].find(drawn) ?? (nav.dataset.shape === 'stacked' ? [...(nav.closest('.main, .th') ?? head).querySelectorAll('#wk-dt, #wk-ovt, h1')].find((e) => drawn(e) && box(e).top >= n.top) : null);
    // Its own title alone: the nearest one marked, and the nearest heading there is.
    const leaf = nav.querySelector('.u-cr-leaf');
    let near = head;
    while (near && !near.querySelector('h1, h2') && !near.matches('.main, .th, .wk-read, .dlv, [role=dialog], body')) near = near.parentElement;
    const named = title ?? (near ? near.querySelector('h1, h2') : null);
    if (leaf ? !leaf.querySelector('[aria-current=page]') : !named || named.getAttribute('aria-current') !== 'page') bad('crumb-current', (named ? says(named) : 'no title') + ' is not said to be the page its trail leads to');
    // (A stem drawn in line with its extension is cut by the title's own box.)
    const stem = title && title.querySelector('.dlv-title-stem');
    const name = stem && getComputedStyle(stem).display !== 'inline' ? stem : title;
    // (One a pixel wide is for a screen reader alone.)
    if (name && box(name).width > 2 && name.scrollWidth > name.clientWidth + 1 && box(name).width < 71.5) bad('crumb-title', says(title) + ' is cut to ' + px(box(name).width) + 'px beside its trail');
    // (One squeezed to nothing is no title drawn: said by its own words.)
    const lost = [...head.querySelectorAll('h1, h2')].find((e) => e.getClientRects().length && box(e).width < 0.5 && e.textContent.trim() && !e.closest('.sr, [inert]'));
    if (lost) bad('crumb-title', says(lost) + ' is squeezed to nothing beside its trail');
    // (The row and what its targets reach over beside it.)
    const taps = { left: Math.min(n.left, ...items.map((e) => box(e).left)), right: Math.max(n.right, ...items.map((e) => box(e).right)) };
    for (const e of head.querySelectorAll('button, a[href], [role=button], h1, h2')) {
      if (nav.contains(e) || !drawn(e) || e.classList.contains('sr')) continue;
      const r = e.matches('h1, h2') ? text(e) : box(e);
      if (Math.min(r.right, taps.right) - Math.max(r.left, taps.left) > 0.5 && Math.min(r.bottom, n.bottom) - Math.max(r.top, n.top) > 0.5) bad('crumb-line', 'the trail lies over ' + (e.getAttribute('aria-label') || says(e)));
    }
    if (nav.dataset.shape === 'stacked' && title && items.length) {
      const first = box(items[0].querySelector('.u-cr-g') ?? items[0]);
      const off = rtl ? first.right - text(title).right : text(title).left - first.left;
      if (Math.abs(off) > 0.5) bad('crumb-edge', 'the title starts ' + px(off) + 'px from its trail');
    }
  }
  for (const e of document.querySelectorAll(':is(h1, h2)[aria-current]')) {
    const by = e.closest('.dlv, .dlv-state-shell, .wk-read, .uap-host, .main, .th, .lns, [role=dialog]');
    if (drawn(e) && !(by && by.querySelector('nav.u-cr'))) bad('crumb-current', JSON.stringify(e.textContent.trim().slice(0, 40)) + ' is said to be current with no trail to it');
  }
  for (const use of document.querySelectorAll('use:is([href="#i-back"], [href="#bi-back"], [href="#i-arrow-l"]), svg[i="back"]')) {
    const at = use.closest('button, a, [role=button]') ?? use.closest('svg');
    if (!at || !drawn(at) || !at.closest(HEAD) || at.closest('.dlv-sibs, .rq-bar, .dlv-head-btn, .srw, .ofl-bar, [role=menu]')) continue;
    // The plain arrow is a step along what the bar is of, where it says so.
    if (use.matches('[href="#i-arrow-l"]') && /^(Previous|Move)\\b/.test(at.getAttribute('aria-label') || at.textContent.trim())) continue;
    bad('header-back', 'a header draws a back glyph: ' + (at.getAttribute('aria-label') || at.textContent.trim() || at.className));
  }
  return out;
})()`;

const COPY_FLOOR = String.raw`(() => {
  const root = document.querySelector('.bd') ?? document.body;
  const seen = [];
  const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  for (let t = walk.nextNode(); t; t = walk.nextNode()) {
    const el = t.parentElement;
    if (!el || el.closest('svg, script, style, .sr, [aria-hidden=true], .md, .msgs, pre, code, textarea, .lic-text, .lic-quote')) continue;
    if (el.closest('.ofl-fact') && t.textContent === ' \u00b7') continue;
    const s = el.closest('${DOTTED_FACTS}') ? t.textContent.replace(/(?<=\S) \u00b7 (?=[^\s\u00b7])/g, ' ') : t.textContent;
    // Appearance (the owner's scope, ask_01MAPVMH1QFZPNV7KHCJPX104B): Default is a choice's own name there (Density, Reading
    // width, the accent), and the list of areas says its mode and theme as one value (Dark, a mid-dot, Nord).
    if (el.closest('.ap-page') && s.trim() === 'Default') continue;
    if (el.matches('.us-root .us-row-v, .us-root .us-row-v *') && /^(Dark|Light|System) \u00b7 \S/.test(s.trim())) continue;
    for (const [re, what] of [[/\u00b7/, 'a mid-dot'], [/Held by/, 'Held by'], [/^\s*(Ink|Paper)\s*$/, 'Ink or Paper as a theme'], [/\bProgram\b/, 'Program for a harness'], [/^\s*\(?Default\)?\s*$|\(default\)/, 'a Default label']])
      if (re.test(s)) seen.push(what + ': ' + s.trim().slice(0, 80));
  }
  return [...new Set(seen)];
})()`;

// The UUX rules measured in the page (UUX_RULES, but the glossary: GLOSSARY_FLOOR), at each step of a view's scroll
// (acrossScroll). Each finding is { rule, key, detail }: `key` names the element (its tag and first classes, state
// classes left out) and, where it matters, the edge or the part, never a pixel count, so a fault keys the same on every
// run and the baseline can hold it; `detail` says what was measured. Kept out of AUDIT_EXPR and FLOORS_EXPR (see
// UUX_RULES).
export const UUX_EXPR = String.raw`(() => {
  const out = [];
  const said = new Set();
  const say = (rule, key, detail) => { const k = rule + '|' + key; if (said.has(k)) return; said.add(k); out.push({ rule, key, detail }); };
  // Hidden: by its own style or an ancestor's (display, visibility, opacity 0, clipped away whole for a screen reader, or kept
  // laid out and not drawn, content-visibility: hidden on what holds it).
  const hid = new Map();
  const hiddenUp = (el) => {
    if (!el || el === document.documentElement || el === document) return false;
    if (hid.has(el)) return hid.get(el);
    const s = getComputedStyle(el);
    const v = s.display === 'none' || s.visibility === 'hidden' || parseFloat(s.opacity) === 0 || /^inset\(50%(?:\s+50%){0,3}\)$/.test(s.clipPath) || (el.parentElement && getComputedStyle(el.parentElement).contentVisibility === 'hidden') || hiddenUp(el.parentElement);
    hid.set(el, v);
    return v;
  };
  const shown = (el) => el instanceof Element && !el.closest('.sr, [inert]') && !hiddenUp(el);
  const vis = (el) => { if (!shown(el)) return false; const r = el.getBoundingClientRect(); return r.width > 0.5 && r.height > 0.5; };
  // A class that says a state (open, current, dragging...) is left out of a key: the same element keys the same.
  const STATE = /^(on|off|open|opened|closed|in|out|up|down|cur|current|active|sel|selected|busy|dragging|drag|over|hover|focus|focused|now|live|bad|ok|done|err|error|wide|narrow|show|shown|hide|hidden|lifted|pending|loading|stale|dim|empty|full|is-.+|has-.+)$/;
  const keyOf = (el, n = 3) => {
    const cls = (el.getAttribute('class') || '').trim().split(/\s+/).filter((c) => c && !STATE.test(c)).slice(0, n);
    return el.tagName.toLowerCase() + cls.map((c) => '.' + c).join('');
  };
  const labelOf = (el) => {
    const t = (el.getAttribute('aria-label') || el.textContent || '').trim().replace(/\s+/g, ' ').slice(0, 40);
    return keyOf(el) + (t ? ' ("' + t + '")' : '');
  };
  const px = (v) => Math.round(v * 10) / 10;
  const W = document.documentElement.clientWidth || innerWidth;
  const H = document.documentElement.clientHeight || innerHeight;

  // 1. Legacy containers and tables on the UUX: .sec, .pls, .dk, .sdp boxes, and a <table> that is not one of the
  //    UUX's own. Not the classes' other uses: a button (.wk-btn.sec), a pulse's words (span.pls, .le-t.pls, .fsb .pls),
  //    the Desk's main (.main.dk), the dark lockup (.wmk .dk).
  const LEGACY = '.sec, .pls, .dk, .sdp';
  const notLegacy = (el) => el.matches('button') || (el.matches('.pls') && !el.matches('.sec, .dk, .sdp') && (el.matches('span, .le-t') || !!el.closest('.fsb'))) || (el.matches('.dk') && !el.matches('.sec, .pls, .sdp') && (el.matches('.main') || !!el.closest('.wmk')));
  const legacyBox = (el) => { for (let e = el && el.closest(LEGACY); e; e = e.parentElement && e.parentElement.closest(LEGACY)) if (!notLegacy(e)) return e; return null; };
  for (const el of document.querySelectorAll(LEGACY)) {
    if (notLegacy(el) || !vis(el)) continue;
    say('uux-legacy-container', keyOf(el), labelOf(el) + ' is a legacy container (.sec, .pls, .dk, .sdp) on a UUX screen');
  }
  const UUX_TABLE = '.us-table, .uu-t, .fx-t, .ags-tbl, .dlv-grid, .dlv-doc-table, .ab-lt, .fg, .md, .wk-doc, .pz-w, .vtbl, table[aria-label="Activity rhythm"]';
  for (const t of document.querySelectorAll('table')) {
    if (!vis(t)) continue;
    const inLegacy = legacyBox(t.parentElement);
    const legacy = t.matches('.ptb, .owtb, .acmp') || !!inLegacy || !t.closest(UUX_TABLE);
    if (legacy) say('uux-legacy-container', keyOf(t), labelOf(t) + ' is a legacy table' + (inLegacy ? ' inside ' + keyOf(inLegacy) : t.matches('.ptb, .owtb, .acmp') ? '' : ' (not one of the UUX tables)'));
  }

  // 2. Edge clearance: a composer, a dialog's or sheet's action button, or a painted card or block in the main pane, a
  //    dialog or a sheet stands at least 8px from the viewport's edges and from the sidebar or rail beside it. Full-bleed
  //    by design: the bars (.u-bar, the board's .ab-bar, .top, .upd, .uph, the offline bar .sy-off), the dock, an edge drawer (.pdr), a
  //    sheet's own frame, a backdrop, a resize handle, [data-full-bleed]. Up and down only where the whole of it is seen and its scroller is at
  //    that end (a card a scroll step leaves at the edge is not flush), and never for what sits within a .u-bar's own box
  //    (the bar sets its place up and down). A popup declared in a bar paints in the top layer, not the bar: ui-sdk
  //    renders every popup in place (Dialog, Menu, Select, Combobox, DatePicker, TriggerMenu, HoverCard, Tooltip), as
  //    [popover] when the browser has showPopover, so it and what is in it are measured. The roles and classes stay
  //    for the inline presentations, which carry no [popover].
  const FULL = '.u-dock, .sb-split, .u-scrim, .sy-off, [data-full-bleed]';
  const POPUP = '[popover], [role="dialog"], [role="alertdialog"], [role="menu"], .u-sheet, .u-menu, .ov';
  const FRAME = '.u-bar, .ab-bar, .top, .upd, .uph, .pdr, .ov, .u-scrim, .u-sheet, .u-page, [role="dialog"], [role="alertdialog"], .col, .rail, .main, .app, .bd, .pd, .pane';
  const clipOf = (el) => {
    let c = { left: 0, top: 0, right: W, bottom: H };
    for (let e = el.parentElement; e && e !== document.body && e !== document.documentElement; e = e.parentElement) {
      const s = getComputedStyle(e);
      if (s.overflowX === 'visible' && s.overflowY === 'visible' && s.contain.indexOf('paint') < 0) continue;
      const b = e.getBoundingClientRect();
      c = { left: Math.max(c.left, b.left), top: Math.max(c.top, b.top), right: Math.min(c.right, b.right), bottom: Math.min(c.bottom, b.bottom) };
    }
    return c;
  };
  const wholeIn = (el, r) => { const c = clipOf(el); return r.left >= c.left - 1 && r.top >= c.top - 1 && r.right <= c.right + 1 && r.bottom <= c.bottom + 1; };
  // Clipped to nothing: what holds it clips, and has no height (or width) of its own, so none of it is painted, whatever
  // its own box. The phone Terminal's key deck is made ahead of its opening in a slot of no height (terminal/Foot.tsx), and
  // is laid out there for two frames before content-visibility hides it. Only a clip that reaches it: none past a fixed box
  // or an open popover, and none of a static box for one placed absolutely. What is only scrolled or cut by a box that has
  // a size is measured.
  const clippedAway = (el) => {
    let pos = getComputedStyle(el).position;
    for (let e = el, up = el.parentElement; up && up !== document.body && up !== document.documentElement; e = up, up = up.parentElement) {
      if (pos === 'fixed' || e.matches(':popover-open, :modal')) return false;
      const s = getComputedStyle(up);
      if (pos === 'absolute' && s.position === 'static') continue;
      pos = s.position;
      if (s.display === 'contents' || s.display === 'inline') continue;
      const b = up.getBoundingClientRect(), paint = /paint|strict|content/.test(s.contain);
      if ((b.height <= 0.5 && (paint || s.overflowY !== 'visible')) || (b.width <= 0.5 && (paint || s.overflowX !== 'visible'))) return true;
    }
    return false;
  };
  // An ask's answer bar docked on its pane's foot, a secret's own bar or a notice's foot (asks-focus.css, Step 3 #24147): sticky, its foot corners square,
  // its foot on the ask pane's own foot to the pixel, and that foot the window's own (within 1px). There it is the
  // pane's bottom edge, not a card near it: at the end of a tall ask's scroll (or an ask that just fills its pane) it
  // stands 0px from the window's foot by design. Its bottom edge, and its sides too only when it runs the pane's
  // whole width (dockedWide, below); otherwise it is measured as any card: a bar a few pixels up (rows peeking under
  // it), one with round foot corners, one not sticky (but the phone's own, phoneFoot below), one outside an ask's own pane (a thread's script ask), or one flush on a pane that itself ends 1-7px short of the window's foot (the
  // bar then a card near the edge, #34348) is said; and nothing else in the pane (a composer, a card, a dialog's
  // button) is ever let off.
  const DOCKED_FOOT = '.main.akv :is(.akb, .akn-foot, .um-secret-bar)';
  const dockedFoot = (el, r) => {
    if (!el.matches(DOCKED_FOOT)) return false;
    const s = getComputedStyle(el);
    if (s.position !== 'sticky' || parseFloat(s.borderBottomLeftRadius) > 0 || parseFloat(s.borderBottomRightRadius) > 0) return false;
    return Math.abs(el.closest('.main.akv').getBoundingClientRect().bottom - r.bottom) <= 1 && H - r.bottom <= 1;
  };
  // That bar end to end across its pane (owner, 23 Dec 2026): docked on the foot, square at the top too, both its sides
  // on the pane's own (its client box: a scrollbar is not the bar's) to the pixel. There its sides are the pane's edges,
  // not a card's near them. One side on the edge and the other short of it, or round top corners against the sides, is a
  // card and is said. What it holds is no longer inside a card, so its controls are measured against the bar (below).
  const dockedWide = (el, r) => {
    if (!dockedFoot(el, r)) return false;
    const s = getComputedStyle(el);
    if (parseFloat(s.borderTopLeftRadius) > 0 || parseFloat(s.borderTopRightRadius) > 0) return false;
    const p = el.closest('.main.akv');
    const left = p.getBoundingClientRect().left + p.clientLeft;
    return Math.abs(r.left - left) <= 1 && Math.abs(r.right - (left + p.clientWidth)) <= 1;
  };
  // The phone's own (asks-focus.css, test/ask-phone-bar-foot.test.mjs): an ask's or a notice's own bar that ends the page
  // edge to edge. Let off only while its foot corners are square and all three of its sides are the pane's to the pixel,
  // the foot the window's too: one short of a side, off the foot, or round at the foot is a card and is said. How it is
  // laid (in the flow, or sticky as a notice's) and its top corners are not asked. Its controls are measured below.
  const phoneFoot = (el, r) => {
    if (!el.matches('.app.phn > .main.akv > .akv-a > :is(.akb, .akn-foot)')) return false;
    const s = getComputedStyle(el);
    if (parseFloat(s.borderBottomLeftRadius) > 0 || parseFloat(s.borderBottomRightRadius) > 0) return false;
    const p = el.closest('.main.akv'), pr = p.getBoundingClientRect(), left = pr.left + p.clientLeft;
    return Math.abs(r.left - left) <= 1 && Math.abs(r.right - (left + p.clientWidth)) <= 1 && Math.abs(pr.bottom - r.bottom) <= 1 && H - r.bottom <= 1;
  };
  // The scroller that moves it along an axis: none past a fixed box (the document's scroll does not move what is fixed).
  const scrollerOf = (el, axis) => {
    if (getComputedStyle(el).position === 'fixed') return null;
    for (let e = el.parentElement; e && e !== document.documentElement; e = e.parentElement) {
      const s = getComputedStyle(e);
      if (axis === 'y' ? /(auto|scroll)/.test(s.overflowY) && e.scrollHeight > e.clientHeight + 1 : /(auto|scroll)/.test(s.overflowX) && e.scrollWidth > e.clientWidth + 1) return e;
      if (s.position === 'fixed') return null;
    }
    const d = document.scrollingElement;
    return axis === 'y' && d && d.scrollHeight > d.clientHeight + 1 ? d : null;
  };
  const alpha = (c) => {
    if (!c || c === 'transparent') return 0;
    const m = /\/\s*([\d.]+%?)\s*\)$/.exec(c) || /^rgba\([^)]*,\s*([\d.]+%?)\s*\)$/.exec(c);
    if (!m) return 1;
    return m[1].endsWith('%') ? parseFloat(m[1]) / 100 : parseFloat(m[1]);
  };
  const ground = new Map();
  const groundOf = (el) => {
    if (!el || el === document.documentElement) return '';
    if (ground.has(el)) return ground.get(el);
    const bg = getComputedStyle(el).backgroundColor;
    const v = alpha(bg) > 0.05 ? bg : groundOf(el.parentElement);
    ground.set(el, v);
    return v;
  };
  const painted = (el) => {
    const s = getComputedStyle(el);
    if (s.boxShadow && s.boxShadow !== 'none') return true;
    const sides = ['Top', 'Right', 'Bottom', 'Left'].filter((d) => parseFloat(s['border' + d + 'Width']) >= 1 && s['border' + d + 'Style'] !== 'none' && alpha(s['border' + d + 'Color']) > 0.1).length;
    if (sides >= 2) return true;
    return alpha(s.backgroundColor) > 0.05 && s.backgroundColor !== groundOf(el.parentElement);
  };
  // A composer is measured by what it paints: its own box when it draws one, else the painted boxes in it (a form
  // whose padding holds the pill off the edge is not flush).
  const cands = new Set();
  for (const el of document.querySelectorAll('.comp, .cmp')) if (painted(el)) cands.add(el);
  for (const el of document.querySelectorAll(':is([role="dialog"], [role="alertdialog"], .u-sheet, .ov) button:is(.btn, .u-btn)')) cands.add(el);
  const boxes = new Set();
  for (const root of document.querySelectorAll('.main, [role="dialog"], [role="alertdialog"], .u-sheet, .comp, .cmp')) {
    if (!vis(root)) continue;
    const rr = root.getBoundingClientRect();
    for (const el of root.querySelectorAll('*')) {
      if (el instanceof SVGElement || el.matches(FRAME) || el.closest(FULL) || !shown(el)) continue;
      const r = el.getBoundingClientRect();
      if (r.width < 120 || r.height < 24 || !painted(el)) continue;
      // A column of the layout (as tall as the pane it is in, top to bottom) is a frame, not a card: what it holds is.
      if (Math.abs(r.top - rr.top) <= 1 && Math.abs(r.bottom - rr.bottom) <= 1) continue;
      boxes.add(el);
    }
  }
  // A box inside another box is measured by the outer one: only the outermost of each nest.
  for (const el of boxes) { let inner = false; for (let e = el.parentElement; e; e = e.parentElement) if (boxes.has(e)) { inner = true; break; } if (!inner) cands.add(el); }
  const panes = [...document.querySelectorAll('.col, .rail')].filter(vis).map((p) => ({ p, r: p.getBoundingClientRect() }));
  for (const el of cands) {
    if (el.matches(FRAME) || el.closest(FULL) || !vis(el)) continue;
    const r = el.getBoundingClientRect();
    if (r.right <= 0 || r.left >= W || r.bottom <= 0 || r.top >= H || clippedAway(el)) continue;
    // Its place across depends on a sideways scroll: a strip's own parts are the strip's (rule 3) to say.
    if (scrollerOf(el, 'x')) continue;
    const k = keyOf(el);
    const flush = (g) => g > -1 && g < 7.5;
    const flag = (edge, g) => say('uux-edge-clearance', k + '@' + edge, labelOf(el) + ' is ' + px(g) + 'px from the ' + edge.replace('-', ' ') + ' edge (needs 8px)');
    const foot = phoneFoot(el, r);
    const wide = foot || dockedWide(el, r);
    if (!wide && flush(r.left)) flag('viewport-left', r.left);
    if (!wide && flush(W - r.right)) flag('viewport-right', W - r.right);
    const sc = scrollerOf(el, 'y');
    const whole = wholeIn(el, r);
    // A bar's own controls (its Back, a tool with a face, as Routines' New routine) are set up and down by the bar,
    // centred in its height, and the bar is full-bleed by design: across they keep the edge, up and down they are the
    // bar's. Only within the bar's own box (a tool taller than its bar, or out past its side, is measured), and never
    // through a popup declared in the bar; a bar inside a popup (a sheet's own header) is still a bar.
    // The phone's Assistant has a bar of its own (.amh): its model is the Inbox's scope pill, 44px tall and painted 36.
    const bar = el.closest('.u-bar, .ab-bar, .asx.aphn .amh, .ofl-bar');
    const pop = bar && el.closest(POPUP);
    const br = bar && !(pop && bar.contains(pop)) && bar.getBoundingClientRect();
    const barred = !!br && r.top >= br.top - 1 && r.bottom <= br.bottom + 1 && r.left >= br.left - 1 && r.right <= br.right + 1;
    if (!barred && whole && (!sc || sc.scrollTop <= 0.5) && flush(r.top)) flag('viewport-top', r.top);
    if (!barred && whole && (!sc || sc.scrollTop >= sc.scrollHeight - sc.clientHeight - 0.5) && flush(H - r.bottom) && !foot && !dockedFoot(el, r)) flag('viewport-bottom', H - r.bottom);
    let edge = -Infinity;
    for (const { p, r: pr } of panes) if (!p.contains(el) && pr.right <= r.left + 1 && pr.bottom > r.top && pr.top < r.bottom) edge = Math.max(edge, pr.right);
    if (!wide && edge > 0 && flush(r.left - edge)) flag('pane-left', r.left - edge);
  }
  // The controls of a foot that runs its pane's whole width, docked or the phone's own: 8px clear of every edge of the bar,
  // whatever their size.
  for (const bar of document.querySelectorAll(DOCKED_FOOT)) {
    if (!vis(bar)) continue;
    const b = bar.getBoundingClientRect();
    if (!dockedWide(bar, b) && !phoneFoot(bar, b)) continue;
    for (const el of bar.querySelectorAll('button, a[href], input, select, textarea')) {
      if (!vis(el) || !shown(el)) continue;
      const r = el.getBoundingClientRect();
      for (const [edge, g] of [['bar-left', r.left - b.left], ['bar-right', b.right - r.right], ['bar-top', r.top - b.top], ['bar-bottom', b.bottom - r.bottom]])
        if (g < 7.5) say('uux-edge-clearance', keyOf(el) + '@' + edge, labelOf(el) + ' is ' + px(g) + 'px from the answer bar edge (' + edge.slice(4) + ', needs 8px)');
    }
  }

  // 3. A horizontal strip never scrolls downwards: a sideways scroller (or a named strip: the rails, chip and tab
  //    rows, [data-scroll-x]) as tall as its content. A two-way scroller (a table's, a document's) is not a strip.
  const STRIP = '.rail, .u-rail, .nfr, .tbs, .bts, .sgr, .pgr-vs, .bnv, .lin > ol, [data-scroll-x]';
  const NOT_STRIP = 'pre, code, textarea, .uztw, .ab-ltw, .vtbl .vts, .scroll';
  for (const el of document.querySelectorAll('body *')) {
    if (el instanceof SVGElement || el.matches(NOT_STRIP) || el.closest('pre')) continue;
    const named = el.matches(STRIP);
    const s = getComputedStyle(el);
    const sideways = /(auto|scroll)/.test(s.overflowX);
    if (!named && !sideways) continue;
    if (!el.clientHeight || !el.clientWidth || el.clientWidth <= el.clientHeight) continue;
    let strip = named || !/(auto|scroll)/.test(s.overflowY);
    // overflow-x alone makes overflow-y auto too: a strip then by its shape, one row laid across and low.
    if (!strip) strip = ((s.display.indexOf('flex') >= 0 && s.flexDirection.indexOf('row') === 0 && s.flexWrap === 'nowrap') || (s.display.indexOf('grid') >= 0 && s.gridAutoFlow.indexOf('column') === 0) || s.whiteSpace === 'nowrap') && el.clientHeight < 200 && el.clientWidth > el.clientHeight * 2;
    if (!strip || !vis(el)) continue;
    const extra = el.scrollHeight - el.clientHeight;
    if (extra > 1) say('uux-strip-vertical-overflow', keyOf(el), labelOf(el) + ' is a horizontal strip that overflows downwards by ' + px(extra) + 'px');
  }

  // 4. Sibling spacing rhythm in the sidebar (.col): the gap down to each Settled fold the same under every half
  //    (4a); a pinned divider with room above and below, and the same room (4b); an open fold's rows on the edge of its
  //    head's name, as they hang on its rail (4c).
  const textBox = (el) => {
    if (!el) return null;
    const w = document.createTreeWalker(el, NodeFilter.SHOW_TEXT, { acceptNode: (n) => (n.textContent.trim() ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_REJECT) });
    const n = w.nextNode();
    if (!n) return null;
    const rg = document.createRange();
    rg.selectNodeContents(n);
    const b = rg.getBoundingClientRect();
    return b.width || b.height ? b : null;
  };
  const foldName = (f) => { const h = f.querySelector('.fh'); return h ? [...h.childNodes].filter((n) => n.nodeType === 3 || (n.nodeType === 1 && !n.matches('.rc, svg, .ic'))).map((n) => n.textContent).join(' ').replace(/\s+/g, ' ').trim() : ''; };
  const ROW = 'li, .row, .fh';
  // Which of 4's preconditions this measure met, for the run's coverage line (a rule that never looked says 0 for
  // nothing): two Settled folds in one column, a pinned divider between two rows, an open fold with rows under its name.
  const cover = { 'settled-gap': false, 'pin-rule': false, 'open-fold': false };
  window.__lintUuxCover = cover;
  const lastRowOf = (el) => { const rows = [...el.querySelectorAll(ROW)].filter(vis); return rows.length ? rows[rows.length - 1] : el; };
  for (const col of [...document.querySelectorAll('.col')].filter(vis)) {
    const ck = keyOf(col);
    const settled = [...col.querySelectorAll('.tfl')].filter((f) => vis(f) && foldName(f) === 'Settled');
    const gaps = [];
    for (const f of settled) {
      // From the half's own list down to the first fold under it: the folds between (Working, Snoozed) travel with the
      // half, so the gap is the list's to the top one of them, never their heads' height.
      let top = f;
      let prev = f.previousElementSibling;
      while (prev && (!vis(prev) || prev.matches('.tfl'))) {
        if (vis(prev)) top = prev;
        prev = prev.previousElementSibling;
      }
      const head = top.querySelector('.fh');
      if (!prev || !head) continue;
      const half = f.closest('section[aria-label]') && f.closest('section[aria-label]') !== f ? f.closest('section[aria-label]').getAttribute('aria-label') : (prev.getAttribute('aria-label') || keyOf(prev));
      gaps.push({ half, gap: head.getBoundingClientRect().top - lastRowOf(prev).getBoundingClientRect().bottom });
    }
    if (gaps.length >= 2) {
      cover['settled-gap'] = true;
      const g = gaps.map((x) => x.gap);
      if (Math.max(...g) - Math.min(...g) > 4) say('uux-spacing-rhythm', 'settled-gap:' + ck, labelOf(col) + ': the gaps down to each Settled fold differ by ' + px(Math.max(...g) - Math.min(...g)) + 'px (' + gaps.map((x) => x.half + ' ' + px(x.gap) + 'px').join(', ') + ')');
    }
    for (const rule of [...col.querySelectorAll('.pin-rule')].filter(vis)) {
      const li = rule.closest('li');
      let next = li && li.nextElementSibling;
      while (next && !vis(next)) next = next.nextElementSibling;
      const above = li && textBox(li.querySelector('.row .one') || li.querySelector('.row'));
      const below = next && textBox(next.querySelector('.row .one') || next.querySelector('.row'));
      if (!above || !below) continue;
      cover['pin-rule'] = true;
      const rr = rule.getBoundingClientRect();
      const top = rr.top - above.bottom, bottom = below.top - rr.bottom;
      if (top < 2 || bottom < 2 || Math.abs(top - bottom) > 4) say('uux-spacing-rhythm', 'pin-rule:' + ck, labelOf(col) + ': the pinned divider has ' + px(top) + 'px above and ' + px(bottom) + 'px below (needs 2px or more each, within 4px of each other)');
    }
    for (const f of [...col.querySelectorAll('.tfl')].filter(vis)) {
      const head = f.querySelector('.fh[aria-expanded="true"]');
      if (!head) continue;
      // An open fold's rows hang on its rail, their words on its head's name (Option A, waves/active #37062): the
      // name's own box (.fh-lbl), or the head's first words past its mark and count.
      const lbl = head.querySelector('.fh-lbl');
      const name = lbl && vis(lbl) ? textBox(lbl) || lbl.getBoundingClientRect() : (() => {
        const w = document.createTreeWalker(head, NodeFilter.SHOW_TEXT, { acceptNode: (n) => (n.textContent.trim() && !(n.parentElement && n.parentElement.closest('.rc, svg, .ic')) ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_REJECT) });
        const n = w.nextNode();
        if (!n) return null;
        const rg = document.createRange();
        rg.selectNodeContents(n);
        const b = rg.getBoundingClientRect();
        return b.width || b.height ? b : null;
      })();
      const mine = [...f.querySelectorAll('li .row:not(.sb-more)')].map((r) => r.querySelector('.one') || r).filter(vis).map((o) => o.getBoundingClientRect().left).sort((a, b) => a - b);
      if (!mine.length || !name) continue;
      cover['open-fold'] = true;
      const mid = (a) => a[Math.floor(a.length / 2)];
      const off = mid(mine) - name.left;
      if (Math.abs(off) > 3) say('uux-spacing-rhythm', 'settled-indent:fold-' + foldName(f).toLowerCase().replace(/[^a-z0-9]+/g, '-') + '@' + ck, labelOf(col) + ': the ' + foldName(f) + ' fold\'s rows start ' + px(off) + 'px off its head\'s name');
    }
  }

  // 6. Cross-surface duplication. (a) On a phone with the Dock, what the Dock and More reach is not a row of the
  //    column too (a project's own Routines, Wiki and Roles stay). (b) A thread's live status said once: not in the
  //    stream and on Pill Pal's band at once, unless the member scrolled away (Jump to latest shows).
  if (innerWidth <= ${PHONE_MAX} && document.documentElement.dataset.uDock !== 'off' && [...document.querySelectorAll('.u-dock')].some(vis)) {
    const project = /^#\/p\//.test(location.hash);
    const reached = project ? ['Home', 'Inbox', 'Search', 'Assistant', 'Files', 'Terminal', 'Usage', 'Settings'] : ['Home', 'Inbox', 'Search', 'Assistant', 'Routines', 'Files', 'Terminal', 'Usage', 'Settings'];
    for (const col of [...document.querySelectorAll('.col')].filter(vis)) {
      for (const row of col.querySelectorAll('button.row, a.row')) {
        if (row.closest('li.trw, li.og, li.cpw, [data-thread-id], .tfl') || !vis(row)) continue;
        const name = ((row.querySelector('.one') || row).textContent || '').replace(/\s+/g, ' ').trim().replace(/\s*\d+$/, '');
        if (reached.includes(name)) say('uux-cross-surface-dedup', 'dock-nav:' + name.toLowerCase() + '@' + keyOf(col), '"' + name + '" is a row of ' + labelOf(col).slice(0, 60) + ' and in the Dock or More');
      }
    }
  }
  for (const th of [...document.querySelectorAll('.th')].filter(vis)) {
    const live = [...th.querySelectorAll('.msgs .live.in')].filter(vis);
    const band = [...th.querySelectorAll('.desk:is([data-desk="thinking"], [data-desk="tool"], [data-desk="waiting"]) .desk-st')].filter((d) => vis(d) && d.textContent.trim());
    const away = [...th.querySelectorAll('.desk-dn')].some(vis);
    if (live.length && band.length && !away) say('uux-cross-surface-dedup', 'duplicate-live-status', labelOf(th).slice(0, 48) + ': the live status is in the stream ("' + live[0].textContent.trim().replace(/\s+/g, ' ').slice(0, 40) + '") and on Pill Pal\'s band ("' + band[0].textContent.trim().slice(0, 40) + '")');
  }

  // 7. A tooltip on every icon: each control drawn that shows an icon and no words has words of its own for one, as the
  //    tooltip's host reads them (kit/tooltip.ts, the app's hook __pill.tips), never those of what holds it. Not what
  //    has a hover surface of its own (Help, the Turn Outline, an entity's chip, [data-tips=off]). The source's own guard
  //    is icon-tips.test.mjs; with no hook on the page nothing is asked, and the self-test's probe says so.
  const tips = window.__pill && window.__pill.tips;
  if (tips) {
    for (const el of document.querySelectorAll('button, a[href], summary, [role="button"], [role="link"], [role="tab"], [role="switch"]')) {
      if (!vis(el) || !tips.isIconControl(el) || el.closest('.inf, .te-trg, [data-tips="off"], [data-entity][data-kind]')) continue;
      const tip = tips.tipFor(el.querySelector('svg'));
      if (!tip || !el.contains(tip.el)) say('uux-icon-tip', keyOf(el), labelOf(el) + ' shows only an icon and has no tooltip');
    }
  }
  return out;
})()`;

// The locked glossary (UUX_RULES' uux-glossary), on every word drawn, a dialog's or sheet's outside the app's frame
// included: none of the retired names. The longer phrase is matched first and taken out, so one label is said once.
// Code, logs, messages and a licence's own text aside (as COPY_FLOOR), any case: Node.js, node_modules, node:fs, pill-node and .node are
// not the retired Node; "Node: <machine>", "nodes" and "Add nodes" are.
export const GLOSSARY_FLOOR = String.raw`(() => {
  const out = [];
  const said = new Set();
  const hid = new Map();
  const hiddenUp = (el) => {
    if (!el || el === document.documentElement || el === document) return false;
    if (hid.has(el)) return hid.get(el);
    const s = getComputedStyle(el);
    const v = s.display === 'none' || s.visibility === 'hidden' || parseFloat(s.opacity) === 0 || /^inset\(50%(?:\s+50%){0,3}\)$/.test(s.clipPath) || (el.parentElement && getComputedStyle(el.parentElement).contentVisibility === 'hidden') || hiddenUp(el.parentElement);
    hid.set(el, v);
    return v;
  };
  const STATE = /^(on|off|open|opened|closed|in|out|up|down|cur|current|active|sel|selected|busy|dragging|drag|over|hover|focus|focused|now|live|bad|ok|done|err|error|wide|narrow|show|shown|hide|hidden|lifted|pending|loading|stale|dim|empty|full|is-.+|has-.+)$/;
  const keyOf = (el) => el.tagName.toLowerCase() + (el.getAttribute('class') || '').trim().split(/\s+/).filter((c) => c && !STATE.test(c)).slice(0, 2).map((c) => '.' + c).join('');
  const TERMS = [
    ['node-on-this-machine', /\bNode\s+on\s+this\s+machine\b/gi, 'Node on this machine'],
    ['add-node', /\bAdd\s+nodes?\b/gi, 'Add node'],
    ['needs-you', /\bNeeds\s+you\b/gi, 'Needs you'],
    ['sidebar-page', /\bSidebar\s+pages?\b/gi, 'Sidebar page'],
    ['agent-discussions', /\bAgent\s+discussions?\b/gi, 'Agent discussions'],
    ['node', /(?<![\w.-])nodes?\b(?!\.js\b|[_\/-]|:[a-z])/gi, 'Node'],
  ];
  // Drawn at all: not hidden by style, and rendered (a closed <details>' body, content-visibility: hidden, are not).
  // A box with display: contents draws none of its own, so its nearest box answers for it.
  const rendered = (el) => {
    let b = el;
    while (b && b !== document.body && getComputedStyle(b).display === 'contents') b = b.parentElement;
    return !b || typeof b.checkVisibility !== 'function' || b.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true });
  };
  const walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  for (let t = walk.nextNode(); t; t = walk.nextNode()) {
    const el = t.parentElement;
    if (!el || el.closest('svg, script, style, option, .sr, [aria-hidden=true], .md, .msgs, pre, code, textarea, .lic-text, .lic-quote, [inert]') || hiddenUp(el) || !rendered(el)) continue;
    let s = t.textContent;
    for (const [id, re, word] of TERMS) {
      re.lastIndex = 0;
      if (!re.test(s)) continue;
      re.lastIndex = 0;
      const key = id + ':' + keyOf(el);
      if (!said.has(key)) { said.add(key); out.push({ rule: 'uux-glossary', key, detail: 'the retired "' + word + '" in ' + keyOf(el) + ': ' + JSON.stringify(t.textContent.trim().replace(/\s+/g, ' ').slice(0, 80)) }); }
      s = s.replace(re, ' ');
    }
  }
  return out;
})()`;

// The UUX rules prove themselves before a run (and in layout-lint-uux.test.mjs): one fault of each kind, each marked
// lint-uux-bad, and beside them what each rule must leave alone, each marked lint-uux-ok (a button, a pulse's words, the
// Desk's main and the dark lockup with the legacy classes; Node.js; a full-bleed box at the edge; a button near it
// clipped to nothing; an ask's answer bar docked on its pane's foot; a strip that fits; a thread row named as a Dock
// destination; the live status twice while scrolled away, Jump to latest shown). Measured at a phone's width (the Dock
// rule holds there only).
const UUX_PROBE_HTML = [
  // 1. Legacy: a .sec card and a .ptb table (said); a button, a pulse's words, the Desk's main, the dark lockup (not).
  '<section class="sec lint-uux-bad" style="position:absolute;left:20px;top:440px;width:100px;height:20px;margin:0"></section>',
  '<table class="ptb lint-uux-bad" style="position:absolute;left:130px;top:440px"><tbody><tr><td>t</td></tr></tbody></table>',
  '<button type="button" class="lint-uux-ok sec" style="position:absolute;left:20px;top:470px;width:40px;height:20px">b</button>',
  '<span class="lint-uux-ok pls" style="position:absolute;left:70px;top:470px">p</span>',
  '<div class="lint-uux-ok main dk" style="position:absolute;left:90px;top:470px;width:30px;height:20px;display:block"></div>',
  '<span class="wmk" style="position:absolute;left:130px;top:470px;display:block"><i class="lint-uux-ok dk" style="display:block;width:10px;height:10px"></i></span>',
  // 2. Edges: a composer 2px off the bottom, a dialog's button 3px off the right (said); a full-bleed box at the left, and a
  //    button 3px off the left in a box of no height that clips it (not).
  '<div class="comp lint-uux-bad" style="position:absolute;left:20px;right:20px;bottom:2px;height:40px;border:1px solid #888;margin:0"></div>',
  '<div role="dialog" aria-label="lint probe" style="position:absolute;inset:0;display:block">',
  '<div class="lint-uux-ok" data-full-bleed style="position:absolute;left:0;top:200px;width:200px;height:40px;border:1px solid #888"></div>',
  '<button type="button" class="btn lint-uux-bad" style="position:absolute;right:3px;top:300px;width:100px;height:40px;margin:0">OK</button>',
  '<div style="position:absolute;left:0;right:0;top:250px;height:0;overflow:clip"><button type="button" class="btn lint-uux-ok" style="position:absolute;left:3px;top:0;width:100px;height:40px;margin:0">OK</button></div>',
  '</div>',
  //    An ask's answer bar on its pane's foot, its foot corners square (not: docked by design, #24147); one with round
  //    foot corners on its pane's foot (said).
  '<div class="main akv" style="position:absolute;left:20px;bottom:0;width:170px;height:100px;display:block;margin:0;padding:0"><div style="height:60px"></div>',
  '<div class="akb lint-uux-ok" style="position:sticky;bottom:0;display:block;box-sizing:border-box;height:40px;margin:0;border:1px solid #888;border-radius:12px 12px 0 0;background:#333"></div></div>',
  '<div class="main akv" style="position:absolute;left:200px;bottom:0;width:170px;height:100px;display:block;margin:0;padding:0"><div style="height:60px"></div>',
  '<div class="akb lint-uux-bad" style="position:sticky;bottom:0;display:block;box-sizing:border-box;height:40px;margin:0;border:1px solid #888;border-radius:12px;background:#333"></div></div>',
  // 3. Strips: one 20px tall over 40px of content (said); one that fits (not).
  '<div class="lint-uux-bad" data-scroll-x style="position:absolute;left:20px;top:400px;width:120px;height:20px;overflow-x:auto;overflow-y:hidden"><div style="width:300px;height:40px"></div></div>',
  '<div class="lint-uux-ok" data-scroll-x style="position:absolute;left:160px;top:380px;width:120px;height:40px;overflow-x:auto;overflow-y:hidden"><div style="width:300px;height:10px"></div></div>',
  // 4. Spacing: Outcomes' Settled fold 4px under its last row, Discussions' 24px (a); a pinned divider 14px under its
  //    row's words and 39px over the next's (b); an open fold's rows 24px in from its head's name (c).
  '<nav class="col lint-uux-col" style="position:absolute;left:200px;top:20px;width:170px;display:block;margin:0;padding:0;overflow:visible;height:auto">',
  '<section aria-label="Outcomes" style="display:block;margin:0;padding:0">',
  '<ol style="display:block;margin:0;padding:0;list-style:none"><li style="display:block;margin:0;padding:0"><button type="button" class="row" style="display:block;height:auto;margin:0;padding:0;line-height:16px"><span class="one">a</span></button></li></ol>',
  '<div class="tfl" style="display:block;margin:4px 0 0;padding:0"><h4 class="cl" style="margin:0"><button type="button" class="fh" aria-expanded="true" style="display:block;margin:0;padding:0;line-height:16px"><span>Settled</span><span class="rc">1</span></button></h4>',
  '<ul style="display:block;margin:0;padding:0;list-style:none"><li style="display:block;margin:0;padding:0 0 0 24px"><button type="button" class="row" style="display:block;height:auto;margin:0;padding:0;line-height:16px"><span class="one">x</span></button></li></ul></div>',
  '</section>',
  '<section aria-label="Discussions" style="display:block;margin:0;padding:0"><ul style="display:block;margin:0;padding:0;list-style:none">',
  '<li class="trw" style="position:relative;display:block;margin:0;padding:0"><button type="button" class="row" style="display:block;height:30px;margin:0;padding:0;border:0;line-height:16px;box-sizing:border-box"><span class="one">p</span></button><span class="pin-rule" style="position:absolute;left:0;right:0;bottom:-1px;height:1px;background:#888"></span></li>',
  '<li class="trw" style="display:block;margin:0;padding:0"><button type="button" class="row" style="display:block;height:auto;margin:0;padding:40px 0 0;border:0;line-height:16px"><span class="one">q</span></button></li>',
  '</ul></section>',
  '<section class="tfl" aria-label="Settled" style="display:block;margin:24px 0 0;padding:0"><h3 class="cl" style="margin:0"><button type="button" class="fh" aria-expanded="false" style="display:block;margin:0;padding:0;line-height:16px">Settled <span class="rc">3</span></button></h3></section>',
  '</nav>',
  // 5. Glossary: each retired name, in any case and as a "Node:" label (said); Node.js, node_modules, node:fs,
  //    pill-node, .node, a closed <details>' body and an <option> (not).
  '<div style="position:absolute;left:20px;top:20px;width:170px;display:block">',
  '<span class="lint-uux-bad" style="display:block">Node on this machine</span><span class="lint-uux-bad" style="display:block">Add node</span>',
  '<span class="lint-uux-bad" style="display:block">Needs you</span><span class="lint-uux-bad" style="display:block">Sidebar pages</span>',
  '<span class="lint-uux-bad" style="display:block">Agent discussions</span><span class="lint-uux-bad" style="display:block">3 Nodes</span>',
  '<span class="lint-uux-bad lint-uux-lc" style="display:block">2 nodes paired</span><span class="lint-uux-bad lint-uux-label" style="display:block">Node: Studio server</span>',
  '<span class="lint-uux-ok" style="display:block">Node.js 24, node_modules, node:fs, pill-node, a .node addon</span>',
  '<details class="lint-uux-ok"><summary>More</summary><span class="lint-uux-ok">Nodes</span></details><select class="lint-uux-ok"><option class="lint-uux-ok">Nodes</option></select>',
  '</div>',
  // 7. Icons: one with no words, and one whose row alone has some (said); one named, and one told to have no tip (not).
  '<button type="button" class="lint-uux-bad lint-uux-bare" style="position:absolute;left:250px;top:440px;width:20px;height:20px"><svg width="10" height="10"></svg></button>',
  '<div title="A row" style="position:absolute;left:280px;top:440px"><button type="button" class="lint-uux-bad lint-uux-row" style="width:20px;height:20px"><svg width="10" height="10"></svg></button></div>',
  '<button type="button" class="lint-uux-ok lint-uux-named" aria-label="Close" style="position:absolute;left:310px;top:440px;width:20px;height:20px"><svg width="10" height="10"></svg></button>',
  '<button type="button" class="lint-uux-ok lint-uux-off" data-tips="off" style="position:absolute;left:340px;top:440px;width:20px;height:20px"><svg width="10" height="10"></svg></button>',
  // 6. Duplication: Inbox and Search as column rows beside the Dock (said); a thread named Inbox and an outcome named
  //    Files (not). The live status scrolled away with Jump to latest (not: first, so a broken exemption is said under
  //    the shared key before the fault can take it), then in the stream and on the band (said).
  '<nav class="u-dock lint-uux-dock" aria-label="lint dock" style="position:absolute;left:0;right:0;bottom:60px;height:40px;display:block"><button type="button">Home</button></nav>',
  '<nav class="col lint-uux-navcol" style="position:absolute;left:20px;top:520px;width:160px;display:block;margin:0;padding:0;height:auto"><button type="button" class="row" style="display:block"><span class="one">Inbox</span></button><button type="button" class="row" style="display:block"><span class="one">Search 2</span></button></nav>',
  '<nav class="col lint-uux-ok" style="position:absolute;left:20px;top:600px;width:160px;display:block;margin:0;padding:0;height:auto"><ul style="margin:0;padding:0;list-style:none"><li class="trw" style="display:block"><button type="button" class="row" style="display:block"><span class="one">Inbox</span></button></li><li class="og cpw" style="display:block"><button type="button" class="row" style="display:block"><span class="one">Files</span></button></li></ul></nav>',
  '<div class="th lint-uux-ok" style="position:absolute;left:200px;top:620px;width:170px;height:auto;display:block"><div class="msgs" style="display:block;overflow:visible;height:auto"><div class="live in" style="display:block"><p class="tk" style="margin:0">Thinking</p></div></div><div class="desk" data-desk="thinking" style="display:block;position:static"><div class="desk-band" style="display:block"><p class="desk-st one" style="margin:0">Thinking</p><button type="button" class="ib desk-dn" aria-label="Jump to latest" style="display:inline-block;width:30px;height:30px">v</button></div></div></div>',
  '<div class="th lint-uux-bad" style="position:absolute;left:200px;top:520px;width:170px;height:auto;display:block"><div class="msgs" style="display:block;overflow:visible;height:auto"><div class="live in" style="display:block"><p class="tk" style="margin:0">Thinking</p></div></div><div class="desk" data-desk="thinking" style="display:block;position:static"><div class="desk-band" style="display:block"><p class="desk-st one" style="margin:0">Thinking</p></div></div></div>',
].join("");
export const UUX_PROBE = `(() => {
  document.getElementById('lint-uux-probe')?.remove();
  const p = document.createElement('div');
  p.id = 'lint-uux-probe';
  p.style.cssText = 'position:fixed;inset:0;z-index:2147483646;pointer-events:none;display:block;margin:0;padding:0;background:transparent;font:500 13px/16px sans-serif;color:#F4F4F1';
  p.innerHTML = ${JSON.stringify(UUX_PROBE_HTML)};
  // Nothing in it moves: what the app fades in (Jump to latest, from opacity 0) is there from the first read, however few
  // frames a busy machine has drawn by then. Read before its first, it was hidden, and its thread's exemption with it.
  const still = document.createElement('style');
  still.textContent = '#lint-uux-probe *{animation:none!important;transition:none!important}';
  p.appendChild(still);
  document.body.appendChild(p);
  return true;
})()`;
export const UUX_PROBE_CLEAR = `(document.getElementById('lint-uux-probe')?.remove(), true)`;
// What the probe must make each rule say (by rule and key), and the one said by a key alone (the live status) by its words.
export const UUX_PROBE_WANT = Object.freeze([
  ["uux-legacy-container", "section.sec.lint-uux-bad"],
  ["uux-legacy-container", "table.ptb.lint-uux-bad"],
  ["uux-edge-clearance", "div.comp.lint-uux-bad@viewport-bottom"],
  ["uux-edge-clearance", "button.btn.lint-uux-bad@viewport-right"],
  ["uux-edge-clearance", "div.akb.lint-uux-bad@viewport-bottom"],
  ["uux-strip-vertical-overflow", "div.lint-uux-bad"],
  ["uux-spacing-rhythm", "settled-gap:nav.col.lint-uux-col"],
  ["uux-spacing-rhythm", "pin-rule:nav.col.lint-uux-col"],
  ["uux-spacing-rhythm", "settled-indent:fold-settled@nav.col.lint-uux-col"],
  ["uux-glossary", "node-on-this-machine:span.lint-uux-bad"],
  ["uux-glossary", "add-node:span.lint-uux-bad"],
  ["uux-glossary", "needs-you:span.lint-uux-bad"],
  ["uux-glossary", "sidebar-page:span.lint-uux-bad"],
  ["uux-glossary", "agent-discussions:span.lint-uux-bad"],
  ["uux-glossary", "node:span.lint-uux-bad"],
  ["uux-glossary", "node:span.lint-uux-bad.lint-uux-lc"],
  ["uux-glossary", "node:span.lint-uux-bad.lint-uux-label"],
  ["uux-cross-surface-dedup", "dock-nav:inbox@nav.col.lint-uux-navcol"],
  ["uux-cross-surface-dedup", "dock-nav:search@nav.col.lint-uux-navcol"],
  ["uux-cross-surface-dedup", "duplicate-live-status", "lint-uux-bad"],
  ["uux-icon-tip", "button.lint-uux-bad.lint-uux-bare"],
  ["uux-icon-tip", "button.lint-uux-bad.lint-uux-row"],
]);
/** The probe's findings judged: each fault it must catch (`missing` when unseen) and none of what it must leave alone. */
export function uuxProbeVerdict(found) {
  const missing = UUX_PROBE_WANT.filter(([rule, key, words]) => !found.some((f) => f.rule === rule && f.key === key && (!words || String(f.detail).includes(words)))).map(([rule, key]) => `${rule} ${key}`);
  const wrong = found.filter((f) => /lint-uux-ok/.test(`${f.key} ${f.detail}`));
  const rules = UUX_RULES.filter((r) => !UUX_PROBE_WANT.some(([rule]) => rule === r));
  return { missing: [...missing, ...rules.map((r) => `${r} (no probe)`)], wrong };
}

// The owner's own contact wiki (S2, `#/assistant/wiki/<contact>`) at the current width: its list and a doc, on the live
// hub's rows (`contactWikiDocs` writes them once). Drawn by the project wiki's engine, without its Hive Review.
const CONTACT_DOCS = [
  ["preferences/food", "Food", "Oat milk, no cilantro, dinner after 20:00"],
  ["routines/mornings", "Mornings", "Gym at 07:00 on weekdays, coffee after"],
  ["rules", "Rules", "How the assistant answers for you"],
];
/** The owner whose docs were written, for each hub (`app.hub`): a hub's are written once, whatever the mode. */
const contactWikiOwners = new Map();
function contactWikiDocs(app) {
  if (contactWikiOwners.has(app.hub)) return contactWikiOwners.get(app.hub);
  contactWikiOwners.set(app.hub, null);
  try {
    const hub = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
    const get = (args) => JSON.parse(execFileSync(hub, [...args, "--data", app.hub]).toString());
    const owner = get(["get", "rows", JSON.stringify({ kind: "contact" })]).result.map((r) => r.row).find((c) => c.access?.tier === "owner")?.id ?? null;
    if (!owner) return null;
    for (const [slug, title, summary] of CONTACT_DOCS) get(["cmd", "wiki.write", JSON.stringify({ contact: owner, slug, title, summary, body: `# ${title}\n\n${summary}`, expected_version: 0, change_summary: "New doc" })]);
    contactWikiOwners.set(app.hub, owner);
  } catch {
    contactWikiOwners.set(app.hub, null);
  }
  return contactWikiOwners.get(app.hub);
}
async function contactWikiViews(app, vp, findings, shot) {
  if (!app.hub) return 0;
  // Where the walk was: put back once the contact's wiki is read, so the views after it start where they expect.
  const from = await app.run(`location.hash`);
  try {
    return await contactWikiWalk(app, vp, findings, shot);
  } finally {
    await app.run(`location.hash = ${JSON.stringify(from)}`);
    await sleep(300);
  }
}
async function contactWikiWalk(app, vp, findings, shot) {
  const owner = contactWikiDocs(app);
  const view = `Contact wiki [${vp} ${MODE}]`;
  if (!owner) {
    return missingView(findings, view, "the owner's contact wiki could not be written", shot && `${shot}-list`, shot && `${shot}-doc`);
  }
  const go = (slug) => app.run(`window.__pill.go(${JSON.stringify({ project: null, screen: { kind: "wiki", contact: owner, ...(slug ? { slug } : {}) } })})`);
  // From a neutral screen (the project's wiki before it may have left a sheet or a dialog open), then the contact's
  // wiki once its trail is drawn (in its bar, or over a doc's title in a narrow pane): its rows are counted only then.
  await app.run(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
  await app.run(`window.__pill.go({ project: null, screen: { kind: "none" } })`);
  await sleep(200);
  await go(null);
  const drawn = await app.until(`!!document.querySelector('.wk nav.u-cr')`, 15_000).then(() => true, () => false);
  // Counted on its measured pane only (wikiListExpr): the list drawn before that may yet give way to "Docs".
  const listed = drawn && !!(await app.until(wikiListExpr(".wk .wk-nav :is(.wk-row, .wk-sec)"), 15_000).catch(() => ""));
  if (!listed) {
    return missingView(findings, view, "the contact wiki shows fewer than its three docs", shot && `${shot}-list`, shot && `${shot}-doc`);
  }
  if (await app.run(`!!document.querySelector('.wk .wk-hive')`)) findings.push({ view, rule: "project-only", detail: "Hive Review on a contact's wiki" });
  // The owner's contact wiki (`#/assistant/wiki/<contact>`, route.ts), its own bar and its docs drawn.
  const at = `^#/assistant/wiki/${reEsc(encodeURIComponent(owner))}`;
  await auditView(app, "Contact wiki", vp, findings, shot && `${shot}-list`, { hash: new RegExp(`${at}$`), el: ".wk :is(nav.u-cr, .wk-nav .wk-row)" });
  await go("preferences/food");
  if (!(await app.until(`document.getElementById('wk-dt')?.textContent === 'Food'`, 10_000).catch(() => false))) {
    missingView(findings, view, "the doc did not open", shot && `${shot}-doc`);
    return 1;
  }
  // The doc in it (`/<slug>`, its slash written %2F), by its title.
  await auditView(app, "Contact wiki > Doc", vp, findings, shot && `${shot}-doc`, { hash: new RegExp(`${at}/preferences(%2F|/)food$`), el: ".wk #wk-dt", text: /^Food$/ });
  return 2;
}

// The Wiki's pane once measured (Wiki.tsx): `data-pane` stays off until its ResizeObserver's first width, and until then
// the pane reads as wide (`wikiLayout(0)`, words.ts), so a list drawn beside the page then may still go behind "Docs".
export const WIKI_PANE_MEASURED = `Number(document.querySelector('.wk')?.dataset?.pane) > 0`;
/**
 * How a wiki's list is shown, read in one wait and only on the measured pane: "sheet" ("Docs" in the bar, under 720px
 * of pane), "inline" (at least `min` of `rows` beside the page), or "" while neither holds yet (keep waiting).
 */
export const wikiListExpr = (rows, min = 3) =>
  `(() => { if (!(${WIKI_PANE_MEASURED})) return ""; if (document.querySelector('.wk .wk-bar .wk-pages')) return "sheet"; return document.querySelectorAll(${JSON.stringify(rows)}).length >= ${min} ? "inline" : ""; })()`;

// A project's wiki at the current width (spec 21): its topics, a page (the one flagged stale, with its note), the page's
// history, the editor, and Hive Review over it. On a phone the topics and the page are each a screen of their own.
async function wikiViews(app, project, vp, findings, shot) {
  let n = 0;
  const view = `Wiki [${vp} ${MODE}]`;
  const go = (slug) => app.run(`window.__pill.go({ project: ${JSON.stringify(project)}, screen: ${JSON.stringify(slug ? { kind: "wiki", slug } : { kind: "wiki" })} })`);
  await go(null);
  // The topics beside the page, or (an iPad's width, a split view) in the Pages sheet the bar opens (U6-W2): which one
  // is read once, on the measured pane (wikiListExpr), never guessed from the list drawn before the pane's width.
  const how = await app.until(wikiListExpr(".wk .wk-nav .wk-row"), 15_000).catch(() => "");
  const sheet = how === "sheet";
  let listed = how === "inline";
  if (sheet && (await app.run(`(() => { const b = document.querySelector('.wk .wk-bar .wk-pages'); b?.click(); return !!b; })()`))) {
    listed = await app.until(`document.querySelectorAll('.u-sheet.wk-pagesheet .wk-nav .wk-row').length >= 3`, 10_000).then(() => true, () => false);
  }
  if (!listed) {
    missingView(findings, view, "the wiki shows fewer than the seeded three pages", ...["list", "page", "history", "edit", "review"].map((s) => shot && `${shot}-${s}`));
    return n;
  }
  const wiki = inProject(project, "/wiki");
  n++;
  await auditView(app, "Wiki", vp, findings, shot && `${shot}-list`, { hash: wiki, el: sheet ? ".u-sheet.wk-pagesheet .wk-nav .wk-row" : ".wk .wk-nav .wk-row" });
  if (sheet) await app.run(`document.querySelector('.u-sheet.wk-pagesheet .u-sheet-x')?.click()`);
  await go("environments");
  if (!(await app.until(`document.getElementById('wk-dt')?.textContent === 'Environments'`, 10_000).catch(() => false))) {
    missingView(findings, view, "the stale page did not open", ...["page", "history", "edit", "review"].map((s) => shot && `${shot}-${s}`));
    return n;
  }
  const page = { hash: inProject(project, "/wiki/environments"), el: "#wk-dt", text: /^Environments$/ };
  n++;
  await auditView(app, "Wiki > Page", vp, findings, shot && `${shot}-page`, page);
  // History is under the bar's More (U6-W2): opened there, and hidden there again after.
  const more = async (pick) => {
    await app.run(`document.querySelector('.wk .wk-bar .wk-more')?.click()`);
    const item = `[...document.querySelectorAll('.u-menu .u-menu-i')].find((m) => (m.querySelector('.u-menu-l')?.firstChild?.textContent ?? m.textContent).trim() === ${JSON.stringify(pick)})`;
    const ok = await app.until(`!!${item}`, 5_000).then(() => true, () => false);
    if (ok) await app.run(`${item}.click()`);
    return ok;
  };
  if (!(await more("History")) || !(await app.until(`document.querySelector('.wk .wk-rev')`, 10_000).then(() => true, () => false))) missingView(findings, view, "the page's history did not load", shot && `${shot}-history`);
  else {
    await app.run(`document.querySelector('.wk .wk-rev')?.click()`);
    await sleep(200);
    n++;
    await auditView(app, "Wiki > Page > History", vp, findings, shot && `${shot}-history`, { ...page, el: ".wk .wk-rev", text: null });
  }
  await more("Hide history");
  await sleep(150);
  // Edit is in the bar beside More, and under More on a phone (U6-W2).
  if (!(await app.run(`(() => { const b = document.querySelector('.wk .wk-bar .wk-edit'); b?.click(); return !!b; })()`))) await more("Edit");
  if (!(await app.until(`document.querySelector('.wk .wk-ed')`, 5_000).then(() => true, () => false))) missingView(findings, view, "the editor did not open", shot && `${shot}-edit`);
  else {
    n++;
    await auditView(app, "Wiki > Page > Edit", vp, findings, shot && `${shot}-edit`, { ...page, el: ".wk .wk-ed", text: null });
  }
  await app.run(`[...document.querySelectorAll('.wk .wk-ed button')].find((b) => b.textContent.trim() === 'Cancel')?.click()`);
  await sleep(150);
  // Hive Review is the list's (U6-W2): in the bar beside the list, at the foot of the Pages sheet where the list is a
  // sheet (a split view, an iPad's width), and in the list's own bar on a phone (a page is a pushed screen there).
  const hive = `document.querySelector('.wk .wk-hive')`;
  // On the measured pane, as the list was: before it the bar's Hive Review may be one about to give way to "Docs".
  await app.until(WIKI_PANE_MEASURED, 5_000).catch(() => false);
  if (!(await app.run(`!!${hive}`))) {
    if (await app.run(`(() => { const b = document.querySelector('.wk .wk-bar .wk-pages'); b?.click(); return !!b; })()`)) {
      await app.until(`!!document.querySelector('.u-sheet.wk-pagesheet .wk-foot .wk-hive')`, 5_000).catch(() => false);
      await app.run(`document.querySelector('.u-sheet.wk-pagesheet .wk-foot .wk-hive')?.click()`);
    } else {
      await go(null);
      await app.until(`!!${hive}`, 5_000).catch(() => false);
    }
  }
  await app.run(`${hive}?.click()`);
  if (!(await app.until(`document.querySelector('.wkr .wkr-cad')`, 5_000).catch(() => false))) {
    missingView(findings, view, "Hive Review did not open", shot && `${shot}-review`);
    return n;
  }
  n++;
  await auditView(app, "Wiki > Hive Review", vp, findings, shot && `${shot}-review`, { hash: wiki, el: ".wkr .wkr-cad" });
  await app.run(`document.querySelector('.wkr .wkr-h [aria-label="Close"]')?.click()`);
  await sleep(200);
  return n;
}

// The wiki's own address with the sidebar folded away: its trail stands over "Wiki", in the list's 264px, beside Hive
// Review and New doc, and the name is whole (`crumb-title`). The sidebar is brought back after.
async function wikiFoldedView(app, project, vp, findings, shot) {
  const view = `Wiki, the sidebar folded [${vp} ${MODE}]`;
  const fold = `(document.activeElement?.blur?.(), window.dispatchEvent(new KeyboardEvent('keydown', { key: '\\\\', code: 'Backslash', metaKey: true, bubbles: true })), window.dispatchEvent(new KeyboardEvent('keyup', { key: '\\\\', code: 'Backslash', bubbles: true })), true)`;
  const off = `document.querySelector('.app.r27').classList.contains('sb-off')`;
  await app.run(`window.__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "wiki" } })`);
  await app.run(fold);
  const el = ".wk .wk-bar nav.u-cr .u-cr-it[data-parent]>.u-cr-a";
  const up = await app.until(`${off} && !!document.querySelector(${JSON.stringify(el)})`, 10_000).then(() => true, () => false);
  if (up) await auditView(app, "Wiki, the sidebar folded", vp, findings, shot, { hash: inProject(project, "/wiki"), el });
  else missingView(findings, view, "the wiki draws no trail with the sidebar folded", shot);
  if (await app.run(off)) {
    await app.run(fold);
    await app.until(`!${off}`, 5_000).catch(() => false);
  }
  return up ? 1 : 0;
}

// Settings is a place (UNIFIED_SPEC 7.12): `#/settings/<area>/<path>`, its list of areas the sidebar's body on the
// desktop and `#/settings` itself, a root screen, on the phone. Its fourteen areas, in order (Appearance only on a hub
// that offers it): no setting of the record's list
// leaks in as an area of its own (Usage, Harnesses, Dictation and the Assistant's channels moved into Models, Voice
// and the Assistant; MCP servers into Integrations, and `#/settings/mcp` opens it).
const AREAS = ["General", "Appearance", "Notifications", "Agents", "Models", "Skills", "Integrations", "Memory", "Vault", "Voice", "Places", "Isolated VMs", "Devices", "Updates"];
const AREA_IDS = { General: "general", Appearance: "appearance", Notifications: "notifications", Agents: "agents", Models: "models", Skills: "skills", Integrations: "integrations", Memory: "memory", Vault: "vault", Voice: "voice", Places: "places", "Isolated VMs": "isolated-vms", Devices: "devices", Updates: "updates" };
// The list's rows as drawn now: the desktop's sidebar body (when shown), else the phone's root sections.
const AREA_ROWS = `[...document.querySelectorAll('.us-side .us-side-g[role=group] .us-side-row')].filter((e) => e.getClientRects().length).concat([...document.querySelectorAll('.us-root .us-sec:is([data-sec-name="Workspace"], [data-sec-name="System"]) button.us-row')])`;
const AREA_NAME_OF = `((b) => (b.querySelector('.us-row-n') ?? b.querySelector(':scope > span') ?? b).textContent.trim())`;
const AREA_NAMES = `${AREA_ROWS}.map(${AREA_NAME_OF})`;
const usTitle = `document.querySelector('.us-page #us-t')?.textContent.trim()`;
/** Opens a Settings address (`#/settings/<path>`) and waits for its page's name; false when it never drew. */
async function openSettings(app, path, title, ms = 10_000) {
  await app.run(`(location.hash = ${JSON.stringify(`#/settings/${path}`)}, true)`);
  return app.until(`${usTitle} === ${JSON.stringify(title)}`, ms).then(() => true, () => false);
}
/** Presses a Settings page's trail, by the page it leads to; false when it does not name it. */
async function settingsBack(app, to) {
  const ok = await app.run(`(() => { const b = [...document.querySelectorAll('.us-page > .u-bar nav.u-cr a.u-cr-a')].find((a) => a.textContent.trim() === ${JSON.stringify(to)}); b?.click(); return !!b; })()`);
  await sleep(250);
  return ok;
}

// Notifications' own pages (Mobile M5): a device's and a project's choices, each opened from its row on the area's page,
// audited, and left by its trail. The demo always has this device and a project.
async function notificationsPages(app, vp, findings, shot) {
  let n = 0;
  for (const [sec, what] of [["Devices", "device"], ["Projects", "project"]]) {
    const view = `Settings > Notifications > ${what} [${vp} ${MODE}]`;
    const name = await app.run(`(() => { const b = document.querySelector('.us-page section[data-sec-name="${sec}"] button.us-row'); const t = b?.querySelector('.us-row-n')?.textContent.trim() ?? ''; b?.click(); return t; })()`);
    if (!name || !(await app.until(`${usTitle} === ${JSON.stringify(name)}`, 10_000).then(() => true, () => false))) {
      findings.push({ view, rule: "missing-view", detail: `the ${what}'s page did not open from its row` });
      continue;
    }
    await sleep(250);
    n++;
    await auditView(app, `Settings > Notifications > ${what}`, vp, findings, shot && `${shot}-${what}`, AT.settings(name, "notifications/"));
    if (!(await settingsBack(app, "Notifications"))) await openSettings(app, "notifications", "Notifications");
    await app.until(`${usTitle} === 'Notifications'`, 5_000).catch(() => {});
  }
  return n;
}

// General's Open Source Licenses: the list, a licence's text and the third-party notices (its tables and headings), each
// audited, and left by Back.
async function licensePages(app, vp, findings, shot) {
  let n = 0;
  for (const [path, title, drawn] of [
    ["", "Open Source Licenses", ".lic-list .us-row"],
    ["/license-gpl-3.0", "GNU General Public License 3.0", ".lic-doc .lic-text"],
    ["/third_party_notices", "Third-party notices", ".lic-doc .lic-md:not(.plain) .pz-tw"],
  ]) {
    const view = `Settings > General > ${title}`;
    if (!(await openSettings(app, `general/licenses${path}`, title)) || !(await app.until(`!!document.querySelector(${JSON.stringify(`.us-page ${drawn}`)})`, 10_000).then(() => true, () => false))) {
      findings.push({ view: `${view} [${vp} ${MODE}]`, rule: "missing-view", detail: "the page did not draw" });
      continue;
    }
    await sleep(250);
    n++;
    await auditView(app, view, vp, findings, shot && `${shot}${path.replace("/", "-")}`, AT.settings(title, "general/licenses"));
  }
  await openSettings(app, "general", "General");
  return n;
}

// Appearance's theme builder, on a theme with a color that does not read (so the row's Fix, Fix all and Fix and save are
// drawn), audited, its draft let go of and left by Back.
async function themeBuilder(app, vp, findings, shot) {
  const view = `Settings > Appearance > New theme [${vp} ${MODE}]`;
  await app.run(`(location.hash = '#/settings/appearance/builder', true)`);
  if (!(await app.until(`!!document.querySelector('.ap-build .ap-color[data-token="text_muted"] .ap-hex')`, 10_000).then(() => true, () => false))) {
    findings.push({ view, rule: "missing-view", detail: "the theme builder did not open" });
    return 0;
  }
  await app.run(`(() => { const i = document.querySelector('.ap-color[data-token="text_muted"] .ap-hex'); i.value = '#77756f'; i.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
  if (!(await app.until(`!!document.querySelector('.ap-color .ap-fix')`, 5_000).then(() => true, () => false))) findings.push({ view, rule: "missing-view", detail: "a color that does not read offers no Fix" });
  await sleep(400);
  await auditView(app, "Settings > Appearance > New theme", vp, findings, shot, { hash: /^#\/settings\/appearance\/builder$/, el: ".us-page .ap-build" });
  await app.run(`(localStorage.removeItem('pill.appearance.drafts'), true)`);
  if (!(await settingsBack(app, "Appearance"))) await openSettings(app, "appearance", "Appearance");
  await app.until(`${usTitle} === 'Appearance'`, 5_000).catch(() => {});
  return 1;
}

/** What low-bandwidth mode says of the line as it is walked: slow, and measured so. */
const SLOW_LINE = { mode: "auto", slowLink: true, rttMs: 918 };

// Devices' page Connections (`#/settings/devices/connections`): this screen's ways to its hub, low-bandwidth mode's choice
// as Auto says Active (the foot then says Low bandwidth beside Health, on the same frame) and in On, whose row has no
// second line. Left by Back.
async function connectionsPage(app, vp, findings, shot) {
  const view = "Settings > Devices > Connections";
  const at = { hash: /^#\/settings\/devices\/connections$/, el: ".us-page .dcx-lb .us-segrow" };
  await app.run(`(__pill.showLowBandwidth(${JSON.stringify(SLOW_LINE)}), true)`);
  if (!(await openSettings(app, "devices/connections", "Connections")) || !(await app.until(`document.querySelector('.us-page .dcx-lb .us-row-s')?.textContent === 'Active'`, 10_000).then(() => true, () => false))) {
    findings.push({ view: `${view} [${vp} ${MODE}]`, rule: "missing-view", detail: "Connections did not open with low-bandwidth mode's choice" });
    await app.run(`(__pill.showLowBandwidth(null), true)`);
    return 0;
  }
  await sleep(400);
  await auditView(app, view, vp, findings, shot, at);
  await app.run(`(__pill.showLowBandwidth({ mode: "on", rttMs: 918 }), true)`);
  await app.until(`!document.querySelector('.us-page .dcx-lb .us-row-s')`, 5_000).catch(() => {});
  await sleep(250);
  await auditView(app, `${view}, On`, vp, findings, shot && `${shot}-on`, at);
  await app.run(`(__pill.showLowBandwidth(null), true)`);
  if (!(await settingsBack(app, "Devices"))) await openSettings(app, "devices", "Devices");
  await app.until(`${usTitle} === 'Devices'`, 5_000).catch(() => {});
  return 2;
}

// Each area's name whose text starts left of its row's padding, ends past its right edge, or is cut off.
const NAV_CLIPS = `(() => {
  const out = [];
  for (const b of ${AREA_ROWS}) {
    const t = b.querySelector('.us-row-n') ?? b.querySelector(':scope > span') ?? b;
    const range = document.createRange();
    range.selectNodeContents(t);
    const r = range.getBoundingClientRect(), br = b.getBoundingClientRect();
    if (r.width < 1) continue;
    if (r.left < br.left - 0.5 || r.right > br.right + 0.5 || t.scrollWidth > t.clientWidth + 1) out.push(t.textContent.trim() + ': ' + Math.round(r.left - br.left) + 'px in, ' + Math.round(br.right - r.right) + 'px left');
  }
  return out;
})()`;

// Settings, every area at the current width: each opened from its row in the list of areas (the sidebar's body, or on
// a phone the root screen, gone back to with the page's Back each time).
async function systemParts(app, vp, findings, shot) {
  let n = 0;
  await app.run(LAYER);
  await app.run(FOUR("Claude Max"));
  await app.run(`window.__pill.openSystem?.()`);
  await app.until(`location.hash.startsWith('#/settings') && ${AREA_NAMES}.length > 0`, 10_000).catch(() => {});
  await sleep(300);
  const phone = Number(vp.split("x")[0]) <= PHONE_MAX;
  const names = await app.run(AREA_NAMES);
  const appearance = await app.run(`window.__pill.the().status?.features?.includes("feat:appearance_customization") === true`);
  if (!names.length) findings.push({ view: `Settings [${vp} ${MODE}]`, rule: "missing-view", detail: "Settings did not open its list of areas" });
  else if (JSON.stringify(names) !== JSON.stringify(AREAS.filter((a) => a !== "Appearance" || appearance))) findings.push({ view: `Settings [${vp} ${MODE}]`, rule: "fixed-tabs", detail: JSON.stringify(names) });
  // Every area's name whole: none clipped at its start or its end (a label once read "oles", "ccounts").
  for (const c of await app.run(NAV_CLIPS)) findings.push({ view: `Settings > list [${vp} ${MODE}]`, rule: "clipped-label", detail: c });
  if (phone && names.length) {
    n++;
    await auditView(app, "Settings > list", vp, findings, shot && `${shot}-nav`, { hash: /^#\/settings\/?$/, el: ".us-root" });
  }
  // The retired MCP servers area: its address, and a page under it, open Integrations with the address written over.
  for (const old of ["mcp", "mcp/github"]) {
    await app.run(`(location.hash = ${JSON.stringify(`#/settings/${old}`)}, true)`);
    const landed = await app.until(`${usTitle} === 'Integrations' && location.hash === '#/settings/integrations'`, 10_000).then(() => true, () => false);
    if (!landed) findings.push({ view: `Settings > #/settings/${old} [${vp} ${MODE}]`, rule: "missing-view", detail: `the retired MCP servers address did not open Integrations: ${JSON.stringify(await app.run(`({ hash: location.hash, title: ${usTitle} ?? null })`))}` });
  }
  await app.run(`(location.hash = '#/settings', true)`);
  await app.until(`${AREA_NAMES}.length > 0`, 5_000).catch(() => {});
  for (let i = 0; i < names.length; i++) {
    const name = names[i];
    const view = `Settings > ${name}`;
    // From its row, as the member does; where the list is not drawn beside the page (a phone gone into an area), back to it first.
    if (phone && !(await app.run(`!!document.querySelector('.us-root')`))) {
      if (!(await settingsBack(app, "Settings"))) await app.run(`(location.hash = '#/settings', true)`);
      await app.until(`!!document.querySelector('.us-root')`, 5_000).catch(() => {});
    }
    const ok = await app.run(`(() => { const b = ${AREA_ROWS}.find((b) => ${AREA_NAME_OF}(b) === ${JSON.stringify(name)}); b?.click(); return !!b; })()`);
    if (!ok || !(await app.until(`${usTitle} === ${JSON.stringify(name)}`, 10_000).then(() => true, () => false))) {
      missingView(findings, `${view} [${vp} ${MODE}]`, "the area did not open from its row", shot && `${shot}-${i}-${name.toLowerCase().replace(/[^a-z0-9]+/g, "-")}`);
      continue;
    }
    await sleep(250);
    n++;
    await auditView(app, view, vp, findings, shot && `${shot}-${i}-${name.toLowerCase().replace(/[^a-z0-9]+/g, "-")}`, AT.settings(name, AREA_IDS[name] ?? ""));
    // Open Source Licenses and its texts, at this width.
    if (name === "General") n += await licensePages(app, vp, findings, shot && `${shot}-${i}-licenses`);
    // The theme builder, at this width.
    if (name === "Appearance") n += await themeBuilder(app, vp, findings, shot && `${shot}-${i}-builder`);
    // Notifications' device and project pages, at this width.
    if (name === "Notifications") n += await notificationsPages(app, vp, findings, shot && `${shot}-${i}-notify`);
    // The ways to the hub and low-bandwidth mode's choice, at this width.
    if (name === "Devices" && !externalUrl) n += await connectionsPage(app, vp, findings, shot && `${shot}-${i}-connections`);
    // Each machine's Isolated VMs and Where new runs start, at this width.
    if (name === "Places") n += await placesTargets(app, vp, findings, shot && `${shot}-${i}-places-vm`);
    // Cloud sandboxes' live jobs: the summary, each provider's line and a provider's job settings, at this width.
    if (name === "Places") n += await placesSandboxJobs(app, vp, findings, shot && `${shot}-${i}-places-jobs`);
    // On a phone, Places' pages that were drawers (Connection, Move hub, Add cloud sandboxes) at that width too.
    if (phone && name === "Places") n += await placesDrawers(app, vp, findings, shot && `${shot}-${i}-places`);
    // On a phone, an item's own page (a harness with its banked resets, a git account) at that width too.
    if (phone) n += await detailPages(app, name, vp, findings, shot && `${shot}-${i}-page`);
    // An API provider's own page, before and after its test, at this width (main opens one at 1440).
    if (name === "Models") n += await apiProviderPage(app, vp, findings, shot && `${shot}-${i}-api`);
    // OpenCode's and Muse Code's one sign-in at the hub, each state its page draws, at this width.
    if (name === "Models") n += await accountHarnessPages(app, vp, findings, shot && `${shot}-${i}-acct`);
  }
  await app.run(`window.__pill.go({ project: null, screen: { kind: "none" } })`);
  await sleep(200);
  return n;
}

// An item's own page in this area, opened from its row, audited, and left by Back: the keyboard on the page's title
// once it opens, and back on the row that opened it after. Models: Claude Code, its one sign-in with its banked resets
// under Usage; Integrations: the demo's Cliq, a custom connection from before Wave B, from the phone's Connected rows
// (INTEGRATIONS_UNIFIED_SPEC 5.1), then a Git account's page at its address (gitAccountPage). (The Assistant's channel
// is the Assistant's own page, `#/assistant/lines`, walked with the Assistant.)
async function detailPages(app, area, vp, findings, shot) {
  const want = { Models: { name: "Harness", title: "Claude" }, Integrations: { name: "Cliq", title: "Cliq" } }[area];
  if (!want) return 0;
  const view = `Settings > ${area} > ${want.name} [${vp} ${MODE}]`;
  // The row that opens the page, as an expression.
  const row =
    area === "Models"
      ? `[...document.querySelectorAll('.us-page ul[aria-label=Harnesses] li[data-harness] .u-row')].find((b) => b.querySelector('.u-row-n')?.textContent.trim() === 'Claude')`
      : `[...document.querySelectorAll('.us-page #um-int-shelf[data-tab="connected"] :is(.us-rows > li > button.us-row, button.us-table-b)')].find((b) => (b.querySelector('.um-int-name')?.textContent ?? '').trim() === ${JSON.stringify(want.title)})`;
  if (area === "Integrations") await app.until(`!!${row}`, 10_000).catch(() => {});
  const opened = await app.run(`(() => { const b = ${row}; b?.click(); return !!b; })()`);
  if (!opened) {
    findings.push({ view, rule: "missing-view", detail: "no row opens the page" });
    return 0;
  }
  const at = area === "Models" ? `${usTitle} === 'Claude' && !!document.querySelector('.us-page .hx-page')` : `${usTitle} === ${JSON.stringify(want.title)} && !!document.querySelector('.us-page .us-sec[data-sec-name="Integration"]')`;
  if (!(await app.until(at, 10_000).then(() => true, () => false))) {
    findings.push({ view, rule: "missing-view", detail: `the row did not open its own page: ${JSON.stringify(await app.run(`({ hash: location.hash, title: ${usTitle} ?? null })`))}` });
    return 0;
  }
  await sleep(250);
  if (area === "Models" && !(await app.run(`!!document.querySelector('.us-page .hx-page .hx-seg') && !!document.querySelector('.us-page .hx-page .hx-use .bnk-r')`)))
    findings.push({ view, rule: "missing-view", detail: "Claude's page has no toggle, or no banked resets under Usage" });
  if (!(await app.run(`document.activeElement?.id === 'us-t'`))) findings.push({ view, rule: "focus", detail: "the page's title does not take the keyboard when it opens" });
  await auditView(app, `Settings > ${area} > ${want.name}`, vp, findings, shot, AT.settings(want.title, `${AREA_IDS[area]}/`));
  if (!(await settingsBack(app, area))) findings.push({ view, rule: "missing-view", detail: `its trail does not name ${area}` });
  // A list whose rows draw once their read lands hands the keyboard to the row a moment later (Settings.tsx, within
  // a second): waited for, not read once.
  const back = await app.until(`(() => { const b = ${row}; return !!b && document.activeElement === b; })()`, 1500).then(() => true, () => false);
  if (!back) {
    // Where the keyboard is instead, whether the row is drawn yet, and where the app is: the finding names it.
    const where = await app.run(`(() => { const b = ${row}; const a = document.activeElement; return { row: !!b, active: a ? (a.getAttribute('aria-label') || a.id || a.className || a.tagName) + '' : null, hash: location.hash }; })()`);
    findings.push({ view, rule: "focus", detail: "its trail does not return the keyboard to the row that opened the page " + JSON.stringify(where) });
  }
  let n = 1;
  if (area === "Integrations") n += await gitAccountPage(app, vp, findings, shot && `${shot}-git`);
  return n;
}

// A Git account's page, at its address (`#/settings/integrations/git/<account>`): standalone Git is retired
// (INTEGRATIONS_UNIFIED_SPEC 2, 7.2), so no list in Integrations draws its row any more, but a project's page still
// opens it. One the hub has, else one the lint adds; the lint's own is removed once its page is done (or never drew),
// so no later view (and no hub under --url) keeps it. Only the id the hub gave for the lint's own add is ever removed.
async function gitAccountPage(app, vp, findings, shot) {
  const view = `Settings > Integrations > Git account [${vp} ${MODE}]`;
  let mine = null;
  try {
    const got = await app.run(`(async () => {
      const p = __pill.the();
      const have = (p.list({ kind: "git_account" }) ?? []).map((k) => p.row("git_account", k)).find(Boolean);
      if (have) return { id: have.id, mine: null };
      const node = (p.list({ kind: "node" }) ?? []).map((k) => p.row("node", k)).find((n) => n && !n.revoked);
      if (!node) return { id: null, mine: null, why: "no node to sign it in on" };
      const a = await p.send("git_account.add", { forge: "github", host: "github.com", login: "lint", sign_in: { kind: "cli", node: node.id, program: "gh" } }).answer;
      if (a?.ok === false) return { id: null, mine: null, why: "the hub did not take it: " + a.reason };
      const id = a?.output?.row?.id ?? null;
      if (!id) return { id: null, mine: null, why: "the hub took it without saying its id, so the lint cannot tell it from another account and leaves it on the hub" };
      return { id, mine: id };
    })()`);
    mine = got.mine;
    if (!got.id) {
      findings.push({ view, rule: "missing-view", detail: `no git account to open: ${got.why}` });
      return 0;
    }
    await app.run(`(location.hash = ${JSON.stringify("#/settings/integrations/git/")} + ${JSON.stringify(got.id)}, true)`);
    if (!(await app.until(`!!document.querySelector('.us-page .us-sec[data-sec-name="Account"]') && / on /.test(${usTitle} ?? '')`, 10_000).then(() => true, () => false))) {
      findings.push({ view, rule: "missing-view", detail: `its page did not open at its address: ${JSON.stringify(await app.run(`({ hash: location.hash, title: ${usTitle} ?? null })`))}` });
      return 0;
    }
    await sleep(250);
    await auditView(app, "Settings > Integrations > Git account", vp, findings, shot, { hash: /^#\/settings\/integrations\/git\//, el: '.us-page .us-sec[data-sec-name="Account"]' });
    if (!(await settingsBack(app, "Integrations"))) findings.push({ view, rule: "missing-view", detail: "its trail does not name Integrations" });
    return 1;
  } finally {
    if (mine) {
      const gone = await app.run(`(async () => {
        const p = __pill.the();
        const id = ${JSON.stringify(mine)};
        const a = await p.send("git_account.remove", { git_account: id }).answer;
        const here = () => (p.list({ kind: "git_account" }) ?? []).includes(id) || !!p.row("git_account", id);
        for (let i = 0; i < 50 && here(); i++) await new Promise((r) => setTimeout(r, 100));
        return { ok: a?.ok !== false, reason: a?.reason ?? null, row: here() };
      })()`);
      if (!gone.ok || gone.row) findings.push({ view, rule: "missing-view", detail: `the lint's git account was not removed: ${JSON.stringify(gone)}` });
    }
  }
}

// OpenCode's and Muse Code's own pages at the current width, each signed in once at the hub (account-layer.mjs stands
// their sign-ins in; nothing reaches a provider): not signed in, a device code waiting, the sign-in failed, and for
// OpenCode Go (its 5-hour, Weekly and Monthly windows and the models it found) and Free. No page draws a node's own
// sign-in, Models before it is signed in, or Sign out on a first sign-in still waiting or failed. No page draws two
// model lists (#32222): the account panel lists none, the page's one Models section does, and a signed-in account
// offers Manage account (its own page) beside Sign in again and Sign out. A harness the lint
// adds is removed after, and the stand-ins taken away, so no later view sees them.
async function accountHarnessPages(app, vp, findings, shot) {
  let n = 0;
  const added = [];
  const facts = `(() => {
    const a = document.querySelector('.us-page .hx-page .acx-acct');
    const text = document.querySelector('.us-page')?.innerText ?? '';
    const buttons = [...(document.querySelector('.us-page')?.querySelectorAll('button, a.btn') ?? [])].map((b) => b.textContent.trim());
    const sections = [...(document.querySelector('.us-page .hx-page')?.querySelectorAll('h2, h3') ?? [])].filter((h) => h.textContent.trim() === 'Models').length;
    return { panel: !!a, models: !!a?.querySelector('.acx-models'), sections, manage: buttons.includes('Manage account'), signOut: buttons.includes('Sign out'), nodes: /On each (machine|node)/.test(text), code: !!document.querySelector('.us-page .acx-code'), usage: [...document.querySelectorAll('.us-page .hx-use .acx-uw .u-row-n')].map((e) => e.textContent.trim()) };
  })()`;
  try {
    const have = await app.run(`(__pill.the().list({ kind: "harness" }) ?? []).map((k) => __pill.the().row("harness", k)?.name)`);
    for (const id of ["opencode", "muse"]) {
      if (have.includes(id)) continue;
      const a = await app.run(`__pill.the().send("harness.add", { name: ${JSON.stringify(id)}, version: "1" }).answer.then((a) => a.ok !== false)`);
      if (a) added.push(id);
    }
    // In before the pages that read accounts are drawn again: Home first, so Models watches its lists through it.
    await app.run(`(location.hash = '#/', true)`);
    await sleep(300);
    await app.run(ACCOUNT_LAYER);
    await app.run(`(window.__shot.auth.opencode = { mode: "account" }, window.__shot.auth.muse = { mode: "account" }, window.__shot.tell())`);
    for (const [id, label] of [["opencode", "OpenCode"], ["muse", "Muse"]]) {
      const view = `Settings > Models > ${label}`;
      // Its own page (the address names the harness), on its Account side (the panel drawn).
      const landing = { hash: new RegExp(`^#/settings/models/${reEsc(id)}(\\?|$)`), el: ".us-page .hx-page .acx-acct" };
      await app.run(`location.hash = ${JSON.stringify(`#/settings/models/${id}`)}`);
      // On its Account side, as a member puts it there (a provider that lists it may have put it on API).
      await app.until(`${usTitle} === ${JSON.stringify(label)} && !!document.querySelector('.us-page .hx-page')`, 10_000).catch(() => null);
      await app.run(`document.querySelector('.us-page .hx-page .acx-acct') || [...document.querySelectorAll('.us-page .hx-seg [data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === 'Account')?.click()`);
      if (!(await app.until(`${usTitle} === ${JSON.stringify(label)} && !!document.querySelector('.us-page .hx-page .acx-acct')`, 10_000).then(() => true, () => false))) {
        findings.push({ view: `${view} [${vp} ${MODE}]`, rule: "missing-view", detail: "its page, with its account panel, did not open" });
        continue;
      }
      const audit = async (state, want) => {
        await sleep(300);
        const f = await app.run(facts);
        const bad = want(f);
        if (f.nodes) bad.push("a node's own sign-in beside the hub's");
        if (f.sections > 1) bad.push(`${f.sections} Models sections on one harness page`);
        for (const b of bad) findings.push({ view: `${view}, ${state} [${vp} ${MODE}]`, rule: "missing-view", detail: b });
        n++;
        await auditView(app, `${view}, ${state}`, vp, findings, shot && `${shot}-${id}-${state.replace(/[^a-z0-9]+/gi, "-").toLowerCase()}`, landing);
      };
      const unsigned = (f) => [...(f.models ? ["a model list inside the account panel"] : []), ...(f.signOut ? ["Sign out on a first sign-in"] : []), ...(f.manage ? ["Manage account before it is signed in"] : [])];
      await audit("not signed in", unsigned);
      await app.run(`[...document.querySelectorAll('.us-page .hx-page .acx-acct button')].find((b) => b.textContent.trim() === 'Sign in')?.click()`);
      await app.until(`!!document.querySelector('.us-page .acx-code')`, 8_000).catch(() => null);
      await audit("a device code waiting", (f) => [...unsigned(f), ...(f.code ? [] : ["no device code"])]);
      await app.run(`window.__shot.signIn(${JSON.stringify(id)}, "failed", "The code expired before it was entered")`);
      await app.until(`!document.querySelector('.us-page .acx-code')`, 5_000).catch(() => null);
      await audit("the sign-in failed", unsigned);
      if (id === "opencode") {
        await app.run(`(window.__shot.clearSignIns("opencode"), window.__shot.account("opencode", ${JSON.stringify(signedOpenCode(true))}))`);
        await app.until(`!!document.querySelector('.us-page .hx-use')`, 5_000).catch(() => null);
        await audit("Go", (f) => (f.usage.join("|") === "5-hour|Weekly|Monthly" && !f.models && f.manage ? [] : [`Go's page: usage ${JSON.stringify(f.usage)}, a model list in the panel ${f.models}, Manage account ${f.manage}`]));
        await app.run(`window.__shot.account("opencode", ${JSON.stringify(signedOpenCode(false))})`);
        await app.until(`!document.querySelector('.us-page .hx-use')`, 5_000).catch(() => null);
        await audit("Free", (f) => (f.usage.length === 0 && !f.models && f.manage ? [] : ["Free's page shows Usage, a model list in the panel, or no Manage account"]));
      }
    }
  } finally {
    await app.run(`window.__shot?.clear()`).catch(() => null);
    for (const id of added) await app.run(`__pill.the().send("harness.remove", { harness: ${JSON.stringify(id)} }).answer.then(() => true)`).catch(() => null);
    if (!(await settingsBack(app, "Models").catch(() => false))) await openSettings(app, "models", "Models").catch(() => null);
  }
  return n;
}

// An API provider's own page at the current width, not tested yet and then tested. Its Connection row holds the
// test's words and Test connection, the button beside the words or wrapped under them (8px below), the words 6px
// from the row's top, 12px on a phone (r5b-accounts-usage.css). The provider is the lint's own, at a port nothing
// answers on, so its test fails fast and the same way on every machine; it is removed after, so no other view sees
// it. Wrapped or not is said by `wraps`, so a run shows which state each width drew.
const LINT_API = "Lint provider";
// The harnesses it serves: none named, on purpose. Empty reads as "any" (`ApiProviderAdd`), but it serves only
// `lint-model`, which no harness asks for, so nothing is routed to it. Naming one would make it that harness's
// provider wherever the harness has no sign-in of its own (`harness_auth`, proto/src/api.rs), changing what every other
// view draws for as long as it lives, and what a hub under --url runs on.
const LINT_API_HARNESSES = [];
const wraps = new Map();
// The widths whose tested page draws Test connection wrapped under the failure's words: each one, in each mode, must,
// or the wrapped rule goes unchecked at that width while the other still holds it (1024 is logged, not held).
const WRAP_AT = ["640x900", "390x844"];
// The provider's Connection row on the ledger (Wave C, #13007): its words and Test connection at the row's end.
const CONN_EXPR = `(() => {
  const c = document.querySelector('.us-page .acx-prov li.acx-conn .u-row');
  const q = c?.querySelector('.u-row-e .u-set-v'), b = c?.querySelector('.u-row-e button');
  if (!q || !b) return null;
  const cr = c.getBoundingClientRect(), qr = q.getBoundingClientRect(), br = b.getBoundingClientRect();
  return {
    words: q.textContent.trim(), bad: q.classList.contains('fault'), busy: b.disabled, phone: !!q.closest('.phn') || document.documentElement.dataset.uAt === 'phone',
    wrapped: br.top >= qr.bottom - 0.5, gap: Math.round(br.top - qr.bottom),
    inside: br.left >= cr.left - 0.5 && br.right <= cr.right + 0.5 && qr.left >= cr.left - 0.5 && qr.right <= cr.right + 0.5,
  };
})()`;
// Where the lint's provider's own page lands: under Models, its Connection row drawn.
const PROVIDER_PAGE = { hash: /^#\/settings\/models\/./, el: ".us-page .acx-prov li.acx-conn" };
async function apiProviderPage(app, vp, findings, shot) {
  const view = `Settings > Models > API provider [${vp} ${MODE}]`;
  const phone = Number(vp.split("x")[0]) <= PHONE_MAX;
  // Its row in Models' Providers (a kit row, by the provider's name).
  const row = `document.querySelector(${JSON.stringify(`.us-page ul[aria-label=Providers] > li[data-provider="${LINT_API}"] button.u-row`)})`;
  if (!(await openSettings(app, "models", "Models"))) {
    findings.push({ view, rule: "missing-view", detail: "Models did not open" });
    return 0;
  }
  const send = (cmd, args) => `await __pill.the().send(${JSON.stringify(cmd)}, ${JSON.stringify(args)}).answer`;
  const gone = async () => {
    const a = await app.run(`(async () => { const a = ${send("api_provider.remove", { name: LINT_API })}; for (let i = 0; i < 50 && (${row}); i++) await new Promise((r) => setTimeout(r, 100)); return { ok: a?.ok !== false, reason: a?.reason ?? null, row: !!(${row}) }; })()`);
    if (!a.ok || a.row) findings.push({ view, rule: "missing-view", detail: `the lint's API provider was not removed: ${JSON.stringify(a)}` });
  };
  const added = await app.run(`(async () => {
    const a = ${send("api_provider.add", { name: LINT_API, preset: "custom", base_url: "http://127.0.0.1:9/v1", wire: "openai_compatible", models: { "lint-model": "" }, harnesses: LINT_API_HARNESSES, verify: false, key: "lint-key" })};
    for (let i = 0; i < 50 && !(${row}); i++) await new Promise((r) => setTimeout(r, 100));
    return { ok: a?.ok !== false, reason: a?.reason ?? null, row: !!(${row}) };
  })()`);
  if (!added.ok || !added.row) {
    findings.push({ view, rule: "missing-view", detail: `the lint's API provider was not added: ${JSON.stringify(added)}` });
    // Taken but never drawn: still removed, or every later width (and a --url hub) finds it there already.
    if (added.ok) await gone();
    return 0;
  }
  let n = 0;
  // The row's words, its button and where they sit, said as findings; what it drew, for the next step.
  const conn = async (state) => {
    const c = await app.run(CONN_EXPR);
    if (!c) {
      findings.push({ view, rule: "missing-view", detail: `${state}: no Connection row with its words and Test connection` });
      return null;
    }
    if (phone && !c.phone) findings.push({ view, rule: "missing-view", detail: `${state}: the page is not drawn as a phone's, so the phone's Connection rule is not exercised` });
    if (c.wrapped && Math.abs(c.gap - 8) > 1) findings.push({ view, rule: "layout", detail: `${state}: Test connection wrapped ${c.gap}px under the Connection words, not 8px` });
    if (!c.inside) findings.push({ view, rule: "layout", detail: `${state}: the Connection words or Test connection run past their row` });
    wraps.set(`${vp} ${MODE} ${state}`, c.wrapped);
    return c;
  };
  const open = async () => {
    await app.run(`${row}?.click()`);
    return unsettled(app, `.us-page .acx-prov li.acx-conn`);
  };
  const back = async () => {
    if (!(await settingsBack(app, "Models"))) await openSettings(app, "models", "Models");
  };
  try {
    const page = await open();
    if (page) {
      findings.push({ view, rule: "missing-view", detail: `the lint's API provider did not open its own page: its Connection row ${page}` });
      return n;
    }
    const before = await conn("not tested");
    if (before && before.words !== "Not tested yet") findings.push({ view, rule: "missing-view", detail: `not tested: the Connection words read ${JSON.stringify(before.words)}` });
    n++;
    await auditView(app, "Settings > Models > API provider, not tested", vp, findings, shot && `${shot}-untested`, PROVIDER_PAGE);
    // Tested: from its own button, as the member does; done once the button is back and the words say how it fared.
    const pressed = await app.run(`(() => { const b = [...document.querySelectorAll('.us-page .acx-prov li.acx-conn .u-row-e button')].find((b) => b.textContent.trim() === 'Test connection'); b?.click(); return !!b; })()`);
    if (!pressed) {
      findings.push({ view, rule: "missing-view", detail: "not tested: no Test connection button to press" });
      return n;
    }
    const done = await app
      .until(`(() => { const c = ${CONN_EXPR}; return !!c && !c.busy && c.words !== 'Not tested yet' && c.words !== 'Testing…'; })()`, 40_000)
      .then(() => true, () => false);
    if (!done) {
      findings.push({ view, rule: "missing-view", detail: `tested: the test did not come back: ${JSON.stringify(await app.run(CONN_EXPR))}` });
      return n;
    }
    const after = await conn("tested");
    // A port nothing answers on: the test fails, said in the fault's colour.
    if (after && !after.bad) findings.push({ view, rule: "missing-view", detail: `tested: a key at a port nothing answers on did not fail: ${JSON.stringify(after.words)}` });
    n++;
    await auditView(app, "Settings > Models > API provider, tested", vp, findings, shot && `${shot}-tested`, PROVIDER_PAGE);
  } finally {
    await back();
    await gone();
  }
  return n;
}

// Places' targets (spec 18 rev 6) at the current width: Where new runs start on Places itself; each machine's page
// (`#/settings/places/<node>`), whose Machine section ends in the row that says how its Isolated VMs stand; and Isolated
// VMs, its overview and each machine's settings there (on with its VMs, or unavailable and why). Besides the audit, the
// copy floor: no mid-dot, and no internal id or tool name in anything drawn, its select's options included.
const LEAKS_EXPR = `(() => {
  const r = document.querySelector('.us-page :is(.plc, .ivm)');
  if (!r) return [];
  const texts = [r.textContent, ...[...r.querySelectorAll('option, optgroup')].map((o) => o.label || o.textContent)];
  return texts.filter((t) => /·|\\b(vm|node|sandbox):|nod_|node\\.vm_|workspace\\.set_target|places\\.targets/.test(t)).map((t) => t.slice(0, 120));
})()`;
async function placesTargets(app, vp, findings, shot) {
  const view = "Settings > Isolated VMs > A machine";
  const at = `${view} [${vp} ${MODE}]`;
  let n = 0;
  if (!(await openSettings(app, "places", "Places"))) {
    findings.push({ view: at, rule: "missing-view", detail: "Places did not open" });
    return n;
  }
  await app.until(`document.querySelectorAll('.us-page .nds li.ndr').length > 0`, 10_000).catch(() => {});
  const def = await app.run(`!!document.querySelector('.us-page #pl-def select')`);
  const leaks = async (where) => {
    for (const t of await app.run(LEAKS_EXPR)) findings.push({ view: `${where} [${vp} ${MODE}]`, rule: "copy-floor", detail: `a mid-dot or an internal id on screen: ${t}` });
  };
  await leaks("Settings > Places");
  const nodes = await app.run(`[...document.querySelectorAll('.us-page .nds li.ndr')].map((tr) => tr.dataset.node).filter(Boolean)`);
  let live = 0;
  for (const [k, node] of nodes.entries()) {
    await app.run(`(location.hash = ${JSON.stringify(`#/settings/places/${node}`)}, true)`);
    if (!(await app.until(`!!document.querySelector('.us-page .us-col > section[data-sec-name="Machine"]')`, 10_000).then(() => true, () => false))) {
      findings.push({ view: at, rule: "missing-view", detail: `a machine's page did not open (${k + 1} of ${nodes.length})` });
      continue;
    }
    const row = await app.until(`(() => { const r = [...document.querySelectorAll('.us-page section[data-sec-name="Machine"] .us-row')].at(-1); return r?.querySelector('.us-row-n')?.textContent === 'Isolated VMs' && !!r.querySelector('.ivm-facts > span'); })()`, 5_000).then(() => true, () => false);
    if (!row) findings.push({ view: at, rule: "missing-view", detail: "a machine's own section does not end in its Isolated VMs, saying how they stand" });
    await leaks("Settings > Places > A machine");
    await app.run(`(location.hash = ${JSON.stringify(`#/settings/isolated-vms/${node}`)}, true)`);
    if (!(await app.until(`!!document.querySelector('.us-page .ivm [data-vm]') && !document.querySelector('.us-page .u-sk')`, 10_000).then(() => true, () => false))) {
      findings.push({ view: at, rule: "missing-view", detail: `a machine's Isolated VMs did not open (${k + 1} of ${nodes.length})` });
      continue;
    }
    await sleep(250);
    live += await app.run(`document.querySelectorAll('.us-page .us-col > section[data-sec-name="Active VMs"] .us-rows > li').length`);
    await leaks(view);
    // Its exact limits unfolded, so they are read too.
    await app.run(`(document.querySelector('.us-page .ivm-fold[aria-expanded="false"]')?.click(), true)`);
    await sleep(150);
    n++;
    await auditView(app, view, vp, findings, shot && `${shot}-${k}`, { hash: new RegExp(`^#/settings/isolated-vms/${reEsc(node)}$`), el: ".us-page .ivm [data-vm]" });
  }
  if (!nodes.length) findings.push({ view: at, rule: "missing-view", detail: "no machine to show its Isolated VMs" });
  if (!live) findings.push({ view: at, rule: "missing-view", detail: "no machine lists its active VMs" });
  if (!def) findings.push({ view: at, rule: "missing-view", detail: "no Where new runs start" });
  await openSettings(app, "places", "Places");
  return n;
}

// Cloud sandboxes with live sandbox jobs at the current width (`__pill.sandboxJobs.fixture`: three providers, jobs
// waiting, one held by Max at once, a budget nearly spent and one spent, a cooldown): Cloud sandboxes
// (`#/settings/places/sandboxes`) with its Jobs summary and Max at once box, each provider's page with its jobs line,
// and the settings of a provider behind the first with its Overflow, Wait and budget rows. Besides the audit: no
// mid-dot or raw id, the jobs lines and the summary whole (never cut), and no overflow said or offered on the first
// provider.
const SBX_NOTE = `(document.querySelector('.us-page section.us-sec[data-sec-name="Jobs"] .us-sec-note')?.textContent ?? '').trim()`;
const SBX_FLOOR = `(() => {
  const r = document.querySelector('.us-page');
  if (!r) return { cut: [], leaks: [] };
  // A phone's row of an Active list parts its facts with mid-dots (DOTTED_FACTS): those alone may.
  const said = r.cloneNode(true);
  for (const e of said.querySelectorAll('${DOTTED_FACTS}')) e.textContent = e.textContent.replaceAll(' \u00b7 ', ' ');
  return {
    cut: [...r.querySelectorAll('section.us-sec[data-sec-name="Jobs"] .us-sec-note, .us-rows .us-row-s')].filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => e.textContent.trim().slice(0, 100)),
    leaks: [said.textContent].filter((t) => /·|sbx_/.test(t)).map((t) => t.slice(0, 120)),
  };
})()`;
async function placesSandboxJobs(app, vp, findings, shot) {
  const view = "Settings > Places > Cloud sandboxes, jobs";
  const at = `${view} [${vp} ${MODE}]`;
  let n = 0;
  await app.run(`window.__pill.sandboxJobs.fixture()`);
  const floor = async (where) => {
    const got = await app.run(SBX_FLOOR);
    for (const c of got.cut) findings.push({ view: where, rule: "clipped-label", detail: c });
    for (const t of got.leaks) findings.push({ view: where, rule: "copy-floor", detail: `a mid-dot or a raw id on screen: ${t}` });
  };
  try {
    if (!(await openSettings(app, "places/sandboxes", "Cloud sandboxes"))) {
      findings.push({ view: at, rule: "missing-view", detail: "Cloud sandboxes did not open" });
      return n;
    }
    const providers = `[...document.querySelectorAll('.us-page .us-rows[aria-label=Providers] > li')]`;
    const ok = await app.until(`${providers}.length >= 3 && /jobs running/.test(${SBX_NOTE}) && !!document.querySelector('.us-page input.us-step-n')`, 10_000).then(() => true, () => false);
    if (!ok) {
      findings.push({ view: at, rule: "missing-view", detail: `no Jobs summary with its Max at once box for three providers: ${JSON.stringify(await app.run(`({ note: ${SBX_NOTE}, providers: ${providers}.length })`))}` });
      return n;
    }
    await floor(at);
    n++;
    await auditView(app, view, vp, findings, shot, AT.settings("Cloud sandboxes", "places/sandboxes$"));
    // Each provider's page: its jobs line, and the settings of the first one behind a heavy-job provider. Overflow is
    // said and offered only there (`behindHeavy`): never on the first, nor on the first to take heavy jobs (the demo's
    // own takes none, so the stand-in's Spare pool is that one and Burst pool, behind it, has the settings).
    const count = await app.run(`${providers}.length`);
    const lines = [];
    const overflows = [];
    let heavySeen = false;
    let settingsSeen = false;
    for (let k = 0; k < count; k++) {
      if (k) await openSettings(app, "places/sandboxes", "Cloud sandboxes");
      const name = await app.run(`(() => { const li = ${providers}[${k}]; const b = li?.querySelector('button.us-row'); b?.click(); return li?.querySelector('.us-row-n')?.textContent.trim() ?? null; })()`);
      if (!name || !(await app.until(`${usTitle} === ${JSON.stringify(name)} && /^\\d+ (?:of \\d+|running, unlimited)/.test(${SBX_NOTE})`, 10_000).then(() => true, () => false))) {
        findings.push({ view: `${view} > a provider [${vp} ${MODE}]`, rule: "missing-view", detail: `a provider's page did not open with its jobs line (${name})` });
        lines.push("");
        continue;
      }
      const line = await app.run(SBX_NOTE);
      lines.push(line);
      await floor(`${view} > a provider [${vp} ${MODE}]`);
      const heavy = await app.run(`[...document.querySelectorAll('.us-page .us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === 'Use for heavy jobs')?.querySelector('[role=switch]')?.getAttribute('aria-checked') === 'true'`);
      const behind = heavySeen;
      heavySeen ||= heavy;
      const labels = await app.run(`[...document.querySelectorAll('.us-page section.us-sec[data-sec-name="Jobs"] .us-row-n')].map((l) => l.textContent.trim())`);
      const offered = labels.includes("Overflow");
      overflows.push(offered);
      if (offered !== behind)
        findings.push({ view: `${view} > a provider [${vp} ${MODE}]`, rule: "copy-floor", detail: `${name}: overflow ${offered ? "offered" : "not offered"} ${behind ? "behind" : "with no"} heavy-job provider above it` });
      if (/overflow/i.test(line) !== (behind && heavy))
        findings.push({ view: `${view} > a provider [${vp} ${MODE}]`, rule: "copy-floor", detail: `${name}: overflow ${behind && heavy ? "not said" : "said"} on its jobs line: ${line}` });
      if (behind && !settingsSeen) {
        settingsSeen = true;
        const all = await app.run(`[...document.querySelectorAll('.us-page .us-rows .us-row-n')].map((l) => l.textContent.trim())`);
        for (const want of ["Max jobs at once", "Overflow", "Daily minutes", "Monthly minutes"])
          if (!all.includes(want)) findings.push({ view: `${view} > provider settings [${vp} ${MODE}]`, rule: "missing-view", detail: `no ${want}: ${JSON.stringify(all)}` });
        n++;
        await auditView(app, `${view} > provider settings`, vp, findings, shot && `${shot}-sheet`, AT.settings(name, "places/sandboxes/."));
      }
    }
    if (lines.length < 3 || lines.some((l) => !l)) findings.push({ view: at, rule: "missing-view", detail: `a provider without its jobs line: ${JSON.stringify(lines)}` });
    if (!settingsSeen) findings.push({ view: at, rule: "missing-view", detail: `no provider behind a heavy-job provider, so no overflow settings checked: ${JSON.stringify(overflows)}` });
    for (const want of ["held by Max at once", "out of capacity"])
      if (!lines.some((l) => l.includes(want))) findings.push({ view: at, rule: "missing-view", detail: `no jobs line says ${want}: ${JSON.stringify(lines)}` });
  } finally {
    await app.run(`window.__pill.sandboxJobs.clear()`);
    await sleep(150);
  }
  return n;
}

// Places' pages that were drawers, at the current width: Connection, Move hub (its first step), and Add cloud
// sandboxes' Attach a plugin (the custom plugin's form) and boat.dev; at 1440 Add node too. One that does not open is a
// finding.
async function placesDrawers(app, vp, findings, shot, more = []) {
  let n = 0;
  const pages = [...more, ["Connection", "places/connection", "Connection", "connection"], ["Move hub", "places/move", "Move hub", "move-hub"], ["Add sandbox provider, attach a plugin", "places/sandboxes/add/attach", "Attach a plugin", "add-sandbox"], ["Add sandbox provider, boat.dev", "places/sandboxes/add/boat", "boat.dev", "add-boat"]];
  for (const [name, path, title, slug] of pages) {
    if (!(await openSettings(app, path, title))) {
      findings.push({ view: `Settings > Places > ${name} [${vp} ${MODE}]`, rule: "missing-view", detail: `${name} did not open (${path})` });
      continue;
    }
    await sleep(300);
    n++;
    await auditView(app, `Settings > Places > ${name}`, vp, findings, shot && `${shot}-${slug}`, AT.settings(title, `${path}$`));
  }
  await openSettings(app, "places", "Places");
  return n;
}

// Fleet updates (spec 19) on the stand-in fleet (`__pill.fleet.fixture`), at the current width: the "Update
// available" banner over Home, Updates (`#/settings/updates`) with a release found, What's new leading with its notes
// (and again while its update rolls), its Update
// confirmation, a rollout under way
// with its nodes, one the breaker halted, one whose hub hands over its raw words, and the quiet "Updating the hub…"
// over Home. Besides the audit, the copy floor: no mid-dot, no channel named, and none of a hub's or a node's own
// words (an address, an OS error, an order's id, a quoted version or a build's commit).
// The release track row names its tracks (Stable, Redpill) by design: it is read with every other pattern but those two.
// It is drawn only on a hub that offers Redpill (`redpill: true` on the stand-in: available and rolling here), and
// must be absent on a default hub (halted and raw here).
const UPDATE_LEAKS = `(() => {
  const without = (e) => { if (!e) return null; const c = e.cloneNode(true); c.querySelectorAll('[data-row=track]').forEach((r) => r.remove()); return c; };
  const at = [document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update]'), document.querySelector('.uph'), without(document.querySelector('.us-page .us-col:is([aria-label="Updates"], [aria-label="What\\'s new"])')), document.querySelector('.pcf')].filter(Boolean);
  const leaks = at.map((e) => e.textContent).filter((t) => /\u00b7|\\bstable\\b|\\bchannel\\b|fleet\\.|nod_|upd-|:\\/\\/|os error|"|\\+g[0-9a-f]|-g[0-9a-f]{7}/i.test(t));
  const track = [...document.querySelectorAll('.us-page .us-col[aria-label="Updates"] [data-row=track]')].map((e) => e.textContent).filter((t) => /\u00b7|fleet\\.|nod_|upd-|:\\/\\/|os error|"|\\+g[0-9a-f]|-g[0-9a-f]{7}/i.test(t));
  return [...leaks, ...track].map((t) => t.slice(0, 120));
})()`;
/**
 * Files (#/files, U4-F): the root (the machine picker, its places and the project folders), a project's folder as flat
 * rows, and a text file open (beside the rows on a wide window, a page of its own on a phone).
 */
async function filesViews(app, vp, findings, shot) {
  let n = 0;
  await app.run(`window.__pill.go({ project: null, screen: { kind: "files" } })`);
  // The root's machine is the last used or the first online: Studio server holds the demo's project folders.
  const machine = `document.querySelector('.main .fx-root .fx-machine select')`;
  if (await app.until(`!!${machine} && [...${machine}.options].some((o) => o.textContent === 'Studio server')`, 20_000).then(() => true, () => false))
    await app.run(`(() => { const s = ${machine}; const o = [...s.options].find((o) => o.textContent === 'Studio server'); if (o && s.value !== o.value) { s.value = o.value; s.dispatchEvent(new Event('change', { bubbles: true })); } return true; })()`);
  // A project's folder is a row of the root's Project folders, named by its project, its path under it.
  const jump = `[...document.querySelectorAll('.main .fx-root ul[aria-label="Project folders"] .u-row')].find((b) => (b.getAttribute('aria-label') ?? '').endsWith('/Film'))`;
  const ok = await app.until(`!!${jump}`, 20_000).then(() => true, () => false);
  n++;
  await auditView(app, "Files", vp, findings, shot && `${shot}-home`, { hash: /^#\/files(\/|\?|$)/, el: ".main .fx-root" });
  if (!ok) {
    missingView(findings, `Files [${vp} ${MODE}]`, "no project folder on the root", shot && `${shot}-folder`, shot && `${shot}-file`);
    return n;
  }
  await app.run(`${jump}.click()`);
  const row = `[...document.querySelectorAll('.main :is(.fx-t tbody .fx-n, .fx-rows li .fx-n)')].find((b) => (b.querySelector('.u-row-n') ?? b).textContent.trim() === 'Shot list.txt')`;
  if (!(await app.until(`!!${row}`, 20_000).then(() => true, () => false))) {
    missingView(findings, `Files [${vp} ${MODE}]`, "no rows in a project's folder", shot && `${shot}-folder`, shot && `${shot}-file`);
    return n;
  }
  await sleep(200);
  n++;
  await auditView(app, "Files", vp, findings, shot && `${shot}-folder`, { hash: /^#\/files\/./, el: ".main :is(.fx-t tbody .fx-n, .fx-rows li .fx-n)", text: /Shot list\.txt/ });
  await app.run(`${row}?.click()`);
  // The file opens in the Deliverable Surface (DL-2C): beside the rows on a wide window, a page of its own on a phone;
  // a text file is open once its adapter has drawn its text (highlighted, plain, or a window of it).
  const FILE = ".main .dlv .dla :is(.pz-c, .dla-plain, .dla-md-body)";
  if (!(await app.until(`!!document.querySelector('${FILE}')`, 15_000).then(() => true, () => false))) missingView(findings, `Files > a file [${vp} ${MODE}]`, "the file did not open", shot && `${shot}-file`);
  else {
    await sleep(300);
    n++;
    await auditView(app, "Files > a file", vp, findings, shot && `${shot}-file`, { hash: /^#\/files\/./, el: FILE });
  }
  await app.run(`document.querySelector('.main .dlv .dlv-bar .dlv-close')?.click()`);
  await sleep(200);
  return n;
}

async function fleetViews(app, vp, findings, shot) {
  let n = 0;
  // The leak floor reads the view once it has landed (auditView's `after`), never the screen before it.
  const leaks = async (view) => (await app.run(UPDATE_LEAKS)).map((t) => ({ view, rule: "copy-floor", detail: `a mid-dot, a channel or an internal name on screen: ${t}` }));
  const audit = async (name, slug, want) => {
    n++;
    await auditView(app, name, vp, findings, shot && `${shot}-${slug}`, want, { after: leaks });
  };
  // `redpill`: a hub that offers the Redpill track (`PILL_HUB_REDPILL`), so the release track row is drawn and
  // audited; without it the row is hidden, as on a default hub, and that layout is audited too.
  // `scope`: what the release touches (`hub`: the hub's alone, no machine in its rollout; `local`: the hub's alone,
  // interrupting the threads of the node on its own machine). `more`: the stand-in's other options.
  const UPD = `.us-page .us-col[aria-label="Updates"]`;
  // Where each lands: Home with its banner, Updates (its column), the release notes, the Update confirmation, and the
  // sync's own surfaces (the first sync's gate, the column's strip or the top's hairline, a phone's pill).
  const ON_UPDATES = { hash: /^#\/settings\/updates$/, el: UPD };
  const HOME_WITH = (el) => ({ hash: AT.home.hash, el });
  const updates = async (state, raw = false, redpill = false, scope = "nodes", more = {}) => {
    await app.run(`window.__pill.fleet.fixture(${JSON.stringify({ state, nodes: 24, raw, redpill, scope, ...more })})`);
    const view = `Settings > Updates, ${state} [${vp} ${MODE}]`;
    const ok = (await openSettings(app, "updates", "Updates")) && (await app.until(`!!document.querySelector(${JSON.stringify(UPD)})`, 10_000).then(() => true, () => false));
    if (!ok) findings.push({ view, rule: "missing-view", detail: "Updates did not open" });
    const track = `!!document.querySelector(${JSON.stringify(`${UPD} [data-row=track]`)})`;
    if (ok && redpill && !(await app.until(track, 10_000).then(() => true, () => false))) findings.push({ view, rule: "missing-view", detail: "no release track row on a hub that offers Redpill" });
    if (ok && !redpill && (await app.run(track))) findings.push({ view, rule: "copy-floor", detail: "the release track row on a hub that does not offer Redpill" });
    await sleep(state === "available" ? 250 : 600);
    return ok;
  };
  // Between states, away from Settings, so each opens Updates afresh.
  const closeSystem = async () => {
    await app.run(`window.__pill.go({ project: null, screen: { kind: "none" } })`);
    await sleep(250);
  };
  await app.run(`window.__pill.go({ project: null, screen: { kind: "none" } })`);
  await app.run(`window.__pill.fleet.fixture({ state: "available" })`);
  await sleep(300);
  await audit("Home + update available", "banner", HOME_WITH(".u-toast-item:not([data-leaving]) .u-toast-card[data-update=available]"));
  if (await updates("available", false, true)) {
    await audit("Settings > Updates, available", "available", ON_UPDATES);
    // What's new leads with the release found: its facts and Status, then its notes, every group folded in them open
    // (headline, headings, items, groups).
    if (await openSettings(app, "updates/whats-new", "What's new")) {
      await app.until(`!!document.querySelector('.us-page .us-col[aria-label="What\\'s new"] .upr .pfnb')`, 10_000).catch(() => {});
      await app.run(`document.querySelectorAll('.us-page details.pfn, .us-page details.pfn-g').forEach((d) => d.setAttribute('open', ''))`);
      await sleep(150);
      if (!(await app.run(`!!document.querySelector('.us-page [data-release-status]')`))) findings.push({ view: `Settings > Updates, what's new (available) [${vp} ${MODE}]`, rule: "missing-view", detail: "What's new did not lead with the release found" });
      await audit("Settings > Updates, what's new (available)", "notes", AT.settings("What's new", "updates/whats-new"));
      if (!(await settingsBack(app, "Updates"))) await openSettings(app, "updates", "Updates");
    } else findings.push({ view: `Settings > Updates, what's new (available) [${vp} ${MODE}]`, rule: "missing-view", detail: "What's new did not open" });
    await app.until(`!!document.querySelector(${JSON.stringify(UPD)})`, 10_000).catch(() => {});
    await app.run(`[...document.querySelectorAll('.us-page section.upv button')].find((b) => b.textContent.trim() === 'Update')?.click()`);
    await sleep(400);
    if (await app.run(`!!document.querySelector('.pcf')`)) {
      await audit("Settings > Updates > Update", "confirm", { hash: /^#\/settings\/updates/, el: ".pcf" });
      await app.run(`document.querySelector('.pcf [data-cancel]')?.click()`);
      await sleep(300);
    } else findings.push({ view: `Settings > Updates > Update [${vp} ${MODE}]`, rule: "missing-view", detail: "no confirmation" });
  }
  await closeSystem();
  // Rolling on a hub that offers Redpill: the track row drawn disabled under a live rollout. Halted on a default hub:
  // the row hidden.
  for (const [state, redpill] of [["rolling", true], ["halted", false]]) {
    if (await updates(state, false, redpill)) {
      await audit(`Settings > Updates, ${state}`, state, ON_UPDATES);
      // While it rolls, What's new leads with the release it takes: Status "Updating" over its notes.
      if (state === "rolling") {
        if (await openSettings(app, "updates/whats-new", "What's new")) {
          await app.until(`document.querySelector('.us-page [data-release-status]')?.textContent === 'Updating'`, 10_000).catch(() => findings.push({ view: `Settings > Updates, what's new (rolling) [${vp} ${MODE}]`, rule: "missing-view", detail: "no Status Updating" }));
          await audit("Settings > Updates, what's new (rolling)", "notes-rolling", AT.settings("What's new", "updates/whats-new"));
        } else findings.push({ view: `Settings > Updates, what's new (rolling) [${vp} ${MODE}]`, rule: "missing-view", detail: "What's new did not open" });
      }
    }
    await closeSystem();
  }
  if (await updates("halted", true)) await audit("Settings > Updates, a hub's raw words", "raw", ON_UPDATES);
  await closeSystem();
  // The machines' catch-up, stopped by the breaker: its failed and rolled back machines say so, in the wide table.
  if (await updates("halted", false, false, "catchup")) await audit("Settings > Updates, a machine catch-up stopped", "catchup-halted", ON_UPDATES);
  await closeSystem();
  // The hub's alone: offered with no word of interrupting, and its rollout with no machine count or list.
  if (await updates("available", false, false, "hub")) await audit("Settings > Updates, a hub-only release", "hub-only", ON_UPDATES);
  await closeSystem();
  if (await updates("rolling", false, false, "hub")) await audit("Settings > Updates, the hub updating", "hub-rolling", ON_UPDATES);
  await closeSystem();
  // How far an update has come, said by a fleet that says its stages: each machine's in words, the bar weighted, the
  // steps (Machines, Hub, Done); one machine, its whole count at the row's end ("0 of 1 machine", never "0 o…"); and
  // the hub's own wave, its stage on its step.
  if (await updates("rolling", false, false, "nodes", { progress: true })) await audit("Settings > Updates, rolling with stages", "rolling-stages", ON_UPDATES);
  await closeSystem();
  if (await updates("rolling", false, false, "nodes", { nodes: 1, wave: 0, away: false })) await audit("Settings > Updates, one machine updating", "one-machine", ON_UPDATES);
  await closeSystem();
  if (await updates("rolling", false, false, "nodes", { nodes: 6, wave: 4, away: false, progress: true })) await audit("Settings > Updates, the hub's wave", "hub-wave", ON_UPDATES);
  await closeSystem();
  // The hub's alone, but its swap cuts the threads of the node on its machine: said beside "Hub update".
  if (await updates("available", false, false, "local")) await audit("Settings > Updates, a hub-only release that interrupts", "hub-local", ON_UPDATES);
  await closeSystem();
  // Done, the hub's own update skipped: why, in its own quiet part.
  if (await updates("done", false, false, "hub", { hubSkipped: "desktop_managed" })) await audit("Settings > Updates, the hub not updated", "hub-skipped", ON_UPDATES);
  await closeSystem();
  if (await updates("done")) await audit("Settings > Updates, done with machines away", "done", ON_UPDATES);
  await closeSystem();
  await app.run(`window.__pill.fleet.clear()`);
  await app.run(`window.__pill.go({ project: null, screen: { kind: "none" } })`);
  await app.run(`window.__pill.showUpdating?.("0.3.0")`);
  await sleep(300);
  await audit("Home + Updating the hub", "updating", HOME_WITH(".uph[data-updating]"));
  await app.run(`window.__pill.showUpdating?.(null)`);
  await sleep(150);
  // Connecting and syncing (`shell/InitialSync.tsx`): a newly paired device's first sync over the app (connecting
  // through pill.link, syncing with counts, the hub out of reach), then the rest of it behind the app.
  for (const [name, tag, state, el] of [
    ["First sync, connecting", "sync-connecting", { phase: "connecting", viaRelay: true }, ".isg .isgw"],
    ["First sync, syncing", "sync-core", { phase: "core", rows: 1420, totalRows: 10175 }, ".isg .isgw"],
    ["First sync, can't reach the hub", "sync-offline", { phase: "offline" }, ".isg .isgw"],
    ["Home + syncing history", "sync-history", { phase: "history", rows: 6512, totalRows: 10175 }, ".syb, .sy-st:not([hidden]), .sy-off:not([hidden])"],
  ]) {
    if (!(await app.run(`typeof window.__pill.showSync === "function"`))) break;
    await app.run(`window.__pill.showSync(${JSON.stringify(state)})`);
    await sleep(300);
    await audit(name, tag, HOME_WITH(el));
  }
  // A phone on a screen (the column and the health mark put away): the sync said in the screen's own header (the
  // hairline along its foot, the words at its end), and offline one bar right under it with Try again (#19262). A new
  // thread's screen, so what is audited is the header and the bar under it, not a thread's own content.
  if (await app.run(`innerWidth <= 600 && typeof window.__pill.showSync === "function"`)) {
    await app.run(`window.__pill.go({ project: null, screen: { kind: "new" } })`);
    await sleep(500);
    for (const [name, tag, state] of [
      ["New thread + syncing", "sync-chrome", { phase: "history", initial: false, rows: 6512, totalRows: 10175 }],
      ["New thread + offline", "sync-chrome-offline", { phase: "offline", initial: false }],
    ]) {
      await app.run(`window.__pill.showSync(${JSON.stringify(state)})`);
      await sleep(400);
      // Nothing floats over a screen: syncing, the hairline under the header and the words in it; offline, the bar.
      await audit(name, tag, { hash: /^#\/new$/, el: ".syb, .sy-st:not([hidden]), .sy-off:not([hidden])" });
    }
    await app.run(`window.__pill.go({ project: null, screen: { kind: "none" } })`);
  }
  await app.run(`window.__pill.showSync?.(null)`);
  await sleep(150);
  return n;
}

// "Update ready" and the offline bar up together (waves/active #20476 Note 1), on Home and on the Inbox (a kit page's
// bar): the toast that stays stands under the offline bar, never over "Offline" or "Try again", and a press on either
// reaches it. The toast is the stand-in's (`showUpdate`), offline put up by hand (`showSync`).
const UPDATE_OFFLINE = `(() => {
  const shown = (e) => !!e && e.getClientRects().length > 0 && e.checkVisibility({ visibilityProperty: true });
  const card = document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update]')?.closest('.u-toast-item');
  const off = [...document.querySelectorAll('.sy-off')].find(shown);
  if (!card || !off) return [\`no \${card ? 'offline bar' : 'update toast'}\`];
  const c = card.getBoundingClientRect();
  const o = off.getBoundingClientRect();
  const out = [];
  if (c.left < o.right - 1 && c.right > o.left + 1 && c.top < o.bottom - 1 && c.bottom > o.top + 1) out.push(\`the update toast (\${Math.round(c.top)}-\${Math.round(c.bottom)}) over the offline bar (\${Math.round(o.top)}-\${Math.round(o.bottom)})\`);
  for (const e of off.querySelectorAll('.sy-offw, .sy-offb')) {
    const r = e.getBoundingClientRect();
    const at = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
    if (!at || !(e.contains(at) || at.contains(e))) out.push(\`\${e.textContent.trim()} not pressable: \${at?.className || at?.tagName}\`);
  }
  return out;
})()`;
// Where the offline bar and the update toast are drawn, and the bar's measured foot: the same across reads once
// SyncChromeHost has placed the bar (it measures on the next frame, and again 250 and 800ms on) and the deck has eased
// under it (the stack's `top`).
const OFFLINE_PLACED = `JSON.stringify([
  document.documentElement.style.getPropertyValue("--u-sy-off-foot"),
  ...[...document.querySelectorAll(".sy-off, .u-toast-item .u-toast-card[data-update]")].map((e) => {
    const r = e.getBoundingClientRect();
    return [e.className, Math.round(r.top), Math.round(r.left), Math.round(r.width), Math.round(r.height)];
  }),
])`;
// SyncChromeHost measures the bar on the next frame and again 250 and 800ms after offline is put up (InitialSync.tsx,
// `late`), and a measure sets its place with no transition (MOVES_EXPR never sees it): no read before the last of them
// counts, or two equal reads 0.3s in pass a bar that the 800ms measure then moves.
const LATE_MEASURE_MS = 1000;
/** Reads offlinePlaced takes at least before it says the bar or the toast never stopped, however long each one took. */
const PLACED_READS = 4;
/**
 * At rest: past SyncChromeHost's last measure (`since`, when offline was put up, plus LATE_MEASURE_MS), every finite
 * animation run out, and the bar and the toast where they were on the read before. False: still moving after 3s more
 * and PLACED_READS reads. Never on the 3s alone: settleAnimations takes up to 3s itself, so on a loaded box whose
 * frames stall one settle spent them all, and a bar read once, compared with nothing, was said to be moving (Home +
 * update + offline [390x844 paper], once in 1,670 views). `reads`: each place read before the one that matched, for the
 * caller to say.
 */
export async function offlinePlaced(app, since, reads = []) {
  await sleep(Math.max(0, since + LATE_MEASURE_MS - Date.now()));
  for (const until = Date.now() + 3000; reads.length < PLACED_READS || Date.now() < until; ) {
    await settleAnimations(app);
    const now = await app.run(OFFLINE_PLACED);
    if (now === reads.at(-1)) return true;
    reads.push(now);
    await sleep(120);
  }
  return false;
}
/**
 * `expr` read at rest, as acrossScroll reads a step: a read that an animation or a transition started under or that
 * ends with a finite one running (MOVES_EXPR), or that the bar or the toast moved under (OFFLINE_PLACED, a measure
 * moving it with no transition), is taken again once settled, MOVED_REREADS more times at most; at settleAnimations'
 * bound it is taken once more, past the bound, and that read stands.
 */
export async function offlineStillRead(app, expr) {
  const state = `[${MOVES_EXPR}, ${OFFLINE_PLACED}]`;
  for (let tries = 0; ; tries++) {
    const [before, placed] = (await app.run(state)) ?? [];
    const got = await app.run(expr);
    const [after, still] = (await app.run(state)) ?? [];
    if (tries >= MOVED_REREADS || (!after?.running && after?.n === before?.n && still === placed)) return got;
    // Moving still at settleAnimations' bound: one read more, past the bound, stands (never the one from before it).
    if ((await settleAnimations(app)) === false) return app.run(expr);
  }
}
async function updateOfflineViews(app, vp, findings, shot) {
  if (!(await app.run(`typeof window.__pill.showSync === "function" && typeof window.__pill.showUpdate === "function"`))) return 0;
  let n = 0;
  // `showSync` is async (it imports InitialSync): `run` holds its promise on the page until it settles (evalInSession).
  const sync = (state) => app.run(`Promise.resolve(window.__pill.showSync(${JSON.stringify(state)})).then(() => true)`);
  // Read at rest (offlineStillRead): the overlap and the presses are measured on the bar and the toast where they stay.
  const clear = async (view) => (await offlineStillRead(app, UPDATE_OFFLINE)).map((detail) => ({ view, rule: "update-covers-offline", detail }));
  for (const [name, slug, screen, want] of [
    ["Home + update + offline", "home", { kind: "none" }, { hash: AT.home.hash, el: ".sy-off:not([hidden])" }],
    ["Inbox + update + offline", "inbox", { kind: "needs" }, { hash: AT.inbox.hash, el: ".sy-off:not([hidden])" }],
  ]) {
    const view = `${name} [${vp} ${MODE}]`;
    const shotName = shot && `${shot}-${slug}`;
    await sync(null);
    await app.run(`window.__pill.go({ project: null, screen: ${JSON.stringify(screen)} })`);
    // Not on its page: said (missing-view) and skipped, never audited on whatever screen is up with the bar alone as
    // its landmark.
    if (!(await landed(app, AT[slug], view, findings))) {
      dropShots(shotName);
      continue;
    }
    await app.run(`window.__pill.showUpdate("lint")`);
    await sync({ phase: "offline", initial: false });
    const since = Date.now();
    // The deck eases under the bar (its `top`'s own move): read once the bar and the toast have stopped moving, and
    // said if they never do (the overlap is then read on a bar still on its way).
    const reads = [];
    if (!(await offlinePlaced(app, since, reads))) findings.push({ view, rule: "update-covers-offline", detail: `the offline bar or the update toast still moving ${Math.round((Date.now() - since) / 1000)}s after offline was put up (${reads.length} reads, the last two ${reads.slice(-2).join(" then ")}): read where it was` });
    n++;
    await auditView(app, name, vp, findings, shotName, want, { after: clear });
  }
  await app.run(`window.__pill.showUpdate(null)`);
  await sync(null);
  await app.run(`window.__pill.go({ project: null, screen: { kind: "none" } })`);
  await sleep(150);
  return n;
}

// What's New (the kit sheet `.u-sheet.wnx-sheet`) at the current width, from stand-in feeds: a jump across five releases
// come up by itself (its highlights alone, S10), the same opened by hand with every section unfolded (Earlier updates
// among them), a Redpill release opened by hand with Earlier updates open, and a track with no notes yet. Besides the audit, the copy floor: no mid-dot, and every <details> keeps its body in an inner wrapper.
const WN_ITEM = (id, title) => ({ id, title, description: "A plain line about what changed, long enough to wrap on a phone's width." });
const WN_RELEASE = (version, n, extra = {}) => ({
  version,
  released_at: "2026-12-09",
  title: n === 6 ? "Calmer threads and a steadier hub" : `Release ${version}`,
  summary: "Threads switch faster, finished work steps aside, and the hub keeps every node current on its own.",
  highlights: [WN_ITEM(`h${n}a`, `Highlight ${n}a`), WN_ITEM(`h${n}b`, `Highlight ${n}b`)],
  sections: [
    { id: "fixes", title: "Improvements & Fixes", items: [WN_ITEM(`f${n}`, `Fix ${n}`), WN_ITEM("shared", "A fix said in many releases")] },
    { id: "agents", title: "Agents", items: [WN_ITEM(`a${n}`, `Agent change ${n}`)] },
  ],
  ...extra,
});
const WN_JUMP = { schema: 1, channel: "stable", current_version: "1.6.0", releases: [6, 5, 4, 3, 2, 1].map((n) => WN_RELEASE(`1.${n}.0`, n)) };
const WN_REDPILL = { schema: 1, channel: "redpill", current_version: "0.1.0-redpill.6", releases: [6, 5, 4].map((n) => WN_RELEASE(`0.1.0-redpill.${n}`, n)) };
const WN_FLOOR = `(() => {
  const d = document.querySelector('.u-sheet.wnx-sheet');
  if (!d) return ['(no sheet)'];
  const out = [];
  if (/\u00b7/.test(d.textContent)) out.push('a mid-dot');
  for (const det of d.querySelectorAll('details')) if (det.children.length !== 2 || det.lastElementChild.tagName !== 'DIV') out.push('a <details> without an inner wrapper: ' + det.className);
  return out;
})()`;
async function whatsNewViews(app, vp, findings, shot) {
  let n = 0;
  // Over Home: the sheet moves no address.
  // The sheet's floor reads it once it has landed (auditView's `after`).
  const floor = async (view) => (await app.run(WN_FLOOR)).map((detail) => ({ view, rule: "copy-floor", detail }));
  const audit = async (name, slug, el = ".u-sheet.wnx-sheet") => {
    n++;
    await auditView(app, name, vp, findings, shot && `${shot}-${slug}`, { hash: AT.home.hash, el }, { after: floor });
  };
  const close = async () => {
    await app.run(`window.__pill.closeWhatsNew?.()`);
    await sleep(250);
  };
  const SHEET = `document.querySelector('.u-sheet.wnx-sheet')`;
  const section = (title) => `[...document.querySelectorAll('.u-sheet.wnx-sheet details.wnx-s')].find((d) => d.querySelector('.wnx-st')?.textContent.trim() === ${JSON.stringify(title)})`;
  await app.run(`window.__pill.go({ project: null, screen: { kind: "none" } })`);
  // It comes up by itself only on a free page (R-1): no field with the focus, no key or press in the last second.
  await app.run(`(document.activeElement?.blur?.(), true)`);
  await sleep(1100);
  const kind = await app.run(`window.__pill.whatsNew?.auto(${JSON.stringify(WN_JUMP)}, { lastSeen: "1.1.0", updatedFrom: null }) ?? 'missing'`);
  const ok = kind === "show" && (await app.until(`!!document.querySelector('.u-sheet.wnx-sheet .wnx[data-auto]')`, 8_000).then(() => true, () => false));
  if (!ok) {
    findings.push({ view: `What's New [${vp} ${MODE}]`, rule: "missing-view", detail: `the update did not come up by itself (${kind})` });
    return n;
  }
  await sleep(450);
  await audit("What's New, a jump of five releases", "jump", ".u-sheet.wnx-sheet .wnx[data-auto]");
  await close();
  // The same jump opened by hand: the rest of the notes folded under it, each section opened.
  await app.run(`window.__pill.openWhatsNew(${JSON.stringify(WN_JUMP)})`);
  if (await app.until(`!!${section("Earlier updates")}`, 5_000).then(() => true, () => false)) {
    await app.run(`(document.querySelectorAll('.u-sheet.wnx-sheet details.wnx-s').forEach((d) => d.setAttribute('open', '')), true)`);
    await sleep(300);
    await audit("What's New, every section open", "expanded");
  } else findings.push({ view: `What's New, opened by hand [${vp} ${MODE}]`, rule: "missing-view", detail: "no Earlier updates" });
  await close();
  await app.run(`window.__pill.openWhatsNew(${JSON.stringify(WN_REDPILL)})`);
  if (await app.until(`!!${section("Earlier updates")}`, 5_000).then(() => true, () => false)) {
    await app.run(`${section("Earlier updates")}.setAttribute('open', '')`);
    await sleep(400);
    await audit("What's New, Redpill opened by hand with Earlier updates", "redpill");
  } else findings.push({ view: `What's New, Redpill [${vp} ${MODE}]`, rule: "missing-view", detail: "no Earlier updates" });
  await close();
  await app.run(`window.__pill.openWhatsNew({ schema: 1, channel: "stable", current_version: "1.6.0", releases: [] })`);
  if (await app.until(`${SHEET}?.querySelector('.wnx-sum')?.textContent.trim() === 'No release notes yet for this track.'`, 5_000).then(() => true, () => false)) {
    await sleep(400);
    await audit("What's New, no notes yet", "empty");
  } else findings.push({ view: `What's New, no notes [${vp} ${MODE}]`, rule: "missing-view", detail: "the empty state did not open" });
  await close();
  return n;
}

// The iOS / Android app's signed UI update (shell/MobileOtaModal.tsx, settings/MobileOtaSection.tsx), put up by hand over
// the web's app (`showMobileOta`): the window as it comes up, after a refused swap (the web takes none), and Settings'
// Mobile app with its three actions, then as Reset asks before it loses a message.
const OTA_MOCK = { channel: "redpill", nativeVersion: "1.0.2", bundledVersion: "1.0.2-redpill.1", activeVersion: "1.0.2-redpill.2", usingOta: true, lastCheckedAt: 1, staged: { version: "1.0.2-redpill.3", commit: "abc", manifestSeq: 7, publishedAt: 1, headline: "A faster Inbox", notes: "- **Inbox opens at once**\n- **Search finds files by name**" } };
async function mobileOtaViews(app, vp, findings, shot) {
  let n = 0;
  const audit = async (name, slug, at) => {
    n++;
    await sleep(450);
    await auditView(app, name, vp, findings, shot && `${shot}-${slug}`, at);
  };
  const missing = (view, detail) => findings.push({ view: `${view} [${vp} ${MODE}]`, rule: "missing-view", detail });
  const inTime = (expr) => app.until(expr, 5_000).then(() => true, () => false);
  await app.run(`window.__pill.go({ project: null, screen: { kind: "none" } })`);
  await app.run(`(window.__pill.showMobileOta(${JSON.stringify(OTA_MOCK)}), true)`);
  if (await inTime(`!!document.querySelector('.u-sheet.mota .mota-go')`)) {
    await audit("App update, ready", "ready", { hash: AT.home.hash, el: ".u-sheet.mota" });
    await app.run(`(document.querySelector('.mota-go').click(), true)`);
    if (await inTime(`!!document.querySelector('.mota [role=alert]')`)) await audit("App update, refused", "refused", { hash: AT.home.hash, el: ".u-sheet.mota" });
    else missing("App update, refused", "a refused swap said nothing");
    await app.run(`(document.querySelector('.mota-no').click(), true)`);
    await sleep(250);
    if (await openSettings(app, "updates", "Updates")) {
      if (await inTime(`!!document.querySelector('[data-mobile-ota] [data-ota=reset]')`)) {
        await audit("Settings > Updates, Mobile app", "settings", AT.settings("Updates", "updates"));
        await app.run(`(window.__let = window.__pill.update.hold(() => "unsent"), document.querySelector('[data-ota=reset]').click(), true)`);
        if (await inTime(`!!document.querySelector('[data-ota=reset-anyway]')`)) await audit("Settings > Updates, Mobile app, Reset asks", "reset-asks", AT.settings("Updates", "updates"));
        else missing("Settings > Updates, Mobile app, Reset asks", "Reset did not ask");
        await app.run(`(window.__let(), true)`);
      }
      else missing("Settings > Updates, Mobile app", "the section is not drawn");
    }
  } else missing("App update, ready", "the window did not come up");
  await app.run(`(window.__pill.showMobileOta(null), true)`);
  // Beside it, the app's one offer to turn on notifications (shell/MobilePushPrompt.tsx), up by hand the same way.
  await app.run(`window.__pill.go({ project: null, screen: { kind: "none" } })`);
  await sleep(250);
  await app.run(`(window.__pill.showMobilePushPrompt(true), true)`);
  if (await inTime(`!!document.querySelector('.u-sheet.mpp .mpp-go')`)) await audit("Turn on notifications", "push", { hash: AT.home.hash, el: ".u-sheet.mpp" });
  else missing("Turn on notifications", "the sheet did not come up");
  await app.run(`(window.__pill.showMobilePushPrompt(false), true)`);
  await sleep(250);
  return n;
}

/** The same alone (`--mobile-ota-only`), on a demo of its own, in every mode: a quick look at the wave that draws it. */
async function mobileOtaWalk(findings) {
  const app = guarded(await openApp({ hover: true }), 10_000);
  TOUCHED = false;
  let n = 0;
  try {
    await stillCapsules(app);
    const base = await app.run("location.origin + location.pathname");
    for (const mode of modes) {
      MODE = mode;
      clearModeShots(mode, "09o-mobile-ota-");
      await app.send("Page.navigate", { url: `${base}?mode=${mode}` });
      await app.until(`typeof __pill !== "undefined" && document.documentElement.dataset.mode === ${JSON.stringify(mode)} && !!document.querySelector(".col, .main")`, 30_000);
      for (const [w, h, slug] of [[834, 1194, "09o-mobile-ota-834"], [390, 844, "09o-mobile-ota-390"]]) {
        await setViewport(app, w, h);
        n += await mobileOtaViews(app, vpOf(w, h), findings, shotsDir && slug);
      }
    }
  } catch (e) {
    missingView(findings, "Mobile app update", `the walk stopped: ${String(e?.message ?? e).split("\n", 1)[0].slice(0, 300)}`, null);
  } finally {
    await app.close();
  }
  return n;
}

// New project's sheet (project/NewProject.tsx) from the rail's +, over Home: just opened, named, its icon picker (a
// popover on the desktop frame, a sheet on the phone) and Hive's model picker over it, each audited as it rests, with
// the modal as the surface. A part that does not open is a finding. With capsules on, the ring they are chosen from
// stands at the sheet's top, and a view read without it is a finding too (unless this Chrome has no WebGL to give it).
async function newProjectViews(app, vp, findings, shot) {
  let n = 0;
  const capsuled = await app.run(`document.documentElement.hasAttribute('data-capsule')`);
  let ringed = false;
  if (capsuled) {
    // From a page just loaded: one that kept too few frames under the ring at the width before (1440 at 2x, in software)
    // draws none again until it is loaded anew (craft/stage.ts tooSlow), and 834 and 390 were read without it.
    await app.run(`window.__lintBefore = true`);
    await app.send("Page.reload");
    await app.until(`!window.__lintBefore && typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${JSON.stringify(MODE)} && document.documentElement.hasAttribute('data-capsule')`, 30_000);
    ringed = await app.run(`(() => { const gl = new OffscreenCanvas(1, 1).getContext('webgl2', { failIfMajorPerformanceCaveat: true }); gl?.getExtension('WEBGL_lose_context')?.loseContext(); return !!gl; })()`);
    if (!ringed) console.log(`layout-lint: New project [${vp} ${MODE}] read without its ring: this Chrome has no WebGL for it`);
  }
  const SHEET = `document.querySelector('.u-sheet.np-sh')`;
  const view = (what) => `New project, ${what}`;
  // Over Home: the sheet and its pickers move no address.
  const audit = async (what, slug, el = ".u-sheet.np-sh") => {
    n++;
    await auditView(app, view(what), vp, findings, shot && `${shot}-${slug}`, { hash: AT.home.hash, el });
    if (ringed && !(await app.run(`${SHEET}?.querySelector('.cft-ring')?.clientHeight > 0`))) missing(what, "capsules are on, and the sheet has no ring");
  };
  const missing = (what, detail) => findings.push({ view: `${view(what)} [${vp} ${MODE}]`, rule: "missing-view", detail });
  // One Escape as a person presses it: it closes the top layer alone (a picker over the sheet), never the sheet too.
  const escape = async () => {
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  };
  await app.run(`window.__pill.go({ project: null, screen: { kind: "none" } })`);
  if (!(await app.until(`!!document.querySelector('.rail button.npr')`, 10_000).then(() => true, () => false))) {
    // The phone's rail is in the drawer: New project is opened as the + at the end of Home's project strip opens it.
    await app.run(`window.__pillNewProject?.open()`);
  } else await app.run(`document.querySelector('.rail button.npr').click()`);
  if (!(await app.until(`!!${SHEET}?.querySelector('.np-fold > .u-fold-t')`, 10_000).then(() => true, () => false))) {
    missing("just opened", "the sheet did not open");
    return n;
  }
  await sleep(500);
  await audit("just opened", "fresh");
  // Its team, folded until asked for, stays open from here on.
  if (!(await app.until(`${TEAM} && ${SHEET}?.querySelectorAll('.np-role').length === 2`, 10_000).then(() => true, () => false))) {
    missing("its team open", "Team & models did not open");
    return n;
  }
  await sleep(500);
  await audit("its team open", "team");
  await app.run(`(() => { const i = ${SHEET}.querySelector('.np-name'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'Spring catalogue'); i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(250);
  await audit("named", "named");
  await app.run(`${SHEET}.querySelector('.np-tile').click()`);
  if (await app.until(`document.querySelectorAll('.np-ik .ikc').length > 2`, 5_000).then(() => true, () => false)) {
    await sleep(350);
    await audit("its icon picker", "icon", ".np-ik .ikc");
    await escape();
    await app.until(`!document.querySelector('.np-ik .ikc')`, 5_000).catch(() => null);
  } else missing("its icon picker", "the icon picker did not open");
  await sleep(200);
  if (!(await app.run(`!!${SHEET}`))) {
    missing("Hive's model picker", "Escape in the icon picker closed the sheet too");
    return n;
  }
  await app.run(`${SHEET}.querySelector('.np-role[data-role=hive] .u-mp-chip')?.click()`);
  if (await app.until(`!!document.querySelector('.u-mp .u-mp-in')`, 5_000).then(() => true, () => false)) {
    await sleep(350);
    await audit("Hive's model picker", "model", ".u-mp .u-mp-in");
    await escape();
    await app.until(`!document.querySelector('.u-mp .u-mp-in')`, 5_000).catch(() => null);
  } else missing("Hive's model picker", "the model picker did not open");
  await app.run(`${SHEET}?.querySelector('.u-sheet-x')?.click()`);
  await app.until(`!${SHEET}`, 5_000).catch(() => missing("closed", "Close did not close the sheet"));
  return n;
}

// The setup guide as it was before the rebuilt one (src/onboarding; that one is setupGuideWalk's), over Home: its welcome, the tour's five ideas on their sample workspace, and each
// setup step on the workspace's own rows, every one audited as it rests. A screen that does not open is a finding.
const ONBOARDING_SCREENS = [
  ["welcome", 0, "Welcome"],
  ["how", 1, "Idea 1, memory"],
  ["how", 2, "Idea 2, Needs you"],
  ["how", 3, "Idea 3, Home"],
  ["how", 4, "Idea 4, roles"],
  ["how", 5, "Idea 5, plugging in"],
  ["assistant", 0, "Assistant"],
  ["harnesses", 0, "Harnesses"],
  ["devices", 0, "Devices"],
  ["agent", 0, "Agent"],
  ["ready", 0, "Ready"],
];
async function onboardingViews(app, vp, findings, shot) {
  let n = 0;
  for (const [step, beat, name] of ONBOARDING_SCREENS) {
    const view = `Setup guide, ${name}`;
    await app.run(`window.__pill.onboarding.open(${JSON.stringify(step)}${beat ? `, ${beat}` : ""})`);
    const ok = await app.until(`!!document.querySelector('.onb #onb-h') && document.querySelector('.onb .onb-stage')?.dataset.step === ${JSON.stringify(step)}`, 10_000).then(() => true, () => false);
    if (!ok) {
      findings.push({ view: `${view} [${vp} ${MODE}]`, rule: "missing-view", detail: "the screen did not open" });
      continue;
    }
    await sleep(600);
    n++;
    await auditView(app, view, vp, findings, shot && `${shot}-${step}${beat ? `-${beat}` : ""}`, { hash: /^#\/(p\/[^/]+\/)?onboarding(\/|$)/, el: `.onb .onb-stage[data-step=${JSON.stringify(step)}]` });
  }
  await app.run(`window.__pill.onboarding.close()`);
  await app.until(`!document.querySelector('.onb')`, 5_000).catch(() => findings.push({ view: `Setup guide [${vp} ${MODE}]`, rule: "missing-view", detail: "the guide did not close" }));
  // What the walk wrote on this device is put back: the next walk, and the rest of the lint, start as they did.
  await app.run(`(() => { localStorage.removeItem('pill.welcome-seen'); window.__pill.onboarding.reset(); return true; })()`);
  return n;
}

// A project's settings, each of its parts, at the current width. On a phone the nav is a list that a part replaces,
// so each part is opened from the list again (going back to it first); a part that cannot be opened is a finding.
// The Desk: a thread's owner at its composer (Pill Pals, Wave D). A thread the member started, and one that waits on
// them (its owner perched on the ask, or raised on the band), each read at its end. What is audited is what the Desk owns: its band, the
// owner, the composer it stands at and the ask it perches on. The thread's own messages (Markdown, code, diffs) are
// set aside for the audit: they are not the Desk's, and their findings are tracked on their own.
const DESK_ONLY = `(() => {
  const s = document.createElement('style');
  s.id = 'lint-desk-only';
  s.textContent = '.th .msgs>:not(.desk-perched, .live){display:none !important}';
  document.head.append(s);
  return true;
})()`;
// A thread whose turn waits in the queue for a slot (B44): its live end says why, with Run next, View queue and
// Cancel wait, in place of Thinking. The demo keeps one queued behind its model; the Queue's list of entries names it.
async function slotWaitView(app, vp, findings, shot) {
  const view = `Thread waiting for a slot [${vp} ${MODE}]`;
  await app.run(`window.__pill.go({ project: null, screen: { kind: "queue" } })`);
  const found = await app
    .until(`(() => {
      const t = __pill.the();
      for (const k of t.list({ kind: 'queue_entry' }) ?? []) {
        const who = t.row('queue_entry', k)?.who;
        const row = who?.kind === 'thread' ? t.row('thread', who.thread) : null;
        if (row?.state === 'queued') return { id: row.id, project: row.project ?? null };
      }
      return null;
    })()`, 15_000)
    .catch(() => null);
  if (!found) {
    return missingView(findings, view, "no thread waits in the queue", shot);
  }
  await app.run(`window.__pill.go({ project: ${JSON.stringify(found.project)}, screen: { kind: "thread", id: ${JSON.stringify(found.id)} } })`);
  try {
    await app.until(`!!document.querySelector('.th .slw .slw-a button') && !document.querySelector('.th .live .pls')`, 15_000);
  } catch {
    return missingView(findings, view, "no slot-wait line at the thread's live end", shot);
  }
  await sleep(400);
  await auditView(app, "Thread waiting for a slot", vp, findings, shot, { ...AT.thread(found.id), el: ".th .slw .slw-a button" });
  return 1;
}

async function deskViews(app, vp, findings, shot) {
  const world = app.world;
  if (!world?.threads?.length) return 0;
  let n = 0;
  for (const [i, id] of world.threads.slice(0, 2).entries()) {
    const name = i === 0 ? "Thread + Desk" : "Thread + Desk, asks";
    await app.run(`window.__pill.go({ project: ${JSON.stringify(world.projects?.[0] ?? null)}, screen: { kind: "thread", id: ${JSON.stringify(id)} } })`);
    try {
      await app.until(`!!document.querySelector('.th .desk') && !!document.querySelector('#th-title')`, 15_000);
    } catch {
      missingView(findings, `${name} [${vp} ${MODE}]`, "no Desk at the composer", shot && `${shot}-${i}`);
      continue;
    }
    await sleep(500);
    // The thread with open asks: its owner waits on the member, on the ask it perches on or on the band.
    if (i === 1 && (await app.run(`document.querySelector('.th .desk')?.dataset.desk`)) !== "needs") findings.push({ view: `${name} [${vp} ${MODE}]`, rule: "missing-view", detail: "the Desk does not wait on the member" });
    await app.run(DESK_ONLY);
    await sleep(250);
    n++;
    // The thread itself, by its address and its title. The Desk was waited for above, but it is no landmark: at rest it
    // draws nothing of its own, and an owner waiting on the member perches on the ask's card, outside it: so the thread
    // with asks lands on that perch (Thread.tsx's `.desk-perched`, the last loose ask's), the one thing it adds.
    await auditView(app, name, vp, findings, shot && `${shot}-${i}`, { ...AT.thread(id), el: i === 1 ? ".th .msgs > .desk-perched" : ".th #th-title" });
    await app.run(`document.getElementById('lint-desk-only')?.remove()`);
  }
  return n;
}

// A project's settings: one page in the Settings place (`#/settings/projects/<id>`, UNIFIED_SPEC 7.12), no tabs: its
// sections Project, Agents, Hive check-in, Wiki review, Memory, then Places for <project>; what the window's tabs held
// besides (Ask before, Rules, Playbooks, Synced folders, Compartment) is gone. On a phone it is pushed from the list of
// areas (`#/settings`, whose Projects end it), which is audited too.
// A project's page in Settings (`#/settings/projects/<id>`), its bar's title and its people drawn.
const PROJECT_PAGE = (project) => ({ hash: new RegExp(`^#/settings/projects/${reEsc(project)}$`), el: ".main .pjp .ppu .ppr" });
async function projectSettings(app, project, vp, findings, shot) {
  let n = 0;
  const view = `Project Settings [${vp} ${MODE}]`;
  const phone = Number(vp.split("x")[0]) <= PHONE_MAX;
  if (phone) {
    await app.run(`(location.hash = '#/settings', true)`);
    if (await app.until(`!!document.querySelector('.main .us-root')`, 10_000).then(() => true, () => false)) {
      await sleep(250);
      n++;
      await auditView(app, "Project Settings > list", vp, findings, shot && `${shot}-list`, { hash: /^#\/settings\/?$/, el: ".main .us-root" });
    } else findings.push({ view, rule: "missing-view", detail: "the list of areas did not open" });
  }
  // The project's menu's Settings and the old `settings` screen both land here.
  await app.run(`window.__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "settings" } })`);
  const at = `location.hash === ${JSON.stringify(`#/settings/projects/${project}`)} && !!document.querySelector('.main .pjp .u-bar-t') && document.querySelectorAll('.main .pjp .ppu .ppr').length > 0`;
  if (!(await app.until(at, 20_000).then(() => true, () => false))) {
    findings.push({ view, rule: "missing-view", detail: `the project's page did not open: ${await app.run(`location.hash`)}` });
    return n;
  }
  await sleep(250);
  n++;
  await auditView(app, "Project Settings", vp, findings, shot, PROJECT_PAGE(project));
  // No tabs, its sections in their order, and none of the retired window's parts.
  const heads = await app.run(`({ tabs: document.querySelectorAll('.main :is(.psn, .sn) .mi').length, heads: [...document.querySelectorAll('.main .pjp section > h2')].map((h) => h.textContent.trim()) })`);
  if (heads.tabs || heads.heads[0] !== "Project" || !heads.heads.some((h) => /^Places for /.test(h)) || heads.heads.some((h) => /^(Ask before|Rules|Playbooks|Synced folders|Compartment)$/.test(h)))
    findings.push({ view, rule: "fixed-tabs", detail: JSON.stringify(heads) });
  n += await folderAccessViews(app, project, vp, findings, shot && `${shot}-folders`);
  n += await rolesPage(app, project, vp, findings, shot && `${shot}-roles`);
  n += await agentDiscussionsPage(app, project, vp, findings, shot && `${shot}-agents`);
  n += await projectOverview(app, project, vp, findings, shot && `${shot}-overview`);
  return n;
}

/**
 * Folder access (`folder_access_policy`): the workspace's switch and each machine on File access, a machine's own choice,
 * and a project's Folders with its Machine overrides sheet. Beside the audit: every choice of three whole (no word of it
 * cut), no raw id, and no "node" said. A hub linted by its address that does not offer it is not walked.
 */
const ACCESS_FLOOR = `(() => {
  const r = document.querySelector('.u-sheet.fa-sh') ?? document.querySelector('.us-page, .pjp');
  return !r ? [] : [
    ...[...r.querySelectorAll('.fa-seg > button')].filter((b) => b.scrollWidth > b.clientWidth + 1).map((b) => 'cut: ' + b.textContent.trim()),
    ...(r.innerText.match(/\\b(?:nod|prj)_\\w+|\\bnodes?\\b/gi) ?? []),
  ];
})()`;
async function folderAccessViews(app, project, vp, findings, shot) {
  if (!(await app.run(`window.__pill?.the?.().status?.features?.includes("feat:folder_access_policy") === true`))) return 0;
  let n = 0;
  const walk = async (name, slug, open, el, hash) => {
    const view = `Folder access > ${name}`;
    if (!(await open().catch(() => false)) || !(await app.until(`!!document.querySelector(${JSON.stringify(el)})`, 10_000).then(() => true, () => false))) return missingView(findings, `${view} [${vp} ${MODE}]`, "it did not open", shot && `${shot}-${slug}`);
    await sleep(250);
    n++;
    await auditView(app, view, vp, findings, shot && `${shot}-${slug}`, { hash, el });
    for (const t of await app.run(ACCESS_FLOOR)) findings.push({ view: `${view} [${vp} ${MODE}]`, rule: "copy-floor", detail: t });
  };
  const access = '.us-page section[data-sec-name="Folder access"]';
  await walk("File access", "all", () => openSettings(app, "places/file-access", "File access"), `${access} [role=switch]`, /^#\/settings\/places\/file-access$/);
  await openSettings(app, "places", "Places");
  await app.until(`document.querySelectorAll('.us-page .nds li.ndr').length > 0`, 10_000).catch(() => {});
  const node = await app.run(`document.querySelector('.us-page .nds li.ndr')?.dataset.node ?? ""`);
  await walk("a machine", "machine", () => openSettings(app, `places/${node}/file-access`, "File access"), `${access} .fa-seg`, new RegExp(`^#/settings/places/${reEsc(node)}/file-access$`));
  const page = async () => {
    await app.run(`(location.hash = ${JSON.stringify(`#/settings/projects/${project}`)}, true)`);
    await app.until(`!!document.querySelector('.main .pjp .fa-p .fa-seg')`, 15_000);
    return app.run(`(document.querySelector('.main .pjp .fa-p').scrollIntoView({ block: 'center' }), true)`);
  };
  await walk("a project", "project", page, ".main .pjp .fa-p .fa-seg", PROJECT_PAGE(project).hash);
  const sheet = async () => {
    await page();
    return app.run(`(() => { const b = [...document.querySelectorAll('.main .pjp .fa-p button.us-row')].find((x) => x.textContent.includes('Machine overrides')); b?.click(); return !!b; })()`);
  };
  await walk("Machine overrides", "overrides", sheet, ".u-sheet.fa-sh .fa-seg", PROJECT_PAGE(project).hash);
  await app.run(`([...document.querySelectorAll('.u-sheet.fa-sh button')].find((b) => b.textContent.trim() === 'Done')?.click(), true)`);
  await app.until(`!document.querySelector('.u-sheet.fa-sh')`, 5_000).catch(() => {});
  return n;
}

/** Whether the hub offers a project's redesigned Overview (`feat:project_overview_v2`). */
const HAS_OVERVIEW2 = `(window.__pill.the().status?.features ?? []).includes('feat:project_overview_v2')`;

/**
 * A project's Overview. As it was on a hub that offers no other: its outcomes under what waits and works. Redesigned: the
 * page as it opens, with each of its band's lists, with Settled open at the foot, and with the Move menu up. Its handles,
 * ranks, names, meters and counts each stand in one column down the list, and under a finger every row, handle and choice
 * is a finger's size.
 */
async function projectOverview(app, project, vp, findings, shot) {
  const phone = Number(vp.split("x")[0]) <= PHONE_MAX;
  const OVERVIEW = { hash: inProject(project, "/?(overview)?$"), el: ".pjo .pj-gl" };
  const view = `Overview [${vp} ${MODE}]`;
  const fault = (rule, detail) => findings.push({ view, rule, detail });
  const v2 = await app.run(HAS_OVERVIEW2);
  let n = 0;
  await app.run(`window.__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: ${phone ? '"overview"' : '"none"'} } })`);
  const drawn = v2 ? `document.querySelectorAll('.led li[data-ranked]').length > 0 && !document.querySelector('.led .gl-d[data-known=no]')` : `document.querySelectorAll('.pjo .gl-oc').length > 0`;
  if (!(await app.until(drawn, 15_000).then(() => true, () => false))) return fault("missing-view", "no outcome was drawn"), n;
  await sleep(v2 ? 700 : 250);
  n++;
  await auditView(app, "Overview", vp, findings, shot, OVERVIEW);
  if (!v2) return n;
  const read = await app.run(`(() => {
    const col = (sel, edge) => [...new Set([...document.querySelectorAll('.led-ord > li ' + sel)].filter((e) => e.getClientRects().length).map((e) => Math.round(e.getBoundingClientRect()[edge])))];
    const coarse = matchMedia('(pointer: coarse)').matches;
    const small = coarse ? [...document.querySelectorAll('.led li, .led-grip, .led-fold, .nb button')].filter((e) => e.getClientRects().length && e.getBoundingClientRect().height < 43.5).map((e) => (e.getAttribute('aria-label') || e.textContent).trim().slice(0, 40)) : [];
    const b = document.querySelector('.po > .pj-gl'), last = [...document.querySelectorAll('.led li[data-ranked] .led-n')].at(-1)?.textContent.trim();
    return { cols: { handle: col('.led-grip', 'left'), rank: col('.led-n', 'left'), name: col('.led-t', 'left'), meter: col('.gl-d', 'left'), count: col('.gl-of', 'left') }, small, sideways: b.scrollWidth - b.clientWidth, rows: document.querySelectorAll('.led li[data-ranked]').length, last };
  })()`);
  for (const [what, xs] of Object.entries(read.cols)) if (xs.length > 1) fault("ragged-column", `${what}: ${xs.join(", ")}`);
  if (read.small.length) fault("touch-target", read.small.join(" | "));
  if (read.sideways > 1) fault("sideways", `${read.sideways}px`);
  if (read.last !== `#${read.rows}`) fault("rank", `the last of ${read.rows} is ${read.last}`);
  const lists = await app.run(`document.querySelectorAll('.nb-seg > button').length`);
  for (let i = 1; i < lists; i++) {
    await app.run(`(document.querySelectorAll('.nb-seg > button')[${i}].click(), true)`);
    await sleep(200);
    n++;
    await auditView(app, `Overview > list ${i + 1}`, vp, findings, shot && `${shot}-now${i + 1}`, OVERVIEW);
  }
  if (read.rows > 1) {
    await app.run(`document.querySelector('.led li[data-ranked] .led-grip').click()`);
    // A popover's, or a phone's sheet.
    const menu = phone ? ".u-menu.u-menu-sheet" : ".u-menu:popover-open";
    if (await app.until(`document.querySelectorAll('${menu} .u-menu-i').length === 4`, 5_000).then(() => true, () => false)) {
      await sleep(300);
      n++;
      // The menu alone: what lies under it is measured above, and a phone's sheet is the kit's, edge to edge.
      await settleAnimations(app);
      const off = await app.run(`(() => {
        const m = document.querySelector('${menu}'), b = m.getBoundingClientRect(), out = [];
        if (b.left < -0.5 || b.top < -0.5 || b.right > innerWidth + 0.5 || b.bottom > innerHeight + 0.5) out.push('the menu runs off the screen');
        if (m.scrollWidth - m.clientWidth > 1) out.push('the menu scrolls sideways');
        for (const i of m.querySelectorAll('.u-menu-i')) {
          const r = i.getBoundingClientRect(), name = i.textContent.trim(), h = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
          if (matchMedia('(pointer: coarse)').matches && r.height < 43.5) out.push(name + ' is ' + Math.round(r.height) + 'px tall (needs 44)');
          if (!h || !i.contains(h)) out.push(name + ' does not take a press at its middle');
        }
        return out;
      })()`);
      if (off.length) findings.push({ view: `Overview > Move [${vp} ${MODE}]`, rule: "move-menu", detail: off.join(" | ") });
      if (shotsDir && shot) await app.shot(join(shotsDir, `${MODE}-${shot}-move.png`));
      await app.run(`document.activeElement?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))`);
      await app.until(`!document.querySelector('${menu}')`, 3_000).catch(() => {});
    } else fault("missing-view", "the handle opened no Move menu");
  }
  if (await app.run(`(() => { const b = document.querySelector('.led-fold'); if (b?.getAttribute('aria-expanded') === 'false') b.click(); b?.scrollIntoView({ block: 'center' }); return !!b; })()`)) {
    await sleep(250);
    n++;
    await auditView(app, "Overview > Settled", vp, findings, shot && `${shot}-settled`, OVERVIEW);
  }
  return n;
}

/** A project's Overview at each width it is walked at, and the sidebar's Settled folds beside it, in a demo of their own. */
async function overviewWalk(findings) {
  const app = guarded(await openApp({ hover: true }), 10_000);
  let n = 0;
  try {
    await stillCapsules(app);
    for (const mode of modes) {
      MODE = mode;
      clearModeShots(mode, "10g-overview-");
      for (const [w, h, pointer] of [[1440, 900], [640, 900, "mouse"], [640, 900, "finger"], [760, 900], [834, 1112], [390, 844]]) {
        await setViewport(app, w, h, pointer);
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
        await app.until(`typeof __pill !== 'undefined' && __pill.whole !== false && document.documentElement.dataset.mode === ${JSON.stringify(mode)} && __pill.the().status.caughtUp`, 30_000);
        const project = app.world.projects[0], vp = vpOf(w, h), slug = `10g-overview-${w}${pointer ? `-${pointer}` : ""}`;
        n += await projectOverview(app, project, vp, findings, shotsDir && slug);
        if (w === 1440 || w <= PHONE_MAX) n += await spacingViews(app, project, vp, findings, shotsDir && `${slug}-settled-folds`);
      }
    }
  } catch (e) {
    findings.push({ view: "Overview", rule: "missing-view", detail: `the walk stopped: ${String(e?.message ?? e).split("\n", 1)[0].slice(0, 300)}` });
  } finally {
    await app.close();
  }
  return n;
}

/**
 * A project's Agent discussions, from the project's menu, with rows to measure: an agent's discussion opened from one
 * of the project's own (its source line names that one), a discussion the hub opened, and a hidden worker (its scope
 * badge), each made for this pass and archived after it. Its filters start where its title does; on a phone each
 * filter and each row is a finger's target; no raw id is drawn. Then Running (its empty state) and Check-ins.
 */
async function agentDiscussionsPage(app, project, vp, findings, shot) {
  let n = 0;
  const view = `Agent discussions [${vp} ${MODE}]`;
  const phone = Number(vp.split("x")[0]) <= PHONE_MAX;
  // One of the project's own discussions, for the agent's to come from (the sidebar lists them).
  await app.run(`window.__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "none" } })`);
  await sleep(300);
  const from = await app.run(`document.querySelector('.col [data-thread-id]')?.dataset.threadId ?? null`);
  const made = await app.run(`(async () => {
    const p = __pill.the();
    const project = ${JSON.stringify(project)};
    const one = async (title, origin) => {
      const id = p.newId("thr_");
      const a = await p.send("thread.create", { id, project, title, origin }).answer;
      return a?.ok === false ? { title, why: a.reason ?? "refused" } : id;
    };
    const out = [];
    ${from ? `out.push(await one("Lint: an agent opened this from a discussion", { kind: "thread", thread: ${JSON.stringify(from)} }));` : ""}
    out.push(await one("Lint: the hub opened this", { kind: "hub", why: "Lint: stale work to look at" }));
    out.push(await one("Hive: lint check-in", { kind: "hub", why: "Hive check-in", hidden: true, scope: { kind: "project", project } }));
    return out;
  })()`);
  const ids = made.filter((m) => typeof m === "string");
  for (const m of made) if (typeof m !== "string") findings.push({ view, rule: "missing-view", detail: `a lint row was not made: ${JSON.stringify(m)}` });
  if (!from) findings.push({ view, rule: "missing-view", detail: "no discussion of the project for an agent's to come from" });
  const archive = () =>
    app.run(`(async () => { for (const thread of ${JSON.stringify(ids)}) await __pill.the().send("thread.archive", { thread }).answer.catch(() => null); return true; })()`);
  try {
    await app.run(`window.__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "agent-discussions" } })`);
    const want = ids.length;
    // Every row here is Hive's, so the "Hive:" a check-in is titled with goes unsaid (agents.ts `titleOf`).
    const titles = ["Lint: the hub opened this", "lint check-in", ...(from ? ["Lint: an agent opened this from a discussion"] : [])];
    await app
      .until(`(() => { const t = [...document.querySelectorAll('.ags .ags-r .ags-t')].map((x) => x.textContent); return t.length >= ${want} && ${JSON.stringify(titles)}.every((w) => t.includes(w)); })()`, 15_000)
      .catch(() => findings.push({ view, rule: "missing-view", detail: `the ${want} lint rows were not drawn` }));
    await sleep(300);
    const page = await app.run(`(() => {
      const h = document.querySelector('.ags h1'), seg = document.querySelector('.ags .ags-seg');
      if (!h || !seg) return null;
      const items = [...seg.querySelectorAll('[data-slot=segmented-control-item]')].map((x) => Math.round(x.getBoundingClientRect().height));
      const rows = [...document.querySelectorAll('.ags .ags-r')];
      const words = document.querySelector('.main.ags')?.innerText ?? '';
      return {
        delta: Math.round((seg.getBoundingClientRect().left - h.getBoundingClientRect().left) * 10) / 10,
        items,
        rows: rows.map((x) => Math.round(x.getBoundingClientRect().height)),
        titles: rows.map((x) => x.querySelector('.ags-t')?.textContent ?? ''),
        badge: rows.some((x) => /^Pill, for the project$/.test(x.querySelector('.ags-c2, .ags-by')?.textContent ?? '')),
        from: rows.some((x) => / in .+/.test(x.querySelector('.ags-c2, .ags-by')?.textContent ?? '')),
        rawId: (words.match(/\\b[a-z]{2,4}_[0-9A-HJKMNP-TV-Z]{20,}\\b/) ?? [null])[0],
      };
    })()`);
    if (!page) {
      findings.push({ view, rule: "missing-view", detail: "no Agent discussions title and filters" });
      return n;
    }
    n++;
    const AGS = { hash: inProject(project, "/agents$"), el: ".main.ags h1" };
    const filtered = (words) => ({ ...AGS, el: ".main.ags .ags-seg [data-slot=segmented-control-item][data-checked]", text: new RegExp(`^${words}`) });
    await auditView(app, "Agent discussions", vp, findings, shot, AGS);
    for (const t of titles)
      if (!page.titles.includes(t)) findings.push({ view, rule: "missing-view", detail: `no row "${t}": ${JSON.stringify(page.titles.slice(0, 8))}` });
    if (!page.badge) findings.push({ view, rule: "missing-view", detail: "the hidden worker's row does not say Pill opened it for the project" });
    if (from && !page.from) findings.push({ view, rule: "missing-view", detail: "the agent's row does not say where it came from" });
    if (page.rawId) findings.push({ view, rule: "raw-id", detail: `a raw id is drawn: ${page.rawId}` });
    // On a phone the title follows the Back button; wider, the filters start where it does.
    if (!phone && page.delta !== 0) findings.push({ view, rule: "start-edge", detail: `the filters start ${page.delta}px from the title` });
    if (phone) for (const h of [...page.items, ...page.rows]) if (h < 44) findings.push({ view, rule: "touch-target", detail: `a filter or row is ${h}px tall` });
    const filterTo = (name) => app.run(`[...document.querySelectorAll('.ags .ags-seg [data-slot=segmented-control-item]')].find((b) => b.textContent.trim().startsWith(${JSON.stringify(name)}))?.click()`);
    // Nothing the lint made runs: Running says so.
    await filterTo("Running");
    await sleep(150);
    const running = await app.run(`({ rows: document.querySelectorAll('.ags .ags-r').length, empty: document.querySelector('.ags .u-empty h2')?.textContent ?? null })`);
    if (running.rows === 0 && running.empty !== "None running") findings.push({ view, rule: "missing-view", detail: `Running has no rows and no empty state: ${JSON.stringify(running)}` });
    n++;
    await auditView(app, "Agent discussions > Running", vp, findings, shot && `${shot}-running`, filtered("Running"));
    await filterTo("Check-ins");
    await sleep(150);
    n++;
    await auditView(app, "Agent discussions > Check-ins", vp, findings, shot && `${shot}-checkins`, filtered("Check-ins"));
    await filterTo("All");
  } finally {
    await archive();
  }
  return n;
}

/**
 * A project's Roles page, from the sidebar's Roles row: a flat ledger, one hairline row per role and no card. Each
 * row's controls stand on an edge, each control's outer box (never its words alone, never pulled into the gutter):
 * wide (the heads drawn), the model's, the place's and the count's on their column head's start edge; medium (two
 * bands, no heads), the model's on the role's name's start edge, the place's and the count's each on one edge down the
 * page, the stepper's end on the row's end, who it is right up to its actions, and capacity on one line; stacked (a list of 600 or under), the pal's, when to
 * use it, the model's, the count's, and the place's once it wraps under the model, all on the row's own start edge
 * (no gutter left empty under the pal; with capsules on no pal is drawn, and at every width the role's name takes its
 * place: on the row's start edge, or wide, its head's); the pal's capsule on the name's line, and wide, an inheriting place's words
 * never cut; the stepper on the figures' edge (but for medium's one line), and a place's why on its picker's, everywhere. A row is never stretched past what it holds, nothing scrolls sideways, no mid-dot is drawn, and under a finger the model
 * picker, the place picker, the at-once steps, Edit and More are a finger's targets. Then the Add manually sheet.
 *
 * On a hub that offers the redesigned Roles (`feat:roles_ux_v2`) the same is held of its own rows (`rx…` for `rl…`), but
 * that in columns the stepper ends its column's line, on the figures' own, and narrower it starts the line, the figures
 * after it; and then the first role's own page: every row's name on one start edge, every control on one end edge,
 * nothing under a finger's size.
 */
async function rolesPage(app, project, vp, findings, shot) {
  let n = 0;
  const view = `Roles [${vp} ${MODE}]`;
  const redesigned = await app.run(`(window.__pill.the().status?.features ?? []).includes('feat:roles_ux_v2')`);
  /** What is read in the page, by the classes of the Roles this hub draws. */
  const mine = (js) => (redesigned ? js.replace(/\.rl(?=[cgsbham]\b)/g, ".rx").replace(/\.rl-(?!sh\b)/g, ".rx-") : js);
  await app.run(`window.__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "none" } })`);
  await sleep(200);
  // On a phone the sidebar is the drawer: the row is there once the project is open with no screen.
  const opened = await app.run(`(() => { const b = [...document.querySelectorAll('.col .row')].find((x) => x.querySelector('.one')?.textContent.trim() === 'Roles'); b?.click(); return !!b; })()`);
  if (!opened) findings.push({ view, rule: "missing-view", detail: "no Roles row in the project's sidebar" });
  if (!opened) await app.run(`window.__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "roles" } })`);
  await sleep(300);
  n++;
  const ROLES = { hash: inProject(project, "/roles$"), el: ".rlp" };
  await auditView(app, "Roles", vp, findings, shot, ROLES);
  const page = await app.run(mine(`(() => {
    const sec = document.querySelector('.rlp>.rlp-sec');
    if (!sec) return null;
    const hd = sec.querySelector('.rl-hd'), wide = !!hd && getComputedStyle(hd).display !== 'none';
    const heads = wide ? Object.fromEntries([...hd.children].map((h) => [h.textContent.trim(), h.getBoundingClientRect().left])) : {};
    const round = (x) => Math.round(x * 10) / 10;
    // Capsules on, no row draws a pal: the harness is named in the Model column, and the pal's place is the name's (craft.css).
    const capsuled = document.documentElement.hasAttribute('data-capsule');
    const rows = [...sec.querySelectorAll('.rlg>.rlc')].map((c) => {
      const b = c.querySelector('.rlb .rlh>b'), chip = c.querySelector('.rlm .mc>.u-mp-chip:first-child'), sel = c.querySelector('.rl-at select'), ld = c.querySelector('.rl-cap .rl-ld'), pal = c.querySelector(':scope>.rls'), step = c.querySelector('.rl-cap .rl-ao.nst');
      if (!b || !chip || !sel || !ld || !pal || !step) return { name: b?.textContent.trim() ?? '?', missing: [!chip && 'model picker', !sel && 'place picker', !ld && 'capacity', !pal && 'pal', !step && 'at-once stepper'].filter(Boolean) };
      const cs = getComputedStyle(c), r = c.getBoundingClientRect(), palShown = getComputedStyle(pal).display !== 'none';
      const kids = [...c.children].map((k) => k.getBoundingClientRect()).filter((k) => k.height > 0);
      const holds = Math.max(...kids.map((k) => k.bottom)) - Math.min(...kids.map((k) => k.top)) + parseFloat(cs.paddingTop) + parseFloat(cs.paddingBottom) + parseFloat(cs.borderTopWidth) + parseFloat(cs.borderBottomWidth);
      // Medium (two bands, no heads): the model on the name's edge; the place and the count in columns every row shares.
      // Stacked (600 and under): everything under the pal's band on the row's own start edge.
      const medium = !wide && sec.getBoundingClientRect().width > 600, stacked = !wide && !medium;
      const anchor = (head) => (wide ? heads[head] : stacked ? r.left : b.getBoundingClientRect().left);
      const box = (e) => Math.round(Math.min(e.getBoundingClientRect().width, e.getBoundingClientRect().height));
      // Narrow, the place stands beside the model while both fit (its own start then), else under it on the name's edge.
      const wrapped = !wide && c.querySelector('.rl-at').getBoundingClientRect().top >= c.querySelector('.rlm').getBoundingClientRect().bottom - 0.5;
      // Each control's outer box on its column's start edge, never pulled into the gutter (design-system-and-ux §2): the
      // model chip's, the place picker's, the figures' and the stepper's (on the figures' edge, its column's own).
      const edges = { Model: round(chip.getBoundingClientRect().left - anchor('Model')) };
      // Redesigned and narrower than columns, capacity is one line from its start: the stepper, then the figures.
      const line = ${redesigned} && !wide, count = ld.firstElementChild;
      if (!medium) edges.Capacity = round((line ? step : ld).getBoundingClientRect().left - anchor('Capacity'));
      if (!medium && !${redesigned}) edges.Stepper = round(step.getBoundingClientRect().left - ld.getBoundingClientRect().left);
      // Redesigned, the stepper is on the figures' own line; in columns it ends it, and the meter runs under both.
      if (!medium && ${redesigned}) {
        const cap = c.querySelector(':scope>.rl-cap').getBoundingClientRect(), s = step.getBoundingClientRect(), f = count.getBoundingClientRect();
        if (wide) edges['Stepper (end)'] = round(cap.right - s.right);
        edges['Capacity (line)'] = round((f.top + f.bottom - s.top - s.bottom) / 2);
      }
      // Medium: the first row's place and count edges, every row's; the stepper to the row's end, one line with the
      // figures; and who it is up to the actions (the 12 between them), no hole before Edit.
      if (medium) {
        const f = c.parentElement.querySelector(':scope>.rlc'), left = (e) => e.getBoundingClientRect().left, act = c.querySelector(':scope>.rla');
        edges['Runs on'] = round(left(sel) - left(f.querySelector('.rl-at select')));
        edges.Capacity = round(line ? left(step) - left(f.querySelector('.rl-ao.nst')) : left(ld) - left(f.querySelector('.rl-ld')));
        if (line) edges.Figures = round(left(count) - left(f.querySelector('.rl-ld').firstElementChild));
        else edges['Stepper (end)'] = round(r.right - step.getBoundingClientRect().right);
        edges['Who it is (end)'] = round(left(act) - c.querySelector(':scope>.rlb').getBoundingClientRect().right - 12);
        edges['Capacity (line)'] = round(((line ? count : ld).getBoundingClientRect().top + (line ? count : ld).getBoundingClientRect().bottom - step.getBoundingClientRect().top - step.getBoundingClientRect().bottom) / 2);
      }
      if (wide || wrapped) edges['Runs on'] = round(sel.getBoundingClientRect().left - anchor('Runs on'));
      if (stacked) {
        if (palShown) edges.Pal = round(pal.getBoundingClientRect().left - r.left);
        const desc = c.querySelector('.rl-desc');
        if (desc) edges['When to use it'] = round(desc.getBoundingClientRect().left - r.left);
      }
      // With no pal, the name itself stands on the start edge: the row's own, or wide, its head's. Never anchor()'s,
      // which at medium is the name's own edge: 0 wherever it stood.
      if (capsuled) edges.Role = round(b.getBoundingClientRect().left - (wide ? heads.Role : r.left));
      // A pal not drawn has no box to measure ({0,0,0,0}): that it is (or is not) drawn is held on its own (pal, below).
      const mid = (e) => (e.getBoundingClientRect().top + e.getBoundingClientRect().bottom) / 2, art = palShown ? pal.querySelector('svg') : null;
      const low = art ? round(mid(art) - mid(b)) : 0;
      const said = c.querySelector('.rl-at[data-inherit] .sel-v');
      const cut = wide && !!said && getComputedStyle(said).display !== 'none' && said.scrollWidth > said.clientWidth + 1 ? said.textContent : null;
      // Why a set place cannot take a run now, under its picker: on the picker's own edge.
      const why = c.querySelector('.rl-at .ptkn');
      if (why && why.getClientRects().length) edges['Runs on (why)'] = round(why.getBoundingClientRect().left - sel.getBoundingClientRect().left);
      return {
        name: b.textContent.trim(),
        pal: palShown === !capsuled ? null : capsuled ? 'drawn with capsules on' : 'hidden with capsules off',
        edges,
        low,
        cut,
        card: cs.backgroundColor !== 'rgba(0, 0, 0, 0)' || parseFloat(cs.borderTopLeftRadius) > 0 || cs.boxShadow !== 'none',
        h: Math.round(r.height),
        holds: Math.round(holds),
        targets: { model: Math.round(chip.getBoundingClientRect().height), place: Math.round(sel.getBoundingClientRect().height), steps: [...c.querySelectorAll('.rl-ao .nst-b')].map(box), acts: [...c.querySelectorAll('.rla>:is(.btn,.ib)')].map(box) },
      };
    });
    return { wide, medium: !wide && sec.getBoundingClientRect().width > 600, stacked: !wide && sec.getBoundingClientRect().width <= 600, heads: Object.keys(heads), rows, mid: sec.parentElement.textContent.includes('\u00b7'), sideways: [document.documentElement, sec.parentElement, sec].some((e) => e.scrollWidth > e.clientWidth + 1) };
  })()`));
  if (!page) findings.push({ view, rule: "missing-view", detail: "no Roles ledger" });
  else {
    if (!page.rows.length) findings.push({ view, rule: "missing-view", detail: "no role row" });
    if (page.wide && JSON.stringify(page.heads) !== JSON.stringify(["Role", "Model", "Runs on", "Capacity"])) findings.push({ view, rule: "missing-view", detail: `the ledger's heads: ${JSON.stringify(page.heads)}` });
    if (page.mid) findings.push({ view, rule: "mid-dot", detail: "a mid-dot on the Roles page" });
    if (page.sideways) findings.push({ view, rule: "overflow", detail: "the Roles page scrolls sideways" });
    for (const r of page.rows) {
      if (r.missing) {
        findings.push({ view, rule: "missing-view", detail: `${r.name}: no ${r.missing.join(", ")}` });
        continue;
      }
      for (const [col, d] of Object.entries(r.edges)) if (Math.abs(d) > 0.5) findings.push({ view, rule: "start-edge", detail: `${r.name}: the ${col} box is ${d}px from ${col === "Stepper" ? "the figures" : redesigned && !page.medium && col === "Stepper (end)" ? "its column's end" : redesigned && !page.medium && col === "Capacity (line)" ? "the stepper's line" : col === "Runs on (why)" ? "its picker" : page.medium && col === "Role" ? "the row's start" : page.medium && col !== "Model" ? "where a two-band row keeps it" : page.wide ? `the ${col} head` : page.stacked ? "the row's start" : "the name"}` });
      if (r.pal) findings.push({ view, rule: "layout", detail: `${r.name}: its pal is ${r.pal}` });
      if (Math.abs(r.low) > 1) findings.push({ view, rule: "layout", detail: `${r.name}: its pal is ${r.low}px off its name's line` });
      if (r.cut) findings.push({ view, rule: "clipped-label", detail: `${r.name}: Runs on cuts ${JSON.stringify(r.cut)} short` });
      if (r.card) findings.push({ view, rule: "stretched", detail: `${r.name}: drawn as a card (a fill, a radius or a shadow), not a hairline row` });
      if (r.h > r.holds + 1) findings.push({ view, rule: "stretched", detail: `${r.name}: the row is ${r.h}px for ${r.holds}px of what it holds` });
      if (POINTER === "finger") {
        if (r.targets.model < TARGET_MIN) findings.push({ view, rule: "touch-target", detail: `${r.name}: the model picker is ${r.targets.model}px tall` });
        if (r.targets.place < TARGET_MIN) findings.push({ view, rule: "touch-target", detail: `${r.name}: the place picker is ${r.targets.place}px tall` });
        for (const st of r.targets.steps) if (st < TARGET_MIN) findings.push({ view, rule: "touch-target", detail: `${r.name}: an at-once step is ${st}px` });
        for (const a of r.targets.acts) if (a < TARGET_MIN) findings.push({ view, rule: "touch-target", detail: `${r.name}: Edit or More is ${a}px` });
      }
    }
  }
  await app.run(`[...document.querySelectorAll('.rlp button')].find((b) => b.textContent.trim() === 'Add manually')?.click()`);
  await sleep(400);
  n++;
  // The kit's sheet (a portal, over the page): a centred window on the desktop and the tablet, from the foot on a phone.
  const SHEET = ".u-sheet.rl-sh";
  if (!(await app.run(`!!document.querySelector('${SHEET} form')`))) findings.push({ view, rule: "missing-view", detail: "Add manually opened no sheet" });
  await auditView(app, "Roles > Add manually", vp, findings, shot && `${shot}-add`, { ...ROLES, el: SHEET });
  const sheet = await app.run(`(() => {
    const s = document.querySelector('${SHEET}');
    if (!s) return null;
    const body = s.querySelector('.u-sheet-b'), foot = s.querySelector('.u-sheet-f');
    body.scrollTop = body.scrollHeight;
    const last = [...body.querySelectorAll('form > *')].filter((e) => e.getBoundingClientRect().height > 0).pop();
    return { sideways: body.scrollWidth > body.clientWidth + 1, under: last && foot ? Math.round(last.getBoundingClientRect().bottom - Math.min(body.getBoundingClientRect().bottom, foot.getBoundingClientRect().top)) : 0, mid: s.textContent.includes('\u00b7') };
  })()`);
  if (sheet?.sideways) findings.push({ view, rule: "overflow", detail: "the Add a role sheet scrolls sideways" });
  if (sheet && sheet.under > 0) findings.push({ view, rule: "clipped", detail: `the sheet's last row ends ${sheet.under}px under its actions, scrolled to its end` });
  if (sheet?.mid) findings.push({ view, rule: "mid-dot", detail: "a mid-dot in the Add a role sheet" });
  await app.run(`[...document.querySelectorAll('${SHEET} button')].find((b) => /^Cancel$/.test((b.textContent || '').trim()))?.click()`);
  await sleep(250);
  if (!redesigned) return n;
  // A role's own page (`#/p/<project>/roles/<role>`), from its name in the ledger.
  const into = await app.run(`(() => { const a = document.querySelector('.rlp .rx-go'); a?.click(); return !!a; })()`);
  await sleep(400);
  n++;
  const one = "Roles > a role";
  if (!into || !(await app.run(`!!document.querySelector('.rlp .rp')`))) findings.push({ view, rule: "missing-view", detail: "a role's name opened no page" });
  else {
    await auditView(app, one, vp, findings, shot && `${shot}-one`, { hash: inProject(project, "/roles/[^/]+$"), el: ".rlp .rp" });
    const rows = await app.run(`(() => {
      const main = document.querySelector('.rlp .rp-main').getBoundingClientRect(), round = (x) => Math.round(x * 10) / 10;
      return [...document.querySelectorAll('.rlp .rp-main .rp-l')].map((l) => {
        const name = l.querySelector('.rp-n, .u-toggle-n'), end = l.querySelector('.rp-v > *, .u-switch');
        const press = [...l.querySelectorAll('button:not([role=switch]), select')].filter((e) => e.getClientRects().length).map((e) => Math.round(e.getBoundingClientRect().height));
        return { name: name?.textContent.trim() ?? '?', start: round((name?.getBoundingClientRect().left ?? 0) - main.left), end: round(main.right - (end?.getBoundingClientRect().right ?? 0)), press };
      });
    })()`);
    if (rows.length < 7) findings.push({ view, rule: "missing-view", detail: `a role's page has ${rows.length} rows` });
    for (const r of rows) {
      if (Math.abs(r.start) > 0.5) findings.push({ view, rule: "start-edge", detail: `a role's page: ${r.name} starts ${r.start}px in` });
      if (Math.abs(r.end) > 0.5) findings.push({ view, rule: "end-edge", detail: `a role's page: ${r.name}'s control ends ${r.end}px short` });
      if (POINTER === "finger") for (const h of r.press) if (h < TARGET_MIN) findings.push({ view, rule: "touch-target", detail: `a role's page: a control of ${r.name} is ${h}px tall` });
    }
  }
  await app.run(`document.querySelector('.rlp .rp-mh .u-cr-it[data-parent]>.u-cr-a')?.click()`);
  await sleep(250);
  return n;
}

/**
 * Views and pinned Deliverables (Sidebar Pages S4): the project's `All views` (`#/p/<project>/views`), Home's
 * (`#/views`), and a View open on its own screen (`#/p/<project>/view/<slug>`), each audited as any view; and the
 * project's sidebar holding its pinned rows inline (no heading of their own). The lean demo has no View: the pass
 * publishes three in the project and one on Home first (from the app, as the member), and keeps them for the next
 * pass; `--realistic` already holds seven.
 */
async function viewsPages(app, project, vp, findings, shot) {
  let n = 0;
  const view = `Views [${vp} ${MODE}]`;
  const page = (title) => `<main class="u-page"><h2>${title}</h2><ul class="u-list"><li class="u-row"><span class="u-main">Open</span><span class="u-num">4</span></li><li class="u-row"><span class="u-main">Done</span><span class="u-num">9</span></li></ul></main><script>pill.ready();</script>`;
  const want = [
    [project, "lint-board", "Lint board", "kanban"],
    [project, "lint-bugs", "Lint bugs", "bug"],
    [project, "lint-builds", "Lint builds", "bar-chart"],
    [null, "lint-habits", "Lint habits", "check-square"],
  ];
  const seeded = await app.run(`(async () => {
    const t = __pill.the();
    const keys = t.list({ kind: "sidebar_page" }) ?? [];
    const had = keys.map((k) => t.row("sidebar_page", k)).filter(Boolean);
    const out = [];
    for (const [scope, slug, title, icon] of ${JSON.stringify(want)}) {
      if (had.some((v) => (v.project ?? null) === scope && v.slug === slug)) { out.push(slug); continue; }
      const a = await t.send("sidebar_page.upsert", { ...(scope ? { project: scope } : { home: true }), slug, title, icon, html: ${JSON.stringify("__HTML__")}.replace("__T__", title) }).answer.catch((e) => ({ ok: false, reason: String(e) }));
      out.push(a && a.ok ? slug : { slug, why: String(a?.reason ?? "no answer").slice(0, 200) });
    }
    return out;
  })()`.replace(JSON.stringify("__HTML__"), JSON.stringify(page("__T__"))));
  for (const s of seeded) if (typeof s !== "string") findings.push({ view, rule: "missing-view", detail: `a lint View was not published: ${JSON.stringify(s)}` });
  // The project's sidebar: its pinned rows in the nav list, under Roles, never under a heading of their own.
  await app.run(`window.__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "none" } })`);
  // On a phone a project with no screen is its column (the drawer): the rows are there to read.
  const slot = await app
    .until(`document.querySelectorAll('.col > ul > li.vw-li > button.vw-row[data-view]').length > 0`, 15_000)
    .then(() => app.run(`(() => {
      const ul = document.querySelector('.col > ul');
      const lis = [...ul.children];
      const firstView = lis.findIndex((li) => li.classList.contains('vw-li'));
      const roles = lis.findIndex((li) => li.querySelector('.row .one')?.textContent.trim() === 'Roles');
      const heads = [...document.querySelectorAll('.col h2, .col h3')].map((h) => h.textContent.trim()).filter((w) => /^Views$/i.test(w));
      const rows = [...ul.querySelectorAll('li.vw-li:not(.vw-all) > .vw-row')];
      return { afterRoles: roles < 0 || firstView > roles, heads: heads.length, badges: rows.filter((r) => r.querySelector('.mk, .dft, :is(.rc, .np):not(.vw-badge)')).length, summed: !!ul.querySelector('li.vw-all :is(.rc, .np)') };
    })()`))
    .catch(() => null);
  if (!slot) findings.push({ view, rule: "missing-view", detail: "no pinned View in the project's sidebar" });
  else {
    if (slot.heads) findings.push({ view, rule: "views-heading", detail: "a Views heading over the pinned rows (owner-locked: none)" });
    if (!slot.afterRoles) findings.push({ view, rule: "views-order", detail: "the pinned rows are not after Roles" });
    if (slot.badges) findings.push({ view, rule: "views-badge", detail: `${slot.badges} pinned rows carry a count or a mark that is not the View's own badge` });
    if (slot.summed) findings.push({ view, rule: "views-badge", detail: "a count on All views: a badge is its own row's alone" });
  }
  await app.run(`window.__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "views" } })`);
  n++;
  await auditView(app, "Views > All views", vp, findings, shot && `${shot}-index`, { hash: inProject(project, "/views$"), el: ".vw-index" });
  await app.run(`window.__pill.go({ project: null, screen: { kind: "views" } })`);
  n++;
  await auditView(app, "Views > Home's All views", vp, findings, shot && `${shot}-home-index`, { hash: /^#\/views$/, el: ".vw-index" });
  await app.run(`window.__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "view", slug: "lint-board" } })`);
  n++;
  await auditView(app, "Views > a View", vp, findings, shot && `${shot}-view`, { hash: inProject(project, "/view/lint-board$"), el: ".vw-screen", ms: 15_000 });
  await app.run(`window.__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "none" } })`);
  await sleep(150);
  return n;
}

/**
 * A project's routines (U6-R2): one opened on its own page, its Edit form and the New routine form, each a page of its
 * own left by its Cancel. Each must be there; a routine that cannot be opened or changed is a missing view.
 */
async function routineViews(app, project, vp, findings, shot) {
  let n = 0;
  const root = `window.__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "runs" } })`;
  const title = `document.querySelector('.main .rt-pane .u-bar-t')?.textContent.trim()`;
  const press = (sel, words) => `(() => { const b = [...document.querySelectorAll(${JSON.stringify(sel)})].find((x) => x.textContent.trim() === ${JSON.stringify(words)} || x.getAttribute('aria-label') === ${JSON.stringify(words)}); b?.click(); return !!b; })()`;
  await app.run(root);
  await app.until(`!!document.querySelector('.main .rl :is(.rt-row, a, button)')`, 10_000).catch(() => {});
  const opened = await app.run(`(() => { const b = document.querySelector('.main .rl :is(.rt-row, a, button)'); b?.click(); return !!b; })()`);
  if (!opened || !(await app.until(`!!document.querySelector('.main .rt-pg')`, 10_000).then(() => true, () => false))) {
    findings.push({ view: `Routines [${vp} ${MODE}]`, rule: "missing-view", detail: "no routine to open" });
    return n;
  }
  await sleep(250);
  n++;
  const RUNS = inProject(project, "/runs");
  await auditView(app, "Routines > open routine", vp, findings, shot && `${shot}-open`, { hash: RUNS, el: ".main .rt-pg" });
  const edit = (await app.run(press(".main .rt-pg button", "Edit"))) && (await app.until(`!!document.querySelector('.main .rt-formpg') && /^Edit /.test(${title} ?? '')`, 10_000).then(() => true, () => false));
  if (!edit) findings.push({ view: `Routines > Edit routine [${vp} ${MODE}]`, rule: "missing-view", detail: "the open routine has no Edit" });
  else {
    await sleep(250);
    n++;
    await auditView(app, "Routines > Edit routine", vp, findings, shot && `${shot}-edit`, { hash: RUNS, el: ".main .rt-pane .u-bar-t", text: /^Edit / });
    await app.run(press(".main .rt-formpg button", "Cancel"));
    await sleep(200);
  }
  await app.run(root);
  await sleep(300);
  const made = (await app.run(press(".main button", "New routine"))) && (await app.until(`!!document.querySelector('.main .rt-formpg') && ${title} === 'New routine'`, 10_000).then(() => true, () => false));
  if (!made) findings.push({ view: `Routines > New routine [${vp} ${MODE}]`, rule: "missing-view", detail: "no New routine button" });
  else {
    await sleep(250);
    n++;
    await auditView(app, "Routines > New routine", vp, findings, shot && `${shot}-new`, { hash: RUNS, el: ".main .rt-pane .u-bar-t", text: /^New routine$/ });
    await app.run(press(".main .rt-formpg button", "Cancel"));
    await sleep(150);
  }
  return n;
}

/**
 * A live schedule on the project's board, so its Schedules tab never draws empty however long a run has gone on: the
 * demo's own follow-ups fire after 20 and 60 minutes. When `board.schedules` has no live row, one is set in
 * `#deploy/prod` an hour out, by an agent thread that posted on the board (one that posted in `deploy/prod` first), so
 * its row has a holder's link and Cancel. Returns the live rows' count after; throws with what the hub said if it can't.
 */
export function ensureLiveSchedule(hub, project) {
  const live = () => hubRead(hub, "board.schedules", { project }).schedules.filter((x) => !x.state || x.state === "live").length;
  const had = live();
  if (had > 0) return had;
  const posts = hubRead(hub, "board.read", { project, all: true, limit: 500 }).posts.filter((p) => p.by?.kind === "thread");
  const agent = (posts.find((p) => p.path === "deploy/prod") ?? posts[0])?.by.thread;
  if (!agent) throw new Error("no agent thread on the board to hold a schedule");
  hubCmd(hub, "board.schedule", { channel: "deploy/prod", body: "Check the train again", in: 3600 }, agent);
  const now = live();
  if (!now) throw new Error("board.schedule left no live schedule");
  return now;
}

/**
 * The agent board (Board.tsx) on an iPad in landscape (1194x834, a finger; its board 863): Stream across every channel,
 * with a thread open in its drawer (its labels, #channel, Copy link, Claimed block and replies), and filtered by one of
 * its labels (the filter's chip beside search); then Inspect with its drawer shut, open on Claimed (each task's title,
 * holder and Release), and on Schedules. Every target a finger's, 44 each way: a stream row's labels, channel and
 * Details are words there, its tap opening the thread (Row.tsx `still`). The layout it remembers is forgotten after.
 */
async function boardViews(app, project, vp, findings, shot) {
  let n = 0;
  const J = JSON.stringify;
  const BOARD = inProject(project, "/board(/|$)");
  const escape = `document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`;
  const missing = (view, detail) => findings.push({ view: `${view} [${vp} ${MODE}]`, rule: "missing-view", detail });
  const audit = async (view, slug, el, text) => {
    await sleep(250);
    n++;
    await auditView(app, view, vp, findings, shot && `${shot}-${slug}`, { hash: BOARD, el, ...(text ? { text } : {}) });
  };
  await app.run(`localStorage.removeItem('pill.board.layout')`);
  await app.run(`window.__pill.go({ project: ${J(project)}, screen: { kind: "board" } })`);
  if (!(await app.until(`document.querySelectorAll('.s10m .ab-log .ab-row').length > 5 && document.querySelectorAll('.s10m .ab-li').length > 2`, 15_000).then(() => true, () => false))) {
    missing("Board > Stream", "the board drew no messages");
    return n;
  }
  await app.run(`(() => { const e = [...document.querySelectorAll('.s10m .ab-li')].find((e) => e.querySelector('.ab-nm')?.textContent.trim() === 'All channels'); e?.click(); return !!e; })()`);
  await app.until(`!!document.querySelector('.s10m .ab-log .ab-row .ab-chn')`, 10_000).catch(() => {});
  await audit("Board > Stream", "stream", ".s10m.ab-a .ab-log .ab-row .ab-chn");

  // A thread with labels and replies, picked by a tap on its row: the drawer over the stream.
  const opened = await app.run(`(() => { const r = [...document.querySelectorAll('.s10m .ab-log .ab-row:not(.reply)')].find((r) => r.querySelector('.ab-lbl') && r.querySelector('.ab-rep')); r?.click(); return !!r; })()`);
  if (!opened || !(await app.until(`!!document.querySelector('.s10m .ab-insp.open .ab-meta .ab-chn') && !!document.querySelector('.s10m .ab-insp.open .ab-blk .ab-lbl')`, 10_000).then(() => true, () => false))) missing("Board > Stream, a thread open", "no row with labels and replies opened its thread");
  else {
    await audit("Board > Stream, a thread open", "stream-thread", ".s10m .ab-insp.open .ab-meta .ab-chn");
    // One of its labels pressed: the stream filtered by it, its chip beside search.
    await app.run(`document.querySelector('.s10m .ab-insp.open .ab-blk .ab-lbl')?.click()`);
    await app.run(escape);
    if (!(await app.until(`!!document.querySelector('.s10m .ab-chips .ab-chip') && !document.querySelector('.s10m .ab-insp.open') && document.querySelectorAll('.s10m .ab-log .ab-row').length > 0`, 10_000).then(() => true, () => false))) missing("Board > Stream, filtered", "pressing a label drew no filter chip");
    else {
      await audit("Board > Stream, filtered", "stream-filtered", ".s10m .ab-chips .ab-chip");
      await app.run(`[...document.querySelectorAll('.s10m .ab-chips .ab-chip')].forEach((c) => c.click())`);
      await app.until(`!document.querySelector('.s10m .ab-chips .ab-chip')`, 5_000).catch(() => {});
    }
  }

  // Inspect: under 960 its inspector a drawer, shut until asked; the bar's button opens it on Claimed.
  await app.run(`[...document.querySelectorAll('.s10m .ab-seg [data-slot=segmented-control-item]')].find((e) => e.textContent.trim() === 'Inspect')?.click()`);
  if (!(await app.until(`!!document.querySelector('.s10m.ab-b') && !document.querySelector('.s10m .ab-insp.open')`, 10_000).then(() => true, () => false))) missing("Board > Inspect", "Inspect did not open with its drawer shut");
  else {
    await audit("Board > Inspect", "inspect", ".s10m.ab-b .ab-bar .ab-ib[aria-controls=ab-insp][aria-expanded=false]");
    await app.run(`document.querySelector('.s10m .ab-bar .ab-ib[aria-controls=ab-insp]')?.click()`);
    if (!(await app.until(`document.querySelectorAll('.s10m .ab-insp.open .ab-tlink').length > 0`, 10_000).then(() => true, () => false))) missing("Board > Inspect, Claimed", "the Inspector button opened no Claimed tasks");
    else {
      await audit("Board > Inspect, Claimed", "inspect-claimed", ".s10m .ab-insp.open .ab-tab[data-selected]", /^Claimed/);
      // The demo's own schedules fire 20 and 60 minutes in: on the live hub, one is set first if none is left (a `--url`
      // run has no hub to write to and takes the board as it is).
      let seeded = "";
      if (app.hub) {
        try {
          ensureLiveSchedule(app.hub, project);
        } catch (e) {
          seeded = `; no live schedule could be set: ${String(e?.message ?? e).slice(0, 200)}`;
        }
      }
      await app.run(`[...document.querySelectorAll('.s10m .ab-insp .ab-tab')].find((t) => t.textContent.trim().startsWith('Schedules'))?.click()`);
      if (!(await app.until(`document.querySelectorAll('.s10m .ab-insp.open .ab-ipane[data-selected] .ab-lt tbody tr').length > 0 && /^Schedules/.test(document.querySelector('.s10m .ab-insp .ab-tab[data-selected]')?.textContent.trim() ?? '')`, 10_000).then(() => true, () => false))) missing("Board > Inspect, Schedules", `no schedules on the Schedules tab${seeded}`);
      else await audit("Board > Inspect, Schedules", "inspect-schedules", ".s10m .ab-insp.open .ab-tab[data-selected]", /^Schedules/);
      await app.run(escape);
    }
  }
  await app.run(`localStorage.removeItem('pill.board.layout')`);
  return n;
}

// Settings > Integrations as Wave B draws it (INTEGRATIONS_UNIFIED_SPEC 5-8; Review 1 P2-13): the area, a category, a
// search, Add custom plugin, four integrations' pages (a CLI with profiles, a browser per machine, a machine's own tool
// and a vendor's server), a profile, the place access sheet, the sign-in sheet for a key, no sign-in, several ways in,
// a hosted server and an extension, Inbox with a thread's access request and its page, and the thread's two cards: at a
// desktop's 1440 (a mouse), an iPad's 834 and a phone's 390 (a finger), in every mode. On a demo of its own: its hub
// reads the built-in integrations (`plugins`), seeded through the hub's own commands as a member makes it, and a thread asked to
// "show me integrations" calls the hub's integration tools as an agent does (demo/run.mjs).
const WAVE_B_HUB = resolve(APP, "../../target/release/pill-hub");
async function waveBWalk(findings) {
  const { execFileSync } = await import("node:child_process");
  const J = JSON.stringify;
  // Room for the turn below that asks for access: on the lean seed's eight it may start after its 30 s wait is over.
  const app = guarded(await openApp({ hover: true, plugins: true, room: WAKE_ROOM }), 10_000);
  TOUCHED = false;
  let n = 0;
  try {
    await stillCapsules(app);
    const hub = app.hub;
    const cmd = (name, a) => {
      try {
        return JSON.parse(execFileSync(WAVE_B_HUB, ["cmd", name, J(a), "--data", hub]).toString());
      } catch (e) {
        try {
          return JSON.parse(String(e.stdout || "{}") || "{}");
        } catch {
          return { ok: false };
        }
      }
    };
    const rows = (kind) => JSON.parse(execFileSync(WAVE_B_HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
    const nodes = rows("node").filter((x) => !x.revoked && !x.sandbox);
    const studio = nodes.find((x) => /studio/i.test(String(x.name))) ?? nodes[0];
    const project = app.world.projects?.[0] ?? null;
    const refused = [];
    const seed = (what, name, a) => {
      const o = cmd(name, a);
      if (o?.ok === false || o?.result?.ok === false) refused.push(`${what}: ${J(o).slice(0, 200)}`);
      return o;
    };
    seed("github", "integration.connect", { integration_id: "github", default_node: studio?.id });
    seed("github Work", "integration.profile_add", { integration_id: "github", name: "Work", account_label: "octo-work", capability_tier: "standard", git: { forge: "github", clone_mode: "ssh", prs_enabled: true } });
    seed("github Personal", "integration.profile_add", { integration_id: "github", name: "Personal", account_label: "octo", capability_tier: "read_only" });
    // A name long enough that a request for it alone wraps its title on a phone, in its card and on its page.
    seed("github Release", "integration.profile_add", { integration_id: "github", name: "Northfield release engineering", slug: "release", account_label: "northfield-release", capability_tier: "standard" });
    seed("docker", "integration.connect", { integration_id: "docker" });
    seed("docker profile", "integration.profile_add", { integration_id: "docker", name: studio?.name ?? "Studio", node: studio?.id, capability_tier: "standard" });
    seed("your-browser", "integration.connect", { integration_id: "your-browser" });
    seed("browser Chrome", "integration.profile_add", { integration_id: "your-browser", name: "Chrome", account_label: `Chrome on ${studio?.name ?? "Studio"}`, node: studio?.id, capability_tier: "standard", fields: { browser_id: "chrome-1", browser_app: "Google Chrome", browser_name: "Chrome" } });
    seed("notion", "integration.connect", { integration_id: "notion" });
    seed("notion profile", "integration.profile_add", { integration_id: "notion", name: "Northfield", account_label: "Northfield workspace", capability_tier: "read_only" });
    // Signed in, as these screens mean them: a new profile starts unchecked, and an unchecked one is used by nothing, so
    // no thread could ask for access to it (itm_01MA7KBN3MNKNZXSTJW38FBPSA).
    refused.push(...signInSeeded(WAVE_B_HUB, hub).refused.map((why) => `signed in: ${why}`));
    const work = rows("integration_profile").find((p) => p.integration_id === "github" && p.name === "Work");
    if (project && work) seed("access", "integration.set_access", { place: { kind: "project", project }, integration_id: "github", all_profiles: false, max_capability_tier: "standard", profiles: [{ profile: work.id, max_capability_tier: "read_only" }] });
    /** The access request a thread of its own makes, asked to "show me integrations" (`of`: which, and which profile of it). */
    const asked = async (title, of = "") => {
      const made = project ? cmd("thread.create", { project, title, harness: "claude-code" }) : null;
      const thread = made?.result?.output?.row?.id ?? made?.output?.row?.id ?? null;
      if (!thread) return undefined;
      cmd("thread.send", { thread, text: `show me integrations ${of}`.trim() });
      const mine = () => rows("integration_access_request").find((r) => r.thread === thread);
      for (let i = 0; i < 60 && !mine(); i++) await sleep(500);
      return mine();
    };
    const request = await asked("Checkout errors");
    const long = await asked("Release notes", "github release");
    if (refused.length) findings.push({ view: "Settings > Integrations (Wave B seed)", rule: "missing-view", detail: `the hub refused the seed: ${refused.join("; ")}` });
    if (!request) findings.push({ view: "Inbox > integration access request", rule: "missing-view", detail: "the thread's agent made no access request (demo/run.mjs, show me integrations)" });

    if (request && !long?.profile) findings.push({ view: "Thread > integration card, long title", rule: "missing-view", detail: "no request for the one profile with a long name (demo/run.mjs, show me integrations github release)" });

    const go = (screen, p = null) => app.run(`(window.__pill.go({ project: ${J(p)}, screen: ${J(screen)} }), true)`);
    const area = (...path) => go({ kind: "settings-page", area: "integrations", ...(path.length ? { path } : {}) });
    const PAGE = `!!document.querySelector('.us-page #us-t')?.textContent`;
    const SHEET = `!!document.querySelector('.u-sheet')`;
    const closeSheets = async () => {
      await app.run(`(() => { for (const b of document.querySelectorAll('.u-sheet .u-sheet-x')) b.click(); return true; })()`);
      await app.until(`!document.querySelector('.u-sheet')`, 5000).catch(() => {});
    };
    const press = (scope, words) => app.run(`(() => { const b = [...document.querySelectorAll(${J(`${scope} button`)})].find((b) => b.getClientRects().length && (b.textContent.trim() === ${J(words)} || b.getAttribute('aria-label') === ${J(words)})); b?.click(); return !!b; })()`);
    const primary = () => app.run(`(() => { const b = document.querySelector('.us-page .u-btn.pri:not(:disabled), .us-page button.pri:not(:disabled)'); b?.click(); return !!b; })()`);
    const setSearch = (q) => app.run(`(() => { const i = document.querySelector('.um-int-top input'); if (!i) return false; i.focus(); i.value = ${J(q)}; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    /** Audits a view once `ready` holds; a view that never draws is a finding. */
    const view = async (name, vp, ready, shot, want) => {
      const ok = await app.until(ready, 12_000).then(() => true, () => false);
      if (!ok) {
        missingView(findings, `${name} [${vp} ${MODE}]`, `never drew: ${J(await app.run(`({ hash: location.hash, title: document.querySelector('.us-page #us-t')?.textContent ?? null })`))}`, shot);
        return;
      }
      await sleep(300);
      n++;
      await auditView(app, name, vp, findings, shot, want);
    };
    // Where each lands: an Integrations address (`#/settings/integrations/<path>`) and its landmark.
    const INT = (path, el = ".us-page #us-t", text = null) => ({ hash: new RegExp(`^#/settings/integrations${path}`), el, text });
    const S = "Settings > Integrations";
    for (const mode of modes) {
      MODE = mode;
      clearModeShots(mode, "10b-int-");
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000).catch(() => {});
      for (const [w, h, tag] of [[1440, 900, "1440"], [834, 1194, "834"], [390, 844, "390"]]) {
        await setViewport(app, w, h);
        const vp = vpOf(w, h);
        const shot = (s) => shotsDir && `10b-int-${tag}-${s}`;
        // Surface A.
        await area();
        await view(`${S} (Wave B)`, vp, `${PAGE} && !!document.querySelector('.um-int-tabs')`, shot("root"), INT("$", ".um-int-tabs"));
        await area("all", "software_cloud");
        // The category is chosen in place: the address goes back to the area's own (`#/settings/integrations`).
        await view(`${S} > Software & Cloud`, vp, `${PAGE} && !!document.querySelector('.um-int-tab[aria-selected=true]#um-int-tab-software_cloud')`, shot("category"), INT("(/all(/software_cloud)?)?$", ".um-int-tab[aria-selected=true]"));
        await area();
        await app.until(`!!document.querySelector('.um-int-top input')`, 10_000).catch(() => {});
        await setSearch("ffmpeg");
        await view(`${S} > search`, vp, `!!document.querySelector('.um-int-found')`, shot("search"), INT("$", ".um-int-found"));
        await setSearch("");
        await area("plugins", "add");
        await view(`${S} > Add custom plugin`, vp, PAGE, shot("add-plugin"), INT("/plugins/add"));
        // Surface C.
        for (const [id, name] of [["github", "GitHub"], ["your-browser", "Your Browser"], ["docker", "Docker"], ["notion", "Notion"]]) {
          await area(id);
          await view(`${S} > ${name}`, vp, `${PAGE} && document.querySelector('.us-page #us-t')?.textContent.trim() !== 'Integrations'`, shot(id), INT(`/${id}$`, ".us-page #us-t", /^(?!Integrations$)./));
        }
        await area("github", "work");
        await view(`${S} > GitHub > Work`, vp, `${PAGE} && /Work/.test(document.querySelector('.us-page #us-t')?.textContent ?? '')`, shot("github-work"), INT("/github/work", ".us-page #us-t", /Work/));
        await area("github");
        await app.until(PAGE, 10_000).catch(() => {});
        await sleep(300);
        const access = await app.run(`(() => { const s = [...document.querySelectorAll('.us-sec')].find((s) => /^Access/.test(s.querySelector('h2')?.textContent.trim() ?? '')); const b = s?.querySelector('button.us-row, .us-row-go'); b?.click(); return !!b; })()`);
        if (access) await view(`${S} > GitHub > Access sheet`, vp, SHEET, shot("access-sheet"), INT("/github", ".u-sheet"));
        else findings.push({ view: `${S} > GitHub > Access sheet [${vp} ${MODE}]`, rule: "missing-view", detail: "no Access row opens the place's sheet" });
        await closeSheets();
        // Surface B: a key with fields and secrets, no sign-in, several ways in, a hosted server's sign-in with a site to
        // pick, an extension.
        for (const [id, name] of [["alibaba-cloud", "Alibaba Cloud (a key)"], ["agent-browser", "Web Browser (no sign-in)"], ["emails", "Email (ways in)"], ["datadog", "Datadog (hosted sign-in)"]]) {
          await area(id);
          await app.until(PAGE, 10_000).catch(() => {});
          await sleep(250);
          if (!(await primary())) {
            findings.push({ view: `${S} > ${name} sheet [${vp} ${MODE}]`, rule: "missing-view", detail: "no Connect on its page" });
            continue;
          }
          await view(`${S} > ${name} sheet`, vp, SHEET, shot(`sheet-${id}`), INT(`/${id}`, ".u-sheet"));
          await closeSheets();
        }
        await area("your-browser");
        await app.until(PAGE, 10_000).catch(() => {});
        await sleep(250);
        if (await press(".us-page", "Add browser")) await view(`${S} > Your Browser > Add browser sheet`, vp, SHEET, shot("sheet-extension"), INT("/your-browser", ".u-sheet"));
        else findings.push({ view: `${S} > Your Browser > Add browser sheet [${vp} ${MODE}]`, rule: "missing-view", detail: "no Add browser" });
        await closeSheets();
        // Surface D: Inbox with the request, its page, and the thread's cards.
        if (request) {
          await go({ kind: "needs" });
          // At an iPad's width under a finger the Inbox list is the main walk's "Needs you" (its known target debt is
          // that screen's, TABLET_DEBT), here with the access request among its rows.
          await view(POINTER === "finger" && w > PHONE_MAX ? "Needs you" : "Inbox (with an access request)", vp, `!!document.querySelector('.col') && /GitHub/.test(document.body.innerText)`, shot("inbox"), AT.inbox);
          await app.run(`(location.hash = ${J(`#/needs/${request.id}`)}, true)`);
          await view("Inbox > integration access request", vp, `/Allow once/.test(document.body.innerText)`, shot("inbox-request"), { hash: new RegExp(`^#/(needs|inbox)/${reEsc(request.id)}$`), el: ".main", text: /Allow once/ });
          // The thread's cards at the desktop's and the phone's widths: at an iPad's the thread around them (its composer,
          // its folds) is the main walk's, with target debt of its own that the cards do not add to.
          if (POINTER === "finger" && w > PHONE_MAX) continue;
          await go({ kind: "thread", id: request.thread }, request.project ?? project);
          await app.run(`(() => { const c = [...document.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Allow once'); c?.scrollIntoView({ block: 'center' }); return !!c; })()`);
          await view("Thread > integration cards", vp, `/Allow once/.test(document.body.innerText) && /Not now/.test(document.body.innerText)`, shot("thread-cards"), { ...AT.thread(request.thread), text: /Allow once/ });
          // On a phone, a title of several lines: the card's head (card-head-alignment), and the request's page with it whole.
          if (w > PHONE_MAX || !long?.profile) continue;
          const LONG = `[...document.querySelectorAll('.um-int-card .ue-card-t')].find((t) => t.getClientRects().length && /release engineering/.test(t.textContent))`;
          await go({ kind: "thread", id: long.thread }, long.project ?? project);
          await app.until(`!!${LONG}`, 12_000).catch(() => {});
          await app.run(`(${LONG}?.scrollIntoView({ block: 'center' }), true)`);
          await view("Thread > integration card, long title", vp, `(() => { const t = ${LONG}; return !!t && t.getBoundingClientRect().height > 1.5 * parseFloat(getComputedStyle(t).lineHeight); })()`, shot("thread-card-long"), { ...AT.thread(long.thread), text: /release engineering/ });
          await app.run(`(location.hash = ${J(`#/needs/${long.id}`)}, true)`);
          await view("Inbox > integration access request, long title", vp, `/release engineering/.test(document.querySelector('.um-int-rqp > .pgh h1')?.innerText ?? '')`, shot("inbox-request-long"), { hash: new RegExp(`^#/(needs|inbox)/${reEsc(long.id)}$`), el: ".um-int-rqp", text: /release engineering/ });
        }
      }
    }
  } catch (e) {
    findings.push({ view: "Settings > Integrations (Wave B)", rule: "missing-view", detail: `the walk stopped: ${String(e?.message ?? e).split("\n", 1)[0].slice(0, 300)}` });
  } finally {
    await app.close();
  }
  return n;
}

/**
 * A project's sidebar with what uux-spacing-rhythm measures, on its real rows (the plain seed has neither a pinned nor
 * a settled discussion, and every fold starts closed): one discussion pinned (`thread.pin`) and one settled
 * (`thread.archive`, as Settle does), so the pinned divider and both halves' Settled folds are drawn; every Settled fold
 * opened; audited; then each fold closed and both put back, whatever happened.
 *
 * The pin goes on the first unpinned row drawn (a pin is the sidebar's alone, so one waiting in the queue may take it),
 * never on the Desk's two threads (deskViews). Settling is not undone by bringing a discussion back: the hub withdraws
 * its open asks, ends its board watches and schedules and forgets the outcome it keeps (`thread.archive`), and
 * `thread.unarchive` restores none of it. So a seeded discussion is settled only when it is at rest (not queued or at
 * work) and holds none of that: no mark on its row, no open ask raised in it or to it as Hive, no outcome it keeps, and
 * nothing the hub says settling it would stop (`lifecycle.preflight`); it is brought back with `thread.unarchive`. When
 * none qualifies (the plain seed's all wait in the queue), the lint makes an empty discussion of its own in the project
 * (`thread.create`, asleep, nothing attached, checked by the same preflight), settles that, and removes it after
 * (`thread.remove`). If that discussion cannot be made, or its preflight says settling it would stop anything, nothing
 * is pinned or settled and the view is a finding.
 *
 * What the hub holds (every open ask, the project's pins and settled threads, its outcomes' keepers) is read from the
 * hub before anything changes and again once all is put back; any difference is a finding, and both counts are said.
 * The hub's own hidden discussions are left out: it opens a Hive check-in in the project every ten minutes and settles
 * it as its turn ends, so one that ended between the two reads is the hub's doing, never the lint's.
 * Under --url (another hub's data) nothing is changed: the folds already there are opened, audited and closed.
 */
const SETTLED_FOLDS = `[...document.querySelectorAll('.col .tfl')].filter((f) => f.getClientRects().length && (f.querySelector('.fh')?.textContent ?? '').trim().startsWith('Settled'))`;
const foldsTo = (open) => `(() => { let n = 0; for (const f of ${SETTLED_FOLDS}) { const b = f.querySelector('.fh[aria-expanded="${open ? "false" : "true"}"]'); if (b) { b.click(); n++; } } return n; })()`;
// A list read from the hub as the app reads one (`watchPicks`): its keys and the named fields of each, the watch let go
// after. The device keeps a row or a list only while something on screen watches it, so a plain `row()` or `list()`
// reads nothing here; and a watch answers first with what the device has (nothing, for a list newly watched), so it is
// read once `ready` holds of what came (every row asked for there), or else once nothing has come for 4s. Null when
// nothing came in 15s.
const PICKS_FN = `(spec, fields, ready) => new Promise((done) => {
  const t = __pill.the();
  let off = null, end = false, last = null, still = null;
  const finish = (v) => { if (end) return; end = true; clearTimeout(cap); clearTimeout(still); done(v); setTimeout(() => off && off(), 0); };
  const cap = setTimeout(() => finish(last), 15000);
  const came = (v) => {
    last = { keys: [...v.keys].map(String), picked: { ...v.picked } };
    if (ready && ready(last)) return finish(last);
    clearTimeout(still);
    still = setTimeout(() => finish(last), 4000);
  };
  off = t.watchPicks(spec, fields, (v) => { if (v && !end) came(v); });
  if (end) setTimeout(() => off && off(), 0);
})`;
// Ready: a list with rows, each come with its fields; or one holding every key `need` names.
const SOME = `(p) => p.keys.length > 0 && p.keys.every((k) => p.picked[k])`;
const HAS = (need) => `(p) => ${JSON.stringify(need)}.every((k) => p.picked[k])`;
// What the hub holds that settling could change: every open ask, and the project's threads' pins and settled states and
// its outcomes' keepers. Read live from the hub before and after (`PICKS_FN`). Not its hidden discussions
// (`origin.hidden`, a Hive check-in), which the hub opens and settles on its own clock.
export const HELD_SNAPSHOT = (project) => `(async () => {
  const picks = ${PICKS_FN};
  const asks = await picks({ kind: 'ask', where: { state: 'open' } }, ['thread'], ${SOME});
  const threads = await picks({ kind: 'thread', where: { project: ${JSON.stringify(project)} } }, ['state', 'pinned', 'origin.hidden'], ${SOME});
  const outcomes = await picks({ kind: 'outcome', where: { project: ${JSON.stringify(project)} } }, ['keeper'], ${SOME});
  if (!asks || !threads || !outcomes) return { unread: [!asks && 'asks', !threads && 'threads', !outcomes && 'outcomes'].filter(Boolean) };
  const sorted = (a) => [...a].map(String).sort();
  const shown = threads.keys.filter((k) => threads.picked[k]?.['origin.hidden'] !== true);
  return {
    asks: sorted(asks.keys),
    pinned: sorted(shown.filter((k) => threads.picked[k]?.pinned === true)),
    archived: sorted(shown.filter((k) => threads.picked[k]?.state === 'archived')),
    keepers: sorted(outcomes.keys.filter((k) => outcomes.picked[k]?.keeper).map((k) => k + '>' + outcomes.picked[k].keeper)),
  };
})()`;
export const heldDiff = (a, b) => {
  const out = [];
  for (const part of ["asks", "pinned", "archived", "keepers"]) {
    const was = new Set(a[part]), now = new Set(b[part]);
    const gone = a[part].filter((k) => !now.has(k)), came = b[part].filter((k) => !was.has(k));
    if (gone.length || came.length) out.push(`${part}: ${gone.length ? `lost ${gone.join(", ")}` : ""}${gone.length && came.length ? "; " : ""}${came.length ? `gained ${came.join(", ")}` : ""}`);
  }
  return out;
};
async function spacingViews(app, project, vp, findings, shot) {
  const name = externalUrl ? "Project (Cobalt) > Settled" : "Project (Cobalt) > Pinned & Settled";
  const view = `${name} [${vp} ${MODE}]`;
  await app.run(`window.__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "none" } })`);
  if (!(await app.until(`!!document.querySelector('.col section[aria-label="Discussions"], .col section[aria-label="Outcomes"]')`, 10_000).then(() => true, () => false))) {
    findings.push({ view, rule: "missing-view", detail: "the project's sidebar did not draw its halves" });
    return 0;
  }
  await sleep(300);
  let mine = null;
  let before = null;
  try {
    if (!externalUrl) {
      // The discussion to pin: the first unpinned one drawn in the main list (not the Desk's two, deskViews). The one to
      // settle: any of the project's own discussions at rest (the member's, listed, not queued or at work, not the pinned
      // one, not the Desk's) that holds nothing settling would end, whether or not it is in the six rows drawn, since a
      // settled one shows in the Settled fold either way. One row at least is left under the pinned one, so the divider
      // stands between two rows.
      const picked = await app.run(`(async () => {
        const t = __pill.the();
        const picks = ${PICKS_FN};
        const project = ${JSON.stringify(project)};
        const skip = new Set(${JSON.stringify((app.world?.threads ?? []).slice(0, 2))});
        const shown = [...document.querySelectorAll('.col section[aria-label="Discussions"] li.trw[data-row-id]')].filter((li) => li.getClientRects().length).map((li) => li.dataset.rowId);
        const ready = (p) => p.keys.length > 0 && shown.every((k) => p.picked[k]);
        const threads = await picks({ kind: 'thread', where: { project } }, ['state', 'pinned', 'title', 'origin.kind', 'origin.hidden', 'parent.as'], ready);
        const asks = await picks({ kind: 'ask', where: { state: 'open' } }, ['thread', 'for_hive'], ${SOME});
        const outcomes = await picks({ kind: 'outcome', where: { project } }, ['keeper'], ${SOME});
        if (!threads || !asks || !outcomes) return { why: 'the hub did not answer the project\\'s threads, the open asks or the outcomes' };
        const row = (id) => threads.picked[id];
        // A pin is the sidebar's alone: any row drawn unpinned may take one, waiting in the queue or not. Settling is not:
        // only a discussion at rest (not queued, at work or settled already) is ever settled.
        const pinnable = (id) => !!row(id) && row(id).state !== 'archived' && row(id).pinned !== true;
        const quiet = (id) => pinnable(id) && !['queued', 'running', 'warm'].includes(row(id).state);
        const lis = [...document.querySelectorAll('.col section[aria-label="Discussions"] li.trw[data-row-id]')]
          .filter((li) => li.getClientRects().length && !li.querySelector('.pin-mk, .pin-rule') && !skip.has(li.dataset.rowId) && pinnable(li.dataset.rowId));
        if (lis.length < 2) return { why: lis.length + ' unpinned discussions drawn in the main list (needs 2: one to pin, one under it; ' + shown.length + ' drawn, ' + threads.keys.length + ' read from the hub, ' + shown.filter((k) => threads.picked[k]).length + ' of the drawn among them' + (shown[0] ? ', the first ' + JSON.stringify(threads.picked[shown[0]] ?? null) : '') + ')' };
        const pin = lis[0].dataset.rowId;
        const drawn = new Map(lis.map((li) => [li.dataset.rowId, li]));
        const title = (id) => String(row(id)?.title ?? '');
        // The member's own discussions of the project, as the sidebar lists them (not a routine's run, a helper or a
        // hidden hub thread), with the ones drawn. In a stable order (by title), the ones not drawn first, so the six rows
        // drawn stay as they were.
        const listed = threads.keys.map(String).filter((id) => row(id)?.['origin.kind'] === 'member' && !row(id)?.['origin.hidden'] && row(id)?.['parent.as'] !== 'helper' && quiet(id));
        const own = [...new Set([...listed, ...[...drawn.keys()].filter(quiet)])].filter((id) => id !== pin && !skip.has(id))
          .sort((a, b) => (drawn.has(a) - drawn.has(b)) || (title(a) < title(b) ? -1 : title(a) > title(b) ? 1 : a < b ? -1 : 1));
        const turned = [];
        for (const id of own) {
          if (drawn.has(id) && lis.length < 3) continue;
          const held = [];
          if (drawn.get(id)?.querySelector('.mk')) held.push('a mark on its row');
          const n = asks.keys.filter((k) => String(asks.picked[k]?.thread ?? '') === id || String(asks.picked[k]?.for_hive ?? '') === id).length;
          if (n) held.push(n + ' open ask(s)');
          if (outcomes.keys.some((k) => String(outcomes.picked[k]?.keeper ?? '') === id)) held.push('an outcome it keeps');
          let w = null;
          try { w = await t.read('lifecycle.preflight', { action: 'archive', target: { kind: 'thread', thread: id } }); } catch (e) { held.push('no preflight: ' + String(e && e.message || e)); }
          if (w) {
            const stops = ['threads', 'routines', 'schedules', 'watches', 'asks'].map((k) => [k, (w[k] ?? []).length]).filter(([, c]) => c).map(([k, c]) => c + ' ' + k);
            if (w.wakes) stops.push(w.wakes + ' wakes');
            if (stops.length) held.push('settling would stop ' + stops.join(', '));
          }
          if (!held.length) return { pin, settle: id, pinTitle: title(pin), settleTitle: title(id), drawn: drawn.has(id), turned };
          turned.push(title(id) + ' (' + held.join('; ') + ')');
        }
        // None of the project's own at rest with nothing attached (the plain seed's discussions all wait in the queue):
        // the lint makes one of its own to settle, and removes it after.
        return { pin, settle: null, pinTitle: title(pin), turned, looked: own.length };
      })()`);
      if (!picked.why && !picked.settle) {
        // Its own discussion, empty and asleep, made after `before` is read (below) so the hub ends as it began.
        picked.make = true;
        picked.settleTitle = "Lint: settled for the spacing audit";
      }
      if (picked.why) findings.push({ view, rule: "missing-view", detail: `nothing pinned or settled: ${picked.why}` });
      else {
        console.log(`layout-lint: spacingViews picked pin=${picked.pin} (${picked.pinTitle}) settle=${picked.make ? `a discussion of its own (${picked.settleTitle}), none of the ${picked.looked} at rest holding nothing` : `${picked.settle} (${picked.settleTitle}${picked.drawn ? "" : ", not among the rows drawn"})`} [${vp} ${MODE}]${picked.turned.length ? `; passed over ${picked.turned.join(", ")}` : ""}`);
        before = await app.run(HELD_SNAPSHOT(project));
        if (before.unread) {
          findings.push({ view, rule: "missing-view", detail: `nothing pinned or settled: the hub did not answer what it holds (${before.unread.join(", ")})` });
          picked.why = "unread";
        } else if (picked.make) {
          const made = await app.run(`(async () => {
            const p = __pill.the();
            const id = p.newId("thr_");
            const a = await p.send("thread.create", { id, project: ${JSON.stringify(project)}, title: ${JSON.stringify(picked.settleTitle)} }).answer;
            if (a?.ok === false) return { why: "the hub did not make it: " + (a.reason ?? "refused") };
            const w = await p.read('lifecycle.preflight', { action: 'archive', target: { kind: 'thread', thread: id } }).catch((e) => ({ failed: String(e && e.message || e) }));
            const stops = w.failed ? [w.failed] : ['threads', 'routines', 'schedules', 'watches', 'asks'].filter((k) => (w[k] ?? []).length).concat(w.wakes ? ['wakes'] : []);
            return { id, stops };
          })()`);
          if (made.why) {
            findings.push({ view, rule: "missing-view", detail: `nothing pinned or settled: no discussion of its own to settle: ${made.why}` });
            picked.why = "unmade";
          } else {
            picked.settle = made.id;
            mine = { made: made.id };
            if (made.stops.length) {
              findings.push({ view, rule: "missing-view", detail: `nothing pinned or settled: settling its own new discussion would stop ${made.stops.join(", ")}` });
              picked.why = "unclean";
            }
          }
        }
      }
      if (!picked.why) {
        mine = { ...picked, made: mine?.made ?? null };
        const said = await app.run(`(async () => {
          const p = __pill.the();
          const pin = await p.send("thread.pin", { thread: ${JSON.stringify(picked.pin)}, on: true }).answer;
          const settle = await p.send("thread.archive", { thread: ${JSON.stringify(picked.settle)} }).answer;
          return { pin: pin?.ok === false ? pin.reason ?? "refused" : null, settle: settle?.ok === false ? settle.reason ?? "refused" : null };
        })()`);
        if (said.pin || said.settle) findings.push({ view, rule: "missing-view", detail: `the hub did not take the pin or the settle: ${JSON.stringify(said)}` });
        if (!(await app.until(`!!document.querySelector('.col li.trw > .pin-rule') && ${SETTLED_FOLDS}.length >= (${HAS_OVERVIEW2} ? 1 : 2)`, 10_000).then(() => true, () => false)))
          findings.push({ view, rule: "missing-view", detail: `the pinned divider and the Settled folds (two, or Discussions' alone with outcomes on Overview) did not draw: ${JSON.stringify(await app.run(`({ rule: !!document.querySelector('.col .pin-rule'), folds: ${SETTLED_FOLDS}.length })`))}` });
      }
    }
    await app.run(foldsTo(true));
    if (!(await app.until(`${SETTLED_FOLDS}.some((f) => f.querySelector('.fh[aria-expanded="true"]'))`, 5_000).then(() => true, () => false))) {
      findings.push({ view, rule: "missing-view", detail: "no Settled fold opened" });
      return 0;
    }
    await sleep(300);
    // The project open with no screen (its sidebar), a Settled fold open in it.
    await auditView(app, name, vp, findings, shot, { hash: inProject(project, "/?$"), el: '.col .tfl .fh[aria-expanded="true"]', text: /^Settled/ });
    return 1;
  } finally {
    await app.run(foldsTo(false));
    // The lint's own discussion, made but never used (its settle refused before the pin): removed all the same.
    if (mine && !mine.pin && mine.made) await app.run(`__pill.the().send("thread.remove", { thread: ${JSON.stringify(mine.made)} }).answer.catch(() => null)`);
    if (mine && mine.pin) {
      const back = await app.run(`(async () => {
        const p = __pill.the();
        const made = ${JSON.stringify(mine.made)};
        const pin = await p.send("thread.pin", { thread: ${JSON.stringify(mine.pin)}, on: false }).answer.catch((e) => ({ ok: false, reason: String(e) }));
        // A seeded discussion is brought back; the lint's own is removed, so the hub holds what it held before.
        const restore = await (made ? p.send("thread.remove", { thread: made }) : p.send("thread.unarchive", { thread: ${JSON.stringify(mine.settle)} })).answer.catch((e) => ({ ok: false, reason: String(e) }));
        // Until the hub says both are back: the pin off and the discussion out of Settled.
        const picks = ${PICKS_FN};
        const back = async () => {
          const t = await picks({ kind: 'thread', where: { project: ${JSON.stringify(project)} } }, ['state', 'pinned'], ${HAS([mine.pin])});
          return !!t && t.picked[${JSON.stringify(mine.pin)}]?.pinned !== true && (made ? !t.keys.includes(made) : t.picked[${JSON.stringify(mine.settle)}]?.state !== 'archived');
        };
        let synced = false;
        for (let i = 0; i < 20 && !(synced = await back()); i++) await new Promise((r) => setTimeout(r, 250));
        return { pin: pin?.ok === false ? pin.reason ?? "refused" : null, restore: restore?.ok === false ? restore.reason ?? "refused" : null, synced };
      })()`);
      if (back.pin || back.restore || !back.synced) findings.push({ view, rule: "missing-view", detail: `the lint's pin or settle was not put back: ${JSON.stringify(back)}` });
      const after = await app.run(HELD_SNAPSHOT(project));
      const diff = after.unread ? [`the hub did not answer what it holds after (${after.unread.join(", ")})`] : heldDiff(before, after);
      if (after.unread) Object.assign(after, { asks: [], pinned: [], archived: [], keepers: [] });
      console.log(`layout-lint: spacingViews put back [${vp} ${MODE}]: open asks ${before.asks.length} -> ${after.asks.length}, pinned ${before.pinned.length} -> ${after.pinned.length}, settled ${before.archived.length} -> ${after.archived.length}, kept outcomes ${before.keepers.length} -> ${after.keepers.length}: ${diff.length ? `CHANGED (${diff.join("; ")})` : "nothing changed"}`);
      if (diff.length) findings.push({ view, rule: "missing-view", detail: `pinning and settling for the audit changed what the hub holds: ${diff.join("; ")}` });
    }
    await sleep(200);
  }
}

/**
 * The rebuilt setup guide's Permissions step (src/onboarding/flow/Permissions.tsx), on a Mac stood in (mac-layer.mjs), as
 * a demo's hub runs on Linux: nothing allowed; macOS 27.3's steps, the longest the page gets; and what is on, some apps
 * alone and Pill not answering. A Mac's window, so with a mouse: at 1440, and made narrow and short (760, 601 by 600);
 * onboarding-permissions-browser.test.mjs has it at 390 and 360.
 */
async function permissionsWalk(findings) {
  const J = JSON.stringify;
  const app = guarded(await withHubEnv({ PILL_HUB_FEATURES: "onboarding_flow,onboarding_permissions" }, () => openApp({ hover: true, bare: true })), 10_000);
  TOUCHED = false;
  let n = 0;
  const NAME = "Setup guide, Permissions";
  const row = (id) => `.ofl-perms [data-id=${J(id)}]`;
  try {
    await stillCapsules(app);
    await standInMac(app, { push: "prompt" });
    for (const mode of modes) {
      MODE = mode;
      clearModeShots(mode, "10d-perm-");
      for (const [w, h, tag] of [[1440, 900, "1440"], [760, 900, "760"], [601, 600, "601"]]) {
        await setViewport(app, w, h);
        const vp = vpOf(w, h);
        const view = async (name, ready, shot, el) => {
          if (!(await app.until(ready, 15_000).then(() => true, () => false))) return void missingView(findings, `${name} [${vp} ${MODE}]`, `never drew: ${await app.run("location.hash")}`, shotsDir && `10d-perm-${tag}-${shot}`);
          await sleep(500);
          n++;
          await auditView(app, name, vp, findings, shotsDir && `10d-perm-${tag}-${shot}`, { hash: /^#\/onboarding\/permissions$/, el });
        };
        await app.run("localStorage.removeItem('pill.onboarding')");
        await onMac(app, { query: mode === "paper" ? "?mode=paper" : "?mode=ink", hash: "#/onboarding/permissions" });
        await view(NAME, "document.querySelectorAll('.ofl-perms .onb-btn').length === 4", "none", ".ofl-perms");
        await setMacRow(app, { macos: "27.3" });
        await app.run(`(document.querySelector(${J(`${row("full_disk_access")} button`)}).click(), true)`);
        await view(`${NAME}, macOS 27.3`, "document.querySelectorAll('.ofl-perms .ofl-how li').length === 4", "steps", ".ofl-perms .ofl-how");
        await setMacRow(app, { macos: "27.3", some: true, items: { screen_recording: "granted" } });
        await app.run("window.__mac.set({ up: false })");
        await view(`${NAME}, some on`, `!!document.querySelector('.ofl-perms [data-state=some]') && !!document.querySelector('.ofl-perms [data-state=on]') && !!document.querySelector('.ofl-wait')?.textContent.trim()`, "some", ".ofl-perms [data-state=some]");
      }
    }
  } catch (e) {
    findings.push({ view: NAME, rule: "missing-view", detail: `the walk stopped: ${String(e?.message ?? e).split("\n", 1)[0].slice(0, 300)}` });
  } finally {
    await app.close();
  }
  return n;
}

/**
 * The rebuilt setup guide (src/onboarding/flow) on a hub with nothing in it that offers it, each screen in the states a
 * person meets: Welcome, at rest and with something typed; connecting to another device's Pill, and a link it can't
 * read; the assistant's name; the harnesses, at rest, with More open, one open on its sign-in and one signed in; the
 * phone, before pill.link is on, and with the other ways open and a code up; the agent's prompt; and Ready, with nothing
 * connected and with a harness. With a mouse at 1440, and with a finger at an iPad's 834 and a phone's 390. Memory and
 * Permissions, steps of some guides only, are pastSessionsWalk's and permissionsWalk's. Its views are never named as
 * onboardingViews names the older guide's: the baselines key what they let by on the name.
 */
async function setupGuideWalk(findings) {
  const J = JSON.stringify;
  const app = guarded(await withHubEnv({ PILL_HUB_FEATURES: "onboarding_flow,onboarding_join" }, () => openApp({ hover: true, bare: true })), 10_000);
  TOUCHED = false;
  let n = 0;
  const NAME = "Rebuilt setup guide";
  const row = (id) => `document.querySelector('.ofl .onb-hr[data-harness="${id}"]')`;
  const click = (el) => app.run(`(${el}.click(), true)`);
  const type = (sel, words) => app.run(`(() => { const i = document.querySelector(${J(sel)}); i.value = ${J(words)}; i.dispatchEvent(new InputEvent("input", { bubbles: true })); return true; })()`);
  try {
    await stillCapsules(app);
    for (const a of hubRows(app.hub, "account")) hubCmd(app.hub, "account.remove", { account: a.name });
    for (const mode of modes) {
      MODE = mode;
      clearModeShots(mode, "10h-guide-");
      for (const [w, h] of [[1440, 900], [834, 1194], [390, 844]]) {
        await setViewport(app, w, h);
        const vp = vpOf(w, h);
        // `ready`: what the state draws once it is up. `el`: what it alone has, on its own screen (`step`).
        const view = async (name, step, ready, slug, el) => {
          const shot = shotsDir && `10h-guide-${w}-${slug}`;
          if (!(await app.until(ready, 15_000).then(() => true, () => false))) return void missingView(findings, `${NAME}, ${name} [${vp} ${MODE}]`, `never drew: ${await app.run("location.hash")}`, shot);
          await sleep(500);
          n++;
          await auditView(app, `${NAME}, ${name}`, vp, findings, shot, { hash: step === "welcome" ? /^#\/onboarding$/ : new RegExp(`^#/onboarding/${step}$`), el: `.ofl-main[data-step=${step}] ${el}` });
        };
        const open = (step) => app.run(`(window.__pill.onboarding.open(${J(step)}), true)`);
        shipped(app.hub);
        // By the name only this computer has: connecting to another device's Pill is offered nowhere else (hubIsThisComputer).
        await app.send("Page.navigate", { url: "about:blank" });
        await app.send("Page.navigate", { url: `http://localhost:${app.port}/?mode=${mode}` });
        await app.until(`typeof __pill !== 'undefined' && __pill.whole !== false && !!__pill.onboarding && document.documentElement.dataset.mode === ${J(mode)} && __pill.the().status.caughtUp`, 30_000);
        await app.run("(localStorage.removeItem('pill.onboarding'), window.__pill.onboarding.reset(), true)");

        await open("welcome");
        await view("Welcome", "welcome", "!!document.querySelector('.ofl-cp input') && !!document.querySelector('.ofl-have')", "welcome", ".ofl-have");
        await type(".ofl-cp input", "Prices include tax");
        await view("Welcome, something typed", "welcome", "!!document.querySelector('.ofl-cp button:not([aria-disabled])')", "welcome-typed", ".ofl-cp button:not([aria-disabled])");
        await open("join");
        await view("Connect to another device", "join", "!!document.querySelector('.ofl-link input')", "join", ".ofl-link input");
        await type(".ofl-link input", "not a pairing link");
        await click("document.querySelector('.ofl-acts .pri')");
        await view("Connect to another device, a link it can't read", "join", "!!document.querySelector('#ofl-join-s')?.textContent.trim()", "join-fault", "#ofl-join-s");
        await open("assistant");
        await view("Assistant", "assistant", "!!document.querySelector('#onb-name') && document.querySelectorAll('.ofl-ideas .onb-chip').length > 0", "assistant", "#onb-name");

        await open("harnesses");
        await view("Harnesses", "harnesses", `!!${row("claude-code")} && !!${row("codex")}`, "harnesses", ".onb-hr");
        await click("document.querySelector('.ofl-more .onb-lk')");
        await view("Harnesses, More open", "harnesses", `!!${row("pi")}?.getClientRects().length`, "harnesses-more", '.ofl-more .onb-hr[data-harness="pi"]');
        hubCmd(app.hub, "harness.add", { name: "claude-code", version: "latest" });
        // In this page's copy first (its row offers no Add), so the screen opens again with it there.
        await app.until(`!!${row("claude-code")} && !${row("claude-code")}.querySelector('.onb-add')`, 15_000).catch(() => {});
        await open("welcome");
        await open("harnesses");
        await app.until(`!!${row("claude-code")}?.querySelector('.onb-hb')`, 15_000).catch(() => {});
        await app.run(`(() => { const r = ${row("claude-code")}; if (r && !r.classList.contains("open")) r.querySelector(".onb-hb")?.click(); return true; })()`);
        // The stand-in machine never says what it has: the other suggested row comes only once the screen stops waiting for
        // it (LOOK_MS, flow/Connect.tsx), then stays. Waited for, or a quick capture is without it and a slow one has it.
        await view("Harnesses, one to sign in to", "harnesses", `!!${row("claude-code")}?.querySelector('.acx-go') && !!${row("codex")}`, "harnesses-sign-in", ".onb-hr.open .acx-go");

        await open("devices");
        await view("Phone", "devices", "!!document.querySelector('.ofl-acts .onb-btn.pri')", "phone", ".ofl-acts .onb-btn.pri");
        await click("document.querySelector('.ofl-more .onb-lk')");
        const local = "[...document.querySelectorAll('.ofl-more [data-slot=segmented-control-item]')].find((b) => /^Local/.test(b.textContent.trim()))";
        await app.until(`!!${local}`, 10_000);
        // On this network alone: a code with nothing outside this machine asked for.
        await click(local);
        await view("Phone, a code up", "devices", "!!document.querySelector('.ofl-pair .pqr svg')", "phone-code", ".ofl-pair .pqr svg");
        await open("agent");
        await view("Agent", "agent", "!!document.querySelector('.ofl-prompt pre')?.textContent.trim() && document.querySelectorAll('.ofl-ck li').length > 0", "agent", ".ofl-prompt pre");
        await open("ready");
        await view("Ready, nothing connected", "ready", "!!document.querySelector('.ofl-kv dd.none') && !document.querySelector('.ofl-acts .onb-btn.q')", "ready-none", ".ofl-kv dd.none");

        // One signed in (its account stood in, account-layer.mjs): its row, and what Ready says with it. Stood in with the
        // guide closed: what reads the accounts is told of it only when it starts after the layer is in.
        hubCmd(app.hub, "harness.add", { name: "opencode", version: "latest" });
        await app.run("(window.__pill.onboarding.close(), true)");
        await app.until("!document.querySelector('.ofl')", 10_000);
        await app.run(ACCOUNT_LAYER);
        await app.run(`(window.__shot.auth.opencode = { mode: "account", account: "opencode" }, window.__shot.account("opencode", ${J(signedOpenCode(true))}), window.__shot.tell())`);
        await open("ready");
        await view("Ready", "ready", "!!document.querySelector('.ofl-acts .onb-btn.q')", "ready", ".ofl-acts .onb-btn.q");
        await open("harnesses");
        await view("Harnesses, one signed in", "harnesses", `!!${row("opencode")}?.getClientRects().length && !!${row("codex")} && !!document.querySelector('.ofl-acts .onb-btn.pri:not([aria-disabled])')`, "harnesses-signed-in", '.onb-hr[data-harness="opencode"]');
      }
    }
  } catch (e) {
    findings.push({ view: NAME, rule: "missing-view", detail: `the walk stopped: ${String(e?.message ?? e).split("\n", 1)[0].slice(0, 300)}` });
  } finally {
    await app.close();
  }
  return n;
}

/**
 * Low-bandwidth mode (src/lowBandwidth.ts) on a line said slow: Connections (connectionsPage), a reply whose pictures are
 * held beside one that could not be read, Health open with its row, where the foot says Low bandwidth or, on a phone, in
 * More's sheet, an ask whose gallery and two compared are held (their tiles stacked where a cell is narrow; a phone shows
 * one of the two at a time, in an ask already answered), its card in the thread naming its pictures, and the library's grid, no file of it read.
 * With a mouse at 1440, and with a finger at an iPad's 834 and a phone's 390.
 */
async function lowBandwidthWalk(findings) {
  const J = JSON.stringify;
  const app = guarded(await withHubEnv({ PILL_HUB_FEATURES: "low_bandwidth_mode,deliverables_library_v2" }, () => openApp({ hover: true })), 10_000);
  let n = 0;
  const NAME = "Low-bandwidth mode";
  let homeDown;
  try {
    // No fault to say first: the foot then says Low bandwidth.
    homeDown = await homeServerUp(app);
    await stillCapsules(app);
    const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Pricing page captures", harness: "claude-code" }).answer`);
    const id = made.output.row.id;
    const text = "The new page:\n\n![](shots/pricing-desktop.png)\n\n![Checkout on an iPad, second round](shots/checkout-ipad.png)\n\n![](shots/homepage-hero-second-round-with-the-warmer-ground-and-larger-type.png)\n\n![](gone.png)";
    await fetch(`http://127.0.0.1:${app.port}/__demo/say`, { method: "POST", body: J({ thread: id, entries: [{ kind: "text", text }] }) });
    const two = [["Round two", "shots/checkout-ipad.png"], ["Round one", "shots/checkout-ipad-first-round.png"]];
    const raise = (thread, title) => {
      hubCmd(app.hub, "ask.raise", {
        thread,
        title,
        context: "Both are built and pass checks.",
        blocks: [
          { kind: "gallery", title: "On an iPad", items: two.map(([title, src]) => ({ src, title })) },
          { kind: "compare", title: "Side by side", items: two.map(([label, src]) => ({ label, block: { kind: "media", src } })) },
        ],
        attachments: two.map(([title, at]) => ({ kind: "file", at, title })),
        parts: [{ kind: "approve", action: "Ship round two", does: "Puts it on the checkout page.", where: "The checkout page", undo: "Round one stays on file." }],
      });
      return hubRows(app.hub, "ask").find((a) => a.title === title);
    };
    const open = raise(id, "Which checkout ships?").id;
    // The phone opens one already answered: its pictures are the same, and it has no answer bar. That bar ends an open ask
    // edge to edge by design (asks-focus.css `.phn .akv .akb`), which rule 2 says of it, and it is no part of the mode:
    // ask-answer-bar.test.mjs measures it.
    const past = await app.run(`__pill.the().send("thread.create", { project: null, title: "Checkout captures", harness: "claude-code" }).answer`);
    const done = raise(past.output.row.id, "Which checkout did we ship?");
    hubCmd(app.hub, "ask.answer", { ask: done.id, part: done.parts[0].id, value: { kind: "yes" } });
    seedTextDeliverable(app.hub, { name: "Launch plan.md", mime: "text/markdown", text: "# Launch plan\n\nShip it on Friday.", title: "Launch pack" });
    for (const mode of modes) {
      MODE = mode;
      clearModeShots(mode, "10f-low-");
      for (const [w, h] of [[1440, 900], [834, 1194], [390, 844]]) {
        await setViewport(app, w, h);
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
        await app.until(`typeof __pill !== 'undefined' && __pill.whole !== false && document.documentElement.dataset.mode === ${J(mode)} && __pill.the().status.caughtUp`, 30_000);
        const vp = vpOf(w, h);
        const shot = (name) => shotsDir && `10f-low-${w}-${name}`;
        await app.until(HEALTH_WELL, 15_000);
        n += await connectionsPage(app, vp, findings, shot("connections"));
        // The pictures' first bytes as a PNG of their own size says them; the last is not there.
        await app.run(`(() => { const p = __pill.the(), real = p.files; p.files = async (a) => {
          if (a?.what !== 'file' || !/^(shots\\/|gone)/.test(String(a.path))) return real.call(p, a);
          if (a.path === 'gone.png') return { piece: { error: 'No such file' } };
          const b = new Uint8Array(4096); b.set([0x89, 0x50, 0x4e, 0x47, 13, 10, 26, 10, 0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52, 0, 0, 0x0b, 0x40, 0, 0, 7, 8]);
          return { piece: { size: 3565158, bytes: b } };
        }; __pill.showLowBandwidth(${J(SLOW_LINE)}); __pill.go({ project: null, screen: { kind: 'thread', id: ${J(id)} } }); return true; })()`);
        const view = async (name, ready, slug, el, hash = new RegExp(`${reEsc(id)}`)) => {
          if (!(await app.until(ready, 15_000).then(() => true, () => false))) return void missingView(findings, `${NAME}, ${name} [${vp} ${MODE}]`, `never drew: ${await app.run("location.hash")}`, shot(slug));
          await sleep(500);
          n++;
          await auditView(app, `${NAME}, ${name}`, vp, findings, shot(slug), { hash, el });
        };
        await view("held pictures", `document.querySelectorAll('.th .limg-err[data-why=held] .limg-err-s bdi').length === 3 && !!document.querySelector('.th .limg-err[data-why=unavailable]')`, "held", ".th .limg-err[data-why=held]");
        if (w <= PHONE_MAX) {
          // A phone has no foot: Health is in More's sheet, over Home.
          await app.run(`(__pill.go({ project: null, screen: { kind: 'none' } }), true)`);
          await app.until(`!!document.querySelector('.u-dock-b[data-tab=more]')`, 10_000);
          await app.run(`(document.querySelector('.u-dock-b[data-tab=more]').click(), true)`);
          await app.until(`!!document.querySelector('.u-more .u-more-health')`, 10_000);
          await app.run(`(document.querySelector('.u-more .u-more-health').click(), true)`);
          await app.until(`!!document.querySelector('.u-more-hp [data-low-bandwidth]')`, 10_000);
          await sleep(500);
          n++;
          await auditView(app, `${NAME}, Health`, vp, findings, shot("health"), { hash: /./, el: ".u-more-hp [data-low-bandwidth]" });
        } else {
          await app.run(`(document.querySelector('.sft .hm').click(), true)`);
          await view("Health", `!!document.querySelector('.hp [data-low-bandwidth]')`, "health", ".hp [data-low-bandwidth]");
          await app.run(`(document.querySelector('.sft .hm').click(), true)`);
        }
        const ask = w <= PHONE_MAX ? done.id : open;
        await app.run(`(__pill.go({ project: null, screen: { kind: 'needs', ask: ${J(ask)} } }), true)`);
        await view("ask", `document.querySelectorAll('.main.akv .limg-err[data-why=held] .limg-err-s bdi').length === ${w <= PHONE_MAX ? 3 : 4}`, "ask", ".main.akv .rbk-grid .limg-err", new RegExp(reEsc(ask)));
        await app.run(`(__pill.go({ project: null, screen: { kind: 'deliverables' } }), true)`);
        await view("library", `!!document.querySelector('.dlx-c .dlx-mark') && !!document.querySelector('.dlx-c .dlx-size')`, "library", ".dlx-c .dlx-mark", /deliverables/);
      }
    }
  } catch (e) {
    findings.push({ view: NAME, rule: "missing-view", detail: `the walk stopped: ${String(e?.message ?? e).split("\n", 1)[0].slice(0, 300)}` });
  } finally {
    await app.close();
  }
  return n;
}

/**
 * The rebuilt setup guide's Memory step (src/onboarding/flow/Memory.tsx), its past sessions stood in (memory-layer.mjs)
 * as a demo's machine looks for none: every kind of row on two machines, then one importing, one read, one that could
 * not be and one not taken; and the same rows in Settings, Memory. With a mouse at 1440 and made narrow (760, 601), and
 * with a finger at an iPad's 834 and a phone's 390.
 */
async function pastSessionsWalk(findings) {
  const J = JSON.stringify;
  const app = guarded(await withHubEnv({ PILL_HUB_FEATURES: "onboarding_flow,onboarding_memory_import" }, () => openApp({ hover: true, bare: true })), 10_000);
  TOUCHED = false;
  let n = 0;
  const NAME = "Setup guide, Memory";
  const work = { ...CLAUDE, sessions_extra: [folder("~/.claude-work/projects", 57, { via: "~/.claude-work" })] };
  const orca = { ...CODEX, sessions_extra: [...CODEX.sessions_extra, folder("~/.config/orca/codex-runtime-home/home/sessions", 38, { via: "Orca" })] };
  try {
    await stillCapsules(app);
    shipped(app.hub);
    await sessionsIn(app, { machines: [machine([work, orca, OPENCODE], { apps: ["T3 Code", "Orca", "Conductor", "Paradev"] }), machine([CLAUDE], { node: FOUND_ON.mini, name: "Attic" })] });
    for (const mode of modes) {
      MODE = mode;
      clearModeShots(mode, "10e-past-");
      for (const [w, h, tag] of [[1440, 900, "1440"], [760, 900, "760"], [601, 600, "601"], [834, 1194, "834"], [390, 844, "390"]]) {
        await setViewport(app, w, h);
        const vp = vpOf(w, h);
        const view = async (name, ready, shot, want) => {
          if (!(await app.until(ready, 15_000).then(() => true, () => false))) return void missingView(findings, `${name} [${vp} ${MODE}]`, `never drew: ${await app.run("location.hash")}`, shotsDir && `10e-past-${tag}-${shot}`);
          await sleep(500);
          n++;
          await auditView(app, name, vp, findings, shotsDir && `10e-past-${tag}-${shot}`, want);
        };
        const HERE = { hash: /^#\/onboarding\/memory$/, el: ".ofl-mem" };
        await app.run("localStorage.removeItem('pill.onboarding')");
        await withSessions(app, { query: mode === "paper" ? "?mode=paper" : "?mode=ink", hash: "#/onboarding/memory" });
        await view(NAME, "document.querySelectorAll('.ofl-mem .onb-btn').length === 6", "none", HERE);
        await app.run(`(window.__pill.go({ project: null, screen: { kind: "settings-page", area: "memory" } }), true)`);
        await view("Settings > Memory, on your machines", "document.querySelectorAll('.mmy .mmdt li .us-row').length === 6", "settings", { hash: /^#\/settings\/memory$/, el: ".mmy .mmdt" });
        await app.run(`(window.__mem.refuse = ["~"], location.hash = "#/onboarding/memory", true)`);
        await app.until("document.querySelectorAll('.ofl-mem .onb-btn').length === 6", 15_000).catch(() => {});
        await sleep(700);
        await app.run(`(document.querySelector('.ofl-acts .onb-btn.pri').click(), true)`);
        await app.until("window.__mem.sent.length === 7", 10_000).catch(() => {});
        await app.run(`window.__mem.set({ "~/.claude/projects": "failed", "~/.codex/sessions": "ready", "~/.codex/archived_sessions": "ready", "~/.claude-work/projects": "offline" })`);
        await view(`${NAME}, under way`, "document.querySelectorAll('.ofl-mem .onb-fault').length === 3 && document.querySelectorAll('.ofl-mem .ok').length === 2", "states", HERE);
        // As it was, for the next width.
        await app.run(`(async () => { const p = window.__pill.the(); for (const [, a] of window.__mem.sent) await p.send("source.remove", { node: a.node, path: a.path }).answer.catch(() => {}); return true; })()`);
      }
    }
  } catch (e) {
    findings.push({ view: NAME, rule: "missing-view", detail: `the walk stopped: ${String(e?.message ?? e).split("\n", 1)[0].slice(0, 300)}` });
  } finally {
    await app.close();
  }
  return n;
}

/**
 * The Terminal (`#/terminal`), on a demo of its own whose hub offers it (`feat:terminal`), a real `pill-node` beside the
 * stand-ins with a real shell to draw, a thread's cloud sandbox it can open one in and one whose link is away: their
 * provider's page in Settings, none open, a shell and its output, Find, Split, one that ended, a finger's sheet
 * of terminals, and what leads to it (Home's menu, a phone's More), at a desktop's 1440 (a
 * mouse), an iPad's 834 and a phone's 390 (a finger), in every mode.
 */
async function terminalWalk(findings) {
  const why = noLiveNode();
  if (why) return missingView(findings, "Terminal", `not walked: ${why}`, null);
  const J = JSON.stringify;
  const ground = await withSandboxHub(() => openApp({ hover: true }));
  const app = guarded(ground.app, 10_000);
  TOUCHED = false;
  let n = 0;
  let node = null;
  let box = null;
  try {
    await stillCapsules(app);
    node = await liveNode(app);
    // Titles as long as a real thread's, in a project: what a table's cell, a pill and a menu's row must hold.
    const title = "Write release notes for the December update with every change grouped by area";
    const project = app.world.projects?.[0] ?? null;
    box = await liveSandbox(ground, { title, project });
    // Its job ceilings set: unset, the page's Max vCPU and Max RAM say "Default", which is no part of this walk.
    hubCmd(app.hub, "sandbox_provider.update", { provider: box.provider, max_vcpu: 4, max_ram_gb: 8 });
    keptAway(app.hub, { provider: box.provider, title: "Fix the flaky sandbox wake test", project });
    hubCmd(app.hub, "node.remote_commands_configure", { node: node.id, enabled: true });
    const go = (screen) => app.run(`(window.__pill.go({ project: null, screen: ${J(screen)} }), true)`);
    const press = (scope, words) => app.run(`(() => { const b = [...document.querySelectorAll(${J(scope)})].find((b) => b.getClientRects().length && (b.textContent.trim() === ${J(words)} || b.getAttribute('aria-label') === ${J(words)})); b?.click(); return !!b; })()`);
    const key = async (k, code, vk, modifiers = 0, text = "") => {
      const e = { key: k, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, modifiers };
      await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...e });
      if (text) await app.send("Input.dispatchKeyEvent", { type: "char", ...e, text, unmodifiedText: text });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...e });
    };
    const focus = () => app.run(`(() => { const t = document.querySelector('.tm-view[data-active] .xterm-helper-textarea') ?? document.querySelector('.tm-view .xterm-helper-textarea'); t?.focus(); return !!t; })()`);
    const line = async (words) => {
      await focus();
      await app.send("Input.insertText", { text: words });
      await key("Enter", "Enter", 13, 0, "\r");
    };
    const shows = (words) => `Object.values(globalThis.__pillTerminals ?? {}).some((t) => (t.text() ?? '').includes(${J(words)}))`;
    const view = async (name, vp, ready, shot, want) => {
      if (!(await app.until(ready, 20_000).then(() => true, () => false))) return missingView(findings, `${name} [${vp} ${MODE}]`, `never drew: ${await app.run("location.hash + ' ' + (document.querySelector('.tm-host')?.innerText ?? '').slice(0, 160)")}`, shot);
      await sleep(300);
      n++;
      await auditView(app, name, vp, findings, shot, want);
    };
    const SHELL = /^#\/terminal\/[^/?]+\/[^/?]+/;
    for (const mode of modes) {
      MODE = mode;
      clearModeShots(mode, "10c-term-");
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000).catch(() => {});
      for (const [w, h, tag] of [[1440, 900, "1440"], [834, 1194, "834"], [390, 844, "390"]]) {
        await setViewport(app, w, h);
        const vp = vpOf(w, h);
        const phone = w <= PHONE_MAX;
        const shot = (s) => shotsDir && `10c-term-${tag}-${s}`;
        // The way in.
        await go({ kind: "none" });
        if (phone) {
          await app.until("!!document.querySelector('.u-dock-b[data-tab=more]')", 10_000).catch(() => {});
          await press(".u-dock-b[data-tab=more]", "More");
          await view("Terminal > More", vp, `/Terminal/.test(document.querySelector('.u-more')?.innerText ?? '')`, shot("more"), { hash: /^#\/?$/, el: ".u-more", text: /Terminal/ });
          await key("Escape", "Escape", 27);
          await app.until("!document.querySelector('.u-more')", 5_000).catch(() => {});
        } else {
          await app.until("!!document.querySelector('.col > .pj [data-slot=menu-trigger]')", 10_000).catch(() => {});
          await press(".col > .pj [data-slot=menu-trigger]", "Home menu");
          const menu = ".pj [data-slot=menu-content]:popover-open";
          await view("Terminal > Home menu", vp, `/Terminal/.test(document.querySelector('${menu}')?.innerText ?? '')`, shot("home-menu"), { hash: /^#\/?$/, el: menu, text: /Terminal/ });
          await key("Escape", "Escape", 27);
          await app.until(`!document.querySelector('${menu}')`, 5_000).catch(() => {});
        }
        // Its provider's page in Settings, both listed; then its own, whose Terminal row leads to one.
        await app.run(`(location.hash = ${J(`#/settings/places/sandboxes/${box.provider}`)}, true)`);
        const LIST = phone ? ".us-page .sbxl .us-rows" : ".us-page table.sbxa";
        await view("Terminal > a sandbox provider", vp, `/Fix the flaky/.test(document.querySelector('${LIST}')?.innerText ?? '') && (document.querySelector('${LIST}').scrollIntoView({ block: 'center' }), true)`, shot("sandboxes"), { hash: /^#\/settings\/places\/sandboxes\/sbx_/, el: LIST, text: /Fix the flaky/ });
        await app.run(`(location.hash = ${J(`#/settings/places/sandboxes/${box.provider}/${box.sandbox}`)}, true)`);
        await view("Terminal > a sandbox", vp, "/Terminal\\s+Ready/.test(document.querySelector('.us-page')?.innerText ?? '')", shot("sandbox"), { hash: /^#\/settings\/places\/sandboxes\/sbx_[^/]+\/./, el: ".us-page .us-rows", text: /Terminal\s*Ready/ });
        // None open: whatever an earlier width left is closed first, and the page loaded again, as one that ended on it
        // stays there to read until it is closed on it.
        await app.run(`(async () => { const p = __pill.the(); const g = await p.terminalList(); for (const s of g.sessions) await p.terminalClose({ node: s.node, terminalId: s.id }).catch(() => null); return true; })()`);
        await app.send("Page.reload", {});
        await sleep(500);
        await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col, .us-page, .u-dock')`, 30_000).catch(() => {});
        await go({ kind: "terminal" });
        await view("Terminal", vp, `!!document.querySelector('.tm-host .u-empty .tm-start[data-kind=sandbox]')`, shot("none"), { hash: /^#\/terminal$/, el: ".tm-host .u-empty" });
        await go({ kind: "terminal", node: node.id });
        await app.until(`${SHELL}.test(location.hash) && Object.keys(globalThis.__pillTerminals ?? {}).length > 0`, 20_000).catch(() => {});
        await line("printf '\\033[31mred\\033[0m \\033[32mgreen\\033[0m \\033[34mblue\\033[0m \\033[90mgrey\\033[0m\\n'; echo LINT_$((40+2))");
        await view("Terminal > a shell", vp, shows("LINT_42"), shot("shell"), { hash: SHELL, el: ".tm-view" });
        // A finger's sheet of terminals, a tablet's and a phone's.
        if (w < 1024) {
          await app.run("(document.querySelector('.tm-sess')?.click(), true)");
          await view("Terminal > the terminals", vp, "!!document.querySelector('.tm-sheet .tm-sheet-b')", shot("sheet"), { hash: SHELL, el: ".tm-sheet" });
          await key("Escape", "Escape", 27);
          await app.until("!document.querySelector('.tm-sheet')", 5_000).catch(() => {});
        }
        if (phone) {
          // Its Find: two rows at the foot, opened from the bar's own button.
          await press(".tm-tool", "Find");
          await app.until("document.activeElement?.classList.contains('tm-find-i')", 5_000).catch(() => {});
          await app.send("Input.insertText", { text: "green" });
          await view("Terminal > Find", vp, "/\\d/.test(document.querySelector('.tm-find-n')?.textContent ?? '')", shot("find"), { hash: SHELL, el: ".tm-find" });
          await press(".tm-find-b", "Close find");
        } else {
          await focus();
          await key("F", "KeyF", 70, 2 | 8);
          await app.until("document.activeElement?.classList.contains('tm-find-i')", 5_000).catch(() => {});
          await app.send("Input.insertText", { text: "green" });
          await view("Terminal > Find", vp, "/\\d/.test(document.querySelector('.tm-find-n')?.textContent ?? '')", shot("find"), { hash: SHELL, el: ".tm-find" });
          await key("Escape", "Escape", 27);
        }
        if (w >= 1024) {
          await press(".tm-new", "New terminal");
          const picker = "[data-slot=menu-content]:popover-open";
          await view("Terminal > New terminal", vp, `/Cloud sandbox/.test(document.querySelector('${picker}')?.innerText ?? '')`, shot("picker"), { hash: SHELL, el: picker, text: /Cloud sandbox/ });
          await key("Escape", "Escape", 27);
          await app.until(`!document.querySelector('${picker}')`, 5_000).catch(() => {});
          await press(".tm-tool", "Split");
          await view("Terminal > Split", vp, "document.querySelectorAll('.tm-panes[data-split] .tm-pane:not([hidden]) .tm-view').length === 2", shot("split"), { hash: SHELL, el: ".tm-panes[data-split]" });
          await press(".tm-tool", "Split");
          await app.until("document.querySelectorAll('.tm-pane:not([hidden]) .tm-view').length === 1", 5_000).catch(() => {});
        }
        await line("exit");
        await view("Terminal > ended", vp, "!!document.querySelector('.tm-view[data-active] .tm-exit')", shot("ended"), { hash: SHELL, el: ".tm-exit", text: /Exited 0/ });
      }
    }
  } catch (e) {
    // All of it on stderr (a node that did not start says its output and its log); the finding keeps its first line.
    const why = String(e?.message ?? e);
    console.error(`layout-lint: the Terminal's walk stopped: ${why}`);
    findings.push({ view: "Terminal", rule: "missing-view", detail: `the walk stopped: ${why.split("\n", 1)[0].slice(0, 1000)}` });
  } finally {
    await box?.stop().catch(() => {});
    await node?.stop().catch(() => {});
    await app.close();
    rmSync(ground.dir, { recursive: true, force: true });
  }
  return n;
}

async function main() {
  // --wave-b-only: the Integrations (Wave B) walk alone (waveBWalk), for a quick look at that area.
  if (args.includes("--wave-b-only")) {
    const findings = [];
    return report(findings, await waveBWalk(findings), { partial: true });
  }
  // The demo's hub is told to offer Inbox History, a project's folders by machine, folder access, Routines' new parts,
  // the redesigned Roles, Appearance, Views' badges and icons, Views as references, when devices were last active and low-bandwidth mode by name (`features.ts`), at whatever stage each is, beside any hub settings given. A hub linted
  // by its address offers it or not, and is walked as it is.
  if (!externalUrl) process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "inbox_history,sent_folder_machines,folder_access_policy,routines_ux_v2,roles_ux_v2,appearance_customization,sidebar_view_badges,device_last_active,view_references,low_bandwidth_mode", ...JSON.parse(process.env.PILL_DEMO_HUB_ENV || "{}") });
  // --mobile-ota-only: the iOS / Android app's own update alone (mobileOtaWalk).
  if (args.includes("--mobile-ota-only")) {
    const findings = [];
    return report(findings, await mobileOtaWalk(findings), { partial: true });
  }
  // --permissions-only: the setup guide's Permissions step alone (permissionsWalk).
  if (args.includes("--permissions-only")) {
    const findings = [];
    return report(findings, await permissionsWalk(findings), { partial: true });
  }
  // --setup-guide-only: the rebuilt setup guide's own screens alone (setupGuideWalk).
  if (args.includes("--setup-guide-only")) {
    const findings = [];
    return report(findings, await setupGuideWalk(findings), { partial: true });
  }
  // --low-bandwidth-only: low-bandwidth mode alone (lowBandwidthWalk).
  if (args.includes("--low-bandwidth-only")) {
    const findings = [];
    return report(findings, await lowBandwidthWalk(findings), { partial: true });
  }
  // --overview-only: a project's Overview and its sidebar's Settled folds alone (overviewWalk).
  if (args.includes("--overview-only")) {
    const findings = [];
    return report(findings, await overviewWalk(findings), { partial: true });
  }
  // --past-sessions-only: the setup guide's Memory step, and its rows in Settings, alone (pastSessionsWalk).
  if (args.includes("--past-sessions-only")) {
    const findings = [];
    return report(findings, await pastSessionsWalk(findings), { partial: true });
  }
  // --terminal-only: the Terminal's walk alone (terminalWalk).
  if (args.includes("--terminal-only")) {
    const findings = [];
    return report(findings, await terminalWalk(findings), { partial: true });
  }
  // Its hub is told to leave out the rebuilt setup guide and Capacity: the guide walked here (onboardingViews) and Cloud
  // sandboxes' Jobs section (placesSandboxJobs) are the ones from before them (setupGuideWalk walks the rebuilt guide, on a demo of its own; sandbox-capacity-live.test.mjs holds what Capacity does; nothing walks its layout here yet).
  const told = JSON.parse(process.env.PILL_DEMO_HUB_ENV || "{}");
  const walked = { ...told, PILL_HUB_FEATURES: [told.PILL_HUB_FEATURES, "-onboarding_flow,-sandbox_capacity_limits"].filter(Boolean).join(",") };
  const app = externalUrl ? guarded(await connectExternal(externalUrl), 15_000) : guarded(await withHubEnv(walked, () => openApp({ hover: true })), 10_000);
  await stillCapsules(app);
  const findings = [];
  let checked = 0;
  // Its welcome says so: waited for, as a page just opened has had none.
  if (externalUrl) await app.until(`!!window.__pill?.the?.().status?.features`, 15_000).catch(() => {});
  const history = !externalUrl || (await app.run(`window.__pill?.the?.().status?.features?.includes("feat:inbox_history") === true`));
  if (!history) console.log("layout-lint: Inbox history not walked: this hub does not offer it");
  const base = await app.run(`location.origin + location.pathname`);

  // The floors prove themselves first: a probe with one of each fault, put on the page and measured. A rule that
  // stops catching its fault would otherwise report 0 issues for ever.
  await app.run(`(() => {
    // A lockup as the app draws one: two drawings in a .wmk, each painting with its own gradient; only 'shown' displays.
    const lockupProbe = (cls, shown, width, idInk, idPaper) => {
      const svg = (id, on) => '<svg viewBox="0 0 120 40" style="display:' + (on ? 'block' : 'none') + ';width:' + width + 'px;height:auto">'
        + '<defs><linearGradient id="' + id + '"><stop offset="0" stop-color="#121311"/><stop offset="1" stop-color="#2A2B27"/></linearGradient></defs>'
        + '<rect width="120" height="40" fill="url(#' + id + ')"/></svg>';
      return '<span class="wmk ' + cls + '" style="display:block;padding:8px">' + svg(idInk, shown === 'ink') + svg(idPaper, shown === 'paper') + '</span>';
    };
    // An icon as the app draws one (svg.ic, currentColor), in a box that names it, under a wrapper styled 'wrap'.
    const icon = (name, color, wrap) => '<span style="display:block;' + wrap + '"><span role="img" aria-label="' + name + '" style="display:block;width:16px;height:16px">'
      + '<svg class="ic" width="16" height="16" viewBox="0 0 16 16" style="display:block;color:' + color + '"><path d="M2 2h12v12H2z" fill="none" stroke="currentColor" stroke-width="2"/></svg></span></span>';
    const p = document.createElement('div');
    p.id = 'lint-probe';
    p.style.cssText = 'position:fixed;left:8px;top:8px;z-index:2147483647;width:160px;padding:8px;background:#121311;display:grid;gap:4px';
    p.innerHTML = '<i style="display:block;width:8px;height:8px;border-radius:50%;background:#F4F4F1"></i>'
      + '<span style="color:#FF4019;font:500 13px/20px sans-serif">orange words</span>'
      + '<span style="color:#2A2B27;font:500 13px/20px sans-serif">faint words</span>'
      // Icons: one faint (said), one bright but faded by its parent (said: the fade is drawn), and a control nothing
      // draws, an icon and words under an ancestor at opacity 0 as a hover-revealed row control rests (never said).
      + icon('lint faint icon', '#2A2B27', '')
      + icon('lint dim icon', '#F4F4F1', 'opacity:.25')
      + icon('lint hidden icon', '#121311', 'opacity:0')
      + '<span style="display:block;opacity:0"><b style="color:#121311;font:500 13px/20px sans-serif">lint hidden words</b></span>'
      + '<button type="button" style="width:20px;height:20px;padding:0;border:0;background:#F4F4F1;color:#121311">b</button>'
      + '<div style="overflow-x:auto;width:60px;height:8px"><div style="width:240px;height:4px;background:#F4F4F1"></div></div>'
      + '<style>#lint-probe .lint-pdot::after{content:"";display:inline-block;width:6px;height:6px;margin-left:8px;border-radius:50%;background:#F4F4F1;vertical-align:middle}</style>'
      + '<span class="lint-pdot" style="color:#F4F4F1;font:500 13px/20px sans-serif">pseudo dot</span>'
      + '<svg width="8" height="8" viewBox="0 0 8 8"><circle cx="4" cy="4" r="4" fill="#F4F4F1"/></svg>'
      + '<span class="lint-pshadow" style="display:block;width:40px;height:6px;background:#121311;box-shadow:0 2px 6px #FF4019"></span>'
      + '<style>#lint-probe .lint-pbefore::before{content:"";display:inline-block;width:14px;height:4px;margin-right:6px;background:#FF4019;vertical-align:middle}</style>'
      + '<span class="lint-pbefore" style="color:#F4F4F1;font:500 13px/20px sans-serif">pseudo bar</span>'
      // Lockups: one drawn 76px wide whose two drawings share a gradient id (so the shown one may paint with the
      // hidden one's), one on a light ground showing the Ink drawing, and one showing its drawing with the buddy (its ::before)
      // beside it. The probe sits outside the app's styles, so which drawing shows is set on each.
      + lockupProbe('lint-pwmk', 'ink', 76, 'lint-pg', 'lint-pg')
      + lockupProbe('lint-pwmk-paper', 'ink', 120, 'lint-pgi', 'lint-pgp')
      + '<style>#lint-probe .lint-pdual::before{content:"";display:block;width:32px;height:16px}</style>'
      + lockupProbe('lint-pdual', 'ink', 120, 'lint-pdi', 'lint-pdp');
    // The ground's tone is the root's to say: light while the probe is measured, the page's own again once it goes.
    const root = document.documentElement;
    p.dataset.was = root.dataset.ground ?? '';
    root.dataset.ground = 'paper';
    document.body.appendChild(p);
  })()`);
  const caught = (await app.run(FLOORS_EXPR(true))).issues;
  const probed = new Set(caught.map((i) => i.rule));
  // The dot rule proves each way a dot is drawn: an element, a ::after on words, an SVG circle.
  if (caught.some((i) => i.rule === "status-dot" && /lint-pdot.*::after/.test(i.detail))) probed.add("status-dot ::after");
  if (caught.some((i) => i.rule === "status-dot" && /^svg circle/.test(i.detail))) probed.add("status-dot svg");
  // The orange rule proves it reads a shadow's colour and a ::before's, not only a box's own fill and words.
  if (caught.some((i) => i.rule === "orange" && /lint-pshadow.*box-shadow/.test(i.detail))) probed.add("orange box-shadow");
  if (caught.some((i) => i.rule === "orange" && /lint-pbefore.*::before has an orange background/.test(i.detail))) probed.add("orange ::before");
  // The lockup rule proves its width floor, its id check, its drawing-for-the-ground check and its one-mark check (never
  // the buddy and a drawing at once), each on its own probe.
  if (caught.some((i) => i.rule === "lockup" && /lint-pwmk\b.* is 76px wide/.test(i.detail))) probed.add("lockup width");
  if (caught.some((i) => i.rule === "lockup" && /lint-pwmk\b.*: id lint-pg is in the document 2 times/.test(i.detail))) probed.add("lockup id");
  if (caught.some((i) => i.rule === "lockup" && /lint-pwmk-paper.* shows the Ink drawing in paper/.test(i.detail))) probed.add("lockup drawing");
  if (caught.some((i) => i.rule === "lockup" && /lint-pdual.* shows the buddy and a lockup drawing/.test(i.detail))) probed.add("lockup one mark");
  // The icon rule proves itself as the words' does: a faint icon, and a bright one its parent fades.
  if (caught.some((i) => i.rule === "contrast" && /^span \("lint faint icon"\) icon is /.test(i.detail))) probed.add("contrast icon");
  if (caught.some((i) => i.rule === "contrast" && /^span \("lint dim icon"\) icon is /.test(i.detail))) probed.add("contrast icon faded");
  await app.run(`(() => {
    const p = document.getElementById('lint-probe');
    if (!p) return;
    if (p.dataset.was) document.documentElement.dataset.ground = p.dataset.was;
    else delete document.documentElement.dataset.ground;
    p.remove();
  })()`);
  // And measures nothing that is not drawn: an icon or words under an ancestor at opacity 0 (a hover-revealed control).
  const ghosts = caught.filter((i) => i.rule === "contrast" && /^(span|b) \("lint hidden (icon|words)"\)/.test(i.detail));
  if (ghosts.length) {
    console.error(`layout-lint: SELF-TEST FAILED: a control drawn at opacity 0 was measured (${JSON.stringify(ghosts)})`);
    await app.close();
    process.exit(4);
  }
  const deaf = ["status-dot", "status-dot ::after", "status-dot svg", "orange", "orange box-shadow", "orange ::before", "contrast", "contrast icon", "contrast icon faded", "touch-target", "inner-overflow", "lockup", "lockup width", "lockup id", "lockup drawing", "lockup one mark"].filter((r) => !probed.has(r));
  if (deaf.length) {
    console.error(`layout-lint: SELF-TEST FAILED: the probe's faults went unseen by ${deaf.join(", ")}`);
    await app.close();
    process.exit(4);
  }
  console.log("layout-lint: self-test caught every probe fault (status-dot incl. ::after and svg, orange incl. box-shadow and ::before, contrast incl. a faint and a faded icon (and not one drawn at opacity 0), touch-target, inner-overflow, lockup incl. width, id, drawing and one mark)");

  // A tap area cut by a clip's edge, walked across the scroll as a view is: a 20px button whose ::before makes it 44px
  // tall, in a strip 30px tall (cut at every step: said), and the same at a scroller's end for one step only (whole
  // at the next: not said).
  await app.run(`(() => {
    const p = document.createElement('div');
    p.id = 'lint-probe-taps';
    p.style.cssText = 'position:fixed;left:200px;top:8px;z-index:2147483647;width:140px;padding:8px;background:#121311;display:grid;gap:12px';
    const b = (name) => '<button type="button" class="lint-ptap" aria-label="' + name + '" style="position:relative;display:block;width:48px;height:20px;padding:0;border:0;background:#F4F4F1;color:#121311"></button>';
    p.innerHTML = '<style>#lint-probe-taps .lint-ptap::before{content:"";position:absolute;inset:-12px 0}</style>'
      + '<div style="overflow-x:auto;height:30px;width:120px;padding-top:5px;box-sizing:border-box">' + b('strip tap') + '</div>'
      + '<div style="overflow-y:auto;height:120px;width:120px"><div style="height:160px;padding-top:94px;box-sizing:border-box">' + b('edge tap') + '</div></div>';
    document.body.appendChild(p);
  })()`);
  const tapsSaid = (await acrossScroll(app, true)).filter((i) => i.rule === "touch-target" && /strip tap|edge tap/.test(i.detail));
  await app.run(`document.getElementById('lint-probe-taps')?.remove()`);
  const strip = tapsSaid.some((i) => /strip tap/.test(i.detail));
  const edge = tapsSaid.some((i) => /edge tap/.test(i.detail));
  if (!strip || edge) {
    console.error(`layout-lint: SELF-TEST FAILED: ${!strip ? "a tap area cut at every step went unseen" : ""}${!strip && edge ? "; " : ""}${edge ? "a tap area cut at one step only was said" : ""} (${JSON.stringify(tapsSaid)})`);
    await app.close();
    process.exit(4);
  }
  console.log("layout-lint: self-test said the tap area cut at every step (strip) and not the one cut at a single step (scroller's end)");

  // What a screen reader reads and nothing draws is not a finger's target: a 1px button in a 1px box clipped away whole
  // (clip-path: inset(50%), as a row's actions rest under a finger, settle-touch.css) is never measured, by one measure
  // or across the scroll, while a drawn 30px button beside it is said.
  await app.run(`(() => {
    const p = document.createElement('div');
    p.id = 'lint-probe-sr';
    p.style.cssText = 'position:fixed;left:360px;top:8px;z-index:2147483647;width:120px;padding:8px;background:#121311;display:grid;gap:12px';
    p.innerHTML = '<div style="position:relative;width:60px;height:20px"><span style="display:flex;position:absolute;width:1px;height:1px;overflow:hidden;padding:0;clip-path:inset(50%);white-space:nowrap">'
      + '<button type="button" aria-label="lint sr tap" style="width:1px;min-width:0;height:1px;padding:0;margin:0;overflow:hidden;border:0;background:#F4F4F1"></button></span></div>'
      + '<button type="button" aria-label="lint shown tap" style="display:block;width:30px;height:30px;padding:0;border:0;background:#F4F4F1;color:#121311"></button>';
    document.body.appendChild(p);
  })()`);
  const srOnce = await app.run(FLOORS_EXPR(true));
  const srWalk = await acrossScroll(app, true);
  await app.run(`document.getElementById('lint-probe-sr')?.remove()`);
  const srSaid = [...srOnce.issues.map((i) => i.detail), ...srOnce.taps.cut.map((c) => c.detail), ...srWalk.map((i) => i.detail)].filter((d) => /lint sr tap/.test(d));
  const shownOnce = srOnce.issues.some((i) => i.rule === "touch-target" && /lint shown tap/.test(i.detail));
  const shownWalk = srWalk.some((i) => i.rule === "touch-target" && /lint shown tap/.test(i.detail));
  if (srSaid.length || !shownOnce || !shownWalk) {
    console.error(`layout-lint: SELF-TEST FAILED: ${srSaid.length ? `a button in a box clipped away for a screen reader was measured (${JSON.stringify(srSaid)})` : `a drawn 30px button went unseen (${shownOnce ? "across the scroll" : "by one measure"})`}`);
    await app.close();
    process.exit(4);
  }
  console.log("layout-lint: self-test measured nothing in a box clipped away for a screen reader (clip-path: inset(50%)) and said the drawn 30px button beside it");

  // Every pointer POINTER_POLICY names took at its width, with --url too (its Chrome is the lint's own, started with the
  // same settings): in the policy's order, so a finger is let go by the mouse after it at the next width and a paired
  // width turns one into the other in place. Wide again after, a mouse.
  const took = [];
  try {
    await setViewport(app, 1440, 900);
    for (const { widths, pointers } of POINTER_POLICY)
      for (const w of widths) for (const p of pointers) took.push(`${w} ${p}: ${await setViewport(app, w, 900, p)}`);
    took.push(`1440 mouse again: ${await setViewport(app, 1440, 900)}`);
    // And refuses what the policy does not say: a width it does not list, a paired width with no pointer named, and a
    // pointer the width's entry does not name. Each refusal leaves the page as it was (a 1440 mouse).
    for (const [w, p, why] of [[500, undefined, "is not in POINTER_POLICY"], [640, undefined, "name the pass's pointer"], [834, "mouse", "is not measured with a mouse"]]) {
      const refused = await setViewport(app, w, 900, p).then(() => null, (e) => e.message);
      if (!refused || !refused.includes(why)) throw new Error(`setViewport(${w}, ${p ?? "no pointer"}) ${refused ? `refused for another reason: ${refused}` : "was not refused"}`);
      took.push(`${w} ${p ?? "no pointer"}: refused`);
    }
    if (POINTER !== "mouse") throw new Error(`a refused setViewport changed the pointer to ${POINTER}`);
  } catch (err) {
    console.error(`layout-lint: SELF-TEST FAILED: ${err.message}`);
    await app.close();
    process.exit(4);
  }
  console.log(`layout-lint: pointer policy took: ${took.join("; ")}`);

  // The UUX rules prove themselves (UUX_PROBE): each catches its fault and leaves its exempt controls alone, at a
  // phone's width (the Dock rule holds there only), by one measure of each expression.
  try {
    await setViewport(app, 390, 844);
    await app.run(UUX_PROBE);
    await sleep(150);
    const found = [...(await app.run(UUX_EXPR)), ...(await app.run(GLOSSARY_FLOOR))];
    await app.run(UUX_PROBE_CLEAR);
    const v = uuxProbeVerdict(found);
    if (v.missing.length || v.wrong.length) throw new Error(`${v.missing.length ? `the UUX probe's faults went unseen: ${v.missing.join(", ")}` : ""}${v.missing.length && v.wrong.length ? "; " : ""}${v.wrong.length ? `the UUX probe's exempt controls were said: ${JSON.stringify(v.wrong)}` : ""}`);
  } catch (err) {
    console.error(`layout-lint: SELF-TEST FAILED: ${err.message}`);
    await app.close();
    process.exit(4);
  }
  console.log(`layout-lint: self-test caught every UUX probe fault (${UUX_RULES.join(", ")}) and none of its exempt controls (button.sec, span.pls, .main.dk, .wmk .dk, Node.js, node:fs, pill-node, .node, a closed <details>, an <option>, [data-full-bleed], an ask's answer bar docked on its pane's foot, a strip that fits, a thread row, an outcome row, Jump to latest shown)`);

  try {
   for (const mode of modes) {
    MODE = mode;
    clearModeShots(mode);
    await setViewport(app, 1440, 900);
    await app.send("Page.navigate", { url: `${base}${mode === "paper" ? "?mode=paper" : ""}#/` });
    await sleep(300);
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${JSON.stringify(mode)}`, 30_000);
    await sleep(400);
    // 1. Desktop (1440x900)

    // Home
    checked++;
    await auditView(app, "Home", "1440x900", findings, "01-home", AT.home);
    // Home with an update offered (the banner a newer app puts up).
    await app.run(`window.__pill.showUpdate?.("lint")`);
    await sleep(300);
    checked++;
    await auditView(app, "Home + update", "1440x900", findings, "01u-home-update", { hash: AT.home.hash, el: UPDATE_BANNER });
    await app.run(`window.__pill.showUpdate?.(null)`);
    checked += await updateOfflineViews(app, "1440x900", findings, "01uo-update-offline");

    // Needs you: the Inbox from its row in the sidebar; then a text ask and a multi-part one, each opened from its row
    // as the member opens it (`#/inbox/<ask>`), and back to the Inbox between them.
    await app.run(`[...document.querySelectorAll('.col button, nav button')].find((b) => /^Inbox/i.test((b.textContent || '').trim()))?.click()`);
    await sleep(250);
    checked++;
    await auditView(app, "Needs you", "1440x900", findings, "02-needs-you", AT.inbox);
    let unfolded = false;
    for (const [name, title, shot] of [
      ["Needs you > Text ask", "Is a nightly rebuild enough?", "02b-needs-text-ask"],
      ["Needs you > Multi ask", "Tighten how changes are reviewed", "02c-needs-multi-ask"],
    ]) {
      const view = `${name} [1440x900 ${MODE}]`;
      if (!(await landed(app, AT.inbox, `Needs you, before ${name} [1440x900 ${MODE}]`, findings))) {
        dropShots(shot);
        continue;
      }
      const opened = await openAskRow(app, title);
      unfolded ||= opened.unfolded;
      checked++;
      if (!opened.id) missingView(findings, view, `no row in the Inbox opens "${title}", its groups unfolded: ${JSON.stringify(opened.titles)}`, shot);
      else await auditView(app, name, "1440x900", findings, shot, AT.ask(opened.id));
      await backToInbox(app);
    }
    // The Inbox's groups as the lint found them, for every later Inbox (the folds are the page's, not the hub's): a
    // group it unfolded to reach an ask is folded again by loading the app afresh.
    if (unfolded) {
      await app.send("Page.navigate", { url: `${base}${mode === "paper" ? "?mode=paper" : ""}#/inbox` });
      await sleep(300);
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${JSON.stringify(mode)}`, 30_000);
      await sleep(400);
    }

    // Inbox History, by its address: a page of its own under the Inbox.
    if (history) {
      await app.run(`window.__pill.go({ project: null, screen: { kind: "needs", history: true } })`);
      await sleep(250);
      checked++;
      await auditView(app, "Inbox history", "1440x900", findings, "02d-inbox-history", AT.history);
    }

    // Queue: its own address, as the tablet's and the phone's walks open it (no top-level Queue button since the U1 nav).
    await app.run(`window.__pill.go({ project: null, screen: { kind: "queue" } })`);
    await sleep(250);
    checked++;
    await auditView(app, "Queue", "1440x900", findings, "03-queue", AT.queue);

    // Search (and close with Escape afterwards)
    await app.run(`[...document.querySelectorAll('.col button, .tbar button, button')].find((b) => /^Search\\b/i.test((b.textContent || '').trim()) || /Search/i.test(b.getAttribute('aria-label') || ''))?.click()`);
    await sleep(200);
    checked++;
    await auditView(app, "Search", "1440x900", findings, "03b-search", { hash: AT.queue.hash, el: ".srw :is(.pal, .srp)" });
    await app.run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));`);
    await sleep(150);

    // First Project (Cobalt on left rail)
    await app.run(`document.querySelector('.rail button[title="Cobalt"]')?.click()`);
    await sleep(250);
    checked++;
    await auditView(app, "Project (Cobalt)", "1440x900", findings, "04-project-cobalt", { hash: inProject(null, "/?$"), el: "#pj-t", text: /Cobalt/ });

    // Cobalt -> Routines
    await app.run(`[...document.querySelectorAll('.col button')].find((b) => /Routines/i.test(b.textContent || ''))?.click()`);
    await sleep(200);
    checked++;
    await auditView(app, "Cobalt > Routines", "1440x900", findings, "04c-cobalt-routines", { hash: inProject(null, "/runs$"), el: ".main.rt-host" });
    {
      const here = await app.run(`(() => { const m = location.hash.match(/#\\/p\\/([^/]+)/); return m ? decodeURIComponent(m[1]) : null; })()`);
      if (here) checked += await routineViews(app, here, "1440x900", findings, "04r-cobalt-routine");
      else findings.push({ view: "Cobalt > Routines [1440x900]", rule: "missing-view", detail: "the Routines row did not open a project's routines" });
    }

    // Cobalt -> Wiki (from its row in the column), a page, its history, the editor and Hive Review
    await app.run(`[...document.querySelectorAll('.col button')].find((b) => /^Wiki/.test((b.textContent || '').trim()))?.click()`);
    await sleep(200);
    const wikiProject = await app.run(`(() => { const m = location.hash.match(/#\\/p\\/([^/]+)\\/wiki/); return m ? decodeURIComponent(m[1]) : null; })()`);
    if (!wikiProject) findings.push({ view: "Cobalt > Wiki [1440x900]", rule: "missing-view", detail: "the Wiki row did not open the wiki" });
    else {
      checked += await wikiViews(app, wikiProject, "1440x900", findings, "04w-cobalt-wiki");
      checked += await wikiFoldedView(app, wikiProject, "1440x900", findings, "04w-cobalt-wiki-folded");
    }

    // Cobalt -> Outcome detail: from the sidebar, or from the Overview its name there opens, where that lists the outcomes.
    if (await app.run(HAS_OVERVIEW2)) {
      await app.run(`(document.querySelector('.pjn > a')?.click(), true)`);
      await app.until(`document.querySelectorAll('.led-go').length > 0`, 10_000).catch(() => {});
      await app.run(`[...document.querySelectorAll('.led-go')].find((a) => /Companion app v1/i.test(a.textContent || ''))?.click()`);
    } else await app.run(`[...document.querySelectorAll('.col button')].find((b) => /Companion app v1/i.test(b.textContent || ''))?.click()`);
    await sleep(200);
    checked++;
    await auditView(app, "Cobalt > Outcome detail", "1440x900", findings, "04d-cobalt-outcome-detail", { hash: inProject(null, "/o/[^/]+$"), el: ".main.s10e" });

    // The project the desktop pass opened (read while its address is the project's), for its settings at the narrower widths.
    const cobalt = await app.run(`(() => { const m = location.hash.match(/#\\/p\\/([^/]+)/); return m ? decodeURIComponent(m[1]) : null; })()`);
    // Project Settings: the project's menu (its head in the sidebar) -> Settings, its one page in the Settings place.
    {
      const view = "Project Settings [1440x900]";
      const opened = await app.run(`(() => { const t = document.querySelector('.pj [data-slot=menu-trigger]'); t?.click(); return !!t; })()`);
      const item = `[...document.querySelectorAll('[data-slot=menu-content]:popover-open .mi')].find((m) => m.textContent.trim() === 'Settings')`;
      if (!opened || !(await app.until(`!!${item}`, 5_000).then(() => true, () => false))) findings.push({ view, rule: "missing-view", detail: "the project's menu has no Settings" });
      else {
        await app.run(`${item}.click()`);
        if (!(await app.until(`/^#\\/settings\\/projects\\//.test(location.hash) && !!document.querySelector('.main .pjp .u-bar-t') && document.querySelectorAll('.main .pjp .ppu .ppr').length > 0`, 20_000).then(() => true, () => false)))
          findings.push({ view, rule: "missing-view", detail: `the project's page did not open: ${await app.run(`location.hash`)}` });
        else {
          await sleep(250);
          checked++;
          await auditView(app, "Project Settings", "1440x900", findings, "05-proj", { hash: /^#\/settings\/projects\/./, el: ".main .pjp .ppu .ppr" });
        }
      }
    }
    // The owner's contact wiki (S2), once Cobalt's own views are read (`cobalt` is read off the address above).
    checked += await contactWikiViews(app, "1440x900", findings, "04c-contact-wiki");

    // Settings, a place (UNIFIED_SPEC 7.12): the sidebar foot's own row opens it, its list of areas the sidebar's body.
    // Banked resets on Claude Code's sign-in, so its page is audited with each kind of reset under Usage.
    await app.run(LAYER);
    await app.run(FOUR("Claude Max"));
    await app.run(`(() => { const b = document.querySelector('.sft .wsb'); if (b) b.click(); else window.__pill.openSystem(); return true; })()`);
    await app.until(`location.hash.startsWith('#/settings') && ${AREA_NAMES}.length > 0`, 10_000).catch(() => {});
    await sleep(300);
    // Exactly the twelve areas, in order: no setting of the record's list leaks in as an area of its own.
    const sysTabs = await app.run(AREA_NAMES);
    if (JSON.stringify(sysTabs) !== JSON.stringify(AREAS)) findings.push({ view: "Settings [1440x900]", rule: "fixed-tabs", detail: JSON.stringify(sysTabs) });
    // Every area's name whole at desktop width too (1024, 640 and 390 are checked in systemParts).
    for (const c of await app.run(NAV_CLIPS)) findings.push({ view: `Settings > list [1440x900 ${MODE}]`, rule: "clipped-label", detail: c });
    const openArea = async (name) => {
      const ok = await app.run(`(() => { const b = ${AREA_ROWS}.find((b) => ${AREA_NAME_OF}(b) === ${JSON.stringify(name)}); b?.click(); return !!b; })()`);
      return ok && (await app.until(`${usTitle} === ${JSON.stringify(name)}`, 10_000).then(() => true, () => false));
    };
    for (const [i, tabName] of sysTabs.entries()) {
      if (!(await openArea(tabName))) {
        missingView(findings, `Settings > ${tabName} [1440x900 ${MODE}]`, "the area did not open from its row", `06-sys-${i}-${tabName.toLowerCase().replace(/[^a-z0-9]+/g, "-")}`);
        continue;
      }
      await sleep(200);
      checked++;
      await auditView(app, `Settings > ${tabName}`, "1440x900", findings, `06-sys-${i}-${tabName.toLowerCase().replace(/[^a-z0-9]+/g, "-")}`, AT.settings(tabName, AREA_IDS[tabName] ?? ""));
      if (tabName === "Notifications") checked += await notificationsPages(app, "1440x900", findings, `06-sys-${i}-notify`);

      if (tabName === "Models") {
        const view = "Settings > Models [1440x900]";
        // The system's own work: the default model and naming threads, under Defaults (Memory's model is Memory's).
        const jobs = await app.run(`(() => { const s = [...document.querySelectorAll('.us-page section')].find((s) => s.querySelector('h2')?.textContent.trim() === 'Defaults'); return s ? [...s.querySelectorAll('.u-row-n')].map((n) => n.textContent.trim()) : null; })()`);
        if (!jobs || !jobs.includes("Naming threads")) findings.push({ view, rule: "missing-view", detail: `the system's own work under Defaults: ${JSON.stringify(jobs)}` });
        // Each installed harness with how it gets in, and the API providers on the same page; no routing across accounts.
        const auth = await app.run(`[...document.querySelectorAll('.us-page ul[aria-label=Harnesses] > li[data-harness]:not(.u-set-install) .u-row-e .u-set-v')].map((v) => v.textContent.trim())`);
        if (!auth.length || auth.some((w) => !/^(Signed in|Signed out|Sign in again|Not set up|Off|Via pill-router|API: .+|pill-router(: .+)?|.+: Off)$/.test(w))) findings.push({ view, rule: "missing-view", detail: `harness auth lines: ${JSON.stringify(auth)}` });
        // Each row that opens a page (a harness, an API provider) is one button, its chevron last and on the right
        // edge; the lists hold no version select, no remove button and nothing that unfolds in place. A harness that is
        // signed out ends in its Sign in instead, on the same edge, beside the row's own press.
        const rowsOk = await app.run(`(() => {
          const out = [];
          for (const b of document.querySelectorAll('.us-page :is(ul[aria-label=Harnesses], ul[aria-label=Providers]) > li > button.u-row')) {
            const e = b.querySelector(':scope > .u-row-e'), c = e?.lastElementChild, box = b.getBoundingClientRect(), cb = c?.getBoundingClientRect();
            if (b.parentElement.classList.contains('hx-out')) {
              const s = b.parentElement.querySelector(':scope > .u-btn[aria-label^="Sign in to "]'), li = b.parentElement.getBoundingClientRect(), sb = s?.getBoundingClientRect();
              if (!s || Math.abs(li.right - sb.right) > 1) out.push({ row: b.textContent.trim(), last: 'no Sign in at its end', gap: sb ? Math.round(li.right - sb.right) : null, width: Math.round(li.width) });
              continue;
            }
            if (!c?.classList.contains('u-row-c') || !cb || box.right - cb.right > 16) out.push({ row: b.textContent.trim(), last: c?.getAttribute('class') ?? c?.tagName, gap: cb ? Math.round(box.right - cb.right) : null, width: Math.round(box.width) });
          }
          return out;
        })()`);
        if (rowsOk.length) findings.push({ view, rule: "layout", detail: `rows whose chevron is not at the end: ${JSON.stringify(rowsOk)}` });
        if (await app.run(`!!document.querySelector('.us-page :is(ul[aria-label=Harnesses], ul[aria-label=Providers]) :is(select, [aria-expanded], button[aria-label^="Remove "])')`)) findings.push({ view, rule: "removed-view", detail: "a version select, a remove button or an in-place unfold on Models' lists" });
        if (!(await app.run(`!!document.querySelector('.us-page ul[aria-label=Providers]')`))) findings.push({ view, rule: "missing-view", detail: "no API providers" });
        if (await app.run(`/Routing|Quota-aware|Expiry-aware|API fallback|Prioritiz/.test(document.querySelector('.us-page').textContent)`)) findings.push({ view, rule: "removed-view", detail: "routing across accounts is still drawn" });
        // Claude Code's page: the toggle, its account with banked resets under Usage, then its API provider picker.
        // A page under Models, opened by `open` and audited once it is where `want` says (else a missing view).
        const page = async (open, name, shot, want) => {
          await app.run(open);
          await sleep(250);
          checked++;
          await auditView(app, `Settings > Models > ${name}`, "1440x900", findings, shot, want);
        };
        const UNDER_MODELS = /^#\/settings\/models\/./;
        const seg = (words) => `[...document.querySelectorAll('.us-page .hx-seg [data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === ${JSON.stringify(words)})?.click()`;
        await page(`[...document.querySelectorAll('.us-page ul[aria-label=Harnesses] li[data-harness] .u-row')].find((b) => b.querySelector('.u-row-n')?.textContent.trim() === 'Claude')?.click()`, "Claude, account", "06-sys-3a-harness-account", { hash: UNDER_MODELS, el: ".us-page:has(.hx-page) #us-t", text: /^Claude$/ });
        await page(seg("API Provider"), "Claude, API provider", "06-sys-3b-harness-api", { hash: UNDER_MODELS, el: ".us-page .hx-seg [data-slot=segmented-control-item][data-checked]", text: /^API Provider$/ });
        await app.run(seg("Account"));
        await settingsBack(app, "Models");
        // The hub-run Google sign-in waiting on the member, on Antigravity's page: its page to open and the address to paste.
        // The seed's sign-in (demo/seed.mjs) waits ten minutes: a later pass (Paper, after Ink) starts it again first.
        await app.run(`(async () => { try { await window.__pill.the().send("account.sign_in", { account: "Antigravity Ultra" }).answer; } catch {} return true; })()`);
        await app.run(`window.__pill.openSystem("Harnesses", "Antigravity Ultra")`);
        const form = `document.querySelector('.us-page form[aria-label="Finish signing in to Antigravity"]')`;
        await app.until(`!!${form}`, 10_000).catch(() => {});
        await sleep(300);
        // Its opener by its own class: in .oac-go where the return is caught (oauth_loopback_capture), else in .acx-open.
        const oauth = await app.run(`(() => { const f = ${form}; return f ? { open: !!f.querySelector(':is(.acx-open, .oac-go) .btn.acx-go'), field: !!f.querySelector('input:is([inputmode="url"], [inputmode="text"]):not([type="password"])'), file: !!f.querySelector('details.psx > summary') } : null; })()`);
        // Not drawn at all is the landing's missing view; drawn but not whole, this one.
        if (oauth && (!oauth.open || !oauth.field || !oauth.file)) findings.push({ view, rule: "missing-view", detail: `the Google sign-in sheet is not whole: ${JSON.stringify(oauth)}` });
        const SIGNING_IN = { hash: /^#\/settings\/models/, el: '.us-page form[aria-label="Finish signing in to Antigravity"]' };
        checked++;
        await auditView(app, "Settings > Models > Antigravity, signing in", "1440x900", findings, "06-sys-3c-harness-google", SIGNING_IN);
        await app.run(`${form}?.querySelector('details.psx')?.setAttribute('open', '')`);
        await sleep(150);
        checked++;
        await auditView(app, "Settings > Models > Google sign-in, token file", "1440x900", findings, "06-sys-3d-harness-oauth-file", { ...SIGNING_IN, el: `${SIGNING_IN.el} details.psx[open]` });
        await app.run(`${form}?.querySelector('details.psx')?.removeAttribute('open')`);
        await openSettings(app, "models", "Models");
        // An API provider's own page (the first row is a sign-in account's, its own page, where a hub holds one).
        await page(`document.querySelector('.us-page ul[aria-label=Providers] > li[data-provider] button.u-row')?.click()`, "an API provider", "06-sys-3g-api-provider", { hash: UNDER_MODELS, el: ".us-page :is(.acx-prov, .hx-acct)" });
        await settingsBack(app, "Models");
        // Adding an API provider from a preset, and a custom one.
        for (const [pick, shot] of [["OpenRouter", "06-sys-3e-harness-add-api"], ["Custom", "06-sys-3f-harness-add-custom"]]) {
          await openSettings(app, "models", "Models");
          await app.run(`[...document.querySelectorAll('.us-page .u-set-head-act button')].find((b) => b.textContent.trim() === 'Add provider')?.click()`);
          if (!(await app.until(`${usTitle} === 'Add provider'`, 10_000).then(() => true, () => false))) {
            findings.push({ view, rule: "missing-view", detail: "Add provider did not open" });
            continue;
          }
          const chosen = await app.run(`(() => { const b = [...document.querySelectorAll('.us-page .acx-add li.acx-preset button.u-row')].find((o) => o.querySelector('.u-row-n')?.textContent.trim() === ${JSON.stringify(pick)}); b?.click(); return !!b; })()`);
          if (!chosen) {
            findings.push({ view, rule: "missing-view", detail: `no ${pick} to add` });
            continue;
          }
          await sleep(200);
          checked++;
          await auditView(app, `Settings > Models > Add ${pick}`, "1440x900", findings, shot, { hash: /^#\/settings\/models/, el: `.us-page form[aria-label="Add ${pick}"]` });
          await app.run(`[...document.querySelectorAll('.us-page form button')].find((b) => /^Cancel$/.test((b.textContent || '').trim()))?.click()`);
          await sleep(150);
        }
        await openSettings(app, "models", "Models");
      } else if (tabName === "Places") {
        // Places: the hub (its machine and its mode, its own page with Pause, Turn off and its setup), the machines'
        // table, the sandbox providers, and the pages that were drawers over them: Add node, Connection, Move hub,
        // Add cloud sandboxes.
        const view = "Settings > Places [1440x900]";
        const hub = await app.run(`(() => { const s = document.querySelector('.us-page section[aria-labelledby=hub-h]'); return s && { mode: s.querySelector('.us-row-v')?.textContent.trim() ?? null, row: s.querySelector('button.us-row')?.getAttribute('aria-label') ?? null }; })()`);
        if (!hub || !/^(Hub and machine|Standalone hub|Paused)$/.test(hub.mode ?? "")) findings.push({ view, rule: "hub-card", detail: `no Hub with its mode: ${JSON.stringify(hub)}` });
        if (await openSettings(app, "places/hub", "Hub")) {
          const acts = await app.run(`[...document.querySelectorAll('.us-page button')].map((b) => b.textContent.trim())`);
          for (const want of ["Pause hub", "Turn off hub", "Connection", "Move hub"])
            if (!acts.some((a) => a === want || a.startsWith(want))) findings.push({ view, rule: "hub-card", detail: `no ${want} on the hub's page: ${JSON.stringify(acts.slice(0, 30))}` });
          await sleep(200);
          checked++;
          await auditView(app, "Settings > Places > Hub", "1440x900", findings, "06-sys-6h-places-hub", AT.settings("Hub", "places/hub$"));
        } else findings.push({ view, rule: "hub-card", detail: "the hub's page did not open" });
        await openSettings(app, "places", "Places");
        await app.until(`document.querySelectorAll('.us-page .nds li.ndr').length > 0`, 10_000).catch(() => {});
        // UX-06: the machines are labeled rows, never a table; each row names its State (Threads and Heartbeat when known).
        const heads = await app.run(`[...(document.querySelector('.us-page .nds li.ndr')?.querySelectorAll('.ndf-k') ?? [])].map((t) => t.textContent.trim())`);
        if (!heads.includes("State") || (await app.run(`!!document.querySelector('.us-page #pl-nodes table')`))) findings.push({ view, rule: "nodes-table", detail: JSON.stringify(heads) });
        // A machine's page: one ledger, its sections in order, and no skills, MCP servers or legacy tools of its own (the
        // hub keeps them: Settings > Skills and Integrations).
        const first = await app.run(`document.querySelector('.us-page .nds li.ndr')?.dataset.node ?? null`);
        if (first) await app.run(`(location.hash = ${JSON.stringify(`#/settings/places/`)} + ${JSON.stringify(first)}, true)`);
        const secs = first && (await app.until(`!!document.querySelector('.us-page .us-col > section[data-sec-name="Machine"]')`, 10_000).then(() => true, () => false)) ? await app.run(`[...document.querySelectorAll('.us-page .us-col > section.us-sec')].map((x) => x.dataset.secName)`) : null;
        const want = ["Machine", "Access", "Screen and files"];
        if (!secs || want.some((w) => !secs.includes(w)) || want.some((w, i) => i && secs.indexOf(w) < secs.indexOf(want[i - 1]))) findings.push({ view, rule: "node-page", detail: `a machine's page is not Machine, Work, Access, Screen and files: ${JSON.stringify(secs)}` });
        if (secs && secs.includes("Work") && secs.indexOf("Work") !== secs.indexOf("Machine") + 1) findings.push({ view, rule: "node-page", detail: `Work is not right under Machine: ${JSON.stringify(secs)}` });
        for (const gone of ["Skills and MCP servers", "Legacy per-machine tools", "Node", "Isolated VM", "Active VMs"]) if (secs?.includes(gone)) findings.push({ view, rule: "node-page", detail: `a machine's page still has ${gone}` });
        if (first && (await app.run(`!!document.querySelector('.us-page :is(.ndd, .ndp, .fld.nrn, .pvm)')`))) findings.push({ view, rule: "node-page", detail: "a machine's page still draws the old details" });
        // At once (a place's machine): the stepper at its ledger row's end, only as wide as it needs.
        const ao = first ? await app.run(`(() => { const st = document.querySelector('.us-page section[data-sec-name="Work"] li.pao .nst'); if (!st) return null; const r = st.closest('.us-row').getBoundingClientRect(), b = st.getBoundingClientRect(); return { w: Math.round(b.width), row: Math.round(r.width), gap: Math.round(r.right - b.right), end: st.parentElement.matches('.us-row-e') }; })()`) : null;
        if (ao && (!ao.end || ao.w >= ao.row / 2 || ao.gap > 1)) findings.push({ view, rule: "node-page", detail: `At once's stepper is not compact at its row's end: ${JSON.stringify(ao)}` });
        await sleep(200);
        checked++;
        await auditView(app, "Settings > Places > A machine", "1440x900", findings, "06-sys-6a-places-node", { hash: /^#\/settings\/places\/./, el: '.us-page .us-col > section[data-sec-name="Machine"]' });
        checked += await placesTargets(app, "1440x900", findings, "06-sys-6f-places-isolated-vm");
        checked += await placesSandboxJobs(app, "1440x900", findings, "06-sys-6g-places-sandbox-jobs");
        checked += await placesDrawers(app, "1440x900", findings, "06-sys-6b-places", [["Add machine", "places/add", "Add machine", "add-node"]]);
      } else if (tabName === "Integrations") {
        // Cliq, a custom connection from before Wave B, opened on its own page from its row in the Connected tab's table
        // (INTEGRATIONS_UNIFIED_SPEC 5.1; Direction C): Reads, Used by and who may use it on one left edge. The row's
        // button holds the icon, the name and its chip: matched by the name's own words (`.um-int-name`).
        await app.until(`!!document.querySelector('.us-page #um-int-shelf[data-tab="connected"] button.us-table-b')`, 10_000).catch(() => {});
        await app.run(`[...document.querySelectorAll('.us-page #um-int-shelf[data-tab="connected"] button.us-table-b')].find((b) => b.querySelector('.um-int-name')?.textContent.trim() === 'Cliq')?.click()`);
        const opened = await app.until(`${usTitle} === 'Cliq' && !!document.querySelector('.us-page .us-sec[data-sec-name="Integration"]')`, 10_000).then(() => true, () => false);
        if (!opened) findings.push({ view: "Settings > Integrations > Cliq [1440x900]", rule: "missing-view", detail: "Cliq's page did not open from its row" });
        else {
          await sleep(200);
          checked++;
          await auditView(app, "Settings > Integrations > Cliq", "1440x900", findings, "06-sys-7b-integrations-cliq", AT.settings("Cliq", "integrations/."));
          await settingsBack(app, "Integrations");
        }
      }
    }
    // The Assistant's channels, each under its plugin, live on the Assistant's own Channels (`#/assistant/lines`).
    {
      await app.run(`window.__pill.go({ project: null, screen: { kind: "assistant", tab: "lines" } })`);
      const here = await app.until(`/^Channels/.test(document.querySelector('.asx .alp .alg h2.alab')?.textContent.trim() ?? '')`, 10_000).then(() => true, () => false);
      if (!here) findings.push({ view: "Assistant > Channels [1440x900]", rule: "missing-view", detail: "no Channels on the Assistant's Channels" });
    }

    // The project the desktop pass opened, for its settings at the narrower widths.
    const project = cobalt;
    if (project) projectWalked.add(MODE);
    await app.run(`window.__pill.go({ project: null, screen: { kind: "none" } })`);
    await sleep(200);
    checked += await deskViews(app, "1440x900", findings, "04t-desk");
    checked += await slotWaitView(app, "1440x900", findings, "04s-slot-wait");
    // The sidebar's spacing rhythm on real rows: a discussion pinned and one settled, every Settled fold open.
    if (project) checked += await spacingViews(app, project, "1440x900", findings, "04p-cobalt-pinned-settled");

    // Usage (#/usage), at the desktop width: its figure (a kit page, `.uu .uu-num`), chart, ledger, rhythm.
    const usage = async (size, shot) => {
      await app.run(`window.__pill.go({ project: null, screen: { kind: "usage" } })`);
      // Its figure can take a while to come (the hub's usage read): waited for as long as it always was.
      if (!(await landed(app, { ...AT.usage, ms: 30_000 }, `Usage [${size} ${MODE}]`, findings))) return dropShots(shot);
      await sleep(300);
      checked++;
      await auditView(app, "Usage", size, findings, shot, AT.usage);
    };
    await usage("1440x900", "06u-usage-1440");

    // The Assistant (#/assistant, Slice E) on its stand-in rows: each tab beside what it opens, a Fine-tuned
    // contact's capabilities and full thread, your channels, a routine, the New senders policy, a pre-approval, and the
    // Pre-approve dialog. On a phone, and at an iPad's width beside the sidebar, each list on its own, then what it opens.
    const asId = (prefix, n) => `${prefix}_01JDAS${String(n).padStart(20, "0")}`;
    // A contact's conversation on a channel (board 10k), at a size: only what was said there, both ways, with Full
    // thread in its read-only foot on every size (never hidden on a wide pane), and none of the thread's own work.
    // Noor's id, found once where the Assistant has her row and kept for the sizes after.
    let noorId = null;
    const channelChat = async (size, shot) => {
      const noor = (noorId ??= await app
        .run(`new Promise((done) => { const the = window.__pill.the(); const find = (ids) => (ids ?? []).find((k) => the.row("contact", k)?.name === "Noor"); const off = the.watchList({ kind: "contact" }, (ids) => { const id = find(ids); if (id) { off(); done(id); } }); setTimeout(() => done(find(the.list({ kind: "contact" })) ?? null), 8000); })`)
        .catch(() => null));
      if (!noor) missingView(findings, `Channel chat [${size} ${MODE}]`, "no contact to open", shot && `${shot}-chat`);
      else {
        await app.run(`window.__pill.go({ project: null, screen: { kind: "chat", channel: "iMessage", contact: ${JSON.stringify(noor)} } })`);
        // Noor's conversation (`#/c/iMessage/<contact>`), its messages come.
        const chat = { hash: new RegExp(`^#/c/iMessage/${reEsc(encodeURIComponent(noor))}$`), el: ".s10k .rn .bu", ms: 20_000 };
        if (!(await landed(app, { ...chat, el: ".s10k #cc-t", text: /^Noor$/ }, `Channel chat [${size} ${MODE}]`, findings))) return dropShots(shot && `${shot}-chat`);
        await sleep(250);
        checked++;
        await auditView(app, "Channel chat", size, findings, shot ? `${shot}-chat` : null, chat);
        // Full thread is the read-only foot's button (U4-A: the bar holds only Back, rename and About this contact).
        const full = await app.run(`(() => { const b = document.querySelector('.s10k .ccfoot .u-btn'); if (!b) return null; const r = b.getBoundingClientRect(); return { text: b.textContent.trim(), label: b.getAttribute('aria-label'), shown: getComputedStyle(b).display !== 'none' && r.width > 0 && r.height > 0 }; })()`);
        if (!full || full.text !== "Full thread" || full.label !== "Full thread, Noor" || !full.shown) findings.push({ view: `Channel chat [${size}]`, rule: "full-thread", detail: `Full thread not shown in the foot: ${JSON.stringify(full)}` });
        const internals = await app.run(`document.querySelectorAll('.s10k :is(.seam, .ttx, .ev, .cag, .cags)').length`);
        if (internals) findings.push({ view: `Channel chat [${size}]`, rule: "thread-internals", detail: `${internals} thread internals drawn in the chat` });
      }
    };
    const assistant = async (size, shot) => {
      await app.run(`window.__pill.assistant.fixture()`);
      // A phone's, a split view's (640) and an iPad's (834) widths draw each list on its own, then what it opens.
      const oneAtATime = size.startsWith("390") || size.startsWith("640") || size.startsWith("834");
      const views = [
        ...(oneAtATime ? [["Requests list", "requests", null], ["Approved list", "approved", null], ["Channels list", "lines", null]] : []),
        ["Request", "requests", asId("arq", 1)],
        ["New senders", "requests", "new-senders"],
        ["Pre-approval, name only", "requests", asId("apv", 1)],
        ["Approved, Fine-tuned", "approved", asId("ctc", 3)],
        ["Approved, Trusted", "approved", asId("ctc", 2)],
        ["Approved, You", "approved", "you-0"],
        ["Approved, Blocked", "approved", asId("ctc", 6)],
        ["Channel", "lines", "line:iMessage"],
        ["Routine", "lines", asId("rtn", 1)],
      ];
      let i = 0;
      for (const [name, tab, sel] of views) {
        await app.run(`window.__pill.go({ project: null, screen: ${JSON.stringify({ kind: "assistant", tab, ...(sel ? { sel } : {}) })} })`);
        await sleep(250);
        checked++;
        // The tab's list, and what it opens where one is chosen.
        await auditView(app, `Assistant > ${name}`, size, findings, shot ? `${shot}-${String(++i).padStart(2, "0")}` : null, { hash: new RegExp(`^#/assistant/${tab}(/|$)`), el: sel ? ".asx .adp .adh" : ".asx .alp" });
      }
      // A contact's full thread.
      await app.run(`window.__pill.go({ project: null, screen: { kind: "assistant", tab: "approved", sel: ${JSON.stringify(asId("ctc", 2))} } })`);
      // Settings | Chat is under the contact's head (`.aviewh`), no longer inside it (`.adh`).
      await app.until(`!!document.querySelector('.asx .adp .aviewh [data-slot=segmented-control-item]')`, 10_000).catch(() => {});
      await app.run(`[...document.querySelectorAll('.asx .adp .aviewh [data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === 'Chat')?.click()`);
      await sleep(200);
      checked++;
      await auditView(app, "Assistant > Chat", size, findings, shot ? `${shot}-thread` : null, { hash: /^#\/assistant\/approved\//, el: ".asx .athr .abub" });
      // Pre-approve.
      await app.run(`document.querySelector('.asx .apreb')?.click()`);
      await sleep(250);
      checked++;
      await auditView(app, "Assistant > Pre-approve", size, findings, shot ? `${shot}-preapprove` : null, { hash: /^#\/assistant\//, el: ".apd form.apf" });
      await app.run(`document.querySelector('.apd button[aria-label="Close"]')?.click()`);
      await channelChat(size, shot);
      // The first visit, before any channel: the walkthrough in place of the tabs.
      await app.run(`window.__pill.assistant.fixture({ firstTime: true, unnamed: true })`);
      await app.run(`window.__pill.go({ project: null, screen: { kind: "assistant" } })`);
      await sleep(250);
      checked++;
      await auditView(app, "Assistant > First visit", size, findings, shot ? `${shot}-first` : null, { hash: /^#\/assistant(\/|$)/, el: ".asx .awel h2" });
      // Contact wikis (S2), last, so the stand-in it swaps in never reaches the views above: a Trusted group's and a
      // Read-only group's Member wikis, each with Remove's warning open.
      await app.run(`window.__pill.assistant.fixture({ wikis: true })`);
      for (const [name, sel] of [["Approved, Trusted group", asId("ctc", 8)], ["Approved, Read-only group", asId("ctc", 9)]]) {
        // Its shot's number is its own whether or not it is reached: a skipped group never hands its number on.
        const wikiShot = shot ? `${shot}-${String(++i).padStart(2, "0")}` : null;
        await app.run(`window.__pill.go({ project: null, screen: ${JSON.stringify({ kind: "assistant", tab: "approved", sel })} })`);
        const wikis = await app.until(`!!document.querySelector('.asx .adp [data-sec=member-wikis]')`, 10_000).then(() => true, () => false);
        if (!wikis) {
          missingView(findings, `Assistant > ${name} [${size} ${MODE}]`, "no Member wikis", wikiShot);
          continue;
        }
        await app.run(`document.querySelector('.asx .adp button[aria-label^="Remove "]')?.click()`);
        if (!(await app.until(`!!document.querySelector('.asx .adp .arm .arw')`, 10_000).then(() => true, () => false))) {
          missingView(findings, `Assistant > ${name} [${size} ${MODE}]`, "Remove said nothing of what it deletes", wikiShot);
          continue;
        }
        await sleep(250);
        checked++;
        // The contact's own page (`#/assistant/approved/<contact>`, route.ts) with its Member wikis and Remove's
        // warning open (Approved.tsx's `.arm .arw`): the view is the warning over the wikis, so both are its landmark.
        await auditView(app, `Assistant > ${name}`, size, findings, wikiShot, { hash: new RegExp(`^#/assistant/approved/${reEsc(encodeURIComponent(sel))}$`), el: ".asx .adp:has([data-sec=member-wikis]) .arm .arw" });
        await app.run(`[...document.querySelectorAll('.asx .adp .arm button')].find((b) => b.textContent.trim() === 'Cancel')?.click()`);
      }
      // A contact's switch for public pill.link cards (PC-4b), on a hub with cards on: a person's, a group's with its
      // longer note, and a Fine-tuned one's, a row of its capabilities.
      await app.run(`window.__pill.inApp.cards({ cards: [] })`);
      for (const [name, sel, as] of [["Approved, public cards", asId("ctc", 2), "cards-person"], ["Approved, group's public cards", asId("ctc", 8), "cards-group"], ["Approved, Fine-tuned public cards", asId("ctc", 3), "cards-fine-tuned"]]) {
        await app.run(`window.__pill.go({ project: null, screen: ${JSON.stringify({ kind: "assistant", tab: "approved", sel })} })`);
        await sleep(250);
        checked++;
        await auditView(app, `Assistant > ${name}`, size, findings, shot ? `${shot}-${as}` : null, { hash: new RegExp(`^#/assistant/approved/${reEsc(encodeURIComponent(sel))}$`), el: ".asx .adp [data-cap=public_cards] [role=switch]" });
      }
      await app.run(`window.__pill.inApp.cards(null)`);
      await app.run(`window.__pill.assistant.clear()`);
      await sleep(150);
    };
    // Too narrow for the list beside what it opens (Assistant.tsx's STACK_BELOW): one at a time, never the two
    // squeezed side by side; at an iPad's 834 with the sidebar open beside it.
    const assistantStacked = async (size, sidebar) => {
      await app.run(`window.__pill.assistant.fixture()`);
      await app.run(`window.__pill.go({ project: null, screen: { kind: "assistant", tab: "requests" } })`);
      await app.until(`!!document.querySelector('.asx .alp')`, 10_000).catch(() => {});
      await sleep(250);
      const at = await app.run(`(() => { const c = document.querySelector('.app.r27>nav.col'); const r = c?.getBoundingClientRect(); return { sidebar: !!r && r.width > 0 && getComputedStyle(c).display !== 'none', stacked: !!document.querySelector('.asx.astk') }; })()`);
      if (sidebar && !at.sidebar) findings.push({ view: `Assistant [${size}]`, rule: "missing-view", detail: "the sidebar was not open beside the Assistant" });
      if (!at.stacked) findings.push({ view: `Assistant [${size}]`, rule: "assistant-split", detail: "the list and what it opens drawn side by side, too narrow for both" });
      await app.run(`window.__pill.assistant.clear()`);
    };
    await assistant("1440x900", "06a-assistant-1440");

    // Home, Needs you, Inbox history and Queue at the current size, each from a fresh go (`prefix` names their shots).
    const homeViews = async (prefix, names = ["Home", "Needs you", ...(history ? ["Inbox history"] : []), "Queue"]) => {
      const screens = { Home: { kind: "none" }, "Needs you": { kind: "needs" }, "Inbox history": { kind: "needs", history: true }, Queue: { kind: "queue" } };
      const lands = { Home: AT.home, "Needs you": AT.inbox, "Inbox history": AT.history, Queue: AT.queue };
      for (const name of names) {
        await app.run(`window.__pill.go({ project: null, screen: ${JSON.stringify(screens[name])} })`);
        await sleep(250);
        checked++;
        await auditView(app, name, vpLabel(), findings, prefix && `${prefix}-${name.toLowerCase().replace(/\W+/g, "-")}`, lands[name]);
      }
    };
    // The size setViewport last took, as findings name it.
    let vpLabel = () => "1440x900";
    const at = async (w, h, pointer) => {
      await setViewport(app, w, h, pointer);
      vpLabel = () => vpOf(w, h);
      return vpLabel();
    };

    // 2. Tablet (1024x800), paired (POINTER_POLICY): a small laptop's mouse, then an iPad in landscape's finger.
    await at(1024, 800, "mouse");
    checked += await systemParts(app, "1024x800", findings, null);
    await usage("1024x800", null);
    await homeViews(null, ["Queue"]);
    {
      const vp = await at(1024, 800, "finger");
      await homeViews("07l-ipad-land");
      checked += await systemParts(app, vp, findings, "07l-sys-ipad-land");
      await usage(vp, "07l-usage-ipad-land");
    }

    // 3. Split view / iPad mini portrait (640x900): between the phone's stack and the desktop's columns. Paired: a
    // desktop window narrowed to 640 (a mouse) walks every view here; an iPad in split view (a finger) walks Home, the
    // system and project settings and the Assistant again.
    await at(640, 900, "mouse");
    await homeViews("07-home-640", ["Home"]);
    checked += await systemParts(app, "640x900", findings, "07-sys-640");
    if (project) checked += await projectSettings(app, project, "640x900", findings, "07-proj-640");
    if (project) checked += await wikiViews(app, project, "640x900", findings, "07w-wiki-640");
    checked += await contactWikiViews(app, "640x900", findings, "07c-contact-wiki-640");
    // The Assistant in a split view: each list on its own, then what it opens, nothing wider than the screen.
    await assistant("640x900", "07a-assistant-640");
    await assistantStacked("640x900", false);
    {
      const vp = await at(640, 900, "finger");
      await homeViews("07f-split", ["Home"]);
      checked += await systemParts(app, vp, findings, "07f-sys-split");
      if (project) checked += await projectSettings(app, project, vp, findings, "07f-proj-split");
      await assistant(vp, "07f-assistant-split");
      await assistantStacked(vp, false);
    }
    // The rest of the band between the phone's stack and the desktop's columns: its edges and its middle.
    for (const w of [601, 700, 760]) {
      await at(w, 900);
      if (project) checked += await projectSettings(app, project, `${w}x900`, findings, `07-proj-${w}`);
      if (w === 601) checked += await deskViews(app, `${w}x900`, findings, `07t-desk-${w}`);
    }

    // The update banner at a finger's size: its targets, its contrast, no overflow, and under the header's controls,
    // never over them.
    const updateBanner = async (shot) => {
      await app.run(`window.__pill.go({ project: null, screen: { kind: "none" } })`);
      await app.run(`window.__pill.showUpdate?.("lint")`);
      await sleep(300);
      checked++;
      // The header's controls are read once the banner has landed (auditView's `after`), never the screen before it.
      const covers = async (view) => {
        const covered = await app.run(`(() => {
          const u = document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update]')?.getBoundingClientRect();
          if (!u) return ['(no banner)'];
          return [...document.querySelectorAll(':is(.pgh, .thh, header) :is(button, a, input, [role=button])')]
            .filter((e) => !e.closest('.u-toast-item:not([data-leaving]) .u-toast-card[data-update]'))
            .filter((e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 && r.left < u.right && r.right > u.left && r.top < u.bottom && r.bottom > u.top; })
            .map((e) => e.getAttribute('aria-label') || e.textContent.trim() || e.tagName);
        })()`);
        return covered.length ? [{ rule: "update-covers-header", view, detail: `the update covers ${covered.join(", ")}` }] : [];
      };
      await auditView(app, "Home + update", vpLabel(), findings, shot, { hash: AT.home.hash, el: UPDATE_BANNER }, { after: covers });
      await app.run(`window.__pill.showUpdate?.(null)`);
    };

    // 4. Phone (390x844): Home, Needs you, Inbox history, Queue, every Settings part, a project's settings.
    await at(390, 844);
    await usage("390x844", "08-phone-usage");
    await assistant("390x844", "08a-phone-assistant");
    await homeViews("08-phone");
    // The phone's dock (UNIFIED_SPEC 3.5; U1-Nav S3): on every screen that keeps it, the frame ends the screen above it,
    // so the last row, scrolled to the end, stands at or above the dock's top, never under it.
    for (const [name, screen, want] of [["Home", { kind: "none" }, AT.home], ["Inbox", { kind: "needs" }, AT.inbox], ...(history ? [["Inbox history", { kind: "needs", history: true }, AT.history]] : []), ["Queue", { kind: "queue" }, AT.queue], ["Routines", { kind: "runs" }, { hash: /^#\/runs$/, el: ".main.rt-host" }]]) {
      await app.run(`window.__pill.go({ project: null, screen: ${JSON.stringify(screen)} })`);
      await sleep(300);
      // Measured on the screen it names, or not at all.
      if (!(await landed(app, want, `${name}, its dock [390x844 ${MODE}]`, findings))) continue;
      checked++;
      const clear = await app.run(`(() => {
        const dock = document.querySelector('.u-dock');
        const frame = document.querySelector('.app.r27.phn');
        if (!dock || !frame) return { dock: !!dock };
        const shown = (e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 && getComputedStyle(e).display !== 'none'; };
        const scrollers = [...frame.querySelectorAll(':scope > .col, :scope > .main, :scope > .main .u-body')].filter(shown);
        for (const sc of scrollers) sc.scrollTop = sc.scrollHeight;
        const rows = scrollers.flatMap((sc) => [...sc.querySelectorAll('li, .row, button, a, p, h1, h2, h3')]).filter((e) => shown(e) && getComputedStyle(e).visibility !== 'hidden');
        const last = rows.reduce((m, e) => Math.max(m, e.getBoundingClientRect().bottom), 0);
        return { dock: true, last: Math.round(last * 10) / 10, top: Math.round(dock.getBoundingClientRect().top * 10) / 10, pad: getComputedStyle(frame).paddingBottom };
      })()`);
      if (!clear.dock) findings.push({ view: `${name} [390x844]`, rule: "dock-clearance", detail: "no dock on a screen that keeps it" });
      else if (clear.last > clear.top + 0.5) findings.push({ view: `${name} [390x844]`, rule: "dock-clearance", detail: `the last row ends at ${clear.last}px, under the dock's top at ${clear.top}px (frame padding-bottom ${clear.pad})` });
    }
    await updateBanner("08u-phone-update");
    checked += await updateOfflineViews(app, "390x844", findings, "08uo-phone-update-offline");
    checked += await systemParts(app, "390x844", findings, "08-sys-phone");
    if (project) checked += await projectSettings(app, project, "390x844", findings, "08-proj-phone");
    checked += await deskViews(app, "390x844", findings, "08t-desk-phone");
    checked += await slotWaitView(app, "390x844", findings, "08s-slot-wait-phone");
    if (project) checked += await wikiViews(app, project, "390x844", findings, "08w-phone-wiki");
    checked += await contactWikiViews(app, "390x844", findings, "08c-phone-contact-wiki");
    if (project) checked += await routineViews(app, project, "390x844", findings, "08r-phone-routine");
    if (project) checked += await spacingViews(app, project, "390x844", findings, "08p-phone-pinned-settled");

    // 5. An iPad in portrait (834x1112), with a finger (POINTER_POLICY): the desktop's columns beside the open sidebar,
    // every target a finger's. Home, Needs you, Inbox history, Queue and the update banner; Usage; every system Settings part, with
    // Places' targets and an API provider's page (an item's own page, Places' drawers and the Settings nav as a screen
    // of its own are the phone's layout, walked at 390 only); a project's settings and its Roles; the Desk; a project's
    // wiki and a routine.
    {
      const vp = await at(834, 1112);
      await homeViews("09-ipad");
      await updateBanner("09u-ipad-update");
      checked += await updateOfflineViews(app, vp, findings, "09uo-ipad-update-offline");
      await usage(vp, "09-ipad-usage");
      checked += await systemParts(app, vp, findings, "09-sys-ipad");
      if (project) checked += await projectSettings(app, project, vp, findings, "09-proj-ipad");
      checked += await deskViews(app, vp, findings, "09t-desk-ipad");
      if (project) checked += await wikiViews(app, project, vp, findings, "09w-ipad-wiki");
      checked += await contactWikiViews(app, vp, findings, "09c-ipad-contact-wiki");
      if (project) checked += await routineViews(app, project, vp, findings, "09r-ipad-routine");
      // A thread waiting for a slot.
      checked += await slotWaitView(app, vp, findings, "09s-slot-wait-834");
      // The Assistant beside the open sidebar: too narrow for the list beside what it opens, so the list, then what it
      // opens, with nothing wider than the screen.
      await assistant(vp, "09a-assistant-834");
      await assistantStacked(vp, true);
      // A channel conversation: its narrow pane, where the contact column folds away and Full thread stays in the header.
      await channelChat(vp, "09a-chat-834");
    }
    // 5b. An 11-inch iPad in landscape (1194x834), with a finger (POINTER_POLICY): the agent board, wide (boardViews).
    if (project) checked += await boardViews(app, project, await at(1194, 834), findings, "09b-board-1194");
    // Files at the desktop's, an iPad's (834) and a phone's widths.
    for (const [w, h, slug] of [[1440, 900, "09x-files-1440"], [834, 1112, "09x-files-834"], [390, 844, "09x-files-390"]]) {
      checked += await filesViews(app, await at(w, h), findings, slug);
    }
    // 5b. Views and pinned Deliverables (Sidebar Pages S4) at the desktop's, an iPad's (834) and a phone's widths.
    if (project)
      for (const [w, h, slug] of [[1440, 900, "09v-views-1440"], [834, 1194, "09v-views-834"], [390, 844, "09v-views-390"]]) {
        checked += await viewsPages(app, project, await at(w, h), findings, slug);
      }
    // 6. Fleet updates at the desktop's, an iPad's (834) and a phone's widths.
    for (const [w, h, slug] of [[1440, 900, "09f-fleet-1440"], [834, 1112, "09f-fleet-834"], [390, 844, "09f-fleet-390"]]) {
      checked += await fleetViews(app, await at(w, h), findings, slug);
    }
    // 7. What's New at the desktop's, an iPad's (834) and a phone's widths.
    for (const [w, h, slug] of [[1440, 900, "09n-whats-new-1440"], [834, 1112, "09n-whats-new-834"], [390, 844, "09n-whats-new-390"]]) {
      checked += await whatsNewViews(app, await at(w, h), findings, slug);
    }
    // 7a. The iOS / Android app's own update at an iPad's (834) and a phone's widths, the only ones it is drawn at.
    for (const [w, h, slug] of [[834, 1194, "09o-mobile-ota-834"], [390, 844, "09o-mobile-ota-390"]]) {
      checked += await mobileOtaViews(app, await at(w, h), findings, slug);
    }
    // 7b. New project's sheet and its pickers at the desktop's, an iPad's (834x1194) and a phone's widths.
    for (const [w, h, slug] of [[1440, 900, "09p-new-project-1440"], [834, 1194, "09p-new-project-834"], [390, 844, "09p-new-project-390"]]) {
      checked += await newProjectViews(app, await at(w, h), findings, slug);
    }
    // 8. The setup guide (src/onboarding), each of its screens, at the desktop's, an iPad's (834) and a phone's widths.
    // 640 too: the guide's one narrow width (699px and under) starts above the app's phone width (600). 640 is paired
    // (POINTER_POLICY): a desktop window narrowed to it (a mouse), then an iPad in split view (a finger).
    for (const [w, h, slug, pointer] of [[1440, 900, "09o-onboarding-1440"], [834, 1112, "09o-onboarding-834"], [640, 900, "09o-onboarding-640", "mouse"], [640, 900, "09o-onboarding-640-split", "finger"], [390, 844, "09o-onboarding-390"]]) {
      checked += await onboardingViews(app, await at(w, h, pointer), findings, slug);
    }
   }
  } finally {

    await app.close();
  }

  // Which API provider pages drew Test connection wrapped under the Connection words: every width of WRAP_AT, tested,
  // in every mode, or the wrapped state goes unchecked there.
  if (wraps.size) console.log(`layout-lint: Test connection wrapped: ${[...wraps].map(([k, w]) => `${k} ${w ? "yes" : "no"}`).join(", ")}`);
  for (const mode of modes)
    for (const vp of WRAP_AT) {
      const w = wraps.get(`${vp} ${mode} tested`);
      if (w !== true) findings.push({ view: `Settings > Models > API provider [${vp} ${mode}]`, rule: "missing-view", detail: w === false ? "the tested page drew Test connection beside the Connection words, not wrapped under them" : "the tested page was never measured at this width" });
    }
  // Integrations (Wave B), on a demo of its own whose hub reads the built-in integrations (its own hub, so the walk
  // above is measured as it always was).
  if (!externalUrl) checked += await waveBWalk(findings);
  // The Terminal, on a demo of its own whose hub offers it.
  if (!externalUrl) checked += await terminalWalk(findings);
  if (!externalUrl) checked += await permissionsWalk(findings);
  // The rebuilt setup guide, on a demo of its own whose hub offers it and has nothing in it.
  if (!externalUrl) checked += await setupGuideWalk(findings);
  if (!externalUrl) checked += await lowBandwidthWalk(findings);
  if (!externalUrl) checked += await pastSessionsWalk(findings);
  report(findings, checked);
}

/**
 * What the run found, said, and the exit: the findings the UUX baseline (UUX_DEBT) and the tablet debt do not take,
 * each on a line. The UUX baseline's known debt goes out first, then the tablet target floor's: each ratchet sees only
 * what the other did not hold. `partial`: a walk of part of the app (ONE_AREA), which never writes the UUX
 * baseline and does not count as cleared the debt of views it never opened.
 */
function report(findings, checked, { partial = false } = {}) {
  const uux = applyUuxDebt(findings, BASE_UUX, { grow: writeUuxDebt && growUuxDebt });
  const held = tabletDebt(uux.held);
  console.log(`layout-lint: checked ${checked} views, found ${held.length} issue(s).`);
  for (const f of held) {
    console.log(`  [${f.rule}] ${f.view}: ${f.detail}${f.key ? ` (key: ${f.key})` : ""}`);
  }
  // After the list, so a refused write still shows what it was refused for.
  uuxDebt(uux, held, { partial });
  process.exit(held.length > 0 ? 1 : 0);
}

/**
 * The UUX ratchet's end of a run (UUX_DEBT): with --write-uux-baseline, the baseline written from a whole run (pruned
 * to what this run found, grown only with --allow-uux-baseline-growth, every change said); then, every run, the debt
 * per rule and the entries this run cleared.
 */
function uuxDebt(result, held, { partial = false } = {}) {
  // Whether uux-spacing-rhythm looked at all: a 0 there means nothing unless its preconditions were met somewhere.
  console.log(`layout-lint: uux spacing-rhythm coverage: ${Object.entries(UUX_COVER).map(([k, n]) => `${k}=${n} views`).join(", ")}`);
  let debt = BASE_UUX ?? {};
  if (writeUuxDebt) {
    const plan = planUuxWrite(BASE_UUX, result, { grow: growUuxDebt, partial: partial ? ["a partial walk (one area alone)"] : [], missingModes: modes.filter((m) => !projectWalked.has(m)), otherHeld: held.filter((f) => !uuxFinding(f)).length });
    if (plan.refusal) {
      console.error(`layout-lint: refusing to write ${basename(UUX_DEBT)} (this run found ${result.seen.size} UUX entries, ${result.added.length} not in it): ${plan.refusal}`);
      process.exit(2);
    }
    writeFileSync(UUX_DEBT, plan.body);
    debt = JSON.parse(plan.body);
    console.log(`layout-lint: wrote ${UUX_DEBT} (${plan.pruned.length} pruned, ${plan.added.length} added)`);
    for (const e of plan.pruned) console.log(`layout-lint: uux debt pruned: ${uuxWords(e)}`);
    for (const e of plan.added) console.log(`layout-lint: uux debt ADDED (--allow-uux-baseline-growth): ${uuxWords(e)}`);
  }
  for (const line of uuxSummary(debt, result.seen)) console.log(line);
  // A partial walk opened only some views: the rest of the baseline was never looked for, so none of it is cleared.
  const cleared = writeUuxDebt || partial ? [] : result.cleared;
  if (partial) console.log("layout-lint: uux debt not judged cleared: a partial walk (one area alone) opens only some views");
  if (cleared.length) console.log(`layout-lint: uux debt cleared (${cleared.length}; prune with --write-uux-baseline): ${cleared.map(uuxWords).join("; ")}`);
  const fresh = held.filter((f) => UUX_RULES.includes(f.rule)).length;
  console.log(`layout-lint: uux findings: ${[...result.seen.values()].reduce((a, b) => a + b, 0)} held as debt, ${fresh} new (not in ${basename(UUX_DEBT)})`);
}

// A tablet finger pass's touch-target finding, as TABLET_DEBT keys it: its width, its view and its control. Null for
// any other finding (a phone's, a mouse's, another rule's).
function tabletTarget(f) {
  if (f.rule !== "touch-target") return null;
  const m = /^(.*) \[(\d+)x\d+ finger \w+\]$/.exec(f.view);
  if (!m || Number(m[2]) <= PHONE_MAX) return null;
  const control = /: the model picker is /.test(f.detail) ? "model picker" : /: an at-once step is /.test(f.detail) ? "at-once step" : f.detail.split(/[ (]/, 1)[0];
  return { width: m[2], view: m[1], control };
}

/**
 * The findings that fail the run, once the tablet target floor's known debt (TABLET_DEBT) is taken out and said. With
 * --write-tablet-baseline the baseline is pruned to what this run still found (and, with
 * --allow-tablet-baseline-growth, grown by what it found new, each entry said) and written, from a whole run only.
 */
function tabletDebt(findings) {
  const base = BASE_DEBT ?? {};
  const known = (t) => !!base[t.width]?.[t.view]?.includes(t.control);
  const seen = new Map();
  const added = new Set();
  const held = [];
  for (const f of findings) {
    const t = tabletTarget(f);
    if (!t || !(known(t) || (writeTabletDebt && growTabletDebt))) {
      held.push(f);
      continue;
    }
    const k = JSON.stringify([t.width, t.view, t.control]);
    seen.set(k, (seen.get(k) ?? 0) + 1);
    if (!known(t)) added.add(k);
  }
  let debt = base;
  if (writeTabletDebt) {
    // A whole run only: both modes walked a project, and nothing but the tablet targets this ratchet is for was held
    // (a view that did not open, or any other rule's finding, would leave its entries unseen and so pruned).
    const missing = modes.filter((m) => !projectWalked.has(m));
    const other = held.filter((f) => !tabletTarget(f));
    if (missing.length || other.length) {
      console.error(`layout-lint: refusing to write ${TABLET_DEBT.split("/").pop()}: ${[missing.length && `no project was walked in ${missing.join(", ")}`, other.length && `${other.length} other finding(s) held (a partial walk prunes what it never saw)`].filter(Boolean).join("; ")}`);
      process.exit(2);
    }
    const out = {};
    for (const k of seen.keys()) {
      const [w, v, c] = JSON.parse(k);
      ((out[w] ??= {})[v] ??= []).push(c);
    }
    const widths = Object.keys(out).sort((a, b) => a - b);
    const body = `{\n${widths.map((w) => `  ${JSON.stringify(w)}: {\n${Object.keys(out[w]).sort().map((v) => `    ${JSON.stringify(v)}: ${JSON.stringify([...new Set(out[w][v])].sort())}`).join(",\n")}\n  }`).join(",\n")}\n}\n`;
    const pruned = [];
    for (const w of Object.keys(base)) for (const v of Object.keys(base[w])) for (const c of base[w][v]) if (!seen.has(JSON.stringify([w, v, c]))) pruned.push(`${w} ${v}: ${c}`);
    writeFileSync(TABLET_DEBT, body);
    debt = JSON.parse(body);
    console.log(`layout-lint: wrote ${TABLET_DEBT} (${pruned.length} pruned, ${added.size} added)`);
    for (const p of pruned) console.log(`layout-lint: tablet target debt pruned: ${p}`);
    for (const k of [...added].sort()) {
      const [w, v, c] = JSON.parse(k);
      console.log(`layout-lint: tablet target debt ADDED (--allow-tablet-baseline-growth): ${w} ${v}: ${c}`);
    }
  }
  // The debt, every run: per width, its views and controls, and how many findings each control's entries took.
  for (const w of Object.keys(debt).sort((a, b) => a - b)) {
    const views = Object.keys(debt[w]);
    const entries = views.reduce((n, v) => n + debt[w][v].length, 0);
    const byControl = new Map();
    let found = 0;
    for (const v of views) for (const c of debt[w][v]) byControl.set(c, (byControl.get(c) ?? 0) + 1);
    for (const [k, n] of seen) if (JSON.parse(k)[0] === w) found += n;
    console.log(`layout-lint: tablet target debt at ${w} (finger, ${TABLET_DEBT.split("/").pop()}): ${views.length} views, ${entries} entries, ${found} findings this run; by control (views): ${[...byControl].sort((a, b) => b[1] - a[1] || (a[0] < b[0] ? -1 : 1)).map(([c, n]) => `${c} ${n}`).join(", ")}`);
  }
  const cleared = [];
  for (const w of Object.keys(debt)) for (const v of Object.keys(debt[w])) for (const c of debt[w][v]) if (!seen.has(JSON.stringify([w, v, c]))) cleared.push(`${w} ${v}: ${c}`);
  if (cleared.length) console.log(`layout-lint: tablet target debt cleared (${cleared.length}; prune with --write-tablet-baseline): ${cleared.join("; ")}`);
  return held;
}

// The expressions the scraping suites read out of this file by their text, for layout-lint-uux.test.mjs to hold to it.
export { AUDIT_EXPR, COPY_FLOOR, FLOORS_EXPR };
// The walk of New project's sheet, for layout-lint-uux.test.mjs to run on a sheet whose ring is gone or flat; and the
// Roles page's, for roles.test.mjs to run on a list whose rows keep an empty pal's gutter.
export { newProjectViews, rolesPage };

if (isMain)
  main().catch((err) => {
    console.error(err);
    // Said after the error, so the line under it is where the walk was, not only the last view that logged.
    console.error(failedAt());
    process.exit(2);
  });
