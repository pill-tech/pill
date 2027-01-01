#!/usr/bin/env node
// Review queue (Wave N11, waves/active #38361) screenshots for the Step 3 visual audit and the owner's sign-off: every
// surface the session draws, Desktop 1440x900 (a mouse), Tablet 834x1194 and 1194x834 (a finger), Phone 390x844 (a
// finger), each in Ink (dark) and Paper (light). Each shot is checked as it is taken: no error on the console, nothing
// wider than the window, the bar's marks 8px clear of its edges, no mid-dot, and on a finger the keys' hints and the options'
// 1 to 9 hidden with every control of the bar 44px or more; on the desktop both shown. Exits 1 on any failed check.
//
//   node test/review-queue-shots.mjs [--out /tmp/review-queue-shots]
//
// Writes NNN-<surface>-<frame>-<theme>.png and manifest.json (each shot's checks) into --out.

import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { openApp, saidSince } from "./browser.mjs";
import { cmd, hubRead, registerKept, rows, uploadKept } from "./deliverables-seed.mjs";

const argv = process.argv.slice(2);
const arg = (flag, fallback) => (argv.includes(flag) ? argv[argv.indexOf(flag) + 1] : fallback);
const OUT = arg("--out", "/tmp/review-queue-shots");
mkdirSync(OUT, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;
const made = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;

const FRAMES = [
  { name: "desktop", width: 1440, height: 900, finger: false, phone: false },
  { name: "tablet-portrait", width: 834, height: 1194, finger: true, phone: false },
  { name: "tablet-landscape", width: 1194, height: 834, finger: true, phone: false },
  { name: "phone", width: 390, height: 844, finger: true, phone: true },
];
const MODES = [
  ["ink", "dark"],
  ["paper", "light"],
];

const app = await openApp({ width: 1440, height: 900, hover: true });
await app.listen();
const base = `http://127.0.0.1:${app.port}/`;
const manifest = { shots: [], failures: [] };
let touched = false;
let since = () => app.said;

const KEYS = {
  Enter: { key: "Enter", code: "Enter", text: "\r", windowsVirtualKeyCode: 13 },
  Escape: { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 },
  ArrowRight: { key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 },
  s: { key: "s", code: "KeyS", text: "s", windowsVirtualKeyCode: 83 },
  1: { key: "1", code: "Digit1", text: "1", windowsVirtualKeyCode: 49 },
};
const press = async (name) => {
  const k = KEYS[name];
  await app.run(`(document.activeElement?.blur?.(), true)`);
  await app.send("Input.dispatchKeyEvent", { type: k.text ? "keyDown" : "rawKeyDown", ...k });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k.key, code: k.code, windowsVirtualKeyCode: k.windowsVirtualKeyCode });
};
const SHOWN = `(() => { const m = [...document.querySelectorAll('.main.akv[data-ask]')].find((e) => e.getClientRects().length > 0); return m ? m.dataset.ask : null; })()`;
const settled = (id) => app.until(`__pillFocus.pressCounts(${J(`ask:${id}`)}, performance.now())`, 10_000);
const frames2 = () => app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);

