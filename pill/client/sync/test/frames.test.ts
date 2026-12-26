// The frame files: one example of every frame, both ways, written by the
// hub's side (`pill-proto`, `client.rs`). Each is read and written back the
// same here. A frame or a field the hub writes and this side does not know
// fails; so does a frame this side knows that has no file.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { resolve } from "node:path";

import { CLIENT_FIELDS, HUB_FIELDS, SLIM_THREAD, SLIM_WHEN_SET, cut, keyOf, messageSender, readClient, readHub, writeFrame } from "../src/frames.js";
import type { Pieces, OnePiece } from "../src/frames.js";
import { decode, encode } from "../src/wire.js";
import { PILL } from "./hub.js";

const DIR = resolve(PILL, "client/sync/frames");

test("every frame in the files is read and written back the same", async () => {
  const files = readdirSync(DIR).filter((f) => f.endsWith(".json")).sort();
  assert.ok(files.length >= 23, `only ${files.length} frame files`);
  const seen = { client: new Set<string>(), hub: new Set<string>() };
  for (const file of files) {
    const text = readFileSync(resolve(DIR, file), "utf8").trimEnd();
    const parsed = JSON.parse(text);
    const side = file.startsWith("client-") ? "client" : "hub";
    const frame = side === "client" ? readClient(parsed) : readHub(parsed);
    assert.notEqual(frame.t, "unknown", `${file}: \`${parsed.t}\` is not a frame this side knows`);
    assert.equal(writeFrame(frame as never), text, `${file} is not written back the same`);
    seen[side].add(frame.t);
    // On the line too: what a client sends, and what it reads.
    if (side === "client") {
      const bytes = encode(frame as never);
      assert.deepEqual([bytes[0], bytes[1]], [1, 0]);
      assert.equal(new TextDecoder().decode(bytes.subarray(2)), text);
    } else {
      const message = new Uint8Array([1, 0, ...new TextEncoder().encode(text)]);
      assert.equal(writeFrame((await decode(message)).frame), text);
    }
  }
  assert.deepEqual([...seen.client].sort(), Object.keys(CLIENT_FIELDS).sort(), "a client frame has no file");
  assert.deepEqual([...seen.hub].sort(), Object.keys(HUB_FIELDS).sort(), "a hub frame has no file");
});

test("a frame or a field this side does not know is left out, and a message it cannot read is refused", async () => {
  assert.deepEqual(readHub({ t: "from_a_later_hub", x: 1 }), { t: "unknown" });
  // A View's slot changed (F2): its five fields alone, never a row or a source the hub did not mean to send.
  assert.deepEqual(readHub({ t: "view_contract_changed", page: "spg_1", slot: "tasks", seq: 4, kind: "reset", generation: 2, rows: [{ id: "a" }], provider: "acme" }), {
    t: "view_contract_changed",
    page: "spg_1",
    slot: "tasks",
    seq: 4,
    kind: "reset",
    generation: 2,
  });
  // How a sign-in's catchers stand: its four fields alone, never a return or a `state` token beside them.
  assert.deepEqual(readHub({ t: "oauth_capture", account: "codex", state: "caught", port: 1455, query: "code=c&state=s" }), { t: "oauth_capture", account: "codex", state: "caught", port: 1455 });
  assert.deepEqual(readHub({ t: "oauth_capture", flow_id: "rmo_1", state: "none" }), { t: "oauth_capture", flow_id: "rmo_1", state: "none" });
  assert.deepEqual(readHub({ t: "pong", n: 3, later: true }), { t: "pong", n: 3 });
  const deflated = new Uint8Array(
    await new Response(
      new Blob([new TextEncoder().encode(JSON.stringify({ t: "caught_up", rev: 7 }))]).stream().pipeThrough(new CompressionStream("deflate-raw")),
    ).arrayBuffer(),
  );
  const read = await decode(new Uint8Array([1, 1, ...deflated]));
  assert.deepEqual(read.frame, { t: "caught_up", rev: 7 });
  await assert.rejects(decode(new Uint8Array([2, 0, 123, 125])), /version 2/);
  await assert.rejects(decode(new Uint8Array([1, 0x80, 123, 125])), /flags/);
  await assert.rejects(decode(new Uint8Array([1, 0, 110])), /not JSON/);
  // A message that inflates past the bound is refused.
  const big = new Uint8Array(
    await new Response(new Blob([new Uint8Array(70_000)]).stream().pipeThrough(new CompressionStream("deflate-raw"))).arrayBuffer(),
  );
  await assert.rejects(decode(new Uint8Array([1, 1, ...big]), 65_536), /inflates past/);
});

test("a past-sessions folder the hub tags `session_source` is held, and goes, as a `source`", async () => {
  const { Copy } = await import("../src/copy.js");
  const copy = new Copy();
  copy.beginCatchUp();
  const row = { node: "nod_1", path: "~/sessions", name: "", format: { kind: "open" }, sessions: 0, indexed: 0, state: { kind: "indexing" }, rev: 8, created_rev: 8 };
  copy.applyRows({ t: "rows", changes: [{ change: "put", row: { kind: "session_source", row } }] } as never);
  copy.caughtUp(8);
  assert.deepEqual(copy.get("source", "nod_1:~/sessions"), row);
  assert.equal(copy.get("session_source", "nod_1:~/sessions"), undefined);
  copy.applyRows({ t: "rows", from: 8, to: 9, changes: [{ change: "gone", row: { kind: "session_source", id: "nod_1:~/sessions" }, rev: 9 }] } as never);
  assert.equal(copy.get("source", "nod_1:~/sessions"), undefined);
});

