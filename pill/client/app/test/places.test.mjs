// Settings, Places and Devices (Slice D1, R2, docs/places.md; UNIFIED_SPEC 7.12, Settings as a place) against a real
// hub: Places' page and the hub's own (standalone or hub and node), no Default badge anywhere, pausing done at once and
// only turning off running work asked first, a node's page (At once, its place's Work and Access set right on it), "Add node" and
// its join token (one machine, or many with an expiry and a revoke), the Move hub wizard and its preflight, Cloud
// sandboxes' pages drawn from only the fields a provider declares and paged on the hub (a fake plugin with 142
// sandboxes), the plugin spec as a download, Create a plugin with an agent opening an unsent brief that sends nothing
// until Start, the devices signed in and pairing another by a link (opened in a second browser context), no per-machine
// skills or MCP servers on a machine's page (the hub keeps them), and the phone and Paper layouts.
//
// The hub finds a tailnet at `PILL_HUB_TAILSCALE_URL` (set here, passed through by demo/run.mjs), so the pairing
// QR is drawn at once.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { chmodSync, copyFileSync, existsSync, mkdtempSync, readFileSync, rmSync, symlinkSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { hubEvents } from "./hub-events.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const FAKE = resolve(here, "fixtures/pill-sandbox-fake");
const STAND_IN = resolve(here, "../../../target/release/examples/stand_in_node");
const TAILNET = "https://test.tailnet.ts.net";
process.env.PILL_HUB_TAILSCALE_URL = TAILNET;

