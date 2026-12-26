// Asks v2, residual 5 of S5b Review 2: a part its asker rewrites while the member is on another ask (the part drawn
// nowhere) is marked all the same. Its row in Needs you loses its tick and says "Check your answer", so a pick, words
// or an upload made on the words before is never sent unseen; and an answer still goes with the revision read before
// (`expect_rev`), so the hub refuses one made before the member looked. Looked at, the row ticks again and the answer
// is taken. A pick on a choice at 1440, 834 and 390 (the phone's own Inbox), in Dark and Light, layout-lint's floors
// held on the row; then, at 1440, a file whose upload was still going when the rewrite landed.
// A private value read on the ask's own screen and rewritten while drawn nowhere (Step 4, P1-1): opened again, the
// part says it changed before the first Save; a Save without dismissing is refused once, with the revision read before,
// and the next is taken. At 1440 a part rewritten while it is read in full says so there (P2-1). The tablet and
// the phone are driven with a finger (coarse pointer). `PILL_SHOTS`: a folder for the UI gate's pictures (WebP), one
// per cell for the row, the private part and (1440) the ask read in full.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { PHONE_MAX, openApp } from "./browser.mjs";
import { bareControls } from "./controls.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SHOTS = process.env.PILL_SHOTS || "";
const FINGER = [
  { name: "hover", value: "none" },
  { name: "pointer", value: "coarse" },
  { name: "any-hover", value: "none" },
  { name: "any-pointer", value: "coarse" },
];
const REWRITTEN = "This part was just rewritten. Check it, then answer again.";
const HUB = resolve(here, "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args, thread) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    throw new Error(`${name} refused: ${String(e.stdout ?? "").slice(0, 800)} ${String(e.stderr ?? "").slice(0, 400)}`);
  }
};
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? out?.result?.output?.ask?.id ?? out?.output?.ask?.id ?? null;
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const askRow = (hub, id) => rows(hub, "ask").find((a) => a.id === id);
const partOf = (hub, ask, pid) => askRow(hub, ask)?.parts?.find((p) => p.id === pid);
const waitFor = async (what, get, ms = 15_000) => {
  const end = Date.now() + ms;
  for (;;) {
    const v = get();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out: ${what}`);
    await sleep(150);
  }
};

/** Waits until a press on `key` would count: the page's own press guard (`focusQueue.ts`), on the page's clock. */
const settled = (app, key) => app.until(`__pillFocus.pressCounts(${J(key)}, performance.now())`, 10_000);

/** Records every command the page sends; holds the uploads (`__hold()`, `__go()`) and counts those that landed. */
const spy = `(() => { const p = __pill.the(); if (p.__uspy) return true; p.__uspy = true; window.__sent = []; window.__gate = null; window.__landed = 0;
  const o = p.send.bind(p);
  p.send = (n, a, x) => {
    window.__sent.push([n, JSON.parse(JSON.stringify(a ?? {}))]);
    const r = o(n, a, x);
    if (n !== 'attachment.upload') return r;
    const done = (v) => { window.__landed++; return v; };
    if (window.__gate) { const g = window.__gate; return { ...r, answer: g.then(() => r.answer).then(done) }; }
    return { ...r, answer: r.answer.then(done) };
  };
  window.__hold = () => { let go; window.__gate = new Promise((r) => (go = r)); window.__go = () => { window.__gate = null; go(); }; return true; };
  return true; })()`;
const answers = `window.__sent.filter(([n]) => n === 'ask.answer' || n === 'ask.answer_many')`;

/**
 * The window as it is drawn, `el` brought to the middle first, as WebP about 1200, 834 or 585 pixels wide (desktop,
 * tablet, phone): small enough to carry out of a sandbox in a job's output. Nothing when `PILL_SHOTS` is not set.
 */
async function shot(app, width, mode, what, el) {
  if (!SHOTS) return;
  mkdirSync(SHOTS, { recursive: true });
  const cell = width > 1000 ? "desktop" : width > PHONE_MAX ? "tablet" : "phone";
  const target = cell === "desktop" ? 1200 : cell === "tablet" ? 834 : 585;
  const r = await app.run(`(async () => { const e = ${el}; e?.scrollIntoView({ block: 'center' }); await new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok))); return { x: scrollX, y: scrollY, width: innerWidth, height: innerHeight, scale: ${target} / (innerWidth * devicePixelRatio) }; })()`);
  const { data } = await app.send("Page.captureScreenshot", { format: "webp", quality: 62, clip: r, captureBeyondViewport: false });
  writeFileSync(join(SHOTS, `${cell}-${mode === "ink" ? "dark" : "light"}-${what}.webp`), Buffer.from(data, "base64"));
}

const view = (id) => `document.querySelector(${J(`.main.akv[data-ask="${id}"]`)})`;
// The desktop's and the tablet's rows (`.akrl`), and the phone's own Inbox (`.mbi-l`, MobileInbox.tsx).
const li = (id) => `document.querySelector(${J(`.main :is(.akrl, .mbi-l) > li[data-ask-id="${id}"]`)})`;
/** The row says why it has no tick (`.akr-no` on the desktop and the tablet, `.mbi-why` on the phone). */
const rowSays = (id, words) => `(${li(id)}?.querySelector('.akr-no, .mbi-why')?.textContent ?? '').trim() === ${J(words)}`;
const card = (title) => `[...document.querySelectorAll('article.ask')].find((a) => a.querySelector('h3 span')?.textContent === ${J(title)})`;
const openGroups = `(() => { for (const b of document.querySelectorAll('.main .gp h2 .fw[aria-expanded=false]')) b.click(); for (const b of document.querySelectorAll('.main .gp .sa')) b.click(); return true; })()`;
const part = (id, pid) => `${view(id)}.querySelector(${J(`[data-part="${pid}"]`)})`;
const pickIn = (id, pid, label) => `(() => { const o = [...(${part(id, pid)}?.querySelectorAll('.aop-o') ?? [])].find((o) => o.textContent.includes(${J(label)})); if (!o) return false; o.querySelector('input').click(); return true; })()`;
const made = (list) => `(() => { const d = new DataTransfer(); for (const [name, type, text] of ${J(list)}) d.items.add(new File([text], name, { type })); return d; })()`;
const pickFiles = (scope, list) => `(() => { const i = ${scope}.querySelector('.akfu input[type=file]'); const d = ${made(list)}; i.files = d.files; i.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`;
const chips = (scope) => `[...${scope}.querySelectorAll('.akfu-f[data-state="done"] .akfu-nm')].map((n) => n.textContent)`;
/** The part's revision as this page's copy has it. */
const copyRev = (ask, pid) => `Number((__pill.the().row('ask', ${J(ask)})?.parts ?? []).find((p) => p.id === ${J(pid)})?.updated_rev ?? 0)`;

/** layout-lint's own checks (spacing, overflow, inner scrollers, status dots, orange, contrast, phone targets). */
function lintChecks() {
  const src = readFileSync(join(here, "layout-lint.mjs"), "utf8");
  const body = (start, end = "})()`;") => {
    const i = src.indexOf(start);
    assert.ok(i >= 0, `layout-lint.mjs has ${start}`);
    const from = i + start.length;
    const to = src.indexOf(end, from);
    return src.slice(from, to + end.length - 2);
  };
  const audit = new Function(`return \`${body("const AUDIT_EXPR = `")}\`;`)();
  const floors = new Function("phone", `return \`${body("const FLOORS_EXPR = (phone) => `")}\`;`);
  return { audit, floors };
}

/** A project of its own with a thread that asks: what the list holds is only what the test raised. */
function seed(hub, tag) {
  const project = madeId(cmd(hub, "project.create", { name: `Rewrites ${tag}` }));
  assert.ok(project, "the project");
  const thread = madeId(cmd(hub, "thread.create", { project, title: `Book the offsite ${tag}` }));
  assert.ok(thread, "the thread");
  const raise = (args) => {
    const out = cmd(hub, "ask.raise", args, thread);
    const id = madeId(out) ?? rows(hub, "ask").find((a) => a.title === args.title)?.id;
    assert.ok(id, J(out).slice(0, 400));
    return id;
  };
  const venue = raise({
    title: `Pick the venue ${tag}`,
    context: "The offsite is in two weeks and the venue must be booked by Friday.",
    parts: [{ id: "c", kind: "choice", question: "Where do we hold it?", recommended: "hall", options: [{ id: "hall", label: "The hall", consequence: "Indoors." }, { id: "barn", label: "The barn", consequence: "Out of town." }] }],
  });
  const seat = raise({ title: `Send the seating plan ${tag}`, context: "The venue wants the seating plan before it sets the tables.", parts: [{ id: "f", kind: "file", question: "Upload the seating plan", accept: [".pdf"] }] });
  const keyName = `venue-key-${tag.replace(/\W+/g, "-")}`;
  const keyPart = (what) => ({ id: "s", kind: "secret", name: keyName, what, service: "Venue" });
  const key = raise({ title: `Add the venue's booking key ${tag}`, context: "The venue's booking site needs a key to hold the date.", parts: [keyPart("A key for the venue's booking site")] });
  const readTitle = `Choose the catering ${tag}`;
  const readPart = (question) => ({ id: "c", kind: "choice", question, recommended: "local", options: [{ id: "local", label: "Local kitchen", consequence: "Cheaper, smaller menu." }, { id: "chain", label: "Catering chain", consequence: "Pricier, any diet." }] });
  const read = raise({ title: readTitle, context: "The caterer needs a yes by Thursday.", blocks: [{ kind: "quote", text: "The local kitchen fed the last offsite well.", author: "Sam" }], parts: [readPart("Who caters it?")] });
  const other = raise({ title: `Publish the agenda ${tag}`, context: "The agenda was reviewed by the team and is ready to go out.", parts: [{ kind: "approve", action: "Publish the agenda", does: "Shares it with the team.", where: "The team wiki", undo: "Unpublish it." }] });
  return { project, thread, venue, seat, other, key, keyName, keyPart, read, readTitle, readPart };
}

async function walk(app, width, mode, tag, both) {
  const s = seed(app.hub, tag);
  const list = async (id) => {
    await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "needs" } })`);
    await app.until(`${openGroups} && !!${li(id)}`, 20_000);
  };
  const open = async (id) => {
    await list(id);
    await app.run(`${li(id)}.querySelector('.ar').click()`);
    await app.until(`!!${view(id)}?.querySelector('.akq')`, 15_000);
  };
  // The ask's own Back (a phone's), else the sidebar's one Back beside which it draws none (#38479).
  const back = async (id) => {
    await app.run(`(${view(id)}.querySelector('.akv-bk, .akv-x') ?? document.querySelector('.app.r27 > .sh > .sh-back')).click()`);
    await app.until(`!!${li(id)} && !${view(id)}`, 10_000);
  };
  /**
   * On another ask: the rewritten ask is drawn nowhere, neither its card nor its row. Come to from
   * another screen, so a wide window shows it alone, not beside the Inbox's list (`shell/inboxSplit.ts`).
   */
  const away = async () => {
    await app.run(`__pill.go({ project: null, screen: { kind: "usage" } })`);
    await app.until(`!document.querySelector('.main.akn, .main.akv')`, 15_000);
    await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "needs", ask: ${J(s.other)} } })`);
    await app.until(`!!${view(s.other)}?.querySelector('.akq')`, 15_000);
    assert.equal(await app.run(`!${li(s.venue)} && !${li(s.seat)} && !${li(s.key)} && !${view(s.venue)} && !${view(s.seat)} && !${view(s.key)}`), true, "drawn nowhere");
  };
  const rowOf = (id) =>
    app.run(`(() => { const l = ${li(id)}; if (!l) return null; return { says: l.querySelector(':is(.akr-a1 .rt, .akr-ch-w)')?.textContent ?? null, why: (l.querySelector('.akr-no, .mbi-why')?.textContent ?? '').trim() || null, tick: !!l.querySelector(':scope > .apr, .mbi-tick') }; })()`);
  const tickRow = async (id) => {
    await settled(app, `row:${id}`);
    await app.run(`${li(id)}.querySelector(':scope > .apr, .mbi-tick').click()`);
  };

  await list(s.venue);
  await app.run(spy);

  step(`${tag}: a pick on the ask, then Back: the row ticks it`);
  await open(s.venue);
  await app.until(pickIn(s.venue, "c", "The barn"));
  await back(s.venue);
  await app.until(`${li(s.venue)}.classList.contains('tk')`, 10_000);
  if (width > 600) assert.deepEqual(await rowOf(s.venue), { says: "The barn", why: null, tick: true });
  const readAt = Number(partOf(app.hub, s.venue, "c")?.updated_rev ?? 0);

  step(`${tag}: rewritten while the member is on another ask: the row comes back with no tick, and says so`);
  await away();
  const rewrote = cmd(app.hub, "ask.update", { ask: s.venue, reason: "The barn has no heating in winter.", replace_parts: [{ id: "c", kind: "choice", question: "Where do we hold it, now it is winter?", recommended: "hall", options: [{ id: "hall", label: "The hall", consequence: "Indoors, heated." }, { id: "barn", label: "The barn", consequence: "Out of town, cold." }] }] }, s.thread);
  assert.ok(rewrote.ok !== false, J(rewrote).slice(0, 400));
  await app.until(`${copyRev(s.venue, "c")} > ${readAt}`, 15_000);
  await list(s.venue);
  await app.until(`!${li(s.venue)}.classList.contains('tk') && ${rowSays(s.venue, "Check your answer")}`, 10_000);
  const gone = await rowOf(s.venue);
  assert.deepEqual([gone.why, gone.tick], ["Check your answer", false], `no tick on a pick made before the rewrite: ${J(gone)}`);
  assert.deepEqual(await app.run(answers), [], "nothing sent");
  assert.ok(!partOf(app.hub, s.venue, "c")?.answer, "nothing taken");
  // The words sit where the answer would, as every other reason a row has no tick: layout-lint's floors held.
  const lint = lintChecks();
  const issues = [...(await app.run(lint.audit)), ...(await app.run(lint.floors(width <= 600))).issues];
  assert.deepEqual(issues.filter((x) => /akr-no|akr-an|mbi-why|mbi-3/.test(J(x))), [], `${tag}: layout-lint on the row`);
  const wide = await app.run(`document.scrollingElement.scrollWidth - window.innerWidth`);
  assert.ok(wide <= 1, `${tag}: the page runs ${wide}px past the screen`);
  await shot(app, width, mode, "row-check-your-answer", li(s.venue));

  step(`${tag}: opened, the part says it changed; looked at, the row ticks again and the answer is taken as it reads now`);
  await app.run(`${li(s.venue)}.querySelector('.ar').click()`);
  await app.until(`!!${part(s.venue, "c")}?.querySelector('.apchg')`, 15_000);
  await app.run(`${part(s.venue, "c")}.querySelector('.apchg .ib').click()`);
  await app.until(`!${part(s.venue, "c")}.querySelector('.apchg')`);
  await back(s.venue);
  await app.until(`${li(s.venue)}.classList.contains('tk')`, 10_000);
  await tickRow(s.venue);
  const taken = await waitFor("the venue answered", () => partOf(app.hub, s.venue, "c")?.answer);
  assert.deepEqual(taken.value, { kind: "chosen", options: ["barn"] });
  const sent = (await app.run(answers)).flatMap(([n, a]) => (n === "ask.answer_many" ? a.answers : [a])).find((a) => a.part === "c");
  assert.ok(Number(sent?.expect_rev) > readAt, `sent with the revision looked at: ${J(sent)}`);

  await secretWalk(app, s, width, mode, tag, away);
  if (width > 1000) await readingWalk(app, s, width, mode, tag);

  if (!both) return;
  await app.run(`window.__sent.length = 0`);

  step(`${tag}: a file going up when the member steps away; rewritten, then landed while drawn nowhere`);
  await open(s.seat);
  const readSeat = Number(partOf(app.hub, s.seat, "f")?.updated_rev ?? 0);
  await app.run(`__hold()`);
  await app.run(pickFiles(part(s.seat, "f"), [["seating.pdf", "application/pdf", "%PDF seating"]]));
  await app.until(`!!${part(s.seat, "f")}.querySelector('.akfu-f[data-state="up"]')`, 10_000);
  await away();
  const rewroteSeat = cmd(app.hub, "ask.update", { ask: s.seat, reason: "The venue wants a photo of the plan now.", replace_parts: [{ id: "f", kind: "file", question: "Upload a photo of the seating plan", accept: ["image/*", ".pdf"] }] }, s.thread);
  assert.ok(rewroteSeat.ok !== false, J(rewroteSeat).slice(0, 400));
  await app.until(`${copyRev(s.seat, "f")} > ${readSeat}`, 15_000);
  await app.run(`__go()`);
  await app.until(`window.__landed > 0`, 15_000);

  step(`${tag}: the row has no tick for the upload made on the words before, and says so`);
  await list(s.seat);
  await app.until(rowSays(s.seat, "Check your answer"), 10_000);
  const seatRow = await rowOf(s.seat);
  assert.deepEqual([seatRow.why, seatRow.tick], ["Check your answer", false], `never "Your upload" ticked unseen: ${J(seatRow)}`);
  assert.deepEqual(await app.run(answers), [], "nothing sent");

  step(`${tag}: opened, the file is kept and the change said; Send before looking is refused, then taken`);
  await app.run(`${li(s.seat)}.querySelector('.ar').click()`);
  await app.until(`!!${part(s.seat, "f")}?.querySelector('.apchg') && ${chips(part(s.seat, "f"))}.join() === 'seating.pdf'`, 15_000);
  await settled(app, `ask:${s.seat}`);
  await app.run(`${view(s.seat)}.querySelector('.akb .btn.pri').click()`);
  await app.until(`(${view(s.seat)}?.textContent ?? '').includes('This part was just rewritten. Check it, then answer again.')`, 15_000);
  const first = (await app.run(answers))[0]?.[1];
  assert.equal(first?.expect_rev, readSeat, `sent with the revision read before the rewrite: ${J(first)}`);
  assert.ok(!partOf(app.hub, s.seat, "f")?.answer, "nothing taken on a part not looked at");
  await settled(app, `ask:${s.seat}`);
  await app.run(`${view(s.seat)}.querySelector('.akb .btn.pri').click()`);
  const seat = await waitFor("the seating plan answered", () => partOf(app.hub, s.seat, "f")?.answer);
  assert.equal(seat.value.stored?.[0]?.name, "seating.pdf");
  assert.deepEqual(await app.run(bareControls), [], "a bare control");
}

