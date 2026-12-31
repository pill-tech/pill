// Integrations as a member meets them (Integrations S4). Units with no page: a connection's backend (CLI, MCP or
// reader) and where it runs said by name as the hub picks it, its health in the canonical words with the hub's and
// the node's reasons said plainly, nothing to test on a reader, a thread's CLI probe waiting for Approve check, and
// Settings search. Against a real hub: System
// Settings > Integrations listing a CLI, an MCP server and a reader with what each is, their pages' facts by
// backend, Test now and Try now sending `connection.test`; a project's Project tab (still two tabs) listing the Git
// accounts and connections that reach it and none that reach only another, each opening its page under its own
// name, and Add integration with agent as an unsent brief scoped to the project; and no mid-dot, raw id or
// horizontal overflow at desktop, tablet and phone widths in Ink and Paper.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { load } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
  } catch (e) {
    return JSON.parse(String(e.stdout || "{}") || "{}");
  }
};
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const settle = async (ok, ms = 30_000) => {
  for (let i = 0; i < ms / 100 && !ok(); i++) await sleep(100);
  return ok();
};

const C = await load("settings/connections");
const F = await load("settings/findSettings");

const NOD = "nod_01JQ7Z9X8Y6W5V4T3S2R1Q0P9N";
const THR = "thr_01JQ7Z9X8Y6W5V4T3S2R1Q0P9N";
const MEM = "mem_01JQ7Z9X8Y6W5V4T3S2R1Q0P9N";
const RAW = /\b(con|nod|prj|thr|plc|git|gac|mem)_[0-9A-Za-z]{6,}|\b(con|git):\S/;
const version = (by) => ({ number: 1, blob: "x", by, at: 1 });
const conn = (over = {}) => ({ id: "con_01JQ7Z9X8Y6W5V4T3S2R1Q0P9N", name: "Tool", state: { state: "ok" }, reader: { versions: [version({ kind: "member", member: MEM })], runs_on: { on: "kind", kind: "any" } }, ...over });

// ------------------------------------------------------------------ units

test("a connection's backend: CLI, MCP or a reader, labelled and summed up without a mid-dot", () => {
  const cli = conn({ backend: { type: "cli", program: "deployctl", health_cmd: ["deployctl", "status"], skill: "deploying" } });
  const mcp = conn({ backend: { type: "mcp", server: "docs", health_tool: "search" } });
  assert.deepEqual(C.connBackend(cli), { type: "cli", program: "deployctl", health_cmd: ["deployctl", "status"], skill: "deploying" });
  assert.deepEqual(C.connBackend(mcp), { type: "mcp", server: "docs", health_tool: "search" });
  assert.deepEqual(C.connBackend(conn()), { type: "reader" }, "missing is a reader");
  assert.deepEqual(C.connBackend(conn({ backend: { type: "later" } })), { type: "reader" }, "unknown is a reader");
  assert.deepEqual([cli, mcp, conn()].map(C.backendLabel), ["CLI", "MCP", "Reader"]);
  assert.deepEqual([cli, mcp, conn()].map(C.backendSummary), ["CLI: deployctl", "MCP: docs", ""]);
  for (const c of [cli, mcp]) assert.ok(!C.backendSummary(c).includes("\u00b7"));
});

test("a health check's argv shown exactly as the hub's ask did: each argument one shell word, never two", () => {
  assert.equal(C.formatProbe(["deployctl", "status"]), "deployctl status");
  // An argument that would read as several (a forged quote) is quoted whole.
  assert.equal(C.formatProbe(["tool", "--name='x", "--delete-all", "y'"]), "tool '--name='\\''x' --delete-all 'y'\\'''");
  // A blank argument is an argument, kept and shown.
  assert.deepEqual(C.connBackend(conn({ backend: { type: "cli", program: "tool", health_cmd: ["tool", "", "status"] } })).health_cmd, ["tool", "", "status"]);
  assert.equal(C.formatProbe(["tool", "", "status"]), "tool '' status");
  // A home path is left as it is only as the program, where the node reads ~ as home.
  assert.equal(C.formatProbe(["~/bin/tool", "~/arg"]), "~/bin/tool '~/arg'");
  assert.equal(C.formatProbe(["tool", "a b", "x;y", "$HOME"]), "tool 'a b' 'x'\\;'y' '$HOME'");
  assert.equal(C.shellWord("plain-word_1.2/x:y=z@a%b+c,d"), "plain-word_1.2/x:y=z@a%b+c,d");
});

test("where it runs, by name, as the hub picks a machine (of_kind): never a raw id, never off a prototype", () => {
  const nodes = [{ id: NOD, name: "Studio server" }, { id: "nod_01JQ7Z9X8Y6W5V4T3S2R1Q0P9Y", name: "Old box", revoked: true }];
  const on = (runs_on) => C.runsOnLabel(conn({ reader: { versions: [], runs_on } }), nodes);
  assert.equal(on({ on: "node", node: NOD }), "Studio server");
  assert.equal(on({ on: "node", node: "nod_01JQ7Z9X8Y6W5V4T3S2R1Q0P9Z" }), "Its machine");
  assert.equal(on({ on: "kind", kind: "any" }), "Any machine");
  assert.equal(on({ on: "kind", kind: "" }), "Any machine", "an empty kind is any machine to the hub");
  for (const mac of ["mac", "macos", "darwin", "osx", "MacOS"]) assert.equal(on({ on: "kind", kind: mac }), "Any Mac", mac);
  assert.equal(on({ on: "kind", kind: "linux" }), "Any Linux machine");
  assert.equal(on({ on: "kind", kind: "studio SERVER" }), "Studio server", "a machine's own name is its kind");
  assert.equal(on({ on: "kind", kind: "old box" }), "Any old box machine", "a removed machine is never picked");
  assert.equal(on({ on: "kind", kind: "node" }), "Any machine", "node is the record's word for any machine, never said");
  assert.equal(on({ on: "kind", kind: "constructor" }), "Any constructor machine");
  assert.equal(on({ on: "kind", kind: "__proto__" }), "Any __proto__ machine");
  assert.equal(on({ on: "kind", kind: NOD }), "Its machine");
});

test("CLI and MCP health in the canonical words, and Test now or Try now in every state that can use it", () => {
  for (const backend of [{ type: "cli", program: "deployctl", health_cmd: [] }, { type: "mcp", server: "docs" }]) {
    assert.deepEqual(C.connHealth(conn({ backend })), { word: "Connected", line: "", test: { kind: "test", label: "Test now", aria: "Test Tool now" } });
    assert.deepEqual(C.connHealth(conn({ backend, state: { state: "test" } })), { word: "Disconnected", line: "In test", notYet: true, test: { kind: "test", label: "Test again", aria: "Test Tool again" } });
    const failing = C.connHealth(conn({ backend, state: { state: "failing", since: Date.UTC(2026, 0, 1, 9, 5) } }));
    assert.equal(failing.word, "Needs attention");
    assert.match(failing.line, /^Not answering since \d\d:\d\d$/);
    assert.deepEqual([failing.bad, failing.fix], [true, { kind: "test", label: "Try now", aria: "Try Tool now" }]);
    const broken = C.connHealth(conn({ backend, state: { state: "broken" }, last_reason: "node is revoked" }));
    assert.deepEqual([broken.word, broken.line, broken.bad, broken.fix?.label, broken.test], ["Needs attention", "Its machine was removed", true, "Try now", undefined]);
    // Only In test is not ready yet: Connected and every fault leave the flag out altogether.
    for (const h of [C.connHealth(conn({ backend })), failing, broken]) assert.equal("notYet" in h, false, h.word);
    assert.equal(C.connHealth(conn({ backend, state: { state: "broken" } })).line, "Broken");
    // Signed out: Test now, with a credential or without one; nothing signs it in yet.
    for (const credential of [undefined, "deploy-key"]) {
      const out = C.connHealth(conn({ backend, credential, state: { state: "sign_in" } }));
      assert.deepEqual([out.word, out.line, out.bad, out.fix, out.test], ["Needs attention", "Sign in again", true, { kind: "test", label: "Test now", aria: "Test Tool now" }, undefined]);
      assert.equal("notYet" in out, false, "Signed out is a fault, not not-yet");
    }
  }
  // A state this client does not know is never said to be connected.
  assert.deepEqual(C.connHealth(conn({ state: { state: "later" }, backend: { type: "mcp", server: "docs" } })), { word: "Disconnected", line: "In test", notYet: true });
  assert.deepEqual(C.connHealth(conn({ state: undefined, backend: { type: "mcp", server: "docs" } })), { word: "Disconnected", line: "In test", notYet: true });
  assert.equal(C.connHealth(conn({ state: "ok", backend: { type: "mcp", server: "docs" } })).word, "Connected", "a bare state string reads the same");
});

test("a reader is offered nothing in any state: the hub never checks one", () => {
  const reader = (state, extra = {}) => C.connHealth(conn({ state, ...extra }));
  const all = [{ state: "ok" }, { state: "test" }, { state: "sign_in" }, { state: "failing", since: 1 }, { state: "broken" }, { state: "later" }];
  for (const s of all) {
    const h = reader(s);
    assert.equal(h.fix, undefined, `${s.state}: a fix`);
    assert.equal(h.test, undefined, `${s.state}: a test`);
    assert.ok(["Connected", "Needs attention", "Disconnected"].includes(h.word), s.state);
  }
  // A reader a thread wrote waits on nothing: approving it would change nothing.
  const byThread = reader({ state: "test" }, { reader: { versions: [version({ kind: "thread", thread: THR })], runs_on: { on: "kind", kind: "any" } } });
  assert.deepEqual(byThread, { word: "Disconnected", line: "In test", notYet: true });
  assert.equal(reader({ state: "broken" }, { last_reason: "reader checks are not supported yet" }).line, "Checks aren't available for readers yet");
});

