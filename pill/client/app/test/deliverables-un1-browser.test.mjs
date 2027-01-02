// `[Deliverables UX UN-1]` (`#19158`) in a real headless Chrome: the Deliverable Surface built by Vite as the app
// builds it, under the app's own CSS, with a probe adapter and a hub that records every command. Checked by behaviour:
//
//   - "Send updates to thread" waits for the save in flight, then sends the replies that wait and ONE
//     `note_send_batch` carrying the drafts and `edits_from`; the returned marker advances and the tray clears;
//     edits alone go as `notes: []`; with no thread it reads Start thread and goes to the new one;
//   - Notes' × on the edits line dismisses them, sending nothing;
//   - the adapter is told Notes is open (never in a card); a place picked while Notes is closed shows a dot on the
//     toggle, Notes opens on it, and the chip's × goes back to Whole file; the kind's hint is under the field;
//   - Expanded's foot: no Steer field (#38561); idle, no foot at all; what waits is the tray's, Send updates to thread,
//     " to thread" folded away on a phone; More's Start thread on a file of no thread, carrying the edits when saved;
//   - More's Upload revised file commits the file picked through the host, Uploading N% then quiet.

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { evalInSession, wordsSaid } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src");
const J = JSON.stringify;

/** A Chrome of the test's own (`CHROME`), driven over its DevTools socket. */
async function openChrome(url, flags = []) {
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
  const hear = wordsSaid(said, { consoleErrors: true });
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    hear(m);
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
  /** A real mouse: `press` at the first point, `move` through the rest, `release` at the last. */
  const drag = async (points) => {
    const [first, ...rest] = points;
    await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: first.x, y: first.y }, sessionId);
    await send("Input.dispatchMouseEvent", { type: "mousePressed", x: first.x, y: first.y, button: "left", buttons: 1, clickCount: 1 }, sessionId);
    for (const p of rest) await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: p.x, y: p.y, button: "left", buttons: 1 }, sessionId);
    const last = rest.at(-1) ?? first;
    await send("Input.dispatchMouseEvent", { type: "mouseReleased", x: last.x, y: last.y, button: "left", buttons: 0, clickCount: 1 }, sessionId);
  };
  const close = async () => {
    ws.close();
    proc.kill("SIGKILL");
    await new Promise((r) => setTimeout(r, 200));
    await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }).catch(() => {});
  };
  /** The page's own DevTools domain, for real input a test needs beyond `drag` (a finger's, a touch screen's). */
  const cdp = (method, params = {}) => send(method, params, sessionId);
  return { run, until, drag, cdp, close, said };
}

const ENTRY = `import { render } from "@solidjs/web";
import { createSignal } from "solid-js";
import ${J(resolve(SRC, "design/unified.css"))};
import ${J(resolve(SRC, "deliverables/deliverables.css"))};
import ${J(resolve(SRC, "deliverables/adapters/adapters.css"))};
import { DeliverableSurface } from ${J(resolve(SRC, "deliverables/DeliverableSurface.tsx"))};
import { queueReply } from ${J(resolve(SRC, "deliverables/replyQueue.ts"))};
import { useDeliverableHost } from ${J(resolve(SRC, "deliverables/hostContext.ts"))};
import { pdfAdapter } from ${J(resolve(SRC, "deliverables/adapters/PdfAdapter.tsx"))};

const ME = { kind: "member", member: "mem_1" };
const csv = { id: "del_u", name: "plan.csv", media_type: "text/csv", source: { kind: "artifact", attachment: "att_u" }, scope: "owner", revision_count: 6, head_revision: "rev_6", archived: false, created_at: 0, updated_at: 0, created_by: { kind: "hub" }, rev: 0, created_rev: 0 };
const revision = { id: "rev_6", deliverable: "del_u", seq: 6, state: "committed", parents: ["rev_5"], actor: ME, summary: "Edited in Pill", created_at: 0, byte_size: 10 };

/**
 * The canvas: says whether Notes is open, picks a place (or the playhead's moment) on demand, (asked) reports a save in
 * flight that lands, and (asked, \`__staged\`) holds staged edits it saves only when the surface flushes it, as the
 * Office editor does (\`flushEdits\`), or fails to (\`__stagedFails\`); or (\`__stalls\`) a save that never lands, or
 * (\`__conflict\`) a save in conflict.
 */
function Probe(p: any) {
  const host = useDeliverableHost();
  const w = window as any;
  if (w.__staged) {
    queueMicrotask(() => p.onSaveStateChange("unsaved", { pendingEdits: 3 }));
    host?.flushEdits?.(async () => {
      await new Promise((r) => setTimeout(r, 300));
      if (w.__stagedFails) {
        p.onSaveStateChange("conflict", { message: "A newer version was saved meanwhile." });
        return "A newer version was saved meanwhile.";
      }
      w.__flushedAt = performance.now();
      p.onSaveStateChange("saved", { version: "rev_7" });
      return null;
    });
  }
  if (w.__stalls) queueMicrotask(() => p.onSaveStateChange("saving"));
  if (w.__conflict) queueMicrotask(() => p.onSaveStateChange("conflict", { message: "A newer version was saved meanwhile." }));
  if ((window as any).__saving) {
    queueMicrotask(() => p.onSaveStateChange("saving"));
    setTimeout(() => {
      (window as any).__savedAt = performance.now();
      p.onSaveStateChange("saved", { version: "rev_7" });
    }, 400);
  }
  return (
    <div class="t-probe" data-notes-open={String(!!p.notesOpen)} style="height:100%">
      <button type="button" class="t-pick" onClick={() => p.onSelectAnchor({ kind: "cells", sheet_name: "S", range: "A1" })}>pick</button>
      <button type="button" class="t-moment" onClick={() => p.onSelectAnchor({ kind: "time", start_us: 12_000_000 })}>moment</button>
      <button type="button" class="t-range" onClick={() => p.onSelectAnchor({ kind: "time", start_us: 12_000_000, end_us: 52_000_000 })}>range</button>
    </div>
  );
}
const probe = { id: "probe", kind: "data", canHandle: () => true, capabilities: () => ({ view: true, annotate: true, edit: true, search: false, outline: false, compare: false, selectors: ["cells"] }), Component: Probe };

function mount(o: any) {
  const el = document.createElement("div");
  el.innerHTML = '<div style="width:' + (o.width ?? 900) + 'px;height:' + (o.height ?? 600) + 'px;display:flex"><div class="t-host" style="flex:1;min-width:0;display:grid"></div></div>';
  document.body.append(el);
  (window as any).__saving = !!o.saving;
  (window as any).__staged = !!o.staged;
  (window as any).__stagedFails = !!o.stagedFails;
  (window as any).__stalls = !!o.stalls;
  (window as any).__conflict = !!o.conflict;
  const log = { saveCheck: null as null | (() => string | null), calls: [] as any[], returned: [] as string[], steer: [] as any[], said: [] as string[], uploads: [] as any[], answered: 0, started: 0, startOpts: [] as any[] };
  const [edits, setEdits] = createSignal<any>(o.edits ?? null);
  const send = async (name: string, args: any) => {
    log.calls.push({ name, args, at: performance.now() });
    await new Promise((r) => setTimeout(r, 20));
    log.answered++;
    return {};
  };
  const dispose = render(
    () => (
      <DeliverableSurface
        deliverable={o.pdf ? { ...csv, name: "board.pdf", media_type: "application/pdf" } : csv}
        revision={revision}
        placement={o.placement}
        theme="dark"
        me={ME}
        notes={o.notes ?? []}
        thread={o.thread}
        sendCommand={send}
        adapter={(o.pdf ? pdfAdapter : probe) as any}
        edits={edits()}
        onEditsReturned={(r: string) => (log.returned.push(r), setEdits(null))}
        onUploadRevision={o.upload ? async (f: File) => void log.uploads.push({ name: f.name, size: f.size }) : undefined}
        onSteer={o.steer ? async (t: string, a: any) => void log.steer.push({ t, a }) : undefined}
        standalone={o.standalone}
        onStartThread={async (_t: string, _a: any, opts?: any) => (log.started++, log.startOpts.push(opts ?? null), "thr_new")}
        onSaid={(w: string) => log.said.push(w)}
        notesOpen={o.notesOpen}
        saveCheck={(c: any) => (log.saveCheck = c)}
        fileUrl={o.pdf ? "/f/board.pdf" : "/f"}
      />
    ),
    el.querySelector(".t-host") as HTMLElement,
  );
  return { el, log, setEdits, dispose: () => (dispose(), el.remove()) };
}

(window as any).__t = { mount, queueReply };
(window as any).__ready = true;
`;

const HELPERS = `
  window.__sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  window.__q = (sel) => window.__m.el.querySelector(sel);
  window.__text = (sel) => (window.__q(sel)?.textContent ?? "").replace(/\\s+/g, " ").trim();
  window.__btn = (label) => [...window.__m.el.querySelectorAll("button")].find((b) => b.textContent.replace(/\\s+/g, " ").trim() === label || b.getAttribute("aria-label") === label);
  true;
`;

/**
 * Builds `entry` with Vite as the app builds it and opens it in Chrome. `stubs`: a module of the app (its path under
 * `src`, with its extension) built from the code given instead, for whatever imports it. `flags`: Chrome's own, more.
 */
async function harness({ entry = ENTRY, stubs = {}, flags = [] } = {}) {
  const { build } = await import("vite");
  const solid = (await import("@solidjs/vite-plugin")).default;
  const srcDir = mkdtempSync(join(here, ".dlun1-src-"));
  const outDir = mkdtempSync(join(tmpdir(), "pill-dlun1-out-"));
  let server;
  let page;
  const close = async () => {
    await page?.close();
    await new Promise((r) => (server ? server.close(() => r()) : r()));
    for (const dir of [srcDir, outDir]) if (existsSync(dir)) rmSync(dir, { recursive: true, force: true });
  };
  try {
    writeFileSync(join(srcDir, "entry.tsx"), entry);
    writeFileSync(join(srcDir, "index.html"), '<!doctype html><html><head><meta charset="utf-8"></head><body><script type="module" src="./entry.tsx"></script></body></html>\n');
    const stubbed = new Map();
    for (const [path, code] of Object.entries(stubs)) {
      const file = join(srcDir, `stub-${path.replace(/[/.]/g, "-")}${extname(path)}`);
      writeFileSync(file, code);
      stubbed.set(resolve(SRC, path), file);
    }
    const stubPlugin = {
      name: "pill-test-stubs",
      enforce: "pre",
      resolveId(source, importer) {
        if (!importer || !source.startsWith(".")) return null;
        const base = resolve(dirname(importer.split("?")[0]), source);
        for (const ext of ["", ".ts", ".tsx"]) if (stubbed.has(base + ext)) return stubbed.get(base + ext);
        return null;
      },
    };
    await build({
      configFile: false,
      root: srcDir,
      logLevel: "warn",
      plugins: [stubPlugin, solid()],
      define: { __PILL_APP_VERSION__: JSON.stringify("") },
      resolve: { alias: SYNC_ALIAS },
      build: { outDir, emptyOutDir: true, target: "es2022", sourcemap: false, minify: false },
    });
    const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css" };
    server = createServer((req, res) => {
      const path = decodeURIComponent((req.url ?? "/").split("?")[0]);
      if (path === "/f/board.pdf") return void res.writeHead(200, { "content-type": "application/pdf", "content-length": PDF.length }).end(PDF);
      if (path === "/f/tri.stl") return void res.writeHead(200, { "content-type": "model/stl" }).end(STL);
      if (path === "/f/cube.stl") return void res.writeHead(200, { "content-type": "model/stl" }).end(CUBE);
      // A model still on its way: never answered.
      if (path === "/f/slow.stl") return;
      const file = join(outDir, path === "/" ? "index.html" : path.replace(/^\/+/, ""));
      if (!file.startsWith(outDir) || !existsSync(file)) return void res.writeHead(404).end();
      res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" }).end(readFileSync(file));
    });
    await new Promise((r) => server.listen(0, "127.0.0.1", r));
    page = await openChrome(`http://127.0.0.1:${server.address().port}/`, flags);
    await page.until("window.__ready === true", 30_000);
    await page.run(HELPERS);
  } catch (e) {
    await close();
    throw e;
  }
  return { page, close };
}

/** One triangle, for the presses on a model's pins. */
const STL = "solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid t\n";

/** A unit cube: the middle of its view is always on it, whichever way it is turned. */
const CUBE = (() => {
  const facets = [];
  for (let axis = 0; axis < 3; axis++)
    for (const side of [0, 1]) {
      const at = (u, v) => [0, 1, 2].map((k) => (k === axis ? side : k === (axis + 1) % 3 ? u : v)).join(" ");
      const q = [at(0, 0), at(1, 0), at(1, 1), at(0, 1)];
      if (!side) q.reverse();
      const n = [0, 1, 2].map((k) => (k === axis ? side * 2 - 1 : 0)).join(" ");
      for (const t of [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]) facets.push(`facet normal ${n}\nouter loop\n${t.map((p) => `vertex ${p}`).join("\n")}\nendloop\nendfacet`);
    }
  return `solid c\n${facets.join("\n")}\nendsolid c\n`;
})();

/** A one-page PDF with words on it, for the touch checks on a real page. */
const PDF = (() => {
  const text = "BT /F1 18 Tf 72 700 Td (Q4 board pack) Tj ET";
  const objs = ["<</Type/Catalog/Pages 2 0 R>>", "<</Type/Pages/Kids[4 0 R]/Count 1>>", "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>", "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>/Contents 5 0 R>>", `<</Length ${text.length}>>stream\n${text}\nendstream`];
  let body = "%PDF-1.4\n";
  const at = [];
  objs.forEach((o, i) => {
    at.push(body.length);
    body += `${i + 1} 0 obj${o}endobj\n`;
  });
  const xref = body.length;
  body += `xref\n0 ${objs.length + 1}\n0000000000 65535 f \n${at.map((a) => `${String(a).padStart(10, "0")} 00000 n \n`).join("")}trailer<</Size ${objs.length + 1}/Root 1 0 R>>\nstartxref\n${xref}\n%%EOF\n`;
  return Buffer.from(body, "latin1");
})();

const ME = { kind: "member", member: "mem_1" };
const EDITS = { fromRevision: "rev_4", fromSeq: 4, toRevision: "rev_6", toSeq: 6, editRevisionIds: ["rev_5", "rev_6"], headline: "Your edits (rev 4 → 6)" };
const note = (id, over = {}) => ({ id, deliverable: "del_u", revision: "rev_6", selector: { kind: "whole" }, body: "b", author: ME, batch_state: "draft", status: "open", remap_state: "exact", created_at: 1, updated_at: 1, ...over });