/**
 * A private value read on the ask's own screen, rewritten while the member is on another ask: opened again by its
 * address (no row drawn first), the part says it changed before any press; Save without dismissing is refused once,
 * with the revision read before, and the refusal is the look, so the next Save is taken.
 */
async function secretWalk(app, s, width, mode, tag, away) {
  const at = part(s.key, "s");
  const field = `${view(s.key)}?.querySelector('.um-secret-in')`;
  const save = `${view(s.key)}.querySelector('.um-secret-bar .u-btn.pri').click()`;
  const mine = async () => (await app.run(answers)).filter(([, a]) => a.ask === s.key || (a.answers ?? []).some((x) => x.ask === s.key));
  const openKey = async () => {
    await app.run(`location.hash = ${J(`#/p/${s.project}/needs/${s.key}`)}`);
    await app.until(`!!${field}`, 20_000);
  };

  step(`${tag}: a private value read on its own screen, then rewritten while drawn nowhere`);
  await openKey();
  const readKey = Number(partOf(app.hub, s.key, "s")?.updated_rev ?? 0);
  await away();
  const rewrote = cmd(app.hub, "ask.update", { ask: s.key, reason: "The venue moved to a new booking site.", replace_parts: [s.keyPart("A key for the venue's new booking site")] }, s.thread);
  assert.ok(rewrote.ok !== false, J(rewrote).slice(0, 400));
  await app.until(`${copyRev(s.key, "s")} > ${readKey}`, 15_000);

  step(`${tag}: opened again, the part says it changed before any Save`);
  await openKey();
  await app.until(`!!${at}?.querySelector('.apchg')`, 15_000);
  assert.deepEqual(await mine(), [], "nothing sent");
  await shot(app, width, mode, "askview-secret-rewritten", at);

  step(`${tag}: Save without dismissing is refused once, with the revision read before; the next Save is taken`);
  const VALUE = ["venue", "key", "not", "real", String(width), mode].join("_");
  await app.run(`${field}.focus(); true`);
  await app.send("Input.insertText", { text: VALUE });
  await settled(app, `ask:${s.key}`);
  await app.run(save);
  await app.until(`(${view(s.key)}?.textContent ?? '').includes(${J(REWRITTEN)})`, 15_000);
  const first = await mine();
  assert.equal(first.length, 1, `one Save sent: ${J(first)}`);
  assert.equal(first[0][1].expect_rev, readKey, `sent with the revision read before the rewrite: ${J(first[0][1])}`);
  assert.ok(!partOf(app.hub, s.key, "s")?.answer, "nothing taken on a part not looked at");
  // The refusal is the look: the change said settles, the value stays in the field for the next Save.
  await app.until(`!${at}.querySelector('.apchg')`, 10_000);
  assert.equal(await app.run(`${field}.value`), VALUE, "the value is kept for the next Save");
  await settled(app, `ask:${s.key}`);
  await app.run(save);
  const kept = await waitFor("the key kept", () => partOf(app.hub, s.key, "s")?.answer);
  assert.equal(kept.value.kept, s.keyName);
  const both = await mine();
  assert.equal(both.length, 2, `refused at most once: ${both.length} sent`);
  assert.ok(Number(both[1][1].expect_rev) > readKey, `the second Save goes with the revision drawn now: ${J(both[1][1])}`);
  assert.doesNotMatch(J(rows(app.hub, "ask").find((a) => a.id === s.key)), new RegExp(VALUE), "the record holds the name alone");
}

/** Read in full from its card, its part rewritten by the asker as it is read: nothing moves, and the ask says so. */
async function readingWalk(app, s, width, mode, tag) {
  step(`${tag}: read in full, the part rewritten as it is read: the ask says so, and Show changes marks nothing unseen`);
  await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "thread", id: ${J(s.thread)} } })`);
  await app.until(`(() => { const c = ${card(s.readTitle)}; if (c) c.scrollIntoView({ block: 'center' }); return !!c?.querySelector('.rbk-sum'); })()`, 20_000);
  await app.run(`${card(s.readTitle)}.querySelector('.rbk-sum').click()`);
  const pane = view(s.read);
  await app.until(`!!${pane}?.querySelector('.aop-o')`, 20_000);
  const readAt = Number(partOf(app.hub, s.read, "c")?.updated_rev ?? 0);
  assert.equal(await app.run(`!!${pane}.querySelector('.akv-up, .apchg')`), false, "nothing said before the rewrite");
  const NEW = "Who caters it, with two vegan guests?";
  const rewrote = cmd(app.hub, "ask.update", { ask: s.read, reason: "Two guests are vegan.", replace_parts: [s.readPart(NEW)] }, s.thread);
  assert.ok(rewrote.ok !== false, J(rewrote).slice(0, 400));
  await app.until(`${copyRev(s.read, "c")} > ${readAt}`, 15_000);
  await app.until(`!!${pane}?.querySelector('.akv-up')`, 15_000);
  assert.equal(await app.run(`${pane}.textContent.includes(${J(NEW)})`), false, "nothing moves until it is looked at");
  await shot(app, width, mode, "reading-rewritten", `${pane}.querySelector('.akv-up')`);
  await app.run(`${pane}.querySelector('.akv-up button').click()`);
  await app.until(`!${pane}.querySelector('.akv-up') && ${pane}.textContent.includes(${J(NEW)})`, 10_000);
}

for (const [width, height] of [
  [1440, 900],
  [834, 1194],
  [390, 844],
]) {
  for (const mode of ["ink", "paper"]) {
    const both = width === 1440 && mode === "ink";
    test(`a part rewritten while drawn nowhere at ${width}, ${mode}: ${both ? "a pick and an upload lose" : "a pick loses"} the row's tick, and nothing goes unseen`, async (t) => {
      const app = await openApp({ width, height, signal: t.signal });
      await app.listen();
      try {
        // The tablet and the phone with a finger: a coarse pointer that does not hover.
        if (width <= 1000) {
          await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
          await app.send("Emulation.setEmulatedMedia", { features: FINGER });
        }
        if (mode === "paper") {
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
          await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === 'paper' && !!document.querySelector('.col, .main')`, 30_000);
        }
        await walk(app, width, mode, `${width} ${mode}`, both);
      } finally {
        await app.close();
      }
    });
  }
}