test("the hub's and the node's reasons in plain words: no exit code, tool output, HTTP status, program name or id", () => {
  const said = (last_reason, state = "broken", backend = { type: "cli", program: "deployctl", health_cmd: ["deployctl", "status"] }) => C.connHealth(conn({ state: { state, since: 0 }, last_reason, backend })).line;
  const cases = [
    // The node (node/src/connections.rs).
    ["Deployctl is not installed on this machine", "broken", "Not installed on its machine"],
    ["health probe must run the declared program directly", "broken", "Health check must run this program directly"],
    ["Deployctl's health probe timed out after 10s", "failing", "Timed out"],
    ["Deployctl's health probe exited with 1: run deployctl auth login to continue", "failing", "Health check failed"],
    ["Deployctl's health probe exited with 4: token expired", "sign_in", "Sign in again"],
    ["Deployctl's health probe was stopped by a signal", "broken", "Health check failed"],
    ["Deployctl's health probe could not start: permission denied", "broken", "Health check failed"],
    ["MCP server 'docs' is not configured or enabled on this machine", "broken", "MCP server isn't set up on its machine"],
    ["MCP server 'docs' runs npx, which is not installed on this machine", "broken", "MCP server's program isn't installed on its machine"],
    ["MCP server 'docs' does not expose tool 'search'", "broken", "MCP server doesn't offer its health tool"],
    ["MCP server 'docs' cannot be started: bad target", "broken", "MCP server couldn't start"],
    ["MCP server 'docs' could not start: No such file", "failing", "MCP server couldn't start"],
    ["MCP server 'docs' asks to be signed in: HTTP 401", "sign_in", "Sign in again"],
    ["MCP server 'docs' did not answer within 30s", "failing", "Timed out"],
    ["MCP server 'docs' answered HTTP 500", "failing", "MCP server didn't answer"],
    ["MCP server 'docs' could not be reached: connection refused", "failing", "MCP server didn't answer"],
    ["MCP server 'docs' broke off its answer: reset", "failing", "MCP server didn't answer"],
    ["reader checks are not supported yet", "broken", "Checks aren't available for readers yet"],
    // The hub (hub/src/connections.rs).
    ["the node it runs on is no longer paired", "broken", "Its machine is no longer paired"],
    ["node is revoked", "broken", "Its machine was removed"],
    ["node does not serve this connection's reach", "broken", "Its machine doesn't serve where this is used"],
    // A path that happens to hold a word the hub might say is still the node's reason it is.
    ["/opt/offline/bin/x is not installed on this machine", "broken", "Not installed on its machine"],
    // Anything else carrying an exit code, a status, code or an id says only the state's line.
    ["exited with 2", "broken", "Health check failed"],
    ["got HTTP 503 from upstream", "broken", "Health check failed"],
    ["failed: `deployctl login`", "broken", "Health check failed"],
    [`check of ${NOD} failed`, "broken", "Health check failed"],
  ];
  for (const [reason, state, want] of cases) {
    const line = said(reason, state);
    assert.equal(line, want, reason);
    assert.doesNotMatch(line, /\d|HTTP|deployctl|npx|docs'|`|_01/i, `${reason} leaks: ${line}`);
  }
  assert.equal(said("", "broken"), "Broken");
  assert.equal(said("The token expired.", "sign_in"), "The token expired", "a plain sentence stays");
});

test("a thread's CLI probe in test waits for approval: calm, Approve check writes it again as the member", () => {
  const thread = { kind: "thread", thread: THR };
  const probe = { type: "cli", program: "deployctl", health_cmd: ["deployctl", "status"] };
  const waiting = conn({ state: { state: "test" }, backend: probe, reader: { versions: [version({ kind: "member", member: MEM }), version(thread)], runs_on: { on: "kind", kind: "any" } } });
  assert.equal(C.waitingApproval(waiting), true);
  const h = C.connHealth(waiting);
  // Approve check is its page's alone (beside the quoted check), never its row's quick fix.
  assert.deepEqual(h, { word: "Disconnected", line: "Waiting for approval", notYet: true, approve: { kind: "approve", label: "Approve check", aria: "Approve check for Tool" } });
  assert.equal(h.fix, undefined, "no inline approve on the row");
  assert.notEqual(h.bad, true, "calm, not a fault");
  assert.equal(C.connMeta(waiting), "Waiting for approval");
  assert.deepEqual(C.actCommand(h.approve, "con_x"), ["connection.update", { connection: "con_x" }]);
  assert.deepEqual(C.actCommand({ kind: "test", label: "Test now", aria: "" }, "con_x"), ["connection.test", { connection: "con_x" }]);
  // Only a CLI's own probe: never a reader, an MCP server or a CLI only looked for; the member's or hub's is checked.
  assert.equal(C.waitingApproval({ ...waiting, backend: { type: "reader" } }), false);
  assert.equal(C.waitingApproval({ ...waiting, backend: { type: "mcp", server: "docs" } }), false);
  assert.equal(C.waitingApproval({ ...waiting, backend: { type: "cli", program: "deployctl", health_cmd: [] } }), false);
  assert.equal(C.waitingApproval({ ...waiting, reader: { ...waiting.reader, versions: [version({ kind: "member", member: MEM })] } }), false);
  assert.equal(C.waitingApproval({ ...waiting, reader: { ...waiting.reader, versions: [version({ kind: "hub" })] } }), false);
  assert.equal(C.waitingApproval({ ...waiting, state: { state: "ok" } }), false);
});

test("a connection's row line: what needs saying, else its summary, what it runs, or what it reads", () => {
  assert.equal(C.connMeta(conn({ state: { state: "broken" } })), "Broken");
  assert.equal(C.connMeta(conn({ summary: "Ships builds", backend: { type: "cli", program: "deployctl" } })), "Ships builds");
  assert.equal(C.connMeta(conn({ backend: { type: "mcp", server: "docs" } })), "MCP: docs");
  assert.equal(C.connMeta(conn({ declares: { reads: [{ what: "Issues" }, { what: "Comments" }] } })), "Reads issues, comments", "sentence case mid-sentence");
  assert.equal(C.connMeta(conn({ declares: { reads: [{ what: "Direct messages, mentions and channels" }] } })), "Reads direct messages, mentions and channels");
  assert.equal(C.connMeta(conn({ declares: { reads: [{ what: "GitHub issues" }, { what: "PRs" }, { what: "CI runs" }] } })), "Reads GitHub issues, PRs, CI runs", "names and acronyms keep their case");
  assert.equal(C.connMeta(conn()), undefined);
});

test("when to use: one line however it is typed or pasted, trimmed, and counted as the record counts", () => {
  assert.equal(C.USE_WHEN_MAX, 500);
  // Line breaks of every kind, and the spaces around them, are one space; spaces typed between words stay.
  assert.equal(C.cleanUseWhen("Pick it\nfor staging"), "Pick it for staging");
  assert.equal(C.cleanUseWhen("a\u2028b\u2029c\u0085d"), "a b c d");
  assert.equal(C.cleanUseWhen("first  \n   second"), "first second");
  assert.equal(C.cleanUseWhen("a\r\n\r\nb\rc\n\nd"), "a b c d");
  assert.equal(C.cleanUseWhen("a\tb"), "a b", "a tab is a control character to the record");
  assert.equal(C.cleanUseWhen("two  spaces stay "), "two  spaces stay ", "typing is never trimmed under the caret");
  // Everything else the record refuses (`is_unsafe`): Office's soft breaks fold to a space; what shows as nothing goes.
  assert.equal(C.cleanUseWhen("a\u000bb"), "a b", "vertical tab");
  assert.equal(C.cleanUseWhen("a\u000cb"), "a b", "form feed");
  assert.equal(C.cleanUseWhen("zero\u200bwidth"), "zerowidth", "zero-width space");
  assert.equal(C.cleanUseWhen("soft\u00adhyphen"), "softhyphen", "soft hyphen");
  assert.equal(C.cleanUseWhen("\u200fRight to left\u061c"), "Right to left", "RLM and ALM");
  assert.equal(C.cleanUseWhen("\u202eflipped\u202c \u2066isolated\u2069"), "flipped isolated", "bidi overrides and isolates");
  assert.equal(C.cleanUseWhen("⚠\ufe0f Careful"), "⚠ Careful", "an emoji's variation selector");
  assert.equal(C.cleanUseWhen("\u{1F469}\u200d\u{1F4BB} on call"), "\u{1F469}\u{1F4BB} on call", "an emoji's zero-width joiner");
  assert.equal(C.cleanUseWhen("\ufeffBOM and\u0007 bell\u007f and \u0085next"), "BOM and bell and next");
  assert.equal(C.cleanUseWhen("tag\u{E0041}\u{E0042}s"), "tags", "tag characters that spell hidden text");
  assert.equal(C.cleanUseWhen("café   \u{1F680} שלום"), "café   \u{1F680} שלום", "what shows stays");
  assert.equal(C.useWhenLength("⚠\ufe0f"), 1, "counted as the record will keep it");
  assert.equal(C.useWhenValue("  \n Pick it \n "), "Pick it");
  assert.equal(C.useWhenValue(" \n\t \r\n"), "", "blank is empty: it clears them");
  assert.equal(C.useWhenLength("  abc \n"), 3);
  // Unicode scalar values (Rust's chars().count()), never UTF-16 units.
  const rocket = "\u{1F680}";
  assert.equal(rocket.repeat(10).length, 20);
  assert.equal(C.useWhenLength(rocket.repeat(10)), 10);
  assert.equal(C.useWhenLength(rocket.repeat(500)), 500);
  assert.equal(C.useWhenLength("x".repeat(500)), 500);
  assert.equal(C.useWhenLength("x".repeat(501)), 501);
  assert.equal(C.useWhenLength(` ${"x".repeat(500)}\n`), 500, "the trimmed words are counted");
  // The hub's refusals, said plainly: never the field's name, code or an id.
  assert.equal(C.useWhenRefusal("a connection's `use_when` is at most 500 characters"), "Keep it to 500 characters");
  assert.equal(C.useWhenRefusal("a connection's `use_when` is one line, with no control characters"), "Use plain text on one line");
  assert.equal(C.useWhenRefusal(`connection.update: no connection ${"con_01JQ7Z9X8Y6W5V4T3S2R1Q0P9N"}`), "Not saved");
  assert.equal(C.useWhenRefusal(""), "Not saved");
  // Another field's refusal (an update checks the stored connection again) is never said as these words' own.
  for (const other of ["a CLI's program is at most 120 characters", "a CLI's health probe is one word, with no spaces or control characters"]) {
    const said = C.useWhenRefusal(other);
    assert.ok(!["Keep it to 500 characters", "Use plain text on one line"].includes(said), `${other}: ${said}`);
  }
  // Its row's line is unchanged by it.
  assert.equal(C.connMeta(conn({ summary: "Ships builds", use_when: "Only for staging" })), "Ships builds");
});

/**
 * The record's `routine::is_unsafe`, read from its sources (a form these cannot read fails the test): Cc, `is_bidi`
 * (routine.rs) and `is_invisible`, which is `pill_proto::is_invisible` (sidebar_page.rs) with U+2028 and U+2029.
 */
function recordUnsafe() {
  const pill = resolve(here, "../../..");
  const routine = readFileSync(resolve(pill, "crates/record/src/reduce/routine.rs"), "utf8");
  const proto = readFileSync(resolve(pill, "crates/proto/src/sidebar_page.rs"), "utf8");
  assert.match(routine, /fn is_invisible\(c: char\) -> bool \{\s*pill_proto::is_invisible\(c\) \|\| matches!\(c, '\\u\{2028\}' \| '\\u\{2029\}'\)\s*\}/, "routine's is_invisible is the shared set and the separators");
  assert.match(routine, /pub\(crate\) fn is_unsafe\(c: char\) -> bool \{\s*c\.is_control\(\) \|\| is_bidi\(c\) \|\| is_invisible\(c\)\s*\}/, "is_unsafe is Cc, bidi and invisible");
  const ranges = (src, head) => {
    const m = src.match(head);
    assert.ok(m, `found: ${head}`);
    return m[1]
      .split("|")
      .filter((part) => part.trim())
      .map((part) => {
        const one = part.trim().match(/^'\\u\{([0-9a-fA-F]+)\}'(?:\.\.='\\u\{([0-9a-fA-F]+)\}')?$/);
        assert.ok(one, `read as a code point or a range: ${part.trim()}`);
        return [parseInt(one[1], 16), parseInt(one[2] ?? one[1], 16)];
      });
  };
  const sets = [
    ...ranges(routine, /fn is_bidi\(c: char\) -> bool \{\s*matches!\(c,([^)]*)\)/),
    ...ranges(proto, /pub fn is_invisible\(c: char\) -> bool \{\s*matches!\(\s*c,([^)]*)\)/),
    [0x2028, 0x2029],
  ];
  assert.ok(sets.length >= 30, `every range read (${sets.length})`);
  return (cp) => cp <= 0x1f || (cp >= 0x7f && cp <= 0x9f) || sets.some(([lo, hi]) => cp >= lo && cp <= hi);
}

test("when to use: every character the record refuses (`is_unsafe`) is gone or a space, and only those, U+0000..10FFFF", () => {
  const unsafe = recordUnsafe();
  const differ = [];
  for (let cp = 0; cp <= 0x10ffff && differ.length <= 16; cp++) {
    if (cp >= 0xd800 && cp <= 0xdfff) continue; // a Rust char is never a surrogate
    const ch = String.fromCodePoint(cp);
    if (unsafe(cp) !== (C.cleanUseWhen(`a${ch}b`) !== `a${ch}b`)) differ.push(cp.toString(16).padStart(4, "0"));
  }
  assert.deepEqual(differ, [], "code points the record refuses and cleanUseWhen keeps, or the other way");
  // The marks the record's set grew by: interlinear annotations, hieroglyph format controls, the prepended marks.
  assert.equal(C.cleanUseWhen("Inter\ufff9linear\ufffa note\ufffb"), "Interlinear note", "interlinear annotation marks");
  assert.equal(C.cleanUseWhen("Hiero\u{13430}glyph\u{1343F}"), "Hieroglyph", "hieroglyph format controls");
  assert.equal(C.cleanUseWhen("Ayah\u06dd 7 \u0600\u070f\u08e2\u{110BD}"), "Ayah 7 ", "prepended number marks");
});

test("Settings search finds Integrations' own words, and Integrations in a project's Project tab", () => {
  const words = (r) => r.map((f) => `${f.where} ${f.tab}: ${f.words}`);
  // Integrations Wave B (INTEGRATIONS_UNIFIED_SPEC 2): the area, Add custom plugin, each category and each built-in.
  assert.ok(words(F.findSettings("custom plugin", false)).includes("system Integrations: Add custom plugin"));
  assert.ok(words(F.findSettings("Everyday", false)).includes("system Integrations: Everyday & Personal"));
  assert.ok(words(F.findSettings("git", false)).includes("system Integrations: GitHub"));
  assert.ok(words(F.findSettings("Add integration with agent", true)).includes("project Project: Add integration with agent"));
  assert.ok(words(F.findSettings("Integrations", true)).includes("project Project: Integrations"));
  // Only words always on the tab: search would find nothing there to mark.
  for (const q of ["MCP", "Connections"]) assert.ok(!words(F.findSettings(q, false)).some((w) => w.startsWith("system Integrations")), q);
});

// ------------------------------------------------------------------ against a real hub

/** Connections of each backend and reach, a Git account, one machine revoked: what the pages below show. */
function world(app) {
  const nodes = rows(app.hub, "node").filter((n) => !n.revoked);
  const studio = nodes.find((n) => n.name === "Studio server") ?? nodes[0];
  const home = nodes.find((n) => n.id !== studio.id);
  assert.ok(studio && home, J(nodes));
  const [p1, p2] = app.world.projects;
  const pname = rows(app.hub, "project").find((p) => p.id === p1).name;
  const make = (args) => {
    const out = cmd(app.hub, "connection.make", { declares: { reads: [], things: [], events: [], does: [], needs: [] }, ...args });
    assert.equal(out.ok, true, J(out));
  };
  make({ name: "Deploy tool", runs_on: { on: "node", node: studio.id }, backend: { type: "cli", program: "deployctl", health_cmd: ["deployctl", "status"], skill: "deploying" }, summary: "Ships builds to staging", kind: "deploy", use_when: USE_WHEN });
  make({ name: "Docs server", runs_on: { on: "node", node: home.id }, backend: { type: "mcp", server: "docs", health_tool: "search" }, summary: "Searches the team docs" });
  make({ name: "Cobalt only", runs_on: { on: "kind", kind: "any" }, backend: { type: "cli", program: "cobaltctl" }, reach: { projects: { kind: "only", projects: [p1] }, threads: { kind: "none" } } });
  make({ name: "Elsewhere only", runs_on: { on: "kind", kind: "any" }, backend: { type: "cli", program: "otherctl" }, reach: { projects: { kind: "only", projects: [p2] }, threads: { kind: "none" } } });
  make({ name: "All but Cobalt", runs_on: { on: "kind", kind: "any" }, backend: { type: "mcp", server: "wiki" }, reach: { projects: { kind: "all" }, threads: { kind: "none" }, except: [p1] } });
  const git = cmd(app.hub, "git_account.add", { forge: "github", host: "github.com", login: "octo", sign_in: { kind: "cli", node: studio.id, program: "gh" } });
  assert.equal(git.ok, true, J(git));
  // The MCP server's machine is gone: the hub finds it broken.
  assert.equal(cmd(app.hub, "node.revoke", { node: home.id }).ok, true);
  const con = (name) => rows(app.hub, "connection").find((c) => c.name === name);
  return { studio, home, p1, pname, con };
}

/** A project of its own in a sealed compartment: nothing that reaches every project reaches it. */
function sealedProject(app) {
  assert.equal(cmd(app.hub, "compartment.create", { name: "Vault", sealed: true }).ok, true);
  const compartment = rows(app.hub, "compartment").find((c) => c.name === "Vault");
  const made = cmd(app.hub, "project.create", { name: "Vault work" });
  assert.equal(made.ok, true, J(made));
  const project = rows(app.hub, "project").find((p) => p.name === "Vault work");
  const moved = cmd(app.hub, "project.set_compartment", { project: project.id, compartment: compartment.id });
  assert.equal(moved.ok, true, J(moved));
  return project.id;
}

/** Every command the page sends, and each answer as it comes. */
const spy = `(() => { const p = __pill.the(); if (p.__spy) return true; const o = p.send.bind(p); p.__spy = true; window.__sent = []; window.__answers = []; p.send = (n, a, x) => { window.__sent.push([n, a]); const r = o(n, a, x); r?.answer?.then?.((ans) => window.__answers.push([n, a?.connection ?? null, !!ans?.ok]), () => window.__answers.push([n, a?.connection ?? null, false])); return r; }; return true; })()`;
const answered = (name, id) => `window.__answers.some(([n, c, ok]) => n === ${J(name)} && c === ${J(id)} && ok)`;
const USE_WHEN = "Default for staging deploys; skip for production.";
const AGO = /^\d+ (s|min|h|d) ago$/;
/**
 * Integrations' Connected tab (INTEGRATIONS_UNIFIED_SPEC 5.1; Direction C): the first tab while anything is connected,
 * shown by default; its panel is a table on a desktop, whose rows open by the name's button (`th > button.us-table-b`:
 * the icon, the name and any tier chip), and the kit's rows on a phone (`li > button.us-row`). It holds the state
 * words alone: a row's quick fix and its line live on the connection's page.
 */
const CONNECTED = `document.querySelector('.us-page #um-int-shelf[data-tab="connected"]')`;
/** A Connected row's own name: its `.um-int-name`, without its chip. */
const connName = `((b) => (b.querySelector('.um-int-name')?.textContent ?? '').trim())`;
/** The button that opens `name`'s page from the Connected section. */
const connRow = (name) => `[...(${CONNECTED}?.querySelectorAll('button.us-table-b, .us-rows > li > button.us-row') ?? [])].find((b) => ${connName}(b) === ${J(name)})`;
/** Every Connected row: its name, its key, its state word, what it runs on, and how many buttons it holds. */
const connRows = `[...(${CONNECTED}?.querySelectorAll('button.us-table-b, .us-rows > li > button.us-row') ?? [])].map((b) => { const tr = b.closest('tr'); const tds = tr ? [...tr.querySelectorAll(':scope > td')] : []; return { name: ${connName}(b), key: b.dataset.detailKey ?? '', state: (tr ? tr.querySelector('td.um-int-c-st')?.textContent : b.querySelector('.us-row-v')?.textContent)?.trim() ?? '', on: tr ? tr.querySelector('td.um-int-c-on')?.textContent.trim() ?? '' : '', fault: tr ? !!tr.querySelector('td.um-int-c-st')?.classList.contains('fault') : !!b.querySelector('.us-row-v.fault'), buttons: (tr ?? b.closest('li')).querySelectorAll('button').length }; })`;
/** The project page's Integrations section: a row by its name (the kit's `li > button.us-row`), its value and second line. */
const projRow = (within, name) => `[...${within}.querySelectorAll(':scope > .us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
const projRowsOf = (within) => `[...${within}.querySelectorAll(':scope > .us-rows > li')].map((li) => li.querySelector('.us-row-n')?.textContent.trim() ?? '')`;
/** Settings is a place (UNIFIED_SPEC 7.12, The place; R12): a page at its address, `#/settings/<area>/<path>`. */
const settingsAt = (area, ...path) => `__pill.go({ project: null, screen: { kind: "settings-page", area: ${J(area)}${path.length ? `, path: ${J(path)}` : ""} } })`;
async function openSettings(app, area, ...path) {
  await app.run(settingsAt(area, ...path));
  await app.until(`!!document.querySelector('.us-page #us-t')`, 15_000);
}
/** An integration's page is a ledger (7.12, A page is a ledger): its section "Integration" holds its state and facts as rows. */
const SEC = `document.querySelector('.us-page .us-sec[data-sec-name="Integration"]')`;
/** Each row of that section by its name: its value, else its second line (the health check's command); State apart. */
const factsOf = `Object.fromEntries([...${SEC}.querySelectorAll(':scope > .us-rows > li')].map((li) => [li.querySelector('.us-row-n')?.textContent.trim() ?? '', (li.querySelector('.us-row-v')?.textContent ?? li.querySelector('.us-row-s')?.textContent ?? '').trim()]).filter(([k]) => k && k !== 'Status'))`;
/** A row of that section by its name. */
const factRow = (k) => `[...${SEC}.querySelectorAll(':scope > .us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === ${J(k)})`;
/** The state row: its word, its line, whether the word is in the fault colour, and whether the line is (`red`: never). */
const stateOf = `(() => { const li = ${factRow("Status")}; const s = li?.querySelector('.us-row-s'); return { word: li?.querySelector('.us-row-v')?.textContent.trim() ?? '', line: s?.textContent.trim() ?? '', fault: !!li?.querySelector('.us-row-v')?.classList.contains('fault'), red: !!s?.classList.contains('fault') }; })()`;
/** The buttons of the section "Integration": Test now, Try now or Approve check, whichever its state offers. */
const secButtons = `[...${SEC}.querySelectorAll('button')].map((b) => b.textContent.trim())`;
/** Up to Integrations: the crumb in the page's trail. */
const BACK = `[...document.querySelectorAll('.us-page .u-bar .u-cr-a')].find((e) => e.textContent.trim() === 'Integrations')`;
const button = (within, words) => `[...${within}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${J(words)})`;
const title = `document.querySelector('.us-page #us-t')?.textContent`;
/** Everything readable under `sel`: its text and its labels. */
const readable = (sel) => `(() => { const out = []; for (const r of document.querySelectorAll(${J(sel)})) { out.push(r.innerText); for (const e of r.querySelectorAll('[aria-label], [title], [placeholder], [alt]')) for (const a of ['aria-label', 'title', 'placeholder', 'alt']) if (e.getAttribute(a)) out.push(e.getAttribute(a)); } return out.join('\\n'); })()`;
const hygiene = (text) => {
  const out = [];
  if (text.includes("\u00b7")) out.push("a mid-dot");
  const id = text.match(RAW);
  if (id) out.push(`a raw id: ${id[0]}`);
  return out;
};
/** Anything wider than the window under `sel`, or the page scrolling sideways. What a sideways strip holds ([data-scroll-x], the tabs) scrolls in it on purpose: the strip itself must fit. */
const overflow = (sel) => `(() => { const w = document.documentElement.clientWidth; const out = []; if (document.scrollingElement.scrollWidth > w + 1) out.push('page ' + document.scrollingElement.scrollWidth + ' > ' + w); for (const e of document.querySelectorAll(${J(sel)} + ' *')) { if (e.parentElement?.closest('[data-scroll-x]')) continue; const r = e.getBoundingClientRect(); if (r.width && r.right > w + 1) out.push((e.className || e.tagName) + ' ' + Math.round(r.right) + ' > ' + w); } return out.slice(0, 5); })()`;

test("Settings > Integrations: a CLI, an MCP server and a reader, each page's facts by backend, Test again and Try now answered by the hub, and nothing to test on a reader", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const w = world(app);
    assert.ok(await settle(() => w.con("Docs server")?.state?.state === "broken"), J(w.con("Docs server")));
    await app.run(spy);
    await openSettings(app, "integrations");
    await app.until(`${title} === 'Integrations' && !!${CONNECTED}`, 15_000);
    // The first page (Direction C): the search and Add custom plugin side by side, then the tabs, Connected first and
    // shown, then the eight categories; no sections of the old page.
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.us-page .us-col .us-sec')].map((s) => s.dataset.secName)`), []);
    assert.ok(await app.run(`!!${button(`document.querySelector('.us-page .um-int-top')`, "Add custom plugin")}`));
    const tabs = await app.run(`[...document.querySelectorAll('.us-page .um-int-tabs [role=tab]')].map((t) => [t.querySelector('.um-int-tab-t')?.textContent, t.getAttribute('aria-selected')])`);
    assert.deepEqual(tabs[0], ["Added", "true"], JSON.stringify(tabs));
    assert.equal(tabs.length, 9, "Added and the eight categories");
    // Every custom connection says Custom beside its name.
    assert.ok(await app.run(`[...${CONNECTED}.querySelectorAll('button.us-table-b, .us-rows > li > button.us-row')].filter((b) => b.dataset.detailKey?.startsWith('con:')).every((b) => b.querySelector('.um-int-tier-custom')?.textContent.trim() === 'Custom')`), "Custom on each custom connection");
    assert.ok(!(await app.run(`!!${button("document.querySelector('.us-page')", "Add a custom plugin with agent")}`)), "the old words");

    step("each custom connection's row in Connected: its health word, where it runs by name, and nothing to press but its name");
    await app.until(`!!${connRow("Docs server")} && !!${connRow("Deploy tool")} && !!${connRow("Cliq")}`, 15_000);
    const listed = (await app.run(connRows)).filter((l) => l.key.startsWith("con:"));
    for (const l of listed) {
      assert.ok(["Connected", "Needs attention", "Disconnected"].includes(l.state), J(l));
      assert.match(l.key, /^con:con_/, "the row keeps its detail key");
      // The table holds state words alone (5.1): a row's quick fix lives on its page.
      assert.equal(l.buttons, 1, `${l.name}: a button beside its name ${J(l)}`);
    }
    const by = (name) => listed.find((l) => l.name === name);
    assert.equal(by("Docs server").state, "Needs attention");
    // The member's own probe: no machine here answers checks, so it stays in test.
    assert.deepEqual([by("Deploy tool").state, by("Deploy tool").on], ["Disconnected", w.studio.name]);
    assert.equal(by("Cliq").state, "Disconnected");
    for (const n of ["Cobalt only", "Elsewhere only", "All but Cobalt"]) assert.ok(by(n), `${n}: every custom connection is listed, whatever it reaches ${J(listed)}`);
    // What needs the member comes first (5.1): every row in a fault before every row that is not.
    assert.equal(by("Docs server").fault, true);
    const all = await app.run(connRows);
    assert.ok(all.findIndex((l) => !l.fault) < 0 || all.slice(all.findIndex((l) => !l.fault)).every((l) => !l.fault), `a fault under a calm row ${J(all)}`);
    assert.deepEqual(hygiene(await app.run(readable(".us-page"))), []);

    step("the CLI's page: its type, program, skill, health check, machine by name, summary and category");
    await app.run(`${connRow("Deploy tool")}.click()`);
    await app.until(`${title} === 'Deploy tool' && !!${SEC}`);
    const cli = await app.run(factsOf);
    // m7 (#26009): a tool from before integrations says it is reached from its own machine alone.
    assert.deepEqual(cli, { Type: "CLI", Program: "deployctl", Skill: "deploying", "Health check": "deployctl status", "Runs on": w.studio.name, "Remote access": "Host machine only", "Last checked": "Not yet", Category: "deploy" });
    assert.deepEqual(await app.run(stateOf), { word: "Disconnected", line: "In test", fault: false, red: false });
    // What it is for: the page's one sentence before its sections (7.12, A page is a ledger), not a fact among the rows.
    assert.equal(await app.run(`document.querySelector('.us-page .us-col > .us-lead')?.textContent`), "Ships builds to staging");
    const pageText = await app.run(`document.querySelector('.us-page .us-col').innerText`);
    assert.match(pageText, /Used by/, "Used by stays");
    // Removing it is the page's last thing, "Remove {name}" (7.12, Integrations).
    assert.match(pageText, /Remove Deploy tool/, "Danger stays");
    step("Test again on its page: connection.test, answered");
    assert.deepEqual(await app.run(secButtons), ["Test again"]);
    await app.run(`${button(SEC, "Test again")}.click()`);
    await app.until(answered("connection.test", w.con("Deploy tool").id));
    assert.deepEqual(hygiene(await app.run(readable(".us-page"))), []);

    step("the MCP server's page: its server, health tool, machine, when it was last checked, and Try now beside what is wrong");
    await app.run(`${BACK}.click()`);
    await app.until(`!!${connRow("Docs server")}`);
    await app.run(`${connRow("Docs server")}.click()`);
    await app.until(`${title} === 'Docs server' && !!${SEC}`);
    step("Try now on the broken MCP server's page: connection.test answered, the hub tests it again and finds it broken again");
    const rev = Number(w.con("Docs server").rev);
    await app.run(`${button(SEC, "Try now")}.click()`);
    await app.until(answered("connection.test", w.con("Docs server").id));
    assert.ok(await settle(() => Number(w.con("Docs server").rev) > rev && w.con("Docs server").state.state === "broken"), J(w.con("Docs server")));
    // It read Broken before the press too, so the word alone does not say the page holds what the test wrote: a row that
    // came in later would draw its facts' values again under the tick below.
    const tested = w.con("Docs server");
    const pageRev = `Number(__pill.the().row('connection', ${J(tested.id)})?.rev ?? 0)`;
    await app.until(`${pageRev} >= ${Number(tested.rev)}`);
    await app.until(`${stateOf}.word === 'Needs attention'`);
    const mcp = await app.run(factsOf);
    assert.deepEqual([mcp.Type, mcp.Server, mcp["Health tool"], mcp["Runs on"], mcp.Summary], ["MCP", "docs", "search", w.home.name, undefined]);
    assert.equal(await app.run(`document.querySelector('.us-page .us-col > .us-lead')?.textContent`), "Searches the team docs");
    assert.match(mcp["Last checked"], AGO, "a fresh check counts in seconds, never 'now ago'");
    step("the clock ticks Last checked alone: the other facts' nodes stay the same nodes");
    await app.run(`(window.__server = ${factRow("Server")}, window.__serverDd = window.__server.querySelector('.us-row-v'), window.__checked = ${factRow("Last checked")}.querySelector('.us-row-v').textContent, window.__rev = ${pageRev}, true)`);
    await sleep(1300);
    await app.until(`${factRow("Last checked")}.querySelector('.us-row-v').textContent !== window.__checked`, 5_000);
    const ticked = await app.run(`(() => { const li = ${factRow("Server")}; return { rev: ${pageRev} - window.__rev, attached: window.__server.isConnected, row: li === window.__server, value: li?.querySelector('.us-row-v') === window.__serverDd }; })()`);
    assert.equal(ticked.rev, 0, `the connection's row was written again during the tick, so this says nothing of the tick ${J(ticked)}`);
    assert.equal(ticked.attached, true, `the Server row taken off the page by the tick ${J(ticked)}`);
    assert.equal(ticked.row, true, `the Server row rebuilt by the tick ${J(ticked)}`);
    assert.equal(ticked.value, true, `the Server row's value rebuilt by the tick ${J(ticked)}`);
    // What is wrong: the state row's second line, in the fault colour (never calm).
    assert.deepEqual(await app.run(stateOf), { word: "Needs attention", line: "Its machine was removed", fault: true, red: false });
    assert.deepEqual(await app.run(secButtons), ["Try now"]);
    assert.deepEqual(hygiene(await app.run(readable(".us-page"))), []);

    step("back on the list, the broken one still says so");
    await app.run(`${BACK}.click()`);
    await app.until(`!!${connRow("Docs server")}`);
    assert.equal((await app.run(connRows)).find((l) => l.name === "Docs server")?.state, "Needs attention");

    step("a reader's page: what it reads and its routines, and nothing to test");
    await app.until(`!!${connRow("Cliq")}`);
    await app.run(`${connRow("Cliq")}.click()`);
    await app.until(`${title} === 'Cliq' && !!${SEC}`);
    const reader = await app.run(factsOf);
    assert.equal(reader.Type, "Reader");
    assert.match(reader.Reads, /\S/);
    assert.equal(reader.Routines, "No routine");
    assert.ok(!("Last read" in reader) && !("Last checked" in reader), J(reader));
    assert.deepEqual(await app.run(secButtons), [], "a reader's page offers no test");
    assert.ok(!(await app.run(`window.__sent.some(([n, a]) => n === 'connection.sign_in')`)), "nothing sends a sign-in");
    assert.deepEqual(hygiene(await app.run(readable(".us-page"))), []);
  } finally {
    await app.close();
  }
});

