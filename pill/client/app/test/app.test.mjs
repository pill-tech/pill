// The first screens against a real hub: the shell drawn from the device's
// copy, a thread that streams a turn the member started, a queued message,
// and an ask answered from Needs you.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp, openComposer } from "./browser.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";
import { load } from "./ts.mjs";
import { bareControls, internals, surface } from "./controls.mjs";
import { settle as comeToRest } from "./model-picker-ui.mjs";
/** The demo's discussions asked again and again: one of them is at work at any moment. */
import { BUSY } from "../demo/seed.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const closedItems = (hub, project) => JSON.parse(execFileSync(HUB, ["read", "items.closed", JSON.stringify({ project }), "--data", hub]).toString()).result?.items ?? [];
/** For a turn not told in time: the turns running and for how long, how many wait behind them for This Mac's slots, and what the demo said last. */
const turnsNow = (app) => {
  const all = rows(app.hub, "thread");
  const running = all.filter((t) => t.state === "running").map((t) => [t.title, Math.round((Date.now() - Number(t.running_since ?? 0)) / 1000)]);
  const slots = rows(app.hub, "place").find((p) => p.name === "This Mac")?.at_once ?? null;
  return `${JSON.stringify({ hub: app.hub, slots, running, queued: all.filter((t) => t.state === "queued").length })}\n${app.demoLog().slice(-1500)}`;
};
const step = (what) => console.log(`step: ${what}`);
const text = (sel) => `[...document.querySelectorAll(${JSON.stringify(sel)})].map(e => e.textContent.trim())`;
/** Types into an input as the member does: its value set, then its input event. */
const fill = (sel, value) => `(() => {
  const i = ${sel};
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, ${JSON.stringify(value)});
  i.dispatchEvent(new Event('input', { bubbles: true }));
  return true;
})()`;
/** A sheet's input by the label of its row. */
const inputOf = (form, label) => `[...${form}.querySelectorAll('.stfr')].find((r) => r.querySelector('.kl')?.textContent === ${JSON.stringify(label)}).querySelector('input')`;
/** Until the hub's rows say so: a command a sheet sent is answered before its row is read. */
const settle = async (ok) => {
  for (let i = 0; i < 100 && !ok(); i++) await new Promise((r) => setTimeout(r, 100));
  return ok();
};

