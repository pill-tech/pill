// An activity line (thread/BackgroundLine.tsx `.act.bgl`: "Finished in the background: …", drawn inside its turn) and
// the hub's or another thread's lines under it (Thread.tsx `SystemMessage` `.sys.act`, `AgentMessage` `.sys.sys-ag.act`)
// end on one edge, to half a pixel, in the real app against a real hub and the stand-in node (demo/run.mjs). Owner
// report: on an iPad in Dark, "00:20:40 >" over "00:20:51 >" stood 12px apart (the hub's line kept 10px between its parts
// and a 24px slot round its 14px chevron).
// - Every line's chevron, folded or open, with or without an Open or a Remove before it, ends where the activity line's
//   does.
// - A line with nothing between its fold and its chevron has its time where the activity line's is, wherever the time is
//   drawn (it is left out under 520px of pane). A line with an Open or a Remove has its time before that button: how far
//   is logged, never held to the activity line's.
// - An Open or a Remove keeps 8px clear of the chevron (on the phone 2px and the chevron's 6px), so a press meant for the
//   fold never lands on it.
// At the desktop (1440x900, a mouse), an iPad on its side (1194x834) and upright (834x1194) and a phone (390x844, and on
// its side, 844x390), each under a finger; in Dark and Light; and right to left, where the same holds at the left edge.
// The stand-in node writes every message that starts a turn as the member's (demo/seed.mjs), and runs no job of its own
// in the background, so the rows are laid in with the components' own markup (checked against their sources below):
// the background line in the thread's last turn, before its reply actions, as Thread.tsx draws it; the others after
// that turn, as the thread's own and queued rows are drawn. Each is styled by the page's own rules.
//
//   PILL_SHOTS=/tmp/act-sys node --test test/act-sys-align.test.mjs   (pictures and act-sys-align.json in that folder)

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openAppWithRoom as openApp } from "./browser.mjs";
import { inEnglish } from "./said.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const J = JSON.stringify;
const SHOTS = process.env.PILL_SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const TIMES_ASK = "Show me the times";
const lastAgent = `[...document.querySelectorAll('.th article.ag')].at(-1)`;
const said = (id) => `__pill.the().row('thread', ${J(id)})?.state !== 'running' && !__pill.the().row('thread', ${J(id)})?.turn && !!${lastAgent}?.querySelector('.txb')`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
/** Half a pixel: what two edges may differ by and still read as one. */
const EPS = 0.5;
/** What an Open or a Remove keeps clear of the chevron. */
const CLEAR = 8;

// The markup laid in, as the components draw it (checked against their sources in the first test).
const time = (cls, at) => {
  const d = new Date(at);
  const two = (n) => String(n).padStart(2, "0");
  return `<time class="ts num ${cls}" datetime="${d.toISOString()}" title="${d.toString()}">${two(d.getHours())}:${two(d.getMinutes())}:${two(d.getSeconds())}</time>`;
};
const ic = (i, cls) => `<svg class="${cls}" aria-hidden="true"><use href="#${i}"></use></svg>`;
const chev = `<span class="act-c sys-chv" aria-hidden="true">${ic("i-chev", "ic s chv")}</span>`;
const goBtn = (label, i) => `<button type="button" class="ib sys-go" aria-label="${label}" title="${label}">${ic(i, "ic s")}</button>`;
const BGL = (at) =>
  `<button type="button" class="act-b" aria-haspopup="dialog" aria-label="Finished in the background: A command, 4 min. Open its output">${ic("i-term", "ic s act-i")}<span class="act-t one">Finished in the background: A command, 4 min</span>${time("act-ts", at)}${ic("i-chev", "ic s act-c")}</button>`;
const SYS = (at, { summary = "System message", open = false, remove = false } = {}) =>
  `<h3 class="sr">${summary}</h3><div class="sys-h"><button type="button" class="fold sys-btn" aria-label="${summary}" aria-expanded="${open}">${ic("i-pulse", "ic s act-i")}<span class="sys-sum">${summary}</span><span class="sys-at">${time("sys-ts", at)}</span></button>${remove ? goBtn("Remove from queue", "i-x") : ""}${chev}</div>${open ? '<div class="sys-body"><p>Scheduled wake fired: check CI and post the receipts.</p></div>' : ""}`;
const AGENT = (at, { open = false } = {}) =>
  `<h3 class="sr">Agent message</h3><div class="sys-h"><button type="button" class="fold sys-btn" aria-label="Agent message" aria-expanded="false">${ic("i-users", "ic s act-i")}<span class="sys-who">${open ? "Reviewer" : "Agent"}</span>${open ? '<span class="sys-tag">Agent</span>' : ""}<span class="sys-pv">The build is green; the screenshots are attached.</span><span class="sys-at">${time("sys-ts", at)}</span></button>${open ? goBtn("Open Reviewer", "i-go") : ""}${chev}</div>`;

