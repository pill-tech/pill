// Unified UX Stage 3, wave U1-B1 (UNIFIED_SPEC section 9: Settings 1, Assistant 2's addresses, and the audited Stage 2
// residuals), read from the files themselves with no page and no hub. Settings is a place and no window (section 1.5,
// R12; 7.12, "The place"): the router reads its addresses, the app's frame draws the page, the sidebar's body is the
// list of areas on the desktop, every way in opens an address, and the modal window with its tab column is gone. The
// sibling files `uux-stage3-u1-b1-models`, `-search` and `-sidebar` cover Settings 7b/17, S7, S8 and S9.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => readFileSync(resolve(SRC, path), "utf8");
const settings = source("settings/Settings.tsx");
const app = source("App.tsx");
const form = source("settings/Form.tsx");
const parts = source("settings/DetailParts.tsx");
const memory = source("settings/Memory.tsx");
const css = source("design/settings2.css");

/** A function's source, from its declaration to the next one at the file's top level. */
function fn(src, name) {
  const at = src.search(new RegExp(`\\n(?:export )?function ${name}\\(`));
  assert.ok(at >= 0, name);
  const next = src.slice(at + 1).search(/\n(?:export )?(?:function|const|let|interface|type) /);
  return next < 0 ? src.slice(at) : src.slice(at, at + 1 + next);
}

/** `route.ts` with what it reads of the page stood in for. */
async function loadRoute() {
  const g = globalThis;
  const keep = { location: g.location, window: g.window, history: g.history };
  g.location = { hash: "" };
  g.history = { state: null, replaceState() {}, pushState() {}, back() {}, go() {} };
  g.window = { matchMedia: () => ({ matches: false, addEventListener() {} }), addEventListener() {} };
  try {
    return await load("route", { "./sync": "const the = () => ({ view() {} }); const warm = () => {};" });
  } finally {
    Object.assign(g, keep);
  }
}

// ------------------------------------------------------------ the router

