// The Inbox's one sweep (`asks/inboxSweep.ts`) in a real browser against a real hub: a drag from any row's tick approves
// every row it crosses, access requests and asks alike, across the groups, and selects no words. With a mouse on the
// desktop, an iPad's trackpad (a mouse where the page's first pointer is a finger), a finger that holds a tick first on
// the iPad and the phone; what cancels it; Shift+click; and the phone's access request row.
//
// The access requests are the hub's own: a thread each asks for an integration its project cannot use (demo/run.mjs,
// "show me integrations").
//
// PILL_SHOTS=<folder>: the Inbox at rest and in mid-sweep, Dark and Light, at each surface (UI Quality Gate).

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (what) => console.log(`step: ${what}`);
const made = (o) => o?.result?.output?.row?.id ?? o?.output?.row?.id ?? o?.result?.row?.id ?? o?.row?.id ?? null;
const SHOTS = process.env.PILL_SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });

const waitFor = async (what, get, ms = 20_000) => {
  const end = Date.now() + ms;
  for (;;) {
    const v = await get();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out: ${what}`);
    await sleep(150);
  }
};

const APPS = ["github", "gitlab", "resend", "notion", "linear"];
const NAMES = { github: "GitHub", gitlab: "GitLab", resend: "Resend", notion: "Notion", linear: "Linear" };
const row = (id) => `document.querySelector('.main.akn li:is([data-ask-id=${J(id)}], [data-request-id=${J(id)}])')`;
const tick = (id) => `${row(id)}?.querySelector(':scope > :is(.apr, .mbi-tick)')`;
const TOASTS = `[...document.querySelectorAll('.u-toast-item:not([data-leaving])')]`;
const reqState = (hub, id) => rows(hub, "integration_access_request").find((r) => r.id === id)?.state ?? "open";
const askState = (hub, id) => rows(hub, "ask").find((a) => a.id === id)?.state;
const policy = (hub, project, app) => rows(hub, "integration_access").find((p) => p.integration_id === app && p.place?.project === project);
/** What a place may use of an integration, in one word: its Undo puts exactly this back. */
const access = (hub, project, app) => {
  const p = policy(hub, project, app);
  return J([!!p?.all_profiles, (p?.profiles ?? []).map((g) => [g.profile, g.max_capability_tier])]);
};

/** The integrations connected and signed in, once a hub. */
function connect(hub) {
  const studio = rows(hub, "node").find((n) => /studio/i.test(String(n.name))) ?? rows(hub, "node")[0];
  for (const id of APPS) {
    cmd(hub, "integration.connect", { integration_id: id, default_node: studio?.id });
    cmd(hub, "integration.profile_add", { integration_id: id, name: "Work", account_label: "octo-work", capability_tier: "standard" });
  }
  assert.deepEqual(signInSeeded(HUB, hub).refused, [], "the profiles are signed in");
}

const context = "The launch slipped a day and the notes are ready; the team waits on this before they send invites.";
const approve = (action) => [{ kind: "approve", action, does: "One change, briefly.", where: "staging", undo: "Put it back." }];
/** A project whose Inbox holds access requests (one for each of `apps`), then asks: one blocking, the rest not. */
async function seed(hub, name, { apps = [], asks = [] }) {
  const project = made(cmd(hub, "project.create", { name })) ?? rows(hub, "project").find((p) => p.name === name)?.id;
  assert.ok(project, `${name} made`);
  const thread = (title) => {
    const id = made(cmd(hub, "thread.create", { project, title, harness: "claude-code" })) ?? rows(hub, "thread").find((t) => t.title === title)?.id;
    assert.ok(id, `${title} made`);
    return id;
  };
  const askers = apps.map((app, i) => {
    const t = thread(`${name} asks ${i + 1}`);
    cmd(hub, "thread.send", { thread: t, text: `show me integrations ${app}` });
    return t;
  });
  const of = (t) => rows(hub, "integration_access_request").find((r) => r.thread === t);
  await waitFor(`${name}: ${apps.length} access requests`, () => askers.every(of), 90_000).catch((e) => {
    throw new Error(`${e.message}: ${J(askers.map((t, i) => [apps[i], of(t)?.id ?? null]))}`);
  });
  const raiser = asks.length ? thread(`${name} asks`) : null;
  for (const a of asks) cmd(hub, "ask.raise", { title: a.title, context, ...(a.blocking ? { blocking: true } : {}), parts: a.parts ?? approve(a.title) }, raiser);
  const ids = asks.map((a) => rows(hub, "ask").find((x) => x.title === a.title && x.thread === raiser)?.id);
  assert.ok(ids.every(Boolean), `${name}: the asks raised`);
  return { project, requests: askers.map((t) => of(t).id), apps: Object.fromEntries(askers.map((t, i) => [of(t).id, apps[i]])), asks: ids, thread: raiser };
}

const DESKTOP = { name: "desktop", width: 1440, height: 900 };
const IPAD_WIDE = { name: "ipad-landscape", width: 1194, height: 834, finger: true };
const IPAD_TALL = { name: "ipad-portrait", width: 834, height: 1194, finger: true };
const PHONE = { name: "phone", width: 390, height: 844, finger: true, mobile: true };

async function at(app, s, view, mode = "ink") {
  await app.send("Emulation.setTouchEmulationEnabled", view.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Emulation.setEmulatedMedia", { features: view.finger ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [] });
  await app.send("Emulation.setDeviceMetricsOverride", { width: view.width, height: view.height, deviceScaleFactor: 0, mobile: !!view.mobile });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await list(app, s);
}
async function list(app, s) {
  await app.run(`(__pill.go({ project: ${J(s.project)}, screen: { kind: "needs" } }), true)`);
  const want = [...s.requests.filter((r) => reqState(app.hub, r) === "open"), ...s.asks.filter((a) => askState(app.hub, a) === "open")];
  await app.until(`!!document.querySelector('.main.akn')`, 20_000);
  // Every group unfolded: on the desktop a group after the first may start folded.
  await app.until(`(() => { for (const b of document.querySelectorAll('.main.akn .gp:not([data-group=settled]) > h2 > .fw[aria-expanded=false]')) b.click(); return ${J(want)}.every((id) => !!document.querySelector('.main.akn li[data-ask-id="' + id + '"], .main.akn li[data-request-id="' + id + '"]')); })()`, 20_000);
  await clear(app);
  await still(app);
}
/** The last step's toasts closed: they stand in the corner for 7s, over the first row's tick. */
const clear = (app) => app.until(`(() => { for (const x of document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-x')) x.click(); return !document.querySelector('.u-toast-item'); })()`, 10_000);
/** Every row in its place long enough that a press on it counts. */
const still = (app) => app.until(`(() => { const p = globalThis.__pillFocus; return [...document.querySelectorAll('.main.akn li:is([data-ask-id], [data-request-id])')].every((l) => p.pressCounts('row:' + (l.dataset.askId ?? l.dataset.requestId), performance.now())); })()`, 10_000);
/** The rows in the order they stand. */
const order = (app) => app.run(`[...document.querySelectorAll('.main.akn li:is([data-ask-id], [data-request-id])')].map((l) => l.dataset.askId ?? l.dataset.requestId)`);
const mid = async (app, el) => {
  const p = await app.run(`(() => { const r = ${el}?.getBoundingClientRect(); return r ? [r.left + r.width / 2, r.top + r.height / 2] : null; })()`);
  assert.ok(p, `on the page: ${el}`);
  return p;
};
const mouse = (app, type, [x, y], more = {}) => app.send("Input.dispatchMouseEvent", { type, x, y, button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1, ...more });
/** What the last press landed on, for a sweep that never began. */
let pressed = null;
async function press(app, p) {
  pressed = await app.run(`(() => { const e = document.elementFromPoint(${p[0]}, ${p[1]}), c = e?.closest('.u-toast-item, .apr, .mbi-tick, li, dialog') ?? e, r = c?.getBoundingClientRect(); return e ? { on: c.className, says: c.textContent.trim().slice(0, 80), box: [r.left, r.top, r.right, r.bottom].map(Math.round), at: [${p[0]}, ${p[1]}].map(Math.round) } : null; })()`);
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: p[0], y: p[1] });
  await mouse(app, "mousePressed", p);
}
async function drawTo(app, from, to, steps = 10) {
  for (let k = 1; k <= steps; k++) await mouse(app, "mouseMoved", [from[0] + ((to[0] - from[0]) * k) / steps, from[1] + ((to[1] - from[1]) * k) / steps], { clickCount: 0 });
}
const touch = (app, type, p) => app.send("Input.dispatchTouchEvent", { type, touchPoints: p ? [{ x: p[0], y: p[1] }] : [] });
async function fingerTo(app, from, to, steps = 10) {
  for (let k = 1; k <= steps; k++) await touch(app, "touchMove", [from[0] + ((to[0] - from[0]) * k) / steps, from[1] + ((to[1] - from[1]) * k) / steps]);
}
/** What the page shows of the sweep now. */
const look = (app) =>
  app.run(`(() => {
    const ids = (c) => [...document.querySelectorAll('.main.akn li.' + c)].map((l) => l.dataset.askId ?? l.dataset.requestId);
    const pill = document.querySelector('.swp-bar .swp-pill');
    return { swept: ids('swept'), passed: ids('pass'), selected: String(getSelection()), sweeping: document.documentElement.dataset.sweeping !== undefined, pill: pill ? pill.textContent.replace(/\\s+/g, ' ').trim() : null };
  })()`);
/** How a lit row is drawn: one fill that is not the ground's, its button with none, its check seen; its chip and its
 *  project's letter tile a step off that fill, by contrast, and never the ground's own colour (a hole cut in the row). */
async function drawnLit(app, tag) {
  // The colours settle first: a tick's and a chip's own hover may ease.
  await sleep(250);
  const rows = await app.run(`(() => {
    const seen = (c) => c !== 'rgba(0, 0, 0, 0)' && c !== 'transparent';
    const bg = (e, p) => getComputedStyle(e, p).backgroundColor;
    const cv = new OffscreenCanvas(1, 1).getContext('2d', { willReadFrequently: true });
    const px = (c) => { cv.fillStyle = c; cv.fillRect(0, 0, 1, 1); return [...cv.getImageData(0, 0, 1, 1).data].slice(0, 3); };
    const lum = (c) => { const [r, g, b] = c.map((v) => ((v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
    const off = (a, b) => { const [x, y] = [lum(px(a)), lum(px(b))].sort((m, n) => n - m); return Math.round(((x + 0.05) / (y + 0.05)) * 1000) / 1000; };
    let g = document.querySelector('.main.akn');
    while (g && !seen(bg(g))) g = g.parentElement;
    return [...document.querySelectorAll('.main.akn li.swept')].map((l) => {
      const phone = l.classList.contains('mbi-r'), tick = l.querySelector(':scope > :is(.apr, .mbi-tick)');
      const ground = bg(g), fill = phone ? bg(l, '::before') : bg(l);
      const stands = Object.fromEntries([['chip', ':is(.rt, .akr-ch-p)'], ['tile', '.pic.ltr']].filter(([, c]) => l.querySelector(c)).map(([k, c]) => { const own = bg(l.querySelector(c)); return [k, { off: off(own, fill), hole: String(px(own)) === String(px(ground)) }]; }));
      return { stands, ground, fill, face: bg(l.querySelector(':scope > .ar')), chip: bg(l.querySelector(':is(.rt, .akr-ch-p)')), disc: phone ? bg(tick, '::before') : bg(tick), check: getComputedStyle(tick).color, tile: l.querySelector('.pic.ltr') ? bg(l.querySelector('.pic.ltr')) : null, joined: !!l.previousElementSibling?.matches('li.swept'), round: phone ? getComputedStyle(l, '::before').borderTopLeftRadius : getComputedStyle(l).borderTopLeftRadius, line: phone ? getComputedStyle(l).borderTopColor : getComputedStyle(l, '::before').borderTopColor, ruled: !!l.previousElementSibling && (phone || getComputedStyle(l, '::before').display !== 'none') };
    });
  })()`);
  const none = "rgba(0, 0, 0, 0)";
  assert.ok(rows.length > 1, tag);
  for (const r of rows) {
    const why = `${tag}: ${J(r)}`;
    assert.ok(r.fill !== none && r.fill !== r.ground, `the row is filled, and not in the ground's own colour ${why}`);
    assert.equal(r.face, none, `one fill, never a box in a box ${why}`);
    // One band: round at its two ends alone, its rows' own hairline kept between them and none left against it.
    if (r.ruled) assert.equal(r.line !== none, r.joined, `a hairline between two lit rows, none against the band ${why}`);
    assert.equal(r.round === "0px", r.joined, `round only where the band starts ${why}`);
    assert.ok(r.stands.chip, `the row has its answer ${why}`);
    for (const [what, m] of Object.entries(r.stands)) assert.ok(m.off >= 1.12 && !m.hole, `its ${what} stands off the fill, and is no hole in it ${why}`);
    assert.ok(r.disc !== none && r.disc !== r.fill && r.check !== r.disc, `the check is seen on its disc ${why}`);
  }
  const said = (k) => [...new Set(rows.flatMap((r) => (r.stands[k] ? [r.stands[k].off] : [])))].join(" ") || "none";
  console.log(`lit rows ${tag}: chip ${said("chip")}, tile ${said("tile")}`);
  return rows;
}
const litTo = (app, n) => app.until(`document.querySelectorAll('.main.akn li.swept').length === ${n}`, 5_000).catch(async (e) => { throw new Error(`${e.message}: ${n} rows lit, not ${J(await look(app))}, pressed on ${J(pressed)}`); });
const quiet = async (app, tag) => {
  await app.until(`!document.querySelector('.main.akn li:is(.swept, .pass)') && !document.querySelector('.swp-bar') && document.documentElement.dataset.sweeping === undefined && !document.querySelector('[data-under-count]')`, 5_000).catch(async (e) => { throw new Error(`${tag}: ${e.message}: ${J(await look(app))}`); });
};
const toastSays = (app, re) => app.until(`${TOASTS}.some((t) => ${re}.test(t.querySelector('.u-toast-t')?.textContent ?? ''))`, 15_000).catch(async (e) => { throw new Error(`${e.message}: ${J(await app.run(`${TOASTS}.map((t) => t.textContent)`))}`); });
const undo = (app, re) => app.run(`(() => { const t = ${TOASTS}.find((t) => ${re}.test(t.querySelector('.u-toast-t')?.textContent ?? '')); const b = t?.querySelector('.u-toast-a[data-undo]'); b?.click(); return !!b; })()`);
/** A finger's real tap on an element: it must be what is under the finger, and nothing inert. */
async function tapOn(app, el, what) {
  // Still first: a deck fanning out carries its buttons with it.
  await app.until(`(() => { const e = ${el}; if (!e) return false; const r = e.getBoundingClientRect(), k = [r.left, r.top].map(Math.round).join(); const was = globalThis.__tapAt; globalThis.__tapAt = k; return was === k; })()`, 5_000).catch((e) => { throw new Error(`${what}: ${e.message}`); });
  const p = await mid(app, el);
  assert.ok(await app.run(`(() => { const e = ${el}; return !e.closest('[inert]') && e.contains(document.elementFromPoint(${p[0]}, ${p[1]})); })()`), `${what} is under the finger`);
  await touch(app, "touchStart", p);
  await touch(app, "touchEnd");
}
const card = (re) => `${TOASTS}.find((t) => ${re}.test(t.querySelector('.u-toast-t')?.textContent ?? ''))`;
const keep = async (app, name) => {
  if (!SHOTS) return;
  const g = await app.send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(SHOTS, `${name}.png`), Buffer.from(g.data, "base64"));
  console.log(`shot: ${name}.png`);
};
const shade = (mode) => (mode === "ink" ? "dark" : "light");
/** An ask of the project's, raised by a thread of its own. */
function raise(hub, project, title, parts = approve(title)) {
  const t = made(cmd(hub, "thread.create", { project, title: `${title} thread`, harness: "claude-code" }));
  assert.ok(t, `${title}: its thread`);
  cmd(hub, "ask.raise", { title, context, parts }, t);
  const id = rows(hub, "ask").find((a) => a.thread === t)?.id;
  assert.ok(id, `${title} raised`);
  return { ask: id, thread: t };
}
const clean = (app) => {
  const errors = app.said.filter((x) => (x.level === "error" && !x.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(x.text));
  assert.deepEqual(errors, [], "no errors on the console");
};

test("a mouse: access requests alone, then with asks across every group; what lets it go; Shift+click", async (t) => {
  const app = await openApp({ signal: t.signal, width: 1440, height: 900, plugins: true });
  await app.listen();
  try {
    const hub = app.hub;
    connect(hub);
    // GitHub twice: two requests for one integration in one place are written one after the other.
    const s = await seed(hub, "Northfield", {
      apps: ["github", "github", "gitlab", "resend", "notion", "linear"],
      asks: [{ title: "Hold the invites", blocking: true }, { title: "Restart the worker" }, { title: "Delete the old board" }, { title: "Archive the drafts" }],
    });
    const [, , purge] = s.asks;
    const before = Object.fromEntries(APPS.map((a) => [a, access(hub, s.project, a)]));

    for (const view of [DESKTOP, { ...IPAD_WIDE, name: "ipad trackpad" }]) {
      step(`${view.name}: a drag down six access requests lights them, selects nothing, grants all six, and one Undo puts back what the place had`);
      const w = view === DESKTOP ? s : await seed(hub, "Southfield", { apps: ["github", "github", "gitlab", "resend", "notion", "linear"] });
      const had = view === DESKTOP ? before : Object.fromEntries(APPS.map((a) => [a, access(hub, w.project, a)]));
      await at(app, w, view);
      const reqs = (await order(app)).filter((id) => w.requests.includes(id));
      assert.equal(reqs.length, 6);
      const a = await mid(app, tick(reqs[0]));
      const z = await mid(app, tick(reqs[5]));
      await press(app, a);
      await drawTo(app, a, z);
      await litTo(app, 6);
      const now = await look(app);
      assert.deepEqual({ swept: now.swept, selected: now.selected, sweeping: now.sweeping, pill: now.pill }, { swept: reqs, selected: "", sweeping: true, pill: "Approve 6Esc" }, J(now));
      await mouse(app, "mouseReleased", z);
      await waitFor("all six granted", () => reqs.every((r) => reqState(hub, r) === "answered"));
      assert.ok(rows(hub, "integration_access").filter((p) => p.place?.project === w.project).length >= 5, "the project may use each");
      await toastSays(app, /^Granted 6 access requests$/);
      assert.equal(await app.run(`${TOASTS}.length`), 1, "one toast, never one a request");
      await quiet(app, "let go");
      assert.equal((await look(app)).selected, "", "nothing selected after it either");
      assert.ok(await undo(app, /^Granted 6 access requests$/), "one Undo");
      await waitFor("each access as it was", () => APPS.every((x) => access(hub, w.project, x) === had[x])).catch((e) => {
        throw new Error(`${e.message}: ${J(APPS.map((x) => [x, had[x], access(hub, w.project, x)]))}`);
      });
    }

    step("across the groups: access requests, Blocking and Non-blocking in one drag, passing over the one that deletes");
    const m = await seed(hub, "Eastfield", { apps: ["gitlab", "resend"], asks: [{ title: "Hold the mail", blocking: true }, { title: "Restart the queue" }, { title: "Delete the old queue" }, { title: "Archive the notes" }] });
    const eastPurge = m.asks[2];
    await at(app, m, DESKTOP);
    let all = await order(app);
    assert.equal(all.length, 6);
    assert.ok(all.slice(0, 2).every((id) => m.requests.includes(id)) && all[2] === m.asks[0], `requests, then Blocking, then the rest: ${J(all)}`);
    // From the last row up to the first, so the sweep holds the one passed over whichever way it is drawn.
    let from = await mid(app, tick(all[5]));
    let to = await mid(app, tick(all[0]));
    await press(app, from);
    await drawTo(app, from, to);
    await litTo(app, 5);
    let now = await look(app);
    assert.deepEqual([now.passed, now.selected, now.pill], [[eastPurge], "", "Approve 5Esc"], J(now));
    await drawnLit(app, "desktop");
    assert.deepEqual(await app.run(`[${row(eastPurge)}.querySelector('.akr-solo')?.textContent, getComputedStyle(${tick(eastPurge)}).opacity]`), ["One at a time", "0.4"]);

    step("Escape lets it go: nothing is answered, by the release or after it");
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await quiet(app, "Escape");
    await mouse(app, "mouseReleased", to);
    await sleep(500);
    assert.ok(m.requests.every((r) => reqState(hub, r) === "open") && m.asks.every((x) => askState(hub, x) === "open"), "Escape answered nothing");

    step("let go in the sidebar, or on the pane's head, nothing is answered");
    for (const where of [`document.querySelector('.app > .col')`, `document.querySelector('.main.akn > .mh')`]) {
      from = await mid(app, tick(all[1]));
      to = await mid(app, tick(all[3]));
      const off = await mid(app, where);
      await press(app, from);
      await drawTo(app, from, to);
      await litTo(app, 3);
      await drawTo(app, to, where.includes(".col") ? [off[0], to[1]] : off);
      await mouse(app, "mouseReleased", where.includes(".col") ? [off[0], to[1]] : off);
      await quiet(app, where);
      await sleep(400);
      assert.ok(m.requests.every((r) => reqState(hub, r) === "open") && m.asks.every((x) => askState(hub, x) === "open"), `${where} answered nothing`);
    }

    step("the button found up (let go outside the window) and the window left let it go too");
    from = await mid(app, tick(all[0]));
    to = await mid(app, tick(all[2]));
    await press(app, from);
    await drawTo(app, from, to);
    await litTo(app, 3);
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: to[0], y: to[1] + 3, buttons: 0 });
    await quiet(app, "the button up");
    await mouse(app, "mouseReleased", to);
    await press(app, from);
    await drawTo(app, from, to);
    await litTo(app, 3);
    await app.run(`(window.dispatchEvent(new Event('blur')), true)`);
    await quiet(app, "blur");
    await mouse(app, "mouseReleased", to);
    await sleep(400);
    assert.ok(m.requests.every((r) => reqState(hub, r) === "open") && m.asks.every((x) => askState(hub, x) === "open"), "neither answered anything");

    step("let go on a group's head, what was lit is approved: both requests and the blocking ask");
    await still(app);
    from = await mid(app, tick(all[0]));
    const headAt = await mid(app, `document.querySelector('.main.akn .gp[data-group="open"] > h2')`);
    to = [from[0], headAt[1]];
    await press(app, from);
    await drawTo(app, from, to);
    await litTo(app, 3);
    assert.equal(await app.run(`!!document.elementFromPoint(${to[0]}, ${to[1]})?.closest('li')`), false, "it is let go over no row");
    await mouse(app, "mouseReleased", to);
    await waitFor("requests and ask", () => m.requests.every((r) => reqState(hub, r) === "answered") && askState(hub, m.asks[0]) === "answered");
    await toastSays(app, /^Granted 2 access requests$/);
    await toastSays(app, /Hold the mail/);
    assert.deepEqual(m.asks.slice(1).map((x) => askState(hub, x)), ["open", "open", "open"], "nothing past the head");
    assert.ok(await undo(app, /Hold the mail/), "the ask's Undo");
    await waitFor("the ask back", () => askState(hub, m.asks[0]) === "open");

    step("Shift+click from a request into the asks takes every row between, but the one that deletes");
    const f = await seed(hub, "Westfield", { apps: ["gitlab", "resend"], asks: [{ title: "Hold the calls", blocking: true }, { title: "Restart the line" }, { title: "Delete the old line" }, { title: "Archive the calls" }] });
    await at(app, f, DESKTOP);
    all = await order(app);
    const click = async (id, shift = false) => {
      const p = await mid(app, tick(id));
      const modifiers = shift ? 8 : 0;
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: p[0], y: p[1], modifiers });
      await mouse(app, "mousePressed", p, { modifiers });
      await mouse(app, "mouseReleased", p, { modifiers });
    };
    await click(all[0]);
    await waitFor("the first request", () => reqState(hub, all[0]) === "answered");
    // One grant alone is said as it always was.
    await toastSays(app, /granted to Westfield$/);
    await app.until(`!${row(all[0])}`, 10_000);
    await still(app);
    await click(all[5], true);
    const want = all.slice(1).filter((id) => id !== f.asks[2]);
    await waitFor("the range", () => want.every((id) => (f.requests.includes(id) ? reqState(hub, id) : askState(hub, id)) === "answered"));
    assert.equal(askState(hub, f.asks[2]), "open", "the one that deletes goes by its own tick");
    assert.equal((await look(app)).selected, "", "Shift+click selects no words");

    step("an open ask's own words can still be selected");
    await app.run(`(${row(f.asks[2])}.querySelector(':scope > .ar').click(), true)`);
    await app.until(`!!document.querySelector('.main.akv .akv-a')`, 15_000);
    assert.notEqual(await app.run(`getComputedStyle(document.querySelector('.main.akv h1')).userSelect`), "none");
    assert.equal(askState(hub, purge), "open");
    clean(app);
  } finally {
    await app.close();
  }
});

