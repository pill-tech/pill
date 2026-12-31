// Adding an API provider and picking its models, in pictures and as it is used: the setup guide's (a provider for Pi: the
// list, a custom one, its key checked, refused, a model asked for by ID, the sheet and what each state of it says), and
// Settings' (added for Pi, for none in particular, a provider's own page and its Edit). Each step is pressed for real on
// a real hub (demo/run.mjs) whose providers and models.dev are stand-ins on this machine (provider-stand-in.mjs), and
// what the hub was left with is read back.
//
//   CHROME=… node test/provider-picker-shots.mjs <folder> [part…]      parts: guide sources legacy settings switches older
//
// Writes <folder>/*.png and manifest.json; exits 1 when a check failed.

import { execFile, execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { openApp } from "./browser.mjs";
import { many, routerStandIn, standIns } from "./provider-stand-in.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "shots/provider-picker");
const parts = process.argv.slice(3);
mkdirSync(out, { recursive: true });
const wait = (ms = 300) => new Promise((r) => setTimeout(r, ms));
const DESK = { name: "desktop", width: 1440, height: 900 };
const TABLET = { name: "tablet", width: 834, height: 1194, finger: true };
const PHONE = { name: "phone", width: 390, height: 844, finger: true };
const WIDE = { name: "landscape", width: 1194, height: 834, finger: true };
const SIDE = { name: "phone-side", width: 844, height: 390, finger: true };
/** How much of a phone its keyboard takes. */
const KEYS = 336;
const FULL = [DESK, TABLET, PHONE].flatMap((d) => ["dark", "light"].map((theme) => ({ d, theme })));
const isPair = ({ d, theme }) => (d === DESK && theme === "dark") || (d === PHONE && theme === "light");
const failures = [];
/** How long each capsule took to come to rest, for what a wait must allow. */
const rests = [];
const manifest = [];
const ok = (what, yes) => {
  if (yes) return;
  failures.push(what);
  console.log(`FAIL ${what}`);
};

const stand = await standIns();

/** A hub that offers its track's features and `features` over them (`-<id>` takes one off), its page, and what is done to both. */
async function world(features, run) {
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: features, PILL_MODELS_DEV_URL: stand.dev });
  const app = await openApp({ bare: true, width: 1440, height: 900, hover: true, scale: 2, webgl: true, quiet: true, listen: true });
  const took = (name, text) => {
    const got = JSON.parse(text);
    if (got.ok === false) throw new Error(`${name}: ${J(got).slice(0, 400)}`);
  };
  const cmd = (name, args) => took(name, execFileSync(HUB, ["cmd", name, J(args), "--data", app.hub], { stdio: ["ignore", "pipe", "pipe"], timeout: 60_000 }).toString());
  /** One the hub answers only once a stand-in here has: this process must stay free to serve it. */
  const ask = async (name, args) => {
    const { stdout } = await promisify(execFile)(HUB, ["cmd", name, J(args), "--data", app.hub], { timeout: 60_000 }).catch((e) => { throw new Error(`${name}: ${e.stderr || e.stdout || e.message}`.slice(0, 600)); });
    took(name, stdout);
  };
  const rows = (kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", app.hub], { maxBuffer: 1 << 28 }).toString()).result.map((r) => r.row);
  const settle = async (what, yes, ms = 15_000) => {
    for (let t = 0; t < ms; t += 200) {
      if (yes()) return true;
      await wait(200);
    }
    ok(`never settled: ${what}`, false);
    return false;
  };
  let at = FULL[0];
  const w = {
    app, cmd, ask, rows, settle,
    get at() { return at; },
    routing: () => rows("workspace")[0]?.routing ?? {},
    /** The workspace as a new one: no provider of a member's, and `added` harnesses alone. */
    reset(added = []) {
      for (const h of rows("harness").filter((x) => x.state !== "available")) cmd("harness.remove", { harness: h.name });
      for (const a of rows("account").filter((x) => x.api)) cmd("api_provider.remove", { name: a.name });
      for (const name of added) cmd("harness.add", { name, version: "latest" });
    },
    async frame(next) {
      at = next;
      const { d } = next;
      await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: d.width <= 600 });
      await app.send("Emulation.setTouchEmulationEnabled", d.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      const m = (name, value) => ({ name, value });
      const pointer = d.finger ? [m("hover", "none"), m("pointer", "coarse"), m("any-hover", "none"), m("any-pointer", "coarse")] : [m("hover", "hover"), m("pointer", "fine")];
      await app.send("Emulation.setEmulatedMedia", { features: [...pointer, m("prefers-reduced-motion", "reduce")] });
    },
    async open(hash, ready) {
      await app.send("Page.navigate", { url: "about:blank" });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${at.theme === "light" ? "paper" : "ink"}${hash}` });
      await app.until(`typeof __pill !== 'undefined' && (${ready})`, 40_000);
      await app.run(`document.fonts.ready.then(() => true)`);
      await wait(700);
    },
    click: async (what, then) => {
      await app.until(`!!${what}`, 15_000).catch(() => { throw new Error(`nothing to press: ${what}`); });
      await app.run(`(${what}.scrollIntoView({ block: 'nearest' }), ${what}.click(), true)`);
      if (then) await app.until(then, 40_000);
    },
    /** The first two rows ticked, one press after the other. */
    async two() {
      const had = Number(/^\d+/.exec(await app.run(count))?.[0] ?? 0);
      for (const i of [0, 1]) {
        await w.click(`document.querySelectorAll('.am-row')[${i}]`);
        await wait(120);
      }
      const now = await app.run(count);
      ok(`two more are ticked (${had}, then ${now})`, now.startsWith(`${had + 2} selected`));
    },
    /** Typed into the field a label names. */
    fill: async (label, text) => {
      const field = `[...document.querySelectorAll('.stf .stfr')].find((r) => r.querySelector('.kl')?.textContent.trim() === ${J(label)})?.querySelector('input')`;
      await app.until(`!!${field}`, 10_000).catch(() => { throw new Error(`no field ${label}`); });
      await app.run(`(${field}.focus(), ${field}.select(), true)`);
      if (text) await app.send("Input.insertText", { text });
    },
    key: async (key, code = key, vk = { Enter: 13, Tab: 9, Escape: 27, ArrowDown: 40, " ": 32 }[key]) => {
      await app.send("Input.dispatchKeyEvent", { type: key === "Enter" || key === " " ? "keyDown" : "rawKeyDown", key, code, windowsVirtualKeyCode: vk, ...(key === "Enter" ? { text: "\r" } : key === " " ? { text: " " } : {}) });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key, code, windowsVirtualKeyCode: vk });
    },
    /** The keyboard up, as a phone's is: what can be seen is shorter, and the window is not. */
    async keys(up) {
      await app.run(up
        ? `(() => { Object.defineProperty(visualViewport, 'height', { configurable: true, get: () => innerHeight - ${KEYS} }); visualViewport.dispatchEvent(new Event('resize')); const k = document.createElement('div'); k.id = 'sim-kb'; k.setAttribute('popover', 'manual'); k.textContent = 'keyboard (simulated)'; k.style.cssText = 'position:fixed;inset:auto 0 0 0;width:100%;height:${KEYS}px;margin:0;padding:0;border:0;background:#9a9da3;display:grid;place-items:center;font:600 13px system-ui;color:#2a2b2e;pointer-events:none'; document.body.append(k); k.showPopover(); return true; })()`
        : `(() => { document.getElementById('sim-kb')?.remove(); delete visualViewport.height; visualViewport.dispatchEvent(new Event('resize')); return true; })()`);
      await app.until(`document.documentElement.hasAttribute('data-u-kb') === ${up}`, 5000);
    },
    /** The guide's capsule drawn and at rest: its canvas there, then two pictures of its room alike, half a second apart. */
    async rest(what) {
      if (!(await app.run(`!!document.querySelector('.ofl-main .ofl-room, .ofl-main')`))) return;
      await app.until(`!!document.querySelector('.ofl-cv[data-on]')`, 30_000).catch(() => ok(`${what}: the capsule was never drawn`, false));
      const clip = await app.run(`(() => { const r = (document.querySelector('.ofl-room') ?? document.querySelector('.ofl-main')).getBoundingClientRect(); return { x: Math.max(0, r.left), y: Math.max(0, r.top), width: Math.max(1, Math.min(innerWidth, r.right) - Math.max(0, r.left)), height: Math.max(1, Math.min(innerHeight, r.bottom) - Math.max(0, r.top)), scale: 0.5 }; })()`);
      const look = async () => (await app.send("Page.captureScreenshot", { format: "png", clip })).data;
      // A sheet over the room may have the focus in its field, and a caret blinks as often as this looks.
      const caret = (to) => app.run(`(document.activeElement?.style?.setProperty('caret-color', ${J(to)}), true)`);
      await caret("transparent");
      const from = Date.now();
      try {
        let was = await look();
        for (let same = 0; same < 2; ) {
          await wait(500);
          const now = await look();
          same = now === was ? same + 1 : 0;
          was = now;
          if (Date.now() - from > 45_000) return void ok(`${what}: the capsule never came to rest`, false);
        }
        rests.push(Date.now() - from);
      } finally {
        await caret("");
      }
    },
    /** The picture, and what any screen here must hold to. `look`: brought to the middle first; none, as the app leaves the page. */
    async shot(name, look) {
      if (look) await app.run(`(${look}?.scrollIntoView({ block: 'center' }), true)`);
      await wait(450);
      await w.rest(`${name} ${at.d.name} ${at.theme}`);
      const file = `${name}-${at.d.name}-${at.theme}.png`;
      writeFileSync(join(out, file), Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
      const f = await app.run(FACTS);
      manifest.push({ file, ...f });
      ok(`${file}: the page never scrolls sideways`, !f.overflow);
      ok(`${file}: every target 44 under a finger (${f.small.join(", ")})`, !f.small.length);
      ok(`${file}: every control a pill (${f.square.join(", ")})`, !f.square.length);
      ok(`${file}: no words cut (${f.cut.join(", ")})`, !f.cut.length);
      ok(`${file}: words stand apart (${f.joined.join(", ")})`, !f.joined.length);
      ok(`${file}: a hint under its field's name, on its edge (${f.off.join(", ")})`, !f.off.length);
      ok(`${file}: a section's count on its name's line (${f.low.join(", ")})`, !f.low.length);
      ok(`${file}: a harness's model rows at least 48 high and apart (${f.near.join(", ")})`, !f.near.length);
      if (/^(19|24|26a)-/.test(name) && at.d.width > 600) ok(`${file}: a harness's model rows were there to measure (${f.models})`, f.models >= (name.startsWith("24-") ? 1 : 2));
    },
    errors: () => app.said?.filter?.((s) => s.level === "error").map((s) => s.text) ?? [],
  };
  try {
    await run(w);
  } catch (e) {
    const file = `failed-${features.replace(/[^a-z_]+/g, "-")}.png`;
    writeFileSync(join(out, file), Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
    ok(`${features} at ${at.d.name} ${at.theme}: ${e.message}`, false);
  } finally {
    await app.close();
  }
}

