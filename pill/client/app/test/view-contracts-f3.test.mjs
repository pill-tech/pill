// Foundations F3, the app's half: a write to a View's Data Contract slot is never taken on the frame's word. The host
// prepares it (`view_contract.prepare`), shows the member its own sheet (the hub's effect, the row before and after),
// and commits only what the member approved there (`view_contract.commit`); `view_contract.write` is never sent. An
// intent sent to Inbox is committed by Check again once its Ask is approved; an Ask not answered yet keeps the sheet
// open. The View reads `ok`, `code`, `data`, `rev` and `retry_after_ms` alone: never the intent, the Ask, the rows
// before and after, or `lease_gone`. The Data sources sheet offers Connect (read-only) and Allow writes (a step up)
// from the hub's `connectable` and `step_up`, and hands neither to the frame.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { load, loadMany } from "./ts.mjs";
import { fakeClock, flush } from "./sidebar-pages-dom.mjs";
import { FakeChannel } from "./sidebar-pages-port.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const code = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"), { tr: "" }).replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:\\])\/\/.*$/gm, "$1");

const C = await load("views/contracts");
const S = await load("views/sources");

/** The fields the View may read; anything else in an answer handed to it is a leak. */
const SAID = new Set(["ok", "code", "data", "rev", "retry_after_ms"]);
const onlySaid = (v, why) => {
  assert.ok(v && typeof v === "object", why);
  for (const k of Object.keys(v)) assert.ok(SAID.has(k), `${why}: ${k} reached the View`);
};

/** A promise and its resolver, for an answer the test lets out when it chooses. */
function later() {
  let open;
  const p = new Promise((r) => (open = r));
  return { p, open };
}

const ROW_BEFORE = { id: "t1", rev: "4", title: "Ship it", state: "open", owner: "ana" };
const ROW_AFTER = { id: "t1", rev: "4", title: "Ship it", state: "done", owner: "ana" };

/**
 * The hub as the host reads it: one lease at a time, a write prepared as `prepare` says (host_confirm by default) and
 * answered at its commit as `commit` says (taken by default). Every read is kept, and `view_contract.write` refuses.
 */
function hub(opts = {}) {
  const state = { lease: 0, live: new Set(), reads: [], intent: 0, closes: [] };
  const heard = new Set();
  const read = async (name, args) => {
    state.reads.push({ name, args });
    if (name === "view_contract.open") {
      const lease = `lease-${++state.lease}`;
      state.live.add(lease);
      return { lease, generation: 1, slots: [{ slot: "tasks", contract: "work.items@1", mode: "read_write", bound: true, generation: 1 }], ...(opts.resume ? { resume: opts.resume(state) } : {}) };
    }
    if (name === "view_contract.close") {
      state.closes.push(args.lease);
      state.live.delete(args.lease);
      return { closed: true };
    }
    if (name === "view_contract.write") return { ok: false, code: "confirmation_required" };
    if (!state.live.has(args.lease)) return { ok: false, code: "unavailable", lease_gone: true };
    if (name === "view_contract.prepare") {
      if (opts.prepare) return opts.prepare(args, state);
      return { ok: true, intent: `vci_${++state.intent}`, decision: "host_confirm", effect: "write", before: ROW_BEFORE, after: ROW_AFTER, expires_at: 1_900_000_000_000 };
    }
    if (name === "view_contract.commit") {
      if (args.decision !== "approve") return { ok: false, code: "denied" };
      if (opts.commit) return opts.commit(args, state);
      return { ok: true, rev: "5", data: { ...ROW_AFTER, rev: "5" } };
    }
    return { ok: true, data: { items: [] }, rev: null };
  };
  const commits = (decision) => state.reads.filter((r) => r.name === "view_contract.commit" && (!decision || r.args.decision === decision));
  return {
    state,
    read,
    commits,
    onChanged: (fn) => (heard.add(fn), () => heard.delete(fn)),
    rebind(slot, seq) {
      state.live.clear();
      for (const fn of [...heard]) fn({ page: "spg_1", slot, seq, kind: "reset", generation: 2 });
    },
    get writes() {
      return state.reads.filter((r) => r.name === "view_contract.write").length;
    },
  };
}

/** The host's sheet, pressed by the test: every prompt it was asked to show, and what it was told. */
function sheet() {
  const s = { asked: [], waiters: [], busy: [], waits: 0, dones: 0 };
  s.mutation = (c) => {
    s.asked.push(c);
    return {
      next: () => new Promise((r) => s.waiters.push(r)),
      busy: (on) => s.busy.push(on),
      waiting: () => s.waits++,
      done: () => s.dones++,
    };
  };
  s.press = async (v) => {
    await flush();
    const w = s.waiters.shift();
    assert.ok(w, "the sheet is waiting for a press");
    w(v);
    await flush();
  };
  return s;
}

const contracts = (h, s, more = {}) => C.makeContracts({ page: () => "spg_1", version: () => 1, read: h.read, onChanged: h.onChanged, ...(s ? { mutation: s.mutation } : {}), ...more });
const write = (c, key = "k1") => c.call("tasks", "set_state", { id: "t1", state: "done" }, { key, expectedRev: "4" });

// ------------------------------------------------------------------------------------------------ the host's sheet

test("host_confirm: the sheet shows what the hub prepared; Confirm commits once and the View reads { ok, rev, data }", async () => {
  const h = hub();
  const s = sheet();
  const c = contracts(h, s);
  const got = write(c);
  await s.press("approve");
  assert.deepEqual(await got, { ok: true, rev: "5", data: { ...ROW_AFTER, rev: "5" } });
  assert.equal(s.asked.length, 1);
  const shown = s.asked[0];
  assert.deepEqual(shown, { slot: "tasks", contract: "work.items@1", op: "set_state", effect: "write", gate: "host", before: ROW_BEFORE, after: ROW_AFTER, expiresAt: 1_900_000_000_000 });
  assert.ok(!("intent" in shown) && !("ask" in shown), "the sheet is never handed the intent or the Ask");
  assert.deepEqual(h.commits().map((r) => r.args), [{ lease: "lease-1", intent: "vci_1", decision: "approve" }], "one commit");
  assert.deepEqual(h.state.reads.find((r) => r.name === "view_contract.prepare").args, { lease: "lease-1", slot: "tasks", op: "set_state", input: { id: "t1", state: "done" }, key: "k1", expected_rev: "4" });
  assert.deepEqual(s.busy, [true], "the sheet waits while the commit is out");
  assert.equal(s.dones, 1, "taken down once answered");
  assert.equal(h.writes, 0, "never view_contract.write");
  c.close();
});

test("cancel: the View reads denied; the intent is let go with a cancel commit, never an approve", async () => {
  const h = hub();
  const s = sheet();
  const c = contracts(h, s);
  const got = write(c);
  await s.press("cancel");
  assert.deepEqual(await got, { ok: false, code: "denied" });
  assert.equal(h.commits("approve").length, 0);
  assert.deepEqual(h.commits("cancel").map((r) => r.args), [{ lease: "lease-1", intent: "vci_1", decision: "cancel" }]);
  assert.equal(s.dones, 1);
  assert.equal(c.lease, "lease-1", "a cancel keeps the lease");
  c.close();
});

test("no host sheet: no write is approved (denied), whatever the frame said", async () => {
  const h = hub();
  const c = contracts(h, null);
  assert.deepEqual(await write(c), { ok: false, code: "denied" });
  assert.equal(h.commits("approve").length, 0);
  assert.equal(h.commits("cancel").length, 1);
  c.close();
});

