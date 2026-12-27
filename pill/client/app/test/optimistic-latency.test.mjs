// Optimistic writes under a slow line (UI Quality Gate L2b, waves/active #13367 §2): a real hub and a real Chrome, with
// a small proxy of the test's own between them that holds a command on its way to the hub for as long as a test says,
// or answers it itself with a refusal the hub never saw. Every row that writes at once must show what the member chose
// for the whole of the wait, through rows the hub pushes meanwhile, and only then settle on the hub's answer: the
// chosen value kept when the hub takes it, the saved one back (and said) when it is refused.
//
// The proxy (`createLatencyProxy`, latency-proxy.mjs) speaks the WebSocket protocol (RFC 6455) itself with Node's own modules: it serves
// the demo's HTTP as it is, and on `/feed` reads every frame both ways, so a held frame goes up whole and a frame of its
// own goes down between the hub's. It asks the hub for no compression (`Sec-WebSocket-Extensions` left out), so each
// frame is the line's own: `[1 (version), 0 (flags), ...JSON]`. A held command is held alone: every frame after it
// (pings, reads, other commands) goes on at once, with no head-of-line wait behind it.
//
//   1. Agents, Auto-settle (`workspace.set_auto_settle`) held 800ms: 7 days shown, busy, the hub unchanged, then kept.
//   2. Auto-settle refused after 600ms: 24 hours shown while it waits, then 7 days again and the refusal said.
//   3. General, Merge drafts (`workspace.set_drafts_window`) held 1200ms, while the workspace row is pushed anew (the
//      assistant renamed elsewhere) and Appearance (this device's own) is changed: neither goes back.
//   4. Places, This Mac, On (`place.update`) held 900ms then refused after 600ms.
//   5. Wiki, Hive Review (`wiki.review_schedule_set`, #12956): Every 6 hours held 1000ms while its schedule row is pushed
//      anew: no snap back to Off, Disable when inactive drawn at once; Every day refused: back to Every 6 hours.
//   6. Roles, where Tester runs (`role.update` with `target`) held 900ms then kept; cleared and refused after 600ms:
//      back to the place, and the refusal said under the picker.
//   8. Notifications (Mobile M5), Threads done (`member.set_notification_prefs`) Off held 900ms: off the whole wait, then
//      kept; Quiet hours On refused after 600ms: on while it waits, then Off again and the refusal said; its patch is
//      whole, never `start == end`.
//   8. Project settings, Can notify you (`project.set_notifications`) Off held 900ms: off at once, Allow agent pings gone
//      at once, then kept.

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";
import { createLatencyProxy } from "./latency-proxy.mjs";

// Roles as it was is drawn only on a hub that does not offer the redesigned one (`roles/RolesScreen.tsx`): the demo's is
// told to leave that out, and the Appearance area with it.
const OLDER = { PILL_HUB_FEATURES: "-roles_ux_v2,-appearance_customization" };

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (what) => console.log(`step: ${what}`);

/**
 * The hub's own program, never blocking: the proxy's held frames are timers in this process, so a command run with
 * `execFileSync` would stall them and stretch every wait.
 */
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
const hubCmd = (hub, name, args) => hubCli(hub, ["cmd", name, J(args)]);
const hubRows = async (hub, kind) => {
  const out = await hubCli(hub, ["get", "rows", J({ kind })]);
  return Array.isArray(out?.result) ? out.result.map((r) => r.row) : [];
};
const hubRead = async (hub, name, args) => (await hubCli(hub, ["read", name, J(args)]))?.result;
const workspace = async (hub) => (await hubRows(hub, "workspace"))[0] ?? {};

// ------------------------------------------------------------------ the page

/** A ledger row of the Settings page by its name (`.us-row-n`). */
const ROW = (name) => `[...document.querySelectorAll('.us-page .us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
/** Any toast on screen: every card up in the app's one stack (`kit/Toast.tsx`), a refused row's and a copy's alike. */
const TOASTS = `[...document.querySelectorAll('.u-toasts .u-toast-item:not([data-leaving]) .u-toast-t')].map((e) => e.textContent.trim()).filter(Boolean)`;
/** A choice row as the page draws it now: its select's value, the words shown, whether it waits. */
const choiceProbe = (name) => `() => { const r = ${ROW(name)}; return { v: r?.querySelector('select')?.value ?? null, shown: r?.querySelector('.us-pick-v')?.textContent.trim() ?? null, busy: r?.querySelector('.us-row.us-pick')?.getAttribute('aria-busy') ?? null, toasts: ${TOASTS} }; }`;

/**
 * Runs `action` in the page and then samples `probe` every `every` ms (the first at +`every`: Solid draws a change on
 * its next flush, not inside the event) until `stopSamples`; every sample carries `t`, `Date.now()` in the page.
 * Every 25ms: a busy headless page runs a late `setInterval` once, not once for each tick it missed, so a long task
 * mid-wait costs the samples it covers; at 25ms a wait keeps enough of them to be read (`sampledThrough`).
 * The page's long tasks and long animation frames meanwhile are kept too (`longTasks`), on the samples' clock: the
 * offset `Date.now() - performance.now()` taken as sampling starts, never `timeOrigin`, which drifts from the wall clock
 * over a page as long-lived as this suite's.
 */
const sampleAfter = async (app, probe, action, every = 25) => {
  await quiet(app);
  sampledEvery = every;
  watchHost();
  return app.run(`(() => {
    clearInterval(window.__smp?.tick);
    for (const w of window.__smp?.watch ?? []) w.disconnect();
    const probe = ${probe};
    const s = (window.__smp = { rows: [], long: [], watch: [] });
    const off = Date.now() - performance.now();
    s.keep = (k, l) => { for (const e of l) s.long.push({ k, t: Math.round(off + e.startTime), ms: Math.round(e.duration) }); };
    // The page busy meanwhile (a sample missed is said as the page busy, \`spread\`): its long tasks, and its long
    // animation frames, which count the rendering a long task leaves out.
    for (const [k, type] of [["task", "longtask"], ["frame", "long-animation-frame"]]) {
      try {
        const w = new PerformanceObserver((l) => s.keep(k, l.getEntries()));
        w.observe({ type });
        w.k = k;
        s.watch.push(w);
      } catch {}
    }
    const take = () => { try { s.rows.push({ t: Date.now(), ...probe() }); } catch (e) { s.rows.push({ t: Date.now(), err: String(e) }); } };
    const at = Date.now();
    (${action})();
    s.tick = setInterval(take, ${every});
    return at;
  })()`);
};
/**
 * Waits for the page to be quiet before a wait is opened: `ms` of 50ms ticks each on time (one late by more than 30ms
 * is the page busy: a long task, a long frame, a screen still drawing), `cap` at most. A hold armed while the page is
 * still drawing the screen just opened (Roles' first draw has held the page ~1.1s) leaves the wait unseen, its samples
 * too few to read (#6, job_01MAB8ND8P0R80DXDYXZHZHKQP run 3: 1 sample over 901ms, 882ms busy), and proves nothing.
 */
const quiet = (app, ms = 500, cap = 5_000) =>
  app.run(`new Promise((done) => {
    const t0 = performance.now();
    let calm = t0;
    let prev = t0;
    const tick = () => {
      const n = performance.now();
      if (n - prev > 80) calm = n;
      prev = n;
      if (n - calm >= ${ms} || n - t0 >= ${cap}) done(Math.round(n - t0));
      else setTimeout(tick, 50);
    };
    setTimeout(tick, 50);
  })`);
/** The interval the last samples were taken at (`sampleAfter`'s `every`). */
let sampledEvery = 25;
/** The page busy while the last samples were taken (`sampleAfter`): `{ k: "task" | "frame" | "host", t, ms }`, the samples' clock (`watchHost`: the machine paused). */
let longTasks = [];
/**
 * This process's own stalls while the samples are taken: a 10ms tick here late by more than 50ms, `{ k: "host", t, ms }`
 * on the same wall clock as the page's. The page and this process stalled at once is the machine paused (a sandbox VM
 * not run for ~280ms: #1, job_01MABCNXG1R2P0FB30S80P2XZ6 run 1, a 284ms stretch with no sample and no long task or
 * frame of the page's, never seen with #1 run alone 24 times, job_01MABF37NR8P7GDAEW9MDPZF9C), when the page could draw
 * nothing either; a stretch only the page lost is still the page's, and still fails (`sampledThrough`). Counted for that
 * stretch check alone: never as time the page had free to sample, nor towards a deadline (`busySpans`). This process
 * does nothing of its own that long while samples run: it awaits the page, the proxy and the hub's program.
 */
let hostStalls = [];
let hostTick;
const watchHost = () => {
  clearInterval(hostTick);
  hostStalls = [];
  let prev = Date.now();
  hostTick = setInterval(() => {
    const n = Date.now();
    if (n - prev > 60) hostStalls.push({ k: "host", t: prev + 10, ms: n - prev - 10 });
    prev = n;
  }, 10);
  hostTick.unref?.();
};
const stopSamples = async (app) => {
  clearInterval(hostTick);
  const got = await app.run(`(() => { const s = window.__smp; clearInterval(s?.tick); for (const w of s?.watch ?? []) { s.keep(w.k, w.takeRecords?.() ?? []); w.disconnect(); } return { rows: s?.rows ?? [], long: s?.long ?? [] }; })()`);
  longTasks = [...got.long, ...hostStalls];
  return got.rows;
};
/** Picks a value in a native select as a person does: its value set, then `change`. */
const pickIn = (select, value) => `() => { const s = ${select}; s.value = ${J(value)}; s.dispatchEvent(new Event('input', { bubbles: true })); s.dispatchEvent(new Event('change', { bubbles: true })); }`;
/** A press on one of the short choices that stand on a row. */
const pressIn = (seg, name) => `() => { [...${seg}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${J(name)}).click(); }`;
/** Samples outside a window, said briefly for a failure. */
const brief = (rows) => J(rows.slice(0, 6).map((r) => ({ ...r, t: r.t })));
/**
 * The page's busy stretches (`longTasks`, tasks and frames merged) as `[start, end]`, in order. `host`: this process's
 * own stalls too (`watchHost`), for the stretch check alone (`sampledThrough`), where the page lost the stretch as well;
 * never for how much of a wait was free to sample, nor for a deadline (`dueBy`).
 */
const busySpans = (host = false) => {
  const spans = longTasks.filter((l) => host || l.k !== "host").map((l) => [l.t, l.t + l.ms]).sort((a, b) => a[0] - b[0]);
  const out = [];
  for (const [a, b] of spans) {
    const last = out.at(-1);
    if (last && a <= last[1]) last[1] = Math.max(last[1], b);
    else out.push([a, b]);
  }
  return out;
};
/** How long the page was busy within `a`..`b` (`busySpans`, each moment once). */
const busyIn = (a, b, host = false) => busySpans(host).reduce((n, [s, e]) => n + Math.max(0, Math.min(b, e) - Math.max(a, s)), 0);
/** The page's long tasks and frames within `from`..`to`, from `from`, for a failure. */
const busyAbout = (from, to) => J(longTasks.filter((l) => l.t < to && l.t + l.ms > from).map((l) => ({ ...l, t: l.t - from })));
/**
 * How a wait (`from`..`to`, the page's clock) was sampled, for a failure: how many, over how long, the longest stretch
 * with none, and the page's long tasks in it (a page too busy to sample is said as that, never read as a snap back).
 */
const spread = (flight, from, to) => {
  let gap = 0;
  let at = from;
  for (const r of flight) (gap = Math.max(gap, r.t - at)), (at = r.t);
  const long = longTasks.filter((l) => l.k !== "host" && l.t < to && l.t + l.ms > from);
  return `${flight.length} samples over ${to - from}ms, the longest gap ${Math.max(gap, to - at)}ms; ${long.length} long tasks and frames (${busyIn(from, to)}ms busy, the longest ${Math.max(0, ...long.map((l) => l.ms))}ms)`;
};
/**
 * The wait (`from`..`to`) was seen through, so what its samples show holds up to its answer: at least `least` samples
 * (4 by default; 25ms asks for about 40 a second), one in its last third, and no stretch without one longer than four
 * intervals (`4 * every`, 100ms at 25ms) that the page being busy does not explain. The count and the last third are
 * asked of the page's free time (one sample per four intervals of it, `least` at most and one at least, never none;
 * the last third only when more than four intervals of it are free): the stretches are what prove the wait seen, the
 * count only backs them. A count alone failed whenever the
 * page was busy: under a loaded suite a single long task of ~300ms can open the wait (#6 kept 7 samples over 602ms),
 * and a snap back mid-wait stays until the answer, so the last third still sees it. And a count with one in the last
 * third still let a quiet stretch of the wait go unseen: every stretch between `from`, each sample and `to` is
 * measured, less the time a long task or long frame (`longTasks`) covers of it; what is left past the limit fails, the
 * gap and the page's long tasks said.
 */
const sampledThrough = (flight, from, to, what = "sampled through the wait", least = 4) => {
  assert.ok(Number.isFinite(from) && Number.isFinite(to) && to > from, `${what}: the wait's ends (${from}..${to})`);
  const limit = 4 * sampledEvery;
  const last = to - (to - from) / 3;
  // Asked of the time the page was free to sample: a page held by its own action's redraw for most of a short wait
  // (#16: a 444ms task from the click in a 503ms wait; #17b: a 207ms frame over the whole of it) could take none.
  const free = to - from - busyIn(from, to);
  // One at least, always: a wait with no sample at all was never seen, however busy the page (a page frozen through
  // the whole of it is caught so, as the count alone caught it before).
  const want = Math.max(1, Math.min(least, Math.floor(free / limit)));
  const lastFree = to - last - busyIn(last, to);
  const waived = lastFree <= limit && !flight.some((r) => r.t >= last);
  const ok = flight.length >= want && (lastFree <= limit || flight.some((r) => r.t >= last));
  assert.ok(ok, `${what}: ${spread(flight, from, to)}; at least ${want} wanted (${least} over ${Math.round(free)}ms free), one in its last third (from +${Math.round(last - from)}ms, ${Math.round(lastFree)}ms free): ${J(flight.map((r) => r.t - from))}; long tasks and frames: ${busyAbout(from, to)}`);
  const at = [from, ...flight.map((r) => r.t).filter((t) => t >= from && t <= to), to];
  const gaps = [];
  let worst = 0;
  for (let i = 1; i < at.length; i++) {
    const [a, b] = [at[i - 1], at[i]];
    if (b - a <= limit) continue;
    const unexplained = b - a - busyIn(a, b, true);
    worst = Math.max(worst, unexplained);
    if (unexplained > limit) gaps.push({ gap: `+${a - from}..+${b - from}`, ms: b - a, busy: b - a - unexplained });
  }
  assert.deepEqual(gaps, [], `${what}: a stretch with no sample the page being busy does not explain (over ${limit}ms): ${J(gaps)}; ${spread(flight, from, to)}; long tasks and frames: ${busyAbout(from, to)}; samples: ${J(flight.map((r) => r.t - from))}`);
  const paused = longTasks.filter((l) => l.k === "host" && l.t < to && l.t + l.ms > from);
  console.log(`sampled: ${what}: ${spread(flight, from, to)}; ${want} of ${least} wanted over ${Math.round(free)}ms free${waived ? `; last third waived (${Math.round(lastFree)}ms free)` : ""}; the longest gap unexplained ${worst}ms of ${limit}ms; host paused ${paused.length}x ${J(paused.map((l) => [l.t - from, l.ms]))}`);
};
/**
 * When a change said to be drawn within `budget` ms of `from` must show: `from + budget`, pushed on by as long as the
 * page was busy meanwhile (`busyIn`, long tasks and frames): a page that cannot run cannot draw, and a sample taken
 * then is said as the page busy, never read as the change late.
 */
