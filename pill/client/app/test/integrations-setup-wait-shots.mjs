// Pictures of a first setup's wait for the UI quality gate's Layer 3, at desktop
// (1440x900, a mouse), tablet (834x1194, a finger) and phone (390x844, a finger), in Ink (dark) and Paper (light): the
// real app on a real hub. Telegram's is on a real `pill-node` too, its answer to the install held (`HOLD`); the other
// kinds' machine is stood in for (integrations-setup-wait-lib.mjs), as the dictation status and a harness's machines are.
//
//   telegram-0-quick     the tool asked for, not slow yet
//   telegram-1-setup     a slow first setup: no QR's place (-rtl, -still: right to left, and with reduced motion, on a tablet)
//   telegram-2-getting   the tool there, the code on its way
//   telegram-3-qr        the QR
//   telegram-4-number    the same setup, by phone number
//   telegram-5-late      the tool there, the code late (LONG_WAIT_MS, made short)
//   telegram-6-late-number  the number handed over, and Telegram slow to send its code
//   <kind>-setup         github, wacli, helm, resend, uber (its companion), your-browser, contabo (its longest form)
//   uber-free, uber-held its companion before and while it is added, with another machine to choose: Runs on is held, a value with no chevron
//   dictation-list, dictation-page, dictation-percent
//   harness-updating, harness-install
//
// Each is read too: what it must and must never say, nothing wider than the screen, no words cut off, 44px under a
// finger, the wait in view; and Telegram's sheet is one size from the press to its QR. Exits 1 where one is not as asked.
//
//   CHROME=… node test/integrations-setup-wait-shots.mjs <folder>   SHOTS_VIEWS=desktop,tablet,phone SHOTS_MODES=ink,paper

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { liveNode, missing } from "./integrations-live-node.mjs";
import { CODE, PHONE, offerInAppLogin, openSheet, press as pressIn, telegramNode, type, until } from "./integrations-telegram-live.mjs";
import { HOLD, KINDS, SHORT, closeSheet, load, openKind, press, sleep, standIn, telegramSheet, unseed, waitAt } from "./integrations-setup-wait-lib.mjs";

