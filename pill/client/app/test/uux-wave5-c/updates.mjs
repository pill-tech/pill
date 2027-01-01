// Wave U5-C, Updates as an area of pages (UNIFIED_SPEC 7.12, Updates; section 9's Settings 15 and Delta 5). No page:
// the pure parts of `settings/Updates.tsx` are read from its source (its JSX made calls that draw nothing, its imports
// stood in for but the few it needs given for real), and what the pages send and say is read from the source text.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { load } from "../ts.mjs";
import { AS_MARKUP, asEnglish } from "../i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../../src");
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"), {}, AS_MARKUP);

/** Anything: callable, any property, iterable (`const [a, b] = createSignal()` at a module's top). */
const stub = new Proxy(function () {}, {
  get: (_, k) => (k === Symbol.iterator ? function* () { yield stub; yield stub; } : k === Symbol.toPrimitive ? () => "" : stub),
  apply: () => stub,
  construct: () => stub,
});

/** Imports `src/<rel>.tsx` with no page: every import stood in for by `stub` but those named in `real`. */
async function loadTsx(rel, real = {}) {
  const js = ts.transpileModule(source(`${rel}.tsx`), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" },
  }).outputText;
  const deps = `__u5cu_${Math.random().toString(36).slice(2)}`;
  globalThis[deps] = { real, stub };
  const body = js
    .replace(/^import\s+["'][^"']+["'];?\s*$/gm, "")
    .replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, names, spec) => {
      const list = names.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
      return `const { ${list.join(", ")} } = new Proxy(globalThis.${deps}.real[${JSON.stringify(spec)}] ?? {}, { get: (t, k) => (k in t ? t[k] : globalThis.${deps}.stub) });`;
    })
    .replace(/^import\s+(\w+)\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, name) => `const ${name} = globalThis.${deps}.stub;`);
  assert.doesNotMatch(body, /^import\s/m, `an import of ${rel} was not stood in for`);
  const out = join(mkdtempSync(join(tmpdir(), "pill-u5cu-")), `${rel.replaceAll("/", "__")}.mjs`);
  writeFileSync(out, `const __h = () => null; const __F = () => null;\n${body}`);
  return import(pathToFileURL(out).href);
}

const str = (v) => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));
const plural = (n, w) => `${n} ${w}${n === 1 ? "" : "s"}`;
/** The iOS / Android app's signed UI update as this device says it: none here but where a test says so. */
let ota = { enabled: false, usingOta: false };
const words = await load("fleet/words");
const fleet = await load("fleet/data", { "../sync": "const read = () => {}; const send = () => {};", "../ui": `const str = ${str.toString()};` });
const logic = await load("shell/whatsNewLogic");
const progress = await load("fleet/progress");
const model = await load("settings/notificationsModel");
const zones = await load("settings/zoneList");
const updater = await load("shell/desktopUpdater");
const standing = await load("shell/desktopStanding");
const upd = await loadTsx("settings/Updates", {
  "../shell/desktopUpdater": updater,
  "../shell/desktopStanding": standing,
  // No desktop app here: what stands is what the hub says of one.
  "../shell/Update": { desktopStanding: (row) => standing.readStanding(row?.desktop_update) },
  "../fleet/progress": progress,
  "../ui": { str },
  "./Overlay": { plural },
  "../fleet/words": words,
  "../fleet/data": fleet,
  "../features": { hasFeature: () => true },
  "./notificationsModel": model,
  "./zoneList": zones,
  "../shell/mobileOta": { otaState: () => ota },
  "./MobileOtaSection": { MOBILE_APP: "Mobile app", BUILT_IN: "Built-in version" },
  "../shell/whatsNewLogic": logic,
});
const S = source("settings/Updates.tsx");

const counts = (over = {}) => ({ nodes: 0, done: 0, updating: 0, waiting: 0, queued_offline: 0, failed: 0, rolled_back: 0, skipped: 0, ...over });
const ws = (over = {}) => ({ hub_version: "0.1.1-redpill.9", ...over });
const rollout = (state, over = {}) => ({ target_version: "0.1.1-redpill.10", channel: "redpill", state, wave: 1, include_hub: true, started_at: 1, counts: counts(), updated_at: 1, ...over });
const offer = { version: "0.1.1-redpill.10", manifest_seq: 1, published_at: 1_797_000_000, checked_at: 1 };

test("Settings 15: the area's line on the list of Settings says the first that holds", () => {
  assert.equal(upd.updatesAreaLine(ws({ fleet: rollout("halted"), update_available: offer })), "Update stopped");
  assert.equal(upd.updatesAreaLine(ws({ fleet: rollout("paused") })), "Update paused");
  assert.equal(upd.updatesAreaLine(ws({ fleet: rollout("rolling") })), "Updating to 0.1.1-redpill.10");
  assert.equal(upd.updatesAreaLine(ws({ update_available: offer, fleet: rollout("done") })), "0.1.1-redpill.10 available");
  assert.equal(upd.updatesAreaLine(ws()), "Up to date");
  assert.equal(upd.updatesAreaLine(ws(), "fetch_failed"), "Couldn't check");
  assert.equal(upd.updatesAreaLine(ws({ fleet: rollout("cancelled") })), "Up to date");
});