const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
  } catch (e) {
    return JSON.parse(String(e.stdout || "{}") || "{}");
  }
};
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const ws = (hub) => rows(hub, "workspace")[0] ?? {};
const step = (what) => console.log(`step: ${what}`);
const settle = async (ok, ms = 10_000) => {
  for (let i = 0; i < ms / 100 && !ok(); i++) await new Promise((r) => setTimeout(r, 100));
  return ok();
};
/** Holds for the whole wait: what must not happen (a command sent) had its time to. */
const steady = async (ok, ms = 1_500) => {
  for (let i = 0; i < ms / 100; i++) {
    if (!ok()) return false;
    await new Promise((r) => setTimeout(r, 100));
  }
  return ok();
};
const J = JSON.stringify;
/** A command the hub took (it answers `ok: false` with why, when it does not). */
const ok = (out) => assert.notEqual(out?.ok, false, JSON.stringify(out));
/** A button in `within`, by its words. */
const button = (within, words) => `[...${within}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${J(words)})`;
const click = (within, words) => `(${button(within, words)}).click()`;
const CONFIRM = `document.querySelector('.pcf')`;
/** The Settings page on show (UNIFIED_SPEC 7.12, The place): one page at an address, its name `#us-t`. */
const PAGE = `document.querySelector('.us-page')`;
const TITLE = `(document.querySelector('.us-page #us-t')?.textContent ?? '')`;
/** A section of the page by its heading's id (the ledger's `LSection id`). */
const section = (hid) => `document.querySelector('.us-page section[aria-labelledby=${hid}]')`;
/** A ledger row of the page by its name. */
const row = (name) => `[...document.querySelectorAll('.us-page .us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
const rowValue = (name) => `(${row(name)}?.querySelector('.us-row-v')?.textContent ?? '')`;

/** Opens a Settings address (`#/settings/<area>/<path>`, UNIFIED_SPEC 7.12) and waits for its page's name. */
async function openSettings(app, area, ...path) {
  await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: ${J(area)}${path.length ? `, path: ${J(path)}` : ""} } })`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 15_000);
}
/** Waits for the page on show to be the one named. */
const titled = (app, name, ms = 15_000) => app.until(`${TITLE} === ${J(name)}`, ms);

/** Starts an unsent brief as the member does: their words in the composer, then Start (Send on an older screen). */
const startBrief = (words) => `(() => {
  const t = document.querySelector('#msg');
  (t instanceof HTMLTextAreaElement ? Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, ${JSON.stringify(words)}) : (t.value = ${JSON.stringify(words)}));
  t.dispatchEvent(new Event('input', { bubbles: true }));
  const start = document.querySelector('.snd-start') ?? [...document.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Start');
  (start ?? document.querySelector('.comp .snd')).click();
  return true;
})()`;

/** Presses Escape where focus is. */
const escape = (app) => app.run(`(document.activeElement || document.body).dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))`);

/** A node's row in Places' table "Nodes". */
const nodeRow = (name) => `[...document.querySelectorAll('.us-page .nds li.ndr')].find((tr) => tr.querySelector('.pnm .an .one')?.textContent === ${J(name)})`;
/** A machine row's fact by its name (UX-06: Threads, Heartbeat, State), its value's words ("" while it says none). */
const fact = (name, f) => `(${nodeRow(name)}?.querySelector('[data-f=${f}] .ndf-v')?.textContent ?? '')`;
/** A machine's quick action from its row's More: opened, then its item by its name. */
const quickAct = async (app, name, label) => {
  const item = `[...document.querySelectorAll('[role=menuitem]')].find((i) => i.getClientRects().length && i.textContent.trim() === ${J(label)})`;
  await app.until(`!!${nodeRow(name)}?.querySelector('.pac .us-more')`);
  await app.run(`${nodeRow(name)}.querySelector('.pac .us-more').click()`);
  await app.until(`!!${item}`);
  await app.run(`${item}.click()`);
};
/** A machine's page: one ledger (Machine, Work, Access, Screen and files), every row set on the page. */
const NODE = `document.querySelector('.us-page .us-col')`;
/** A section of the page by its name (`LSection`'s `data-sec-name`). */
const named = (name) => `document.querySelector(${J(`.us-page section[data-sec-name="${name}"]`)})`;
/** A machine's Name row opens the one-field sheet (`LText`); `typeName` types in it and `SAVE_NAME` presses Save. They
 *  are two steps, as a person's are: Solid 2 reads lag writes, so a Save pressed in the same task as the typing would
 *  still read the name the sheet opened with (and close it, nothing changed). */
const OPEN_NAME = `(${row("Name")}.querySelector('button.us-row').click(), true)`;
const SHEET_IN = `document.querySelector('.u-sheet .us-solo input')`;
const typeName = (to) => `(() => { const i = ${SHEET_IN}; i.value = ${J(to)}; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`;
const SAVE_NAME = `([...document.querySelectorAll('.u-sheet .u-sheet-f button')].find((b) => b.textContent.trim() === 'Save').click(), true)`;
/** A node's page "Threads" row: what the table's Threads cell says. */
const THREADS = rowValue("Threads");

test("Move hub with no other machine paired: one line says so, never Choose a machine over an empty list", () => {
  const src = readFileSync(resolve(here, "../src/settings/Places.tsx"), "utf8");
  const wiz = src.slice(src.indexOf("function MoveHub("), src.indexOf("export function BuildWithAgent("));
  const guard = wiz.indexOf('<Show when={others().length} fallback={<p class="q pwz-empty">No other machine is paired yet. Choose New machine to pair one for this hub.</p>}>');
  assert.ok(guard > 0, "the empty case is guarded");
  const label = wiz.indexOf("Choose a machine");
  const list = wiz.indexOf('<legend class="sr">Machine to host the hub</legend>');
  const close = wiz.indexOf("</Show>", list);
  // The label and the machines' list are both inside the guard, so neither is drawn when others() is empty.
  assert.ok(guard < label && label < list && list < close, J({ guard, label, list, close }));
  assert.equal(wiz.split("Choose a machine").length, 2, "Choose a machine said once, inside the guard");
  // And the destination's own word still counts what there is: "0 machines paired".
  assert.ok(wiz.includes('sub={plural(others().length, "machine") + " paired"}'));
});

test("Places: the hub and its page, node and hub confirmations, Add node's tokens, and the Move hub wizard", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    // Settings is a place (UNIFIED_SPEC 7.12, Places): the page "Places" (`#/settings/places`), the hub's own page
    // (`.../hub`), a node's (`.../<node>`), a place's (`.../<place>`), "Add node" (`.../add`) and "Move hub" (`.../move`).
    await openSettings(app, "places");
    await app.until(`!!document.querySelector('.us-page #pl-nodes')`);

    step("the hub: its machine and its mode, on Places and on its own page");
    const w = ws(app.hub);
    const nodes = rows(app.hub, "node").filter((n) => !n.revoked);
    const local = nodes.find((n) => n.id === w.local_node);
    const want = local && (local.state ?? "running") === "running" ? "Hub + machine" : "Standalone hub";
    // The words for the mode (7.12, The hub's page): "Hub and node" or "Standalone hub".
    const said = (mode) => (mode === "Hub + machine" ? "Hub and machine" : "Standalone hub");
    const HUBSEC = section("hub-h");
    await app.until(`${HUBSEC}?.querySelector('.us-row-v')?.textContent === ${J(said(want))}`);
    // A container's own hostname (`box-node-…`, a Docker id) is named "Pill hub" (UX-24, placesWords.hubLabel).
    const hubName = (n) => (/^(?:box-node-[0-9a-z-]+|[0-9a-f]{12}|[0-9a-f]{32,64})$/i.test(n.trim()) ? "Pill hub" : n);
    if (w.hub_host?.name) assert.equal(await app.run(`${HUBSEC}.querySelector('.us-row-n').textContent`), hubName(w.hub_host.name));

    step("no Default badge or label on any place; the sections of Places");
    assert.doesNotMatch(await app.run(`${PAGE}.textContent`), /\bDefault\b/, "a Default badge in Places");
    // Updates is an area of its own now (7.12, the list of areas: System holds Places, Devices and Updates), so the old
    // "Updates is never a part of its own" has no counterpart: the hub's page leads to it from "Setup".
    for (const h of ["Hub", "Machines", "Cloud sandboxes"]) assert.ok(await app.run(`[...${PAGE}.querySelectorAll('h2')].some((x) => x.textContent === ${J(h)})`), `no ${h} section`);
    // Heavy jobs go to Cloud sandboxes: there is no Job servers section. ("Other machines" is 7.12's own section now.)
    assert.equal(await app.run(`[...${PAGE}.querySelectorAll('h2')].some((x) => /Job servers/.test(x.textContent))`), false, "a Job servers section");

    await app.run(`${HUBSEC}.querySelector('button.us-row').click()`);
    await titled(app, "Hub");
    const MACHINE = section("hub-m");
    // No guessed power or uptime.
    const hubText = await app.run(`${PAGE}.textContent`);
    assert.doesNotMatch(hubText, /always on|sleeps/i, hubText);
    // Turn off hub is the page's last thing alone, never again beside Pause hub in State.
    assert.ok(await app.run(`!!${button(MACHINE, "Pause hub")} && !${button(MACHINE, "Turn off hub")} && [...${PAGE}.querySelectorAll('button')].filter((b) => b.textContent.trim() === "Turn off hub").length === 1`));
    assert.ok(await app.run(`!!${row("Connection")}?.querySelector('button.us-row')`), "Connection, from the hub's page");

    if (want === "Standalone hub") {
      step("standalone: Run threads here");
      await app.run(click(section("hub-n"), "Run threads here"));
      // The hub runs a node on its machine, or says why it can't (it was started with no node program).
      await app.until(`${MACHINE}.querySelector('.us-row-v')?.textContent === 'Hub and machine' || !!${PAGE}.querySelector('.why')?.textContent`);
      const after = await app.run(`${MACHINE}.querySelector('.us-row-v').textContent`);
      const lw = ws(app.hub);
      const ln = rows(app.hub, "node").find((n) => n.id === lw.local_node);
      assert.equal(after === "Hub and machine", !!ln && (ln.state ?? "running") === "running", `the hub says ${after}: ${J(ln)}`);
    }

    step("Nodes: each machine by its name and OS, its threads, heartbeat and state");
    await openSettings(app, "places");
    await titled(app, "Places");
    await app.until(`document.querySelectorAll('.us-page .nds li.ndr').length > 0`);
    const heads = await app.run(`[...document.querySelector('.us-page .nds li.ndr').querySelectorAll('.ndf-k')].map((t) => t.textContent.trim())`);
    assert.deepEqual(heads.filter((h) => h !== "Threads" && h !== "Heartbeat"), ["State"], `each row's facts say their names: ${J(heads)}`);
    assert.equal(await app.run(`!!document.querySelector('.us-page #pl-nodes table')`), false, "no table");
    const studio = nodes.find((n) => n.name === "Studio server");
    assert.ok(studio, "the demo's Studio server node");
    await app.until(`!!${nodeRow("Studio server")}`);
    await app.until(`${fact("Studio server", "state")} === 'Running'`);
    assert.match(await app.run(`${fact("Studio server", "beat")}`), /^\d+ s ago$|^\d+ min ago$/);
    const home = nodes.find((n) => n.name === "Home server");
    if (home) {
      await app.until(`${fact("Home server", "state")} === 'Offline'`);
      assert.match(await app.run(`${fact("Home server", "beat")}`), /^$|^Seen /, "the State says Offline; the heartbeat only when it was last seen");
      assert.equal(await app.run(`${nodeRow("Home server")}.querySelectorAll('.pac button').length`), 0, "an offline node offers nothing");
    }

    step("a paired node's place on its row: running of its cap, a count alone");
    const studioPlace = () => rows(app.hub, "place").find((p) => p.node === studio.id);
    assert.ok(await settle(() => !!studioPlace()), "the hub gives a paired node its place");
    const cap0 = Number(studioPlace().at_once);
    assert.ok(cap0 >= 1, J(studioPlace()));
    // Its Threads cell says how many run there of how many may, a count alone, no mark beside it.
    await app.until(`/^\\d+ of ${cap0} active$/.test(${fact("Studio server", "threads")})`);
    assert.equal(await app.run(`${nodeRow("Studio server")}.querySelectorAll('[data-f=threads] .ndf-v :not(bdi)').length`), 0, "a mark beside the count (the count itself in its <bdi>)");

    step("a machine's page: one ledger, its sections in order, renamed from its Name row's sheet");
    await app.run(`${nodeRow("Studio server")}.querySelector('.an').click()`);
    await titled(app, "Studio server");
    assert.equal(await app.run(`location.hash`), `#/settings/places/${studio.id}`);
    await app.until(`!!${row("Name")}?.querySelector('button.us-row')`);
    // Every section is the column's own child (its rhythm and hairlines), in this order; nothing of the old details.
    // Its Isolated VMs are an area of their own: here, the Machine section's last row leads to them.
    const secs = await app.run(`[...${NODE}.querySelectorAll(':scope > section.us-sec')].map((x) => x.dataset.secName)`);
    assert.deepEqual(secs, ["Machine", "Work", "Access", "Storage", "Disk cleanup", "Screen and files"], J(secs));
    assert.equal(await app.run(`[...${NODE}.querySelectorAll('section[data-sec-name="Machine"] .us-row-n')].at(-1).textContent`), "Isolated VMs");
    assert.equal(await app.run(`!!${NODE}.querySelector('.ndd, .ndp, .kv, .fld.nrn, .pvm, .set > .lk')`), false, "the old details' markup");
    assert.equal(await app.run(`[...${NODE}.querySelectorAll('section[data-sec-name="Node"]')].length`), 0, "a section named Node");
    assert.equal(await app.run(`${rowValue("Name")}`), "Studio server");
    await app.run(OPEN_NAME);
    await app.until(`${SHEET_IN}?.value === 'Studio server'`);
    await app.run(typeName("Studio box"));
    await new Promise((r) => setTimeout(r, 100));
    await app.run(SAVE_NAME);
    assert.ok(await settle(() => rows(app.hub, "node").find((n) => n.id === studio.id)?.name === "Studio box"), "renamed");
    await titled(app, "Studio box");
    await app.until(`!${SHEET_IN} && ${rowValue("Name")} === 'Studio box'`);
    cmd(app.hub, "node.rename", { node: studio.id, name: "Studio server" });
    await titled(app, "Studio server");

    step("its place on its page: running of its cap, At once set in place, its scheduling, its Work and Access inline");
    await app.until(`/^\\d+ of ${cap0} active$/.test(${THREADS})`);
    const sd = NODE;
    const aoKv = `${named("Work")}?.querySelector('li.pao')`;
    const aoIn = `${aoKv}.querySelector('input')`;
    await app.until(`${aoIn}?.value === ${J(String(cap0))}`);
    // A ledger row: its name on the start edge, the stepper at the row's end and only as wide as it needs.
    const fit = await app.run(`(() => { const r = ${aoKv}.querySelector(':scope > .us-row'), st = ${aoIn}.closest('.nst'), e = st.parentElement; const a = r.getBoundingClientRect(), b = st.getBoundingClientRect(); return { inEnd: e.matches('.us-row-e'), name: r.querySelector('.us-row-n')?.textContent.trim(), w: Math.round(b.width), row: Math.round(a.width), gap: Math.round(a.right - b.right) }; })()`);
    assert.ok(fit.inEnd && fit.name === "At once" && fit.w < 200 && fit.w < fit.row / 2 && fit.gap <= 1, J(fit));
    // The Roles page's stepper (ui-sdk number-input): a numeric text field between − and +, in the same pill.
    assert.deepEqual(await app.run(`({ mode: ${aoIn}.inputMode, stepper: !!${aoIn}.closest('.nst'), steps: ${aoKv}.querySelectorAll('.nst .nst-b').length })`), { mode: "numeric", stepper: true, steps: 2 });
    assert.equal(await app.run(`document.getElementById(${aoIn}.getAttribute('aria-labelledby'))?.textContent.trim()`), "At once", "the field is named by its label");
    const typeCap = (v, end = "blur") =>
      app.run(`(() => { const i = ${aoIn}; i.focus(); i.value = ${J(String(v))}; i.dispatchEvent(new Event('input', { bubbles: true })); ${end === "blur" ? "i.blur()" : end === "enter" ? "i.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))" : "i.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))"}; })()`);
    // Enter sends it, and the row's count follows.
    await typeCap(cap0 + 3, "enter");
    assert.ok(await settle(() => Number(studioPlace()?.at_once) === cap0 + 3), `At once: ${J(studioPlace())}`);
    await app.until(`/^\\d+ of ${cap0 + 3} active$/.test(${THREADS}) && ${aoIn}.value === ${J(String(cap0 + 3))}`);
    // Escape takes back what was typed; nothing is sent.
    await typeCap(cap0 + 40, "escape");
    assert.equal(await app.run(`${aoIn}.value`), String(cap0 + 3));
    // Out of range, or not a whole number: said, the field shows the place's own again, and nothing is sent.
    const WHOLE = "A whole number from 1 to 999";
    for (const bad of [0, 1.5, 1000]) {
      await typeCap(bad);
      await app.until(`${aoKv}.querySelector('.why')?.textContent === ${J(WHOLE)} && ${aoIn}.value === ${J(String(cap0 + 3))}`);
      // The hub takes 1000: had it been sent, the record would move within this wait.
      assert.ok(await steady(() => Number(studioPlace()?.at_once) === cap0 + 3), `${bad} was sent: ${J(studioPlace())}`);
    }
    // Typing again clears what was said; blur sends it too.
    await typeCap(cap0 + 1);
    assert.ok(await settle(() => Number(studioPlace()?.at_once) === cap0 + 1), `At once: ${J(studioPlace())}`);
    await app.until(`!${aoKv}.querySelector('.why') && ${aoIn}.value === ${J(String(cap0 + 1))}`);

    step("At once steps as a role's does: + and − kept on release, − off at 1, the same in Dark and Light");
    const fewerCap = `${aoKv}.querySelector('[aria-label="Fewer threads at once on Studio server"]')`;
    const moreCap = `${aoKv}.querySelector('[aria-label="More threads at once on Studio server"]')`;
    /** A real press and release, as a mouse makes them. */
    const press = async (sel) => {
      await app.run(`${sel}.scrollIntoView({ block: 'center' })`);
      const at = await app.run(`(() => { const r = ${sel}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y });
      await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: at.x, y: at.y, button: "left", buttons: 1, clickCount: 1 });
      await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: at.x, y: at.y, button: "left", buttons: 0, clickCount: 1 });
    };
    await press(moreCap);
    assert.ok(await settle(() => Number(studioPlace()?.at_once) === cap0 + 2), `+ kept: ${J(studioPlace())}`);
    await app.until(`${aoIn}.value === ${J(String(cap0 + 2))} && /^\\d+ of ${cap0 + 2} active$/.test(${THREADS})`);
    await press(fewerCap);
    assert.ok(await settle(() => Number(studioPlace()?.at_once) === cap0 + 1), `− kept: ${J(studioPlace())}`);
    await app.until(`${aoIn}.value === ${J(String(cap0 + 1))} && !${aoKv}.querySelector('.why')`);
    const placeId = studioPlace().id;
    const clientCap = `Number(__pill.the().row("place", ${J(placeId)})?.at_once)`;
    /** The client holds `n` as the hub saved it: its row at `n`, at (or past) the hub's revision as it is now, and no
     * longer drawn ahead of an answer. Sync draws a `place.update` ahead at once (predict.ts) at the row's old revision,
     * so `clientCap` alone is true before the write's answer and echo are in, while At once still has it out and holds
     * any step made then behind it (only the latest); and an echo landing before its answer leaves the row drawn ahead
     * for that moment. A step whose sends are counted waits on this, so the one before it is never still out. */
    const clientHolds = (n) => `(${clientCap} === ${n} && Number(__pill.the().row("place", ${J(placeId)})?.rev) >= ${Number(studioPlace().rev)} && !__pill.the().pending("place", ${J(placeId)}))`;
    const WHY_NOW = `(${aoKv}.querySelector('.why')?.textContent ?? '')`;
    await app.until(`${clientHolds(cap0 + 1)}`);
    // Each At once send, with the rev it was made against (B54's expect). While `gate` holds (until `openGate`), each
    // one waits in the client before it goes: its echo cannot come back before the test lets it.
    await app.run(`(() => { const p = __pill.the(); if (!p.__aoSpy) { p.__aoSpy = true; const o = p.send.bind(p); p.send = (n, a, x) => { if (n === 'place.update' && a && 'at_once' in a) { window.__aoSent.push({ at_once: a.at_once, rev: x?.expect?.[0]?.rev ?? null }); const g = window.__aoGate; if (g) return { id: 'gated', answer: g.then(() => o(n, a, x).answer) }; } return o(n, a, x); }; } window.__aoSent = []; })()`);
    const gate = () => app.run(`void (window.__aoGate = new Promise((r) => (window.__aoOpen = r)))`);
    const openGate = () => app.run(`(() => { const o = window.__aoOpen; window.__aoGate = null; window.__aoOpen = null; o?.(); })()`);

    // Two steps in one round trip: the second waits for the first one's echo and goes against the rev it brought, so
    // neither is refused as changed elsewhere.
    /** Real presses and releases sent back to back, none waiting for the one before: well inside one round trip. */
    const quick = async (sel, times) => {
      await app.run(`${sel}.scrollIntoView({ block: 'center' })`);
      const at = await app.run(`(() => { const r = ${sel}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at });
      const all = [];
      for (let k = 0; k < times; k++) {
        all.push(app.send("Input.dispatchMouseEvent", { type: "mousePressed", ...at, button: "left", buttons: 1, clickCount: 1 }));
        all.push(app.send("Input.dispatchMouseEvent", { type: "mouseReleased", ...at, button: "left", buttons: 0, clickCount: 1 }));
      }
      await Promise.all(all);
      // What the client had of the place once the presses were in: the first one's echo not back yet is the race.
      return app.run(clientCap);
    };
    const raced = await quick(moreCap, 2);
    console.log(`step: two quick + steps: the client had ${raced} when both were in (${raced === cap0 + 1 ? "before" : "after"} the first one's echo)`);
    assert.ok(await settle(() => Number(studioPlace()?.at_once) === cap0 + 3), `two quick + steps: ${J(studioPlace())}`);
    await app.until(`${aoIn}.value === ${J(String(cap0 + 3))} && ${clientHolds(cap0 + 3)}`);
    assert.equal(await app.run(WHY_NOW), "", "two quick + steps said changed elsewhere");
    const twice = await app.run(`window.__aoSent`);
    assert.deepEqual(twice.map((x) => x.at_once), [cap0 + 2, cap0 + 3], J(twice));
    assert.ok(twice[1].rev > twice[0].rev, `the held step went against the first one's rev: ${J(twice)}`);

    // A step, then leaving the field before its echo: the step is sent once, never again as if typed.
    await app.run(`window.__aoSent = []`);
    await app.run(`${aoIn}.focus()`);
    await quick(moreCap, 1);
    const racedTab = await app.run(`(() => { const had = ${clientCap}; ${aoIn}.blur(); return had; })()`);
    console.log(`step: + then Tab: the client had ${racedTab} when the field was left (${racedTab === cap0 + 3 ? "before" : "after"} the echo)`);
    assert.ok(await settle(() => Number(studioPlace()?.at_once) === cap0 + 4), `+ then Tab: ${J(studioPlace())}`);
    await app.until(`${aoIn}.value === ${J(String(cap0 + 4))} && ${clientHolds(cap0 + 4)}`);
    assert.ok(await steady(() => Number(studioPlace()?.at_once) === cap0 + 4), J(studioPlace()));
    assert.equal(await app.run(WHY_NOW), "", "+ then Tab said changed elsewhere");
    assert.deepEqual((await app.run(`window.__aoSent`)).map((x) => x.at_once), [cap0 + 4], "+ then Tab sent the step again");

    // A step from text this would not keep (emptied, 0, 1000) starts from the kept number: never ui-sdk's 1 or 999.
    for (const [text, way, want] of [["", moreCap, cap0 + 5], ["1000", moreCap, cap0 + 6], ["0", fewerCap, cap0 + 5]]) {
      await app.run(`(() => { const i = ${aoIn}; i.focus(); i.value = ${J(text)}; i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
      await press(way);
      assert.ok(await settle(() => Number(studioPlace()?.at_once) === want), `${J(text)} then a step: ${J(studioPlace())}`);
      await app.until(`${aoIn}.value === ${J(String(want))} && ${clientHolds(want)}`);
      assert.equal(await app.run(WHY_NOW), "", `${J(text)} then a step said something`);
    }
    // Home and End move the caret, as in any text field: never At once to 1 or 999.
    const key = async (k, vk) => {
      for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: k, code: k, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk });
    };
    await app.run(`${aoIn}.focus()`);
    for (const [k, vk, caret] of [["Home", 36, 0], ["End", 35, String(cap0 + 5).length]]) {
      await key(k, vk);
      assert.ok(await steady(() => Number(studioPlace()?.at_once) === cap0 + 5), `${k} set At once: ${J(studioPlace())}`);
      assert.deepEqual(await app.run(`[${aoIn}.value, ${aoIn}.selectionStart, ${aoIn}.selectionEnd]`), [String(cap0 + 5), caret, caret], k);
    }
    await app.run(`${aoIn}.blur()`);
    assert.ok(await steady(() => Number(studioPlace()?.at_once) === cap0 + 5), `leaving the field sent: ${J(studioPlace())}`);
    assert.equal(await app.run(WHY_NOW), "");

    step("At once stepped by a finger's tap or a click with no press behind it: kept at once, sent once");
    // ui-sdk steps a tap on its release and a press-less click as it lands, and commits in that same event: each is
    // sent here, once, and never again by its own commit or by leaving the field.
    /** A finger's tap, as CDP makes one with touch on: pointerdown and pointerup with pointerType touch. */
    const tap = async (sel) => {
      await app.run(`${sel}.scrollIntoView({ block: 'center' })`);
      const at = await app.run(`(() => { const r = ${sel}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: at.x, y: at.y, id: 1 }] });
      await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    };
    /** Stepped to `want` by `how`: the place holds it, the field and the client show it, and only it was sent. */
    const keptOnce = async (how, want) => {
      assert.ok(await settle(() => Number(studioPlace()?.at_once) === want), `${how}: ${J(studioPlace())}`);
      await app.until(`${aoIn}.value === ${J(String(want))} && ${clientHolds(want)}`);
      assert.ok(await steady(() => Number(studioPlace()?.at_once) === want), `${how} moved on: ${J(studioPlace())}`);
      assert.deepEqual((await app.run(`window.__aoSent`)).map((x) => x.at_once), [want], `${how} sent`);
      assert.equal(await app.run(WHY_NOW), "", `${how} said something`);
      await app.run(`window.__aoSent = []`);
    };
    await app.run(`window.__aoSent = []`);
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    try {
      assert.equal(await app.run(`(() => { let t; const h = (e) => (t = e.pointerType); ${moreCap}.addEventListener('pointerup', h, { once: true }); window.__aoTap = () => t; })()`), undefined);
      await tap(moreCap);
      assert.equal(await app.run(`window.__aoTap()`), "touch", "the tap was no finger's");
      await keptOnce("a tap on +", cap0 + 6);
      await tap(fewerCap);
      await keptOnce("a tap on −", cap0 + 5);
      // Typed, then a tap on + before leaving the field: the step from what was typed is sent, never the typed number.
      await app.run(`(() => { const i = ${aoIn}; i.focus(); i.value = ${J(String(cap0 + 7))}; i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
      await tap(moreCap);
      await app.run(`${aoIn}.blur()`);
      await keptOnce("typed then a tap on +", cap0 + 8);
    } finally {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
    }
    // A click with no press behind it (`detail` 0): a key on − or +, a screen reader, or a script.
    await app.run(`${moreCap}.click()`);
    await keptOnce("a press-less click on +", cap0 + 9);
    await app.run(`${fewerCap}.click()`);
    await keptOnce("a press-less click on −", cap0 + 8);

    step("At once: typed then a press-less click, a tap back onto the kept number, and two taps in one round trip (#24894 Note 1)");
    // Typed, then a press-less click on +: the step from what was typed is sent, once, never the typed number; leaving
    // the field sends nothing.
    const typeIn = (v) => app.run(`(() => { const i = ${aoIn}; i.focus(); i.value = ${J(String(v))}; i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await typeIn(cap0 + 10);
    await app.run(`${moreCap}.click()`);
    await app.run(`${aoIn}.blur()`);
    await keptOnce("typed then a press-less click on +", cap0 + 11);
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    try {
      // The place at N, N−1 typed, then a tap on +: back on N, so nothing is sent, on the tap or on leaving the field.
      await typeIn(cap0 + 10);
      await tap(moreCap);
      await app.until(`${aoIn}.value === ${J(String(cap0 + 11))}`);
      await app.run(`${aoIn}.blur()`);
      assert.ok(await steady(() => Number(studioPlace()?.at_once) === cap0 + 11), `typed N−1 then a tap on + moved it: ${J(studioPlace())}`);
      assert.deepEqual(await app.run(`window.__aoSent`), [], "typed N−1 then a tap on + sent");
      assert.deepEqual(await app.run(`[${aoIn}.value, ${WHY_NOW}]`), [String(cap0 + 11), ""]);
      // Two taps inside one round trip (the first one's echo held back): the second waits as the held step and goes
      // once that echo is in, against the rev it brought.
      await gate();
      await tap(moreCap);
      await tap(moreCap);
      await app.until(`${aoIn}.value === ${J(String(cap0 + 13))}`);
      assert.deepEqual((await app.run(`window.__aoSent`)).map((x) => x.at_once), [cap0 + 12], "the second tap went before the first one's echo");
      await openGate();
      assert.ok(await settle(() => Number(studioPlace()?.at_once) === cap0 + 13), `two taps in one round trip: ${J(studioPlace())}`);
      await app.until(`${aoIn}.value === ${J(String(cap0 + 13))} && ${clientHolds(cap0 + 13)}`);
      const tapped = await app.run(`window.__aoSent`);
      assert.deepEqual(tapped.map((x) => x.at_once), [cap0 + 12, cap0 + 13], J(tapped));
      assert.ok(tapped[1].rev > tapped[0].rev, `the held tap went against the first one's rev: ${J(tapped)}`);
      assert.equal(await app.run(WHY_NOW), "", "two taps in one round trip said something");
      await app.run(`window.__aoSent = []`);
    } finally {
      await openGate();
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
    }

    step("At once on a busy phone: a tap whose lift is heard late is one step, a swipe heard late none, never down to 1");
    // ui-sdk steps again every 60 ms from 400 ms after the press until the page hears the release, which carries when
    // the finger really left (60 ms after the press here).
    // `meanwhile` runs before that, once a hold down to 1 repeats no more: ui-sdk's last repeat is 60 ms behind the step
    // that got there, and would step on from a number set before it (the page's own clock fires that repeat first).
    const heardLate = async (sel, stepped, how = "touchEnd", meanwhile) => {
      await app.run(`${sel}.scrollIntoView({ block: 'center' })`);
      const at = await app.run(`(() => { const r = ${sel}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, id: 1 }; })()`);
      const down = Date.now() / 1000;
      await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at], timestamp: down });
      await app.until(stepped, 20_000);
      if (meanwhile) {
        await app.run(`new Promise((r) => setTimeout(() => r(true), 200))`);
        await meanwhile();
      }
      await app.send("Input.dispatchTouchEvent", { type: how, touchPoints: [], timestamp: down + 0.06 });
    };
    const swipedLate = (sel, stepped, meanwhile) => heardLate(sel, stepped, "touchCancel", meanwhile);
    /** A finger's press the page makes itself, on the button's own listeners: Chrome turns a real finger's move into a
     *  scroll, so it cannot be made to move and then lift. `early` moves are heard at once, `late` ones and `end` once
     *  `stepped`; each `[at, x]`, x px right of the middle, `at` ms after the press by the finger (null: as heard). */
    const fingerOn = async (sel, { early = [], late = [], stepped, end }) => {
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
      await app.run(`(() => { for (const [at, x] of ${J(late)}) window.__finger('pointermove', at, x); window.__finger(${J(end[0])}, ${J(end[1] ?? null)}, ${J([...early, ...late].at(-1)?.[1] ?? 0)}); })()`);
    };
    /** The place at `n`, set elsewhere, and nothing sent from here yet. */
    const placeAt = async (n) => {
      await app.run(`${aoIn}.blur()`);
      ok(cmd(app.hub, "place.update", { place: studioPlace().id, at_once: n }));
      await app.until(`${aoIn}.value === ${J(String(n))} && ${clientHolds(n)}`);
      await app.run(`window.__aoSent = []`);
    };
    /** The field at `n` again, the place still at `cap`, and nothing sent. */
    const untouched = async (how, n, cap = n) => {
      await app.until(`${aoIn}.value === ${J(String(n))}`);
      assert.ok(await steady(() => Number(studioPlace()?.at_once) === cap), `${how} moved it: ${J(studioPlace())}`);
      assert.deepEqual(await app.run(`[window.__aoSent, ${aoIn}.value, ${WHY_NOW}]`), [[], String(n), ""], how);
    };
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    try {
      await placeAt(3);
      await heardLate(fewerCap, `${aoIn}.value === '1'`);
      await keptOnce("a late tap on −", 2);
      await heardLate(moreCap, `Number(${aoIn}.value) >= 5`);
      await keptOnce("a late tap on +", 3);
      await swipedLate(fewerCap, `${aoIn}.value === '1'`);
      await untouched("a late swipe from −", 3);
      await swipedLate(moreCap, `Number(${aoIn}.value) >= 5`);
      await untouched("a late swipe from +", 3);
      // A swipe still on the button, only its cancel late; and a finger that slid off − and lifted there.
      await fingerOn(fewerCap, { early: [[null, 14], [null, 18]], stepped: `${aoIn}.value === '1'`, end: ["pointercancel", 700] });
      await untouched("a swipe whose cancel alone was late", 3);
      await fingerOn(fewerCap, { late: [[60, 60]], stepped: `${aoIn}.value === '1'`, end: ["pointerup", 90] });
      await untouched("a slide off −", 3);
      // Set to 9 elsewhere while − is held from 3: a late swipe never puts the 3 back.
      await swipedLate(fewerCap, `${aoIn}.value === '1'`, async () => {
        ok(cmd(app.hub, "place.update", { place: studioPlace().id, at_once: 9 }));
        await app.until(`${aoIn}.value === '9' && ${clientHolds(9)}`);
      });
      await untouched("set elsewhere under a late swipe", 9);
      // A 4 sent and refused while − is held from it: a late swipe never sends that 4 again.
      await placeAt(3);
      await app.run(`void (window.__aoGate = new Promise((_, no) => (window.__aoRefuse = no)))`);
      await tap(moreCap);
      await app.until(`window.__aoSent.length === 1 && ${aoIn}.value === '4'`);
      await swipedLate(fewerCap, `${aoIn}.value === '1'`, async () => {
        await app.run(`(() => { window.__aoGate = null; window.__aoRefuse(new Error('refused by the test')); })()`);
        await app.until(`${aoIn}.value === '3' && ${WHY_NOW} !== ''`);
      });
      await app.until(`${aoIn}.value === '3'`);
      assert.ok(await steady(() => Number(studioPlace()?.at_once) === 3), `a refused step under a late swipe: ${J(studioPlace())}`);
      assert.deepEqual((await app.run(`window.__aoSent`)).map((x) => x.at_once), [4], "a refused step was sent again");
      await placeAt(3);
      // 7 typed and not left: a late tap steps from it; a late swipe leaves it typed, sent on leaving the field.
      await typeIn(7);
      await heardLate(moreCap, `Number(${aoIn}.value) >= 10`);
      await keptOnce("typed then a late tap on +", 8);
      await typeIn(5);
      await swipedLate(fewerCap, `${aoIn}.value === '1'`);
      await untouched("typed then a late swipe from −", 5, 8);
      await app.run(`${aoIn}.blur()`);
      await keptOnce("leaving the field after a late swipe", 5);
      // 3 typed over 1, then a late tap on − stepped back to 1: no change to ui-sdk, which commits nothing.
      await placeAt(1);
      await typeIn(3);
      await heardLate(fewerCap, `${aoIn}.value === '1'`);
      await keptOnce("typed then a late tap on − back to where it began", 2);
      // Emptied: a step from there is sent as it lands, and a late swipe takes it back.
      await typeIn("");
      await swipedLate(moreCap, `${aoIn}.value === '3'`);
      await app.until(`${aoIn}.value === '2' && window.__aoSent.length === 2`);
      assert.ok(await settle(() => Number(studioPlace()?.at_once) === 2), `emptied then a late swipe: ${J(studioPlace())}`);
      await app.until(clientHolds(2));
      assert.deepEqual((await app.run(`window.__aoSent`)).map((x) => x.at_once), [3, 2], "emptied then a late swipe sent");
      // A finger that stays still repeats, and its last number is sent once.
      await placeAt(3);
      await app.run(`${moreCap}.scrollIntoView({ block: 'center' })`);
      const still = await app.run(`(() => { const r = ${moreCap}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, id: 1 }; })()`);
      await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [still] });
      await app.until(`Number(${aoIn}.value) >= 6`, 20_000);
      await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      await app.until(`window.__aoSent.length > 0`);
      const heldTo = Number(await app.run(`${aoIn}.value`));
      assert.ok(heldTo >= 6, `a finger held on +: ${heldTo}`);
      await keptOnce("a finger held on +", heldTo);
      await placeAt(cap0 + 13);
    } finally {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
    }

    step("At once: its own echo landing under a key or a press still down leaves the field as it is, and the step is kept on release");
    // Each step's echo is held back until the next key or press is down, then let in: before, the field went back to
    // the echoed number under it, and ui-sdk's commit on release kept nothing (a fast double-click on + added 1).
    const arrowUp = (type) => app.send("Input.dispatchKeyEvent", { type, key: "ArrowUp", code: "ArrowUp", windowsVirtualKeyCode: 38, nativeVirtualKeyCode: 38 });
    /** The client has had that echo, and its effects have run. Its own send opened by the gate is drawn ahead at once
     * (predict.ts), so `clientCap` alone is true before the echo: the hub holds `v` first, then `clientHolds` waits on the
     * revision that write brought, so even a slow run has the echo land under the key or press still down. */
    const echoIn = async (v) => {
      assert.ok(await settle(() => Number(studioPlace()?.at_once) === v), `the hub never took ${v}: ${J(studioPlace())}`);
      await app.until(clientHolds(v));
      await new Promise((r) => setTimeout(r, 150));
    };
    await app.run(`${aoIn}.focus()`);
    await gate();
    try {
      await arrowUp("rawKeyDown");
      await arrowUp("keyUp");
      await app.until(`window.__aoSent.length === 1`);
      await arrowUp("rawKeyDown");
      await app.until(`${aoIn}.value === ${J(String(cap0 + 15))}`);
      await openGate();
      await echoIn(cap0 + 14);
      assert.equal(await app.run(`${aoIn}.value`), String(cap0 + 15), "its own echo put the field back under ↑ still down");
      await arrowUp("keyUp");
    } finally {
      await openGate();
    }
    assert.ok(await settle(() => Number(studioPlace()?.at_once) === cap0 + 15), `↑ down as its own echo came: ${J(studioPlace())}`);
    await app.until(`${aoIn}.value === ${J(String(cap0 + 15))} && ${clientHolds(cap0 + 15)}`);
    await app.run(`${aoIn}.blur()`);
    assert.ok(await steady(() => Number(studioPlace()?.at_once) === cap0 + 15), `↑ then leaving the field: ${J(studioPlace())}`);
    assert.deepEqual((await app.run(`window.__aoSent`)).map((x) => x.at_once), [cap0 + 14, cap0 + 15], "↑ ↑ with its own echo under the second");
    assert.equal(await app.run(WHY_NOW), "", "↑ ↑ said something");
    // The mouse: + pressed and released, then pressed again (a double-click's second press), its echo landing under it.
    await app.run(`window.__aoSent = []`);
    await app.run(`${moreCap}.scrollIntoView({ block: 'center' })`);
    const moreAt = await app.run(`(() => { const r = ${moreCap}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    /** The lowest number the field showed from the gate opening to the release, read in the page: every write to its
     * value (ui-sdk's and Solid's) and every frame. Held past ui-sdk's 400 ms, + steps again by itself, so a field put
     * back under the press by its own echo and stepped up again would end where a field never put back does: only
     * the lowest it showed tells them apart (#31746 M1). */
    const watchLow = () =>
      app.run(`(() => { const el = ${aoIn}; const d = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value"); const note = (v) => { const n = Number(v); if (String(v).trim() !== "" && Number.isFinite(n)) window.__aoLow = Math.min(window.__aoLow, n); }; window.__aoLow = Number(d.get.call(el)); window.__aoLowEl = el; Object.defineProperty(el, "value", { configurable: true, get() { return d.get.call(this); }, set(v) { d.set.call(this, v); note(v); } }); window.__aoLowOn = true; const tick = () => { if (!window.__aoLowOn) return; note(d.get.call(el)); requestAnimationFrame(tick); }; requestAnimationFrame(tick); })()`);
    const lowSeen = () => app.run(`(() => { window.__aoLowOn = false; const el = window.__aoLowEl; window.__aoLowEl = null; if (el) delete el.value; return window.__aoLow ?? null; })()`);
    let under;
    let low = null;
    await gate();
    try {
      await press(moreCap);
      await app.until(`window.__aoSent.length === 1`);
      await app.send("Input.dispatchMouseEvent", { type: "mousePressed", ...moreAt, button: "left", buttons: 1, clickCount: 2 });
      await app.until(`${aoIn}.value === ${J(String(cap0 + 17))}`);
      await watchLow();
      await openGate();
      await echoIn(cap0 + 16);
      // Held past ui-sdk's 400 ms, + steps again by itself: the field may be further on, never back.
      under = await app.run(`({ value: Number(${aoIn}.value), held: ${moreCap}.hasAttribute('data-held') })`);
      low = await lowSeen();
      await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", ...moreAt, button: "left", buttons: 0, clickCount: 2 });
    } finally {
      await openGate();
      if (low === null) await lowSeen().catch(() => null);
    }
    console.log(`step: + pressed again as its own echo came: ${J({ ...under, low })}`);
    assert.ok(low >= cap0 + 17, `its own echo put the field back under + still down (the lowest it showed: ${low}): ${J(under)}`);
    if (under.held) assert.ok(under.value >= cap0 + 17, `its own echo put the field back under a held +: ${J(under)}`);
    else assert.equal(under.value, cap0 + 17, "its own echo put the field back under + still down");
    const pressedTo = Number(await app.run(`${aoIn}.value`));
    assert.ok(pressedTo >= cap0 + 17, `the field after release: ${pressedTo}`);
    assert.ok(await settle(() => Number(studioPlace()?.at_once) === pressedTo), `+ + as its own echo came: ${J(studioPlace())}, the field ${pressedTo}`);
    await app.until(`${aoIn}.value === ${J(String(pressedTo))} && ${clientHolds(pressedTo)}`);
    await app.run(`${aoIn}.blur()`);
    assert.ok(await steady(() => Number(studioPlace()?.at_once) === pressedTo), J(studioPlace()));
    assert.deepEqual((await app.run(`window.__aoSent`)).map((x) => x.at_once), [cap0 + 16, pressedTo], "+ + with its own echo under the second press");
    assert.equal(await app.run(WHY_NOW), "", "+ + said something");

    // Changed elsewhere while its own step is out and another waits behind it: that is no echo of its own. The field
    // shows the new number and says so, the held step is dropped, and the step out is refused by the hub.
    ok(cmd(app.hub, "place.update", { place: studioPlace().id, at_once: cap0 + 20 }));
    await app.until(`${aoIn}.value === ${J(String(cap0 + 20))} && ${clientHolds(cap0 + 20)}`);
    await app.run(`window.__aoSent = []`);
    await gate();
    try {
      await app.run(`${moreCap}.click()`);
      await app.run(`${moreCap}.click()`);
      await app.until(`${aoIn}.value === ${J(String(cap0 + 22))} && window.__aoSent.length === 1`);
      ok(cmd(app.hub, "place.update", { place: studioPlace().id, at_once: cap0 + 30 }));
      await app.until(`${clientCap} === ${cap0 + 30} && ${aoIn}.value === ${J(String(cap0 + 30))} && ${WHY_NOW} === 'Changed elsewhere. Try again.'`);
      await openGate();
    } finally {
      await openGate();
    }
    assert.ok(await steady(() => Number(studioPlace()?.at_once) === cap0 + 30), `overwritten: ${J(studioPlace())}`);
    assert.deepEqual(await app.run(`[${aoIn}.value, ${WHY_NOW}]`), [String(cap0 + 30), "Changed elsewhere. Try again."]);
    assert.deepEqual((await app.run(`window.__aoSent`)).map((x) => x.at_once), [cap0 + 21], "the held step went after a change elsewhere");

    // Refused as typed while its own step is out: the field shows that step (never the number before it), and its echo
    // leaves it there.
    await app.run(`window.__aoSent = []`);
    await gate();
    try {
      await app.run(`${moreCap}.click()`);
      await app.until(`window.__aoSent.length === 1`);
      await typeCap(0);
      await app.until(`${WHY_NOW} === ${J(WHOLE)} && ${aoIn}.value === ${J(String(cap0 + 31))}`);
      await openGate();
      await echoIn(cap0 + 31);
      assert.deepEqual(await app.run(`[${aoIn}.value, ${WHY_NOW}]`), [String(cap0 + 31), WHOLE], "refused while its own step was out");
    } finally {
      await openGate();
    }
    assert.ok(await steady(() => Number(studioPlace()?.at_once) === cap0 + 31), `refused while its own step was out: ${J(studioPlace())}`);
    assert.deepEqual((await app.run(`window.__aoSent`)).map((x) => x.at_once), [cap0 + 31], "0 was sent");

    // Typed while its own step is out: its echo leaves what is typed (no conflict, nothing said), and leaving the field
    // sends it against the row that echo brought.
    await app.run(`window.__aoSent = []`);
    await app.run(`${aoIn}.focus()`);
    await gate();
    try {
      await app.run(`${moreCap}.click()`);
      await app.until(`window.__aoSent.length === 1`);
      await typeIn(cap0 + 40);
      await openGate();
      await echoIn(cap0 + 32);
      assert.deepEqual(await app.run(`[${aoIn}.value, ${WHY_NOW}, document.activeElement === ${aoIn}]`), [String(cap0 + 40), "", true], "its own echo dropped what was typed");
    } finally {
      await openGate();
    }
    await app.run(`${aoIn}.blur()`);
    assert.ok(await settle(() => Number(studioPlace()?.at_once) === cap0 + 40), `typed as its own echo came: ${J(studioPlace())}`);
    await app.until(`${aoIn}.value === ${J(String(cap0 + 40))} && ${clientHolds(cap0 + 40)}`);
    const typedSends = await app.run(`window.__aoSent`);
    assert.deepEqual(typedSends.map((x) => x.at_once), [cap0 + 32, cap0 + 40], J(typedSends));
    assert.ok(typedSends[1].rev > typedSends[0].rev, `what was typed went against the echo's rev: ${J(typedSends)}`);
    assert.equal(await app.run(WHY_NOW), "", "typed as its own echo came said something");
    await app.run(`window.__aoSent = []`);
    // Back to where the steps below begin.
    ok(cmd(app.hub, "place.update", { place: studioPlace().id, at_once: cap0 + 5 }));
    await app.until(`${aoIn}.value === ${J(String(cap0 + 5))} && ${clientHolds(cap0 + 5)}`);

    // A place runs at least one: − is off at 1 and a press there sends nothing.
    ok(cmd(app.hub, "place.update", { place: studioPlace().id, at_once: 1 }));
    await app.until(`${aoIn}.value === '1' && ${fewerCap}.disabled && ${fewerCap}.hasAttribute('data-disabled') && !${moreCap}.disabled`);
    await press(fewerCap);
    assert.ok(await steady(() => Number(studioPlace()?.at_once) === 1), `− at 1 sent: ${J(studioPlace())}`);
    // Dark and Light: the number reads against its pill, and the steps stand out from it.
    const contrast = `(() => {
      const rgb = (c) => (c.match(/[\\d.]+/g) || []).map(Number);
      const lum = ([r, g, b]) => { const f = (v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }; return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b); };
      const ratio = (a, b) => { const [x, y] = [lum(rgb(a)), lum(rgb(b))].sort((p, q) => q - p); return Math.round(((x + 0.05) / (y + 0.05)) * 10) / 10; };
      const pill = ${aoIn}.closest('.nst'), bg = getComputedStyle(pill).backgroundColor;
      return { bg, alpha: rgb(bg)[3] ?? 1, text: ratio(getComputedStyle(${aoIn}).color, bg), step: ratio(getComputedStyle(${moreCap}).color, bg) };
    })()`;
    await app.run(`window.__mode0 = [document.documentElement, ...document.querySelectorAll('.scr')].map((e) => [e, e.getAttribute('data-mode')])`);
    for (const mode of ["ink", "paper"]) {
      await app.run(`document.documentElement.dataset.mode = ${J(mode)}; document.querySelectorAll('.scr').forEach((s) => (s.dataset.mode = ${J(mode)}))`);
      await new Promise((r) => setTimeout(r, 300));
      const c = await app.run(contrast);
      assert.ok(c.alpha === 1 && c.text >= 4.5 && c.step >= 3, `${mode}: ${J(c)}`);
    }
    await app.run(`window.__mode0.forEach(([e, m]) => (m === null ? e.removeAttribute('data-mode') : e.setAttribute('data-mode', m)))`);
    ok(cmd(app.hub, "place.update", { place: studioPlace().id, at_once: cap0 + 1 }));
    await app.until(`${aoIn}.value === ${J(String(cap0 + 1))}`);
    // Its scheduling, as a place's row says it; Version sits under Machine. No Updates row: a place's `updates` was
    // never wired (a harness's version is Models' Installation, the fleet's Settings → Updates).
    const kvText = (k) => rowValue(k);
    const fullWords = { queue: "Queue", next: "Next place", queue_then_next: "Queue, then next place" }[studioPlace().when_full?.then ?? "queue"];
    assert.ok((await app.run(kvText("When full"))).startsWith(fullWords), await app.run(kvText("When full")));
    assert.equal(await app.run(`!!${row("Updates")}`), false, "the dead Updates row is back");
    const order = await app.run(`[...${sd}.querySelectorAll('.us-rows > li .us-row-n')].map((k) => k.textContent.trim())`);
    const machineRows = await app.run(`[...${named("Machine")}.querySelectorAll('.us-rows > li .us-row-n')].map((k) => k.textContent.trim())`);
    // System only once the machine said one (UX-24, #32919): a health place carries no `os` (`PlaceHealth`), so the
    // hub's node row alone decides. The demo's Studio server says none, so its row is left out, never "Not said"; a
    // machine that says one is the test "Places: a machine that says its system" below.
    const studioOs = String(rows(app.hub, "node").find((x) => x.id === studio.id)?.os ?? "");
    assert.deepEqual(machineRows.filter((x) => x !== "Hub" && x !== "Version"), ["Name", "State", "Threads", ...(studioOs ? ["System"] : []), "Isolated VMs"], J(machineRows));
    if (studioOs) assert.equal(await app.run(rowValue("System")), studioOs);
    else assert.equal(await app.run(`${named("Machine")}.textContent.includes("Not said")`), false, "System said as Not said");
    if (machineRows.includes("Version")) assert.equal(machineRows.at(-1), "Version", J(machineRows));
    // Its place's Work, every row set right here (the hub made the place for the node, so it has no name of its own).
    const workRows = () => app.run(`[...${named("Work")}.querySelectorAll('.us-rows > li .us-row-n')].map((k) => k.textContent.trim())`);
    const wantWork = ["At once", "When full", ...(studioPlace().when_full?.then === "queue_then_next" ? ["Wait, minutes"] : []), "Idle timeout (min)"];
    assert.deepEqual(await workRows(), wantWork);
    assert.ok(!order.includes("Updates"), J(order));
    // Who uses it, set right here as well: the ledger's choices and lists, never a one-line summary.
    const accessRows = await app.run(`[...${named("Access")}.querySelectorAll('.us-rows > li .us-row-n')].map((k) => k.textContent.trim())`);
    assert.deepEqual(accessRows.filter((x) => x === "Projects" || x === "Personal & Home"), ["Projects", "Personal & Home"], J(accessRows));
    assert.ok(!accessRows.includes("Used by"), J(accessRows));
    assert.ok(await app.run(`!!${row("Projects")}.querySelector('select') && !!${row("Personal & Home")}.querySelector('select')`), "Access's choices");
    // No sheet stands in for the page any more: no section action (Edit, Who uses it) at any head, and none of the old
    // form sheet's markup. Turn off machine is the page's last thing.
    assert.equal(await app.run(`${NODE}.querySelectorAll('.us-sec-h .us-sec-a').length`), 0, "a section action on the machine's page");
    assert.equal(await app.run(`[...${NODE}.querySelectorAll('button')].some((b) => /^(Edit|Who uses it)$/.test(b.textContent.trim()) || /^(Change|Who uses) /.test(b.getAttribute('aria-label') ?? ''))`), false, "an Edit or Who uses it button");
    assert.equal(await app.run(`!!${NODE}.querySelector('form.stf')`), false, "a form sheet on the machine's page");
    assert.equal(await app.run(`${NODE}.lastElementChild.matches('.us-danger') && ${NODE}.lastElementChild.querySelector('button').textContent.trim()`), "Turn off machine");

    // Something else on its place changed while At once was being typed (its `updates`, kept on the row though no
    // screen shows it): no conflict, what was typed is sent.
    const upd0 = studioPlace().updates ?? "ask_first";
    const upd1 = upd0 === "never" ? "itself" : "never";
    const WHY = `${aoKv}.querySelector('.why')?.textContent`;
    await app.run(`(() => { const i = ${aoIn}; i.focus(); i.value = ${J(String(cap0 + 7))}; i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    ok(cmd(app.hub, "place.update", { place: studioPlace().id, updates: upd1 }));
    await app.until(`__pill.the().row("place", ${J(studioPlace().id)})?.updates === ${J(upd1)} && document.activeElement === ${aoIn} && ${aoIn}.value === ${J(String(cap0 + 7))}`);
    await app.run(`${aoIn}.blur()`);
    assert.ok(await settle(() => Number(studioPlace()?.at_once) === cap0 + 7), `typed At once not sent: ${J(studioPlace())}`);
    await app.until(`!${WHY} && ${aoIn}.value === ${J(String(cap0 + 7))}`);
    ok(cmd(app.hub, "place.update", { place: studioPlace().id, updates: upd0 }));
    await app.until(`(__pill.the().row("place", ${J(studioPlace().id)})?.updates ?? "ask_first") === ${J(upd0)}`);

    // Renamed while At once is being typed: the rename renames the place the hub made for the node (a new rev of it),
    // and that is no conflict either. The At once edit begins before the rename lands.
    await app.run(`(() => { const i = ${aoIn}; i.focus(); i.value = ${J(String(cap0 + 5))}; i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    ok(cmd(app.hub, "node.rename", { node: studio.id, name: "Studio box" }));
    assert.ok(await settle(() => rows(app.hub, "node").find((n) => n.id === studio.id)?.name === "Studio box" && studioPlace()?.name === "Studio box"), `renamed: ${J(studioPlace())}`);
    await app.until(`${TITLE} === 'Studio box' && !!${aoKv}.querySelector('[aria-label="More threads at once on Studio box"]') && document.activeElement === ${aoIn} && ${aoIn}.value === ${J(String(cap0 + 5))}`);
    await app.run(`${aoIn}.blur()`);
    assert.ok(await settle(() => Number(studioPlace()?.at_once) === cap0 + 5), `refused after a rename: ${J(studioPlace())}`);
    await app.until(`!${WHY} && ${aoIn}.value === ${J(String(cap0 + 5))}`);
    cmd(app.hub, "node.rename", { node: studio.id, name: "Studio server" });
    await app.until(`${TITLE} === 'Studio server' && !!${moreCap}`);

    // At once itself changed elsewhere while being typed: the field shows the new one and says so, nothing overwritten.
    // The edit starts again from the new one, so typing the old number back is sent, not taken as no change.
    await app.run(`(() => { const i = ${aoIn}; i.focus(); i.value = ${J(String(cap0 + 9))}; i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    ok(cmd(app.hub, "place.update", { place: studioPlace().id, at_once: cap0 + 4 }));
    await app.until(`${WHY} === 'Changed elsewhere. Try again.' && ${aoIn}.value === ${J(String(cap0 + 4))} && document.activeElement === ${aoIn}`);
    assert.ok(await steady(() => Number(studioPlace()?.at_once) === cap0 + 4), `overwritten: ${J(studioPlace())}`);
    await app.run(`(() => { const i = ${aoIn}; i.value = ${J(String(cap0 + 5))}; i.dispatchEvent(new Event('input', { bubbles: true })); i.blur(); })()`);
    assert.ok(await settle(() => Number(studioPlace()?.at_once) === cap0 + 5), `the old number typed back was dropped: ${J(studioPlace())}`);
    await app.until(`!${WHY} && ${aoIn}.value === ${J(String(cap0 + 5))}`);
    // The echo of that send reached the client on its own, before the next change.
    await app.until(`Number(__pill.the().row("place", ${J(studioPlace().id)})?.at_once) === ${cap0 + 5}`);
    ok(cmd(app.hub, "place.update", { place: studioPlace().id, at_once: cap0 + 1 }));
    await app.until(`${aoIn}.value === ${J(String(cap0 + 1))}`);
    // The number this row last sent, set again elsewhere while something else is typed: its echo came and went, so this
    // is a change like any other. Said, the field shows it, and what was typed is not sent.
    await app.run(`(() => { const i = ${aoIn}; i.focus(); i.value = ${J(String(cap0 + 8))}; i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    ok(cmd(app.hub, "place.update", { place: studioPlace().id, at_once: cap0 + 5 }));
    await app.until(`${WHY} === 'Changed elsewhere. Try again.' && ${aoIn}.value === ${J(String(cap0 + 5))} && document.activeElement === ${aoIn}`);
    await app.run(`${aoIn}.blur()`);
    assert.ok(await steady(() => Number(studioPlace()?.at_once) === cap0 + 5), `overwritten: ${J(studioPlace())}`);
    await app.run(`(() => { const i = ${aoIn}; i.focus(); i.value = ${J(String(cap0 + 1))}; i.dispatchEvent(new Event('input', { bubbles: true })); i.blur(); })()`);
    assert.ok(await settle(() => Number(studioPlace()?.at_once) === cap0 + 1), `At once: ${J(studioPlace())}`);
    // The field holds what was typed at once; the rows below write against the client's copy, so that waits for the
    // echo too.
    await app.until(`!${WHY} && ${aoIn}.value === ${J(String(cap0 + 1))} && Number(__pill.the().row("place", ${J(studioPlace().id)})?.at_once) === ${cap0 + 1}`);

    step("Work set right on the page: When full and its wait, Keep idle, and On while its place is off");
    const pid = studioPlace().id;
    /** The client's copy of the place has caught up with the hub's: the next row writes against it. */
    const echoed = (test) => app.until(`(() => { const p = __pill.the().row("place", ${J(pid)}); return !!p && (${test})(p); })()`);
    /** A ledger choice, set as the member sets it: its native select changed. */
    const choose = (name, value) => app.run(`(() => { const s = ${row(name)}.querySelector('select'); s.value = ${J(value)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    const full0 = studioPlace().when_full ?? { then: "queue" };
    const wait0 = Number(full0.minutes ?? 10) || 10;
    // Queue, then next place: its wait comes in under it, stepped right there.
    await choose("When full", "queue_then_next");
    assert.ok(await settle(() => studioPlace()?.when_full?.then === "queue_then_next" && Number(studioPlace().when_full.minutes) === wait0), `When full: ${J(studioPlace())}`);
    const WAIT = `${row("Wait, minutes")}?.querySelector('input')`;
    await app.until(`${WAIT}?.value === ${J(String(wait0))} && ${rowValue("When full")} === 'Queue, then next place'`);
    assert.deepEqual(await workRows(), ["At once", "When full", "Wait, minutes", "Idle timeout (min)"]);
    await app.run(`${row("Wait, minutes")}.querySelector('[aria-label="One more"]').click()`);
    assert.ok(await settle(() => Number(studioPlace()?.when_full?.minutes) === wait0 + 1 && studioPlace().when_full.then === "queue_then_next"), `Wait: ${J(studioPlace())}`);
    await echoed(`(p) => Number(p.when_full?.minutes) === ${wait0 + 1}`);
    await app.until(`${WAIT}?.value === ${J(String(wait0 + 1))}`);
    // Queue: the wait goes with it.
    await choose("When full", "queue");
    assert.ok(await settle(() => studioPlace()?.when_full?.then === "queue"), `When full: ${J(studioPlace())}`);
    await app.until(`!${row("Wait, minutes")} && ${rowValue("When full")} === 'Queue'`);
    await echoed(`(p) => p.when_full?.then === "queue"`);
    // A row changed, then its wait stepped twice before the echoes: they go one after another, so none is refused by
    // its own page ("Changed elsewhere") and no step is lost (#19846 M4).
    const pick = (name, value) => `(() => { const s = ${row(name)}.querySelector('select'); s.value = ${J(value)}; s.dispatchEvent(new Event('change', { bubbles: true })); })()`;
    assert.equal(await app.run(`(${pick("When full", "queue_then_next")}, true)`), true);
    assert.ok(await settle(() => studioPlace()?.when_full?.then === "queue_then_next"), `When full: ${J(studioPlace())}`);
    await echoed(`(p) => p.when_full?.then === "queue_then_next"`);
    await app.until(`!!${WAIT}`);
    const wait1 = Number(studioPlace().when_full.minutes ?? 10) || 10;
    const MORE = `${row("Wait, minutes")}.querySelector('[aria-label="One more"]').click()`;
    await app.run(MORE);
    await app.run(MORE);
    assert.ok(await settle(() => Number(studioPlace()?.when_full?.minutes) === wait1 + 2 && studioPlace().when_full.then === "queue_then_next"), `two steps: ${J(studioPlace())}`);
    await app.until(`${WAIT}?.value === ${J(String(wait1 + 2))}`);
    assert.equal(await app.run(`(${pick("When full", "queue")}, true)`), true);
    assert.ok(await settle(() => studioPlace()?.when_full?.then === "queue"), `back: ${J(studioPlace())}`);
    await echoed(`(p) => p.when_full?.then === "queue"`);
    await app.until(`!${row("Wait, minutes")}`);
    // Keep idle: its one-field sheet; what is not a whole number of minutes is said and nothing saved; blank clears it.
    const idle0 = studioPlace().keeps_idle ?? null;
    const OPEN_IDLE = `(${row("Idle timeout (min)")}.querySelector('button.us-row-go').click(), true)`;
    const IDLE_SAYS = `(document.querySelector('.u-sheet .us-solo .u-field-h')?.textContent ?? '')`;
    await app.run(OPEN_IDLE);
    await app.until(`!!${SHEET_IN}`);
    await app.run(typeName("ten"));
    await new Promise((r) => setTimeout(r, 100));
    await app.run(SAVE_NAME);
    await app.until(`${IDLE_SAYS} === 'Enter a whole number of minutes, or leave blank.'`);
    assert.ok(await steady(() => (studioPlace()?.keeps_idle ?? null) === idle0), `a wrong Keep idle saved: ${J(studioPlace())}`);
    await app.run(typeName("15"));
    await new Promise((r) => setTimeout(r, 100));
    await app.run(SAVE_NAME);
    assert.ok(await settle(() => Number(studioPlace()?.keeps_idle) === 15 * 60_000), `Keep idle: ${J(studioPlace())}`);
    await app.until(`!${SHEET_IN} && ${rowValue("Idle timeout (min)")} === '15'`);
    await echoed(`(p) => Number(p.keeps_idle) === ${15 * 60_000}`);
    await app.run(OPEN_IDLE);
    await app.until(`${SHEET_IN}?.value === '15'`);
    await app.run(typeName(""));
    await new Promise((r) => setTimeout(r, 100));
    await app.run(SAVE_NAME);
    assert.ok(await settle(() => !studioPlace()?.keeps_idle), `Keep idle not cleared: ${J(studioPlace())}`);
    await app.until(`!${SHEET_IN} && ${rowValue("Idle timeout (min)")} === 'Not set'`);
    if (idle0) ok(cmd(app.hub, "place.update", { place: pid, keeps_idle: idle0 }));
    // Its place switched off: the row says so (never Running at 0 of its cap), and Work offers On to turn it back on,
    // there only while it is off (else the machine's State pauses and turns it off).
    /** Work's own On (the Isolated VM's is another). */
    const WORK_ON = `[...${named("Work")}.querySelectorAll('.us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === 'On')`;
    assert.equal(await app.run(`!!${WORK_ON}`), false, "On while the place is on");
    ok(cmd(app.hub, "place.update", { place: pid, state: "off" }));
    await app.until(`${THREADS} === 'Off' && ${WORK_ON}?.querySelector('[role=switch]')?.getAttribute('aria-checked') === 'false'`);
    await app.run(`${WORK_ON}.querySelector('[role=switch]').click()`);
    assert.ok(await settle(() => (studioPlace()?.state ?? "on") === "on"), `switched on from Work: ${J(studioPlace())}`);
    await app.until(`!${WORK_ON} && /^\\d+ of ${cap0 + 1} active$/.test(${THREADS})`);
    cmd(app.hub, "place.update", { place: pid, at_once: cap0 });
    await app.until(`/^\\d+ of ${cap0} active$/.test(${THREADS}) && ${aoIn}?.value === ${J(String(cap0))}`);

    step("Back from the machine's page, after its rows were set and their sheets opened, is Places itself");
    assert.equal(await app.run(`location.hash`), `#/settings/places/${studio.id}`);
    // The page's own Back, else (a desktop, the sidebar beside it) the sidebar's (#38479).
    await app.run(`(document.querySelector('.us-page .u-bar-back') ?? document.querySelector('.app.r27 > .sh > .sh-back')).click()`);
    await titled(app, "Places");
    assert.equal(await app.run(`location.hash`), "#/settings/places");

    step("a place linked to its node by name (not made for it) keeps a name of its own: Place name renames the place, not the node");
    // As the hub's own machine's place ("This machine") is: the demo's hub runs no node, so a machine paired here stands
    // in, its place added first under its name.
    ok(cmd(app.hub, "place.add", { name: "Lab box", kind: "node", where: "away", provider: "", at_once: 3, when_full: { then: "queue" } }));
    const lab = JSON.parse(execFileSync(HUB, ["pair", "Lab box", "--data", app.hub]).toString());
    assert.ok(lab.node, J(lab));
    const labPlace = () => rows(app.hub, "place").find((p) => p.node === lab.node);
    assert.ok(await settle(() => !!labPlace()), "pairing links the place named for the machine");
    assert.ok(!labPlace().auto_node, J(labPlace()));
    await openSettings(app, "places");
    await app.until(`!!${nodeRow("Lab box")}`);
    // It never checked in: no count, as for any machine offline.
    assert.equal(await app.run(`${fact("Lab box", "threads")}`), "");
    await app.run(`${nodeRow("Lab box")}.querySelector('.an').click()`);
    await titled(app, "Lab box");
    await app.until(`${named("Work")}?.querySelector('li.pao input')?.value === '3'`);
    // Its own name is Work's first row; no On while it is on, and no Kind (it stays a machine).
    assert.deepEqual(await workRows(), ["Place name", "At once", "When full", "Idle timeout (min)"]);
    assert.equal(await app.run(rowValue("Place name")), "Lab box");
    await app.run(`${row("Place name")}.querySelector('button.us-row').click()`);
    await app.until(`${SHEET_IN}?.value === 'Lab box'`);
    await app.run(typeName("Lab bench"));
    await new Promise((r) => setTimeout(r, 100));
    await app.run(SAVE_NAME);
    assert.ok(await settle(() => labPlace()?.name === "Lab bench"), `renamed from Place name: ${J(labPlace())}`);
    assert.equal(rows(app.hub, "node").find((n) => n.id === lab.node).name, "Lab box", "Place name renamed the node");
    // The page keeps the node's name; Place name says the place's.
    await app.until(`!${SHEET_IN} && ${TITLE} === 'Lab box' && ${rowValue("Place name")} === 'Lab bench' && ${rowValue("Name")} === 'Lab box'`);
    await openSettings(app, "places");
    await app.until(`!!${nodeRow("Lab box")}`);
    cmd(app.hub, "place.remove", { place: labPlace().id });
    cmd(app.hub, "node.revoke", { node: lab.node });
    await app.until(`!${nodeRow("Lab box")}`);

    step("pausing a node: done at once, no question (nothing is lost), and Resume undoes it");
    await quickAct(app, "Studio server", "Pause");
    assert.equal(await app.run(`!!${CONFIRM}`), false, "pausing asked first");
    assert.ok(await settle(() => rows(app.hub, "node").find((n) => n.id === studio.id)?.state === "paused"), "the node is paused");
    await app.until(`${fact("Studio server", "state")} === 'Paused'`);
    await quickAct(app, "Studio server", "Resume");
    assert.ok(await settle(() => (rows(app.hub, "node").find((n) => n.id === studio.id)?.state ?? "running") === "running"), "the node runs again");

    step("turning a node off: asked first only while threads run there; Off, and Turn on brings it back");
    const offCell = await app.run(`${fact("Studio server", "threads")}`);
    await quickAct(app, "Studio server", "Turn off");
    if (await app.until(`!!${CONFIRM}`, 1_500).then(() => true, () => false)) {
      // The demo hub keeps ticking: a thread may have started there since the count was read.
      const offLead = await app.run(`${CONFIRM}.querySelector('p').textContent`);
      assert.equal(await app.run(`${CONFIRM}.querySelector('h2').textContent`), "Turn off Studio server?");
      assert.match(offLead, /running threads? stops? now\. Turn it on again from Places\./);
      assert.doesNotMatch(offLead, /queue/, "a turned-off node's threads do not go back to the queue");
      assert.equal(await app.run(`document.querySelector('.pcf').getAttribute('role')`), "alertdialog");
      await escape(app);
      await app.until(`!${CONFIRM}`);
      assert.equal(rows(app.hub, "node").find((n) => n.id === studio.id).state ?? "running", "running", "nothing changed");
      await quickAct(app, "Studio server", "Turn off");
      await app.until(`!!${CONFIRM}`);
      await app.run(click(CONFIRM, "Turn off"));
    } else assert.ok(!/^[1-9]/.test(offCell), `threads ran there and nothing asked: ${offCell}`);
    assert.ok(await settle(() => rows(app.hub, "node").find((n) => n.id === studio.id)?.state === "off"), "the node is off");
    await app.until(`${fact("Studio server", "state")} === 'Off'`);
    await quickAct(app, "Studio server", "Turn on");
    assert.ok(await settle(() => (rows(app.hub, "node").find((n) => n.id === studio.id)?.state ?? "running") === "running"), "the node runs again");

    step("This Mac, a place of its own (or on its node): its page says who uses it");
    // A machine's lists "Skills" and "MCP servers" are not carried (7.12, Places: "Narrowed"), so the old switch that set
    // This Mac's skill on its row has no counterpart; its page, and who uses it, are what stand.
    const macRow = () => rows(app.hub, "place").find((p) => p.name === "This Mac");
    assert.ok(macRow(), "the seeded This Mac place");
    await openSettings(app, "places", macRow().node ? String(macRow().node) : macRow().id);
    await app.until(`${TITLE} !== 'Not found' && ${TITLE} !== 'Places' && (/Used by/.test(${named("Access")}?.textContent ?? '') || !!${named("Access")}?.querySelector('select'))`, 15_000);

    step("the hub's node buttons are on its page, never a place's setting");
    await openSettings(app, "places", "hub");
    await titled(app, "Hub");
    const hubWords = await app.run(`[...${section("hub-n")}.querySelectorAll('button')].map((b) => b.textContent.trim())`);
    assert.ok(hubWords.includes("Run threads here") || (hubWords.includes("Turn off machine") && (hubWords.includes("Pause machine") || hubWords.includes("Resume machine"))), J(hubWords));

    step("pausing the hub: at once, Resume hub undoes it");
    const MACHINE2 = section("hub-m");
    await app.run(click(MACHINE2, "Pause hub"));
    assert.ok(await settle(() => ws(app.hub).hub_state === "paused"), "the hub is paused");
    await app.until(`!!${button(MACHINE2, "Resume hub")}`);
    await app.run(click(MACHINE2, "Resume hub"));
    assert.ok(await settle(() => (ws(app.hub).hub_state ?? "running") === "running"), "the hub runs again");

    step("turning the hub off asks first, naming every node it pauses; Cancel backs out");
    await app.until(`!!${button(PAGE, "Turn off hub")}`);
    await app.run(click(PAGE, "Turn off hub"));
    await app.until(`!!${CONFIRM}`);
    assert.equal(await app.run(`${CONFIRM}.querySelector('h2').textContent`), "Turn off the hub?");
    assert.match(await app.run(`${CONFIRM}.querySelector('p').textContent`), /Turning it off pauses (threads on this machine and )?every other machine, then stops the hub\./);
    await app.until(`[...${CONFIRM}.querySelectorAll('.pcl li')].some((li) => li.textContent.includes('Studio server') && li.textContent.includes('Pauses'))`);
    await app.run(click(CONFIRM, "Cancel"));
    await app.until(`!${CONFIRM}`);
    assert.equal(ws(app.hub).hub_state ?? "running", "running");
    await app.until(`document.activeElement?.textContent.trim() === 'Turn off hub'`);
    const standalone = (await app.run(`${MACHINE2}.querySelector('.us-row-v').textContent`)) === "Standalone hub";

    step("Add machine: a single-use token, then many machines for an hour or a day, and a revoke");
    await openSettings(app, "places");
    await app.run(click(`document.querySelector('#pl-nodes')`, "Add machine"));
    await app.until(`${TITLE} === 'Add machine' && !!${PAGE}.querySelector('.pcm code')`);
    const single = await app.run(`${PAGE}.querySelector('[data-ttl]').textContent`);
    assert.match(single, /^Expires in (1[0-5]|\d):\d\d\. Works on one machine\.$/, single);
    const tokens = () => (ws(app.hub).enrollments ?? []).filter((e) => e.kind === "node");
    assert.ok(await settle(() => tokens().some((e) => !e.multi && !e.revoked)), J(tokens()));
    const first = tokens().find((e) => !e.multi && !e.revoked);
    await app.run(`${PAGE}.querySelector('.ptgr [role=switch]').click()`);
    await app.until(`${PAGE}.querySelector('[data-ttl]').textContent.includes('Any machine that runs it joins')`);
    assert.ok(await settle(() => tokens().some((e) => e.multi && !e.revoked && Math.abs(e.expires_at - e.made_at - 3_600_000) < 5_000)), `a 1 hour multi token: ${J(tokens())}`);
    assert.ok(await settle(() => tokens().find((e) => e.id === first.id)?.revoked === true), "the single-use token it replaced is revoked");
    await app.run(`[...${PAGE}.querySelectorAll('.ptgb [data-slot=segmented-control-item]')].find((b) => b.textContent === '24 hours').click()`);
    assert.ok(await settle(() => tokens().some((e) => e.multi && !e.revoked && Math.abs(e.expires_at - e.made_at - 86_400_000) < 5_000)), `a 24 hour multi token: ${J(tokens())}`);
    const multi = tokens().find((e) => e.multi && !e.revoked && Math.abs(e.expires_at - e.made_at - 86_400_000) < 5_000);
    // "Revoke token?" asks first (7.12, Places: Asks first, plain), naming the machines that joined and stay joined.
    await app.run(click(PAGE, "Revoke token"));
    await app.until(`${CONFIRM}?.querySelector('h2')?.textContent === 'Revoke token?'`);
    assert.equal(tokens().find((e) => e.id === multi.id)?.revoked ?? false, false, "nothing revoked before the answer");
    await app.run(click(CONFIRM, "Revoke token"));
    assert.ok(await settle(() => tokens().find((e) => e.id === multi.id)?.revoked === true), "revoked");
    await app.until(`!${CONFIRM} && ${PAGE}.querySelector('.ptgr [role=switch]').getAttribute('aria-checked') === 'false' && ${PAGE}.querySelector('[data-ttl]')?.textContent.includes('Works on one machine.')`);
    assert.match(await app.run(`${PAGE}.textContent`), /Waiting for the machine/);
    // The aside goes to the other kind of place.
    await app.run(click(PAGE, "Use cloud sandboxes instead"));
    await titled(app, "Add cloud sandboxes");
    assert.equal(await app.run(`location.hash`), "#/settings/places/sandboxes/add");

    step("Move hub to an existing node: the old node's step skipped when standalone, the preflight, then the cutover");
    const moveTokens = () => (ws(app.hub).enrollments ?? []).filter((e) => e.kind === "hub_move");
    const before = moveTokens().length;
    const openMove = async () => {
      await openSettings(app, "places", "hub");
      await titled(app, "Hub");
      await app.until(`!!${row("Move hub")}`);
      await app.run(`${row("Move hub")}.querySelector('button.us-row').click()`);
      await app.until(`${TITLE} === 'Move hub' && !!${PAGE}.querySelector('.pwzs')`);
    };
    await openMove();
    const steps = await app.run(`[...${PAGE}.querySelectorAll('.pwzs li')].map((li) => li.textContent.trim())`);
    assert.equal(steps.length, 4, J(steps));
    assert.equal(steps[3], "Cutover", J(steps));
    if (standalone) assert.match(steps[1], /Skipped/, J(steps));
    // A node is the machine it runs on: the hub moves to one, the node never moves.
    assert.doesNotMatch(await app.run(`${PAGE}.textContent`), /move (the |this )?node/i);
    assert.deepEqual(await app.run(`[...${PAGE}.querySelectorAll('.popts.two .popt b')].map((b) => b.textContent)`), ["Existing machine", "New machine"]);
    // Machines paired: the second level's label over their flat rows, and no "nothing to choose" line.
    assert.deepEqual(await app.run(`[...${PAGE}.querySelectorAll('.pwz-sub')].map((p) => p.textContent.trim())`), ["Choose a machine"]);
    assert.equal(await app.run(`!!${PAGE}.querySelector('.pwz-empty')`), false);
    await app.run(`[...${PAGE}.querySelectorAll('.popt')].find((l) => l.querySelector('b')?.textContent === 'Studio server').querySelector('input').click()`);
    await app.until(`!${button(PAGE, "Continue")}.disabled`);
    assert.match(await app.run(`${PAGE}.querySelector('.pnt').textContent`), /Studio server becomes (hub \+ machine|the hub)\./);
    await app.run(click(PAGE, "Continue"));
    if (!standalone) {
      await app.until(`${PAGE}.querySelector('.pwzs li[aria-current=step]')?.textContent.startsWith('Threads on')`);
      assert.ok(await app.run(`[...${PAGE}.querySelectorAll('.popt b')].map((b) => b.textContent).join('|') === 'Keep running threads|Pause machine|Turn off machine'`));
      await app.run(click(PAGE, "Continue"));
    }
    await app.until(`${PAGE}.querySelector('.pwzs li[aria-current=step]')?.textContent === 'Preflight'`);
    await app.until(`${PAGE}.querySelectorAll('.pck li').length > 0 || !!${PAGE}.querySelector('.why')`, 15_000);
    const checks = await app.run(`[...${PAGE}.querySelectorAll('.pck li')].map((li) => li.children[1].textContent)`);
    for (const c of ["Version", "Reachable", "Disk", "keys.db", "Running threads"]) assert.ok(checks.includes(c), `the ${c} check: ${J(checks)}`);
    const plan = await app.run(`[...${PAGE}.querySelectorAll('.ppn2 li')].map((li) => li.textContent)`);
    assert.ok(plan.some((p) => p.startsWith("Export a verified snapshot")) && !plan.some((p) => /Stream|WAL|Point clients/.test(p)), J(plan));
    assert.equal(ws(app.hub).hub_move ?? null, null, "nothing starts before the cutover");
    await app.until(`!${button(PAGE, "Continue")}.disabled`);
    await app.run(click(PAGE, "Continue"));
    await app.until(`${PAGE}.querySelector('.pwzs li[aria-current=step]')?.textContent === 'Cutover' && !!${button(PAGE, "Start move")}`);
    // Pressed twice in a row: one move, one token.
    await app.run(`(() => { const b = ${button(PAGE, "Start move")}; b.click(); b.click(); })()`);
    await app.until(`!!${PAGE}.querySelector('.prb .pcm code')`, 15_000);
    assert.ok(await settle(() => !!ws(app.hub).hub_move), "the move is under way");
    assert.equal(ws(app.hub).hub_move.to, studio.id, "the move names the node it goes to");
    assert.equal(moveTokens().length, before + 1, `one token for one move: ${J(moveTokens())}`);
    const runbook = await app.run(`[...${PAGE}.querySelectorAll('.prb .pcm code')].map((c) => c.textContent)`);
    assert.equal(runbook.length, 2, J(runbook));
    // One real folder in every command copied, and in the step between them: nothing left to fill in.
    const folder = runbook[0].match(/^pill-hub snapshot export ((?:~\/)?pill-hub-move-\d{8}-\d{4})$/)?.[1];
    assert.ok(folder, J(runbook));
    assert.ok(!runbook.join("\n").includes("<snapshot-folder>"), J(runbook));
    assert.match(runbook[1], new RegExp(`pill-hub move-in ${folder} --token hm_[0-9a-f]+ --existing-node`), J(runbook));
    assert.match(runbook[1], /pill-hub run$/, J(runbook));
    assert.match(await app.run(`${PAGE}.querySelector('.prb').textContent`), new RegExp(`Copy ${folder} to Studio server`));
    assert.match(await app.run(`${PAGE}.querySelector('[data-ttl]').textContent`), /^Token expires in (2[0-4]|1\d|\d):\d\d:\d\d$|^Token expires in/);
    // Called off: asked first once a move was started ("Call off the move?", 7.12), the token goes with it, and the
    // wizard leaves for the hub's page.
    await app.run(click(PAGE, "Call off move"));
    await app.until(`${CONFIRM}?.querySelector('h2')?.textContent === 'Call off the move?'`);
    await app.run(click(CONFIRM, "Call off move"));
    await titled(app, "Hub");
    assert.ok(await settle(() => !ws(app.hub).hub_move), "called off");
    assert.ok(await settle(() => moveTokens().every((e) => e.revoked)), J(moveTokens()));

    step("Move hub to a new machine: standalone, Done keeps the move, and Places calls it off");
    await openMove();
    await app.run(`[...${PAGE}.querySelectorAll('.popt')].find((l) => l.querySelector('b')?.textContent === 'New machine').querySelector('input').click()`);
    await app.until(`[...${PAGE}.querySelectorAll('.popt b')].some((b) => b.textContent === 'Standalone hub')`);
    await app.run(click(PAGE, "Continue"));
    if (!standalone) {
      await app.until(`${PAGE}.querySelector('.pwzs li[aria-current=step]')?.textContent.startsWith('Threads on')`);
      await app.run(click(PAGE, "Continue"));
    }
    await app.until(`${PAGE}.querySelector('.pwzs li[aria-current=step]')?.textContent === 'Preflight' && !${button(PAGE, "Continue")}.disabled`, 15_000);
    await app.run(click(PAGE, "Continue"));
    await app.until(`!!${button(PAGE, "Start move")}`);
    await app.run(click(PAGE, "Start move"));
    await app.until(`!!${PAGE}.querySelector('.prb .pcm code')`, 15_000);
    const fresh = await app.run(`[...${PAGE}.querySelectorAll('.prb .pcm code')].map((c) => c.textContent)`);
    assert.match(fresh[1], /--token hm_[0-9a-f]+ --standalone/, J(fresh));
    await app.run(click(PAGE, "Done"));
    await titled(app, "Hub");
    assert.ok(await settle(() => ws(app.hub).hub_move?.dest?.kind === "new"), "Done leaves the move under way");
    // The hub's page says it is moving, with "Call off", which asks first ("Call off the move?").
    await app.until(`!!document.querySelector('[aria-label="Call off the hub\\'s move"]')`);
    await app.run(`document.querySelector('[aria-label="Call off the hub\\'s move"]').click()`);
    await app.until(`${CONFIRM}?.querySelector('h2')?.textContent === 'Call off the move?'`);
    await app.run(click(CONFIRM, "Call off move"));
    assert.ok(await settle(() => !ws(app.hub).hub_move), "called off from Places");
  } finally {
    await app.close();
  }
});

test("Places: a machine that says its system has a System row on its page and its system on its row (UX-24)", async (t) => {
  // The demo's Studio server says no system, so the test above only sees the row left out: a fixture machine paired here
  // says one in its hello (`--os`), which the hub keeps on its node row (`HubNodeReported`).
  const app = await openApp({ signal: t.signal });
  let kid;
  try {
    const NAME = "Build box";
    const OS = "macOS 26.1";
    const paired = JSON.parse(execFileSync(HUB, ["pair", NAME, "--data", app.hub]).toString());
    assert.ok(paired.ok !== false && paired.node && paired.key, J(paired));
    const nodesAt = readFileSync(join(app.hub, "nodes.addr"), "utf8").trim();
    kid = spawn(STAND_IN, ["--hub", nodesAt, "--node", paired.node, "--key", paired.key, "--os", OS], { stdio: ["pipe", "ignore", "ignore"] });
    kid.stdin.on("error", () => {});
    const said = () => rows(app.hub, "node").find((n) => n.id === paired.node);
    assert.ok(await settle(() => said()?.os === OS, 20_000), `the hub kept its system: ${J(said())}`);

    step("Places: its system beside its name, and its mark a laptop's");
    await openSettings(app, "places");
    await titled(app, "Places");
    await app.until(`${fact(NAME, "state")} === 'Running'`, 15_000);
    assert.equal(await app.run(`${nodeRow(NAME)}.querySelector('.pnm .pmeta > span')?.textContent.trim()`), OS);
    assert.equal(await app.run(`${nodeRow(NAME)}.querySelector('.pnm svg use')?.getAttribute('href')`), "#i-laptop");

    step("its page: System under Threads, as it said");
    await app.run(`${nodeRow(NAME)}.querySelector('.an').click()`);
    await titled(app, NAME);
    await app.until(`!!${row("System")}`);
    const machineRows = await app.run(`[...${named("Machine")}.querySelectorAll('.us-rows > li .us-row-n')].map((k) => k.textContent.trim())`);
    assert.deepEqual(machineRows.filter((x) => x !== "Hub" && x !== "Version" && x !== "Region"), ["Name", "State", "Threads", "System", "Isolated VMs"], J(machineRows));
    assert.equal(await app.run(rowValue("System")), OS);
    assert.equal(await app.run(`${named("Machine")}.textContent.includes("Not said")`), false, "System said as Not said");
  } finally {
    kid?.kill("SIGKILL");
    await app.close();
  }
});

test("Cloud sandboxes: only the declared fields, 142 sandboxes paged on the hub, no raw ids, Destroy asked first, the spec, and Create a plugin with an agent as an unsent brief", async (t) => {
  const app = await openApp({ signal: t.signal });
  const dir = mkdtempSync(join(tmpdir(), "pill-sbx-"));
  try {
    const plugin = join(dir, "pill-sandbox-fake");
    copyFileSync(FAKE, plugin);
    chmodSync(plugin, 0o755);
    symlinkSync(plugin, join(dir, "pill-sandbox-countonly"));
    for (const [name, path] of [["Home Offbox", plugin], ["Count Only", join(dir, "pill-sandbox-countonly")]]) {
      const out = cmd(app.hub, "sandbox_provider.add", { kind: "custom", name, plugin: path });
      assert.equal(out.ok, true, `${name} added: ${J(out)}`);
    }
    const providerId = (name) => (ws(app.hub).sandbox_providers ?? []).find((p) => p.name === name)?.id;
    // Settings is a place (UNIFIED_SPEC 7.12, Cloud sandboxes): the page "Cloud sandboxes" lists the providers, each a
    // row to its own page (`#/settings/places/sandboxes/<provider>`) with its "Active" table; a sandbox has a page too.
    await openSettings(app, "places", "sandboxes");
    await titled(app, "Cloud sandboxes");
    const provider = (name) => `[...document.querySelectorAll('.us-page .us-rows[aria-label=Providers] > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
    await app.until(`!!${provider("Home Offbox")} && !!${provider("Count Only")}`);

    step("a provider with no list: Nothing running, and no Active on its page");
    // What runs there as the hub counts it (itm_01MA4WR7899877CGHXGD59H3AK): no thread of this hub's and no job, so
    // nothing, whatever the provider's own count; never "active" or who uses it.
    await app.until(`${provider("Count Only")}.querySelector('.us-row-s')?.textContent?.trim() === 'Nothing running'`, 20_000);
    assert.doesNotMatch(await app.run(`${provider("Count Only")}.querySelector('.us-row-s').textContent`), /active|Unused|Not used yet|Used by|\u00b7/, "what runs there, never who uses it");
    await openSettings(app, "places", "sandboxes", providerId("Count Only"));
    await titled(app, "Count Only");
    assert.equal(await app.run(`!!${PAGE}.querySelector('section[data-sec-name="Active"]')`), false);

    step("the list: declared columns only, never N/A or an empty column");
    await openSettings(app, "places", "sandboxes");
    await app.until(`${provider("Home Offbox")}.querySelector('.us-row-s')?.textContent?.trim() === 'Nothing running'`, 20_000);
    assert.doesNotMatch(await app.run(`${provider("Home Offbox")}.querySelector('.us-row-s').textContent`), /active|Unused|Not used yet|Used by|\u00b7/, "what runs there, never who uses it");
    await app.run(`${provider("Home Offbox")}.querySelector('button.us-row').click()`);
    await titled(app, "Home Offbox");
    const active = `${PAGE}.querySelector('section[data-sec-name="Active"]')`;
    const table = `${active}?.querySelector('table.us-table')`;
    await app.until(`${table}?.querySelectorAll('tbody tr').length === 10`, 15_000);
    assert.deepEqual(await app.run(`[...${table}.querySelectorAll('thead th')].map((t) => t.textContent.trim())`), ["Name", "Type", "State"]);
    const cellsOf = `[...${table}.querySelectorAll('tbody tr')].map((tr) => [...tr.children].filter((c) => !c.classList.contains('end')).map((c) => c.textContent.trim()))`;
    const cells = (await app.run(cellsOf)).flat();
    assert.ok(!cells.some((c) => /N\/A/i.test(c)), J(cells));
    const cols = await app.run(`(() => { const r = ${cellsOf}; return r[0].map((_, i) => r.every((x) => !x[i])); })()`);
    assert.deepEqual(cols, [false, false, false], "no column is empty");
    // A provider that says nothing of what its sandboxes run: neither a thread's nor a job's (a dash), and running.
    assert.deepEqual((await app.run(cellsOf))[0], ["Sandbox 1", "—", "Running"]);
    // Its head: what the provider lists as running, then those neither a thread's nor a job's apart (N-1), each part
    // heard with a comma between: here every one, as none is the hub's.
    await app.until(`${active}.querySelector('.us-sec-note')?.textContent.trim() === '142 running, 142 outside Pill'`);
    assert.deepEqual(await app.run(`[...${active}.querySelectorAll('.us-sec-note .sbx-part')].map((e) => e.textContent)`), ["142 running", "142 outside Pill"]);
    // Only what the provider declares: no role, spend, region or version of its own. ("Priority", a choice of the
    // ranks "#1 Primary", "#2 Failover"..., is 7.12's provider row among several, so its options are read apart.)
    assert.doesNotMatch(await app.run(`[...${PAGE}.querySelectorAll('h2, .us-rows > li, .us-sec-note, table')].filter((e) => !(e.matches('li') && e.querySelector('.us-row-n')?.textContent.trim() === 'Priority')).map((e) => e.textContent).join(' ')`), /Primary|Standby|Spend|Region|Connector|Capabilities|Idle teardown|Version|Limit/);
    // Named in words, never by the provider's id; who uses it said plainly.
    assert.equal(await app.run(`${table}.querySelectorAll('code').length`), 0, "a raw id in mono");
    assert.doesNotMatch(await app.run(`${table}.querySelector('tbody').textContent`), /sb-\d/);
    assert.ok(await app.run(`${rowValue("Used by")}.trim().length > 0`), "who uses it");

    step("pages: 10 a page, Previous and Next, page numbers with gaps, and search");
    const range = `${active}.querySelector('.ppg > .q').textContent`;
    await app.until(`${range} === '1–10 of 142'`);
    assert.equal(await app.run(`${active}.querySelector('.ppe') !== null`), true, "a gap");
    // The same number of links on every page (ui-sdk's range), so none shifts under the pointer.
    assert.deepEqual(await app.run(`[...${active}.querySelectorAll('.ppi')].map((b) => b.textContent)`), ["1", "2", "3", "4", "5", "15"]);
    await app.run(`[...${active}.querySelectorAll('.ppn')].find((b) => b.textContent.includes('Next')).click()`);
    await app.until(`${range} === '11–20 of 142' && ${table}.querySelector('tbody th')?.textContent.trim() === 'Sandbox 11'`);
    await app.run(`[...${active}.querySelectorAll('.ppi')].find((b) => b.textContent === '15').click()`);
    await app.until(`${range} === '141–142 of 142' && ${table}.querySelectorAll('tbody tr').length === 2`);
    await app.run(`[...${active}.querySelectorAll('.ppn')].find((b) => b.textContent.includes('Previous')).click()`);
    await app.until(`${range} === '131–140 of 142'`);
    await app.run(`(() => { const i = ${active}.querySelector('.srch input'); i.value = 'sb-0141'; i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await app.until(`${table}?.querySelectorAll('tbody tr').length === 1 && !${active}.querySelector('.ppg')`).catch(async (err) => {
      const seen = await app.run(`(() => { const p = ${active}; return { input: p.querySelector('.srch input')?.value, inputs: p.querySelectorAll('.srch input').length, rows: [...(${table}?.querySelectorAll('tbody tr') ?? [])].map((r) => r.textContent.trim()).slice(0, 3), count: ${table}?.querySelectorAll('tbody tr').length, pager: p.querySelector('.ppg')?.textContent, why: p.querySelector('.why, [role=alert]')?.textContent }; })()`);
      throw new Error(`${err.message}: ${J(seen)}`);
    });
    await app.run(`(() => { const i = ${active}.querySelector('.srch input'); i.value = ''; i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await app.until(`${range} === '1–10 of 142'`);
    // Rows are kept as the list is read again: the same elements, so nothing under the pointer moves.
    await app.run(`window.__row = ${table}.querySelector('tbody tr')`);
    await new Promise((r) => setTimeout(r, 1500));
    assert.equal(await app.run(`window.__row.isConnected`), true, "the row was kept through the reads");

    /** A sandbox's page, opened from its row in the Active table, as a member opens it. */
    const openSandbox = async (label) => {
      await openSettings(app, "places", "sandboxes", providerId("Home Offbox"));
      await titled(app, "Home Offbox");
      await app.until(`[...(${table}?.querySelectorAll('tbody th button.us-table-b') ?? [])].some((b) => b.textContent.trim() === ${J(label)})`, 15_000);
      await app.run(`[...${table}.querySelectorAll('tbody th button.us-table-b')].find((b) => b.textContent.trim() === ${J(label)}).click()`);
      await titled(app, label);
      await app.until(`!!${row("State")}`);
    };
    const pressConfirm = (words) => app.run(click(CONFIRM, words));

    step("Destroy asked first: Escape backs out, the answer destroys (the plugin's kill)");
    // The old row's two-step "Kill" is the sandbox page's last thing, "Destroy sandbox", asked first ("Destroy {name}?",
    // 7.12, Asks first): the same two presses, the second in the ask.
    await openSandbox("Sandbox 1");
    await app.run(click(PAGE, "Destroy sandbox"));
    await app.until(`${CONFIRM}?.querySelector('h2')?.textContent === 'Destroy Sandbox 1?'`);
    assert.equal(await app.run(`${CONFIRM}.querySelector('p').textContent.trim()`), "Unsynced work is lost.");
    await escape(app);
    await app.until(`!${CONFIRM}`);
    assert.equal(existsSync(`${plugin}.log`), false, "nothing killed yet");
    await app.run(click(PAGE, "Destroy sandbox"));
    await app.until(`!!${CONFIRM}`);
    await pressConfirm("Destroy");
    assert.ok(await settle(() => existsSync(`${plugin}.log`) && readFileSync(`${plugin}.log`, "utf8").includes("kill sb-0001")), "the plugin was asked to kill it");
    await titled(app, "Home Offbox");

    step("Stop: asked first where it can't be woken again, then the plugin's stop");
    await openSandbox("Sandbox 2");
    await app.run(`${row("State")}.querySelector('[aria-label="Stop Sandbox 2"]').click()`);
    await app.until(`${CONFIRM}?.querySelector('h2')?.textContent === 'Stop Sandbox 2?'`);
    assert.equal(await app.run(`${CONFIRM}.querySelector('p').textContent.trim()`), "It can't be woken again.");
    await pressConfirm("Stop");
    assert.ok(await settle(() => readFileSync(`${plugin}.log`, "utf8").includes("stop sb-0002")), "and to stop another");

    step("a stop that fails says why, in the plugin's own words, still after the sandbox is read again");
    await openSandbox("Sandbox 3");
    await app.run(`${row("State")}.querySelector('[aria-label="Stop Sandbox 3"]').click()`);
    await app.until(`!!${CONFIRM}`);
    await pressConfirm("Stop");
    const alert = `${PAGE}.querySelector('.why[role=alert]')?.textContent ?? ''`;
    // The plugin's own words, never a fallback.
    await app.until(`/sb-0003 is busy/i.test(${alert})`).catch(async (err) => {
      throw new Error(`${err.message}: ${J(await app.run(alert))}`);
    });
    await new Promise((r) => setTimeout(r, 1500));
    assert.match(await app.run(alert), /sb-0003 is busy/i);
    assert.doesNotMatch(await app.run(alert), /Not stopped/);

    step("warm bases: their own section");
    await openSettings(app, "places", "sandboxes", providerId("Home Offbox"));
    await titled(app, "Home Offbox");
    const warm = `${PAGE}.querySelector('section[data-sec-name="Warm bases"] table')`;
    await app.until(`[...(${warm}?.querySelectorAll('thead th') ?? [])].map((t) => t.textContent).join('|') === 'Base|Size|Saved'`, 15_000);
    assert.equal(await app.run(`${warm}.querySelectorAll('tbody tr').length`), 3);

    step("Add cloud sandboxes: boat.dev, a plugin made with an agent or attached, its spec as a download, a machine instead");
    await openSettings(app, "places", "sandboxes");
    await app.run(`[...document.querySelectorAll('.us-page .us-sec-a')].find((b) => b.textContent.trim() === 'Add cloud sandboxes').click()`);
    await titled(app, "Add cloud sandboxes");
    const names = await app.run(`[...${PAGE}.querySelectorAll('.us-rows > li')].map((li) => (li.querySelector('.us-row-n, .asn b')?.textContent ?? '').trim())`);
    // Every integrated provider the hub offers, in its order, then the custom ways in.
    assert.deepEqual(names, ["boat.dev", "instabox.sh", "daytona.io", "E2B", "boxd", "sprites.dev", "Modal", "blaxel.ai", "Morph Cloud", "Create a plugin with an agent", "Attach a plugin", "Plugin spec", "Add a machine instead"]);
    assert.doesNotMatch(await app.run(`${PAGE}.textContent`), /Planned|pill-hub secret|\/usr\/local|Already on the hub|Not on this hub yet/, "a dead row or a command on screen");
    assert.equal(await app.run(`${PAGE}.querySelectorAll('code').length`), 0, "a file name in mono");

    step("boat.dev: its form, its key with where to find it, heavy jobs, and what Save checks");
    // The demo has boat.dev connected already, so its row leads to its provider's page; its form is at its own address.
    await openSettings(app, "places", "sandboxes", "add", "boat");
    await titled(app, "boat.dev");
    const form = `${PAGE}.querySelector('form[aria-label="boat.dev"]')`;
    await app.until(`!!${form}`);
    assert.equal(await app.run(`${form}.querySelector('input[type=password]') !== null`), true, "the key is a secret field");
    await app.until(`!!${form}.querySelector('.bwv')`);
    assert.match(await app.run(`${form}.querySelector('.bwv').textContent.trim()`), /^(Live|Format) check$/);
    assert.equal(await app.run(`!!${form}.querySelector('[role=switch]')`), true, "Use for heavy jobs");
    step("a key of the wrong form: the hub's own words");
    await app.run(`(() => { const i = ${form}.querySelector('input[type=password]'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'short'); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    await app.run(`${form}.querySelector('button[type=submit]').click()`);
    await app.until(`/16 to 512 characters/.test(${form}.querySelector('.why')?.textContent ?? '')`, 15_000);

    step("Attach a plugin: a path checked by the hub, each check said, Attach only once it passes");
    await openSettings(app, "places", "sandboxes", "add");
    await titled(app, "Add cloud sandboxes");
    await app.run(`${row("Attach a plugin")}.querySelector('button.us-row').click()`);
    await app.until(`${TITLE} === 'Attach a plugin' && !!${PAGE}.querySelector('form.apf')`);
    assert.equal(await app.run(`${button(PAGE, "Attach")}.disabled`), true, "Attach before a check");
    // The folder field by its label: Name and API key are text fields too, there before the hub says what it found.
    const pathIn = `[...${PAGE}.querySelectorAll('form.apf .stfr')].find((r) => r.querySelector('.kl')?.textContent.trim() === 'Folder or program')?.querySelector('input')`;
    // Once the hub answers what it found: a list to pick from (then Another folder), or the folder field alone.
    await app.until(`!!${PAGE}.querySelector('form.apf fieldset.popts') || !!${pathIn}`);
    await app.run(`${PAGE}.querySelector('form.apf input[type=radio][value=""]')?.click()`);
    await app.until(`!!${pathIn}`);
    await app.run(`(() => { const i = ${pathIn}; Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, '/nowhere/at/all'); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    await app.until(`${button(PAGE, "Validate")}?.disabled === false`);
    await app.run(click(PAGE, "Validate"));
    await app.until(`!!${PAGE}.querySelector('.apc li.bad')`, 30_000);
    assert.equal(await app.run(`${PAGE}.querySelector('.apc li.bad .apcn b').textContent`), "Location");
    assert.equal(await app.run(`${button(PAGE, "Attach")}.disabled`), true, "Attach after a failed check");

    step("the Plugin spec, downloaded");
    await openSettings(app, "places", "sandboxes", "add");
    await titled(app, "Add cloud sandboxes");
    await app.run(`(() => {
      window.__dl = null;
      const was = HTMLAnchorElement.prototype.click;
      HTMLAnchorElement.prototype.click = function () { if (this.download) { window.__dl = { name: this.download, href: this.href }; return; } return was.call(this); };
    })()`);
    await app.run(click(row("Plugin spec"), "Download"));
    await app.until(`!!window.__dl`);
    const dl = await app.run(`(async () => ({ name: window.__dl.name, blob: window.__dl.href.startsWith('blob:'), text: await (await fetch(window.__dl.href)).text() }))()`);
    assert.equal(dl.name, "pill-sandbox-plugin-spec.md");
    assert.equal(dl.blob, true);
    assert.match(dl.text, /^# Pill Sandbox Plugin API, v1/);

    step("Create a plugin with an agent: an unsent brief, nothing sent or made until Start");
    const had = new Set(rows(app.hub, "thread").map((t) => t.id));
    // The demo hub keeps ticking: its seeded threads start helpers of their own (each with a `parent`) at any time, so
    // the hub's whole count is not this page's to hold. A brief's thread is a top-level one, never a helper: only a new
    // thread with no parent could be one sent before Start.
    // The hub's own hidden threads (a Hive check-in) are its background, never a brief sent.
    const madeHere = () => rows(app.hub, "thread").filter((t) => !had.has(t.id) && !t.parent && !t.origin?.hidden);
    await app.run(`[...${PAGE}.querySelectorAll('button')].find((b) => b.querySelector('.us-row-n')?.textContent === 'Create a plugin with an agent').click()`);
    await app.until(`!document.querySelector('.us-page') && location.hash.endsWith('/new') && document.querySelector('.brc .brk')?.textContent === 'New sandbox plugin'`, 15_000);
    assert.ok(await steady(() => madeHere().length === 0), `a thread made before Start: ${J(madeHere().map((t) => [t.title, t.origin ?? null]))}`);
    assert.ok(!rows(app.hub, "thread").some((t) => /sandbox plugin/i.test(t.title ?? "")), "a brief sent behind the member's back");
    // The spec and the check the agent runs go with it on Start, never on the screen.
    assert.doesNotMatch(await app.run(`document.querySelector('.brc').textContent + (document.querySelector('.brc textarea')?.value ?? '')`), /pill-hub plugin test|# Pill Sandbox Plugin API|sandbox_provider\.add|plugin_attach/);
    // The spec, the agent-side conformance harness and the attach step go with it on Start: never the hub's validate
    // read, which the hub refuses to a thread.
    const context = await app.run(`__pill.briefs.get()?.context ?? ''`);
    assert.match(context, /pill-hub plugin test[\s\S]*plugin_attach[\s\S]*# Pill Sandbox Plugin API/);
    assert.doesNotMatch(context, /plugin_validate/);
    assert.equal(await app.run(`document.querySelector('.brc .brn')?.textContent ?? 'Not sent'`), 'Not sent');
    await app.run(startBrief("Modal, in Frankfurt."));
    assert.ok(await settle(() => rows(app.hub, "thread").some((t) => t.title === "Build a sandbox plugin")), "the thread made on Start");
    const built = rows(app.hub, "thread").find((t) => t.title === "Build a sandbox plugin");
    assert.ok(built && !built.project, J(built));
    await app.until(`!!document.querySelector('.th')?.textContent.includes('Modal, in Frankfurt.')`, 15_000);
  } finally {
    await app.close();
    rmSync(dir, { recursive: true, force: true });
  }
});

test("Devices: the QR at once on a tailnet, pairing by its link on a second screen (approved once, denied), sign out; phone and Paper", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    step("Connection: the pill.link relay first with its live state, Local on, Tailscale found");
    // Places' page "Connection" (`#/settings/places/connection`, 7.12), from the hub's page; the relay first (R13).
    await openSettings(app, "places", "hub");
    await titled(app, "Hub");
    await app.run(`${row("Connection")}.querySelector('button.us-row').click()`);
    await titled(app, "Connection");
    await app.until(`!!${PAGE}.querySelector('.pcn')`);
    const cards = await app.run(`[...${PAGE}.querySelectorAll('.pcn > li :is(.pcnh, .rlyh) b')].map((b) => b.textContent)`);
    assert.deepEqual(cards.slice(0, 3), ["pill.link relay", "Local machine", "Tailscale"]);
    assert.equal(await app.run(`[...${PAGE}.querySelectorAll('.pcn > li')][0].querySelector('[role=switch]').getAttribute('aria-checked')`), "false", "the relay starts off");
    await app.until(`${PAGE}.querySelector('.rlys')?.textContent.trim() === 'Off'`);
    assert.doesNotMatch(await app.run(`${PAGE}.textContent`), /Coming later/);
    assert.doesNotMatch(await app.run(`${PAGE}.textContent`), /Always on/);
    await app.until(`${PAGE}.textContent.includes(${J(TAILNET)})`);
    await app.run(click(PAGE, "Pair phone"));
    await app.until(`!!${PAGE}.querySelector('.pqr svg') && ${PAGE}.querySelector('.pplk code')?.textContent.startsWith(${J(`${TAILNET}/#k=`)})`, 15_000);

    step("Devices: Pair a device, the pairing QR at once, its link, works once");
    // The area Devices (`#/settings/devices`): who is signed in, and "Pair a device" (`.../pair`), its link's page.
    await openSettings(app, "devices");
    await titled(app, "Devices");
    await app.until(`!!${PAGE}.querySelector('ul[aria-label="Signed in"] li[data-device]')`, 15_000);
    const before = rows(app.hub, "device").filter((d) => !d.revoked).length;
    await app.run(click(PAGE, "Pair a device"));
    await titled(app, "Pair a device");
    const pair = `${PAGE}.querySelector('.u-set-link')`;
    const code = `${pair}?.querySelector('code')?.textContent.trim()`;
    await app.until(`!!${pair}?.querySelector('.u-set-qr svg[role=img]') && (${code} ?? '').startsWith(${J(`${TAILNET}/#k=`)})`, 15_000);
    // A constant line for its countdown (7.12, Devices: "Expires in 15 minutes. Works once.").
    assert.equal(await app.run(`${pair}.querySelector('[data-ttl]').textContent.trim()`), "Expires in 15 minutes. Works once.");
    const link = await app.run(code);
    const frag = link.slice(link.indexOf("#"));
    assert.match(frag, /^#k=[^&]+&t=.+/);

    step("a second screen opens the link: the hub not reached, said with Retry, the link kept in memory and gone from the address");
    // Its first line to the hub goes nowhere, as if the network dropped; the next one goes through.
    const offline = `{ let left = 1; const W = WebSocket; window.WebSocket = class extends W { constructor(u, p) { super(left-- > 0 ? "ws://127.0.0.1:1/" : u, p); } }; }`;
    const other = await app.page(`http://127.0.0.1:${app.port}/${frag}`, { script: offline });
    try {
      await other.until(`document.querySelector('#si-e')?.textContent === 'No answer'`, 30_000);
      assert.equal(await other.run(`location.hash`), "", "the link's secret leaves the address as soon as it is read");
      assert.equal(await other.run(`localStorage.getItem('pill.hub')`), null);

      step("Retry: it waits for an approval on a signed-in device, named on the first screen with Deny and Approve");
      await other.run(`[...document.querySelectorAll('.gate button')].find((b) => b.textContent.trim() === 'Retry').click()`);
      await other.until(`!!document.querySelector('.gpw[data-pairing=waiting]') || !!document.querySelector('#si-e')`, 15_000);
      assert.equal(await other.run(`document.querySelector('.gpw')?.textContent.trim() ?? document.querySelector('#si-e')?.textContent`), "Waiting for approval");
      // A hairline sweep under the words, never a dot; said politely, never muted by `aria-busy` (so the approval prompt is read).
      assert.equal(await other.run(`!!document.querySelector('.gpg[role=status][aria-live=polite]:not([aria-busy]) > .syt .sytf.ind') && !document.querySelector('.gpd')`), true);
      assert.equal(await other.run(`document.querySelector('.gpg .gph')?.textContent.trim()`), "Approve this screen on a signed-in device");
      // "Waiting to sign in" on the page "Pair a device": a row a screen, Deny and Approve at its end.
      const ask = `document.querySelector('.us-page ul[aria-label="Waiting to sign in"] li[data-request]')`;
      await app.until(`!!${ask}`, 15_000);
      assert.match(await app.run(`${ask}.querySelector('.u-row-s').textContent`), /^(Linux|macOS), wants to sign in$/);
      assert.deepEqual(await app.run(`[...${ask}.querySelectorAll('button')].map((b) => b.textContent.trim())`), ["Deny", "Approve"]);
      assert.equal(rows(app.hub, "device").filter((d) => !d.revoked).length, before, "nothing paired before the approval");
      // Keyed by its request: the workspace row changing around it (a rename) leaves the row, and what it holds, as it was.
      await app.run(`${ask}.__kept = true; true`);
      cmd(app.hub, "workspace.rename", { name: "Keyed rows" });
      await app.until(`__pill.the().row("workspace", "workspace")?.name === "Keyed rows"`, 15_000);
      await new Promise((r) => setTimeout(r, 300));
      assert.equal(await app.run(`${ask}?.__kept === true`), true, "the waiting row was drawn again for a change elsewhere on the workspace");
      // The link is this member's: Approve is theirs to press, with nothing said about who may.
      assert.equal(await app.run(`${button(ask, "Approve")}.disabled`), false);
      assert.doesNotMatch(await app.run(`${ask}.textContent`), /can approve/);
      await app.run(click(ask, "Approve"));

      step("approved: paired, the fragment gone, signed in as this device");
      await other.until(`!!document.querySelector('.col')`, 30_000);
      const held = await other.run(`JSON.parse(localStorage.getItem('pill.hub'))`);
      assert.ok(held.device && held.token && held.url, J(held));
      assert.equal(await other.run(`location.hash`), "");
      assert.ok(await settle(() => rows(app.hub, "device").some((d) => d.id === held.device && !d.revoked)), "the device row");
      assert.equal(rows(app.hub, "device").filter((d) => !d.revoked).length, before + 1);
      const row0 = rows(app.hub, "device").find((d) => d.id === held.device);
      assert.match(row0.os, /^(Linux|macOS)$/, J(row0));
      assert.equal(row0.client, "Chrome", J(row0));
      await app.until(`!${ask}`);
      // The page names who was let in since it opened.
      await app.until(`!!${PAGE}.querySelector('li[data-device=${J(held.device)}]')`);
      // On its own Devices page it is this device.
      await other.run(`location.hash = '#/settings/devices'; true`);
      await other.until(`/this device/i.test(document.querySelector('.us-page li[data-device=${J(held.device)}]')?.textContent ?? '')`, 15_000);
      // And on the first screen, its own row is this device too: the welcome named it.
      await openSettings(app, "devices");
      await app.until(`!!${PAGE}.querySelector('li[data-device=${J(held.device)}]')`);
      const mine = await app.run(`[...${PAGE}.querySelectorAll('ul[aria-label="Signed in"] li[data-device]')].filter((li) => /this device/i.test(li.textContent)).length`);
      assert.ok(mine <= 1, `${mine} rows are this device`);

      step("the same link again: refused, said in one line on the sign-in page");
      const third = await app.page(`http://127.0.0.1:${app.port}/${frag}`);
      try {
        await third.until(`document.querySelector('.gate form #si-e')?.textContent === "This link was used or has expired. Copy a new one."`, 30_000);
        assert.equal(await third.run(`localStorage.getItem('pill.hub')`), null);
        assert.equal(await third.run(`location.hash`), "");
      } finally {
        await third.close();
      }

      step("a new link is drawn once the last was used; a screen with it is denied, and told so");
      await openSettings(app, "devices", "pair");
      await titled(app, "Pair a device");
      await app.until(`!!${code} && ${code} !== ${J(link)}`, 15_000).catch(async (e) => {
        const shown = await app.run(`${PAGE}.textContent`);
        const tokens = (ws(app.hub).enrollments ?? []).filter((t) => t.kind === "device").map((t) => ({ id: t.id, uses: t.uses, revoked: !!t.revoked }));
        const events = hubEvents(app.hub).filter((v) => /token|pairing/.test(JSON.stringify(v.kind)));
        throw new Error(`${e.message}\nshown: ${shown}\ntokens: ${J(tokens)}\nevents: ${J(events).slice(0, 6000)}`);
      });
      const next = await app.run(code);
      const denied = await app.page(`http://127.0.0.1:${app.port}/${next.slice(next.indexOf("#"))}`);
      try {
        await denied.until(`!!document.querySelector('.gpw[data-pairing=waiting]') || !!document.querySelector('#si-e')`, 30_000);
        assert.equal(await denied.run(`document.querySelector('#si-e')?.textContent ?? 'waiting'`), "waiting");
        await app.until(`!!${ask}`, 15_000);
        await app.run(click(ask, "Deny"));
        await denied.until(`document.querySelector('#si-e')?.textContent === 'Denied on your other device.'`, 15_000);
        assert.equal(await denied.run(`localStorage.getItem('pill.hub')`), null);
        await app.until(`!${ask}`);
        assert.equal(rows(app.hub, "device").filter((d) => !d.revoked).length, before + 1, "the denied screen is not paired");
        // The denied link is revoked, and a new one is drawn in its place.
        await app.until(`!!${code} && ${code} !== ${J(next)}`, 15_000);
      } finally {
        await denied.close();
      }

      step("signing a screen out from the first one: asked first, then gone");
      // "Sign out {name}?" asks first (7.12, Devices: Asks first), on the device's own page, then the page "Devices".
      await openSettings(app, "devices");
      const devRow = `${PAGE}.querySelector('li[data-device=${J(held.device)}]')`;
      await app.until(`!!${devRow}`);
      await app.run(`${devRow}.querySelector('button').click()`);
      await app.until(`${TITLE} === ${J(row0.name)} && !!${button(PAGE, `Sign out ${row0.name}`)}`);
      await app.run(click(PAGE, `Sign out ${row0.name}`));
      const KIT_CONFIRM = `document.querySelector('.u-confirm')`;
      await app.until(`${KIT_CONFIRM}?.textContent.includes(${J(`Sign out ${row0.name}?`)})`);
      assert.equal(rows(app.hub, "device").find((d) => d.id === held.device)?.revoked ?? false, false, "nothing before the answer");
      await app.run(click(KIT_CONFIRM, "Sign out"));
      assert.ok(await settle(() => rows(app.hub, "device").find((d) => d.id === held.device)?.revoked === true), "revoked");
      await titled(app, "Devices");
      await app.until(`!${devRow}`);
    } finally {
      await other.close();
    }

    step("phone (390) in Paper: no sideways scroll, 44px targets, a page is the screen");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col, .main')`, 30_000);
    await app.until(`document.querySelector('.scr')?.dataset.mode === 'paper'`);
    const small = (root) => `(() => {
      const out = [];
      for (const el of ${root}.querySelectorAll('button, [role=switch], [role=tab], input:not([type=radio]), select, a')) {
        const r = el.getBoundingClientRect();
        if (!r.width || !r.height || el.closest('[hidden], .sr')) continue;
        // A control's form mirror (a switch's 1px input) is no target: the control itself is.
        if (el.tagName === 'INPUT' && (el.getAttribute('aria-hidden') === 'true' || el.tabIndex < 0 || (r.width <= 1 && r.height <= 1))) continue;
        const need = el.closest('.seg, .ptabs') ? 38 : 44;
        const area = Math.max(r.height, parseFloat(getComputedStyle(el, '::before').height) || 0);
        if (area + 0.5 < need) out.push((el.getAttribute('aria-label') || el.textContent.trim() || el.tagName) + ' ' + Math.round(r.height));
      }
      return out;
    })()`;
    // What runs past the screen's edge, by its class, with the widest first.
    const overflow = `(() => { const d = document.documentElement; const b = document.querySelector('.us-page .u-body'); const past = [...b.querySelectorAll('*')].filter((e) => e.getBoundingClientRect().right > innerWidth + 1 && !e.closest('[hidden]')).sort((x, y) => y.getBoundingClientRect().width - x.getBoundingClientRect().width).slice(0, 4).map((e) => e.tagName.toLowerCase() + (e.className && typeof e.className === 'string' ? '.' + e.className.trim().split(/\\s+/).join('.') : '') + ' ' + Math.round(e.getBoundingClientRect().right)); return { doc: d.scrollWidth - d.clientWidth, body: b.scrollWidth - b.clientWidth, past }; })()`;
    // Each page is read whole before any is judged, so one that fails does not hide another.
    const faults = [];
    // A machine's page too: its stepper, choices, switch and Stop a finger's size, nothing past the edge.
    const studioId = rows(app.hub, "node").find((n) => n.name === "Studio server")?.id;
    assert.ok(studioId, "the demo's Studio server node");
    for (const [area, ...path] of [["places"], ["devices"], ["places", "add"], ["places", studioId]]) {
      await openSettings(app, area, ...path);
      await app.until(path[0] === "add" ? `!!${PAGE}.querySelector('.pcm code')` : path.length ? `!!${PAGE}.querySelector('section[data-sec-name="Machine"]')` : `!!${PAGE}.querySelector('.us-col, .u-set-col')`, 15_000);
      await new Promise((r) => setTimeout(r, 300));
      const name = [area, ...path.map((x) => (x === studioId ? "<machine>" : x))].join("/");
      const o = await app.run(overflow);
      if (!(o.doc <= 1 && o.body <= 1)) faults.push(`${name} scrolls sideways: ${J(o)}`);
      const under = await app.run(small(PAGE));
      if (under.length) faults.push(`${name}: targets under 44px: ${J(under)}`);
    }
    assert.deepEqual(faults, [], "phone (390) in Paper");
    // "Add node" is a page of its own, the whole screen (it was a drawer over the window).
    const rect = await app.run(`(() => { const r = ${PAGE}.getBoundingClientRect(); return { w: Math.round(r.width), x: Math.round(r.left) }; })()`);
    assert.deepEqual(rect, { w: 390, x: 0 }, J(rect));
  } finally {
    await app.close();
  }
});

test("Places: a machine's page carries no per-machine skills, MCP servers or legacy tools (the hub keeps them), and its local-skills page is gone", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const studio = rows(app.hub, "node").find((n) => n.name === "Studio server");
    assert.ok(studio, "the demo's Studio server node");
    const place = () => rows(app.hub, "place").find((p) => p.node === studio.id);
    assert.ok(await settle(() => !!place()), "the hub gives a paired node its place");
    // Lists from before the hub kept them, still on its place's record (the record keeps what it was given).
    ok(cmd(app.hub, "node.set_skills", { place: place().id, skills: [{ name: "review-kit", from: "~/skills/review-kit" }] }));
    ok(cmd(app.hub, "node.set_mcp_servers", { place: place().id, servers: [{ name: "tracker", target: "tracker-mcp --stdio" }] }));
    assert.ok(await settle(() => (place()?.skills ?? []).length === 1 && (place()?.mcp_servers ?? []).length === 1), J(place()));

    step("the machine's page: none of them, and no way to them");
    await openSettings(app, "places", studio.id);
    await titled(app, "Studio server");
    await app.until(`!!${named("Machine")} && !!${named("Screen and files")}`);
    await app.until(`Number(__pill.the().row("place", ${J(place().id)})?.rev) === ${Number(place().rev)}`);
    for (const gone of ["Legacy per-machine tools", "Skills and MCP servers"]) assert.equal(await app.run(`!!${named(gone)}`), false, gone);
    const text = await app.run(`${NODE}.textContent`);
    for (const gone of ["review-kit", "tracker", "Detect local skills", "MCP servers"]) assert.ok(!text.includes(gone), `${gone} on the page`);
    assert.equal(await app.run(`[...${NODE}.querySelectorAll('button')].some((b) => /^Remove /.test(b.getAttribute('aria-label') ?? ''))`), false, "a Remove button");

    step("its old local-skills address names nothing");
    await openSettings(app, "places", studio.id, "local-skills");
    await titled(app, "Not found");
  } finally {
    await app.close();
  }
});

// UX-24 (Review 2 P2-2): the hub's own machine named by its container (`box-node-…`) reads "Pill hub" everywhere
// Places names it: its row, the hub page's "Threads on this machine", its page's title, its Computer
// use and File access pages. Its own Name field alone holds the raw name, to be edited.
test("Places: a hub machine named by its container reads Pill hub everywhere but its Name field", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    let local = () => rows(app.hub, "node").find((n) => n.id === ws(app.hub).local_node && !n.revoked);
    if (!local()) cmd(app.hub, "node.enable_on_hub", {});
    if (!(await settle(() => !!local(), 15_000))) return t.skip("this hub runs no node of its own here");
    const id = local().id;
    const raw = "box-node-04518fd945048e5b";
    ok(cmd(app.hub, "node.rename", { node: id, name: raw }));
    assert.ok(await settle(() => local()?.name === raw), "renamed to a container's hostname");
    // The page's words but its Name row's (the one place the raw name is shown, to be edited).
    const noRaw = async (where) => {
      const text = await app.run(`(() => { const p = ${PAGE}; if (!p) return ''; const n = ${row("Name")}; return n ? p.innerText.replace(n.innerText, '') : p.innerText; })()`);
      assert.doesNotMatch(text, new RegExp(raw), `${where}: no ${raw}`);
    };

    step("Places: the machine's row and the hub");
    await openSettings(app, "places");
    await app.until(`!!document.querySelector(${J(`.us-page .nds li.ndr[data-node="${id}"]`)})`, 15_000);
    assert.equal(await app.run(`document.querySelector(${J(`.us-page .nds li.ndr[data-node="${id}"] .one`)}).textContent`), "Pill hub");
    await noRaw("Places");

    step("Where new runs start: the hub's machine is offered, and reads when chosen, as Pill hub (#36979)");
    // The picker's choices come from the hub's `places.targets`, which names a machine by its own name: the page says
    // the hub's own as Places says it everywhere else, its Isolated VM too, and never the container's hostname.
    ok(cmd(app.hub, "workspace.set_target", { target: `node:${id}` }));
    const picked = `(() => { const s = document.querySelector('#pl-def-t'); return s && s.value === ${J(`node:${id}`)} ? s.selectedOptions[0]?.textContent.trim() : null; })()`;
    assert.equal(await app.until(picked, 15_000), "Pill hub", "the chosen default reads Pill hub");
    const offered = await app.run(`[...document.querySelectorAll('#pl-def-t option')].map((o) => [o.value, o.textContent.trim()])`);
    const own = offered.filter(([v]) => v === `node:${id}` || v === `vm:${id}`);
    assert.ok(own.length >= 1, JSON.stringify(offered));
    for (const [v, text] of own) assert.equal(text, v.startsWith("vm:") ? "Pill hub, Isolated VM" : "Pill hub", v);
    assert.ok(offered.every(([, text]) => !text.includes(raw)), JSON.stringify(offered));
    assert.doesNotMatch(await app.run(`[...document.querySelectorAll('.us-page select, .us-page .ptkn')].map((e) => e.textContent).join('\\n')`), new RegExp(raw), "no picker or reason under it names the container");
    await noRaw("Places, its default chosen");
    ok(cmd(app.hub, "workspace.set_target", { target: null }));

    step("the hub's page: Threads on this machine");
    await openSettings(app, "places", "hub");
    await titled(app, "Hub");
    await noRaw("the hub's page");

    step("the machine's page: its title; the raw name only in Name");
    await openSettings(app, "places", id);
    await titled(app, "Pill hub");
    await noRaw("the machine's page");
    const name = await app.run(`(${row("Name")}?.querySelector('input')?.value ?? ${rowValue("Name")})`);
    assert.equal(name, raw, "Name keeps the machine's own name");

    step("its Computer use and File access pages");
    for (const sub of ["computer-use", "file-access"]) {
      await openSettings(app, "places", id, sub);
      await app.until(`!!${PAGE}?.innerText`, 15_000);
      await noRaw(sub);
    }
  } finally {
    await app.close();
  }
});
