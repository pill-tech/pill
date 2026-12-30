// CUA Slice 6B: computer use set up from Inbox and from a thread. A `computer_use` ask's part (`ComputerUsePart.tsx`)
// and the thread's recovery card share one panel (`cua/CuaAccessPanel.tsx`) over one set of pure rules
// (`cua/access.ts`): the machine's phase, its rows, its one action, and the fresh report asked for while it is drawn.
// The rules are read as they are; the panel and the part are drawn on the server through Vite by the lab
// (test/cua-lab.mjs) in every state, with the hub stood in by the fixtures (`src/demo/cuaFixtures.ts`); the screens
// that hold them are held to their wiring by their source. And the residuals routed here: the record's own words for an
// ask the machine answered, "Accept all" passing over computer use, and the phone fold's room.

import { test, after } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";
import { SRC, labServer } from "./cua-lab.mjs";

const source = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"));
/** A file's source without its comments. */
const code = (path) => source(path).replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`\\])\/\/[^\n]*/g, "$1");

const A = await load("cua/access");
const F = await load("demo/cuaFixtures");
const Q = await load("asks/quick");
const RA = await load("asks/rowAnswer");
const { summarizeSystemMessage } = await load("thread/systemMessage");

const MAC = { name: "Mac Studio", os: "macOS 26.2" };

// ── The phase: one at a time, the first that holds ──────────────────────────────────────────────────────────────────

test("the phase: every fixture state reads as itself, the first that holds", () => {
  const want = { off: "off", needs: "needs", asked: "needs", override: "needs", some_apps: "needs", needs_extra: "ready", restart: "restart", driver_error: "driver_error", checking: "checking", ready: "ready", no_driver: "no_driver", wayland: "needs" };
  for (const [state, phase] of Object.entries(want)) assert.equal(A.accessPhase(F.cuaNode(state), true), phase, state);
  assert.equal(A.accessPhase(F.cuaNode("needs_extra"), true, ["automation"]), "needs", "a permission the ask names, not granted, is needed");
  assert.equal(A.accessPhase(F.cuaNode("ready"), true, ["full_disk_access"]), "needs");
  assert.equal(A.accessPhase(F.cuaNode("ready"), false), "offline", "offline before anything else");
  assert.equal(A.accessPhase(null, true), "unknown", "no row for the machine");
  assert.equal(A.accessPhase(undefined, true), "checking", "a row still loading never flashes as not known (M5)");
  assert.equal(A.accessPhase(F.cuaNode("off"), false), "offline");
});

test("the phase is the record's ready (cua_ready_for, C-P2-1): an error said, an awaited extra, no checked report", () => {
  const n = F.cuaNode("ready");
  const cu = n.computer_use;
  const optional = { ...n, computer_use: { ...cu, permissions: { checked_at: 1, items: [...cu.permissions.items.slice(0, 2), { name: "full_disk_access", state: "restart_required" }] } } };
  assert.equal(A.accessPhase(optional, true), "ready", "an optional row waiting for a restart never holds the machine back");
  assert.equal(A.accessPhase(optional, true, ["full_disk_access"]), "restart", "unless the ask names it");
  assert.equal(A.accessPhase({ ...n, computer_use: { ...cu, running: true, last_error: "It stopped answering" } }, true), "driver_error", "an error said on a running driver: not ready, as the record has it");
  assert.equal(A.accessPhase({ ...n, computer_use: { ...cu, running: false, last_error: "It quit" } }, true), "driver_error");
  assert.equal(A.accessPhase({ ...n, computer_use: { ...cu, restart_required: true } }, true), "ready", "no such flag on the wire: only the rows say a restart");
  assert.equal(A.accessPhase({ ...n, computer_use: { ...cu, running: false } }, true), "ready", "the driver starts on first use: never needed running");
  const noCheck = { ...n, computer_use: { ...cu, permissions: { items: cu.permissions.items } } };
  assert.equal(A.accessPhase(noCheck, true), "checking", "a report with no checked_at");
  const noAutomation = { ...n, computer_use: { ...cu, permissions: { checked_at: 1, items: cu.permissions.items.filter((p) => p.name !== "automation") } } };
  assert.equal(A.accessPhase(noAutomation, true, ["automation"]), "checking", "an extra a Mac has and has not reported is awaited");
  assert.equal(A.accessPhase(noAutomation, true), "ready");
  const linux = { ...n, os: "Ubuntu 24.04", computer_use: { ...cu, permissions: { checked_at: 1, items: [{ name: "desktop_session", state: "granted", required: true }] } } };
  assert.equal(A.accessPhase(linux, true, ["automation"]), "ready", "one its system does not have counts as granted");
  assert.equal(A.driverError({ computer_use: { last_error: " a " } }), "a");
});

test("the phase: a fresh report while something can change, and on an ask while it is ready (C-P1-2)", () => {
  for (const p of ["checking", "needs", "restart", "driver_error"]) {
    assert.equal(A.keepsChecking(p, "recovery"), true, p);
    assert.equal(A.keepsChecking(p, "ask"), true, p);
  }
  assert.equal(A.keepsChecking("ready", "ask"), true, "the record answers an ask raised on a ready machine only when it looks again");
  assert.equal(A.keepsChecking("ready", "recovery"), false);
  for (const p of ["off", "offline", "unknown", "no_driver"]) for (const m of ["ask", "recovery"]) assert.equal(A.keepsChecking(p, m), false, `${p} ${m}`);
  assert.equal(A.RECHECK_MS, 5000);
});

// ── The words ────────────────────────────────────────────────────────────────────────────────────────────────────────

test("the words: the title names another machine, never this computer; red only for a driver that did not start", () => {
  assert.deepEqual(A.phaseHead("needs", "Mac Studio", false), { icon: "i-lock", title: "Computer use needs access on Mac Studio" });
  assert.deepEqual(A.phaseHead("needs", "Mac Studio", true), { icon: "i-lock", title: "Computer use needs access" });
  assert.deepEqual(A.phaseHead("restart", "Mac Studio", true), { icon: "i-lock", title: "Computer use needs access" });
  assert.deepEqual(A.phaseHead("driver_error", "Mac Studio", false), { icon: "i-fault", title: "Computer use didn't start", fault: true });
  assert.deepEqual(A.phaseHead("ready", "Mac Studio", false), { icon: "i-check", title: "Computer use is ready" });
  assert.equal(A.phaseHead("off", "Mac Studio", false).title, "Computer use is off on Mac Studio");
  assert.equal(A.phaseHead("offline", "Mac Studio", false).title, "Mac Studio is offline");
  for (const p of ["unknown", "offline", "off", "checking", "no_driver", "needs", "restart", "ready"]) assert.equal(A.phaseHead(p, "Mac Studio", false).fault, undefined, p);
  assert.equal(A.phaseLine("ready", "Mac Studio"), "The agent can use the screen now", "never the button's own words (V-P2-2)");
  assert.equal(A.phaseLine("restart", "Mac Studio"), "", "said once, beside its button");
  assert.equal(A.RESTART_LINE(), "Restart computer use to apply the new access");
  assert.equal(A.CUA_ACT.restart, "Restart computer use");
  assert.equal(A.CUA_ACT.restarting, "Restarting");
  assert.equal(A.CUA_ACT.settings, "Computer use settings");
});

test("the words: none says Node or Needs you, none has a mid-dot or a full stop at its end", () => {
  const all = [
    ...["unknown", "offline", "off", "checking", "no_driver", "restart", "driver_error", "needs", "ready"].flatMap((p) => [A.phaseHead(p, "Mac Studio", false).title, A.phaseLine(p, "Mac Studio")]),
    ...Object.values(A.CUA_ACT),
    A.RESTART_LINE(),
    A.ASKED_LINE(),
    A.DRIVER_FALLBACK(),
    RA.CUA_ROW(),
    RA.cuaRowWords("Mac Studio"),
  ].filter(Boolean);
  for (const w of all) {
    assert.doesNotMatch(w, /\u00b7/, w);
    assert.doesNotMatch(w, /\bNodes?\b|\bnode\b/, w);
    assert.doesNotMatch(w, /Needs you/, w);
    assert.doesNotMatch(w, /\.$/, w);
    assert.doesNotMatch(w, /\bdriver\b/i, `${w}: the product's words, not its parts`);
  }
});