describe("#19158 UN-1: one Notes drawer and Send updates to thread, in Chrome", () => {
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
  const mount = (o) => page.run(`(window.__m?.dispose(), window.__m = __t.mount(${J(o)}), true)`);
  const batches = () => page.run(`__m.log.calls.filter((c) => c.name === "deliverable.note_send_batch").map((c) => c.args)`);

  test("Send updates to thread: after the save in flight, ONE batch with the drafts, the replies and edits_from", async () => {
    const sent = note("dnt_sent", { batch_state: "sent", sent_at: 1 });
    await page.run(`(__t.queueReply("del_u", "dnt_sent", "Done"), true)`);
    await mount({ placement: "panel", thread: "thr_a", notes: [sent, note("dnt_d1")], edits: EDITS, saving: true });
    await page.until(`!!__q(".dlv-tray-foot")`);
    assert.equal(await page.run(`__text(".dlv-tray-summary")`), "Your edits (rev 4 → 6) · 1 note, 1 reply");
    assert.equal(await page.run(`__text(".dlv-tray-foot .dlv-btn.is-primary")`), "Send updates to thread");
    // Pressed while the save is still in flight.
    await page.run(`(__btn("Send updates to thread").click(), true)`);
    await page.until(`__m.log.calls.some((c) => c.name === "deliverable.note_send_batch")`, 15_000);
    const calls = await page.run(`__m.log.calls.map((c) => ({ name: c.name, args: c.args, after: c.at >= window.__savedAt }))`);
    // The reply rides in the batch (#36396): one event, one wake, never a note_update of its own first.
    assert.deepEqual(calls, [
      { name: "deliverable.note_send_batch", args: { deliverable: "del_u", notes: ["dnt_d1"], thread: "thr_a", edits_from: "rev_4", replies: [{ note: "dnt_sent", body: "Done" }] }, after: true },
    ], "the save landed first; one batch: one wake");
    // The hub keeps what was returned; the tray hides the range at once (no local marker of its own).
    await page.until(`!__q(".dlv-tray-foot")`);
    assert.deepEqual(await page.run(`__m.log.returned`), [], "a send marks nothing on this device");
    assert.deepEqual(await page.run(`__m.log.steer`), [], "no words of its own: no second turn");
    // The tray folds before the hub answers (Wave E2); the reply leaves its queue once it has. The next file waits for it.
    await page.until(`__m.log.answered === 1`);
  });

  test("edits alone go as notes: []; with no thread the button reads Start thread and sends to the new one", async () => {
    await mount({ placement: "panel", thread: "thr_a", edits: EDITS });
    await page.until(`!!__q(".dlv-tray-foot")`);
    assert.equal(await page.run(`__text(".dlv-tray-summary")`), "Your edits (rev 4 → 6)");
    await page.run(`(__btn("Send updates to thread").click(), true)`);
    await page.until(`!__q(".dlv-tray-foot")`);
    assert.deepEqual(await batches(), [{ deliverable: "del_u", notes: [], thread: "thr_a", edits_from: "rev_4" }]);

    await mount({ placement: "panel", standalone: true, edits: EDITS });
    await page.until(`!!__q(".dlv-tray-foot")`);
    assert.equal(await page.run(`__text(".dlv-tray-foot .dlv-btn.is-primary")`), "Start thread");
    await page.run(`(__btn("Start thread").click(), true)`);
    await page.until(`__m.log.calls.some((c) => c.name === "deliverable.note_send_batch")`);
    assert.equal(await page.run(`__m.log.started`), 1);
    assert.deepEqual(await batches(), [{ deliverable: "del_u", notes: [], thread: "thr_new", edits_from: "rev_4" }]);
  });

  test("Notes' × on the edits line dismisses them: marked seen, nothing sent", async () => {
    await mount({ placement: "panel", thread: "thr_a", edits: EDITS, notesOpen: true });
    await page.until(`!!__q(".dlv-note.is-edits")`);
    assert.equal(await page.run(`__text(".dlv-edits-word")`), "Your edits (rev 4 → 6)");
    assert.equal(await page.run(`__text(".dlv-edits-count")`), "2 saves");
    await page.run(`(__btn("Dismiss edits notice").click(), true)`);
    await page.until(`__m.log.returned.length === 1`);
    assert.deepEqual(await page.run(`__m.log.calls`), [], "nothing sent");
    await page.until(`!__q(".dlv-note.is-edits") && !__q(".dlv-tray-foot")`);
  });

  test("the canvas is told Notes is open; a place picked while closed: a dot, Notes opens on it, × back to Whole file", async () => {
    await mount({ placement: "panel", thread: "thr_a", notesOpen: false });
    await page.until(`!!__q(".t-probe")`);
    assert.equal(await page.run(`__q(".t-probe").dataset.notesOpen`), "false");
    assert.equal(await page.run(`!!__q(".dlv-notes-btn[data-anchored]")`), false);
    await page.run(`(__q(".t-pick").click(), true)`);
    await page.until(`!!__q(".dlv-notes-btn[data-anchored]")`);
    assert.match(await page.run(`__q(".dlv-notes-btn").getAttribute("aria-label")`), /note on S!A1$/);
    // No second way in: it is said on the one Notes toggle.
    assert.equal(await page.run(`[...__m.el.querySelectorAll("button")].filter((b) => /^(Mark|Note here|Note on page|Add note)$/.test(b.textContent.trim())).length`), 0);
    await page.run(`(__q(".dlv-notes-btn").click(), true)`);
    await page.until(`__q(".t-probe").dataset.notesOpen === "true" && !!__q(".dlv-notes-field")`);
    assert.equal(await page.run(`!!__q(".dlv-notes-btn[data-anchored]")`), false, "open: the toggle is itself again");
    assert.equal(await page.run(`__text(".dlv-target .dlv-chip-text")`), "S!A1", "pre-anchored on the place picked");
    assert.equal(await page.run(`__text(".dlv-compose-hint")`), "Select cells to anchor");
    await page.run(`(__btn("Note the whole file instead").click(), true)`);
    await page.until(`__text(".dlv-target .dlv-chip-text") === "Whole file"`);
    assert.equal(await page.run(`!!__q('.dlv-target .dlv-chip-x')`), false, "Whole file has nothing to let go of");
    // A card is a glimpse: never told to annotate.
    await mount({ placement: "inline", width: 600, height: 200, thread: "thr_a", notesOpen: true });
    await page.until(`!!__q(".t-probe")`);
    assert.equal(await page.run(`__q(".t-probe").dataset.notesOpen`), "false");
  });

  test("Expanded's foot: no Steer field; idle, no foot; the tray's Send updates to thread; a phone folds ' to thread' (#38561)", async () => {
    // Nothing waits: no foot of any kind, the canvas has the height (fullpage and the phone's full screen).
    for (const o of [{ placement: "fullpage", width: 1440, height: 900 }, { placement: "mobile", width: 390, height: 844 }]) {
      await mount({ ...o, thread: "thr_a", steer: true });
      await page.until(`!!__q(".t-probe")`);
      assert.equal(await page.run(`!!__q(".dlv-steer-foot, .dlv-steer, .dlv-steer-input")`), false, `${o.placement}: no Steer field`);
      assert.equal(await page.run(`!!__q(".dlv-foot")`), false, `${o.placement}: idle, no foot`);
    }
    await mount({ placement: "fullpage", width: 1440, height: 900, thread: "thr_a", steer: true, edits: EDITS, notes: [note("dnt_d1")] });
    await page.until(`!!__q(".dlv-foot .dlv-tray-foot")`);
    assert.equal(await page.run(`!!__q(".dlv-steer-foot, .dlv-steer")`), false, "what waits is the tray's, never a field's");
    assert.equal(await page.run(`__text(".dlv-tray-summary")`), "Your edits (rev 4 → 6) · 1 note");
    assert.equal(await page.run(`__q(".dlv-tray-foot .dlv-btn.is-primary").getAttribute("aria-label")`), "Send updates to thread");
    await page.run(`(__btn("Send updates to thread").click(), true)`);
    await page.until(`__m.log.calls.some((c) => c.name === "deliverable.note_send_batch")`);
    assert.deepEqual(await batches(), [{ deliverable: "del_u", notes: ["dnt_d1"], thread: "thr_a", edits_from: "rev_4" }]);
    assert.deepEqual(await page.run(`__m.log.steer`), [], "nothing typed: no steer turn");

    await mount({ placement: "mobile", width: 390, height: 844, thread: "thr_a", steer: true, edits: EDITS });
    await page.until(`!!__q(".dlv-send-to")`);
    assert.equal(await page.run(`getComputedStyle(__q(".dlv-send-to")).display`), "none");
    assert.equal(await page.run(`__q(".dlv-tray-foot .dlv-btn.is-primary").getAttribute("aria-label")`), "Send updates to thread");
    const fits = await page.run(`(() => { const f = __q(".dlv-tray-foot").getBoundingClientRect(); const b = __q(".dlv-tray-foot .dlv-btn.is-primary").getBoundingClientRect(); const w = __q(".dlv-tray-summary").getBoundingClientRect(); return b.right <= f.right + 1 && w.left >= f.left - 1 && w.right <= b.left + 1 && innerWidth >= f.right; })()`);
    assert.equal(fits, true, "the tray's words and its send fit a phone");
  });

  test("More's Start thread (#38561): on a file of no thread, sent with what waits; the edits carried when saved, held when not", async () => {
    const item = `[...document.querySelectorAll('[role="menuitem"]')].find((i) => i.textContent.trim() === "Start thread")`;
    const openMore = async () => {
      await page.until(`!!__q('[aria-label="More"]')`);
      await page.run(`(__q('[aria-label="More"]').click(), true)`);
      await page.until(`[...document.querySelectorAll('[role="menuitem"]')].length > 0`);
    };
    // A file with a thread: none (Open thread is how it is reached, where the host offers it).
    await mount({ placement: "fullpage", width: 1440, height: 900, thread: "thr_a" });
    await openMore();
    assert.equal(await page.run(`!!${item}`), false, "a file with a thread: no Start thread");
    await page.run(`(document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })), true)`);
    // No thread, nothing waiting: Start thread starts one.
    await mount({ placement: "fullpage", width: 1440, height: 900, standalone: true });
    await openMore();
    await page.until(`!!${item}`);
    await page.run(`(${item}.click(), true)`);
    await page.until(`__m.log.started === 1`, 10_000);
    assert.deepEqual(await page.run(`__m.log.startOpts`), [{ withEdits: true }]);
    // The phone's More too, with edits saved: carried to the new thread.
    await mount({ placement: "mobile", width: 390, height: 844, standalone: true, edits: EDITS });
    await openMore();
    await page.until(`!!${item}`);
    await page.run(`(${item}.click(), true)`);
    await page.until(`__m.log.started === 1`, 10_000);
    assert.deepEqual(await page.run(`__m.log.startOpts`), [{ withEdits: true }]);
    // A save in conflict: told to leave the edits out; they stay in the tray (#22245 P2-1).
    await mount({ placement: "fullpage", width: 1440, height: 900, standalone: true, staged: true, stagedFails: true, edits: EDITS });
    await openMore();
    await page.until(`!!${item}`);
    await page.run(`(${item}.click(), true)`);
    await page.until(`__m.log.started === 1`, 10_000);
    assert.deepEqual(await page.run(`__m.log.startOpts`), [{ withEdits: false }]);
    await page.until(`/^Your edits \\(rev 4 → 6\\)/.test(__text(".dlv-tray-summary"))`);
  });

  test("More's Upload revised file: offered with a host, committed through it, Uploading then quiet (no Saved flicker)", async () => {
    await mount({ placement: "panel", thread: "thr_a" });
    await page.until(`!!__q('[aria-label="More"]')`);
    assert.equal(await page.run(`!!__q('input[type=file]')`), false, "no host: not offered");
    await mount({ placement: "panel", thread: "thr_a", upload: true });
    await page.until(`!!__q('[aria-label="More"]')`);
    await page.run(`(__q('[aria-label="More"]').click(), true)`);
    await page.until(`[...document.querySelectorAll('[role="menuitem"]')].some((i) => i.textContent.trim() === "Upload revised file")`);
    assert.equal(await page.run(`__q('input[type=file]').getAttribute("accept")`), ".csv,text/csv");
    await page.run(`(() => { document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); const i = __q('input[type=file]'); const dt = new DataTransfer(); dt.items.add(new File(["a,b\\n1,2\\n"], "plan v2.csv", { type: "text/csv" })); i.files = dt.files; i.dispatchEvent(new Event("change", { bubbles: true })); return true; })()`);
    await page.until(`__m.log.uploads.length === 1`);
    assert.deepEqual(await page.run(`__m.log.uploads`), [{ name: "plan v2.csv", size: 8 }]);
    await page.until(`__m.log.said.length === 1 && !/Uploading/.test(__text(".dlv-save"))`);
    assert.notEqual(await page.run(`__text(".dlv-save")`), "Saved", "instant auto-save: no Saved word");
    assert.deepEqual(await page.run(`__m.log.said`), ["Revised file uploaded"]);
  });
  test("P1-1: Send saves the edits a file has staged first, then sends them; a save that fails keeps the edits back alone (n3)", async () => {
    // An editor with 3 cell edits staged and never saved by itself (the Office adapter keeps them until Save).
    await mount({ placement: "panel", thread: "thr_a", staged: true, notes: [note("dnt_d1")], edits: EDITS });
    await page.until(`!!__q(".dlv-tray-foot")`);
    // Instant auto-save (#43660): edits waiting to save themselves are never counted in the tray (no flicker); Send
    // still saves them first.
    assert.doesNotMatch(await page.run(`__text(".dlv-tray-summary")`), /cell edit/, "edits waiting their pause are not counted");
    await page.run(`(__btn("Send updates to thread").click(), true)`);
    await page.until(`__m.log.calls.some((c) => c.name === "deliverable.note_send_batch")`, 10_000);
    const sent = await page.run(`__m.log.calls.map((c) => ({ name: c.name, after: c.at >= window.__flushedAt }))`);
    assert.deepEqual(sent, [{ name: "deliverable.note_send_batch", after: true }], "saved first, then one batch");

    await mount({ placement: "panel", thread: "thr_a", staged: true, stagedFails: true, notes: [note("dnt_d1")], edits: EDITS });
    await page.until(`!!__q(".dlv-tray-foot")`);
    await page.run(`(__btn("Send updates to thread").click(), true)`);
    // `#22245` n3: a save that fails keeps the edits back, never the rest: the draft goes alone, the edits wait.
    await page.until(`__m.log.calls.some((c) => c.name === "deliverable.note_send_batch")`, 10_000);
    assert.deepEqual(await batches(), [{ deliverable: "del_u", notes: ["dnt_d1"], thread: "thr_a" }], "no edits_from");
    await page.until(`/^Your edits \\(rev 4 → 6\\)/.test(__text(".dlv-tray-summary"))`);

    // Edits alone: the save's own words stop the send, and nothing goes.
    await mount({ placement: "panel", thread: "thr_a", staged: true, stagedFails: true, edits: EDITS });
    await page.until(`!!__q(".dlv-tray-foot")`);
    await page.run(`(__btn("Send updates to thread").click(), true)`);
    await page.until(`!!__q(".dlv-tray-foot .dlv-error")`, 10_000);
    assert.equal(await page.run(`__text(".dlv-tray-foot .dlv-error")`), "A newer version was saved meanwhile.", "the file's own words");
    assert.deepEqual(await page.run(`__m.log.calls`), [], "nothing sent");

    // `#22245` P2-1: with no thread, Start thread still goes while the save is in conflict, told to leave the edits out;
    // they stay in the tray.
    await mount({ placement: "panel", standalone: true, staged: true, stagedFails: true, edits: EDITS });
    await page.until(`!!__q(".dlv-tray-foot")`);
    await page.run(`(__btn("Start thread").click(), true)`);
    await page.until(`__m.log.started === 1`, 10_000);
    assert.deepEqual(await page.run(`__m.log.startOpts`), [{ withEdits: false }]);
    assert.deepEqual(await batches(), [], "no edits_from to the new thread");
    await page.until(`/^Your edits \\(rev 4 → 6\\)/.test(__text(".dlv-tray-summary"))`);
    // A clean save: Start thread is told to carry them.
    await mount({ placement: "panel", standalone: true, edits: EDITS });
    await page.until(`!!__q(".dlv-tray-foot")`);
    await page.run(`(__btn("Start thread").click(), true)`);
    await page.until(`__m.log.started === 1`, 10_000);
    assert.deepEqual(await page.run(`__m.log.startOpts`), [{ withEdits: true }]);
  });

  test("#25563 r3: the host's saveCheck reads the save as the send does: null once clean, else words (unsaved, conflict, still saving)", async () => {
    // Notice Focus's foot Start thread reads it at once (nothing awaited) and leaves the held edits out on any words.
    const check = () => page.run(`__m.log.saveCheck ? __m.log.saveCheck() : "none"`);
    await mount({ placement: "panel", standalone: true, edits: EDITS });
    await page.until(`!!__q(".dlv-tray-foot")`);
    assert.equal(await check(), null, "clean: the edits go");

    // Staged and not saved yet (an editor that saves only on Save): held back, and the check saves nothing itself.
    await page.run(`(window.__flushedAt = undefined, true)`);
    await mount({ placement: "panel", standalone: true, staged: true, edits: EDITS });
    await page.until(`!!__q(".dlv-tray-foot")`);
    assert.equal(await check(), "Your edits aren't saved yet. Send again in a moment.");
    assert.equal(await page.run(`typeof window.__flushedAt`), "undefined", "nothing flushed by the check");

    await mount({ placement: "panel", standalone: true, conflict: true, edits: EDITS });
    await page.until(`!!__q(".dlv-tray-foot")`);
    assert.equal(await check(), "A newer version was saved meanwhile.", "in conflict: the file's own words");
    assert.deepEqual(await page.run(`__m.log.calls`), [], "the check sends nothing");

    // A save under way (stalled, or still landing): held back until it lands, then clean.
    await mount({ placement: "panel", standalone: true, stalls: true, edits: EDITS });
    await page.until(`!!__q(".dlv-tray-foot")`);
    assert.equal(await check(), "Your edits are still saving. Send again in a moment.");
    await page.run(`(window.__savedAt = undefined, true)`);
    await mount({ placement: "panel", standalone: true, saving: true, edits: EDITS });
    await page.until(`!!__q(".dlv-tray-foot")`);
    assert.equal(await check(), "Your edits are still saving. Send again in a moment.");
    await page.until(`typeof window.__savedAt === "number"`, 5_000);
    assert.equal(await check(), null, "landed: clean");

    // Gone with its surface: the host is handed null.
    await page.run(`(window.__kept = __m.log, __m.dispose(), window.__m = null, true)`);
    assert.equal(await page.run(`window.__kept.saveCheck`), null);
  });

  test("P2-3: the playhead's anchor keeps following after a note is added; a place picked by hand is let go", async () => {
    await mount({ placement: "panel", thread: "thr_a", notesOpen: true });
    await page.until(`!!__q(".dlv-notes-field")`);
    const add = async (body) => {
      const before = await page.run(`__m.log.calls.filter((c) => c.name === "deliverable.note_add").length`);
      await page.run(`(() => { const t = __q(".dlv-notes-field textarea"); t.value = ${J(body)}; t.dispatchEvent(new InputEvent("input", { bubbles: true })); return true; })()`);
      await page.run(`new Promise((r) => setTimeout(r, 50))`);
      await page.run(`(__q(".dlv-notes-field button[type=submit]").click(), true)`);
      await page.until(`__m.log.calls.filter((c) => c.name === "deliverable.note_add").length > ${before}`);
      await page.run(`new Promise((r) => setTimeout(r, 100))`);
    };
    await page.run(`(__q(".t-moment").click(), true)`);
    await page.until(`__text(".dlv-target .dlv-chip-text") === "at 0:12"`);
    await add("First take");
    assert.equal(await page.run(`__text(".dlv-target .dlv-chip-text")`), "at 0:12", "still on the playhead, never Whole file");
    await page.run(`(__q(".t-pick").click(), true)`);
    await page.until(`__text(".dlv-target .dlv-chip-text") === "S!A1"`);
    await add("A cell");
    await page.until(`__text(".dlv-target .dlv-chip-text") === "Whole file"`);
    // `#22245` n4: a range marked on the timeline is let go once noted; the next note is not on it again.
    await page.run(`(__q(".t-range").click(), true)`);
    await page.until(`__text(".dlv-target .dlv-chip-text") === "0:12 – 0:52"`);
    await add("This stretch");
    await page.until(`__text(".dlv-target .dlv-chip-text") === "Whole file"`);
  });

  test("P2-4: on a PDF page a finger's swipe stays a scroll and never pins; a tap pins the page", async () => {
    await mount({ placement: "panel", thread: "thr_a", notesOpen: true, pdf: true });
    await page.until(`!!__q(".dla-pdf-page:not([hidden]) canvas") && __q(".dla-pdf-page").getBoundingClientRect().height > 100`, 20_000);
    await page.until(`__q(".dla-pdf-page").hasAttribute("data-annotating")`);
    const at = await page.run(`(() => { const r = __q(".dla-pdf-page").getBoundingClientRect(); return { x: r.left + r.width * 0.5, y: r.top + r.height * 0.8 }; })()`);
    const touch = (type, id, x, y) => `__q(".dla-pdf-page").dispatchEvent(new PointerEvent(${J(type)}, { bubbles: true, pointerType: "touch", pointerId: ${id}, isPrimary: true, button: 0, clientX: ${x}, clientY: ${y} }))`;
    const before = await page.run(`__text(".dlv-target .dlv-chip-text")`);
    assert.equal(before, "Whole file");
    // A swipe: down, moved, then taken over by the browser's scroll.
    // Each event in a tick of its own, as a finger's come.
    const tick = () => page.run(`new Promise((r) => setTimeout(r, 30))`);
    for (const e of [touch("pointerdown", 7, at.x, at.y), touch("pointermove", 7, at.x, at.y - 60), touch("pointercancel", 7, at.x, at.y - 60)]) {
      await page.run(`(${e}, true)`);
      await tick();
    }
    await page.run(`new Promise((r) => setTimeout(r, 150))`);
    assert.equal(await page.run(`__text(".dlv-target .dlv-chip-text")`), "Whole file", "a scroll never pins");
    // A tap: down and up in place.
    await page.run(`(${touch("pointerdown", 8, at.x, at.y)}, true)`);
    await tick();
    await page.run(`(${touch("pointerup", 8, at.x, at.y)}, true)`);
    await page.until(`/^Page 1/.test(__text(".dlv-target .dlv-chip-text"))`);
  });
});

// ------------------------------------------------------------------------------------------------------------------
// Ask Focus's answer and the pinned files' saves, mounted: the real `AskPin` in Chrome, its pinned files a stand-in
// view that hands it a save state (`saveCheck`, with or without `settle`), and a hub that records every command. The
// held edits go back with the answer (`return_edits`) only once every pinned file's save has landed.

const ASK_ENTRY = `import { createSignal } from "solid-js";
import { render } from "@solidjs/web";
import { AskPin } from ${J(resolve(SRC, "asks/AskPin.tsx"))};
import { pressCounts } from ${J(resolve(SRC, "asks/focusQueue.ts"))};
import { clearReplies, queueReply, queuedReplies, renameQueuedReply, takeBatchReplies } from ${J(resolve(SRC, "deliverables/replyQueue.ts"))};

let rev = 0;
function mount(o: any) {
  rev++;
  const w = window as any;
  w.__pins = o.pins;
  w.__files = o.files;
  w.__calls = [];
  w.__toasts = [];
  w.__settledAt = {};
  w.__toldAt = {};
  // The replies waiting (file, note, words), the notes the hub no longer has (discarded on another device), and those
  // it holds as drafts still. mute: it cannot be asked about a note.
  for (const p of o.pins) clearReplies(p.deliverable);
  for (const [file, note, words] of o.replies ?? []) queueReply(file, note, words);
  w.__goneNotes = o.gone ?? [];
  w.__draftNotes = o.drafts ?? [];
  w.__mute = !!o.mute;
  w.__asked = [];
  w.__gate = null;
  w.__voice = null;
  // rename: [file, stand-in, name], the hub naming a draft just added as it is first asked about a note.
  w.__onAsk = o.rename ? () => renameQueuedReply(...(o.rename as [string, string, string])) : null;
  const el = document.createElement("div");
  document.body.append(el);
  const log = { carried: [] as any[], held: [] as string[] };
  let carry: any = null;
  // sync: the ask's row told again at a new revision, all else on it the same. extra: the ask's own notes, moved.
  const [row, setRow] = createSignal(rev);
  const [extra, setExtra] = createSignal(o.extraNotes);
  const dispose = render(
    () => (
      <AskPin
        ask="ask_1"
        // Other files on the ask move its revision, as on the hub: those of the case before are never drawn first.
        askRev={row()}
        answerable={row() > 0}
        verdict
        part={o.part}
        extraNotes={extra()}
        composer={o.part ? (p: any) => ((w.__voice = (mic: string, on: boolean) => p.onVoice?.(mic, on)), (<textarea class="t-changes" value={p.text} ref={(f: any) => p.area(f, true)} onInput={(e: any) => p.onText(e.currentTarget.value, false)} />)) : undefined}
        // As the ask's screen takes a press: only one its buttons had stood still for.
        onAnswer={(_e: MouseEvent, v: "yes" | "no") => void (pressCounts("ask:ask_1", performance.now()) ? carry?.run(v).then((ok: boolean) => log.carried.push({ v, ok, at: performance.now() })) : log.held.push(v))}
        onCarry={(c: any) => (carry = c)}
      />
    ),
    el,
  );
  return { el, log, sync: () => void setRow(++rev), reply: (file: string, note: string, words: string | null) => queueReply(file, note, words), extra: (n: number) => void setExtra(n), dispose: () => (dispose(), el.remove()) };
}

/** The replies a send could take now: none left on its way by an answer that stopped. */
const free = (id: string) => {
  const t = takeBatchReplies(id);
  const ids = t.replies.map((r) => r.note);
  t.done(false);
  return ids;
};
(window as any).__t = { mount, free, counts: () => pressCounts("ask:ask_1", performance.now()), queued: (id: string) => [...queuedReplies(id)] };
(window as any).__ready = true;
`;

