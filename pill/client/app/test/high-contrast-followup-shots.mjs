// Pictures of Windows' High Contrast (`forced-colors: active`) in the running app, for the UI quality gate's look by eye
// (engineering/ui-quality-gate): Find in a thread (its bar, its switches on and off, the match stepped onto beside the
// others, the way back to the live end) and in a task's own flow, a metered session's screenshots (a phone's sheet, the
// frame shown, one enlarged), the icon buttons of an outcome's and a task's heads and of the Assistant's bar, and the
// kit's two fields under a chosen accent; at the desktop (1440x900, a mouse), a tablet (834x1194, a finger) and a phone
// (390x844, a finger). Then the second wave's (itm_01MAV0ZFVX4MDRDGZA9S5941PQ): a finger's controls with a clear edge (a
// code block's Wrap and Copy in a thread and a doc, a command's in a thread, the composer's buttons, a task's Holder) and
// Find inside a file, a diff and a Word document, its field typed in. The scenes are high-contrast-forced-colors.test.mjs's too. Not a test of the suite.
//
//   CHROME=… node test/high-contrast-followup-shots.mjs <folder> [<an older build's dist>]
//   (VIEWS=phone,tablet and SCENES=^composer take some of them)
//
// With an older build each scene is also taken `-before`, in the same page with that build's stylesheets in place of its
// own, and with no forced colors the two must be the same picture byte for byte: a difference is a failure (exit 1). One
// pixel by one step of 255 is said and let by: Chrome rounds one of the sidebar's either way each time a sheet is put in
// force, one with the same words too.

import { cpSync, mkdirSync, mkdtempSync, readdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { CANVAS_ASK, INTEGRATION_ICONS_LIVE_ASK } from "../demo/seed.mjs";
import { openApp } from "./browser.mjs";
import { cmd, registerKept, rows, workbookOf } from "./deliverables-seed.mjs";
import { DOCX, docWith, paraXml, tableXml } from "./docs-rtl-fixture.mjs";
import { MODES, VIEWS, at, atScene, offering, scenes, seedScenes, wait } from "./high-contrast-forced-colors-shots.mjs";
import { keyTo, places } from "./high-contrast-keyboard-shots.mjs";

const J = JSON.stringify;
const HOME = { hash: "", ready: `!!document.querySelector('.col, .main') && __pill.the().status.caughtUp` };
/** A Wiki doc with a match in each kind of words Find meets: plain, bold beside plain, a link's, code's, and a table's small ones. */
const DOC = { slug: "harbor-notes", title: "Harbor notes", body: "The harbor opens at six.\n\nWalk the **harbor gate** twice before noon.\n\nSee the [harbor list](https://example.com/list) for the berths.\n\nSet `harbor.yaml` once.\n\n| Harbor | Berths |\n| --- | --- |\n| Old harbor | 12 |\n| New quay | 8 |\n" };
/** A Wiki doc with code to wrap, on the page and in a callout. */
const CODE_DOC = { slug: "dock-runbook", title: "Dock runbook", body: "Open the sluice, then check the level.\n\n```sh\nsluice open --gate north --until-level 4.2 --notify quay-crew@example.com --log /var/log/sluice.log\n```\n\n> [!NOTE]\n> The south gate takes longer.\n>\n> ```sh\n> sluice open --gate south --until-level 4.2\n> ```\n" };
/** The files Find looks inside: "levant" in plain words, bold beside plain, a link, code and a table; twice and more in each. */
const NOTES = "# Levant budget\n\nThe Levant line moves to October. Gulf stays where it was.\n\nRead **the Levant** plan first, then the [Levant forecast](https://example.com/levant).\n\nSet `levant.yaml` once.\n\n| Region | Spend |\n| --- | --- |\n| Levant | 23 |\n| Gulf | 42 |\n";
const DIFF = "--- a/src/budget.rs\n+++ b/src/budget.rs\n@@ -1,8 +1,9 @@\n /// The Levant budget, by region.\n pub struct Budget {\n-    pub gulf: u32,\n+    pub gulf: u64,\n+    pub maghreb: u64,\n     pub levant: u64,\n }\n impl Budget {\n-    pub fn total(&self) -> u64 { self.gulf + self.levant }\n+    pub fn total(&self) -> u64 { self.gulf + self.levant + self.maghreb }\n }\n";
/** The first `selector` in sight. */
const seen = (selector) => `[...document.querySelectorAll(${J(selector)})].find((e) => e.getClientRects().length)`;
const go = (project, screen) => `(__pill.go(${J({ project, screen })}), true)`;

/**
 * The app with a long discussion to search, once its history is told, on what the other High Contrast scenes read.
 * `accents`: on a hub that offers Appearance, so an accent can be chosen.
 */
export async function openFollowup({ accents = false, signal = null, ...options }) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  if (accents) process.env.PILL_DEMO_HUB_ENV = offering(had, "appearance_customization");
  const app = await openApp({ plugins: true, long: 1, entries: 1200, ...options, signal }).finally(() => {
    if (!accents) return;
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  });
  try {
    const thread = app.world.long[0];
    for (let i = 0; i < 240 && !(Number(rows(app.hub, "thread").find((t) => t.id === thread)?.last_seq ?? 0) > 400); i++) await wait(1000);
    const ids = seedScenes(app);
    const items = rows(app.hub, "item").filter((i) => i.outcome && !i.closed && i.state !== "closed");
    const task = items.find((i) => i.claim?.thread) ?? items[0];
    const project = rows(app.hub, "thread").find((t) => t.id === thread)?.project ?? null;
    const wrote = cmd(app.hub, "wiki.write", { project: ids.project, ...DOC, summary: "Notes for the shots", expected_version: 0, change_summary: "New" });
    if (wrote?.ok === false) throw new Error(`the doc was not written: ${J(wrote).slice(0, 300)}`);
    const code = cmd(app.hub, "wiki.write", { project: ids.project, ...CODE_DOC, summary: "Code for the shots", expected_version: 0, change_summary: "New" });
    if (code?.ok === false) throw new Error(`the doc with code was not written: ${J(code).slice(0, 300)}`);
    const keep = (name, mime, bytes) => registerKept(app.hub, { project, thread, name, mime, bytes: Buffer.from(bytes) });
    const files = {
      notes: keep("Levant notes.md", "text/markdown", NOTES),
      diff: keep("budget.diff", "text/x-diff", DIFF),
      office: keep("Levant plan.docx", DOCX, await docWith(["The Levant plan", "Hiring in the Levant ran ahead of budget by two roles.", "Gulf stays where it was, and so does the Levant travel line."].map((text) => paraXml({ text })).join("") + tableXml([["Region", "Spend"], ["Levant", "23"]]))),
      sheet: keep("Levant regions.xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", workbookOf({ Summary: [["Region", "Spend"], ["Levant", 23]], Detail: [["City", "Region"], ["Beirut", "Levant"]] })),
    };
    return Object.assign(app, { ids, files, find: { thread, project, task: task.id, outcome: task.outcome, home: task.project ?? null } });
  } catch (e) {
    await app.close();
    throw e;
  }
}

