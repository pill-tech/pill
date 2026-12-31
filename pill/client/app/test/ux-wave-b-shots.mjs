// Pictures and measures for UI/UX Audit Wave B (#32919), for the UI Quality Gate's look by eye: the Inbox (no count in
// its heading, flat groups), Settings > Places, Memory and General (Appearance as `?mode=` opened it, the sidebar's
// fault counts), Usage, the Assistant's Approved, a routine's page, the New project sheet, the onboarding preview,
// and a workspace with no thread yet (Home's Getting started; the phone's compact one under Home's list). At the
// desktop (1440x900 and 1024x768, a mouse), a tablet (834x1194, a finger) and a phone (390x844, a finger), each in Ink
// (Dark) and Paper (Light). Every measure is said (`facts.json`); one that misses is said again at the end and the run
// exits 1. Not a test of the suite.
// CHROME=… node test/ux-wave-b-shots.mjs <folder>   (SHOTS_FMT=webp or jpeg for a small pack a job's output carries home)

import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";
import { TEAM } from "./np-team.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const out = resolve(process.argv[2] ?? "shots");
mkdirSync(out, { recursive: true });
const FMT = ["webp", "jpeg"].includes(process.env.SHOTS_FMT) ? process.env.SHOTS_FMT : "png";
const Q = Math.min(100, Math.max(1, Number(process.env.SHOTS_Q) || 72));
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["laptop", 1024, 768, false],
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
async function shoot(app, name) {
  await wait(500);
  // SHOTS_SCALE (0.25-1): a smaller picture of the whole viewport, for a pack small enough to read back in a job's output.
  const scale = Math.min(1, Math.max(0.25, Number(process.env.SHOTS_SCALE) || 1));
  const vp = scale < 1 ? await app.run(`({ w: innerWidth, h: innerHeight })`) : null;
  const { data } = await app.send("Page.captureScreenshot", { format: FMT, ...(FMT !== "png" ? { quality: Q } : {}), captureBeyondViewport: false, ...(vp ? { clip: { x: 0, y: 0, width: vp.w, height: vp.h, scale } } : {}) });
  const bytes = Buffer.from(data, "base64");
  writeFileSync(join(out, `${name}.${FMT}`), bytes);
  shots.push({ name: `${name}.${FMT}`, bytes: bytes.length, sha256: createHash("sha256").update(bytes).digest("hex") });
  console.log(`shot ${name}.${FMT} ${bytes.length} B`);
}
async function attempt(name, fn) {
  try {
    await fn();
  } catch (e) {
    misses.push(`${name}: did not draw (${String(e.message).slice(0, 300)})`);
    console.log(`MISS ${name}: did not draw: ${String(e.message).slice(0, 300)}`);
  }
}
const go = (app, place) => app.run(`__pill.go(${J(place)})`);
const settings = (area, path) => ({ project: null, screen: { kind: "settings-page", area, ...(path ? { path } : {}) } });

/** Sideways overflow of the document, and of shown elements outside a scroller. */
const SIDEWAYS = `(() => {
  const vw = document.documentElement.clientWidth;
  const doc = Math.max(document.documentElement.scrollWidth, document.body.scrollWidth) - vw;
  return { doc };
})()`;
/** Whether any visible element on screen is a legacy panel (.sec) or legacy table inside the main pane. */
const LEGACY = (scope) => `(() => [...document.querySelectorAll(${J(`${scope} .sec, ${scope} table.us-table, ${scope} table.ptb`)})].filter((e) => e.getClientRects().length).map((e) => e.tagName.toLowerCase() + '.' + [...e.classList].join('.')))()`;
/** Literal mid-dots in what the main pane shows. */
const MIDDOTS = (scope) => `(() => { const m = document.querySelector(${J(scope)}); return m ? (m.innerText.match(/·/g) || []).length : -1; })()`;

async function prepare(app, width, height, finger) {
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
  if (finger) {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
  }
}
async function load(app, mode) {
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);
  await wait(600);
}

