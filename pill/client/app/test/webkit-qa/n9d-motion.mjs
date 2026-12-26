// The app's small motion (Wave N9d, kit/motion.ts, design/motion.css) in Safari's engine, which draws the desktop app
// (WKWebView under Tauri) and the iPhone and iPad apps (Capacitor): Playwright's WebKit on the app as a person meets it
// (demo/run.mjs), Desktop 1440x900 with a mouse, iPad 834x1194 and Phone 390x844 with a finger. The Chrome suite
// (n9d-subtle-motion-browser.test.mjs) says what each motion is; this says the same ones play here, and that nothing the
// engine asks of the browser is refused: the engine lets a refusal go, so a motion that never played would look like one
// that is only quick (`refused`, below, is every one).
//
//   PLAYWRIGHT_DIR=<folder with node_modules/playwright> node test/webkit-qa/n9d-motion.mjs [--engine webkit|chromium] [--out <dir>]
//
// Needs `npm run build` and the hub and stand-in node in pill/target/release (test/webkit-qa/boat.sh's first steps). Exit
// 1 on any failed check, a step that threw or an error the page told; each step's motion is pictured too, held at shares
// of its time, left to right (<out>/<engine>-<step>.png).
//
// Left to a real device: haptics, and a finger's drag (Playwright has taps alone).

import { spawn, execFileSync } from "node:child_process";
import { createRequire } from "node:module";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { CLEAN, HOLD, LINES, LIST_STILL, RECORD, RGB, TWO_LINES, differ, inked, knob } from "../n9d-motion-lib.mjs";
import { load } from "../ts.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const APP = resolve(HERE, "../..");
const HUB = resolve(APP, "../../target/release/pill-hub");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const arg = (name, fallback) => {
  const i = process.argv.indexOf(`--${name}`);
  return i > 0 ? process.argv[i + 1] : fallback;
};
const ENGINE = arg("engine", "webkit");
const OUT = resolve(arg("out", join(APP, "qa-out/n9d-motion")));
const ONLY = arg("only", "");
mkdirSync(OUT, { recursive: true });
/** What a recording's Escape takes for something over it (dictation/escape.ts): read from the app, never copied. */
const { OVERLAY } = await load("dictation/escape");
const { readInset } = await load("kit/motion");

