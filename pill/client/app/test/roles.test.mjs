// A project's Roles: a page of its own from the sidebar (the old settings tab's address lands there), a flat ledger
// with a row per role as tall as what it says (when to use it two lines until More), how full each role is counted as
// the hub counts it (`running_in_role`: a member's own turn with Hive takes none of its room) with the turns waiting
// for its room, the at-once steps, the kit's sheet to add or edit a role, and the sidebar's Roles row marked only while
// some role is starved.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { addChain } from "./failover-world.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";
import { rolesPage } from "./layout-lint.mjs";
import { chipName, closePicker, openPicker, pickRow } from "./model-picker-ui.mjs";
import { load } from "./ts.mjs";

// Roles as it was is drawn only on a hub that does not offer the redesigned one (`roles/RolesScreen.tsx`): the demo's is
// told to leave that out.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "-roles_ux_v2" });

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const J = JSON.stringify;
const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
  } catch (e) {
    return JSON.parse(String(e.stdout || "{}") || "{}");
  }
};
/** A command as a thread calls it: Hive starts threads in the project's other roles, a member never names one. */
const cmdAs = (hub, name, args, thread) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--as-thread-id", thread, "--data", hub]).toString());
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
const settle = async (ok, ms = 30_000) => {
  for (let i = 0; i < ms / 100 && !ok(); i++) await new Promise((r) => setTimeout(r, 100));
  return ok();
};
const step = (what) => console.log(`step: ${what}`);

const { roleLoads, starved, fill, stepUpFromNoLimit, membersTurn, keyStepsUp } = await load("roles/capacity");
const { inheritedWhere, inheritedParts, inheritedSaid, inheritedAt, whereArgs, compactTarget } = await load("roles/where", { "@pill/sync": 'import { allTargets, targetLabel } from "../../../sync/src/targets";' });

test("where a role runs, inherited: the project's place, else the workspace's, by name; set or cleared as the hub takes it", () => {
  const targets = {
    groups: [
      { kind: "sandbox", name: "Sandbox providers", targets: [{ target: "sandbox:sbx_a", kind: "sandbox", label: "Cloud", available: true }] },
      { kind: "node", name: "Machines (direct)", targets: [{ target: "node:nod_a", kind: "node", label: "MacBook Pro", available: true }] },
    ],
    default: "node:nod_a",
    safest: "sandbox:sbx_a",
  };
  assert.equal(inheritedWhere(targets, { target: "sandbox:sbx_a" }, { default_target: "node:nod_a" }), "Project default (Cloud)");
  assert.equal(inheritedWhere(targets, {}, { default_target: "node:nod_a" }), "Workspace default (MacBook Pro)");
  assert.equal(inheritedWhere(targets, null, null), "Workspace default");
  // A place no longer offered (or targets not read yet) is said by its word alone, never by an id.
  assert.equal(inheritedWhere(null, { target: "vm:nod_gone" }, null), "Project default");
  assert.equal(inheritedWhere(targets, { target: "vm:nod_gone" }, null), "Project default");
  // In two parts for the ledger: a row says the word alone, the strip over the rows says where that is, once.
  assert.deepEqual(inheritedParts(targets, { target: "sandbox:sbx_a" }, null), { word: "Project default", at: "Cloud" });
  assert.deepEqual(inheritedParts(targets, {}, { default_target: "node:nod_a" }), { word: "Workspace default", at: "MacBook Pro" });
  assert.deepEqual(inheritedParts(null, { target: "vm:nod_gone" }, null), { word: "Project default", at: "" });
  assert.equal(inheritedSaid({ word: "Project default", at: "" }), "Project default");
  assert.equal(inheritedAt({ word: "Project default", at: "Cloud" }), "Cloud");
  assert.deepEqual(whereArgs("rol_1", "node:nod_a"), { role: "rol_1", target: "node:nod_a" });
  assert.deepEqual(whereArgs("rol_1", null), { role: "rol_1", clear: ["target"] });
});

test("where a role runs, inherited from an auto chain: the first and how many stand behind it, the order kept beside it, never a sentence", () => {
  const chain = (label) => ({
    groups: [{ kind: "sandbox", name: "Sandbox providers", targets: [{ target: "sandbox:auto", kind: "sandbox", label, available: true }] }],
    default: "sandbox:auto",
    safest: "sandbox:auto",
  });
  // The hub says the chain as its order (crates/proto targets.rs): kept whole as `at`, its parts beside it.
  const hub = (names) => chain(names.join(" → "));
  assert.equal(inheritedWhere(hub(["Home Sandbox", "boat.dev"]), { target: "sandbox:auto" }, null), "Project default (Home Sandbox, +1 failover)");
  assert.equal(inheritedWhere(hub(["Home Sandbox", "boat.dev", "Lab"]), {}, { default_target: "sandbox:auto" }), "Workspace default (Home Sandbox, +2 failovers)");
  assert.equal(compactTarget("Home Sandbox → boat.dev"), "Home Sandbox → boat.dev");
  const parts = inheritedParts(hub(["Home Sandbox", "boat.dev"]), { target: "sandbox:auto" }, null);
  assert.deepEqual(parts, { word: "Project default", at: "Home Sandbox → boat.dev", chain: { primary: "Home Sandbox", failovers: ["boat.dev"], count: 1, full: "Home Sandbox → boat.dev" } });
  assert.equal(inheritedSaid(parts, true), "Project default (Home Sandbox, +1)", "where the word has no room");
  assert.equal(inheritedAt(parts), "Home Sandbox, +1 failover");
  // A provider with an arrow in its own name is one provider still.
  const arrowed = hub(["Rack → Studio", "boat.dev"]);
  arrowed.groups[0].targets.unshift(...["Rack → Studio", "boat.dev"].map((label, i) => ({ target: `sandbox:sbx_${i}`, kind: "sandbox", label, available: true })));
  assert.equal(inheritedWhere(arrowed, { target: "sandbox:auto" }, null), "Project default (Rack → Studio, +1 failover)");
  // A list of providers is never among the targets: the word alone.
  assert.equal(inheritedWhere(arrowed, { target: "sandbox:sbx_0,sbx_1" }, null), "Project default");
  // An older hub's sentence is said the same way.
  const older = (names) => chain(`In order: ${names.join(", then ")}`);
  assert.equal(inheritedWhere(older(["Home Sandbox", "boat.dev"]), { target: "sandbox:auto" }, null), "Project default (Home Sandbox, +1 failover)");
  assert.equal(inheritedWhere(older(["Home Sandbox", "boat.dev", "Lab"]), {}, { default_target: "sandbox:auto" }), "Workspace default (Home Sandbox, +2 failovers)");
  assert.equal(inheritedWhere(older(["boat.dev"]), { target: "sandbox:auto" }, null), "Project default (boat.dev)");
  // Any other label, sentence-like or not, stands as the hub says it.
  assert.equal(compactTarget("Cloud"), "Cloud");
  assert.equal(compactTarget("Rowan's MacBook Pro, then more"), "Rowan's MacBook Pro, then more");
  assert.equal(compactTarget(""), "");
});

test("a role's load is the hub's count: running threads, a member's own turn with Hive aside, and the turns waiting for its room", () => {
  const roles = [
    { id: "hive", name: "hive", project_role: "hive", at_once: 2 },
    { id: "wh", name: "workhorse", project_role: "workhorse", at_once: 2 },
    { id: "rv", name: "reviewer", at_once: null },
    { id: "zero", name: "odd", at_once: 0 },
  ];
  const threads = [
    // Hive: a member talking with it takes none of its room; an agent's turn does.
    { id: "h1", role: "hive", state: "running", turn_by: { kind: "member", member: "m" } },
    { id: "h2", role: "hive", state: "running", turn_by: { kind: "thread", thread: "x" } },
    { id: "h3", role: "hive", state: "running" },
    // Workhorse: a member's own turn counts there, as the hub counts it for any role but Hive.
    { id: "w1", role: "wh", state: "running", turn_by: { kind: "member", member: "m" } },
    { id: "w2", role: "wh", state: "running" },
    { id: "w3", role: "wh", state: "queued" },
    { id: "w4", role: "wh", state: "idle" },
    { id: "r1", role: "rv", state: "running" },
    // Another project's role, and no role: not these.
    { id: "o1", role: "elsewhere", state: "running" },
    { id: "o2", role: null, state: "running" },
  ];
  const queue = [
    { who: { kind: "thread", thread: "w3" }, waits_for: { kind: "role", role: "wh" } },
    { who: { kind: "thread", thread: "w5" }, waits_for: { kind: "role", role: "wh" } },
    { who: { kind: "thread", thread: "w6" }, waits_for: { kind: "place", place: "p" } },
    { who: { kind: "thread", thread: "o3" }, waits_for: { kind: "role", role: "elsewhere" } },
  ];
  const loads = roleLoads(roles, threads, queue);
  assert.deepEqual({ ...loads.get("hive") }, { role: "hive", used: 2, atOnce: 2, waiting: 0, full: true });
  assert.deepEqual({ ...loads.get("wh") }, { role: "wh", used: 2, atOnce: 2, waiting: 2, full: true });
  assert.deepEqual({ ...loads.get("rv") }, { role: "rv", used: 1, atOnce: null, waiting: 0, full: false });
  // A limit under one is none, as the hub never holds a role to it.
  assert.deepEqual({ ...loads.get("zero") }, { role: "zero", used: 0, atOnce: null, waiting: 0, full: false });
  assert.equal(loads.has("elsewhere"), false);
  assert.equal(membersTurn({ turn_by: { kind: "member", member: "m" } }), true);
  assert.equal(membersTurn({ turn_by: { kind: "hub" } }), false);
  assert.equal(membersTurn({}), false);

  // The bar: none without a limit, never past full.
  assert.equal(fill(loads.get("rv")), null);
  assert.equal(fill(loads.get("wh")), 1);
  assert.equal(fill({ used: 5, atOnce: 2 }), 1);
  assert.equal(fill({ used: 1, atOnce: 4 }), 0.25);
});

test("the sidebar's Roles row speaks only when a role is starved, and names each starved role", () => {
  const roles = [
    { id: "wh", name: "workhorse" },
    { id: "rv", name: "reviewer" },
    { id: "hv", name: "hive" },
  ];
  const name = (r) => r.name[0].toUpperCase() + r.name.slice(1);
  const full = new Map([
    ["wh", { role: "wh", used: 6, atOnce: 6, waiting: 0, full: true }],
    ["rv", { role: "rv", used: 1, atOnce: 4, waiting: 0, full: false }],
  ]);
  // Full with nothing waiting: quiet.
  assert.deepEqual(starved(roles, full, name), { waiting: 0, title: "", said: "" });
  const starving = new Map([
    ["wh", { role: "wh", used: 6, atOnce: 6, waiting: 3, full: true }],
    ["rv", { role: "rv", used: 4, atOnce: 4, waiting: 1, full: true }],
    ["hv", { role: "hv", used: 1, atOnce: null, waiting: 0, full: false }],
  ]);
  // On hover the counts as a pointer reads them; to a screen reader in words ("6 of 6", never "6 slash 6").
  assert.deepEqual(starved(roles, starving, name), {
    waiting: 4,
    title: "Workhorse 6/6, 3 waiting\nReviewer 4/4, 1 waiting",
    said: "Workhorse 6 of 6 active, 3 waiting; Reviewer 4 of 4 active, 1 waiting",
  });
  // A wait left from before a role's limit was cleared: how many run, never a limit it has not got.
  const unlimited = new Map([["hv", { role: "hv", used: 2, atOnce: null, waiting: 1, full: false }]]);
  assert.deepEqual(starved(roles, unlimited, name), { waiting: 1, title: "Hive 2 active, 1 waiting", said: "Hive 2 active, 1 waiting" });
});

test("a step up from no limit starts from what runs now, never cutting a busy role short; nothing steps down from it", () => {
  assert.equal(stepUpFromNoLimit(0), 1);
  assert.equal(stepUpFromNoLimit(5), 6);
  // No limit is the floor: only the up keys leave it. Down keys stay there, as − does, so it never loops back to 1;
  // End (the field's maximum) and any other key step nowhere.
  for (const k of ["ArrowUp", "PageUp"]) assert.equal(keyStepsUp(k), true);
  for (const k of ["ArrowDown", "PageDown", "Home", "End", "Enter", "a", undefined]) assert.equal(keyStepsUp(k), false);
});

