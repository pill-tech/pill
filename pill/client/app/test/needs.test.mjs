// Needs you, grouped by what holds up work (Asks v2, slice 4, Focus): no filter bar above the list, in a project's
// Inbox or Home's; Blocking, then Non-blocking, and Home's rows name their project by its icon; drafts to send and
// sign-offs sit in those two groups like any other ask, and so does an ask with a recommended answer: there is no Recommended group and no batch.
// Each row prints the answer its tick sends, and the tick sends exactly that.
// The Notices group (`.gp[data-group=notices]`) may stand above them; it is not an ask group, so the checks below leave it out.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { bareControls } from "./controls.mjs";
import { load } from "./ts.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const step = (what) => console.log(`step: ${what}`);
const J = JSON.stringify;

/** The ask groups: every `.gp` but Notices. */
const ASK_GP = ".main .gp:not([data-group=notices])";

/** Every group opened and shown in full, until the rows stop changing. */
const openAll = `(async () => {
  for (let i = 0; i < 4; i++) {
    for (const b of document.querySelectorAll('${ASK_GP} h2 .fw[aria-expanded=false]')) b.click();
    await new Promise((r) => setTimeout(r, 60));
    for (const b of document.querySelectorAll('${ASK_GP} .sa')) b.click();
    await new Promise((r) => setTimeout(r, 60));
  }
  return true;
})()`;
/** Each listed ask with the group it sits under. */
// A row's title as it is drawn: a new one is said ", new" to a screen reader only (U3-Inbox N3), never part of it.
const listed = `[...document.querySelectorAll('${ASK_GP} .ar')].map((r) => ({ title: [...(r.querySelector('.l1')?.childNodes ?? [])].filter((n) => !n.classList?.contains('sr') && !n.classList?.contains('akr-wt')).map((n) => n.textContent).join(''), group: r.closest('.gp').querySelector('h2 .one')?.firstChild?.textContent }))`;
const groupTitles = `[...document.querySelectorAll('${ASK_GP} h2 .one')].map((e) => e.firstChild?.textContent)`;
/** No filter bar above the list: no toolbar, no chip, no project pick. */
const noFilterBar = `!document.querySelector('.main .nfr') && document.querySelectorAll('.main .nfr button').length === 0 && document.querySelectorAll('.main .nfr .akpf').length === 0 && !document.querySelector('.main [role=toolbar][aria-label=Filter]')`;

const blocks = (a) => !!a.blocking || Number(a.behind ?? 0) > 0;