// ---------- the seeded workspace: every touched screen ----------
for (const [view, width, height, finger] of VIEWS) {
  // On any release track, a hub with no Appearance area: UX-37(2) reads General's own row.
  const app = await withHubEnv({ PILL_HUB_FEATURES: "-appearance_customization" }, () => openApp({ width, height, hover: !finger, scale: 1 }));
  try {
    await prepare(app, width, height, finger);
    const routine = rows(app.hub, "routine").find((r) => r.does?.to?.kind === "same_thread" && r.scope?.kind === "project");
    for (const mode of ["ink", "paper"]) {
      const tag = (s) => `${s}-${view}-${mode === "ink" ? "dark" : "light"}`;
      await load(app, mode);

      await attempt(tag("inbox"), async () => {
        const at = tag("inbox");
        await go(app, { project: null, screen: { kind: "needs" } });
        await app.until(`!!document.querySelector('.main.akn, .mbi-l, .main .mbi')`, 15_000);
        await wait(500);
        if (view !== "phone") {
          const h1 = await app.run(`document.querySelector('.main.akn h1.tt')?.textContent.trim()`);
          hold(at, "UX-05: the heading is \"Inbox\" alone", h1 === "Inbox", h1);
          hold(at, "UX-06: no legacy panel in the Inbox", (await app.run(LEGACY(".main.akn"))).length === 0, await app.run(LEGACY(".main.akn")));
        }
        const side = await app.run(`(() => { const r = [...document.querySelectorAll('.col .row, .col button')].find((b) => /^Inbox/.test(b.textContent.trim())); return r ? r.textContent.trim() : null; })()`);
        hold(at, "UX-05: the sidebar's Inbox row (count only when above 0)", side === null || !/Inbox\s*0$/.test(side), side);
        hold(at, "no sideways overflow", (await app.run(SIDEWAYS)).doc <= 0, await app.run(SIDEWAYS));
        await shoot(app, at);
      });

      await attempt(tag("places"), async () => {
        const at = tag("places");
        await go(app, settings("places"));
        await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 15_000);
        await wait(500);
        hold(at, "UX-06: no legacy table on Places", (await app.run(LEGACY(".us-page"))).length === 0, await app.run(LEGACY(".us-page")));
        hold(at, "UX-24: no mid-dot on Places", (await app.run(MIDDOTS(".us-page"))) === 0, await app.run(MIDDOTS(".us-page")));
        const cut = await app.run(`[...document.querySelectorAll('.us-page [data-node] .one, .us-page [data-node] .u-row-n')].filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => e.textContent)`);
        hold(at, "UX-06: machine names never cut", cut.length === 0, cut);
        hold(at, "no sideways overflow", (await app.run(SIDEWAYS)).doc <= 0, await app.run(SIDEWAYS));
        await shoot(app, at);
        const node = rows(app.hub, "node")[0];
        if (node) {
          await go(app, settings("places", [node.id]));
          await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 15_000);
          await wait(500);
          const text = await app.run(`document.querySelector('.us-page')?.innerText ?? ''`);
          hold(tag("places-machine"), "UX-24: no \"Not said\", no \"Keep idle, minutes\", no box-node host", !/Not said|Keep idle, minutes|box-node-/.test(text), text.slice(0, 400));
          await shoot(app, tag("places-machine"));
        }
      });

      await attempt(tag("memory"), async () => {
        const at = tag("memory");
        await go(app, settings("memory"));
        await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 15_000);
        await wait(600);
        const text = await app.run(`document.querySelector('.us-page')?.innerText ?? ''`);
        hold(at, "UX-25: no raw model id in the auto subtitle", !/Auto uses claude-/.test(text), text.slice(0, 300));
        hold(at, "UX-25: \"Looking\" is never a disabled button", (await app.run(`[...document.querySelectorAll('.us-page button[disabled]')].filter((b) => /Looking/.test(b.textContent)).length`)) === 0, null);
        await shoot(app, at);
      });

      await attempt(tag("usage"), async () => {
        const at = tag("usage");
        await go(app, { project: null, screen: { kind: "usage" } });
        await app.until(`!!document.querySelector('.main h1, .main .u-bar')`, 15_000);
        await wait(800);
        await shoot(app, at);
      });

      await attempt(tag("settings-general"), async () => {
        const at = tag("settings-general");
        await go(app, settings("general"));
        await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 15_000);
        await wait(500);
        const shown = await app.run(`(() => { const li = [...document.querySelectorAll('.us-page li, .us-page .u-row')].find((l) => /Appearance/.test(l.textContent)); return li ? (li.querySelector('select')?.selectedOptions?.[0]?.textContent ?? li.textContent).trim() : null; })()`);
        hold(at, `UX-37(2): Appearance says the mode it was opened in (${mode})`, !!shown && new RegExp(mode === "ink" ? "Ink|Dark" : "Paper|Light").test(shown), shown);
        await shoot(app, at);
      });

      await attempt(tag("assistant-approved"), async () => {
        const at = tag("assistant-approved");
        await go(app, { project: null, screen: { kind: "assistant", tab: "approved" } });
        await app.until(`!!document.querySelector('.main')`, 15_000);
        await wait(800);
        // The middle list: one row named You (its channels joined on it); the detail pane says them once more at most.
        const yous = await app.run(`[...document.querySelectorAll('.main li > button.ait .anm')].filter((n) => n.textContent.trim() === 'You').length`);
        hold(at, "UX-15: one You row in the list", yous === 1, yous);
        const owners = await app.run(`[...document.querySelectorAll('.main li > button.ait')].filter((b) => /Owner/.test(b.textContent)).length`);
        hold(at, "UX-15: Owner said on one row", owners <= 1, owners);
        const yourChannels = await app.run(`[...document.querySelectorAll('.main h2, .main h3')].filter((h) => /^Your channels$/.test(h.textContent.trim())).length`);
        hold(at, "UX-15: no second \"Your channels\" section", yourChannels === 0, yourChannels);
        await shoot(app, at);
      });

      if (routine)
        await attempt(tag("routine"), async () => {
          const at = tag("routine");
          await go(app, { project: routine.scope.project, screen: { kind: "runs", id: routine.id } });
          await app.until(`!!document.querySelector('.main') && /context/.test(document.querySelector('.main').innerText)`, 15_000);
          await wait(500);
          // "at" and the word before it on one line: their own boxes' tops, read from the label's text.
          const orphan = await app.run(`(() => { const out = []; const walk = document.createTreeWalker(document.querySelector('.main'), NodeFilter.SHOW_TEXT); for (let t = walk.nextNode(); t; t = walk.nextNode()) { const m = /(context)\\s+(at)\\s*$/.exec(t.data); if (!m) continue; const top = (from, len) => { const r = document.createRange(); r.setStart(t, from); r.setEnd(t, from + len); const rs = [...r.getClientRects()]; return rs.length ? Math.round(rs.at(-1).top) : null; }; const ci = m.index, ai = m.index + m[0].lastIndexOf('at'); out.push({ text: t.data.trim(), context: top(ci, 7), at: top(ai, 2) }); } return out; })()`);
          hold(at, "UX-34: \"at\" stays on its word's line", orphan.length > 0 && orphan.every((o) => o.context === o.at), orphan);
          await shoot(app, at);
        });

      await attempt(tag("new-project"), async () => {
        const at = tag("new-project");
        await go(app, { project: null, screen: { kind: "none" } });
        await wait(300);
        await app.run(`(document.querySelector('.rail button.npr') ?? [...document.querySelectorAll('button')].find((b) => b.getAttribute('aria-label') === 'New project'))?.click()`);
        await app.until(`${TEAM} && document.querySelectorAll('.np-sh .np-role').length === 2`, 15_000);
        await wait(1200);
        const gap = await app.run(`(() => { const f = document.querySelector('.np-sh .np-form'), foot = document.querySelector('.np-sh .u-sheet-f'); if (!f || !foot) return null; return Math.round(foot.getBoundingClientRect().top - [...f.querySelectorAll('.np-role')].reduce((m, r) => Math.max(m, r.getBoundingClientRect().bottom), 0)); })()`);
        hold(at, "UX-41: the roles' floor stands clear of the foot (>= 16px)", gap !== null && gap >= 16, gap);
        if (view === "phone") {
          // HM-10: the phone's sheet holds the name, what it covers and both roles without its body scrolling.
          const body = await app.run(`(() => { const b = document.querySelector('.np-sh .u-sheet-b'); return b ? { sh: b.scrollHeight, ch: b.clientHeight } : null; })()`);
          hold(at, "HM-10: the phone's sheet body does not scroll", !!body && body.sh <= body.ch + 1, body);
        }
        await shoot(app, at);
        await app.run(`document.querySelector('.np-sh .u-sheet-x')?.click()`);
        await wait(300);
      });

      if (view === "desktop" || view === "laptop")
        await attempt(tag("onboarding-preview"), async () => {
          const at = tag("onboarding-preview");
          await go(app, { project: null, screen: { kind: "onboarding", step: "how", beat: 1 } });
          await app.until(`!!document.querySelector('.onb-sb')`, 15_000);
          await wait(800);
          const rowsShown = await app.run(`[...document.querySelectorAll('.onb-sb')].map((s) => s.innerText)`);
          hold(at, "UX-33: no Memory row in the preview's Home", rowsShown.every((t) => !/\bMemory\b/.test(t)), rowsShown);
          await shoot(app, at);
          await go(app, { project: null, screen: { kind: "none" } });
        });
    }
  } finally {
    await app.close();
  }
}

