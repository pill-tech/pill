// The app as a person meets it, for the tests: demo/run.mjs (a real hub, a
// stand-in node, a seeded workspace, the built app), and a headless Chrome
// on it, spoken to over its own debugging protocol.

import { execFileSync, spawn } from "node:child_process";
import { createServer } from "node:net";
import { accessSync, constants, readFileSync, statSync, statfsSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { delimiter, dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { evalInSession } from "./eval-in-session.mjs";

export { evalInSession, snippetOf, throwDescribed } from "./eval-in-session.mjs";

const here = dirname(fileURLToPath(import.meta.url));

/**
 * `bare`: nothing seeded. `gate`: the page's own address gives no hub (the sign-in page); only localhost does.
 * `pages`: as `gate`, served as Cloudflare Pages serves app.pill.link (dist/_headers applied, `/pill.json` the SPA's page).
 * `restartable`: `restartHub(appVersion)` starts the hub again serving another app version. `rich`: the rich demo seed (demo/rich.mjs).
 * `remoteCommands`: remote commands seeded once the machines are paired (demo/seed.mjs `remoteCommands`; what it made in `world.remote`).
 * `realistic`: the realistic seed at production density on top of the lean one (demo/realistic.mjs; its thread ids by title in `world.realistic.threads`).
 * `webgl`: software WebGL (SwiftShader) for a headless Chrome with no GPU, for the tests that draw in 3D.
 * `plugins`: the hub installs the built-in channel plugins (pill/plugins), as a shipped hub does; a folder's path
 * instead installs the plugins in that folder.
 * `long`: that many threads with a long history (`world.long`), `entries` entries each at least (demo/run.mjs).
 * `dist`: the built app to serve instead of `dist/` (demo/run.mjs `--dist`), such as a development build.
 * `listen`: keep what the page says (`said`) from before its first load, not only once `listen()` is asked, so an
 * error the app throws as it starts is heard too.
 * `chrome`: more flags for Chrome, such as a fake microphone (`--use-fake-device-for-media-stream`).
 * `apart`: a View's frame in a process of its own (see where Chrome is started). False: in the app's, as Android's web
 * view and a Chrome left to itself have it.
 * `scale`: the screen's pixel ratio, said at launch (`DSF`, 2, unless a test wants another). It is the only way to
 * change it: a `deviceScaleFactor` a test sends over CDP (`Emulation.setDeviceMetricsOverride`) is ignored (`asSent`),
 * so a picture at 1x needs `openApp({ scale: 1 })`. A scale that is not a positive number is the default.
 * `strict`: a CDP `deviceScaleFactor` other than 0 or the launch's throws (`dsfMismatch`) rather than being said once
 * on stderr. Left out, `PILL_DSF_STRICT=1` turns it on (`npm test` sets it; green-main-watch runs strict).
 */
/**
 * `hover`: a page with a mouse that hovers (Blink's hover and pointer settings: hover 2, fine pointer 4), said rather
 * than left to headless Chrome, whose own pointer changed between versions (159: none that hovers; 160: a mouse). A
 * test reads `matchMedia('(any-hover: hover)')` to know it took. A test that needs a finger turns on touch emulation
 * (`Emulation.setTouchEmulationEnabled`) and reads `(any-hover: none)`; one left without either has whatever pointer
 * this Chrome has.
 * `opensFirst`: the Inbox opens the first thing that waits beside its list, as the app does (`BARE_INBOX`).
 * `room`: This Mac's `at_once` raised to at least that many once the demo is seeded (never lowered; `roomOnThisMac`).
 * The lean seed's eight are taken by its own first turns as the demo starts, with more queued behind (demo/seed.mjs):
 * a test that wakes a turn and waits on what it does asks for room, or that turn waits behind the seed's for a slot
 * (`openAppWithRoom` asks for `WAKE_ROOM`). A `bare` demo has no This Mac: `room` there throws.
 * `hubCli`: `hubCall`'s `bin` and `timeoutMs`, for this file's own tests (browser-launch-cleanup.test.mjs).
 */
// A phone's width and under: the app's own phone layout (`(max-width: 600px)` in route.ts, main.tsx and the design
// CSS), drawn as a `mobile` page. The one number for a test to import rather than write its own 600 (openApp and
// layout-lint do; some older tests still write 600 themselves).
export const PHONE_MAX = 600;

/**
 * The app is up in the page: its debug hooks, its first screen, and every later screen's module with the hooks of its own
 * (`__pill.whole`, main.tsx), which come after the first screen is drawn. An older build says nothing of the last.
 */
export const APP_UP = "typeof __pill !== 'undefined' && __pill.whole !== false && !!document.querySelector('.col')";

/** The hub's own CLI, as demo/run.mjs runs it (pill/target/release). */
const HUB_BIN = resolve(here, "../../../target/release/pill-hub");
/** How long one call of the hub's CLI may take (`hubCall`): two of them stay well under a test's own timeout. */
const HUB_CALL_MS = 20_000;

/**
 * What the hub at `hubDir` answers its own CLI, as the member. The call blocks the event loop, so a test's timeout and
 * `signal` cannot cut it off: a hub that does not answer in `timeoutMs` has its CLI killed, and throws (`timedOut`)
 * with the end of what the CLI had said on stderr, if anything.
 * `bin`, `timeoutMs`: a stand-in's, for browser-launch-cleanup.test.mjs.
 */
function hubCall(hubDir, args, { bin = HUB_BIN, timeoutMs = HUB_CALL_MS } = {}) {
  try {
    return JSON.parse(execFileSync(bin, [...args, "--data", hubDir], { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"], maxBuffer: 64 * 1024 * 1024, timeout: timeoutMs, killSignal: "SIGKILL" }));
  } catch (e) {
    if (e.code !== "ETIMEDOUT") throw e;
    const err = String(e.stderr ?? "").trim().slice(-400);
    throw Object.assign(new Error(`the hub did not answer ${args.slice(0, 2).join(" ")} in ${timeoutMs} ms${err && `: ${err}`}`), { timedOut: true });
  }
}

/** Every row of `kind` the hub at `hubDir` (`app.hub`) holds, read through its CLI, bounded (`hubCall`). */
export const rows = (hubDir, kind, cli) => hubCall(hubDir, ["get", "rows", JSON.stringify({ kind })], cli).result.map((r) => r.row);

/** What the hub at `hubDir` (`app.hub`) answers the command `name`, sent as the member through its CLI, bounded (`hubCall`). */
export const cmd = (hubDir, name, args, cli) => hubCall(hubDir, ["cmd", name, JSON.stringify(args)], cli);

/**
 * This Mac's `at_once` (the demo's node, demo/seed.mjs) raised to at least `room` in the hub at `hubDir`, never
 * lowered: through the hub's CLI as the member (`hubCall`, which takes `cli`). No This Mac, or the hub refusing it or
 * not answering, throws with what it said.
 */
export function roomOnThisMac(hubDir, room, cli) {
  const said = (call) => {
    try {
      return call();
    } catch (e) {
      if (e.timedOut) e.message = `room on This Mac: ${e.message}`;
      throw e;
    }
  };
  const mac = said(() => rows(hubDir, "place", cli)).find((p) => p.name === "This Mac");
  if (!mac) throw new Error("room on This Mac: the demo has no This Mac");
  if (Number(mac.at_once ?? 0) >= room) return;
  let out;
  try {
    out = said(() => cmd(hubDir, "place.update", { place: mac.id, at_once: room }, cli));
  } catch (e) {
    if (e.timedOut) throw e;
    throw new Error(`room on This Mac: place.update refused: ${`${e.stdout ?? ""}${e.stderr ?? ""}`.slice(0, 400)}`);
  }
  if (out?.ok === false) throw new Error(`room on This Mac: place.update refused: ${JSON.stringify(out).slice(0, 400)}`);
}

/**
 * A port no one listens on now, as the OS hands one out. Only a hint: another process may take it before the caller
 * binds it (EADDRINUSE). `openApp` no longer uses it: the demo binds `--port 0` itself and says the port it took.
 */
export function freePort() {
  return new Promise((res, rej) => {
    const srv = createServer();
    srv.unref();
    srv.on("error", rej);
    srv.listen(0, "127.0.0.1", () => {
      const { port } = srv.address();
      srv.close(() => res(port));
    });
  });
}

/** The port in the demo's `app: http://127.0.0.1:<port>/` line, in all it has said so far (stdout comes in chunks that may split the line); null until the whole line is there. */
export function parseAppPort(text) {
  const m = String(text ?? "").match(/\bapp: http:\/\/127\.0\.0\.1:(\d+)\//);
  if (!m) return null;
  const port = Number(m[1]);
  return port > 0 && port <= 65535 ? port : null;
}

export const HOVER_FLAGS = ["--blink-settings=primaryHoverType=2,availableHoverTypes=2,primaryPointerType=4,availablePointerTypes=4"];

/**
 * The screen's scale: a 2x screen, said at launch (`--force-device-scale-factor`) rather than over CDP. Chrome applies
 * `Emulation.setDeviceMetricsOverride`'s `deviceScaleFactor` to an out-of-process frame (a sandboxed View under
 * site-per-process) as a zoom of launch scale / override: at 2x over CDP a View's page laid out at half its width
 * (`innerWidth` 512 in a 1024px frame, Chrome for Testing 159), at 1x over a 2x launch at twice it. The launch flag
 * gives the pixels with every frame laid out at its own width. A test that wants another scale opens with
 * `openApp({ scale })`, never a CDP one.
 */
export const DSF = 2;
/** A screen scale as given, or `DSF` for anything that is not a positive number (0, null, NaN). */
export const scaleOf = (scale) => (Number.isFinite(scale) && scale > 0 ? scale : DSF);
export const dsfFlags = (scale = DSF) => [`--force-device-scale-factor=${scaleOf(scale)}`];
export const DSF_FLAGS = dsfFlags();

/**
 * A CDP call's params as sent: a `setDeviceMetricsOverride` leaves the scale unset (0, the launch's), whatever it
 * asked for, so the `deviceScaleFactor` most tests still write brings no zoom back to a sandboxed frame. The pixels
 * are the launch's (`openApp`'s `scale`). And the device's screen is its own window's size, unless the call names
 * another (`screenWidth` / `screenHeight`): headless Chrome otherwise keeps its launch window over its scale as the
 * screen (720×450 for a 1440×900 window at 2x), moved only by a `mobile` one, and the app reads a phone from a finger
 * on a screen with a phone's short side (`phone()`, route.ts), as a real device reports it.
 */
export function asSent(method, params) {
  if (method !== "Emulation.setDeviceMetricsOverride" || !params) return params;
  const screen = params.width > 0 && params.height > 0 && params.screenWidth === undefined && params.screenHeight === undefined;
  if (!params.deviceScaleFactor && !screen) return params;
  return { ...params, ...(params.deviceScaleFactor ? { deviceScaleFactor: 0 } : {}), ...(screen ? { screenWidth: params.width, screenHeight: params.height } : {}) };
}

/**
 * The error a CDP reply's `error` becomes, thrown where `send` was called rather than in the socket's message handler:
 * `origin` is an Error made in `send` before the message went, so the stack is the caller's (its `await`s included),
 * and the message names the method. `cdpMethod`, `code` and `data` are kept for a caller that tells errors apart.
 */
export function cdpError(method, error, origin) {
  const message = `${error?.message ?? "CDP error"} (${method})${error?.data ? `: ${String(error.data).slice(0, 300)}` : ""}`;
  const e = Object.assign(new Error(message), { cdpMethod: method, code: error?.code, data: error?.data });
  const frames = typeof origin?.stack === "string" ? origin.stack.split("\n").slice(1).join("\n") : "";
  if (frames) e.stack = `Error: ${message}\n${frames}`;
  return e;
}

/**
 * What a test looks for is what a person can see: a thread kept out of sight for coming back to (`[data-parked]`,
 * src/thread/parked.ts) is still in the page with the classes it has on screen, so a look through the page made by the
 * test's own expression, as it is evaluated, leaves it out. A selector that names `data-parked`, and a look from inside such
 * a pane, see it. What the expression leaves behind to look later (a frame's sampler, an observer) leaves it out too: its
 * code is of no file, where the app's has an address. Never the app's code after it. (What the app itself looks for is held
 * to the same by test/kept-panes.test.mjs, from its source.)
 */
const SEEN_ONLY = `(() => {
  let on = false;
  globalThis.__seenOnly = () => { on = true; queueMicrotask(() => (on = false)); };
  const away = (e) => !!e.closest("[data-parked]");
  for (const P of [Document.prototype, Element.prototype]) {
    const one = P.querySelector, all = P.querySelectorAll;
    // Asked only once a look found a part out of sight: what called it, the third line of the stack (this, the look, it).
    const mine = () => on || /<anonymous>:\\d+:\\d+\\)?$/.test(new Error().stack.split("\\n")[3] ?? "");
    const free = (at, sel) => String(sel).includes("data-parked") || (at instanceof Element && away(at));
    P.querySelector = function (sel) {
      const e = one.call(this, sel);
      if (!e || !away(e) || free(this, sel) || !mine()) return e;
      return [...all.call(this, sel)].find((x) => !away(x)) ?? null;
    };
    P.querySelectorAll = function (sel) {
      const list = all.call(this, sel);
      if (free(this, sel)) return list;
      const seen = [...list].filter((x) => !away(x));
      return on || (seen.length < list.length && mine()) ? seen : list;
    };
  }
})();`;
const TEST_PAGE = `globalThis.__PILL_TEST__ = true; ${SEEN_ONLY}`;
/**
 * A wide window's Inbox opens the first thing that waits beside its list as it is come to (`asks/inboxVisit.ts`). A test
 * that drives the bare list (its cursor, its ticks, its rows) starts from the list alone: said to the page before it
 * loads. `openApp({ opensFirst: true })` leaves the app as anyone has it (ask-triage-speed-browser.test.mjs).
 */
const BARE_INBOX = "globalThis.__PILL_BARE_INBOX__ = true;";
const seenOnly = (expression) => `globalThis.__seenOnly?.();${expression}`;

/** How long `openApp`'s `run` (and a `page`'s) waits on a promise when the caller gave neither `timeoutMs` nor `signal`. */
export const RUN_TIMEOUT_MS = 60_000;
/**
 * `run`'s options for evalInSession: the caller's, with a default deadline unless a `signal` already bounds the wait.
 * Longer than `stallMs`, where `openApp` was given one, by what looking into a stall takes (`stallSeen`): a call the
 * page never answers is then told of as the stall it is.
 */
export const deadlined = (opts, stallMs = 0) => ({ ...opts, timeoutMs: opts?.timeoutMs ?? (opts?.signal ? undefined : Math.max(RUN_TIMEOUT_MS, stallMs + 15_000)) });

/**
 * What the page said of an uncaught exception, kept in `said` (`{ level: "error", text }`), and taken back out when
 * Chrome revokes it (`Runtime.exceptionRevoked`: a rejection handled after all, as a promise awaited a moment late
 * is). `thrown` maps `${sessionId}:${exceptionId}` to the entry said, so the one revoked is the one taken out.
 * True when `m` was one of the two.
 */
export function exceptionSaid(said, thrown, m) {
  if (m?.method === "Runtime.exceptionThrown") {
    const d = m.params?.exceptionDetails;
    const entry = { level: "error", text: d?.exception?.description ?? d?.text ?? "exception" };
    said.push(entry);
    if (d?.exceptionId != null) thrown.set(`${m.sessionId ?? ""}:${d.exceptionId}`, entry);
    return true;
  }
  if (m?.method === "Runtime.exceptionRevoked") {
    const key = `${m.sessionId ?? ""}:${m.params?.exceptionId}`;
    const entry = thrown.get(key);
    if (entry) {
      thrown.delete(key);
      const at = said.indexOf(entry);
      if (at >= 0) said.splice(at, 1);
    }
    return true;
  }
  return false;
}

/**
 * A mark on `said` (entries that are objects, as exceptionSaid's are): called, it gives those said since. By which
 * they are, never by how many there were: a revoked exception taken out from before the mark moves the rest up, and a
 * count would then pass over the first one said after it.
 */
export function saidSince(said) {
  const before = new Set(said);
  return () => said.filter((entry) => !before.has(entry));
}

/**
 * exceptionSaid for a harness whose `said` is an array of plain words: gives what to hand every CDP message to. An
 * uncaught exception's words go in, and with `consoleErrors` a `console.error`'s; Chrome revoking the exception takes
 * its own words back out. Words have no identity, so whose each is is kept in step beside them, by session and
 * exception id: the same words said again by another are never taken for the revoked one's. The harness may empty
 * `said` (`said.length = 0`) or cut its end off; it adds nothing itself. True when `m` was one of these.
 */
export function wordsSaid(said, { consoleErrors = false } = {}) {
  const whose = [];
  const key = (m, exceptionId) => `${m.sessionId ?? ""}:${exceptionId}`;
  return (m) => {
    const p = m?.params;
    // What the harness emptied since the last one.
    if (whose.length > said.length) whose.length = said.length;
    if (m?.method === "Runtime.exceptionThrown") {
      const d = p?.exceptionDetails;
      whose.push(d?.exceptionId == null ? null : key(m, d.exceptionId));
      said.push(d?.exception?.description ?? d?.text ?? "exception");
      return true;
    }
    if (m?.method === "Runtime.exceptionRevoked") {
      const at = whose.indexOf(key(m, p?.exceptionId));
      if (at >= 0) {
        whose.splice(at, 1);
        said.splice(at, 1);
      }
      return true;
    }
    if (consoleErrors && m?.method === "Runtime.consoleAPICalled" && p?.type === "error") {
      whose.push(null);
      said.push((p.args ?? []).map((a) => a.value ?? a.description ?? "").join(" "));
      return true;
    }
    return false;
  };
}

/**
 * What a CDP call asks that this browser will not do: a `setDeviceMetricsOverride` whose `deviceScaleFactor` is
 * neither 0 nor the launch `scale` (it is drawn at the launch's, `asSent`). Null for anything else.
 */
export function dsfMismatch(method, params, scale) {
  const wanted = method === "Emulation.setDeviceMetricsOverride" ? params?.deviceScaleFactor : 0;
  if (!wanted || wanted === scale) return null;
  return `browser.mjs: deviceScaleFactor ${wanted} over CDP is ignored; this browser draws at its launch scale ${scale} (openApp({ scale: ${wanted} }) for ${wanted}x pictures, or deviceScaleFactor 0)`;
}

/** `PILL_DSF_STRICT=1`: a CDP scale that is not the launch's throws (`openApp`'s `strict`). */
export const dsfStrict = () => process.env.PILL_DSF_STRICT === "1";

/**
 * The headless Chrome `CHROME` names, checked before anything starts: an executable file (a name with no `/` looked up
 * on PATH, as `nice` would). Otherwise an error naming it, so a missing or broken Chrome fails at once rather than as
 * `nice`'s exit 127 once the demo is up.
 */
export function chromeAt(chrome = process.env.CHROME) {
  const hint = "fetch one with `sh pill/client/sync/bench/chrome.sh` and set CHROME to the path it prints";
  if (!chrome) throw new Error(`CHROME is not set: the path to a headless Chrome (${hint})`);
  const usable = (path) => {
    try {
      if (!statSync(path).isFile()) return "is not a file";
      accessSync(path, constants.X_OK);
      return "";
    } catch (e) {
      return e.code === "ENOENT" || e.code === "ENOTDIR" ? "does not exist" : e.code === "EACCES" ? "is not executable" : `cannot be read (${e.code ?? e.message})`;
    }
  };
  if (!chrome.includes("/")) {
    for (const d of (process.env.PATH ?? "").split(delimiter)) if (d && !usable(join(d, chrome))) return chrome;
    throw new Error(`CHROME=${chrome}: no executable file of that name on PATH (${hint})`);
  }
  const why = usable(chrome);
  if (why) throw new Error(`CHROME=${chrome} ${why} (${hint})`);
  return chrome;
}

/** The least free room `/dev/shm` must have to be used: Docker's default 64 MiB one would fill (ENOSPC). */
export const SHM_MIN_FREE = 512 * 1024 * 1024;

/**
 * Where `openApp` puts the demo hub's folder (its SQLite and WAL) and Chrome's profile: `/dev/shm` (memory) on Linux
 * when it is writable and has `SHM_MIN_FREE` free, else `os.tmpdir()`. A host with a slow disk under `/tmp` made the
 * hub's synced writes, and so the suites, several times slower and red on timing. A `TMPDIR`, `TMP` or `TEMP` that is
 * set is asked for and kept (`fallback()`); so is any error looking at `/dev/shm`. Each part can be stood in for (tests).
 */
export function ephemeralTmpdir({ platform = process.platform, env = process.env, accessSync: access = accessSync, statfsSync: statfs = statfsSync, fallback = tmpdir } = {}) {
  if (env.TMPDIR || env.TMP || env.TEMP || platform !== "linux") return fallback();
  try {
    access("/dev/shm", constants.W_OK | constants.X_OK);
    const st = statfs("/dev/shm");
    if (Number(st.bavail) * Number(st.bsize) >= SHM_MIN_FREE) return "/dev/shm";
  } catch {}
  return fallback();
}

/**
 * The environment `openApp` starts the demo with, given `ephemeralTmpdir()`'s pick: when that is `/dev/shm`, the
 * demo's (and so its hub's) `TMPDIR` says so too. The hub keeps its master key in a file, not the system's key store,
 * only for a folder under its temporary directory (`std::env::temp_dir()`, crates/hub/src/keys/kek.rs `is_temporary`,
 * which does not list `/dev/shm`); without this, a hub in `/dev/shm/pill-app-*` asked Linux's Secret Service (a warning
 * headless, an entry left behind or a stall on a desktop). `PILL_KEYCHAIN` cannot say it: demo/run.mjs drops every
 * `PILL_*`. Otherwise `undefined`: the demo inherits as before. `/dev/shm` is often mounted `noexec`: a program
 * written under that `TMPDIR` (or the hub's folder) can be read or run through an interpreter, not run itself.
 */
export function demoEnv(tmp, env = process.env) {
  return tmp === "/dev/shm" ? { ...env, TMPDIR: tmp } : undefined;
}

/** Waits up to `ms` for a child to exit; whether it did. Leaves no timer behind. */
function exited(child, ms) {
  if (child.exitCode !== null || child.signalCode !== null) return Promise.resolve(true);
  return new Promise((res) => {
    const done = (v) => {
      clearTimeout(t);
      child.off("exit", onExit);
      res(v);
    };
    const onExit = () => done(true);
    const t = setTimeout(() => done(false), ms);
    child.once("exit", onExit);
  });
}

/**
 * A headless Chrome for a harness that draws a lab (one page of the app's components, no hub), spoken to over its own
 * protocol. Its profile is a new folder of the temp folder's, named from `profile`; `flags` go to Chrome as well. One
 * that is not listening, its socket open, in `launchMs` is stopped, as is one that stops or is not there at all: what
 * is thrown then says why, and nothing is left behind.
 * - `proc`, `ws`: the process and its open socket, for a client of the harness's own (test/ni-p3-asks-lab.mjs's).
 * - `tab({ consoleErrors })`: a new page, `{ send, run, said }`. `said` is its uncaught exceptions in words, and with
 *   `consoleErrors` what it said with `console.error` (wordsSaid). `run` is evalInSession with openApp's default
 *   deadline. Use this or a client of your own on `ws`, not both: each numbers its own calls.
 * - `close(signal)`: stops Chrome (SIGKILL if `signal`, SIGTERM unless given, is not enough in 5 s), waits for it to
 *   exit, then removes its profile. The same one close however often asked.
 */
export async function labChrome({ profile: name = "pill-lab-", flags = [], chrome = process.env.CHROME, launchMs = 60_000 } = {}) {
  const profile = await mkdtemp(join(tmpdir(), name));
  let proc;
  let ws;
  let gone;
  const close = (signal = "SIGTERM") =>
    (gone ??= (async () => {
      if (proc) {
        proc.kill(signal);
        if (!(await exited(proc, 5_000))) {
          proc.kill("SIGKILL");
          await exited(proc, 5_000);
        }
        proc.stderr?.destroy();
      }
      ws?.close();
      // Chrome's own helpers may be a moment behind it, still writing there.
      await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }).catch(() => {});
    })());

  let late;
  try {
    proc = spawn(chromeAt(chrome), ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--hide-scrollbars", ...flags, ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
    const started = (async () => {
      const url = await new Promise((res, rej) => {
        let text = "";
        proc.stderr.on("data", (d) => {
          text = (text + d).slice(-8_000);
          const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
          if (m) res(m[1]);
        });
        proc.on("error", rej);
        proc.on("exit", (c, signal) => rej(new Error(`the browser stopped (${c ?? signal}): ${text.trim().slice(-800) || "(it said nothing)"}`)));
      });
      ws = new WebSocket(url);
      await new Promise((res, rej) => {
        ws.addEventListener("open", res, { once: true });
        ws.addEventListener("error", () => rej(new Error(`the browser's debugging socket ${url} did not open`)), { once: true });
      });
    })();
    await Promise.race([started, new Promise((_, rej) => (late = setTimeout(() => rej(new Error(`the browser did not start in ${launchMs} ms`)), launchMs)))]);
  } catch (e) {
    await close("SIGKILL");
    throw e;
  } finally {
    clearTimeout(late);
  }

  let n = 0;
  const waiting = new Map();
  const heard = new Map(); // a tab's session -> what its messages go to
  let closed = false;
  const dropped = (method) => new Error(`${method}: the browser closed its debugging socket`);
  ws.addEventListener("message", (e) => {
    const m = JSON.parse(String(e.data));
    if (m.id === undefined) return void heard.get(m.sessionId)?.(m);
    const w = waiting.get(m.id);
    if (!w) return;
    waiting.delete(m.id);
    m.error ? w.reject(cdpError(w.method, m.error, w.origin)) : w.resolve(m.result);
  });
  ws.addEventListener("close", () => {
    closed = true;
    for (const w of waiting.values()) w.reject(dropped(w.method));
    waiting.clear();
  });
  const raw = (method, params = {}, sessionId) =>
    new Promise((resolve, reject) => {
      // A closed socket drops what it is sent without a word.
      if (closed) return reject(dropped(method));
      const id = ++n;
      waiting.set(id, { resolve, reject, method, origin: new Error(method) });
      ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
    });
  const tab = async ({ consoleErrors = false } = {}) => {
    const said = [];
    const { targetId } = await raw("Target.createTarget", { url: "about:blank" });
    const { sessionId } = await raw("Target.attachToTarget", { targetId, flatten: true });
    heard.set(sessionId, wordsSaid(said, { consoleErrors }));
    const send = (method, params = {}) => raw(method, params, sessionId);
    await send("Page.enable");
    await send("Runtime.enable");
    const run = (expression, opts) => evalInSession(send, sessionId, expression, deadlined(opts));
    return { send, run, said };
  };
  return { proc, ws, tab, close };
}

/** `PILL_CDP_STALL_MS`: `openApp`'s `stallMs` when a test names none (0 or unset: none). */
export const stallMsOf = (env = process.env) => {
  const ms = Number(env.PILL_CDP_STALL_MS);
  return Number.isFinite(ms) && ms > 0 ? ms : 0;
};

/**
 * The error a CDP call left unanswered for `ms` becomes (`openApp`'s `stallMs`): the method, how long, and what was
 * learned of the page then (`seen`, from `PILL_CDP_DIAG=1`: what its main thread was running, the browser's processes).
 */
export function stallError(method, ms, origin, seen = "") {
  const message = `${method}: no answer from the browser in ${ms} ms${seen ? `\n${seen}` : ""}`;
  const e = Object.assign(new Error(message), { cdpMethod: method, stalled: true });
  const frames = typeof origin?.stack === "string" ? origin.stack.split("\n").slice(1).join("\n") : "";
  if (frames) e.stack = `Error: ${message}\n${frames}`;
  return e;
}

/**
 * The demo (demo/run.mjs) on a folder of its own and a headless Chrome on its page. `quiet`: the demo with `--quiet`,
 * no busy discussions, so it comes to rest once the seeded first turns are told (sidebar-scroll.test.mjs).
 * `signal`: a test's own (`t.signal`, aborted as node:test times the test out): everything is stopped then, as by
 * `close()`, so a test cut off mid-wait never leaves its hub, its node and its Chrome running (node:test runs no
 * `finally` of a test it gave up on: they kept the file's process alive for hours, and loaded every test after).
 * `stallMs` (else `PILL_CDP_STALL_MS`): a CDP call unanswered that long fails (`stallError`), rather than waiting for
 * ever; 0 (the default) waits. With `PILL_CDP_DIAG=1` the error says what the page's main thread was running then.
 */
export async function openApp({ quiet = false, long = 0, entries = 0, threads = 0, port = 0, width = 1440, height = 900, bare = false, gate = false, pages = false, restartable = false, rich = false, realistic = false, remoteCommands = false, webgl = false, plugins = false, hover = false, dist = "", listen = false, scale: asked = DSF, strict = dsfStrict(), chrome: flags = [], apart = true, demoScript = "", signal = null, stallMs = stallMsOf(), room = 0, hubCli = {}, studioOs = "", alsoNode = "", opensFirst = false } = {}) {
  const scale = scaleOf(asked);
  // No port asked: the demo binds port 0, a free one the OS gives as it binds, and says which (suites run side by side:
  // a fixed range of 100 collided, and a port picked here then bound by the demo could be taken in between, EADDRINUSE).
  port = Number(port) || 0;
  // Checked first: a missing or broken Chrome starts no demo and makes no folder.
  const chrome = chromeAt(process.env.CHROME);
  const tmp = ephemeralTmpdir();
  // Given up on already: nothing started, nothing made.
  signal?.throwIfAborted();
  const dir = await mkdtemp(join(tmp, "pill-app-"));
  // Given up on while the folder was made: removed, and nothing started.
  if (signal?.aborted) {
    await rm(dir, { recursive: true, force: true }).catch(() => {});
    signal.throwIfAborted();
  }
  // `demoScript`: a stand-in for demo/run.mjs, for this file's own tests (browser-launch-cleanup.test.mjs).
  const demo = spawn(process.execPath, [resolve(demoScript || resolve(here, "../demo/run.mjs")), "--port", String(port), "--dir", dir, "--threads", String(threads), ...(bare ? ["--bare"] : []), ...(gate ? ["--gate"] : []), ...(pages ? ["--pages"] : []), ...(restartable ? ["--restartable"] : []), ...(rich ? ["--rich"] : []), ...(realistic ? ["--realistic"] : []), ...(quiet ? ["--quiet"] : []), ...(remoteCommands ? ["--remote-commands"] : []), ...(plugins ? ["--plugins", typeof plugins === "string" ? resolve(plugins) : resolve(here, "../../../plugins")] : []), ...(long ? ["--long", String(long)] : []), ...(entries ? ["--entries", String(entries)] : []), ...(dist ? ["--dist", dist] : []), ...(studioOs ? ["--studio-os", studioOs] : []), ...(alsoNode ? ["--also-node", alsoNode] : [])], { env: demoEnv(tmp), stdio: ["ignore", "pipe", "pipe"] });
  let log = "";
  demo.stderr.on("data", (d) => (log += d));
  let profile = null;
  let browser = null;
  let ws = null;
  // Everything openApp started, stopped and removed: on any failure as it starts, and by close(). Once, however often
  // asked. The demo is asked to stop (SIGTERM, so it stops its hub) and killed if it has not in 5 s; our ends of the
  // children's pipes are closed last, so nothing they or theirs still hold keeps the test's process alive.
  let gone = null;
  const teardown = () =>
    (gone ??= (async () => {
      try {
        ws?.close();
      } catch {}
      browser?.kill("SIGKILL");
      if (demo.exitCode === null && demo.signalCode === null) {
        demo.kill("SIGTERM");
        // The hub may still be writing its data as it stops (a slow disk): wait for the demo to exit.
        if (!(await exited(demo, 5_000))) {
          demo.kill("SIGKILL");
          await exited(demo, 1_000);
        }
      }
      if (browser) await exited(browser, 1_000);
      await new Promise((r) => setTimeout(r, 300));
      for (const s of [demo.stdout, demo.stderr, browser?.stderr]) s?.destroy();
      if (profile) await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }).catch(() => {});
      await rm(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }).catch(() => {});
    })());
  // The test given up on (node:test aborts its `t.signal` as it times it out, and runs none of its `finally`): stopped.
  signal?.addEventListener("abort", () => void teardown(), { once: true });
  if (signal?.aborted) void teardown();
  let n = 0;
  const waiting = new Map();
  // `PILL_CDP_DIAG=1`: the page's debugger on, so a stalled call can say what the page's main thread runs (`stallSeen`).
  const diag = process.env.PILL_CDP_DIAG === "1";
  let onPaused = null;
  // What the page said on its own (console, the browser's log, uncaught exceptions), once `listen()` asked for it.
  const said = [];
  // Its uncaught exceptions said, by session and id, till Chrome revokes one (exceptionSaid).
  const thrown = new Map();
  // The file pickers the page opened, once `Page.setInterceptFileChooserDialog` stands them in for the real one.
  const choosers = [];
  // Every request the page's pages make, once `Network.enable` asked for them: `{ url, type, session, id }`; and every
  // one that failed, with why (`blockedReason` "csp": blocked by a policy before it left the browser).
  const requests = [];
  const failures = [];
  // The files the browser took as downloads, once `Browser.setDownloadBehavior` asked for their events: `{ guid, url,
  // name, state }`, `state` as the latest progress says ("inProgress", "completed" or "canceled"; "" before any).
  const downloads = [];
  // The page's own dialogs, each answered as it opened (`Page.javascriptDialogOpening` below): `{ type, message }`.
  const dialogs = [];
  // Once `watchFrames()`: every frame in a process of its own, and worker, the page starts is attached, its requests
  // watched too, then let run.
  /** What a test hears of the browser's own events (`app.on`), by the event's name. */
  const heard = new Map();
  let watchFrames = false;
  // What the lines of what is watched carried, while it is watched: `{ sent, binary, data }` (`data` in base64 when `binary`).
  const wsFrames = [];
  // A test that asks CDP for another scale than the launch's gets the launch's (asSent), never silently: said once,
  // or (strict) thrown at the call, before it is sent, so a `.catch` on the promise cannot swallow it.
  let warnedScale = false;
  const send = (method, params = {}, sessionId) => {
    const mismatch = dsfMismatch(method, params, scale);
    if (mismatch && strict) throw new Error(`${mismatch} [PILL_DSF_STRICT]`);
    if (mismatch && !warnedScale) {
      warnedScale = true;
      process.stderr.write(`${mismatch}\n`);
    }
    return new Promise((resolve, reject) => {
      // A socket gone (the browser stopped) answers nothing: said at once, never a wait without end.
      if (ws?.readyState !== WebSocket.OPEN) return reject(new Error(`${method}: the browser's debugging socket is closed`));
      const id = ++n;
      // Made here, before it goes: a reply's error is thrown with the caller's stack, not the socket handler's.
      const origin = new Error();
      const w = { resolve, reject, method, origin, timer: null };
      // Unanswered `stallMs` on (none for the stall's own looks, `stallSeen`): failed, saying what it was and, with
      // `PILL_CDP_DIAG`, what the page was doing.
      if (stallMs > 0 && !quietCall) {
        w.timer = setTimeout(async () => {
          if (waiting.get(id) !== w) return;
          const seen = diag ? await stallSeen(sessionId, method).catch((e) => `(what the page ran not learned: ${e?.message ?? e})`) : "";
          if (waiting.get(id) !== w) return;
          waiting.delete(id);
          process.stderr.write(`browser.mjs: ${method} unanswered for ${stallMs} ms${seen ? `\n${seen}` : ""}\n`);
          reject(stallError(method, stallMs, origin, seen));
        }, stallMs);
      }
      waiting.set(id, w);
      ws.send(JSON.stringify({ id, method, params: asSent(method, params), ...(sessionId ? { sessionId } : {}) }));
    });
  };
  // A call made with no stall timer of its own (the stall's own looks).
  let quietCall = false;
  const sendQuiet = (method, params, sessionId) => {
    quietCall = true;
    try {
      return send(method, params, sessionId);
    } finally {
      quietCall = false;
    }
  };
  const within = (p, ms) => Promise.race([p, new Promise((r) => setTimeout(() => r(null), ms))]);
  /**
   * What the browser was doing as `method` stalled: the page's main thread paused where it runs (`Debugger.pause`
   * interrupts even a long task; none paused in 3 s is a main thread running no script), and the busiest processes.
   */
  const stallSeen = async (sid, method) => {
    const lines = [];
    if (sid) {
      const got = new Promise((r) => (onPaused = r));
      await within(sendQuiet("Debugger.pause", {}, sid).catch(() => null), 3_000);
      const ev = await within(got, 3_000);
      onPaused = null;
      if (ev) {
        const at = (f) => `${f.functionName || "(anonymous)"}@${String(f.url || "").split("/").pop()}:${f.location.lineNumber + 1}:${f.location.columnNumber + 1}`;
        lines.push(`  the page's main thread (paused: ${ev.reason}): ${(ev.callFrames ?? []).slice(0, 16).map(at).join(" < ") || "(no script frames)"}`);
        sendQuiet("Debugger.resume", {}, sid).catch(() => {});
      } else lines.push(`  the page's main thread did not pause in 3 s: no script running (stuck outside script, or the renderer gone)`);
    }
    try {
      const { execFileSync } = await import("node:child_process");
      const ps = execFileSync("ps", ["-eo", "pid,ppid,pcpu,rss,etimes,args", "--sort=-pcpu"], { encoding: "utf8" }).split("\n");
      lines.push(`  busiest processes (${method}):`, ...ps.slice(0, 14).map((l) => `    ${l.slice(0, 200)}`));
    } catch {}
    return lines.join("\n");
  };
  let targetId;
  let sessionId;
  /**
   * The expression's value in the page, a promise's once settled (evalInSession); `signal` stops a wait, and with none
   * a promise not settled in RUN_TIMEOUT_MS (else `timeoutMs`) fails naming the expression rather than hanging the test.
   */
  const run = (expression, opts) => evalInSession(send, sessionId, seenOnly(expression), deadlined(opts, stallMs));
  /** Waits until the expression is truthy in the page; its value. */
  const until = async (expression, ms = 10_000) => {
    const end = Date.now() + ms;
    for (;;) {
      // Given up on: the browser is gone, so nothing here can come true; not tried again for the rest of `ms`.
      signal?.throwIfAborted();
      const v = await run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expression}`);
      await new Promise((r) => setTimeout(r, 50));
    }
  };
  const shot = async (path) => {
    const g = await send("Page.captureScreenshot", { format: "png" }, sessionId);
    (await import("node:fs")).writeFileSync(path, Buffer.from(g.data, "base64"));
  };
  let world;
  try {
    // Its stdout so far, till the port is found: a chunk may end mid-line.
    let out = "";
    port = await new Promise((res, rej) => {
      demo.stdout.on("data", (d) => {
        log += d;
        if (out === null) return;
        out += d;
        const bound = parseAppPort(out);
        if (bound) (out = null), res(bound);
      });
      demo.on("error", (e) => rej(new Error(`the demo did not start: ${e.message}`)));
      demo.on("exit", (c) => rej(new Error(`the demo stopped (${c}): ${log.slice(-3000)}`)));
    });
    // Given up on while starting (the teardown may have run before the profile or the browser was there): it stops here,
    // and what was made after the teardown is let go of below.
    signal?.throwIfAborted();
    profile = await mkdtemp(join(tmp, "pill-chrome-"));
    signal?.throwIfAborted();
    // Niced: the test shares the machine. Every site, a sandboxed frame's
    // included, in a process of its own: the tests reach a view's frame as a
    // target of its own, which Chrome 158 no longer makes one by default.
    browser = spawn("nice", ["-n", "10", chrome, "--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", ...(apart ? ["--site-per-process"] : ["--disable-site-isolation-trials", "--disable-features=IsolateSandboxedIframes"]), `--window-size=${width},${height}`, ...dsfFlags(scale), ...(webgl ? ["--enable-unsafe-swiftshader"] : []), ...(hover ? HOVER_FLAGS : []), ...flags, ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
    const wsUrl = await new Promise((res, rej) => {
      let text = "";
      browser.stderr.on("data", (d) => {
        text += d;
        const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
        if (m) res(m[1]);
      });
      browser.on("error", (e) => rej(new Error(`the browser did not start (${chrome}): ${e.message}`)));
      browser.on("exit", (c, sig) => {
        // What it said as it stopped is why (a missing library, a bad flag): the last of it.
        const tail = text.slice(-1500).trim();
        rej(new Error(`the browser stopped (${c ?? sig})${tail ? `: ${tail}` : ""}`));
      });
    });
    signal?.throwIfAborted();
    ws = new WebSocket(wsUrl);
    await new Promise((res, rej) => {
      ws.onopen = res;
      ws.onerror = (e) => rej(new Error(`the browser's debugging socket ${wsUrl} failed: ${e?.message || e?.error?.message || "error"}`));
      ws.onclose = () => rej(new Error(`the browser's debugging socket ${wsUrl} closed before it opened`));
    });
    ws.onerror = null;
    ws.onclose = () => {
      for (const w of waiting.values()) {
        clearTimeout(w.timer);
        w.reject(cdpError(w.method, { message: "the browser's debugging socket closed" }, w.origin));
      }
      waiting.clear();
    };
    ws.onmessage = (e) => {
      const m = JSON.parse(String(e.data));
      if (m.method) heard.get(m.method)?.(m.params);
      if (m.method === "Runtime.consoleAPICalled") said.push({ level: m.params.type, text: (m.params.args ?? []).map((a) => a.value ?? a.description ?? "").join(" ") });
      else if (m.method === "Log.entryAdded") said.push({ level: m.params.entry.level, text: `[${m.params.entry.source}] ${m.params.entry.text}` });
      else if (m.method === "Runtime.exceptionThrown" || m.method === "Runtime.exceptionRevoked") exceptionSaid(said, thrown, m);
      else if (m.method === "Page.fileChooserOpened") choosers.push(m.params);
      else if (m.method === "Network.requestWillBeSent") requests.push({ url: m.params.request?.url ?? "", type: m.params.type ?? "", session: m.sessionId ?? "", id: m.params.requestId ?? "" });
      else if (m.method === "Browser.downloadWillBegin") downloads.push({ guid: m.params.guid, url: m.params.url, name: m.params.suggestedFilename ?? "", state: "" });
      else if (m.method === "Browser.downloadProgress") for (const d of downloads) d.guid === m.params.guid && (d.state = m.params.state);
      else if (m.method === "Page.javascriptDialogOpening") {
        // Left open, a dialog holds the page: every call after it waits for ever, `until`'s own deadline too. A page being
        // left with a save out asks first (`beforeunload`, DeliverableSurface.tsx), so a test that reloads right after an
        // edit met one on a slow machine only. Leaving is what the test asked for: yes to that one, no to any other.
        dialogs.push({ type: m.params.type, message: m.params.message ?? "" });
        process.stderr.write(`browser.mjs: the page opened a dialog (${m.params.type}${m.params.message ? `: ${m.params.message}` : ""}), answered ${m.params.type === "beforeunload" ? "leave" : "no"}\n`);
        send("Page.handleJavaScriptDialog", { accept: m.params.type === "beforeunload" }, m.sessionId).catch(() => {});
      } else if (m.method === "Debugger.paused" && diag) {
        // Paused for `stallSeen`, or by a `debugger;` statement: let run again (the stall's look resumes its own).
        if (onPaused) onPaused(m.params);
        else send("Debugger.resume", {}, m.sessionId).catch(() => {});
      } else if (m.method === "Network.loadingFailed") failures.push({ id: m.params.requestId ?? "", session: m.sessionId ?? "", blockedReason: m.params.blockedReason ?? "", error: m.params.errorText ?? "" });
      else if (watchFrames && (m.method === "Network.webSocketFrameReceived" || m.method === "Network.webSocketFrameSent")) wsFrames.push({ sent: m.method.endsWith("Sent"), binary: m.params.response?.opcode === 2, data: m.params.response?.payloadData ?? "" });
      else if (m.method === "Target.attachedToTarget" && watchFrames) {
        const s = m.params.sessionId;
        send("Network.enable", {}, s)
          .catch(() => {})
          .then(() => send("Runtime.runIfWaitingForDebugger", {}, s))
          .catch(() => {});
      }
      const w = waiting.get(m.id);
      if (!w) return;
      waiting.delete(m.id);
      clearTimeout(w.timer);
      m.error ? w.reject(cdpError(w.method, m.error, w.origin)) : w.resolve(m.result);
    };
    ({ targetId } = await send("Target.createTarget", { url: "about:blank" }));
    ({ sessionId } = await send("Target.attachToTarget", { targetId, flatten: true }));
    await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= PHONE_MAX }, sessionId);
    // The app's debug hooks (`window.__pill`) are only there for a test harness.
    await send("Page.enable", {}, sessionId);
    await send("Page.addScriptToEvaluateOnNewDocument", { source: opensFirst ? TEST_PAGE : `${TEST_PAGE} ${BARE_INBOX}` }, sessionId);
    if (diag) await send("Debugger.enable", {}, sessionId);
    if (listen) {
      await send("Runtime.enable", {}, sessionId);
      await send("Log.enable", {}, sessionId);
    }
    await send("Page.navigate", { url: `http://127.0.0.1:${port}/` }, sessionId);
    await until(gate || pages ? "!!document.querySelector('.gate')" : APP_UP, 30_000).catch((e) => {
      // Heard from the start (`listen`): what the page said as it failed to start is the reason.
      if (!listen) throw e;
      const errors = said.filter((s) => s.level === "error").slice(0, 10).map((s) => s.text.slice(0, 600));
      throw new Error(`${e.message}\nthe page said:\n${errors.join("\n") || "(nothing)"}`);
    });
    world = JSON.parse(readFileSync(join(dir, "seeded.json"), "utf8"));
    // Inside the start's own try: refused, the demo and Chrome are stopped before it is thrown, never left running.
    if (room) roomOnThisMac(join(dir, "hub"), room, hubCli);
  } catch (e) {
    // Never started: nothing is left running for the test to wait on, nor its folders behind.
    await teardown();
    // A teardown run by the signal before the browser or its profile was made (given up on mid-launch) did not see them.
    try {
      ws?.close();
    } catch {}
    if (browser && browser.exitCode === null && browser.signalCode === null) {
      browser.kill("SIGKILL");
      await exited(browser, 1_000);
    }
    browser?.stderr?.destroy();
    if (profile) await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }).catch(() => {});
    throw e;
  }
  const hub = join(dir, "hub");
  return {
    run,
    until,
    shot,
    world,
    hub,
    port,
    /** The screen's scale it launched at (`openApp`'s `scale`): a clip's `scale: 1 / app.scale` is a 1x picture. */
    scale,
    /** What the demo and its hub and node have said so far (the hub's lines as `[hub] …`). */
    demoLog: () => log,
    send: (m, p) => send(m, p, sessionId),
    /**
     * The page again, in a tab of its own at the same address (the profile, its pairing and the hub kept), the old tab
     * closed: for a Chrome that drops the launch flags' mouse once touch emulation is turned off (Chrome 151 headless),
     * a fresh tab starts with them again. What the page held in memory starts over; its storage stays.
     */
    renew: async () => {
      const href = await run("location.href").catch(() => null);
      const was = targetId;
      ({ targetId } = await send("Target.createTarget", { url: "about:blank" }));
      ({ sessionId } = await send("Target.attachToTarget", { targetId, flatten: true }));
      await send("Page.enable", {}, sessionId);
      await send("Page.addScriptToEvaluateOnNewDocument", { source: opensFirst ? TEST_PAGE : `${TEST_PAGE} ${BARE_INBOX}` }, sessionId);
      if (listen) {
        await send("Runtime.enable", {}, sessionId);
        await send("Log.enable", {}, sessionId);
      }
      await send("Page.navigate", { url: href || "about:blank" }, sessionId);
      await send("Target.closeTarget", { targetId: was }).catch(() => {});
      await until(APP_UP, 30_000);
    },
    /** Hears one of the browser's events (`Fetch.requestPaused`, say, once its domain is on); one listener an event. */
    on: (method, fn) => void heard.set(method, fn),
    /** Sends to the browser itself, or to another session (an out-of-process frame's). */
    cdp: send,
    /** The file pickers opened while intercepted (`Page.setInterceptFileChooserDialog`): `{ frameId, mode, backendNodeId }`. */
    choosers,
    /** The requests seen since `Network.enable` was sent (`app.send("Network.enable")`): `{ url, type, session, id }`. */
    requests,
    /** The WebSocket messages of the page and its workers since `watchFrames()`: `{ sent, binary, data }`, `data` in base64 when `binary`. */
    wsFrames,
    /** The requests that failed, seen as `requests` are: `{ id, session, blockedReason, error }`. */
    failures,
    /** The downloads seen once `Browser.setDownloadBehavior` enabled their events: `{ guid, url, name, state }`. */
    downloads,
    /** The dialogs the page opened, each answered at once ("beforeunload" yes, any other no): `{ type, message }`. */
    dialogs,
    /** Watches the requests of every frame in a process of its own (a sandboxed frame) and worker the page starts. */
    async watchFrames() {
      watchFrames = true;
      await send("Network.enable", {}, sessionId);
      await send("Target.setAutoAttach", { autoAttach: true, waitForDebuggerOnStart: true, flatten: true }, sessionId);
    },
    /** Starts keeping what the page says (console, the browser's log, uncaught exceptions) in `said`. */
    async listen() {
      await send("Runtime.enable", {}, sessionId);
      await send("Log.enable", {}, sessionId);
    },
    said,
    /**
     * Another page, in a browser context of its own (nothing kept, as a new device), at `url`: its own run and
     * until, and close. For a pairing link opened on a second screen.
     */
    async page(url, { width: w = width, height: h = height, script = "", heard = false } = {}) {
      const { browserContextId } = await send("Target.createBrowserContext", {});
      const { targetId: t } = await send("Target.createTarget", { url: "about:blank", browserContextId });
      const { sessionId: s } = await send("Target.attachToTarget", { targetId: t, flatten: true });
      await send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 0, mobile: w <= PHONE_MAX }, s);
      await send("Page.enable", {}, s);
      // Looked through as the app's own page is. (`__PILL_TEST__` is left to `script`: only a page that asks is a test's.)
      await send("Page.addScriptToEvaluateOnNewDocument", { source: SEEN_ONLY }, s);
      // `script`: run in every document of the page before its own, such as a stand-in for the network.
      if (script) await send("Page.addScriptToEvaluateOnNewDocument", { source: script }, s);
      // Heard as the app's own page is, from its start (`said`).
      if (heard) {
        await send("Runtime.enable", {}, s);
        await send("Log.enable", {}, s);
      }
      await send("Page.navigate", { url }, s);
      const runOn = (expression, opts) => evalInSession(send, s, seenOnly(expression), deadlined(opts, stallMs));
      const untilOn = async (expression, ms = 10_000) => {
        const end = Date.now() + ms;
        for (;;) {
          // As `until`'s: the browser went with the test.
          signal?.throwIfAborted();
          const v = await runOn(expression).catch(() => null);
          if (v) return v;
          if (Date.now() > end) throw new Error(`not in time: ${expression}`);
          await new Promise((r) => setTimeout(r, 50));
        }
      };
      return { run: runOn, until: untilOn, close: () => send("Target.disposeBrowserContext", { browserContextId }) };
    },
    /** The hub stopped and started again on the same addresses, serving `appVersion`, with `env` over its settings (`restartable` only). */
    async restartHub(appVersion, env) {
      const r = await fetch(`http://127.0.0.1:${port}/__demo/restart`, { method: "POST", body: JSON.stringify({ app_version: appVersion, env }) });
      if (!r.ok) throw new Error(`the hub did not restart: ${r.status}`);
    },
    close: teardown,
  };
}

