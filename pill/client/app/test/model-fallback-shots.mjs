#!/usr/bin/env node
// With no default model picked, on the real app over a real hub (UI Quality Gate, layer 3): a new Home thread opens on the
// model last used and runs on it; New project's team starts on it; a project whose Hive has no model says so over its
// composer, picked there in one press; a project an agent asks for (`project.create`) comes to Inbox with its team on a
// model, and the yes lands in its Project setup; and with nothing to run on, Enter sends nothing and asks for a model, in
// the app (a new thread, and the Assistant's own whose model's account was turned off since) and in the Menu Bar popover
// (380x520, on the desktop's pass: to Home, to a project with a long name, to the Assistant).
// Desktop 1440x900 (mouse), Tablet 834x1194 and Phone 390x844 (finger), in Dark (ink) and Light (paper).
//
//   CHROME=/path/to/chrome node test/model-fallback-shots.mjs --out /tmp/model-fallback [--frames desk,tablet,phone]
//
// Needs the release hub and the stand-in node, as every test that opens the app does. A failed check exits 1.

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { HOVER_FLAGS, openApp } from "./browser.mjs";
import { J, askOf, cmd, madeId, rows, sleep, waitFor } from "./asks-interactive-world.mjs";
import { TEAM } from "./np-team.mjs";

const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const OUT = flag("out", "/tmp/model-fallback");
const ONLY = flag("frames", "desk,tablet,phone").split(",");
mkdirSync(OUT, { recursive: true });
const FRAMES = [
  { name: "desk", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
].filter((f) => ONLY.includes(f.name));
const FINGER = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];
const MODES = [["ink", "dark"], ["paper", "light"]];

const checks = [];
const check = (what, ok, got = null) => {
  checks.push({ what, ok: !!ok, got });
  console.log(`${ok ? "PASS" : "FAIL"} ${what}${ok ? "" : ` ${J(got)?.slice(0, 600)}`}`);
};
const CHIP = `document.querySelector('.comp-r .u-mp-chip')`;
const ROW = `document.querySelector('.cmp-model')`;
/** What a row over the composer measures: inside the screen, as round as the composer, on a ground of its own, its controls pills, on one line and,
 *  under a finger, 44px. */
const MEASURE = (finger) => `(() => {
  const r = ${ROW}; if (!r) return ['no row'];
  const out = []; const b = r.getBoundingClientRect(); const s = getComputedStyle(r);
  if (b.left < 8 || b.right > innerWidth - 8) out.push('at the edge');
  if (parseFloat(s.borderTopWidth) > 0 || s.boxShadow !== 'none') out.push('a box line');
  const round = getComputedStyle(document.querySelector('.comp')).borderTopLeftRadius;
  if (s.borderTopLeftRadius !== round) out.push('not as round as the composer: ' + s.borderTopLeftRadius + ' ' + round);
  const seen = (e) => { for (; e; e = e.parentElement) { const g = getComputedStyle(e).backgroundColor; if (g !== 'transparent' && !g.endsWith(', 0)')) return g; } return null; };
  if (seen(r) === seen(r.parentElement)) out.push('no ground of its own: ' + seen(r));
  const mid = [...r.querySelectorAll('button')].map((c) => { const q = c.getBoundingClientRect(); return q.top + q.height / 2; });
  if (mid.length && Math.max(...mid) - Math.min(...mid) > 2) out.push('its controls on two lines');
  for (const c of r.querySelectorAll('button')) { if (seen(c) === seen(r)) out.push('lost on its row: ' + c.textContent.trim()); }
  for (const c of r.querySelectorAll('button')) { const q = c.getBoundingClientRect(); const cs = getComputedStyle(c);
    if (parseFloat(cs.borderRadius) < q.height / 2 - 1) out.push('not a pill: ' + c.textContent.trim());
    if (${finger} && q.height < 43.5) out.push('under 44px: ' + c.textContent.trim() + ' ' + q.height);
    if (q.right > innerWidth - 8) out.push('off screen: ' + c.textContent.trim()); }
  if (document.documentElement.scrollWidth > innerWidth) out.push('scrolls sideways');
  return out; })()`;

