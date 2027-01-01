// Pictures of the sync in the chrome (waves/active #19262, `header_chrome`), for looking at by eye (the 4-layer UI
// gate's layer 2): one 2px hairline, the calm words in a header, and offline one bar under it, never a strip in the
// column nor a floating pill. Syncing at 34% and offline, put up by hand (`__pill.showSync`), on a phone (390 by 844, a
// finger), a tablet (834 by 1194, a finger) and a desktop (1440 by 900), Dark and Light. Not a test: a screen that
// does not open is still named, and each picture's facts (the hairline, the words, the bar, against the header) are
// written beside it.
//
//   CHROME=… [SET=delta|names] MODE=dark|light DEVICES=phone,tablet,desktop SLICE=0:8 IMG=1 node test/sync-chrome-shots.mjs <folder>
//
// Writes <screen>-<state>-<device>-<mode>.png and manifest.json. IMG=1 also prints each as a 1x JPEG on a line of its
// own (`IMG:<name>.jpg:<sha12>:<base64>`), so it can be carried off a sandbox that is thrown away in its job's output.

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const out = resolve(process.argv[2] ?? "sync-chrome-shots");
const MODES = (process.env.MODE ?? "dark,light").split(",");
const DEVICES = process.env.DEVICES ? new Set(process.env.DEVICES.split(",")) : null;
const IMG = process.env.IMG === "1";
// SLICE=0:8: only those of the shots left after DEVICES (each job's output kept small enough to read back whole).
const SLICE = (process.env.SLICE ?? "0:999").split(":").map(Number);
mkdirSync(out, { recursive: true });

const DESKTOP = { name: "desktop", width: 1440, height: 900, touch: false, mobile: false };
const TABLET = { name: "tablet", width: 834, height: 1194, touch: true, mobile: false };
const PHONE = { name: "phone", width: 390, height: 844, touch: true, mobile: true };

const SYNCING = { phase: "history", initial: false, rows: 3460, totalRows: 10175 };
const OFFLINE = { phase: "offline", initial: false };

/** The screens' headers, read from `HEAD` in `src/shell/InitialSync.tsx` (where the words and the bar are anchored), so
 * the two never drift apart. */
const HEAD = (() => {
  const src = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../src/shell/InitialSync.tsx"), "utf8");
  const m = src.match(/^const HEAD = "([^"]+)";$/m);
  if (!m) throw new Error("no `const HEAD = \"…\";` line in src/shell/InitialSync.tsx");
  return m[1];
})();

/** What the sync shows, measured: the hairlines, the words and bars drawn (each against its header), the old strip and
 * pill, and on the phone's drawer how far its rail sits under the hairline or the offline row (`railGap`, #20332). */
const FACTS = `(() => {
  const shown = (e) => !!e && e.getClientRects().length > 0 && e.checkVisibility({ visibilityProperty: true });
  const box = (e) => { const r = e.getBoundingClientRect(); return [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)]; };
  const head = (e) => e.closest(${J(HEAD)}) ?? e.previousElementSibling;
  const railGap = (() => {
    const rail = document.querySelector(".app.phn.side > .rail");
    if (!shown(rail)) return null;
    const b = [...rail.querySelectorAll('button[aria-current="page"]')].find(shown) ?? [...rail.querySelectorAll(":scope > button")].find(shown);
    const edge = [...document.querySelectorAll(".scr.app > .syb, .scr.app > .sh > .sy-off")].find(shown) ?? document.querySelector(".scr.app > .sh");
    if (!b || !shown(edge)) return null;
    return { gap: Math.round(b.getBoundingClientRect().top - edge.getBoundingClientRect().bottom), under: edge.className };
  })();
  return {
    frame: document.querySelector(".scr.app")?.className,
    bars: [...document.querySelectorAll(".syb")].map(box),
    words: [...document.querySelectorAll(".sy-st")].filter(shown).map((e) => ({ text: e.textContent, box: box(e), head: head(e)?.className, headBox: head(e) && box(head(e)) })),
    off: [...document.querySelectorAll(".sy-off")].filter(shown).map((e) => ({ fixed: e.classList.contains("sy-fix"), box: box(e), head: head(e)?.className, headBox: head(e) && box(head(e)), btn: [...e.querySelectorAll("button")].map(box) })),
    old: document.querySelectorAll(".csy, .syp").length,
    tracks: [...document.querySelectorAll("[role=progressbar], .syb")].filter(shown).length,
    wide: document.documentElement.scrollWidth <= innerWidth,
    foot: document.querySelector(".sft .hm")?.getAttribute("aria-label") ?? null,
    railGap,
  };
})()`;

