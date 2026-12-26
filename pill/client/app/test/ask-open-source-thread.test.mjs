// Every ask opens where it was raised: the line under its title names its thread (the name opens it) and the task it is
// about (the title opens it on its outcome), and Open thread, beside Copy ID, goes to that thread. On the card in Needs
// you, on the reading page (a pane at 1440, a sheet at 390, closed on the way) and in Quick view. A project's thread
// opens in its project, a Home thread at Home. Inside its own thread the card never offers the thread again; an ask no
// thread raised offers none. Nothing runs past the screen.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { load } from "./ts.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const J = JSON.stringify;
const must = (hub, name, args) => {
  let out;
  try {
    out = JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    throw new Error(`${name} refused: ${`${e.stdout ?? ""}${e.stderr ?? ""}`.slice(0, 800)}`);
  }
  assert.ok(out.ok !== false, `${name}: ${J(out).slice(0, 600)}`);
  return out;
};
const step = (what) => console.log(`step: ${what}`);
const SHOTS = process.env.PILL_SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });

test("where an ask comes from, as pure functions", async () => {
  const L = await load("asks/lead");
  step("the source thread: the thread's own project once read, else the ask's");
  assert.deepEqual(L.sourceThread({ thread: "thr_a", project: "prj_a" }, { id: "thr_a", project: "prj_b" }), { id: "thr_a", project: "prj_b" });
  assert.deepEqual(L.sourceThread({ thread: "thr_a", project: "prj_a" }, { id: "thr_a", project: null }), { id: "thr_a", project: null }, "a Home thread opens at Home");
  assert.deepEqual(L.sourceThread({ thread: "thr_a", project: "prj_a" }, { id: "thr_a" }), { id: "thr_a", project: null }, "a read thread with no project is Home's");
  assert.deepEqual(L.sourceThread({ thread: "thr_a", project: "prj_a" }, undefined), { id: "thr_a", project: "prj_a" }, "before the thread is read, the ask's");
  assert.deepEqual(L.sourceThread({ thread: "thr_a", project: "prj_a" }, null), { id: "thr_a", project: "prj_a" });
  assert.deepEqual(L.sourceThread({ thread: "thr_a" }, undefined), { id: "thr_a", project: null });
  assert.deepEqual(L.sourceThread({ thread: " thr_a ", project: "" }, undefined), { id: "thr_a", project: null });
  assert.equal(L.sourceThread({ item: "itm_a", project: "prj_a" }, undefined), null, "no thread raised it: nothing to open");
  assert.equal(L.sourceThread({ thread: "" }, { project: "prj_a" }), null);
  assert.equal(L.sourceThread(null, null), null);
  assert.equal(L.sourceThread(undefined), null);

  step("the linked task: on its outcome, in the item's project, else the ask's");
  assert.deepEqual(L.linkedTask({ item: "itm_a", project: "prj_a" }, { id: "itm_a", outcome: "out_a", project: "prj_b" }), { project: "prj_b", screen: { kind: "outcome", id: "out_a", item: "itm_a" } });
  assert.deepEqual(L.linkedTask({ item: "itm_a", project: "prj_a" }, { id: "itm_a", outcome: "out_a" }), { project: "prj_a", screen: { kind: "outcome", id: "out_a", item: "itm_a" } });
  assert.deepEqual(L.linkedTask({ item: "itm_a" }, { id: "itm_a", outcome: "out_a" }), { project: null, screen: { kind: "outcome", id: "out_a", item: "itm_a" } });
  assert.deepEqual(L.linkedTask({ item: "itm_a", project: "prj_a" }, { id: "itm_a", project: "prj_a" }), { project: "prj_a", screen: { kind: "outcome", id: "other", item: "itm_a" } }, "an item in no outcome opens on its project's Other");
  assert.deepEqual(L.linkedTask({ item: "itm_a", project: "prj_a" }, { id: "itm_a", project: "prj_b" }), { project: "prj_b", screen: { kind: "outcome", id: "other", item: "itm_a" } }, "the item's own project's Other");
  assert.deepEqual(L.linkedTask({ item: "itm_a", project: "prj_a" }, { id: "itm_a", outcome: "" }), { project: "prj_a", screen: { kind: "outcome", id: "other", item: "itm_a" } }, "the ask's project when the item names none");
  assert.equal(L.linkedTask({ item: "itm_a" }, { id: "itm_a" }), null, "in no outcome and no project: nowhere to open it");
  assert.equal(L.linkedTask({ item: "itm_a" }, undefined), null, "before the item is read");
  assert.equal(L.linkedTask({ thread: "thr_a" }, { outcome: "out_a" }), null, "no item: no task");
  assert.equal(L.linkedTask(null, null), null);

  step("what the line says");
  assert.deepEqual(L.originOf({ who: "Workhorse", thread: "thr_a", item: "Book the venue" }), { who: "Workhorse", thread: true, item: "Book the venue", shown: true });
  assert.deepEqual(L.originOf({ who: "Workhorse", thread: "thr_a", item: "Book the venue", inThread: true }), { who: "Workhorse", thread: false, item: "Book the venue", shown: true }, "inside its thread, the thread is not offered");
  assert.deepEqual(L.originOf({ thread: "thr_a", inThread: true }), { who: "", thread: false, item: "", shown: false }, "nothing left to say");
  assert.deepEqual(L.originOf({ thread: "thr_a" }), { who: "", thread: true, item: "", shown: true }, "a thread with no role still opens");
  assert.deepEqual(L.originOf({ item: " Book the venue " }), { who: "", thread: false, item: "Book the venue", shown: true });
  assert.deepEqual(L.originOf({ who: " ", thread: null, item: "" }), { who: "", thread: false, item: "", shown: false });
  assert.deepEqual(L.originOf({}), { who: "", thread: false, item: "", shown: false });

  step("where Open thread goes on a card");
  assert.equal(L.trailAt({ open: true, lastOpen: true, source: true }), "row", "ending the last open part's answers");
  assert.equal(L.trailAt({ open: true, lastOpen: false, source: true }), "line", "open, nothing to answer yet: a line of its own");
  assert.equal(L.trailAt({ open: false, lastOpen: false, source: true }), "line", "answered or withdrawn: Open thread on the line");
  assert.equal(L.trailAt({ open: false, lastOpen: true, source: true }), "line", "not open: never in a row no one answers");
  assert.equal(L.trailAt({ open: false, lastOpen: false, source: false }), null, "nothing offered: no line");
  assert.equal(L.trailAt({ open: true, lastOpen: true, source: false }), null);

  step("the one-line provenance stays as it was");
  assert.equal(L.provenance({ role: "Workhorse", thread: "Launch plan", item: "Book the venue" }), "Workhorse in Launch plan, about Book the venue");
});

