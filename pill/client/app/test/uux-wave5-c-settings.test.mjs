// Wave U5-C (UNIFIED_SPEC 7.12; section 9's Settings 9 and 10, Deltas 2, 3, 5 and 6; A22): Places, Updates, Cloud
// sandboxes and Integrations restyled in place. No page: the pure parts are read from their sources (a `.tsx` module
// compiled with its JSX and its imports stood in for, the few it needs given for real), and what the screens send
// and say is read from the source text, against the base copy's own list of commands and words (the parity floor).

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";
// The areas each have their own module of tests, run here as one file: Skills and MCP servers, Cloud sandboxes, Updates.
import "./uux-wave5-c/skills-mcp.mjs";
import "./uux-wave5-c/sandboxes.mjs";
import "./uux-wave5-c/updates.mjs";
import { splitList } from "./css-selectors.mjs";
import { AS_MARKUP, asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"), {}, AS_MARKUP);
/** A file's source without its comments. */
const code = (rel) => source(rel).replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`\\])\/\/[^\n]*/g, "$1");

/** Anything: callable, any property, iterable (`const [a, b] = createSignal()` at a module's top). */
const stub = new Proxy(function () {}, {
  get: (_, k) => (k === Symbol.iterator ? function* () { yield stub; yield stub; } : k === Symbol.toPrimitive ? () => "" : stub),
  apply: () => stub,
  construct: () => stub,
});

/**
 * Imports `src/<rel>.tsx` with no page: its JSX made calls to a function that draws nothing, every import stood in for
 * by `stub` but those named in `real` (`{ "../ui": { str } }`). Only what the module does at its top runs.
 */
async function loadTsx(rel, real = {}, ext = "tsx") {
  const js = ts.transpileModule(source(`${rel}.${ext}`), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" },
  }).outputText;
  const deps = `__u5c_${Math.random().toString(36).slice(2)}`;
  globalThis[deps] = { real, stub };
  const body = js
    .replace(/^import\s+["'][^"']+["'];?\s*$/gm, "")
    .replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, names, spec) => {
      const list = names.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
      return `const { ${list.join(", ")} } = new Proxy(globalThis.${deps}.real[${JSON.stringify(spec)}] ?? {}, { get: (t, k) => (k in t ? t[k] : globalThis.${deps}.stub) });`;
    })
    .replace(/^import\s+(\w+)\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, name) => `const ${name} = globalThis.${deps}.stub;`);
  assert.doesNotMatch(body, /^import\s/m, `an import of ${rel} was not stood in for`);
  const out = join(mkdtempSync(join(tmpdir(), "pill-u5c-")), `${rel.replaceAll("/", "__")}.mjs`);
  writeFileSync(out, `const __h = () => null; const __F = () => null;\n${body}`);
  return import(pathToFileURL(out).href);
}

const perm = await load("kit/permission");
const str = (v) => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));
const plural = (n, w) => `${n} ${w}${n === 1 ? "" : "s"}`;
const mid = await loadTsx("files/MidPath");
// The real plainWords (a pure module): a computer use row's repair hint reads through it (cuaDetail).
const refusals = await load("shell/refusals");
// The real computer use rules (a pure module): Places' permission rows are the access panel's (`permissionRow`).
const access = await load("cua/access");
// The real folder access words (a pure module): the File access list says them before a machine's drives.
const folderAccess = await load("settings/folderAccess");
// Why a machine is away, in words (a pure module).
const placesWords = await load("settings/placesWords");
const PLACES_REAL = { "../ui": { str }, "./placesWords": placesWords, "./Overlay": { plural }, "../kit/permission": perm, "../shell/refusals": { plainWords: refusals.plainWords }, "../cua/access": access, "./folderAccess": folderAccess };
const places = await loadTsx("settings/Places", PLACES_REAL);
// The real catalog (a pure module): what counts as connected is its `readyHealth`.
const intCatalog = await load("settings/integrations/catalog");
// The real Area's pure parts: its Git accounts' states (`gitState`) and those no profile took over (`gitLeft`).
const intArea = await loadTsx("settings/integrations/Area", { "../../ui": { str }, "./catalog": intCatalog });
const tabs = await loadTsx("settings/tabs", {}, "ts");
const integrations = await loadTsx("settings/Integrations", { "./tabs": tabs, "../ui": { str }, "./connections": { connHealth: (c) => c.health }, "./integrations/catalog": intCatalog, "./integrations/Area": intArea });
const updates = await loadTsx("settings/Updates", { "../ui": { str } });

// ------------------------------------------------------------------ the area's addresses (7.12, The place)

const area = await loadTsx("settings/areaPage", { "./shared": await loadTsx("settings/shared", {}, "ts") });

test("U5-A's contract: every area is an AreaDef drawn by SettingsAt, which draws the page's name, trail and Not found", () => {
  for (const p of [["places", "nod_1", "computer-use"], ["skills", "deploy", "scripts/run.sh"]]) assert.deepEqual(area.parts(p.map(encodeURIComponent).join("/")), p);
  assert.deepEqual(area.parts("/places//hub/"), ["places", "hub"]);
  assert.deepEqual(area.parts("places/%E0%A4%A"), ["places", "%E0%A4%A"], "a broken escape is kept as typed");
  const a = source("settings/areaPage.tsx");
  assert.match(a, /<SettingsAt path=\{path\(\)\} go=\{go\} areas=\{props\.areas\(\)\} \/>/, "the window hosts U5-A's own page");
  assert.doesNotMatch(a, /function AreaPage|function Ledger|function LeadRow|function InfoRow|function NotFound/, "no second set of page parts");
  // The four areas, each one AreaDef; the window's tabs host them all (MCP servers live in Integrations).
  const defs = { "settings/Places.tsx": "placesArea", "settings/Integrations.tsx": "integrationsArea", "settings/Updates.tsx": "updatesArea", "settings/Skills.tsx": "skillsArea" };
  for (const [file, name] of Object.entries(defs)) assert.match(source(file), new RegExp(`export const ${name}: AreaDef = \\{`), `${file} ${name}`);
  assert.match(source("settings/Integrations.tsx"), /export const hostedAreas = \(\): Record<string, AreaDef> => \(\{ places: placesArea, integrations: integrationsArea, updates: updatesArea, skills: skillsArea \}\);/);
  // An area's own root page, hosted in another area's tab, has the way back to it (P2-7).
  assert.match(a, /const away = \(\) => path\(\)\[0\] !== props\.home && path\(\)\.length === 1;/);
  // Places' and Integrations' titles; a node or a place Not found only once the rows are read (P1-3).
  assert.equal(places.placesTitle([]), "Places");
  for (const [p, t] of [[["hub"], "Hub"], [["connection"], "Connection"], [["add"], "Add machine"], [["move"], "Move hub"], [["computer-use"], "Computer use"], [["file-access"], "File access"], [["hub", "x"], "Not found"]]) assert.equal(places.placesTitle(p), t, p.join("/"));
  // A title stands on rows the shell reads for the app's life, never on what an area last wrote (P1-1).
  const named = (x) => String(x.name);
  assert.equal(area.titleOf([{ id: "nod_1", name: "Studio" }], true, "nod_1", "Places", named), "Studio");
  assert.equal(area.titleOf([], false, "nod_2", "Places", named), "Places", "while the rows are read: the page mounts");
  assert.equal(area.titleOf([{ id: "nod_1", name: "Studio" }], true, "nod_2", "Places", named), "Not found", "only once read");
  const pl = source("settings/Places.tsx");
  assert.match(pl, /<Show when=\{nodeById\(a\)\}>/, "a node is found as its rows come, not tested once untracked");
  assert.doesNotMatch(pl, /untrack\(\(\) => nodeById\(a\)\)/);
  assert.match(pl, /const \{ rows: nodeRows, loaded: nodeRowsLoaded \} = useRowsIn\("node"/);
  // Wide where the page is a table (ruling 25).
  assert.match(pl, /wide: \(path\) => \(path\[0\] === "sandboxes" \? sandboxesWide\(path\.slice\(1\)\) : path\.length === 0\)/);
});

// ------------------------------------------------------------------ MidPath (A22; section 5.1)

test("MidPath: a path is cut before its last part, which stays whole; one part is all tail", () => {
  assert.deepEqual(mid.midSplit("/Users/rowan/.pill/skills/deploy-preview"), { head: "/Users/rowan/.pill/skills", tail: "/deploy-preview" });
  assert.deepEqual(mid.midSplit("C:\\Users\\me\\skills\\lint"), { head: "C:\\Users\\me\\skills", tail: "\\lint" });
  // A trailing separator stays with the last part, never makes an empty one.
  assert.deepEqual(mid.midSplit("/srv/skills/review/"), { head: "/srv/skills", tail: "/review/" });
  // A git address cuts the same way: its repository is what tells one from another.
  assert.deepEqual(mid.midSplit("https://github.com/acme/skills.git"), { head: "https://github.com/acme", tail: "/skills.git" });
  for (const one of ["deploy", "/deploy", "", null, undefined]) assert.equal(mid.midSplit(one).head, "", String(one));
  assert.equal(mid.midSplit("deploy").tail, "deploy");
  assert.equal(mid.midSplit(null).tail, "");
  // Cut and joined again, it is the path: nothing is lost to the cut.
  for (const p of ["/a/b/c", "~/x", "a/b", "/Volumes/External SSD/pill/skills/one two"]) {
    const c = mid.midSplit(p);
    assert.equal(c.head + c.tail, p);
  }
});

test("MidPath: the part keeps the whole path as its title", () => {
  const s = source("files/MidPath.tsx");
  assert.match(s, /title=\{plain\(\) \|\| undefined\}/, "the read path's title");
  assert.match(s, /text-overflow": "ellipsis"/, "the start gives way");
  assert.match(s, /TAIL[^;]*flex: "none"/, "the last part never shrinks");
  assert.doesNotMatch(s, /MidPathField/, "no dead field part");
  // A machine's local skills and legacy tools, whose paths Places cut with it, are gone (the hub keeps skills).
  assert.doesNotMatch(source("settings/Places.tsx"), /MidPath/);
});

// ------------------------------------------------------------------ Settings 9: computer use and file access

const mac = { name: "Studio", os: "macOS 27" };
const node = (over = {}) => ({ id: "nod_1", name: "Studio", os: "macOS 27", cua: { enabled: true }, computer_use: { available: true, running: true, permissions: { items: [] } }, ...over });
const perms = (...items) => ({ available: true, running: true, permissions: { items } });

test("Settings 9: a machine's computer use in one word, the first that holds", () => {
  assert.equal(places.cuaState(node(), false).word, "Offline");
  assert.deepEqual(places.cuaState(node(), false, "Updating"), { word: "Updating" }, "why it is away, as its State says it: no fault");
  assert.equal(places.cuaState(node({ cua: { enabled: false } }), true).word, "Off");
  assert.equal(places.cuaState(node({ computer_use: undefined }), true).word, "Checking");
  assert.equal(places.cuaState(node({ computer_use: { available: false } }), true).word, "Unavailable");
  const restart = places.cuaState(node({ computer_use: perms({ name: "screen_recording", state: "restart_required", required: true }) }), true);
  assert.deepEqual(restart, { word: "Restart required", fault: true });
  assert.deepEqual(places.cuaState(node({ computer_use: { available: true, running: false, last_error: "the driver exited" } }), true), { word: "Didn't start", fault: true });
  assert.deepEqual(places.cuaState(node({ computer_use: perms({ name: "accessibility", state: "denied", required: true }) }), true), { word: "Needs permissions", stands: true }, "it stands in the way, never in the fault colour");
  // One that is not required never makes a machine need permissions.
  assert.equal(places.cuaState(node({ computer_use: perms({ name: "automation", state: "denied" }) }), true).word, "Ready");
  assert.equal(places.cuaState(node(), true).word, "Ready");
  assert.equal(places.cuaSummary([{ n: node(), online: true }, { n: node({ id: "nod_2" }), online: true }]), "On 2 machines");
  assert.equal(places.cuaSummary([{ n: node({ cua: { enabled: false } }), online: true }]), "Off");
  assert.equal(places.cuaSummary([{ n: node(), online: true }, { n: node({ computer_use: perms({ name: "accessibility", state: "denied", required: true }) }), online: true }]), "Needs permissions");
});

test("Settings 9: the wire's permission states read as the row's words, and each has its word and line on a Mac", () => {
  assert.equal(access.kitState("granted"), "granted");
  assert.equal(access.kitState("not_applicable"), "granted");
  assert.equal(access.kitState("restart_required"), "restart");
  for (const s of ["denied", "not_found", "unavailable"]) assert.equal(access.kitState(s), "denied", s);
  for (const s of ["unknown", "", undefined, "something_newer"]) assert.equal(access.kitState(s), "unknown", String(s));
  const words = new Set(Object.values(perm.CUA_WORDS));
  for (const id of ["accessibility", "screen_recording", "automation", "full_disk_access"])
    for (const state of ["granted", "denied", "restart_required", "unknown"]) {
      const says = perm.cuaSays({ id, state: access.kitState(state) }, mac, true);
      assert.ok(says, `${id} ${state}`);
      assert.ok(words.has(says.word), `${id} ${state}: ${says.word}`);
      assert.ok(says.line, `${id} ${state}: a line`);
    }
});

test("Settings 9: each permission_kind of a drive shows its own word and line; Linux and Windows never a macOS word", () => {
  const kinds = ["macos_removable_volumes", "macos_full_disk_access", "macos_files_and_folders", "os_denied", "tccd_interrupted", null];
  const vol = (k) => ({ id: "vol:x", name: "Archive", path: "/Volumes/Archive", kind: "external", status: "needs_permission", permission_kind: k, permission_subject: "Pill Node" });
  const lines = new Set();
  for (const k of kinds) {
    const says = perm.placeSays(places.volumePlace(vol(k)), mac);
    assert.equal(says.word, "Needs access", String(k));
    assert.ok(says.line, String(k));
    assert.equal(says.press?.label, "Check again", String(k));
    lines.add(says.line);
  }
  // The four macOS kinds say four different things; the rest share the account's line.
  assert.ok(lines.size >= 5, [...lines].join(" | "));
  for (const os of ["linux", "Ubuntu 26.04", "windows", "Windows 12"]) {
    const m = { name: "Box", os };
    for (const k of kinds) {
      const says = perm.placeSays(places.volumePlace(vol(k)), m);
      assert.doesNotMatch(`${says.word} ${says.line} ${says.text} ${says.steps.join(" ")}`, perm.MAC_WORDS, `${os} ${k}`);
    }
    for (const id of ["accessibility", "screen_recording", "automation", "full_disk_access", "screen_and_input", "desktop_session", "admin_apps"])
      for (const state of ["granted", "denied", "unknown", "restart_required"]) {
        const says = perm.cuaSays({ id: id === "admin_apps" ? "administrator_apps" : id, state: access.kitState(state) }, m, true);
        if (says) assert.doesNotMatch(`${says.word} ${says.line} ${says.press?.label ?? ""}`, perm.MAC_WORDS, `${os} ${id} ${state}`);
      }
    assert.equal(perm.leadLine(m, "Pill Node"), "", `${os}: no System Settings line`);
  }
});

test("Settings 9: a volume of files.volumes as the row reads it, and a machine's drives tallied", () => {
  const v = { id: "vol:home", name: "Home", path: "/Users/me", kind: "home", status: "needs_permission", permission_kind: "macos_files_and_folders", denied: [{ path: "/Users/me/Documents", permission_kind: "macos_files_and_folders" }] };
  const p = places.volumePlace(v, true);
  assert.equal(p.name, "Home");
  assert.equal(p.busy, true);
  assert.deepEqual(p.denied, [{ path: "/Users/me/Documents", permission_kind: "macos_files_and_folders" }]);
  assert.equal(perm.placeSays(p, mac).word, "Checking", "a row whose look is out reads Checking");
  assert.match(perm.placeSays(places.volumePlace(v), mac).line, /Documents/);
  assert.equal(places.volumePlace({ path: "/mnt/x" }).name, "/mnt/x");
  assert.equal(places.volumeTally(null), "Not read", "a machine not read yet (P2-2), never a drive's \"Not asked yet\"");
  assert.equal(places.volumeTally([]), "Allowed");
  assert.equal(places.volumeTally([{ status: "ready" }, { status: "needs_permission" }]), "1 needs access");
  assert.equal(places.volumeTally([{ status: "needs_permission" }, { status: "needs_permission" }, { status: "unreadable" }]), "2 need access");
  assert.equal(places.volumeTally([{ status: "unreadable" }, { status: "ready" }]), "1 can't be read");
});

test("P1-1 (Review 2): no title stands on a book an area wrote while open; each reads rows the shell keeps", () => {
  const a = source("settings/shared.ts");
  assert.doesNotMatch(source("settings/areaPage.tsx"), /nameBook/);
  // Detached from whatever asks first (Re-check P1-1): a root made inside a computation would die with its next run.
  assert.match(a, /return \(\) => \(made \?\?= \{ value: runWithOwner\(null, \(\) => createRoot\(\(\) => make\(\)\)\) \}\)\.value;/);
  assert.doesNotMatch(a, /value: createRoot\(/, "never a bare root");
  const files = { "settings/Places.tsx": /const placeRows = shared\(/, "settings/Integrations.tsx": /const connRows = shared\(/, "settings/Git.tsx": /export const gitRows = shared\(/ };
  for (const [file, made] of Object.entries(files)) {
    const s = source(file);
    assert.match(s, made, file);
    assert.doesNotMatch(s, /nameBook|placeNames|connNames|accountNames/, file);
  }
  assert.match(source("settings/Places.tsx"), /titleOf\(\[\.\.\.r\.nodes\(\), \.\.\.r\.places\(\)\], r\.loaded\(\), a, "Places"/);
  assert.match(source("settings/Integrations.tsx"), /titleOf\(connRows\(\)\.connections\(\), connRows\(\)\.loaded\(\), a, "Integration"/);
  assert.match(source("settings/Git.tsx"), /titleOf\(gitRows\(\)\.accounts\(\), gitRows\(\)\.loaded\(\), a, "Git account"/);
});

test("Re-check P1-1: shared() rows stay live after the computation that first asked for them runs again and is disposed (browser build)", async () => {
  // Under Node, bare `solid-js` is the server build, which has no owners to lose: the browser build is the app's.
  const sol = await import(import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js"));
  assert.equal(typeof sol.runWithOwner, "function", "the browser build");
  const ap = await loadTsx("settings/shared", { "solid-js": sol }, "ts");
  const [rows, setRows] = sol.createSignal(["con_a"]);
  const book = ap.shared(() => sol.createMemo(() => rows().join(",")));
  let title;
  let tick;
  const dispose = sol.createRoot((d) => {
    const [t, setT] = sol.createSignal(0);
    tick = setT;
    // First asked inside a title's memo, as SettingsAt asks.
    title = sol.createMemo(() => (t(), book()()));
    return d;
  });
  assert.equal(title(), "con_a");
  // The title runs again: a root owned by it would be disposed here.
  tick(1);
  sol.flush();
  assert.equal(title(), "con_a");
  setRows(["con_a", "con_b"]);
  sol.flush();
  assert.equal(book()(), "con_a,con_b", "a row added later arrives");
  // The asking root is gone (the window closed): the rows still move.
  dispose();
  setRows(["con_a", "con_b", "con_c"]);
  sol.flush();
  assert.equal(book()(), "con_a,con_b,con_c", "a row added while closed arrives");
});

test("P1-1, P1-2: the permission rows stay the same objects across reads and heartbeats, showing the latest", () => {
  const build = places.stableItems();
  const make = (id, latest) => ({ id, get says() { return latest().word; } });
  const one = build([{ id: "a", word: "Needs access" }, { id: "b", word: "Allowed" }], (x) => x.id, make);
  const two = build([{ id: "a", word: "Checking" }, { id: "b", word: "Allowed" }], (x) => x.id, make);
  assert.equal(one[0], two[0], "the same item: its row is not drawn again");
  assert.equal(one[1], two[1]);
  assert.equal(two[0].says, "Checking", "it shows the latest");
  const three = build([{ id: "b", word: "Allowed" }, { id: "c", word: "Allowed" }], (x) => x.id, make);
  assert.equal(three[0], one[1]);
  const four = build([{ id: "a", word: "Allowed" }], (x) => x.id, make);
  assert.notEqual(four[0], one[0], "one gone and back is made again");
  const s = source("settings/Places.tsx");
  // File access and computer use both build through it; only the pressed row is busy.
  assert.equal((s.match(/const build = stableItems<Row>\(\);/g) ?? []).length, 2);
  assert.match(s, /return placeSays\(volumePlace\(latest\(\), pressed\(\) === vid\), machine\(\)\);/);
  assert.doesNotMatch(s, /volumePlace\(v, looking\(\)\)/, "never every row busy");
  // Their words read the latest rows, so "Try again" and a new report redraw them (P2-1).
  assert.match(s, /const latest = \(\) => \(vols\(\) \?\? \[\]\)\.find\(\(v\) => \(str\(v\.id\) \|\| str\(v\.path\)\) === vid\) \?\? last\(\);/);
  assert.match(s, /const latest = \(\) => cuaItems\(props\.n\)\.find\(\(p\) => str\(p\.name\) === pid\) \?\? last\(\);/);
  // Computer use's rows read `online` as a function inside their getters: a heartbeat redraws none.
  assert.match(s, /function CuaMachine\(props: \{ n: Row; name\?: string; online: \(\) => boolean; away: string; threads: Row\[\] \}\)/);
});

test("Settings 9: Check again sends files.volumes with fresh: true once a press, one look at a time, and gives the focus back only where it was lost", () => {
  const s = source("settings/Places.tsx");
  assert.match(s, /import \{ PermissionList \} from "\.\/PermissionRow";/, "the shared permission row");
  const reads = s.match(/read<Row>\("files\.volumes",[^;]*;/g) ?? [];
  assert.equal(reads.length, 1, reads.join("\n"));
  assert.match(reads[0], /fresh \? \{ node: nodeId, fresh: true \} : \{ node: nodeId \}/, "fresh only when pressed");
  assert.match(s, /onPress: \(\) => look\(true, vid\)/);
  // The one fresh look is the pill's: every other caller of the reader and of `look` asks for what the machine holds.
  assert.deepEqual(code("settings/Places.tsx").match(/\blook\((?:true|false)[^)]*\)/g), ["look(false)", "look(true, vid)", "look(false)"]);
  assert.deepEqual(code("settings/Places.tsx").match(/\breadNodeVolumes\(.*?, (?:true|false|fresh)\)/g), ["readNodeVolumes(nodeId, false)", "readNodeVolumes(id(), fresh)"]);
  assert.match(s, /const look = async \(fresh: boolean, from\?: string\) => \{\s*if \(out\) return;\s*out = true;/);
  // Read as the page opens, and when the machine comes back online unread (P2-2).
  assert.match(s, /\(up\) => void \(up && !read0 && look\(false\)\)/);
  // The focus goes back only from the body, nowhere, or inside the list (P2-3).
  assert.match(s, /if \(at && at !== document\.body && !\(box && box\.contains\(at\)\)\) return;/);
  assert.match(s, /\[data-id="\$\{CSS\.escape\(id\)\}"\] \.u-press/);
  for (const c of ["node.cua_configure", "node.cua_restart", "node.cua_refresh", "thread.cua_stop"]) assert.ok(s.includes(`"${c}"`), c);
  // A permission's press is the access panel's rule (`permissionPress`): Places sends the command it names.
  for (const c of ["node.cua_permission_open", "node.cua_permission_request"]) assert.ok(source("cua/access.ts").includes(`"${c}"`), c);
  // The press is the machine's own, by the panel's rule (`permissionRow`), never guessed from the kit's words.
  assert.match(s, /const row = \(\) => permissionRow\(latest\(\), machine\(\), on\(\)\);/);
  assert.match(s, /const press = row\(\)\.press;\s*return props\.online\(\) && press \? \(\) => own\.act\(press, \{ node: id\(\), permission: pid \}\) : undefined;/);
  // Stop computer use asks first, then says "Stopping" (P2-4); turning it off lists what stops (P2-10).
  assert.match(s, /title="Stop computer use\?"\s+lead=\{`\$\{titleOf\(holder\(\)\)\} goes on without the screen\.`\}\s+ok="Stop computer use"/);
  assert.match(s, /value=\{stopping\(\) \? "Stopping" : undefined\}/);
  assert.match(s, /title=\{`Turn off computer use on \$\{name\(\)\}\?`\}[\s\S]{0,400}stops=\{\{ groups:/);
});

// ------------------------------------------------------------------ File access, said without opening a machine's page

const READY = [{ id: "vol:home", status: "ready" }, { id: "vol:ssd", status: "ready" }];
const NEEDS = [{ id: "vol:home", status: "ready" }, { id: "vol:usb", status: "needs_permission" }];
const BAD = [{ id: "vol:home", status: "unreadable" }];
const fileAccess = (vols = null, loading = false, online = true) => ({ online, vols, loading });

test("File access: a machine's one word: Offline, what was read (while read again too), Checking, else Not read", () => {
  const word = places.nodeFileAccessValue;
  assert.equal(word(fileAccess(null, false, false)), "Offline");
  assert.equal(word(fileAccess(READY, true, false)), "Offline", "offline, whatever was read before");
  assert.equal(word({ ...fileAccess(READY, true, false), away: "Updating" }), "Updating", "why it is away, as its State says it");
  assert.equal(word(fileAccess(null, true)), "Checking");
  assert.equal(word(fileAccess(undefined, false)), "Not read", "the read failed");
  assert.equal(word(fileAccess(READY)), "Allowed");
  assert.equal(word(fileAccess(READY, true)), "Allowed", "read again without a word");
  assert.equal(word(fileAccess(NEEDS, true)), "1 needs access");
  assert.equal(word(fileAccess(BAD)), "1 can't be read");
});

test("File access: Places' row over every machine: trouble, then Checking, then Allowed, then Not read; Offline with none online", () => {
  const say = places.fileAccessSummary;
  const off = fileAccess(null, false, false);
  const [needs, bad, checking, allowed, unread] = [fileAccess(NEEDS), fileAccess(BAD), fileAccess(null, true), fileAccess(READY), fileAccess()];
  assert.equal(say([]), "Offline");
  assert.equal(say([off, off]), "Offline", "never Not read");
  const updating = { ...off, away: "Updating" };
  assert.equal(say([updating]), "Updating", "the only machine, in its update");
  assert.equal(say([updating, updating]), "Updating");
  assert.equal(say([updating, off]), "Offline", "not all away for the same reason");
  assert.equal(say([updating, allowed]), "Allowed", "one online is what is told");
  assert.equal(say([fileAccess(NEEDS, false, false)]), "Offline", "an offline machine's old trouble is not told");
  assert.equal(say([unread, allowed, checking, needs, bad]), "1 needs access", "the first trouble");
  assert.equal(say([bad, needs]), "1 can't be read");
  assert.equal(say([unread, allowed, checking]), "Checking");
  assert.equal(say([off, unread, allowed]), "Allowed");
  assert.equal(say([off, unread]), "Not read");
});

test("File access: the machines' list, with folder access (what holds, then the drives) and without (the drives alone)", () => {
  const say = (a) => places.folderAccessValue("all_folders", a);
  assert.equal(say(fileAccess(null, false, false)), "Offline, All folders");
  assert.equal(say(fileAccess(null, true)), "All folders", "no state word beside what holds");
  assert.equal(say(fileAccess()), "All folders");
  assert.equal(say(fileAccess(READY)), "All folders, 2 drives");
  assert.equal(say(fileAccess([READY[0]], true)), "All folders, 1 drive");
  assert.equal(say(fileAccess(NEEDS)), "All folders, 1 needs access");
  assert.equal(places.folderAccessValue("fine_grained", fileAccess(BAD)), "Fine-grained, 1 can't be read");
  // The three views read the same facts, by the same rule.
  const s = code("settings/Places.tsx");
  assert.match(s, /<LRow name="File access" value=\{nodeFileAccessValue\(fileAccessOf\(n\(\)\)\)\}/, "the machine's page");
  assert.match(s, /<LRow name="File access" value=\{fileAccessSummary\(nodes\(\)\.map\(fileAccessOf\)\)\}/, "Places");
  assert.match(s, /const tally = nodeFileAccessValue\(fileAccessOf\(n\)\);\s*if \(!hasFeature\("folder_access_policy"\)\) return tally;\s*return folderAccessValue\(/, "the list");
});

/**
 * Places' reader of drives with no page, over Solid's browser build: `sent` holds each `files.volumes` asked, answered
 * by its `ok` and `no`; `reach` names the machines online, `line` says how the page is told the hub's line stands,
 * `caughtUp` is a catch-up on a new line (told or not), and `show` hides or shows the page.
 */
async function drivesReader(t, known = {}) {
  const sol = await import(import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js"));
  const sent = [];
  const read = (name, args) => new Promise((ok, no) => sent.push({ name, args, ok: (volumes) => ok({ os: "macos", volumes }), no: () => no(new Error("offline")) }));
  const [status, setStatus] = sol.createSignal({ line: "open" });
  const [caughtUps, setCaughtUps] = sol.createSignal(1);
  const p = await loadTsx("settings/Places", { ...PLACES_REAL, "solid-js": sol, "../sync": { read, status, caughtUps }, "../files/Locations": { knownVolumes: (id) => known[id] ?? null } });
  const listeners = new Set();
  const was = Object.getOwnPropertyDescriptor(globalThis, "document");
  const page = { visibilityState: "visible", addEventListener: (type, fn) => type === "visibilitychange" && listeners.add(fn), removeEventListener: (type, fn) => type === "visibilitychange" && listeners.delete(fn) };
  Object.defineProperty(globalThis, "document", { value: page, configurable: true, writable: true });
  t.after(() => (was ? Object.defineProperty(globalThis, "document", was) : delete globalThis.document));
  const [ids, setIds] = sol.createSignal([]);
  const settle = async () => {
    for (let i = 0; i < 5; i++) await Promise.resolve();
    sol.flush();
  };
  return {
    p,
    sent,
    listeners,
    settle,
    mount: () => {
      const dispose = sol.createRoot((d) => (p.usePreloadVolumes(ids), d));
      sol.flush();
      return dispose;
    },
    reach: (...next) => (setIds(next), sol.flush()),
    line: (line) => (setStatus({ line }), sol.flush()),
    caughtUp: () => (setCaughtUps((n) => n + 1), sol.flush()),
    /** A machine's File access page: what it reads, and the rows its looks gave the focus back to. */
    page: (id) => {
      const looked = [];
      const [page, dispose] = sol.createRoot((d) => [p.useMachineDrives(() => id, () => ids().includes(id), (row) => looked.push(row)), d]);
      sol.flush();
      return { ...page, looked, dispose };
    },
    show: (state) => {
      page.visibilityState = state;
      for (const fn of [...listeners]) fn();
      sol.flush();
    },
    word: (id) => p.nodeFileAccessValue({ online: true, vols: p.volumesSeen().get(id), loading: p.volumesLoading().has(id) }),
  };
}

test("File access: every machine in reach is read as Places opens and as it comes back, never fresh, and a failure is Not read", async (t) => {
  const d = await drivesReader(t);
  const dispose = d.mount();
  assert.equal(d.sent.length, 0);
  d.reach("nod_a", "nod_b");
  assert.deepEqual(d.sent.map((x) => [x.name, x.args]), [["files.volumes", { node: "nod_a" }], ["files.volumes", { node: "nod_b" }]]);
  assert.equal(d.word("nod_a"), "Checking");
  d.sent[0].ok(NEEDS);
  d.sent[1].no();
  await d.settle();
  assert.equal(d.word("nod_a"), "1 needs access");
  assert.equal(d.word("nod_b"), "Not read");
  // The same machines again (a heartbeat): nothing asked. One that comes later: it alone.
  d.reach("nod_a", "nod_b");
  assert.equal(d.sent.length, 2);
  d.reach("nod_a", "nod_b", "nod_c");
  assert.deepEqual(d.sent.slice(2).map((x) => x.args), [{ node: "nod_c" }]);
  // Away and back: read again, the failed one and the read one, whose words stand meanwhile.
  d.reach("nod_c");
  d.reach("nod_a", "nod_b", "nod_c");
  assert.deepEqual(d.sent.slice(3).map((x) => x.args), [{ node: "nod_a" }, { node: "nod_b" }]);
  assert.equal(d.word("nod_a"), "1 needs access", "never Checking over what was read");
  assert.equal(d.word("nod_b"), "Checking");
  d.sent[3].ok(READY);
  await d.settle();
  assert.equal(d.word("nod_a"), "Allowed");
  dispose();
});

test("File access: the page shown again reads the machines still unread, once, and not after Places closes", async (t) => {
  const d = await drivesReader(t);
  const dispose = d.mount();
  assert.equal(d.listeners.size, 1);
  d.reach("nod_a", "nod_b", "nod_c");
  d.sent[0].ok(READY);
  d.sent[1].no();
  await d.settle();
  d.show("hidden");
  assert.equal(d.sent.length, 3, "nothing while hidden");
  d.show("visible");
  assert.deepEqual(d.sent.slice(3).map((x) => x.args), [{ node: "nod_b" }], "not the one read, nor the one whose read is out");
  d.sent[3].ok(READY);
  await d.settle();
  assert.equal(d.word("nod_b"), "Allowed");
  dispose();
  assert.equal(d.listeners.size, 0);
});

test("File access: what Files already read shows at once, but never its stand-in for an older machine", async (t) => {
  const d = await drivesReader(t, { nod_a: { os: "macos", volumes: NEEDS }, nod_b: { os: "macos", volumes: READY, fallback: true } });
  const dispose = d.mount();
  d.reach("nod_a", "nod_b");
  assert.equal(d.word("nod_a"), "1 needs access", "before any answer");
  assert.equal(d.word("nod_b"), "Checking");
  assert.equal(d.sent.length, 2, "both are read all the same");
  dispose();
});

test("File access: one read out for each machine; Check again goes beside a cached one, whose late answer never replaces it", async (t) => {
  const d = await drivesReader(t);
  const { readNodeVolumes } = d.p;
  // Places' own read and the machine's page opened meanwhile: one request, answered to both.
  const [one, two] = [readNodeVolumes("nod_a", false), readNodeVolumes("nod_a", false)];
  assert.equal(one, two);
  assert.equal(d.sent.length, 1);
  // Check again while it is out: its own request, fresh; whatever is asked next joins that.
  const pressed = readNodeVolumes("nod_a", true);
  assert.deepEqual(d.sent.map((x) => x.args), [{ node: "nod_a" }, { node: "nod_a", fresh: true }]);
  assert.equal(readNodeVolumes("nod_a", false), pressed);
  assert.equal(readNodeVolumes("nod_a", true), pressed);
  d.sent[1].ok(READY);
  await pressed;
  d.sent[0].ok(NEEDS);
  await one;
  await d.settle();
  assert.equal(d.word("nod_a"), "Allowed", "the fresh answer stands");
  assert.equal(d.p.volumesLoading().size, 0);
  // A read that failed is said to who asked, keeps what was read, and lets the next one go.
  const failed = readNodeVolumes("nod_a", false);
  d.sent[2].no();
  await assert.rejects(failed);
  await d.settle();
  assert.equal(d.word("nod_a"), "Allowed");
  void readNodeVolumes("nod_a", false);
  assert.equal(d.sent.length, 4);
});

test("File access: a line lost and back with the page told nothing (an app's return) reads every machine again, once", async (t) => {
  const d = await drivesReader(t);
  const dispose = d.mount();
  d.reach("nod_a", "nod_b");
  d.sent[0].ok(NEEDS);
  d.sent[1].no();
  await d.settle();
  assert.equal(d.word("nod_b"), "Not read", "its read went with the line");
  // The status still says "open" and the same machines are online: a heartbeat alone asks nothing.
  d.line("open");
  d.reach("nod_a", "nod_b");
  assert.equal(d.sent.length, 2);
  d.caughtUp();
  assert.deepEqual(d.sent.slice(2).map((x) => x.args), [{ node: "nod_a" }, { node: "nod_b" }], "one new read each, never fresh");
  assert.equal(d.word("nod_a"), "1 needs access", "never Checking over what was read");
  assert.equal(d.word("nod_b"), "Checking");
  d.sent[2].ok(READY);
  d.sent[3].ok(READY);
  await d.settle();
  assert.deepEqual([d.word("nod_a"), d.word("nod_b")], ["Allowed", "Allowed"]);
  d.reach("nod_a", "nod_b");
  assert.equal(d.sent.length, 4, "once for each catch-up");
  dispose();
  d.caughtUp();
  assert.equal(d.sent.length, 4, "nothing once Places closes");
});

test("File access: nothing is read while the page is told the line is down; every online machine is as it opens", async (t) => {
  const d = await drivesReader(t);
  d.line("offline");
  const dispose = d.mount();
  d.reach("nod_a");
  d.show("visible");
  assert.equal(d.sent.length, 0);
  d.line("open");
  assert.deepEqual(d.sent.map((x) => x.args), [{ node: "nod_a" }]);
  d.sent[0].no();
  await d.settle();
  d.line("connecting");
  d.line("open");
  assert.deepEqual(d.sent.slice(1).map((x) => x.args), [{ node: "nod_a" }]);
  dispose();
});

test("File access: a machine's page keeps why its read failed while others answer, until its own drives are read", async (t) => {
  const d = await drivesReader(t);
  const dispose = d.mount();
  d.reach("nod_a", "nod_b", "nod_c");
  const page = d.page("nod_a");
  assert.equal(d.sent.length, 3, "the page joins Places' read");
  assert.equal(page.looking(), true);
  d.sent[0].no();
  await d.settle();
  const failed = "Couldn't read this machine's drives.";
  assert.equal(page.why(), failed);
  assert.equal(page.looking(), false);
  d.sent[1].ok(READY);
  await d.settle();
  assert.equal(page.why(), failed, "another machine's answer");
  d.sent[2].ok(NEEDS);
  await d.settle();
  assert.equal(page.why(), failed, "and another's");
  // The line back: Places reads it again, and the page shows that with nothing pressed.
  d.caughtUp();
  d.sent[3].ok(NEEDS);
  await d.settle();
  assert.equal(page.why(), "");
  assert.deepEqual(page.vols(), NEEDS);
  // Check again failing beside drives already read says so too, until the next answer of this machine alone.
  const press = page.look(true, "vol:usb");
  await d.settle();
  assert.deepEqual(d.sent.at(-1).args, { node: "nod_a", fresh: true });
  assert.equal(page.pressed(), "vol:usb");
  d.sent.at(-1).no();
  await press;
  await d.settle();
  assert.deepEqual([page.why(), page.pressed(), page.looked], [failed, null, ["vol:usb"]]);
  d.sent[4].ok(NEEDS);
  await d.settle();
  assert.equal(page.why(), failed, "another machine's answer");
  void page.look(false);
  d.sent.at(-1).ok(READY);
  await d.settle();
  assert.equal(page.why(), "");
  assert.deepEqual(page.vols(), READY);
  page.dispose();
  dispose();
});

test("File access: Places hands over its online machines, and a machine's page draws the shared read", () => {
  const s = code("settings/Places.tsx");
  assert.match(s, /usePreloadVolumes\(\(\) => nodes\(\)\.filter\(online\)\.map\(\(n\) => str\(n\.id\)\)\);/);
  assert.match(s, /= useMachineDrives\(id, \(\) => props\.online\(\), \(row\) => giveBack\(box, row\)\);/);
});

test("P2-4: a permission the row's words do not name (Linux's) is drawn plainly from the wire, never in macOS words", () => {
  for (const [state, word] of [["granted", "Granted"], ["denied", "Needed"], ["not_found", "Not found"], ["unavailable", "Unavailable"], ["restart_required", "Restart required"], ["unknown", "Checking"]]) {
    const says = access.plainSays({ name: "screen_and_input", state, required: true, detail: "Through the desktop portal" });
    assert.equal(says.word, word, state);
    assert.equal(says.line, "Through the desktop portal");
    assert.doesNotMatch(`${says.word} ${says.line}`, perm.MAC_WORDS);
  }
  assert.equal(access.plainSays({ state: "denied" }).word, "Not granted", "one not required is not Needed");
  // One copy: Places reads the access panel's rules, never its own (Review 1, Minor 2).
  const s = code("settings/Places.tsx");
  for (const dup of [/CUA_KIT_ID/, /function cuaKitState/, /function plainCuaSays/, /const wireName/]) assert.doesNotMatch(s, dup);
  assert.match(s, /import \{ accessLead, kitState, macOf, permissionRow \} from "\.\.\/cua\/access";/);
});

test("CUA 6B follow-up: Places' permission rows press what the machine can take, and a row not checked yet offers nothing", () => {
  const m = mac;
  const pick = (items, on = true, mm = m) => places.cuaRows({ id: "nod_1", os: mm.os, computer_use: { available: true, running: true, permissions: { items } } }, mm, on);
  const one = (p, mm = m) => pick([p], true, mm)[0];
  // macOS Automation before macOS asked: Allow (the node raises the question), never its settings pane.
  const auto = one({ name: "automation", state: "denied", asked: false, can_request: true });
  assert.equal(auto.press, "node.cua_permission_request");
  assert.deepEqual(auto.says.press, { label: "Allow", name: "Allow Automation", after: "Asked" });
  assert.equal(auto.says.word, "Not granted");
  // After a no: only its pane.
  const no = one({ name: "automation", state: "denied", asked: true, can_open_settings: true });
  assert.equal(no.press, "node.cua_permission_open");
  assert.equal(no.says.press.label, "Open System Settings");
  // Optional Automation not settled, as the node sends `AutomationFact::Unknown` (no `asked` key, both flags): still
  // Allow, which starts System Events so macOS asks (#18807 R2-2), and no System Settings line (Review 1 P2-1).
  const unknownAuto = { name: "automation", state: "unknown", can_request: true, can_open_settings: true };
  const fresh = one(unknownAuto);
  assert.equal(fresh.press, "node.cua_permission_request");
  assert.deepEqual(fresh.says.press, { label: "Allow", name: "Allow Automation", after: "Asked" });
  assert.equal(access.permissionPress(unknownAuto), "node.cua_permission_request", "the panel's rule, the same");
  const freshNode = { id: "nod_1", os: m.os, computer_use: { available: true, permissions: { items: [unknownAuto] }, host_app_name: "Pill" } };
  assert.equal(places.cuaLead(freshNode, m, true, true), "", "Allow alone: no System Settings line");
  // Optional Full Disk Access not checked yet: only its pane can grant it.
  assert.equal(one({ name: "full_disk_access", state: "unknown", can_open_settings: true }).press, "node.cua_permission_open");
  // A required row not checked yet reads Checking: no pill, and no System Settings line (Review 2, Minor 2).
  for (const st of ["unknown", "", undefined, "something_newer"]) {
    const r = one({ name: "accessibility", state: st, required: true, can_open_settings: true, can_request: true });
    assert.equal(r.says.word, "Checking", String(st));
    assert.equal(r.press, null, String(st));
    assert.equal(r.says.press, undefined, String(st));
  }
  const checking = { id: "nod_1", os: m.os, computer_use: { available: true, permissions: { items: [{ name: "accessibility", state: "unknown", required: true, can_open_settings: true }, { name: "screen_recording", state: "unknown", required: true, can_open_settings: true }] }, host_app_name: "Pill" } };
  assert.equal(places.cuaLead(checking, m, true, true), "", "every row checking: no line under them");
  // Wayland's screen and input: Needed with Allow, in no macOS word (the button the page never drew before).
  const linux = { name: "Box", os: "Ubuntu 24.04" };
  const way = pick([{ name: "desktop_session", state: "granted", required: true }, { name: "screen_and_input", state: "denied", required: true, can_request: true }], true, linux);
  assert.deepEqual(way.map((r) => [r.name, r.says.word, r.press]), [["Desktop session", "Granted", null], ["Screen and input", "Needed", "node.cua_permission_request"]]);
  assert.deepEqual(way[1].says.press, { label: "Allow", name: "Allow Screen and input", after: "Asked" });
  for (const r of way) assert.doesNotMatch(`${r.says.word} ${r.says.line} ${r.says.press?.label ?? ""}`, perm.MAC_WORDS);
  assert.equal(places.cuaLead({ id: "nod_1", os: linux.os, computer_use: { available: true, permissions: { items: [{ name: "screen_and_input", state: "denied", required: true, can_open_settings: true }] } } }, linux, true, true), "", "never a System Settings line off a Mac");
  // Off a Mac a settings pane is "Open settings".
  assert.equal(one({ name: "screen_and_input", state: "denied", required: true, can_open_settings: true }, linux).says.press.label, "Open settings");
  // Nothing the machine can do now, granted, or waiting for the restart: no pill.
  assert.equal(one({ name: "accessibility", state: "denied", required: true }).press, null);
  for (const st of ["granted", "not_applicable", "restart_required"]) assert.equal(one({ name: "accessibility", state: st, required: true, can_open_settings: true, can_request: true }).press, null, st);
  // Windows' administrator apps keeps its kit name; a wire name the kit does not know reads plainly.
  assert.equal(one({ name: "admin_apps", state: "denied" }, { name: "Desk", os: "windows" }).name, "Administrator apps");
  assert.equal(one({ name: "brand_new_thing", state: "denied" }).name, "Brand new thing");
  // Optional rows are listed on the machine's page too (the panel leaves them out unless asked); unnamed ones are not.
  assert.deepEqual(pick([{ name: "full_disk_access", state: "denied", can_open_settings: true }, { state: "denied" }]).map((r) => r.id), ["full_disk_access"]);
  // The page's rows and the panel's are the same rule.
  const both = [{ name: "accessibility", state: "denied", required: true, can_open_settings: true }, { name: "automation", state: "denied", asked: false, can_request: true }];
  const node = { id: "nod_1", os: m.os, computer_use: { available: true, permissions: { items: both } } };
  assert.deepEqual(places.cuaRows(node, m, true).map((r) => [r.id, r.press, r.says.press]), access.accessRows(node, ["automation"], m).map((r) => [r.id, r.press, r.says.press]));
});

test("CUA permissions: the line under them is the panel's, never a name the machine did not say, and a row's repair hint is drawn once", () => {
  const s = source("settings/Places.tsx");
  // The panel's line (`accessLead`): the app as the machine names it, else where System Settings opens; never a
  // program's name the machine did not say (the "pill-node" fallback is gone).
  assert.match(s, /lead=\{cuaLead\(props\.n, machine\(\), props\.online\(\), on\(\)\)\}/);
  assert.doesNotMatch(code("settings/Places.tsx"), /"pill-node"/);
  const axRow = (extra = {}) => ({ name: "accessibility", state: "denied", required: true, can_open_settings: true, ...extra });
  const nodeOf = (items, cu = {}) => ({ id: "nod_1", os: mac.os, computer_use: { available: true, running: true, permissions: { items }, ...cu } });
  assert.equal(places.cuaLead(nodeOf([axRow()], { host_app_name: "Pill" }), mac, true, true), "In System Settings on Studio, turn on Pill.");
  for (const name of [undefined, null, "", "  "]) assert.equal(places.cuaLead(nodeOf([axRow()], { host_app_name: name }), mac, true, true), "System Settings opens on Studio.", String(name));
  assert.equal(places.cuaLead(nodeOf([axRow()], { host_app_name: "Pill" }), mac, false, true), "", "offline: no pill, so no line");
  assert.equal(places.cuaLead(nodeOf([axRow({ state: "granted" })], { host_app_name: "Pill" }), mac, true, true), "", "nothing to open");
  // The node's repair hint rides on the row as its detail, read from the latest report.
  assert.match(s, /get detail\(\) \{\s*return cuaDetail\(latest\(\), says\(\)\.line, machine\(\)\.os\);\s*\}/);
  const stale = "If it's already on in System Settings, remove it (\u2212) and add it again (+)";
  const attribution = "macOS is checking another app for this. Restart computer use to fix it.";
  const ax = perm.cuaSays({ id: "accessibility", state: "denied" }, mac);
  assert.equal(places.cuaDetail({ name: "accessibility", state: "denied", required: true, detail: stale }, ax.line, mac.os), stale);
  // Through plainWords, as the row's other lines: the stale hint as it is; the attribution hint keeps "macOS" and, two
  // sentences, its last stop.
  assert.equal(places.cuaDetail({ name: "screen_recording", state: "denied", detail: attribution }, ax.line, "darwin"), attribution);
  for (const noise of ["os error 1: Operation not permitted", "com.apple.tccd: permission_denied", "nod_01M9TX8H8F8SR6D8EYES5GEV0K"])
    assert.equal(places.cuaDetail({ name: "accessibility", state: "denied", detail: noise }, ax.line, mac.os), undefined, noise);
  assert.equal(places.cuaDetail({ name: "accessibility", state: "denied" }, ax.line, mac.os), undefined, "no hint, no detail");
  assert.equal(places.cuaDetail({ name: "accessibility", state: "denied", detail: "  " }, ax.line, mac.os), undefined);
  assert.equal(places.cuaDetail({ name: "x", state: "denied", detail: ax.line }, ax.line, mac.os), undefined, "never the line twice");
  // Linux's plain rows already say the node's words as their line; Windows' say them in the kit's words: no detail.
  const linux = { name: "screen_and_input", state: "unavailable", required: true, detail: "This desktop has no way to grant it" };
  assert.equal(places.cuaDetail(linux, access.plainSays(linux).line, "linux"), undefined);
  const win = { name: "desktop_session", state: "not_found", required: true, detail: "Run pill.dev in a signed-in Windows desktop" };
  const winSays = perm.cuaSays({ id: "desktop_session", state: "denied" }, { name: "Desk", os: "windows" });
  assert.equal(places.cuaDetail(win, winSays.line, "windows"), undefined);
  assert.equal(places.cuaDetail({ ...win, detail: stale }, winSays.line, "Windows 12"), undefined);
});

test("CUA 6B polish M2: this computer's own Places page says the access panel's this-computer line, never its own name", async () => {
  const s = code("settings/Places.tsx");
  // One rule with the thread's card and the access panel (`isThisComputer`): the desktop app, never a phone, and the
  // machine is the hub's own (`local_node`).
  // One hook beside the rule (`thread/thisComputer.ts`), shared with the thread's card and the ask's part.
  assert.match(s, /import \{ useThisComputer \} from "\.\.\/thread\/thisComputer";/);
  assert.doesNotMatch(s, /function useThisComputer\b/, "no copy of its own");
  const hook = code("thread/thisComputer.ts");
  assert.match(hook, /import \{ isThisComputer \} from "\.\/cua";/);
  assert.match(hook, /import \{ hubIsThisComputer \} from "\.\.\/shell\/link";/);
  assert.match(hook, /export function useThisComputer\(node: \(\) => string\): Accessor<boolean> \{[\s\S]{0,200}hubIsThisComputer\(\)[\s\S]{0,120}isThisComputer\(\{ phone: phone\(\), desktop, node: node\(\), localNode: str\(workspaces\(\)\[0\]\?\.local_node\) \}\)/);
  for (const f of ["thread/Thread.tsx", "asks/ComputerUsePart.tsx"]) assert.doesNotMatch(code(f), /inDesktop\(location\.origin/, `${f} reads the shared hook`);
  for (const f of ["thread/Thread.tsx", "asks/ComputerUsePart.tsx", "settings/Places.tsx"]) assert.doesNotMatch(code(f), /\bisThisComputer\b/, `${f} reads the rule through the hook`);
  // Both of a machine's pages that draw a System Settings line pass it: computer use, and Files access.
  assert.match(s, /const here = useThisComputer\(id\);\s*const machine = \(\): Machine => \(\{ name: name\(\), os: str\(props\.n\.os\), here: here\(\), \.\.\.macOf\(props\.n\) \}\);/);
  assert.match(s, /const here = useThisComputer\(id\);\s*const machine = \(\): Machine => \(\{ name: name\(\), os: os\(\) \|\| str\(props\.n\.os\), here: here\(\), macos: macOf\(props\.n\)\.macos \}\);/);
  assert.doesNotMatch(s, /const machine = \(\): Machine => \(\{ (?![^}]*\bhere:)[^}]*\}\);/, "no machine page left without here");
  // The rule itself, as the page reads it.
  const cua = await load("thread/cua");
  const at = { phone: false, desktop: true, node: "nod_1", localNode: "nod_1" };
  assert.equal(cua.isThisComputer(at), true);
  assert.equal(cua.isThisComputer({ ...at, node: "nod_2" }), false, "another machine");
  assert.equal(cua.isThisComputer({ ...at, desktop: false }), false, "a browser runs no node");
  assert.equal(cua.isThisComputer({ ...at, phone: true }), false, "never on a phone");
  assert.equal(cua.isThisComputer({ ...at, localNode: "" }), false, "a hub with no machine of its own");
  // The line under the rows: this computer is never named, as CU 6.3 and the access panel say it.
  const axRow = { name: "accessibility", state: "denied", required: true, can_open_settings: true };
  const nodeOf = (cu = {}) => ({ id: "nod_1", os: mac.os, computer_use: { available: true, running: true, permissions: { items: [axRow] }, ...cu } });
  const here = { ...mac, here: true };
  assert.equal(places.cuaLead(nodeOf({ host_app_name: "Pill" }), here, true, true), "In System Settings, turn on Pill.");
  for (const name of [undefined, "", "  "]) assert.equal(places.cuaLead(nodeOf({ host_app_name: name }), here, true, true), "", `this computer, no app named (${String(name)}): no line`);
  assert.equal(places.cuaLead(nodeOf({ host_app_name: "Pill" }), here, false, true), "", "offline: no line");
  assert.equal(places.cuaLead(nodeOf({ host_app_name: "Pill" }), { ...mac, here: false }, true, true), "In System Settings on Studio, turn on Pill.", "another machine is named");
  // The same line as the access panel's for this computer.
  const rows = places.cuaRows(nodeOf(), here, true);
  assert.equal(places.cuaLead(nodeOf({ host_app_name: "Pill" }), here, true, true), access.accessLead(rows, here, "Pill"));
  // Files access on this computer: its lead names no machine either.
  assert.equal(perm.leadLine(here, "Pill Node"), "In System Settings, turn on Pill Node.");
});

test("CUA permissions: Restart computer use is offered while macOS charges the driver to another app", () => {
  // As the node's ShapeContext::misattributed: another attribution source, or another bundle than the one named.
  assert.equal(places.cuaMisattributed(undefined), false);
  assert.equal(places.cuaMisattributed({}), false);
  assert.equal(places.cuaMisattributed({ attribution: "host" }), false, "embedded as it should be");
  assert.equal(places.cuaMisattributed({ attribution: " host " }), false);
  assert.equal(places.cuaMisattributed({ attribution: "" }), false);
  assert.equal(places.cuaMisattributed({ attribution: "other" }), true);
  assert.equal(places.cuaMisattributed({ attribution: "responsible_process" }), true);
  assert.equal(places.cuaMisattributed({ bundle_identity: "com.googlecode.iterm2", host_bundle_id: "dev.pill.node" }), true);
  assert.equal(places.cuaMisattributed({ bundle_identity: "dev.pill.node", host_bundle_id: "dev.pill.node" }), false);
  assert.equal(places.cuaMisattributed({ bundle_identity: "unresolved (pid 42)", host_bundle_id: "dev.pill.node" }), false, "an unresolved host says nothing");
  assert.equal(places.cuaMisattributed({ bundle_identity: "com.googlecode.iterm2" }), false, "no bundle named: nothing to differ from");
  assert.equal(places.cuaMisattributed({ host_bundle_id: "dev.pill.node", bundle_identity: null, attribution: null }), false);
  const s = source("settings/Places.tsx");
  assert.match(
    s,
    /const restartable = \(\) => props\.online\(\) && on\(\) && !!st\(\)\?\.available && \(state\(\)\.word === CUA_WORDS\.restart \|\| state\(\)\.word === "Didn't start" \|\| cuaMisattributed\(st\(\)\)\);/,
  );
  assert.match(s, /<Show when=\{restartable\(\)\}>[\s\S]{0,400}Restart computer use/);
});

// ------------------------------------------------------------------ Delta 2: Add node and Move hub

test("Delta 2: Add node and Move hub are pages, run to their end as shipped, and Call off and Revoke token ask first", () => {
  const s = source("settings/Places.tsx");
  assert.match(s, /if \(a === "add"\)\s+return \(\s+<LPage>\s+<AddNode toSandbox=\{\(\) => props\.go\("places", \["sandboxes", "add"\]\)\} \/>/);
  assert.match(s, /if \(a === "move"\)\s+return \(\s+<LPage>[\s\S]{0,320}<Once when=\{nodeRowsLoaded\(\) && status\(\)\?\.caughtUp === true\}>\s*<MoveHub /);
  assert.doesNotMatch(s, /<Drawer\b/, "no drawer is left");
  assert.match(s, /aria-label="Call off the hub's move" onClick=\{\(\) => setCallingOff\(true\)\}/);
  assert.equal((s.match(/title="Call off the move\?"/g) ?? []).length, 2);
  assert.match(s, /title="Revoke token\?"[\s\S]{0,200}stops=\{\{ groups: \[\{ name: "Machines that joined"/);
  assert.match(s, /onClick=\{\(\) => setRevoking\(true\)\}/, "Revoke token never acts at once");
  for (const w of ["Try again", "New command"]) assert.ok(s.includes(w), w);
  // A refused "Revoke token" is said beside the command too (P2-8), and Move hub waits for the rows (P2-2).
  assert.match(s, /New command\s*<\/button>\s*<\/Show>\s*\{\/\*[^*]*\*\/\}\s*<Why why=\{why\(\)\} \/>/);
  assert.match(s, /<Once when=\{nodeRowsLoaded\(\) && status\(\)\?\.caughtUp === true\}>\s*<MoveHub /, "and for the hub's own, never a copy kept from before");
  assert.match(s, /function Once\([\s\S]{0,120}createMemo<boolean>\(\(was\) => !!was \|\| props\.when\)/, "open, it stays: a line that drops loses no step");
  for (const c of ["node.join_token", "token.revoke", "hub.move_preflight", "workspace.move_hub"]) assert.ok(s.includes(`"${c}"`), c);
});

test("Settings 9: the place's addresses, Connection with the relay first, and the node's and place's pages", () => {
  const s = source("settings/Places.tsx");
  for (const at of ['if (a === "hub")', 'if (a === "connection")', 'if (a === "sandboxes") return <SandboxesArea', "nodeById(a)", "placeById(a)"]) assert.ok(s.includes(at), at);
  const conn = s.slice(s.indexOf("function Connection("), s.indexOf("// ------------------------------------------------------------ Move hub"));
  assert.ok(conn.indexOf("<RelayControl />") < conn.indexOf("Local machine"), "relay first");
  assert.ok(conn.indexOf("Local machine") < conn.indexOf("Tailscale"), "then the local network, then Tailscale");
  assert.match(s, /onClick=\{\(\) => props\.go\("places", \[str\(n\(\)\.id\)\]\)\}/);
  // A machine's page: one ledger (7.12; "Machine", never "Node"), its own rows, its refusals said (P2-9), its place's
  // Work and Access set right on the page (no Edit or Who uses it sheet in its stead), and "Turn off machine" last
  // (P2-15).
  for (const w of ['<LSection name="Machine" id={`${panel}-h`}>', '<LText', 'name="Name"', '"node.rename"', '<LRow name="State"', '<LRow name="Threads"', '<LRow name="System"', '<LRow name="Version"', '<PlaceWork place={pl()} name={machineName(n())} named={!pl().auto_node} offOn />', '<LReachSection target={{ kind: "place", place: str(pl().id) }} row={pl()} name={machineName(n())} />', '<LWords name="At once" nameId={`${panel}-a`} />', "<IsolatedVmsRow node={n()} go={props.go} />", '<LSection name="Screen and files">', 'label="Turn off machine"', "<NodeActs n={n()} noOff />"]) assert.ok(s.includes(w), w);
  const page = s.slice(s.indexOf("// The machine's page (7.12, a machine's page)"), s.indexOf("// ---------------------------------------------------------- where new runs start"));
  assert.ok(page.length > 500, "the machine's page");
  for (const gone of ['name="Node"', 'class="ndd', "ndp", "fld nrn", "<Kv ", 'class="kv"', 'class="set"', 'class="lk"', "<NodeLinks", "<LegacyTools", 'label="Turn off node"', "editing()", "<PlaceSheet", "<ReachSheet", 'label: "Edit"', 'label: "Who uses it"']) assert.ok(!page.includes(gone), gone);
  // No sheet stands in for a machine's or a place's page any more: the old form sheet is gone from Places altogether.
  for (const gone of ["function PlaceSheet", "function sheetFields", "ReachSheet", "setEditing"]) assert.ok(!s.includes(gone), gone);
  // Work: each row held at once (When full, its wait, Keep idle; On while a machine's place is off). No Updates row: a
  // place's `updates` was never wired (Models' Installation updates a harness, Settings → Updates the fleet).
  const work = s.slice(s.indexOf("function PlaceWork("), s.indexOf("/** The paired nodes no place stands for"));
  assert.ok(work.length > 500, "PlaceWork");
  for (const w of ['<LSection name="Work">', "<AtOnceRow ", 'name="When full"', 'name="Wait, minutes"', 'name="Idle timeout (min)"', 'name="On"', 'name="Place name"', "clear_keeps_idle: true", "check={idleCheck}", 'placeholder="Optional"']) assert.ok(work.includes(w), w);
  for (const gone of ['name="Updates"', "HELP.updates", "UPDATES", "{ updates: v }"]) assert.ok(!work.includes(gone), gone);
  assert.ok(!s.includes('const UPDATES'), "the dead Updates choices");
  assert.ok(!s.includes("How a harness here is brought to the version the hub wants."), "the dead Updates help");
  // The hub's page still leads to Settings → Updates from Setup.
  assert.match(s, /<LRow name="Updates" value=\{updatesLine\(ws\(\)\)\} onOpen=\{\(\) => props\.go\("updates"\)\} \/>/);
  // Every row writes through usePlacePatch: one place.update against the row it was made from.
  const patch = s.slice(s.indexOf("function usePlacePatch("), s.indexOf("function PlaceWork("));
  // One at a time, read from the place as it is when it goes; sent against that row unless the page's own last
  // change has yet to echo back (#19846 M4).
  // Every write of a place goes in its one lane (writeLane.ts; its logic is write-lane.test.mjs's), against the row only
  // once the row holds the lane's last write by the hub's applied revision (#20397 R1 P2-2).
  assert.match(patch, /writeRow\(\s*placeLane\(id\),\s*place,\s*change,\s*async \(said, against\) => \{\s*const ok = await up\.act\("place\.update", \{ place: id, \.\.\.said \}, against \? \{ kind: "place", row: against \} : undefined\);/);
  // At once and the place page's On write in the same lane.
  assert.match(atOnceSrc(s), /writeRow\(placeLane\(str\(pl\.id\)\), \(\) => place\(\) \?\? pl, \{ at_once: v \}/);
  assert.match(s, /const turnPlace = usePlacePatch\(turn\);/);
  assert.match(s, /onChange=\{\(v\) => turnPlace\(acc, \{ state: v \? "on" : "off" \}\)\.then\(\(w\) => w === true\)\}/);
  // When full read in the row's stead by the revision it was applied at, not the one it was sent from.
  // ...and held inside the lane (onHeld, told the applied rev before the next write reads the place), so a wait queued
  // behind the choice reads it (#20397 R2 P2).
  assert.match(work, /\(rev\) => sentThen\.held\(rev, v\)\);/);
  assert.doesNotMatch(work, /await patchThen\(/, "held after the lane settled: a queued wait reads the old choice");
  const lanePatch = s.slice(s.indexOf("function usePlacePatch("), s.indexOf("function PlaceWork("));
  // onHeld goes to the lane's writeRow, which tells it inside the lane, and not for a write out across a new session (N3).
  assert.match(lanePatch, /return \{ ok, rev: up\.rev\(\) \};\s*\},\s*onHeld,\s*\);/);
  // A count's refusal is a fault toast, as the ledger's own rows say theirs (#21581): one HeldCount, Form's, for Places
  // and Sandboxes alike (#22644 M8), its words "Not changed" unless the row names its own.
  const form = source("settings/Form.tsx");
  const held = form.slice(form.indexOf("export function HeldCount("), form.indexOf("\n}\n", form.indexOf("export function HeldCount(")));
  assert.ok(held.length > 500, "HeldCount");
  assert.match(held, /toast\(\{ text: typeof w === "string" && w \? w : \(props\.refused \?\? "Not changed"\), tone: "fault" \}\);/);
  assert.doesNotMatch(s, /function HeldCount\(/, "Places draws Form's HeldCount");
  assert.doesNotMatch(source("settings/Sandboxes.tsx"), /function HeldCount\(/, "Sandboxes draws Form's HeldCount");
  // A wait stepped after a When full change is read against that change, never setting its own back over it.
  assert.match(work, /write=\{\(n\) => patch\(p, \(pl\) => \(thenOf\(pl\) === "queue_then_next" \? \{ when_full: \{ then: "queue_then_next", minutes: n \} \} : null\)\)\}/);
  // On says what Off does in its help mark, never as a sentence under the switch (rul_01MA0E809AX1VMNJ9NS88A2K29).
  assert.ok(!s.includes('line="Off: no new work starts here.'), "On's sentence under the switch");
  assert.equal(s.split('<LSwitch name="On" checked={false} help={HELP.on}').length + s.split('<LSwitch name="On" checked={acc().state !== "off"} help={HELP.on}').length, 4, "On's help mark on both pages");
  // A count set elsewhere past its ceiling steps down from where it is (M9); the machine's Region says its city too.
  assert.match(held, /max=\{countCeiling\(props\.max, props\.saved\)\}/);
  // A step pressed between two echoes is kept: the echo of an earlier one never takes the row back while one is out.
  // ...yet only while the saved value is one stepped: a change made elsewhere meanwhile shows (heldSteps, #23779 Minor 3).
  // (Solid 2's effect runs again for an equal value, review-gotchas: one that did not move, NaN too (`Object.is`, #24080
  // m2), is never read as a change; `keeps`'s logic is write-lane.test.mjs's.)
  assert.match(held, /\(saved, was\) => void \(steps\.keeps\(saved, was\) \|\| setShown\(null\)\),/);
  assert.match(held, /setShown\(n\);\s*steps\.sent\(n\);\s*const w = await props\.write\(n\)\.finally\(\(\) => steps\.answered\(\)\);/);
  assert.match(s, /<LText name="Region" value=\{str\(pl\(\)\.region\)\} none="None" line=\{BOAT_REGIONS\[str\(pl\(\)\.region\)\]\}/);
  // The At once stepper sits at its ledger row's end, never stretched across the row.
  const atOnce = atOnceSrc(s);
  assert.ok(atOnce.length > 500, "the At once row");
  assert.match(atOnce, /<span class="us-row-e">\s*\{\/\*[^*]*\*\/\}\s*<NumberInput class="nst"/);
  // Its presses draw the ledger count's own glyphs (LCount's `u-ic`), and its pill the count's tokens (L3, #20397).
  assert.equal((atOnce.match(/<Ic i="i-(?:minus|plus)" class="u-ic" \/>/g) ?? []).length, 2);
  const s2 = source("design/settings2.css");
  for (const rule of [
    /\.us-rows \.us-row > \.us-row-e > \.nst \{\s*height: var\(--u-tap\);\s*padding: 0;\s*border-radius: var\(--u-r-pill\);\s*background: var\(--u-step\);/,
    /\.us-rows \.us-row > \.us-row-e > \.nst \.nst-b \{\s*width: var\(--u-tap\);\s*height: var\(--u-tap\);/,
    /\.us-rows \.us-row > \.us-row-e > \.nst input \{\s*width: calc\(5ch \+ 4px\);\s*min-width: 36px;/,
    // As wide as what it holds (#26945): "60" taut, five digits never clipped.
    /\.us-rows \.us-row > \.us-row-e > \.nst input \{\s*width: auto;\s*min-width: 3ch;\s*max-width: 7ch;\s*field-sizing: content;/,
  ]) assert.match(s2, rule);
  assert.match(source("design/stepper.css"), /\.us-row-e>\.nst\{flex:none;width:auto;max-width:100%\}/);
  // Isolated VMs are an area of their own, of ledger rows; Places keeps the one row that leads there.
  const vm = source("settings/IsolatedVms.tsx");
  const places = source("settings/Places.tsx");
  for (const w of ['<LSwitch name="Isolated VMs"', "onChange={turn}", '<Seg label="Workload"', 'name="Sleep when idle"', 'name="Custom limits"', 'name="VMs at once"', 'name="Memory per VM"', 'name="CPUs per VM"', 'name="Network access"', 'name="Tailscale network"', 'section="Who can use these VMs"', '<LSection name="Active VMs"', 'role="status"', "Fit to this machine", 'data={{ "data-vm-id": x().vm.id }}', '"node.vm_configure"', '"node.vm_stop"', '"workspace.set_target"']) assert.ok(vm.includes(w), w);
  for (const gone of ["VmPanel", "node.vm_configure", "node.vm_stop", "node.capacity", 'name="Active VMs"']) assert.ok(!places.includes(gone), `Places: ${gone}`);
  for (const gone of ["<Toggle", "<Select", "SelectIn"]) assert.ok(!vm.includes(gone), gone);
  // Turning off a machine from its page says what it does, never "node".
  assert.match(s, /Turn it on again from Places\.\$\{tail\}`, ok: "Turn off" \}/);
  // A place's page: Name (set on the page), On and State; its removal lists the threads that stop.
  const placePage = s.slice(s.indexOf("function PlacePage("), s.indexOf("// ------------------------------------------------------------ Add node"));
  assert.ok(placePage.length > 500, "PlacePage");
  // A place's kind is never set from its page: Kind is a row of words, never a choice.
  assert.ok(placePage.includes('<LRow name="Kind" value={kindWords()} />'), "Kind as words");
  assert.ok(!placePage.includes('<LChoice name="Kind"'), "a Kind choice on a place's page");
  for (const w of ['<LText name="Name" value={str(acc().name)}', '<PlaceWork place={acc()} name={str(acc().name)} />', '<LReachSection target={{ kind: "place", place: str(acc().id) }} row={acc()} name={str(acc().name)} />', '<LSwitch name="On"', '<LSection name="Machine">', 'title="Other machines"']) assert.ok(s.includes(w), w);
  assert.match(s, /stops=\{\{ groups: \[\{ name: "Threads", items: here\(\)/);
  // The hub's Connection row counts the relay.
  assert.match(s, /c\.relayOn \? \(c\.relayUrl \? "Your relay" : "pill\.link"\) : ""/);
});

test("Settings 16: a machine carries no skills or MCP servers of its own on its page; the hub keeps them (Settings > Skills, Integrations)", () => {
  const s = source("settings/Places.tsx");
  for (const gone of ["const LegacyTools = ", "Legacy per-machine tools", "const NodeLinks = ", "Skills and MCP servers", "Detect local skills", "function LocalSkills(", "listsLocalSkills", '"local-skills"', "node.detect_local_skills", '"node.set_skills"', '"node.set_mcp_servers"', 'useRows("mcp_server"']) assert.ok(!s.includes(gone), gone);
  assert.equal(places.listsLocalSkills, undefined, "listsLocalSkills is gone");
  // Its old address names nothing.
  assert.doesNotMatch(s, /b === "local-skills"/);
  // The demo's machines carry no lists of their own either.
  const seed = readFileSync(resolve(SRC, "../demo/seed.mjs"), "utf8");
  assert.ok(!seed.includes("node.set_skills") && !seed.includes("node.set_mcp_servers"), "the demo seeds per-machine tools");
});

test("Settings 10: Integrations is its own module, keyed on its first part, the wizard's step its address, and legacy ways in opened at their address", () => {
  const s = source("settings/Integrations.tsx");
  const g = source("settings/Git.tsx");
  const p = source("settings/Places.tsx");
  assert.doesNotMatch(p, /function IntegrationsArea|function UseWhenSection|function ConnButton/, "moved out of Places.tsx");
  assert.match(p, /export \{ IntegrationsPart \};/, "Settings.tsx still finds it where it looked");
  assert.match(s, /const first = createMemo\(\(\) => props\.path\[0\] \?\? ""\);/, "P1-4: drawn again only for a new first part");
  assert.match(s, /if \(a === "git"\) return <GitArea path=\{props\.path\.slice\(1\)\}/);
  assert.match(g, /const first = createMemo\(\(\) => props\.path\[0\] \?\? ""\);/);
  assert.match(g, /step=\{stepAt\} onStep=\{\(n\) => props\.go\("integrations", \["git", "add", GIT_STEPS\[n\] \?\? "forge"\]\)\}/);
  assert.match(g, /const step = \(\) => Math\.min\(props\.step\(\), reached\(\)\);/);
  assert.match(g, /if \(!a\) return props\.root\(\);/, "`/integrations/git` is Integrations' own page");
  assert.match(g, /props\.path\[1\] === "connection"/, "an account's sign-in has its page");
  assert.doesNotMatch(s + g, /openDetail|detailOn/);
  assert.doesNotMatch(s + g, /<PageHead/, "no second name under the page's");
  // P1-7: a legacy item opens at its address, once.
  assert.deepEqual(integrations.legacyItem("git:gia_1"), ["integrations", "git", "gia_1"]);
  assert.deepEqual(integrations.legacyItem("con:con_1"), ["integrations", "con_1"]);
  for (const k of ["", "git:", "acct:x", null, undefined]) assert.equal(integrations.legacyItem(k), null, String(k));
  assert.match(s, /const named = d && d\.tab === "Integrations" \? legacyItem\(d\.id\) : null;\s*if \(named\) closeDetail\(\);/);
  // Integrations Wave B: the first page is `integrations/Area.tsx`; Git's own list and its "On your machines" are gone.
  assert.ok(s.includes("Add custom plugin"), "Add custom plugin");
  assert.doesNotMatch(g, /function GitAccounts|function GitDetect|"git\.detect"/, "standalone Git's list is gone");
  assert.match(g, /export function GitPart\(\): JSX\.Element \{\s*return <><\/>;\s*\}/);
  assert.match(g, /<LRow name="Status"/, "the account page says Status (7.12)");
  // P2-6: what waits in Integrations, as the list of areas says it.
  const ok = { health: { word: "Connected" } };
  assert.deepEqual(integrations.integrationsWaiting([ok, ok], []), { waits: 0, says: "2 connected" });
  assert.deepEqual(integrations.integrationsWaiting([], []), { waits: 0, says: "Nothing connected" });
  // A custom connection In test (or in a state this client does not know) is not ready yet: never N connected.
  assert.deepEqual(integrations.integrationsWaiting([ok, { health: { word: "Disconnected", notYet: true } }], []), { waits: 0, says: "1 of 2 connected" });
  assert.deepEqual(integrations.integrationsWaiting([{ health: { word: "Disconnected", notYet: true } }], []), { waits: 0, says: "0 of 1 connected" });
  assert.deepEqual(integrations.integrationsWaiting([{ health: { word: "Needs attention", bad: true } }, ok], []), { waits: 1, says: "Needs attention" });
  assert.deepEqual(integrations.integrationsWaiting([ok], [{ state: "failing" }]), { waits: 1, says: "Needs attention" });
  assert.deepEqual(integrations.integrationsWaiting([{ health: { word: "Disconnected", approve: {} } }], [{ state: "failing" }]), { waits: 2, says: "2 need attention" });
  // Integrations Wave B: each built-in connection's and plugin's fault counts too (INTEGRATIONS_UNIFIED_SPEC 2).
  assert.match(s, /says: \(\) => integrationsWaiting\(connRows\(\)\.connections\(\), gitLeft\(gitRows\(\)\.accounts\(\), integrationRows\(\)\.profiles\(\), useCatalog\(\)\(\)\), waveStates\(\)\)\.says,/);
  assert.deepEqual(integrations.integrationsWaiting([ok], [], [{ word: "Needs attention", fault: true }, { word: "Connected", fault: false }]), { waits: 1, says: "Needs attention" });
  assert.deepEqual(integrations.integrationsWaiting([], [], [{ word: "Connected", fault: false }, { word: "Connected", fault: false }]), { waits: 0, says: "2 connected" });
});

// ------------------------------------------------------------------ Delta 5: Updates

test("Delta 5: the release track is the system's own select, Stable then Redpill, each with its second line", () => {
  assert.deepEqual(updates.TRACKS, [
    { value: "stable", name: "Stable" },
    { value: "redpill", name: "Redpill" },
  ]);
  assert.equal(updates.trackLine("stable"), "Public releases");
  assert.equal(updates.trackLine("redpill"), "Internal builds, ahead of Stable");
  const s = source("settings/Updates.tsx");
  assert.doesNotMatch(s, /SegmentedControl/, "no segmented control");
  assert.match(s, /<Select\s+aria-labelledby=\{trackId\}\s+aria-describedby=\{`\$\{trackId\}-d`\}\s+value=\{track\(\)\}\s+disabled=\{live\(rollout\(\)\)\}\s+options=\{TRACKS\}/);
  assert.match(s, /send\("workspace\.set_release_channel", \{ release_channel: to \}\)/, "the track still sends workspace.set_release_channel");
  assert.match(s, /Can't be changed during an update\./);
  // The Nodes filter stays the shared select.
  assert.match(s, /<SelectIn id=\{filterId\} value=\{filter\(\)\} options=\{filters\(\)\}/);
});

test("Delta 5: Check for updates, which main ships on fleet.check, kept (\"Updated to\" said once: updates.mjs)", () => {
  const s = source("settings/Updates.tsx");
  assert.match(s, /Check for updates\s*<\/button>/);
  assert.match(s, /const c = await checkNow\(\);/);
  assert.match(source("fleet/data.ts"), /"fleet\.check"/);
});

// ------------------------------------------------------------------ Delta 6: Cloud sandboxes

test("Delta 6: the job controls kept, the most at once 1 to 10000 on a count, each written from its row (sandboxes.mjs holds the rest)", () => {
  const s = source("settings/Sandboxes.tsx");
  assert.match(s, /name="Max at once"[\s\S]{0,90}min=\{1\}\s+max=\{JOBS_MOST\}/);
  assert.match(s, /await wrote\("sandbox_provider\.reorder", \{ jobs_at_once: n === j\(\)\.hub_max \? 0 : n \}, "Not saved"\)/);
  for (const w of ["Max at once", "Max jobs at once", "Overflow", "Daily minutes", "Monthly minutes", "Use for heavy jobs"]) assert.ok(s.includes(w), w);
  assert.match(s, /use_for_heavy_jobs/);
});

// ------------------------------------------------------------------ Settings 10, Delta 3: parity with the base copy

const PARITY = {
 "Places": {
  "commands": [
   "boat.dev",
   "connection.remove",
   "connection.update",
   "hub.move_preflight",
   "node.capacity",
   "node.disable_on_hub",
   "node.enable_on_hub",
   "node.join_token",
   "node.pause",
   "node.rename",
   "node.resume",
   "node.set_mcp_servers",
   "node.set_skills",
   "node.turn_off",
   "node.vm_configure",
   "node.vm_stop",
   "place.add",
   "place.remove",
   "place.update",
   "token.revoke",
   "workspace.move_hub",
   "workspace.pause_hub",
   "workspace.resume_hub",
   "workspace.set_connection",
   "workspace.set_target",
   "workspace.turn_off_hub"
  ],
  "words": [
   "Actions",
   "Active VMs",
   "Add",
   "Add machine",
   "Allow multiple machines",
   "An MCP server's name",
   "Approve the health check before editing.",
   "At once",
   "Auto-sleep when idle",
   "Call off",
   "Call off move",
   "ConnAct; sends?: ReturnType",
   "Connection",
   "Connections",
   "Continue",
   "Copy",
   "Copy link",
   "Destination",
   "Done",
   "Edit",
   "Run threads here",
   "Fit to this machine",
   "From",
   "Heartbeat",
   "Hub",
   "Install and join",
   "Its command or https address",
   "Joined",
   "Local machine",
   "MCP servers",
   "Machine",
   "Machines that run threads and their commands.",
   "Max uses",
   "Move hub",
   "Name",
   "No connections yet",
   "Not running threads",
   "No machines yet",
   "Machine to host the hub",
   "Machines",
   "None yet",
   "On",
   "On this hub",
   "Pair phone",
   "Pause",
   "Pause hub",
   "Pause machine",
   "Pauses",
   "Promise",
   "Queue",
   "Remove",
   "Resume hub",
   "Resume machine",
   "Revoke token",
   "Run this on a macOS or Linux machine to connect it to the hub.",
   "Skills",
   "Skipped",
   "Start move",
   "Start the move",
   "State",
   "Stop",
   "Tailscale",
   "The machine that runs the system and keeps its record.",
   "Work on the old machine",
   "Then restart Pill there. move-in prints the line.",
   "Threads",
   "To",
   "Turn off",
   "Turn off hub",
   "Turn off machine",
   "Updates",
   "Use cloud sandboxes instead",
   "VMs at once",
   "Waits for the hub",
   "What to run on the new machine",
   "Where new runs start",
   "Who uses it",
   "You get a one-time token and three commands to run.",
   "Your address"
  ]
 },
 "Git": {
  "commands": [
   "git.detect",
   "git.verify",
   "git_account.add",
   "git_account.remove",
   "git_account.update",
   "github.com",
   "gitlab.com"
  ],
  "words": [
   "Add",
   "Added",
   "Check again",
   "Checking",
   "Continue",
   "Forge",
   "Login",
   "On your machines",
   "Pair a machine first.",
   "Save",
   "Save without a check",
   "Signs in",
   "Signs in with",
   "Where"
  ]
 },
 "Sandboxes": {
  "commands": [
   "boat.dev",
   "places.list",
   "sandbox.stop",
   "sandbox.wake",
   "sandbox_provider.add",
   "sandbox_provider.remove",
   "sandbox_provider.reorder",
   "sandbox_provider.update",
   "sandboxes.list"
  ],
  "words": [
   "Actions",
   "Active",
   "Add a machine instead",
   "Add cloud sandboxes",
   "Attach a plugin",
   "Base",
   "Cancel",
   "Cloud sandboxes",
   "Image",
   "Keep",
   "Last active",
   "Max at once",
   "None yet",
   "One you built, checked before it is added",
   "Open {name()} dashboard",
   "Plugin spec",
   "Project",
   "Remove",
   "Sandbox",
   "Save",
   "Saved",
   "Set up {name()}",
   "Size",
   "Status",
   "Stop",
   "Thread",
   "Up",
   "Use for heavy jobs",
   "Wake",
   "Warm bases"
  ]
 },
 "Updates": {
  "commands": [
   "fleet.update_cancel",
   "fleet.update_pause",
   "fleet.update_resume",
   "fleet.update_start",
   "workspace.set_release_channel",
   "workspace.set_auto_update"
  ],
  "words": [
   "Cancel",
   "Check for updates",
   "Hub",
   "Interrupts running threads",
   "Nodes",
   "Redpill",
   "Release track",
   "Stable",
   "Update",
   "What's new"
  ]
 },
 "PlaceTargetPicker": {
  "commands": [
   "places.targets"
  ],
  "words": [
   "TargetScope | null): Accessor"
  ]
 }
};

/** What left on purpose, and where it went: a machine's own lists of skills and servers (Settings 16). */
// And Updates' "Interrupts running threads", which is the row "Interrupts" with "{n} running threads" (7.12, Updates).
// And "No connections yet": Integrations Wave B's first page says "Nothing connected yet. Pick one above and sign in
// once." over one Connected table that lists the custom connections too (INTEGRATIONS_UNIFIED_SPEC 5.1).
// And Git's own "On your machines" (`git.detect`, a CLI found signed in and "Added") and "Git accounts" list ("Add account",
// "No Git accounts yet"): standalone Git left with Integrations Wave B, whose first page lists each Git account among
// its Connected rows; new ones come through the built-in GitHub and GitLab integrations.
// And a place's "Edit" and "Who uses it" sheets (and `place.add` with them): a machine's and a place's Work and Access
// are set right on their pages, row by row (`PlaceWork`, `LReachSection`), and the sheet's other use, adding a place,
// had no way to it (no page drew it without a place); a machine is added by pairing it ("Add machine").
// "Actions" was the Machines table's hidden column head: the table is rows now (UX-06), each row's acts on the row.
// And Updates' "Release notes" (its row and its own page, `#/settings/updates/release-notes`): a release on offer's notes
// are What's new's now (the owner's "just add it to whats new"), led by how its update stands; the row "What's new"
// carries its version, and a search for release notes lands there. Taken out of Updates' words above.
// "Auto-sleep when idle" is "Sleep when idle" in Isolated VMs, an area of its own since (wiki design/isolated-vms-settings).
const LEFT = new Set(["Actions", "Auto-sleep when idle", "node.set_skills", "node.set_mcp_servers", "An MCP server's name", "Its command or https address", "Interrupts running threads", "No connections yet", "git.detect", "On your machines", "Added", "place.add", "Edit", "Who uses it", "MCP servers"]);
const AREA_FILES = ["Places", "IsolatedVms", "Integrations", "Git", "Sandboxes", "Updates", "PlaceTargetPicker", "Skills"];

test("Settings 10, Deltas 3 and 6: every command and every word the base copy's tabs had is still in an area", () => {
  const all = [...AREA_FILES.map((f) => `${f}.tsx`), "useTargets.ts"].map((f) => source(`settings/${f}`)).join("\n");
  for (const [file, { commands, words }] of Object.entries(PARITY)) {
    for (const c of commands) if (!LEFT.has(c)) assert.ok(all.includes(`"${c}"`), `${file}: ${c}`);
    for (const w of words) if (!LEFT.has(w)) assert.ok(all.includes(w), `${file}: ${w}`);
  }
  // A machine's own lists are only ever taken from now (P2-6): nothing adds to them.
  assert.doesNotMatch(source("settings/Places.tsx"), /skills: \[\.\.\.skills\(\)/);
});

test("Places' style sheets close every brace they open (a stray one drops the next rule and fails the build's CSS minify)", () => {
  for (const f of ["design/places.css", "design/places2.css", "design/stepper.css"]) {
    let depth = 0;
    for (const [i, line] of source(f).replace(/\/\*[\s\S]*?\*\//g, (c) => c.replace(/[^\n]/g, " ")).split("\n").entries())
      for (const c of line) {
        if (c === "{") depth++;
        else if (c === "}" && --depth < 0) assert.fail(`${f}:${i + 1}: a } with nothing open`);
      }
    assert.equal(depth, 0, `${f}: ${depth} unclosed`);
  }
});

test("the restyle sits on the unified tokens, and no rule of it reaches another part's .plc (P2-1)", () => {
  const css = source("design/places2.css");
  const block = css.slice(css.lastIndexOf("/*", css.indexOf("Wave U5-C")));
  assert.ok(block.length > 200, "the wave's block");
  for (const t of ["--u-t-head", "--u-t-name", "--u-t-val", "--u-t-code", "--u-panel", "--u-r-panel", "--u-text-2"]) assert.ok(block.includes(t), t);
  // P1-4: the sandbox pages are never drawn inside `.plc`, so its old rules never reach them.
  assert.match(source("settings/Places.tsx"), /<div class=\{props\.path\[0\] === "sandboxes" \? "u5s" : "plc plc2 s10g u5p"\}>/);
  assert.doesNotMatch(css, /\.plc2 \.sbjs|u-midf/, "no rule for the old jobs card or the removed field");
  // Devices, Channels and a project's parts carry `.plc` too: nothing here is held to `.plc` alone.
  for (const rule of block.replace(/\/\*[\s\S]*?\*\//g, "").split("}")) {
    const sel = rule.split("{")[0].trim();
    if (!sel || sel.startsWith("@")) continue;
    for (const one of splitList(sel)) assert.doesNotMatch(one, /(^|[\s(,])\.plc(?![\w-])/, one);
  }
  assert.doesNotMatch(block, /margin(-inline-start|-left)\s*:\s*-/);
});

test("Integrations' Back: a Git account, its Add steps and a connection go back to the area's page, never to `git` (the same page under another address)", () => {
  const src = source("settings/Integrations.tsx");
  // Integrations Wave B: a plugin's pages and `all/<category>` go back to the first page too; a profile to its integration.
  assert.match(src, /up: \(path\) => \(path\[0\] === "plugins" \|\| path\[0\] === "all" \|\| \(path\[0\] === "git" && \(path\.length <= 2 \|\| path\[1\] === "add"\)\) \? \[\] : (path\.length === 2 && unifiedParentOf\(path\[0\]\) \? \[unifiedParentOf\(path\[0\]\)!\] : )?path\.slice\(0, -1\)\),/);
});

// ------------------------------------------------------------------ Places inline Work & Access (#19047, Step 4)

/** AtOnceRow's source in Places.tsx. */
function atOnceSrc(s) {
  return s.slice(s.indexOf("function AtOnceRow("), s.indexOf("export function idleCheck("));
}

const reachTsx = await loadTsx("settings/Reach", { "../ui": { str }, "./listWords": await load("settings/listWords") });
const resourceReach = await load("settings/resourceReach", { "@pill/sync": 'import { isEverywhere, tidy } from "../../../sync/src/reach";' });

test("a stranded change names its threads by title (untitled: a thread), whatever a title holds, and its question starts with a capital", () => {
  const id = (n) => `thr_01M9TXDHNVSGE416VZ2Z9B9V${n}`;
  const tail = ": move them first, or force it to unbind them";
  const one = `Spare box would leave out the thread Pinned errand (${id("Y1")}) through its place${tail}`;
  assert.deepEqual(reachTsx.strandedNames(one), ["Pinned errand"]);
  assert.deepEqual(reachTsx.strandedNames(`Spare box would leave out the thread ${id("Y2")} through its place${tail}`), ["a thread"]);
  // A title with a comma stays one name; an untitled one between two titled ones is never swallowed by either.
  const many = `mac-mini.local would leave out the thread Ship it, then test (${id("Y3")}) through its place and its account, the thread ${id("Y4")} through its cloud sandbox, across a sealed wall, the thread Notes (${id("Y5")}) through its place${tail}`;
  assert.deepEqual(reachTsx.strandedNames(many), ["Ship it, then test", "a thread", "Notes"]);
  assert.deepEqual(reachTsx.strandedNames("Not changed"), []);
  for (const r of [one, many]) for (const n of reachTsx.strandedNames(r)) assert.doesNotMatch(n, /thr_/, n);
  // The question's lead: only the stand-in for an untitled thread takes a capital; a title keeps its own case, as the
  // button ("Unbind iOS release checklist") says it (#20359 N1).
  assert.equal(reachTsx.strandedLead(["Pinned errand"]), "Pinned errand uses it now and would be unbound.");
  assert.equal(reachTsx.strandedLead(["a thread"]), "A thread uses it now and would be unbound.");
  assert.equal(reachTsx.strandedLead(["a thread", "Notes"]), "A thread and Notes use it now and would be unbound.");
  assert.equal(reachTsx.strandedLead(["iOS release checklist"]), "iOS release checklist uses it now and would be unbound.");
  assert.equal(reachTsx.strandedLead(["macOS notarization"]), "macOS notarization uses it now and would be unbound.");
  assert.equal(reachTsx.strandedLead(["npm audit"]), "npm audit uses it now and would be unbound.");
  assert.equal(reachTsx.strandedLead(["npm audit", "a thread"]), "npm audit and a thread use it now and would be unbound.");
  assert.equal(reachTsx.strandedLead(["a", "b", "c"]), "3 threads use it now and would be unbound.");
  // Counted, an untitled one first leads nothing: never "A threads" (#20397 R1 P2-1).
  assert.equal(reachTsx.strandedLead(["a thread", "Notes", "Deploy"]), "3 threads use it now and would be unbound.");
  assert.equal(reachTsx.strandedLead(["a thread", "a thread", "a thread", "Notes"]), "4 threads use it now and would be unbound.");
  // Any other refusal is said as the record says it (reachRefusal): a dotted machine name stays, and no id.
  const running = resourceReach.reachRefusal(`mac-mini.local would leave out the thread Deploy (${id("Y6")}) through its place, running there now: let it finish or move it first`);
  assert.equal(running, "mac-mini.local would leave out the thread Deploy through its place, running there now: let it finish or move it first");
  const untitled = resourceReach.reachRefusal(`mac-mini.local would leave out the thread ${id("Y7")} through its place${tail}`);
  assert.equal(untitled, `mac-mini.local would leave out a thread through its place${tail}`);
  // Both Access sections (the ledger's on Places, the list's on Auth and Lines) edit through one useReachEdit, which
  // reads the names and the words from the same raw reason and says refusals through reachRefusal (#19846 pre-existing).
  const reach = source("settings/Reach.tsx");
  const edit = reach.slice(reach.indexOf("export function useReachEdit("), reach.indexOf("export function ReachSection("));
  assert.ok(edit.length > 1000, "useReachEdit");
  assert.match(edit, /useAct\("Not changed", \(reason\) => \(\(named = strandedNames\(reason\)\), \(targeted = targetedRefusal\(reason\)\), reachRefusal\(reason\)\)\)/);
  assert.match(edit, /setHeld\(\{ next, lost: named \}\)/);
  const legacy = reach.slice(reach.indexOf("export function ReachSection("), reach.indexOf("export function strandedNames("));
  const l = source("settings/LReach.tsx");
  for (const [what, src] of [["ReachSection", legacy], ["LReachSection", l]]) {
    assert.match(src, /\} = useReachEdit\(props\);/, `${what} edits through useReachEdit`);
    // One lead and one yes for both (Thread Mobility S3): threads unbound, or an Isolated VM's or a provider's threads
    // set to run there, whose target a forced reach clears.
    assert.ok(src.includes("lead={askedLead(held())}") && src.includes("ok={askedOk(held())}"), `${what}: the lead`);
    assert.doesNotMatch(src, /useAct\(|plainWords|would leave out \(\.\+\?\)/, `${what}: words of its own`);
    // No row waits disabled while a write is out (it would drop the focus, K21): changes go one after another (M5).
    assert.doesNotMatch(src, /disabled=\{busy\(\)\}/, `${what}: a row disabled while one is out`);
  }
  assert.doesNotMatch(reach, /from "\.\.\/shell\/refusals"/, "Reach no longer words a refusal by plainWords");
  // One change at a time, each built on the last one sent until the row's echo passes it (M4).
  // Built on the last reach that held until the row reaches its applied revision, in the place's lane when it is a
  // place's (writeLane.ts wholeWriter; write-lane.test.mjs).
  // A thing that inherits (an Isolated VM, a provider) and sets none of its own is `null` in its lane (Thread Mobility S3).
  assert.match(edit, /const lane = wholeWriter<Reach \| null>\(props\.target\.kind === "place" \? placeLane\(props\.target\.place\) : `reach:\$\{JSON\.stringify\(props\.target\)\}`, rev, \(\) => \(props\.inherit\?\.inheriting \? null : saved\(\)\)\);/);
  assert.match(edit, /return \{ ok: true, rev: actRev\(\), out: true \};/);
  // N2 (#23132): the question's yes goes once until it answers, guarded before it enters the lane, and its button is
  // busy from the press (not only once the write leaves the lane); the guard's logic is write-lane.test.mjs's.
  assert.match(edit, /const unbind = oncePending\(\s*\(\) => \{\s*const h = held\(\);\s*return h \? set\(h\.next, h\) : Promise\.resolve<Wrote>\(true\);\s*\},\s*\(out\) => setAnswering\(out\),\s*\);/);
  // The yes carries the question it answers, and goes forced only while that question is still open (#23779 Minor 2).
  assert.match(edit, /if \(force && held\(\) !== force\) return quiet\(true\);\s*\/\/[^\n]*\n(?:\s*\/\/[^\n]*\n)*\s*if \(!force && held\(\)\) return \(putBack\(\), quiet\(true\)\);/);
  assert.match(edit, /act\("reach\.set", \{ target: props\.target, reach: tidy\(next\), force: !!force \}\)/);
  for (const [what, src] of [["ReachSection", legacy], ["LReachSection", l]]) {
    assert.ok(src.includes("onOk={() => held() && void unbind()}"), `${what}: Unbind once`);
    assert.ok(src.includes("busy={busy() || answering()}"), `${what}: busy from the press`);
    assert.doesNotMatch(src, /set\(held\(\)!\.next, true\)/, `${what}: a forced write of its own`);
  }
  // M1: a change queued behind one held for the question is dropped and its row put back; the yes (force) still goes.
  assert.match(edit, /if \(!force && held\(\)\) return \(putBack\(\), quiet\(true\)\);/);
  // M4: the choice to give the focus back is taken once, and a list's change or a change that held clears it.
  assert.match(edit, /const at = picked;\s*picked = null;/);
  assert.match(edit, /const patch = \(change: Partial<Reach>\) => \(\(picked = null\), set\(/);
  assert.match(edit, /if \(ok\) \{\s*picked = null;/);
  // Refusals said in toasts carry the fault tone, as the ledger's own rows say theirs (#21581).
  assert.match(legacy, /toast\(\{ text: typeof x === "string" && x \? x : "Not changed", tone: "fault" \}\)/);
  assert.match(l, /toast\(\{ text: typeof w === "string" && w \? w : "Not changed", tone: "fault" \}\)/);
  // A choice put back (Cancel, Close, a refusal) has the focus again where it was lost with it (M5).
  // Found by its row's name (Mode, Projects, Personal & Home), not its place among the section's selects (MOBILITY-S3 m1).
  assert.match(edit, /choiceIn\(root\?\.closest\("section"\) \?\? null, at\)\?\.focus\(\)/);
  assert.match(edit, /picked = "Projects";/);
  assert.match(edit, /picked = PERSONAL\(\);/);
});

test("N1-b: a reach that leaves out threads set to run there is said whole, names kept, and asked as forcing does it", () => {
  const id = (n) => `thr_01M9TXDHNVSGE416VZ2Z9B9V${n}`;
  const lead = (name) => `That reach of ${name} leaves out threads set to run there: `;
  const ends = ["force it to clear where they run", "force it to keep them blocked there", "force it to clear what can move and keep the rest blocked there"];
  // A dotted machine or provider name stays (never "Not changed"), and no id, whichever way forcing ends.
  for (const end of ends) {
    for (const name of ["boat.dev", "mac-mini.local's Isolated VM"]) {
      const said = resourceReach.reachRefusal(`${lead(name)}Deploy (${id("Z1")}), Nightly build (${id("Z2")}); ${end}`);
      assert.equal(said, `${lead(name)}Deploy, Nightly build; ${end}`);
    }
  }
  // Past three names, "and N more", even past the 240 characters plainWords would cut to "Not changed".
  const many = ["Rebuild the search index for every project", "Nightly build of the desktop app", "Gateway, phase 2", "Release notes for the redpill track", "Audit the vault's card fills"];
  const raw = `${lead("boat.dev")}${many.map((t, i) => `${t} (${id(`A${i}`)})`).join(", ")}; ${ends[2]}`;
  assert.ok(raw.length > 240, `${raw.length}`);
  const said = resourceReach.reachRefusal(raw);
  assert.notEqual(said, "Not changed");
  assert.match(said, /^That reach of boat\.dev leaves out threads set to run there: .+ and \d+ more; force it to clear what can move and keep the rest blocked there$/);
  assert.doesNotMatch(said, /thr_/);
  // An untitled thread is "a thread".
  assert.equal(resourceReach.reachRefusal(`${lead("boat.dev")} (${id("Z3")}), Notes (${id("Z4")}); ${ends[1]}`), `${lead("boat.dev")}a thread, Notes; ${ends[1]}`);

  // The question: forcing that clears says where they go; forcing that keeps says they stay blocked, and saves anyway.
  const { askedLead } = reachTsx;
  const asked = (lost, keeps) => ({ next: null, lost, clears: true, ...(keeps ? { keeps } : {}) });
  assert.equal(askedLead(asked(["Deploy"])), "Deploy is set to run there and would go back to its default place.");
  assert.equal(askedLead(asked([])), "Threads set to run there would go back to their default place.");
  assert.equal(askedLead(asked(["Deploy"], "all")), "Deploy is set to run there and will stay blocked there until moved.");
  assert.equal(askedLead(asked(["Deploy", "Notes"], "all")), "Deploy and Notes are set to run there and will stay blocked there until moved.");
  assert.equal(askedLead(asked(["a thread"], "all")), "A thread is set to run there and will stay blocked there until moved.");
  assert.equal(askedLead(asked([], "all")), "Threads set to run there will stay blocked there until moved.");
  assert.equal(askedLead(asked(["Deploy", "Notes"], "some")), "Deploy and Notes are set to run there. Threads that can move will go back to their default place; the rest will stay blocked there until moved.");
  assert.equal(askedLead(asked(["a thread", "Notes"], "some")), "A thread and Notes are set to run there. Threads that can move will go back to their default place; the rest will stay blocked there until moved.");
  assert.equal(askedLead(asked([], "some")), "Threads set to run there that can move will go back to their default place; the rest will stay blocked there until moved.");
  assert.equal(askedLead({ next: null, lost: [] }), "Threads use it now and would be unbound.");
  assert.equal(askedLead(null), "Threads use it now and would be unbound.");
  assert.equal(reachTsx.askedOk(asked(["Deploy"], "all")), "Save anyway");
  assert.equal(reachTsx.askedOk(asked(["Deploy"])), "Clear where it runs");
});

// ------------------------------------------------------------------ the question's yes, called off while queued

/** Solid's signals as a hook reads them, with no page: a value and its setter (a function given is an update). */
const flatSolid = {
  createSignal: (v) => {
    let value = v;
    return [() => value, (next) => (value = typeof next === "function" ? next(value) : next)];
  },
  onCleanup: () => {},
  createMemo: (fn) => fn,
  For: stub,
  Show: stub,
};

/**
 * useReachEdit on a place, with no page: the real lanes (`writeLane`), and a hub (`act`) that answers each reach.set
 * as `answers` says, recording what was sent. A refusal is said through the hook's own words (`say`), so the
 * threads it names are the question's.
 */
async function reachEdit(answers, thing = {}) {
  const lane = await load("settings/writeLane");
  lane.resetLanes();
  const sent = [];
  const useAct = (_, say) => {
    let why = "";
    let rejected = "";
    let applied = 0;
    return {
      why: () => why,
      busy: () => false,
      setWhy: (w) => void (why = w),
      rejected: () => rejected,
      rev: () => applied,
      act: async (name, args) => {
        sent.push({ name, force: args.force, reach: args.reach });
        const a = answers.shift() ?? { ok: true, rev: 0 };
        rejected = a.ok ? "" : a.why;
        if (a.ok) applied = a.rev;
        else why = say(a.reason);
        return a.ok;
      },
    };
  };
  const reach = await loadTsx("settings/Reach", {
    "../ui": { str },
    "./listWords": await load("settings/listWords"),
    "solid-js": flatSolid,
    "./writeLane": lane,
    "./Form": { useAct, uid: () => "ra" },
    "../sync": { useRows: () => () => [] },
    "./resourceReach": resourceReach,
    "@pill/sync": { reachOf: (row) => row.reach, tidy: (r) => r, inherits: (t) => t.kind !== "place", reachSetOf: (target, _reach, force) => ({ target, inherit: true, force }) },
  });
  const row = { id: "plc_1", rev: 10, reach: { projects: { kind: "all" }, threads: { kind: "all_outside" }, except: [], lines: [] } };
  const props = { target: { kind: "place", place: "plc_1" }, row, name: "Spare box", ...thing };
  const edit = reach.useReachEdit(props);
  return { lane, edit, sent, props };
}

test("a reach the hub took is what the rows read until its echo: a pick back in between is sent, never taken for no change", async () => {
  const everywhere = { projects: { kind: "all" }, threads: { kind: "all_outside" }, except: [], lines: [] };
  const home = { projects: { kind: "none" }, threads: { kind: "all_outside" }, except: [], lines: [] };
  // A provider that follows Everywhere, kept to Personal & Home, then back before the row's echo of either.
  const provider = { target: { kind: "sandbox_provider", provider: "sbx_1" }, row: { rev: 10, reach: everywhere }, inherit: { inheriting: true, from: everywhere } };
  const { edit, sent, props } = await reachEdit([{ ok: true, rev: 11 }, { ok: true, rev: 12 }, { ok: true, rev: 13 }], provider);
  assert.equal(edit.inheriting(), true);
  assert.equal(await edit.set(home), true);
  // The hub has answered; the row still says Everywhere (rev 10). Read as Everywhere, picking Everywhere is no change.
  assert.equal(edit.inheriting(), false, "the row still at 10 reads as what was sent");
  assert.deepEqual(edit.r(), home);
  assert.equal(await edit.set(null), true);
  assert.equal(edit.inheriting(), true);
  // The first echo comes after the second write held: still what was sent last, never back to Personal & Home.
  props.row = { rev: 11, reach: home };
  props.inherit = { inheriting: false, from: everywhere };
  assert.equal(edit.inheriting(), true, "the first write's echo never shows over the second");
  assert.deepEqual(edit.r(), everywhere, "what it inherits, not the reach it had");
  // Custom from there starts as what it inherits, not as Personal & Home.
  assert.equal(await edit.set((from) => from), true);
  assert.deepEqual(sent.at(-1).reach, everywhere);
  // Caught up, the row is read again: a change made elsewhere shows.
  props.row = { rev: 14, reach: home };
  assert.deepEqual(edit.r(), home);
  // A refusal shows nothing it was not given.
  const no = await reachEdit([{ ok: false, why: "invalid", reason: "No" }], { ...provider });
  assert.equal(typeof (await no.edit.set(home)), "string", "refused, in words");
  assert.equal(no.edit.inheriting(), true);
});

test("Unbind pressed, then the question called off while the yes waits in the place's lane: nothing is unbound (#23779 Minor 2)", async () => {
  const stranded = { ok: false, why: "stranded", reason: "Spare box would leave out the thread Notes (thr_01M9TXDHNVSGE416VZ2Z9B9VY5) through its place: move them first, or force it to unbind them" };
  for (const called of [true, false]) {
    const { lane, edit, sent } = await reachEdit(called ? [stranded, stranded, { ok: true, rev: 12 }] : [stranded, { ok: true, rev: 12 }]);
    // Home to None: refused for a thread that stands on the place now, so it is held for the question.
    assert.equal(await edit.pickHome("none"), true);
    assert.deepEqual(edit.held()?.lost, ["Notes"]);
    assert.deepEqual(sent.map((s) => s.force), [false]);
    // Another write of the place (a Work change) holds the lane; the yes is pressed and waits behind it.
    let free;
    const work = lane.inLane(lane.placeLane("plc_1"), () => new Promise((r) => (free = r)));
    while (!free) await Promise.resolve();
    const yes = edit.unbind();
    assert.ok(yes instanceof Promise);
    assert.equal(edit.answering(), true, "busy from the press");
    assert.equal(edit.unbind(), null, "a second press sends nothing");
    // Cancel (or Escape, the backdrop, the page left: each calls the same `cancel`), while the yes is still queued.
    if (called) edit.cancel();
    free();
    await work;
    assert.equal(await yes, true);
    assert.equal(edit.answering(), false, "the press lets go as the yes answers, sent or not");
    if (called) {
      assert.deepEqual(sent.map((s) => s.force), [false], "no forced reach.set once the question was called off");
      assert.equal(edit.held(), null);
    } else {
      assert.deepEqual(sent.map((s) => s.force), [false, true], "the question still open: its yes goes, forced, once");
      assert.deepEqual(sent[1].reach.threads, { kind: "none" });
      assert.equal(edit.held(), null, "answered: the question closes");
    }
    // Asked again after it was called off: its yes goes as before.
    if (called) {
      assert.equal(await edit.pickHome("none"), true);
      assert.ok(edit.held());
      await edit.unbind();
      assert.deepEqual(sent.map((s) => s.force), [false, false, true]);
    }
  }
});

test("a yes queued for question A, called off, never forces A's reach while question B is open (held() !== force, #24080 m1)", async () => {
  const strand = (title, id) => ({ ok: false, why: "stranded", reason: `Spare box would leave out the thread ${title} (${id}) through its place: move them first, or force it to unbind them` });
  // S1 refused (question A); S2 refused (question B); anything more would hold.
  const { lane, edit, sent } = await reachEdit([strand("Notes", "thr_01M9TXDHNVSGE416VZ2Z9B9VY5"), strand("Plans", "thr_01M9TXDHNVSGE416VZ2Z9B9VY6"), { ok: true, rev: 12 }]);
  // S1: Home to None, refused for a thread that stands on the place now: question A opens.
  assert.equal(await edit.pickHome("none"), true);
  const a = edit.held();
  assert.deepEqual(a?.lost, ["Notes"]);
  // A Work write W holds the place's lane; S2 (Projects to None) queues behind it.
  let free;
  const work = lane.inLane(lane.placeLane("plc_1"), () => new Promise((r) => (free = r)));
  while (!free) await Promise.resolve();
  const s2 = edit.pickProjects("none");
  assert.ok(s2 instanceof Promise);
  // Unbind: A's forced yes queues behind S2.
  const yes = edit.unbind();
  assert.ok(yes instanceof Promise);
  // Cancel: A closes while S2 and A's yes still wait.
  edit.cancel();
  assert.equal(edit.held(), null);
  free();
  await work;
  // S2 runs (no question open, so it is sent), and is refused: question B opens.
  assert.equal(await s2, true);
  const b = edit.held();
  assert.ok(b && b !== a, "a question of its own");
  assert.deepEqual(b.lost, ["Plans"]);
  // A's yes runs with B open: a question is held (`!held()` would let it through), but it is not A, so nothing goes.
  assert.equal(await yes, true);
  assert.deepEqual(sent.map((x) => x.force), [false, false], "no forced reach.set for A while B is open");
  assert.deepEqual(sent[1].reach.projects, { kind: "none" });
  assert.equal(edit.held(), b, "B stays open, unanswered");
  assert.equal(edit.answering(), false, "the press lets go");
  // B's own yes still goes, forced, once.
  await edit.unbind();
  assert.deepEqual(sent.map((x) => x.force), [false, false, true]);
  assert.deepEqual(sent[2].reach.projects, { kind: "none" });
  assert.deepEqual(sent[2].reach.threads, { kind: "all_outside" }, "A's called-off Home to None never rides along on B's forced reach (#24366 m-B)");
  assert.equal(edit.held(), null);
});

test("a count saved as no number (NaN) never makes its ceiling NaN (#23779 nit)", async () => {
  const form = await loadTsx("settings/Form", { "../ui": { str } });
  assert.equal(form.countCeiling(3600, NaN), 3600, "Wait, seconds read from a value that is no number");
  assert.equal(form.countCeiling(10, 25), 25, "set elsewhere past its ceiling: steps down from where it is");
  assert.equal(form.countCeiling(10, 4), 10);
  assert.equal(form.countCeiling(10, Infinity), 10);
  assert.match(source("settings/Form.tsx"), /export const countCeiling = \(max: number, saved: number\): number => \(Number\.isFinite\(saved\) \? Math\.max\(max, saved\) : max\);/);
});

test("Keep idle as typed: blank for the place's own way, else 1 to 10080 whole minutes", () => {
  const bad = "Enter a whole number of minutes, or leave blank.";
  for (const ok of ["", "15", "1", "10080"]) assert.equal(places.idleCheck(ok), "", JSON.stringify(ok));
  for (const no of ["0", "1.5", "abc", "10081", "-5"]) assert.equal(places.idleCheck(no), bad, JSON.stringify(no));
});

test("LReachSection lives in its own leaf: Reach no longer reads DetailParts, so the two never import each other", () => {
  const reach = source("settings/Reach.tsx");
  assert.doesNotMatch(reach, /from "\.\/DetailParts"/);
  assert.doesNotMatch(reach, /function LReachSection/);
  assert.match(source("settings/DetailParts.tsx"), /from "\.\/Reach"/, "DetailParts still reads Reach (untouched)");
  const l = source("settings/LReach.tsx");
  assert.match(l, /import \{ LRows, LSection \} from "\.\/DetailParts";/);
  assert.match(l, /export function LReachSection\(props: \{\s*target: ReachTarget;[\s\S]*?row: Row;[\s\S]*?name: string;/);
  assert.match(source("settings/Places.tsx"), /import \{ LReachSection \} from "\.\/LReach";/);
});

test("Settings ends a row one way: marks on the column's edge, a group's values on one line; a sheet's search is a field, Dark's sheets hold a hairline", () => {
  const s2 = source("design/settings2.css");
  // Every frame: a chevron is 14, its ink moved onto the column's end edge by its shape, its value `--u-row-mark` in.
  assert.match(source("design/unified.css"), /--u-row-mark: 16px;/);
  assert.match(s2, /\n\.us-row > \.us-row-e > \.ic \{\s*flex: none;\s*width: 14px;\s*height: 14px;\s*margin-inline-start: calc\(var\(--u-row-mark\) - 22px\);/);
  for (const [mark, px] of [["", "3.1px"], ["[data-turns]", "4.6px"], ['[data-turns="all"]', "1.7px"]]) {
    assert.ok(s2.includes(`\n.us-row > .us-row-e > .ic${mark} > use {\n  translate: ${px};`), `${mark || "a mark"}: ${px}`);
    assert.ok(s2.includes(`\n.us-row > .us-row-e > .ic${mark}:is([dir=rtl],[dir=rtl] *) > use {\n  translate: -${px};`), `${mark || "a mark"} right to left: -${px}`);
  }
  // A row with a help mark ends in its own button, drawn into the row's end on every frame, with no fill over the value.
  assert.match(s2, /\n\.us-row > \.us-row-go \{\s*flex: none;\s*margin-inline-start: calc\(var\(--u-row-mark\) - 16px - var\(--u-tap\)\);\s*color: var\(--u-text-2\);/);
  // Heavier than the page's own small icon, which is 16 (screens.css, two classes and later): 14, as every row's mark.
  assert.match(s2, /\n\.us-row > \.us-row-go > \.ic \{\s*width: 14px;\s*height: 14px;/);
  assert.match(s2, /\n\.us-row-go > \.ic > use \{\s*translate: calc\(var\(--u-tap\) \/ 2 - 2\.4px\);/);
  assert.match(s2, /\.us-row\.us-press > \.us-row-go:is\(:hover, :active\):not\(:disabled\) \{\s*background: none;/);
  // A plain value in a group that has a chevron ends on the same line.
  assert.match(s2, /\.us-row:not\(\.us-press\) > \.us-row-e:has\(> :is\(\.us-row-v, code, \.um-int-tool\):last-child\) \{\s*margin-inline-end: var\(--u-row-mark\);/);
  // No sheet stands a chevron in from the edge again, but in the one pill that has its own (a long choice's).
  const inset = (f) => [...source(f).replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/([^{}]*)\{[^{}]*margin-inline(?:-end)?:[^;}]*\b11px/g)].map((m) => m[1].trim());
  for (const f of ["design/settings2.css", "design/settings-next.css", "design/settings-surfaces.css", "design/places2.css", "design/vault.css"]) assert.deepEqual(inset(f), [], f);
  assert.deepEqual(inset("design/settings-ends.css"), ['html:not([data-u-at="phone"]) .us-row.us-long > .us-row-e > .ic']);
  // The sheet's search: a field on the control's step, on a band of the sheet's own surface.
  assert.match(s2, /\.u-sheet-b > \.u-search::before \{\s*inset: -4px 0;\s*background: var\(--u-surf\);/);
  assert.match(s2, /\.u-sheet-b > \.u-search::after \{\s*inset: 0;\s*border-radius: inherit;\s*background: var\(--u-step\);/);
  assert.doesNotMatch(s2, /\.u-sheet-b > \.u-search \{[^}]*background: var\(--u-surf\)/, "the field in the sheet's own tone");
  // Dark, off the phone: a hairline of the rule's tone inside a sheet's edge, over its shadow, kept with the kit's own
  // sheet (unified.css, every sheet in the app), never in Settings' sheet (#20397 R1 M2).
  const kit = source("design/unified.css");
  const hair = /html:not\(\[data-mode="paper"\]\):not\(\[data-u-at="phone"\]\) \.u-sheet-in \{\s*box-shadow: inset 0 0 0 1px var\(--u-rule\), var\(--u-shadow-window\);\s*\}/;
  assert.match(kit, hair);
  assert.ok(kit.indexOf(".u-sheet[data-wide] .u-sheet-in {") < kit.search(hair), "right after the kit's own sheet");
  assert.doesNotMatch(s2, hair);
});
