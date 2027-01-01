// Settled sections hidden (owner, 13 Dec 2026; R17) from Settings → General's Sidebar, under a slow line (UI Quality Gate L2b): a real
// hub and a real Chrome, with the test's own proxy between them (latency-proxy.mjs) holding `member.set_ui_prefs` on
// its way to the hub, or refusing it. Each time below is the least a command is held: it goes on once the page has been
// sampled as often as the test needs too, however long the page is kept busy meanwhile (a Chrome that draws the capsules
// in software stops for seconds as they are made ready).
//
//   1. Threads held 1000ms: the switch is on at once and never snaps back; Home's Settled fold goes while the command is
//      still held (Snoozed stays), stays gone through the answer, and after a reload.
//   2. Outcomes then Discussions, each held 1000ms: a project with only settled outcomes loses its Outcomes heading (and
//      its grip) mid-flight; Cobalt keeps its heading but loses its Settled outcomes and Settled discussions, Snoozed
//      kept.
//   3. Refused after 600ms in Settings: the switch goes back and the refusal is said. Refused after 1200ms while the
//      sidebar shows: the fold comes back mid-flight, then goes again with the refusal.
//   3b. Held 1000ms with General kept on screen through the answer: the switch never flips back when its row lets go
//      of its own choice and reads the member's row again.
//   4. All three on: ⌘K still finds and opens a settled outcome, a settled Home thread (under Threads) and a settled
//      Discussion the member wrote in (under Discussions).
//   5. Settings' search finds the three switches by their spoken names.

import { after, afterEach, before, test } from "node:test";
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openAppWithRoom as openApp } from "./browser.mjs";
import { createLatencyProxy } from "./latency-proxy.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (what) => console.log(`step: ${what}`);

/** The hub's own program, never blocking: the proxy's held frames are timers in this process. */
const hubCli = (hub, args) =>
  new Promise((done) => {
    execFile(HUB, [...args, "--data", hub], { maxBuffer: 64 << 20 }, (err, stdout, stderr) => {
      try {
        done(JSON.parse(String(stdout)));
      } catch {
        done({ ok: false, error: String(stderr || err?.message || "").slice(0, 400) });
      }
    });
  });
const hubCmd = async (hub, name, args) => {
  const out = await hubCli(hub, ["cmd", name, J(args)]);
  assert.notEqual(out?.ok, false, `${name}: ${J(out).slice(0, 600)}`);
  return out;
};
const made = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? null;
const hubRows = async (hub, kind) => {
  const out = await hubCli(hub, ["get", "rows", J({ kind })]);
  return Array.isArray(out?.result) ? out.result.map((r) => r.row) : [];
};

// ------------------------------------------------------------------ the page

/** A switch of "Sidebar" by its spoken name: on, its section shows. */
const SW = (spoken) => `document.querySelector('section[aria-labelledby=us-ss] [role=switch][aria-label=${J(spoken)}]')`;
const TOASTS = `[...document.querySelectorAll('.u-toasts .u-toast-item:not([data-leaving]) .u-toast-t')].map((e) => e.textContent.trim()).filter(Boolean)`;
/** Where the desktop column is: Settings' list of areas, or the list of Home or a project (by its name). */
const WHERE = `(document.querySelector('.col.us-sidecol') ? 'settings' : document.querySelector('nav.col')?.getAttribute('aria-label') ?? null)`;
const SETTLED = `!!document.querySelector('nav.col section.tfl[aria-label=Settled]')`;
const SNOOZED = `!!document.querySelector('nav.col section.tfl[aria-label=Snoozed]')`;
const OUT_HEAD = `!!document.querySelector('nav.col section[aria-label="Outcomes"]')`;
const OUT_SETTLED = `!!document.querySelector('nav.col section[aria-label="Outcomes"] .tfl')`;
const GRIPS = `document.querySelectorAll('nav.col .hgr').length`;
const listShows = (title) => `[...document.querySelectorAll('nav.col li.trw')].some((r) => r.textContent.includes(${J(title)}))`;
/** What the page draws now, for sampling. */
const PROBE = (spoken) => `() => ({ where: ${WHERE}, sw: ${SW(spoken)}?.getAttribute('aria-checked') ?? null, settled: ${SETTLED}, snoozed: ${SNOOZED}, head: ${OUT_HEAD}, outSettled: ${OUT_SETTLED}, grips: ${GRIPS}, n: document.querySelectorAll('nav.col li.trw').length, toasts: ${TOASTS} })`;

