#!/usr/bin/env node
// Asks and notices themselves (waves/active #62886, surface 10), on the running app: a real hub (demo/run.mjs), a stand-in
// node, the built app, and one made-up project whose agents ask and deliver (asks-notices-world.mjs). The same script
// takes Before (`--dist` of origin/main's build) and After, so a pair differs in nothing but the app.
//
//   CHROME=<headless chrome> node test/asks-notices-shots.mjs --out <dir> [--dist <built app>] [--frames desk,tablet,phone]
//     [--modes ink,paper] [--only big,rich] [--off]
//
// `--off`: a hub that does not offer the second layout (`asks_notices_ux_v2`), all else the same.
//
// Frames: Desktop 1440x900 (a mouse), Tablet 834x1194 and Phone 390x844 (a finger), Dark (ink) and Light (paper); and by
// name alone (`--frames phone360,phone320`), a narrower phone's.
// Each shot is measured: nothing wider than the window, nothing said in error on the console, every control 44px under a
// finger, no answer or notice action past its pane. Findings go to manifest.json beside the pictures. `--strict` makes any
// finding a failure.

import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { HOVER_FLAGS, openApp, saidSince } from "./browser.mjs";
import { askOf, madeId } from "./asks-interactive-world.mjs";
import { HUB, cmd } from "./deliverables-seed.mjs";
import { pictures, seedWorld } from "./asks-notices-world.mjs";

process.env.PILL_HUB_BIN = HUB;
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: process.argv.includes("--off") ? "redpill,-asks_notices_ux_v2" : "redpill", ...JSON.parse(process.env.PILL_DEMO_HUB_ENV || "{}") });

const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const OUT = resolve(flag("out", "/tmp/asks-notices"));
const DIST = flag("dist", "");
const ONLY = flag("only", "").split(",").filter(Boolean);
const FRAME_NAMES = flag("frames", "desk,tablet,phone").split(",");
const MODES = flag("modes", "ink,paper").split(",");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
mkdirSync(OUT, { recursive: true });

const FRAMES = [
  { name: "desk", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
  { name: "phone360", width: 360, height: 780, finger: true },
  { name: "phone320", width: 320, height: 568, finger: true },
].filter((f) => FRAME_NAMES.includes(f.name));
const FINGER = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];

const pics = pictures();
const manifest = { dist: DIST || join(APP, "dist"), shots: [], failures: [], seed: [] };

const view = (id) => `document.querySelector(${J(`.main.akv:is([data-ask="${id}"],[data-notice="${id}"])`)})`;
/** The box the page scrolls in. */
const SCROLLER = (el) => `(() => { let e = ${el}; while (e && !(e.scrollHeight > e.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(e).overflowY))) e = e.parentElement; return e ?? document.scrollingElement; })()`;

const AUDIT = `(() => {
  const vis = (e) => !!e && e.getClientRects().length > 0 && getComputedStyle(e).visibility !== 'hidden';
  const finger = matchMedia('(pointer: coarse)').matches;
  const pane = [...document.querySelectorAll('.main.akv[data-ask], .main.akv[data-notice]')].find(vis);
  const p = pane?.getBoundingClientRect();
  const name = (b) => (b.getAttribute('aria-label') || b.textContent.trim()).slice(0, 48);
  const own = pane ? [...pane.querySelectorAll('button, a[href], textarea, label.aop-o')].filter((b) => vis(b) && !b.closest('.akp-file, .akm, .akv-from, .sr, .u-sr')) : [];
  return {
    wide: document.documentElement.scrollWidth > innerWidth + 1,
    short: finger ? own.filter((b) => { const r = b.getBoundingClientRect(); return r.height < 43.5 && !b.closest('.akl-qi'); }).map((b) => name(b) + ' ' + Math.round(b.getBoundingClientRect().height)) : [],
    // A phone's ask of several questions: its Send, whole, in the first screen (never scrolled).
    send: ((b) => (b && pane.scrollTop < 1 && innerWidth < 500 ? { foot: Math.round(b.getBoundingClientRect().bottom), of: innerHeight } : null))(pane?.querySelector('.agl-send')),
    past: p ? own.filter((b) => { const r = b.getBoundingClientRect(); return (r.right > p.right + 1 || r.left < p.left - 1) && !b.closest('[data-scroll-x]'); }).map(name) : [],
  };
})()`;