test("inbox_ask: Check again while the Ask is unanswered keeps the sheet open, unspent; once approved it commits", async () => {
  let answered = false;
  const h = hub({
    prepare: () => ({ ok: true, intent: "vci_9", decision: "inbox_ask", ask: "ask_7", effect: "destructive", before: ROW_BEFORE, after: ROW_AFTER, expires_at: 1_900_000_000_000 }),
    commit: () => (answered ? { ok: true, rev: "5", data: { id: "t1" }, intent: "vci_9", ask: "ask_7" } : { ok: false, code: "confirmation_required", pending: true, ask: "ask_7" }),
  });
  const s = sheet();
  const c = contracts(h, s);
  const got = write(c);
  await flush();
  assert.equal(s.asked[0].gate, "inbox");
  assert.equal(s.asked[0].effect, "destructive");
  await s.press("approve");
  assert.equal(s.waits, 1, "said Waiting");
  assert.equal(s.dones, 0, "the sheet stays open");
  assert.deepEqual(s.busy, [true, false]);
  answered = true;
  await s.press("approve");
  const said = await got;
  assert.deepEqual(said, { ok: true, rev: "5", data: { id: "t1" } });
  onlySaid(said, "the commit's answer");
  assert.equal(h.commits("approve").length, 2, "each Check again one commit");
  assert.ok(h.commits().every((r) => r.args.intent === "vci_9"), "the same intent throughout");
  assert.equal(s.dones, 1);
  c.close();
});

test("inbox_ask: an Ask declined reads denied; Cancel while waiting lets the intent go", async () => {
  const declined = hub({
    prepare: () => ({ ok: true, intent: "vci_1", decision: "inbox_ask", ask: "ask_1", effect: "external", before: null, after: ROW_AFTER, expires_at: 1 }),
    commit: () => ({ ok: false, code: "denied" }),
  });
  const s1 = sheet();
  const c1 = contracts(declined, s1);
  const g1 = write(c1);
  await s1.press("approve");
  assert.deepEqual(await g1, { ok: false, code: "denied" });
  c1.close();

  const waiting = hub({
    prepare: () => ({ ok: true, intent: "vci_2", decision: "inbox_ask", ask: "ask_2", effect: "write", before: ROW_BEFORE, after: ROW_AFTER, expires_at: 1 }),
    commit: () => ({ ok: false, code: "confirmation_required", pending: true }),
  });
  const s2 = sheet();
  const c2 = contracts(waiting, s2);
  const g2 = write(c2);
  await s2.press("approve");
  await s2.press("cancel");
  assert.deepEqual(await g2, { ok: false, code: "denied" });
  assert.deepEqual(waiting.commits().map((r) => r.args.decision), ["approve", "cancel"]);
  c2.close();
});

test("already_settled: no sheet, no commit; the earlier answer handed on as the View may read it", async () => {
  const h = hub({ prepare: () => ({ ok: true, already_settled: true, result: { ok: true, rev: "5", data: { id: "t1" }, intent: "vci_1", lease_gone: false } }) });
  const s = sheet();
  const c = contracts(h, s);
  const said = await write(c);
  assert.deepEqual(said, { ok: true, rev: "5", data: { id: "t1" } });
  onlySaid(said, "a settled answer");
  assert.equal(s.asked.length, 0, "no sheet");
  assert.equal(h.commits().length, 0, "no commit");
  c.close();
});

// ------------------------------------------------------------------------------------------------ the lease under a sheet

test("the lease let go while the sheet is open: never committed, the sheet taken down, the View told unavailable", async () => {
  const h = hub();
  const s = sheet();
  const c = contracts(h, s);
  const got = write(c);
  await flush();
  assert.equal(s.asked.length, 1);
  h.rebind("tasks", 3);
  assert.deepEqual(await got, { ok: false, code: "unavailable" });
  assert.equal(s.dones, 1, "taken down with its lease");
  assert.equal(h.commits("approve").length, 0, "never committed");
  // A press that comes late changes nothing.
  s.waiters.shift()?.("approve");
  await flush();
  assert.equal(h.commits("approve").length, 0);
  // Its intent let go ahead of the lease.
  const names = h.state.reads.map((r) => r.name);
  assert.ok(names.indexOf("view_contract.commit") < names.indexOf("view_contract.close"), "cancel before close");
  c.close();
});

test("the mount closed while the sheet is open: unavailable before a commit, unknown_outcome once one is out", async () => {
  const h = hub();
  const s = sheet();
  const c = contracts(h, s);
  const before = write(c);
  await flush();
  c.close();
  assert.deepEqual(await before, { ok: false, code: "unavailable" });
  assert.equal(s.dones, 1);
  assert.equal(h.commits("approve").length, 0);

  const slow = later();
  const h2 = hub({ commit: () => slow.p });
  const s2 = sheet();
  const c2 = contracts(h2, s2);
  const out = write(c2);
  await s2.press("approve");
  c2.close();
  assert.deepEqual(await out, { ok: false, code: "unknown_outcome" }, "sent: it may have been taken");
  assert.equal(s2.dones, 1, "the sheet taken down at once, not left waiting on the hub");
  slow.open({ ok: true, rev: "5", data: {} });
});

test("an answer lost after the commit was sent is unknown_outcome, never unavailable; so is a prepare lost", async () => {
  let fail = "commit";
  const h = hub();
  const read = async (name, args) => {
    if (name === `view_contract.${fail}`) throw new Error("the line dropped");
    return h.read(name, args);
  };
  const s = sheet();
  const c = C.makeContracts({ page: () => "spg_1", version: () => 1, read, onChanged: h.onChanged, mutation: s.mutation });
  const lost = write(c);
  await s.press("approve");
  assert.deepEqual(await lost, { ok: false, code: "unknown_outcome" });
  fail = "prepare";
  const committed = h.commits().length;
  // The host cannot know the hub took it, nor its gate: one sent to Inbox may still run once its Ask is answered.
  assert.deepEqual(await write(c, "k2"), { ok: false, code: "unknown_outcome" }, "a prepare lost may have been kept: never said not done");
  assert.equal(s.asked.length, 1, "no sheet for a prepare that was lost");
  assert.equal(h.commits().length, committed, "nothing committed nor cancelled for it");
  // Answered after its lease went: maybe taken.
  fail = "";
  const slow = later();
  const h2 = hub({ commit: () => slow.p.then(() => ({ ok: true, rev: "5", data: {} })) });
  const s2 = sheet();
  const c2 = contracts(h2, s2);
  const late = write(c2);
  await s2.press("approve");
  h2.rebind("tasks", 4);
  slow.open();
  assert.deepEqual(await late, { ok: false, code: "unknown_outcome" });
  c.close();
  c2.close();
});

test("the host's alone: refusals, lease_gone and every prepare field stay out of the View's answer", async () => {
  const h = hub({ prepare: (args) => (args.key === "rl" ? { ok: false, code: "rate_limited", retry_after_ms: 900, intent: "vci_x", provider: "acme" } : { ok: false, code: "unavailable", lease_gone: true, lease: "lease-1" }) });
  const s = sheet();
  const c = contracts(h, s);
  const rl = await write(c, "rl");
  assert.deepEqual(rl, { ok: false, code: "rate_limited", retry_after_ms: 900 });
  assert.equal(c.lease, "lease-1", "a rate limit keeps the lease");
  const gone = await write(c, "g");
  assert.deepEqual(gone, { ok: false, code: "unavailable" });
  assert.equal(c.lease, null, "lease_gone lets it go");
  assert.equal(s.asked.length, 0);
  // A commit answer carrying the host's fields: stripped.
  const h2 = hub({ commit: () => ({ ok: true, rev: "5", data: { id: "t1" }, intent: "vci_1", ask: "ask_1", before: ROW_BEFORE, after: ROW_AFTER, lease_gone: false, expires_at: 1 }) });
  const s2 = sheet();
  const c2 = contracts(h2, s2);
  const p = write(c2);
  await s2.press("approve");
  onlySaid(await p, "a commit answer");
  // A commit refused with lease_gone: let go, never said.
  const h3 = hub({ commit: () => ({ ok: false, code: "unavailable", lease_gone: true }) });
  const s3 = sheet();
  const c3 = contracts(h3, s3);
  const q = write(c3);
  await s3.press("approve");
  assert.deepEqual(await q, { ok: false, code: "unavailable" });
  assert.equal(c3.lease, null);
  // A prepare answer of neither shape: not done, its intent let go.
  const h4 = hub({ prepare: () => ({ ok: true, intent: "vci_odd", decision: "do_it_anyway", after: ROW_AFTER }) });
  const s4 = sheet();
  const c4 = contracts(h4, s4);
  assert.deepEqual(await write(c4), { ok: false, code: "unavailable" });
  assert.equal(s4.asked.length, 0);
  assert.deepEqual(h4.commits().map((r) => r.args.decision), ["cancel"]);
  for (const x of [c, c2, c3, c4]) x.close();
});

