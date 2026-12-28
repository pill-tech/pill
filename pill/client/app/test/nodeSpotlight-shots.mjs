// Pictures and measures of a Mac's Spotlight section (Settings, Places, a machine's page; wiki
// architecture/places/spotlight-exclusions/ui-design) for the UI Quality Gate's look by eye: the real app on a real hub
// that offers `spotlight_exclusions_ui`, its machines played here over the hub's own line, so each folder on screen is
// one a machine reported. At the desktop (1440x900, a mouse), a tablet (834x1194, a finger) and a phone (390x844, a
// finger), each in Dark and Light: every state, the list with every kind of row, and the sheet with each of its words.
// Then what it does: a press reaches the machine and moves no row, a fresh look waits for the machine's own report, a
// folder is added and taken away, and a hub that does not offer the part draws none of it. Every measure is said
// (`facts.json`), the pictures at 2x, as an owner's screen draws them; one that misses is said again at the end and the run exits 1. Not a test of the suite.
//
// With `rtl` the whole run is right to left, the paths' own order measured too.
//
//   CHROME=… node test/nodeSpotlight-shots.mjs <folder> [rtl]

import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { GLOSSARY_FLOOR } from "./layout-lint.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const out = resolve(process.argv[2] ?? "node-spotlight-shots");
mkdirSync(out, { recursive: true });
const RTL = process.argv[3] === "rtl";
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const FEATURE = "node_spotlight_exclusions";
const REFUSED = "macOS refused the change";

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
const e = (path, category, state = "excluded_by_pill", reason) => ({ path, category, state, ...(reason ? { reason } : {}) });
/** 34 folders, every kind of row among them. */
const MANY = [
  e("~/.pill/node", "pill"),
  ...["atlas", "borealis", "design-system", "handbook", "mobile-shell", "northwind-storefront-and-back-office", "payments", "site"].map((n) => e(`~/work/${n}`, "project")),
  e("/Volumes/Studio/film-tools", "project"),
  e("/Volumes/Studio/northwind", "project", "skipped", "missing"),
  e("~/Documents", "project", "skipped", "protected"),
  e("~/current", "project", "skipped", "link"),
  ...["~/.aider", "~/.claude", "~/.copilot", "~/.cursor", "~/.gemini", "~/.local/share/opencode", "~/.paseo", "~/.pi", "~/.windsurf", "~/Library/Application Support/Claude"].map((p) => e(p, "ai")),
  e("~/.codex", "ai", "already_excluded"),
  e("~/Library/Application Support/Codex", "ai", "kept_indexed"),
  ...["~/Code", "~/Repos", "~/git", "~/src"].map((p) => e(p, "code")),
  e("~/Developer", "code", "kept_indexed"),
  e("~/Code/exports", "custom", "covered", "~/Code"),
  e("~/Exports", "custom"),
  e("~/Movies/render-cache", "custom"),
  e("~/not-there", "custom", "skipped", "missing"),
];
const MANY_SET = { enabled: true, add_extra_paths: ["~/Code/exports", "~/Exports", "~/Movies/render-cache", "~/not-there"], add_keep_indexed: ["~/Developer", "~/Library/Application Support/Codex"] };
const FEW = [e("~/.pill/node", "pill"), e("~/work/atlas", "project"), e("~/.claude", "ai"), e("~/Code", "code")];
/** Three folders macOS would not give back: one no longer in any project, one unchecked here, one removed here. */
const STUCK = [e("~/.pill/node", "pill"), e("~/work/atlas", "project"), e("~/work/old-site", "project", "still_excluded", REFUSED), e("~/.claude", "ai"), e("~/Code", "code", "still_excluded", REFUSED), e("~/Exports", "custom", "still_excluded", REFUSED)];
/** What the machine's folder holds, so the section over this one is filled in as on a machine in use. Whole bytes: the hub drops a report with a part of one. */
const STORAGE = (() => {
  const gb = (n) => Math.round(n * 1e9);
  const harness = (id, n, sessions) => ({ harness: id, bytes: gb(n), sessions, cap_bytes: gb(6), over_cap_bytes: 0, pinned_bytes: gb(n * 0.9), reclaimable_bytes: gb(0.05) });
  const harnesses = [harness("claude-code", 5.2, 1204), harness("codex", 3.4, 412), harness("pi", 0.1, 31)];
  const parts = { threads_bytes: gb(2.3), worktrees_bytes: gb(16.4), engine_bytes: gb(1.9), database_bytes: gb(0.64), other_bytes: gb(0.38) };
  return {
    measured_at: Date.now() - 4 * 60_000, automatic_enabled: true, reclaimable_bytes: gb(3.6), disk_free_bytes: gb(212), disk_total_bytes: gb(926), thread_dirs: 148, worktrees: 23, ...parts, harnesses,
    total_bytes: Object.values(parts).reduce((a, b) => a + b, 0) + harnesses.reduce((a, h) => a + h.bytes, 0),
    last_sweep: { at: Date.now() - 2 * 3_600_000, dry_run: false, bytes_freed: gb(1.4), journals: 40, sessions: 12, thread_dirs: 6, worktrees: 3, packs: 0, docs_pruned: 9, errors: 0 },
    last_error: null, defaults: { enabled: true, harness_max_mb: 5120, open_worktree_keep_hours: 168, open_empty_dir_keep_hours: 336, open_session_keep_hours: 720, archived_session_keep_hours: 336, thread_dir_keep_hours: 0 },
  };
})();
/** How it stands, as a machine counts it. */
function report(entries, more = {}) {
  const of = (state) => entries.filter((x) => x.state === state).length;
  return {
    available: true, enabled: true, settings_rev: 0, managed_count: of("excluded_by_pill"), already_excluded_count: of("already_excluded"), kept_indexed_count: of("kept_indexed"), error_count: of("error") + of("still_excluded"), more_count: 0,
    entries, home: "/Users/sam", checked_at: Date.now() - 2 * 60_000, ...more,
  };
}