/** Typing into a field as a member does: its value, then the input event the page listens for. */
const typeInto = (sel, text) => `(() => { const t = document.querySelector(${J(sel)}); t.focus(); t.value = ${J(text)}; t.setSelectionRange(t.value.length, t.value.length); t.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'insertFromPaste' })); return t.value; })()`;
/** A key pressed in a field; whether the page kept it from doing what it does. */
const press = (sel, key, mods = {}) => `(() => { const e = new KeyboardEvent('keydown', { key: ${J(key)}, bubbles: true, cancelable: true, ...${J(mods)} }); document.querySelector(${J(sel)}).dispatchEvent(e); return e.defaultPrevented; })()`;
/**
 * The client's view of one connection as a thread's CLI probe waiting for approval. The record asks every such probe of
 * the member now and writes it as theirs, so only a record from before that holds one; the page must still guard it.
 */
const asThreadProbe = (name) => `(() => { const p = __pill.the(); if (p.__probe) return true; p.__probe = true; const fake = (r) => r && r.name === ${J(name)} ? { ...r, state: { state: 'test' }, reader: { ...r.reader, versions: [...r.reader.versions.slice(0, -1), { ...r.reader.versions.at(-1), by: { kind: 'thread', thread: ${J(THR)} } }] } } : r; const row = p.row.bind(p), watch = p.watchRow.bind(p); p.row = (k, key) => (k === 'connection' ? fake(row(k, key)) : row(k, key)); p.watchRow = (k, key, fn) => watch(k, key, k === 'connection' ? (r, ...x) => fn(fake(r), ...x) : fn); return true; })()`;

test("a connection's When to use: edited on its page, Reset, Save as words alone, kept, cleared, one line, at most 500 characters, and never while a thread's check waits for approval", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const w = world(app);
    const probe = cmd(app.hub, "connection.make", { name: "Probe tool", runs_on: { on: "node", node: w.studio.id }, backend: { type: "cli", program: "probectl", health_cmd: ["probectl", "status"] }, use_when: "Only when asked.", declares: { reads: [], things: [], events: [], does: [], needs: [] } });
    assert.equal(probe.ok, true, J(probe));
    await app.run(spy);
    await app.run(asThreadProbe("Probe tool"));
    await openSettings(app, "integrations");
    await app.until(`${title} === 'Integrations' && !!${CONNECTED}`, 15_000);
    await app.until(`!!${connRow("Deploy tool")} && !!${connRow("Probe tool")}`, 15_000);
    const open = async (name) => {
      await app.run(`${connRow(name)}.click()`);
      await app.until(`${title} === ${J(name)} && !!document.querySelector('.us-page .dsu textarea')`);
    };
    const back = async () => {
      await app.run(`${BACK}.click()`);
      await app.until(`!!${connRow("Deploy tool")}`);
    };
    const TA = ".us-page .dsu textarea";
    const field = `document.querySelector(${J(TA)})`;
    const bar = `document.querySelector('.us-page .dsu .dsv')`;
    const save = `${button("document.querySelector('.us-page .dsu')", "Save")}`;
    const sentFor = (id) => `window.__sent.filter(([n, a]) => n === 'connection.update' && a?.connection === ${J(id)}).map(([, a]) => a)`;
    const id = w.con("Deploy tool").id;

    step("its page: When to use between the summary and Access, holding what was proposed, nothing to save");
    await open("Deploy tool");
    // The page's column: its summary, the section "Integration", When to use, Access, then Remove alone at the end.
    const order = await app.run(`[...document.querySelectorAll('.us-page .us-col > *')].map((e) => e.matches('.us-lead') ? 'lead' : e.matches('.dsu') ? 'dsu' : e.matches('.us-sec') ? 'integration' : e.matches('.dsa') ? 'dsa' : e.matches('.us-danger') ? 'remove' : '?')`);
    assert.deepEqual(order, ["lead", "integration", "dsu", "dsa", "remove"]);
    // A custom connection is the member's own: Custom beside its title in the bar, the title's own words unchanged.
    assert.equal(await app.run(`document.querySelector('.us-page .u-bar-who > .u-bar-end .um-int-tier-custom')?.textContent.trim() ?? ''`), "Custom");
    assert.equal(await app.run(`document.querySelector('.us-page .dsu h2').textContent`), "When to use");
    assert.equal(await app.run(`${field}.value`), USE_WHEN);
    assert.deepEqual(await app.run(`[${field}.getAttribute('aria-label'), ${field}.getAttribute('placeholder'), ${field}.getAttribute('rows'), ${field}.disabled]`), ["When to use", "Example: Use for staging checks; skip production.", "2", false]);
    assert.ok(!("When to use" in (await app.run(factsOf))), "never twice: not among the facts");
    assert.equal(await app.run(`!!${bar}`), false, "clean: no Save bar");
    assert.equal(await app.run(`!!document.querySelector('.us-page .dsu .uwc')`), false, "short words: no count");
    assert.deepEqual(hygiene(await app.run(readable(".us-page"))), []);

    step("an edit shows Reset and Save; Reset puts the saved words back");
    await app.run(typeInto(TA, "Default for staging deploys only."));
    await app.until(`!!${bar}`);
    await app.run(`${button("document.querySelector('.us-page .dsu')", "Reset")}.click()`);
    await app.until(`!${bar}`);
    assert.equal(await app.run(`${field}.value`), USE_WHEN);

    step("Save sends its words alone, the hub keeps them, and the state is as it was");
    const before = w.con("Deploy tool");
    const NEXT = "Use for staging; for production pick the release tool.";
    await app.run(typeInto(TA, `  ${NEXT} `));
    await app.until(`!!${save} && !${save}.disabled`);
    await app.run(`${save}.click()`);
    await app.until(answered("connection.update", id));
    assert.deepEqual(await app.run(sentFor(id)), [{ connection: id, use_when: NEXT }], "its words alone, trimmed, with no expect");
    assert.ok(await settle(() => w.con("Deploy tool").use_when === NEXT), J(w.con("Deploy tool")));
    const after = w.con("Deploy tool");
    assert.equal(after.state.state, before.state.state, "never a worse state for its words");
    assert.deepEqual(after.backend, before.backend);
    await app.until(`!${bar} && ${field}.value === ${J(NEXT)}`);
    step("kept: back to the list and in again");
    await back();
    await open("Deploy tool");
    assert.equal(await app.run(`${field}.value`), NEXT);

    step("pasted lines are one line; Enter never breaks it; Cmd+Enter saves, and the hub takes it");
    const PASTED = "Pick it for staging. Skip it   for production and hotfixes.";
    assert.equal(await app.run(typeInto(TA, "Pick it for staging.\n\nSkip it   for production\r\nand hotfixes.")), PASTED);
    assert.equal(await app.run(press(TA, "Enter")), true, "Enter is kept from breaking the line");
    assert.equal(await app.run(`${field}.value`), PASTED);
    assert.equal(await app.run(`${sentFor(id)}.length`), 1, "Enter alone never saves");
    assert.equal(await app.run(press(TA, "Enter", { metaKey: true })), true);
    await app.until(`${sentFor(id)}.length === 2`);
    assert.deepEqual((await app.run(sentFor(id))).at(-1), { connection: id, use_when: PASTED });
    assert.ok(await settle(() => w.con("Deploy tool").use_when === PASTED), J(w.con("Deploy tool")));
    await app.until(`!${bar}`);

    step("past 400 characters a count shows; past 500 it is in the fault colour and Save is off; back to 500, on again");
    const rocket = "\u{1F680}";
    await app.run(typeInto(TA, "x".repeat(400)));
    await app.until(`!!${bar}`);
    assert.equal(await app.run(`!!document.querySelector('.us-page .dsu .uwc')`), false, "400 is quiet");
    await app.run(typeInto(TA, rocket.repeat(501)));
    await app.until(`document.querySelector('.us-page .dsu .uwc')?.textContent === '501 / 500'`);
    assert.equal(await app.run(`document.querySelector('.us-page .dsu .uwc').classList.contains('over')`), true);
    assert.equal(await app.run(`${save}.disabled`), true, "too long: Save is off");
    assert.equal(await app.run(press(TA, "Enter", { ctrlKey: true })), true);
    assert.match(await app.run(`${field}.getAttribute('aria-describedby') ?? ''`), /uwc/, "the count is read with the field");
    await app.run(typeInto(TA, rocket.repeat(500)));
    await app.until(`document.querySelector('.us-page .dsu .uwc')?.textContent === '500 / 500' && !${save}.disabled`);
    assert.equal(await app.run(`document.querySelector('.us-page .dsu .uwc').classList.contains('over')`), false);
    assert.equal(await app.run(`${sentFor(id)}.length`), 2, "nothing sent while too long");
    await app.run(`${save}.click()`);
    await app.until(`${sentFor(id)}.length === 3`);
    assert.ok(await settle(() => w.con("Deploy tool").use_when === rocket.repeat(500)), "500 emoji are 500 characters to the hub too");
    await app.until(`!${bar}`);
    step("saved and left, the count goes: the idle card stays quiet");
    await app.run(`${field}.blur()`);
    await app.until(`!document.querySelector('.us-page .dsu .uwc')`);
    await app.run(`${field}.focus()`);
    await app.until(`document.querySelector('.us-page .dsu .uwc')?.textContent === '500 / 500'`);
    await app.run(`${field}.blur()`);

    step("cleared: blank words are sent empty, and the hub keeps none");
    await app.run(typeInto(TA, "   "));
    await app.until(`!!${save} && !${save}.disabled`);
    await app.run(`${save}.click()`);
    await app.until(`${sentFor(id)}.length === 4`);
    assert.deepEqual((await app.run(sentFor(id))).at(-1), { connection: id, use_when: "" });
    assert.ok(await settle(() => w.con("Deploy tool").use_when == null), J(w.con("Deploy tool")));
    await app.until(`!${bar} && ${field}.value === ''`);
    assert.equal(w.con("Deploy tool").state.state, before.state.state);
    assert.deepEqual(hygiene(await app.run(readable(".us-page"))), []);

    step("a thread's check waiting for approval: its words readable, the field off, one calm line, and nothing sent");
    await back();
    await open("Probe tool");
    const pid = w.con("Probe tool").id;
    assert.ok(await app.run(`!!${button(SEC, "Approve check")}`), "Approve check stands");
    assert.deepEqual(await app.run(`[${field}.disabled, ${field}.value]`), [true, "Only when asked."]);
    assert.equal(await app.run(`getComputedStyle(${field}).opacity`), "1", "locked words stay legible");
    assert.equal(await app.run(`document.querySelector('.us-page .dsu .uwn')?.textContent`), "Approve the health check before editing.");
    assert.match(await app.run(`${field}.getAttribute('aria-describedby') ?? ''`), /uwn/);
    await app.run(typeInto(TA, "Use it for everything."));
    await app.run(press(TA, "Enter", { metaKey: true }));
    await sleep(500);
    assert.equal(await app.run(`!!${bar}`), false, "no Save while it waits");
    assert.deepEqual(await app.run(sentFor(pid)), [], "never approved by saving its words");
    assert.equal(w.con("Probe tool").use_when, "Only when asked.");
    assert.deepEqual(hygiene(await app.run(readable(".us-page"))), []);
  } finally {
    await app.close();
  }
});