/** An ask by its title: on its own screen (Asks v2, slice 4, Focus: Needs you opens it in the column), or a card. */
const card = (title, scope = "document") => `[...${scope}.querySelectorAll('.main.akv, article.ask')].find((a) => (a.matches('.main.akv') ? a.querySelector('h1')?.textContent.trim() : a.querySelector('h3 span')?.textContent) === ${J(title)})`;
const openAll = `(async () => {
  for (let i = 0; i < 4; i++) {
    for (const b of document.querySelectorAll('.main .gp h2 .fw[aria-expanded=false]')) b.click();
    await new Promise((r) => setTimeout(r, 60));
    for (const b of document.querySelectorAll('.main .gp .sa')) b.click();
    await new Promise((r) => setTimeout(r, 60));
  }
  return true;
})()`;
/** The line under the title as drawn: its words, and the words of what in it opens. */
const origin = (scope) => `(() => { const p = ${scope}?.querySelector('.ask-from'); const q = p?.cloneNode(true); q?.querySelectorAll('.akp').forEach((e) => e.remove()); return p ? { text: q.textContent.replace(/\\s+/g, ' ').trim(), links: [...p.querySelectorAll('a[href]')].map((b) => b.textContent.trim()), hrefs: [...p.querySelectorAll('a[href]')].map((b) => b.getAttribute('href')) } : null; })()`;
const noOverflow = `(() => { const d = document.documentElement; return d.scrollWidth <= innerWidth + 1; })()`;
/** Every element of `scope` that runs past its sides. */
const past = (scope) => `(() => { const c = ${scope}; const r = c.getBoundingClientRect(); return [...c.querySelectorAll('*')].filter((e) => { if (e.matches('.akv-t:not([data-whole]) *') && getComputedStyle(e.closest('.akv-t')).overflowX === 'hidden') return false; const b = e.getBoundingClientRect(); return b.width && (b.right > r.right + 0.5 || b.left < r.left - 0.5); }).map((e) => e.tagName + '.' + e.className); })()`;

