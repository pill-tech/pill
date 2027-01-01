// NI-W7: metered media and 3D renders in a thread. The words a render's card and its background row say are pure
// (`thread/mediaRender.ts`) and read here as they are: the progress readout, the cost token, the pre-flight ledger, the
// state chip, what Approve and Cancel send, and which renders the background group holds. The cards and the
// surface's working-asset banner and strip are drawn on the server through Vite by the lab (test/media-render-lab.mjs)
// with the hub stood in; the wiring that needs a page is held to its source: the thread's cards and tray rows, a working
// asset kept off the Deliverables menu, the calls that read a thread's files again, and the surface's banner region.

import { test, after, describe } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { load, loadMany } from "./ts.mjs";
import { SRC, labServer } from "./media-render-lab.mjs";

const source = (path) => readFileSync(resolve(SRC, path), "utf8");
/** A file's source without its comments. */
const code = (path) => source(path).replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`\\])\/\/[^\n]*/g, "$1");

const M = await load("thread/mediaRender");
const P = await load("thread/deliverablePlacement");

const T0 = 1_797_700_000_000;
const job = (more = {}) => ({ id: "rnd_01MA7RBBBBBBBBBBBBBBBBBBB1", provider: "blender", operation: "render_animation", label: "Pier flythrough", state: "running", output_role: "working_asset", created_at: T0, updated_at: T0, ...more });
const RAW = /\b(rnd|del|dlv|thr|prj)_[0-9A-Z]{26}\b/;

describe("the readout", () => {
  test("progress: percent, frames, elapsed and what is left, each only when known, set apart by a mid-dot", () => {
    assert.equal(M.progressLine({ stage: "rendering", percent: 64, frame_current: 16, frame_total: 24, elapsed_ms: 72_000, eta_s: 40 }), "64% · Frame 16/24 · 1m 12s · ~40s left");
    assert.equal(M.progressLine({ stage: "rendering", frame_current: 6, frame_total: 24 }), "25% · Frame 6/24", "the percent from the frames");
    assert.equal(M.progressLine({ stage: "allocating" }), "");
    assert.equal(M.progressLine(null), "");
    assert.equal(M.progressLine({ stage: "complete", percent: 100, elapsed_ms: 9_000, eta_s: 3 }), "100% · 9s", "no time left once it is complete");
    assert.equal(M.percentOf({ stage: "rendering", percent: 140 }), 100);
    assert.equal(M.percentOf({ stage: "rendering", percent: -3 }), 0);
  });

  test("a span in its two largest units", () => {
    assert.deepEqual([0, 900, 40_000, 72_000, 120_000, 3_900_000, 7_200_000].map(M.fmtSpan), ["0s", "1s", "40s", "1m 12s", "2m", "1h 5m", "2h"]);
  });

  test("cost: what it spent once known, else the estimate's dollars, credits, or Local GPU", () => {
    assert.equal(M.usdRange(0.8, 1.2), "$0.80–$1.20");
    assert.equal(M.usdRange(1.5, 1.5), "$1.50");
    assert.equal(M.usdRange(null, null), "");
    assert.equal(M.money(1240), "$1,240");
    assert.equal(M.costToken({ cost_estimate: { usd_min: 0.8, usd_max: 1.2, credits_est: 120 } }), "$0.80–$1.20");
    assert.equal(M.costToken({ cost_estimate: { credits_est: 120 } }), "120 credits");
    assert.equal(M.costToken({ cost_estimate: { credits_est: 1 } }), "1 credit");
    assert.equal(M.costToken({ cost_estimate: { local_compute: true, billing_unit: "local-gpu" } }), "Local GPU");
    assert.equal(M.costToken({ actual_usd: 0.04, cost_estimate: { usd_min: 1, usd_max: 2 } }), "$0.04", "spent over estimated");
    assert.equal(M.costToken({ actual_credits: 120 }), "120 credits");
    assert.equal(M.spentToken({ actual_usd: 0 }), "$0.00");
    assert.equal(M.spentToken({}), "");
  });

  test("the pre-flight ledger: one key and one value a row, Estimate first and Output last of its own", () => {
    const rows = M.ledger({ provider: "runway", output_role: "final_deliverable", cost_estimate: { batch_count: 3, duration_s: 10, credits_est: 150, usd_min: 1.5, usd_max: 1.5, duration_est_s: 150, ask_figures: [{ label: "Resolution", value: "1280×768" }, { label: "Batch", value: "dup" }] } });
    assert.deepEqual(rows, [
      { k: "Estimate", v: "$1.50 · 150 credits" },
      { k: "Batch", v: "3 clips" },
      { k: "Length", v: "10s" },
      { k: "Est. time", v: "~2m 30s" },
      { k: "Output", v: "Deliverable" },
      { k: "Resolution", v: "1280×768" },
    ]);
    const blender = M.ledger({ provider: "blender", output_role: "working_asset", cost_estimate: { batch_count: 1, frame_count: 24, local_compute: true, billing_unit: "local-gpu" } });
    assert.deepEqual(blender.map((r) => `${r.k}=${r.v}`), ["Estimate=Local GPU", "Batch=1 render", "Frames=24", "Output=Working asset"]);
    assert.equal(M.ledger({ provider: "elevenlabs", output_role: "final_deliverable", cost_estimate: null })[0].v, "Not quoted");
  });

  test("the state chip: Pre-flight, the stage while it runs, then how it ended", () => {
    const words = ["awaiting_approval", "queued", "running", "succeeded", "failed", "canceled", "timed_out"].map((state) => M.stateChip({ state, progress: { stage: "encoding" } }));
    assert.deepEqual(
      words.map((c) => `${c.word}/${c.tone}`),
      ["Pre-flight/wait", "Queued/live", "Encoding/live", "Done/done", "Failed/bad", "Canceled/quiet", "Timed out/bad"],
    );
    assert.equal(M.stateChip({ state: "running", progress: null }).word, "Running");
  });

  test("never a raw id, never a second line", () => {
    assert.equal(M.cleanText("The provider refused rnd_01MA7RBBBBBBBBBBBBBBBBBBB5 (del_01MA7RAAAAAAAAAAAAAAAAAAA1):\n bad   size"), "The provider refused: bad size");
    assert.equal(M.cleanText("x".repeat(100), 10), "xxxxxxxxx…");
    assert.equal(M.errorToken({ error: `failed for ${"rnd_01MA7RBBBBBBBBBBBBBBBBBBB5"}` }), "Failed for");
    assert.equal(M.nameOf({ label: "", deliverable_name: "", provider: "replicate" }), "Replicate render");
    assert.equal(M.modelLine({ model: "gen4_turbo", operation: "image_to_video" }), "gen4_turbo · Image to video");
    assert.equal(M.modelLine({ model: `black-forest-labs/flux-dev:${"a1".repeat(32)}`, operation: "predict" }), "black-forest-labs/flux-dev · Predict", "never a version hash");
    assert.equal(M.providerOf("comfy").word, "Comfy");
  });
});

describe("errors and refusals, said plainly", () => {
  test("the hub's own tokens as they are; a path, a hash or one of Pill's names never", () => {
    assert.equal(M.errorToken({ error: "Tracking stopped · provider run may finish" }), "Tracking stopped · provider run may finish");
    assert.equal(M.errorToken({ error: "Interrupted · not retried" }), "Interrupted · not retried");
    assert.equal(M.errorToken({ error: "Timed out · not retried" }), "Timed out · not retried", "never read as the hub out of reach");
    assert.equal(M.errorToken({ error: "Output not registered · /tmp/pill-x/out/0016.png is not a path it may read" }), "Output not registered · a file is not a path it may read");
    assert.equal(M.errorToken({ error: 'Exit 1 · Error: Cannot read file "/Users/sam/scene.blend"' }), "Provider error", "an error dump is said in two words");
    assert.equal(M.errorToken({ error: "The provider refused the input (rnd_01MA7RBBBBBBBBBBBBBBBBBBB5): image larger than 4096 px" }), "The provider refused the input: image larger than 4096 px");
    assert.equal(M.errorToken({ error: null }), "");
    // A machine's own timeout words (R2-1): a timeout, never "Couldn't reach your hub".
    for (const job of [{ error: "ba timed out after 300s" }, { error: "elevenlabs timed out after 1s", state: "failed" }, { error: "/opt/homebrew/bin/blender timed out after 600s", state: "failed" }, { error: null, state: "timed_out" }, { error: "Request timeout", state: "timed_out" }]) {
      const said = M.errorToken(job);
      assert.equal(said, "Timed out · not retried", JSON.stringify(job));
      assert.doesNotMatch(said, /reach your hub/i);
    }
    // A provider's own words of a timeout, on a render that failed (#33445): its error, never `Timed out` beside a
    // Failed chip, nor the hub being out of reach.
    for (const [error, said] of [
      ["Exit 2 · invalid --timeout value", "Exit 2 · invalid --timeout value"],
      ["connection timed out", "Connection timed out"],
      ["Exit 1 · upstream timed out after 30s", "Exit 1 · upstream timed out after 30s"],
      ["timed out waiting for a GPU", "Provider timed out waiting for a GPU"],
      ["Request timeout at `media_render.start`", "Provider error"],
    ]) assert.equal(M.errorToken({ error, state: "failed" }), said, error);
    // A provider's link, signed or not, is `a link`, and one of Pill's commands that reads as a host (`thread.link`) is
    // never said (#58709 M1); a provider's own host still is.
    for (const [error, said] of [
      ["timeout fetching https://replicate.delivery/xezq/abc/out.png?sig=s3cr3t&exp=1", "Timeout fetching a link"],
      ["timeout fetching (HTTPS://replicate.delivery/out.png?sig=s3cr3t), then stopped", "Timeout fetching (a link), then stopped"],
      ["timeout fetching `https://replicate.delivery/out.png?sig=s3cr3t`.", "Timeout fetching a link"],
      ["failed to fetch https://replicate.delivery/out.png?sig=s3cr3t", "Failed to fetch a link"],
      ["https://replicate.delivery/out.png timed out after 30s", "Timed out · not retried"],
      ["Output not registered · https://replicate.delivery/out.png?sig=s3cr3t timed out", "Output not registered · a link timed out"],
      ["clip 3 is at https://replicate.delivery/3.mp4?sig=s3cr3t · Output not registered · no such file", "Clip 3 is at a link · Output not registered · no such file"],
      ["thread.link timed out", "Provider error"],
      ["api.replicate.com timed out", "api.replicate.com timed out"],
    ]) assert.equal(M.errorToken({ error, state: "failed" }), said, error);
    // An address of another scheme, or of none with named values after it, is a link as well (#105025).
    for (const [error, said] of [
      ["storage.googleapis.com/b/o?sig=s3cr3t timed out", "A link timed out"],
      ["storage.googleapis.com/b/o?sig=s3cr3t timed out after 30s", "Timed out · not retried"],
      ["timeout fetching wss://rt.example.com/stream?sig=s3cr3t", "Timeout fetching a link"],
      ["failed to fetch s3://s3cr3t/key.png", "Failed to fetch a link"],
      ["failed to fetch `gs://s3cr3t/key.png`.", "Failed to fetch a link"],
      ["Output not registered · s3://s3cr3t/key timed out", "Output not registered · a link timed out"],
      ["clip 3 is at cdn.example.com/3.mp4?token=s3cr3t · Output not registered · no such file", "Clip 3 is at a link · Output not registered · no such file"],
      // Brackets in its path, or its slashes escaped as JSON writes them (#105424).
      ["Output not registered · cdn.example.com/a(1).mp4?sig=s3cr3t timed out", "Output not registered · a link timed out"],
      [String.raw`Output not registered · https:\/\/cdn.example.com\/a.mp4?sig=s3cr3t timed out`, "Output not registered · a link timed out"],
      ["timeout fetching cdn.example.com/a(1).mp4?sig=s3cr3t", "Timeout fetching a link"],
      [String.raw`timeout fetching https:\/\/cdn.example.com\/a.mp4?sig=s3cr3t`, "Timeout fetching a link"],
      ["cdn.example.com/a(1).mp4?sig=s3cr3t timed out after 30s", "Timed out · not retried"],
      [String.raw`https:\/\/cdn.example.com\/a.mp4?sig=s3cr3t timed out after 30s`, "Timed out · not retried"],
      // Its slashes as their code, or no scheme before them (#105675).
      [String.raw`Output not registered · https:\u002F\u002Fcdn.example.com\u002Fa.mp4?sig=s3cr3t timed out`, "Output not registered · a link timed out"],
      [String.raw`timeout fetching https:\u002F\u002Fcdn.example.com\u002Fa.mp4?sig=s3cr3t`, "Timeout fetching a link"],
      [String.raw`https:\u002F\u002Fcdn.example.com\u002Fa.mp4?sig=s3cr3t timed out after 30s`, "Timed out · not retried"],
      ["timeout fetching //cdn.example.com/a(1).mp4?sig=s3cr3t", "Timeout fetching a link"],
      [String.raw`timeout fetching \/\/cdn.example.com\/a.mp4?sig=s3cr3t`, "Timeout fetching a link"],
      ["//cdn.example.com/a(1).mp4?sig=s3cr3t timed out after 30s", "Timed out · not retried"],
      ["failed to read /srv/a(1)/b.png?sig=s3cr3t", "Failed to read a file"],
    ]) assert.equal(M.errorToken({ error, state: "failed" }), said, error);
    for (const [text, said] of [
      ["GET (storage.googleapis.com/b/o?X-Goog-Signature=s3cr3t&x=a,b), then stopped", "GET (a link), then stopped"],
      ["url=`cdn.example.com/a.png?token=s3cr3t`.", "url=a link."],
      ["at localhost:9000/b/o?X-Amz-Signature=s3cr3t", "at a link"],
      ["at 10.0.0.4:9000/b/o?sig=s3cr3t!", "at a link!"],
      ["at [::1]:9000/b/o?sig=s3cr3t", "at a link"],
      ["at sam:s3cr3t@example.com/b?sig=s3cr3t", "at a link"],
      ["at bucket/out.png?sig=s3cr3t", "at a link"],
      ["at example.com?sig=s3cr3t", "at a link"],
      ["at example.com/cb#access_token=s3cr3t", "at a link"],
      ["下载storage.googleapis.com/b/o?sig=s3cr3t 失败", "下载a link 失败"],
      // Brackets in its path are the address's; those around it, the sentence's (#105424).
      ["at cdn.example.com/a(1).mp4?sig=s3cr3t", "at a link"],
      ["GET (cdn.example.com/a(1)/b[2].mp4?x=1&sig=s3cr3t), then stopped", "GET (a link), then stopped"],
      ["at cdn.example.com/a((1)b.mp4?sig=s3cr3t!", "at a link!"],
      ["GET(cdn.example.com/b?sig=s3cr3t)", "GET(a link)"],
      // Its slashes escaped, as JSON writes them, with a scheme or none.
      [String.raw`{"url":"https:\/\/cdn.example.com\/a(1).mp4?sig=s3cr3t"}`, `{"url":"a link"}`],
      [String.raw`at https:\\/\\/cdn.example.com\\/a.mp4?sig=s3cr3t gone`, "at a link gone"],
      [String.raw`at cdn.example.com\/a.mp4?sig=s3cr3t gone`, "at a link gone"],
      // Its slashes as their code, in either case and escaped again, with a scheme or none (#105675).
      [String.raw`{"url":"https:\u002F\u002Fcdn.example.com\u002Fa(1).mp4?sig=s3cr3t\u0026exp=1"}`, `{"url":"a link"}`],
      [String.raw`at https:\u002f\u002fcdn.example.com\u002fa.mp4?sig=s3cr3t gone`, "at a link gone"],
      [String.raw`at https:\\u002F\\u002Fcdn.example.com\\u002Fa.mp4?sig=s3cr3t gone`, "at a link gone"],
      [String.raw`at cdn.example.com\u002Fa(1).mp4?sig=s3cr3t gone`, "at a link gone"],
      [String.raw`at localhost\u002Fa?sig=s3cr3t gone`, "at a link gone"],
      [String.raw`at \u002F\u002Fcdn.example.com\u002Fa(1).mp4?sig=s3cr3t gone`, "at a link gone"],
      // Two slashes and no scheme before its host.
      ["at //cdn.example.com/a.mp4?sig=s3cr3t gone", "at a link gone"],
      ["GET (//cdn.example.com/a(1)/b[2].mp4?x=1&sig=s3cr3t), then stopped", "GET (a link), then stopped"],
      ["url=`//cdn.example.com/a(1).png?token=s3cr3t`.", "url=a link."],
      ["at //localhost:9000/a(1).mp4?sig=s3cr3t!", "at a link!"],
      ["at //example.com?sig=s3cr3t", "at a link"],
      [String.raw`{"url":"\/\/cdn.example.com\/a(1).mp4?sig=s3cr3t"}`, `{"url":"a link"}`],
      [String.raw`at \\/\\/cdn.example.com\\/a.mp4?sig=s3cr3t gone`, "at a link gone"],
      // A name left unfilled in its path.
      ["at cdn.example.com/<id>/a.mp4?sig=s3cr3t gone", "at a link gone"],
      ["at //cdn.example.com/<job-id>/a(1).mp4?sig=s3cr3t gone", "at a link gone"],
      // A path on a machine is a file still, whatever follows it.
      ["/srv/a.b/out.png?sig=s3cr3t gone", "a file gone"],
      ["~/renders/my.out/a.png?sig=s3cr3t gone", "a file gone"],
      ["C:\\renders\\a.png?sig=s3cr3t gone", "a file gone"],
      ["/srv/a(1)/b.png?sig=s3cr3t gone", "a file gone"],
      ["at (/srv/a(1)/b[2].png?sig=s3cr3t), then", "at (a file), then"],
      ["~/renders/a(1).png?sig=s3cr3t gone", "a file gone"],
      ["./a(1).png?sig=s3cr3t gone", "a file gone"],
      ["C:\\renders\\a(1).png?sig=s3cr3t gone", "a file gone"],
      [String.raw`\/srv\/a(1).png?sig=s3cr3t gone`, "a file gone"],
      [String.raw`\u002Fsrv\u002Fa.png?sig=s3cr3t gone`, "a file gone"],
      // Nothing to hide: as it was.
      ...["api.replicate.com", "localhost:9000 refused", "api.replicate.com/v1 timed out after 30s", "invalid --timeout=30 value", "Is it ready? width=4096", "ratio 16:9, seed=4.5", "Which one? a/b", "and/or? a=b", "and/or (maybe)? a=b", "gen4_turbo (v1.2) a=b", "black-forest-labs/flux-1.1-pro (fast) timed out", "a//b? c=d", "Is it / was it? a=b", "w/o a(1)? x=2", "3 < 4/5? a=b", "TCP/IP timed out"].map((t) => [t, t]),
    ]) assert.equal(M.scrubPaths(text), said, text);
    assert.equal(M.stateChip({ state: "failed" }).word, "Failed");
    // Pill's names taken out leave no doubled spaces, empty brackets or a dangling mid-dot.
    assert.equal(M.scrub("Output not registered · `file_path` ( `x` ) failed ·"), "Output not registered · failed");
    for (const e of ["C:\\Users\\sam\\out.png missing", "~/renders/out.png missing", `version ${"f".repeat(64)} gone`]) assert.doesNotMatch(M.errorToken({ error: e }), /Users|renders|ffff/, e);
  });

  test("text made to be slow to read is scrubbed at once", () => {
    const long = (unit, n = 8_000) => unit.repeat(Math.ceil(n / unit.length));
    for (const unit of ["\\", "/", "(", "<", "a", "a.", ":", "a:", "a://", "//a", " //a", "(/a", "/a(", "/<a>", "a/<a", "a/b?", "a/#", "a/b?c=)", " c:\\", " ~//a", "`/a(", String.raw`\u002F`, String.raw`\u002Fa`, String.raw`\/`, "\\u"]) {
      const text = long(unit);
      const from = performance.now();
      M.scrubPaths(text);
      const ms = performance.now() - from;
      // Tens of milliseconds at most on a laptop: far over it is a pattern that backtracks.
      assert.ok(ms < 1_000, `${JSON.stringify(unit)} took ${Math.round(ms)}ms`);
    }
  });

  test("a thread's own error before why its output was not registered: both said, each filtered on its own", () => {
    const say = (said, why) => M.errorToken({ state: "succeeded", error: `${said} · Output not registered · ${why}` });
    const missing = "/w/clips.zip: No such file or directory (os error 2)";
    const large = "a commit from a `file_path` takes at most 67108864 bytes (64 MiB): nothing was kept";
    assert.equal(say("clip 3 failed", missing), "Clip 3 failed · Output not registered · a file No such file or directory (os error 2)");
    assert.equal(say("clip 3 failed", large), "Clip 3 failed · Output not registered · a commit from a takes at most 67108864 bytes (64 MiB): nothing was kept");
    assert.equal(say("clip 3 failed", "request timed out"), "Clip 3 failed · Output not registered · request timed out", "never the render's own timeout");
    // A thread's words that are not plain are left out, never said raw or as another's error.
    for (const said of ["`ffmpeg` exited 1", "output_file_path was wrong", "Error: bad frame", '{"clip":3}', "clip 3 timed out", "no answer from the hub", "del_01MA7RAAAAAAAAAAAAAAAAAAA1"]) {
      assert.equal(say(said, "no such file"), "Output not registered · no such file", said);
    }
    assert.equal(say("clip 3 is not at /Users/sam/clip.mp4", "no such file"), "Clip 3 is not at a file · Output not registered · no such file");
    // However long the thread's words, the hub's why is still there.
    for (const n of [40, 100]) assert.match(say("clip ".repeat(n).trim(), "no such file"), / · Output not registered · no such file$|^Output not registered · no such file$/);
    assert.ok(say("clip ".repeat(40).trim(), "no such file").startsWith("Clip clip"));
    // A provider's own output is no hub token, wherever one's words fall in it.
    assert.equal(M.errorToken({ state: "failed", error: 'Exit 1 · Interrupted {"code":4}' }), "Provider error");
    assert.equal(M.errorToken({ state: "timed_out", error: "clip 3 failed · Output not registered · no such file" }), "Timed out · not retried");
  });

  test("a deliverable left with no revision: said without its id, and nothing left where it stood", () => {
    const why = "the deliverable is archived";
    const error = `Output not registered · ${why} · a deliverable (del_01MA7RAAAAAAAAAAAAAAAAAAA1) was left with no revision`;
    const said = `Output not registered · ${why} · a deliverable was left with no revision`;
    assert.equal(M.errorToken({ state: "succeeded", error }), said);
    assert.equal(M.errorToken({ state: "succeeded", error: `clip 3 failed · ${error}` }), `Clip 3 failed · ${said}`);
    // The thread's own words not plain: only the hub's.
    assert.equal(M.errorToken({ state: "succeeded", error: `Error: bad frame · ${error}` }), said);
    for (const e of [error, `clip 3 failed · ${error}`]) assert.doesNotMatch(M.errorToken({ state: "succeeded", error: e }), /del_|\(|\)|· was left/);
  });

  test("a refused press: plain words, else a fallback; never a command or field name", () => {
    assert.equal(M.refusalWords("`media_render.approve`: missing field `render`"), "Couldn't do that. Try again.");
    assert.equal(M.refusalWords("this render is running: it waits for no Approve"), "This render is running: it waits for no Approve");
    assert.equal(M.refusalWords(new Error("deliverable del_01MA7RAAAAAAAAAAAAAAAAAAA1 does not exist")), "Couldn't do that. Try again.");
  });

  test("who said yes to a pre-flight's cost", () => {
    assert.equal(M.agentApproved({ approved_by: "agent" }), true);
    assert.equal(M.agentApproved({ approved_by: "member" }), false);
    assert.equal(M.agentApproved({}), false);
  });
});