const ASK_STUBS = {
  "sync.ts": `export const link = () => 1;
export const status = () => ({ member: "mem_1" });
export const lineReady = () => true;
export const lowBandwidthMode = () => "auto";
export const read = async () => ({ deliverables: (window as any).__pins });
export const send = () => ({ answer: Promise.resolve({ ok: true }) });
export const the = () => { throw new Error("no line in this test"); };
`,
  "route.ts": `export const phone = () => false;
export const beforeLeave = () => () => {};
`,
  "kit/Toast.tsx": `export const TOAST_HOST = ".u-toasts";
export function toast(t: any) { (window as any).__toasts.push(typeof t === "string" ? t : t.text); return "toast"; }
`,
  "deliverables/hubBridge.ts": `export const readPins = async (_s: any) => ({ deliverables: (window as any).__pins });
const ME = { kind: "member", member: "mem_1" };
export const listAllNotes = async (id: string) => ({ notes: ((window as any).__files[id]?.hubDrafts ?? []).map((n: string) => ({ id: n, batch_state: "draft", author: ME })) });
export const listNotes = async (_id: string, a: any) => {
  const w = window as any;
  w.__asked.push(a.note);
  w.__onAsk?.();
  w.__onAsk = null;
  if (w.__mute) throw new Error("offline");
  const said = { notes: w.__goneNotes.includes(a.note) ? [] : [{ id: a.note, batch_state: w.__draftNotes.includes(a.note) ? "draft" : "sent" }], more: false };
  // What the hub said as it was asked, on its way for as long as the case holds it.
  if (w.__gate) await w.__gate;
  return said;
};
export const getDeliverable = async (id: string) => ({ deliverable: { id, name: id, archived: false }, head: null, proposed: [] });
export const listRevisions = async () => ({ revisions: [] });
export const hubHoldsEdits = () => true;
const heard = new Map<string, Set<() => void>>();
export const onDeliverableChanged = (id: string, fn: () => void) => {
  heard.set(id, (heard.get(id) ?? new Set()).add(fn));
  return () => void heard.get(id)?.delete(fn);
};
(window as any).__changed = (id: string) => [...(heard.get(id) ?? [])].forEach((fn) => fn());
export async function sendDeliverableCommand(name: string, args: any) {
  // As the hub: one reply on no note, or on a draft, refuses the whole answer.
  for (const r of args.replies ?? []) {
    if ((window as any).__goneNotes.includes(r.note)) throw new Error("No such note " + r.note);
    if ((window as any).__draftNotes.includes(r.note)) throw new Error(r.note + " is a draft: a draft is sent before it is replied to");
  }
  (window as any).__calls.push({ name, args, at: performance.now() });
  await new Promise((r) => setTimeout(r, 10));
  return {};
}
`,
  // A pinned file's view: hands the ask its save state as the surface does (the very function; \`settle\` on it when
  // the case says; \`savedVersion\` when it says, "none" standing for undefined), and tells it what the file holds once
  // loaded. A save that lands (\`landRev\`) moves the hub's pins at once (\`pinsAfter\`), and the view tells its new head
  // \`loadedAfterMs\` later, as the view's own read after a save does on a slow line, with the held edits that read
  // found (\`editsAfter\`; left out, the same as on load). \`settleMs: "never"\`: a save that never lands. \`away\`: its
  // machine is, so it never tells what it holds.
  "deliverables/DeliverableView.tsx": `import { onCleanup } from "solid-js";
const AGENT = { kind: "thread", thread: "thr_agent" };
const ME = { kind: "member", member: "mem_1" };
export function DeliverableView(props: any) {
  const w = window as any;
  const id = props.target.id;
  const f = w.__files[id];
  const st = { why: f.why ?? null };
  const check: any = () => st.why;
  const rev1 = { id: "rev_1", deliverable: id, seq: 1, state: "committed", parents: [], actor: AGENT, summary: "", created_at: 0, byte_size: 1 };
  const tell = (head: any, revisions: any[], edits: any = f.edits ?? null) =>
    props.onLoaded?.({ deliverable: { id, name: id }, revision: rev1, head, revisions, drafts: (f.draftIds ?? []).length, draftIds: f.draftIds ?? [], notesRev: f.notesRev, edits });
  if (f.settleMs === "never") check.settle = () => new Promise(() => {});
  else if (f.settleMs !== undefined) {
    check.settle = () =>
      new Promise((done) =>
        setTimeout(() => {
          if ("settleTo" in f) st.why = f.settleTo;
          w.__settledAt[id] = performance.now();
          if (f.landRev) {
            if (f.pinsAfter) w.__pins = f.pinsAfter;
            const rev2 = { ...rev1, id: f.landRev, seq: 2, parents: ["rev_1"], actor: ME };
            setTimeout(() => {
              w.__toldAt[id] = performance.now();
              tell(rev2, [rev1, rev2], "editsAfter" in f ? f.editsAfter : (f.edits ?? null));
            }, f.loadedAfterMs ?? 0);
          }
          done(st.why);
        }, f.settleMs),
      );
  }
  if ("savedVersion" in f) check.savedVersion = () => (f.savedVersion === "none" ? undefined : f.savedVersion);
  props.saveCheck?.(check);
  onCleanup(() => props.saveCheck?.(null));
  if (!f.away) queueMicrotask(() => tell(rev1, [rev1]));
  // The view reads its notes again and tells these drafts, its newest note at \`notesRev\` (left out, as it was).
  (w.__tellDrafts ??= {})[id] = (draftIds: string[], notesRev = f.notesRev) => {
    f.draftIds = draftIds;
    f.notesRev = notesRev;
    tell(rev1, [rev1]);
  };
  return <div class="t-file" data-id={id}>{id}</div>;
}
`,
};

