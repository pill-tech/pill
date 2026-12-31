// The page for the deliverable voice notes checks and pictures (Deliverables spec Open point 12): the Deliverable
// Surface built by Vite as the app builds it, under the app's own CSS and icon sprite, with the app's own mic
// (Dictation's `VoiceButton`) handed in as App.tsx hands it in (`registerDeliverableMic`), a hub that records every
// command, and the recorder's staging (`stage`) for a recording with no microphone (a headless Chrome has none).
// Shared by deliverables-voice-notes.test.mjs and deliverables-voice-notes-shots.mjs.

import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { createServer } from "node:http";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { evalInSession } from "./eval-in-session.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src");
const J = JSON.stringify;

/** A finger's Chrome: `pointer: coarse` and no hover, as a tablet or a phone reports them (the 44px rules apply). */
export const COARSE_FLAGS = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];

/**
 * Page code: how the button `code` finds is painted, once it stands still: its `fill` (over all that is behind it) and
 * its words' or icon's contrast on it, as WCAG reckons them, whether the keyboard's focus shows on it, and any ring.
 */
export const paintedButton = (code) => `(async () => {
  const b = ${code};
  await Promise.all(b.getAnimations().map((a) => a.finished.catch(() => {})));
  const x = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  const under = []; for (let e = b; e; e = e.parentElement) under.unshift(getComputedStyle(e).backgroundColor);
  const px = (extra) => { x.clearRect(0, 0, 1, 1); for (const c of [...under, ...extra]) { x.fillStyle = c; x.fillRect(0, 0, 1, 1); } const [r, g, bl] = [...x.getImageData(0, 0, 1, 1).data].map((v) => (v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4); return 0.2126 * r + 0.7152 * g + 0.0722 * bl; };
  const fill = px([]), ink = px([getComputedStyle(b).color]);
  return { fill, words: (Math.max(fill, ink) + 0.05) / (Math.min(fill, ink) + 0.05), seen: b.matches(":focus-visible"), outline: getComputedStyle(b).outlineStyle, shadow: getComputedStyle(b).boxShadow };
})()`;
/** The contrast of two `fill`s. */
export const contrast = (a, b) => (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);

