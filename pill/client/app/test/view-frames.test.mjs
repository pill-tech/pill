// `inViewFrames` (view-frames.mjs), against a stand-in browser: a frame that never answers is given up on, not waited
// for until the test's own timeout, and the others are still asked.

import { test } from "node:test";
import assert from "node:assert/strict";
import { inViewFrames } from "./view-frames.mjs";

const frame = (targetId) => ({ targetId, type: "iframe", url: `http://127.0.0.1/sandbox/frame#${targetId}` });

/** A browser of these targets; `answer(targetId)` is what evaluating in one gives. `attached`: each attach, in order. */
function browser(targets, answer) {
  const attached = [];
  const cdp = async (method, params, session) => {
    if (method === "Target.getTargets") return { targetInfos: targets };
    if (method === "Target.attachToTarget") {
      attached.push(params.targetId);
      return { sessionId: `session of ${params.targetId}` };
    }
    assert.equal(method, "Runtime.evaluate");
    return answer(session.replace("session of ", ""));
  };
  return { cdp, attached };
}
const says = (value) => ({ result: { value } });

test("every view's frame is asked, each attached once; no other target is", async () => {
  const app = browser([frame("a"), { targetId: "page", type: "page", url: "http://127.0.0.1/sandbox/frame" }, { targetId: "ad", type: "iframe", url: "http://127.0.0.1/other" }, frame("b")], (id) => says(id));
  const sessions = new Map();
  assert.deepEqual(await inViewFrames(app, "x", sessions), ["a", "b"]);
  assert.deepEqual(await inViewFrames(app, "x", sessions), ["a", "b"]);
  assert.deepEqual(app.attached, ["a", "b"]);
});

test("a frame that never answers is passed over in the time given, and attached anew when next asked", { timeout: 5_000 }, async () => {
  let silent = true;
  const app = browser([frame("old"), frame("new")], (id) => (id === "old" && silent ? new Promise(() => {}) : says(id)));
  const sessions = new Map();
  assert.deepEqual(await inViewFrames(app, "x", sessions, 20), ["new"]);
  silent = false;
  assert.deepEqual(await inViewFrames(app, "x", sessions, 20), ["old", "new"]);
  assert.deepEqual(app.attached, ["old", "new", "old"]);
});

test("a frame gone since it was listed is passed over", async () => {
  const app = browser([frame("gone"), frame("here")], (id) => {
    if (id === "gone") throw new Error("No session with given id");
    return says(id);
  });
  assert.deepEqual(await inViewFrames(app, "x", new Map()), ["here"]);
});
