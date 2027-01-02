// A role's own page and what is done from it (roles/RolePage.tsx, RoleNow.tsx, Fallbacks.tsx, AddRole.tsx,
// StillUsed.tsx): what each says and sends, against a real hub that offers the redesigned Roles, on a project whose roles
// are busy (roles-ux-world.mjs).

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";
import { at, media } from "./high-contrast-forced-colors-shots.mjs";
import { STOP, key, keyTo } from "./high-contrast-keyboard-shots.mjs";
import { chipName, closePicker, openPicker, pickRow, pickWithEffort, rowOf } from "./model-picker-ui.mjs";
import { cmd, madeId, rolesWorld, rows } from "./roles-ux-world.mjs";
import { load } from "./ts.mjs";

const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const settle = async (ok, ms = 20_000) => {
  for (let i = 0; i < ms / 100 && !ok(); i++) await new Promise((r) => setTimeout(r, 100));
  return ok();
};

/** The hub here is told to offer the redesigned Roles, beside what its track offers. */
process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "roles_ux_v2,-token_efficiency_settings_ui" });

const F = await load("roles/facts");
const C = await load("roles/capacity");
/** A role's facts, every group's in its page's order. */
const flat = ({ engine, execution, access }) => [...engine, ...execution, ...access];
const factsOf = (...a) => flat(F.factsOf(...a));
const alsoCopied = (...a) => flat(F.alsoCopied(...a));

test("a copy of a role takes what it is set to, never its approvals (its own level, or what it may approve), nor what is its model's under another", () => {
  const role = {
    id: "rol_1",
    name: "Reviewer",
    text: "Reads every change.",
    model: "Opus 5.6",
    source: "account",
    asks_first: "commands",
    context_window: "200k",
    compact: "auto",
    drafts_outward: false,
    may_decide: ["merge"],
    may_use: { connections: [], places: ["plc_1"] },
    picks_up: { outcomes: [], closes_on: [] },
    stuck_if_silent: 45,
  };
  assert.deepEqual(F.carried(role), { source: "account", may_use: { connections: [], places: ["plc_1"] }, context_window: "200k", stuck_if_silent: 45 });
  assert.deepEqual(F.carried(role, false), { may_use: { connections: [], places: ["plc_1"] }, stuck_if_silent: 45 });
  assert.deepEqual(F.carried(null), {});
  // What it takes along with no row in the sheet is said there; what it may approve stays behind.
  assert.deepEqual(alsoCopied(role), [["Source", "Account"], ["Context window", "200k tokens"], ["Quiet timeout", "45 min"], ["Limited to", "1 place"]]);
  assert.deepEqual(alsoCopied(role, false), [["Quiet timeout", "45 min"], ["Limited to", "1 place"]]);
});

test("a copy says every setting it takes along that its sheet has no row for, and says none it leaves behind", () => {
  /** Each field a copy carries unasked, at a value that is not the usual, and how the sheet says it. */
  const said = {
    source: ["api:Team key", "Source", "Team key"],
    context_window: ["200k", "Context window", "200k tokens"],
    prompt_cache_ttl: ["1h", "Prompt cache lifetime", "1 hour"],
    compact: ["ask", "Context compaction", "Asks first"],
    auto_compact_cold_over: [60_000, "Compact when idle over", "60k tokens"],
    auto_rotate_over: [150_000, "Fresh session when idle over", "150k tokens"],
    stuck_if_silent: [45, "Quiet timeout", "45 min"],
    drafts_outward: [true, "Drafts outward messages", "On"],
    may_use: [{ connections: ["con_1"], places: [] }, "Limited to", "1 integration"],
    picks_up: [{ outcomes: [], closes_on: ["check", "manual"] }, "Takes tasks closing on", "check, manual"],
  };
  const whole = { id: "rol_1", name: "Reviewer", asks_first: "commands", may_decide: ["merge"], ...Object.fromEntries(Object.entries(said).map(([k, [v]]) => [k, v])) };
  assert.deepEqual(Object.keys(F.carried(whole)).sort(), Object.keys(said).sort(), "each one carried, and nothing this does not name: never an approval");
  assert.equal(F.carried(whole).auto_rotate_over, 150_000);
  for (const [k, [v, label, value]] of Object.entries(said)) {
    assert.deepEqual(alsoCopied({ [k]: v }), [[label, value]], k);
    assert.deepEqual(factsOf({ [k]: v }), [[label, value]], `${k}: its page says it too`);
    // Under another model, what it says is still what it carries.
    assert.equal(alsoCopied({ [k]: v }, false).length, Object.keys(F.carried({ [k]: v }, false)).length, `${k}, under another model`);
  }
  assert.deepEqual(alsoCopied(whole, false).map(([l]) => l).filter((l) => ["Source", "Context window", "Prompt cache lifetime"].includes(l)), []);
  assert.deepEqual(alsoCopied({ source: "pill_router", prompt_cache_ttl: "5m", auto_rotate_over: 150_500 }), [["Source", "pill-router"], ["Prompt cache lifetime", "5 minutes"], ["Fresh session when idle over", "150500 tokens"]]);
  assert.deepEqual(alsoCopied({ source: "account" }), [["Source", "Account"]]);
  // Where the model picker picks the source, it says it: no fact does, on the page or in the sheet.
  assert.deepEqual([factsOf({ source: "account", context_window: "200k" }, true), alsoCopied({ source: "account" }, true, true)], [[["Context window", "200k tokens"]], []]);
  assert.deepEqual(alsoCopied({ context_window: "default", asks_first: "commands", may_decide: ["merge"] }), []);
});

test("a setting with a control beside it is never said as a fact too, nor taken along unasked by a copy", () => {
  const role = { source: "account", context_window: "200k", prompt_cache_ttl: "1h", auto_compact_cold_over: 60_000, auto_rotate_over: 150_000 };
  const labels = (list) => list.map(([l]) => l);
  const rest = ["Source", "Context window", "Compact when idle over"];
  assert.deepEqual(labels(factsOf(role, false, ["auto_rotate_over"])), ["Source", "Context window", "Prompt cache lifetime", "Compact when idle over"], "no prompt cache control: still said");
  assert.deepEqual(labels(factsOf(role, false, F.TUNED)), rest);
  for (const same of [true, false]) {
    const taken = F.carried(role, same, F.TUNED);
    assert.deepEqual([taken.prompt_cache_ttl, taken.auto_rotate_over], [undefined, undefined]);
    assert.equal(alsoCopied(role, same, false, F.TUNED).length, Object.keys(taken).length, "says each it takes, and no other");
  }
  assert.deepEqual(F.carried(role, true, []), F.carried(role));
});

test("threads at work stand longest first, and any that does not say since when after them all", () => {
  const order = (...since) => since.map((running_since, id) => ({ id, running_since })).sort(C.longestFirst).map((t) => t.id);
  assert.deepEqual(order(0, 300, undefined, 100, null, 200), [3, 5, 1, 0, 2, 4]);
  assert.deepEqual(order(undefined, 0), [0, 1]);
});

test("a copy's name is free, whatever the case of the ones taken", () => {
  assert.equal(F.copyName("Reviewer", ["Reviewer"]), "Reviewer copy");
  assert.equal(F.copyName("Reviewer", ["Reviewer", "reviewer COPY"]), "Reviewer copy 2");
  assert.equal(F.copyName("Reviewer", ["Reviewer copy", "Reviewer copy 2"]), "Reviewer copy 3");
});

test("the hub's refusals to remove a role, read into what holds it; any other is left in its own words", () => {
  assert.deepEqual(F.heldBy("3 threads are in this role"), { kind: "threads", n: 3 });
  assert.deepEqual(F.heldBy("1 threads are in this role"), { kind: "threads", n: 1 });
  assert.deepEqual(F.heldBy("2 items are held for this role; hand them to another holder first"), { kind: "tasks", n: 2 });
  assert.deepEqual(F.heldBy("prj_1 hands `spend_money` to this role; change who decides it there first"), { kind: "approval", gate: "spend money" });
  assert.equal(F.heldBy("a built-in role stays; empty its model to turn the job off"), null);
});

test("each fact stands in the group it belongs to: what the model runs on and how its context is kept are its engine's, never its access", () => {
  const role = {
    source: "pill_router", context_window: "200k", prompt_cache_ttl: "1h", compact: "ask", auto_compact_cold_over: 60_000, auto_rotate_over: 150_000,
    stuck_if_silent: 45, picks_up: { outcomes: ["out_1"], closes_on: ["check"] },
    drafts_outward: true, may_decide: ["spend_money"], may_use: { connections: ["con_1", "con_2"], places: [] },
  };
  const names = (f) => Object.fromEntries(Object.entries(f).map(([group, list]) => [group, list.map(([k]) => k)]));
  const context = ["Context window", "Prompt cache lifetime", "Context compaction", "Compact when idle over", "Fresh session when idle over"];
  const execution = ["Quiet timeout", "Takes tasks from", "Takes tasks closing on"];
  assert.deepEqual(names(F.factsOf(role)), { engine: ["Source", ...context], execution, access: ["Drafts outward messages", "Can approve", "Limited to"] });
  assert.deepEqual(names(F.factsOf(role, true)), { engine: context, execution, access: ["Drafts outward messages", "Can approve", "Limited to"] }, "the picker says the source");
  assert.deepEqual(names(F.alsoCopied(role, false)), { engine: context.slice(2), execution, access: ["Drafts outward messages", "Limited to"] }, "a copy under another model");
  assert.deepEqual(F.factsOf({}), { engine: [], execution: [], access: [] });
});

test("what a role is set to with no control on its page is said; the usual is not", () => {
  assert.deepEqual(factsOf({ compact: "auto", may_use: { connections: [], places: [] }, picks_up: { outcomes: [], closes_on: [] }, may_decide: [] }), []);
  assert.deepEqual(factsOf({ compact: "never", drafts_outward: true, picks_up: { outcomes: ["a", "b"] }, may_decide: ["merge"] }), [
    ["Context compaction", "Never"],
    ["Takes tasks from", "2 outcomes"],
    ["Drafts outward messages", "On"],
    ["Can approve", "merge"],
  ]);
  assert.equal(F.inheritedApprovals({ asks_first: "commands" }), "Ask before commands");
  assert.equal(F.inheritedApprovals({}), "Accept everything");
});

