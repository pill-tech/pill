// UI Perf Wave E, against a real hub: a project's new discussion whose first message carries a reference and a
// comment opens at once (the hub's answers held back), drawn as sent with its chips over the words, and drawn once as
// its copy comes. Refused by the hub (the message, the thread, nothing set up), it rolls back whole to the draft: the
// words, the reference and the comment, with why, and a thread made for it removed.
// Needs target/release/pill-hub and CHROME.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const J = JSON.stringify;
const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub], { timeout: 30_000 }).toString()).result.map((r) => r.row);
const step = (what) => console.log(`step: ${what}`);
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

const WORDS = "Plan the handoff for this";
const PENDING = `document.querySelector('.th .me.me-snt[data-pending]')`;
const ALERT = `(document.querySelector('.cmp .cmpw[data-refused]')?.textContent.trim() ?? '')`;
const ON_NEW = `(!location.hash.includes('/t/') && !!document.querySelector('#msg'))`;
const MSG = `(document.querySelector('#msg')?.value ?? '')`;
/** The member's messages on screen in these words: drawn as sent, or the transcript's copy. */
const DRAWN = `[...document.querySelectorAll('.th .me')].filter((m) => m.textContent.includes(${J(WORDS)})).length`;

/**
 * The hub's answers, as a test wants them: `create`/`attached` each `"pass"` (sent to the hub, its answer held back
 * `delay` ms) or an answer of the test's own (never sent). Every command's name is counted in `window.__names`.
 */
const answers = ({ create = "pass", attached = "pass", delay = 1500 } = {}) => `(() => {
  const p = __pill.the();
  window.__wasSend ??= p.send.bind(p);
  window.__names = [];
  window.__args = [];
  const held = (sent) => ({ ...sent, answer: sent.answer.then((v) => new Promise((r) => setTimeout(() => r(v), ${delay}))) });
  const own = (a) => ({ id: p.newId('cmd_'), answer: new Promise((r) => setTimeout(() => r(a), ${delay})) });
  const plan = { 'thread.create': ${J(create)}, 'thread.send_attached': ${J(attached)} };
  p.send = (n, a, o) => {
    window.__names.push(n);
    window.__args.push([n, a]);
    const how = plan[n];
    if (how === undefined) return window.__wasSend(n, a, o);
    return how === 'pass' ? held(window.__wasSend(n, a, o)) : own(how);
  };
  return true;
})()`;