test("the shell, a thread that streams, a queued message and an ask answered", async (t) => {
  // A hub with no Appearance area, on any release track: General keeps the mode's own row, pressed below.
  const app = await withHubEnv({ PILL_HUB_FEATURES: "-appearance_customization" }, () => openApp({ listen: true, signal: t.signal }));
  try {
    step("shell");
    // No turn went to the Home server, which came and went as the demo started: one that did is never told.
    const homeServer = rows(app.hub, "node").find((n) => n.name === "Home server")?.id;
    assert.ok(homeServer, "the Home server is paired");
    assert.deepEqual(rows(app.hub, "thread").filter((t) => t.node === homeServer).map((t) => t.title), [], "threads on the Home server");
    // The rail and the column, from the copy.
    await app.until(`document.querySelectorAll('.rail button').length >= 5`);
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "none" } })`);
    await app.until(`document.querySelector('.pjn')?.textContent === 'Cobalt'`);
    // Eight in all: those working (a turn running, not pinned) folded into Working under the list, the rest listed.
    // Exactly so: a turn starting just then may be counted in the fold a beat before its row leaves the list.
    const WORKING = `Number(document.querySelector('.col .tfl[aria-label=Working] .rc')?.textContent ?? 0)`;
    const { discussions, working } = await app.until(`(() => { const l = ${text(".col section[aria-label=Discussions] .row .one")}; const w = ${WORKING}; const listed = l.filter((d) => !/^(Show \\d+ more|Show less)$/.test(d)); return listed.length === Math.min(6, 8 - w) && (8 - w <= 6 || l.includes('Show ' + (8 - w - listed.length) + ' more')) && { discussions: l, working: w }; })()`).catch(async (e) => {
      // What the column draws when it is not that, for the reader of a failure.
      throw new Error(`${e.message}\n${JSON.stringify(await app.run(`({ discussions: ${text(".col section[aria-label=Discussions] .row .one")}, heads: ${text(".col .hh .hf")}, folds: ${text(".col .tfl .fh")} })`))}`);
    });
    // Six at most, the latest first (which six depends on the turns' timing), then the way to all of them: the
    // member's discussions with Hive only, never the agent threads Hive started for the board (they open from their
    // outcome).
    const named = ["Client address in the dashboard", "Dev rebuild runbook", "Acceptance plan", "Morgan Patel", "Manager update", "Queue permissions", "Rollback plan", "Build queue load test"];
    const inPlay = 8 - working;
    const shownRows = discussions.filter((d) => !/^(Show \d+ more|Show less)$/.test(d));
    assert.ok(shownRows.length === Math.min(6, inPlay) && shownRows.every((d) => named.includes(d)), JSON.stringify({ discussions, working }));
    assert.equal(discussions.includes(`Show ${inPlay - shownRows.length} more`), inPlay > 6, JSON.stringify({ discussions, working }));
    // The rows under the project (the Wiki's since spec 21), and no queue line under its name (owner, 21 Nov).
    const rowsUnder = await app.run(text(".col > ul .row .one"));
    assert.deepEqual(rowsUnder, ["Inbox", "Routines", "Wiki", "Roles"]);
    assert.equal(await app.run(`document.querySelectorAll('.pj .qb').length`), 0);
    const outcomes = await app.run(text(".col section[aria-label='Outcomes'] .row .one"));
    assert.ok(outcomes.includes("Companion app v1"), JSON.stringify(outcomes));
    // Every count, badge and mark in the column ends on one x (laid out, before any turning): U1-Nav's one end edge
    // (R2) puts times, counts, ranks and lone marks on one x before the column's end, past a row's own padding (a
    // lone mark's -36px, a count's 4px), so each is read from the column's end, not its row's (the 20px itself is
    // held in uux-wave1-nav.test.mjs).
    // A row with a time ends in its time (`.tr-at`), and a mark that stands beside a time comes before it (R2, rows):
    // the time is read on the edge then, else the count or the lone mark.
    const edges = await app.run(`[...document.querySelectorAll('.col li>.row')].flatMap((row) => {
      const edge = row.closest('.col').getBoundingClientRect().right;
      const at = row.parentElement.querySelector(':scope>.tr-at');
      if (at) return [[row.querySelector('.one')?.textContent, at.className, Math.round((edge - at.getBoundingClientRect().right) * 2) / 2]];
      return [...row.querySelectorAll(':scope>:is(.rc,.np,.mk)')].map((e) => {
        const c = e.matches('.mk') && e.firstElementChild, r = c && c.getBoundingClientRect();
        // A mark drawn as HTML may turn (the running orbit): its untransformed width from its centre. An icon is its box.
        const ink = c ? (c instanceof HTMLElement ? r.left + r.width / 2 + c.offsetWidth / 2 : r.right) : e.getBoundingClientRect().right;
        return [row.querySelector('.one')?.textContent, e.className, Math.round((edge - ink) * 2) / 2];
      });
    })`);
    assert.ok(edges.some((e) => e[1].startsWith("mk")) && edges.some((e) => e[1].startsWith("rc")), JSON.stringify(edges));
    const ends = [...new Set(edges.map((e) => e[2]))];
    assert.equal(ends.length, 1, `a count or mark off the column's one end edge: ${JSON.stringify(edges)}`);
    // The foot: the name whole, and a fault's words on their own line over it.
    const foot = await app.run(`(() => { const one = document.querySelector('.sft .wsb .one'), fw = document.querySelector('.sft .fw2'); return { cut: one.scrollWidth > one.clientWidth, fault: fw ? { cut: fw.scrollWidth > fw.clientWidth, above: fw.getBoundingClientRect().bottom <= one.getBoundingClientRect().top } : null }; })()`);
    assert.equal(foot.cut, false, JSON.stringify(foot));
    if (foot.fault) assert.deepEqual(foot.fault, { cut: false, above: true });

    step("thread");
    // A thread: the member's message, and the turn the node streamed for it.
    const thread = app.world.threads[0];
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "thread", id: ${JSON.stringify(thread)} } })`);
    await app.until(`document.querySelector('#th-title')?.textContent === 'Client address in the dashboard'`);
    await app.until(`document.querySelector('.th .me')?.textContent.includes('load balancer')`, 15_000).catch(async (e) => {
      // What the thread holds instead: its turns as drawn, the window's pieces, where the app is and what it said.
      const at = await app.run(`({ hash: location.hash, me: document.querySelectorAll('.th .me').length, ag: document.querySelectorAll('.th .ag').length, msgs: document.querySelector('.th .msgs')?.innerText.slice(0, 200) ?? null, empty: !!document.querySelector('.th .emp, .th .none'), row: (() => { try { const r = __pill.the().row('thread', ${JSON.stringify(thread)}); return r ? { state: r.state, turn: r.turn ?? null } : null; } catch { return 'n/a'; } })() })`);
      throw new Error(`${e.message}\n${JSON.stringify(at)}\n${JSON.stringify((app.said ?? []).filter((m) => /error|warn/i.test(m.level)).slice(-8).map((m) => String(m.text).slice(0, 300)))}`);
    });
    await app.until(`[...document.querySelectorAll('.th .ag p')].some(p => p.textContent.includes('only the edge'))`, 20_000).catch(async (e) => {
      const told = await app.run(`[...document.querySelectorAll('.th .ag')].map((a) => a.innerText.slice(-200))`).catch((x) => String(x));
      throw new Error(`${e.message}\n${JSON.stringify(told)}\n${turnsNow(app)}`);
    });
    assert.ok(await app.run(`!!document.querySelector('.th .btw .wkt')`), "the run of work folded to one line");
    // The agent's words are Markdown, rendered by Pierre's words: a heading, a list with inline code, a table, and a
    // fenced block that Pierre's highlights colours once it has loaded.
    // (It streams: the table is whole once its last row has arrived.)
    await app.until(`document.querySelectorAll(".th .ag [data-markdown='root'] [data-markdown='table'] tbody tr").length === 2`, 15_000);
    const md = await app.run(`(() => { const r = [...document.querySelectorAll(".th .ag [data-markdown='root']")].find((e) => e.textContent.includes('only the edge')); return { h: r.querySelector('h3')?.textContent, code: r.querySelector("[data-markdown='code']")?.textContent, rows: r.querySelectorAll('tbody tr').length, block: !!r.querySelector("[data-markdown='code-block']") }; })()`);
    assert.deepEqual(md, { h: "What changed", code: "gateway.yaml", rows: 2, block: true }, JSON.stringify(md));
    await app.until(`!!document.querySelector(".th .ag [data-markdown='code-block'] pre span[style]")`, 15_000);

    step("a turn's changes, file by file");
    // The node's git folder: three files changed on its branch, each opening to its patch in Pierre's diff.
    await app.until(`document.querySelectorAll('.th .chg .pzfl > .pz-d').length === 3`, 15_000);
    const changed = await app.run(`(() => { const c = document.querySelector('.th .chg'); return { title: c.querySelector('.chh b')?.textContent, branch: c.querySelector('.pzci code')?.textContent, files: [...c.querySelectorAll('.pzfl > .pz-d')].map((f) => [f.querySelector('[data-title]')?.textContent, f.querySelector('[data-additions-count]')?.textContent, f.querySelector('[data-deletions-count]')?.textContent]) }; })()`);
    assert.deepEqual(changed, { title: "Changed 3 files", branch: "fix/caller-address", files: [["gateway/gateway.yaml", "+1", "-1"], ["gateway/log.yaml", "+1", "-1"], ["ingress/values.yaml", "+2", "-1"]] }, JSON.stringify(changed));
    await app.run(`document.querySelector('.th .chg .pzfl > .pz-d:last-child .cfx').click()`);
    const patch = await app.until(`(() => { const d = document.querySelector('.th .chg .pzfl > .pz-d:last-child diffs-container'); const l = [...(d?.shadowRoot?.querySelectorAll('[data-line]') ?? [])].map((x) => [x.getAttribute('data-line-type'), x.textContent]); return l.length >= 4 && l; })()`, 15_000);
    assert.deepEqual(patch.filter((l) => l[0] !== "context"), [["change-deletion", "  forwarding: off"], ["change-addition", "  forwarding: on"], ["change-addition", "  trust: edge"]], JSON.stringify(patch));

    step("composer");
    // (While a turn runs, Send gives the words to that turn; this waits for it to end.)
    // The turn has ended once the thread's row has no turn: no `.live` is drawn at all while a turn waits on its
    // background group (the group's line says it), so an absent strip alone no longer means it ended. Its live end
    // (`.live.le`: a question for the member, Stuck, another thread) then offers no Stop.
    await app.until(`((r) => !!r && !r.turn && r.state !== 'running')(__pill.the().row('thread', ${JSON.stringify(thread)})) && !document.querySelector('.th .live:not(.le)') && !document.querySelector('.th .le [aria-label="Stop this turn"]')`, 20_000).catch(async (e) => {
      throw new Error(`${e.message}\n${await app.run(`JSON.stringify([...document.querySelectorAll('.th .live')].map((l) => l.className + ':' + (l.dataset.le ?? '') + ':' + l.textContent.trim().slice(0, 80)))`)}`);
    });
    // Sent from the composer while the thread waits on its blocking ask: queued, in the strip on the composer.
    await app.run(`(() => { const t = document.querySelector('#msg'); t.value = 'Also check the mobile gateway.'; t.dispatchEvent(new InputEvent('input', { bubbles: true })); document.querySelector('.comp').requestSubmit(); })()`);
    // The strip is folded until opened (U2-A T5), its head counting what waits: opened, the message is in it.
    await app.until(`Number(document.querySelector('.th .qs .qh .qn')?.textContent) >= 1`, 10_000);
    await app.run(`(() => { const h = document.querySelector('.th .qs .qh'); if (h.getAttribute('aria-expanded') !== 'true') h.click(); return true; })()`);
    await app.until(`[...document.querySelectorAll('.th .qs .qt')].some(m => m.textContent.includes('mobile gateway'))`, 10_000);

    step("needs you");
    // Needs you: the approval, answered; the hub holds the answer.
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "needs" } })`);
    // Its title as `.pal-t`: `.l1` also holds the words a screen reader hears for a new ask (", new", U3-Inbox N3).
    await app.until(`[...document.querySelectorAll('.ar .l1 .pal-t')].some(e => e.textContent === 'Restart the dashboard proxy on dev')`);
    // It holds up work: three items wait behind the one it is about, a count the hub keeps on the ask.
    const row = await app.run(`[...document.querySelectorAll('.ar')].find(e => e.textContent.includes('Restart the dashboard proxy'))?.querySelector('.akr-wt')?.textContent`);
    assert.equal(row, "3 behind");
    // Focus: the row opens the ask beside the list; its answer bar's filled button approves it.
    const AKV = `document.querySelector('.main.akv')`;
    const toList = async () => {
      // Beside the list on a wide window (`shell/inboxSplit.ts`), an ask is closed; in its place, its trail leads up to it.
      await app.run(`document.querySelector('.main.akv :is(.akv-x, nav.u-cr .u-cr-it[data-parent]>.u-cr-a)')?.click()`);
      await app.until(`!!document.querySelector('.main .akrl') && !document.querySelector('.main.akv')`, 15_000);
      await app.run(`(() => { for (const b of document.querySelectorAll('.main .gp h2 .fw[aria-expanded=false]')) b.click(); for (const b of document.querySelectorAll('.main .gp .sa')) b.click(); return true; })()`);
    };
    const open = async (t) => {
      await toList();
      await app.until(`[...document.querySelectorAll('.main .ar')].some((r) => r.querySelector('.l1')?.textContent.includes(${JSON.stringify(t)}))`, 15_000);
      await app.run(`[...document.querySelectorAll('.main .ar')].find((r) => r.querySelector('.l1')?.textContent.includes(${JSON.stringify(t)})).click()`);
      await app.until(`(${AKV}?.querySelector('h1')?.textContent ?? '').includes(${JSON.stringify(t)})`, 15_000);
    };
    await app.run(`[...document.querySelectorAll('.ar')].find(e => e.textContent.includes('Restart the dashboard proxy'))?.click()`);
    await app.until(`!!document.querySelector('.main.akv .akb .btn.pri')`);
    await app.run(`document.querySelector('.main.akv .akb .btn.pri').click()`);
    const until = Date.now() + 10_000;
    let answered = false;
    while (!answered && Date.now() < until) {
      answered = rows(app.hub, "ask").some((a) => a.title === "Restart the dashboard proxy on dev" && a.state !== "open");
      if (!answered) await new Promise((r) => setTimeout(r, 100));
    }
    assert.ok(answered, "the hub holds the answer");

    step("every kind of ask");
    // Each ask opened in turn on its own: nothing in it runs past the column, and no control is left as the browser drew it.
    await toList();
    // The title alone: `.l1` also says what waits on the ask ("Updated", "2 behind").
    const titles = await app.run(`[...document.querySelectorAll('.ar .l1 .pal-t')].map((e) => e.textContent)`);
    assert.ok(titles.length >= 6, JSON.stringify(titles));
    for (const t of titles) {
      await open(t);
      const over = await app.run(`(() => { const c = ${AKV}; const r = c.getBoundingClientRect(); return [...c.querySelectorAll('*')].filter((e) => { const b = e.getBoundingClientRect(); return b.width && (b.right > r.right + 1 || b.left < r.left - 1) && !e.closest('.akb'); }).map((e) => e.tagName + '.' + e.className); })()`);
      assert.deepEqual(over, [], `${t}: runs past the column`);
      assert.deepEqual(await app.run(bareControls), [], `${t}: a bare control`);
    }
    // An answer in words: the question is the ask's heading, the field the bar's own.
    await open("Is a nightly rebuild enough?");
    const field = await app.run(`(() => { const v = ${AKV}; const el = v.querySelector('.akb .akf textarea'); return { q: v.querySelector('.akq-h .akv-q')?.textContent, ph: el?.placeholder, h: el?.getBoundingClientRect().height ?? 0 }; })()`);
    assert.equal(field.q, "Is a nightly rebuild of dev enough, or do you want one on every merge?");
    assert.equal(field.ph, "Your answer");
    assert.ok(field.h >= 40 && field.h <= 120, JSON.stringify(field));

    step("large ask, read whole on its own screen");
    await open("14 shards");
    await app.until(`!!${AKV}.querySelector('.aop')`);
    const Q1 = `${AKV}.querySelector('[data-part]')`;
    const page = await app.run(`({ options: [...${Q1}.querySelectorAll('.aop-o b')].map((b) => b.textContent), rec: ${Q1}.querySelector('.aop-o .aop-r')?.textContent, picked: [...${Q1}.querySelectorAll('.aop-o input')].map((i) => i.checked), ledger: [...${AKV}.querySelectorAll('.akl dt')].map((d) => d.textContent.trim()), questions: ${AKV}.querySelectorAll('.akq').length })`);
    assert.deepEqual(page.options, ["Move to 18 shards", "Raise the budget", "Drop 12 slow jobs", "Answer in words"]);
    assert.equal(page.rec, "Recommended");
    assert.deepEqual(page.picked, [true, false, false, false], "the recommended option arrives picked");
    for (const l of ["Measured", "Not checked", "Plan", "Attached"]) assert.ok(page.ledger.includes(l), JSON.stringify(page.ledger));
    assert.deepEqual(await app.run(text(".main.akv .akl .akf-k dt")), ["Observed", "Reserved", "Fits in 18"]);
    assert.deepEqual(await app.run(text(".main.akv .akl .akf-kv")).then((v) => v.slice(0, 2)), ["34,864 s", "29,400 s"], "each value beside its name");
    assert.deepEqual(await app.run(text(".main.akv .akl-nm b")), ["Projected"], "the row says Not checked already");
    assert.equal(await app.run(`document.querySelectorAll(".main.akv .akl-nm > li").length`), 2);
    assert.deepEqual(await app.run(bareControls), [], "a bare control on the ask");
    // A page it brings opens here, read through the hub, and goes back to the ask.
    await app.until(`[...document.querySelectorAll('.main.akv .lge .ln')].some((b) => b.textContent === 'capacity-report.md')`, 15_000);
    await app.run(`[...document.querySelectorAll('.main.akv .lge .ln')].find((b) => b.textContent === 'capacity-report.md').click()`);
    await app.until(`(document.querySelector('.main.akv .pgc [data-markdown=h1]')?.textContent ?? '').startsWith('CI capacity')`);
    await app.run(`document.querySelector('.main.akv .pgb .lk').click()`);
    await app.until(`!!document.querySelector('.main.akv .aop')`);
    // A comment beside the recommended option goes with it as its note: the field under its own question, or the
    // bar's when it is the only one. Every other question answered too (an approval, approved), and all sent at once.
    await app.run(`(() => { const t = document.querySelector('.main.akv [data-part] .akf textarea') ?? document.querySelector('.main.akv .akb .akf textarea'); Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, 'Keep the budget as it is'); t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    await app.run(`(() => { for (const q of [...document.querySelectorAll('.main.akv .akq')].slice(1)) { const o = [...q.querySelectorAll('.aop-o')].find((x) => /^(Approve|Make it|Sign off)/.test(x.querySelector('b')?.textContent ?? '')); if (o && !o.querySelector('input').checked) o.querySelector('input').click(); } return true; })()`);
    await new Promise((r) => setTimeout(r, 450));
    assert.match(await app.run(`document.querySelector('.main.akv .akb .btn.pri').textContent.trim()`), page.questions > 1 ? /^Send \d answers?$/ : /^Move to 18 shards$/);
    await app.run(`document.querySelector('.main.akv .akb .btn.pri').click()`);
    const sent = Date.now() + 10_000;
    let noted;
    while (!noted && Date.now() < sent) {
      noted = rows(app.hub, "ask").find((a) => a.title === "14 shards can’t fit the runner budget")?.parts?.find((p) => p.answer?.note === "Keep the budget as it is")?.answer;
      if (!noted) await new Promise((r) => setTimeout(r, 100));
    }
    assert.ok(noted, "the hub keeps the words with the answer");
    assert.deepEqual(noted.value, { kind: "chosen", options: ["18"] }, "with the recommended option chosen");

    step("a change, read as a diff");
    // A large change: each rule before and after in Pierre's diff, the lines taken out and put in.
    await open("Tighten how changes are reviewed");
    const diffLines = `[...document.querySelectorAll('.main.akv .pz-d diffs-container')].map((d) => [...(d.shadowRoot?.querySelectorAll('[data-line]') ?? [])].map((l) => [l.getAttribute('data-line-type'), l.textContent]))`;
    const diff = await app.until(`(() => { const d = ${diffLines}; return d.length === 2 && d[1].length === 2 && d; })()`, 15_000).catch(async (e) => {
      throw new Error(`${e.message}\n${await app.run(`JSON.stringify({ hosts: document.querySelectorAll('.main.akv .pz-d').length, lines: ${diffLines} })`)}`);
    });
    assert.deepEqual(diff[1], [["change-deletion", "Say what changed in the pull request."], ["change-addition", "Say what changed in the pull request, and how it was tested."]], JSON.stringify(diff));
    assert.equal(diff[0].filter((l) => l[0] === "change-addition").length, 2, JSON.stringify(diff[0]));
    await toList();

    step("a recommended answer, printed on its row and sent by its tick, with Undo");
    // This project's (the demo also keeps an ask outside any project, which Home's card takes).
    const inProject = new Set(rows(app.hub, "thread").filter((t) => t.project === project).map((t) => t.id));
    // No Recommended batch (Asks v2, slice 4): an ask with a recommended answer is a row like any other.
    const Q = await load("asks/quick");
    const recommended = () => rows(app.hub, "ask").filter((a) => a.state === "open" && !a.blocking && (a.project ? a.project === project : inProject.has(a.thread)) && Q.recommended(a));
    const target = recommended()[0];
    assert.ok(target, "an ask with a recommendation");
    assert.equal(await app.run(`!!document.querySelector('.main [data-batch]')`), false, "no Recommended batch");
    const tick = `document.querySelector('.main .akrl > li[data-ask-id=${JSON.stringify(target.id)}] > .apr')`;
    await app.run(`(() => { for (const b of document.querySelectorAll('.main .gp h2 .fw[aria-expanded=false]')) b.click(); for (const b of document.querySelectorAll('.main .gp .sa')) b.click(); return true; })()`);
    await app.until(`!!${tick}`, 15_000);
    await new Promise((r) => setTimeout(r, 450));
    await app.run(`${tick}.click()`);
    const settle = async (want) => {
      const end = Date.now() + 10_000;
      while (Date.now() < end) {
        if (want()) return true;
        await new Promise((r) => setTimeout(r, 100));
      }
      return false;
    };
    assert.ok(await settle(() => rows(app.hub, "ask").find((a) => a.id === target.id)?.state !== "open"), "the tick answered it");
    // Undo, by its own mark: the toast's first button is Open thread (Option C, asks/askToast.ts), Undo the one at the right.
    await app.until(`!!document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-a[data-undo]')`);
    await app.run(`document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-a[data-undo]').click()`);
    assert.ok(await settle(() => rows(app.hub, "ask").find((a) => a.id === target.id)?.state === "open"), "Undo took the answer back");

    // The same card in its thread takes the same parts.
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "thread", id: ${JSON.stringify(app.world.threads[1])} } })`);
    await app.until(`!!document.querySelector('.th article.ask input, .th article.ask textarea')`, 15_000);
    assert.deepEqual(await app.run(bareControls), [], "a bare control in the thread");

    step("what changed is gone: no row, no banner, older links land on the overview or Home");
    const hasWhatChanged = `[...document.querySelectorAll('.col .row, .main button, .main a')].some((e) => /What changed/i.test(e.textContent || ''))`;
    // A project's older What changed link (`#/p/<project>/changed`) opens its overview, and the address is written over.
    await app.run(`location.hash = ${JSON.stringify(`#/p/${encodeURIComponent(project)}/changed`)}`);
    await app.until(`document.querySelector('#pj-t')?.textContent === 'Cobalt' && !location.hash.includes('/changed')`);
    assert.equal(await app.run(`location.hash`), `#/p/${encodeURIComponent(project)}/`);
    assert.equal(await app.run(`document.querySelectorAll('.main .syl').length`), 0, "the overview has no What changed banner");
    assert.equal(await app.run(hasWhatChanged), false, "the project has no What changed row or link");
    // Home's older link (`#/changed`) opens Home, its Threads under what waits and works, written over too.
    await app.run(`location.hash = '#/changed'`);
    await app.until(`document.querySelector('.home-th .ht-h')?.textContent === 'Threads' && !location.hash.includes('/changed')`);
    assert.equal(await app.run(`location.hash`), "#/");
    assert.equal(await app.run(hasWhatChanged), false, "Home has no What changed row");
    // Search has no What changed to go to.
    await app.run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true }))`);
    await app.until(`!!document.querySelector('.pal input')`);
    await app.run(`(() => { const i = document.querySelector('.pal input'); i.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'What changed'); i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await app.until(`!!document.querySelector('.pal .rr, .pal .nil')`);
    const gotoChanged = await app.run(`[...document.querySelectorAll('.pal .rg')].filter((g) => g.querySelector('.rgl')?.textContent === 'Go to').flatMap((g) => [...g.querySelectorAll('.rr .rn')].map((e) => e.firstChild.textContent)).filter((n) => /What changed/i.test(n))`);
    assert.deepEqual(gotoChanged, [], "search goes to no What changed");
    await app.run(`document.querySelector('.pal input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
    await app.until(`!document.querySelector('.pal')`);
    // Home Needs you shows open asks across ALL projects + projectless, with no filter bar and project name in l2.
    await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
    await app.until(`document.querySelector('.main h1')?.textContent?.startsWith('Inbox')`);
    await app.until(`document.querySelectorAll('.main .ar').length >= 1`);
    assert.equal(await app.run(`!document.querySelector('.main .nfr')`), true, "Home Needs you has no filter bar");
    const hasProjectInL2 = await app.run(`[...document.querySelectorAll('.main .ar .l2')].some((e) => e.textContent.includes('Cobalt'))`);
    assert.equal(hasProjectInL2, true, "Home Needs you shows project name in l2");
    // Home Routines shows only projectless routines.
    await app.run(`__pill.go({ project: null, screen: { kind: "runs" } })`);
    await app.until(`document.querySelector('.main h1')?.textContent === 'Routines'`);
    const projectlessRoutines = rows(app.hub, "routine").filter((r) => !r.scope?.project && r.scope?.kind !== "project").length;
    await app.until(`document.querySelectorAll('.main .rl .rn').length === ${projectlessRoutines}`);
    // Runs by itself: the project's routines; a switch turns one off in the hub.
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "runs" } })`);
    await app.until(`document.querySelectorAll('.main .rl .rn').length === 2`);
    assert.deepEqual(await app.run(bareControls), [], "a bare control on Runs by itself");
    // The list's row is one link (U6-R2, UNIFIED_SPEC 7.11): a routine's switch "On" is on its own page.
    await app.run(`document.querySelector('.main .rl a.rt-row').click()`);
    await app.until(`!!document.querySelector('.main .rt-pg .rt-top .u-switch')`, 10_000);
    assert.deepEqual(await app.run(bareControls), [], "a bare control on a routine's page");
    await app.run(`document.querySelector('.main .rt-pg .rt-top .u-switch').click()`);
    const routineOff = async () => {
      const end = Date.now() + 10_000;
      while (Date.now() < end) {
        if (rows(app.hub, "routine").some((r) => r.state === "off")) return true;
        await new Promise((r) => setTimeout(r, 100));
      }
      return false;
    };
    assert.ok(await routineOff(), "the switch turned a routine off");

    step("an outcome");
    // An outcome from the sidebar: its tasks by where they stand, and how many wait behind each (through others too).
    await app.run(`[...document.querySelectorAll(".col section[aria-label='Outcomes'] .row")].find((r) => r.textContent.includes('Companion app v1'))?.click()`);
    await app.until(`document.querySelector('.main h1')?.textContent === 'Companion app v1'`);
    await app.run(`(async () => { for (const b of document.querySelectorAll('.main .gp .fw[aria-expanded=false]')) { b.click(); await new Promise((r) => setTimeout(r, 50)); } })()`);
    const tasks = await app.run(`Object.fromEntries([...document.querySelectorAll('.main .ar')].map((r) => [r.querySelector('.l1').textContent, r.querySelector('.bn')?.textContent ?? '']))`);
    assert.equal(tasks["Restart the dashboard proxy on dev"], "3 behind", JSON.stringify(tasks));
    assert.equal(tasks["Smoke test the dashboard on dev"], "2 behind", JSON.stringify(tasks));
    // The same count Needs you shows for the ask about it, both from the hub.
    const item = rows(app.hub, "item").find((i) => i.title === "Restart the dashboard proxy on dev");
    assert.equal(item?.behind, 3, "the hub keeps the count on the task");
    assert.equal(row, `${item.behind} behind`, "Needs you and the outcome show one count");
    // A task opens beside the list: its status and count, brief, holder, what closes it, where it came from.
    // By its own title: a task waiting on it (Smoke test…) names it on its second line, and is listed first.
    await app.run(`[...document.querySelectorAll('.main .ar')].find((r) => r.querySelector('.l1')?.textContent === 'Restart the dashboard proxy on dev').click()`);
    await app.until(`document.querySelector('.main .itm .itt')?.textContent === 'Restart the dashboard proxy on dev'`);
    const task = await app.run(`({ stl: document.querySelector('.itm .stl').textContent, body: document.querySelector('.itm .ibd')?.textContent ?? '', fields: Object.fromEntries([...document.querySelectorAll('.itm .tkfd')].map((f) => [f.firstElementChild.textContent, f.lastElementChild.textContent])), list: getComputedStyle(document.querySelector('.sp > .ls')).display, current: document.querySelector('.ar[aria-current=true] .l1')?.textContent })`);
    assert.equal(task.stl, "Queued3 behind", JSON.stringify(task));
    assert.match(task.body, /old caller header/, JSON.stringify(task));
    assert.equal(task.fields["Holder"], "Nobody", JSON.stringify(task));
    assert.equal(task.fields["Closes"], "Manual, Holder", JSON.stringify(task));
    assert.match(task.fields["Created"] ?? "", /^Hivetoday \d\d:\d\d$/, JSON.stringify(task));
    assert.equal(task.list, "grid", "the list stays beside the task on a wide screen");
    assert.equal(task.current, "Restart the dashboard proxy on dev", "its row stays in sight, marked");
    assert.deepEqual(await app.run(bareControls), [], "a bare control on a task");
    await app.run(`document.querySelector('.itm .xb').click()`);
    await app.until(`!document.querySelector('.itm') && !location.hash.includes('/i/')`);
    // Its parts' tasks are in the one list, each tagged with its part: no Parts table, no You lane.
    const lanes = await app.run(`[...document.querySelectorAll('.main .gp .fw .one')].map((e) => e.textContent.replace(/\\s*\\d[\\d,]*$/, ''))`);
    assert.ok(lanes.every((l) => ["In progress", "Queued", "Waiting", "Closed"].includes(l)), JSON.stringify(lanes));
    assert.equal(await app.run(`!!document.querySelector('.main section[aria-label=Parts]')`), false, "no Parts table of its own");
    const tags = await app.run(`[...document.querySelectorAll('.main .ar .ptg')].map((e) => e.textContent)`);
    assert.ok(tags.includes("Dashboard ingress and client IP"), JSON.stringify(tags));
    // The part filter narrows the list to one part, untagged, and opens that part's page.
    await app.run(`document.querySelector('.main .pfl .pfb').click()`);
    await app.until(`[...document.querySelectorAll('.main .pfm .pfi')].some((m) => m.textContent.includes('Dashboard ingress and client IP'))`);
    await app.run(`[...document.querySelectorAll('.main .pfm .pfi')].find((m) => m.textContent.includes('Dashboard ingress and client IP')).click()`);
    await app.until(`document.querySelector('.main .pfl .pfb .one')?.textContent === 'Dashboard ingress and client IP' && !!document.querySelector('.main .pfo')`);
    assert.equal(await app.run(`document.querySelectorAll('.main .ar .ptg').length`), 0, "one part shown: no tags");
    assert.ok(await app.run(`document.querySelectorAll('.main .ar').length`) > 0, "that part's tasks");
    // A part: its own page, with the way back to the outcome it is part of.
    await app.run(`document.querySelector('.main .pfo').click()`);
    await app.until(`document.querySelector('.main h1')?.textContent === 'Dashboard ingress and client IP'`);
    await app.until(`document.querySelector('.main nav.u-cr .u-cr-it[data-parent]>.u-cr-a')?.textContent.trim() === 'Companion app v1'`);
    // Given to you, a task that closes on its holder's word closes with a note, and shows under Closed with it.
    await app.run(`(async () => { for (const b of document.querySelectorAll('.main .gp .fw[aria-expanded=false]')) { b.click(); await new Promise((r) => setTimeout(r, 50)); } })()`);
    await app.until(`[...document.querySelectorAll('.main .ar')].some((r) => r.textContent.includes('Confirm the office address ranges'))`);
    await app.run(`[...document.querySelectorAll('.main .ar')].find((r) => r.textContent.includes('Confirm the office address ranges')).click()`);
    await app.until(`document.querySelector('.main .itm .itt')?.textContent === 'Confirm the office address ranges'`);
    const chip = await app.run(`document.querySelector('.itm .chip') ? '' : document.querySelector('.itm')?.outerHTML ?? 'no task'`);
    assert.equal(chip, "", "the holder's chip on the task");
    await app.run(`document.querySelector('.itm .chip').click()`);
    // The list offers you, the project's roles each with its harness, and any agent.
    const offered = await app.until(`(() => { const o = [...document.querySelectorAll('.hdp [role=option] .pkn')].map((n) => n.textContent); return o.length >= 3 && o; })()`);
    assert.equal(offered[0], "You", JSON.stringify(offered));
    assert.ok(offered.includes("Hive") && offered.includes("Workhorse") && offered.includes("Tester"), JSON.stringify(offered));
    assert.equal(offered.at(-1), "Any agent", JSON.stringify(offered));
    const on = await app.run(`[...document.querySelectorAll('.hdp [role=option] .pka')].map((n) => n.textContent)`);
    assert.ok(on.includes("Claude") && !on.some((h) => ["claude-code", "codex"].includes(h)), `each role's harness by its name: ${JSON.stringify(on)}`);
    assert.deepEqual(await app.run(bareControls), [], "a bare control in the holder list");
    await app.run(`[...document.querySelectorAll('.hdp [role=option]')].find((m) => m.querySelector('.pkn').textContent === 'You').click()`);
    // The task's state word for what waits on the member is "Waiting on you" (UX-49; was "Needs you") (ruling 33; U6-T, UNIFIED_SPEC 7.10).
    await app.until(`document.querySelector('.itm .stl .st')?.textContent === 'Waiting on you' && !!document.querySelector('.itm form textarea')`);
    await app.run(`(() => { const t = document.querySelector('.itm form textarea'); (t instanceof HTMLTextAreaElement ? Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, 'Both office ranges') : (t.value = 'Both office ranges')); t.dispatchEvent(new Event('input', { bubbles: true })); document.querySelector('.itm form .btn.pri').click(); })()`);
    await app.until(`document.querySelector('.itm .stl .st')?.textContent === 'Closed'`).catch(async (e) => {
      // What the panel shows instead, what was said, and where the hub has the task: whether the close was never taken,
      // or was and the panel does not show it.
      const page = await app.run(`({ hash: location.hash, panel: document.querySelector('.itm')?.innerText.slice(0, 300) ?? null, toasts: ${text(".u-toasts .u-toast-t")}, waiting: __pill.the().status.waiting, line: __pill.the().status.line })`).catch((x) => String(x));
      const mine = (i) => i.title === "Confirm the office address ranges";
      const hub = [rows(app.hub, "item").find(mine), closedItems(app.hub, project).find(mine)].map((i) => (i ? { state: i.state, holder: i.holder, rev: i.rev, proof: i.proof ?? null } : null));
      throw new Error(`${e.message}\n${JSON.stringify({ page, owed: hub[0], closed: hub[1] })}`);
    });
    assert.equal(rows(app.hub, "item").find((i) => i.title === "Confirm the office address ranges")?.state ?? "closed", "closed");
    assert.equal(await app.run(`[...document.querySelectorAll('.itm .tkfd')].find((f) => f.firstElementChild.textContent === 'Proof')?.lastElementChild.textContent`), "Both office ranges");
    await app.run(`[...document.querySelectorAll('.main nav.u-cr .u-cr-a')].find((a) => a.textContent.trim() === 'Companion app v1').click()`);
    await app.until(`document.querySelector('.main h1')?.textContent === 'Companion app v1'`);
    // A task waiting on another project's task: its own group, that project named before the task (read from the
    // waited task's row), and from the task beside the list it opens there.
    await app.run(`(async () => { for (const b of document.querySelectorAll('.main .gp .fw[aria-expanded=false], .main .wg .fold[aria-expanded=false]')) { b.click(); await new Promise((r) => setTimeout(r, 50)); } })()`);
    await app.until(`[...document.querySelectorAll('.main .wg .fold')].some((f) => f.textContent === 'On another project 1')`);
    const away = await app.run(`(() => { const r = [...document.querySelectorAll('.main .ar')].find((r) => r.textContent.includes('new sign-up')); return { label: r?.getAttribute('aria-label'), mark: r?.querySelector('.xpj')?.textContent, icon: !!r?.querySelector('.xpj svg') }; })()`);
    assert.deepEqual(away, { label: "Turn on the new sign-up for everyone. Waits on Launch post approved, in Harbor launch", mark: "Harbor launch, Launch post approved", icon: true });
    await app.run(`[...document.querySelectorAll('.main .ar')].find((r) => r.textContent.includes('new sign-up')).click()`);
    await app.until(`document.querySelector('.itm .xpl')?.getAttribute('aria-label') === 'Launch post approved, in Harbor launch. Open it there'`);
    await app.run(`document.querySelector('.itm .xpl').click()`);
    await app.until(`document.querySelector('.main .itm .itt')?.textContent === 'Launch post approved' && location.hash.includes(${JSON.stringify(rows(app.hub, "project").find((p) => p.name === "Harbor launch").id)})`);
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "outcome", id: ${JSON.stringify(rows(app.hub, "outcome").find((o) => o.title === "Companion app v1").id)} } })`);
    await app.until(`document.querySelector('.main h1')?.textContent === 'Companion app v1'`);

    step("search");
    // ⌘K opens search; typed words find tasks and threads in the device's copy; Enter opens the first.
    await app.run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true }))`);
    await app.until(`!!document.querySelector('.pal input')`);
    await app.run(`(() => { const i = document.querySelector('.pal input'); i.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'dashboard'); i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await app.until(`document.querySelectorAll('.pal .rr').length >= 3`);
    // A category's head is its name, its count and a chevron (S7): the name is read alone.
    const found = await app.run(`({ groups: [...document.querySelectorAll('.pal .rgl')].map((e) => (e.querySelector('.scg-n') ?? e).textContent), rows: [...document.querySelectorAll('.pal .rr .rn')].map((e) => e.firstChild.textContent) })`);
    // The four categories in the member's order, at first Discussions, Threads, Tasks, Outcomes; then Start, last.
    assert.deepEqual(found.groups.filter((n) => n === "Tasks" || n === "Outcomes"), ["Tasks", "Outcomes"], JSON.stringify(found));
    assert.ok(found.groups.some((n) => n === "Discussions" || n === "Threads"), JSON.stringify(found));
    assert.deepEqual(found.groups, [...["Discussions", "Threads", "Tasks", "Outcomes"].filter((n) => found.groups.includes(n)), "Start"], JSON.stringify(found));
    assert.ok(found.rows.includes("Client address in the dashboard"), JSON.stringify(found));
    assert.deepEqual(await app.run(bareControls), [], "a bare control in search");
    await app.run(`[...document.querySelectorAll('.pal .rr')].find((r) => r.textContent.includes('Client address in the dashboard')).click()`);
    await app.until(`!document.querySelector('.pal') && document.querySelector('#th-title')?.textContent === 'Client address in the dashboard'`);
    // A screen's name, or its start, puts the screen first under Go to: the project's, by the project's name, then Home's; Enter opens the first.
    // Inbox history is among them, as on every hub not told to leave it out (features-live.test.mjs).
    // The view is the Inbox (ruling 45): its name is what Search knows it by, "Waiting on you" being a thread's state word.
    await app.run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true }))`);
    await app.until(`!!document.querySelector('.pal input')`);
    await app.run(`(() => { const i = document.querySelector('.pal input'); i.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'inbox'); i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await app.until(`document.querySelector('.pal .rgl')?.textContent === 'Go to'`).catch(async (e) => {
      // What Search shows for "need" instead: each group's label and its first rows.
      const got = await app.run(`[...document.querySelectorAll('.pal .rg')].map((g) => [g.querySelector('.rgl')?.textContent ?? null, [...g.querySelectorAll('.rr .rn')].slice(0, 4).map((r) => r.textContent)])`);
      throw new Error(`${e.message}\n${JSON.stringify(got)} ${await app.run(`document.querySelector('.pal')?.innerText.slice(0, 400) ?? null`)}`);
    });
    const goto = await app.run(`[...document.querySelector('.pal .rg').querySelectorAll('.rr')].map((r) => [r.querySelector('.rn').textContent, r.querySelector('.rw')?.textContent ?? ''])`);
    assert.deepEqual(goto, [["Cobalt Inbox", ""], ["Inbox", ""], ["Cobalt Inbox history", ""], ["Inbox history", ""]], JSON.stringify(goto));
    await app.run(`document.querySelector('.pal input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))`);
    await app.until(`!document.querySelector('.pal') && location.hash.endsWith('/inbox')`);

    step("the queue");
    // The project's menu opens its queue: what runs now by place, then what is queued by what it waits for.
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "needs" } })`);
    await projectMenu(app, "Queue");
    await app.until(`document.querySelector('.main h1')?.textContent === 'Queue' && location.hash.endsWith('/queue')`);
    // Only the first queued group opens by itself, and the demo queues more than one: each queued group is opened
    // (once, as it comes) until the load test's entry shows in its own.
    await app.until(`(() => { for (const h of document.querySelectorAll('.main section:has(#q-qh) .qh[aria-expanded=false]')) h.click(); return [...document.querySelectorAll('.main .qe .one')].some((e) => e.textContent === 'Build queue load test'); })()`).catch(async (e) => {
      const load = rows(app.hub, "thread").filter((t) => t.title === "Build queue load test").map((t) => ({ state: t.state, model: t.model, harness: t.harness, place: t.place, turn: t.turn }));
      throw new Error(`${e.message}\n${JSON.stringify(load)}\n${await app.run(`document.querySelector('.main').innerText.slice(0, 1500)`)}`);
    });
    const queue = await app.run(`({ heads: [...document.querySelectorAll('.main .q-sec > h2')].map((h) => h.textContent), groups: [...document.querySelectorAll('.main .qh .qhn b')].map((b) => b.textContent) })`);
    assert.ok(queue.heads[0].startsWith("Running"), JSON.stringify(queue));
    assert.match(queue.heads[1], /^Queued\d+$/, JSON.stringify(queue));
    assert.ok(queue.groups.includes("Opus 5.5"), JSON.stringify(queue));
    assert.deepEqual(await app.run(bareControls), [], "a bare control in the queue");
    // A flat Unified UX ledger (Wave G): two open sections on the ground, never the old filled rounded .sec cards, each
    // an h2 over a hairline, their heads on the title's start edge.
    const flat = await app.run(`(() => {
      const secs = [...document.querySelectorAll('.main .q-sec')];
      const title = document.querySelector('.main .mh h1').getBoundingClientRect().left;
      return { boxed: document.querySelectorAll('.main .sec').length, secs: secs.map((s) => { const c = getComputedStyle(s), h = s.querySelector(':scope > h2'); return [c.backgroundColor, c.borderTopLeftRadius, c.paddingTop, h ? Math.round(h.getBoundingClientRect().left - title) : null, h ? getComputedStyle(h).borderBottomStyle : null]; }) };
    })()`);
    assert.equal(flat.boxed, 0, JSON.stringify(flat));
    assert.deepEqual(flat.secs, [["rgba(0, 0, 0, 0)", "0px", "0px", 0, "solid"], ["rgba(0, 0, 0, 0)", "0px", "0px", 0, "solid"]], JSON.stringify(flat));
    // A queued group folds and opens by its head; an entry opens in place to Run next and Take out of the queue.
    const QH = `document.querySelector('.main section:has(#q-qh) .qh')`;
    await app.run(`${QH}.getAttribute('aria-expanded') === 'true' || ${QH}.click()`);
    await app.until(`${QH}.getAttribute('aria-expanded') === 'true' && !!document.getElementById(${QH}.getAttribute('aria-controls'))`);
    await app.run(`${QH}.click()`);
    await app.until(`${QH}.getAttribute('aria-expanded') === 'false' && !document.getElementById(${QH}.getAttribute('aria-controls'))`);
    await app.run(`${QH}.click()`);
    await app.until(`${QH}.getAttribute('aria-expanded') === 'true'`);
    const QE = `document.querySelector('.main section:has(#q-qh) .qe .qeb')`;
    await app.run(`${QE}.click()`);
    const acts = await app.until(`(() => { const d = document.getElementById(${QE}.getAttribute('aria-controls')); return d && [...d.querySelectorAll('.qda button')].map((b) => b.textContent.trim()); })()`);
    assert.deepEqual(acts, ["Run next", "Take out of the queue"], JSON.stringify(acts));
    await app.run(`${QE}.click()`);
    await app.until(`${QE}.getAttribute('aria-expanded') === 'false'`);
    // A running entry says how long its turn has run, from the thread row's `running_since`.
    const ran = await app.until(`(() => { const r = [...document.querySelectorAll('.main .qe.rn .qa')].map((a) => a.textContent); return r.length && r; })()`);
    assert.ok(ran.every((t) => /^, for \d+ min$/.test(t)), JSON.stringify(ran));
    // Threads run on machines: this Mac runs them as a machine of its own, and the hub runs none. The locked glossary
    // names a place's kind Machine, Sandbox, VM or Hub, never Node.
    const at = await app.run(`[...document.querySelectorAll('.main .qh')].map((h) => [h.querySelector('.qhn b')?.textContent, h.querySelector('.qf')?.textContent.trim()]).filter(([n]) => n)`);
    assert.ok(at.some(([n, k]) => n === "This Mac" && k === "Machine") && !at.some(([, k]) => k === "Hub"), JSON.stringify(at));
    assert.equal(await app.run(`/\\bNode\\b/.test(document.querySelector('.main').innerText)`), false, "no Node in the queue");
    // Home's queue is its own; All projects shows every project's, each saying which.
    await app.run(`__pill.go({ project: null, screen: { kind: "queue" } })`);
    await app.until(`document.querySelector('.main h1')?.textContent === 'Queue' && !!document.querySelector('.main .mhs [role=switch]')`);
    await app.run(`document.querySelector('.main .mhs [role=switch]').click()`);
    // Read once at least two projects' running rows have come (they arrive one feed at a time).
    const everywhere = await app.until(`(() => { const r = [...document.querySelectorAll('.main .qe.rn .qr')].map((a) => a.textContent); return new Set(r).size >= 2 && r; })()`, 20_000);
    // Any project's thread may be the one running: each new project's own "Project setup" turn waits for This Mac's room
    // with the rest, Platform backlog's too. So the names are the hub's, never a list kept here.
    const projectNames = rows(app.hub, "project").map((p) => p.name);
    assert.ok(projectNames.length >= 2 && projectNames.every(Boolean) && projectNames.includes("Cobalt"), JSON.stringify(projectNames));
    const places = new Set([...projectNames, "Home"].map((name) => `, in ${name}`));
    assert.ok(everywhere.every((t) => places.has(t)), JSON.stringify({ everywhere, projectNames }));
    assert.ok(new Set(everywhere).size >= 2, JSON.stringify(everywhere));
    await app.run(`document.querySelector('.main .mhs [role=switch]').click()`);

    step("settings");
    // A project's settings, from its menu: one page in Settings (UNIFIED_SPEC 7.12, Projects; Settings 13), its two
    // shipped tabs its sections now.
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "needs" } })`);
    await projectMenu(app, "Settings");
    const PJP = `document.querySelector('.main .pjp')`;
    const pjAt = `#/settings/projects/${project}`;
    await app.until(`location.hash === ${JSON.stringify(pjAt)} && !!${PJP}?.querySelector('.pjb')`, 15_000);
    const pjHeads = await app.run(`[...${PJP}.querySelectorAll('section > h2')].map((h) => h.textContent.trim())`);
    assert.ok(pjHeads.includes("Project") && pjHeads.includes("Places for Cobalt"), JSON.stringify(pjHeads));
    assert.equal(await app.run(`document.querySelectorAll('.main .psn .mi').length`), 0, "no tabs: one page");
    assert.equal(await app.run(`${PJP}.querySelector('.pjb .pjv')?.textContent`), "Cobalt", "its name");
    assert.deepEqual(await app.run(bareControls), [], "a bare control in a project's settings");
    // Its icon: the icon chip opens the picker (the first letter, then the glyphs); a glyph is kept in the hub and drawn on the rail.
    const ICH = `document.querySelector('.main .pjp .ich')`;
    await app.run(`${ICH}.click()`);
    await app.until(`document.querySelectorAll('.pop.ik .ikc').length === 32`);
    // The first letter, the eight capsules, then the record's glyphs in its order, and Upload a picture after.
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.pop.ik .ikc')].map((b) => b.getAttribute('aria-label'))`).then((l) => [l[0], l[1], l[8], l[9], l[30], l[31]]), ["First letter", "Moss capsule", "Celadon capsule", "Anchor", "Calendar", "Upload a picture"]);
    // The demo gave Cobalt a picture: the picture's cell is the chosen one, and the rail draws the picture.
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.pop.ik .ikc[aria-pressed=true]')].map((b) => b.getAttribute('aria-label'))`), ["Upload a picture"]);
    assert.ok(await app.run(`(document.querySelector(".rail [aria-label^='Cobalt'] img.pic")?.getAttribute('src') ?? '').startsWith('data:image/png;base64,')`), "the seeded picture on the rail");
    assert.deepEqual(await app.run(bareControls), [], "a bare control in the icon picker");
    await app.run(`[...document.querySelectorAll('.pop.ik .ikc')].find((b) => b.getAttribute('aria-label') === 'Shield').click()`);
    await app.until(`document.querySelector(".rail [aria-label^='Cobalt'] use")?.getAttribute('href') === '#i-shield'`);
    assert.deepEqual(rows(app.hub, "project").find((p) => p.id === project).icon, { kind: "glyph", glyph: "shield" });
    // A choice closes the picker; the chip opens it again, the kept glyph chosen, and First letter clears it.
    await app.until(`!document.querySelector('.pop.ik:popover-open')`);
    await app.run(`${ICH}.click()`);
    await app.until(`document.querySelector('.pop.ik .ikc[aria-pressed=true]')?.getAttribute('aria-label') === 'Shield'`);
    await app.run(`document.querySelector('.pop.ik .ikc[aria-label="First letter"]').click()`);
    await app.until(`!document.querySelector(".rail [aria-label^='Cobalt'] use")`);
    assert.equal(rows(app.hub, "project").find((p) => p.id === project).icon ?? null, null);
    // A picture: handed to the hub, kept there, and drawn on the rail from what the hub sends back; Remove picture clears it.
    await app.until(`!document.querySelector('.pop.ik:popover-open')`);
    await app.run(`${ICH}.click()`);
    await app.until(`!!document.querySelector('.pop.ik input[type=file]')`);
    await app.run(`(() => {
      const png = Uint8Array.from(atob('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=='), (c) => c.charCodeAt(0));
      const dt = new DataTransfer();
      dt.items.add(new File([png], 'mark.png', { type: 'image/png' }));
      const input = document.querySelector('.pop.ik input[type=file]');
      input.files = dt.files;
      input.dispatchEvent(new Event('change', { bubbles: true }));
    })()`);
    await app.until(`(document.querySelector(".rail [aria-label^='Cobalt'] img.pic")?.getAttribute('src') ?? '').startsWith('data:image/png;base64,')`, 15_000);
    const pictured = rows(app.hub, "project").find((p) => p.id === project).icon;
    assert.equal(pictured?.kind, "picture", JSON.stringify(pictured));
    assert.match(pictured.at, /^sha256:/);
    await app.run(`(document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
    await app.run(`(location.hash = ${JSON.stringify(pjAt)}, true)`);
    await app.until(`!!document.querySelector(".main .pjp .ich img.pic")`, 15_000);
    await app.run(`${ICH}.click()`);
    await app.until(`[...document.querySelectorAll('.pop.ik .lk')].some((b) => b.textContent === 'Remove picture')`);
    await app.run(`[...document.querySelectorAll('.pop.ik .lk')].find((b) => b.textContent === 'Remove picture').click()`);
    await app.until(`!document.querySelector(".rail [aria-label^='Cobalt'] img")`);
    assert.equal(rows(app.hub, "project").find((p) => p.id === project).icon ?? null, null);
    await app.run(`(document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
    // Memory off asks first, in the Memory section's last row (the switch stays as it was): Keep on leaves it on.
    const MEM = `[...document.querySelectorAll('.main .pjp section')].find((s) => s.querySelector('h2')?.textContent.trim() === 'Memory')?.querySelector('[role=switch]')`;
    await app.until(`!!${MEM}`);
    await app.run(`${MEM}.click()`);
    await app.until(`(document.querySelector('.main .pjp .pjask #pj-ma')?.textContent ?? '').startsWith('Memory off')`, 15_000);
    await app.run(`[...document.querySelectorAll('.main .pjp .pjask button')].find((b) => b.textContent.trim() === 'Keep on').click()`);
    await app.until(`!document.querySelector('.main .pjp .pjask')`, 15_000);
    assert.equal(rows(app.hub, "project").find((p) => p.id === project).settings.memory.on, true);
    // The system's settings, from the sidebar's foot: Settings is a place, no window (UNIFIED_SPEC 7.12): its areas are
    // the sidebar's body, General's page beside them.
    await app.run(`document.querySelector('.sft .wsb').click()`);
    const usTitle = `document.querySelector('.us-page #us-t')?.textContent.trim()`;
    await app.until(`location.hash.startsWith('#/settings') && ${usTitle} === 'General'`, 15_000);
    assert.equal(await app.run(`!!document.querySelector('.dp, .sysw')`), false, "no window");
    const parts = await app.run(`[...document.querySelectorAll('.us-side .us-side-g[role=group] .us-side-row > span:not(.us-side-n)')].map((e) => e.textContent.trim())`);
    assert.deepEqual(parts, ["General", "Notifications", "Agents", "Models", "Skills", "Integrations", "Memory", "Vault", "Voice", "Places", "Isolated VMs", "Devices", "Updates"], JSON.stringify(parts));
    // The system's own work is Models' "Defaults": the default model and naming threads, no other job (7.12, Models).
    await app.run(`(location.hash = '#/settings/models', true)`);
    await app.until(`${usTitle} === 'Models'`, 15_000);
    const defaults = `[...document.querySelectorAll('.us-page section')].find((s) => s.querySelector('h2')?.textContent.trim() === 'Defaults')`;
    await app.until(`!!${defaults} && [...${defaults}.querySelectorAll('.u-row-n, .us-row-n, .owtb tbody th b')].some((n) => n.textContent.trim() === 'Naming threads')`, 15_000);
    const ownWork = await app.run(`[...document.querySelectorAll('.us-page')].map((p) => p.textContent).join(' ')`);
    for (const gone of ["Judging actions", "Decisions", "Cleaning up", "Voice transcription"]) assert.ok(!ownWork.includes(gone), `Models still shows ${gone}`);
    // Agents: Approvals and Auto-settle, for every project.
    const rowOf = (name) => `[...document.querySelectorAll('.us-page .us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === ${JSON.stringify(name)})`;
    await app.run(`(location.hash = '#/settings/agents', true)`);
    await app.until(`${usTitle} === 'Agents' && !!${rowOf("Approvals")} && !!${rowOf("Auto-settle")}`, 15_000);
    // Approvals: every harness accepts everything until the member says otherwise.
    const approvals = `${rowOf("Approvals")}.querySelector('select')`;
    assert.equal(await app.run(`${approvals}.value`), "nothing");
    assert.deepEqual(await app.run(`[...${approvals}.options].map((o) => o.textContent)`), ["Accept everything", "Ask when escalated", "Ask before commands", "Ask before everything"]);
    // Auto-settle: off until the member picks how long; a preset or a custom amount is stored in ms, Off clears it.
    const settleAfter = () => rows(app.hub, "workspace")[0]?.auto_settle_after_ms ?? null;
    const sysAs = `${rowOf("Auto-settle")}.querySelector('select')`;
    assert.equal(settleAfter(), null, "off by default");
    assert.equal(await app.run(`${sysAs}?.value`), "");
    assert.deepEqual(await app.run(`[...${sysAs}.options].map((o) => o.textContent)`), ["Off", "1 hour", "6 hours", "12 hours", "24 hours", "3 days", "7 days", "Custom"]);
    const pickSettle = (v) => app.run(`(() => { const s = ${sysAs}; s.value = ${JSON.stringify(v)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    await pickSettle("21600000");
    await settle(() => settleAfter() === 21_600_000);
    assert.equal(settleAfter(), 21_600_000, "6 hours stored");
    // Custom is the sheet "Auto-settle" (an amount and its unit, then Save): what is changed in it sends nothing.
    const wsRev = () => rows(app.hub, "workspace")[0]?.rev;
    const revBefore = wsRev();
    const SHEET = `[...document.querySelectorAll('.u-sheet')].find((s) => s.querySelector('.u-sheet-h')?.textContent.includes('Auto-settle'))`;
    const amt = `${SHEET}?.querySelector('input.us-step-n')`;
    const unitSel = `${SHEET}?.querySelector('select')`;
    const saveBtn = `[...(${SHEET}?.querySelectorAll('.u-sheet-f button') ?? [])].find((b) => b.textContent.trim() === 'Save')`;
    const setAmount = (n) => app.run(`(() => { const i = ${amt}; i.value = ${JSON.stringify(String(n))}; i.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    const setUnit = (u) => app.run(`(() => { const s = ${unitSel}; s.value = ${JSON.stringify(u)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    await pickSettle("custom");
    await app.until(`!!${amt} && !!${saveBtn}`);
    await setUnit("minutes");
    await app.until(`${unitSel}.value === 'minutes'`);
    await setAmount(90);
    await app.until(`${amt}.value === '90'`);
    await new Promise((r) => setTimeout(r, 800));
    assert.equal(settleAfter(), 21_600_000, "a draft sends nothing");
    assert.equal(wsRev(), revBefore, "no command while the sheet is edited");
    // An amount past its bounds is said, not sent (the count takes whole numbers only, so a fraction is no longer typed).
    await setUnit("days");
    await setAmount(999);
    await app.until(`${amt}.value === '999'`);
    await app.run(`${saveBtn}.click()`);
    await app.until(`(${SHEET}?.querySelector('[role=alert]')?.textContent ?? '') === 'From 1 minute to 365 days'`);
    assert.equal(wsRev(), revBefore, "an amount out of bounds is not sent");
    // Save sends the sheet's amount: 90 minutes.
    await setUnit("minutes");
    await setAmount(90);
    await app.until(`${unitSel}.value === 'minutes' && ${amt}.value === '90'`);
    await app.run(`${saveBtn}.click()`);
    await settle(() => settleAfter() === 90 * 60_000);
    assert.equal(settleAfter(), 90 * 60_000, "a custom 90 minutes stored on Save");
    await app.until(`!${SHEET} && ${sysAs}.value === '5400000'`);
    // Custom again: 2 days, kept only once saved.
    await pickSettle("custom");
    await app.until(`!!${amt} && !!${saveBtn}`);
    await setUnit("days");
    await setAmount(2);
    await app.until(`${unitSel}.value === 'days' && ${amt}.value === '2'`);
    assert.equal(settleAfter(), 90 * 60_000, "still the saved value before Save");
    await app.run(`${saveBtn}.click()`);
    await settle(() => settleAfter() === 2 * 86_400_000);
    assert.equal(settleAfter(), 2 * 86_400_000, "2 days stored on Save");
    await app.until(`!${SHEET}`);
    await pickSettle("");
    await settle(() => settleAfter() === null);
    assert.equal(settleAfter(), null, "Off clears it");
    await app.until(`${sysAs}.value === ''`);
    // General: Workspace (your name, the time zone), then This device (Appearance); no rules budget, no workspace name, no
    // model of the system's own, and what is Agents' is there alone.
    await app.run(`(location.hash = '#/settings/general', true)`);
    await app.until(`${usTitle} === 'General' && !!${rowOf("Time zone")}`, 15_000);
    const sysNames = await app.run(`[...document.querySelectorAll('.us-page .us-rows > li .us-row-n')].map((n) => n.textContent.trim())`);
    assert.ok(sysNames.includes("Time zone") && sysNames.includes("Appearance"), JSON.stringify(sysNames));
    for (const gone of ["Approvals", "Auto-settle", "New work starts on", "Name", "Rules budget", "Decisions", "Judging actions", "Cleaning up", "Voice transcription"]) assert.ok(!sysNames.includes(gone), `General still shows ${gone}`);
    assert.ok(!(await app.run(`!!document.querySelector(".us-page [aria-label^='Decision model']")`)), "no decision model in General");
    // The workspace's time zone offers this device's zone first, then Auto-detect (System), then the one it is on. It shows the zone that
    // applies (the workspace's UTC); picking Auto-detect stores `auto`, the hub machine's zone.
    const wsZone = () => rows(app.hub, "workspace")[0]?.timezone ?? "";
    const tzRow = `${rowOf("Time zone")}?.querySelector('button.us-row')`;
    const ZONES = `document.querySelector('[role=dialog] [role=radiogroup][aria-label="Time zone"]')`;
    const zone = (name) => `[...(${ZONES}?.querySelectorAll('[role=radio]') ?? [])].find((r) => r.querySelector('.us-row-n')?.textContent.trim() === ${JSON.stringify(name)})`;
    assert.equal(wsZone(), "UTC", "the demo workspace is on UTC");
    await app.until(`${tzRow}?.querySelector('.us-row-v')?.textContent === 'UTC' && !${tzRow}.disabled`, 15_000);
    await app.send("Emulation.setTimezoneOverride", { timezoneId: "Asia/Dubai" });
    // The device's zone is read as the page draws: drawn again on the new one.
    await app.run(`[...document.querySelectorAll('.us-side .us-side-row')].find((b) => b.querySelector('span')?.textContent.trim() === 'Notifications').click()`);
    await app.until(`${usTitle} === 'Notifications'`, 10_000);
    await app.run(`[...document.querySelectorAll('.us-side .us-side-row')].find((b) => b.querySelector('span')?.textContent.trim() === 'General').click()`);
    await app.until(`${usTitle} === 'General' && !!${tzRow} && !${tzRow}.disabled`, 15_000);
    await app.run(`${tzRow}.click()`);
    await app.until(`!!${ZONES}?.querySelector('[role=radio]')`);
    assert.deepEqual(await app.run(`[...${ZONES}.querySelectorAll('[role=radio]')].slice(0, 2).map((r) => ['.us-row-n', '.us-row-tag', '.us-row-s', '.us-row-o'].map((c) => r.querySelector(c)?.textContent.trim() ?? null))`), [["Dubai", "This device", "United Arab Emirates", "GMT+4"], ["Auto-detect (System)", null, "Follows this hub", "UTC"]], "this device's zone, then Auto-detect");
    assert.equal(await app.run(`[...${ZONES}.querySelectorAll('[role=radio]')].findIndex((r) => r.getAttribute('aria-checked') === 'true')`), 2, "then the chosen one, in sight");
    assert.equal(await app.run(`${ZONES}.closest('.u-sheet-b')?.scrollTop ?? 0`), 0, "opened at its top");
    assert.equal(await app.run(`[...${ZONES}.querySelectorAll('[role=radio] .us-row-n')].filter((n) => n.textContent.startsWith('Dubai')).length`), 1, "this device's zone once");
    // Found by what a person types: a country, an abbreviation, an offset, an id.
    const zoneSearch = `document.querySelector('[role=dialog] .u-search input')`;
    const enter = `${zoneSearch}.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))`;
    for (const typed of ["UAE", "United Arab Emirates", "GST", "GMT+4", "UTC+4", "+4", "Asia/Dubai"]) {
      await app.run(`(() => { const i = ${zoneSearch}; i.value = ${JSON.stringify(typed)}; i.dispatchEvent(new InputEvent('input', { bubbles: true })); })()`);
      await app.until(`${ZONES}.querySelectorAll('[role=radio]').length < 60 && !!${zone("Dubai")}`, 5_000);
    }
    await app.run(`(() => { const i = ${zoneSearch}; i.value = ''; i.dispatchEvent(new InputEvent('input', { bubbles: true })); })()`);
    await app.until(`!!${zone("Auto-detect (System)")}`);
    // Enter with nothing typed, or only spaces, chooses nothing: the sheet stays, and this device's zone is not written.
    await app.run(enter);
    await app.run(`(() => { const i = ${zoneSearch}; i.value = '  '; i.dispatchEvent(new InputEvent('input', { bubbles: true })); })()`);
    await app.run(enter);
    await new Promise((r) => setTimeout(r, 500));
    assert.ok(await app.run(`!!${ZONES}`), "Enter on an empty search leaves the sheet open");
    assert.equal(wsZone(), "UTC", "opening the picker, or Enter on an empty search, writes nothing");
    await app.run(`${zone("Auto-detect (System)")}.click()`);
    await settle(() => wsZone() === "auto");
    assert.equal(wsZone(), "auto", "Auto-detect stores auto");
    await app.until(`!${ZONES} && ${tzRow}?.querySelector('.us-row-v')?.textContent === 'Auto-detect (System)'`);
    // Back to UTC by typing it: Enter picks the zone named so, before every one found by its offset (UTC+4).
    await app.run(`${tzRow}.click()`);
    await app.until(`!!${zone("UTC")}`);
    await app.run(`(() => { const i = ${zoneSearch}; i.value = 'utc'; i.dispatchEvent(new InputEvent('input', { bubbles: true })); })()`);
    await app.until(`${ZONES}.querySelector('[role=radio] .us-row-n')?.textContent.trim() === 'UTC'`);
    await app.run(enter);
    await settle(() => wsZone() === "UTC");
    assert.equal(wsZone(), "UTC", "Enter picks the first found");
    await app.send("Emulation.setTimezoneOverride", { timezoneId: "" });
    await app.until(`${tzRow}?.querySelector('.us-row-v')?.textContent === 'UTC'`);
    assert.ok(!(await app.run(`/\\(default\\)/.test(document.querySelector('.us-page').textContent)`)), "no (default) label in General");
    assert.deepEqual(await app.run(bareControls), [], "a bare control in General");
    // Every area opens, and none says Held by, Default, Ink, Paper or Program, or draws a mid-dot.
    for (const area of parts) {
      await app.run(`[...document.querySelectorAll('.us-side .us-side-row')].find((b) => b.querySelector('span')?.textContent.trim() === ${JSON.stringify(area)}).click()`);
      await app.until(`${usTitle} === ${JSON.stringify(area)}`, 10_000);
      await new Promise((r) => setTimeout(r, 150));
      const words = await app.run(`document.querySelector('.us-page').textContent`);
      for (const bad of [/Held by/, /\(default\)/i, /\bInk\b/, /\bPaper\b/, /\bProgram\b/, /·/]) assert.ok(!bad.test(words), `${area}: ${bad}`);
    }
    // Settings' search (the list's head): finds a line on another area's page and opens that page at it.
    const ssIn = `document.querySelector('.us-side .u-search input')`;
    await app.run(`(() => { const i = ${ssIn}; i.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'time zone'); i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await app.until(`[...document.querySelectorAll('.us-side .us-side-row')].some((b) => b.textContent.includes('Time zone'))`);
    await app.run(`[...document.querySelectorAll('.us-side .us-side-row')].find((b) => b.textContent.includes('Time zone')).click()`);
    await app.until(`${usTitle} === 'General' && !!document.querySelector('.us-page [data-found]')`);
    // The line found shows in the page's own column, and only that column scrolled: never the app's frame.
    const jump = await app.run(`(() => {
      const r = document.querySelector('.us-page [data-found]').getBoundingClientRect();
      return { inView: r.top >= 0 && r.bottom <= innerHeight, app: document.querySelector('.scr.app').scrollTop, name: document.querySelector('.us-page [data-found] .us-row-n')?.textContent.trim() };
    })()`);
    assert.deepEqual(jump, { inView: true, app: 0, name: "Time zone" }, `the search jump left its line out of view or moved the window: ${JSON.stringify(jump)}`);
    // Appearance: Light and Dark, kept on this device.
    const look = (name) => `([...${rowOf("Appearance")}.querySelectorAll('.u-seg > button')].find((b) => b.textContent.trim() === ${JSON.stringify(name)}).click(), true)`;
    await app.run(look("Light"));
    await app.until(`document.documentElement.dataset.mode === 'paper' && document.querySelector('.scr').dataset.mode === 'paper'`);
    await app.run(look("Dark"));
    await app.until(`document.documentElement.dataset.mode === 'ink'`);
    // An older tab's name still opens where it is now: Channels is the Assistant's Channels (7.12, Ways in).
    await app.run(`__pill.openSystem("Channels")`);
    await app.until(`location.hash.startsWith('#/assistant/lines')`);

    step("roles: Refine with Hive and Discuss with Hive open a new discussion carrying the brief");
    /** Types into the composer and sends, as the member does. */
    const sendWords = (words) => `(() => { const t = document.querySelector('#msg'); (t instanceof HTMLTextAreaElement ? Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, ${JSON.stringify(words)}) : (t.value = ${JSON.stringify(words)})); t.dispatchEvent(new Event('input', { bubbles: true })); (document.querySelector('.comp:not([data-parked] *) .snd-start') ?? document.querySelector('.comp:not([data-parked] *) .snd')).click(); return true; })()`;
    // A role's Refine with Hive: the new discussion's card names it and what it is now; nothing is sent until Send.
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "settings", part: "Roles" } })`);
    await app.until(`!!document.querySelector('.main.rlp [aria-label="More for Tester"]')`);
    assert.ok(!(await app.run(`[...document.querySelectorAll('.main button')].some((b) => b.textContent.trim() === 'Ask Hive')`)), "no Ask Hive left");
    // The member's own: the demo's agents go on starting helpers of theirs meanwhile.
    const made = () => rows(app.hub, "thread").filter((t) => t.origin?.kind === "member").map((t) => t.id).sort();
    const madeBefore = made();
    await app.run(`document.querySelector('.main.rlp [aria-label="More for Tester"]').click()`);
    await app.until(`[...document.querySelectorAll('[data-slot=menu-content] .mi')].some((m) => m.textContent.trim() === 'Refine with Hive')`);
    await app.run(`[...document.querySelectorAll('[data-slot=menu-content] .mi')].find((m) => m.textContent.trim() === 'Refine with Hive').click()`);
    await app.until(`location.hash.endsWith('/new') && document.querySelector('.brc .brk')?.textContent === 'Refine role' && document.querySelector('.brc h2')?.textContent === 'Tester'`);
    assert.ok(await app.run(`[...document.querySelectorAll('.brc dt')].some((d) => d.textContent === 'Responsibility')`), "the role as it is now");
    assert.match(await app.run(`document.querySelector('.brc .bre').textContent`), /Refine the role Tester in this project/);
    assert.equal(await app.run(`document.querySelector('.brc .brn')?.textContent`), "Not sent");
    // The brief sits folded at the head of the composer, its field left empty for the member's own words.
    assert.ok(await app.run(`!!document.querySelector('.cmp .brc') || !!document.querySelector('.brc + * .comp, .brc ~ .comp')`), "the brief at the head of the composer");
    assert.equal(await app.run(`document.querySelector('.brc .brt').getAttribute('aria-expanded')`), "false", "folded");
    assert.equal(await app.run(`document.querySelector('#msg').value`), "", "the field is the member's own");
    await app.run(`document.querySelector('.brc .brt').click()`);
    await app.until(`document.querySelector('.brc .brt').getAttribute('aria-expanded') === 'true' && document.querySelector('.brc .bre').getClientRects().length > 0`);
    await app.run(`document.querySelector('.brc .brt').click()`);
    await app.until(`document.querySelector('.brc .brt').getAttribute('aria-expanded') === 'false'`);
    assert.equal(await app.run(`document.querySelector('.comp:not([data-parked] *) .snd-start')?.textContent.trim()`), "Start");
    assert.deepEqual(await app.run(internals(".brc")), [], "an id or a command's name in the brief");
    assert.deepEqual(made(), madeBefore, "nothing made before Send");
    await app.run(sendWords("Have it flag flaky tests too."));
    await app.until(`location.hash.includes('/t/')`, 15_000);
    // The composer goes to the thread at once; the hub has it once its create is answered.
    assert.ok(await settle(() => rows(app.hub, "thread").some((t) => t.title === "Refine the Tester role")), "the discussion made");
    const refine = rows(app.hub, "thread").find((t) => t.title === "Refine the Tester role");
    assert.ok(refine && refine.project === project, JSON.stringify(refine));
    // The member's words first; the brief folded under them.
    await app.until(`!!document.querySelector('.th')?.textContent.includes('flag flaky tests') && document.querySelector('.th .me details.brs summary')?.textContent === 'Refine role, Tester'`, 15_000);
    assert.deepEqual(await app.run(internals(".th .me .brs")), [], "an id or a command's name in the folded brief");
    // A later message that happens to begin "Brief: " is the member's words as written, never folded: given to the
    // turn, or queued behind it while Hive is still on the first.
    // Queued when a turn runs (Send would steer that turn, not write a message of the member's), else sent.
    await app.run(`(() => { const t = document.querySelector('#msg'); (t instanceof HTMLTextAreaElement ? Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, ${JSON.stringify("Brief: not one of the app's\n\nBrief: just words.")}) : (t.value = ${JSON.stringify("Brief: not one of the app's\n\nBrief: just words.")})); t.dispatchEvent(new Event('input', { bubbles: true })); const q = [...document.querySelectorAll('.comp:not([data-parked] *) .sendc .btn')].find((b) => b.textContent.trim() === 'Queue'); (q ?? document.querySelector('.comp:not([data-parked] *) .snd')).click(); return true; })()`);
    await app.until(`[...document.querySelectorAll('.th .me, .qs .qt')].some((m) => m.textContent.includes("not one of the app's"))`, 45_000);
    assert.equal(await app.run(`document.querySelectorAll('.th .me details.brs').length`), 1, "only the first message folds a brief");
    // Discuss with Hive: no form in the page, a new discussion with the New role brief.
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "settings", part: "Roles" } })`);
    await app.until(`[...document.querySelectorAll('.main button')].some((b) => b.textContent.trim() === 'Discuss with Hive')`);
    await app.run(`[...document.querySelectorAll('.main button')].find((b) => b.textContent.trim() === 'Discuss with Hive').click()`);
    await app.until(`location.hash.endsWith('/new') && document.querySelector('.brc .brk')?.textContent === 'New role'`);
    assert.equal(await app.run(`document.querySelector('#msg').placeholder`), "Add extra instructions, or press Start", "a carried brief: the field adds to it, never asks its own question");
    // Removed, the brief is gone and the composer is a plain new discussion again.
    await app.run(`document.querySelector('.brc [aria-label="Remove the brief"]').click()`);
    await app.until(`!document.querySelector('.brc')`);
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "settings", part: "Roles" } })`);
    await app.until(`[...document.querySelectorAll('.main button')].some((b) => b.textContent.trim() === 'Discuss with Hive')`);
    await app.run(`[...document.querySelectorAll('.main button')].find((b) => b.textContent.trim() === 'Discuss with Hive').click()`);
    await app.until(`document.querySelector('.brc .brk')?.textContent === 'New role'`);
    await app.run(sendWords("A reviewer for every payments change."));
    await app.until(`location.hash.includes('/t/')`, 15_000);
    assert.ok(await settle(() => rows(app.hub, "thread").some((t) => t.title === "Design a new role" && t.project === project)), "the new role's discussion made");
    await app.until(`!!document.querySelector('.th')?.textContent.includes('reviewer for every payments change')`, 15_000);
    // An older address of the project's settings lands on its page in Settings.
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "settings", part: "Places" } })`);
    await app.until(`location.hash === ${JSON.stringify(`#/settings/projects/${project}`)}`);
    // Search, from the project (Settings itself belongs to no project, 7.12), goes to Settings: the project's own page
    // there, then Home's (`#/settings`); no window.
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "needs" } })`);
    await app.run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true }))`);
    await app.until(`!!document.querySelector('.pal input')`);
    await app.run(`(() => { const i = document.querySelector('.pal input'); i.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'sett'); i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    // The start of a word: "sett" finds the Action Open Settings, listed above Go to, never Settle idle threads (a bulk
    // command needs one of its keywords whole, search/commands.ts); Enter on it opens the project's own page. Go to
    // never lists that page again under it: Home's Settings alone, led by a house. Go to found by its label.
    await app.until(`[...document.querySelectorAll('.pal .rr.pa .rn')].map((r) => r.textContent).join() === 'Open Settings'`);
    const goToGroup = `[...document.querySelectorAll('.pal .rg')].find((g) => g.querySelector('.rgl')?.textContent === 'Go to')`;
    await app.until(`!!${goToGroup}`);
    assert.deepEqual(await app.run(`[...${goToGroup}.querySelectorAll('.rr')].map((r) => [r.querySelector('.rn').textContent, r.querySelector('.rw')?.textContent ?? '', r.querySelector('svg use')?.getAttribute('href') ?? ''])`), [["Settings", "", "#i-home"]]);
    await app.run(`document.querySelector('.pal input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))`);
    await app.until(`!document.querySelector('.pal') && location.hash === ${JSON.stringify(`#/settings/projects/${project}`)}`);

    step("health");
    // The mark at the foot opens the hub's health: each harness and each place, a fault in its own words.
    await app.run(`document.querySelector('.sft .hm').click()`);
    await app.until(`!!document.querySelector('.hp .hs')`);
    const health = await app.run(`({ sections: [...document.querySelectorAll('.hp .hs > h3')].map((h) => h.textContent), places: [...document.querySelectorAll('.hp .hs[aria-label=Machines] .hl')].map((li) => ({ name: li.querySelector('.n')?.textContent, status: li.querySelector('.v')?.textContent, bad: li.classList.contains('bad') })), mark: document.querySelector('.sft .hm').getAttribute('aria-label') })`);
    assert.ok(health.sections.includes("Machines"), JSON.stringify(health));
    const placeNames = health.places.map((p) => p.name);
    assert.equal(new Set(placeNames).size, placeNames.length, `duplicate places: ${JSON.stringify(health)}`);
    assert.deepEqual(health.places.find((p) => p.name === "Studio server"), { name: "Studio server", status: "Up", bad: false }, JSON.stringify(health));
    assert.deepEqual(health.places.filter((p) => p.bad).map((p) => p.name), ["Home server"], JSON.stringify(health));
    assert.equal(health.mark, "Health: Home server offline", JSON.stringify(health));
    await app.run(`(document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
    await app.until(`!document.querySelector('.hp .hs')`);

    step("every popup on top, whole and readable");
    // Each menu, popover, picker, sheet and dialog, opened at 1440 and at 390: inside the window, on top at its corners
    // and centre, its words 4.5:1 against what is behind them, in the top layer or the window's own frame.
    const escape = `(document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`;
    const opened = async (name, open, sel) => {
      if (typeof open === "function") await open();
      else await app.run(open);
      await app.until(`!!document.querySelector(${JSON.stringify(sel)})`, 5_000).catch(() => null);
      await new Promise((r) => setTimeout(r, 250));
      // A sheet springs up from the foot (ui-sdk animates it): judged once it has come to rest.
      await comeToRest(app, sel);
      const wrong = await app.run(surface(sel));
      if (wrong.length) console.log(`popup ${name}: ${JSON.stringify(await app.run(`(() => { const e = document.querySelector(${JSON.stringify(sel)}); if (!e) return null; const r = e.getBoundingClientRect(); return { rect: [r.top, r.bottom].map(Math.round), driver: e.dataset.driver ?? null, presentation: e.dataset.presentation ?? null, style: e.getAttribute('style'), rows: getComputedStyle(e).getPropertyValue('--u-mp-rows'), height: Math.round(r.height), vh: innerHeight }; })()`))}`);
      await app.run(escape);
      await new Promise((r) => setTimeout(r, 200));
      return wrong.length ? [`${name}: ${wrong.join("; ")}`] : [];
    };
    const thread0 = app.world.threads[4] ?? thread;
    const outside = rows(app.hub, "thread").find((t) => t.title === "Weekend plans" && !t.project)?.id;
    assert.ok(outside, "the thread outside any project");
    const wrong = [];
    for (const [width, height] of [[1440, 900], [390, 844]]) {
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: width <= 600 });
      await new Promise((r) => setTimeout(r, 400));
      const at = (w) => w.map((x) => `${width}: ${x}`);
      await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "none" } })`);
      await app.until(`!!document.querySelector('.pj [data-slot=menu-trigger]')`);
      wrong.push(...at(await opened("project menu", `document.querySelector('.pj [data-slot=menu-trigger]').click()`, "[data-slot=menu-content]:popover-open")));
      // Health: the sidebar foot's mark at desktop width; on the phone there is no foot, and Health is More's (its
      // sheet's Health row, opened in the same sheet).
      if (width > 600) wrong.push(...at(await opened("health", `document.querySelector('.sft .hm').click()`, ".hp:popover-open")));
      else
        wrong.push(...at(await opened("health", async () => {
          await app.until(`!!document.querySelector('.u-dock-b[data-tab=more]')`, 5_000);
          await app.run(`document.querySelector('.u-dock-b[data-tab=more]').click()`);
          await app.until(`!!document.querySelector('.u-more .u-more-health')`, 5_000);
          await app.run(`document.querySelector('.u-more .u-more-health').click()`);
        }, ".u-sheet-in:has(.u-more-hp)")));
      // The icon picker opens from the project's settings (its menu has no Icon).
      await app.run(`(location.hash = ${JSON.stringify(pjAt)}, true)`);
      await app.until(`!!document.querySelector('.main .pjp .ich')`, 15_000);
      wrong.push(...at(await opened("icon picker", `document.querySelector('.main .pjp .ich').click()`, ".pop.ik:popover-open")));
      await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "thread", id: ${JSON.stringify(thread0)} } })`);
      await app.until(`!!document.querySelector('.th #msg') && !!document.querySelector('.th [data-slot=menu-trigger]')`);
      // In a project you always talk to the hive: its threads have no model to pick, only a place when there are several.
      assert.equal(await app.run(`!!document.querySelector('.th .comp .u-mp-chip')`), false, `${width}: a model picker in a project thread`);
      await app.until(`!!document.querySelector('.th .comp .plc')`);
      await openComposer(app);
      wrong.push(...at(await opened("place picker", `document.querySelector('.th .comp .plc').click()`, ".pkp.plp:popover-open")));
      assert.equal(await app.run(`!!document.querySelector('.th .comp .u-mp-chip')`), false, `${width}: a model picker in a project thread`);
      wrong.push(...at(await opened("thread menu", `document.querySelector('.th [data-slot=menu-trigger]').click()`, "[data-slot=menu-content]:popover-open")));
      wrong.push(...at(await opened("search", `window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true }))`, width <= 600 ? ".srp" : ".pal")));
      // A thread outside any project picks its own.
      await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${JSON.stringify(outside)} } })`);
      await app.until(`!!document.querySelector('.th .comp .u-mp-chip')`);
      await openComposer(app);
      // The model picker: a popover on the desktop, a sheet on the phone (spec 5.4).
      wrong.push(...at(await opened("model picker", `document.querySelector('.th .comp .u-mp-chip').click()`, ".u-mp")));
      // Settings is a place, no window (UNIFIED_SPEC 7.12): the default model's row is on Models, in "Defaults".
      await app.run(`(location.hash = '#/settings/models', true)`);
      await app.until(`document.querySelector('.us-page #us-t')?.textContent.trim() === 'Models'`, 10_000);
      const DM = `document.querySelector('.us-page .u-mp-chip[aria-label^="Default model"]')`;
      await app.until(`!!${DM}`, 5_000).catch(() => null);
      // A page, not a popup: it grows with what it holds and scrolls in its pane, so only its name need be in the window,
      // readable and on top; the popups it opens (the default model's picker, below) are checked as popups.
      wrong.push(...at(await app.run(surface(".us-page #us-t")).then((w) => (w.length ? [`settings: ${w.join("; ")}`] : []))));
      if (await app.run(`!!${DM}`)) {
        // The default model's picker, opened as a person would.
        await app.run(`${DM}.scrollIntoView({ block: "center" })`);
        await new Promise((r) => setTimeout(r, 200));
        await app.run(`${DM}.click()`);
        await app.until(`!!document.querySelector('.u-mp')`, 5_000).catch(() => null);
        // A sheet springs up from the foot on a phone (ui-sdk's motion): judged once it has come to rest, as `opened` does.
        const path = await comeToRest(app, ".u-mp");
        const w = await app.run(surface(".u-mp"));
        if (w.length) {
          wrong.push(`${width}: default model: ${w.join("; ")}`);
          console.log(`popup default model: ${JSON.stringify(path)} ${await app.run(`(() => { const e = document.querySelector('.u-mp'); return e ? JSON.stringify({ driver: e.dataset.driver ?? null, style: e.getAttribute('style') }) : null; })()`)}`);
        }
        await app.run(escape);
      } else wrong.push(`${width}: no Default model on Models`);
      await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    }
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
    assert.deepEqual(wrong, [], "a popup hidden, cut or unreadable");

    step("queued message sent");
    // The ask answered, the queued message goes, and a new turn answers it.
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "thread", id: ${JSON.stringify(thread)} } })`);
    // The answers to its asks wake it too (each told in a turn of its own), so the message may already sit above the
    // turns the stream draws: sent is then the hub's word, its queue empty and its last turn done.
    const sentByHub = () => {
      const t = rows(app.hub, "thread").find((r) => r.id === thread);
      return t && t.state !== "running" && !(t.queued ?? []).some((q) => (q.text ?? "").includes("mobile gateway")) && t.last_turn?.how === "completed";
    };
    try {
      const end = Date.now() + 20_000;
      let shown = false;
      while (Date.now() < end) {
        shown = await app.run(`[...document.querySelectorAll('.th .me')].some(m => m.textContent.includes('mobile gateway'))`);
        if (shown || sentByHub()) break;
        await new Promise((r) => setTimeout(r, 200));
      }
      if (!shown && !sentByHub()) throw new Error("not in time: the queued message sent");
    } catch (e) {
      const t = rows(app.hub, "thread").find((r) => r.id === thread);
      console.log("the thread at the timeout:", JSON.stringify({ state: t?.state, turn: t?.turn, queued: t?.queued, last: t?.last_turn }), JSON.stringify(rows(app.hub, "thread").map((r) => [r.title, r.state])));
      console.log("the queue:", JSON.stringify(rows(app.hub, "queue_entry")).slice(0, 800));
      throw e;
    }
    await app.until(`!document.querySelector('.th .qs')`, 10_000);

    step("the composer's model picker: outside a project only");
    // A new thread in a project is a discussion with the hive: no picker. One outside any project picks its model.
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "new" } })`);
    await app.until(`document.querySelector('#nt-t')?.textContent === 'New discussion' && !!document.querySelector('.fresh #msg')`);
    assert.equal(await app.run(`!!document.querySelector('.fresh .comp .u-mp-chip')`), false, "a model picker in a project's new-thread composer");
    assert.equal(await app.run(`!!document.querySelector('.fresh .comp .plc')`), true, "no place to pick in a project's new-thread composer");
    await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
    await app.until(`document.querySelector('#nt-t')?.textContent === 'New thread' && !!document.querySelector('.fresh .comp .u-mp-chip')`);

    step("a helper's lineage");
    // A thread started from another names it as its parent; the header walks the chain back up, the first first,
    // each a way there. A thread with no parent has none.
    const start = (args) => {
      const out = cmd(app.hub, "thread.create", args);
      const id = madeId(out);
      assert.ok(id, JSON.stringify(out));
      return id;
    };
    const trip = start({ title: "Plan the Lisbon trip" });
    const flights = start({ title: "Find the flights", parent: { thread: trip, as: "helper" } });
    const fares = start({ title: "Compare the fares", parent: { thread: flights, as: "helper" } });
    // The way up is the Lineage's "Started by" (U2-B, UNIFIED_SPEC 7.2: the head holds Lineage and More; the crumbs
    // "Started from" are gone): the chain as rows, the first first and the nearest last, each a link there, then this
    // thread's own row. Opened at its address (`…/lineage`), the panel on the desktop and its own screen on a phone.
    const BY = `[...document.querySelectorAll('.lnb-sec')].find((x) => x.querySelector('.lnb-h')?.textContent.trim() === 'Started by')`;
    const crumbs = `(() => { const s = ${BY}; return s ? [...s.querySelectorAll('.lnl:not(.lnl-own) .lnr .lnr-1')].map((e) => e.textContent.trim()) : []; })()`;
    const upLink = (name) => `[...(${BY}?.querySelectorAll('.lnl:not(.lnl-own) a.lnr-b') ?? [])].find((a) => a.querySelector('.lnr-1')?.textContent.trim() === ${JSON.stringify(name)})`;
    const lineageOf = (p, id) => app.run(`__pill.go({ project: ${JSON.stringify(p)}, screen: { kind: "thread", id: ${JSON.stringify(id)}, lineage: true } })`);
    await lineageOf(null, fares);
    await app.until(`document.querySelector('#th-title')?.textContent === 'Compare the fares' && (${crumbs}).length === 2`, 15_000);
    assert.deepEqual(await app.run(crumbs), ["Plan the Lisbon trip", "Find the flights"]);
    // Then the thread's own row, where the member is: never pressed.
    assert.equal(await app.run(`${BY}.querySelector('.lnl-own .lnr-b[aria-current=location] .lnr-1')?.textContent.trim()`), "Compare the fares");
    assert.equal(await app.run(`${BY}.querySelectorAll('.lnl:not(.lnl-own) a.lnr-b[href]').length`), 2, "each step up a link there");
    assert.deepEqual(await app.run(bareControls), [], "a bare control in the lineage");
    // An ancestor renamed while its helper is open: its row follows.
    cmd(app.hub, "thread.rename", { thread: flights, title: "Find cheaper flights" });
    await app.until(`JSON.stringify(${crumbs}) === ${JSON.stringify(JSON.stringify(["Plan the Lisbon trip", "Find cheaper flights"]))}`, 10_000);
    // Each row's tap area its own, at 1440 and at 390: none meets another, and each is on top across its whole height.
    const crumbHits = `(() => {
      const els = [...(${BY}?.querySelectorAll('.lnl a.lnr-b, .lnl .lnr-b[aria-current]') ?? [])];
      const rs = els.map((e) => e.getBoundingClientRect());
      const bad = [];
      rs.forEach((a, i) => rs.forEach((b, j) => {
        if (i < j && a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom) bad.push(i + " meets " + j);
      }));
      els.forEach((e, i) => {
        const r = rs[i];
        const x = r.left + r.width / 2;
        for (const y of [r.top + 1, r.top + r.height / 2, r.bottom - 1]) {
          const hit = document.elementFromPoint(x, y);
          if (!e.contains(hit)) bad.push(i + " at " + Math.round(y) + " is " + (hit ? hit.tagName + "." + hit.className : "nothing"));
        }
        if (r.height < (innerWidth <= 600 ? 40 : 28)) bad.push(i + " only " + r.height + "px tall");
      });
      return bad;
    })()`;
    for (const [width, height] of [[1440, 900], [390, 844]]) {
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: width <= 600 });
      await new Promise((r) => setTimeout(r, 400));
      await lineageOf(null, fares);
      await app.until(`(${crumbs}).length === 2`);
      await app.run(`${BY}.scrollIntoView({ block: 'center' })`);
      assert.deepEqual(await app.run(crumbHits), [], `${width}: the lineage rows' tap areas`);
    }
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
    await lineageOf(null, fares);
    await app.until(`!!${upLink("Plan the Lisbon trip")}`);
    await app.run(`${upLink("Plan the Lisbon trip")}.click()`);
    await app.until(`document.querySelector('#th-title')?.textContent === 'Plan the Lisbon trip' && location.hash.includes(${JSON.stringify(trip)})`);
    await lineageOf(null, trip);
    await app.until(`document.querySelector('#th-title')?.textContent === 'Plan the Lisbon trip' && !!document.querySelector('.lnb')`);
    assert.equal(await app.run(`!!${BY}`), false, "a thread with no parent has no way up");
    // In a project, a helper's way up names the hive's discussion by its title.
    const asked = start({ project, title: "Roll out the gateway fix", parent: { thread, as: "helper" } });
    // Opened (from a thread outside any project) before the copy may hold it: no model picker is drawn, even for a moment.
    await app.run(`(() => {
      window.__flash = false;
      const model = (n) => n.nodeType === 1 && (n.matches('.u-mp-chip') || !!n.querySelector('.u-mp-chip'));
      window.__flashWatch = new MutationObserver((ms) => {
        for (const m of ms) for (const n of m.addedNodes) if (model(n) && n.isConnected && n.closest('.th')) window.__flash = true;
      });
      window.__flashWatch.observe(document.body, { subtree: true, childList: true });
    })()`);
    await lineageOf(project, asked);
    await app.until(`(${crumbs}).length === 1`, 15_000);
    await new Promise((r) => setTimeout(r, 300));
    assert.equal(await app.run(`(window.__flashWatch.disconnect(), window.__flash)`), false, "a model picker flashed in a project's helper");
    assert.deepEqual(await app.run(crumbs), ["Client address in the dashboard"]);
    assert.equal(await app.run(`!!document.querySelector('.th .comp .u-mp-chip')`), false, "a model picker in a project's helper");
    // A step up opens its thread in that thread's own project, wherever the helper was opened from.
    await lineageOf(null, asked);
    await app.until(`!location.hash.includes('/p/') && (${crumbs}).length === 1`, 15_000);
    await app.run(`${upLink("Client address in the dashboard")}.click()`);
    await app.until(`location.hash === ${JSON.stringify(`#/p/${encodeURIComponent(project)}/t/${encodeURIComponent(thread)}`)}`);
    // A helper of a helper: the whole way up, the first first.
    const deeper = start({ project, title: "Check the eu-west load balancer", parent: { thread: asked, as: "helper" } });
    await lineageOf(project, deeper);
    await app.until(`document.querySelector('#th-title')?.textContent === 'Check the eu-west load balancer' && (${crumbs}).length === 2`, 15_000);
    assert.deepEqual(await app.run(crumbs), ["Client address in the dashboard", "Roll out the gateway fix"]);
    await app.run(`${upLink("Client address in the dashboard")}.click()`);
    await app.until(`document.querySelector('#th-title')?.textContent === 'Client address in the dashboard'`);
  } finally {
    await app.close();
  }
});