/** Runs `action` in the page, then samples `probe` every 50ms until `stopSamples`; each sample carries `t` (`Date.now()`). */
const sampleAfter = (app, probe, action) =>
  app.run(`(() => {
    clearInterval(window.__smp?.tick);
    const probe = ${probe};
    const s = (window.__smp = { rows: [] });
    const take = () => { try { s.rows.push({ t: Date.now(), ...probe() }); } catch (e) { s.rows.push({ t: Date.now(), err: String(e) }); } };
    const at = Date.now();
    (${action})();
    s.tick = setInterval(take, 50);
    return at;
  })()`);
const stopSamples = (app) => app.run(`(() => { clearInterval(window.__smp?.tick); return window.__smp?.rows ?? []; })()`);
/** Waits until the page took `n` samples that pass `test` (a JS condition on a sample, `r`): told by the page, not by the clock. */
const sampled = (app, n, test = "true") => app.until(`(window.__smp?.rows ?? []).filter((r) => ${test}).length >= ${n}`, 15_000);
/** Sends the held command on, once it has been held for `ms` at least. */
async function letGo(cmd, ms) {
  await sleep(Math.max(0, cmd.heldAt + ms - Date.now()));
  assert.equal(proxy.release("member.set_ui_prefs"), 1, "still held until now");
}
/** Every sample from the first at `at` or later that passes `test`: found in what the page took, so none is missed however late this process is told. */
const since = (rows, at, test) => {
  const first = rows.findIndex((r) => r.t >= at && test(r));
  return first < 0 ? [] : rows.slice(first);
};
const brief = (rows) => J(rows.slice(0, 6));

let app;
let proxy;
let s;

