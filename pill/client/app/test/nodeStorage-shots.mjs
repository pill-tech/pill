// Pictures and measures of a machine's Storage and Disk cleanup (Settings, Places, a machine's page; GC-3, waves/active
// #59485; GC-3b's kept and cleaned up, folded rules and why a harness is past its cap) for the UI Quality Gate's look by eye: the real app on a real hub that offers `disk_retention_ui`, its
// machines played here over the hub's own line, so each figure on screen is one a machine reported. At the desktop
// (1440x900, a mouse), a tablet (834x1194, a finger) and a phone (390x844, a finger), each in Dark and Light. First what
// the page does: a fresh look and a cleanup wait for the machine's own report, refusals are said in place, a setting
// reaches the machine, and a hub that does not offer the part draws none of it. Every measure is said (`facts.json`);
// one that misses is said again at the end and the run exits 1. Not a test of the suite.
//
// With `rtl` the whole run is right to left, its figures' order measured too: each number before its unit.
//
//   CHROME=… node test/nodeStorage-shots.mjs <folder> [rtl]

import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const out = resolve(process.argv[2] ?? "node-storage-shots");
mkdirSync(out, { recursive: true });
const RTL = process.argv[3] === "rtl";
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const MB = 1024 ** 2;
const GB = 1024 ** 3;
const HOUR = 3_600_000;

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
];
const facts = [];
const misses = [];
const shots = [];
function hold(at, what, ok, got) {
  facts.push({ at, what, ok: !!ok, got });
  if (!ok) misses.push(`${at}: ${what} ${J(got)}`);
  console.log(`${ok ? "ok  " : "MISS"} ${at}: ${what} ${J(got)}`);
}
async function attempt(at, fn) {
  try {
    await fn();
  } catch (e) {
    misses.push(`${at}: ${String(e.message).slice(0, 300)}`);
    console.log(`MISS ${at}: ${String(e.stack).slice(0, 900)}`);
  }
}

// ------------------------------------------------------------------ the machines
/** Whole bytes, as the hub reads them: it drops a report with a part of one. */
const harness = (id, size, sessions, cap = 6 * GB, bytes = Math.round(size)) => ({ harness: id, bytes, sessions, cap_bytes: cap, over_cap_bytes: cap ? Math.max(0, bytes - cap) : 0, pinned_bytes: Math.round(bytes * 0.95), reclaimable_bytes: Math.round(13 * MB) });
/** What each limit comes to on a machine where nothing is set: the built-in values but for the cap, its environment's. */
const DEFAULTS = { enabled: true, harness_max_mb: 5120, open_worktree_keep_hours: 168, open_empty_dir_keep_hours: 336, open_session_keep_hours: 720, archived_session_keep_hours: 336, thread_dir_keep_hours: 0 };
/** Its parts added up, as a machine's report has them. */
const summed = (r) => ({ ...r, total_bytes: r.threads_bytes + r.worktrees_bytes + r.engine_bytes + r.database_bytes + r.other_bytes + r.harnesses.reduce((a, h) => a + h.bytes, 0) });
/** A machine's harnesses, all held to its one cap, Claude Code past it (or, after a cleanup, at it). */
const harnesses = (claude = 7.2) => [harness("antigravity", 2.1 * GB, 86), harness("claude-code", claude * GB, 1204), harness("codex", 3.4 * GB, 412), harness("codex-security", 310 * MB, 18), harness("pi", 96 * MB, 31)];
/** A report whose parts add up to its total, as a machine's do. */
function report(more = {}) {
  const r = {
    measured_at: Date.now() - 4 * 60_000, automatic_enabled: true, reclaimable_bytes: 3.6 * GB, disk_free_bytes: 212 * GB, disk_total_bytes: 926 * GB,
    threads_bytes: 2.3 * GB, thread_dirs: 148, worktrees_bytes: 16.4 * GB, worktrees: 23, engine_bytes: 1.9 * GB, database_bytes: 640 * MB, other_bytes: 380 * MB,
    harnesses: harnesses(),
    last_sweep: { at: Date.now() - 2 * HOUR, dry_run: false, bytes_freed: 1.4 * GB, journals: 40, sessions: 12, thread_dirs: 6, worktrees: 3, packs: 0, docs_pruned: 9, errors: 0 },
    last_error: null, defaults: DEFAULTS, ...more,
  };
  for (const k of Object.keys(r)) if (k.endsWith("_bytes")) r[k] = Math.round(r[k]);
  if (r.last_sweep) r.last_sweep.bytes_freed = Math.round(r.last_sweep.bytes_freed);
  return summed(r);
}

const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const nodeRow = (hub, id) => rows(hub, "node").find((n) => n.id === id);
function cmd(hub, name, args) {
  return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
}
async function settle(test, what, ms = 20_000) {
  for (const end = Date.now() + ms; Date.now() < end; await wait(100)) {
    const got = test();
    if (got) return got;
  }
  throw new Error(`not in time: ${what}`);
}

/** A machine paired with the hub and played on its line: `speaks`, one with disk cleanup. `orders`: what it was told. */
async function machine(hub, name, os, { speaks = true, says = null } = {}) {
  const paired = JSON.parse(execFileSync(HUB, ["pair", name, "--data", hub]).toString());
  if (!paired.node || !paired.key) throw new Error(`${name} was not paired: ${J(paired)}`);
  let ws;
  const m = { id: paired.node, name, orders: [], retention: {}, report: says, send: (frame) => ws.send(J(frame)), leave: () => ws.close() };
  m.say = (more) => m.send({ frame: "storage", ...(m.report = summed({ ...m.report, ...more })) });
  /** Its line opened, and again after `leave`. */
  m.join = () => new Promise((ok, no) => {
    ws = new WebSocket(`ws://${readFileSync(join(hub, "nodes.addr"), "utf8").trim()}/`);
    const late = setTimeout(() => no(new Error(`${name}: no welcome`)), 20_000);
    ws.addEventListener("open", () =>
      m.send({
        frame: "hello", wire: 1, protocol_version: 1, features: speaks ? ["node_storage_gc"] : [], node: paired.node, key: paired.key, engine: "stand-in", version: "0.1.0", binary_version: "0.1.0", os,
        carries: { harnesses: [{ name: "claude-code", installed: true, version: "1" }] },
      }),
    );
    ws.addEventListener("close", (e) => no(new Error(`${name}: the line closed: ${e.code} ${e.reason}`)));
    ws.addEventListener("message", ({ data }) => {
      const f = JSON.parse(String(data));
      if (f.frame === "welcome") return void (clearTimeout(late), ok());
      if (f.frame === "settings") m.retention = f.retention ?? {};
      if (f.frame === "storage_refresh" || f.frame === "run_gc") m.orders.push(f);
      if (typeof f.id === "string") m.send({ frame: "applied", id: f.id, ok: true });
    });
  });
  await m.join();
  if (says) {
    m.say({});
    await settle(() => nodeRow(hub, m.id)?.storage?.measured_at === says.measured_at, `${name}'s report on its row`);
  }
  return m;
}
async function machines(hub) {
  const main = await machine(hub, "MacBook Pro", "macOS 26.1", { says: report() });
  // Turned off by its environment (no setting of the member's), its last sweep a dry run, and something it could not do;
  // from before a machine said its defaults, so still taking archived folders after 7 days.
  const off = await machine(hub, "Build server", "Ubuntu 24.04", {
    says: report({ automatic_enabled: false, last_error: "3 could not be removed: tried again next sweep", last_sweep: { ...report().last_sweep, dry_run: true }, harnesses: [harness("codex", 1.1 * GB, 1, 0), harness("some-new-harness", 700 * MB, 9, 0)], defaults: undefined }),
  });
  // Gone before its first cleanup: three figures, not four.
  const away = await machine(hub, "Old laptop", "macOS 15.6", { says: report({ measured_at: Date.now() - 26 * HOUR, last_sweep: null }) });
  const older = await machine(hub, "Mac mini", "macOS 15.6", { speaks: false });
  const zero = await machine(hub, "Fresh box", "Debian 13", { says: report({ reclaimable_bytes: 0, threads_bytes: 0, thread_dirs: 0, worktrees_bytes: 0, worktrees: 0, engine_bytes: 0, database_bytes: 0, other_bytes: 0, harnesses: [], last_sweep: null, disk_total_bytes: 0, disk_free_bytes: 0 }) });
  // Limits set to values the page does not offer, by a tool or an API; the cap is the one its report is held to.
  cmd(hub, "node.retention_configure", { node: main.id, harness_max_mb: 6144, open_worktree_keep_hours: 36, thread_dir_keep_hours: 168 });
  // Always kept on each: one that is away, one from before the limits. `zero` goes by its own, which is the same.
  for (const m of [away, older]) cmd(hub, "node.retention_configure", { node: m.id, thread_dir_keep_hours: 0 });
  away.leave();
  return { main, off, away, older, zero };
}

