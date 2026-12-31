// `[Deliverables Inline Editing]` (waves/active #26809) in a real headless Chrome: the Deliverable Surface built by Vite
// as the app builds it, under the app's own CSS, with the real CSV/TSV, Markdown and code adapters and a stand-in hub
// that keeps every save as a revision (as `deliverableSaveSink` + the view's read do) and offers the held edits back.
// Checked by behaviour, with real mouse, keyboard and touch input over CDP:
//
//   - CSV in the Side Panel: the cell bar shows the chosen cell's address and whole value; a double-click opens the
//     cell, typing and Return write it (on the file's own row under a sort), the bar and the cell are one draft; the
//     save lands by itself as rev 2 (CRLF, quoting and untouched rows byte for byte), the tray offers
//     "Your edits (rev 1 → 2)" and "Send updates to thread" sends one batch with `edits_from`;
//   - CSV Expanded: a typed key opens the cell, rows and a column added, Undo and Redo, Cmd/Ctrl+S; the tray at the
//     foot offers the edits; a phone's finger taps the chosen cell open; JSON stays view-only with its cell bar;
//   - Markdown: Preview | Edit, the edit rendered in Preview before any save, saved with the file's CRLF; code:
//     View | Edit, line numbers, Tab indents, saved; a conflict never overwrites (kept, Download my version, Discard).
//
// `INLINE_EDIT_SHOTS=<folder>` also keeps the 4-layer UI gate's layer 3 pictures: Desktop 1440×900 (Side Panel and
// Expanded), iPad landscape 1376×1032 and tablet portrait 834×1194 under a finger, and a phone 390×844 under a finger,
// each in Dark and Light.

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { MIXED, NOTES, ORDERS, PLAN, PRICING } from "./deliverables-inline-edit-fixtures.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { evalInSession } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src");
const J = JSON.stringify;
const SHOTS = process.env.INLINE_EDIT_SHOTS || "";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** A Chrome of the test's own (`CHROME`), driven over its DevTools socket, with real mouse, keys and touch. */
async function openChrome(url) {
  const chrome = process.env.CHROME;
  if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");
  const profile = await mkdtemp(join(tmpdir(), "pill-chrome-"));
  const proc = spawn(chrome, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--force-device-scale-factor=2", "--window-size=1440,900", ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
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
  const s = (method, params) => send(method, params, sessionId);
  await s("Runtime.enable");
  await s("Page.enable");
  await s("Page.navigate", { url });
  // The page's own exception keeps its details, with what the page said; a promise is held by the page till it
  // settles (evalInSession).
  const run = (expression) =>
    evalInSession(send, sessionId, expression).catch((e) => {
      if (e?.exceptionDetails) e.message += `\nthe page said: ${said.join("\n")}`;
      throw e;
    });
  const until = async (expression, ms = 10_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expression}\nthe page said: ${said.join("\n") || "(nothing)"}`);
      await sleep(50);
    }
  };
  /** The viewport: its size, a finger (coarse, no hover) or a mouse. */
  const device = async (width, height, finger) => {
    await s("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
    await s("Emulation.setTouchEmulationEnabled", finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    await s("Emulation.setEmulatedMedia", {
      features: finger
        ? [
            { name: "pointer", value: "coarse" },
            { name: "any-pointer", value: "coarse" },
            { name: "hover", value: "none" },
            { name: "any-hover", value: "none" },
          ]
        : [
            { name: "pointer", value: "fine" },
            { name: "any-pointer", value: "fine" },
            { name: "hover", value: "hover" },
            { name: "any-hover", value: "hover" },
          ],
    });
  };
  /** The middle of the first element `sel` matches, in the page's coordinates. */
  const mid = async (sel) => {
    const b = await until(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return null; e.scrollIntoView({ block: "nearest", inline: "nearest" }); const r = e.getBoundingClientRect(); return r.width > 0 ? { x: r.left + r.width / 2, y: r.top + r.height / 2 } : null; })()`);
    return b;
  };
  const click = async (sel, count = 1) => {
    const { x, y } = await mid(sel);
    await s("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
    for (let i = 1; i <= count; i++) {
      await s("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", buttons: 1, clickCount: i });
      await s("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", buttons: 0, clickCount: i });
    }
  };
  const tap = async (sel) => {
    const { x, y } = await mid(sel);
    await s("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
    await s("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await sleep(60);
  };
  const KEYS = { Enter: 13, Tab: 9, Escape: 27, Backspace: 8, ArrowDown: 40, ArrowUp: 38, ArrowLeft: 37, ArrowRight: 39, F2: 113 };
  /** A key, with `mods` (1 Alt, 2 Ctrl, 4 Meta, 8 Shift). A one-character key types its character. */
  const key = async (k, mods = 0) => {
    const code = KEYS[k] ?? k.toUpperCase().charCodeAt(0);
    const text = k.length === 1 && !(mods & 6) ? k : undefined;
    await s("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", key: k, code: k.length === 1 ? `Key${k.toUpperCase()}` : k, windowsVirtualKeyCode: code, modifiers: mods, ...(text ? { text } : {}) });
    await s("Input.dispatchKeyEvent", { type: "keyUp", key: k, windowsVirtualKeyCode: code, modifiers: mods });
  };
  const type = (text) => s("Input.insertText", { text });
  const shot = async (path, sel) => {
    const clip = sel ? await run(`(() => { const r = document.querySelector(${J(sel)}).getBoundingClientRect(); return { x: r.left, y: r.top, width: r.width, height: r.height, scale: 1 }; })()`) : undefined;
    const g = await s("Page.captureScreenshot", { format: "png", ...(clip ? { clip } : {}) });
    writeFileSync(path, Buffer.from(g.data, "base64"));
  };
  const close = async () => {
    ws.close();
    proc.kill("SIGKILL");
    await sleep(200);
    await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }).catch(() => {});
  };
  return { run, until, device, click, tap, key, type, shot, close, said };
}