// ── The rows ────────────────────────────────────────────────────────────────────────────────────────────────────────

test("the press is the machine's own (C-P1-1): Allow before the system asked, else its pane, else Allow", () => {
  const P = A.permissionPress;
  // As a Mac's node says Automation (`os_permissions/mod.rs` shape_macos): before macOS asked, only the question.
  assert.equal(P({ name: "automation", state: "denied", asked: false, can_request: true }), "node.cua_permission_request");
  assert.equal(P({ name: "automation", state: "denied", asked: true, can_open_settings: true }), "node.cua_permission_open", "after a no, only its settings");
  assert.equal(P({ name: "accessibility", state: "unknown", required: true, can_request: true, can_open_settings: true }), null, "required, not checked yet: it reads Checking, nothing to press (Review 2, Minor 2)");
  assert.equal(P({ name: "accessibility", required: true, can_open_settings: true }), null, "no state yet: the same");
  // Optional Automation not settled (`AutomationFact::Unknown`, its real wire: no `asked` key, both flags): Allow still
  // starts System Events so macOS asks, never its pane (#18807 R2 residual 2, Review 1 P2-1).
  assert.equal(P({ name: "automation", state: "unknown", can_request: true, can_open_settings: true }), "node.cua_permission_request");
  // Optional Full Disk Access not checked yet: only its pane can grant it.
  assert.equal(P({ name: "full_disk_access", state: "unknown", can_open_settings: true }), "node.cua_permission_open");
  // A required row in a state word newer than this app reads Checking: nothing to press (Review 1, Minor 1).
  assert.equal(P({ name: "accessibility", state: "pending_review", required: true, can_request: true, can_open_settings: true }), null);
  // A required Mac row can be both: macOS's question first, its pane once the machine says it was asked. On a fresh Mac
  // Pill is not in System Settings' list until macOS is asked, so its pane first was a list with nothing to turn on; and
  // the pane opened over macOS's question hid it. (It was the pane first until macOS 27.3 took the switch away.)
  assert.equal(P({ name: "accessibility", state: "denied", asked: false, required: true, can_request: true, can_open_settings: true }), "node.cua_permission_request");
  // A node from before it said whether it asked: its settings, as it always had. Asked on every press, macOS would show
  // nothing from the second on (Screen Recording's question comes once; Accessibility's never, on 27.3).
  for (const name of ["accessibility", "screen_recording"]) assert.equal(P({ name, state: "denied", required: true, can_request: true, can_open_settings: true }), "node.cua_permission_open", `${name} of a node that does not say`);
  assert.equal(P({ name: "screen_recording", state: "denied", asked: true, required: true, can_request: true, can_open_settings: true }), "node.cua_permission_open", "macOS shows that question once");
  // Wayland's screen and input: the portal's question.
  assert.equal(P({ name: "screen_and_input", state: "denied", required: true, can_request: true }), "node.cua_permission_request");
  assert.equal(P({ name: "accessibility", state: "denied", required: true }), null, "nothing the machine can do now: no pill");
  for (const st of ["granted", "not_applicable", "restart_required"]) assert.equal(P({ name: "x", state: st, can_open_settings: true, can_request: true }), null, st);
});

