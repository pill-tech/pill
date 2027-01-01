// The toasts' buttons under a finger and under a mouse, measured on a real page (itm_01MA8G43E5ZGR3DGVTWNEQW405).
//
// 1. Every toast button (an action, ×, Details, a batch row's links, Copy, Clear all) on a finger (the phone 390x844,
//    the iPad upright 834x1194 and on its side 1194x834) takes a press 44px tall and 44px across: the centre and the
//    points 21px from it on each side land on the button itself, nothing else (the floor layout-lint probes), so two
//    neighbours' presses never meet. The buttons themselves stay as small as on the desktop (owner, 15 Dec 2026: "mobile
//    buttons are way too big"; waves/active #12974): a 28px action, a 24px ×, the press an invisible area around each.
// 2. Under a mouse (the desktop, 1440x900) nothing grows: no invisible area, the 28px action, the 24px ×, the 26px
//    Details, 8px between footer buttons and 6px between an inline action and ×.
// 3. An ask open on screen: every toast that goes and is about no answer given there (one with its actions, a fault and a
//    few words with none) stays top right, 14px from the top and 16px in, never dropped down over the ask's words (the
//    owner's report, 23 Dec 2026, on an iPad on its side), and still as the ask scrolls under it: at 1440, 1280 and 1024 under a
//    mouse, on an iPad on its side and upright (14px under its status bar) and the phone under a finger. On the phone it
//    keeps the top, one with an action under the bar, so Back and the stepper take their taps. What it does not cover
//    takes its press, and its own buttons keep a finger's 44px.
//    An answer's own toast is at the next ask's foot instead (kit/toastFoot.ts), one line in the room its answer bar makes
//    at its top: at every size, in Quick review and from the list, it covers nothing of that ask (its way out, Previous,
//    Next, the count, Snooze, its title, where it came from, its keys, its actions, its options and its answers), each
//    control takes its press with it up, and the filled button stands where it does with no toast. Its Undo is there at
//    every width; what else it offers gives way as it narrows, never pressed unseen. Quick review's Close is its one way
//    out: it has no trail. Elsewhere it is the trail's nearest screen, or Close beside the list (#38479).
//    Every button of Quick review's row, and an ordinary ask's trail and stepper, stand on one line at every size.
// 4. Notice Focus on the phone (390x844): a toast with no action ("Sent to thread") keeps the phone's top, over the bar
//    (the trail, the title, Open thread) as on every page, and never drops onto the two lines under it: where the notice came
//    from, its Delivered chip and when, whose link takes its tap (Review 1, M1).
//
// Runs on a real hub and a headless Chrome (CHROME=…). PILL_SHOTS=<folder> keeps a picture of each state in Ink and
// Paper, and the same with each button's measured press drawn over it (`-hits`), for the UI Quality Gate.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (what) => console.log(`step: ${what}`);
const SHOTS = process.env.PILL_SHOTS ? resolve(process.env.PILL_SHOTS) : null;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const shoot = async (app, name) => {
  if (!SHOTS) return;
  await sleep(250);
  await app.shot(join(SHOTS, `${name}.png`));
  console.log(`shot ${name}`);
};

const VIEWS = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "ipad-landscape", width: 1194, height: 834, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];

const LONG = 600_000;
/** Each kind of toast the app raises, one at a time; `open` opens its Details. */
const VARIANTS = [
  { key: "inline", t: { id: "tt-inline", text: "Dismissed “Ship the toast deck”", icon: "i-check", duration: LONG, actions: [{ label: "Undo", undo: true }] } },
  { key: "compact", t: { id: "tt-compact", text: "Thread ID copied", icon: "i-copy", tone: "ok", duration: LONG } },
  {
    key: "multi",
    t: {
      id: "tt-multi",
      text: "Approved “Deploy the release”",
      subtitle: "Release in Pill",
      icon: "i-check",
      duration: LONG,
      actions: [
        { label: "Open thread", primary: true, phoneLabel: "Thread" },
        { label: "View", quiet: true },
        { label: "Undo", undo: true },
      ],
    },
  },
  {
    key: "fault",
    open: true,
    t: {
      id: "tt-fault",
      text: "Couldn't upload report.pdf",
      subtitle: "The machine went away before it finished.",
      tone: "fault",
      icon: "i-fault",
      duration: LONG,
      actions: [{ label: "Retry", primary: true }],
      details: { summary: "The upload stopped after 15 minutes of reading the folder.", code: "E_UPLOAD_TIMEOUT\n  at packFolder (node/upload.rs:412)" },
    },
  },
  {
    key: "batch",
    open: true,
    t: {
      id: "tt-batch",
      text: "Approved 3 asks",
      subtitle: "Deploy and 2 more",
      icon: "i-check",
      duration: LONG,
      actions: [{ label: "Undo all", undo: true }],
      details: { items: ["Deploy", "DNS", "Digest"].map((label) => ({ label, actions: [{ label: "Thread", primary: true }, { label: "View" }] })) },
    },
  },
];

/** How many buttons each state draws that take a press: every one measured, none dropped (Review 1, P2-1). */
const COUNTS = { inline: 2, compact: 1, multi: 4, fault: 4, batch: 9, fanned: 12 };

/** A toast raised in the page, every `run` a no-op (functions never cross the protocol). */
const raise = (t, open = false) =>
  `(__pill.toast({ ...${J(t)}, openDetails: ${open}, ${t.actions ? `actions: ${J(t.actions)}.map((a) => ({ ...a, run: () => {} })),` : ""}${
    t.details?.items ? `details: { ...${J(t.details)}, items: ${J(t.details.items)}.map((r) => ({ ...r, actions: r.actions.map((a) => ({ ...a, run: () => {} })) })) },` : ""
  } }), true)`;
/** Every card standing still: drawn, not entering, no transition running. */
const STILL = `(() => { const els = [...document.querySelectorAll('.u-toasts .u-toast-item:not([data-leaving])')]; return els.length > 0 && els.every((e) => !e.dataset.entering && !e.getAnimations({ subtree: true }).length); })()`;
/** Every toast taken down by its own ×, as a person does, until none is left on the page. */
const CLEAR = `(() => { for (const x of document.querySelectorAll('.u-toasts .u-toast-item:not([data-leaving]) .u-toast-x')) x.click(); return true; })()`;
const NONE = `!document.querySelector('.u-toasts .u-toast-item')`;
/** Clears the toast in an ask's bar, and says of each frame it is still seen in how far the bar's top is under its own. */
const LEAVING = `(async () => {
  const bar = [...document.querySelectorAll('.main.akv[data-ask]')].find((e) => e.getClientRects().length > 0).querySelector('.akb');
  const item = document.querySelector('.u-toasts .u-toast-item[data-dock=bar]:not([data-leaving])');
  const seen = [];
  ${CLEAR};
  while (item?.isConnected && seen.length < 600) {
    await new Promise((r) => requestAnimationFrame(r));
    const o = Number(getComputedStyle(item).opacity);
    if (item.isConnected) seen.push({ o: Math.round(o * 100) / 100, off: Math.round((bar.getBoundingClientRect().top - item.getBoundingClientRect().top) * 10) / 10 });
  }
  return seen;
})()`;