describe("what a press sends", () => {
  test("Approve only a pre-flight; Cancel anything still under way; the member never promotes", () => {
    assert.deepEqual(M.planApprove(job({ state: "awaiting_approval" })), { command: "media_render.approve", args: { render: "rnd_01MA7RBBBBBBBBBBBBBBBBBBB1" } });
    assert.equal(M.planApprove(job({ state: "running" })), null);
    for (const state of ["awaiting_approval", "queued", "running"]) assert.deepEqual(M.planCancel(job({ state })), { command: "media_render.cancel", args: { render: "rnd_01MA7RBBBBBBBBBBBBBBBBBBB1" } }, state);
    for (const state of ["succeeded", "failed", "canceled", "timed_out"]) assert.equal(M.planCancel(job({ state })), null, `${state}: a render that ended is never cancelled again`);
    // The agent chooses when a working asset becomes a Deliverable (`deliverable_promote`): no member press plans one.
    assert.equal(M.planPromote, undefined);
    assert.equal(M.canPromote, undefined);
    assert.equal(M.PROMOTE_COMMAND, undefined);
  });

  test("which card: pre-flight, live, a working asset, a Deliverable, or ended", () => {
    const k = (state, output_role = "working_asset") => M.cardKind({ state, output_role });
    assert.deepEqual([k("awaiting_approval"), k("queued"), k("running"), k("succeeded"), k("succeeded", "final_deliverable"), k("failed"), k("canceled"), k("timed_out")], ["preflight", "live", "live", "asset", "final", "ended", "ended", "ended"]);
  });
});