test("Roles against a real hub: the sidebar row and its starved mark, the old address, the ledger and the live readout", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const project = app.world.projects[0];
    const rolesRow = `[...document.querySelectorAll('.col .row')].find((b) => b.querySelector('.one')?.textContent.trim() === 'Roles')`;
    const card = (name) => `[...document.querySelectorAll('.rlp .rlc')].find((li) => li.querySelector('.rlh > b')?.textContent === ${J(name)})`;

    step("Roles is a row of the project's sidebar, not a settings tab");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`!!${rolesRow}`);
    await app.run(`${rolesRow}.click()`);
    await app.until(`location.hash.endsWith('/roles') && !!document.querySelector('.main.rlp') && ${rolesRow}.getAttribute('aria-current') === 'true'`);
    assert.equal(await app.run(`document.querySelector('.main.rlp h1')?.textContent.trim()`), "Roles");
    // The project's settings: one page in Settings (UNIFIED_SPEC 7.12, `#/settings/projects/<project>`), no tabs; Roles
    // is neither a tab nor a section of it, nor a row or button there.
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "settings" } })`);
    const settingsPage = `document.querySelector('.main .pjp')`;
    await app.until(`location.hash === ${J(`#/settings/projects/${project}`)} && ${settingsPage}?.querySelectorAll('section > h2').length > 0`);
    assert.equal(await app.run(`document.querySelectorAll('.main .psn .mi').length`), 0, "no tabs");
    const heads = await app.run(`[...${settingsPage}.querySelectorAll('section > h2')].map((h) => h.textContent.trim())`);
    assert.ok(!heads.includes("Roles"), `no Roles section: ${J(heads)}`);
    assert.ok(!(await app.run(`[...${settingsPage}.querySelectorAll('button, a[href], [role=tab]')].some((m) => m.textContent.trim() === 'Roles')`)), "no Roles tab");

    step("the old Roles tab's address lands on the Roles page, written over");
    await app.run(`location.hash = ${J(`#/p/${encodeURIComponent(project)}/settings/Roles`)}`);
    await app.until(`location.hash === ${J(`#/p/${encodeURIComponent(project)}/roles`)} && !!document.querySelector('.main.rlp')`);

    step("a role's when to use it: two lines until More, the row no taller than what it holds");
    const tester = rows(app.hub, "role").find((r) => r.name === "Tester" && r.scope?.project === project);
    assert.ok(tester, "the demo's Tester role");
    const long = "Takes every change that touches payments, payouts or the bank file encoder, before merge. ".repeat(6).trim();
    cmd(app.hub, "role.update", { role: tester.id, text: long });
    await app.until(`${card("Tester")}?.querySelector('.rl-desc')?.textContent === ${J(long)}`);
    await app.until(`!!${card("Tester")}.querySelector('.rl-more')`);
    /** A row's height, and what its cells take (the tallest of them, top to bottom) with its own padding. */
    const rowBox = (expr) => `(() => { const c = ${expr}, r = c.getBoundingClientRect(), cs = getComputedStyle(c), kids = [...c.children].map((k) => k.getBoundingClientRect()).filter((k) => k.height > 0); return { h: Math.round(r.height), content: Math.round(Math.max(...kids.map((k) => k.bottom)) - Math.min(...kids.map((k) => k.top)) + parseFloat(cs.paddingTop) + parseFloat(cs.paddingBottom) + parseFloat(cs.borderTopWidth)) }; })()`;
    const shut = await app.run(`(() => { const c = ${card("Tester")}, d = c.querySelector('.rl-desc'); return { lines: Math.round(d.getBoundingClientRect().height / parseFloat(getComputedStyle(d).lineHeight)), more: c.querySelector('.rl-more').textContent.trim(), said: c.querySelector('.rl-more').getAttribute('aria-expanded') }; })()`);
    const shutRow = await app.run(rowBox(card("Tester")));
    assert.equal(shut.lines, 2, J(shut));
    // The cut is the eye's alone (the whole text is in the page for a screen reader): no disclosure state to claim.
    assert.deepEqual([shut.more, shut.said], ["More", null]);
    // Its name starts with the word it shows (WCAG 2.5.3, label in name), so "click More" by voice finds it.
    assert.equal(await app.run(`${card("Tester")}.querySelector('.rl-more').getAttribute('aria-label')`), "More of when to use Tester");
    assert.ok(shutRow.h <= shutRow.content + 1, `a stretched row: ${J(shutRow)}`);
    await app.run(`${card("Tester")}.querySelector('.rl-more').click()`);
    await app.until(`${card("Tester")}.querySelector('.rl-more').textContent.trim() === 'Show less'`);
    assert.equal(await app.run(`${card("Tester")}.querySelector('.rl-more').getAttribute('aria-label')`), "Show less of when to use Tester");
    assert.ok(await app.run(`${card("Tester")}.querySelector('.rl-desc').getBoundingClientRect().height > ${shut.lines} * 20 + 1`), "More shows it all");
    await app.run(`${card("Tester")}.querySelector('.rl-more').click()`);
    await app.until(`${card("Tester")}.querySelector('.rl-more').textContent.trim() === 'More'`);
    // A short one has no More.
    cmd(app.hub, "role.update", { role: tester.id, text: "Flaky tests." });
    await app.until(`${card("Tester")}?.querySelector('.rl-desc')?.textContent === 'Flaky tests.' && !${card("Tester")}.querySelector('.rl-more')`);

    step("a flat ledger at 1440: one row per role, no card, each control's box on its head's edge, never in the gutter");
    const ledger = await app.run(`(() => {
      const hd = document.querySelector('.rlp .rl-hd');
      const inner = (e) => { const r = e.getBoundingClientRect(), cs = getComputedStyle(e); return r.left + parseFloat(cs.borderLeftWidth) + parseFloat(cs.paddingLeft); };
      const heads = [...hd.children].map((h) => ({ t: h.textContent.trim(), x: h.getBoundingClientRect().left, words: inner(h) }));
      const head = (t) => heads.find((h) => h.t === t);
      const d = (a, b) => Math.round((a - b) * 10) / 10;
      const rows = [...document.querySelectorAll('.rlp .rlg > .rlc')].map((c) => {
        const cs = getComputedStyle(c), chip = c.querySelector('.rlm .u-mp-chip'), sel = c.querySelector('.rl-at select');
        return {
          name: c.querySelector('.rlh > b').textContent,
          // Each control's outer box on its column's start edge (the head's box), never pulled into the gutter.
          model: d(chip.getBoundingClientRect().left, head('Model').x),
          where: d(c.querySelector('.rl-at > .ptkw').getBoundingClientRect().left, head('Runs on').x),
          select: d(sel.getBoundingClientRect().left, head('Runs on').x),
          load: d(c.querySelector('.rl-ld').getBoundingClientRect().left, head('Capacity').x),
          stepper: d(c.querySelector('.rl-ao.nst').getBoundingClientRect().left, head('Capacity').x),
          name0: d(c.querySelector('.rlh > b').getBoundingClientRect().left, c.querySelector('.rlb').getBoundingClientRect().left),
          // Every head stands on its pill's painted start edge (no inset of its own), the head's words on the pill's.
          modelHead: d(head('Model').words, chip.getBoundingClientRect().left),
          whereHead: d(head('Runs on').words, sel.getBoundingClientRect().left),
          capHead: d(head('Capacity').words, c.querySelector('.rl-ao.nst').getBoundingClientRect().left),
          // Each pill is drawn at rest (a flat quiet fill, no ring), so its edge is the one the eye finds.
          bare: [['model', chip], ['place', sel], ['stepper', c.querySelector('.rl-ao.nst')]].filter(([, e]) => { const s = getComputedStyle(e); return s.backgroundColor === 'rgba(0, 0, 0, 0)' || s.boxShadow !== 'none'; }).map(([k]) => k),
          card: cs.backgroundColor !== 'rgba(0, 0, 0, 0)' || parseFloat(cs.borderTopLeftRadius) > 0,
        };
      });
      const add = [...document.querySelectorAll('.rlp .rlp-acts > .btn.rl-add')].map((b) => { const s = getComputedStyle(b); return { fill: s.backgroundColor, ring: s.boxShadow }; });
      return { heads: heads.map((h) => h.t), rows, add };
    })()`);
    assert.deepEqual(ledger.heads, ["Role", "Model", "Runs on", "Capacity"]);
    assert.ok(ledger.rows.length >= 3, J(ledger));
    // Add manually: a flat quiet pill, never a hairline ring round bare words.
    assert.equal(ledger.add.length, 1, J(ledger.add));
    assert.ok(ledger.add[0].fill !== "rgba(0, 0, 0, 0)" && ledger.add[0].ring === "none", `Add manually ${J(ledger.add)}`);
    for (const r of ledger.rows) {
      for (const k of ["model", "where", "select", "load", "stepper", "name0"]) assert.ok(Math.abs(r[k]) <= 0.5, `${r.name}: the ${k} box is ${r[k]}px off its column's start edge ${J(r)}`);
      for (const k of ["modelHead", "whereHead", "capHead"]) assert.ok(Math.abs(r[k]) <= 0.5, `${r.name}: the ${k} is ${r[k]}px off its pill's start edge ${J(r)}`);
      assert.deepEqual(r.bare, [], `${r.name}: a pill bare at rest or ringed ${J(r)}`);
      assert.equal(r.card, false, `${r.name}: drawn as a card`);
    }

    step("a row opened with More grows alone: the rows around it keep their height");
    const hive = rows(app.hub, "role").find((r) => r.project_role === "hive" && r.scope?.project === project);
    const hiveName = hive.name[0].toUpperCase() + hive.name.slice(1);
    const hiveText = hive.text ?? null;
    cmd(app.hub, "role.update", { role: hive.id, text: long });
    // Its own words may be cut already (a More of their own): wait for the long ones, then their More.
    await app.until(`${card(hiveName)}?.querySelector('.rl-desc')?.textContent === ${J(long)} && !!${card(hiveName)}.querySelector('.rl-more')`);
    const heights = `[...document.querySelectorAll('.rlp .rlg > .rlc')].map((c) => [c.querySelector('.rlh > b').textContent, Math.round(c.getBoundingClientRect().height)])`;
    const before = Object.fromEntries(await app.run(heights));
    await app.run(`${card(hiveName)}.querySelector('.rl-more').click()`);
    await app.until(`${card(hiveName)}.querySelector('.rl-more').textContent.trim() === 'Show less'`);
    const after = Object.fromEntries(await app.run(heights));
    for (const [name, h] of Object.entries(after)) if (name !== hiveName) assert.equal(h, before[name], `${name} changed as ${hiveName} opened: ${J({ before, after })}`);
    assert.ok(after[hiveName] > before[hiveName] + 60, `the open row shows all its words: ${J({ before, after })}`);
    const openRow = await app.run(rowBox(card(hiveName)));
    assert.ok(openRow.h <= openRow.content + 1, `the open row stretched: ${J(openRow)}`);
    cmd(app.hub, "role.update", hiveText ? { role: hive.id, text: hiveText } : { role: hive.id, clear: ["text"] });

    step("no limit reads as no limit: the empty field's words, no meter and no hairline, its count in words");
    cmd(app.hub, "role.update", { role: hive.id, clear: ["at_once"] });
    await app.until(`${card(hiveName)}?.querySelector('.rl-ao input')?.value === '' && !${card(hiveName)}.querySelector('[data-slot=meter]')`);
    assert.equal(await app.run(`${card(hiveName)}.querySelector('.rl-ao input').placeholder`), "No limit");
    assert.equal(await app.run(`!!${card(hiveName)}.querySelector('.rl-tr.rl-open')`), true, "the meter's place, kept with nothing in it");
    assert.equal(await app.run(`getComputedStyle(${card(hiveName)}.querySelector('.rl-tr.rl-open')).backgroundColor`), "rgba(0, 0, 0, 0)", "no hairline under the figures");
    assert.match(await app.run(`${card(hiveName)}.querySelector('.rl-ld > span').textContent.trim()`), /^\d+ active$/);

    step("starved: at once 1, one turn running and one waiting for the role's room");
    // Tester runs on Sonnet 5.5, which an account of the demo serves (nothing serves Opus 5.5: a turn on it waits for
    // the model, not the role).
    const hiveRole = rows(app.hub, "role").find((r) => r.project_role === "hive" && r.scope?.project === project);
    // The demo's places are full of its own running threads: room there, so the role's limit is what holds a turn.
    for (const place of rows(app.hub, "place")) cmd(app.hub, "place.update", { place: place.id, at_once: 64 });
    const updated = cmd(app.hub, "role.update", { role: tester.id, at_once: 1, model: "Sonnet 5.5", harness: "claude-code" });
    assert.ok(await settle(() => rows(app.hub, "role").find((r) => r.id === tester.id)?.at_once === 1), `Tester updated: ${J(updated)}`);
    // Now there is a limit, there is a meter: an idle role's is told from the rule between two rows by its tone.
    await app.until(`!!document.querySelector('.rlp .rl-bar .rl-tr')`, 10_000);
    const thin = (c) => Number(c.match(/(?:\/ |rgba\(\d+, \d+, \d+, )([\d.]+)\)$/)?.[1]);
    const tones = await app.run(`[getComputedStyle(document.querySelector('.rlp .rl-bar .rl-tr')).backgroundColor, getComputedStyle(document.querySelector('.rlp .rlc + .rlc')).borderTopColor]`);
    assert.ok(thin(tones[0]) >= thin(tones[1]) + 0.05, `the meter's track and a row's rule: ${J(tones)}`);
    const discussion = rows(app.hub, "thread").find((t) => t.project === project && t.role === hiveRole?.id && t.state !== "archived");
    assert.ok(discussion, "a Hive discussion to start Tester's threads from");
    const threads = ["Payout retries", "Bank file names"].map((title) => {
      const out = cmdAs(app.hub, "thread.create", { project, title, role: tester.id }, discussion.id);
      const id = madeId(out);
      assert.ok(id, `${title} made: ${J(out)}`);
      return id;
    });
    const sent = threads.map((thread) => cmd(app.hub, "thread.send", { thread, text: "Run the payout tests." }));
    const hubLoad = () => {
      const running = rows(app.hub, "thread").filter((t) => t.role === tester.id && t.state === "running").length;
      const waiting = rows(app.hub, "queue_entry").filter((e) => e.waits_for?.kind === "role" && e.waits_for.role === tester.id).length;
      return { running, waiting };
    };
    const timeline = [];
    const ok = await settle(() => {
      const l = hubLoad();
      if (timeline.length < 6) timeline.push([l, rows(app.hub, "thread").filter((t) => threads.includes(t.id)).map((t) => t.state).join(","), rows(app.hub, "queue_entry").filter((e) => threads.includes(e.who?.thread)).map((e) => J(e.waits_for)).join(",")]);
      return l.running === 1 && l.waiting >= 1;
    });
    if (!ok) console.log("timeline", J(timeline).slice(0, 4000));
    const mine = () => ({
      sent,
      threads: rows(app.hub, "thread").filter((t) => threads.includes(t.id)).map((t) => ({ state: t.state, turn: t.turn, role: t.role, model: t.model, queued: t.queued?.length, last: t.last_turn })),
      queue: rows(app.hub, "queue_entry").filter((e) => threads.includes(e.who?.thread)),
      role: rows(app.hub, "role").find((r) => r.id === tester.id),
    });
    assert.ok(ok, `the hub never held a turn for Tester's room: ${J(hubLoad())} ${J(mine()).slice(0, 3000)}`);
    const want = hubLoad();
    // The row says what the hub counts: in figures for the eye, in words for a screen reader (the meter's value).
    await app.until(`${card("Tester")}?.querySelector('.rl-ld > span')?.textContent === '1 / 1'`);
    const ld = await app.run(`[...${card("Tester")}.querySelectorAll('.rl-ld > *')].map((e) => e.textContent.trim())`);
    assert.deepEqual(ld, ["1 / 1", `${want.waiting} waiting`]);
    assert.equal(await app.run(`${card("Tester")}.querySelector('[data-slot=meter]')?.getAttribute('aria-valuenow')`), "1");
    assert.equal(await app.run(`${card("Tester")}.querySelector('[data-slot=meter]')?.getAttribute('aria-valuetext')`), `1 of 1 active, at capacity, ${want.waiting} waiting`);
    assert.equal(await app.run(`${card("Tester")}.hasAttribute('data-full')`), true, "at capacity");
    // The strip says the turns waiting across every role, in the fault colour.
    await app.until(`/^\\d+ waiting$/.test(document.querySelector('.rlp .rl-sum-wait')?.textContent.trim() ?? '')`);
    assert.ok(Number.parseInt(await app.run(`document.querySelector('.rlp .rl-sum-wait').textContent`), 10) >= want.waiting);
    // The sidebar's row: the layers mark and the turns waiting, named on hover.
    await app.until(`!!${rolesRow}.querySelector('.mk.lyr use, .mk.lyr svg')`);
    const side = await app.run(`({ count: ${rolesRow}.querySelector('.rc')?.firstChild?.textContent, said: ${rolesRow}.querySelector('.rc .sr')?.textContent, rowTitle: ${rolesRow}.getAttribute('title'), titles: [...${rolesRow}.querySelectorAll('[title]')].map((e) => e.getAttribute('title')), mark: !!${rolesRow}.querySelector('.mk.lyr') })`);
    // On hover over the words, the count or the mark; said once, in words, by the count (the button has no title).
    assert.deepEqual(side, { count: String(want.waiting), said: ` waiting: Tester 1 of 1 active, ${want.waiting} waiting`, rowTitle: null, titles: Array(3).fill(`Tester 1/1, ${want.waiting} waiting`), mark: true });

    step("the + step raises at once in place; with room, nothing waits and the row goes quiet even at capacity");
    const more = `${card("Tester")}.querySelector('[aria-label="More Tester threads at once"]')`;
    const fewer = `${card("Tester")}.querySelector('[aria-label="Fewer Tester threads at once"]')`;
    const field = `${card("Tester")}.querySelector('.rl-ao input')`;
    /** A real press and release, as a mouse makes them. */
    const press = async (sel) => {
      await app.run(`${sel}.scrollIntoView({ block: 'center' })`);
      const at = await app.run(`(() => { const r = ${sel}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y });
      await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: at.x, y: at.y, button: "left", buttons: 1, clickCount: 1 });
      await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: at.x, y: at.y, button: "left", buttons: 0, clickCount: 1 });
    };
    /** A real key, down and up, in the focused field. */
    const key = async (k, vk) => {
      for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: k, code: k, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk });
    };
    const testerAtOnce = () => rows(app.hub, "role").find((r) => r.id === tester.id)?.at_once ?? null;
    await press(more);
    assert.ok(await settle(() => rows(app.hub, "role").find((r) => r.id === tester.id)?.at_once === 2), `at once raised: ${J(rows(app.hub, "role").find((r) => r.id === tester.id))}`);
    assert.ok(await settle(() => hubLoad().waiting === 0 && hubLoad().running === 2), `the waiting turn admitted: ${J(hubLoad())}`);
    await app.until(`${card("Tester")}.querySelector('.rl-ld > span')?.textContent === '2 / 2'`);
    assert.deepEqual(await app.run(`[...${card("Tester")}.querySelectorAll('.rl-ld > *')].map((e) => e.textContent.trim())`), ["2 / 2"]);
    assert.equal(await app.run(`${card("Tester")}.querySelector('[data-slot=meter]')?.getAttribute('aria-valuetext')`), "2 of 2 active, at capacity");
    await app.until(`!${rolesRow}.querySelector('.mk') && !${rolesRow}.querySelector('.rc') && !${rolesRow}.querySelector('[title]')`);

    step("− at 1 steps to no limit: the limit cleared, the field empty, no bar");
    await app.run(`(() => { const p = __pill.the(); if (p.__spy) return true; const o = p.send.bind(p); p.__spy = true; window.__sent = []; p.send = (n, a, x) => { window.__sent.push([n, a]); return o(n, a, x); }; return true; })()`);
    /** Steps Tester down to no limit, a press at a time. */
    const toNoLimit = async () => {
      for (let i = 0; i < 8 && testerAtOnce() !== null; i++) {
        const was = testerAtOnce();
        await press(fewer);
        assert.ok(await settle(() => testerAtOnce() !== was, 10_000), `a − press from ${was} kept: ${J(rows(app.hub, "role").find((r) => r.id === tester.id))}`);
      }
      assert.equal(testerAtOnce(), null, "no limit at last");
      await app.until(`${field}.value === '' && !${card("Tester")}.querySelector('[data-slot=meter]')`);
    };
    await toNoLimit();
    const cleared = await app.run(`window.__sent.filter(([n, a]) => n === 'role.update' && a.role === ${J(tester.id)} && a.clear)`);
    assert.deepEqual(cleared.map(([, a]) => a.clear), [["at_once"]], J(cleared));
    assert.equal(await app.run(`${field}.placeholder`), "No limit");

    step("at no limit − is off: a press or a held − stays there, never looping back to 1");
    assert.equal(await app.run(`${fewer}.disabled`), true, "− at no limit");
    assert.equal(await app.run(`${fewer}.hasAttribute('data-disabled')`), true);
    assert.equal(await app.run(`${more}.disabled`), false, "+ at no limit");
    await press(fewer);
    await new Promise((r) => setTimeout(r, 800));
    assert.equal(testerAtOnce(), null, "− from no limit set a limit");
    assert.equal(await app.run(`${field}.value`), "");

    step("a held − from 2 steps down to no limit and stops there: one clear, never back to 1");
    cmd(app.hub, "role.update", { role: tester.id, at_once: 2 });
    await app.until(`${field}.value === '2' && ${fewer}.disabled === false`);
    await app.run(`window.__sent.length = 0`);
    await app.run(`${fewer}.scrollIntoView({ block: 'center' })`);
    const held = await app.run(`(() => { const r = ${fewer}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...held });
    await app.send("Input.dispatchMouseEvent", { type: "mousePressed", ...held, button: "left", buttons: 1, clickCount: 1 });
    // Past the hold's first delay (400 ms) and several repeats.
    await new Promise((r) => setTimeout(r, 1500));
    await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", ...held, button: "left", buttons: 0, clickCount: 1 });
    assert.ok(await settle(() => testerAtOnce() === null, 10_000), `a held − from 2: ${testerAtOnce()}`);
    await app.until(`${field}.value === '' && ${fewer}.disabled`);
    await new Promise((r) => setTimeout(r, 800));
    assert.equal(testerAtOnce(), null, "a held − looped back to a limit");
    assert.deepEqual(await app.run(`window.__sent.filter(([n, a]) => n === 'role.update' && a.role === ${J(tester.id)}).map(([, a]) => a.clear ?? a.at_once)`), [["at_once"]]);

    step("a key from no limit: up keys step from what runs now; down keys and End stay at no limit");
    const running = () => hubLoad().running;
    for (const [k, vk] of [["ArrowUp", 38], ["PageUp", 33]]) {
      await app.run(`${field}.focus()`);
      const before = running();
      await key(k, vk);
      assert.ok(await settle(() => testerAtOnce() !== null, 10_000), `${k} from no limit kept nothing`);
      const after = running();
      const got = testerAtOnce();
      const allowed = new Set([before, after].map((u) => stepUpFromNoLimit(u)));
      assert.ok(allowed.has(got), `${k} from no limit with ${before}..${after} running set ${got}, not ${[...allowed]}`);
      // Off no limit, − is on again.
      await app.until(`${fewer}.disabled === false`);
      await toNoLimit();
    }
    for (const [k, vk] of [["ArrowDown", 40], ["PageDown", 34], ["Home", 36], ["End", 35]]) {
      await app.run(`${field}.focus()`);
      await key(k, vk);
      await new Promise((r) => setTimeout(r, 800));
      assert.equal(testerAtOnce(), null, `${k} from no limit set a limit`);
      assert.equal(await app.run(`${field}.value`), "", `${k} from no limit`);
    }
    // Typing leaves it too, and a typed 0 clears the limit again.
    await app.run(`(() => { const i = ${field}; i.focus(); i.value = '3'; i.dispatchEvent(new Event('input', { bubbles: true })); i.blur(); })()`);
    assert.ok(await settle(() => testerAtOnce() === 3, 10_000), `typed 3 from no limit: ${testerAtOnce()}`);
    await app.until(`${field}.value === '3' && ${fewer}.disabled === false`);
    await app.run(`window.__sent.length = 0`);
    await app.run(`(() => { const i = ${field}; i.focus(); i.value = '0'; i.dispatchEvent(new Event('input', { bubbles: true })); i.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); })()`);
    assert.ok(await settle(() => testerAtOnce() === null, 10_000), `typed 0: ${testerAtOnce()}`);
    await app.until(`${field}.value === '' && ${fewer}.disabled`);
    assert.deepEqual(await app.run(`window.__sent.filter(([n, a]) => n === 'role.update' && a.role === ${J(tester.id)}).map(([, a]) => a.clear ?? a.at_once)`), [["at_once"]]);

    step("Hive's count leaves out a member's own turns, as the hub does");
    const hiveRunning = () => rows(app.hub, "thread").filter((t) => t.role === hive.id && t.state === "running" && t.turn_by?.kind !== "member").length;
    const hiveSays = `${card(hive.name[0].toUpperCase() + hive.name.slice(1))}.querySelector('.rl-ld > span').textContent.trim()`;
    await app.until(`!!${card(hive.name[0].toUpperCase() + hive.name.slice(1))}?.querySelector('.rl-ld')`);
    // The demo's turns end while this reads, and the page hears of each a moment after the hub: both read again until
    // they agree, never one read of each from either side of a turn's end.
    let hiveHub, hiveWords;
    for (const by = Date.now() + 10_000; ; await new Promise((r) => setTimeout(r, 100))) {
      hiveHub = hiveRunning();
      hiveWords = await app.run(hiveSays);
      if (hiveWords.startsWith(`${hiveHub} `) || Date.now() > by) break;
    }
    assert.ok(hiveWords.startsWith(`${hiveHub} `), `Hive: ${hiveWords} against the hub's ${hiveHub}, still apart after 10 s`);

    step("Dark and Light: no orange, no dots, no mid-dots on the page or the sidebar's Roles row");
    // The layout lint's floors, on the page and the row: no orange hue in any colour drawn, no small round filled
    // mark (a status dot), and no mid-dot in the words.
    const floors = `(() => {
      const rgba = (c) => (c.match(/[\\d.]+/g) || []).map(Number);
      const orange = (c) => { const [r, g, b, a = 1] = rgba(c); if (r === undefined || a < 0.15) return false; const x = Math.max(r, g, b) / 255, n = Math.min(r, g, b) / 255, l = (x + n) / 2, d = x - n; if (!d) return false; const s = d / (1 - Math.abs(2 * l - 1)); let h = x === r / 255 ? ((g - b) / 255 / d) % 6 : x === g / 255 ? (b - r) / 255 / d + 2 : (r - g) / 255 / d + 4; h = (h * 60 + 360) % 360; return h >= 8 && h <= 50 && s >= 0.45 && l >= 0.22 && l <= 0.82; };
      const els = [...document.querySelectorAll('.main.rlp *'), ...${rolesRow}.querySelectorAll('*')].filter((e) => !e.closest('canvas, .rls'));
      const bad = { orange: [], dots: [], mid: [] };
      for (const e of els) {
        const cs = getComputedStyle(e);
        for (const p of ['color', 'background-color', 'border-top-color', 'fill', 'stroke']) if (orange(cs.getPropertyValue(p))) bad.orange.push(e.className + ' ' + p);
        const r = e.getBoundingClientRect();
        if (r.width > 0 && r.width <= 12 && r.height <= 12 && Math.abs(r.width - r.height) < 1 && parseFloat(cs.borderTopLeftRadius) >= r.width / 2 - 0.5 && rgba(cs.backgroundColor)[3] !== 0 && cs.backgroundColor !== 'rgba(0, 0, 0, 0)') bad.dots.push(e.className);
      }
      if ((document.querySelector('.main.rlp').textContent + ${rolesRow}.textContent).includes('\u00b7')) bad.mid.push('·');
      return bad;
    })()`;
    for (const mode of ["Dark", "Light"]) {
      await app.run(`document.querySelector('.scr').dataset.mode = ${J(mode === "Dark" ? "ink" : "paper")}; document.documentElement.dataset.mode = ${J(mode === "Dark" ? "ink" : "paper")}`);
      await new Promise((r) => setTimeout(r, 300));
      assert.deepEqual(await app.run(floors), { orange: [], dots: [], mid: [] }, `${mode}: the page's floors`);
    }
  } finally {
    await app.close();
  }
});