const FACTS = `(() => {
  const root = document.querySelector('.am-sh') ?? document.querySelector('.onb .onb-ck .onb-real') ?? document.querySelector('.onb .onb-hr.open') ?? document.querySelector('.onb .onb-hr[data-harness="pi"]') ?? document.querySelector('.us-page') ?? document.body;
  const vis = (e) => { const b = e.getBoundingClientRect(); return b.width > 1 && b.height > 1 && getComputedStyle(e).visibility !== 'hidden'; };
  const text = (e) => (e.getAttribute('aria-label') || e.textContent).trim().replace(/\\s+/g, ' ').slice(0, 40);
  const all = [...root.querySelectorAll('button, input:not([type=hidden]), select')].filter(vis).filter((e) => !e.closest('[inert]'));
  const small = matchMedia('(pointer: coarse)').matches ? all.filter((e) => { const box = e.closest('.fld, .am-field') ?? (e.matches('[role=switch]') ? e.closest('.u-row') : e) ?? e; return box.getBoundingClientRect().height < 43.5; }).map(text) : [];
  const square = all.filter((e) => e.matches('button') && !e.matches('.onb-hb, .u-row')).filter((e) => { const s = getComputedStyle(e); return s.backgroundColor !== 'rgba(0, 0, 0, 0)' && parseFloat(s.borderTopLeftRadius) < Math.min(e.getBoundingClientRect().height / 2 - 1, 18) - 4; }).map(text);
  const cut = [...root.querySelectorAll('.u-btn > span, .btn, .kl, .stfh, .ms-tok, .onb-prst')].filter(vis).filter((e) => e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).display !== 'inline').map(text);
  // Words run together, and a hint not on its field's own edge.
  const joined = [...root.querySelectorAll('.ms-says, .am-known')].filter(vis).flatMap((l) => { const k = [...l.children].filter(vis).filter((e) => !e.matches('.ms-saving')).map((e) => e.getBoundingClientRect()); return k.slice(1).flatMap((b, i) => (Math.abs(b.top - k[i].top) < 4 && b.left - k[i].right < 6 ? [text(l)] : [])); });
  const off = [...root.querySelectorAll('.ilb')].filter((l) => l.querySelector('.stfh')).filter((l) => { const [n, h] = ['.kl', '.stfh'].map((q) => l.querySelector(q).getBoundingClientRect()); return Math.abs(n.left - l.getBoundingClientRect().left) > 1 || Math.abs(n.left - h.left) > 1 || h.top < n.bottom - 2; }).map(text);
  // A section's count, on its name's own line.
  const mid = (e) => { const r = document.createRange(); r.selectNodeContents(e); const b = r.getBoundingClientRect(); return (b.top + b.bottom) / 2; };
  const low = [...root.querySelectorAll('.pr-adds')].filter((s) => s.querySelector(':scope > h2') && s.querySelector(':scope > .u-set-note')).filter((s) => Math.abs(mid(s.querySelector(':scope > h2')) - mid(s.querySelector(':scope > .u-set-note'))) > 1.5).map((s) => text(s.querySelector(':scope > .u-set-note')));
  // A harness's model rows on a wide page: each at least 48 high, and 48 from the next, so a name reads with its own ID.
  const models = document.documentElement.dataset.uAt === 'desk' ? [...root.querySelectorAll('.u-set-col .u-list > li[data-model] > .u-toggle')].filter(vis).map((e) => ({ what: text(e), box: e.getBoundingClientRect() })) : [];
  const near = models.filter(({ box }, i) => box.height < 47.5 || (i && box.top - models[i - 1].box.top < 47.5)).map(({ what, box }) => what + ' ' + box.height);
  const at = document.activeElement;
  return { overflow: document.documentElement.scrollWidth > innerWidth + 1, small, square, cut, joined, off, low, near, models: models.length, focus: at ? (at.id || at.className || at.tagName) + ' ' + text(at) : '' };
})()`;

