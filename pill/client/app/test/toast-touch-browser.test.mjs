// The toasts' buttons under a finger and under a mouse, measured on a real page (itm_01MA8G43E5ZGR3DGVTWNEQW405).
//
// 1. Every toast button (an action, ×, Details, a batch row's links, Copy, Clear all) on a finger (the phone 390x844,
//    the iPad upright 834x1194 and on its side 1194x834) takes a press 44px tall and 44px across: the centre and the
//    points 21px from it on each side land on the button itself, nothing else (the floor layout-lint probes), so two
//    neighbours' presses never meet. The buttons themselves stay as small as on the desktop (owner, 15 Dec 2026: "mobile
//    buttons are way too big"; waves/active #12974): a 28px action, a 24px ×, the press an invisible area around each.
// 2. Under a mouse (the desktop, 1440x900) nothing grows: no invisible area, the 28px action, the 24px ×, the 26px
//    Details, 8px between footer buttons and 6px between an inline action and ×.
// 3. An ask open on screen: every toast that goes (an answer's with its actions, a refused answer's fault and a few words
//    with none) stays top right, 14px from the top and 16px in, never dropped down over the ask's words (the owner's
//    report, 23 Dec 2026, on an iPad on its side), and still as the ask scrolls under it: at 1440, 1280 and 1024 under a
//    mouse, on an iPad on its side and upright (14px under its status bar) and the phone under a finger. On the phone it
//    keeps the top, one with an action under the bar, so Back and the stepper take their taps. What it does not cover
//    takes its press, and its own buttons keep a finger's 44px.
//    Quick review, answered at its own pace: the toast each answer leaves stands clear of Previous, Next, Snooze and Exit
//    (the stepper's Previous and Next on an ask opened from the list), each pressed with it up, at 1440 and on an iPad on
//    its side; the phone's Snooze and Exit too. An iPad's Back is the sidebar's (`.sh-back`), the only one on screen
//    (#38479). On an iPad upright (834) there is room for Previous, and Next's centre in Quick review; it says so. On
//    the phone the title and its actions are the bar and the stepper stands under it with where the ask came from, so an
//    answer's toast stands over the stepper for its few seconds, and it says so: Back takes its press.
// 4. Notice Focus on the phone (390x844): a toast with no action ("Sent to thread") keeps the phone's top, over the bar
//    (Back, the title, Open thread) as on every page, and never drops onto the two lines under it: where the notice came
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
  { key: "inline", t: { id: "tt-inline", text: "Dismissed “Ship the toast deck”", icon: "i-ask", duration: LONG, actions: [{ label: "Undo", undo: true }] } },
  { key: "compact", t: { id: "tt-compact", text: "Thread ID copied", icon: "i-copy", tone: "ok", duration: LONG } },
  {
    key: "multi",
    t: {
      id: "tt-multi",
      text: "Approved “Deploy the release”",
      subtitle: "Release in Pill",
      icon: "i-ask",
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
      icon: "i-ask",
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
  ["answered", { id: "tt-answered", text: "Chose “Approve and merge”", subtitle: "Release in Pill", icon: "i-ask", duration: LONG, actions: [{ label: "Open thread", primary: true, phoneLabel: "Thread" }, { label: "View", quiet: true }] }],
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
            const heads = [...v.querySelectorAll('.akv-bk, .akv-x, .akv-t, .akv-sp, .akv-acts .akd-more, .akv-acts .cpi, .akv-acts .ask-src')].filter((e) => e.getClientRects().length).map((e) => {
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
          // The rest of the head takes its press; on the phone, an answer's toast leaves Back its own. Opened by its address,
          // this ask has no stepper: one opened from the list has it on the line under the bar, under that toast (below).
          assert.ok(at.heads.some((h) => /akd-more/.test(h.cls)), `${tag}: More drawn: ${J(at.heads)}`);
          for (const h of at.heads.filter((x) => !meets(at.card, x))) assert.ok(h.hit, `${tag} ${key}: ${h.cls} (${h.label}) takes a tap with the toast up: ${J(h)}`);
          // What it may stand over for its few seconds: the ask's own head, and on the phone Back under a toast with no
          // action. Anything else covered is a regression (Quick review's bar and the stepper: the tests below).
          const under = at.heads.filter((x) => meets(at.card, x) && !/\b(akv-t|cpi|ask-src|akd-more)\b/.test(x.cls));
          assert.deepEqual(under.map((h) => h.cls).filter((c) => !(phone && !t.actions && /akv-bk/.test(c))), [], `${tag} ${key}: only the ask's own head under the toast: ${J({ card: at.card, under })}`);
          if (phone && t.actions) {
            const nav = at.heads.filter((h) => /\bakv-(bk|sp)\b/.test(h.cls));
            assert.ok(nav.some((h) => /akv-bk/.test(h.cls)), `${tag}: Back drawn: ${J(at.heads)}`);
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

/**
 * Where Quick review and the stepper are pressed under an answer's toast. `clear`: whether all their controls are;
 * `stepperUnder`: the stepper alone is not (a phone's, on the line under its bar).
 * `leave`: the way out of an ask opened from the list: Close beside the Inbox's list, the sidebar's Back on an iPad, the
 * phone's own Back. Quick review has no list beside it (`App.tsx`, `inboxSplit`): off the phone, the sidebar's Back.
 */
const QUEUE_VIEWS = [
  { name: "desktop", width: 1440, height: 900, clear: true, leave: "akv-x" },
  { name: "ipad-landscape", width: 1194, height: 834, touch: true, safe: 24, clear: true, leave: "sh-back" },
  { name: "ipad-portrait", width: 834, height: 1194, touch: true, safe: 24, clear: false, leave: "sh-back" },
  { name: "phone", width: 390, height: 844, touch: true, clear: true, leave: "akv-bk", stepperUnder: true },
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
 * own. `outs`: every Back or Close on screen but the sidebar's own beside a Close, so two Backs never pass for one.
 */
const ROW = `(() => { ${R}
  const card = document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-card');
  const v = [...document.querySelectorAll('.main.akv[data-ask]')].find((e) => e.getClientRects().length > 0);
  const at = {};
  const own = [...(v?.querySelectorAll(".akv-bk, .akv-x") ?? [])].filter((e) => e.getClientRects().length);
  const side = [...document.querySelectorAll(".app.r27 > .sh > .sh-back")].filter((e) => e.getClientRects().length);
  const outs = [...own, ...(own.some((e) => e.classList.contains("akv-x")) ? [] : side)];
  for (const [key, el] of [["leave", outs[0]], ["prev", ".rq-prev, .akv-sp > .ib:first-child"], ["next", ".rq-next, .akv-sp > .ib:last-child"], ["snooze", ".rq-snz"], ["exit", ".rq-exit"]]) {
    const e = typeof el === "string" ? v?.querySelector(el) : el; if (!e || !e.getClientRects().length) continue;
    const r = R(e), x = r.left + r.w / 2, y = r.top + r.h / 2, hit = document.elementFromPoint(x, y);
    at[key] = { ...r, x, y, hit: !!hit && e.contains(hit), off: e.disabled };
  }
  return { ask: v?.dataset.ask ?? null, card: card ? R(card) : null, at, outs: outs.map((e) => String(e.className)), pane: v ? R(v).w : null };
})()`;
/** The toast an answer leaves, held up past its seven seconds, so each press below is made with it there. */
const HOLD_TOAST = raise({ id: "asks-undo", text: "Approved “Send the Q4 ledger”", subtitle: "Release train in Larkspur", icon: "i-ask", duration: LONG, actions: [{ label: "Open thread", primary: true, phoneLabel: "Thread" }, { label: "View", quiet: true }, { label: "Undo", undo: true }] });

for (const { name, width, height, touch = false, safe = 0, clear, leave, stepperUnder = false } of QUEUE_VIEWS) {
  test(`${name} ${width}x${height}${touch ? " (a finger)" : ""}, Ink and Paper: an answer's toast ${stepperUnder ? "leaves Quick review's controls and Back their presses, the stepper under it" : clear ? "leaves Quick review's controls and the stepper their presses" : "leaves Back and Previous their presses, Quick review's end under it"}`, { timeout: 300_000 }, async (t) => {
    const app = await openApp({ width, height, hover: !touch, scale: 1, signal: t.signal });
    try {
      if (touch) await finger(app, width, height);
      if (safe) await app.send("Emulation.setSafeAreaInsetsOverride", { insets: { top: safe, topMax: safe, left: 0, leftMax: 0, right: 0, rightMax: 0, bottom: 20, bottomMax: 20 } });
      await ready(app);
      const phone = width <= 600;
      for (const m of ["ink", "paper"]) {
        const tag = `${name} ${m}`;
        const project = (() => { cmd(app.hub, "project.create", { name: `Queue ${tag}` }); return idOf("project", (p) => p.name === `Queue ${tag}`, app.hub); })();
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
          await app.until(`${SHOWN_ASK} !== ${J(was)} && !!${ROW}.at.leave && !!(${ROW}.at.prev || ${ROW}.at.exit) && !!${ROW}.card`, 15_000);
          await app.until(STILL, 10_000);
          await sleep(300);
        };
        /** Each control named takes its press: its centre is its own, no part of it under the toast. */
        const holds = async (where, keys, way = leave) => {
          const row = await app.run(ROW);
          console.log(`  row ${tag} ${where} ${J(row)}`);
          assert.ok(row.card, `${tag} ${where}: the toast is up`);
          assert.ok(row.outs.length === 1 && row.outs[0].split(" ").includes(way), `${tag} ${where}: one way out, .${way}: ${J(row.outs)}`);
          for (const k of keys) {
            assert.ok(row.at[k], `${tag} ${where}: ${k} drawn: ${J(row.at)}`);
            assert.ok(!meets(row.card, row.at[k]) && row.at[k].hit, `${tag} ${where}: ${k} clear of the toast: ${J({ card: row.card, [k]: row.at[k] })}`);
          }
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
        const bar = phone ? ["leave", "snooze", "exit"] : clear ? ["leave", "prev", "next", "snooze", "exit"] : ["leave", "prev"];
        for (const n of [1, 2]) {
          await answer();
          const row = await holds(`Quick review, answer ${n}`, bar, phone ? "akv-bk" : "sh-back");
          if (!clear) assert.ok(row.at.next.hit, `${tag}: Next's centre takes its press on an iPad upright: ${J(row)}`);
          if (!clear) assert.ok(meets(row.card, row.at.exit) && !row.at.exit.hit, `${tag}: Exit under the toast on an iPad upright, as said: ${J(row)}`);
        }
        await shoot(app, `toast-touch-queue-${name}-${width}-${m}`);
        if (clear) {
          await app.run(HOLD_TOAST);
          await app.until(STILL, 10_000);
          if (!phone) {
            step(`${tag}: Next, Previous, each pressed`);
            const from = await app.run(SHOWN_ASK);
            await press((await app.run(ROW)).at.next.off ? "prev" : "next");
            await app.until(`${SHOWN_ASK} !== ${J(from)}`, 10_000);
            await sleep(300);
            await press((await app.run(ROW)).at.prev.off ? "next" : "prev");
            await app.until(`!!${SHOWN_ASK} && !!${ROW}.at.exit`, 10_000);
            await sleep(300);
          }
          step(`${tag}: Snooze opens, Exit leaves`);
          await press("snooze");
          await app.until(`[...document.querySelectorAll('[role="menu"]')].some((e) => e.getClientRects().length > 0)`, 5_000);
          for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
          await app.until(`![...document.querySelectorAll('[role="menu"]')].some((e) => e.getClientRects().length > 0) && ${ROW}.at.exit?.hit`, 5_000);
          await press("exit");
          await app.until(`!document.querySelector('.main.akv[data-review-queue]')`, 10_000);
        }
        await app.run(CLEAR);
        await app.until(NONE, 5_000);

        step(`${tag}: an ask opened from the list, answered: the stepper`);
        await inbox();
        await app.run(`(document.querySelector('.main :is(.akrl, .mbi-l) > li[data-ask-id] > .ar').click(), true)`);
        await app.until(`!!document.querySelector('.main.akv .akv-sp') && !!document.querySelector('.main.akv .akb .btn.pri')`, 20_000);
        await answer();
        const row = await holds("stepper", stepperUnder ? ["leave"] : clear ? ["leave", "prev", "next"] : ["leave", "prev"]);
        if (stepperUnder) {
          for (const k of ["prev", "next"]) assert.ok(row.at[k] && meets(row.card, row.at[k]), `${tag}: ${k} under the toast on the phone, as said: ${J(row)}`);
          // It goes, and the stepper is there to press.
          await app.run(CLEAR);
          await app.until(NONE, 5_000);
          const free = await app.run(ROW);
          assert.ok(free.at.prev.hit && free.at.next.hit, `${tag}: the stepper takes its presses once the toast has gone: ${J(free)}`);
        }
        if (!clear) assert.ok(meets(row.card, row.at.next) && !row.at.next.hit, `${tag}: Next under the toast on an iPad upright, as said: ${J(row)}`);
        const from = await app.run(SHOWN_ASK);
        if (clear) {
          const to = row.at.next.off ? "prev" : "next";
          if (stepperUnder) await pressAt(app, touch, (await app.run(ROW)).at[to]);
          else await press(to);
          await app.until(`${SHOWN_ASK} !== ${J(from)}`, 10_000);
        }
        await app.run(CLEAR);
        await app.until(NONE, 5_000);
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
        const heads = [...v.querySelectorAll('.akv-bk, .akv-t, .akv-acts button, .akv-m > *, .akv-from a')].filter((e) => e.getClientRects().length).map((e) => {
          const r = R(e), hit = document.elementFromPoint(r.left + r.w / 2, r.top + r.h / 2);
          return { cls: String(e.className), label: (e.getAttribute('aria-label') || e.textContent || '').trim().slice(0, 24), ...r, hit: !!hit && e.contains(hit) };
        });
        return { card: R(card), heads };
      })()`);
      const over = at.heads.filter((h) => meets(at.card, h)).map((h) => h.label || h.cls);
      console.log(`  notice ${J({ ...at, over })}`);
      assert.ok(at.card, `${tag}: the toast drawn`);
      // The phone's top, over its bar (Back, the title, Open thread) for its few words, as on every page.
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