/** The next `connection.update` held until `__release()`, then sent to the hub as it was. */
const holdNext = `(() => { const p = __pill.the(); if (!p.__held) { p.__held = true; const o = p.send.bind(p); p.send = (n, a, x) => { if (n === 'connection.update' && window.__refuseNext) { window.__refuseNext = false; window.__sent.push([n, a]); return { answer: Promise.resolve({ ok: false, reason: window.__refusal, rejected: { why: 'invalid' } }) }; } if (n !== 'connection.update' || !window.__holdNext) return o(n, a, x); window.__holdNext = false; let go; const gate = new Promise((r) => (go = r)); window.__release = () => go(); return { answer: gate.then(() => o(n, a, x).answer) }; }; } window.__holdNext = true; return true; })()`;
/** The next `connection.update` answered as the hub refuses it, with its own words, and never sent. */
const refuseNext = (reason) => `(() => { window.__refuseNext = true; window.__refusal = ${J(reason)}; return true; })()`;
/** A paste into a field's middle: its words, the caret at `at`, then the pasted text there. */
const pasteAt = (sel, before, at, text) => `(() => { const t = document.querySelector(${J(sel)}); t.focus(); const v = ${J(before)}; t.value = v.slice(0, ${at}) + ${J(text)} + v.slice(${at}); const c = ${at} + ${J(text)}.length; t.setSelectionRange(c, c); t.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'insertFromPaste' })); return [t.value, t.selectionStart]; })()`;

test("When to use while the hub answers: words typed meanwhile stay, a refusal keeps the edit and says why, and a paste keeps the caret", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const w = world(app);
    await app.run(spy);
    await app.run(holdNext);
    await app.run(`window.__holdNext = false`);
    await openSettings(app, "integrations");
    await app.until(`!!${connRow("Deploy tool")}`, 15_000);
    await app.run(`${connRow("Deploy tool")}.click()`);
    await app.until(`${title} === 'Deploy tool' && !!document.querySelector('.us-page .dsu textarea')`);
    const TA = ".us-page .dsu textarea";
    const field = `document.querySelector(${J(TA)})`;
    const bar = `document.querySelector('.us-page .dsu .dsv')`;
    const save = `${button("document.querySelector('.us-page .dsu')", "Save")}`;
    const id = w.con("Deploy tool").id;
    const sentFor = `window.__sent.filter(([n, a]) => n === 'connection.update' && a?.connection === ${J(id)}).map(([, a]) => a)`;

    step("saved, and typed on while the hub has not answered: the newer words and the bar stay");
    await app.run(holdNext);
    await app.run(typeInto(TA, "Use for staging"));
    await app.run(press(TA, "Enter", { metaKey: true }));
    await app.until(`!!window.__release && ${save}.disabled`);
    assert.equal(await app.run(`${field}.disabled`), false, "still editable while it saves");
    await app.run(typeInto(TA, "Use for staging; never for production"));
    await app.run(`window.__release()`);
    await app.until(answered("connection.update", id));
    assert.deepEqual(await app.run(sentFor), [{ connection: id, use_when: "Use for staging" }]);
    assert.ok(await settle(() => w.con("Deploy tool").use_when === "Use for staging"), J(w.con("Deploy tool")));
    await sleep(300);
    assert.equal(await app.run(`${field}.value`), "Use for staging; never for production", "the words typed meanwhile");
    assert.equal(await app.run(`!!${bar} && !${save}.disabled`), true, "still unsaved, and Save is there for them");

    step("refused by the hub: said plainly where it is saved, the edit and the bar kept, the record as it was");
    await app.run(refuseNext("a connection's `use_when` is one line, with no control characters"));
    await app.run(`${save}.click()`);
    await app.until(`document.querySelector('.us-page .dsu [role="alert"]')?.textContent === 'Use plain text on one line'`);
    assert.equal(await app.run(`${field}.value`), "Use for staging; never for production");
    assert.equal(await app.run(`!!${bar} && !${save}.disabled`), true);
    assert.equal((await app.run(sentFor)).length, 2);
    assert.equal(w.con("Deploy tool").use_when, "Use for staging", "nothing changed on the hub");
    assert.deepEqual(hygiene(await app.run(readable(".us-page"))), []);
    step("typing again clears why");
    await app.run(typeInto(TA, "Use for staging; never for production."));
    await app.until(`!document.querySelector('.us-page .dsu [role="alert"]')`);

    step("a line break pasted mid-text: one space where it was, the caret right after what was pasted");
    assert.deepEqual(await app.run(pasteAt(TA, "x  y", 3, "\na")), ["x ay", 3]);
    assert.equal(await app.run(`${field}.value.slice(${field}.selectionStart)`), "y");
  } finally {
    await app.close();
  }
});

test("a project's page: its sections, Memory's ask, Integrations, then Pause, Stop and Archive; what reaches it opening by name; All integrations, or None; a project brief", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const w = world(app);
    assert.ok(await settle(() => w.con("Docs server")?.state?.state === "broken"), J(w.con("Docs server")));
    // A project's settings are one page in Settings, `#/settings/projects/<project>` (7.12, Projects; Settings 13): the
    // shipped `#/p/<project>/settings/<tab>` address leads there, so it is opened that way.
    const go = (project, part) => app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "settings", part: ${J(part)} } })`);
    await go(w.p1, "Project");
    await app.until(`location.hash === ${J(`#/settings/projects/${w.p1}`)} && !!document.querySelector('.main .pjp .pji')`, 15_000);
    // One page, no tabs: its name in the bar, then its sections, "Places for {project}" among them.
    assert.equal(await app.run(`document.querySelector('.main .pjp .u-bar-t').textContent`), w.pname);
    assert.equal(await app.run(`!!document.querySelector('.main .psn')`), false, "no tabs");
    const PJI = `document.querySelector('.main .pji')`;
    const SEC = PJI;
    assert.equal(await app.run(`${SEC}.querySelector('#ps-int').textContent`), "Integrations");
    // The section's one action (spec 2): Add integration with agent at its head; every integration is its last row.
    assert.deepEqual(await app.run(`[...${SEC}.querySelectorAll('.us-sec-h button')].map((b) => b.textContent.trim())`), ["Add integration with agent"]);

    step("the page's order: the project's sections, Memory, Integrations, Places, then Pause, Stop and Archive last");
    const order = `[...document.querySelectorAll('.main .pjp .pjc > section')].map((e) => e.classList.contains('pji') ? 'integrations' : e.classList.contains('pjlife') ? 'life' : e.querySelector(':scope > h2')?.textContent.trim() ?? '?')`;
    const sections = await app.run(order);
    assert.equal(sections[0], "Project", J(sections));
    assert.ok(sections.indexOf("Memory") >= 0 && sections.indexOf("Memory") < sections.indexOf("integrations"), J(sections));
    assert.ok(sections.indexOf(`Places for ${w.pname}`) > sections.indexOf("integrations"), J(sections));
    assert.equal(sections.at(-1), "life", J(sections));
    assert.ok(await app.run(`!!${button("document.querySelector('.main .pjlife')", "Pause")} && !!${button("document.querySelector('.main .pjlife')", "Archive")}`), "Pause and Archive end the page");
    step("switching Memory off asks right under it, in Memory's section, above Integrations");
    const memory = `[...document.querySelectorAll('.main .pjp .pjc > section')].find((e) => e.querySelector(':scope > h2')?.textContent.trim() === 'Memory')`;
    await app.run(`${memory}.querySelector('.u-switch[aria-label="Memory"]').click()`);
    await app.until(`!!${memory}?.querySelector('.pjask')`, 15_000);
    assert.equal(await app.run(`!!(${memory}.compareDocumentPosition(${PJI}) & Node.DOCUMENT_POSITION_FOLLOWING)`), true, "the ask stands above Integrations");
    await app.run(`[...${memory}.querySelectorAll('.pjask button')].find((b) => b.textContent.trim() === 'Keep on').click()`);
    await app.until(`!${memory}.querySelector('.pjask')`, 15_000);

    step("what reaches the project, and nothing that reaches only another or leaves it out");
    await app.until(`!!${projRow(SEC, "Cobalt only")} && !!${projRow(SEC, "GitHub")}`, 15_000);
    const names = await app.run(projRowsOf(SEC));
    for (const n of ["GitHub", "Cobalt only", "Deploy tool", "Docs server"]) assert.ok(names.includes(n), `${n} in ${J(names)}`);
    // The Git account moved to GitHub's profile is shown once, as GitHub's row, never again as itself.
    assert.ok(!names.includes("octo on github.com"), `the migrated Git account shown twice: ${J(names)}`);
    assert.ok(!names.includes("Elsewhere only"), J(names));
    assert.ok(!names.includes("All but Cobalt"), `a project left out by except: ${J(names)}`);
    assert.ok(!names.includes("None"), J(names));
    assert.equal(names.at(-1), "All integrations", `every integration, the section's last row ${J(names)}`);
    // Each row: its health word at its end, and its line: what is wrong, else its summary.
    const value = (n) => `${projRow(SEC, n)}.querySelector('.us-row-v')?.textContent.trim()`;
    const line = (n) => `${projRow(SEC, n)}.querySelector('.us-row-s')?.textContent.trim()`;
    assert.equal(await app.run(value("Docs server")), "Needs attention");
    assert.equal(await app.run(line("Docs server")), "Its machine was removed");
    assert.equal(await app.run(`${projRow(SEC, "Docs server")}.querySelector('.us-row-v').classList.contains('fault')`), true, "Needs attention in the fault colour");
    assert.equal(await app.run(line("Deploy tool")), "In test", "why it is Disconnected, before what it is for");
    assert.equal(await app.run(value("GitHub")), "octo, standard", "how the project may use GitHub: its octo profile, standard");
    assert.deepEqual(hygiene(await app.run(readable(".main .pji"))), []);

    // Settings has no window to close (R12): back to the project's page by its address.
    const backToProject = async (project) => {
      await go(project, "Project");
      await app.until(`!!document.querySelector('.main .pjp .pji')`, 15_000);
    };
    step("a connection opens its page in Settings under its name, never its key");
    await app.run(`${projRow(SEC, "Cobalt only")}.querySelector('button.us-row').click()`);
    const con = w.con("Cobalt only");
    await app.until(`${title} === 'Cobalt only' && location.hash === ${J(`#/settings/integrations/${con.id}`)} && !!${factRow("Program")}`, 15_000);
    assert.equal((await app.run(factsOf)).Program, "cobaltctl");
    assert.doesNotMatch(await app.run(readable(".us-page .u-bar")), /con:|git:|con_|git_/);
    await backToProject(w.p1);

    step("the Git forge the same: GitHub's page, its octo profile among its Profiles");
    await app.run(`${projRow(SEC, "GitHub")}.querySelector('button.us-row').click()`);
    await app.until(`${title} === 'GitHub' && location.hash === '#/settings/integrations/github' && !!document.querySelector('.us-page .us-sec[data-sec-name="Profiles"]')`, 15_000);
    const profileNames = await app.run(`[...document.querySelectorAll('.us-page .us-sec[data-sec-name="Profiles"] .us-row-n')].map((n) => n.textContent.trim())`);
    assert.ok(profileNames.includes("octo"), `octo in GitHub's Profiles ${J(profileNames)}`);
    assert.doesNotMatch(await app.run(readable(".us-page .u-bar")), /con:|git:|con_|git_|icn_|ipf_/);
    await backToProject(w.p1);

    step("All integrations opens Settings on Integrations' first page");
    await app.run(`${projRow(SEC, "All integrations")}.querySelector('button.us-row').click()`);
    await app.until(`${title} === 'Integrations' && location.hash === '#/settings/integrations' && !!${CONNECTED}`, 15_000);

    step("a project in a sealed compartment: nothing reaches it, one row None that leads to Integrations (spec 2)");
    const vault = sealedProject(app);
    await go(vault, "Project");
    await app.until(`location.hash === ${J(`#/settings/projects/${vault}`)} && !!${projRow("document.querySelector('.main .pji')", "None")}`, 15_000);
    assert.deepEqual(await app.run(projRowsOf("document.querySelector('.main .pji')")), ["None"]);
    await app.run(`${projRow("document.querySelector('.main .pji')", "None")}.querySelector('button.us-row').click()`);
    await app.until(`${title} === 'Integrations' && location.hash === '#/settings/integrations' && !!${CONNECTED}`, 15_000);

    step("Add integration with agent: an unsent brief for this project, nothing made until Start");
    await go(w.p1, "Project");
    await app.until(`!!${projRow("document.querySelector('.main .pji')", "Cobalt only")}`, 15_000);
    const before = rows(app.hub, "thread").length;
    await app.run(`${button(SEC, "Add integration with agent")}.click()`);
    await app.until(`location.hash.endsWith('/new') && document.querySelector('.brc .brk')?.textContent === 'New integration'`, 15_000);
    const brief = await app.run(`__pill.briefs.get()`);
    assert.equal(brief.project, w.p1);
    assert.equal(brief.title, "Add an integration");
    assert.deepEqual(brief.facts, [["Scope", w.pname]]);
    assert.equal(brief.prompt, "Which tool or service should agents connect to, and what should they use it for?");
    assert.doesNotMatch(brief.instruction, /prj_|con_|connection\.|connection_make|use_when|until it passes|·/);
    // Agents propose when to use it (and when to pick another tool) with the integration, in the member's words.
    assert.match(brief.instruction, /when agents should use it and when they should pick another tool instead/);
    await sleep(1000);
    assert.equal(rows(app.hub, "thread").length, before, "a thread made before Start");
  } finally {
    await app.close();
  }
});

for (const [width, height] of [[1440, 900], [834, 1194], [390, 844]]) {
  test(`integrations at ${width}: no mid-dot, raw id or sideways overflow, in Ink and Paper`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    try {
      const w = world(app);
      assert.ok(await settle(() => w.con("Docs server")?.state?.state === "broken"));
      for (const mode of ["ink", "paper"]) {
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
        await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
        const problems = [];
        const check = async (where, sel) => {
          for (const p of hygiene(await app.run(readable(sel)))) problems.push(`${mode} ${width} ${where}: ${p}`);
          for (const p of await app.run(overflow(sel))) problems.push(`${mode} ${width} ${where}: overflow ${p}`);
        };
        await app.run(`__pill.go({ project: ${J(w.p1)}, screen: { kind: "settings", part: "Project" } })`);
        await app.until(`location.hash.startsWith('#/settings/projects/') && !!${projRow("document.querySelector('.main .pji')", "Cobalt only")}`, 15_000);
        await check("project", ".main .pji");
        // Targets a finger can hit: each row and the add button at least 44px tall.
        const small = await app.run(`[...document.querySelectorAll('.main .pji button')].map((b) => b.getBoundingClientRect()).filter((r) => r.height && r.height < 44 && ${width <= 600}).length`);
        assert.equal(small, 0, `${mode} ${width}: a touch target under 44px`);
        await openSettings(app, "integrations");
        await app.until(`!!${connRow("Deploy tool")}`, 15_000);
        await check("list", ".us-page");
        // Each Connected row a finger can hit: the table's name buttons and the phone's rows at least 44px tall.
        const short = await app.run(`[...${CONNECTED}.querySelectorAll('button.us-table-b, button.us-row')].map((b) => b.getBoundingClientRect()).filter((r) => r.height && r.height < 44 && ${width <= 600}).length`);
        assert.equal(short, 0, `${mode} ${width}: a Connected row under 44px`);
        for (const name of ["Deploy tool", "Docs server"]) {
          await app.run(`${connRow(name)}.click()`);
          await app.until(`${title} === ${J(name)} && !!${SEC}`);
          await check(name, ".us-page");
          if (name === "Deploy tool") {
            // When to use with a long rule it takes (past 400, so its count shows, and Save on), Reset and Save showing:
            // as tall as its words (no line cut through, no scroll inside), never sideways, finger-sized.
            const LONG = "Default for staging deploys and preview builds; skip it for production releases, hotfixes and anything a person has not reviewed yet. ".repeat(3).trim();
            assert.ok(LONG.length > 400 && LONG.length <= 500, String(LONG.length));
            await app.run(typeInto(".us-page .dsu textarea", LONG));
            await app.until(`!!document.querySelector('.us-page .dsu .dsv') && !!document.querySelector('.us-page .dsu .uwc')`);
            await sleep(100);
            await check(`${name} When to use`, ".us-page");
            const field = await app.run(`(() => { const t = document.querySelector('.us-page .dsu textarea'); const r = t.getBoundingClientRect(); return { h: r.height, scroll: t.scrollWidth - t.clientWidth, sh: t.scrollHeight, ch: t.clientHeight, save: [...document.querySelectorAll('.us-page .dsu .dsv button')].find((b) => b.textContent.trim() === 'Save')?.disabled }; })()`);
            assert.equal(field.scroll, 0, `${mode} ${width}: When to use scrolls sideways`);
            assert.ok(field.sh <= field.ch + 1, `${mode} ${width}: When to use cuts its words (${field.sh} > ${field.ch})`);
            assert.ok(field.h >= 44, `${mode} ${width}: When to use is ${field.h}px tall`);
            assert.equal(field.save, false, `${mode} ${width}: a rule it takes can be saved`);
            if (width <= 600) {
              const short = await app.run(`[...document.querySelectorAll('.us-page .dsu .dsv button')].map((b) => b.getBoundingClientRect().height).filter((h) => h < 44)`);
              assert.deepEqual(short, [], `${mode} ${width}: Reset or Save under 44px`);
            }
            await app.run(`${button("document.querySelector('.us-page .dsu')", "Reset")}.click()`);
            await app.until(`!document.querySelector('.us-page .dsu .dsv')`);
          }
          await app.run(`${BACK}.click()`);
          await app.until(`!!${connRow("Deploy tool")}`);
        }
        // No window to close (R12): Settings is left by its address.
        assert.deepEqual(problems, []);
      }
    } finally {
      await app.close();
    }
  });
}