/**
 * The background line in the thread's last turn (before its reply actions, as Thread.tsx draws its blocks), then after
 * that turn: the hub's line folded, another thread's without and with its Open, a queued hub line with its Remove, and
 * the hub's line opened. Each named by `data-align-row`.
 */
const addRows = (now) => `(() => {
  const a = ${lastAgent};
  if (!a) return false;
  document.querySelectorAll('.th [data-align-row]').forEach((e) => e.remove());
  const make = (name, cls, html, data = {}) => { const e = document.createElement('div'); e.className = cls; e.dataset.alignRow = name; for (const [k, v] of Object.entries(data)) e.setAttribute(k, v); e.innerHTML = html; return e; };
  const bgl = make('bgl', 'act bgl', ${J(BGL(now - 11_000))}, { 'data-state': 'done' });
  const actions = a.querySelector(':scope > .ag-tl');
  actions ? a.insertBefore(bgl, actions) : a.append(bgl);
  a.after(
    make('sys', 'sys act', ${J(SYS(now))}),
    make('ag', 'sys sys-ag act', ${J(AGENT(now + 4_000))}),
    make('ag-open', 'sys sys-ag act', ${J(AGENT(now + 6_000, { open: true }))}),
    make('queued', 'sys act', ${J(SYS(now + 8_000, { summary: "Queued system message", remove: true }))}, { 'data-q': 'qy-align', 'data-q-wait': '' }),
    make('expanded', 'sys act', ${J(SYS(now + 9_000, { summary: "Scheduled wake fired", open: true }))}, { 'data-open': '' }),
  );
  return true;
})()`;

/** Each row's time, chevron glyph, chevron slot and Open/Remove, as drawn; and the frame it is drawn in. */
const measure = `(() => {
  const r = (e) => { if (!e) return null; const b = e.getBoundingClientRect(); return { left: b.left, right: b.right, top: b.top, bottom: b.bottom, width: b.width }; };
  const shown = (e) => !!e && getComputedStyle(e).display !== 'none' && e.getBoundingClientRect().width > 0;
  const rows = {};
  for (const row of document.querySelectorAll('.th [data-align-row]')) {
    const ts = row.querySelector('.act-ts, .sys-ts');
    rows[row.dataset.alignRow] = {
      row: r(row),
      inTurn: !!row.parentElement?.matches('article.ag'),
      ts: shown(ts) ? r(ts) : null,
      chv: r(row.querySelector('.act-c:not(.sys-chv), .sys-chv > .chv')),
      slot: r(row.querySelector('.sys-chv')),
      go: r(row.querySelector(':scope > .sys-h > .sys-go')),
      gap: getComputedStyle(row.querySelector('.act-b, .sys-h')).columnGap,
    };
  }
  return { phone: !!document.querySelector('.app.phn'), coarse: matchMedia('(pointer: coarse)').matches, rtl: getComputedStyle(document.querySelector('.th .msgs')).direction === 'rtl', pane: Math.round(document.querySelector('.th .msgs').getBoundingClientRect().width), rows };
})()`;

/** Rows with nothing between the fold and the chevron (their time is held to the background line's), and with. */
const PLAIN = ["sys", "ag", "expanded"];
const WITH_GO = ["ag-open", "queued"];
const round = (n) => (n === null ? null : Math.round(n * 100) / 100);

/** Each line against the background line, at the inline end: its chevron, its time, and its Open/Remove's clearance. */
function deltas(m) {
  const end = (b) => (m.rtl ? b.left : b.right);
  const d = (a, b) => (a && b ? round(Math.abs(end(a) - end(b))) : null);
  const bgl = m.rows.bgl;
  const out = {};
  for (const name of [...PLAIN, ...WITH_GO]) {
    const x = m.rows[name];
    out[name] = { chv: d(bgl.chv, x.chv), ts: x.ts ? d(bgl.ts, x.ts) : null, slot: round(x.slot?.width ?? null) };
    // From the button's end to the chevron slot's start, along the line.
    if (x.go && x.slot) out[name].clear = round(m.rtl ? x.go.left - x.slot.right : x.slot.left - x.go.right);
  }
  return out;
}