const dueBy = (from, budget) => {
  let due = from + budget;
  // In order, each busy stretch begun before the deadline as it stands pushes it on by as much of itself as is past `from`.
  for (const [s, e] of busySpans(false)) {
    if (s >= due) break;
    if (e > from) due += e - Math.max(s, from);
  }
  return due;
};

let app;
let proxy;

/**
 * The first command of that name the proxy saw since it was held (`proxy.seen`); none in time, a failure that says
 * where the page's line stood (open or not, through the proxy or not, how many commands wait) and what the proxy saw.
 */
async function seen(name) {
  try {
    return await proxy.seen(name);
  } catch (e) {
    const page = await app
      .run(`(() => { const s = __pill.the().status; return JSON.stringify({ port: location.port, line: s.line, why: s.why ?? null, waiting: s.waiting, caughtUp: s.caughtUp, writer: s.writer }); })()`)
      .catch((x) => `unread: ${String(x?.message ?? x).slice(0, 200)}`);
    throw new Error(`${e.message}; the page: ${page}; lines through the proxy: ${proxy.lines()}; proxy on ${proxy.port}`);
  }
}

/**
 * The proxy holds `cmd` its `ms` yet: not sent, or (when this process ran late, `seen` and a sleep outlasting the hold
 * under a loaded suite: #12, job_01MABBA8VKN3K3DH8VQRCYV622 run 4) sent no sooner than `ms` after it was held. Its own
 * timer letting it go early, never this process's lateness, is what fails.
 */
function heldSoFar(cmd, ms) {
  if (cmd.forwardedAt === undefined && cmd.refusedAt === undefined) return;
  assert.ok(cmd.forwardedAt !== undefined && cmd.forwardedAt - cmd.heldAt >= ms - 20, `still held, ${ms}ms: ${J(cmd)}`);
  console.log(`held: ${cmd.name} sent at +${cmd.forwardedAt - cmd.heldAt}ms, before the check (+${Date.now() - cmd.heldAt}ms) came`);
}

/**
 * A hub read meant for mid-flight (the command still held by the proxy), judged by `check` only if the proxy still held
 * it once the read was back: a read through the hub's own program can take hundreds of ms under a loaded suite and
 * outlast the hold (#12, job_01MAB9SXKRSN9EXFH56JTQN4R6: "the hub unchanged mid-flight" read after the 800ms hold had
 * let the snooze go). Then it says nothing of mid-flight, and it is said so in the log, never failed or passed on it.
 */
async function whileHeld(cmd, read, check) {
  const at = Date.now();
  const v = await read();
  if (cmd.forwardedAt === undefined) return check(v);
  console.log(`mid-flight: ${cmd.name ?? "the command"} sent at +${cmd.forwardedAt - cmd.heldAt}ms, before the hub's read (from +${at - cmd.heldAt}ms) was back: not judged`);
}

/** Waits for every toast to be gone, so a refusal's own is not mistaken for an earlier test's. */
const noToasts = () => app.until(`${TOASTS}.length === 0`, 15_000);

/** Opens a Settings address on the proxied page and waits for its page's name. */
async function openSettings(area, ...path) {
  await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: ${J(area)}${path.length ? `, path: ${J(path)}` : ""} } })`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 15_000);
}

// The app outlives `before`, whose own `t.signal` node:test never aborts, not even as the hook times out: the launch takes
// this one, aborted by `after`, which runs even then (browser-launch-cleanup.test.mjs).
const stop = new AbortController();
before(async () => {
  // A hub with no Appearance area, on any release track: General keeps the mode's own row, which 3 changes beside Approvals.
  app = await withHubEnv(OLDER, () => openApp({ width: 1440, height: 900, signal: stop.signal }));
  proxy = await createLatencyProxy(app.port);
  // The same app, through the proxy: its own origin, so it pairs from the proxy's `/pill.json` and dials its `/feed`.
  await app.send("Page.navigate", { url: `http://127.0.0.1:${proxy.port}/` });
  await app.until(`location.port === ${J(String(proxy.port))} && typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp && !document.querySelector('.scr.app.isync')`, 60_000);
  assert.ok(proxy.lines() >= 1, "the page's feed runs through the proxy");
});

after(async () => {
  clearInterval(hostTick);
  await proxy?.close().catch(() => {});
  await app?.close();
  stop.abort();
});

test("1: Auto-settle held 800ms: 7 days shown and busy the whole wait, no snap back, the hub unchanged until it is sent; then kept", async () => {
  step("Agents, Auto-settle: Off to start");
  await openSettings("agents");
  await app.until(`!!${ROW("Auto-settle")}?.querySelector('select') && !${ROW("Auto-settle")}.querySelector('select').disabled`, 15_000);
  assert.equal((await workspace(app.hub)).auto_settle_after_ms ?? null, null, "off on the hub");
  assert.equal(await app.run(`${ROW("Auto-settle")}.querySelector('select').value`), "");

  proxy.hold("workspace.set_auto_settle", { delayMs: 800 });
  const picked = await sampleAfter(app, choiceProbe("Auto-settle"), pickIn(`${ROW("Auto-settle")}.querySelector('select')`, "604800000"));
  const cmd = await seen("workspace.set_auto_settle");
  assert.equal(cmd.args?.after_ms, 604_800_000, J(cmd));
  assert.ok(cmd.heldAt, "held by the proxy");
  // Mid-flight the hub has not heard of it.
  await sleep(350);
  heldSoFar(cmd, 800);
  await whileHeld(cmd, async () => (await workspace(app.hub)).auto_settle_after_ms ?? null, (v) => assert.equal(v, null, "the hub unchanged mid-flight"));
  // Then the hub takes it.
  await app.until(`${ROW("Auto-settle")}.querySelector('.us-row.us-pick').getAttribute('aria-busy') === null`, 10_000);
  for (let i = 0; i < 100 && (await workspace(app.hub)).auto_settle_after_ms !== 604_800_000; i++) await sleep(50);
  await sleep(400);
  const rows = await stopSamples(app);
  assert.ok(cmd.forwardedAt && cmd.forwardedAt - cmd.heldAt >= 780, `held ${cmd.forwardedAt - cmd.heldAt}ms`);
  const flight = rows.filter((r) => r.t < cmd.forwardedAt);
  sampledThrough(flight, picked, cmd.forwardedAt, "sampled through the flight");
  const back = rows.filter((r) => r.v !== "604800000" || r.shown !== "7 days");
  assert.deepEqual(back, [], `snapped back while it was on its way or after the answer (picked at ${picked}, sent at ${cmd.forwardedAt}): ${brief(back)}`);
  const idle = flight.filter((r) => r.t > picked + 40 && r.busy !== "true");
  assert.deepEqual(idle, [], `aria-busy="true" for the whole wait: ${brief(idle)}`);
  const last = rows.at(-1);
  assert.equal(last.busy, null, "busy no longer once answered");
  assert.equal((await workspace(app.hub)).auto_settle_after_ms, 604_800_000, "the hub keeps 7 days");
  assert.equal(await app.run(`${ROW("Auto-settle")}.querySelector('select').value`), "604800000");
});