/** A finger at an iPad's width: touch on, and nothing that hovers (as the iPad without a trackpad). */
async function coarse(app, on) {
  await app.send("Emulation.setTouchEmulationEnabled", on ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Emulation.setEmulatedMedia", { features: on ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [] });
}

/** Each help mark on the page and the SaveBar's buttons: the box, the painted mark, and how far the mark takes a tap
 *  (probed as the layout lint does: the point 1px inside the 44px floor, each way from the centre, lands on it). */
const targets = `(() => {
  const hits = (t, x, y) => { const h = document.elementFromPoint(x, y); return !!h && (h === t || t.contains(h)); };
  const reach = (t) => {
    t.scrollIntoView({ block: 'center', inline: 'nearest' });
    const r = t.getBoundingClientRect(), x = r.left + r.width / 2, y = r.top + r.height / 2;
    // The painted mark and the box, each where it sits in its row (the page's scroll differs with the bar's height).
    const ic = t.querySelector('svg')?.getBoundingClientRect(), row = t.parentElement.getBoundingClientRect();
    return { name: t.getAttribute('aria-label') || t.textContent.trim(), w: r.width, h: r.height, at: [Math.round(r.left - row.left), Math.round(r.top - row.top), Math.round(row.height)], ic: ic && [Math.round(ic.left - r.left), Math.round(ic.top - r.top), ic.width], tapW: hits(t, x - 21, y) && hits(t, x + 21, y), tapH: hits(t, x, y - 21) && hits(t, x, y + 21) };
  };
  return { tips: [...document.querySelectorAll('.us-page .us-col .inf')].filter((t) => t.getClientRects().length).map(reach), bar: [...document.querySelectorAll('.us-page .dsu .dsv button')].map(reach) };
})()`;

test("Settings help marks and Reset/Save: 44px to a finger at an iPad's 834 (coarse), in Ink and Paper; a desktop mouse's 1440 untouched", async (t) => {
  const app = await openApp({ width: 834, height: 1194, signal: t.signal });
  try {
    const w = world(app);
    assert.ok(await settle(() => !!w.con("Deploy tool")));
    // The page as each pointer and width sees it, with When to use edited so Reset and Save show.
    const measure = async (width, height, mode, finger) => {
      await coarse(app, finger);
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: false });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
      assert.equal(await app.run(`matchMedia('(pointer: coarse)').matches`), finger, `${mode} ${width}: pointer coarse is ${finger}`);
      await openSettings(app, "integrations");
      await app.until(`!!${connRow("Deploy tool")}`, 15_000);
      await app.run(`${connRow("Deploy tool")}.click()`);
      await app.until(`${title} === "Deploy tool" && !!${SEC}`);
      await app.run(typeInto(".us-page .dsu textarea", `${USE_WHEN} Also for preview builds.`));
      await app.until(`!!document.querySelector('.us-page .dsu .dsv')`);
      await sleep(100);
      const got = await app.run(targets);
      await app.run(`${button("document.querySelector('.us-page .dsu')", "Reset")}.click()`);
      await app.until(`!document.querySelector('.us-page .dsu .dsv')`);
      assert.ok(got.tips.length >= 2, `${mode} ${width}: help marks ${J(got.tips)}`);
      assert.deepEqual(got.bar.map((b) => b.name), ["Reset", "Save"], `${mode} ${width}`);
      return got;
    };
    for (const mode of ["ink", "paper"]) {
      step(`834 coarse, ${mode}`);
      const finger = await measure(834, 1194, mode, true);
      for (const b of finger.bar) assert.ok(b.h >= 44, `${mode} 834 coarse: ${b.name} is ${b.h}px tall`);
      // The help mark: a 44x44 tap, its painted ring and the row's layout where they were under a mouse at 834.
      for (const t of finger.tips) assert.ok(t.tapW && t.tapH, `${mode} 834 coarse: ${t.name} takes a tap ${t.tapW ? "" : "under 44px wide"}${t.tapH ? "" : " under 44px tall"}`);
      const mouse834 = await measure(834, 1194, mode, false);
      assert.deepEqual(finger.tips.map((t) => [t.name, t.w, t.h, t.at, t.ic]), mouse834.tips.map((t) => [t.name, t.w, t.h, t.at, t.ic]), `${mode} 834: a help mark moved or grew under a finger`);
      // A mouse at the same 834 keeps 32px buttons and 32x32 marks: the 44px follows the pointer, never the width.
      for (const b of mouse834.bar) assert.equal(b.h, 32, `${mode} 834 fine: ${b.name} is ${b.h}px tall (a mouse's 32)`);
      for (const t of mouse834.tips) assert.deepEqual([t.w, t.h], [32, 32], `${mode} 834 fine: ${t.name}`);
      step(`1440 fine, ${mode}`);
      const desk = await measure(1440, 900, mode, false);
      for (const b of desk.bar) assert.equal(b.h, 32, `${mode} 1440 fine: ${b.name} is ${b.h}px tall (a mouse's 32)`);
      for (const t of desk.tips) assert.deepEqual([t.w, t.h], [32, 32], `${mode} 1440 fine: ${t.name}`);
    }
  } finally {
    await app.close();
  }
});

/** Every control on an integration's page (the help marks aside: their tap is the test above's), its name (as a screen
 *  reader says it), its kind and its box. `fixed`: the page's own buttons, Remove and Access's selects (a mouse's 32);
 *  `pick` a channel pick, `trigger`, `search`, `chip` and `chipx` the search-picks' parts; `icon` an icon-only button. */
const controls = `(() => {
  const named = (e) => (e.getAttribute('aria-label') || (e.getAttribute('aria-labelledby') || '').split(' ').map((id) => document.getElementById(id)?.textContent ?? '').join(' ') || e.textContent).trim();
  // The page's own buttons: its state's action in the section "Integration" (Test now, Try now, Approve check) and Remove.
  const kind = (e) => e.matches('.us-sec .btn, .us-danger .u-btn, .dsa .sel select') ? 'fixed' : e.matches('.pks .chip') ? 'pick' : e.matches('.spk-t') ? 'trigger' : e.matches('.spk-i') ? 'search' : e.matches('.spk-c') ? 'chip' : e.matches('.spk-x') ? 'chipx' : 'other';
  return [...document.querySelectorAll('.us-page .us-col :is(button, select, a[href], input.spk-i, .spk-c)')]
    .filter((e) => e.getClientRects().length && !e.closest('.inf, .sr'))
    .map((e) => {
      e.scrollIntoView({ block: 'center', inline: 'nearest' });
      const r = e.getBoundingClientRect();
      const out = { name: named(e), tag: e.tagName.toLowerCase(), kind: kind(e), fixed: kind(e) === 'fixed', icon: e.matches('.ib, .spk-x'), w: Math.round(r.width * 10) / 10, h: Math.round(r.height * 10) / 10 };
      // A pick's own box and where it sits, so a size off a mouse's names the rule that drew it.
      if (out.kind === 'pick') { const c = getComputedStyle(e); out.css = [c.height, c.borderTopWidth, !!e.closest('.s10g'), e.closest('.us-page')?.className ?? null, document.documentElement.dataset.uAt ?? null]; }
      return out;
    });
})()`;
/** Each picks or search-picks row: its label's centre, its field's first line's centre (the first pick, or the search
 *  pill's trigger, which fills that line inside the pill's inset), and whether the label sits beside the field. */
const pickLabelsIn = (within) => `(() => [...${within}.querySelectorAll('.stfr')].filter((r) => r.querySelector(':scope>.stfv>:is(.pks,.spk)')).map((r) => {
  r.scrollIntoView({ block: 'center', inline: 'nearest' });
  const kl = r.querySelector(':scope>.ilb .kl').getBoundingClientRect();
  // A picks list with no chips has no first line to sit on: said as such (field null), never a throw.
  const f = r.querySelector(':scope>.stfv>.pks .chip, :scope>.stfv>.spk>.spk-t')?.getBoundingClientRect();
  return { name: r.querySelector(':scope>.ilb .kl').textContent.trim(), label: Math.round((kl.top + kl.height / 2) * 10) / 10, field: f ? Math.round((f.top + f.height / 2) * 10) / 10 : null, beside: !!f && kl.right <= f.left };
}))()`;
const pickLabels = pickLabelsIn(`document.querySelector('.us-page .us-col')`);
/** A link out as OutLink draws it (no Integrations page has one yet), put under the page's facts, measured, then taken away. */
const outLink = `(() => {
  const foot = document.createElement('div');
  foot.className = 'dpf';
  foot.dataset.probe = '';
  foot.innerHTML = '<a class="olk" href="https://example.com/" target="_blank" rel="noopener noreferrer">Open Example dashboard<svg class="ic s"></svg></a>';
  document.querySelector('.us-page .us-col').append(foot);
  const h = foot.firstElementChild.getBoundingClientRect().height;
  foot.remove();
  return Math.round(h * 10) / 10;
})()`;

test("an integration's page: Try now, Test again, Approve check, Remove, Access's selects, picks and search-picks and a link out 44px to a finger at an iPad's 834 (coarse), picks labels on their field's first line, in Ink and Paper; a mouse's own sizes at 834 and 1440", async (t) => {
  const app = await openApp({ width: 834, height: 1194, signal: t.signal });
  try {
    const w = world(app);
    const probe = cmd(app.hub, "connection.make", { name: "Probe tool", runs_on: { on: "node", node: w.studio.id }, backend: { type: "cli", program: "probectl", health_cmd: ["probectl", "status"] }, declares: { reads: [], things: [], events: [], does: [], needs: [] } });
    assert.equal(probe.ok, true, J(probe));
    assert.ok(await settle(() => w.con("Docs server")?.state?.state === "broken" && !!w.con("Probe tool")), J(w.con("Docs server")));
    // Each page as a pointer and a width see it: each page's controls. A row's quick fix on the first page is gone
    // (INTEGRATIONS_UNIFIED_SPEC 5.1: the table holds state words only); Try now is measured on Docs server's page.
    const measure = async (width, height, mode, finger) => {
      await coarse(app, finger);
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: false });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
      assert.equal(await app.run(`matchMedia('(pointer: coarse)').matches`), finger, `${mode} ${width}: pointer coarse is ${finger}`);
      // Probe tool as a thread's check waiting for approval, so its page offers Approve check.
      await app.run(asThreadProbe("Probe tool"));
      await openSettings(app, "integrations");
      await app.until(`!!${connRow("Docs server")} && !!${connRow("Probe tool")}`, 15_000);
      const pages = {};
      const labels = {};
      // All but Cobalt reaches every project but one: its Except holds a chip and the chip's Remove.
      for (const name of ["Deploy tool", "Docs server", "Probe tool", "All but Cobalt"]) {
        await app.run(`${connRow(name)}.click()`);
        await app.until(`${title} === ${J(name)} && !!${SEC} && !!document.querySelector('.us-page .us-danger button')`);
        await sleep(100);
        pages[name] = await app.run(controls);
        labels[name] = await app.run(pickLabels);
        if (name === "Deploy tool") pages.link = await app.run(outLink);
        await app.run(`${BACK}.click()`);
        await app.until(`!!${connRow(name)}`);
      }
      return { pages, labels };
    };
    // What each page must offer: its own action beside its state, Remove, and Access's two selects at least.
    const has = (got, mode, width) => {
      const names = (p) => got.pages[p].map((c) => c.name);
      assert.ok(names("Deploy tool").includes("Test Deploy tool again"), `${mode} ${width}: ${J(names("Deploy tool"))}`);
      assert.ok(names("Docs server").includes("Try Docs server now"), `${mode} ${width}: ${J(names("Docs server"))}`);
      // Projects reaches all of them, so Except's search-picks show; Channels' picks show with a channel.
      assert.ok(names("Deploy tool").includes("Show projects"), `${mode} ${width}: ${J(names("Deploy tool"))}`);
      assert.ok(names("Probe tool").includes("Approve check for Probe tool"), `${mode} ${width}: ${J(names("Probe tool"))}`);
      assert.ok(got.pages["Deploy tool"].some((c) => c.kind === "pick"), `${mode} ${width}: Channels' picks ${J(got.pages["Deploy tool"])}`);
      const kinds = (p) => got.pages[p].map((c) => c.kind);
      for (const k of ["trigger", "search", "chip", "chipx"]) assert.ok(kinds("All but Cobalt").includes(k), `${mode} ${width} All but Cobalt: ${k} ${J(got.pages["All but Cobalt"])}`);
      assert.ok(names("All but Cobalt").includes(`Remove ${w.pname}`), `${mode} ${width}: Except's chip ${J(names("All but Cobalt"))}`);
      for (const p of ["Deploy tool", "Docs server", "Probe tool", "All but Cobalt"]) {
        assert.ok(names(p).includes(`Remove ${p}`), `${mode} ${width} ${p}: ${J(names(p))}`);
        assert.ok(got.pages[p].filter((c) => c.tag === "select").length >= 2, `${mode} ${width} ${p}: Access's selects ${J(got.pages[p])}`);
      }
    };
    const all = (got) => [...Object.entries(got.pages).flatMap(([p, cs]) => (Array.isArray(cs) ? cs.map((c) => ({ ...c, where: p })) : [{ name: "link out", fixed: true, h: cs, where: "Deploy tool" }]))];
    for (const mode of ["ink", "paper"]) {
      step(`834 coarse, ${mode}`);
      const finger = await measure(834, 1194, mode, true);
      has(finger, mode, 834);
      // Said one control a line (where, name, kind, size), so every short one is read and the report stays short.
      const short = all(finger).filter((c) => c.h < 44 || (c.icon && c.w < 44)).map((c) => `${c.where}: ${c.name} (${c.kind ?? c.tag ?? ""}) ${c.w ?? ""}x${c.h}`);
      assert.deepEqual(short, [], `${mode} 834 coarse: a control under 44px`);
      // A picks row's label beside its field sits on the field's first line (Except, Channels).
      // Every page reaches all projects and has channels: each shows an Except row (search-picks) and a Channels row
      // (picks), so neither kind can drop out of this check unseen.
      for (const [p, ls] of Object.entries(finger.labels)) for (const k of ["Except", "Channels"]) assert.ok(ls.some((l) => l.name === k), `${mode} 834 coarse ${p}: no ${k} row ${J(ls)}`);
      const rows = Object.entries(finger.labels).flatMap(([p, ls]) => ls.map((l) => ({ ...l, where: p })));
      assert.deepEqual(rows.filter((l) => l.field === null || !l.beside || Math.abs(l.label - l.field) > 1), [], `${mode} 834 coarse: a picks label off its field's first line`);
      step(`834 fine, ${mode}`);
      const mouse834 = await measure(834, 1194, mode, false);
      has(mouse834, mode, 834);
      // The 32px pin holds something on every page: its Remove and Access's two selects at least.
      for (const p of ["Deploy tool", "Docs server", "Probe tool", "All but Cobalt"]) {
        const f = mouse834.pages[p].filter((c) => c.fixed);
        assert.ok(f.some((c) => c.name === `Remove ${p}`) && f.filter((c) => c.tag === "select").length >= 2, `${mode} 834 fine ${p}: pinned ${J(f)}`);
      }
      assert.deepEqual(all(mouse834).filter((c) => c.fixed && c.h !== 32), [], `${mode} 834 fine: a control not a mouse's 32px`);
      step(`1440 fine, ${mode}`);
      const desk = await measure(1440, 900, mode, false);
      has(desk, mode, 1440);
      assert.deepEqual(all(desk).filter((c) => c.fixed && c.h !== 32), [], `${mode} 1440 fine: a control not a mouse's 32px`);
      // A mouse keeps the search-picks' and picks' own sizes at both widths.
      const MOUSE = { pick: [null, 24], trigger: [28, 28], search: [null, 28], chip: [null, 24], chipx: [20, 20] };
      for (const [at, got] of [[834, mouse834], [1440, desk]]) {
        const off = all(got).filter((c) => MOUSE[c.kind] && ((MOUSE[c.kind][0] !== null && c.w !== MOUSE[c.kind][0]) || c.h !== MOUSE[c.kind][1]));
        assert.deepEqual(off, [], `${mode} ${at} fine: a pick or search-picks part not a mouse's size`);
      }
      // Nothing else a mouse sees changes with the width: the 44px follows the pointer alone.
      // Widths only for icon-only buttons: a search field and a chip take the width their card gives them.
      const sizes = (got) => all(got).map((c) => [c.where, c.name, c.icon ? c.w : null, c.h]);
      assert.deepEqual(sizes(mouse834), sizes(desk), `${mode}: a control's size under a mouse differs at 834 and 1440`);
    }
  } finally {
    await app.close();
  }
});