describe("Ask Focus: the held edits go with an answer only once every pinned file's save landed, in Chrome", () => {
  let page;
  let h;
  before(async () => {
    h = await harness({ entry: ASK_ENTRY, stubs: ASK_STUBS });
    page = h.page;
  });
  after(async () => {
    await page?.run(`(window.__m?.dispose(), true)`).catch(() => {});
    await h?.close();
  });
  const HELD = { fromRevision: "rev_0", fromSeq: 0, toRevision: "rev_1", toSeq: 1, editRevisionIds: ["rev_1"], headline: "Your edits" };
  const pin = (deliverable) => ({ deliverable, name: `${deliverable}.md`, media_type: "text/markdown", revision: "rev_1", head_revision: "rev_1", pinned_state: "committed", is_stale: false });
  /** Mounts the ask, waits for its answers once every file loaded, presses the first (or the second), and says what was sent. */
  const answer = async (o, which = "first") => {
    const btn = which === "second" ? `.akp-answers .btn:not(.pri)` : `.akp-answers .btn.pri`;
    await page.run(`(window.__m?.dispose(), window.__m = __t.mount(${J(o)}), true)`);
    await page.until(`document.querySelectorAll(".t-file").length === ${o.pins.length} && !!document.querySelector(${J(btn)})`);
    // Every file told what it holds (`onLoaded`, a microtask after mount).
    await page.run(`new Promise((r) => setTimeout(r, 30))`);
    // The ask has stood still since a case before closed its What changes? for what arrived.
    await page.until(`__t.counts()`, 5_000);
    const label = await page.run(`document.querySelector(${J(btn)}).textContent.trim()`);
    const pressedAt = await page.run(`(document.querySelector(${J(btn)}).click(), performance.now())`);
    await page.until(`__m.log.carried.length === 1`, 20_000);
    const out = await page.run(`({ calls: window.__calls.filter((c) => c.name === "deliverable.answer_review"), carried: __m.log.carried, settledAt: window.__settledAt, toldAt: window.__toldAt, toasts: window.__toasts })`);
    return { ...out, label, pressedAt };
  };

  test("a pinned file unsaved, in conflict, or still saving once settled: the answer goes without return_edits", async () => {
    for (const [what, file] of [
      ["unsaved (no settle)", { why: "Unsaved changes" }],
      ["unsaved, settle could not save it", { why: "Unsaved changes", settleMs: 20, settleTo: "Unsaved changes" }],
      ["in conflict", { why: null, settleMs: 20, settleTo: "A newer version was saved meanwhile." }],
      ["a save that never lands in time", { why: "Saving…", settleMs: 50, settleTo: "Saving…" }],
    ]) {
      const r = await answer({ pins: [pin("del_a")], files: { del_a: { ...file, draftIds: ["dnt_a"], edits: HELD } } });
      assert.equal(r.carried[0]?.ok, true, what);
      assert.equal(r.calls.length, 1, `${what}: one answer_review ${J(r)}`);
      assert.deepEqual(r.calls[0].args, { ask: "ask_1", attached_note_ids: ["dnt_a"] }, `${what}: the drafts go, the held edits wait`);
      assert.ok(!("return_edits" in r.calls[0].args), what);
    }
  });

  test("two pinned files, one of them not saved: neither file's held edits are asked for", async () => {
    const r = await answer({
      pins: [pin("del_a"), pin("del_b")],
      files: { del_a: { why: null, draftIds: ["dnt_a"], edits: HELD }, del_b: { why: "Unsaved changes", settleMs: 20, settleTo: "Unsaved changes", edits: HELD } },
    });
    assert.equal(r.calls.length, 1, J(r));
    assert.deepEqual(r.calls[0].args, { ask: "ask_1", attached_note_ids: ["dnt_a"] });
    // And the other way round: the first file dirty, the second clean.
    const r2 = await answer({
      pins: [pin("del_a"), pin("del_b")],
      files: { del_a: { why: "Unsaved changes", edits: HELD }, del_b: { why: null, settleMs: 10, settleTo: null, draftIds: ["dnt_b"], edits: HELD } },
    });
    assert.deepEqual(r2.calls.map((c) => c.args), [{ ask: "ask_1", attached_note_ids: ["dnt_b"] }]);
  });

  test("a save in flight at the press: the answer waits for it to land, then asks for the held edits back", async () => {
    const r = await answer({ pins: [pin("del_a")], files: { del_a: { why: "Saving…", settleMs: 400, settleTo: null, landRev: "rev_2", draftIds: ["dnt_a"], edits: HELD } } });
    assert.equal(r.calls.length, 1, J(r));
    assert.deepEqual(r.calls[0].args, { ask: "ask_1", attached_note_ids: ["dnt_a"], return_edits: true });
    assert.ok(r.settledAt.del_a >= r.pressedAt + 350, "the settle ran its course");
    assert.ok(r.calls[0].at >= r.settledAt.del_a, "sent only once the save landed");
    // Two files, both still saving at the press, both landing: the edits go, after the later one. Two 250 ms saves land
    // well inside 420 ms together; one after the other they would take 500.
    const r2 = await answer({
      pins: [pin("del_a"), pin("del_b")],
      files: {
        del_a: { why: "Saving…", settleMs: 250, settleTo: null, landRev: "rev_2", edits: HELD },
        del_b: { why: "Saving…", settleMs: 250, settleTo: null, landRev: "rev_2", draftIds: ["dnt_b"] },
      },
    });
    assert.deepEqual(r2.calls.map((c) => c.args), [{ ask: "ask_1", attached_note_ids: ["dnt_b"], return_edits: true }]);
    assert.ok(r2.calls[0].at >= Math.max(r2.settledAt.del_a, r2.settledAt.del_b));
    const last = Math.max(r2.settledAt.del_a, r2.settledAt.del_b) - r2.pressedAt;
    assert.ok(last < 420, `both settled together, never one after the other (${Math.round(last)} ms)`);
  });

  test("a save that never lands (its line dropped): the answer goes at the bound, without the held edits", async () => {
    const r = await answer({ pins: [pin("del_a")], files: { del_a: { why: "Saving…", settleMs: "never", draftIds: ["dnt_a"], edits: HELD } } });
    assert.deepEqual(r.calls.map((c) => c.args), [{ ask: "ask_1", attached_note_ids: ["dnt_a"] }]);
    const took = r.carried[0].at - r.pressedAt;
    assert.ok(took >= 7_500 && took < 9_500, `the busy bar ends at the 8 s bound (${Math.round(took)} ms)`);
  });

  test("Approve with a save in flight: the yes waits for the view to tell the head the save made, then approves it", async () => {
    // The view's read after the save lands 300 ms after the save resolved (a slow line): the yes is checked against the
    // head the save made, never refused as "changed since it loaded" over the member's own edit.
    const me = { kind: "member", member: "mem_1" };
    const after = [{ ...pin("del_a"), head_revision: "rev_2", is_stale: true, moved_by: me }];
    const r = await answer({ pins: [pin("del_a")], files: { del_a: { why: "Saving…", settleMs: 100, settleTo: null, landRev: "rev_2", pinsAfter: after, loadedAfterMs: 300, edits: HELD } } });
    assert.equal(r.label, "Approve");
    assert.deepEqual(r.carried.map((c) => [c.v, c.ok]), [["yes", true]], J(r));
    assert.deepEqual(r.calls.map((c) => c.args), [{ ask: "ask_1", edited_revision: "rev_2", attached_note_ids: [], return_edits: true }]);
    assert.deepEqual(r.toasts, [], "no \"The file changed since it loaded\"");
    assert.ok(r.calls[0].at >= r.toldAt.del_a, "checked once the view told the new head");
  });

  test("a member's first edit, its held edits told only by the read after its save: Request changes asks for them back", async () => {
    // Nothing held at mount (`edits: null`): the save in flight at the press makes the first held edits, and the view's
    // read after it (300 ms after the save resolved) is the first to say so. The answer waits for that read, so what the
    // pinned file carries is read after it and the held edits go with the no; a no approves nothing, so no revision.
    const me = { kind: "member", member: "mem_1" };
    const after = [{ ...pin("del_a"), head_revision: "rev_2", is_stale: true, moved_by: me }];
    const file = { why: "Saving…", settleMs: 100, settleTo: null, landRev: "rev_2", pinsAfter: after, loadedAfterMs: 300, edits: null, editsAfter: HELD };
    const r = await answer({ pins: [pin("del_a")], files: { del_a: file } }, "second");
    assert.equal(r.label, "Request changes");
    assert.deepEqual(r.carried.map((c) => [c.v, c.ok]), [["no", true]], J(r));
    assert.deepEqual(r.calls.map((c) => c.args), [{ ask: "ask_1", attached_note_ids: [], return_edits: true }]);
    assert.ok(r.calls[0].at >= r.toldAt.del_a, "read once the view told what the save made");
    assert.deepEqual(r.toasts, []);
    // The same first edit approved: the yes approves the revision the save made, and its held edits go with it.
    const y = await answer({ pins: [pin("del_a")], files: { del_a: file } });
    assert.deepEqual(y.carried.map((c) => [c.v, c.ok]), [["yes", true]], J(y));
    assert.deepEqual(y.calls.map((c) => c.args), [{ ask: "ask_1", edited_revision: "rev_2", attached_note_ids: [], return_edits: true }]);
    assert.ok(y.calls[0].at >= y.toldAt.del_a);
    assert.deepEqual(y.toasts, []);
  });

  test("a save that made no revision (its edits dropped): no wait for a new head", async () => {
    const r = await answer({ pins: [pin("del_a")], files: { del_a: { why: "Unsaved changes", settleMs: 50, settleTo: null, savedVersion: "none", edits: HELD } } });
    assert.deepEqual(r.calls.map((c) => c.args), [{ ask: "ask_1", attached_note_ids: [], return_edits: true }]);
    const took = r.carried[0].at - r.pressedAt;
    assert.ok(took < 1_000, `never the bound (${Math.round(took)} ms)`);
  });

  test("every pinned file saved (a read with no settle): Approve asks for the held edits back", async () => {
    const r = await answer({ pins: [pin("del_a"), pin("del_b")], files: { del_a: { why: null, edits: HELD }, del_b: { why: null } } });
    assert.equal(r.label, "Approve");
    assert.deepEqual(r.carried.map((c) => [c.v, c.ok]), [["yes", true]]);
    assert.deepEqual(r.calls.map((c) => c.args), [{ ask: "ask_1", attached_note_ids: [], return_edits: true }]);
    assert.deepEqual(r.toasts, [], "nothing said");
  });

  // waves/active #56237 Minor 1: a reply whose draft was discarded on another device has no card here to remove it from.
  test("a reply on a note discarded elsewhere: the answer goes with every other reply, on every pinned file", async () => {
    const o = {
      pins: [pin("del_a"), pin("del_b")],
      files: { del_a: { why: null, draftIds: ["dnt_a"] }, del_b: { why: null } },
      replies: [["del_a", "dnt_gone", "Lost"], ["del_a", "dnt_1", "Yes"], ["del_b", "dnt_gone_b", "Lost too"], ["del_b", "dnt_2", "No"]],
      gone: ["dnt_gone", "dnt_gone_b"],
    };
    const r = await answer(o);
    assert.deepEqual(r.toasts, [], "not refused");
    assert.deepEqual(r.carried.map((c) => c.ok), [true]);
    assert.deepEqual(r.calls.map((c) => c.args), [{ ask: "ask_1", attached_note_ids: ["dnt_a"], replies: [{ note: "dnt_1", body: "Yes" }, { note: "dnt_2", body: "No" }] }]);
    assert.deepEqual(await page.run(`[__t.queued("del_a"), __t.queued("del_b")]`), [[], []]);
  });

  test("Send notes for nothing but such a reply: What changes? opens, never a no that says nothing", async () => {
    const o = { pins: [pin("del_a")], files: { del_a: { why: null } }, part: "part_1", replies: [["del_a", "dnt_gone", "Lost"]], gone: ["dnt_gone"] };
    const r = await answer(o);
    assert.match(r.label, /^Send notes/, "counted until the hub is asked");
    assert.deepEqual(r.carried.map((c) => [c.v, c.ok]), [["no", "prompted"]], "told apart from a refusal (false)");
    assert.deepEqual([r.calls, r.toasts], [[], []]);
    assert.equal(await page.run(`!!document.querySelector(".akp-answers .t-changes")`), true);
    // With its note still there, the same press sends it.
    const s = await answer({ ...o, gone: [] });
    assert.deepEqual(s.calls.map((c) => c.args), [{ ask: "ask_1", attached_note_ids: [], replies: [{ note: "dnt_gone", body: "Lost" }] }]);
  });

  // waves/active #57968 Minor 1: a Send refused turns its note back into a draft, with the reply written meanwhile on it.
  test("a reply on a note still a draft waits, as in the file's own Send: the answer goes with the draft and the rest", async () => {
    const o = {
      pins: [pin("del_a"), pin("del_b")],
      // del_b's view has not told its draft yet: the hub's word alone names it.
      files: { del_a: { why: null, draftIds: ["dnt_d"] }, del_b: { why: null } },
      replies: [["del_a", "dnt_d", "Waits"], ["del_a", "dnt_1", "Yes"], ["del_b", "dnt_d2", "Waits too"], ["del_b", "dnt_2", "No"]],
      drafts: ["dnt_d", "dnt_d2"],
    };
    const r = await answer(o);
    assert.deepEqual(r.toasts, [], "not refused");
    assert.deepEqual(r.carried.map((c) => c.ok), [true]);
    assert.deepEqual(r.calls.map((c) => c.args), [{ ask: "ask_1", attached_note_ids: ["dnt_d"], replies: [{ note: "dnt_1", body: "Yes" }, { note: "dnt_2", body: "No" }] }]);
    assert.deepEqual(await page.run(`[__t.queued("del_a"), __t.queued("del_b")]`), [[["dnt_d", "Waits"]], [["dnt_d2", "Waits too"]]], "still on their files, for the next send");
    // The hub cannot be asked about a note: one on a draft the answer itself carries still waits.
    const m = await answer({ pins: [pin("del_a")], files: { del_a: { why: null, draftIds: ["dnt_d"] } }, replies: [["del_a", "dnt_d", "Waits"]], drafts: ["dnt_d"], mute: true });
    assert.deepEqual([m.toasts, m.calls.map((c) => c.args)], [[], [{ ask: "ask_1", attached_note_ids: ["dnt_d"] }]]);
  });

  // waves/active #59542 Minor 1: the file's view has not told of the draft (its last read missed it).
  test("Send notes for nothing but a reply that stays back: What changes? opens, never a no that says nothing", async () => {
    const o = { pins: [pin("del_a")], files: { del_a: { why: null } }, part: "part_1", replies: [["del_a", "dnt_d", "Waits"]], drafts: ["dnt_d"] };
    const r = await answer(o);
    assert.equal(r.label, "Send notes", "counted: nothing here knows its note is a draft");
    assert.deepEqual(r.carried.map((c) => [c.v, c.ok]), [["no", "prompted"]]);
    assert.deepEqual([r.calls, r.toasts], [[], []]);
    assert.equal(await page.run(`!!document.querySelector(".akp-answers .t-changes")`), true);
    assert.deepEqual(await page.run(`[__t.queued("del_a"), __t.free("del_a")]`), [[["dnt_d", "Waits"]], ["dnt_d"]], "still waiting, and free for the next send");
    // Anything else that goes makes the no worth sending: another reply, a held edit, a note elsewhere on the ask.
    const reply = await answer({ ...o, replies: [...o.replies, ["del_a", "dnt_1", "Yes"]] });
    assert.deepEqual(reply.calls.map((c) => c.args), [{ ask: "ask_1", attached_note_ids: [], replies: [{ note: "dnt_1", body: "Yes" }] }]);
    const edit = await answer({ ...o, files: { del_a: { why: null, edits: HELD } } });
    assert.deepEqual(edit.calls.map((c) => c.args), [{ ask: "ask_1", attached_note_ids: [], return_edits: true }]);
    const elsewhere = await answer({ ...o, extraNotes: 1 });
    assert.deepEqual([elsewhere.carried.map((c) => c.ok), elsewhere.calls], [[true], []], "the ask's own screen sends that note");
    // Held edits kept back by a save that is not done are not going either.
    const unsaved = await answer({ ...o, files: { del_a: { why: "Unsaved changes", edits: HELD } } });
    assert.deepEqual([unsaved.carried.map((c) => c.ok), unsaved.calls], [["prompted"], []]);
  });

  // waves/active #63605 Minor: the reply that stays back is still counted, and every sync closed the prompt just opened.
  test("the empty What changes? stays open as the ask's row syncs, and closes only as a note arrives", async () => {
    const open = () => page.run(`!!document.querySelector(".akp-answers .t-changes")`);
    const settle = () => page.run(`new Promise((r) => setTimeout(r, 60))`);
    const sync = async () => {
      await page.run(`(__m.sync(), true)`);
      await settle();
    };
    const o = { pins: [pin("del_a")], files: { del_a: { why: null } }, part: "part_1" };
    const r = await answer({ ...o, replies: [["del_a", "dnt_d", "Waits"]], drafts: ["dnt_d"] });
    assert.deepEqual(r.carried.map((c) => c.ok), ["prompted"]);
    assert.equal(await open(), true);
    for (let i = 0; i < 3; i++) {
      await sync();
      assert.equal(await open(), true, `open and empty after sync ${i + 1}`);
    }
    const buttons = () => page.run(`[...document.querySelectorAll(".akp-answers .btn")].map((b) => b.textContent.trim())`);
    // The reply counted already (1), a note that can go arrives (2): it takes over all the same.
    await page.run(`(__m.extra(1), true)`);
    await settle();
    assert.equal(await open(), false, "a note arrived over the one counted: Send notes, one tap");
    assert.deepEqual(await buttons(), ["Send notes (2)", "Approve"]);

    // The same with words in it: it stays, its words kept.
    const w = await answer({ ...o, replies: [["del_a", "dnt_d", "Waits"]], drafts: ["dnt_d"] });
    assert.deepEqual(w.carried.map((c) => c.ok), ["prompted"]);
    await page.run(`((f) => { f.value = "Shorter"; f.dispatchEvent(new InputEvent("input", { bubbles: true })); return true; })(document.querySelector(".akp-answers .t-changes"))`);
    await settle();
    await page.run(`(__m.extra(1), true)`);
    await settle();
    assert.equal(await page.run(`document.querySelector(".akp-answers .t-changes")?.value ?? null`), "Shorter", "its words stay");

    // None counted, the prompt opened at the press: a sync leaves it, and a note arriving takes over from it.
    await page.run(`(window.__m?.dispose(), window.__m = __t.mount(${J(o)}), true)`);
    await page.until(`!!document.querySelector(".akp-answers [data-req]")`);
    await settle();
    await page.run(`(document.querySelector(".akp-answers [data-req]").click(), true)`);
    await page.until(`!!document.querySelector(".akp-answers .t-changes")`);
    await sync();
    assert.equal(await open(), true, "nothing arrived");
    await page.run(`(__m.extra(1), true)`);
    await settle();
    assert.equal(await open(), false, "a note arrived: Send notes, one tap");
    assert.deepEqual(await buttons(), ["Send notes", "Approve"]);
  });

  // waves/active #105678 M1: what arrives is what can go, never the count alone.
  const OVER_HELD = { pins: [pin("del_a")], files: { del_a: { why: null } }, part: "part_1", replies: [["del_a", "dnt_d", "Waits"]], drafts: ["dnt_d", "dnt_e"] };
  const promptOpen = () => page.run(`!!document.querySelector(".akp-answers .t-changes")`);
  const answersShown = () => page.run(`[...document.querySelectorAll(".akp-answers .btn")].map((b) => b.textContent.trim())`);
  /** Runs it in the page, and lets the hub's word on any reply come back. */
  const then = async (code) => {
    await page.run(`(${code}, true)`);
    await page.run(`new Promise((r) => setTimeout(r, 60))`);
  };

  test("a reply that arrives on a draft too leaves the empty What changes? open; one that can go closes it", async () => {
    const r = await answer(OVER_HELD);
    assert.deepEqual(r.carried.map((c) => c.ok), ["prompted"]);
    await then(`window.__asked = []`);
    await then(`__m.reply("del_a", "dnt_e", "Waits too")`);
    assert.equal(await promptOpen(), true, "1 -> 2 counted, and neither can go");
    assert.deepEqual(await page.run(`window.__asked`), ["dnt_e"], "the one that arrived is asked about, once");
    await then(`__m.sync()`);
    await then(`__m.reply("del_a", "dnt_e", "Waits too, edited")`);
    assert.equal(await promptOpen(), true, "nor as it syncs, or is edited");
    assert.deepEqual(await page.run(`window.__asked`), ["dnt_e"]);
    // One on a note discarded elsewhere leaves the queue, and the prompt stays.
    await then(`(window.__goneNotes = ["dnt_gone"], __m.reply("del_a", "dnt_gone", "Lost"))`);
    assert.equal(await promptOpen(), true);
    assert.deepEqual(await page.run(`__t.queued("del_a").map(([note]) => note)`), ["dnt_d", "dnt_e"]);
    await then(`__m.reply("del_a", "dnt_1", "Yes")`);
    assert.equal(await promptOpen(), false, "one that can go: Send notes, one tap");
    assert.deepEqual(await answersShown(), ["Send notes (3)", "Approve"]);

    // Opened at the press with nothing counted: the same.
    await page.run(`(window.__m?.dispose(), window.__m = __t.mount(${J({ ...OVER_HELD, replies: [] })}), true)`);
    await page.until(`!!document.querySelector(".akp-answers [data-req]")`);
    await then(`document.querySelector(".akp-answers [data-req]").click()`);
    await then(`__m.reply("del_a", "dnt_e", "Waits")`);
    assert.equal(await promptOpen(), true, "0 -> 1 counted, and it cannot go");

    // The hub cannot say: it takes over, as what is counted would be sent.
    await then(`(window.__mute = true, __m.reply("del_a", "dnt_1", "Yes"))`);
    assert.equal(await promptOpen(), false);
  });

  test("a reply that can go never closes a What changes? with words in it", async () => {
    await answer(OVER_HELD);
    await then(`((f) => { f.value = "Shorter"; f.dispatchEvent(new InputEvent("input", { bubbles: true })); })(document.querySelector(".akp-answers .t-changes"))`);
    await then(`__m.reply("del_a", "dnt_1", "Yes")`);
    assert.equal(await page.run(`document.querySelector(".akp-answers .t-changes")?.value ?? null`), "Shorter");
  });

  test("the file's view tells that the reply counted is on a draft: the draft can go, so the empty What changes? closes", async () => {
    const r = await answer(OVER_HELD);
    assert.deepEqual(r.carried.map((c) => c.ok), ["prompted"]);
    await then(`window.__tellDrafts.del_a([])`);
    assert.equal(await promptOpen(), true, "told again with no draft: nothing can go");
    await then(`window.__tellDrafts.del_a(["dnt_d"])`);
    assert.equal(await promptOpen(), false, "1 counted before and after, and now it can go");
    assert.deepEqual(await answersShown(), ["Send notes", "Approve"]);
    await page.until(`__t.counts()`, 5_000);
    await then(`document.querySelector(".akp-answers .btn.pri").click()`);
    await page.until(`__m.log.carried.length === 2`);
    assert.deepEqual(await page.run(`window.__calls.map((c) => c.args)`), [{ ask: "ask_1", attached_note_ids: ["dnt_d"] }], "the draft goes, its reply waits");
  });

  // waves/active #105807 m2: the answers come under the pointer by themselves, so they are guarded as an ask that moved.
  test("closed by what arrived, the answers drawn in its place take no press until they have stood a moment", async () => {
    await answer(OVER_HELD);
    await page.run(`(__m.reply("del_a", "dnt_1", "Yes"), true)`);
    // Pressed in the very task that finds them drawn: the tap was on its way to Request changes.
    const at = await page.run(`(async () => {
      const end = performance.now() + 5000;
      while (document.querySelector(".akp-answers .t-changes") && performance.now() < end) await new Promise((r) => setTimeout(r, 0));
      const counts = __t.counts();
      for (const b of document.querySelectorAll(".akp-answers .btn")) b.click();
      return { counts, open: !!document.querySelector(".akp-answers .t-changes") };
    })()`);
    assert.deepEqual(at, { counts: false, open: false });
    await page.run(`new Promise((r) => setTimeout(r, 60))`);
    assert.deepEqual(await page.run(`[__m.log.held, __m.log.carried.length, window.__calls]`), [["no", "yes"], 1, []], "neither answer went");
    await page.until(`__t.counts()`, 5_000);
    await then(`document.querySelector(".akp-answers .btn.pri").click()`);
    await page.until(`__m.log.carried.length === 2`);
    assert.deepEqual(await page.run(`window.__calls.map((c) => c.args)`), [{ ask: "ask_1", attached_note_ids: [], replies: [{ note: "dnt_1", body: "Yes" }] }], "Send notes, once it has stood");
  });

  // waves/active #105807 m3.
  test("what arrives while What changes?'s mic is in use closes it only once every mic rests, and never with words in it", async () => {
    await answer(OVER_HELD);
    await then(`window.__voice("mic_1", true)`);
    await then(`window.__voice("mic_2", true)`);
    await then(`__m.reply("del_a", "dnt_1", "Yes")`);
    assert.equal(await promptOpen(), true, "recording: it stays");
    await then(`__m.sync()`);
    await then(`window.__voice("mic_2", false)`);
    assert.equal(await promptOpen(), true, "one mic still on");
    await then(`window.__voice("mic_1", false)`);
    assert.equal(await promptOpen(), false, "no words came of it: what arrived takes over");
    assert.deepEqual(await answersShown(), ["Send notes (2)", "Approve"]);

    await answer(OVER_HELD);
    await then(`window.__voice("mic_1", true)`);
    await then(`__m.reply("del_a", "dnt_1", "Yes")`);
    // The words land, then the mic rests.
    await then(`((f) => { f.value = "Shorter"; f.dispatchEvent(new InputEvent("input", { bubbles: true })); window.__voice("mic_1", false); })(document.querySelector(".akp-answers .t-changes"))`);
    assert.equal(await page.run(`document.querySelector(".akp-answers .t-changes")?.value ?? null`), "Shorter");

    // Nothing arrived meanwhile: the mic resting closes nothing.
    await answer(OVER_HELD);
    await then(`window.__voice("mic_1", true)`);
    await then(`window.__voice("mic_1", false)`);
    assert.equal(await promptOpen(), true);
  });

  // waves/active #105807 m1: kept back at the press, or as it arrived; its draft then sent on another device.
  test("a reply kept back is asked about again once its file's notes changed, and never at a read that found nothing new", async () => {
    await answer({ ...OVER_HELD, files: { del_a: { why: null, notesRev: 5 } } });
    await then(`window.__asked = []`);
    await then(`window.__tellDrafts.del_a([])`);
    await then(`window.__tellDrafts.del_a([])`);
    await then(`__m.sync()`);
    assert.deepEqual(await page.run(`window.__asked`), [], "read again, nothing changed: the hub is not asked");
    await then(`window.__tellDrafts.del_a([], 6)`);
    assert.deepEqual(await page.run(`window.__asked`), ["dnt_d"], "a note changed: once");
    assert.equal(await promptOpen(), true, "still a draft");
    await then(`window.__tellDrafts.del_a([])`);
    assert.deepEqual(await page.run(`window.__asked`), ["dnt_d"]);
    await then(`(window.__draftNotes = [], window.__tellDrafts.del_a([], 7))`);
    assert.deepEqual(await page.run(`window.__asked`), ["dnt_d", "dnt_d"]);
    assert.equal(await promptOpen(), false, "sent elsewhere: its reply can go");
    assert.deepEqual(await answersShown(), ["Send notes", "Approve"]);
  });

  test("a file whose view has not told: a reply kept back is asked about again once the file is said changed", async () => {
    await answer({ ...OVER_HELD, files: { del_a: { why: null, away: true } } });
    await then(`window.__asked = []`);
    await then(`__m.sync()`);
    assert.deepEqual(await page.run(`[window.__asked, !!document.querySelector(".akp-answers .t-changes")]`), [[], true]);
    await then(`(window.__draftNotes = [], window.__changed("del_a"))`);
    assert.deepEqual(await page.run(`window.__asked`), ["dnt_d"]);
    assert.equal(await promptOpen(), false);
  });

  // waves/active #106339 Minor 1: no answer is not the hub saying its draft was sent.
  test("a reply kept back stays so when asking again fails: What changes? stays open, and the next read of its file asks once more", async () => {
    await answer({ ...OVER_HELD, files: { del_a: { why: null, notesRev: 5 } } });
    await then(`(window.__asked = [], window.__mute = true, window.__tellDrafts.del_a([], 6))`);
    assert.deepEqual(await page.run(`window.__asked`), ["dnt_d"]);
    assert.equal(await promptOpen(), true, "the read failed: it stays");
    await then(`window.__tellDrafts.del_a([])`);
    assert.deepEqual(await page.run(`window.__asked`), ["dnt_d", "dnt_d"], "never answered: asked again, once a read");
    assert.equal(await promptOpen(), true);
    await then(`(window.__mute = false, window.__tellDrafts.del_a([]))`);
    await then(`window.__tellDrafts.del_a([])`);
    assert.deepEqual(await page.run(`window.__asked.length`), 3, "answered, still a draft: not asked until a note changes");
    assert.equal(await promptOpen(), true);
    await then(`(window.__mute = true, window.__draftNotes = [], window.__tellDrafts.del_a([], 7))`);
    assert.equal(await promptOpen(), true, "sent elsewhere, the hub not heard");
    await then(`(window.__mute = false, window.__tellDrafts.del_a([]))`);
    assert.equal(await promptOpen(), false, "heard: its reply can go");
    assert.deepEqual(await answersShown(), ["Send notes", "Approve"]);

    // A file whose view has not told.
    await answer({ ...OVER_HELD, files: { del_a: { why: null, away: true } } });
    await then(`(window.__mute = true, window.__draftNotes = [], window.__changed("del_a"))`);
    assert.equal(await promptOpen(), true);
    await then(`(window.__mute = false, window.__changed("del_a"))`);
    assert.equal(await promptOpen(), false);
  });

  test("a reply kept back stays so when asking again takes too long, and is asked about at the next read of its file", async () => {
    await answer({ ...OVER_HELD, files: { del_a: { why: null, notesRev: 5 } } });
    await then(`(window.__asked = [], window.__draftNotes = [], window.__gate = new Promise(() => {}), window.__tellDrafts.del_a([], 6))`);
    await then(`window.__tellDrafts.del_a([])`);
    assert.deepEqual(await page.run(`window.__asked`), ["dnt_d"], "on its way: not asked twice");
    // Past the wait for an answer (`GONE_READ_MS`).
    await page.run(`(window.__past = false, setTimeout(() => (window.__past = true), 5_200), true)`);
    await page.until(`window.__past`, 10_000);
    assert.equal(await promptOpen(), true, "no answer in time: it stays");
    await then(`(window.__gate = null, window.__tellDrafts.del_a([]))`);
    assert.deepEqual(await page.run(`window.__asked`), ["dnt_d", "dnt_d"]);
    assert.equal(await promptOpen(), false);
  });

  // waves/active #106597 Minor 1: two askings about one reply at once. The newer one's word stands.
  test("a reply's first asking ends after a newer one said it is on a draft: What changes? stays open", async () => {
    const o = { ...OVER_HELD, files: { del_a: { why: null, notesRev: 5 } } };
    // No answer in time.
    await answer(o);
    await then(`(window.__asked = [], window.__gate = new Promise(() => {}), __m.reply("del_a", "dnt_e", "Waits too"))`);
    await page.run(`(window.__past = false, setTimeout(() => (window.__past = true), 5_200), true)`);
    await then(`(window.__gate = null, window.__tellDrafts.del_a([], 6))`);
    assert.deepEqual(await page.run(`[window.__asked[0], window.__asked.slice(1).sort()]`), ["dnt_e", ["dnt_d", "dnt_e"]], "asked again while the first is on its way");
    assert.equal(await promptOpen(), true, "still a draft");
    await page.until(`window.__past`, 10_000);
    assert.equal(await promptOpen(), true, "the first never answered: the newer word stands");
    await then(`window.__tellDrafts.del_a([])`);
    assert.equal(await page.run(`window.__asked.length`), 3, "nor is it asked about again for that");
    await then(`(window.__draftNotes = ["dnt_d"], window.__tellDrafts.del_a([], 7))`);
    assert.equal(await promptOpen(), false, "sent elsewhere: its reply can go");

    // An answer from before its Send was refused, heard last.
    await answer({ ...o, drafts: ["dnt_d"] });
    await then(`(window.__gate = new Promise((r) => (window.__open = r)), __m.reply("del_a", "dnt_e", "Waits too"))`);
    await then(`(window.__gate = null, window.__draftNotes = ["dnt_d", "dnt_e"], window.__tellDrafts.del_a([], 6))`);
    assert.equal(await promptOpen(), true);
    await then(`window.__open()`);
    assert.equal(await promptOpen(), true, "what the first heard is out of date");
  });

  test("a reply never known to be on a draft, asked about twice with no answer: it can go, as what is counted would be sent", async () => {
    await answer({ ...OVER_HELD, files: { del_a: { why: null, notesRev: 5 } } });
    await then(`(window.__gate = new Promise((_, no) => (window.__fail = no)), __m.reply("del_a", "dnt_1", "Yes"))`);
    assert.equal(await promptOpen(), true, "on its way");
    await then(`(window.__gate = null, window.__mute = true, window.__tellDrafts.del_a([], 6))`);
    assert.equal(await promptOpen(), true, "the first may yet say");
    await then(`window.__fail(new Error("offline"))`);
    assert.equal(await promptOpen(), false, "neither said");
  });

  // waves/active #107296 Minor 1: the newer one fails first.
  test("a reply's newer asking fails before its first is answered: What changes? waits for the first's word", async () => {
    const o = { ...OVER_HELD, files: { del_a: { why: null, notesRev: 5 } } };
    const newerFails = async () => {
      await answer(o);
      await then(`(window.__gate = new Promise((r) => (window.__open = r)), __m.reply("del_a", "dnt_e", "Waits too"))`);
      await then(`(window.__asked = [], window.__gate = null, window.__mute = true, window.__tellDrafts.del_a([], 6))`);
      assert.equal(await promptOpen(), true, "the first may yet say");
      assert.deepEqual(await page.run(`window.__asked.sort()`), ["dnt_d", "dnt_e"], "asked again while the first is on its way");
    };
    await newerFails();
    await then(`window.__open()`);
    assert.equal(await promptOpen(), true, "still a draft");
    await then(`(window.__asked = [], window.__mute = false, window.__draftNotes = ["dnt_d"], window.__tellDrafts.del_a([]))`);
    assert.deepEqual(await page.run(`window.__asked.sort()`), ["dnt_d", "dnt_e"], "the newer never answered: asked again");
    assert.equal(await promptOpen(), false, "sent elsewhere: its reply can go");

    // The first says it can go.
    o.drafts = ["dnt_d"];
    await newerFails();
    await then(`window.__open()`);
    assert.equal(await promptOpen(), false);
  });

  test("a reply's first asking says it is on a draft after a newer one began, and that one gets no answer: What changes? stays open", async () => {
    await answer({ ...OVER_HELD, files: { del_a: { why: null, notesRev: 5 } } });
    await then(`(window.__gate = new Promise((r) => (window.__open = r)), __m.reply("del_a", "dnt_e", "Waits too"))`);
    await then(`(window.__asked = [], window.__gate = new Promise((_, no) => (window.__fail = no)), window.__tellDrafts.del_a([], 6))`);
    assert.deepEqual(await page.run(`window.__asked.sort()`), ["dnt_d", "dnt_e"], "asked again while the first is on its way");
    await then(`window.__open()`);
    assert.equal(await promptOpen(), true);
    await then(`window.__fail(new Error("offline"))`);
    assert.equal(await promptOpen(), true, "the one word heard was that it is on a draft");
    await then(`(window.__asked = [], window.__gate = null, window.__draftNotes = ["dnt_d"], window.__tellDrafts.del_a([]))`);
    assert.deepEqual(await page.run(`window.__asked.sort()`), ["dnt_d", "dnt_e"], "never answered: asked again");
    assert.equal(await promptOpen(), false, "sent elsewhere: its reply can go");
  });

  // waves/active #107575 Minors 1 and 2: three askings about one reply at once.
  test("a reply's second asking fails, a third begins, and the first then says it is on a draft: the third's word closes What changes?", async () => {
    await answer({ ...OVER_HELD, files: { del_a: { why: null, notesRev: 5 } } });
    await then(`(window.__gate = new Promise((r) => (window.__open = r)), __m.reply("del_a", "dnt_e", "Waits too"))`);
    await then(`(window.__gate = null, window.__mute = true, window.__tellDrafts.del_a([], 6))`);
    await then(`(window.__asked = [], window.__mute = false, window.__draftNotes = ["dnt_d"], window.__gate = new Promise((r) => (window.__open3 = r)), window.__tellDrafts.del_a([], 7))`);
    assert.deepEqual(await page.run(`window.__asked.sort()`), ["dnt_d", "dnt_e"], "the third, with the first on its way");
    await then(`window.__open()`);
    assert.equal(await promptOpen(), true, "the third may yet say");
    // Read again, nothing changed: an asking begun now would never be answered, and the third's word would not count.
    await then(`(window.__asked = [], window.__gate = new Promise(() => {}), window.__tellDrafts.del_a([]))`);
    const again = await page.run(`window.__asked`);
    await then(`window.__open3()`);
    assert.equal(await promptOpen(), false, "the newest said it was sent: its reply can go");
    assert.deepEqual(again, [], "the third was on its way: not asked again");
  });

  test("a reply that left and came back with its file's notes unchanged: only its newest asking is heard as the newest", async () => {
    const o = { ...OVER_HELD, files: { del_a: { why: null, notesRev: 5 } } };
    const backAgain = async () => {
      await then(`__m.reply("del_a", "dnt_e", null)`);
      await then(`__m.reply("del_a", "dnt_e", "Waits again")`);
      assert.deepEqual(await page.run(`window.__asked`), ["dnt_e"], "back: asked about again");
    };
    // Three: the second fails, the first says it is on a draft, the third says it was sent.
    await answer(o);
    await then(`(window.__gate = new Promise((r) => (window.__open = r)), __m.reply("del_a", "dnt_e", "Waits too"))`);
    await then(`(window.__gate = new Promise((_, no) => (window.__fail = no)), window.__tellDrafts.del_a([], 6))`);
    await then(`(window.__asked = [], window.__draftNotes = ["dnt_d"], window.__gate = new Promise((r) => (window.__open3 = r)))`);
    await backAgain();
    await then(`window.__fail(new Error("offline"))`);
    await then(`window.__open()`);
    assert.equal(await promptOpen(), true, "the third may yet say");
    await then(`window.__open3()`);
    assert.equal(await promptOpen(), false, "the newest said it was sent: its reply can go");

    // Two: the first says it was sent, as it was before its Send was refused; the newer says it is on a draft.
    await answer({ ...o, drafts: ["dnt_d"] });
    await then(`(window.__gate = new Promise((r) => (window.__open = r)), __m.reply("del_a", "dnt_e", "Waits too"))`);
    await then(`(window.__asked = [], window.__draftNotes = ["dnt_d", "dnt_e"], window.__gate = new Promise((r) => (window.__open2 = r)))`);
    await backAgain();
    await then(`window.__open()`);
    assert.equal(await promptOpen(), true, "the newer may yet say");
    await then(`window.__open2()`);
    assert.equal(await promptOpen(), true, "still a draft");
  });

  test("its draft sent while the press was asking about it: asked again as What changes? opens, not left waiting", async () => {
    await page.run(`(window.__m?.dispose(), window.__m = __t.mount(${J({ ...OVER_HELD, files: { del_a: { why: null, notesRev: 5 } } })}), true)`);
    await page.until(`!!document.querySelector(".akp-answers .btn.pri")`);
    await page.until(`__t.counts()`, 5_000);
    await then(`null`);
    await then(`(window.__gate = new Promise((r) => (window.__open = r)), document.querySelector(".akp-answers .btn.pri").click())`);
    assert.deepEqual(await page.run(`window.__asked`), ["dnt_d"]);
    await then(`(window.__draftNotes = [], window.__tellDrafts.del_a([], 6), window.__gate = null, window.__open())`);
    await page.until(`__m.log.carried.length === 1`);
    await then(`null`);
    assert.deepEqual(await page.run(`[__m.log.carried[0].ok, window.__asked]`), ["prompted", ["dnt_d", "dnt_d"]]);
    assert.equal(await promptOpen(), false);
  });

  test("a reply the send skips for its stand-in is never counted: Request changes asks what to change at the press", async () => {
    await page.run(`(window.__m?.dispose(), window.__m = __t.mount(${J({ pins: [pin("del_a")], files: { del_a: { why: null } }, part: "part_1", replies: [["del_a", "opt:dnt:x-1", "Waits"]] })}), true)`);
    await page.until(`!!document.querySelector(".akp-answers .btn")`);
    await page.run(`new Promise((r) => setTimeout(r, 30))`);
    assert.deepEqual(await page.run(`[...document.querySelectorAll(".akp-answers .btn")].map((b) => b.textContent.trim())`), ["Approve", "Request changes"]);
    await page.run(`(document.querySelector(".akp-answers [data-req]").click(), true)`);
    await page.until(`!!document.querySelector(".akp-answers .t-changes")`);
    assert.deepEqual(await page.run(`[__m.log.carried, window.__calls]`), [[], []]);
  });

  // waves/active #59542 Minor 2.
  test("Send notes (N) counts what goes: never a reply on one of the drafts, the file loaded or not", async () => {
    for (const file of [{ why: null, draftIds: ["dnt_d"] }, { why: null, away: true, hubDrafts: ["dnt_d"] }]) {
      const r = await answer({ pins: [pin("del_a")], files: { del_a: file }, replies: [["del_a", "dnt_d", "Waits"], ["del_a", "dnt_1", "Yes"]], drafts: ["dnt_d"] });
      assert.equal(r.label, "Send notes (2)", J(file));
      assert.deepEqual(r.calls.map((c) => c.args), [{ ask: "ask_1", attached_note_ids: ["dnt_d"], replies: [{ note: "dnt_1", body: "Yes" }] }], "the two it said");
    }
  });

  // waves/active #59542 Minor 3.
  test("a reply whose draft the hub names while the answer reads: kept back, never refusing the whole answer", async () => {
    const r = await answer({
      pins: [pin("del_a"), pin("del_b")],
      files: { del_a: { why: null }, del_b: { why: null } },
      replies: [["del_a", "opt:dnt:x-1", "Waits"], ["del_b", "dnt_2", "No"]],
      drafts: ["dnt_new"],
      rename: ["del_a", "opt:dnt:x-1", "dnt_new"],
    });
    assert.deepEqual(r.toasts, [], "not refused");
    assert.deepEqual(r.calls.map((c) => c.args), [{ ask: "ask_1", attached_note_ids: [], replies: [{ note: "dnt_2", body: "No" }] }]);
    assert.deepEqual(await page.run(`[__t.queued("del_a"), __t.free("del_a")]`), [[["dnt_new", "Waits"]], ["dnt_new"]]);
  });

  test("a pinned file not loaded yet: each reply is asked about once, its drafts read and held back the same", async () => {
    const r = await answer({
      pins: [pin("del_a"), pin("del_b")],
      files: { del_a: { why: null, away: true, hubDrafts: ["dnt_d"] }, del_b: { why: null } },
      replies: [["del_a", "dnt_d", "Waits"], ["del_a", "dnt_gone", "Lost"], ["del_a", "dnt_1", "Yes"], ["del_b", "dnt_2", "No"]],
      drafts: ["dnt_d"],
      gone: ["dnt_gone"],
    });
    assert.deepEqual(r.toasts, []);
    assert.deepEqual(r.calls.map((c) => c.args), [{ ask: "ask_1", attached_note_ids: ["dnt_d"], replies: [{ note: "dnt_1", body: "Yes" }, { note: "dnt_2", body: "No" }] }]);
    assert.deepEqual((await page.run(`window.__asked`)).sort(), ["dnt_1", "dnt_2", "dnt_d", "dnt_gone"], "once each");
    assert.deepEqual(await page.run(`__t.queued("del_a")`), [["dnt_d", "Waits"]]);
  });
});

