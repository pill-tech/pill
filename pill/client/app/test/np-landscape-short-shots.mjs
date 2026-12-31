// Pictures of New project's sheet (kit/Sheet) on a phone on its side with the keys up, down to what Safari's bar leaves
// (itm_01MA9P1XJPTCCW2DKN3PAQJPHZ; residual of waves/active #35719) for the UI quality gate's Layer 3 pack
// (engineering/ui-quality-gate), with what each shows checked as it is taken, Ink (dark) and Paper (light):
// - a phone on its side, the keys up: 844x390 with 190px left, 667x375 with 150 and with 120. The sheet one row (Close,
//   the title, the actions) over a body that holds the name whole, the sheet standing on the keys;
// - two other kit sheets at 667x375 with 150px left (Review 1 #41706 P2-1, Step 4): a confirm with no Close ("Fork
//   thread?", its title on the 16px rail, its actions 16px from the edge) and a picker with no foot (Settings' Time zone,
//   Close kept at the end of its head);
// - the same sheet where nothing changed, for the pack's other frames: a phone upright with the keys up (508 of 844), a
//   tablet with an iPad's keys (790 of 1194), and at rest on the desktop (1440x900, a mouse), the tablet and the phone.
// Every check goes to notes.txt (FAIL lines first) and the console; the script exits 1 on a FAIL or a scene it could
// not reach. A small JPEG of each goes in jpg/ beside the PNGs.
//
//   CHROME=… node test/np-landscape-short-shots.mjs <folder> [--no-checks]
//
// `--no-checks` takes the pictures and keeps the measures with no verdict: for the same scenes drawn by an older sheet.

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { TEAM } from "./np-team.mjs";

