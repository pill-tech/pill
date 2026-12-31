// Native bottom sheets, keyboard polish and the growing composer (itm_01MA54DR3CKAHEGBTANJHGK809; waves/active #26622),
// for the UI quality gate's Layer 2 pack (engineering/ui-quality-gate), with what each shows checked as it is taken:
// - the growing composer: a 15-line draft (New discussion and an existing thread) with the keys up and down, on phones
//   375x667, 390x844 and 440x956, an iPad 834x1194 and 1194x834 (a finger) and a desktop 1440x900 (a mouse): the
//   composer's box (`form.comp`), both its bottom corners and its model row (`.comp-r`) inside the thread (`.th`) and
//   above the keys; the words scroll inside their box; Attach and Send stand on the row's foot (`align-items: flex-end`);
// - on an iPad, the keys' jump slides the composer (WAAPI `pill-kb`), as on a phone;
// - the Attach window (attach/RefPicker.tsx), opened from an ask comment's paperclip (asks/NoteAttach.tsx, its
//   one opener: the composer's Attach is the system file chooser itself): on a phone its sheet (`.rfw .srp.rfs`), clear
//   of the top (`--_sheet-gap`), its grab (36x4), one steady height while a search narrows it, on the keys with them
//   up; pulled down past its threshold it closes, a short pull springs back (kit/sheetDrag.ts, a finger over CDP);
// - More's sheet (kit/Sheet) and the model picker with the keys up, on a phone: the same top corners (20px) and grab;
// - on an iPad the Attach window stays in what the keys leave; on the desktop it is a centred window;
// - P3 residuals (itm_01MA5VY7PV0YMF07E4EFJAN3RH): Dismiss ask's phone sheet (`.akd.akd-ph`) springs back from a short
//   pull and, pulled past its threshold, goes and never springs back into sight on its way out; Health's phone sheet
//   (`.hp.upop.pksh`) has its grab rendered 36x4 and centred (the `::before`'s own box, over CDP); a tag's 44px Remove
//   whole and hit at its edges in the 375x667 loaded composer; a sheet still rising (`u-up`) when the keys jump is slid
//   with them; the kit menu's sheet under the library's pointer driver, the keys up, moves once to the keys and never
//   past them.
// - Pointer-driver keyboard parity (itm_01MAC5SK653CAE8Z4Z7T40Q68M), the kit menu's sheet and the model picker's, each
//   made taller than the keys leave (so every move sizes it): a second jump while the keys are up (a 44px prediction bar
//   come, then gone: the library's to slide), the keys going down (Safari: the shell's), and the native app's keys over
//   a web view they do not resize (`__pillKeyboardInset`: the library sees none, the shell slides the host,
//   `data-u-kb="native"`), up and down. Each move: at rest where it should be, never drawn past where it stood or comes
//   to rest, at its new size from the shell's first frame with no spring of its driver's on top, slid by one alone.
// Ink (dark) and Paper (light). Every check goes to notes.txt (FAIL lines first) and the console; the script exits 1 on
// a FAIL or a scene it could not reach. A small JPEG of each goes in jpg/ beside the PNGs.
//
//   CHROME=… [ONLY=phone-se,tablet] [SCENE="kit menu"] node test/native-sheets-keyboard-shots.mjs <folder> [--quick]
//
// SCENE runs only the scenes whose name holds it (a control run of one scene, or the same scene again and again).

import { mkdirSync, writeFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { chipOf, openPicker } from "./model-picker-ui.mjs";
import { TEAM } from "./np-team.mjs";

const J = JSON.stringify;
const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
/** A hub command, as the composer's own tests send them (mobile-keyboard-shots.mjs). */
function cmd(hub, name, args, thread) {
  return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", hub]).toString());
}
const made = (o) => o?.result?.output?.row?.id ?? o?.output?.row?.id ?? o?.result?.output?.ask?.id ?? null;
/** A row by kind and title, as the hub keeps it. */
const rowTitled = (hub, kind, title) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row).find((r) => r.title === title)?.id ?? null;
/**
 * Where an element's `::before` is drawn, its own box as the page lays it out (CDP: the pseudo-element's node and its
 * box model), with the element's box: `{ x, y, w, h }` each, or null when it draws none.
 */
async function beforeBox(app, selector) {
  const { root } = await app.send("DOM.getDocument", { depth: -1 });
  const want = selector.replace(/^\./, "").split(".");
  const find = (n) => {
    const cls = (n.attributes ?? []).reduce((c, v, i, a) => (i % 2 === 0 && v === "class" ? a[i + 1] : c), "");
    if (cls && want.every((w) => cls.split(/\s+/).includes(w))) return n;
    for (const k of [...(n.children ?? []), ...(n.shadowRoots ?? [])]) {
      const f = find(k);
      if (f) return f;
    }
    return null;
  };
  const el = find(root);
  if (!el) return null;
  const before = (el.pseudoElements ?? []).find((p) => p.pseudoType === "before");
  if (!before) return null;
  const quad = async (nodeId) => {
    const { model } = await app.send("DOM.getBoxModel", { nodeId });
    const [x1, y1, x2, , , y3] = model.border;
    return { x: x1, y: y1, w: x2 - x1, h: y3 - y1 };
  };
  return { before: await quad(before.nodeId), el: await quad(el.nodeId) };
}
/** An element's top, every frame for `ms` from now: the frames it was drawn in, and the least top among them. */
const watchTop = (selector, ms) => `new Promise((done) => { const tops = []; const end = performance.now() + ${ms}; const step = () => { const e = document.querySelector(${J(selector)}); if (e && e.getClientRects().length) tops.push(Math.round(e.getBoundingClientRect().top)); if (performance.now() < end) requestAnimationFrame(step); else done({ frames: tops.length, least: tops.length ? Math.min(...tops) : null, tops }); }; requestAnimationFrame(step); })`;
/** A sheet's box now, what its host is marked with and what is on the root. */
const boxOf = (selector) => `(() => { const s = document.querySelector(${J(selector)}); if (!s) return null; const r = s.getBoundingClientRect(); const d = document.documentElement; return { top: Math.round(r.top), bottom: Math.round(r.bottom), h: Math.round(r.height), driver: s.getAttribute('data-driver'), keyboard: !!s.parentElement?.hasAttribute('data-keyboard'), uKb: d.dataset.uKb ?? null, kb: d.style.getPropertyValue('--kb') }; })()`;
/**
 * A sheet's every frame for `ms`, `start` run first in the same task (before the first frame, so no frame is read before
 * the change): its box, its own running motions and its host's, the visual viewport's height and the shell's `--app-h`
 * (a frame is known to be after the shell's write by these, never by its place in the list).
 */
const watchSheet = (selector, ms, start = "true") =>
  `new Promise((done) => { const frames = []; const end = performance.now() + ${ms}; const running = (e) => (e?.getAnimations() ?? []).filter((a) => a.playState === 'running').map((a) => a.id || a.animationName || 'anim').join('+'); const step = () => { const s = document.querySelector(${J(selector)}); if (s) { const r = s.getBoundingClientRect(); frames.push({ top: Math.round(r.top), bottom: Math.round(r.bottom), h: Math.round(r.height), vv: Math.round(visualViewport.height), appH: document.documentElement.style.getPropertyValue('--app-h'), own: running(s), host: running(s.parentElement) }); } if (performance.now() < end) requestAnimationFrame(step); else done(frames); }; ${start}; requestAnimationFrame(step); })`;