const ENTRY = `import { render } from "@solidjs/web";
import { createMemo, createSignal, onCleanup } from "solid-js";
import ${J(resolve(SRC, "design/unified.css"))};
import ${J(resolve(SRC, "design/no-focus-outline.css"))};
import ${J(resolve(SRC, "deliverables/deliverables.css"))};
import ${J(resolve(SRC, "deliverables/adapters/adapters.css"))};
// The app's icons (\`main.tsx\` puts the sprite in the page): without it every icon tool here draws blank.
import sprite from ${J(`${resolve(SRC, "design/sprite.svg")}?raw`)};
document.body.insertAdjacentHTML("afterbegin", sprite);
import { DeliverableSurface } from ${J(resolve(SRC, "deliverables/DeliverableSurface.tsx"))};
import { DeliverableSaveConflict } from ${J(resolve(SRC, "deliverables/hostContext.ts"))};
import { dataGridAdapter } from ${J(resolve(SRC, "deliverables/adapters/DataGridAdapter.tsx"))};
import { codeAdapter, markdownAdapter } from ${J(resolve(SRC, "deliverables/adapters/CodeAndDocsAdapter.tsx"))};

const ME = { kind: "member", member: "mem_1" };
/**
 * Each adapter as the surface mounts it, its mounts and the save states it says written down (\`window.__events\`), so a
 * failure can say how the surface and the editor got there.
 */
const traced = (a: any) => ({
  ...a,
  Component: (p: any) => {
    const ev = ((window as any).__events ??= []);
    const at = () => Math.round(performance.now());
    ev.push({ e: "mount", rev: p.revision?.id, at: at() });
    onCleanup(() => ev.push({ e: "unmount", rev: p.revision?.id, at: at() }));
    const said = (s: any, d: any) => (ev.push({ e: "state", s, reset: !!d?.reset, at: at() }), p.onSaveStateChange(s, d));
    // Read through to the surface's own props (each read stays live), its save word written down on the way.
    const q = new Proxy(p, { get: (t: any, k) => (k === "onSaveStateChange" ? said : t[k]) });
    return a.Component(q);
  },
});
const ADAPTERS: any = { data: traced(dataGridAdapter), code: traced(codeAdapter), markdown: traced(markdownAdapter) };
/** Each mount is a file of its own (as each deliverable is on a hub): \`del_e1\`, \`del_e2\`… */
let mounts = 0;

/** A revision's sha256, as the hub keeps it. */
async function shaHex(b: Uint8Array): Promise<string> {
  const d = await crypto.subtle.digest("SHA-256", b);
  return [...new Uint8Array(d)].map((x) => x.toString(16).padStart(2, "0")).join("");
}

/**
 * The surface on one file, with a stand-in hub: each save is a revision made on the head it names (else a conflict),
 * read back before the save resolves (as the view's save does), and offered back as the member's held edits.
 */
function mount(o: any) {
  const el = document.createElement("div");
  el.className = "t-frame";
  el.innerHTML = '<div class="t-box" style="width:' + o.width + 'px;height:' + o.height + 'px;display:flex"><div class="t-host" style="flex:1;min-width:0;display:grid"></div></div>';
  document.body.append(el);
  const del = "del_e" + ++mounts;
  const enc = new TextEncoder();
  const revs: any[] = [{ id: "rev_1", seq: 1, bytes: o.bytes ? Uint8Array.from(o.bytes) : enc.encode(o.text) }];
  const urlOf = (r: any) => URL.createObjectURL(new Blob([r.bytes], { type: o.media }));
  const [rev, setRev] = createSignal<any>(revs[0]);
  // The head (the newest revision): the one in view unless an older one is picked (\`pick\`, Version history).
  const [head, setHead] = createSignal<string>(revs[0].id);
  const [fileUrl, setFileUrl] = createSignal(urlOf(revs[0]));
  const [edits, setEdits] = createSignal<any>(null);
  const log = { saves: [] as any[], calls: [] as any[], steer: [] as any[], fetches: 0, failed: 0 };
  const sink = {
    async save(blob: Blob, info: any) {
      const bytes = new Uint8Array(await blob.arrayBuffer());
      const head = revs[revs.length - 1];
      log.saves.push({ text: new TextDecoder("utf-8", { ignoreBOM: true }).decode(bytes), head3: [...bytes.slice(0, 3)], expectHead: info.expectHead, name: info.name, mediaType: info.mediaType, type: blob.type });
      await new Promise((r) => setTimeout(r, 60));
      // A save kept in flight until the test lets it go (\`__hold\`): what is typed meanwhile is typed meanwhile for sure.
      while ((window as any).__hold) await new Promise((r) => setTimeout(r, 5));
      // Someone else (an agent) commits a revision of exactly the same size first, then this save is refused: their
      // revision opens while the save is out, and must never be taken for the save's own.
      if ((window as any).__foreign) {
        (window as any).__foreign = false;
        const other = bytes.slice();
        const at = other.findIndex((b) => b >= 0x30 && b <= 0x39);
        other[at] = other[at] === 0x39 ? 0x30 : other[at] + 1;
        const f = { id: "rev_" + (revs.length + 1), seq: revs.length + 1, bytes: other, sha: await shaHex(other) };
        revs.push(f);
        setRev(f);
        setHead(f.id);
        setFileUrl(urlOf(f));
        await new Promise((r) => setTimeout(r, 120));
        throw new DeliverableSaveConflict();
      }
      if ((window as any).__conflict || info.expectHead !== head.id) throw new DeliverableSaveConflict();
      // A save that fails for a reason other than a conflict (the line dropped): said once, never retried by itself.
      if ((window as any).__fail) {
        (window as any).__fail = false;
        log.failed = (log.failed ?? 0) + 1;
        throw new Error("The hub couldn't be reached");
      }
      const r = { id: "rev_" + (revs.length + 1), seq: revs.length + 1, bytes, sha: await shaHex(bytes) };
      revs.push(r);
      // As the app's view does: the save answers first, and its revision reaches the surface a read later (\`lateRev\`).
      const land = () => {
        setRev(r);
        setHead(r.id);
        setFileUrl(urlOf(r));
      };
      if (o.lateRev) setTimeout(land, 60);
      else land();
      setEdits({ fromRevision: "rev_1", fromSeq: 1, toRevision: r.id, toSeq: r.seq, editRevisionIds: revs.slice(1).map((x) => x.id), headline: "Your edits (rev 1 → " + r.seq + ")" });
      return { version: r.id };
    },
  };
  const deliverable = createMemo(() => ({ id: del, name: o.name, media_type: o.media, source: { kind: "artifact", attachment: "att_e" }, scope: "owner", revision_count: revs.length, head_revision: head(), archived: false, created_at: 0, updated_at: 0, created_by: { kind: "hub" }, rev: 0, created_rev: 0 }));
  const revision = createMemo(() => ({ id: rev().id, deliverable: del, seq: rev().seq, state: "committed", parents: [], actor: ME, summary: "Edited in Pill", created_at: 0, byte_size: rev().bytes.length, ...(rev().sha ? { sha256: rev().sha } : {}) }));
  const send = async (name: string, args: any) => {
    log.calls.push({ name, args });
    await new Promise((r) => setTimeout(r, 20));
    if (name === "deliverable.note_send_batch") setEdits(null);
    return {};
  };
  // The surface, drawn into the host; \`again\` draws it anew on the same file (as reopening it within the minute does).
  const view = () => (
      <DeliverableSurface
        deliverable={deliverable() as any}
        revision={revision() as any}
        placement={o.placement}
        theme={o.theme}
        me={ME}
        notes={[]}
        thread="thr_a"
        sendCommand={send}
        adapter={ADAPTERS[o.kind]}
        edits={edits()}
        onEditsReturned={() => setEdits(null)}
        onSteer={o.steer ? async (t: string, a: any) => void log.steer.push({ t, a }) : undefined}
        saveSink={o.noSink ? null : sink}
        confirmDiscard={() => true}
        readOnly={!!o.readOnly}
        fileUrl={fileUrl()}
      />
  );
  let dispose = render(view, el.querySelector(".t-host") as HTMLElement);
  const again = () => {
    dispose();
    (el.querySelector(".t-host") as HTMLElement).replaceChildren();
    dispose = render(view, el.querySelector(".t-host") as HTMLElement);
    return true;
  };
  /** An older revision picked in Version history: in view, read only, its own bytes. */
  const pick = (id: string) => {
    const r = revs.find((x) => x.id === id);
    if (!r) return false;
    setRev(r);
    setFileUrl(urlOf(r));
    return true;
  };
  /**
   * Someone else's revision, in the app's own order: the record says the head moved at once, and the revision reaches
   * the surface a read later (its address is minted first), when \`foreignRead\` says so.
   */
  const foreignHead = async () => {
    const bytes = enc.encode("// theirs\\n" + o.text);
    const f = { id: "rev_" + (revs.length + 1), seq: revs.length + 1, bytes, sha: await shaHex(bytes) };
    revs.push(f);
    setHead(f.id);
    return true;
  };
  const foreignRead = () => pick(revs[revs.length - 1].id);
  return { el, del, log, revs, pick, foreignHead, foreignRead, again, dispose: () => (dispose(), el.remove()) };
}

(window as any).__t = { mount };
(window as any).__ready = true;
`;

const HELPERS = `
  window.__q = (sel) => window.__m.el.querySelector(sel);
  window.__qa = (sel) => [...window.__m.el.querySelectorAll(sel)];
  window.__text = (sel) => (window.__q(sel)?.textContent ?? "").replace(/\\s+/g, " ").trim();
  window.__btn = (label) => window.__qa("button").find((b) => b.textContent.replace(/\\s+/g, " ").trim() === label || b.getAttribute("aria-label") === label);
  window.__cell = (row, col) => window.__qa(".dla-grid-row").find((r) => r.querySelector(".dla-grid-num")?.textContent.trim() === String(row))?.querySelector('[aria-colindex="' + (col + 2) + '"]');
  true;
`;

async function harness() {
  const { build } = await import("vite");
  const solid = (await import("@solidjs/vite-plugin")).default;
  const srcDir = mkdtempSync(join(here, ".dlie-src-"));
  const outDir = mkdtempSync(join(tmpdir(), "pill-dlie-out-"));
  let server;
  let page;
  const close = async () => {
    await page?.close();
    await new Promise((r) => (server ? server.close(() => r()) : r()));
    for (const dir of [srcDir, outDir]) if (existsSync(dir)) rmSync(dir, { recursive: true, force: true });
  };
  try {
    writeFileSync(join(srcDir, "entry.tsx"), ENTRY);
    writeFileSync(join(srcDir, "index.html"), '<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"></head><body style="margin:0"><script type="module" src="./entry.tsx"></script></body></html>\n');
    await build({
      configFile: false,
      root: srcDir,
      logLevel: "warn",
      plugins: [solid()],
      define: { __PILL_APP_VERSION__: JSON.stringify("") },
      resolve: { alias: SYNC_ALIAS },
      build: { outDir, emptyOutDir: true, target: "es2022", sourcemap: false, minify: false },
    });
    const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".woff2": "font/woff2", ".wasm": "application/wasm" };
    server = createServer((req, res) => {
      const path = decodeURIComponent((req.url ?? "/").split("?")[0]);
      const file = join(outDir, path === "/" ? "index.html" : path.replace(/^\/+/, ""));
      if (!file.startsWith(outDir) || !existsSync(file)) return void res.writeHead(404).end();
      res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" }).end(readFileSync(file));
    });
    await new Promise((r) => server.listen(0, "127.0.0.1", r));
    page = await openChrome(`http://127.0.0.1:${server.address().port}/`);
    await page.until("window.__ready === true", 30_000);
    await page.run(HELPERS);
  } catch (e) {
    await close();
    throw e;
  }
  return { page, close };
}

// ------------------------------------------------------------------------------------------------ the files