const go = (project, screen = { kind: "none" }) => app.run(`__pill.go({ project: ${J(project)}, screen: ${J(screen)} })`);
async function openGeneral() {
  await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "general" } })`);
  await app.until(`!!${SW("Show settled threads")} && !${SW("Show settled threads")}.disabled`, 15_000);
}
/** The acting member's `ui_prefs`, as the hub keeps them. */
const kept = async () => (await hubRows(app.hub, "member")).find((m) => m.id === app.me)?.ui_prefs;
const keptUntil = async (what, test, ms = 10_000) => {
  const end = Date.now() + ms;
  for (;;) {
    const p = await kept();
    if (test(p)) return p;
    if (Date.now() > end) throw new Error(`the hub never kept ${what}: ${J(p)}`);
    await sleep(100);
  }
};
/** Hides a kind (`on`) or shows it, by its switch in General with no hold, waiting for the hub to keep it. */
async function flip(spoken, field, on) {
  await openGeneral();
  if ((await app.run(`${SW(spoken)}.getAttribute('aria-checked')`)) !== String(!on)) await app.run(`${SW(spoken)}.click()`);
  await keptUntil(`${field} ${on}`, (p) => (p?.[field] === true) === on);
  await app.until(`${SW(spoken)}.getAttribute('aria-checked') === ${J(String(!on))} && ${SW(spoken)}.getAttribute('aria-busy') === null`, 10_000);
}
const noToasts = () => app.until(`${TOASTS}.length === 0`, 15_000);

/** ⌘K, the words typed, the hit named `name` (its second line `second`, its group `group`, when given) opened. */
async function searchOpen(words, name, opened, second, group) {
  await app.run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true }))`);
  await app.until(`!!document.querySelector('.pal input')`);
  await app.run(`(() => { const i = document.querySelector('.pal input'); i.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, ${J(words)}); i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  const HIT = `[...document.querySelectorAll('.pal .rr')].find((r) => r.querySelector('.rn')?.firstChild?.textContent === ${J(name)})`;
  await app.until(`!!${HIT}`, 10_000).catch(async (e) => {
    const seen = await app.run(`[...document.querySelectorAll('.pal .rr .rn')].map((e) => e.textContent)`);
    throw new Error(`${e.message}: search for ${words} showed ${J(seen)}`);
  });
  if (second) assert.match(await app.run(`${HIT}.querySelector('.rw')?.textContent ?? ''`), second, `${name}: its second line`);
  if (group) assert.equal(await app.run(`(() => { const g = ${HIT}.closest('.rg'); return (g?.querySelector('.scg-n') ?? g?.querySelector('.rgl'))?.textContent.trim() ?? null; })()`), group, `${name}: listed under ${group}`);
  await app.run(`${HIT}.click()`);
  await app.until(`!document.querySelector('.pal') && (${opened})`, 15_000);
}
const threadOpen = (title) => `document.querySelector('#th-title')?.textContent === ${J(title)}`;
const outcomeOpen = (title) => `document.querySelector('.main h1')?.textContent === ${J(title)}`;

/**
 * The member writes in a thread (the hub's CLI acts as the workspace's owner) and its turn is taken as theirs
 * (`turn_by` a member); waits for that turn to end, so the thread settles from rest.
 */
async function memberWrote(hub, thread, text) {
  await hubCmd(hub, "thread.send", { thread, text });
  const end = Date.now() + 30_000;
  for (;;) {
    const row = (await hubRows(hub, "thread")).find((t) => t.id === thread);
    if (row?.turn_by?.kind === "member" && !["running", "queued", "starting"].includes(row.state)) return;
    if (Date.now() > end) throw new Error(`the member's turn never settled: ${J({ state: row?.state, turn_by: row?.turn_by })}`);
    await sleep(200);
  }
}

/** Settled things of each kind, with a snoozed one beside each list's, and a project whose only outcome is settled. */
async function seed(hub) {
  const cobalt = (await hubRows(hub, "project")).find((p) => p.name === "Cobalt")?.id;
  assert.ok(cobalt, "the demo's Cobalt");
  const t = {
    home: "Marigold errand",
    homeSnoozed: "Marigold nap",
    talk: "Marigold talk",
    talkSnoozed: "Marigold pause",
    goal: "Marigold goal",
    quiet: "Marigold quiet",
    only: "Marigold only goal",
    chat: "Marigold chat",
  };
  const id = async (name, args) => {
    const r = made(await hubCmd(hub, name, args));
    assert.ok(r, `${name} ${J(args)}`);
    return r;
  };
  const home = await id("thread.create", { title: t.home, harness: "claude-code" });
  const homeSnoozed = await id("thread.create", { title: t.homeSnoozed, harness: "claude-code" });
  const talk = await id("thread.create", { project: cobalt, title: t.talk, harness: "claude-code" });
  const talkSnoozed = await id("thread.create", { project: cobalt, title: t.talkSnoozed, harness: "claude-code" });
  const goal = await id("outcome.create", { project: cobalt, title: t.goal });
  const quiet = await id("project.create", { name: t.quiet });
  const only = await id("outcome.create", { project: quiet, title: t.only });
  // An open discussion beside it: what tells the quiet project's list has loaded.
  await id("thread.create", { project: quiet, title: t.chat, harness: "claude-code" });
  // A true Discussion of the member's: they wrote in it, and their reply pinned it, as the app's own reply does
  // (`needsPinOnReply`). Search tells a Discussion by `inDiscussions` (pinned, or written in from this device), and the
  // synced row keeps who took a turn (`turn_by`) only while it runs, so a settled one is told by its pin.
  await memberWrote(hub, talk, "Marigold kickoff notes");
  await hubCmd(hub, "thread.pin", { thread: talk });
  const later = Date.now() + 7 * 86_400_000;
  await hubCmd(hub, "thread.archive", { thread: home });
  await hubCmd(hub, "thread.archive", { thread: talk });
  await hubCmd(hub, "thread.snooze", { thread: homeSnoozed, until: later });
  await hubCmd(hub, "thread.snooze", { thread: talkSnoozed, until: later });
  await hubCmd(hub, "outcome.close", { outcome: goal });
  await hubCmd(hub, "outcome.close", { outcome: only });
  const kept = (await hubRows(hub, "thread")).find((r) => r.id === talk);
  assert.ok(kept?.state === "archived" && kept.pinned === true, `the settled Discussion: ${J({ state: kept?.state, pinned: kept?.pinned })}`);
  return { cobalt, quiet, home, talk, goal, only, t };
}

