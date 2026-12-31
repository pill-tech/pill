// Pictures of the keyboard and the shell (itm_01M9Z7235TVPKY5ZV4MPVRMNA0; waves/active #18443) for the UI quality
// gate's Layer 3 pack (engineering/ui-quality-gate), with what each shows checked as it is taken:
// - Desktop 1440x900 (a mouse), tablet 834x1194 and phone 390x844 (both a finger), Ink (dark) and Paper (light): a
//   thread at rest, its composer at the foot;
// - on the phone, the keyboard up as iOS has it (the visual viewport 508px of the 844, the window unchanged; a grey
//   band stands for the keys, drawn over everything): the thread's composer, New project's sheet (kit/Sheet) with its
//   name focused, the model picker's search (kit/ModelPicker), Search (`.srp`) and an Inbox ask's field. Each is
//   checked to end at or above the keyboard's top (508), its field in sight, and the composer's slide (WAAPI
//   `pill-kb`) to have run.
// - Residuals (waves/active #21847): New project's body keeps 16px under its last row with the keys up (M1); on the
//   tablet, its sheet centred in what an iPad's keys leave (M7); on the phone, with the visual viewport panned 200px
//   down (iOS's `offsetTop`), Go to file, Review and the setup guide start where it does and end at the keys (M5).
// Every check goes to notes.txt (FAIL lines first) and the console; the script exits 1 on a FAIL or a scene it could
// not reach. A small JPEG of each goes in jpg/ beside the PNGs, to carry back from a cloud sandbox's log.
//
//   CHROME=… node test/mobile-keyboard-shots.mjs <folder>