/** A project of its own for each frame and theme: its threads, a notice, and the asks the queue walks. */
function world(tag) {
  const project = made(cmd(app.hub, "project.create", { name: `Launch ${tag}` }));
  const thread = made(cmd(app.hub, "thread.create", { project, title: "Launch prep" }));
  const solo = made(cmd(app.hub, "thread.create", { project, title: "Venue booking" }));
  cmd(app.hub, "notice.post", { project, thread, text: "The venue shortlist is ready", key: `rq-${tag}` }, thread);
  return { project, thread, solo };
}
function raiseChoice(thread, title, question) {
  cmd(
    app.hub,
    "ask.raise",
    {
      title,
      context: "The launch needs a day before the press goes out.",
      parts: [{ id: "day", kind: "choice", question, options: [{ id: "fri", label: "Friday", consequence: "Before the weekend, with the press embargo lifting at 9:00." }, { id: "mon", label: "Monday", consequence: "A quieter start, one more review pass." }, { id: "tue", label: "Tuesday", consequence: "After the partner demo." }], recommended: "fri" }],
    },
    thread,
  );
  return rows(app.hub, "ask").find((a) => a.title === title && a.state === "open" && a.thread === thread)?.id;
}
function raiseSecret(thread, tag) {
  const title = "Add the release signing token";
  cmd(app.hub, "ask.raise", { thread, title, context: "The release pipeline signs the build with it.", parts: [{ id: "s", kind: "secret", name: `RELEASE_TOKEN_${tag.replace(/\W/g, "_").toUpperCase()}`, what: "A token to sign the release with", service: "GitHub" }] }, thread);
  return rows(app.hub, "ask").find((a) => a.title === title && a.state === "open" && a.thread === thread)?.id;
}
/** An approval pinning a file the thread has changed since: its answer is Compare first. */
function raisePinned(project, thread) {
  const bytes = Buffer.from("# Launch note\n\n- Ships Friday at 10:00\n- Three new screens, one fix\n", "utf8");
  const deliverable = registerKept(app.hub, { project, thread, name: "Launch note.md", mime: "text/markdown", bytes });
  const d = hubRead(app.hub, "deliverables.get", { deliverable });
  const head = d?.head?.id ?? d?.deliverable?.head_revision ?? null;
  const title = "Sign off the launch note";
  cmd(app.hub, "ask.raise", { title, context: "The note goes out with the build.", parts: [{ id: "ok", kind: "approve", action: "Publish the launch note", does: "Posts it to the changelog.", where: "pill.dev", undo: "Unpublish it." }] }, thread);
  const ask = rows(app.hub, "ask").find((a) => a.title === title && a.state === "open" && a.thread === thread)?.id;
  cmd(app.hub, "deliverable.pin", { ask, deliverables: [{ deliverable, revision: head }] });
  const next = Buffer.from("# Launch note\n\n- Ships Monday at 10:00\n- Three new screens, one fix\n", "utf8");
  const att = uploadKept(app.hub, "Launch note.md", "text/markdown", next);
  cmd(app.hub, "deliverable.commit_revision", { deliverable, content_ref: { kind: "attachment", attachment: att }, sha256: createHash("sha256").update(next).digest("hex"), byte_size: next.length, summary: "Monday now", expect_head: head }, thread);
  return ask;
}

async function frame(f, mode) {
  if (touched && !f.finger) {
    await app.renew();
    touched = false;
  }
  await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: f.finger });
  if (f.finger && !touched) {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    touched = true;
  }
  await app.send("Page.navigate", { url: `${base}?mode=${mode}` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);
  await sleep(600);
}

/** What each shot is checked for, read from the page as shot. */
const FACTS = (f) => `(() => {
  const vw = innerWidth, vh = innerHeight;
  const vis = (e) => !!e && getComputedStyle(e).display !== 'none' && e.getClientRects().length > 0;
  const words = [...document.querySelectorAll('.rq-bar, .rq-kh, .rq-done, .rq-go, .mbi-rq')].filter(vis).map((e) => e.textContent).join(' ');
  const bar = document.querySelector('.main.akv[data-review-queue] .rq-bar');
  const controls = bar ? [...bar.querySelectorAll('button')].filter(vis).map((b) => { const r = b.getBoundingClientRect(); return { c: b.className, w: Math.round(r.width), h: Math.round(r.height), ...(({ left, right }) => ({ l: Math.round(left), r: Math.round(right) }))((b.querySelector('svg') ?? b).getBoundingClientRect()) }; }) : [];
  const kh = document.querySelector('.main.akv[data-review-queue] > .akv-nav > .akv-end > .rq-kh');
  const cap = document.querySelector('.main.akv[data-review-queue] .akq[data-rq-opt-target] fieldset.aop label.aop-o');
  const done = document.querySelector('.rq-done');
  const dr = done && vis(done) ? done.getBoundingClientRect() : null;
  const go = [...document.querySelectorAll('.rq-go, .mbi-rq')].find(vis);
  return {
    pointer: matchMedia('(pointer: coarse)').matches ? 'coarse' : 'fine',
    overflow: document.documentElement.scrollWidth > vw + 1,
    middot: words.includes('\\u00b7'),
    words: words.replace(/\\s+/g, ' ').trim().slice(0, 300),
    controls,
    keys: vis(kh),
    cap: cap ? getComputedStyle(cap, '::after').content : null,
    done: dr ? { l: Math.round(dr.left), r: Math.round(dr.right), w: vw } : null,
    go: go ? Math.round(go.getBoundingClientRect().height) : null,
    vw,
  };
})()`;