test("Needs you has no filter bar, and lists Blocking then Non-blocking with no Recommended batch", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const project = app.world.projects[0];
    const inProject = new Set(rows(app.hub, "thread").filter((t) => t.project === project).map((t) => t.id));
    const open = () => rows(app.hub, "ask").filter((a) => a.state === "open" && (a.project ? a.project === project : inProject.has(a.thread)));
    const byTitle = (t) => open().find((a) => a.title === t);

    step("a project's Inbox: no filter bar");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`document.querySelector('.main h1')?.textContent?.startsWith('Inbox') && document.querySelectorAll('.main .gp').length > 0`);
    assert.equal(await app.run(noFilterBar), true, "no filter bar in a project's Inbox");
    assert.deepEqual(await app.run(bareControls), [], "a bare control in the Inbox");

    step("drafts and sign-offs in Blocking or Non-blocking");
    const titles = await app.run(groupTitles);
    assert.ok(titles.length > 0 && titles.every((t) => ["Blocking", "Non-blocking"].includes(t)), J(titles));
    assert.equal(await app.run(`!!document.querySelector('.main [data-batch], .main .ba, .main .qkb')`), false, "no Recommended batch, Accept all or Quick view");
    await app.run(openAll);
    await app.until(`document.querySelectorAll('${ASK_GP} .ar').length >= 5`);
    const all = await app.run(listed);
    for (const { title, group } of all) {
      const ask = byTitle(title);
      assert.ok(ask, `${title} is an open ask of the project`);
      assert.equal(group, blocks(ask) ? "Blocking" : "Non-blocking", `${title} under ${group}`);
    }
    assert.ok(all.some(({ group }) => group === "Blocking") && all.some(({ group }) => group === "Non-blocking"), `both groups listed: ${J(all)}`);
    const kindOf = (a) => (a.parts ?? []).map((p) => p.spec?.kind ?? p.kind);
    const drafts = open().filter((a) => kindOf(a).includes("draft")).map((a) => a.title);
    const signOffs = open().filter((a) => kindOf(a).includes("sign_off")).map((a) => a.title);
    assert.ok(drafts.length > 0 && signOffs.length > 0, J({ drafts, signOffs }));
    for (const t of [...drafts, ...signOffs]) assert.ok(all.some((r) => r.title === t), `${t} is listed in a group: ${J(all)}`);

    step("each group newest first");
    const cmp = (x, y) => (x < y ? -1 : x > y ? 1 : 0);
    const newest = (a, b) => cmp(b.raised?.at ?? 0, a.raised?.at ?? 0) || cmp(Number(b.created_rev ?? 0), Number(a.created_rev ?? 0));
    const drawn = await app.run(`Object.fromEntries([...document.querySelectorAll('.main .gp[data-group=blocking], .main .gp[data-group=open]')].map((g) => [g.dataset.group, [...g.querySelectorAll('.akrl > li[data-ask-id]')].map((l) => l.dataset.askId)]))`);
    for (const [k, ids] of Object.entries(drawn)) {
      const want = open().filter((a) => ids.includes(a.id)).sort(newest).map((a) => a.id);
      assert.deepEqual(ids, want, `${k}: the newest first`);
    }

    step("Home's Inbox: no filter bar");
    await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
    await app.until(`document.querySelector('.main h1')?.textContent?.startsWith('Inbox') && document.querySelectorAll('.main .gp').length > 0`);
    assert.equal(await app.run(noFilterBar), true, "no filter bar in Home's Inbox");
    await app.run(openAll);
    await app.until(`document.querySelectorAll('.main .ar .l2').length > 0`);
    const meta = await app.run(`[...document.querySelectorAll('.main .ar .l2')].map((e) => e.textContent)`);
    assert.ok(meta.every((l) => !l.includes("·")), `no mid-dot between project and who: ${J(meta)}`);
    step("Home's rows name their project by its icon and name");
    const tags = await app.run(`[...document.querySelectorAll('.main .akr .l2 .akp')].map((t) => ({ name: t.querySelector('.akp-n')?.textContent, icon: !!t.querySelector('.akp-i') }))`);
    assert.ok(tags.length > 0 && tags.every((t) => t.name && t.icon), J(tags));
  } finally {
    await app.close();
  }
});