const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const nodeRow = (hub, id) => rows(hub, "node").find((n) => n.id === id);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
async function settle(test, what, ms = 20_000) {
  for (const end = Date.now() + ms; Date.now() < end; await wait(100)) {
    const got = test();
    if (got) return got;
  }
  throw new Error(`not in time: ${what}`);
}

/** A machine paired with the hub and played on its line. `set`: what its member set before it reported `says`. */
async function machine(hub, name, os, { speaks = true, set = null, says = null } = {}) {
  const paired = JSON.parse(execFileSync(HUB, ["pair", name, "--data", hub]).toString());
  if (!paired.node || !paired.key) throw new Error(`${name} was not paired: ${J(paired)}`);
  let ws;
  const m = { id: paired.node, name, orders: [], spotlight: { rev: 0 }, report: says, send: (frame) => ws.send(J(frame)), leave: () => ws.close() };
  /** Says how it stands, by the settings it holds now. */
  m.say = (more = {}) => m.send({ frame: "spotlight", ...(m.report = { ...m.report, settings_rev: m.spotlight.rev ?? 0, ...more }) });
  m.join = () => new Promise((ok, no) => {
    ws = new WebSocket(`ws://${readFileSync(join(hub, "nodes.addr"), "utf8").trim()}/`);
    const late = setTimeout(() => no(new Error(`${name}: no welcome`)), 20_000);
    ws.addEventListener("open", () =>
      m.send({
        frame: "hello", wire: 1, protocol_version: 1, features: ["node_storage_gc", ...(speaks ? [FEATURE] : [])], node: paired.node, key: paired.key, engine: "stand-in", version: "0.1.0", binary_version: "0.1.0", os,
        carries: { harnesses: [{ name: "claude-code", installed: true, version: "1" }] },
      }),
    );
    ws.addEventListener("close", (x) => no(new Error(`${name}: the line closed: ${x.code} ${x.reason}`)));
    ws.addEventListener("message", ({ data }) => {
      const f = JSON.parse(String(data));
      if (f.frame === "welcome") return void (clearTimeout(late), ok());
      if (f.frame === "settings") m.spotlight = { rev: 0, ...f.spotlight };
      if (f.frame === "spotlight_refresh") m.orders.push(f);
      if (typeof f.id === "string") m.send({ frame: "applied", id: f.id, ok: true });
    });
  });
  await m.join();
  await settle(() => nodeRow(hub, m.id)?.os === os, `${name}'s system on its row`);
  if (set) {
    for (const one of [set].flat()) cmd(hub, "node.spotlight_configure", { node: m.id, ...one });
    if (speaks) await settle(() => m.spotlight.rev === nodeRow(hub, m.id).spotlight.rev, `${name}'s settings at it`);
  }
  m.send({ frame: "storage", ...STORAGE });
  await settle(() => nodeRow(hub, m.id)?.storage?.measured_at === STORAGE.measured_at, `${name}'s storage on its row`);
  if (says) {
    m.say();
    await settle(() => nodeRow(hub, m.id)?.spotlight_status?.checked_at === says.checked_at, `${name}'s report on its row`);
  }
  return m;
}
async function machines(hub) {
  const on = { enabled: true };
  const all = {
    main: await machine(hub, "MacBook Pro", "macOS 27", { set: MANY_SET, says: report(MANY) }),
    off: await machine(hub, "Mac mini", "macOS 26.1", { says: report([], { enabled: false }) }),
    away: await machine(hub, "Old laptop", "macOS 15.6", { set: on, says: report(FEW, { checked_at: Date.now() - 26 * 3_600_000 }) }),
    unseen: await machine(hub, "New laptop", "macOS 27", { set: on }),
    older: await machine(hub, "Office iMac", "macOS 15.6", { speaks: false }),
    never: await machine(hub, "Lab Mac", "macOS 29", { says: report([], { available: false, unavailable_reason: "not_supported", enabled: false }) }),
    failed: await machine(hub, "Mac Studio", "macOS 27", { set: on, says: report([...FEW.slice(0, 3), e("~/Code", "code", "error", REFUSED)]) }),
    stuck: await machine(hub, "Travel Mac", "macOS 27", { set: [{ ...on, add_extra_paths: ["~/Exports"] }, { add_keep_indexed: ["~/Code"], remove_extra_paths: ["~/Exports"] }], says: report(STUCK) }),
    broken: await machine(hub, "Edit suite", "macOS 27", { set: on, says: report(FEW, { last_error: "macOS did not give its list of excluded folders" }) }),
    none: await machine(hub, "Kiosk", "macOS 27", { set: on, says: report([]) }),
    kept: await machine(hub, "Reading Mac", "macOS 27", { set: { ...on, add_keep_indexed: FEW.map((x) => x.path) }, says: report(FEW.map((x) => ({ ...x, state: "kept_indexed" }))) }),
    left: await machine(hub, "Spare Mac", "macOS 27", { set: [on, { enabled: false }], says: report([e("~/Code", "code", "still_excluded", REFUSED), e("~/.claude", "ai", "still_excluded", REFUSED)], { enabled: false, managed_count: 2 }) }),
    capped: await machine(hub, "Build Mac", "macOS 27", { set: on, says: report(FEW, { more_count: 12 }) }),
    first: await machine(hub, "Fresh Mac", "macOS 27", { set: on }),
    linux: await machine(hub, "Build server", "Ubuntu 24.04"),
    windows: await machine(hub, "Desk PC", "Windows 11"),
  };
  all.away.leave();
  all.unseen.leave();
  return all;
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
const S = SEC("Spotlight");
const FOLD = `${S}.querySelector('.nsp-fold button[aria-expanded]')`;
const SWITCH = `${S}.querySelector('[role=switch]')`;
const SHEET = `document.querySelector('.u-sheet.nsp-sh')`;
const folder = (path) => `${S}.querySelector('li[data-folder=${J(path)}]')`;
const button = (label, within = S) => `[...(${within}?.querySelectorAll('button') ?? [])].find((b) => b.textContent.trim() === ${J(label)})`;
const click = (app, label, within) => app.run(`(${button(label, within)}.click(), true)`);
const says = (app, within = S) => app.run(`${within}?.innerText ?? ''`);
async function open(app, m, drawn = `!!${S}`) {
  await app.run(`(__pill.go(${J({ project: null, screen: { kind: "settings-page", area: "places", path: [m.id] } })}), true)`);
  await app.until(`document.querySelector('.us-page #us-t')?.textContent.trim() === ${J(m.name)} && !!${SEC("Machine")} && ${drawn}`, 20_000);
  await wait(400);
}
const unfold = async (app) => {
  await app.run(`(() => { const b = ${FOLD}; if (b.getAttribute('aria-expanded') !== 'true') b.click(); return true; })()`);
  await app.until(`!!${S}.querySelector('.nsp-gr li')`, 5_000);
};
/** Where each folder's row stands from the section's top, and how high it is. */
const places = (app) => app.run(`(() => { const s = ${S}, top = s.getBoundingClientRect().top; return Object.fromEntries([['switch', s.querySelector('.us-tog')], ['fold', s.querySelector('.nsp-fold')], ...[...s.querySelectorAll('li[data-folder]')].map((l) => [l.dataset.folder, l])].filter(([, l]) => l).map(([k, l]) => { const r = l.getBoundingClientRect(); return [k, [Math.round((r.top - top) * 2) / 2, Math.round(r.height * 2) / 2]]; })); })()`);
const same = (a, b) => Object.keys(a).every((k) => b[k] && Math.abs(a[k][0] - b[k][0]) <= 0.5 && Math.abs(a[k][1] - b[k][1]) <= 0.5);

const MEASURE = (finger) => `(() => {
  const page = document.querySelector('.us-page'), s = ${S};
  const vw = document.documentElement.clientWidth, col = s.getBoundingClientRect();
  const all = [...s.querySelectorAll('*')].filter((x) => x.getClientRects().length && !x.closest('.u-sr, .sr') && getComputedStyle(x).visibility !== 'hidden');
  const say = (x) => x.tagName.toLowerCase() + '.' + [...x.classList].join('.') + ' ' + (x.textContent || '').trim().slice(0, 60);
  const px = (v) => parseFloat(v) || 0;
  const lines = (x) => { const r = document.createRange(); r.selectNodeContents(x); return new Set([...r.getClientRects()].map((c) => Math.round(c.top))).size; };
  const ends = (list, side) => [...new Set(list.map((x) => Math.round(x.getBoundingClientRect()[side])))];
  // Words outside a path's own code face that are the machinery's, never a person's.
  const bare = s.cloneNode(true); for (const c of bare.querySelectorAll('code, svg')) c.remove();
  const fold = s.querySelector('.nsp-fold');
  const rows = [...s.querySelectorAll('li[data-folder]')];
  const checks = rows.map((l) => l.querySelector('.us-row-e > .ic')).filter((x) => x && getComputedStyle(x).visibility !== 'hidden');
  return {
    sideways: Math.max(document.documentElement.scrollWidth, document.body.scrollWidth) - vw,
    past: all.filter((x) => { const r = x.getBoundingClientRect(); return !x.closest('.nsp-x') && !x.closest('svg') && (r.right > col.right + 1 || r.left < col.left - 1); }).map(say),
    words: (bare.textContent.match(/\\u00b7|\\b(node|reconcil\\w*|managed|ledger|undefined|NaN)\\b/gi) || []),
    cut: all.filter((x) => x.matches('.us-row-v, .us-row-n, .us-row-s, .nsp-p, .u-chip, .nsp-g') && x.scrollWidth > x.clientWidth + 1 && getComputedStyle(x).display !== 'inline').map(say),
    head: lines(s.querySelector('.us-sec-h > h2')),
    lined: all.filter((x) => x.matches('.us-row-v, .u-chip, .nsp-g')).filter((x) => lines(x) > 1).map(say),
    square: all.filter((x) => x.matches('.u-btn, .u-chip, .u-ib')).filter((x) => px(getComputedStyle(x).borderTopLeftRadius) < Math.min(x.offsetHeight, x.offsetWidth) / 2 - (x.matches('.u-btn') ? 4 : 0)).map(say),
    shadowed: all.filter((x) => getComputedStyle(x).boxShadow !== 'none').map(say),
    small: ${finger} ? all.filter((x) => x.matches('button, [role=switch]')).filter((x) => { const r = x.getBoundingClientRect(), row = x.closest('.us-row')?.getBoundingClientRect(); return (r.height < 43.5 && !(x.matches('[role=switch], .u-help, .inf') && row?.height >= 43.5)) || (x.matches('.nsp-x') && r.width < 43.5); }).map((x) => say(x) + ' ' + J(x)) : [],
    fold: fold ? Math.round(fold.firstElementChild.getBoundingClientRect().height) : null,
    tall: rows.map((l) => [l.dataset.folder, Math.round(l.firstElementChild.getBoundingClientRect().height)]),
    counted: rows.length ? { value: s.querySelector('.nsp-fold .us-row-v:not(.fault)').textContent.trim(), checked: s.querySelectorAll('li[data-folder] [aria-checked=true], li[data-folder] [data-mark=true]').length, added: rows.filter((l) => l.querySelector('.nsp-x') && !l.querySelector('.us-row-v') && !l.querySelector('.nsp-line')).length } : null,
    // Where each mark's own ink ends, a check's and a Remove's, and each row's words.
    marks: (() => { const at = (x) => { const r = x.getBoundingClientRect(); return Math.round((${RTL} ? r.left : r.right) * 2) / 2; }; return { ink: [...new Set([...checks, ...s.querySelectorAll('.nsp-x > .u-ic')].map((x) => at(x.querySelector('use'))))], words: [...new Set([...s.querySelectorAll('li[data-folder] .us-row-v')].map(at))] }; })(),
    checkEnds: ends(checks, ${RTL} ? 'left' : 'right'),
    // Drawn from its first letter to its last, left to right, whichever way the page reads.
    turned: [...s.querySelectorAll('.nsp-p')].filter((c) => { const t = c.firstChild; if (!t) return false; const box = (i) => { const r = document.createRange(); r.setStart(t, i); r.setEnd(t, i + 1); return r.getBoundingClientRect(); }; const a = box(0), z = box(t.data.length - 1); return Math.abs(a.top - z.top) < 4 && a.left > z.left; }).map(say),
    groups: [...s.querySelectorAll('.nsp-gr')].map((g) => [g.getAttribute('role'), document.getElementById(g.getAttribute('aria-labelledby'))?.textContent, g.querySelector('h3').textContent]),
    // Red is for what macOS refused; a folder that is out of Spotlight for no reason of its own is as quiet as its words.
    red: [...s.querySelectorAll('li[data-folder] .us-row-v.fault')].map((x) => x.textContent.trim()),
    loud: [...s.querySelectorAll('li[data-folder]')].filter((l) => { const v = l.querySelector('.us-row-v'), said = v && getComputedStyle(v).visibility !== 'hidden' ? v.textContent.trim() : ''; const quiet = getComputedStyle(l.querySelector('.nsp-p')).color === getComputedStyle(s.querySelector('.nsp-g')).color; return quiet !== ['Kept indexed', 'Not found', 'Too broad', 'Symlink'].includes(said); }).map((l) => l.dataset.folder),
    first: (() => { const g = s.querySelector('.nsp-gr'); return g ? getComputedStyle(g).paddingTop : null; })(),
    // Where a row says a folder is refused, no check is drawn.
    wrong: [...s.querySelectorAll('li[data-folder]')].filter((l) => l.querySelector('.us-row-v.fault') && [...l.querySelectorAll('.us-row-e > .ic')].some((i) => getComputedStyle(i).visibility !== 'hidden')).map((l) => l.dataset.folder),
    gap: (() => { const bad = s.querySelector('.nsp-bad'); if (!bad) return null; const a = bad.getBoundingClientRect(), b = bad.nextElementSibling.getBoundingClientRect(); return Math.round(${RTL} ? a.left - b.right : b.left - a.right); })(),
    pads: [...new Set(rows.map((l) => getComputedStyle(l.firstElementChild).paddingTop))],
    roomy: [...s.querySelectorAll('[role=checkbox]')].filter((b) => !b.querySelector('.us-row-v')).map(say),
    under: (() => { const a = s.querySelector('.us-acts'); if (!a) return null; let b = a.previousElementSibling; while (b && !b.getClientRects().length) b = b.previousElementSibling; return Math.round(a.getBoundingClientRect().top - b.getBoundingClientRect().bottom); })(),
    acts: [...s.querySelectorAll('.us-acts > button')].map((b) => { const r = b.getBoundingClientRect(); return [Math.round(r.top), Math.round(r.width)]; }),
  };
  function J(x) { const r = x.getBoundingClientRect(); return Math.round(r.width) + 'x' + Math.round(r.height); }
})()`;
async function measure(app, at, finger, view) {
  const m = await app.run(MEASURE(finger));
  hold(at, "nothing runs sideways", m.sideways <= 0 && !m.past.length, { sideways: m.sideways, past: m.past });
  hold(at, "no mid-dot, none of the machinery's words", !m.words.length, m.words);
  hold(at, "no words cut, no value over two lines", !m.cut.length && !m.lined.length && m.head === 1, { cut: m.cut, lined: m.lined, head: m.head });
  hold(at, "full pills, no shadow", !m.square.length && !m.shadowed.length, { square: m.square, shadowed: m.shadowed });
  hold(at, "every path in its own order", !m.turned.length, m.turned);
  if (m.fold !== null) hold(at, "the folded row at its one height or more", m.fold >= (view === "phone" ? 56 : 52), m.fold);
  if (m.counted) {
    hold(at, "the value is the checked rows and the added ones that are out", Number(m.counted.value.split(" ")[0]) === m.counted.checked + m.counted.added, m.counted);
    hold(at, "a folder's row 32 to a mouse, 48 to a finger, or more", m.tall.every(([, h]) => h >= (finger ? 48 : 32)) && m.tall.some(([, h]) => h <= (finger ? 48 : 34)), m.tall.filter(([, h]) => h > (finger ? 48 : 34)));
    hold(at, "the checks down one edge", m.checkEnds.length <= 1, m.checkEnds);
    const spread = (list) => (list.length ? Math.max(...list) - Math.min(...list) : 0);
    hold(at, "every check and Remove ends on one edge, and so do the words before them", spread(m.marks.ink) <= 1 && spread(m.marks.words) <= 1, m.marks);
    hold(at, "each group named by its own heading", m.groups.every(([role, label, name]) => role === "group" && !!name && label === name), m.groups.map((g) => g[2]));
    hold(at, "every checkbox holds its words' room", !m.roomy.length, m.roomy);
    hold(at, "red only for what macOS refused, and no check on it", m.red.every((w) => w === "Not excluded" || w === "Still excluded") && !m.wrong.length, { red: m.red, wrong: m.wrong });
    hold(at, "a path quiet where it is kept, not found, too broad or a link, and nowhere else", !m.loud.length, m.loud);
    hold(at, "the first group's name 8 clear of the facts but on the phone", m.first === (view === "phone" ? "0px" : "8px"), m.first);
    hold(at, "each row's room above its path: 5 to a mouse, 8 to a finger", m.pads.length === 1 && m.pads[0] === (finger ? "8px" : "5px"), m.pads);
  }
  const retired = await app.run(GLOSSARY_FLOOR);
  hold(at, "no retired name, by the linter's own reading", !retired.length, retired);
  if (m.gap !== null) hold(at, "how many failed 12 from how many are excluded", m.gap === 12, m.gap);
  if (m.under !== null) hold(at, "the buttons 12 under what they follow", m.under >= 8 && m.under <= 16, m.under);
  if (m.acts.length === 2) hold(at, "the two side by side", m.acts[0][0] === m.acts[1][0] && (view !== "phone" || Math.abs(m.acts[0][1] - m.acts[1][1]) <= 1), m.acts);
  if (finger) hold(at, "a finger's 44", !m.small.length, m.small);
  return m;
}
async function picture(app, name) {
  const { data } = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
  writeFileSync(join(out, `${name}.png`), Buffer.from(data, "base64"));
  shots.push(`${name}.png`);
  console.log(`shot ${name}.png`);
}
/** `at`: what stands near the top of the picture, the section itself if not said. */
async function shoot(app, name, at = S) {
  await app.run(`(() => { const s = ${at}; s.scrollIntoView({ block: 'start' }); for (let p = s.parentElement; p; p = p.parentElement) if (p.scrollHeight > p.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(p).overflowY)) { p.scrollTop -= 24; break; } return true; })()`);
  await wait(400);
  await picture(app, name);
}
/** The app on a hub started with `env` more. */
async function appOn(env, opts) {
  process.env.PILL_DEMO_HUB_ENV = J(env);
  return openApp({ quiet: true, scale: 2, ...opts });
}
const OFFERED = { PILL_HUB_FEATURES: "spotlight_exclusions_ui,disk_retention_ui" };

// ---------- a hub that does not offer the part: none of it ----------
await attempt("not offered", async () => {
  const app = await appOn({ PILL_HUB_FEATURES: "-spotlight_exclusions_ui" }, { width: 1440, height: 900, hover: true });
  try {
    const m = await machine(app.hub, "MacBook Pro", "macOS 27", { set: { enabled: true }, says: report(FEW) });
    await load(app, "ink");
    await open(app, m, `!!${SEC("Screen and files")}`);
    hold("not offered", "its page has no such section", await app.run(`!${S} && !document.querySelector('.nsp')`), await app.run(`[...document.querySelectorAll('.us-page section')].map((s) => s.dataset.secName)`));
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
      const all = await machines(app.hub);
      for (const mode of ["ink", "paper"]) {
        const tag = (s) => `${s}-${view}-${mode === "ink" ? "dark" : "light"}`;
        await load(app, mode);

        await attempt(tag("on"), async () => {
          const at = tag("on");
          await open(app, all.main);
          const order = await app.run(`[...document.querySelectorAll('.us-page section')].map((s) => s.dataset.secName)`);
          const i = order.indexOf("Spotlight");
          hold(at, "right after Disk cleanup, right before Screen and files", order[i - 1] === "Disk cleanup" && order[i + 1] === "Screen and files", order);
          await measure(app, at, finger, view);
          const shut = await says(app);
          for (const w of ["Checked", "Exclude code and AI folders", "Folders", "27 excluded", "9 projects", "4 code", "11 AI", "2 added", "1 Pill", "2 kept indexed", "Add folder", "Check now"]) hold(at, `says ${w}`, shut.includes(w), shut.includes(w) || shut);
          hold(at, "folded: no folder drawn", !(await app.run(`!!${S}.querySelector('li[data-folder]')`)), null);
          await shoot(app, at);
          const before = await places(app);
          await unfold(app);
          const after = await places(app);
          hold(at, "the row pressed stays where it was", same({ switch: before.switch, fold: before.fold }, after), [before, after.fold]);
          const list = tag("list");
          await measure(app, list, finger, view);
          hold(list, "every folder, in its group", (await app.run(`${S}.querySelectorAll('li[data-folder]').length`)) === MANY.length && (await app.run(`[...${S}.querySelectorAll('.nsp-g')].map((h) => h.textContent).join()`)) === "Projects,Code,AI tools,Added,Pill", MANY.length);
          for (const [path, words] of [["/Volumes/Studio/northwind", "Not found"], ["~/Documents", "Too broad"], ["~/current", "Symlink"], ["~/.codex", "Already excluded"], ["~/Developer", "Kept indexed"], ["~/Code/exports", "In ~/Code"], ["~/not-there", "Not found"]]) hold(list, `${path} says ${words}`, (await app.run(`${folder(path)}.innerText`)).includes(words), await app.run(`${folder(path)}.innerText`));
          hold(list, "no control where there is nothing to choose", await app.run(`['~/.codex', '~/Documents', '~/current', '/Volumes/Studio/northwind'].every((p) => !${S}.querySelector('li[data-folder="' + p + '"] button'))`), null);
          await shoot(app, list, `${S}.querySelector('.nsp-list')`);
          await shoot(app, `${list}-end`, `${S}.querySelector('.nsp-gr[data-group=ai]')`);
        });

        for (const [state, m, want, not] of [
          ["off", all.off, ["Exclude code and AI folders"], /Folders|Add folder|Check|Applying/],
          ["offline", all.away, ["Applies when online", "4 excluded", "Add folder"], /Checked|Applying/],
          ["offline-never", all.unseen, ["Applies when online", "Not checked yet"], /Checked|Applying|excluded/],
          ["older", all.older, ["Needs a newer Pill"], /Folders|Add folder|Checked|Applying/],
          ["unsupported", all.never, ["Not supported on this macOS"], /Folders|Add folder|Checked|Applying/],
          ["first", all.first, ["Applying", "Checking"], /excluded|Checked/],
          ["none", all.none, ["Checked", "None found", "Add folder", "Check now"], /excluded/],
          ["kept", all.kept, ["Checked", "0 excluded", "4 kept indexed"], /failed/],
          ["broken", all.broken, ["Checked", "macOS did not give its list of excluded folders", "4 excluded"], /failed/],
          ["left", all.left, ["Checked", "2 folders still excluded", "Try again"], /Add folder|Check now/],
        ])
          await attempt(tag(state), async () => {
            const at = tag(state);
            await open(app, m);
            if (state.startsWith("offline")) await app.until(`${S}.innerText.includes('Applies when online')`, 20_000);
            await measure(app, at, finger, view);
            const said = await says(app);
            for (const w of want) hold(at, `says ${w}`, said.includes(w), said.includes(w) || said);
            hold(at, "and nothing it should not", !not.test(said), said);
            if (state === "off") hold(at, "off is one row", (await app.run(`${S}.querySelectorAll('.us-row').length`)) === 1 && !(await app.run(`!!${S}.querySelector('.us-acts, p')`)), null);
            if (state === "older" || state === "unsupported") hold(at, "its switch cannot be pressed", await app.run(`${SWITCH}.disabled || ${SWITCH}.getAttribute('aria-disabled') === 'true'`), await app.run(`${SWITCH}.outerHTML`));
            if (state === "offline") hold(at, "all but Check now can be", await app.run(`${button("Check now")}.disabled && !${button("Add folder")}.disabled && !${SWITCH}.disabled`), null);
            if (state === "none" || state === "first" || state === "offline-never") hold(at, "no fold where there is no list", !(await app.run(`!!${FOLD}`)), null);
            await shoot(app, at);
          });

        await attempt(tag("failed"), async () => {
          const at = tag("failed");
          await open(app, all.failed);
          await unfold(app);
          await measure(app, at, finger, view);
          const said = await says(app);
          for (const w of ["1 failed", "3 excluded", "Not excluded", REFUSED]) hold(at, `says ${w}`, said.includes(w), said.includes(w) || said);
          hold(at, "neither checked nor not, to a screen reader", (await app.run(`${folder("~/Code")}.querySelector('[role=checkbox]').getAttribute('aria-checked')`)) === "mixed", null);
          await shoot(app, at);
        });
        await attempt(tag("still"), async () => {
          const at = tag("still");
          await open(app, all.stuck);
          await unfold(app);
          await measure(app, at, finger, view);
          const said = await says(app);
          for (const w of ["3 failed", "3 excluded"]) hold(at, `says ${w}`, said.includes(w), said.includes(w) || said);
          for (const [path, control] of [["~/work/old-site", false], ["~/Code", true], ["~/Exports", false]]) {
            const got = await app.run(`(() => { const l = ${folder(path)}; return { words: l?.innerText ?? '', mark: l?.firstElementChild.getAttribute('aria-checked') ?? l?.firstElementChild.dataset.mark, buttons: l?.querySelectorAll('button').length }; })()`);
            hold(at, `${path}: still excluded, why under it, ${control ? "checked again by a press" : "no control"}`, got.words.includes("Still excluded") && got.words.includes(REFUSED) && got.mark === "mixed" && got.buttons === (control ? 1 : 0), got);
          }
          await shoot(app, at);
        });
        await attempt(tag("help"), async () => {
          const at = tag("help");
          await open(app, all.failed);
          await app.run(`(${S}.scrollIntoView({ block: 'center' }), true)`);
          await wait(200);
          const mark = await app.run(`(() => { const r = ${S}.querySelector('.inf').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
          if (finger) await app.run(`(${S}.querySelector('.inf').click(), true)`);
          else await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: mark[0], y: mark[1] });
          await app.until(`document.body.innerText.includes('Finder search skips these folders too.')`, 5_000);
          await wait(400);
          hold(at, "its help says the one thing nobody would see", true, null);
          await picture(app, at);
          if (!finger) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 4, y: 4 });
          await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
          await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
        });
        await attempt(tag("removed"), async () => {
          const at = tag("removed"), m = all.main;
          await open(app, m);
          await unfold(app);
          await app.run(`(${folder("~/Movies/render-cache")}.scrollIntoView({ block: 'center' }), ${folder("~/Movies/render-cache")}.querySelector('.nsp-x').click(), true)`);
          await app.until(`!${folder("~/Movies/render-cache")} && !!document.querySelector('.u-toasts')?.innerText.includes('Removed ~/Movies/render-cache')`, 5_000);
          await wait(500);
          hold(at, "gone at once, and a way back", await app.run(`[...document.querySelectorAll('.u-toasts button')].some((b) => /Undo/.test(b.textContent))`), null);
          await picture(app, at);
          await app.run(`([...document.querySelectorAll('.u-toasts button')].find((b) => /Undo/.test(b.textContent)).click(), true)`);
          await settle(() => m.spotlight.extra_paths?.includes("~/Movies/render-cache"), "back by Undo, at the machine");
          await app.until(`!!${folder("~/Movies/render-cache")}`, 5_000);
          m.say({ checked_at: Date.now() - 2 * 60_000 });
          await app.until(`!${S}.innerText.includes('Applying')`, 5_000);
        });
        await attempt(tag("capped"), async () => {
          await open(app, all.capped);
          await unfold(app);
          hold(tag("capped"), "what the report left out is counted, last", /12 more\s+Add folder/.test(await says(app)), (await says(app)).slice(-80));
          await shoot(app, tag("capped"));
        });
        await attempt(tag("sheet"), async () => {
          const at = tag("sheet");
          await open(app, all.main);
          await click(app, "Add folder");
          await app.until(`!!${SHEET}?.querySelector('.u-input')`, 5_000);
          await wait(300);
          hold(at, "the caret in its field", await app.run(`document.activeElement === ${SHEET}.querySelector('.u-input')`), null);
          await picture(app, at);
          const add = async (text) => {
            await app.run(`(() => { const i = ${SHEET}.querySelector('.u-input'); i.value = ${J(text)}; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
            await wait(50);
            await click(app, "Add", SHEET);
            await wait(150);
            return app.run(`${SHEET}?.querySelector('[id$="-h"]')?.textContent.trim() ?? ''`);
          };
          for (const [text, fault] of [["", "Enter a folder."], ["Exports", "Start with / or ~/."], ["~/a/../b", "No .. in the path."], ["~/Exports", "Already in the list."], ["~/Documents", "Too broad. Pick a folder inside it."]]) {
            const got = await add(text);
            hold(at, `${J(text)}: ${fault}`, got === fault, got);
          }
          await picture(app, `${at}-fault`);
          await click(app, "Cancel", SHEET);
          await app.until(`!${SHEET}`, 5_000);
        });
        for (const m of [all.linux, all.windows])
          await attempt(tag(m.name), async () => {
            await open(app, m, `!!${SEC("Screen and files")}`);
            hold(tag(m.name), "no Mac: no section", !(await app.run(`!!${S}`)), await app.run(`[...document.querySelectorAll('.us-page section')].map((s) => s.dataset.secName)`));
          });
      }

      // ---------- what it does, on each: under a mouse and under a finger ----------
      {
        const live = `live-${view}`;
        await attempt(live, async () => {
          await load(app, "ink");
          const m = all.off;
          await open(app, m);
          // On: the rows it adds move nothing that stood, and the first report nothing at all.
          const stood = await places(app);
          await app.run(`(${SWITCH}.click(), true)`);
          await app.until(`${S}.innerText.includes('Checking')`, 5_000);
          const checking = await places(app);
          hold(live, "turned on, the switch stays where it was", same({ switch: stood.switch }, checking), [stood, checking]);
          const acts = `Math.round(${S}.querySelector('.us-acts').getBoundingClientRect().top - ${S}.getBoundingClientRect().top)`;
          const actsAt = await app.run(acts);
          await settle(() => m.spotlight.enabled === true, "on, at the machine");
          await shoot(app, `${live}-checking`);
          m.report = report(FEW, { checked_at: Date.now() });
          m.say();
          await app.until(`${S}.innerText.includes('4 excluded')`, 5_000);
          await wait(200);
          hold(live, "its first report moves nothing", same(checking, await places(app)) && (await app.run(acts)) === actsAt, [checking, await places(app), actsAt, await app.run(acts)]);
          hold(live, "checked just now", /Checked \d+ s ago/.test(await says(app)), (await says(app)).slice(0, 60));

          // One unchecked and checked again, by a press and by the keyboard: no row moves, none changes its height.
          await unfold(app);
          const rowsAt = await places(app);
          const CODE = `${folder("~/Code")}.querySelector('[role=checkbox]')`;
          await app.run(`(${CODE}.focus(), ${CODE}.click(), true)`);
          await app.until(`${CODE}.getAttribute('aria-checked') === 'false'`, 2_000);
          hold(live, "unchecked at once, the count with it", /3 excluded/.test(await says(app)) && /1 kept indexed/.test(await says(app)), (await says(app)).slice(0, 200));
          hold(live, "no row moves, none changes its height", same(rowsAt, await places(app)), [rowsAt, await places(app)]);
          hold(live, "the focus stays on it", await app.run(`document.activeElement === ${CODE}`), null);
          await settle(() => J(m.spotlight.keep_indexed_paths) === J(["~/Code"]), "kept indexed, at the machine");
          await app.until(`${S}.innerText.includes('Applying')`, 5_000);
          await wait(3500);
          hold(live, "still as chosen until the machine says so", (await app.run(`${CODE}.getAttribute('aria-checked')`)) === "false" && (await says(app)).includes("Applying"), (await says(app)).slice(0, 60));
          await shoot(app, `${live}-unchecked`);
          m.say({ entries: FEW.map((x) => (x.path === "~/Code" ? { ...x, state: "kept_indexed" } : x)), checked_at: Date.now() });
          await app.until(`!${S}.innerText.includes('Applying')`, 5_000);
          hold(live, "its report moves nothing either", same(rowsAt, await places(app)), await places(app));
          for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: " ", code: "Space", text: type === "keyDown" ? " " : undefined, windowsVirtualKeyCode: 32 });
          await app.until(`${CODE}.getAttribute('aria-checked') === 'true'`, 2_000);
          await settle(() => !m.spotlight.keep_indexed_paths?.length, "excluded again, at the machine");
          hold(live, "Space checks it again", true, m.spotlight);
          m.say({ entries: FEW, checked_at: Date.now() });

          // Unchecked, a folder brings in the projects inside it, over it, with the machine's report, and checked again
          // takes them away: on screen the row pressed stays under the finger, whatever comes or goes above it.
          await app.until(`!${S}.innerText.includes('Applying')`, 5_000);
          await app.run(`(${CODE}.scrollIntoView({ block: 'center' }), true)`);
          await wait(200);
          const topOf = () => app.run(`${CODE}.getBoundingClientRect().top`);
          const ours = ["atlas", "borealis", "handbook", "payments"].map((n) => e(`~/Code/${n}`, "project"));
          const stoodAt = await topOf();
          await app.run(`(${CODE}.click(), true)`);
          await settle(() => J(m.spotlight.keep_indexed_paths) === J(["~/Code"]), "kept indexed, at the machine");
          m.say({ entries: [...FEW.map((x) => (x.path === "~/Code" ? { ...x, state: "kept_indexed" } : x)), ...ours], checked_at: Date.now() });
          await app.until(`!!${folder("~/Code/payments")} && !${S}.innerText.includes('Applying')`, 5_000);
          await wait(300);
          const grew = await topOf();
          const around = await app.run(`(() => { const out = []; for (let p = ${CODE}.parentElement; p; p = p.parentElement) if (/auto|scroll/.test(getComputedStyle(p).overflowY)) out.push([p.tagName + '.' + p.className, p.scrollTop, p.clientHeight, p.scrollHeight]); return out; })()`);
          hold(live, "4 projects came in over the row pressed, and it moved 1px at most", Math.abs(grew - stoodAt) <= 1, [stoodAt, grew, around]);
          await app.run(`(${CODE}.click(), true)`);
          await settle(() => !m.spotlight.keep_indexed_paths?.length, "excluded again, at the machine");
          m.say({ entries: FEW, checked_at: Date.now() });
          await app.until(`!${folder("~/Code/payments")} && !${S}.innerText.includes('Applying')`, 5_000);
          await wait(300);
          const shrank = await topOf();
          hold(live, "and 1px at most as they went", Math.abs(shrank - stoodAt) <= 1, [stoodAt, shrank]);
          hold(live, "the page's own scroll anchoring is as it was", await app.run(`(() => { for (let p = ${S}; p; p = p.parentElement) if (p.style.overflowAnchor) return p.outerHTML.slice(0, 120); return ''; })()`) === "", null);

          // A fresh look waits for the machine's own report.
          await app.until(`!${S}.innerText.includes('Applying')`, 5_000);
          await app.until(`!!${button("Check now")}`, 5_000);
          await click(app, "Check now");
          await settle(() => m.orders.length === 1, "the fresh look asked of the machine");
          await wait(600);
          hold(live, "Check now waits for the machine's report, not the hub's answer", await app.run(`${button("Checking…")}?.getAttribute('aria-busy') === 'true'`), null);
          m.say({ checked_at: Date.now() });
          await app.until(`!!${button("Check now")}`, 5_000);
          hold(live, "and is done with it, though nothing else changed", true, null);

          // Added: the sheet closes, the list shows it, the machine has it. Removed: gone at once, and back by Undo.
          await click(app, "Add folder");
          await app.until(`!!${SHEET}?.querySelector('.u-input')`, 5_000);
          await app.run(`(() => { const i = ${SHEET}.querySelector('.u-input'); i.value = '/Users/sam/Exports/'; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
          await wait(50);
          await click(app, "Add", SHEET);
          await app.until(`!${SHEET} && !!${folder("~/Exports")}`, 5_000);
          await settle(() => J(m.spotlight.extra_paths) === J(["~/Exports"]), "the folder at the machine");
          hold(live, "a path in full is the one under home, and counted", /5 excluded/.test(await says(app)) && /1 added/.test(await says(app)), m.spotlight.extra_paths);
          m.say({ entries: [...FEW, e("~/Exports", "custom", "skipped", "missing")], checked_at: Date.now() });
          await app.until(`${folder("~/Exports")}.innerText.includes('Not found')`, 5_000);
          hold(live, "one that is not there says so, and is not counted", /4 excluded/.test(await says(app)), (await says(app)).slice(0, 120));
          await shoot(app, `${live}-added`);
          await app.run(`(() => { const b = ${folder("~/Exports")}.querySelector('.nsp-x'); b.focus(); b.click(); return true; })()`);
          await app.until(`!${folder("~/Exports")}`, 2_000);
          await wait(100);
          hold(live, "removed at once, the focus on Add folder", await app.run(`document.activeElement === ${button("Add folder")}`), await app.run(`document.activeElement?.outerHTML.slice(0, 120)`));
          await settle(() => !m.spotlight.extra_paths?.length, "gone at the machine");
          await app.until(`document.querySelector('.u-toasts')?.innerText.includes('Removed ~/Exports')`, 5_000);
          await wait(600);
          await picture(app, `${live}-removed`);
          await app.run(`([...document.querySelectorAll('.u-toasts button')].find((b) => /Undo/.test(b.textContent)).click(), true)`);
          await settle(() => J(m.spotlight.extra_paths) === J(["~/Exports"]), "back by Undo");
          await app.until(`!!${folder("~/Exports")}`, 5_000);
          hold(live, "Undo puts it back", true, null);


          // One macOS would not give back is checked again at once, and nothing else on the list says anything new.
          await open(app, all.stuck);
          await unfold(app);
          const others = `['~/work/old-site', '~/Exports'].map((p) => ${S}.querySelector('li[data-folder="' + p + '"]')?.innerText ?? '').join('|')`;
          const othersSaid = await app.run(others);
          await app.run(`(${CODE}.click(), true)`);
          await app.until(`${CODE}.getAttribute('aria-checked') === 'true'`, 2_000);
          hold(live, "checked again: the count with it, the other two as they were", /2 failed/.test(await says(app)) && (await app.run(others)) === othersSaid, (await says(app)).slice(0, 200));
          await settle(() => !all.stuck.spotlight.keep_indexed_paths?.length, "excluded again, at the machine");
          all.stuck.say({ entries: STUCK.map((x) => (x.path === "~/Code" ? e("~/Code", "code") : x)), checked_at: Date.now() });
          await app.until(`!${S}.innerText.includes('Applying')`, 5_000);
          hold(live, "and stays so once the machine says it is", (await app.run(`${CODE}.getAttribute('aria-checked')`)) === "true", null);

          // Settings search finds it, and leads to Places.
          await app.run(`(__pill.go({ project: null, screen: { kind: "settings-page" } }), true)`);
          await app.until(`!!document.querySelector('input[aria-label="Search settings"]')`, 10_000);
          await app.run(`(() => { const i = document.querySelector('input[aria-label="Search settings"]'); i.value = 'spotlight'; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
          await app.until(`!!document.querySelector('.us-find')?.innerText.includes('Spotlight')`, 5_000);
          hold(live, "Settings search finds Spotlight", true, await app.run(`document.querySelector('.us-find').innerText.slice(0, 120)`));

          // Away, then back: Check now cannot be pressed, and what was set meanwhile reaches it.
          await open(app, all.away);
          await app.until(`${S}.innerText.includes('Applies when online')`, 10_000);
          await app.run(`(${SWITCH}.click(), true)`);
          await settle(() => nodeRow(app.hub, all.away.id).spotlight.enabled === false, "off, at the hub");
          await app.until(`!${S}.querySelector('.us-acts')`, 5_000);
          hold(live, "turned off while it is away: the list goes at once", !(await says(app)).includes("Folders"), await says(app));
          await all.away.join();
          await settle(() => all.away.spotlight.rev === 2 && !all.away.spotlight.enabled, "off, at the machine once it is back");
          await app.until(`${S}.innerText.includes('Applying')`, 10_000);
          all.away.say({ enabled: false, entries: [], managed_count: 0, checked_at: Date.now() });
          await app.until(`!${S}.innerText.includes('Applying')`, 5_000);
          hold(live, "given back: the switch alone", (await app.run(`${S}.querySelectorAll('.us-row').length`)) === 1 && !/Checked|still/.test(await says(app)), await says(app));

          // Off with folders left behind: Try again asks for a look.
          await open(app, all.left);
          await click(app, "Try again");
          await settle(() => all.left.orders.length === 1, "asked again");
          all.left.say({ entries: [], managed_count: 0, error_count: 0, checked_at: Date.now() });
          await app.until(`!${S}.innerText.includes('still excluded')`, 5_000);
          hold(live, "and once they are back in Spotlight nothing is left to say", (await app.run(`${S}.querySelectorAll('.us-row').length`)) === 1, await says(app));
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