/**
 * Each toast button on the page that a person can press: its face, the press it takes measured outward from its centre
 * in half pixels (`elementFromPoint` lands on it, or on something in it), and whether the centre and the points 21px
 * left, right, above and below it are its own (the 44px floor). Only what takes no press is left out (a card behind
 * or tucked, a closed Details drawer: each inert); a drawn button whose centre is another's is kept, `covered`.
 */
const PROBE = `(() => {
  const SEL = ['.u-toast-a', '.u-toast-x', '.u-toast-det-toggle', '.u-toast-det-link', '.u-toast-details-copy'];
  const out = [];
  for (const b of document.querySelectorAll(SEL.map((s) => '.u-toasts ' + s).join(', '))) {
    const item = b.closest('.u-toast-item');
    if (b.closest('[inert]') || (item && item.dataset.leaving !== undefined)) continue;
    if (!b.getClientRects().length) continue;
    const r = b.getBoundingClientRect();
    const cx = r.left + r.width / 2, cy = r.top + r.height / 2;
    const mine = (x, y) => { const e = document.elementFromPoint(x, y); return !!e && b.contains(e); };
    const label = (b.getAttribute('aria-label') || b.textContent || '').trim().replace(/\\s+/g, ' ').slice(0, 24);
    if (!mine(cx, cy)) {
      const over = document.elementFromPoint(cx, cy);
      out.push({ sel: SEL.find((s) => b.matches(s)), label, toast: item?.dataset.toast ?? null, covered: true, by: over ? String(over.className || over.tagName) : null });
      continue;
    }
    const reach = (dx, dy) => { let n = 0; while (n < 120 && mine(cx + dx * (n + 1) * 0.5, cy + dy * (n + 1) * 0.5)) n++; return n * 0.5; };
    const l = reach(-1, 0), rt = reach(1, 0), u = reach(0, -1), d = reach(0, 1);
    const after = getComputedStyle(b, '::after').content;
    out.push({
      sel: SEL.find((s) => b.matches(s)), clear: !!b.closest('.u-toast-clear'), foot: !!b.closest('.u-toast-foot'), inline: !!b.closest('.u-toast-right'),
      label, toast: item?.dataset.toast ?? null, covered: false,
      w: Math.round(r.width * 10) / 10, h: Math.round(r.height * 10) / 10,
      hitW: l + rt + 0.5, hitH: u + d + 0.5, area: { left: cx - l, top: cy - u, right: cx + rt, bottom: cy + d },
      floor: mine(cx - 21, cy) && mine(cx + 21, cy) && mine(cx, cy - 21) && mine(cx, cy + 21),
      after: after !== 'none' && after !== 'normal',
    });
  }
  return out;
})()`;

/** The gaps the footer and the inline pair keep between their buttons (`column-gap`), in px. */
const GAPS = `(() => { const g = (s) => { const e = document.querySelector('.u-toasts .u-toast-item:not([data-leaving]) ' + s); return e ? parseFloat(getComputedStyle(e).columnGap) : null; }; return { foot: g('.u-toast-foot'), right: g('.u-toast-right') }; })()`;

/** Each button's measured press drawn over the page (a dashed box in the top layer), for the `-hits` pictures. */
const DRAW_HITS = (hits) => `(() => {
  const host = document.querySelector('.u-toasts');
  const at = host.getBoundingClientRect();
  for (const h of ${J(hits)}) {
    const d = document.createElement('div');
    d.className = 'tt-hit';
    d.style.cssText = 'position:absolute;pointer-events:none;z-index:99;box-sizing:border-box;border:1px dashed #00a3ff;background:rgba(0,163,255,.12)';
    Object.assign(d.style, { left: (h.area.left - at.left) + 'px', top: (h.area.top - at.top) + 'px', width: (h.area.right - h.area.left) + 'px', height: (h.area.bottom - h.area.top) + 'px' });
    host.appendChild(d);
  }
  return true;
})()`;
const UNDRAW = `(document.querySelectorAll('.tt-hit').forEach((d) => d.remove()), true)`;

/** Ink or Paper, as the app's own toggle sets it. */
const mode = async (app, m) => {
  await app.run(`(() => { document.documentElement.dataset.mode = ${J(m)}; document.querySelectorAll('.scr').forEach((s) => (s.dataset.mode = ${J(m)})); return true; })()`);
  await sleep(200);
};
const finger = async (app, width, height) => {
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: true });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
};
const ready = (app) => app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.app.r27')`, 30_000);

/** What a finger gets: every press 44 by 44 at least, on the button itself; the faces as small as the desktop's. */
function checkFinger(tag, hits) {
  for (const h of hits) {
    assert.equal(h.covered, false, `${tag}: ${h.label} (${h.sel}) drawn, its centre another's: ${J(h)}`);
    assert.ok(h.floor, `${tag}: ${h.label} (${h.sel}) takes a 44px press on itself: ${J(h)}`);
    assert.ok(h.hitW >= 43.5 && h.hitH >= 43.5, `${tag}: ${h.label} press ${h.hitW}x${h.hitH}: ${J(h)}`);
    if (h.sel === ".u-toast-x") assert.deepEqual([h.w, h.h], [24, 24], `${tag}: × stays 24px: ${J(h)}`);
    if (h.sel === ".u-toast-a" && !h.clear) assert.equal(h.h, 28, `${tag}: ${h.label} stays a 28px pill: ${J(h)}`);
    if (h.sel === ".u-toast-a" && h.foot) assert.ok(h.w >= 36, `${tag}: ${h.label} 36px across at least: ${J(h)}`);
  }
}
/** What a mouse gets: the compact faces, and a press no bigger than each face. */
function checkMouse(tag, hits) {
  for (const h of hits) {
    assert.equal(h.covered, false, `${tag}: ${h.label} (${h.sel}) drawn, its centre another's: ${J(h)}`);
    assert.equal(h.after, false, `${tag}: ${h.label} draws no invisible press under a mouse: ${J(h)}`);
    assert.ok(h.hitW <= h.w + 1 && h.hitH <= h.h + 1, `${tag}: ${h.label} press no bigger than its face: ${J(h)}`);
    if (h.sel === ".u-toast-x") assert.deepEqual([h.w, h.h], [24, 24], `${tag}: × 24px: ${J(h)}`);
    if (h.sel === ".u-toast-a" && !h.clear) assert.equal(h.h, 28, `${tag}: ${h.label} 28px: ${J(h)}`);
    if (h.sel === ".u-toast-det-toggle") assert.equal(h.h, 26, `${tag}: Details 26px: ${J(h)}`);
  }
}

