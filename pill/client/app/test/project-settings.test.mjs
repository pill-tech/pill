// A project's settings against a real hub: one page in Settings (`#/settings/projects/<project>`, its old tabs'
// addresses landing there); its places as one list, each on or off with its capability, in the order it is tried;
// its roles (a page of their own now, the old Roles tab's address landing there) with when to use them and Read only;
// the one info tip opening under its mark; Pause, Stop and Archive each asked once, with what stops; Resume and Start at once.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { bareControls, internals } from "./controls.mjs";
import { load } from "./ts.mjs";

// Roles as it was is drawn only on a hub that does not offer the redesigned one (`roles/RolesScreen.tsx`): the demo's is
// told to leave that out.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "-roles_ux_v2" });

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
  } catch (e) {
    return JSON.parse(String(e.stdout || "{}") || "{}");
  }
};
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const step = (what) => console.log(`step: ${what}`);
const J = JSON.stringify;
const settle = async (ok, ms = 30_000) => {
  for (let i = 0; i < ms / 100 && !ok(); i++) await new Promise((r) => setTimeout(r, 100));
  return ok();
};
const button = (within, words) => `[...${within}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${J(words)})`;
const projectRow = (hub, id) => rows(hub, "project").find((p) => p.id === id);
/**
 * Each command the page sends and what became of it (`window.__answered`: name, arguments, whether the hub took it), and
 * each time the toast came up saying "Not saved" (`window.__notSaved`), from when it is run.
 */
const watchAnswers = `(() => {
  const p = __pill.the();
  window.__answered = [];
  window.__notSaved = 0;
  window.__nsOn = false;
  if (!p.__answerSpy) {
    const o = p.send.bind(p);
    p.__answerSpy = true;
    p.send = (n, a, x) => { const r = o(n, a, x); r.answer.then((ans) => window.__answered.push([n, a, !!ans.ok])); return r; };
  }
  window.__nsObs?.disconnect();
  window.__nsObs = new MutationObserver(() => {
    const t = document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-t');
    const on = t?.textContent === 'Not saved';
    if (on && !window.__nsOn) window.__notSaved++;
    window.__nsOn = on;
  });
  window.__nsObs.observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true });
  return true;
})()`;
/**
 * In one go, before any answer: a value the hub refuses (an option put in for it), then `good`; then the select read
 * every 4 ms (`window.__seen`) until `stopSeeing` is run.
 */
const refusedThenGood = (sel, bad, good) => `(() => {
  const s = ${sel};
  const o = document.createElement('option');
  o.value = ${JSON.stringify(bad)};
  o.textContent = 'refused';
  s.append(o);
  s.value = ${JSON.stringify(bad)};
  s.dispatchEvent(new Event('change', { bubbles: true }));
  s.value = ${JSON.stringify(good)};
  s.dispatchEvent(new Event('change', { bubbles: true }));
  o.remove();
  const seen = (window.__seen = [s.value]);
  window.__seeing = setInterval(() => seen.push((${sel})?.value ?? null), 4);
  return true;
})()`;
const stopSeeing = `(() => { clearInterval(window.__seeing); return window.__seen; })()`;
/** A select set as the member sets it. */
const choose = (sel, value) => `(() => { const s = ${sel}; s.value = ${J(value)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`;
const type = (sel, value) => `(() => { const i = ${sel}; Object.getOwnPropertyDescriptor(Object.getPrototypeOf(i), 'value').set.call(i, ${J(value)}); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`;

/** Where the open tip is, against its mark and the window. */
const tipGeometry = (mark) => `(() => {
  const b = ${mark};
  const t = document.getElementById(b.getAttribute('aria-describedby') || '') ?? document.querySelector('.tipp');
  if (!t || getComputedStyle(t).display === 'none') return { open: false };
  const br = b.getBoundingClientRect(), tr = t.getBoundingClientRect();
  return { open: tr.width > 0, gapBelow: tr.top - br.bottom, gapAbove: br.top - tr.bottom, left: tr.left, right: tr.right, top: tr.top, bottom: tr.bottom, vw: innerWidth, vh: innerHeight };
})()`;
const tipOpen = `(() => { const t = document.querySelector('.tipp'); return !!t && getComputedStyle(t).display !== 'none' && t.getBoundingClientRect().width > 0; })()`;

test("a project's places, as one order: the record's list, moved a step at a time", async () => {
  const { moved, placesList } = await load("settings/projectPlaces");
  const order = placesList([{ place: "b", on: true }, { place: "a", on: false }], ["a", "b", "j"]);
  assert.deepEqual(order, [{ place: "b", on: true }, { place: "a", on: false }, { place: "j", on: false }]);
  assert.deepEqual(moved(order, 0, 1).map((x) => x.place), ["a", "b", "j"]);
  assert.deepEqual(moved(order, 0, -1), order);
  // None on: every place serves, so a new one shows on; a place no longer there drops out.
  assert.deepEqual(placesList([{ place: "gone", on: false }], ["a"]), [{ place: "a", on: true }]);
  // All switched off reads as every place serving (the hub's rule), so all show on, never all off.
  assert.deepEqual(placesList([{ place: "a", on: false }, { place: "b", on: false }], ["a", "b"]), [{ place: "a", on: true }, { place: "b", on: true }]);
});