/** A Chrome of the caller's own (`CHROME`), driven over its DevTools socket. `img`: each shot also printed as a WebP line. */
export async function openChrome(url, { flags = [], img = false } = {}) {
  const chrome = process.env.CHROME;
  if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");
  const profile = await mkdtemp(join(tmpdir(), "pill-chrome-"));
  const proc = spawn(chrome, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--window-size=1200,900", ...flags, ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  const wsUrl = await new Promise((res, rej) => {
    let text = "";
    proc.stderr.on("data", (d) => {
      text += d;
      const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
      if (m) res(m[1]);
    });
    proc.on("exit", (c) => rej(new Error(`the browser stopped (${c})`)));
  });
  const ws = new WebSocket(wsUrl);
  await new Promise((r) => (ws.onopen = r));
  let n = 0;
  const waiting = new Map();
  const said = [];
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    if (m.method === "Runtime.exceptionThrown") said.push(m.params.exceptionDetails?.exception?.description ?? m.params.exceptionDetails?.text ?? "exception");
    if (m.method === "Runtime.consoleAPICalled" && m.params.type === "error") said.push((m.params.args ?? []).map((a) => a.value ?? a.description ?? "").join(" "));
    const w = waiting.get(m.id);
    if (!w) return;
    waiting.delete(m.id);
    m.error ? w.reject(new Error(m.error.message)) : w.resolve(m.result);
  };
  const send = (method, params = {}, sessionId) =>
    new Promise((resolve, reject) => {
      const id = ++n;
      waiting.set(id, { resolve, reject });
      ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
    });
  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  await send("Runtime.enable", {}, sessionId);
  await send("Page.enable", {}, sessionId);
  await send("Emulation.setDeviceMetricsOverride", { width: 1200, height: 900, deviceScaleFactor: 1, mobile: false }, sessionId);
  await send("Page.navigate", { url }, sessionId);
  // The page's own exception keeps its details; a promise is held by the page till it settles (evalInSession).
  const run = (expression) => evalInSession(send, sessionId, expression);
  const until = async (expression, ms = 15_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expression}\nthe page said: ${said.join("\n") || "(nothing)"}`);
      await new Promise((r) => setTimeout(r, 50));
    }
  };
  /** A real press where a person presses: the browser's own mouse at the element's centre. */
  const press = async (x, y) => {
    await send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y }, sessionId);
    await send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", buttons: 1, clickCount: 1 }, sessionId);
    await send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", buttons: 0, clickCount: 1 }, sessionId);
  };
  /**
   * A real key, pressed and let go: `Enter`, `Space`, `Tab` or `Escape`; `ctrl`: with Control held; `held`: how many
   * times it repeats before it is let go (`loose`: Control let go before the repeats).
   */
  const key = async (name, { ctrl = false, held = 0, loose = false } = {}) => {
    const [k, vk, text] = { Enter: ["Enter", 13, "\r"], Space: [" ", 32, " "], Tab: ["Tab", 9], Escape: ["Escape", 27] }[name];
    const e = { key: k, code: name, windowsVirtualKeyCode: vk, modifiers: ctrl ? 2 : 0 };
    const down = (c, more = {}) => send("Input.dispatchKeyEvent", { type: text && !c ? "keyDown" : "rawKeyDown", ...e, modifiers: c ? 2 : 0, ...(text && !c ? { text } : {}), ...more }, sessionId);
    await down(ctrl);
    if (ctrl && loose) await send("Input.dispatchKeyEvent", { type: "keyUp", key: "Control", code: "ControlLeft", windowsVirtualKeyCode: 17 }, sessionId);
    for (let n = 0; n < held; n++) await down(ctrl && !loose, { autoRepeat: true });
    await send("Input.dispatchKeyEvent", { type: "keyUp", ...e, modifiers: ctrl && !loose ? 2 : 0 }, sessionId);
  };
  /** The browser's own mouse moved there, nothing pressed. */
  const point = (x, y) => send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y }, sessionId);
  /** A real finger's tap there (touch turned on by `emulate`): the browser makes its own click of it. */
  const tap = async (x, y) => {
    await send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y, id: 1 }] }, sessionId);
    await send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] }, sessionId);
  };
  let viewport = { width: 1200, height: 900 };
  let touched = false;
  const emulate = async (d) => {
    viewport = { width: d.width, height: d.height };
    await send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: !!d.mobile }, sessionId);
    // Turned off only where it was on: Chrome 151 drops the launch flags' mouse (HOVER_FLAGS) with it (browser.mjs, renew).
    if (d.touch || touched) await send("Emulation.setTouchEmulationEnabled", d.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false }, sessionId);
    touched = !!d.touch;
  };
  const shot = async (path) => {
    const g = await send("Page.captureScreenshot", { format: "png" }, sessionId);
    writeFileSync(path, Buffer.from(g.data, "base64"));
    if (img) {
      // Carried off a sandbox that is thrown away, in the job's output: a picture per line of its own.
      // WebP, at most 1080 CSS px wide: small enough that a job's kept output holds a set.
      const scale = Number(process.env.IMGSCALE ?? Math.min(1, 1080 / viewport.width));
      const j = await send("Page.captureScreenshot", { format: "webp", quality: Number(process.env.IMGQ ?? 60), clip: { x: 0, y: 0, width: viewport.width, height: viewport.height, scale } }, sessionId);
      const name = path.split("/").pop().replace(/\.png$/, ".webp");
      console.log(`IMG:${name}:${createHash("sha256").update(Buffer.from(j.data, "base64")).digest("hex").slice(0, 12)}:${j.data}`);
    }
  };
  const close = async () => {
    ws.close();
    proc.kill("SIGKILL");
    await new Promise((r) => setTimeout(r, 200));
    await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }).catch(() => {});
  };
  return { run, until, press, point, key, tap, emulate, shot, close, said };
}

const ENTRY = `import { render } from "@solidjs/web";
import { createSignal } from "solid-js";
import ${J(resolve(SRC, "design/unified.css"))};
import ${J(resolve(SRC, "design/dictation.css"))};
import ${J(resolve(SRC, "design/dictation-wave.css"))};
import ${J(resolve(SRC, "deliverables/deliverables.css"))};
import ${J(resolve(SRC, "deliverables/adapters/adapters.css"))};
import ${J(resolve(SRC, "design/no-focus-outline.css"))};
import sprite from ${J(resolve(SRC, "design/sprite.svg") + "?raw")};
import { bootDeliverables } from ${J(resolve(SRC, "deliverables/boot.ts"))};
import { DeliverableSurface } from ${J(resolve(SRC, "deliverables/DeliverableSurface.tsx"))};
import { registerDeliverableMic } from ${J(resolve(SRC, "deliverables/mic.tsx"))};
import { queueReply } from ${J(resolve(SRC, "deliverables/replyQueue.ts"))};
import { VoiceButton, onDictationSetup } from ${J(resolve(SRC, "dictation/VoiceButton.tsx"))};
import { stage, cancel, standInLevels, said } from ${J(resolve(SRC, "dictation/record.ts"))};
import { seedNewDraft } from ${J(resolve(SRC, "deliverables/threadBrief.ts"))};
import { dictatedOf, draftOf, keepDraft, newDraftKey } from ${J(resolve(SRC, "drafts.ts"))};