test("where a role runs against a real hub: one read for the page, a picker on every row and in the sheet, set and cleared in place", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const project = app.world.projects[0];
    const card = (name) => `[...document.querySelectorAll('.rlp .rlc')].find((li) => li.querySelector('.rlh > b')?.textContent === ${J(name)})`;
    const roleOf = (id) => rows(app.hub, "role").find((r) => r.id === id);
    const tester = rows(app.hub, "role").find((r) => r.name === "Tester" && r.scope?.project === project);
    const hive = rows(app.hub, "role").find((r) => r.project_role === "hive" && r.scope?.project === project);
    assert.ok(tester && hive, "the demo's Tester and the project's Hive");
    const hiveName = hive.name[0].toUpperCase() + hive.name.slice(1);

    step("one places.targets read for the whole page, however many rows");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.run(`(() => { const p = __pill.the(); window.__reads = []; window.__sent = []; if (!p.__whereSpy) { p.__whereSpy = true; const r = p.read.bind(p), s = p.send.bind(p); p.read = (n, a) => { window.__reads.push([n, a]); return r(n, a); }; p.send = (n, a, x) => { window.__sent.push([n, a]); return s(n, a, x); }; } return true; })()`);
    await app.run(`location.hash = ${J(`#/p/${encodeURIComponent(project)}/roles`)}`);
    await app.until(`document.querySelectorAll('.rlp .rlc .rl-at select').length >= 3 && [...document.querySelectorAll('.rlp .rlc .rl-at select option')].length > 3`, 20_000);
    await new Promise((r) => setTimeout(r, 600));
    const pickers = await app.run(`document.querySelectorAll('.rlp .rlc .rl-at select').length`);
    const reads = await app.run(`window.__reads.filter(([n]) => n === 'places.targets').map(([, a]) => a)`);
    assert.ok(reads.length >= 1 && reads.length < pickers, `${reads.length} reads for ${pickers} pickers: ${J(reads)}`);
    assert.ok(reads.every((a) => a.project === project && !a.thread), J(reads));

    step("a project's own roles (Hive) and its custom ones (Tester) each have one, inheriting by name");
    for (const name of [hiveName, "Tester"]) {
      const at = await app.run(`(() => { const s = ${card(name)}?.querySelector('.rl-at select'); return s ? { value: s.value, none: s.options[0]?.textContent, label: s.getAttribute('aria-label') } : null; })()`);
      assert.ok(at, `${name} has a picker`);
      assert.equal(at.value, "", `${name} inherits`);
      // The word alone in a row: the strip over the rows says where that is, once.
      assert.match(at.none, /^(Project|Workspace) default$/, J(at));
      assert.equal(at.label, `Where ${name} runs`);
    }

    step("set in place: shown at once, held while the hub takes it, kept on the role");
    const choice = await app.run(`(() => { const s = ${card("Tester")}.querySelector('.rl-at select'); const o = [...s.options].find((o) => o.value && !o.disabled); return o ? { value: o.value, text: o.textContent } : null; })()`);
    assert.ok(choice, "a place to choose");
    await app.run(`(() => { const s = ${card("Tester")}.querySelector('.rl-at select'); s.value = ${J(choice.value)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    for (let i = 0; i < 5; i++) {
      assert.equal(await app.run(`${card("Tester")}.querySelector('.rl-at select').value`), choice.value, "no snap back while the hub takes it");
      await new Promise((r) => setTimeout(r, 40));
    }
    assert.ok(await settle(() => roleOf(tester.id)?.target === choice.value), `kept: ${J(roleOf(tester.id))}`);
    await app.until(`${card("Tester")}.querySelector('.rl-at select').value === ${J(choice.value)}`);
    assert.deepEqual(await app.run(`window.__sent.filter(([n, a]) => n === 'role.update' && a.role === ${J(tester.id)}).map(([, a]) => a)`), [{ role: tester.id, target: choice.value }]);

    step("cleared back to what it inherits: `clear: [\"target\"]`");
    await app.run(`window.__sent.length = 0`);
    await app.run(`(() => { const s = ${card("Tester")}.querySelector('.rl-at select'); s.value = ''; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    assert.ok(await settle(() => roleOf(tester.id) && !roleOf(tester.id).target), `cleared: ${J(roleOf(tester.id))}`);
    assert.deepEqual(await app.run(`window.__sent.filter(([n, a]) => n === 'role.update' && a.role === ${J(tester.id)}).map(([, a]) => a)`), [{ role: tester.id, clear: ["target"] }]);

    step("set by someone else, the row follows");
    cmd(app.hub, "role.update", { role: hive.id, target: choice.value });
    await app.until(`${card(hiveName)}.querySelector('.rl-at select').value === ${J(choice.value)}`);
    cmd(app.hub, "role.update", { role: hive.id, clear: ["target"] });
    await app.until(`${card(hiveName)}.querySelector('.rl-at select').value === ''`);

    step("the sheet, adding and editing: Runs on, sent with the role");
    const sheet = `document.querySelector('.u-sheet.rl-sh')`;
    await app.run(`[...document.querySelectorAll('.rlp .btn')].find((b) => b.textContent.trim() === 'Add manually').click()`);
    await app.until(`!!${sheet}?.querySelector('.rl-at select')`);
    const row = await app.run(`(() => { const s = ${sheet}.querySelector('.rl-at select'); const l = document.getElementById(s.getAttribute('aria-labelledby')); return { label: l?.textContent.trim(), none: s.options[0]?.textContent, title: ${sheet}.querySelector('.u-sheet-h h2')?.textContent.trim() }; })()`);
    assert.equal(row.title, "Add a role");
    assert.equal(row.label, "Runs on");
    assert.match(row.none, /^(Project|Workspace) default/);
    await app.run(`(() => { const f = ${sheet}; const n = f.querySelector('input.u-input'); n.value = 'Courier'; n.dispatchEvent(new Event('input', { bubbles: true })); const s = f.querySelector('.rl-at select'); s.value = ${J(choice.value)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    await app.run(`[...${sheet}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Add role').click()`);
    assert.ok(await settle(() => rows(app.hub, "role").some((r) => r.name === "Courier" && r.target === choice.value)), `made with its place: ${J(rows(app.hub, "role").filter((r) => r.name === "Courier"))}`);
    const courier = rows(app.hub, "role").find((r) => r.name === "Courier");
    await app.until(`${card("Courier")}?.querySelector('.rl-at select')?.value === ${J(choice.value)}`);
    await app.until(`!${sheet}`);
    await app.run(`${card("Courier")}.querySelector('[aria-label="Edit Courier"]').click()`);
    await app.until(`${sheet}?.querySelector('.rl-at select')?.value === ${J(choice.value)}`);
    assert.equal(await app.run(`${sheet}.querySelector('input.u-input').value`), "Courier", "its name, as it is");
    await app.run(`(() => { const s = ${sheet}.querySelector('.rl-at select'); s.value = ''; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    await app.run(`[...${sheet}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Save').click()`);
    assert.ok(await settle(() => !roleOf(courier.id)?.target), `cleared on Save: ${J(roleOf(courier.id))}`);
    await app.until(`!${sheet}`);

    step("a project's Hive is edited in the same sheet and saved, its name kept; More offers no Remove for it");
    // With no words of its own, the sheet's When to use shows Hive's built-in words as its placeholder.
    const hiveBefore = { text: roleOf(hive.id)?.text ?? null, reads_only: !!roleOf(hive.id)?.reads_only };
    cmd(app.hub, "role.update", { role: hive.id, clear: ["text"] });
    assert.ok(await settle(() => !(roleOf(hive.id)?.text ?? "").trim()), `Hive's words cleared: ${J(roleOf(hive.id))}`);
    await app.run(`${card(hiveName)}.querySelector('[aria-label="Edit ${hiveName}"]').click()`);
    await app.until(`!!${sheet}?.querySelector('input.u-input') && !!${sheet}.querySelector('textarea')`);
    assert.deepEqual(await app.run(`(() => { const n = ${sheet}.querySelector('input.u-input'); return [n.value, n.disabled]; })()`), [hiveName, true]);
    assert.match(await app.run(`${sheet}.querySelector('textarea').placeholder`), /^The thread you talk to\./, "Hive's built-in words as the placeholder");
    const hiveWhen = "Coordinates the project's threads and audits their work before merge.";
    await app.run(`(() => { const t = ${sheet}.querySelector('textarea'); t.value = ${J(hiveWhen)}; t.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    // Read only, turned the other way: its hint says which way it now is.
    const hint0 = await app.run(`${sheet}.querySelector('.u-toggle .u-toggle-s')?.textContent`);
    await app.run(`${sheet}.querySelector('.u-toggle .u-switch').click()`);
    await app.until(`${sheet}.querySelector('.u-toggle .u-toggle-s')?.textContent !== ${J(hint0)}`);
    await app.run(`[...${sheet}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Save').click()`);
    assert.ok(
      await settle(() => roleOf(hive.id)?.text === hiveWhen && !!roleOf(hive.id)?.reads_only === !hiveBefore.reads_only),
      `saved on the hub: ${J(roleOf(hive.id))}`,
    );
    assert.equal(roleOf(hive.id).name, hive.name, "Hive keeps its name: none sent, none refused");
    await app.until(`!${sheet}`);
    assert.equal(await app.run(`!!document.querySelector('.rlp .rl-why, .u-sheet.rl-sh .u-note.fault')`), false, "no refusal said");
    await app.until(`${card(hiveName)}?.querySelector('.rl-desc')?.textContent === ${J(hiveWhen)}`);
    cmd(app.hub, "role.update", { role: hive.id, reads_only: hiveBefore.reads_only, ...(hiveBefore.text ? { text: hiveBefore.text } : { clear: ["text"] }) });
    assert.ok(await settle(() => !!roleOf(hive.id)?.reads_only === hiveBefore.reads_only), "Hive as it was");
    await app.run(`${card(hiveName)}.querySelector('[aria-label="More for ${hiveName}"]').click()`);
    await app.until(`[...document.querySelectorAll('[data-slot=menu-content] .mi')].some((m) => m.textContent.trim() === 'Refine with Hive')`);
    assert.ok(!(await app.run(`[...document.querySelectorAll('[data-slot=menu-content] .mi')].some((m) => m.textContent.trim() === 'Remove')`)), "no Remove for Hive");
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });

    step("the locked words: Machine, Sandbox, Place, Project default, Workspace default; never Node");
    const words = await app.run(`[document.querySelector('.main.rlp').textContent, ...[...document.querySelectorAll('.main.rlp optgroup, .main.rlp [aria-label], .main.rlp [title]')].map((e) => [e.getAttribute('label'), e.getAttribute('aria-label'), e.getAttribute('title')].join(' '))].join(' ')`);
    assert.doesNotMatch(words, /\bnodes?\b/i, "no Node on the Roles page");
  } finally {
    await app.close();
  }
});

/** The Roles page on a phone with a finger, Tester at 2, every `role.update` it sends kept in `window.__sent`. */
async function phoneRoles(t) {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  const project = app.world.projects[0];
  const card = (name) => `[...document.querySelectorAll('.rlp .rlc')].find((li) => li.querySelector('.rlh > b')?.textContent === ${J(name)})`;
  const tester = rows(app.hub, "role").find((r) => r.name === "Tester" && r.scope?.project === project);
  assert.ok(tester, "the demo's Tester");
  const at = {
    app,
    tester,
    atOnce: () => rows(app.hub, "role").find((r) => r.id === tester.id)?.at_once ?? null,
    more: `${card("Tester")}.querySelector('[aria-label="More Tester threads at once"]')`,
    fewer: `${card("Tester")}.querySelector('[aria-label="Fewer Tester threads at once"]')`,
    field: `${card("Tester")}.querySelector('.rl-ao input')`,
    /** The row's "N / M": the role's limit as the page reads it (the hub's, or a save drawn ahead of its answer,
     *  `sync/src/predict.ts`), not as the field shows it while a step or typing is under way. */
    readout: `${card("Tester")}.querySelector('.rl-ld > span').textContent`,
    sent: () => app.run(`window.__sent.filter(([n, a]) => n === 'role.update' && a.role === ${J(tester.id)}).map(([, a]) => a.clear ?? a.at_once)`),
    /** Waits for the hub to hold `want`, then a while longer: nothing else is sent. */
    kept: async (want, what) => {
      const from = Date.now();
      const held = await settle(() => at.atOnce() === want, 20_000);
      assert.ok(held, `${what}: the hub holds ${J(at.atOnce())} after ${Date.now() - from} ms, not ${J(want)}; sent ${J(await at.sent())}`);
      await new Promise((r) => setTimeout(r, 800));
      assert.equal(at.atOnce(), want, `${what}: moved on from ${want}`);
    },
  };
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.run(`(() => { const p = __pill.the(); if (p.__spy) return true; const o = p.send.bind(p); p.__spy = true; window.__sent = []; p.send = (n, a, x) => { window.__sent.push([n, a]); return o(n, a, x); }; return true; })()`);
    await app.run(`location.hash = ${J(`#/p/${encodeURIComponent(project)}/roles`)}`);
    cmd(app.hub, "role.update", { role: tester.id, at_once: 2 });
    await app.until(`${at.field}?.value === '2' && ${at.fewer}.disabled === false`, 20_000);
    assert.equal(await app.run(`matchMedia('(pointer: coarse)').matches`), true, "a finger");
    await app.run(`window.__sent.length = 0`);
    return at;
  } catch (e) {
    // A setup that fails leaves no demo hub or Chrome behind: the test's own `finally` never runs. A close that fails
    // too never hides why the setup did.
    await app.close().catch(() => {});
    throw e;
  }
}

/** Where a finger lands on `sel`, scrolled into view: a touch's point. */
async function pointOn(app, sel) {
  await app.run(`${sel}.scrollIntoView({ block: 'center' })`);
  return app.run(`(() => { const r = ${sel}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, id: 1 }; })()`);
}

/** A finger's tap on `sel`: down and up in place. Both are sent before either is answered: on a loaded machine Chrome
 *  took up to 1.4 s to answer the down, and an up sent only then was a real hold, past its first delay (400 ms). */
async function tapOn(app, sel) {
  const at = await pointOn(app, sel);
  await Promise.all([
    app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at] }),
    app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] }),
  ]);
}

/** A finger's 60 ms tap on `sel` on a phone too busy to hear the lift in time: the page hears it only once `stepped`
 *  (an expression) says the hold has repeated, stamped with when the finger really left. `how`: `touchCancel` is a
 *  swipe, whose scroll takes the finger over (`pointercancel`). `meanwhile` runs before the page hears it, once a hold
 *  that has reached its end repeats no more: ui-sdk's last repeat is 60 ms behind the step that got there, and would
 *  step on from a number set before it. Waited for by the page's own clock, which fires that repeat first. */
async function tapHeardLate(app, sel, stepped, how = "touchEnd", meanwhile) {
  const at = await pointOn(app, sel);
  const down = Date.now() / 1000;
  await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at], timestamp: down });
  await app.until(stepped, 20_000);
  if (meanwhile) {
    await app.run(`new Promise((r) => setTimeout(() => r(true), 200))`);
    await meanwhile();
  }
  await app.send("Input.dispatchTouchEvent", { type: how, touchPoints: [], timestamp: down + 0.06 });
}

/** A swipe that starts on `sel`, its `pointercancel` heard late. */
const swipeHeardLate = (app, sel, stepped, meanwhile) => tapHeardLate(app, sel, stepped, "touchCancel", meanwhile);

/** A finger's press on `sel` the page makes itself, its events going through the button's own listeners as real ones do:
 *  Chrome turns a real finger's move into a scroll, so it cannot be made to move and then lift, or to rest. `early` are
 *  its moves heard at once; the rest is heard once `stepped`: its `late` moves, then `end`, `[type, at]`, after `rest`
 *  ms more. A move is `[at, x]`: x px right of the button's middle, `at` ms after the press by the finger (none: as heard). */
async function fingerOn(app, sel, { early = [], late = [], stepped, rest = 0, end }) {
  await app.run(`${sel}.scrollIntoView({ block: 'center' })`);
  await app.run(`(() => {
    const b = ${sel}, r = b.getBoundingClientRect(), x0 = r.left + r.width / 2, y = r.top + r.height / 2;
    let down = 0;
    window.__finger = (type, at, x = 0) => {
      const e = new PointerEvent(type, { bubbles: true, cancelable: true, composed: true, view: window, pointerId: 71, pointerType: 'touch', isPrimary: true, button: type === 'pointermove' ? -1 : 0, clientX: x0 + x, clientY: y });
      if (type === 'pointerdown') down = e.timeStamp;
      else if (at != null) Object.defineProperty(e, 'timeStamp', { value: down + at });
      // The release goes in beside the button, as − is off at the least and a button that is off hears nothing.
      (type === 'pointerdown' ? b : b.parentElement).dispatchEvent(e);
    };
    window.__finger('pointerdown');
    for (const [at, x] of ${J(early)}) window.__finger('pointermove', at, x);
  })()`);
  await app.until(stepped, 20_000);
  await app.run(`(() => { for (const [at, x] of ${J(late)}) window.__finger('pointermove', at, x); })()`);
  if (rest) await new Promise((r) => setTimeout(r, rest));
  await app.run(`window.__finger(${J(end[0])}, ${J(end[1] ?? null)}, ${J([...early, ...late].at(-1)?.[1] ?? 0)})`);
}