for (const v of VIEWS) {
  test(`${v.name} ${v.width}x${v.height}${v.finger ? " (a finger)" : " (a mouse)"}, Ink and Paper: every toast button's press and face`, { timeout: 300_000 }, async (t) => {
    const app = await openApp({ width: v.width, height: v.height, hover: !v.finger, scale: 1, signal: t.signal });
    try {
      if (v.finger) await finger(app, v.width, v.height);
      await ready(app);
      await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
      await sleep(600);
      const media = await app.run(`({ coarse: matchMedia('(pointer: coarse)').matches, noHover: matchMedia('(any-hover: none)').matches, fine: matchMedia('(pointer: fine)').matches, at: document.documentElement.dataset.uAt ?? null })`);
      console.log(`  media ${J(media)}`);
      if (v.finger) assert.ok(media.coarse || media.noHover, `a finger: the page reads a coarse pointer or no hover: ${J(media)}`);
      else assert.ok(media.fine && !media.coarse, `a mouse: the page reads a fine pointer: ${J(media)}`);
      if (v.width <= 600) assert.equal(media.at, "phone");

      for (const m of ["ink", "paper"]) {
        await mode(app, m);
        const tag = `${v.name} ${m}`;
        const seen = new Set();
        for (const x of VARIANTS) {
          step(`${tag}: ${x.key}`);
          await app.run(raise(x.t, !!x.open));
          await app.until(STILL, 10_000);
          if (x.open) await app.until(`!!document.querySelector('.u-toast-item[data-toast=${J(x.t.id)}][data-open]')`, 5_000);
          await sleep(300);
          const hits = await app.run(PROBE);
          const gaps = await app.run(GAPS);
          console.log(`  ${x.key} ${J({ gaps, hits: hits.map(({ area, ...h }) => h) })}`);
          assert.equal(hits.length, COUNTS[x.key], `${tag} ${x.key}: every button that takes a press measured: ${J(hits.map((h) => h.label))}`);
          for (const h of hits) seen.add(h.sel);
          if (v.finger) {
            checkFinger(`${tag} ${x.key}`, hits);
            if (gaps.foot !== null) assert.equal(gaps.foot, 14, `${tag} ${x.key}: 14px between footer buttons`);
            if (gaps.right !== null) assert.equal(gaps.right, 12, `${tag} ${x.key}: 12px between an inline action and ×`);
          } else {
            checkMouse(`${tag} ${x.key}`, hits);
            if (gaps.foot !== null) assert.equal(gaps.foot, 8, `${tag} ${x.key}: 8px between footer buttons`);
            if (gaps.right !== null) assert.equal(gaps.right, 6, `${tag} ${x.key}: 6px between an inline action and ×`);
          }
          // The phone's crowded footer: three items take their short labels and never wrap to a second row.
          if (x.key === "multi") {
            const foot = await app.run(`(() => { const f = document.querySelector('.u-toast-item[data-toast="tt-multi"] .u-toast-foot'); const tops = [...f.querySelectorAll('.u-toast-a')].map((b) => Math.round(b.getBoundingClientRect().top)); return { crowded: f.dataset.crowded ?? null, rows: new Set(tops).size, labels: [...f.querySelectorAll('.u-toast-a')].map((b) => b.innerText.trim()) }; })()`);
            console.log(`  multi foot ${J(foot)}`);
            assert.equal(foot.rows, 1, `${tag}: the footer on one row: ${J(foot)}`);
          }
          if (x.key === "fault" || x.key === "batch") {
            await shoot(app, `toast-touch-${v.name}-${m}-${x.key}`);
            await app.run(DRAW_HITS(hits));
            await shoot(app, `toast-touch-${v.name}-${m}-${x.key}-hits`);
            await app.run(UNDRAW);
          }
          await app.run(CLEAR);
          await app.until(NONE, 5_000);
        }
        for (const s of [".u-toast-a", ".u-toast-x", ".u-toast-det-toggle", ".u-toast-det-link", ".u-toast-details-copy"]) assert.ok(seen.has(s), `${tag}: ${s} measured`);

        // The deck held open with four kinds up (Details open on the failure): each card's buttons and Clear all.
        step(`${tag}: the deck fanned out, Clear all`);
        for (const x of VARIANTS.slice(0, 4)) await app.run(raise(x.t, !!x.open));
        await app.until(`document.querySelector('.u-toast-stack')?.dataset.expanded === '1' && !!document.querySelector('.u-toast-clear .u-toast-a')`, 5_000);
        await app.until(STILL, 10_000);
        await sleep(300);
        const fanned = await app.run(PROBE);
        console.log(`  fanned ${J(fanned.map(({ area, ...h }) => h))}`);
        assert.ok(fanned.some((h) => h.clear), `${tag}: Clear all measured`);
        assert.equal(fanned.length, COUNTS.fanned, `${tag} fanned: every button that takes a press measured: ${J(fanned.map((h) => h.label))}`);
        if (v.finger) checkFinger(`${tag} fanned`, fanned);
        else checkMouse(`${tag} fanned`, fanned);
        await shoot(app, `toast-touch-${v.name}-${m}-fanned`);
        await app.run(DRAW_HITS(fanned));
        await shoot(app, `toast-touch-${v.name}-${m}-fanned-hits`);
        await app.run(UNDRAW);
        await app.run(`(document.querySelector('.u-toast-clear .u-toast-a').click(), true)`);
        await app.until(NONE, 5_000);
      }
    } finally {
      await app.close();
    }
  });
}

// ------------------------------------------------------------------ 3. top right over an open ask

const idOf = (kind, pred, hub) => rows(hub, kind).find(pred)?.id ?? null;
/** Long enough that the ask scrolls in every window here, within the 4,000 characters a context takes. */
const LEDGER = Array.from({ length: 16 }, (_, i) => `Batch ${i + 1}: the quarter's books are reconciled against the bank's statements and ready for the accountant, with every receipt matched to its payment and nothing left to chase before the filing.`).join("\n\n");
/** A project of its own with a thread that raised two plain asks. */
function seedAsks(hub, tag) {
  const name = `Toast clear ${tag}`;
  cmd(hub, "project.create", { name });
  const project = idOf("project", (p) => p.name === name, hub);
  assert.ok(project, "the project");
  const title = `Close the quarter ${tag}`;
  cmd(hub, "thread.create", { project, title, harness: "claude-code" });
  const thread = idOf("thread", (t) => t.title === title, hub);
  assert.ok(thread, "the thread");
  const raiseAsk = (t, action) => {
    cmd(hub, "ask.raise", { thread, title: t, context: LEDGER, parts: [{ kind: "approve", action, does: "Sends it on.", where: "The accountant's folder", undo: "Take it back before Friday." }] }, thread);
    const id = idOf("ask", (a) => a.title === t, hub);
    assert.ok(id, t);
    return id;
  };
  return { project, ask: raiseAsk(`Send the Q4 ledger ${tag}`, "Send the Q4 ledger"), other: raiseAsk(`File the Q4 VAT return ${tag}`, "File the Q4 VAT return") };
}
const R = `const R = (e) => { const r = e.getBoundingClientRect(); return { left: r.left, top: r.top, right: r.right, bottom: r.bottom, w: r.width, h: r.height }; };`;
const meets = (a, b) => a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;