document.body.insertAdjacentHTML("afterbegin", sprite);
const ME = { kind: "member", member: "mem_1" };
const AGENT = { kind: "thread", thread: "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV" };
const PROJECT = "prj_01ARZ3NDEKTSV4RRFFQ69G5FAW";
const EDITS = { fromRevision: "rev_4", fromSeq: 4, toRevision: "rev_6", toSeq: 6, editRevisionIds: ["rev_5", "rev_6"], headline: "Your edits (rev 4 → 6)" };
const setup = { opened: 0 };
onDictationSetup(() => setup.opened++);

/** A canvas that only says whether Notes is open: the checks are about the fields, not the file. \`__select\` picks a
 * part of it, as a real canvas does under a press (the new note's target chip). */
function Probe(p: any) {
  (window as any).__select = (s: any) => p.onSelectAnchor?.(s);
  return <div class="t-probe" data-notes-open={String(!!p.notesOpen)} style="height:100%;display:grid;place-items:center;color:var(--u-text-2);font:var(--u-t-ui)">Q4 plan</div>;
}
const probe = { id: "probe", kind: "data", canHandle: () => true, capabilities: () => ({ view: true, annotate: true, edit: true, search: false, outline: false, compare: false, selectors: ["cells"] }), Component: Probe };

function mount(o: any) {
  registerDeliverableMic(o.mic === false ? null : VoiceButton);
  const el = document.createElement("div");
  el.className = "t-shot";
  el.style.cssText = "position:fixed;inset:0;display:flex;justify-content:flex-end;background:var(--u-ground);color:var(--u-text)";
  el.innerHTML = o.side ? '<div class="t-thread" style="flex:1;min-width:0;padding:24px;color:var(--u-text-2);font:var(--u-t-ui)">Thread · Q4 plan</div>' : "";
  const host = document.createElement("div");
  host.style.cssText = "display:grid;min-width:0;height:100%;" + (o.side ? "width:" + o.side + "px;flex:none;border-left:1px solid var(--u-line);" : "flex:1;");
  el.append(host);
  document.body.append(el);
  const log = { calls: [] as any[], steer: [] as any[], started: [] as any[] };
  // \`slow\`: a hub that takes its time, for what is typed or spoken while a send is on its way.
  const send = async (name: string, args: any) => {
    log.calls.push({ name, args });
    await new Promise((r) => setTimeout(r, o.slow ?? 10));
    return {};
  };
  const d = { id: "del_v", name: o.name ?? "plan.md", media_type: o.type ?? "text/markdown", source: { kind: "artifact", attachment: "att_v" }, scope: "owner", project: PROJECT, revision_count: 6, head_revision: "rev_6", thread: o.thread, archived: false, created_at: 0, updated_at: 0, created_by: AGENT, rev: 0, created_rev: 0 };
  const r = { id: "rev_6", deliverable: "del_v", seq: 6, state: "committed", parents: ["rev_5"], actor: ME, summary: "Edited in Pill", created_at: 0, byte_size: 400 };
  const dispose = render(
    () => (
      <DeliverableSurface
        deliverable={d}
        revision={r}
        fileUrl={o.url ?? "/f/plan.md"}
        placement={o.placement}
        theme={o.theme ?? "dark"}
        me={ME}
        notes={o.notes ?? []}
        thread={o.thread}
        sendCommand={send}
        adapter={o.real ? undefined : (probe as any)}
        edits={o.edits ? EDITS : null}
        onEditsReturned={() => {}}
        onSteer={o.steer ? async (t: string, a: any) => { log.steer.push({ t, a }); if (o.slow) await new Promise((r) => setTimeout(r, o.slow)); } : undefined}
        standalone={o.standalone}
        onStartThread={async (t: string) => (log.started.push(t), seedNewDraft(PROJECT, t), null)}
        onPlacementChange={() => {}}
        onClose={() => {}}
        notesOpen={o.notesOpen}
        authorName={(a: any) => (a.kind === "member" ? "You" : "Agent")}
      />
    ),
    host,
  );
  return { el, log, dispose: () => (dispose(), el.remove()) };
}