test("a finger: a quick swipe scrolls, a tap grants one, a held tick sweeps, on the iPad and the phone", async (t) => {
  const app = await openApp({ signal: t.signal, width: 834, height: 1194, plugins: true });
  await app.listen();
  try {
    const hub = app.hub;
    connect(hub);
    for (const view of [IPAD_TALL, PHONE]) {
      const name = view === PHONE ? "Harbour" : "Orchard";
      const s = await seed(hub, name, { apps: ["github", "gitlab", "resend"], asks: [{ title: `${name}: hold the invites`, blocking: true }, { title: `${name}: restart the worker` }, { title: `${name}: archive the drafts` }, { title: `${name}: rename the board` }, { title: `${name}: rotate the logs` }] });
      const open = () => [...s.requests.map((r) => reqState(hub, r)), ...s.asks.map((a) => askState(hub, a))].filter((x) => x === "open").length;
      await at(app, s, view);
      let ids = await order(app);
      assert.equal(ids.length, 8, J(ids));

      step(`${view.name}: a finger drawn down the ticks at once lights and answers nothing`);
      let a = await mid(app, tick(ids[0]));
      let z = await mid(app, tick(ids[2]));
      const ground = `(() => { let e = document.querySelector('.main.akn li'); while (e && !/(auto|scroll)/.test(getComputedStyle(e).overflowY)) e = e.parentElement; return e; })()`;
      // Under a finger's sweep the phone's scroller hides its overflow (no scrollbar there takes room), so iOS has no pan to
      // begin after a hold that drifted.
      const holds = `(() => { const e = document.querySelector('.main.mbi .mbi-scroll'); return [e.style.overflowY, getComputedStyle(e).overflowY]; })()`;
      const free = async (what) => view === PHONE && assert.deepEqual(await app.run(holds), ["", "auto"], what);
      await free("at rest the list scrolls");
      const top = await app.run(`${ground}.scrollTop`);
      await touch(app, "touchStart", z);
      await fingerTo(app, z, a, 6);
      assert.deepEqual((await look(app)).swept, [], "nothing lit under a swipe");
      await touch(app, "touchEnd");
      await sleep(700);
      assert.equal(open(), 8, "a swipe answered nothing");
      if (view === PHONE) assert.ok((await app.run(`${ground}.scrollTop`)) > top, "it scrolled the list");
      await app.run(`(${ground}.scrollTop = 0, true)`);
      await still(app);

      step(`${view.name}: a tap grants that one request`);
      const tap = await mid(app, tick(ids[0]));
      await touch(app, "touchStart", tap);
      await touch(app, "touchEnd");
      await waitFor("the tapped request", () => reqState(hub, ids[0]) === "answered");
      assert.equal(open(), 7, "that one alone");
      await app.until(`!${row(ids[0])}`, 10_000);
      await still(app);

      step(`${view.name}: held, then drawn down over requests and asks, it sweeps, stays put, and approves them as it lifts`);
      ids = await order(app);
      a = await mid(app, tick(ids[0]));
      z = await mid(app, tick(ids[3]));
      // The tick's own non-passive listener refuses a move as a pan only while it sweeps (WebKit settles that as a touch
      // starts, so it is there from the first; a Safari on a device is what shows it works).
      const refuses = () => app.run(`(() => { const e = new Event('touchmove', { bubbles: true, cancelable: true }); ${tick(ids[0])}.dispatchEvent(e); return e.defaultPrevented; })()`);
      assert.equal(await refuses(), false, "at rest a finger scrolls");
      await app.run(`((globalThis.__ground = ${ground}), true)`);
      const was = await app.run(`__ground.scrollTop`);
      // A real finger drifts a few pixels before its hold is up.
      await touch(app, "touchStart", a);
      await touch(app, "touchMove", [a[0], a[1] + 2]);
      await touch(app, "touchMove", [a[0] + 1, a[1] + 4]);
      await litTo(app, 1);
      assert.equal(await refuses(), true, "held, it does not");
      if (view === PHONE) assert.deepEqual(await app.run(holds), ["hidden", "hidden"], "held, the list is still");
      assert.ok((await look(app)).sweeping, "the page knows a sweep is under way");
      await fingerTo(app, a, z);
      await litTo(app, 4);
      const now = await look(app);
      assert.deepEqual([now.swept, now.selected, now.pill], [ids.slice(0, 4), "", "Approve 4"], J(now));
      assert.equal(await app.run(`__ground.scrollTop`), was, "the list does not scroll under it");
      const head = await app.run(`(() => {
        const o = (q) => { const e = document.querySelector(q); return e ? getComputedStyle(e).opacity : null; };
        const pill = document.querySelector('.swp-pill'), cs = getComputedStyle(pill), p = pill.getBoundingClientRect();
        const over = [...document.querySelectorAll('.main.akn :is(.mh, .mbi-tabs) :is(h1, button, a)')].filter((e) => { const r = e.getBoundingClientRect(); return r.width > 0 && getComputedStyle(e).opacity !== '0' && r.left < p.right && r.right > p.left && r.top < p.bottom && r.bottom > p.top; }).map((e) => e.textContent.trim());
        return { name: o(${view === PHONE ? "'.mbi-tab'" : "'.main.akn .mh h1'"}), review: o(${view === PHONE ? "'.mbi-rq'" : "'.rq-go'"}), over, h: Math.round(p.height), shadow: cs.boxShadow };
      })()`);
      assert.deepEqual(head, { name: "1", review: "1", over: [], h: 32, shadow: "none" }, "the screen keeps its name and Quick review; only what the flat count covers gives way");
      if (view === PHONE) {
        const line = await app.run(`[...document.querySelectorAll('.main.mbi li.mbi-r.tk')].map((l) => { const y = (q) => { const r = l.querySelector(q).getBoundingClientRect(); return (r.top + r.bottom) / 2; }; return Math.abs(y(':scope > .mbi-tick') - y(':is(.rt.mbi-chip, .akr-ch-p)')); })`);
        assert.ok(line.length >= 4 && line.every((d) => d <= 1), `each tick on its answer's line: ${J(line)}`);
      }
      await touch(app, "touchEnd");
      await waitFor("the four lit", () => ids.slice(0, 4).every((id) => (s.requests.includes(id) ? reqState(hub, id) : askState(hub, id)) === "answered"));
      await quiet(app, "lifted");
      await free("lifted, it scrolls again");
      assert.equal(open(), 3, "and no more");
      await app.until(`${J(ids.slice(0, 4))}.every((id) => !document.querySelector('.main.akn li[data-ask-id="' + id + '"], .main.akn li[data-request-id="' + id + '"]'))`, 10_000);
      await still(app);

      step(`${view.name}: a second finger lets it go`);
      ids = await order(app);
      a = await mid(app, tick(ids[0]));
      z = await mid(app, tick(ids[2]));
      await touch(app, "touchStart", a);
      await litTo(app, 1);
      await fingerTo(app, a, z);
      await litTo(app, 3);
      await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: z[0], y: z[1], id: 0 }, { x: 60, y: z[1], id: 1 }] });
      await quiet(app, "a second finger");
      await free("let go, it scrolls again");
      await touch(app, "touchEnd");
      await sleep(600);
      assert.equal(open(), 3, "a second finger answered nothing");
      await still(app);

      step(`${view.name}: held and lifted on its own tick, it answers that one`);
      ids = await order(app);
      a = await mid(app, tick(ids[0]));
      await touch(app, "touchStart", a);
      await litTo(app, 1);
      await touch(app, "touchEnd");
      await waitFor("the one held", () => askState(hub, ids[0]) === "answered");
      await sleep(500);
      assert.equal(open(), 2, "once, and that one alone");
    }

    step("phone: held near the list's foot, the list moves by itself and the rows come under the sweep");
    const long = await seed(hub, "Longfield", { apps: ["github", "gitlab"], asks: Array.from({ length: 12 }, (_, i) => ({ title: `Longfield step ${i + 1}`, blocking: i < 6 })) });
    await at(app, long, PHONE);
    await app.until(`(() => { for (const b of document.querySelectorAll('.main.mbi .mbi-more')) b.click(); return document.querySelectorAll('.main.mbi li:is([data-ask-id], [data-request-id])').length === 14; })()`, 10_000);
    await still(app);
    const ids = await order(app);
    const a = await mid(app, tick(ids[0]));
    const foot = await app.run(`document.querySelector('.main.mbi .mbi-scroll').getBoundingClientRect().bottom`);
    await touch(app, "touchStart", a);
    await litTo(app, 1);
    await fingerTo(app, a, [a[0], foot - 6]);
    await litTo(app, 14);
    assert.equal((await look(app)).selected, "");
    await app.send("Input.dispatchTouchEvent", { type: "touchCancel", touchPoints: [] });
    await quiet(app, "the system took the finger");
    assert.equal(await app.run(`getComputedStyle(document.querySelector('.main.mbi .mbi-scroll')).overflowY`), "auto", "taken, the list scrolls again");
    await sleep(400);
    assert.equal(long.asks.filter((x) => askState(hub, x) === "open").length, 12, "a finger the system took answers nothing");
    await app.run(`(document.querySelector('.main.mbi .mbi-scroll').scrollTop = 0, true)`);
    await still(app);
    const b = await mid(app, tick(ids[0]));
    await touch(app, "touchStart", b);
    await litTo(app, 1);
    await fingerTo(app, b, [b[0], foot - 6]);
    await litTo(app, 14);
    await touch(app, "touchEnd");
    await waitFor("every row the list brought under it", () => long.requests.every((x) => reqState(hub, x) === "answered") && long.asks.every((x) => askState(hub, x) === "answered"));
    await app.until(`document.querySelector('.main.mbi .aclr .rq-done-h')?.textContent.trim() === 'All clear'`, 10_000);
    clean(app);
  } finally {
    await app.close();
  }
});

