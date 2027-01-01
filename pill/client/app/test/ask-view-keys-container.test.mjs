// The keys on an open ask, at its row's end (`asks/ReviewQueueBar.tsx`, `.rq-kh`; `asks/review-queue.css`): a hint shown to a mouse
// that hovers on a pane wider than 592px (560px of column, 16px each side) and gone at 592px and under, decided by the
// pane through the `akv-pane` size container (ruling 4). Never on a finger, however wide the pane; and with no keys
// drawn the row's end they stand in is gone too, so what stands last keeps the column's end.
//
// The shell names the same element's container for the other screens (`design/sidebar-ux.css`, `pane mn main`, 0,4,0),
// more specifically than `.bd .main.akv` (0,3,0) named it: the ask keeps its own name beside the shell's, or the
// `@container akv-pane` query falls silent and the keys stay on a narrow pane.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args, thread) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    throw new Error(`${name} refused: ${String(e.stdout ?? "").slice(0, 800)} ${String(e.stderr ?? "").slice(0, 400)}`);
  }
};
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const SHOTS = process.env.PILL_SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });

/** A JPEG of the page (small enough to bring back from a build sandbox's log). */
const jpeg = async (app, path) => {
  const g = await app.send("Page.captureScreenshot", { format: "jpeg", quality: 70 });
  writeFileSync(path, Buffer.from(g.data, "base64"));
};

const view = (id) => `document.querySelector(${J(`.main.akv[data-ask="${id}"]`)})`;
const li = (id) => `document.querySelector(${J(`.main .akrl > li[data-ask-id="${id}"]`)})`;

/** The pane's container names, its content width (what the query measures), and whether the keys are drawn. */
const KEYS = (id) => `(() => {
  const m = ${view(id)};
  const k = m?.querySelector('.akv-end > .rq-kh');
  const c = m ? getComputedStyle(m) : null;
  const inner = m ? m.clientWidth - parseFloat(c.paddingLeft) - parseFloat(c.paddingRight) : 0;
  return {
    names: c ? c.containerName.split(/\\s+/) : [],
    type: c?.containerType ?? null,
    inner: Math.round(inner),
    keys: !!k,
    shown: !!k && getComputedStyle(k).display !== 'none' && k.getBoundingClientRect().width > 0,
    end: m?.querySelector('.akv-nav > .akv-end') ? getComputedStyle(m.querySelector('.akv-nav > .akv-end')).display : null,
  };
})()`;

/** Sets the pane's content box to `w` px (null: back to the shell's own width) and waits two frames for the query. */
const paneWidth = (id, w) => `(async () => {
  const m = ${view(id)};
  if (${w === null}) { m.style.removeProperty('width'); m.style.removeProperty('box-sizing'); m.style.removeProperty('flex'); }
  else { m.style.setProperty('box-sizing', 'content-box', 'important'); m.style.setProperty('width', '${w}px', 'important'); m.style.setProperty('flex', 'none', 'important'); }
  await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
  return true;
})()`;

/** One of two asks of a project of the test's own (the demo's hold enough that a group shows only its first few), opened from the list. */
async function openOne(app, mode) {
  const made = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
  const project = made(cmd(app.hub, "project.create", { name: `Keys pane ${mode}` }));
  assert.ok(project, "the project");
  const thread = made(cmd(app.hub, "thread.create", { project, title: `Keys pane (${mode})` }));
  assert.ok(thread, "the thread");
  const ids = [];
  for (const n of [1, 2]) {
    const title = `Pick the release day ${n} (${mode})`;
    cmd(app.hub, "ask.raise", {
      title,
      context: "The launch needs a day before Friday.",
      parts: [{ id: "day", kind: "choice", question: "Which day do we ship?", options: [{ id: "fri", label: "Friday", consequence: "Before the weekend." }, { id: "mon", label: "Monday", consequence: "A quieter start." }], recommended: "fri" }],
    }, thread);
    const id = rows(app.hub, "ask").find((a) => a.title === title)?.id;
    assert.ok(id, `${title} raised`);
    ids.push(id);
  }
  const [id] = ids;
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
  await app.until(`!!${li(id)}?.querySelector('.ar')`, 20_000);
  await app.until(`__pillFocus.pressCounts(${J(`row:${id}`)}, performance.now())`, 10_000);
  await app.run(`${li(id)}.querySelector('.ar').click()`);
  await app.until(`!!${view(id)}?.querySelector('.akv-end > .rq-kh')`, 20_000);
  return id;
}