test("2: Auto-settle refused after 600ms: 24 hours shown while it waits, then 7 days again, the hub unchanged and the refusal said", async () => {
  await openSettings("agents");
  await app.until(`${ROW("Auto-settle")}?.querySelector('select')?.value === '604800000'`, 15_000);
  proxy.hold("workspace.set_auto_settle", { delayMs: 600, refuse: { reason: "Auto-settle change refused" } });
  const picked = await sampleAfter(app, choiceProbe("Auto-settle"), pickIn(`${ROW("Auto-settle")}.querySelector('select')`, "86400000"));
  const cmd = await seen("workspace.set_auto_settle");
  assert.equal(cmd.args?.after_ms, 86_400_000, J(cmd));
  await app.until(`${ROW("Auto-settle")}.querySelector('.us-row.us-pick').getAttribute('aria-busy') === null && ${ROW("Auto-settle")}.querySelector('select').value === '604800000'`, 10_000);
  await app.until(`${TOASTS}.includes('Auto-settle change refused')`, 5_000);
  await sleep(300);
  const rows = await stopSamples(app);
  assert.ok(cmd.refusedAt && cmd.refusedAt - cmd.heldAt >= 580 && cmd.forwardedAt === undefined, `refused by the proxy, never sent: ${J(cmd)}`);
  const flight = rows.filter((r) => r.t < cmd.refusedAt);
  sampledThrough(flight, picked, cmd.refusedAt);
  const off = flight.filter((r) => r.v !== "86400000" || r.shown !== "24 hours" || (r.t > picked + 40 && r.busy !== "true"));
  assert.deepEqual(off, [], `24 hours held and busy while it waits: ${brief(off)}`);
  assert.ok(flight.every((r) => !r.toasts.length), `nothing said before the refusal: ${brief(flight.filter((r) => r.toasts.length))}`);
  const settled = rows.filter((r) => r.t > cmd.refusedAt + 150);
  assert.ok(settled.length > 0 && settled.every((r) => r.v === "604800000" && r.shown === "7 days" && r.busy === null), `back to 7 days once refused: ${brief(settled.filter((r) => r.v !== "604800000"))}`);
  assert.equal((await workspace(app.hub)).auto_settle_after_ms, 604_800_000, "the hub unchanged");
});

test("3: Merge drafts held 1200ms through a live workspace row and an Appearance change: no snap back, then kept", async () => {
  await openSettings("general");
  await app.until(`!!${ROW("Merge drafts")}?.querySelector('select') && !!${ROW("Appearance")}?.querySelector('.u-seg') && !!${ROW("Assistant name")}`, 15_000);
  const draftsBefore = String((await workspace(app.hub)).drafts_window ?? 0);
  assert.equal(await app.run(`${ROW("Merge drafts")}.querySelector('select').value`), draftsBefore);
  const want = draftsBefore === "300000" ? "900000" : "300000";
  const wantName = (await app.run(`[...${ROW("Merge drafts")}.querySelectorAll('option')].find((o) => o.value === ${J(want)})?.textContent.trim()`)) ?? "";
  assert.ok(wantName, `Merge drafts offers ${want}`);
  const modeBefore = await app.run(`document.querySelector('.scr.app').dataset.mode`);
  assert.equal(modeBefore, "ink", "Dark to start");
  const RENAMED = "Latency Pilot";

  const probe = `() => { const r = ${ROW("Merge drafts")}; return { v: r?.querySelector('select')?.value ?? null, shown: r?.querySelector('.us-pick-v')?.textContent.trim() ?? null, busy: r?.querySelector('.us-row.us-pick')?.getAttribute('aria-busy') ?? null, name: ${ROW("Assistant name")}?.textContent ?? '', mode: document.querySelector('.scr.app')?.dataset.mode ?? null, theme: ${ROW("Appearance")}?.querySelector('.u-seg > [aria-checked=true]')?.textContent.trim() ?? null }; }`;
  proxy.hold("workspace.set_drafts_window", { delayMs: 1200 });
  const picked = await sampleAfter(app, probe, pickIn(`${ROW("Merge drafts")}.querySelector('select')`, want));
  const cmd = await seen("workspace.set_drafts_window");
  assert.equal(String(cmd.args?.window), want, J(cmd));
  // ~300ms in: the assistant renamed elsewhere, so the hub pushes the workspace row anew, its drafts_window still the old.
  await sleep(Math.max(0, picked + 300 - Date.now()));
  const renamed = await hubCmd(app.hub, "workspace.name_assistant", { name: RENAMED });
  assert.notEqual(renamed?.ok, false, J(renamed));
  await app.until(`${ROW("Assistant name")}?.textContent.includes(${J(RENAMED)})`, 5_000);
  // ~600ms in: Appearance, this device's own, changed while Merge drafts waits.
  const lightAt = Date.now();
  await app.run(`(${pressIn(`${ROW("Appearance")}.querySelector('.u-seg')`, "Light")})()`);
  await app.until(`document.querySelector('.scr.app').dataset.mode === 'paper'`, 1_000);
  const paperIn = Date.now() - lightAt;
  assert.equal(cmd.forwardedAt, undefined, "Merge drafts still held while the row came and Appearance changed");
  await whileHeld(cmd, async () => String((await workspace(app.hub)).drafts_window ?? 0), (v) => assert.equal(v, draftsBefore, "the hub unchanged mid-flight"));
  // The answer.
  await app.until(`${ROW("Merge drafts")}.querySelector('.us-row.us-pick').getAttribute('aria-busy') === null`, 10_000);
  for (let i = 0; i < 100 && String((await workspace(app.hub)).drafts_window ?? 0) !== want; i++) await sleep(50);
  await sleep(400);
  const rows = await stopSamples(app);
  assert.ok(cmd.forwardedAt && cmd.forwardedAt - cmd.heldAt >= 1180, `held ${cmd.forwardedAt - cmd.heldAt}ms`);
  const flight = rows.filter((r) => r.t < cmd.forwardedAt);
  sampledThrough(flight, picked, cmd.forwardedAt, "sampled through the flight");
  assert.ok(flight.some((r) => r.name.includes(RENAMED)), "the live workspace row reached the page mid-flight");
  const back = rows.filter((r) => r.v !== want || r.shown !== wantName);
  assert.deepEqual(back, [], `Merge drafts snapped back (the pushed row carries the old ${draftsBefore}): ${brief(back)}`);
  const idle = flight.filter((r) => r.t > picked + 40 && r.busy !== "true");
  assert.deepEqual(idle, [], `busy the whole wait: ${brief(idle)}`);
  assert.equal(rows.at(-1).busy, null);
  assert.equal(String((await workspace(app.hub)).drafts_window ?? 0), want, "the hub keeps it");
  // Appearance: drawn at once (a frame or two) and never back to Dark while Merge drafts waited and answered.
  assert.ok(paperIn < 500, `Light drawn at once: ${paperIn}ms`);
  const paperBack = rows.filter((r) => r.t > lightAt + 150 && (r.mode !== "paper" || r.theme !== "Light"));
  assert.deepEqual(paperBack, [], `Appearance went back: ${brief(paperBack)}`);
  // And back to Dark, as at once.
  await app.run(`(${pressIn(`${ROW("Appearance")}.querySelector('.u-seg')`, "Dark")})()`);
  await app.until(`document.querySelector('.scr.app').dataset.mode === 'ink' && document.documentElement.dataset.mode === 'ink'`, 1_000);
  await sleep(300);
  assert.equal(await app.run(`document.querySelector('.scr.app').dataset.mode`), "ink", "Dark stays");
});

test("4: Places, This Mac, On: Off held 900ms then kept; On refused after 600ms goes back to Off and is said", async () => {
  const mac = (await hubRows(app.hub, "place")).find((p) => p.name === "This Mac");
  assert.ok(mac, "the seeded This Mac place");
  if (mac.state === "off") assert.notEqual((await hubCmd(app.hub, "place.update", { place: mac.id, state: "on" }))?.ok, false);
  const macState = async () => (await hubRows(app.hub, "place")).find((p) => p.id === mac.id)?.state ?? "on";
  await openSettings("places", mac.id);
  await app.until(`(document.querySelector('.us-page #us-t')?.textContent ?? '') === 'This Mac'`, 15_000);
  const SW = `${ROW("On")}?.querySelector('[role=switch]')`;
  await app.until(`${SW}?.getAttribute('aria-checked') === 'true'`, 15_000);
  const probe = `() => { const s = ${SW}; return { on: s?.getAttribute('aria-checked') ?? null, busy: s?.getAttribute('aria-busy') ?? s?.closest('[aria-busy]')?.getAttribute('aria-busy') ?? null, why: document.querySelector('.us-page .why')?.textContent.trim() ?? '', toasts: ${TOASTS} }; }`;
  await noToasts();

  step("Off, held 900ms");
  proxy.hold("place.update", { delayMs: 900 });
  const picked = await sampleAfter(app, probe, `() => ${SW}.click()`);
  const cmd = await seen("place.update");
  assert.equal(cmd.args?.state, "off", J(cmd));
  await sleep(450);
  heldSoFar(cmd, 900);
  await whileHeld(cmd, macState, (v) => assert.equal(v, "on", "the hub still on mid-flight"));
  await app.until(`(${SW}?.getAttribute('aria-busy') ?? null) === null && ${SW}?.getAttribute('aria-checked') === 'false'`, 10_000);
  for (let i = 0; i < 100 && (await macState()) !== "off"; i++) await sleep(50);
  await sleep(300);
  let rows = await stopSamples(app);
  assert.ok(cmd.forwardedAt && cmd.forwardedAt - cmd.heldAt >= 880, `held ${cmd.forwardedAt - cmd.heldAt}ms`);
  const flight = rows.filter((r) => r.t < cmd.forwardedAt);
  sampledThrough(flight, picked, cmd.forwardedAt, "sampled through the flight");
  const back = rows.filter((r) => r.on !== "false");
  assert.deepEqual(back, [], `the switch went back on while Off was on its way or after: ${brief(back)}`);
  const idle = flight.filter((r) => r.t > picked + 40 && r.busy !== "true");
  assert.deepEqual(idle, [], `aria-busy="true" the whole wait: ${brief(idle)}`);
  assert.equal(await macState(), "off", "the hub keeps it off");

  step("On, refused after 600ms");
  proxy.hold("place.update", { delayMs: 600, refuse: { reason: "This place is held by the test" } });
  await app.until(`(${SW}?.getAttribute('aria-busy') ?? null) === null`, 5_000);
  const picked2 = await sampleAfter(app, probe, `() => ${SW}.click()`);
  const cmd2 = await seen("place.update");
  assert.ok(cmd2 !== cmd && cmd2.args?.state === "on", J(cmd2));
  await app.until(`${SW}?.getAttribute('aria-checked') === 'false' && (${SW}?.getAttribute('aria-busy') ?? null) === null && Date.now() > ${picked2 + 600}`, 10_000);
  await sleep(300);
  rows = await stopSamples(app);
  assert.ok(cmd2.refusedAt && cmd2.forwardedAt === undefined, `refused, never sent: ${J(cmd2)}`);
  const flight2 = rows.filter((r) => r.t < cmd2.refusedAt);
  sampledThrough(flight2, picked2, cmd2.refusedAt);
  const off2 = flight2.filter((r) => r.on !== "true" || (r.t > picked2 + 40 && r.busy !== "true"));
  assert.deepEqual(off2, [], `On held and busy while it waits: ${brief(off2)}`);
  const after2 = rows.filter((r) => r.t > cmd2.refusedAt + 150);
  assert.ok(after2.length > 0 && after2.every((r) => r.on === "false"), `back to Off once refused: ${brief(after2)}`);
  assert.ok(flight2.every((r) => !r.why && !r.toasts.length), `nothing said before the refusal: ${brief(flight2.filter((r) => r.why || r.toasts.length))}`);
  // Said in the hub's words under the section (`plainWords` keeps a plain sentence as it is), and by the row's toast.
  const said = after2.filter((r) => r.why === "This place is held by the test");
  assert.ok(said.length > 0, `the refusal is said once it comes, in its own words under the section: ${brief(after2)}`);
  assert.ok(after2.some((r) => r.toasts.includes("Not saved")), `and the row's toast "Not saved": ${brief(after2)}`);
  assert.equal(await macState(), "off", "the hub unchanged");
  // Left as found.
  await hubCmd(app.hub, "place.update", { place: mac.id, state: "on" });
});