const manifest = [];
const app = await openApp({ width: 1440, height: 900 });
await app.listen();
try {
  const thread = await app.run(`__pill.the().list({ kind: "thread", limit: 1 })?.[0]`);
  const project = await app.run(`__pill.the().list({ kind: "project", limit: 1 })?.[0] ?? null`);
  // A well hub (the stand-in's machine kept away is revoked): the sidebar's health mark then says the sync itself, so
  // the sidebar-open shots show "Syncing 34%" in it and none in the pane's header.
  for (const n of rows(app.hub, "node").filter((n) => n.name === "Home server" && !n.revoked)) cmd(app.hub, "node.revoke", { node: n.id });
  await app.until(`__pill.the().health()?.well === true`, 30_000).catch(() => console.log("NOTE the hub did not turn well"));
  const show = (p) => app.run(`window.__pill.showSync(${J(p)}).then(() => true)`);
  const reload = async () => {
    await app.send("Page.reload", { ignoreCache: false });
    await sleep(500);
    await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.scr.app')", 30_000);
    await sleep(300);
  };
  const fold = async (off) => {
    for (const mod of [{ metaKey: true }, { ctrlKey: true }]) {
      if ((await app.run(`document.querySelector('.scr.app').classList.contains('sb-off')`)) === off) return null;
      await app.run(`(document.activeElement?.blur?.(), window.dispatchEvent(new KeyboardEvent('keydown', { key: '\\\\', code: 'Backslash', bubbles: true, ...${J(mod)} })), true)`);
      await sleep(400);
    }
    return (await app.run(`document.querySelector('.scr.app').classList.contains('sb-off')`)) === off ? null : "the sidebar did not fold";
  };
  const at = (screen, wait, sidebarOff = false, where = null) => async () => {
    await show(null);
    await app.run(`(document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); true`);
    const f = await fold(sidebarOff);
    await app.run(`__pill.go({ project: ${J(where)}, screen: ${J(screen)} })`);
    await app.until(`[...document.querySelectorAll(${J(wait)})].some((e) => e.checkVisibility())`, 10_000).catch(() => {});
    await sleep(500);
    return f;
  };
  /** Search laid over a screen on the phone, from the dock. */
  const search = (screen) => async () => {
    const f = await at(screen, ".u-dock-b")();
    await app.run(`document.querySelector('.u-dock-b[data-tab=search]')?.click()`);
    await app.until(`!!document.querySelector('.srp .pgh')`, 10_000).catch(() => {});
    await sleep(400);
    return f ?? ((await app.run(`!!document.querySelector('.srp .pgh')`)) ? null : "Search did not open");
  };
  const HOME = { kind: "none" };
  const THREAD = { kind: "thread", id: thread };
  const SHOTS = [
    { screen: "home", device: PHONE, state: SYNCING, open: at(HOME, ".scr.app > .sh") },
    { screen: "home", device: PHONE, state: OFFLINE, open: at(HOME, ".scr.app > .sh") },
    { screen: "thread", device: PHONE, state: SYNCING, open: at(THREAD, ".thh") },
    { screen: "thread", device: PHONE, state: OFFLINE, open: at(THREAD, ".thh") },
    { screen: "inbox", device: PHONE, state: SYNCING, open: at({ kind: "needs" }, ".u-bar") },
    { screen: "inbox", device: PHONE, state: OFFLINE, open: at({ kind: "needs" }, ".u-bar") },
    { screen: "settings", device: PHONE, state: SYNCING, open: at({ kind: "settings-page" }, ".u-bar") },
    { screen: "search-over-home", device: PHONE, state: SYNCING, open: search(HOME) },
    { screen: "search-over-home", device: PHONE, state: OFFLINE, open: search(HOME) },
    { screen: "search-over-inbox", device: PHONE, state: SYNCING, open: search({ kind: "needs" }) },
    { screen: "queue", device: PHONE, state: SYNCING, open: at({ kind: "queue" }, ".pgh") },
    { screen: "queue", device: PHONE, state: OFFLINE, open: at({ kind: "queue" }, ".pgh") },
    { screen: "files", device: PHONE, state: SYNCING, open: at({ kind: "files" }, ".u-bar") },
    { screen: "files", device: PHONE, state: OFFLINE, open: at({ kind: "files" }, ".u-bar") },
    ...(project ? [{ screen: "project-drawer", device: PHONE, state: SYNCING, open: at(HOME, ".scr.app > .sh", false, project) }] : []),
    { screen: "home-sidebar", device: TABLET, state: SYNCING, open: at(HOME, ".col") },
    { screen: "thread", device: TABLET, state: OFFLINE, open: at(THREAD, ".thh") },
    { screen: "home-sidebar", device: DESKTOP, state: SYNCING, open: at(HOME, ".col") },
    { screen: "home-sb-off", device: DESKTOP, state: SYNCING, open: at(HOME, ".thh", true) },
    { screen: "thread-sb-off", device: DESKTOP, state: SYNCING, open: at(THREAD, ".thh", true) },
    { screen: "home-sidebar", device: DESKTOP, state: OFFLINE, open: at(HOME, ".col") },
  ];
  // SET=delta: the surfaces Step 4 wired that the first set did not show (waves/active #19963, #20006), and Search's
  // hairline again.
  // The first of a kind the record lists, once it has come (a list is empty until it is watched).
  const firstOf = (spec) =>
    app.run(`new Promise((done) => { const t = window.__pill.the(); const pick = (ids) => (ids ?? [])[0] ?? null; let off = () => {}; off = t.watchList(${J(spec)}, (ids) => { const id = pick(ids); if (id) { off(); done(id); } }); setTimeout(() => { off(); done(pick(t.list(${J(spec)}))); }, 8000); })`).catch(() => null);
  const outcome = await firstOf({ kind: "outcome" });
  const outcomeProject = outcome ? await app.run(`__pill.the().row("outcome", ${J(outcome)})?.project ?? null`) : null;
  const ask = await firstOf({ kind: "ask" });
  const contact = await firstOf({ kind: "contact" });
  const channel = contact ? "iMessage" : null;
  console.log(`NOTE ids ${J({ project, outcome, outcomeProject, ask, contact, channel })}`);
  const missing = (what) => async () => `no ${what} in this workspace`;
  const SURFACES = [
    ["outcome", outcome ? { kind: "outcome", id: outcome } : null, ".mh, .pgh", outcomeProject, "outcome"],
    ["roles", project ? { kind: "roles" } : null, ".mh, .pgh", project, "project"],
    ["ask", ask ? { kind: "needs", ask } : null, ".akv-nav, .pgh", null, "ask"],
    ["queue", { kind: "queue" }, ".mh, .pgh", null, ""],
    ["inbox", { kind: "needs" }, ".mh, .u-bar", null, ""],
    ["chat", contact && channel ? { kind: "chat", channel, contact } : null, ".ccbar", null, "chat"],
  ];
  const DELTA = [
    ...SURFACES.flatMap(([name, screen, wait, where, what]) =>
      [SYNCING, OFFLINE].map((state) => ({ screen: `${name}-sb-off`, device: DESKTOP, state, open: screen ? at(screen, wait, true, where) : missing(what) })),
    ),
    ...SURFACES.filter(([name]) => name === "roles" || name === "ask").flatMap(([name, screen, wait, where, what]) =>
      [SYNCING, OFFLINE].map((state) => ({ screen: name, device: PHONE, state, open: screen ? at(screen, wait, false, where) : missing(what) })),
    ),
    ...(project ? [{ screen: "project-drawer", device: PHONE, state: OFFLINE, open: at(HOME, ".scr.app > .sh", false, project) }] : []),
    { screen: "search-over-home", device: PHONE, state: SYNCING, open: search(HOME) },
    { screen: "search-over-inbox", device: PHONE, state: SYNCING, open: search({ kind: "needs" }) },
  ];
  // SET=names: a phone's page bars as it syncs, the words beside a name too long for the bar (a routine's) and
  // beside short ones; a tablet's and a desktop's, which keep their own gap. (A View's: view-customize-shots.mjs --part line.)
  const namesSet = async () => {
    const name = "Collect overnight signups by channel, region and plan";
    // Its own target: a workspace's routine turns only in a thread outside every project.
    cmd(app.hub, "thread.create", { title: "Overnight signups", harness: "claude-code" });
    const target = rows(app.hub, "thread").find((r) => r.title === "Overnight signups")?.id;
    cmd(app.hub, "routine.create", { scope: { kind: "workspace" }, name, when: { kind: "manual" }, does: { kind: "turn", text: "Go.", to: { kind: "thread", thread: target } } });
    const routine = rows(app.hub, "routine").find((r) => r.name === name)?.id;
    const shots = [
      ["routine-long", routine ? { kind: "runs", id: routine } : null],
      ["inbox", { kind: "needs" }],
      ["settings", { kind: "settings-page" }],
      ["files", { kind: "files" }],
    ];
    return [PHONE, TABLET, DESKTOP].flatMap((device) =>
      // (A wide frame's sidebar says the sync itself: folded, the bar does.)
      shots.map(([screen, to]) => ({ screen, device, state: SYNCING, open: to ? at(to, ".u-bar, .mh", device !== PHONE) : missing(screen) })),
    );
  };
  const LIST = process.env.SET === "names" ? await namesSet() : process.env.SET === "delta" ? DELTA : SHOTS;

  for (const mode of MODES) {
    let device = null;
    for (const s of LIST.filter((x) => !DEVICES || DEVICES.has(x.device.name)).slice(...SLICE)) {
      if (s.device !== device) {
        device = s.device;
        await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 2, mobile: device.mobile });
        await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
        await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), true)`);
        await reload();
      }
      const state = s.state === OFFLINE ? "offline" : "syncing-34";
      const file = `${s.screen}-${state}-${device.name}-${mode}.png`;
      let missing = null;
      try {
        missing = await s.open();
        await show(s.state);
        await sleep(900);
      } catch (e) {
        missing = `failed: ${String(e?.message ?? e).slice(0, 300)}`;
      }
      const facts = await app.run(FACTS).catch(() => null);
      const g = await app.send("Page.captureScreenshot", { format: "png", clip: { x: 0, y: 0, width: device.width, height: device.height, scale: 1 } });
      const png = Buffer.from(g.data, "base64");
      writeFileSync(join(out, file), png);
      const sha = createHash("sha256").update(png).digest("hex").slice(0, 16);
      manifest.push({ file, sha, missing, facts, said: app.said.splice(0).filter((x) => x.level === "error").slice(-4).map((x) => x.text.slice(0, 200)) });
      console.log(`${missing ? "SHOT (missing)" : "SHOT"} ${file} sha=${sha}${missing ? `: ${missing}` : ""} ${J(facts)}`);
      if (IMG) {
        const j = await app.send("Page.captureScreenshot", { format: "jpeg", quality: Number(process.env.IMGQ ?? 38), clip: { x: 0, y: 0, width: device.width, height: device.height, scale: Number(process.env.IMGSCALE ?? 0.5) } });
        const jpg = Buffer.from(j.data, "base64");
        console.log(`IMG:${file.replace(/\.png$/, ".jpg")}:${createHash("sha256").update(jpg).digest("hex").slice(0, 12)}:${j.data}`);
      }
    }
    await show(null);
    await fold(false);
  }
} finally {
  writeFileSync(join(out, "manifest.json"), J(manifest, null, 1));
  await app.close();
}
const missed = manifest.filter((m) => m.missing);
console.log(`${manifest.length} pictures in ${out}; ${missed.length} with something missing`);
process.exit(0);