function aligned(m, what) {
  const x = deltas(m);
  assert.equal(m.rows.bgl.inTurn, true, `${what}: the background line is drawn in its turn`);
  for (const name of [...PLAIN, ...WITH_GO]) {
    assert.ok(x[name].chv !== null && x[name].chv <= EPS, `${what}: ${name}'s chevron ${x[name].chv}px off the background line's: ${J(m.rows[name])}`);
    assert.ok(Math.abs(x[name].slot - 14) <= EPS, `${what}: ${name}'s chevron slot is ${x[name].slot}px`);
  }
  // The hub's line leaves its time out under 520px of pane (thread-unified.css); where it shows, it lines up.
  if (m.pane > 540) for (const name of PLAIN) assert.ok(m.rows[name].ts, `${what}: a ${m.pane}px pane shows ${name}'s time`);
  for (const name of PLAIN) if (m.rows[name].ts) assert.ok(x[name].ts !== null && x[name].ts <= EPS, `${what}: ${name}'s time ${x[name].ts}px off the background line's: ${J(m.rows[name])}`);
  for (const name of WITH_GO) {
    assert.ok(m.rows[name].go, `${what}: ${name} draws its button`);
    assert.ok(x[name].clear >= CLEAR - EPS, `${what}: ${name}'s button is ${x[name].clear}px from the chevron, under ${CLEAR}px`);
  }
  return x;
}

async function openThread(app, mode) {
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col')`, 30_000);
}

async function thread(app) {
  const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Activity rows", harness: "claude-code" }).answer`);
  assert.equal(made.ok, true, J(made));
  const id = made.output.row.id;
  await app.until(`!!__pill.the().row('thread', ${J(id)})`);
  await go(app, id);
  const sent = await app.run(`__pill.the().send("thread.send", { thread: ${J(id)}, text: ${J(TIMES_ASK)} }).answer`);
  assert.equal(sent.ok, true, J(sent));
  await app.until(said(id), 30_000);
  return id;
}