/** Sets a field's words as typing would, so Solid's input handler sees them. */
const typeInto = (sel, value) => `(() => {
  const t = ${sel};
  t.focus();
  (t instanceof HTMLTextAreaElement ? Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, ${JSON.stringify(value)}) : (t.value = ${JSON.stringify(value)}));
  t.dispatchEvent(new Event('input', { bubbles: true }));
  return true;
})()`;
/** The project's words in its menu, the items it holds (the menu's content is in the top layer, never inside `.pj`). */
const PJ_ITEMS = `[...document.querySelectorAll('[data-slot=menu-content]:popover-open .mi')].map((m) => m.textContent.trim())`;
/** Opens the project's menu (its "..." beside the name) and, with `words`, presses that item. */
async function projectMenu(app, words) {
  await app.until(`!!document.querySelector('.pj [data-slot=menu-trigger]')`);
  await app.run(`document.querySelector('.pj [data-slot=menu-trigger]').click()`);
  const items = await app.until(`(() => { const l = ${PJ_ITEMS}; return l.length > 0 && l; })()`);
  if (!words) return items;
  const find = `[...document.querySelectorAll('[data-slot=menu-content]:popover-open .mi')].find((m) => m.textContent.trim() === ${JSON.stringify(words)})`;
  await app.until(`!!${find}`);
  await app.run(`${find}.click()`);
  return items;
}
/** A tool in the thread head's More (U2-B, 7.2: the head holds Lineage and More), by its words. */
async function headMore(app, words) {
  await app.run(`document.querySelector('.th .thh [aria-label=More]').click()`);
  const find = `[...document.querySelectorAll('[data-slot=menu-content]:popover-open .mi')].find((m) => m.textContent.trim() === ${JSON.stringify(words)})`;
  await app.until(`!!${find}`);
  await app.run(`${find}.click()`);
  await app.until(`!document.querySelector('[data-slot=menu-content]:popover-open')`);
}

