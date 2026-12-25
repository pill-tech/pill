// While a turn runs on the Assistant's own thread, its model stops being one the hub can run: Queue is held back (a
// queued message starts a turn of its own, on that model), its words kept and another asked for; a working one picked
// clears the notice, and the same words then queue for it. On the real app over a real hub.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { J, cmd, rows, sleep, waitFor } from "./asks-interactive-world.mjs";
import { chipOf, closePicker, openPicker, pickRow } from "./model-picker-ui.mjs";

const ROW = `document.querySelector('.cmp-model')`;
const FIELD = `document.querySelector('.comp [contenteditable]')`;
const queueBtn = `[...document.querySelectorAll('.comp .sendc button')].find((b) => b.textContent.trim() === 'Queue')`;

test("queued mid-turn on a model that cannot run: held back, and a working one picked lets it go", async (t) => {
  const app = await openApp({ bare: true, hover: true, signal: t.signal });
  try {
    const hub = app.hub;
    // A place with room for its turn: a bare demo has none (demo/seed.mjs adds its own).
    cmd(hub, "place.add", { provider: "here", name: "This Mac", kind: "node", where: "here", at_once: 8, when_full: { then: "queue" } });
    // The Assistant on Sonnet 5.5; the demo's own Gemini 3 Pro runs all along, so the hub has a default to offer.
    cmd(hub, "harness.add", { name: "claude-code", version: "1" });
    cmd(hub, "account.add", { name: "Anthropic", kind: "key", format: "anthropic", address: "https://api.anthropic.com", credential: "demo-anthropic", models: { "Sonnet 5.5": "" } });
    cmd(hub, "harness.set_auth", { harness: "claude-code", mode: "api", provider: "Anthropic" });
    cmd(hub, "workspace.set_assistant_model", { model: "Sonnet 5.5", harness: "claude-code" });
    cmd(hub, "channel.add", { name: "In-app", plugin: "dev.pill.inapp" });
    const own = await waitFor("the Assistant's thread", () => rows(hub, "workspace")[0]?.assistant_thread);
    const row = () => rows(hub, "thread").find((r) => r.id === own);
    const queued = () => (row()?.queued ?? []).map((m) => ({ text: m.text, model: m.execution_target?.model ?? null }));

    await app.until(`typeof __pill !== 'undefined' && __pill.the().status.caughtUp`, 30_000);
    await app.run(`(__pill.go({ project: null, screen: { kind: "thread", id: ${J(own)} } }), true)`);
    // demo/seed.mjs: a reply told over minutes, so the turn runs for as long as this takes.
    cmd(hub, "thread.send", { thread: own, text: "show me a long stream 600" });
    await app.until(`!!(${queueBtn})`, 60_000);
    cmd(hub, "account.turn_off", { account: "Anthropic" });
    await app.until(`__pill.the().read("settings.defaults", {}).then((d) => d.assistant_own_runs === false && !!d.runs_on)`, 20_000);
    assert.equal(row().model, "Sonnet 5.5", "the premise: its row still names it");
    assert.equal(row().state, "running", "the premise: its turn still runs");

    await app.run(`(${FIELD}.focus(), true)`);
    await app.send("Input.insertText", { text: "after this turn" });
    // The page reads the defaults again as the account's row comes to it: a moment for that, then one press.
    await sleep(1_500);
    await app.run(`((${queueBtn}).click(), true)`);
    await app.until(`!!${ROW}`, 10_000).catch(() => null);
    assert.match(await app.run(`${ROW}?.textContent ?? ''`), /^Model unavailable/, `held back: ${J(queued())}`);
    assert.deepEqual(queued(), [], "nothing is queued");
    assert.match(await app.run(`${FIELD}.textContent`), /after this turn/, "its words stay");

    await closePicker(app);
    await openPicker(app, chipOf(".cmp"));
    await pickRow(app, "Gemini 3 Pro");
    await closePicker(app);
    await app.until(`!${ROW}`, 10_000);
    assert.equal(row().state, "running", "all of it while the turn runs");
    await app.run(`((${queueBtn}).click(), true)`);
    const [sent] = await waitFor("the message queued", () => (queued().length ? queued() : null));
    assert.deepEqual(sent, { text: "after this turn", model: "Gemini 3 Pro" });
    cmd(hub, "thread.interrupt", { thread: own });
  } finally {
    await app.close();
  }
});