test("Delta 5: an update's section is named by how it stands, and \"Updated to\" only once it is done", () => {
  const names = ["rolling", "paused", "halted", "cancelled", "done"].map((s) => upd.rolloutTitle(rollout(s)));
  assert.deepEqual(names, ["Updating to 0.1.1-redpill.10", "Update to 0.1.1-redpill.10 paused", "Update to 0.1.1-redpill.10 stopped", "Update to 0.1.1-redpill.10 cancelled", "Updated to 0.1.1-redpill.10"]);
  assert.equal(names.filter((n) => /Updated to/.test(n)).length, 1);
  // Said once in the source too: the one section name, nowhere else (comments aside).
  const code = S.replace(/\/\/.*$/gm, "").replace(/\/\*[\s\S]*?\*\//g, "");
  assert.equal(code.match(/Updated to/g)?.length, 1, "one \"Updated to\" in the code");
  assert.match(code, /if \(r\.state === "done"\) return `Updated to \$\{v\}`;/);
  // The section's name is its title, never a line under another.
  assert.match(S, /<LSection name=\{rolloutTitle\(r\(\)\)\}/);
});

test("Settings 15: what taking a release touches, the confirm's words, and the way back from Cancel", () => {
  assert.equal(upd.appliesTo(false, 4), "Hub only");
  assert.equal(upd.appliesTo(true, 0), "Hub only");
  assert.equal(upd.appliesTo(undefined, 1), "Hub and 1 machine");
  assert.equal(upd.appliesTo(true, 3), "Hub and 3 machines");
  // The hub runs it already: the machines alone.
  assert.equal(upd.appliesTo(true, 3, false), "3 machines");
  assert.equal(upd.appliesTo(true, 0, false), "Machines");
  assert.equal(upd.startLead(true, 1, false), "1 machine updates.");
  assert.equal(upd.startLead(true, 2, false), "2 machines update.");
  assert.equal(upd.startTitle({ version: "v0.3.1", updates_hub: false }), "Update machines to 0.3.1?");
  assert.equal(upd.startTitle({ version: "0.3.1" }), "Update to 0.3.1?");
  // A certified build is shown as the release; its own version otherwise.
  assert.equal(upd.shownVersion({ version: "0.3.0", display_version: "0.3.1" }), "0.3.1");
  assert.equal(upd.shownVersion({ version: "0.2.4" }), "0.2.4");
  // A machine the catch-up reaches, as the hub says (`update_available`): never said to be up to date. One it does not
  // reach (newer, another track, no build for it) says its state, whatever its version.
  const catchUp = { version: "0.3.1", updates_hub: false };
  assert.equal(upd.rowState({ state: "current", update_available: true }, catchUp, null), "Update available");
  assert.equal(upd.rowState({ state: "current" }, catchUp, null), "Up to date");
  assert.equal(upd.rowState({ state: "current", update_available: false }, catchUp, null), "Up to date");
  assert.equal(upd.rowState({ state: "current", update_available: true }, { version: "0.3.1" }, null), "Up to date", "an update of the hub says nothing of the row");
  // Under way with no stage said: still finer than "Updating" by its state.
  assert.equal(upd.rowState({ state: "staging", update_available: true }, catchUp, null), "Downloading & verifying");
  assert.equal(upd.rowState({ state: "swapping" }, null, null), "Restarting");
  assert.equal(upd.rowState({ state: "unknown" }, null, null), "Updating");
  assert.equal(upd.rowState({ state: "draining", progress: { stage: "draining", active_turns: 2 } }, null, null), "Waiting for 2 to finish");
  assert.equal(upd.reachedBy({ state: "current", update_available: true }, catchUp, null), true);
  assert.equal(upd.reachedBy({ state: "current", update_available: true }, null, null), false);
  // One a last rollout left skipped, failed or rolled back is reached all the same; one updating now is not.
  for (const state of ["skipped", "failed", "rolled_back", "done", "waiting"]) assert.equal(upd.reachedBy({ state, update_available: true }, catchUp, null), true, state);
  // A state this app does not know is read as one under way (the hub's `busy`): never reached, said "Updating".
  for (const state of ["staging", "draining", "swapping", "unknown"]) assert.equal(upd.reachedBy({ state, update_available: true }, catchUp, null), false, state);
  assert.equal(upd.rowState({ state: "unknown", update_available: true }, catchUp, null), "Updating");
  // One the machines' rollout under way (rolling, paused or stopped) holds for a later wave, or until it is back online,
  // or failed or rolled back, is that rollout's: it says its state, never "Update available". Once it ends (done,
  // cancelled), or with none, the catch-up reaches it again.
  const machinesOnly = (state) => rollout(state, { target_version: "0.3.1", include_hub: false });
  const held = { waiting: "Waiting", queued_offline: "Update queued (offline)", failed: "Failed", rolled_back: "Rolled back" };
  for (const r of ["rolling", "paused", "halted"]) {
    for (const [state, said] of Object.entries(held)) {
      assert.equal(upd.reachedBy({ state, update_available: true }, catchUp, machinesOnly(r)), false, `${state} while ${r}`);
      assert.equal(upd.rowState({ state, update_available: true }, catchUp, machinesOnly(r)), said, `${state} while ${r}`);
    }
    // The rest of the rows say what they said: one it left behind or skipped is still reached.
    for (const state of ["current", "skipped", "done"]) assert.equal(upd.reachedBy({ state, update_available: true }, catchUp, machinesOnly(r)), true, `${state} while ${r}`);
    assert.equal(upd.rowState({ state: "current", update_available: true }, catchUp, machinesOnly(r)), "Update available", `current while ${r}`);
  }
  for (const r of ["done", "cancelled", null]) {
    for (const state of Object.keys(held)) {
      assert.equal(upd.reachedBy({ state, update_available: true }, catchUp, r && machinesOnly(r)), true, `${state} after ${r}`);
      assert.equal(upd.rowState({ state, update_available: true }, catchUp, r && machinesOnly(r)), "Update available", `${state} after ${r}`);
    }
  }
  // The page passes the rollout to every row, filter and count it marks.
  assert.match(S, /reachedBy\(n, available\(\), rollout\(\)\) \? "behind"/);
  assert.match(S, /filter\(\(n\) => reachedBy\(n, a, rollout\(\)\)\)\.length/);
  assert.equal(S.match(/rowState\(n, available\(\), rollout\(\)\)/g)?.length, 2);
  // Never one that leaves the rollout out: it would mark a row the rollout holds as reached.
  assert.doesNotMatch(S, /\b(reachedBy|rowState)\(n, (a|available\(\))\)/);
  // A row's offer as one key: another look (or none) moves it.
  assert.equal(upd.offerKey(null), "");
  assert.notEqual(upd.offerKey({ ...catchUp, manifest_seq: 1, checked_at: 1 }), upd.offerKey({ ...catchUp, manifest_seq: 1, checked_at: 2 }));
  assert.notEqual(upd.offerKey({ ...catchUp, manifest_seq: 1, checked_at: 1 }), upd.offerKey({ ...catchUp, updates_hub: true, manifest_seq: 1, checked_at: 1 }));
  // Named for the machines under "Running {v}", never "available" for what the hub runs.
  assert.equal(upd.offerName({ version: "v0.3.1", updates_hub: false }), "0.3.1 for machines");
  assert.equal(upd.offerName({ version: "0.3.1" }), "0.3.1 available");
  // An update that leaves the hub out names the machines, as it stands.
  const machines = (state) => upd.rolloutTitle({ state, target_version: "0.3.1", include_hub: false });
  assert.deepEqual(["rolling", "paused", "halted", "cancelled", "done"].map(machines), ["Updating machines to 0.3.1", "Machine update paused", "Machine update stopped", "Machine update cancelled", "Machines updated to 0.3.1"]);
  assert.equal(upd.rolloutTitle({ state: "done", target_version: "0.3.1", include_hub: true }), "Updated to 0.3.1");
  assert.equal(upd.updatesLine(ws({ fleet: rollout("rolling", { include_hub: false }) })), "Updating machines to 0.1.1-redpill.10");
  assert.equal(upd.updatesAreaLine(ws({ fleet: rollout("rolling", { include_hub: false }) })), "Updating machines to 0.1.1-redpill.10");
  assert.equal(upd.updatesLine(ws({ update_available: { version: "0.1.1-redpill.9", manifest_seq: 1, published_at: 1, checked_at: 1, updates_hub: false } })), "0.1.1-redpill.9 for machines");
  assert.equal(upd.updatesAreaLine(ws({ update_available: { version: "0.1.1-redpill.9", manifest_seq: 1, published_at: 1, checked_at: 1, updates_hub: false } })), "0.1.1-redpill.9 for machines");
  assert.equal(upd.startLead(false, 3), "Only the hub updates.");
  assert.equal(upd.startLead(true, 0), "Only the hub updates.");
  // Machines, the locked word (rules, Dec 13), never "nodes" on screen.
  assert.equal(upd.startLead(true, 2), "The hub and 2 machines update.");
  assert.equal(upd.startLead(true, 1), "The hub and 1 machine update.");
  assert.doesNotMatch(S, /plural\([a-z]+, "node"\)/);
  assert.equal(upd.keepWord("rolling"), "Keep updating");
  assert.equal(upd.keepWord("paused"), "Keep paused");
  assert.equal(upd.keepWord("halted"), "Don't cancel");
  const r = rollout("rolling", { counts: counts({ nodes: 5, done: 2, updating: 1, failed: 1 }) });
  assert.deepEqual(upd.nodesUpdated(r), { value: "2 of 5 machines", line: "1 updating, 1 failed" });
  assert.deepEqual(upd.nodesUpdated(rollout("done", { counts: counts({ nodes: 1, done: 1 }) })), { value: "1 of 1 machine", line: "" });
  assert.match(S, /title=\{startTitle\(available\(\)\)\}/);
  assert.match(S, /title=\{`Cancel the update to \$\{plainVersion\(rollout\(\)\?\.target_version\)\}\?`\}/);
  assert.match(S, /lead="Machines that updated stay updated\. The rest stay on their version\."/);
  assert.match(S, /ok="Cancel update"/);
  // Asked first only where taking it interrupts running threads (a hub that does not say is read as interrupting).
  // Opened with nothing said of an earlier press.
  assert.match(S, /const update = \(a: UpdateAvailable\) => \(a\.interrupts_threads !== false \? \(setWhy\(""\), setAsking\("start"\)\) : void start\(\)\);/);
  // The hub goes with every update started here, unless it runs the release already and the machines alone catch up.
  assert.match(S, /run\("fleet\.update_start", \{ version: v\.version, include_hub: v\.updates_hub !== false \}, "Not started"\)/);
});

test("Settings 15: the area's pages by address, named for the shell, and an address that names nothing (P1-8)", () => {
  assert.equal(upd.updatesTitle([]), "Updates");
  assert.equal(upd.updatesTitle(["whats-new"]), "What's new");
  assert.match(upd.updatesTitle(["whats-new", "0.1.1-redpill.8"]), /redpill\.8/);
  // Release notes are What's new's now (spec v2): their own page is gone, its address names nothing.
  for (const bad of [["nope"], ["release-notes"], ["release-notes", "x"], ["whats-new", "a", "b"]]) assert.equal(upd.updatesTitle(bad), "Not found", bad.join("/"));
  // The AreaDef U5-A's SettingsAt mounts: the body only, its own name never drawn twice.
  assert.match(S, /export const updatesArea: AreaDef = \{\s*Area: \(p\) => <UpdatesArea path=\{p\.path\} go=\{p\.go\} \/>,\s*title: updatesTitle,\s*index: updatesIndex,\s*says: \(\) => updatesSays\(workspaceRow\(\)\),\s*waits: \(\) => updatesWaits\(workspaceRow\(\)\),\s*\/\/[^\n]*\n\s*calm: \(\) => updateFields\(workspaceRow\(\)\)\.rollout\?\.state !== "halted",\s*wide: \(path\) => updatesWide\(path, workspaceRow\(\)\),\s*\};/);
  assert.doesNotMatch(S, /\b(AreaPage|Ledger|InfoRow|LeadRow|NotFound)\b|^import \{[^}]*\} from "\.\/areaPage";/m, "no second title, Back or Not found of its own");
  assert.match(S, /import type \{ AreaDef, AreaProps \} from "\.\/areaPage";/);
  assert.match(S, /<Match when=\{page\(\) === ""\}>\s*<UpdatesPage go=\{props\.go\} \/>/);
  assert.match(S, /<Match when=\{page\(\) === "whats-new" && props\.path\.length <= 2\}>\s*<WhatsNewPage go=\{props\.go\} version=\{props\.path\[1\] \?\? null\} \/>/);
  assert.doesNotMatch(S, /release-notes|ReleaseNotesPage/, "the retired page or its address");
  // Pages lead to each other with the shell's go(area, path).
  assert.match(S, /props\.go\("updates", \["whats-new"\]\)/);
  assert.match(S, /props\.go\("updates", \["whats-new", normalizeVersion\(r\.version\) \?\? r\.version\]\)/);
  // Nothing opens by itself: no fold, no sheet, no scrolling to the page from the banner.
  assert.doesNotMatch(S, /openWhatsNew|scrollWithin|<details class="pfn"/);
  const finds = upd.updatesIndex();
  for (const name of ["Check for updates", "Release track", "What's new"]) assert.ok(finds.some((f) => f.name === name), name);
  assert.deepEqual(finds.find((f) => f.name === "What's new").path, ["whats-new"]);
  // A search for "release notes" lands on What's new, the one place they are.
  assert.equal(finds.some((f) => f.name === "Release notes"), false);
  assert.match(finds.find((f) => f.name === "What's new").words, /\brelease notes\b/);
  assert.match(finds.find((f) => f.name === "What's new").words, /\bavailable\b/);
});