/** The windows an ask is read in. `safe`: an iPad's status bar, as the shell's page has it (`--u-safe-t`). */
const ASK_VIEWS = [
  { name: "desktop", width: 1440, height: 900 },
  { name: "desktop", width: 1280, height: 800 },
  { name: "desktop", width: 1024, height: 768 },
  { name: "ipad-landscape", width: 1194, height: 834, touch: true, safe: 24 },
  { name: "ipad-portrait", width: 834, height: 1194, touch: true, safe: 24 },
  { name: "phone", width: 390, height: 844, touch: true },
];
/** What the app raises over an open ask: an answer's toast with its actions, and two that go with none. */
const OVER_ASK = [
  ["answered", { id: "tt-answered", text: "Chose “Approve and merge”", subtitle: "Release in Pill", icon: "i-check", duration: LONG, actions: [{ label: "Open thread", primary: true, phoneLabel: "Thread" }, { label: "View", quiet: true }] }],
  ["refused", { id: "tt-refused", text: "Couldn't send your answer: the ask was answered elsewhere", tone: "fault", icon: "i-fault", duration: LONG }],
  ["compact", { id: "tt-copied", text: "Thread ID copied", tone: "ok", icon: "i-copy", duration: LONG }],
];

for (const { name, width, height, touch = false, safe = 0 } of ASK_VIEWS) {
  test(`${name} ${width}x${height}${touch ? " (a finger)" : ""}, Ink and Paper: over an open ask every toast that goes stays top right, and still as the ask scrolls`, { timeout: 300_000 }, async (t) => {
    const app = await openApp({ width, height, hover: !touch, scale: 1, signal: t.signal });
    try {
      if (touch) await finger(app, width, height);
      if (safe) await app.send("Emulation.setSafeAreaInsetsOverride", { insets: { top: safe, topMax: safe, left: 0, leftMax: 0, right: 0, rightMax: 0, bottom: 20, bottomMax: 20 } });
      await ready(app);
      const phone = (await app.run(`document.documentElement.dataset.uAt`)) === "phone";
      assert.equal(phone, width <= 600, "the phone's own layout on the phone alone");
      for (const m of ["ink", "paper"]) {
        const tag = `${name} ${width} ${m}`;
        await mode(app, m);
        const s = seedAsks(app.hub, tag);
        step(`${tag}: the ask open`);
        await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "needs", ask: ${J(s.ask)} } })`);
        const VIEW = `document.querySelector(${J(`.main.akv[data-ask="${s.ask}"]`)})`;
        await app.until(`!!${VIEW}?.querySelector('.akv-h') && !!${VIEW}?.querySelector('.akv-acts .akd-more')`, 20_000);
        await mode(app, m);
        await sleep(400);
        for (const [key, t] of OVER_ASK) {
          step(`${tag}: ${key}`);
          await app.run(raise(t));
          await app.until(STILL, 10_000);
          await sleep(500); // any move of the stack settles
          const at = await app.run(`(() => { ${R}
            const card = document.querySelector('.u-toast-item[data-toast=${J(t.id)}]:not([data-leaving]) .u-toast-card');
            const v = ${VIEW};
            const heads = [...v.querySelectorAll('.u-cr-a, .akv-x, .akv-t, .akv-sp, .akv-acts .akd-more, .akv-acts .cpi, .akv-acts .ask-src')].filter((e) => e.getClientRects().length).map((e) => {
              const r = R(e), hit = document.elementFromPoint(r.left + r.w / 2, r.top + r.h / 2);
              return { cls: String(e.className), label: (e.getAttribute('aria-label') || e.textContent || '').trim().slice(0, 20), ...r, hit: !!hit && e.contains(hit) };
            });
            const root = getComputedStyle(document.documentElement);
            return { act: document.querySelector('.u-toast-stack')?.dataset.act ?? null, card: R(card), heads, bar: parseFloat(root.getPropertyValue('--u-bar')), headFoot: R(v.querySelector('.akv-h')).bottom, wide: innerWidth };
          })()`);
          console.log(`  ${key} ${J(at)}`);
          assert.equal(at.act, t.actions ? "1" : null, `${tag} ${key}: the stack says whether it holds an action`);
          // Where it stands: the corner, or the phone's top (under its bar with an action).
          const top = phone ? (t.actions ? 12 + at.bar + 8 : 12) : 14 + safe;
          const side = phone ? 12 : 16;
          assert.ok(Math.abs(at.card.top - top) <= 1, `${tag} ${key}: ${top}px from the top: ${J(at.card)}`);
          assert.ok(Math.abs(at.wide - at.card.right - side) <= 1, `${tag} ${key}: ${side}px in from the right: ${J(at.card)}`);
          if (phone) assert.ok(Math.abs(at.card.left - side) <= 1, `${tag} ${key}: the phone's whole width: ${J(at.card)}`);
          else assert.ok(at.card.w <= 356.5, `${tag} ${key}: a card in the corner, never a band: ${J(at.card)}`);
          assert.ok(at.card.top < at.headFoot, `${tag} ${key}: never dropped under the ask's head row (${at.headFoot}): ${J(at.card)}`);
          // The rest of the head takes its press; on the phone, an answer's toast leaves the trail its own. Opened by its address,
          // this ask has no stepper: one opened from the list has it in the bar (below).
          assert.ok(at.heads.some((h) => /akd-more/.test(h.cls)), `${tag}: More drawn: ${J(at.heads)}`);
          for (const h of at.heads.filter((x) => !meets(at.card, x))) assert.ok(h.hit, `${tag} ${key}: ${h.cls} (${h.label}) takes a tap with the toast up: ${J(h)}`);
          // What it may stand over for its few seconds: the ask's own head, and on the phone the trail under a toast with no
          // action. Anything else covered is a regression (Quick review's bar and the stepper: the tests below).
          const under = at.heads.filter((x) => meets(at.card, x) && !/\b(akv-t|cpi|ask-src|akd-more)\b/.test(x.cls));
          assert.deepEqual(under.map((h) => h.cls).filter((c) => !(phone && !t.actions && /\bu-cr-a\b/.test(c))), [], `${tag} ${key}: only the ask's own head under the toast: ${J({ card: at.card, under })}`);
          if (phone && t.actions) {
            const nav = at.heads.filter((h) => /\b(u-cr-a|akv-sp)\b/.test(h.cls));
            assert.ok(nav.some((h) => /\bu-cr-a\b/.test(h.cls)), `${tag}: the trail drawn: ${J(at.heads)}`);
            for (const h of nav) assert.ok(!meets(at.card, h) && h.hit, `${tag} ${key}: ${h.label || h.cls} clear of the toast: ${J({ card: at.card, h })}`);
          }
          const hits = await app.run(PROBE);
          assert.equal(hits.length, (t.actions?.length ?? 0) + 1, `${tag} ${key}: every button measured: ${J(hits.map((h) => h.label))}`);
          if (touch) checkFinger(`${tag} ${key}`, hits);
          else checkMouse(`${tag} ${key}`, hits);
          await shoot(app, `toast-touch-ask-${name}-${width}-${m}-${key}-top-right`);
          // Every frame as the ask scrolls away under it and back: the ask moves, the toast never does.
          const still = await app.run(`(async () => {
            const v = ${VIEW}, head = v.querySelector('.akv-h'), card = document.querySelector('.u-toast-item[data-toast=${J(t.id)}]:not([data-leaving]) .u-toast-card');
            let box = head;
            while (box && !(box.scrollHeight > box.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(box).overflowY))) box = box.parentElement;
            if (!box) return { box: null };
            const from = head.getBoundingClientRect().top, tops = [], lefts = [];
            const look = async (n) => { for (let i = 0; i < n; i++) { await new Promise((r) => requestAnimationFrame(r)); const c = card.getBoundingClientRect(); tops.push(c.top); lefts.push(c.left); } };
            for (let y = 40; y <= 400; y += 40) { box.scrollTop = y; await look(1); }
            await look(30);
            const moved = from - head.getBoundingClientRect().top;
            box.scrollTop = 0;
            await look(30);
            return { box: String(box.className).slice(0, 60), moved, tops: [Math.min(...tops), Math.max(...tops)], lefts: [Math.min(...lefts), Math.max(...lefts)], frames: tops.length };
          })()`);
          console.log(`  ${key} scrolled ${J(still)}`);
          assert.ok(still.box !== null && still.moved > 100, `${tag} ${key}: the ask scrolled under it: ${J(still)}`);
          for (const [lo, hi, at0] of [[...still.tops, at.card.top], [...still.lefts, at.card.left]]) assert.ok(Math.abs(lo - at0) <= 0.5 && Math.abs(hi - at0) <= 0.5, `${tag} ${key}: the toast holds still as the ask scrolls: ${J({ card: at.card, still })}`);
          await app.run(CLEAR);
          await app.until(NONE, 5_000);
        }
      }
    } finally {
      await app.close();
    }
  });
}