const checks = [];
const check = (name, ok, got) => {
  checks.push({ name, ok: !!ok });
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${ok ? "" : ` (got ${J(got)?.slice(0, 900)})`}`);
};
const note = (s) => console.log(`NOTE ${s}`);
/** Page code: the box a mark shows: its own, less what its `clip-path` cuts (under 1.5 device pixels to one, that is all of its way that moves). */
const SHOWS = (mark) => `((el) => { if (!el) return null; const r = el.getBoundingClientRect(), n = (/^inset\\(([^)]*?)(?: round|\\))/.exec(getComputedStyle(el).clipPath)?.[1] ?? '0').trim().split(/\\s+/).map(parseFloat), [t, e = t, b = t, s = e] = n; return { top: r.top + t, left: r.left + s, width: r.width - e - s, height: r.height - t - b, bottom: r.bottom - b, right: r.right - e }; })(${mark})`;

// ------------------------------------------------------------------------------------------------------------ the demo

const dir = mkdtempSync(join(tmpdir(), "pill-n9d-webkit-"));
const demo = spawn(process.execPath, [join(APP, "demo/run.mjs"), "--port", "0", "--dir", dir, "--threads", "0", "--realistic"], { stdio: ["ignore", "pipe", "pipe"] });
let log = "";
demo.stderr.on("data", (d) => (log += d));
const port = await new Promise((res, rej) => {
  const t = setTimeout(() => rej(new Error(`the demo did not start: ${log.slice(-2000)}`)), 120_000);
  demo.stdout.on("data", (d) => {
    log += d;
    const m = /\bapp: http:\/\/127\.0\.0\.1:(\d+)\//.exec(log);
    if (m) clearTimeout(t), res(Number(m[1]));
  });
  demo.on("exit", (c) => rej(new Error(`the demo stopped (${c}): ${log.slice(-2000)}`)));
});
const hub = join(dir, "hub");
const world = JSON.parse(readFileSync(join(dir, "seeded.json"), "utf8"));
const hubJson = (args) => JSON.parse(execFileSync(HUB, [...args, "--data", hub], { maxBuffer: 64 << 20 }).toString());
const rows = (kind) => hubJson(["get", "rows", J({ kind })]).result.map((r) => r.row);
const cmd = (name, args) => hubJson(["cmd", name, J(args)]);
const project = world.projects[0];
const threads = rows("thread").filter((t) => t.project === project).map((t) => t.id);

const pw = createRequire(join(resolve(process.env.PLAYWRIGHT_DIR || "/tmp/pw-webkit"), "package.json"))("playwright");
const browser = await pw[ENGINE].launch();
note(`engine ${ENGINE} ${browser.version()}`);

const IPHONE = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1";
const IPAD = "Mozilla/5.0 (iPad; CPU OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1";
const VIEWS = { desktop: { width: 1440, height: 900 }, ipad: { width: 834, height: 1194, touch: IPAD }, phone: { width: 390, height: 844, touch: IPHONE } };

/**
 * The app in a new page: `view` one of VIEWS, `reduced` less motion asked, `mode` ink (Dark) or paper (Light), `scale`
 * device pixels to a pixel (a page zoomed has a fraction of one).
 */
async function open(view, { reduced = false, mode = "ink", scale = 1 } = {}) {
  const v = VIEWS[view];
  const ctx = await browser.newContext({
    viewport: { width: v.width, height: v.height },
    // One pixel to a pixel: drawn with no GPU, a frame at 2x takes this engine 100ms, longer than some motions last.
    deviceScaleFactor: scale,
    ...(v.touch ? { hasTouch: true, isMobile: true, userAgent: v.touch } : {}),
    colorScheme: mode === "ink" ? "dark" : "light",
    reducedMotion: reduced ? "reduce" : "no-preference",
  });
  await ctx.addInitScript("globalThis.__PILL_TEST__ = true;");
  await ctx.addInitScript(RECORD);
  await ctx.addInitScript(HOLD);
  const page = await ctx.newPage();
  // As the page is first drawn, WebKit may tell a ResizeObserver loop: an observer changed a size another watches, which is
  // told of it a frame later, and nothing is lost. The app has it with this motion or without. From its first screen on
  // (`go`), it is a fault as any other.
  let stood = false;
  page.on("pageerror", (e) => (!stood && /ResizeObserver loop completed/.test(e?.message ?? "") ? note(`${view}: a ResizeObserver loop as the page is first drawn`) : check(`${view}: no error in the page`, false, `${e?.name}: ${e?.message} ${e?.stack ?? ""}`)));
  const run = (expr) => page.evaluate(expr);
  const until = async (expr, ms = 20_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const got = await run(expr).catch(() => null);
      if (got) return got;
      if (Date.now() > end) throw new Error(`not in time: ${expr}`);
      await sleep(50);
    }
  };
  await page.goto(`http://127.0.0.1:${port}/?mode=${mode}`);
  await until(`typeof __pill !== 'undefined' && !!window.__hold && !!document.querySelector('.app.r27')`, 60_000);
  const go = async (where, there) => {
    await run(`(__pill.go(${J(where)}), true)`);
    await until(there);
    await sleep(500);
    stood = true;
  };
  const seen = () => run(`JSON.parse(JSON.stringify(window.__n9d))`);
  const forget = () => run(`(window.__n9d.length = 0, true)`);
  const clean = async (name) => {
    const ok = await until(`${CLEAN}.ok`, 3000).catch(() => null);
    check(`${name}: nothing left once it is over`, ok, ok ? null : await run(CLEAN));
  };
  const middle = (expr) => run(`(() => { const r = (${expr}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  /** Until `expr` has stood in one place for half a second, itself what is under its middle. */
  const still = (expr) =>
    run(`new Promise((done) => { let was = '', since = performance.now(); const end = since + 20000; const look = () => { const e = ${expr}, r = e.getBoundingClientRect(), at = [r.left, r.top, r.width].join(), under = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2), t = performance.now(); if (at !== was || !e.contains(under)) (was = at), (since = t); if (t - since > 500 || t > end) return done(t <= end); requestAnimationFrame(look); }; look(); })`);
  /** A real press: a click of the mouse, or a tap. */
  const press = async (expr) => {
    const at = await middle(expr);
    await (v.touch ? page.touchscreen.tap(at.x, at.y) : page.mouse.click(at.x, at.y));
  };
  /**
   * `act` (page code) with its motions held, read by `read` (an expression) at each share of their time, and pictured
   * there; then let go. `clip`: what is pictured (an expression naming an element), the whole page left out.
   */
  const strip = async (name, act, read, { clip = null, shares = [0, 0.1, 0.25, 0.45, 0.7, 0.98] } = {}) => {
    const n = await run(`__hold(() => { ${act} })`);
    const box = clip ? await run(`(() => { const r = (${clip}).getBoundingClientRect(), p = 12; const x = Math.max(0, r.left - p), y = Math.max(0, r.top - p); return { x, y, width: Math.min(innerWidth, r.right + p) - x, height: Math.min(innerHeight, r.bottom + p) - y }; })()`) : undefined;
    const got = [];
    const pics = [];
    for (const s of shares) {
      await run(`__seek(${s})`);
      got.push(await run(read));
      pics.push((await page.screenshot({ ...(box ? { clip: box } : {}), animations: "allow" })).toString("base64"));
    }
    await run(`__let()`);
    const sheet = await browser.newPage();
    await sheet.setContent(`<style>body{margin:0;background:#7a7c74;display:inline-flex;gap:16px;padding:16px;align-items:flex-start}img{width:${Math.min(box?.width ?? v.width, 520)}px;display:block}</style>${pics.map((p) => `<img src="data:image/png;base64,${p}">`).join("")}`);
    await sheet.waitForLoadState("load");
    await sheet.locator("body").screenshot({ path: join(OUT, `${ENGINE}-${name.replace(/\W+/g, "-")}.png`) });
    await sheet.close();
    return { n, got };
  };
  const close = async (name) => {
    const no = await run(`window.__n9dRefused`);
    check(`${name}: the browser refused none of its motions`, no.length === 0, no);
    await ctx.close();
  };
  /**
   * The mouse on a thread's row (`row`, an expression), `y` px under its top, until the row knows it: its actions are on
   * it, or there is nothing to go under. False when it never does, which is a fault: nothing here goes on without it.
   */
  const over = async (row, y) => {
    for (let tries = 0; tries < 5; tries++) {
      const m = await run(`(() => { const r = (${row}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + ${y} }; })()`);
      await page.mouse.move(m.x, m.y);
      await sleep(300);
      if (await run(`(() => { const li = (${row}).parentElement, a = li.querySelector(':scope > .ra'); return li.matches(':hover') && getComputedStyle(a).display === 'flex' && a.offsetWidth > 12; })()`)) return true;
      await page.mouse.move(700, 450);
      await sleep(200);
    }
    return false;
  };
  return { page, run, until, go, seen, forget, clean, press, strip, middle, still, over, close, view: v };
}

const LAWFUL = new Set(["translate", "scale", "opacity", "clipPath", "transformOrigin", "offset", "easing"]);
const lawful = (name, anims) => {
  const bad = anims.filter((a) => a.fill !== "none" || a.ms > 340 || a.kf.some((f) => Object.keys(f).some((p) => !LAWFUL.has(p))));
  check(`${name}: the compositor's properties alone, nothing kept after`, anims.length > 0 && !bad.length, bad.length ? bad : "nothing played");
};
/** A computed cut's four sides, as the engine reads them (a browser says the short form where it can). */
const cut = (s) => readInset(s);
const failed = [];
const step = async (name, fn) => {
  if (ONLY && !name.includes(ONLY)) return;
  console.log(`== ${name}`);
  try {
    await fn();
  } catch (e) {
    failed.push(name);
    check(`${name}: ran to its end`, false, String(e?.stack ?? e));
  }
};
const visible = (sel) => `[...document.querySelectorAll(${J(sel)})].find((e) => e.getClientRects().length && !e.closest('[data-u-leave]'))`;
const ESC = `document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', code: 'Escape', bubbles: true, cancelable: true }))`;
/** What the page's own readers of "is something open over me?" find now that is not really open. */
const HAUNTED = `[...document.querySelectorAll(${J(OVERLAY)})].filter((e) => !e.closest('[inert]') && !e.matches('.u-toasts, [data-announcer]') && e.getClientRects().length > 0).map((e) => e.className)`;