test("5: Hive Review (#12956): Every 6 hours held 1000ms through a live schedule row: no snap back to Off, Disable when inactive at once; Every day refused goes back", async () => {
  const project = app.world.projects[0];
  const cadenceOnHub = async () => (await hubRead(app.hub, "wiki.index", { project }))?.schedule?.cadence ?? "off";
  assert.equal(await cadenceOnHub(), "off", "no schedule to start");
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "wiki" } })`);
  await app.until(`!!document.querySelector('.wk .wk-hive')`, 15_000);
  await app.run(`document.querySelector('.wk .wk-hive').click()`);
  const CAD = `document.querySelector('.u-sheet.wkr-sheet .wkr .wkr-cad select')`;
  const SKIP = `document.querySelector('.u-sheet.wkr-sheet .wkr .wkr-sw [role="switch"]')`;
  await app.until(`!!${CAD} && !${CAD}.disabled && ${CAD}.value === 'off'`, 15_000);
  assert.equal(await app.run(`!!${SKIP}`), false, "no Disable when inactive while Off");
  await noToasts();
  const probe = `() => ({ v: ${CAD}?.value ?? null, sw: !!${SKIP}, swOn: ${SKIP}?.getAttribute('aria-checked') ?? null, toasts: ${TOASTS} })`;

  step("Every 6 hours, held 1000ms, its schedule row pushed anew at ~250ms");
  proxy.hold("wiki.review_schedule_set", { delayMs: 1000 });
  const picked = await sampleAfter(app, probe, pickIn(CAD, "every_6h"));
  const cmd = await seen("wiki.review_schedule_set");
  assert.equal(cmd.args?.cadence, "every_6h", J(cmd));
  await sleep(Math.max(0, picked + 250 - Date.now()));
  // Made elsewhere while the pick waits: the hub pushes the project's schedule row, its cadence still Off and its skip
  // turned off. `pushStart`..`pushedAt` is the window the row may reach the page in (the hub sends it before it answers).
  const pushStart = Date.now();
  const pushed = await hubCmd(app.hub, "wiki.review_schedule_set", { project, skip_when_inactive: false });
  assert.notEqual(pushed?.ok, false, J(pushed));
  const pushedAt = Date.now();
  await sleep(250);
  heldSoFar(cmd, 1000);
  await whileHeld(cmd, cadenceOnHub, (v) => assert.equal(v, "off", "the hub still Off mid-flight"));
  for (let i = 0; i < 100 && (await cadenceOnHub()) !== "every_6h"; i++) await sleep(50);
  await sleep(500);
  let rows = await stopSamples(app);
  assert.ok(cmd.forwardedAt && cmd.forwardedAt - cmd.heldAt >= 980, `held ${cmd.forwardedAt - cmd.heldAt}ms`);
  const flight = rows.filter((r) => r.t < cmd.forwardedAt);
  sampledThrough(flight, picked, cmd.forwardedAt, "sampled through the flight");
  assert.ok(flight.some((r) => r.t > pushedAt), "sampled after the live row came");
  // The live row reached the page while the pick still waited, and the pick was drawn again over it: before it, the skip
  // as a new schedule has it (on); after it, the pushed row's (off), the cadence still the pick's.
  assert.ok(flight.some((r) => r.t < pushStart && r.v === "every_6h" && r.sw && r.swOn === "true"), `before the push, Every 6 hours with Disable when inactive on: ${brief(flight.filter((r) => r.t < pushStart))}`);
  assert.ok(flight.some((r) => r.t > pushedAt && r.v === "every_6h" && r.sw && r.swOn === "false"), `after the push, still mid-flight, Every 6 hours with the pushed row's Disable when inactive off: ${brief(flight.filter((r) => r.t > pushedAt))}`);
  const back = rows.filter((r) => r.v !== "every_6h");
  assert.deepEqual(back, [], `How often snapped back while Every 6 hours was on its way (picked at ${picked}, row pushed at ${pushedAt}, sent at ${cmd.forwardedAt}): ${brief(back)}`);
  const late = flight.filter((r) => r.t > picked + 150 && !r.sw);
  assert.deepEqual(late, [], `Disable when inactive drawn at once, mid-flight, not only on the hub's answer: ${brief(late)}`);
  assert.ok(rows.at(-1).sw && rows.at(-1).swOn === "false", `the switch after the answer, as the hub keeps it: ${J(rows.at(-1))}`);
  assert.equal(await cadenceOnHub(), "every_6h", "the hub keeps Every 6 hours");

  step("Every day, refused after 600ms");
  proxy.hold("wiki.review_schedule_set", { delayMs: 600, refuse: { reason: "Hive Review schedule refused" } });
  const picked2 = await sampleAfter(app, probe, pickIn(CAD, "every_day"));
  const cmd2 = await seen("wiki.review_schedule_set");
  assert.ok(cmd2 !== cmd && cmd2.args?.cadence === "every_day", J(cmd2));
  await app.until(`${TOASTS}.includes('Not saved') && Date.now() > ${picked2 + 600}`, 5_000);
  await sleep(300);
  rows = await stopSamples(app);
  assert.ok(cmd2.refusedAt && cmd2.forwardedAt === undefined, `refused, never sent: ${J(cmd2)}`);
  assert.ok(rows.filter((r) => r.t < cmd2.refusedAt).every((r) => !r.toasts.includes("Not saved")), "no toast before the refusal");
  assert.ok(rows.some((r) => r.t > cmd2.refusedAt && r.toasts.includes("Not saved")), `"Not saved" said once refused: ${brief(rows.filter((r) => r.t > cmd2.refusedAt))}`);
  const flight2 = rows.filter((r) => r.t < cmd2.refusedAt);
  sampledThrough(flight2, picked2, cmd2.refusedAt);
  const off2 = flight2.filter((r) => r.v !== "every_day");
  assert.deepEqual(off2, [], `Every day held while it waits: ${brief(off2)}`);
  const after2 = rows.filter((r) => r.t > cmd2.refusedAt + 150);
  assert.ok(after2.length > 0 && after2.every((r) => r.v === "every_6h"), `back to Every 6 hours once refused (picked at ${picked2}): ${brief(after2.filter((r) => r.v !== "every_6h"))}`);
  assert.equal(await cadenceOnHub(), "every_6h", "the hub unchanged");
  await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
});

