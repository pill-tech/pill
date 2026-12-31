// The two chips a badge stands in, what fills a control for a while (words typed, a turn running, a send that failed), and
// the palettes drawn over a page: button-hover-ui.test.mjs and its pictures.

import { load } from "./appearance-lib.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { addChain } from "./failover-world.mjs";

const J = JSON.stringify;
const MSG = `document.querySelector('.cmp #msg')`;

/** What a page is brought to once it is open (`then` in button-hover-browser.mjs `pages`). */
const then = {
  /** Words typed and not sent: Send fills; beside a running turn, Queue and Steer come and Stop steps back. */
  draft: async (app) => {
    await app.run(`(() => { const t = ${MSG}; t.focus(); t.value = 'Check the totals block'; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    await app.until(`!!document.querySelector('.cmp .comp:has(.rte:not([data-empty])) .snd')`, 5_000);
  },
  /** A message whose file the hub refused: Retry, Edit and Cancel under it. The refusal waits until the message is sent. */
  failed: async (app) => {
    await app.run(`(() => { const p = __pill.the(), o = p.send.bind(p); window.__no = []; p.send = (n, a, x) => (n === 'attachment.upload' ? { id: 'held', answer: new Promise((r) => window.__no.push(() => r({ ok: false, reason: 'Connection lost' }))) } : o(n, a, x)); return true; })()`);
    await then.draft(app);
    await app.run(`(() => { const t = ${MSG}, d = new DataTransfer(); t.focus(); d.items.add(new File([new Uint8Array(64)], 'totals.pdf', { type: 'application/pdf' })); t.dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true })); return true; })()`);
    await app.until(`window.__no.length === 1 && !!document.querySelector('.cmp #msg .ich[data-pending]')`, 10_000);
    await app.run(`(document.querySelector('form.comp:not([data-parked] *)').requestSubmit(), true)`);
    await app.until(`!!document.querySelector('.me-up, .cmp-up')`, 5_000);
    await app.run(`(window.__no.forEach((f) => f()), true)`);
    await app.until(`!!document.querySelector('.me-up-retry-in')`, 10_000);
  },
  /** A thread stepped out of the page into the mini pill: Expand, in the text's colour. */
  mini: async (app, thread) => {
    await app.until(`!!globalThis.__pill?.split`, 10_000);
    await app.run(`(__pill.split.detach(${J(thread)}), true)`);
    await app.until(`!!document.querySelector('.map .map-exp')`, 10_000);
  },
  /** Memory's Copy prompt, just pressed: held as it is for its two seconds. */
  copied: async (app) => {
    await app.until(`!!document.querySelector('.mmcp .u-btn')`, 15_000);
    await app.run(`(document.querySelector('.mmcp .u-btn').setAttribute('data-copied', ''), true)`);
  },
};

/**
 * A project, a plain discussion, one in an Isolated VM ("VM"), one behind a chain of sandboxes ("+N") and one whose turn
 * runs for minutes. `chain.done` stops what the chain needs.
 */
export async function seedChips(app) {
  const project = app.world.projects[0] ?? null;
  const studio = rows(app.hub, "node").find((n) => n.name === "Studio server")?.id;
  const chain = addChain(app.hub);
  const made = (title, target) => {
    const a = cmd(app.hub, "thread.create", { title, project: null, harness: "claude-code" });
    const id = a.result?.output?.row?.id ?? a.output?.row?.id ?? a.result?.row?.id ?? a.row?.id;
    if (!id) throw new Error(`thread.create: ${JSON.stringify(a)}`);
    if (target) cmd(app.hub, "thread.set_target", { thread: id, target });
    return { project: null, id };
  };
  const thread = made("Where the chips stand"), running = made("A turn that runs");
  cmd(app.hub, "thread.send", { thread: running.id, text: "show me a long stream 900" });
  return { project, studio, thread, running, vm: made("In an Isolated VM", `vm:${studio}`), count: made("Behind a chain of sandboxes", "sandbox:auto"), chain, then };
}

/** `""` Pill Default, a palette's id, or `+` and an accent over Pill Default, as the app's own sheet. */
export async function looksOf(names) {
  const P = await load("appearance/palettes.ts"), S = await load("appearance/sheet.ts");
  return names.map((n) => ({ name: n || "pill", css: n.startsWith("+") ? S.sheetCss(S.lookOf(P.PILL, n.slice(1))) : n ? S.sheetCss(S.lookOf(P.presetOf(n), null)) : "" }));
}