// ------------------------------------------------------------------ the page
async function prepare(app, width, height, finger) {
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
  if (finger) {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
  }
}
async function load(app, mode) {
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp === true`, 30_000);
  if (RTL) await app.run(`(document.documentElement.dir = 'rtl', true)`);
  await wait(400);
}
const SEC = (name) => `document.querySelector('.us-page section[data-sec-name=${J(name)}]')`;
async function open(app, m, drawn = `!!${SEC("Storage")}`) {
  await app.run(`(__pill.go(${J({ project: null, screen: { kind: "settings-page", area: "places", path: [m.id] } })}), true)`);
  await app.until(`document.querySelector('.us-page #us-t')?.textContent.trim() === ${J(m.name)} && !!${SEC("Machine")} && ${drawn}`, 20_000);
  await wait(400);
}
const FOLD = `${SEC("Disk cleanup")}.querySelector('button[aria-expanded]')`;
const text = (app, name) => app.run(`${SEC(name)}?.innerText ?? ''`);
const button = (label) => `[...(${SEC("Storage")}?.querySelectorAll('button') ?? [])].find((b) => b.textContent.trim() === ${J(label)})`;
const click = (app, label) => app.run(`(${button(label)}.click(), true)`);
/** A row's own select set to an option, as a person's pick does. */
const pick = (app, name, value) =>
  app.run(`(() => { const li = [...${SEC("Disk cleanup")}.querySelectorAll('li')].find((l) => l.querySelector('.us-row-n')?.textContent.trim() === ${J(name)}); const s = li.querySelector('select'); s.value = ${J(value)}; s.dispatchEvent(new Event('change', { bubbles: true })); return s.value; })()`);
/** The rules unfolded, as a press does: their rows are there only while they are. */
const unfold = async (app) => {
  await app.run(`(() => { const b = ${FOLD}; if (b.getAttribute('aria-expanded') !== 'true') b.click(); return true; })()`);
  await app.until(`${SEC("Disk cleanup")}.querySelectorAll('select').length === 6`, 5_000);
};
/** "Does this delete my work?": its button, its sheet, and what the sheet says. */
const ASK = `[...(${SEC("Disk cleanup")}?.querySelectorAll('button') ?? [])].find((b) => b.textContent.trim() === 'Does this delete my work?')`;
const WORK = `document.querySelector('.u-sheet.nsto-work')`;
const askWork = async (app) => {
  await app.run(`(${ASK}.focus(), ${ASK}.click(), true)`);
  await app.until(`!!${WORK}?.querySelector('.nsto-work-lead')`, 5_000);
  await wait(300);
};
const GONE = `!${WORK} && !document.querySelector('.u-scrim')`;
const closeWork = async (app) => {
  await app.run(`([...${WORK}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Got it').click(), true)`);
  await app.until(GONE, 5_000);
};
const workSays = (app) => app.run(`${WORK}.innerText`);
const workRows = (app) => app.run(`[...${WORK}.querySelectorAll('li[data-work]')].map((l) => l.dataset.work).join(' ')`);
const picked = (app, name) => app.run(`[...${SEC("Disk cleanup")}.querySelectorAll('li')].find((l) => l.querySelector('.us-row-n')?.textContent.trim() === ${J(name)}).querySelector('select').selectedOptions[0].textContent.trim()`);

const MEASURE = (finger) => `(() => {
  const page = document.querySelector('.us-page');
  const vw = document.documentElement.clientWidth;
  const secs = [...page.querySelectorAll('.nsto')];
  const col = secs[0].getBoundingClientRect();
  const all = secs.flatMap((s) => [...s.querySelectorAll('*')]).filter((e) => e.getClientRects().length && !e.closest('.u-sr, .sr'));
  const say = (e) => e.tagName.toLowerCase() + '.' + [...e.classList].join('.') + ' ' + (e.textContent || '').trim().slice(0, 40);
  const px = (v) => parseFloat(v) || 0;
  const bar = secs[0].querySelector('.nsto-bar');
  return {
    sideways: Math.max(document.documentElement.scrollWidth, document.body.scrollWidth) - vw,
    past: all.filter((e) => { const r = e.getBoundingClientRect(); return r.right > col.right + 1 || r.left < col.left - 1; }).map(say),
    legacy: [...page.querySelectorAll('.sec, table')].filter((e) => e.getClientRects().length).map(say),
    middots: (page.innerText.match(/\\u00b7/g) || []).length,
    nan: /NaN|undefined|Infinity/.test(page.innerText),
    heads: secs.map((s) => s.querySelector('.us-sec-h > h2')).filter((h) => { const r = document.createRange(); r.selectNodeContents(h); return new Set([...r.getClientRects()].map((c) => Math.round(c.top))).size > 1; }).map(say),
    cut: all.filter((e) => e.matches('.us-row-v, .us-row-n, .us-row-s, .nsto-stats span, .u-chip') && e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).display !== 'inline').map(say),
    broken: all.filter((e) => e.matches('.nsto-rules .us-row-s')).filter((e) => { const r = document.createRange(); r.selectNodeContents(e); return new Set([...r.getClientRects()].map((c) => Math.round(c.top))).size > 1; }).map(say),
    square: all.filter((e) => e.matches('.u-btn, .u-chip, .nsto-bar:empty, .nsto-bar > span, .nsto-key')).filter((e) => px(getComputedStyle(e).borderTopLeftRadius) < Math.min(e.offsetHeight, e.offsetWidth) / 2 - (e.matches('.u-btn') ? 4 : 0)).map(say),
    shadowed: all.filter((e) => getComputedStyle(e).boxShadow !== 'none').map(say),
    small: ${finger} ? all.filter((e) => e.matches('button, [role=switch], .us-row.us-pick') && !e.closest('[aria-hidden=true]')).filter((e) => e.getBoundingClientRect().height < 43.5 && (e.closest('.us-row')?.getBoundingClientRect().height ?? 0) < 43.5).map(say) : [],
    air: (() => { const d = secs[0].querySelector('.nsto-stats'); if (!d) return null; const r = d.getBoundingClientRect(); const next = d.nextElementSibling.getBoundingClientRect(); return [r.top - bar.getBoundingClientRect().bottom, next.top - r.bottom].map(Math.round); })(),
    figures: [...secs[0].querySelectorAll('.nsto-stats > div')].reduce((lines, d) => { const y = Math.round(d.getBoundingClientRect().top); lines[y] = (lines[y] ?? 0) + 1; return lines; }, {}),
    lines: Math.max(0, ...secs.flatMap((s) => [...s.querySelectorAll('.nsto-facts')]).map((f) => new Set([...f.children].map((c) => Math.round(c.getBoundingClientRect().top))).size)),
    lanes: bar ? [...bar.children].map((c) => Math.round(c.getBoundingClientRect().width)) : null,
    bar: bar ? Math.round(bar.getBoundingClientRect().width) : null,
    steps: bar && bar.children.length ? (() => {
      const g = Object.assign(document.createElement('canvas'), { width: 1, height: 1 }).getContext('2d', { willReadFrequently: true });
      const lum = (c) => { g.clearRect(0, 0, 1, 1); g.fillStyle = c; g.fillRect(0, 0, 1, 1); const [r, gr, b] = [...g.getImageData(0, 0, 1, 1).data].map((v) => ((v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * gr + 0.0722 * b + 0.05; };
      const tones = [...bar.children].map((c) => lum(getComputedStyle(c).backgroundColor));
      let under = secs[0].querySelector('.us-rows'); while (under && /rgba\\(0, 0, 0, 0\\)|transparent/.test(getComputedStyle(under).backgroundColor)) under = under.parentElement;
      const all = [...tones, lum(getComputedStyle(under ?? document.body).backgroundColor)];
      return all.slice(1).map((v, i) => Math.round((Math.max(v, all[i]) / Math.min(v, all[i])) * 100) / 100);
    })() : null,
    subs: [...secs[0].querySelectorAll('.nsto-sub')].map((li) => ({ h: Math.round(li.getBoundingClientRect().height), over: !!li.querySelector('.nsto-over') })),
    // Words drawn out of their own order: the first of them right of the last, by the boxes of the characters painted.
    turned: all.filter((e) => e.matches('.nsto-stats dd > span, .nsto-facts > span, .us-row-v, .nsto-over, .nsto-note > .num, .sel-v, .us-none.fault')).filter((e) => {
      const words = document.createTreeWalker(e, NodeFilter.SHOW_TEXT); const t = words.nextNode(); if (!t || t.data.trim().length < 2) return false;
      const box = (i) => { const r = document.createRange(); r.setStart(t, i); r.setEnd(t, i + 1); return r.getBoundingClientRect(); };
      const end = t.data.trimEnd().length - 1, a = box(0), b = box(end);
      return Math.abs(a.top - b.top) < 4 && a.left > b.left;
    }).map(say),
    options: [...page.querySelectorAll('.nsto option')].filter((o) => getComputedStyle(o).unicodeBidi !== 'plaintext').length,
    chevrons: [...page.querySelectorAll('.nsto .sel')].filter((s) => s.getClientRects().length && getComputedStyle(s).opacity !== '0').filter((s) => { const r = s.getBoundingClientRect(), c = s.querySelector('.ic').getBoundingClientRect(); const mid = (c.left + c.right) / 2; return ${RTL} ? mid > r.left + 32 : mid < r.right - 32; }).map(say),
    // How far in a harness's line starts, and how far its name stands from the start of its part's.
    inset: (() => {
      const part = secs[0].querySelector('[data-part-row="harnesses"]'), subs = [...secs[0].querySelectorAll('.nsto-sub')]; if (!part || !subs.length) return null;
      const start = (li) => { const r = li.querySelector('.us-row-n').getBoundingClientRect(); return ${RTL} ? -r.right : r.left; };
      return subs.map((li) => [px(getComputedStyle(li.querySelector('.us-row')).paddingInlineStart), Math.round((start(li) - start(part)) * 10) / 10]);
    })(),
    acts: (() => { const a = secs[0].querySelector('.us-acts'), l = secs[0].querySelector('.us-rows'); return a && l ? Math.round(l.getBoundingClientRect().top - a.getBoundingClientRect().bottom) : null; })(),
  };
})()`;
/** With the section's head near the top (as `shoot` leaves it): what stands clear of the phone's dock, or of the pane's foot. */
const REACH = `(() => {
  const s = document.querySelector('.us-page section[data-sec-name="Storage"]');
  const dock = [...document.querySelectorAll('.u-dock')].find((d) => d.getClientRects().length);
  const foot = dock ? dock.getBoundingClientRect().top : innerHeight;
  const under = (e) => Math.round(foot - e.getBoundingClientRect().bottom);
  return { dock: !!dock, acts: under(s.querySelector('.us-acts')), rows: under(s.querySelector('.us-rows')) };
})()`;
/** A choice's words: their colour, on the phone the row's own and elsewhere the select's (a finger's, drawn over it). */
const inkOf = (app, name) =>
  app.run(`(() => { const li = [...${SEC("Disk cleanup")}.querySelectorAll('li')].find((l) => l.querySelector('.us-row-n')?.textContent.trim() === ${J(name)}); const e = [li.querySelector('.us-pick-v'), li.querySelector('.sel-v'), li.querySelector('select')].find((x) => x && x.getClientRects().length); return getComputedStyle(e).color; })()`);
async function measure(app, at, finger) {
  const m = await app.run(MEASURE(finger));
  hold(at, "nothing runs sideways", m.sideways <= 0 && !m.past.length, { sideways: m.sideways, past: m.past });
  hold(at, "no .sec card, no table", !m.legacy.length, m.legacy);
  hold(at, "no mid-dot", m.middots === 0, m.middots);
  hold(at, "no number that is none", !m.nan, m.nan);
  hold(at, "no words cut", !m.cut.length, m.cut);
  hold(at, "a section's name on one line, whatever stands beside it", !m.heads.length, m.heads);
  hold(at, "no rule's own line broken over two", !m.broken.length, m.broken);
  hold(at, "full pills, no shadow", !m.square.length && !m.shadowed.length, { square: m.square, shadowed: m.shadowed });
  if (m.air) hold(at, "the figures stand clear of the bar and of what follows (>= 12px)", m.air.every((v) => v >= 12), m.air);
  const across = Object.values(m.figures);
  if (across.length > 1) hold(at, "no figure left alone on a line", across.every((n) => n === across[0]), across);
  hold(at, "a row's facts on one line", m.lines <= 1, m.lines);
  if (m.acts !== null) hold(at, "the buttons right over the rows", m.acts >= 8 && m.acts <= 24, m.acts);
  hold(at, "a harness is one 32 line, taller only where a badge takes its room", m.subs.every((r) => r.h === 32 || (r.over && r.h <= 52)), m.subs);
  hold(at, "every figure in its own order", !m.turned.length && !m.options, { turned: m.turned, options: m.options });
  hold(at, "a choice's chevron at its pill's end", !m.chevrons.length, m.chevrons);
  if (m.inset) hold(at, "a harness 16 in from its row's start, its name under its part's", m.inset.every(([pad, off]) => pad === 16 && Math.abs(off) <= 1), m.inset);
  if (finger) hold(at, "a finger's 44", !m.small.length, m.small);
  return m;
}
/** The sheet as it stands: inside the window, its head and its button in sight, its words whole, its limits in one piece. */
async function measureWork(app, at, finger, view) {
  const m = await app.run(`(() => {
    const w = ${WORK}, r = w.getBoundingClientRect(), b = w.querySelector('.u-sheet-b'), cs = getComputedStyle(w);
    const px = (v) => parseFloat(v) || 0;
    const ok = [...w.querySelectorAll('button')].find((x) => x.textContent.trim() === 'Got it'), k = ok.getBoundingClientRect();
    const seen = [...w.querySelectorAll('*')].filter((e) => e.getClientRects().length && !e.closest('.u-sr, .sr'));
    const say = (e) => e.tagName.toLowerCase() + ' ' + (e.textContent || '').trim().slice(0, 40);
    const line = (e) => { const c = document.createRange(); c.selectNodeContents(e); return [...c.getClientRects()]; };
    return {
      role: w.getAttribute('role') ?? w.tagName, modal: w.getAttribute('aria-modal'), named: document.getElementById(w.getAttribute('aria-labelledby'))?.textContent.trim(),
      inside: r.left >= -0.5 && r.right <= innerWidth + 0.5 && r.top >= 0 && r.bottom <= innerHeight + 0.5, box: [r.left, r.top, r.width, r.height].map(Math.round),
      foot: k.top >= r.top && k.bottom <= innerHeight, tall: Math.round(k.height), pill: px(getComputedStyle(ok).borderTopLeftRadius) >= k.height / 2 - 4,
      scrolls: b.scrollHeight <= b.clientHeight + 1 || /auto|scroll/.test(getComputedStyle(b).overflowY),
      sideways: b.scrollWidth - b.clientWidth, past: seen.filter((e) => { const x = e.getBoundingClientRect(); return x.left < r.left - 1 || x.right > r.right + 1; }).map(say),
      radius: px(cs.borderTopLeftRadius), borders: seen.filter((e) => ['Top', 'Right', 'Bottom', 'Left'].some((s) => px(getComputedStyle(e)['border' + s + 'Width']) > 0 && !/^(transparent|rgba\\(.*, 0\\))$/.test(getComputedStyle(e)['border' + s + 'Color']))).map(say),
      shadowed: seen.filter((e) => getComputedStyle(e).boxShadow !== 'none').map(say),
      nan: /NaN|undefined|Infinity/.test(w.innerText), middots: (w.innerText.match(/\\u00b7/g) || []).length,
      names: [...w.querySelectorAll('h4')].filter((e) => new Set(line(e).map((c) => Math.round(c.top))).size > 2).map(say),
      limits: [...w.querySelectorAll('bdi.num')].filter((e) => { const t = e.firstChild; const box = (i) => { const c = document.createRange(); c.setStart(t, i); c.setEnd(t, i + 1); return c.getBoundingClientRect(); }; const a = box(0), z = box(t.data.length - 1); return Math.abs(a.top - z.top) > 2 || a.left > z.left; }).map(say),
      counted: w.querySelectorAll('bdi.num').length, note: !!w.querySelector('.u-note'),
      asked: [w.querySelector('.u-sheet-h h2'), ${ASK}].filter((e) => { const words = document.createTreeWalker(e, NodeFilter.SHOW_TEXT); let t = words.nextNode(); while (t && t.data.trim().length < 2) t = words.nextNode(); if (!t) return true; const box = (i) => { const c = document.createRange(); c.setStart(t, i); c.setEnd(t, i + 1); return c.getBoundingClientRect(); }; const a = box(0), z = box(t.data.trimEnd().length - 1); return Math.abs(a.top - z.top) < 4 && a.left > z.left; }).map(say),
      // The words' end, the chips' and the foot's button's; the bar of a mouse in the margin past them.
      ends: [ok, ...w.querySelectorAll('.nsto-work-n > .u-chip')].map((e) => { const x = e.getBoundingClientRect(); return Math.round(${RTL} ? x.left - r.left : r.right - x.right); }),
      chips: [...w.querySelectorAll('.nsto-work-n:has(> .u-chip)')].filter((e) => { const a = e.querySelector('h4').getBoundingClientRect(), z = e.querySelector('.u-chip').getBoundingClientRect(); return Math.abs((a.top + a.bottom) / 2 - (z.top + z.bottom) / 2) > 0.6 || e.getBoundingClientRect().height > 20.5; }).map(say),
      // A paragraph's lines by the words on each: a last one under a third of the longest, and a limit that starts one.
      ...(() => {
        const alone = [], torn = [];
        for (const p of w.querySelectorAll('p')) {
          const t = document.createTreeWalker(p, NodeFilter.SHOW_TEXT), words = [];
          for (let n; (n = t.nextNode()); ) for (const x of n.data.matchAll(/[^ \\u00a0]+/g)) { const c = document.createRange(); c.setStart(n, x.index); c.setEnd(n, x.index + x[0].length); if (new Set([...c.getClientRects()].map((z) => Math.round(z.top / 4))).size > 1) torn.push(x[0]); const q = c.getBoundingClientRect(); words.push({ mid: (q.top + q.bottom) / 2, l: q.left, r: q.right, limit: !!n.parentElement.closest('bdi.num') }); }
          const lines = []; for (const q of words) { const at = lines.find((l) => Math.abs(l.mid - q.mid) < 6); if (at) { at.l = Math.min(at.l, q.l); at.r = Math.max(at.r, q.r); } else lines.push({ ...q }); }
          if (lines.length > 1 && lines.at(-1).r - lines.at(-1).l < Math.max(...lines.map((l) => l.r - l.l)) / 3) alone.push(say(p));
          if (lines.some((l, i) => i && l.limit)) torn.push(say(p));
        }
        return { alone, torn };
      })(),
      sizes: [w.querySelector('.u-sheet-h h2'), w.querySelector('h3'), w.querySelector('h4')].map((e) => px(getComputedStyle(e).fontSize)),
      fade: [getComputedStyle(b).getPropertyValue('--nsto-over'), getComputedStyle(b).getPropertyValue('--nsto-under')].map(px), top: b.scrollTop, more: b.scrollHeight - b.clientHeight,
      caution: [...w.querySelectorAll('li[data-caution]')].map((e) => [getComputedStyle(e).backgroundColor, cs.backgroundColor]), dashes: (w.innerText.match(/[\u2013\u2014]/g) || []).length,
      focus: document.activeElement === w || w.contains(document.activeElement), inert: !!document.querySelector('.us-page')?.closest('[inert]'),
    };
  })()`);
  hold(at, "a dialog by its title, the focus in it", /dialog/i.test(m.role) && m.named === "Does Disk cleanup delete my work?" && m.focus, { role: m.role, modal: m.modal, named: m.named, inert: m.inert });
  hold(at, "whole inside the window, its button in sight, its words scrolled", m.inside && m.foot && m.scrolls, m.box);
  hold(at, "nothing runs sideways", m.sideways <= 0 && !m.past.length, { sideways: m.sideways, past: m.past });
  hold(at, "a soft window, no line and no shadow within it", m.radius === (view === "phone" ? 20 : 16) && !m.borders.length && !m.shadowed.length, { radius: m.radius, borders: m.borders, shadowed: m.shadowed });
  hold(at, "a full pill, a finger's 44", m.pill && (!finger || m.tall >= 43.5), m.tall);
  hold(at, "no number that is none, no mid-dot", !m.nan && !m.middots, null);
  hold(at, "a name on two lines at most", !m.names.length, m.names);
  hold(at, "no dash between its words", m.dashes === 0, m.dashes);
  hold(at, "every chip ends where Got it does, level with its name", new Set(view === "phone" ? m.ends.slice(1) : m.ends).size <= 1 && !m.chips.length, { ends: m.ends, chips: m.chips });
  hold(at, "no last line left short, no limit torn from the word before it, no word broken at its hyphen", !m.alone.length && !m.torn.length, { alone: m.alone, torn: m.torn });
  hold(at, "title, part, row: each a step smaller", m.sizes[0] > m.sizes[1] && m.sizes[1] > m.sizes[2], m.sizes);
  hold(at, "at its top: nothing faded over the first words, the last in sight fading into more", m.top === 0 && m.fade[0] === 0 && (m.more <= 0 || m.fade[1] >= 20), { fade: m.fade, more: m.more });
  if (m.caution.length) hold(at, "the exception on a tone of its own", m.caution.length === 1 && m.caution[0][0] !== m.caution[0][1], m.caution);
  hold(at, "the question ends in its question mark, on the button and the sheet", !m.asked.length, m.asked);
  hold(at, "each limit in one piece and its own order", (m.counted > 0) === !m.note && !m.limits.length, { counted: m.counted, turned: m.limits });
}
/** The sheet of a machine whose own rules are not known here, its archived folders set to Always keep: `why`, said right under the answer. */
async function measureUnsure(app, at, finger, view, why, later) {
  await askWork(app);
  await measureWork(app, at, finger, view);
  const said = (await workSays(app)).replace(/\s+/g, " ");
  hold(at, "never No, never Kept, no time a file goes after", !/\bNo\. |Kept under|are kept|\d/.test(said) && /can delete non-\S*Git files left inside archived thread folders\./.test(said), said.slice(0, 500));
  hold(at, `says why under the answer: ${why}`, (await app.run(`${WORK}.querySelector('.nsto-work-lead').nextElementSibling?.matches('.u-note') && ${WORK}.querySelector('.u-note').textContent`))?.startsWith(why), said.slice(0, 500));
  hold(at, "the exception stays, and says when Always keep is sure to hold", (await workRows(app)) === "hub projects uncommitted active sessions worktrees empty archived-folders continue same-device" && said.includes(`Always keep is sure to apply ${later}`) && !said.includes("To keep them forever"), await workRows(app));
  await picture(app, at);
  await app.run(`(() => { const b = ${WORK}.querySelector('.u-sheet-b'); b.scrollTop = b.scrollHeight; return true; })()`);
  await wait(200);
  await picture(app, `${at}-end`);
  await closeWork(app);
}
/** The question's button in its section's head: a small pill beside the name (the phone's at the end), as wide as its words, never the phone. */
async function measureAsk(app, at, finger, view) {
  const m = await app.run(`(() => {
    const b = ${ASK}, h = b.closest('.us-sec-h'), r = b.getBoundingClientRect(), n = h?.querySelector('h2').getBoundingClientRect(), s = b.closest('section');
    const words = b.querySelector('bdi').getBoundingClientRect(), row = s.querySelector('.us-rows').getBoundingClientRect(), col = s.getBoundingClientRect();
    const next = s.querySelector('.us-rows [role=switch]').getBoundingClientRect();
    return { head: !!h, wide: [r.width, words.width].map(Math.round), tall: Math.round(r.height), ...(() => { const p = getComputedStyle(b, '::before'), f = parseFloat; return { fill: p.backgroundColor, on: getComputedStyle(document.querySelector('.us-page')).backgroundColor, drawn: Math.round(f(p.height)), round: f(p.borderTopLeftRadius) >= f(p.height) / 2, mid: r.top + f(getComputedStyle(b).borderTopWidth) + f(p.top) + f(p.height) / 2 - (words.top + words.bottom) / 2 }; })(),
      line: Math.abs((words.top + words.bottom) / 2 - (n.top + n.bottom) / 2), gap: Math.round(${RTL} ? n.left - r.right : r.left - n.right), end: Math.round(${RTL} ? r.left - col.left : col.right - r.right),
      under: Math.round(row.top - Math.max(n.bottom, words.bottom)), over: Math.round(next.top - r.bottom) };
  })()`);
  hold(at, "the question is a button in the head: a filled pill of 24, its words in its middle, as wide as they are", m.head && m.wide[0] - m.wide[1] <= 40 && m.drawn === 24 && m.round && Math.abs(m.mid) <= 1 && m.fill !== m.on && !/rgba\(.*, 0\)|transparent/.test(m.fill), m);
  hold(at, "on the name's own line, beside it (the phone's at the end)", m.line <= 2 && (view === "phone" ? m.end === 0 : m.gap === 8), m);
  hold(at, "the settings follow the head as in every section, and it is over none of them", m.under >= 4 && m.under <= 16 && m.over >= 0, m);
  if (finger) hold(at, "the question takes a finger's 44", m.tall >= 43.5, m.tall);
}
/** What is on screen, as it stands. */
async function picture(app, name) {
  const { data } = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
  writeFileSync(join(out, `${name}.png`), Buffer.from(data, "base64"));
  shots.push(`${name}.png`);
  console.log(`shot ${name}.png`);
}
async function shoot(app, name, section) {
  // The section's head near the top of what scrolls, its room above it kept.
  await app.run(`(() => { const s = ${SEC(section)}; s.scrollIntoView({ block: 'start' }); for (let p = s.parentElement; p; p = p.parentElement) if (p.scrollHeight > p.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(p).overflowY)) { p.scrollTop -= 24; break; } return true; })()`);
  await wait(400);
  const { data } = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
  writeFileSync(join(out, `${name}.png`), Buffer.from(data, "base64"));
  shots.push(`${name}.png`);
  console.log(`shot ${name}.png`);
}

/** The app on a hub started with `env` more. */
async function appOn(env, opts) {
  process.env.PILL_DEMO_HUB_ENV = J(env);
  return openApp({ quiet: true, scale: 1, ...opts });
}
// With no Spotlight section, which every hub offers too: it is of the same rows, and stands between these two and Screen and files.
const OFFERED = { PILL_HUB_FEATURES: "disk_retention_ui,-spotlight_exclusions_ui" };

// ---------- a hub that does not offer the part: none of it ----------
await attempt("not offered", async () => {
  const app = await appOn({ PILL_HUB_FEATURES: "-disk_retention_ui,-spotlight_exclusions_ui" }, { width: 1440, height: 900, hover: true });
  try {
    const m = await machine(app.hub, "MacBook Pro", "macOS 26.1", { says: report() });
    await load(app, "ink");
    await open(app, m, `!!${SEC("Machine")}`);
    hold("not offered", "its page has neither section", await app.run(`!${SEC("Storage")} && !${SEC("Disk cleanup")} && !document.querySelector('.nsto')`), await app.run(`[...document.querySelectorAll('.us-page section')].map((s) => s.dataset.secName)`));
    hold("not offered", "and asks nothing of the machine", m.orders.length === 0, m.orders);
  } finally {
    await app.close();
  }
});

for (const [view, width, height, finger] of VIEWS) {
  await attempt(view, async () => {
    const app = await appOn(OFFERED, { width, height, hover: !finger });
    try {
      await prepare(app, width, height, finger);
      const { main, off, away, older, zero } = await machines(app.hub);
      for (const mode of ["ink", "paper"]) {
        const tag = (s) => `${s}-${view}-${mode === "ink" ? "dark" : "light"}`;
        await load(app, mode);

        await attempt(tag("storage"), async () => {
          const at = tag("storage");
          await open(app, main);
          const order = await app.run(`[...document.querySelectorAll('.us-page section')].map((s) => s.dataset.secName)`);
          const i = order.indexOf("Storage");
          hold(at, "Storage, then Disk cleanup, right before Screen and files", order[i + 1] === "Disk cleanup" && order[i + 2] === "Screen and files", order);
          const m = await measure(app, at, finger);
          hold(at, "four lanes that fill the bar", m.lanes.length === 4 && m.lanes.every((w) => w >= 4) && Math.abs(m.lanes.reduce((a, b) => a + b, 0) + 9 - m.bar) <= 3, { lanes: m.lanes, bar: m.bar });
          const said = await text(app, "Storage");
          for (const w of ["Used", "Reclaimable", "Disk free", "Last cleanup", "Cleaned 1.4 GB", "148 folders", "23 worktrees", "1,751 sessions", "Cap 6 GB each", "1,204 sessions", "Over cap +1.2 GB", "Codex Security"]) hold(at, `says ${w}`, said.includes(w), said.includes(w) || said);
          hold(at, "a harness past its cap says why it stays there", /Over cap \+1\.2 GB/.test(said) && said.includes("In use 6.8 GB") && said.includes("Reclaimable 13 MB") && (said.match(/In use/g) ?? []).length === 1, said.match(/In use [^\n]*/g));
          hold(at, "the cap said once", (said.match(/Cap /g) ?? []).length === 1, said.match(/Cap [^\n]*/g));
          hold(at, "the lanes' tones a clear step apart, the last clear of what it lies on", m.steps.length === 4 && m.steps.slice(0, 3).every((v) => v >= 1.6) && m.steps[3] >= 3, m.steps);
          hold(at, "no standing chip while all is well", !/Offline|Automatic off/.test(said), null);
          await shoot(app, at, "Storage");
          const reach = await app.run(REACH);
          hold(at, "the buttons and every row in sight at once, clear of the dock", reach.dock === (view === "phone") && reach.acts > 0 && reach.rows > 0, reach);
          const shut = await text(app, "Disk cleanup");
          for (const w of ["Does this delete my work?", "Retention rules", "3 custom", "Cap 6 GB", "Idle 36+ hours", "Archived files 7+ days"]) hold(at, `the cleanup says ${w}`, shut.includes(w), shut.includes(w) || shut);
          hold(at, "folded: no choice, no Reset defaults, no Hub data on a machine the hub is not on", !/Reset defaults|Hub data|Idle worktrees/.test(shut) && (await app.run(`${FOLD}.getAttribute('aria-expanded') === 'false' && !${SEC("Disk cleanup")}.querySelector('select')`)), shut);
          await measureAsk(app, at, finger, view);
          hold(at, "the three lists are gone", !/Kept on|Cleaned up/.test(shut), shut);
          await shoot(app, tag("cleanup"), "Disk cleanup");
          const foldTop = `Math.round(${FOLD}.getBoundingClientRect().top)`;
          const stood = await app.run(foldTop);
          await unfold(app);
          hold(at, "the row pressed stays where it was", (await app.run(foldTop)) === stood, [stood, await app.run(foldTop)]);
          await measure(app, tag("rules"), finger);
          hold(at, "one left alone says what it comes to, the machine's own where it said one", (await picked(app, "Idle session files")) === "Default (30 days)" && (await app.run(`${SEC("Disk cleanup")}.querySelector('select option').textContent`)) === "Default (5 GB)", await picked(app, "Idle session files"));
          hold(at, "what was set stands out, what is left to the machine is quiet", (await inkOf(app, "Cap per harness")) !== (await inkOf(app, "Idle session files")) && (await inkOf(app, "Idle session files")) === (await inkOf(app, "Archived session files")), [await inkOf(app, "Cap per harness"), await inkOf(app, "Idle session files")]);
          hold(at, "a value the page does not offer is kept", (await picked(app, "Cap per harness")) === "6 GB" && (await picked(app, "Idle worktrees")) === "36 hours", [await picked(app, "Cap per harness"), await picked(app, "Idle worktrees")]);
          await shoot(app, tag("rules"), "Disk cleanup");
        });
        await attempt(tag("work"), async () => {
          const at = tag("work");
          await open(app, main);
          await askWork(app);
          await measureWork(app, at, finger, view);
          const said = await workSays(app);
          hold(at, "it leads with what is never deleted, and names the exception with its own limit", said.includes("are never deleted") && /archived thread folders after\s\S*7 days/.test(said) && !/\bNo\. /.test(said), said.slice(0, 400));
          hold(at, "every row, as the limits stand", (await workRows(app)) === "hub projects uncommitted active sessions worktrees empty archived-folders continue same-device", await workRows(app));
          hold(at, "an idle worktree by the limit set here", /after\s\S*36 hours\S* of inactivity/.test(said), said.match(/after [^,]*inactivity/g));
          await picture(app, at);
          await app.run(`(() => { const b = ${WORK}.querySelector('.u-sheet-b'); b.scrollTop = b.scrollHeight; return true; })()`);
          await wait(200);
          hold(at, "its last words are read whole over the button", await app.run(`(() => { const w = ${WORK}; const last = [...w.querySelectorAll('li')].at(-1).getBoundingClientRect(); return last.bottom <= w.querySelector('.u-sheet-f').getBoundingClientRect().top + 1; })()`), null);
          const fade = await app.run(`(() => { const cs = getComputedStyle(${WORK}.querySelector('.u-sheet-b')); return [parseFloat(cs.getPropertyValue('--nsto-over')), parseFloat(cs.getPropertyValue('--nsto-under'))]; })()`);
          hold(at, "at its end: the last words whole, those over the head's edge fading", fade[0] >= 20 && fade[1] <= 1, fade);
          await picture(app, `${at}-end`);

          // Every way out, the focus back on the button each time.
          const ways = {
            Escape: async () => {
              for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
            },
            "a press outside": async () => {
              for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: 6, y: 6, button: "left", clickCount: 1 });
            },
            Close: () => app.run(`(${WORK}.querySelector('.u-sheet-x').click(), true)`),
            "Got it": () => closeWork(app),
          };
          for (const [way, leave] of Object.entries(ways)) {
            if (!(await app.run(`!!${WORK}`))) await askWork(app);
            await leave();
            await app.until(GONE, 5_000).catch(() => {});
            await app.until(`document.activeElement === ${ASK}`, 3_000).catch(() => {});
            hold(at, `${way} closes it, the focus back on its button`, await app.run(`${GONE} && document.activeElement === ${ASK}`), await app.run(`document.activeElement?.outerHTML.slice(0, 120)`));
          }

          // A machine that goes by its own limits, all built in: its archived folders are always kept.
          await open(app, zero);
          await askWork(app);
          await measureWork(app, tag("work-kept"), finger, view);
          const kept = await workSays(app);
          hold(at, "archived folders always kept: No, their files among what is never deleted, no exception", /No\. Your threads/.test(kept) && (await workRows(app)) === "hub projects uncommitted active archived-files sessions worktrees empty continue same-device" && !(await app.run(`!!${WORK}.querySelector('[data-caution]')`)), await workRows(app));
          await picture(app, tag("work-kept"));
          await closeWork(app);
          hold(at, "nothing set there: the rules are its defaults, archived folders among them kept", /Retention rules[\s\S]*Archived files 14\+ days[\s\S]*Defaults/.test(await text(app, "Disk cleanup")), await text(app, "Disk cleanup"));
          await unfold(app);
          hold(at, "and its row says so", (await picked(app, "Archived thread folders")) === "Default (always keep)", await picked(app, "Archived thread folders"));
          await shoot(app, tag("rules-default"), "Disk cleanup");
          // One from before it could say them still takes such folders after 7 days: never No.
          await open(app, off);
          await askWork(app);
          const before = await workSays(app);
          hold(at, "a machine that has not said its defaults is not promised the newer one", /archived thread folders after\s\S*7 days/.test(before) && !/\bNo\. /.test(before), before.slice(0, 400));
          await closeWork(app);
        });
        await attempt(tag("automatic-off"), async () => {
          const at = tag("automatic-off");
          await open(app, off);
          await measure(app, at, finger);
          const said = await text(app, "Storage");
          for (const w of ["Automatic off", "Dry run 1.4 GB", "3 could not be removed: tried again next cleanup", "1 session", "Some new harness"]) hold(at, `says ${w}`, said.includes(w), said.includes(w) || said);
          hold(at, "the switch says so too", (await app.run(`${SEC("Disk cleanup")}.querySelector('[role=switch]').getAttribute('aria-checked')`)) === "false", null);
          hold(at, "nothing set, so nothing to reset", !(await text(app, "Disk cleanup")).includes("Reset defaults"), null);
          await shoot(app, at, "Storage");
        });
        await attempt(tag("offline"), async () => {
          const at = tag("offline");
          await open(app, away);
          await app.until(`${SEC("Storage")}.innerText.includes('Offline')`, 20_000);
          await measure(app, at, finger);
          hold(at, "Refresh and Run cleanup cannot be pressed", await app.run(`${button("Refresh")}.disabled && ${button("Run cleanup")}.disabled`), null);
          await unfold(app);
          const set = await text(app, "Disk cleanup");
          hold(at, "its settings can, for when it is back", set.includes("Applies when online") && (await app.run(`![...${SEC("Disk cleanup")}.querySelectorAll('select, button')].some((e) => e.disabled)`)), set);
          await shoot(app, at, "Storage");
          await shoot(app, `${at}-cleanup`, "Disk cleanup");
          await measureUnsure(app, tag("work-offline"), finger, view, "This machine is offline.", "once this machine is back online.");
        });
        await attempt(tag("no-report"), async () => {
          const at = tag("no-report");
          await open(app, older);
          await measure(app, at, finger);
          await click(app, "Refresh");
          await app.until(`!!${SEC("Storage")}.querySelector('.why')`, 10_000);
          const said = await text(app, "Storage");
          hold(at, "an older machine: the hub's own reason, in place", /No storage report yet/.test(said) && /update it/.test(said), said);
          hold(at, "refused, so not waiting", await app.run(`${button("Refresh")}?.getAttribute('aria-busy') !== 'true'`), null);
          await shoot(app, at, "Storage");
          await measureUnsure(app, tag("work-no-report"), finger, view, "This machine has not reported yet.", "once this machine has reported.");
        });
        await attempt(tag("empty"), async () => {
          const at = tag("empty");
          await open(app, zero);
          const m = await measure(app, at, finger);
          hold(at, "an empty track, no lane", m.lanes.length === 0 && m.bar > 0, m.lanes);
          hold(at, "no disk it cannot tell, no cleanup it never ran", !/Disk free|Last cleanup/.test(await text(app, "Storage")), await text(app, "Storage"));
          await shoot(app, at, "Storage");
        });
      }

      // ---------- what it does, once under a mouse and once under a finger ----------
      if (view !== "tablet") {
        const live = view === "desktop" ? "live" : `live-${view}`;
        await attempt(live, async () => {
          await load(app, "ink");
          await open(app, main);
          await unfold(app);
          const asked = (frame) => main.orders.filter((o) => o.frame === frame);

          // The cap set here holds in Storage at once, though the machine only says its last report again.
          const caps = async () => ((await text(app, "Storage")).match(/(?:Over cap|Cap) [^\n]*/g) ?? []).join(", ");
          const capped = async (mb, want) => {
            await settle(() => main.retention.harness_max_mb === mb, `the cap at the machine: ${mb}`);
            main.say({});
            await app.until(`(${SEC("Storage")}.innerText.match(/(?:Over cap|Cap) [^\\n]*/g) ?? []).join(", ") === ${J(want)}`, 5_000).catch(() => {});
            hold(live, `a cap of ${mb} MB said at once`, (await caps()) === want, await caps());
          };
          await pick(app, "Cap per harness", "16384");
          await capped(16384, "Cap 16 GB each");
          await pick(app, "Cap per harness", "2048");
          await capped(2048, "Cap 2 GB each, Over cap +5.2 GB, Over cap +1.4 GB, Over cap +102 MB");
          await pick(app, "Cap per harness", "0");
          await capped(0, "");
          cmd(app.hub, "node.retention_configure", { node: main.id, harness_max_mb: 6144 });
          await capped(6144, "Cap 6 GB each, Over cap +1.2 GB");

          // The app off its hub, as the engine's status would say it (the real line stays up, so an order let through would reach the machine).
          const line = (up) =>
            app.run(`(() => { const p = __pill.the(); if (!window.__line) { window.__line = { up: true }; const fns = [...p.statusListeners]; p.statusListeners.clear(); for (const fn of fns) p.statusListeners.add((s) => fn(window.__line.up ? s : { ...s, line: 'offline' })); } window.__line.up = ${up}; for (const fn of [...p.statusListeners]) fn(p.status); return true; })()`);
          const WHY = `${SEC("Storage")}.querySelector('.why')?.textContent.trim()`;
          const NO_LINE = "Can't reach your hub. Nothing was sent.";
          await line(false);
          for (const label of ["Refresh", "Run cleanup"]) {
            const waits = await app.run(`(async () => { const b = ${button(label)}; b.click(); await new Promise((r) => setTimeout(r, 50)); return { busy: b.getAttribute('aria-busy'), says: b.textContent.trim() }; })()`);
            hold(live, `${label} off the hub is refused in place, waiting on nothing`, waits.busy === null && waits.says === label && (await app.run(WHY)) === NO_LINE, { ...waits, why: await app.run(WHY) });
          }
          await wait(800);
          hold(live, "and nothing is sent", main.orders.length === 0, main.orders);
          await shoot(app, `${live}-no-line`, "Storage");
          main.say({ measured_at: Date.now() - 60_000 });
          await app.until(`!${WHY}`, 5_000).catch(() => {});
          hold(live, "a refusal goes as a fresh report comes", !(await app.run(WHY)), await app.run(WHY));
          await click(app, "Refresh");
          await app.until(`${WHY} === ${J(NO_LINE)}`, 5_000);
          await line(true);
          await app.until(`!${WHY}`, 5_000).catch(() => {});
          hold(live, "and as the line is back, with nothing sent late", !(await app.run(WHY)) && main.orders.length === 0, { why: await app.run(WHY), orders: main.orders });

          await click(app, "Refresh");
          await settle(() => asked("storage_refresh").length === 1, "the fresh look asked of the machine");
          await wait(600);
          hold(live, "Refresh waits for the machine's report, not the hub's answer", await app.run(`${button("Refreshing…")}?.getAttribute('aria-busy') === 'true'`), null);
          main.say({ measured_at: Date.now() });
          await app.until(`!!${button("Refresh")}`, 5_000);
          hold(live, "and is done with it", /Updated \d+ s ago/.test(await text(app, "Storage")), (await text(app, "Storage")).slice(0, 60));

          await click(app, "Run cleanup");
          await settle(() => asked("run_gc").length === 1, "the cleanup asked of the machine");
          hold(live, "a cleanup, never a dry run", !asked("run_gc")[0].dry_run, asked("run_gc")[0]);
          main.say({ measured_at: Date.now() });
          await wait(600);
          hold(live, "a measure alone does not end a cleanup", await app.run(`${button("Cleaning…")}?.getAttribute('aria-busy') === 'true'`), null);
          await shoot(app, `${live}-cleaning`, "Storage");
          main.say({ measured_at: Date.now(), reclaimable_bytes: 0, worktrees_bytes: Math.round(14 * GB), worktrees: 19, harnesses: harnesses(6), last_sweep: { ...main.report.last_sweep, at: Date.now(), bytes_freed: Math.round(3.6 * GB) } });
          await app.until(`${SEC("Storage")}.querySelector('.nsto-result')?.textContent.trim() === 'Cleaned 3.6 GB' && !!${button("Run cleanup")}`, 5_000);
          hold(live, "its result the figure over the button, just in, and said", /Last cleanup\s+Cleaned 3\.6 GB/.test(await text(app, "Storage")) && (await app.run(`!!${SEC("Storage")}.querySelector('.nsto-stats > [data-fresh]')`)), "Cleaned 3.6 GB");
          hold(live, "and what it took is gone from the figures and the rows", /Reclaimable\s+0 B/.test(await text(app, "Storage")) && !(await text(app, "Storage")).includes("Over cap"), (await text(app, "Storage")).slice(0, 200));
          await shoot(app, `${live}-cleaned`, "Storage");
          await app.until(`!${SEC("Storage")}.querySelector('.nsto-result')?.textContent.trim()`, 15_000);
          hold(live, "news no more, kept as the last cleanup", !(await app.run(`!!${SEC("Storage")}.querySelector('[data-fresh]')`)) && /Last cleanup\s+Cleaned 3\.6 GB/.test(await text(app, "Storage")), null);

          const rowTop = () => app.run(`Math.round([...${SEC("Disk cleanup")}.querySelectorAll('li')].find((l) => l.querySelector('.us-row-n')?.textContent.trim() === 'Idle session files').getBoundingClientRect().top - ${SEC("Disk cleanup")}.getBoundingClientRect().top)`);
          const stood = await rowTop();
          await pick(app, "Idle session files", "2160");
          await settle(() => main.retention.open_session_keep_hours === 2160, "the setting at the machine");
          await pick(app, "Cap per harness", "own");
          await settle(() => main.retention.harness_max_mb === undefined, "the cap given back");
          hold(live, "a choice reaches the machine, and Default gives it back", true, main.retention);
          // Said again under the cap of 6 GB just cleared; the machine's own is 5 GB.
          main.say({});
          const given = "Cap 5 GB each, Over cap +1 GB";
          await app.until(`(${SEC("Storage")}.innerText.match(/(?:Over cap|Cap) [^\\n]*/g) ?? []).join(", ") === ${J(given)}`, 5_000).catch(() => {});
          const back = await text(app, "Storage");
          hold(live, "the cap given back is the machine's own at once, with nothing said of what would go under it", (await caps()) === given && !/Reclaimable 13 MB/.test(back), await caps());
          // What the sheet says follows a limit as it is set, an archived worktree still said to go under every one.
          for (const [name, value, want] of [
            ["Archived thread folders", "0", ["No. Your threads", "Files in archived thread folders"]],
            ["Idle worktrees", "0", ["Clean archived worktrees", "after a short grace period"]],
            ["Archived thread folders", "720", ["archived thread folders after", "Clean archived worktrees"]],
            ["Archived thread folders", "own", ["No. Your threads", "Files in archived thread folders"]],
          ]) {
            await pick(app, name, value);
            await wait(600);
            await askWork(app);
            await app.until(`${J(want)}.every((w) => ${WORK}.innerText.includes(w))`, 5_000).catch(() => {});
            const said = await workSays(app);
            hold(live, `${name} at ${value}: the sheet says ${want.join(", ")}`, want.every((w) => said.includes(w)), said.slice(0, 300));
            await closeWork(app);
          }
          await app.run(`(${SEC("Disk cleanup")}.querySelector('[role=switch]').click(), true)`);
          await settle(() => main.retention.enabled === false, "the switch at the machine");
          await app.until(`${SEC("Storage")}.innerText.includes('Automatic off')`, 5_000);
          await app.run(`(() => { const b = [...${SEC("Disk cleanup")}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Reset defaults'); b.focus(); b.click(); return true; })()`);
          await settle(() => J(main.retention) === J({ enabled: false }), "every limit given back");
          await app.until(`!${SEC("Disk cleanup")}.innerText.includes('Reset defaults')`, 5_000);
          hold(live, "Reset defaults gives every limit back, leaves the switch over them, and goes", (await text(app, "Storage")).includes("Automatic off") && /Retention rules[\s\S]*Defaults/.test(await text(app, "Disk cleanup")), main.retention);
          await app.until(`document.activeElement === ${FOLD}`, 2_000).catch(() => {});
          hold(live, "the focus it held goes to the rules' row", await app.run(`document.activeElement === ${FOLD}`), await app.run(`document.activeElement?.outerHTML.slice(0, 120)`));
          await app.run(`(${SEC("Disk cleanup")}.querySelector('[role=switch]').click(), true)`);
          await settle(() => main.retention.enabled === true, "the switch back on at the machine");
          hold(live, "and no row moves as it comes or goes", (await rowTop()) === stood, [stood, await rowTop()]);

          // No report ever comes: let go after 15 seconds.
          await click(app, "Run cleanup");
          await app.until(`!!${button("Cleaning…")}`, 5_000);
          await app.until(`!!${button("Run cleanup")}`, 20_000);
          hold(live, "a machine that never answers does not hold the button", true, null);
          const CHIP = `[...${SEC("Storage")}.querySelectorAll('.nsto-note > .u-chip')].some((c) => c.textContent.trim() === 'Cleaning')`;
          await app.until(CHIP, 3_000).catch(() => {});
          hold(live, "its cleanup still said in the head", await app.run(CHIP), null);
          const sent = asked("run_gc").length;
          await click(app, "Run cleanup");
          await wait(400);
          hold(live, "pressed again it waits on that one, asking for no second", asked("run_gc").length === sent && (await app.run(`!!${button("Cleaning…")}`)), asked("run_gc").length - sent);
          main.say({ measured_at: Date.now(), last_sweep: { ...main.report.last_sweep, at: Date.now(), bytes_freed: 0 } });
          await app.until(`${SEC("Storage")}.querySelector('.nsto-result')?.textContent.trim() === 'Nothing to free'`, 5_000);
          hold(live, "a late result is still said, and the head's word goes with it", !(await app.run(CHIP)) && (await app.run(`!!${button("Run cleanup")}`)), "Nothing to free");

          // Away for a moment with a cleanup out: let go of whole, and one pressed after is sent.
          const before = asked("run_gc").length;
          await click(app, "Run cleanup");
          await settle(() => asked("run_gc").length === before + 1, "the cleanup asked before it went");
          await app.until(`!!${button("Cleaning…")}`, 5_000);
          main.leave();
          await app.until(`${SEC("Storage")}.innerText.includes('Offline') && ${button("Run cleanup")}?.disabled === true`, 10_000).catch(() => {});
          hold(live, "a machine that goes away lets go of the cleanup's button", await app.run(`${button("Run cleanup")}?.disabled === true && ${button("Run cleanup")}.getAttribute('aria-busy') !== 'true' && !${CHIP}`), null);
          await main.join();
          await app.until(`${button("Run cleanup")}?.disabled === false`, 20_000);
          await click(app, "Run cleanup");
          await settle(() => asked("run_gc").length === before + 2, "the one pressed after").catch(() => {});
          hold(live, "and one pressed once it is back is sent", asked("run_gc").length === before + 2, asked("run_gc").length - before);
          main.say({ measured_at: Date.now(), last_sweep: { ...main.report.last_sweep, at: Date.now(), bytes_freed: 0 } });
          await app.until(`!!${button("Run cleanup")}`, 5_000);

          // Back on its line it is sent what was set while it was away, and only then is that what its sheet says; open
          // meanwhile, the sheet turns by itself.
          await open(app, away);
          await askWork(app);
          hold(live, "a machine that is away: its sheet does not promise what was set", !/\bNo\. /.test(await workSays(app)), null);
          await away.join();
          await settle(() => away.retention.thread_dir_keep_hours === 0, "the limit at the machine once it is back");
          await app.until(`/^\\s*No\\. /.test(${WORK}?.querySelector('.nsto-work-lead')?.textContent ?? '')`, 20_000).catch(() => {});
          const now = await workSays(app);
          hold(live, "back with it, its open sheet says No, and no word of being away", /\bNo\. /.test(now) && now.includes("Files in archived thread folders") && !/offline/.test(now), now.slice(0, 300));
          await closeWork(app);
        });
      }
    } finally {
      await app.close();
    }
  });
}

writeFileSync(join(out, "facts.json"), J({ facts, misses, shots }, null, 2));
console.log(`\n${shots.length} shots, ${facts.length} measures, ${misses.length} missed`);
for (const m of misses) console.log(`MISS ${m}`);
process.exit(misses.length ? 1 : 0);