const waitFor = async (what, check, ms = 10_000) => {
  const end = Date.now() + ms;
  for (;;) {
    const v = check();
    if (v) return v;
    if (Date.now() > end) throw new Error(`not in time: ${what}`);
    await new Promise((r) => setTimeout(r, 100));
  }
};

test("Files: every machine's files from the rail, one folder at a time, a file beside the rows or in a sheet", async (t) => {
  const app = await openApp({ signal: t.signal });
  const J = JSON.stringify;
  try {
    await app.until(`document.querySelectorAll('.rail button').length >= 5`);
    const project = app.world.projects[0];

    step("files: no project's menu holds them; the rail opens them");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    // The project's menu is in the top layer, not inside `.pj`: read while it is open.
    const items = await projectMenu(app);
    assert.ok(items.includes("Settings"), J(items));
    assert.equal(items.includes("Files"), false, `no Files in a project's menu: ${J(items)}`);
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.until(`!document.querySelector('[data-slot=menu-content]:popover-open')`);
    await app.run(`document.querySelector('.rail button[aria-label="Files"]').click()`);
    await app.until(`document.querySelector('.main h1')?.textContent === 'Files' && location.hash.startsWith('#/files')`);
    assert.equal(await app.run(`document.querySelector('.rail button[aria-label="Files"]').getAttribute('aria-current')`), "page");
    assert.equal(await app.run(`document.querySelector('.rail .hmi[aria-label="Home"]').getAttribute('aria-current')`), null);
    // A project's older address, typed while Files is open: the same screen, outside the project, the address written over.
    await app.run(`(location.hash = ${J(`#/p/${project}/files`)}, true)`);
    await app.until(`location.hash.startsWith('#/files') && !location.hash.includes('/p/') && document.querySelector('.main h1')?.textContent === 'Files'`);

    step("files: the machines, one offline");
    // The root (UNIFIED_SPEC 7.6): with more than one machine, its picker; an offline one says so where its places would be.
    const MACHINE = `document.querySelector('.main .fx-root .fx-machine select')`;
    const nodes = rows(app.hub, "node").filter((n) => !n.revoked);
    const studio = nodes.find((n) => n.name === "Studio server");
    const homeNode = nodes.find((n) => n.name === "Home server");
    assert.ok(studio && homeNode, "the demo's two machines");
    await app.until(`!!${MACHINE} && [...${MACHINE}.options].some((o) => o.textContent === 'Home server, offline') && [...${MACHINE}.options].some((o) => o.textContent === 'Studio server')`, 20_000);
    const pickMachine = (id) => app.run(`(() => { const s = ${MACHINE}; s.value = ${J(id)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    await pickMachine(homeNode.id);
    await app.until(`document.querySelector('.main .fx-root .u-empty h2')?.textContent === 'Home server is offline'`, 15_000);
    // Another machine, picked in the same place, opens its own.
    await pickMachine(studio.id);
    await app.until(`!document.querySelector('.main .fx-root .u-empty') && !!document.querySelector('.main .fx-root #fx-locs-h')`, 20_000).catch(async (e) => {
      const state = `JSON.stringify({ hash: location.hash, root: document.querySelector('.main .fx-root')?.innerText.slice(0, 400) ?? null })`;
      throw new Error(`${e.message}\n${await app.run(state)}`);
    });

    step("files: a project's folder, sorted");
    // A project's folders are the root's "Projects" (7.6): each row named by its folder, its project and path under it.
    const projRow = (end) => `[...document.querySelectorAll('.main .fx-root ul[aria-label="Project folders"] .u-row')].find((b) => (b.getAttribute('aria-label') ?? '').endsWith(${J(end)}))`;
    const names = `[...document.querySelectorAll('.main .fx-t tbody .fx-n')].map((b) => b.textContent.trim())`;
    const row = (name) => `[...document.querySelectorAll('.main .fx-t tbody tr')].find((r) => r.querySelector('.fx-n').textContent.trim() === ${J(name)})`;
    // A row clicked once it is there: one drawn again as a read lands is found again, never clicked while gone.
    const clickRow = (name) => app.until(`(() => { const r = ${row(name)}; if (!r) return false; r.querySelector('.fx-n').click(); return true; })()`, 15_000);
    const crumbNow = `document.querySelector('.main .fx-path .u-cr-leaf [aria-current]')?.textContent`;
    const crumb = (name) => `[...document.querySelectorAll('.main .fx-path a.u-cr-a')].find((b) => b.textContent.trim() === ${J(name)})`;
    await app.until(`!!${projRow("/Film")} && !!${projRow("/Brand assets")}`, 20_000);
    const filmRow = await app.run(`(() => { const r = ${projRow("/Film")}; return { name: r.querySelector('.u-row-n')?.textContent.trim(), project: r.querySelector('.fx-where-n')?.textContent.trim(), label: r.getAttribute('aria-label') }; })()`);
    assert.equal(filmRow.name, "Film", "named by its folder");
    assert.equal(filmRow.project, "Cobalt", "its project on the second line");
    assert.ok(filmRow.label.startsWith("Cobalt: "), `its project said first: ${filmRow.label}`);
    await app.run(`${projRow("/Film")}.click()`);
    await app.until(`${crumbNow} === 'Film' && !!${row("Poster.svg")}`, 20_000);
    // (Lamp holds what the demo's lamp turn made: files-open.test.mjs.)
    assert.deepEqual(await app.until(`(() => { const f = ${names}; return f.length === 5 && f; })()`, 20_000), ["Lamp", "Stills", "Budget.csv", "Poster.svg", "Shot list.txt"]);
    const FILM = await app.run(`location.hash`);
    assert.match(FILM, /^#\/files\/[^/]+\/.+Film$/);
    assert.ok(/\d (B|KB)$/.test(await app.run(`${row("Shot list.txt")}.querySelector('.fx-sz').textContent.trim()`)), "a file's size");
    assert.equal(await app.run(`${row("Stills")}.querySelector('.fx-sz').textContent`), "", "no size for a folder");
    // The filter shows from twelve entries (7.6): five have none.
    assert.equal(await app.run(`!!document.querySelector('.main .fx-find')`), false, "no filter for five entries");
    await app.run(`document.querySelector('.main .fx-t thead .fx-sz button').click()`);
    assert.equal(await app.run(`document.querySelector('.main .fx-t thead .fx-sz').getAttribute('aria-sort')`), "descending");
    assert.equal(await app.run(`document.querySelector('.main .fx-t thead th:first-child').getAttribute('aria-sort')`), "none");
    assert.deepEqual((await app.run(names)).slice(0, 2), ["Lamp", "Stills"], "folders first, whatever the sort");
    await app.run(`document.querySelector('.main .fx-t thead th:first-child button').click()`);
    assert.equal(await app.run(`document.querySelector('.main .fx-t thead th:first-child').getAttribute('aria-sort')`), "ascending");

    step("files: a file beside the rows: Download, Copy path, and closed back to its row");
    await app.run(`(() => {
      window.__dl = [];
      window.__click = HTMLAnchorElement.prototype.click;
      HTMLAnchorElement.prototype.click = function () { if (this.download) window.__dl.push(this.download); else window.__click.call(this); };
      window.__copied = null;
      navigator.clipboard.writeText = async (t) => { window.__copied = t; };
      return true;
    })()`);
    // The reader's pane is the Deliverable Surface (DELIVERABLES_UNIFIED_SPEC 11.3): the panel's bar with "Close file", More
    // with Copy path and Download (never Open in Files), the file drawn by its kind's adapter.
    const PV = ".main .fx-split .fx-read section.dlv[data-context=files]";
    await clickRow("Shot list.txt");
    await app.until(`document.querySelector(${J(`${PV} .dlv-title`)})?.textContent === 'Shot list.txt'`, 15_000);
    const codeLines = `[...(document.querySelector(${J(`${PV} .pz-c diffs-container`)})?.shadowRoot?.querySelectorAll('[data-line]') ?? [])]`;
    const shotList = await app.until(`${codeLines}.map((l) => l.textContent).join('\\n')`, 15_000);
    assert.ok(shotList.startsWith("HARBOR, FILM CUT 3"), shotList);
    assert.equal(await app.run(`${row("Shot list.txt")}.hasAttribute('data-selected')`), true);
    assert.equal(await app.run(`${row("Shot list.txt")}.querySelector('.fx-n').getAttribute('aria-current')`), "true");
    const more = async (scope) => {
      await app.run(`document.querySelector(${J(`${scope} [aria-label=More]`)}).click()`);
      return app.until(`(() => { const l = [...document.querySelectorAll('.dlv-menu .mi')].filter((m) => m.checkVisibility()).map((m) => m.textContent.trim()); return l.length > 0 && l; })()`, 10_000);
    };
    const pick = (words) => app.run(`[...document.querySelectorAll('.dlv-menu .mi')].find((m) => m.checkVisibility() && m.textContent.trim() === ${J(words)}).click()`);
    const readerMenu = await more(PV);
    assert.ok(readerMenu.includes("Copy path") && readerMenu.includes("Download"), J(readerMenu));
    assert.equal(readerMenu.includes("Open in Files"), false, "never Open in Files from Files");
    await pick("Download");
    await app.until(`window.__dl.includes('Shot list.txt')`, 15_000);
    await more(PV);
    await pick("Copy path");
    await app.until(`(window.__copied ?? '').endsWith('/Film/Shot list.txt')`);
    assert.deepEqual(await app.run(bareControls), [], "a bare control in Files");
    // Pressed as a pointer presses it: the focus on Close file first (a script's click alone leaves it wherever it was,
    // such as the sidebar's row, which Files takes as the member's and never pulls back).
    await app.run(`(() => { const b = document.querySelector(${J(`${PV} [aria-label="Close file"]`)}); b.focus(); b.click(); return true; })()`);
    await app.until(`!document.querySelector('.main .fx-read section.dlv') && document.activeElement?.textContent.trim() === 'Shot list.txt'`, 15_000).catch(async (e) => {
      throw new Error(`${e.message}\n${await app.run(`JSON.stringify({ pv: !!document.querySelector('.main .fx-read section.dlv'), active: document.activeElement?.tagName + '.' + document.activeElement?.className + ':' + (document.activeElement?.textContent ?? '').trim().slice(0, 40) })`)}`);
    });

    step("files: another folder closes the file; a crumb goes back up");
    await clickRow("Poster.svg");
    await app.until(`(() => { const i = document.querySelector('.main .fx-read section.dlv img.dla-img'); return !!i && i.naturalWidth > 0; })()`, 15_000);
    await clickRow("Stills");
    await app.until(`${crumbNow} === 'Stills' && ${names}.includes('Notes.txt')`, 20_000);
    assert.equal(await app.run(`!!document.querySelector('.main .fx-read section.dlv')`), false, "another folder: the file shown closes");
    // No Back on the desktop (7.6, ruling 32): the path's crumbs go up.
    await app.run(`${crumb("Film")}.click()`);
    await app.until(`${crumbNow} === 'Film' && ${names}.length === 5`, 20_000);

    step("files: a folder a page at a time: Show more reads the next page");
    await app.run(`(() => { const p = __pill.the(); window.__files = p.files; p.files = (a) => window.__files.call(p, a.what === 'folder' && /Film$/.test(a.path) ? { ...a, limit: 2 } : a); return true; })()`);
    try {
      // Read again, two names at a time: its first page need not hold Poster.svg. (The filter that once left nothing of
      // a page is shown from twelve entries only, 7.6, so a two-name page has none.)
      await clickRow("Stills");
      await app.until(`${crumbNow} === 'Stills'`, 20_000);
      await app.run(`${crumb("Film")}.click()`);
      await app.until(`${crumbNow} === 'Film' && ${names}.length === 2 && !!document.querySelector('.main .fx-more')`, 20_000);
      // Each Show more reads the next page; one the hub was slow with is asked again (it stays, with its word).
      for (let i = 0; i < 8 && (await app.run(`!!document.querySelector('.main .fx-more')`)); i++) {
        const had = await app.run(`${names}.length`);
        await app.until(`(() => { const b = document.querySelector('.main .fx-more'); if (!b || b.disabled) return false; b.click(); return true; })()`, 15_000);
        await app.until(`${names}.length > ${had} || !document.querySelector('.main .fx-more') || !!document.querySelector('.main .fx-moree')`, 30_000);
      }
      await app.until(`${names}.length === 5 && !document.querySelector('.main .fx-more')`, 15_000).catch(async (e) => {
        throw new Error(`${e.message}\n${await app.run(`JSON.stringify({ names: ${names}, more: !!document.querySelector('.main .fx-more'), said: document.querySelector('.main .fx-moree')?.textContent ?? null })`)}`);
      });
    } finally {
      await app.run(`(__pill.the().files = window.__files, true)`);
    }

    step("files: on a phone, a file opens Full screen, and Start thread leaves nothing inert behind");
    // The phone is a pushed stack (7.6, 11.3): a file is the surface's Full screen, its folder in its trail, More (Copy
    // path, Download, and "Start thread": with nothing waiting there is no foot, #38561): a new thread's composer with
    // the file's brief, Not sent, its draft left as it was (no words typed), and no thread made until Start.
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    try {
      const phoneRow = (name) => `[...document.querySelectorAll('.main .fx-rows li .fx-n')].find((b) => b.querySelector('.u-row-n')?.textContent.trim() === ${J(name)})`;
      await app.until(`!!document.querySelector('.main .u-bar .u-cr-it[data-parent]>.u-cr-a') && !!${phoneRow("Shot list.txt")}`, 15_000);
      const FP = "section.dlv[data-placement=mobile][data-context=files]";
      await app.run(`${phoneRow("Shot list.txt")}.click()`);
      await app.until(`document.querySelector(${J(`${FP} .dlv-title`)})?.textContent === 'Shot list.txt'`, 15_000);
      assert.equal(await app.run(`document.querySelector(${J(`${FP} .dlv-bar .dlv-close`)})?.getAttribute("aria-label")`), "Close file");
      const sheetLines = `[...(document.querySelector(${J(`${FP} .pz-c diffs-container`)})?.shadowRoot?.querySelectorAll('[data-line]') ?? [])]`;
      await app.until(`${sheetLines}.map((l) => l.textContent).join('\\n').startsWith('HARBOR, FILM CUT 3')`, 15_000);
      assert.equal(await app.run(`!!document.querySelector('.main .fx-read')`), false, "its own page, not beside the rows");
      await app.run(`(window.__copied = null, true)`);
      const phoneItems = await more(FP);
      assert.ok(phoneItems.includes("Copy path") && phoneItems.includes("Download") && phoneItems.includes("Start thread"), J(phoneItems));
      await pick("Copy path");
      await app.until(`(window.__copied ?? '').endsWith('/Film/Shot list.txt')`);
      // No foot with nothing waiting: Start thread is More's.
      assert.equal(await app.run(`!!document.querySelector(${J(`${FP} .dlv-foot`)})`), false, "no foot with nothing waiting");
      const fileThreads = () => rows(app.hub, "thread").filter((t) => t.title === "Shot list.txt").length;
      const threadsBefore = fileThreads();
      await more(FP);
      await pick("Start thread");
      await app.until(`location.hash === '#/new' && !document.querySelector('section.dlv[data-context=files]')`, 15_000);
      // The shared surface's park (always inert, out of sight) and a toast on its way out are no screen left behind.
      // (The toasts' own stack is let go of a frame or so after the sheet that covered it.)
      const inert = `[...document.querySelectorAll('[inert]')].filter((e) => !e.matches('.dlv-park, .u-toast-item')).map((e) => e.tagName + '.' + e.className)`;
      await app.until(`!${inert}.length`, 5_000).catch(() => {});
      assert.deepEqual(await app.run(inert), [], "nothing left inert");
      await app.until(`document.querySelector('.brc .brk')?.textContent === 'File' && document.querySelector('.brc h2')?.textContent === 'Shot list.txt' && document.querySelector('.brc .brn')?.textContent === 'Not sent'`, 15_000);
      const fileBrief = await app.run(`__pill.briefs.get()`);
      assert.equal(fileBrief.instruction, 'Read "Shot list.txt" on Studio server, then do what I ask.', JSON.stringify(fileBrief));
      assert.match(fileBrief.context, /^- Path: .*Film\/Shot list\.txt$/m, "the path goes with Start, unseen");
      assert.doesNotMatch(await app.run(`localStorage.getItem('pill:draft:new:home') ?? ''`), /Shot list/, "no words typed: nothing written into the draft");
      await new Promise((r) => setTimeout(r, 800));
      assert.equal(fileThreads(), threadsBefore, "nothing made before Start");
    } finally {
      await app.run(`(localStorage.removeItem('pill:draft:new:home'), HTMLAnchorElement.prototype.click = window.__click ?? HTMLAnchorElement.prototype.click, true)`);
      await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
    }
  } finally {
    await app.close();
  }
});

test("drafts edited and split, an ask discussed, threads settled and snoozed", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const project = app.world.projects[0];
    const card = (title) => `[...document.querySelectorAll('.main article.ask, .th article.ask')].find((a) => a.querySelector('h3 span')?.textContent === ${JSON.stringify(title)})`;
    const fields = (title) => `[...(${card(title)}?.querySelectorAll('textarea.dri') ?? [])]`;
    // In Focus, Needs you opens an ask on its own screen; the card with its draft editor is the one in its thread.
    const openAsk = async (title) => {
      const asked = await waitFor(`the ask ${title}`, () => rows(app.hub, "ask").find((a) => a.title === title && a.state === "open"));
      const thread = rows(app.hub, "thread").find((t) => t.id === asked.thread);
      await app.run(`__pill.go({ project: ${JSON.stringify(thread?.project ?? null)}, screen: { kind: "thread", id: ${JSON.stringify(asked.thread)} } })`);
      await app.until(`(() => { const c = ${card(title)}; if (c) c.scrollIntoView({ block: 'center' }); return !!c; })()`, 20_000).catch(async (e) => {
        const seen = await app.run(`({ hash: location.hash, title: document.querySelector('#th-title')?.textContent ?? null, asks: [...document.querySelectorAll('article.ask')].map((a) => (a.querySelector('h3')?.textContent ?? '').trim().slice(0, 60)), thAsk: !!document.querySelector('.th .th-ask'), wait: document.querySelector('.th .th-wait')?.textContent ?? null })`);
        throw new Error(`${e.message}\n${JSON.stringify({ ask: asked.id, state: asked.state, thread: thread?.title ?? null, seen })}`);
      });
    };
    const MORGAN = "Answer Morgan on the API change";
    const ORIGINAL = "The v2 endpoint keeps the old fields until March. The new duration field is duration_ms.";

    step("a draft, edited where it is shown");
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "needs" } })`);
    await openAsk(MORGAN);
    await app.until(`!!${card(MORGAN)}?.querySelector('.drp.dri')`);
    assert.equal(await app.run(`${card(MORGAN)}.querySelector('.drp.dri').textContent.trim()`), ORIGINAL, "the preview shows the formatted draft as raised");
    await app.run(`[...${card(MORGAN)}.querySelectorAll('.drb .lk')].find((b) => b.textContent.trim() === 'Edit').click()`);
    await app.until(`(${fields(MORGAN)}).length === 1`);
    assert.equal(await app.run(`(${fields(MORGAN)})[0].value`), ORIGINAL, "the field holds the draft as raised");
    assert.equal(await app.run(`!!${card(MORGAN)}.querySelector('p.dr')`), false, "the draft is a field, not a paragraph");
    // Several lines in one message: Enter is a new line, not a send.
    await app.run(typeInto(`(${fields(MORGAN)})[0]`, "Hi Morgan,\nThe v2 endpoint keeps the old fields until March.\nThe new duration field is duration_ms."));
    const enter = await app.run(`(() => { const e = new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }); (${fields(MORGAN)})[0].dispatchEvent(e); return e.defaultPrevented; })()`);
    assert.equal(enter, false, "Enter is kept for a new line");
    // Split at the caret: after "Hi Morgan," the rest is the second message.
    await app.run(`(() => { const t = (${fields(MORGAN)})[0]; t.focus(); t.setSelectionRange(10, 10); [...${card(MORGAN)}.querySelectorAll('.drb .lk')].find((b) => b.textContent.trim() === 'Split').click(); })()`);
    await app.until(`(${fields(MORGAN)}).length === 2`);
    assert.deepEqual(await app.run(`(${fields(MORGAN)}).map((t) => t.value)`), ["Hi Morgan,", "The v2 endpoint keeps the old fields until March.\nThe new duration field is duration_ms."]);
    assert.deepEqual(await app.run(`(${fields(MORGAN)}).map((t) => t.getAttribute('aria-label'))`), ["Message 1 of 2", "Message 2 of 2"]);
    // Moved, and moved back.
    await app.run(`${card(MORGAN)}.querySelector('[aria-label="Move message 2 up"]').click()`);
    await app.until(`(${fields(MORGAN)})[0].value.startsWith('The v2')`);
    await app.run(`${card(MORGAN)}.querySelector('[aria-label="Move message 1 down"]').click()`);
    await app.until(`(${fields(MORGAN)})[0].value === 'Hi Morgan,'`);
    // A third, merged back into the second.
    await app.run(`(() => { const t = (${fields(MORGAN)})[1]; t.focus(); t.setSelectionRange(t.value.length, t.value.length); [...${card(MORGAN)}.querySelectorAll('.drb .lk')].find((b) => b.textContent.trim() === 'Split').click(); })()`);
    await app.until(`(${fields(MORGAN)}).length === 3`);
    await app.run(typeInto(`(${fields(MORGAN)})[2]`, "Thanks"));
    await app.run(`${card(MORGAN)}.querySelector('[aria-label="Merge message 3 into message 2"]').click()`);
    await app.until(`(${fields(MORGAN)}).length === 2`);
    assert.equal(await app.run(`(${fields(MORGAN)})[1].value`), "The v2 endpoint keeps the old fields until March.\nThe new duration field is duration_ms.\n\nThanks");
    await app.run(typeInto(`(${fields(MORGAN)})[1]`, "The v2 endpoint keeps the old fields until March.\nThe new duration field is duration_ms."));
    assert.deepEqual(await app.run(bareControls), [], "a bare control in the draft editor");
    // Send: what was edited is what the hub holds, and the yes is to exactly that.
    await app.run(`[...${card(MORGAN)}.querySelectorAll('.acts .btn')].find((b) => b.textContent.trim() === 'Send').click()`);
    const sent = await waitFor("the edited draft answered", () => rows(app.hub, "ask").find((a) => a.title === MORGAN && a.parts[0].answer));
    assert.equal(sent.parts[0].answer.value.kind, "yes");
    assert.equal(sent.parts[0].spec.text, "Hi Morgan,\n\nThe v2 endpoint keeps the old fields until March.\nThe new duration field is duration_ms.");
    assert.deepEqual(sent.parts[0].spec.messages, ["Hi Morgan,", "The v2 endpoint keeps the old fields until March.\nThe new duration field is duration_ms."]);

    step("a large draft, read in full on its own screen and edited there");
    const morgan = rows(app.hub, "thread").find((t) => t.project === project && t.title === "Morgan Patel")?.id;
    assert.ok(morgan, "Morgan's thread");
    const LARGE = "Tell Dana the launch date";
    const raisedLarge = cmd(app.hub, "ask.raise", {
      thread: morgan,
      title: LARGE,
      attachments: [{ kind: "link", at: "https://example.com/launch", title: "Launch plan" }],
      parts: [{ kind: "draft", recipient: "Dana Reyes", text: "The launch is on the 4th." }],
    });
    assert.ok(rows(app.hub, "ask").some((a) => a.title === LARGE && a.state === "open"), JSON.stringify(raisedLarge).slice(0, 600));
    await openAsk(LARGE);
    await app.until(`!!${card(LARGE)}?.querySelector('.rdl .lk')`);
    await app.run(`${card(LARGE)}.querySelector('.rdl .lk').click()`);
    await app.until(`!!document.querySelector('.main.akv .drp.dri')`);
    await app.run(`[...document.querySelectorAll('.main.akv .drb .lk')].find((b) => b.textContent.trim() === 'Edit').click()`);
    await app.until(`!!document.querySelector('.main.akv textarea.dri')`);
    await app.run(typeInto(`document.querySelector('.main.akv textarea.dri')`, "Hi Dana,\nthe launch moved to the 5th."));
    await app.run(`[...document.querySelectorAll('.main.akv .akb .btn')].find((b) => b.textContent.trim() === 'Send').click()`);
    const large = await waitFor("the large draft answered", () => rows(app.hub, "ask").find((a) => a.title === LARGE && a.parts[0].answer));
    assert.equal(large.parts[0].spec.text, "Hi Dana,\nthe launch moved to the 5th.");
    assert.equal(large.parts[0].spec.messages, undefined, "one message keeps no list");

    step("an ask has no Discuss; a discussion once started from one still draws it");
    const FEE = "Is a nightly rebuild enough?";
    const feeAsk = rows(app.hub, "ask").find((a) => a.title === FEE);
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "needs" } })`);
    await openAsk(FEE);
    // In its own thread the card has no Open thread; Copy ID stands in its head.
    await app.until(`!!${card(FEE)}?.querySelector('.ask-copy')`);
    assert.equal(await app.run(`[...${card(FEE)}.querySelectorAll('button')].some((b) => b.textContent.trim() === 'Discuss')`), false, "no Discuss on its card");
    // As an older app sent it: the thread keeps the ask, and its first message the ask's words after the member's.
    const created = cmd(app.hub, "thread.create", { project, title: FEE, ask: feeAsk.id });
    const talk = madeId(created);
    assert.ok(talk, JSON.stringify(created).slice(0, 600));
    const sentTalk = cmd(app.hub, "thread.send", { thread: talk, text: `Would a rebuild on merge cost much more?\n\nAbout the ask “${FEE}” (${feeAsk.id}):\n- ${FEE}` });
    assert.ok(!/"ok":false/.test(JSON.stringify(sentTalk)), JSON.stringify(sentTalk).slice(0, 600));
    assert.equal(rows(app.hub, "thread").find((t) => t.id === talk)?.ask, feeAsk.id, "thread persists attached ask id");
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "thread", id: ${JSON.stringify(talk)} } })`);
    await app.until(`document.querySelector('#th-title')?.textContent === ${JSON.stringify(FEE)}`);
    await app.until(`document.querySelector('.th .th-ask article.ask h3 span')?.textContent === ${JSON.stringify(FEE)}`, 15_000);
    const said = await app.until(`(() => { const m = [...document.querySelectorAll('.th .me')].map((e) => e.textContent).join(' '); return m.includes('Would a rebuild on merge cost much more?') && m; })()`, 15_000);
    assert.ok(!said.includes(feeAsk.id) && !said.includes("About the ask"), `the ask's words should be stripped from .me bubble: ${said}`);

    step("settle a discussion: its row, its header, and dragged");
    const listed = text(".col section[aria-label=Discussions] .row .one");
    const id = (title) => rows(app.hub, "thread").find((t) => t.project === project && t.title === title)?.id;
    const state = (tid) => rows(app.hub, "thread").find((t) => t.id === tid);
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "none" } })`);
    // Which discussions are shown first goes by their turns' timing: two of those shown, whichever they are, but never
    // one at work (the demo's busy ones, demo/seed.mjs `BUSY`, or one running now) nor one already stopped: settling
    // ends a running turn, and a stopped thread's word is Stopped before Settled (ruling 33, `headWord`), so the
    // header would never read Settled.
    const atRest = (title, t) => !!t && !BUSY.includes(title) && t.state !== "running" && t.state !== "queued" && !t.turn && t.last_turn?.how !== "interrupted";
    await app.until(`(() => { const l = (${listed}).filter((t) => !/^(Show \\d+ more|Show less)$/.test(t)); return l.length >= 3 && l; })()`);
    // Each tick reads the hub's rows once for every title listed, and a timeout reports that latest look.
    let calm = [];
    let seen = [];
    for (const end = Date.now() + 20_000; calm.length < 2; await new Promise((r) => setTimeout(r, 200))) {
      const shown = (await app.run(`(${listed}).filter((t) => !/^(Show \\d+ more|Show less)$/.test(t))`));
      const all = rows(app.hub, "thread");
      seen = shown.map((title) => [title, all.find((r) => r.project === project && r.title === title)]);
      calm = seen.filter(([title, t]) => atRest(title, t)).map(([title]) => title);
      if (calm.length < 2 && Date.now() > end) throw new Error(`not in time: two discussions at rest: ${JSON.stringify(seen.map(([title, t]) => [title, t?.state ?? null, t?.turn ?? null, t?.last_turn?.how ?? null]))}\n${turnsNow(app)}`);
    }
    const [SETTLE, SNOOZE] = calm;
    const manager = id(SETTLE);
    assert.ok(manager, SETTLE);
    await app.run(`document.querySelector('.col [aria-label="Settle ${SETTLE}"]').click()`);
    await waitFor("settled", () => state(manager)?.state === "archived");
    await app.until(`!(${listed}).includes(${JSON.stringify(SETTLE)})`);
    await app.until(`!!document.querySelector('.col .tfl[aria-label=Settled] .fh')`);
    await app.run(`document.querySelector('.col .tfl[aria-label=Settled] .fh').click()`);
    await app.until(`[...document.querySelectorAll('.col .tfl[aria-label=Settled] .row .one')].some((e) => e.textContent === ${JSON.stringify(SETTLE)})`);
    // Opened, the fold stacks: its list sits below its header, not beside it, and the fold grows to hold it.
    const fold = await app.run(`(() => { const f = document.querySelector('.col .tfl[aria-label=Settled]'); const h = f.querySelector('.fh').getBoundingClientRect(); const u = f.querySelector('ul').getBoundingClientRect(); return { height: f.getBoundingClientRect().height, below: u.top >= h.bottom - 1, left: u.left < h.right }; })()`);
    assert.ok(fold.height > 32, `the opened fold grows past its header: ${JSON.stringify(fold)}`);
    assert.ok(fold.below && fold.left, `the fold's list sits below its header: ${JSON.stringify(fold)}`);
    await app.run(`document.querySelector('.col [aria-label="Restore ${SETTLE}"]').click()`);
    await waitFor("restored", () => state(manager)?.state === "asleep");
    await app.until(`(${listed}).includes(${JSON.stringify(SETTLE)}) || (${listed}).some((t) => /^Show \\d+ more$/.test(t))`);
    // From its header: Settled under its title, and Restore.
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "thread", id: ${JSON.stringify(manager)} } })`);
    // The head's tools are in its More (U2-B, 7.2): Settle, then Restore in its place.
    await app.until(`document.querySelector('#th-title')?.textContent === ${JSON.stringify(SETTLE)} && !!document.querySelector('.th .thh [aria-label=More]')`);
    await headMore(app, "Settle");
    // Said once: the quiet line's state word, never a second line above it.
    await app.until(`document.querySelector('.th .thh .th-word')?.textContent === 'Settled'`);
    assert.equal(await app.run(`[...document.querySelectorAll('.th .thh .sub')].filter((p) => p.textContent.includes('Settled')).length`), 1);
    // The header says it at once, before the hub has it.
    await waitFor("settled from More", () => state(manager)?.state === "archived");
    await headMore(app, "Restore");
    await app.until(`document.querySelector('.th .thh .th-word')?.textContent !== 'Settled' && !document.querySelector('.th .thh .tst')`);
    await waitFor("restored from More", () => state(manager)?.state !== "archived");
    // Dragged onto Settle, which shows only while a row is dragged.
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "none" } })`);
    await app.until(`(${listed}).length > 0`);
    assert.equal(await app.run(`!!document.querySelector('.col .stz')`), false, "Settle's target before a drag");
    // Named and dragged in one go: a turn that starts or ends between the two moves the rows, and another is dragged.
    const dragged = await app.run(`(() => { window.__dt = new DataTransfer(); const li = document.querySelector('.col section[aria-label=Discussions] li.trw'); const title = li.querySelector('.row .one').textContent.trim(); li.dispatchEvent(new DragEvent('dragstart', { bubbles: true, dataTransfer: window.__dt })); return title; })()`);
    await app.until(`!!document.querySelector('.col .stz')`);
    await app.run(`(() => { const z = document.querySelector('.col .stz'); z.dispatchEvent(new DragEvent('dragover', { bubbles: true, cancelable: true, dataTransfer: window.__dt })); z.dispatchEvent(new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: window.__dt })); })()`);
    await waitFor("dragged onto Settle", () => state(id(dragged))?.state === "archived").catch(async (e) => {
      const all = rows(app.hub, "thread").filter((t) => t.project === project);
      throw new Error(`${e.message}: ${JSON.stringify({ dragged, is: all.filter((t) => t.title === dragged).map((t) => [t.id, t.state, t.turn ?? null]), archived: all.filter((t) => t.state === "archived").map((t) => t.title), toasts: await app.run(text(".u-toasts .u-toast-t")), listed: await app.run(listed) })}`);
    });
    await app.until(`!document.querySelector('.col .stz') && !(${listed}).includes(${JSON.stringify(dragged)})`);
    cmd(app.hub, "thread.unarchive", { thread: id(dragged) });

    step("snooze a discussion and a thread");
    const plan = id(SNOOZE);
    assert.ok(plan, SNOOZE);
    // From its header: the presets, each with when it wakes.
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "thread", id: ${JSON.stringify(plan)} } })`);
    // The presets are in the head's More (U2-B, 7.2), each with when it wakes.
    await app.until(`document.querySelector('#th-title')?.textContent === ${JSON.stringify(SNOOZE)} && !!document.querySelector('.th .thh [aria-label=More]')`);
    // The settles above left their toast up (Undo), in the window's top-right corner, raised over every popup by design
    // (kit/Toast.tsx, P1-3): taken down first, so the menu's own surface is what is read below, not the toast over it.
    await app.run(`(document.querySelectorAll('.u-toasts .u-toast-item:not([data-leaving]) .u-toast-x').forEach((x) => x.click()), true)`);
    await app.until(`!document.querySelector('.u-toasts .u-toast-item')`, 10_000);
    await app.run(`document.querySelector('.th .thh [aria-label=More]').click()`);
    await app.until(`!!document.querySelector('[data-slot=menu-content]:popover-open .snzi')`);
    const presets = await app.run(`[...document.querySelectorAll('[data-slot=menu-content]:popover-open .snzi')].map((m) => m.firstElementChild.textContent)`);
    assert.ok(presets.includes("Snooze 1 hour") && presets.includes("Snooze tomorrow morning") && presets.includes("Snooze next week"), JSON.stringify(presets));
    assert.ok(await app.run(`[...document.querySelectorAll('[data-slot=menu-content]:popover-open .snzi .mt')].every((t) => /\\d\\d:\\d\\d|\\d+ \\w+/.test(t.textContent))`), "a preset without its wake time");
    assert.deepEqual(await app.run(surface("[data-slot=menu-content]:popover-open")), [], "the More menu");
    await app.run(`[...document.querySelectorAll('[data-slot=menu-content]:popover-open .snzi')].find((m) => m.firstElementChild.textContent === 'Snooze tomorrow morning').click()`);
    const tomorrow = await app.run(`(() => { const d = new Date(); return new Date(d.getFullYear(), d.getMonth(), d.getDate() + 1, 9).getTime(); })()`);
    await waitFor("snoozed", () => state(plan)?.snoozed_until === tomorrow);
    await app.until(`(document.querySelector('.th .thh .tst')?.textContent ?? '').startsWith('Snoozed until ')`);
    // It leaves the list for Snoozed, with its wake time.
    await app.until(`!(${listed}).includes(${JSON.stringify(SNOOZE)}) && !!document.querySelector('.col .tfl[aria-label=Snoozed] .fh')`);
    await app.run(`document.querySelector('.col .tfl[aria-label=Snoozed] .fh').click()`);
    const wake = await app.until(`[...document.querySelectorAll('.col .tfl[aria-label=Snoozed] li.trw')].find((l) => l.querySelector('.one')?.textContent === ${JSON.stringify(SNOOZE)})?.querySelector('.wk')?.textContent`);
    assert.match(wake, /^\w{3} 09:00$/);
    // Unsnoozed from its row: back in play.
    // The row's `···` menu, its Snooze submenu.
    await app.run(`document.querySelector('.col .tfl[aria-label=Snoozed] li.trw .row-more').click()`);
    await app.until(`!!document.querySelector('.rmn:popover-open .rmn-sub')`);
    await app.run(`document.querySelector('.rmn:popover-open .rmn-sub').click()`);
    await app.until(`[...document.querySelectorAll('.snz:popover-open .mi')].some((m) => m.firstElementChild.textContent === 'Unsnooze')`);
    await app.run(`[...document.querySelectorAll('.snz:popover-open .mi')].find((m) => m.firstElementChild.textContent === 'Unsnooze').click()`);
    await waitFor("unsnoozed", () => !state(plan)?.snoozed_until);
    await app.until(`!document.querySelector('.col .tfl[aria-label=Snoozed]')`);
    // A thread outside any project: snoozed, it leaves Home's list too; a snooze that has passed brings it back.
    const weekend = rows(app.hub, "thread").find((t) => t.title === "Weekend plans" && !t.project)?.id;
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`[...document.querySelectorAll('.htl .ht-name')].some((e) => e.textContent === 'Weekend plans')`);
    cmd(app.hub, "thread.snooze", { thread: weekend, until: Date.now() + 3_600_000 });
    await app.until(`![...document.querySelectorAll('.htl .ht-name')].some((e) => e.textContent === 'Weekend plans') && !![...document.querySelectorAll('.col .tfl[aria-label=Snoozed]')].length`);
    cmd(app.hub, "thread.snooze", { thread: weekend, until: Date.now() - 1000 });
    await app.until(`[...document.querySelectorAll('.htl .ht-name')].some((e) => e.textContent === 'Weekend plans')`);
    cmd(app.hub, "thread.archive", { thread: weekend });
    await app.until(`![...document.querySelectorAll('.htl .ht-name')].some((e) => e.textContent === 'Weekend plans') && !!document.querySelector('.col .tfl[aria-label=Settled]')`);

    step("Part E: a mouse sweeps from a row's Settle (owner, 2026-12-22); shift-click range settled from the bulk bar; editable snooze intervals");
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "none" } })`);
    await app.until(`(${listed}).length >= 3`);
    // 1. A mouse pressed on a row's Settle and drawn over the next row lights both with the count; Escape lets it go,
    // and the release after it settles nothing (settling ends running turns). The real-input sweeps are settle-batch's.
    const pressed = await app.run(`(() => {
      const rows = [...document.querySelectorAll('.col section[aria-label=Discussions] li.trw')];
      const ids = [rows[0].dataset.threadId, rows[1].dataset.threadId];
      const t = rows[0].querySelector('button.stl').getBoundingClientRect();
      rows[0].querySelector('button.stl').dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, cancelable: true, button: 0, buttons: 1, pointerType: 'mouse', isPrimary: true, clientX: t.left + t.width / 2, clientY: t.top + t.height / 2 }));
      const r = rows[1].getBoundingClientRect();
      window.__partE = { clientX: r.left + 40, clientY: r.top + r.height / 2, pointerType: 'mouse', isPrimary: true };
      window.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, buttons: 1, ...window.__partE }));
      return { ids };
    })()`);
    const lit = await app.until(`(() => { const n = document.querySelectorAll('.col li.trw.swept').length; return n === 2 && document.documentElement.hasAttribute('data-sweeping') && document.querySelector('.swp-bar .swp-n')?.textContent === '2' && n; })()`, 3000);
    assert.equal(lit, 2, "a mouse drawn from a row's Settle lights the rows, with the count");
    await app.run(`(window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })), true)`);
    await app.until(`document.querySelectorAll('.col li.trw.swept').length === 0 && !document.documentElement.hasAttribute('data-sweeping')`, 3000);
    await app.run(`(window.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, ...window.__partE })), true)`);
    await new Promise((r) => setTimeout(r, 600));
    assert.ok(pressed.ids.every((t) => state(t)?.state !== "archived"), "let go with Escape, nothing settled");

    // 2. Shift+click on a row selects range + shows bulk bar; Escape clears; the bulk bar's Settle settles the range.
    await app.run(`(() => {
      const rows = [...document.querySelectorAll('.col section[aria-label=Discussions] li.trw')];
      rows[0].querySelector('button.row').dispatchEvent(new MouseEvent('click', { bubbles: true }));
      rows[1].querySelector('button.row').dispatchEvent(new MouseEvent('click', { bubbles: true, shiftKey: true }));
    })()`);
    await app.until(`document.querySelector('.bulk-bar .bulk-n')?.textContent === '2 selected'`);
    // A selected row keeps the row's full width and its actions apart: no select wrapper's `.sel` rules reach it.
    const picked = await app.run(`[...document.querySelectorAll('.col li.trw[data-selected]')].map((li) => {
      const r = li.getBoundingClientRect();
      const acts = [...li.querySelectorAll('.ra button')].map((b) => b.getBoundingClientRect()).filter((b) => b.width > 0);
      const overlap = acts.some((a, i) => acts.some((b, j) => j > i && Math.min(a.right, b.right) - Math.max(a.left, b.left) > 1 && Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > 1));
      return { width: r.width, sel: li.classList.contains('sel'), display: getComputedStyle(li).display, overlap, inside: acts.every((a) => a.right <= r.right + 1 && a.left >= r.left - 1) };
    })`);
    assert.equal(picked.length, 2, "both selected rows are marked");
    for (const p of picked) {
      assert.ok(p.width > 180, `a selected row keeps its width (${p.width}px)`);
      assert.equal(p.sel, false, "a selected row carries no .sel class");
      assert.notEqual(p.display, "inline-flex", "a selected row is not drawn as a select wrapper");
      assert.equal(p.overlap, false, "a selected row's actions do not overlap");
      assert.ok(p.inside, "a selected row's actions stay inside it");
    }
    await app.run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
    await app.until(`!document.querySelector('.bulk-bar')`);
    // Shift+click row 1 (anchor set at row 0 first), then the bulk bar's Settle: the range settled together.
    // The two rows as they are when clicked: the demo's turns move rows as they run.
    const range = await app.run(`(() => {
      const rows = [...document.querySelectorAll('.col section[aria-label=Discussions] li.trw')];
      rows[0].querySelector('button.row').dispatchEvent(new MouseEvent('click', { bubbles: true }));
      rows[1].querySelector('button.row').dispatchEvent(new MouseEvent('click', { bubbles: true, shiftKey: true }));
      return [rows[0].dataset.threadId, rows[1].dataset.threadId];
    })()`);
    await app.until(`!!document.querySelector('.bulk-bar [aria-label="Settle 2 selected"]')`);
    await app.run(`document.querySelector('.bulk-bar [aria-label="Settle 2 selected"]').click()`);
    await waitFor("shift-click range settled from the bulk bar", () => range.every((t) => state(t)?.state === "archived"));
    for (const t of range) cmd(app.hub, "thread.unarchive", { thread: t });
    await app.until(`${JSON.stringify(range)}.every((t) => !!document.querySelector('.col section[aria-label=Discussions] li.trw[data-thread-id="' + t + '"]'))`);

    // 3. Editable Snooze intervals in Settings (General's page "Snooze intervals", UNIFIED_SPEC 7.12) immediately update
    // the Snooze menu.
    await app.run(`document.querySelector('button.wsb').click()`);
    await app.until(`location.hash.startsWith('#/settings')`);
    await app.run(`(location.hash = '#/settings/general/snooze', true)`);
    const ivRows = `[...document.querySelectorAll('.us-page .us-rows > li .us-row-n')].map((n) => n.textContent.trim())`;
    await app.until(`document.querySelector('.us-page #us-t')?.textContent.trim() === 'Snooze intervals' && (${ivRows}).length === 4`, 10_000);
    await app.run(`[...document.querySelectorAll('.us-page button')].find((b) => b.textContent.trim() === 'Add interval').click()`);
    await app.until(`(${ivRows}).length >= 5`);
    await app.run(`[...document.querySelectorAll('.us-page .us-rows > li button.us-row')].at(-1).click()`);
    await app.until(`document.querySelector('.us-page #us-t')?.textContent.trim() === '3 hours'`);
    await app.run(`[...document.querySelectorAll('.us-page button.us-row')].find((b) => b.querySelector('.us-row-n')?.textContent.trim() === 'Label').click()`);
    const ivSheet = `[...document.querySelectorAll('.u-sheet')].find((x) => x.querySelector('.u-sheet-h')?.textContent.includes('Label'))`;
    await app.until(`!!${ivSheet}?.querySelector('input.u-input')`);
    // Typed as the member types: the field focused, its words selected, then the new ones put in by the keyboard.
    await app.run(`(() => { const i = ${ivSheet}.querySelector('input.u-input'); i.focus(); i.select(); return document.activeElement === i; })()`);
    await app.send("Input.insertText", { text: "45 min" });
    await app.until(`${ivSheet}?.querySelector('input.u-input')?.value === '45 min'`, 5_000);
    await app.run(`[...${ivSheet}.querySelectorAll('.u-sheet-f button')].find((b) => b.textContent.trim() === 'Save').click()`);
    const ivSaid = `JSON.stringify({ sheet: !!${ivSheet}, wrong: ${ivSheet}?.querySelector('.u-sheet-b, [role=alert]')?.textContent ?? null, value: ${ivSheet}?.querySelector('input.u-input')?.value ?? null, title: document.querySelector('.us-page #us-t')?.textContent.trim(), rows: [...document.querySelectorAll('.us-page .us-rows > li')].map((l) => l.textContent.trim()) })`;
    await app.until(`!${ivSheet}`, 10_000).catch(async (e) => assert.fail(`the Label sheet stays: ${e.message.slice(0, 80)} ${await app.run(ivSaid)}`));
    await app.until(`document.querySelector('.us-page #us-t')?.textContent.trim() === '45 min'`, 10_000).catch(async (e) => assert.fail(`the interval's page keeps its old name: ${await app.run(ivSaid)}`));
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('.col section[aria-label=Discussions] li.trw .row-more')`);
    await app.run(`document.querySelector('.col section[aria-label=Discussions] li.trw .row-more').click()`);
    await app.until(`!!document.querySelector('.rmn:popover-open .rmn-sub')`);
    await app.run(`document.querySelector('.rmn:popover-open .rmn-sub').click()`);
    await app.until(`[...document.querySelectorAll('.snz:popover-open .mi')].some((m) => m.firstElementChild.textContent === '45 min')`);
    await app.run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
  } finally {
    await app.close();
  }
});