// The app outlives `before`, whose own `t.signal` node:test never aborts, not even as the hook times out: the launch takes
// this one, aborted by `after`, which runs even then (browser-launch-cleanup.test.mjs).
const stop = new AbortController();
before(async () => {
  app = await openApp({ width: 1440, height: 900, listen: true, signal: stop.signal });
  s = await seed(app.hub);
  proxy = await createLatencyProxy(app.port);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${proxy.port}/` });
  await app.until(`location.port === ${J(String(proxy.port))} && typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp && !document.querySelector('.scr.app.isync')`, 60_000);
  assert.ok(proxy.lines() >= 1, "the page's feed runs through the proxy");
  app.me = await app.run(`__pill.the().until((s) => !!s.member).then((s) => s.member)`);
  assert.ok(app.me, "the page's member");
});

after(async () => {
  await proxy?.close().catch(() => {});
  await app?.close();
  stop.abort();
});

// A command a failed test left held goes on, so the next one starts from the hub's answer.
afterEach(() => void proxy?.release("member.set_ui_prefs"));

test("0: off by default: every Settled fold shows, the three switches on, nothing kept", async () => {
  await openGeneral();
  const look = await app.run(`(() => { const sec = document.querySelector('section[aria-labelledby=us-ss]'); return { h: sec.querySelector('h2').textContent, note: sec.querySelector('#us-ss-n')?.textContent, names: [...sec.querySelectorAll('.us-row-n')].map((e) => e.textContent.trim()), checked: [...sec.querySelectorAll('[role=switch]')].map((b) => b.getAttribute('aria-checked')), described: [...sec.querySelectorAll('[role=switch]')].map((b) => b.getAttribute('aria-describedby')) }; })()`);
  assert.deepEqual(look, { h: "Sidebar", note: "Hidden sections stay in Search", names: ["Working", "Waiting", "Snoozed", "Settled outcomes", "Settled threads", "Settled discussions"], checked: ["true", "false", "true", "true", "true", "true"], described: look.names.map(() => "us-ss-n") }, J(look));
  // Right above This device.
  const order = await app.run(`[...document.querySelectorAll('.us-page section.us-sec')].map((x) => x.dataset.secName)`);
  assert.equal(order[order.indexOf("Sidebar") + 1], "This device", J(order));
  assert.equal(await kept(), undefined, "nothing kept by default");
  await go(null);
  await app.until(`${WHERE} === 'Home' && ${SNOOZED} && ${SETTLED}`, 15_000);
  await go(s.cobalt);
  await app.until(`${WHERE} === 'Cobalt' && ${SNOOZED} && ${SETTLED} && ${OUT_HEAD} && ${OUT_SETTLED}`, 15_000);
  await go(s.quiet);
  await app.until(`${listShows(s.t.chat)} && ${OUT_HEAD} && ${OUT_SETTLED} && ${GRIPS} === 2`, 15_000);
});

test("1: Threads held 1000ms: on at once, never back; Home's Settled goes mid-flight, Snoozed stays; kept through a reload", async () => {
  await openGeneral();
  proxy.hold("member.set_ui_prefs", {});
  const clicked = await sampleAfter(app, PROBE("Show settled threads"), `() => ${SW("Show settled threads")}.click()`);
  const cmd = await proxy.seen("member.set_ui_prefs");
  assert.deepEqual(cmd.args, { hide_settled_threads: true }, J(cmd));
  await sampled(app, 4, `r.where === 'settings' && r.sw !== null`);
  step("to Home while the command is held");
  await go(null);
  await app.until(`${WHERE} === 'Home' && ${SNOOZED}`, 5_000);
  assert.equal(cmd.forwardedAt, undefined, "still held when Home is drawn");
  assert.equal((await kept())?.hide_settled_threads, undefined, "the hub unchanged mid-flight");
  await sampled(app, 4, `r.where === 'Home' && r.snoozed`);
  await letGo(cmd, 1000);
  await keptUntil("hide_settled_threads", (p) => p?.hide_settled_threads === true);
  await sleep(500);
  const rows = await stopSamples(app);
  assert.ok(cmd.forwardedAt - cmd.heldAt >= 980, `held ${cmd.forwardedAt - cmd.heldAt}ms`);
  const inSettings = rows.filter((r) => r.where === "settings" && r.sw !== null);
  assert.ok(inSettings.length >= 3, `sampled in Settings: ${inSettings.length}`);
  assert.deepEqual(inSettings.filter((r) => r.sw !== "false"), [], `the switch snapped back (clicked at ${clicked}): ${brief(inSettings.filter((r) => r.sw !== "false"))}`);
  const home = rows.filter((r) => r.where === "Home");
  const loaded = home.findIndex((r) => r.snoozed);
  assert.ok(loaded >= 0, "Home's list drawn");
  const after = home.slice(loaded);
  assert.ok(after.filter((r) => r.t < cmd.forwardedAt).length >= 3, `Home sampled mid-flight: ${brief(after)}`);
  assert.deepEqual(after.filter((r) => r.settled || !r.snoozed), [], `Settled showed, or Snoozed went, at Home: ${brief(after.filter((r) => r.settled || !r.snoozed))}`);
  assert.deepEqual(await kept(), { hide_settled_threads: true });
  // A project's Settled discussions are the Discussions switch's, not this one's.
  await go(s.cobalt);
  await app.until(`${WHERE} === 'Cobalt' && ${SNOOZED} && ${SETTLED} && ${OUT_SETTLED}`, 15_000);

  step("a reload: still hidden, the switch still on");
  await app.send("Page.navigate", { url: `http://127.0.0.1:${proxy.port}/?r=${Date.now()}` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp`, 60_000);
  await go(null);
  await app.until(`${WHERE} === 'Home' && ${SNOOZED}`, 15_000);
  await sleep(300);
  assert.equal(await app.run(SETTLED), false, "Home's Settled stays hidden after a reload");
  await openGeneral();
  assert.equal(await app.run(`${SW("Show settled threads")}.getAttribute('aria-checked')`), "false");
});