/** Quick review's controls and the stepper's, by `ROW`'s names. */
const QUEUE = ["leave", "prev", "next", "snooze"];
const STEPPER = ["leave", "prev", "next"];
/**
 * Where Quick review and the stepper are pressed with an answer's toast up. `leave`: the way out of an ask opened from the
 * list: Close beside the Inbox's list, else its trail's Inbox. Quick review's is its own Close, at every size. `acts`:
 * what the toast offers beside Close, by the room its line has.
 */
const QUEUE_VIEWS = [
  { name: "desktop", width: 1440, height: 900, leave: "akv-x", acts: ["Open thread", "View", "Undo"] },
  { name: "desktop-narrow", width: 1024, height: 768, leave: "u-cr-a", acts: ["Open thread", "View", "Undo"] },
  { name: "ipad-pro-landscape", width: 1366, height: 1024, touch: true, safe: 24, leave: "akv-x", acts: ["Open thread", "View", "Undo"] },
  { name: "ipad-landscape", width: 1194, height: 834, touch: true, safe: 24, leave: "u-cr-a", acts: ["Open thread", "View", "Undo"] },
  { name: "ipad-portrait", width: 834, height: 1194, touch: true, safe: 24, leave: "u-cr-a", acts: ["View", "Undo"] },
  { name: "phone", width: 390, height: 844, touch: true, leave: "u-cr-a", acts: ["Undo"] },
];
/** A real press at a point: a mouse's click, or a finger's tap. */
async function pressAt(app, touch, { x, y }) {
  if (touch) {
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y, id: 1 }] });
    await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    return;
  }
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
  await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", buttons: 1, clickCount: 1 });
  await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", buttons: 0, clickCount: 1 });
}
const SHOWN_ASK = `([...document.querySelectorAll('.main.akv[data-ask]')].find((e) => e.getClientRects().length > 0)?.dataset.ask ?? null)`;
/**
 * The answer's toast, every control of the ask's row and the way out of it: each one's box, and whether its centre is its
 * own. `outs`: the trail's nearest screen, a Close (Quick review's too) and any Back on screen, so two ways out never
 * pass for one. `tops`: where each button of Quick review's row starts; `line`: the trail's and the stepper's middles.
 * `covers`: what of the ask is under the toast; `pri`: the filled button's foot; `acts`: the toast's buttons that are drawn.
 */
const ROW = `(() => { ${R}
  const card = document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-card');
  const v = [...document.querySelectorAll('.main.akv[data-ask]')].find((e) => e.getClientRects().length > 0);
  const at = {};
  const outs = [...(v?.querySelectorAll(".u-cr .u-cr-it[data-parent]>.u-cr-a, .akv-x, .rq-exit") ?? []), ...document.querySelectorAll(".app.r27 > .sh [aria-label^=Back]")].filter((e) => e.getClientRects().length);
  for (const [key, el] of [["leave", outs[0]], ["prev", ".rq-prev, .akv-sp > .ib:first-child"], ["next", ".rq-next, .akv-sp > .ib:last-child"], ["snooze", ".rq-snz"]]) {
    const e = typeof el === "string" ? v?.querySelector(el) : el; if (!e || !e.getClientRects().length) continue;
    const r = R(e), x = r.left + r.w / 2, y = r.top + r.h / 2, hit = document.elementFromPoint(x, y);
    at[key] = { ...r, x, y, hit: !!hit && e.contains(hit), off: e.disabled };
  }
  const shown = (sel) => [...(v?.querySelectorAll(sel) ?? [])].filter((e) => e.getClientRects().length);
  const pos = v?.querySelector(".rq-pos");
  return { ask: v?.dataset.ask ?? null, card: card ? R(card) : null, at, outs: outs.map((e) => String(e.className)), pane: v ? R(v).w : null,
    trail: shown("nav.u-cr").length, tops: shown(".rq-bar button").map((e) => R(e).top), pos: pos ? { dir: pos.getAttribute("dir"), ...R(pos) } : null,
    line: shown("nav.u-cr, .akv-sp").map((e) => R(e).top + R(e).h / 2),
    covers: card ? shown(".u-cr, .akv-nav button, .pgh button, .rq-pos, .akv-t, .akv-m, .akv-acts > *, .rq-kh > span, .aop-o, .akb-acts > *, .akf-r").filter((e) => { const a = R(card), b = R(e); return a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom; }).map((e) => String(e.className || e.tagName).slice(0, 40)) : [],
    dock: card?.closest(".u-toast-item").dataset.dock ?? null, pri: shown(".akb .btn.pri").map((e) => R(e).bottom)[0] ?? null,
    acts: card ? [...card.querySelectorAll(".u-toast-a")].filter((e) => e.getClientRects().length).map((e) => (e.querySelector(".u-toast-a-full") ?? e.firstChild).textContent.trim()) : [] };
})()`;
/** The toast an answer leaves, held up past its seven seconds, so each press below is made with it there. */
const HOLD_TOAST = raise({ id: "asks-undo", foot: true, text: "Approved “Send the Q4 ledger”", subtitle: "Release train in Larkspur", icon: "i-check", duration: LONG, actions: [{ label: "Open thread", primary: true, phoneLabel: "Thread" }, { label: "View", quiet: true }, { label: "Undo", undo: true }] });