/** What is typed in the Find bar in sight, and its count waited on. */
async function find(app, text) {
  await app.until(`!!${seen(".tf-in")}`, 10_000);
  await app.run(`(() => { const i = ${seen(".tf-in")}; i.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, ${J(text)}); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
  await app.until(`/[1-9]/.test(${seen(".tf-n")}?.textContent ?? '')`, 20_000);
}
/** Find asks the hub again as a switch turns or an older page is read, and its answer can put it back on the first match. */
const answered = (app) => app.until(`(() => { const n = ${seen(".tf-n")}; return !!n && n.getAttribute('aria-busy') !== 'true'; })()`, 20_000);
/** `ms`, and then two frames drawn: Find marks its match in the frame after a step, however late a busy machine draws it. */
const framed = (app, ms) => wait(ms).then(() => app.run(`Promise.race([new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))), new Promise((r) => setTimeout(r, 10_000))]).then(() => true)`));
const enter = (app, shiftKey) => app.run(`(${seen(".tf-in")}.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', shiftKey: ${shiftKey}, bubbles: true, cancelable: true })), true)`);
/**
 * Find walked back, `most` steps at most, each once the hub has answered the one before, until `there` holds and still
 * does a second on, on the same match.
 */
async function stepTo(app, most, there) {
  const on = async () => ((await there()) ? J(await app.run(CURRENT)) : null);
  for (let i = 0; ; i++) {
    await answered(app);
    const was = await on();
    if (was && (await wait(1000), (await on()) === was)) return true;
    if (i >= most) return false;
    if (!was) (await enter(app, true), await framed(app, 600));
  }
}
/** Find opened as a person opens it: a finger's from the head, a mouse's by the platform's own key. */
const openBar = (app, within) => app.run(`(() => { const b = ${seen(`${within} .tf-open`)}; if (b) b.click(); else { const mac = /Mac|iPhone|iPad/.test(navigator.userAgent); document.dispatchEvent(new KeyboardEvent('keydown', { key: 'f', metaKey: mac, ctrlKey: !mac, bubbles: true, cancelable: true })); } return true; })()`);
/** A switch of the Find bar in sight, by its words, turned on or off. */
export async function toggle(app, words, on) {
  const b = `[...document.querySelectorAll('.tf-opts .tf-t[aria-pressed]')].find((e) => e.getClientRects().length && e.textContent.trim() === ${J(words)})`;
  await app.run(`(() => { const b = ${b}; if (b.getAttribute('aria-pressed') !== ${J(String(on))}) b.click(); return true; })()`);
  await app.until(`${b}?.getAttribute('aria-pressed') === ${J(String(on))}`, 5_000);
  await wait(500);
  await answered(app);
}
/** The match stepped onto and one more in sight: Find walked back until both are. */
const PAIR = `(() => { const now = [...(CSS.highlights.get('pill-find-current') ?? [])], other = (r) => !now.some((x) => x.startContainer === r.startContainer && x.startOffset === r.startOffset); const box = (n) => [...(CSS.highlights.get(n) ?? [])].filter((r) => n === 'pill-find-current' || other(r)).map((r) => r.getClientRects()[0]).filter((b) => { if (!b || b.width < 8 || b.top < 0 || b.bottom > innerHeight) return false; const e = document.elementFromPoint((b.left + b.right) / 2, (b.top + b.bottom) / 2); return !!e?.closest('.msgs'); }); return box('pill-find-current').length > 0 && box('pill-find').length > 0; })()`;

/** The match stepped onto: the words it is in, their size, and whether each element it runs through, and no other, is marked. */
export const CURRENT = `(() => { const r = [...(CSS.highlights.get('pill-find-current') ?? [])][0]; if (!r) return null; const c = r.commonAncestorContainer, on = []; const w = document.createTreeWalker(c.nodeType === 3 ? c.parentNode : c, NodeFilter.SHOW_TEXT); for (let n = w.nextNode(); n; n = w.nextNode()) if (r.intersectsNode(n) && !(n === r.endContainer && !r.endOffset) && !(n === r.startContainer && r.startOffset === n.length)) on.push(n.parentElement); const set = [...new Set(on)], got = [...document.querySelectorAll('[data-tf-current]')]; return { in: set.map((e) => e.closest('a') ? 'a' : e.closest('code, [data-markdown=inline-code]') ? 'code' : e.closest('th, [data-markdown=th]') ? 'th' : e.closest('td, [data-markdown=td]') ? 'td' : (e.dataset.markdown ?? e.tagName.toLowerCase())), size: Math.min(...set.map((e) => parseFloat(getComputedStyle(e).fontSize))), marked: got.length === set.length && set.every((e) => got.includes(e)), boxes: [...r.getClientRects()].filter((b) => b.width > 2).map((b) => [b.left, b.top, b.right, b.bottom]) }; })()`;
/** A step of the doc's own Find. */
export const wikiStep = async (app) => (await app.run(`(document.querySelector('.wk .wk-find-in').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })), true)`), await framed(app, 450));
export async function wikiFind(app, text) {
  await app.run(`(() => { const i = document.querySelector('.wk .wk-find-in'); i.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, ${J(text)}); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
  await app.until(`/^[1-9]/.test(document.querySelector('.wk .wk-find-n')?.textContent ?? '')`, 10_000);
  await framed(app, 500);
}

/** A finished reply with code in it: found once among the seeded discussions, then kept. */
async function codeTalk(app) {
  if (app.codeTalk) return app.codeTalk;
  for (const t of rows(app.hub, "thread").filter((t) => t.id !== app.find.thread && Number(t.last_seq ?? 0) > 3 && t.state !== "running")) {
    await app.run(go(t.project ?? null, { kind: "thread", id: t.id }));
    if (!(await app.until(`location.hash.includes(${J(t.id)}) && !!document.querySelector('.th .msgs [data-k]')`, 10_000).then(() => true, () => false))) continue;
    await wait(700);
    if (await app.run(`!!document.querySelector('.th .msgs [data-markdown=code-header] .u-wrap') && !document.querySelector('.comp .sendc .stp')`)) return (app.codeTalk = { thread: t.id, project: t.project ?? null });
  }
  throw new Error("no discussion with code");
}
/** A discussion of its own whose reply ends in a command to run: said once, then kept. */
async function shellTalk(app) {
  if (app.shellTalk) return app.shellTalk;
  const project = app.ids.project;
  const made = await app.run(`__pill.the().send("thread.create", ${J({ project, title: "Launch checks", harness: "claude-code" })}).answer`);
  if (!made?.ok) throw new Error(`no discussion of its own: ${J(made)}`);
  const thread = made.output.row.id;
  await app.run(`__pill.the().send("thread.send", ${J({ thread, text: CANVAS_ASK })}).answer.then(() => true)`);
  await openTalk(app, { project, thread });
  await app.until(`!!document.querySelector('.th .msgs .cbhd button.u-wrap') && !document.querySelector('.comp .sendc .stp')`, 120_000);
  return (app.shellTalk = { project, thread });
}
/** A discussion of its own whose turn still runs: held open ten minutes by the stand-in, and asked again well before. */
async function liveTalk(app) {
  const t = app.liveTalk, state = () => rows(app.hub, "thread").find((r) => r.id === app.liveTalk.thread)?.state;
  if (t && Date.now() - t.since < 480_000 && state() === "running") return t;
  if (t && state() === "running") {
    await app.run(`__pill.the().send("thread.interrupt", ${J({ thread: t.thread })}).answer.then(() => true)`);
    for (let i = 0; i < 60 && state() === "running"; i++) await wait(500);
  }
  if (!t) {
    const project = app.ids.project;
    const made = await app.run(`__pill.the().send("thread.create", ${J({ project, title: "Quay hours", harness: "claude-code" })}).answer`);
    if (!made?.ok) throw new Error(`no discussion of its own: ${J(made)}`);
    app.liveTalk = { thread: made.output.row.id, project, since: 0 };
  }
  await app.run(`__pill.the().send("thread.send", ${J({ thread: app.liveTalk.thread, text: INTEGRATION_ICONS_LIVE_ASK })}).answer.then(() => true)`);
  for (let i = 0; i < 180 && state() !== "running"; i++) await wait(500);
  if (state() !== "running") throw new Error(`its turn never ran: ${state()}`);
  // Its lines said, the last one's work still running.
  await wait(2500);
  app.liveTalk.since = Date.now();
  return app.liveTalk;
}
/** The composer's words: `text` typed as a keyboard types it, or all of them taken out. */
export async function draft(app, text) {
  const field = seen(".comp .rte");
  await app.run(`(${field}.focus(), document.execCommand('selectAll'), document.execCommand('delete'), true)`);
  await app.until(`${field}.hasAttribute('data-empty')`, 5_000);
  if (text) {
    await app.send("Input.insertText", { text });
    await app.until(`!${field}.hasAttribute('data-empty')`, 5_000);
  }
  await wait(400);
}
/** Such a discussion open: its address first, as the one before it may have code, or a composer, of its own. */
async function openTalk(app, t) {
  await app.run(go(t.project, { kind: "thread", id: t.thread }));
  await app.until(`location.hash.includes(${J(t.thread)}) && !!document.querySelector('.th .msgs [data-k]')`, 20_000);
  await wait(700);
}
/** The heads of the blocks in a reply (its code, a command to run) and in a doc. */
export const BLOCK = { code: ".th .msgs [data-markdown=code-header]", shell: ".th .msgs .cbhd", doc: ".wk [data-markdown=code-header]" };
const wrapButton = (head) => `document.querySelector(${J(`${head} button.u-wrap`)})`;
/** Wrap on the first block with such a `head` in sight, nothing over it: brought to the middle, and still there two looks later. Answers how often it had to be brought. */
export async function codeInSight(app, head) {
  const b = wrapButton(head);
  const there = `(() => { const r = ${b}?.getBoundingClientRect(); return !!r && r.width > 1 && r.top > 60 && r.bottom < innerHeight - 60 && ${b}.contains(document.elementFromPoint((r.left + r.right) / 2, (r.top + r.bottom) / 2)); })()`;
  let held = 0, brought = 0;
  for (let i = 0; i < 12 && held < 2; i++) {
    if (await app.run(there)) held++;
    else (held = 0, brought++, await app.run(`(${b}?.scrollIntoView({ block: 'center' }), true)`));
    await wait(350);
  }
  if (held < 2) throw new Error(`the code is not in sight: ${J(await app.run(`(() => { const e = ${b}, r = e?.getBoundingClientRect(); return { hash: location.hash, all: document.querySelectorAll('button.u-wrap').length, at: r && [r.left, r.top, r.width, r.height] }; })()`))}`);
  return brought;
}
/** Wrap on the first block with such a `head` turned on or off, the block in the middle: scrolled to by the reader's own wheel first, as a thread just opened keeps its place until then. */
export async function wrap(app, head, on) {
  const b = wrapButton(head);
  await app.until(`!!${b}`, 15_000);
  await app.run(`(() => { const b = ${b}; if (b.getAttribute('aria-pressed') !== ${J(String(on))}) b.click(); return true; })()`);
  await app.until(`${b}?.getAttribute('aria-pressed') === ${J(String(on))}`, 5_000);
  const [x, y] = await app.run(`(() => { const r = document.querySelector(${J(head)}).getBoundingClientRect(); return [(r.left + r.right) / 2, innerHeight / 2]; })()`);
  await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x, y, deltaX: 0, deltaY: 40 });
  await wait(300);
  await codeInSight(app, head);
}
/** The file open whole, wherever this size puts it; and its Find with `text` typed, by the platform's own key. */
const SURFACE = "section.dlv:not([data-placement=inline])";
export async function fileFind(app, field, count, text) {
  const mark = `document.querySelector(${J(SURFACE)})`;
  await app.run(`(${mark}.querySelector('.dlv-title')?.focus({ preventScroll: true }), true)`);
  for (let i = 0; i < 8 && !(await app.run(`!!${seen(field)}`)); i++) {
    await app.run(`(() => { const mac = /Mac|iPhone|iPad/.test(navigator.userAgent), s = ${mark}; (s.contains(document.activeElement) ? document.activeElement : s).dispatchEvent(new KeyboardEvent('keydown', { key: 'f', code: 'KeyF', metaKey: mac, ctrlKey: !mac, bubbles: true, cancelable: true, composed: true })); return true; })()`);
    await wait(700);
  }
  await app.until(`!!${seen(field)}`, 5_000);
  await app.run(`(() => { const i = ${seen(field)}; i.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, ${J(text)}); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
  // A workbook is looked through once asked.
  if (field === FILE_FIND.sheet[0]) await fileStep(app, field);
  await app.until(`/[1-9]/.test(${seen(count)}?.textContent ?? '')`, 20_000);
  await wait(600);
}
/** The next match of a file's Find. */
export const fileStep = async (app, field) => (await app.run(`(() => { const i = ${seen(field)}; if (i.form) i.form.requestSubmit(); else i.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); return true; })()`), await wait(600));
export const FILE_FIND = { surface: [".dlv-find .dlv-find-input", ".dlv-find .dlv-readout"], office: [".dlv-docfind-input", ".dlv-docfind-count"], sheet: [".dlv-ss-find-q", ".dlv-ss-find-n"] };
/** Each part of the page and of every open shadow root in it that `selector` names. */
const DEEP = `const deep = (root, sel) => [...root.querySelectorAll(sel), ...[...root.querySelectorAll('*')].filter((e) => e.shadowRoot).flatMap((e) => deep(e.shadowRoot, sel))];`;
/** The match a file's Find stands on: what it is in, whether that and nothing else is marked, whether in a shadow root, and its boxes. */
export const FILE_CURRENT = (name, attr) => `(() => { ${DEEP} const r = [...(CSS.highlights.get(${J(name)}) ?? [])][0]; if (!r) return null; const c = r.commonAncestorContainer, on = new Set(); if (c.nodeType === 3) on.add(c.parentElement); else { const w = document.createTreeWalker(c, NodeFilter.SHOW_TEXT); for (let n = w.nextNode(); n; n = w.nextNode()) if (r.intersectsNode(n) && !(n === r.endContainer && !r.endOffset) && !(n === r.startContainer && r.startOffset === n.length)) on.add(n.parentElement); } const got = deep(document, '[${attr}]'); return { words: r.toString(), in: [...on].map((e) => e.closest('a') ? 'a' : e.closest('code') && !e.closest('pre') ? 'code' : e.closest('td, th') ? 'td' : e.localName), shadow: c.getRootNode() instanceof ShadowRoot, marked: got.length === on.size && got.every((e) => on.has(e)), boxes: [...r.getClientRects()].filter((b) => b.width > 2).map((b) => [b.left, b.top, b.right, b.bottom]) }; })()`;

/** Each place of this wave, as `atScene` takes it, `null` where a size has none. */
export function followups(app) {
  const f = app.find;
  const openFind = async (a) => {
    await openBar(a, ".th");
    await find(a, "gateway");
    await enter(a, true);
    await wait(700);
  };
  const thread = { ...HOME, open: go(f.project, { kind: "thread", id: f.thread }), opened: `!!document.querySelector('.th .msgs [data-k]')` };
  return {
    // One switch on, the others off; the match stepped onto with another beside it.
    find: () => ({
      ...thread,
      name: "find",
      act: async (a) => {
        await openFind(a);
        await toggle(a, "Tool output", true);
        if (!(await stepTo(a, 12, () => a.run(PAIR)))) throw new Error("no two matches in sight");
      },
    }),
    // The match stepped onto in small words (a changed file's name, code), with another in sight.
    small: () => ({
      ...thread,
      name: "find-small",
      act: async (a) => {
        await openFind(a);
        await toggle(a, "Tool output", true);
        const there = async () => (await a.run(PAIR)) && (await a.run(CURRENT))?.size <= 13;
        if (!(await stepTo(a, 16, there))) throw new Error("no match in small words stepped onto");
      },
    }),
    // A Wiki doc's Find, which paints as a thread's: on its first match.
    wiki: () => ({
      ...HOME,
      name: "find-doc",
      open: go(app.ids.project, { kind: "wiki", slug: DOC.slug }),
      opened: `/berths/.test(document.querySelector('.wk .wk-read .wk-md')?.textContent ?? '') && !!${seen(".wk .wk-find-open")}`,
      act: async (a) => {
        await wait(500);
        await a.run(`(${seen(".wk .wk-find-open")}.click(), true)`);
        await a.until(`!!document.querySelector('.wk .wk-find-in')`, 10_000);
        await wikiFind(a, "harbor");
      },
    }),
    // The same, stepped onto its link, with Pill's theme and the system's palette apart: the link's line is its own ink.
    link: () => ({
      ...followups(app).wiki(),
      name: "find-link",
      scheme: (mode) => MODES.find((m) => m !== mode),
      act: async (a) => {
        await followups(app).wiki().act(a);
        // The doc's title is a match too where the page draws it: stepped to the link, however many come before.
        const there = async () => (await a.run(CURRENT))?.in.includes("a");
        for (let i = 0; i < 7 && !(await there()); i++) await wikiStep(a);
        if (!(await there())) throw new Error("the link is not the match stepped onto");
      },
    }),
    // Round to the thread's first messages: away from its live end, the way back is offered.
    jump: () => ({
      ...thread,
      name: "find-jump",
      act: async (a) => {
        await openBar(a, ".th");
        await find(a, "artifact store");
        for (let i = 0; i < 6 && !(await a.run(`!!document.querySelector('.tf-jump')`)); i++) (await enter(a, false), await wait(1200));
        await a.until(`!!document.querySelector('.tf-jump')`, 20_000);
        await wait(700);
      },
    }),
    task: () => ({
      ...HOME,
      name: "task",
      open: go(f.home, { kind: "outcome", id: f.outcome, item: f.task }),
      opened: `!!${seen(".tkd .tf-open, .tkd .ih")}`,
    }),
    taskFind: () => ({
      ...HOME,
      name: "task-find",
      open: go(f.home, { kind: "outcome", id: f.outcome, item: f.task }),
      opened: `!!${seen(".tkd .tf-open")}`,
      act: async (a) => {
        await openBar(a, ".tkd");
        await a.until(`!!${seen(".tf-inline .tf-bar")}`, 10_000);
        await wait(500);
      },
    }),
    outcome: () => ({ ...HOME, name: "outcome", open: go(f.home, { kind: "outcome", id: f.outcome }), opened: `!!${seen(".s10e .omc")}` }),
    // The session's screenshots, from the thread's own preview of it; no live stream in that, which never stands still.
    screenshots: (frames = 24) => ({
      ...thread,
      name: "screenshots",
      act: async (a) => {
        await a.run(`__pill.sessions.fixture('ios', ${J({ thread: f.thread, frames, embed: false })}).then(() => true)`);
        await a.until(`!!${seen(".lsp .lsp-shots")}`, 10_000);
        await a.run(`(${seen(".lsp .lsp-shots")}.click(), true)`);
        await a.until(`document.querySelectorAll('.ssp-f').length > 8 && document.querySelector('.th > .ssp').getAnimations().every((x) => x.playState !== 'running')`, 10_000);
        await wait(700);
      },
      done: (a) => a.run(`(__pill.sessions.clear(), true)`),
    }),
    // A code block's Wrap, on or off, and its Copy: in a reply, and in a doc.
    code: (on) => ({
      ...HOME,
      name: `code-${on ? "wrapped" : "plain"}`,
      act: async (a) => {
        const t = await codeTalk(a);
        await openTalk(a, t);
        await wrap(a, BLOCK.code, on);
      },
      sight: BLOCK.code,
      done: (a) => wrap(a, BLOCK.code, false),
    }),
    shell: (on) => ({
      ...HOME,
      name: `shell-${on ? "wrapped" : "plain"}`,
      act: async (a) => {
        const t = await shellTalk(a);
        await openTalk(a, t);
        await wrap(a, BLOCK.shell, on);
      },
      sight: BLOCK.shell,
      done: (a) => wrap(a, BLOCK.shell, false),
    }),
    codeDoc: (on) => ({
      ...HOME,
      name: `doc-code-${on ? "wrapped" : "plain"}`,
      open: go(app.ids.project, { kind: "wiki", slug: CODE_DOC.slug }),
      opened: `document.querySelectorAll('.wk .wk-md [data-markdown=code-header] button.u-wrap').length > 1`,
      act: (a) => wrap(a, BLOCK.doc, on),
      sight: BLOCK.doc,
    }),
    // The composer: nothing typed, words typed, and the same beside a turn that runs.
    composer: (live, text) => ({
      ...HOME,
      name: `composer${live ? "-running" : ""}-${text ? "typed" : "empty"}`,
      act: async (a) => {
        const t = await (live ? liveTalk : codeTalk)(a);
        await openTalk(a, t);
        await a.until(`!!${seen(".comp .rte")} && !!${seen(live ? ".sendc .stp" : ".sendc .snd")}`, 20_000);
        await draft(a, text ? "Trust the edge alone" : "");
      },
      done: (a) => draft(a, ""),
    }),
    // Find inside a file of words, a diff (its lines in a shadow root), a Word document and a workbook, on its second match.
    inFile: (which) => ({
      ...HOME,
      name: `find-${{ notes: "file", diff: "diff", office: "office", sheet: "sheet" }[which]}`,
      open: go(f.project, { kind: "deliverable", id: app.files[which] }),
      opened: { notes: `/forecast/.test(${seen(SURFACE)}?.textContent ?? '')`, diff: `[...document.querySelectorAll(${J(`${SURFACE} *`)})].some((e) => /maghreb/.test(e.shadowRoot?.textContent ?? ''))`, office: `/travel line/.test(${seen(`${SURFACE} .dlv-office-doc`)}?.textContent ?? '')`, sheet: `!!${seen(`${SURFACE} .dlv-grid td`)}` }[which],
      act: async (a) => {
        const [field, count] = FILE_FIND[which] ?? FILE_FIND.surface;
        await wait(800);
        await fileFind(a, field, count, "levant");
        await fileStep(a, field);
      },
      // Its field as it is typed in.
      typed: (FILE_FIND[which] ?? FILE_FIND.surface)[0],
    }),
    enlarged: () => ({
      ...followups(app).screenshots(),
      name: "screenshot-enlarged",
      act: async (a) => {
        await followups(app).screenshots().act(a);
        await a.run(`(${seen(".ssp-acts > .btn")}.click(), true)`);
        await a.until(`!!document.querySelector('.th > .ssp-big')`, 5_000);
        await wait(500);
      },
    }),
  };
}
/** An accent chosen (or none), as its page chooses one. */
export async function accent(app, value) {
  await app.until(`typeof __pillAppearance !== 'undefined' && __pillAppearance.offered() === true`, 30_000);
  await app.run(`__pillAppearance.changeAppearance(${J({ accent: value })}).then(() => true)`);
  await app.until(`document.documentElement.hasAttribute('data-u-accent') === ${!!value}`, 10_000);
}

/** The app's own build beside an older one's stylesheets: one folder to serve, and which sheet stands for which. A run's is known by its name, whatever its place (`s21-contrast`, chunks.ts); for one the older build has not, an empty sheet. */
export function beside(older) {
  const dist = join(mkdtempSync(join(tmpdir(), "pill-hc-")), "dist");
  cpSync(resolve(dirname(fileURLToPath(import.meta.url)), "../dist"), dist, { recursive: true });
  const css = (d) => readdirSync(join(d, "assets")).filter((n) => n.endsWith(".css"));
  const stem = (n) => n.replace(/-[\w-]{8}\.css$/, "").replace(/^s\d\d-/, "");
  const [now, was] = [css(dist), css(older)];
  const swap = {};
  for (const n of now.filter((x) => !was.includes(x))) {
    const from = was.filter((x) => !now.includes(x) && stem(x) === stem(n));
    if (!was.some((x) => stem(x) === stem(n))) {
      swap[n] = `none-${n}`;
      writeFileSync(join(dist, "assets", swap[n]), "");
      continue;
    }
    if (from.length !== 1) throw new Error(`${n}: ${from.length} older sheets of its name`);
    cpSync(join(older, "assets", from[0]), join(dist, "assets", from[0]));
    swap[n] = from[0];
  }
  return { dist, swap };
}
/** The whole page painted again: on a swap of sheets Chrome may keep the old paint of a part whose `forced-color-adjust` changed (an author's bar), while its style says the new. Hidden and back before a frame is drawn, so the keyboard stays where it is. */
export const repaint = (app) => app.run(`(() => { const h = document.documentElement, was = h.style.visibility; h.style.visibility = 'hidden'; for (const e of document.querySelectorAll('*')) getComputedStyle(e).visibility; h.style.visibility = was; getComputedStyle(h).visibility; return true; })()`);
/**
 * The page drawn by the older sheets (`true`) or its own again. Both stand on the page side by side, one of the two in
 * force: a sheet taken away is put back by the loader of the next script that needs it (Vite's), and one that comes late
 * (chunks.ts) is held to the same. Throws unless every sheet that differs is as asked; answers how many do.
 *
 * `.pdfe-seg` stands `relative` under both. The older sheet has it `static`, and a swap that turned it in a strip that
 * scrolls would set off a fault of Chrome's no one using the app can (the page blank, or an arrow's edge smoothed another
 * way). It moves no box one can see: the older page's own picture is the same with it and without, but for how a few
 * edges and letters are smoothed on a finger's size (16 of 48 such pictures, 245 pixels in one at most, `#92759`). So what
 * these pairs say of High Contrast off is said of all the wave but that one rule.
 */
export async function dress(app, swap, old) {
  const n = await app.run(`(async () => {
    const swap = ${J(swap)}, name = (l) => l.href.split('/').pop(), links = () => [...document.querySelectorAll('link[rel=stylesheet]')];
    const pair = (l) => {
      if (l.hcOlder || !swap[name(l)]) return null;
      const was = l.hcOlder = l.cloneNode(); was.href = l.href.replace(name(l), swap[name(l)]); was.removeAttribute('integrity'); was.media = 'not all';
      return new Promise((ok, no) => { was.onload = ok; was.onerror = () => no(new Error(swap[name(l)])); l.after(was); });
    };
    const wear = () => { for (const l of links()) if (l.hcOlder) { l.media = globalThis.hcOld ? 'not all' : 'all'; l.hcOlder.media = globalThis.hcOld ? 'all' : 'not all'; } };
    globalThis.hcStill ??= document.head.appendChild(Object.assign(document.createElement('style'), { textContent: '.pdfe-seg{position:relative}' }));
    globalThis.hcOld = ${!!old};
    globalThis.hcSeen ??= new MutationObserver(() => { for (const l of links()) pair(l); wear(); });
    globalThis.hcSeen.observe(document.head, { childList: true });
    await Promise.all(links().map(pair));
    wear();
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    return links().filter((l) => l.hcOlder).length;
  })()`);
  await wait(500);
  const wrong = await app.run(`(() => { const swap = ${J(swap)}, now = Object.keys(swap), was = Object.values(swap); return [...document.styleSheets].filter((s) => s.href).map((s) => [s.href.split('/').pop(), s.media.mediaText !== 'not all']).filter(([n, on]) => (now.includes(n) && on === ${!!old}) || (was.includes(n) && on !== ${!!old})).map(([n]) => n); })()`);
  if (!n || wrong.length) throw new Error(`the ${old ? "older" : "newer"} sheets are not the ones in force: ${n} differ, wrong: ${J(wrong)}`);
  await repaint(app);
  return n;
}

/** How two pictures differ: how many pixels, by how many steps at most, and the first of them. */
const apart = (app, a, b) => app.run(`(async () => {
  const read = async (d) => { const img = await createImageBitmap(new Blob([Uint8Array.from(atob(d), (c) => c.charCodeAt(0))], { type: 'image/png' })), c = new OffscreenCanvas(img.width, img.height).getContext('2d'); c.drawImage(img, 0, 0); return c.getImageData(0, 0, img.width, img.height); };
  const [x, y] = await Promise.all([read(${J(a.toString("base64"))}), read(${J(b.toString("base64"))})]);
  if (x.width !== y.width || x.height !== y.height) return { pixels: Infinity, steps: 255, at: null };
  const out = { pixels: 0, steps: 0, at: null };
  for (let i = 0; i < x.data.length; i += 4) { const d = Math.max(...[0, 1, 2].map((k) => Math.abs(x.data[i + k] - y.data[i + k]))); if (d) { out.pixels++; out.steps = Math.max(out.steps, d); out.at ??= [(i / 4) % x.width, Math.floor(i / 4 / x.width)]; } }
  return out;
})()`);

async function main() {
  const out = resolve(process.argv[2] ?? "high-contrast-followup-shots");
  mkdirSync(out, { recursive: true });
  const { dist, swap } = process.argv[3] ? beside(resolve(process.argv[3])) : { dist: "", swap: null };
  if (swap) console.log(`older sheets: ${J(swap)}`);
  const failed = [];
  let taken = 0, same = 0, rounded = 0;
  await Promise.all(VIEWS.filter((v) => (process.env.VIEWS ?? v.view).split(",").includes(v.view)).map(async (v) => {
    const app = await openFollowup({ width: v.width, height: v.height, hover: !v.finger, dist });
    const phone = v.view === "phone";
    try {
      await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
      const mine = followups(app), older = { ...scenes(app.ids), ...places(app.ids) };
      const list = [mine.find(), mine.small(), mine.wiki(), mine.link(), mine.jump(), mine.outcome(), mine.task(), mine.taskFind(), mine.screenshots(), mine.enlarged(), mine.code(false), mine.code(true), mine.codeDoc(false), mine.codeDoc(true), mine.shell(false), mine.shell(true), mine.composer(false, false), mine.composer(false, true), mine.composer(true, false), mine.composer(true, true), mine.inFile("notes"), mine.inFile("diff"), mine.inFile("office"), ...["tabs", "access", "senders", "search", "role"].map((k) => older[k](phone, v.finger))].filter((scene) => new RegExp(process.env.SCENES ?? ".").test(scene.name));
      // The strip's rows on a desktop are as tall as what they say, with no forced colors too: the one change there.
      const meant = (scene) => !v.finger && /^screenshot/.test(scene.name);
      // What this wave changed in High Contrast; a mouse's Wrap and Copy at rest had no edge to lose.
      const changed = (scene) => meant(scene) || /^(?:task|code-wrapped|doc-code-wrapped|shell-wrapped|composer-.*|find-(?:link|file|diff|office))$/.test(scene.name) || (v.finger && /^(?:(?:doc-)?code|shell)-plain$/.test(scene.name));
      const png = async (scene, name) => {
        // Other sheets may set the words again: what the picture is of is looked for, not assumed.
        if (scene.sight) {
          const brought = await codeInSight(app, scene.sight);
          if (brought) console.log(`BROUGHT BACK ${name} (${brought})`);
          console.log(`AT ${name} ${J(await app.run(`(() => { const r = document.querySelector(${J(scene.sight)}).parentElement.getBoundingClientRect(); return [r.left, r.top, r.width, r.height].map(Math.round); })()`))}`);
        }
        // A running turn's mark goes round for ever: held at its start, so two pictures can be the same.
        await app.run(`(() => { for (const x of document.getAnimations()) if (x.effect?.getComputedTiming().iterations === Infinity) { x.pause(); x.currentTime = 0; } return new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))); })()`);
        return Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64");
      };
      for (const mode of MODES)
        for (const forced of [true, false])
          for (const scene of list) {
            const name = `${scene.name}-${v.view}-${forced ? "hc" : "normal"}-${mode === "ink" ? "dark" : "light"}`;
            try {
              await atScene(app, { ...v, mode, scheme: scene.scheme?.(mode), forced }, scene);
              await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: v.width - 2, y: v.height - 2 });
              // The Assistant's Pre-approve with the keyboard on it; nothing else has the focus.
              if (forced && phone && /^assistant/.test(scene.name)) await keyTo(app, ".asx .amh > .ib.apreb");
              else await app.run(`(document.activeElement?.blur(), true)`);
              if (forced && scene.typed) await app.run(`(${seen(scene.typed)}.focus({ preventScroll: true }), true)`);
              await wait(400);
              if (forced) {
                let before = null;
                // The older one first, so both are drawn afresh by sheets just put in.
                if (swap) {
                  await dress(app, swap, true);
                  before = await png(scene, name);
                  writeFileSync(join(out, `${name}-before.png`), before);
                  await dress(app, swap, false);
                }
                const after = await png(scene, name);
                writeFileSync(join(out, `${name}.png`), after);
                taken++;
                // What this wave changed looks changed: else the two are one build's.
                if (before?.equals(after) && changed(scene)) throw new Error("before and after are the same picture");
              } else if (swap) {
                // Six pairs at most: a clock or a working thread's mark may move between two pictures.
                let equal = false, tries = 0, by = null;
                for (; tries < (meant(scene) ? 1 : 6) && !equal; tries++) {
                  const now = await png(scene, name);
                  await dress(app, swap, true);
                  const was = await png(scene, name);
                  await dress(app, swap, false);
                  equal = now.equals(was);
                  // One pixel, one step off is the browser's own rounding: asked from the third pair on, before the clock moves again.
                  if (!equal && tries >= 2) equal = (by = await apart(app, now, was)).pixels === 1 && by.steps === 1;
                  // The last pair is the one the result speaks of.
                  writeFileSync(join(out, `${name}.png`), now);
                  writeFileSync(join(out, `${name}-was.png`), was);
                }
                if (meant(scene)) {
                  if (equal) throw new Error("the strip's rows look as they did");
                  console.log(`MEANT ${name}`);
                } else {
                  console.log(`${!equal ? "DIFFERS" : by ? "ROUNDED" : "same"} ${name} (pair ${tries})${by ? ` ${J(by)}` : ""}`);
                  if (equal) (same++, by && rounded++);
                  else failed.push(`${name}: not the same picture with no forced colors`);
                }
              }
            } catch (e) {
              failed.push(`${name}: ${String(e.message).slice(0, 400)}`);
            }
            if (scene.done) await scene.done(app).catch(() => {});
          }
    } finally {
      await app.close();
    }
    if (!swap) return;
    // What a stylesheet put back cannot show as it was: a strip scrolled as it opened, a shadow root's own styles. The older build itself.
    const was = await openFollowup({ width: v.width, height: v.height, hover: !v.finger, dist: resolve(process.argv[3]) });
    try {
      await was.send("Emulation.setFocusEmulationEnabled", { enabled: true });
      const mine = followups(was);
      for (const mode of MODES)
        for (const forced of [true, false])
          for (const scene of [mine.screenshots(), mine.enlarged(), ...(forced ? ["notes", "diff", "office"].map(mine.inFile) : [])].filter((scene) => new RegExp(process.env.SCENES ?? ".").test(scene.name))) {
            const name = `${scene.name}-${v.view}-${forced ? "hc" : "normal"}-${mode === "ink" ? "dark" : "light"}`;
            try {
              await atScene(was, { ...v, mode, forced }, scene);
              await was.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: v.width - 2, y: v.height - 2 });
              await was.run(`(document.activeElement?.blur(), true)`);
              if (forced && scene.typed) await was.run(`(${seen(scene.typed)}.focus({ preventScroll: true }), true)`);
              await wait(400);
              await was.shot(join(out, `${name}-before.png`));
            } catch (e) {
              failed.push(`${name}, as it was: ${String(e.message).slice(0, 400)}`);
            }
            if (scene.done) await scene.done(was).catch(() => {});
          }
    } finally {
      await was.close();
    }
  }));
  console.log(`high contrast follow-up shots: ${taken} in ${out}, ${same - rounded} normal ones the same byte for byte, ${rounded} but for one pixel by one step, ${failed.length} failed`);
  for (const m of failed) console.log(`FAIL ${m}`);
  writeFileSync(join(out, "result.json"), J({ taken, same, failed }));
  process.exit(failed.length ? 1 : 0);
}
if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) await main();