const lack = missing();
if (lack) {
  console.error(lack);
  process.exit(1);
}
const out = resolve(process.argv[2] ?? process.env.SHOTS_DIR ?? "/tmp/setup-wait-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const notes = [];
const missed = [];
let taken = 0;

async function shot(app, name, tag, { scope = ".u-sheet", must = [], never = [], finger }) {
  await sleep(450);
  const read = await app.run(`(() => {
    const scope = [...document.querySelectorAll(${J(scope)})].at(-1);
    if (!scope) return { words: "", cut: [], small: [], sideways: 0 };
    const hidden = (e) => { for (let n = e; n && n !== document.body; n = n.parentElement) { const cs = getComputedStyle(n), r = n.getBoundingClientRect(); if (r.width <= 2 || r.height <= 2 || cs.clipPath !== 'none' || cs.visibility === 'hidden') return true; } return false; };
    const at = (e) => e.getClientRects().length && !hidden(e);
    return {
      words: scope.innerText.replace(/\\s+/g, ' '),
      cut: [...scope.querySelectorAll('p, button, label, span, strong, h1, h2, h3')].filter((e) => at(e) && e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).overflow !== 'visible' && getComputedStyle(e).display !== 'inline').map((e) => e.textContent.trim().slice(0, 50)),
      small: [...scope.querySelectorAll('button, input, select')].filter((e) => at(e) && !e.closest('.u-facts')).map((e) => ({ t: (e.textContent || e.getAttribute('aria-label') || e.tagName).trim().slice(0, 30), h: Math.round(e.getBoundingClientRect().height) })).filter((r) => r.h < 32),
      sideways: document.documentElement.scrollWidth - innerWidth,
    };
  })()`);
  await app.shot(join(out, `${name}-${tag}.png`));
  taken++;
  const wait = await waitAt(app);
  const bad = [...(wait && !wait.inView ? [`the wait is out of view ${J(wait)}`] : []), ...must.filter((m) => !read.words.includes(m)).map((m) => `missing "${m}"`), ...never.filter((n) => read.words.includes(n)).map((n) => `says "${n}"`), ...(read.sideways > 0 ? [`sideways ${read.sideways}px`] : []), ...(read.cut.length ? [`cut off ${J(read.cut)}`] : []), ...(finger && read.small.length ? [`small ${J(read.small)}`] : [])];
  notes.push(`${name}-${tag}: ${bad.length ? `NOT AS ASKED ${bad.join("; ")} | ${read.words.slice(0, 500)}` : "ok"}`);
  if (bad.length) missed.push(`${name}-${tag}: ${bad.join("; ")}`);
}
const TOO_SOON = ["Getting a code", "Generating QR code", "Scan with", "Waiting for you", "Testing the", "Asking for a code"];
const SETUP = (name) => ({ must: [`Setting up ${name}`, "This may take a few minutes on"], never: TOO_SOON });

/** Right to left, and with reduced motion: what the track does then, and a picture of each. */
async function otherWays(app, tag, finger) {
  const bar = () => app.run(`(() => { const b = document.querySelector('.u-setup-bar'); const i = getComputedStyle(b.firstElementChild); return { scale: getComputedStyle(b).scale, runs: i.animationName, soft: i.opacity, whole: b.firstElementChild.offsetWidth === b.offsetWidth }; })()`);
  await app.run(`(document.documentElement.dir = "rtl", true)`);
  await shot(app, "telegram-1-setup-rtl", tag, { finger, ...SETUP("Telegram") });
  const rtl = await bar();
  if (rtl.scale !== "-1 1" || rtl.runs !== "u-setup-run") missed.push(`telegram-1-setup-rtl-${tag}: its track ${J(rtl)}`);
  await app.run(`(document.documentElement.removeAttribute("dir"), true)`);
  await coarse(app, finger, [{ name: "prefers-reduced-motion", value: "reduce" }]);
  await shot(app, "telegram-1-setup-still", tag, { finger, ...SETUP("Telegram") });
  const still = await bar();
  if (still.runs !== "none" || still.soft !== "0.4" || !still.whole) missed.push(`telegram-1-setup-still-${tag}: its track ${J(still)}`);
  await coarse(app, finger);
}

async function telegram(app, node, tag, finger) {
  const sizes = {};
  const size = async (name) => (sizes[name] = await app.run(`Math.round((document.querySelector('.u-sheet .u-sheet-in') ?? document.querySelector('.u-sheet-in')).offsetHeight)`));
  const held = () => app.run(`(__held.add("integration.install"), __heldSent = 0, true)`);
  node.scenario({ qr: ["approve"], ttl: 30 });
  await telegramSheet(app, openSheet, { node: node.id });
  await pressIn(app, /^QR code$/);
  await held();
  await pressIn(app, /^Show a QR code$/);
  await until(() => app.run("__heldSent > 0"));
  // Under the 650ms: taken with no wait of its own.
  await app.shot(join(out, `telegram-0-quick-${tag}.png`));
  taken++;
  await size("quick");
  await until(() => app.run(`!!document.querySelector('.u-setup')`), 5000);
  await shot(app, "telegram-1-setup", tag, { finger, ...SETUP("Telegram") });
  await size("setup");
  if (tag.startsWith("tablet")) await otherWays(app, tag, finger);
  await app.run(`(globalThis.__held.add("integration.owner_step_start"), true)`);
  await app.run(`(() => { const keep = [...__held].filter((n) => n !== "integration.install"); __release(); keep.forEach((n) => __held.add(n)); return true; })()`);
  await until(() => app.run(`!document.querySelector('.u-setup')`), 5000);
  await shot(app, "telegram-2-getting", tag, { finger, must: ["Getting a code…", "Scan with Telegram on"], never: ["Setting up"] });
  await size("getting");
  await app.run("(__release(), true)");
  await until(() => app.run(`!!document.querySelector('.um-int-qr svg')`), 60_000);
  await shot(app, "telegram-3-qr", tag, { finger, must: ["Scan with Telegram on", "New code in"], never: ["Setting up", "Getting a code"] });
  await size("qr");
  notes.push(`telegram sheet ${tag}: ${J(sizes)}`);
  if (new Set(Object.values(sizes)).size !== 1) missed.push(`telegram sheet ${tag}: it changes size, ${J(sizes)}`);
  await pressIn(app, /^Stop waiting$/);
  await closeSheet(app);
  await telegramSheet(app, openSheet, { node: node.id });
  await pressIn(app, /^Phone & code$/);
  await type(app, "Phone number", PHONE);
  await held();
  await pressIn(app, /^Send code$/);
  await until(() => app.run(`!!document.querySelector('.u-setup')`), 5000);
  await shot(app, "telegram-4-number", tag, { finger, ...SETUP("Telegram") });
  await app.run("(__release(), true)");
  await pressIn(app, /^Stop waiting$/);
  await closeSheet(app);
  node.scenario({ phone: "15555550100", code: CODE, qr: ["approve"], ttl: 30 });
  for (const [name, way, begin, waits] of [["telegram-5-late", /^QR code$/, /^Show a QR code$/, "Getting a code…"], ["telegram-6-late-number", /^Phone & code$/, /^Send code$/, "Asking for a code…"]]) {
    await telegramSheet(app, openSheet, { node: node.id });
    await pressIn(app, way);
    const number = name.endsWith("number");
    const sent = node.codesAsked();
    if (number) await type(app, "Phone number", PHONE);
    if (number) node.holdCode(true);
    await app.run(`(globalThis.__long = 1500, ${number ? "" : `__held.add("integration.owner_step_start"), `}true)`);
    await pressIn(app, begin);
    if (number && !(await until(() => node.codesAsked() > sent, 30_000))) missed.push(`${name}-${tag}: the number never reached Telegram`);
    await until(() => app.run(`!!document.querySelector('.u-sheet .um-int-tg .u-note')`), 30_000);
    await shot(app, name, tag, { finger, must: ["Live studio may be slow to reach Telegram.", waits, "Stop waiting"], never: ["Setting up", "own screen", "Still getting", "Send code", "Show a QR code"] });
    // All of the note is in the sheet's view, and none of it under the foot.
    const seen = await app.run(`(() => { const n = document.querySelector('.u-sheet .um-int-tg .u-note'), b = n?.closest('.u-sheet-b'); if (!b) return null; const r = n.getBoundingClientRect(), v = b.getBoundingClientRect(); return { inView: r.top >= v.top - 0.5 && r.bottom <= v.bottom + 0.5, under: Math.round(v.bottom - r.bottom) }; })()`);
    if (!seen?.inView) missed.push(`${name}-${tag}: the note is out of view ${J(seen)}`);
    node.holdCode(false);
    await app.run("(globalThis.__long = 0, __release(), true)");
    await pressIn(app, /^Stop waiting$/);
    await closeSheet(app);
  }
}

/** The hub's dictation status as this says it, and a machine updating a harness. */
const patch = (app, how) =>
  app.run(`(() => {
    const p = __pill.the();
    const how = globalThis.__how = ${J(how)};
    if (globalThis.__patched) return true;
    globalThis.__patched = true;
    const status = p.dictationStatus.bind(p);
    p.dictationStatus = async () => {
      const r = await status();
      const s = JSON.parse(JSON.stringify(r.status ?? r));
      const { runner = 0 } = globalThis.__how;
      s.catalog = s.catalog.map((m, i) => (i === 0 ? { ...m, state: 'installed', runner: 'downloading', received: runner, total_bytes: 100 } : i === 1 ? { ...m, state: 'downloading', runner: 'available', received: 0, total_bytes: 1000 } : i === 2 ? { ...m, state: 'downloading', runner: 'available', received: 420, total_bytes: 1000 } : m));
      return r.status ? { ...r, status: s } : s;
    };
    const read = p.read.bind(p);
    const mac = { node: 'n-mac', name: 'Studio Mac', online: true, installed: true, version: '1.2.0' };
    const box = { node: 'n-box', name: 'Build Box', online: true, installed: true, version: '1.2.0' };
    p.read = (name, args, ...rest) => name !== 'harness.versions' ? read(name, args, ...rest) : read(name, args, ...rest).then((r) => {
      const hs = [...(r.harnesses ?? [])];
      if (!hs.some((x) => x.harness === 'codex')) hs.push({ harness: 'codex' });
      return { ...r, harnesses: hs.map((x) => (x.harness === 'codex' ? { ...x, nodes: [mac, box] } : x)) };
    });
    p.harnessUpdates = async (harness) => ({ harness, nodes: [{ node: 'n-mac', state: 'updating', installed_version: '1.2.0', latest_version: '1.3.0' }, { node: 'n-box', state: 'updating', installed_version: '1.2.0', latest_version: '1.3.0', wait_reason: 'Waiting for 2 running threads' }] });
    return true;
  })()`);
const goTo = async (app, hash, ready) => {
  await app.run(`(location.hash = ${J(hash)}, true)`);
  await app.until(ready, 20_000).catch((e) => missed.push(`${hash}: ${String(e.message ?? e).slice(0, 200)}`));
};

async function settings(app, tag, finger) {
  const page = { scope: ".us-page", finger };
  await patch(app, { runner: 0 });
  await goTo(app, "#/settings/voice/transcription", `document.querySelectorAll('.us-page .u-setup-in').length >= 2`);
  await shot(app, "dictation-list", tag, { ...page, must: ["Setting up runner", "Downloading", "May take a few minutes", "42%", "Cancel"], never: [" 0%"] });
  const id = await app.run(`__pill.the().dictationStatus().then((r) => (r.status ?? r).catalog[0].id)`);
  await goTo(app, `#/settings/voice/transcription/${id}`, `!!document.querySelector('.us-page .u-setup-in')`);
  await shot(app, "dictation-page", tag, { ...page, must: ["Runner", "Setting up", "May take a few minutes", "Cancel"], never: ["0%"] });
  await patch(app, { runner: 42 });
  await app.until(`document.querySelector('.us-page .u-setup-in')?.textContent.includes('42%')`, 10_000).catch(() => {});
  await shot(app, "dictation-percent", tag, { ...page, must: ["Setting up", "42%", "Cancel"], never: ["few minutes"] });
  await goTo(app, "#/settings/models/codex", `document.querySelectorAll('.us-page .hx-ver .u-setup-in').length === 2`);
  await app.run(`(document.querySelector('.us-page .hx-ver')?.scrollIntoView({ block: 'center' }), true)`);
  await shot(app, "harness-updating", tag, { ...page, must: ["Updating", "May take a few minutes", "Waiting for 2 running threads", "Cancel"] });
  await goTo(app, "#/settings/models", `!!document.querySelector('.us-page .u-set-install')`);
  await app.run(`(__unsent.add("harness.add"), document.querySelector('.us-page .u-set-install').scrollIntoView({ block: 'center' }), document.querySelector('.us-page .u-set-install .u-btn').click(), true)`);
  await app.until(`!!document.querySelector('.us-page .u-set-install .u-setup-in')`, 5000).catch(() => {});
  await shot(app, "harness-install", tag, { ...page, must: ["Setting up"] });
  await app.run("(__release(), true)");
}

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));
const MODES = ["ink", "paper"].filter((m) => !process.env.SHOTS_MODES || process.env.SHOTS_MODES.split(",").includes(m));
const coarse = async (app, finger, more = []) => {
  if (!finger) return;
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  // A phone or a tablet draws no bar beside the page; the test browser would draw a desktop's.
  await app.send("Emulation.setScrollbarsHidden", { hidden: true });
  await app.send("Emulation.setEmulatedMedia", { features: ["hover", "any-hover"].map((name) => ({ name, value: "none" })).concat(["pointer", "any-pointer"].map((name) => ({ name, value: "coarse" })), more) });
};
/** The longest form of its own: two fields and two secrets, with the wait under them. */
const LONG = { id: "contabo", press: /^Test and connect$/, name: "Contabo" };
const said = (e) => String(e?.message ?? e).slice(0, 300);

