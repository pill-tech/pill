// Routines' pane (`.main.rt-host`) is a definite host for the kit's page, as Agents', Usage's, the Wiki's and Files'
// panes are. Without one it was 9c's scrolling grid on the desktop (the pane scrolled 36px round the New routine form's
// own scrolling body) and, in the phone's flex column, only as tall as what it held: the routines list stopped at 359px
// of a 770px frame, and the New routine form's foot (its Create button, the page's `foot`) sat under 1546px of fields
// and scrolled away with them. Drawn in the app at the desktop's, an iPad's and a phone's widths, in Ink and Paper: the
// pane runs to the frame's end (the screen's foot, or the phone's dock), the page fills it, nothing but the page's body
// scrolls, and on the phone the form's foot stays at the pane's end however far the fields are scrolled. The phone's
// New and Edit forms are a focused flow (K20, ruling 9): their foot is the kit's `PhoneFoot`, so the dock goes away
// while they are up and comes back when they close, and the pane and its foot end at the screen's foot.
// ROUTINES_SHOTS=dir keeps a picture of each view.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// The pane's geometry: its page, whether anything but the page's body scrolls, and where the frame's content ends.
const PANE = (host) => `(() => {
  const main = document.querySelector('.app.r27 > .main.${host}'), page = main?.querySelector(':scope > .u-page');
  if (!main || !page) return null;
  const m = main.getBoundingClientRect(), p = page.getBoundingClientRect(), d = document.scrollingElement;
  const a = main.parentElement, ar = a.getBoundingClientRect(), as = getComputedStyle(a);
  const end = ar.bottom - parseFloat(as.paddingBottom) - parseFloat(as.borderBottomWidth);
  const foot = page.querySelector(':scope > .u-pfoot'), f = foot?.getBoundingClientRect();
  const body = page.querySelector(':scope > .u-body');
  return {
    phone: a.classList.contains('phn'), main: Math.round(m.height), page: Math.round(p.height),
    mainScrolls: main.scrollHeight > main.clientHeight + 1, docScrolls: d.scrollHeight > d.clientHeight + 1,
    bottom: Math.round(m.bottom), end: Math.round(end), vh: innerHeight,
    dock: { off: document.documentElement.dataset.uDock === 'off', drawn: !!document.querySelector('.u-dock') },
    notice: document.querySelector('.uphr')?.dataset.at ?? null,
    flowFoot: !!foot?.querySelector(':scope > .u-phone-foot > .rt-foot'),
    foot: f ? { top: Math.round(f.top), bottom: Math.round(f.bottom), h: Math.round(f.height) } : null,
    body: body ? { scrolls: body.scrollHeight > body.clientHeight + 1, bottom: Math.round(body.getBoundingClientRect().bottom) } : null,
  };
})()`;
const fills = (p) => !!p && p.main > 0 && Math.abs(p.page - p.main) <= 1 && Math.abs(p.bottom - p.end) <= 1 && !p.mainScrolls && !p.docScrolls;
// The dock's state as the shell writes it (`Dock.tsx`): away under a flow's foot, or back and drawn.
const DOCK_OFF = `document.documentElement.dataset.uDock === 'off' && !document.querySelector('.u-dock')`;
const DOCK_UP = `document.documentElement.dataset.uDock !== 'off' && !!document.querySelector('.u-dock')`;
const press = (sel, words) => `(() => { const b = [...document.querySelectorAll(${J(sel)})].find((x) => x.textContent.trim() === ${J(words)} || x.getAttribute('aria-label') === ${J(words)}); b?.click(); return !!b; })()`;