test("the mobile app's own section: found by Settings' search only where it is drawn, and above Advanced", () => {
  const names = () => upd.updatesIndex().map((f) => f.name);
  assert.equal(names().includes("Mobile app"), false, "a browser, the desktop app, F-Droid's");
  try {
    ota = { enabled: true, usingOta: false };
    assert.ok(names().includes("Mobile app"));
    assert.equal(names().includes("Built-in version"), false, "nothing to reset");
    ota = { enabled: true, usingOta: true };
    const reset = upd.updatesIndex().find((f) => f.name === "Built-in version");
    assert.match(reset.words, /\breset\b/);
    assert.deepEqual(reset.path, []);
  } finally {
    ota = { enabled: false, usingOta: false };
  }
  const at = S.indexOf("<MobileOtaSection ");
  assert.ok(at > S.indexOf('<LSection name="Version"') && at < S.indexOf('data-sec-name="Advanced"'), "Advanced stays last");
});

test("Settings 15: what the area's row counts, and the wide measure only while the Nodes table shows", () => {
  assert.equal(upd.updatesWaits(ws({ fleet: rollout("halted") })), 1, "Update stopped is counted");
  for (const st of ["rolling", "paused", "done", "cancelled"]) assert.equal(upd.updatesWaits(ws({ fleet: rollout(st) })), 0, st);
  assert.equal(upd.updatesWaits(ws({ update_available: offer })), 0);
  // The desktop app's update, staged and waiting for its restart, is counted, and is nothing gone wrong; one on its way is not.
  const own = (phase) => ws({ update_available: offer, desktop_update: { phase, running_version: "0.1.1-redpill.9", available_version: "0.1.1-redpill.10", install_mode: "self_update", can_restart: phase === "ready" } });
  assert.equal(upd.updatesWaits(own("ready")), 1);
  assert.equal(upd.updatesWaits(own("downloading")), 0);
  assert.doesNotMatch(upd.updatesAreaLine(own("ready")), /available/);
  assert.match(S, /calm: \(\) => updateFields\(workspaceRow\(\)\)\.rollout\?\.state !== "halted",/);
  assert.equal(upd.updatesWide([], ws({ fleet: rollout("rolling", { counts: counts({ nodes: 3 }) }) })), true);
  assert.equal(upd.updatesWide([], ws({ fleet: rollout("rolling") })), false, "the hub's alone: no table");
  assert.equal(upd.updatesWide([], ws()), false);
  assert.equal(upd.updatesWide(["whats-new"], ws({ fleet: rollout("rolling", { counts: counts({ nodes: 3 }) }) })), false);
});