for (const finger of [false, true]) {
  const frames = FRAMES.filter((f) => f.finger === finger);
  if (!frames.length) continue;
  const app = await openApp({ width: frames[0].width, height: frames[0].height, webgl: true, quiet: true, chrome: finger ? FINGER : HOVER_FLAGS, room: 64, ...(DIST ? { dist: resolve(DIST) } : {}) });
  try {
    await app.listen();
    const w = seedWorld(app.hub, pics);
    for (const l of w.log) console.log(`SEED ${l}`);
    manifest.seed = w.log;
    let since = saidSince(app.said);
    const go = (to) => app.run(`(__pill.go(${J(to)}), true)`);

    /** The page afresh in `mode`, with no page before it: a phone's Back walks the tab's history, and one loaded earlier is another app's. */
    const load = async (mode) => {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);
      await app.send("Page.resetNavigationHistory");
      await sleep(900);
    };

    /** Opened as the member opens it: from the Inbox's row, so it stands beside the list where there is room. */
    const fromInbox = async (it, f, kind = "ask") => {
      const row = kind === "ask" ? `[data-ask-id="${it.id}"]` : `[data-notice-id="${it.id}"]`;
      await go({ project: w.project, screen: { kind: "needs" } });
      await app.until(`!!document.querySelector(':is(.main.akn,.main.mbi) li')`, 20_000);
      await sleep(300);
      // A phone's list is in two tabs: its own is pressed, so a plain notice opens in its sheet, as for the member.
      await app.run(`(document.querySelector('.main.mbi #mbi-tab-${kind === "ask" ? "asks" : "notices"}')?.click(), true)`);
      // A group folded away (Non-blocking, under one that blocks) is opened, as the member opens it.
      await app.run(`(() => { for (const b of document.querySelectorAll(':is(.main.akn,.main.mbi) [aria-expanded="false"]')) if (!b.closest('li') && b.getAttribute('aria-haspopup') === null) b.click(); return true; })()`);
      const face = `document.querySelector(${J(`:is(.main.akn,.main.mbi) li${row} > :is(.ar,.mbi-face,.akno-face)`)})`;
      // Not in the list all the same: its address opens it, the list behind it.
      if (!(await app.until(`!!${face}`, 2_500).catch(() => false))) return void (await direct(it, kind));
      await app.run(`(${face}.click(), true)`);
      await app.until(`!!${view(it.id)}?.querySelector('.akv-a') || !!document.querySelector('[role=dialog] .mbi-words')`, 20_000);
    };
    /** Straight to its address (a decided ask is in no list). */
    const direct = async (it, kind = "ask") => {
      await go({ project: w.project, screen: { kind: "needs", [kind]: it.id } });
      await app.until(`!!${view(it.id)}?.querySelector('.akv-a')`, 20_000);
    };
    const ready = async (it) => {
      // Its files and pictures in, so no skeleton is in a picture.
      await app.until(`(() => { const v = ${view(it.id)}; return !v || (!v.querySelector('.akp-wait') && [...v.querySelectorAll('img')].every((i) => i.complete)); })()`, 15_000).catch(() => {});
      await sleep(900);
    };
    const scrollTo = async (it, sel, gap = 20) => {
      await app.run(`(() => { const v = ${view(it.id)}; const t = ${sel}; const s = ${SCROLLER(view(it.id))}; if (!t) return false; s.scrollTop += t.getBoundingClientRect().top - s.getBoundingClientRect().top - ${gap}; return true; })()`);
      await sleep(700);
    };
    const expand = async (it) => {
      const has = await app.run(`!!${view(it.id)}?.querySelector('.akv-exp')`);
      if (!has) return false;
      await app.run(`(${view(it.id)}.querySelector('.akv-exp').click(), true)`);
      await sleep(900);
      return true;
    };
    const card = (title) => `[...document.querySelectorAll('.th article.ask')].find((c) => c.getAttribute('aria-label') === ${J(title)})`;
    const thread = async (id) => {
      await go({ project: w.project, screen: { kind: "thread", id } });
      await app.until(`!!document.querySelector('.th')`, 20_000);
      await sleep(1200);
    };
    /** Held in view until it stays: a thread follows its end as anything in it grows. */
    const hold = async (el, block = "start") => {
      for (let i = 0, kept = 0; i < 40 && kept < 3; i++) {
        const at = await app.run(`(() => { const e = ${el}; if (!e) return null; e.closest('.msgs')?.dispatchEvent(new WheelEvent('wheel', { deltaY: -300, bubbles: true })); e.scrollIntoView({ block: ${J(block)} }); return Math.round(e.getBoundingClientRect().top); })()`);
        await sleep(150);
        const now = await app.run(`(() => { const e = ${el}; return e ? Math.round(e.getBoundingClientRect().top) : null; })()`);
        kept = at !== null && now !== null && Math.abs(now - at) <= 1 ? kept + 1 : 0;
      }
    };

    const kinds = ["spend", "draft", "rule", "preflight", "secret", "file", "cua", "gate"];
    const DESK = ["desk"], ALL = ["desk", "tablet", "phone"], NARROW = ["phone360", "phone320"];
    /** An ask of its own, on its card in a thread that shows it waiting, then answered elsewhere: the receipt the thread keeps. */
    const settled = async (title, body, answers) => {
      const thread = madeId(cmd(app.hub, "thread.create", { project: w.project, title, harness: "claude-code" }));
      const id = askOf(cmd(app.hub, "ask.raise", { thread, title, ...body }, thread)).id;
      await go({ project: w.project, screen: { kind: "thread", id: thread } });
      await app.until(`!!${card(title)}`, 20_000);
      await sleep(600);
      for (const a of answers) cmd(app.hub, "ask.answer", { ask: id, ...a });
      await app.until(`!${card(title)}`, 20_000);
      await app.until(`document.querySelectorAll('.th .arc').length > 0`, 6_000).catch(() => {});
      await sleep(900);
    };
    const options = (id, question, list) => ({ id, kind: "choice", question, options: list.map(([oid, label, consequence]) => ({ id: oid, label, consequence })), recommended: list[0][0] });
    /** name, frames, modes, what it opens. */
    const SHOTS = [
      ["big", [...ALL, ...NARROW], null, async (f) => (await fromInbox(w.big, f), await ready(w.big))],
      ["big-files", ALL, null, async (f) => (await fromInbox(w.big, f), await ready(w.big), await scrollTo(w.big, `v.querySelector('.akpin')`))],
      ["big-questions", ALL, null, async (f) => (await fromInbox(w.big, f), await ready(w.big), await scrollTo(w.big, `v.querySelector('.akv-parts')`))],
      ["big-end", ["desk", "phone"], null, async (f) => (await fromInbox(w.big, f), await ready(w.big), await scrollTo(w.big, `v.querySelector('.akv-parts > :last-child')`, 200))],
      ["big-expanded", DESK, null, async (f) => (await fromInbox(w.big, f), await expand(w.big), await ready(w.big))],
      ["big-expanded-questions", DESK, null, async (f) => (await fromInbox(w.big, f), await expand(w.big), await ready(w.big), await scrollTo(w.big, `v.querySelector('.akv-parts')`))],
      // An answer of the member's own among them: whose each is, and what the button says it sends.
      [
        "big-mine",
        ALL,
        null,
        async (f) => {
          await fromInbox(w.big, f);
          await ready(w.big);
          const pick = (value) => app.run(`(${view(w.big.id)}.querySelector('[data-part="old"] .aop-o input[value="${value}"]').closest('label').click(), true)`);
          await pick("drop");
          await scrollTo(w.big, `v.querySelector('.akl-gl')`, f.name === "phone" ? 160 : 120);
        },
      ],
      ["signoff", ALL, null, async (f) => (await fromInbox(w.approve, f), await ready(w.approve))],
      ["signoff-expanded", DESK, null, async (f) => (await fromInbox(w.approve, f), await expand(w.approve), await ready(w.approve))],
      ...kinds.map((k) => [`kind-${k}`, k === "spend" || k === "draft" ? ALL : ["desk", "phone"], null, async (f) => (w[k] ? (await fromInbox(w[k], f), await ready(w[k])) : null)]),
      [
        "quick",
        DESK,
        null,
        async () => {
          await go({ project: w.project, screen: { kind: "needs" } });
          await app.until(`[...document.querySelectorAll('button')].some((b) => /Quick review/.test(b.textContent))`, 20_000);
          await app.run(`([...document.querySelectorAll('button')].find((b) => /Quick review/.test(b.textContent)).click(), true)`);
          await app.until(`!!document.querySelector('.main.akv[data-review-queue]')`, 20_000);
          await sleep(1800);
        },
      ],
      ["decided", ALL, null, async () => (await direct(w.decided), await ready(w.decided))],
      ["dismissed", DESK, null, async () => (await direct(w.dismissed), await ready(w.dismissed))],
      ["card", ALL, null, async () => (await thread(w.big.thread), await app.until(`!!${card(w.big.title)}`, 20_000), await hold(card(w.big.title)), await sleep(500))],
      ["card-signoff", ALL, null, async () => (await thread(w.approve.thread), await app.until(`!!${card(w.approve.title)}`, 20_000), await hold(card(w.approve.title)), await sleep(500))],
      ["card-spend", ALL, null, async () => (await thread(w.spend.thread), await app.until(`!!${card(w.spend.title)}`, 20_000), await hold(card(w.spend.title)), await sleep(500))],
      ["card-two", ALL, null, async () => (await thread(w.two.thread), await app.until(`!!${card(w.two.title)}`, 20_000), await hold(card(w.two.title)), await sleep(500))],
      // Last in its thread, answered on its own card: what the thread keeps of it.
      [
        "receipt",
        ALL,
        null,
        async (f, mode) => {
          const it = w.receipts[`${f.name}-${mode}`];
          await thread(it.thread);
          await app.until(`!!${card(it.title)}`, 20_000);
          await hold(card(it.title), "center");
          await app.run(`([...${card(it.title)}.querySelectorAll('.acts button')].find((b) => /^(Approve|Choose|Send)/.test(b.textContent.trim())).click(), true)`);
          await app.until(`!${card(it.title)}`, 20_000);
          await app.until(`document.querySelectorAll('.th .arc').length > 0`, 6_000).catch(() => {});
          await sleep(900);
        },
      ],
      ["receipt-no", ["desk", "phone"], null, (f, mode) => settled(`Buy a second label printer, ${f.name} ${mode === "ink" ? 1 : 2}`, { context: "The first one keeps up until the sale.", parts: [{ id: "buy", kind: "spend", vendor: "Paperline", item: "Label printer", amount: 21900, currency: "EUR", how_often: "once" }] }, [{ part: "buy", value: { kind: "no" }, note: "The old one is fine until March." }])],
      ["receipt-several", ALL, null, (f, mode) => settled(`Plan the stock count, ${f.name} ${mode === "ink" ? 1 : 2}`, { context: "The shelves are counted once before the spring range.", parts: [options("day", "Which day?", [["sun", "Sunday morning", "The store is shut."], ["mon", "Monday night", "After closing."]]), options("who", "Who counts?", [["two", "Two people from the store", "Half a day."], ["all", "Everyone", "Two hours."]])] }, [{ part: "day", value: { kind: "chosen", options: ["mon"] }, note: "Start with the glass, it breaks when shelves are full." }, { part: "who", value: { kind: "chosen", options: ["two"] } }])],
      ["rich", ALL, null, async (f) => (await fromInbox(w.rich, f, "notice"), await ready(w.rich))],
      ["rich-files", ALL, null, async (f) => (await fromInbox(w.rich, f, "notice"), await ready(w.rich), await scrollTo(w.rich, `v.querySelector('.akpin')`))],
      ["rich-expanded", DESK, null, async (f) => (await fromInbox(w.rich, f, "notice"), (await expand(w.rich)) ? await ready(w.rich) : null)],
      ["single", ALL, null, async (f) => (await fromInbox(w.single, f, "notice"), await ready(w.single))],
      ["plain", ALL, null, async (f) => (await fromInbox(w.plain, f, "notice"), await ready(w.plain))],
      [
        "plain-reply",
        ["tablet", "phone"],
        null,
        async (f) => {
          await fromInbox(w.plain, f, "notice");
          await ready(w.plain);
          const S = "document.querySelector('.u-sheet.mbi-sheet')";
          await app.run(`(${S}?.querySelector('.nc-line textarea')?.focus() ?? [...(${S}?.querySelectorAll('button') ?? [])].find((b) => b.textContent.trim() === 'Comment')?.click(), true)`);
          await app.until(`document.activeElement?.tagName === 'TEXTAREA'`, 5_000);
          await app.send("Input.insertText", { text: "Good. Run it again on Friday, before the sale prices load." });
          await sleep(400);
        },
      ],
      // The same with a phone's keys up: 336px of the screen are theirs.
      [
        "plain-keys",
        ["phone"],
        null,
        async (f) => {
          await fromInbox(w.plain, f, "notice");
          await ready(w.plain);
          const S = "document.querySelector('.u-sheet.mbi-sheet')";
          await app.run(`(${S}?.querySelector('.nc-line textarea')?.focus() ?? [...(${S}?.querySelectorAll('button') ?? [])].find((b) => b.textContent.trim() === 'Comment')?.click(), true)`);
          await app.until(`document.activeElement?.tagName === 'TEXTAREA'`, 5_000);
          await app.send("Input.insertText", { text: "Good. Run it again on Friday." });
          await app.run(`(Object.defineProperty(visualViewport, 'height', { configurable: true, get: () => innerHeight - 336 }), visualViewport.dispatchEvent(new Event('resize')), true)`);
          await sleep(900);
        },
      ],
      [
        "rich-comment",
        ALL,
        null,
        async (f) => {
          await fromInbox(w.rich, f, "notice");
          await ready(w.rich);
          await app.run(`(() => { const b = [...${view(w.rich.id)}.querySelectorAll('button')].find((x) => x.textContent.trim() === 'Comment'); b?.click(); return true; })()`);
          await sleep(500);
          await app.run(`(document.activeElement?.tagName === 'TEXTAREA' || ${view(w.rich.id)}.querySelector('textarea')?.focus(), true)`);
          await app.send("Input.insertText", { text: "Great numbers. Can you split the phone orders out next time?" });
          await sleep(400);
        },
      ],
    ].filter(([name]) => !ONLY.length || ONLY.includes(name));

    for (const f of frames) {
      for (const mode of MODES) {
        await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 0, mobile: f.finger });
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: f.finger, maxTouchPoints: f.finger ? 5 : 1 });
        await load(mode);
        for (const [name, on, modes, open] of SHOTS) {
          if (!on.includes(f.name) || (modes && !modes.includes(mode))) continue;
          const file = `${name}--${f.name}-${mode === "ink" ? "dark" : "light"}.png`;
          try {
            // A page that loaded again on its own comes back in its own theme, never in this one.
            if ((await app.run("document.documentElement.dataset.mode").catch(() => "")) !== mode) {
              await load(mode);
            }
            // What the last picture opened over the page goes: a menu, a sheet, an expanded ask.
            await app.run(`(document.activeElement?.blur?.(), true)`);
            await open(f, mode);
            await app.run(`(() => { document.querySelectorAll('button.u-toast-x').forEach((b) => b.click()); return true; })()`);
            await sleep(250);
            await app.shot(join(OUT, file));
            const a = await app.run(AUDIT);
            const errors = since().filter((s) => s.level === "error" && !s.text.startsWith("[network]")).map((s) => s.text.slice(0, 300));
            since = saidSince(app.said);
            const fails = [...(a.wide ? ["wider than the window"] : []), ...(a.short.length ? [`short: ${J(a.short)}`] : []), ...(a.past.length ? [`past its pane: ${J(a.past)}`] : []), ...(errors.length ? [`console: ${J(errors)}`] : [])];
            manifest.shots.push({ file, fails, ...(a.send ? { send: a.send } : {}) });
            if (a.send) console.log(`send: ${file} ends at ${a.send.foot} of ${a.send.of}`);
            for (const x of fails) manifest.failures.push(`${file}: ${x}`);
            console.log(`shot: ${file}${fails.length ? `  ${fails.join("; ")}` : ""}`);
          } catch (e) {
            manifest.failures.push(`${file}: ${String(e.message).slice(0, 400)}`);
            console.log(`FAIL ${file}: ${String(e.message).slice(0, 400)}`);
            console.log(`  the page last said: ${J(app.said.slice(-4).map((s) => `${s.level} ${s.text.slice(0, 200)}`))}`);
            await app.shot(join(OUT, `error--${file}`)).catch(() => {});
          }
          await app.run(`(delete visualViewport.height, visualViewport.dispatchEvent(new Event('resize')), true)`).catch(() => {});
          // What was picked for a picture is the asker's again for the next.
          if (name === "big-mine") await load(mode);
          // An expanded ask or a review goes back to the list before the next.
          await app.run(`(document.querySelector('.akv-col, .rq-exit')?.click(), true)`).catch(() => {});
          await app.run(`(document.querySelector('[role=dialog] .u-sheet-x, [role=dialog] button[aria-label=Close]')?.click(), true)`).catch(() => {});
          await sleep(150);
        }
      }
    }
  } finally {
    await app.close();
  }
}
writeFileSync(join(OUT, "manifest.json"), J(manifest, null, 2));
console.log(`ASKS_NOTICES_SHOTS ${manifest.shots.length} shots, ${manifest.failures.length} findings, out=${OUT}`);
process.exit(argv.includes("--strict") && manifest.failures.length ? 1 : 0);