test("the phone's access request row: who, when, why, the grant's chip and a tick clear of them all, at rest and swept", async (t) => {
  const app = await openApp({ signal: t.signal, width: 390, height: 844, plugins: true });
  try {
    connect(app.hub);
    const s = await seed(app.hub, "Northfield Marketing and Partnerships", { apps: ["github", "gitlab"], asks: [{ title: "Hold the invites", blocking: true }] });
    for (const mode of ["ink", "paper"]) {
      await at(app, s, PHONE, mode);
      const ids = await order(app);
      const MEASURE = `(() => {
        const li = ${row(ids[0])}, r = (e) => { const b = e.getBoundingClientRect(); return { l: b.left, r: b.right, t: b.top, b: b.bottom, w: b.width, h: b.height }; };
        const q = (c) => li.querySelector(c);
        return { row: r(li), who: r(q('.mbi-who')), at: r(q('.mbi-at')), face: r(q('.mbi-face')), chip: r(q('.rt.mbi-chip')), tick: r(q('.mbi-tick')), chipSays: q('.rt.mbi-chip').textContent, why: q('.mbi-gist')?.textContent, label: q('.mbi-tick').getAttribute('aria-label'), title: q('.mbi-t').textContent, chipCut: q('.rt.mbi-chip').scrollWidth > q('.rt.mbi-chip').clientWidth + 1, disc: getComputedStyle(q('.mbi-tick'), '::before').backgroundColor, over: document.scrollingElement.scrollWidth - innerWidth };
      })()`;
      const rest = await app.run(MEASURE);
      const why = `${mode}: ${J(rest)}`;
      assert.equal(rest.chipSays, "Grant to Northfield Marketing and Partnerships", why);
      assert.equal(rest.why, "Open a pull request with the fix", why);
      assert.equal(rest.label, `${rest.chipSays}: ${rest.title}`, why);
      assert.ok(rest.who.r <= rest.at.l - 7.5 && rest.at.r <= rest.row.r + 0.5, `who clear of when ${why}`);
      assert.ok(!rest.chipCut && rest.chip.r <= rest.face.r + 0.5, `the grant whole ${why}`);
      assert.ok(rest.tick.w >= 44 && rest.tick.h >= 44 && rest.tick.l >= rest.face.r + 7.5 && rest.tick.t >= rest.at.b - 0.5, `the tick clear of the words and the time ${why}`);
      assert.ok(rest.over <= 0, `nothing runs past the screen ${why}`);
      const a = await mid(app, tick(ids[0]));
      const z = await mid(app, tick(ids[2]));
      await touch(app, "touchStart", a);
      await litTo(app, 1);
      await fingerTo(app, a, z);
      await litTo(app, 3);
      const drawn = await drawnLit(app, `phone ${mode}`);
      assert.ok(drawn.some((r) => r.stands.tile), `${mode}: the ask's project tile is among them: ${J(drawn)}`);
      const lit = await app.run(MEASURE);
      assert.deepEqual([lit.row, lit.chip, lit.tick], [rest.row, rest.chip, rest.tick], `${mode}: a sweep moves nothing`);
      assert.notEqual(lit.disc, rest.disc, `${mode}: its tick is filled`);
      await app.send("Input.dispatchTouchEvent", { type: "touchCancel", touchPoints: [] });
      await quiet(app, "cancelled");
    }
  } finally {
    await app.close();
  }
});

