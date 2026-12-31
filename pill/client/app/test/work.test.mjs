// Owner preview feedback, the work screens (slice R5A), held against coming back:
//
// 1. Discussions are the member's with Hive: a helper another thread started and a thread an outcome's work runs in
//    (another role's) open from their outcome instead, and are never listed there.
// 2. A project's page has no Add outcome: New discussion is the way to one, and its outcomes have no You column.
// 3. An outcome lists In progress, Queued, Waiting and Closed (never a You lane, nor You in its counts); Closed,
//    folded, sits centred in its panel, and opened shows a page at a time with Show more.
// 4. The queue indents a group's tasks under its heading.
// 5. New project: a sheet, the name first, then the two roles it starts with on their pals, then Create; it fits a
//    phone. "Set up with an agent" offers Home instead, where an agent sets the project up: an unsent brief, nothing
//    made until Start. (The sheet's own behaviour is `new-project-sheet.test.mjs`'s.)

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { internals } from "./controls.mjs";
import { TEAM } from "./np-team.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const cmd = (hub, name, args, as = null) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub, ...(as ? ["--as-thread-id", as] : [])]).toString());
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.output?.item ?? null;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const settle = async (check, ms = 10_000) => {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    if (check()) return true;
    await sleep(100);
  }
  return false;
};
const discussions = `[...document.querySelectorAll(".col section[aria-label='Discussions'] .row .one")].map((e) => e.textContent)`;

test("Discussions, a project's page, an outcome's lanes and Closed, and the queue's indent", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const native = rows(app.hub, "outcome").find((o) => o.title === "Companion app v1" && !o.parent);
    const caller = rows(app.hub, "thread").find((t) => t.title === "Client address in the dashboard");
    assert.ok(native && caller, "the lean seed's outcome and discussion");
    const project = native.project;

    // 1. A helper and another role's thread: not discussions.
    const helper = madeId(cmd(app.hub, "thread.create", { project, title: "Trace the header for the caller", parent: { thread: caller.id, as: "helper" } }));
    assert.ok(helper, "a helper thread");
    const workhorse = rows(app.hub, "role").find((r) => r.project_role === "workhorse" && r.scope?.project === project);
    assert.ok(workhorse, "the project's workhorse role");
    const task = madeId(cmd(app.hub, "thread.create", { project, title: "Patch the gateway config", role: workhorse.id }, caller.id));
    assert.ok(task, "a thread in the workhorse's role, started by Hive's discussion");
    const plain = madeId(cmd(app.hub, "thread.create", { project, title: "Talk about the launch copy" }));
    assert.ok(plain, "a discussion the member starts");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`(${discussions}).includes("Talk about the launch copy")`, 15_000);
    await sleep(800);
    const listed = await app.run(discussions);
    assert.ok(!listed.includes("Trace the header for the caller"), `a helper is not a discussion: ${J(listed)}`);
    assert.ok(!listed.includes("Patch the gateway config"), `another role's thread is not a discussion: ${J(listed)}`);
    assert.equal(await app.run(`!!document.querySelector(".col section[aria-label='Discussions'] .mk use[href='#i-fault']")`), false, "no heavy failed mark beside a discussion");

    // 2. The project's page: New discussion, no Add outcome; with nothing stuck, no row says so.
    await app.until(`!!document.querySelector('.main.s10e .mh .btn')`, 15_000);
    const buttons = await app.run(`[...document.querySelectorAll('.main.s10e button')].map((b) => b.textContent.trim())`);
    assert.ok(!buttons.includes("Add outcome"), J(buttons));
    assert.ok(buttons.includes("New discussion"), J(buttons));
    const rowsSay = await app.run(`[...document.querySelectorAll('.main .gl-ro > .gl-oc')].map((b) => b.textContent.trim())`);
    assert.ok(rowsSay.length > 0 && rowsSay.every((t) => /\d+ of \d+ active|Nothing open/.test(t) && !/stuck/i.test(t)), J(rowsSay));
    await app.run(`[...document.querySelectorAll('.main.s10e .mh .btn')].find((b) => b.textContent.trim() === 'New discussion').click()`);
    await app.until(`document.querySelector('#nt-t')?.textContent === 'New discussion'`);

    // 3. The outcome: In progress, Queued, Waiting and Closed only; Closed a page at a time.
    const dropped = [];
    for (let n = 1; n <= 13; n++) {
      const item = cmd(app.hub, "item.file", { project, outcome: native.id, title: `Old step ${n}`, closes_on: { kind: "manual" } }).result?.output?.item;
      assert.ok(item, `filed Old step ${n}`);
      assert.ok(cmd(app.hub, "item.drop", { item, note: "No longer needed" }).ok, `dropped Old step ${n}`);
      dropped.push(item);
    }
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "outcome", id: ${J(native.id)} } })`);
    await app.until(`document.querySelector('.main h1')?.textContent === 'Companion app v1'`);
    const closedHead = `document.querySelector('#og-closed-h')`;
    await app.until(`!!${closedHead} && ${closedHead}.textContent.trim() === 'Closed'`, 15_000);
    const lanes = await app.run(`[...document.querySelectorAll('.main .gp .fw .one')].map((e) => e.textContent.replace(/\\s*[\\d,]+$/, ''))`);
    assert.ok(lanes.length > 0 && lanes.every((l) => ["In progress", "Queued", "Waiting", "Closed"].includes(l)), J(lanes));
    assert.ok(!(await app.run(`[...document.querySelectorAll('.main .cnt li')].map((l) => l.textContent)`)).some((t) => /^You\b/.test(t)), "no You count");
    // Flat on the ground (Wave I): under the open groups Closed's band runs from its own hairline to the next rule (the
    // check-ins fold's), or with none, to its end and half the column's gap after it. With no open group above it,
    // its band is its own box.
    const centred = await app.run(`(() => {
      const box = ${closedHead}.closest('.oc-ng'), c = getComputedStyle(box);
      const s = box.getBoundingClientRect(), h = ${closedHead}.getBoundingClientRect();
      const rule = parseFloat(c.borderTopWidth);
      if (!rule) return { ruled: false, top: Math.round(h.top - s.top), bottom: Math.round(s.bottom - h.bottom) };
      const next = box.nextElementSibling;
      const ruledNext = next && next.getClientRects().length && parseFloat(getComputedStyle(next).borderTopWidth) > 0;
      const end = ruledNext ? next.getBoundingClientRect().top : s.bottom + parseFloat(getComputedStyle(box.parentElement).rowGap || '0') / 2;
      return { ruled: true, next: !!ruledNext, top: Math.round(h.top - s.top - rule), bottom: Math.round(end - h.bottom) };
    })()`);
    assert.ok(centred.top > 0 && Math.abs(centred.top - centred.bottom) <= 1, `Closed, folded, sits centred: ${J(centred)}`);
    await app.run(`${closedHead}.querySelector('.fw').click()`);
    const page = await app.until(`(() => { const r = document.querySelectorAll('#og-closed .ar'); return r.length && { rows: r.length, more: !!document.querySelector('#og-closed .smr') }; })()`);
    assert.deepEqual(page, { rows: 10, more: true }, "ten closed tasks, then Show more");
    await app.run(`document.querySelector('#og-closed .smr').click()`);
    await app.until(`document.querySelectorAll('#og-closed .ar').length >= 13`);
    assert.equal(await app.run(`document.querySelector('#og-closed').textContent.includes('\\u00b7') || document.querySelector('#og-closed').textContent.includes('\\u2014')`), false);

    // 4. The queue: a group's tasks indented under its heading.
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "queue" } })`);
    await app.until(`document.querySelector('.main h1')?.textContent === 'Queue' && !!document.querySelector('.main .qes')`, 15_000);
    const indent = await app.run(`(() => {
      const g = document.querySelector('.main .qes').closest('.qg');
      const head = g.querySelector('.qh .qhn b').getBoundingClientRect().left;
      const first = g.querySelector('.qes .qe .qn .one, .qes .qe .qo');
      return { head, task: first ? first.getBoundingClientRect().left : null };
    })()`);
    assert.ok(indent.task !== null && indent.task >= indent.head + 8, `tasks sit indented under their heading: ${J(indent)}`);
  } finally {
    await app.close();
  }
});