/**
 * A phone's thread nobody writes in rests its composer as one line (`.comp-rest`), its model and place chips put away:
 * its words given the focus, as a tap gives it, and the row of controls waited for. Nothing on a wider frame.
 */
export async function openComposer(app) {
  await app.until(`!!document.querySelector('.cmp > form.comp #msg')`, 15_000);
  await app.run(`(document.querySelector('.app.phn .cmp > form.comp #msg')?.focus(), true)`);
  // On screen alone: a thread kept out of sight for coming back to (`data-parked`) keeps its composer at rest.
  await app.until(`!document.querySelector('form.comp.comp-rest:not([data-parked] *)')`, 5_000);
}

/** The `room` for a test or a screenshot script that wakes turns: the lean seed's first turns and its own, at once. */
export const WAKE_ROOM = 48;
/**
 * `openApp` with `WAKE_ROOM` on This Mac unless `room` says another: for a file that wakes a turn and waits on what it
 * does. On the lean seed's eight, all taken by its own first turns as the demo starts, that turn would wait behind them
 * for a slot (demo/seed.mjs). Imported in `openApp`'s place: `import { openAppWithRoom as openApp } from "./browser.mjs"`.
 */
export const openAppWithRoom = (opts = {}) => openApp({ room: WAKE_ROOM, ...opts });