test("a sweep over requests and asks by finger: both toasts say what they did, and a finger reaches both Undos", async (t) => {
  const app = await openApp({ signal: t.signal, width: 834, height: 1194, plugins: true });
  await app.listen();
  try {
    const hub = app.hub;
    connect(hub);
    // Three requests and an ask; then one request alone with an ask, whose toast has a deck to fan just the same.
    for (const [view, name, apps] of [[IPAD_TALL, "Meadow", ["github", "gitlab", "resend"]], [PHONE, "Cove", ["github", "gitlab", "resend"]], [IPAD_TALL, "Brook", ["github"]], [PHONE, "Dell", ["github"]]]) {
      for (const mode of SHOTS ? ["ink", "paper"] : ["ink"]) {
        const place = `${name} ${shade(mode)}`;
        const n = apps.length;
        const s = await seed(hub, place, { apps, asks: [{ title: `${place}: hold the invites`, blocking: true }, { title: `${place}: restart the worker` }] });
        const had = Object.fromEntries(APPS.map((x) => [x, access(hub, s.project, x)]));
        await at(app, s, view, mode);
        const ids = await order(app);
        const a = await mid(app, tick(ids[0]));
        const z = await mid(app, tick(ids[n]));
        step(`${view.name} ${mode}: ${n} access request${n > 1 ? "s" : ""} and an ask in one hold`);
        await touch(app, "touchStart", a);
        await litTo(app, 1);
        await fingerTo(app, a, z);
        await litTo(app, n + 1);
        await touch(app, "touchEnd");
        const says = n > 1 ? `/^Granted ${n} access requests$/` : `/^GitHub granted to ${place}$/`;
        await toastSays(app, says);
        await toastSays(app, /hold the invites/);
        const grants = card(says);
        const asked = card("/hold the invites/");
        // As they stood in the list, newest first: the threads that ask do so in no set order.
        const names = ids.slice(0, n).map((id) => NAMES[s.apps[id]]);
        assert.ok((await app.run(`${grants}.textContent`)).includes(names.join(", ")), `the grants by name: ${J(names)}`);
        assert.ok(await app.run(`!!${asked}.closest('[inert]')`), "at rest the asks' toast is behind, out of a finger's reach");
        await tapOn(app, `[...${grants}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Details')`, "Details");
        await app.until(`!${asked}?.closest('[inert]')`, 5_000);
        assert.deepEqual(await app.run(`[...${grants}.querySelectorAll('.u-toast-det-row-l')].map((e) => e.textContent.trim())`), names.map((x) => `${x}, Standard`), "each grant with its level, and no place where there is one");
        await sleep(400);
        await keep(app, `toasts-${n > 1 ? "" : "one-"}${view.name}-${shade(mode)}`);
        await tapOn(app, `${asked}.querySelector('.u-toast-a[data-undo]')`, "the ask's Undo");
        await waitFor("the ask back", () => askState(hub, ids[n]) === "open");
        await tapOn(app, `${grants}.querySelector('.u-toast-a[data-undo]')`, "the grants' Undo");
        await waitFor("each access as it was", () => APPS.every((x) => access(hub, s.project, x) === had[x]));
      }
    }
    clean(app);
  } finally {
    await app.close();
  }
});

