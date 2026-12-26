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
import { pairPrecondition } from "./integrations-stand-in.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const DIR = "settings/integrations";
const source = (rel) => readFileSync(resolve(SRC, rel), "utf8");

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
const BD = await loadTsx(`${DIR}/BrowserDetail`, { "./catalog": C, "./Detail": D });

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
  const h = BD.healthAcross([unchecked(yb), unchecked(dia)]);
  assert.equal(h.status, "Unchecked");
  assert.equal(h.why, "Chrome, Brave and Dia");
  assert.equal(BD.healthAcross([unchecked(yb), healthOf(dia)]).why, "Chrome and Brave", "Dia connected and well: not named");
  assert.equal(BD.healthAcross([healthOf(yb), healthOf(dia)]).word, "Connected");
  assert.equal(C.nameAll(["A", "B", "C", "D", "E"], "browsers"), "5 browsers");
  assert.equal(C.nameAll(["A"], "browsers"), "A");
});

test("Health's rows say which browser and which machine, as every other integration's do", () => {
  const [yb, dia] = sidesOf();
  const one = { ...yb, ps: [yb.ps[0]] };
  const all = (s, more) => ({ ...s, ps: s.ps.map((p) => ({ ...p, ...more })) });
  const says = (sides) => {
    const h = BD.healthAcross(sides);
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
  // Your Browser connected with no browser paired yet is no browser to name, never "Your".
  const none = healthOf({ ...yb, ps: [] });
  assert.ok(none.h.word && none.h.word !== "Connected", "not usable yet");
  assert.deepEqual(says([none, healthOf(dia)])[1], []);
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

test("access across both: one level said once; at two levels, which browser has which; Dia before profiles counts as Dia (M3)", () => {
  const [yb, dia] = sidesOf();
  const home = { kind: "home" };
  const pol = (integration, o) => ({ place: home, integration_id: integration, ...o });
  const every = pol("your-browser", { all_profiles: true, max_capability_tier: "standard" });
  assert.equal(C.accessAcross([{ policy: every, profiles: yb.ps }, { policy: pol("dia", { all_profiles: true, max_capability_tier: "standard" }), profiles: dia.ps }]), "Every profile, standard");
  assert.equal(C.accessAcross([{ policy: every, profiles: yb.ps }, { policy: undefined, profiles: dia.ps }]), "Chrome and Brave, standard", "Dia, added after, has none");
  const diaRo = pol("dia", { all_profiles: false, max_capability_tier: "read_only", profiles: [{ profile: "d1", max_capability_tier: "read_only" }] });
  assert.equal(C.accessAcross([{ policy: every, profiles: yb.ps }, { policy: diaRo, profiles: dia.ps }]), "Chrome and Brave, standard; Dia, read-only");
  assert.doesNotMatch(C.accessAcross([{ policy: every, profiles: yb.ps }, { policy: diaRo, profiles: dia.ps }]), /·/, "no mid-dot");
  assert.equal(C.accessAcross([{ policy: undefined, profiles: yb.ps }, { policy: undefined, profiles: dia.ps }]), "No access");
  assert.equal(C.accessAcross([{ policy: undefined, profiles: yb.ps }, { policy: pol("dia", { all_profiles: true, max_capability_tier: "read_only" }), profiles: [] }]), "Dia, read-only", "a Dia with no profile row");
});

test("Access folds as every other integration's does, a place alike only where it is on both backends", async () => {
  const { accessGroups } = await load(`${DIR}/AccessRows`, { "../../ui": "", "../DetailParts": "", "../Form": "" });
  const [yb, dia] = sidesOf();
  const every = (max_capability_tier) => ({ all_profiles: true, max_capability_tier });
  const named = (...ids) => ({ all_profiles: false, profiles: ids.map((profile) => ({ profile, max_capability_tier: "standard" })) });
  const at = (i, y, d) => {
    const parts = [{ policy: y, profiles: yb.ps }, { policy: d, profiles: dia.ps }];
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
  for (const p of [undefined, every("read_only"), named("p1")]) assert.equal(C.accessKeyAcross([{ policy: p, profiles: yb.ps }]), C.accessKey(p, yb.ps));
});

test("What runs: Dia's tool is Pill's, its repository's owner never said", () => {
  assert.equal(DIA.runs.by, "Pill");
  assert.equal(C.byOf({ upstream_repo: "https://github.com/pill-tech/pill-dia-mcp" }), "Pill");
  assert.equal(C.byOf({ upstream_repo: "https://github.com/Tencent/BrowserSkill" }), "Tencent");
  assert.equal(C.byOf({ upstream_repo: "https://github.com/constructor/x" }), "constructor", "never a prototype's key");
  assert.equal(C.byOf({}), "");
  assert.equal(BD.shownName(DIA), "Dia");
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
