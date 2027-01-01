// The desktop app's staged update, for looking at by eye (UI Quality Gate, layer 3; itm_01MASZ03F1): its toast over Home
// with a Redpill version, the longest it says ("1.0.2-redpill.14 ready"), and the confirms that say what stops: "Restart to
// update", Update's own and "Restart Pill?" (the AppImage's) while the running threads are still being read, then answered,
// or not answered in five seconds ("Couldn't check what stops. Try again", itm_01MB67KGS0) and tried again, Update's own
// agreed to then with the hub out of reach ("Couldn't reach your hub. Try again."), and not answered in zh-CN;
// and "Turn off computer use", whose list is there at once, in two rows. The running app on the demo's hub, the desktop's
// shell stood in (`__PILL_TEST_UPDATER__`, `__PILL_TEST_APPIMAGE__`), and for the last a machine whose screen is in use
// (mac-layer.mjs), on a desktop, a tablet, a phone and a phone held sideways, Dark and Light.
//
// Each confirm is measured (waves/active #95772): its buttons stay where they are as the answer comes, be it none, one,
// three, eight threads or four with long names; its words are as far apart whatever it says; nothing in it scrolls; and
// Dark and Light are the same. Not a test; it exits 1 when a picture is missing or, unless `--measure` says only to
// measure, when one of those is not so or the toast's words take a second line.
//
//   CHROME=… node test/updater-ready-shots.mjs <folder> [--dist <built app>] [--measure]

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { cmd, demoAtRest, openApp, rows } from "./browser.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";
import { macRow, standIn } from "./mac-layer.mjs";

const args = process.argv.slice(2);
const out = resolve(args[0] ?? "updater-ready-shots");
const dist = args.includes("--dist") ? resolve(args[args.indexOf("--dist") + 1]) : "";
const only = args.includes("--measure");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const VERSION = "1.0.2-redpill.14";

const SHELL = `(() => {
  if (window.top !== window) return;
  const heard = new Set();
  const u = (window.__up = { state: { current_version: "1.0.2-redpill.13", channel: "redpill", channel_pinned: true, install_mode: "self_update", phase: "idle", version: null, published_at: null, notes: null, bytes_done: null, bytes_total: null, checked_at: 1797000000, error_code: null }, move(to) { Object.assign(u.state, to); for (const cb of heard) cb({ ...u.state }); return true; } });
  const as = () => Promise.resolve({ ...u.state });
  window.__PILL_TEST_UPDATER__ = { version: 1, getState: as, checkNow: as, download: as, cancel: as, restartToUpdate: as, setChannel: as, onState: (cb) => (heard.add(cb), () => heard.delete(cb)) };
  // The AppImage added, and only to be restarted: where a load asks for it.
  if (!sessionStorage.getItem("shots.appimage")) return;
  const a = { state: "restart_pending", move_mode: "in_place", home: "/home/maya", running_from: "/home/maya/.local/bin/Pill.AppImage", canonical_path: "/home/maya/.local/bin/Pill.AppImage", current_version: "1.0.1", other_copy: false, copy_there: false, other_version: null, can_replace: false, external_entry: null, bytes_done: null, bytes_total: null, bytes_needed: null, bytes_free: null, error_code: null, error_folder: null, prompt: false, busy: false, just_added: false, original_kept: null };
  const is = () => Promise.resolve({ ...a });
  window.__PILL_TEST_APPIMAGE__ = { version: 1, getState: is, add: is, restart: is, remove: is, undoRemove: is, dismiss: is, ackNotice: is, onState: () => () => {} };
})();`;
/** The running threads' list, not read until `__read(ids)`, and those then: a quiet demo runs none. */
const HOLD = `(() => {
  const p = __pill.the(), list = p.list.bind(p), watchList = p.watchList.bind(p), waiting = [];
  let keys;
  const held = (s) => s?.kind === 'thread' && s.where?.state === 'running';
  p.list = (s) => (held(s) ? keys : list(s));
  p.watchList = (s, cb) => {
    if (!held(s)) return watchList(s, cb);
    let gone = false;
    waiting.push(() => gone || cb(keys));
    if (keys) queueMicrotask(() => gone || cb(keys));
    return () => void (gone = true);
  };
  window.__read = (ids) => ((keys = ids), waiting.forEach((go) => go()), true);
  return true;
})()`;