describe("the background group and the reads", () => {
  test("renders under way and pre-flights are rows of their own; ended ones leave the group", () => {
    const rows = M.renderTrayItems([
      job({ state: "running", progress: { stage: "rendering", percent: 64 } }),
      job({ id: "rnd_2", state: "awaiting_approval", provider: "runway", label: "Teaser" }),
      job({ id: "rnd_3", state: "queued", provider: "elevenlabs", label: "Horn" }),
      job({ id: "rnd_4", state: "succeeded" }),
      job({ id: "rnd_5", state: "canceled" }),
    ]);
    assert.deepEqual(
      rows.map((r) => [r.key, r.kind, r.icon, r.who, r.state, r.block]),
      [
        ["rnd:rnd_01MA7RBBBBBBBBBBBBBBBBBBB1", "render", "i-mesh", "Blender · 64%", "running", "render:rnd_01MA7RBBBBBBBBBBBBBBBBBBB1"],
        ["rnd:rnd_2", "render", "i-play", "Runway · Pre-flight", "open", "render:rnd_2"],
        ["rnd:rnd_3", "render", "i-speak", "ElevenLabs · Queued", "queued", "render:rnd_3"],
      ],
    );
    assert.equal(rows[1].name, "Teaser");
  });

  test("polled every 2s while one is under way, backed off to 30s while nothing moves, never once none is", () => {
    assert.equal(M.nextReadIn([job({ state: "succeeded" }), job({ state: "running" })]), 2000);
    assert.equal(M.nextReadIn([job({ state: "awaiting_approval" })]), 2000);
    assert.equal(M.nextReadIn([job({ state: "running" })], 15_000), 15_000);
    assert.equal(M.nextReadIn([job({ state: "succeeded" }), job({ state: "failed" })]), null);
    assert.equal(M.nextReadIn([]), null);
    let wait = 2000;
    const seen = [];
    for (let i = 0; i < 6; i++) seen.push((wait = M.nextDelay(wait, false)));
    assert.deepEqual(seen, [4000, 8000, 15000, 30000, 30000, 30000]);
    assert.equal(M.nextDelay(30_000, true), 2000, "anything moved: soon again");
    const a = [job({ id: "rnd_a", updated_at: 1 })];
    assert.equal(M.moved(a, [job({ id: "rnd_a", updated_at: 1 })]), false);
    assert.equal(M.moved(a, [job({ id: "rnd_a", updated_at: 2 })]), true);
    assert.equal(M.moved(a, []), true);
  });

  test("the newest page and those under way, merged: a waiting pre-flight never drops out", () => {
    const recent = [job({ id: "rnd_new", created_at: T0 + 9, updated_at: T0 + 9, state: "succeeded" }), job({ id: "rnd_mid", created_at: T0 + 5, updated_at: T0 + 5, state: "running" })];
    const active = [job({ id: "rnd_old", created_at: T0 + 1, updated_at: T0 + 1, state: "awaiting_approval" }), job({ id: "rnd_mid", created_at: T0 + 5, updated_at: T0 + 6, state: "running" })];
    const merged = M.mergeRenders(recent, active);
    assert.deepEqual(merged.map((j) => j.id), ["rnd_old", "rnd_mid", "rnd_new"]);
    assert.equal(merged.find((j) => j.id === "rnd_mid").updated_at, T0 + 6, "the later read of the two");
  });

  test("a list read again keeps its array while nothing in it changed; the flow is oldest first", () => {
    const a = [job({ id: "rnd_b", created_at: T0 + 2 }), job({ id: "rnd_a", created_at: T0 + 1 })];
    const ordered = M.threadOrder(a);
    assert.deepEqual(ordered.map((j) => j.id), ["rnd_a", "rnd_b"]);
    const again = ordered.map((j) => ({ ...j }));
    assert.equal(M.keepRenders(ordered, again), ordered);
    const moved = again.map((j, i) => (i === 0 ? { ...j, updated_at: j.updated_at + 1 } : j));
    assert.equal(M.keepRenders(ordered, moved), moved);
  });

  test("the calls that read a thread's renders again", () => {
    assert.equal(M.touchesRender({ kind: "action", toolId: "mcp__pill__media_render_start" }), true);
    assert.equal(M.touchesRender({ kind: "action", toolId: "media_render_update" }), true);
    assert.equal(M.touchesRender({ kind: "action", toolId: "media_render_cancel" }), true);
    assert.equal(M.touchesRender({ kind: "action", toolId: "media_render_status" }), false, "a read moves nothing");
    assert.equal(M.touchesRender({ kind: "thought", toolId: "media_render_start" }), false);
    // An agent's promote turns the render's card at once, not as its turn ends (#37772 P2-1).
    for (const toolId of ["deliverable_promote", "mcp__pill__deliverable_promote", "pill.deliverable_promote"]) assert.equal(M.touchesRender({ kind: "action", toolId }), true, toolId);
    for (const toolId of ["deliverable_commit", "mcp__pill__deliverable_register", "deliverable_promoted", "undeliverable_promote", "deliverable_promote_all"]) assert.equal(M.touchesRender({ kind: "action", toolId }), false, toolId);
    assert.equal(M.touchesRender({ kind: "thought", toolId: "deliverable_promote" }), false);
  });

  test("a script's render calls count as each returns, its own once it returned (#58709 M4)", () => {
    for (const toolId of ["deliverable_promote", "mcp__pill__deliverable_promote", "media_render_start", "media_render_update", "media_render_cancel"]) {
      const running = { kind: "action", state: "running", toolId: "codemode", innerTools: [toolId], innerCalls: [{ toolId: "read", ok: true }, { toolId }] };
      assert.equal(M.settledRenders(running), 0, toolId);
      assert.equal(M.settledRenders({ ...running, innerCalls: [{ toolId, ok: true }] }), 1, toolId);
      assert.equal(M.settledRenders({ ...running, innerCalls: [{ toolId, ok: true }, { toolId, ok: false }] }), 2, `${toolId}: one that failed returned too`);
      assert.equal(M.settledRenders({ ...running, state: "done", innerCalls: [{ toolId, ok: true }] }), 2, toolId);
      // A script whose trace its node never told: once, as it returns.
      assert.equal(M.settledRenders({ kind: "action", state: "done", toolId: "codemode", innerTools: [toolId] }), 1, toolId);
      // A direct call, as before.
      assert.equal(M.settledRenders({ kind: "action", state: "running", toolId }), 0, toolId);
      assert.equal(M.settledRenders({ kind: "action", state: "done", toolId }), 1, toolId);
    }
    assert.equal(M.settledRenders({ kind: "action", state: "done", toolId: "codemode", innerTools: ["media_render_status"], innerCalls: [{ toolId: "media_render_status", ok: true }] }), 0, "a read moves nothing");
    assert.equal(M.settledRenders({ kind: "thought", state: "done", innerTools: ["deliverable_promote"] }), 0);
  });
});