/** A finger that starts on `sel` and really scrolls the page, heard late: its moves carry when it made them (from 16 ms
 *  after the press), but the `pointercancel` Chrome then makes itself is stamped as the scroll starts. */
async function scrollHeardLate(app, sel, stepped) {
  const at = await pointOn(app, sel);
  const down = Date.now() / 1000;
  await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at], timestamp: down });
  await app.until(stepped, 20_000);
  for (let i = 1; i <= 8; i++) await app.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ ...at, y: at.y + i * 12 }], timestamp: down + i * 0.016 });
  await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [], timestamp: down + 0.15 });
}

// A tap steps and commits in one `pointerup`, and a click with no pointer (a key, a screen reader) in one `click`: the
// kit tells that step itself, as the commit in that same event sees no change yet (review #23593 P2-1).
test("Roles' − and + on a phone: a finger tap saves once; the number is a finger's target", async (t) => {
  const { app, tester, more, fewer, field, sent, kept } = await phoneRoles(t);
  try {
    const tap = (sel) => tapOn(app, sel);

    step("a finger tap on + from 2: the field and the hub at 3, one role.update");
    await tap(more);
    await kept(3, "a tap on +");
    await app.until(`${field}.value === '3'`);
    assert.deepEqual(await sent(), [3]);

    step("a finger tap on − from 3: 2, one role.update");
    await app.run(`window.__sent.length = 0`);
    await tap(fewer);
    await kept(2, "a tap on −");
    await app.until(`${field}.value === '2'`);
    assert.deepEqual(await sent(), [2]);

    step("under a finger the number is a 44 × 44 target, holding one digit or three (Step 5 QA #24865)");
    const size = () => app.run(`(() => { const r = ${field}.getBoundingClientRect(); return { w: r.width, h: r.height }; })()`);
    for (const n of [1, 999]) {
      cmd(app.hub, "role.update", { role: tester.id, at_once: n });
      await app.until(`${field}.value === '${n}'`, 10_000);
      const { w, h } = await size();
      assert.ok(w >= 44 && h >= 44, `the field at ${n} is ${w} × ${h}, under 44 × 44`);
    }
  } finally {
    await app.close();
  }
});

test("Roles' + clicked with no pointer (detail 0) saves once; a role above 999 shows as set and a typed 999 saves", async (t) => {
  const { app, tester, more, fewer, field, sent, kept, atOnce } = await phoneRoles(t);
  try {
    step("a click with no pointer on + from 2: 3, one role.update");
    assert.equal(await app.run(`(() => { let d = -1; const b = ${more}; b.addEventListener('click', (e) => (d = e.detail), { once: true }); b.click(); return d; })()`), 0);
    await kept(3, "a click on +");
    await app.until(`${field}.value === '3'`);
    assert.deepEqual(await sent(), [3]);

    step("a role set above 999 elsewhere shows as set, + off; a typed 999 is a change");
    cmd(app.hub, "role.update", { role: tester.id, at_once: 1500 });
    // Shown as the page's locale writes it ("1,500" in English): its digits, not cut to 999.
    await app.until(`${field}.value.replace(/\\D/g, '') === '1500'`, 10_000).catch(async (e) => {
      throw new Error(`${e.message}; the field reads ${J(await app.run(`${field}.value`))}, the hub holds ${atOnce()}`);
    });
    assert.equal(await app.run(`${more}.disabled`), true, "+ above the most");
    assert.equal(await app.run(`${fewer}.disabled`), false, "− above the most");
    await app.run(`window.__sent.length = 0`);
    await app.run(`(() => { const i = ${field}; i.focus(); i.value = '999'; i.dispatchEvent(new Event('input', { bubbles: true })); i.blur(); })()`);
    await kept(999, "a typed 999 from 1500");
    assert.deepEqual(await sent(), [999]);
  } finally {
    await app.close();
  }
});

// What a finger did before a late release is in its moves (`StepPress`), which are followed from its press on: a swipe
// heard in time but for its cancel, and a slide off the button, save nothing; a drift and then a rest is a hold. And a
// limit set elsewhere while the finger is down is never written over by the number from before the press.
test("Roles' − and + on a busy phone: a swipe whose cancel alone is late, a slide off, a drift then a hold, a limit set elsewhere mid-press", async (t) => {
  const { app, tester, more, fewer, field, sent, kept } = await phoneRoles(t);
  const from = async (n) => {
    cmd(app.hub, "role.update", { role: tester.id, at_once: n });
    await app.until(`${field}.value === '${n}' && ${fewer}.disabled === false`, 10_000);
    await app.run(`window.__sent.length = 0`);
  };
  const untouched = async (n, what) => {
    await app.until(`${field}.value === '${n}'`);
    await kept(n, what);
    assert.deepEqual(await sent(), [], what);
  };
  try {
    step("a swipe of 14 and 18 px heard at once, still on −, its cancel heard past 400 ms: still 3, nothing sent");
    await from(3);
    await fingerOn(app, fewer, { early: [[null, 14], [null, 18]], stepped: `${field}.value === ''`, end: ["pointercancel", 700] });
    await untouched(3, "a swipe whose cancel alone was late");

    step("a finger that slides off − and lifts there, all heard late: still 3, nothing sent");
    await fingerOn(app, fewer, { late: [[60, 60]], stepped: `${field}.value === ''`, end: ["pointerup", 90] });
    await untouched(3, "a slide off −");

    step("a finger that drifts 12 px on +, heard late, then rests over 1 s: a real hold, its last number saved once");
    await from(2);
    await fingerOn(app, more, { late: [[100, 12]], stepped: `Number(${field}.value) >= 4`, rest: 1200, end: ["pointercancel"] });
    await app.until(`window.__sent.some(([n]) => n === 'role.update')`, 10_000);
    const [held, ...again] = await sent();
    assert.ok(held >= 4 && again.length === 0, `one role.update of 4 or more, not ${J([held, ...again])}`);
    await kept(held, "a drift, then a hold");

    step("− held from 3, the limit set to 9 elsewhere, then a late swipe's cancel: 9 stays, nothing sent");
    await from(3);
    await swipeHeardLate(app, fewer, `${field}.value === ''`, async () => {
      cmd(app.hub, "role.update", { role: tester.id, at_once: 9 });
      await app.until(`${field}.value === '9'`, 10_000);
    });
    await untouched(9, "a limit set elsewhere under a late swipe");
  } finally {
    await app.close();
  }
});

// A step whose press ends in its own event, on a field typed in and not yet left: ui-sdk's commit in that event reads the
// typed number (the step has not landed yet), so the kit tells the step alone, never the step and then the typed number
// over it (review #24120 P2-R1).
test("Roles' + after typing, the field not left: a click with no pointer or a finger tap saves the step alone", async (t) => {
  const { app, tester, more, field, sent, kept } = await phoneRoles(t);
  /** Types `text` into the field, as a person does, and stays in it. */
  const type = (text) => app.run(`(() => { const i = ${field}; i.focus(); i.value = ${J(text)}; i.dispatchEvent(new Event('input', { bubbles: true })); return document.activeElement === i; })()`);
  const from = async (n) => {
    cmd(app.hub, "role.update", { role: tester.id, at_once: n });
    await app.until(`${field}.value === '${n}' && document.activeElement !== ${field}`, 10_000);
    await app.run(`window.__sent.length = 0`);
  };
  try {
    step("from 3, 7 typed and the field not left, + clicked with no pointer: 8, one role.update");
    await from(3);
    assert.equal(await type("7"), true, "the field kept");
    assert.equal(await app.run(`(() => { let d = -1; const b = ${more}; b.addEventListener('click', (e) => (d = e.detail), { once: true }); b.click(); return d; })()`), 0);
    await kept(8, "a click on + after a typed 7");
    await app.until(`${field}.value === '8'`);
    assert.deepEqual(await sent(), [8]);

    step("from 3, 7 typed and the field not left, a finger tap on +: 8, one role.update");
    await app.run(`${field}.blur()`);
    await from(3);
    assert.equal(await type("7"), true, "the field kept");
    await tapOn(app, more);
    await kept(8, "a tap on + after a typed 7");
    await app.until(`${field}.value === '8'`);
    assert.deepEqual(await sent(), [8]);

    step("from 50, the field emptied and not left, + clicked with no pointer: one step up from no limit, never cleared");
    await app.run(`${field}.blur()`);
    await from(50);
    assert.equal(await type(""), true, "the field kept");
    await app.run(`${more}.click()`);
    await app.until(`window.__sent.some(([n]) => n === 'role.update')`, 10_000);
    await new Promise((r) => setTimeout(r, 800));
    const told = await sent();
    assert.equal(told.length, 1, `one role.update, not ${J(told)}`);
    assert.equal(typeof told[0], "number", `a step, not a clear: ${J(told)}`);
    await kept(told[0], "a click on + from an emptied field");
  } finally {
    await app.close();
  }
});