const BIG = 240;
const PI = `document.querySelector('.onb .onb-hr[data-harness="pi"]')`;
const PAGE = `document.querySelector('.us-page')`;
const SHEET = `document.querySelector('.am-sh')`;
const btn = (within, words) => `[...(${within}?.querySelectorAll('button') ?? [])].find((b) => b.textContent.trim() === ${J(words)})`;
const preset = (id) => `document.querySelector('.acx-preset[data-preset="${id}"] button')`;
const says = (within, re) => `${re}.test(${within}?.innerText ?? '')`;
const count = `document.querySelector('.am-counts')?.innerText.trim()`;
const row = (words) => `[...document.querySelectorAll('.am-row')].find((r) => r.querySelector('.am-n').textContent.trim() === ${J(words)})`;

async function guide(w, harness = "pi") {
  w.reset([harness]);
  const r = `document.querySelector('.onb .onb-hr[data-harness="${harness}"]')`;
  // The two suggested come once the machines have said what they have: a moment after the rest.
  await w.open("#/onboarding/harnesses", `!!${r} && ['claude-code', 'codex'].every((h) => !!document.querySelector('.onb .onb-hr[data-harness="' + h + '"]'))`);
  await w.app.run(`(${r}.classList.contains('open') || ${r}.querySelector('.onb-hb').click(), true)`);
  await w.app.until(`${r}.classList.contains('open')`, 10_000);
}
const custom = async (w, within, mode, name = "Acme") => {
  await w.click(preset("custom"), `!!document.querySelector('.stf')`);
  await w.fill("Name", name);
  await w.fill("Base URL", stand.url(mode));
  await w.fill("API key", "demo-key");
};
const search = async (w, text) => {
  await w.app.run(`(document.querySelector('.am-q').focus(), document.querySelector('.am-q').select(), true)`);
  await w.app.send("Input.insertText", { text });
};