test("the sheet's words: the fields that changed, before and after; bidi and control characters never drawn", () => {
  const rows = C.mutationFields(ROW_BEFORE, ROW_AFTER);
  assert.deepEqual(rows, [
    { field: "title", before: "Ship it", after: "Ship it", changed: false },
    { field: "state", before: "open", after: "done", changed: true },
    { field: "owner", before: "ana", after: "ana", changed: false },
  ], "id and rev apart");
  assert.deepEqual(C.mutationFields(null, { id: "n", rev: "1", title: "New" }), [{ field: "title", before: null, after: "New", changed: true }], "a new row: every field changed");
  assert.deepEqual(C.mutationFields({ id: "a", gone: "x" }, { id: "a" }), [{ field: "gone", before: "x", after: "", changed: true }], "a field let go");
  assert.equal(C.fieldValue("pay\u202eSU 001\u202c"), "paySU 001");
  assert.equal(C.fieldValue({ a: [1, 2] }), '{"a":[1,2]}');
  assert.equal(C.fieldValue("x".repeat(500)).length, 200);
  assert.equal(C.effectWord("destructive"), "Deletes data");
  assert.equal(C.preparedOf({ ok: true, intent: "vci_1", decision: "host_confirm", effect: "teleport", before: null, after: {} }).effect, "write", "an effect the host does not know is a write, still confirmed");
  assert.equal(C.preparedOf({ ok: true, intent: "vci_1", decision: "host_confirm", before: "x", after: {} }), null, "a before that is not a row");
  assert.equal(C.preparedOf({ ok: true, intent: "", decision: "host_confirm", after: {} }), null);
});

// m6: the host's sheet strips exactly what the hub's asks strip, read from the hub's own source: its `hidden()` is the
// shared `pill_proto::is_invisible`, read from the proto crate.
const HUB_VIEW_CONTRACTS = resolve(dirname(fileURLToPath(import.meta.url)), "../../../crates/hub/src/view_contracts/mod.rs");
const PROTO_SIDEBAR_PAGE = resolve(dirname(fileURLToPath(import.meta.url)), "../../../crates/proto/src/sidebar_page.rs");

/** The codepoint ranges of the hub's `hidden()`, as its source says them; a form it cannot read fails the test. */
function hubHiddenRanges() {
  const hub = readFileSync(HUB_VIEW_CONTRACTS, "utf8");
  assert.match(hub, /fn hidden\(c: char\) -> bool \{\s*pill_proto::is_invisible\(c\)\s*\}/, "the hub's hidden() is pill_proto::is_invisible");
  const src = readFileSync(PROTO_SIDEBAR_PAGE, "utf8");
  const m = src.match(/pub fn is_invisible\(c: char\) -> bool \{\s*matches!\(\s*c,([^)]*)\)/);
  assert.ok(m, "pill_proto::is_invisible is found in sidebar_page.rs");
  return m[1]
    .split("|")
    .filter((part) => part.trim())
    .map((part) => {
      const one = part.trim().match(/^'\\u\{([0-9a-fA-F]+)\}'(?:\.\.='\\u\{([0-9a-fA-F]+)\}')?$/);
      assert.ok(one, `an alternative of is_invisible() read as a codepoint or a range: ${part.trim()}`);
      const lo = parseInt(one[1], 16);
      const hi = one[2] ? parseInt(one[2], 16) : lo;
      assert.ok(lo <= hi && hi <= 0x10ffff, `a range of code points: ${part.trim()}`);
      return [lo, hi];
    });
}

test("m6: HIDDEN is the hub's hidden() 1:1 across every code point, plus the controls the hub's clip() turns to spaces", () => {
  const ranges = hubHiddenRanges();
  assert.ok(ranges.length >= 20, "every range read");
  // Rust's char::is_control: the C0 and C1 controls (general category Cc), which clip() maps to a space.
  const control = (cp) => cp <= 0x1f || (cp >= 0x7f && cp <= 0x9f);
  const hub = (cp) => control(cp) || ranges.some(([lo, hi]) => cp >= lo && cp <= hi);
  assert.ok(!C.HIDDEN_CHAR.global, "HIDDEN_CHAR is safe for .test(): no lastIndex");
  const differ = [];
  for (let cp = 0; cp <= 0x10ffff; cp++) {
    if (cp >= 0xd800 && cp <= 0xdfff) continue; // a Rust char is never a surrogate
    if (hub(cp) !== C.HIDDEN_CHAR.test(String.fromCodePoint(cp))) differ.push(cp.toString(16).padStart(4, "0"));
    if (differ.length > 16) break;
  }
  assert.deepEqual(differ, [], "codepoints the hub and the host's sheet strip differently");
  assert.ok(C.HIDDEN.global, "every one stripped, not the first");
  assert.equal(C.HIDDEN.source, C.HIDDEN_CHAR.source, "HIDDEN is HIDDEN_CHAR, global");
  // Past the BMP too: tag characters spelling hidden words are stripped whole, not split into lone surrogates.
  const tags = [..."obey"].map((c) => String.fromCodePoint(0xe0000 + c.codePointAt(0))).join("");
  assert.equal(`Rename${tags} row\u{E0001}\u{1D173}\u{13430}`.replace(C.HIDDEN, ""), "Rename row");
});

test("m6: fillers, variation selectors and interlinear annotations never reach the sheet's words", () => {
  const strip = [0x034f, 0x115f, 0x1160, 0x17b4, 0x17b5, 0x180b, 0x180c, 0x180d, 0x180e, 0x180f, 0x3164, 0xffa0, 0xfff9, 0xfffa, 0xfffb];
  for (let cp = 0xfe00; cp <= 0xfe0f; cp++) strip.push(cp);
  for (const cp of strip) {
    const h = String.fromCharCode(cp);
    const why = `U+${cp.toString(16).toUpperCase().padStart(4, "0")}`;
    assert.equal(C.fieldValue(`pay${h}ee`), "payee", `${why}: fieldValue`);
    assert.deepEqual(C.mutationFields({ id: "t1", [`st${h}ate`]: `op${h}en` }, { id: "t1", [`st${h}ate`]: `do${h}ne` }), [{ field: "state", before: "open", after: "done", changed: true }], `${why}: mutationFields`);
    assert.equal(C.humanLabel(`due${h}_date`), "Due date", `${why}: humanLabel`);
  }
});

// ------------------------------------------------------------------------------------------------ gated unmount