test("New project: its name, the two roles it starts with, Create; and on a phone it fits", async (t) => {
  for (const [width, height] of [[1440, 900], [390, 844]]) {
    const app = await openApp({ width, height, signal: t.signal });
    try {
      if (width <= 600) await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
      await app.until(`!!document.querySelector('.rail button.npr')`, 15_000);
      await app.run(`document.querySelector('.rail button.npr').click()`);
      // Folded as it opens: one line that says who starts on it and their model.
      const folded = await app.until(`(() => { const f = document.querySelector('.u-sheet.np-sh .np-fold > .u-fold-t'); return f && { open: f.getAttribute('aria-expanded'), title: f.querySelector('.np-h').textContent, says: f.querySelector('.np-sum').textContent.trim(), stepper: [...document.querySelectorAll('.np-sh .nst')].some((x) => x.checkVisibility()) }; })()`, 15_000);
      assert.deepEqual([folded.open, folded.title, folded.stepper], ["false", "Team & models", false], J(folded));
      assert.ok(folded.says, "its line names a model, or asks for one");
      // Where the focus came to rest as it opened, read before its team is pressed open (which takes the focus).
      if (width > 600) await app.until(`document.activeElement?.classList.contains('np-name')`, 5_000).catch(async () => assert.fail(`the name is focused first on the desktop: ${J(await app.run(`document.activeElement?.className`))}`));
      else assert.equal(await app.run(`document.activeElement?.classList.contains('np-name')`), false, "on the phone the keys stay down: the sheet's box has the focus");
      const shape = await app.until(`${TEAM} && (() => {
        const d = document.querySelector('.u-sheet.np-sh');
        if (!d || !d.querySelector('.np-role')) return null;
        const r = d.getBoundingClientRect();
        return {
          title: d.querySelector('.u-sheet-h')?.textContent.trim(),
          roles: [...d.querySelectorAll('.np-role .np-role-n')].map((b) => b.textContent),
          help: [...d.querySelectorAll('.np-role .np-role-h')].map((b) => b.textContent),
          create: d.querySelector('.np-create')?.disabled,
          agent: d.querySelector('.np-agent')?.textContent.trim(),
          fits: r.left >= -0.5 && r.right <= innerWidth + 0.5 && d.scrollWidth <= d.clientWidth + 0.5,
        };
      })()`, 15_000);
      assert.equal(shape.title, "New project");
      assert.deepEqual(shape.roles, ["Hive", "Workhorse"]);
      assert.deepEqual(shape.help, ["The one you talk to. It plans the work.", "Does the work Hive hands out."]);
      assert.equal(shape.create, true, "Create waits for a name");
      assert.equal(shape.agent, "Set up with an agent");
      assert.ok(shape.fits, `the sheet fits the screen: ${J(shape)}`);
      assert.equal(await app.run(`/[\\u00b7\\u2014]/.test(document.querySelector('.np-sh').textContent)`), false);
      // Hive opens with no limit, the workhorse at 3.
      const limits = await app.run(`[...document.querySelectorAll('.np-sh .nst input[aria-label$="threads at once"]')].map((i) => [i.getAttribute('aria-label'), i.value, i.placeholder])`);
      assert.deepEqual(limits, [["Hive: threads at once", "", "No limit"], ["Workhorse: threads at once", "3", "No limit"]]);
      const name = `Launch ${width}`;
      await app.run(`(() => { const i = document.querySelector('.np-sh .np-name'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, ${J(name)}); i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
      await app.until(`document.querySelector('.np-sh .np-create')?.disabled === false`);
      await app.run(`document.querySelector('.np-sh .np-create').click()`);
      // Taken: the sheet closes and the new project's Project setup discussion opens (new-project-sheet.test.mjs reads it).
      await app.until(`!document.querySelector('.np-sh') && /^#\\/p\\/prj_[^/]+\\/t\\/thr_[^/]+$/.test(location.hash) && !!document.querySelector('.th>.cmp .comp')`, 15_000);
      assert.ok(await settle(() => rows(app.hub, "project").some((p) => p.name === name)), "the project is made");
      const made = rows(app.hub, "project").find((p) => p.name === name);
      const limit = (kind) => rows(app.hub, "role").find((r) => r.scope?.project === made.id && r.project_role === kind)?.at_once ?? null;
      assert.ok(await settle(() => limit("workhorse") === 3), `limits: hive ${limit("hive")}, workhorse ${limit("workhorse")}`);
      await sleep(1000);
      assert.equal(limit("hive"), null, "no limit for Hive: nothing sent for it");
    } finally {
      await app.close();
    }
  }
});

test("New project from inside a project with a brief open: Set up with an agent replaces it with the New project brief, and Back leaves neither", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const project = rows(app.hub, "project").find((p) => !p.archived && !p.paused)?.id ?? rows(app.hub, "project")[0].id;
    // A project's new discussion carrying a role brief, as Roles opens one.
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
    await app.until(`location.hash === ${J(`#/p/${project}/new`)}`, 15_000);
    await app.run(`__pill.briefs.set(${J({ project, kind: "New role", title: "Design a new role", facts: [["Scope", "This project"]], instruction: "Design a new role for this project." })})`);
    await app.until(`document.querySelector('.brc .brk')?.textContent === 'New role'`, 15_000);
    const threads = rows(app.hub, "thread").length;
    await app.until(`!!document.querySelector('.rail button.npr')`, 15_000);
    await app.run(`document.querySelector('.rail button.npr').click()`);
    await app.until(`!!document.querySelector('.np-sh .np-agent')`, 15_000);
    await app.run(`document.querySelector('.np-sh .np-agent').click()`);
    await app.until(`!document.querySelector('.np-sh') && location.hash === '#/new' && document.querySelector('.brc .brk')?.textContent === 'New project'`, 15_000);
    assert.equal(await app.run(`document.querySelectorAll('.brc').length`), 1, "one brief on the screen: the New project one");
    const brief = await app.run(`__pill.briefs.get()`);
    assert.equal(brief.kind, "New project");
    assert.equal(brief.project, null, "a Home discussion, not the project's");
    // No name typed: the brief as before it carried one, unsent, with no id or command's name on its card.
    assert.deepEqual(brief.facts, []);
    assert.match(brief.instruction, /^Help me set up a new project from what I describe\. Pick a clear name for it\. /);
    assert.equal(await app.run(`document.querySelector('.brc .brn')?.textContent`), "Not sent");
    assert.deepEqual(await app.run(internals(".brc")), [], "an id or a command's name in the brief");
    // Back: the project's screen again, with no brief left over from either.
    await app.run(`history.back()`);
    await app.until(`location.hash === ${J(`#/p/${project}/new`)}`, 15_000);
    await sleep(500);
    assert.equal(await app.run(`document.querySelectorAll('.brc').length`), 0, "no brief left on the project's screen");
    assert.equal(await app.run(`__pill.briefs.get()`), null, "no brief carried back");
    assert.equal(rows(app.hub, "thread").length, threads, "nothing sent");
  } finally {
    await app.close();
  }
});