// ui-sdk repeats a press on a timer until the page hears the lift. On a busy phone a tap's lift came 900 ms late, its
// steps repeated meanwhile: + from 2 saved 4, and − from 3 could clear the limit. The lift's own time says it was a tap.
test("Roles' − and + on a busy phone: a tap whose lift is heard late is one step; a finger that stays still repeats", async (t) => {
  const { app, tester, more, fewer, field, sent, kept, atOnce } = await phoneRoles(t);
  const from = async (n) => {
    await app.run(`document.activeElement?.blur?.()`);
    cmd(app.hub, "role.update", { role: tester.id, at_once: n });
    await app.until(`${field}.value === '${n}' && ${fewer}.disabled === false`, 10_000);
    await app.run(`window.__sent.length = 0`);
  };
  try {
    step("a tap on − from 3, stepped down to no limit before its lift is heard: 2, one role.update, never a clear");
    await from(3);
    await tapHeardLate(app, fewer, `${field}.value === ''`);
    await kept(2, "a late tap on −");
    await app.until(`${field}.value === '2'`);
    assert.deepEqual(await sent(), [2]);

    step("from 3, 7 typed and the field not left, a tap on + stepped past 9 before its lift is heard: 8, one role.update");
    await from(3);
    await app.run(`(() => { const i = ${field}; i.focus(); i.value = '7'; i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await tapHeardLate(app, more, `Number(${field}.value) >= 9`);
    await kept(8, "a late tap on + after a typed 7");
    await app.until(`${field}.value === '8'`);
    assert.deepEqual(await sent(), [8]);

    step("a finger held on + from 2 repeats, and saves its last number once");
    await from(2);
    const at = await pointOn(app, more);
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at] });
    await app.until(`Number(${field}.value) >= 5`, 20_000);
    await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    assert.ok(await settle(() => atOnce() >= 5, 20_000), `a finger held on + from 2: ${atOnce()}`);
    const [last, ...rest] = await sent();
    assert.deepEqual(rest, [], "one role.update");
    await kept(last, "a finger held on +");
    assert.equal(await app.run(`${field}.value`), String(last));

    step("the role's sheet, which takes each step as it lands: a late tap on + is one step there too");
    await from(2);
    await app.run(`[...document.querySelectorAll('.rlp [aria-label="Edit Tester"]')][0].click()`);
    const sheet = `document.querySelector('.u-sheet.rl-sh')`;
    const inSheet = `${sheet}.querySelector('.nst input')`;
    await app.until(`${sheet} && ${inSheet}?.value === '2' && ${sheet}.getAnimations().every((a) => a.playState === 'finished')`, 20_000);
    await tapHeardLate(app, `${sheet}.querySelector('.nst [aria-label^="More "]')`, `Number(${inSheet}.value) >= 4`);
    await app.until(`${inSheet}.value === '3'`);
    await new Promise((r) => setTimeout(r, 300));
    assert.equal(await app.run(`${inSheet}.value`), "3", "the sheet's number after a late tap on +");
  } finally {
    await app.close();
  }
});

// A swipe that scrolls the page from − or + ends in `pointercancel`, heard as late as a lift: it saves nothing. And a
// number typed over no limit, then stepped back to no limit by a tap heard late, is no change to ui-sdk, which commits
// nothing: the tap's one step is kept all the same.
test("Roles' − and + on a busy phone: a swipe heard late saves nothing; a late tap that ends where typing began is kept", async (t) => {
  const { app, tester, more, fewer, field, sent, kept } = await phoneRoles(t);
  const from = async (n) => {
    await app.run(`document.activeElement?.blur?.()`);
    cmd(app.hub, "role.update", n === null ? { role: tester.id, clear: ["at_once"] } : { role: tester.id, at_once: n });
    await app.until(`${field}.value === ${J(n === null ? "" : String(n))} && ${fewer}.disabled === ${n === null}`, 10_000);
    await app.run(`window.__sent.length = 0`);
  };
  try {
    await app.run(`window.__ends = []; for (const t of ['pointerup', 'pointercancel']) window.addEventListener(t, (e) => window.__ends.push(e.type), true); window.addEventListener('pointerdown', (e) => (window.__downAt = e.timeStamp), true); window.addEventListener('pointercancel', (e) => (window.__cancelledAfter = e.timeStamp - window.__downAt), true)`);

    step("a swipe from − at 3, stepped down to no limit before its cancel is heard: still 3, nothing sent");
    await from(3);
    await swipeHeardLate(app, fewer, `${field}.value === ''`);
    await app.until(`${field}.value === '3'`);
    await kept(3, "a late swipe from −");
    assert.deepEqual(await sent(), []);
    assert.deepEqual(await app.run(`window.__ends`), ["pointercancel"], "the swipe ended in a pointercancel");

    step("a swipe from + at 2, stepped to 4 or more before its cancel is heard: still 2, nothing sent");
    await from(2);
    await swipeHeardLate(app, more, `Number(${field}.value) >= 4`);
    await app.until(`${field}.value === '2'`);
    await kept(2, "a late swipe from +");
    assert.deepEqual(await sent(), []);

    step("a finger that really scrolls the page from − at 3 and from + at 2, its cancel stamped past 400 ms: nothing sent");
    for (const [sel, n, stepped] of [[fewer, 3, `${field}.value === ''`], [more, 2, `Number(${field}.value) >= 4`]]) {
      await from(n);
      await app.run(`window.__ends.length = 0`);
      await scrollHeardLate(app, sel, stepped);
      await app.until(`${field}.value === '${n}'`);
      await kept(n, `a late scroll from ${n}`);
      assert.deepEqual(await sent(), []);
      assert.deepEqual(await app.run(`window.__ends`), ["pointercancel"], "the scroll took the finger over");
      assert.ok((await app.run(`window.__cancelledAfter`)) >= 400, "Chrome stamped the cancel as it scrolled");
    }

    step("a finger held still on + from 2, then scrolling: a real hold, its last number saved once");
    await from(2);
    const still = await pointOn(app, more);
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [still] });
    await app.until(`Number(${field}.value) >= 5`, 20_000);
    for (let i = 1; i <= 8; i++) await app.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ ...still, y: still.y + i * 12 }] });
    await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await app.until(`window.__sent.some(([n]) => n === 'role.update')`, 10_000);
    const [heldTo, ...more1] = await sent();
    assert.ok(heldTo >= 5 && more1.length === 0, `one role.update of 5 or more, not ${J([heldTo, ...more1])}`);
    await kept(heldTo, "a hold that ended in a scroll");

    step("a swipe from + at no limit, whose step is saved as it lands: no limit again");
    await from(null);
    await swipeHeardLate(app, more, `${field}.value !== ''`);
    await app.until(`${field}.value === ''`);
    await kept(null, "a late swipe from + at no limit");
    assert.deepEqual((await sent()).slice(1), [["at_once"]], "its one step, then the clear");

    step("from no limit, 4 typed and the field not left, a tap on − stepped back to no limit before its lift is heard: 3");
    await from(null);
    await app.run(`(() => { const i = ${field}; i.focus(); i.value = '4'; i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await tapHeardLate(app, fewer, `${field}.value === ''`);
    await kept(3, "a late tap on − after a typed 4");
    await app.until(`${field}.value === '3'`);
    assert.deepEqual(await sent(), [3]);

    step("the role's sheet, which takes each step as it lands: a late swipe from + leaves its number as it was");
    await from(2);
    await app.run(`[...document.querySelectorAll('.rlp [aria-label="Edit Tester"]')][0].click()`);
    const sheet = `document.querySelector('.u-sheet.rl-sh')`;
    const inSheet = `${sheet}.querySelector('.nst input')`;
    await app.until(`${sheet} && ${inSheet}?.value === '2' && ${sheet}.getAnimations().every((a) => a.playState === 'finished')`, 20_000);
    await swipeHeardLate(app, `${sheet}.querySelector('.nst [aria-label^="More "]')`, `Number(${inSheet}.value) >= 4`);
    await app.until(`${inSheet}.value === '2'`);
    await new Promise((r) => setTimeout(r, 300));
    assert.equal(await app.run(`${inSheet}.value`), "2", "the sheet's number after a late swipe from +");
  } finally {
    await app.close();
  }
});

/** Holds each role.update until `__release()`, which sends them in order and waits for the hub's answers: a step back
 *  to the value it started from (2, then 1, then 2) is only kept once the hub has taken both. Or one at a time:
 *  `__releaseNext()` sends the oldest still held, waits for its answer and says how many are left. */
function holdSaves(app) {
  return app.run(`(() => { const p = __pill.the(); const o = p.send; const held = []; let next = 0; p.send = (n, a, x) => { if (n !== 'role.update') return o(n, a, x); let fire; const answer = new Promise((res) => (fire = () => o(n, a, x).answer.then(res))); held.push(() => fire()); return { id: '', answer }; }; window.__release = async () => { p.send = o; await Promise.all(held.slice(next).map((f) => f())); return held.length - next; }; window.__releaseNext = async () => { if (next >= held.length) return -1; await held[next++](); if (next === held.length) p.send = o; return held.length - next; }; return true; })()`);
}

/** A click with no pointer (detail 0) on `sel`, as a key or a screen reader makes it: says the click's `detail`. */
function clickNoPointer(app, sel) {
  return app.run(`(() => { let d = -1; const b = ${sel}; b.addEventListener('click', (e) => (d = e.detail), { once: true }); b.click(); return d; })()`);
}

// The hub's value comes back to the page a moment after each save. A change in that moment is a change from what was
// told, not from the value the page still shows: + from no limit and − at once, or a typed 3 and then a typed 0, must
// both reach the hub (Step 5 QA #24171: "typed 0: 3", "a − press from 1 kept"). Each save is held here until both
// changes are made, so the page cannot have caught up. The hub answers saves in order, so + − + from 2 ([3, 2, 3])
// comes back as 3, then 2, then 3: each is what was told, in turn, and none resets the field (review #24818 P2-R2).
test("Roles' At once: a change made before the hub's value comes back is saved, never checked against the old one", async (t) => {
  const { app, tester, more, fewer, field, sent, kept, readout } = await phoneRoles(t);
  /** Waits until the page reads the role at `n` (a save released is drawn at once), whatever the field shows. */
  const heard = (n) => app.until(`/ \\/ ${n}$/.test(${readout})`, 10_000);
  const hold = () => holdSaves(app);
  const click = (sel) => clickNoPointer(app, sel);
  try {
    step("from 2, − and then + before the hub's 1 comes back: 1 then 2 sent, the hub at 2");
    await hold();
    assert.equal(await click(fewer), 0);
    await app.until(`${field}.value === '1'`);
    assert.equal(await click(more), 0);
    await app.until(`${field}.value === '2'`);
    assert.equal(await app.run(`window.__release()`), 2, "both steps sent");
    await kept(2, "− then + before the echo");
    assert.deepEqual(await sent(), [1, 2]);

    step("from no limit, a typed 3 and then a typed 0 before the hub's 3 comes back: 3 then a clear, the hub at no limit");
    cmd(app.hub, "role.update", { role: tester.id, clear: ["at_once"] });
    await app.until(`${field}.value === ''`, 10_000);
    await app.run(`window.__sent.length = 0`);
    await hold();
    await app.run(`(() => { const i = ${field}; i.focus(); i.value = '3'; i.dispatchEvent(new Event('input', { bubbles: true })); i.blur(); })()`);
    await app.until(`${field}.value === '3'`);
    await app.run(`(() => { const i = ${field}; i.focus(); i.value = '0'; i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await app.run(`${field}.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))`);
    await app.until(`${field}.value === ''`);
    assert.equal(await app.run(`window.__release()`), 2, "the 3 and the clear sent");
    await kept(null, "a typed 3 then 0 before the echo");
    assert.deepEqual(await sent(), [3, ["at_once"]]);

    step("from 2, + − + before any of the hub's values come back: 3, 2, 3 sent; each echo, in turn, leaves the field at 3");
    cmd(app.hub, "role.update", { role: tester.id, at_once: 2 });
    await heard(2);
    await app.until(`${field}.value === '2'`, 10_000);
    await app.run(`window.__sent.length = 0`);
    await hold();
    assert.equal(await click(more), 0);
    await app.until(`${field}.value === '3'`);
    assert.equal(await click(fewer), 0);
    await app.until(`${field}.value === '2'`);
    assert.equal(await click(more), 0);
    await app.until(`${field}.value === '3'`);
    assert.equal(await app.run(`window.__releaseNext()`), 2, "the first of three saves sent");
    await heard(3);
    assert.equal(await app.run(`window.__releaseNext()`), 1, "the second of three saves sent");
    await heard(2);
    // Any reset lands in the same flush as the readout; a beat more for a late one.
    await new Promise((r) => setTimeout(r, 300));
    assert.equal(await app.run(`${field}.value`), "3", "the hub's 2, told second, came back and reset the field");
    assert.equal(await app.run(`window.__releaseNext()`), 0, "the last of three saves sent");
    await kept(3, "+ − + before the echoes");
    assert.equal(await app.run(`${field}.value`), "3");
    assert.deepEqual(await sent(), [3, 2, 3]);
  } finally {
    await app.close();
  }
});

// The hub's row pump sends what one 100 ms batch changed once, after every answer in it (`needs.rs`, `feed.rs`): + + −
// from 2 saved inside one batch ([3, 4, 3]) can come back as three answers and then a single row at 3. Matched oldest
// first against the stepper's told values, that one 3 would take the first and leave [4, 3] behind, to swallow a
// later change to 4 or 3 made elsewhere while the page stays open. Each save is drawn at once (`role.update` in
// `sync/src/predict.ts`), so the page reads the member's last word as the answers land and nothing told is left over.
// This test doesn't count the rows: what it checks is that later changes made elsewhere are shown, whether the rows
// came merged or not (waves/active #15670: review #24818 Minor 1, #24982 Note 1; review #26227 Minor 2).
test("Roles' At once: three steps saved inside one hub batch, then a change made elsewhere, shown as it comes", async (t) => {
  const { app, tester, more, fewer, field, sent, kept, readout } = await phoneRoles(t);
  const click = (sel) => clickNoPointer(app, sel);
  try {
    step("from 2, + + − held: 3, 4, 3 told, the field at 3");
    await holdSaves(app);
    assert.equal(await click(more), 0);
    await app.until(`${field}.value === '3'`);
    assert.equal(await click(more), 0);
    await app.until(`${field}.value === '4'`);
    assert.equal(await click(fewer), 0);
    await app.until(`${field}.value === '3'`);

    step("all three released in one go (the hub may merge them into one row at 3): the page settles at 3");
    assert.equal(await app.run(`window.__release()`), 3, "three saves sent");
    await kept(3, "+ + − in one batch");
    assert.deepEqual(await sent(), [3, 4, 3]);
    await app.until(`/ \\/ 3$/.test(${readout})`, 10_000);
    assert.equal(await app.run(`${field}.value`), "3");

    step("set to 4 elsewhere, the page still open: shown, never taken for the second save's echo");
    cmd(app.hub, "role.update", { role: tester.id, at_once: 4 });
    await app.until(`/ \\/ 4$/.test(${readout})`, 10_000);
    await app.until(`${field}.value === '4'`, 5_000);

    step("and back to 3 elsewhere: shown too, never taken for the third save's echo");
    cmd(app.hub, "role.update", { role: tester.id, at_once: 3 });
    await app.until(`/ \\/ 3$/.test(${readout})`, 10_000);
    await app.until(`${field}.value === '3'`, 5_000);
    assert.deepEqual(await sent(), [3, 4, 3], "nothing more saved from the page");
  } finally {
    await app.close();
  }
});

// A role's model waits for the hub (`role.update` draws none ahead, `sync/src/predict.ts`), and the picker drops a pick
// equal to what it shows: a row that showed the hub's model alone lost a pick gone straight back on before the hub's
// answer, and the role stayed on the first.
for (const [on, view] of [["a desktop", { width: 1440, height: 900, hover: true }], ["a phone", { width: 390, height: 844 }]])
  test(`Roles' model on ${on}: a pick gone straight back on before the hub answers is sent, and holds`, async (t) => {
    const app = await openApp({ ...view, signal: t.signal });
    try {
      const project = app.world.projects[0];
      const tester = () => rows(app.hub, "role").find((r) => r.name === "Tester" && r.scope?.project === project);
      // Two an account of the demo serves (demo/seed.mjs): the picker lists no other, and both are pressed here.
      const [OWN, OTHER] = ["Haiku 5.5", "Sonnet 5.5"];
      const chip = `[...document.querySelectorAll('.rlp .rlc')].find((li) => li.querySelector('.rlh > b')?.textContent === 'Tester')?.querySelector('.rlm .u-mp-chip')`;
      const shows = () => app.run(chipName(chip));
      const beat = () => new Promise((r) => setTimeout(r, 600));
      const id = tester().id;
      cmd(app.hub, "role.update", { role: id, model: OWN, harness: "claude-code" });
      await app.run(`location.hash = ${J(`#/p/${encodeURIComponent(project)}/roles`)}`);
      await app.until(`${chipName(chip)} === ${J(OWN)}`, 20_000);
      await app.run(`(() => { const p = __pill.the(), o = p.send.bind(p); window.__sent = []; p.send = (n, a, x) => { window.__sent.push([n, a]); return o(n, a, x); }; return true; })()`);
      const sent = () => app.run(`window.__sent.filter(([n]) => n === 'role.update').map(([, a]) => a.model)`);

      step(`${on}: another model, then the role's own again, before the hub has either`);
      await holdSaves(app);
      await openPicker(app, chip);
      await pickRow(app, OTHER);
      await beat();
      const first = await shows();
      await pickRow(app, OWN);
      await beat();
      await closePicker(app);
      assert.equal(await app.run(`window.__releaseNext()`), 1, "the pick back is out too, not dropped");
      assert.equal(first, OTHER, "a pick shows at once");
      assert.ok(await settle(() => tester().model === OTHER), "the hub takes the first pick");
      await beat();
      assert.equal(await shows(), OWN, "the first pick's row never shows over the second");
      assert.equal(await app.run(`window.__releaseNext()`), 0);
      assert.ok(await settle(() => tester().model === OWN), "the hub takes the pick back");
      await beat();
      assert.equal(await shows(), OWN);
      assert.deepEqual(await sent(), [OTHER, OWN]);

      step(`${on}: a pick the hub refuses goes back to the role's own, and a change made elsewhere shows as it comes`);
      await app.run(`(() => { const p = __pill.the(), o = p.send; p.send = (n, a, x) => { p.send = o; return o(n, a, { ...x, expect: [{ row: { kind: 'role', id: ${J(id)} }, rev: 1 }] }); }; return true; })()`);
      await openPicker(app, chip);
      await pickRow(app, OTHER);
      await app.until(`window.__sent.length === 3 && ${chipName(chip)} === ${J(OWN)}`, 10_000);
      await closePicker(app);
      await beat();
      assert.equal(await shows(), OWN, "the refused pick is let go of");
      assert.equal(tester().model, OWN);
      cmd(app.hub, "role.update", { role: id, model: OTHER, harness: "claude-code" });
      await app.until(`${chipName(chip)} === ${J(OTHER)}`, 10_000);
    } finally {
      await app.close();
    }
  });

// waves/active #26944: a role's place picker at its longest (an inherited auto chain, a 60-character machine) stays
// in its row at every frame: nothing scrolls sideways, no pill crosses into the next row, every pal stands in view,
// and under a finger the pill is as wide as its 13px words (never the 16px select's), its 36 painted in a 44 box. The
// same in the Add and Edit sheet.
const LONG_NAME = "Sterling's MacBook Pro — Studio Rack Unit 7 (Long Name Test)";
const CHAIN = "Home Sandbox → boat.dev";
const LONG_VIEWS = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "ipad-landscape", width: 1376, height: 1032, finger: true },
  { name: "ipad-portrait", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];

/** In the page: what breaks out at this frame, each said; `[]` when nothing does. `sheet`: the Add or Edit sheet's
 *  body instead of the ledger's rows. */
const roleGeometry = (finger, sheet = false) => `(() => {
  const bad = [];
  const scrolls = (e, n) => { if (e && e.scrollWidth > e.clientWidth + 1) bad.push(n + ' scrolls sideways ' + e.scrollWidth + '>' + e.clientWidth); };
  scrolls(document.documentElement, 'html');
  const main = document.querySelector('.main.rlp');
  scrolls(main, '.rlp');
  scrolls(document.querySelector('.rlp>.rlp-sec'), '.rlp-sec');
  scrolls(document.querySelector('.rlp .rlg'), '.rlg');
  const left = main.getBoundingClientRect().left;
  const cards = ${sheet} ? [document.querySelector('.u-sheet.rl-sh .u-sheet-b')] : [...document.querySelectorAll('.rlp .rlg>.rlc')];
  if (${sheet} && !cards[0]) return ['no sheet'];
  const rects = cards.map((c) => c.getBoundingClientRect());
  cards.forEach((c, i) => {
    const name = c.querySelector('.rlh>b')?.textContent ?? (${sheet} ? 'sheet' : 'row ' + i);
    scrolls(c, name);
    const cr = rects[i];
    for (const s of c.querySelectorAll('.rl-at .sel.pd-sel')) {
      const r = s.getBoundingClientRect();
      if (r.right > cr.right + 0.5 || r.left < cr.left - 0.5) bad.push(name + ': pill ' + Math.round(r.left) + '..' + Math.round(r.right) + ' outside its row ' + Math.round(cr.left) + '..' + Math.round(cr.right));
      rects.forEach((o, j) => { if (j !== i && r.left < o.right - 0.5 && r.right > o.left + 0.5 && r.top < o.bottom - 0.5 && r.bottom > o.top + 0.5) bad.push(name + ': pill over another row'); });
      const sel = s.querySelector(':scope>select');
      const sr = sel.getBoundingClientRect();
      if (sr.right > cr.right + 0.5) bad.push(name + ': select past its row');
      // The chevron in the pill and clear of the words (the select's under a mouse, .sel-v's under a finger), whichever
      // way the page reads: right to left it sits in the 32px the words leave at their end (Step 3 QA, phone RTL).
      const ic = s.querySelector(':scope>.ic');
      if (ic) {
        const ir = ic.getBoundingClientRect();
        const w = ${finger} ? s.querySelector(':scope>.sel-v') : sel;
        const wr = w.getBoundingClientRect();
        const wc = getComputedStyle(w);
        const from = wr.left + parseFloat(wc.paddingLeft);
        const to = wr.right - parseFloat(wc.paddingRight);
        if (ir.left < r.left - 0.5 || ir.right > r.right + 0.5) bad.push(name + ': chevron outside its pill');
        if (ir.left < to - 0.5 && ir.right > from + 0.5) bad.push(name + ' (' + getComputedStyle(s).direction + '): chevron ' + Math.round(ir.left) + '..' + Math.round(ir.right) + ' over the words ' + Math.round(from) + '..' + Math.round(to));
      }
      if (${finger}) {
        const cs = getComputedStyle(sel);
        if (Math.round(sr.height) !== 44) bad.push(name + ': select ' + sr.height + ' tall, not 44');
        if (cs.borderTopWidth !== '4px' || cs.backgroundClip !== 'padding-box') bad.push(name + ': not 36 painted in 44 (' + cs.borderTopWidth + ', ' + cs.backgroundClip + ')');
        if (Math.abs(sr.width - r.width) > 1) bad.push(name + ': select ' + Math.round(sr.width) + ' wide in a pill of ' + Math.round(r.width));
        const v = s.querySelector(':scope>.sel-v');
        const vr = v.getBoundingClientRect();
        if (getComputedStyle(v).display === 'none' || !(vr.width > 0)) bad.push(name + ': no words on the pill');
        else if (v.scrollWidth <= v.clientWidth) {
          // Words whole: the pill is the words, their 12px start and the chevron's 32px end, no gap before the chevron.
          const range = document.createRange();
          range.selectNodeContents(v);
          const words = range.getBoundingClientRect().width;
          const gap = r.width - (words + 12 + 32);
          if (gap > 2) bad.push(name + ': ' + Math.round(gap) + 'px gap before the chevron (' + JSON.stringify(v.textContent) + ')');
        }
      }
    }
    const pal = c.querySelector(':scope>.rls');
    // Beside capsules there are no Pill Pals, and the pal's place is given back to the words (craft.css).
    if (pal && document.documentElement.hasAttribute('data-capsule')) {
      if (pal.getBoundingClientRect().width > 0) bad.push(name + ': a pal is drawn beside capsules');
    } else if (pal) {
      const pr = pal.getBoundingClientRect();
      if (!(pr.width > 0)) bad.push(name + ': its pal has no width');
      else if (pr.left < left - 0.5 || pr.right > innerWidth + 0.5) bad.push(name + ': its pal out of view ' + Math.round(pr.left) + '..' + Math.round(pr.right));
    }
  });
  return bad;
})()`;

/** In the page, a stacked row's (a list of 600 or under): the pal, when to use it, the model's pill, the figures, the
 *  stepper, and the place's pill once it wraps under the model, each on the row's own start edge (its right edge right
 *  to left), so no gutter is left empty under the pal; the name centred on the pal's band; under a finger a More keeps
 *  its 44 with nothing over its middle and leaves no void under its word (the model's paint starts within 40 of its
 *  top, the 44 and a row gap before). `[]` when all hold. */
const stackedEdges = (finger) => `(() => {
  const bad = [];
  const rows = [...document.querySelectorAll('.rlp .rlg>.rlc')];
  if (!rows.length) return ['no rows'];
  for (const c of rows) {
    const name = c.querySelector('.rlh>b')?.textContent ?? '?';
    const rtl = getComputedStyle(c).direction === 'rtl', cr = c.getBoundingClientRect();
    const off = (e) => { const r = e.getBoundingClientRect(); return Math.round((rtl ? cr.right - r.right : r.left - cr.left) * 10) / 10; };
    const at = c.querySelector('.rl-at'), m = c.querySelector('.rlm');
    const crafted = document.documentElement.hasAttribute('data-capsule');
    const parts = { ...(crafted ? {} : { pal: c.querySelector(':scope>.rls') }), 'when to use it': c.querySelector('.rl-when'), model: c.querySelector('.rlm .u-mp-chip'), figures: c.querySelector('.rl-ld'), stepper: c.querySelector('.rl-ao.nst') };
    if (at.getBoundingClientRect().top >= m.getBoundingClientRect().bottom - 0.5) parts.place = at.querySelector('select');
    for (const [k, e] of Object.entries(parts)) if (e && Math.abs(off(e)) > 0.5) bad.push(name + ': ' + k + ' ' + off(e) + 'px off the row start');
    const mid = (r) => (r.top + r.bottom) / 2;
    const pal = parts.pal?.getBoundingClientRect(), b = c.querySelector('.rlh>b').getBoundingClientRect();
    if (pal && Math.abs(mid(pal) - mid(b)) > 2) bad.push(name + ': its name ' + Math.round(mid(b) - mid(pal)) + 'px off the pal band');
    const more = c.querySelector('.rl-more');
    if (more && ${finger}) {
      // In sight, clear of the phone's dock, so what lies over its middle is the page's own.
      more.scrollIntoView({ block: 'center' });
      const r = more.getBoundingClientRect(), hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      if (r.width < 44 - 0.5 || r.height < 44 - 0.5) bad.push(name + ': More ' + Math.round(r.width) + 'x' + Math.round(r.height));
      if (!hit || !(hit === more || more.contains(hit))) bad.push(name + ': something over the middle of More');
      const chip = parts.model, paint = chip.getBoundingClientRect().top + parseFloat(getComputedStyle(chip).borderTopWidth);
      if (paint - r.top > 40.5) bad.push(name + ': ' + Math.round(paint - r.top) + 'px from More to the model pill paint');
    }
  }
  return bad;
})()`;

/** In the page, a row's craft at any shape, either way it reads: the pal's capsule (what it shows until it is drawn, or
 *  with no WebGL) on the name's line, not low in its box (with capsules on, `html[data-capsule]`, no pal drawn); the figures and the strip's counts in their own order right to
 *  left (`0 / 4`, `2 active`, `7 roles`, never flipped); a model's name whole; every line of when to use it on its start edge; the stepper
 *  inside its column. Stacked, a row with no words on when to use it leaves no empty row over its controls. From 601 up
 *  the Runs on column holds `Workspace default` whole. In two bands (601 to 979) every row shares one set of edges: the
 *  place's and the figures' on the first row's, the stepper one width to the row's end; who it is runs right up to its
 *  actions; from 829 (781 with capsules on, no pal beside them) the pills, the figures and the stepper stand on one line, 20 or more between the pills and the figures;
 *  and nothing hangs under it but the row's own foot. `[]` when all hold. */
const rowCraft = `(() => {
  const bad = [];
  const px = (n) => Math.round(n * 10) / 10, mid = (r) => (r.top + r.bottom) / 2;
  const hd = document.querySelector('.rlp .rl-hd'), wide = getComputedStyle(hd).display !== 'none';
  const stacked = !wide && document.querySelector('.rlp>.rlp-sec').getBoundingClientRect().width <= 600;
  const text = (e) => { const w = document.createTreeWalker(e, NodeFilter.SHOW_TEXT), out = []; while (w.nextNode()) if (w.currentNode.data.trim()) out.push(w.currentNode); return out; };
  const at = (t, i) => { const g = document.createRange(); g.setStart(t, i); g.setEnd(t, i + 1); return g.getBoundingClientRect(); };
  // Its first letter left of its last: an English token reads left to right on any page.
  const flipped = (e) => { const ts = text(e); const a = ts[0], z = ts.at(-1); return at(a, a.data.search(/\\S/)).left >= at(z, z.data.trimEnd().length - 1).left; };
  for (const li of document.querySelectorAll('.rlp .rl-sum>li:not(.rl-sum-at)')) if (flipped(li)) bad.push('strip: ' + li.textContent.trim() + ' flipped');
  for (const c of document.querySelectorAll('.rlp .rlg>.rlc')) {
    const b = c.querySelector('.rlh>b'), n = b.textContent, rtl = getComputedStyle(c).direction === 'rtl';
    const name = mid(b.getBoundingClientRect()), cap = c.querySelector('.rls svg');
    if (document.documentElement.hasAttribute('data-capsule')) {
      if (c.querySelector('.rls')?.getBoundingClientRect().width > 0) bad.push(n + ': a pal is drawn beside capsules');
    } else if (!cap) bad.push(n + ': no capsule');
    else if (Math.abs(mid(cap.getBoundingClientRect()) - name) > 1) bad.push(n + ': its pal ' + px(mid(cap.getBoundingClientRect()) - name) + 'px off its name');
    for (const f of c.querySelectorAll('.rl-ld>span')) if (f.textContent.trim().length > 1 && flipped(f)) bad.push(n + ': ' + f.textContent.trim() + ' flipped');
    const d = c.querySelector('.rl-desc');
    if (d) {
      const box = c.querySelector('.rl-when').getBoundingClientRect(), g = document.createRange();
      g.selectNodeContents(d);
      // Cut, its last line in sight ends in a "…" the range leaves out: at the start edge right to left, the words English.
      const foot = d.getBoundingClientRect().bottom, cut = d.scrollHeight > d.clientHeight + 1;
      // The lines in sight, each whole: right to left a full stop may be laid out as a piece of its own.
      const lines = [];
      for (const r of [...g.getClientRects()].filter((q) => q.width > 0 && q.top < foot - 1)) {
        const l = lines.find((q) => Math.abs(q.top - r.top) < 4);
        if (l) (l.left = Math.min(l.left, r.left)), (l.right = Math.max(l.right, r.right));
        else lines.push({ left: r.left, right: r.right, top: r.top, bottom: r.bottom });
      }
      for (const r of lines) { const off = rtl ? box.right - r.right : r.left - box.left, room = cut && rtl && r.bottom > foot - 10 ? 18 : 1.5; if (off < -1.5 || off > room) bad.push(n + ': a line of when to use it ' + px(off) + 'px off its start edge'); }
      // Right to left by the attribute (what the page's rule reads), a cut English line's "…" stands past its last word:
      // the box holds room for it there, never clipping it.
      if (cut && document.documentElement.dir === 'rtl') {
        const room = d.getBoundingClientRect().right - lines.at(-1).right;
        if (room < 12) bad.push(n + ': ' + px(room) + 'px for the "…" of when to use it');
      }
    } else if (stacked) {
      const chip = c.querySelector('.rlm .u-mp-chip'), gap = chip.getBoundingClientRect().top + parseFloat(getComputedStyle(chip).borderTopWidth) - name;
      if (gap > 36) bad.push(n + ': ' + px(gap) + 'px from its name to its model, an empty row between');
    }
    const said = c.querySelector('.rlm .u-mp-chip-n');
    if (said && said.scrollWidth > said.clientWidth + 1) bad.push(n + ': its model cut short, ' + said.textContent.trim() + ' ' + said.scrollWidth + ' wide in ' + said.clientWidth);
    const col = c.querySelector('.rl-cap').getBoundingClientRect(), st = c.querySelector('.rl-ao.nst').getBoundingClientRect();
    if (st.left < col.left - 0.5 || st.right > col.right + 0.5) bad.push(n + ': its stepper ' + px(st.width) + ' wide in a column of ' + px(col.width));
    if (c.scrollWidth > c.clientWidth + 1) bad.push(n + ' scrolls sideways ' + c.scrollWidth + '>' + c.clientWidth);
  }
  const list = document.querySelector('.rlp>.rlp-sec').getBoundingClientRect().width, one = document.documentElement.hasAttribute('data-capsule') ? 781 : 829;
  if (!wide && !stacked) {
    const all = [...document.querySelectorAll('.rlp .rlg>.rlc')], page = getComputedStyle(all[0]).direction === 'rtl';
    // From the row's start edge, and from its end edge, whichever way it reads.
    const from = (c, e) => { const r = e.getBoundingClientRect(), o = c.getBoundingClientRect(); return page ? o.right - r.right : r.left - o.left; };
    const till = (c, e) => { const r = e.getBoundingClientRect(), o = c.getBoundingClientRect(); return page ? r.left - o.left : o.right - r.right; };
    const at1 = from(all[0], all[0].querySelector('.rl-at')), ld1 = from(all[0], all[0].querySelector('.rl-ld')), st1 = all[0].querySelector('.rl-ao.nst').getBoundingClientRect().width;
    for (const c of all) {
      const n = c.querySelector('.rlh>b').textContent, q = (s) => c.querySelector(s), chip = q('.rlm .u-mp-chip'), st = q('.rl-ao.nst');
      if (Math.abs(from(c, q('.rl-at')) - at1) > 0.5) bad.push(n + ': its place ' + px(from(c, q('.rl-at')) - at1) + 'px off the edge every row shares');
      if (Math.abs(from(c, q('.rl-ld')) - ld1) > 0.5) bad.push(n + ': its figures ' + px(from(c, q('.rl-ld')) - ld1) + 'px off the edge every row shares');
      if (Math.abs(till(c, st)) > 0.5) bad.push(n + ': its stepper ends ' + px(till(c, st)) + 'px before the row does');
      if (Math.abs(st.getBoundingClientRect().width - st1) > 0.5) bad.push(n + ': its stepper is not the width of the others');
      const hole = till(c, q('.rlb')) - (c.getBoundingClientRect().width - from(c, q('.rla')));
      if (Math.abs(hole - 12) > 0.5) bad.push(n + ': ' + px(hole) + 'px between who it is and its actions');
      if (Math.abs(mid(q('.rl-ld').getBoundingClientRect()) - mid(st.getBoundingClientRect())) > 1) bad.push(n + ': its figures and its stepper on two lines');
      if (q('.rl-ld').scrollWidth > q('.rl-ld').clientWidth + 1) bad.push(n + ': its figures ' + q('.rl-ld').scrollWidth + ' wide in ' + q('.rl-ld').clientWidth);
      if (list >= one) {
        for (const [k, e] of [['place', q('.rl-at select')], ['stepper', st]]) if (Math.abs(mid(e.getBoundingClientRect()) - mid(chip.getBoundingClientRect())) > 1) bad.push(n + ': its ' + k + ' off the line of its model');
        const under = c.getBoundingClientRect().bottom - chip.getBoundingClientRect().bottom + parseFloat(getComputedStyle(chip).borderBottomWidth);
        const apart = from(c, q('.rl-ld')) - from(c, q('.rl-at select')) - q('.rl-at select').getBoundingClientRect().width;
        if (apart < 19.5) bad.push(n + ': ' + px(apart) + 'px between its place and its figures');
        if (under > 21) bad.push(n + ': ' + px(under) + 'px of air under its model');
      }
    }
  }
  if (!stacked) {
    const v = [...document.querySelectorAll('.rlp .rl-at .sel-v')].find((e) => getComputedStyle(e).display !== 'none') ?? document.querySelector('.rlp .rl-at select');
    const w = document.createElement('span');
    w.textContent = 'Workspace default';
    w.style.cssText = 'position:absolute;visibility:hidden;white-space:nowrap';
    for (const k of ['fontFamily', 'fontSize', 'fontWeight', 'letterSpacing']) w.style[k] = getComputedStyle(v)[k];
    document.body.append(w);
    const need = w.getBoundingClientRect().width + 12 + 32, row = document.querySelector('.rlp .rlg>.rlc'), rtl = getComputedStyle(row).direction === 'rtl', o = row.getBoundingClientRect(), a = row.querySelector('.rl-at').getBoundingClientRect(), k = row.querySelector('.rl-cap').getBoundingClientRect(), beside = wide || list >= one;
    // What the place may take: from its start to the figures' column (less the gap), or to the row's end with none beside it.
    const has = (beside ? (rtl ? a.right - k.right : k.left - a.left) - parseFloat(getComputedStyle(row).columnGap) : rtl ? a.right - o.left : o.right - a.left);
    w.remove();
    if (need > has + 0.5) bad.push('Runs on is ' + px(has) + ' wide, Workspace default takes ' + px(need));
  }
  return bad;
})()`;

/** In the page: whether Tester's pill cuts its words short, by the page's own layout (never Select.tsx's canvas): under
 * a finger its `.sel-v` overflows; under a mouse the words, laid out in the select's font, outrun the room its padding
 * leaves. */
const cutByLayout = (cardExpr) => `(() => {
  const s = ${cardExpr}.querySelector('.rl-at select');
  const v = s.parentElement.querySelector(':scope>.sel-v');
  if (v && v.getClientRects().length) return v.scrollWidth > v.clientWidth;
  const cs = getComputedStyle(s);
  const m = document.createElement('span');
  m.style.cssText = 'position:absolute;visibility:hidden;white-space:pre;font:' + (cs.font || [cs.fontStyle, cs.fontWeight, cs.fontSize + '/' + cs.lineHeight, cs.fontFamily].join(' '));
  m.textContent = s.selectedOptions[0].textContent;
  document.body.append(m);
  const words = m.getBoundingClientRect().width;
  m.remove();
  // By the select's fractional width, as Select.tsx measures it: a select as wide as its words (field-sizing) loses up to
  // a pixel to clientWidth's rounding, which would read whole words as cut short.
  return words > s.getBoundingClientRect().width - parseFloat(cs.borderLeftWidth) - parseFloat(cs.borderRightWidth) - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight) + 0.5;
})()`;
/** A mouse coming over (`pointerenter`) or leaving (`pointerleave`) Tester's pill: the only way its tooltip is measured. */
const mouseOn = (cardExpr, type) => `${cardExpr}.querySelector('.rl-at select').dispatchEvent(new PointerEvent(${JSON.stringify(type)}, { pointerType: 'mouse' }))`;
/** The browser's own mouse (CDP `Input.dispatchMouseEvent`) moved onto the middle of Tester's pill, or off it to the
 * page's top-left corner: the pointer events and the page's `:hover` together, as a person's mouse gives them. A
 * dispatched `pointerenter` never sets `:hover`, so a late re-measure of the pill's words (the hub's echo of a pick)
 * read the mouse as gone and dropped a tooltip it was still over (#26944 Step 4c: 1 run in 2). */
const mouseTo = async (app, cardExpr, on) => {
  const at = on
    ? await app.run(`(() => { const s = ${cardExpr}.querySelector('.rl-at select'); s.scrollIntoView({ block: 'center' }); const r = s.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`)
    : { x: 0, y: 0 };
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y });
  if (on) assert.equal(await app.run(`${cardExpr}.querySelector('.rl-at select').matches(':hover')`), true, "the mouse is over Tester's pill");
};
/** Right to left, by a `dir` attribute (what `:dir()` sees) or by the page's CSS `direction` alone (what it doesn't). */
const RTL = {
  attr: [`document.documentElement.dir = 'rtl'; true`, `document.documentElement.removeAttribute('dir'); true`],
  css: [`document.documentElement.style.direction = 'rtl'; true`, `document.documentElement.style.removeProperty('direction'); true`],
};

test("where a role runs at its longest: an auto chain and a 60-character machine stay in their rows at every frame (#26944)", async (t) => {
  const app = await openApp({ signal: t.signal });
  let chain = null;
  try {
    const project = app.world.projects[0];
    const card = (name) => `[...document.querySelectorAll('.rlp .rlc')].find((li) => li.querySelector('.rlh > b')?.textContent === ${J(name)})`;
    const tester = rows(app.hub, "role").find((r) => r.name === "Tester" && r.scope?.project === project);
    assert.ok(tester, "the demo's Tester");
    const targets = await app.run(`__pill.the().read('places.targets', { project: ${J(project)} })`);
    const offered = (targets?.groups ?? []).flatMap((g) => g.targets).filter((t) => t.available);
    const machine = offered.find((t) => t.kind === "node");
    // The project's own place, the hub's auto chain: two providers that run threads, tried in order.
    chain = addChain(app.hub, ["Home Sandbox", "boat.dev"]);
    assert.equal(chain.full, CHAIN);
    assert.ok(machine, `a machine to choose: ${J(offered)}`);

    step("a machine named at 60 characters, Tester on it; the project on the auto chain");
    assert.equal(LONG_NAME.length, 60);
    const nodeId = machine.target.slice(machine.target.indexOf(":") + 1);
    cmd(app.hub, "node.rename", { node: nodeId, name: LONG_NAME });
    cmd(app.hub, "role.update", { role: tester.id, target: machine.target });
    cmd(app.hub, "project.set_target", { project, target: "sandbox:auto" });
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.run(`location.hash = ${J(`#/p/${encodeURIComponent(project)}/roles`)}`);
    await app.until(`document.querySelectorAll('.rlp .rlc .rl-at select').length >= 3 && ${card("Tester")}?.querySelector('.rl-at .sel-v')?.textContent === ${J(LONG_NAME)}`, 30_000);
    // A row inheriting says the word alone; the strip over the rows says where that is, the chain by its first and how
    // many stand behind it, never a sentence; the sheet says both.
    const inherited = await app.run(`[...document.querySelectorAll('.rlp .rlc .rl-at select')].find((s) => s.value === '')?.options[0]?.textContent`);
    assert.equal(inherited, "Project default");
    assert.equal(await app.run(`document.querySelector('.rlp .rl-sum-at')?.textContent.trim()`), "Project default Home Sandbox+1 failover");
    assert.equal(await app.run(`document.querySelector('.rlp .rl-sum-at b')?.textContent`), "Home Sandbox");
    assert.deepEqual(await app.run(`(() => { const e = document.querySelector('.rlp .rl-sum-ch'); return [e?.getAttribute('aria-label'), e?.title]; })()`), [CHAIN, CHAIN], "the whole order its name and tooltip");
    // The tooltip is measured only as a mouse comes over the pill (Select.tsx): unhovered, never a title.
    const TITLE = `${card("Tester")}.querySelector('.rl-at select').getAttribute('title')`;
    assert.equal(await app.run(TITLE), null, "no title before a mouse comes over it");
    // The desktop's row: a title on hover exactly when its layout cuts the 60 characters short.
    const deskCut = await app.run(cutByLayout(card("Tester")));
    await app.run(mouseOn(card("Tester"), "pointerenter"));
    if (deskCut) await app.until(`${TITLE} === ${J(LONG_NAME)}`, 5_000);
    else {
      await new Promise((r) => setTimeout(r, 200));
      assert.equal(await app.run(TITLE), null, "the whole name fits the desktop's row, so no title");
    }
    await app.run(mouseOn(card("Tester"), "pointerleave"));
    await app.until(`${TITLE} === null`, 5_000);
    // Squeezed until the pill really cuts the name short (by layout, not the code under test): its whole words on hover.
    await app.run(`(() => { const st = document.createElement('style'); st.id = 'rl-squeeze'; st.textContent = '.rlp .rlc .rl-at[data-squeeze]{max-width:160px !important}'; document.head.append(st); ${card("Tester")}.querySelector('.rl-at').setAttribute('data-squeeze', ''); return true; })()`);
    await new Promise((r) => setTimeout(r, 200));
    assert.equal(await app.run(cutByLayout(card("Tester"))), true, "160px cuts the 60-character name short");
    const testerTarget = () => rows(app.hub, "role").find((r) => r.id === tester.id)?.target ?? "";
    await mouseTo(app, card("Tester"), true);
    await app.until(`${TITLE} === ${J(LONG_NAME)}`, 5_000);
    // Its words change under the mouse (here a pick of the project's default): measured again at once, so the old name's
    // tooltip never outlives it; the new words' own while they are cut short too, else none.
    const PICK = (t) => `(() => { const s = ${card("Tester")}.querySelector('.rl-at select'); s.value = ${J(t)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`;
    const WORDS = `${card("Tester")}.querySelector('.rl-at select').selectedOptions[0]?.textContent`;
    await app.run(PICK(""));
    await app.until(`${WORDS} !== ${J(LONG_NAME)} && ${TITLE} !== ${J(LONG_NAME)}`, 5_000);
    // The hub takes the pick and its echo comes back (a late re-measure under the same mouse), then the page's words.
    assert.ok(await settle(() => testerTarget() === ""), `cleared: ${J(testerTarget())}`);
    await new Promise((r) => setTimeout(r, 300));
    const fallback = await app.run(WORDS);
    const fallbackCut = await app.run(cutByLayout(card("Tester")));
    await app.until(`${TITLE} === ${J(fallbackCut ? fallback : null)}`, 5_000).catch(async (e) => {
      const why = await app.run(`(() => { const s = ${card("Tester")}.querySelector('.rl-at select'), cs = getComputedStyle(s), c = document.createElement('canvas').getContext('2d'); c.font = cs.font; const m = document.createElement('span'); m.style.cssText = 'position:absolute;visibility:hidden;white-space:pre;font:' + cs.font; m.textContent = s.selectedOptions[0].textContent; s.parentElement.append(m); const span = m.getBoundingClientRect().width; m.remove(); return { title: s.getAttribute('title'), words: s.selectedOptions[0].textContent, hover: s.matches(':hover'), w: s.getBoundingClientRect().width, cw: s.clientWidth, pad: [cs.paddingInlineStart, cs.paddingInlineEnd, cs.borderInlineStartWidth], font: cs.font, ls: cs.letterSpacing, canvas: c.measureText(s.selectedOptions[0].textContent).width, span, fs: cs.fieldSizing }; })()`);
      throw new Error(`${e.message}; fallback ${J(fallback)} cut ${fallbackCut}; ${J(why)}`);
    });
    // The mouse leaves; picked back with no mouse on it, no tooltip, however late the hub's echo comes.
    await mouseTo(app, card("Tester"), false);
    await app.until(`${TITLE} === null`, 5_000);
    await app.run(PICK(machine.target));
    await app.until(`${card("Tester")}.querySelector('.rl-at .sel-v')?.textContent === ${J(LONG_NAME)}`, 10_000);
    assert.ok(await settle(() => testerTarget() === machine.target), `kept: ${J(testerTarget())}`);
    await new Promise((r) => setTimeout(r, 300));
    assert.equal(await app.run(TITLE), null, "picked back: no tooltip until a mouse comes over");
    // The mouse comes over: the whole name, kept while it stays (a re-measure reads the page's own `:hover`).
    await mouseTo(app, card("Tester"), true);
    await app.until(`${TITLE} === ${J(LONG_NAME)}`, 5_000);
    await new Promise((r) => setTimeout(r, 500));
    assert.equal(await app.run(TITLE), LONG_NAME, "still over it: the tooltip stays");
    // Gone as the mouse leaves (never a stale tooltip for a screen reader to say twice).
    await mouseTo(app, card("Tester"), false);
    await app.until(`${TITLE} === null`, 5_000);
    await app.run(`(() => { document.getElementById('rl-squeeze')?.remove(); ${card("Tester")}.querySelector('.rl-at').removeAttribute('data-squeeze'); return true; })()`);

    // A description long enough to clamp at every frame, so a stacked row's More is measured too.
    const hiveRow = rows(app.hub, "role").find((r) => r.project_role === "hive" && r.scope?.project === project);
    const hiveLabel = hiveRow.name[0].toUpperCase() + hiveRow.name.slice(1);
    cmd(app.hub, "role.update", { role: hiveRow.id, text: "Coordinates the project: writes specs, starts and reviews the other roles' threads, merges verified work. ".repeat(4).trim() });
    await app.until(`!!${card(hiveLabel)}?.querySelector('.rl-more')`, 10_000);
    // And a model as a router names it (its id alone), said in words (modelPick.ts's `rowName`), at its longest effort:
    // whole at every frame.
    const byId = rows(app.hub, "role").find((r) => r.project_role === "workhorse" && r.scope?.project === project);
    cmd(app.hub, "role.update", { role: byId.id, model: "claude-opus-5-5", harness: "claude-code", effort: "xhigh" });
    await app.until(`[...document.querySelectorAll('.rlp .u-mp-chip-n')].some((e) => e.textContent.trim() === 'Claude Opus 5.5')`, 10_000);
    for (const v of LONG_VIEWS) {
      step(`${v.name}: ${v.width}x${v.height}${v.finger ? ", a finger" : ", a mouse"}`);
      await app.send("Emulation.setTouchEmulationEnabled", v.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      await app.send("Emulation.setEmulatedMedia", { features: v.finger ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [] });
      await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height: v.height, deviceScaleFactor: 0, mobile: v.width <= 600 });
      await new Promise((r) => setTimeout(r, 500));
      assert.equal(await app.run(`matchMedia('(pointer: coarse)').matches`), v.finger, "the frame's pointer");
      for (const mode of ["ink", "paper"]) {
        await app.run(`document.documentElement.dataset.mode = ${J(mode)}; document.querySelectorAll('.scr').forEach((s) => (s.dataset.mode = ${J(mode)})); true`);
        await new Promise((r) => setTimeout(r, 200));
        assert.deepEqual(await app.run(roleGeometry(v.finger)), [], `${v.name} ${mode}: the rows`);
        if (v.width <= 600) assert.deepEqual(await app.run(stackedEdges(v.finger)), [], `${v.name} ${mode}: stacked rows on the row's start edge`);
      }
      assert.deepEqual(await app.run(rowCraft), [], `${v.name}: a row's pal, order, lines and columns`);
      for (const [way, [on, off]] of Object.entries(RTL)) {
        await app.run(on);
        await new Promise((r) => setTimeout(r, 200));
        assert.equal(await app.run(`getComputedStyle(${card("Tester")}.querySelector('.rl-at .sel')).direction`), "rtl", `${v.name}: right to left by ${way}`);
        assert.deepEqual(await app.run(roleGeometry(v.finger)), [], `${v.name} right to left (${way}): the rows`);
        if (v.width <= 600) assert.deepEqual(await app.run(stackedEdges(v.finger)), [], `${v.name} right to left (${way}): stacked rows on the row's start edge`);
        assert.deepEqual(await app.run(rowCraft), [], `${v.name} right to left (${way}): a row's pal, order, lines and columns`);
        if (v.width <= 600) {
          const gutter = await app.run(`(() => { const r = document.querySelector('.rlp>.rlp-sec').getBoundingClientRect(); return [Math.round(r.left), Math.round(innerWidth - r.right)]; })()`);
          assert.equal(gutter[0], gutter[1], `${v.name} right to left (${way}): the page's gutters ${J(gutter)}`);
        }
        await app.run(off);
      }
      // The list at each width a shape starts or ends, whatever the window: nothing past its column, no row sideways.
      if (v.width >= 1376) {
        for (const w of [600, 601, 640, 828, 829, 936, 979, 980, 1000]) {
          await app.run(`(() => { document.querySelector('.rlp>.rlp-sec').style.cssText = 'width:${w}px;flex:none;justify-self:start'; return true; })()`);
          await app.until(`Math.round(document.querySelector('.rlp>.rlp-sec').getBoundingClientRect().width) === ${w}`, 5_000);
          await new Promise((r) => setTimeout(r, 200));
          assert.deepEqual(await app.run(rowCraft), [], `${v.name}, a list of ${w}: a row's pal, order, lines and columns`);
          await app.run(RTL.attr[0]);
          await new Promise((r) => setTimeout(r, 150));
          assert.deepEqual(await app.run(rowCraft), [], `${v.name}, a list of ${w} right to left: a row's pal, order, lines and columns`);
          await app.run(RTL.attr[1]);
        }
        await app.run(`document.querySelector('.rlp>.rlp-sec').removeAttribute('style'); true`);
      }
      // A mouse over the pill at this frame: its whole name as a title exactly when this frame cuts it short.
      const cut = await app.run(cutByLayout(card("Tester")));
      if (v.name === "phone") assert.equal(cut, true, "the phone cuts the 60-character name short");
      await app.run(mouseOn(card("Tester"), "pointerenter"));
      if (cut) await app.until(`${card("Tester")}.querySelector('.rl-at select').getAttribute('title') === ${J(LONG_NAME)}`, 5_000);
      else {
        await new Promise((r) => setTimeout(r, 200));
        assert.equal(await app.run(`${card("Tester")}.querySelector('.rl-at select').getAttribute('title')`), null, `${v.name}: the name fits, so no title`);
      }
      await app.run(mouseOn(card("Tester"), "pointerleave"));
      await app.until(`${card("Tester")}.querySelector('.rl-at select').getAttribute('title') === null`, 5_000);
      step(`${v.name}: Hive's sheet, the inherited chain said short`);
      const sheet = `document.querySelector('.u-sheet.rl-sh')`;
      // The sheet opens scaled from 0.985 (unified.css's `u-in-c`) and a busy machine can draw its first frame seconds
      // late: till then a 44px select measures 43.3. Measured once its way in has ended, not after a fixed time.
      const sheetAtRest = () => app.until(`${sheet}?.getAnimations().every((a) => a.playState === 'finished')`, 20_000);
      const hiveRole = rows(app.hub, "role").find((r) => r.project_role === "hive" && r.scope?.project === project);
      const hiveName = hiveRole.name[0].toUpperCase() + hiveRole.name.slice(1);
      await app.run(`${card(hiveName)}.querySelector('[aria-label="Edit ${hiveName}"]').click()`);
      await app.until(`!!${sheet}?.querySelector('.rl-at select')`);
      await sheetAtRest();
      assert.equal(await app.run(`${sheet}.querySelector('.rl-at select').options[0]?.textContent`), v.name === "phone" ? "Project default (Home Sandbox, +1 failover)" : "Project default (Home Sandbox, +1)", "the sheet says the inherited chain short, its word only where it has the whole line");
      assert.deepEqual(await app.run(roleGeometry(v.finger, true)), [], `${v.name}: Hive's sheet`);
      await app.run(`[...${sheet}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Cancel').click()`);
      await app.until(`!${sheet}`);
      step(`${v.name}: Tester's sheet`);
      await app.run(`${card("Tester")}.querySelector('[aria-label="Edit Tester"]').click()`);
      await app.until(`!!${sheet}?.querySelector('.rl-at select')`);
      await sheetAtRest();
      assert.deepEqual(await app.run(roleGeometry(v.finger, true)), [], `${v.name}: Tester's sheet`);
      await app.run(`[...${sheet}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Cancel').click()`);
      await app.until(`!${sheet}`);
    }

    // Step 3 audit: the model's track keeps a model's whole name and effort (Sonnet 5.5 Medium, GPT-6 Terra High) at
    // every frame, the iPad's portrait with its sidebar put away among them, and nothing scrolls sideways.
    const sidebarOff = () => app.run(`document.querySelector('.scr.app')?.classList.contains('sb-off') ?? false`);
    const setSidebar = async (off) => {
      for (const mods of [{ ctrlKey: true }, { metaKey: true }]) {
        if ((await sidebarOff()) === off) return true;
        await app.run(`(document.activeElement?.blur?.(), window.dispatchEvent(new KeyboardEvent("keydown", { key: "\\\\", code: "Backslash", bubbles: true, ...${J(mods)} })), true)`);
        await new Promise((r) => setTimeout(r, 400));
      }
      return (await sidebarOff()) === off;
    };
    const FRAMES = [
      { name: "desktop", width: 1440, height: 900, finger: false, off: false },
      { name: "ipad-landscape", width: 1376, height: 1032, finger: true, off: false },
      { name: "ipad-portrait", width: 834, height: 1194, finger: true, off: false },
      { name: "ipad-portrait-sidebar-closed", width: 834, height: 1194, finger: true, off: true },
      { name: "ipad-768-sidebar-closed", width: 768, height: 1024, finger: true, off: true },
    ];
    for (const v of FRAMES) {
      step(`${v.name}: every model's name and effort whole`);
      await app.send("Emulation.setTouchEmulationEnabled", v.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      await app.send("Emulation.setEmulatedMedia", { features: v.finger ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [] });
      await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height: v.height, deviceScaleFactor: 0, mobile: false });
      await new Promise((r) => setTimeout(r, 400));
      assert.ok(await setSidebar(v.off), `${v.name}: the sidebar ${v.off ? "put away" : "shown"}`);
      await new Promise((r) => setTimeout(r, 300));
      const cut = await app.run(`[...document.querySelectorAll('.rlp .rlg>.rlc')].map((c) => { const n = c.querySelector('.rlm .u-mp-chip-n'); return n && n.scrollWidth > n.clientWidth + 0.5 ? c.querySelector('.rlh>b').textContent + ': ' + n.textContent + ' cut to ' + n.clientWidth + 'px of ' + n.scrollWidth : null; }).filter(Boolean)`);
      assert.deepEqual(cut, [], `${v.name}: a model's name cut short`);
      assert.deepEqual(await app.run(roleGeometry(v.finger)), [], `${v.name}: the rows`);
    }
    await setSidebar(false);

    // Review 1 P2-1: a place set and no longer able to take a run says why under its picker, on the picker's own start
    // edge (the column's), never pulled into the gutter; at the desktop's five columns and the phone's stacked row.
    const REASON = "Machine offline";
    await app.run(`(() => { const p = __pill.the(); if (!p.__offline) { p.__offline = true; const r = p.read.bind(p); p.read = (n, a) => n !== 'places.targets' ? r(n, a) : r(n, a).then((t) => { for (const g of t?.groups ?? []) for (const x of g.targets ?? []) if (x.target === ${J(machine.target)}) { x.available = false; x.reason = ${J(REASON)}; } return t; }); } return true; })()`);
    for (const v of [{ name: "desktop", width: 1440, height: 900, finger: false }, { name: "phone", width: 390, height: 844, finger: true }]) {
      step(`${v.name}: Tester's place unavailable, why said on its picker's edge`);
      await app.send("Emulation.setTouchEmulationEnabled", v.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      await app.send("Emulation.setEmulatedMedia", { features: v.finger ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [] });
      await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height: v.height, deviceScaleFactor: 0, mobile: v.width <= 600 });
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
      await app.run(`location.hash = ${J(`#/p/${encodeURIComponent(project)}/roles`)}`);
      await app.until(`${card("Tester")}?.querySelector('.rl-at .ptkn')?.textContent.trim() === ${J(REASON)}`, 20_000);
      await new Promise((r) => setTimeout(r, 300));
      const why = await app.run(`(() => {
        const c = ${card("Tester")}, w = c.querySelector('.rl-at > .ptkw'), n = w.querySelector('.ptkn');
        const hd = document.querySelector('.rlp .rl-hd'), wide = !!hd && getComputedStyle(hd).display !== 'none';
        const head = wide ? [...hd.children].find((h) => h.textContent.trim() === 'Runs on') : null;
        // Stacked (the phone's), the place's pill stands on the row's own start edge, the pal's.
        const edge = head ? head.getBoundingClientRect().left : c.getBoundingClientRect().left;
        const r = n.getBoundingClientRect(), cr = c.getBoundingClientRect();
        return { wide, toPicker: Math.round((r.left - w.getBoundingClientRect().left) * 10) / 10, toEdge: Math.round((r.left - edge) * 10) / 10, inRow: r.left >= cr.left - 0.5 && r.right <= cr.right + 0.5, shown: r.width > 0 && r.height > 0 };
      })()`);
      assert.ok(why.shown && why.inRow, `${v.name}: why said in the row ${J(why)}`);
      assert.ok(Math.abs(why.toPicker) <= 0.5, `${v.name}: why ${why.toPicker}px off its picker's start edge ${J(why)}`);
      // On the desktop, the Runs on column's edge; on the phone, the picker beside the model or wrapped under it on the
      // row's start edge, never before it.
      if (why.wide) assert.ok(Math.abs(why.toEdge) <= 0.5, `${v.name}: why ${why.toEdge}px off the Runs on column's edge ${J(why)}`);
      else assert.ok(why.toEdge >= -0.5, `${v.name}: why ${why.toEdge}px before the row's start edge ${J(why)}`);
    }
  } finally {
    chain?.done();
    await app.close();
  }
});