describe("working assets stay off the Deliverables menu", () => {
  const del = (id, more = {}) => ({ id, name: `${id}.wav`, rev: 1, revision_count: 1, created_at: T0, updated_at: T0, ...more });

  test("a thread's placement never draws a working asset as a card or a row of More", () => {
    const p = P.placeDeliverables([], [del("del_a"), del("del_b", { role: "working_asset" }), del("del_c", { role: "final_deliverable" })], { hasEarlier: false });
    assert.deepEqual(p.all.map((d) => d.id).sort(), ["del_a", "del_c"]);
    assert.deepEqual(p.loose.map((d) => d.id).sort(), ["del_a", "del_c"]);
    assert.deepEqual([{ role: "working_asset" }, {}, { role: "final_deliverable" }].map(P.isWorkingAsset), [true, false, false]);
  });

  test("a committed revision and a promoted working asset read the thread's files again", () => {
    for (const toolId of ["mcp__pill__deliverable_commit", "deliverable_promote", "deliverable_register", "deliverable_patch"]) assert.equal(P.writesDeliverable({ kind: "action", toolId }), true, toolId);
    assert.equal(P.writesDeliverable({ kind: "action", toolId: "deliverables_list" }), false);
    assert.equal(P.writesDeliverable({ kind: "action", text: "Promoted a deliverable" }), true);
    assert.equal(P.writesDeliverable({ kind: "action", text: "Resolve a deliverable proposal" }), false);
  });

  test("the list read leaves working assets out unless asked; the app sends no promote", () => {
    const bridge = code("deliverables/hubBridge.ts");
    assert.match(bridge, /include_working_assets\?: boolean/);
    assert.match(bridge, /parent_deliverable\?: DeliverableId/);
    assert.doesNotMatch(code("deliverables/types.ts"), /promote: "deliverable\.promote"/);
    assert.match(code("deliverables/types.ts"), /role\?: DeliverableRole/);
  });
});