test("2: Outcomes, then Discussions, each held 1000ms: the folds go mid-flight, a settled-only project's heading and grip go too", async () => {
  await openGeneral();
  proxy.hold("member.set_ui_prefs", {});
  await sampleAfter(app, PROBE("Show settled outcomes"), `() => ${SW("Show settled outcomes")}.click()`);
  const outcomes = await proxy.seen("member.set_ui_prefs");
  assert.deepEqual(outcomes.args, { hide_settled_outcomes: true });
  await sampled(app, 3);
  step("to the project with only a settled outcome, while held");
  await go(s.quiet);
  await app.until(`${listShows(s.t.chat)}`, 5_000);
  assert.equal(outcomes.forwardedAt, undefined, "still held");
  await sampled(app, 4, `r.where === ${J(s.t.quiet)} && r.n > 0`);
  await letGo(outcomes, 1000);
  await keptUntil("hide_settled_outcomes", (p) => p?.hide_settled_outcomes === true);
  await sleep(500);
  let rows = await stopSamples(app);
  assert.ok(outcomes.forwardedAt - outcomes.heldAt >= 980, `held ${outcomes.forwardedAt - outcomes.heldAt}ms`);
  assert.deepEqual(rows.filter((r) => r.where === "settings" && r.sw !== null && r.sw !== "false"), [], "the Outcomes switch never snapped back");
  const quietLoaded = rows.filter((r) => r.where === s.t.quiet && r.n > 0);
  assert.ok(quietLoaded.filter((r) => r.t < outcomes.forwardedAt).length >= 3, `the quiet project sampled mid-flight: ${brief(quietLoaded)}`);
  assert.deepEqual(quietLoaded.filter((r) => r.head || r.outSettled || r.grips !== 0), [], `the Outcomes heading, its Settled fold or a grip showed: ${brief(quietLoaded.filter((r) => r.head || r.outSettled || r.grips !== 0))}`);

  await openGeneral();
  proxy.hold("member.set_ui_prefs", {});
  await sampleAfter(app, PROBE("Show settled discussions"), `() => ${SW("Show settled discussions")}.click()`);
  const discussions = await proxy.seen("member.set_ui_prefs");
  assert.deepEqual(discussions.args, { hide_settled_discussions: true });
  await sampled(app, 3);
  step("to Cobalt, while held");
  await go(s.cobalt);
  await app.until(`${WHERE} === 'Cobalt' && ${SNOOZED}`, 5_000);
  assert.equal(discussions.forwardedAt, undefined, "still held");
  await sampled(app, 4, `r.where === 'Cobalt' && r.snoozed`);
  await letGo(discussions, 1000);
  await keptUntil("hide_settled_discussions", (p) => p?.hide_settled_discussions === true);
  await sleep(500);
  rows = await stopSamples(app);
  assert.deepEqual(rows.filter((r) => r.where === "settings" && r.sw !== null && r.sw !== "false"), [], "the Discussions switch never snapped back");
  const cobalt = rows.filter((r) => r.where === "Cobalt");
  const loaded = cobalt.slice(Math.max(0, cobalt.findIndex((r) => r.snoozed)));
  assert.ok(loaded.filter((r) => r.t < discussions.forwardedAt).length >= 3, `Cobalt sampled mid-flight: ${brief(loaded)}`);
  assert.deepEqual(loaded.filter((r) => r.settled || r.outSettled || !r.snoozed || !r.head), [], `Cobalt: ${brief(loaded.filter((r) => r.settled || r.outSettled || !r.snoozed || !r.head))}`);
  assert.deepEqual(await kept(), { hide_settled_outcomes: true, hide_settled_threads: true, hide_settled_discussions: true });
});