test("A row's check answers every open part in one tap, or there is no check", async () => {
  const Q = await load("asks/quick");
  const part = (id, kind, more = {}) => ({ ...more, id, spec: { kind, ...(more.spec ?? {}) } });
  step("an approvable part beside a question with no recommendation: no check");
  assert.equal(Q.quickPlan({ id: "a", parts: [part("p1", "approve"), part("p2", "text")] }), null);
  assert.equal(Q.quickPlan({ id: "a", parts: [part("p1", "approve"), part("p2", "choice", { spec: { options: [{ id: "x" }] } })] }), null);
  assert.equal(Q.quickPlan({ id: "a", parts: [part("p1", "approve", { answer: { kind: "yes" } })] }), null, "nothing open");
  step("an answered part is left out; the open question alone still needs him");
  assert.equal(Q.quickPlan({ id: "a", parts: [part("p1", "approve", { answer: { kind: "yes" } }), part("p2", "text")] }), null);

  step("every part recommended or approvable: all of them answered");
  const mixed = Q.quickPlan({
    id: "a",
    parts: [
      part("p1", "approve"),
      part("p2", "text", { recommended: "Ship Friday" }),
      part("p3", "choice", { recommended: "o2", spec: { options: [{ id: "o1" }, { id: "o2", label: "Two" }] } }),
      part("p4", "draft"),
      part("p5", "spend"),
      part("p6", "sign_off", { answer: { kind: "yes" } }),
    ],
  });
  assert.equal(mixed.label, "Take recommended");
  assert.deepEqual(
    mixed.steps.map((s) => [s.part.id, s.how, s.value ?? null]),
    [
      ["p1", "answer", { kind: "yes" }],
      ["p2", "answer", { kind: "text", text: "Ship Friday" }],
      ["p3", "answer", { kind: "chosen", options: ["o2"] }],
      ["p4", "draft", null],
      ["p5", "answer", { kind: "yes" }],
    ],
  );
  assert.equal(Q.quickPlan({ id: "a", parts: [part("p1", "approve"), part("p2", "change")] }).label, "Approve");
  step("a draft goes as it reads now, recommended or not");
  assert.deepEqual(Q.quickPlan({ id: "a", parts: [part("d", "draft", { recommended: "yes" })] }).steps.map((s) => s.how), ["draft"]);
  assert.deepEqual(Q.quickPlan({ id: "a", parts: [part("d", "draft")] }), { label: "Approve", steps: [{ part: part("d", "draft"), how: "draft" }] });
  // One the asker recommends not sending is answered no, never sent.
  assert.deepEqual(Q.quickPlan({ id: "a", parts: [part("d", "draft", { recommended: "no" })] }).steps.map((s) => [s.how, s.value]), [["answer", { kind: "no" }]]);

  step("answered in order; the first not taken stops it");
  const done = [];
  const io = (failOn) => ({
    answer: async (p, value) => (done.push(["answer", p, value.kind]), p !== failOn),
    draft: async (p) => (done.push(["draft", p.id]), p.id !== failOn),
  });
  assert.equal(await Q.runQuick(mixed.steps, io(null)), true);
  assert.deepEqual(done.map((d) => d[0] + ":" + d[1]), ["answer:p1", "answer:p2", "answer:p3", "draft:p4", "answer:p5"]);
  done.length = 0;
  assert.equal(await Q.runQuick(mixed.steps, io("p4")), false, "a draft not sent: the ask opens");
  assert.deepEqual(done.map((d) => d[1]), ["p1", "p2", "p3", "p4"], "nothing after it is sent");
});