const PARTS = {
  guide: () =>
    world("provider_model_picker", async (w) => {
      for (const at of FULL) {
        const pair = isPair(at);
        await w.frame(at);
        await guide(w);
        await w.click(btn(PI, "Add provider"), `!!${preset("custom")}`);
        ok("Pi is offered all six", (await w.app.run(`document.querySelectorAll('.onb .acx-preset').length`)) === 6);
        await w.shot("01-guide-pi-providers", PI);
        await custom(w, PI, "slow");
        ok("no harness is asked for, nor models, nor what they can do", !(await w.app.run(says(PI, "/Harnesses|Default for|Capabilities|^Models$/m"))));
        ok("Pi is never offered Gemini's format", !(await w.app.run(`${PI}.querySelector('select')?.innerText.includes('Gemini')`)));
        await w.shot("02-guide-pi-custom", PI);
        await w.click(btn(PI, "Back"), `!!${preset("custom")}`);
        await custom(w, PI, "slow");
        if (pair) {
          await w.click(btn(PI, "Add"), says(PI, "/Checking key/"));
          await w.shot("03-guide-pi-checking", PI);
          await w.app.until(`!!${SHEET}`, 30_000);
          await w.key("Escape");
          await guide(w);
          await w.click(btn(PI, "Add provider"), `!!${preset("custom")}`);
          await custom(w, PI, "deny");
          await w.click(btn(PI, "Add"), says(PI, "/turned this key down/"));
          // As the app leaves the page, its scroll never set here: the message by its field, and the buttons in sight.
          await wait(300);
          const near = await w.app.run(`(() => { const why = [...${PI}.querySelectorAll('.acx-fw')].find((e) => e.innerText.trim()); const fld = why.previousElementSibling.querySelector('.fld'); const go = ${btn(PI, "Add")}; const b = go.getBoundingClientRect(); return { gap: Math.round(why.getBoundingClientRect().top - fld.getBoundingClientRect().bottom), hit: go.contains(document.elementFromPoint(b.left + b.width / 2, b.bottom - 3)), foot: innerHeight - b.bottom }; })()`);
          ok(`refused, the message is 6 under its field (${J(near)})`, near.gap >= 4 && near.gap <= 8);
          ok(`and Add is in sight, clear of the foot (${J(near)})`, near.hit && (at.d !== PHONE || near.foot >= 100));
          await w.shot("04-guide-pi-refused");
        }
        await w.fill("Base URL", stand.url("nolist"));
        await w.click(btn(PI, "Add"), says(PI, "/Model ID/"));
        await wait(200);
        ok("the model asked for has the focus", await w.app.run(`/-m$/.test(document.activeElement?.getAttribute('aria-labelledby') ?? '')`));
        await w.shot("05-guide-pi-model-id", PI);
        await w.fill("Model ID", "llama-4-70b");
        await w.click(btn(PI, "Add"), `!!${PI} && !${PI}.classList.contains('open')`);
        ok("a provider with no list is ready on the model named, with no sheet", (await w.app.run(says(PI, "/1 model/"))) && !(await w.app.run(`!!${SHEET}`)));
        // The whole of it: added, two picked, ready, on to the next.
        await guide(w);
        await w.click(btn(PI, "Add provider"), `!!${preset("custom")}`);
        await custom(w, PI, "big");
        await w.click(btn(PI, "Add"), `document.querySelectorAll('.am-row').length > 20`);
        await w.settle("models.dev filled in", () => rows240(w), 20_000);
        await w.app.until(`!!${row("Claude Opus 5.6")}`, 15_000);
        ok("Pi is on the provider before any is picked", w.routing().harnesses?.pi?.provider === "Acme");
        ok("Done waits for one", (await w.app.run(`${btn(SHEET, "Done")}.getAttribute('aria-disabled')`)) === "true");
        ok("under a finger no field has the focus", !at.d.finger || !(await w.app.run(`document.activeElement?.matches('input')`)));
        for (const name of ["Claude Haiku 5.5", "Claude Opus 5.6", "Claude Sonnet 5.6"]) {
          await w.click(row(name));
          await wait(120);
        }
        ok(`three are ticked (${await w.app.run(count)})`, /^3 selected/.test(await w.app.run(count)));
        await w.shot("06-guide-sheet");
        if (at.d === PHONE) {
          await w.app.run(`(document.documentElement.style.setProperty('--u-safe-b', '34px'), true)`);
          await w.shot("06b-guide-sheet-pwa");
          const foot = await w.app.run(`innerHeight - ${btn(SHEET, "Done")}.getBoundingClientRect().bottom`);
          ok(`Done is clear of the home indicator (${foot})`, foot >= 34);
          await w.app.run(`(document.documentElement.style.removeProperty('--u-safe-b'), true)`);
        }
        if (at.d === TABLET) {
          await w.frame({ d: WIDE, theme: at.theme });
          await w.shot("06c-guide-sheet");
          await w.frame(at);
        }
        ok("how a model is paid for is said on no row where all are one way", !(await w.app.run(`[...document.querySelectorAll('.am-row')].some((r) => /\\bAPI\\b/.test(r.innerText))`)));
        if (at.d === PHONE) {
          await w.frame({ d: SIDE, theme: at.theme });
          await wait(400);
          const whole = await w.app.run(`(() => { const l = document.querySelector('.am-list').getBoundingClientRect(); return [...document.querySelectorAll('.am-row')].filter((r) => { const b = r.getBoundingClientRect(); return b.top >= l.top - 1 && b.bottom <= l.bottom + 1; }).length; })()`);
          ok(`on its side a phone shows two whole rows at least (${whole})`, whole >= 2);
          ok("on its side the sheet has no grab bar", await w.app.run(`getComputedStyle(document.querySelector('.am-sh > .u-grab')).display === 'none'`));
          await w.shot("06d-guide-sheet-side");
          await w.frame(at);
          await wait(400);
        }
        await search(w, "llama-4-70");
        await w.app.until(`!!${row("Llama 4 70B")} && !!${row('Add "llama-4-70"')}`, 10_000);
        ok("what is ticked stays through a search", !!(await w.app.run(`!!${row("Claude Haiku 5.5")}`)));
        const order = `[...document.querySelectorAll('.am-rows .am-sec-n, .am-rows .am-n')].map((e) => e.textContent.trim())`;
        const parts = await w.app.run(order);
        ok(`models.dev first, the typed ID, then what is ticked (${parts})`, parts[0] === "models.dev" && parts.indexOf('Add "llama-4-70"') < parts.indexOf("Selected") && parts.indexOf("Selected") < parts.indexOf("Claude Haiku 5.5"));
        await w.shot("07-guide-sheet-models-dev");
        // Ticked where they stand: neither moves from under the hand.
        await w.click(row("Llama 4 70B"));
        await w.click(row('Add "llama-4-70"'));
        await wait(200);
        ok("a row ticked stays where it is until something else is typed", (await w.app.run(order)).join() === parts.join());
        await w.shot("07a-guide-sheet-ticked");
        if (at.d === PHONE) {
          await w.app.run(`(document.querySelector('.am-q').focus(), true)`);
          await w.keys(true);
          await wait(400);
          const first = await w.app.run(`(() => { const b = document.querySelector('.am-row').getBoundingClientRect(); return b.top >= 0 && b.bottom <= innerHeight - ${KEYS}; })()`);
          ok("with the keyboard up the first answer is in sight over five ticked", first);
          await w.shot("07b-guide-sheet-keyboard");
          await w.keys(false);
        }
        await w.click(row("Llama 4 70B"));
        await w.click(row('Add "llama-4-70"'));
        await search(w, "claude");
        await wait(300);
        await w.click(btn(SHEET, "Done"), `!${SHEET} && !${PI}.classList.contains('open')`);
        await w.settle("the three are on for Pi", () => Object.values(w.routing().harness_models?.pi?.["api:Acme"] ?? {}).filter(Boolean).length === 3);
        await w.app.until(`document.activeElement?.textContent.trim() === 'Continue'`, 5000).catch(() => ok("the focus is on Continue", false));
        await w.app.until(says(PI, "/3 models[\\s\\S]*Ready/"), 10_000);
        await w.shot("11-guide-pi-ready");
        ok("no other harness was asked about or changed", Object.keys(w.routing().harnesses ?? {}).join() === "pi");
        // None picked: its row says so, and offers them.
        await guide(w);
        await w.click(btn(PI, "Add provider"), `!!${preset("custom")}`);
        await custom(w, PI, "big");
        await w.click(btn(PI, "Add"), `document.querySelectorAll('.am-row').length > 20`);
        await w.key("Escape");
        await w.app.until(`!${SHEET}`, 5000);
        await w.app.until(says(PI, "/Acme[\\s\\S]*0 models/"), 10_000);
        ok("its provider leads, with no row called Provider", !(await w.app.run(says(PI, "/^(Provider|Models)$/m"))));
        ok("not ready with no model on", !(await w.app.run(says(PI, "/Ready/"))));
        await w.shot("09-guide-pi-none", PI);
        // Opened again, it is the sheet it was: Done, its filters, and Close with the focus under a finger.
        await w.click(btn(PI, "Add models"), `document.querySelectorAll('.am-row').length > 20`);
        ok("the guide's sheet is the same one each time", (await w.app.run(`!!${btn(SHEET, "Done")} && !${btn(SHEET, "Cancel")} && document.querySelectorAll('.am-filters button').length > 1`)) && (!at.d.finger || !(await w.app.run(`document.activeElement?.matches('input')`))));
        await w.key("Escape");
        await w.app.until(`!${SHEET}`, 5000);
        await w.click(`${PI}.querySelector('.onb-hb')`);
        await w.shot("09b-guide-pi-none-closed", PI);
        if (pair) {
          for (const [mode, name, re, ms] of [["hang", "08a-guide-sheet-looking", "/Looking for models/", 15_000], ["fail", "08b-guide-sheet-failed", "/Couldn't list models/", 30_000]]) {
            await guide(w);
            await w.click(btn(PI, "Add provider"), `!!${preset("custom")}`);
            await custom(w, PI, mode);
            await w.click(btn(PI, "Add"), `!!${SHEET}`);
            await w.app.until(says(SHEET, re), ms);
            await w.shot(name);
            await w.key("Escape");
          }
          await guide(w, "claude-code");
          const CC = `document.querySelector('.onb .onb-hr[data-harness="claude-code"]')`;
          await w.click(btn(CC, "Use an API key"), `!!${preset("custom")}`);
          ok("Claude is offered its four", (await w.app.run(`[...document.querySelectorAll('.onb .acx-preset')].map((l) => l.dataset.preset).join()`)) === "anthropic,openrouter,opencode,custom");
          await w.shot("12-guide-claude-providers", CC);
        }
      }
      ok("nothing typed reached models.dev", stand.searched.every((u) => u === "/api.json"));
    }),

  // Several sources on: a second provider joins the first.
  sources: () =>
    world("provider_model_picker,multi_source_harnesses", async (w) => {
      for (const at of FULL.filter(isPair)) {
        await w.frame(at);
        await guide(w);
        for (const [mode, name] of [["big", "Acme"], ["forty", "Birch"]]) {
          await w.app.run(`(${PI}.classList.contains('open') || ${PI}.querySelector('.onb-hb').click(), true)`);
          await w.click(btn(PI, "Add provider"), `!!${preset("custom")}`);
          await custom(w, PI, mode, name);
          await w.click(btn(PI, "Add"), `document.querySelectorAll('.am-row').length > 20`);
          await w.two();
          await w.click(btn(SHEET, "Done"), `!${SHEET}`);
          await wait(800);
        }
        ok(`the second provider keeps the first (${J(w.routing().harness_sources?.pi)})`, w.routing().harness_sources?.pi?.providers?.join() === "Acme,Birch");
        const row = `document.querySelector('.ms-src li[data-source="api:Acme"]')`;
        await w.open("#/settings/models/pi", `!!${row}`);
        ok("a custom source says its host and format", (await w.app.run(`[...${row}.querySelectorAll('.ms-tok')].map((t) => t.textContent.trim()).join(' ')`)) === `${new URL(stand.url("big")).host} OpenAI Responses`);
        await w.shot("21-settings-sources", row);
        await w.open("#/onboarding/harnesses", `!!${PI}`);
        await w.app.run(`(${PI}.classList.contains('open') || ${PI}.querySelector('.onb-hb').click(), true)`);
        await w.app.until(`${PI}.querySelectorAll('[data-source] [role=switch]').length === 2`, 10_000);
        await w.shot("10-guide-pi-two-providers", PI);
      }
    }),

  // The guide as it was, and both Agent steps, which draw the same way in.
  legacy: async () => {
    for (const [features, name] of [["-onboarding_flow,provider_model_picker", "legacy"], ["provider_model_picker", "flow"]])
      await world(features, async (w) => {
        for (const at of FULL.filter(isPair)) {
          await w.frame(at);
          if (name === "legacy") {
            await guide(w);
            await w.click(btn(PI, "Add provider"), `!!${preset("custom")}`);
            await w.shot("18a-legacy-guide-providers", PI);
          }
          w.reset(["pi"]);
          await w.open("#/onboarding/agent", `!!document.querySelector('.onb .onb-ck .onb-real')`);
          await w.click(btn(`document.querySelector('.onb .onb-ck')`, "Add provider"), `!!${preset("custom")}`);
          await custom(w, "", "big");
          ok("the Agent step names what waits", await w.app.run(says(`document.querySelector('.onb .onb-ck')`, "/Pi added, not set up/")));
          await w.shot(name === "legacy" ? "18b-legacy-agent" : "18c-flow-agent", `document.querySelector('.onb .stf')`);
        }
      });
  },

  settings: () =>
    world("provider_model_picker", async (w) => {
      for (const at of FULL) {
        const pair = isPair(at);
        await w.frame(at);
        w.reset(["pi", "codex"]);
        await w.open("#/settings/models/pi", `!!${btn(PAGE, "Add provider")}`);
        await w.click(btn(PAGE, "Add provider"), `location.hash === '#/settings/models/pi/add' && !!${preset("custom")}`);
        ok("its title names Pi", (await w.app.run(`document.querySelector('.us-page #us-t')?.textContent.trim()`)) === "Add provider to Pi");
        await custom(w, PAGE, "forty");
        await w.shot("13-settings-add-to-pi");
        await w.click(btn(PAGE, "Add"), `!!${SHEET} && document.querySelectorAll('.am-row').length > 20`);
        ok("the sheet is over Pi's own page", (await w.app.run(`location.hash`)) === "#/settings/models/pi");
        if (pair) await w.shot("14-settings-sheet");
        // Closed with none ticked: Pi's page keeps the way back to it.
        await w.key("Escape");
        await w.app.until(`!${SHEET} && !!${btn(PAGE, "Add models")}`, 10_000);
        ok("with none on it says so, and never 0 of 0", (await w.app.run(says(PAGE, "/No model is on/"))) && !(await w.app.run(says(PAGE, "/0 of 0/"))));
        await w.shot("26-settings-pi-none-on", btn(PAGE, "Add models"));
        await w.click(btn(PAGE, "Add models"), `document.querySelectorAll('.am-row').length > 20`);
        await w.app.until(`!!${row("Claude Haiku 5.5")} && !!${row("Claude Opus 5.6")}`, 20_000);
        for (const name of ["Claude Haiku 5.5", "Claude Opus 5.6"]) await w.click(row(name));
        await w.click(btn(SHEET, "Apply"), `!${SHEET}`);
        await w.app.until(says(PAGE, "/2 of 2 on/"), 10_000);
        ok("its models go by the sheet's names", await w.app.run(says(PAGE, "/Claude Haiku 5\\.5/")));
        await w.shot("26a-settings-pi-models", btn(PAGE, "Add models"));
        ok("Codex was left as it was", !w.routing().harnesses?.codex);
        // Its own page: a switch at the foot stays under the thumb. Four on, as it opens.
        for (const model of ["atlas-1-chat", "birch-1-chat", "kimi-k3"]) w.cmd("account.set_model", { account: "Acme", model, enabled: true });
        await w.open("#/settings/models/provider/Acme", `document.querySelectorAll('.acx-ml .acx-m').length === 40`);
        const last = `[...document.querySelectorAll('.acx-ml .acx-m')].at(-1)`;
        await w.app.run(`(${last}.scrollIntoView({ block: 'center' }), true)`);
        await wait(300);
        ok("three are on", await w.app.run(says(PAGE, "/3 of 40 on/")));
        const before = await w.app.run(`${last}.innerText.split('\\n')[0]`);
        const top = await w.app.run(`${last}.getBoundingClientRect().top`);
        const moved = await w.app.run(`(() => { const s = ${last}.querySelector('[role=switch]'); s.click(); return new Promise((r) => requestAnimationFrame(() => r(s.getAttribute('aria-checked')))); })()`);
        ok("a switch moves as it is pressed", moved === "true");
        ok("no other switch is held", (await w.app.run(`document.querySelectorAll('.acx-ml [role=switch]:disabled').length`)) === 0);
        await w.settle("the last model on", () => rowsOf(w, "Acme").filter((m) => m.enabled).length === 4);
        ok("and counted", await w.app.run(says(PAGE, "/4 of 40 on/")));
        await wait(900);
        ok("it stays where it was", (await w.app.run(`${last}.innerText.split('\\n')[0]`)) === before && Math.abs((await w.app.run(`${last}.getBoundingClientRect().top`)) - top) < 1.5);
        await w.shot("15-settings-provider");
        await w.app.run(`(document.querySelector('.us-page #us-t').scrollIntoView({ block: 'end' }), [...document.querySelectorAll('.us-page, .us-page *')].forEach((e) => { if (e.scrollTop > 0) e.scrollTop = 0; }), true)`);
        await w.app.until(says(PAGE, "/4 of 40 on/"), 5000);
        const facts = await w.app.run(`[...document.querySelectorAll('.us-page .acx-rows > li')].map((r) => r.innerText.trim().split('\\n')[0].trim())`);
        ok(`its Base URL is a row, and no Label repeats its name (${facts})`, facts.some((f) => f.startsWith("Base URL")) && !facts.some((f) => f.startsWith("Label")));
        ok("no name of a row is broken inside a word", await w.app.run(`[...document.querySelectorAll('.us-page .acx-rows .u-row-n')].filter((n) => !n.innerText.trim().includes(' ')).every((n) => n.getBoundingClientRect().height < 30)`));
        await w.shot("15a-settings-provider-top");
        await w.open("#/settings/models/provider/Acme", `!!${btn(PAGE, "Edit")}`);
        ok("called by its name, never Custom provider", !(await w.app.run(says(PAGE, "/Custom provider/"))));
        ok("Default for is no row of its own where it is what runs on it", !(await w.app.run(says(PAGE, "/Default for/"))));
        ok("a model it lists is not said to be", !(await w.app.run(says(PAGE, "/Listed by provider/"))));
        await w.click(btn(PAGE, "Edit"), says(PAGE, "/Default for/"));
        ok("Pi may be its default", !!(await w.app.run(btn(PAGE, "Pi") + "?.getAttribute('aria-pressed') === 'true'")));
        await w.shot("16-settings-edit");
        if (pair) {
          await w.open("#/settings/models/provider/add", `!!${preset("custom")}`);
          await custom(w, PAGE, "forty", "Birch");
          await w.shot("17-settings-add");
          await w.click(btn(PAGE, "Add"), `location.hash === '#/settings/models/provider/Birch' && document.querySelectorAll('.acx-ml .acx-m').length === 40`);
          // What starts on it, changed in Edit, shows on its page though nothing runs on it.
          w.cmd("api_provider.update", { name: "Birch", harnesses: ["pi", "codex"], verify: false });
          await w.app.until(says(PAGE, "/Default for/"), 10_000);
          await w.shot("27-settings-provider-default");
        }
      }
    }),

  // Names a hub from before kept, and the switches of all four lists: held, refused, and never back and forth.
  switches: () =>
    world("provider_model_picker", async (w) => {
      const router = await routerStandIn();
      const row = (key) => `document.querySelector('[data-model=${J(key)}]')`;
      const sw = (key) => `${row(key)}.querySelector('[role=switch]')`;
      /** The page's writes answered `ms` late, or refused with `reason`. */
      const hold = (ms, reason = "") => w.app.run(`(() => { const p = __pill.the(); window.__send ??= p.send; p.send = function (name, ...rest) { ${reason ? `if (/set_model$/.test(name)) return { answer: Promise.resolve({ ok: false, reason: ${J(reason)} }) };` : ""} const c = window.__send.call(this, name, ...rest); return { ...c, answer: Promise.resolve(c.answer).then((a) => new Promise((r) => setTimeout(() => r(a), ${ms}))) }; }; return true; })()`);
      const freely = () => w.app.run(`(window.__send && (__pill.the().send = window.__send), true)`);
      /** Pressed, then what the switch says each frame for `ms`: every time it changed. */
      const watched = (key, ms) => w.app.run(`(async () => { const s = () => ${sw(key)}.getAttribute('aria-checked'); const seen = [s()]; ${sw(key)}.click(); await new Promise(requestAnimationFrame); const first = s(); const top = ${row(key)}.getBoundingClientRect().top; let moved = 0; const end = performance.now() + ${ms}; while (performance.now() < end) { if (s() !== seen.at(-1)) seen.push(s()); moved = Math.max(moved, Math.abs(${row(key)}.getBoundingClientRect().top - top)); await new Promise(requestAnimationFrame); } return { seen, first, moved, off: ${sw(key)}.disabled }; })()`);
      try {
        for (const at of FULL.filter(isPair)) {
          await w.frame(at);
          await freely().catch(() => {});
          w.reset(["pi"]);
          for (const [name, label] of [["Acme Router", "Custom provider"], ["Birch", "Birch"]]) await w.ask("api_provider.add", { name, label, preset: "custom", base_url: stand.url("forty"), wire: "openai_compatible", models: Object.fromEntries(many(40).slice(0, 14).map((m) => [m, ""])), harnesses: ["pi"], verify: true, key: "demo-key" });
          await w.ask("api_provider.add", { name: "OpenRouter", preset: "openrouter", wire: "openai_compatible", harnesses: [], verify: false, key: "demo-key" });
          w.cmd("harness.set_auth", { harness: "pi", mode: "api", provider: "Acme Router" });
          await w.settle("both listed", () => rowsOf(w, "Acme Router").length === 40 && rowsOf(w, "Birch").length === 40);
          await w.open("#/settings/models", `!!document.querySelector('[data-provider="Acme Router"]')`);
          ok("a custom provider's row says where it is, a preset's does not", (await w.app.run(`document.querySelectorAll('[data-provider="Acme Router"] .ms-tok').length`)) === 2 && (await w.app.run(`document.querySelectorAll('[data-provider="OpenRouter"] .ms-tok').length`)) === 0);
          await w.shot("20-settings-providers", `document.querySelector('[data-provider="Acme Router"]')`);
          ok("named so nowhere", !(await w.app.run(says(PAGE, "/Custom provider/"))));
          await w.open("#/settings/models/pi", `!!document.querySelector('.hx-api select') && !!${row("atlas-1-chat")}`);
          ok("the picker says its name", (await w.app.run(`document.querySelector('.hx-api select').selectedOptions[0].textContent.trim()`)) === "Acme Router");
          await w.shot("19-settings-harness-provider", `document.querySelector('.hx-api')`);

          // One harness's own list, only those on shown: the one switched off stays.
          const onNow = await w.app.run(`document.querySelector('[data-model] [role=switch][aria-checked=true]').closest('[data-model]').dataset.model`);
          await w.app.run(`(() => { const s = [...document.querySelectorAll('.u-set-bar select')].at(-1); s.value = 'on'; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
          await wait(300);
          await w.click(sw(onNow));
          await wait(900);
          ok("switched off, its row stays under Show: On", (await w.app.run(`${sw(onNow)}?.getAttribute('aria-checked')`)) === "false");
          await w.shot("24-settings-harness-models", row(onNow));

          // A provider's own: held back 2 s, then as the hub answers.
          await w.open("#/settings/models/provider/Acme%20Router", `document.querySelectorAll('.acx-ml [data-model]').length === 40`);
          const last = await w.app.run(`[...document.querySelectorAll('.acx-ml [data-model]')].at(-1).dataset.model`);
          await w.app.run(`(${row(last)}.scrollIntoView({ block: 'center' }), true)`);
          await hold(2000);
          const slow = watched(last, 3500);
          await wait(1200);
          ok("it says Saving", await w.app.run(says(row(last), "/Saving/")));
          await w.shot("22a-settings-switch-saving", row(last));
          const held = await slow;
          ok(`held back 2 s it moves at once, once, and stays put (${J(held)})`, held.first === "true" && held.seen.join() === "false,true" && held.moved < 1 && !held.off);
          await freely();
          const quick = await watched(last, 1500);
          ok(`and as the hub answers (${J(quick)})`, quick.first === "false" && quick.seen.join() === "true,false" && quick.moved < 1);
          const five = many(40).slice(20, 25);
          await w.app.run(`(${J(five)}.forEach((k) => document.querySelector('[data-model="' + k + '"] [role=switch]').click()), true)`);
          await w.settle("five pressed quickly all hold", () => five.every((k) => w.rows("account").find((a) => a.name === "Acme Router").catalog.models[k].enabled));
          ok("and are on here", await w.app.run(`${J(five)}.every((k) => document.querySelector('[data-model="' + k + '"] [role=switch]').getAttribute('aria-checked') === 'true')`));
          await hold(300, "a provider serves at most 200 models");
          await w.app.run(`(${row(last)}.scrollIntoView({ block: 'center' }), ${sw(last)}.focus(), true)`);
          await w.click(sw(last), says(row(last), "/200 models at most. Turn one off first./"));
          ok("refused, it alone went back, the keyboard still on it", (await w.app.run(`${sw(last)}.getAttribute('aria-checked') === 'false' && document.activeElement === ${sw(last)} && document.querySelectorAll('.acx-why.fault').length === 1`)));
          await w.shot("22b-settings-switch-refused", row(last));
          await freely();

          // Its label cleared: its name still.
          await w.click(btn(PAGE, "Edit"), says(PAGE, "/Default for/"));
          await w.fill("Label", "");
          await w.app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8 });
          await w.click(btn(PAGE, "Save"), `document.querySelectorAll('.acx-ml [data-model]').length === 40`);
          ok("its label cleared, the hub keeps its name", w.rows("account").find((a) => a.name === "Acme Router").api.label === "Acme Router");

          await w.ask("pill_router.connect", { url: router.url });
          await w.settle("pill-router synced", () => Object.keys(w.rows("workspace")[0]?.pill_router?.models ?? {}).length === 40);
          await w.open("#/settings/models/provider/router", `document.querySelectorAll('.pr-models [data-model]').length === 40`);
          await w.shot("23a-settings-router-top");
          const routed = await watched("kimi-k3", 1500);
          ok(`pill-router's too (${J(routed)})`, routed.seen.length === 2 && routed.moved < 1);
          await w.app.until(says(PAGE, "/39 of 40 on/"), 5000).catch(() => ok("pill-router's count follows", false));
          await w.shot("23-settings-router", row("kimi-k3"));
          await hold(100, "a provider serves at most 200 models");
          await w.click(sw("kimi-k3"), says(row("kimi-k3"), "/200 models at most. Turn one off first./"));
          ok("refused in sight, it is said on its row and not in a toast too", !(await w.app.run(`/kimi-k3 not turned/.test(document.body.innerText)`)));
          await freely();
          w.cmd("pill_router.disconnect", {});
        }
        // How long a switch takes the hub, there and back, on a provider that lists 400.
        await w.ask("api_provider.add", { name: "Big", preset: "custom", base_url: stand.url("four"), wire: "openai_compatible", models: Object.fromEntries(many(400).slice(0, 150).map((m) => [m, ""])), harnesses: [], verify: true, key: "demo-key" });
        await w.settle("400 listed", () => rowsOf(w, "Big").length === 400);
        const ms = await w.app.run(`(async () => { const took = []; for (let i = 0; i < 30; i++) { const t = performance.now(); await __pill.the().send('account.set_model', { account: 'Big', model: 'juniper-39-chat', enabled: i % 2 === 0 }).answer; took.push(performance.now() - t); } return took.sort((a, b) => a - b); })()`);
        console.log(`account.set_model on 400 models, asked and answered in the app: median ${ms[15].toFixed(1)} ms, slowest ${ms.at(-1).toFixed(1)} ms`);
      } finally {
        router.close();
      }
    }),

  // A hub that does not offer the picker: models are named in the form, and nothing is searched for.
  older: () =>
    world("-provider_model_picker", async (w) => {
      await w.frame(FULL[0]);
      const read = stand.searched.length;
      await guide(w);
      await w.click(btn(PI, "Add provider"), `!!${preset("custom")}`);
      await custom(w, PI, "big");
      ok("the form has Models", await w.app.run(says(PI, "/^Models/m")));
      await w.fill("Models", "kimi-k3");
      await w.click(btn(PI, "Add"), `!${PI}.classList.contains('open')`);
      ok("connected, with no sheet", w.routing().harnesses?.pi?.provider === "Acme" && !(await w.app.run(`!!${SHEET}`)));
      ok("no dead Add models", !(await w.app.run(`!!${btn(PI, "Add models")}`)));
      await wait(1500);
      ok("models.dev was not read", stand.searched.length === read);
      await w.shot("25-older-hub", PI);
    }),
};
const rowsOf = (w, name) => Object.values(w.rows("account").find((a) => a.name === name)?.catalog?.models ?? {});
const rows240 = (w) => rowsOf(w, "Acme").length === BIG && rowsOf(w, "Acme").some((m) => m.display_name === "Kimi K3") ;

for (const [name, run] of Object.entries(PARTS)) {
  if (parts.length && !parts.includes(name)) continue;
  console.log(`== ${name}`);
  await run();
}
stand.close();
writeFileSync(join(out, "manifest.json"), J({ shots: manifest, failures }, null, 1));
console.log(`the capsule at rest after ${Math.max(0, ...rests)} ms at most, ${rests.length} times`);
console.log(`${manifest.length} pictures in ${out}, ${failures.length} failed`);
process.exit(failures.length ? 1 : 0);