/**
 * On a working set (Wave S3b) a project's discussions come a page at a time: with the list opened whole, Load more is
 * pressed until more than sixty rows are held (or the hub has no more). A copy that holds every row presses nothing.
 * The rows now held, by the list's own `aria-setsize` (else its rows).
 */
export async function loadMorePages(app, section) {
  const MORE = `[...document.querySelectorAll('.col section[aria-label=${section}] .row.mo')].find((b) => /^(Load more|Loading)/.test(b.textContent.trim()))`;
  const HELD = `(() => { const ul = document.querySelector('.col section[aria-label=${section}] > ul'); const li = ul ? [...ul.querySelectorAll('li[data-thread-id], li[aria-setsize]')] : []; return Math.max(li.length, ...li.map((x) => Number(x.getAttribute('aria-setsize')) || 0)); })()`;
  if (!(await app.run(`!!window.__pill?.the?.().workingSetActive`))) return null;
  for (let i = 0; i < 10; i++) {
    // The next press once the last page is read: a Load more ready, or enough rows held, or (a few seconds) none at all.
    const state = await app.until(`(() => { const b = ${MORE}; const n = ${HELD}; if (n > 60) return 'enough'; if (b && !/^Loading/.test(b.textContent.trim())) return 'more'; return null; })()`, 8_000).catch(() => "none");
    if (state !== "more") break;
    await app.run(`(${MORE}).click()`);
    await new Promise((r) => setTimeout(r, 400));
  }
  return app.run(HELD);
}