const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "shots/np-landscape-short");
const verdicts = !process.argv.includes("--no-checks");
mkdirSync(join(out, "jpg"), { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const checks = [];
const missed = [];
const measures = [];
let taken = 0;

/** The keyboard up as iOS has it: the visual viewport `h` tall, said with its resize; a grey band where the keys are. */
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
const keyboardDown = `(() => {
  delete visualViewport.height;
  visualViewport.dispatchEvent(new Event('resize'));
  const k = document.getElementById('sim-kb');
  if (k) { if (k.matches(':popover-open')) k.hidePopover(); k.remove(); }
  return true;
})()`;
/** The sheet's parts: the sheet, its body (and its hairline), the name, Close, the title's words, the two actions. */
const parts = `(() => {
  const q = (s) => document.querySelector('.u-sheet.np-sh ' + s);
  const b = (e) => { if (!e) return null; const r = e.getBoundingClientRect(); return { l: Math.round(r.left), r: Math.round(r.right), t: Math.round(r.top), b: Math.round(r.bottom), h: Math.round(r.height), m: Math.round((r.top + r.bottom) / 2), bw: getComputedStyle(e).borderTopWidth }; };
  const t = q('.u-sheet-h > h2');
  const range = document.createRange();
  if (t) range.selectNodeContents(t);
  const tr = t ? range.getBoundingClientRect() : null;
  const body = q('.u-sheet-b');
  return {
    sheet: b(document.querySelector('.u-sheet.np-sh')),
    body: b(body), bodyH: body?.clientHeight ?? null, rule: body ? getComputedStyle(body).borderTopWidth : null,
    name: b(q('.np-name')), x: b(q('.u-sheet-x')), title: tr ? { l: Math.round(tr.left), r: Math.round(tr.right), m: Math.round((tr.top + tr.bottom) / 2) } : null,
    agent: b(q('.u-sheet-f > .np-agent')), create: b(q('.u-sheet-f > .np-create')),
    grab: q('.u-grab')?.getBoundingClientRect().height ?? 0,
    appH: document.documentElement.style.getPropertyValue('--app-h'), at: document.documentElement.dataset.uAt,
  };
})()`;

const SIDE = [
  [844, 390, 190],
  [667, 375, 150],
  [667, 375, 120],
];
const FRAMES = [
  // [device, width, height, finger, keys-up visual viewport heights]
  ["phone-landscape", 844, 390, true, [190]],
  ["phone-landscape", 667, 375, true, [150, 120]],
  ["phone", 390, 844, true, [508]],
  ["tablet", 834, 1194, true, [790]],
  ["desktop", 1440, 900, false, []],
];

for (const [device, width, height, finger, keys] of FRAMES) {
  const app = await openApp({ width, height, hover: !finger });
  const check = (what, ok, got) => checks.push(`${ok ? "PASS" : "FAIL"} ${device} ${width}x${height}: ${what}${ok ? "" : ` (got ${J(got)})`}`);
  const shot = async (name, at) => {
    measures.push(`${name}: ${J(at)}`);
    await wait(300);
    await app.shot(join(out, `${name}.png`));
    const g = await app.send("Page.captureScreenshot", { format: "jpeg", quality: 50, clip: { x: 0, y: 0, width, height, scale: 0.5 } });
    writeFileSync(join(out, "jpg", `${name}.jpg`), Buffer.from(g.data, "base64"));
    taken++;
  };
  const scene = async (what, fn) => {
    try {
      await fn();
    } catch (e) {
      missed.push(`${device} ${width}x${height}: ${what}: ${String(e.message ?? e).slice(0, 300)}`);
      await app.run(keyboardDown).catch(() => null);
      await app.run(`document.activeElement?.blur?.(); document.querySelector('.u-sheet.np-sh .u-sheet-x')?.click(); true`).catch(() => null);
      await wait(800);
    }
  };
  try {
    if (finger) {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const m = (n, v) => ({ name: n, value: v });
      await app.send("Emulation.setEmulatedMedia", { features: [m("hover", "none"), m("pointer", "coarse"), m("any-hover", "none"), m("any-pointer", "coarse")] });
    }
    for (const mode of ["ink", "paper"]) {
      const theme = mode === "ink" ? "dark" : "light";
      const tag = `${device}-${width}x${height}${finger ? "-coarse" : ""}-${theme}`;
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`document.documentElement.dataset.mode === ${J(mode)} && typeof __pill !== 'undefined' && !!document.querySelector('.col, .app')`, 30_000);
      await app.run(`document.fonts.ready.then(() => true)`);
      const open = async () => {
        await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
        const plus = await app.until(`!!document.querySelector('.rail button.npr')`, 8_000).catch(() => false);
        await app.run(plus ? `document.querySelector('.rail button.npr').click()` : `window.__pillNewProject?.open(); true`);
        await app.until(`${TEAM} && document.querySelectorAll('.u-sheet.np-sh .np-role').length === 2 && !!document.querySelector('.u-sheet.np-sh .np-name')`, 15_000);
        await wait(500);
      };
      const close = async () => {
        await app.run(`document.activeElement?.blur?.(); document.querySelector('.u-sheet.np-sh .u-sheet-x')?.click(); true`);
        await app.until(`!document.querySelector('.u-sheet.np-sh')`, 10_000);
      };

      await scene("at rest", async () => {
        await open();
        const at = await app.run(parts);
        check(`${theme} at rest: the sheet whole in the window`, !!at.sheet && at.sheet.t >= 0 && at.sheet.b <= height + 1, at.sheet);
        check(`${theme} at rest: Close after the title`, !!at.x && !!at.title && at.x.l >= at.title.r, at);
        await shot(`${tag}-rest`, at);
        await close();
      });
      if (width === 667 && keys.includes(150)) {
        const LV = 150;
        const thread = app.world.threads.map((t) => (typeof t === "string" ? t : t?.id)).find(Boolean);
        const sheetAt = (sel) => `(() => {
          const s = [...document.querySelectorAll(${J(sel)})].at(-1);
          if (!s) return null;
          const b = (e) => { if (!e) return null; const r = e.getBoundingClientRect(), cs = getComputedStyle(e); return { l: Math.round(r.left), r: Math.round(r.right), t: Math.round(r.top), b: Math.round(r.bottom), h: Math.round(r.height), m: Math.round((r.top + r.bottom) / 2), bw: cs.borderTopWidth }; };
          const t = s.querySelector(':scope > .u-sheet-h > h2');
          const range = document.createRange();
          if (t) range.selectNodeContents(t);
          const tr = t ? range.getBoundingClientRect() : null;
          return { sheet: b(s), title: tr ? { l: Math.round(tr.left), r: Math.round(tr.right), m: Math.round((tr.top + tr.bottom) / 2) } : null, x: b(s.querySelector(':scope > .u-sheet-h > .u-sheet-x')), btns: [...s.querySelectorAll(':scope > .u-sheet-f > :is(.u-btn, .btn)')].map(b), body: b(s.querySelector(':scope > .u-sheet-b')) };
        })()`;
        await scene("a confirm with no Close (Fork thread?), keys up", async () => {
          const CF = ".u-sheet.u-confirm";
          await app.run(`__pill.go({ project: __pill.the().row('thread', ${J(thread)})?.project ?? null, screen: { kind: "thread", id: ${J(thread)} } })`);
          await app.run(`(localStorage.removeItem('pill.fork.skip_confirm'), true)`);
          await app.until(`!!document.querySelector('.th .ma-fork')`, 20_000);
          await app.run(`document.querySelector('.th .ma-fork').click()`);
          await app.until(`!!document.querySelector(${J(CF)})`, 10_000);
          // The keys' band drawn and the engine let settle first (a confirm has no field: the engine would take the
          // heights back), then what they leave written by hand.
          await app.run(keyboardUp(LV));
          await wait(600);
          await app.run(`(() => { const s = document.documentElement.style; s.setProperty('--app-h', '${LV}px'); s.setProperty('--kb', '${height - LV}px'); document.documentElement.dataset.uKb = ''; return true; })()`);
          await wait(400);
          const at = await app.run(sheetAt(CF));
          const k = `${theme} confirm, keys up (${LV}px left)`;
          check(`${k}: no Close; the title on the 16px rail`, !!at && !at.x && !!at.title && Math.abs(at.title.l - at.sheet.l - 16) <= 1, at);
          check(`${k}: the actions end 16px from the edge, one row with the title, 36px pills in 44`, !!at && at.btns.length === 2 && Math.abs(at.sheet.r - at.btns[1].r - 16) <= 1 && at.btns.every((b) => Math.abs(b.m - at.title.m) <= 2 && b.h === 44 && b.bw === "4px" && b.b <= at.body.t + 1), at);
          await shot(`${tag}-keys-${LV}-confirm-no-close`, at);
          await app.run(`(() => { const s = document.documentElement.style; for (const n of ['--app-h', '--kb']) s.removeProperty(n); delete document.documentElement.dataset.uKb; return true; })()`);
          await app.run(keyboardDown);
          await app.run(`[...document.querySelectorAll(${J(CF + " .u-sheet-f button")})].find((b) => b.textContent.trim() === 'Cancel')?.click()`);
          await app.until(`!document.querySelector(${J(CF)})`, 10_000);
        });
        await scene("a picker with no foot (Settings, Time zone), keys up", async () => {
          const PK = ".u-sheet.u-sheet-in:has([role=radiogroup][aria-label='Time zone'])";
          await app.run(`(location.hash = '#/settings/general', true)`);
          const tzRow = `[...document.querySelectorAll('.us-page .us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === 'Time zone')?.querySelector('button.us-row')`;
          await app.until(`!!${tzRow} && !${tzRow}.disabled`, 20_000);
          await app.run(`${tzRow}.click()`);
          await app.until(`!!document.querySelector(${J(PK)})`, 10_000);
          await wait(400);
          await app.run(`document.querySelector(${J(PK + " .u-search input")}).focus(), true`);
          await app.run(keyboardUp(LV));
          await app.until(`document.documentElement.style.getPropertyValue('--app-h') === '${LV}px'`, 5_000);
          await app.until(`!document.getAnimations().some((a) => a.id === 'pill-kb' && a.playState === 'running')`, 2_000).catch(() => null);
          await wait(300);
          const at = await app.run(sheetAt(PK));
          const k = `${theme} picker, keys up (${LV}px left)`;
          check(`${k}: no foot; Close at the end of its head, 4px from the edge`, !!at && at.btns.length === 0 && !!at.x && !!at.title && at.x.l >= at.title.r && Math.abs(at.sheet.r - at.x.r - 4) <= 1, at);
          check(`${k}: the sheet on the keys, its body under the head`, !!at && Math.abs(at.sheet.b - LV) <= 1 && at.body.t >= at.x.b, at);
          await shot(`${tag}-keys-${LV}-picker-no-foot`, at);
          await app.run(keyboardDown);
          await app.run(`document.activeElement?.blur?.(); document.querySelector(${J(PK + " .u-sheet-x")})?.click(); true`);
          await app.until(`!document.querySelector(${J(PK)})`, 10_000);
        });
      }
      for (const LV of keys) {
        await scene(`keys up, ${LV}px left`, async () => {
          await open();
          await app.run(`document.querySelector('.u-sheet.np-sh .np-name').focus(), true`);
          await app.run(keyboardUp(LV));
          await app.until(`document.documentElement.style.getPropertyValue('--app-h') === '${LV}px'`, 5_000);
          await app.until(`!document.getAnimations().some((a) => a.id === 'pill-kb' && a.playState === 'running')`, 2_000).catch(() => null);
          await wait(300);
          const at = await app.run(parts);
          const k = `${theme} keys up (${LV}px left)`;
          check(`${k}: the sheet in what the keys leave`, !!at.sheet && at.sheet.t >= 0 && at.sheet.b <= LV + 1, at.sheet);
          check(`${k}: the name whole in the body`, !!at.name && !!at.body && at.name.t >= at.body.t && at.name.b <= at.body.b && at.name.b <= LV + 1, { name: at.name, body: at.body });
          if (SIDE.some(([w, h, v]) => w === width && h === height && v === LV)) {
            check(`${k}: the phone's frame`, at.at === "phone", at.at);
            check(`${k}: the body is --app-h less 57 (one 44px row, its hairline, the top's 12)`, at.bodyH >= LV - 58, at.bodyH);
            check(`${k}: no grab; a hairline over the body`, at.grab === 0 && at.rule === "1px", { grab: at.grab, rule: at.rule });
            const row = [at.x, at.agent, at.create];
            check(`${k}: Close, the title, the other way in and Create on one row over the body`, row.every((p) => p && Math.abs(p.m - at.title.m) <= 2 && p.b <= at.body.t + 1) && at.x.r <= at.title.l && at.title.r <= at.agent.l && at.agent.r <= at.create.l, row);
            check(`${k}: every control a finger wide, in sight`, row.every((p) => p && p.h >= 44 && p.r <= width && p.l >= 0), row);
            check(`${k}: the actions 36px pills in their 44px boxes`, [at.agent, at.create].every((p) => p && p.h === 44 && p.bw === "4px"), [at.agent, at.create]);
          }
          await shot(`${tag}-keys-${LV}`, at);
          await app.run(keyboardDown);
          await close();
        });
      }
    }
  } finally {
    await app.close();
  }
}

const shown = verdicts ? checks : checks.map((c) => c.replace(/^(PASS|FAIL) /, "SEEN "));
const lines = [...missed.map((m) => `MISSED ${m}`), ...shown.filter((c) => c.startsWith("FAIL")), ...shown.filter((c) => !c.startsWith("FAIL")), "", "Measures:", ...measures];
writeFileSync(join(out, "notes.txt"), `${lines.join("\n")}\n`);
console.log(lines.join("\n"));
console.log(`${taken} pictures in ${out}`);
const failed = verdicts && checks.some((c) => c.startsWith("FAIL"));
process.exit(missed.length || failed ? 1 : 0);