const VIEWS = [
  { name: "desktop-1440x900", width: 1440, height: 900 },
  { name: "tablet-834x1194-coarse", width: 834, height: 1194, finger: true },
  { name: "phone-390x844-coarse", width: 390, height: 844, finger: true },
  { name: "phone-sideways-844x390-coarse", width: 844, height: 390, finger: true, sideways: true },
];
const TOAST = `[...document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-card')].find((c) => c.textContent.includes(${J(VERSION)}))`;
const CONFIRM = `document.querySelector('.pcf')`;
const OWN = `document.querySelector('section[data-desktop]')`;
/** Update, where a release is on offer. */
const OFFER = `[...document.querySelectorAll('.us-page section.upv button')].find((b) => b.checkVisibility() && b.textContent.trim() === 'Update')`;
const press = (within, label) => `(() => { const b = [...${within}.querySelectorAll('button')].find((b) => b.checkVisibility() && b.textContent.trim() === ${J(label)}); b.click(); return true; })()`;

/** The confirm at rest. */
const STOOD = `(() => { const c = ${CONFIRM}; return !!c && getComputedStyle(c).opacity === '1' && !c.getAnimations().length; })()`;
/**
 * The confirm: its words, how tall it is, where its buttons stand, whether it scrolls, and its gaps, from words to words:
 * over its title, title to sentence, sentence to answer, answer to buttons, under the buttons.
 */
const AT = `(() => {
  const c = ${CONFIRM}, box = c.getBoundingClientRect(), foot = c.querySelector('.pcfb').getBoundingClientRect(), one = (v) => Math.round(v * 10) / 10;
  const ink = (el) => { const r = document.createRange(); r.selectNodeContents(el); return r.getBoundingClientRect(); };
  const says = c.querySelector('.us-stops-wait, .us-none, .us-stops, .us-stops-fail'), words = says.matches('.us-stops-fail') ? [says.firstChild] : [...says.querySelectorAll('.us-row-n, .us-row-s')];
  const title = ink(c.querySelector('h2')), lead = ink(c.querySelector(':scope > p.q')), first = ink(words[0] ?? says), last = ink(words.at(-1) ?? says);
  return { words: c.innerText.replace(/\\s*\\n\\s*/g, ' | '), tall: one(box.height), top: one(box.top), buttons: one(foot.top), gaps: [title.top - box.top, lead.top - title.bottom, first.top - lead.bottom, foot.top - last.bottom, box.bottom - foot.bottom].map(one), scrolls: c.scrollHeight > c.clientHeight + 1, disabled: [...c.querySelectorAll('.pcfb button')].filter((b) => b.disabled).map((b) => b.textContent.trim()) };
})()`;
const CHECKED = `!${CONFIRM}.querySelector('.us-stops-wait')`;
/** Four names of 76 characters each: each wraps. */
const LONG = [
  "Compare the harbour photographers and their licences before Friday's meeting",
  "Draft the partner announcement for the second rollout and send it to Morgan.",
  "Rebuild the search index for every archived project, then measure all of it.",
  "Check the invoices against the signed supplier quotes and flag what differs.",
];

