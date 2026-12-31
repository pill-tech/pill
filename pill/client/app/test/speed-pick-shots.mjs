// Pictures of the speed control (Option A) in the live app, for the owner's visual sign-off (Live-App-Only): the real
// app against a real hub (demo/run.mjs), speeds staged through a stand-in pill-router (speed-seed.mjs). Desktop 1440x900,
// tablet 834x1194 and phone 390x844 (a finger's pointer on both), Dark and Light:
//   01 a Standard-only model open (no control, +0px)        02 a 2-tier model open, Fast chosen
//   03 a 3-tier model on the 7-stop ladder, Ultra Fast       04-06 the shut chip: Standard, Fast, Ultra Fast
//   07 a project role's picker (Option A)                    08 Dictation's cleanup / 08b Memory model / 08c Naming
//      threads (no control)                                  03b the 3-tier model under OpenCode (takes no speed)
//   09 a new project's roles (the default model at Fast: they start at Standard), one open
//   10-11 (phone) the shut chip on a 320px phone: the choice line steps down, the bolts stay
//   12 (phone) the 3-tier control open on a 320px sheet: Ultra Fast whole
//
//   13 a default saved at Ultra Fast, its model now offered at Fast at most: Fast lit, Fast on the chip
//   14 a queue that switches to a harness twin that takes no speed, back, to a new model in another harness that runs
//      Fast too, then changes effort and speed at once: each chip the button that retargets its message, after the
//      message in a mouse's 32px row and under it in a finger's 44px row, nothing on it cut at any width
//   15 the third chip's menu, opened by a press on it
//   16 the rows a queue is hardest on: one that switches nothing, a dictated one that does, the longest switch there is
//      (a long model, an effort of two words, Ultra Fast) and an effort cleared; 16b right to left; 16c (phone) at 320px
//
//   node test/speed-pick-shots.mjs <out dir>       (SHOTS_DEVICES=desktop,phone to pick; SHOTS_STEPS=default,queue)
// Each picture's measures and each step that failed go to notes.txt; it exits 1 when a step failed.
//
// Needs `pill/target/release/pill-hub` and the stand-in node (`npm -C ../sync run stand-in`), and the built app.

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { MP, openPicker, pickRow, search, rowOf, showView } from "./model-picker-ui.mjs";
import { HARNESS, cmd, routeSpeeds, rows, stageModels } from "./speed-seed.mjs";
import { load } from "./ts.mjs";
import { TEAM } from "./np-team.mjs";

// Roles as it was is drawn only on a hub that does not offer the redesigned one (`roles/RolesScreen.tsx`): the demo's is
// told to leave that out.
process.env.PILL_DEMO_HUB_ENV ??= JSON.stringify({ PILL_HUB_FEATURES: "-roles_ux_v2" });

const { DICTATION_SIGNATURE } = await load("dictation/signature");

const out = resolve(process.argv[2] ?? "speed-pick-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms = 400) => new Promise((r) => setTimeout(r, ms));
const notes = [];
const failed = [];
const fail = (what) => {
  notes.push(what);
  failed.push(what);
};
const ONLY = (process.env.SHOTS_DEVICES ?? "").split(",").filter(Boolean);
const STEPS = (process.env.SHOTS_STEPS ?? "").split(",").filter(Boolean);
const DEVICES = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
].filter((d) => !ONLY.length || ONLY.includes(d.name));
if (!DEVICES.length) {
  console.error(`SHOTS_DEVICES=${process.env.SHOTS_DEVICES} names no device: desktop, tablet or phone`);
  process.exit(1);
}
const chip = `document.querySelector('.comp .u-mp-chip')`;
const seg = (word) => `[...document.querySelectorAll('${MP} .u-mp-spd-o')].find((o) => o.textContent.trim() === ${J(word)})`;
const OVERLAP = `(() => { const s = [...document.querySelectorAll('${MP} .u-mp-stop')].filter((e) => getComputedStyle(e).visibility !== 'hidden').map((e) => e.getBoundingClientRect()); const bad = []; for (let i = 1; i < s.length; i++) if (s[i].left < s[i - 1].right + 4) bad.push(i); return bad; })()`;