async function mode(app, f, m) {
  await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 0, mobile: f.width <= 600 });
  if (f.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${m}` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(m)} && __pill.the().status.caughtUp`, 30_000);
}
/** The least of a desktop shell the popover's own window needs (`shell/desktopCompanion.ts`). */
const TRAY_SHELL = `(() => { if (!location.hash.startsWith('#/tray')) return; const calls = (globalThis.__trayCalls = []); const no = () => Promise.resolve(); globalThis.__PILL_TEST_COMPANION__ = { version: 1, isTray: true, getState: () => Promise.resolve({ platform: 'macos', tray_enabled: true, tray_active: true, hotkey: { state: 'off' } }), setTray: no, setCloseToTray: no, setHotkey: no, setRecording: no, openSystemSettings: no, openMain: (r) => (calls.push(r), no()), hide: no, quit: no, setStatus: no, onState: () => () => {}, onFocusComposer: () => () => {}, onNavigate: () => () => {} }; })();`;
/** What does not fit in the popover: `name` shortens (`cut`: it is long) beside what `say` says and its link, all of it,
 *  the card and Send inside the window, nothing scrolled sideways (its body scrolls by itself, the page never does). */
const TRAY_FITS = (name, say, cut) => `(() => {
  const el = (q) => document.querySelector(q), box = (q) => el(q).getBoundingClientRect(); const out = [];
  if (!el(${J(name)}) || !el(${J(say)} + ' .tpop-act')) return ['not drawn'];
  const n = el(${J(name)}), link = box(${J(say)} + ' .tpop-act'), send = box('.tpop-send'), card = box('.tpop-cap');
  for (const q of ['.tpop', '.tpop-body', '.tpop-cap', '.tpop-rows']) if (el(q) && el(q).scrollWidth > el(q).clientWidth) out.push(q + ' is wider inside: ' + el(q).scrollWidth + ' ' + el(q).clientWidth);
  if (Math.abs(card.left - (innerWidth - card.right)) > 1) out.push('the card is off its middle: ' + card.left + ' ' + (innerWidth - card.right));
  if (send.right > card.right - 7) out.push('Send past the card: ' + send.right + ' ' + card.right);
  if (link.right > send.left - 4) out.push('its link at Send: ' + link.right + ' ' + send.left);
  if (n.getBoundingClientRect().right > link.left) out.push('the name runs into it');
  const pill = getComputedStyle(el(${J(say)} + ' .tpop-act'));
  if (link.height < 24 || parseFloat(pill.borderRadius) < link.height / 2 - 1 || pill.backgroundColor === getComputedStyle(el('.tpop-cap')).backgroundColor) out.push('its link is no pill: ' + link.height + ' ' + pill.borderRadius + ' ' + pill.backgroundColor);
  const hit = document.elementFromPoint(link.right - 2, link.top + link.height / 2);
  if (!hit?.closest('.tpop-act')) out.push('the end of its link is covered by ' + hit?.className);
  const isCut = n.scrollWidth > n.clientWidth;
  if (isCut !== ${!!cut}) out.push(isCut ? 'a short name is cut' : 'the premise: the name is not cut');
  if (isCut && n.clientWidth < 80) out.push('the name is squeezed away: ' + n.clientWidth);
  return out; })()`;