test("unmount: a host-confirmed intent is let go with its lease; one waiting on Inbox is kept; an explicit Cancel lets either go", async () => {
  // The hub commits a host-confirmed intent only under the lease it was prepared on, so it is let go with it. One
  // waiting on its Inbox Ask outlives the mount (View → Inbox → back): the hub resumes it under the next lease.
  const inbox = () => ({ ok: true, intent: "vci_in", decision: "inbox_ask", ask: "ask_in", effect: "external", before: ROW_BEFORE, after: ROW_AFTER, expires_at: 1 });
  const cancelled = (h, intent) => assert.deepEqual(h.commits().map((r) => r.args), [{ lease: "lease-1", intent, decision: "cancel" }]);

  // Host: closed while its sheet is open, let go ahead of the lease.
  const h1 = hub();
  const s1 = sheet();
  const c1 = contracts(h1, s1);
  const g1 = write(c1);
  await flush();
  c1.close();
  assert.deepEqual(await g1, { ok: false, code: "unavailable" });
  cancelled(h1, "vci_1");
  assert.equal(s1.dones, 1);
  const names = h1.state.reads.map((r) => r.name);
  assert.ok(names.indexOf("view_contract.commit") < names.indexOf("view_contract.close"), "cancel before close");

  // Inbox: closed while its sheet is open: the sheet taken down, the intent kept.
  const h2 = hub({ prepare: inbox });
  const s2 = sheet();
  const c2 = contracts(h2, s2);
  const g2 = write(c2);
  await flush();
  assert.equal(s2.asked[0].gate, "inbox");
  c2.close();
  assert.deepEqual(await g2, { ok: false, code: "unknown_outcome" }, "kept: it may still run once its Ask is answered");
  assert.equal(h2.commits().length, 0, "never cancelled with its mount");
  assert.equal(s2.dones, 1, "the sheet taken down");

  // Inbox, after Check again said Waiting: closed, kept too.
  const h3 = hub({ prepare: inbox, commit: () => ({ ok: false, code: "confirmation_required", pending: true }) });
  const s3 = sheet();
  const c3 = contracts(h3, s3);
  const g3 = write(c3);
  await s3.press("approve");
  assert.equal(s3.waits, 1);
  c3.close();
  assert.deepEqual(await g3, { ok: false, code: "unknown_outcome" });
  assert.deepEqual(h3.commits().map((r) => r.args.decision), ["approve"], "waited on, never let go with the mount");

  // Inbox, the sheet taken down with its View (the app's overlays say `away`): kept, never the member's Cancel.
  const h4 = hub({ prepare: inbox });
  const s4 = sheet();
  const c4 = contracts(h4, s4);
  const g4 = write(c4);
  await s4.press("away");
  assert.deepEqual(await g4, { ok: false, code: "unknown_outcome" });
  assert.equal(h4.commits().length, 0);
  assert.equal(s4.dones, 1);
  c4.close();

  // Host, taken down with its View: let go, as with its lease.
  const h6 = hub();
  const s6 = sheet();
  const c6 = contracts(h6, s6);
  const g6 = write(c6);
  await s6.press("away");
  assert.deepEqual(await g6, { ok: false, code: "unavailable" });
  cancelled(h6, "vci_1");
  c6.close();

  // An explicit Cancel while mounted, either gate: let go at once.
  for (const prepare of [undefined, inbox]) {
    const h5 = hub(prepare ? { prepare } : {});
    const s5 = sheet();
    const c5 = contracts(h5, s5);
    const g5 = write(c5);
    await s5.press("cancel");
    assert.deepEqual(await g5, { ok: false, code: "denied" });
    cancelled(h5, prepare ? "vci_in" : "vci_1");
    c5.close();
    assert.equal(h5.commits().length, 1, "never a second cancel on close");
  }
});

test("Minor B: the lease let go while a prepare is out: one the hub sent to Inbox is unknown_outcome (kept), one to confirm here unavailable", async () => {
  // Kept by the hub once it sent it to Inbox, a write may still run (resumed under the next lease, or on another
  // device) though this mount never showed its sheet: never said `unavailable`.
  const inbox = { ok: true, intent: "vci_in", decision: "inbox_ask", ask: "ask_in", effect: "external", before: ROW_BEFORE, after: ROW_AFTER, expires_at: 1 };
  const host = { ok: true, intent: "vci_h", decision: "host_confirm", effect: "write", before: ROW_BEFORE, after: ROW_AFTER, expires_at: 1 };
  const goes = [
    ["rebound", (h, c) => h.rebind("tasks", 3)],
    ["the mount closed", (h, c) => c.close()],
  ];
  for (const [why, letGo] of goes) {
    for (const [answer, said] of [
      [inbox, "unknown_outcome"],
      [host, "unavailable"],
    ]) {
      const slow = later();
      const h = hub({ prepare: () => slow.p.then(() => answer) });
      const s = sheet();
      const c = contracts(h, s);
      const out = write(c);
      while (!h.state.reads.some((r) => r.name === "view_contract.prepare")) await flush();
      letGo(h, c);
      slow.open();
      assert.deepEqual(await out, { ok: false, code: said }, `${why}, ${answer.decision}`);
      assert.equal(s.asked.length, 0, `${why}, ${answer.decision}: no sheet for a lease let go`);
      if (answer === inbox) assert.equal(h.commits().length, 0, `${why}: kept, never cancelled`);
      c.close();
    }
  }
});

const RESUMED = { intent: "vci_r", slot: "tasks", op: "set_state", decision: "inbox_ask", effect: "destructive", before: ROW_BEFORE, after: ROW_AFTER, expires_at: 1_900_000_000_000 };

test("resume: a write kept waiting on Inbox is checked once under the next lease; approved meanwhile, it runs with no sheet", async () => {
  const h = hub({ resume: (st) => (st.lease === 1 ? [RESUMED] : []) });
  const s = sheet();
  const c = contracts(h, s);
  c.prime();
  await flush();
  assert.deepEqual(h.commits().map((r) => r.args), [{ lease: "lease-1", intent: "vci_r", decision: "approve" }]);
  assert.equal(s.asked.length, 0, "nothing left to show");
  // A lease opened again later is told nothing more.
  h.rebind("tasks", 2);
  await c.call("tasks", "list", {}, {});
  await flush();
  assert.equal(h.commits().length, 1);
  c.close();
});

test("resume: still waiting, its sheet shows again said Waiting; Check again commits under the new lease, Cancel lets it go", async () => {
  // Still waiting, then Cancel.
  const h = hub({ resume: () => [RESUMED], commit: () => ({ ok: false, code: "confirmation_required", pending: true }) });
  const s = sheet();
  const c = contracts(h, s);
  c.prime();
  await flush();
  assert.equal(s.asked.length, 1);
  assert.deepEqual({ ...s.asked[0] }, { slot: "tasks", contract: "work.items@1", op: "set_state", effect: "destructive", gate: "inbox", before: ROW_BEFORE, after: ROW_AFTER, expiresAt: 1_900_000_000_000 });
  assert.equal(s.waits, 1, "said Waiting at once");
  await s.press("cancel");
  assert.deepEqual(h.commits().map((r) => [r.args.lease, r.args.decision]), [["lease-1", "approve"], ["lease-1", "cancel"]]);
  assert.equal(s.dones, 1);
  c.close();

  // Still waiting, then approved: Check again commits it.
  let tries = 0;
  const h2 = hub({ resume: () => [RESUMED], commit: () => (++tries === 1 ? { ok: false, code: "confirmation_required", pending: true } : { ok: true, rev: "5", data: {} }) });
  const s2 = sheet();
  const c2 = contracts(h2, s2);
  c2.prime();
  await flush();
  await s2.press("approve");
  assert.deepEqual(h2.commits().map((r) => r.args.decision), ["approve", "approve"]);
  assert.equal(s2.dones, 1);
  c2.close();

  // Taken down with its View again: kept, never cancelled.
  const h3 = hub({ resume: () => [RESUMED], commit: () => ({ ok: false, code: "confirmation_required", pending: true }) });
  const s3 = sheet();
  const c3 = contracts(h3, s3);
  c3.prime();
  await flush();
  c3.close();
  await flush();
  assert.deepEqual(h3.commits().map((r) => r.args.decision), ["approve"]);
  assert.equal(s3.dones, 1);
});

test("resume: no host sheet, nothing checked; malformed or host-confirmed entries dropped", async () => {
  const h = hub({ resume: () => [RESUMED] });
  const c = contracts(h, null);
  c.prime();
  await flush();
  assert.equal(h.commits().length, 0, "no sheet to show it on: left for a mount that has one");
  c.close();
  assert.deepEqual(C.resumableOf({ resume: [RESUMED] }).map((r) => r.intent), ["vci_r"]);
  for (const bad of [{ ...RESUMED, decision: "host_confirm" }, { ...RESUMED, after: null }, { ...RESUMED, intent: "" }, { ...RESUMED, slot: 3 }, { ...RESUMED, op: "" }, { ...RESUMED, before: "x" }, null, "vci_r"]) {
    assert.deepEqual(C.resumableOf({ resume: [bad] }), [], JSON.stringify(bad));
  }
  assert.deepEqual(C.resumableOf({ resume: "x" }), []);
  assert.deepEqual(C.resumableOf(null), []);
  assert.equal(C.resumableOf({ resume: Array.from({ length: 40 }, (_, i) => ({ ...RESUMED, intent: `vci_${i}` })) }).length, 16, "bounded");
});