test("a mouse: a grant refused among others, an unfolded Snoozed group, a proposed project among requests, and a press near the list's foot", async (t) => {
  const app = await openApp({ signal: t.signal, width: 1440, height: 900, plugins: true });
  await app.listen();
  try {
    const hub = app.hub;
    connect(hub);
    const sweep = async (from, to, n) => {
      const a = await mid(app, tick(from));
      const z = await mid(app, tick(to));
      await press(app, a);
      await drawTo(app, a, z);
      await litTo(app, n);
      await mouse(app, "mouseReleased", z);
    };

    step("one of three refused: said first, so the grants' Undo is in front; its row stays, its tick live");
    const f = await seed(hub, "Refused", { apps: ["github", "gitlab", "resend"] });
    const had = Object.fromEntries(APPS.map((x) => [x, access(hub, f.project, x)]));
    await at(app, f, DESKTOP);
    let ids = await order(app);
    await app.run(`(() => { const p = __pill.the(), o = p.send.bind(p); p.send = (n, a, opts) => (n === 'integration.resolve_access_request' && a.request === ${J(ids[1])} ? { answer: Promise.resolve({ ok: false, reason: 'the profile asked for is gone' }) } : o(n, a, opts)); return true; })()`);
    await sweep(ids[0], ids[2], 3);
    await toastSays(app, /^Granted 2 access requests$/);
    await waitFor("the other two", () => [ids[0], ids[2]].every((x) => reqState(hub, x) === "answered"));
    assert.equal(reqState(hub, ids[1]), "open");
    assert.equal(await app.run(`${TOASTS}.length`), 2, "the refusal and the grants");
    assert.equal(await app.run(`!!${row(ids[1])} && !${tick(ids[1])}.disabled`), true, "the refused row's tick is live again");
    const undoAt = `${card("/^Granted 2 access requests$/")}.querySelector('.u-toast-a[data-undo]')`;
    await sleep(500);
    const u = await mid(app, undoAt);
    assert.ok(await app.run(`(() => { const e = ${undoAt}; return !e.closest('[inert]') && e.contains(document.elementFromPoint(${u[0]}, ${u[1]})); })()`), "the grants' Undo is in front of the refusal");
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: u[0], y: u[1] });
    await mouse(app, "mousePressed", u);
    await mouse(app, "mouseReleased", u);
    await waitFor("each access as it was", () => APPS.every((x) => access(hub, f.project, x) === had[x]));

    step("one of two refused: the one granted has Details too, for the refusal behind it");
    const h = await seed(hub, "Halved", { apps: ["github", "gitlab"] });
    await at(app, h, DESKTOP);
    ids = await order(app);
    await app.run(`(() => { const p = __pill.the(), o = p.send.bind(p); p.send = (n, a, opts) => (n === 'integration.resolve_access_request' && a.request === ${J(ids[1])} ? { answer: Promise.resolve({ ok: false, reason: 'the profile asked for is gone' }) } : o(n, a, opts)); return true; })()`);
    await sweep(ids[0], ids[1], 2);
    const lone = `/^${NAMES[h.apps[ids[0]]]} granted to Halved$/`;
    await toastSays(app, lone);
    assert.deepEqual(await app.run(`[...${card(lone)}.querySelectorAll('.u-toast-det-row-l')].map((e) => e.textContent.trim())`), [`${NAMES[h.apps[ids[0]]]}, Standard`]);

    step("one integration for two projects, from every project's Inbox: each row says where");
    const two = [await seed(hub, "Alder", { apps: ["github"] }), await seed(hub, "Birch", { apps: ["github"] })];
    await at(app, two[1], DESKTOP);
    await app.run(`(__pill.go({ project: null, screen: { kind: "needs" } }), true)`);
    await app.until(two.map((x) => `!!${row(x.requests[0])}`).join(" && "), 20_000);
    await still(app);
    ids = (await order(app)).slice(0, 2);
    assert.deepEqual([...ids].sort(), two.map((x) => x.requests[0]).sort(), "the two newest stand first");
    await sweep(ids[0], ids[1], 2);
    await toastSays(app, /^Granted 2 access requests$/);
    const where = ids.map((id) => (id === two[0].requests[0] ? "Alder" : "Birch"));
    assert.deepEqual(await app.run(`[...${card("/^Granted 2 access requests$/")}.querySelectorAll('.u-toast-det-row-l')].map((e) => e.textContent.trim())`), where.map((x) => `GitHub, Standard, ${x}`));

    step("snoozed in a Quick review, then ticked in Snoozed under its cleared panel");
    const q = await seed(hub, "Quieted", {});
    const nod = raise(hub, q.project, "Quieted: restart the worker");
    q.asks.push(nod.ask);
    await at(app, q, DESKTOP);
    await app.run(`(document.querySelector('.main.akn .rq-go').click(), true)`);
    await app.until(`!!document.querySelector('.main.akv[data-ask=${J(nod.ask)}]') && !!document.querySelector('.rq-bar')`, 15_000);
    await sleep(600);
    const clock = await mid(app, `document.querySelector('.main.akv .rq-snz')`);
    await press(app, clock);
    await mouse(app, "mouseReleased", clock);
    await app.until(`!!document.querySelector('.snz .mi')`, 5_000);
    await sleep(250);
    await app.run(`(document.querySelector('.snz .mi').click(), true)`);
    await app.until(`!!document.querySelector('.main.akn .rq-done') && !!document.querySelector('.main.akn .gp[data-group=snoozed]')`, 15_000);
    await app.run(`(document.querySelector('.main.akn .gp[data-group=snoozed] > h2 > .fw[aria-expanded=false]')?.click(), true)`);
    await app.until(`!!${tick(nod.ask)}`, 10_000);
    await still(app);
    assert.ok(await app.run(`!!document.querySelector('.main.akn .rq-done')`), "the session is still there, cleared");
    const nodAt = await mid(app, tick(nod.ask));
    await press(app, nodAt);
    await mouse(app, "mouseReleased", nodAt);
    await waitFor("the snoozed ask answered", () => askState(hub, nod.ask) === "answered");

    step("down into an unfolded Snoozed group");
    const n = await seed(hub, "Napping", { apps: ["gitlab"], asks: [{ title: "Napping: restart the worker" }] });
    const nap = raise(hub, n.project, "Napping: archive the drafts");
    cmd(hub, "thread.snooze", { thread: nap.thread, until: Date.now() + 7 * 86_400_000 });
    n.asks.push(nap.ask);
    await at(app, n, DESKTOP);
    ids = await order(app);
    assert.equal(await app.run(`${row(nap.ask)}.closest('.gp').dataset.group`), "snoozed");
    assert.deepEqual(ids, [...n.requests, ...n.asks], "the snoozed ask last");
    await sweep(ids[0], ids[2], 3);
    await waitFor("the request and both asks", () => reqState(hub, ids[0]) === "answered" && n.asks.every((x) => askState(hub, x) === "answered"));

    step("a request and a proposed project together: both go, and the member stays in the Inbox");
    const j = await seed(hub, "Joined", { apps: ["resend"], asks: [] });
    const proposer = made(cmd(hub, "thread.create", { project: j.project, title: "Joined proposer", harness: "claude-code" }));
    cmd(hub, "project.propose", { name: "Harbour sweep", context: "You asked for a project. This makes it, with its team." }, proposer);
    const proposed = rows(hub, "ask").find((a) => a.thread === proposer)?.id;
    assert.ok(proposed, "the project proposed");
    j.asks.push(proposed);
    await at(app, j, DESKTOP);
    const here = await app.run("location.hash");
    await sweep(j.requests[0], proposed, 2);
    await waitFor("the project made", () => askState(hub, proposed) === "answered" && rows(hub, "project").some((p) => p.name === "Harbour sweep"));
    // Longer than the made project and its discussion are waited for (`setupPush.ts` HELD_MS).
    await sleep(4_000);
    assert.equal(await app.run("location.hash"), here, "never taken to its setup");

    step("a press near the list's foot that slips sideways takes no row below, and beside the list nothing scrolls");
    const l = await seed(hub, "Foothill", { apps: ["github"], asks: Array.from({ length: 12 }, (_, i) => ({ title: `Foothill step ${i + 1}`, blocking: i < 6 })) });
    await at(app, l, { ...DESKTOP, height: 560 });
    await app.until(`(() => { for (const b of document.querySelectorAll('.main.akn .akn-l .lk.sa')) b.click(); return document.querySelectorAll('.main.akn li:is([data-ask-id], [data-request-id])').length === 13; })()`, 10_000);
    await still(app);
    ids = await order(app);
    const PANE = `(() => { let e = document.querySelector('.main.akn li'); while (e && !/(auto|scroll)/.test(getComputedStyle(e).overflowY)) e = e.parentElement; return e; })()`;
    const foot = await app.run(`${PANE}.getBoundingClientRect().bottom`);
    const low = await app.run(`${J(ids)}.find((id) => { const t = document.querySelector('.main.akn li:is([data-ask-id="' + id + '"], [data-request-id="' + id + '"]) > .apr').getBoundingClientRect(); return t.top + t.height / 2 > ${foot} - 60; })`);
    const c = await mid(app, tick(low));
    await app.run(`(${PANE}.scrollTop += ${c[1] - (foot - 20)}, true)`);
    await sleep(500);
    const at0 = await mid(app, tick(low));
    const y0 = await app.run(`${PANE}.scrollTop`);
    assert.ok(at0[1] > foot - 40, "the press is where the list would move by itself");
    await press(app, at0);
    await drawTo(app, at0, [at0[0] - 7, at0[1] + 2], 3);
    await sleep(400);
    assert.deepEqual([await app.run(`${PANE}.scrollTop`), (await look(app)).swept], [y0, [low]], "a slip is still that one press");
    await drawTo(app, [at0[0] - 7, at0[1] + 2], [at0[0], at0[1] + 10], 2);
    await app.until(`${PANE}.scrollTop > ${y0}`, 5_000);
    const side = await mid(app, `document.querySelector('.app > .col')`);
    await mouse(app, "mouseMoved", [side[0], at0[1] + 10], { clickCount: 0 });
    await sleep(100);
    const y1 = await app.run(`${PANE}.scrollTop`);
    assert.ok(await app.run(`${PANE}.scrollTop < ${PANE}.scrollHeight - ${PANE}.clientHeight - 2`), "there is list left to move");
    await sleep(400);
    assert.equal(await app.run(`${PANE}.scrollTop`), y1, "beside the list it stands still");
    await mouse(app, "mouseReleased", [side[0], at0[1] + 10]);
    await quiet(app, "let go beside it");
    assert.ok(l.asks.every((x) => askState(hub, x) === "open"), "and nothing is answered");
    clean(app);
  } finally {
    await app.close();
  }
});

