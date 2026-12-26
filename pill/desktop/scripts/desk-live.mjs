// The real desktop app, driven through WebKit's own remote inspector, against a second real hub over a real relay:
// connecting to it, coming back, and what must hold on the way (`pill/desktop/src/workspace.rs`). `desk-live.sh` builds
// what this needs and runs it: `node desk-live.mjs <pill-desktop> <its data folder> <folder for pictures and logs>`.
import { execFileSync, spawn } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, openSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "../../client/app/test/browser.mjs";

const [APP, D, OUT] = process.argv.slice(2);
const BIN = resolve(dirname(fileURLToPath(import.meta.url)), "../../target/release");
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const INSPECT = "127.0.0.1:9333";
let bad = 0;
const check = (what, ok, more = "") => (ok || bad++, console.log(`${ok ? "ok  " : "FAIL"} ${what}${more === "" ? "" : `: ${typeof more === "string" ? more : J(more)}`}`));
const sh = (c) => { try { return execFileSync("sh", ["-c", c], { stdio: ["ignore", "pipe", "ignore"] }).toString().trim(); } catch { return ""; } };
const until = async (what, f, ms = 60_000) => {
  for (const end = Date.now() + ms; Date.now() < end; await wait(150)) {
    const got = await Promise.resolve().then(f).catch(() => null);
    if (got) return got;
  }
  check(`in time: ${what}`, false);
  throw new Error(`not in time: ${what}`);
};
const shot = (n) => sh(`import -window root ${OUT}/${n}.png`);

/** Runs `js` in the app's page: its value, or null where there is no page to ask. */
async function run(js) {
  const list = await fetch(`http://${INSPECT}/`).then((r) => r.text());
  const paths = [...list.matchAll(/\/socket\/\d+\/\d+\/\w+/g)].map((m) => m[0]);
  for (const path of [...new Set(paths)].reverse()) {
    const got = await new Promise((done) => {
      const ws = new WebSocket(`ws://${INSPECT}${path}`);
      const end = (v) => (clearTimeout(timer), done(v), ws.close());
      const timer = setTimeout(() => end(undefined), 4000);
      const ask = { id: 1, method: "Runtime.evaluate", params: { expression: `(() => { try { return JSON.stringify({ v: (${js}) ?? null }) } catch (e) { return JSON.stringify({ e: String(e) }) } })()`, returnByValue: true } };
      ws.onerror = () => end(undefined);
      ws.onmessage = (m) => {
        const got = JSON.parse(m.data);
        if (got.method === "Target.targetCreated" && got.params.targetInfo.type === "page" && !got.params.targetInfo.isProvisional) ws.send(J({ id: 9, method: "Target.sendMessageToTarget", params: { targetId: got.params.targetInfo.targetId, message: J(ask) } }));
        const inner = got.method === "Target.dispatchMessageFromTarget" ? JSON.parse(got.params.message) : got;
        if (inner.id === 1 && inner.result) end(inner.result.result?.value);
      };
    });
    if (typeof got === "string") {
      const { v, e } = JSON.parse(got);
      if (e) throw new Error(e);
      return v;
    }
  }
  return null;
}
const H = `document.querySelector('.ofl #onb-h')?.textContent`;
const btn = (w, root = ".ofl") => `[...document.querySelectorAll(${J(`${root} button`)})].find((b) => b.textContent.trim() === ${J(w)})`;
const press = (w, root) => run(`(${btn(w, root)}.click(), true)`);
const APPUP = `!!document.querySelector('.app.r27 .col') && !document.querySelector('.isg')`;
const saved = () => { try { return JSON.parse(readFileSync(`${D}/workspace-mode.json`, "utf8")); } catch { return null; } };
const port = (f) => { try { return readFileSync(`${D}/${f}`, "utf8").trim(); } catch { return ""; } };
const procs = () => ({ hub: Number(sh(`pgrep -fc '^${resolve(APP, "..")}/pill-hub'`) || 0), dog: Number(sh(`pgrep -fc '^${resolve(APP, "..")}/pill-watchdog'`) || 0) });
const wins = () => sh(`xdotool search --onlyvisible --name '^Pill'`).split("\n").filter(Boolean);
const geo = (w) => sh(`xdotool getwindowgeometry ${w} | tr '\\n' ' '`).replace(/^Window \d+\s*/, "");
const healthy = async (p) => (await fetch(`http://127.0.0.1:${p}/healthz`).catch(() => null))?.status ?? 0;

