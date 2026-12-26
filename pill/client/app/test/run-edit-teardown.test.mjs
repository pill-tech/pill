// A sub-agent's run screen (RunView) open while the message that started it is edited somewhere else: the edit takes the
// run out of the thread's turns, and the screen, drawn for a run that is gone, read it once more as it went
// (`Cannot read properties of null (reading 'path')`). An error there stops Solid for good (`[REACTIVITY_HALTED]`): the
// whole app froze until it was reloaded. In a real headless Chrome against a real hub, at Desktop, Tablet and Phone, for
// a run the turn started and for one nested in it:
// - the edit (`thread.edit` through the hub, as another device sends it) falls back from the run to its thread, which
//   draws the edited message;
// - the page says no error;
// - the app still answers: another screen opens, and the thread again after it.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { openAppWithRoom as openApp } from "./browser.mjs";
import { HUB, cmd } from "./deliverables-seed.mjs";
import { RUN_TIMES_ASK, RUN_TIMES_RUNS } from "../demo/seed.mjs";

const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);

const VIEWS = [
  { name: "Desktop", width: 1440, height: 900 },
  { name: "Tablet", width: 834, height: 1194, touch: true },
  { name: "Phone", width: 390, height: 844, touch: true },
];
const RUNS = [
  { what: "a run the turn started", run: RUN_TIMES_RUNS.top, title: "Check the times" },
  { what: "a run nested in it", run: RUN_TIMES_RUNS.nested, title: "Read the trace" },
];

/** The member's message in the thread that asks for the runs: its seq, as an edit names it. */
const askSeq = (hub, thread) =>
  JSON.parse(execFileSync(HUB, ["get", "transcript", J({ thread, after: 0, limit: 500 }), "--data", hub], { timeout: 20_000 }).toString()).result.findLast((p) => p.entry?.kind === "message" && p.entry?.from?.kind === "member" && p.entry?.text === RUN_TIMES_ASK)?.seq;

for (const view of VIEWS) {
  test(`${view.name}: a message edited while its run is on screen goes back to the thread, and the app goes on`, async (t) => {
    const app = await openApp({ width: view.width, height: view.height, listen: true, signal: t.signal });
    try {
      if (view.touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      for (const { what, run, title } of RUNS) {
        step(`${view.name}, ${what}: open on screen`);
        const made = await app.run(`__pill.the().send("thread.create", ${J({ project: null, title: `Edited under ${run}`, harness: "claude-code" })}).answer`);
        assert.equal(made.ok, true, J(made));
        const id = made.output.row.id;
        const go = (screen) => app.run(`(__pill.go({ project: null, screen: ${J(screen)} }), true)`);
        const row = `__pill.the().row('thread', ${J(id)})`;
        await app.until(`!!${row}`, 15_000);
        await go({ kind: "thread", id });
        await app.until(`!!document.querySelector('#th-title')`, 15_000);
        cmd(app.hub, "thread.send", { thread: id, text: RUN_TIMES_ASK });
        await app.until(`${row}?.state !== 'running' && !${row}?.turn && document.querySelectorAll('.th article.ag [data-markdown=code-block]').length >= 2`, 60_000);
        await go({ kind: "thread", id, run });
        await app.until(`document.querySelector('#th-run-title')?.textContent.trim() === ${J(title)} && document.querySelectorAll('.th-run-flow > :is(.run-msg, .run-say)').length > 0`, 20_000);

        step(`${view.name}, ${what}: its message edited elsewhere`);
        const seq = askSeq(app.hub, id);
        assert.ok(seq, "the message that started the run");
        const edited = `Never mind the times of ${run}`;
        cmd(app.hub, "thread.edit", { thread: id, message: seq, text: edited });
        const errors = () => app.said.filter((s) => s.level === "error").map((s) => s.text.slice(0, 400));
        const back = `(() => { const s = __pillRoute.place().screen; return s.kind === 'thread' && s.id === ${J(id)} && !s.run && !document.querySelector('#th-run-title') && [...document.querySelectorAll('.th article.me')].some((e) => e.textContent.includes(${J(edited)})); })()`;
        await app.until(back, 20_000).catch(async () => assert.fail(`the thread, with the edited message, in the run's place: ${J({ place: await app.run(`__pillRoute.place()`), run: await app.run(`document.querySelector('#th-run-title')?.textContent ?? null`), errors: errors() })}`));

        step(`${view.name}, ${what}: the app goes on`);
        await go({ kind: "none" });
        await app.until(`!document.querySelector('#th-title')`, 10_000).catch(() => assert.fail(`another screen opens in the thread's place: ${J(errors())}`));
        await go({ kind: "thread", id });
        await app.until(back, 15_000).catch(() => assert.fail(`the thread opens again: ${J(errors())}`));
        assert.deepEqual(errors(), [], `${view.name}, ${what}: the page said no error`);
      }
    } finally {
      await app.close();
    }
  });
}