test("A row prints the answer its tick sends, the tick sends it, and it never settles its thread", async (t) => {
  const R = await load("asks/rowAnswer");
  const app = await openApp({ signal: t.signal });
  try {
    const project = app.world.projects[0];
    const inProject = new Set(rows(app.hub, "thread").filter((t) => t.project === project).map((t) => t.id));
    const open = () => rows(app.hub, "ask").filter((a) => a.state === "open" && (a.project ? a.project === project : inProject.has(a.thread)));
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.run(openAll);
    await app.until(`document.querySelectorAll('.main .gp .ar').length >= 5`);

    step("no Settle on an ask's row");
    assert.equal(await app.run(`document.querySelectorAll('.main .gp li .ra .stl').length`), 0, "an ask's row offers Settle");

    step("a tick, and its answer printed, exactly where the row has something to send; else why");
    const shown = await app.run(`[...document.querySelectorAll('.main .gp .ar[data-ask]')].map((b) => { const li = b.closest('li'); const t = li.querySelector(':scope > .apr'); return { id: b.dataset.ask, tick: t?.title ?? null, says: li.querySelector(':is(.akr-a1 .rt, .akr-ch-w)')?.textContent ?? null, why: li.querySelector('.akr-no')?.textContent ?? null }; })`);
    const byId = new Map(open().map((a) => [a.id, a]));
    let checked = 0;
    for (const row of shown) {
      const ask = byId.get(row.id);
      if (!ask) continue;
      const r = R.rowAnswer(ask, () => ({}));
      checked++;
      if (r.ok) {
        assert.equal(row.tick, r.label, `the tick on ${ask.title} is named for what it sends`);
        assert.equal(row.says, r.says[0], `${ask.title} prints what it sends`);
      } else {
        assert.equal(row.tick, null, `no tick on ${ask.title}`);
        // With nothing recommended, a row whose answers can be picked in place offers them instead (RowChooser.tsx).
        if (row.says === "Choose") assert.equal(r.why, "No recommendation", `${ask.title} offers its answers`);
        else assert.equal(row.why, r.why, `${ask.title} says why`);
      }
    }
    assert.ok(checked >= 5, `rows checked: ${checked}`);

    step("the tick answers the ask, every part of it, and says so with Undo");
    const target = open().find((a) => {
      const r = R.rowAnswer(a, () => ({}));
      return r.ok && r.parts.every((p) => p.step.how === "answer") && shown.some((x) => x.id === a.id);
    });
    assert.ok(target, "an ask a tick answers");
    const li = `document.querySelector('.main .gp .ar[data-ask=${J(target.id)}]')?.closest('li')`;
    await app.until(`!!${li}?.querySelector(':scope > .apr')`);
    await new Promise((r) => setTimeout(r, 450));
    await app.run(`${li}.querySelector(':scope > .apr').click()`);
    const openParts = (target.parts ?? []).filter((p) => !p.answer).map((p) => p.id);
    const answered = () => {
      const now = rows(app.hub, "ask").find((a) => a.id === target.id);
      return now && (now.state !== "open" || openParts.every((id) => !!(now.parts ?? []).find((p) => p.id === id)?.answer));
    };
    for (let i = 0; i < 60 && !answered(); i++) await new Promise((r) => setTimeout(r, 250));
    assert.ok(answered(), "the tick answered every open part of the ask");
    await app.until(`!!document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-a')`, 10_000);
    const thread = rows(app.hub, "thread").find((t) => t.id === target.thread);
    assert.notEqual(thread?.state, "archived", "the tick settled the thread");
  } finally {
    await app.close();
  }
});

test("Needs you fits a phone: every tick a thumb's target, nothing runs past the screen", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.run(openAll);
    // The phone's own Inbox (MobileInbox.tsx): flat rows (`.mbi-r`), the tick beside the title (`.mbi-tick`).
    await app.until(`!!document.querySelector('.main.mbi .mbi-r > .mbi-tick')`);
    const fit = await app.run(`(() => {
      const w = document.documentElement.clientWidth;
      const ticks = [...document.querySelectorAll('.main .mbi-r > .mbi-tick')].map((b) => { const r = b.getBoundingClientRect(); return [r.width, r.height]; });
      const over = [...document.querySelectorAll('.main .mbi-r *')].filter((e) => { const r = e.getBoundingClientRect(); return r.width && (r.right > w + 0.5 || r.left < -0.5); }).map((e) => e.tagName + '.' + e.className);
      return { w, wide: document.scrollingElement.scrollWidth - window.innerWidth, ticks, over };
    })()`);
    assert.ok(fit.wide <= 1, J(fit));
    assert.ok(fit.ticks.every(([tw, th]) => tw >= 44 && th >= 44), `thumb-sized ticks: ${J(fit.ticks)}`);
    assert.deepEqual(fit.over, [], "nothing runs past the screen");
    // The answer a tick sends is read whole on a phone: never cut, never an ellipsis.
    const pills = await app.run(`[...document.querySelectorAll('.main .mbi-r')].filter((l) => l.querySelector(':scope > .mbi-tick')).map((l) => { const rt = l.querySelector(':is(.akr-a1 > .rt, .akr-ch-w)'); return { text: rt?.textContent ?? null, wide: rt ? rt.scrollWidth - rt.clientWidth : null, tall: rt ? rt.scrollHeight - rt.clientHeight : null, ellipsis: rt ? getComputedStyle(rt).textOverflow : null }; })`);
    assert.ok(pills.length > 0, "rows with a tick");
    for (const p of pills) assert.ok(p.text && p.wide <= 1 && p.tall <= 1 && p.ellipsis !== "ellipsis", `the answer ${J(p.text)} is read whole: ${J(p)}`);
  } finally {
    await app.close();
  }
});