// ------------------------------------------------------------------------------------------------------------------
// The real `DeliverableView` over a stand-in line: what it reads takes a reply on a note discarded on another device out
// of the queue, so the ask, the notice and Start thread around the file count and carry only what can go.

const VIEW_ENTRY = `import { render } from "@solidjs/web";
import { DeliverableView } from ${J(resolve(SRC, "deliverables/DeliverableView.tsx"))};
import { notifyDeliverableChanged } from ${J(resolve(SRC, "deliverables/deliverableBus.ts"))};
import { clearReplies, queueReply, queuedReplies } from ${J(resolve(SRC, "deliverables/replyQueue.ts"))};

const ME = { kind: "member", member: "mem_1" };
const AGENT = { kind: "thread", thread: "thr_agent" };
const note = (id: string, over: any = {}) => ({ id, deliverable: "del_v", revision: "rev_1", selector: { kind: "whole" }, body: id, author: AGENT, batch_state: "sent", sent_at: 1, status: "open", remap_state: "exact", created_at: 1, updated_at: 1, rev: 1, created_rev: 1, ...over });
const head = { id: "rev_1", deliverable: "del_v", seq: 1, state: "committed", parents: [], actor: AGENT, summary: "", created_at: 0, byte_size: 1 };
const deliverable = { id: "del_v", name: "plan.md", media_type: "text/markdown", source: { kind: "artifact", attachment: "att_v" }, scope: "owner", revision_count: 1, head_revision: "rev_1", thread: "thr_agent", archived: false, created_at: 0, updated_at: 0, created_by: AGENT, rev: 0, created_rev: 0 };

const w = window as any;
w.__notes = [note("dnt_open"), note("dnt_late"), note("dnt_mine", { author: ME, batch_state: "draft" })];
w.__reads = [];
/** The hub's reads; the file's bytes are never minted (its machine away), so the view never tells its host it loaded. */
w.__read = async (name: string, args: any = {}) => {
  w.__reads.push({ name, args });
  if (name === "deliverables.get") return { deliverable, head, proposed: [], proposed_count: 0, notes: { open: 1, resolved: 0, drafts: 1 } };
  if (name === "deliverables.revisions") return { deliverable: "del_v", head_revision: "rev_1", revisions: [head] };
  if (name === "deliverables.notes") {
    const notes = w.__notes.filter((n: any) => (!args.note || n.id === args.note) && (!args.batch_state || n.batch_state === args.batch_state) && (!args.status || n.status === args.status));
    return { deliverable: "del_v", notes: w.__cut && !args.note ? notes.slice(0, 1) : notes, more: !!w.__cut && !args.note, ...(args.include_replies ? { include_replies: true } : {}) };
  }
  throw new Error("the machine is away");
};
w.__t = {
  mount() {
    clearReplies("del_v");
    for (const id of ["dnt_open", "dnt_late", "dnt_mine", "opt:dnt:x-1"]) queueReply("del_v", id, id);
    const el = document.createElement("div");
    document.body.append(el);
    const dispose = render(() => <><output class="t-waiting">{queuedReplies("del_v").size}</output><DeliverableView target={{ kind: "deliverable", id: "del_v" } as any} placement="panel" /></>, el);
    return { el, dispose: () => (dispose(), el.remove()) };
  },
  queued: () => [...queuedReplies("del_v").keys()],
  asked: () => w.__reads.filter((r: any) => r.args.note).map((r: any) => r.args.note),
  again: () => { w.__reads = []; notifyDeliverableChanged("del_v"); },
};
w.__ready = true;
`;

describe("a reply on a note discarded on another device, as the file is read again, in Chrome", () => {
  test("it is counted no more; a list cut short never takes one that is there", async () => {
    const h = await harness({
      entry: VIEW_ENTRY,
      stubs: { "sync.ts": `export * from ${J(resolve(SRC, "sync.ts"))};\nexport const read = (name: string, args: any) => (window as any).__read(name, args);\n` },
    });
    try {
      const { page } = h;
      const read = (n = 1) => page.until(`window.__reads.filter((r) => r.name === "deliverables.notes" && r.args.batch_state === "draft").length >= ${n}`);
      const settle = () => page.run(`__sleep(100)`);
      await page.run(`(window.__m = __t.mount(), true)`);
      await read();
      await settle();
      assert.deepEqual(await page.run(`__t.queued()`), ["dnt_open", "dnt_late", "dnt_mine", "opt:dnt:x-1"]);
      assert.deepEqual(await page.run(`__t.asked()`), [], "every note is in the read: none asked for");
      // The draft discarded elsewhere.
      await page.run(`(window.__notes = window.__notes.filter((n) => n.id !== "dnt_mine"), __t.again(), true)`);
      await page.until(`__text(".t-waiting") === "3"`, 5_000);
      assert.deepEqual(await page.run(`[__t.queued(), __t.asked()]`), [["dnt_open", "dnt_late", "opt:dnt:x-1"], ["dnt_mine"]]);
      // A list that ends before a note: the hub is asked for it, and it is there.
      await page.run(`(window.__cut = true, __t.again(), true)`);
      await page.until(`__t.asked().length > 0`);
      await settle();
      assert.deepEqual(await page.run(`[__t.queued(), [...new Set(__t.asked())]]`), [["dnt_open", "dnt_late", "opt:dnt:x-1"], ["dnt_late"]]);
    } finally {
      await h.close();
    }
  });
});

// ------------------------------------------------------------------------------------------------------------------
// The real `AskView` and `NoticeView` over a stand-in copy and line: an ask and a notice that pin one file, whose bytes
// are never minted (its machine away), with replies waiting on it, one on a note discarded on another device.