test("a paired machine with no place of its own yet is still listed, as a target", async () => {
  const { unplacedNodes } = await load("settings/projectPlaces");
  const targets = [
    { target: "sandbox:sbx_1", kind: "sandbox" },
    { target: "vm:nod_a", kind: "vm" },
    { target: "node:nod_a", kind: "node" },
    { target: "node:nod_b", kind: "node" },
  ];
  // nod_a has its place; nod_b has none yet.
  assert.deepEqual(unplacedNodes(targets, ["nod_a", ""]).map((t) => t.target), ["node:nod_b"]);
  assert.deepEqual(unplacedNodes(targets, ["nod_a", "nod_b"]), []);
});

test("a project's last place on stays on: with none on the hub would run its work anywhere", async () => {
  const { lastOn } = await load("settings/projectPlaces");
  // The only place on: switching it off would leave none.
  assert.equal(lastOn([{ place: "a", on: true }, { place: "b", on: false }], "a"), true);
  // Another place on beside it: the list still has one.
  assert.equal(lastOn([{ place: "a", on: true }, { place: "b", on: true }], "a"), false);
  assert.equal(lastOn([{ place: "a", on: false }, { place: "b", on: true }], "a"), false);
});

test("a project's settings: one page, its places in one list, roles on their own page, the info tip, and Pause, Stop and Archive", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const project = app.world.projects[0];
    const pname = projectRow(app.hub, project).name;
    // The shipped address of a project's settings (`#/p/<project>/settings/<tab>`), whatever tab followed.
    const go = (part) => app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "settings", part: ${J(part)} } })`);
    const page = `document.querySelector('.main .pjp')`;
    await app.run(`(() => { const p = __pill.the(); if (p.__spy) return true; const o = p.send.bind(p); p.__spy = true; window.__sent = []; p.send = (n, a, x) => { window.__sent.push([n, a]); return o(n, a, x); }; return true; })()`);

    step("one page, at its address in Settings, whatever tab the old address named");
    // UNIFIED_SPEC 7.12, Projects (Settings 13): the two shipped tabs are one page, `#/settings/projects/<project>`.
    for (const part of ["Project", "Places", "Ask before", "Rules", "Playbooks", "Synced folders", "Compartment"]) {
      await go(part);
      await app.until(`location.hash === ${J(`#/settings/projects/${project}`)} && ${page}?.querySelector('.u-bar-t')?.textContent === ${J(pname)}`, 15_000);
    }
    assert.equal(await app.run(`document.querySelectorAll('.main .psn .mi').length`), 0, "no tabs");
    const heads = await app.run(`[...${page}.querySelectorAll('section > h2')].map((h) => h.textContent.trim())`);
    assert.ok(heads.includes("Project") && heads.includes(`Places for ${pname}`), J(heads));
    for (const gone of ["Ask before", "Rules", "Playbooks", "Synced folders", "Compartment"]) assert.ok(!heads.includes(gone), `${gone}: ${J(heads)}`);

    step("places: one list, each on or off, its capability, no sections, no Default");
    await app.until(`document.querySelectorAll('.main .pjp .ppu .ppr').length > 0`, 20_000);
    // The list fills as the places and the machines are read: it is read once it holds still.
    const namesNow = `JSON.stringify([...document.querySelectorAll('.main .pjp .ppu .ppr')].map((li) => li.querySelector('.ppn b')?.textContent ?? ''))`;
    for (let i = 0, was = ""; i < 30; i++) {
      const now = await app.run(namesNow);
      if (now === was) break;
      was = now;
      await new Promise((r) => setTimeout(r, 500));
    }
    const placesText = await app.run(`document.querySelector('.main .pjp .ppl').textContent`);
    for (const gone of ["Where it runs", "Tasks", "Placement rule", "Discussions", "Default"]) assert.ok(!placesText.includes(gone), gone);
    const lines = await app.run(`[...document.querySelectorAll('.main .pjp .ppu .ppr')].map((li) => ({ name: li.querySelector('.ppn b').textContent, badge: li.querySelector('.ppb').textContent, on: li.querySelector('[role=switch]').getAttribute('aria-checked') }))`);
    assert.ok(lines.every((l) => ["Local", "Machine", "Isolated VM", "Cloud sandbox"].includes(l.badge)), J(lines));
    assert.equal(new Set(lines.map((l) => l.name)).size, lines.length, `each place once: ${J(lines)}`);
    assert.deepEqual(await app.run(bareControls), [], "a bare control on the page");
    const local = lines.filter((l) => l.badge === "Local" || l.badge === "Machine");
    assert.ok(local.length > 0, J(lines));
    // The hub's own machine is the only one called Local.
    const hubNode = rows(app.hub, "workspace")[0]?.local_node;
    for (const l of local) {
      const node = rows(app.hub, "place").find((p) => p.name === l.name)?.node;
      assert.equal(l.badge, node && node === hubNode ? "Local" : "Machine", J(l));
    }
    // The last machine on can't be switched off: with none on, the hub would run the work anywhere.
    const onNames = local.filter((l) => l.on === "true").map((l) => l.name);
    const lineOf = (name) => `[...document.querySelectorAll('.main .pjp .ppu .ppr')].find((li) => li.querySelector('.ppn b').textContent === ${J(name)})`;
    for (const l of local) await app.until(`!!${lineOf(l.name)}`, 10_000);
    if (onNames.length === 1) {
      assert.equal(await app.run(`${lineOf(onNames[0])}.querySelector('[role=switch]').disabled || ${lineOf(onNames[0])}.querySelector('[role=switch]').getAttribute('aria-disabled') === 'true' || ${lineOf(onNames[0])}.querySelector('[role=switch]').hasAttribute('data-disabled')`), true, "the last one on is kept on");
      assert.ok(await app.run(`!!${lineOf(onNames[0])}.querySelector('.inf')`), "its reason under the info mark");
    }
    assert.ok(onNames.length > 0, `never all off: ${J(lines)}`);
    // Switched off: kept off for tasks and for jobs.
    const first = onNames.length > 1 ? onNames[0] : local[0].name;
    const row = lineOf(first);
    if (onNames.length > 1 && (await app.run(`${row}.querySelector('[role=switch]').getAttribute('aria-checked')`)) === "true") {
      await app.run(`${row}.querySelector('[role=switch]').click()`);
      const placeId = () => rows(app.hub, "place").find((p) => p.name === first)?.id;
      assert.ok(await settle(() => (projectRow(app.hub, project).settings.task_places ?? []).some((x) => x.place === placeId() && x.on === false)), "off for tasks");
      assert.ok((projectRow(app.hub, project).settings.job_places ?? []).some((x) => x.place === placeId() && x.on === false), "off for jobs");
      await app.until(`${row}.classList.contains('off')`);
    }
    // Tried later: the order kept.
    if (local.length > 1) {
      const names = `[...document.querySelectorAll('.main .pjp .ppu .ppr')].filter((li) => li.querySelector('[aria-label^="Try"]')).map((li) => li.querySelector('.ppn b').textContent)`;
      const was = await app.run(names);
      await app.run(`document.querySelector(${J(`.main .pjp .ppu [aria-label="Try ${was[0]} later"]`)}).click()`);
      await app.until(`(${J(was)})[0] === (${names})[1]`);
    }
    // An Isolated VM or sandbox switched on is where its tasks go.
    const iso = lines.find((l) => l.badge === "Isolated VM" || l.badge === "Cloud sandbox");
    if (iso) {
      const isoRow = lineOf(iso.name);
      await app.until(`!!${isoRow}`, 10_000);
      if ((await app.run(`${isoRow}.querySelector('[role=switch]').getAttribute('aria-checked')`)) === "false") {
        await app.run(`${isoRow}.querySelector('[role=switch]').click()`);
        assert.ok(await settle(() => /^(vm|sandbox):/.test(String(projectRow(app.hub, project).target ?? ""))), "the project's tasks sent there");
      }
    }

    step("the info tip: the app's one, under its mark, put away by a second tap");
    const mark = `document.querySelector('.main .pjp .inf')`;
    await app.until(`!!${mark}`);
    await app.run(`${mark}.scrollIntoView({ block: 'center' })`);
    await app.run(`${mark}.click()`);
    const g = await app.until(`(() => { const g = ${tipGeometry(mark)}; return g.open && g; })()`);
    assert.ok((g.gapBelow >= 0 && g.gapBelow <= 14) || (g.gapAbove >= 0 && g.gapAbove <= 14), J(g));
    await app.run(`${mark}.click()`);
    await app.until(`!${tipOpen}`);
    // Escape puts it away too, and every info icon in the app is this one.
    await app.run(`${mark}.click()`);
    await app.until(tipOpen);
    await app.run(`(document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
    await app.until(`!${tipOpen}`);

    step("Stuck if silent for and the wiki's review, on the page");
    await app.until(`document.querySelector('#pj-q')?.textContent === 'Stuck if silent for'`);
    const quiet = `document.querySelector('.main .pjp select[aria-label="Stuck if silent for"]')`;
    await app.run(choose(quiet, "60"));
    assert.ok(await settle(() => projectRow(app.hub, project).settings.stuck_if_silent === 60), "kept as the project's Stuck if silent for");

    step("Stuck if silent for: a refused pick never undoes a later one on its way, and says Not saved once");
    // `0` the hub refuses (at least a minute); 120 picked before its answer comes. The select never leaves 120.
    await app.run(watchAnswers);
    await app.run(refusedThenGood(quiet, "0", "120"));
    assert.ok(await settle(() => projectRow(app.hub, project).settings.stuck_if_silent === 120), "the later pick kept");
    await app.until(`window.__answered.filter(([n]) => n === 'project.set_stuck_if_silent').length === 2`, 10_000);
    await new Promise((r) => setTimeout(r, 400));
    const quietSeen = await app.run(stopSeeing);
    assert.ok(quietSeen.length > 2 && quietSeen.every((v) => v === "120"), `never off 120: ${J(quietSeen.filter((v) => v !== "120").slice(0, 5))} of ${quietSeen.length}`);
    assert.deepEqual(
      await app.run(`window.__answered.filter(([n]) => n === 'project.set_stuck_if_silent').map(([, a, ok]) => [a.minutes, ok])`),
      [[0, false], [120, true]],
      "the 0 refused, the 120 taken",
    );
    assert.equal(await app.run(`window.__notSaved`), 1, "Not saved, once");
    assert.equal(await app.run(`${quiet}.value`), "120");

    step("Memory filters: Filter out by default and Memory interests drawn at once and kept by the hub");
    const memoryNow = () => projectRow(app.hub, project).settings.memory ?? {};
    const filterOut = `(() => { const e = document.querySelector('.main .pjp [aria-label="Filter out by default"]'); return e?.closest('[role=switch]') ?? e?.querySelector('[role=switch]') ?? e; })()`;
    const interests = `document.querySelector('.main .pjp select[aria-label="Memory interests"]')`;
    await app.until(`!!${filterOut} && !!${interests}`);
    assert.equal(await app.run(`${filterOut}.getAttribute('aria-checked')`), "false");
    await app.run(`${filterOut}.click()`);
    // Drawn before the hub's row: checked at once (the command's prediction), then kept.
    await app.until(`${filterOut}.getAttribute('aria-checked') === 'true'`, 5_000);
    assert.ok(await settle(() => memoryNow().default_excluded === true), J(memoryNow()));
    await app.run(`(() => { const s = ${interests}; s.value = 'only'; s.dispatchEvent(new Event('change', { bubbles: true })); const seen = (window.__seen = [s.value]); window.__seeing = setInterval(() => seen.push((${interests})?.value ?? null), 4); return true; })()`);
    assert.ok(await settle(() => memoryNow().interests?.mode === "only"), J(memoryNow()));
    await new Promise((r) => setTimeout(r, 400));
    const modeSeen = await app.run(stopSeeing);
    assert.ok(modeSeen.length > 2 && modeSeen.every((v) => v === "only"), `never back to All projects: ${J(modeSeen.filter((v) => v !== "only").slice(0, 5))} of ${modeSeen.length}`);
    // Back as they were, for what follows.
    await app.run(choose(interests, "all"));
    await app.run(`${filterOut}.click()`);
    assert.ok(await settle(() => !memoryNow().default_excluded && !memoryNow().interests), J(memoryNow()));
    await app.until(`${filterOut}.getAttribute('aria-checked') === 'false' && ${interests}.value === 'all'`);

    step("Hive check-in: every 10 min until set, then the member's, Off as 0");
    await app.until(`document.querySelector('#pj-hc')?.textContent === 'Hive check-in'`);
    const checkIn = `document.querySelector('.main .pjp select[aria-label="How often, Hive check-in"]')`;
    assert.equal(projectRow(app.hub, project).settings.hive_heartbeat_mins ?? null, null, "none set: the hub's own");
    assert.equal(await app.run(`${checkIn}.value`), "10", "read as every 10 minutes");
    assert.deepEqual(await app.run(`[...${checkIn}.options].map((o) => o.textContent.trim())`), ["Off", "5 min", "10 min", "30 min", "1 h"]);
    await app.run(choose(checkIn, "30"));
    assert.ok(await settle(() => projectRow(app.hub, project).settings.hive_heartbeat_mins === 30), "kept as the project's Hive check-in");
    await app.until(`${checkIn}.value === '30'`);
    await app.run(choose(checkIn, "0"));
    assert.ok(await settle(() => projectRow(app.hub, project).settings.hive_heartbeat_mins === 0), "Off kept as 0");
    await app.until(`${checkIn}.value === '0'`);
    // Off: no "Disable when inactive" under it, there being nothing to skip.
    await app.until(`!document.querySelector('.main .pjp #pj-hci')`);
    // Set by a tool, as Hive sets it: the screen follows, in minutes when not whole hours.
    cmd(app.hub, "project.set_hive_heartbeat", { project, minutes: 100 });
    await app.until(`${checkIn}.value === '100' && [...${checkIn}.options].some((o) => o.textContent.trim() === '100 min')`);
    cmd(app.hub, "project.set_hive_heartbeat", { project, minutes: 120 });
    await app.until(`${checkIn}.value === '120' && [...${checkIn}.options].some((o) => o.textContent.trim() === '2 h')`);
    const review = `document.querySelector('.main .pjp select[aria-label="How often, Wiki review"]')`;
    await app.until(`!!${review}`);
    await app.run(choose(review, "every_day"));
    assert.ok(await settle(() => rows(app.hub, "wiki_review_schedule").some((r) => (r.project ?? r.id) === project && r.cadence === "every_day")), "the review's cadence kept");

    step("Disable when inactive: on by default under Hive check-in and Wiki review, its tip, kept by the hub");
    // Each a row of the page's ledger (A21), its kit switch at the row's end, named for its section.
    const switchOf = (label) => `(() => { const e = document.querySelector(${J(`.main .pjp .pjr-e [aria-label="${label}"]`)}); return e && (e.matches('[role=switch]') ? e : e.querySelector('[role=switch]')); })()`;
    const hci = switchOf("Disable when inactive, Hive check-in");
    const wri = switchOf("Disable when inactive, Wiki review");
    await app.until(`!!${hci} && !!${wri}`);
    assert.equal(await app.run(`document.getElementById('pj-hci').textContent`), "Disable when inactive");
    assert.equal(await app.run(`document.getElementById('pj-wri').textContent`), "Disable when inactive");
    assert.equal(await app.run(`${hci}.getAttribute('aria-checked')`), "true", "check-in: on by default");
    assert.equal(await app.run(`${wri}.getAttribute('aria-checked')`), "true", "review: on by default");
    // Each switch ends on the same edge as the picker above it: a ledger row's control stands at its end.
    for (const [sw, sel] of [[hci, checkIn], [wri, review]]) {
      const dx = await app.run(`Math.round(${sw}.getBoundingClientRect().right - ${sel}.getBoundingClientRect().right)`);
      assert.equal(dx, 0, "the switch lines up with its picker");
    }
    // Each tip opens under its mark and says what inactive means.
    for (const [label, words] of [["Disable when inactive, Hive check-in", "no routine ran"], ["Disable when inactive, Wiki review", "no page flagged"]]) {
      const tipMark = `document.querySelector(${J(`.main .inf[aria-label="${label} help"]`)})`;
      await app.run(`${tipMark}.click()`);
      await app.until(tipOpen);
      assert.ok((await app.run(`document.querySelector('.tipp').textContent`)).includes(words), label);
      await app.run(`${tipMark}.click()`);
      await app.until(`!${tipOpen}`);
    }
    // The check-in's own words, the section's one line: what a check-in now looks over (routines and outcomes too).
    assert.ok((await app.run(`document.querySelector('#pj-hc')?.closest('section')?.querySelector('.pjnote')?.textContent ?? ''`)).includes("failed routines"), "the check-in's own words are there");
    await app.run(`${hci}.click()`);
    assert.ok(await settle(() => projectRow(app.hub, project).settings.hive_check_in_skip_when_inactive === false), "the check-in's switch kept off");
    assert.equal(projectRow(app.hub, project).settings.hive_heartbeat_mins, 120, "its interval stays");
    await app.until(`${hci}.getAttribute('aria-checked') === 'false'`);
    await app.run(`${wri}.click()`);
    assert.ok(
      await settle(() => rows(app.hub, "wiki_review_schedule").some((r) => (r.project ?? r.id) === project && r.skip_when_inactive === false && r.cadence === "every_day")),
      "the review's switch kept off, its cadence kept",
    );
    await app.until(`${wri}.getAttribute('aria-checked') === 'false'`);
    // Set by a tool, as Hive sets it: the screen follows.
    cmd(app.hub, "project.set_hive_heartbeat", { project, skip_when_inactive: true });
    await app.until(`${hci}.getAttribute('aria-checked') === 'true'`);
    cmd(app.hub, "wiki.review_schedule_set", { project, skip_when_inactive: true });
    await app.until(`${wri}.getAttribute('aria-checked') === 'true'`);
    assert.deepEqual(await app.run(bareControls), [], "a bare control on the project's page");

    step("roles: the old Roles tab lands on the Roles page; Add manually, with when to use it and Read only");
    await go("Roles");
    await app.until(`location.hash.endsWith('/roles') && !!document.querySelector('.main.rlp')`);
    await app.until(`[...document.querySelectorAll('.main button')].some((b) => b.textContent.trim() === 'Add manually')`);
    assert.ok(await app.run(`[...document.querySelectorAll('.main button')].some((b) => b.textContent.trim() === 'Discuss with Hive')`));
    await app.run(`${button("document.querySelector('.main')", "Add manually")}.click()`);
    // The kit's sheet (kit/Sheet): its form, labelled as what it does.
    const sheet = `document.querySelector(".u-sheet.rl-sh form[aria-label='Add a role']")`;
    await app.until(`!!${sheet}`);
    const labels = await app.run(`[...${sheet}.querySelectorAll('.u-field > label, .rl-shk, .u-toggle-n')].map((l) => l.textContent.trim())`);
    assert.deepEqual(labels, ["Name", "When to use", "Model", "Runs on", "At once", "Read only"], J(labels));
    await app.run(type(`${sheet}.querySelector('input')`, "Auditor"));
    await app.run(`(() => { const t = ${sheet}.querySelector('textarea'); (t instanceof HTMLTextAreaElement ? Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, 'Hand over changes to payments code, before merge.') : (t.value = 'Hand over changes to payments code, before merge.')); t.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await app.run(`${sheet}.querySelector('[role=switch]').click()`);
    await new Promise((r) => setTimeout(r, 100));
    await app.run(`${sheet}.requestSubmit()`);
    assert.ok(await settle(() => rows(app.hub, "role").some((r) => r.name === "Auditor" && r.scope?.project === project)), "the role made in the project");
    const auditor = rows(app.hub, "role").find((r) => r.name === "Auditor");
    assert.equal(auditor.text, "Hand over changes to payments code, before merge.");
    assert.equal(auditor.reads_only, true);
    // Its card, on a stage of its own; removed with no "are you sure".
    const card = `[...document.querySelectorAll('.main .rlc')].find((li) => li.querySelector('.rlb .rlh > b')?.textContent === 'Auditor')`;
    await app.until(`!!${card}?.querySelector('.rls')`);
    await app.run(`${card}.querySelector('[aria-label="More for Auditor"]').click()`);
    await app.until(`[...document.querySelectorAll('[data-slot=menu-content] .mi')].some((m) => m.textContent.trim() === 'Remove')`);
    await app.run(`[...document.querySelectorAll('[data-slot=menu-content] .mi')].find((m) => m.textContent.trim() === 'Remove').click()`);
    assert.ok(await settle(() => !rows(app.hub, "role").some((r) => r.name === "Auditor")), "removed at once");
    assert.equal(await app.run(`document.querySelectorAll('.pcf, .u-confirm').length`), 0);

    // The page's confirms are the kit's (`.u-confirm`): the question, what stops, then Cancel and the action.
    const confirm = `document.querySelector('.u-confirm')`;
    const confirmTitle = `${confirm}?.querySelector('.u-sheet-h')?.textContent.trim()`;
    const escapeHere = `(document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))`;
    const onPage = (words) => button(page, words);

    step("Pause: asked once, with what stops; Resume at once");
    // UNIFIED_SPEC 7.12, Projects (Settings 13): Pause, Stop and Archive each ask first and list what stops; Resume
    // and Start act at once. The shipped Pause acted at once.
    await go("Project");
    await app.until(`!!${onPage("Pause")}`);
    await app.run(`${onPage("Pause")}.click()`);
    await app.until(`${confirmTitle} === ${J(`Pause ${pname}?`)}`);
    await app.until(`document.activeElement?.textContent.trim() === 'Cancel' && !!document.activeElement.closest('.u-confirm')`);
    await app.run(`${button(confirm, "Pause")}.click()`);
    assert.ok(await settle(() => projectRow(app.hub, project).state === "paused"), "paused");
    await app.until(`!${confirm}`);
    await app.until(`!!${onPage("Resume")}`);
    await app.run(`${onPage("Resume")}.click()`);
    assert.ok(await settle(() => projectRow(app.hub, project).state === "active"), "resumed");
    assert.equal(await app.run(`document.querySelectorAll('.u-confirm').length`), 0, "no confirmation for a resume");

    step("Stop: asked once, with what stops; Cancel and Escape each back out with nothing stopped");
    await app.until(`!!${onPage("Stop")}`);
    await app.run(`${onPage("Stop")}.click()`);
    await app.until(`${confirmTitle} === ${J(`Stop ${pname}?`)}`);
    await app.until(`document.activeElement?.textContent.trim() === 'Cancel' && !!document.activeElement.closest('.u-confirm')`);
    await app.run(`${button(confirm, "Cancel")}.click()`);
    await app.until(`!${confirm}`);
    await new Promise((r) => setTimeout(r, 300));
    assert.equal(projectRow(app.hub, project).state, "active", "Cancel stops nothing");
    await app.run(`${onPage("Stop")}.click()`);
    await app.until(`document.activeElement?.textContent.trim() === 'Cancel' && !!document.activeElement.closest('.u-confirm')`);
    await app.run(escapeHere);
    await app.until(`!${confirm}`);
    await new Promise((r) => setTimeout(r, 300));
    assert.equal(projectRow(app.hub, project).state, "active", "Escape stops nothing");
    await app.run(`${onPage("Stop")}.click()`);
    await app.until(`${confirmTitle} === ${J(`Stop ${pname}?`)}`);
    await app.until(`[...document.querySelectorAll('.u-confirm .stp-g h2')].some((h) => h.textContent.startsWith('Threads'))`, 15_000);
    assert.equal(await app.run(`document.querySelectorAll('.u-confirm input').length`), 0, "no name to type");
    await app.run(`${button(confirm, "Stop")}.click()`);
    assert.ok(await settle(() => projectRow(app.hub, project).state === "stopped"), "stopped");
    await app.until(`!!${onPage("Start")}`);
    assert.equal(await app.run(`!!${onPage("Pause")}`), false, "no Pause while stopped");
    await app.run(`${onPage("Start")}.click()`);
    assert.ok(await settle(() => projectRow(app.hub, project).state === "active"), "started again");

    step("Archive: asked once, then archived (a project of its own, with nothing running)");
    const made = cmd(app.hub, "project.create", { name: "Spring archive" });
    const other = made?.result?.output?.row?.id ?? made?.output?.row?.id ?? rows(app.hub, "project").find((p) => p.name === "Spring archive")?.id;
    assert.ok(other, `a project to archive: ${J(made)}`);
    await settle(() => !!projectRow(app.hub, other));
    // `project.create` opens a Project setup discussion, its Hive's turn started at once, and archiving stops every
    // thread: it is removed, so nothing else stops here (Stop above has the list with threads in it).
    const setup = projectRow(app.hub, other).setup_thread;
    assert.match(setup ?? "", /^thr_/, "the project names its setup discussion");
    const removed = cmd(app.hub, "thread.remove", { thread: setup });
    assert.ok(removed.ok !== false, J(removed).slice(0, 400));
    assert.ok(await settle(() => !rows(app.hub, "thread").some((t) => t.id === setup)), "its setup discussion removed");
    const oname = projectRow(app.hub, other).name;
    // The list of areas names it under Projects, and its page opens from there.
    await app.until(`[...document.querySelectorAll('.us-side .us-side-row')].some((b) => b.querySelector('.us-side-t')?.textContent.trim() === 'Spring archive')`, 30_000);
    await app.run(`[...document.querySelectorAll('.us-side .us-side-row')].find((b) => b.querySelector('.us-side-t')?.textContent.trim() === 'Spring archive').click()`);
    await app.until(`location.hash === ${J(`#/settings/projects/${other}`)} && ${page}?.querySelector('.u-bar-t')?.textContent === ${J(oname)}`, 15_000);
    await app.until(`!!${onPage("Archive")}`, 30_000);
    // Cancel, then Escape: each closes it with nothing archived.
    for (const how of ["Cancel", "Escape"]) {
      await app.run(`${onPage("Archive")}.click()`);
      await app.until(`document.activeElement?.textContent.trim() === 'Cancel' && !!document.activeElement.closest('.u-confirm')`);
      await app.run(how === "Cancel" ? `${button(confirm, "Cancel")}.click()` : escapeHere);
      await app.until(`!${confirm}`);
      await new Promise((r) => setTimeout(r, 300));
      assert.equal(projectRow(app.hub, other).state, "active", `${how} archives nothing`);
    }
    await app.run(`${onPage("Archive")}.click()`);
    await app.until(`${confirmTitle} === ${J(`Archive ${oname}?`)}`);
    await app.until(`document.querySelector('.u-confirm .stp-n')?.textContent === 'Nothing else stops.'`, 15_000);
    await app.run(`${button(confirm, "Archive")}.click()`);
    assert.ok(await settle(() => projectRow(app.hub, other).state === "archived"), "archived");
    // Archived, the page is left for Settings, and the toast says so.
    await app.until(`!location.hash.includes(${J(other)}) && [...document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-t, [role=status]')].some((t) => t.textContent.includes(${J(`${oname} archived`)}))`, 15_000);
  } finally {
    await app.close();
  }
});

test("on a phone (390), the project's page and roles fit, and the info tip stays inside the window", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "projects", path: [${J(project)}] } })`);
    await app.until(`!!document.querySelector('.main .pjp section.pjs2') && document.querySelectorAll('.main .pjp .ppu .ppr').length > 0`, 20_000);
    await new Promise((r) => setTimeout(r, 300));
    assert.ok(await app.run(`document.documentElement.scrollWidth <= innerWidth + 1 && [...document.querySelectorAll('.main .pjp *')].every((e) => e.getBoundingClientRect().right <= innerWidth + 1 || getComputedStyle(e).position === 'fixed' || e.closest('[data-slot=popover-content], .tipp'))`), "the project's page fits at 390");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "roles" } })`);
    await app.until(`document.querySelectorAll('.main.rlp .rlc').length > 0`);
    await new Promise((r) => setTimeout(r, 300));
    assert.ok(await app.run(`document.documentElement.scrollWidth <= innerWidth + 1 && [...document.querySelectorAll('.main.rlp *')].every((e) => e.getBoundingClientRect().right <= innerWidth + 1 || getComputedStyle(e).position === 'fixed' || e.closest('[data-slot=popover-content], .tipp'))`), "Roles fits at 390");
    await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "projects", path: [${J(project)}] } })`);
    const mark = `document.querySelector('.main .pjp .inf')`;
    await app.until(`!!${mark}`);
    await app.run(`${mark}.scrollIntoView({ block: 'center' })`);
    await app.run(`${mark}.click()`);
    const g = await app.until(`(() => { const g = ${tipGeometry(mark)}; return g.open && g; })()`);
    assert.ok(g.left >= 0 && g.right <= g.vw && g.top >= 0 && g.bottom <= g.vh, `inside the window: ${J(g)}`);
    await app.run(`${mark}.click()`);
    await app.until(`!${tipOpen}`);
  } finally {
    await app.close();
  }
});

test("removing a harness: what it clears, as the hub's cascade does it", async () => {
  const { harnessCascade, clearsAny, onlyIn } = await load("settings/harnessCascade");
  const models = [
    { name: "Solo", names: { harnesses: [{ harness: "Codex", name: "solo" }] } },
    { name: "Both", names: { harnesses: [{ harness: "Codex", name: "both" }, { harness: "Claude Code", name: "both" }] } },
  ];
  assert.deepEqual(onlyIn(models, "codex"), ["Solo"]);
  const of = {
    models,
    roles: [
      { name: "Builder", model: "Solo", fallbacks: [] },
      { name: "Reviewer", model: "Both", fallbacks: [{ model: "Both", harness: "Codex" }], scope: { kind: "project", project: "p1" } },
      { name: "Writer", model: "Both", fallbacks: [] },
    ],
    workspace: { default_model: { model: "Both", harness: "Codex" }, assistant_model: { model: "Both" } },
    dictation: { cleanup: { enabled: true, model: "Solo", harness: "" } },
    threads: [{ state: "running", model: "Solo" }, { state: "running", harness: "Codex" }, { state: "idle", model: "Solo" }, { state: "running", model: "Both" }],
    project: (id) => (id === "p1" ? "Cobalt" : ""),
  };
  const c = harnessCascade("Codex", of);
  assert.deepEqual(c.models, ["Solo"]);
  assert.deepEqual(c.cleared, ["Builder's model", "Reviewer in Cobalt's fallback", "The model new work starts on", "Dictation cleanup"]);
  assert.equal(c.running, 2);
  assert.equal(clearsAny(c), true);
  // Nothing runs on it: one tap.
  const none = harnessCascade("Pi", of);
  assert.equal(clearsAny(none), false);
});

test("Settings, Harnesses: removing one something runs on asks first, saying what is cleared; Cancel keeps it", async (t) => {
  const { harnessCascade, clearsAny } = await load("settings/harnessCascade");
  const app = await openApp({ signal: t.signal });
  try {
    const hub = app.hub;
    const maybe = (kind) => {
      try {
        return rows(hub, kind)[0];
      } catch {
        return undefined;
      }
    };
    const ws = maybe("workspace");
    const dict = maybe("dictation");
    const projects = rows(hub, "project");
    const of = { models: rows(hub, "model"), roles: rows(hub, "role"), workspace: ws, dictation: dict, threads: rows(hub, "thread"), project: (id) => projects.find((p) => p.id === id)?.name ?? "" };
    const added = rows(hub, "harness").filter((h) => h.state !== "available" && !of.roles.some((r) => r.harness === h.name));
    let hit = added.find((h) => clearsAny(harnessCascade(h.name, of)));
    if (!hit) {
      // Nothing runs on any yet: new work is set to start on one, in it.
      const pair = added.map((h) => ({ h, m: of.models.find((m) => (m.names?.harnesses ?? []).some((n) => n.harness === h.name)) })).find((x) => x.m);
      assert.ok(pair, "a harness with a model to start new work on");
      cmd(hub, "workspace.set_default_model", { model: pair.m.name, harness: pair.h.name });
      assert.ok(await settle(() => rows(hub, "workspace")[0]?.default_model?.harness === pair.h.name), "new work starts on it");
      of.workspace = rows(hub, "workspace")[0];
      hit = pair.h;
      assert.ok(clearsAny(harnessCascade(hit.name, of)));
      // The screen has the changed workspace row before Remove is pressed.
      await new Promise((r) => setTimeout(r, 1000));
    }
    step(`Remove ${hit.name}: asked, with what it clears`);
    // Remove is on the harness's own page, not its row: Settings > Models > the harness (`#/settings/models/<harness>`).
    await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "models", path: [${J(hit.name)}] } })`);
    await app.until(`!!document.querySelector('.us-page .hx-rm button')`, 15_000);
    await app.run(`document.querySelector('.us-page .hx-rm button').click()`);
    await app.until(`!!document.querySelector('.pcf .hnpf')`, 10_000);
    const said = await app.run(`document.querySelector('.pcf').textContent`);
    assert.match(said, /Cleared|Running threads/, said);
    assert.doesNotMatch(said, /·|harness\.remove|mdl_|thr_/);
    await app.run(`${button("document.querySelector('.pcf')", "Cancel")}.click()`);
    await app.until(`!document.querySelector('.pcf')`);
    await new Promise((r) => setTimeout(r, 300));
    assert.ok(rows(hub, "harness").some((h) => h.name === hit.name && h.state !== "available"), "Cancel removes nothing");
  } finally {
    await app.close();
  }
});