test("pictures of the sweep on every surface, Dark and Light", { skip: SHOTS ? false : "PILL_SHOTS is not set" }, async (t) => {
  const app = await openApp({ signal: t.signal, width: 1440, height: 900, plugins: true });
  try {
    connect(app.hub);
    const s = await seed(app.hub, "Northfield", {
      apps: ["github", "gitlab", "resend", "notion", "linear"],
      asks: [{ title: "Hold the invites until the venue confirms", blocking: true }, { title: "Restart the staging worker" }, { title: "Delete the old campaign board" }, { title: "Archive last month's drafts" }],
    });
    /** Drawn from `first` (among the rows with a tick) down to the last one in sight, pictured, and let go of unanswered. */
    const drawn = async (view, tag, first) => {
      const ids = await app.run(`${J(await order(app))}.filter((id) => { const t = document.querySelector('.main.akn li:is([data-ask-id="' + id + '"], [data-request-id="' + id + '"]) > :is(.apr, .mbi-tick)'); const s = document.querySelector('.main.mbi .mbi-scroll')?.getBoundingClientRect() ?? { top: 0, bottom: innerHeight }; const r = t?.getBoundingClientRect(); return r && r.top > s.top && r.bottom < s.bottom - 60; })`);
      assert.ok(ids.length > first + 1, `${tag}: rows in sight ${J(ids)}`);
      const a = await mid(app, tick(ids[first]));
      const z = await mid(app, tick(ids.at(-1)));
      if (view.finger) {
        await touch(app, "touchStart", a);
        await litTo(app, 1);
        await fingerTo(app, a, z);
      } else {
        await press(app, a);
        await drawTo(app, a, z);
      }
      await sleep(350);
      const now = await look(app);
      assert.ok(now.swept.length > 1 && now.selected === "" && /^Approve \d/.test(now.pill ?? ""), `${tag}: ${J(now)}`);
      await drawnLit(app, tag);
      await keep(app, `${tag}-sweep`);
      if (view.finger) await app.send("Input.dispatchTouchEvent", { type: "touchCancel", touchPoints: [] });
      else {
        await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
        await mouse(app, "mouseReleased", z);
      }
      await quiet(app, tag);
      return now;
    };
    for (const view of [DESKTOP, IPAD_WIDE, IPAD_TALL, PHONE]) {
      for (const mode of ["ink", "paper"]) {
        const tag = `${view.name}-${view.width}x${view.height}-${shade(mode)}`;
        await at(app, s, view, mode);
        await app.run(`(document.activeElement?.blur?.(), true)`);
        await sleep(500);
        await keep(app, `${tag}-rest`);
        // From the second or third row on, so rows at rest stand beside the lit ones.
        await drawn(view, tag, view === PHONE ? 1 : 2);
        if (view === PHONE) {
          // The ask rows below, one of them passed over.
          await app.run(`(document.querySelector('.main.mbi .gp[data-group="blocking"]').scrollIntoView({ block: 'start' }), true)`);
          await sleep(500);
          await keep(app, `${tag}-asks-rest`);
          const now = await drawn(view, `${tag}-asks`, 0);
          assert.deepEqual(now.passed, [s.asks[2]], "One at a time, on the phone");
        }
      }
    }
    // Every project's Inbox: each row has its project's tile.
    for (const view of [DESKTOP, PHONE]) {
      for (const mode of ["ink", "paper"]) {
        const tag = `all-projects-${view.name}-${shade(mode)}`;
        await at(app, s, view, mode);
        await app.run(`(__pill.go({ project: null, screen: { kind: "needs" } }), true)`);
        await app.until(`!location.hash.includes(${J(s.project)}) && document.querySelectorAll('.main.akn li[data-ask-id] .pic.ltr').length > 1`, 20_000);
        await still(app);
        if (view === PHONE) await app.run(`(document.querySelector('.main.mbi .gp:not([data-group="access"])').scrollIntoView({ block: 'start' }), true)`);
        await sleep(500);
        await drawn(view, tag, view === PHONE ? 0 : 2);
      }
    }
  } finally {
    await app.close();
  }
});