/** `sync.ts`: rows from the page (`__rows`), reads and commands answered by it (`__read`, `__send`), the rest the app's own. */
const SCREEN_SYNC = `export * from ${J(resolve(SRC, "sync.ts"))};
const w = window as any;
const rowOf = (kind: string, id: any) => (id ? (w.__rows[kind]?.[id] ?? null) : undefined);
const copy = {
  status: { caughtUp: true },
  row: (kind: string, id: string) => rowOf(kind, id) ?? null,
  watchRow: (kind: string, id: string, fn: any) => (fn(rowOf(kind, id) ?? null, false), () => {}),
  list: () => [],
  watchList: (_s: any, fn: any) => (fn([]), () => {}),
  picks: () => ({ keys: [], picked: {} }),
  watchPicks: () => () => {},
  page: () => null,
};
export const the = () => copy as any;
export const link = () => 1;
export const status = () => ({ member: "mem_1", caughtUp: true }) as any;
export const lineReady = () => true;
export const read = (name: string, args: any) => w.__read(name, args);
export const asked = read;
export const send = (name: string, args: any) => ({ id: "cmd_" + name, answer: Promise.resolve().then(() => w.__send(name, args)) });
export const useRow = (kind: string, key: any) => () => rowOf(kind, key());
export const useRows = () => () => [];
export const useRowsOf = () => () => [];
export const useRowsLoaded = () => ({ rows: () => [], loaded: () => true });
export const useRowsIn = () => ({ rows: () => [], loaded: () => true });
export const useList = () => () => [];
export const useListLoaded = () => () => [];
export const usePicks = () => () => ({ keys: [], picked: {} });
export const useLineage = () => () => [];
export const useWholeThread = () => () => true;
`;
const SCREEN_HAPTICS = `export * from ${J(resolve(SRC, "platform/haptics.ts"))};
export const hapticNotify = (type: string) => ((window as any).__felt.push(type), true);
`;
const SCREEN_ENTRY = `import { render } from "@solidjs/web";
import { AskView } from ${J(resolve(SRC, "asks/AskView.tsx"))};
import { NoticeView } from ${J(resolve(SRC, "asks/NoticeView.tsx"))};
import { ModelContext } from ${J(resolve(SRC, "model.ts"))};
import { brief } from ${J(resolve(SRC, "route.ts"))};
import { flushDeliverableCarry } from ${J(resolve(SRC, "deliverables/carry.ts"))};
import { clearReplies, queueReply, queuedReplies } from ${J(resolve(SRC, "deliverables/replyQueue.ts"))};
import { notifyDeliverableChanged } from ${J(resolve(SRC, "deliverables/deliverableBus.ts"))};
import { phase, stage } from ${J(resolve(SRC, "dictation/record.ts"))};

const w = window as any;
const AGENT = { kind: "thread", thread: "thr_agent" };
const head = { id: "rev_1", deliverable: "del_v", seq: 1, state: "committed", parents: [], actor: AGENT, summary: "", created_at: 0, byte_size: 1 };
const deliverable = { id: "del_v", name: "plan.md", media_type: "text/markdown", source: { kind: "artifact", attachment: "att_v" }, scope: "owner", revision_count: 1, head_revision: "rev_1", archived: false, created_at: 0, updated_at: 0, created_by: { kind: "member", member: "mem_1" }, rev: 0, created_rev: 0 };
const note = (id: string) => ({ id, deliverable: "del_v", revision: "rev_1", selector: { kind: "whole" }, body: id, author: AGENT, batch_state: "sent", sent_at: 1, status: "open", remap_state: "exact", created_at: 1, updated_at: 1, rev: 1, created_rev: 1 });
const pinned = { deliverable: "del_v", name: "plan.md", media_type: "text/markdown", revision: "rev_1", head_revision: "rev_1", pinned_state: "committed", is_stale: false };
w.__rows = {
  ask: { ask_1: { id: "ask_1", state: "open", title: "Ship the plan?", rev: 1, created_rev: 1, raised: { at: 1 }, pinned_deliverables_count: 1, pins_rev: 1, parts: [{ id: "part_1", spec: { kind: "approve", action: "Ship the plan" } }] } },
  notice: { ntc_1: { id: "ntc_1", text: "The plan is ready", at: 1, rev: 1, pinned_deliverables_count: 1, pins_rev: 1 } },
};
w.__reads = [];
w.__read = async (name: string, args: any = {}) => {
  w.__reads.push({ name, args });
  if (name === "deliverables.pins") return { subject: args, deliverables: [pinned], pins: [] };
  if (name === "deliverables.get") return { deliverable, head, proposed: [], proposed_count: 0, notes: { open: 1, resolved: 0, drafts: 0 } };
  if (name === "deliverables.revisions") return { deliverable: "del_v", head_revision: "rev_1", revisions: [head] };
  if (name === "deliverables.notes") return { deliverable: "del_v", notes: w.__notes.filter((n: any) => (args.note ? n.id === args.note : !w.__unlisted?.includes(n.id)) && (!args.batch_state || n.batch_state === args.batch_state) && (!args.status || n.status === args.status)), more: false, ...(args.include_replies ? { include_replies: true } : {}) };
  throw new Error("the machine is away");
};
w.__send = (name: string, args: any) => {
  if (w.__refuse) return { ok: false, reason: "Not now" };
  // As the hub: one reply on no note refuses the whole send.
  const lost = (args.replies ?? []).find((r: any) => !w.__notes.some((n: any) => n.id === r.note));
  if (lost) return { ok: false, reason: "no such deliverable_note: " + lost.note };
  w.__sent.push({ name, args });
  return { ok: true, output: {} };
};
const none = () => [] as any[];
const model: any = { projects: none, asks: none, asksAway: () => ({ snoozed: [], settled: [] }), askThreads: () => new Map(), needs: () => new Map(), projectOf: () => "", needsThread: () => new Set(), models: none, places: none, workspace: () => undefined, seen: { at: () => 0, mark: () => {} } };
const DRAWN: any = { ask: () => <AskView id="ask_1" />, notice: () => <NoticeView id="ntc_1" /> };
w.__t = {
  mount(screen: string, o: any) {
    clearReplies("del_v");
    w.__notes = [...(o.notes ?? []).map(note), ...(o.drafts ?? []).map((id: string) => ({ ...note(id), author: { kind: "member", member: "mem_1" }, batch_state: "draft" }))];
    w.__reads = [];
    w.__sent = [];
    w.__felt = [];
    w.__refuse = !!o.refuse;
    for (const [id, words] of o.replies ?? []) queueReply("del_v", id, words);
    const el = document.createElement("div");
    document.body.append(el);
    const dispose = render(() => <ModelContext value={model}>{DRAWN[screen]()}</ModelContext>, el);
    return { el, dispose: () => (dispose(), el.remove()) };
  },
  queue: (id: string, words: string) => queueReply("del_v", id, words),
  queued: () => [...queuedReplies("del_v")],
  brief: () => { const b: any = brief(); return b && { facts: b.facts, carry: b.deliverableCarry ?? null }; },
  start: () => flushDeliverableCarry((brief() as any).deliverableCarry, "thr_new"),
  /** A note as the hub holds it now, unread here until something reads again (\`changed\`). */
  put: (id: string, over: any) => void (w.__notes = [...w.__notes.filter((n: any) => n.id !== id), { ...note(id), ...over }]),
  changed: () => notifyDeliverableChanged("del_v"),
  stage,
  phase: () => phase(),
};
w.__ready = true;
`;

describe("an ask's screen and a notice's, mounted, with a reply on a note discarded on another device, in Chrome", () => {
  let page;
  let h;
  before(async () => {
    h = await harness({ entry: SCREEN_ENTRY, stubs: { "sync.ts": SCREEN_SYNC, "platform/haptics.ts": SCREEN_HAPTICS } });
    page = h.page;
  });
  after(async () => {
    await page?.run(`(window.__m?.dispose(), true)`).catch(() => {});
    await h?.close();
  });
  const mount = (screen, o) => page.run(`(window.__m?.dispose(), window.__m = __t.mount(${J(screen)}, ${J(o)}), true)`);
  /** The file's view has read its notes, and asked about any reply on a note it does not hold. */
  const read = async () => {
    await page.until(`window.__reads.some((r) => r.name === "deliverables.notes" && r.args.batch_state === "draft")`);
    await page.run(`__sleep(150)`);
  };

  // waves/active #57968 Minor 2.
  test("Ask Focus: What changes? opened instead of an empty no is not felt as a refusal; an answer the hub refuses is", async () => {
    const SEND = `[...window.__m.el.querySelectorAll(".akp-answers button")].find((b) => /^Send notes/.test(b.textContent.trim()))`;
    await mount("ask", { notes: ["dnt_here"] });
    await read();
    // Written, then its draft discarded elsewhere: counted until the hub is asked, at the press.
    await page.run(`(__t.queue("dnt_gone", "Lost"), true)`);
    await page.until(`!!${SEND}`);
    await page.run(`(${SEND}.click(), true)`);
    await page.until(`!!window.__m.el.querySelector(".akp-answers.is-req textarea")`);
    await page.run(`__sleep(50)`);
    assert.deepEqual(await page.run(`({ felt: __felt, sent: __sent, queued: __t.queued() })`), { felt: [], sent: [], queued: [] });
    assert.equal(await page.run(`[...window.__m.el.querySelectorAll(".akp-answers button")].some((b) => /^Cancel/.test(b.textContent.trim()) && !b.disabled)`), true, "never left busy");
    // The hub refuses what the answer carries: nothing went, and it is felt.
    await mount("ask", { notes: ["dnt_here"], refuse: true });
    await read();
    await page.run(`(__t.queue("dnt_here", "Round them."), true)`);
    await page.until(`!!${SEND}`);
    await page.run(`(${SEND}.click(), true)`);
    await page.until(`__felt.length > 0`);
    assert.deepEqual(await page.run(`({ felt: __felt, sent: __sent, queued: __t.queued() })`), { felt: ["warning"], sent: [], queued: [["dnt_here", "Round them."]] });
  });

  const SEND_NOTES = `[...window.__m.el.querySelectorAll(".akp-answers button")].find((b) => /^Send notes/.test(b.textContent.trim()))`;
  const FIELD = `window.__m.el.querySelector(".akp-answers.is-req textarea")`;
  const MIC = `window.__m.el.querySelector(".akp-answers.is-req [data-mic]").dataset.mic`;
  /** What changes? open and empty, as a press on Send notes for a reply on a note discarded elsewhere opens it. */
  const prompted = async () => {
    await page.run(`(__t.stage(null), true)`);
    await mount("ask", { notes: ["dnt_here"] });
    await read();
    await page.run(`(__t.queue("dnt_gone", "Lost"), true)`);
    await page.until(`!!${SEND_NOTES}`);
    await page.run(`(${SEND_NOTES}.click(), true)`);
    await page.until(`!!${FIELD}`);
    await page.run(`__sleep(50)`);
  };

  // waves/active #105807 m3 and m2, on the ask's own screen: its composer, its mic, its press guard.
  test("Ask Focus: a reply arriving while What changes? records never ends the recording; the mic at rest, it takes over, its answers guarded", async () => {
    await prompted();
    assert.equal(await page.run(`__t.stage("recording", ${MIC}, { since: Date.now() })`), true);
    await page.run(`(__t.queue("dnt_here", "Round them."), __sleep(150))`);
    assert.deepEqual(await page.run(`[!!${FIELD}, __t.phase()]`), [true, "recording"], "still recording");
    await page.run(`(__t.stage("working", ${MIC}), __sleep(50))`);
    assert.equal(await page.run(`!!${FIELD}`), true, "writing it down");
    await page.run(`(__t.stage(null, ${MIC}, { text: "Shorter" }), __sleep(100))`);
    assert.equal(await page.run(`${FIELD}?.value ?? null`), "Shorter", "its words stay, and What changes? with them");

    // Why nothing came is read before anything takes over.
    await prompted();
    await page.run(`(__t.stage("recording", ${MIC}, { since: Date.now() }), __t.queue("dnt_here", "Round them."), __sleep(100))`);
    await page.run(`(__t.stage(null, ${MIC}, { said: "Nothing heard" }), __sleep(100))`);
    assert.match(await page.run(`${FIELD} ? window.__m.el.querySelector(".akp-answers").textContent : ""`), /Nothing heard/);

    // Cancelled with nothing said: what arrived takes over, and a press already on its way answers nothing.
    await prompted();
    await page.run(`(__t.stage("recording", ${MIC}, { since: Date.now() }), __t.queue("dnt_here", "Round them."), __sleep(100))`);
    const closed = await page.run(`(async () => {
      __t.stage(null, ${MIC});
      const end = performance.now() + 5000;
      while (${FIELD} && performance.now() < end) await new Promise((r) => setTimeout(r, 0));
      const send = ${SEND_NOTES};
      send?.click();
      return [!!${FIELD}, !!send];
    })()`);
    assert.deepEqual(closed, [false, true]);
    await page.run(`__sleep(700)`);
    assert.deepEqual(await page.run(`__sent`), [], "the press on its way sent nothing");
    await page.run(`(${SEND_NOTES}.click(), true)`);
    await page.until(`__sent.some((c) => c.name === "deliverable.answer_review")`);
    assert.deepEqual(await page.run(`__sent.find((c) => c.name === "deliverable.answer_review").args.replies`), [{ note: "dnt_here", body: "Round them." }]);
  });

  // waves/active #57968 Minor 4: the parts this relies on are tested alone above; here, the notice's own screen.
  test("Notice Focus: opened with it, the file's read lets it go; written since, Start thread neither counts nor sends it", async () => {
    await mount("notice", { notes: ["dnt_here"], replies: [["dnt_gone", "Lost"], ["dnt_here", "Round them."]] });
    await page.until(`JSON.stringify(__t.queued()) === ${J(J([["dnt_here", "Round them."]]))}`);
    await read();
    await page.run(`(__t.queue("dnt_gone_2", "Lost too"), true)`);
    const START = `[...window.__m.el.querySelectorAll(".akn-actions button")].find((b) => /^Start/.test(b.textContent.trim()))`;
    await page.until(`!!${START} && !${START}.disabled`);
    assert.equal(await page.run(`__t.queued().length`), 2);
    await page.run(`(${START}.click(), true)`);
    const brief = JSON.parse(await page.until(`__t.brief() && JSON.stringify(__t.brief())`));
    assert.deepEqual(brief.carry, { deliverable: "del_v", hasQueuedReplies: true });
    assert.deepEqual(brief.facts.find(([k]) => k === "Notes"), ["Notes", "1 reply"], "the brief counts the one that can go");
    assert.deepEqual(await page.run(`__t.queued()`), [["dnt_here", "Round them."]]);
    // Discarded between the brief and Start: left out of the batch, which the hub takes.
    await page.run(`(__t.queue("dnt_gone_3", "Lost at last"), true)`);
    assert.deepEqual(await page.run(`__t.start()`), { sent: 1, failed: 0 });
    assert.deepEqual(await page.run(`__sent`), [{ name: "deliverable.note_send_batch", args: { deliverable: "del_v", notes: [], thread: "thr_new", replies: [{ note: "dnt_here", body: "Round them." }] } }]);
    await page.until(`__t.queued().length === 0`);
  });

  // waves/active #59542 Minor 2.
  test("Notice Focus: a reply on one of the drafts is not in the brief, which says what Start sends", async () => {
    await mount("notice", { notes: ["dnt_here"], drafts: ["dnt_d"], replies: [["dnt_d", "Waits"], ["dnt_here", "Round them."]] });
    await read();
    const START = `[...window.__m.el.querySelectorAll(".akn-actions button")].find((b) => /^Start/.test(b.textContent.trim()))`;
    await page.until(`!!${START} && !${START}.disabled`);
    const pressStart = async (words) => {
      await page.run(`(${START}.click(), true)`);
      return JSON.parse(await page.until(`JSON.stringify(__t.brief()?.facts ?? []).includes(${J(words)}) && JSON.stringify(__t.brief())`));
    };
    const both = await pressStart("1 draft · 1 reply");
    assert.deepEqual(both.carry, { deliverable: "del_v", draftIds: ["dnt_d"], hasQueuedReplies: true });
    assert.deepEqual(await page.run(`__t.start()`), { sent: 2, failed: 0 });
    await page.until(`__t.queued().length === 1`);
    assert.deepEqual(await page.run(`__t.queued()`), [["dnt_d", "Waits"]]);
    // Only that reply left with its draft: the draft alone is said, and carried.
    await page.until(`!${START}.disabled`);
    await page.run(`(${START}.click(), true)`);
    const one = JSON.parse(await page.until(`!__t.brief().carry.hasQueuedReplies && JSON.stringify(__t.brief())`));
    assert.deepEqual(one.facts.find(([k]) => k === "Notes"), ["Notes", "1 draft"]);
    assert.deepEqual(one.carry, { deliverable: "del_v", draftIds: ["dnt_d"] });
  });
});

// waves/active #105807 m1, whole: the real file view, its bytes drawn, tells the ask its notes changed as it reads again.
describe("an ask's screen whose pinned file is drawn, its reply's draft sent on another device, in Chrome", () => {
  test("What changes? stays over a read that found nothing new, and closes once the view reads that the note changed", async () => {
    const h = await harness({
      entry: SCREEN_ENTRY,
      stubs: {
        "sync.ts": SCREEN_SYNC,
        "platform/haptics.ts": SCREEN_HAPTICS,
        "deliverables/hubBridge.ts": `export * from ${J(resolve(SRC, "deliverables/hubBridge.ts"))};
export const fileAddressOf = async () => ({ url: "data:text/markdown,Plan", local: false, crossOrigin: false });
`,
      },
    });
    try {
      const { page } = h;
      const SEND = `[...window.__m.el.querySelectorAll(".akp-answers button")].find((b) => /^Send notes/.test(b.textContent.trim()))`;
      const FIELD = `window.__m.el.querySelector(".akp-answers.is-req textarea")`;
      const asked = () => page.run(`window.__reads.filter((r) => r.args.note === "dnt_d").length`);
      await page.run(`(window.__m = __t.mount("ask", { notes: ["dnt_here"] }), true)`);
      await page.until(`window.__reads.some((r) => r.name === "deliverables.notes" && r.args.batch_state === "draft")`);
      await page.run(`__sleep(400)`);
      // A draft of someone's the lists read here do not hold, as one made since the last read is not held.
      await page.run(`(window.__unlisted = ["dnt_d"], __t.put("dnt_d", { batch_state: "draft", rev: 2 }), __t.queue("dnt_d", "Waits"), true)`);
      await page.until(`!!${SEND}`);
      await page.run(`(${SEND}.click(), true)`);
      await page.until(`!!${FIELD}`);
      await page.run(`__sleep(50)`);
      const once = await asked();
      const views = await page.run(`window.__reads.filter((r) => r.name === "deliverables.get").length`);
      await page.run(`(__t.changed(), true)`);
      await page.until(`window.__reads.filter((r) => r.name === "deliverables.get").length > ${views}`);
      await page.run(`__sleep(200)`);
      assert.equal(await page.run(`!!${FIELD}`), true);
      // The view asks once whether the note it does not hold is there (`dropGoneReplies`); the ask adds nothing to it.
      assert.equal(await asked(), once + 1, "nothing changed: the ask asks nothing of its own");
      await page.run(`(window.__unlisted = [], __t.put("dnt_d", { rev: 3 }), __t.changed(), true)`);
      await page.until(`!${FIELD} && !!${SEND}`, 5_000);
    } finally {
      await h.close();
    }
  });
});

// ------------------------------------------------------------------------------------------------------------------
// `#46809` M2: a note's pin on a PDF page under a touch screen, by the engine's own hit, capture and click: the box's
// painted inside is the pin's, its invisible reach outside it the page's (a mouse's press there captured by the page,
// a tap opening the note once, a drag boxing the page; a finger's tap opening the note, never pinning the page).