async function go(app, id) {
  await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } }, { replace: true })`);
  await app.until(`!!document.querySelector('#th-title')`, 15_000);
}

/** The rows laid in and on screen (the background line at the top of the view where they do not all fit), settled. */
async function lay(app) {
  await app.until(addRows(Date.now() - 60_000), 10_000);
  await app.run(`(() => { const s = document.querySelector('.th [data-align-row="bgl"]'), e = document.querySelector('.th [data-align-row="expanded"]'); const h = e.getBoundingClientRect().bottom - s.getBoundingClientRect().top; (h < innerHeight * 0.6 ? e : s).scrollIntoView({ block: h < innerHeight * 0.6 ? 'center' : 'start' }); })()`);
  await sleep(400);
}

/** A close picture of the rows at 1x, for the measured numbers to be read against. */
async function crop(app, name) {
  if (!SHOTS) return;
  const box = await app.run(`(() => { const rs = [...document.querySelectorAll('.th [data-align-row]')].map((e) => e.getBoundingClientRect()); return { left: Math.min(...rs.map((r) => r.left)), right: Math.max(...rs.map((r) => r.right)), top: Math.min(...rs.map((r) => r.top)), bottom: Math.max(...rs.map((r) => r.bottom)) }; })()`);
  const view = await app.run(`({ w: innerWidth, h: innerHeight })`);
  const x = Math.max(0, Math.floor(box.left - 24)), y = Math.max(0, Math.floor(box.top - 24));
  const width = Math.min(view.w, Math.ceil(box.right + 24)) - x, height = Math.min(view.h, Math.ceil(box.bottom + 24)) - y;
  if (width < 8 || height < 8) return;
  const g = await app.send("Page.captureScreenshot", { format: "png", clip: { x, y, width, height, scale: 1 / app.scale } });
  writeFileSync(`${SHOTS}/${name}-rows.png`, Buffer.from(g.data, "base64"));
}

test("the laid-in rows are the components' own markup", async () => {
  const bg = readFileSync(resolve(HERE, "../src/thread/BackgroundLine.tsx"), "utf8");
  assert.match(bg, /<div class="act bgl"/);
  assert.match(bg, /<button type="button" class="act-b" aria-haspopup="dialog"/);
  assert.match(bg, /<Ic i=\{bad\(\) \? "i-fault" : "i-term"\} class=\{bad\(\) \? "ic s act-i bad" : "ic s act-i"\} \/>\s*<span class="act-t one">\{words\(\)\}<\/span>\s*<Stamp at=\{props\.block\.at\} class="act-ts" \/>\s*<Ic i="i-chev" class="ic s act-c" \/>/);
  const th = readFileSync(resolve(HERE, "../src/thread/Thread.tsx"), "utf8");
  // The background line is one of its turn's blocks, drawn in the turn's <article>, its reply actions after them.
  const turn = th.slice(th.indexOf('<article class="ag"'), th.indexOf("</article>", th.indexOf('<article class="ag"')));
  assert.match(turn, /<BackgroundLine block=/);
  assert.ok(turn.indexOf("<BackgroundLine") < turn.indexOf("<ReplyActions"), "the reply actions after the turn's blocks");
  assert.match((await inEnglish("thread"))(readFileSync(resolve(HERE, "../src/thread/MessageActions.tsx"), "utf8")), /<div class="ag-tl" role="group" aria-label="Reply actions">/);
  const fn = (name) => {
    const at = th.indexOf(`function ${name}(`);
    return th.slice(at, th.indexOf("\n}\n", at));
  };
  for (const [name, cls] of [
    ["SystemMessage", "sys act"],
    ["AgentMessage", "sys sys-ag act"],
  ]) {
    const body = fn(name);
    assert.ok(body.includes(`<div class="${cls}"`), name);
    assert.match(body, /data-q=\{props\.queued \? props\.turn\.key : undefined\} data-q-wait=\{props\.waiting \? "" : undefined\} data-open=\{props\.open && opens\(\) \? "" : undefined\}/, name);
    assert.match(body, /<div class="sys-h">/, name);
    assert.match(body, /<button type="button" class="fold sys-btn"/, name);
    assert.match(body, /<span class="sys-at" id=\{`\$\{body\(\)\}-at`\}>\s*<Stamp at=\{props\.turn\.at\} class="sys-ts" \/>\s*<\/span>\s*<\/button>/, name);
    assert.match(body, /<RemoveQueued onRemove=\{props\.onRemove\}(?: all=\{batch\(\)\?\.messages\})? \/>\s*(?:\{\/\*[\s\S]*?\*\/\}\s*)?<Show when=\{opens\(\)\}>\s*<span class="act-c sys-chv" aria-hidden="true" onClick=\{\(\) => props\.onToggle\(\)\}>\s*<Ic i="i-chev" class="ic s chv" \/>\s*<\/span>\s*<\/Show>\s*<\/div>/, name);
    assert.match(body, /<div class="sys-body" id=\{body\(\)\}>/, name);
  }
  // The Open (another thread's line) and the Remove (a queued line): the same quiet button, before the chevron.
  assert.match(fn("AgentMessage"), /<button\s+type="button"\s+class="ib sys-go"\s+aria-label=\{go\(\)\}[\s\S]*?<Ic i="i-go" class="ic s" \/>\s*<\/button>\s*<\/Show>\s*<RemoveQueued/);
  assert.match(fn("RemoveQueued"), /<button\s+type="button"\s+class="ib sys-go"\s+aria-label=\{said\(\)\}\s+title=\{said\(\)\}[\s\S]*?<Ic i="i-x" class="ic s" \/>/);
  assert.match((await inEnglish("thread"))(fn("RemoveQueued")), /const said = \(\) => \(props\.all \? [^\n]* : "Remove from queue"\);/);
});

const FRAMES = [
  { name: "desktop", width: 1440, height: 900, finger: false, phone: false },
  { name: "ipad-landscape", width: 1194, height: 834, finger: true, phone: false },
  { name: "ipad-portrait", width: 834, height: 1194, finger: true, phone: false },
  { name: "phone", width: 390, height: 844, finger: true, phone: true },
  { name: "phone-landscape", width: 844, height: 390, finger: true, phone: true },
];
const report = {};

for (const f of FRAMES) {
  test(`${f.name} (${f.width}x${f.height}${f.finger ? ", a finger" : ""}): every hub's and agent's line ends where the background line does, in Dark, Light and right to left`, async (t) => {
    const app = await openApp({ width: f.width, height: f.height, hover: !f.finger, signal: t.signal });
    const out = (report[f.name] = {});
    try {
      if (f.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await openThread(app, "ink");
      const id = await thread(app);
      for (const [mode, look] of [
        ["ink", "dark"],
        ["paper", "light"],
        ["paper", "rtl"],
      ]) {
        if (look === "light") {
          await openThread(app, "paper");
          await go(app, id);
          await app.until(`!!${lastAgent}?.querySelector('.txb')`, 20_000);
        }
        if (look === "rtl") await app.run(`document.documentElement.setAttribute('dir', 'rtl')`);
        await lay(app);
        const m = await app.run(measure);
        // Never the desktop's layout measured on a finger's or a phone's frame.
        assert.equal(m.coarse, f.finger, `${f.name} ${look}: (pointer: coarse) is ${m.coarse}`);
        assert.equal(m.phone, f.phone, `${f.name} ${look}: the phone's frame is ${m.phone ? "" : "not "}drawn`);
        assert.equal(m.rtl, look === "rtl", `${f.name} ${look}: the thread reads ${m.rtl ? "right to left" : "left to right"}`);
        out[look] = { pane: m.pane, phone: m.phone, coarse: m.coarse, gapBgl: m.rows.bgl.gap, gapSys: m.rows.sys.gap, rows: deltas(m) };
        console.log(`${f.name}-${look}: ${J(out[look])}`);
        if (SHOTS) await app.shot(`${SHOTS}/${f.name}-${look}.png`);
        await crop(app, `${f.name}-${look}`);
        aligned(m, `${f.name} ${look}`);
      }
    } finally {
      if (SHOTS) writeFileSync(`${SHOTS}/act-sys-align.json`, J(report, null, 2));
      await app.close();
    }
  });
}