for (const { name, width, height, touch = false, safe = 0, leave, acts } of QUEUE_VIEWS) {
  test(`${name} ${width}x${height}${touch ? " (a finger)" : ""}, Ink and Paper: an answer's toast covers nothing of the next ask, and leaves Quick review's controls and the stepper their presses`, { timeout: 300_000 }, async (t) => {
    const app = await openApp({ width, height, hover: !touch, scale: 1, signal: t.signal });
    try {
      if (touch) await finger(app, width, height);
      if (safe) await app.send("Emulation.setSafeAreaInsetsOverride", { insets: { top: safe, topMax: safe, left: 0, leftMax: 0, right: 0, rightMax: 0, bottom: 20, bottomMax: 20 } });
      await ready(app);
      const phone = width <= 600;
      for (const m of ["ink", "paper"]) {
        const tag = `${name} ${m}`;
        // A long name: the stepper stands after the trail, so the project's name moves it nearer the toast.
        const called = `Queue ${tag}`;
        const project = (() => { cmd(app.hub, "project.create", { name: called }); return idOf("project", (p) => p.name === called, app.hub); })();
        cmd(app.hub, "thread.create", { project, title: `Books ${tag}`, harness: "claude-code" });
        const thread = idOf("thread", (t) => t.title === `Books ${tag}`, app.hub);
        assert.ok(project && thread, "the project and its thread");
        for (const what of ["ledger", "return", "payroll", "invoices", "receipts", "statement"]) cmd(app.hub, "ask.raise", { thread, title: `Send the ${what} ${tag}`, context: "Reconciled and ready for the accountant.", parts: [{ kind: "approve", action: `Send the ${what}`, does: "Sends it on.", where: "The accountant's folder", undo: "Take it back before Friday." }] }, thread);
        const inbox = async () => {
          await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
          await app.until(`document.querySelectorAll('.main :is(.akrl, .mbi-l) > li[data-ask-id]').length >= 3`, 20_000);
          await mode(app, m);
        };
        /** The open ask answered by its filled button, the next one on screen with the toast at rest. */
        const answer = async () => {
          const was = await app.run(SHOWN_ASK);
          await app.until(`__pillFocus.pressCounts(${J(`ask:${was}`)}, performance.now())`, 10_000);
          await app.run(`(document.querySelector(${J(`.main.akv[data-ask="${was}"] .akb .btn.pri`)}).click(), true)`);
          await app.until(`${SHOWN_ASK} !== ${J(was)} && !!${ROW}.at.leave && !!${ROW}.at.prev && !!${ROW}.card`, 15_000);
          await app.until(STILL, 10_000);
          await sleep(300);
        };
        /** The toast is in the answer bar, over nothing of the ask, and each control named takes its press. */
        const holds = async (where, keys, way = leave) => {
          const row = await app.run(ROW);
          console.log(`  row ${tag} ${where} ${J(row)}`);
          assert.ok(row.card, `${tag} ${where}: the toast is up`);
          assert.ok(row.outs.length === 1 && row.outs[0].split(" ").includes(way), `${tag} ${where}: one way out, .${way}: ${J(row.outs)}`);
          for (const k of keys) {
            assert.ok(row.at[k], `${tag} ${where}: ${k} drawn: ${J(row.at)}`);
            assert.ok(!meets(row.card, row.at[k]) && row.at[k].hit, `${tag} ${where}: ${k} clear of the toast: ${J({ card: row.card, [k]: row.at[k] })}`);
          }
          assert.equal(row.dock, "bar", `${tag} ${where}: in the answer bar: ${J(row)}`);
          assert.deepEqual(row.covers, [], `${tag} ${where}: nothing of the ask under it: ${J(row)}`);
          assert.deepEqual(row.acts, acts, `${tag} ${where}: what it offers here: ${J(row)}`);
          return row;
        };
        const press = async (key) => {
          const row = await app.run(ROW);
          assert.ok(row.card && row.at[key]?.hit && !row.at[key].off, `${tag}: ${key} pressed with the toast up: ${J(row)}`);
          await pressAt(app, touch, row.at[key]);
        };

        step(`${tag}: Quick review, two answered one after the other`);
        await inbox();
        await app.run(`(document.querySelector(${J(phone ? ".mbi-rq" : ".main.akn .rq-go")}).click(), true)`);
        await app.until(`!!document.querySelector('.main.akv[data-review-queue] .akb .btn.pri')`, 20_000);
        await mode(app, m);
        for (const n of [1, 2]) {
          await answer();
          const row = await holds(`Quick review, answer ${n}`, QUEUE, "rq-exit");
          assert.equal(row.trail, 0, `${tag}: no trail in Quick review: ${J(row)}`);
          assert.equal(row.tops.length, 4, `${tag}: Close, Previous, Next and Snooze, on the phone too: ${J(row)}`);
          assert.ok(Math.max(...row.tops) - Math.min(...row.tops) <= 0.5, `${tag}: every button on one line: ${J(row)}`);
          const across = [row.at.leave, row.at.prev, row.at.next, row.pos, row.at.snooze];
          for (const [i, e] of across.entries()) if (i) assert.ok(e.left >= across[i - 1].right - 0.5, `${tag}: Close, Previous, Next, the count, Snooze, in that order: ${J(row)}`);
          assert.equal(row.pos.dir, "ltr", `${tag}: the count reads left to right in every language`);
          if (touch) for (const k of QUEUE) assert.ok(row.at[k].w >= 44 && row.at[k].h >= 44, `${tag}: ${k} is a finger's 44px: ${J(row.at[k])}`);
        }
        await shoot(app, `toast-touch-queue-${name}-${width}-${m}`);
        await app.run(HOLD_TOAST);
        await app.until(STILL, 10_000);
        const hits = await app.run(PROBE);
        assert.equal(hits.length, acts.length + 1, `${tag}: every button of the line measured: ${J(hits.map((h) => h.label))}`);
        if (touch) checkFinger(`${tag} in the bar`, hits);
        else checkMouse(`${tag} in the bar`, hits);
        step(`${tag}: Next, Previous, each pressed`);
        const at0 = await app.run(SHOWN_ASK);
        await press((await app.run(ROW)).at.next.off ? "prev" : "next");
        await app.until(`${SHOWN_ASK} !== ${J(at0)}`, 10_000);
        await sleep(300);
        await press((await app.run(ROW)).at.prev.off ? "next" : "prev");
        await app.until(`${SHOWN_ASK} === ${J(at0)} && !!${ROW}.at.leave`, 10_000);
        await sleep(300);
        step(`${tag}: Snooze opens`);
        await press("snooze");
        await app.until(`[...document.querySelectorAll('[role="menu"]')].some((e) => e.getClientRects().length > 0)`, 5_000);
        for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
        await app.until(`![...document.querySelectorAll('[role="menu"]')].some((e) => e.getClientRects().length > 0) && ${ROW}.at.leave?.hit`, 5_000);
        step(`${tag}: Close leaves`);
        await press("leave");
        await app.until(`!document.querySelector('.main.akv[data-review-queue]')`, 10_000);
        await app.run(CLEAR);
        await app.until(NONE, 5_000);

        step(`${tag}: an ask opened from the list, answered: the stepper`);
        await inbox();
        await app.run(`(document.querySelector('.main :is(.akrl, .mbi-l) > li[data-ask-id] > .ar').click(), true)`);
        await app.until(`!!document.querySelector('.main.akv .akv-sp') && !!document.querySelector('.main.akv .akb .btn.pri')`, 20_000);
        await answer();
        const row = await holds("stepper", STEPPER);
        if (leave === "u-cr-a") assert.ok(row.line.length === 2 && Math.abs(row.line[0] - row.line[1]) <= 1, `${tag}: the trail and the stepper on one line: ${J(row)}`);
        const from = await app.run(SHOWN_ASK);
        await press(row.at.next.off ? "prev" : "next");
        await app.until(`${SHOWN_ASK} !== ${J(from)}`, 10_000);
        await app.run(HOLD_TOAST);
        await app.until(STILL, 10_000);
        const up = await app.run(ROW);
        const left = await app.run(LEAVING);
        assert.ok(left.some((f) => f.o < 1), `${tag}: the line fades: ${J(left)}`);
        assert.deepEqual(left.filter((f) => f.o > 0.05 && f.off > 0), [], `${tag}: the bar is under the line for as long as it is seen: ${J(left)}`);
        await app.until(NONE, 5_000);
        await sleep(400); // the bar gives its room back
        const gone = await app.run(ROW);
        assert.ok(Math.abs(up.pri - gone.pri) <= 0.5, `${tag}: the filled button stands where it does with no toast: ${J({ up: up.pri, gone: gone.pri })}`);
        assert.equal(await app.run(`!!document.querySelector('[data-said]')`), false, `${tag}: no room is left in the bar`);
      }
    } finally {
      await app.close();
    }
  });
}