test("Assistant 2's addresses: one grammar, the spec's, under Channels; the older ones are moved onto it (P2-3)", async () => {
  const { parseHash, hashOf } = await loadRoute();
  const L = (sel) => ({ project: null, screen: { kind: "assistant", tab: "lines", ...(sel ? { sel } : {}) } });
  const cases = [
    ["#/assistant/lines/plugins/attach", L("plugins/attach")],
    ["#/assistant/lines/plugins/create", L("plugins/create")],
    ["#/assistant/lines/plugins/plg_1", L("plugins/plg_1")],
    ["#/assistant/lines/plugins/a%2Fb", L("plugins/a/b")],
    ["#/assistant/lines/setup/imsg-1", L("setup/imsg-1")],
  ];
  for (const [hash, place] of cases) {
    assert.deepEqual(parseHash(hash), place, hash);
    assert.equal(hashOf(place), hash, `${hash} written back`);
  }
  // The plugins' list is the Channels tab itself.
  assert.deepEqual(parseHash("#/assistant/lines/plugins"), L());
  // The older addresses land on the spec's.
  assert.deepEqual(parseHash("#/assistant/plugins"), L());
  assert.deepEqual(parseHash("#/assistant/plugins/attach"), L("plugins/attach"));
  assert.deepEqual(parseHash("#/assistant/plugins/plg_1"), L("plugins/plg_1"));
  assert.equal(hashOf(parseHash("#/assistant/plugins/plg_1")), "#/assistant/lines/plugins/plg_1");
  assert.match(source("route.ts"), /\/\^#\\\/\?assistant\\\/plugins\(\\\/\|\$\)\/\.test\(location\.hash\)/, "the older address is written over");
  // The tabs and their one-part pages are untouched.
  assert.deepEqual(parseHash("#/assistant/lines/add"), { project: null, screen: { kind: "assistant", tab: "lines", add: true } });
  assert.deepEqual(parseHash("#/assistant/approved/ctc_1"), { project: null, screen: { kind: "assistant", tab: "approved", sel: "ctc_1" } });
  assert.deepEqual(parseHash("#/assistant/lines/plugin:plg_1"), L("plugin:plg_1"), "U4-A's one-part form still reads");
  // A page under Channels is never a root (shell/dock.ts).
  const { isRoot } = await load("shell/dock");
  assert.equal(isRoot(parseHash("#/assistant/lines/plugins/plg_1")), false);
  assert.equal(isRoot(parseHash("#/assistant/lines/setup/imsg-1")), false);
  assert.equal(isRoot({ project: null, screen: { kind: "assistant", plugins: { id: "x" } } }), false);
  assert.equal(isRoot(parseHash("#/assistant")), true);
});

test("Settings 1: a tab of the retired window, by its name or an older one, opens its address (7.12, Ways in)", async () => {
  const { settingsOfTab, hashOf, isTabName } = await loadRoute();
  const to = (tab) => hashOf(settingsOfTab(tab));
  assert.equal(to("Accounts"), "#/settings/models");
  assert.equal(to("Harnesses"), "#/settings/models");
  assert.equal(to("Usage"), "#/settings/models/prices");
  assert.equal(to("Channels"), "#/assistant/lines");
  assert.equal(to("Assistant"), "#/assistant/lines");
  for (const t of ["Connections", "Git", "Integrations"]) assert.equal(to(t), "#/settings/integrations", t);
  for (const t of ["Read aloud", "Dictation"]) assert.equal(to(t), "#/settings/voice", t);
  for (const [t, a] of [["Memory", "memory"], ["Places", "places"], ["Devices", "devices"]]) assert.equal(to(t), `#/settings/${a}`, t);
  for (const t of ["Roles", "Rules", "Compartments", "System"]) assert.equal(to(t), "#/settings/general", t);
  assert.equal(to("Nothing knows this"), "#/settings");
  assert.equal(isTabName("Harnesses"), true);
  assert.equal(isTabName("general"), false, "an area's own address part is no tab's name");
});

test("Settings 1: a project's shipped settings, and Settings with no project, are their pages now", async () => {
  const { parseHash, hashOf, moved } = await loadRoute();
  const S = (screen) => ({ project: null, screen: { kind: "settings-page", ...screen } });
  for (const tab of ["", "/Project", "/Places"]) assert.deepEqual(parseHash(`#/p/prj_a/settings${tab}`), S({ area: "projects", path: ["prj_a"] }), tab);
  assert.deepEqual(parseHash("#/p/prj_a/settings/Roles"), { project: "prj_a", screen: { kind: "roles" } }, "Roles still leads to the Roles page");
  // A caller that still asks for the old screens (NewProject's `{ kind: "settings" }`) lands on the page.
  assert.deepEqual(moved({ project: "prj_b", screen: { kind: "settings" } }), S({ area: "projects", path: ["prj_b"] }));
  assert.deepEqual(moved({ project: null, screen: { kind: "settings" } }), S({}));
  assert.deepEqual(moved({ project: null, screen: { kind: "settings", part: "Dictation" } }), S({ area: "voice" }));
  assert.equal(hashOf(parseHash("#/settings/Places")), "#/settings/places");
  // The old address is written over with the one it moved to.
  const route = source("route.ts");
  assert.match(route, /\/\^#\\\/\?p\\\/\[\^\/\]\+\\\/\(files\|settings\)\(\\\/\|\$\)\/\.test\(location\.hash\)/);
  assert.match(route, /\|\| tabNamed\(location\.hash\) \|\| retiredNamed\(location\.hash\);\s*if \(!old\) return;/);
  // An address part that is a name of Object's own is no tab (Review 1 minor).
  for (const part of ["constructor", "toString", "__proto__", "hasOwnProperty"]) {
    const { project, screen } = parseHash(`#/settings/${part}`);
    assert.deepEqual({ project, screen }, S({ path: [part], unknown: true }), part);
  }
});

// ------------------------------------------------------------ the place, mounted

test("Settings 1: the window, its tab column, its search and its project page are retired; nothing opens a window", () => {
  for (const gone of ["export function SystemSettings(", "function SettingsSearch(", "function HarnessesPart(", "function AssistantPart(", "export function ProjectSettings(", "<Dialog", "systemOpen", "SYSTEM_TABS.filter"])
    assert.ok(!settings.includes(gone), gone);
  assert.ok(!/\.sysw|\.sss\{/.test(css), "the window's and its search's rules went with them");
  assert.ok(!app.includes("<SystemSettings"), "the frame mounts no window");
  assert.match(app, /<Match when=\{shown\(\)\.kind === "settings-page"\}>\s*<SettingsPlace \/>/);
  assert.match(app, /<SettingsHost \/>/);
  // Every way in that still names a tab opens the tab's address.
  const sys = fn(settings, "openSystem");
  assert.match(sys, /if \(account && \(tab === "Harnesses" \|\| part === "Accounts"\)\) return go\(settingsAt\("models", "provider", account\)\);/);
  assert.match(sys, /go\(settingsOfTab\(part\)\);/);
  assert.match(settings, /onDictationSetup\(\(\) => go\(settingsAt\("voice", "transcription"\)\)\);/);
  assert.match(settings, /onOpenProviders\(\(\) => go\(settingsAt\("models"\)\)\);/);
  assert.match(fn(settings, "signInLinks"), /go\(settingsAt\("models", "provider", decodeURIComponent\(/);
  // A sign-in link opens the account's page, unless the member is where it goes on already (`signInLinkStays`).
  assert.match(fn(settings, "listenForSignIns"), /if \(!signInLinkStays\(screen\.kind, settingsPath\(screen\), l\.account, accounts\)\) go\(settingsAt\("models", "provider", l\.account\)\);/);
  // The shell's own ways in.
  assert.ok(!/openSystem/.test(source("shell/Sidebar.tsx")) && !/openSystem/.test(source("search/Search.tsx")));
});

test("Settings 1: the areas are made once, with the whole record; U5-C's areas fill their slots", () => {
  // P2-2: made on first use, then the one object, so an area that imports the shell back is never read while it loads.
  assert.match(settings, /let slots: Record<string, AreaDef> \| undefined;/);
  assert.match(settings, /export const settingsAreaSlots = \(\): Record<string, AreaDef> => \(slots \?\?= \{/);
  assert.ok(!/SETTINGS_AREA_SLOTS/.test(settings));
  const slots = settings.slice(settings.indexOf("export const settingsAreaSlots"), settings.indexOf("export function SettingsSide"));
  for (const a of ["models", "voice", "devices"]) assert.match(slots, new RegExp(`\\n  ${a}: \\{`), a);
  // Lockstep: U5-C's own areas, never the window's shipped parts.
  for (const a of ["places", "integrations", "updates", "skills"]) assert.match(slots, new RegExp(`\\n  ${a}: ${a}Area,`), a);
  assert.doesNotMatch(settings, /SHIPPED_PAGE|leaveNot|<SystemPlaces|<GitPart|<UpdatesSection|<IntegrationsPart/);
  assert.match(slots, /up: modelsUp/);
  // The page and the list are each given the one object and the whole record (#10284 note 7).
  assert.match(fn(settings, "SettingsPlace"), /<SettingsAt path=\{path\(\)\} go=\{goTo\} leave=\{leaveSettings\} areas=\{settingsAreaSlots\(\)\} settings=\{list\(\) \?\? \[\]\} routed \/>/);
  assert.match(fn(settings, "SettingsSide"), /areas=\{settingsAreaSlots\(\)\} settings=\{list\(\) \?\? \[\]\}/);
  // An area no slot fills is not listed and is not searched.
  assert.match(fn(settings, "SettingsAreaList"), /SETTINGS_AREAS\.filter\(\(a\) => a\.group === group && shownArea\(defs\(\)\[a\.id\]\)\)/);
  assert.match(fn(settings, "settingsFinds"), /if \(!shownArea\(defs\[a\.id\]\)\) continue;/);
});

test("Settings 1: a project's page is a page of the place, New project's old address opens the sheet; Back goes where it was opened from, else the list", () => {
  const place = fn(settings, "SettingsPlace");
  // The old page's address is kept as a way in: written over with Settings' own, then the sheet opens over it.
  assert.doesNotMatch(settings, /NewProjectPage/, "the page is gone");
  assert.match(place, /const adding = \(\) => path\(\)\[0\] === "projects" && path\(\)\[1\] === "add" && path\(\)\.length === 2;/);
  // Back's words say where it goes (#31374); on a desktop only with the sidebar folded away (`wideBack`, #38479).
  assert.match(place, /<ProjectPage project=\{r\(\)\} settings=\{projectSettings\(\)\} back=\{back\} backLabel=\{backWhere\(\)\} deskBack=\{wideBack\(\)\} onArchived=\{\(\) => go\(settingsAt\(\), \{ replace: true \}\)\} \/>/);
  // Keyed on the project, never on its row: a row's update (a new object) never draws the page again.
  assert.match(place, /const row = createMemo\(\(\) => \(path\(\)\.length === 2 \? m\.projects\(\)\.find\(\(p\) => p\.id === id\) : undefined\)\);\s*return \(\s*<Show when=\{row\(\)\} fallback=\{<NotFoundPage \/>\}>/);
  assert.match(place, /const back = \(\) => void goBack\(settingsAt\(\)\);/, "the app's one Back: where it was opened from, else the list");
  assert.match(place, /const backWhere = \(\) => placeLabel\(shownPreviousPlace\(\) \?\? settingsAt\(\), liveNames\);/);
  assert.match(place, /<Show when=\{!adding\(\)\}>\s*<NotFoundPage \/>\s*<\/Show>/);
  // The way out (#31374 Step 4): the Settings pages walked through stepped back over at once when the screen before them
  // is the last address outside Settings, else that address (or Home) written over the page: never a ping-pong.
  assert.match(fn(settings, "leaveSettings"), /closeTo\(leaveTarget\(\), inSettings\);/);
  assert.match(fn(settings, "SettingsHost"), /if \(p\.screen\.kind !== "settings-page"\) outside = p;/);
});

test("U5-A R10: after a change of page the focus is on the page's name unless the page or the list still has it", () => {
  const at = fn(settings, "SettingsAt");
  assert.match(at, /const pagePath = createMemo\(\(\) => props\.path\.join\("\/"\)\);[\s\S]*?onCleanup\(\(\) => \{[\s\S]*?if \(shownPath === was && !document\.querySelector\("\.us-page:not\(\.us-root\)"\)\) shownPath = null;[\s\S]*?\}\);\s*createEffect\(\s*pagePath,/, "a frame gone with Settings left forgets its page; one drawn again in its place keeps it");
  assert.match(at, /on\.closest\("\.us-side"\)\) return;/, "a row of the list of areas pressed keeps the keyboard, before any opener");
  assert.match(at, /page\?\.contains\(on\) && !\(waitFor && onBar\(on\)\)\) return;/, "focus already on the page keeps it, unless Back waits for its opener");
  assert.match(at, /if \(up && free && tryOpener\(\)\) return;/, "the opener never takes the keyboard from a control the member moved it to");
  assert.match(at, /heading\.focus\(\{ preventScroll: true \}\);/);
  assert.match(at, /titleRef=\{\(el\) => \(heading = el\)\}/);
});

test("Settings 3: a find opens its page and brings its row into view a moment", () => {
  const list = fn(settings, "SettingsAreaList");
  assert.match(list, /if \(f\.name !== AREA_NAME\.get\(area\)\) reveal\(f\.name, area === "projects" \? "\.pjp" : "\.us-page", \{ or: f\.or, focus: !!f\.adv \}\);/);
  assert.match(css, /\[data-found\]\{/);
});

// ------------------------------------------------------------ U5-A residuals

test("U5-A R1: the count's field keeps the kit's type on the phone; the file ends without a blank line", () => {
  const phone = css.match(/html\[data-u-at="phone"\] \.us-step > \.us-step-n \{([^}]*)\}/);
  assert.ok(phone, "the phone's own rule");
  assert.ok(!/font\s*:/.test(phone[1]), "no font on the phone: the kit's own type wins");
  assert.match(phone[1], /width: calc\(5ch \+ 4px\);\s*min-width: 44px;\s*height: 44px;\s*margin-block: -4px;\s*padding: 0;/, "a finger's 44, the box reaching over the pill's clear border (#26945)");
  assert.match(css, /@supports \(field-sizing: content\) \{\s*html\[data-u-at="phone"\] \.us-step > \.us-step-n \{\s*width: auto;\s*max-width: 7ch;/, "as wide as what it holds: room for five digits (a job count of 10000)");
  assert.ok(!/\.us-step > \.us-step-n,\s*html/.test(css), "the two selectors are apart");
  assert.ok(css.endsWith("}\n") && !css.endsWith("\n\n"));
});

test("U5-A R2: a source's page opened by its address names itself before Memory's page was drawn", () => {
  assert.match(memory, /const sourcesNow = \(\) => \(sourcesRead \?\?= runWithOwner\(null, \(\) => createRoot\(\(\) => useRowsLoaded\("source", /);
  const title = fn(memory, "sourceTitle");
  assert.match(title, /return listed\.loaded\(\) \? "Not found" : "";/, "Not found only once the list is read");
  assert.match(fn(memory, "memoryTitle"), /return sourceTitle\(path\[1\] \?\? ""\);/);
});

test("U5-A R9: a long choice, some of a list and a table keep their rows by key", () => {
  const long = fn(form, "LLongChoice");
  const subset = fn(form, "LSubset");
  assert.match(long, /<For each=\{hits\(\)\} keyed=\{\(o\) => o\.value\}>/);
  assert.match(subset, /<For each=\{hits\(\)\} keyed=\{\(o\) => o\.value\}>/);
  const table = fn(parts, "LTable");
  assert.equal((table.match(/<For each=\{props\.rows\} keyed=\{\(r\) => r\.key\}>/g) ?? []).length, 2, "the phone's rows and the desktop's table");
  assert.ok(!/<For each=\{props\.rows\}>/.test(table));
});

test("U5-A R11: a text row draws its help mark, as a row of its own control; a key is hidden from Bitwarden too", () => {
  const text = fn(form, "LText");
  assert.match(text, /"data-bwignore": key\(\) \? "true" : undefined,/);
  assert.match(text, /<Show\s+when=\{props\.help\}/);
  assert.match(text, /<div class="us-row us-press" onClick=/);
  assert.match(text, /<LWords name=\{props\.name\} line=\{[^}]*\} help=\{props\.help\} \/>/);
  assert.match(text, /<button type="button" class="u-ib us-row-go" aria-label=\{props\.name\} aria-haspopup="dialog"/);
});

test("U5-A R12: an emptied count, or one that holds no number, puts back what is saved and sends nothing", async () => {
  const count = fn(form, "LCount");
  assert.match(count, /if \(!Number\.isFinite\(n\)\) return void \(el && \(el\.value = String\(props\.value\)\)\);/);
  assert.match(count, /set\(e\.currentTarget\.value\.trim\(\) \? Number\(e\.currentTarget\.value\) : NaN, e\.currentTarget\)/);
  // The rule itself, run.
  const body = count.slice(count.indexOf("const set = "), count.indexOf("return (", count.indexOf("const set = ")));
  const make = new Function("props", `${body.replace(/\(n: number, el\?: HTMLInputElement\)/, "(n, el)")}; return set;`);
  const sent = [];
  const props = { value: 5, min: 1, max: 99, onChange: (n) => sent.push(n) };
  const set = make(props);
  const el = { value: "" };
  set(NaN, el);
  assert.deepEqual(sent, [], "nothing sent");
  assert.equal(el.value, "5", "the saved value is back");
  set(Number("abc"), el);
  assert.deepEqual(sent, []);
  set(250, el);
  assert.deepEqual(sent, [99], "a number past the most is the most");
});

// ------------------------------------------------------------ U1-Nav: one owner for the dock's room

test("U1-Nav Stage 3 note: the dock is the one writer of html[data-u-dock]; a flow's foot is counted, never written", () => {
  const dock = source("shell/Dock.tsx");
  const foot = source("kit/PhoneFoot.tsx");
  assert.ok(!/dataset\.uDock/.test(foot), "the foot never writes the page's root");
  assert.match(foot, /setUp\(\(n\) => n \+ 1\);\s*return \(\) => void setUp\(\(n\) => Math\.max\(0, n - 1\)\);/);
  assert.match(dock, /import \{ dockOn \} from "\.\/dockOn";/);
  assert.match(dock, /export \{ dockOn \};/);
  assert.match(source("shell/dockOn.ts"), /export const dockSettled = \(\): boolean => phone\(\) && !isPopoutWindow\(\) && dockState\(place\(\), phone\(\) && drawer\(\)\)\.shown && footsUp\(\) === 0;/);
  assert.match(source("shell/dockOn.ts"), /export const dockOn = \(\): boolean => dockSettled\(\) \|\| \(phone\(\) && swipePeeking\(\)\);/, "drawn under a swipe back's peek too, whatever foot the finger is leaving");
  const writers = ["shell/Dock.tsx", "kit/PhoneFoot.tsx", "App.tsx", "kit/frame.ts", "kit/Toast.tsx"].filter((f) => /dataset\.uDock\s*=/.test(source(f)));
  assert.deepEqual(writers, ["shell/Dock.tsx"]);
});

// ------------------------------------------------------------ Review 1 (#10633) and the audit (#10650)

test("P1-1: every lazy root in Settings is owned by no one, never by the computation that reads it first", () => {
  const dir = resolve(SRC, "settings");
  const files = readdirSync(dir).filter((f) => /\.tsx?$/.test(f));
  const bare = [];
  for (const f of files) {
    const src = readFileSync(resolve(dir, f), "utf8").replace(/\/\/.*$/gm, "").replace(/\/\*[\s\S]*?\*\//g, "");
    for (const m of src.matchAll(/createRoot\(/g)) {
      const before = src.slice(Math.max(0, m.index - 40), m.index);
      if (!/runWithOwner\(null, \(\) =>\s*$/.test(before)) bare.push(`${f}:${src.slice(0, m.index).split("\n").length}`);
    }
  }
  assert.deepEqual(bare, [], "a bare createRoot belongs to whoever reads it first and dies with it");
  for (const [f, n] of [["Memory.tsx", 2], ["Dictation.tsx", 1], ["Harnesses.tsx", 1], ["Devices.tsx", 1]])
    assert.equal((source(`settings/${f}`).match(/runWithOwner\(null, \(\) =>\s*createRoot\(/g) ?? []).length, n, f);
});

test("P1-2: a change of address puts away an item a shipped part opened in place", () => {
  assert.match(fn(settings, "SettingsHost"), /const placeHash = createMemo\(\(\) => hashOf\(place\(\)\)\);\s*createEffect\(placeHash, \(\) => closeDetail\(\)\);/);
  assert.match(settings, /import \{ closeDetail \} from "\.\/detail";/);
});

test("P1-3(a): asked for no tab, Settings opens the place itself (the phone's list of areas)", async () => {
  assert.match(fn(settings, "openSystem"), /export function openSystem\(part\?: string,[\s\S]*if \(!part\) return go\(settingsAt\(\)\);/);
  assert.match(source("shell/MoreSheet.tsx"), /return openSystem\(\);/);
  assert.match(source("shell/dock.ts"), /"Settings" opens the place, `#\/settings`/);
});

test("P2-4: a find on a page drawn with the kit's rows reaches its row", () => {
  const reveal = fn(source("settings/reveal.ts"), "look");
  assert.equal((reveal.match(/\.us-row-n,\.u-row-n/g) ?? []).length, 2);
});

test("Review 1 minor: the window's dead parts and imports are gone", () => {
  for (const gone of ["function Field(", "function Line(", "function Card(", "Switch as Toggle", " NavRow ", " Pg,", " Titled,"]) assert.ok(!settings.includes(gone), gone);
});