test("6: Roles, where Tester runs: a place held 900ms then kept, no snap back; cleared and refused after 600ms goes back and is said", async () => {
  const project = app.world.projects[0];
  const tester = (await hubRows(app.hub, "role")).find((r) => r.name === "Tester" && r.scope?.project === project);
  assert.ok(tester, "the demo's Tester role");
  const targetOnHub = async () => (await hubRows(app.hub, "role")).find((r) => r.id === tester.id)?.target ?? null;
  await app.run(`location.hash = ${J(`#/p/${encodeURIComponent(project)}/roles`)}`);
  const CARD = `[...document.querySelectorAll('.rlp .rlc')].find((li) => li.querySelector('.rlh > b')?.textContent === 'Tester')`;
  const SEL = `${CARD}?.querySelector('.rl-at select')`;
  await app.until(`${SEL}?.options.length > 2`, 20_000);
  const place = await app.run(`[...${SEL}.options].find((o) => o.value && !o.disabled)?.value ?? null`);
  assert.ok(place, "a place to choose");
  const probe = `() => ({ v: ${SEL}?.value ?? null, why: ${CARD}?.querySelector('.rl-atn')?.textContent.trim() ?? '' })`;

  step("a place, held 900ms");
  proxy.hold("role.update", { delayMs: 900 });
  const picked0 = await sampleAfter(app, probe, pickIn(SEL, place));
  const cmd = await seen("role.update");
  assert.deepEqual(cmd.args, { role: tester.id, target: place }, J(cmd));
  await sleep(450);
  await whileHeld(cmd, targetOnHub, (v) => assert.equal(v, null, "the hub unchanged mid-flight"));
  for (let i = 0; i < 100 && (await targetOnHub()) !== place; i++) await sleep(50);
  await sleep(300);
  let rows = await stopSamples(app);
  assert.ok(cmd.forwardedAt && cmd.forwardedAt - cmd.heldAt >= 880, `held ${cmd.forwardedAt - cmd.heldAt}ms`);
  sampledThrough(rows.filter((r) => r.t < cmd.forwardedAt), picked0, cmd.forwardedAt, "sampled through the flight");
  const back = rows.filter((r) => r.v !== place);
  assert.deepEqual(back, [], `the picker went back while the place was on its way or after: ${brief(back)}`);
  assert.equal(await targetOnHub(), place, "the hub keeps it");

  step("cleared, refused after 600ms");
  proxy.hold("role.update", { delayMs: 600, refuse: { reason: "This role is held by the test" } });
  const picked = await sampleAfter(app, probe, pickIn(SEL, ""));
  const cmd2 = await seen("role.update");
  assert.ok(cmd2 !== cmd && J(cmd2.args) === J({ role: tester.id, clear: ["target"] }), J(cmd2));
  await app.until(`${SEL}?.value === ${J(place)} && Date.now() > ${picked + 600}`, 10_000);
  await sleep(300);
  rows = await stopSamples(app);
  assert.ok(cmd2.refusedAt && cmd2.forwardedAt === undefined, `refused by the proxy, never sent: ${J(cmd2)}`);
  const flight = rows.filter((r) => r.t < cmd2.refusedAt);
  sampledThrough(flight, picked, cmd2.refusedAt);
  const kept = flight.filter((r) => r.v !== "");
  assert.deepEqual(kept, [], `cleared while it waits (${spread(flight, picked, cmd2.refusedAt)}): ${brief(kept)}`);
  const after2 = rows.filter((r) => r.t > cmd2.refusedAt + 150);
  assert.ok(after2.length > 0 && after2.every((r) => r.v === place), `back to the place once refused: ${brief(after2)}`);
  assert.ok(after2.some((r) => r.why === "This role is held by the test"), `the refusal said under the picker: ${brief(after2)}`);
  assert.equal(await targetOnHub(), place, "the hub unchanged");
  // Left as found.
  await hubCmd(app.hub, "role.update", { role: tester.id, clear: ["target"] });
});

/** A switch row of a Settings page as drawn now: whether it is on, whether it waits, the toasts. */
const switchProbe = (sw) => `() => { const s = ${sw}; return { on: s?.getAttribute('aria-checked') ?? null, busy: s?.getAttribute('aria-busy') ?? null, toasts: ${TOASTS} }; }`;
const memberPrefs = async () => (await hubRows(app.hub, "member"))[0]?.notification_prefs ?? null;

test("7: Notifications: Threads done Off held 900ms then kept; Quiet hours On refused after 600ms goes back and is said", async () => {
  await noToasts();
  await openSettings("notifications");
  await app.until(`(document.querySelector('.us-page #us-t')?.textContent ?? '') === 'Notifications'`, 15_000);
  const SW = `${ROW("Threads done")}?.querySelector('[role=switch]')`;
  await app.until(`${SW}?.getAttribute('aria-checked') === 'true' && !${SW}.disabled`, 15_000);

  step("Threads done Off, held 900ms");
  proxy.hold("member.set_notification_prefs", { delayMs: 900 });
  const picked = await sampleAfter(app, switchProbe(SW), `() => ${SW}.click()`);
  const cmd = await seen("member.set_notification_prefs");
  assert.deepEqual(cmd.args, { categories: { thread_done: false } }, J(cmd));
  await sleep(450);
  heldSoFar(cmd, 900);
  await whileHeld(cmd, async () => (await memberPrefs())?.categories?.thread_done, (v) => assert.equal(v, undefined, "the hub unchanged mid-flight"));
  await app.until(`(${SW}?.getAttribute('aria-busy') ?? null) === null`, 10_000);
  for (let i = 0; i < 100 && (await memberPrefs())?.categories?.thread_done !== false; i++) await sleep(50);
  await sleep(300);
  let rows = await stopSamples(app);
  assert.ok(cmd.forwardedAt && cmd.forwardedAt - cmd.heldAt >= 880, `held ${cmd.forwardedAt - cmd.heldAt}ms`);
  sampledThrough(rows.filter((r) => r.t < cmd.forwardedAt), picked, cmd.forwardedAt, "sampled through the flight");
  const back = rows.filter((r) => r.on !== "false");
  assert.deepEqual(back, [], `Threads done went back on while Off was on its way or after (picked at ${picked}): ${brief(back)}`);
  assert.equal((await memberPrefs())?.categories?.thread_done, false, "the hub keeps it off");

  step("Quiet hours On, refused after 600ms");
  const Q = `${ROW("Quiet hours")}?.querySelector('[role=switch]')`;
  await app.until(`${Q}?.getAttribute('aria-checked') === 'false'`, 10_000);
  proxy.hold("member.set_notification_prefs", { delayMs: 600, refuse: { reason: "Quiet hours are held by the test" } });
  const picked2 = await sampleAfter(app, switchProbe(Q), `() => ${Q}.click()`);
  const cmd2 = await seen("member.set_notification_prefs");
  const q = cmd2.args?.quiet_hours;
  assert.ok(q && q.enabled === true && q.start_minute !== q.end_minute && typeof q.allow_blocking_asks === "boolean", `the whole quiet hours, never all day: ${J(cmd2.args)}`);
  await app.until(`${Q}?.getAttribute('aria-checked') === 'false' && (${Q}?.getAttribute('aria-busy') ?? null) === null && Date.now() > ${picked2 + 600}`, 10_000);
  await app.until(`${TOASTS}.includes('Quiet hours are held by the test')`, 5_000);
  rows = await stopSamples(app);
  assert.ok(cmd2.refusedAt && cmd2.forwardedAt === undefined, `refused, never sent: ${J(cmd2)}`);
  const flight = rows.filter((r) => r.t < cmd2.refusedAt);
  sampledThrough(flight, picked2, cmd2.refusedAt);
  const off = flight.filter((r) => r.on !== "true");
  assert.deepEqual(off, [], `On held while it waits: ${brief(off)}`);
  assert.ok(rows.filter((r) => r.t > cmd2.refusedAt + 150).every((r) => r.on === "false"), "back to Off once refused");
  assert.equal((await memberPrefs())?.quiet_hours ?? null, null, "the hub unchanged");
  // Left as found.
  await hubCmd(app.hub, "member.set_notification_prefs", { categories: { thread_done: true } });
});

test("8: Project settings, Can notify you Off held 900ms: off at once, Allow agent pings gone at once, then kept", async () => {
  await noToasts();
  const project = (await hubRows(app.hub, "project")).find((p) => p.state !== "archived");
  assert.ok(project, "a seeded project");
  const can = async () => ((await hubRows(app.hub, "project")).find((p) => p.id === project.id)?.settings?.notifications?.can_notify ?? true);
  await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "projects", path: [${J(project.id)}] } })`);
  const SW = `document.querySelector('.pjp [role=switch][aria-label="Can notify you"]')`;
  const PINGS = `document.querySelector('.pjp [role=switch][aria-label="Allow agent pings"]')`;
  await app.until(`${SW}?.getAttribute('aria-checked') === 'true' && !!${PINGS}`, 15_000);
  proxy.hold("project.set_notifications", { delayMs: 900 });
  const probe = `() => { const s = ${SW}; return { on: s?.getAttribute('aria-checked') ?? null, pings: !!${PINGS}, toasts: ${TOASTS} }; }`;
  const picked = await sampleAfter(app, probe, `() => ${SW}.click()`);
  const cmd = await seen("project.set_notifications");
  assert.deepEqual(cmd.args, { project: project.id, can_notify: false }, J(cmd));
  await sleep(450);
  heldSoFar(cmd, 900);
  await whileHeld(cmd, can, (v) => assert.equal(v, true, "the hub unchanged mid-flight"));
  for (let i = 0; i < 100 && (await can()) !== false; i++) await sleep(50);
  await sleep(400);
  const rows = await stopSamples(app);
  assert.ok(cmd.forwardedAt && cmd.forwardedAt - cmd.heldAt >= 880, `held ${cmd.forwardedAt - cmd.heldAt}ms`);
  sampledThrough(rows.filter((r) => r.t < cmd.forwardedAt), picked, cmd.forwardedAt, "sampled through the flight");
  const late = rows.filter((r) => r.t > picked + 120 && (r.on !== "false" || r.pings));
  assert.deepEqual(late, [], `off and Allow agent pings gone from the click on: ${brief(late)}`);
  assert.equal(await can(), false, "the hub keeps it off");
  await hubCmd(app.hub, "project.set_notifications", { project: project.id, can_notify: true });
});

// ------------------------------------------------------------------ OPT-1: daily actions at once
//
//   9. Settle a discussion held 900ms: out of the list and its Undo toast up within 100ms, kept through the wait and
//      after the hub takes it.
//  10. Settle refused after 600ms: settled while it waits, then back in the list and the same toast a fault.
//  11. Settle, then Undo while the settle is held: back in the list within 100ms, no fault ever, the hub left with it
//      unsettled (both held, so they reach the hub in the order sent, as one line carries them).
//  12. Snooze from a row held 800ms: out of the list at once, kept; Pin refused after 600ms: pinned while it waits, then not.
//  13. An outcome parked and a task held held 800ms: drawn at once and kept; a task closed refused after 600ms: gone
//      from the open tasks while it waits, then back.
//  13b. A task closed from its open panel, held 900ms: the panel stays the whole wait, then says Closed with its proof.
//  14. A View hidden held 800ms: hidden at once and kept; pinned again refused after 600ms: back hidden.

/** A project's discussions as the column lists them, by title. */
const LISTED = `[...document.querySelectorAll('.col section[aria-label=Discussions] .row .one')].map((e) => e.textContent)`;
/** The toasts up now, with their tone. */
const TOAST_CARDS = `[...document.querySelectorAll('.u-toasts .u-toast-item:not([data-leaving])')].map((e) => ({ t: e.querySelector('.u-toast-t')?.textContent.trim() ?? '', fault: e.matches('[data-tone=fault]') || !!e.querySelector('[data-tone=fault]') || /fault/.test(e.className) }))`;

/** A listed row's Settle button, by its exact name. */
const settleButton = (title) => `[...document.querySelectorAll('.col button.stl')].find((b) => b.getAttribute('aria-label') === ${J(`Settle ${title}`)})`;

/**
 * A project with discussions on screen, and one of them: never pinned, snoozed or archived, an idle one if any is (just
 * after launch the seeded ones may all be in a turn), and off the last slot shown when it can be, for a row coming back
 * above that one folds it into "Show N more" (the list's cap).
 */
async function aDiscussion() {
  const threads = await hubRows(app.hub, "thread");
  const projects = (await hubRows(app.hub, "project")).filter((p) => p.state === "active");
  for (const p of projects) {
    if (threads.filter((t) => t.project === p.id && t.state !== "archived").length < 3) continue;
    await app.run(`__pill.go({ project: ${J(p.id)}, screen: { kind: "none" } })`);
    const shown = await app.until(`(() => { const l = (${LISTED}).filter((t) => !/^(Show \\d+ more|Show less)$/.test(t)); return l.length >= 3 && l; })()`, 15_000).catch(() => null);
    if (!shown) continue;
    const free = (idle) => (title) => threads.find((t) => t.project === p.id && t.title === title && t.state !== "archived" && !t.pinned && !t.snoozed_until && !(idle && (t.turn || t.state === "running")));
    const pick = (idle) => shown.slice(0, -1).findLast(free(idle)) ?? shown.slice(-1).find(free(idle));
    const title = pick(true) ?? pick(false);
    if (!title) continue;
    await app.until(`!!${settleButton(title)}`, 5_000);
    return { project: p.id, title, id: free(false)(title).id };
  }
  throw new Error("no project with discussions listed");
}
const threadOnHub = async (id) => (await hubRows(app.hub, "thread")).find((t) => t.id === id);
const settleProbe = (title) => `() => ({ listed: (${LISTED}).includes(${J(title)}), toasts: ${TOAST_CARDS} })`;
const settledSaid = (title) => `Settled “${title}”`;

test("9: Settle held 900ms: out of the list and Undo up within 100ms, kept through the wait and after", async () => {
  await noToasts();
  const d = await aDiscussion();
  proxy.hold("thread.archive", { delayMs: 900 });
  const clicked = await sampleAfter(app, settleProbe(d.title), `() => ${settleButton(d.title)}.click()`, 25);
  const cmd = await seen("thread.archive");
  assert.equal(cmd.args?.thread, d.id, J(cmd));
  await sleep(350);
  heldSoFar(cmd, 900);
  await whileHeld(cmd, async () => (await threadOnHub(d.id))?.state, (v) => assert.notEqual(v, "archived", "the hub unchanged mid-flight"));
  for (let i = 0; i < 100 && (await threadOnHub(d.id))?.state !== "archived"; i++) await sleep(50);
  await sleep(400);
  const rows = await stopSamples(app);
  assert.ok(cmd.forwardedAt && cmd.forwardedAt - cmd.heldAt >= 880, `held ${cmd.forwardedAt - cmd.heldAt}ms`);
  sampledThrough(rows.filter((r) => r.t >= clicked + 100 && r.t < cmd.forwardedAt), clicked + 100, cmd.forwardedAt, "sampled while held");
  const late = rows.filter((r) => r.t >= clicked + 100 && (r.listed || !r.toasts.some((x) => x.t === settledSaid(d.title) && !x.fault)));
  assert.deepEqual(late, [], `settled and said from 100ms on, the whole wait and after: ${brief(late)}`);
  assert.equal((await threadOnHub(d.id))?.state, "archived", "the hub kept it");
  await hubCmd(app.hub, "thread.unarchive", { thread: d.id });
  // Back on the page too: coming in later, it would fold away the row the next test picks (the list's cap).
  await app.until(`__pill.the().row("thread", ${J(d.id)})?.state !== "archived" && (${LISTED}).includes(${J(d.title)}) && !!${settleButton(d.title)}`, 10_000);
  await app.run(`document.querySelectorAll('.u-toasts .u-toast-item:not([data-leaving]) .u-toast-x').forEach((x) => x.click())`);
});

test("10: Settle refused after 600ms: settled while it waits, then back in the list and the same toast a fault", async () => {
  await noToasts();
  const d = await aDiscussion();
  proxy.hold("thread.archive", { delayMs: 600, refuse: { reason: "Settling is held by the test" } });
  const clicked = await sampleAfter(app, settleProbe(d.title), `() => ${settleButton(d.title)}.click()`, 25);
  const cmd = await seen("thread.archive");
  await app.until(`(${LISTED}).includes(${J(d.title)}) && ${TOAST_CARDS}.some((x) => x.t === ${J(`Couldn't settle “${d.title}”`)})`, 10_000).catch(async (e) => {
    const rows = await stopSamples(app);
    throw new Error(`${e.message.slice(0, 80)}…: back in the list with its fault not in time (clicked ${clicked}, ${J(cmd)}); the last samples: ${J(rows.slice(-4).map((r) => ({ ...r, t: r.t - clicked })))}`);
  });
  await sleep(300);
  const rows = await stopSamples(app);
  assert.ok(cmd.refusedAt && cmd.forwardedAt === undefined, `refused, never sent: ${J(cmd)}`);
  const flight = rows.filter((r) => r.t >= clicked + 100 && r.t < cmd.refusedAt);
  sampledThrough(flight, clicked + 100, cmd.refusedAt, "sampled the wait");
  const shownWhileWaiting = flight.filter((r) => r.listed || !r.toasts.some((x) => x.t === settledSaid(d.title)));
  assert.deepEqual(shownWhileWaiting, [], `settled and said while it waits (${spread(flight, clicked + 100, cmd.refusedAt)}): ${brief(shownWhileWaiting)}`);
  const after = rows.filter((r) => r.t > cmd.refusedAt + 150);
  assert.ok(after.length && after.every((r) => r.listed), "back in the list once refused");
  // The same card turned to the fault: never the Settled words and the fault at once.
  assert.ok(after.every((r) => !r.toasts.some((x) => x.t === settledSaid(d.title))), `the Undo toast gave way: ${brief(after)}`);
  assert.notEqual((await threadOnHub(d.id))?.state, "archived", "the hub unchanged");
});

test("11: Settle then Undo while it is held: back within 100ms of Undo, no fault, the hub left with it unsettled", async () => {
  await noToasts();
  const d = await aDiscussion();
  proxy.hold("thread.archive", { delayMs: 900 });
  // Held past the settle's release, so it reaches the hub after it, as one line in order carries them.
  proxy.hold("thread.unarchive", { delayMs: 900 });
  await sampleAfter(app, settleProbe(d.title), `() => ${settleButton(d.title)}.click()`, 25);
  const settle = await seen("thread.archive");
  await app.until(`!(${LISTED}).includes(${J(d.title)}) && ${TOAST_CARDS}.some((x) => x.t === ${J(settledSaid(d.title))})`, 5_000);
  await sleep(150);
  const undoAt = await app.run(`(() => { const b = [...document.querySelectorAll('.u-toasts .u-toast-item:not([data-leaving]) button')].find((x) => x.textContent.trim().startsWith('Undo')); b.click(); return Date.now(); })()`);
  const undo = await seen("thread.unarchive");
  assert.ok(undo.heldAt < settle.heldAt + 900, "Undo sent while the settle was still held");
  // Both answered and their rows in.
  for (let i = 0; i < 100 && !(settle.forwardedAt && undo.forwardedAt); i++) await sleep(50);
  await sleep(900);
  const rows = await stopSamples(app);
  assert.ok(settle.forwardedAt && undo.forwardedAt > settle.forwardedAt, "the hub took them in the order they were sent");
  // Undo draws as a settle does (OPT-1): the toast's press runs `restore` in the same event, and the sync worker draws
  // `thread.unarchive` over the copy as it takes the command, told back to the page in its next flush. What stands
  // between the press and the row back is that hop and a redraw: a page busy then (a long task or frame) pushes it on
  // by as long (`dueBy`), never past it; the worker's own work is not seen from the page, and is not allowed for.
  const at = (t) => (t ? t - undoAt : null);
  const end = undo.forwardedAt + 500;
  const watched = rows.filter((r) => r.t >= undoAt && r.t < end);
  sampledThrough(watched, undoAt, end, "sampled from Undo through both answers");
  const due = dueBy(undoAt, 100);
  const said = `from Undo: due +${due - undoAt}ms, settle sent +${at(settle.forwardedAt)}ms, Undo sent +${at(undo.forwardedAt)}ms; ${spread(watched, undoAt, end)}; long tasks and frames: ${busyAbout(undoAt, end)}`;
  const back = rows.find((r) => r.t >= undoAt && r.listed);
  assert.ok(back, `back in the list after Undo (${said})`);
  console.log(`Undo: back in the list by +${at(back.t)}ms (${said})`);
  const late = rows.filter((r) => r.t >= due && !r.listed);
  assert.deepEqual(late, [], `back in the list from 100ms after Undo, through both answers (${said}): ${J(late.map((r) => ({ ...r, t: at(r.t) })))}`);
  // Back once, back for good: no snap back to settled through either answer, however soon it came back.
  const snapped = rows.filter((r) => r.t > back.t && !r.listed);
  assert.deepEqual(snapped, [], `snapped back out of the list after it came back at +${at(back.t)}ms (${said}): ${J(snapped.map((r) => ({ ...r, t: at(r.t) })))}`);
  const faults = rows.filter((r) => r.toasts.some((x) => /^Couldn't/.test(x.t)));
  assert.deepEqual(faults, [], `no fault said: ${brief(faults)}`);
  assert.notEqual((await threadOnHub(d.id))?.state, "archived", "the hub has it unsettled");
});

test("12: Snooze from a row held 800ms: out of the list at once and kept; Pin refused after 600ms: pinned while it waits, then not", async () => {
  await noToasts();
  const d = await aDiscussion();
  proxy.hold("thread.snooze", { delayMs: 800 });
  // The row's `···` menu, its Snooze submenu.
  await app.run(`document.querySelector('.col [aria-label="More actions for ${d.title}"].row-more').click()`);
  await app.until(`!!document.querySelector('.rmn:popover-open .rmn-sub')`, 5_000);
  await app.run(`document.querySelector('.rmn:popover-open .rmn-sub').click()`);
  await app.until(`[...document.querySelectorAll('.snz:popover-open .mi')].some((m) => m.firstElementChild.textContent === '1 hour')`, 5_000);
  const picked = await sampleAfter(app, settleProbe(d.title), `() => [...document.querySelectorAll('.snz:popover-open .mi')].find((m) => m.firstElementChild.textContent === '1 hour').click()`, 25);
  const cmd = await seen("thread.snooze");
  await sleep(350);
  heldSoFar(cmd, 800);
  await whileHeld(cmd, async () => (await threadOnHub(d.id))?.snoozed_until, (v) => assert.ok(!v, "the hub unchanged mid-flight"));
  for (let i = 0; i < 100 && !(await threadOnHub(d.id))?.snoozed_until; i++) await sleep(50);
  await sleep(400);
  let rows = await stopSamples(app);
  assert.ok(cmd.forwardedAt && cmd.forwardedAt - cmd.heldAt >= 780, `held ${cmd.forwardedAt - cmd.heldAt}ms`);
  sampledThrough(rows.filter((r) => r.t >= picked + 100 && r.t < cmd.forwardedAt), picked + 100, cmd.forwardedAt, "sampled through the flight");
  const late = rows.filter((r) => r.t >= picked + 100 && (r.listed || !r.toasts.some((x) => x.t.startsWith("Snoozed until "))));
  assert.deepEqual(late, [], `snoozed and said from 100ms on: ${brief(late)}`);
  await hubCmd(app.hub, "thread.snooze", { thread: d.id, until: null });
  await app.until(`(${LISTED}).includes(${J(d.title)})`, 10_000);

  step("Pin refused after 600ms");
  proxy.hold("thread.pin", { delayMs: 600, refuse: { reason: "Pinning is held by the test" } });
  // Pinned as the page draws it: the sync's copy, with what waits drawn over it (the row's menu says Pin or Unpin from it).
  const PIN = `__pill.the().row("thread", ${J(d.id)})?.pinned === true`;
  await app.run(`document.querySelector('.col [aria-label="More actions for ${d.title}"].row-more').click()`);
  await app.until(`[...document.querySelectorAll('.rmn:popover-open .mi')].some((m) => m.textContent.trim() === 'Pin')`, 5_000);
  const clicked = await sampleAfter(app, `() => ({ pinned: ${PIN} })`, `() => [...document.querySelectorAll('.rmn:popover-open .mi')].find((m) => m.textContent.trim() === 'Pin').click()`, 25);
  const pin = await seen("thread.pin");
  await app.until(`!${PIN} && Date.now() > ${clicked + 800}`, 10_000);
  rows = await stopSamples(app);
  const flight = rows.filter((r) => r.t >= clicked + 100 && r.t < pin.refusedAt);
  sampledThrough(flight, clicked + 100, pin.refusedAt, "sampled the wait");
  assert.ok(flight.every((r) => r.pinned), `pinned while it waits: ${brief(flight.filter((r) => !r.pinned))}`);
  assert.ok(rows.filter((r) => r.t > pin.refusedAt + 150).every((r) => !r.pinned), "unpinned again once refused");
  assert.notEqual((await threadOnHub(d.id))?.pinned, true, "the hub unchanged");
});

/** Samples a row as the page reads it (`@pill/sync`'s copy, with what waits drawn over it). */
const rowProbe = (kind, id, pick) => `() => { const r = __pill.the().row(${J(kind)}, ${J(id)}); return { v: r ? (${pick})(r) : null }; }`;
const sendInPage = (name, args) => `() => { __pill.the().send(${J(name)}, ${J(args)}); }`;

test("13: Outcome park and Task hold held 800ms: drawn at once and kept; Task close refused after 600ms: gone while it waits, then back", async () => {
  await noToasts();
  const outcome = (await hubRows(app.hub, "outcome")).find((o) => o.state === "open");
  assert.ok(outcome, "a seeded open outcome");
  proxy.hold("outcome.park", { delayMs: 800 });
  let at = await sampleAfter(app, rowProbe("outcome", outcome.id, "(r) => r.state"), sendInPage("outcome.park", { outcome: outcome.id }), 25);
  let cmd = await seen("outcome.park");
  for (let i = 0; i < 100 && (await hubRows(app.hub, "outcome")).find((o) => o.id === outcome.id)?.state !== "later"; i++) await sleep(50);
  await sleep(400);
  let rows = await stopSamples(app);
  assert.ok(cmd.forwardedAt && cmd.forwardedAt - cmd.heldAt >= 780, `held ${cmd.forwardedAt - cmd.heldAt}ms`);
  sampledThrough(rows.filter((r) => r.t >= at + 100 && r.t < cmd.forwardedAt), at + 100, cmd.forwardedAt, "sampled through the flight");
  let late = rows.filter((r) => r.t >= at + 100 && r.v !== "later");
  assert.deepEqual(late, [], `parked from 100ms on, the whole wait and after: ${brief(late)}`);
  await hubCmd(app.hub, "outcome.resume", { outcome: outcome.id });

  const items = await hubRows(app.hub, "item");
  const task = items.find((i) => i.state === "open" && i.closes_on?.kind === "manual");
  assert.ok(task, "a seeded open task that closes by hand");
  const member = (await hubRows(app.hub, "member"))[0];
  proxy.hold("item.hold", { delayMs: 800 });
  at = await sampleAfter(app, rowProbe("item", task.id, "(r) => r.holder?.kind"), sendInPage("item.hold", { item: task.id, holder: { kind: "member", member: member.id } }), 25);
  cmd = await seen("item.hold");
  for (let i = 0; i < 100 && (await hubRows(app.hub, "item")).find((x) => x.id === task.id)?.holder?.kind !== "member"; i++) await sleep(50);
  await sleep(400);
  rows = await stopSamples(app);
  assert.ok(cmd.forwardedAt && cmd.forwardedAt - cmd.heldAt >= 780, `held ${cmd.forwardedAt - cmd.heldAt}ms`);
  sampledThrough(rows.filter((r) => r.t >= at + 100 && r.t < cmd.forwardedAt), at + 100, cmd.forwardedAt, "sampled through the flight");
  late = rows.filter((r) => r.t >= at + 100 && r.v !== "member");
  assert.deepEqual(late, [], `held by the member from 100ms on: ${brief(late)}`);

  proxy.hold("item.close", { delayMs: 600, refuse: { reason: "Closing is held by the test" } });
  at = await sampleAfter(app, rowProbe("item", task.id, "(r) => r.state"), sendInPage("item.close", { item: task.id, proof: { kind: "manual", note: "Done." } }), 25);
  cmd = await seen("item.close");
  await app.until(`!!__pill.the().row("item", ${J(task.id)}) && Date.now() > ${at + 900}`, 10_000);
  rows = await stopSamples(app);
  const flight = rows.filter((r) => r.t >= at + 100 && r.t < cmd.refusedAt);
  sampledThrough(flight, at + 100, cmd.refusedAt, "sampled the wait");
  assert.ok(flight.every((r) => r.v === null), `gone from the open tasks while it waits: ${brief(flight.filter((r) => r.v !== null))}`);
  assert.ok(rows.filter((r) => r.t > cmd.refusedAt + 150).every((r) => r.v === "open"), "back once refused");
  assert.equal((await hubRows(app.hub, "item")).find((x) => x.id === task.id)?.state, "open", "the hub unchanged");
  await hubCmd(app.hub, "item.hold", { item: task.id, holder: task.holder });
});

test("13b: A task closed from its panel, the close held 900ms: the panel stays the whole wait, then says Closed with its proof", async () => {
  await noToasts();
  const TITLE = "Confirm the office address ranges";
  const task = (await hubRows(app.hub, "item")).find((i) => i.title === TITLE);
  assert.ok(task?.outcome && task.closes_on?.kind === "manual", `the seeded task, closed by hand: ${J(task ?? null)}`);
  const member = (await hubRows(app.hub, "member"))[0];
  await hubCmd(app.hub, "item.hold", { item: task.id, holder: { kind: "member", member: member.id } });
  await app.run(`__pill.go({ project: ${J(task.project)}, screen: { kind: "outcome", id: ${J(task.outcome)}, item: ${J(task.id)} } })`);
  await app.until(`document.querySelector('.itm .itt')?.textContent === ${J(TITLE)} && !!document.querySelector('.itm form textarea') && document.querySelector('.itm .stl .st')?.textContent === 'Waiting on you'`, 15_000);
  // The closed list is asked for as the task leaves the device, before the hub has the close: read then, it lacks the
  // task, and the panel went for good. The hold makes that order certain (a busy hub made it now and then).
  proxy.hold("item.close", { delayMs: 900 });
  const probe = `() => ({ title: document.querySelector('.itm .itt')?.textContent ?? null, word: document.querySelector('.itm .stl .st')?.textContent ?? null })`;
  const at = await sampleAfter(app, probe, `() => { const t = document.querySelector('.itm form textarea'); t.value = 'Both office ranges'; t.dispatchEvent(new Event('input', { bubbles: true })); document.querySelector('.itm form .btn.pri').click(); }`, 25);
  const cmd = await seen("item.close");
  assert.equal(cmd.args?.item, task.id, J(cmd));
  const failed = await app.until(`document.querySelector('.itm .stl .st')?.textContent === 'Closed'`, 10_000).then(() => null, (e) => e);
  await sleep(300);
  const rows = await stopSamples(app);
  if (failed) throw new Error(`${failed.message}: ${J({ cmd, clicked: at, last: rows.slice(-1), hubHoldsItOpen: (await hubRows(app.hub, "item")).some((i) => i.id === task.id && i.state === "open") })}`);
  assert.ok(cmd.forwardedAt && cmd.forwardedAt - cmd.heldAt >= 880, `held ${cmd.forwardedAt - cmd.heldAt}ms`);
  sampledThrough(rows.filter((r) => r.t < cmd.forwardedAt), at, cmd.forwardedAt, "sampled through the flight");
  const away = rows.filter((r) => r.title !== TITLE);
  assert.deepEqual(away, [], `the panel never goes: ${brief(away)}`);
  assert.equal(await app.run(`[...document.querySelectorAll('.itm .tkfd')].find((f) => f.firstElementChild.textContent === 'Proof')?.lastElementChild.textContent`), "Both office ranges");
  await hubCmd(app.hub, "item.reopen", { item: task.id, note: "Left as found" });
  await hubCmd(app.hub, "item.hold", { item: task.id, holder: task.holder });
});

test("14: A View hidden held 800ms: hidden at once and kept; pinned again refused after 600ms: back hidden", async () => {
  await noToasts();
  let view = (await hubRows(app.hub, "sidebar_page")).find((v) => v.status === "pinned");
  if (!view) {
    // Seeded before anything is held: the seed's hub calls block this process (and the proxy's timers) while they run.
    const { seedViews } = await import("./views-seed.mjs");
    seedViews(app.hub);
    view = (await hubRows(app.hub, "sidebar_page")).find((v) => v.status === "pinned");
  }
  assert.ok(view, "a pinned View");
  await app.until(`__pill.the().row("sidebar_page", ${J(view.id)})?.status === "pinned"`, 15_000);
  proxy.hold("sidebar_page.archive", { delayMs: 800 });
  let at = await sampleAfter(app, rowProbe("sidebar_page", view.id, "(r) => r.status"), sendInPage("sidebar_page.archive", { page: view.id }), 25);
  let cmd = await seen("sidebar_page.archive");
  for (let i = 0; i < 100 && (await hubRows(app.hub, "sidebar_page")).find((v) => v.id === view.id)?.status !== "archived"; i++) await sleep(50);
  await sleep(400);
  let rows = await stopSamples(app);
  assert.ok(cmd.forwardedAt && cmd.forwardedAt - cmd.heldAt >= 780, `held ${cmd.forwardedAt - cmd.heldAt}ms`);
  sampledThrough(rows.filter((r) => r.t >= at + 100 && r.t < cmd.forwardedAt), at + 100, cmd.forwardedAt, "sampled through the flight");
  const late = rows.filter((r) => r.t >= at + 100 && r.v !== "archived");
  assert.deepEqual(late, [], `hidden from 100ms on: ${brief(late)}`);

  proxy.hold("sidebar_page.unarchive", { delayMs: 600, refuse: { reason: "Pinning is held by the test" } });
  at = await sampleAfter(app, rowProbe("sidebar_page", view.id, "(r) => r.status"), sendInPage("sidebar_page.unarchive", { page: view.id }), 25);
  cmd = await seen("sidebar_page.unarchive");
  await app.until(`__pill.the().row("sidebar_page", ${J(view.id)})?.status === "archived" && Date.now() > ${at + 900}`, 10_000);
  rows = await stopSamples(app);
  const flight = rows.filter((r) => r.t >= at + 100 && r.t < cmd.refusedAt);
  sampledThrough(flight, at + 100, cmd.refusedAt, "sampled the wait");
  assert.ok(flight.every((r) => r.v === "pinned"), `pinned while it waits: ${brief(flight.filter((r) => r.v !== "pinned"))}`);
  assert.ok(rows.filter((r) => r.t > cmd.refusedAt + 150).every((r) => r.v === "archived"), "back hidden once refused");
  await hubCmd(app.hub, "sidebar_page.unarchive", { page: view.id });
});

//  15. A View moved to Home from its own screen, refused after 600ms: the screen follows it at once (its sidebar and
//      address drawn moved), then goes back to its own address with the View as it was, and the toast is a fault.
test("15: a View moved from its screen and refused after 600ms: followed at once, then back at its own address and said", async () => {
  await noToasts();
  let views = (await hubRows(app.hub, "sidebar_page")).filter((v) => v.status === "pinned" && v.project && !v.deliverable);
  if (!views.length) {
    // Seeded before anything is held: the seed's hub calls block this process (and the proxy's timers) while they run.
    const { seedViews } = await import("./views-seed.mjs");
    seedViews(app.hub);
    views = (await hubRows(app.hub, "sidebar_page")).filter((v) => v.status === "pinned" && v.project && !v.deliverable);
  }
  const home = new Set((await hubRows(app.hub, "sidebar_page")).filter((v) => !v.project).map((v) => v.slug));
  const view = views.find((v) => !home.has(v.slug));
  assert.ok(view, "a project's View whose address is free on Home");
  const own = `#/p/${encodeURIComponent(view.project)}/view/${encodeURIComponent(view.slug)}`;
  await app.run(`__pill.go({ project: ${J(view.project)}, screen: { kind: "view", slug: ${J(view.slug)} } })`);
  await app.until(`location.hash.startsWith(${J(own)}) && !![...document.querySelectorAll('button')].find((b) => b.getAttribute('aria-label') === 'View actions')`, 30_000);
  await app.run(`[...document.querySelectorAll('button')].find((b) => b.getAttribute('aria-label') === 'View actions').click()`);
  await app.until(`[...document.querySelectorAll('[role=menuitem]')].some((m) => m.textContent.trim() === 'Move to…')`, 5_000);
  await app.run(`[...document.querySelectorAll('[role=menuitem]')].find((m) => m.textContent.trim() === 'Move to…').click()`);
  await app.until(`!!document.querySelector('.vw-move .vw-pick')`, 5_000);
  proxy.hold("sidebar_page.update_meta", { delayMs: 600, refuse: { reason: "Moving is held by the test" } });
  const probe = `() => { const r = __pill.the().row("sidebar_page", ${J(view.id)}); return { hash: location.hash, project: r ? (r.project ?? null) : 'gone', toasts: ${TOAST_CARDS} }; }`;
  const at = await sampleAfter(app, probe, `() => [...document.querySelectorAll('.vw-move .vw-pick')].find((b) => b.textContent.trim().startsWith('Home')).click()`, 25);
  const cmd = await seen("sidebar_page.update_meta");
  assert.deepEqual(cmd.args, { page: view.id, home: true }, J(cmd));
  await app.until(`location.hash.startsWith(${J(own)}) && ${TOAST_CARDS}.some((x) => x.fault) && Date.now() > ${at + 900}`, 10_000);
  const rows = await stopSamples(app);
  const flight = rows.filter((r) => r.t >= at + 100 && r.t < cmd.refusedAt);
  sampledThrough(flight, at + 100, cmd.refusedAt, "sampled the wait");
  const stayed = flight.filter((r) => r.project !== null || r.hash.startsWith("#/p/"));
  assert.deepEqual(stayed, [], `followed to Home at once: ${brief(stayed)}`);
  const after = rows.filter((r) => r.t > cmd.refusedAt + 200);
  assert.ok(after.length && after.every((r) => r.project === view.project && r.hash.startsWith(own)), `back at its own address once refused: ${brief(after)}`);
  assert.ok(after.some((r) => r.toasts.some((x) => x.fault)), "the refusal said as a fault");
  assert.equal((await hubRows(app.hub, "sidebar_page")).find((v) => v.id === view.id)?.project, view.project, "the hub unchanged");
});