// ------------------------------------------------------------------ 4. Notice Focus on the phone

test("390x844 (a finger), Ink and Paper: Notice Focus with a toast that has no action keeps the phone's top, clear of where it came from", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 390, height: 844, hover: false, scale: 1, signal: t.signal });
  try {
    await finger(app, 390, 844);
    await ready(app);
    for (const m of ["ink", "paper"]) {
      const tag = `390 ${m}`;
      await mode(app, m);
      const name = `Notice toast ${tag}`;
      cmd(app.hub, "project.create", { name });
      const project = idOf("project", (p) => p.name === name, app.hub);
      assert.ok(project, "the project");
      const title = `Ship the board pack ${tag}`;
      cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
      const thread = idOf("thread", (t) => t.title === title, app.hub);
      assert.ok(thread, "the thread");
      const key = `nt-${m}`;
      const text = `The board pack workbook is ready ${tag}`;
      const posted = cmd(app.hub, "notice.post", { project, thread, text, key }, thread);
      // The row the command made, as asks-v2-focus reads it; else the notice by its key or its words.
      const made = posted?.result?.output?.row?.id ?? posted?.output?.row?.id ?? posted?.result?.row?.id ?? posted?.row?.id ?? null;
      const notice = made ?? idOf("notice", (n) => n.key === key || n.text === text || JSON.stringify(n).includes(text), app.hub);
      assert.ok(notice, `the notice: ${JSON.stringify(posted).slice(0, 400)}`);
      step(`${tag}: Notice Focus open`);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", notice: ${J(notice)} } })`);
      const VIEW = `document.querySelector(${J(`.main.akv.akn-focus[data-notice="${notice}"]`)})`;
      await app.until(`!!${VIEW}?.querySelector('article.akv-a .akv-h')`, 20_000);
      await mode(app, m);
      await sleep(400);
      step(`${tag}: "Sent to thread", a toast with no action`);
      await app.run(`(__pill.toast({ id: "tt-sent", text: "Sent to thread", icon: "i-check", tone: "ok", duration: ${LONG} }), true)`);
      await app.until(STILL, 10_000);
      await sleep(500);
      const at = await app.run(`(() => { ${R}
        const card = document.querySelector('.u-toast-item[data-toast="tt-sent"]:not([data-leaving]) .u-toast-card');
        const v = ${VIEW};
        const heads = [...v.querySelectorAll('.u-cr-a, .akv-t, .akv-acts button, .akv-m > *, .akv-from a')].filter((e) => e.getClientRects().length).map((e) => {
          const r = R(e), hit = document.elementFromPoint(r.left + r.w / 2, r.top + r.h / 2);
          return { cls: String(e.className), label: (e.getAttribute('aria-label') || e.textContent || '').trim().slice(0, 24), ...r, hit: !!hit && e.contains(hit) };
        });
        return { card: R(card), heads };
      })()`);
      const over = at.heads.filter((h) => meets(at.card, h)).map((h) => h.label || h.cls);
      console.log(`  notice ${J({ ...at, over })}`);
      assert.ok(at.card, `${tag}: the toast drawn`);
      // The phone's top, over its bar (the trail, the title, Open thread) for its few words, as on every page.
      assert.ok(at.card.top < 40, `${tag}: the toast at the phone's top: ${J(at)}`);
      // The two lines under the bar stay wholly clear, and each takes a tap at its centre.
      const lines = at.heads.filter((x) => /akv-from|akv-fact|ask-from-l/.test(x.cls));
      // One of words alone: no Delivered chip among them.
      assert.ok(!at.heads.some((x) => /akn-chip/.test(x.cls)), `${tag}: it delivers nothing: ${J(at.heads)}`);
      for (const c of ["akv-from", "akv-fact", "ask-from-l"]) assert.ok(lines.some((h) => h.cls.includes(c)), `${tag}: ${c} measured: ${J(at.heads)}`);
      for (const h of lines) {
        // The thread's link reaches 12px past its words for a finger: its words are what must stay in sight.
        const seen = /ask-from-l/.test(h.cls) ? { ...h, top: h.top + 12, bottom: h.bottom - 12 } : h;
        assert.ok(!meets(at.card, seen), `${tag}: the toast over ${h.label || h.cls}: ${J({ card: at.card, h })}`);
        assert.ok(h.hit, `${tag}: ${h.label || h.cls} takes a tap with the toast up: ${J(h)}`);
      }
      await shoot(app, `toast-touch-notice-390-${m}-sent`);
      await app.run(CLEAR);
      await app.until(NONE, 5_000);
    }
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------ 5. swiped up on every screen, every pointer

// A toast swiped up goes on every screen and with every pointer the screen has (itm_01MAESRC2W0KKSCG05QFDC3GS5): a
// mouse on the desktop, a finger and a pen on the iPad upright and on its side, a finger on the phone. A drag down never
// takes it down, nor does a drag that starts on its Details' words, which scroll under a finger instead.
const SWIPES = [
  { name: "desktop", width: 1440, height: 900, finger: false, pointers: ["mouse"] },
  { name: "tablet", width: 834, height: 1194, finger: true, pointers: ["touch", "pen"] },
  { name: "ipad-landscape", width: 1194, height: 834, finger: true, pointers: ["touch", "pen"] },
  { name: "phone", width: 390, height: 844, finger: true, pointers: ["touch"] },
];
const CODE = Array.from({ length: 24 }, (_, i) => `  at frame${i} (node/upload.rs:${400 + i})`).join("\n");
const SWIPE_FAULT = { id: "tt-swipe-fault", text: "Couldn't upload report.pdf", subtitle: "The machine went away.", tone: "fault", icon: "i-fault", duration: LONG, details: { code: `E_UPLOAD_TIMEOUT\n${CODE}` } };
const SWIPE_PLAIN = { id: "tt-swipe", text: "Dismissed “Ship the toast deck”", icon: "i-ask", duration: LONG };
const centre = (sel) => `(() => { const e = document.querySelector(${J(sel)}); if (!e) return null; const r = e.getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + Math.min(r.height / 2, 12)) }; })()`;

/** A drag from `from` by `dy` (and a little `dx`), in steps, with a real pointer of `kind`, through the browser's own input. */
async function drag(app, kind, from, dy, dx = 2, pause = 16) {
  const steps = 8;
  const at = (i) => ({ x: from.x + Math.round((dx * i) / steps), y: from.y + Math.round((dy * i) / steps) });
  if (kind === "touch") {
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ ...from, id: 1 }] });
    for (let i = 1; i <= steps; i++) {
      await app.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ ...at(i), id: 1 }] });
      if (pause) await sleep(pause);
    }
    await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    return;
  }
  const base = { button: "left", pointerType: kind, clickCount: 1 };
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...from, pointerType: kind });
  await app.send("Input.dispatchMouseEvent", { type: "mousePressed", ...from, ...base, buttons: 1 });
  for (let i = 1; i <= steps; i++) {
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at(i), ...base, buttons: 1 });
    if (pause) await sleep(pause);
  }
  await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", ...at(steps), ...base, buttons: 0 });
}

