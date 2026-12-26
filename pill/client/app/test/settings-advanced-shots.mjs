// Pictures of Settings' Advanced parts (`token_efficiency_settings_ui`) for looking at by eye (the UI quality gate's
// layer 3), on the real app against a real hub: General's Workspace, a project's Hive check-in and Wiki review, each
// shut and open, a role's sheet as every role has it, with its summary and open, a thread's More with Prompt cache shut
// and open, and the search of Settings for "advanced"; on a desktop (1440 by 900, a mouse), a tablet (834 by 1194, a
// finger) and a phone (390 by 844, a finger, and its menu at 375 by 667), in Dark and in Light. Wiki review runs daily
// and Auto-settle is on, so each surface is at its longest. Each picture is checked as it is shot: nothing runs past the
// screen sideways, no name or chosen value is cut short, no Advanced part draws a line or a shadow of its own, under a
// finger each of its presses is 44 tall, and a role's fields are in view after the press alone. What failed is in
// manifest.json, and the script exits 1 once every picture is taken.
//
//   CHROME=… node test/settings-advanced-shots.mjs <folder>
//
// Writes <device>-<look>-<state>.png and manifest.json.

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp, ownThread } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "settings-advanced-shots");
mkdirSync(out, { recursive: true });
process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "redpill" });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const manifest = [];

const CHECK = (finger) => `(() => {
  const drawn = (e) => e.getClientRects().length > 0;
  const wrong = [];
  if (document.documentElement.scrollWidth > innerWidth + 1) wrong.push('runs past the screen: ' + document.documentElement.scrollWidth);
  for (const e of [...document.querySelectorAll('.adv, .adv-t, .adv-b')].filter(drawn)) {
    const s = getComputedStyle(e);
    if (s.boxShadow !== 'none') wrong.push(e.className + ' has a shadow');
    for (const side of ['Top', 'Right', 'Bottom', 'Left']) if (parseFloat(s['border' + side + 'Width']) && !/, 0\\)$|transparent/.test(s['border' + side + 'Color'])) wrong.push(e.className + ' has a line');
  }
  const quiet = document.createElement('i');
  quiet.style.color = 'var(--u-text-2)';
  for (const e of [...document.querySelectorAll('.adv-t')].filter(drawn)) {
    if (parseFloat(getComputedStyle(e).borderTopLeftRadius) < 16) wrong.push('Advanced is no pill');
    e.parentElement.append(quiet);
    if (!e.matches(':hover, :focus-visible') && getComputedStyle(e).color !== getComputedStyle(quiet).color) wrong.push('Advanced is not quiet at rest: ' + getComputedStyle(e).color);
    quiet.remove();
  }
  if (innerWidth < 600) for (const e of [...document.querySelectorAll('.pjp .adv-b > .pjr')].filter(drawn)) if (/, 0\\)$|transparent/.test(getComputedStyle(e).backgroundColor)) wrong.push('off the phone\\'s panel: ' + e.textContent.trim().slice(0, 30));
  const cut = [...document.querySelectorAll('.adv-b .us-row-n, .adv-b .pjr-n, .adv-b .rl-shk, [role=menu] .mi > span:first-child')].filter((e) => drawn(e) && e.scrollWidth > e.clientWidth + 1);
  for (const e of cut) wrong.push('cut short: ' + e.textContent.trim());
  // A chosen value: as words beside the select where the frame draws them so, else the select's own against its room.
  for (const v of [...document.querySelectorAll('.adv-b :is(.sel-v, .us-pick-v), .adv-s, [role=menu] .pcm-v')].filter(drawn)) if (v.scrollWidth > v.clientWidth + 1) wrong.push('value cut short: ' + v.textContent.trim());
  for (const e of [...document.querySelectorAll('.adv-b select')].filter((e) => drawn(e) && getComputedStyle(e).opacity !== '0' && ![...(e.closest('.us-row, .pjr, .sel') ?? e).querySelectorAll('.sel-v, .us-pick-v')].some(drawn))) {
    const c = getComputedStyle(e), m = document.createElement('span');
    m.style.cssText = 'position:absolute;visibility:hidden;white-space:pre';
    m.style.font = c.font; m.style.letterSpacing = c.letterSpacing;
    m.textContent = e.selectedOptions[0]?.textContent ?? '';
    e.parentElement.append(m);
    const need = m.getBoundingClientRect().width;
    m.remove();
    if (need > e.getBoundingClientRect().width - parseFloat(c.paddingLeft) - parseFloat(c.paddingRight) + 0.5) wrong.push('value cut short: ' + e.selectedOptions[0]?.textContent);
  }
  if (${finger}) for (const e of [...document.querySelectorAll('.adv-t, .adv-b select, .pcm, .pcm-o')].filter(drawn)) { const h = e.getBoundingClientRect().height; if (h < 43.5) wrong.push((e.getAttribute('aria-label') || e.textContent.trim()).slice(0, 40) + ' is ' + h + ' tall'); }
  return wrong;
})()`;