/** In the page: how far each part of every role's row stands from the row's own start edge (its right edge right to
 *  left), by part, each a list of the distances found; `why`, a refused removal's line, put in the row to be read. */
const fromRowStart = `(() => {
  const out = {};
  for (const c of document.querySelectorAll('.rlp .rlg>.rlc')) {
    const rtl = getComputedStyle(c).direction === 'rtl', cr = c.getBoundingClientRect();
    const why = document.createElement('span');
    why.className = 'q rl-why';
    why.textContent = 'Refused';
    c.append(why);
    const parts = { pal: c.querySelector(':scope>.rls'), name: c.querySelector('.rlh>b'), when: c.querySelector('.rl-when'), model: c.querySelector('.rlm .u-mp-chip'), figures: c.querySelector('.rl-ld'), why };
    for (const [k, e] of Object.entries(parts)) {
      if (!e?.getClientRects().length) continue;
      const r = e.getBoundingClientRect(), off = Math.round((rtl ? cr.right - r.right : r.left - cr.left) * 10) / 10;
      (out[k] ??= []).includes(off) || out[k].push(off);
    }
    why.remove();
  }
  return out;
})()`;

/** The app on a hub that offers capsules (`feat:capsules`) or does not, at the desktop's frame, its first project's Roles
 *  open. Each a hub of its own: with capsules on the page makes no pal at all, so taking the attribute off is not "off". */