const FILES = {
  csv: { kind: "data", name: "Regional orders.csv", media: "text/csv", text: ORDERS },
  md: { kind: "markdown", name: "Launch plan.md", media: "text/markdown", text: PLAN },
  /** Past `PREVIEW_MOST` (1 MiB): opens on its Source, the bar's word View, a Preview | Source row in the body. */
  mdLarge: { kind: "markdown", name: "Launch plan (archive).md", media: "text/markdown", text: PLAN.repeat(Math.ceil((1.25 * (1 << 20)) / PLAN.length)) },
  ts: { kind: "code", name: "pricing.ts", media: "text/typescript", text: PRICING },
  notes: { kind: "data", name: "Delivery notes.csv", media: "text/csv", text: NOTES },
  mixed: { kind: "data", name: "Gate notes.csv", media: "text/csv", text: MIXED },
  json: { kind: "data", name: "orders.json", media: "application/json", text: J([{ id: "a1", region: "Gulf", note: "x".repeat(300) }, { id: "a2", region: "Levant", note: "short" }]) },
};

// ------------------------------------------------------------------------------------------------ the tests

describe("[Deliverables Inline Editing] CSV/TSV, Markdown and code edit and send back, in Chrome", () => {
  let page;
  let h;
  before(async () => {
    h = await harness();
    page = h.page;
  });
  after(async () => {
    await page?.run(`(window.__m?.dispose(), true)`).catch(() => {});
    await h?.close();
  });
  /** A file on the surface: `f` one of FILES, at `placement`, `width` × `height`, in `theme`. */
  const mount = async (f, o) => {
    await page.run(`(document.documentElement.toggleAttribute("data-mode", false), ${o.theme === "light" ? `document.documentElement.setAttribute("data-mode", "paper")` : "0"}, true)`);
    await page.run(`(window.__events = [], window.__foreign = false, window.__conflict = false, window.__fail = false, window.__hold = false, window.__m?.dispose(), window.__m = __t.mount(${J({ ...f, theme: "dark", ...o })}), true)`);
  };
  const saves = () => page.run(`__m.log.saves`);
  /** Waits for `expr`; when it never holds, says how the surface stood (its word, the mode pressed, what is drawn). */
  const settled = async (expr, ms = 10_000) => {
    try {
      return await page.until(expr, ms);
    } catch (e) {
      const state = await page.run(`({ events: window.__events, word: __text(".dlv-save"), revs: __m.revs.length, saves: __m.log.saves.length, editor: !!__q(".dla-ed-text"), code: !!__q(".dla-code-host, .dla-plain"), md: !!__q(".dla-md-body"), editing: __q(".dla")?.dataset.editing ?? null, modes: __qa("button[aria-pressed]").map((b) => (b.getAttribute("aria-label") || b.textContent.trim()) + ":" + b.getAttribute("aria-pressed")), wait: __text(".dla-wait"), notice: __text(".dla-notice, .dlv-notice"), cellEditor: __q("textarea.dla-grid-in")?.value ?? null, chosen: __text(".dla-cellbar-at") })`).catch((x) => String(x));
      throw new Error(`${e.message}\nstate: ${J(state)}`);
    }
  };
  /** Every save sent has landed as a revision, and the editor's last word is saved. */
  const LANDED = `__m.log.saves.length > 0 && __m.revs.length === __m.log.saves.length + 1 && window.__events.at(-1)?.e === "state" && window.__events.at(-1)?.s === "saved"`;
  /** The text typed a key at a time, as a hand does (never put in whole). */
  const keys = async (text) => {
    for (const c of text) await page.key(c);
  };
  /** Edit opened, the keyboard in the editor at its very start, the element marked so a remount is seen. */
  const editFromTop = async () => {
    await page.until(`!!__btn("Edit")`, 15_000);
    await page.run(`(__btn("Edit").click(), true)`);
    await page.until(`!!__q(".dla-ed-text") && __q(".dla-ed-text").value.length > 0`);
    await page.run(`((() => { const t = __q(".dla-ed-text"); t.dataset.probe = "same"; t.focus(); t.setSelectionRange(0, 0); })(), true)`);
  };
  /** The editor's text up to the file's own, and whether it is still the element typed in, with the keyboard. */
  const typed = (file) => page.run(`(() => { const t = __q(".dla-ed-text"); const at = t?.value.indexOf(${J(file.replace(/\r\n/g, "\n"))}); return { typed: at >= 0 ? t.value.slice(0, at) : null, same: t?.dataset.probe === "same", focused: document.activeElement === t }; })()`);
  const batches = () => page.run(`__m.log.calls.filter((c) => c.name === "deliverable.note_send_batch").map((c) => c.args)`);

  test("CSV in the Side Panel: cell bar, double-click edit, autosave as rev 2, tray, Send updates to thread", async () => {
    await page.device(1440, 900, false);
    await mount(FILES.csv, { placement: "panel", width: 520, height: 900 });
    await page.until(`!!__cell(3, 1)`, 15_000);
    // The cell bar: placeholder, then the chosen cell's address and whole value.
    assert.equal(await page.run(`__q(".dla-cellbar-in").placeholder`), "Select a cell");
    await page.click(`.dla-grid-row:nth-child(3) [aria-colindex="8"]`);
    await settled(`__text(".dla-cellbar-at") === "G4 Note"`);
    assert.equal(await page.run(`__q(".dla-cellbar-in").value`), "Rush, ship by Friday", "the whole value, unquoted");
    // Icons, not word pills; the row tools there because this file edits.
    const tools = await page.run(`__qa(".dla-tools-end button").map((b) => ({ label: b.getAttribute("aria-label"), words: b.textContent.trim(), svg: !!b.querySelector("svg") }))`);
    assert.deepEqual(tools.map((t) => t.label), ["Copy cell", "Copy row", "Add row", "Delete row", "Add column", "Rename column"]);
    assert.ok(tools.every((t) => t.words === "" && t.svg), J(tools));
    assert.equal(await page.run(`__qa(".dla-facts > span").map((x) => x.textContent.trim()).join(" · ")`), "60 rows · 7 columns");

    // Sorted by Region (descending), the first row shown is not the file's first: the edit lands on the file's own row.
    // Two single presses (two real ones in quick succession are a double-click, which renames the column).
    await page.run(`(__q('.dla-grid-h[aria-colindex="3"]').click(), true)`);
    await page.until(`__q('.dla-grid-h[aria-colindex="3"]').getAttribute("aria-sort") === "ascending"`);
    await page.run(`(__q('.dla-grid-h[aria-colindex="3"]').click(), true)`);
    await page.until(`__q('.dla-grid-h[aria-colindex="3"]').getAttribute("aria-sort") === "descending"`);
    const first = await page.run(`__qa(".dla-grid-row")[0].querySelector(".dla-grid-num").textContent.trim()`);
    assert.notEqual(first, "1");
    await page.click(`.dla-grid-row:nth-child(1) [aria-colindex="6"]`, 2);
    await page.until(`!!__q(".dla-grid-c[data-editing] textarea.dla-grid-in")`);
    assert.equal(await page.run(`document.activeElement === __q("textarea.dla-grid-in")`), true, "the cell's own field has the keyboard");
    await page.run(`(() => { const i = __q("textarea.dla-grid-in"); i.select(); return true; })()`);
    await page.type("77");
    // The bar is the same draft.
    await page.until(`__q(".dla-cellbar-in").value === "77"`);
    await page.key("Enter");
    await page.until(`!__q(".dla-grid-c[data-editing]")`);
    assert.equal(await page.run(`__cell(${first}, 4).textContent.trim()`), "77", "written to the file's own row");
    // Unsaved first, then saved by itself a moment later as rev 2.
    await page.until(`__m.log.saves.length === 1`, 6_000);
    await page.until(`__text(".dlv-tray-summary") === "Your edits (rev 1 → 2)"`, 6_000);
    const [s1] = await saves();
    assert.equal(s1.expectHead, "rev_1");
    assert.equal(s1.name, "Regional orders.csv");
    const want = ORDERS.split("\r\n");
    want[Number(first)] = want[Number(first)].split(",").map((v, i) => (i === 4 ? "77" : v)).join(",");
    assert.equal(s1.text, want.join("\r\n"), "CRLF kept, the quoted note untouched, one record changed");
    // The next revision opens where the person was: the same sort, and no new read of the file.
    await settled(`__q('.dla-grid-h[aria-colindex="3"]')?.getAttribute("aria-sort") === "descending"`);
    // Send updates to thread: one batch with the edits.
    assert.equal(await page.run(`__text(".dlv-tray-foot .dlv-btn.is-primary")`), "Send updates to thread");
    await page.run(`(__btn("Send updates to thread").click(), true)`);
    await page.until(`__m.log.calls.some((c) => c.name === "deliverable.note_send_batch")`);
    assert.deepEqual(await batches(), [{ deliverable: await page.run("__m.del"), notes: [], thread: "thr_a", edits_from: "rev_1" }]);
  });

  test("CSV in the Side Panel: the tool row under 880px is in place as the grid first draws (nothing moves it after)", async () => {
    await page.device(1440, 900, false);
    // A cold load (the real hub's first open): the file is read before any ResizeObserver says its first size. Each
    // observer made here hears its first size 400ms late, so the grid draws before the surface's observer has spoken.
    // As the grid's first row goes in (before any paint): where the edit tools stand and where the body starts.
    // The last test's frame goes first, so its grid row is never taken for this one's.
    await page.run(`(window.__m?.dispose(), window.__m = null, true)`);
    await page.run(`(() => {
      window.__RO = window.ResizeObserver;
      window.ResizeObserver = class extends window.__RO {
        constructor(cb) {
          let first = true;
          super((entries, ro) => (first ? ((first = false), setTimeout(() => cb(entries, ro), 400)) : cb(entries, ro)));
        }
      };
      window.__first = null;
      const mo = (window.__mo = new MutationObserver(() => {
        const row = document.querySelector(".t-frame .dla-grid-row");
        if (!row || window.__first) return;
        mo.disconnect();
        const body = document.querySelector(".t-frame .dlv-body");
        window.__first = { inRow: !!document.querySelector(".t-frame .dlv-tool-row .dlv-tools [aria-label='Undo']"), body: Math.round(body.getBoundingClientRect().top), row: Math.round(row.getBoundingClientRect().top) };
      }));
      mo.observe(document.body, { childList: true, subtree: true });
      return true;
    })()`);
    try {
      await mount(FILES.csv, { placement: "panel", width: 520, height: 900 });
      await page.until(`!!window.__first && !!__cell(3, 1)`, 15_000);
      // Past every late first size (each observer's, the grid's own included).
      await sleep(700);
      const first = await page.run(`window.__first`);
      const now = await page.run(`({ body: Math.round(__q(".dlv-body").getBoundingClientRect().top), row: Math.round(__q(".dla-grid-row").getBoundingClientRect().top) })`);
      assert.equal(first.inRow, true, `the edit tools stand in the row under the bar from the first draw: ${J(first)}`);
      assert.deepEqual({ body: first.body, row: first.row }, now, "nothing above the grid moved after it first drew");
      // And a press measured on G4 still lands on G4.
      await page.click(`.dla-grid-row:nth-child(3) [aria-colindex="8"]`);
      await settled(`__text(".dla-cellbar-at") === "G4 Note"`);
    } finally {
      await page.run(`(window.__mo?.disconnect(), window.__mo = null, window.__RO && (window.ResizeObserver = window.__RO), true)`);
    }
  });

  test("Send updates to thread saves a draft still open first (flush), then sends", async () => {
    await page.device(1440, 900, false);
    await mount(FILES.csv, { placement: "panel", width: 520, height: 900 });
    await page.until(`!!__cell(2, 1)`, 15_000);
    await page.click(`.dla-grid-row:nth-child(2) [aria-colindex="3"]`);
    // The bar takes the typing: Shift+Return would be a line end; Return writes it.
    await page.click(`.dla-cellbar-in`);
    await page.run(`(() => { const b = __q(".dla-cellbar-in"); b.select(); return true; })()`);
    await page.type("Gulf North");
    await page.until(`__q("textarea.dla-grid-in")?.value === "Gulf North"`);
    // A draft still open is an edit waiting: instant auto-save says nothing in the bar (no Unsaved word, no dot).
    assert.equal(await page.run(`__text(".dlv-save")`), "");
    assert.equal(await page.run(`!!__q(".dlv-save.is-unsaved") && getComputedStyle(__q(".dlv-save.is-unsaved"), "::before").content !== "none"`), false, "no unsaved dot");
    // The tray needs a held range to offer Send: make one with a first save, then leave a draft open and send.
    await page.key("Enter");
    await page.until(`!!__q(".dlv-tray-foot")`, 6_000);
    // The saved revision has been taken in place (no remount) before the next cell is opened.
    await page.until(`__m.log.saves.length === 1 && __text(".dlv-save") === ""`, 6_000);
    await sleep(300);
    await page.click(`.dla-grid-row:nth-child(4) [aria-colindex="3"]`, 2);
    await page.until(`!!__q("textarea.dla-grid-in")`);
    await page.type("x");
    await page.run(`(__btn("Send updates to thread").click(), true)`);
    await page.until(`__m.log.calls.some((c) => c.name === "deliverable.note_send_batch")`, 8_000);
    const s = await saves();
    assert.equal(s.length, 2);
    assert.equal(s[1].expectHead, "rev_2", "the second save stands on the first");
    assert.match(s[1].text.split("\r\n")[4], /^SO-1043,[^,]*x,/, "the open draft went in before the send");
    assert.deepEqual(await batches(), [{ deliverable: await page.run("__m.del"), notes: [], thread: "thr_a", edits_from: "rev_1" }]);
  });

  test("CSV Expanded: a typed key opens the cell; rows and a column added; Undo and Redo; Cmd/Ctrl+S; the tray offers the edits", async () => {
    await page.device(1440, 900, false);
    await mount(FILES.csv, { placement: "fullpage", width: 1440, height: 900, steer: true });
    await page.until(`!!__cell(1, 0)`, 15_000);
    await page.click(`.dla-grid-row:nth-child(1) [aria-colindex="3"]`);
    await page.key("Q");
    await page.until(`__q("textarea.dla-grid-in")?.value === "Q"`);
    await page.type("atar");
    await page.key("Tab");
    await page.until(`__text(".dla-cellbar-at") === "C2 Country"`, 4_000);
    assert.equal(await page.run(`__cell(1, 1).textContent.trim()`), "Qatar");
    // Add row under the chosen one, a column at the end (named, its header open to rename), then undo the column.
    await page.run(`(__btn("Add row").click(), true)`);
    await page.until(`__qa(".dla-grid-row").length > 0 && __qa(".dla-facts > span").map((x) => x.textContent.trim()).join(" · ").startsWith("61 rows")`);
    await page.run(`(__btn("Add column").click(), true)`);
    await page.until(`!!__q(".dla-grid-h-edit textarea")`);
    await page.type(" (EUR)");
    await page.key("Enter");
    await page.until(`__qa(".dla-facts > span").map((x) => x.textContent.trim()).join(" · ") === "61 rows · 8 columns"`);
    assert.ok(await page.run(`__qa(".dla-grid-h").some((h) => h.textContent.trim() === "Column 8 (EUR)")`));
    await page.run(`(__btn("Undo").click(), true)`);
    await page.run(`(__btn("Undo").click(), true)`);
    await page.until(`__qa(".dla-facts > span").map((x) => x.textContent.trim()).join(" · ") === "61 rows · 7 columns"`);
    await page.run(`(__btn("Redo").click(), true)`);
    await page.until(`__qa(".dla-facts > span").map((x) => x.textContent.trim()).join(" · ") === "61 rows · 8 columns"`);
    // Cmd/Ctrl+S saves at once; Undo reached past any save made by itself on the way (the edit kept its undo).
    await page.key("s", 2);
    await page.until(`__m.log.saves.length >= 1 && __text(".dlv-save") !== "Unsaved" && __text(".dlv-save") !== "Saving"`, 6_000);
    const s1 = (await saves()).at(-1);
    const lines = s1.text.split("\r\n");
    assert.equal(lines[0], "Order,Region,Country,Product,Units,Unit price,Note,Column 8");
    assert.equal(lines[1], "SO-1040,Qatar,AE,Pill Studio,3,120,Renewal,");
    assert.equal(lines[2], ",,,,,,,", "the row added, as wide as the file");
    assert.equal(lines[4], 'SO-1042,Maghreb,MA,Pill Node,17,75,"Rush, ship by Friday",', "untouched, widened by one empty cell");
    // The tray at the foot offers the held edits (no field of its own: #38561).
    await page.until(`__text(".dlv-foot .dlv-tray-summary").startsWith("Your edits (rev 1 → ")`, 6_000);
    assert.equal(await page.run(`__q(".dlv-foot .dlv-tray-foot .dlv-btn.is-primary")?.getAttribute("aria-label")`), "Send updates to thread");
    assert.equal(await page.run(`!!__q(".dlv-steer-foot, .dlv-steer")`), false, "no Steer field");
  });

  test("a phone: the finger taps the chosen cell open, the bar and the tray fit; JSON and a card stay view-only", async () => {
    await page.device(390, 844, true);
    await mount(FILES.csv, { placement: "mobile", width: 390, height: 844, steer: true });
    await page.until(`!!__cell(1, 0)`, 15_000);
    // The tools are icons: each draws the sprite's glyph (the pictures below are of these, never of blank buttons).
    // No Save: every edit saves itself.
    assert.equal(await page.run(`!!__btn("Save") || !!__q(".dlv-save-tool")`), false);
    for (const label of ["Undo", "Redo"]) {
      const drawn = await page.run(`(() => { const u = __btn(${J(label)})?.querySelector("svg use"); const id = (u?.getAttribute("href") ?? "").slice(1); return !!id && !!document.getElementById(id); })()`);
      assert.equal(drawn, true, `${label} draws its glyph`);
    }
    await page.tap(`.dla-grid-row:nth-child(1) [aria-colindex="3"]`);
    await page.until(`__text(".dla-cellbar-at") === "B2 Region"`);
    assert.equal(await page.run(`!!__q("textarea.dla-grid-in")`), false, "a first tap chooses");
    await page.tap(`.dla-grid-row:nth-child(1) [aria-colindex="3"]`);
    await page.until(`document.activeElement === __q("textarea.dla-grid-in")`);
    await page.run(`(__q("textarea.dla-grid-in").select(), true)`);
    await page.type("Khaleej");
    await page.key("Enter");
    await page.until(`__m.log.saves.length === 1`, 6_000);
    // Finger-sized: the icon tools and the bar 44px.
    const sizes = await page.run(`({ tools: __qa(".dla-tools-end .dla-tool").map((b) => Math.round(b.getBoundingClientRect().height)), bar: Math.round(__q(".dla-cellbar-in").getBoundingClientRect().height), font: getComputedStyle(__q(".dla-cellbar-in")).fontSize, tap: getComputedStyle(__q(".dla-tools-end .dla-tool")).webkitTapHighlightColor })`);
    assert.ok(sizes.tools.every((x) => x >= 44), J(sizes));
    assert.ok(sizes.bar >= 44, J(sizes));
    assert.equal(sizes.font, "13px", "the code face's own size, never blown up to 16px");
    assert.equal(sizes.tap, "rgba(0, 0, 0, 0)");
    await page.until(`__q(".dlv-foot .dlv-tray-foot .dlv-btn.is-primary")?.getAttribute("aria-label") === "Send updates to thread"`, 6_000);
    // JSON: the cell bar reads the whole value, read-only; no edit tools, no Save.
    await page.device(1440, 900, false);
    await mount(FILES.json, { placement: "panel", width: 520, height: 900 });
    await page.until(`!!__cell(1, 0)`, 15_000);
    await page.click(`.dla-grid-row:nth-child(1) [aria-colindex="4"]`);
    await page.until(`__q(".dla-cellbar-in").value.length === 300`);
    assert.equal(await page.run(`__q(".dla-cellbar-in").readOnly`), true);
    assert.equal(await page.run(`!!__btn("Add row") || !!__btn("Save")`), false);
    // A CSV with no way to save (read-only here): view only, nothing to save.
    await mount(FILES.csv, { placement: "panel", width: 520, height: 900, readOnly: true });
    await page.until(`!!__cell(1, 0)`, 15_000);
    await page.click(`.dla-grid-row:nth-child(1) [aria-colindex="3"]`, 2);
    await sleep(200);
    assert.equal(await page.run(`!!__q("textarea.dla-grid-in") || !!__btn("Save")`), false);
  });

  test("Markdown: Preview | Edit; the edit rendered in Preview before any save; saved with the file's CRLF", async () => {
    await page.device(1440, 900, false);
    await mount(FILES.md, { placement: "fullpage", width: 1440, height: 900, steer: true });
    await page.until(`!!__q(".dla-md-body h1")`, 15_000);
    assert.equal(await page.run(`__btn("Preview").getAttribute("aria-pressed")`), "true");
    await page.run(`(__btn("Edit").click(), true)`);
    await page.until(`document.activeElement === __q(".dla-ed-text")`);
    await page.until(`__q(".dla-ed-text").value === ${J(PLAN.replace(/\r\n/g, "\n"))}`);
    await page.run(`(() => { const t = __q(".dla-ed-text"); const at = t.value.indexOf("## Owners"); t.setSelectionRange(at, at); return true; })()`);
    await page.type("## Budget\n\nHeld at 40,000.\n\n");
    // Preview draws the editor's text as it stands (saved or not): the new heading at once.
    await page.run(`(__btn("Preview").click(), true)`);
    await page.until(`[...__qa(".dla-md-body h2")].some((h) => h.textContent.trim() === "Budget")`);
    // Undo in Edit, then Redo: one step each.
    await page.run(`(__btn("Edit").click(), true)`);
    await page.until(`!!__q(".dla-ed-text")`);
    await page.key("z", 2);
    await page.until(`!__q(".dla-ed-text").value.includes("## Budget")`);
    await page.key("z", 2 | 8);
    await page.until(`__q(".dla-ed-text").value.includes("## Budget")`);
    await page.key("s", 2);
    const want = PLAN.replace("## Owners", "## Budget\r\n\r\nHeld at 40,000.\r\n\r\n## Owners");
    await page.until(`__m.log.saves.at(-1)?.text === ${J(want)}`, 6_000);
    assert.ok((await saves()).every((x) => x.name === "Launch plan.md" && x.mediaType === "text/markdown"));
    await page.until(`__text(".dlv-foot .dlv-tray-summary").startsWith("Your edits (rev 1 → ")`, 6_000);
    // The next revision reopens in Edit, where the caret was.
    await settled(`!!__q(".dla-ed-text") && __q(".dla-ed-text").value.includes("## Budget")`);
  });

  test("code: View | Edit, line numbers, Tab indents, Return keeps the indent; a conflict is never overwritten", async () => {
    await page.device(1440, 900, false);
    await mount(FILES.ts, { placement: "panel", width: 520, height: 900 });
    await page.until(`!!__btn("Edit")`, 15_000);
    assert.equal(await page.run(`__btn("View").getAttribute("aria-pressed")`), "true");
    await page.run(`(__btn("Edit").click(), true)`);
    await page.until(`!!__q(".dla-ed-gutter pre")`);
    assert.equal(await page.run(`__q(".dla-ed-gutter pre").textContent.split("\\n").length`), PRICING.split("\n").length);
    await page.run(`(() => { const t = __q(".dla-ed-text"); const at = t.value.indexOf("];"); t.setSelectionRange(at, at); return true; })()`);
    await page.key("Tab");
    await page.type('{ name: "Scale", seats: 50, monthly: 399 },');
    await page.key("Enter");
    const v = await page.run(`__q(".dla-ed-text").value`);
    assert.match(v, /\n {2}\{ name: "Scale", seats: 50, monthly: 399 \},\n {2}\];/, "indented, and Return kept it");
    await page.key("Backspace");
    await page.key("Backspace");
    const want = PRICING.replace("];", '  { name: "Scale", seats: 50, monthly: 399 },\n];');
    // Landed, not only sent (the save is written down as it is sent, 60ms before it lands): its revision made, the word
    // saved. Armed any sooner, the conflict below would refuse this save rather than the next.
    await settled(`__m.log.saves.at(-1)?.text === ${J(want)} && ${LANDED}`, 6_000);
    const landed = (await saves()).length;
    // Someone else's save meanwhile: the next save is a conflict, said once, the edits kept.
    await page.run(`(window.__conflict = true, true)`);
    await page.run(`(() => { const t = __q(".dla-ed-text"); t.focus(); t.setSelectionRange(0, 0); return true; })()`);
    await page.type("// v2\n");
    await page.key("s", 2);
    await page.until(`!!__q(".dla-edit-notice[role=alert]")`, 4_000);
    assert.match(await page.run(`__text(".dla-edit-notice")`), /A newer version was saved meanwhile/);
    assert.equal(await page.run(`__text(".dlv-save")`), "Conflict");
    assert.equal((await saves()).length, landed + 1, "the save refused is the one after the save that landed");
    assert.equal(await page.run(`__q(".dla-ed-text").value.startsWith("// v2")`), true, "kept here");
    assert.ok(await page.run(`!!__btn("Download my version") && !!__btn("Discard edits")`));
    await page.run(`(__btn("Discard edits").click(), true)`);
    await page.until(`!__q(".dla-edit-notice") && !__q(".dla-ed-text")?.value.startsWith("// v2")`);
  });

  // What is typed around a save never goes missing, whichever way the save ends: on every surface the text editor opens on.
  for (const [where, f, o, w, h_, finger] of [
    ["desktop, code in the Side Panel", FILES.ts, { placement: "panel", width: 520, height: 900 }, 1440, 900, false],
    ["iPad, code Expanded", FILES.ts, { placement: "fullpage", width: 834, height: 1194 }, 834, 1194, true],
    ["phone, Markdown", FILES.md, { placement: "mobile", width: 390, height: 844 }, 390, 844, true],
  ]) {
    test(`typing on as a save is refused drops nothing: ${where}`, async () => {
      await page.device(w, h_, finger);
      await mount(f, o);
      await editFromTop();
      await page.run(`(window.__hold = true)`);
      await keys("one ");
      await page.until(`__m.log.saves.length === 1`, 6_000);
      await keys("two ");
      // Refused while the person types on, the keyboard never lifted.
      await page.run(`(window.__conflict = true, window.__hold = false, true)`);
      await settled(`!!__q(".dla-edit-notice[role=alert]") && __text(".dlv-save") === "Conflict"`, 6_000);
      await keys("three ");
      await page.type("four ");
      assert.deepEqual(await typed(f.text), { typed: "one two three four ", same: true, focused: true }, "every word typed before, during and after the refusal");
      // Kept, never sent over the newer version; Undo and Redo are still the editor's own.
      await sleep(1_000);
      await page.key("s", 2);
      await sleep(200);
      assert.equal((await saves()).length, 1, "nothing is sent while the conflict stands");
      assert.equal(await page.run(`__text(".dlv-save")`), "Conflict");
      await page.key("z", 2);
      assert.doesNotMatch((await typed(f.text)).typed, /four/);
      await page.key("z", 2 | 8);
      assert.equal((await typed(f.text)).typed, "one two three four ");
      // Download my version is the text as it stands now, the words typed after the refusal with it.
      const mine = await page.run(`(async () => {
        const make = URL.createObjectURL, press = HTMLAnchorElement.prototype.click;
        let blob = null;
        URL.createObjectURL = (b) => ((blob = b), make.call(URL, b));
        HTMLAnchorElement.prototype.click = function () {};
        try { __btn("Download my version").click(); } finally { URL.createObjectURL = make; HTMLAnchorElement.prototype.click = press; }
        return blob && (await blob.text());
      })()`);
      assert.equal(mine, "one two three four " + f.text);
      // Discard still drops them all, and the editor opens on the file as read.
      await page.run(`(__btn("Discard edits").click(), true)`);
      await page.until(`!__q(".dla-edit-notice")`);
      await settled(`__q(".dla-ed-text")?.value === ${J(f.text.replace(/\r\n/g, "\n"))}`);
    });
  }

  test("typing on as a save lands drops nothing: the words go in the one save that follows", async () => {
    await page.device(1440, 900, false);
    await mount(FILES.ts, { placement: "panel", width: 520, height: 900, lateRev: true });
    await editFromTop();
    await page.run(`(window.__hold = true)`);
    await keys("one ");
    await page.until(`__m.log.saves.length === 1`, 6_000);
    await keys("two ");
    await page.run(`(window.__hold = false, true)`);
    await keys("three ");
    await settled(`__m.log.saves.at(-1).text === ${J("one two three " + PRICING)} && ${LANDED}`, 8_000);
    assert.deepEqual(await typed(PRICING), { typed: "one two three ", same: true, focused: true });
    const all = await saves();
    assert.deepEqual(all.map((s) => s.expectHead), all.map((_, i) => `rev_${i + 1}`), "each save stands on the one before");
    assert.equal(await page.run(`!!__q(".dla-edit-notice")`), false);
  });

  test("typing on as someone else's revision arrives (the head first, its bytes a read later) drops nothing", async () => {
    await page.device(1440, 900, false);
    await mount(FILES.ts, { placement: "fullpage", width: 1440, height: 900 });
    await editFromTop();
    // Any save from here on is refused (theirs came first), so a slow run never lands one of its own before it.
    await page.run(`(window.__conflict = true)`);
    await keys("one ");
    await page.run(`__m.foreignHead()`);
    // The record's head has moved; the revision in view is still the one edited.
    await keys("two ");
    assert.deepEqual(await typed(PRICING), { typed: "one two ", same: true, focused: true }, "typed while the newer revision is read");
    await page.run(`__m.foreignRead()`);
    await keys("three ");
    await settled(`__text(".dlv-save") === "Conflict"`, 6_000);
    await keys("four ");
    assert.deepEqual(await typed(PRICING), { typed: "one two three four ", same: true, focused: true });
    assert.deepEqual(await page.run(`__m.revs.map((r) => r.id)`), ["rev_1", "rev_2"], "theirs is never overwritten");
  });

  test("an older revision picked while edits wait, the head someone else's: typing goes on, and Discard edits opens it read only", async () => {
    await page.device(1440, 900, false);
    await mount(FILES.ts, { placement: "fullpage", width: 1440, height: 900 });
    await editFromTop();
    // Rev 2 is this mount's own save, and the revision the next edits are made on.
    await keys("one ");
    await settled(`__m.log.saves.at(-1)?.text === ${J("one " + PRICING)} && ${LANDED}`, 6_000);
    const base = await page.run(`__m.revs.at(-1).id`);
    const landed = (await saves()).length;
    await page.run(`(window.__conflict = true)`);
    await keys("two ");
    // Rev 3 is someone else's; then Rev 1 is picked in Version history, over the edits that wait.
    await page.run(`__m.foreignHead()`);
    await page.run(`__m.pick("rev_1")`);
    await keys("three ");
    assert.deepEqual(await typed(PRICING), { typed: "one two three ", same: true, focused: true }, "typed over the pick");
    await settled(`__text(".dlv-save") === "Conflict"`, 6_000);
    const sent = (await saves()).slice(landed);
    assert.deepEqual(sent.map((s) => s.expectHead), [base], "the one save tried names the revision the edits were made on");
    // The edits let go, the picked revision opens on its own bytes, read only as any older one.
    await page.run(`(__btn("Discard edits").click(), true)`);
    await settled(`!__q(".dla-edit-notice") && /Read-only/.test(__text(".dlv-save")) && !__q("[data-probe=same]")`, 6_000);
    assert.equal((await saves()).length, landed + 1, "nothing more is sent");
  });

  test("CSV: a value being typed in the cell bar as a save is refused is kept", async () => {
    await page.device(1440, 900, false);
    await mount(FILES.csv, { placement: "panel", width: 520, height: 900 });
    await page.until(`!!__cell(3, 1)`, 15_000);
    await page.run(`(window.__hold = true)`);
    await page.click(`.dla-grid-row:nth-child(2) [aria-colindex="3"]`, 2);
    await page.until(`document.activeElement === __q("textarea.dla-grid-in")`);
    await page.run(`(__q("textarea.dla-grid-in").select(), true)`);
    await page.type("Gulf North");
    await page.key("Enter");
    await page.until(`__m.log.saves.length === 1`, 6_000);
    // The next cell's value, typed in the bar while that save is out.
    await page.click(`.dla-cellbar-in`);
    await page.run(`(__q(".dla-cellbar-in").select(), true)`);
    await keys("one ");
    await page.run(`(window.__conflict = true, window.__hold = false, true)`);
    await settled(`!!__q(".dla-edit-notice[role=alert]")`, 6_000);
    await keys("two");
    assert.equal(await page.run(`__q(".dla-cellbar-in").value`), "one two");
    await page.key("Enter");
    await page.until(`!__q("textarea.dla-grid-in")`);
    assert.equal(await page.run(`__cell(3, 1).textContent.trim()`), "one two", "written to its cell, kept with the edits");
    assert.equal((await saves()).length, 1);
  });

  test("P1-1: someone else's same-size revision landing during a save is never taken for it; the edits stay, in conflict", async () => {
    await page.device(1440, 900, false);
    await mount(FILES.ts, { placement: "fullpage", width: 1440, height: 900 });
    await page.until(`!!__btn("Edit")`, 15_000);
    await page.run(`(__btn("Edit").click(), true)`);
    await page.until(`!!__q(".dla-ed-text") && __q(".dla-ed-text").value.length > 0`);
    await page.run(`(window.__foreign = true, (() => { const t = __q(".dla-ed-text"); t.focus(); t.setSelectionRange(0, 0); })(), true)`);
    await page.type("// mine\n");
    await page.key("s", 2);
    await settled(`!!__q(".dla-edit-notice[role=alert]")`, 8_000);
    // The member's text is still here, unsaved, never the agent's revision shown as theirs.
    assert.equal(await page.run(`__q(".dla-ed-text")?.value.startsWith("// mine")`), true, "the edits are kept");
    assert.equal(await page.run(`__text(".dlv-save")`), "Conflict");
    const revs = await page.run(`__m.revs.map((r) => r.id)`);
    assert.deepEqual(revs, ["rev_1", "rev_2"], "only the agent's revision was made");
    assert.ok(await page.run(`!!__btn("Download my version") && !!__btn("Discard edits")`));
  });

  test("instant auto-save: the editor is never remounted by its own save; caret, focus and undo stay; undo past it saves again", async () => {
    await page.device(1440, 900, false);
    await mount(FILES.ts, { placement: "fullpage", width: 1440, height: 900 });
    await page.until(`!!__btn("Edit")`, 15_000);
    await page.run(`(__btn("Edit").click(), true)`);
    await page.until(`!!__q(".dla-ed-text") && __q(".dla-ed-text").value.length > 0`);
    // Marked: the same element after the save is the same mount.
    await page.run(`(__q(".dla-ed-text").dataset.probe = "same", (() => { const t = __q(".dla-ed-text"); t.focus(); t.setSelectionRange(0, 0); })(), true)`);
    await page.type("// one\n");
    // No Save tool, no word while it waits or lands.
    assert.equal(await page.run(`!!__btn("Save") || !!__q(".dlv-save-tool")`), false);
    assert.equal(await page.run(`__text(".dlv-save")`), "");
    // Saved by itself ~700ms after the last key, as rev 2, taken in place.
    await page.until(`__m.log.saves.length === 1 && __m.revs.length === 2`, 4_000);
    await sleep(400);
    assert.equal(await page.run(`__q(".dla-ed-text")?.dataset.probe`), "same", "no remount: the editor is the one typed in");
    assert.equal(await page.run(`document.activeElement === __q(".dla-ed-text")`), true, "focus stays");
    assert.equal(await page.run(`__q(".dla-ed-text").selectionStart`), "// one\n".length, "the caret stays");
    assert.equal(await page.run(`__text(".dlv-save")`), "", "no Saved flicker");
    assert.equal(await page.run(`__btn("Undo").disabled`), false, "undo survives the save");
    // Typing on: the next save stands on rev 2 (its own save's revision, taken in place).
    await page.type("// two\n");
    await page.until(`__m.log.saves.length === 2`, 4_000);
    assert.equal((await saves())[1].expectHead, "rev_2");
    // Undo reaches past both saves, and the undone text saves itself as the next revision.
    await sleep(400);
    for (let i = 0; i < 40 && !(await page.run(`__q(".dla-ed-text").value === ${J(PRICING)}`)); i++) await page.key("z", 2);
    assert.equal(await page.run(`__q(".dla-ed-text").value`), PRICING, "undo walked back past both saves");
    await page.until(`__m.log.saves.length >= 3 && __m.log.saves.at(-1).text === ${J(PRICING)}`, 4_000);
    assert.equal(await page.run(`__q(".dla-ed-text")?.dataset.probe`), "same");
  });

  test("Step 4 P1-1: after its own save is taken in place, picking the first revision again mounts afresh on its own bytes", async () => {
    await page.device(1440, 900, false);
    await mount(FILES.ts, { placement: "fullpage", width: 1440, height: 900 });
    await page.until(`!!__btn("Edit")`, 15_000);
    await page.run(`(__btn("Edit").click(), true)`);
    await page.until(`!!__q(".dla-ed-text") && __q(".dla-ed-text").value.length > 0`);
    await page.run(`(__q(".dla-ed-text").dataset.probe = "first", (() => { const t = __q(".dla-ed-text"); t.focus(); t.setSelectionRange(0, 0); })(), true)`);
    await page.type("// edited\n");
    // Saved by itself as rev 2 and taken in place (the same editor).
    await page.until(`__m.log.saves.length === 1 && __m.revs.length === 2`, 4_000);
    await sleep(500);
    assert.equal(await page.run(`__q(".dla-ed-text")?.dataset.probe`), "first", "taken in place");
    // Version history: rev 1 again. A fresh mount (never the edited editor) on rev 1's own bytes, read only.
    await page.run(`(__m.pick("rev_1"), true)`);
    await settled(`!__q("[data-probe=first]") && /Read-only/.test(__text(".dlv-save"))`, 6_000);
    // Its bytes read and drawn (a fresh mount reads them; nothing was handed over). The code's own words: Pierre's
    // view draws them in a shadow root of its own (`diffs-container`), and a read-only file with no notes has no Notes
    // rail beside it whose words would stand in for them.
    const CODE = `(__q(".dla-ed-text")?.value ?? (() => { const h = __q(".dla-code-host, .dla-plain"); const d = h?.querySelector("diffs-container"); return (d?.shadowRoot ? [...d.shadowRoot.querySelectorAll("[data-line]")].map((l) => l.textContent).join("\\n") : "") || (h?.textContent ?? ""); })())`;
    await settled(`${CODE}.trim().length > 20`, 8_000);
    const shown = await page.run(CODE);
    assert.ok(!shown.includes("// edited"), "rev 1 shows its own bytes, never the edits saved as rev 2");
    assert.ok(shown.length > 0, "rev 1 drawn");
  });

  test("Step 4 P2-4: a save taken in place leaves no hand behind: the file opened again within the minute starts clean", async () => {
    await page.device(1440, 900, false);
    await mount(FILES.ts, { placement: "fullpage", width: 1440, height: 900 });
    await page.until(`!!__btn("Edit")`, 15_000);
    await page.run(`(__btn("Edit").click(), true)`);
    await page.until(`!!__q(".dla-ed-text") && __q(".dla-ed-text").value.length > 0`);
    await page.run(`((() => { const t = __q(".dla-ed-text"); t.focus(); t.setSelectionRange(0, 0); })(), true)`);
    await page.type("// once\n");
    await page.until(`__m.log.saves.length === 1 && __m.revs.length === 2`, 4_000);
    await sleep(600);
    // Opened again on the same file (well within the minute a hand would have lived).
    await page.run(`(window.__events = [], __m.again(), true)`);
    await page.until(`!!__btn("Edit") || !!__q(".dla-ed-text")`, 15_000);
    await sleep(2_000);
    // A fresh mount: in View (never reopened in Edit by an inherited hand), nothing waits, nothing saved again.
    assert.equal(await page.run(`!!__q(".dla-ed-text")`), false, "opens in View, not the old mount's Edit");
    assert.equal(await page.run(`__m.log.saves.length`), 1, "no spurious save");
    assert.equal(await page.run(`(window.__events ?? []).some((e) => e.e === "state" && (e.s === "unsaved" || e.s === "saving"))`), false, `no dirty word: ${J(await page.run("window.__events"))}`);
  });

  test("Step 4b P2-A: in the app's own order (the save answers, then its revision arrives) the hand is still let go", async () => {
    await page.device(1440, 900, false);
    await mount(FILES.ts, { placement: "fullpage", width: 1440, height: 900, lateRev: true });
    await page.until(`!!__btn("Edit")`, 15_000);
    await page.run(`(__btn("Edit").click(), true)`);
    await page.until(`!!__q(".dla-ed-text") && __q(".dla-ed-text").value.length > 0`);
    await page.run(`((() => { const t = __q(".dla-ed-text"); t.focus(); t.setSelectionRange(0, 0); })(), true)`);
    await page.type("// late\n");
    await page.until(`__m.log.saves.length === 1 && __m.revs.length === 2`, 4_000);
    await sleep(800);
    await page.run(`(window.__events = [], __m.again(), true)`);
    await page.until(`!!__btn("Edit") || !!__q(".dla-ed-text")`, 15_000);
    await sleep(2_000);
    assert.equal(await page.run(`!!__q(".dla-ed-text")`), false, "opens in View: no hand inherited");
    assert.equal(await page.run(`__m.log.saves.length`), 1, "no spurious save");
    assert.equal(await page.run(`(window.__events ?? []).some((e) => e.e === "state" && (e.s === "unsaved" || e.s === "saving"))`), false);
  });

  test("instant auto-save: a failed save says Save failed once with Retry, never retried by itself; Retry saves it", async () => {
    await page.device(1440, 900, false);
    await mount(FILES.ts, { placement: "panel", width: 520, height: 900 });
    await page.until(`!!__btn("Edit")`, 15_000);
    await page.run(`(__btn("Edit").click(), true)`);
    await page.until(`!!__q(".dla-ed-text") && __q(".dla-ed-text").value.length > 0`);
    // Nothing waits or lands before the failure is armed: the next save, and only it, fails.
    await sleep(1_200);
    const before = (await saves()).length;
    const revsBefore = await page.run(`__m.revs.length`);
    await page.run(`(window.__fail = true, (() => { const t = __q(".dla-ed-text"); t.focus(); t.setSelectionRange(0, 0); })(), true)`);
    assert.equal(await page.run(`window.__fail === true && document.activeElement === __q(".dla-ed-text")`), true, "armed, the editor focused");
    await page.type("// x\n");
    await settled(`__m.log.failed === 1`, 6_000);
    await settled(`__text(".dlv-save") === "Save failed" && !!__q(".dlv-save.is-error")`, 4_000);
    assert.equal((await saves()).length, before + 1, "one save sent, and it failed");
    assert.match(await page.run(`__text(".dla-edit-notice")`), /The hub couldn't be reached/);
    assert.ok(await page.run(`!!__btn("Retry") && !__btn("Dismiss")`), "Retry kept in reach, no dead-end Dismiss");
    // No retry storm: nothing more is sent while it waits.
    await sleep(1_800);
    assert.equal(await page.run(`__m.log.failed`), 1);
    assert.equal((await saves()).length, before + 1);
    await page.run(`(__btn("Retry").click(), true)`);
    await page.until(`__m.revs.length === ${revsBefore + 1} && __text(".dlv-save") === "" && !__q(".dla-edit-notice")`, 4_000);
    assert.ok((await saves()).at(-1).text.startsWith("// x\n"));
  });

  test("P1-2: a cell holding a line end is edited in place and keeps it; Alt+Return types another", async () => {
    await page.device(1440, 900, false);
    await mount(FILES.notes, { placement: "panel", width: 520, height: 900 });
    await page.until(`!!__cell(1, 1)`, 15_000);
    await page.click(`.dla-grid-row:nth-child(1) [aria-colindex="3"]`, 2);
    await settled(`__q("textarea.dla-grid-in")?.value === "Deliver to gate 3\\nCall on arrival"`);
    await page.run(`(() => { const t = __q("textarea.dla-grid-in"); const at = t.value.indexOf("gate 3") + 6; t.setSelectionRange(at, at); return true; })()`);
    await page.type(", dock B");
    await page.run(`(() => { const t = __q("textarea.dla-grid-in"); t.setSelectionRange(t.value.length, t.value.length); return true; })()`);
    await page.key("Enter", 1);
    await page.type("Sign the slip");
    await page.key("Enter");
    await page.key("s", 2);
    await page.until(`__m.log.saves.length >= 1`, 6_000);
    // Only the edited record changes; its line ends are the cell's own (LF), the records' stay CRLF.
    assert.equal((await saves()).at(-1).text, NOTES.replace("Deliver to gate 3\nCall on arrival", "Deliver to gate 3, dock B\nCall on arrival\nSign the slip"));
  });

  test("R2-4: a cell mixing CRLF and LF, opened and left, is no edit; edited, keeps its own; Shift+Return moves up", async () => {
    await page.device(1440, 900, false);
    await mount(FILES.mixed, { placement: "panel", width: 520, height: 900 });
    await page.until(`!!__cell(1, 1)`, 15_000);
    await page.click(`.dla-grid-row:nth-child(1) [aria-colindex="3"]`, 2);
    await settled(`__q("textarea.dla-grid-in")?.value === "Gate 3\\nDock B\\nCall ahead"`);
    // Return with nothing typed: written back as it was, so nothing waits and nothing is saved.
    await page.key("Enter");
    await page.until(`!__q("textarea.dla-grid-in")`);
    await sleep(1_800);
    assert.equal((await saves()).length, 0, "opening a mixed cell is no edit");
    assert.doesNotMatch(await page.run(`__text(".dlv-save")`), /Unsaved|Saving/);
    // Return moved down to row 2; F2 opens it, and Shift+Return writes it and moves back up.
    const below = await page.run(`__text(".dla-cellbar-at")`);
    await page.key("F2");
    await page.until(`!!__q("textarea.dla-grid-in")`);
    await page.type("s");
    await page.key("Enter", 8);
    await page.until(`!__q("textarea.dla-grid-in")`);
    const above = below.replace(/^([A-Z]+)(\d+)/, (_, c, n) => `${c}${Number(n) - 1}`);
    await page.until(`__text(".dla-cellbar-at") === ${J(above)}`, 4_000);
    // Wait out its save (the revision it makes opens in place), then edit the mixed cell.
    await page.until(`__m.log.saves.length >= 1 && !/Saving|Unsaved/.test(__text(".dlv-save"))`, 8_000);
    await sleep(300);
    await page.click(`.dla-grid-row:nth-child(1) [aria-colindex="3"]`, 2);
    await settled(`__q("textarea.dla-grid-in")?.value === "Gate 3\\nDock B\\nCall ahead"`);
    await page.run(`(() => { const t = __q("textarea.dla-grid-in"); const at = t.value.indexOf("Dock B") + 6; t.setSelectionRange(at, at); return true; })()`);
    await page.type(" east");
    await page.key("Enter");
    await page.key("s", 2);
    await page.until(`__m.log.saves.length >= 2`, 6_000);
    // The cell keeps its CRLF and its LF; the records keep theirs.
    assert.equal((await saves()).at(-1).text, MIXED.replace("Dock B", "Dock B east").replace("Wave", "Waves"));
  });

  test("layer 3 pictures: every surface, Dark and Light", { skip: !SHOTS }, async () => {
    mkdirSync(SHOTS, { recursive: true });
    const taken = [];
    const snap = async (name) => {
      await sleep(250);
      const path = join(SHOTS, `${name}.png`);
      await page.shot(path, ".t-box");
      taken.push(path);
    };
    const csvEdit = async () => {
      await page.until(`!!__cell(3, 1)`, 15_000);
      await page.click(`.dla-grid-row:nth-child(3) [aria-colindex="6"]`);
      await page.key("Enter");
      await page.until(`!!__q("textarea.dla-grid-in")`);
      await page.run(`(__q("textarea.dla-grid-in").select(), true)`);
      await page.type("64");
    };
    const csvEditTouch = async () => {
      await page.until(`!!__cell(3, 1)`, 15_000);
      await page.tap(`.dla-grid-row:nth-child(3) [aria-colindex="6"]`);
      await page.tap(`.dla-grid-row:nth-child(3) [aria-colindex="6"]`);
      await page.until(`!!__q("textarea.dla-grid-in")`);
      await page.run(`(__q("textarea.dla-grid-in").select(), true)`);
      await page.type("64");
    };
    const settle = async () => {
      await page.run(`(document.activeElement?.blur?.(), true)`);
      await page.until(`__m.log.saves.length >= 1`, 6_000);
      await page.until(`!!__q(".dlv-tray-foot")`, 6_000);
    };
    const mdEdit = async () => {
      await page.until(`!!__btn("Edit")`, 15_000);
      await page.run(`(__btn("Edit").click(), true)`);
      await page.until(`!!__q(".dla-ed-text")`);
      await page.run(`(() => { const t = __q(".dla-ed-text"); const at = t.value.indexOf("## Owners"); t.focus(); t.setSelectionRange(at, at); return true; })()`);
      await page.type("## Budget\n\nHeld at 40,000.\n\n");
    };
    for (const theme of ["dark", "light"]) {
      // Desktop 1440×900: the Side Panel (a cell open, then the tray after its save) and Expanded.
      await page.device(1440, 900, false);
      await mount(FILES.csv, { placement: "panel", width: 520, height: 900, theme });
      await csvEdit();
      await snap(`desktop-csv-panel-editing-${theme}`);
      await page.key("Enter");
      await settle();
      await page.click(`.dla-grid-row:nth-child(5) [aria-colindex="8"]`);
      await snap(`desktop-csv-panel-tray-${theme}`);
      // An empty cell chosen: its address, and a blank bar (no "Select a cell" while one is).
      await snap(`desktop-csv-panel-empty-cell-${theme}`);
      await mount(FILES.notes, { placement: "panel", width: 520, height: 900, theme });
      await page.until(`!!__cell(1, 1)`, 15_000);
      await page.click(`.dla-grid-row:nth-child(1) [aria-colindex="3"]`, 2);
      await page.until(`!!__q("textarea.dla-grid-in")`);
      await snap(`desktop-csv-multiline-editing-${theme}`);
      await mount(FILES.csv, { placement: "fullpage", width: 1440, height: 900, theme, steer: true });
      await csvEdit();
      await page.key("Enter");
      await settle();
      await snap(`desktop-csv-fullpage-${theme}`);
      await mount(FILES.md, { placement: "fullpage", width: 1440, height: 900, theme, steer: true });
      await mdEdit();
      await snap(`desktop-md-edit-${theme}`);
      await page.run(`(__btn("Preview").click(), true)`);
      await page.until(`[...__qa(".dla-md-body h2")].some((h) => h.textContent.trim() === "Budget")`);
      await snap(`desktop-md-preview-${theme}`);
      await mount(FILES.ts, { placement: "panel", width: 520, height: 900, theme });
      await page.until(`!!__btn("Edit")`, 15_000);
      await page.run(`(__btn("Edit").click(), true)`);
      await page.until(`!!__q(".dla-ed-gutter pre")`);
      await snap(`desktop-ts-panel-edit-${theme}`);
      await mount(FILES.ts, { placement: "fullpage", width: 1440, height: 900, theme, steer: true });
      await page.until(`!!__btn("Edit")`, 15_000);
      await page.run(`(__btn("Edit").click(), true)`);
      await page.until(`!!__q(".dla-ed-gutter pre")`);
      await snap(`desktop-ts-fullpage-edit-${theme}`);
      // iPad landscape 1376×1032 under a finger: the Side Panel beside a thread (its width on that iPad), the tray after.
      await page.device(1376, 1032, true);
      await mount(FILES.csv, { placement: "panel", width: 560, height: 1032, theme });
      await csvEditTouch();
      await snap(`ipad-landscape-csv-panel-editing-${theme}`);
      await page.key("Enter");
      await settle();
      await snap(`ipad-landscape-csv-panel-tray-${theme}`);
      // Tablet portrait 834×1194 under a finger: Expanded CSV and Markdown in Edit.
      await page.device(834, 1194, true);
      await mount(FILES.csv, { placement: "fullpage", width: 834, height: 1194, theme, steer: true });
      await csvEditTouch();
      await snap(`tablet-portrait-csv-editing-${theme}`);
      await mount(FILES.md, { placement: "fullpage", width: 834, height: 1194, theme, steer: true });
      await mdEdit();
      await snap(`tablet-portrait-md-edit-${theme}`);
      // Phone 390×844 under a finger: the cell bar, a tap-opened cell, then the tray's Send; Markdown in Edit.
      await page.device(390, 844, true);
      await mount(FILES.csv, { placement: "mobile", width: 390, height: 844, theme, steer: true });
      await csvEditTouch();
      await snap(`phone-csv-editing-${theme}`);
      await page.key("Enter");
      await settle();
      await snap(`phone-csv-tray-${theme}`);
      await mount(FILES.md, { placement: "mobile", width: 390, height: 844, theme, steer: true });
      await mdEdit();
      await snap(`phone-md-edit-${theme}`);
      // N-3: an editable Markdown past 1 MiB, in View: the bar's View | Edit and the body's Preview | Source row.
      await mount(FILES.mdLarge, { placement: "mobile", width: 390, height: 844, theme, steer: true });
      await page.until(`!!__btn("Edit") && !!__btn("View") && !!__q('.dla-tools[aria-label="Document view"]')`, 20_000);
      const large = await page.run(`({ view: __btn("View")?.getAttribute("aria-pressed"), edit: __btn("Edit")?.getAttribute("aria-pressed"), source: __btn("Source")?.getAttribute("aria-pressed"), preview: __btn("Preview")?.disabled ?? null, editor: !!__q(".dla-ed-text"), coarse: matchMedia("(pointer: coarse)").matches })`);
      assert.deepEqual(large, { view: "true", edit: "false", source: "true", preview: false, editor: false, coarse: true }, J(large));
      await snap(`phone-md-large-view-${theme}`);
    }
    console.log(`layer 3 pictures:\n${taken.join("\n")}`);
    assert.equal(taken.length, 34);
  });
});
