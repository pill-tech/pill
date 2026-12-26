// Pictures of Home's and a project's "···" menu led by Overview off a phone (itm_01MAQ7TAJX8XQKW235751HJ7EA, waves/active
// #72833), for looking at by eye (UI Quality Gate L2/L3), with the drawn state checked as each is taken:
//   home-menu, project-menu          Opened over the Inbox and over the Wiki: Overview first. On a phone, no Overview
//                                    (it is More's, and the first row of a project's list).
//   home-overview, project-overview  What choosing it opens, at `#/` and `#/p/<id>/` (not on a phone).
// Desktop 1440x900 (a mouse), tablet 834x1194 and phone 390x844 (a finger), Ink (dark) and Paper (light). The hub offers
// the Terminal, so Home's menu is at its longest. Not a test: every check is listed in notes.txt (FAIL lines first), and
// one that fails makes the script exit 1.
// CHROME=… node test/desktop-overview-menu-shots.mjs <folder>

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";

const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "shots/desktop-overview-menu");
mkdirSync(out, { recursive: true });
const wait = (ms = 500) => new Promise((r) => setTimeout(r, ms));
const checks = [];
const COARSE = [["hover", "none"], ["pointer", "coarse"], ["any-hover", "none"], ["any-pointer", "coarse"]].map(([name, value]) => ({ name, value }));
const TRIGGER = `document.querySelector('.col > .pj [data-slot=menu-trigger]')`;
const MENU = `document.querySelector('.pj [data-slot=menu-content]:popover-open')`;
const PROJECT = ["Agent Activity", "Deliverables", "Queue", "Settings", "Message board", "Pause", "Stop"];

for (const [device, width, height] of [["desktop", 1440, 900], ["tablet", 834, 1194], ["phone", 390, 844]]) {
  const phone = device === "phone";
  const finger = device !== "desktop";
  const app = await withHubEnv({ PILL_HUB_FEATURES: "terminal" }, () => openApp({ width, height, hover: !finger }));
  try {
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const project = app.world.projects[0];
    const go = (place) => app.run(`(__pill.go(${J(place)}), true)`);
    /** Pressed as a person does, by the mouse or a finger, so what holds the focus is drawn as they would see it. */
    const press = async (el) => {
      const [x, y] = await app.run(`(() => { const r = (${el}).getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
      if (finger) {
        await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
        await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      } else for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" ? "none" : "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: type === "mouseMoved" ? 0 : 1 });
    };
    for (const [mode, theme] of [["ink", "dark"], ["paper", "light"]]) {
      const check = (what, ok, got) => checks.push(`${ok ? "PASS" : "FAIL"} ${device} ${theme}: ${what} ${J(got)}`);
      const shot = async (scene) => {
        await wait();
        await app.shot(join(out, `${device}-${theme}-${scene}.png`));
      };
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}#/` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === '${mode}' && !!document.querySelector('.col') && __pill.the().status.caughtUp`, 30_000);
      if (finger) await app.send("Emulation.setEmulatedMedia", { features: COARSE });
      for (const [scope, id, away, hash, page, items] of [
        ["home", null, { kind: "needs" }, "#/", ".home-th", ["Deliverables", ...(phone ? [] : ["Terminal"])]],
        ["project", project, { kind: "wiki" }, `#/p/${project}/`, ".main.pjo", PROJECT],
      ]) {
        // A phone's list is a screen of its own; elsewhere the list stands beside the screen left.
        await go({ project: id, screen: phone ? { kind: "none" } : away });
        await app.until(`!!${TRIGGER} && ${TRIGGER}.getClientRects().length > 0 && /${scope === "home" ? "^Home menu$" : "(?<!^Home) menu$"}/.test(${TRIGGER}.getAttribute('aria-label'))`, 15_000);
        await wait(700);
        await press(TRIGGER);
        await app.until(`!!${MENU}?.querySelector('.mi')`, 5_000);
        const m = await app.run(`(() => { const e = ${MENU}, b = e.getBoundingClientRect(), t = ${TRIGGER}.getBoundingClientRect(); return { said: [...e.querySelectorAll('.mi')].map((x) => x.textContent.trim()), heights: [...e.querySelectorAll('.mi')].map((x) => Math.round(x.getBoundingClientRect().height * 10) / 10), trigger: [t.width, t.height], box: [b.left, b.top, b.right, b.bottom].map(Math.round), over: e.scrollHeight - e.clientHeight, window: [innerWidth, innerHeight], hash: location.hash }; })()`);
        check(`${scope} menu: ${phone ? "no Overview" : "Overview first"}, then the rest`, J(m.said) === J([...(phone ? [] : ["Overview"]), ...items]), m.said);
        check(`${scope} menu: whole, inside the window`, m.box[0] >= 0 && m.box[1] >= 0 && m.box[2] <= width && m.box[3] <= height && m.over <= 1, m);
        check(`${scope} menu: rows ${finger ? "44px or more" : "32px"}, all alike`, m.heights.every((h) => (finger ? h >= 44 : Math.abs(h - 32) < 0.5)) && (!finger || m.trigger.every((x) => x >= 43.5)), [m.heights, m.trigger]);
        await shot(`${scope}-menu`);
        if (phone) {
          await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
          await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
          await app.until(`!${MENU}`, 5_000);
          continue;
        }
        check(`${scope} menu: opened over another screen`, m.hash !== hash, m.hash);
        await press(`[...${MENU}.querySelectorAll('.mi')].find((x) => x.textContent.trim() === 'Overview')`);
        const landed = await app.until(`location.hash === ${J(hash)} && !!document.querySelector(${J(page)}) && !${MENU}`, 10_000).then(() => true, () => false);
        check(`${scope} overview: at ${hash}`, landed, await app.run(`location.hash`));
        // The mouse off the list: left where the item was, it lights the row under it (Inbox), as if chosen.
        if (!finger) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 800, y: 20 });
        await shot(`${scope}-overview`);
      }
    }
  } catch (e) {
    checks.push(`FAIL ${device}: ${String(e?.stack ?? e).slice(0, 600)}`);
  } finally {
    await app.close();
  }
}
const fails = checks.filter((c) => c.startsWith("FAIL"));
const said = [...fails, ...checks.filter((c) => !c.startsWith("FAIL"))].join("\n");
writeFileSync(join(out, "notes.txt"), `${said}\n`);
console.log(`${said}\nCHECKS: ${checks.length - fails.length} pass, ${fails.length} fail`);
process.exitCode = fails.length ? 1 : 0;