/**
 * Waits until a row the hub made (such as a thread a test made with the hub's own CLI) has reached the page's copy, on
 * `app` (`openApp`'s, or a `page`'s). The client's `row` reads only a row something watches, and no list on screen need
 * hold it (Home lists no helper), so the row is watched here until it comes: the watch kept only once `watchRow` has
 * returned its stop, and stopped exactly once after, whether the row came or the wait ran out. That watch is released
 * when `synced` returns, so `row` then reads `undefined` unless the active screen watches that row.
 */
export async function synced(app, id, { kind = "thread", ms = 15_000 } = {}) {
  const key = JSON.stringify(`${kind}:${id}`);
  try {
    await app.until(`((p, kind, id, k) => { const w = (window.__synced ??= new Map()); if (!w.has(k)) { const e = { row: null, stop: null }; e.stop = p.watchRow(kind, id, (r) => { e.row = r; }); w.set(k, e); } return !!w.get(k).row; })(__pill.the(), ${JSON.stringify(kind)}, ${JSON.stringify(id)}, ${key})`, ms);
  } catch (e) {
    throw new Error(`synced: ${kind} ${id} did not reach the page in ${ms} ms`, { cause: e });
  } finally {
    // Taken out before it is stopped: a second stop would drop whatever watch of this row came after.
    await app.run(`((k) => { const e = window.__synced?.get(k); window.__synced?.delete(k); e?.stop?.(); return true; })(${key})`).catch(() => {});
  }
}

