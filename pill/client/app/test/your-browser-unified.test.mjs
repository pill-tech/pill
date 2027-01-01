// Your Browser: every Chromium browser found on a machine, and Dia folded in as one of its browsers (wiki
// `architecture/integrations/your-browser-and-dia-unification`, itm_01MAED3K0PSNSPX3CSVN31BF3R). Two backends stay
// separate underneath (`your-browser` and `dia`); this reads that the member sees one: the catalog's folding (shelves,
// search, the Added list, a machine's and a project's rows), the browser choice (which browsers come first,
// "Other browsers", where it starts, Ruling 38 for Chromium forks), the addresses (`…/dia` redirects, `…/dia/<p>` goes
// back to Your Browser), the page's pure words, the sheet's wiring, and the stand-in's mirror of the hub's new read.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";
import { pairPrecondition } from "./integrations-stand-in.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const DIR = "settings/integrations";
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"));

const stub = new Proxy(function () {}, {
  get: (_, k) => (k === Symbol.iterator ? function* () { yield stub; yield stub; } : k === Symbol.toPrimitive ? () => "" : stub),
  apply: () => stub,
  construct: () => stub,
});

/** Imports `src/<rel>.tsx` with no page: its JSX draws nothing, every import stood in for but those named in `real`. */
async function loadTsx(rel, real = {}) {
  const js = ts.transpileModule(source(`${rel}.tsx`), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" },
  }).outputText;
  const deps = `__ybu_${Math.random().toString(36).slice(2)}`;
  globalThis[deps] = { real, stub };
  const body = js
    .replace(/^import\s+["'][^"']+["'];?\s*$/gm, "")
    .replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, names, spec) => {
      const list = names.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
      return `const { ${list.join(", ")} } = new Proxy(globalThis.${deps}.real[${JSON.stringify(spec)}] ?? {}, { get: (t, k) => (k in t ? t[k] : globalThis.${deps}.stub) });`;
    });
  assert.doesNotMatch(body, /^import\s/m, `an import of ${rel} was not stood in for`);
  const out = join(mkdtempSync(join(tmpdir(), "pill-ybu-")), `${rel.replaceAll("/", "__")}.mjs`);
  writeFileSync(out, `const __h = () => null; const __F = () => null;\n${body}`);
  return import(pathToFileURL(out).href);
}

const C = await load(`${DIR}/catalog`);
const B = await load(`${DIR}/browserPick`);
const { BUNDLED_MANIFESTS } = await load(`${DIR}/roster.gen`);
const CAT = C.buildCatalog(BUNDLED_MANIFESTS);
const YB = CAT.find((e) => e.id === "your-browser");
const DIA = CAT.find((e) => e.id === "dia");
const A = await loadTsx(`${DIR}/Area`, { "./catalog": C });
const D = await loadTsx(`${DIR}/Detail`, { "./catalog": C });
// The kit's toasts and the app's place, as a confirm's late answers use them: what was put up and taken down, kept.
const kit = (globalThis.__ybuKit = { up: [], down: [], cleanups: [], moves: [] });
const L = await load(`${DIR}/lateAnswer`, {
  "solid-js": "const createRoot = (f) => f(() => {}), onCleanup = (f) => void globalThis.__ybuKit.cleanups.push(f);",
  "../../kit": "const toast = (t) => void globalThis.__ybuKit.up.push(t), dismissToast = (id) => void globalThis.__ybuKit.down.push(id), onAddressChange = (f) => void globalThis.__ybuKit.moves.push(f);",
});
const BD = await loadTsx(`${DIR}/BrowserDetail`, { "./catalog": C, "./Detail": D, "./lateAnswer": L, "../listWords": await load("settings/listWords"), "./sentence": await load(`${DIR}/sentence`), "../../shell/refusals": await load("shell/refusals"), "../../i18n/join": await load("i18n/join"), "../../i18n/spacing": await load("i18n/spacing") });

const P = await loadTsx(`${DIR}/Profile`, { "./catalog": C });
const R = await loadTsx(`${DIR}/AccessRequestCard`, { "./catalog": C });

const MAC = { id: "nod_mac", name: "Mac Studio", os: "macOS", connected: true, heard: true, hub: true, screen: true, sandboxes: true };
const LINUX = { id: "nod_lin", name: "Linux box", os: "Linux", connected: true, heard: true, hub: false, screen: true, sandboxes: true };
const STORES = YB.setup.extension_pair.stores;
const FOUND6 = ["chrome", "arc", "brave", "helium", "edge", "vivaldi"];
const EVERY = ["chrome", "edge", "arc", "brave", "vivaldi", "opera", "opera_gx", "chromium", "helium", "comet", "chrome_beta", "chrome_canary"];

// ------------------------------------------------------------------ the catalog

test("Dia is shown under Your Browser, and stays in the catalog for its own pages", () => {
  assert.ok(YB && DIA, "both are built in");
  assert.deepEqual({ ...C.UNIFIED_UNDER }, { dia: "your-browser" });
  assert.equal(C.unifiedParentOf("dia"), "your-browser");
  assert.equal(C.unifiedParentOf("your-browser"), undefined);
  assert.equal(C.unifiedParentOf("toString"), undefined, "never a prototype's key");
  assert.deepEqual(C.unifiedChildrenOf("your-browser"), ["dia"]);
  assert.deepEqual(C.unifiedChildrenOf("github"), []);
  assert.ok(C.isUnifiedChild("dia") && !C.isUnifiedChild("your-browser") && !C.isUnifiedChild(undefined));
  assert.equal(C.shownAs("dia"), "your-browser");
  assert.equal(C.shownAs("github"), "github");
  assert.deepEqual(C.unifiedIds("your-browser"), ["your-browser", "dia"]);
  assert.ok(!C.hidden("dia"), "never held back: entryOf(catalog, 'dia') keeps resolving");
  assert.equal(C.entryOf(CAT, "dia")?.id, "dia");
  assert.equal(C.shownProfileName("dia", { name: "Default" }), "Dia");
  assert.equal(C.shownProfileName("dia", { name: "" }), "Dia");
  assert.equal(C.shownProfileName("dia", { name: "Work" }), "Work");
  // Named after its machine by Dia's own sheet, before Dia was a browser of Your Browser: its browser's name.
  assert.equal(C.shownProfileName("dia", { name: "Studio server", account_label: "Dia Browser on Studio server" }), "Dia");
  assert.equal(C.shownProfileName("dia", { name: "Work", account_label: "Dia Browser on Studio server" }), "Work", "a name the member gave stays");
  assert.equal(C.shownProfileName("docker", { name: "Studio server", account_label: "Docker on Studio server" }), "Studio server", "Dia's alone");
  assert.equal(C.shownProfileName("your-browser", { name: "Default" }), "Default");
});