for (const [view, width, height, finger] of VIEWS) {
  offerInAppLogin();
  const live = await openApp({ width, height, plugins: true });
  let node;
  try {
    await coarse(live, finger);
    for (const source of [HOLD, SHORT]) await live.send("Page.addScriptToEvaluateOnNewDocument", { source });
    node = await telegramNode(live);
    for (const mode of MODES) {
      const tag = `${view}-${mode === "ink" ? "dark" : "light"}`;
      await load(live, mode);
      await telegram(live, node, tag, finger).catch((e) => missed.push(`telegram ${tag}: ${said(e)}`));
      await load(live, mode);
      await settings(live, tag, finger).catch((e) => missed.push(`settings ${tag}: ${said(e)}`));
    }
  } catch (e) {
    missed.push(`${view}: ${said(e)}`);
  } finally {
    await node?.stop();
    await live.close();
  }
  offerInAppLogin(false);
  const app = await openApp({ width, height, plugins: true });
  let mini;
  try {
    await coarse(app, finger);
    const studio = await standIn(app);
    for (const mode of MODES) {
      const tag = `${view}-${mode === "ink" ? "dark" : "light"}`;
      await load(app, mode);
      await load(app, mode);
      for (const k of [...KINDS.filter((k) => ["github", "wacli", "helm", "resend", "uber", "your-browser"].includes(k.id)), LONG]) {
        // Paired, or signed in, at the machine's own screen: never from a phone, which offers neither press.
        if (["your-browser", "uber"].includes(k.id) && view === "phone") continue;
        try {
          unseed(app.hub, k.id);
          await openKind(app, k, studio.id);
          await app.run(`(globalThis.__wbHold = { "integration.install": 60000 }, true)`);
          await press(app, k.press);
          await until(() => app.run(`!!document.querySelector('.u-setup')`), 10_000);
          await shot(app, `${k.id}-setup`, tag, { finger, ...SETUP(k.name) });
        } catch (e) {
          missed.push(`${k.id} ${tag}: ${said(e)}`);
        }
        await closeSheet(app);
      }
    }
    if (view !== "phone") {
      mini = await liveNode(app, { name: "Mac mini" });
      const k = KINDS.find((k) => k.id === "uber");
      const held = () => app.run(`document.querySelector('.u-sheet .um-int-setup-on [data-k="on"] select')?.disabled ?? null`);
      const chevron = () => app.run(`!!document.querySelector('.u-sheet .um-int-setup-on [data-k="on"] .sel .ic')`);
      for (const mode of MODES) {
        const tag = `${view}-${mode === "ink" ? "dark" : "light"}`;
        await load(app, mode);
        unseed(app.hub, k.id);
        await openKind(app, k, studio.id);
        await shot(app, "uber-free", tag, { finger, must: ["Runs on", "Add Web Browser"], never: ["Setting up"] });
        if ((await held()) !== false || !(await chevron())) missed.push(`uber-free-${tag}: Runs on cannot be changed`);
        await app.run(`(globalThis.__wbHold = { "integration.install": 60000 }, true)`);
        await press(app, k.press);
        await until(() => app.run(`!!document.querySelector('.u-setup')`), 10_000);
        await shot(app, "uber-held", tag, { finger, ...SETUP(k.name) });
        if ((await held()) !== true || (await chevron())) missed.push(`uber-held-${tag}: Runs on can be changed`);
        await closeSheet(app);
      }
    }
  } catch (e) {
    missed.push(`${view}: ${said(e)}`);
  } finally {
    await mini?.stop();
    await app.close();
  }
}
writeFileSync(join(out, "notes.txt"), `${notes.join("\n")}\n\n${missed.length ? `not as asked:\n  ${missed.join("\n  ")}` : "every picture as asked"}\n`);
console.log(notes.join("\n"));
console.log(`shots: ${taken} taken in ${out}${missed.length ? `\nnot as asked:\n  ${missed.join("\n  ")}` : ""}`);
process.exit(missed.length ? 1 : 0);