const out = resolve(process.argv[2] ?? "shots/native-sheets-keyboard");
const quick = process.argv.includes("--quick");
mkdirSync(join(out, "jpg"), { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const checks = [];
const missed = [];
let taken = 0;

/** The keys' height on each device: an iPhone's 336 (a 440 wide one's 346), an 11" iPad's 404 upright and 398 on its side. */
const KEYS = { 375: 291, 390: 336, 440: 346, 834: 404, 1194: 398 };

/** The keys up as iOS has them: the visual viewport shortened, said with its resize; a grey band for the keys. */
const keyboardUp = (h) => `(() => {
  Object.defineProperty(visualViewport, 'height', { configurable: true, get: () => ${h} });
  visualViewport.dispatchEvent(new Event('resize'));
  let k = document.getElementById('sim-kb');
  if (!k) { k = document.createElement('div'); k.id = 'sim-kb'; k.setAttribute('popover', 'manual'); k.textContent = 'keyboard (simulated)'; document.body.append(k); }
  k.style.cssText = 'position:fixed;inset:auto 0 0 0;width:100%;height:' + (document.documentElement.clientHeight - ${h}) + 'px;margin:0;padding:0;border:0;background:repeating-linear-gradient(180deg,#9a9da3 0 1px,#cfd2d7 1px 54px);opacity:.94;display:grid;place-items:center;font:600 13px system-ui;color:#2a2b2e;pointer-events:none';
  if (k.matches(':popover-open')) k.hidePopover();
  k.showPopover();
  return true;
})()`;
/**
 * The native app's keys over a web view they do not resize (`kb` tall; 0: gone): said by its bridge, as the test harness
 * stands in for it (shell/viewport.ts `__pillKeyboardInset`), the visual viewport whole; the same grey band for them.
 */
const nativeKeys = (kb) => `(() => {
  window.__pillKeyboardInset(${kb}, { duration: 250 });
  let k = document.getElementById('sim-kb');
  if (${kb} === 0) { if (k) { if (k.matches(':popover-open')) k.hidePopover(); k.remove(); } return true; }
  if (!k) { k = document.createElement('div'); k.id = 'sim-kb'; k.setAttribute('popover', 'manual'); k.textContent = 'keyboard (simulated)'; document.body.append(k); }
  k.style.cssText = 'position:fixed;inset:auto 0 0 0;width:100%;height:${kb}px;margin:0;padding:0;border:0;background:repeating-linear-gradient(180deg,#9a9da3 0 1px,#cfd2d7 1px 54px);opacity:.94;display:grid;place-items:center;font:600 13px system-ui;color:#2a2b2e;pointer-events:none';
  if (k.matches(':popover-open')) k.hidePopover();
  k.showPopover();
  return true;
})()`;
const keyboardDown = `(() => {
  delete visualViewport.height;
  visualViewport.dispatchEvent(new Event('resize'));
  const k = document.getElementById('sim-kb');
  if (k) { if (k.matches(':popover-open')) k.hidePopover(); k.remove(); }
  return true;
})()`;
const sliding = `document.getAnimations().some((a) => a.id === 'pill-kb' && a.playState === 'running')`;
const settled = `Promise.race([Promise.all(document.getAnimations().filter((a) => a.playState === 'running' && a.effect && a.effect.getComputedTiming().endTime !== Infinity).map((a) => a.finished.catch(() => null))), new Promise((r) => setTimeout(r, 3000))]).then(() => true)`;
/** The composer measured against its thread: every corner and the model row inside `.th`, above the keys. */
const composer = `(() => {
  const th = document.querySelector('.app.r27>.th');
  const f = document.querySelector('.app.r27>.th form.comp');
  const r = document.querySelector('.app.r27>.th form.comp>.comp-r');
  const w = document.querySelector('.app.r27>.th form.comp .rte');
  const tools = document.querySelector('.app.r27>.th form.comp .comp-t>.tools');
  const send = document.querySelector('.app.r27>.th form.comp .comp-t .sendc');
  if (!th || !f || !w) return null;
  const b = (e) => { if (!e) return null; const x = e.getBoundingClientRect(); return { top: Math.round(x.top), bottom: Math.round(x.bottom), left: Math.round(x.left), right: Math.round(x.right), h: Math.round(x.height) }; };
  const vv = visualViewport ? Math.round(visualViewport.height) : innerHeight;
  return { th: b(th), form: b(f), row: b(r), words: b(w), scroll: w.scrollHeight - w.clientHeight, tools: b(tools), send: b(send), vv, appH: document.documentElement.style.getPropertyValue('--app-h') };
})()`;
const inside = (c, slack = 1) => !!c && !!c.form && c.form.top >= c.th.top - slack && c.form.bottom <= c.th.bottom + slack && c.form.bottom <= c.vv + slack && (!c.row || (c.row.bottom <= c.form.bottom + slack && c.row.bottom <= c.th.bottom + slack));

for (const [device, width, height, finger] of quick
  ? [["phone", 390, 844, true], ["tablet", 834, 1194, true], ["desktop", 1440, 900, false]]
  : [
      ["phone", 390, 844, true],
      ["phone-se", 375, 667, true],
      ["phone-max", 440, 956, true],
      ["tablet", 834, 1194, true],
      ["tablet-land", 1194, 834, true],
      // An iPad with a trackpad (a fine pointer): no on-screen keys, the composer measured at rest.
      ["tablet-fine", 834, 1194, false],
      ["tablet-land-fine", 1194, 834, false],
      ["desktop", 1440, 900, false],
    ].filter(([d]) => !process.env.ONLY || process.env.ONLY.split(",").includes(d))) {
  const app = await openApp({ width, height, hover: !finger });
  const pics = ["phone", "tablet", "tablet-land", "desktop"].includes(device);
  const check = (what, ok, got) => checks.push(`${ok ? "PASS" : "FAIL"} ${device}: ${what}${ok ? "" : ` (got ${J(got)})`}`);
  const shot = async (name, always = false) => {
    if (!pics && !always) return;
    await wait(350);
    await app.shot(join(out, `${name}.png`));
    const g = await app.send("Page.captureScreenshot", { format: "jpeg", quality: 45, clip: { x: 0, y: 0, width, height, scale: 0.5 } });
    writeFileSync(join(out, "jpg", `${name}.jpg`), Buffer.from(g.data, "base64"));
    taken++;
  };
  const scene = async (what, fn) => {
    if (process.env.SCENE && !what.includes(process.env.SCENE)) return;
    try {
      await fn();
    } catch (e) {
      missed.push(`${device}: ${what}: ${String(e.message ?? e).slice(0, 300)}`);
      await app.run(keyboardDown).catch(() => null);
      await app.run(`(document.activeElement?.blur?.(), document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })), true)`).catch(() => null);
      await wait(600);
    }
  };
  /** A finger's drag over CDP: from (x, y) down by `dy`, in `steps` moves of 16ms. */
  const drag = async (x, y, dy, steps = 12, ms = 16) => {
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
    for (let i = 1; i <= steps; i++) {
      await app.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x, y: y + (dy * i) / steps }] });
      await wait(ms);
    }
    await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  };
  /** A draft of `n` lines, typed: Shift+Enter between them. */
  const draft = async (n) => {
    await app.run(`(() => { const f = document.querySelector('.app.r27>.th form.comp .rte'); f.focus(); return document.activeElement === f || f.contains(document.activeElement); })()`);
    for (let i = 1; i <= n; i++) {
      await app.send("Input.insertText", { text: `Line ${i} of a long draft that keeps on going` });
      if (i < n) {
        await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13, modifiers: 8 });
        await app.send("Input.dispatchKeyEvent", { type: "char", key: "Enter", code: "Enter", text: "\r", unmodifiedText: "\r", modifiers: 8 });
        await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13, modifiers: 8 });
      }
    }
    await wait(250);
  };
  const clearDraft = `(() => { const f = document.querySelector('.app.r27>.th form.comp .rte'); if (!f) return true; f.focus(); document.execCommand('selectAll'); document.execCommand('delete'); return true; })()`;
  try {
    if (finger) {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const m = (n, v) => ({ name: n, value: v });
      await app.send("Emulation.setEmulatedMedia", { features: [m("hover", "none"), m("pointer", "coarse"), m("any-hover", "none"), m("any-pointer", "coarse")] });
    }
    const project = app.world.projects[0];
    const thread = app.world.threads.find((t) => t) ?? null;
    const threadId = typeof thread === "string" ? thread : thread?.id;
    const keys = KEYS[width] ?? 336;
    const vvH = height - keys;

    for (const mode of ["ink", "paper"]) {
      const theme = mode === "ink" ? "dark" : "light";
      // The 375x667 phone in Paper too: its loaded composer and the chip strips at their floor, in both themes.
      if (!pics && mode === "paper" && device !== "phone-se") continue;
      const tag = `${device}-${width}x${height}${finger ? "-coarse" : ""}-${theme}`;
      /**
       * One move of the keys under a pointer-driver sheet (`selector`), `start` making it: at rest where `want` says
       * (`bottom`, and the root's `uKb` when given), never drawn past where it stood or comes to rest, at its new size
       * from the first frame the shell has written (`vv` and `appH`, M1) with no spring of its driver's on top (N1), and
       * slid by `want.by` alone (the library's slide is unnamed; the shell's `pill-kb`).
       */
      const move = async (name, selector, what, start, want) => {
        const from = await app.run(boxOf(selector));
        const frames = await app.run(watchSheet(selector, 700, start));
        await app.run(settled);
        await wait(300);
        const rest = await app.run(boxOf(selector));
        if (!from || !rest) throw new Error(`${name}, ${what}: no sheet to measure ${J({ from, rest })}`);
        // Both edges, every move: each slide (the library's, sheet.js `followKeyboard`, and the shell's, viewport.ts
        // `PICKER`) starts from where the sheet's top stood, so neither edge jumps past where it stood or comes to rest,
        // a sheet the keys also resize included; a spring of the driver's on top draws one past.
        const past = (edge) => {
          const lo = Math.min(from[edge], rest[edge]) - 2;
          const hi = Math.max(from[edge], rest[edge]) + 2;
          return frames.filter((f) => f[edge] < lo || f[edge] > hi);
        };
        const written = frames.filter((f) => f.vv === want.vv && f.appH === want.appH);
        const shells = (f) => f.host.split("+").includes("pill-kb");
        check(`${theme} ${name}, ${what}: at rest (bottom ${want.bottom}${want.uKb === undefined ? "" : `, data-u-kb=${J(want.uKb)}`})`, Math.abs(rest.bottom - want.bottom) <= 2 && (want.uKb === undefined || rest.uKb === want.uKb), rest);
        for (const edge of ["top", "bottom"]) {
          const off = past(edge);
          check(`${theme} ${name}, ${what}: its ${edge} never drawn past where it stood (${from[edge]}) or comes to rest (${rest[edge]})`, frames.length > 0 && off.length === 0, { n: frames.length, past: off.slice(0, 6) });
        }
        check(`${theme} ${name}, ${what}: at its new size (${rest.h}) from the shell's first frame, its driver never springing it`, written.length > 0 && written.every((f) => f.h === rest.h && !f.own), { n: written.length, of: frames.length, off: written.filter((f) => f.h !== rest.h || f.own).slice(0, 6) });
        const slides = { host: [...new Set(frames.map((f) => f.host).filter(Boolean))], own: [...new Set(frames.map((f) => f.own).filter(Boolean))] };
        check(`${theme} ${name}, ${what}: slid by ${want.by} alone`, want.by === "the shell" ? frames.some(shells) : !frames.some(shells), slides);
        // A move the library must slide itself (its sheet's top moves): its slide seen on the host, never a vacuous pass.
        if (want.librarySlides) check(`${theme} ${name}, ${what}: the library slides its host (its top moves ${from.top} to ${rest.top})`, Math.abs(from.top - rest.top) >= 20 && frames.some((f) => f.host && !shells(f)), slides);
        return rest;
      };
      /**
       * The moves after the first for a sheet `name` (`selector`) already on the keys (`vvH`), its field `field` (an
       * expression) focused: (a) a second jump while the keys are up, growing by a 44px prediction bar then shrinking back
       * (the library sees them: its slide); (c) the keys going down, the field let go (the library sees them go first:
       * the shell's slide, the driver's spring held); (b) the native app's keys, up and down (`data-u-kb="native"`, the
       * library seeing none: the shell's slide both ways). Phone shots of the second jump and of the native keys.
       */
      const parity = async (name, selector, field, vvH, shotName) => {
        const BAR = 44;
        await move(name, selector, "a second jump (a prediction bar comes)", keyboardUp(vvH - BAR), { bottom: vvH - BAR, vv: vvH - BAR, appH: `${vvH - BAR}px`, uKb: "", by: "the library" });
        await shot(`${tag}-keyboard-${shotName}-second-jump`);
        await move(name, selector, "a second jump (the bar goes)", keyboardUp(vvH), { bottom: vvH, vv: vvH, appH: `${vvH}px`, uKb: "", by: "the library" });
        await move(name, selector, "the keys going down (Safari)", `(document.activeElement?.blur?.(), ${keyboardDown})`, { bottom: height, vv: height, appH: "", uKb: null, by: "the shell" });
        await app.until(`(() => { const f = ${field}; f?.focus({ preventScroll: true }); return !!f && (document.activeElement === f || f.contains(document.activeElement)); })()`, 5_000);
        await wait(200);
        await app.run(settled);
        const up = await move(name, selector, "the native app's keys up", nativeKeys(height - vvH), { bottom: vvH, vv: height, appH: `${vvH}px`, uKb: "native", by: "the shell" });
        check(`${theme} ${name}, the native app's keys up: the library sees none on its host, the shell's reading stands`, !up.keyboard && up.kb === `${height - vvH}px`, up);
        await shot(`${tag}-keyboard-${shotName}-native`);
        await move(name, selector, "the native app's keys down", nativeKeys(0), { bottom: height, vv: height, appH: "", uKb: null, by: "the shell" });
      };
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`document.documentElement.dataset.mode === ${J(mode)} && typeof __pill !== 'undefined' && !!document.querySelector('.col, .app')`, 30_000);
      await app.run(`document.fonts.ready.then(() => true)`);
      const openNew = async () => {
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
        await app.until(`!!document.querySelector('.app.r27>.th form.comp .rte')`, 20_000);
      };
      const openThread = async () => {
        await app.run(`__pill.go({ project: __pill.the().row('thread', ${J(threadId)})?.project ?? ${J(project)}, screen: { kind: "thread", id: ${J(threadId)} } })`);
        await app.until(`!!document.querySelector('.app.r27>.th form.comp .rte')`, 20_000);
      };
      // The Attach window's one opener: an ask comment's paperclip (asks/NoteAttach.tsx). An ask of this theme's own, on
      // its own screen, an option picked so its comment field (and the paperclip beside it) is open; raised once.
      let askId = null;
      const openAskComment = async () => {
        if (!askId) {
          const title = `Thread for Attach (${tag})`;
          cmd(app.hub, "thread.create", { project, title });
          const own = rowTitled(app.hub, "thread", title);
          if (!own) throw new Error("no thread for the ask");
          const asked = `Pick the launch venue (${tag})`;
          cmd(app.hub, "ask.raise", { thread: own, title: asked, context: "The spring launch needs a venue before Friday, when the events team closes bookings.", blocking: false, parts: [{ id: "venue", kind: "choice", question: "Which venue?", options: [{ id: "hall", label: "The hall", consequence: "Room for everyone." }, { id: "roof", label: "The roof", consequence: "A view, weather allowing." }], recommended: "hall" }] });
          askId = rowTitled(app.hub, "ask", asked);
          if (!askId) throw new Error("the ask was not raised");
        }
        const v = `document.querySelector(${J(`.main.akv[data-ask="${askId}"]`)})`;
        await app.run(`(location.hash = ${J(`#/p/${project}/inbox/${askId}`)}, true)`);
        await app.until(`!!${v}?.querySelector('.aop-o')`, 20_000);
        await app.until(`(() => { const v = ${v}; if (v.querySelector('.akb .akna-clip')) return true; const o = [...v.querySelectorAll('.aop-o')].find((o) => o.textContent.includes('The roof')); if (o && !o.querySelector('input').checked) o.querySelector('input').click(); return false; })()`, 10_000);
        // Under 700px of ask the empty comment is folded to its icon (asks/commentFold.ts, `.akb-row[data-fold]>.akf-w`
        // drawn none), and its paperclip, and the Attach window it holds, with it: opened from the icon, as a finger does,
        // until the paperclip is drawn. The icon's own focus in the field is let go, so the keys stay down.
        await app.until(`(() => { const b = ${v}.querySelector('.akb'); const clip = b.querySelector('.akna-clip'); if (clip && clip.getClientRects().length) return true; const i = b.querySelector('.akb-cm'); if (i && i.getClientRects().length && i.getAttribute('aria-expanded') !== 'true') i.click(); return false; })()`, 5_000);
        await app.run(`(document.activeElement?.blur?.(), true)`);
        return `${v}.querySelector('.akb .akna-clip')`;
      };

      for (const [where, open] of [
        ["new discussion", openNew],
        ["thread", openThread],
      ]) {
        await scene(`${where}: a 15-line draft`, async () => {
          await open();
          await wait(300);
          await draft(15);
          const rest = await app.run(composer);
          check(`${theme} ${where}, 15 lines, keys down: composer, its corners and model row inside the thread`, inside(rest), rest);
          check(`${theme} ${where}, 15 lines: the words scroll inside their box`, !!rest && rest.scroll > 0, rest);
          // Send on the words' last line, or (a busy thread's Queue, Stop and Send) on a line of its own under them.
          if (rest?.tools && rest?.send) check(`${theme} ${where}, 15 lines: Attach and Send on the row's foot`, Math.abs(rest.tools.bottom - rest.words.bottom) <= 6 && (Math.abs(rest.send.bottom - rest.words.bottom) <= 6 || rest.send.top >= rest.words.bottom - 1), rest);
          if (finger) {
            // Every slide the shell starts is heard as it starts (a fast one may be over before it is looked at): a `translate`
            // from where the composer stood (shell/viewport.ts `slideFrom`, its `id` set once it runs).
            await app.run(`(() => { window.__slid = []; if (!window.__hooked) { window.__hooked = true; const a = Element.prototype.animate; Element.prototype.animate = function (k, o) { if (Array.isArray(k) && k[0] && 'translate' in k[0]) window.__slid.push(this.matches('.app.r27>.th>.cmp')); return a.call(this, k, o); }; } return true; })()`);
            await app.run(keyboardUp(vvH));
            await app.until(`document.documentElement.style.getPropertyValue('--app-h') === '${vvH}px'`, 5_000);
            await wait(100);
            const slid = await app.run(`window.__slid.includes(true)`);
            check(`${theme} ${where}: the keys' jump slides the composer (pill-kb)`, slid === true, slid);
            await app.until(`!(${sliding})`, 3_000).catch(() => null);
            await wait(350);
            const up = await app.run(composer);
            check(`${theme} ${where}, 15 lines, keys up: composer, its corners and model row inside the thread, above the keys`, inside(up), up);
            check(`${theme} ${where}, keys up: words keep a line or more (>= 44px)`, !!up && up.words.h >= 44, up);
            await shot(`${tag}-keyboard-${where.replace(/ /g, "-")}-tall-draft`);
            await app.run(keyboardDown);
            await app.until(`!document.documentElement.style.getPropertyValue('--app-h')`, 5_000).catch(() => null);
          } else {
            await shot(`${tag}-${where.replace(/ /g, "-")}-tall-draft`);
          }
          await app.run(clearDraft);
          await app.run(`(document.activeElement?.blur?.(), true)`);
          await wait(300);
        });
        if (quick && where === "thread") break;
      }

      // A loaded composer in a short phone with the keys up (Review 1 P2-4): a 15-line draft, two queued messages (a thread
      // waiting on its answer takes them) and a row of tags wide enough to wrap. Its box, corners and model row stay inside
      // the thread over the keys, the words keep a line or more, the strips scroll in themselves.
      if (device === "phone-se") {
        for (const [where, open] of [
          ["new discussion", openNew],
          ["thread", openThread],
        ]) {
          await scene(`${where}: loaded composer, the keys up`, async () => {
            const field = `document.querySelector('.app.r27>.th form.comp .rte')`;
            const hasQueue = `!!document.querySelector('.app.r27>.th form.comp .sendc button[aria-label=Queue]')`;
            if (where === "thread") {
              // A thread that is busy (it waits on an answer, or runs): only there does Send become Queue. One of its own,
              // waiting on a blocking ask, first; the demo's threads after it.
              const own = made(cmd(app.hub, "thread.create", { project, title: "Loaded composer" }));
              // As ask-dismiss.test.mjs raises one: the thread named in the ask, every option with what follows, one recommended.
              if (own) {
                try {
                  cmd(app.hub, "ask.raise", { thread: own, title: "Pick the release day", context: "The release notes go out once a day is picked, and the events team closes bookings on Friday.", blocking: true, parts: [{ id: "day", kind: "choice", question: "Which day do we ship?", options: [{ id: "fri", label: "Friday", consequence: "Before the weekend." }, { id: "mon", label: "Monday", consequence: "A quieter start." }], recommended: "fri" }] });
                } catch (e) {
                  console.log(`ask.raise refused: ${String(e.stdout ?? "")}${String(e.stderr ?? "")}`.slice(0, 1200));
                }
              }
              await wait(800);
              const ids = [own, ...app.world.threads.map((t) => (typeof t === "string" ? t : t?.id))].filter(Boolean);
              let busy = null;
              for (const id of ids) {
                await app.run(`__pill.go({ project: __pill.the().row('thread', ${J(id)})?.project ?? ${J(project)}, screen: { kind: "thread", id: ${J(id)} } })`);
                if (!(await app.until(`!!document.querySelector('.app.r27>.th form.comp .rte')`, 8_000).then(() => true, () => false))) continue;
                await app.run(`(${field}.focus(), true)`);
                await app.send("Input.insertText", { text: "x" });
                const q = await app.until(hasQueue, 1_500).then(() => true, () => false);
                await app.run(clearDraft);
                if (q) {
                  busy = id;
                  break;
                }
              }
              if (!busy) throw new Error(`no busy thread among ${ids.length}: nothing to queue to`);
            } else {
              await open();
            }
            await wait(300);
            if (where === "thread") {
              for (const words of ["Queued one, while it waits", "Queued two, after the first"]) {
                await app.run(`(${field}.focus(), true)`);
                await app.send("Input.insertText", { text: words });
                const q = await app.until(hasQueue, 5_000).then(() => true, () => false);
                if (!q) throw new Error("Queue went away: the thread is no longer busy");
                await app.run(`document.querySelector('.app.r27>.th form.comp .sendc button[aria-label=Queue]').click()`);
                await wait(500);
              }
              await app.until(`document.querySelectorAll('.app.r27>.th>.cmp>.qs .qr').length >= 2`, 10_000);
            }
            // Four tags, from the @ list: a row that wraps at 375.
            for (let i = 0; i < 4; i++) {
              await app.run(`(${field}.focus(), true)`);
              await app.send("Input.insertText", { text: "@" });
              const listed = await app.until(`!!document.querySelector('.mnp .mni:not([hidden]):not([data-disabled])')`, 5_000).then(() => true, () => false);
              if (!listed) break;
              await app.run(`(() => { const all = [...document.querySelectorAll('.mnp .mni:not([hidden]):not([data-disabled])')]; (all[${i}] ?? all[0]).click(); return true; })()`);
              await wait(250);
            }
            await draft(15);
            // A tag's 44px Remove (its first row's): whole inside its strip, hit at its top and its bottom edge, its ring
            // drawn whole (the strip scrolls, and clips what stands past its box).
            const hits = await app.run(`(() => { const strip = document.querySelector('.app.r27>.th>.cmp>.mns'); if (!strip) return null; const s = strip.getBoundingClientRect(); const xs = [...strip.querySelectorAll('.mnx')].map((b) => b.getBoundingClientRect()); const first = xs.filter((r) => r.top < xs[0].top + 8); return { strip: { top: Math.round(s.top), bottom: Math.round(s.bottom), right: Math.round(s.right) }, scrolls: strip.scrollHeight > strip.clientHeight + 1, scrollW: strip.scrollWidth > strip.clientWidth + 1, buttons: first.map((r) => { const x = r.left + r.width / 2; const at = (y) => { const e = document.elementFromPoint(x, y); return e?.closest('.mnx') ? 1 : (e ? e.tagName.toLowerCase() + '.' + String(e.className).trim().replace(/\\s+/g, '.') : 'none'); }; return { top: Math.round(r.top), bottom: Math.round(r.bottom), right: Math.round(r.right), w: Math.round(r.width), h: Math.round(r.height), hitTop: at(r.top + 1), hitBottom: at(r.bottom - 1) }; }) }; })()`);
            check(`${theme} ${where}, loaded, keys down: each tag's Remove 44px and whole inside its strip (no clip)`, !!hits && hits.buttons.length > 0 && hits.buttons.every((b) => b.w >= 44 && b.h >= 44 && b.top >= hits.strip.top - 0.5 && b.right <= hits.strip.right + 0.5), hits);
            check(`${theme} ${where}, loaded, keys down: each tag's Remove hit at its top and bottom edges`, !!hits && hits.buttons.every((b) => b.hitTop === 1 && b.hitBottom === 1), hits);
            check(`${theme} ${where}, loaded: the tags' strip never scrolls sideways`, !!hits && !hits.scrollW, hits);
            await shot(`${tag}-${where.replace(/ /g, "-")}-loaded-composer-tags`, true);
            await app.run(keyboardUp(vvH));
            await app.until(`document.documentElement.style.getPropertyValue('--app-h') === '${vvH}px'`, 5_000);
            await app.until(`!(${sliding})`, 3_000).catch(() => null);
            await wait(400);
            const got = await app.run(`(() => { const c = ${composer}; const strips = [...document.querySelectorAll('.app.r27>.th>.cmp>:is(.qs,.acs,.mns)')].map((e) => { const r = e.getBoundingClientRect(); return { cls: e.className, h: Math.round(r.height), top: Math.round(r.top), scrolls: e.scrollHeight > e.clientHeight + 1 }; }); return { ...c, strips, tags: document.querySelectorAll('.app.r27>.th>.cmp .mns > li').length, queued: document.querySelectorAll('.app.r27>.th>.cmp>.qs .qr').length }; })()`);
            check(`${theme} ${where}, loaded (15 lines${where === "thread" ? ", 2 queued" : ""}, ${got?.tags} tags), keys up: box, corners and model row inside the thread, above the keys`, inside(got), got);
            check(`${theme} ${where}, loaded, keys up: the words keep a line or more (>= 44px)`, !!got && got.words.h >= 44, got);
            check(`${theme} ${where}, loaded, keys up: every strip over the box inside the thread`, !!got && got.strips.every((x) => x.top >= got.th.top - 1), got?.strips);
            await shot(`${tag}-keyboard-${where.replace(/ /g, "-")}-loaded-composer`, true);
            // At its floor (the thread made too short for all of it): a chip strip still shows a whole row, unclipped.
            const floor = await app.run(`(() => { const th = document.querySelector('.app.r27>.th'); th.style.height = '320px'; th.style.maxHeight = '320px'; const out = [...document.querySelectorAll('.app.r27>.th>.cmp>:is(.acs,.mns)')].map((e) => { e.scrollTop = 0; const r = e.getBoundingClientRect(); const cs = getComputedStyle(e); const inner = r.height - parseFloat(cs.paddingTop) - parseFloat(cs.paddingBottom); const items = [...e.children].map((c) => c.getBoundingClientRect()); const first = items.filter((c) => c.top < items[0].top + 4); return { cls: e.className, h: Math.round(r.height), inner: Math.round(inner), squeezed: e.scrollHeight > e.clientHeight + 1, row: first.map((c) => [Math.round(c.top), Math.round(c.bottom)]), top: Math.round(r.top), bottom: Math.round(r.bottom) }; }); th.style.height = ''; th.style.maxHeight = ''; return out; })()`);
            check(`${theme} ${where}, a chip strip at its floor: its whole first row shown (32px inside, unclipped)`, floor.length > 0 && floor.some((f) => f.squeezed) && floor.every((f) => f.inner >= 31.5 && f.row.every(([t, b]) => t >= f.top - 0.5 && b <= f.bottom + 0.5)), floor);
            await wait(200);
            await app.run(keyboardDown);
            await app.until(`!document.documentElement.style.getPropertyValue('--app-h')`, 5_000).catch(() => null);
            await app.run(clearDraft);
            await app.run(`(document.activeElement?.blur?.(), true)`);
          });
        }
      }

      // An iPad's keys over the Attach window (from an ask comment's paperclip): it stays in what they leave.
      if (device === "tablet" || device === "tablet-land") {
        await scene("Attach's window (an ask comment's), an iPad's keys up", async () => {
          const clip = await openAskComment();
          await app.run(`(document.activeElement?.blur?.(), ${clip}.click(), true)`);
          await app.until(`!!document.querySelector('.rfw :is(.pal.rfp,.srp.rfs) input')`, 10_000);
          await app.run(`(document.querySelector('.rfw :is(.pal.rfp,.srp.rfs) input').focus(), true)`);
          await app.run(keyboardUp(vvH));
          await app.until(`document.documentElement.style.getPropertyValue('--app-h') === '${vvH}px'`, 5_000);
          await wait(500);
          const w = await app.run(`(() => { const r = document.querySelector('.rfw :is(.pal.rfp,.srp.rfs)').getBoundingClientRect(); return { top: Math.round(r.top), bottom: Math.round(r.bottom) }; })()`);
          check(`${theme} iPad Attach, keys up: inside what the keys leave (0..${vvH})`, w.top >= 0 && w.bottom <= vvH + 1, w);
          await shot(`${tag}-keyboard-attach-window`);
          await app.run(`(document.activeElement?.blur?.(), true)`);
          await app.run(keyboardDown);
          await app.run(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); document.activeElement?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); true`);
          await wait(400);
        });
      }

      if (device === "phone") {
        // The place picker's sheet (a board sheet the kit does not draw, `.pkp.pksh`): its grab centred, pulled down from
        // it the library takes it away (Escape), and it never springs back into sight.
        await scene("the place picker's sheet: grab and swipe", async () => {
          await openThread();
          await app.run(`(document.activeElement?.blur?.(), true)`);
          await app.until(`!!document.querySelector('.app.r27>.th form.comp .comp-r .u-mp-place')`, 10_000);
          await app.run(`document.querySelector('.app.r27>.th form.comp .comp-r .u-mp-place').click()`);
          await app.until(`!!document.querySelector('.pkp.upop.pksh')`, 5_000);
          await app.run(settled);
          await wait(300);
          const g = await app.run(`(() => { const s = document.querySelector('.pkp.upop.pksh'); const b = getComputedStyle(s, '::before'); const r = s.getBoundingClientRect(); return { w: b.width, h: b.height, ml: b.marginLeft, mr: b.marginRight, radius: getComputedStyle(s).borderTopLeftRadius, x: r.left + r.width / 2, y: r.top + 4, top: Math.round(r.top) }; })()`);
          check(`${theme} place picker: its grab 36x4, centred, 20px corners`, g.w === "36px" && g.h === "4px" && g.ml === g.mr && g.radius === "20px", g);
          await shot(`${tag}-place-sheet`);
          await drag(g.x, g.y, 260);
          await wait(120);
          const mid = await app.run(`(() => { const s = document.querySelector('.pkp.upop.pksh'); if (!s) return { gone: true }; const r = s.getBoundingClientRect(); return { gone: false, top: Math.round(r.top) }; })()`);
          const closed = await app.until(`!document.querySelector('.pkp.upop.pksh') || document.querySelector('.pkp.upop.pksh').getClientRects().length === 0`, 3_000).then(() => true, () => false);
          check(`${theme} place picker: pulled down from its grab, it closes`, closed, mid);
          check(`${theme} place picker: on its way out it stays down, never back in sight`, mid.gone || mid.top >= g.top + 100, { mid, was: g.top });
        });

        // The kit menu's sheet under the shell's own placing stands on the keys (`--kb`) while they are up.
        await scene("a kit menu's sheet stands on the keys", async () => {
          const bottom = await app.run(`(() => { const s = document.documentElement.style; s.setProperty('--kb', '336px'); document.documentElement.dataset.uKb = ''; const m = document.createElement('div'); m.className = 'u-menu u-menu-sheet'; m.style.height = '120px'; document.body.append(m); const b = Math.round(m.getBoundingClientRect().bottom); m.remove(); s.removeProperty('--kb'); delete document.documentElement.dataset.uKb; return b; })()`);
          check(`${theme} kit menu sheet: on the keys (bottom ${height - 336})`, Math.abs(bottom - (height - 336)) <= 1, bottom);
        });

        // A tap on nothing in the thread puts the keys away; a tap on something or a scroll never does. (Words selected in the
        // turns take the selection from the field already: one selection to a page.)
        await scene("a tap away from the keys", async () => {
          await openThread();
          const field = `document.querySelector('.app.r27>.th form.comp .rte')`;
          const up = async () => {
            await app.run(`(${field}.focus(), true)`);
            await app.run(keyboardUp(vvH));
            await app.until(`document.documentElement.hasAttribute('data-u-kb')`, 5_000);
            await wait(300);
          };
          const focused = `(() => { const f = ${field}; return document.activeElement === f || f.contains(document.activeElement); })()`;
          const tap = async (x, y, dy = 0) => {
            await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
            if (dy) for (let i = 1; i <= 6; i++) await app.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x, y: y + (dy * i) / 6 }] });
            await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
            await wait(250);
          };
          // A point of the transcript where nothing is (its own box, no child under the finger).
          const empty = `(() => { const m = document.querySelector('.app.r27>.th>.msgs'); const r = m.getBoundingClientRect(); for (let y = r.bottom - 4; y > r.top + 4; y -= 6) for (const x of [r.left + 6, r.right - 12, r.left + r.width / 2]) { const e = document.elementFromPoint(x, y); if (e === m || (e && e.closest('.app.r27>.th>.msgs') && !e.closest('a[href],button,input,textarea,select,label,summary,details,video,audio,iframe,img,canvas,pre,code,[contenteditable],[role],[tabindex],.chip,.ich,.ech,.u-btn,.ib,.btn') && !e.textContent.trim())) return { x, y }; } return null; })()`;
          await up();
          const spot = await app.run(empty);
          if (!spot) throw new Error("no empty point in the transcript");
          await tap(spot.x, spot.y, 40);
          check(`${theme} tap away: a scroll keeps the keys`, (await app.run(focused)) === true, spot);
          // A finger's tap on a control in the turns (its pointer events alone, so nothing is opened or sent): the keys stay.
          const c = await app.run(`(() => { const b = [...document.querySelectorAll('.app.r27>.th>.msgs :is(button, a[href], .ech, code)')].find((e) => e.getBoundingClientRect().width > 0); if (!b) return null; const r = b.getBoundingClientRect(); const o = { bubbles: true, pointerType: 'touch', isPrimary: true, pointerId: 77, clientX: r.left + 2, clientY: r.top + 2 }; b.dispatchEvent(new PointerEvent('pointerdown', o)); b.dispatchEvent(new PointerEvent('pointerup', o)); return b.tagName; })()`);
          await wait(150);
          if (c) check(`${theme} tap away: a tap on a ${c} keeps the keys`, (await app.run(focused)) === true, c);
          await tap(spot.x, spot.y);
          check(`${theme} tap away: a tap on nothing puts the keys away`, (await app.run(focused)) === false, spot);
          await app.run(keyboardDown);
          await app.until(`!document.documentElement.style.getPropertyValue('--app-h')`, 5_000).catch(() => null);
        });

        await scene("Attach's sheet (RefPicker, an ask comment's), the keys up", async () => {
          const clip = await openAskComment();
          await app.run(`(document.activeElement?.blur?.(), ${clip}.click(), true)`);
          await app.until(`!!document.querySelector('.rfw .srp.rfs input')`, 10_000);
          await app.run(settled);
          await wait(300);
          const look = `(() => { const s = document.querySelector('.rfw .srp.rfs'); const g = s.querySelector(':scope > .u-grab'); const r = s.getBoundingClientRect(); const gr = g?.getBoundingClientRect(); const cs = getComputedStyle(s); return { top: Math.round(r.top), bottom: Math.round(r.bottom), h: Math.round(r.height), grab: gr ? [Math.round(gr.width), Math.round(gr.height), Math.round(gr.left + gr.width / 2 - innerWidth / 2)] : null, radius: cs.borderTopLeftRadius, inner: innerHeight }; })()`;
          const at = await app.run(look);
          check(`${theme} Attach: clear of the top (>= 56px)`, !!at && at.top >= 56, at);
          check(`${theme} Attach: its grab, 36x4 and centred`, !!at?.grab && at.grab[0] === 36 && at.grab[1] === 4 && Math.abs(at.grab[2]) <= 1, at);
          check(`${theme} Attach: 20px top corners`, at?.radius === "20px", at);
          check(`${theme} Attach: a steady medium-high detent (62% of the window, 520 at most)`, !!at && at.h <= Math.min(0.62 * height, 520) + 1 && at.h >= 260, at);
          await shot(`${tag}-attach-sheet`);
          await app.run(`(() => { const f = document.querySelector('.rfw .srp.rfs input'); f.focus(); return true; })()`);
          await app.run(keyboardUp(vvH));
          await app.until(`document.documentElement.style.getPropertyValue('--app-h') === '${vvH}px'`, 5_000);
          await app.until(`!(${sliding})`, 3_000).catch(() => null);
          await wait(350);
          const up = await app.run(look);
          check(`${theme} Attach, keys up: on the keys (bottom <= ${vvH})`, !!up && up.bottom <= vvH + 1 && up.bottom >= vvH - 2, up);
          check(`${theme} Attach, keys up: clear of the top`, !!up && up.top >= 56, up);
          await app.send("Input.insertText", { text: "zzzz nothing" });
          await wait(400);
          const narrowed = await app.run(look);
          check(`${theme} Attach: one height as a search narrows it`, !!narrowed && !!up && narrowed.h === up.h, { up, narrowed });
          await shot(`${tag}-keyboard-attach-sheet`);
          await app.run(`(document.activeElement?.blur?.(), true)`);
          await app.run(keyboardDown);
          await app.until(`!document.documentElement.style.getPropertyValue('--app-h')`, 5_000).catch(() => null);
          await wait(400);
          // A short pull springs back; a long one closes it.
          const g = await app.run(`(() => { const r = document.querySelector('.rfw .srp.rfs > .u-grab').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + 2 }; })()`);
          await drag(g.x, g.y, 40);
          await wait(450);
          const back = await app.run(`(() => { const s = document.querySelector('.rfw .srp.rfs'); return s ? { open: true, t: getComputedStyle(s).translate } : { open: false }; })()`);
          check(`${theme} Attach: a short pull springs back`, !!back.open && (back.t === "none" || back.t === "0px" || back.t === "0px 0px"), back);
          const g2 = await app.run(`(() => { const r = document.querySelector('.rfw .srp.rfs > .u-grab').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + 2 }; })()`);
          await drag(g2.x, g2.y, 220);
          const closed = await app.until(`!document.querySelector('.rfw .srp.rfs')`, 3_000).then(() => true, () => false);
          check(`${theme} Attach: pulled down past its threshold, it closes`, closed, closed);
        });

        await scene("More's sheet (kit/Sheet)", async () => {
          await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
          await app.until(`!!document.querySelector('.u-dock-b[data-tab=more]')`, 10_000);
          await app.run(`document.querySelector('.u-dock-b[data-tab=more]').click()`);
          await app.until(`!!document.querySelector('.u-sheet-in .u-grab')`, 5_000);
          await app.run(settled);
          const s = await app.run(`(() => { const s = document.querySelector('.u-sheet.u-sheet-in'); const r = s.getBoundingClientRect(); const g = s.querySelector('.u-grab').getBoundingClientRect(); return { top: Math.round(r.top), radius: getComputedStyle(s).borderTopLeftRadius, grab: [Math.round(g.width), Math.round(g.height)], bottom: Math.round(r.bottom), inner: innerHeight }; })()`);
          check(`${theme} More: 20px top corners, its grab 36x4, on the foot`, s.radius === "20px" && s.grab[0] === 36 && s.grab[1] === 4 && Math.abs(s.bottom - s.inner) <= 1, s);
          check(`${theme} More: clear of the top`, s.top >= 56, s);
          await shot(`${tag}-more-sheet`);
          // Pulled down from its grab: it closes.
          const g = await app.run(`(() => { const r = document.querySelector('.u-sheet.u-sheet-in .u-grab').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + 2 }; })()`);
          await drag(g.x, g.y, 240);
          const closed = await app.until(`!document.querySelector('.u-sheet.u-sheet-in')`, 3_000).then(() => true, () => false);
          check(`${theme} More: pulled down past its threshold, it closes`, closed, closed);
        });

        await scene("the model picker, the keys up", async () => {
          // Hive's model, in New project's sheet: the picker's sheet over it (as mobile-keyboard-shots.mjs opens it).
          await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
          const plus = await app.until(`!!document.querySelector('.rail button.npr')`, 8_000).catch(() => false);
          await app.run(plus ? `document.querySelector('.rail button.npr').click()` : `window.__pillNewProject?.open(); true`);
          await app.until(`${TEAM} && document.querySelectorAll('.u-sheet.np-sh .np-role').length === 2`, 15_000);
          await openPicker(app, chipOf(".u-sheet.np-sh .np-role[data-role=hive]"));
          await wait(700);
          // Its search has the focus (the keys come with a field alone), then the keys; once more should the first miss it.
          for (let i = 0; i < 2; i++) {
            await app.until(`(() => { const f = document.querySelector('.u-mp .u-mp-q input, .u-mp input.u-mp-q, .u-mp .u-mp-q'); f?.focus(); return !!f && (document.activeElement === f || f.contains(document.activeElement)); })()`, 5_000);
            await app.run(keyboardUp(vvH));
            if (await app.until(`document.documentElement.style.getPropertyValue('--app-h') === '${vvH}px'`, 4_000).then(() => true, () => false)) break;
          }
          await app.until(`document.documentElement.style.getPropertyValue('--app-h') === '${vvH}px'`, 2_000);
          await wait(700);
          const b = await app.run(`(() => { const s = document.querySelector('.u-mp'); const r = s.getBoundingClientRect(); return { top: Math.round(r.top), bottom: Math.round(r.bottom), radius: getComputedStyle(s).borderTopLeftRadius }; })()`);
          check(`${theme} model picker, keys up: on the keys, clear of the top, 20px corners`, b.bottom <= vvH + 1 && b.top >= 0 && b.radius === "20px", b);
          await shot(`${tag}-keyboard-model-picker`);
          await app.run(`(document.activeElement?.blur?.(), true)`);
          await app.run(keyboardDown);
          await app.run(`document.querySelector('.u-mp .u-mp-sheet-h [aria-label=Close]')?.click(); true`);
          await app.until(`!document.querySelector('.u-mp')`, 10_000).catch(() => null);
          await app.run(`document.querySelector('.u-sheet.np-sh .u-sheet-x')?.click(); true`);
          await app.until(`!document.querySelector('.u-sheet.np-sh')`, 10_000).catch(() => null);
        });
      }

      if (device === "phone") {
        // Health's phone presentation (`.hp.upop.pksh`, a grid of four tracks, board9c.css): its grab as drawn, 36x4, centred
        // over the sheet and on its top, measured on the `::before`'s own box (P3-4), not read off the style sheet. The
        // phone draws no sidebar foot (App.tsx: Health is More's there), so the sheet is stood up as the Popover draws it,
        // inside the themed screen (`.scr.pd`, where the theme's surface and text colours are set, so it draws opaque),
        // with Health's sections in its grid.
        await scene("Health's sheet: its grab drawn centred", async () => {
          await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
          await app.until(`!!document.querySelector('.bd')`, 10_000);
          await app.run(`(() => { const h = document.createElement('div'); h.className = 'hp upop pksh'; h.id = 'hp-probe'; h.setAttribute('popover', 'manual'); h.setAttribute('aria-label', 'Health'); h.innerHTML = ['Hub', 'Machines', 'Sync'].map((t) => '<section class="hs" aria-label="' + t + '"><h3>' + t + '</h3><ul><li class="hl"><span class="n">Connection</span><span class="v">Direct</span></li></ul></section>').join(''); (document.querySelector('.bd .scr.pd') ?? document.querySelector('.bd .pd') ?? document.querySelector('.bd')).append(h); h.showPopover(); return true; })()`);
          await app.run(settled);
          await wait(300);
          const b = await beforeBox(app, ".hp.upop.pksh");
          const mid = b && b.before.x + b.before.w / 2 - (b.el.x + b.el.w / 2);
          check(`${theme} Health sheet: its grab drawn 36x4`, !!b && Math.abs(b.before.w - 36) <= 0.5 && Math.abs(b.before.h - 4) <= 0.5, b);
          check(`${theme} Health sheet: its grab drawn centred over the sheet (within 1px)`, !!b && Math.abs(mid) <= 1, { b, off: mid });
          check(`${theme} Health sheet: its grab on the sheet's top (6..14px in)`, !!b && b.before.y - b.el.y >= 6 && b.before.y - b.el.y <= 14, b);
          await shot(`${tag}-health-sheet`);
          await app.run(`(document.getElementById('hp-probe')?.remove(), true)`);
        });

        // Dismiss ask's phone sheet (`.akd.akd-ph`, a dialog the kit does not draw): a short pull springs back; pulled past
        // its threshold from its grab it goes (Escape), and on its way out (its veil's fade, `data-ending-style` cleared,
        // `data-closed`) it never springs back into sight (P3-1).
        await scene("Dismiss ask's sheet: a short pull, then a swipe away", async () => {
          const title = `Thread for Dismiss (${theme})`;
          cmd(app.hub, "thread.create", { project, title });
          const own = rowTitled(app.hub, "thread", title);
          if (!own) throw new Error("no thread for the ask");
          const asked = `Pick the venue (${theme})`;
          cmd(app.hub, "ask.raise", { thread: own, title: asked, context: "The spring launch needs a venue before Friday, when the events team closes bookings.", blocking: false, parts: [{ id: "venue", kind: "choice", question: "Which venue?", options: [{ id: "hall", label: "The hall", consequence: "Room for everyone." }, { id: "roof", label: "The roof", consequence: "A view, weather allowing." }], recommended: "hall" }] });
          const ask = rowTitled(app.hub, "ask", asked);
          if (!ask) throw new Error("the ask was not raised");
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}#/p/${project}/needs/${ask}` });
          await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
          await app.until(`!!document.querySelector(${J(`.main.akv[data-ask="${ask}"]`)})`, 20_000);
          await app.run(`document.fonts.ready.then(() => true)`);
          const OPEN = `(() => { const d = document.querySelector('.akd.akd-ph'); return !!d && d.getClientRects().length > 0 && d.getBoundingClientRect().height > 0 && !d.closest('[data-closed]'); })()`;
          const open = async () => {
            await app.run(`(__pillDismiss.openDismiss({ ask: ${J(ask)}, asker: "Hive", blocking: false, settled: false, from: null }), true)`);
            await app.until(OPEN, 10_000);
            await app.run(settled);
            await wait(300);
            return app.run(`(() => { const d = document.querySelector('.akd.akd-ph'); const r = d.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + 10, top: Math.round(r.top), bottom: Math.round(r.bottom), radius: getComputedStyle(d).borderTopLeftRadius }; })()`);
          };
          const at = await open();
          check(`${theme} Dismiss ask: a sheet on the foot, 20px top corners`, Math.abs(at.bottom - height) <= 1 && at.radius === "20px", at);
          await shot(`${tag}-dismiss-sheet`);
          await drag(at.x, at.y, 40);
          await wait(450);
          const back = await app.run(`(() => { const d = document.querySelector('.akd.akd-ph'); return d && d.getClientRects().length ? { open: true, t: getComputedStyle(d).translate, top: Math.round(d.getBoundingClientRect().top) } : { open: false }; })()`);
          check(`${theme} Dismiss ask: a short pull springs back`, !!back.open && (back.t === "none" || back.t === "0px" || back.t === "0px 0px") && Math.abs(back.top - at.top) <= 1, back);
          const g = await app.run(`(() => { const r = document.querySelector('.akd.akd-ph').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + 10, top: Math.round(r.top) }; })()`);
          await drag(g.x, g.y, 260);
          // Every frame of its way out: drawn no higher than 100px under where it stood.
          const out = await app.run(watchTop(".akd.akd-ph", 900));
          const closed = await app.until(`!${OPEN}`, 3_000).then(() => true, () => false);
          check(`${theme} Dismiss ask: pulled down from its grab, it closes`, closed, out);
          check(`${theme} Dismiss ask: on its way out it stays down, never back in sight`, out.least === null || out.least >= g.top + 100, { out, was: g.top });
          await wait(400);
          const after = await app.run(`(() => { const d = document.querySelector('.akd.akd-ph'); return d && d.getClientRects().length ? { drawn: true, top: Math.round(d.getBoundingClientRect().top), closed: !!d.closest('[data-closed]') } : { drawn: false }; })()`);
          check(`${theme} Dismiss ask: gone once its way out is over (nothing left in sight)`, !after.drawn || after.top >= height - 2, after);
        });

        // A sheet still rising (`u-up`, 320ms) when the keys come up: slid with them (a `translate` that composes with its
        // rise), not left to jump (P3-5). Attach's sheet (an ask comment's), its search taken at once: the keys come up
        // while it rises.
        await scene("a sheet rising as the keys come up", async () => {
          const clip = await openAskComment();
          await app.run(`(document.activeElement?.blur?.(), true)`);
          await app.run(`(() => { window.__slidSheets = []; if (!window.__hookedSheets) { window.__hookedSheets = true; const a = Element.prototype.animate; Element.prototype.animate = function (k, o) { const names = this.getAnimations?.().map((x) => x.animationName || x.id || '') ?? []; const r = a.call(this, k, o); if (Array.isArray(k) && k[0] && 'translate' in k[0]) (window.__slidAll ??= []).push(String(this.className).slice(0, 40)); if (Array.isArray(k) && k[0] && 'translate' in k[0] && this.matches?.('.rfw .srp.rfs')) window.__slidSheets.push(names); return r; }; } window.__slidAll = []; return true; })()`);
          const field = await app.run(`new Promise((done) => {
            ${clip}.click();
            const t0 = performance.now();
            const step = () => {
              const s = document.querySelector('.rfw .srp.rfs');
              const i = s?.querySelector('input');
              const rising = !!s && s.getAnimations().some((a) => a.animationName === 'u-up' && a.playState === 'running');
              if ((!rising || !i) && performance.now() - t0 < 1000) return requestAnimationFrame(step);
              i?.focus({ preventScroll: true });
              ${keyboardUp(vvH)};
              done({ rising, at: Math.round(performance.now() - t0), focus: document.activeElement?.tagName ?? null, anims: s ? s.getAnimations().map((a) => (a.animationName ?? a.transitionProperty ?? a.id) + ':' + a.playState) : [], settled: !!s?.closest('[data-settled]') });
            };
            requestAnimationFrame(step);
          })`);
          await app.until(`document.documentElement.style.getPropertyValue('--app-h') === '${vvH}px'`, 3_000);
          await wait(60);
          const slid = await app.run(`window.__slidSheets`);
          const all = await app.run(`({ all: window.__slidAll, kb: document.documentElement.style.getPropertyValue('--kb'), top: Math.round(document.querySelector('.rfw .srp.rfs')?.getBoundingClientRect().top ?? -1), cls: document.querySelector('.rfw .srp.rfs')?.className, anims: document.querySelector('.rfw .srp.rfs')?.getAnimations().map((a) => (a.animationName ?? a.id) + ':' + a.playState) })`);
          if (!slid?.length) console.log(`rising diag ${theme}: ${J({ field, all })}`);
          check(`${theme} Attach sheet: rising as the keys jump, it is slid with them (its rise still running)`, !!field?.rising && Array.isArray(slid) && slid.some((names) => names.includes("u-up")), { slid, field });
          await app.run(settled);
          await wait(300);
          const end = await app.run(`(() => { const s = document.querySelector('.rfw .srp.rfs'); if (!s) return null; const r = s.getBoundingClientRect(); return { bottom: Math.round(r.bottom), top: Math.round(r.top) }; })()`);
          check(`${theme} Attach sheet, risen with the keys: at rest on the keys (bottom ${vvH})`, !!end && Math.abs(end.bottom - vvH) <= 2, end);
          await shot(`${tag}-keyboard-attach-sheet-rising`);
          await app.run(`(document.activeElement?.blur?.(), true)`);
          await app.run(keyboardDown);
          await app.run(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); document.activeElement?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); true`);
          await app.until(`!document.documentElement.style.getPropertyValue('--app-h')`, 5_000).catch(() => null);
          await app.until(`!document.querySelector('.rfw .srp.rfs')`, 3_000).catch(() => null);
          await wait(400);
        });

        // The kit menu's sheet under the library's pointer driver (a mouse at a phone's width; a finger gets the scroll-snap
        // driver, @ui-sdk/core sheet.js `usesScrollSnap`): the driver owns its `translate` and the library slides its host. The keys come up (a field in
        // it): it moves once, to the keys, and never past where it comes to rest (P3-5).
        await scene("a kit menu's sheet (pointer driver), the keys up", async () => {
          const SLUG = "runbooks/keys-menu";
          try {
            cmd(app.hub, "wiki.write", { project, slug: SLUG, title: "Keys menu", summary: "A doc with a More menu", body: "# Keys menu\n\nA doc whose More opens the kit's menu.", expected_version: 0, change_summary: "New doc" });
          } catch {
            // Written already (the other theme).
          }
          const m = (n, v) => ({ name: n, value: v });
          // A mouse alone: the library's scroll-snap driver is a finger's (touch emulation reads as a finger whatever the media).
          await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
          await app.send("Emulation.setEmulatedMedia", { features: [m("hover", "hover"), m("pointer", "fine"), m("any-hover", "hover"), m("any-pointer", "fine")] });
          try {
            await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "wiki", slug: ${J(SLUG)} } })`);
            await app.until(`!!document.querySelector('.wk .wk-bar .wk-more')`, 15_000);
            await app.run(`document.querySelector('.wk .wk-bar .wk-more').click()`);
            await app.until(`!!document.querySelector('.u-menu.u-menu-sheet') && document.querySelectorAll('.u-menu .u-menu-i').length > 0`, 10_000);
            // Still: no motion of the sheet's or its host's running (the driver's spring up starts a frame after it opens,
            // so a settle read at once can miss it: 846 for 844 then).
            const still = `(() => { const s = document.querySelector('.u-menu.u-menu-sheet'); const running = (e) => (e?.getAnimations() ?? []).filter((a) => a.playState === 'running').length; return !!s && running(s) === 0 && running(s.parentElement) === 0; })()`;
            await app.run(settled);
            // ...and come to rest: still, on the foot, the same for 4 reads in a row (~200ms). Its rise can begin a while after
            // it opens, the sheet held closed under the screen with nothing running (read then: 1009 or 1280 for 844); one
            // that never comes up within 5s is still caught by the check below.
            await app.run(`(window.__kmFoot = { b: null, n: 0 }, true)`);
            await app.until(`(() => { const s = document.querySelector('.u-menu.u-menu-sheet'); const b = s ? Math.round(s.getBoundingClientRect().bottom) : null; const f = window.__kmFoot; f.n = f.b === b && b !== null && Math.abs(b - innerHeight) <= 1.5 && ${still} ? f.n + 1 : 0; f.b = b; return f.n >= 4; })()`, 5_000).catch(() => null);
            await wait(200);
            const was = await app.run(`(() => { const s = document.querySelector('.u-menu.u-menu-sheet'); const r = s.getBoundingClientRect(); return { driver: s.getAttribute('data-driver'), top: Math.round(r.top), bottom: Math.round(r.bottom), host: s.parentElement?.matches('[popover]') ?? false }; })()`);
            check(`${theme} kit menu sheet with a mouse: the pointer driver, on the foot`, was.driver === "pointer" && Math.abs(was.bottom - height) <= 1.5, was);
            // A field in the sheet (the probe), then the focus in it: the keys come for it. The probe makes the sheet taller
            // and the driver springs it to its new size: still again before the keys come, so only their move is measured.
            await app.run(`(() => { const s = document.querySelector('.u-menu.u-menu-sheet'); const i = document.createElement('input'); i.className = 'kb-probe'; i.setAttribute('aria-label', 'probe'); i.style.cssText = 'display:block;width:calc(100% - 32px);height:32px;margin:0 16px 8px'; s.prepend(i); return true; })()`);
            await wait(100);
            await app.run(settled);
            await app.until(still, 5_000);
            await app.run(`(() => { const i = document.querySelector('.u-menu.u-menu-sheet .kb-probe'); i.focus({ preventScroll: true }); return document.activeElement === i; })()`);
            await wait(150);
            // The keys come up in the watch's own task, before its first frame (M1): no frame of the window before them.
            const frames = await app.run(watchSheet(".u-menu.u-menu-sheet", 700, keyboardUp(vvH)));
            await app.run(settled);
            await wait(300);
            const rest = await app.run(`(() => { const s = document.querySelector('.u-menu.u-menu-sheet'); const r = s.getBoundingClientRect(); return { top: Math.round(r.top), bottom: Math.round(r.bottom), h: Math.round(r.height), kb: document.documentElement.style.getPropertyValue('--kb') }; })()`);
            const least = Math.min(...frames.map((f) => f.top));
            const slides = new Set(frames.flatMap((f) => [f.own && `own:${f.own}`, f.host && `host:${f.host}`].filter(Boolean)));
            check(`${theme} kit menu sheet (pointer driver), keys up: at rest on the keys (bottom ${vvH})`, Math.abs(rest.bottom - vvH) <= 2, rest);
            check(`${theme} kit menu sheet (pointer driver), keys up: never drawn past where it rests (no double lift)`, least >= rest.top - 2, { least, rest, slides: [...slides], frames: frames.filter((_, i) => i % 3 === 0) });
            check(`${theme} kit menu sheet (pointer driver), keys up: one slide, never its own and its host's at once`, !frames.some((f) => f.own.includes("pill-kb") && f.host), { slides: [...slides] });
            // At its new size as the library measures it for the slide (its height from its host, app.css): the driver never
            // springs it again for a shrink the shell writes a frame later, which drew it past its rest (53 for 56,
            // itm_01MAAGFMPQBKMS6NN297VGDZM6).
            // Read only in frames with the keys' viewport (`vv`), so no frame before them can count (M1).
            const keyed = frames.filter((f) => f.vv === vvH);
            check(`${theme} kit menu sheet (pointer driver), keys up: one height all the way, the driver never springs it (its host slides it alone)`, keyed.length > 0 && keyed.every((f) => f.h === rest.h && !f.own), { h: rest.h, n: keyed.length, frames: keyed.filter((f) => f.h !== rest.h || f.own).slice(0, 6) });
            await shot(`${tag}-keyboard-menu-sheet`);
            // A second jump with the sheet short enough to fit (Review 1 m2): its top moves with the keys, so the library's
            // own slide of its host is seen, both ways. The doc's menu fills what the keys leave, so all but its first two
            // rows are put out of it for this (and back after), the sheet still again before the keys move.
            await app.run(`(() => { const s = document.querySelector('.u-menu.u-menu-sheet'); [...s.querySelectorAll('.u-menu-i')].slice(2).concat([...s.querySelectorAll('[role=separator], hr')]).forEach((e) => { e.dataset.kbShort = e.style.display || '-'; e.style.display = 'none'; }); return true; })()`);
            await wait(100);
            await app.run(settled);
            await app.until(still, 5_000);
            const short = await app.run(boxOf(".u-menu.u-menu-sheet"));
            check(`${theme} kit menu sheet (pointer driver), short: fits above the keys (top ${short?.top} past the gap)`, !!short && short.top > 100 && Math.abs(short.bottom - vvH) <= 2, short);
            await move("kit menu sheet (pointer driver), short", ".u-menu.u-menu-sheet", "a second jump (a prediction bar comes)", keyboardUp(vvH - 44), { bottom: vvH - 44, vv: vvH - 44, appH: `${vvH - 44}px`, uKb: "", by: "the library", librarySlides: true });
            await move("kit menu sheet (pointer driver), short", ".u-menu.u-menu-sheet", "a second jump (the bar goes)", keyboardUp(vvH), { bottom: vvH, vv: vvH, appH: `${vvH}px`, uKb: "", by: "the library", librarySlides: true });
            await app.run(`(() => { for (const e of document.querySelectorAll('.u-menu.u-menu-sheet [data-kb-short]')) { e.style.display = e.dataset.kbShort === '-' ? '' : e.dataset.kbShort; delete e.dataset.kbShort; } return true; })()`);
            await wait(100);
            await app.run(settled);
            await app.until(still, 5_000);
            // Taller than the keys leave, so every move after the first sizes it as well as moves it (its driver springs a
            // new size): its rows and a tall room under them, still again before the keys move.
            await app.run(`(() => { const s = document.querySelector('.u-menu.u-menu-sheet'); const d = document.createElement('div'); d.className = 'kb-room'; d.style.cssText = 'flex:none;height:900px'; s.append(d); return true; })()`);
            await wait(100);
            await app.run(settled);
            await app.until(still, 5_000);
            await app.run(`(document.querySelector('.u-menu.u-menu-sheet .kb-probe')?.focus({ preventScroll: true }), true)`);
            await parity("kit menu sheet (pointer driver)", ".u-menu.u-menu-sheet", "document.querySelector('.u-menu.u-menu-sheet .kb-probe')", vvH, "menu-sheet");
            await app.run(`(document.querySelector('.kb-probe')?.remove(), document.querySelector('.kb-room')?.remove(), document.activeElement?.blur?.(), true)`);
            await app.run(keyboardDown);
            for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
            await app.until(`!document.querySelector('.u-menu .u-menu-i')`, 5_000).catch(() => null);
            await app.until(`!document.documentElement.style.getPropertyValue('--app-h')`, 5_000).catch(() => null);
          } finally {
            await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
            await app.send("Emulation.setEmulatedMedia", { features: [m("hover", "none"), m("pointer", "coarse"), m("any-hover", "none"), m("any-pointer", "coarse")] });
          }
        });
      }

      if (device === "phone") {
        // The model picker's sheet under the library's pointer driver (a mouse at a phone's width), in New project's sheet:
        // the keys' first jump, then the parity moves (itm_01MAC5SK653CAE8Z4Z7T40Q68M). Its search is the field.
        await scene("the model picker's sheet (pointer driver): the keys' every move", async () => {
          const m = (n, v) => ({ name: n, value: v });
          const MPS = ".u-mp";
          const q = "document.querySelector('.u-mp .u-mp-q input, .u-mp input.u-mp-q')";
          await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
          await app.send("Emulation.setEmulatedMedia", { features: [m("hover", "hover"), m("pointer", "fine"), m("any-hover", "hover"), m("any-pointer", "fine")] });
          try {
            await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
            const plus = await app.until(`!!document.querySelector('.rail button.npr')`, 8_000).catch(() => false);
            await app.run(plus ? `document.querySelector('.rail button.npr').click()` : `window.__pillNewProject?.open(); true`);
            await app.until(`${TEAM} && document.querySelectorAll('.u-sheet.np-sh .np-role').length === 2`, 15_000);
            await wait(400);
            await openPicker(app, chipOf(".u-sheet.np-sh .np-role[data-role=hive]"));
            await wait(700);
            await app.run(settled);
            const was = await app.run(boxOf(MPS));
            check(`${theme} model picker with a mouse: the pointer driver, a sheet on the foot`, was?.driver === "pointer" && Math.abs(was.bottom - height) <= 2, was);
            await app.until(`(() => { const f = ${q}; f?.focus({ preventScroll: true }); return !!f && document.activeElement === f; })()`, 5_000);
            await wait(150);
            await move("model picker sheet (pointer driver)", MPS, "the keys up", keyboardUp(vvH), { bottom: vvH, vv: vvH, appH: `${vvH}px`, uKb: "", by: "the library" });
            await shot(`${tag}-keyboard-model-picker-pointer`);
            await parity("model picker sheet (pointer driver)", MPS, q, vvH, "model-picker-pointer");
          } finally {
            await app.run(`(window.__pillKeyboardInset?.(0), document.activeElement?.blur?.(), ${keyboardDown})`).catch(() => null);
            await app.run(`document.querySelector('.u-mp .u-mp-sheet-h [aria-label=Close]')?.click(); true`).catch(() => null);
            await app.until(`!document.querySelector('.u-mp')`, 10_000).catch(() => null);
            await app.run(`document.querySelector('.u-sheet.np-sh .u-sheet-x')?.click(); true`).catch(() => null);
            await app.until(`!document.querySelector('.u-sheet.np-sh')`, 10_000).catch(() => null);
            await app.until(`!document.documentElement.style.getPropertyValue('--app-h')`, 5_000).catch(() => null);
            await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
            await app.send("Emulation.setEmulatedMedia", { features: [m("hover", "none"), m("pointer", "coarse"), m("any-hover", "none"), m("any-pointer", "coarse")] });
          }
        });
      }

      if (device === "desktop") {
        await scene("the desktop's Attach window (an ask comment's)", async () => {
          const clip = await openAskComment();
          await app.run(`(${clip}.click(), true)`);
          await app.until(`!!document.querySelector('.rfw .pal.rfp input')`, 10_000);
          await wait(400);
          const w = await app.run(`(() => { const r = document.querySelector('.rfw .pal.rfp').getBoundingClientRect(); return { top: Math.round(r.top), w: Math.round(r.width), grab: !!document.querySelector('.rfw .u-grab') }; })()`);
          check(`${theme} desktop Attach: a centred window, no grab`, w.top > 0 && w.w <= 640 && !w.grab, w);
          await shot(`${tag}-attach-window`);
          await app.run(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); document.activeElement?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); true`);
          await wait(400);
        });
      }
    }
  } catch (e) {
    missed.push(`${device}: ${String(e.stack ?? e).slice(0, 400)}`);
  } finally {
    await app.close();
  }
}

checks.sort((a, b) => (a.startsWith("FAIL") === b.startsWith("FAIL") ? 0 : a.startsWith("FAIL") ? -1 : 1));
writeFileSync(join(out, "notes.txt"), [...missed.map((m) => `MISSED ${m}`), ...checks].join("\n") + "\n");
console.log(`shots: ${taken} taken, ${checks.filter((c) => c.startsWith("PASS")).length} checks passed, ${checks.filter((c) => c.startsWith("FAIL")).length} failed, ${missed.length} missed`);
for (const c of [...missed.map((m) => `MISSED ${m}`), ...checks]) console.log(c);
process.exit(checks.some((c) => c.startsWith("FAIL")) || missed.length || !taken ? 1 : 0);
