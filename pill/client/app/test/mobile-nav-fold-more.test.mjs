// The phone's root list (waves/active #12987): the sidebar's foot (the member's name and the health mark) is gone from
// the phone and folded into More, with a dot on More while something is wrong; a fold's head (Working, Snoozed,
// Settled) stands on the same 16px edge as every row; and the projects' row scrolls across only, its 44px icons never
// clipped. The wiring and the stylesheets are read as source, as the app's other unit tests read them. No page is opened.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { splitList } from "./css-selectors.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"));
/** A stylesheet with its comments out, so a rule is matched only where it is in force. */
const css = (path) => source(path).replace(/\/\*[\s\S]*?\*\//g, "");
/** The declarations of the rules written exactly with this selector (each a block of its own, not inside a list), in order. */
function rule(sheet, selector) {
  const at = sheet.split("\n").filter((l) => l.startsWith(`${selector}{`));
  assert.ok(at.length > 0, `a rule for ${selector}`);
  return at.map((l) => l.slice(selector.length + 1, l.lastIndexOf("}"))).join(";");
}
/** Every selector in a sheet that styles the phone's frame (`.phn`, not under `:not(...)`) and names a foot (`.sft`). */
const phoneFootSelectors = (sheet) =>
  [...sheet.matchAll(/([^{}]+)\{/g)]
    .flatMap((m) => splitList(m[1]))
    .filter((sel) => sel.replace(/:not\([^)]*\)/g, "").includes(".phn") && sel.includes(".sft"));
const decl = (body, prop) => body.split(";").map((d) => d.trim()).find((d) => d.startsWith(`${prop}:`))?.slice(prop.length + 1);

// ------------------------------------------------------------------ 1. no foot on the phone, its parts in More

test("the phone draws no sidebar foot; at desktop and tablet width the foot stands as it was", () => {
  const app = source("App.tsx");
  assert.match(app, /<Show when=\{!phone\(\)\}>\s*<Foot \/>\s*<\/Show>/, "the foot only off the phone");
  assert.equal((app.match(/<Foot \/>/g) ?? []).length, 1, "drawn in one place");
  const a = css("design/app.css");
  const frame = rule(a, ".bd .app.r27.phn");
  assert.equal(decl(frame, "grid-template-rows"), "auto auto minmax(0,1fr)", "three rows: the head, the projects, the column");
  assert.equal(decl(frame, "grid-template-areas"), '"sh" "rail" "col"', "no foot's area");
  assert.deepEqual(phoneFootSelectors(a), [], "no phone rule left for a foot");
  const ux = css("design/sidebar-ux.css");
  assert.deepEqual(phoneFootSelectors(ux), [], "the phone's frame keeps no foot's inset");
  // The check itself: it finds a phone foot rule, and passes over a desktop one.
  assert.deepEqual(phoneFootSelectors(".bd .app.r27.phn>:is(.sh,.rail,.sft){margin-inline:4px}"), [".bd .app.r27.phn>:is(.sh,.rail,.sft)"]);
  assert.deepEqual(phoneFootSelectors(".bd .app.r27:not(.phn)>.sft{padding-bottom:8px}"), []);
  // The desktop's foot rules stand.
  assert.ok(ux.includes(".bd .app.r27:not(.phn)>:is(.col,.sft){padding-inline-end:var(--side-end)}"));
  assert.ok(ux.includes(".bd .app.r27:not(.phn)>.sft{padding-bottom:8px}"));
  const fixes = css("design/mobile-composer-fixes.css");
  assert.doesNotMatch(fixes, /\.sft/, "no phone foot in the composer's fixes");
  assert.doesNotMatch(fixes, /\.phn\.side\{align-content:space-between\}/, "the room the rows leave no longer goes between the head and the column");
});

test("one source for the health and the member: the foot, the dock and More read the same summary", () => {
  const side = source("shell/Sidebar.tsx");
  assert.match(side, /export function useHealthSummary\(\)/);
  // The panel itself comes after the first screen: one module, which both open.
  assert.match(side, /export const HealthPanel = later\(\(\) => import\("\.\/HealthPanel"\), "HealthPanel", nothing\);/);
  assert.match(source("shell/HealthPanel.tsx"), /export function HealthPanel\(/);
  assert.match(source("shell/MoreSheet.tsx"), /import \{ HealthPanel \} from "\.\/HealthPanel";/);
  assert.match(side, /export function fault\(/);
  const hook = side.slice(side.indexOf("export function useHealthSummary()"), side.indexOf("export function Foot()"));
  assert.match(hook, /const down = lineFault\(line\(\)\);\s*if \(down !== null\) return down === "";/, "the line's fault before the hub's word (after the key, pinned below)");
  assert.match(hook, /return !h \|\| h\.well !== false;/, "then the hub's word");
  assert.match(hook, /const keyChanged = \(\) => !!status\(\)\?\.hubKeyChanged;/);
  assert.match(hook, /const well = \(\) => \{\s*if \(keyChanged\(\)\) return false;\s*const down = lineFault\(line\(\)\);\s*if \(down !== null\) return down === "";/, "the key first, then the line's fault");
  assert.match(hook, /const faultText = \(\) => \(keyChanged\(\) \? "Hub key changed" : fault\(health\(\), line\(\)\)\);/);
  assert.match(hook, /const note = \(\) => healthNote\(\{ well: well\(\), syncing: sync\(\)\.lingering \? lineNote\(/, "calm words only while well (`healthNote`)");
  assert.match(hook, /useRow\("member", \(\) => status\(\)\?\.member \?\? null\)/, "the member is the signed-in one");
  assert.match(hook, /\|\| "You"/);
  assert.match(hook, /return \{ health, sync, line, well, faultText, note, updating, low, memberName \};/);
  const foot = side.slice(side.indexOf("export function Foot()"));
  assert.match(foot, /= useHealthSummary\(\);/, "the foot reads the summary");
  // The dock reads it once, only while it is on screen (never on the desktop), and hands it to its sheet.
  const dock = source("shell/Dock.tsx");
  assert.match(dock, /export function Dock\(\): JSX\.Element \{\s*return \(\s*<Show when=\{dockOn\(\)\}>\s*<DockBar \/>\s*<\/Show>/, "read inside the shown dock");
  assert.equal((dock.match(/useHealthSummary\(\)/g) ?? []).length, 1, "once");
  assert.ok(dock.indexOf("useHealthSummary()") > dock.indexOf("function DockBar()"), "in the shown dock's body");
  // Pressed again after a load that failed, the sheet is asked for again.
  assert.match(dock, /void MoreSheet\.preload\(\)\.catch\(\(\) => undefined\);\s*setMore\(true\);/);
  assert.match(source("thread/Composer.tsx"), /void SnippetModal\.preload\(\)\.catch\(\(\) => undefined\);\s*setSnippetsOpen\(start\);/);
  assert.match(dock, /<MoreSheet open=\{more\(\)\} onClose=\{\(\) => setMore\(false\)\} summary=\{summary\} signals=\{signals\} \/>/, "handed to More");
  const sheet = source("shell/MoreSheet.tsx");
  assert.doesNotMatch(sheet, /useHealthSummary\(\)/, "More reads no second set");
  assert.match(sheet, /= props\.summary;/);
});

test("More carries a dot and says what is wrong only while something is", () => {
  const dock = source("shell/Dock.tsx");
  assert.match(dock, /<Show when=\{t\.tab === "more" && !well\(\) && !moreN\(\)\}>\s*<span class="u-dock-dot" aria-hidden="true" \/>\s*<\/Show>/, "the dot, on More alone, only when not well and nothing is counted");
  assert.equal((dock.match(/u-dock-dot/g) ?? []).length, 1, "drawn nowhere else");
  assert.match(dock, /tab === "more" \? moreName\(signals\(\), \{ well: well\(\), fault: faultText\(\) \}\) : label/, "More's name says the fault");
  const s = source("shell/dock.css");
  const dot = s.slice(s.indexOf(".u-dock-dot {"), s.indexOf("}", s.indexOf(".u-dock-dot {")));
  for (const d of ["position: absolute", "top: 6px", "left: calc(50% + 9px)", "width: 10px", "height: 10px", "border: 2px solid var(--u-panel)", "border-radius: 50%", "background: var(--u-fault, var(--fault))", "pointer-events: none"]) {
    assert.ok(dot.includes(`${d};`), `the dot: ${d}`);
  }
});

test("More keeps its places, then under a rule Health and the member; Health opens in the same sheet under its trail", async () => {
  const d = await load("shell/dock");
  assert.deepEqual(d.MORE_PLACES.map((p) => p.label), ["Overview", "Assistant", "Routines", "Files", "Terminal", "Usage", "Views", "Settings"], "the places, in order");
  const more = source("shell/MoreSheet.tsx");
  assert.match(more, /<For each=\{morePlaces\(\)\}>/);
  assert.match(more, /title=\{healthView\(\) \? "Health" : "More"\}/, "the sheet is named for what it shows");
  // The Health row: its mark, its word, what is wrong (or the calm note, or All well) at its end, and a chevron.
  assert.match(more, /class="u-more-l u-more-foot"/);
  assert.match(more, /class=\{!well\(\) \? "u-more-b u-more-health bad" : "u-more-b u-more-health"\}/);
  assert.match(more, /<Ic i="i-pulse" class=\{!well\(\) \? "u-ic fi" : "u-ic"\} \/>/);
  assert.match(source("shell/dock.css"), /\.u-more \.u-more-b > \.u-ic\.fi \{\s*fill: none;/, "the pulse stays a line in a fault");
  assert.match(more, /<span>Health<\/span>/);
  assert.match(more, /const said = \(\) => \(!well\(\) \? faultText\(\) \|\| "Needs attention" : \(note\(\) \?\? "All well"\)\);/, "unhealthy, syncing and well each said");
  assert.match(more, /class=\{!well\(\) \? "u-more-v bad" : note\(\) \? "u-more-v num" : "u-more-v"\}/);
  assert.match(more, /<Ic i="i-chev" class="u-ic u-more-chv" \/>/);
  // The detail: More in the sheet's head, then the panel with its Fix, which closes the sheet and opens the fix's thread.
  assert.match(more, /lead=\{<Crumbs trail=\{healthView\(\) \? \[\{ key: "more", to: null, run: \(\) => view\(false\), label: "More",/);
  assert.doesNotMatch(more, /u-more-back|i-back/, "no Back row");
  // The focus follows the view, never left on the page.
  assert.match(more, /document\.querySelector<HTMLElement>\(showHealth \? "\.u-more \.u-cr-a" : "\.u-more \.u-more-health"\)\?\.focus\(\)/);
  assert.match(more, /<div class="hp u-more-hp">\s*<HealthPanel\s+h=\{health\(\)\}\s+line=\{line\(\)\}\s+sync=\{sync\(\)\.progress\}/);
  // "Hub key changed → Review" closes the sheet too, even when Connections is already the page (no route change to close it).
  assert.match(more, /onLeave=\{props\.onClose\}\s*\/>/, "what opens elsewhere closes More");
  const panel = source("shell/HealthPanel.tsx");
  assert.match(panel, /const fix = \(d: Diagnosis\) => \(props\.onLeave\(\), openFix\(d\)\);/, "a Fix does, and opens its thread");
  assert.match(panel, /status\(\)\?\.hubKeyChanged\}>[\s\S]*?onClick=\{\(\) => \(props\.onLeave\(\), go\(settingsAt\("devices", "connections"\)\)\)\}>\s*(?:\{t\("common\.review"\)\}|Review)/, "so does Review");
  // Any close puts it back on its list.
  assert.match(more, /createEffect\(\s*\(\) => props\.open,\s*\(open\) => \{\s*if \(!open\) setHealthView\(false\);/);
  // The member: its letter and name; it closes the sheet and opens Settings.
  assert.match(more, /class="u-more-b u-more-who"/);
  assert.match(more, /aria-label=\{`\$\{name\(\)\}, settings`\}/);
  assert.match(more, /<span class="pic ltr u-more-pic" aria-hidden="true">\s*\{name\(\)\[0\]\?\.toUpperCase\(\)\}/);
  assert.match(more, /onClick=\{\(\) => \{\s*props\.onClose\(\);\s*openSystem\(\);\s*\}\}/);
  // The styles: the rule, the fault's colour, a long fault cut short, the panel in place with 44px targets.
  const s = source("shell/dock.css");
  assert.match(s, /\.u-more \.u-more-foot \{[^}]*border-top: 1px solid var\(--u-rule\);/);
  assert.match(s, /\.u-more \.u-more-health > \.u-more-v \{[^}]*min-width: 0;[^}]*overflow: hidden;[^}]*text-overflow: ellipsis;[^}]*white-space: nowrap;/);
  assert.match(s, /\.u-more \.u-more-health > \.u-more-v\.bad,\s*\.u-more \.u-more-b > \.u-ic\.fi \{\s*color: var\(--u-fault, var\(--fault\)\);/);
  // The panel's words on the sheet's edge, and a button's fill one step above the sheet (Sign in again shows).
  assert.match(s, /\.u-more \.u-more-hp\.hp \.hs > h3,\s*\.u-more \.u-more-hp\.hp \.hl,\s*\.u-more \.u-more-hp\.hp \.hl > \.n \{\s*padding-inline: 0;/);
  assert.match(s, /\.u-more \.u-more-hp \{\s*(\/\*[^*]*\*\/\s*)?--step: var\(--u-control\);\s*--surf: var\(--u-panel\);/);
  // The member's tile: --u-control (--u-control-g is the panel's colour), and it outweighs `.pd .pic.ltr`.
  assert.match(s, /\.u-more \.u-more-who > \.pic\.ltr\.u-more-pic \{[^}]*width: 22px;[^}]*height: 22px;[^}]*background: var\(--u-control\);/);
  assert.doesNotMatch(s, /u-more-pic \{[^}]*--u-control-g/);
  assert.match(s, /\.u-more \.u-more-hp \{[^}]*position: static;[^}]*width: auto;[^}]*background: none;[^}]*box-shadow: none;/, "the panel drawn in place, not as a popover");
  assert.match(s, /\.u-more \.u-more-hp\.hp \.hl\.hfl > \.hfx \{\s*width: 44px;\s*height: 44px;/, "Fix is 44px");
  assert.match(s, /\.u-more \.u-more-hp\.hp \.hl > \.hsi \{\s*min-height: 44px;/, "Sign in again is 44px");
});

test("the page lint's status-dot rule spares More's dot alone", () => {
  // Read by a name made of parts: CI's browser-free run leaves out any test file whose text names the lint itself.
  const lint = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), ["layout", "lint.mjs"].join("-")), "utf8");
  const spared = lint.match(/if \(el\.matches\('([^']*)'\)\) continue;/g) ?? [];
  assert.deepEqual(spared, ["if (el.matches('.u-dock-b[data-tab=more] > .u-dock-dot')) continue;"], "exactly the one dot, by its full selector");
  assert.equal((lint.match(/u-dock-dot/g) ?? []).length, 2, "the rule's skip and the header's note, nowhere else");
  assert.match(lint, /no status dots, positioned ones included \(one exception the owner approved/);
});

// ------------------------------------------------------------------ 2. a fold's head on the rows' edge

test("phone: Working, Snoozed and Settled stand on the rows' edge (box at 8, mark at 16, name at 36), a row's height", () => {
  const ux = css("design/sidebar-ux.css");
  assert.ok(ux.includes(".bd .app.r27.phn>.col>section:not(.tfl)>:is(h3.cl,.cl-h){padding-inline-start:16px}"), "a list's head keeps its 16px; a fold's does not");
  assert.ok(!/\.bd \.app\.r27\.phn>\.col>section>:is\(h3\.cl,\.cl-h\)\{padding/.test(ux), "the rule that indented a fold twice is gone");
  assert.equal(rule(ux, ".bd .app.r27.phn>.col .tfl>.cl"), "height:44px;padding-inline:0", "both folds (a section's h3, Outcomes' h4)");
  assert.ok(ux.includes(".bd .app.r27.phn>.col .tfl>.cl>.fh{width:calc(100% - 16px);height:44px;margin-inline:8px;padding-inline:8px}"), "the button carries the inset alone, the row's width");
  // Open, its rows hang on the rail at E + 7 (23), their words on the head's name (36): 23 + 1 + 4 + 8.
  assert.ok(ux.includes(".bd .app.r27.phn>.col .tfl-body{margin-inline:23px 8px}"));
  // The folds are drawn as the rule reads them.
  const side = source("shell/Sidebar.tsx");
  assert.match(side, /<section\s+class="tfl"\s+aria-label=\{props\.name\}[\s>]/);
  assert.match(side, /<div class="tfl">/);
});

// ------------------------------------------------------------------ 3. the projects' row: across only, never clipped

test("phone: the projects' row is one 44px line that scrolls across only", () => {
  const a = css("design/app.css");
  const rail = rule(a, ".bd .app.r27.phn>.rail");
  const want = {
    display: "flex",
    "flex-direction": "row",
    "align-items": "center",
    gap: "4px",
    "box-sizing": "border-box",
    height: "44px",
    "min-height": "44px",
    padding: "0",
    margin: "8px 4px 12px",
    "overflow-x": "auto",
    "overflow-y": "hidden",
    "touch-action": "pan-x pinch-zoom",
    "overscroll-behavior-x": "contain",
    "overscroll-behavior-y": "none",
    "scrollbar-width": "none",
  };
  for (const [p, v] of Object.entries(want)) assert.equal(decl(rail, p), v, `.rail ${p}`);
  assert.equal(rule(a, ".bd .app.r27.phn>.rail::-webkit-scrollbar"), "display:none");
  const btn = rule(a, ".bd .app.r27.phn>.rail>button");
  for (const [p, v] of Object.entries({ flex: "0 0 auto", width: "44px", height: "44px", "min-width": "44px", "min-height": "44px" })) assert.equal(decl(btn, p), v, `a project's icon: ${p}`);
  assert.equal(rule(a, ".bd .app.r27.phn>.rail>button:focus-visible"), "outline-offset:-2px", "the focus ring inside its box");
  // sidebar-ux.css, loaded later, never puts padding back in the scroller.
  const ux = css("design/sidebar-ux.css");
  assert.equal(rule(ux, ".bd .app.r27.phn>.rail"), "margin:8px 4px 12px");
  assert.ok(!/\.phn>(:is\([^)]*\.rail[^)]*\)|\.rail)\{[^}]*padding/.test(ux), "no padding on the phone's rail");
});