test("the rows: every required permission, then each the ask names, each with the press the machine can take", () => {
  const rows = A.accessRows(F.cuaNode("needs"), ["automation"], MAC);
  assert.deepEqual(rows.map((r) => r.id), ["accessibility", "screen_recording", "automation"], "Full Disk Access, optional and not asked, is left to the machine's page");
  assert.deepEqual(rows.map((r) => r.says.word), ["Needed", "Needed", "Not granted"]);
  assert.deepEqual(rows.map((r) => r.press), Array(3).fill("node.cua_permission_request"), "none asked for yet: Allow (P1-1, its real shape)");
  assert.deepEqual(A.accessRows(F.cuaNode("asked"), ["automation"], MAC).map((r) => r.press), ["node.cua_permission_open", "node.cua_permission_open", "node.cua_permission_request"], "asked for, the first two open System Settings");
  assert.deepEqual(rows.map((r) => r.asked), [false, false, true], "the one the ask names is marked");
  assert.deepEqual(rows[2].says.press, { label: "Allow", name: "Allow Automation", after: "Asked" });
  assert.deepEqual(rows[0].says.press, { label: "Allow", name: "Allow Accessibility", after: "Asked" });
  assert.deepEqual(A.accessRows(F.cuaNode("asked"), [], MAC)[0].says.press, { label: "Open System Settings", name: "Open System Settings for Accessibility", after: "Opened" });
  const plain = A.accessRows(F.cuaNode("needs"), [], MAC);
  assert.deepEqual(plain.map((r) => r.id), ["accessibility", "screen_recording"]);
  // A press the machine cannot take now: the row has no pill.
  const n = F.cuaNode("needs");
  delete n.computer_use.permissions.items[0].can_open_settings;
  delete n.computer_use.permissions.items[0].can_request;
  assert.equal(A.accessRows(n, [], MAC)[0].press, null);
  assert.equal(A.accessRows(n, [], MAC)[0].says.press, undefined);
});

test("the rows: Wayland's screen and input reads Needed with Allow (CU 6.4), and no macOS word", () => {
  const n = F.cuaNode("wayland");
  const rows = A.accessRows(n, [], { name: "Mac Studio", os: n.os });
  assert.deepEqual(rows.map((r) => [r.name, r.says.word, r.press]), [["Desktop session", "Granted", null], ["Screen and input", "Needed", "node.cua_permission_request"]]);
  assert.deepEqual(rows[1].says.press, { label: "Allow", name: "Allow Screen and input", after: "Asked" });
  assert.equal(A.pressWords("node.cua_permission_open", "Screen and input", { name: "Box", os: "Ubuntu 24.04" }).label, "Open settings", "never System Settings off a Mac");
  assert.equal(A.accessLead(rows, { name: "Box", os: n.os }, ""), "");
});

test("the rows: a restart and granted rows; the line under them only while a row opens System Settings (V-P2-1, M3)", () => {
  const rows = A.accessRows(F.cuaNode("restart"), [], MAC);
  assert.deepEqual(rows.map((r) => [r.id, r.says.word]), [["accessibility", "Granted"], ["screen_recording", "Restart required"]]);
  assert.deepEqual(rows.map((r) => r.press), [null, null], "granted, or waiting for the restart the panel offers");
  assert.equal(A.accessLead(A.accessRows(F.cuaNode("needs"), ["automation"], MAC), MAC, "Pill"), "", "none asked for yet: macOS's own question says where");
  const needs = A.accessRows(F.cuaNode("asked"), ["automation"], MAC);
  assert.equal(A.accessLead(needs, MAC, "Pill"), "In System Settings on Mac Studio, turn on Pill.");
  assert.equal(A.accessLead(needs, MAC, ""), "System Settings opens on Mac Studio.", "no app named: where it opens, never the binary's name");
  assert.equal(A.accessLead(needs, { ...MAC, here: true }, ""), "", "this computer, no app named: no line");
  assert.equal(A.accessLead(needs.filter((r) => r.press === "node.cua_permission_request"), MAC, "Pill"), "", "Allow alone: nothing to turn on in System Settings");
  assert.doesNotMatch(code("cua/CuaAccessPanel.tsx"), /pill-node/);
});