describe("the wiring", () => {
  const thread = code("thread/Thread.tsx");
  test("the thread draws its renders' cards at the flow's end and their rows in the background group", () => {
    assert.match(thread, /<MediaRenderCards[\s\S]*?renders=\{renders\.list\(\)\}/);
    assert.match(thread, /items\.push\(\.\.\.renderTrayItems\(renders\.list\(\)\)\)/);
    assert.match(thread, /b\.startsWith\(RENDER_BLOCK_PREFIX\) \? showRender/);
    const show = thread.slice(thread.indexOf("const showRender"), thread.indexOf("const showCard"));
    assert.match(show, /el\.focus\(\{ preventScroll: true \}\)/, "the card itself takes the focus");
    assert.doesNotMatch(show, /mrc-btn/, "never its first button (Cancel)");
    assert.match(thread, /i\.kind === "render" && i\.state === "open"/, "a pre-flight is no background work");
    // An agent's promote reads the thread's files and renders again as its call returns or its turn settles.
    assert.doesNotMatch(thread, /deliverablesBumped/);
    assert.match(thread, /useThreadRenders\(\s*\(\) => props\.id,\s*(?:\/\/[^\n]*\n\s*)*\(\) => `\$\{running\(\)\}\|\$\{renderCalls\(\)\}`/, "the renders' read follows a call or a settled turn");
    assert.ok(thread.indexOf("<LooseDeliverables") < thread.indexOf("<MediaRenderCards"), "after the loose files, at the flow's end");
  });

  test("the tray row carries its provider's icon; a render is a kind of its own", () => {
    assert.match(code("thread/Tray.tsx"), /item\(\)\.icon \?\? KIND\[item\(\)\.kind\]\.icon/);
    assert.match(code("thread/blocks.ts"), /render: \{ icon: "i-layers", get word\(\) \{ return say\("thread\.note\.render"\); \}, get stop\(\) \{ return say\("thread\.note\.cancel"\); \} \}/);
  });

  test("the surface's banner region holds the working-asset banner and the strip, never in a card or Compare", () => {
    const s = code("deliverables/DeliverableSurface.tsx");
    assert.match(s, /props\.cue \|\| workingAsset\(\) \|\| assets\(\)\.length > 0/);
    assert.match(s, /<WorkingAssetBanner/);
    assert.match(s, /<WorkingAssetsStrip/);
    assert.match(s, /const framed = \(\) => props\.placement !== "inline" && props\.placement !== "compare"/);
    assert.doesNotMatch(s, /DELIVERABLE_COMMANDS\.promote|onPromote|Promote to Deliverable/, "no member Promote on the surface");
  });

  test("the card's stylesheet: tokens only, a finger's 44px, no glow and no gradient", () => {
    const css = source("thread/media-render.css");
    assert.doesNotMatch(css, /#[0-9a-fA-F]{3,8}\b/, "no colour but a token");
    assert.doesNotMatch(css, /gradient\(|drop-shadow|text-shadow/);
    assert.match(css, /@media \(pointer:coarse\)\{[^}]*\.mrc-btn\{min-height:44px/);
    assert.match(css, /font-variant-numeric:tabular-nums/);
  });
});

// ── Drawn on the server ─────────────────────────────────────────────────────────────────────────────────────────────

const server = await labServer({ ssr: true });
after(() => server.close());
const lab = await server.ssrLoadModule("/test/fixtures/media-render-lab/render.tsx");
const F = await server.ssrLoadModule("/test/fixtures/media-render-lab/fixtures.ts");
const byId = (id) => F.renders().find((r) => r.id === id);
const text = (html) => html.replace(/<!--[\s\S]*?-->/g, "").replace(/<[^>]+>/g, " ").replace(/\s+/g, " ").trim();
const buttons = (html) => [...html.matchAll(/<button[^>]*>([\s\S]*?)<\/button>/g)].map((m) => text(m[1]));

describe("the cards, drawn", () => {
  test("a pre-flight: its ledger, its warning, Cancel then Approve, and no raw id", () => {
    const html = lab.card(byId(F.R_RUNWAY));
    assert.match(text(html), /Runway Harbor teaser, 3 clips Pre-flight/);
    assert.match(text(html), /Estimate \$1\.50 · 150 credits Batch 3 clips Length 10s Est\. time ~2m 30s Output Deliverable/);
    assert.match(text(html), /Unlisted model · default rate/, "its warning, once");
    assert.equal(text(html).match(/Unlisted model/g).length, 1);
    assert.deepEqual(buttons(html), ["Cancel", "Approve"]);
    assert.match(html, /class="mrc-btn pri"[^>]*aria-label="Approve Harbor teaser, 3 clips"/);
    assert.match(html, /aria-label="Cancel Harbor teaser, 3 clips"/);
    assert.doesNotMatch(text(html), RAW);
  });

  test("a live render: its bar, its readout, what it makes and Cancel", () => {
    const html = lab.card(byId(F.R_BLENDER));
    assert.match(html, /role="progressbar"[^>]*aria-valuenow="64"/);
    assert.match(text(html), /64% · Frame 16\/24 · 1m 12s · ~40s left/);
    assert.match(text(html), /Working asset Local GPU/);
    assert.deepEqual(buttons(html), ["Cancel"]);
    assert.doesNotMatch(text(html), RAW);
  });

  test("a working asset: a quiet row, its parent and Preview; no Promote", () => {
    const html = lab.card(byId(F.R_STEM));
    assert.match(html, /data-kind="asset"/);
    assert.match(text(html), /ElevenLabs Harbor horn SFX stem Working asset/);
    assert.match(text(html), /Parent/);
    assert.equal(buttons(html).at(-1), "Preview");
    assert.doesNotMatch(html, /Promote/, "the agent promotes: no Promote on the card");
    assert.match(text(html), /120 credits/);
    assert.doesNotMatch(text(html), RAW);
  });

  test("a Deliverable: compact, Open, and Compare once it has a second revision", () => {
    const one = lab.card(byId(F.R_ART), 1);
    assert.match(text(one), /Replicate Harbor key art Done Deliverable · ?\$0\.04|Replicate Harbor key art Done Deliverable \$0\.04/);
    assert.deepEqual(buttons(one), ["Open"]);
    assert.deepEqual(buttons(lab.card(byId(F.R_ART), 3)), ["Compare", "Open"]);
  });

  test("an ended render: its chip, its error without the id, and what it spent", () => {
    const html = lab.card(byId(F.R_FAILED));
    assert.match(text(html), /Failed/);
    assert.match(text(html), /The provider refused the input: image larger than 4096 px/);
    assert.match(text(html), /Spent \$0\.00/);
    assert.deepEqual(buttons(html), []);
    assert.doesNotMatch(text(html), RAW);
  });
});

describe("as the hub answers", () => {
  test("an agent's promote moves the deliverable alone; the card turns a Deliverable's only as the render is read back", () => {
    const rs = F.renders();
    const ds = F.deliverables();
    const before = F.reconciled(rs, ds).find((r) => r.id === F.R_STEM);
    assert.equal(before.output_role, "working_asset");
    assert.match(lab.card(before), /data-kind="asset"/);
    delete ds.find((d) => d.id === F.STEM).role;
    assert.equal(rs.find((r) => r.id === F.R_STEM).output_role, "working_asset", "the render row itself is never rewritten");
    const after = F.reconciled(rs, ds).find((r) => r.id === F.R_STEM);
    assert.equal(after.output_role, "final_deliverable");
    const html = lab.card(after);
    assert.match(html, /data-kind="final"/);
    assert.doesNotMatch(text(html), /Promote/);
    assert.deepEqual(F.reconciled(rs, ds, true).map((r) => r.state).sort(), ["awaiting_approval", "running"], "active_only: those under way or waiting");
  });

  test("a done render with no output registered says why; a cancelled CLI render says its run may finish; an agent's yes is shown", () => {
    const lost = lab.card({ ...byId(F.R_ART), deliverable_id: null, error: "Output not registered · /tmp/x/out.png is not a path it may read" });
    assert.match(text(lost), /Output not registered · a file is not a path it may read/);
    assert.deepEqual(buttons(lost), []);
    const cancelled = lab.card({ ...byId(F.R_BLENDER), state: "canceled", error: "Tracking stopped · provider run may finish" });
    assert.match(text(cancelled), /Canceled/);
    assert.match(text(cancelled), /Tracking stopped · provider run may finish/);
    const agents = lab.card({ ...byId(F.R_BLENDER), approved_by: "agent", approved_at: T0 });
    assert.match(text(agents), /Approved by agent/);
    assert.doesNotMatch(text(lab.card({ ...byId(F.R_BLENDER), approved_by: "member" })), /Approved by/);
  });
});

describe("the surface, drawn", () => {
  test("a working asset's banner: its parent by name; no Promote", () => {
    const html = lab.banner({ parentName: "Harbor launch film master.mp4" });
    assert.equal(text(html), "Working asset Parent Harbor launch film master.mp4");
    assert.match(html, /class="dlv-banner dlv-wa"/);
    assert.doesNotMatch(html, /Promote/);
  });

  test("a Deliverable's strip: Working assets (N), each with Preview; no Promote", () => {
    const kids = F.deliverables().filter((d) => d.role === "working_asset");
    const html = lab.strip(kids);
    assert.match(text(html), /Working assets \(2\)/);
    assert.match(text(html), /Harbor horn SFX stem\.wav Audio Preview/);
    assert.match(html, /aria-label="Preview Harbor horn SFX stem\.wav"/);
    assert.equal(text(lab.strip([])), "", "no working assets: no strip");
    assert.doesNotMatch(html, /Promote/, "the agent promotes: no Promote in the strip");
  });

  test("a working asset's kind in one word; the app's own ids are never read from the hub", async () => {
    const W = await server.ssrLoadModule("/src/deliverables/WorkingAssets.tsx");
    assert.deepEqual(["audio/wav", "video/mp4", "image/x-exr", "model/gltf+json", "application/octet-stream", "application/x-blender", "application/pdf"].map(W.mediaWord), ["Audio", "Video", "Image", "3D model", "File", "3D model", "PDF"]);
    assert.deepEqual(["image/vnd.dxf", "image/x-dwg", "Image/DWG; charset=binary", "image/tiff"].map((t) => [W.mediaWord(t), W.mediaIcon(t)]), [["DXF", "i-doc"], ["DWG", "i-doc"], ["DWG", "i-doc"], ["Image", "i-image"]]);
    assert.equal(W.hubDeliverable("del_01MA7RAAAAAAAAAAAAAAAAAAA1"), "del_01MA7RAAAAAAAAAAAAAAAAAAA1");
    for (const id of ["file:/w/a.png", "att:att_1", "local:draft", null, ""]) assert.equal(W.hubDeliverable(id), null, String(id));
  });
});

// ------------------------------------------------------------------------------- shown only where the hub says so

const FEAT = "feat:media_renders";

// The browser build of Solid (the package's `node` export is its server build, which tracks nothing).
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const { createRoot, createSignal, flush } = await import(SOLID);
const settled = async () => {
  for (let i = 0; i < 4; i++) {
    flush();
    await new Promise((r) => setImmediate(r));
  }
  flush();
};

/** The real hooks on a hub stood in: its welcome, its line and what it answers are the test's, every read is kept. */
async function onHub(features) {
  const [status, setStatus] = createSignal(features === undefined ? null : { line: "open", features }, { ownedWrite: true });
  const [link, setLink] = createSignal(1, { ownedWrite: true });
  const reads = [];
  const hub = { status, link, reads, answer: () => ({ renders: [], deliverables: [] }) };
  hub.read = (name, args) => (reads.push([name, args]), Promise.resolve(hub.answer(name, args)));
  globalThis.__mrGate = hub;
  const [C, W, B] = await loadMany(["thread/MediaRenderCard", "deliverables/WorkingAssets", "deliverables/deliverableBus"], {
    "solid-js": `import { For, Show, createEffect, createMemo, createSignal, onCleanup, untrack } from ${JSON.stringify(SOLID)};`,
    "../sync": "const { status, link, read } = globalThis.__mrGate; const send = () => { throw new Error('nothing is sent here'); };",
    // The shared check (`src/features.ts`) on the same hub.
    "./sync": "const { status } = globalThis.__mrGate;",
    "../ui": "const Ic = () => null;",
  });
  return { C, W, B, reads, hub, line: () => setLink((n) => n + 1), say: (f, more = {}) => setStatus({ line: "open", features: f, ...more }) };
}

describe("shown only where the hub says so (feat:media_renders)", () => {
  test("the check is the app's shared one: that exact word, never a wire feature or a near one, and false before any welcome", async () => {
    const F = await load("features", { "./sync": "const status = () => null;" });
    for (const none of [undefined, null, [], ["catch_up_parts", "binary_bytes"], ["media_renders"], ["feat:media_renders_v2"], ["feat:media_render"], ["FEAT:MEDIA_RENDERS"], ["feat:inbox_history"]]) assert.equal(F.hasFeatureIn({ features: none }, "media_renders"), false, JSON.stringify(none));
    assert.equal(F.hasFeatureIn({ features: ["catch_up_parts", FEAT] }, "media_renders"), true);
    assert.equal(F.hasFeature("media_renders"), false, "before any welcome");
    // Asked in one place, and no copy of the check is left beside it.
    assert.match(code("deliverables/WorkingAssets.tsx"), /export const useMediaRenders = \(\): Accessor<boolean> => createMemo\(\(\) => hasFeature\("media_renders"\)\);/);
    assert.match(code("thread/MediaRenderCard.tsx"), /const enabled = useMediaRenders\(\);/);
    for (const file of ["thread/mediaRender.ts", "thread/MediaRenderCard.tsx", "deliverables/WorkingAssets.tsx", "deliverables/DeliverableSurface.tsx"]) assert.doesNotMatch(code(file), /feat:media_renders|hasMediaRendersFeature|MEDIA_RENDERS_FEATURE/, file);
  });

  test("a thread's renders: no read at all without it, whatever moves; read once it is said, let go once it is not", async () => {
    const h = await onHub(undefined);
    h.hub.answer = () => ({ renders: [job()] });
    const [thread, setThread] = createSignal("thr_a", { ownedWrite: true });
    const [settle, setSettle] = createSignal(0, { ownedWrite: true });
    let r;
    const dispose = createRoot((d) => ((r = h.C.useThreadRenders(thread, settle)), d));
    try {
      await settled();
      assert.deepEqual(h.reads, [], "before any welcome");
      h.say(["catch_up_parts", "binary_bytes"]);
      await settled();
      h.line();
      setSettle(1);
      setThread("thr_b");
      await settled();
      r.refresh();
      await settled();
      assert.deepEqual(h.reads, [], "an older hub is never asked: not on a new line, a settled turn, another thread or a press");
      assert.equal(r.list().length, 0);

      h.say(["catch_up_parts", FEAT]);
      await settled();
      assert.deepEqual(h.reads.map(([name, args]) => [name, args.thread]), [["media_renders.list", "thr_b"], ["media_renders.list", "thr_b"]], "the newest page and those under way, once each");
      assert.equal(r.list().length, 1);
      h.say(["catch_up_parts", FEAT], { caught_up: true });
      await settled();
      assert.equal(h.reads.length, 2, "the line's status moving on its own reads nothing again");

      h.say(["catch_up_parts"]);
      await settled();
      assert.equal(r.list().length, 0, "no card and no tray row left");
      setSettle(2);
      r.refresh();
      await settled();
      assert.equal(h.reads.length, 2, "and nothing asked again");
    } finally {
      dispose();
    }
  });

  test("a script's quick steps read its renders once a second at most, each answer drawn, and the last step always", async (t) => {
    const h = await onHub([FEAT]);
    // Each read is two asks; what a read asked is answered as the test says.
    const held = [];
    h.hub.answer = (_, args) => (args.active_only ? { renders: [] } : new Promise((ok) => held.push(ok)));
    let at = T0;
    const land = async (label) => (held.shift()({ renders: [job({ label, state: "succeeded", updated_at: ++at })] }), await settled());
    const [moves, setMoves] = createSignal(0, { ownedWrite: true });
    const step = async () => (setMoves((n) => n + 1), await settled());
    const reads = () => h.reads.length / 2;
    let r;
    const dispose = createRoot((d) => ((r = h.C.useThreadRenders(() => "thr_burst", moves)), d));
    try {
      t.mock.timers.enable({ apis: ["setTimeout"] });
      await settled();
      await land("open");
      await step();
      assert.equal(reads(), 2, "the first step is read at once");
      for (let i = 0; i < 8; i++) (await step(), t.mock.timers.tick(200), await settled());
      assert.equal(reads(), 2, "the steps after it wait for its answer, however long it takes");
      await land("first");
      assert.equal(r.list()[0].label, "first", "which is drawn while the steps go on");
      assert.equal(reads(), 3, "then one read for all of them");
      await step();
      await land("second");
      assert.equal(r.list()[0].label, "second");
      assert.equal(reads(), 3, "the last step waits out the second");
      t.mock.timers.tick(1000);
      await settled();
      assert.equal(reads(), 4, "and is read");
      await land("last");
      assert.equal(r.list()[0].label, "last");
      t.mock.timers.tick(60_000);
      await settled();
      assert.equal(reads(), 4, "nothing more once the steps stop");
      await step();
      await step();
      r.refresh();
      await settled();
      assert.equal(reads(), 6, "a press reads at once, the step that waited in it");
      held.shift();
      await land("pressed");
      t.mock.timers.tick(60_000);
      await settled();
      assert.deepEqual([reads(), r.list()[0].label], [6, "pressed"]);
      await step();
      await step();
      assert.equal(reads(), 7);
    } finally {
      dispose();
    }
    await land("closed");
    t.mock.timers.tick(60_000);
    await settled();
    assert.equal(reads(), 7, "nothing waits once the thread closed");
  });

  test("a read the hub never answers holds back the steps after it ten seconds at most, and lands nothing later", async (t) => {
    const h = await onHub([FEAT]);
    const held = [];
    h.hub.answer = (_, args) => (args.active_only ? { renders: [] } : new Promise((ok) => held.push(ok)));
    const answer = async (n, label, at) => (held[n - 1]({ renders: [job({ label, state: "succeeded", updated_at: at })] }), await settled());
    const [moves, setMoves] = createSignal(0, { ownedWrite: true });
    const step = async () => (setMoves((n) => n + 1), await settled());
    let r;
    const dispose = createRoot((d) => ((r = h.C.useThreadRenders(() => "thr_stuck", moves)), d));
    try {
      t.mock.timers.enable({ apis: ["setTimeout"] });
      await settled();
      await answer(1, "open", T0 + 1);
      await step();
      await step();
      t.mock.timers.tick(9_999);
      await settled();
      assert.equal(held.length, 2, "the step after it waits for its answer");
      t.mock.timers.tick(1);
      await settled();
      assert.equal(held.length, 3, "no longer than that");
      await answer(3, "fresh", T0 + 3);
      assert.equal(r.list()[0].label, "fresh");
      await answer(2, "stuck", T0 + 2);
      assert.equal(r.list()[0].label, "fresh", "an answer after all is from before it");
    } finally {
      dispose();
    }
  });

  /** The hook on a hub that answers a thread's reads only as the test says, by the order they went out. */
  async function slowHub(t, id) {
    const h = await onHub([FEAT]);
    const held = [];
    h.hub.answer = (_, args) => (args.active_only ? { renders: [] } : new Promise((ok, no) => held.push({ ok, no })));
    const [thread, setThread] = createSignal(id, { ownedWrite: true });
    const [moves, setMoves] = createSignal(0, { ownedWrite: true });
    const [away, setAway] = createSignal(false, { ownedWrite: true });
    let r;
    const dispose = createRoot((d) => ((r = h.C.useThreadRenders(thread, moves, away)), d));
    t.mock.timers.enable({ apis: ["setTimeout"] });
    await settled();
    return {
      ...h,
      dispose,
      label: () => r.list()[0]?.label,
      reads: () => held.length,
      answer: async (n, label, more = {}) => (held[n - 1].ok({ renders: [job({ label, updated_at: T0 + n, ...more })] }), await settled()),
      fail: async (n) => (held[n - 1].no(new Error("down")), await settled()),
      after: async (ms) => (t.mock.timers.tick(ms), await settled()),
      // In parts: a timer set as another ends counts from the end of its tick.
      long: async () => {
        for (let i = 0; i < 6; i++) (t.mock.timers.tick(30_000), await settled());
      },
      step: async () => (setMoves((n) => n + 1), await settled()),
      open: async (to) => (setThread(to), await settled()),
      park: async (on) => (setAway(on), await settled()),
    };
  }
  const DONE = { state: "succeeded" };

  test("a hub that takes twelve seconds to answer draws every answer while the steps go on (#105746)", async (t) => {
    const h = await slowHub(t, "thr_slow");
    try {
      await h.answer(1, "1", DONE);
      const due = [];
      const drawn = [];
      let seen = h.reads();
      for (let s = 0; s < 59; s++) {
        await h.step();
        for (; seen < h.reads(); seen++) due.push([s + 12, seen + 1]);
        while (due[0]?.[0] === s) {
          const [, n] = due.shift();
          await h.answer(n, `${n}`, DONE);
          assert.equal(h.label(), `${n}`, "drawn, though a newer read is out");
          drawn.push(n);
        }
        await h.after(1_000);
      }
      assert.deepEqual(drawn, [2, 3, 4, 5, 6], "one for every ten seconds of steps");
      assert.equal(h.reads(), 7, "and no more asked for it");
    } finally {
      h.dispose();
    }
  });

  test("an answer older than the one drawn never lands; one from before another thread or line neither", async (t) => {
    const h = await slowHub(t, "thr_order_a");
    try {
      await h.answer(1, "first", DONE);
      await h.step();
      await h.step();
      await h.after(10_000);
      await h.step();
      await h.after(10_000);
      assert.equal(h.reads(), 4);
      await h.answer(3, "third", DONE);
      assert.equal(h.label(), "third");
      await h.answer(2, "second", DONE);
      assert.equal(h.label(), "third", "older than what is drawn");
      await h.answer(4, "fourth", DONE);
      assert.equal(h.label(), "fourth");

      await h.after(1_000);
      await h.step();
      await h.open("thr_order_b");
      await h.open("thr_order_a");
      assert.equal(h.reads(), 7);
      await h.answer(5, "before", DONE);
      assert.equal(h.label(), "fourth", "asked for before another thread was opened");
      h.line();
      await settled();
      assert.equal(h.reads(), 8);
      await h.answer(7, "old line", DONE);
      assert.equal(h.label(), "fourth", "asked for on the line before");
      await h.answer(8, "now", DONE);
      assert.equal(h.label(), "now");
    } finally {
      h.dispose();
    }
  });

  test("a poll never answered is asked again with no step, later each time, while a render is under way (#105746)", async (t) => {
    const h = await slowHub(t, "thr_frozen");
    try {
      await h.answer(1, "running");
      await h.after(2_000);
      assert.equal(h.reads(), 2, "its poll");
      await h.after(10_000);
      assert.equal(h.reads(), 2, "let go of");
      await h.after(3_999);
      assert.equal(h.reads(), 2);
      await h.after(1);
      assert.equal(h.reads(), 3, "asked again, as after a read that failed");
      await h.after(10_000);
      await h.after(8_000);
      assert.equal(h.reads(), 4, "and again, later");
      await h.answer(4, "moved");
      await h.after(2_000);
      assert.equal(h.reads(), 5, "every 2s again once one is answered and moved");
      await h.answer(5, "done", DONE);
      await h.long();
      assert.equal(h.reads(), 5, "and none once it is done");
    } finally {
      h.dispose();
    }
  });

  test("a late answer leaves the next poll to the read that is out; out of sight or closed none waits", async (t) => {
    const h = await slowHub(t, "thr_late");
    try {
      await h.answer(1, "one");
      await h.after(2_000);
      await h.after(10_000);
      await h.after(4_000);
      assert.equal(h.reads(), 3, "the poll after the one let go of");
      await h.answer(2, "two");
      assert.equal(h.label(), "two");
      await h.after(9_000);
      assert.equal(h.reads(), 3, "no poll in place of the one under way");
      await h.answer(3, "three");
      await h.after(2_000);
      assert.equal(h.reads(), 4);
      await h.step();
      await h.after(5_000);
      await h.park(true);
      await h.long();
      assert.equal(h.reads(), 4, "out of sight: not let go of, not asked again");
      await h.park(false);
      assert.equal(h.reads(), 5);
      await h.fail(4);
      await h.after(9_999);
      assert.equal(h.reads(), 5, "nor does the failure of one before it ask again");
    } finally {
      h.dispose();
    }
    await h.long();
    assert.equal(h.reads(), 5, "closed");
  });

  test("a read under way as the hub takes it back never lands, and its poll stops", async (t) => {
    const h = await onHub([FEAT]);
    let land;
    const held = new Promise((ok) => (land = ok));
    h.hub.answer = () => held;
    let r;
    const dispose = createRoot((d) => ((r = h.C.useThreadRenders(() => "thr_a", () => 0)), d));
    try {
      await settled();
      assert.equal(h.reads.length, 2);
      h.say([]);
      await settled();
      land({ renders: [job()] });
      await settled();
      assert.equal(r.list().length, 0, "an answer from before is dropped");

      h.hub.answer = () => ({ renders: [job()] });
      t.mock.timers.enable({ apis: ["setTimeout"] });
      h.say([FEAT]);
      await settled();
      assert.equal(h.reads.length, 4);
      assert.equal(r.list().length, 1, "a running render, so the next read waits on its timer");
      h.say([]);
      await settled();
      t.mock.timers.tick(60_000);
      await settled();
      assert.equal(h.reads.length, 4, "the timer is gone with it");
    } finally {
      dispose();
    }
  });

  test("kept out of sight a thread's renders are neither read nor waited on; opened again they are drawn as last read", async (t) => {
    const h = await onHub([FEAT]);
    h.hub.answer = () => ({ renders: [job()] });
    const [away, setAway] = createSignal(false, { ownedWrite: true });
    let r;
    let dispose = createRoot((d) => ((r = h.C.useThreadRenders(() => "thr_kept", () => 0, away)), d));
    try {
      t.mock.timers.enable({ apis: ["setTimeout"] });
      await settled();
      assert.equal(h.reads.length, 2);
      assert.equal(r.list().length, 1, "one under way: its next read waits on a timer");
      setAway(true);
      await settled();
      h.line();
      r.refresh();
      t.mock.timers.tick(120_000);
      await settled();
      assert.equal(h.reads.length, 2, "nothing read out of sight, whatever moves");
      setAway(false);
      await settled();
      assert.equal(h.reads.length, 4, "read as it is back");
      dispose();
      dispose = createRoot((d) => ((r = h.C.useThreadRenders(() => "thr_kept", () => 0)), d));
      assert.equal(r.list().length, 1, "opened again: drawn before it is read");
    } finally {
      dispose();
    }
  });

  test("a Deliverable's working assets: no read without it; read once said, let go once not", async () => {
    const h = await onHub(["catch_up_parts"]);
    h.hub.answer = () => ({ deliverables: [{ id: "del_01MA7RAAAAAAAAAAAAAAAAAAA2", name: "Stem.wav", role: "working_asset" }] });
    let list;
    const dispose = createRoot((d) => ((list = h.W.useWorkingAssets(() => "del_01MA7RAAAAAAAAAAAAAAAAAAA1")), d));
    try {
      await settled();
      h.line();
      await settled();
      assert.deepEqual(h.reads, [], "an older hub is never asked for a role it does not know");
      h.say([FEAT]);
      await settled();
      assert.deepEqual(h.reads, [["deliverables.list", { parent_deliverable: "del_01MA7RAAAAAAAAAAAAAAAAAAA1", role: "working_asset", limit: 50 }]]);
      assert.equal(list().length, 1);
      h.say([]);
      await settled();
      assert.equal(list().length, 0);
      assert.equal(h.reads.length, 1);
    } finally {
      dispose();
    }
  });

  test("the same file Expanded and put back is not read again, its working assets or its parent's name (#59658)", async () => {
    const h = await onHub([FEAT]);
    const id = "del_01MA7RAAAAAAAAAAAAAAAAAAA1";
    h.hub.answer = (name) => (name === "deliverables.get" ? { deliverable: { name: "Film.mp4" } } : { deliverables: [{ id: "del_01MA7RAAAAAAAAAAAAAAAAAAA2", name: "Stem.wav", role: "working_asset" }] });
    const [placement, setPlacement] = createSignal("panel");
    let list, name;
    const dispose = createRoot((d) => {
      const of = () => (placement() === "compare" ? null : id);
      list = h.W.useWorkingAssets(of);
      name = h.W.useDeliverableName(of);
      return d;
    });
    try {
      await settled();
      assert.equal(h.reads.length, 2, "each read once");
      for (const p of ["fullpage", "panel", "mobile", "panel"]) {
        setPlacement(p);
        await settled();
        assert.equal(h.reads.length, 2, `${p}: nothing read again`);
        assert.deepEqual([list().length, name()], [1, "Film.mp4"], `${p}: nor let go of`);
      }
      setPlacement("compare");
      await settled();
      assert.deepEqual([list().length, name()], [0, ""]);
      setPlacement("panel");
      await settled();
      assert.equal(h.reads.length, 4, "another file, or none, is another answer");
    } finally {
      dispose();
    }
  });

  test("a Deliverable left open reads its working assets again as it is said changed, and lets go with it (#37772 M1)", async () => {
    const PARENT = "del_01MA7RAAAAAAAAAAAAAAAAAAA1";
    const OTHER = "del_01MA7RAAAAAAAAAAAAAAAAAAA3";
    const h = await onHub([FEAT]);
    let assets = [{ id: "del_01MA7RAAAAAAAAAAAAAAAAAAA2", name: "Stem.wav", role: "working_asset" }];
    h.hub.answer = () => ({ deliverables: assets });
    const [parent, setParent] = createSignal(PARENT, { ownedWrite: true });
    let list;
    const dispose = createRoot((d) => ((list = h.W.useWorkingAssets(parent)), d));
    try {
      await settled();
      assert.deepEqual([h.reads.length, list().length], [1, 1]);
      // The agent promoted it: the hub lists it no more, and the parent is said changed.
      assets = [];
      h.B.notifyDeliverableChanged(OTHER);
      await settled();
      assert.equal(h.reads.length, 1, "another file's change is not this one's");
      h.B.notifyDeliverableChanged(PARENT);
      h.B.notifyDeliverableChanged(PARENT);
      await settled();
      assert.deepEqual([h.reads.length, list().length], [2, 0], "read again once, the same Deliverable open all along");
      h.line();
      await settled();
      assert.equal(h.B.listenerCount(PARENT), 1, "one listener while it is open, whatever else moves");

      setParent(OTHER);
      await settled();
      assert.deepEqual([h.B.listenerCount(PARENT), h.B.listenerCount(OTHER)], [0, 1]);
      h.say([]);
      await settled();
      assert.equal(h.B.listenerCount(OTHER), 0, "a hub that shows no renders: nothing heard, nothing read");
      h.say([FEAT]);
      await settled();
      assert.equal(h.B.listenerCount(OTHER), 1);
    } finally {
      dispose();
    }
    assert.equal(h.B.listenerCount(OTHER), 0, "closed");
  });

  test("the surface's banner is behind the same answer; the list read has no other caller", () => {
    const s = code("deliverables/DeliverableSurface.tsx");
    assert.match(s, /const showsRenders = useMediaRenders\(\);/);
    assert.match(s, /const workingAsset = \(\) => showsRenders\(\) && framed\(\) && props\.deliverable\.role === "working_asset"/);
    assert.match(s, /useDeliverableName\(\(\) => \(workingAsset\(\) \?/, "nor is the parent's name read");
    assert.equal(code("thread/MediaRenderCard.tsx").split("LIST_READ, {").length - 1, 2, "both in readNow, behind its guard");
    assert.doesNotMatch(code("thread/Thread.tsx"), /LIST_READ|media_renders\.list/);
  });
});