test("the open ask's keys show on a pane wider than 592px and are gone at 592px and under (akv-pane kept beside the shell's names)", async (t) => {
  for (const mode of ["ink", "paper"]) {
    const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
    try {
      if (mode === "paper") {
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === 'paper' && !!document.querySelector('.col, .main')`, 30_000);
      }
      step(`${mode}: opened from the list, so the stepper and its keys are drawn`);
      const id = await openOne(app, mode);

      const wide = await app.run(KEYS(id));
      const say = (at) => `${mode}: ${J(at)}`;
      for (const n of ["pane", "mn", "main", "akv-pane"]) assert.ok(wide.names.includes(n), `the pane keeps the name ${n}: ${say(wide)}`);
      assert.equal(wide.type, "inline-size", say(wide));
      assert.ok(wide.inner > 592, `1440 wide, the pane is past 592px: ${say(wide)}`);
      assert.equal(wide.shown, true, `the keys show on a wide pane: ${say(wide)}`);
      if (SHOTS) await jpeg(app, join(SHOTS, `ask-keys-1440-${mode}.jpg`));

      step(`${mode}: 592px of pane and under, the keys are gone; past it, back`);
      for (const [w, shown] of [[592, false], [480, false], [593, true], [720, true]]) {
        // A scrollbar takes from the content box: set again by what was measured, so the query sees exactly w.
        await app.run(paneWidth(id, w));
        let at = await app.run(KEYS(id));
        if (at.inner !== w) {
          await app.run(paneWidth(id, w + (w - at.inner)));
          at = await app.run(KEYS(id));
        }
        assert.equal(at.inner, w, `the pane is ${w}px: ${say(at)}`);
        assert.equal(at.shown, shown, `at ${w}px the keys are ${shown ? "shown" : "gone"}: ${say(at)}`);
        assert.equal(at.end, shown ? "flex" : "none", `and the row's end with them: ${say(at)}`);
        if (SHOTS && w === 480) await jpeg(app, join(SHOTS, `ask-keys-pane480-${mode}.jpg`));
      }
      await app.run(paneWidth(id, null));
      assert.equal((await app.run(KEYS(id))).shown, true, "the shell's own width again: shown");
    } finally {
      await app.close();
    }
  }
});

test("on a finger the keys are never drawn, however wide the pane (an iPad on its side beside the Inbox), and the sync's words keep the row's end", async (t) => {
  const app = await openApp({ width: 1366, height: 1024, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    await app.until(`matchMedia('(hover: none) and (pointer: coarse)').matches`, 5_000);
    const id = await openOne(app, "finger");
    await app.until(`!!document.querySelector('.app.ib-on') && !!${view(id)}?.querySelector('.akv-x')`, 10_000);
    const at = await app.run(KEYS(id));
    assert.ok(at.inner > 592, `the pane beside the list is past 592px, so the width alone would show them: ${J(at)}`);
    assert.deepEqual({ keys: at.keys, shown: at.shown, end: at.end }, { keys: true, shown: false, end: "none" }, J(at));
    if (SHOTS) await jpeg(app, join(SHOTS, "ask-keys-1366-finger.jpg"));

    step("the sync's words last in the row: on the column's end, no gap left for the keys");
    await app.run(`__pill.showSync({ phase: "history", initial: false, rows: 3460, totalRows: 10175 }).then(() => true)`);
    await app.until(`[...${view(id)}.querySelectorAll('.akv-nav > .sy-st')].some((e) => e.getClientRects().length && /Syncing/.test(e.textContent))`, 5_000);
    const off = await app.run(`(() => { const n = ${view(id)}.querySelector('.akv-nav'), w = [...n.querySelectorAll(':scope > .sy-st')].find((e) => e.getClientRects().length); return n.getBoundingClientRect().right - parseFloat(getComputedStyle(n).paddingRight) - w.getBoundingClientRect().right; })()`);
    assert.ok(Math.abs(off) <= 1, `the words end ${off}px short of the row's end`);
  } finally {
    await app.close();
  }
});