/** Needs you at Home (every project's asks), with the row of `title` opened: the ask fills the column. */
async function openCard(app, title) {
  await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
  await app.until(`!!document.querySelector('.main .gp')`, 20_000);
  await app.until(`(async () => { await ${openAll}; return [...document.querySelectorAll('.main .ar')].some((r) => r.querySelector('.l1 .pal-t')?.textContent === ${J(title)}); })()`, 20_000);
  await app.run(`[...document.querySelectorAll('.main .ar')].find((r) => r.querySelector('.l1 .pal-t')?.textContent === ${J(title)}).click()`);
  await app.until(`!!${card(title)}`, 15_000);
  await app.run(`${card(title)}.scrollIntoView({ block: 'center' })`);
}

for (const [width, height] of [
  [1440, 900],
  [390, 844],
]) {
  test(`at ${width}: every ask opens the thread it was raised in, and the task it is about`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    try {
      const tag = `(${width})`;
      const project = app.world.projects[0];
      const home = rows(app.hub, "thread").find((t) => t.title === "Weekend plans" && !t.project)?.id;
      assert.ok(home, "the Weekend plans thread, at Home");
      const threadTitle = `Harbour launch ${tag}`;
      must(app.hub, "thread.create", { project, title: threadTitle, harness: "claude-code" });
      const thread = rows(app.hub, "thread").find((t) => t.project === project && t.title === threadTitle)?.id;
      assert.ok(thread, "a discussion of the project");
      const outcome = rows(app.hub, "outcome").find((o) => o.project === project && !o.parent);
      assert.ok(outcome, "an outcome of the project");
      const itemTitle = `Book the harbour venue ${tag}`;
      const item = must(app.hub, "item.file", { project, outcome: outcome.id, title: itemTitle, closes_on: { kind: "manual" } }).result.output.item;
      assert.ok(item, "a task under the outcome");

      const context = "The venue holds the date until Friday; approving books it and sends the deposit, declining frees the date.";
      const raise = (title, args) => {
        must(app.hub, "ask.raise", { title, context, ...args });
        const a = rows(app.hub, "ask").find((x) => x.title === title);
        assert.ok(a, `${title} raised`);
        assert.ok(!a.for_hive && !a.held && !a.on_channel, `${title} is the member's: ${J(a).slice(0, 300)}`);
        return a.id;
      };
      const approve = (action) => [{ kind: "approve", action, does: "Books it.", where: "The harbour", undo: "Cancel by Friday." }];
      const T = {
        project: `Approve the venue deposit ${tag}`,
        home: `Is Sunday brunch still on ${tag}`,
        lone: `The venue task ran past its limit ${tag}`,
        big: `Ship the harbour release ${tag}`,
        rec: `Pick the launch evening ${tag}`,
        homeItem: `Move the venue booking to Sunday ${tag}`,
        homeRec: `Pick the brunch table ${tag}`,
      };
      const ids = {
        project: raise(T.project, { thread, item, parts: approve("Pay the deposit") }),
        home: raise(T.home, { thread: home, parts: [{ kind: "text", question: "Should I keep the table at 11?" }] }),
        // No thread raised it: an item's own ask.
        lone: raise(T.lone, { item, parts: approve("Give it another hour") }),
        // Two parts: read in full. About the task, so the task stays a way out where the thread is not offered.
        big: raise(T.big, {
          thread,
          item,
          parts: [
            { id: "go", kind: "approve", action: "Ship the release", does: "Publishes it.", where: "production", undo: "Roll back." },
            { id: "when", kind: "choice", question: "When?", options: [{ id: "now", label: "Now", consequence: "Today." }, { id: "mon", label: "Monday", consequence: "Next week." }], recommended: "now" },
          ],
        }),
        // Recommended: in the batch, with a Quick view.
        rec: raise(T.rec, { thread, parts: [{ kind: "choice", question: "Which evening?", options: [{ id: "fri", label: "Friday", consequence: "Before the weekend." }, { id: "sat", label: "Saturday", consequence: "A bigger crowd." }], recommended: "fri" }] }),
        // A Home thread's ask about the project's task: the hub files it under the task's project, the thread is Home's.
        homeItem: raise(T.homeItem, { thread: home, item, parts: approve("Move it to Sunday") }),
        homeRec: raise(T.homeRec, { thread: home, parts: [{ kind: "choice", question: "Which table?", options: [{ id: "in", label: "Inside", consequence: "Quieter." }, { id: "out", label: "Terrace", consequence: "In the sun." }], recommended: "in" }] }),
      };
      const inProject = `#/p/${project}/t/${thread}`;
      const atHome = `#/t/${home}`;
      const toTask = `#/p/${project}/o/${outcome.id}/i/${item}`;
      const homeItemRow = rows(app.hub, "ask").find((a) => a.id === ids.homeItem);
      assert.equal(homeItemRow?.project, project, `the hub files a Home thread's ask about a task under the task's project: ${J(homeItemRow).slice(0, 300)}`);

      step(`${tag} the open ask names its project, its thread and its task, and offers Open thread beside Copy ID, no Discuss`);
      await openCard(app, T.project);
      const from = await app.until(`(() => { const o = ${origin(card(T.project))}; return o && o.links.length === 2 && o.links[0] === ${J(threadTitle)} && o; })()`, 15_000);
      assert.equal(from.text, `Hive in ${threadTitle}, about ${itemTitle}`, J(from));
      assert.deepEqual(from.links, [threadTitle, itemTitle], "the thread and the task each open");
      assert.deepEqual(from.hrefs, [inProject, `#/p/${project}/o/${outcome.id}/i/${item}`], "real addresses, for a new tab");
      assert.equal(await app.run(`!!${card(T.project)}.querySelector('.ask-from .akp .akp-i')`), true, "its project, by its icon");
      const acts = await app.run(`(() => { const c = ${card(T.project)}; const s = c.querySelector('.akv-acts .ask-src'); const d = c.querySelector('.akv-acts .cpi'); const r = s?.getBoundingClientRect(); return { src: s?.textContent.trim(), type: s?.getAttribute('type'), names: [...c.querySelectorAll('.akv-acts button')].filter((b) => b.getClientRects().length).map((b) => b.getAttribute('aria-label') || b.textContent.trim()), pri: [...c.querySelectorAll('.akb .acts > .btn')].map((b) => b.textContent.trim()), h: r?.height ?? 0 }; })()`);
      assert.equal(acts.src, "Open thread");
      assert.equal(acts.type, "button");
      // Snooze stands between them beside the Inbox's list alone; on a phone Copy ID is in More.
      assert.deepEqual(acts.names.filter((n) => !n.startsWith("Snooze")), width < 600 ? ["Open thread", "More"] : ["Open thread", "Copy ask ID", "More"], `its actions, no Discuss: ${J(acts)}`);
      assert.deepEqual(acts.pri, ["Approve", "Decline"], "the answers stay as they were");
      if (width < 600) assert.ok(acts.h >= 44, `Open thread is a thumb's 44px: ${acts.h}`);
      assert.deepEqual(await app.run(past(card(T.project))), [], "nothing runs past the ask");
      assert.equal(await app.run(noOverflow), true, "the page does not scroll sideways");
      if (SHOTS) await app.shot(join(SHOTS, `card-${width}.png`));

      step(`${tag} Open thread goes to the project's thread`);
      await app.run(`${card(T.project)}.querySelector('.ask-src').click()`);
      await app.until(`location.hash === ${J(inProject)}`, 15_000);

      step(`${tag} the thread's name goes there too`);
      await openCard(app, T.project);
      await app.run(`[...${card(T.project)}.querySelectorAll('.ask-from a')].find((b) => b.textContent.trim() === ${J(threadTitle)}).click()`);
      await app.until(`location.hash === ${J(inProject)}`, 15_000);

      step(`${tag} inside its own thread the card offers no way to the thread`);
      const inThread = await app.until(`(() => { const c = ${card(T.project, "(document.querySelector('.th') ?? document)")}; if (!c || !c.closest('.th')) return null; const o = ${origin("c")}; return { src: !!c.querySelector('.ask-src'), origin: o }; })()`, 20_000);
      assert.equal(inThread.src, false, "no Open thread in its own thread");
      assert.ok(inThread.origin, "the line is still there");
      assert.deepEqual(inThread.origin.links, [itemTitle], `only the task opens: ${J(inThread)}`);
      assert.ok(!inThread.origin.text.includes(threadTitle), `its own thread is not named: ${J(inThread)}`);

      step(`${tag} the task's title opens it on its outcome`);
      await openCard(app, T.project);
      await app.run(`[...${card(T.project)}.querySelectorAll('.ask-from a')].find((b) => b.textContent.trim() === ${J(itemTitle)}).click()`);
      await app.until(`location.hash === ${J(`#/p/${project}/o/${outcome.id}/i/${item}`)}`, 15_000);

      step(`${tag} a Home thread opens at Home`);
      await openCard(app, T.home);
      const homeFrom = await app.until(`(() => { const o = ${origin(card(T.home))}; return o && o.links.length === 1 && o.links[0] !== 'its thread' && o; })()`, 15_000);
      assert.deepEqual(homeFrom.links, ["Weekend plans"], J(homeFrom));
      assert.deepEqual(homeFrom.hrefs, [`#/t/${home}`], "a Home thread's address is Home's");
      assert.ok(!/thr_/.test(homeFrom.text), "never a raw id");
      assert.equal(await app.run(`${card(T.home)}.querySelector('.ask-src')?.textContent.trim()`), "Open thread");
      await app.run(`${card(T.home)}.querySelector('.ask-src').click()`);
      await app.until(`location.hash === ${J(`#/t/${home}`)}`, 15_000);

      step(`${tag} a Home thread's ask about a project's task: the thread still opens at Home`);
      await openCard(app, T.homeItem);
      const homeItem = await app.until(`(() => { const o = ${origin(card(T.homeItem))}; return o && o.links.length === 2 && o.links[0] === 'Weekend plans' && o; })()`, 15_000);
      assert.deepEqual(homeItem.hrefs, [atHome, toTask], `the thread's own (no) project wins over the ask's: ${J(homeItem)}`);
      await app.run(`${card(T.homeItem)}.querySelector('.ask-src').click()`);
      await app.until(`location.hash === ${J(atHome)}`, 15_000);

      step(`${tag} an ask no thread raised offers no thread: its task opens instead`);
      await openCard(app, T.lone);
      const lone = await app.until(`(() => { const c = ${card(T.lone)}; const o = ${origin("c")}; return o && o.links.length === 1 && { origin: o, src: c.querySelector('.ask-src')?.textContent.trim() ?? null, copy: !!c.querySelector('.akv-acts .cpi') }; })()`, 15_000);
      assert.equal(lone.src, "Open task", "no Open thread: Open task");
      assert.deepEqual(lone.origin, { text: itemTitle, links: [itemTitle], hrefs: [`#/p/${project}/o/${outcome.id}/i/${item}`] }, "only the task, which opens");
      assert.equal(lone.copy, true, "its ID is copied from there too");

      step(`${tag} a large ask, whole on its own screen: where it comes from, and Open thread in its header`);
      await openCard(app, T.big);
      const big = await app.until(`(() => { const o = ${origin(card(T.big))}; return o && o.links[0] === ${J(threadTitle)} && o; })()`, 15_000);
      assert.deepEqual(big, { text: `Hive in ${threadTitle}, about ${itemTitle}`, links: [threadTitle, itemTitle], hrefs: [inProject, toTask] }, J(big));
      assert.deepEqual(await app.run(past(card(T.big))), [], "nothing runs past the ask");
      assert.equal(await app.run(noOverflow), true, "the page does not scroll sideways");
      if (SHOTS) await app.shot(join(SHOTS, `ask-${width}.png`));
      await app.run(`${card(T.big)}.querySelector('.akv-acts .ask-src').click()`);
      await app.until(`location.hash === ${J(inProject)}`, 15_000);

      step(`${tag} Read it all, from inside its own thread: the ask's own screen, whose Back is that thread`);
      const bigHere = `[...(document.querySelector('.th')?.querySelectorAll('article.ask') ?? [])].find((a) => a.querySelector('h3 span')?.textContent === ${J(T.big)})`;
      await app.until(`(() => { const c = ${bigHere}; if (!c) return false; c.scrollIntoView({ block: 'center' }); return !!c.querySelector('.rdl .lk'); })()`, 20_000);
      await app.run(`${bigHere}.querySelector('.rdl .lk').click()`);
      const full = `document.querySelector(${J(`.main.akv[data-ask="${ids.big}"]`)})`;
      const own = await app.until(`(() => { const o = ${full} && ${origin(full)}; return o && o.links.length === 2 && o; })()`, 15_000);
      assert.deepEqual(own.links, [threadTitle, itemTitle], `where it comes from, as however it is opened: ${J(own)}`);
      // One Back (#38479): the ask's own on a phone, the sidebar's beside it elsewhere.
      const ways = `[${full}.querySelector('.akv-bk'), document.querySelector('.app.r27 > .sh > .sh-back')].filter((e) => e?.getClientRects().length)`;
      assert.deepEqual(await app.run(`${ways}.map((e) => e.matches('.akv-bk') ? 'ask' : 'sidebar')`), [width <= 600 ? "ask" : "sidebar"], "one Back");
      assert.ok((await app.run(`${ways}[0].getAttribute('aria-label')`)).includes(threadTitle), "Back names the thread");
      await app.run(`${ways}[0].click()`);
      await app.until(`location.hash === ${J(inProject)} && !document.querySelector('.main.akv')`, 15_000);

      step(`${tag} a recommended ask is a row like any other; opened, Open thread goes to its thread`);
      await openCard(app, T.rec);
      await app.until(`${card(T.rec)}?.querySelector('.akv-acts .ask-src')?.textContent.trim() === 'Open thread'`, 15_000);
      await app.run(`${card(T.rec)}.querySelector('.akv-acts .ask-src').click()`);
      await app.until(`location.hash === ${J(inProject)}`, 15_000);

      step(`${tag} a Home thread's recommended ask: Open thread goes Home`);
      await openCard(app, T.homeRec);
      await app.until(`!!${card(T.homeRec)}?.querySelector('.akv-acts .ask-src')`, 15_000);
      await app.run(`${card(T.homeRec)}.querySelector('.akv-acts .ask-src').click()`);
      await app.until(`location.hash === ${J(atHome)}`, 15_000);
    } finally {
      await app.close();
    }
  });
}

test("at 700: the open ask's header keeps Open thread beside Copy ID, and the title keeps its room", async (t) => {
  const app = await openApp({ width: 700, height: 900, signal: t.signal });
  try {
    const project = app.world.projects[0];
    const threadTitle = "Harbour launch (700)";
    must(app.hub, "thread.create", { project, title: threadTitle, harness: "claude-code" });
    const thread = rows(app.hub, "thread").find((t) => t.project === project && t.title === threadTitle)?.id;
    assert.ok(thread, "a discussion of the project");
    const title = "Ship the harbour release with the new booking flow (700)";
    must(app.hub, "ask.raise", {
      thread,
      title,
      context: "The release is ready; shipping now publishes it to production, Monday gives the team a quieter start.",
      parts: [
        { id: "go", kind: "approve", action: "Ship the release", does: "Publishes it.", where: "production", undo: "Roll back." },
        { id: "when", kind: "choice", question: "When?", options: [{ id: "now", label: "Now", consequence: "Today." }, { id: "mon", label: "Monday", consequence: "Next week." }], recommended: "now" },
      ],
    });
    const id = rows(app.hub, "ask").find((a) => a.title === title)?.id;
    assert.ok(id, "raised");
    await openCard(app, title);
    // In Focus the ask fills the column at 700 too: its header keeps Open thread in words beside Copy ID.
    await app.until(`!!${card(title)}?.querySelector('.akv-acts .ask-src')`, 15_000);
    const head = await app.run(`(() => { const v = ${card(title)}; const m = v.querySelector('.akv-acts'); return { words: v.querySelector('.akv-acts .ask-src').textContent.trim(), order: [...m.querySelectorAll('button')].map((b) => b.textContent.trim() || b.getAttribute('aria-label')), title: v.querySelector('h1').getBoundingClientRect().width }; })()`);
    assert.equal(head.words, "Open thread", J(head));
    // More (Dismiss ask) ends the row, after Open thread.
    assert.deepEqual(head.order, ["Open thread", "Copy ask ID", "More"], J(head));
    assert.ok(head.title >= 120, `the title keeps its room: ${J(head)}`);
    assert.deepEqual(await app.run(past(card(title))), [], "nothing runs past the ask");
    assert.equal(await app.run(noOverflow), true, "the page does not scroll sideways");
    if (SHOTS) await app.shot(join(SHOTS, "ask-700.png"));
    await app.run(`${card(title)}.querySelector('.akv-acts .ask-src').click()`);
    await app.until(`location.hash === ${J(`#/p/${project}/t/${thread}`)}`, 15_000);
  } finally {
    await app.close();
  }
});