test("the one-of-a-kind rows are held under their kind, as the hub keys them", () => {
  // The hub keys these by a constant (`AnyRow::key`): no field of theirs names them.
  assert.equal(keyOf("workspace", { name: "pill.dev" }), "workspace");
  assert.equal(keyOf("dictation", { transcription: { mode: "off" }, vocab: [], rev: 3 }), "dictation");
});

test("a thread row cut for a list keeps the hub's fields: the same list as `pill_proto::client::SLIM_THREAD`, who a running turn is for among them", () => {
  const rust = readFileSync(resolve(PILL, "crates/proto/src/client.rs"), "utf8");
  const list = (name: string) => {
    const body = rust.match(new RegExp(`pub const ${name}: &\\[&str\\] = &\\[([^\\]]*)\\];`))?.[1];
    assert.ok(body, `${name} in client.rs`);
    return [...body.matchAll(/"([a-z_]+)"/g)].map((m) => m[1]);
  };
  assert.deepEqual([...SLIM_THREAD], list("SLIM_THREAD"));
  assert.deepEqual([...SLIM_WHEN_SET], list("SLIM_WHEN_SET"));
  // A member's own turn with Hive takes none of Hive's room: a list counts a role's threads as the hub does only with it.
  const member = { kind: "member", member: "mem_01JD0000000000000000000003" };
  assert.deepEqual(cut({ id: "thr_1", state: "running", turn_by: member, paths: ["/x"] }), { id: "thr_1", state: "running", turn_by: member });
  assert.deepEqual(cut({ id: "thr_1", state: "warm" }), { id: "thr_1", state: "warm" });
  // The turn over, the hub still holds who it was for; a list has no use for it, so the cut row leaves it out.
  for (const state of ["warm", "asleep", "queued"]) assert.deepEqual(cut({ id: "thr_1", state, turn_by: member }), { id: "thr_1", state });
  // When a person wrote in it stays at rest (G15): what a list reads in place of `turn_by` once the turn is over.
  for (const state of ["running", "warm", "asleep", "queued"]) {
    assert.equal(cut({ id: "thr_1", state, turn_by: member, joined_at: 1_000 }).joined_at, 1_000, state);
    assert.equal(cut({ id: "thr_1", state, project_setup: true }).project_setup, true, state);
  }
});

test("a thread cut to what a list draws keeps its Assistant tag where it has one, and leaves it out where none", () => {
  const tag = { session_context: "message_assistant", contact_id: "ctc_01JD0000000000000000000012", contact_name: "Noor", contact_tier: "trusted", line: "iMessage", agent: false, stored: true, reads: true };
  const row = { id: "thr_01JD0000000000000000000001", title: "Lisbon flights", origin: { kind: "channel", channel: "iMessage", contact: tag.contact_id }, assistant: tag, versions: [] };
  assert.deepEqual(cut(row).assistant, tag);
  assert.ok(!("versions" in cut(row)), "a field a list does not draw is cut");
  assert.ok(!("assistant" in cut({ ...row, assistant: null })), "an empty tag is left out");
  assert.ok(!("assistant" in cut({ id: row.id, title: "Plan the launch" })));
  // The hub's file says the same.
  const file = JSON.parse(readFileSync(resolve(DIR, "hub-rows-catch-up-assistant-slim.json"), "utf8"));
  assert.deepEqual(file.changes[0].row.row.assistant, tag);
});

test("a group message's sender comes through a piece whole: who sent it, and what the hub called them", () => {
  const entry = { kind: "message", from: { kind: "contact", contact: "ctc_01ARZ3NDEKTSV4RRFFQ69G5FAV" }, text: "Dinner at 8", mentions: [], via: "imessage", via_from: { kind: "phone", address: "+15550100" }, sender_name: "Maya" };
  const many = readHub(JSON.parse(JSON.stringify({ t: "pieces", thread: "thr_g", after: 0, pieces: [{ seq: 1, at: 1, block: 1, entry, extra: 1 }] }))) as Pieces;
  assert.deepEqual(many.pieces[0]!.entry, entry);
  assert.equal("extra" in many.pieces[0]!, false);
  const one = readHub({ t: "piece", thread: "thr_g", p: { seq: 2, at: 2, block: 2, entry } }) as OnePiece;
  assert.deepEqual(messageSender(one.p.entry), { via_from: { kind: "phone", address: "+15550100" }, sender_name: "Maya" });
  // An older node's message says neither, and nothing is made up for it.
  assert.deepEqual(messageSender({ kind: "message", text: "hi" }), {});
  assert.deepEqual(messageSender({ kind: "message", via_from: { kind: "phone" }, sender_name: "" }), {});
  assert.deepEqual(messageSender(undefined), {});
});