test("the threads named on a role's page are the ones its figure counts", () => {
  const hive = { id: "h", project_role: "hive" };
  assert.equal(C.takesRoom(hive, { state: "running", turn_by: { kind: "member" } }), false, "a member's own turn with Hive");
  assert.equal(C.takesRoom(hive, { state: "running", turn_by: { kind: "thread" } }), true);
  assert.equal(C.takesRoom({ id: "w" }, { state: "running", turn_by: { kind: "member" } }), true);
  assert.equal(C.takesRoom({ id: "w" }, { state: "idle" }), false);
  const queue = [
    { who: { thread: "a" }, waits_for: { kind: "role", role: "w" } },
    { who: { thread: "b" }, waits_for: { kind: "place", place: "p" } },
    { who: { thread: "c" }, waits_for: { kind: "role", role: "h" } },
    { who: { thread: "d" }, waits_for: { kind: "role", role: "w" } },
  ];
  assert.deepEqual(C.waitingIn("w", queue), ["a", "d"]);
  assert.equal(C.startsItself({}), true);
  assert.equal(C.startsItself({ auto_dispatch: false }), false);
});

test("a role's page against a real hub: its group, its live threads, its fallbacks, a copy, and a removal the hub refuses", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  let ids = {};
  try {
    const project = app.world.projects[0];
    ids = await rolesWorld(app.hub, project);
    const roleOf = (id) => rows(app.hub, "role").find((r) => r.id === id);
    const card = (name) => `[...document.querySelectorAll('.rlp .rxc')].find((li) => li.querySelector('.rxh > b')?.textContent === ${J(name)})`;
    const page = (name) => `document.querySelector('.rlp .rp-name')?.textContent.trim() === ${J(name)}`;
    const menu = (words) => `[...document.querySelectorAll('[data-slot=menu-content] .mi')].find((m) => m.textContent.trim() === ${J(words)})`;
    const list = `#/p/${encodeURIComponent(project)}/roles`;
    await app.run(`location.hash = ${J(list)}`);
    await app.until(`document.querySelectorAll('.rlp .rxc').length === 8`, 20_000);

    step("the roles with auto start off stand after the rest, under a head that counts them; the rest have none");
    const groups = () => app.run(`[...document.querySelectorAll('.rlp .rxg')].map((g) => [g.getAttribute('aria-labelledby') ? document.getElementById(g.getAttribute('aria-labelledby')).textContent.replace(/\\s+/g, ' ').trim() : '', [...g.querySelectorAll('.rxh > b')].map((b) => b.textContent)])`);
    const [on, off] = await groups();
    assert.equal(on[0], "");
    assert.equal(on[1].length, 7);
    assert.deepEqual(off, ["Auto start off 1", ["Launch creative"]]);

    step("how many models stand behind a role's own, beside it; which, in order, on hover and to a screen reader; a press goes where they are set");
    const behind = (name) => app.run(`(() => { const f = ${card(name)}.querySelector('.rx-fb'); if (!f) return null; const c = ${card(name)}.querySelector('.rxm .u-mp-chip').getBoundingClientRect(), r = f.getBoundingClientRect(); return { said: f.innerText.trim(), role: f.getAttribute('role'), title: f.title, label: f.getAttribute('aria-label'), after: Math.round(r.left - c.right), off: Math.round(Math.abs(r.top + r.bottom - c.top - c.bottom) / 2) }; })()`);
    assert.deepEqual(await behind("Reviewer"), { said: "+2", role: "img", title: "Fallbacks in order: Sonnet 5.5, GPT-6.1 Terra", label: "Fallbacks in order: Sonnet 5.5, GPT-6.1 Terra", after: 6, off: 0 });
    assert.deepEqual(await behind("Workhorse"), { said: "+1", role: "img", title: "Fallback: Sonnet 5.5", label: "Fallback: Sonnet 5.5", after: 6, off: 0 });
    assert.equal(await behind("Writer"), null, "none: nothing said");
    assert.equal(await app.run(`/→/.test(document.querySelector('.rlp .rx-led').textContent)`), false, "no list of them in the row");
    const middle = await app.run(`(() => { const r = ${card("Reviewer")}.querySelector('.rx-fb').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...middle, button: "left", clickCount: 1 });
    await app.until(`location.hash === ${J(`${list}/${ids.Reviewer}`)} && ${page("Reviewer")}`);
    await app.run(`location.hash = ${J(list)}`);
    await app.until(`document.querySelectorAll('.rlp .rxc').length === 8`, 20_000);

    step("pressed as a link is for a new tab (Ctrl, Cmd, the middle button), it opens the page in one and this tab stays; with Shift or Alt, nothing");
    const at2 = await app.run(`(() => { window.__opened = []; window.__open = window.open; window.open = (...a) => (window.__opened.push(a), null); const r = ${card("Reviewer")}.querySelector('.rx-fb').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    const pressed = async (button, modifiers) => {
      await app.run(`(window.__opened = [], true)`);
      for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at2, button, modifiers, clickCount: 1 });
      await new Promise((r) => setTimeout(r, 200));
      return app.run(`({ opened: window.__opened, hash: location.hash })`);
    };
    const apart = { opened: [[await app.run(`location.href.replace(/#.*/, '') + ${J(`${list}/${ids.Reviewer}`)}`), "_blank", "noopener"]], hash: list };
    const CDP = { alt: 1, ctrl: 2, meta: 4, shift: 8 };
    assert.deepEqual(await pressed("left", CDP.ctrl), apart, "Ctrl");
    assert.deepEqual(await pressed("left", CDP.meta), apart, "Cmd");
    assert.deepEqual(await pressed("left", CDP.meta | CDP.shift), apart, "Cmd and Shift");
    assert.deepEqual(await pressed("middle", 0), apart, "the middle button");
    for (const k of ["shift", "alt"]) assert.deepEqual(await pressed("left", CDP[k]), { opened: [], hash: list }, k);
    assert.equal(await app.run(`${card("Reviewer")}.querySelector('.rx-fb').tabIndex`), -1, "no stop of its own");
    await app.run(`(window.open = window.__open, getSelection().removeAllRanges(), true)`);

    step("its page: at its own address, its threads at work and the turns waiting, by name");
    await app.run(`${card("Reviewer")}.querySelector('.rx-go').click()`);
    await app.until(`location.hash === ${J(`${list}/${ids.Reviewer}`)} && ${page("Reviewer")}`);
    await app.until(`document.querySelectorAll('.rlp .rp-now ul').length === 2`, 20_000);
    const now = await app.run(`({ fig: document.querySelector('.rlp .rp-fig').textContent.replace(/\\s+/g, ' ').trim(), lists: [...document.querySelectorAll('.rlp .rp-now ul')].map((u) => [u.getAttribute('aria-label'), u.querySelectorAll('li').length]) })`);
    assert.match(now.fig, /^2\s?of 2 active\s?2 waiting$/);
    assert.deepEqual(now.lists, [["Active threads", 2], ["Waiting threads", 2]]);

    step("each thread at work says for how long, one only just started too");
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.rlp .rp-now ul[aria-label="Active threads"] li')].map((l) => /^(?:now|\\d+ (?:s|min))$/.test(l.querySelector('.rp-te')?.textContent.trim() ?? ''))`), [true, true]);
    await app.until(`/^\\d/.test(document.querySelector('.rlp .rp-now .rp-te').textContent.trim())`, 30_000);

    step("right to left, a number stays before its word, a sentence ends in its full stop, and the count of what stands behind a model its plus");
    // Whether a line's first letter is drawn left of its last: its words may be several pieces of text (`2`, ` waiting`).
    const order = (sel) => app.run(`(() => { const w = document.createTreeWalker(document.querySelector(${J(sel)}), NodeFilter.SHOW_TEXT), all = []; while (w.nextNode()) for (let i = 0; i < w.currentNode.data.length; i++) if (w.currentNode.data[i].trim()) all.push([w.currentNode, i]); const at = ([t, i]) => { const r = document.createRange(); r.setStart(t, i); r.setEnd(t, i + 1); return r.getBoundingClientRect().left; }; return all.length > 1 && at(all[0]) < at(all.at(-1)); })()`);
    await app.run(`document.documentElement.dir = 'rtl'; true`);
    assert.equal(await order(".rlp .rp-fig > .rp-of"), true, "2 of 2 active");
    assert.equal(await order(".rlp .rp-fig > .rx-wait"), true, "2 waiting");
    assert.equal(await order(".rlp .rp-now .rp-te"), true, "how long a thread has run");
    // A field's own letters can't be measured: how it is set.
    assert.deepEqual(await app.run(`(({ unicodeBidi, textAlign }) => [unicodeBidi, textAlign])(getComputedStyle(document.querySelector('.rlp .rp-when textarea')))`), ["plaintext", "right"]);
    await app.run(`document.documentElement.removeAttribute('dir'); true`);

    step("its meter's track is the list's own tone, so an idle role's reads as an empty meter here too");
    const tint = (sel) => app.run(`(() => { const e = document.querySelector(${J(sel)}), probe = document.createElement('i'); probe.style.background = 'var(--rl-tint-4)'; e.append(probe); const out = [getComputedStyle(e).backgroundColor, getComputedStyle(probe).backgroundColor]; probe.remove(); return out; })()`);
    const [track, tone4] = await tint(".rlp .rp-now > .rx-tr");
    assert.equal(track, tone4);

    step("in forced colors, how full a role is still shows, full or not");
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "forced-colors", value: "active" }] });
    const bar = (sel) => app.run(`(() => { const f = (e) => getComputedStyle(e).backgroundColor, i = document.querySelector(${J(sel)}), t = getComputedStyle(i.parentElement); return { fill: f(i), track: f(i.parentElement), edge: parseFloat(t.borderTopWidth) > 0 ? t.borderTopColor : 'none', ground: f(document.body) }; })()`);
    const shows = async (sel, what) => {
      const b = await bar(sel);
      // Outlined, and filled as far as it is: neither the fill nor the outline is the page's own colour.
      assert.ok(b.fill !== b.track && b.fill !== b.ground && b.edge !== "none" && b.edge !== b.ground, `${what}: ${J(b)}`);
    };
    await shows(".rlp .rp-now[data-full] .rx-in", "its page, full");
    await app.run(`location.hash = ${J(list)}`);
    await app.until(`!!document.querySelector('.rlp .rx-load[data-full] .rx-in') && !!document.querySelector('.rlp .rx-load:not([data-full]) .rx-in')`, 20_000);
    await shows(".rlp .rx-load[data-full] .rx-in", "the list, full");
    await shows(".rlp .rx-load:not([data-full]) .rx-in", "the list, not full");
    await app.send("Emulation.setEmulatedMedia", { features: [] });
    await app.run(`document.documentElement.dir = 'rtl'; true`);
    const plus = `(() => { const t = document.querySelector('.rlp .rx-fb > .u-mp-place-b').firstChild, at = (i) => { const r = document.createRange(); r.setStart(t, i); r.setEnd(t, i + 1); return r.getBoundingClientRect().left; }; return t.data[0] === '+' && at(0) < at(1); })()`;
    assert.equal(await app.run(plus), true, "+1, never 1+");
    await app.run(`document.documentElement.removeAttribute('dir'); true`);
    await app.run(`location.hash = ${J(`${list}/${ids.Reviewer}`)}`);
    await app.until(`${page("Reviewer")} && document.querySelectorAll('.rlp .rp-fb > ol > li').length === 2`, 20_000);

    step("a fallback taken off, and the last one: the list kept, then emptied");
    const drop = (m) => app.run(`document.querySelector('.rlp [aria-label=${J(`Remove fallback ${m}`)}]').click()`);
    await drop("Sonnet 5.5");
    assert.ok(await settle(() => J(roleOf(ids.Reviewer).fallbacks.map((f) => f.model)) === J(["GPT-6.1 Terra"])), J(roleOf(ids.Reviewer).fallbacks));
    await app.until(`document.querySelectorAll('.rlp .rp-fb > ol > li').length === 1`);
    await drop("GPT-6.1 Terra");
    assert.ok(await settle(() => roleOf(ids.Reviewer).fallbacks.length === 0));
    cmd(app.hub, "role.update", { role: ids.Reviewer, fallbacks: [{ model: "Sonnet 5.5", harness: "claude-code", effort: "High" }] });
    await app.until(`document.querySelectorAll('.rlp .rp-fb > ol > li').length === 1`);

    step("auto start and approvals, each saved as it is changed");
    await app.run(`document.querySelector('.rlp .rp-sw [role=switch]').click()`);
    assert.ok(await settle(() => roleOf(ids.Reviewer).auto_dispatch === false));
    await app.run(`document.querySelector('.rlp .rp-sw [role=switch]').click()`);
    assert.ok(await settle(() => roleOf(ids.Reviewer).auto_dispatch !== false));
    const level = (v) => app.run(`(() => { const s = document.querySelector('.rlp [aria-label="Approvals for Reviewer"]'); s.value = ${J(v)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    await level("commands");
    assert.ok(await settle(() => roleOf(ids.Reviewer).asks_first === "commands"));
    await level("");
    assert.ok(await settle(() => !roleOf(ids.Reviewer).asks_first));

    step("a place or a level pressed keeps no focus tone; the next key brings it back");
    const tone = async (label) => (await new Promise((r) => setTimeout(r, 250)), app.run(`getComputedStyle(document.querySelector('.rlp .rp [aria-label=${J(label)}]')).backgroundColor`));
    for (const label of ["Where Reviewer runs", "Approvals for Reviewer"]) {
      const rest = await tone(label);
      await app.run(`(() => { const s = document.querySelector('.rlp .rp [aria-label=${J(label)}]'); s.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'mouse' })); s.focus(); return true; })()`);
      assert.equal(await app.run(`document.activeElement.matches(':focus-visible')`), true, `${label}: the browser calls it visible all the same`);
      assert.equal(await tone(label), rest, `${label}: pressed`);
      for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "F9", code: "F9", windowsVirtualKeyCode: 120 });
      assert.notEqual(await tone(label), rest, `${label}: then a key`);
      await app.run(`document.activeElement.blur()`);
    }

    step("files, saved as pressed; when to use it, only by its Save, and Cancel puts the saved words back");
    const words = roleOf(ids.Reviewer).text;
    const seg = (w) => app.run(`[...document.querySelectorAll('.rlp .rp-l .u-seg > button')].find((b) => b.textContent.trim() === ${J(w)}).click()`);
    await seg("Edits");
    assert.ok(await settle(() => !roleOf(ids.Reviewer).reads_only));
    await seg("Read only");
    assert.ok(await settle(() => roleOf(ids.Reviewer).reads_only === true));
    const write = (w) => app.run(`(() => { const e = document.querySelector('.rlp .rp-when textarea'); e.value = ${J(w)}; e.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    const foot = (w) => `[...document.querySelectorAll('.rlp .rp-foot button')].find((b) => b.textContent.trim() === ${J(w)})`;
    assert.equal(await app.run(`!!document.querySelector('.rlp .rp-foot')`), false, "no Save while nothing differs");
    await write("Half a sentence");
    await app.until(`!!${foot("Save")}`);
    await new Promise((r) => setTimeout(r, 800));
    assert.equal(roleOf(ids.Reviewer).text, words, "typed is not saved");
    await app.run(`${foot("Cancel")}.click()`);
    await app.until(`document.querySelector('.rlp .rp-when textarea').value === ${J(words)} && !document.querySelector('.rlp .rp-foot')`);

    step("words not saved on one role never stand on another's page, opened straight from it");
    await write("Meant for Reviewer alone");
    await app.until(`!!${foot("Save")}`);
    await app.run(`location.hash = ${J(`${list}/${ids.Writer}`)}`);
    await app.until(page("Writer"));
    assert.deepEqual(await app.run(`[document.querySelector('.rlp .rp-when textarea').value, !!document.querySelector('.rlp .rp-foot')]`), [roleOf(ids.Writer).text, false]);
    await app.run(`location.hash = ${J(`${list}/${ids.Reviewer}`)}`);
    await app.until(page("Reviewer"));
    await write("Reads every change before it merges.");
    await app.until(`!!${foot("Save")}`);
    await app.run(`${foot("Save")}.click()`);
    assert.ok(await settle(() => roleOf(ids.Reviewer).text === "Reads every change before it merges."));
    await app.until(`!document.querySelector('.rlp .rp-foot')`);

    step("a copy: the sheet filled in under a free name, the role made as this one is set");
    cmd(app.hub, "role.update", { role: ids.Reviewer, stuck_if_silent: 45, asks_first: "everything", prompt_cache_ttl: "1h", context_window: "200k", auto_compact_cold_over: 60_000, auto_rotate_over: 150_000, picks_up: { outcomes: [], closes_on: ["check"] } });
    // The page says it (it has no control for it): the copy is of the role as this page knows it.
    await app.until(`[...document.querySelectorAll('.rlp .rp-l')].some((l) => l.querySelector('.rp-n')?.textContent.trim() === 'Quiet timeout' && l.querySelector('.rp-fact')?.textContent.trim() === '45 min')`);
    const inGroups = await app.run(`[...document.querySelectorAll('.rlp .rp-main > .rp-g')].map((g) => [g.querySelector('h2').textContent.trim(), ...[...g.querySelectorAll('.rp-l')].filter((l) => l.querySelector('.rp-fact')).map((l) => l.querySelector('.rp-n').textContent.trim())]).filter((g) => g.length > 1)`);
    assert.equal(await app.run(`document.querySelectorAll('.adv').length`), 0, "no Advanced on a hub that does not offer it");
    await app.run(`document.querySelector('.rlp [aria-label="More for Reviewer"]').click()`);
    await app.until(`!!${menu("Duplicate")}`);
    await app.run(`${menu("Duplicate")}.click()`);
    const sheet = `document.querySelector('.u-sheet.rl-sh')`;
    await app.until(`${sheet}?.querySelector('input.u-input')?.value === 'Reviewer copy'`);
    assert.equal(await app.run(`document.querySelectorAll('.adv').length`), 0, "nor in the sheet");
    // Its own approval level is left behind, and the sheet says what the copy asks at instead.
    const approvals = () => app.run(`(() => { const l = [...${sheet}.querySelectorAll('.rp-l')].find((x) => x.querySelector('.rp-n')?.textContent.trim() === 'Approvals'); return l ? [l.querySelector('.rp-s')?.textContent.trim(), l.querySelector('.rp-fact')?.textContent.trim()] : null; })()`);
    assert.deepEqual(await approvals(), ["Accept everything", "Workspace default"]);
    const told = await app.run(`[...${sheet}.querySelectorAll('.rp-l')].filter((l) => l.querySelector('.rp-fact')).map((l) => [l.querySelector('.rp-n').textContent.trim(), l.querySelector('.rp-fact').textContent.trim()])`);
    // In its page's order, each after the rows it belongs with: its engine's, how it runs, what it asks first.
    const said = [
      ["Context window", "200k tokens"],
      ["Prompt cache lifetime", "1 hour"],
      ["Compact when idle over", "60k tokens"],
      ["Fresh session when idle over", "150k tokens"],
      ["Quiet timeout", "45 min"],
      ["Takes tasks closing on", "check"],
    ];
    assert.deepEqual(told, [...said, ["Approvals", "Workspace default"]]);
    assert.deepEqual(inGroups, [["Engine", ...said.slice(0, 4).map(([k]) => k)], ["Execution", ...said.slice(4).map(([k]) => k)]], "the page, by group");
    await app.run(`[...${sheet}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Add role').click()`);
    const copy = () => rows(app.hub, "role").find((r) => r.name === "Reviewer copy");
    assert.ok(await settle(() => !!copy()), "made");
    const of = (r) => ({ text: r.text, model: r.model, harness: r.harness, effort: r.effort, at_once: r.at_once, reads_only: r.reads_only, fallbacks: r.fallbacks, stuck_if_silent: r.stuck_if_silent, prompt_cache_ttl: r.prompt_cache_ttl, context_window: r.context_window, auto_compact_cold_over: r.auto_compact_cold_over, auto_rotate_over: r.auto_rotate_over, picks_up: r.picks_up });
    assert.deepEqual(of(copy()), of(roleOf(ids.Reviewer)));
    assert.equal(copy().auto_rotate_over, 150_000);
    assert.equal(roleOf(ids.Reviewer).asks_first, "everything");
    assert.ok(!copy().asks_first, `the copy asks at the workspace's level, not ${copy().asks_first}`);

    step("Up by its trail: the ledger again, the keyboard on the row that was opened");
    await app.run(`document.querySelector('.rlp .rp-mh .u-cr-it[data-parent]>.u-cr-a').click()`);
    await app.until(`location.hash === ${J(list)} && document.activeElement?.dataset?.role === ${J(ids.Reviewer)}`);

    step("a role with threads in it is not removed: what holds it, by name, and its auto start turned off instead");
    await app.run(`${card("Design master")}.querySelector('[aria-label="More for Design master"]').click()`);
    await app.until(`!!${menu("Remove")}`);
    await app.run(`${menu("Remove")}.click()`);
    const held = `document.querySelector('.u-confirm')`;
    await app.until(`${held}?.querySelectorAll('.rp-held li').length === 3`, 20_000);
    assert.equal(await app.run(`${held}.querySelector('.u-sheet-h').textContent.trim()`), "Design master is still in use");
    assert.deepEqual(await app.run(`[...${held}.querySelectorAll('.rp-held > p')].map((d) => [...d.children].map((e) => e.textContent.trim()))`), [["Threads", "3"], ["Auto start", "On"]]);
    // Each thread named is a way into it, and the question goes with the page it was asked on.
    const link = await app.run(`${held}.querySelector('.rp-held a').getAttribute('href')`);
    await app.run(`${held}.querySelector('.rp-held a').click()`);
    await app.until(`location.hash === ${J(link)} && !${held}`, 20_000);
    await app.run(`location.hash = ${J(list)}`);
    await app.until(`!!${card("Design master")}`, 20_000);
    await app.run(`${card("Design master")}.querySelector('[aria-label="More for Design master"]').click()`);
    await app.until(`!!${menu("Remove")}`);
    await app.run(`${menu("Remove")}.click()`);
    await app.until(`${held}?.querySelectorAll('.rp-held li').length === 3`, 20_000);
    await app.run(`[...${held}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Turn auto start off').click()`);
    assert.ok(await settle(() => roleOf(ids["Design master"]).auto_dispatch === false));
    await app.until(`!${held}`);
    await app.until(`document.querySelector('.rlp .rx-gh .num')?.textContent === '2'`);

    step("a role nothing holds is removed at once, from its page, back to the ledger");
    await app.run(`location.hash = ${J(`${list}/`)} + ${J(copy().id)}`);
    await app.until(page("Reviewer copy"));
    await app.run(`document.querySelector('.rlp [aria-label="More for Reviewer copy"]').click()`);
    await app.until(`!!${menu("Remove")}`);
    await app.run(`${menu("Remove")}.click()`);
    assert.ok(await settle(() => !copy()), "removed");
    await app.until(`location.hash === ${J(list)} && document.querySelectorAll('.rlp .rxc').length === 8`);

    step("a thread at work, opened from the page that names it");
    await app.run(`location.hash = ${J(`${list}/${ids.workhorse}`)}`);
    await app.until(`document.querySelectorAll('.rlp .rp-now ul[aria-label="Active threads"] a').length === 3`, 20_000);
    const at = await app.run(`document.querySelector('.rlp .rp-now a').getAttribute('href')`);
    await app.run(`document.querySelector('.rlp .rp-now a').click()`);
    await app.until(`location.hash === ${J(at)}`);

    step("an address of a role that is gone says so, with a way up");
    await app.run(`location.hash = ${J(`${list}/rol_01M9ZZZZZZZZZZZZZZZZZZZZZZ`)}`);
    await app.until(`document.querySelector('.rlp .nil')?.textContent.trim() === 'This role is gone' && !!document.querySelector('.rlp .rp-mh .u-cr-it[data-parent]>.u-cr-a')`, 20_000);
  } finally {
    await app.close();
    ids.done?.();
  }
});