// ------------------------------------------------------------------ OPT-2: refusals said, Settings at once
//
//  16. An outcome moved to Later from its own menu (`sendSaid`), refused after 600ms: Later at once with nothing said,
//      then open again and the hub's reason said as a fault toast, never a silent snap back.
test("16: Outcome Move to Later from its menu refused after 600ms: Later at once, then back open and said as a fault", async () => {
  await noToasts();
  const outcome = (await hubRows(app.hub, "outcome")).find((o) => o.state === "open" && o.project);
  assert.ok(outcome, "a seeded open outcome");
  await app.run(`__pill.go({ project: ${J(outcome.project)}, screen: { kind: "outcome", id: ${J(outcome.id)} } })`);
  const MENU = `[...document.querySelectorAll('button.omb')].find((b) => b.offsetParent !== null)`;
  const ITEM = `[...document.querySelectorAll('[role=menuitem]')].find((m) => m.textContent.trim() === 'Move to Later')`;
  await app.until(`!!${MENU}`, 15_000);
  await app.run(`${MENU}.click()`);
  await app.until(`!!${ITEM}`, 5_000);
  const said = "Parking is held by the test";
  proxy.hold("outcome.park", { delayMs: 600, refuse: { reason: said } });
  const probe = `() => ({ v: __pill.the().row("outcome", ${J(outcome.id)})?.state ?? null, toasts: ${TOAST_CARDS} })`;
  const at = await sampleAfter(app, probe, `() => ${ITEM}.click()`, 25);
  const cmd = await seen("outcome.park");
  assert.deepEqual(cmd.args, { outcome: outcome.id }, J(cmd));
  await app.until(`${TOAST_CARDS}.some((x) => x.fault && x.t === ${J(said)}) && Date.now() > ${at + 900}`, 10_000);
  const rows = await stopSamples(app);
  const flight = rows.filter((r) => r.t >= at + 100 && r.t < cmd.refusedAt);
  sampledThrough(flight, at + 100, cmd.refusedAt, "sampled the wait");
  const notLater = flight.filter((r) => r.v !== "later" || r.toasts.some((x) => x.fault));
  assert.deepEqual(notLater, [], `Later at once, nothing said while it waits: ${brief(notLater)}`);
  const back = rows.filter((r) => r.t > cmd.refusedAt + 150);
  assert.ok(back.length && back.every((r) => r.v === "open"), `open again once refused: ${brief(back)}`);
  assert.ok(back.some((r) => r.toasts.some((x) => x.fault && x.t === said)), "the refusal said as a fault");
  assert.equal((await hubRows(app.hub, "outcome")).find((o) => o.id === outcome.id)?.state, "open", "the hub unchanged");
});