/** How long no window of Pill's is on the screen, each time, sampled about every 20 ms. */
const watch = spawn("sh", ["-c", `while :; do n=$(xdotool search --onlyvisible --name '^Pill' 2>/dev/null | wc -l); echo "$(date +%s%3N) $n"; sleep 0.01; done > ${OUT}/windows.log`]);
const gaps = (from, to) => {
  const rows = readFileSync(`${OUT}/windows.log`, "utf8").trim().split("\n").map((l) => l.split(" ").map(Number)).filter(([t]) => t >= from && t <= to);
  let start = 0, most = 0;
  for (const [t, n] of rows) if (!n) start ||= t; else (start && (most = Math.max(most, t - start)), start = 0);
  return `${most} ms`;
};
let app = null;
const log = openSync(`${OUT}/app.log`, "a");
const open = (env = {}) => { app = spawn(APP, [], { stdio: ["ignore", log, log], env: { ...process.env, ...env, WEBKIT_INSPECTOR_HTTP_SERVER: INSPECT } }); app.gone = new Promise((r) => app.on("exit", (c, s) => r(`${c ?? s}`))); };
const quit = async () => { app.kill("SIGTERM"); const how = await Promise.race([app.gone, wait(40_000).then(() => "still running")]); await wait(800); return how; };

// The other device.
const relayPort = await new Promise((r) => { const s = createServer().listen(0, "127.0.0.1", () => { const { port } = s.address(); s.close(() => r(port)); }); });
const clean = Object.fromEntries(Object.entries(process.env).filter(([k]) => !k.startsWith("PILL_")));
const relay = spawn(`${BIN}/pill-link`, [], { env: { ...clean, PILL_LINK_LISTEN: `127.0.0.1:${relayPort}`, RUST_LOG: "warn" }, stdio: "ignore" });
const stop = new AbortController();
const there = await openApp({ bare: true, signal: stop.signal });
const hub = (...a) => JSON.parse(execFileSync(`${BIN}/pill-hub`, [...a, "--data", there.hub], { maxBuffer: 1 << 26 }).toString());
const rows = (kind) => hub("get", "rows", J({ kind })).result.map((r) => r.row);
const cmd = (name, args = {}) => hub("cmd", name, J(args));
const live = () => rows("device").filter((d) => !d.revoked);
cmd("workspace.set_connection", { relay_url: `http://127.0.0.1:${relayPort}`, relay: true });
await until("the other hub on the relay", async () => (await fetch(`http://127.0.0.1:${relayPort}/healthz`).then((r) => r.json())).hubs === 1);

const keyring = (signal) => sh(`pkill -${signal} -f '^gnome-keyring-daemon'`);
const CHOICE = `document.querySelector('[data-choosing]')?.dataset.choosing`;

/**
 * Pastes a link of the other device's and is approved there. `asks`: something here stops, and it is asked about. `leaves`:
 * the key store does not answer for a while, and the screen is left as it is waited for.
 */