/** Each control `list` (a JS array of elements) names: its box, and whether it takes a 44px tap (the point 1px inside
 *  that floor, each way from its centre, lands on it), as the layout lint probes. */
const tapsOf = (list) => `(() => {
  const hits = (t, x, y) => { const h = document.elementFromPoint(x, y); return !!h && (h === t || t.contains(h)); };
  return ${list}.filter((t) => t && t.getClientRects().length).map((t) => {
    t.scrollIntoView({ block: 'center', inline: 'nearest' });
    const r = t.getBoundingClientRect(), x = r.left + r.width / 2, y = r.top + r.height / 2;
    const tap = hits(t, x - 21, y) && hits(t, x + 21, y) && hits(t, x, y - 21) && hits(t, x, y + 21);
    const out = { name: (t.getAttribute('aria-label') || t.textContent).trim(), w: Math.round(r.width * 10) / 10, h: Math.round(r.height * 10) / 10, tap };
    // A missed tap says what each probe point landed on instead, so a failure names what lies over the control.
    if (!tap) out.over = [[-21, 0], [21, 0], [0, -21], [0, 21]].filter(([dx, dy]) => !hits(t, x + dx, y + dy)).map(([dx, dy]) => { const h = document.elementFromPoint(x + dx, y + dy); return dx + ',' + dy + ': ' + (h ? h.tagName.toLowerCase() + '.' + String(h.className?.baseVal ?? h.className).trim().replace(/\\s+/g, '.') + (h.parentElement ? ' < ' + h.parentElement.tagName.toLowerCase() + '.' + String(h.parentElement.className?.baseVal ?? h.parentElement.className).trim().replace(/\\s+/g, '.') : '') : 'nothing'); });
    return out;
  });
})()`;
/**
 * A measurement read once the page holds still: each read after two frames, read again until two in a row agree. A
 * background redraw (a working-set page landing, a screen measured by a ResizeObserver drawn again) can remount what is
 * measured between the wait and the read, and a read in that frame has the box without its classes (a switch with no
 * 44px tap, a row at a mouse's height). Past `ms` the last read is what the assertions see.
 */
async function steady(app, expr, ms = 10_000) {
  const end = Date.now() + ms;
  const read = () => app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))).then(() => ${expr})`);
  let last = await read();
  for (;;) {
    const now = await read();
    if (J(now) === J(last) || Date.now() > end) return now;
    last = now;
  }
}
/**
 * Typed into a search field until `shown` holds. A redraw between the focus and the typing (the sheet drawn again)
 * takes the words with it and opens no list: the field is found again, its words selected and typed over.
 */
async function typeUntil(app, field, text, shown, ms = 20_000) {
  const end = Date.now() + ms;
  for (;;) {
    await app.until(`(() => { const f = ${field}; if (!f) return false; f.focus(); f.select(); return document.activeElement === f; })()`, 10_000);
    await app.send("Input.insertText", { text });
    const ok = await app.until(shown, 3_000).catch(() => null);
    if (ok) return ok;
    if (Date.now() > end) {
      const at = await app.run(`JSON.stringify({ value: ${field}?.value ?? null, focused: document.activeElement === ${field}, list: !!document.querySelector('.spk-p'), options: [...document.querySelectorAll('.spk-p .spk-o')].map((o) => o.textContent.trim()).slice(0, 8) })`).catch(() => "?");
      throw new Error(`not in time: ${shown}; ${at}`);
    }
  }
}
/** Every control of a Who uses it sheet, by kind, and its box. */
const sheetControls = (form) => `[...${form}.querySelectorAll('.sel select, .pks .chip, .spk-t, input.spk-i, .spk-c, .spk-x, .stfb>.btn, .stfa>.btn')].filter((e) => e.getClientRects().length).map((e) => {
  const r = e.getBoundingClientRect();
  const kind = e.matches('select') ? 'select' : e.matches('.pks .chip') ? 'pick' : e.matches('.spk-t') ? 'trigger' : e.matches('.spk-i') ? 'search' : e.matches('.spk-c') ? 'chip' : e.matches('.spk-x') ? 'chipx' : 'button';
  return { name: (e.getAttribute('aria-label') || e.textContent).trim(), kind, icon: e.matches('.spk-t, .spk-x'), w: Math.round(r.width * 10) / 10, h: Math.round(r.height * 10) / 10 };
})`;

test("the rest of Settings to a finger at an iPad's 834 (coarse): the page's Back and the list's Back, Add custom plugin, Remove's dialog, a channel's switches, a resource's Who uses it sheet and a place's Access set on its page, in Ink and Paper; a mouse's own sizes at 834 and 1440", async (t) => {
  const app = await openApp({ width: 834, height: 1194, signal: t.signal });
  try {
    const w = world(app);
    const spare = cmd(app.hub, "place.add", { provider: "ssh", name: "Spare box", kind: "node", where: "away", at_once: 2, when_full: { then: "queue" } });
    assert.equal(spare.ok, true, J(spare));
    // A resource: General's Resources still opens the Who uses it sheet (a place's Access is set on its page now).
    assert.equal(cmd(app.hub, "resource.add", { name: "GPU box", at_once: 2 }).ok, true);
    const channel = rows(app.hub, "channel")[0];
    assert.ok(channel, "a channel to open");
    const open = async (width, height, mode, finger, tab, ...path) => {
      await coarse(app, finger);
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: false });
      // Integrations' list is opened cold, by a link straight to it.
      const cold = tab === "Integrations" && !path.length;
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${cold ? `?cold=1${mode === "paper" ? "&mode=paper" : ""}` : mode === "paper" ? "?mode=paper" : ""}#/${cold ? "settings/integrations" : ""}` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector(${J(cold ? ".us-page #us-t" : ".col")}) && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
      assert.equal(await app.run(`matchMedia('(pointer: coarse)').matches`), finger, `${mode} ${width}: pointer coarse is ${finger}`);
      // Each by its address: Settings is a place (R12), and channels are the Assistant's (7.12, The place; 7.8).
      if (cold) {
        assert.equal(await app.run(`!!document.querySelector('.us-side [aria-label^="Back"], .us-page .u-bar > .u-cr')`), false, `${mode} ${width}: the list of areas has no Back, nor its first page a trail beside it`);
      } else if (tab === "Assistant") {
        await app.run(`__pill.go({ project: null, screen: { kind: "assistant", tab: "lines" } })`);
        await app.until(`!!document.querySelector('.main.asx .alp')`, 15_000);
      } else {
        await openSettings(app, tab.toLowerCase(), ...path);
      }
    };
    /** Found and clicked in one go: a redraw between finding a control and clicking it leaves nothing to click. */
    const clickDrawn = (e) => app.until(`(() => { const el = ${e}; if (!el) return false; el.click(); return true; })()`, 15_000);
    const measure = async (width, height, mode, finger) => {
      const got = {};
      // Integrations, opened cold: the first page's section action, Add custom plugin (INTEGRATIONS_UNIFIED_SPEC 5.1), then a
      // page's trail and Remove's dialog.
      await open(width, height, mode, finger, "Integrations");
      await app.until(`!!${connRow("Deploy tool")}`, 15_000);
      // Add custom plugin is the toolbar's, beside the search (Direction C), no longer a section's action.
      got.heads = await steady(app, tapsOf(`[...document.querySelectorAll('.us-page .us-sec-h .us-sec-a, .us-page .um-int-top > .u-btn')]`));
      await clickDrawn(`${connRow("Deploy tool")}`);
      await app.until(`${title} === "Deploy tool" && !!document.querySelector('.us-page .us-danger button')`);
      got.back = await steady(app, tapsOf(`[${BACK}]`));
      await app.run(`document.querySelector('.us-page .us-danger button').click()`);
      await app.until(`!!document.querySelector('.stpw .stp-b[aria-busy="false"]') && document.querySelectorAll('.stpw .stp-a>.btn').length >= 2`, 15_000);
      got.stops = await steady(app, tapsOf(`[...document.querySelectorAll('.stpw .stp-a>.btn')]`));
      got.stopsClose = await steady(app, tapsOf(`[document.querySelector('.stpw .nph [aria-label="Close"]')]`));
      await app.run(`[...document.querySelectorAll('.stpw .stp-a>.btn')].find((b) => b.textContent.trim() === 'Cancel').click()`);
      await app.until(`!document.querySelector('.stpw')`);
      // A channel's page, the Assistant's (7.8): its On switch beside its state, and its other switches.
      await open(width, height, mode, finger, "Assistant");
      const crow = `document.querySelector('.main.asx .alp .chrow')`;
      await app.until(`!!${crow}`, 15_000);
      got.chHeads = await steady(app, tapsOf(`[...document.querySelectorAll('.main.asx .alp .lna .u-btn')]`));
      await clickDrawn(`${crow}`);
      const page = `document.querySelector('.main.asx .adp')`;
      await app.until(`!!${page}?.querySelector('.lns .u-switch')`, 15_000);
      got.switches = await steady(app, tapsOf(`[...${page}.querySelectorAll('.u-switch')]`));
      // General: a resource's row opens its Who uses it sheet in its stead, with an Except pick from its search and that
      // search's options.
      await open(width, height, mode, finger, "General");
      const gpu = `[...document.querySelectorAll('.us-page .us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === 'GPU box')?.querySelector('button.us-row')`;
      await app.until(`!!${gpu}`, 15_000);
      await clickDrawn(`${gpu}`);
      const form = `document.querySelector('form.stf.rch[aria-label="Who uses GPU box"]')`;
      await app.until(`!!${form} && !!${form}.querySelector('.spk input[role=combobox]')`, 10_000);
      const field = `${form}.querySelector('.spk input[role=combobox]')`;
      const options = `[...document.querySelectorAll('.spk-p .spk-o')].filter((o) => !o.hidden && o.getClientRects().length > 0)`;
      const chip = `!!${form}.querySelector(${J(`.spk-c [aria-label="Remove ${w.pname}"]`)})`;
      // Typed, measured and picked again from the top while the pick does not hold: the list's options are drawn anew
      // as a project's row changes under it (a working-set page landing), and an option drawn anew can be gone by the
      // click. Each retry is said, so a run shows how often it took one.
      for (let tries = 1; ; tries++) {
        // A pick that held late is kept (a second click on it would take it out again).
        if (tries > 1 && got.options?.some((o) => o.name === w.pname) && (await app.run(chip))) break;
        await typeUntil(app, field, w.pname.slice(0, 3), `${options}.some((o) => o.textContent.trim() === ${J(w.pname)})`);
        got.options = await steady(app, `${options}.map((o) => ({ name: o.textContent.trim(), h: Math.round(o.getBoundingClientRect().height * 10) / 10 }))`);
        const picked = await app
          .until(`(() => { const el = ${options}.find((o) => o.textContent.trim() === ${J(w.pname)}); if (!el) return false; el.click(); return true; })()`, 3_000)
          .then(() => app.until(chip, 3_000))
          .catch(() => null);
        if (picked && got.options.some((o) => o.name === w.pname)) break;
        if (tries >= 5) throw new Error(`${w.pname} not picked in ${tries} tries: ${J(got.options)}`);
        console.log(`retry: ${mode} ${width} ${finger ? "coarse" : "fine"} Who uses pick, try ${tries + 1}`);
      }
      got.sheet = await steady(app, sheetControls(form));
      got.labels = await steady(app, pickLabelsIn(form));
      await app.run(`${button(form, "Cancel")}.click()`);
      await app.until(`!${form}`);
      // Places: a place's page at its address, its Access set right on the page (no Who uses it sheet): its choices,
      // its lists' rows, and Except's list (a search, its ticks, Done and Close).
      const spareId = rows(app.hub, "place").find((p) => p.name === "Spare box").id;
      await open(width, height, mode, finger, "Places", spareId);
      const access = `document.querySelector('.us-page .us-sec[data-sec-name="Access"]')`;
      await app.until(`${title} === 'Spare box' && !!${access}?.querySelector('select')`, 15_000);
      got.accessNames = await steady(app, `[...${access}.querySelectorAll('.us-rows > li .us-row-n')].map((n) => n.textContent.trim())`);
      got.accessActs = await steady(app, `${access}.querySelectorAll('.us-sec-a').length + [...document.querySelectorAll('.us-page button')].filter((b) => /^(Edit|Who uses it)$/.test(b.textContent.trim())).length`);
      got.choices = await steady(app, tapsOf(`[...${access}.querySelectorAll('.us-pick select')]`));
      got.lists = await steady(app, tapsOf(`[...${access}.querySelectorAll('.us-rows > li > button.us-row')]`));
      const except = `[...${access}.querySelectorAll('.us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === 'Except')?.querySelector('button.us-row')`;
      await clickDrawn(`${except}`);
      const list = `document.querySelector('.u-sheet:not(.u-confirm)')`;
      await app.until(`!!${list}?.querySelector('.us-checks [role=checkbox]')`, 10_000);
      got.listSearch = await steady(app, tapsOf(`[...${list}.querySelectorAll('.u-search input')]`));
      got.ticks = await steady(app, tapsOf(`[...${list}.querySelectorAll('.us-checks [role=checkbox]')].slice(0, 3)`));
      got.listFoot = await steady(app, tapsOf(`[${button(list, "Done")}, ${list}.querySelector('.u-sheet-x')]`));
      await app.run(`${list}.querySelector('.u-sheet-x').click()`);
      await app.until(`!${list}`);
      return got;
    };
    const has = (got, mode, width) => {
      const at = `${mode} ${width}`;
      assert.equal(got.back.length, 1, `${at}: the trail to Integrations`);
      assert.ok(got.heads.some((b) => b.name === "Add custom plugin"), `${at}: ${J(got.heads)}`);
      assert.ok(got.chHeads.some((b) => b.name === "Add a channel"), `${at}: ${J(got.chHeads)}`);
      assert.ok(!got.chHeads.some((b) => b.name === "Create a plugin with an agent"), `${at}: ${J(got.chHeads)}`);
      assert.deepEqual(got.stops.map((b) => b.name), ["Cancel", "Remove"], `${at}: Remove's dialog`);
      assert.equal(got.stopsClose.length, 1, `${at}: Remove's dialog's Close`);
      assert.ok(got.switches.length >= 2 && got.switches.some((c) => / on$/.test(c.name)), `${at}: a channel's On and its other switches ${J(got.switches)}`);
      const kinds = got.sheet.map((c) => c.kind);
      for (const k of ["select", "pick", "trigger", "search", "chip", "chipx", "button"]) assert.ok(kinds.includes(k), `${at} Who uses it: ${k} ${J(got.sheet)}`);
      assert.ok(got.options.length >= 1, `${at}: the search's options`);
      for (const k of ["Except", "Channels"]) assert.ok(got.labels.some((l) => l.name === k), `${at} Who uses it: no ${k} row ${J(got.labels)}`);
      // A place's Access: set on its page, every row of it there, and no Edit or Who uses it standing in for it.
      assert.equal(got.accessActs, 0, `${at}: an Edit or Who uses it on a place's page`);
      for (const k of ["Projects", "Except", "Personal & Home"]) assert.ok(got.accessNames.includes(k), `${at} Access: no ${k} row ${J(got.accessNames)}`);
      assert.ok(!got.accessNames.includes("Used by"), `${at} Access: ${J(got.accessNames)}`);
      assert.equal(got.choices.length, 2, `${at} Access: its choices ${J(got.choices)}`);
      assert.ok(got.lists.some((c) => /^Except/.test(c.name)), `${at} Access: its lists ${J(got.lists)}`);
      // Its search comes past eight projects (reach.test.mjs takes it over 120).
      assert.ok(got.listSearch.length <= 1, `${at} Except: its search ${J(got.listSearch)}`);
      assert.ok(got.ticks.length >= 1, `${at} Except: its ticks`);
      assert.equal(got.listFoot.length, 2, `${at} Except: Done and Close ${J(got.listFoot)}`);
    };
    /** A place's Access, its controls each taking a finger's 44px tap (or, for a field or a row, 44 tall). */
    const inline = (got) => [...got.choices.map((c) => ({ ...c, kind: "choice" })), ...got.lists.map((c) => ({ ...c, kind: "list" })), ...got.listSearch.map((c) => ({ ...c, kind: "search" })), ...got.ticks.map((c) => ({ ...c, kind: "tick" })), ...got.listFoot.map((c) => ({ ...c, kind: "foot" }))];

    // A switch keeps its track to a finger (its tap is a hit area around it): the same box under a mouse. The marks,
    // Close among them, are the kit's icon buttons, which grow to a finger's 44 on the desktop frame (spec 3.4; ruling
    // 20: "only what is pressed grows") and are 32 under a mouse.
    const boxes = (got) => got.switches.map((c) => [c.name, c.w, c.h]);
    const marks = (got) => got.stopsClose.map((c) => [c.name, c.w, c.h]);
    for (const mode of ["ink", "paper"]) {
      step(`834 coarse, ${mode}`);
      const finger = await measure(834, 1194, mode, true);
      has(finger, mode, 834);
      assert.deepEqual([...finger.back, ...finger.stopsClose, ...finger.switches].filter((c) => !c.tap), [], `${mode} 834 coarse: a mark or switch under a 44px tap`);
      assert.deepEqual([...finger.heads, ...finger.chHeads, ...finger.stops].filter((c) => c.h < 44), [], `${mode} 834 coarse: a button under 44px`);
      assert.deepEqual(finger.sheet.filter((c) => c.h < 44 || (c.icon && c.w < 44)), [], `${mode} 834 coarse: a Who uses it control under 44px`);
      assert.deepEqual(finger.options.filter((o) => o.h < 44), [], `${mode} 834 coarse: a search option under 44px`);
      assert.deepEqual(finger.labels.filter((l) => l.field === null || !l.beside || Math.abs(l.label - l.field) > 1), [], `${mode} 834 coarse: a Who uses it picks label off its field's first line`);
      assert.deepEqual(inline(finger).filter((c) => !c.tap && c.h < 44), [], `${mode} 834 coarse: a place's Access control under a finger's 44px`);
      step(`834 fine, ${mode}`);
      const mouse834 = await measure(834, 1194, mode, false);
      has(mouse834, mode, 834);
      assert.deepEqual(boxes(finger), boxes(mouse834), `${mode} 834: a switch grew under a finger`);
      assert.deepEqual(marks(finger).filter(([, w, h]) => w !== 44 || h !== 44), [], `${mode} 834 coarse: a mark not a finger's 44`);
      assert.deepEqual(marks(mouse834).filter(([, w, h]) => w !== 32 || h !== 32), [], `${mode} 834 fine: a mark not a mouse's 32`);
      assert.deepEqual(marks(finger).map(([n]) => n), marks(mouse834).map(([n]) => n), `${mode} 834: the same marks to a finger and a mouse`);
      // Under a mouse nothing of a place's Access is bigger than to a finger: only what is pressed grows (ruling 20).
      assert.deepEqual(inline(mouse834).filter((c) => { const f = inline(finger).find((x) => x.kind === c.kind && x.name === c.name); return f && c.h > f.h + 0.5; }), [], `${mode} 834: a place's Access control taller under a mouse`);
      step(`1440 fine, ${mode}`);
      const desk = await measure(1440, 900, mode, false);
      has(desk, mode, 1440);
      console.log(`access ${mode}: ${J({ coarse834: inline(finger).map((c) => [c.kind, c.w, c.h, c.tap]), fine834: inline(mouse834).map((c) => [c.kind, c.w, c.h]), fine1440: inline(desk).map((c) => [c.kind, c.w, c.h]) })}`);
      const SHEET = { select: [null, 32], pick: [null, 24], trigger: [28, 28], search: [null, 28], chip: [null, 24], chipx: [20, 20], button: [null, 32] };
      for (const [at, got] of [[834, mouse834], [1440, desk]]) {
        assert.deepEqual(got.stopsClose.filter((c) => c.w !== 32 || c.h !== 32), [], `${mode} ${at} fine: a window mark not a mouse's 32x32`);
        assert.deepEqual(got.back.filter((c) => c.h !== 24), [], `${mode} ${at} fine: a crumb not a mouse's 24 high`);
        assert.deepEqual([...got.heads, ...got.chHeads, ...got.stops].filter((c) => c.h !== 32), [], `${mode} ${at} fine: a button not a mouse's 32px`);
        assert.deepEqual(got.sheet.filter((c) => (SHEET[c.kind][0] !== null && c.w !== SHEET[c.kind][0]) || c.h !== SHEET[c.kind][1]), [], `${mode} ${at} fine: a Who uses it control not a mouse's size`);
        assert.deepEqual(got.options.filter((o) => o.h !== 32), [], `${mode} ${at} fine: a search option not a mouse's 32px`);
      }
      assert.deepEqual(boxes(mouse834), boxes(desk), `${mode}: a mark or switch under a mouse differs at 834 and 1440`);
    }
  } finally {
    await app.close();
  }
});