test("3: refused after 600ms in Settings: the switch goes back and the refusal is said; refused while the sidebar shows: the fold comes and goes", async () => {
  await noToasts();
  await openGeneral();
  proxy.hold("member.set_ui_prefs", { refuse: { reason: "revoked member cannot update UI preferences" } });
  await sampleAfter(app, PROBE("Show settled threads"), `() => ${SW("Show settled threads")}.click()`);
  const cmd = await proxy.seen("member.set_ui_prefs");
  assert.deepEqual(cmd.args, { hide_settled_threads: false });
  await sampled(app, 8);
  await letGo(cmd, 600);
  await app.until(`${SW("Show settled threads")}.getAttribute('aria-checked') === 'false' && ${TOASTS}.length > 0`, 10_000);
  await sampled(app, 3, `r.t > ${Date.now()}`);
  await sleep(300);
  let rows = await stopSamples(app);
  assert.ok(cmd.refusedAt - cmd.heldAt >= 580, `refused after ${cmd.refusedAt - cmd.heldAt}ms`);
  const waiting = rows.filter((r) => r.t > rows[0].t && r.t < cmd.refusedAt - 20);
  assert.ok(waiting.length >= 5, `sampled while it waited: ${waiting.length}`);
  assert.deepEqual(waiting.filter((r) => r.sw !== "true"), [], `off while it waited: ${brief(waiting.filter((r) => r.sw !== "true"))}`);
  const back = since(rows, cmd.refusedAt, (r) => r.sw === "false");
  assert.ok(back.length >= 3, `sampled once it went back: ${brief(back)}`);
  assert.deepEqual(back.filter((r) => r.sw !== "false"), [], `back once refused, and stays: ${brief(back.filter((r) => r.sw !== "false"))}`);
  assert.ok(rows.some((r) => r.toasts.length > 0), "the refusal is said");
  assert.equal((await kept())?.hide_settled_threads, true, "the hub never heard of it");

  step("refused after 1200ms while Cobalt shows: its Settled discussions come back mid-flight, then go again");
  await noToasts();
  await openGeneral();
  proxy.hold("member.set_ui_prefs", { refuse: { reason: "revoked member cannot update UI preferences" } });
  await sampleAfter(app, PROBE("Show settled discussions"), `() => ${SW("Show settled discussions")}.click()`);
  const off = await proxy.seen("member.set_ui_prefs");
  assert.deepEqual(off.args, { hide_settled_discussions: false });
  await go(s.cobalt);
  await app.until(`${WHERE} === 'Cobalt' && ${SNOOZED} && ${SETTLED}`, 5_000);
  assert.equal(off.refusedAt, undefined, "drawn before the refusal");
  await sampled(app, 2, `r.where === 'Cobalt' && r.snoozed && r.settled`);
  await letGo(off, 1200);
  await app.until(`${TOASTS}.length > 0 && !${SETTLED}`, 10_000);
  await sampled(app, 3, `r.where === 'Cobalt' && r.snoozed && r.t > ${Date.now()}`);
  await sleep(300);
  rows = await stopSamples(app);
  const cobalt = rows.filter((r) => r.where === "Cobalt" && r.snoozed);
  assert.ok(cobalt.some((r) => r.settled && r.t < off.refusedAt), `shown while it waited: ${brief(cobalt)}`);
  const after = since(rows, off.refusedAt, (r) => r.where === "Cobalt" && r.snoozed && !r.settled);
  assert.ok(after.length >= 3, `sampled once it went again: ${brief(after)}`);
  const shown = after.filter((r) => r.where !== "Cobalt" || !r.snoozed || r.settled);
  assert.deepEqual(shown, [], `hidden again once refused, and stays: ${brief(shown)}`);
  assert.deepEqual(await kept(), { hide_settled_outcomes: true, hide_settled_threads: true, hide_settled_discussions: true }, "the hub keeps all three");
});