for (const v of SWIPES) {
  test(`${v.name} ${v.width}x${v.height} (${v.pointers.join(", ")}): a toast swiped up goes, down stays, its Details' words scroll`, { timeout: 300_000 }, async (t) => {
    const app = await openApp({ width: v.width, height: v.height, hover: !v.finger, scale: 1, signal: t.signal });
    try {
      if (v.finger) await finger(app, v.width, v.height);
      await ready(app);
      await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
      await sleep(600);
      await app.run(`(window.__pt = [], document.addEventListener('pointerdown', (e) => window.__pt.push(e.pointerType), true), true)`);
      await app.run(raise(SWIPE_PLAIN));
      await app.until(STILL, 10_000);
      const ta = await app.run(`getComputedStyle(document.querySelector('.u-toast-item[data-toast="tt-swipe"]')).touchAction`);
      assert.equal(ta, "none", `${v.name}: the card takes every touch, never the page's scroll`);
      await app.run(CLEAR);
      await app.until(NONE, 5_000);
      for (const kind of v.pointers) {
        const tag = `${v.name} ${kind}`;
        for (const m of ["ink", "paper"]) {
          await mode(app, m);
          step(`${tag} ${m}: down stays`);
          await app.run(raise(SWIPE_PLAIN));
          await app.until(STILL, 10_000);
          await drag(app, kind, await app.run(centre('.u-toast-item[data-toast="tt-swipe"] .u-toast-body')), 90);
          await sleep(500);
          assert.ok(await app.run(`!!document.querySelector('.u-toast-item[data-toast="tt-swipe"]:not([data-leaving])')`), `${tag}: a drag down never takes it down`);
          await shoot(app, `toast-swipe-${v.name}-${kind}-${m}-rest`);
          step(`${tag} ${m}: up goes`);
          await app.run(`(window.__pt = [], true)`);
          // Up as far as the screen's top allows (the card sits near it), quickly: past 42px, or a flick.
          const from = await app.run(centre('.u-toast-item[data-toast="tt-swipe"] .u-toast-body'));
          console.log(`  ${tag} ${m} from ${J(from)}`);
          await drag(app, kind, from, -Math.max(24, Math.min(90, from.y - 1)), 2, 0);
          await app.until(NONE, 5_000).catch(() => {});
          const pts = await app.run(`window.__pt`);
          assert.ok(pts.includes(kind), `${tag}: pressed with a ${kind}: ${J(pts)}`);
          assert.ok(await app.run(NONE), `${tag}: swiped up, it goes`);
        }
      }
      // The Details' words: a drag on them is theirs (they scroll under a finger), never the card's.
      step(`${v.name}: Details' words`);
      await app.run(raise(SWIPE_FAULT, true));
      await app.until(STILL, 10_000);
      await app.until(`!!document.querySelector('.u-toast-item[data-toast="tt-swipe-fault"][data-open] .u-toast-details-code')`, 5_000);
      await sleep(300);
      const code = '.u-toast-item[data-toast="tt-swipe-fault"] .u-toast-details-code';
      const before = await app.run(`(() => { const e = document.querySelector(${J(code)}); return { ta: getComputedStyle(e).touchAction, top: e.scrollTop, over: e.scrollHeight > e.clientHeight }; })()`);
      assert.equal(before.ta, "pan-y", `${v.name}: the words scroll under a finger`);
      assert.ok(before.over, `${v.name}: the words overflow their box`);
      await drag(app, v.pointers[0], await app.run(centre(code)), -60, 0);
      await sleep(500);
      const after = await app.run(`(() => { const e = document.querySelector(${J(code)}); return { top: e.scrollTop, up: !!document.querySelector('.u-toast-item[data-toast="tt-swipe-fault"]:not([data-leaving])') }; })()`);
      console.log(`  details ${J({ before, after })}`);
      assert.ok(after.up, `${v.name}: a drag on the Details' words leaves the toast up`);
      if (v.finger) assert.ok(after.top > before.top, `${v.name}: the words scrolled under the finger: ${J({ before, after })}`);
      await shoot(app, `toast-swipe-${v.name}-details`);
      await app.run(CLEAR);
      await app.until(NONE, 5_000);
    } finally {
      await app.close();
    }
  });
}