const DEVICES = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
const byId = (id) => `document.getElementById(${J(id)})`;
const openIt = (sel) => `(() => { const b = ${sel}; if (b.getAttribute('aria-expanded') !== 'true') b.click(); return true; })()`;

for (const d of DEVICES) {
  const app = await openApp({ quiet: true, width: d.width, height: d.height, hover: !d.finger });
  const cmd = (name, args) => execFileSync(HUB, ["cmd", name, J(args), "--data", app.hub]);
  const rows = (kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", app.hub]).toString()).result.map((r) => r.row);
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: d.width < 600 });
    if (d.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const project = app.world.projects[0];
    await app.send("Emulation.setScrollbarsHidden", { hidden: true });
    cmd("workspace.set_idle_compact", { mode: "waiting" });
    cmd("workspace.set_auto_settle", { after_ms: 7 * 86_400_000 });
    cmd("wiki.review_schedule_set", { project, cadence: "every_day" });
    const hive = rows("role").find((r) => r.scope?.project === project && r.name === "hive");
    cmd("role.update", { role: hive.id, prompt_cache_ttl: "1h", auto_rotate_over: 150_000 });
    const plain = rows("role").find((r) => r.scope?.project === project && r.name === "workhorse");
    const thread = await ownThread(app, "Quarterly plan review", project);
    for (const [mode, look] of [["ink", "dark"], ["paper", "light"]]) {
      const go = async (hash, ready) => {
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}&at=${Date.now()}${hash}` });
        await app.until(`document.documentElement.dataset.mode === ${J(mode)} && (${ready})`, 30_000);
        await wait(900);
      };
      const shot = async (state) => {
        await wait(450);
        const wrong = await app.run(CHECK(d.finger));
        await app.shot(join(out, `${d.name}-${look}-${state}.png`));
        manifest.push({ file: `${d.name}-${look}-${state}.png`, wrong });
      };
      const centre = (sel) => app.run(`(() => { ${sel}.scrollIntoView({ block: 'center' }); return true; })()`);
      const top = (sel) => app.run(`(() => { ${sel}.scrollIntoView({ block: 'start' }); return true; })()`);
      const press = async (sel) => {
        const p = await app.run(`(() => { const r = ${sel}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
        if (d.finger) {
          await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [p] });
          await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
        } else for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...p, button: "left", clickCount: 1 });
      };
      /** The pointer out of the way, so no row is pictured under it. */
      const away = () => (d.finger ? null : app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: d.width - 3, y: d.height - 3 }));

      await go("#/settings/general", `!!${byId("gen-adv")}`);
      await centre(byId("gen-adv"));
      await shot("workspace-shut");
      await app.run(openIt(byId("gen-adv")));
      await app.until(`document.querySelectorAll('.adv-b .us-row').length === 3`);
      await centre(`document.querySelector('.adv-b')`);
      await shot("workspace-open");

      await go(`#/settings/projects/${project}`, `!!${byId("pj-hc-adv")} && !!${byId("pj-wr-adv")}`);
      await centre(byId("pj-wr"));
      await shot("project-shut");
      await app.run(openIt(byId("pj-hc-adv")));
      await app.until(`document.querySelectorAll('#pj-hc-adv-b .pjr').length === 5`);
      const both = async () => {
        await app.run(openIt(byId("pj-wr-adv")));
        await app.until(`document.querySelectorAll('#pj-wr-adv-b .pjr').length === 4`);
      };
      // With room for both, one picture has them; a phone has one each.
      if (d.width >= 600) await both();
      await top(byId("pj-hc"));
      await shot("check-in-open");
      await both();
      await top(byId("pj-wr"));
      await shot("wiki-review-open");

      const sheetOf = async (role) => {
        const edit = `document.querySelector('.rlc[aria-labelledby="rl-${role.id}"] .rl-edit')`;
        await go(`#/p/${project}/roles`, `!!${edit}`);
        await app.run(`(${edit}.click(), true)`);
        await app.until(`!!document.querySelector('.rl-sh .adv-t')`);
        await wait(400);
        await app.run(`(() => { document.activeElement?.blur?.(); document.querySelector('.rl-sh .adv-t').scrollIntoView({ block: 'end' }); return true; })()`);
      };
      await sheetOf(plain);
      await shot("role-plain");
      await sheetOf(hive);
      await shot("role-shut");
      // Pressed, and left where the app brings it: both fields whole over the sheet's foot.
      await press(`document.querySelector('.rl-sh .adv-t')`);
      await app.until(`document.querySelectorAll('.rl-sh .adv-b select').length === 2`);
      await away();
      await wait(600);
      const seen = await app.run(`(() => { const box = document.querySelector('.rl-sh .u-sheet-b').getBoundingClientRect(); return [...document.querySelectorAll('.rl-sh .adv-b select')].every((s) => { const r = s.getBoundingClientRect(); return r.top >= box.top && r.bottom <= box.bottom + 0.5; }); })()`);
      await shot("role-open");
      if (!seen) manifest.at(-1).wrong.push("a field is out of view after the press");

      const more = `[...document.querySelectorAll('.thh button[aria-label="More"]')].find((b) => b.getClientRects().length)`;
      const menu = async () => {
        await go(`#/p/${project}/t/${thread.id}`, `!!document.querySelector('.th #msg') && !!${more}`);
        await press(more);
        await app.until(`!!document.querySelector('[role=menu] .pcm')`);
      };
      const choices = async () => {
        await app.run(`(document.querySelector('[role=menu] .pcm').scrollIntoView({ block: 'nearest' }), true)`);
        await press(`document.querySelector('[role=menu] .pcm')`);
        await app.until(`document.querySelectorAll('[role=menu] .pcm-o').length === 3`);
      };
      await menu();
      await shot("thread-menu-shut");
      await choices();
      await shot("thread-menu-open");
      if (d.width < 600) {
        await app.send("Emulation.setDeviceMetricsOverride", { width: 375, height: 667, deviceScaleFactor: 2, mobile: true });
        await menu();
        await choices();
        await shot("thread-menu-small");
        // The last line can be reached, and stands whole on the screen.
        const reached = await app.run(`(() => { const last = [...document.querySelectorAll('[role=menu] .mi')].at(-1); last.scrollIntoView({ block: 'nearest' }); const r = last.getBoundingClientRect(); return r.top >= 0 && r.bottom <= innerHeight; })()`);
        if (!reached) manifest.at(-1).wrong.push("the menu's last line cannot be reached");
        await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: true });
      }

      // The search, over the project it was opened from: its Advanced rows under its name, beside General's.
      const field = `document.querySelector(':is(.us-side, .us-root) .u-search-in')`;
      if (d.width < 600) {
        await go(`#/p/${project}/roles`, `!!document.querySelector('.rlp')`);
        await app.run(`(location.hash = '#/settings', true)`);
      } else await go(`#/settings/projects/${project}`, `!!${byId("pj-hc-adv")}`);
      await app.until(`!!${field}`, 15_000);
      await app.run(`(() => { const i = ${field}; Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'advanced'); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
      await app.until(`document.querySelectorAll('.us-find button').length >= 8`, 10_000);
      await away();
      await shot("search");
    }
  } finally {
    await app.close();
  }
}
writeFileSync(join(out, "manifest.json"), JSON.stringify(manifest, null, 1));
const bad = manifest.filter((m) => m.wrong.length);
console.log(`${manifest.length} pictures, ${bad.length} with something wrong`);
for (const b of bad) console.error(`${b.file}: ${b.wrong.join("; ")}`);
process.exit(bad.length ? 1 : 0);