test("3b: held 1000ms while General stays on screen: the switch never flips back, through the answer and the row clearing its own choice", async () => {
  await noToasts();
  await openGeneral();
  assert.equal(await app.run(`${SW("Show settled threads")}.getAttribute('aria-checked')`), "false");
  proxy.hold("member.set_ui_prefs", {});
  await sampleAfter(app, PROBE("Show settled threads"), `() => ${SW("Show settled threads")}.click()`);
  const off = await proxy.seen("member.set_ui_prefs");
  assert.deepEqual(off.args, { hide_settled_threads: false });
  await sampled(app, 5);
  await letGo(off, 1000);
  await keptUntil("hide_settled_threads off", (p) => p?.hide_settled_threads !== true);
  await app.until(`${SW("Show settled threads")}.getAttribute('aria-busy') === null`, 10_000);
  await sleep(500);
  await sampled(app, 6, `r.t > ${off.forwardedAt}`);
  let rows = await stopSamples(app);
  assert.ok(off.forwardedAt - off.heldAt >= 980, `held ${off.forwardedAt - off.heldAt}ms`);
  assert.ok(rows.every((r) => r.where === "settings"), "General stayed on screen");
  assert.ok(rows.filter((r) => r.t > off.forwardedAt).length >= 5, `sampled after the answer: ${brief(rows)}`);
  assert.deepEqual(rows.filter((r) => r.sw !== "true"), [], `flipped back while held, at the answer or after: ${brief(rows.filter((r) => r.sw !== "true"))}`);

  step("and on again, held 1000ms, General still on screen");
  proxy.hold("member.set_ui_prefs", {});
  await sampleAfter(app, PROBE("Show settled threads"), `() => ${SW("Show settled threads")}.click()`);
  const on = await proxy.seen("member.set_ui_prefs");
  assert.deepEqual(on.args, { hide_settled_threads: true });
  await sampled(app, 5);
  await letGo(on, 1000);
  await keptUntil("hide_settled_threads on", (p) => p?.hide_settled_threads === true);
  await app.until(`${SW("Show settled threads")}.getAttribute('aria-busy') === null`, 10_000);
  await sleep(500);
  rows = await stopSamples(app);
  assert.deepEqual(rows.filter((r) => r.sw !== "false"), [], `flipped back: ${brief(rows.filter((r) => r.sw !== "false"))}`);
  assert.deepEqual(await kept(), { hide_settled_outcomes: true, hide_settled_threads: true, hide_settled_discussions: true });
});