/** An item's page (an integration's, a Git account's, a channel's), measured as it stands, no scrolling. Settings is a
 *  place now and a page is a ledger (UNIFIED_SPEC 7.12, A page is a ledger): the page's sentence (`.us-lead`), its facts
 *  as rows of the section `facts` names (each name on the column's start edge, what it ends with on its end edge), the
 *  state's action at the end of the State row and a refusal under the section; then every sheet row (label, tip, field,
 *  and how far the tip's reach goes down), Access's summary row and selects, the fills of the search pill and its chips,
 *  each Save and Remove, and anything running sideways. `page`: the page's root; `col`: its column; `danger`: Remove.
 *  `narrow`: the rows stack: a phone, or a column under 440px (ruling 4, the pane decides: a ~316px pane beside the
 *  sidebar stacks rather than crush labels and fields side by side; `detail-pages.css`, `c49ef5cac`). */
const layoutOf = ({ page = ".us-page", col = ".us-page .us-col", facts = "Integration", danger = ".us-page .us-danger .u-btn" } = {}) => `(() => {
  const R = (e) => e && e.getBoundingClientRect();
  const mid = (r) => r.top + r.height / 2;
  // A label's words, not its box: the first line its text lays out on.
  const words = (e) => { const g = document.createRange(); g.selectNodeContents(e); const r = g.getClientRects()[0]; return r ? mid(r) : NaN; };
  const root = document.querySelector(${J(page)});
  const q = (s) => root.querySelector(s);
  const qa = (s) => [...root.querySelectorAll(s)];
  const C = R(document.querySelector(${J(col)}));
  const body = root.querySelector('.u-body') ?? root;
  const phone = !!document.querySelector('.phn');
  const coarse = matchMedia('(pointer: coarse)').matches;
  const narrow = phone || C.width < 440;
  const sec = ${facts ? `qa('.us-sec').find((s) => s.dataset.secName === ${J(facts)})` : "null"};
  const lis = sec ? [...sec.querySelectorAll(':scope > .us-rows > li')] : [];
  const nameOf = (li) => li.querySelector('.us-row-n')?.textContent.trim() ?? '';
  const stateLi = lis.find((li) => nameOf(li) === 'Status');
  const rows = qa('.stfr').filter((r) => r.getClientRects().length && r.querySelector(':scope>.ilb .kl') && r.querySelector(':scope>.stfv')).map((r) => {
    const kl = r.querySelector(':scope>.ilb .kl');
    const inf = r.querySelector(':scope>.ilb .inf');
    const v = r.querySelector(':scope>.stfv');
    // The field's first line: a select, the search pill's trigger (inside its inset), a pick, a switch, a field.
    const f = v.querySelector(':scope>.sel select, :scope>.spk>.spk-t, :scope>.pks .chip, :scope>.u-switch, :scope>.fld, :scope>.nin');
    // How far down the tip takes a tap: its box, or the 44px a finger and a phone get around it.
    const tip = inf && R(inf);
    const reach = tip && mid(tip) + Math.max(tip.height / 2, coarse || phone ? 22 : 0);
    return { name: kl.textContent.trim(), label: words(kl), tip: tip ? mid(tip) : null, field: f ? mid(R(f)) : null, beside: R(kl).right <= R(v).left, valueX: R(v).left, reach, fieldTop: R(v).top };
  });
  const dsn = q('.dsa .dsn');
  const last = (bar) => bar && [...bar.querySelectorAll('button')].at(-1);
  const spk = q('.dsa .stfv>.spk');
  const btn = stateLi?.querySelector('.us-row-e .btn');
  const stateName = stateLi?.querySelector('.us-row-n');
  const note = sec?.querySelector(':scope > .why');
  // The health check's command: each argument's own lines (one when it is whole), its words as read and as copied.
  const cmdLi = lis.find((li) => nameOf(li) === 'Health check');
  const cmdEl = cmdLi?.querySelector('.us-row-s code') ?? null;
  const lines = (e) => { const g = document.createRange(); g.selectNodeContents(e); return new Set([...g.getClientRects()].filter((r) => r.width).map((r) => Math.round(r.top))).size; };
  // The command's own lines, from its arguments' boxes: the spaces between them sit lower in the line than the boxes.
  const argLines = (e) => new Set([...e.querySelectorAll('.arg')].map((a) => Math.round(a.getBoundingClientRect().top))).size;
  const copied = (e) => { const s = getSelection(); s.selectAllChildren(e); const t = s.toString(); s.removeAllRanges(); return t; };
  const lead = root.querySelector('.us-col > .us-lead');
  const dz = document.querySelector(${J(danger)});
  return {
    command: cmdEl && { text: cmdEl.textContent, copied: copied(cmdEl), args: [...cmdEl.querySelectorAll('.arg')].map((a) => [a.textContent, lines(a)]), lines: argLines(cmdEl), mono: /mono/i.test(getComputedStyle(cmdEl).fontFamily), left: R(cmdEl).left - C.left, top: R(cmdLi).top },
    narrow, phone, coarse, colW: C.width,
    summary: lead?.textContent ?? null,
    summaryInFacts: lis.some((li) => nameOf(li) === 'Summary') || !!sec?.querySelector('.us-lead'),
    summaryW: R(lead)?.width ?? 0,
    // Each fact (State and its quick-fix row apart): its name on the column's start edge, what it ends with on the end
    // edge, or its value 16 in from it where a fact of the list has a chevron (settings2.css, "where a row ends"), and a
    // value on its name's line, or level with the two where a line stands under the name (but a row that holds its value
    // to the name's line, us-row-lvl).
    facts: lis.filter((li) => li !== stateLi && !li.classList.contains('us-row-x')).map((li) => {
      const marked = [...li.closest('.us-rows').querySelectorAll(':scope > li > .us-row > .us-row-go, :scope > li > .us-row > .us-row-e > .ic')].some((c) => R(c).width > 0 && (phone || !c.closest('.us-long')));
      const n = li.querySelector('.us-row-n'), v = li.querySelector('.us-row-v') ?? li.querySelector('.us-row-e > :is(code, .um-int-tool)'), e = li.querySelector('.us-row-e');
      return { k: nameOf(li), start: R(n).left - C.left, end: v ? C.right - R(marked ? v : e).right : null, set: marked ? 16 : 0, level: v ? Math.abs(mid(R(v)) - (li.querySelector('.us-row-s') && !li.classList.contains('us-row-lvl') ? mid(R(li.querySelector('.us-row-t'))) : words(n))) : null, top: R(li).top };
    }),
    test: btn && { inRow: btn.closest('li') === stateLi && !!btn.closest('.us-row-e'), h: R(btn).height, right: C.right - R(btn).right, left: R(btn).left - C.left, mid: mid(R(btn)) - mid(R(stateLi.querySelector('.us-row-s') ? stateLi.querySelector('.us-row-t') : stateName)), sameLine: R(btn).top < R(stateName).bottom },
    note: { text: note?.textContent ?? '', left: note ? R(note).left - C.left : null, inRow: !!stateLi?.querySelector('.why') },
    rows,
    used: dsn && { valueX: R(dsn.querySelector('.vt')).left, labelX: R(dsn.querySelector('.kl')).left, gap: R(dsn.querySelector('.vt')).top - R(dsn.querySelector('.kl')).bottom, kl: getComputedStyle(dsn.querySelector('.kl')).font === getComputedStyle(q('.dsa .stfr .kl')).font },
    selects: qa('.dsa .sel select').map((s) => ({ h: R(s).height, w: R(s).width, fill: getComputedStyle(s).backgroundColor })),
    fills: { card: getComputedStyle(q('.dsa')).backgroundColor, search: spk ? getComputedStyle(spk).backgroundColor : null, chip: spk?.querySelector('.spk-c') ? getComputedStyle(spk.querySelector('.spk-c')).backgroundColor : null },
    col: { left: C.left, right: C.right },
    saves: { use: R(last(q('.dsu .dsv')))?.right ?? null, access: R(last(q('.dsa .dsv')))?.right ?? null, remove: dz ? { left: R(dz).left, right: R(dz).right } : null },
    // What holds Access's Save and Used by, up to the column: each box's edges, its cap and its padding, so a miss
    // names the box that is narrower or set in.
    chain: ((el) => { const out = []; for (let e = el; e && e !== document.querySelector(${J(col)})?.parentElement; e = e.parentElement) { const s = getComputedStyle(e); out.push([e.tagName.toLowerCase() + '.' + String(e.className).trim().replace(/\\s+/g, '.'), Math.round(R(e).left), Math.round(R(e).right), s.maxWidth, s.paddingLeft + '/' + s.paddingRight, s.gridTemplateColumns === 'none' ? '' : s.gridTemplateColumns]); } return out; })(last(q('.dsa .dsv')) ?? dsn),
    usedRow: (() => { const r = qa('.dsa .stfr').find((x) => x.getClientRects().length && x.querySelector(':scope>.stfv')); if (!r || !dsn) return null; const s = getComputedStyle(r), d = getComputedStyle(dsn); return { row: [R(r).left, s.gridTemplateColumns, s.columnGap], dsn: [R(dsn).left, d.gridTemplateColumns, d.columnGap], rowValue: R(r.querySelector(':scope>.stfv')).left, firstRow: m0name() }; function m0name() { const f = qa('.stfr').find((x) => x.getClientRects().length && x.querySelector(':scope>.ilb .kl') && x.querySelector(':scope>.stfv')); return f ? f.closest('.dsx')?.className + ' ' + f.querySelector('.kl').textContent.trim() : null; } })(),
    overflow: [document.scrollingElement.scrollWidth - document.documentElement.clientWidth, body.scrollWidth - body.clientWidth],
  };
})()`;
const layout = layoutOf();
/** Two frames: whatever a change laid out has been painted. */
const painted = `new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`;
/** Access's Personal & Home, flipped by its own label: its Save shows. */
const flipPersonalIn = (page) => `(() => { const r = [...document.querySelectorAll('${page} .dsa .stfr')].find((r) => r.querySelector(':scope>.ilb .kl')?.textContent.trim() === ${J("Personal & Home")}); const s = r.querySelector('select'); s.value = s.value === 'none' ? 'all_outside' : 'none'; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`;
const flipPersonal = flipPersonalIn(".us-page");
/** A tip's reach (its box, or a finger's and a phone's 44px) ending above the field under it, in a stacked row. */
const tipsClear = (m, at) => assert.deepEqual(m.rows.filter((r) => !r.beside && r.reach !== null && r.reach > r.fieldTop + 0.5).map((r) => [r.name, r.reach, r.fieldTop]), [], `${at}: a tip's reach lies over its field`);
/**
 * Every Save ends on the column's end edge, and Remove, the page's last thing alone (7.12, A page is a ledger: "What
 * removes the thing a page is about is its last thing, alone"), starts on its start edge; on a phone it runs the
 * column's width, so it ends where each Save does. The window's card, whose Saves ended where Remove did, is gone (R12).
 */
const savesFlush = (m, at) => {
  for (const k of ["use", "access"]) if (m.saves[k] !== null) assert.ok(Math.abs(m.saves[k] - m.col.right) <= 2, `${at}: ${k}'s Save off the column's end edge ${J(m.saves)} ${J(m.col)} ${J(m.chain)}`);
  assert.ok(m.saves.access !== null, `${at}: Access's Save is not showing`);
  assert.ok(m.saves.remove && Math.abs(m.saves.remove.left - m.col.left) <= 1, `${at}: Remove off the column's start edge ${J(m.saves)} ${J(m.col)}`);
  if (m.phone) assert.ok(Math.abs(m.saves.remove.right - m.col.right) <= 1, `${at}: Remove not the column's width on a phone ${J(m.saves)} ${J(m.col)}`);
};
/** Each fact row on the ledger's edges: its name on the column's start edge, what it ends with on the end edge (its value on the list's one line of values where a fact has a chevron), a value on its name's line. */
const factsOnEdges = (m, at) => {
  // A phone's facts stand on their list's panel: 16px in at each side.
  const edge = m.phone ? 16 : 0;
  assert.deepEqual(m.facts.filter((f) => Math.abs(f.start - edge) > 1), [], `${at}: a fact's name off the start edge`);
  assert.deepEqual(m.facts.filter((f) => f.end !== null && Math.abs(f.end - edge - f.set) > 1), [], `${at}: a fact's value off the end edge, or off its list's line of values`);
  assert.deepEqual(m.facts.filter((f) => f.level !== null && f.level > 3), [], `${at}: a fact's value off its name's line`);
};
const FRAMES = [[1440, 900, false], [834, 1194, true], [834, 1194, false], [640, 900, true], [390, 844, true]];
/** A finger at an iPad's width and a phone's window: the device's own metrics, then the page fresh. */
async function at(app, width, height, mode, finger) {
  await coarse(app, finger);
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
}
/** The State row's own action (Test now, Test again), at its end. */
const TEST_NOW = `${factRow("Status")}?.querySelector('.us-row-e .btn')`;
/** A refusal it said: under the section, on a line of its own. */
const REFUSAL = `${SEC}?.querySelector(':scope > .why')`;