test("Routines' pane holds its page: the list, a routine and the New routine form fill it, and the phone's form keeps its foot (#rt-host)", { timeout: 300_000 }, async (t) => {
  const shots = process.env.ROUTINES_SHOTS;
  if (shots) (await import("node:fs")).mkdirSync(shots, { recursive: true });
  const app = await openApp({ hover: true, signal: t.signal });
  t.after(() => app.close());
  const project = app.world.projects[0];
  const root = `window.__pill.go({ project: ${J(project)}, screen: { kind: "runs" } })`;
  const title = `document.querySelector('.main .rt-pane .u-bar-t')?.textContent.trim()`;
  // The mouse's width first: turning touch off again drops the launch flags' mouse on a headless Chrome (layout-lint).
  for (const [w, h, finger] of [[1440, 900, false], [834, 1194, true], [390, 844, true]]) {
    for (const mode of ["ink", "paper"]) {
      const at = `${w}x${h} ${mode}`;
      await app.send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 2, mobile: finger });
      if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
      const phone = w === 390;
      // On the phone: the dock is up on a screen that keeps it, and gone (with no room kept for it) under a flow's foot.
      const docked = (p, what) => {
        assert.ok(p.dock.drawn && !p.dock.off && p.end < p.vh, `${at} ${what}: the dock is up ${J(p)}`);
        assert.equal(p.notice, "dock", `${at} ${what}: the hub's update notice stands over the dock ${J(p)}`);
      };
      const focused = (p, what) => {
        assert.ok(p.dock.off && !p.dock.drawn, `${at} ${what}: the dock is away under the form's foot (ruling 9) ${J(p)}`);
        assert.ok(p.flowFoot, `${at} ${what}: the foot is the kit's flow foot ${J(p)}`);
        // With the dock away the hub's update notice has no dock to stand over (`shell/dockOn.ts`, `footsUp`).
        assert.notEqual(p.notice, "dock", `${at} ${what}: the hub's update notice keeps no room for the dock ${J(p)}`);
        assert.ok(Math.abs(p.bottom - p.vh) <= 1 && Math.abs(p.foot.bottom - p.vh) <= 1, `${at} ${what}: the pane and its foot end at the screen's foot ${J(p)}`);
      };

      // The list.
      await app.run(root);
      await app.until(`!!document.querySelector('.main.rt-host .rt-listpg') && !!document.querySelector('.main .rl :is(.rt-row, a, button)')`, 20_000);
      await sleep(250);
      let pane = await app.run(PANE("rt-host"));
      assert.equal(pane?.phone, phone, `${at}: the frame is the phone's at 390 only ${J(pane)}`);
      assert.ok(fills(pane), `${at} list: the page fills the pane to the frame's end, only its body scrolls ${J(pane)}`);
      if (phone) docked(pane, "list");
      if (shots) await app.shot(`${shots}/routines-${w}-${mode}-list.png`);

      // A routine.
      assert.ok(await app.run(`(() => { const b = document.querySelector('.main .rl :is(.rt-row, a, button)'); b?.click(); return !!b; })()`), `${at}: no routine to open`);
      await app.until(`!!document.querySelector('.main.rt-host .rt-pg')`, 10_000);
      await sleep(250);
      pane = await app.run(PANE("rt-host"));
      assert.ok(fills(pane), `${at} routine: the page fills the pane to the frame's end, only its body scrolls ${J(pane)}`);
      if (shots) await app.shot(`${shots}/routines-${w}-${mode}-routine.png`);
      if (phone) {
        // A routine's Edit form is the same flow: the dock goes, and comes back when its Back closes it.
        docked(pane, "routine");
        assert.ok(await app.run(press(".main .rt-pg button", "Edit")), `${at}: the open routine has no Edit`);
        await app.until(`!!document.querySelector('.main.rt-host .rt-formpg') && /^Edit /.test(${title} ?? '')`, 10_000);
        await app.until(DOCK_OFF, 10_000);
        const change = await app.run(PANE("rt-host"));
        assert.ok(fills(change), `${at} edit: the page fills the pane, only its body scrolls ${J(change)}`);
        focused(change, "edit");
        assert.ok(await app.run(`(() => { const b = document.querySelector('.main.rt-host .rt-formpg .u-bar-back'); b?.click(); return !!b; })()`), `${at} edit: no Back`);
        await app.until(`!!document.querySelector('.main.rt-host .rt-pg')`, 10_000);
        await app.until(DOCK_UP, 10_000);
        docked(await app.run(PANE("rt-host")), "routine after Edit");
      }

      // The New routine form.
      await app.run(root);
      await app.until(`!!document.querySelector('.main.rt-host .rt-listpg')`, 10_000);
      assert.ok(await app.run(press(".main button", "New routine")), `${at}: no New routine button`);
      await app.until(`!!document.querySelector('.main.rt-host .rt-formpg') && ${title} === 'New routine'`, 10_000);
      if (phone) await app.until(DOCK_OFF, 10_000);
      else await sleep(250);
      pane = await app.run(PANE("rt-host"));
      assert.ok(fills(pane), `${at} form: the page fills the pane to the frame's end, only its body scrolls ${J(pane)}`);
      if (phone) {
        // The foot is the page's last row, at the pane's end, and stays there when the fields are scrolled to their end.
        assert.ok(pane.foot && pane.foot.h > 40 && Math.abs(pane.foot.bottom - pane.bottom) <= 1, `${at} form: the foot sits at the pane's end ${J(pane)}`);
        focused(pane, "form");
        assert.ok(pane.body?.scrolls && pane.body.bottom <= pane.foot.top + 1, `${at} form: the fields scroll above the foot, never under it ${J(pane)}`);
        if (shots) await app.shot(`${shots}/routines-${w}-${mode}-form.png`);
        await app.run(`(() => { const b = document.querySelector('.main.rt-host .rt-formpg > .u-body'); b.scrollTop = b.scrollHeight; return true; })()`);
        await sleep(150);
        const after = await app.run(PANE("rt-host"));
        assert.ok(fills(after) && after.foot?.top === pane.foot.top, `${at} form: the foot moved with the fields ${J({ before: pane, after })}`);
        focused(after, "form scrolled");
        if (shots) await app.shot(`${shots}/routines-${w}-${mode}-form-end.png`);
      } else if (shots) await app.shot(`${shots}/routines-${w}-${mode}-form.png`);
      if (phone) {
        // The phone's form has no Cancel: its bar's Back closes it, and the dock is back on the list.
        assert.ok(await app.run(`(() => { const b = document.querySelector('.main.rt-host .rt-formpg .u-bar-back'); b?.click(); return !!b; })()`), `${at} form: no Back`);
        await app.until(`!!document.querySelector('.main.rt-host .rt-listpg')`, 10_000);
        await app.until(DOCK_UP, 10_000);
        docked(await app.run(PANE("rt-host")), "list after the form");
      } else await app.run(press(".main .rt-formpg button", "Cancel"));
      await sleep(150);

      // Usage's pane on the phone: to the frame's end whatever its page holds.
      if (phone) {
        await app.run(`window.__pill.go({ project: null, screen: { kind: "usage" } })`);
        await app.until(`!!document.querySelector('.app.r27 > .main.uu-host > .u-page')`, 20_000);
        await sleep(250);
        const usage = await app.run(PANE("uu-host"));
        assert.ok(fills(usage), `${at} usage: the page fills the pane to the frame's end ${J(usage)}`);
        // Even with nothing in the page's body the pane holds the frame's column, never its content's height.
        const short = await app.run(`(() => {
          const main = document.querySelector('.app.r27 > .main.uu-host');
          const s = getComputedStyle(main);
          return { grow: s.flexGrow, basis: s.flexBasis, minH: s.minHeight };
        })()`);
        assert.deepEqual(short, { grow: "1", basis: "0px", minH: "0px" }, `${at} usage: the pane takes the frame's column ${J(short)}`);
      }
    }
  }
});