import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { chipOf, openPicker } from "./model-picker-ui.mjs";
import { TEAM } from "./np-team.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "shots/mobile-keyboard");
mkdirSync(join(out, "jpg"), { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const checks = [];
const missed = [];
let taken = 0;

/** The visual viewport's height with the keyboard up (an iPhone 14's 844, less a 336px keyboard). */
const KB_VV = 508;
/** A tablet's (an 11" iPad's 1194, less a 404px keyboard). */
const TAB_VV = 790;
/** iOS's pan: the visual viewport slid this far down the window with the keys up, 508px of it seen. */
const PAN = 200;

/**
 * The keyboard up as iOS has it: the visual viewport shortened (the window and the layout viewport unchanged) and said
 * with its resize; a grey band where the keys would be, a manual popover so it stands over the top layer too.
 */
const keyboardUp = (h = KB_VV) => `(() => {
  Object.defineProperty(visualViewport, 'height', { configurable: true, get: () => ${h} });
  visualViewport.dispatchEvent(new Event('resize'));
  let k = document.getElementById('sim-kb');
  if (!k) {
    k = document.createElement('div');
    k.id = 'sim-kb';
    k.setAttribute('popover', 'manual');
    k.textContent = 'keyboard (simulated)';
    document.body.append(k);
  }
  k.style.cssText = 'position:fixed;inset:auto 0 0 0;width:100%;height:' + (Math.max(document.documentElement.clientHeight - ${h}, parseFloat(document.documentElement.style.getPropertyValue('--kb')) || 0, ${h} >= document.documentElement.clientHeight ? 336 : 0)) + 'px;margin:0;padding:0;border:0;background:repeating-linear-gradient(180deg,#9a9da3 0 1px,#cfd2d7 1px 54px);opacity:.94;display:grid;place-items:center;font:600 13px system-ui;color:#2a2b2e;pointer-events:none';
  if (k.matches(':popover-open')) k.hidePopover();
  k.showPopover();
  return true;
})()`;
/**
 * The visual viewport panned (`PAN` down, `KB_VV` seen) as viewport.ts writes it, and the keys' band under it: written
 * by hand with no field focused, so the engine (which measures only on an event) leaves it on.
 */
const panOn = `(() => {
  const s = document.documentElement.style;
  s.setProperty('--vv-top', '${PAN}px');
  s.setProperty('--app-h', '${KB_VV}px');
  s.setProperty('--kb', (document.documentElement.clientHeight - ${PAN + KB_VV}) + 'px');
  document.documentElement.dataset.uKb = '';
  let k = document.getElementById('sim-kb');
  if (!k) { k = document.createElement('div'); k.id = 'sim-kb'; k.setAttribute('popover', 'manual'); k.textContent = 'keyboard (simulated)'; document.body.append(k); }
  k.style.cssText = 'position:fixed;inset:auto 0 0 0;width:100%;height:' + (document.documentElement.clientHeight - ${PAN + KB_VV}) + 'px;margin:0;padding:0;border:0;background:repeating-linear-gradient(180deg,#9a9da3 0 1px,#cfd2d7 1px 54px);opacity:.94;display:grid;place-items:center;font:600 13px system-ui;color:#2a2b2e;pointer-events:none';
  if (k.matches(':popover-open')) k.hidePopover();
  k.showPopover();
  return true;
})()`;
const panOff = `(() => {
  const s = document.documentElement.style;
  for (const n of ['--vv-top', '--app-h', '--kb']) s.removeProperty(n);
  delete document.documentElement.dataset.uKb;
  const k = document.getElementById('sim-kb');
  if (k) { if (k.matches(':popover-open')) k.hidePopover(); k.remove(); }
  return true;
})()`;
/** The keyboard away: the visual viewport whole again, the band gone. */
const keyboardDown = `(() => {
  delete visualViewport.height;
  visualViewport.dispatchEvent(new Event('resize'));
  const k = document.getElementById('sim-kb');
  if (k) { if (k.matches(':popover-open')) k.hidePopover(); k.remove(); }
  return true;
})()`;
/** Where a part ends and whether its field shows: `{ bottom, top, field }` (null when it is not drawn). */
const box = (sel) => `(() => {
  const e = document.querySelector(${J(sel)});
  if (!e) return null;
  const r = e.getBoundingClientRect();
  const f = document.activeElement;
  const fr = f && f !== document.body ? f.getBoundingClientRect() : null;
  return { top: Math.round(r.top), bottom: Math.round(r.bottom), field: fr ? { top: Math.round(fr.top), bottom: Math.round(fr.bottom), tag: f.tagName, cls: String(f.className).slice(0, 40) } : null, appH: document.documentElement.style.getPropertyValue('--app-h'), kb: document.documentElement.style.getPropertyValue('--kb') };
})()`;
const slid = `document.getAnimations().some((a) => a.id === 'pill-kb')`;
const sliding = `document.getAnimations().some((a) => a.id === 'pill-kb' && a.playState === 'running')`;
const focusField = (sel) => `(() => { const f = document.querySelector(${J(sel)}); if (!f) return false; f.focus(); return document.activeElement === f || f.contains(document.activeElement); })()`;

function cmd(hub, name, args, thread) {
  return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", hub]).toString());
}
const made = (o) => o?.result?.output?.row?.id ?? o?.output?.row?.id ?? o?.result?.output?.ask?.id ?? null;

for (const [device, width, height, finger] of [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
]) {
  const app = await openApp({ width, height, hover: !finger });
  const check = (what, ok, got) => checks.push(`${ok ? "PASS" : "FAIL"} ${device}: ${what}${ok ? "" : ` (got ${J(got)})`}`);
  const shot = async (name) => {
    await wait(350);
    await app.shot(join(out, `${name}.png`));
    // At CSS pixels (half the PNG's 2x), small enough that every one fits a cloud sandbox's kept log.
    const g = await app.send("Page.captureScreenshot", { format: "jpeg", quality: 45, clip: { x: 0, y: 0, width, height, scale: 0.5 } });
    writeFileSync(join(out, "jpg", `${name}.jpg`), Buffer.from(g.data, "base64"));
    taken++;
  };
  const scene = async (what, fn) => {
    try {
      await fn();
    } catch (e) {
      missed.push(`${device}: ${what}: ${String(e.message ?? e).slice(0, 300)}`);
      // Whatever the scene left: the window's own height back, no native keys, the keys down, the picker and sheet shut.
      await app.run(`(window.__ih !== undefined && (window.__ih ? Object.defineProperty(window, 'innerHeight', window.__ih) : delete window.innerHeight), delete window.__ih, window.__pillKeyboardInset?.(0), true)`).catch(() => null);
      await app.run(keyboardDown).catch(() => null);
      await app.run(`document.activeElement?.blur?.(); document.querySelector('.u-mp .u-mp-sheet-h [aria-label=Close]')?.click(); setTimeout(() => document.querySelector('.u-sheet.np-sh .u-sheet-x')?.click(), 300); true`).catch(() => null);
      await wait(800);
    }
  };
  try {
    if (finger) {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const m = (n, v) => ({ name: n, value: v });
      await app.send("Emulation.setEmulatedMedia", { features: [m("hover", "none"), m("pointer", "coarse"), m("any-hover", "none"), m("any-pointer", "coarse")] });
    }
    // An ask with a field of words, for the Inbox's open ask.
    const project = app.world.projects[0];
    const thread = app.world.threads.find((t) => t) ?? null;
    const threadId = typeof thread === "string" ? thread : thread?.id;
    const askThread = made(cmd(app.hub, "thread.create", { project, title: "Keyboard shots" }));
    const ask = made(cmd(app.hub, "ask.raise", { title: "Name the release", context: "The release needs a name before the notes go out.", parts: [{ id: "name", kind: "text", question: "What do we call it?" }] }, askThread));
    if (!ask) missed.push(`${device}: no ask raised for the Inbox scene`);

    for (const mode of ["ink", "paper"]) {
      const theme = mode === "ink" ? "dark" : "light";
      const tag = `${device}-${width}x${height}${finger ? "-coarse" : ""}-${theme}`;
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`document.documentElement.dataset.mode === ${J(mode)} && typeof __pill !== 'undefined' && !!document.querySelector('.col, .app')`, 30_000);
      await app.run(`document.fonts.ready.then(() => true)`);
      // The rail's + where it is drawn; on a phone (the rail in the drawer) as Home's project strip opens it.
      const openNewProject = async () => {
        await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
        const plus = await app.until(`!!document.querySelector('.rail button.npr')`, 8_000).catch(() => false);
        await app.run(plus ? `document.querySelector('.rail button.npr').click()` : `window.__pillNewProject?.open(); true`);
        await app.until(`${TEAM} && document.querySelectorAll('.u-sheet.np-sh .np-role').length === 2 && !!document.querySelector('.u-sheet.np-sh .np-name')`, 15_000);
      };
      const openThread = async () => {
        await app.run(`__pill.go({ project: __pill.the().row('thread', ${J(threadId)})?.project ?? ${J(project)}, screen: { kind: "thread", id: ${J(threadId)} } })`);
        await app.until(`!!document.querySelector('.app.r27>.th form.comp .rte')`, 20_000);
      };

      await scene("a thread at rest", async () => {
        await openThread();
        await app.run(`(() => { const m = document.querySelector('.app.r27>.th>.msgs'); if (m) m.scrollTop = m.scrollHeight; return true; })()`);
        const b = await app.run(box(".app.r27>.th>.cmp, .app.r27>.th form.comp"));
        check(`${theme} thread at rest: the composer on screen`, !!b && b.bottom <= height + 1 && b.bottom > height - 260, b);
        await shot(`${tag}-thread`);
      });

      if (device === "tablet") {
        await scene("New project (kit/Sheet) on a tablet, the keys up", async () => {
          await openNewProject();
          await wait(400);
          await app.run(focusField(".u-sheet.np-sh .np-name"));
          await app.run(keyboardUp(TAB_VV));
          await app.until(`document.documentElement.style.getPropertyValue('--app-h') === '${TAB_VV}px'`, 5_000);
          await app.until(`!(${sliding})`, 2_000);
          await wait(200);
          const b = await app.run(box(".u-sheet.np-sh"));
          check(`${theme} tablet New project: centred in what the keys leave (#21847 M7)`, !!b && Math.abs((b.top + b.bottom) / 2 - TAB_VV / 2) <= 2 && b.top >= 0 && b.bottom <= TAB_VV, b);
          check(`${theme} tablet New project: the name field in sight`, !!b?.field && b.field.top >= 0 && b.field.bottom <= TAB_VV, b?.field);
          await shot(`${tag}-keyboard-${TAB_VV}-new-project-sheet`);
          await app.run(`document.activeElement?.blur?.(); true`);
          await app.run(keyboardDown);
          await app.run(`document.querySelector('.u-sheet.np-sh .u-sheet-x')?.click(); true`);
          await app.until(`!document.querySelector('.u-sheet.np-sh')`, 10_000);
        });
      }
      if (device !== "phone") continue;
      const kbTag = `${tag}-keyboard-${KB_VV}`;
      const panTag = `${tag}-panned-${PAN}`;
      /** An overlay fixed to the window, with the visual viewport panned: from the pan's top to the keys, once. */
      const panned = async (what, sel, name) => {
        // No field, and the engine's checks after a focus or a blur run out, before the pan is written by hand.
        await app.run(`(document.activeElement?.blur?.(), true)`);
        await wait(650);
        await app.run(panOn);
        await wait(150);
        const b = await app.run(box(sel));
        check(`${theme} ${what}: starts where the panned visual viewport does (top ${PAN}, #21847 M5)`, !!b && b.top === PAN, b);
        check(`${theme} ${what}: ends at the keys (bottom ${PAN + KB_VV})`, !!b && b.bottom === PAN + KB_VV, b);
        await shot(`${panTag}-${name}`);
        await app.run(panOff);
      };
      const escape = `(document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })), document.activeElement?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })), true)`;


      await scene("the thread's composer, the keyboard up", async () => {
        await openThread();
        await app.run(`(() => { const m = document.querySelector('.app.r27>.th>.msgs'); if (m) m.scrollTop = m.scrollHeight; return true; })()`);
        await app.run(focusField(".app.r27>.th form.comp .rte"));
        await app.run(keyboardUp());
        await app.until(`document.documentElement.style.getPropertyValue('--app-h') === '${KB_VV}px'`, 5_000);
        const didSlide = await app.run(slid);
        check(`${theme} composer: slid up (WAAPI pill-kb)`, didSlide === true, didSlide);
        await app.until(`!(${sliding})`, 2_000);
        const b = await app.run(box(".app.r27>.th>.cmp"));
        check(`${theme} composer: above the keyboard (bottom <= ${KB_VV})`, !!b && b.bottom <= KB_VV + 1 && b.bottom > KB_VV - 200, b);
        const atEnd = await app.run(`(() => { const m = document.querySelector('.app.r27>.th>.msgs'); return m ? m.scrollHeight - m.scrollTop - m.clientHeight : null; })()`);
        check(`${theme} composer: the thread kept at its end`, atEnd === null || atEnd <= 64, atEnd);
        await shot(`${kbTag}-thread-composer`);
        await app.run(`document.activeElement?.blur?.(); true`);
        await app.run(keyboardDown);
        await app.until(`!document.documentElement.style.getPropertyValue('--app-h')`, 5_000);
      });

      await scene("New project (kit/Sheet), the keyboard up", async () => {
        await openNewProject();
        await wait(400);
        await app.run(focusField(".u-sheet.np-sh .np-name"));
        await app.run(keyboardUp());
        await app.until(`document.documentElement.style.getPropertyValue('--app-h') === '${KB_VV}px'`, 5_000);
        await app.until(`!(${sliding})`, 2_000);
        await wait(200);
        const b = await app.run(box(".u-sheet.np-sh"));
        check(`${theme} New project: the sheet stands on the keyboard (bottom <= ${KB_VV})`, !!b && b.bottom <= KB_VV + 1 && b.bottom >= KB_VV - 2, b);
        check(`${theme} New project: the name field in sight`, !!b?.field && b.field.top >= 0 && b.field.bottom <= KB_VV, b?.field);
        const pad = await app.run(`getComputedStyle(document.querySelector('.u-sheet.np-sh .u-sheet-b')).paddingBottom`);
        check(`${theme} New project: 16px under the body's last row with the keys up (#21847 M1)`, pad === "16px", pad);
        // The body scrolled to its end, so the picture shows that room: its last row 16px clear of the actions' hairline.
        const end = await app.run(`(() => { const b = document.querySelector('.u-sheet.np-sh .u-sheet-b'); b.scrollTop = b.scrollHeight; const f = document.querySelector('.u-sheet.np-sh .u-sheet-f'); const last = b.lastElementChild; return { scrolled: Math.round(b.scrollTop), room: f && last ? Math.round(f.getBoundingClientRect().top - last.getBoundingClientRect().bottom) : null }; })()`);
        check(`${theme} New project: scrolled to its end, the last row at least 16px over the actions (#21847 M1)`, !!end && end.room !== null && end.room >= 15, end);
        await shot(`${kbTag}-new-project-sheet`);
        await app.run(`document.activeElement?.blur?.(); true`);
        await app.run(keyboardDown);
        await app.run(`document.querySelector('.u-sheet.np-sh .u-sheet-x')?.click(); true`);
        await app.until(`!document.querySelector('.u-sheet.np-sh')`, 10_000);
      });

      // The picker three ways: Safari (the library sees the keys), an iOS home-screen app (A.1: the window as short as
      // the visual viewport, the library sees none) and the native app's keys (the library sees none).
      for (const [mode, suffix] of [
        ["safari", ""],
        ["a1", "-a1-pwa"],
        ["native", "-native"],
      ]) {
        await scene(`the model picker's search (kit/ModelPicker, ${mode}), the keyboard up`, async () => {
          // Hive's model, in New project's sheet: the picker's sheet over it.
          await openNewProject();
          await openPicker(app, chipOf(".u-sheet.np-sh .np-role[data-role=hive]"));
          await wait(700);
          await app.run(focusField(".u-mp .u-mp-q input, .u-mp input.u-mp-q, .u-mp .u-mp-q"));
          if (mode === "safari") await app.run(keyboardUp());
          else if (mode === "a1") await app.run(`(window.__ih = Object.getOwnPropertyDescriptor(window, 'innerHeight') ?? null, Object.defineProperty(window, 'innerHeight', { configurable: true, get: () => ${KB_VV} }), ${keyboardUp()})`);
          else await app.run(`(window.__pillKeyboardInset(336), ${keyboardUp(844)})`);
          await app.until(`document.documentElement.style.getPropertyValue('--app-h') === '${KB_VV}px' && document.documentElement.style.getPropertyValue('--kb') === '336px'`, 5_000);
          await wait(700);
          const b = await app.run(box(".u-mp"));
          const row = await app.run(box(".u-mp .u-mp-row"));
          check(`${theme} model picker (${mode}): the sheet stands on the keyboard (bottom <= ${KB_VV})`, !!b && b.bottom <= KB_VV + 1 && b.bottom >= KB_VV - 2, b);
          check(`${theme} model picker (${mode}): never taller than what the keyboard leaves`, !!b && b.top >= 0, b);
          check(`${theme} model picker (${mode}): its search in sight`, !!b?.field && b.field.top >= 0 && b.field.bottom <= KB_VV, b?.field);
          check(`${theme} model picker (${mode}): its first row in sight`, !!row && row.bottom <= KB_VV, row);
          await shot(`${kbTag}-model-picker-search${suffix}`);
          await app.run(`document.activeElement?.blur?.(); true`);
          if (mode === "a1") await app.run(`(window.__ih ? Object.defineProperty(window, 'innerHeight', window.__ih) : delete window.innerHeight, delete window.__ih, true)`);
          if (mode === "native") await app.run(`(window.__pillKeyboardInset(0), true)`);
          await app.run(keyboardDown);
          await app.run(`document.querySelector('.u-mp .u-mp-sheet-h [aria-label=Close]')?.click(); true`);
          await app.until(`!document.querySelector('.u-mp')`, 10_000);
          await app.run(`document.querySelector('.u-sheet.np-sh .u-sheet-x')?.click(); true`);
          await app.until(`!document.querySelector('.u-sheet.np-sh')`, 10_000);
          await app.until(`!document.documentElement.style.getPropertyValue('--app-h')`, 5_000);
        });
      }

      await scene("Search (.srp), the keyboard up", async () => {
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
        await wait(300);
        await app.run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true })); true`);
        await app.until(`!!document.querySelector('.app > .srw .srp input')`, 10_000);
        await app.run(focusField(".app > .srw .srp input"));
        await app.run(keyboardUp());
        await app.until(`document.documentElement.style.getPropertyValue('--app-h') === '${KB_VV}px'`, 5_000);
        await wait(200);
        const b = await app.run(box(".app > .srw .srp"));
        check(`${theme} Search: ends at the keyboard (bottom <= ${KB_VV})`, !!b && b.bottom <= KB_VV + 1 && b.bottom >= KB_VV - 2, b);
        check(`${theme} Search: its field in sight`, !!b?.field && b.field.top >= 0 && b.field.bottom <= KB_VV, b?.field);
        await shot(`${kbTag}-search`);
        await app.run(`document.activeElement?.blur?.(); true`);
        await app.run(keyboardDown);
        await app.run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' })); document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); true`);
      });

      await scene("an Inbox ask's field, the keyboard up", async () => {
        // The ask open on its own, as the Inbox opens it (`#/inbox/<ask>`).
        await app.run(`(location.hash = ${J(`#/inbox/${encodeURIComponent(ask)}`)}, true)`);
        const field = `.main.akv[data-ask="${ask}"] :is(textarea, input[type=text], input:not([type]))`;
        await app.until(`!!document.querySelector(${J(field)})`, 15_000);
        await app.run(focusField(field));
        await app.run(keyboardUp());
        await app.until(`document.documentElement.style.getPropertyValue('--app-h') === '${KB_VV}px'`, 5_000);
        await app.until(`!(${sliding})`, 2_000);
        await wait(250);
        const b = await app.run(box(`.main.akv[data-ask="${ask}"]`));
        check(`${theme} Inbox ask: the page ends at the keyboard (bottom <= ${KB_VV})`, !!b && b.bottom <= KB_VV + 1, b);
        check(`${theme} Inbox ask: its field in sight, above the answer bar`, !!b?.field && b.field.top >= 0 && b.field.bottom <= KB_VV, b?.field);
        const bar = await app.run(box(".akb"));
        if (bar) check(`${theme} Inbox ask: the answer bar above the keyboard`, bar.bottom <= KB_VV + 1, bar);
        await shot(`${kbTag}-inbox-ask`);
        await app.run(`document.activeElement?.blur?.(); true`);
        await app.run(keyboardDown);
      });

      await scene("Go to file, the visual viewport panned", async () => {
        // ⌘P is the desktop's: opened in a desktop's window, then the window narrowed to the phone's.
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
        await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
        try {
          await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
          await wait(400);
          await app.run(`(document.dispatchEvent(new KeyboardEvent('keydown', { key: 'p', ctrlKey: true, metaKey: true, bubbles: true, cancelable: true })), true)`);
          await app.until(`!!document.querySelector('.fx-goto')`, 10_000);
        } finally {
          await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
          await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        }
        await app.until(`!!document.querySelector('.fx-goto[data-at=phone]')`, 10_000);
        await panned("Go to file", ".fx-goto[data-at=phone]", "go-to-file");
        await app.run(escape);
        await app.until(`!document.querySelector('.fx-goto')`, 10_000);
      });

      await scene("Review, the visual viewport panned", async () => {
        await openThread();
        const svg = `data:image/svg+xml,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="800" height="400"><rect width="800" height="400" fill="#c9ccd1"/><circle cx="400" cy="200" r="90" fill="#8d9096"/></svg>')}`;
        await app.run(`(__pill.canvas.review({ kind: "image", name: "shots/pan.png", src: ${J(svg)} }, ${J(threadId)}), true)`);
        await app.until(`!!document.querySelector('.rvw .rvx .rvi') && document.querySelector('.rvw .rvx .rvi').complete`, 10_000);
        await panned("Review", ".rvw .rvx", "review");
        await app.run(escape);
        await app.until(`!document.querySelector('.rvw .rvx .rvi')`, 5_000).catch(() => null);
      });

      await scene("The setup guide, the visual viewport panned", async () => {
        await app.run(`(__pill.onboarding.open(), true)`);
        await app.until(`!!document.querySelector('.onbw')`, 10_000);
        await panned("The setup guide", ".onbw", "onboarding");
        await app.run(`(__pill.onboarding.close(), true)`);
        await app.until(`!document.querySelector('.onbw')`, 5_000).catch(() => null);
      });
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