async function rolesOn(t, capsules) {
  const app = await withHubEnv({ PILL_HUB_FEATURES: capsules ? "none,capsules" : "none" }, () => openApp({ width: 1440, height: 900, hover: true, signal: t.signal }));
  try {
    if (capsules) await app.until(`document.documentElement.hasAttribute('data-capsule')`, 30_000);
    await app.run(`location.hash = ${J(`#/p/${encodeURIComponent(app.world.projects[0])}/roles`)}`);
    await app.until(`document.querySelectorAll('.rlp .rlc .rl-at select').length >= 3 && document.querySelectorAll('.rlp .rlc .rl-desc').length > 0`, 30_000);
    assert.equal(await app.run(`document.documentElement.hasAttribute('data-capsule')`), capsules, "what the hub says of capsules");
    return app;
  } catch (e) {
    await app.close();
    throw e;
  }
}
/** The list held to a width, whatever the window (a page opened again keeps it), with more rules put on it or not. */
const listAt = async (app, w, more = "") => {
  await app.run(`(() => { const s = document.getElementById('rl-list') ?? document.head.appendChild(Object.assign(document.createElement('style'), { id: 'rl-list' })); s.textContent = ${J(`.rlp>.rlp-sec{width:${w}px!important;flex:none!important;justify-self:start!important}${more}`)}; return true; })()`);
  await app.until(`Math.round(document.querySelector('.rlp>.rlp-sec').getBoundingClientRect().width) === ${w}`, 5_000);
  await new Promise((r) => setTimeout(r, 200));
};

/** In the page: each row's figures said as `used` and `waiting` for a moment (the row's own put back), and what goes
 *  wrong: a figure broken or cut, over the stepper, or with the meter through it. `lines`: how many lines they took. */
const figuresAt = (used, waiting) => `(() => {
  const bad = [], lines = [];
  for (const c of document.querySelectorAll('.rlp .rlg>.rlc')) {
    const n = c.querySelector('.rlh>b').textContent, ld = c.querySelector('.rl-ld'), own = [...ld.childNodes];
    const span = (words, cls) => Object.assign(document.createElement('span'), { textContent: words, className: cls });
    const said = [span(${J(used)}, ''), span(${J(waiting)}, 'rl-wait')];
    said[0].dir = 'ltr';
    ld.replaceChildren(...said);
    const box = ld.getBoundingClientRect(), st = c.querySelector('.rl-ao.nst').getBoundingClientRect(), bar = c.querySelector('.rl-bar')?.getBoundingClientRect();
    const rs = said.map((e) => e.getBoundingClientRect());
    lines.push(new Set(rs.map((r) => Math.round(r.top / 4))).size);
    rs.forEach((r, i) => {
      const what = n + ': ' + said[i].textContent;
      if (r.height > 21) bad.push(what + ' broken over lines');
      if (r.left < box.left - 0.5 || r.right > box.right + 0.5) bad.push(what + ' past its room');
      if (r.right > st.left + 0.5 && r.left < st.right - 0.5 && r.bottom > st.top + 0.5 && r.top < st.bottom - 0.5) bad.push(what + ' under the stepper');
      if (bar && bar.top < r.bottom - 0.5) bad.push(what + ' with the meter through it');
    });
    if (rs[0].right > rs[1].left - 7.5 && rs[1].right > rs[0].left - 7.5 && Math.abs(rs[0].top - rs[1].top) < 4) bad.push(n + ': the two figures touch');
    ld.replaceChildren(...own);
  }
  return { bad, lines: [...new Set(lines)] };
})()`;
/** In the page: a role with no limit draws nothing under its figures, at any shape; and wide, its stepper stands as far
 *  under them as a role's with a meter. Both kinds must be there. */
const noLimit = `(() => {
  const bad = [], rows = [...document.querySelectorAll('.rlp .rlg>.rlc')], open = rows.filter((c) => c.querySelector('.rl-tr.rl-open'));
  if (!open.length || open.length === rows.length) return [open.length + ' of ' + rows.length + ' rows with no limit'];
  for (const c of open) { const e = c.querySelector('.rl-tr.rl-open'), cs = getComputedStyle(e); if (e.getClientRects().length && cs.backgroundColor !== 'rgba(0, 0, 0, 0)') bad.push(c.querySelector('.rlh>b').textContent + ': a line under its figures'); }
  if (getComputedStyle(document.querySelector('.rlp .rl-hd')).display !== 'none') {
    const down = [...new Set(rows.map((c) => Math.round((c.querySelector('.rl-ao.nst').getBoundingClientRect().top - c.querySelector('.rl-ld').getBoundingClientRect().top) * 2) / 2))];
    if (down.length > 1) bad.push('steppers ' + down.join(' and ') + 'px under their figures');
  }
  return bad;
})()`;

for (const on of [true, false]) test(`Roles with capsules ${on ? "on: no pal and no gutter where it stood" : "off: the pal keeps its track"}, at every width, either way it reads`, async (t) => {
  const app = await rolesOn(t, on);
  // Where capacity comes up beside the pills: the pal's 36 and its 12 are not there with capsules on.
  const one = on ? 781 : 829;
  try {
    // One role with no limit (Hive) and one with (Tester), so both are on the page; and the model's name the two
    // bands are sized by.
    const own = rows(app.hub, "role").filter((r) => r.scope?.project === app.world.projects[0]);
    cmd(app.hub, "role.update", { role: own.find((r) => r.project_role === "hive").id, clear: ["at_once"] });
    cmd(app.hub, "role.update", { role: own.find((r) => r.name === "Tester").id, at_once: 4, model: "claude-opus-5-5", harness: "claude-code", effort: "xhigh" });
    await app.until(`[...document.querySelectorAll('.rlp .rlm .u-mp-chip')].some((c) => /Opus 5\\.5\\s*Extra high/.test(c.textContent))`, 10_000);
    await app.until(`(${noLimit}).every((b) => !/ rows with no limit$/.test(b))`, 10_000);
    for (const finger of [false, true]) {
      await app.send("Emulation.setTouchEmulationEnabled", finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      await app.send("Emulation.setEmulatedMedia", { features: finger ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [] });
      await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 1032, deviceScaleFactor: 0, mobile: false });
      await app.until(`matchMedia('(pointer: coarse)').matches === ${finger}`, 5_000);
      for (const w of [600, 601, 667, one - 1, one, one + 49, 900, 979, 980]) {
        await listAt(app, w);
        // The page draws the pal anew for the list's width (Roles.tsx's PAL, PAL_NARROW), a moment after the row takes its shape.
        if (!on) await app.until(`[...document.querySelectorAll('.rlp .rlc>.rls>:is(.pps,.ab-av)')].every((e) => Math.round(e.getBoundingClientRect().height) === ${w > 600 ? 54 : 44})`, 10_000);
        for (const rtl of [false, true]) {
          await app.run(RTL.attr[rtl ? 0 : 1]);
          await new Promise((r) => setTimeout(r, 150));
          const at = `${finger ? "a finger" : "a mouse"}, a list of ${w}${rtl ? ", right to left" : ""}`;
          const off = await app.run(fromRowStart);
          const medium = w >= 601 && w < 980;
          // The pal's track and the gap after it: 36 and 12 in two bands, 36 and 20 wide; stacked, 30 and 12, for the
          // name alone.
          const name = on ? 0 : medium ? 48 : w >= 980 ? 56 : 42;
          assert.deepEqual(off.name, [name], `${at}: the name ${J(off)}`);
          assert.deepEqual(off.when, [w <= 600 ? 0 : name], `${at}: when to use it ${J(off)}`);
          assert.equal(!!off.pal, !on, `${at}: the pal ${J(off)}`);
          // Under who it is, but where wide gives it a column of its own; the figures too, till they stand beside it.
          if (w < 980) assert.deepEqual(off.model, [medium ? name : 0], `${at}: the model ${J(off)}`);
          if (w < one) assert.deepEqual(off.figures, [medium ? name : 0], `${at}: the figures ${J(off)}`);
          // Under the name, wherever it stands: the row's edge stacked, or with no pal.
          assert.deepEqual(off.why, [w <= 600 ? 0 : name], `${at}: why a removal was refused ${J(off)}`);
          // And the rest of the row holds: one set of edges, who it is up to its actions, nothing cut or sideways.
          assert.deepEqual(await app.run(rowCraft), [], `${at}: its craft`);
          assert.deepEqual(await app.run(noLimit), [], `${at}: no limit`);
          // A big role, full and starved, on one line; past any real count, on two at most, each whole.
          assert.deepEqual(await app.run(figuresAt("100 / 100", "12 waiting")), { bad: [], lines: [1] }, `${at}: three digits`);
          const most = await app.run(figuresAt("999 / 999", "99 waiting"));
          assert.deepEqual(most.bad, [], `${at}: the longest figures`);
          assert.ok(most.lines.every((n) => n <= 2), `${at}: the longest figures ${J(most)}`);
        }
      }
      await app.run(RTL.attr[1]);
    }
  } finally {
    await app.close();
  }
});