test("in forced colors on a phone, no control of the list or the sheet is ringed by its own clear border, and each pill keeps an edge", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "forced-colors", value: "active" }, { name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    await app.until(`matchMedia('(pointer: coarse)').matches && matchMedia('(forced-colors: active)').matches`);
    await app.run(`location.hash = ${J(`#/p/${encodeURIComponent(app.world.projects[0])}/roles`)}`);
    await app.until(`document.querySelectorAll('.rlp .rxc').length >= 3 && document.querySelectorAll('.rlp .rxc .rx-at select').length >= 3`, 20_000);
    // A finger's 36 in 44 is a clear 4px border: forced, it would be painted, a thick ring round each.
    const ringed = (root) => app.run(`[...document.querySelectorAll(${J(`${root} :is(button, select, .nst)`)})].filter((e) => { const s = getComputedStyle(e); return e.getClientRects().length && parseFloat(s.borderTopWidth) >= 3 && s.borderTopColor !== 'rgba(0, 0, 0, 0)'; }).map((e) => (e.getAttribute('aria-label') ?? e.className) + ' ' + getComputedStyle(e).borderTopColor)`);
    const bare = (root) => app.run(`[...document.querySelectorAll(${J(`${root} :is(.u-mp-chip, .rx-at select, .rx-ao.nst)`)})].filter((e) => getComputedStyle(e).boxShadow === 'none').map((e) => e.getAttribute('aria-label') ?? e.className)`);
    assert.ok(await app.run(`[...document.querySelectorAll('.rlp .rxa > .ib')].some((e) => parseFloat(getComputedStyle(e).borderTopWidth) >= 3)`), "More has a clear border here");
    assert.deepEqual([await ringed(".rlp .rxg"), await bare(".rlp .rxg")], [[], []], "the list");
    await app.run(`[...document.querySelectorAll('.rlp .rlp-acts button')].find((b) => b.textContent.trim() === 'Add manually').click()`);
    await app.until(`!!document.querySelector('.u-sheet.rl-sh .rx-at select')`);
    assert.deepEqual([await ringed(".u-sheet.rl-sh .rx-shf"), await bare(".u-sheet.rl-sh .rx-shf")], [[], []], "the sheet");
  } finally {
    await app.close();
  }
});