for (const d of DEVICES) {
  const app = await openApp({ width: d.width, height: d.height, hover: !d.finger });
  let m;
  try {
    m = await stageModels(app.hub);
  } catch (e) {
    fail(`${d.name}: staging failed: ${e.message}`);
    await app.close();
    continue;
  }
  const project = rows(app.hub, "project").find((p) => p.state !== "archived")?.id ?? null;
  const tryStep = async (what, fn) => {
    if (STEPS.length && !STEPS.some((s) => what.includes(s))) return;
    try {
      await fn();
    } catch (e) {
      fail(`${d.name} ${what}: ${String(e?.message ?? e).slice(0, 300)}`);
    }
  };
  for (const mode of ["ink", "paper"]) {
    const shot = async (name, extra = {}) => {
      await wait(500);
      const file = `${d.name}-${mode === "ink" ? "dark" : "light"}-${name}.png`;
      await app.shot(join(out, file));
      const geo = await app.run(`(() => { const b = document.querySelector('${MP}'); if (!b) return null; const r = b.getBoundingClientRect(); return { h: Math.round(r.height), w: Math.round(r.width), dock: b.style.getPropertyValue('--u-mp-dock') || 'base' }; })()`);
      notes.push(`${file}: ${J({ box: geo, overlap: geo ? await app.run(OVERLAP) : [], ...extra })}`);
    };
    const home = async () => {
      await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: d.width <= 600 });
      await app.send("Emulation.setTouchEmulationEnabled", d.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}#/` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
      await app.send("Emulation.setEmulatedMedia", { features: d.finger ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }] : [] });
      await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
      await app.until(`!!${chip}`, 20_000);
    };
    const close = async () => {
      if (!(await app.run(`!!document.querySelector('${MP}')`))) return;
      if (d.width <= 600) await app.run(`document.querySelector('${MP} [aria-label=Close]')?.click()`);
      else {
        await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
        await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      }
      await app.until(`!document.querySelector('${MP}')`, 5_000);
    };
    /** Picks a row, then shows its harness's view (the search cleared), so the list is the chosen model's own. */
    const choose = async (name) => {
      await pickRow(app, name, HARNESS[name]);
      await showView(app, HARNESS[name]);
      await wait(300);
    };
    const stop = (word) => app.run(`[...document.querySelectorAll('${MP} .u-mp-stop')].find((s) => s.textContent === ${J(word)})?.click()`);

    await tryStep(`${mode} picker`, async () => {
      await home();
      await openPicker(app, chip);
      await choose(m.one);
      await shot("01-standard-only-open");
      await choose(m.two);
      await app.run(`${seg("Fast")}?.click()`);
      await shot("02-two-tier-fast-open");
      await choose(m.three);
      await app.run(`${seg("Ultra Fast")}?.click()`);
      await app.run(`[...document.querySelectorAll('${MP} .u-mp-stop')].find((s) => s.textContent === 'Max')?.click()`);
      await shot("03-three-tier-ultrafast-7-stops-open");
      // The same model under OpenCode, which takes no speed: no control, Standard.
      await app.run(`document.querySelector('${MP} .u-mp-hs [aria-label="OpenCode"]')?.click()`);
      await wait(300);
      await shot("03b-opencode-twin-no-speed", { strip: await app.run(`!!document.querySelector('${MP} .u-mp-spd')`) });
      await close();
    });
    await tryStep(`${mode} chips`, async () => {
      // The shut chip on each: picked and closed, the composer in sight.
      for (const [n, name, speed] of [["04", m.three, "Standard"], ["05", m.two, "Fast"], ["06", m.three, "Ultra Fast"]]) {
        await openPicker(app, chip);
        await choose(name);
        await app.run(`${seg(speed)}?.click()`);
        await close();
        await shot(`${n}-chip-${speed.toLowerCase().replace(" ", "")}`, { fit: await app.run(`${chip}?.parentElement?.dataset.pkFit ?? null`), chip: await app.run(`${chip}?.getAttribute('aria-label')`) });
      }
    });
    // A narrow phone (320x568): the choice line steps down (`data-pk-fit`), the speed's word leaves with the effort's,
    // its bolts stay.
    if (d.name === "phone")
      await tryStep(`${mode} narrow chips`, async () => {
        await app.send("Emulation.setDeviceMetricsOverride", { width: 320, height: 568, deviceScaleFactor: 2, mobile: true });
        await home();
        await app.send("Emulation.setDeviceMetricsOverride", { width: 320, height: 568, deviceScaleFactor: 2, mobile: true });
        await wait(600);
        for (const [n, name, effort, speed] of [["10", m.three, "Max", "Ultra Fast"], ["11", m.two, "High", "Fast"]]) {
          await openPicker(app, chip);
          await choose(name);
          await stop(effort);
          await app.run(`${seg(speed)}?.click()`);
          await close();
          await wait(400);
          const line = await app.run(`(() => { const r = ${chip}?.parentElement; const s = ${chip}?.querySelector('.u-mp-chip-s'); return { fit: r?.dataset.pkFit ?? null, word: s ? getComputedStyle(s.querySelector('span')).display : null, bolts: s?.querySelectorAll('svg path').length ?? 0, over: r ? r.scrollWidth - r.clientWidth : null }; })()`);
          await shot(`${n}-chip-narrow-320-${speed.toLowerCase().replace(" ", "")}`, { line, chip: await app.run(`${chip}?.getAttribute('aria-label')`) });
        }
        // The 3-tier control open on the 320px sheet: every choice's words whole.
        await openPicker(app, chip);
        await choose(m.three);
        await app.run(`${seg("Ultra Fast")}?.click()`);
        const cut = await app.run(`[...document.querySelectorAll('${MP} .u-mp-spd-o > span')].filter((s) => s.scrollWidth > s.clientWidth).map((s) => s.textContent)`);
        await shot("12-narrow-320-three-tier-open", { cut });
        await close();
        await home();
      });
    await tryStep(`${mode} roles`, async () => {
      if (!project) throw new Error("no project in the demo");
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "roles" } })`);
      const roleChip = `document.querySelector('.rlc .u-mp-chip')`;
      await app.until(`!!${roleChip}`, 20_000);
      await openPicker(app, roleChip);
      await choose(m.three);
      await shot("07-roles-picker-option-a");
      // Back as it was: the role at Standard.
      await app.run(`${seg("Standard")}?.click()`);
      await close();
    });
    await tryStep(`${mode} dictation`, async () => {
      await app.run(`__pill.openSystem("Dictation", null, true)`);
      const cleanup = `[...document.querySelectorAll('.us-page .u-set-voice section')].find((s) => s.querySelector('h2')?.textContent === 'Cleanup')`;
      await app.until(`!!${cleanup}?.querySelector('.u-mp-chip')`, 20_000);
      await openPicker(app, `${cleanup}.querySelector('.u-mp-chip')`);
      for (const name of [m.two, m.three]) {
        await search(app, name);
        await wait(300);
        if (!(await app.run(`!!${rowOf(name, HARNESS[name])}`))) continue;
        await app.run(`${rowOf(name, HARNESS[name])}.querySelector('.u-mp-pick').click()`);
        break;
      }
      await search(app, "");
      await shot("08-dictation-cleanup-no-speed", { strip: await app.run(`!!document.querySelector('${MP} .u-mp-spd')`) });
      await close();
    });
    await tryStep(`${mode} memory`, async () => {
      await app.run(`__pill.openSystem("Memory", null, true)`);
      const trigger = `[...document.querySelectorAll('.us-page .us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === 'Memory model')?.querySelector('.u-mp-chip')`;
      await app.until(`!!${trigger}`, 20_000);
      await openPicker(app, trigger);
      for (const name of [m.two, m.three]) {
        await search(app, name);
        await wait(300);
        if (!(await app.run(`!!${rowOf(name, HARNESS[name])}`))) continue;
        await app.run(`${rowOf(name, HARNESS[name])}.querySelector('.u-mp-pick').click()`);
        break;
      }
      await search(app, "");
      await shot("08b-memory-model-no-speed", { strip: await app.run(`!!document.querySelector('${MP} .u-mp-spd')`) });
      await close();
    });
    await tryStep(`${mode} naming`, async () => {
      await app.run(`(location.hash = '#/settings/models/naming', true)`);
      const trigger = `document.querySelector('.us-page .u-set-models')?.querySelector('.u-mp-chip:not([aria-label="Add fallback"])')`;
      await app.until(`!!${trigger}`, 20_000);
      await openPicker(app, trigger);
      await search(app, m.two);
      await wait(300);
      if (await app.run(`!!${rowOf(m.two, HARNESS[m.two])}`)) await app.run(`${rowOf(m.two, HARNESS[m.two])}.querySelector('.u-mp-pick').click()`);
      await wait(300);
      if (await app.run(`!!document.querySelector('${MP} .u-mp-q')`)) await search(app, "");
      if (!(await app.run(`!!document.querySelector('${MP}')`))) await openPicker(app, trigger);
      await shot("08c-naming-threads-no-speed", { strip: await app.run(`!!document.querySelector('${MP} .u-mp-spd')`) });
      await close();
    });
    await tryStep(`${mode} new project`, async () => {
      cmd(app.hub, "workspace.set_default_model", { model: m.two, speed: "fast" });
      await home();
      await app.run(`window.__pillNewProject?.open(); true`);
      const plinth = `document.querySelector('.np-role .u-mp-chip')`;
      await app.until(`${TEAM} && document.querySelectorAll('.np-role .u-mp-chip').length >= 2`, 20_000);
      const faces = await app.run(`[...document.querySelectorAll('.np-role .u-mp-chip')].map((c) => c.getAttribute('aria-label'))`);
      await openPicker(app, plinth);
      await search(app, "");
      await shot("09-new-project-roles-standard", { plinths: faces });
      await close();
      cmd(app.hub, "workspace.set_default_model", { model: m.two });
    });
    await tryStep(`${mode} stale default`, async () => {
      cmd(app.hub, "workspace.set_default_model", { model: m.three, harness: "codex", speed: "ultrafast" });
      await routeSpeeds(app.hub, m.router, m.three, ["standard", "fast"]);
      try {
        await home();
        await app.until(`!!${chip}?.querySelector('.u-mp-chip-s')`, 10_000);
        await openPicker(app, chip);
        await shot("13-default-over-its-models-speeds", { lit: await app.run(`[...document.querySelectorAll('${MP} .u-mp-spd-o')].filter((o) => o.getAttribute('aria-checked') === 'true').map((o) => o.textContent.trim())`), chip: await app.run(`${chip}?.getAttribute('aria-label')`) });
        await close();
      } finally {
        await routeSpeeds(app.hub, m.router, m.three, ["standard", "fast", "ultrafast"]);
        cmd(app.hub, "workspace.set_default_model", { model: m.two, harness: "claude-code" });
      }
    });
    await tryStep(`${mode} queue`, async () => {
      await home();
      const send = (name, args) => app.run(`__pill.the().send(${J(name)}, ${J(args)}).answer`);
      const made = await send("thread.create", { project: null, title: `Ledger copy ${mode}`, model: m.three, harness: "codex", effort: "high", speed: "fast" });
      if (!made.ok) throw new Error(J(made));
      const id = made.output.row.id;
      await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } })`);
      // demo/seed.mjs: a turn of live work held open for 20s.
      await send("thread.send", { thread: id, text: "show me live work" });
      await app.until(`__pill.the().row('thread', ${J(id)})?.state === 'running'`, 20_000);
      for (const [text, execution_target] of [
        ["Run the dry copy once more", { harness: "opencode" }],
        ["Review the tests", { harness: "codex", speed: "fast" }],
        ["Check the ledger totals", { harness: "claude-code", model: m.two, speed: "fast" }],
        // Longer than any row: the message gives way, never what its switch says.
        ["Draft the rollback note, then list what each step would undo and who signs it off before the copy runs", { effort: "low", speed: "standard" }],
      ]) {
        const a = await send("thread.send", { thread: id, text, execution_target });
        if (!a.ok) throw new Error(J(a));
      }
      await app.until(`document.querySelector('.cmp .qs .qh')`, 10_000);
      await app.run(`(document.querySelector('.cmp .qs .qh[aria-expanded=false]')?.click(), true)`);
      const want = ["OpenCode · Standard", "ChatGPT Fast", "Claude Opus 5.5 Fast", "Low · Standard"];
      // Once the hub has kept a row its chip is the button that moves it (`canRetarget`), until then a plain label.
      await app.until(`document.querySelectorAll('.cmp .ql button.qx').length === ${want.length}`, 15_000);
      const said = await app.run(`[...document.querySelectorAll('.cmp .ql > .qr')].map((r) => {
        const [c, p, l, s, t, q] = ['.qx', '.qxp', '.qxl', '.qxs', '.qt', '.qc'].map((x) => r.querySelector(x));
        const box = (e) => { const b = e.getBoundingClientRect(); return { l: b.left, r: b.right, t: b.top, b: b.bottom, w: Math.round(b.width), h: Math.round(b.height) }; };
        const over = (e) => !!e && e.scrollWidth > e.clientWidth;
        const [cb, pb, tb, qb, rb] = [c, p, t, q, r].map(box);
        const words = [...p.querySelectorAll('.qxl, .qxs > span')].map((e) => e.textContent).join(' ');
        return { tag: c.tagName, says: words, full: c.getAttribute('aria-label'), bolts: p.querySelectorAll('svg.qxb, .qxb > svg').length, mark: !!p.querySelector('.pg'), cut: over(l) || over(s) || pb.r > qb.r + 0.5, message: [tb.w, t.scrollWidth, qb.w], left: Math.round(tb.l * 2) / 2, under: pb.t >= tb.b - 1, beside: pb.l >= tb.r, inRow: pb.t >= rb.t && pb.b <= rb.b && tb.t >= rb.t, chip: [pb.w, pb.h], press: [cb.w, cb.h], row: rb.h };
      })`);
      await shot("14-queue-speed-dropped", { said });
      const bad = [];
      const min = d.finger ? 44 : 32;
      said.forEach((s, i) => {
        if (s.says !== want[i]) bad.push(`row ${i + 1} says ${J(s.says)}, not ${J(want[i])}`);
        if (s.cut) bad.push(`row ${i + 1}: its switch is cut`);
        if (!s.mark || !/: change$/.test(s.full) || /claude-opus/.test(s.full)) bad.push(`row ${i + 1}: its mark or its label (${s.full})`);
        if (s.left !== said[0].left) bad.push(`row ${i + 1}: its words start at ${s.left}, the first row's at ${said[0].left}`);
        if (d.finger ? !s.under : !s.beside) bad.push(`row ${i + 1}: its switch is not ${d.finger ? "under" : "after"} its words`);
        if (!s.inRow || s.row !== min || s.press[1] < min || (d.finger && s.press[0] < 44)) bad.push(`row ${i + 1}: ${s.row}px tall, its press ${s.press.join("x")}`);
        if (d.finger && s.message[1] > s.message[0] && s.message[0] < s.message[2] - 1) bad.push(`row ${i + 1}: its words are cut short of the row's width (${s.message.join(", ")})`);
      });
      if (bad.length) throw new Error(`${bad.join("; ")}: ${J(said)}`);
      // The third chip pressed where a hand would, on its own words: its menu, each target in words.
      const press = await app.run(`(() => { const b = document.querySelectorAll('.cmp .ql button.qx')[2].querySelector('.qxp').getBoundingClientRect(); return { x: b.left + b.width / 2, y: b.top + b.height / 2 }; })()`);
      if (d.finger) {
        await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [press] });
        await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      } else for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...press, button: "left", clickCount: 1 });
      await app.until(`!!document.querySelector('.qmenu [role=menuitem]')`, 5_000);
      const items = await app.run(`[...document.querySelectorAll('.qmenu [role=menuitem]')].map((e) => e.textContent.trim())`);
      await shot("15-queue-chip-menu", { items });
      if (!items.length || items.some((x) => /[a-z]-[a-z0-9]/.test(x))) throw new Error(`the menu says ${J(items)}`);
    });
    await tryStep(`${mode} queue edges`, async () => {
      await home();
      const send = (name, args) => app.run(`__pill.the().send(${J(name)}, ${J(args)}).answer`);
      const made = await send("thread.create", { project: null, title: `Ledger edges ${mode}`, model: m.three, harness: "codex", effort: "high", speed: "fast" });
      if (!made.ok) throw new Error(J(made));
      const id = made.output.row.id;
      await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } })`);
      await send("thread.send", { thread: id, text: "show me live work" });
      await app.until(`__pill.the().row('thread', ${J(id)})?.state === 'running'`, 20_000);
      for (const [text, execution_target] of [
        ["Keep the old totals open", null],
        [`Read the ledger back to me\n\n${DICTATION_SIGNATURE}`, { harness: "claude-code", model: m.two, speed: "fast" }],
        ["Check the rounding on every line before the copy is signed off", { harness: "codex", model: m.eight, effort: "xhigh", speed: "ultrafast" }],
        ["File the summary", { effort: "", speed: "standard" }],
      ]) {
        const a = await send("thread.send", { thread: id, text, ...(execution_target ? { execution_target } : {}) });
        if (!a.ok) throw new Error(J(a));
      }
      await app.until(`document.querySelector('.cmp .qs .qh')`, 10_000);
      await app.run(`(document.querySelector('.cmp .qs .qh[aria-expanded=false]')?.click(), true)`);
      await app.until(`document.querySelectorAll('.cmp .ql button.qx').length === 3`, 15_000);
      const min = d.finger ? 44 : 32;
      const look = async (name) => {
        const got = await app.run(`[...document.querySelectorAll('.cmp .ql > .qr')].map((r) => {
          const [c, p, s, t, q, w] = ['.qx', '.qxp', '.qxs', '.qt', '.qc', '.qdict'].map((x) => r.querySelector(x));
          const box = (e) => e?.getBoundingClientRect();
          const [pb, sb, tb, qb, wb] = [p, s, t, q, w].map(box);
          // Where words start from the row's start edge, whichever side that is; none where they are cut.
          const rtl = getComputedStyle(q).direction === 'rtl';
          const start = (e) => { if (!e || e.scrollWidth > e.clientWidth) return null; const g = document.createRange(); g.selectNodeContents(e); const b = g.getBoundingClientRect(); return Math.round((rtl ? qb.right - b.right : b.left - qb.left) * 2) / 2; };
          const inside = (b) => !b || (b.left >= qb.left - 6.5 && b.right <= qb.right + 6.5);
          return { says: p ? [...p.querySelectorAll('.qxl, .qxs > span')].map((e) => e.textContent).join(' ') : null, nameCut: !!p?.querySelector('.qxl') && p.querySelector('.qxl').scrollWidth > p.querySelector('.qxl').clientWidth, speedCut: !!s && (s.scrollWidth > s.clientWidth || sb.left < pb.left - 0.5 || sb.right > pb.right + 0.5), inside: inside(pb) && inside(tb), message: [Math.round(tb.width), t.scrollWidth], dictated: !!wb, start: start(t), nameStart: start(p?.querySelector('.qxl')), row: Math.round(box(r).height) };
        })`);
        const over = await app.run(`document.documentElement.scrollWidth - document.documentElement.clientWidth`);
        await shot(name, { said: got, over });
        const bad = got.flatMap((s, i) => [s.speedCut && `row ${i + 1}: its speed is cut`, !s.inside && `row ${i + 1}: outside its row`, s.row !== min && `row ${i + 1}: ${s.row}px tall`, s.message[0] < 60 && `row ${i + 1}: ${s.message[0]}px of its words`, s.start !== null && Math.abs(s.start - (s.dictated ? 20 : 0)) > 1 && `row ${i + 1}: its words start ${s.start}px in`, d.finger && s.nameStart !== null && Math.abs(s.nameStart - 20) > 1 && `row ${i + 1}: its switch's words start ${s.nameStart}px in`, s.dictated && s.nameCut && `row ${i + 1}: Claude Opus 5.5 is cut`].filter(Boolean));
        if (over > 0) bad.push(`${over}px of overflow`);
        if (bad.length) fail(`${d.name} ${mode} ${name}: ${bad.join("; ")}: ${J(got)}`);
      };
      await look("16-queue-edges");
      await app.run(`(document.documentElement.dir = 'rtl', true)`);
      await look("16b-queue-edges-rtl");
      await app.run(`(document.documentElement.removeAttribute('dir'), true)`);
      if (d.name === "phone") {
        await app.send("Emulation.setDeviceMetricsOverride", { width: 320, height: 568, deviceScaleFactor: 2, mobile: true });
        await look("16c-queue-edges-320");
      }
    });
  }
  m.router.close();
  await app.close();
}
writeFileSync(join(out, "notes.txt"), notes.join("\n") + "\n");
console.log(notes.join("\n"));
if (failed.length) {
  console.error(`${failed.length} failed:\n${failed.join("\n")}`);
  process.exitCode = 1;
}