test("an integration's page lines up at 1440, an iPad's 834 (finger and mouse), 640 under a finger and a phone's 390, in Ink and Paper: its sentence before its sections, facts on the ledger's edges, Test now at the State row's end and its refusal under the section, labels level with their tips and fields, tips clear of their fields, Access on one grid, each Save on the end edge and Remove alone at the foot, full selects, chips that stay pills, nothing sideways", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const w = world(app);
    const SUMMARY = "Ships preview and staging builds from any project, and reports each deploy's address back to the thread that asked for it.";
    const PROBE = ["deployctl", "status", "--env", "staging", "--format", "json", "--timeout", "20s", "--region", "eu-central"];
    const made = cmd(app.hub, "connection.make", { name: "Release tool", runs_on: { on: "node", node: w.studio.id }, backend: { type: "cli", program: "deployctl", health_cmd: PROBE, skill: "deploying" }, summary: SUMMARY, kind: "deploy", use_when: USE_WHEN, declares: { reads: [], things: [], events: [], does: [], needs: [] } });
    assert.equal(made.ok, true, J(made));
    assert.ok(await settle(() => !!w.con("Release tool") && w.con("Docs server")?.state?.state === "broken"));
    const open = async (name) => {
      await openSettings(app, "integrations");
      await app.until(`!!${connRow(name)}`, 15_000);
      await app.run(`${connRow(name)}.click()`);
      await app.until(`${title} === ${J(name)} && !!${SEC} && !!document.querySelector('.us-page .us-danger button')`);
    };
    // Both sections edited, so each shows its Save: When to use's words, and Access's Personal & Home.
    const dirty = async () => {
      await app.run(typeInto(".us-page .dsu textarea", `${USE_WHEN} Also for preview builds.`));
      await app.run(flipPersonal);
      await app.until(`!!document.querySelector('.us-page .dsu .dsv') && !!document.querySelector('.us-page .dsa .dsv')`);
      await app.run(painted);
    };
    let stackedFinger = false;
    for (const mode of ["ink", "paper"]) {
      for (const [width, height, finger] of FRAMES) {
        const at_ = `${mode} ${width} ${finger ? "coarse" : "fine"}`;
        step(at_);
        await at(app, width, height, mode, finger);
        await open("Release tool");
        await dirty();
        const m = await app.run(layout);
        const big = finger || m.phone;
        if (m.narrow && finger) stackedFinger = true;
        // What it is for: the page's one sentence before its sections, never a fact; the facts on the ledger's edges,
        // the command a second line in the code face under its name, after every short fact.
        assert.equal(m.summary, SUMMARY, `${at_}: ${J(m)}`);
        assert.equal(m.summaryInFacts, false, `${at_}: the summary is a fact`);
        assert.ok(m.summaryW >= Math.min(m.colW, 400) - 1, `${at_}: the summary is squeezed (${m.summaryW} of ${m.colW})`);
        factsOnEdges(m, at_);
        assert.ok(m.command?.mono && Math.abs(m.command.left - (m.phone ? 16 : 0)) <= 1, `${at_}: the health check ${J(m.command)}`);
        assert.ok(m.facts.filter((f) => f.k !== "Health check").every((f) => f.top < m.command.top), `${at_}: a short fact under the command ${J(m.facts)}`);
        // Each argument whole on a line (`--timeout` never split at its hyphens) even where the command wraps, and the
        // command read and copied exactly as the hub's ask words it.
        assert.equal(m.command.text, C.formatProbe(PROBE), `${at_}: the command's words`);
        assert.equal(m.command.copied, C.formatProbe(PROBE), `${at_}: the command as copied`);
        assert.deepEqual(m.command.args.map(([a]) => a), PROBE, at_);
        assert.deepEqual(m.command.args.filter(([, n]) => n !== 1), [], `${at_}: an argument split across lines`);
        if (width === 390) assert.ok(m.command.lines > 1, `${at_}: the command never wrapped, so no split was tried`);
        // The short facts' even columns were the window's head (a grid of facts); a ledger's facts are rows (7.12).
        // Test now: the State row's end, on the column's end edge, level with the row's words (its name, and why under it).
        assert.ok(m.test?.inRow, `${at_}: Test now ${J(m.test)}`);
        assert.ok(m.test.sameLine && Math.abs(m.test.right - (m.phone ? 16 : 0)) <= 1 && Math.abs(m.test.mid) <= 2, `${at_}: Test now off the State row's line or the end edge ${J(m.test)}`);
        assert.equal(m.test.h >= 44, big, `${at_}: Test now is ${m.test.h}px tall`);
        if (!big) assert.equal(m.test.h, 32, at_);
        // Every row's label: its words level with its tip and its field's first line beside it; stacked, the tip's
        // reach ends above its field.
        assert.ok(m.rows.length >= 3, `${at_}: ${J(m.rows)}`);
        for (const r of m.rows) {
          assert.equal(r.beside, !m.narrow, `${at_}: ${r.name} ${m.narrow ? "beside" : "not beside"} its field`);
          if (m.narrow) continue;
          if (r.tip !== null) assert.ok(Math.abs(r.label - r.tip) <= 3, `${at_}: ${r.name}'s words ${r.label} and its tip ${r.tip}`);
          if (r.field !== null) assert.ok(Math.abs(r.label - r.field) <= 3, `${at_}: ${r.name}'s words ${r.label} and its field ${r.field}`);
        }
        tipsClear(m, at_);
        if (m.narrow) assert.ok(m.rows.some((r) => r.reach !== null), `${at_}: no tip to check`);
        // Used by on Access's grid: its value where the fields' values start (under its label, 4px, when stacked).
        if (m.narrow) assert.ok(Math.abs(m.used.valueX - m.used.labelX) <= 1 && Math.abs(m.used.gap - 4) <= 1, `${at_}: Used by ${J(m.used)}`);
        else assert.ok(Math.abs(m.used.valueX - m.rows[0].valueX) <= 1, `${at_}: Used by's value at ${m.used.valueX}, the fields' at ${m.rows[0].valueX} ${J(m.usedRow)} ${J(m.chain)}`);
        assert.ok(m.used.kl, `${at_}: Used by's label in another type than the fields' labels`);
        savesFlush(m, at_);
        assert.ok(m.saves.use !== null, `${at_}: When to use's Save is not showing`);
        // Access's selects and search pill: drawn in the control fill (not the section's), one width at least; 44 to a finger.
        assert.ok(m.selects.length >= 2, at_);
        for (const s of m.selects) {
          assert.notEqual(s.fill, m.fills.card, `${at_}: a select drawn in the section's own colour`);
          if (big) assert.ok(s.h >= 44, `${at_}: a select ${s.h}px tall`);
          else assert.equal(s.h, 32, `${at_}: a select ${s.h}px tall`);
          if (!m.narrow) assert.ok(s.w >= 176, `${at_}: a select ${s.w}px wide`);
        }
        assert.ok(m.fills.search, `${at_}: Except's search pill is not showing`);
        assert.notEqual(m.fills.search, m.fills.card, `${at_}: the search pill drawn in the section's own colour`);
        assert.deepEqual(m.overflow.map((o) => o > 1), [false, false], `${at_}: sideways ${J(m.overflow)}`);

        // Test now refused: its words on a line of their own under the section, on the column's start edge; Test now stays put.
        await app.run(`(() => { const p = __pill.the(); const o = p.send.bind(p); p.send = (n, a, x) => n === 'connection.test' ? { answer: Promise.resolve({ ok: false, reason: 'its machine is not connected right now, try again in a minute' }) } : o(n, a, x); return true; })()`);
        await app.run(`${TEST_NOW}.click()`);
        await app.until(`!!${REFUSAL}`);
        await app.run(painted);
        const refused = await app.run(layout);
        assert.ok(refused.note.text && !refused.note.inRow && Math.abs(refused.note.left) <= 1, `${at_}: a refusal ${J(refused.note)}`);
        assert.deepEqual([refused.test.left, refused.test.right, refused.test.sameLine].map((x) => (typeof x === "number" ? Math.round(x) : x)), [m.test.left, m.test.right, m.test.sameLine].map((x) => (typeof x === "number" ? Math.round(x) : x)), `${at_}: Test now moved when refused`);
        assert.deepEqual(refused.overflow.map((o) => o > 1), [false, false], `${at_}: sideways when refused ${J(refused.overflow)}`);

        // A picked project in Except's search pill stays a pill of its own fill inside it.
        if (width === 1440 || width === 390) {
          await open("All but Cobalt");
          const chips = await app.run(layout);
          assert.ok(chips.fills.chip && chips.fills.search, `${at_}: no chip in Except ${J(chips.fills)}`);
          assert.notEqual(chips.fills.chip, chips.fills.search, `${at_}: a picked chip drawn in its search pill's own colour ${J(chips.fills)}`);
          assert.notEqual(chips.fills.search, chips.fills.card, at_);
          tipsClear(chips, `${at_} All but Cobalt`);
          // An MCP server's page: no command, its facts on the ledger's edges, its summary a sentence too.
          await open("Docs server");
          const mcp = await app.run(layout);
          assert.equal(mcp.summary, "Searches the team docs", at_);
          assert.equal(mcp.command, null, `${at_}: the MCP server has a command`);
          factsOnEdges(mcp, `${at_} Docs server`);
          assert.deepEqual(mcp.overflow.map((o) => o > 1), [false, false], `${at_}: the MCP server's page sideways ${J(mcp.overflow)}`);
        }
      }
    }
    // The window's narrow card (its rows stacked under 520px, a finger at 640) went with the window (R12): the stacked
    // rows under a finger are the phone's.
    assert.ok(stackedFinger, "no frame stacked its rows under a finger");
  } finally {
    await app.close();
  }
});

test("Test again refused, then its health changes under it (In test to Broken, Try now, then In test again): the refusal goes with Test again, cleared, never back over Try now or Test again", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const nodes = rows(app.hub, "node").filter((n) => !n.revoked);
    const studio = nodes.find((n) => n.name === "Studio server") ?? nodes[0];
    const home = nodes.find((n) => n.id !== studio.id);
    assert.ok(home, J(nodes));
    const made = cmd(app.hub, "connection.make", { name: "Flaky tool", runs_on: { on: "node", node: home.id }, backend: { type: "cli", program: "flakyctl", health_cmd: ["flakyctl", "status"] }, declares: { reads: [], things: [], events: [], does: [], needs: [] } });
    assert.equal(made.ok, true, J(made));
    await openSettings(app, "integrations");
    await app.until(`!!${connRow("Flaky tool")}`, 15_000);
    await app.run(`${connRow("Flaky tool")}.click()`);
    await app.until(`${title} === "Flaky tool" && ${TEST_NOW}?.textContent.trim() === 'Test again'`);
    const refusals = `[...document.querySelectorAll('.us-page .us-sec[data-sec-name="Integration"] .why')].map((e) => e.textContent).filter(Boolean)`;
    step("In test: Test again refused");
    await app.run(`(() => { const p = __pill.the(); const o = p.send.bind(p); p.send = (n, a, x) => n === 'connection.test' ? { answer: Promise.resolve({ ok: false, reason: 'its machine is not connected right now, try again in a minute' }) } : o(n, a, x); return true; })()`);
    await app.run(`${TEST_NOW}.click()`);
    await app.until(`!!${REFUSAL}?.textContent`);
    step("its machine removed: Broken, Try now");
    assert.equal(cmd(app.hub, "node.revoke", { node: home.id }).ok, true);
    assert.ok(await settle(() => rows(app.hub, "connection").find((c) => c.name === "Flaky tool")?.state?.state === "broken"));
    // Broken: the State row no longer ends in Test again; Try now stands on the row under it.
    await app.until(`!${TEST_NOW} && !!${button(`${SEC}.querySelector('.us-row-x')`, "Try now")}`, 15_000);
    const left = await app.run(refusals);
    assert.deepEqual(left, [], "Test again's refusal left over Try now");
    step("its machine back: In test, Test again");
    assert.equal(cmd(app.hub, "connection.update", { connection: rows(app.hub, "connection").find((c) => c.name === "Flaky tool").id, runs_on: { on: "node", node: studio.id } }).ok, true);
    await app.until(`${TEST_NOW}?.textContent.trim() === 'Test again'`, 15_000);
    await app.run(painted);
    const back = await app.run(refusals);
    assert.deepEqual(back, [], "Test again's refusal came back with Test again: hidden, never cleared");
  } finally {
    await app.close();
  }
});

test("a Git account's page and a channel's page, which share an integration's parts: each Save on the end edge and Remove alone at the foot, Access on one grid, tips clear of their fields, no summary line, nothing sideways, in Ink and Paper", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const w = world(app);
    assert.ok(await settle(() => !!w.con("Docs server")));
    const octo = rows(app.hub, "git_account").find((g) => g.login === "octo");
    assert.ok(octo, "the demo's Git account");
    const channel = rows(app.hub, "channel")[0];
    assert.ok(channel, "a channel to open");
    // Each at its address (7.12, The place): a Git account's page under Integrations; a channel's under the Assistant's
    // Channels (7.8), whose detail is its page (Lines.tsx: no ledger section of facts, Remove channel at its foot).
    const pages = [
      {
        what: "Git account",
        open: async () => {
          await openSettings(app, "integrations", "git", octo.id);
          await app.until(`${title} === "octo on github.com" && !!document.querySelector('.us-page .us-sec[data-sec-name="Account"]') && !!document.querySelector('.us-page .us-danger button')`, 15_000);
        },
        page: ".us-page",
        probe: layoutOf({ facts: "Account" }),
      },
      // A channel's page is no longer one of these: its Access is section 7.12's own part that holds each row at once
      // (spec 7.8; Lines.tsx `.lnacc`, "never the shipped section with its Save bar"), so it has no Save to end on the
      // edge. Its own suites (assistant, the Assistant's channel pages) check it.
    ];
    for (const mode of ["ink", "paper"]) {
      for (const [width, height, finger] of FRAMES) {
        for (const p of pages) {
          const at_ = `${mode} ${width} ${finger ? "coarse" : "fine"} ${p.what}`;
          step(at_);
          await at(app, width, height, mode, finger);
          await p.open();
          await app.run(flipPersonalIn(p.page));
          await app.until(`!!document.querySelector('${p.page} .dsa .dsv')`);
          await app.run(painted);
          const m = await app.run(p.probe);
          assert.equal(m.summary, null, `${at_}: a summary line with no summary`);
          if (p.what === "Git account") {
            factsOnEdges(m, at_);
            savesFlush(m, at_);
          } else {
            // The channel's page is the Assistant's (7.8): Access's Save on its section's end edge.
            assert.ok(m.saves.access !== null && Math.abs(m.saves.access - m.col.right) <= 2, `${at_}: Access's Save ${J(m.saves)} ${J(m.col)}`);
          }
          tipsClear(m, at_);
          if (m.narrow) assert.ok(Math.abs(m.used.valueX - m.used.labelX) <= 1, `${at_}: Used by ${J(m.used)}`);
          else assert.ok(Math.abs(m.used.valueX - m.rows.find((r) => r.beside).valueX) <= 1, `${at_}: Used by's value at ${m.used.valueX} ${J(m.rows)}`);
          for (const r of m.rows) assert.equal(r.beside, !m.narrow, `${at_}: ${r.name}`);
          assert.deepEqual(m.overflow.map((o) => o > 1), [false, false], `${at_}: sideways ${J(m.overflow)}`);
        }
      }
    }
  } finally {
    await app.close();
  }
});

test("Access's picks on a phone (390x844, a finger): the first on the column's start edge with no hang, each its own gap, its selects flush too", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    const w = world(app);
    for (const mode of ["ink", "paper"]) {
      await at(app, 390, 844, mode, true);
      // A connection's page at its address (`#/settings/integrations/<id>`), as its row opens it.
      await openSettings(app, "integrations", w.con("Deploy tool").id);
      await app.until(`${title} === "Deploy tool" && !!document.querySelector('.us-page .dsa .stfr select')`, 15_000);
      // Personal & Home set to Some: its threads are picks (`.pks .chip`), the phone's board rule `.phn .chip.chip`
      // hanging each 6px past its start edge until the page's own rule undoes it.
      await app.run(`(() => { const r = [...document.querySelectorAll('.us-page .dsa .stfr')].find((r) => r.querySelector(':scope>.ilb .kl')?.textContent.trim() === ${J("Personal & Home")}); const s = r.querySelector('select'); s.value = 'only'; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
      await app.until(`document.querySelectorAll('.us-page .dsa .pks .chip').length >= 2`, 15_000);
      await app.run(painted);
      const m = await app.run(`(() => {
        const col = document.querySelector('.us-page .us-col').getBoundingClientRect();
        const chips = [...document.querySelectorAll('.us-page .dsa .pks .chip')].filter((c) => c.getClientRects().length).map((c) => c.getBoundingClientRect());
        const first = chips[0];
        // The gaps between picks on one line.
        const gaps = chips.slice(1).map((r, i) => (Math.abs(r.top - chips[i].top) < 2 ? r.left - chips[i].right : null)).filter((g) => g !== null);
        const cs = getComputedStyle(document.querySelector('.us-page .dsa .pks .chip'));
        const selects = [...document.querySelectorAll('.us-page .dsa .stf .sel select')].filter((s) => s.getClientRects().length).map((s) => Math.round((s.getBoundingClientRect().left - col.left) * 10) / 10);
        return { phone: !!document.querySelector('.phn'), firstLeft: first.left - col.left, gaps, h: first.height, margin: [cs.marginLeft, cs.marginRight], selects };
      })()`);
      const at_ = `${mode} 390 coarse ${J(m)}`;
      assert.ok(m.phone, at_);
      assert.ok(Math.abs(m.firstLeft) <= 1, `${at_}: the first pick hangs off the column's start edge`);
      assert.ok(m.gaps.length >= 1, `${at_}: no two picks on a line to measure`);
      assert.ok(m.gaps.every((g) => g >= 4), `${at_}: picks closer than 4px`);
      assert.deepEqual(m.margin, ["0px", "0px"], at_);
      assert.ok(m.h >= 44, `${at_}: a pick under a finger's 44`);
      assert.ok(m.selects.length >= 2 && m.selects.every((x) => Math.abs(x) <= 1), `${at_}: a select hangs off the column's start edge`);
    }
  } finally {
    await app.close();
  }
});