async function connect(name, { asks = false, leaves = false } = {}) {
  await until("the field", () => run(`!!document.querySelector('.ofl-link input')`));
  await run(`(() => { const i = document.querySelector('.ofl-link input'); i.value = ${J(cmd("device.pair_link", { via: "relay" }).result.output.url)}; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
  await wait(300);
  await press("Connect");
  if (asks) {
    await until("Dialog A", () => run(`!!document.querySelector('.u-confirm')`));
    await wait(600);
    shot(`${name}-dialog`);
    await press("Connect", ".u-confirm");
  }
  await until("the relay's question", () => run(`${H} === 'Check this link'`));
  if (!asks) check("nothing here to stop: nothing asked", true);
  await wait(800);
  await press("Connect");
  await until("waiting", () => run(`${H} === 'Approve it on your other device' && /^Expires in \\d:\\d\\d$/.test(document.querySelector('.ofl-left')?.textContent)`));
  await wait(1200);
  shot(`${name}-waiting`);
  const w = await until("the request there", () => rows("workspace")[0].pairing_requests?.findLast((r) => r.state === "waiting"));
  if (leaves) keyring("STOP");
  try {
    cmd("device.approve_pairing", { request: w.id });
    if (!leaves) return;
    await until("Connected", () => run(`${H} === 'Connected'`));
    check("the bar takes no press once it is approved, and has no Back", await run(`document.querySelector('.ofl-bar').inert === true && !document.querySelector('.ofl-bar [aria-label=Back]')`));
    // Past the landing and its hold: the shell has been asked, and waits on the key store.
    await wait(3500);
    check("nothing has changed while the key store does not answer", saved()?.mode !== "connected", saved()?.mode);
    await run(`(location.hash = '#/onboarding', true)`);
    await until("the first screen", () => run(`!!document.querySelector('.ofl-cp')`));
    shot(`${name}-left`);
  } finally {
    if (leaves) keyring("CONT");
  }
}
/** Choose again on the screen it stands on, through its question. */
async function chooseAgain(name, root) {
  await press("Choose again", root);
  await until("Dialog B, from Choose again", () => run(`!!document.querySelector('.u-confirm')`));
  await wait(600);
  shot(name);
  check("Choose again asks first, and has let go of nothing", saved()?.mode === "connected");
  await press("Disconnect", ".u-confirm");
  await until("choosing, after Choose again", () => run(`${CHOICE} === 'welcome'`), 60_000);
  check("nothing of the other device is kept on the page", await run(`localStorage.getItem('pill.hub') === null`));
}

// The first launch of an update, its hub on the watchdog's probation the whole time: one the watchdog cannot read, so it
// is never ended. The version before stands beside it, and says so if it is ever started.
const image = join(dirname(D), "Pill.AppImage");
const before = join(dirname(D), ".Pill.AppImage.pill-old");
const putBack = join(dirname(D), "put-back");
const pending = join(D, "hub", "upgrade", "pending.json");
mkdirSync(dirname(pending), { recursive: true });
writeFileSync(pending, "{}");
for (const file of [image, before]) (writeFileSync(file, `#!/bin/sh\ntouch '${putBack}'\n`), chmodSync(file, 0o755));

try {
  open({ APPIMAGE: image, APPDIR: dirname(APP) });
  await until("this computer's hub", async () => (await healthy(port("port"))) === 200, 120_000);
  await until("Welcome", () => run(`!!document.querySelector('.ofl-have')`), 90_000);
  await wait(3500);
  shot("1-local");
  const own = port("port");
  const at0 = await run("location.origin");
  check("local first: the app is on its own hub", at0 === `http://127.0.0.1:${own}`, at0);
  check("no page server and nothing saved while local", !port("page-port") && (!saved() || saved().mode === "local"), saved() ?? "no file");
  check("one hub, one watchdog", procs().hub === 1 && procs().dog === 1, procs());
  await run(`(localStorage.setItem('probe', 'mine'), true)`);
  let [w] = wins();
  sh(`xdotool windowsize ${w} 1100 780; xdotool windowmove ${w} 90 60`);
  await wait(1500);
  const was = geo(w);

  await run(`(document.querySelector('.ofl-have').click(), true)`);
  const t_connect = Date.now();
  check("on probation: the version before is still there", existsSync(before) && existsSync(pending));
  await connect("2-connect");
  await until("the app on the other device's Pill", () => run(`location.origin !== ${J(at0)} && ${APPUP}`), 90_000);
  await wait(3000);
  check("no window, on the way (connect)", true, gaps(t_connect, Date.now()));
  shot("3-connected");
  const at1 = await run("location.origin");
  check("connected: on the page server", at1 === `http://127.0.0.1:${port("page-port")}` && port("page-port") !== own, at1);
  check("one window, where it was", wins().length === 1 && geo(wins()[0]) === was, { was, now: wins().map(geo) });
  await until("this computer's hub is off", async () => procs().hub === 0 && procs().dog === 0 && (await healthy(own)) === 0, 40_000);
  check("this computer's hub and watchdog are off", true, procs());
  check("the app still runs after the swap", app.exitCode === null);
  const s1 = saved();
  check("saved: connected, and no token in the file", s1?.mode === "connected" && !/token/i.test(readFileSync(`${D}/workspace-mode.json`, "utf8")), { mode: s1?.mode, local: s1?.local, keys: Object.keys(s1?.entry ?? {}) });
  check("the token is in the key store, not in a file", sh(`secret-tool search --all service pill-desktop-connected-token 2>/dev/null | grep -c '^secret'`) === "1" && !existsSync(`${D}/connected-token`));
  check("the page holds no token", await run(`!('token' in JSON.parse(localStorage.getItem('pill.hub') ?? '{}'))`));
  const dev = s1.entry.device;
  check("this device is listed there", live().some((d) => d.id === dev));
  await until("the update settled by its page", () => !existsSync(before), 30_000).catch(() => {});
  check("connecting during an update's probation keeps the new version", app.exitCode === null && !existsSync(before) && !existsSync(putBack), { runs: app.exitCode === null, "old one left": existsSync(before), "put back": existsSync(putBack) });
  await run(`(window.__PILL_DESKTOP__.workspace.rename('Studio Mac'), true)`);
  await until("the other computer's name kept", () => saved()?.name === "Studio Mac");

  check("quits while connected", true, await quit());
  open();
  await until("connected again after a restart", () => run(`location.origin === ${J(at1)} && ${APPUP}`), 90_000);
  await wait(4000);
  shot("4-connected-restart");
  check("restarted connected: no hub here", procs().hub === 0 && (await healthy(own)) === 0, procs());

  await run(`(location.hash = '#/settings/devices/${dev}', true)`);
  await until("this device's page", () => run(`!!document.querySelector('[data-sign-out-here] button')`), 30_000);
  await run(`(document.querySelector('[data-sign-out-here] button').click(), true)`);
  await until("Dialog B", () => run(`!!document.querySelector('.u-confirm')`));
  await wait(600);
  shot("5-disconnect-dialog");
  const t_disconnect = Date.now();
  await press("Disconnect", ".u-confirm");
  await until("choosing again", () => run(`${CHOICE} === 'welcome'`), 60_000);
  await wait(3500);
  check("no window, on the way (disconnect)", true, gaps(t_disconnect, Date.now()));
  shot("6-choosing");
  check("revoked there", !live().some((d) => d.id === dev));
  check("saved: choosing, nothing of the other device", saved()?.mode === "choosing" && !saved().entry, saved());
  check("its token is out of the key store", (sh(`secret-tool search --all service pill-desktop-connected-token 2>/dev/null | grep -c '^secret'`) || "0") === "0");
  check("this computer's hub did not start", procs().hub === 0, procs());
  check("one window", wins().length === 1);
  check("nothing kept on the page", await run(`localStorage.getItem('pill.hub') === null`));

  await quit();
  open();
  await until("choosing after a restart", () => run(`${CHOICE} === 'welcome'`), 60_000);
  check("quit while choosing: opens choosing, no hub", procs().hub === 0, procs());
  await press("Connect to another device");
  await connect("7", { leaves: true });
  await until("connected from choosing", () => run(`${APPUP} && !document.querySelector('[data-choosing]')`), 90_000);
  await wait(2000);
  shot("7-connected-from-choosing");
  check("connected from choosing", saved()?.mode === "connected" && procs().hub === 0, procs());
  const dev2 = saved().entry.device;
  check("left while it was being kept: it holds, and was never signed out there", live().some((d) => d.id === dev2));
  await run(`(location.hash = '#/settings/devices/${dev2}', true)`);
  await until("its page again", () => run(`!!document.querySelector('[data-sign-out-here] button')`), 30_000);
  await run(`(document.querySelector('[data-sign-out-here] button').click(), true)`);
  await until("Dialog B again", () => run(`!!document.querySelector('.u-confirm')`));
  await wait(600);
  await press("Disconnect", ".u-confirm");
  await until("choosing once more", () => run(`${CHOICE} === 'welcome'`), 60_000);

  await wait(700);
  const t_back = Date.now();
  await run(`(document.querySelector('.ofl-acts .pri').click(), true)`);
  await wait(300);
  shot("8-starting");
  await until("back on this computer's Pill", () => run(`location.origin === ${J(at0)} && !!document.querySelector('.app.r27')`), 120_000);
  await wait(4000);
  check("no window, on the way (back)", true, gaps(t_back, Date.now()));
  shot("9-local-again");
  check("this computer's hub is back at its own address", (await healthy(own)) === 200 && procs().hub === 1, procs());
  check("its page kept what it had", (await run(`localStorage.getItem('probe')`)) === "mine");
  check("saved: local", !saved() || saved().mode === "local", saved() ?? "no file");
  check("one window", wins().length === 1);
  // In use now: the question, and the way back by name.
  execFileSync(`${BIN}/pill-hub`, ["cmd", "project.create", J({ name: "Harbour" }), "--data", `${D}/hub`]);
  await run(`(location.hash = '#/onboarding/join', true)`);
  await wait(2500);
  await connect("10", { asks: true });
  await until("connected, with a Pill in use here", () => run(`location.origin !== ${J(at0)} && ${APPUP}`), 90_000);
  await until("its hub off", async () => procs().hub === 0, 40_000);
  const used = saved();
  check("saved: the Pill here is in use", used?.mode === "connected" && used.local === "used", { mode: used?.mode, local: used?.local, name: used?.name });
  await run(`(location.hash = '#/settings/general', true)`);
  await until("Connected to", () => run(`!!document.querySelector('[data-connected-to]')`), 30_000);
  await run(`(document.querySelector('[data-connected-to]').scrollIntoView({ block: 'center' }), true)`);
  await wait(800);
  shot("11-connected-to");
  cmd("device.revoke", { device: used.entry.device });
  await wait(6000);
  shot("12-signed-out-there");
  await run(`(location.hash = '#/settings/devices', true)`);
  await wait(1500);
  await run(`window.__PILL_DESKTOP__.workspace.disconnect(), true`);
  await until("choosing", () => run(`${CHOICE} === 'welcome'`), 60_000);
  await wait(3500);
  shot("13-choosing-used");
  const words = await run(`document.querySelector('.ofl-acts .pri').textContent.trim()`);
  check("the way back is by name", /^Use this (computer|PC|Mac)$/.test(words), words);
  await run(`(document.querySelector('.ofl-acts .pri').click(), true)`);
  await until("this computer's Pill once more", () => run(`location.origin === ${J(at0)} && !!document.querySelector('.app.r27')`), 120_000);
  check("its project is still there", JSON.parse(execFileSync(`${BIN}/pill-hub`, ["get", "rows", J({ kind: "project" }), "--data", `${D}/hub`]).toString()).result.some((r) => r.row.name === "Harbour"));
  check("quits", true, await quit());
  check("nothing left running", procs().hub === 0, procs());

  writeFileSync(`${D}/workspace-mode.json`, "{");
  open();
  await until("an unreadable file: choosing", () => run(`!!document.querySelector('[data-choosing]')`), 60_000);
  await wait(2500);
  shot("14-unreadable");
  check("an unreadable file: asks, and starts nothing", procs().hub === 0, procs());
  await quit();
  writeFileSync(`${D}/workspace-mode.json`, J({ v: 1, mode: "connected", local: "used", name: "Studio Mac", entry: s1.entry }));
  open();
  await until("a sign-in that is gone: locked", () => run(`${CHOICE} === 'locked'`), 60_000);
  await wait(2500);
  shot("15-locked");
  check("a sign-in that is gone: said, and the pairing kept", saved()?.mode === "connected" && procs().hub === 0);
  await chooseAgain("16-locked-choose-again");
  await quit();

  // What the other device says of itself, with the shell's own placeholders in it: the way back is still there.
  const hostile = { url: "wss://127.0.0.1:9/__PILL_DEVICE_TOKEN__/__PILL_THEME__/__PILL_HUB_ENTRY__", device: "dev_1" };
  writeFileSync(`${D}/workspace-mode.json`, J({ v: 1, mode: "connected", local: "used", name: "__PILL_WORKSPACE__", entry: hostile }));
  open();
  await until("a placeholder in the address: the page", () => run(`${CHOICE} === 'locked'`), 60_000);
  check("a placeholder in the address is an address", (await run(`window.__PILL_DESKTOP__.workspace.entry.url`)) === hostile.url);
  await chooseAgain("17-placeholder-choose-again");
  await quit();
} catch (e) {
  bad++;
  console.log(`STOPPED ${e.message}`);
  shot("stopped");
  console.log("page:", await run(`location.href + ' | ' + document.body.innerText.slice(0, 400)`).catch((x) => String(x)));
  console.log("saved:", J(saved() && { ...saved(), entry: !!saved().entry }), procs());
}
watch.kill("SIGKILL");
app?.kill("SIGKILL");
relay.kill("SIGKILL");
stop.abort();
await there.close().catch(() => {});
console.log(bad ? `${bad} FAILED` : "ALL OK");
process.exit(bad ? 1 : 0);