/**
 * Waits for the demo to come to rest, for a test that measures a row and then acts on it, or reads a list frame by
 * frame: no thread working for two seconds running. A thread starting or ending a turn moves between its list and
 * Working, and every row under it with it. Opened `quiet` only: the busy discussions never rest. A queued thread is not
 * waited for, whether it waits for good (the seed's Build queue load test, on a model nothing serves) or for a slot: one
 * whose slot comes later than those two seconds still starts after this returns. A hub that stops answering
 * throws (`rows`).
 */
export async function demoAtRest(app, { ms = 120_000 } = {}) {
  let still = 0;
  let working = [];
  for (const end = Date.now() + ms; Date.now() < end; await new Promise((r) => setTimeout(r, 250))) {
    working = rows(app.hub, "thread").filter((t) => t.state === "running" || (!!t.turn && t.state !== "queued"));
    still = working.length ? 0 : still + 1;
    if (still >= 8) return;
  }
  // Which threads kept working, so a demo that never rests says why.
  throw new Error(`the demo did not come to rest in ${ms} ms: ${JSON.stringify(working.map((t) => ({ title: t.title, state: t.state, turn: !!t.turn, origin: t.origin?.kind ?? null })))}`);
}

/**
 * A thread of work of the test's own, new, idle and open in the pane (outside projects, or in `project`). Never one the
 * demo seeds: Lisbon flights is a contact's conversation the demo writes into as the test runs (`noorWrites`), so what
 * it draws and sends there can change under the test; any seeded thread may still have its first turn queued, which a
 * message sent waits behind. Each wait is `ms` (20 s), the idle one `idleMs` (90 s: a seeded turn may hold the node's
 * slot); one that runs out says where the thread stood. Its `{ id, project }`.
 */
