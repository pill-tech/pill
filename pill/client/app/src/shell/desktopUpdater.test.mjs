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
const S = await load("shell/desktopStanding");
const C = await load("shell/desktopCountdownClock");
const rust = readFileSync(resolve(here, "../../../../desktop/src/update.rs"), "utf8");
const script = readFileSync(resolve(here, "../../../../desktop/src/script.rs"), "utf8");

const METHODS = ["getState", "checkNow", "download", "cancel", "restartToUpdate", "setChannel", "onState"];
const api = (over = {}) => ({ version: 1, ...Object.fromEntries(METHODS.map((m) => [m, () => {}])), ...over });
const state = (over = {}) => ({
  current_version: "1.0.1", channel: "stable", channel_pinned: false, install_mode: "self_update", phase: "available", version: "1.0.2", published_at: 1_797_000_000, notes: null,
  bytes_done: null, bytes_total: 490_000_000, checked_at: 1_797_000_100, error_code: null, restart_at: null, ...over,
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
  const from = script.indexOf("var updater = Object.freeze({");
  const bridge = script.slice(from, script.indexOf("\n  });", from));
  assert.deepEqual([...bridge.matchAll(/^ {4}(\w+): function/gm)].map((m) => m[1]).filter((m) => m !== "cancelRestart"), METHODS);
  // A shell from before it could count down is still one: nothing there is ever to be called off.
  assert.match(bridge, /cancelRestart: function/);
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

/** What the hub says of it, as `DesktopUpdateState` is sent (`crates/proto/src/fleet.rs`). */
const said = (over = {}) => ({ phase: "ready", running_version: "1.0.2", available_version: "1.0.3", release_notes: "## Calmer", total_bytes: 490_000_000, install_mode: "self_update", can_restart: true, unproven: false, held: false, updated_at_ms: 1, ...over });
const shell = (over = {}) => state({ current_version: "1.0.2", version: "1.0.3", phase: "ready", ...over });

test("what the hub says of the desktop app's update is read whole, and what says nothing is none", () => {
  const s = S.readStanding(said());
  assert.deepEqual([s.at, s.canRestart, s.unproven, s.held], ["hub", true, false, false]);
  assert.deepEqual([s.state.current_version, s.state.version, s.state.phase, s.state.notes, s.state.bytes_total], ["1.0.2", "1.0.3", "ready", "## Calmer", 490_000_000]);
  for (const v of [null, undefined, "ready", {}, said({ phase: "idle" }), said({ phase: "checking" }), said({ phase: "unknown" }), said({ phase: "from_a_newer_hub" })]) assert.equal(S.readStanding(v), null, JSON.stringify(v));
  assert.equal(S.readStanding(said({ phase: "downloading", can_restart: true })).canRestart, false, "only a ready one is restarted into");
  assert.equal(S.readStanding(said({ can_restart: "yes" })).canRestart, false);
  // Each phase and mode the hub may say is one the app reads.
  const proto = readFileSync(resolve(here, "../../../../crates/proto/src/fleet.rs"), "utf8");
  const words = (name) => [...proto.slice(proto.indexOf(`pub enum ${name} {`)).split("\n}")[0].matchAll(/^ {4}([A-Z]\w+),/gm)].map((m) => m[1].replace(/(?!^)([A-Z])/g, "_$1").toLowerCase()).filter((w) => w !== "unknown");
  assert.deepEqual(words("DesktopUpdatePhase"), ["idle", "checking", "available", "downloading", "verifying", "ready", "restarting", "error"]);
  for (const phase of words("DesktopUpdatePhase").slice(2)) assert.equal(S.readStanding(said({ phase })).state.phase, phase);
  assert.deepEqual(words("DesktopUpdateFault").sort(), Object.keys(U.FAULT_WORDS).sort());
});

test("in the app itself its shell's word comes first; any other screen of the hub goes by the hub's", () => {
  const hub = S.readStanding(said());
  assert.equal(S.standingOf(null, false, hub), hub, "a phone, a browser");
  assert.equal(S.standingOf(shell(), false, hub), hub, "another computer's Pill: its own update is apart");
  assert.equal(S.standingOf(null, true, hub), hub, "a shell from before its updater");
  assert.equal(S.standingOf(shell(), true, null).at, "here");
  assert.equal(S.standingOf(shell({ phase: "idle", version: null }), true, hub), null, "the hub a moment behind it");
  assert.equal(S.standingOf(shell(), true, null).canRestart, true);
  assert.equal(S.standingOf(shell({ install_mode: "read_only" }), true, null).canRestart, false);
  // What the shell does not say, the hub adds: of the same update alone.
  assert.deepEqual([S.standingOf(shell(), true, S.readStanding(said({ can_restart: false, unproven: true })))].map((s) => [s.unproven, s.canRestart]), [[true, false]]);
  assert.equal(S.standingOf(shell({ version: "1.0.4" }), true, S.readStanding(said({ can_restart: false, unproven: true }))).canRestart, true);
});

test("one line says how it stands, the same everywhere", () => {
  const line = (over) => S.standingLine(S.readStanding(said(over)));
  assert.equal(line({}), "1.0.3 · Pending restart");
  assert.equal(line({ available_version: "v1.0.3-0123456789ab" }), S.standingLine(S.standingOf(shell({ version: "v1.0.3-0123456789ab" }), true, null)));
  assert.equal(line({ phase: "downloading", downloaded_bytes: 206_000_000 }), "1.0.3 · Downloading 42%");
  assert.equal(line({ phase: "downloading", total_bytes: undefined, downloaded_bytes: 1 }), "1.0.3 · Downloading");
  assert.equal(line({ phase: "verifying" }), "1.0.3 · Verifying");
  assert.equal(line({ phase: "restarting" }), "1.0.3 · Restarting");
  for (const phase of ["available", "error", "idle"]) assert.equal(line({ phase }), "", phase);
  assert.equal(S.standingLine(null), "");
  assert.deepEqual(["ready", "downloading", "restarting", "available", "error"].map((phase) => S.inHand(S.readStanding(said({ phase })))), [true, true, true, false, false]);
});

test("why a staged one waits, and why a restart was refused, in fixed words", () => {
  const waits = (over) => S.restartWaits(S.readStanding(said({ can_restart: false, ...over })));
  assert.equal(S.restartWaits(S.readStanding(said())), "");
  assert.equal(waits({ unproven: true }), "Settling after last update");
  assert.equal(waits({ held: true }), "Desktop app being moved");
  assert.equal(waits({ install_mode: "package_manager" }), "Package manager");
  assert.equal(waits({ install_mode: "read_only" }), "Pill can't be replaced where it is");
  // Every refusal the hub words has words of the app's own.
  const hub = readFileSync(resolve(here, "../../../../crates/hub/src/desktop_control.rs"), "utf8");
  const worded = hub.slice(hub.indexOf("fn refusal(code: &str)"));
  const reasons = [...worded.slice(0, worded.indexOf("\n}\n")).matchAll(/=> "([^"]+)"/g)].map((m) => m[1]);
  reasons.push(hub.match(/const NO_ANSWER: &str = "([^"]+)";/)[1]);
  assert.equal(reasons.length, 9);
  for (const reason of reasons) {
    for (const not of ["Not restarted", "Not updated", "Not cancelled"]) {
      const words = S.remoteRefusal(`${not}: ${reason}`);
      assert.notEqual(words, "Update not installed", reason);
      assert.doesNotMatch(words, /hub|Not (restarted|updated|cancelled)/);
    }
  }
  assert.equal(S.remoteRefusal("Not restarted: this hub is not run by the desktop app"), "Update not installed");
  // The app's own, for a press that never went or whose answer went with the line.
  for (const own of ["offline", "the line dropped"]) assert.equal(S.remoteRefusal(own), "No connection");
  for (const odd of ["", null, undefined, "members_only"]) assert.equal(S.remoteRefusal(odd), "Update not installed");
});

test("a restart that comes by itself is told from one that waits, wherever its word comes from", () => {
  const at = 1_800_000_030_000;
  assert.equal(S.countsDown(S.readStanding(said({ restart_at: at }))), true);
  assert.equal(S.countsDown(S.standingOf(shell({ restart_at: at }), true, null)), true);
  for (const s of [null, S.readStanding(said()), S.readStanding(said({ restart_at: null })), S.readStanding(said({ restart_at: "soon" })), S.readStanding(said({ phase: "restarting", restart_at: at }))]) assert.equal(S.countsDown(s), false);
  assert.equal(S.standingLine(S.readStanding(said({ restart_at: at }))), "1.0.3 · Pending restart", "the lists do not tick");
  // The app's own count is as long.
  assert.equal(C.COUNTDOWN_MS, Number(rust.match(/pub const AUTO_RESTART_DELAY_MS: u64 = ([\d_]+);/)[1].replaceAll("_", "")));
});

test("when it comes, by a clock that is not that computer's", () => {
  const began = 1_800_000_000_000;
  const s = S.readStanding(said({ restart_at: began + 30_000, updated_at_ms: began }));
  assert.equal(C.comesAt(s, began + 40, true), began + 30_040, "the clocks agree");
  assert.equal(C.comesAt(s, began + 12_000, false), began + 30_000, "opened while it counts");
  assert.equal(C.comesAt(s, began - 90_000, true), began - 60_000, "behind: never longer than it is");
  assert.equal(C.comesAt(s, began + 90_000, true), began + 120_000, "ahead, and seen to begin: all of it is to come");
  // Ahead by less than it is long: the moment said still looks like one to come, and is as wrong.
  for (const ahead of [1_000, 12_000, 29_000]) assert.equal(C.comesAt(s, began + ahead, true), began + ahead + 30_000, `ahead by ${ahead} ms`);
  // Opened while it counts, a clock ahead cannot be told from time gone by: it reads short, or as due, and Restart now
  // stays (`DesktopCountdown.tsx`).
  assert.equal(C.comesAt(s, began + 10_000 + 12_000, false), began + 30_000, "12 s ahead, 10 s in: 8 s, where 20 are left");
  assert.equal(C.comesAt(s, began + 90_000, false), began + 30_000, "ahead, and not: any moment");
  const own = S.standingOf(shell({ restart_at: began + 30_000 }), true, null);
  assert.equal(C.comesAt(own, began + 5_000, true), began + 30_000, "the app's own clock is this one");
});

test("the countdown's buttons go by the app's word, never by this device's clock", () => {
  const src = readFileSync(resolve(here, "DesktopCountdown.tsx"), "utf8");
  const foot = src.slice(src.indexOf("foot={"), src.indexOf('<div class="dcd-b"'));
  assert.doesNotMatch(foot, /left\(\)/, "a clock ahead would take Restart now away");
  assert.match(foot, /class="dcd-no" aria-disabled=\{going\(\) \?/, "too late to cancel once Restart now is pressed");
  assert.match(src, /if \(!s \|\| untrack\(going\) \|\| untrack\(cancelling\)\) return;\n    setCancelling/);
});

test("a Restart being decided is the same press again for that app alone, never for the other", () => {
  const src = readFileSync(resolve(here, "Update.tsx"), "utf8");
  assert.match(src, /return \(restartingApp\[at\] \?\?= restartOnce\(at\)\.finally\(\(\) => delete restartingApp\[at\]\)\);/);
});

test("a countdown was seen to begin only by a screen that heard, without a break and on this very line, that there was none", () => {
  const t0 = 1_800_000_000_000;
  const long = C.HEARD_FOR_MS;
  /** Hears so from `from` to `to`, as the screen does. */
  const hears = (q, from, to) => {
    for (let at = from; at <= to; at += C.HEARD_EVERY_MS) q.hears(at);
  };
  const heard = (upTo = long) => {
    const q = C.quietWatch();
    hears(q, t0, t0 + upTo);
    return q;
  };
  assert.equal(C.quietWatch().begins(t0, 0), false, "opened while it counts");
  assert.equal(heard().begins(t0 + long, t0 - 60_000), true);
  assert.equal(heard(4_000).begins(t0 + 4_000, t0 - 60_000), false, "too short to tell");
  // Back from another app, its line dead for 6 s before the return's own ping found it so, with the page told of none
  // of it (`quiet-move.test.ts`, @pill/sync): the next line opens, and brings one 16 s old.
  assert.equal(heard(60_000).begins(t0 + 60_000, t0 + 59_500), false, "a line just opened brings what was missed");
  const back = heard(60_000);
  back.again(t0 + 61_000);
  hears(back, t0 + 61_000, t0 + 67_000);
  assert.equal(back.begins(t0 + 67_500, t0), false, "put away and shown: the line may still be found dead");
  // Asleep with the page on screen: no event says so, and what waited in a line that lived comes before any timer runs.
  assert.equal(heard(60_000).begins(t0 + 75_000, t0), false, "slept 15 s");
  const woke = heard(60_000);
  woke.hears(t0 + 75_000);
  assert.equal(woke.begins(t0 + 75_100, t0), false, "slept, its timer first");
  hears(woke, t0 + 75_000, t0 + 75_000 + long);
  assert.equal(woke.begins(t0 + 75_000 + long, t0), true, "and heard long enough since");
  const lost = heard(60_000);
  lost.lost();
  lost.again(t0 + 60_000);
  assert.equal(lost.begins(t0 + 60_000, t0), false, "not caught up with the hub");

  // Longer than a line may be gone, or dead since the app came back, before the page hears of it.
  const client = readFileSync(resolve(here, "../../../sync/src/client.ts"), "utf8");
  for (const name of ["RESUME_QUIET_MS", "RETURN_CHECK_MS"]) {
    assert.ok(long > Number(client.match(new RegExp(`export const ${name} = ([\\d_]+);`))[1].replaceAll("_", "")), name);
  }
  // And each line that opens is told as it does, not as the page's own status has it.
  assert.match(readFileSync(resolve(here, "../sync.ts"), "utf8"), /pill\.onLineOpen\(\(\) => \{\n    lines\+\+;\n    openedAt = Date\.now\(\);/);
});
