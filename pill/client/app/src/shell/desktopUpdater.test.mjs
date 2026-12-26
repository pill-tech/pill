// The desktop app's updater as the page sees it (`src/shell/desktopUpdater.ts`): who has one, what a shell said read
// whole or not at all, and the words, each code of the shell's (`pill/desktop/src/update.rs`) among them.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "../../test/ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const U = await load("shell/desktopUpdater");
const rust = readFileSync(resolve(here, "../../../../desktop/src/update.rs"), "utf8");
const script = readFileSync(resolve(here, "../../../../desktop/src/script.rs"), "utf8");

const METHODS = ["getState", "checkNow", "download", "cancel", "restartToUpdate", "setChannel", "onState"];
const api = (over = {}) => ({ version: 1, ...Object.fromEntries(METHODS.map((m) => [m, () => {}])), ...over });
const state = (over = {}) => ({
  current_version: "1.0.1", channel: "stable", channel_pinned: false, install_mode: "self_update", phase: "available", version: "1.0.2", published_at: 1_797_000_000, notes: null,
  bytes_done: null, bytes_total: 490_000_000, checked_at: 1_797_000_100, error_code: null, ...over,
});

test("the updater is the shell's alone: none on the web, in an older shell, or stood in outside a test", () => {
  assert.equal(U.updaterApi({}), null);
  assert.equal(U.updaterApi(null), null);
  assert.equal(U.updaterApi({ __PILL_DESKTOP__: {} }), null, "a shell from before it");
  const own = api();
  assert.equal(U.updaterApi({ __PILL_DESKTOP__: { updater: own } }), own);
  for (const m of METHODS) assert.equal(U.updaterApi({ __PILL_DESKTOP__: { updater: api({ [m]: undefined }) } }), null, `without ${m}`);
  const stand = api();
  assert.equal(U.updaterApi({ __PILL_TEST_UPDATER__: stand }), null, "a shipped page never reads the stand-in");
  assert.equal(U.updaterApi({ __PILL_TEST__: "true", __PILL_TEST_UPDATER__: stand }), null);
  assert.equal(U.updaterApi({ __PILL_TEST__: true, __PILL_TEST_UPDATER__: stand }), stand);
  assert.equal(U.updaterApi({ __PILL_TEST__: true, __PILL_DESKTOP__: { updater: own }, __PILL_TEST_UPDATER__: stand }), own, "the shell's own comes first");
  const throws = Object.defineProperty({}, "__PILL_DESKTOP__", { get: () => { throw new Error("no"); } });
  assert.equal(U.updaterApi(throws), null);
  // Its methods are the ones the shell's script offers.
  const bridge = script.slice(script.indexOf("var updater = Object.freeze({"), script.indexOf("var api = Object.freeze({"));
  assert.deepEqual([...bridge.matchAll(/^ {4}(\w+): function/gm)].map((m) => m[1]), METHODS);
});

test("what a shell says is read whole, or not at all", () => {
  assert.deepEqual(U.readUpdater(state()), state());
  for (const bad of [null, undefined, "ready", 7, {}, state({ phase: "repainting" }), state({ install_mode: "magic" })]) assert.equal(U.readUpdater(bad), null);
  // Counts that are none, and words that are none.
  const odd = U.readUpdater(state({ bytes_done: -1, bytes_total: "490", checked_at: Number.NaN, version: "", channel_pinned: "yes" }));
  assert.deepEqual([odd.bytes_done, odd.bytes_total, odd.checked_at, odd.version, odd.channel_pinned], [null, null, null, null, false]);
  // The phases and modes are the shell's own.
  const named = (of) => [...rust.slice(rust.indexOf(`pub enum ${of} {`)).split("\n}")[0].matchAll(/^ {4}([A-Z]\w+),/gm)].map((m) => m[1].replace(/(?<!^)([A-Z])/g, "_$1").toLowerCase());
  for (const phase of named("Phase")) assert.ok(U.readUpdater(state({ phase })), phase);
  assert.equal(named("Phase").length, 8);
  for (const install_mode of named("InstallMode")) assert.ok(U.readUpdater(state({ install_mode })), install_mode);
  assert.equal(named("InstallMode").length, 3);
});

