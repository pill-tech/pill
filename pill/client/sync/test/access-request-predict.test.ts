// What an answered integration access request draws ahead of the hub's answer (src/predict.ts): an open one leaves the copy
// at once, as an ask does; anything else draws nothing, and nothing of what the answer gives is ever drawn (the level is
// the hub's to hold down).

import { test } from "node:test";
import assert from "node:assert/strict";

import { PREDICT } from "../src/predict.js";
import type { Json, Row } from "../src/frames.js";

const ID = "irq_1";
const KIND = "integration_access_request";
const predict = (args: Json, row?: Row) =>
  PREDICT["integration.resolve_access_request"]!(args, { id: "cmd_1", member: "mem_me", now: 1_000, all: () => [], get: (kind, key) => (kind === KIND && key === ID ? row : undefined) });
const request = (more: Row = {}): Row => ({ id: ID, integration_id: "github", place: { kind: "project", project: "prj_1" }, thread: "thr_1", requested_tier: "standard", ...more });

test("an open request leaves the copy at once, whatever the answer, and nothing else is drawn", () => {
  for (const decision of ["grant_to_project", "allow_once", "deny"]) {
    assert.deepEqual(predict({ request: ID, decision }, request()), [{ kind: KIND, key: ID, row: null }], decision);
    assert.deepEqual(predict({ request: ID, decision, enable_proxy: true }, request({ state: "open" })), [{ kind: KIND, key: ID, row: null }], decision);
  }
});

test("one answered already, not in the copy, or not named draws nothing", () => {
  assert.deepEqual(predict({ request: ID, decision: "deny" }, request({ state: "answered" })), []);
  assert.deepEqual(predict({ request: "irq_other", decision: "deny" }, request()), []);
  assert.deepEqual(predict({ request: ID, decision: "deny" }), []);
  assert.deepEqual(predict({ decision: "deny" }, request()), []);
  assert.deepEqual(predict(null, request()), []);
});