/** In the page: how far the header's two actions stand from the title bar's end edge (`end`) and the list's start edge
 *  (`start`), whichever way the page reads. `bar`: under the title, in a bar of their own. */
const headActs = `(() => {
  const a = document.querySelector('.rlp .rlp-acts'), r = a.getBoundingClientRect(), rtl = getComputedStyle(a).direction === 'rtl';
  const head = a.closest('.mh'), l = document.querySelector('.rlp>.rlp-sec').getBoundingClientRect(), px = (n) => Math.round(n * 10) / 10;
  const h = head?.getBoundingClientRect();
  return { bar: !head, start: px(rtl ? l.right - r.right : r.left - l.left), end: h ? px(rtl ? r.left - h.left : h.right - r.right) : null };
})()`;
test("Roles' two actions: at the title's end with room, on the list's start edge under it without, either way it reads", async (t) => {
  const app = await rolesOn(t, true);
  try {
    // Turned by the attribute, and by the page's CSS alone.
    for (const [w, bar] of [[1000, false], [360, true]]) {
      await listAt(app, w);
      await app.until(`!!document.querySelector('.rlp>.rlp-bar') === ${bar}`, 5_000);
      const ltr = await app.run(headActs);
      assert.equal(ltr.bar, bar, `a list of ${w}`);
      if (bar) assert.equal(ltr.start, 0, `a list of ${w}: ${J(ltr)}`);
      for (const [way, [turn, back]] of Object.entries(RTL)) {
        await app.run(turn);
        const rtl = await app.run(headActs);
        await app.run(back);
        // The bar's own physical padding (4 at its left) aside.
        if (bar) assert.equal(rtl.start, 0, `a list of ${w}, right to left by ${way}: ${J(rtl)}`);
        else assert.ok(rtl.end <= 4 && ltr.end <= 4, `a list of ${w}, right to left by ${way}: ${J({ ltr, rtl })}`);
      }
    }
  } finally {
    await app.close();
  }
});

test("a phone's panes stand edge to edge either way they read: Roles, Queue, a thread; Roles' actions on its gutter", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    const project = app.world.projects[0];
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 0, mobile: true });
    await app.until(`!!document.querySelector('.app.r27.phn')`, 10_000);
    const thread = rows(app.hub, "thread").find((r) => r.project === project && r.state !== "archived").id;
    const PANE = `[...document.querySelectorAll('.app.r27.phn>:is(.main,.th)')].find((e) => e.getClientRects().length)`;
    for (const [screen, there] of [[{ kind: "roles" }, ".main.rlp .rlp-acts"], [{ kind: "queue" }, ".main .pgh"], [{ kind: "thread", id: thread }, ".th .thh"]]) {
      await app.run(`__pill.go(${J({ project: screen.kind === "queue" ? null : project, screen })})`);
      await app.until(`!!document.querySelector(${J(`.app.r27.phn>${there}`)})`, 20_000);
      for (const [way, turn, back] of [["left to right", "true", "true"], ...Object.entries(RTL).map(([k, v]) => [`right to left by ${k}`, ...v])]) {
        await app.run(turn);
        await new Promise((r) => setTimeout(r, 150));
        const pane = await app.run(`(() => { const e = ${PANE}, r = e.getBoundingClientRect(), cs = getComputedStyle(e); return { left: r.left, right: innerWidth - r.right, margins: [cs.marginLeft, cs.marginRight] }; })()`);
        const acts = screen.kind === "roles" ? await app.run(headActs) : null;
        const sec = screen.kind === "roles" ? await app.run(`(() => { const r = document.querySelector('.rlp>.rlp-sec').getBoundingClientRect(); return [r.left, innerWidth - r.right]; })()`) : null;
        await app.run(back);
        assert.deepEqual(pane, { left: 0, right: 0, margins: ["0px", "0px"] }, `${screen.kind}, ${way}`);
        if (acts) assert.deepEqual([acts.bar, acts.start, sec], [true, 0, [16, 16]], `Roles' actions and list, ${way}`);
      }
    }
  } finally {
    await app.close();
  }
});

test("Roles' place pill: a step up under a pointer, two in keyboard focus, none left by a click; a place of its own always firmer", async (t) => {
  const app = await rolesOn(t, true);
  try {
    const project = app.world.projects[0];
    const card = (name) => `[...document.querySelectorAll('.rlp .rlc')].find((li) => li.querySelector('.rlh > b')?.textContent === ${J(name)})`;
    const tester = rows(app.hub, "role").find((r) => r.name === "Tester" && r.scope?.project === project);
    const targets = await app.run(`__pill.the().read('places.targets', { project: ${J(project)} })`);
    const machine = (targets?.groups ?? []).flatMap((g) => g.targets).find((x) => x.available && x.kind === "node");
    const other = await app.run(`[...document.querySelectorAll('.rlp .rlh>b')].map((b) => b.textContent).find((n) => n !== 'Tester')`);
    cmd(app.hub, "role.update", { role: tester.id, target: machine.target });
    await app.until(`!${card("Tester")}.querySelector('.rl-at').hasAttribute('data-inherit') && ${card(other)}.querySelector('.rl-at').hasAttribute('data-inherit')`, 10_000);
    const sel = (name) => `${card(name)}.querySelector('.rl-at select')`;
    /** The pill's fill as how much of the text's colour it is, in hundredths. */
    const tone = async (name) => {
      await new Promise((r) => setTimeout(r, 250));
      const c = await app.run(`getComputedStyle(${sel(name)}).backgroundColor`);
      const m = c.match(/(?:\/ |rgba\(\d+, \d+, \d+, )([\d.]+)\)$/);
      assert.ok(m, `a thinned fill: ${c}`);
      return Math.round(Number(m[1]) * 100);
    };
    const mouse = async (type, name, more = {}) => {
      const at = name ? await app.run(`(() => { const e = ${sel(name)}; e.scrollIntoView({ block: 'center' }); const r = e.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`) : { x: 0, y: 0 };
      await app.send("Input.dispatchMouseEvent", { type, ...at, ...more });
    };
    const key = async (k, code = k, vk = 0) => { for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: k, code, windowsVirtualKeyCode: vk }); };
    // A person's own click: it opens the select's list, and a second closes it. Nothing here says how it is focused.
    const click = async (name) => {
      for (let i = 0; i < 2; i++) {
        await mouse("mousePressed", name, { button: "left", buttons: 1, clickCount: 1 });
        await mouse("mouseReleased", name, { button: "left", clickCount: 1 });
        await new Promise((r) => setTimeout(r, 300));
      }
    };
    const focused = (name) => app.run(`document.activeElement === ${sel(name)} && ${sel(name)}.matches(':focus-visible')`);
    /** Tab onto it from the control before it. */
    const tabTo = async (name) => {
      await app.run(`${card(name)}.querySelector('.rlm .u-mp-chip').focus()`);
      await key("Tab", "Tab", 9);
      assert.equal(await focused(name), true, `${name}: tabbed to`);
    };
    const got = {};
    for (const name of ["Tester", other]) {
      const value = await app.run(`${sel(name)}.value`);
      await mouse("mouseMoved", null);
      const rest = await tone(name);
      await mouse("mouseMoved", name);
      const hover = await tone(name);
      await click(name);
      const over = await tone(name);
      await mouse("mouseMoved", null);
      // The browser calls a clicked select's focus visible: were it not to, this would hold with no mark at all.
      assert.equal(await focused(name), true, `${name}: clicked, and :focus-visible all the same`);
      const clicked = await tone(name);
      // The window left and come back to: focused again, with no key pressed.
      await app.run(`(() => { const s = ${sel(name)}; s.blur(); s.focus(); return true; })()`);
      assert.equal(await focused(name), true, `${name}: focused again`);
      const back = await tone(name);
      // A modifier alone is no move to the keyboard; any other key is.
      await key("Shift", "ShiftLeft", 16);
      const shift = await tone(name);
      await key("F9", "F9", 120);
      const thenKey = await tone(name);
      await app.run(`document.activeElement.blur()`);
      await tabTo(name);
      const keyed = await tone(name);
      // A swipe begun on it: pressed, never focused. Tab onto it after that is the keyboard's still.
      await app.run(`(() => { const s = ${sel(name)}; s.blur(); s.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'touch' })); s.dispatchEvent(new PointerEvent('pointercancel', { bubbles: true, pointerType: 'touch' })); return true; })()`);
      await tabTo(name);
      const swiped = await tone(name);
      await app.run(`document.activeElement.blur()`);
      assert.equal(await app.run(`${sel(name)}.value`), value, `${name}: its place as it was`);
      got[name] = { rest, hover, over, clicked, back, shift, thenKey, keyed, swiped };
    }
    assert.deepEqual(got, {
      Tester: { rest: 10, hover: 14, over: 14, clicked: 10, back: 10, shift: 10, thenKey: 18, keyed: 18, swiped: 18 },
      [other]: { rest: 6, hover: 10, over: 10, clicked: 6, back: 6, shift: 6, thenKey: 14, keyed: 14, swiped: 14 },
    });
  } finally {
    await app.close();
  }
});

test("Roles' place pill under a finger: a tap leaves no pointer's tone behind, inherited or its own", async (t) => {
  const app = await rolesOn(t, false);
  try {
    const project = app.world.projects[0];
    await app.send("Emulation.setDeviceMetricsOverride", { width: 834, height: 1194, deviceScaleFactor: 0, mobile: false });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: ["hover", "any-hover"].map((name) => ({ name, value: "none" })).concat(["pointer", "any-pointer"].map((name) => ({ name, value: "coarse" }))) });
    await app.until(`matchMedia('(hover: none)').matches && matchMedia('(pointer: coarse)').matches`);
    const tester = rows(app.hub, "role").find((r) => r.name === "Tester" && r.scope?.project === project);
    const machine = (await app.run(`__pill.the().read('places.targets', { project: ${J(project)} })`)).groups.flatMap((g) => g.targets).find((x) => x.available && x.kind === "node");
    cmd(app.hub, "role.update", { role: tester.id, target: machine.target });
    const pill = (own) => `[...document.querySelectorAll('.rlp .rlc')].find((li) => li.querySelector('.rl-at') && li.querySelector('.rl-at').hasAttribute('data-inherit') === ${!own}).querySelector('.rl-at select')`;
    await app.until(`[...document.querySelectorAll('.rlp .rlc')].some((li) => li.querySelector('.rl-at') && !li.querySelector('.rl-at').hasAttribute('data-inherit'))`, 10_000);
    assert.deepEqual(await app.run(`[...new Set([...document.querySelectorAll('.rlp .rlc .rl-ao.nst')].map((e) => [e.querySelector(':scope > .q')?.textContent.trim(), getComputedStyle(e).paddingInlineEnd].join()))]`), ["at once,12px"], "the stepper's words end as far in as every pill's");
    const tone = async (own) => (await new Promise((r) => setTimeout(r, 300)), app.run(`getComputedStyle(${pill(own)}).backgroundColor`));
    for (const own of [false, true]) {
      const rest = await tone(own);
      const at = await app.run(`(() => { const e = ${pill(own)}; e.scrollIntoView({ block: 'center' }); const r = e.getBoundingClientRect(); return { x: r.left + 20, y: r.top + r.height / 2 }; })()`);
      await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at] });
      await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      // The browser holds a tapped control as pointed at until the next tap lands elsewhere.
      await app.until(`${pill(own)}.matches(':hover')`, 5_000);
      assert.equal(await tone(own), rest, own ? "a place of its own" : "inherited");
      await app.run(`(document.activeElement?.blur(), true)`);
    }
  } finally {
    await app.close();
  }
});

test("Roles' Edit and More keep one line from 601 up, however wide Edit is: no gap opens over the model", async (t) => {
  const app = await rolesOn(t, true);
  try {
    // Each row: whether More stands beside Edit, and how far the model is under the name.
    const READ = `[...document.querySelectorAll('.rlp .rlg>.rlc')].map((c) => { const q = (s) => c.querySelector(s).getBoundingClientRect(), mid = (r) => (r.top + r.bottom) / 2; return { beside: Math.abs(mid(q('.rl-edit')) - mid(q('.rla>.ib'))) < 1, gap: Math.round(q('.rlm').top - q('.rlb').bottom) }; })`;
    for (const w of [601, 780, 781, 979, 980]) {
      await listAt(app, w);
      const was = await app.run(READ);
      assert.ok(was.length >= 3 && was.every((r) => r.beside), `a list of ${w}: ${J(was)}`);
      // Edit in longer words than its track was sized for.
      await listAt(app, w, ".rlp .rla>.btn.rl-edit.rl-edit{min-width:88px!important}");
      assert.deepEqual(await app.run(READ), was, `a list of ${w}, a wider Edit`);
    }
  } finally {
    await app.close();
  }
});

/** What layout-lint's own walk of the page (rolesPage) says of its rows' edges, or that it could not read them. */
const rolesSaid = async (app) => {
  const findings = [];
  await rolesPage(app, app.world.projects[0], "1440x900", findings, null);
  return findings.filter((f) => f.rule === "start-edge" || f.rule === "missing-view");
};
// The two bands as roles.css lays them for a pal, laid so with none drawn: 36 and 12 left empty.
const gutter = (columns, areas) => `html[data-capsule] .rlp.rlp .rlg.rlg{grid-template-columns:${columns}!important}html[data-capsule] .rlp.rlp .rlg>.rlc{grid-template-areas:${areas}!important}`;
const TWO_BANDS = [
  [667, gutter("36px fit-content(260px) minmax(0,1fr) var(--rl-act)", '"pal body body act" "pal model where where" "pal cap cap cap"')],
  [900, gutter("36px fit-content(260px) minmax(0,1fr) minmax(240px,1fr) var(--rl-act)", '"pal body body body act" "pal model where cap cap"')],
];
test("layout-lint's Roles walk, capsules on: a two-band row that keeps the pal's gutter is said, one that does not is not", async (t) => {
  const app = await rolesOn(t, true);
  try {
    for (const [w, bad] of TWO_BANDS) {
      await listAt(app, w);
      const names = await app.run(`[...document.querySelectorAll('.rlp .rlg>.rlc .rlh>b')].map((b) => b.textContent.trim())`);
      assert.deepEqual(await rolesSaid(app), [], `a list of ${w}, as it is`);
      await listAt(app, w, bad);
      assert.deepEqual(await rolesSaid(app), names.map((n) => ({ view: "Roles [1440x900 ink]", rule: "start-edge", detail: `${n}: the Role box is 48px from the row's start` })), `a list of ${w}, the gutter back`);
    }
  } finally {
    await app.close();
  }
});

test("layout-lint's Roles walk, capsules off: a name beside its pal is no fault", async (t) => {
  const app = await rolesOn(t, false);
  try {
    for (const [w] of TWO_BANDS) {
      await listAt(app, w);
      assert.deepEqual(await rolesSaid(app), [], `a list of ${w}`);
    }
  } finally {
    await app.close();
  }
});