let n = 0;
async function shot(surface, f, theme, expect = {}) {
  await frames2();
  await sleep(450);
  const file = `${String(++n).padStart(3, "0")}-${surface}-${f.name}-${theme}.png`;
  await app.shot(join(OUT, file));
  const facts = await app.run(FACTS(f));
  const errors = since().filter((s) => s.level === "error" && !s.text.startsWith("[network]")).map((s) => s.text.slice(0, 300));
  since = saidSince(app.said);
  const fails = [];
  if (errors.length) fails.push(`console errors: ${J(errors)}`);
  if (facts.overflow) fails.push("wider than the window");
  if (facts.middot) fails.push("a mid-dot");
  // (By its mark: a finger's 44px around it may reach the edge.)
  for (const c of facts.controls) {
    if (c.l < 8 || c.r > facts.vw - 8) fails.push(`bar control ${c.c} under 8px from the edge (${c.l}..${c.r})`);
    if (f.finger && (c.w < 44 || c.h < 44)) fails.push(`bar control ${c.c} ${c.w}x${c.h} under 44px on a finger`);
  }
  if (facts.done && (facts.done.l < 8 || facts.done.r > facts.done.w - 8)) fails.push(`Quick review complete under 8px from the edge`);
  if (facts.go !== null && facts.go < (f.finger ? 44 : 32)) fails.push(`Quick review button ${facts.go}px tall`);
  if (expect.queue) {
    if (!facts.controls.length) fails.push("no bar");
    if (f.finger && facts.keys) fails.push("key hints shown on a finger");
    if (f.finger && facts.cap && facts.cap !== "none") fails.push(`option keycaps on a finger (${facts.cap})`);
    if (!f.finger && expect.keys && !facts.keys) fails.push("no key hints on the desktop");
    if (!f.finger && expect.caps && (!facts.cap || facts.cap === "none")) fails.push("no option keycaps on the desktop");
  }
  if (expect.words) for (const w of expect.words) if (!facts.words.includes(w)) fails.push(`missing "${w}"`);
  manifest.shots.push({ file, surface, frame: f.name, viewport: `${f.width}x${f.height}`, theme, pointer: facts.pointer, words: facts.words, fails });
  for (const x of fails) manifest.failures.push(`${file}: ${x}`);
  console.log(`shot: ${file}${fails.length ? `  FAIL ${fails.join("; ")}` : ""}`);
}

const startQueue = async (f) => {
  const go = f.phone ? ".mbi-rq" : ".main.akn .rq-go";
  await app.until(`!!document.querySelector(${J(go)})`, 20_000);
  await app.run(`document.querySelector(${J(go)}).click()`);
  await app.until(`!!document.querySelector('.main.akv[data-review-queue] .akv-a')`, 20_000);
};
const inbox = async (project) => {
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
  await app.until(`!!document.querySelector('.main.akn')`, 20_000);
  await sleep(500);
};