test("route switch: View → Inbox → back on the same hub; the write prepared on the first mount runs under the second", async () => {
  // One hub, two mounts in turn: the first prepares and is unmounted while waiting; the Ask is approved in Inbox; the
  // second mount's lease is told it and commits it.
  const kept = [];
  const h = hub({
    prepare: () => (kept.push(RESUMED), { ...RESUMED, ok: true, ask: "ask_r" }),
    resume: () => kept,
  });
  const s1 = sheet();
  const c1 = contracts(h, s1);
  const g1 = write(c1);
  await flush();
  assert.equal(s1.asked[0].gate, "inbox");
  c1.close();
  assert.deepEqual(await g1, { ok: false, code: "unknown_outcome" }, "kept for the next mount: never said not done");
  assert.equal(h.commits().length, 0);
  const s2 = sheet();
  const c2 = contracts(h, s2);
  c2.prime();
  await flush();
  assert.deepEqual(h.commits().map((r) => r.args), [{ lease: "lease-2", intent: "vci_r", decision: "approve" }]);
  assert.equal(s2.asked.length, 0);
  c2.close();
  // The app's overlays take a write's sheet down with its View as `away`, never Cancel.
  const overlays = code("views/HostOverlays.tsx");
  assert.match(overlays, /close: \(\) => dismissAs\("away"\)/);
  assert.match(overlays, /const dismiss = \(\) => dismissAs\("cancel"\)/);
});


// ------------------------------------------------------------------------------------------------ Step 4: kept writes

const INBOX = () => ({ ok: true, intent: "vci_in", decision: "inbox_ask", ask: "ask_in", effect: "external", before: ROW_BEFORE, after: ROW_AFTER, expires_at: 1 });

test("P2-1: a write waiting on Inbox let go with its lease (line reopened, lease_gone, rebound, away) is unknown_outcome; one confirmed here is unavailable", async () => {
  // The line to the hub opens again with the sheet open.
  for (const [prepare, said] of [
    [INBOX, "unknown_outcome"],
    [undefined, "unavailable"],
  ]) {
    let lineOpen = null;
    const h = hub(prepare ? { prepare } : {});
    const s = sheet();
    const c = contracts(h, s, { onLineOpen: (fn) => ((lineOpen = fn), () => {}) });
    const got = write(c);
    await flush();
    lineOpen();
    assert.deepEqual(await got, { ok: false, code: said }, `reopened: ${said}`);
    assert.equal(s.dones, 1);
    assert.deepEqual(h.commits().map((r) => r.args.decision), prepare ? [] : ["cancel"], "a kept write is never cancelled");
    c.close();
  }
  // Another call told the lease is gone with the sheet open.
  for (const [prepare, said] of [
    [INBOX, "unknown_outcome"],
    [undefined, "unavailable"],
  ]) {
    const h = hub(prepare ? { prepare } : {});
    const s = sheet();
    const c = contracts(h, s);
    const got = write(c);
    await flush();
    h.state.live.clear();
    assert.deepEqual(await c.call("tasks", "list", {}, {}), { ok: false, code: "unavailable" });
    assert.deepEqual(await got, { ok: false, code: said }, `lease_gone: ${said}`);
    c.close();
  }
  // Rebound while the Inbox sheet waits (a `changed` of a new generation): let go, kept, unknown_outcome.
  const h = hub({ prepare: INBOX, commit: () => ({ ok: false, code: "confirmation_required", pending: true }) });
  const s = sheet();
  const c = contracts(h, s);
  const got = write(c);
  await s.press("approve");
  assert.equal(s.waits, 1, "said Waiting");
  h.rebind("tasks", 4);
  assert.deepEqual(await got, { ok: false, code: "unknown_outcome" });
  assert.equal(c.lease, null, "the lease let go");
  assert.deepEqual(h.commits().map((r) => r.args.decision), ["approve"], "never cancelled");
  assert.equal(s.dones, 1);
  c.close();
});

test("P2-2: a resumed write's sheet waits for a fresh write's sheet to close, never taking it down", async () => {
  const slow = later();
  const h = hub({ resume: (st) => (st.lease === 1 ? [RESUMED] : []), commit: (a) => (a.intent === "vci_r" ? slow.p : { ok: true, rev: "5", data: { ...ROW_AFTER, rev: "5" } }) });
  const s = sheet();
  const c = contracts(h, s);
  const fresh = write(c);
  await flush();
  assert.equal(s.asked.length, 1, "the fresh write's sheet");
  assert.equal(s.asked[0].gate, "host");
  // The resumed write is still waiting on its Ask: its sheet is held back while the fresh one is open.
  slow.open({ ok: false, code: "confirmation_required", pending: true });
  await flush();
  assert.equal(s.asked.length, 1, "never shown over the fresh write's sheet");
  assert.equal(s.dones, 0, "the fresh sheet never taken down");
  await s.press("approve");
  assert.deepEqual(await fresh, { ok: true, rev: "5", data: { ...ROW_AFTER, rev: "5" } }, "the fresh write ran as confirmed");
  await flush();
  assert.equal(s.asked.length, 2, "shown once the fresh sheet closed");
  assert.equal(s.asked[1].gate, "inbox");
  assert.equal(s.waits, 1, "said Waiting");
  await s.press("cancel");
  assert.deepEqual(
    h.commits().map((r) => [r.args.intent, r.args.decision]),
    [
      ["vci_r", "approve"],
      ["vci_1", "approve"],
      ["vci_r", "cancel"],
    ],
  );
  c.close();

  // Let go while it waits for the fresh sheet: never shown.
  const slow2 = later();
  const h2 = hub({ resume: (st) => (st.lease === 1 ? [RESUMED] : []), commit: (a) => (a.intent === "vci_r" ? slow2.p : { ok: true, rev: "5", data: {} }) });
  const s2 = sheet();
  const c2 = contracts(h2, s2);
  const fresh2 = write(c2);
  await flush();
  slow2.open({ ok: false, code: "confirmation_required", pending: true });
  await flush();
  c2.close();
  assert.deepEqual(await fresh2, { ok: false, code: "unavailable" });
  await flush();
  assert.equal(s2.asked.length, 1, "the resumed sheet never shown after the mount closed");
});

test("M2: a lease dropped and opened again while the old lease's resume check is out still resumes under the new one", async () => {
  const slow = later();
  let n = 0;
  const h = hub({ resume: () => [RESUMED], commit: () => (++n === 1 ? slow.p : { ok: false, code: "confirmation_required", pending: true }) });
  const s = sheet();
  const c = contracts(h, s);
  c.prime();
  await flush();
  h.rebind("tasks", 2);
  c.prime();
  await flush();
  assert.deepEqual(
    h.commits().map((r) => r.args.lease),
    ["lease-1", "lease-2"],
    "checked again under the new lease, never skipped for the old one's check",
  );
  assert.equal(s.asked.length, 1, "shown under the new lease");
  // The old lease's check answers late: nothing more is shown, the new one's sheet stays.
  slow.open({ ok: false, code: "confirmation_required", pending: true });
  await flush();
  assert.equal(s.asked.length, 1);
  assert.equal(s.dones, 0);
  c.close();
  await flush();
  assert.equal(s.dones, 1);
});

// The app's own overlays and sheet, driven for real: compiled with a JSX factory that records each element's props
// (nothing drawn), on the browser build of Solid, so their handlers are pressed as the dialog would press them.
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const solid = await import(SOLID);