export async function ownThread(app, title, project = null, { ms = 20_000, idleMs = 90_000, harness = "claude-code" } = {}) {
  const J = JSON.stringify;
  const made = await app.run(`__pill.the().send("thread.create", { project: ${J(project)}, title: ${J(title)}, harness: ${J(harness)} }).answer`);
  if (made?.ok !== true || typeof made.output?.row?.id !== "string") throw new Error(`ownThread: thread.create refused: ${J(made)}`);
  const id = made.output.row.id;
  const where = `(() => { const r = __pill.the().row('thread', ${J(id)}); return { hash: location.hash, row: !!r, state: r?.state ?? null, queued: (r?.queued ?? []).length, composer: !!document.querySelector('.th #msg') }; })()`;
  const wait = (what, expression, within) =>
    app.until(expression, within).catch(async (e) => {
      throw new Error(`ownThread ${J(title)}: ${what} not in ${within} ms: ${J(await app.run(where).catch((x) => String(x?.message ?? x)))}`, { cause: e });
    });
  const go = `__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(id)} } })`;
  // A project's rows come to the device once it is open there: a thread in one is opened first, then read.
  if (project) await app.run(go);
  await wait("its row", `!!__pill.the().row('thread', ${J(id)})`, ms);
  if (!project) await app.run(go);
  await wait("its composer", `!!document.querySelector('.th #msg')`, ms);
  await wait("idle", `(() => { const r = __pill.the().row('thread', ${J(id)}); return !!r && r.state !== 'running' && r.state !== 'queued' && !(r.queued ?? []).length; })()`, idleMs);
  return { id, project };
}