/** A touch screen or not: the engine's own touch input, and every pointer a finger's to the CSS. */
async function touchScreen(page, on) {
  await page.cdp("Emulation.setTouchEmulationEnabled", on ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await page.cdp("Emulation.setEmulatedMedia", { features: on ? [{ name: "pointer", value: "coarse" }, { name: "any-pointer", value: "coarse" }, { name: "hover", value: "none" }, { name: "any-hover", value: "none" }] : [] });
}

const PDF_PIN_ENTRY = `import { render } from "@solidjs/web";
import { createSignal } from "solid-js";
import ${J(resolve(SRC, "design/unified.css"))};
import ${J(resolve(SRC, "deliverables/deliverables.css"))};
import ${J(resolve(SRC, "deliverables/adapters/adapters.css"))};
import { pdfAdapter } from ${J(resolve(SRC, "deliverables/adapters/PdfAdapter.tsx"))};

const deliverable = { id: "del_p", name: "board.pdf", media_type: "application/pdf", source: { kind: "artifact", attachment: "att_p" }, scope: "owner", revision_count: 1, archived: false, created_at: 0, updated_at: 0, created_by: { kind: "hub" }, rev: 0, created_rev: 0 };
const revision = { id: "rev_p", deliverable: "del_p", seq: 1, state: "committed", parents: [], actor: { kind: "hub" }, created_at: 0, byte_size: 10 };

function mount(o: any) {
  const el = document.createElement("div");
  el.innerHTML = '<div style="width:900px;height:800px;display:flex;flex-direction:column"><div class="t-host" style="flex:1;min-height:0;display:flex;flex-direction:column"></div></div>';
  document.body.append(el);
  const anchors: any[] = [];
  const selects: any[] = [];
  const [chosen, setChosen] = createSignal<string | null>(null);
  const A: any = pdfAdapter.Component;
  const dispose = render(
    () => (
      <A deliverable={deliverable} revision={revision} fileUrl="/f/board.pdf" placement="panel" theme="dark" dimPaper={false} readOnly={false} notes={o.notes} selectedNoteId={chosen()} activeSelection={null} notesOpen={true} onSelectAnchor={(s: any) => anchors.push(s)} onNoteSelect={(id: any) => (selects.push(id), setChosen(id))} onSaveStateChange={() => {}} />
    ),
    el.querySelector(".t-host") as HTMLElement,
  );
  return { el, anchors, selects, dispose: () => (dispose(), el.remove()) };
}

(window as any).__t = { mount };
(window as any).__ready = true;
`;

describe("#46809 M2: a note's pin on a PDF page under a touch screen, by real input, in Chrome", () => {
  let page;
  let h;
  before(async () => {
    h = await harness({ entry: PDF_PIN_ENTRY });
    page = h.page;
  });
  after(async () => {
    await page?.run(`(window.__m?.dispose(), true)`).catch(() => {});
    await h?.close();
  });

  test("the box's inside is the pin's, its reach the page's: a mouse's tap there (captured) and a finger's open the note; a drag from it boxes", async () => {
    // A thin box (a line): its 44px reach reaches past its top and bottom edges.
    const box = { kind: "page", page_index: 0, rect: { x: 0.2, y: 0.4, w: 0.5, h: 0.015 } };
    const n = { id: "dnt_b", deliverable: "del_p", revision: "rev_p", selector: box, body: "This line", author: ME, batch_state: "sent", status: "open", remap_state: "exact", created_at: 1, updated_at: 1, number: 1 };
    await touchScreen(page, true);
    try {
      await page.until(`matchMedia("(pointer: coarse)").matches`);
      await page.run(`(window.__m?.dispose(), window.__m = __t.mount({ notes: ${J([n])} }), true)`);
      await page.until(`!!__q(".dla-pdf-page:not([hidden]) canvas") && __q(".dla-pdf-page").getBoundingClientRect().height > 100 && !!__q(".dla-pin")`, 20_000);
      await page.until(`__q(".dla-pdf-page").hasAttribute("data-annotating")`);
      const geo = await page.run(`(() => { const p = __q(".dla-pin").getBoundingClientRect(); return { left: p.left, right: p.right, top: p.top, bottom: p.bottom }; })()`);
      assert.ok(geo.bottom - geo.top < 30, `a thin box: ${J(geo)}`);
      const mid = Math.round((geo.left + geo.right) / 2) + 40;
      // On the reach: 8px below the painted box (a line's 44px press past it). Inside: the box's own middle.
      const reach = { x: mid, y: Math.round(geo.bottom + 8) };
      const inside = { x: mid, y: Math.round((geo.top + geo.bottom) / 2) };
      const hits = await page.run(`(() => { const at = (p) => { const h = document.elementFromPoint(p.x, p.y); const pin = __q(".dla-pin"); const r = pin.getBoundingClientRect(); return { hit: h === pin, inBox: p.x >= r.left && p.x <= r.right && p.y >= r.top && p.y <= r.bottom }; }; return { reach: at(${J(reach)}), inside: at(${J(inside)}) }; })()`);
      assert.deepEqual(hits, { reach: { hit: true, inBox: false }, inside: { hit: true, inBox: true } }, "the engine's hit: the pin's button both, outside its paint on the reach, inside on the box");
      await page.run(`(window.__clicks = 0, __q(".dla-pin").addEventListener("click", () => window.__clicks++), true)`);
      const state = () => page.run(`({ anchors: __m.anchors.map((a) => a.rect ? "box" : "page"), selects: [...__m.selects], clicks: __clicks, live: !!__q(".dla-sel-live"), selected: __q(".dla-pin").hasAttribute("data-selected") })`);
      const settle = () => page.run(`__sleep(100)`);

      // A mouse's tap on the reach: the page holds the press (captured), so its click is the page's, never the pin's;
      // the page's end opens the note once and pins nothing.
      await page.drag([reach]);
      await settle();
      let got = await state();
      assert.deepEqual(got.selects, ["dnt_b"], `a mouse's tap on the reach opens its note once: ${J(got)}`);
      assert.equal(got.clicks, 0, `its click is the page's (captured), never the pin's: ${J(got)}`);
      assert.deepEqual(got.anchors, [], `and pins nothing: ${J(got)}`);
      assert.equal(got.selected, true, "the pin reads as chosen");

      // A mouse's drag from the reach boxes the page (onDragEnd), opening no note.
      await page.drag([reach, { x: reach.x + 30, y: reach.y + 30 }, { x: reach.x + 80, y: reach.y + 60 }]);
      await settle();
      got = await state();
      assert.deepEqual(got.anchors, ["box"], `a drag from the reach boxes the page: ${J(got)}`);
      assert.deepEqual(got.selects, ["dnt_b"], `and opens no note: ${J(got)}`);

      // A mouse's press inside the painted box is the pin's: a tap opens the note through its own click; a drag from
      // there boxes nothing.
      await page.drag([inside]);
      await settle();
      got = await state();
      assert.deepEqual(got.selects, ["dnt_b", "dnt_b"], `a tap inside the box opens its note: ${J(got)}`);
      assert.equal(got.clicks, 1, `through the pin's own click: ${J(got)}`);
      await page.drag([inside, { x: inside.x + 30, y: inside.y + 40 }, { x: inside.x + 80, y: inside.y + 90 }]);
      await settle();
      got = await state();
      assert.deepEqual(got.anchors, ["box"], `a drag from inside the box boxes nothing: ${J(got)}`);

      // Nit 2: a press on the reach draws no live box while it may still be a tap; past REACH_TAP, the live box shows.
      await page.cdp("Input.dispatchMouseEvent", { type: "mouseMoved", x: reach.x, y: reach.y });
      await page.cdp("Input.dispatchMouseEvent", { type: "mousePressed", x: reach.x, y: reach.y, button: "left", buttons: 1, clickCount: 1 });
      await page.cdp("Input.dispatchMouseEvent", { type: "mouseMoved", x: reach.x + 3, y: reach.y + 3, button: "left", buttons: 1 });
      await page.run(`__sleep(40)`);
      const heldLive = (await state()).live;
      await page.cdp("Input.dispatchMouseEvent", { type: "mouseMoved", x: reach.x + 40, y: reach.y + 30, button: "left", buttons: 1 });
      await page.run(`__sleep(40)`);
      const dragLive = (await state()).live;
      await page.cdp("Input.dispatchMouseEvent", { type: "mouseReleased", x: reach.x + 40, y: reach.y + 30, button: "left", buttons: 0, clickCount: 1 });
      await settle();
      assert.equal(heldLive, false, "no live box while a press on the reach is still a tap");
      assert.equal(dragLive, true, "the live box once it is a drag");

      // A finger's tap on the reach opens the note once (its own click opens nothing more); it pins nothing.
      const before = await state();
      await page.cdp("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: reach.x, y: reach.y, id: 1 }] });
      await page.cdp("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      await settle();
      got = await state();
      const opened = got.selects.slice(before.selects.length);
      assert.deepEqual(opened, ["dnt_b"], `a finger's tap on the reach opens its note, once: ${J(got)}`);
      assert.deepEqual(got.anchors, before.anchors, `and pins nothing: ${J(got)}`);
    } finally {
      await touchScreen(page, false);
    }
  });

  test("a short finger's drag from one box's reach to another's boxes the page: its click opens neither note", async () => {
    const line = (k, y) => ({ id: `dnt_${k}`, deliverable: "del_p", revision: "rev_p", selector: { kind: "page", page_index: 0, rect: { x: 0.2, y, w: 0.5, h: 0.015 } }, body: `Line ${k}`, author: ME, batch_state: "sent", status: "open", remap_state: "exact", created_at: k, updated_at: k, number: k });
    await touchScreen(page, true);
    try {
      await page.until(`matchMedia("(pointer: coarse)").matches`);
      // Two lines close together, the first one's reach over the second's where they meet.
      await page.run(`(window.__m?.dispose(), window.__m = __t.mount({ notes: ${J([line(2, 0.44), line(1, 0.4)])} }), true)`);
      await page.until(`!!__q(".dla-pdf-page:not([hidden]) canvas") && __q(".dla-pdf-page").getBoundingClientRect().height > 100 && document.querySelectorAll(".dla-pin").length === 2`, 20_000);
      await page.until(`__q(".dla-pdf-page").hasAttribute("data-annotating")`);
      const hit = (p) => page.run(`document.elementFromPoint(${p.x}, ${p.y})?.closest(".dla-pin")?.getAttribute("aria-label")?.match(/^Note \\d+/)?.[0] ?? null`);
      const one = await page.run(`(() => { const r = [...document.querySelectorAll(".dla-pin")].find((p) => /^Note 1\\b/.test(p.getAttribute("aria-label"))).getBoundingClientRect(); return { x: Math.round((r.left + r.right) / 2) + 40, bottom: r.bottom }; })()`);
      const from = { x: one.x, y: Math.round(one.bottom + 10) };
      // 14px in all: past REACH_TAP, within what Chrome still calls a tap and clicks. Across too, or it would draw no box.
      const to = { x: from.x + 5, y: from.y + 13 };
      assert.deepEqual([await hit(from), await hit(to)], ["Note 1", "Note 2"], "from line 1's reach to line 2's");
      const said = () => page.run(`({ selects: [...__m.selects], anchors: __m.anchors.map((a) => a.rect ? "box" : "page") })`);
      const touch = (type, ...points) => page.cdp("Input.dispatchTouchEvent", { type, touchPoints: points.map((p) => ({ ...p, id: 1 })) });
      const drag = async () => {
        await touch("touchStart", from);
        await touch("touchMove", { x: from.x + 2, y: from.y + 6 });
        await touch("touchMove", to);
        await touch("touchEnd");
        await page.run(`__sleep(400)`);
      };
      // The engine's own click, wherever it sends it.
      await drag();
      assert.deepEqual(await said(), { selects: [], anchors: ["box"] }, "the drag boxes the page and opens neither note");
      // And one on line 2 whatever the engine does: its own is held back, and one is sent where the drag ended.
      await page.run(`(window.__hold = (e) => e.isTrusted && e.stopImmediatePropagation(), addEventListener("click", window.__hold, true), true)`);
      await drag();
      await page.run(`(removeEventListener("click", window.__hold, true), document.elementFromPoint(${to.x}, ${to.y}).dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, detail: 1 })), true)`);
      assert.deepEqual(await said(), { selects: [], anchors: ["box", "box"] }, "a click on line 2 after the drag opens neither note");
      // The next press is its own: a tap on line 2 opens its note.
      const two = await page.run(`(() => { const r = [...document.querySelectorAll(".dla-pin")].find((p) => /^Note 2\\b/.test(p.getAttribute("aria-label"))).getBoundingClientRect(); return { x: Math.round((r.left + r.right) / 2) + 40, y: Math.round((r.top + r.bottom) / 2) }; })()`);
      await touch("touchStart", two);
      await touch("touchEnd");
      await page.run(`__sleep(150)`);
      assert.deepEqual(await said(), { selects: ["dnt_2"], anchors: ["box", "box"] }, "a tap on line 2 opens note 2, once");
    } finally {
      await touchScreen(page, false);
    }
  });
});

// `#46809` M3: a note's pin on a model under a touch screen: a press on its invisible reach is the canvas's, so a drag
// from there turns the model through its own controls (the pin, off the point the camera looks at, moves on screen).

const MODEL_PIN_ENTRY = PDF_PIN_ENTRY.replace("{ pdfAdapter }", "{ model3dAdapter }")
  .replace("PdfAdapter.tsx", "Model3dAdapter.tsx")
  .replace("pdfAdapter.Component", "model3dAdapter.Component")
  .replace('"board.pdf"', '"tri.stl"')
  .replace('"application/pdf"', '"model/stl"')
  .replace('fileUrl="/f/board.pdf"', "fileUrl={url()}")
  .replace("const A: any", "const [url, setUrl] = createSignal<string>(o.url);\n  const A: any")
  .replace("return { el,", "return { el, setUrl,")
  // Never chosen unless asked (`follow`): choosing a note moves the camera to it, and mostly only a drag may.
  .replace("selectedNoteId={chosen()}", "selectedNoteId={o.follow ? chosen() : null}");

describe("#46809 M3: a note's pin on a model under a touch screen, by real input, in Chrome", () => {
  let page;
  let h;
  before(async () => {
    h = await harness({ entry: MODEL_PIN_ENTRY, flags: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"] });
    page = h.page;
  });
  after(async () => {
    await page?.run(`(window.__m?.dispose(), true)`).catch(() => {});
    await h?.close();
  });

  const finger = {
    down: (p) => page.cdp("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ ...p, id: 1 }] }),
    move: (p) => page.cdp("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ ...p, id: 1 }] }),
    up: () => page.cdp("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] }),
  };
  const mouse = {
    down: (p) => page.cdp("Input.dispatchMouseEvent", { type: "mousePressed", ...p, button: "left", buttons: 1, clickCount: 1 }),
    move: (p) => page.cdp("Input.dispatchMouseEvent", { type: "mouseMoved", ...p, button: "left", buttons: 1 }),
    up: (p) => page.cdp("Input.dispatchMouseEvent", { type: "mouseReleased", ...p, button: "left", buttons: 0, clickCount: 1 }),
  };

  for (const [name, input] of Object.entries({ finger, mouse }))
    test(`a ${name}'s drag from the reach turns the model and opens nothing; its tap there opens the note and marks nothing; the painted number is the pin's`, async () => {
      const n = { id: "dnt_m", deliverable: "del_p", revision: "rev_p", selector: { kind: "model", world_pos: [0.33, 0.33, 0] }, body: "This face", author: ME, batch_state: "sent", status: "open", remap_state: "exact", created_at: 1, updated_at: 1, number: 1 };
      await touchScreen(page, true);
      try {
        await page.until(`matchMedia("(pointer: coarse)").matches`);
        await page.run(`(window.__m?.dispose(), window.__m = __t.mount({ url: "/f/tri.stl", notes: ${J([n])} }), true)`);
        await page.until(`!!__q("canvas.dla-3d-canvas") && !!__q(".dla-readout") && !__q(".dla-wait") && !!__q(".dla-3d-pin:not([hidden])")`, 30_000);
        await page.run(`__sleep(100)`);
        const state = () =>
          page.run(`(() => {
            const pin = __q(".dla-3d-pin"), p = pin.getBoundingClientRect(), b = pin.querySelector(".dla-pin-n").getBoundingClientRect();
            const spot = { x: Math.ceil(b.right) + 3, y: Math.round(p.top) };
            const hit = document.elementFromPoint(spot.x, spot.y);
            return { at: { x: p.left, y: p.top }, spot, onReach: spot.x > b.right && !!hit && hit.closest(".dla-3d-pin") === pin, selects: [...__m.selects], anchors: __m.anchors.length };
          })()`);
        const press = async (points) => {
          await input.down(points[0]);
          for (const p of points.slice(1)) await input.move(p);
          // Chrome gives a tap no click while the fling of a drag just before it runs: a drag rests before it is let go,
          // so it flings nothing, and is waited out.
          if (points.length > 1) await page.run(`__sleep(150)`);
          await input.up(points.at(-1));
          await page.run(`__sleep(${points.length > 1 ? 800 : 120})`);
        };
        const moved = (a, b) => Math.hypot(a.at.x - b.at.x, a.at.y - b.at.y);
        const from = (p, ...by) => by.map(([dx, dy]) => ({ x: p.x + dx, y: p.y + dy }));

        // A drag from the reach turns the model.
        const s0 = await state();
        assert.ok(s0.onReach, `the engine's hit past the painted number is the pin's reach: ${J(s0)}`);
        await press(from(s0.spot, [0, 0], [20, 5], [50, 10], [80, 15]));
        const s1 = await state();
        assert.ok(moved(s0, s1) > 5, `a drag from the reach turns the model: ${J([s0.at, s1.at])}`);
        assert.deepEqual([s1.selects, s1.anchors], [[], 0], `and opens and marks nothing: ${J(s1)}`);
        // The controls let go with it: the pointer moving on, nothing held, turns nothing.
        await page.cdp("Input.dispatchMouseEvent", { type: "mouseMoved", x: s1.spot.x + 60, y: s1.spot.y + 60 });
        await page.cdp("Input.dispatchMouseEvent", { type: "mouseMoved", x: s1.spot.x + 90, y: s1.spot.y + 20 });
        await page.run(`__sleep(60)`);
        assert.ok(moved(s1, await state()) < 0.5, "the drag ended: a pointer moving after it turns nothing");

        // A tap on the reach opens the note once, never marking the model: choosing a note moves the pins, so the click
        // a finger's tap sends after it is no pin's.
        assert.ok(s1.onReach, J(s1));
        await press([s1.spot]);
        // Whether and where the engine sends its own click after it is the engine's: it opens nothing more.
        const s2 = await state();
        assert.deepEqual(s2.selects, ["dnt_m"], `a tap on the reach opens its note, once: ${J(s2)}`);
        assert.equal(s2.anchors, 0, `and marks nothing: ${J(s2)}`);
        // Another button on the reach neither opens nor marks.
        if (name === "mouse") {
          await page.cdp("Input.dispatchMouseEvent", { type: "mousePressed", ...s2.spot, button: "right", buttons: 2, clickCount: 1 });
          await page.cdp("Input.dispatchMouseEvent", { type: "mouseReleased", ...s2.spot, button: "right", buttons: 0, clickCount: 1 });
          await page.run(`__sleep(80)`);
          const r = await state();
          assert.deepEqual([r.selects, r.anchors], [["dnt_m"], 0], `a right press on the reach does nothing of the pin's: ${J(r)}`);
        }

        // A drag from the painted number is the pin's: the model stays.
        const num = { x: Math.round(s2.at.x), y: Math.round(s2.at.y) };
        await press(from(num, [0, 0], [20, 5], [50, 10], [80, 15]));
        const s3 = await state();
        assert.ok(moved(s2, s3) < 0.5, `a drag from the painted number turns nothing: ${J([s2.at, s3.at])}`);
        assert.equal(s3.anchors, 0, `and marks nothing: ${J(s3)}`);
        // The next press is its own again: a tap on the painted number opens the note.
        const opened = s3.selects.length;
        await press([num]);
        const s4 = await state();
        assert.deepEqual([s4.selects.length, s4.anchors], [opened + 1, 0], `a tap on the painted number opens its note: ${J(s4)}`);
      } finally {
        await touchScreen(page, false);
      }
    });

  for (const first of ["the finger on the reach", "the finger on the model"])
    test(`Review 1 P2-1: a pinch with a finger on a pin's reach zooms and lets go, ${first} lifted first: it opens and marks nothing, and one finger still turns the model`, async () => {
      // Its number off the middle of the view, where the taps below read the camera.
      const n = { id: "dnt_c", deliverable: "del_p", revision: "rev_p", selector: { kind: "model", world_pos: [1, 0, 1] }, body: "This corner", author: ME, batch_state: "sent", status: "open", remap_state: "exact", created_at: 1, updated_at: 1, number: 1 };
      await touchScreen(page, true);
      try {
        await page.until(`matchMedia("(pointer: coarse)").matches`);
        await page.run(`(window.__m?.dispose(), window.__m = __t.mount({ url: "/f/cube.stl", notes: ${J([n])} }), true)`);
        await page.until(`!!__q("canvas.dla-3d-canvas") && !!__q(".dla-readout") && !__q(".dla-wait") && !!__q(".dla-3d-pin:not([hidden])")`, 30_000);
        await page.run(`(window.__ups = [], window.__upHeard ??= (addEventListener("pointerup", (e) => window.__ups.push(e.isPrimary ? "first" : "second"), true), true), __sleep(100))`);
        const where = () =>
          page.run(`(() => {
            const c = __q("canvas.dla-3d-canvas").getBoundingClientRect(), pin = __q(".dla-3d-pin"), p = pin.getBoundingClientRect(), b = pin.querySelector(".dla-pin-n").getBoundingClientRect();
            const spot = { x: Math.ceil(b.right) + 3, y: Math.round(p.top) }, hit = document.elementFromPoint(spot.x, spot.y);
            return { mid: { x: Math.round(c.left + c.width / 2), y: Math.round(c.top + c.height / 2) }, spot, onReach: !!hit && hit.closest(".dla-3d-pin") === pin };
          })()`);
        const touches = async (type, ...points) => {
          await page.cdp("Input.dispatchTouchEvent", { type, touchPoints: points });
          await page.run(`__sleep(30)`);
        };
        const count = () => page.run(`({ selects: __m.selects.length, anchors: __m.anchors.length })`);
        // A still tap on the middle of the model marks it, and the mark says where the camera is.
        const camera = async () => {
          const { mid } = await where();
          const before = await count();
          await touches("touchStart", { ...mid, id: 1 });
          await touches("touchEnd");
          const after = await count();
          assert.deepEqual(after, { selects: before.selects, anchors: before.anchors + 1 }, "one finger's tap on the model marks it");
          const [x, y, z, tx, ty, tz] = await page.run(`__m.anchors.at(-1).camera`);
          const d = [x - tx, y - ty, z - tz], away = Math.hypot(...d);
          return { away, look: d.map((v) => v / away), target: [tx, ty, tz] };
        };
        /** Two fingers, one on the model and one on the reach, moved apart by `by`, lifted one at a time. */
        const pinch = async (by) => {
          const w = await where();
          assert.ok(w.onReach, `the second finger lands on the reach: ${J(w)}`);
          const model = { x: w.mid.x, y: w.mid.y - 30, id: 1 }, onPin = { ...w.spot, id: 2 };
          await page.run(`(window.__ups = [], true)`);
          await touches("touchStart", model);
          await touches("touchStart", model, onPin);
          const end = [{ ...model, y: model.y - by }, { ...onPin, y: onPin.y + by }];
          if (by) for (const f of [0.5, 1]) await touches("touchMove", { ...model, y: model.y - by * f }, { ...onPin, y: onPin.y + by * f });
          // `touchEnd` names the one finger lifted; with none named, all still down.
          await touches("touchEnd", first === "the finger on the reach" ? end[1] : end[0]);
          await touches("touchEnd");
          await page.run(`__sleep(100)`);
          assert.deepEqual(await page.run("__ups"), first === "the finger on the reach" ? ["second", "first"] : ["first", "second"], "both fingers lifted, in this order");
        };

        const c0 = await camera();
        let n0 = await count();
        await pinch(0);
        assert.deepEqual(await count(), n0, "two still fingers open and mark nothing");
        await pinch(40);
        assert.deepEqual(await count(), n0, "a pinch opens and marks nothing");
        const c1 = await camera();
        assert.ok(c1.away < c0.away * 0.95, `fingers moved apart zoom in, the one on the reach counted: ${J([c0, c1])}`);

        // One finger on the bare model after it: it turns, at the same distance, about the same point.
        const { mid } = await where();
        n0 = await count();
        await touches("touchStart", { x: mid.x, y: mid.y - 30, id: 1 });
        for (const dx of [20, 50, 80]) await touches("touchMove", { x: mid.x + dx, y: mid.y - 30, id: 1 });
        await touches("touchEnd");
        assert.deepEqual(await count(), n0, "a drag opens and marks nothing");
        const c2 = await camera();
        const turned = Math.acos(Math.min(1, c1.look.reduce((t, v, i) => t + v * c2.look[i], 0)));
        assert.ok(turned > 0.2, `one finger turns the model (${turned.toFixed(2)} rad): ${J([c1, c2])}`);
        assert.ok(Math.abs(c2.away / c1.away - 1) < 0.005, `and never zooms it: ${J([c1.away, c2.away])}`);
        assert.ok(c2.target.every((v, i) => Math.abs(v - c1.target[i]) < 0.005), `nor moves it aside: ${J([c1.target, c2.target])}`);
      } finally {
        await touchScreen(page, false);
      }
    });

  // Two pins, the second brought under the finger by what a press on the first one's reach does. Where each stands is
  // worked out from the camera, as the view draws it (OrbitControls: a drag of the view's height is a whole turn).
  const V = {
    add: (a, b, k = 1) => a.map((v, i) => v + b[i] * k),
    unit: (a) => a.map((v) => v / Math.hypot(...a)),
    cross: (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]],
  };
  /** How far the camera (`[x, y, z, tx, ty, tz]`) stands from what it looks at. */
  const away = (cam) => Math.hypot(...V.add(cam.slice(0, 3), cam.slice(3), -1));
  /** The place in the model drawn at `px` in a view of `rect`, `depth` in front of the camera. */
  const worldAt = (cam, rect, px, depth) => {
    const back = V.unit(V.add(cam.slice(0, 3), cam.slice(3), -1));
    const right = V.unit(V.cross([0, 1, 0], back));
    const k = (2 * Math.tan(Math.PI / 8) * depth) / rect.height;
    const at = V.add(V.add(cam.slice(0, 3), back, -depth), right, (px.x - rect.left - rect.width / 2) * k);
    return V.add(at, V.cross(back, right), (rect.top + rect.height / 2 - px.y) * k);
  };
  /** The camera after a drag of `dx` across. */
  const turned = (cam, rect, dx) => {
    const [x, y, z] = V.add(cam.slice(0, 3), cam.slice(3), -1);
    const a = Math.atan2(x, z) - (2 * Math.PI * dx) / rect.height;
    return [...V.add([Math.hypot(x, z) * Math.sin(a), y, Math.hypot(x, z) * Math.cos(a)], cam.slice(3)), ...cam.slice(3)];
  };
  /** Off a pin's middle, on its 44px reach and past its painted number. */
  const REACH = 20;
  const model = (k, world_pos, camera) => ({ id: `dnt_${k}`, deliverable: "del_p", revision: "rev_p", selector: { kind: "model", world_pos, ...(camera ? { camera } : {}) }, body: `Place ${k}`, author: ME, batch_state: "sent", status: "open", remap_state: "exact", created_at: k, updated_at: k, number: k });
  const open = async (notes, more = {}) => {
    await page.run(`(window.__m?.dispose(), window.__m = __t.mount(${J({ url: "/f/cube.stl", notes, ...more })}), true)`);
    await page.until(`!!__q("canvas.dla-3d-canvas") && !!__q(".dla-readout") && !__q(".dla-wait") && document.querySelectorAll(".dla-3d-pin:not([hidden])").length === ${notes.length}`, 30_000);
    await page.run(`(window.__heard = [], window.__hears ??= (["pointerdown", "pointermove", "pointerup", "pointercancel", "click"].forEach((t) => addEventListener(t, (e) => window.__heard.push([t, Math.round(e.clientX), e.target.closest?.(".dla-3d-pin")?.getAttribute("aria-label") ?? e.target.className, e.detail]), true)), true), __sleep(100))`);
  };
  const said = () => page.run(`({ selects: [...__m.selects], anchors: __m.anchors.length })`);
  const hit = (p) => page.run(`document.elementFromPoint(${p.x}, ${p.y})?.closest(".dla-3d-pin")?.getAttribute("aria-label") ?? null`);
  /** A press at `p` lands on pin `k`'s reach, past the number it paints. */
  const onReach = async (p, k) => assert.ok((await hit(p)) === `Note ${k}` && p.x > (await number(k)).right, `the finger lands on pin ${k}'s reach`);
  const number = (k) => page.run(`(() => { const b = __q('.dla-3d-pin[aria-label="Note ${k}"] .dla-pin-n').getBoundingClientRect(); return { x: Math.round(b.left + b.width / 2), y: Math.round(b.top + b.height / 2), right: b.right }; })()`);
  /** A late click of a pointer's on whatever stands at `p`, sent as an engine may that sends none (or elsewhere) here. */
  const lateClick = (p) => page.run(`(document.elementFromPoint(${p.x}, ${p.y}).dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, detail: 1, clientX: ${p.x}, clientY: ${p.y} })), true)`);
  const enter = async (k) => {
    await page.run(`(__q('.dla-3d-pin[aria-label="Note ${k}"]').focus({ preventScroll: true }), true)`);
    const key = { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 };
    await page.cdp("Input.dispatchKeyEvent", { type: "keyDown", ...key, text: "\r" });
    await page.cdp("Input.dispatchKeyEvent", { type: "keyUp", ...key });
  };
  const tap = async (p) => {
    await finger.down({ x: p.x, y: p.y });
    await finger.up();
    await page.run(`__sleep(150)`);
  };
  /** The view as it opens: its place on screen and its camera, told by a mark on the middle of the model. */
  const opening = async () => {
    await open([]);
    const rect = await page.run(`(() => { const r = __q("canvas.dla-3d-canvas").getBoundingClientRect(); return { left: r.left, top: r.top, width: r.width, height: r.height }; })()`);
    const mid = { x: Math.round(rect.left + rect.width / 2), y: Math.round(rect.top + rect.height / 2) };
    await tap(mid);
    return { rect, mid, cam: await page.run(`__m.anchors[0].camera`) };
  };
  const touching = (name, body) =>
    test(name, async () => {
      await touchScreen(page, true);
      try {
        await page.until(`matchMedia("(pointer: coarse)").matches`);
        await body();
      } finally {
        await touchScreen(page, false);
      }
    });

  touching("m2: a tap on a pin's reach opens its note, which turns the camera and brings another pin under the finger: that one's note stays shut", async () => {
    const { rect, mid, cam } = await opening();
    const pin1 = { x: mid.x - 60, y: mid.y - 40 }, spot = { x: pin1.x + REACH, y: pin1.y };
    const seen = turned(cam, rect, 120);
    await open([model(1, worldAt(cam, rect, pin1, away(cam) * 0.7), seen), model(2, worldAt(seen, rect, spot, away(cam) * 1.6))], { follow: true });
    await onReach(spot, 1);
    await tap(spot);
    const heard = J(await page.run("__heard"));
    assert.equal(await hit(spot), "Note 2", "pin 2 stands under the finger once note 1 is shown");
    assert.deepEqual(await said(), { selects: ["dnt_1"], anchors: 0 }, `note 1 opens once, note 2 never: ${heard}`);
    await lateClick(spot);
    assert.deepEqual(await said(), { selects: ["dnt_1"], anchors: 0 }, "a click that comes later still opens nothing");
    // The next press is its own again.
    await tap(await number(2));
    assert.deepEqual(await said(), { selects: ["dnt_1", "dnt_2"], anchors: 0 }, "a tap on pin 2's number opens note 2");
  });

  touching("n1: a short drag from a pin's reach turns the model and brings another pin under the finger: its click opens neither note", async () => {
    const { rect, mid, cam } = await opening();
    const pin1 = { x: mid.x - 60, y: mid.y - 40 }, spot = { x: pin1.x + REACH, y: pin1.y };
    // Past REACH_TAP, within what an engine may still call a tap and click.
    const end = { x: spot.x + 13, y: spot.y };
    await open([model(1, worldAt(cam, rect, pin1, away(cam))), model(2, worldAt(turned(cam, rect, 13), rect, end, away(cam) * 1.6))]);
    await onReach(spot, 1);
    await finger.down(spot);
    for (const dx of [4, 9, 13]) await finger.move({ x: spot.x + dx, y: spot.y });
    await finger.up();
    await page.run(`__sleep(400)`);
    const heard = J(await page.run("__heard"));
    assert.equal(await hit(end), "Note 2", `the drag turned the model: pin 2 stands under the finger: ${heard}`);
    assert.deepEqual(await said(), { selects: [], anchors: 0 }, `the drag opens and marks nothing: ${heard}`);
    await lateClick(end);
    assert.deepEqual(await said(), { selects: [], anchors: 0 }, "a click that comes later opens nothing");
    // A key's click is the pin's own, even now; so is the next press.
    await enter(2);
    assert.deepEqual(await said(), { selects: ["dnt_2"], anchors: 0 }, "Enter on pin 2 opens note 2");
    await tap(await number(2));
    assert.deepEqual(await said(), { selects: ["dnt_2", "dnt_2"], anchors: 0 }, "a tap on pin 2's number opens note 2");
  });

  for (const second of ["the model", "another pin's number"])
    touching(`n1: a pinch from a pin's reach, its second finger on ${second}: a click after it opens no note`, async () => {
      const { rect, mid, cam } = await opening();
      const pin1 = { x: mid.x - 60, y: mid.y - 40 }, pin2 = { x: mid.x + 60, y: mid.y + 40 };
      await open([model(1, worldAt(cam, rect, pin1, away(cam))), model(2, worldAt(cam, rect, pin2, away(cam)))]);
      const one = { x: pin1.x + REACH, y: pin1.y, id: 1 }, two = second === "the model" ? { x: mid.x, y: mid.y - 120, id: 2 } : { ...pin2, id: 2 };
      await onReach(one, 1);
      assert.equal(await hit(two), second === "the model" ? null : "Note 2", "where the second finger lands");
      await page.cdp("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [one] });
      await page.cdp("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [one, two] });
      // The first finger moves, so its lift is no tap (which would open its own note).
      for (const dx of [10, 20]) await page.cdp("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ ...one, x: one.x + dx }, two] });
      await page.cdp("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [two] });
      await page.cdp("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      await page.run(`__sleep(400)`);
      assert.deepEqual(await said(), { selects: [], anchors: 0 }, "the pinch opens and marks nothing");
      // One for each finger.
      for (let i = 0; i < 2; i++) await lateClick(await number(2));
      assert.deepEqual(await said(), { selects: [], anchors: 0 }, "nor does a click after it");
      await tap(await number(2));
      assert.deepEqual(await said(), { selects: ["dnt_2"], anchors: 0 }, "the next press is its own: a tap on pin 2's number opens note 2");
    });

  touching("m1: while a model is read again there is nothing to turn: a tap on a pin's reach opens its note through the pin's own click", async () => {
    const { rect, mid, cam } = await opening();
    const pin1 = { x: mid.x - 60, y: mid.y - 40 }, spot = { x: pin1.x + REACH, y: pin1.y };
    await open([model(1, worldAt(cam, rect, pin1, away(cam)))]);
    await page.run(`(__m.setUrl("/f/slow.stl"), true)`);
    await page.until(`!__q("canvas.dla-3d-canvas") && !!__q(".dla-3d-pin:not([hidden])")`);
    await onReach(spot, 1);
    await tap(spot);
    assert.deepEqual(await said(), { selects: ["dnt_1"], anchors: 0 });
  });

  touching("a model read again under a finger on a pin's reach: the lift is the pin's own, and its click opens the note", async () => {
    const { rect, mid, cam } = await opening();
    const pin1 = { x: mid.x - 60, y: mid.y - 40 }, spot = { x: pin1.x + REACH, y: pin1.y };
    await open([model(1, worldAt(cam, rect, pin1, away(cam)))]);
    await onReach(spot, 1);
    await finger.down(spot);
    await page.run(`(__m.setUrl("/f/slow.stl"), true)`);
    await page.until(`!__q("canvas.dla-3d-canvas") && !!__q(".dla-3d-pin:not([hidden])")`);
    await finger.up();
    await page.run(`__sleep(150)`);
    assert.deepEqual(await said(), { selects: ["dnt_1"], anchors: 0 }, `opened once: ${J(await page.run("__heard"))}`);
  });

  // `#55176`: WebKit (iOS 18.7) gives the lift of a finger that never moved to the pin it landed on, though the canvas was
  // asked to hold it. Here the canvas holds nothing, so Chrome's own lift and cancel go to the pin too.
  const unheld = (name, body) =>
    touching(`WebKit, a press the canvas does not hold: ${name}`, async () => {
      // The canvas's own, over Element's; deleted, Element's is back.
      await page.run(`(HTMLCanvasElement.prototype.setPointerCapture = () => {}, true)`);
      try {
        await body();
      } finally {
        await page.run(`(delete HTMLCanvasElement.prototype.setPointerCapture, true)`);
      }
    });
  const heardOn = async (type, k) => assert.ok((await page.run("__heard")).some(([t, , on]) => t === type && on === `Note ${k}`), `the engine's ${type} went to pin ${k}: ${J(await page.run("__heard"))}`);
  /** One finger on the bare model turns it, at the same distance: the controls count no finger still down. */
  const turnsStill = async (mid) => {
    const bare = async () => {
      for (const [dx, dy] of [[0, 0], [0, -70], [70, 0], [0, 70], [-70, 0]]) if ((await hit({ x: mid.x + dx, y: mid.y + dy })) === null) return { x: mid.x + dx, y: mid.y + dy };
      throw new Error("pins all over the model");
    };
    const look = async () => {
      const n = (await said()).anchors;
      await tap(await bare());
      assert.equal((await said()).anchors, n + 1, "a tap on the bare model marks it");
      return page.run(`__m.anchors.at(-1).camera`);
    };
    const a = await look();
    const from = await bare();
    await finger.down(from);
    for (const dx of [20, 50, 80]) await finger.move({ x: from.x + dx, y: from.y });
    await finger.up();
    await page.run(`__sleep(100)`);
    const b = await look();
    const way = (c) => V.unit(V.add(c.slice(0, 3), c.slice(3), -1));
    const angle = Math.acos(Math.min(1, way(a).reduce((t, v, i) => t + v * way(b)[i], 0)));
    assert.ok(angle > 0.2 && Math.abs(away(b) / away(a) - 1) < 0.005, `one finger turns the model (${angle.toFixed(2)} rad) and never zooms it: ${J([a, b])}`);
  };

  unheld("a still tap on a pin's reach opens its note once, and the pin it brings under the finger stays shut", async () => {
    const { rect, mid, cam } = await opening();
    const pin1 = { x: mid.x - 60, y: mid.y - 40 }, spot = { x: pin1.x + REACH, y: pin1.y };
    const seen = turned(cam, rect, 120);
    await open([model(1, worldAt(cam, rect, pin1, away(cam) * 0.7), seen), model(2, worldAt(seen, rect, spot, away(cam) * 1.6))], { follow: true });
    await onReach(spot, 1);
    await tap(spot);
    await heardOn("pointerup", 1);
    assert.equal(await hit(spot), "Note 2", "pin 2 stands under the finger once note 1 is shown");
    assert.deepEqual(await said(), { selects: ["dnt_1"], anchors: 0 }, `note 1 opens, once: ${J(await page.run("__heard"))}`);
    await lateClick(spot);
    assert.deepEqual(await said(), { selects: ["dnt_1"], anchors: 0 }, "a late click on pin 2 opens nothing");
    await turnsStill(mid);
    assert.deepEqual((await said()).selects, ["dnt_1"]);
  });

  for (const first of ["the finger on the reach", "the finger on the model"])
    unheld(`two still fingers, one on a pin's reach, ${first} lifted first, open and mark nothing`, async () => {
      const { rect, mid, cam } = await opening();
      const pin1 = { x: mid.x - 60, y: mid.y - 40 };
      await open([model(1, worldAt(cam, rect, pin1, away(cam)))]);
      const one = { x: mid.x + 60, y: mid.y + 40, id: 1 }, two = { x: pin1.x + REACH, y: pin1.y, id: 2 };
      await onReach(two, 1);
      assert.equal(await hit(one), null, "the first finger lands on the bare model");
      await page.cdp("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [one] });
      await page.cdp("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [one, two] });
      await page.cdp("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [first === "the finger on the reach" ? two : one] });
      await page.cdp("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      await page.run(`__sleep(150)`);
      await heardOn("pointerup", 1);
      assert.deepEqual(await said(), { selects: [], anchors: 0 });
      await turnsStill(mid);
      assert.deepEqual((await said()).selects, []);
    });

  unheld("a press on a pin's reach the browser takes over opens and marks nothing, and leaves nothing held", async () => {
    const { rect, mid, cam } = await opening();
    const pin1 = { x: mid.x - 60, y: mid.y - 40 }, spot = { x: pin1.x + REACH, y: pin1.y };
    await open([model(1, worldAt(cam, rect, pin1, away(cam)))]);
    await onReach(spot, 1);
    await finger.down(spot);
    await page.cdp("Input.dispatchTouchEvent", { type: "touchCancel", touchPoints: [] });
    await page.run(`__sleep(150)`);
    await heardOn("pointercancel", 1);
    assert.deepEqual(await said(), { selects: [], anchors: 0 });
    await turnsStill(mid);
    await tap(await number(1));
    assert.deepEqual((await said()).selects, ["dnt_1"], "a tap on the pin's number opens its note");
  });
});