try {
  await step("what the engine has", async () => {
    const p = await open("desktop");
    const has = await p.run(`(() => {
      const d = document.createElement('div'); d.style.cssText = 'position:fixed;width:20px;height:20px'; document.body.append(d);
      const spring = getComputedStyle(document.documentElement).getPropertyValue('--u-ease-spring').trim();
      const tried = {};
      const t = (k, f) => { try { const a = f(); tried[k] = a.effect.getTiming().easing || true; a.cancel(); } catch (e) { tried[k] = 'refused: ' + e; } };
      t('spring', () => d.animate([{ scale: 0.8 }, { scale: 1 }], { duration: 100, easing: spring }));
      t('pseudo', () => d.animate([{ translate: '4px 0' }, { translate: '0 0' }], { duration: 100, pseudoElement: '::after' }));
      t('clip', () => d.animate([{ clipPath: 'inset(1px 2px 3px 4px round 8px)' }, { clipPath: 'inset(0px 0px 0px 0px round 8px)' }], { duration: 100 }));
      const a = d.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 100, easing: spring }); a.pause(); a.currentTime = 60;
      const over = a.effect.getComputedTiming().progress; a.cancel(); d.remove();
      return { linear: CSS.supports('transition-timing-function', 'linear(0, 1)'), starting: typeof CSSStartingStyleRule !== 'undefined', popover: 'popover' in HTMLElement.prototype, spring: spring.slice(0, 24), over, tried };
    })()`);
    note(J(has));
    check("the spring, a pseudo element's motion and a rounded cut are all taken", Object.values(has.tried).every((v) => !String(v).startsWith("refused")), has.tried);
    check("the spring is a spring: past its end part way, by under 2%", has.linear ? has.over > 1 && has.over < 1.02 : has.over <= 1, has.over);
    await p.close("what the engine has");
  });

  await step("a segmented control", async () => {
    for (const mode of ["ink", "paper"]) {
      const p = await open("desktop", { mode });
      const SEG = `document.querySelector('.u-seg[aria-label="Search or ask"]')`;
      await p.go({ project: null, screen: { kind: "settings-page", area: "memory", path: ["search"] } }, `!!${SEG}`);
      const { n, got } = await p.strip(`segment ${mode}`, `${SEG}.querySelectorAll('button')[1].click();`, `(() => { const c = getComputedStyle(${SEG}, '::before'), b = ${SEG}.querySelectorAll('button'); return { clip: c.clipPath, bg: c.backgroundColor, z: c.zIndex, on: getComputedStyle(b[1]).backgroundColor }; })()`, { clip: SEG });
      const lefts = got.map((g) => cut(g.clip)?.[3]);
      check(`segment ${mode}: the fill goes from the one to the other`, n > 0 && lefts.every((x) => x !== undefined) && lefts.at(-1) > lefts[0] + 20 && lefts.every((x, i) => !i || x >= lefts[i - 1] - 2), got.map((g) => g.clip));
      check(`segment ${mode}: it stays a pill, under the words, the choice's own fill stood aside`, got.every((g) => /round [1-9]/.test(g.clip) && g.z === "-1" && /, 0\)$/.test(g.on) && !/, 0\)$/.test(g.bg)), got);
      await p.clean(`segment ${mode}`);
      lawful(`segment ${mode}`, await p.seen());
      // By the arrows too: the hand is on the choice it leaves.
      await p.forget();
      await p.run(`(${SEG}.querySelector('[aria-checked="true"]').focus(), true)`);
      await p.page.keyboard.press("ArrowLeft");
      await sleep(60);
      check(`segment ${mode}: by the arrows as well`, (await p.seen()).some((a) => a.pseudo === "::before"), await p.seen());
      await p.clean(`segment ${mode} by the arrows`);
      await p.close(`segment ${mode}`);
    }
  });

  await step("switches", async () => {
    for (const [view, dir] of [["desktop", "ltr"], ["desktop", "rtl"], ["ipad", "ltr"], ["phone", "ltr"], ["phone", "rtl"]]) {
      const p = await open(view);
      if (dir === "rtl") await p.run(`(document.documentElement.dir = 'rtl', true)`);
      const KIT = visible(".u-switch:not(:disabled, [aria-disabled='true'])");
      await p.go({ project: null, screen: { kind: "settings-page", area: "notifications" } }, `!!${KIT}`);
      await p.run(`(window.__sw = ${KIT}, __sw.scrollIntoView({ block: 'center' }), true)`);
      await sleep(200);
      for (const turn of [1, 2]) {
        const was = await p.run(`__sw.getAttribute('aria-checked')`);
        const name = `${view} ${dir}: the kit's switch, ${await p.run(`__sw.getAttribute('aria-checked')`) === "true" ? "on" : "off"}`;
        // Held: a real press of the mouse (Playwright has no held finger; `:active` is the mouse's here).
        // On it, or it says nothing of the stretch: a page still coming in (a phone's slide, a list read late) moves it away
        // from where it was measured. So once it has stood still, and again where the press is not on it.
        for (let tries = 0; ; tries++) {
          await p.still("__sw");
          const at = await p.middle("__sw");
          await p.page.mouse.move(at.x, at.y);
          await p.page.mouse.down();
          if (tries === 4 || (await p.run(`__sw.matches(':active')`))) break;
          note(`${name}: not under the press at ${J(at)}, now at ${J(await p.middle("__sw"))}`);
          await p.page.mouse.move(1, 1);
          await p.page.mouse.up();
        }
        await sleep(200);
        const held = await p.run(knob("__sw"));
        check(`${name}, held: it stretches 3px, inward, never out of its track`, Math.abs(Math.abs(held.stretch) - 3) < 0.1 && held.l >= 2 && held.r >= 2, held);
        await p.page.mouse.up();
        await sleep(400);
        // The hub's answer to that press is in: the next is not held back behind it.
        await p.until(`__sw.getAttribute('aria-checked') !== ${J(was)} && !__sw.hasAttribute('aria-busy')`);
        const { got } = await p.strip(`switch ${view} ${dir} ${turn}`, `__sw.click();`, knob("__sw"), { clip: "__sw" });
        check(`${name}, let go and pressed: the knob crosses inside its track`, got.every((k) => k.l >= 1.5 && k.r >= 1.5) && Math.abs(got.at(-1).x - got[0].x) > 8, got);
        await sleep(300);
        // Back to the other state for the second turn.
        if (turn === 1) await p.run(`(__sw.click(), true)`), await sleep(400);
        if (turn === 1) await p.run(`(__sw.click(), true)`), await sleep(400);
      }
      await p.close(`${view} ${dir} switches`);
    }
  });

  await step("a fold", async () => {
    const p = await open("desktop");
    const HEADS = `[...document.querySelectorAll('.col .fh')].filter((b) => b.getClientRects().length)`;
    await p.go({ project: null, screen: { kind: "none" } }, `${HEADS}.length > 1`);
    await p.run(`(window.__fh = ${HEADS}[0], window.__last = ${HEADS}.at(-1), true)`);
    const { n, got } = await p.strip("fold", `window.__rest = __last.getBoundingClientRect().top; __fh.click();`, `(() => { const b = __fh.closest('.tfl')?.querySelector('.tfl-body'); return { top: __last.getBoundingClientRect().top, clip: b && getComputedStyle(b).clipPath }; })()`, { clip: `document.querySelector('.col')` });
    const rest = await p.run(`window.__rest`);
    check("fold: what is under it comes down from where it stood, its body uncovered in step", n > 0 && Math.abs(got[0].top - rest) < 1 && got.at(-1).top > rest + 20 && got.every((g, i) => !i || g.top >= got[i - 1].top - 1) && cut(got[0].clip)?.[2] > 0, { rest, got });
    await p.clean("fold");
    lawful("fold", await p.seen());
    await p.close("fold");
  });

  await step("a menu, and a right click's", async () => {
    const p = await open("desktop");
    const MORE = visible('.th .thh [aria-haspopup="menu"]');
    await p.go({ project, screen: { kind: "thread", id: threads[0] } }, `!!${MORE}`);
    const MENU = `document.querySelector('.upop[data-slot="menu-content"]')`;
    const LOOK = `(() => { const s = getComputedStyle(${MENU}); return { o: +s.opacity, s: s.scale === 'none' ? 1 : +s.scale }; })()`;
    // Its transitions as the browser starts them, whatever the frames it draws: a fade and its size, from where they begin.
    await p.run(`(window.__ran = [], addEventListener('transitionrun', (e) => { if (e.target === ${MENU} && !e.pseudoElement) __ran.push(e.propertyName + (e.target.hasAttribute('data-ending-style') ? ' out' : ' in')); }, true), window.__from = null, new MutationObserver(() => { const m = ${MENU}; if (m && m.hasAttribute('data-starting-style') && !__from) { const s = getComputedStyle(m); __from = [s.opacity, s.scale]; } }).observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['data-starting-style'] }), true)`);
    let r = await p.strip("menu opens", `${MORE}.click();`, LOOK, { clip: MENU });
    await sleep(500);
    const ran = await p.run(`__ran`);
    check("menu: from a little smaller, unseen, to its size", ["opacity in", "scale in"].every((t) => ran.includes(t)) && J(await p.run(`__from`)) === J(["0", "0.96"]) && (await p.run(LOOK)).s === 1, { ran, from: await p.run(`__from`) });
    r = await p.strip("menu closes", ESC, `(() => { const m = ${MENU}; return m ? { ...${LOOK}, inert: !!m.closest('[inert]'), closed: m.hasAttribute('data-closed') } : null; })()`);
    check("menu: seen leaving, closed and inert from the first frame", r.n > 0 && r.got[0]?.o > 0.9 && r.got.every((g) => !g || (g.inert && g.closed)), r.got);
    await p.until(`!${MENU} || !${MENU}.matches(':popover-open')`, 2000);
    // The right click's.
    const ROW = `[...document.querySelectorAll('.col li.trw[data-row-id] > .row')].find((r) => r.getClientRects().length)`;
    const at = await p.middle(ROW);
    await p.page.mouse.click(at.x, at.y, { button: "right" });
    await p.until(`!!document.querySelector('.cxm-layer:not([data-u-leave]) .cxm[data-placed]')`, 5000);
    await sleep(250);
    await p.forget();
    r = await p.strip("context menu closes", ESC, `(() => { const l = document.querySelector('[data-u-leave]'); return { o: l && +getComputedStyle(l).opacity, words: l?.textContent.trim().length, top: !!l?.matches(':popover-open'), roles: document.querySelectorAll('[data-u-leave] [role], [data-u-leave][role]').length, real: document.querySelectorAll('.cxm-layer:not([data-u-leave])').length, open: ${HAUNTED} }; })()`);
    check("context menu: gone at once, its picture fading in the top layer", r.n > 0 && r.got[0].o > 0.9 && r.got.at(-1).o < 0.1 && r.got.every((g) => g.real === 0 && g.words > 10 && g.top), r.got);
    check("context menu: nothing in the picture reads as an open menu", r.got.every((g) => g.roles === 0 && g.open.length === 0), r.got);
    await p.clean("context menu");
    lawful("context menu", await p.seen());
    await p.close("menus");
  });

  await step("a phone's sheet, the dock and the Inbox's line", async () => {
    for (const mode of ["ink", "paper"]) {
      const p = await open("phone", { mode });
      const MORE = `document.querySelector('.u-dock [data-tab="more"]')`;
      await p.go({ project: null, screen: { kind: "none" } }, `!!${MORE}`);
      await p.press(MORE);
      await p.until(`!!document.querySelector('.u-more .u-more-b')`, 5000);
      // Risen, and standing: on a busy machine it may not have begun to half a second on.
      check(`sheet ${mode}: it stands before it is closed`, await p.still(visible(".u-sheet-in")), null);
      const before = await p.run(`(() => { const s = ${visible(".u-sheet-in")}; return { top: s.getBoundingClientRect().top, rows: s.querySelectorAll('.u-more-b').length }; })()`);
      await p.forget();
      const { n, got } = await p.strip(`sheet closes ${mode}`, `document.querySelector('.u-more .u-sheet-x').click();`, `(() => { const s = document.querySelector('[data-u-leave].u-sheet'), k = document.querySelector('[data-u-leave="scrim"]'), hit = document.elementFromPoint(195, 740); return { top: s?.getBoundingClientRect().top, rows: s?.querySelectorAll('.u-more-b').length, o: k && +getComputedStyle(k).opacity, real: [...document.querySelectorAll('.u-sheet-in')].filter((e) => !e.matches('[data-u-leave]') && e.getClientRects().length).length, live: !!hit && !hit.closest('[data-u-leave]'), open: ${HAUNTED} }; })()`);
      check(`sheet ${mode}: its picture starts where it stood, whole, and slides off the foot`, n > 0 && Math.abs(got[0].top - before.top) < 1.5 && got.every((g) => g.rows === before.rows) && got.every((g, i) => !i || g.top >= got[i - 1].top) && got.at(-1).top > 820, { before, got });
      check(`sheet ${mode}: the sheet itself is gone, the page under it live, and nothing reads as open`, got.every((g) => g.real === 0 && g.live && g.open.length === 0), got);
      await p.clean(`sheet ${mode}`);
      lawful(`sheet ${mode}`, await p.seen());
      await p.forget();
      await p.press(`document.querySelector('.u-dock [data-tab="needs"]')`);
      await p.until(`document.querySelector('.u-dock [data-tab="needs"]')?.getAttribute('aria-current') === 'page'`, 5000);
      await sleep(60);
      check(`dock ${mode}: the place gone to beats once`, (await p.seen()).filter((a) => a.tag === "svg" && a.kf[1]?.scale > 1).length === 1, await p.seen());
      const TAB = `[...document.querySelectorAll('.mbi-tabs .mbi-tab')].find((t) => t.getAttribute('aria-selected') !== 'true')`;
      await p.until(`!!${TAB}`);
      await sleep(400);
      await p.forget();
      const line = await p.strip(`inbox line ${mode}`, `${TAB}.click();`, `getComputedStyle(document.querySelector('.mbi-tabs'), '::before').clipPath`, { clip: `document.querySelector('.mbi-tabs')` });
      const xs = line.got.map((c) => cut(c)?.[3]);
      check(`inbox line ${mode}: it glides along its rule`, line.n > 0 && xs.every((x) => x !== undefined) && Math.abs(xs.at(-1) - xs[0]) > 30, line.got);
      await p.clean(`inbox line ${mode}`);
      await p.close(`phone ${mode}`);
    }
  });

  // Wave N9d-2: the mark of the place open, and the screen gone to (n9d2-nav-motion-browser.test.mjs says what each is).
  await step("going somewhere, beside a sidebar", async () => {
    for (const [view, mode, dir] of [["desktop", "ink", "ltr"], ["desktop", "paper", "ltr"], ["desktop", "ink", "rtl"], ["ipad", "ink", "ltr"]]) {
      const p = await open(view, { mode });
      if (dir === "rtl") await p.run(`(document.documentElement.dir = 'rtl', true)`);
      const at = `${view} ${mode} ${dir}`;
      const row = (name) => `[...document.querySelectorAll('.col .row')].find((b) => b.getClientRects().length && b.querySelector('.one')?.textContent.trim() === ${J(name)})`;
      const tile = (i) => `document.querySelectorAll('.rail > button[data-project]')[${i}]`;
      const MARK = `document.querySelector('[data-u-mark="mark"]')`;
      const look = (from, to) => `(() => { const m = ${MARK}; if (!m) return null; const r = ${SHOWS("m")}, f = (${from}).getBoundingClientRect(), t = (${to}).getBoundingClientRect(), c = getComputedStyle(m), b = getComputedStyle(m, '::before'); return { dy: r.top - t.top, was: f.top - t.top, dx: r.left - t.left, w: r.width - t.width, bg: c.backgroundColor, z: c.zIndex, own: getComputedStyle(${to}).backgroundColor, bar: b.content !== 'none' && b.width, one: document.querySelectorAll('[data-u-mark="mark"]').length }; })()`;
      const clear = (c) => /, 0\)$|^transparent$/.test(c);
      for (const [what, from, to, there] of [
        ["sidebar", row("Routines"), row("Wiki"), { project, screen: { kind: "runs" } }],
        ["rail", tile(0), tile(3), { project, screen: { kind: "none" } }],
      ]) {
        await p.go(there, `!!${to} && !!${from}?.hasAttribute('aria-current')`);
        await p.forget();
        const { n, got } = await p.strip(`${what} ${at}`, `(${to}).click();`, look(from, to), { clip: what === "rail" ? "document.querySelector('.rail')" : "document.querySelector('.col')" });
        check(`${what} ${at}: its mark goes from the one to the other and stops there`, n > 0 && got.every(Boolean) && Math.abs(got[0].dy - got[0].was) < 1.5 && Math.abs(got.at(-1).dy) < 1 && got.every((g, i) => !i || Math.abs(g.dy) <= Math.abs(got[i - 1].dy) + 0.5) && got.every((g) => Math.abs(g.dx) < 1 && Math.abs(g.w) < 1), got);
        check(`${what} ${at}: one mark, painted, under the words, the row's own fill stood aside${what === "rail" ? ", its bar with it" : ""}`, got.every((g) => g && g.one === 1 && g.z === "-1" && !clear(g.bg) && clear(g.own) && (what !== "rail" || g.bar === "3px")), got);
        const seen = await p.seen();
        check(`${what} ${at}: the screen gone to comes up`, seen.some((a) => a.ms === 110 && a.kf[0].opacity === 0.5) && seen.some((a) => a.ms === 150), seen.map((a) => [a.on, a.ms]));
        lawful(`${what} ${at}`, seen);
        await p.clean(`${what} ${at}`);
        check(`${what} ${at}: the row wears its own fill at the end`, !clear(await p.run(`getComputedStyle(${to}).backgroundColor`)), null);
      }
      // The Board: a channel picked beside its messages brings up its name, then its messages as they are drawn. (On an iPad
      // held upright its channels are a sheet over them, which going off is the move: the Chrome suite's.)
      if (view === "desktop") {
        const CHANNEL = `[...document.querySelectorAll('.ab-tree .ab-li')].filter((b) => b.getClientRects().length)[2]`;
        await p.go({ project, screen: { kind: "board" } }, `!!${CHANNEL} && document.querySelectorAll('.ab-log .ab-row').length > 3`);
        await p.forget();
        await p.press(CHANNEL);
        const up = `window.__n9d.filter((a) => a.ms === 110).map((a) => a.on)`;
        await p.until(`${up}.includes('ab-logw')`).catch(() => {});
        check(`a channel ${at}: its name comes up, then its messages`, J(await p.run(up)) === J(["ab-tt", "ab-logw"]), await p.run(up));
        await p.clean(`a channel ${at}`);
      }
      // A thread's row pressed under the mouse, four away: it stays lit until the mark is over it, and its actions stand on
      // a ground painted with the mark on its way (`[data-u-mark="plate"]`), so the mark is seen passing under them.
      if (view === "desktop") {
        const ROWS = `[...document.querySelectorAll('.col li.trw > .row')].filter((b) => b.getClientRects().length)`;
        const place = (row) => p.run(`Math.round((${row}).getBoundingClientRect().top)`);
        /**
         * `row` pressed under the mouse with another open, and `look` at it as the mark goes. The demo's threads go on working:
         * a row that moved from under the mouse meanwhile says nothing, and is pressed again.
         */
        const pressed = async (row, look) => {
          for (let tries = 0; ; tries++) {
            await p.run(LIST_STILL);
            // In sight, or the mouse is on nothing.
            await p.run(`(${row}.scrollIntoView({ block: 'center' }), true)`);
            await sleep(200);
            const top = await place(row);
            if (!(await p.over(row, 12))) throw new Error(`a thread's row ${at}: its actions never came under the mouse`);
            const got = await look();
            await p.clean(`a thread's row ${at}`);
            if (tries === 3 || (await place(row)) === top) return got;
            note(`a thread's row ${at}: moved from under the mouse, pressed again`);
            await p.page.mouse.move(1, 1);
            await p.run(`(${ROWS}.find((b) => b !== ${row}).click(), true)`);
            await p.until(`!${row}.hasAttribute('aria-current')`);
          }
        };
        await p.go({ project, screen: { kind: "thread", id: threads[0] } }, `!!document.querySelector('.th .msgs') && ${ROWS}.length > 5`);
        await p.run(`(${ROWS}[0].click(), true)`);
        await p.until(`${ROWS}[0].hasAttribute('aria-current')`);
        await sleep(600);
        await p.run(LIST_STILL);
        await p.run(`(window.__to = ${ROWS}[4], true)`);
        const to = `window.__to`;
        const { lit, got } = await pressed(to, async () => {
          const lit = await p.run(`${RGB}(getComputedStyle(${to}).backgroundColor)`);
          return { lit, ...(await p.strip(`thread row ${at}`, `${to}.click();`, `(() => { const u = document.querySelector('[data-u-mark="under"]'), a = ${to}.parentElement.querySelector(':scope > .ra'), r = (${to}).getBoundingClientRect(), b = a.getBoundingClientRect(); return u && { lit: ${RGB}(getComputedStyle(u).backgroundColor), o: getComputedStyle(u).opacity, plate: getComputedStyle(a).backgroundImage, row: getComputedStyle(${to}).maskImage, ...(() => { const g = a.querySelector(':scope > [data-u-mark="plate"]'), c = g && getComputedStyle(g), q = g?.getBoundingClientRect(); return g && { mask: c.maskImage, ground: ${RGB}(c.backgroundColor), over: !!g.querySelector('[data-u-mark="over"]'), fits: Math.abs(q.left - b.left) < 0.5 && Math.abs(q.width - b.width) < 0.5 }; })(), side: ${J(dir)} === 'rtl' ? '270deg' : '90deg' }; })()`, { clip: `document.querySelector('.col')` })) };
        });
        check(`a thread's row ${at}: lit until it is covered, its actions on the mark's own way while it goes under them`, got.every((g) => g && g.o === "1" && J(g.lit) === J(lit) && g.plate === "none" && g.row === "none" && g.over && g.fits && J(g.ground) === J(lit) && g.mask?.includes(g.side)), got);
        check(`a thread's row ${at}: and on the open row's own tone at rest`, (await p.run(`getComputedStyle(${to}.parentElement.querySelector(':scope > .ra')).backgroundImage + getComputedStyle(${to}).maskImage`)).match(/gradient.*none$/), null);
        await p.page.mouse.move(1, 1);
        // A name on two lines, which the actions stand over the first of alone: as tall as a mouse's (32px), and as an iPad's
        // with a trackpad (44, in a row with a finger's 12px over and under its words: WebKit cannot be asked for both
        // pointers here, so they are given to it). In threads of its own that never take a turn.
        const [from, two] = ["Vendor shortlist", TWO_LINES].map((title) => `document.querySelector('.col li.trw[data-row-id="${cmd("thread.create", { project, title, harness: "claude-code" }).result.output.row.id}"] > .row')`);
        await p.until(`!!${from}?.getClientRects().length && !!${two}?.getClientRects().length`);
        // Read first, so that its words keep their weight.
        await p.run(`(${two}.click(), true)`);
        await p.until(`${two}.hasAttribute('aria-current')`);
        for (const tall of [32, 44]) {
          await p.run(`(${from}.click(), true)`);
          await p.until(`${from}.hasAttribute('aria-current') && !${two}.hasAttribute('aria-current')`);
          const actions = `${two}.parentElement.querySelector(':scope > .ra')`;
          await p.run(`(${actions}.style.height = '${tall}px', ${actions}.style.setProperty('--ra-foot', '${tall === 44 ? 32 : 26}px'), ${two}.style.paddingBlock = '${tall === 44 ? "12px" : ""}', true)`);
          const seen = await pressed(two, async () => {
            await p.run(`__hold(() => { ${two}.click(); })`);
            const look = await p.run(LINES(two));
            // All of the second line: from the first's own foot.
            look.second = { ...look.second, top: look.first.top + look.first.height, height: look.second.top + look.second.height - look.first.top - look.first.height };
            const [words, open] = [await p.run(`${RGB}(getComputedStyle(${two}.querySelector('.one')).color)`), await p.run(`${RGB}(getComputedStyle(${MARK}).backgroundColor)`)];
            const ink = async (b) => p.run(inked((await p.page.screenshot({ clip: { x: b.left, y: b.top, width: b.width, height: b.height }, animations: "allow" })).toString("base64"), words, open));
            const icons = (v) => p.run(`(${actions}.querySelectorAll(':scope > .ib').forEach((b) => (b.style.visibility = '${v}')), true)`);
            const ground = (v) => p.run(`(${actions}.querySelector('[data-u-mark="plate"]').style.display = '${v}', true)`);
            // Each frame beside the same one with no ground under the actions, which says what there is to lose on either line. Never beside
            // another: the ground under the letters' edges goes from the pointer's tone to the mark's as it comes. (Nor
            // beside the row landed: one pixel to a pixel, words over a layer that moves are drawn a little thinner.)
            const [firsts, seconds, bares] = [[], [], []];
            for (const share of [0, 0.1, 0.3, 0.6]) {
              await p.run(`__seek(${share})`);
              await sleep(120);
              seconds.push(await ink(look.second));
              await icons("hidden");
              firsts.push(await ink(look.first));
              await ground("none");
              await sleep(120);
              bares.push({ first: await ink(look.first), second: await ink(look.second) });
              await ground("");
              await icons("");
            }
            await p.run(`__let()`);
            return { look, firsts, seconds, bares };
          });
          check(`a thread's row on two lines, ${tall}px of actions, ${at}: the second line is whole on every frame, the first cut where they stand`, seen.look.lines === 2 && Math.abs(seen.look.plate - tall) < 1 && seen.bares.every((b) => b.first > 0 && b.second > 10) && seen.firsts.every((n) => n === 0) && seen.seconds.every((n, i) => Math.abs(n - seen.bares[i].second) <= 2), seen);
          await p.run(`(${actions}.removeAttribute('style'), ${two}.style.paddingBlock = '', true)`);
          await p.page.mouse.move(1, 1);
        }
      }
      await p.close(`going somewhere ${at}`);
    }
  });

  // A long page of Settings lists its sections under its row; left, they go, and every row under them stands higher.
  await step("Settings, a long page left for the one under it", async () => {
    const p = await open("desktop");
    const MARK = `document.querySelector('[data-u-mark="mark"]')`;
    const ROWS = `[...document.querySelectorAll('.us-side .us-side-row')].filter((b) => b.getClientRects().length)`;
    await p.go({ project: null, screen: { kind: "settings-page", area: "projects", path: [project] } }, `document.querySelectorAll('.us-side-sub').length >= 4 && ${ROWS}.some((b) => b.hasAttribute('aria-current'))`);
    await p.run(`(window.__to = ${ROWS}[${ROWS}.findIndex((b) => b.hasAttribute('aria-current')) + 1], __to.scrollIntoView({ block: 'nearest' }), true)`);
    await sleep(300);
    const top = await p.run(`__to.getBoundingClientRect().top`);
    const { got } = await p.strip("settings long page", `__to.click();`, `(() => { const m = ${SHOWS(MARK)}, r = __to.getBoundingClientRect(); return m && { mark: m.top, row: r.top, subs: document.querySelectorAll('.us-side-sub').length }; })()`, { clip: `document.querySelector('.col')`, shares: [0, 0.1, 0.3, 0.6, 0.9999] });
    check("Settings, a long page left: its sections are gone from the first frame, and the mark lands on the row where that stands now", got.every((g) => g) && Math.abs(got.at(-1).mark - got.at(-1).row) <= 1 && got.every((g) => Math.abs(g.row - got[0].row) < 1) && top - got[0].row > 80, { top, got });
    await p.clean("Settings, a long page left");
    await p.close("Settings, a long page left");
  });

  // The ground under a row's actions ends at its first line's foot. Where that falls between two device pixels, as on a page
  // zoomed, no line may show across the name: beside the actions, and under them, it is as with none, wherever the row stands.
  await step("a name on two lines beside a sidebar, between device pixels", async () => {
    for (const scale of [0.9, 1.1, 1.25, 2.2]) {
      const p = await open("desktop", { scale });
      const [from, two] = ["Vendor shortlist", TWO_LINES].map((title) => `document.querySelector('.col li.trw[data-row-id="${cmd("thread.create", { project, title, harness: "claude-code" }).result.output.row.id}"] > .row')`);
      await p.go({ project, screen: { kind: "overview" } }, `!!${from}?.getClientRects().length && !!${two}?.getClientRects().length`);
      // Opened until it is read: its words lose their weight a moment after.
      for (let tries = 0; tries === 0 || (tries < 5 && (await p.run(`/new/.test(${two}.parentElement.dataset.reading ?? '')`))); tries++) {
        for (const row of [two, from]) await p.run(`(${row}.click(), true)`), await p.until(`${row}.hasAttribute('aria-current')`), await sleep(800);
      }
      const seen = [];
      for (const [tall, off] of [32, 44].flatMap((t) => [0, 0.25, 0.5, 0.75].map((o) => [t, o]))) {
        await p.run(`(${from}.click(), true)`);
        await p.until(`${from}.hasAttribute('aria-current') && !${two}.hasAttribute('aria-current')`);
        await p.clean(`a name on two lines at ${scale}`);
        // Both heights the actions have, and the row a part of a pixel down.
        await p.run(`(${two}.parentElement.querySelector(':scope > .ra').style.cssText = 'height:${tall}px;--ra-foot:${tall === 44 ? 32 : 26}px', ${two}.style.paddingBlock = '${tall === 44 ? "12px" : ""}', ${two}.parentElement.style.top = '${off}px', ${two}.scrollIntoView({ block: 'center' }), true)`);
        await p.run(LIST_STILL);
        const over = await p.over(two, 12);
        await p.run(`__hold(() => { ${two}.click(); })`);
        await p.run(`__seek(0.3)`);
        const G = `${two}.parentElement.querySelector('[data-u-mark="plate"]')`;
        const clips = await p.run(`(() => { const r = ${two}.getBoundingClientRect(), a = ${two}.parentElement.querySelector(':scope > .ra').getBoundingClientRect(), foot = Math.ceil(${two}.querySelector('.one').getBoundingClientRect().top + 20) + 1, x = Math.ceil(r.left); return [{ x, y: Math.floor(r.top), width: Math.floor(a.left - r.left) - 2, height: Math.ceil(r.height) + 1 }, { x, y: foot, width: Math.floor(r.width) - 1, height: Math.floor(r.bottom) - foot }]; })()`);
        const on = await p.run(`!!${G}`);
        // (Moved from under the mouse by the demo's own threads, it has no actions on it, and says nothing either.)
        if (!on || clips.some((c) => c.width <= 0 || c.height <= 0)) {
          await p.run(`__let()`);
          seen.push({ tall, off, over, on, moved: true, clips });
          await p.page.mouse.move(1, 1);
          continue;
        }
        // (Its icons, 28px and centred on the first line, are none of this.)
        await p.run(`(${two}.parentElement.querySelectorAll(':scope > .ra > .ib').forEach((b) => (b.style.visibility = 'hidden')), true)`);
        const shots = async () => {
          await sleep(120);
          const pics = [];
          for (const clip of clips) pics.push((await p.page.screenshot({ clip, animations: "allow" })).toString("base64"));
          return pics;
        };
        const most = async (a, b) => Math.max((await p.run(differ(a[0], b[0]))).n, (await p.run(differ(a[1], b[1]))).n);
        // (A row the demo's own threads moved meanwhile says nothing: with the ground again, it is as it was.)
        const grounded = await shots();
        await p.run(`(${G}.style.display = 'none', true)`);
        const bare = await shots();
        await p.run(`(${G}.style.display = '', true)`);
        const moved = (await most(grounded, await shots())) > 0;
        await p.run(`(${two}.parentElement.querySelectorAll(':scope > .ra > .ib').forEach((b) => (b.style.visibility = '')), true)`);
        await p.run(`__let()`);
        seen.push({ tall, off, over, on, moved, n: await most(grounded, bare) });
        await p.page.mouse.move(1, 1);
      }
      check(`a name on two lines at ${scale} device pixels to one: beside its actions, and under them, as with no ground there, wherever the row stands`, seen.filter((s) => !s.moved).length >= 6 && seen.every((s) => s.moved || (s.over && s.on && s.n === 0)), seen);
      await p.clean(`a name on two lines at ${scale}, the last`);
      await p.close(`a name on two lines at ${scale}`);
      for (const row of [from, two]) cmd("thread.archive", { thread: /data-row-id="([^"]+)"/.exec(row)[1] });
    }
  });

  await step("going somewhere, by the dock", async () => {
    for (const mode of ["ink", "paper"]) {
      const p = await open("phone", { mode });
      const tab = (t) => `document.querySelector('.u-dock [data-tab="${t}"]')`;
      await p.go({ project: null, screen: { kind: "none" } }, `!!${tab("needs")}`);
      await p.forget();
      const { n, got } = await p.strip(`dock ${mode}`, `${tab("needs")}.click();`, `(() => { const m = document.querySelector('[data-u-mark="mark"]'); if (!m) return null; const r = ${SHOWS("m")}, d = document.querySelector('.u-dock').getBoundingClientRect(); return { left: r.left - d.left, tall: r.height, top: r.top - d.top, bg: getComputedStyle(m).backgroundColor }; })()`, { clip: `document.querySelector('.u-dock')` });
      check(`dock ${mode}: the pill goes from Home to Inbox, 44px tall, 6px clear of the dock`, n > 0 && got.every((g) => g && Math.abs(g.tall - 44) < 0.5 && Math.abs(g.top - 6) < 0.5) && Math.abs(got[0].left - 6) < 1 && got.at(-1).left > 60 && got.every((g, i) => !i || g.left >= got[i - 1].left - 0.5), got);
      lawful(`dock ${mode}`, await p.seen());
      await p.clean(`dock ${mode}`);
      // As it lands, the pill on its way and the tab's own are one shape: no pixel of either end changes.
      for (const to of ["home", "needs"]) {
        await sleep(400);
        const r = await p.run(`(() => { const r = ${tab(to)}.getBoundingClientRect(); return { left: r.left, right: r.right, top: r.top, bottom: r.bottom }; })()`);
        // Each corner alone: the icon, the name and the count between them have their own motion.
        const ends = [r.left - 2, r.right - 20].flatMap((x) => [r.top, r.bottom - 22].map((y) => ({ x: Math.floor(x), y: Math.floor(y), width: 22, height: 22 })));
        const shoot = async () => {
          const got = [];
          for (const clip of ends) got.push((await p.page.screenshot({ clip, animations: "allow" })).toString("base64"));
          return got;
        };
        await p.run(`__hold(() => { ${tab(to)}.click(); })`);
        await p.run(`__seek(0.9999)`);
        const on = await p.run(`!!document.querySelector('[data-u-mark="mark"]')`);
        await sleep(150);
        const last = await shoot();
        await p.run(`__let()`);
        await p.until(`${CLEAN}.ok`, 3000);
        await sleep(400);
        const rest = await shoot();
        const off = await p.run(`(async () => { const read = async (d) => { const m = await createImageBitmap(await (await fetch('data:image/png;base64,' + d)).blob()); const c = document.createElement('canvas'); c.width = m.width; c.height = m.height; const x = c.getContext('2d'); x.drawImage(m, 0, 0); return x.getImageData(0, 0, m.width, m.height).data; }; const out = []; const all = ${J(last.map((l, i) => [l, rest[i]]))}; for (const [a, b] of all) { const [x, y] = [await read(a), await read(b)]; let n = 0; for (let i = 0; i < x.length; i += 4) if ([0, 1, 2].some((k) => Math.abs(x[i + k] - y[i + k]) > 6)) n++; out.push(n); } return out; })()`);
        check(`dock ${mode}, ${to}: a capsule on its way and at rest, no corner changes as it lands`, on && off.every((n) => n <= 3), { on, off });
      }
      await p.close(`dock ${mode}`);
    }
  });

  await step("a message sent", async () => {
    const p = await open("phone");
    const RTE = `document.querySelector('.th form.comp .rte')`;
    await p.go({ project, screen: { kind: "thread", id: threads.at(-1) } }, `!!${RTE}`);
    await p.press(RTE);
    // The tap puts the keyboard up on a device; here the field is given the focus the tap asked for.
    await p.run(`(${RTE}.focus(), true)`);
    // Into no turn: held at the top, its own entrance (`me-in`), nothing of the engine's. Into the turn that then runs:
    // at the end, its bubble grows.
    await p.page.keyboard.type("show me a long stream 600");
    await p.until(`!${RTE}.hasAttribute('data-empty')`, 3000);
    await p.forget();
    await p.press(`document.querySelector('.th form.comp .snd')`);
    await p.until(`!!document.querySelector('.th .msgs > article.me.me-in')`, 5000).catch(() => null);
    await sleep(500);
    const top = await p.seen();
    check("sent: held at the top, the engine plays nothing on it", !top.some((a) => /\bme\b/.test(a.on)), top);
    await p.run(`(${RTE}.focus(), true)`);
    await p.page.keyboard.type("Ship it when it is green.");
    await p.until(`!${RTE}.hasAttribute('data-empty')`, 3000);
    await p.forget();
    await p.press(`document.querySelector('.th form.comp .snd')`);
    await p.until(`window.__n9d.some((a) => /\\bme-b\\b/.test(a.on))`, 5000).catch(() => null);
    await sleep(500);
    const seen = await p.seen();
    check("sent: the bubble grows once", seen.filter((a) => /\bme\b/.test(a.on)).length === 1, seen);
    lawful("sent", seen);
    await p.clean("sent");
    await p.close("sent");
  });

  await step("less motion", async () => {
    const p = await open("phone", { reduced: true });
    const MORE = `document.querySelector('.u-dock [data-tab="more"]')`;
    await p.go({ project: null, screen: { kind: "none" } }, `!!${MORE}`);
    await p.press(MORE);
    await p.until(`!!document.querySelector('.u-more .u-more-b')`, 5000);
    await p.run(`(document.querySelector('.u-more .u-sheet-x').click(), true)`);
    await sleep(60);
    check("less motion: nothing plays, no picture is made", (await p.seen()).length === 0 && (await p.run(`document.querySelectorAll('[data-u-leave], [data-u-glide]').length`)) === 0, await p.seen());
    const KIT = visible(".u-switch:not(:disabled, [aria-disabled='true'])");
    await p.go({ project: null, screen: { kind: "settings-page", area: "notifications" } }, `!!${KIT}`);
    const t = await p.run(`(() => { const s = ${KIT}; return [getComputedStyle(s.querySelector('i')).transitionDuration, getComputedStyle(s.querySelector('i'), '::after').content]; })()`);
    check("less motion: a switch has no stretch and no spring", t[1] === "none" && t[0].split(",").every((d) => parseFloat(d) <= 0.12), t);
    await p.close("less motion");
  });
} finally {
  await browser.close().catch(() => {});
  demo.kill("SIGTERM");
  await sleep(500);
  rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
}
const bad = checks.filter((c) => !c.ok);
writeFileSync(join(OUT, `${ENGINE}.json`), J({ engine: ENGINE, checks }, null, 1));
console.log(`N9D_MOTION ${ENGINE}: ${checks.length - bad.length} of ${checks.length} checks pass${failed.length ? `; not run to the end: ${failed.join(", ")}` : ""}`);
process.exit(bad.length ? 1 : 0);