test("Your Browser's manifest says every browser it pairs, and is found by Dia and every Chromium browser", () => {
  assert.equal(YB.line, "Lets agents use your signed-in browser");
  assert.deepEqual(STORES.map((s) => s.browser), EVERY);
  for (const s of STORES) {
    if (s.browser === "edge") assert.match(s.url, /^https:\/\/microsoftedge\.microsoft\.com\/addons\//);
    else assert.equal(s.url, "https://chromewebstore.google.com/detail/hhcmgoofomhgciiibhipgmgkgnoenaoi", s.browser);
  }
  const shelved = CAT.filter((e) => !C.isUnifiedChild(e.id));
  assert.ok(!shelved.some((e) => e.id === "dia"), "no Dia of its own on a shelf");
  const findable = shelved.map(C.findableEntry);
  for (const q of ["dia", "Dia Browser", "arc", "brave", "helium", "vivaldi", "opera gx", "comet"]) {
    const found = C.search(findable, q).map((f) => f.key);
    assert.ok(found.includes("your-browser"), `${q} finds Your Browser: ${found.slice(0, 5)}`);
    assert.ok(!found.includes("dia"), `${q} never finds Dia on its own`);
  }
  // The shelf and its tab count Your Browser once.
  const web = C.inCategory(shelved, YB.cat);
  assert.equal(web.filter((e) => e.id === "your-browser" || e.id === "dia").length, 1);
});

test("combinedHealth is the worst of the backends: a fault, then not yet, then Disconnected otherwise, then Connected", () => {
  const ok = { word: "Connected", fault: false, why: "" };
  const none = { word: "", fault: false, why: "" };
  const away = { word: "Disconnected", fault: false, why: "Chrome", status: "Unreachable" };
  const notYet = { word: "Disconnected", fault: false, why: "", status: "Not paired", notYet: true };
  const fault = { word: "Needs attention", fault: true, why: "Dia lost a permission on its machine.", fix: "Allow again", status: "Not allowed" };
  assert.deepEqual(C.combinedHealth([]), none);
  assert.deepEqual(C.combinedHealth([none, none]), none, "neither connected");
  assert.equal(C.combinedHealth([ok, none]), ok);
  assert.equal(C.combinedHealth([ok, away]), away);
  assert.equal(C.combinedHealth([away, notYet]), notYet);
  assert.equal(C.combinedHealth([ok, fault, notYet]), fault);
});

// ------------------------------------------------------------------ the Added list

const conn = (integration, node) => ({ id: `k-${integration}`, integration_id: integration, default_node_id: node, created_at: 0, updated_at: 0 });
const prof = (integration, id, name, node, extra = {}) => ({ id, integration_id: integration, name, slug: name.toLowerCase(), node_id: node, auth_state: "ok", capability_tier: "standard", ...extra });

test("the ledger folds Your Browser and Dia into one row, counted once, with both browsers and the worst state", () => {
  const m = [MAC, LINUX];
  // Chromium alone.
  const chromium = A.builtInStates(CAT, [conn("your-browser", "nod_mac")], [prof("your-browser", "p1", "Chrome", "nod_mac")], m, 0);
  assert.deepEqual(chromium.map((x) => [x.e.id, x.state.word, x.members.length]), [["your-browser", "Connected", 1]]);
  // Dia alone: still one Your Browser row, saying Dia's own state.
  const dia = A.builtInStates(CAT, [conn("dia", "nod_mac")], [prof("dia", "d1", "Default", "nod_mac")], m, 0);
  assert.deepEqual(dia.map((x) => [x.e.id, x.e.name, x.state.word]), [["your-browser", "Your Browser", "Connected"]]);
  assert.equal(C.backendsProfilesSay(dia[0].members), "Dia", "a Dia made as Default reads Dia");
  // Both: one row, both browsers, both machines, the worse state.
  const both = A.builtInStates(
    CAT,
    [conn("github", "nod_mac"), conn("your-browser", "nod_lin"), conn("dia", "nod_mac")],
    [prof("github", "g1", "Work", "nod_mac"), prof("your-browser", "p1", "Brave", "nod_lin"), prof("dia", "d1", "Default", "nod_mac", { auth_state: "permission_revoked" })],
    m,
    0,
  );
  assert.deepEqual(both.map((x) => x.e.id), ["github", "your-browser"], "one row for the two, in the order the first came");
  const yb = both[1];
  assert.equal(yb.members.length, 2);
  assert.equal(yb.k.integration_id, "your-browser", "the parent's own connection is the row's");
  assert.deepEqual([yb.state.word, yb.state.status], ["Needs attention", "Not allowed"]);
  assert.equal(yb.state.fault, true);
  assert.equal(C.backendsProfilesSay(yb.members), "Brave and Dia");
  assert.equal(C.backendsRunOn(yb.members, m), "Linux box and Mac Studio");
  // The Added tab counts the rows it lists: Your Browser and Dia are one of them.
  assert.equal(both.filter((x) => x.e.id === "your-browser" || x.e.id === "dia").length, 1, "Your Browser counts once");
  // A Dia connected before profiles were kept still reads as Dia.
  const bare = A.builtInStates(CAT, [conn("your-browser", "nod_mac"), conn("dia", "nod_mac")], [prof("your-browser", "p1", "Chrome", "nod_mac")], m, 0);
  assert.equal(C.backendsProfilesSay(bare[0].members), "Chrome and Dia");
  assert.equal(C.backendsRunOn(bare[0].members, m), "Mac Studio");
  // Three browsers or more: counted.
  const many = A.builtInStates(CAT, [conn("your-browser", "nod_mac"), conn("dia", "nod_mac")], [prof("your-browser", "p1", "Chrome", "nod_mac"), prof("your-browser", "p2", "Arc", "nod_mac"), prof("dia", "d1", "Dia", "nod_mac")], m, 0);
  assert.equal(C.backendsProfilesSay(many[0].members), "3 profiles");
});

test("a machine's and a project's rows fold the two as the ledger does", () => {
  const places = source("settings/Places.tsx");
  assert.match(places, /const folded = foldBackends\(catalog\(\), built\)/);
  assert.match(places, /return \[\.\.\.folded, \.\.\.mine\];/);
  const project = source("settings/ProjectParts.tsx");
  assert.match(project, /const id = shownAs\(x\.e\.id\);/);
  assert.match(project, /<For each=\{shownInt\(\)\} keyed=\{\(x\) => x\.e\.id\}>/);
  const area = source(`${DIR}/Area.tsx`);
  assert.match(area, /const shelved = createMemo\(\(\) => k\.catalog\(\)\.filter\(\(e\) => !isUnifiedChild\(e\.id\)\)\);/);
  assert.match(area, /<Browse catalog=\{shelved\(\)\}/);
  assert.match(area, /return foldBackends\(catalog, each\);/, "waveStates and the ledger read the folded rows");
});

// ------------------------------------------------------------------ the addresses and Settings search

test("…/dia opens Your Browser in its place; …/dia/<profile> is Dia's profile, and goes back to Your Browser", () => {
  const ints = source("settings/Integrations.tsx");
  assert.match(ints, /function ShownUnder\(props: \{ parent: string \}\): JSX\.Element \{\n\s*onSettled\(\(\) => replaceIntegrations\(props\.parent\)\);/);
  assert.match(ints, /<Show when=\{under\(\)\} fallback=\{<IntegrationDetail id=\{id\(\)\} go=\{props\.go\} \/>\}>\{\(parent\) => <ShownUnder parent=\{parent\(\)\} \/>\}<\/Show>/);
  assert.match(ints, /path\.length === 2 && unifiedParentOf\(path\[0\]\) \? \[unifiedParentOf\(path\[0\]\)!\]/, "up() from Dia's profile is Your Browser");
  assert.match(ints, /\.\.\.useCatalog\(\)\(\)\.filter\(\(e\) => !isUnifiedChild\(e\.id\)\)\.map\(\(e\) => \(\{ words:/, "Settings search finds Your Browser alone");
  assert.match(ints, /return p \? shownProfileName\(e\.id, p\)/, "Dia's Default profile is titled Dia");
});

// ------------------------------------------------------------------ the browser choice

test("the choice offers the machine's browsers first, the rest under Other browsers, and Dia third on a Mac alone", () => {
  const opts = B.browserOptions(STORES, true);
  assert.deepEqual(opts.map((o) => o.id), [...EVERY.slice(0, 2), "dia", ...EVERY.slice(2)], "Dia third, after Chrome and Edge");
  assert.deepEqual(B.browserOptions(STORES, false).map((o) => o.id), EVERY, "no Dia off a Mac");
  // Nothing said: Chrome, Edge and Dia; the rest wait.
  let c = B.browserChoices(opts, []);
  assert.deepEqual(c.primary.map((o) => o.name), ["Chrome", "Edge", "Dia"]);
  assert.equal(c.others.length, 10);
  c = B.browserChoices(B.browserOptions(STORES, false), []);
  assert.deepEqual(c.primary.map((o) => o.name), ["Chrome", "Edge"], "Linux and Windows: never Dia");
  assert.ok(!c.others.some((o) => o.id === "dia"));
  // One browser found.
  c = B.browserChoices(opts, ["brave"]);
  assert.deepEqual(c.primary.map((o) => o.id), ["brave"]);
  assert.equal(c.others.length, 12);
  // Six found, in the options' order whatever order the machine said them in.
  c = B.browserChoices(opts, ["dia", "helium", "edge", "chrome", "arc", "brave"]);
  assert.deepEqual(c.primary.map((o) => o.id), ["chrome", "edge", "dia", "arc", "brave", "helium"]);
  assert.deepEqual(c.others.map((o) => o.id), ["vivaldi", "opera", "opera_gx", "chromium", "comet", "chrome_beta", "chrome_canary"]);
  // Closed, the one chosen is drawn after the first ones wherever it falls; opened, all thirteen in their one order.
  assert.deepEqual(B.shownBrowsers(opts, ["chrome"], "comet", false).map((o) => o.id), ["chrome", "comet"]);
  assert.deepEqual(B.shownBrowsers(opts, ["chrome"], "chrome", false).map((o) => o.id), ["chrome"]);
  assert.deepEqual(B.shownBrowsers(opts, ["chrome"], "chrome", true).map((o) => o.id), ["chrome", ...opts.filter((o) => o.id !== "chrome").map((o) => o.id)]);
  assert.equal(B.shownBrowsers(opts, FOUND6, "dia", true).length, 13, "every browser once opened");
  // A browser the manifest does not list is never offered.
  assert.deepEqual(B.browserChoices(opts, ["netscape"]).primary.map((o) => o.id), ["chrome", "edge", "dia"]);
  // A manifest with neither Chrome nor Edge still offers two.
  assert.deepEqual(B.browserChoices([{ id: "x", name: "X" }, { id: "y", name: "Y" }, { id: "z", name: "Z" }], []).primary.map((o) => o.id), ["x", "y"]);
});

test("the choice starts on the one asked for, else the first browser here not connected yet; Dia only once every Chromium one is", () => {
  const opts = B.browserOptions(STORES, true);
  assert.equal(B.firstPick({ options: opts, detected: [] }), "chrome");
  assert.equal(B.firstPick({ options: opts, detected: ["dia", "arc", "brave"] }), "arc");
  assert.equal(B.firstPick({ options: opts, detected: ["arc", "brave"], connected: ["arc"] }), "brave");
  assert.equal(B.firstPick({ options: opts, detected: ["arc"], connected: ["arc"] }), "arc", "all connected: the first found");
  assert.equal(B.firstPick({ options: opts, detected: ["chrome", "dia"], connected: ["chrome"] }), "dia", "every Chromium browser here connected: Dia, not yet");
  assert.equal(B.firstPick({ options: opts, detected: ["dia"] }), "dia", "all the machine has is Dia");
  assert.equal(B.firstPick({ options: opts, detected: ["dia"], connected: ["dia"] }), "chrome");
  assert.equal(B.firstPick({ options: opts, detected: ["brave"], asked: "dia" }), "dia", "Dia's own setup opens on Dia");
  assert.equal(B.firstPick({ options: B.browserOptions(STORES, false), detected: [], asked: "dia" }), "chrome", "never Dia off a Mac");
});

test("a store is named exactly, else by the longest name a browser's app holds", () => {
  assert.equal(B.storeNamed(STORES, "Microsoft Edge")?.browser, "edge");
  assert.equal(B.storeNamed(STORES, "chrome")?.browser, "chrome");
  assert.equal(B.storeNamed(STORES, "Google Chrome")?.browser, "chrome");
  assert.equal(B.storeNamed(STORES, "Google Chrome Beta")?.browser, "chrome_beta");
  assert.equal(B.storeNamed(STORES, "Google Chrome Canary")?.browser, "chrome_canary");
  assert.equal(B.storeNamed(STORES, "Brave Browser")?.browser, "brave");
  assert.equal(B.storeNamed(STORES, "Opera GX")?.browser, "opera_gx");
  assert.equal(B.storeNamed(STORES, "opera_gx")?.browser, "opera_gx");
  assert.equal(B.storeNamed(STORES, "Opera")?.browser, "opera");
  assert.equal(B.storeNamed(STORES, "Chromium")?.browser, "chromium");
  assert.equal(B.storeNamed(STORES, ""), undefined);
  assert.equal(B.storeNamed(STORES, "Firefox"), undefined);
});

test("Ruling 38: a Chrome Web Store fork named Chrome by the helper is the browser chosen; another family still says so", () => {
  for (const fork of ["brave", "arc", "vivaldi", "opera", "opera_gx", "chromium", "helium", "comet", "chrome_beta", "chrome_canary"]) {
    assert.equal(B.answeredOther(fork, { id: "chrome", name: "Chrome" }), false, `${fork}: Chrome answered`);
    assert.equal(B.answeredOther(fork, { id: "chrome", name: "Google Chrome" }), false, `${fork}: Google Chrome answered`);
    assert.equal(B.answeredOther(fork, { id: "chromium", name: "Chromium" }), false, `${fork}: Chromium answered`);
    assert.equal(B.answeredOther(fork, { id: "edge", name: "Microsoft Edge" }), true, `${fork}: Edge is another browser`);
  }
  assert.equal(B.answeredOther("edge", { id: "chrome", name: "Chrome" }), true, "Chrome for Edge is another browser");
  assert.equal(B.answeredOther("chrome", { id: "edge", name: "Edge" }), true);
  assert.equal(B.answeredOther("arc", { id: "brave", name: "Brave" }), true, "a fork that names itself is itself");
  assert.equal(B.answeredOther("chrome", { id: "chrome" }), false);
  assert.equal(B.answeredOther("brave", {}), false, "nothing named, nothing said");
  // The helper's "chrome" says which browser only where the machine has one Chrome Web Store browser.
  assert.equal(B.unsureWhich("chrome", ["chrome", "edge"]), false);
  assert.equal(B.unsureWhich("chrome", ["chrome", "edge", "brave"]), true);
  assert.equal(B.unsureWhich("chrome", ["vivaldi", "chrome_beta"]), true);
  assert.equal(B.unsureWhich("chrome", []), false, "a machine that has said nothing is taken at its word");
  for (const named of ["edge", "opera", "Brave"]) assert.equal(B.unsureWhich(named, ["chrome", "brave", "opera", "edge"]), false, named);
});

test("the choice is a wrapping radio group of pills: flat tones, no outline, the kit's tap height", () => {
  const chips = source(`${DIR}/BrowserChips.tsx`);
  assert.match(chips, /role="radiogroup"/);
  assert.match(chips, /role="radio"/);
  assert.match(chips, /aria-checked=\{o\(\)\.id === props\.x\.value \? "true" : "false"\}/);
  assert.match(chips, /tabindex=\{o\(\)\.id === props\.x\.value \? 0 : -1\}/);
  assert.match(chips, /\{more\(\) \? "Fewer browsers" : "Other browsers"\}/);
  const css = source("design/integrations.css");
  const block = css.slice(css.indexOf("/* The choice (BrowserChips.tsx)"), css.indexOf("/* A code's copy button"));
  assert.ok(block.length > 100, "the choice's own block, in the sign-in sheet's section");
  const rule = (sel) => {
    const at = block.indexOf(`${sel} {`);
    assert.ok(at >= 0, sel);
    return block.slice(at, block.indexOf("}", at));
  };
  assert.match(rule(".um-int-chips"), /flex-wrap: wrap;[\s\S]*gap: 8px;/);
  assert.match(rule(".um-int-chip"), /height: var\(--u-tap\);[\s\S]*border: 0;[\s\S]*border-radius: var\(--u-r-pill\);/);
  assert.match(rule('.um-int-chip[aria-checked="true"]'), /background: var\(--u-text\);\s*color: var\(--u-ground\);/);
  assert.doesNotMatch(block, /1px solid|inset 0 0 0 1px|box-shadow/, "no outline, no ring, no shadow");
  assert.doesNotMatch(source(`${DIR}/ExtensionPairSetup.tsx`), /<Seg\b/, "the two-way control is gone");
});

// ------------------------------------------------------------------ the sheet

test("the sheet's title stays put whichever browser's body is drawn", async () => {
  const S = await loadTsx(`${DIR}/SetupSheet`, { "./catalog": C, "./browserPick": B });
  assert.equal(S.unifiedTitle({ parent: "Your Browser", kind: "extension_pair", dia: false, more: false }), "Connect Your Browser");
  assert.equal(S.unifiedTitle({ parent: "Your Browser", kind: "local_permission", dia: true, more: false }), "Connect Your Browser");
  assert.equal(S.unifiedTitle({ parent: "Your Browser", kind: "local_permission", dia: true, more: true }), "Add a browser");
  assert.equal(S.unifiedTitle({ parent: "Your Browser", kind: "local_permission", dia: true, again: { name: "Default" }, more: true }), "Allow Dia again");
  assert.equal(S.unifiedTitle({ parent: "Your Browser", kind: "extension_pair", dia: false, again: { name: "Brave" }, more: true }), "Pair Brave again");
});

test("Ruling 44 where no desktop app can confirm the machine: one short line to the desktop app", async () => {
  const X = await loadTsx(`${DIR}/ExtensionPairSetup`, { "./catalog": C, "./browserPick": B });
  assert.equal(X.appSays("Studio server", "Edge"), "Pair Edge from Pill's desktop app on Studio server.");
});

// ------------------------------------------------------------------ the page

const sidesOf = () => [
  { e: YB, k: conn("your-browser", "nod_mac"), ps: [prof("your-browser", "p1", "Chrome", "nod_mac"), prof("your-browser", "p2", "Brave", "nod_lin")] },
  { e: DIA, k: conn("dia", "nod_mac"), ps: C.shownProfiles("dia", [prof("dia", "d1", "Default", "nod_mac")]) },
];
const healthOf = (s) => ({ ...s, h: C.health(s.e, s.k, s.ps, [MAC, LINUX], Date.now()) });

test("Your Browser's page: one list of browsers, Disconnect naming every browser", () => {
  const sides = sidesOf();
  assert.deepEqual(BD.sideRows(sides).map((r) => [r.integration, r.name, r.node, r.slug]), [
    ["your-browser", "Chrome", "nod_mac", "chrome"],
    ["your-browser", "Brave", "nod_lin", "brave"],
    ["dia", "Dia", "nod_mac", "default"],
  ]);
  assert.equal(BD.browsersSay(sides), "Chrome, Brave and Dia");
  assert.equal(BD.browsersSay([{ ...sides[0], ps: [sides[0].ps[0]] }, sides[1]]), "Chrome and Dia");
  // A Dia from before profiles: one row of its own, nothing to open.
  const bare = BD.sideRows([{ e: DIA, k: conn("dia", "nod_mac"), ps: [] }]);
  assert.deepEqual(bare.map((r) => [r.name, r.node, r.slug]), [["Dia", "nod_mac", undefined]]);
  assert.deepEqual(BD.sideRows([{ e: YB, k: conn("your-browser", "nod_mac"), ps: [] }]), [], "a paired browser is its profile, none yet");
});

test("Health's fix opens the backend that is broken, never the healthy one beside it (P2-3)", () => {
  const [yb, dia] = sidesOf();
  const ok = (s) => healthOf(s);
  const revoked = healthOf({ ...dia, ps: [{ ...dia.ps[0], auth_state: "permission_revoked" }] });
  const expired = healthOf({ ...yb, ps: [{ ...yb.ps[0], auth_state: "expired" }, yb.ps[1]] });
  assert.ok(revoked.h.fault && expired.h.fault && !ok(yb).h.fault);
  // Chromium OK, Dia's permission taken back: Dia's Allow again, whichever comes first.
  assert.deepEqual(BD.sidesFix([ok(yb), revoked]), { label: "Allow again", integration: "dia", profile: "d1" });
  assert.deepEqual(BD.sidesFix([revoked, ok(yb)]), { label: "Allow again", integration: "dia", profile: "d1" });
  // Dia OK, Chrome unpaired: Your Browser's Pair again.
  assert.deepEqual(BD.sidesFix([expired, ok(dia)]), { label: "Pair again", integration: "your-browser", profile: "p1" });
  assert.deepEqual(BD.sidesFix([ok(dia), expired]), { label: "Pair again", integration: "your-browser", profile: "p1" });
  // Chromium not checked yet (it has a fix of its own), Dia broken: the fault first, as Health says it.
  const unchecked = healthOf({ ...yb, ps: yb.ps.map((p) => ({ ...p, auth_state: "unchecked" })) });
  assert.ok(BD.sidesFix([unchecked, ok(dia)]), "Unchecked has its own fix");
  assert.equal(C.combinedHealth([unchecked.h, revoked.h]), revoked.h);
  assert.deepEqual(BD.sidesFix([unchecked, revoked]), { label: "Allow again", integration: "dia", profile: "d1" });
  assert.equal(BD.sidesFix([ok(yb), ok(dia)]), null, "nothing to fix: Test connection");
});

test("Health's line names every browser in the state it says, Dia too (Brave, Chrome and Dia)", () => {
  const [yb, dia] = sidesOf();
  const unchecked = (s) => healthOf({ ...s, ps: s.ps.map((p) => ({ ...p, auth_state: "unchecked" })) });
  const h = C.healthAcross([unchecked(yb), unchecked(dia)]);
  assert.equal(h.status, "Unchecked");
  assert.equal(h.why, "Chrome, Brave and Dia");
  assert.equal(C.healthAcross([unchecked(yb), healthOf(dia)]).why, "Chrome and Brave", "Dia connected and well: not named");
  assert.equal(C.healthAcross([healthOf(yb), healthOf(dia)]).word, "Connected");
  assert.equal(C.nameAll(["A", "B", "C", "D", "E"], "browsers"), "5 browsers");
  assert.equal(C.nameAll(["A"], "browsers"), "A");
});

test("Health's rows say which browser and which machine, as every other integration's do", () => {
  const [yb, dia] = sidesOf();
  const one = { ...yb, ps: [yb.ps[0]] };
  const all = (s, more) => ({ ...s, ps: s.ps.map((p) => ({ ...p, ...more })) });
  const says = (sides) => {
    const h = C.healthAcross(sides);
    return [D.healthDetailLine(h, sides.flatMap((s) => s.ps).length), (h.facts ?? []).map((f) => [f.name, f.value])];
  };
  const unchecked = (s) => healthOf(all(s, { auth_state: "unchecked" }));
  // Across both backends, and one browser beside a healthy other: named; the page's only browser is not.
  assert.deepEqual(says([unchecked(yb), unchecked(dia)]), ["Unchecked", [["Affects", "Chrome, Brave and Dia"]]]);
  assert.deepEqual(says([unchecked(one), healthOf(dia)]), ["Unchecked", [["Affects", "Chrome"]]]);
  assert.deepEqual(says([healthOf(one), healthOf(all(dia, { auth_state: "permission_revoked" }))]), ["Not allowed", [["Affects", "Dia"]]]);
  assert.deepEqual(says([healthOf(all(one, { auth_state: "expired" }))]), ["Not paired", []]);
  // A Dia from before profiles counts as a browser beside it.
  assert.deepEqual(says([unchecked(one), healthOf({ ...dia, ps: [] })]), ["Unchecked", [["Affects", "Chrome"]]]);
  // Your Browser connected with no browser paired yet, beside a Dia: the browsers paired later, never "Your".
  const none = healthOf({ ...yb, ps: [] });
  assert.ok(none.h.word && none.h.word !== "Connected", "not usable yet");
  assert.deepEqual(says([none, healthOf(dia)]), ["Not paired", [["Affects", "Other browsers"]]]);
  assert.deepEqual(says([none, healthOf({ ...dia, ps: [] })])[1], [["Affects", "Other browsers"]], "a Dia from before profiles too");
  // Alone it is all the page is about, and nothing is named.
  assert.deepEqual(says([none])[1], []);
  // Connected: no line and no rows.
  assert.deepEqual(says([healthOf(yb), healthOf(dia)]), [undefined, []]);
  // A browser that does not answer: the short line, then what and where.
  const heard = (s) => ({ ...s, h: C.health(s.e, s.k, s.ps, [MAC, LINUX], Date.now(), () => false) });
  assert.deepEqual(says([heard(one), healthOf(dia)]), ["Closed, or its extension is off.", [["Affects", "Chrome"], ["Machine", "Mac Studio"]]]);
  // One machine away with both on it: said once, and no browser's own line said of the other.
  const off = (s) => ({ ...s, h: C.health(s.e, s.k, s.ps, [{ ...MAC, connected: false }], Date.now()) });
  assert.deepEqual(says([off(one), off(dia)]), ["Not answering", [["Machine", "Mac Studio"]]]);
  assert.equal(says([heard(one), off(dia)])[0], "Not answering");
});

test("a profile named outside Settings is named as Settings names it now: its machine renamed, a Dia as Dia, the member's words as they are", () => {
  const [IM, GH] = ["imessage", "github"].map((id) => C.entryOf(CAT, id));
  const mac = [{ id: "nod_mac", name: "Editing Mac" }];
  const shown = (e, p, k = conn(e?.id ?? "x", "nod_mac"), m = mac) => {
    const x = C.profileShown(e, k, p, m);
    return x && [x.name, x.account_label];
  };
  const im = prof("imessage", "i1", "Studio server", "nod_mac", { account_label: "iMessage on Studio server" });
  assert.deepEqual(shown(IM, im), ["Editing Mac", "iMessage on Editing Mac"]);
  assert.deepEqual(shown(IM, { ...im, node_id: undefined }), ["Editing Mac", "iMessage on Editing Mac"], "on its connection's machine");
  assert.equal(C.profileShown(IM, conn("imessage", "nod_mac"), im, mac).id, "i1", "the same profile");
  // What the member gave stays, each on its own.
  assert.deepEqual(shown(IM, { ...im, name: "Work" }), ["Work", "iMessage on Editing Mac"]);
  assert.deepEqual(shown(IM, { ...im, name: "Work", account_label: "Client work" }), ["Work", "Client work"]);
  assert.deepEqual(shown(GH, prof("github", "g1", "Northfield", "nod_mac", { account_label: "GitHub on Northfield" })), ["Northfield", "GitHub on Northfield"], "an account, no machine's");
  // Dia by one name, however its row was made, on a Mac renamed since or not.
  for (const name of ["Default", "Studio server"]) assert.equal(shown(DIA, prof("dia", "d1", name, "nod_mac", { account_label: "Dia Browser on Studio server" }))[0], "Dia", name);
  assert.equal(shown(DIA, prof("dia", "d1", "Work", "nod_mac", { account_label: "Dia on Studio server" }))[0], "Work");
  // Nothing to say otherwise: the very row, so nothing drawn from it is drawn again.
  const same = prof("imessage", "i1", "Editing Mac", "nod_mac", { account_label: "iMessage on Editing Mac" });
  assert.equal(C.profileShown(IM, conn("imessage", "nod_mac"), same, mac), same);
  assert.equal(C.profileShown(IM, conn("imessage", "nod_mac"), im, []), im, "its machine not listed (yet)");
  assert.equal(C.profileShown(undefined, undefined, im, mac), im, "the catalog not come yet");
  assert.equal(C.profileShown(IM, conn("imessage", "nod_mac"), undefined, mac), undefined);
});

test("every card, Inbox row and toast that names a profile reads it so", () => {
  const card = source(`${DIR}/AccessRequestCard.tsx`);
  assert.match(card, /return profileShown\(entry\(\), conn\(\), profilesOf\(/, "the request's card, its page and a desktop's row");
  assert.match(card, /profileShown\(entry, connectionOf\(ctx\.rows\.connections\(\), r\.integration_id\), profiles\.find\([^\n]*, ctx\.machines\(\)\)/, "a grant's toast");
  assert.match(source("asks/NeedsYou.tsx"), /answerRequests\(granted, \{ catalog: \(\) => useCatalog\(\)\(\), rows: integrations, machines, projects: m\.projects \}/);
  assert.match(source("asks/MobileInbox.tsx"), /profileShown\(entry\(\), connectionOf\(rows\.connections\(\), r\(\)\.integration_id\), /, "a phone's row");
  assert.match(source("asks/ConnectPart.tsx"), /return profileShown\(e, e && connectionOf\(rows\.connections\(\), e\.id\), /, "a sign-in ask's facts");
  const suggest = source(`${DIR}/ThreadSuggestCard.tsx`);
  assert.match(suggest, /health\(x, k, profilesNow\(x, k, /);
  assert.match(suggest, /const of = entryOf\(catalog\(\), id\) \?\? x;\s*const profiles = profilesNow\(of, connectionOf\(rows\.connections\(\), id\), /, "Dia's own entry and connection where the card's is Your Browser");
});

test("Disconnect waits for the profiles: never pressed, nor finished, over a list still on its way", () => {
  const page = source(`${DIR}/BrowserDetail.tsx`);
  const leave = /const leave = async \(\) => \{[^]*?\n  \};/.exec(page)[0];
  assert.ok(leave.indexOf("if (!rows.profilesLoaded()) return;") > 0 && leave.indexOf("if (!rows.profilesLoaded()) return;") < leave.indexOf("props.sides"), "before the browsers are read");
  assert.match(page, /disabled=\{!rows\.profilesLoaded\(\)\}\s*onPress=\{\(\) => \{\s*if \(!rows\.profilesLoaded\(\)\) return;/);
  assert.match(page, /busy=\{busy\(\) \|\| !rows\.profilesLoaded\(\)\}/, "nor pressed in a dialog open while the line catches up");
  const detail = source(`${DIR}/Detail.tsx`);
  const go = /const go = async \(\) => \{[^]*?\n  \};/.exec(detail.slice(detail.indexOf("function Leave(")))[0];
  assert.ok(go.indexOf("if (!rows.profilesLoaded()) return;") > 0 && go.indexOf("if (!rows.profilesLoaded()) return;") < go.indexOf("disconnectAll("));
  assert.match(detail, /label=\{`\$\{ok\(\)\}\$\{nameGap\(ok\(\), props\.entry\.name\)\}\$\{props\.entry\.name\}`\}\s*disabled=\{!rows\.profilesLoaded\(\)\}/);
  assert.match(detail, /const ok = \(\) => \(rows\.profilesLoaded\(\) \? says\(\)\.ok : "Disconnect"\);/, "and says Disconnect until then: what it keeps is not known yet");
  assert.match(detail, /busy=\{busy\(\) \|\| !rows\.profilesLoaded\(\)\}/);
});

test("a browser closed and another on a machine that is away: both are named, over both machines (#71315 M2)", () => {
  const [yb, dia] = sidesOf();
  const one = { ...yb, k: conn("your-browser", "nod_lin"), ps: [prof("your-browser", "p1", "Chrome", "nod_lin")] };
  const m = [{ ...MAC, connected: false }, LINUX];
  const at = (s, online) => ({ ...s, h: C.health(s.e, s.k, s.ps, m, Date.now(), online) });
  const h = C.healthAcross([at(one, () => false), at(dia)]);
  assert.equal(h.status, "Not answering");
  assert.equal(h.line, undefined, "Chrome's own line is never said of Dia");
  assert.deepEqual(h.facts.map((f) => [f.name, f.value]), [["Affects", "Chrome and Dia"], ["Machines", "Linux box and Mac Studio"]]);
  // When the one away was last seen names it: the other is there.
  const seen = Date.now() - 180_000;
  const gone = C.healthAcross([at(one, () => false), { ...dia, h: C.health(dia.e, dia.k, dia.ps, [{ ...m[0], seen }, LINUX], Date.now()) }]);
  assert.deepEqual(gone.facts.at(-1), { name: "Last seen", value: "3 min ago", line: "Mac Studio" });
  // A Dia from before profiles is named as well.
  assert.equal(C.healthAcross([at(one, () => false), at({ ...dia, ps: [] })]).facts[0].value, "Chrome and Dia");
});

test("browsers closed on two machines and Dia's Mac away: three machines, listed once and flat", () => {
  const [, dia] = sidesOf();
  const m = [{ ...MAC, connected: false }, LINUX, { ...LINUX, id: "nod_win", name: "Windows PC" }];
  const yb = { e: YB, k: conn("your-browser", "nod_lin"), ps: [prof("your-browser", "p1", "Chrome", "nod_lin"), prof("your-browser", "p2", "Edge", "nod_win")] };
  const at = (s) => ({ ...s, h: C.health(s.e, s.k, s.ps, m, Date.now(), () => false) });
  // Closed alone: one row for both of its machines, and one machine's stays "Machine".
  assert.deepEqual(at(yb).h.facts, [{ name: "Affects", value: "Chrome and Edge" }, { name: "Machines", value: "Linux box and Windows PC" }]);
  assert.equal(at({ ...yb, ps: [yb.ps[0]] }).h.facts.at(-1).name, "Machine");
  const h = C.healthAcross([at(yb), at(dia)]);
  assert.deepEqual(h.facts.slice(0, 2), [{ name: "Affects", value: "Chrome, Edge and Dia" }, { name: "Machines", value: "Linux box, Windows PC and Mac Studio" }]);
  assert.ok(!("hosts" in h) && !("about" in h), "what it was made from stays behind");
});

test("three browsers no longer paired are named, never counted, up to four (#71315 M3)", () => {
  const ps = ["Chrome", "Brave", "Edge", "Arc", "Vivaldi"].map((n, i) => prof("your-browser", `p${i}`, n, "nod_mac", { auth_state: "expired" }));
  const h = (n) => C.health(YB, conn("your-browser", "nod_mac"), ps.slice(0, n), [MAC], Date.now());
  assert.deepEqual(h(3).facts, [{ name: "Affects", value: "Chrome, Brave and Edge" }]);
  assert.equal(h(3).why, "Chrome, Brave and Edge are no longer paired.");
  assert.equal(h(5).facts[0].value, "5 browsers");
  // Every other integration's profiles are still counted past two.
  const gh = ["A", "B", "C"].map((n) => prof("github", n, n, "nod_mac", { auth_state: "expired" }));
  assert.equal(C.health(C.entryOf(CAT, "github"), conn("github", "nod_mac"), gh, [MAC], Date.now()).facts[0].value, "3 profiles");
});

test("Dia on two Macs is never \"Dia and Dia\": once in a list, by its machine where a state is one's", () => {
  const MAC2 = { ...MAC, id: "nod_mac2", name: "MacBook", hub: false };
  const m = [MAC, MAC2];
  const rows = [prof("dia", "d1", "Dia", "nod_mac"), prof("dia", "d2", "MacBook", "nod_mac2", { account_label: "Dia on MacBook", auth_state: "permission_revoked" })];
  const ps = C.shownProfiles("dia", rows);
  assert.deepEqual(ps.map((p) => p.name), ["Dia", "Dia"]);
  const side = { e: DIA, k: conn("dia", "nod_mac"), ps };
  assert.equal(BD.browsersSay([side]), "Dia");
  assert.equal(BD.sideRows([side]).length, 2, "a row each, their machines under them");
  const named = C.namedApart(ps, (p) => C.machineName(m, p.node_id));
  assert.deepEqual(named.map((p) => p.name), ["Dia on Mac Studio", "Dia on MacBook"]);
  assert.deepEqual(C.namedApart([ps[0], prof("dia", "d3", "Work", "nod_mac")], () => "Mac Studio").map((p) => p.name), ["Dia", "Work"], "alone in its name: its name");
  const both = A.builtInStates(CAT, [conn("dia", "nod_mac")], rows, m, 0);
  assert.equal(C.backendsProfilesSay(both[0].members), "Dia");
  assert.deepEqual(both[0].state.facts, [{ name: "Affects", value: "Dia on MacBook" }]);
  // Both Unchecked: the page's Affects and the Added list's hover name each by its machine.
  const unchecked = A.builtInStates(CAT, [conn("dia", "nod_mac")], rows.map((p) => ({ ...p, auth_state: "unchecked" })), m, 0);
  assert.equal(C.statusHint(unchecked[0].state), "Unchecked: Dia on Mac Studio and Dia on MacBook");
});

test("the Added list's hover names every browser in the state it says, as the page does (#69306)", () => {
  const off = { auth_state: "unchecked" };
  const [row] = A.builtInStates(CAT, [conn("your-browser", "nod_mac"), conn("dia", "nod_mac")], [prof("your-browser", "p1", "Chrome", "nod_mac", off), prof("dia", "d1", "Default", "nod_mac", off)], [MAC], 0);
  assert.equal(C.statusHint(row.state), "Unchecked: Chrome and Dia");
});

test("the Added list's hover names up to four of Your Browser's own browsers in a state, as Affects does", () => {
  const ps = (n, state) => ["Chrome", "Brave", "Edge", "Arc", "Vivaldi"].slice(0, n).map((name, i) => prof("your-browser", `p${i}`, name, "nod_mac", { auth_state: state }));
  const hover = (n, state) => C.statusHint(A.builtInStates(CAT, [conn("your-browser", "nod_mac")], ps(n, state), [MAC], 0)[0].state);
  for (const [state, word] of [["unchecked", "Unchecked"], ["missing_binary", C.AUTH_STATE_WORD.missing_binary], ["unreachable", "Unreachable"]]) {
    assert.equal(hover(3, state), `${word}: Chrome, Brave and Edge`);
    assert.equal(hover(5, state), `${word}: 5 browsers`);
  }
  // Every other integration's are still counted past two.
  const gh = ["A", "B", "C"].map((n) => prof("github", n, n, "nod_mac", { auth_state: "unchecked" }));
  assert.equal(C.health(C.entryOf(CAT, "github"), conn("github", "nod_mac"), gh, [MAC], 0).why, "3 profiles");
});

test("Disconnect says what every browser left behind, and who is still connected where it stopped part way", () => {
  const away = (names) => ({ names, one: true, left: " Its sign-in is still on Mac Studio, which is not connected." });
  const unsure = (names) => ({ names, one: true, left: ` Pill could not confirm its sign-in was removed from Mac Studio.` });
  const clean = (names) => ({ names, one: true, left: "" });
  assert.equal(BD.leftAcross([clean("Chrome"), clean("Dia")]), "");
  assert.equal(BD.leftAcross([away("Dia")]), away("Dia").left, "alone, its own sentence");
  assert.equal(BD.leftAcross([away("Chrome"), unsure("Dia")]), " Chrome's sign-in is still on Mac Studio, which is not connected. Pill could not confirm Dia's sign-in was removed from Mac Studio.");
  const many = { names: "Chrome and Brave", one: false, left: " A sign-in is still on a machine that is not connected." };
  assert.equal(BD.leftAcross([many, { ...many, names: "Dia" }]), many.left, "the same sentence once");
  // How things stand, then why alone, and the press that finishes it.
  assert.deepEqual(BD.stoppedSays([clean("Chrome")], "Dia", ""), { lead: "Chrome is disconnected. Dia is still connected.", why: "Dia did not disconnect.", ok: "Disconnect Dia" });
  assert.deepEqual(BD.stoppedSays([away("Chrome")], "Dia", "Mac Studio is away"), { lead: "Chrome is disconnected. Dia is still connected. Chrome's sign-in is still on Mac Studio, which is not connected.", why: "Mac Studio is away.", ok: "Disconnect Dia" });
  assert.equal(BD.stoppedSays([{ ...clean("Chrome and Brave"), one: false }], "Dia", "").lead, "Chrome and Brave are disconnected. Dia is still connected.");
  // Your Browser with none paired yet went first: there is no browser to say is gone.
  assert.equal(BD.stoppedSays([{ names: "", one: false, left: "" }], "Dia", "").lead, "Dia is still connected.");
});

test("a refusal that came with the confirm closed says how things stand, what was left and why, as the confirm does", () => {
  const chrome = { names: "Chrome", one: true, left: " Its sign-in is still on Mac Studio, which is not connected." };
  const [text, left] = ["Chrome is disconnected. Dia is still connected.", "Chrome's sign-in is still on Mac Studio, which is not connected."];
  const says = (gone, names, reason) => BD.refusedSays("Your Browser", gone, names, reason);
  assert.deepEqual(says([chrome], "Dia", "Mac Studio is away"), { text, subtitle: `${left} Mac Studio is away.`, heard: `${text} ${left} Mac Studio is away.` });
  assert.equal(BD.stoppedSays([chrome], "Dia", "").lead, `${text} ${left}`, "the confirm's own words");
  assert.deepEqual(says([{ ...chrome, left: "" }], "Dia", ""), { text, heard: text }, "nothing left and no reason: how things stand is all of it");
  // Nothing had gone: the whole of it still stands, and why where the hub said.
  assert.deepEqual(says([], "Chrome", "Mac Studio is away"), { text: "Your Browser did not disconnect.", subtitle: "Mac Studio is away.", heard: "Your Browser did not disconnect. Mac Studio is away." });
  assert.deepEqual(says([], "Chrome", ""), { text: "Your Browser did not disconnect.", heard: "Your Browser did not disconnect." });
});

test("Your Browser disconnected is one toast: what is still true of an earlier refusal is under it, whose it is", () => {
  const chrome = { names: "Chrome", one: true, left: " Its sign-in is still on Studio server, which is not connected.", of: "your-browser" };
  const dia = { names: "Dia", one: true, left: "", of: "dia" };
  const text = "Your Browser disconnected";
  const subtitle = "Chrome's sign-in is still on Studio server, which is not connected.";
  assert.deepEqual(BD.doneSays("Your Browser", [dia]), { text, heard: text }, "nothing left: an ordinary toast, for an ordinary time");
  assert.deepEqual(BD.doneSays("Your Browser", [chrome, dia]), { text, subtitle, heard: `${text}. ${subtitle}`, duration: 10_000, data: { full: "1" } }, "as long as the refusal it takes the place of, and never cut short");
  assert.equal(BD.doneSays("Your Browser", [chrome]).subtitle, subtitle, "named though it is the only one");
  assert.equal(BD.doneSays("Your Browser", [chrome, { ...chrome }]).subtitle, subtitle, "said once");
  // Refused again after the page was left: the toast that takes the earlier one's place says what that one had.
  assert.equal(BD.refusedSays("Your Browser", [chrome], "Dia", "").subtitle, subtitle);
  // Chrome paired again since: its old sign-in is still there, and it is never called disconnected.
  const back = { ...chrome, again: true };
  assert.deepEqual(BD.refusedSays("Your Browser", [back], "Chrome", ""), { text: "Your Browser did not disconnect.", subtitle, heard: `Your Browser did not disconnect. ${subtitle}` });
  assert.equal(BD.refusedSays("Your Browser", [back, { ...chrome, left: "" }], "Dia", "").text, "Chrome is disconnected. Dia is still connected.", "named once, as this one disconnected it");
  // Read only while the toast that said it is up; that toast then goes, before the one that takes its place.
  const page = source(`${DIR}/BrowserDetail.tsx`);
  assert.match(page, /const earlier = \(isToastOpen\(REFUSED\) \? kept : \[\]\)/);
  // The confirm opened again offers what is left only where some of it went: with every one of them there again, the press is for them all.
  assert.match(page, /const part = gone\.some\(\(g\) => !g\.again\) \? stoppedSays\(gone, names, reason\) : null;/);
  assert.match(page, /late\.done\(\);\n    toast\(doneSays\(e\(\)\.name, \[\.\.\.earlier, \.\.\.gone\]\)\);/);
});

test("why a press was refused is one sentence, the same whether all of it was refused or a part", () => {
  for (const [reason, says] of [["The hub refused it (e2e).", "The hub refused it (e2e)."], ["Mac Studio is away", "Mac Studio is away."], ["Still in use. Stop it first.", "Still in use. Stop it first."], ["", "Not disconnected."], ["bad thr_01MAWQC9Q2NRG325FKBACDQ0XT", "Not disconnected."]]) {
    assert.equal(L.whySays(reason, "Not disconnected"), says);
    assert.doesNotMatch(says, /\.\.$/);
  }
  const reason = "The hub refused it (e2e)";
  assert.equal(L.whySays(reason, ""), BD.stoppedSays([{ names: "Chrome", one: true, left: "" }], "Dia", reason).why, "as the one that stopped part way");
  assert.equal(L.refusedToast("iMessage did not disconnect.", reason).subtitle, "The hub refused it (e2e).", "and as the toast");
  assert.deepEqual(L.refusedToast("iMessage did not disconnect.", ""), { text: "iMessage did not disconnect.", heard: "iMessage did not disconnect." });
  // Every confirm of an integration's and a profile's page says it so.
  for (const f of ["BrowserDetail", "Detail", "Profile"]) assert.doesNotMatch(source(`${DIR}/${f}.tsx`), /set(?:Why|AskWhy|MoveWhy)\((?:plainWords\(|reason\b|said\))/, f);
});

test("a refusal that comes with the confirm closed is said in a toast, then once by the confirm; one from before the page was left keeps its toast", () => {
  const said = L.refusedToast("iMessage did not disconnect.", "Mac Studio is away");
  const make = () => {
    Object.assign(kit, { up: [], down: [], cleanups: [], moves: [] });
    const x = { open: true };
    Object.assign(x, { late: L.lateAnswer({ id: () => "refused:x", open: () => x.open }), leave: kit.cleanups[0] });
    x.late.pressed();
    return x;
  };
  let x = make();
  x.late.refused(["k"], said);
  assert.equal(kit.up.length, 0, "open: the confirm alone says it");
  assert.equal(x.late.opened(["k"]), false);
  x.open = false;
  x.late.refused(["k"], said);
  assert.deepEqual(kit.up.map((t) => [t.id, t.text, t.subtitle, t.tone, t.duration]), [["refused:x", said.text, "Mac Studio is away.", "fault", 10_000]]);
  assert.equal(x.late.opened(["k"]), true, "opened: it says it");
  assert.deepEqual(kit.down, ["refused:x"], "and the toast gives way");
  assert.equal(x.late.opened(["k"]), false, "once");
  assert.equal(kit.down.length, 1);
  // Something connected since: another press, which says nothing of the last one, so its toast stays.
  x.late.refused(["k"], said);
  assert.equal(x.late.opened(["k", "k2"]), false);
  assert.equal(kit.down.length, 1);
  // The page left with the confirm open: a toast; the page made again knows nothing of it, and leaves it up.
  x = make();
  x.leave();
  x.late.refused(["k"], said);
  assert.equal(kit.up.length, 1);
  const again = L.lateAnswer({ id: () => "refused:x", open: () => false });
  assert.equal(again.opened(["k"]), false);
  assert.deepEqual(kit.down, []);
});

test("a late refusal's toast goes up under what was pressed, though its row has gone or the page is another's by then", () => {
  Object.assign(kit, { up: [], down: [], cleanups: [], moves: [] });
  let p = { id: "ipr_a" };
  const late = L.lateAnswer({ id: () => L.refusedId(p.id), open: () => false });
  const said = L.refusedToast("The Second Mac profile was not removed.");
  late.pressed();
  p = { id: "ipr_b" };
  late.refused(["ipr_a"], said);
  p = undefined;
  late.refused(["ipr_a"], said);
  assert.equal(late.opened(["ipr_a"]), true, "read of nothing that is gone");
  assert.deepEqual([kit.up.map((t) => t.id), kit.down], [["refused:ipr_a", "refused:ipr_a"], ["refused:ipr_a"]]);
  // The page's own words are read before the call too: nothing of `props` after it.
  const go = /const go = async \(\) => \{[^]*?\n  \};/.exec(source(`${DIR}/Profile.tsx`))[0];
  const after = go.slice(go.indexOf("const still = stayed();"));
  assert.ok(after.length > 200);
  assert.doesNotMatch(after, /props\.(?!go\()|\bpair\(\)|\blast\(\)/);
});

test("done after a refusal: the old toast goes, whichever page put it up", () => {
  Object.assign(kit, { up: [], down: [], cleanups: [], moves: [] });
  const make = () => L.lateAnswer({ id: () => L.refusedId("imessage"), open: () => false });
  const one = make();
  one.pressed();
  one.refused(["k"], L.refusedToast("iMessage did not disconnect."));
  // The page left and come back to, and pressed again there: that one knows only the id.
  const two = make();
  assert.equal(two.opened(["k"]), false);
  assert.deepEqual(kit.down, [], "it stays while it still holds");
  two.pressed();
  two.done(L.refusedId("ipr_1"));
  assert.deepEqual(kit.down, ["refused:imessage", "refused:ipr_1"], "and a Remove's of a profile that went with it");
  one.done();
  assert.equal(one.opened(["k"]), false, "nor said by the confirm");
  // Each before its own toast, and the last profile's Remove takes the integration's down too.
  assert.match(source(`${DIR}/Detail.tsx`), /late\.done\(\.\.\.profiles\.map\(\(p\) => refusedId\(p\.id\)\)\);[^]*?toast\(doneToast\(done, left/);
  assert.match(source(`${DIR}/Profile.tsx`), /late\.done\(\.\.\.\(wasLast \? \[refusedId\(entry\.id\)\] : \[\]\)\);[^]*?toast\(doneToast\(done, left/);
  // Its browsers' own refusals go with each backend as it goes, by their ids alone, before its toast.
  assert.match(source(`${DIR}/BrowserDetail.tsx`), /gone\.push\([^\n]*\n[^]*?for \(const p of s\.ps\) dismissToast\(refusedId\(p\.id\)\);\n    \}[^]*?toast\(doneSays/);
});

test("what is done takes the member on only where they still are: read from the app's place, not from the page's cleanup", () => {
  kit.moves = [];
  kit.cleanups = [];
  const late = L.lateAnswer({ id: () => "refused:x", open: () => true });
  const stayed = late.pressed();
  kit.cleanups[0]();
  assert.equal(stayed(), true, "its rows gone, and the page's part with them: still there");
  const left = late.pressed();
  kit.moves[1]();
  assert.equal(left(), false, "gone elsewhere, or there and back");
  for (const f of ["BrowserDetail", "Detail", "Profile"]) {
    const page = source(`${DIR}/${f}.tsx`);
    assert.equal((page.match(/if \(still\) props\.go\("integrations"/g) ?? []).length, 1, f);
    assert.doesNotMatch(page, /\n\s+props\.go\("integrations"/, `${f}: never without asking`);
  }
});

test("a card names a connection and its profile without saying a name twice, where Pill wrote the label by the machine", () => {
  const [IM, GH] = ["imessage", "github"].map((id) => C.entryOf(CAT, id));
  const says = (name, e, p) => [C.connectedAs(name, e, p), R.profileSays(p, e)];
  assert.deepEqual(says("iMessage", IM, { name: "Editing Mac", account_label: "iMessage on Editing Mac" }), ["iMessage on Editing Mac", "Editing Mac"], "named after its Mac");
  assert.deepEqual(says("Your Browser", YB, { name: "Chrome", account_label: "Chrome on Studio server", fields: { browser_name: "Chrome" } }), ["Chrome on Studio server", "Chrome on Studio server"]);
  for (const label of ["Dia on Studio server", "Dia Browser on Studio server"]) assert.deepEqual(says("Your Browser", DIA, { name: "Dia", account_label: label }), ["Dia on Studio server", "Dia on Studio server"], label);
  // A name the member gave is said beside it; an account, and the member's own label, as they were.
  assert.deepEqual(says("iMessage", IM, { name: "Venue", account_label: "iMessage on Editing Mac" }), ["iMessage on Editing Mac", "Venue, iMessage on Editing Mac"]);
  assert.deepEqual(says("iMessage", IM, { name: "Editing Mac", account_label: "Client work" }), ["iMessage as Client work", "Editing Mac, Client work"]);
  assert.deepEqual(says("GitHub", GH, { name: "Personal", account_label: "okafor-at-home" }), ["GitHub as okafor-at-home", "Personal, okafor-at-home"]);
  assert.deepEqual(says("GitHub", GH, { name: "Northfield", account_label: "GitHub on Northfield" }), ["GitHub as GitHub on Northfield", "Northfield, GitHub on Northfield"], "an account, no machine's");
  assert.deepEqual(says("GitHub", GH, { name: "Personal" }), ["", "Personal"]);
  assert.equal(C.connectedAs("GitHub", GH, undefined), "");
  assert.equal(R.profileSays({ name: "Editing Mac", account_label: "iMessage on Editing Mac" }), "Editing Mac, iMessage on Editing Mac", "the catalog not come yet: as it is kept");
});

test("Dia's own page says Dia, never Dia Browser, as it is removed; every other integration keeps its name", () => {
  const p = { name: "Dia" };
  assert.equal(P.removeSays(DIA, undefined, p, true, "Mac Studio").title, "Disconnect Dia?");
  assert.match(P.removeSays(DIA, undefined, p, false, "Mac Studio").lead, /Other Dia profiles stay\.$/);
  assert.equal(P.removeSays(CAT.find((e) => e.id === "imessage"), undefined, { name: "Mac Studio" }, true, "Mac Studio").title, "Disconnect iMessage?");
  const go = /const go = async \(\) => \{[^]*?\n  \};/.exec(source(`${DIR}/Profile.tsx`))[0];
  assert.match(go, /const name = goesAs\(entry, p, others\(\)\);[^]*await /, "read before the call, as the rows go from under it");
  assert.equal(P.goesAs(DIA, p, false), "Dia");
  assert.deepEqual([false, true].map((others) => P.goesAs(YB, { name: "Chrome" }, others)), ["Your Browser", "Chrome"], "Chrome alone, where Dia stays connected");
  assert.doesNotMatch(go, /entry\.name/, "its toasts too");
});

test("a profile's Remove waits for the profiles, as Disconnect does: one of two is never taken for the last", () => {
  const page = source(`${DIR}/Profile.tsx`);
  const remove = page.slice(page.indexOf("function Remove("));
  assert.match(remove, /if \(!rows\.profilesLoaded\(\)\) return;[^]*?const wasLast = last\(\);/, "before the last is told");
  assert.match(remove, /label=\{rows\.profilesLoaded\(\) && last\(\) \? `Disconnect \$\{goesAs\(props\.entry, props\.p, others\(\)\)\}` : pair\(\) \? "Revoke pairing" : "Remove profile"\}\n\s+disabled=\{!rows\.profilesLoaded\(\)\}/);
  assert.match(remove, /busy=\{busy\(\) \|\| !rows\.profilesLoaded\(\)\}/);
  assert.match(source(`${DIR}/Detail.tsx`), /const ok = \(\) => \(rows\.profilesLoaded\(\) \? says\(\)\.ok : "Disconnect"\);/, "and Disconnect is called that from the first");
});

test("a machine renamed since: what Pill wrote by its name says the new one, and nothing the member or a vendor wrote changes", () => {
  const IM = CAT.find((e) => e.id === "imessage");
  const GH = CAT.find((e) => e.id === "github");
  const now = [{ ...MAC, name: "Editing Mac" }];
  const one = (e, name, account_label, more = {}, machines = now) => {
    const [p] = C.profilesNow(e, { default_node_id: "nod_mac" }, [{ name, account_label, node_id: "nod_mac", ...more }], machines);
    return [p.name, p.account_label];
  };
  assert.deepEqual(one(IM, "Mac Studio", "iMessage on Mac Studio"), ["Editing Mac", "iMessage on Editing Mac"], "made under its machine's name");
  assert.deepEqual(one(IM, "Mac Studio", "iMessage on Mac Studio", { node_id: undefined }), ["Editing Mac", "iMessage on Editing Mac"], "on the connection's machine");
  assert.deepEqual(one(IM, "Work", "iMessage on Mac Studio"), ["Work", "iMessage on Editing Mac"], "a name the member gave stays");
  assert.deepEqual(one(IM, "Mac Studio", "Client work"), ["Mac Studio", "Client work"], "a label the member chose stays, and so its name");
  assert.deepEqual(one(YB, "Chrome", "Chrome on Mac Studio", { fields: { browser_name: "Chrome" } }), ["Chrome", "Chrome on Editing Mac"], "a paired browser");
  assert.deepEqual(one(YB, "Client", "Chrome on Mac Studio", { fields: { browser_name: "Chrome" } }), ["Client", "Chrome on Editing Mac"]);
  assert.deepEqual(one(GH, "GitHub", "GitHub on Northfield"), ["GitHub", "GitHub on Northfield"], "an account's own words");
  assert.deepEqual(one(IM, "Mac Studio", undefined), ["Mac Studio", undefined]);
  assert.deepEqual(one(IM, "Mac Studio", "iMessage on Mac Studio", {}, []), ["Mac Studio", "iMessage on Mac Studio"], "its machine not listed");
  assert.equal(C.shownProfileName("dia", { name: one(DIA, "Mac Studio", "Dia Browser on Mac Studio")[0], account_label: "Dia Browser on Editing Mac" }), "Dia");
  assert.equal(P.accountSays(DIA, { name: "Work", account_label: one(DIA, "Work", "Dia on Mac Studio")[1] }, "Editing Mac"), "Dia on Editing Mac", "under a name of its own, the machine as it is called now");
  const same = [{ name: "Mac Studio", account_label: "iMessage on Mac Studio", node_id: "nod_mac" }];
  assert.equal(C.profilesNow(IM, undefined, same, [MAC]), same, "nothing renamed: the same list, so nothing is drawn again");
  // The Connected list and a machine's and a project's rows call it what its page does.
  const row = A.builtInStates(CAT, [conn("imessage", "nod_mac")], [prof("imessage", "i1", "Mac Studio", "nod_mac", { account_label: "iMessage on Mac Studio" })], now, 0)[0];
  assert.deepEqual(row.ps.map((p) => p.name), ["Editing Mac"]);
  for (const f of ["settings/Integrations.tsx", "settings/Places.tsx", "settings/ProjectParts.tsx", `${DIR}/SetupSheet.tsx`, `${DIR}/Detail.tsx`, `${DIR}/Profile.tsx`]) assert.match(source(f), /profilesNow\(e/, f);
});

test("nothing paired yet: Health's Pair browser is the one way to it; Add browser comes once there is one, or another fix is first", () => {
  const [yb, dia] = sidesOf();
  const none = healthOf({ ...yb, ps: [] });
  assert.equal(BD.pairsFirst([none]), true);
  assert.equal(BD.pairsFirst([none, healthOf(dia)]), true, "beside a well Dia: both would open the same sheet");
  assert.equal(BD.pairsFirst([healthOf(yb), healthOf(dia)]), false);
  assert.equal(BD.pairsFirst([healthOf({ ...yb, ps: yb.ps.map((p) => ({ ...p, auth_state: "expired" })) })]), false, "Pair again is another step");
  assert.equal(BD.pairsFirst([none, healthOf({ ...dia, ps: [{ ...dia.ps[0], auth_state: "permission_revoked" }] })]), false, "Dia's Allow again is said first");
  const page = source(`${DIR}/BrowserDetail.tsx`);
  assert.match(page, /const came = useCameOnce\(rows\.profilesLoaded\);\s*const reading = \(\) => !all\(\)\.length && !came\(\);/);
  assert.match(source(`${DIR}/Detail.tsx`), /const came = useCameOnce\(rows\.profilesLoaded\);\s*const reading = \(\) => !profiles\(\)\.length && !came\(\);/);
  // What takes a browser away waits for a row still on its way, so never reads the one that stays said.
  assert.equal(page.match(/rows\.profilesLoaded\(\)/g).length, 4, "Disconnect's press, its confirm and its call");
  assert.equal(source(`${DIR}/Detail.tsx`).match(/rows\.profilesLoaded\(\)/g).length, 4, "and every other integration's");
  assert.match(page, /<Show when=\{!reading\(\) && listed\(\)\.length\}/, "nor a Dia whose profile has not come said to be Disconnected");
  assert.match(page, /line=\{withReason\(listedName\(machines, r\(\)\.node\), s\(\)\.detail\)/, "nor a machine said to be gone before they have come");
  assert.match(page, /fallback=\{reading\(\) \? null : <LEmpty text="None paired yet" \/>\}/, "never said before the profiles have come");
});

test("a browser's name is said as it is, whatever is in it", () => {
  for (const name of ["Cash$", "$&", "$'", "$1"]) {
    const gone = { names: name, one: true, left: " Its sign-in is still on Mac Studio, which is not connected." };
    assert.equal(BD.leftAcross([gone], true), ` ${name}'s sign-in is still on Mac Studio, which is not connected.`);
  }
});

test("Disconnect before the press says what it will do, and always names something", () => {
  assert.equal(BD.disconnectSays("Dia", "Mac Studio and MacBook", false), "This disconnects Dia on Mac Studio and MacBook, and stops any work agents have open there.");
  assert.equal(BD.disconnectSays("Chrome and Dia", "Mac Studio", true), "This disconnects Chrome and Dia on Mac Studio, and stops any work agents have open there. The extension stays in each browser until you remove it there.");
  // Nothing paired and no Dia: Your Browser itself, on its connection's own machine, and no extension to speak of.
  assert.equal(BD.disconnectSays("Your Browser", "Mac Studio", false), "This disconnects Your Browser on Mac Studio, and stops any work agents have open there.");
  assert.equal(BD.disconnectSays("Your Browser", "", false), "This disconnects Your Browser, and stops any work agents have open there.", "on no machine: none is made up");
  const page = source(`${DIR}/BrowserDetail.tsx`);
  assert.match(page, /disconnectSays\(browsersSay\(props\.sides\) \|\| e\(\)\.name, host\(\), !!pair\(\)\?\.ps\.length\)/);
});

test("Your Browser with none paired yet is \"Other browsers\" on its Runs on, small inside a sentence", () => {
  assert.match(source(`${DIR}/BrowserDetail.tsx`), /as=\{browsersSay\(\[s\(\)\]\) \|\| OTHER_BROWSERS\(\)\}/);
  assert.match(source(`${DIR}/Detail.tsx`), /title=\{`Let other machines use \$\{browsersIn\(props\.as\)\}\?`\}/);
  assert.deepEqual([C.OTHER_BROWSERS(), C.browsersIn(C.OTHER_BROWSERS()), C.browsersIn("Chrome and Brave")], ["Other browsers", "other browsers", "Chrome and Brave"]);
});

test("Dia's consent says what its manifest does: change one, and the other is read again", async () => {
  const X = await loadTsx(`${DIR}/ExtensionPairSetup`, { "./catalog": C, "./browserPick": B });
  const S = await loadTsx(`${DIR}/SetupSheet`, { "./catalog": C, "./browserPick": B, "./ExtensionPairSetup": X });
  const m = BUNDLED_MANIFESTS.find((x) => x.id === "dev.pill.dia");
  const debug = m.tips.find((t) => t.title === "Debug mode").text;
  const levels = m.tips.find((t) => t.title === "What each level can do").text;
  const first = YB.setup.extension_pair.trust_disclosure[0];
  const std = S.diaConsent({ first, machine: "Mac Studio", standard: true });
  const ro = S.diaConsent({ first, machine: "Mac Studio", standard: false });
  assert.match(std[0], /^Agents work in your own Dia on Mac Studio, signed in as you\./);
  // Each claim, in the manifest's words and in the sheet's.
  assert.match(m.about, /work in a background Dia window of their own/);
  assert.match(m.about, /your own windows and tabs stay untouched/);
  assert.match(debug, /Standard action then quits and reopens Dia in debug mode/);
  assert.match(debug, /your tabs come back/);
  assert.match(debug, /any program on this Mac can reach your signed-in profiles/);
  assert.match(levels, /Read-only [^.]*never opens, quits or restarts Dia/);
  assert.deepEqual(std.slice(1), ["They work in a background window of their own.", "Standard can quit and reopen Dia in debug mode; your tabs come back. While that is on, any program on Mac Studio can reach your Dia sign-ins."]);
  assert.deepEqual(ro.slice(1), ["They work in a background window of their own, so your windows and tabs stay untouched."]);
  assert.doesNotMatch([...std, ...ro].join(" "), /this Mac/);
});

test("Dia's profile page says Dia by one name, however its row was named", () => {
  const page = source(`${DIR}/Profile.tsx`);
  assert.match(page, /const name = p \? shownProfileName\(entry\(\)!\.id, p\) : "";\s*return p && name !== p\.name \? \{ \.\.\.p, name \} : p;/);
});

test("Dia's Account is left out where it says the page's title and Machine row again, and kept where it says more", () => {
  const says = (e, name, account_label, machine = "Mac Studio", loaded = true) => P.accountSays(e, { name, account_label }, machine, loaded);
  assert.equal(says(DIA, "Dia", "Dia on Mac Studio"), "");
  assert.equal(says(DIA, "Dia", "Dia Browser on Mac Studio"), "", "as its older sheet named it");
  // A machine renamed since keeps its old name in the label Pill wrote (`node.rename` changes the machine's row alone).
  assert.equal(says(DIA, "Dia", "Dia on Old Mac"), "", "its machine's old name");
  assert.equal(says(DIA, "Dia", "Dia Browser on Old Mac"), "", "its older sheet's, renamed since");
  assert.equal(says(DIA, C.shownProfileName("dia", { name: "Old Mac", account_label: "Dia Browser on Old Mac" }), "Dia Browser on Old Mac"), "", "and its profile named after that machine");
  for (const own of ["Client work", "Dia", "Dia for client work", "sam@example.com"]) assert.equal(says(DIA, "Dia", own), own, "a label the member chose");
  assert.equal(says(DIA, "Work", "Dia on Old Mac"), "Dia on Old Mac", "under a name the member gave, as it was written");
  // Only where Pill writes the label: another integration's is the account that answered.
  const GH = C.entryOf(CAT, "github");
  assert.ok(DIA.local && !GH.local);
  assert.equal(says(GH, "GitHub", "GitHub on Northfield"), "GitHub on Northfield");
  assert.equal(says(DIA, "Work", "Dia on Mac Studio"), "Dia on Mac Studio", "a name the member gave: the title does not say Dia");
  assert.equal(says(DIA, "Dia", "Dia on Mac Studio", ""), "Dia on Mac Studio", "no Machine row to say it");
  assert.equal(says(DIA, "Dia", "Dia on Mac Studio", "", false), "", "its machines not read yet: it waits, never comes and goes");
  assert.equal(says(C.entryOf(CAT, "github"), "Work", "octo@example.com", "", false), "octo@example.com");
  assert.equal(says(DIA, "Dia", undefined), "");
  assert.equal(says(C.entryOf(CAT, "github"), "Work", "octo@example.com"), "octo@example.com");
});

test("a command's words wrap between them, a name with a hyphen whole, and copy as they are", async () => {
  const { wordsOf } = await loadTsx(`${DIR}/SetupGuide`, { "./catalog": C });
  const steps = C.entryOf(CAT, "ocrmypdf").setupStepItems.flatMap((s) => s.copy ?? []);
  assert.ok(steps.some((v) => /\btesseract-ocr\b/.test(v)));
  for (const v of [...steps, " a  b-c ", "https://example.com/a-b", ""]) assert.equal(wordsOf(v).join(""), v, "every letter and space between");
  assert.deepEqual(wordsOf("sudo apt install tesseract-ocr"), ["sudo", " apt", " install", " tesseract-ocr"]);
});

test("Your Browser's setup note says only what its page's intro does not", () => {
  assert.equal(YB.setupNote, "Pick a browser to pair its extension or allow local access.");
  assert.match(BUNDLED_MANIFESTS.find((x) => x.id === "dev.pill.your-browser").about, /window of their own/);
});

test("access across both: one level said once; at two levels, which browser has which; Dia before profiles counts as Dia (M3)", () => {
  const [yb, dia] = sidesOf();
  const home = { kind: "home" };
  const pol = (integration, o) => ({ place: home, integration_id: integration, ...o });
  const every = pol("your-browser", { all_profiles: true, max_capability_tier: "standard" });
  assert.equal(C.accessAcross([{ e: YB, policy: every, profiles: yb.ps }, { e: DIA, policy: pol("dia", { all_profiles: true, max_capability_tier: "standard" }), profiles: dia.ps }]), "Every profile, standard");
  assert.equal(C.accessAcross([{ e: YB, policy: every, profiles: yb.ps }, { e: DIA, policy: undefined, profiles: dia.ps }]), "Chrome and Brave, standard", "Dia, added after, has none");
  const diaRo = pol("dia", { all_profiles: false, max_capability_tier: "read_only", profiles: [{ profile: "d1", max_capability_tier: "read_only" }] });
  assert.equal(C.accessAcross([{ e: YB, policy: every, profiles: yb.ps }, { e: DIA, policy: diaRo, profiles: dia.ps }]), "Chrome and Brave, standard; Dia, read-only");
  assert.doesNotMatch(C.accessAcross([{ e: YB, policy: every, profiles: yb.ps }, { e: DIA, policy: diaRo, profiles: dia.ps }]), /·/, "no mid-dot");
  assert.equal(C.accessAcross([{ e: YB, policy: undefined, profiles: yb.ps }, { e: DIA, policy: undefined, profiles: dia.ps }]), "No access");
  assert.equal(C.accessAcross([{ e: YB, policy: undefined, profiles: yb.ps }, { e: DIA, policy: pol("dia", { all_profiles: true, max_capability_tier: "read_only" }), profiles: [] }]), "Dia, read-only", "a Dia with no profile row");
  // Your Browser connected with no browser paired yet is the browsers paired later: a capital only where it starts.
  const bare = { e: YB, policy: every, profiles: [] };
  assert.equal(C.accessAcross([bare, { e: DIA, policy: undefined, profiles: dia.ps }]), "Other browsers, standard");
  const diaStd = pol("dia", { all_profiles: false, profiles: [{ profile: "d1", max_capability_tier: "standard" }] });
  assert.equal(C.accessAcross([bare, { e: DIA, policy: diaStd, profiles: dia.ps }]), "Other browsers and Dia, standard");
  assert.equal(C.accessAcross([{ e: DIA, policy: diaStd, profiles: dia.ps }, bare]), "Dia and other browsers, standard");
  assert.equal(C.accessAcross([bare, { e: DIA, policy: diaRo, profiles: dia.ps }]), "Other browsers, standard; Dia, read-only");
  // Dia on two Macs: said once at one level; at two, how many, as its name alone would not say which has which.
  const two = [prof("dia", "d1", "Dia", "nod_mac"), prof("dia", "d2", "Dia", "nod_mac2")];
  assert.equal(C.accessAcross([{ e: YB, policy: undefined, profiles: yb.ps }, { e: DIA, policy: pol("dia", { all_profiles: true, max_capability_tier: "standard" }), profiles: two }]), "Dia, standard");
  const split = pol("dia", { all_profiles: false, profiles: [{ profile: "d1", max_capability_tier: "standard" }, { profile: "d2", max_capability_tier: "read_only" }] });
  assert.equal(C.accessAcross([{ e: YB, policy: undefined, profiles: yb.ps }, { e: DIA, policy: split, profiles: two }]), "2 profiles");
});

test("before the profiles have come: nothing is said of a place given any of them, and it folds with none given nothing", () => {
  const some = (integration, ...ids) => ({ integration_id: integration, all_profiles: false, profiles: ids.map((profile) => ({ profile, max_capability_tier: "standard" })) });
  const whole = (integration) => ({ integration_id: integration, all_profiles: true, max_capability_tier: "standard" });
  const parts = (yb, dia) => [{ e: YB, policy: yb, profiles: [] }, { e: DIA, policy: dia, profiles: [] }];
  assert.equal(C.accessAcross(parts(some("your-browser", "p1")), false), "", "never No access");
  assert.equal(C.accessAcross(parts(whole("your-browser")), false), "", "never Other browsers");
  assert.equal(C.accessAcross(parts(whole("your-browser"), whole("dia")), false), "Every profile, standard", "true whatever they are");
  assert.equal(C.accessAcross(parts(), false), "No access");
  assert.equal(C.accessAcross(parts(some("your-browser"), undefined), false), "No access", "given none of them");
  assert.equal(C.accessAcross(parts(some("your-browser", "p1"))), "No access", "come, and gone");
  const keys = [parts(), parts(some("your-browser", "p1")), parts(some("your-browser", "p2"))].map((x) => C.accessKeyAcross(x, false));
  assert.equal(new Set(keys).size, 3);
});

test("before the machines have come, the Added list calls none gone: neither its state nor where it runs", () => {
  const profiles = [prof("your-browser", "p1", "Chrome", "nod_mac"), prof("dia", "d1", "Dia", "nod_mac")];
  const conns = [conn("your-browser", "nod_mac"), conn("dia", "nod_mac"), conn("github", "nod_mac")];
  const read = (loaded) => A.builtInStates(CAT, conns, profiles, [], 0, false, loaded).map((x) => [x.e.id, x.state.word, C.backendsRunOn(x.members, [], loaded)]);
  assert.deepEqual(read(false), [["your-browser", "Connected", ""], ["github", "Disconnected", ""]]);
  assert.deepEqual(read(true), [["your-browser", "Needs attention", "A machine that is gone"], ["github", "Needs attention", "A machine that is gone"]]);
  assert.deepEqual(A.builtInStates(CAT, conns, profiles, [], 0, false), A.builtInStates(CAT, conns, profiles, [], 0, false, true), "left out, they have come");
  // A browser that did not answer is said all the same; its machine only once it has a name.
  const mute = (loaded, machines = []) => C.health(YB, conns[0], [profiles[0]], machines, 0, () => false, false, loaded);
  assert.deepEqual([mute(false).status, mute(false).facts], ["Not answering", []]);
  assert.doesNotMatch(mute(false).why, /gone/);
  assert.deepEqual(mute(false, [MAC]).facts, [{ name: "Machine", value: "Mac Studio" }], "one that has come is read as ever");
  assert.equal(C.health(YB, conns[0], [profiles[0]], [{ ...MAC, connected: false }], 0, undefined, false, false).status, "Not answering", "and one that is away is away");
});

test("every screen that reads a state says whether the machines have come", () => {
  for (const [file, calls] of [["Area.tsx", 4], ["BrowserDetail.tsx", 1], ["Detail.tsx", 2], ["PluginDetail.tsx", 1], ["ThreadSuggestCard.tsx", 1], ["../Places.tsx", 2]]) {
    const src = source(`${DIR}/${file}`).replace(/\/\*[^]*?\*\//g, "");
    const reads = src.split("\n").filter((l) => /\b(?:health|integrationHealth|pluginHealth|builtInStates)\((?!\))/.test(l) && !/^export function|^import/.test(l));
    assert.ok(reads.length >= calls, `${file}: ${reads.length} reads`);
    for (const l of reads.filter((x) => !x.includes("const h = createMemo(() => healthAcross("))) assert.match(l, /machines\.loaded\(\)|machinesLoaded|, (?:loaded|here)\)/, `${file}: ${l.trim().slice(0, 160)}`);
  }
});

test("access to Dia on one of two Macs says which; on both, Dia once: on its page and in a project's row", () => {
  const MACS = { nod_mac: "Mac Studio", nod_mac2: "MacBook" };
  const on = (p) => MACS[p.node_id];
  const profiles = [prof("dia", "d1", "Dia", "nod_mac"), prof("dia", "d2", "Dia", "nod_mac2")];
  const named = (...of) => ({ place: { kind: "home" }, integration_id: "dia", all_profiles: false, profiles: of.map(([profile, max_capability_tier = "standard"]) => ({ profile, max_capability_tier })) });
  const page = (policy) => C.accessAcross([{ e: YB, policy: undefined, profiles: sidesOf()[0].ps, on }, { e: DIA, policy, profiles, on }]);
  const row = (policy) => C.accessSays(policy, profiles, on);
  for (const says of [page, row]) {
    assert.equal(says(named(["d1"], ["d2"])), "Dia, standard", "never Dia and Dia");
    assert.equal(says(named(["d2"])), "Dia on MacBook, standard");
    assert.equal(says(named()), "No access");
  }
  // At two levels each says its own, in a project's row as on the page.
  for (const says of [page, row]) assert.equal(says(named(["d1"], ["d2", "read_only"])), "Dia on Mac Studio, standard; Dia on MacBook, read-only");
  // With no machine to tell them by, and for every other integration, how many.
  assert.equal(C.accessSays(named(["d1"], ["d2", "read_only"]), profiles), "2 profiles");
  // Two levels go under the row's name, where they wrap whole; one stays at its end.
  assert.deepEqual(C.accessInRow(row(named(["d1"], ["d2", "read_only"]))), { line: "Dia on Mac Studio, standard; Dia on MacBook, read-only" });
  assert.deepEqual([C.accessInRow("Dia, standard"), C.accessInRow("No access")], [{ value: "Dia, standard" }, { value: "No access" }]);
  // With a browser of Your Browser's beside it, and on the only Mac there is, as before.
  const chrome = { place: { kind: "home" }, integration_id: "your-browser", all_profiles: false, profiles: [{ profile: "p1", max_capability_tier: "standard" }] };
  assert.equal(C.accessAcross([{ e: YB, policy: chrome, profiles: sidesOf()[0].ps, on }, { e: DIA, policy: named(["d2"]), profiles, on }]), "Chrome and Dia on MacBook, standard");
  assert.equal(C.accessSays(named(["d1"]), [profiles[0]], on), "Dia, standard");
});

test("Access folds as every other integration's does, a place alike only where it is on both backends", async () => {
  const { accessGroups } = await load(`${DIR}/AccessRows`, { "../../ui": "", "../DetailParts": "", "../Form": "" });
  const [yb, dia] = sidesOf();
  const every = (max_capability_tier) => ({ all_profiles: true, max_capability_tier });
  const named = (...ids) => ({ all_profiles: false, profiles: ids.map((profile) => ({ profile, max_capability_tier: "standard" })) });
  const at = (i, y, d) => {
    const parts = [{ e: YB, policy: y, profiles: yb.ps }, { e: DIA, policy: d, profiles: dia.ps }];
    return { pl: { key: `prj_${i}`, name: `Project ${i}`, place: { kind: "project", project: `prj_${i}` } }, says: C.accessAcross(parts), alike: C.accessKeyAcross(parts) };
  };
  const split = (list) => { const g = accessGroups(list); return [g.apart.map((x) => x.pl.key), g.same.map((x) => x.pl.key), g.says]; };
  // Seven places, five with nothing: one row for those, the two given something apart.
  assert.deepEqual(split([at(0, every("standard"), undefined), at(1), at(2), at(3), at(4), at(5), at(6, undefined, every("standard"))]), [["prj_0", "prj_6"], ["prj_1", "prj_2", "prj_3", "prj_4", "prj_5"], "No access"]);
  // The same on Your Browser, but Dia given to some alone: never one row.
  const both = [0, 1, 2, 3, 4, 5, 6, 7].map((i) => at(i, every("standard"), i < 4 ? every("standard") : undefined));
  assert.deepEqual(split(both).slice(0, 2), [["prj_4", "prj_5", "prj_6", "prj_7"], ["prj_0", "prj_1", "prj_2", "prj_3"]]);
  // By name is not the whole of it, though both read "Chrome and Brave, standard": a browser added later is in one alone.
  const how = [0, 1, 2, 3, 4, 5, 6, 7].map((i) => at(i, i < 4 ? every("standard") : named("p1", "p2"), undefined));
  assert.deepEqual([...new Set(how.map((x) => x.says))], ["Chrome and Brave, standard"]);
  assert.equal(split(how)[1].length, 4);
  // Six places: a row each, as before.
  assert.deepEqual(split([0, 1, 2, 3, 4, 5].map((i) => at(i)))[1], []);
  // One backend alone reads as its own page would.
  for (const p of [undefined, every("read_only"), named("p1")]) assert.equal(C.accessKeyAcross([{ e: YB, policy: p, profiles: yb.ps }]), C.accessKey(p, yb.ps));
});

test("What runs: Dia's tool is Pill's, its repository's owner never said", () => {
  assert.equal(DIA.runs.by, "Pill");
  assert.equal(C.byOf({ upstream_repo: "https://github.com/pill-tech/pill-dia-mcp" }), "Pill");
  assert.equal(C.byOf({ upstream_repo: "https://github.com/Tencent/BrowserSkill" }), "Tencent");
  assert.equal(C.byOf({ upstream_repo: "https://github.com/constructor/x" }), "constructor", "never a prototype's key");
  assert.equal(C.byOf({}), "");
  assert.deepEqual([C.backendName(DIA), C.backendName(YB)], ["Dia", "Your Browser"], "never \"Dia Browser\", never \"Your\"");
});

test("a machine is named only to a hub whose welcome said `extension_pair_node`, and only once it has said so", () => {
  const sheet = source(`${DIR}/SetupSheet.tsx`);
  assert.match(sheet, /const asks = createMemo\(\(\) => \(idle\(\) && machine\(\)\?\.connected && status\(\)\?\.features \? host\(\) : ""\)\);\s*createEffect\(\s*asks,/, "waits for the welcome; through a memo, so a status or health tick asks nothing again");
  const gate = sheet.indexOf("if (!linePairsByNode()) return void");
  const ask = sheet.indexOf("pairPoll(uni.parent.id, undefined, h)");
  assert.ok(gate > 0 && ask > gate, "the gate comes before the read");
  assert.equal(sheet.split("pairPoll(").length, 2, "the one read that names a machine");
  assert.match(source("sync.ts"), /function linePairsByNode\(\): boolean \{\n  return untrack\(status\)\?\.features\?\.includes\("extension_pair_node"\) === true;/);
});

// ------------------------------------------------------------------ the stand-in's mirror of the hub

test("the stand-in reads a new browser's checklist on a machine named outright, as the hub does, and nothing more", () => {
  const empty = { connections: {}, profiles: [], nodes: { nod_a: "Studio" } };
  assert.deepEqual(pairPrecondition(empty, { integration: "your-browser", step: "poll", node: "nod_a" }), { node: "nod_a", profile: null });
  assert.deepEqual(pairPrecondition(empty, { integration: "your-browser", step: "poll", node_id: "nod_a" }), { node: "nod_a", profile: null });
  assert.match(pairPrecondition(empty, { integration: "your-browser", step: "poll", node: "nod_x" }).refused, /no machine/);
  assert.match(pairPrecondition(empty, { integration: "your-browser", step: "poll", node: "nod_a" }, ["nod_a"]).refused, /is away/);
  assert.match(pairPrecondition(empty, { integration: "your-browser", step: "poll", node: "nod_a", profile: "p" }).refused, /^invalid_arg/);
  // A step that acts never takes a machine: it keeps to the connection's, and there is none.
  assert.match(pairPrecondition(empty, { integration: "your-browser", step: "test", node: "nod_a" }).refused, /^pick the machine/);
});