const missed = [];
const said = {};
const moves = [];
/** What is wrong with a confirm as it stands (waves/active #95772, its acceptance). */
const faults = (at) => [
  ...(Math.abs(at.gaps[1] - 16) <= 1 && Math.abs(at.gaps[2] - 16) <= 1 && at.gaps[3] >= 15.5 && at.gaps[3] <= 18.5 ? [] : [`its gaps are ${at.gaps}`]),
  ...(at.scrolls ? ["it scrolls"] : []),
];
for (const finger of [false, true]) {
  // The languages offered, for the one picture in zh-CN.
  const app = await withHubEnv({ PILL_HUB_FEATURES: "i18n_chinese" }, () => openApp({ width: finger ? 834 : 1440, height: finger ? 1194 : 900, hover: !finger, realistic: true, quiet: true, dist }));
  let loads = 0;
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: SHELL });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.run(`(localStorage.setItem('pill.welcome-seen', '1'), true)`);
    await demoAtRest(app, { ms: 240_000 });
    // Those the page has: it never ends checking for one it is not given.
    const has = new Set(await app.run(`new Promise((done) => __pill.the().watchList({ kind: 'thread' }, (all) => all?.length >= 8 && done(all)))`));
    const titled = rows(app.hub, "thread").filter((r) => r.title);
    const all = titled.filter((r) => has.has(r.id));
    console.log(`threads: ${all.length} on the page, not there ${J(titled.filter((r) => !has.has(r.id)).map((r) => [r.title, r.state, r.archived ?? null]))}`);
    /** The demo's own threads, those a person would have at work first. */
    const ids = [...new Set([...["Reading list", "Tax documents", "Garden layout"].map((t) => all.find((r) => r.title === t)), ...all])].filter(Boolean).map((r) => r.id);
    if (ids.length < 8) throw new Error(`the demo has ${ids.length} threads`);

    /** A page of its own, on every view in both modes: `go` with what draws it. */
    const each = async (go) => {
      for (const v of VIEWS.filter((v) => !!v.finger === finger)) {
        await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height: v.height, deviceScaleFactor: 0, mobile: false });
        for (const [mode, data] of [["dark", "ink"], ["light", "paper"]]) {
          const shot = async (state, more = {}) => {
            said[`${state}-${v.name}-${mode}`] = { ...more, sideways: await app.run(`document.scrollingElement.scrollWidth > innerWidth + 1`) };
            await app.shot(join(out, `${state}-${v.name}-${mode}.png`));
          };
          const fresh = async ({ fixture = { state: "none", desktopManaged: true, nodes: 0 }, appimage = false, ready = !appimage } = {}) => {
            const load = `r${++loads}`;
            await app.run(`(sessionStorage.${appimage ? "setItem('shots.appimage', '1')" : "removeItem('shots.appimage')"}, true)`);
            await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${data}&load=${load}#/` });
            await app.until(`location.search.includes(${J(load)}) && typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(data)} && !!__pill.the?.()?.status?.caughtUp`, 40_000);
            await app.run(`document.fonts.ready.then(() => true)`);
            await app.run(`(__pill.fleet.fixture(${J(fixture)}), true)`);
            await app.run(HOLD);
            if (ready) await app.run(`__up.move({ phase: "ready", version: ${J(VERSION)} })`);
          };
          /** The confirm up and checking, then answered with `threads`: measured, and drawn as `name`. */
          const answered = async (name, threads, { checking = false } = {}) => {
            await app.until(STOOD, 10_000);
            const before = await app.run(AT);
            if (checking) await shot(`${name}-checking`, before);
            await app.run(`__read(${J(threads)})`);
            await app.until(CHECKED, 10_000);
            await wait(300);
            const after = await app.run(AT);
            const how = `${name}-${threads.length}${after.words.includes(LONG[0]) ? "-long" : ""}`;
            const moved = Math.round((after.buttons - before.buttons) * 10) / 10;
            moves.push({ view: v.name, mode, state: how, moved, tall: [before.tall, after.tall], top: after.top, gaps: [before.gaps, after.gaps], scrolls: after.scrolls });
            await shot(how, { ...after, moved });
            if (!after.words.includes(threads.length ? "Running threads" : "Nothing else stops.")) missed.push(`${how} ${v.name} ${mode}: ${after.words}`);
            if (only) return;
            const bad = [...faults(before).map((f) => `checking, ${f}`), ...faults(after), ...(moved ? [`its buttons moved ${moved}px`] : []), ...(threads.length ? (after.tall > before.tall ? [] : ["it is no taller for its list"]) : after.tall === before.tall ? [] : [`${before.tall} tall while checking, then ${after.tall}`])];
            missed.push(...bad.map((b) => `${how} ${v.name} ${mode}: ${b}`));
          };
          /** The confirm up and checking, and no answer in time: measured, drawn as `name`, then tried again. */
          const unanswered = async (name) => {
            await app.until(STOOD, 10_000);
            const before = await app.run(AT);
            await app.until(`!!${CONFIRM}.querySelector('.us-stops-fail')`, 15_000);
            await wait(300);
            const after = await app.run(AT);
            const moved = Math.round((after.buttons - before.buttons) * 10) / 10;
            moves.push({ view: v.name, mode, state: `${name}-not-checked`, moved, tall: [before.tall, after.tall], top: after.top, gaps: [before.gaps, after.gaps], scrolls: after.scrolls });
            await shot(`${name}-not-checked`, { ...after, moved });
            await app.run(press(CONFIRM, "Try again"));
            await wait(300);
            const anew = await app.run(AT);
            if (only) return;
            const bad = [...faults(after), ...(moved || after.tall !== before.tall ? [`it moved ${moved}px, ${before.tall} tall and then ${after.tall}`] : []), ...(after.disabled.length ? [`${after.disabled} cannot be pressed`] : []), ...(J([anew.tall, anew.buttons, anew.disabled]) === J([before.tall, before.buttons, before.disabled]) ? [] : [`tried again, it is not as it was: ${J(anew)}`])];
            missed.push(...bad.map((b) => `${name}-not-checked ${v.name} ${mode}: ${b}`));
          };
          /**
           * Update's confirm with the hub out of reach: not answered, then agreed to all the same and refused. Measured
           * against where it stood while checking, and drawn.
           */
          const offline = async () => {
            const away = (yes) => fetch(`http://127.0.0.1:${app.port}/__demo/hub-away`, { method: "POST", body: J({ away: yes }) });
            await fresh({ fixture: { state: "available", scope: "nodes", toHub: true } });
            await app.run(`(location.hash = '#/settings/updates', true)`);
            await app.until(`!!${OFFER}`, 20_000);
            try {
              await away(true);
              await app.until(`__pill.the().status.line !== 'open'`, 20_000);
              await app.run(`(${OFFER}.click(), true)`);
              await app.until(STOOD, 10_000);
              const before = await app.run(AT);
              await app.until(`!!${CONFIRM}.querySelector('.us-stops-fail .lk')`, 15_000);
              await wait(300);
              const failed = await app.run(AT);
              await app.run(press(CONFIRM, "Update"));
              await app.until(`/Couldn't reach your hub\\. Try again\\./.test(${CONFIRM}.textContent)`, 10_000);
              await wait(300);
              const after = await app.run(AT);
              const moved = [failed, after].map((at) => Math.round((at.buttons - before.buttons) * 10) / 10);
              const red = await app.run(`${CONFIRM}.querySelectorAll('.why').length`);
              moves.push({ view: v.name, mode, state: "update-offline", moved, tall: [before.tall, failed.tall, after.tall], top: after.top, gaps: [before.gaps, failed.gaps, after.gaps], scrolls: after.scrolls });
              await shot("update-offline", { ...after, moved });
              if (only) return;
              const bad = [...faults(after), ...(moved.some(Boolean) || after.tall !== before.tall ? [`it moved ${moved}px, ${before.tall} tall and then ${after.tall}`] : []), ...(red === 1 ? [] : [`${red} faults are said`]), ...(after.disabled.length ? [`${after.disabled} cannot be pressed`] : [])];
              missed.push(...bad.map((b) => `update-offline ${v.name} ${mode}: ${b}`));
            } finally {
              await away(false);
              await app.until(`__pill.the().status.line === 'open'`, 40_000);
            }
          };
          /** "Restart to update?" up, still checking. */
          const restart = async () => {
            await fresh();
            await app.run(`(location.hash = '#/settings/updates', true)`);
            await app.until(`${OWN}?.dataset.desktop === 'ready'`, 20_000);
            await app.run(press(OWN, "Restart to update"));
          };
          try {
            await go({ v, mode, shot, fresh, answered, unanswered, offline, restart });
          } catch (e) {
            missed.push(`${v.name} ${mode}: ${String(e?.message ?? e).split("\n")[0]}`);
            await app.shot(join(out, `FAILED-${v.name}-${mode}-${loads}.png`)).catch(() => {});
          }
        }
      }
    };

    await each(async ({ v, mode, shot, fresh, answered, unanswered, offline, restart }) => {
      if (!v.sideways) {
        await fresh();
        await app.until(`!!(${TOAST})`, 15_000);
        await wait(600);
        const m = await app.run(`(() => { const c = ${TOAST}, t = c.querySelector('.u-toast-t'), r = c.getBoundingClientRect(); return { words: t.textContent, lines: Math.round(t.getBoundingClientRect().height / parseFloat(getComputedStyle(t).lineHeight)), card: [r.left, r.top, r.width, r.height].map(Math.round) }; })()`);
        await shot("toast", m);
        if (m.lines !== 1 && !only) missed.push(`toast ${v.name} ${mode}: ${J(m)}`);
      }
      for (const n of [0, 1, 3, 8]) {
        await restart();
        await answered("restart", ids.slice(0, n), { checking: !n });
      }
      await restart();
      await unanswered("restart");
      // Update's own confirm, which waits the same way.
      for (const n of [0, 3]) {
        await fresh({ fixture: { state: "available", scope: "nodes" } });
        await app.run(`(location.hash = '#/settings/updates', true)`);
        await app.until(`!!${OFFER}`, 20_000);
        await app.run(`(${OFFER}.click(), true)`);
        await answered("update", ids.slice(0, n), { checking: !n });
      }
      await fresh({ fixture: { state: "available", scope: "nodes" } });
      await app.run(`(location.hash = '#/settings/updates', true)`);
      await app.until(`!!${OFFER}`, 20_000);
      await app.run(`(${OFFER}.click(), true)`);
      await unanswered("update");
      await offline();
      // "Restart Pill?", from Settings: with nothing running it asks only when pressed before that is known.
      const section = `document.querySelector('[data-applications]')`;
      for (const n of [0, 3]) {
        await fresh({ appimage: true });
        await app.run(`(location.hash = '#/settings/general', true)`);
        await app.until(`!!${section}`, 20_000);
        await app.run(`(${section}.scrollIntoView({ block: 'center' }), true)`);
        await app.run(press(section, "Restart"));
        await answered("restart-pill", ids.slice(0, n), { checking: !n });
      }
    });

    // A list with nothing to wait for, two rows of it: a machine whose screen one thread uses and two wait for.
    const node = rows(app.hub, "place").find((p) => p.node)?.node;
    const mac = macRow({ items: { accessibility: "granted", screen_recording: "granted", full_disk_access: "granted" } });
    mac.computer_use = { ...mac.computer_use, running: true, lease: { holder: ids[0], since: 1_797_000_000_000, queued: [ids[1], ids[2]] } };
    const { identifier } = await standIn(app, { node, row: mac, touch: finger ? 5 : 0 });
    await each(async ({ v, mode, shot, fresh }) => {
      await fresh({ ready: false });
      await app.run(`__read(${J(ids.slice(0, 3))})`);
      await app.run(`(__pill.go({ project: null, screen: { kind: "settings-page", area: "places", path: [${J(node)}, "computer-use"] } }), true)`);
      const off = `document.querySelector('.pcu [role=switch][aria-checked=true]:not([disabled], [aria-disabled=true])')`;
      await app.until(`!!${off}`, 20_000);
      await wait(300);
      await app.run(`(${off}.click(), true)`);
      await app.until(STOOD, 10_000);
      const at = await app.run(AT);
      await shot("places-2-rows", at);
      if (!/Using the screen \|.*Waiting for it \|/.test(at.words)) missed.push(`places ${v.name} ${mode}: ${at.words}`);
      if (!only) missed.push(...faults(at).map((f) => `places ${v.name} ${mode}: ${f}`));
    });
    await app.send("Page.removeScriptToEvaluateOnNewDocument", { identifier });

    // In zh-CN, whose "Try again" is two characters: as wide as its word, beside its sentence.
    cmd(app.hub, "member.set_ui_prefs", { locale: "zh-CN" });
    await each(async ({ v, mode, shot, fresh }) => {
      await app.until(`document.documentElement.lang === 'zh-Hans'`, 20_000);
      await fresh({ fixture: { state: "available", scope: "nodes" } });
      await app.run(`(location.hash = '#/settings/updates', true)`);
      const zh = OFFER.replace("'Update'", "'更新'");
      await app.until(`!!${zh}`, 20_000);
      await app.run(`(${zh}.click(), true)`);
      await app.until(`!!${CONFIRM}?.querySelector('.us-stops-fail .lk')`, 20_000);
      await wait(300);
      const link = await app.run(`(() => { const lk = ${CONFIRM}.querySelector('.us-stops-fail .lk'), r = document.createRange(); r.selectNodeContents(lk); const word = r.getBoundingClientRect(); r.selectNodeContents(lk.parentElement.firstChild); return { says: lk.textContent.trim(), box: lk.getBoundingClientRect().width, word: word.width, apart: word.left - r.getBoundingClientRect().right }; })()`);
      await shot("update-not-checked-zh-CN", { ...(await app.run(AT)), link });
      console.log(`zh-CN ${v.name} ${mode} ${J(link)}`);
      if (!only && (link.says !== "重试" || Math.abs(link.box - link.word) > 1 || link.apart > 6)) missed.push(`zh-CN ${v.name} ${mode}: ${J(link)}`);
    });
    cmd(app.hub, "member.set_ui_prefs", { locale: "en" });
    await app.until(`document.documentElement.lang === 'en'`, 20_000);

    // Last, for they stay in the demo: names that wrap.
    const project = app.world.projects[0];
    for (const title of LONG) cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
    const long = LONG.map((title) => rows(app.hub, "thread").find((r) => r.title === title)?.id);
    if (long.some((id) => !id)) throw new Error("the long names are not in the demo");
    await each(async ({ answered, restart }) => {
      await restart();
      await answered("restart", long);
    });
  } catch (e) {
    missed.push(`${finger ? "finger" : "mouse"}: ${e?.stack ?? e}`);
  } finally {
    await app.close();
  }
}
// Dark and Light are one layout.
for (const [name, at] of Object.entries(said)) {
  const twin = name.endsWith("-dark") && said[name.replace(/-dark$/, "-light")];
  if (twin && at.gaps && !only && J([at.tall, at.buttons, at.gaps]) !== J([twin.tall, twin.buttons, twin.gaps])) missed.push(`${name}: not as Light is: ${J([at.tall, at.buttons, at.gaps])}, ${J([twin.tall, twin.buttons, twin.gaps])}`);
}
writeFileSync(join(out, "measures.json"), JSON.stringify({ missed, moves, said }, null, 1));
for (const m of moves) console.log(`moved ${J(m)}`);
for (const [name, at] of Object.entries(said)) if (name.startsWith("places")) console.log(`places ${name} ${J(at)}`);
if (missed.length) {
  console.error(missed.map((m) => `MISSED ${m}`).join("\n"));
  process.exit(1);
}