// ---------- a workspace with no thread yet: Home's Getting started ----------
// A short phone too (375x667): the compact steps stay above the dock.
for (const [view, width, height, finger] of [...VIEWS, ["phone-short", 375, 667, true]]) {
  const app = await openApp({ width, height, hover: !finger, scale: 1, bare: true });
  try {
    await prepare(app, width, height, finger);
    for (const mode of ["ink", "paper"]) {
      const at = `home-empty-${view}-${mode === "ink" ? "dark" : "light"}`;
      await load(app, mode);
      await attempt(at, async () => {
        await go(app, { project: null, screen: { kind: "none" } });
        await app.until(`!!document.querySelector('section.gs')`, 20_000);
        await wait(600);
        const gs = await app.run(`(() => { const s = document.querySelector('section.gs'); const r = s.getBoundingClientRect(); return { cls: s.className, sec: s.classList.contains('sec'), bg: getComputedStyle(s).backgroundColor, top: Math.round(r.top), bottom: Math.round(r.bottom), left: Math.round(r.left), width: Math.round(r.width), vw: document.documentElement.clientWidth, vh: innerHeight }; })()`);
        hold(at, "UX-06: Getting started lies flat (no .sec)", !gs.sec, gs);
        // A done step's name and its value never run together: the value starts at least 8 past the name's words.
        const done = await app.run(`[...document.querySelectorAll('section.gs .gr.dn')].map((r) => { const k = r.querySelector('.gk'), v = r.querySelector('.gv'); if (!k || !v) return null; const kr = document.createRange(); kr.selectNodeContents(k); return { k: k.textContent, gap: Math.round(v.getBoundingClientRect().left - kr.getBoundingClientRect().right), v: Math.round(v.getBoundingClientRect().left) }; }).filter(Boolean)`);
        hold(at, "UX-27: a done step's name and value stand apart (>= 8px)", done.every((d) => d.gap >= 8), done);
        hold(at, "UX-27: every done step's value starts on one edge (the shared label column)", done.length < 2 || Math.max(...done.map((d) => d.v)) - Math.min(...done.map((d) => d.v)) <= 1, done);
        if (view.startsWith("phone")) {
          const dock = await app.run(`(() => { const d = document.querySelector('.u-dock'); return d && d.getClientRects().length ? Math.round(d.getBoundingClientRect().top) : null; })()`);
          hold(at, "UX-27: the phone shows the compact Getting started on screen, above the dock", gs.cls.includes("gs-phn") && gs.top >= 0 && gs.bottom <= (dock ?? gs.vh), { ...gs, dock });
          hold(at, "UX-27: the phone's steps span the screen's whole width", gs.left <= 0 && gs.width >= gs.vw - 1, gs);
        }
        hold(at, "no sideways overflow", (await app.run(SIDEWAYS)).doc <= 0, await app.run(SIDEWAYS));
        await shoot(app, at);
      });
    }
  } finally {
    await app.close();
  }
}

writeFileSync(join(out, "facts.json"), J({ facts, misses, shots }, null, 2));
console.log(`\n${shots.length} shots, ${facts.length} measures, ${misses.length} missed`);
for (const m of misses) console.log(`MISS ${m}`);
process.exit(misses.length ? 1 : 0);
