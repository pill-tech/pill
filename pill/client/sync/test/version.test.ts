// The hello's range of versions and the welcome's answer, and the reload a
// session offers when the hub comes back serving another app: offered only
// on a change, withdrawn when the hub is back to the session's own app, and
// never acted on by itself.

import { test } from "node:test";
import assert from "node:assert/strict";

import { FEATURES, MIN_VERSION, VERSION, readClient, readHub, writeFrame } from "../src/frames.js";
import { startLocal } from "../src/local.js";
import { StandIn, until } from "./hub.js";

const quick = { waitFirst: 20, waitMost: 200, dialMost: 1_000 };

test("the hello says its range and features; the welcome's version, features and app version are read", () => {
  const hello = readClient({ t: "hello", token: "t", version: VERSION, min_version: MIN_VERSION, max_version: VERSION, features: [...FEATURES] });
  assert.equal(writeFrame(hello as never), `{"t":"hello","token":"t","version":1,"min_version":1,"max_version":1,"features":["catch_up_parts","app_version","notifications_v1","page_window","sidebar_page_member_store","sidebar_page_auth","pipelined_upload","binary_bytes","binary_files","threads_page_filters","threads_page_scopes","terminal_pty","project_propose_team","integration_owner_step_input","remote_commands_threads","integration_pr_card","dictation_chunked_audio","web_deploy_actions","deliverables_paged","notice_ref","extension_pair_node","terminal_clipboard","integration_connected_redirect","other_item_counts","items_page_no_outcome","deliverables_watch","slow_link_tuning","view_ref","cua_frame_deferral","computer_use_takeover","device_node_link","sidebar_page_approval_policy","notification_channels_v1","view_sections","role_pick_whole","integration_suggest_dismiss"]}`);
  const welcome = readHub({ t: "welcome", member: "m", rev: 1, batch_ms: 1, screenful: 1, warm_most: 1, version: 1, features: ["app_version"], app_version: "2.0.0", later: 1 });
  assert.deepEqual(welcome, { t: "welcome", member: "m", rev: 1, batch_ms: 1, screenful: 1, warm_most: 1, version: 1, features: ["app_version"], app_version: "2.0.0" });
  // A hub from before ranges says none of them.
  assert.deepEqual(readHub({ t: "welcome", member: "m", rev: 1, batch_ms: 1, screenful: 1, warm_most: 1 }), { t: "welcome", member: "m", rev: 1, batch_ms: 1, screenful: 1, warm_most: 1 });
});

test("a hub back with the same app offers nothing; back with another app, a reload is offered until it serves this one again", async () => {
  const hub = await StandIn.start(["--quick", "--app-version", "1.0.0"]);
  try {
    const { pill, engine, close } = await startLocal({ url: hub.url, token: hub.token, ...quick });
    try {
      await until(() => engine.welcomes >= 1 && pill.status.caughtUp, 10_000, "the first catch-up");
      assert.equal(engine.appVersion, "1.0.0");
      assert.equal(pill.status.updateAvailable, null);

      // Restarted, same app: the line comes back and nothing is offered.
      await hub.ask("restart");
      await until(() => engine.welcomes >= 2 && pill.status.caughtUp, 10_000, "the second welcome");
      assert.equal(pill.status.updateAvailable, null);

      // Restarted with a newer app: offered, and the session is still the one it was.
      await hub.ask("restart", { app_version: "1.1.0" });
      await until(() => pill.status.updateAvailable === "1.1.0", 10_000, "the update offered");
      assert.equal(engine.appVersion, "1.0.0", "the session keeps its own app's version");

      // Back to this session's own app: nothing left to offer.
      await hub.ask("restart", { app_version: "1.0.0" });
      await until(() => engine.welcomes >= 4 && pill.status.updateAvailable === null, 10_000, "the offer withdrawn");
    } finally {
      await close();
    }
  } finally {
    await hub.stop();
  }
});

test("a bundle built as an older app than the hub's offers a reload at the first welcome", async () => {
  const hub = await StandIn.start(["--quick", "--app-version", "1.1.0"]);
  try {
    // Built as 1.0.0, served 1.1.0: a cached bundle, offered the reload at once.
    const stale = await startLocal({ url: hub.url, token: hub.token, appVersion: "1.0.0", ...quick });
    try {
      await until(() => stale.engine.welcomes >= 1 && stale.pill.status.caughtUp, 10_000, "the first catch-up");
      await until(() => stale.pill.status.updateAvailable === "1.1.0", 10_000, "the update offered");
      assert.equal(stale.engine.appVersion, "1.0.0");
    } finally {
      await stale.close();
    }
    // Built as the hub's own app: nothing to offer.
    const fresh = await startLocal({ url: hub.url, token: hub.token, appVersion: "1.1.0", ...quick });
    try {
      await until(() => fresh.engine.welcomes >= 1 && fresh.pill.status.caughtUp, 10_000, "the first catch-up");
      assert.equal(fresh.pill.status.updateAvailable, null);
    } finally {
      await fresh.close();
    }
  } finally {
    await hub.stop();
  }
});

/** A socket that welcomes every hello with `version`, and counts its dials. */
function welcomingWith(version: number, dials: { n: number }) {
  return class {
    binaryType = "arraybuffer";
    readyState = 0;
    onopen: (() => void) | null = null;
    onmessage: ((event: { data: ArrayBuffer }) => void) | null = null;
    onclose: ((event: { code: number; reason: string }) => void) | null = null;
    onerror: (() => void) | null = null;
    constructor(public url: string) {
      dials.n++;
      setTimeout(() => {
        this.readyState = 1;
        this.onopen?.();
      }, 0);
    }
    send(data: Uint8Array) {
      const said = JSON.parse(new TextDecoder().decode(data.subarray(2))) as { t: string };
      if (said.t !== "hello") return;
      const body = new TextEncoder().encode(JSON.stringify({ t: "welcome", member: "m", rev: 0, batch_ms: 10, screenful: 10, warm_most: 1, version }));
      const out = new Uint8Array(body.length + 2);
      out[0] = VERSION;
      out.set(body, 2);
      setTimeout(() => this.onmessage?.({ data: out.buffer }), 0);
    }
    close(code = 1000, reason = "") {
      if (this.readyState === 3) return;
      this.readyState = 3;
      setTimeout(() => this.onclose?.({ code, reason }), 0);
    }
  };
}

test("a welcome naming a version outside this app's range stops the line, saying why", async () => {
  for (const version of [VERSION + 1, MIN_VERSION - 1]) {
    const dials = { n: 0 };
    const socket = welcomingWith(version, dials) as unknown as typeof WebSocket;
    const { pill, engine, close } = await startLocal({ url: "ws://127.0.0.1:1", token: "t", socket, ...quick });
    try {
      await until(() => pill.status.line === "stopped", 10_000, "the line stopped");
      assert.match(pill.status.why ?? "", new RegExp(`version ${version} of the line`));
      assert.equal(engine.welcomes, 0, "a welcome it cannot read was taken");
      await new Promise((r) => setTimeout(r, 400));
      assert.equal(dials.n, 1, "dialled again after the version was refused");
    } finally {
      await close();
    }
  }
});