test("4: with all three on, ⌘K still finds and opens a settled outcome, a settled Home thread and a settled discussion", async () => {
  assert.deepEqual(await kept(), { hide_settled_outcomes: true, hide_settled_threads: true, hide_settled_discussions: true });
  await go(null);
  await searchOpen(s.t.goal, s.t.goal, outcomeOpen(s.t.goal), /Settled/);
  await searchOpen(s.t.only, s.t.only, outcomeOpen(s.t.only), /Settled/);
  await searchOpen(s.t.home, s.t.home, threadOpen(s.t.home), undefined, "Threads");
  // A settled Discussion (the member wrote in it) is found as a Discussion, never as a thread.
  await searchOpen(s.t.talk, s.t.talk, threadOpen(s.t.talk), undefined, "Discussions");
});

test("5: Settings' search finds the three switches by their spoken names, and opens General at them", async () => {
  await openGeneral();
  const INPUT = `document.querySelector('.us-side input[aria-label="Search settings"]')`;
  await app.run(`(() => { const i = ${INPUT}; i.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'hide settled'); i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  const NAMES = `[...document.querySelectorAll('.us-side .us-side-row')].map((b) => b.querySelector('.us-side-t')?.textContent.trim())`;
  await app.until(`${NAMES}.includes('Show settled discussions')`, 10_000);
  const names = await app.run(NAMES);
  for (const n of ["Show settled outcomes", "Show settled threads", "Show settled discussions"]) assert.ok(names.includes(n), `${n}: ${J(names)}`);
  await go(null);
  await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "devices" } })`);
  await app.until(`!!${INPUT}`, 10_000);
  await app.run(`(() => { const i = ${INPUT}; i.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'hide settled threads'); i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await app.until(`[...document.querySelectorAll('.us-side .us-side-row')].some((b) => b.querySelector('.us-side-t')?.textContent.trim() === 'Show settled threads')`, 10_000);
  await app.run(`[...document.querySelectorAll('.us-side .us-side-row')].find((b) => b.querySelector('.us-side-t')?.textContent.trim() === 'Show settled threads').click()`);
  await app.until(`location.hash.includes('settings/general') && !!${SW("Show settled threads")}`, 10_000);

  step("all off again: nothing kept, every fold back");
  for (const [spoken, field] of [["Show settled outcomes", "hide_settled_outcomes"], ["Show settled threads", "hide_settled_threads"], ["Show settled discussions", "hide_settled_discussions"]]) await flip(spoken, field, false);
  assert.equal(await kept(), undefined, "every switch off: no ui_prefs");
  await go(s.quiet);
  await app.until(`${listShows(s.t.chat)} && ${OUT_HEAD} && ${OUT_SETTLED}`, 15_000);

  const errors = app.said.filter((x) => (x.level === "error" && !x.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(x.text));
  assert.deepEqual(errors, [], "no errors on the console");
});