test("every code of the shell's has words, and none of them is the code, a sentence or a system's own", () => {
  const codes = [...rust.matchAll(/Fault::\w+ => "([a-z_]+)"/g)].map((m) => m[1]);
  assert.equal(codes.length, 12);
  assert.deepEqual([...codes].sort(), Object.keys(U.FAULT_WORDS).sort());
  for (const code of codes) {
    const said = U.faultWords(code);
    assert.match(said, /^[A-Z][A-Za-z' ]+$/, code);
    assert.doesNotMatch(said, /_|·|error|os /i, code);
  }
  for (const odd of ["cosmic_ray", "toString", null, 7]) assert.equal(U.faultWords(odd), "Update failed");
});

test("the bar: a download's whole percent, never 100 before it is checked; a restart sweeps", () => {
  const at = (bytes_done, over = {}) => U.updaterBar(state({ phase: "downloading", bytes_done, ...over }));
  assert.deepEqual(at(0), { label: "Downloading", pct: 0 });
  assert.deepEqual(at(206_000_000), { label: "Downloading", pct: 42 });
  assert.deepEqual(at(490_000_000), { label: "Downloading", pct: 99 });
  assert.deepEqual(at(5, { bytes_total: null }), { label: "Downloading", pct: null });
  assert.deepEqual(U.updaterBar(state({ phase: "verifying" })), { label: "Verifying", pct: 100 });
  assert.deepEqual(U.updaterBar(state({ phase: "restarting" })), { label: "Installing", pct: null });
  assert.equal(U.bytesWords({ bytes_done: 206_000_000, bytes_total: 490_000_000 }), "206 MB / 490 MB");
  assert.equal(U.bytesWords({ bytes_done: 0, bytes_total: 490_000_000 }), "0 MB / 490 MB");
  assert.equal(U.bytesWords({ bytes_done: 12_000_000, bytes_total: null }), "12 MB");
  assert.equal(U.bytesWords({ bytes_done: null, bytes_total: 490_000_000 }), "");
});

test("what is shown, and what it is called: the name stands still while the update moves", () => {
  for (const phase of ["available", "downloading", "verifying", "ready", "restarting", "error"]) assert.equal(U.actionable(state({ phase })), true, phase);
  for (const phase of ["idle", "checking"]) assert.equal(U.actionable(state({ phase })), false, phase);
  assert.equal(U.actionable(null), false);
  assert.deepEqual(["available", "downloading", "ready", "restarting", "error"].map((phase) => U.underWay(state({ phase }))), [false, true, false, true, false]);
  assert.equal(U.updaterTitle(state({ version: "v1.0.2" })), "1.0.2 available");
  for (const phase of ["downloading", "verifying", "restarting", "error"]) assert.equal(U.updaterTitle(state({ phase })), "Update to 1.0.2", phase);
  assert.equal(U.updaterTitle(state({ phase: "ready" })), "1.0.2 ready");
  assert.equal(U.updaterTitle(state({ phase: "error", version: null })), "Desktop app");
  // What is done with a build had by hand; Windows' is an installer, which says it all.
  assert.deepEqual(["macos", "linux", "windows"].map((on) => U.installWords("read_only", on)), ["Drag to Applications", "Move Pill to your home folder", ""]);
  assert.deepEqual(["macos", "linux", "windows"].map((on) => U.installWords("package_manager", on)), ["Drag to Applications", "Package manager", ""]);
  for (const on of ["macos", "linux", "windows"]) assert.equal(U.installWords("self_update", on), "", on);
  // A restart refused: the shell's own code for a version still on probation, else the plain words.
  assert.equal(U.restartRefused(rust.match(/const UNPROVEN: &str = "([a-z]+)";/)[1]), "Last update still finishing");
  for (const code of ["read_only", "", null]) assert.equal(U.restartRefused(code), "Update not installed");
  assert.match(U.DOWNLOAD_PAGE.href, /^https:\/\/pill\.dev\//);
});