test("the rows: one rule for a row wherever it is drawn (permissionRow); the ask's optional Automation not checked yet still offers Allow", () => {
  const n = F.cuaNode("needs_extra");
  const item = n.computer_use.permissions.items.find((p) => p.name === "automation");
  // `AutomationFact::Unknown` as the node sends it (`os_permissions/mod.rs`): no `asked` key on the wire.
  delete item.asked;
  Object.assign(item, { state: "unknown", can_request: true, can_open_settings: true });
  const row = A.accessRows(n, ["automation"], MAC).find((r) => r.id === "automation");
  assert.equal(row.press, "node.cua_permission_request");
  assert.deepEqual(row.says.press, { label: "Allow", name: "Allow Automation", after: "Asked" });
  assert.equal(A.accessLead([row], MAC, "Pill"), "", "Allow alone: no System Settings line");
  // A required row not checked yet reads Checking, with no pill and no line, though the machine could open its pane.
  const ax = A.permissionRow({ name: "accessibility", state: "unknown", required: true, can_open_settings: true }, MAC);
  assert.deepEqual([ax.name, ax.says.word, ax.press, ax.says.press], ["Accessibility", "Checking", null, undefined]);
  assert.equal(A.accessLead([ax], MAC, "Pill"), "");
  // A Linux row a press never makes Checking: a row reading Checking offers nothing, whatever the flags.
  const plain = A.permissionRow({ name: "screen_and_input", state: "unknown", can_request: true }, { name: "Box", os: "Ubuntu 24.04" });
  assert.deepEqual([plain.says.word, plain.press], ["Checking", null]);
  // The kit's ids and the wire's plain names, from the one copy (Review 1, Minor 2).
  assert.equal(A.KIT_ID.admin_apps, "administrator_apps");
  assert.equal(A.wireName("screen_and_input"), "Screen and input");
  assert.equal(A.wireName(""), "Permission");
});

test("the focus hold: the window losing the focus never lets it go (#18807 R2 residual 1)", () => {
  const s = code("cua/CuaAccessPanel.tsx");
  assert.match(s, /if \(to \? !!root && !root\.contains\(to\) : !!\(e\.target as Node \| null\)\?\.isConnected && document\.hasFocus\(\)\) held = false;/);
});

// ── The recovery card: when it is drawn ──────────────────────────────────────────────────────────────────────────────

