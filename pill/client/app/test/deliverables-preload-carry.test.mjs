// Carries pressed before a pinned file loads (`itm_01MA6PWSN5KW9E1S3N1RWZ67M7`): an ask's Approve or Request changes
// pressed while the file's bytes still mint, or with its machine away, still carries the member's drafts and held
// edits (read from the hub, `readStartFacts`); a file with 100+ older sent notes still counts every newer draft; and
// the read never leaves a press waiting, a throw while mapping included.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (f) => readFileSync(resolve(SRC, f), "utf8");
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`\\])\/\/.*$/gm, "$1");

const pins = await load("asks/askPin");
const facts = await load("deliverables/startFacts");
const reader = await load("deliverables/readStartFacts", {
  "../sync": "const status = () => globalThis.__status();",
  "./hubBridge":
    "const getDeliverable = (id) => globalThis.__hub.get(id); const listRevisions = (id, a) => globalThis.__hub.revisions(id, a); const listNotes = (id, a) => globalThis.__hub.notes(id, a); const listAllNotes = listNotes; const hubHoldsEdits = () => true;",
  "./returnedEdits": "const returnedRevision = () => null;",
});

const ME = { kind: "member", member: "mem_me" };
const rev = (id, seq) => ({ id, seq, deliverable: "del_1", state: "committed" });
const note = (id, batch_state, member = "mem_me") => ({ id, batch_state, author: { kind: "member", member } });
const detail = (over = {}) => ({ deliverable: { id: "del_1", name: "Report.md", project: "prj_1", archived: false, source: { kind: "hub" } }, head: rev("rev_3", 3), proposed: [], proposed_count: 0, notes: { open: 0, resolved: 0, drafts: 0 }, ...over });
const HELD = { from: "rev_2", from_seq: 2, to: "rev_3", to_seq: 3, revisions: ["rev_3"] };

describe("Ask Focus: an answer pressed before a pinned file loads", () => {
  test("a loaded file carries as it told it; one not loaded is read from the hub, never dropped", async () => {
    const asked = [];
    const loaded = new Map([["del_a", { draftIds: ["dnt_a1"], edits: null, head: { id: "rev_a2" } }]]);
    const out = await pins.pinCarries(["del_a", "del_b"], (id) => loaded.get(id), async (id) => {
      asked.push(id);
      return { draftIds: ["dnt_b1", "dnt_b2"], edits: { fromRevision: "rev_b1" }, head: { id: "rev_b3" } };
    });
    assert.deepEqual(asked, ["del_b"], "only the file not loaded is read");
    // Drafts and held edits only: never the head a read found, so a yes never approves a revision committed since the
    // pin was read and checked (`#30488` P2-1, `#29370`).
    assert.deepEqual(out.get("del_a"), { draftIds: ["dnt_a1"], edits: false });
    assert.deepEqual(out.get("del_b"), { draftIds: ["dnt_b1", "dnt_b2"], edits: true });
    // What the answer then sends: the drafts of both files, and the held edits asked back.
    const plan = pins.carryPlan({ verdict: "no", lead: null, draftIds: ["del_a", "del_b"].flatMap((d) => out.get(d).draftIds) });
    assert.deepEqual(plan, { attached_note_ids: ["dnt_a1", "dnt_b1", "dnt_b2"] });
    assert.ok(["del_a", "del_b"].some((d) => out.get(d).edits), "return_edits asked for");
  });

  test("a read that fails, refuses or says nothing adds nothing; the answer goes on", async () => {
    const out = await pins.pinCarries(["del_x", "del_y"], () => undefined, async (id) => {
      if (id === "del_x") throw new Error("machine away");
      return null;
    });
    assert.equal(out.size, 0);
  });

  test("AskPin's carry checks a yes, then reads every file not loaded before it plans; the head approved is the pin's", () => {
    const a = code(read("asks/AskPin.tsx"));
    const carry = a.slice(a.indexOf("const carry = async"), a.indexOf("const clean = "));
    // The reads of every file go in one wait (Wave Instant-Client, #33256); the replies that wait ride IN the review
    // (`replies`, #36396 B1), never posted one by one ahead of it.
    assert.match(carry, /const files = await pinCarries\(\s*pins\(\)\.map\(\(p\) => p\.deliverable\),\s*\(id\) => loaded\(\)\.get\(id\),\s*\(id\) => readStartFacts\(id, undefined, false\),\s*\);/);
    // Taken for this answer (#36396 Review 1 P2-1): a Send of the same file meanwhile never carries them too.
    assert.match(carry, /const replies = pins\(\)\.map\(\(p\) => takeBatchReplies\(p\.deliverable\)\);/);
    assert.doesNotMatch(carry, /flushReplies\(/, "no reply is posted on its own before the review");
    const at = (s) => carry.indexOf(s);
    assert.ok(at("await confirmYes()") > 0, "a yes is checked with the hub first (`#29370`)");
    assert.ok(at("await confirmYes()") < at("pinCarries") && at("pinCarries") < at("takeBatchReplies(") && at("takeBatchReplies(") < at("carryPlan("), "the check, then the reads and the replies, then the plan");
    // The revision approved: the head as it is here (main's `#29370` rule), never one a pre-load read found.
    assert.match(carry, /head: livePinOf\(l\.pin, loaded\(\)\.get\(l\.pin\.deliverable\), me\(\)\)\.pin\.head_revision \?\? loaded\(\)\.get\(l\.pin\.deliverable\)\?\.head\?\.id \?\? l\.pin\.head_revision \?\? null/);
    assert.doesNotMatch(carry, /files\.get\([^)]*\)\?\.head/, "a pre-load read never names the revision approved");
    assert.match(carry, /draftIds: pins\(\)\.flatMap\(\(p\) => \[\.\.\.\(files\.get\(p\.deliverable\)\?\.draftIds \?\? \[\]\)\]\)/);
    assert.doesNotMatch(carry, /loaded\(\)\.get\(p\.deliverable\)\?\.(draftIds|edits)/, "never only what the file told on load");
  });
});