bootDeliverables();
/** The new thread's draft Start thread seeds (as DeliverableView's does): its words and its dictated mark. */
const draft = { words: () => draftOf(newDraftKey(PROJECT)), dictated: () => dictatedOf(newDraftKey(PROJECT)), clear: () => keepDraft(newDraftKey(PROJECT), "") };
(window as any).__t = { mount, queueReply, stage, cancel, standInLevels, said, setup, draft };
(window as any).__ready = true;
`;

const PLAN = "# Q4 plan\n\nShip the totals view by Friday and close the ledger gaps.\n\n## Risks\n\n- The tax line is still estimated.\n- Two suppliers have not confirmed.\n";

/** Builds the page, serves it, opens a Chrome on it: `page`, `close`, and `reopen(flags)` for a finger's Chrome. */
export async function harness({ img = false } = {}) {
  const { build } = await import("vite");
  const solid = (await import("@solidjs/vite-plugin")).default;
  const srcDir = mkdtempSync(join(here, ".dlvoice-src-"));
  const outDir = mkdtempSync(join(tmpdir(), "pill-dlvoice-out-"));
  let server;
  let page;
  const close = async () => {
    await page?.close();
    await new Promise((r) => (server ? server.close(() => r()) : r()));
    for (const dir of [srcDir, outDir]) if (existsSync(dir)) rmSync(dir, { recursive: true, force: true });
  };
  const HELPERS = `
    window.__q = (sel) => window.__m.el.querySelector(sel);
    window.__text = (sel) => (window.__q(sel)?.textContent ?? "").replace(/\\s+/g, " ").trim();
    window.__btn = (label) => [...window.__m.el.querySelectorAll("button")].find((b) => b.textContent.replace(/\\s+/g, " ").trim() === label || b.getAttribute("aria-label") === label);
    true;
  `;
  let url = "";
  const open = async (flags = []) => {
    await page?.close();
    page = await openChrome(url, { flags, img });
    await page.until("window.__ready === true", 30_000);
    await page.run(HELPERS);
    return page;
  };
  try {
    writeFileSync(join(srcDir, "entry.tsx"), ENTRY);
    writeFileSync(join(srcDir, "index.html"), '<!doctype html><html data-mode="ink"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"></head><body style="margin:0;background:var(--u-ground)"><script type="module" src="./entry.tsx"></script></body></html>\n');
    await build({
      configFile: false,
      root: srcDir,
      logLevel: "warn",
      plugins: [solid()],
      define: { __PILL_APP_VERSION__: JSON.stringify("") },
      resolve: { alias: SYNC_ALIAS },
      worker: { format: "es" },
      build: { outDir, emptyOutDir: true, target: "es2022", sourcemap: false, minify: false },
    });
    const TYPES = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".css": "text/css", ".wasm": "application/wasm", ".woff2": "font/woff2", ".svg": "image/svg+xml" };
    server = createServer((req, res) => {
      const path = decodeURIComponent((req.url ?? "/").split("?")[0]);
      if (path === "/f/plan.md") return void res.writeHead(200, { "content-type": "text/markdown" }).end(PLAN);
      const file = join(outDir, path === "/" ? "index.html" : path.replace(/^\/+/, ""));
      if (!file.startsWith(outDir) || !existsSync(file)) return void res.writeHead(404).end();
      res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" }).end(readFileSync(file));
    });
    await new Promise((r) => server.listen(0, "127.0.0.1", r));
    url = `http://127.0.0.1:${server.address().port}/`;
    await open();
  } catch (e) {
    await close();
    throw e;
  }
  return { get page() { return page; }, open, close };
}