test("the recovery card: access missing, computer use off, or a driver that did not start; never a machine with no driver", () => {
  // Slice 6C's wire: `missing_permission`, `disabled` (turned off), and `unavailable` read with the machine's state.
  for (const kind of ["missing_permission", "disabled"]) assert.equal(A.recoverable(kind, "needs"), true, kind);
  assert.equal(A.recoverable("disabled", "off"), true, "turned off: Turn on computer use");
  assert.equal(A.recoverable("disabled", "ready"), true, "turned on again since: ready, ask the agent to try again");
  for (const phase of ["off", "driver_error", "restart", "needs"]) assert.equal(A.recoverable("unavailable", phase), true, `unavailable, ${phase}`);
  assert.equal(A.recoverable("unavailable", "ready"), false, "the driver came back by itself: nothing to set up");
  assert.equal(A.recoverable("unavailable", "no_driver"), false, "nothing here is broken: an ordinary failed line");
  assert.equal(A.recoverable("stopped", "needs"), false);
  assert.equal(A.recoverable("other", "needs"), false);
  const th = code("thread/Thread.tsx");
  assert.match(th, /return last && last\.status === "failed" \? last : null;/, "the newest step only");
  // C-P2-2: whether it comes is read as the step fails; then it stays for that step through Restart and Ready.
  assert.match(th, /return f && recoverable\(f\.errorKind, cuaPhase\(\)\) \? f\.id : "";/);
  assert.match(th, /if \(f\.id !== latched\(\) && !recoverable\(f\.errorKind, cuaPhase\(\)\)\) return null;/);
  // M4: a message after it, by its place in the transcript (never two clocks).
  assert.match(th, /if \(turns\(\)\.some\(\(t\) => t\.kind === "me" && Number\(t\.key\.slice\(1\)\) > f\.seq\)\) return null;/);
  // Trying again marks the step and is a send from here (the thread follows to its end).
  assert.match(th, /onTriedAgain=\{\(\) => \{\s*triedAgain\(step\(\)\.id\);\s*sentHere\(\);\s*\}\}/);
  // This pane's own composer first (two panes side by side each draw a `#msg`), the document's as the fallback.
  assert.match(th, /requestAnimationFrame\(\(\) => \(sectionEl\?\.querySelector<HTMLElement>\("#msg"\) \?\? document\.querySelector<HTMLElement>\("\.th:not\(\[data-parked\]\) #msg"\)\)\?\.focus\(\{ preventScroll: true \}\)\)/, "C-P2-8: the composer, once the card leaves");
  assert.match(th, /<section class="cua-rc" data-error=\{step\(\)\.errorKind \|\| undefined\}>/, "M9: named once, by the panel's group");
  assert.doesNotMatch(th, /permItems|needsAccess\(/, "one panel, not a second copy of its rows");
});

test("the recovery card gives way to a computer_use ask for the same machine raised after the step (C-P2-3)", () => {
  const ask = F.cuaAsk("open");
  assert.equal(A.supersededByAsk(4, F.CUA_NODE, [{ seq: 9, ask }]), true, "raised after: the ask's panel is the one");
  assert.equal(A.supersededByAsk(4, F.CUA_NODE, [{ seq: 9, ask: F.cuaAsk("not_now") }]), true, "answered too");
  assert.equal(A.supersededByAsk(4, F.CUA_NODE, [{ seq: 3, ask }]), false, "raised before the step: the card stays");
  assert.equal(A.supersededByAsk(4, "nod_other", [{ seq: 9, ask }]), false, "another machine's");
  assert.equal(A.supersededByAsk(4, F.CUA_NODE, [{ seq: 9, ask: { parts: [{ spec: { kind: "approve", action: "Ship" } }] } }]), false, "no computer_use part");
  assert.equal(A.supersededByAsk(4, F.CUA_NODE, [{ seq: 9, ask: undefined }]), false, "a row not read yet");
  assert.match(code("thread/Thread.tsx"), /if \(supersededByAsk\(f\.seq, f\.node \|\| str\(node\(\)\?\.id\) \|\| cuaNodeId\(\) \|\| "", askPlaces\(\)\.map/);
});

// ── The panel's wiring ───────────────────────────────────────────────────────────────────────────────────────────────

test("the panel: one command a press, the fresh report every 5 seconds and on the focus, let go when it is done", () => {
  const p = code("cua/CuaAccessPanel.tsx");
  // The fresh report is one watch, shared with the setup guide's Permissions step (`cua/fresh.ts`).
  const w = code("cua/fresh.ts");
  assert.match(p, /const fresh = useFresh\(\{ on: checking, node: \(\) => str\(props\.node\), said: \(\) => !!n\(\)\?\.computer_use \}\);/);
  assert.match(w, /answerOf\("node\.cua_refresh", \{ node \}\)/);
  // C-P2-4: on an open line, a page in sight and a machine that has reported; once a few seconds a machine.
  assert.match(w, /const lastAsked = new Map<string, number>\(\);/);
  assert.match(w, /if \(typeof document !== "undefined" && document\.visibilityState === "hidden"\) return;/);
  assert.match(w, /if \(status\(\)\?\.line !== "open" \|\| !f\.said\(\)\) return;/);
  // C-P2-6: no "Sent" after a press that was refused; M6: Restarting until the machine says it started again.
  assert.doesNotMatch(p, /after=\{CUA_ACT\.sent\}/);
  assert.match(p, /ok \? new Promise<void>\(\(done\) => \(restarted = done\)\) : undefined/);
  // C-P2-8: a press that takes its own button away leaves the focus on the title.
  // Step 5 P2: only where the focus was dropped, never taken from where the member put it; a click on text lets go.
  assert.match(p, /if \(held && \(!at \|\| at === document\.body\)\) title\?\.focus\(\{ preventScroll: true \}\);/);
  assert.doesNotMatch(p, /!root\?\.contains\(at\)/);
  assert.match(p, /if \(to \? !!root && !root\.contains\(to\) : !!\(e\.target as Node \| null\)\?\.isConnected && document\.hasFocus\(\)\) held = false;/);
  assert.match(p, /tabindex="-1"/);
  // C-P2-5: read only says nothing of who owns the workspace.
  assert.doesNotMatch(p, /READ_ONLY_LINE|owns this workspace/);
  // M10: a refusal is kept with the row's state then.
  assert.match(p, /why: said && said\.state === stateOf\(r\.id\) \? said\.why : undefined,/);
  assert.match(p, /act\("node\.cua_configure", \{ node: str\(props\.node\), enabled: true \}, "Not turned on"\)/);
  assert.match(p, /act\("node\.cua_restart", \{ node: str\(props\.node\) \}, "Not restarted"\)/);
  assert.match(p, /answerOf\("thread\.send", \{ thread: t, text: TRY_AGAIN_TEXT \}\)/);
  assert.match(p, /answerOf\(kind, \{ node: str\(props\.node\), permission: r\.id \}\)/);
  // The loop: started only while something can change, with its interval and both listeners taken down again.
  assert.match(p, /const checking = createMemo\(\(\) => live\(\) && online\(\) && !!str\(props\.node\) && keepsChecking\(phase\(\), props\.mode\)\);/);
  assert.match(w, /setInterval\(\(\) => fresh\(RECHECK_MS - 500\), RECHECK_MS\)/);
  assert.match(w, /window\.addEventListener\("focus", back\)/);
  assert.match(w, /document\.addEventListener\("visibilitychange", back\)/);
  assert.match(w, /clearInterval\(every\);\s*window\.removeEventListener\("focus", back\);\s*document\.removeEventListener\("visibilitychange", back\);/);
  assert.match(p, /<PermissionList class="cua-ap-perms"/, "the shared rows");
  assert.match(p, /go\(settingsAt\("places", str\(props\.node\), "computer-use"\)\)/);
  assert.doesNotMatch(p, /"Node"|>Node</);
});

// ── The ask: its part, its card, its page, its row ───────────────────────────────────────────────────────────────────

test("the ask: drawn by its own part on the card and on the page, never through the page's answer bar", () => {
  const card = code("asks/AskCard.tsx");
  assert.match(card, /when=\{!isComputerUsePart\(props\.part\) \|\| props\.pending\}/);
  assert.match(card, /<ComputerUsePart ask=\{props\.askRow \?\? \{ id: props\.ask \}\} part=\{props\.part\} inline heading=\{false\} live=\{props\.live\} ensureActive=\{props\.ensureActive\} trail=\{props\.trail\?\.\(\)\} \/>/);
  assert.match(card, /<Match when=\{kind\(\) === "computer_use"\}>\s*<button type="button" class=\{props\.first \? "btn pri" : "btn"\} onClick=\{\(\) => openAsk\(props\.ask\)\}>\s*Set up/);
  const view = code("asks/AskView.tsx");
  assert.match(view, /when=\{!isComputerUsePart\(p\(\)\)\}/);
  assert.match(view, /<ComputerUsePart ask=\{ask\(\)!\} part=\{p\(\)\} heading=\{false\} live=\{partLive\(p\(\)\)\} foot=\{footFor\(\) === "own" \? footEl\(\) : null\} beforeSend=\{\(e, value\) => ownSend\(p\(\), e, value\)\} ensureActive=\{\(value\) => ensureActive\(str\(p\(\)\.id\), value\)\} onSent=\{\(value, going\) => ownSent\(p\(\), value, going\)\} \/>/);
  assert.match(source("asks/ownParts.ts"), /export const OWN: ReadonlySet<string> = new Set\(\["private", "connect", "secret", "computer_use"(?:, "[a-z_]+")*\]\);/);
  const part = code("asks/ComputerUsePart.tsx");
  // One answer of its own (`answerFelt`: one `ask.answer`, felt as it goes, #51394 n4).
  assert.match(part, /answerFelt\(ask, part, \{ kind: "no" \}, expectRev\(ask, part\)\)/, "Not now: one answer of its own");
  assert.match(part, /<CuaAccessPanel id=\{`\$\{id\}-ap`\} node=\{node\(\)\} mode="ask" extra=\{extra\(\)\} readOnly=\{!props\.live\}/);
  assert.match(part, /<dt>Machine<\/dt>/, "Machine, never node");
});

test("the ask's row: a laptop and Computer use on its Machine where the answer would be, never a tick (C-P2-7)", () => {
  const ask = F.cuaAsk("open");
  const r = RA.rowAnswer(ask, () => ({}));
  assert.deepEqual(r, { ok: false, why: RA.CUA_ROW() });
  assert.equal(RA.CUA_ROW(), "Computer use");
  assert.equal(RA.cuaRowWords("Mac Studio"), "Computer use on Mac Studio");
  assert.equal(RA.cuaRowWords(""), "Computer use", "a machine not read yet");
  assert.equal(A.askMachineNode(ask), F.CUA_NODE);
  const ny = code("asks/NeedsYou.tsx");
  assert.match(ny, /if \(r && !r\.ok && r\.why === CUA_ROW\(\)\)\s*return \(\s*<>\s*<Ic i="i-laptop" class="ic s akr-key" \/>\s*\{cuaRowWords\(str\(cuaMachine\(\)\?\.name\)\)\}/);
});

test("Accept all and a drag across ticks pass over computer use, as the record does (`outside_or_deleting`)", () => {
  const ask = F.cuaAsk("open");
  assert.equal(Q.outsideOrDeleting(ask), true);
  assert.equal(Q.recommended(ask), null);
  assert.equal(Q.recommendationOf({ ...ask.parts[0], recommended: "yes" }), null, "nothing to recommend");
  assert.equal(Q.quickPlan(ask), null, "a row's check never answers it");
  assert.equal(Q.approvablePart(ask), null, "nor the A key");
  const mixed = { ...ask, parts: [{ id: "a", spec: { kind: "approve", action: "Ship" }, recommended: "yes" }, ask.parts[0]] };
  assert.equal(Q.outsideOrDeleting(mixed), true, "one computer use part is enough");
  assert.equal(Q.outsideOrDeleting({ ...ask, parts: [{ id: "a", spec: { kind: "approve", action: "Ship" } }] }), false);
});

test("an answered ask: ready as its machine said, set up as the member said, or Not now", () => {
  assert.equal(A.cuaAnswerLine({ value: { kind: "yes" }, through: "computer_use_ready" }), "Computer use is ready");
  assert.equal(A.cuaAnswerLine({ value: { kind: "yes" }, through: "web" }), "Set up");
  assert.equal(A.cuaAnswerLine({ value: { kind: "no" } }), "Not now");
  assert.equal(A.cuaAnswerLine({ value: { kind: "text", text: "Use the Mac mini\ninstead" } }), "Use the Mac mini");
  assert.match(code("asks/AskCard.tsx"), /if \(s === "computer_use" && \(kind === "yes" \|\| kind === "no"\)\) return \{ line: cuaAnswerLine\(p\.answer as Row \| undefined\), rest: \[\] \};/);
});

// ── Residuals routed here ────────────────────────────────────────────────────────────────────────────────────────────

test("the record's own words: an ask the machine answered reads as answered (summary.rs, #15970 note 6)", () => {
  const told = (line) => summarizeSystemMessage(`What happened:\n- ${line}`);
  assert.equal(told("The machine answered your ask \u201cTurn on computer use on the MacBook\u201d:\n  - Computer use: Use Safari: ready"), "Ask was answered");
  assert.equal(told("The member answered your ask \u201cShip it?\u201d:\n  - Yes"), "Ask was answered", "unchanged");
});

test("the phone fold keeps 8px above and below (#15755, #41005), and the Tile counts 262px, 316px while a stop waits", () => {
  const css = source("thread/cua-preview.css");
  // Inside the fold's rule, not outside it: the slot row keeps none of its own on the phone.
  assert.match(css, /\.phn \.th>\.th-slot\{padding:0;row-gap:0\}/);
  assert.match(css, /\.cua-fold\{gap:0;padding:8px var\(--phx,16px\);/);
  assert.match(source("thread/cua.ts"), /export const TILE_ROOM = 262;\nexport const TILE_ROOM_WAITING = 316;/);
  assert.match(css, /\.th \.cua-rc\{display:grid;min-width:0;padding:16px 24px;/, "the thread card's own padding (CU 3.6)");
  assert.match(css, /\.phn \.th \.cua-rc\{padding:12px 20px\}/);
});

test("the panel's sheet: tokens only, no orange, no dot, 44px on a finger", () => {
  const css = source("cua/cua-access.css").replace(/\/\*[\s\S]*?\*\//g, "");
  assert.doesNotMatch(css, /#[0-9a-f]{3,8}\b|rgb\(|hsl\(|orange/i, "tokens only");
  assert.doesNotMatch(css, /dot/i);
  assert.match(css, /@media \(pointer:coarse\)\{\s*\.bd \.cua-ap \.cua-ap-lk\.lk\{min-height:44px;height:auto\}/);
  assert.match(css, /\.cua-ap-m\.cua-ap-flt\{color:var\(--u-fault/, "the one red: a driver that did not start");
  assert.doesNotMatch(code("cua/CuaAccessPanel.tsx"), /[" ]flt[" ]/, "never the app's own `.flt` (a round button in board 9c)");
  // V-P1-1: on a panel the kit's controls step off it; V-P1-2: the card's own way out apart, 44px on a finger.
  assert.match(css, /\.th \.cua-rc,article\.ask \.cua-part\{--step:var\(--control\);--surf:var\(--panel\);--u-surf:var\(--u-panel\);--u-step:var\(--control\);--u-hover:color-mix\(in srgb,var\(--control\) 60%,transparent\)\}/);
  assert.match(css, /\.cua-part-acts>\.ask-trail\{display:inline-flex;flex-wrap:wrap;align-items:center;gap:4px 16px;margin-inline-start:auto\}/);
  assert.match(css, /\.bd \.cua-ap button,\.bd \.cua-part-acts button\{min-height:44px\}/);
  // V-P1-1: the card's one action is the primary, as on the ask.
  assert.equal((code("cua/CuaAccessPanel.tsx").match(/<PressPill class="pri"/g) ?? []).length, 3);
});

// ── Drawn: the real part and panel, on the server, in every state ────────────────────────────────────────────────────

const server = await labServer({ ssr: true });
after(() => server.close());
const lab = await server.ssrLoadModule("/test/fixtures/cua-ask-lab/render.tsx");
const text = (html) => html.replace(/<!--[^]*?-->/g, "").replace(/<[^>]+>/g, " ").replace(/&#39;|&#x27;/g, "'").replace(/&amp;/g, "&").replace(/\s+/g, " ").trim();

function world(state, more = {}) {
  const node = F.cuaNode(state);
  globalThis.__cua = { rows: { node: node ? { [F.CUA_NODE]: node } : {} }, list: { workspace: [{ local_node: "" }] }, health: F.cuaHealth(state !== "offline"), sent: [], went: [], ...more };
}

test("drawn, the part: what the agent means to do, on which Machine, the panel, and Not now", () => {
  world("off");
  const html = lab.part(F.cuaAsk("open"), { live: true });
  const t = text(html);
  assert.match(t, /What Open Safari, sign in to the billing portal and download the November invoice as a PDF/);
  assert.match(t, /Machine Mac Studio/);
  assert.match(t, /Computer use is off on Mac Studio/);
  assert.match(t, /Turn it on to let the agent use the screen/);
  assert.match(t, /Turn on computer use/);
  assert.match(t, /Not now/);
  assert.match(t, /Computer use settings/);
  assert.match(html, /class="[^"]*u-btn u-press pri/, "the ask's one action is its primary");
  assert.deepEqual(globalThis.__cua.sent, [], "nothing asked of a machine that is off");
});

test("drawn, the part: access missing lists the rows, the asked one marked, with the line for System Settings", () => {
  // Not asked for yet: Allow, and macOS's own question says where.
  world("needs");
  let t = text(lab.part(F.cuaAsk("open"), { live: true }));
  assert.match(t, /Accessibility .*Needed .*Allow/);
  assert.doesNotMatch(t, /System Settings/);
  // macOS 27.3 has no switch for Accessibility: its steps are offered in the row.
  world("override");
  assert.match(text(lab.part(F.cuaAsk("open"), { live: true })), /Accessibility .*Open System Settings .*How to allow it/);
  // Allowed for some apps alone: Pill is in macOS's list, so one line says what is left, never the steps that add it.
  world("some_apps");
  t = text(lab.part(F.cuaAsk("open", []), { live: true }));
  assert.match(t, /Accessibility .*Allowed for some apps only In System Settings, let Pill use all apps\. .*Needed .*Open System Settings/);
  assert.doesNotMatch(t, /How to allow it|Click \+/);
  world("asked");
  t = text(lab.part(F.cuaAsk("open"), { live: true }));
  assert.doesNotMatch(t, /How to allow it/);
  assert.match(t, /Computer use needs access on Mac Studio/);
  assert.match(t, /In System Settings on Mac Studio, turn on Pill\./);
  assert.match(t, /Accessibility .*Needed .*Open System Settings/);
  assert.match(t, /Automation .*Asked for by the agent .*Not granted .*Allow/);
  assert.doesNotMatch(t, /Full Disk Access/, "optional, and not asked");
});

test("drawn, the part: restart, a driver that did not start, checking, ready, offline, a machine not known", () => {
  world("restart");
  let t = text(lab.part(F.cuaAsk("open"), { live: true }));
  assert.match(t, /Restart required/);
  assert.match(t, /Restart computer use to apply the new access Restart computer use/);
  assert.equal(t.match(/Restart computer use to apply the new access/g)?.length, 1, "said once (V-P2-2)");
  world("driver_error");
  t = text(lab.part(F.cuaAsk("open"), { live: true }));
  assert.match(t, /Computer use didn't start Computer use quit while it was starting Restart computer use/);
  world("checking");
  t = text(lab.part(F.cuaAsk("open", []), { live: true }));
  assert.match(t, /Checking computer use on Mac Studio/);
  assert.match(t, /Accessibility .*Checking/);
  world("ready");
  t = text(lab.part(F.cuaAsk("open", []), { live: true }));
  assert.match(t, /Computer use is ready The agent can use the screen now/);
  assert.doesNotMatch(t, /Turn on computer use|Restart computer use/);
  world("offline");
  t = text(lab.part(F.cuaAsk("open"), { live: true }));
  assert.match(t, /Mac Studio is offline Computer use can be set up once Mac Studio is back online/);
  assert.doesNotMatch(t, /Turn on|Restart computer use|Open System Settings|Allow/, "nothing to press on a machine that is away");
  world("unknown");
  t = text(lab.part(F.cuaAsk("open"), { live: true }));
  assert.match(t, /This machine isn't connected to the hub/);
  assert.match(t, /Machine Unknown machine/);
  assert.doesNotMatch(t, /Computer use settings/, "no page to open for a machine not known");
});

test("drawn, read only: the state and the rows, never a button that cannot work, nor a wrong reason (C-P2-5)", () => {
  world("needs");
  const html = lab.part(F.cuaAsk("open"), { live: false });
  const t = text(html);
  assert.match(t, /Computer use needs access on Mac Studio/);
  assert.doesNotMatch(t, /owns this workspace/);
  assert.doesNotMatch(t, /Not now|Open System Settings|Allow|Turn on computer use|In System Settings/);
});

test("drawn, Wayland: Screen and input with Allow, no macOS word", () => {
  world("wayland");
  const t = text(lab.part(F.cuaAsk("open", []), { live: true }));
  assert.match(t, /Screen and input .*Needed .*Allow/);
  assert.doesNotMatch(t, /System Settings|macOS/);
});

test("drawn, answered: the machine said it was ready, or Not now; no panel", () => {
  world("ready");
  let t = text(lab.part(F.cuaAsk("ready"), { live: true }));
  assert.match(t, /Computer use is ready/);
  assert.doesNotMatch(t, /Not now|Computer use settings/);
  world("needs");
  t = text(lab.part(F.cuaAsk("not_now"), { live: true }));
  assert.match(t, /Not now/);
  assert.doesNotMatch(t, /needs access/);
});

test("drawn, the recovery card: its rows and its foot; ready, it asks the agent to try again", () => {
  world("needs");
  let t = text(lab.recovery({ thread: F.CUA_THREAD }));
  assert.match(t, /Computer use needs access on Mac Studio/);
  assert.match(t, /Accessibility .*Needed .*Screen Recording .*Needed/);
  assert.doesNotMatch(t, /Automation|Full Disk Access/, "required rows only (CU 3.6)");
  assert.match(t, /Computer use settings/);
  world("ready");
  const ready = lab.recovery({ thread: F.CUA_THREAD });
  t = text(ready);
  assert.match(t, /Computer use is ready The agent can use the screen now Ask the agent to try again/);
  assert.equal(t.match(/Ask the agent to try again/g)?.length, 1, "the button's words, said once");
  assert.match(ready, /class="u-btn u-press pri"/, "the card's one action is its primary (V-P1-1)");
  world("off");
  t = text(lab.recovery({ thread: F.CUA_THREAD }));
  assert.match(t, /Computer use is off on Mac Studio .*Turn on computer use/);
});