/** In the page: the first `sel` in sight, the keyboard on it or not: its ring (its own, or on a layer of its own), and its fill, its ink and what that ink is on, each by the system colour it is. */
const FOCUSED = (sel) => `(() => {
  const sys = (c) => { const e = document.createElement('i'); e.style.cssText = 'forced-color-adjust:none;color:' + c; document.body.append(e); const v = getComputedStyle(e).color; e.remove(); return v; };
  const e = [...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length), s = getComputedStyle(e), a = getComputedStyle(e, '::after');
  const r = a.content !== 'none' && a.outlineStyle !== 'none' ? a : s, clear = 'rgba(0, 0, 0, 0)';
  let on = e; while (on && getComputedStyle(on).backgroundColor === clear) on = on.parentElement;
  const ground = on ? getComputedStyle(on).backgroundColor : sys('Canvas'), ink = getComputedStyle(e.querySelector('.ic, .u-ic, .u-mp-chip-n') ?? e).color;
  return { focused: document.activeElement === e, ring: r.outlineStyle === 'none' ? null : [r.outlineWidth, r.outlineColor === sys('CanvasText')], chosen: ground === sys('Highlight'), told: ink !== ground };
})()`;

for (const v of [{ on: "a desktop, a mouse", width: 1440, height: 900, finger: false }, { on: "a phone, a finger", width: 390, height: 844, finger: true }])
  test(`in high contrast the app's ring alone says where the keyboard is in the redesigned Roles: ${v.on}`, async (t) => {
    const app = await openApp({ width: v.width, height: v.height, hover: !v.finger, signal: t.signal });
    try {
      await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
      const project = app.world.projects[0], ids = await rolesWorld(app.hub, project), list = `#/p/${encodeURIComponent(project)}/roles`;
      if (v.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const go = async (hash, ready) => {
        await app.run(`(document.activeElement?.blur(), location.hash = ${J(hash)}, true)`);
        await app.until(ready, 20_000);
        await new Promise((r) => setTimeout(r, 400));
      };
      const theList = () => go(list, `document.querySelectorAll('.rlp .rxc .rx-at select').length === 8 && !!document.querySelector('.rlp .rx-ao .nst-b:not([data-disabled])')`);
      const theRole = () => go(`${list}/${ids.Reviewer}`, `document.querySelectorAll('.rlp .rp-fb > ol > li').length === 2`);
      for (const mode of ["ink", "paper"]) {
        await app.send("Emulation.setEmulatedMedia", { features: media({ finger: v.finger, mode, forced: true }) });
        const rings = async (what, sel) => {
          await keyTo(app, sel);
          assert.deepEqual(await app.run(FOCUSED(sel)), { focused: true, ring: ["2px", true], chosen: false, told: true }, `${mode}: ${what}, the keyboard on it`);
          await app.run(`(document.activeElement.blur(), true)`);
          assert.equal((await app.run(FOCUSED(sel))).ring, null, `${mode}: ${what}, the keyboard gone`);
        };
        await theList();
        await rings("a role's −", ".rlp .rx-ao .nst-b:not([data-disabled])");
        await rings("a role's model", ".rlp .rxc .rxm .u-mp-chip");
        await rings("a role's More", ".rlp .rxc > .rxa > .ib");
        await rings("a role's name", ".rlp .rx-go");
        await rings("Add manually", ".rlp .rlp-acts > .rl-add");
        await theRole();
        await rings("a fallback's Remove", ".rlp .rp-fb > ol > li > .u-ib");
        await rings("its model", ".rlp .rp .rxm .u-mp-chip");
        // Its words are a field, and say it as one: the line round them, never a ring too.
        const line = `(() => { const sys = (c) => { const e = document.createElement('i'); e.style.cssText = 'forced-color-adjust:none;color:' + c; document.body.append(e); const v = getComputedStyle(e).color; e.remove(); return v; }; const s = getComputedStyle(document.querySelector('.rlp .rp-when')).boxShadow; return [['Highlight', 2], ['ButtonBorder', 1]].find(([c, w]) => s === sys(c) + ' 0px 0px 0px ' + w + 'px inset')?.join(' ') ?? s; })()`;
        assert.equal(await app.run(line), "ButtonBorder 1", `${mode}: when to use it, at rest`);
        await keyTo(app, ".rlp .rp-when textarea");
        assert.equal(await app.run(line), "Highlight 2", `${mode}: when to use it, the keyboard in it`);
        await app.run(`(document.activeElement.blur(), true)`);

        // Tabbed through for real: every stop has its mark, whole, and one of them.
        const bad = [], met = {};
        const walk = async (where, n) => {
          for (let i = 0; i < n; i++) {
            await key(app, "Tab");
            await new Promise((r) => setTimeout(r, 20));
            let s = await app.run(STOP);
            if (s?.fault) (await new Promise((r) => setTimeout(r, 400)), (s = await app.run(STOP)));
            if (!s) continue;
            met[s.by] = (met[s.by] ?? 0) + 1;
            if (s.fault) bad.push(`${where}: ${J(s)}`);
          }
        };
        await theList();
        await app.run(`(document.querySelector('.rlp .rlp-acts > button').focus(), true)`);
        await walk("the list", 45);
        await theRole();
        await app.run(`(document.querySelector('.rlp .rp-name').focus(), true)`);
        await walk("a role's page", 24);
        await theList();
        await app.run(`(document.querySelector('.rlp .rl-add').click(), true)`);
        await app.until(`!!document.querySelector('.u-sheet.rl-sh .rx-at select')`);
        await new Promise((r) => setTimeout(r, 600));
        await walk("Add a role", 14);
        await key(app, "Escape");
        await app.until(`!document.querySelector('.u-sheet.rl-sh')`);
        assert.ok(met.ring >= 50 && met.line >= 10, `${mode}: the walk's stops ${J(met)}`);
        assert.deepEqual([...new Set(bad)].slice(0, 20), [], `${mode}: a stop with no mark, two, or a cut one`);
      }
    } finally {
      await app.close();
    }
  });

/**
 * Stands between the page and its hub: a command named in `late` goes at once and is answered on the page only when let
 * go (`free`), one in `held` goes only then, and one in `stale` goes against a revision long past, so the hub itself
 * refuses it. Each is noted as it is made (`calls`).
 */
const between = (app) =>
  app.run(`(() => {
    const p = __pill.the(), send = p.send.bind(p), r = (window.__rig = { late: [], held: [], stale: [], calls: [] });
    p.send = (name, args, opts) => {
      const call = { name, args, free: null }, late = r.late.includes(name), held = r.held.includes(name);
      r.calls.push(call);
      const go = () => send(name, args, r.stale.includes(name) ? { ...opts, expect: [{ row: { kind: 'role', id: args.role }, rev: 1 }] } : opts);
      if (!late && !held) return go();
      const free = new Promise((res) => (call.free = res));
      const sent = late ? go() : null;
      return { id: '', answer: free.then(() => (sent ?? go()).answer) };
    };
    return true;
  })()`);

test("a role's settings while an answer is still out, and once the hub refuses: nothing typed or picked since is lost, and each screen says what the role is set to", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  let ids = {};
  try {
    const project = app.world.projects[0];
    ids = await rolesWorld(app.hub, project);
    const roleOf = (id) => rows(app.hub, "role").find((r) => r.id === id);
    const list = `#/p/${encodeURIComponent(project)}/roles`;
    const card = (name) => `[...document.querySelectorAll('.rlp .rxc')].find((li) => li.querySelector('.rxh > b')?.textContent === ${J(name)})`;
    const onPage = (name) => `document.querySelector('.rlp .rp-name')?.textContent.trim() === ${J(name)}`;
    const openRole = async (id, name) => {
      await app.run(`location.hash = ${J(`${list}/${id}`)}`);
      await app.until(`${onPage(name)} && !!document.querySelector('.rlp .rp-when textarea')`, 20_000);
    };
    const pick = async (role, words) => {
      await app.run(`document.querySelector('.rlp [aria-label=${J(`More for ${role}`)}]').click()`);
      const item = `[...document.querySelectorAll('[data-slot=menu-content] .mi')].find((m) => m.textContent.trim() === ${J(words)})`;
      await app.until(`!!${item}`);
      await app.run(`${item}.click()`);
    };
    /** The rig's next commands: what is late, held or refused from now on; the notes start again. */
    const rig = (how = {}) => app.run(`Object.assign(window.__rig, { late: [], held: [], stale: [], calls: [] }, ${J(how)}) && true`);
    const free = (i) => app.run(`(${i === undefined ? "window.__rig.calls" : `[window.__rig.calls[${i}]]`}.forEach((c) => c.free?.()), true)`);
    /** Long enough for an answer let go to be heard and drawn. */
    const beat = () => new Promise((r) => setTimeout(r, 600));
    const line = (name) => `[...document.querySelectorAll('.rlp .rp-l')].find((l) => l.querySelector('.rp-n')?.textContent.trim() === ${J(name)})`;
    const MOVED = "Changed elsewhere. Try again.";
    await openRole(ids.Reviewer, "Reviewer");
    await between(app);

    step("words typed while a save is out are kept, and saved by their own Save without waiting for it");
    const area = `document.querySelector('.rlp .rp-when textarea')`;
    const write = (w) => app.run(`(() => { const e = ${area}; e.value = ${J(w)}; e.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    const foot = (w) => `[...document.querySelectorAll('.rlp .rp-foot button')].find((b) => b.textContent.trim() === ${J(w)})`;
    const save = async (w) => {
      await write(w);
      await app.until(`!!${foot("Save")}`);
      await app.run(`${foot("Save")}.click()`);
    };
    const text = () => roleOf(ids.Reviewer).text;
    await rig({ late: ["role.update"] });
    await save("One.");
    assert.ok(await settle(() => text() === "One."));
    await app.until(`!${foot("Save")}`);
    await write("One. Two.");
    await app.until(`!!${foot("Save")}`);
    await free();
    await beat();
    assert.deepEqual(await app.run(`[${area}.value, !!${foot("Save")}]`), ["One. Two.", true], "typed while the save was out");
    await save("One. Two. Three.");
    assert.ok(await settle(() => text() === "One. Two. Three."));
    await save("Four.");
    assert.ok(await settle(() => text() === "Four.", 5_000), `a second Save while the first is out: ${text()}`);
    await app.until(`!${foot("Save")}`);
    await write("Four. Five.");
    await app.until(`!!${foot("Cancel")}`);
    await app.run(`${foot("Cancel")}.click()`);
    await app.until(`${area}.value === 'Four.' && !${foot("Save")}`);
    await free();
    await beat();
    assert.deepEqual(await app.run(`[${area}.value, !!document.querySelector('.rlp .rp-foot')]`), ["Four.", false]);

    step("words the hub refuses stay in the field, with why, to be saved again");
    await rig({ stale: ["role.update"] });
    await save("Six.");
    await app.until(`document.querySelector('.rlp .rp-foot .rp-why')?.textContent.trim() === ${J(MOVED)}`);
    assert.deepEqual([await app.run(`${area}.value`), text()], ["Six.", "Four."]);
    await rig();
    await app.run(`${foot("Save")}.click()`);
    assert.ok(await settle(() => text() === "Six."));
    await app.until(`!document.querySelector('.rlp .rp-foot')`);

    step("two fallbacks taken off at once stay off");
    const falls = () => app.run(`[...document.querySelectorAll('.rlp .rp-fb > ol > li .rp-fb-m')].map((e) => e.textContent)`);
    const kept = () => roleOf(ids.Reviewer).fallbacks.map((f) => f.model);
    const [A, B, D] = ["Sonnet 5.5", "GPT-6.1 Terra", "Gemini 4 Neon"];
    const three = { role: ids.Reviewer, fallbacks: [{ model: A, harness: "claude-code", effort: "High" }, { model: B, harness: "codex", effort: "High" }, { model: D, harness: "antigravity", effort: "High" }] };
    const refill = async () => {
      cmd(app.hub, "role.update", three);
      await app.until(`document.querySelectorAll('.rlp .rp-fb > ol > li').length === 3`);
    };
    const off = (m) => `document.querySelector('.rlp [aria-label=${J(`Remove fallback ${m}`)}]').click()`;
    await refill();
    await rig();
    await app.run(`(${off(A)}, ${off(B)}, true)`);
    assert.ok(await settle(() => J(kept()) === J([D]), 8_000), J(kept()));
    await beat();
    assert.deepEqual([await falls(), kept()], [[D], [D]]);

    step("one taken off while another's removal is out, and one added: each made to what the page shows");
    await refill();
    await rig({ held: ["role.update"] });
    await app.run(off(A));
    await app.until(`document.querySelectorAll('.rlp .rp-fb > ol > li').length === 2`);
    await app.run(off(D));
    await app.until(`document.querySelectorAll('.rlp .rp-fb > ol > li').length === 1`);
    await openPicker(app, `document.querySelector('.rlp .rp-fb .u-mp-chip')`);
    await pickWithEffort(app, "Opus 5.6", undefined, "High");
    await app.until(`document.querySelectorAll('.rlp .rp-fb > ol > li').length === 2`);
    assert.deepEqual(await falls(), [B, "Opus 5.6"]);
    await app.run(`(window.__rig.held = [], true)`);
    await free();
    assert.ok(await settle(() => J(kept()) === J([B, "Opus 5.6"]), 8_000), J(kept()));
    await beat();
    assert.deepEqual(await falls(), [B, "Opus 5.6"]);

    step("a fallback the hub would not take off comes back, with why");
    await rig({ stale: ["role.update"] });
    await app.run(off(B));
    await app.until(`${line("Fallbacks")}?.querySelector('.rp-why')?.textContent.trim() === ${J(MOVED)}`);
    assert.deepEqual(await falls(), [B, "Opus 5.6"]);

    step("an approval level refused: the choice goes back to what the role has, with why");
    const level = `document.querySelector('.rlp [aria-label="Approvals for Reviewer"]')`;
    const choose = (sel, v) => app.run(`(() => { const s = ${sel}; s.value = ${J(v)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    await choose(level, "everything");
    await app.until(`${line("Approvals")}?.querySelector('.rp-why')?.textContent.trim() === ${J(MOVED)}`);
    await app.until(`${level}.value === ''`, 5_000);
    assert.ok(!roleOf(ids.Reviewer).asks_first);

    step("a model picked shows at once, and one gone straight back to before the hub has answered is the role's");
    const own = roleOf(ids.Reviewer).model;
    await rig({ held: ["role.update"] });
    await openPicker(app, `${line("Model")}.querySelector('.u-mp-chip')`);
    await pickRow(app, D);
    await app.until(`window.__rig.calls.length === 1 && ${chipName(`${line("Model")}.querySelector('.u-mp-chip')`)} === ${J(D)}`);
    await pickRow(app, own);
    await app.until(`window.__rig.calls.length === 2 && ${chipName(`${line("Model")}.querySelector('.u-mp-chip')`)} === ${J(own)}`, 5_000);
    await closePicker(app);
    await free(0);
    assert.ok(await settle(() => roleOf(ids.Reviewer).model === D), "the first pick taken");
    await beat();
    assert.equal(await app.run(chipName(`${line("Model")}.querySelector('.u-mp-chip')`)), own, "the first pick's row never shows over the second");
    await free(1);
    assert.ok(await settle(() => roleOf(ids.Reviewer).model === own), "the second pick is the role's");
    await beat();
    assert.equal(await app.run(chipName(`${line("Model")}.querySelector('.u-mp-chip')`)), own);
    await rig({ stale: ["role.update"] });

    step("a model refused: why, on the page and on the list's row, the chip and the open picker back at the role's own");
    const chip = `${line("Model")}.querySelector('.u-mp-chip')`;
    const was = await app.run(chipName(chip));
    await openPicker(app, chip);
    await pickWithEffort(app, D, undefined, "High");
    await app.until(`${line("Model")}?.querySelector('.rp-why')?.textContent.trim() === ${J(MOVED)}`);
    await closePicker(app);
    assert.equal(await app.run(chipName(chip)), was);
    assert.equal(roleOf(ids.Reviewer).model, "Opus 5.6");
    await app.run(`location.hash = ${J(list)}`);
    await app.until(`!!${card("Reviewer")}`, 20_000);
    const rowChip = `${card("Reviewer")}.querySelector('.rxm .u-mp-chip')`;
    await openPicker(app, rowChip);
    // Its row pressed, not one of its bars: a model with efforts keeps the picker open.
    await pickRow(app, D);
    await app.until(`${card("Reviewer")}?.querySelector('.rx-on > .rx-why')?.textContent.trim() === ${J(MOVED)}`);
    await beat();
    assert.deepEqual(await app.run(`[!!${rowOf(D)}, ${rowOf(D)}?.querySelector('.u-mp-pick').getAttribute('aria-current')]`), [true, null], "the open picker lets go of the refused model");
    await closePicker(app);
    assert.equal(await app.run(chipName(rowChip)), was);
    // Why is there to be read, and taken: a press on it selects its words, and never opens the role as the row round it does.
    const reason = await app.run(`(() => { const e = ${card("Reviewer")}.querySelector('.rx-on > .rx-why'), g = document.createRange(); g.selectNodeContents(e); const r = g.getClientRects()[0]; return { x: r.left + 12, y: (r.top + r.bottom) / 2, hit: document.elementFromPoint(r.left + 12, (r.top + r.bottom) / 2) === e }; })()`);
    assert.equal(reason.hit, true, "the reason is over the row's own press");
    for (const clickCount of [1, 2]) for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: reason.x, y: reason.y, button: "left", clickCount });
    await beat();
    assert.equal(await app.run(`location.hash`), list, "still the list");
    assert.equal(await app.run(`getSelection().toString().trim()`), MOVED.split(" ")[0], "its word selected");
    await app.run(`getSelection().removeAllRanges(); true`);

    step("where it runs: an earlier choice refused late never undoes the later one");
    await rig();
    await openRole(ids.Reviewer, "Reviewer");
    const place = `document.querySelector('.rlp .rp [aria-label="Where Reviewer runs"]')`;
    // The later choice is one the hub takes: the machine another of these roles runs on.
    const second = roleOf(ids["Computer use"]).target;
    const first = await app.run(`[...${place}.options].find((o) => !o.disabled && o.value && o.value !== ${J(second)})?.value ?? ''`);
    assert.ok(first && second, "two places to choose from");
    await rig({ late: ["role.update"], stale: ["role.update"] });
    await choose(place, first);
    await app.until(`window.__rig.calls.length === 1`);
    await app.run(`Object.assign(window.__rig, { late: [], stale: [], held: ['role.update'] }) && true`);
    await choose(place, second);
    await app.until(`window.__rig.calls.length === 2`);
    await free(0);
    await beat();
    assert.equal(await app.run(`${place}.value`), second, "the later choice, still out");
    await free(1);
    assert.ok(await settle(() => roleOf(ids.Reviewer).target === second), J(roleOf(ids.Reviewer).target));
    await beat();
    assert.deepEqual(await app.run(`[${place}.value, ${line("Runs on")}.querySelector('.rx-atn')?.textContent.trim() ?? '']`), [second, ""], "held: the earlier refusal is no longer said");
    cmd(app.hub, "role.update", { role: ids.Reviewer, clear: ["target"] });
    await app.until(`${place}.value === ''`);

    step("a place or a level still out holds while the role moves for something else, and going straight back is sent");
    for (const [at, to, kept] of [[place, second, "target"], [`document.querySelector('.rlp [aria-label="Approvals for Reviewer"]')`, "commands", "asks_first"]]) {
      await rig({ held: ["role.update"] });
      await choose(at, to);
      await app.until(`window.__rig.calls.length === 1`);
      // Not at the hub yet: its row, moved for its words alone, still says what the member has just left.
      const words = `Held for ${kept}.`;
      cmd(app.hub, "role.update", { role: ids.Reviewer, text: words });
      await app.until(`${area}.value === ${J(words)}`);
      await beat();
      assert.equal(await app.run(`${at}.value`), to, `${kept}: shown as picked`);
      await choose(at, "");
      await app.until(`window.__rig.calls.length === 2`, 5_000);
      await free(0);
      assert.ok(await settle(() => roleOf(ids.Reviewer)[kept] === to), `${kept}: the first pick`);
      await beat();
      assert.equal(await app.run(`${at}.value`), "", `${kept}: the first pick's row never shows over the second`);
      await free(1);
      assert.ok(await settle(() => !roleOf(ids.Reviewer)[kept]), `${kept}: back to what it inherits`);
      await beat();
      assert.equal(await app.run(`${at}.value`), "", `${kept}: and so shown`);
    }
    await rig();

    step("Rename: the field takes the keyboard and keeps it once the menu has closed");
    await rig();
    const field = `document.querySelector('.rlp .rp-rename .rp-in')`;
    const rename = async (role) => {
      await pick(role, "Rename");
      await app.until(`!!${field} && !document.querySelector('[data-slot=menu-content]')`);
      await beat();
    };
    const key = async (name, code) => {
      for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: name, code: name, windowsVirtualKeyCode: code, ...(name === "Enter" && type === "rawKeyDown" ? { type: "keyDown", text: "\r" } : {}) });
    };
    const type = (w) => app.run(`(() => { const i = ${field}; i.value = ${J(w)}; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    await rename("Reviewer");
    assert.deepEqual(await app.run(`[document.activeElement === ${field}, ${field}.value, ${field}.selectionStart, ${field}.selectionEnd]`), [true, "Reviewer", 0, 8]);

    step("Escape leaves the name as it was");
    await type("Never kept");
    await key("Escape", 27);
    await app.until(`!${field}`);
    assert.deepEqual([roleOf(ids.Reviewer).name, await app.run(onPage("Reviewer")), await app.run(`window.__rig.calls.length`)], ["Reviewer", true, 0]);

    step("a name the hub refuses is said under the field, which stays");
    await rename("Reviewer");
    await type("hive");
    await key("Enter", 13);
    await app.until(`!!document.querySelector('.rlp .rp-rename .rp-why')?.textContent.trim()`);
    assert.deepEqual([await app.run(`${field}.value`), roleOf(ids.Reviewer).name], ["hive", "Reviewer"]);

    step("then one it takes: saved with Enter, on the page's title");
    await type("Change reader");
    await key("Enter", 13);
    await app.until(`!${field} && ${onPage("Change reader")}`);
    assert.equal(roleOf(ids.Reviewer).name, "Change reader");
    cmd(app.hub, "role.update", { role: ids.Reviewer, name: "Reviewer" });
    await app.until(onPage("Reviewer"));

    step("why one role was not removed is never said on another's page, nor asked about there");
    await rig({ stale: ["role.remove"] });
    await pick("Reviewer", "Remove");
    await app.until(`!!document.querySelector('.rlp > .rp-mh > .rx-why')`);
    await openRole(ids.Writer, "Writer");
    assert.equal(await app.run(`!!document.querySelector('.rlp > .rp-mh > .rx-why')`), false);
    await openRole(ids["Design master"], "Design master");
    await rig({ late: ["role.remove"] });
    await pick("Design master", "Remove");
    await app.until(`window.__rig.calls.length === 1`);
    await openRole(ids.Writer, "Writer");
    await free();
    await beat();
    assert.equal(await app.run(`!!document.querySelector('.u-confirm')`), false, "asked on another role's page");

    step("a removal answered late leaves the member where they have gone since");
    const spare = madeId(cmd(app.hub, "role.create", { scope: { kind: "project", project }, name: "Spare" }));
    await app.until(`(__pill.the().list({ kind: 'role' }) ?? []).includes(${J(spare)})`, 20_000);
    await openRole(spare, "Spare");
    await pick("Spare", "Remove");
    assert.ok(await settle(() => !roleOf(spare)), "removed");
    await openRole(ids.Writer, "Writer");
    await free();
    await beat();
    assert.equal(await app.run("location.hash"), `${list}/${ids.Writer}`);

    step("Still in use, from the list: open until the hub has answered, though the role's row has moved");
    await app.run(`location.hash = ${J(list)}`);
    await app.until(`!!${card("Design master")}`, 20_000);
    const dialog = `document.querySelector('.u-confirm')`;
    const turnOff = `[...(${dialog}?.querySelectorAll('button') ?? [])].find((b) => b.textContent.trim() === 'Turn auto start off')`;
    const started = `${card("Design master")}?.closest('.rxg')?.classList.contains('rxg-off') === false`;
    await rig({ late: ["role.update"] });
    await pick("Design master", "Remove");
    await app.until(`!!${turnOff}`, 20_000);
    await app.run(`${turnOff}.click()`);
    await app.until(`!!${card("Design master")} && !(${started})`);
    assert.ok(await settle(() => roleOf(ids["Design master"]).auto_dispatch === false));
    await beat();
    assert.equal(await app.run(`${turnOff}?.getAttribute('aria-busy')`), "true", "still asking, the answer out");
    await free();
    await app.until(`!${dialog}`);
    cmd(app.hub, "role.update", { role: ids["Design master"], auto_dispatch: true });
    await app.until(started);

    step("refused, it says so in the same dialog, and the row is back where it was");
    await rig({ stale: ["role.update"] });
    await pick("Design master", "Remove");
    await app.until(`!!${turnOff}`, 20_000);
    await app.run(`${turnOff}.click()`);
    await app.until(`${dialog}?.querySelector('.u-note.fault')?.textContent.trim() === ${J(MOVED)}`);
    await app.until(`${started} && !!${turnOff}`);
    assert.notEqual(roleOf(ids["Design master"]).auto_dispatch, false);
    await app.run(`[...${dialog}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Close').click()`);
    await app.until(`!${dialog}`);

    step("Up from an address no role ever had, quotes and brackets in it: the list, nothing thrown");
    await rig();
    await app.run(`(window.__thrown = [], window.addEventListener('error', (e) => window.__thrown.push(e.message)), true)`);
    await app.run(`location.hash = ${J(`${list}/${encodeURIComponent('foo"bar]\\')}`)}`);
    await app.until(`document.querySelector('.rlp .nil')?.textContent.trim() === 'This role is gone'`, 20_000);
    await app.run(`document.querySelector('.rlp .rp-mh .u-cr-it[data-parent]>.u-cr-a').click()`);
    await app.until(`location.hash === ${J(list)} && document.querySelectorAll('.rlp .rxc').length === 8`, 20_000);
    await beat();
    assert.deepEqual(await app.run(`window.__thrown`), []);
  } finally {
    await app.close();
    ids.done?.();
  }
});

/** A hub that offers a role's Advanced settings too, on its lean seed: hive runs on Claude Code, tester on Codex. */
const tuned = (t, opts = {}) => withHubEnv({ PILL_HUB_FEATURES: "roles_ux_v2,token_efficiency_settings_ui" }, () => openApp({ width: 1440, height: 900, hover: true, ...opts, signal: t.signal }));
const CACHE = "Prompt cache lifetime";
const FRESH = "Fresh session when idle over";

test("a role's Advanced on its page: shut it says what is set, open each is saved as it is picked; the prompt cache on Claude Code alone", { timeout: 240_000 }, async (t) => {
  const app = await tuned(t);
  try {
    const project = app.world.projects[0];
    const list = `#/p/${encodeURIComponent(project)}/roles`;
    const role = (name) => rows(app.hub, "role").find((r) => r.scope?.project === project && r.name.toLowerCase() === name);
    const [hive, tester] = [role("hive"), role("tester")];
    assert.equal(tester.harness, "codex");
    // Codex runs on it: its models are offered, and a role moved to one, only while it is on.
    cmd(app.hub, "account.turn_on", { account: "OpenRouter" });
    const now = (r) => rows(app.hub, "role").find((x) => x.id === r.id);
    const trigger = `document.querySelector('.rlp .rp-g > .adv > .adv-t')`;
    const line = (name) => `[...document.querySelectorAll('.rlp .rp-main .rp-l')].filter((l) => l.querySelector('.rp-n')?.textContent.trim() === ${J(name)})`;
    const select = (name) => `${line(name)}[0]?.querySelector('.rx-at select')`;
    const openRole = async (r) => {
      await app.run(`location.hash = ${J(`${list}/${r.id}`)}`);
      await app.until(`document.querySelector('.rlp .rp-name')?.textContent.trim().toLowerCase() === ${J(r.name.toLowerCase())} && !!${trigger}`, 20_000);
    };
    const choose = (name, v) => app.run(`(() => { const s = ${select(name)}; s.value = ${J(v)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    const quiet = (name) => app.run(`${line(name)}[0].querySelector('.rx-at').hasAttribute('data-inherit')`);

    step("as every role has it: nothing said; its two rows, at the usual, quiet");
    await openRole(hive);
    assert.deepEqual(await app.run(`[${trigger}.textContent.trim(), ${trigger}.getAttribute('aria-label'), ${trigger}.closest('.rp-g').querySelector('h2').textContent, ${trigger}.closest('.rp-g').lastElementChild.className]`), ["Advanced", "Advanced, Engine", "Engine", "adv"]);
    await app.run(`${trigger}.click()`);
    await app.until(`!!${select(CACHE)} && !!${select(FRESH)}`);
    assert.deepEqual(await app.run(`[${select(CACHE)}, ${select(FRESH)}].map((s) => [s.getAttribute('aria-label'), s.value, [...s.options].map((o) => o.textContent)])`), [
      [`${CACHE} for Hive`, "", ["Automatic", "1 hour", "5 minutes"]],
      [`${FRESH} for Hive`, "0", ["Never", "120k tokens", "150k tokens", "200k tokens", "300k tokens"]],
    ]);
    assert.deepEqual([await quiet(CACHE), await quiet(FRESH)], [true, true]);

    step("shut or open, the next group stands as far under its last pill");
    const under = () => app.run(`(() => { const adv = ${trigger}.closest('.adv'), pill = [...adv.querySelectorAll('select')].at(-1) ?? ${trigger}, h = adv.closest('.rp-g').nextElementSibling.querySelector('h2'); return h.getBoundingClientRect().top - pill.getBoundingClientRect().bottom; })()`);
    const open = await under();
    await app.run(`${trigger}.click()`);
    await app.until(`!${select(FRESH)}`);
    assert.ok(Math.abs((await under()) - open) <= 1, `${await under()} shut, ${open} open`);
    await app.run(`${trigger}.click()`);
    await app.until(`!!${select(CACHE)} && !!${select(FRESH)}`);

    step("each saved as it is picked, alone; then said on the pill once it is shut, and nowhere twice");
    await choose(CACHE, "1h");
    assert.ok(await settle(() => now(hive).prompt_cache_ttl === "1h"));
    assert.ok(!now(hive).auto_rotate_over);
    await choose(FRESH, "150000");
    assert.ok(await settle(() => now(hive).auto_rotate_over === 150_000));
    assert.deepEqual([await quiet(CACHE), await quiet(FRESH)], [false, false]);
    assert.deepEqual(await app.run(`[${line(CACHE)}.length, ${line(FRESH)}.length]`), [1, 1]);
    await app.run(`${trigger}.click()`);
    await app.until(`${trigger}.querySelector('.adv-s')?.textContent === 'Cache 1h · Fresh over 150k'`);
    assert.deepEqual(await app.run(`[${line(CACHE)}.length, ${line(FRESH)}.length]`), [0, 0], "shut, no fact says them either");

    step("a number of the hub's own is offered in its place, and kept until another is picked");
    cmd(app.hub, "role.update", { role: hive.id, auto_rotate_over: 175_000 });
    await app.until(`${trigger}.querySelector('.adv-s')?.textContent === 'Cache 1h · Fresh over 175k'`);
    await app.run(`${trigger}.click()`);
    await app.until(`${select(FRESH)}?.value === '175000'`);
    assert.deepEqual(await app.run(`[...${select(FRESH)}.options].map((o) => o.value)`), ["0", "120000", "150000", "175000", "200000", "300000"]);

    step("pressed, a choice keeps no focus tone; the next key brings it back");
    const tone = async (name) => (await new Promise((r) => setTimeout(r, 250)), app.run(`getComputedStyle(${select(name)}).backgroundColor`));
    for (const name of [CACHE, FRESH]) {
      const rest = await tone(name);
      await app.run(`(() => { const s = ${select(name)}; s.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'mouse' })); s.focus(); return true; })()`);
      assert.equal(await tone(name), rest, `${name}: pressed`);
      for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "F9", code: "F9", windowsVirtualKeyCode: 120 });
      assert.notEqual(await tone(name), rest, `${name}: then a key`);
      await app.run(`document.activeElement.blur()`);
    }

    step("refused by the hub: back to what the role has, and why under its own row");
    await between(app);
    await app.run(`Object.assign(window.__rig, { stale: ['role.update'], calls: [] }) && true`);
    for (const [name, v, was] of [[CACHE, "5m", "1h"], [FRESH, "300000", "175000"]]) {
      await choose(name, v);
      await app.until(`${line(name)}[0].querySelector('.rp-why')?.textContent.trim() === 'Changed elsewhere. Try again.' && ${select(name)}.value === ${J(was)}`);
    }
    assert.deepEqual([now(hive).prompt_cache_ttl, now(hive).auto_rotate_over], ["1h", 175_000]);
    await app.run(`Object.assign(window.__rig, { stale: [], calls: [] }) && true`);

    step("on another harness the prompt cache is not asked, and what was set stays, said as a fact");
    cmd(app.hub, "role.update", { role: hive.id, model: tester.model, harness: tester.harness, ...(tester.effort ? { effort: tester.effort } : {}) });
    assert.equal(now(hive).harness, "codex");
    await app.until(`!${select(CACHE)} && !!${select(FRESH)}`, 10_000);
    assert.deepEqual(await app.run(`${line(CACHE)}.map((l) => [l.querySelector('.rp-fact')?.textContent.trim(), !!l.closest('.adv')])`), [["1 hour", false]]);
    assert.equal(now(hive).prompt_cache_ttl, "1h");
    cmd(app.hub, "role.update", { role: hive.id, model: hive.model, harness: hive.harness, ...(hive.effort ? { effort: hive.effort } : {}) });
    await app.until(`${select(CACHE)}?.value === '1h' && ${line(CACHE)}.length === 1`, 10_000);

    step("back to the usual: each cleared");
    await choose(CACHE, "");
    await choose(FRESH, "0");
    assert.ok(await settle(() => !now(hive).prompt_cache_ttl && !now(hive).auto_rotate_over), J(now(hive)));
    assert.deepEqual(await app.run(`window.__rig.calls.map((c) => c.args)`), [{ role: hive.id, clear: ["prompt_cache_ttl"] }, { role: hive.id, clear: ["auto_rotate_over"] }]);

    step("one on Codex: a fresh session alone");
    await openRole(tester);
    await app.run(`${trigger}.getAttribute('aria-expanded') === 'true' || ${trigger}.click()`);
    await app.until(`!!${select(FRESH)}`);
    assert.equal(await app.run(`${line(CACHE)}.length`), 0);
  } finally {
    await app.close();
  }
});

test("Advanced in the Add sheet: a copy is given what the sheet says and nothing else; on a phone a press brings its rows into view", { timeout: 240_000 }, async (t) => {
  const app = await tuned(t);
  try {
    const project = app.world.projects[0];
    const role = (name) => rows(app.hub, "role").find((r) => r.scope?.project === project && r.name === name);
    const hive = rows(app.hub, "role").find((r) => r.scope?.project === project && r.name.toLowerCase() === "hive");
    const tester = rows(app.hub, "role").find((r) => r.scope?.project === project && r.name.toLowerCase() === "tester");
    // Codex runs on it: its models are offered only while it is on.
    cmd(app.hub, "account.turn_on", { account: "OpenRouter" });
    cmd(app.hub, "role.update", { role: hive.id, prompt_cache_ttl: "1h", auto_rotate_over: 175_000, stuck_if_silent: 45 });
    await app.run(`location.hash = ${J(`#/p/${encodeURIComponent(project)}/roles`)}`);
    await app.until(`document.querySelectorAll('.rlp .rxc .rx-at select').length >= 3 && __pill.the().row('role', ${J(hive.id)})?.auto_rotate_over === 175000`, 20_000);
    const sheet = `document.querySelector('.u-sheet.rx-sh')`;
    const trigger = `${sheet}?.querySelector('.adv-t')`;
    const line = (name) => `[...${sheet}.querySelectorAll('.rp-l')].filter((l) => l.querySelector('.rp-n')?.textContent.trim() === ${J(name)})`;
    const select = (name) => `${line(name)}[0]?.querySelector('.rx-at select')`;
    const choose = (name, v) => app.run(`(() => { const s = ${select(name)}; s.value = ${J(v)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    const add = async () => {
      await app.run(`[...document.querySelectorAll('.rlp .rlp-acts button')].find((b) => b.textContent.trim() === 'Add manually').click()`);
      await app.until(`!!${trigger}`);
    };
    const copy = async () => {
      await app.run(`document.querySelector('.rlp [aria-label="More for Hive"]').click()`);
      const item = `[...document.querySelectorAll('[data-slot=menu-content] .mi')].find((m) => m.textContent.trim() === 'Duplicate')`;
      await app.until(`!!${item}`);
      await app.run(`${item}.click()`);
      await app.until(`!!${trigger}`);
    };
    const save = async (name) => {
      await app.run(`(() => { const i = ${sheet}.querySelector('input.u-input'); i.value = ${J(name)}; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
      await app.run(`[...${sheet}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Add role').click()`);
      assert.ok(await settle(() => !!role(name)), `${name} made`);
      await app.until(`!${sheet}`, 10_000);
      const { prompt_cache_ttl, auto_rotate_over, stuck_if_silent } = role(name);
      return [prompt_cache_ttl || null, auto_rotate_over || null, stuck_if_silent || null];
    };

    step("a copy left as it opens: said shut, with no fact for either, and made so");
    await copy();
    assert.equal(await app.run(`${trigger}.querySelector('.adv-s')?.textContent`), "Cache 1h · Fresh over 175k");
    assert.deepEqual(await app.run(`[...${sheet}.querySelectorAll('.rp-l')].filter((l) => l.querySelector('.rp-fact')).map((l) => l.querySelector('.rp-n').textContent.trim())`), ["Quiet timeout", "Drafts outward messages"]);
    assert.deepEqual(await save("As it was"), ["1h", 175_000, 45]);

    step("put back to the usual, the copy has neither: the role's own never return");
    await copy();
    await app.run(`${trigger}.click()`);
    await app.until(`${select(CACHE)}?.value === '1h' && ${select(FRESH)}?.value === '175000'`);
    await choose(CACHE, "");
    await choose(FRESH, "0");
    await app.until(`${line(CACHE)}[0].querySelector('.rx-at').hasAttribute('data-inherit') && ${line(FRESH)}[0].querySelector('.rx-at').hasAttribute('data-inherit')`);
    assert.deepEqual(await save("Put back"), [null, null, 45]);

    step("under a model of another harness: the prompt cache neither asked nor sent, a fresh session still");
    await copy();
    await app.run(`${trigger}.click()`);
    await app.until(`!!${select(CACHE)}`);
    await openPicker(app, `${sheet}.querySelector('.rxm .u-mp-chip')`);
    await pickRow(app, tester.model);
    await closePicker(app);
    await app.until(`!${select(CACHE)} && !!${select(FRESH)}`, 10_000);
    assert.equal(await app.run(`${line(CACHE)}.length`), 0, "nor said");
    assert.deepEqual(await save("On Codex"), [null, 175_000, 45]);

    step("a new role: nothing said, then what is picked is what it has");
    await add();
    assert.equal(await app.run(`${trigger}.textContent.trim()`), "Advanced");
    await app.run(`${trigger}.click()`);
    await app.until(`!!${select(FRESH)}`);
    await choose(FRESH, "120000");
    assert.deepEqual(await save("Brand new"), [null, 120_000, null]);

    step("on a phone, a finger's press brings both rows over the sheet's foot, each a finger's target");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 0, mobile: true });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: media({ finger: true, mode: "ink", forced: false }) });
    await app.until(`matchMedia('(pointer: coarse)').matches && document.documentElement.dataset.uAt === 'phone' && !!document.querySelector('.rlp [aria-label="More for Hive"]')`);
    await copy();
    await new Promise((r) => setTimeout(r, 600));
    const at = await app.run(`(() => { ${trigger}.scrollIntoView({ block: 'end' }); const r = ${trigger}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, h: r.height }; })()`);
    assert.equal(at.h, 44);
    for (const [type, touchPoints] of [["touchStart", [{ x: at.x, y: at.y }]], ["touchEnd", []]]) await app.send("Input.dispatchTouchEvent", { type, touchPoints });
    await app.until(`(() => { const box = ${sheet}.querySelector('.u-sheet-b').getBoundingClientRect(), all = [...${sheet}.querySelectorAll('.adv-b select')].map((s) => s.getBoundingClientRect()); return all.length === 2 && all.every((r) => r.height === 44 && r.top >= box.top && r.bottom <= box.bottom + 0.5); })()`, 5_000);
  } finally {
    await app.close();
  }
});

/** How the first `sel` in sight is painted: its pixels counted by colour, against the system's own colours. */
const painted = async (app, sel) => {
  const clip = await app.run(`(() => { const r = [...document.querySelectorAll(${J(sel)})].find((e) => e.getClientRects().length).getBoundingClientRect(); return { x: r.left, y: r.top + 8, width: r.width, height: r.height - 16, scale: 2 }; })()`);
  const { data } = await app.send("Page.captureScreenshot", { format: "png", clip });
  return app.run(`(async () => {
    const i = await createImageBitmap(new Blob([Uint8Array.from(atob(${J(data)}), (c) => c.charCodeAt(0))], { type: 'image/png' })), g = new OffscreenCanvas(i.width, i.height).getContext('2d');
    g.drawImage(i, 0, 0);
    const d = g.getImageData(0, 0, i.width, i.height).data, one = new OffscreenCanvas(1, 1).getContext('2d', { willReadFrequently: true });
    // A system colour as it lands on the control's own ground: some Chromium builds paint the selection's part clear.
    const sys = (c, on) => { const e = document.createElement('i'); e.style.cssText = 'forced-color-adjust:none;color:' + c; document.body.append(e); const v = getComputedStyle(e).color; e.remove(); if (on) (one.fillStyle = on), one.fillRect(0, 0, 1, 1); else one.clearRect(0, 0, 1, 1); one.fillStyle = v; one.fillRect(0, 0, 1, 1); return [...one.getImageData(0, 0, 1, 1).data].slice(0, 3); };
    const count = (want) => { let n = 0; for (let k = 0; k < d.length; k += 4) if (Math.abs(d[k] - want[0]) + Math.abs(d[k + 1] - want[1]) + Math.abs(d[k + 2] - want[2]) <= 12) n++; return n; };
    const ground = 'rgb(' + sys('Field').join() + ')';
    const [on, ink, off] = [sys('Highlight', ground), sys('HighlightText', ground), sys('FieldText', ground)];
    return { on: count(on), ink: count(ink), off: count(off), said: { on, ink, off } };
  })()`);
};

for (const [name, features] of [["the redesigned Roles", "roles_ux_v2"], ["Roles as it was", "-roles_ux_v2"]])
  test(`in high contrast a number tabbed to is the system's selection, legible: ${name}`, { timeout: 180_000 }, async (t) => {
    const app = await withHubEnv({ PILL_HUB_FEATURES: features }, () => openApp({ width: 1440, height: 900, hover: true, signal: t.signal }));
    try {
      await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
      const project = app.world.projects[0];
      const role = rows(app.hub, "role").find((r) => r.scope?.project === project && !r.project_role);
      cmd(app.hub, "role.update", { role: role.id, at_once: 88 });
      const [row, limit] = features.startsWith("-") ? [".rlc", ".rl-ao"] : [".rxc", ".rx-ao"];
      const input = `[...document.querySelectorAll('.rlp ${row} ${limit} input')].find((i) => i.value === '88')`;
      // Pill's mode with the system's palette, and against it: the ground Pill keeps is then the words' own colour.
      for (const mode of ["ink", "paper"])
        for (const scheme of ["ink", "paper"]) {
          await at(app, { width: 1440, height: 900, finger: false, mode, scheme, forced: true, hash: `#/p/${encodeURIComponent(project)}/roles`, ready: `!!${input}` });
          const mark = await app.run(`(() => { const i = ${input}; i.id ||= 'hc-88'; i.scrollIntoView({ block: 'center' }); i.closest('.nst').querySelector('.nst-b').focus(); return '#' + CSS.escape(i.id); })()`);
          await key(app, "Tab");
          const tag = `Pill ${mode}, the system ${scheme}`;
          // − and + may be no stops of their own: Tab until it is there.
          for (let i = 0; i < 3 && !(await app.run(`document.activeElement === document.querySelector(${J(mark)})`)); i++) await key(app, "Tab");
          assert.deepEqual(await app.run(`(() => { const i = document.activeElement; return [i.matches(${J(mark)}), i.selectionStart, i.selectionEnd]; })()`), [true, 0, 2], `${tag}: tabbed to, its number selected`);
          await new Promise((r) => setTimeout(r, 250));
          const p = await painted(app, mark);
          assert.ok(p.on > 40 && p.ink > 20, `${tag}: the number in the selection's ink on its fill ${J(p)}`);
        }
      // A role's words are typed in a field that opts out of the forced colours too.
      if (row === ".rxc") {
        await app.run(`(location.hash = ${J(`#/p/${encodeURIComponent(project)}/roles/${role.id}`)}, true)`);
        await app.until(`!!document.querySelector('.rlp .rp-when textarea')`, 20_000);
        const [own, system] = await app.run(`(() => { const e = document.createElement('i'); e.style.cssText = 'forced-color-adjust:none;color:HighlightText;background:Highlight'; document.body.append(e); const of = (s) => [s.backgroundColor, s.color], out = [of(getComputedStyle(document.querySelector('.rlp .rp-when textarea'), '::selection')), of(getComputedStyle(e))]; e.remove(); return out; })()`);
        assert.deepEqual(own, system, "when to use it");
      }
    } finally {
      await app.close();
    }
  });