test("Focus: after a change of page it is on the page's name unless something on the page has it (P2-11)", () => {
  assert.match(S, /createEffect\(\s*\(\) => props\.path\.join\("\/"\),/);
  assert.match(S, /if \(!at \|\| at === document\.body \|\| !at\.isConnected\) document\.getElementById\("us-t"\)\?\.focus\(\{ preventScroll: true \}\);/);
});

test("Settings 15: the hub stays on its version where the update leaves it out or it skipped, with its reason under it (P2-11)", () => {
  const run = "0.1.1-redpill.9";
  assert.deepEqual(upd.hubStaysWords(rollout("done", { include_hub: false }), { state: "pending" }, run), { value: `Stays on ${run}`, line: "" });
  assert.equal(upd.hubStaysWords(rollout("done", { include_hub: false }), { state: "skipped", code: "different_channel" }, run).line, "On another release track");
  assert.deepEqual(upd.hubStaysWords(rollout("done"), { state: "skipped" }, run), { value: `Stays on ${run}`, line: "Not updated" });
  assert.equal(upd.hubStaysWords(rollout("done"), { state: "done" }, run), null, "the hub went with it");
  assert.equal(upd.hubStaysWords(rollout("done", { include_hub: false, target_version: run }), { state: "skipped" }, run), null, "already on that version");
  assert.equal(upd.hubStaysWords(null, null, run), null);
  assert.match(S, /<Show when=\{hubStays\(\)\}>\{\(h\) => <LRow name="Hub" line=\{h\(\)\.line\} value=\{h\(\)\.value\} \/>\}<\/Show>/);
});

test("Check for updates: a look that failed, or was refused, says so in a toast as well as under Running (P2-11)", () => {
  const check = S.slice(S.indexOf("const check = async () => {"), S.indexOf("// The hub's last look for a release failed"));
  assert.match(check, /if \(c\.check_code\) toast\(\{ text: "Couldn't check for updates", tone: "fault" \}\);/);
  assert.match(check, /setCheckRefused\(true\);\s*setAskedFailed\(true\);\s*setLastLookFailed\(true\);\s*toast\(\{ text: "Couldn't check for updates", tone: "fault" \}\);/);
  // The line down a moment, or the hub swapping, is not a failed look.
  assert.match(check, /if \(!\(hubUpdating\(\) \|\| lineDown\(e\)\)\)/);
});

test("Delta 5: the Version section: Running, What's new ending New until read, the track's own select, and Check for updates on fleet.check", () => {
  assert.match(S, /<LSection name="Version" id="upd-h" class="upa">/);
  assert.match(S, /<LRow\s+name="Running"/);
  assert.match(S, /"Couldn't check for updates"/);
  assert.match(S, /return checkFailed\(\) \? "Couldn't check for updates" : "Up to date";/);
  // "New" until read, unless a release on offer with notes is in What's new: then its version (spec v2).
  assert.match(S, /<LRow\s+name="What's new"\s+value=\{whatsNew\(\) && whatsNew\(\) !== "New" \? <span class="num" data-incoming>\{whatsNew\(\)\}<\/span> : whatsNew\(\)\}\s+detailKey="whats-new"/);
  assert.equal(upd.whatsNewRowValue(null, false, "0.1.1-redpill.9", true), "New");
  assert.match(S, /<Select\s+aria-labelledby=\{trackId\}\s+aria-describedby=\{`\$\{trackId\}-d`\}\s+value=\{track\(\)\}\s+disabled=\{live\(rollout\(\)\)\}\s+options=\{TRACKS\}/);
  assert.match(S, /send\("workspace\.set_release_channel", \{ release_channel: to \}\)/);
  assert.match(S, /Can't be changed during an update\./);
  assert.match(S, /Check for updates\s*<\/button>/);
  assert.match(S, /const c = await checkNow\(\);/);
  assert.match(S, /toast\(`Update available: \$\{plainVersion\(c\.available\.version\)\}`\)/);
  assert.match(S, /toast\("Up to date"\)/);
  // Not during an update.
  assert.match(S, /<Show when=\{!live\(rollout\(\)\)\}>\s*<LActs>\s*<button type="button" class="u-btn" data-check aria-disabled=/);
  assert.deepEqual(upd.TRACKS.map((t) => t.name), ["Stable", "Redpill"]);
});

test("Settings 15: the Nodes section: at most 300 rows, a Show filter of the shared select, and its note while fewer show", () => {
  assert.equal(upd.NODE_ROWS_MOST, 300);
  assert.equal(upd.POLL_MS, 3000);
  assert.match(S, /<SelectIn id=\{filterId\} value=\{filter\(\)\} options=\{filters\(\)\}/);
  assert.match(S, /cols=\{\[\{ name: "Machine" \}, \{ name: "Version" \}, \.\.\.\(anyReason\(\) \? \[\{ name: "Reason" \}\] : \[\]\), \{ name: "State" \}\]\}/);
  // The filter is labelled "Show", never by the section's name (P2-11 minor): SelectIn takes its label by id.
  assert.match(S, /<span class="q" id=\{filterId\}>\s*Show\s*<\/span>\s*<SelectIn id=\{filterId\}/);
  assert.match(S, /<LSection name="Machines" id=\{sectionId\}/);
  // A failed or rolled-back node marks its row's last cell (the state) as a fault.
  assert.match(S, /fault: n\.state === "failed" \|\| n\.state === "rolled_back",/);
  assert.match(S, /\{drawn\(\)\.length\} of \{nodes\(\)\.length\}/);
  assert.match(S, /setReadWhy\("Couldn't load the machines"\)/);
  // Read when it opens, and every three seconds only while it is on screen and the update rolls or is paused.
  assert.match(S, /const polling = \(\) => onScreen\(\) && pageShown\(\) && !!rollout\(\) && \(rollout\(\)!\.state === "rolling" \|\| rollout\(\)!\.state === "paused"\);/);
});

const feed = {
  schema: 1,
  channel: "redpill",
  current_version: "0.1.1-redpill.9",
  releases: [
    { version: "0.1.1-redpill.10", released_at: "2026-12-13", title: "Not installed", summary: "", highlights: [{ id: "x", title: "X", description: "" }], sections: [] },
    { version: "0.1.1-redpill.9", released_at: "2026-12-12", title: "Batches 60-61", summary: "Sum", highlights: [{ id: "a", title: "A", description: "" }], sections: [{ id: "fixes", title: "Fixes", items: [{ id: "b", title: "B", description: "" }] }] },
    { version: "0.1.1-redpill.8", released_at: "2026-12-10", title: "Before", summary: "", highlights: [{ id: "c", title: "C", description: "" }], sections: [] },
  ],
};

test("What's new: the newest release that runs, with those before it; an earlier one by its own address; none for another", () => {
  const v = upd.whatsNewView(feed, "0.1.1-redpill.9", false);
  assert.equal(v.version, "0.1.1-redpill.9", "never a release found and not installed");
  assert.equal(v.title, "Batches 60-61");
  assert.deepEqual(v.earlierReleases.map((r) => r.version), ["0.1.1-redpill.8"]);
  const earlier = upd.whatsNewView(feed, "0.1.1-redpill.8", true);
  assert.equal(earlier.version, "0.1.1-redpill.8");
  assert.equal(upd.whatsNewView(feed, "0.1.1-redpill.7", true), null, "a version the notes do not have");
  assert.equal(upd.whatsNewView({ ...feed, releases: [] }, "0.1.1-redpill.9", false), null);
  assert.match(S, /"No release notes yet for this track\."/);
  assert.match(S, /label: all\(\) \? "Collapse all" : "Expand all"/);
  assert.match(S, /<LSection name="Earlier updates">/);
  assert.match(S, /v\(\)\.earlierReleases\.slice\(0, EARLIER_MOST\)/);
  assert.match(S, /<LRow name="Release track" value="Redpill" \/>/);
  // Read once opened, as the sheet What's new marks it: only a release known to run.
  assert.match(S, /send\("member\.whats_new_seen", \{ version: v \}\)/);
  assert.match(S, /if \(now && compareVersions\(version, now\) <= 0\) markSeen\(/);
  // The other wave's sheet is read from, never changed: its feed reader is imported.
  assert.match(S, /import \{ hubFeed \} from "\.\.\/shell\/WhatsNew";/);
});

test("the exports other screens use stay", () => {
  for (const name of ["wantUpdates", "updatesWanted", "takeUpdatesWanted", "updatesLine", "hasUpdates", "nodeVersion", "showMachines", "UpdatesArea", "TRACKS", "trackLine", "updatesAreaLine", "updatesTitle", "updatesIndex", "updatesWaits", "updatesWide", "hubStaysWords"]) assert.equal(typeof upd[name] === "function" || Array.isArray(upd[name]), true, name);
  assert.equal(typeof upd.updatesArea, "object");
  assert.equal(upd.updatesArea.title, upd.updatesTitle);
  assert.equal(upd.updatesArea.index, upd.updatesIndex);
  for (const k of ["Area", "says", "waits", "wide"]) assert.equal(typeof upd.updatesArea[k], "function", k);
});

test("P2-5: the Update confirm lists what stops, the running threads, which resume after the update", () => {
  assert.deepEqual(upd.updateStops(["Fix the login", "Draft the notes"]), { groups: [{ name: "Running threads", items: ["Fix the login", "Draft the notes"], n: 2, note: "Resume after the update" }] });
  assert.deepEqual(upd.updateStops([]).groups[0].n, 0);
  assert.match(S, /lead=\{startLead\(available\(\)\?\.updates_nodes, reached\(\), available\(\)\?\.updates_hub\)\}\s+ok="Update"\s+stops=\{stopsNow\(\)\}/);
  // What stops is one list for every confirm that stops threads (the hub's, the machines' and the app's own), and none
  // says it before the running threads are read.
  assert.match(S, /const stopsNow = \(\): Stops => \(\{ \.\.\.updateStops\(runningThreads\(\)\.map\(\(runningThread\) => str\(runningThread\.title\) \|\| "Untitled"\)\), busy: !threads\.loaded\(\) \}\);/);
  assert.equal((S.match(/stops=\{stopsNow\(\)\}/g) ?? []).length, 5);
  assert.equal((S.match(/\bstops=\{/g) ?? []).length, 5, "no confirm here lists what stops by itself");
  assert.doesNotMatch(S, /Running threads stop, and resume after the update\./, "said once, as the confirm's list");
});

test("P2-5: a refused Release track change says so in a toast, and the area says \"Couldn't check\" after a failed look", () => {
  const track = S.slice(S.indexOf("const setTrack = async"), S.indexOf("const [asking, setAsking]"));
  assert.match(track, /if \(said\) toast\(\{ text: said, tone: "fault" \}\);/);
  assert.match(track, /setWhy\("Track not changed"\);\s*toast\(\{ text: "Track not changed", tone: "fault" \}\);/);
  assert.match(S, /export const updatesSays = \(ws: Row \| undefined\): string => updatesAreaLine\(ws, lastLookFailed\(\) \? "failed" : null\);/);
  // Written from every look: the hub's own (fleet.status), one asked for, one refused.
  assert.match(S, /if \(asked === asks && !looking\) setLastLookFailed\(!!s\.check_code\);/);
  assert.match(S, /setLastLookFailed\(!!c\.check_code\);/);
  assert.match(S, /setAskedFailed\(true\);\s*setLastLookFailed\(true\);/);
});

test("P2-4: each page's sections stand in U5-A's column directly, 32 apart: no wrapper of its own, and no filled card", () => {
  for (const page of ["function UpdatesPage(", "function WhatsNewPage("]) {
    assert.ok(S.includes(page), page);
    const body = S.slice(S.indexOf(page));
    const col = body.slice(body.indexOf("<LPage"), body.indexOf("</LPage>"));
    assert.doesNotMatch(col, /^\s{6}<div class="(upa|upr|upw)"/m, `${page} wraps its sections`);
    assert.doesNotMatch(col, /<div class="(upa|upw)"[^>]*>\s*<LSection/, page);
  }
  assert.doesNotMatch(S, /class="[^"]*\bpfr\b/, "the rollout is a section, not the old filled card");
  assert.doesNotMatch(S, /id="pl-upd"/);
  assert.match(S, /<span hidden data-page="updates" ref=\{\(el\) => \(marker = el\)\} \/>\s*<\/LPage>/, "the poll's watch on the column, last");
  assert.match(S, /section = marker\?\.parentElement \?\? undefined;/);
});

test("Auto-update: a choice in Version under Release track, sent as workspace.set_auto_update, picked at once and put back on a refusal", () => {
  assert.deepEqual(upd.AUTO_UPDATES, [
    { value: "off", name: "Off" },
    { value: "non_interrupting", name: "Non-interrupting only" },
    { value: "all", name: "All updates" },
  ]);
  assert.equal(upd.autoLine("off"), "Check automatically; start updates manually");
  assert.equal(upd.autoLine("non_interrupting"), "Install updates that don't interrupt running threads");
  assert.equal(upd.autoLine("all"), "Install every release on this track automatically");
  // Where the desktop app updates the hub: downloaded by itself, and restarted into: at once, or once no thread runs.
  assert.deepEqual(["off", "non_interrupting", "all"].map((a) => upd.autoLine(a, true)), ["Check automatically; start updates manually", "Download automatically; restart when no threads run", "Download and restart automatically"]);
  // The desktop app keeps to the same schedule: it is said alike wherever the hub updates from.
  assert.match(S, /line=\{scheduleLine\(schedule\(\), autoOff\(\), /);
  assert.match(S, /line=\{managed\(\) \? "In the background; install on quit" : "In the background, without installing"\}/);
  // Found by Settings' search.
  assert.ok(upd.updatesIndex().some((f) => f.name === "Auto-update" && f.path.length === 0 && /automatic/.test(f.words)));
  // Always drawn (never behind showTrack), right under the track's row, with the track's row parts.
  const version = S.slice(S.indexOf('<LSection name="Version"'), S.indexOf("</LSection>", S.indexOf('<LSection name="Version"')));
  assert.ok(version.indexOf('data-row="track"') < version.indexOf('data-row="auto-update"'), "under Release track");
  assert.ok(version.indexOf('data-row="auto-update"') > version.indexOf("</Show>", version.indexOf('data-row="track"')), "outside the track's Show");
  assert.match(version, /<li data-row="auto-update">\s*<div class="us-row us-pick">\s*<LWords name="Auto-update" nameId=\{autoId\} lineId=\{`\$\{autoId\}-d`\} line=\{autoLine\(autoUpdate\(\), managed\(\)\)\} \/>/);
  assert.match(version, /aria-labelledby=\{autoId\}\s*aria-describedby=\{`\$\{autoId\}-d`\}\s*value=\{autoUpdate\(\)\}\s*options=\{AUTO_UPDATES\}/);
  // The pick shown at once; refused, back on what is saved with a toast.
  const auto = S.slice(S.indexOf("const setAuto = async"), S.indexOf("const [asking, setAsking]"));
  assert.match(auto, /send\("workspace\.set_auto_update", \{ auto_update: to \}\)/);
  assert.match(auto, /setPickingAuto\(to\);/);
  assert.match(auto, /if \(said\) toast\(\{ text: said, tone: "fault" \}\);/);
  assert.match(auto, /toast\(\{ text: "Auto-update not changed", tone: "fault" \}\);/);
  assert.match(auto, /if \(!took\) setPickingAuto\(null\);/);
  // The row moving clears a pick taken (its push before the answer or after) and one left out by a change elsewhere.
  assert.match(S, /createEffect\(savedAuto, \(s\) => \{\s*if \(!savingAuto\(\) \|\| pickingAuto\(\) === s\) setPickingAuto\(null\);\s*\}\);/);
  // Read from the workspace row as the update parts read it.
  assert.match(S, /const savedAuto = \(\): AutoUpdate => f\(\)\.autoUpdate;/);
});

test("Advanced: the schedule's named windows are the record's, said with their spans; a pick keeps the zone, Custom the span in use", () => {
  const rust = readFileSync(resolve(SRC, "../../../crates/proto/src/fleet.rs"), "utf8");
  const spans = Object.fromEntries([...rust.matchAll(/AutoUpdateTiming::(Night|Morning|Evening) => Some\(\((\d+) \* 60, (\d+) \* 60\)\)/g)].map((m) => [m[1].toLowerCase(), [m[2] * 60, m[3] * 60]]));
  assert.deepEqual(fleet.TIMING_WINDOW, spans);
  assert.deepEqual(upd.SCHEDULES.map((o) => o.name), ["Immediately", "At night · 02:00–05:00", "Early morning · 05:00–07:00", "Evening · 20:00–23:00", "Custom"]);
  // The row: the default is left out of it, and one this app cannot read is Immediately.
  for (const v of [undefined, null, {}, { timing: "fortnightly" }, { timing: "custom", start_minute: 5 }, { timing: "custom", start_minute: 5, end_minute: 1440 }]) assert.deepEqual(fleet.scheduleOf(v), { timing: "immediately" });
  const late = fleet.scheduleOf({ timing: "custom", start_minute: 1380, end_minute: 60, timezone: "Asia/Dubai" });
  assert.equal(upd.scheduleWords(late), "23:00–01:00");
  assert.equal(upd.scheduleWords({ timing: "night" }), "At night · 02:00–05:00");
  assert.deepEqual(upd.pickSchedule(late, "night"), { timing: "night", timezone: "Asia/Dubai" });
  assert.deepEqual(upd.pickSchedule({ timing: "evening" }, "custom"), { timing: "custom", start_minute: 1200, end_minute: 1380 });
  assert.deepEqual(upd.pickSchedule({ timing: "immediately" }, "custom"), { timing: "custom", start_minute: 120, end_minute: 300 });
  assert.deepEqual(upd.pickSchedule(late, "immediately"), { timing: "immediately" });
  // Under it: what it needs while Auto-update is off, else its zone, or the workspace's once the hub has said it.
  assert.equal(upd.scheduleLine({ timing: "night" }, false, "America/New_York"), "In America/New York");
  assert.equal(upd.scheduleLine(late, false, "UTC"), "In Asia/Dubai");
  assert.equal(upd.scheduleLine({ timing: "night" }, false, undefined), undefined);
  assert.equal(upd.scheduleLine({ timing: "immediately" }, false, "UTC"), undefined);
  for (const s of [late, { timing: "immediately" }]) assert.equal(upd.scheduleLine(s, true, "UTC"), "Needs Auto-update");
});

test("Notifications' row: how a release found reaches the member", () => {
  const said = (o) => upd.updatesSaid(model.prefsOf({ notification_prefs: o }));
  assert.equal(said({}), "In-app");
  assert.equal(said({ categories: { updates: true } }), "In-app · Push");
  assert.equal(said({ updates_in_app: false, categories: { updates: true } }), "Push");
  assert.equal(said({ updates_in_app: false }), "Off");
  assert.equal(said({ enabled: false, categories: { updates: true } }), "In-app", "the master switch stops the push alone");
  assert.equal(said({ categories: { updates: true }, push: { enabled: false } }), "In-app", "so does Push's own");
  assert.equal(said({ push: { categories: { updates: true } } }), "In-app · Push", "on for a push alone");
  assert.equal(said({ categories: { updates: true }, push: { categories: { updates: false } } }), "In-app");
});

test("the release offered: when it Installs only where auto-update starts it later, its Download in plain words", () => {
  const night = { timing: "night" };
  const quiet = { ...offer, interrupts_threads: false };
  const loud = { ...offer, interrupts_threads: true };
  assert.equal(upd.startsLater("all", night, loud, null), true);
  assert.equal(upd.startsLater("non_interrupting", night, quiet, null), true);
  assert.equal(upd.startsLater("non_interrupting", night, loud, null), false);
  assert.equal(upd.startsLater("off", night, quiet, null), false);
  assert.equal(upd.startsLater("all", { timing: "immediately" }, quiet, null), false);
  // Called off once, it is the member's to start again.
  assert.equal(upd.startsLater("all", night, quiet, { ...rollout("cancelled"), target_version: offer.version, include_hub: true }), false);
  const d = (o) => upd.downloadWords({ version: "1", ready: 0, total: 1, ...o });
  assert.deepEqual(d({ state: "ready" }), { value: "Ready to install" });
  assert.deepEqual(d({ state: "downloading", bytes_done: 42, bytes_total: 100 }), { value: "Downloading · 42%" });
  assert.deepEqual(d({ state: "downloading", bytes_done: 100, bytes_total: 100 }), { value: "Downloading · 99%" });
  assert.deepEqual(d({ state: "downloading" }), { value: "Downloading" });
  assert.deepEqual(d({ state: "failed", code: "fetch_failed" }), { value: "Failed", line: "Download failed", fault: true });
  assert.deepEqual(d({ state: "failed", code: "no_space" }), { value: "Failed", line: "Not enough free disk space", fault: true });
  assert.deepEqual(d({ state: "not_needed" }), { value: "Nothing to download" });
  assert.equal(d({ state: "unknown" }), null);
});

test("how a download stands is read often only while it moves, slowly after one failed, never once settled", () => {
  assert.equal(upd.downloadPoll("downloading", 0), 3_000);
  assert.equal(upd.downloadPoll("failed", 0), 30_000);
  assert.equal(upd.downloadPoll("unknown", 0), 30_000);
  for (const settled of ["ready", "not_needed"]) assert.equal(upd.downloadPoll(settled, 0), 0);
  // Asked for and not begun: a few reads close together, then slowly, never every 3 s for good.
  assert.equal(upd.downloadPoll(undefined, 0), 3_000);
  assert.equal(upd.downloadPoll(undefined, 5), 30_000);
});

test("Advanced is drawn, and its commands sent, only where the hub offers update_controls_v2; no word of it says warm", () => {
  assert.match(S, /const controls = \(\) => hasFeature\("update_controls_v2"\);/);
  assert.match(S, /<Show when=\{controls\(\)\}>\s*<section class="us-sec upa upx"/);
  assert.match(S, /<Show when=\{controls\(\)\}>\s*<LRow name="Notifications"/);
  assert.match(S, /name=\{DOWNLOADS\} line=\{managed\(\) \? "In the background; install on quit" : "In the background, without installing"\}/);
  // Last on the page: after the machines, before what is asked.
  assert.ok(S.indexOf('<LSection name="Machines"') < S.indexOf('data-sec-name="Advanced"') && S.indexOf('data-sec-name="Advanced"') < S.indexOf("<Confirm"));
  // The row leads to the section itself.
  assert.match(S, /props\.go\("notifications", \[\]\), reveal\(PILL_UPDATES, "\.us-page"\)/);
  assert.match(S, /patchAuto\(\{ auto_download: on \}/);
  assert.match(S, /patchAuto\(\{ schedule: to \}/);
  for (const said of [S, asEnglish(readFileSync(resolve(SRC, "settings/Notifications.tsx"), "utf8"), {}, AS_MARKUP)]) assert.doesNotMatch(said, /\bwarm(ed|ing)?\b/i);
});

test("What's new holds the release on offer: one release by its plain version, the row's value, and how its update stands", () => {
  // The same release however it is written: a `v`, a build's commit aside; never two empty ones.
  assert.equal(upd.sameRelease("0.3.0", "v0.3.0"), true);
  assert.equal(upd.sameRelease("0.3.0+g9f8e7d6", "0.3.0"), true);
  assert.equal(upd.sameRelease("0.3.0", "0.3.1"), false);
  for (const [a, b] of [[null, null], [undefined, ""], ["", ""], ["0.3.0", null], [undefined, "0.3.0"]]) assert.equal(upd.sameRelease(a, b), false, `${a} ${b}`);
  const of = { ...offer, notes: "## Calmer threads" };
  // The row "What's new": the version on offer under the one that runs, when What's new holds its notes.
  assert.equal(upd.whatsNewRowValue(of, true, "0.1.1-redpill.9", false), "0.1.1-redpill.10");
  assert.equal(upd.whatsNewRowValue({ ...of, version: "v0.1.1-redpill.10" }, true, "0.1.1-redpill.9", true), "0.1.1-redpill.10", "over New, as released");
  assert.equal(upd.whatsNewRowValue(of, false, "0.1.1-redpill.9", false), "", "no notes: nothing of it");
  assert.equal(upd.whatsNewRowValue(of, false, "0.1.1-redpill.9", true), "New");
  assert.equal(upd.whatsNewRowValue({ ...of, version: "0.1.1-redpill.9", updates_hub: false }, true, "0.1.1-redpill.9", true), "New", "a catch-up of what runs");
  assert.equal(upd.whatsNewRowValue(null, true, "0.1.1-redpill.9", false), "");
  assert.equal(upd.whatsNewRowValue(undefined, true, "0.1.1-redpill.9", true), "New");
  // Its update's word: under way (rolling, paused, stopped) for that release, else Available.
  assert.equal(upd.incomingStatus(rollout("rolling"), "0.1.1-redpill.10"), "Updating");
  assert.equal(upd.incomingStatus(rollout("paused"), "v0.1.1-redpill.10"), "Paused");
  assert.equal(upd.incomingStatus(rollout("halted"), "0.1.1-redpill.10"), "Stopped");
  assert.equal(upd.incomingStatus(rollout("rolling", { include_hub: false }), "0.1.1-redpill.10"), "Updating", "the machines alone");
  for (const s of ["done", "cancelled"]) assert.equal(upd.incomingStatus(rollout(s), "0.1.1-redpill.10"), "Available", s);
  assert.equal(upd.incomingStatus(rollout("rolling"), "0.1.1-redpill.11"), "Available", "another release's update");
  assert.equal(upd.incomingStatus(null, "0.1.1-redpill.10"), "Available");
  assert.equal(upd.incomingStatus(undefined, null), "Available");
  for (const s of ["rolling", "paused", "halted", "done"]) assert.doesNotMatch(upd.incomingStatus(rollout(s), "0.1.1-redpill.10"), /·/);
  // What's new leads with it only when it has notes and is not what is installed.
  assert.equal(upd.incomingRelease(of, true, "0.1.1-redpill.9"), of);
  assert.equal(upd.incomingRelease(of, true, null), of, "nothing known installed");
  assert.equal(upd.incomingRelease(of, false, "0.1.1-redpill.9"), null, "no notes");
  assert.equal(upd.incomingRelease(of, true, "v0.1.1-redpill.10"), null, "installed already: a catch-up of the machines");
  assert.equal(upd.incomingRelease(null, true, "0.1.1-redpill.9"), null);
  assert.equal(upd.incomingRelease(undefined, true, undefined), null);
  // Its update ended with it installed: it stays until the feed's own page shows that release, never the one before it.
  assert.equal(upd.installedLead(of, "0.1.1-redpill.10", null), of, "the feed's read is out");
  assert.equal(upd.installedLead(of, "v0.1.1-redpill.10", undefined), of);
  assert.equal(upd.installedLead(of, "0.1.1-redpill.10", "0.1.1-redpill.9"), of, "a feed that still names the one before");
  assert.equal(upd.installedLead(of, "0.1.1-redpill.10", "v0.1.1-redpill.10"), null, "the feed's page takes over");
  assert.equal(upd.installedLead(of, "0.1.1-redpill.9", null), null, "withdrawn: never installed");
  assert.equal(upd.installedLead(of, null, null), null);
  for (const none of [null, undefined]) assert.equal(upd.installedLead(none, "0.1.1-redpill.10", null), null);
  // Its update said "done" and the feed not read since: not known yet whether the hub runs it (P2-2).
  const [was, now] = ["0.1.1-redpill.9", "0.1.1-redpill.10"];
  assert.equal(upd.endedUnread(rollout("done"), of, was, false), true);
  assert.equal(upd.endedUnread(rollout("done"), of, null, false), true);
  assert.equal(upd.endedUnread(rollout("done"), of, was, true), false, "the feed answered: the hub was skipped");
  assert.equal(upd.endedUnread(rollout("done"), of, now, false), false, "installed already");
  assert.equal(upd.endedUnread(rollout("done", { include_hub: false }), of, was, false), false, "the machines alone");
  assert.equal(upd.endedUnread(rollout("done", { target_version: was }), of, was, false), false, "a newer release found since");
  for (const s of ["rolling", "paused", "halted", "cancelled"]) assert.equal(upd.endedUnread(rollout(s), of, was, false), false, s);
  assert.equal(upd.endedUnread(null, of, was, false), false);
  assert.equal(upd.endedUnread(rollout("done"), null, was, false), false);
});

test("What's new holds the release on offer: Earlier updates under it start with the release that runs, never the one on offer", () => {
  const rel = (version, title = "") => ({ version, released_at: "2026-12-01", title, summary: "", highlights: [], sections: [] });
  const feed = { schema: 1, channel: "stable", current_version: "0.2.4", releases: [rel("0.3.0", "Ahead"), rel("v0.2.4", "Runs"), rel("0.2.3"), rel("0.2.2")] };
  const versions = (list) => list.map((r) => r.version);
  assert.deepEqual(versions(upd.earlierForIncoming(feed, "0.2.4", "0.3.0")), ["v0.2.4", "0.2.3", "0.2.2"]);
  // A feed that lists the release on offer below what it names: still never listed under itself.
  assert.deepEqual(versions(upd.earlierForIncoming(feed, null, "v0.3.0")), ["v0.2.4", "0.2.3", "0.2.2"]);
  assert.deepEqual(versions(upd.earlierForIncoming(feed, "0.2.3", "0.3.0")), ["0.2.3", "0.2.2"]);
  assert.deepEqual(upd.earlierForIncoming(null, "0.2.4", "0.3.0"), []);
  assert.deepEqual(upd.earlierForIncoming(undefined, null, "0.3.0"), []);
  const many = { ...feed, releases: Array.from({ length: 14 }, (_, i) => rel(`0.2.${20 - i}`)) };
  assert.equal(upd.earlierForIncoming(many, null, "0.3.0").length, logic.EARLIER_MOST);
});

test("What's new holds the release on offer: the source retires the notes' own page and rows, and never marks an uninstalled release read", () => {
  const code = S.replace(/\/\/.*$/gm, "").replace(/\/\*[\s\S]*?\*\//g, "");
  // Updates: no row "Release notes" anywhere; What's new's row carries the version on offer, keyed so Back returns to it.
  assert.equal(code.match(/name="Release notes"/g), null, "a Release notes row");
  assert.doesNotMatch(S, /showRolloutNotes|releaseStatus\b/);
  const version = S.slice(S.indexOf('<LSection name="Version"'), S.indexOf("</LSection>", S.indexOf('<LSection name="Version"')));
  assert.match(version, /<LRow\s+name="What's new"\s+value=\{whatsNew\(\) && whatsNew\(\) !== "New" \? <span class="num" data-incoming>\{whatsNew\(\)\}<\/span> : whatsNew\(\)\}\s+detailKey="whats-new"\s+onOpen=\{\(\) => props\.go\("updates", \["whats-new"\]\)\}\s+\/>/);
  assert.match(S, /const whatsNew = \(\) => whatsNewRowValue\(available\(\), notes\(\)\.length > 0, running\(\), isNew\(\)\);/);
  assert.match(S, /const rollingIt = \(\) => live\(rollout\(\)\) && sameRelease\(rollout\(\)!\.target_version, available\(\)\?\.version\);/);
  // What's new: the release on offer from the row first, else fleet.status's catch-up, never on an earlier release's
  // page; what an earlier read found goes with the workspace or the update it was read for (P2-1).
  const hook = S.slice(S.indexOf("function useOffer("), S.indexOf("function WhatsNewPage("));
  // A catch-up the row itself holds is read against fleet.status too, and only against the offer it was read for.
  assert.match(hook, /const asks = \(\) => on\(\) && !hubUpdating\(\) && \(!rowAvailable\(\) \|\| rowAvailable\(\)!\.updates_hub === false\);/);
  assert.match(hook, /if \(ws !== readFor \|\| roll !== readRoll\) setSt\(undefined\);/);
  assert.match(hook, /mine === reads && setSt\(\{ key: held, offer: s\.available \?\? null \}\)/);
  assert.match(hook, /const said = s && s\.key === offerKey\(a\) \? s : undefined;/);
  assert.match(hook, /return said\?\.offer\?\.updates_hub === false \? said\.offer : null;/);
  const page = S.slice(S.indexOf("function WhatsNewPage("));
  assert.match(page, /const \{ offer, rollout \} = useOffer\(\(\) => !props\.version\);/);
  assert.match(page, /const incoming = \(\) => \(props\.version \? null : incomingRelease\(offer\(\), offeredNotes\(offer\(\)\?\.notes\)\.length > 0, installed\(\) \|\| view\(\)\?\.version \|\| null\)\);/);
  // Drawn at once from the offer, never behind the feed's Loading: the incoming view is the outer Show.
  assert.ok(page.indexOf("when={lead()}") < page.indexOf('<LEmpty text="Loading" />'), "the release on offer waits on the feed");
  assert.match(page, /const lead = createMemo<UpdateAvailable \| null>\(\(was\) => incoming\(\) \?\? \(props\.version \? null : installedLead\(was, installed\(\), view\(\)\?\.version\)\)\);/);
  assert.match(page, /const leadStatus = \(\) => \(incoming\(\) \? incomingSaid\(\) : "Running"\);/);
  assert.match(page, /return unread\(\) \? \(was \?\? ""\) : incomingStatus\(rollout\(\), rel\.version\);/);
  assert.match(page, /<LRow name="Status" value=\{<span data-release-status>\{leadStatus\(\)\}<\/span>\} \/>/);
  // What is installed: the newer of the row's word and the hub's own feed's, never the app's copy of the notes.
  assert.match(page, /return newerVersion\(runs\(\), r && r\.runs === runs\(\) \? r\.hub : null\);/);
  assert.match(page, /hub: normalizeVersion\(own\?\.current_version\), feed: f/);
  assert.match(page, /value=\{!unread\(\) && sameRelease\(r\.version, installed\(\)\) \? "Running" : r\.title \? dayLabel\(r\.released_at\) : undefined\}/);
  // Its Release first, then its notes, then Earlier updates.
  const lead = page.slice(page.indexOf("{(rel) => ("));
  assert.ok(lead.indexOf('<LSection name="Release">') < lead.indexOf('<div class="upr">') && lead.indexOf('<div class="upr">') < lead.indexOf('<LSection name="Earlier updates">'));
  // Never marked read while a release not installed leads the page.
  assert.match(page, /createEffect\(\s*\(\) => \(\{ version: incoming\(\) \? null : \(lead\(\)\?\.version \?\? view\(\)\?\.version \?\? null\), now: installed\(\) \}\),/);
  // The release that runs, when it is the one on offer (a catch-up of the machines): its Status too.
  assert.match(page, /if \(props\.version \|\| !sameRelease\(o\?\.version, version\)\) return "";/);
  assert.match(page, /return o!\.updates_hub === false \|\| said !== "Available" \? said : "";/);
  // The page of what runs by its version's address (where the sheet's "See all changes" may lead) keeps them too.
  assert.match(page, /const ofInstalled = \(\) => !props\.version \|\| sameRelease\(props\.version, installed\(\)\);/);
  assert.match(page, /<Show when=\{ofInstalled\(\) && v\(\)\.earlierReleases\.length\}>/);
  // The feed is read again once the hub runs another release, and as the update moves: "done" comes before the row's
  // version does.
  assert.match(page, /const feedKey = \(\) => `\$\{channel\(\)\}:\$\{runs\(\) \?\? ""\}:\$\{rollout\(\)\?\.target_version \?\? ""\}:\$\{rollout\(\)\?\.state \?\? ""\}`;\s*createEffect\(feedKey, \(key\) => \{/);
  // And one read for the release that ran before is no answer for the one that runs now.
  assert.match(page, /return r && \(props\.version \|\| \(r\.channel === channel\(\) && \(r\.runs === runs\(\) \|\| sameRelease\(r\.hub, runs\(\)\)\)\)\) \? r\.feed : undefined;/);
  // Its words: no "Updated to" (said once, as a section's name), no mid-dot, no dead end once installed.
  assert.doesNotMatch(page, /Updated to|·|is now installed/);
  assert.match(S, /<span class="pfn-gt"><bdi>\{s\.title\}<\/bdi><\/span>/);
});

test("the desktop app's own update: what its section shows, and the hub's offer where the app updates the hub", () => {
  const said = (over = {}) => ({ current_version: "0.2.4", channel: "stable", channel_pinned: false, install_mode: "self_update", phase: "idle", version: null, published_at: null, notes: null, bytes_done: null, bytes_total: null, checked_at: 1, error_code: null, ...over });
  const found = { version: "0.3.0", manifest_seq: 1, published_at: 7, checked_at: 1 };
  // What the shell has in hand is the section, whatever the hub offers.
  for (const phase of ["available", "downloading", "verifying", "ready", "restarting", "error"]) {
    const d = said({ phase, version: "0.3.0" });
    assert.equal(upd.ownUpdate(d, null, "0.2.4"), d, phase);
  }
  // A release the hub found first is offered at once; one it says is the machines' alone, or that runs already, is not.
  assert.deepEqual(upd.ownUpdate(said(), found, "0.2.4"), said({ phase: "available", version: "0.3.0", published_at: 7 }));
  assert.equal(upd.ownUpdate(said({ version: "0.3.0", error_code: "no_desktop_build" }), found, "0.2.4").error_code, "no_desktop_build");
  assert.equal(upd.ownUpdate(said({ version: "0.2.9", error_code: "no_desktop_build" }), found, "0.2.4").error_code, null, "said of another release");
  assert.equal(upd.ownUpdate(said(), { ...found, updates_hub: false }, "0.2.4"), null);
  assert.equal(upd.ownUpdate(said(), found, "v0.3.0"), null);
  assert.equal(upd.ownUpdate(said(), null, "0.2.4"), null);
  assert.equal(upd.ownUpdate(null, found, "0.2.4"), null, "no shell: the web, a phone, an older app");
  // A look that failed with nothing known is the line under Running, never a section of its own.
  const failed = said({ phase: "error", error_code: "offline" });
  assert.equal(upd.ownUpdate(failed, null, "0.2.4"), null);
  assert.equal(upd.ownLookFailed(failed), true);
  assert.equal(upd.ownLookFailed(said({ phase: "available", version: "0.3.0", error_code: "offline" })), true, "beside what is known");
  assert.equal(upd.ownLookFailed(said({ phase: "error", version: "0.3.0", error_code: "no_space" })), false, "a download's, said by its section");
  for (const calm of ["no_desktop_build", "downgrade", null]) assert.equal(upd.ownLookFailed(said({ error_code: calm })), false, String(calm));
  assert.equal(upd.ownLookFailed(null), false);
  // The hub's offer: as it is, but on a hub the desktop app updates, where only the machines behind it are a rollout's.
  assert.equal(upd.fleetOfferOf(found, false, 0), found, "any other hub: as ever");
  assert.equal(upd.fleetOfferOf(null, true, 3), null);
  assert.equal(upd.fleetOfferOf(found, true, 0), null, "nothing a rollout could do");
  assert.equal(upd.fleetOfferOf({ ...found, updates_nodes: false }, true, 3), null);
  assert.deepEqual(upd.fleetOfferOf(found, true, 2), { ...found, updates_hub: false });
  assert.equal(upd.offerName(upd.fleetOfferOf(found, true, 2)), "0.3.0 for machines");
  const catchUp = { ...found, updates_hub: false };
  assert.equal(upd.fleetOfferOf(catchUp, true, 0), catchUp, "the hub's own word on a catch-up stands");
  const node = (over) => ({ node: "n", name: "n", version: "0.2.4", state: "current", connected: true, ...over });
  assert.equal(upd.machinesBehind([node(), node({ version: "0.3.0" }), node({ version: "0.4.0" }), node({ connected: false }), node({ state: "skipped" }), node({ display_version: "0.3.0" })], "v0.3.0"), 1);
  assert.equal(upd.machinesBehind(undefined, "0.3.0"), 0);
});

test("the desktop app's own update: taken from the shell alone, never by a rollout; and the machines without the hub", () => {
  const code = S.replace(/\/\/.*$/gm, "").replace(/\/\*[\s\S]*?\*\//g, "");
  // The app is its hub's only where it runs that hub itself: connected to another device it updates only itself.
  assert.match(S, /const ownHub = \(\) => !!shell && desktopMode\(\) === "local" && managed\(\);/);
  assert.match(S, /setHubManaged\(s\.desktop_managed === true\);/);
  // On another device's hub it names no channel: that hub's track is never made the app's.
  assert.match(S, /askUpdater\(\(u\) => u\.checkNow\(ownHub\(\) \? \{ channel: track\(\) \} : undefined\)\)/);
  // Check for updates asks both, side by side: the app's look begins before the hub's is waited for.
  const check = S.slice(S.indexOf("const check = async () => {"), S.indexOf("// The hub's last look for a release failed"));
  assert.ok(check.indexOf("const mine = lookOwn();") > 0 && check.indexOf("const mine = lookOwn();") < check.indexOf("const c = await checkNow();"));
  // On a hub the desktop app updates, a rollout always leaves the hub out.
  assert.match(S, /run\("fleet\.update_start", \{ version: v\.version, include_hub: false \}, "Not started"\)/);
  assert.match(S, /managed\(\) \? updateMachines\(a\(\)\) : update\(a\(\)\)/);
  const section = code.slice(code.indexOf("function DesktopUpdate("), code.indexOf("function StepMark("));
  assert.doesNotMatch(section, /fleet\.|run\(|send\(/, "its section sends the hub nothing");
  assert.doesNotMatch(section, /·/);
  for (const words of ['"Restart to update"', '"Retry"', '"Update"', '"Cancel"', '"Update desktop app"', 'name="Size"', '"Ready to install"', '<Interrupts n={props.interrupts} />', 'value="Installs automatically"', 'name="Reason"', 'name="Download manually"', 'name="Install"']) assert.ok(section.includes(words), words);
  assert.match(code.slice(code.indexOf("function Interrupts("), code.indexOf("function RemoteDesktopUpdate(")), /<Show when=\{props\.n\}>[\s\S]*name="Interrupts"/);
  // A restart that stops threads is asked first, with what stops, and so is one before it is known whether any run; none
  // running, it goes at once.
  assert.match(S, /const threads = useRowsLoaded\("thread", \(\) => \(\{ kind: "thread", where: \{ state: "running" \} \}\)\);/);
  assert.match(S, /const askRestart = \(\) => \(ownHub\(\) && \(!threads\.loaded\(\) \|\| runningThreads\(\)\.length > 0\) \? \(setWhy\(""\), setAsking\("restart"\)\) : void restartOwn\(\)\);/);
  assert.match(S, /open=\{asking\(\) === "restart"\}[\s\S]{0,260}ok="Restart"\s+stops=\{stopsNow\(\)\}/, "nothing said of threads not read yet");
  // The toast: staged, said once, and never over Updates (the one card's rules).
  const banner = source("shell/Update.tsx");
  assert.match(banner, /`\$\{plainVersion\(version\)\} ready`/);
  assert.match(banner, /\{ label: "Restart", primary: true, keepOpen: true, disabled: x\.at === "here" && untrack\(held\), run: \(\) => restart\(x\.at\) \}/);
  // The app's file is moved into Applications or updated, never both: Update, Retry and Restart wait, here and there.
  assert.match(S, /const adding = \(\) => appImageMoving\(appImage\(\)\);/);
  // The section's own waits for a Cancel on its way as well.
  assert.equal((S.match(/busy=\{ownBusy\(\) \|\| adding\(\)(?: \|\| callingOff\(\))?\}/g) ?? []).length, 2);
  assert.match(banner, /const held = \(\) => appImageMoving\(appImage\(\)\);\s*const restart = \(at: DesktopStanding\["at"\]\) => \{\s*if \(at === "here" && untrack\(held\)\) return;/);
});