describe("the member's own drafts, past 100 older sent notes", () => {
  const sent = Array.from({ length: 100 }, (_, i) => note(`dnt_0${String(i).padStart(3, "0")}`, "sent"));
  const drafts = [note("dnt_1001", "draft"), note("dnt_1002", "draft")];

  test("the long list (oldest hundred) misses them; laid in from their own read, every one is counted", () => {
    assert.equal(facts.ownDrafts(sent, ME).length, 0, "the gap: the capped list holds no draft");
    const all = facts.withOwnDrafts(sent, drafts);
    assert.equal(all.length, 102);
    assert.deepEqual(facts.ownDrafts(all, ME).map((n) => n.id), ["dnt_1001", "dnt_1002"]);
    assert.deepEqual(all.slice(-2).map((n) => n.id), ["dnt_1001", "dnt_1002"], "in the hub's order");
  });

  test("a draft in both reads is there once; with no read of drafts, the list as it was", () => {
    const list = [note("dnt_01", "sent"), note("dnt_02", "draft")];
    assert.deepEqual(facts.withOwnDrafts(list, [note("dnt_02", "draft"), note("dnt_03", "draft")]).map((n) => n.id), ["dnt_01", "dnt_02", "dnt_03"]);
    assert.deepEqual(facts.withOwnDrafts(list, null).map((n) => n.id), ["dnt_01", "dnt_02"]);
    assert.deepEqual(facts.withOwnDrafts(list, []).map((n) => n.id), ["dnt_01", "dnt_02"]);
  });

  test("DeliverableView reads the member's drafts on their own and counts them with the shared helpers (M3)", () => {
    const v = code(read("deliverables/DeliverableView.tsx"));
    // A card (`inline`) skips it, as it skips the open and resolved reads: no card host carries drafts (`#30488` m1).
    assert.match(v, /listAllNotes\(t\.id, threads \? \{ limit: NOTES_WITH_REPLIES_MOST, include_replies: true \} : \{ limit: 100 \}\),\s*card \? Promise\.resolve\(null\) : listAllNotes\(t\.id, \{ batch_state: "draft", limit: OWN_DRAFTS_MOST \}\)\.catch\(\(\) => null\),/);
    assert.match(v, /setNotes\(withOwnDrafts\(ns\.notes \?\? \[\], mine\?\.notes\)\.map\(/);
    assert.match(v, /setRevisions\(mergeRevisions\(detail, revs\.revisions \?\? \[\], patched\?\.revisions \?\? \[\]\)\);/);
    assert.equal((v.match(/ownDrafts\(untrack\(notes\), me\(\)\)/g) ?? []).length, 2, "tellLoaded and Start thread");
    assert.doesNotMatch(v, /n\.batch_state === "draft"/, "the predicate lives once, in startFacts");
    assert.equal(facts.OWN_DRAFTS_MOST, 64, "the hub's DRAFTS_PER_AUTHOR_MOST");
  });

  test("revisions merge alike before and after load: list, proposals, head, each once, newest first; Compare's summaries over them", () => {
    const d = detail({ proposed: [rev("rev_4", 4)] });
    assert.deepEqual(facts.mergeRevisions(d, [rev("rev_1", 1), rev("rev_3", 3)]).map((r) => r.id), ["rev_4", "rev_3", "rev_1"]);
    const m = facts.mergeRevisions(d, [rev("rev_1", 1)], [{ ...rev("rev_1", 1), change_set_summary: { changes: 2 } }, { ...rev("rev_0", 0) }]);
    assert.deepEqual(m.map((r) => r.id), ["rev_4", "rev_3", "rev_1", "rev_0"]);
    assert.deepEqual(m.find((r) => r.id === "rev_1").change_set_summary, { changes: 2 });
    assert.deepEqual(facts.startFactsOf({ detail: d, revisions: [rev("rev_1", 1)], notes: [], me: ME, holdsEdits: true, returned: null }).revisions, facts.mergeRevisions(d, [rev("rev_1", 1)]));
  });
});

describe("readStartFacts: what waits, read from the hub, never a press left waiting", () => {
  const hub = (over = {}) => {
    const calls = [];
    globalThis.__hub = {
      get: async (id) => (calls.push(["get", id]), detail({ held_edits: HELD })),
      revisions: async (id, a) => (calls.push(["revisions", id, a]), { revisions: [rev("rev_2", 2)] }),
      notes: async (id, a) => (calls.push(["notes", id, a]), { notes: [note("dnt_9", "draft"), note("dnt_8", "draft", "mem_other")] }),
      ...over,
    };
    globalThis.__status = () => ({ member: "mem_me" });
    return calls;
  };

  test("the member's drafts (64 at most, theirs only), the held edits and the head", async () => {
    const calls = hub();
    const f = await reader.readStartFacts("del_1");
    assert.deepEqual(f.draftIds, ["dnt_9"]);
    assert.equal(f.edits?.fromRevision, "rev_2");
    assert.equal(f.head.id, "rev_3");
    assert.deepEqual(calls.find(([k]) => k === "notes")[2], { batch_state: "draft", limit: 64 });
  });

  test("M1: a throw while mapping is null, never a rejection", async () => {
    hub();
    globalThis.__status = () => {
      throw new Error("boom");
    };
    assert.equal(await reader.readStartFacts("del_1"), null);
  });

  test("a refused read is null; a hub that never answers is null once the wait is up", async () => {
    hub({ get: async () => Promise.reject(new Error("offline")) });
    assert.equal(await reader.readStartFacts("del_1"), null);
    hub({ get: () => new Promise(() => {}) });
    const t0 = Date.now();
    assert.equal(await reader.readStartFacts("del_1", 30), null);
    assert.ok(Date.now() - t0 < 2_000);
    assert.equal(reader.START_READ_MS, 5_000);
  });
});