const go = (app, to) => app.run(`(__pill.go(${J(to)}), true)`);
const shot = async (app, name) => (await sleep(700), app.shot(join(OUT, `${name}.png`)));
const type = async (app, words) => {
  await app.run(`(document.querySelector('.comp [contenteditable]')?.focus(), true)`);
  await app.send("Input.insertText", { text: words });
};
/** The words, once: a draft kept from the pass before holds them already. The caret after them, either way. */
const typeOnce = async (app, words) => {
  if (await app.run(`!!document.querySelector('.comp [contenteditable]')?.textContent?.includes(${J(words)})`)) await app.run(`(() => { const e = document.querySelector('.comp [contenteditable]'); e.focus(); getSelection().selectAllChildren(e); getSelection().collapseToEnd(); return true; })()`);
  else await type(app, words);
};
const enter = (app, f) => (f.finger ? app.run(`(document.querySelector('.comp .snd').click(), true)`) : app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" }));

for (const f of FRAMES) {
  const open = { width: f.width, height: f.height, webgl: true, chrome: f.finger ? FINGER : HOVER_FLAGS };
  // ── A workspace in use ────────────────────────────────────────────────────────────────────────────────────────────
  let app = await openApp(open);
  try {
    const hub = app.hub;
    cmd(hub, "workspace.set_default_model", { model: "" });
    // One the demo still runs: its Codex threads' provider (OpenRouter) is switched off once they are made (demo/seed.mjs).
    const model = { name: "Sonnet 5.5" };
    const harness = "claude-code";
    const used = madeId(cmd(hub, "thread.create", { title: "Plan the week", model: model.name, harness }));
    cmd(hub, "thread.send", { thread: used, text: "What is on this week?" });
    const project = app.world.projects[0];
    const hive = rows(hub, "role").find((r) => r.project_role === "hive" && r.scope?.project === project);
    for (const [m, theme] of MODES) {
      const at = `${f.name}-${theme}`;
      await mode(app, f, m);
      // 1. Home's new thread: on the model last used, before anything is picked.
      await go(app, { project: null, screen: { kind: "new" } });
      const shown = await app.until(`${CHIP}?.textContent?.includes(${J(model.name)}) && ${CHIP}.textContent`, 20_000).catch(() => app.run(`${CHIP}?.textContent ?? null`));
      check(`${at}: a new Home thread opens on the model last used`, String(shown).includes(model.name), shown);
      await shot(app, `${at}-1-home-last-used`);
      if (theme === "dark") {
        const before = new Set(rows(hub, "thread").map((t) => t.id));
        await type(app, "Draft the launch note");
        await enter(app, f);
        const made = await waitFor("the thread", () => rows(hub, "thread").find((t) => !before.has(t.id) && !t.project)).catch(() => null);
        check(`${at}: and runs on it`, made?.model === model.name, made && { model: made.model, harness: made.harness });
      }
      // 2. New project: its team starts on it.
      await go(app, { project: null, screen: { kind: "none" } });
      await app.run(`(location.hash = '#/settings/projects/add', true)`);
      const team = await app.until(`${TEAM} && (() => { const c = [...document.querySelectorAll('.np-role .u-mp-chip')].map((x) => x.textContent); return c.length === 2 && c.every((t) => t.includes(${J(model.name)})) && c; })()`, 20_000).catch(() => app.run(`[...document.querySelectorAll('.np-role .u-mp-chip')].map((x) => x.textContent)`));
      check(`${at}: New project's Hive and Workhorse start on it`, team?.length === 2 && team.every((t) => t.includes(model.name)), team);
      await sleep(900);
      await shot(app, `${at}-2-new-project`);
      await app.run(`(document.querySelector('.np-sh button[aria-label="Close"]')?.click(), true)`);
      // 3. A project whose Hive has no model.
      // Its harness left, as an account removed leaves it, or gone too: said either way.
      cmd(hub, "role.update", { role: hive.id, clear: theme === "dark" ? ["model"] : ["model", "harness"] });
      await go(app, { project, screen: { kind: "new" } });
      await app.until(`!!${ROW}`, 20_000).catch(() => null);
      const faults = await app.run(MEASURE(f.finger));
      check(`${at}: Hive with no model is said over the composer`, faults.length === 0, faults);
      await shot(app, `${at}-3-hive-no-model`);
      await app.run(`(${ROW}?.querySelector('.u-btn.pri')?.click(), true)`);
      const set = await waitFor("Hive's model", () => rows(hub, "role").find((r) => r.id === hive.id && r.model)).catch(() => null);
      check(`${at}: one press sets it`, set?.model === model.name, set?.model);
      check(`${at}: and the row goes`, await app.until(`!${ROW}`, 10_000).then(() => true, () => false));
      // 4. An agent's new project, asked in Inbox with its team.
      const name = `Gong ${f.name} ${theme}`;
      const ask = askOf(cmd(hub, "project.create", { name, metadata: { goals: ["Launch the beta"] } }, used));
      check(`${at}: an agent's project.create is asked`, !!ask && !rows(hub, "project").some((p) => p.name === name), ask?.id);
      if (!ask) continue;
      await go(app, { project: null, screen: { kind: "needs", ask: ask.id } });
      const page = `document.querySelector(${J(`.main.akv[data-ask="${ask.id}"]`)})`;
      await app.until(`!!${page}`, 20_000);
      await app.run(`(${page}.querySelector('button.aki-edit')?.click(), true)`);
      const on = await app.until(`(() => { const c = [...${page}.querySelectorAll('.u-mp-chip')].map((x) => x.textContent); return c.length === 2 && c; })()`, 10_000).catch(() => app.run(`${page}?.textContent?.slice(0, 500)`));
      check(`${at}: with its Hive and Workhorse on a model`, Array.isArray(on) && on.every((t) => t.includes(model.name)), on);
      await shot(app, `${at}-4-project-ask`);
      cmd(hub, "ask.answer", { ask: ask.id, part: ask.parts[0].id, value: { kind: "yes" }, through: "the app" });
      const made = await waitFor("the project", () => rows(hub, "project").find((p) => p.name === name)).catch(() => null);
      const roles = rows(hub, "role").filter((r) => r.scope?.project === made?.id);
      check(`${at}: the yes makes it, ready to run`, roles.length === 2 && roles.every((r) => r.model === model.name), roles.map((r) => r.model));
      await go(app, { project: made.id, screen: { kind: "thread", id: made.setup_thread } });
      await app.until(`!!document.querySelector('.comp')`, 20_000);
      check(`${at}: its Project setup says nothing is missing`, await app.run(`!${ROW}`));
      await shot(app, `${at}-5-project-setup`);
    }
  } catch (e) {
    // The other sizes still run.
    check(`${f.name}: a workspace in use, to its end`, false, `${e?.message} ${e?.stdout ?? ""}`);
  } finally {
    await app.close();
  }
  // ── A workspace with nothing to run on: a model there, its account off ────────────────────────────────────────────
  app = await openApp({ ...open, bare: true });
  try {
    const hub = app.hub;
    cmd(hub, "harness.add", { name: "claude-code", version: "1" });
    cmd(hub, "account.add", { name: "Anthropic", kind: "key", format: "anthropic", address: "https://api.anthropic.com", credential: "demo-anthropic", models: { "Sonnet 5.5": "" } });
    cmd(hub, "account.turn_off", { account: "Anthropic" });
    // The demo's own, there even with nothing seeded (demo/run.mjs): it serves Gemini 3 Pro.
    cmd(hub, "account.turn_off", { account: "Antigravity" });
    for (const [m, theme] of MODES) {
      const at = `${f.name}-${theme}`;
      await mode(app, f, m);
      await go(app, { project: null, screen: { kind: "new" } });
      await app.until(`!!document.querySelector('.comp [contenteditable]')`, 30_000);
      await sleep(1_500);
      const runsOn = await app.run(`__pill.the().read("settings.defaults", {}).then((d) => d.runs_on ?? null)`);
      check(`${at}: the hub has nothing to run on`, runsOn === null, runsOn);
      const before = rows(hub, "thread").length;
      await typeOnce(app, "Plan the launch");
      await enter(app, f);
      await app.until(`!!${ROW} || !!document.querySelector('.sub-setup')`, 10_000).catch(() => null);
      const said = await app.run(`(${ROW} || document.querySelector('.sub-setup'))?.textContent ?? null`);
      check(`${at}: with nothing to run on, a model is asked for`, !!said, said);
      await sleep(500);
      check(`${at}: and nothing is sent`, rows(hub, "thread").length === before, { before, after: rows(hub, "thread").length });
      check(`${at}: the words stay`, await app.run(`document.querySelector('.comp [contenteditable]')?.textContent?.includes('Plan the launch')`));
      await shot(app, `${at}-6-pick-a-model`);
      await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await sleep(400);
      const faults = await app.run(MEASURE(f.finger));
      check(`${at}: its row sits right`, faults.length === 0, faults);
      await shot(app, `${at}-7-no-model-picked`);
    }
    // The Assistant's own thread, there from before: it follows the model chosen for the Assistant, whose account was
    // turned off since, and its row still names it.
    const chosen = "Sonnet 5.5";
    cmd(hub, "account.turn_on", { account: "Anthropic" });
    cmd(hub, "harness.set_auth", { harness: "claude-code", mode: "api", provider: "Anthropic" });
    cmd(hub, "workspace.set_assistant_model", { model: chosen, harness: "claude-code" });
    cmd(hub, "channel.add", { name: "In-app", plugin: "dev.pill.inapp" });
    const own = await waitFor("the Assistant's thread", () => rows(hub, "workspace")[0]?.assistant_thread);
    cmd(hub, "account.turn_off", { account: "Anthropic" });
    const ownRow = () => rows(hub, "thread").find((t) => t.id === own);
    const kept = ownRow();
    check(`${f.name}: the premise: the Assistant's thread follows it and still names it`, kept?.model === chosen && kept.follows_assistant === true, kept && { model: kept.model, follows: kept.follows_assistant });
    for (const [m, theme] of MODES) {
      const at = `${f.name}-${theme}`;
      await mode(app, f, m);
      await go(app, { project: null, screen: { kind: "thread", id: own } });
      await app.until(`!!document.querySelector('.comp [contenteditable]')`, 30_000);
      await sleep(1_500);
      const runs = await app.run(`__pill.the().read("settings.defaults", {}).then((d) => d.assistant_runs)`);
      check(`${at}: the hub says the Assistant's model cannot run`, runs === false, runs);
      await typeOnce(app, "What is on today?");
      await enter(app, f);
      await app.until(`!!${ROW}`, 10_000).catch(() => null);
      const said = await app.run(`${ROW}?.textContent ?? null`);
      check(`${at}: the Assistant's thread asks for another`, /^Model unavailable/.test(said ?? ""), said);
      await sleep(500);
      const now = ownRow();
      check(`${at}: and is sent nothing`, (now.queued ?? []).length === (kept.queued ?? []).length && now.last_seq === kept.last_seq, { queued: now.queued, last_seq: [kept.last_seq, now.last_seq] });
      check(`${at}: its words stay`, await app.run(`document.querySelector('.comp [contenteditable]')?.textContent?.includes('What is on today?')`));
      await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await sleep(400);
      const faults = await app.run(MEASURE(f.finger));
      check(`${at}: its row sits right`, faults.length === 0, faults);
      await shot(app, `${at}-9-assistant-model-unavailable`);
    }
    // The Menu Bar popover: the same thought there is held back too, its words kept, a press from where a model is set.
    if (!f.finger) {
      const LONG = "International partnerships and field operations";
      const far = madeId(cmd(hub, "project.create", { name: LONG }));
      await app.send("Page.addScriptToEvaluateOnNewDocument", { source: TRAY_SHELL });
      for (const [m, theme] of MODES) {
        await app.send("Emulation.setDeviceMetricsOverride", { width: 380, height: 520, deviceScaleFactor: 0, mobile: false });
        for (const [to, value, opens] of [["home", "", "#/settings/models"], ["long-name", far, `#/p/${far}`], ["assistant", "__assistant__", "#/assistant"]]) {
          const at = `tray-${theme}-${to}`;
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${m}&at=${at}#/tray` });
          await app.until(`!!document.querySelector('.tpop-field') && __pill.the().status.caughtUp && [...document.querySelectorAll('.tpop-sel option')].some((o) => o.value === ${J(value)})`, 30_000);
          await app.run(`(() => { const s = document.querySelector('.tpop-sel'); s.value = ${J(value)}; s.dispatchEvent(new Event('change', { bubbles: true })); document.querySelector('.tpop-field').focus(); return true; })()`);
          await sleep(700);
          const before = [rows(hub, "thread").length, ownRow().last_seq];
          await app.send("Input.insertText", { text: "Plan the launch" });
          await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" });
          const said = await app.until(`document.querySelector('.tpop-say.fault')?.textContent`, 10_000).catch(() => null);
          check(`${at}: a model is asked for`, /^No model\s*Pick one$/.test((said ?? "").trim()), said);
          check(`${at}: said to a screen reader`, (await app.run(`document.querySelector('.tpop-say.fault [role="alert"]')?.textContent`)) === "No model");
          check(`${at}: nothing is sent`, J([rows(hub, "thread").length, ownRow().last_seq]) === J(before));
          check(`${at}: the words stay`, (await app.run(`document.querySelector('.tpop-field').value`)).includes("Plan the launch"));
          const sits = await app.run(TRAY_FITS('.tpop-dest-v', '.tpop-say.fault', to === "long-name"));
          check(`${at}: it fits beside Send`, sits.length === 0, sits);
          await shot(app, `${at}-8-no-model`);
          if (to === "long-name") {
            // The check itself: with the card as wide as what it holds, as it was once, it must not pass.
            await app.run(`(document.head.insertAdjacentHTML('beforeend', '<style id="wide">.tpop-body,.tpop-cap{grid-template-columns:auto!important}</style>'), true)`);
            const wide = await app.run(TRAY_FITS('.tpop-dest-v', '.tpop-say.fault', true));
            check(`${at}: a card past the popover's edge is caught`, wide.length > 0, wide);
            await app.run(`(document.getElementById('wide').remove(), true)`);
          }
          await app.run(`(document.querySelector('.tpop-say.fault .tpop-act').click(), true)`);
          const went = await app.run(`__trayCalls.at(-1)`);
          check(`${at}: Pick one opens where it is picked`, String(went).startsWith(opens), went);
          await app.run(`(localStorage.removeItem('pill.tray.draft'), true)`);
        }
      }
      // Sent to the project with the long name, once a model runs: its name shortens beside Open too.
      cmd(hub, "account.turn_on", { account: "Anthropic" });
      for (const [m, theme] of MODES) {
        const at = `tray-${theme}-long-name`;
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${m}&at=${at}-sent#/tray` });
        await app.until(`!!document.querySelector('.tpop-field') && __pill.the().status.caughtUp && [...document.querySelectorAll('.tpop-sel option')].some((o) => o.value === ${J(far)})`, 30_000);
        await app.run(`(() => { const s = document.querySelector('.tpop-sel'); s.value = ${J(far)}; s.dispatchEvent(new Event('change', { bubbles: true })); document.querySelector('.tpop-field').focus(); return true; })()`);
        await sleep(700);
        await app.send("Input.insertText", { text: "Plan the launch" });
        await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" });
        const said = await app.until(`document.querySelector('.tpop-say.ok')?.textContent`, 20_000).catch(() => app.run(`document.querySelector('.tpop-say')?.textContent ?? null`));
        check(`${at}: sent once a model runs`, (said ?? "").startsWith(`Sent to ${LONG}`), said);
        const sits = await app.run(TRAY_FITS('.tpop-say-w', '.tpop-say.ok', true));
        check(`${at}: what was sent fits beside Send`, sits.length === 0, sits);
        await shot(app, `${at}-10-sent`);
      }
    }
  } catch (e) {
    // The other sizes still run.
    check(`${f.name}: nothing to run on, to its end`, false, `${e?.message} ${e?.stdout ?? ""}`);
  } finally {
    await app.close();
  }
}
const fails = checks.filter((c) => !c.ok);
writeFileSync(join(OUT, "checks.json"), JSON.stringify(checks, null, 2));
console.log(`${checks.length - fails.length}/${checks.length} checks pass; pictures in ${OUT}`);
process.exit(fails.length ? 1 : 0);