async function compiled(rel, stubs) {
  let text = asEnglish(readFileSync(resolve(SRC, rel), "utf8"), { tr: "" });
  for (const [spec, stand] of Object.entries(stubs)) {
    const re = new RegExp(`import\\s*\\{[^}]*\\}\\s*from\\s*"${spec.replace(/[.*+?^${}()|[\]\\/]/g, "\\$&")}";`);
    assert.match(text, re, `${rel} imports ${spec}`);
    text = text.replace(re, stand);
  }
  const options = { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__jsx", jsxFragmentFactory: "__frag" };
  const js = ts.transpileModule(text, { fileName: rel, compilerOptions: options }).outputText;
  assert.doesNotMatch(js, /from\s+"(?!file:)[^"]*"/, `${rel}: every import stood in for`);
  const dir = mkdtempSync(join(tmpdir(), "pill-f3-drawn-"));
  const file = join(dir, `${rel.replaceAll("/", "__")}.mjs`);
  writeFileSync(file, `const __frag = "Fragment";\nconst __jsx = (type, props, ...children) => ({ type, props: props ?? {}, children: children.flat() });\n${js}`);
  return import(pathToFileURL(file).href);
}

/** Every element of a recorded tree (props' elements too: a sheet's `foot`). */
function* walk(node) {
  if (!node || typeof node !== "object") return;
  if (Array.isArray(node)) {
    for (const n of node) yield* walk(n);
    return;
  }
  if (!("type" in node)) return;
  yield node;
  for (const v of Object.values(node.props)) if (v && typeof v === "object") yield* walk(v);
  yield* walk(node.children);
}

globalThis.__f3C = C;
const O = await compiled("views/HostOverlays.tsx", {
  "solid-js": `import { For, Show, createSignal } from ${JSON.stringify(SOLID)};`,
  "../kit/Sheet": 'const Sheet = "Sheet", Confirm = "Confirm";',
  "../kit/Button": 'const Btn = "Btn";',
  "../ui": 'const Ic = "Ic";',
  "./contracts": "const { effectWord, humanLabel, mutationFields, mutationSummary } = globalThis.__f3C;",
});

const MUT = (gate) => ({ slot: "tasks", contract: "work.items@1", op: "set_state", effect: "external", gate, before: ROW_BEFORE, after: ROW_AFTER, expiresAt: null });
/** The write's sheet as drawn now: its Sheet's props and its foot's Cancel. */
function drawn(o) {
  solid.flush();
  const el = [...walk(o.view())].find((n) => n.type === "Sheet" && String(n.props.class).includes("vw-ov-mutation"));
  assert.ok(el, "the write's sheet");
  const btns = [...walk(el.props.foot)].filter((n) => n.type === "Btn");
  assert.equal(btns.length, 2, "the owner-approved foot: Cancel and the action, nothing more");
  assert.deepEqual(btns[0].children, ["Cancel"]);
  return { open: el.props.open, onClose: el.props.onClose, onAway: el.props.onAway, cancel: btns[0].props.onClick };
}
/** A write's sheet opened on `o`, and the first press it hears. */
function opened(o, gate) {
  const prompt = o.mutation(MUT(gate));
  solid.flush();
  return { prompt, first: prompt.next() };
}

test("P1-1: the write's sheet: Back, a route switch or the View gone is `away`; for one waiting on Inbox, Close, Escape, a press outside and a swipe are too; only Cancel cancels it", async () => {
  const cases = [
    ["inbox", "close()", (o) => o.close(), "away"],
    ["inbox", "the address moved (onAway)", (o) => drawn(o).onAway(), "away"],
    ["inbox", "Close, Escape, outside, swipe (onClose)", (o) => drawn(o).onClose(), "away"],
    ["inbox", "its Cancel button", (o) => drawn(o).cancel(), "cancel"],
    ["host", "close()", (o) => o.close(), "away"],
    ["host", "the address moved (onAway)", (o) => drawn(o).onAway(), "away"],
    ["host", "Close, Escape, outside, swipe (onClose)", (o) => drawn(o).onClose(), "cancel"],
    ["host", "its Cancel button", (o) => drawn(o).cancel(), "cancel"],
  ];
  for (const [gate, how, act, said] of cases) {
    const o = O.makeOverlays();
    const { prompt, first } = opened(o, gate);
    assert.equal(drawn(o).open, true);
    act(o);
    assert.equal(await first, said, `${gate}, ${how}`);
    assert.equal(drawn(o).open, false, `${gate}, ${how}: taken down`);
    prompt.done();
  }
});

test("P1-1/P2-2: a write's sheet taken down by another: one waiting on Inbox is `away` (kept), one confirmed here `cancel`", async () => {
  const o = O.makeOverlays();
  const inbox = opened(o, "inbox");
  const host = opened(o, "host");
  assert.equal(await inbox.first, "away", "displaced: kept for its next showing");
  const next = opened(o, "inbox");
  assert.equal(await host.first, "cancel", "displaced: let go");
  // The frame's own asks never take a write's sheet down.
  assert.equal(await o.confirm({ title: "Sure?" }), false);
  assert.equal(drawn(o).open, true);
  o.close();
  assert.equal(await next.first, "away");
  for (const p of [inbox, host, next]) p.prompt.done();
});

test("P1-1: Sheet: an address change says `onAway` where given, else `onClose`; its own ways out say `onClose`", async () => {
  const moved = [];
  const K = await compiled("kit/Sheet.tsx", {
    "solid-js": `import { Show, createEffect, createMemo, onCleanup, onSettled, untrack } from ${JSON.stringify(SOLID)};`,
    "@ui-sdk/solid/alert-dialog": 'const AlertDialog = "AlertDialog", AlertDialogBackdrop = "AlertDialogBackdrop", AlertDialogContent = "AlertDialogContent", AlertDialogDescription = "AlertDialogDescription", AlertDialogTitle = "AlertDialogTitle";',
    "@ui-sdk/solid/dialog": 'const Dialog = "Dialog", DialogBackdrop = "DialogBackdrop", DialogClose = "DialogClose", DialogContent = "DialogContent", DialogTitle = "DialogTitle";',
    "../shell/refocus": "const refocus = () => {};",
    "../shell/focusBack": "const focusLost = () => true, focusNow = () => true, holdUndo = () => () => {}, raisesKeyboard = () => false;",
    "../ui": 'const Ic = "Ic";',
    "./Button": 'const Btn = "Btn";',
    "./Field": "const fieldId = (p) => `${p}-1`;",
    // K18's hook, as Back, Forward (`popstate`), a hash change or a route switch calls it.
    "./frame": "const addressMoved = () => false, addressNow = () => '', phone = () => true; const onAddressChange = (close) => void globalThis.__f3Moved.push(close);",
    "./leaving": "const useLeaving = () => {};",
    "./sheetDrag": "const sheetDrag = () => () => {};",
    "./Toast": 'const TOAST_HOST = "#toast";',
  });
  globalThis.__f3Moved = moved;
  const was = { document: globalThis.document, HTMLElement: globalThis.HTMLElement };
  globalThis.document ??= { activeElement: null };
  globalThis.HTMLElement ??= class {};
  try {
    const said = [];
    const draw = (props) => {
      moved.length = 0;
      let tree;
      const dispose = solid.createRoot((d) => {
        tree = K.Sheet({ open: true, title: "T", children: [], ...props });
        return d;
      });
      solid.flush();
      return { tree, dispose, address: () => moved.forEach((fn) => fn()) };
    };
    const a = draw({ onClose: () => said.push("close"), onAway: () => said.push("away") });
    a.address();
    assert.deepEqual(said, ["away"], "Back or a route switch: onAway");
    const dialog = [...walk(a.tree)].find((n) => n.type === "Dialog");
    // As the library says it: why it closes, and a way to keep it open.
    const closes = (d, reason, event) => {
      let kept = false;
      d.props.onOpenChange(false, { reason, event, cancel: () => void (kept = true) });
      return !kept;
    };
    for (const reason of ["escape-key", "outside-press", "close-press"]) assert.ok(closes(dialog, reason), reason);
    assert.deepEqual(said.splice(1), ["close", "close", "close"], "Escape, a press outside, Close: onClose");
    const grab = [...walk(a.tree)].find((n) => n.type?.name === "SheetGrab");
    grab.props.onDismiss();
    assert.deepEqual(said, ["away", "close"], "the phone's swipe down: onClose");
    a.dispose();
    said.length = 0;
    let out = false;
    const asked = [];
    const held = draw({ onClose: () => said.push("close"), canPressOut: (e) => (asked.push(e), out) });
    const kept = [...walk(held.tree)].find((n) => n.type === "Dialog");
    const press = { type: "pointerdown", timeStamp: 1 };
    assert.equal(closes(kept, "outside-press", press), false, "canPressOut says no: a press outside leaves it open");
    assert.deepEqual(asked, [press], "handed the press itself: when it was made is the sheet's to read");
    assert.deepEqual(said, []);
    assert.ok(closes(kept, "escape-key") && closes(kept, "close-press"), "Escape and Close still close it");
    out = true;
    assert.ok(closes(kept, "outside-press"), "asked at each press");
    assert.deepEqual(said, ["close", "close", "close"]);
    held.dispose();
    said.length = 0;
    const b = draw({ onClose: () => said.push("close") });
    b.address();
    assert.deepEqual(said, ["close"], "no onAway: onClose, as every sheet (K18)");
    b.dispose();
    const shut = draw({ open: false, onClose: () => said.push("close"), onAway: () => said.push("away") });
    shut.address();
    assert.deepEqual(said, ["close"], "closed: nothing");
    shut.dispose();
  } finally {
    globalThis.document = was.document;
    globalThis.HTMLElement = was.HTMLElement;
    if (was.document === undefined) delete globalThis.document;
    if (was.HTMLElement === undefined) delete globalThis.HTMLElement;
  }
});

// ------------------------------------------------------------------------------------------------ the screen

test("the host: writes go to the host's own sheet, never the frame's confirm; the screen wires it and mounts SetupHost", async () => {
  globalThis.__f3Host = { reads: [] };
  const [H] = await loadMany(["views/viewHost"], {
    "../sync": "const read = async (name, args) => (globalThis.__f3Host.reads.push({ name, args }), name === \"view_contract.open\" ? { lease: \"L\", generation: 1, slots: [] } : name === \"view_contract.prepare\" ? { ok: true, intent: \"vci_1\", decision: \"host_confirm\", effect: \"write\", before: null, after: { id: \"n\" }, expires_at: 1 } : name === \"view_contract.commit\" ? (args.decision === \"approve\" ? { ok: true, rev: \"1\", data: {} } : { ok: false, code: \"denied\" }) : { ok: false, code: \"confirmation_required\" }); const send = () => ({ answer: Promise.resolve({ ok: true }) }); const the = () => ({ onViewContractChanged: () => () => {}, onSidebarPageStoreChanged: () => () => {} });",
    "../kit/Toast": "const toast = () => {};",
    "../files/download": "const saveFileData = () => {};",
  });
  const base = { view: () => ({ id: "spg_1", version: 1 }), route: { get: () => ({}), set() {}, subscribe: () => () => {} }, menu: async () => null, select: async () => null, open() {} };
  // The frame's own confirm says yes: no write is approved by it.
  let framed = 0;
  const bare = H.makeHost({ ...base, confirm: async () => (framed++, true) });
  assert.deepEqual(await bare.contract.call("tasks", "set_state", { id: "a" }, { key: "k", expectedRev: "1" }), { ok: false, code: "denied" });
  assert.equal(framed, 0, "the frame's confirm is never asked for a write");
  const shown = [];
  const host = H.makeHost({ ...base, confirm: async () => true, mutation: (c) => (shown.push(c), { next: async () => "approve", busy() {}, waiting() {}, done() {} }) });
  assert.deepEqual(await host.contract.call("tasks", "set_state", { id: "a" }, { key: "k2", expectedRev: "1" }), { ok: true, rev: "1", data: {} });
  assert.equal(shown.length, 1);
  assert.ok(!globalThis.__f3Host.reads.some((r) => r.name === "view_contract.write"), "never view_contract.write");

  const screen = code("views/ViewScreen.tsx");
  assert.match(screen, /mutation: overlays\.mutation/);
  assert.match(screen, /import \{ SetupHost \} from "\.\.\/settings\/integrations\/SetupSheet";/);
  assert.match(screen, /<SetupHost \/>/);
  assert.doesNotMatch(code("views/contracts.ts"), /view_contract\.write/, "the host never names it");
  const overlays = code("views/HostOverlays.tsx");
  assert.match(overlays, /mutation\(c: MutationConfirm\): MutationPrompt/);
  assert.match(overlays, /held\(\) \? Promise\.resolve\(false\)/, "the frame's confirm never draws over a write's sheet");
  assert.doesNotMatch(overlays, /intent|ask_/, "the sheet is never handed the intent or the Ask");
  // The Bridge refuses `confirm: ""` and drops a label of no words (`" "`), so the host gets `confirm` left out, never
  // empty; the `|| "OK"` here is defense in depth (kit Confirm reads `ok: ""` as no action button at all).
  assert.match(overlays, /ok=\{confirmOf\(\)\?\.opts\.confirm \|\| "OK"\}/);
  assert.doesNotMatch(overlays, /opts\.confirm \?\? "OK"/);
});

test("a View's confirm label: words alone, or left out when none are left, so the host's sheet says OK, never a blank button", async () => {
  const { Bridge } = await load("sidebar-pages/bridge");
  const TOKEN = "ab".repeat(16);
  const win = { name: "frame" };
  const got = [];
  const b = new Bridge({ token: TOKEN, source: () => win, host: { confirm: (o) => (got.push(o), true) }, clock: fakeClock(), onHello() {}, onReady() {}, onFault() {}, onDirty() {}, onScroll() {}, onLeave() {} });
  const ch = new FakeChannel();
  assert.equal(b.handle({ source: win, data: { pill: TOKEN, t: "hello", kit: 1 }, ports: [ch.port2] }), true);
  const calls = [
    { title: "Delete?", confirm: " " },
    { title: "Delete?", confirmLabel: " \t\n " },
    { title: "Delete?", confirm: "\u200b\u202e" },
    { title: "Delete?", confirm: "  Delete  " },
    { title: "Delete?", confirm: "\u202eDelete" },
    { title: "Delete?", confirm: "" },
    { title: "Delete?" },
  ];
  calls.forEach((a, i) => ch.port2.onmessage({ data: structuredClone({ t: "call", id: i + 1, m: "confirm", a: [a] }) }));
  await flush();
  await flush();
  const reply = (id) => ch.port2.sent.find((m) => m.t === "reply" && m.id === id);
  for (const id of [1, 2, 3, 4, 5, 7]) assert.equal(reply(id)?.ok, true, `${id}: ${JSON.stringify(calls[id - 1])}`);
  assert.equal(reply(6)?.ok, false, "an empty label is refused");
  assert.equal(reply(6).error.code, "bad_args");
  assert.deepEqual(got, [{ title: "Delete?" }, { title: "Delete?" }, { title: "Delete?" }, { title: "Delete?", confirm: "Delete" }, { title: "Delete?", confirm: "Delete" }, { title: "Delete?" }], "no words: `confirm` left out, never blank");
  for (const o of got) assert.notEqual(o.confirm, "", "never an empty label");
});

test("the sheet's card: the item's own name heads it, its slot and id under it, each name said plainly", () => {
  for (const [raw, said] of [["tasks", "Tasks"], ["set_state", "Set state"], ["due_date", "Due date"], ["mark-read", "Mark read"], ["\u202eevil", "Evil"], ["", ""]]) assert.equal(C.humanLabel(raw), said, raw);
  const base = { slot: "tasks", contract: "work.items@1", op: "set_state", effect: "write", gate: "host", expiresAt: null };
  const titled = C.mutationSummary({ ...base, before: { id: "GH-142", rev: "1", title: "Ship F3", state: "open" }, after: { id: "GH-142", title: "Ship F3", state: "done" } });
  assert.deepEqual(titled, { heading: "Ship F3", headingField: "title", sub: ["Tasks", "GH-142"] });
  // A new row says so; a row with no name of its own is headed by the change; a name's hidden characters are gone.
  const made = C.mutationSummary({ ...base, slot: "notes", op: "put", before: null, after: { id: "k1", key: "theme", value: "dark" } });
  assert.deepEqual(made, { heading: "Put", headingField: null, sub: ["Notes", "k1", "New"] });
  const named = C.mutationSummary({ ...base, before: null, after: { id: 7, name: "A\u202eb\u200bc".padEnd(200, "x") } });
  assert.equal(named.headingField, "name");
  assert.ok(!/[\u202e\u200b]/.test(named.heading) && named.heading.length === 120 && named.heading.endsWith("…"), named.heading);
  assert.deepEqual(named.sub, ["Tasks", "7", "New"]);
  // The name is read from the row before when the change takes it away.
  assert.equal(C.mutationSummary({ ...base, before: { id: "x", subject: "Hello" }, after: { id: "x" } }).heading, "Hello");
  // A rename is headed by the name the item has now; the new one is the diff's.
  const renamed = C.mutationSummary({ ...base, op: "rename", before: { id: "f1", title: "Logo" }, after: { id: "f1", title: "Logo v2" } });
  assert.deepEqual([renamed.heading, renamed.headingField], ["Logo", "title"]);
  // Capped by code points: an emoji is never split into a lone surrogate.
  const emoji = C.mutationSummary({ ...base, before: null, after: { id: "\u{1F600}".repeat(50), title: "\u{1F680}".repeat(130) } });
  assert.equal(Array.from(emoji.heading).length, 120);
  assert.ok(!/[\uD800-\uDBFF](?![\uDC00-\uDFFF])|(?<![\uD800-\uDBFF])[\uDC00-\uDFFF]/.test(emoji.heading + emoji.sub.join("")), "no lone surrogate");
  assert.equal(Array.from(emoji.sub[1]).length, 40);
});

test("the change sheet's file: one card, a strip only when it does more than change data, never the raw table", () => {
  const overlays = code("views/HostOverlays.tsx");
  for (const part of ["vw-mcard", "vw-mflag", "vw-mhead", "vw-mdiff", "vw-mctx", "mutationSummary(a.c)", "humanLabel(f.field)", "f.field !== summary().headingField"]) assert.ok(overlays.includes(part), part);
  for (const gone of ["<Facts", "\"Changed\"", ">Changed<", ">Unchanged<", "vw-code", "Contract"]) assert.ok(!overlays.includes(gone), gone);
  assert.match(overlays, /a\.c\.effect !== "write" \? \[effectWord\(a\.c\.effect\)\]/, "a routine write has no strip");
  assert.match(overlays, /const ARM_MS = 500;/);
  const css = readFileSync(resolve(SRC, "design/views.css"), "utf8");
  const flag = css.slice(css.indexOf(".vw-mflag[data-danger]"), css.indexOf("}", css.indexOf(".vw-mflag[data-danger]")));
  assert.ok(flag.includes("color: var(--u-fault)") && !/border|background/.test(flag), "danger is the strip's words alone");
});

test("Data sources: a slot's heading is its name, said plainly", () => {
  for (const [raw, said] of [["tasks", "Tasks"], ["findings", "Findings"], ["security_findings", "Security findings"], ["a--b", "A b"], ["x\u0007y", "Xy"]]) assert.equal(S.slotLabel(raw), said, raw);
});

// ------------------------------------------------------------------------------------------------ Data sources

const ANSWER = {
  page: "spg_1",
  slots: [
    {
      slot: "tasks",
      contract: "work.items@1",
      declared_mode: "read_write",
      optional: false,
      bound: { choice: "c2", source: "integration", label: "GitHub · Work", mode: "read_only", generation: 2, step_up: { integration: "github", profile: "prf_work" } },
      choices: [
        { choice: "c1", source: "kept_in_pill", label: "Kept in Pill", modes: ["read_only", "read_write"], step_up: { integration: "github", profile: "prf_x" } },
        { choice: "c2", source: "integration", label: "GitHub · Work", modes: ["read_only"], step_up: { integration: "github", profile: "prf_work" } },
        { choice: "c3", source: "integration", label: "Linear\u0007 · Acme", modes: ["read_only"], step_up: { integration: "linear", profile: "" } },
        { choice: "c4", source: "integration", label: "Jira", modes: ["read_only"], step_up: { integration: "jira/../x", profile: "p" } },
      ],
      connectable: [
        { integration: "gitlab", label: "GitLab\u0000" },
        { integration: "gitlab", label: "Twice" },
        { integration: "", label: "No id" },
        { integration: "a b", label: "Spaced" },
        { label: "Missing" },
        "nonsense",
        { integration: "asana" },
      ],
    },
    { slot: "notes", contract: "work.items@1", declared_mode: "read_only", bound: null, choices: [{ choice: "n1", source: "integration", label: "GitHub · Home", modes: ["read_only"], step_up: { integration: "github", profile: "prf_home" } }], connectable: "nope" },
  ],
};

test("Data sources: connectable and step_up parsed, malformed dropped; a step up only for a View that writes", () => {
  const [tasks, notes] = S.slotsOf(ANSWER);
  assert.deepEqual(tasks.connectable, [{ integration: "gitlab", label: "GitLab" }, { integration: "asana", label: "asana" }], "once each, ids held to their shape, words cleaned");
  assert.deepEqual(notes.connectable, []);
  assert.deepEqual(tasks.bound.stepUp, { integration: "github", profile: "prf_work" });
  assert.deepEqual(tasks.choices.map((c) => c.stepUp), [null, { integration: "github", profile: "prf_work" }, null, null], "Kept in Pill has none; an empty profile or an odd id is dropped");
  assert.equal(tasks.choices[2].label, "Linear · Acme");
  assert.deepEqual(S.stepUpsOf(tasks), [{ integration: "github", profile: "prf_work", label: "GitHub · Work" }], "the bound one, once");
  assert.deepEqual(S.stepUpsOf(notes), [], "a read-only View is never offered writes");
  // Connect names no level, so the sheet starts at the highest offered (startLevel -> defaultLevel); Allow writes signs
  // the same profile in again at the standard level.
  assert.deepEqual(S.connectAsk(tasks.connectable[0], "prj_1"), { integration: "gitlab", project: "prj_1" });
  assert.deepEqual(S.connectAsk(tasks.connectable[0], null), { integration: "gitlab" });
  assert.ok(!("level" in S.connectAsk(tasks.connectable[0], null)), "no level: the sheet's own default applies");
  assert.deepEqual(S.stepUpAsk(S.stepUpsOf(tasks)[0], "prj_1"), { integration: "github", again: "prf_work", level: "standard", project: "prj_1" });
  // F2's words unchanged by them.
  assert.deepEqual(S.slotFacts(tasks)[1], { k: "Source", v: "GitHub · Work" });
});

test("Data sources' file: Connect and Allow writes open the app's sign-in sheet, read the slots again once done, in tokens", () => {
  const sheet = code("views/DataSourcesSheet.tsx");
  assert.match(sheet, /openSetup\(\{ \.\.\.connectAsk\(c, project\(\)\), onDone: \(\) => void load\(\) \}\)/);
  assert.match(sheet, /openSetup\(\{ \.\.\.stepUpAsk\(s, project\(\)\), onDone: \(\) => void load\(\) \}\)/);
  assert.match(sheet, /props\.view\.project \?\? null/);
  for (const part of ["slot.connectable", "stepUpsOf(slot)", "vw-ledger", "vw-lrow", "vw-card", "slotLabel(slot.slot)"]) assert.ok(sheet.includes(part), part);
  const words = [...sheet.matchAll(/>\s*([A-Z][^<>{}]*?)\s*</g)].map((m) => m[1]);
  for (const w of ["Connect", "Allow writes", "None", "Add a source", "No sources available"]) assert.ok(words.includes(w), w);
  // A plain sheet: no contract name, no internal words, Allow writes beside its own source and never inside its button.
  for (const gone of ["slotFacts(", "<Facts", "Unbound", "In use", "Not connected", "vw-code"]) assert.ok(!sheet.includes(gone), gone);
  assert.doesNotMatch(sheet, /<button[^>]*>(?:(?!<\/button>)[\s\S])*Allow writes/, "Allow writes is never inside a source's button");
  assert.doesNotMatch(sheet, /kind="quiet"/, "real buttons, never ghost text");
  // A source bound but no longer offered (revoked, removed, locked) is said, checked, above None; never a silent None.
  assert.match(sheet, /slot\.bound && !current\(slot\) \? slot\.bound : null/);
  for (const part of ["vw-unavail-row", '"Unavailable"', '"Not available"']) assert.ok(sheet.includes(part), part);
  assert.doesNotMatch(sheet, /aria-label="Selected"/, "selection is aria-current's to say");
  assert.doesNotMatch(sheet, /aria-label=\{`[^`]*\$\{slot\.slot\}/, "labels say the slot plainly");
  for (const w of words) assert.ok(!/[.!?]$/.test(w) && w.split(" ").length <= 3, w);
  // Never to the frame: the host's files name neither.
  for (const f of ["views/viewHost.ts", "views/contracts.ts"]) assert.doesNotMatch(code(f), /connectable|step_up|stepUp/, f);
});