//  17. Places, This Mac, On (`place.update`, predicted in OPT-2) while the hub's rows are held back from the page: Off is
//      in the device's copy within 100ms at the hub's own revision (never one of its own), the whole wait; then On,
//      sent after Off's answer but before its echo, goes in its lane without `expect` (writeLane.ts) and is never
//      refused by its own page ("Changed elsewhere"); both kept once the rows come.
test("17: Places, This Mac, Off then On before the echo: drawn at once at the hub's revision, never refused by its own page", async () => {
  const mac = (await hubRows(app.hub, "place")).find((p) => p.name === "This Mac");
  assert.ok(mac, "the seeded This Mac place");
  if (mac.state === "off") assert.notEqual((await hubCmd(app.hub, "place.update", { place: mac.id, state: "on" }))?.ok, false);
  const macState = async () => (await hubRows(app.hub, "place")).find((p) => p.id === mac.id)?.state ?? "on";
  await openSettings("places", mac.id);
  await app.until(`(document.querySelector('.us-page #us-t')?.textContent ?? '') === 'This Mac'`, 15_000);
  const SW = `${ROW("On")}?.querySelector('[role=switch]')`;
  await app.until(`${SW}?.getAttribute('aria-checked') === 'true' && (${SW}?.getAttribute('aria-busy') ?? null) === null`, 15_000);
  await noToasts();
  const rev0 = await app.run(`__pill.the().row("place", ${J(mac.id)})?.rev ?? null`);
  assert.equal(typeof rev0, "number", "the copy holds the place at a revision");
  const probe = `() => { const r = __pill.the().row("place", ${J(mac.id)}); return { state: r?.state ?? null, rev: r?.rev ?? null, on: ${SW}?.getAttribute('aria-checked') ?? null, why: document.querySelector('.us-page .why')?.textContent.trim() ?? '', toasts: ${TOASTS} }; }`;
  proxy.holdRows();
  try {
    step("Off, held 600ms, its echo held back");
    proxy.hold("place.update", { delayMs: 600 });
    const at = await sampleAfter(app, probe, `() => ${SW}.click()`, 25);
    const off = await seen("place.update");
    assert.equal(off.args?.state, "off", J(off));
    await app.until(`(${SW}?.getAttribute('aria-busy') ?? null) === null && Date.now() > ${at + 700}`, 10_000);
    for (let i = 0; i < 100 && (await macState()) !== "off"; i++) await sleep(50);
    assert.equal(await macState(), "off", "the hub took Off");
    let rows = await stopSamples(app);
    assert.ok(off.forwardedAt && off.forwardedAt - off.heldAt >= 580, `held ${off.forwardedAt - off.heldAt}ms`);
    sampledThrough(rows.filter((r) => r.t >= at + 100 && r.t < off.forwardedAt), at + 100, off.forwardedAt, "sampled through the flight");
    const late = rows.filter((r) => r.t >= at + 100 && (r.state !== "off" || r.on !== "false"));
    assert.deepEqual(late, [], `Off in the copy and on the switch from 100ms on: ${brief(late)}`);
    const own = rows.filter((r) => r.rev !== rev0);
    assert.deepEqual(own, [], `the copy kept the hub's revision ${rev0} while its rows were held: ${brief(own)}`);

    step("On before Off's echo: in its lane, without expect");
    // Held 600ms, its rows still held back (`holdRows`), so it answers before Off's echo comes; long enough that a
    // single long frame (~200ms seen) cannot cover the whole of its wait.
    proxy.hold("place.update", { delayMs: 600 });
    const at2 = await sampleAfter(app, probe, `() => ${SW}.click()`, 25);
    const on = await seen("place.update");
    assert.ok(on !== off && on.args?.state === "on", J(on));
    await app.until(`(${SW}?.getAttribute('aria-busy') ?? null) === null && Date.now() > ${at2 + 700}`, 10_000);
    for (let i = 0; i < 100 && (await macState()) !== "on"; i++) await sleep(50);
    proxy.releaseRows();
    await app.until(`__pill.the().row("place", ${J(mac.id)})?.rev > ${rev0}`, 10_000);
    await sleep(300);
    rows = await stopSamples(app);
    assert.ok(on.forwardedAt && on.forwardedAt - on.heldAt >= 580, `held ${on.forwardedAt - on.heldAt}ms`);
    sampledThrough(rows.filter((r) => r.t >= at2 + 100 && r.t < on.forwardedAt), at2 + 100, on.forwardedAt, "sampled through the flight");
    assert.equal(await macState(), "on", "the hub took On: never refused by its own page");
    const back = rows.filter((r) => r.t >= at2 + 100 && (r.state !== "on" || r.on !== "true"));
    assert.deepEqual(back, [], `On from 100ms on, through the rows coming: ${brief(back)}`);
    assert.ok(rows.every((r) => !r.why && !r.toasts.length), `nothing refused nor said: ${brief(rows.filter((r) => r.why || r.toasts.length))}`);
  } finally {
    proxy.releaseRows();
    await hubCmd(app.hub, "place.update", { place: mac.id, state: "on" });
  }
});