for (const f of FRAMES) {
  for (const [mode, theme] of MODES) {
    const tag = `${f.name} ${theme}`;
    try {
      await frame(f, mode);
      // 1. The Inbox with the way in, and the queue's asks: two choices, a pinned file changed since, a secret.
      const w = world(tag);
      const secret = raiseSecret(w.thread, tag);
      const pinned = f.finger ? null : raisePinned(w.project, w.thread);
      raiseChoice(w.thread, "Pick the press day", "Which day does the press release go out?");
      const first = raiseChoice(w.thread, "Pick the release day", "Which day do we ship?");
      await inbox(w.project);
      await shot("inbox", f, theme, { words: ["Quick review"] });

      // 2. The session on a choice: the row, the keys at its end and 1 to 9 on a desktop; none on a finger.
      await startQueue(f);
      await app.until(`${SHOWN} === ${J(first)}`, 10_000);
      await settled(first);
      await press("1");
      await shot("queue-choice", f, theme, { queue: true, keys: true, caps: true, words: ["1 / "] });

      // 3. Snooze open (S), then closed again.
      await press("s");
      await app.until(`[...document.querySelectorAll('[role="menu"]')].some((m) => m.getClientRects().length > 0)`, 5000);
      await sleep(300);
      await shot("queue-snooze", f, theme, { queue: true });
      // Escape at the menu, which has the focus: the menu's own, never the queue's.
      await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...KEYS.Escape });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await app.until(`![...document.querySelectorAll('[role="menu"]')].some((m) => m.getClientRects().length > 0)`, 5000);
      await sleep(300);
      if (!(await app.run(`!!document.querySelector('.main.akv[data-review-queue]')`))) manifest.failures.push(`${tag}: Escape at the Snooze menu left the queue`);

      // 4. A pinned file changed since (desktop): Enter reads Compare. 5. A secret ask: no Enter, its own field.
      if (pinned) {
        await press("ArrowRight");
        await press("ArrowRight");
        await app.until(`${SHOWN} === ${J(pinned)}`, 10_000);
        await app.until(`/^Compare\\b/.test(document.querySelector('.main.akv .akp-answers .btn.pri')?.textContent.trim() ?? '')`, 40_000).catch(() => manifest.failures.push(`${tag}: the pinned file never read Compare`));
        await sleep(800);
        await shot("queue-compare", f, theme, { queue: true, keys: true, words: ["Compare"] });
      }
      await app.run(`__pillReviewQueue.startReviewQueue(${J(w.project)}, ${J([secret])})`);
      await app.until(`${SHOWN} === ${J(secret)} && !!document.querySelector('.main.akv[data-review-queue] .um-secret-in')`, 20_000);
      await shot("queue-secret", f, theme, { queue: true });

      // 6. Queue cleared: two answered by Enter, one snoozed by S, with the notice waiting.
      const c = world(`${tag} cleared`);
      const last = raiseChoice(c.solo, "Pick the venue", "Which venue do we book?");
      raiseChoice(c.thread, "Pick the demo day", "Which day is the demo?");
      const top = raiseChoice(c.thread, "Pick the launch day", "Which day do we launch?");
      await inbox(c.project);
      await startQueue(f);
      await app.until(`${SHOWN} === ${J(top)}`, 10_000);
      for (let i = 0; i < 2; i++) {
        const at = await app.run(SHOWN);
        await settled(at);
        await press("Enter");
        await app.until(`${SHOWN} !== ${J(at)}`, 15_000);
      }
      await app.until(`${SHOWN} === ${J(last)}`, 15_000);
      await settled(last);
      await press("s");
      await app.until(`[...document.querySelectorAll('[role="menuitem"]')].some((m) => m.getClientRects().length > 0)`, 5000);
      await app.run(`[...document.querySelectorAll('[role="menuitem"]')].find((m) => m.getClientRects().length > 0).click()`);
      await app.until(`!!document.querySelector('.rq-done')`, 15_000);
      // The toasts gone, so the panel is seen as it stays.
      await app.until(`![...document.querySelectorAll('.u-toast-item')].some((t) => t.getClientRects().length > 0)`, 15_000).catch(() => null);
      await shot("queue-cleared", f, theme, { words: ["All clear", "2 answered", "1 snoozed", "View 1 notice", "Done"] });
    } catch (e) {
      manifest.failures.push(`${tag}: ${e.message.slice(0, 400)}`);
      console.log(`FAIL ${tag}: ${e.message.slice(0, 400)}`);
      await app.shot(join(OUT, `${String(++n).padStart(3, "0")}-error-${f.name}-${theme}.png`)).catch(() => null);
    }
  }
}

writeFileSync(join(OUT, "manifest.json"), J(manifest, null, 2));
await app.close();
console.log(`REVIEW_QUEUE_SHOTS ${manifest.shots.length} shots, ${manifest.failures.length} failures, out=${OUT}`);
for (const x of manifest.failures) console.log(`  failure: ${x}`);
process.exit(manifest.failures.length ? 1 : 0);