test("a new discussion carrying a reference and a comment opens at once, and rolls back whole when refused", { timeout: 240_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const hive = rows(app.hub, "role").find((r) => r.project_role === "hive" && r.scope?.kind === "project");
    const project = hive.scope.project;
    const other = rows(app.hub, "thread").find((t) => t.project === project && t.state !== "archived");
    assert.ok(other, "a thread of the project to refer to");
    const key = `new:${project}`;
    const refs = `__pill.canvas.refs(${J(key)}).then((r) => r.map((x) => x.id))`;
    const notes = `__pill.canvas.notes(${J(key)}).then((n) => n.map((x) => x.text))`;
    const compose = async () => {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
      await app.until(ON_NEW, 20_000);
      // A draft rolled back holds them already: each once.
      if (!(await app.run(refs)).length) await app.run(`__pill.drafts.ref(${J(key)}, { kind: 'thread', id: ${J(other.id)}, title: ${J(other.title || "Referred")} })`);
      if (!(await app.run(notes)).length) await app.run(`__pill.drafts.note(${J(key)}, 'Check this line', { path: 'src/plan.ts', line: 12 })`);
      await app.until(`!!document.querySelector('#msg')`);
      await app.run(`(() => { const t = document.querySelector('#msg'); t.focus(); t.value = ${J(WORDS)}; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
      await app.until(`${MSG} === ${J(WORDS)}`);
    };
    const send = () => app.run(`document.querySelector('.comp').requestSubmit(); true`);

    step("opened at once: the thread, its bubble with the reference and the comment, the composer empty");
    await compose();
    await app.run(answers({ delay: 1500 }));
    const t0 = Date.now();
    await send();
    await app.until(`location.hash.includes('/t/') && !!${PENDING}`, 1_200);
    const opened = Date.now() - t0;
    assert.ok(opened < 1_200, `opened in ${opened}ms, before either answer (1.5s)`);
    const bubble = await app.run(`(() => { const m = ${PENDING}; return { words: m.textContent.includes(${J(WORDS)}), refs: m.querySelectorAll('.acs.sent[aria-label=References] li').length, notes: m.querySelectorAll('.anl[aria-label=Comments] li').length, raw: m.textContent.includes('pill-attached') || m.textContent.includes('Attached:') }; })()`);
    assert.deepEqual(bubble, { words: true, refs: 1, notes: 1, raw: false }, J(bubble));
    assert.equal(await app.run(MSG), "", "the composer is cleared at once");
    assert.equal(await app.run(`window.__names.filter((n) => n === 'thread.create' || n === 'thread.send_attached').join(',')`), "thread.create,thread.send_attached", "sent in order, neither waiting on the other");
    // Its copy comes: drawn once, never beside the bubble nor beside a queued row of the same words.
    for (const at of [300, 2_500, 5_000]) {
      await wait(at === 300 ? 300 : at - 300);
      assert.ok((await app.run(DRAWN)) <= 1, `drawn once at ${at}ms`);
    }
    assert.equal(await app.run(DRAWN), 1);
    // Review 1 minor 4: the one left is the hub's copy, not the bubble that never let go.
    await app.until(`!${PENDING}`, 30_000);
    assert.equal(await app.run(`[...document.querySelectorAll('.th .me')].filter((m) => m.textContent.includes(${J(WORDS)}) && !m.matches('[data-pending]')).length`), 1, "the copy, drawn once");
    assert.equal(await app.run(`location.hash.includes('/t/')`), true, "still in the thread: nothing refused");

    step("thread.send_attached refused: back to the draft, whole, with why; the thread made for it goes");
    await compose();
    await app.run(answers({ attached: { ok: false, reason: "that comment is too long" }, delay: 600 }));
    await send();
    await app.until(`location.hash.includes('/t/') && !!${PENDING}`, 1_200);
    const made = await app.run(`location.hash.split('/t/')[1]?.split(/[/?]/)[0] ?? ''`);
    await app.until(ON_NEW, 10_000);
    await app.until(`${MSG} === ${J(WORDS)}`, 5_000);
    assert.deepEqual(await app.run(refs), [other.id], "the reference is back on the draft");
    assert.deepEqual(await app.run(notes), ["Check this line"], "the comment is back on the draft");
    await app.until(`${ALERT} === 'That comment is too long'`, 5_000);
    assert.ok(await app.run(`window.__names.includes('thread.remove')`), "the thread made for it is removed");
    assert.match(made, /^thr_/, "it had opened in the thread made for it");

    step("thread.create refused: back to the draft with why; nothing to remove");
    await compose();
    await app.run(answers({ create: { ok: false, reason: "this project takes no new discussions" }, attached: { ok: false, reason: "no such thread" }, delay: 600 }));
    await send();
    await app.until(`location.hash.includes('/t/')`, 1_200);
    await app.until(ON_NEW, 10_000);
    await app.until(`${MSG} === ${J(WORDS)}`, 5_000);
    assert.deepEqual(await app.run(refs), [other.id]);
    assert.deepEqual(await app.run(notes), ["Check this line"]);
    await app.until(`${ALERT} === 'This project takes no new discussions'`, 5_000);
    assert.equal(await app.run(`window.__names.includes('thread.remove')`), false, "no thread was made");
    assert.equal(await app.run(`!!${PENDING}`), false);

    step("a briefed send refused: the brief comes back with the draft, and goes with it when sent again (Review 1 P2-1)");
    await compose();
    const brief = { project, kind: "New role", title: "Wave E brief", facts: [], instruction: "Write the Wave E brief" };
    await app.run(`(() => { __pill.briefs.set(${J(brief)}); return true; })()`);
    await app.until(`__pill.briefs.get()?.title === 'Wave E brief'`);
    await app.run(answers({ attached: { ok: false, reason: "that comment is too long" }, delay: 600 }));
    await send();
    await app.until(`location.hash.includes('/t/')`, 1_200);
    await app.until(ON_NEW, 10_000);
    await app.until(`${ALERT} === 'That comment is too long'`, 5_000);
    await app.until(`__pill.briefs.get()?.title === 'Wave E brief'`, 5_000).catch(async (e) => { throw new Error(`${e.message}: the brief is ${J(await app.run(`__pill.briefs.get()`))}`); });
    assert.equal(await app.run(MSG), WORDS, "the words back too");
    assert.deepEqual(await app.run(refs), [other.id]);
    // Sent again, for real: the brief goes with it, then off the screen.
    await app.run(answers({ delay: 0 }));
    await send();
    await app.until(`location.hash.includes('/t/')`, 5_000);
    const again = await app.run(`window.__args.find(([n]) => n === 'thread.send_attached')?.[1]?.text ?? ''`);
    assert.match(again, /Write the Wave E brief/, "the brief went with the message sent again");
    assert.equal(await app.run(`window.__args.find(([n]) => n === 'thread.create')?.[1]?.title ?? ''`), "Wave E brief", "titled by its brief");
    assert.equal(await app.run(`__pill.briefs.get()`), null, "taken once sent");

    step("refused late, after leaving for Home's New: that screen stays bare, the brief never put on it (Review 2 minor D b)");
    await compose();
    await app.run(`(() => { __pill.briefs.set(${J(brief)}); return true; })()`);
    await app.until(`__pill.briefs.get()?.title === 'Wave E brief'`);
    await app.run(answers({ attached: { ok: false, reason: "that comment is too long" }, delay: 2_500 }));
    await send();
    await app.until(`location.hash.includes('/t/')`, 1_200);
    await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
    await app.until(`location.hash === '#/new' && !!document.querySelector('#msg')`, 5_000);
    // Past the refusal (2.5s) and its rollback.
    await wait(4_000);
    assert.equal(await app.run(`location.hash`), "#/new", "still where the member went");
    assert.equal(await app.run(`__pill.briefs.get()`), null, "no brief on Home's New");
    assert.equal(await app.run(`window.__names.includes('thread.remove')`), true, "the thread made for it still goes");
    // Its own project's New: the words are back on its draft (the brief, let go of there, stays gone).
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
    await app.until(`${ON_NEW} && ${MSG} === ${J(WORDS)}`, 5_000);
    assert.equal(await app.run(`__pill.briefs.get()`), null, "no brief put back behind the member's back");

    step("nothing set up (not_set_up): back to the draft, whole, and the hub asked again");
    await compose();
    await app.run(answers({ create: { ok: false, rejected: { why: "not_set_up", reason: "Connect a harness and an account to run this", needs: ["harness"] } }, attached: { ok: false, reason: "no such thread" }, delay: 600 }));
    await send();
    await app.until(`location.hash.includes('/t/')`, 1_200);
    await app.until(ON_NEW, 10_000);
    await app.until(`${MSG} === ${J(WORDS)}`, 5_000);
    assert.deepEqual(await app.run(refs), [other.id]);
    assert.deepEqual(await app.run(notes), ["Check this line"]);
    assert.equal(await app.run(`window.__names.includes('thread.remove')`), false);
    assert.equal(await app.run(`!!${PENDING}`), false);

    step("a briefed send refused late, after a follow-up in the thread it opened: kept, the member stays there with the brief, refs and notes back, New left bare (#31985 minor 3, #36383 minor 2/3(ii))");
    await compose();
    const unseen = "Its checks, which the member never sees";
    await app.run(`(() => { __pill.briefs.set(${J({ ...brief, context: unseen })}); return true; })()`);
    await app.until(`__pill.briefs.get()?.title === 'Wave E brief'`);
    await app.run(answers({ attached: { ok: false, reason: "that comment is too long" }, delay: 3_000 }));
    await send();
    await app.until(`location.hash.includes('/t/') && !!${PENDING}`, 1_200);
    const keptId = await app.run(`location.hash.split('/t/')[1]?.split(/[/?]/)[0] ?? ''`);
    assert.match(keptId, /^thr_/);
    await app.until(`!!document.querySelector('.th #msg')`, 5_000);
    await app.run(`(() => { const t = document.querySelector('.th #msg'); t.focus(); t.value = 'And one more thing'; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    await app.run(`document.querySelector('.th .comp').requestSubmit(); true`);
    await app.until(`window.__names.includes('thread.send')`, 2_000);
    await app.until(`${ALERT} === 'That comment is too long'`, 8_000);
    assert.equal(await app.run(`location.hash.includes(${J(keptId)})`), true, "still on the kept thread, never taken back to New");
    assert.equal(await app.run(`window.__names.includes('thread.remove')`), false, "a thread written in is never removed");
    // The kept thread's draft: the member's words and the brief as drawn, never what goes unseen with it (#36910 minor 1);
    // the reference and comment back with them.
    await app.until(`${MSG}.startsWith(${J(WORDS)}) && ${MSG}.includes('Brief: New role')`, 5_000).catch(async (e) => { throw new Error(`${e.message}: ${J(await app.run(MSG))}`); });
    assert.ok(!(await app.run(MSG)).includes(unseen), "what goes unseen never in the field");
    const keptRefs = `__pill.canvas.refs(${J(keptId)}).then((r) => r.map((x) => x.id))`;
    const keptNotes = `__pill.canvas.notes(${J(keptId)}).then((n) => n.map((x) => x.text))`;
    let back = { refs: [], notes: [] };
    for (let i = 0; i < 25 && !(back.refs.length && back.notes.length); i++) {
      back = { refs: await app.run(keptRefs), notes: await app.run(keptNotes) };
      if (!(back.refs.length && back.notes.length)) await wait(200);
    }
    assert.deepEqual(back, { refs: [other.id], notes: ["Check this line"] }, "the reference and the comment are back on the kept thread's draft");
    assert.ok(rows(app.hub, "thread").some((t) => t.id === keptId), "the hub still has it");
    // Sent again from the kept thread: the brief's rest goes with the words, unseen in the field, once.
    await app.run(answers({ delay: 0 }));
    await app.run(`document.querySelector('.th .comp').requestSubmit(); true`);
    const resent = await app.until(`(() => { const s = window.__args.filter(([n, a]) => n === 'thread.send_attached' && a.thread === ${J(keptId)}); return s.length ? s[0][1].text : false; })()`, 5_000);
    assert.ok(resent.startsWith(WORDS), resent);
    assert.ok(resent.includes(unseen), `what goes unseen goes to the agent: ${resent}`);
    // The project's New: no brief and no words put back there to make a second thread.
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
    await app.until(ON_NEW, 10_000);
    await wait(500);
    assert.equal(await app.run(`__pill.briefs.get()`), null, "no brief on New");
    assert.equal(await app.run(MSG), "", "New's words empty");
  } finally {
    await app.run(`(() => { if (window.__wasSend) __pill.the().send = window.__wasSend; return true; })()`).catch(() => {});
    await app.close();
  }
});
