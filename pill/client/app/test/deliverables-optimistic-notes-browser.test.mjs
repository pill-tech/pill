// Wave E2 (waves/active #50320) in a real headless Chrome: a deliverable's notes change at once (0ms), ahead of a hub
// that takes its time (400ms and more), and come back as they were when it refuses.
//
// 1. On the Deliverable Surface built by Vite as the app builds it (the app's CSS and icons), over a stand-in hub that
//    keeps the notes, answers late (`slow`), reads them back late (`readSlow`), refuses what it is told to (`refuse`)
//    and can hand the surface a read from before a change (`stale`): Add note, a draft's edit, Discard, Resolve and
//    Reopen, and Send updates to thread are each drawn before the hub answers, follow the hub's id for a draft added a
//    moment ago, are never drawn back by a stale read, and are taken back, said in an alert, when refused (the words of a
//    refused note back in the field only when it is still empty).
// 2. In the real app on the demo hub (`target/release/pill-hub`), Desktop 1440×900, Tablet 834×1194 and Phone 390×844
//    (a finger's), Dark and Light: the same, with the hub's answers held back in the page (`__pill.the().send`), and the
//    pictures for the visual audit when OPT_SHOTS names a folder: Home's rows with a table's preview cleaned (UX-37(3)),
//    and Notes with a draft drawn at once (dictated, with a file), the drafts sent at once, a discard refused and taken
//    back, an edit refused and open again on its words, a send refused, and a Resolve refused.
//
//   CHROME=… node --test test/deliverables-optimistic-notes-browser.test.mjs
//   CHROME=… OPT_SHOTS=shots/wave-e2 node --test test/deliverables-optimistic-notes-browser.test.mjs
//
// The pure parts: deliverables-optimistic-notes.test.mjs.

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { openChrome } from "./deliverables-voice-harness.mjs";

const J = JSON.stringify;
const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src");
const HUB = resolve(here, "../../../target/release/pill-hub");
const SHOTS = process.env.OPT_SHOTS ? resolve(process.env.OPT_SHOTS) : "";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const ME = { kind: "member", member: "mem_1" };
const AGENT = { kind: "thread", thread: "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV" };
const T = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV";
const note = (id, over = {}) => ({ id, deliverable: "del_v", revision: "rev_6", selector: { kind: "whole" }, body: "b", author: ME, batch_state: "draft", status: "open", remap_state: "exact", created_at: 1, updated_at: 1, rev: 1, created_rev: 1, ...over });
const SENT = note("dnt_sent", { body: "Check this against the ledger.", author: AGENT, batch_state: "sent", sent_at: 1, replies: [{ author: AGENT, body: "Agreed, checking now.", at: 2 }] });
const DONE = note("dnt_done", { body: "Round the totals.", author: AGENT, batch_state: "sent", sent_at: 2, status: "resolved", resolved_at: 3, resolved_by: AGENT });

// ------------------------------------------------------------------------------------------------- the page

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
import { queueReply, clearReplies, queuedReplies } from ${J(resolve(SRC, "deliverables/replyQueue.ts"))};

document.body.insertAdjacentHTML("afterbegin", sprite);
const ME = { kind: "member", member: "mem_1" };
const AGENT = { kind: "thread", thread: "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV" };
const PROJECT = "prj_01ARZ3NDEKTSV4RRFFQ69G5FAW";
const EDITS = { fromRevision: "rev_4", fromSeq: 4, toRevision: "rev_6", toSeq: 6, editRevisionIds: ["rev_5", "rev_6"], headline: "Your edits (rev 4 → 6)" };
const clone = (v: any) => JSON.parse(JSON.stringify(v));

/** A canvas that draws a marker per note it is handed (its number), so a marker drawn at once is seen. */
function Probe(p: any) {
  (window as any).__select = (s: any) => p.onSelectAnchor?.(s);
  return (
    <div class="t-probe" style="height:100%;display:grid;place-items:center;color:var(--u-text-2);font:var(--u-t-ui)">
      <div>Q4 plan</div>
      <div class="t-markers">{(p.notes ?? []).map((n: any) => <span class="t-marker" data-note={n.id}>{n.number}</span>)}</div>
    </div>
  );
}
const probe = { id: "probe", kind: "data", canHandle: () => true, capabilities: () => ({ view: true, annotate: true, edit: true, search: false, outline: false, compare: false, selectors: ["cells"] }), Component: Probe };

function mount(o: any) {
  const el = document.createElement("div");
  el.className = "t-shot";
  el.style.cssText = "position:fixed;inset:0;display:flex;justify-content:flex-end;background:var(--u-ground);color:var(--u-text)";
  const host = document.createElement("div");
  host.style.cssText = "display:grid;min-width:0;height:100%;flex:1;";
  el.append(host);
  document.body.append(el);
  // \`keepReplies\`: the file closed and opened again, what waits on it as it was.
  if (!o.keepReplies) clearReplies("del_v");
  for (const r of o.queued ?? []) queueReply("del_v", r.note, r.body, !!r.voice, !!r.reopen);
  // The stand-in hub: it keeps the notes, answers \`slow\` ms late, reads them back \`readSlow\` ms after, refuses what
  // \`refuse\` names. Every read it hands the surface is kept (\`reads\`): \`stale(i)\` hands one back again.
  const hub = { notes: clone(o.notes ?? []), slow: o.slow ?? 10, readSlow: o.readSlow ?? 10, refuse: new Set<string>(o.refuse ?? []), n: 0 };
  const [notes, setNotes] = createSignal<any[]>(clone(hub.notes));
  const reads: any[][] = [clone(hub.notes)];
  const log = { calls: [] as any[], said: [] as string[], answered: 0 };
  const readBack = () => setTimeout(() => { const r = clone(hub.notes); reads.push(r); setNotes(r); }, hub.readSlow);
  const apply = (name: string, args: any) => {
    const find = (id: string) => hub.notes.find((n: any) => n.id === id);
    if (name === "deliverable.note_add") {
      const id = "dnt_01ARZ3NDEKTSV4RRFFQ69G5F" + String(++hub.n).padStart(2, "0");
      hub.notes.push({ id, deliverable: "del_v", revision: args.revision ?? "rev_6", selector: args.selector, body: args.body, author: ME, ...(args.voice ? { voice: true } : {}), ...(args.files ? { files: args.files } : {}), ...(args.refs ? { refs: args.refs.map((r: any) => ({ ...r, title: "Ref " + r.id })) } : {}), batch_state: "draft", status: "open", remap_state: "exact", created_at: Date.now(), updated_at: Date.now(), rev: 1, created_rev: 1 });
      // As the hub answers (record/src/reduce/deliverable.rs note_out); \`unnamed\`: a sink that took it and named none.
      return o.unnamed ? { kind: "done" } : { kind: "deliverable", deliverable: { op: "note", note: id, deliverable: "del_v", status: "open", batch_state: "draft", remap_state: "exact" } };
    }
    if (name === "deliverable.note_update") {
      const n = find(args.note);
      if (!n) throw new Error("No such note");
      if (args.status) Object.assign(n, args.status === "resolved" ? { status: "resolved", resolved_at: Date.now(), resolved_by: ME } : { status: "open", resolved_at: undefined, resolved_by: undefined });
      if (typeof args.body === "string") { n.body = args.body; if (args.voice) n.voice = true; else delete n.voice; }
      if (typeof args.reply === "string") n.replies = [...(n.replies ?? []), { author: ME, body: args.reply, at: Date.now(), ...(args.voice ? { voice: true } : {}) }];
      n.rev++;
      return { kind: "done" };
    }
    if (name === "deliverable.note_discard") {
      if (!find(args.note)) throw new Error("No such note");
      hub.notes = hub.notes.filter((n: any) => n.id !== args.note);
      return { kind: "done" };
    }
    if (name === "deliverable.note_send_batch") {
      // As the hub: the replies are read before the drafts go, and one on a draft, or on no note, refuses the whole batch.
      for (const r of args.replies ?? []) {
        if (!find(r.note)) throw new Error("No such note " + r.note);
        if (find(r.note).batch_state === "draft") throw new Error(r.note + " is a draft: a draft is sent before it is replied to");
      }
      for (const id of args.notes ?? []) { const n = find(id); if (!n) throw new Error("No such note " + id); Object.assign(n, { batch_state: "sent", sent_at: Date.now() }); n.rev++; }
      for (const r of args.replies ?? []) { const n = find(r.note); n.replies = [...(n.replies ?? []), { author: ME, body: r.body, at: Date.now(), ...(r.voice ? { voice: true } : {}) }]; if (r.reopen) Object.assign(n, { status: "open", resolved_at: undefined, resolved_by: undefined }); n.rev++; }
      return { kind: "done", deliverable: {} };
    }
    return { kind: "done" };
  };
  const send = async (name: string, args: any) => {
    const call = { name, args: clone(args), at: performance.now(), done: false };
    log.calls.push(call);
    await new Promise((r) => setTimeout(r, hub.slow));
    call.done = true;
    log.answered++;
    if (hub.refuse.has(name)) throw new Error(o.why ?? "The hub refused it");
    const out = apply(name, args);
    readBack();
    return out;
  };
  const d = { id: "del_v", name: "plan.md", media_type: "text/markdown", source: { kind: "artifact", attachment: "att_v" }, scope: "owner", project: PROJECT, revision_count: 6, head_revision: "rev_6", thread: o.thread, archived: false, created_at: 0, updated_at: 0, created_by: AGENT, rev: 0, created_rev: 0 };
  const r = { id: "rev_6", deliverable: "del_v", seq: 6, state: "committed", parents: ["rev_5"], actor: ME, summary: "Edited in Pill", created_at: 0, byte_size: 400 };
  const [edits, setEdits] = createSignal(o.edits ? EDITS : null);
  const dispose = render(
    () => (
      <DeliverableSurface
        deliverable={d}
        revision={r}
        fileUrl="/f/plan.md"
        placement={o.placement ?? "fullpage"}
        theme={o.theme ?? "dark"}
        me={ME}
        notes={notes()}
        thread={o.thread}
        sendCommand={send}
        adapter={probe as any}
        edits={edits()}
        onEditsReturned={() => setEdits(null)}
        onSaid={(w: string) => log.said.push(w)}
        onPlacementChange={() => {}}
        onClose={() => {}}
        notesOpen={true}
        authorName={(a: any) => (a.kind === "member" ? "You" : "Agent")}
      />
    ),
    host,
  );
  return { el, log, hub, reads, stale: (i: number) => setNotes(clone(reads[i])), dispose: () => (dispose(), el.remove()) };
}

bootDeliverables();
(window as any).__t = { mount, queued: () => [...queuedReplies("del_v")] };
(window as any).__ready = true;
`;

async function harness(flags = []) {
  const { build } = await import("vite");
  const solid = (await import("@solidjs/vite-plugin")).default;
  const srcDir = mkdtempSync(join(here, ".dlopt-src-"));
  const outDir = mkdtempSync(join(tmpdir(), "pill-dlopt-out-"));
  let server;
  let page;
  const close = async () => {
    await page?.close();
    await new Promise((r) => (server ? server.close(() => r()) : r()));
    for (const dir of [srcDir, outDir]) if (existsSync(dir)) rmSync(dir, { recursive: true, force: true });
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
    const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".woff2": "font/woff2", ".wasm": "application/wasm" };
    server = createServer((req, res) => {
      const path = decodeURIComponent((req.url ?? "/").split("?")[0]);
      if (path === "/f/plan.md") return void res.writeHead(200, { "content-type": "text/markdown" }).end("# Q4 plan\n");
      const file = join(outDir, path === "/" ? "index.html" : path.replace(/^\/+/, ""));
      if (!file.startsWith(outDir) || !existsSync(file)) return void res.writeHead(404).end();
      res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" }).end(readFileSync(file));
    });
    await new Promise((r) => server.listen(0, "127.0.0.1", r));
    page = await openChrome(`http://127.0.0.1:${server.address().port}/`, { flags });
    await page.until("window.__ready === true", 30_000);
    await page.run(`
      window.__q = (sel) => window.__m.el.querySelector(sel);
      window.__all = (sel) => [...window.__m.el.querySelectorAll(sel)];
      window.__text = (sel) => (window.__q(sel)?.textContent ?? "").replace(/\\s+/g, " ").trim();
      window.__btn = (label, root) => [...(root ? window.__q(root) : window.__m.el).querySelectorAll("button")].find((b) => b.textContent.replace(/\\s+/g, " ").trim() === label || b.getAttribute("aria-label") === label);
      // A frame for the DOM to be drawn, and no more: well under any hub's answer.
      window.__frame = () => new Promise((r) => requestAnimationFrame(() => setTimeout(r, 0)));
      true;
    `);
  } catch (e) {
    await close();
    throw e;
  }
  return { page, close };
}

/** In the page: what Notes shows now. */
const STATE = `(() => {
  const m = window.__m;
  const rows = (sel) => __all(sel).map((li) => ({ id: li.dataset.note, body: (li.querySelector(".dlv-note-body")?.textContent ?? "").trim() }));
  const seg = [...m.el.querySelectorAll(".dlv-seg [aria-checked]")].map((b) => b.textContent.replace(/\\s+/g, " ").trim());
  return {
    drafts: rows(".dlv-ready .dlv-note.is-draft"),
    sent: rows(".dlv-notes-list > .dlv-notes-scroll > section:not(.dlv-ready) .dlv-note, .dlv-notes-scroll > ol .dlv-note"),
    all: rows(".dlv-note[data-note]"),
    seg,
    tray: __q(".dlv-tray-foot") ? __text(".dlv-tray-summary") : null,
    sending: !!__q(".dlv-tray-foot [aria-busy=true]"),
    alert: [...m.el.querySelectorAll("[role=alert]")].map((a) => a.textContent.replace(/\\s+/g, " ").trim()).filter(Boolean),
    field: __q(".dlv-notes-field textarea")?.value ?? null,
    fieldDisabled: !!__q(".dlv-notes-field button[type=submit]")?.disabled,
    markers: __all(".t-marker").map((x) => x.dataset.note),
    calls: m.log.calls.map((c) => ({ name: c.name, args: c.args, done: c.done })),
    answered: m.log.answered,
    said: m.log.said.slice(),
  };
})()`;

/**
 * In the page: every refusal callout as drawn. Colours are read off a canvas (a \`color-mix\` computes to \`color(srgb …)\`),
 * the contrast of its words, its mark and its Dismiss on it, and how far its tint is from what it lies on (summed RGB).
 */
const CALLOUTS = `(() => {
  const cx = Object.assign(document.createElement("canvas"), { width: 1, height: 1 }).getContext("2d", { willReadFrequently: true });
  const rgba = (c, over) => { cx.clearRect(0, 0, 1, 1); if (over) { cx.fillStyle = "rgb(" + over.join(",") + ")"; cx.fillRect(0, 0, 1, 1); } cx.fillStyle = c; cx.fillRect(0, 0, 1, 1); return [...cx.getImageData(0, 0, 1, 1).data].slice(0, 3); };
  const lum = (c) => { const [r, g, b] = c.map((v) => ((v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
  const ratio = (a, b) => { const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p); return Math.round(((x + 0.05) / (y + 0.05)) * 100) / 100; };
  const under = (el) => { for (let p = el.parentElement; p; p = p.parentElement) { const c = getComputedStyle(p).backgroundColor; if (c !== "rgba(0, 0, 0, 0)" && c !== "transparent") return rgba(c); } return [0, 0, 0]; };
  return __all(".dlv-refused").map((el) => {
    const s = getComputedStyle(el);
    const base = under(el);
    const bg = rgba(s.backgroundColor, base);
    const on = (sel) => ratio(rgba(getComputedStyle(el.querySelector(sel)).color, bg), bg);
    const r = el.getBoundingClientRect();
    const x = el.querySelector(".dlv-refused-x").getBoundingClientRect();
    const words = el.querySelector(".dlv-refused-t");
    const p = el.parentElement.getBoundingClientRect();
    const tray = el.parentElement.classList.contains("dlv-tray-foot");
    const over = tray ? { bottom: p.top } : el.previousElementSibling.getBoundingClientRect();
    const send = tray ? el.parentElement.querySelector(".is-primary") : null;
    const b = send?.getBoundingClientRect();
    return {
      where: tray ? "tray" : "notes",
      what: on(".dlv-refused-what"), why: on(".dlv-error"), mark: on(".ic"), x: on(".dlv-refused-x"),
      apart: bg.reduce((n, v, i) => n + Math.abs(v - base[i]), 0),
      border: s.borderTopWidth, shadow: s.boxShadow,
      inside: r.left >= p.left + 8 && r.right <= p.right - 8 && r.right <= innerWidth && words.scrollWidth <= words.clientWidth + 1 && x.right <= r.right + 1 && x.top >= r.top - 1 && x.bottom <= r.bottom + 1,
      press: [Math.round(x.width), Math.round(x.height)],
      gap: Math.round(r.top - over.bottom),
      sendWhole: !!b && send.scrollWidth <= send.clientWidth + 1 && b.right <= p.right && b.left >= p.left,
      sendUnder: !!b && b.top >= r.bottom,
      h: Math.round(r.height),
    };
  });
})()`;

describe("Wave E2: notes change at once, ahead of a slow hub, in Chrome", { skip: !process.env.CHROME && "CHROME is not set" }, () => {
  let h;
  let page;
  before(async () => {
    h = await harness();
    page = h.page;
  });
  after(async () => {
    await page?.run(`(window.__m?.dispose(), true)`).catch(() => {});
    await h?.close();
  });
  const mount = (o) => page.run(`(window.__m?.dispose(), window.__m = __t.mount(${J(o)}), true)`);
  const state = () => page.run(STATE);
  /** Types into a field as a person does (an input event). */
  const type = (sel, value) => page.run(`(() => { const f = __q(${J(sel)}); f.focus(); f.value = ${J(value)}; f.dispatchEvent(new InputEvent("input", { bubbles: true })); return true; })()`);
  /** Presses, then reads Notes one frame later: what was drawn before any hub could answer. */
  const pressNow = (expr) => page.run(`(async () => { ${expr}; await __frame(); return ${STATE}; })()`);

  test("Add note: drawn in Ready to send at once (count, tray, marker), the field empty and open for the next; named by the hub after", async () => {
    await mount({ thread: T, slow: 800, notes: [SENT] });
    await page.until(`!!__q(".dlv-notes-field textarea")`);
    await type(".dlv-notes-field textarea", "Tighten the intro");
    const s = await pressNow(`__q(".dlv-notes-field button[type=submit]").click()`);
    assert.equal(s.answered, 0, "the hub has not answered");
    assert.deepEqual(s.calls.map((c) => c.name), ["deliverable.note_add"]);
    assert.equal(s.drafts.length, 1, `drawn in Ready to send: ${J(s)}`);
    assert.equal(s.drafts[0].body, "Tighten the intro");
    assert.match(s.drafts[0].id, /^opt:dnt:/);
    assert.equal(s.field, "", "the field empty at once");
    assert.equal(s.tray, "1 note", "the tray at once");
    assert.ok(s.markers.includes(s.drafts[0].id), "its marker on the canvas at once");
    assert.ok(s.seg.some((w) => w === "Open 1"), `the Open count is sent notes: ${J(s.seg)}`);
    // A second note at once: nothing locked.
    await type(".dlv-notes-field textarea", "And the outro");
    const s2 = await pressNow(`__q(".dlv-notes-field button[type=submit]").click()`);
    assert.equal(s2.drafts.length, 2, "a second note at once");
    assert.equal(s2.tray, "2 notes");
    // Named by the hub and read back: the same two drafts, by the hub's ids, never three.
    await page.until(`__m.log.answered === 2 && __all(".dlv-ready .dlv-note.is-draft").every((li) => li.dataset.note.startsWith("dnt_"))`, 8000);
    await sleep(100);
    const s3 = await state();
    assert.deepEqual(s3.drafts.map((d) => d.body), ["Tighten the intro", "And the outro"]);
    assert.deepEqual(s3.alert, []);
  });

  test("Add note refused: taken off, said, and its words back in the field only when the field is still empty", async () => {
    await mount({ thread: T, slow: 500, refuse: ["deliverable.note_add"] });
    await page.until(`!!__q(".dlv-notes-field textarea")`);
    await type(".dlv-notes-field textarea", "Lost words");
    const s = await pressNow(`__q(".dlv-notes-field button[type=submit]").click()`);
    assert.equal(s.drafts.length, 1, "drawn at once");
    assert.equal(s.field, "");
    await page.until(`__m.log.answered === 1 && !__q(".dlv-ready .dlv-note.is-draft")`, 5000);
    const back = await state();
    assert.equal(back.field, "Lost words", "back in the empty field");
    assert.deepEqual(back.alert, ["Note not added The hub refused it"], "what did not happen, then why");
    assert.equal(back.tray, null, "nothing waits");

    // Words written meanwhile are never written over.
    await type(".dlv-notes-field textarea", "First try");
    await page.run(`(__q(".dlv-notes-field button[type=submit]").click(), true)`);
    await type(".dlv-notes-field textarea", "Something new");
    await page.until(`__m.log.answered === 2`, 5000);
    await sleep(50);
    assert.equal((await state()).field, "Something new", "the new words stay");
  });

  test("a draft's edit: the new words and the edit closed at once; refused, the draft as it was, said", async () => {
    const row = `.dlv-note[data-note="dnt_d1"]`;
    await mount({ thread: T, slow: 600, notes: [note("dnt_d1", { body: "Tighten the intro" })] });
    await page.until(`!!__q(${J(`${row} .dlv-row-actions .dlv-link`)})`);
    await page.run(`(__btn("Edit", ${J(row)}).click(), true)`);
    await page.until(`!!__q(${J(`${row} textarea`)})`);
    await type(`${row} textarea`, "Tighten the intro and the end");
    let s = await pressNow(`__btn("Save", ${J(row)}).click()`);
    assert.equal(s.answered, 0);
    assert.equal(await page.run(`!!__q(${J(`${row} textarea`)})`), false, "closed at once");
    assert.equal(s.drafts[0].body, "Tighten the intro and the end", "the new words at once");
    await page.until(`__m.log.answered === 1`, 5000);
    await sleep(150);
    assert.equal((await state()).drafts[0].body, "Tighten the intro and the end", "kept once read back");

    await mount({ thread: T, slow: 400, refuse: ["deliverable.note_update"], notes: [note("dnt_d1", { body: "Tighten the intro" })] });
    await page.until(`!!__q(${J(`${row} .dlv-row-actions .dlv-link`)})`);
    await page.run(`(__btn("Edit", ${J(row)}).click(), true)`);
    await page.until(`!!__q(${J(`${row} textarea`)})`);
    await type(`${row} textarea`, "Rewritten");
    s = await pressNow(`__btn("Save", ${J(row)}).click()`);
    assert.equal(s.drafts[0].body, "Rewritten");
    // Refused: the draft is as it was under it, and its edit is open again on what was written.
    await page.until(`__m.log.answered === 1 && !!__q(${J(`${row} textarea`)})`, 5000);
    assert.equal(await page.run(`__q(${J(`${row} textarea`)}).value`), "Rewritten", "nothing typed is lost");
    // Saved by a key, its Edit had the focus, and went as the field came back: the focus goes into the field, never lost.
    assert.equal(await page.run(`document.activeElement === __q(${J(`${row} textarea`)})`), true, "the focus follows into the field");
    assert.deepEqual((await state()).alert, ["Edit not saved The hub refused it"]);
    await page.run(`(__btn("Cancel", ${J(row)}).click(), true)`);
    await page.until(`__text(${J(`${row} .dlv-note-body`)}) === "Tighten the intro"`, 2000);
    await page.run(`(__btn("Edit", ${J(row)}).click(), true)`);
    await page.until(`!!__q(${J(`${row} textarea`)})`, 2000);
    assert.equal(await page.run(`__q(${J(`${row} textarea`)}).value`), "Tighten the intro", "let go of with Cancel: the draft's own words");

    // The member writing elsewhere by then keeps the focus there.
    await type(`${row} textarea`, "Rewritten again");
    await pressNow(`__btn("Save", ${J(row)}).click()`);
    await page.run(`(__q(".dlv-notes-field textarea").focus(), true)`);
    await page.until(`__m.log.answered === 2 && !!__q(${J(`${row} textarea`)})`, 5000);
    await page.run(`__frame()`);
    assert.equal(await page.run(`document.activeElement === __q(".dlv-notes-field textarea")`), true, "never taken from the field being written in");
  });

  test("a draft's edit saved by a pointer, then refused: open again on its words, the focus never pulled into it", async () => {
    const row = `.dlv-note[data-note="dnt_d1"]`;
    await mount({ thread: T, slow: 400, refuse: ["deliverable.note_update"], notes: [note("dnt_d1", { body: "Tighten the intro" })] });
    await page.until(`!!__btn("Edit", ${J(row)})`);
    await page.run(`(__btn("Edit", ${J(row)}).click(), true)`);
    await page.until(`!!__q(${J(`${row} textarea`)})`);
    await type(`${row} textarea`, "Rewritten");
    let at = null;
    for (let n = 0, was = ""; n < 60 && !at; n++) {
      const now = await page.run(`(() => { const b = __btn("Save", ${J(row)}); b.scrollIntoView({ block: "center" }); const r = b.getBoundingClientRect(), x = r.left + r.width / 2, y = r.top + r.height / 2; return { x, y, on: b.contains(document.elementFromPoint(x, y)) }; })()`);
      if (now.on && was === J(now)) at = now;
      was = J(now);
      if (!at) await sleep(50);
    }
    assert.ok(at, "Save: still, with nothing over it");
    await page.press(at.x, at.y);
    await page.until(`!__q(${J(`${row} textarea`)})`, 2000);
    await page.until(`__m.log.answered === 1 && !!__q(${J(`${row} textarea`)})`, 5000);
    await page.run(`__frame()`);
    assert.equal(await page.run(`__q(${J(`${row} textarea`)}).value`), "Rewritten", "nothing typed is lost");
    assert.deepEqual((await state()).alert, ["Edit not saved The hub refused it"]);
    assert.equal(await page.run(`document.activeElement === document.body`), true, "a finger's keyboard never comes up unasked");
  });

  test("a draft's edit refused while another's is open: that one is never touched, and the words wait for their own draft's Edit", async () => {
    const a = `.dlv-note[data-note="dnt_a"]`;
    const b = `.dlv-note[data-note="dnt_b"]`;
    await mount({ thread: T, slow: 500, refuse: ["deliverable.note_update"], notes: [note("dnt_a", { body: "First" }), note("dnt_b", { body: "Second", created_at: 2 })] });
    await page.until(`!!__btn("Edit", ${J(a)})`);
    await page.run(`(__btn("Edit", ${J(a)}).click(), true)`);
    await page.until(`!!__q(${J(`${a} textarea`)})`);
    await type(`${a} textarea`, "First, rewritten");
    await page.run(`(__btn("Save", ${J(a)}).click(), true)`);
    await page.until(`!!__btn("Edit", ${J(b)})`);
    await page.run(`(__btn("Edit", ${J(b)}).click(), true)`);
    await page.until(`!!__q(${J(`${b} textarea`)})`);
    await type(`${b} textarea`, "Second, half wri");
    await page.until(`__m.log.answered === 1 && __text(${J(`${a} .dlv-note-body`)}) === "First"`, 5000);
    await page.run(`__frame()`);
    assert.equal(await page.run(`__q(${J(`${b} textarea`)})?.value`), "Second, half wri", "the edit being written stays");
    assert.equal(await page.run(`!!__q(${J(`${a} textarea`)})`), false);
    await page.run(`(__btn("Cancel", ${J(b)}).click(), true)`);
    await page.until(`!__q(${J(`${b} textarea`)})`, 2000);
    await page.run(`(__btn("Edit", ${J(a)}).click(), true)`);
    await page.until(`!!__q(${J(`${a} textarea`)})`, 2000);
    assert.equal(await page.run(`__q(${J(`${a} textarea`)}).value`), "First, rewritten", "its refused words, on its next Edit");
  });

  test("Discard: gone at once (tray, count, marker), said; refused, back and said", async () => {
    await mount({ thread: T, slow: 500, notes: [note("dnt_d1", { body: "Drop me" })] });
    const row = `.dlv-note[data-note="dnt_d1"]`;
    await page.until(`!!__btn("Discard", ${J(row)})`);
    let s = await pressNow(`__btn("Discard", ${J(row)}).click()`);
    assert.equal(s.answered, 0);
    assert.deepEqual(s.drafts, [], "gone at once");
    assert.equal(s.tray, null);
    assert.deepEqual(s.markers, []);
    assert.deepEqual(s.said, [], "not said before it is so");
    await page.until(`__m.log.answered === 1 && __m.log.said.length === 1`, 5000);
    assert.deepEqual((await state()).said, ["Note discarded"], "said once the hub took it");

    await mount({ thread: T, slow: 400, refuse: ["deliverable.note_discard"], notes: [note("dnt_d1", { body: "Keep me" })] });
    await page.until(`!!__btn("Discard", ${J(row)})`);
    s = await pressNow(`__btn("Discard", ${J(row)}).click()`);
    assert.deepEqual(s.drafts, []);
    await page.until(`__m.log.answered === 1 && !!__q(${J(row)})`, 5000);
    s = await state();
    assert.equal(s.drafts[0]?.body, "Keep me", "back");
    assert.deepEqual(s.alert, ["Note not discarded The hub refused it"]);
    assert.deepEqual(s.said, [], "never Note discarded over a draft that is back");
    // Dismiss puts the refusal away and asks the hub nothing; from the keyboard, the focus lands in the field.
    await page.run(`(() => { const x = __q(".dlv-refused-x"); x.focus(); x.click(); return true; })()`);
    await page.until(`!__q(".dlv-refused")`, 2000);
    assert.equal(await page.run(`document.activeElement === __q(".dlv-notes-field textarea")`), true, "the focus is never lost");
    s = await state();
    assert.equal(s.answered, 1);
    assert.equal(s.drafts.length, 1, "the draft stays");
  });

  test("a refusal's callout: a tint off the rail, the sheet and the cards, words at 4.5:1, a Dismiss a finger can press, nothing past its edge", async () => {
    const LONG = "Someone else is changing this file's notes at the moment, so nothing was changed here: try it again in a minute or two.";
    for (const mode of ["ink", "paper"]) {
      await page.run(`(document.documentElement.dataset.mode = ${J(mode)}, true)`);
      for (const [name, width, height, placement, mobile] of [["desktop", 1440, 900, "fullpage", false], ["panel", 440, 900, "panel", false], ["phone", 390, 844, "mobile", true]]) {
        await page.emulate({ width, height, mobile, touch: mobile });
        for (const why of ["The hub refused it", LONG]) {
          const at = `${mode} ${name}: ${why.slice(0, 16)}`;
          await mount({ thread: T, slow: 20, placement, theme: mode === "ink" ? "dark" : "light", why, refuse: ["deliverable.note_discard", "deliverable.note_send_batch"], notes: [SENT, note("dnt_d1", { body: "Keep me" }), note("dnt_d2", { body: "And me", created_at: 2 })], edits: true });
          await page.until(`!!__btn("Discard", '.dlv-note[data-note="dnt_d1"]')`);
          await page.run(`(__btn("Discard", '.dlv-note[data-note="dnt_d1"]').click(), __q(".dlv-tray-foot .is-primary").click(), true)`);
          await page.until(`!!__q(".dlv-notes-list > .dlv-refused") && !!__q(".dlv-tray-foot > .dlv-refused")`, 5000);
          await sleep(400);
          const m = await page.run(CALLOUTS);
          for (const c of m) {
            const w = `${at} (${c.where}) ${J(c)}`;
            assert.ok(c.what >= 4.5, `what did not happen at 4.5:1: ${w}`);
            assert.ok(c.why >= 4.5, `why at 4.5:1: ${w}`);
            assert.ok(c.mark >= 3 && c.x >= 3, `the mark and Dismiss at 3:1: ${w}`);
            assert.ok(c.apart >= 12, `a tint off what it lies on: ${w}`);
            assert.deepEqual([c.border, c.shadow], ["0px", "none"], `no line, no shadow: ${w}`);
            assert.ok(c.inside, `inside its bar and the window: ${w}`);
            assert.ok(c.press[0] >= (mobile ? 44 : 28) && c.press[1] >= (mobile ? 44 : 28), `Dismiss: ${w}`);
            assert.ok(c.gap >= 8, `clear of what is over it: ${w}`);
          }
          const tray = m.find((c) => c.where === "tray");
          assert.ok(tray.sendWhole && tray.sendUnder, `Send whole, under the refusal: ${at} ${J(tray)}`);
        }
      }
    }
    await page.run(`(document.documentElement.dataset.mode = "ink", true)`);
    await page.emulate({ width: 1200, height: 900 });
  });

  test("Resolve and Reopen: the tabs, counts and token at once; a read from before never draws it back; refused, back and said", async () => {
    // The hub answers at 300ms and reads back 700ms after: a read from before the change is handed in between.
    await mount({ thread: T, slow: 300, readSlow: 700, notes: [SENT, DONE] });
    const row = `.dlv-note[data-note="dnt_sent"]`;
    await page.until(`!!__btn("Resolve", ${J(row)})`);
    let s = await pressNow(`__btn("Resolve", ${J(row)}).click()`);
    assert.equal(s.answered, 0);
    assert.ok(s.seg.includes("Open 0") && s.seg.includes("Resolved 2"), `the counts at once: ${J(s.seg)}`);
    assert.equal(await page.run(`!!__q(${J(row)})`), false, "left the Open list at once");
    // Taken, not read back yet: a read asked before the change (the host's own, overtaken) lands now. Still resolved.
    await page.until(`__m.log.answered === 1`, 5000);
    assert.equal(await page.run(`__m.reads.length`), 1, "no read since the change yet");
    await page.run(`(__m.stale(0), true)`);
    await page.run(`__frame()`);
    s = await state();
    assert.ok(s.seg.includes("Open 0") && s.seg.includes("Resolved 2"), `a stale read draws nothing back: ${J(s.seg)}`);
    // The read after it lands: the same, and what was drawn ahead lets go.
    await page.until(`__m.reads.length >= 2`, 5000);
    await page.run(`__frame()`);
    s = await state();
    assert.ok(s.seg.includes("Open 0") && s.seg.includes("Resolved 2"), `read back: ${J(s.seg)}`);

    // Reopen on the Resolved tab, refused: back to Resolved, said.
    await mount({ thread: T, slow: 400, refuse: ["deliverable.note_update"], notes: [SENT, DONE] });
    await page.until(`!!__q(".dlv-seg")`);
    await page.run(`([...__m.el.querySelectorAll(".dlv-seg [aria-checked]")].find((b) => /^Resolved/.test(b.textContent.trim())).click(), true)`);
    const done = `.dlv-note[data-note="dnt_done"]`;
    await page.until(`!!__btn("Reopen", ${J(done)})`);
    s = await pressNow(`__btn("Reopen", ${J(done)}).click()`);
    assert.ok(s.seg.includes("Open 2") && s.seg.includes("Resolved 0"), `reopened at once: ${J(s.seg)}`);
    await page.until(`__m.log.answered === 1 && [...__m.el.querySelectorAll(".dlv-seg [aria-checked]")].some((b) => b.textContent.replace(/\\s+/g, " ").trim() === "Resolved 1")`, 5000);
    assert.deepEqual((await state()).alert, ["Note not reopened The hub refused it"], "said in Notes, beside it");
    assert.equal(await page.run(`!!__q(".dlv-refusal")`), false, "once, never in the file's banner too");
  });

  test("refused once Notes is closed: the file's banner says what did not happen, and why", async () => {
    const row = `.dlv-note[data-note="dnt_d1"]`;
    await mount({ thread: T, slow: 400, refuse: ["deliverable.note_discard"], notes: [note("dnt_d1", { body: "Keep me" })] });
    await page.until(`!!__btn("Discard", ${J(row)})`);
    await page.run(`(__btn("Discard", ${J(row)}).click(), __btn("Hide notes").click(), true)`);
    await page.until(`!__q(".dlv-notes-list")`, 2000);
    await page.until(`!!__q(".dlv-refusal")`, 5000);
    assert.equal(await page.run(`__text(".dlv-refusal > span")`), "Note not discarded. The hub refused it");
    assert.deepEqual((await state()).said, []);
  });

  test("Send updates to thread: drafts in Open, the reply in its thread, a resolved note reopened, the tray folded, all at once", async () => {
    await mount({ thread: T, slow: 700, notes: [SENT, DONE, note("dnt_d1", { body: "Tighten the intro", created_at: 5 })], queued: [{ note: "dnt_done", body: "Reopening: totals moved.", reopen: true, voice: true }], edits: true });
    await page.until(`!!__q(".dlv-tray-foot .is-primary")`);
    const before = await state();
    assert.match(before.tray, /^Your edits \(rev 4 → 6\) · 1 note, 1 reply$/, J(before.tray));
    const s = await pressNow(`__q(".dlv-tray-foot .is-primary").click()`);
    assert.equal(s.answered, 0, "the hub has not answered");
    assert.equal(s.tray, null, "the tray folded at once, no Sending bar");
    assert.deepEqual(s.drafts, [], "nothing left in Ready to send");
    assert.ok(s.all.some((n) => n.id === "dnt_d1" && n.body === "Tighten the intro"), `the draft in Open at once: ${J(s.all)}`);
    assert.ok(s.seg.includes("Open 3") && s.seg.includes("Resolved 0"), `reopened at once: ${J(s.seg)}`);
    assert.equal(await page.run(`__all('.dlv-note[data-note="dnt_done"] .dlv-thread .dlv-reply').some((r) => r.textContent.includes("Reopening: totals moved."))`), true, "the reply in its thread");
    assert.equal(await page.run(`!!__q('[data-reply="waiting"]')`), false, "no longer waiting");
    await page.until(`__m.log.answered === 1`, 5000);
    const batch = (await state()).calls.find((c) => c.name === "deliverable.note_send_batch");
    assert.deepEqual(batch.args.notes, ["dnt_d1"]);
    assert.deepEqual(batch.args.replies, [{ note: "dnt_done", body: "Reopening: totals moved.", voice: true, reopen: true }]);
    assert.equal(batch.args.edits_from, "rev_4");
    await sleep(150);
    const after = await state();
    assert.equal(after.tray, null);
    assert.equal(await page.run(`__all('.dlv-note[data-note="dnt_done"] .dlv-thread .dlv-reply').length`), 1, "read back: one reply, never two");
  });

  // waves/active #63605 Minor: the tray said "1 note, 1 reply" for a Send that takes the note alone.
  test("the tray counts the replies Send takes: one on the member's own draft is listed but not counted, until its note has gone", async () => {
    await mount({ thread: T, notes: [SENT, note("dnt_d1", { body: "Tighten the intro" })], queued: [{ note: "dnt_d1", body: "Waits" }] });
    await page.until(`!!__q(".dlv-tray-foot .is-primary")`);
    assert.equal((await state()).tray, "1 note");
    await press(".dlv-tray-foot .is-primary");
    await page.until(`__m.log.answered === 1 && __text(".dlv-tray-summary") === "1 reply"`, 5000);
    assert.deepEqual((await batches()).map((b) => [b.notes, b.replies]), [[["dnt_d1"], undefined]], "the one it said");
    assert.deepEqual(await queued(), [["dnt_d1", "Waits"]], "never dropped");

    // Beside one on a sent note: that one alone is counted, and goes.
    await mount({ thread: T, notes: [SENT, note("dnt_d1", { body: "Tighten the intro" })], queued: [{ note: "dnt_d1", body: "Waits" }, { note: SENT.id, body: "Goes" }] });
    await page.until(`!!__q(".dlv-tray-foot .is-primary")`);
    assert.equal((await state()).tray, "1 note, 1 reply");
    await press(".dlv-tray-foot .is-primary");
    await page.until(`__m.log.answered === 1`, 5000);
    assert.deepEqual((await batches()).map((b) => [b.notes, b.replies]), [[["dnt_d1"], [{ note: SENT.id, body: "Goes" }]]]);
  });

  test("Send refused: every part taken back (drafts, reply, reopen, edits), said in the tray; Send again goes", async () => {
    await mount({ thread: T, slow: 400, refuse: ["deliverable.note_send_batch"], notes: [SENT, DONE, note("dnt_d1", { body: "Tighten the intro" })], queued: [{ note: "dnt_done", body: "Reopen it", reopen: true }] });
    await page.until(`!!__q(".dlv-tray-foot .is-primary")`);
    const was = await state();
    const s = await pressNow(`__q(".dlv-tray-foot .is-primary").click()`);
    assert.equal(s.tray, null);
    await page.until(`__m.log.answered === 1 && !!__q(".dlv-tray-foot")`, 5000);
    await page.run(`__frame()`);
    const back = await state();
    assert.equal(back.tray, was.tray, "the tray says what it said");
    assert.deepEqual(back.drafts, was.drafts, "the draft waits again");
    assert.deepEqual(back.seg, was.seg, "the counts as they were");
    assert.equal(await page.run(`!!__q('.dlv-note[data-note="dnt_done"]') || true`), true);
    assert.deepEqual(back.alert, ["Updates not sent The hub refused it"]);
    assert.equal(back.sending, false, "Send is live again");
    // Send again (the hub takes it now): it goes.
    await page.run(`(__m.hub.refuse.clear(), __q(".dlv-tray-foot .is-primary").click(), true)`);
    await page.until(`__m.log.answered === 2`, 5000);
    assert.equal((await state()).calls.filter((c) => c.name === "deliverable.note_send_batch").length, 2);

    // Refused, then what waited is discarded: a note written after that was never refused, and nothing says it was.
    await mount({ thread: T, slow: 60, refuse: ["deliverable.note_send_batch"], notes: [note("dnt_d1", { body: "Tighten the intro" })] });
    await page.until(`!!__q(".dlv-tray-foot .is-primary")`);
    await page.run(`(__q(".dlv-tray-foot .is-primary").click(), true)`);
    await page.until(`!!__q(".dlv-tray-foot > .dlv-refused")`, 5000);
    await page.run(`(__btn("Discard").click(), true)`);
    await page.until(`!__q(".dlv-tray-foot")`, 2000);
    await type(".dlv-notes-field textarea", "A new one");
    await page.run(`(__q(".dlv-notes-field button[type=submit]").click(), true)`);
    await page.until(`!!__q(".dlv-tray-foot")`, 2000);
    assert.deepEqual((await state()).alert, [], "the old refusal went with what it was about");
  });

  test("in flight: an edit, a discard and Send on a draft still being added wait for the hub's name for it", async () => {
    await mount({ thread: T, slow: 600 });
    await page.until(`!!__q(".dlv-notes-field textarea")`);
    // Added, then sent before note_add answered: the batch names the hub's id, never the stand-in's.
    await type(".dlv-notes-field textarea", "Sent at once");
    await page.run(`(__q(".dlv-notes-field button[type=submit]").click(), true)`);
    await page.until(`!!__q(".dlv-tray-foot .is-primary")`, 2000);
    const s = await pressNow(`__q(".dlv-tray-foot .is-primary").click()`);
    assert.equal(s.tray, null, "folded at once");
    assert.ok(s.all.some((n) => n.body === "Sent at once"), "in Open at once");
    await page.until(`__m.log.calls.some((c) => c.name === "deliverable.note_send_batch")`, 5000);
    const batch = (await state()).calls.find((c) => c.name === "deliverable.note_send_batch");
    assert.equal(batch.args.notes.length, 1);
    assert.match(batch.args.notes[0], /^dnt_/, "the hub's id");
    const add = (await state()).calls.find((c) => c.name === "deliverable.note_add");
    assert.ok(add.done, "after note_add answered");

    // Added, then discarded before it answered: note_discard goes for the hub's id once it has one; never back.
    await mount({ thread: T, slow: 500 });
    await page.until(`!!__q(".dlv-notes-field textarea")`);
    await type(".dlv-notes-field textarea", "Never mind");
    await page.run(`(__q(".dlv-notes-field button[type=submit]").click(), true)`);
    await page.until(`!!__btn("Discard")`, 2000);
    const g = await pressNow(`__btn("Discard").click()`);
    assert.deepEqual(g.drafts, [], "gone at once");
    await page.until(`__m.log.calls.some((c) => c.name === "deliverable.note_discard") && __m.log.answered === 2`, 5000);
    await sleep(100);
    const end = await state();
    assert.match(end.calls.find((c) => c.name === "deliverable.note_discard").args.note, /^dnt_/);
    assert.deepEqual(end.drafts, [], "never drawn back");

    // Added, then edited before it answered: note_update goes for the hub's id with the new words; kept once read.
    await mount({ thread: T, slow: 600 });
    await page.until(`!!__q(".dlv-notes-field textarea")`);
    await type(".dlv-notes-field textarea", "Edit me soon");
    await page.run(`(__q(".dlv-notes-field button[type=submit]").click(), true)`);
    const opt = `.dlv-note[data-note^="opt:dnt:"]`;
    await page.until(`!!__btn("Edit", ${J(opt)})`, 2000);
    await page.run(`(__btn("Edit", ${J(opt)}).click(), true)`);
    await page.until(`!!__q(${J(`${opt} textarea`)})`, 2000);
    await type(`${opt} textarea`, "Edited in flight");
    await page.run(`(__btn("Save", ${J(opt)}).click(), true)`);
    assert.equal((await state()).answered, 0, "all of it before note_add answered");
    await page.until(`__m.log.calls.some((c) => c.name === "deliverable.note_update") && __m.log.answered === 2`, 5000);
    await sleep(150);
    const edited = await state();
    const update = edited.calls.find((c) => c.name === "deliverable.note_update");
    assert.match(update.args.note, /^dnt_/, "the hub's id");
    assert.equal(update.args.body, "Edited in flight");
    assert.deepEqual(edited.drafts.map((d) => d.body), ["Edited in flight"], "one draft, the newest words");
    assert.deepEqual(edited.alert, []);
    for (const c of [...end.calls, ...edited.calls, ...(await state()).calls]) assert.doesNotMatch(J(c.args), /opt:dnt:/, `never the stand-in's id: ${c.name}`);
  });

  // Add note, Send, Reply, all before note_add answers (Review 2 P2-1): `words` in the reply's field, on the stand-in.
  const OPT = `.dlv-note[data-note^="opt:dnt:"]`;
  const REAL = `.dlv-note[data-note^="dnt_"]`;
  const named = `__q(${J(REAL)}) && !__q(${J(OPT)})`;
  const queued = () => page.run(`__t.queued()`);
  const press = (sel) => page.run(`(__q(${J(sel)}).click(), true)`);
  const replyInFlight = async (words, o = {}) => {
    await mount({ thread: T, slow: 900, ...o });
    await page.until(`!!__q(".dlv-notes-field textarea")`);
    await type(".dlv-notes-field textarea", "Just sent");
    await press(".dlv-notes-field button[type=submit]");
    await page.until(`!!__q(".dlv-tray-foot .is-primary")`, 2000);
    await press(".dlv-tray-foot .is-primary");
    await page.until(`!!__btn("Reply", ${J(OPT)})`, 2000);
    await page.run(`(__btn("Reply", ${J(OPT)}).click(), true)`);
    await page.until(`!!__q(${J(`${OPT} .dlv-reply-compose textarea`)})`, 2000);
    await type(`${OPT} .dlv-reply-compose textarea`, words);
    assert.equal((await state()).answered, 0, "all of it before note_add answered");
  };
  const noStandInSent = async () => {
    for (const c of (await state()).calls) assert.doesNotMatch(J(c.args), /opt:dnt:/, `never the stand-in's id: ${c.name}`);
  };
  const batches = async () => (await state()).calls.filter((c) => c.name === "deliverable.note_send_batch").map((c) => c.args);

  test("in flight: a reply half written as the hub names its note stays open on its words, and goes by the hub's id", async () => {
    await replyInFlight("Half a rep");
    await page.until(`${named} && !!__q(${J(`${REAL} .dlv-reply-compose textarea`)})`, 5000);
    const field = `${REAL} .dlv-reply-compose textarea`;
    assert.equal(await page.run(`__q(${J(field)}).value`), "Half a rep", "open on what was written");
    // The Send it was written under lands and is read back: still there.
    await page.until(`__m.log.answered === 2`, 5000);
    await sleep(150);
    assert.equal(await page.run(`__q(${J(field)})?.value`), "Half a rep");
    await type(field, "Half a reply, now whole");
    await press(`${REAL} .dlv-reply-compose button[type=submit]`);
    const [[id, words]] = await queued();
    assert.match(id, /^dnt_/);
    assert.equal(words, "Half a reply, now whole");
    await page.until(`!!__q(".dlv-tray-foot .is-primary")`, 2000);
    await press(".dlv-tray-foot .is-primary");
    await page.until(`__m.log.answered === 3`, 5000);
    await sleep(150);
    assert.deepEqual((await batches()).at(-1).replies, [{ note: id, body: "Half a reply, now whole" }]);
    assert.deepEqual(await queued(), [], "taken: it waits no more");
    assert.deepEqual((await state()).alert, []);
    await noStandInSent();
  });

  test("in flight: a reply already queued as the hub names its note waits on its card, can be edited, and goes by the hub's id", async () => {
    await replyInFlight("Queued early");
    await press(`${OPT} .dlv-reply-compose button[type=submit]`);
    assert.match((await queued())[0][0], /^opt:dnt:/);
    await page.until(named, 5000);
    assert.deepEqual((await queued()).map(([id, w]) => [id.slice(0, 4), w]), [["dnt_", "Queued early"]], "no stand-in left in the queue");
    await page.until(`__m.log.answered === 2`, 5000);
    await sleep(150);
    // On its card, its own to edit or remove.
    const card = `${REAL} .dlv-replies.is-queued`;
    assert.match(await page.run(`__text(${J(card)})`), /Queued early.*Edit.*Remove/);
    await page.run(`(__btn("Edit", ${J(card)}).click(), true)`);
    await page.until(`__q(${J(`${REAL} .dlv-reply-compose textarea`)})?.value === "Queued early"`, 2000);
    await type(`${REAL} .dlv-reply-compose textarea`, "Queued early, edited");
    await press(`${REAL} .dlv-reply-compose button[type=submit]`);
    await page.until(`!!__q(".dlv-tray-foot .is-primary")`, 2000);
    await press(".dlv-tray-foot .is-primary");
    await page.until(`__m.log.answered === 3`, 5000);
    await sleep(150);
    const last = (await batches()).at(-1);
    assert.match(last.replies[0].note, /^dnt_/);
    assert.equal(last.replies[0].body, "Queued early, edited");
    assert.deepEqual(await queued(), []);
    await noStandInSent();
  });

  // The hub's name reaches the row itself (`NotesOverlay` `rowKey`): what is open in it is never drawn anew.
  /** Half writes in the field at `sel`, on the stand-in, the caret after its fourth letter; keeps the row and the field. */
  const halfWritten = async (sel) => {
    await type(sel, "Half written");
    await page.run(`(() => { const f = __q(${J(sel)}); f.setSelectionRange(4, 4); window.__mine = { f, row: f.closest("li.dlv-note"), blurs: 0 }; f.addEventListener("blur", () => window.__mine.blurs++); return true; })()`);
    assert.match(await page.run(`__mine.row.dataset.note`), /^opt:dnt:/, "on the stand-in");
    assert.equal((await state()).answered, 0, "before note_add answered");
  };
  /** The row and the field kept through the naming: the same elements, by the hub's id, the focus, words and caret as left. */
  const keptThrough = async (answers) => {
    const kept = () => page.run(`(() => { const { f, row, blurs } = __mine; return { id: row.dataset.note.slice(0, 4), row: row.isConnected, field: f.isConnected && f.closest("li.dlv-note") === row, focus: document.activeElement === f, blurs, value: f.value, caret: [f.selectionStart, f.selectionEnd] }; })()`);
    const same = { id: "dnt_", row: true, field: true, focus: true, blurs: 0, value: "Half written", caret: [4, 4] };
    await page.until(named, 8000);
    await page.run(`__frame()`);
    assert.deepEqual(await kept(), same, "as the hub names it");
    // Everything on its way lands and is read back.
    await page.until(`__m.log.answered === ${answers}`, 8000);
    await sleep(150);
    assert.deepEqual(await kept(), same, "and once it is read back");
    // Typed on where the caret was, and what the field sends goes by the hub's id.
    await page.run(`(document.execCommand("insertText", false, "-"), true)`);
    assert.equal(await page.run(`__mine.f.value`), "Half- written");
    await page.run(`(__mine.f.closest("form").querySelector("button[type=submit]").click(), true)`);
  };
  const addNow = async (o) => {
    await mount({ thread: T, ...o });
    await page.until(`!!__q(".dlv-notes-field textarea")`);
    await type(".dlv-notes-field textarea", "Just added");
    await press(".dlv-notes-field button[type=submit]");
    await page.until(`!!__q(${J(OPT)})`, 2000);
  };

  test("in flight: a draft's edit half written as the hub names the draft: the same row and field, the focus and the caret", async () => {
    await addNow({ slow: 1000, notes: [SENT, note("dnt_other", { body: "Another draft" })] });
    await page.run(`(__btn("Edit", ${J(OPT)}).click(), true)`);
    await page.until(`!!__q(${J(`${OPT} .dlv-edit-compose textarea`)})`, 2000);
    await halfWritten(`${OPT} .dlv-edit-compose textarea`);
    await keptThrough(1);
    await page.until(`__m.log.answered === 2`, 5000);
    const update = (await state()).calls.find((c) => c.name === "deliverable.note_update");
    assert.match(update.args.note, /^dnt_01/);
    assert.equal(update.args.body, "Half- written");
    await noStandInSent();
  });

  test("in flight: a reply half written as the hub names its note: the same row and field, the focus and the caret", async () => {
    await replyInFlight("", { slow: 1000, notes: [SENT] });
    await halfWritten(`${OPT} .dlv-reply-compose textarea`);
    await keptThrough(2);
    const [[id, words]] = await queued();
    assert.match(id, /^dnt_01/);
    assert.equal(words, "Half- written");
    await noStandInSent();
  });

  test("in flight: a waiting Reply & reopen edited in Ready to send as the hub names its note: the same, too", async () => {
    await addNow({ slow: 2500 });
    await press(".dlv-tray-foot .is-primary");
    await page.until(`!!__btn("Resolve", ${J(OPT)})`, 2000);
    await page.run(`(__btn("Resolve", ${J(OPT)}).click(), true)`);
    const tab = (word) => page.run(`(__all(".dlv-seg [aria-checked]").find((b) => b.textContent.trim().startsWith(${J(word)})).click(), true)`);
    await tab("Resolved");
    await page.until(`!!__btn("Reply & reopen", ${J(OPT)})`, 2000);
    await page.run(`(__btn("Reply & reopen", ${J(OPT)}).click(), true)`);
    await page.until(`!!__q(${J(`${OPT} .dlv-reply-compose textarea`)})`, 2000);
    await type(`${OPT} .dlv-reply-compose textarea`, "Look again");
    await press(`${OPT} .dlv-reply-compose button[type=submit]`);
    await tab("Open");
    const card = `.dlv-ready .is-reply[data-note^="opt:dnt:"]`;
    await page.until(`!!__btn("Edit", ${J(card)})`, 2000);
    await page.run(`(__btn("Edit", ${J(card)}).click(), true)`);
    await page.until(`!!__q(${J(`${card} textarea`)})`, 2000);
    await halfWritten(`${card} textarea`);
    await keptThrough(3);
    const [[id, words]] = await queued();
    assert.match(id, /^dnt_01/);
    assert.equal(words, "Half- written");
    await noStandInSent();
  });

  test("in flight: the file closed before the hub named the note: its reply waits, Send says so, and once named it goes", async () => {
    await replyInFlight("Kept across", { slow: 1500 });
    await press(`${OPT} .dlv-reply-compose button[type=submit]`);
    // Opened again while note_add is still on its way: the note as the hub reads it, sent, under its own id.
    const real = "dnt_01ARZ3NDEKTSV4RRFFQ69G5F01";
    await mount({ thread: T, slow: 100, keepReplies: true, notes: [note(real, { body: "Just sent", batch_state: "sent", sent_at: 1 })] });
    await page.until(`!!__q(".dlv-tray-foot .is-primary")`, 2000);
    assert.match((await queued())[0][0], /^opt:dnt:/, "not named yet");
    await press(".dlv-tray-foot .is-primary");
    await page.until(`!!__q(".dlv-tray-foot .dlv-refused")`, 1000);
    assert.deepEqual((await state()).calls, [], "nothing sent by a stand-in's id");
    assert.match((await state()).alert.join(), /That note is still being saved/, "and never a Send that silently did nothing");
    // Named after its own surface is gone: the reply still follows.
    await page.until(`__t.queued()[0]?.[0] === ${J(real)}`, 5000);
    await page.until(`/Kept across/.test(__text(${J(`${REAL} .dlv-replies.is-queued`)}))`, 2000);
    await press(".dlv-tray-foot .is-primary");
    await page.until(`__m.log.answered === 1`, 5000);
    await sleep(100);
    assert.deepEqual((await batches())[0].replies, [{ note: real, body: "Kept across" }]);
    assert.deepEqual(await queued(), []);
  });

  test("in flight: the add refused, its queued reply goes with it; the Send refused, the note goes first and its reply after", async () => {
    await replyInFlight("On nothing", { refuse: ["deliverable.note_add"] });
    await press(`${OPT} .dlv-reply-compose button[type=submit]`);
    await page.until(`__m.log.answered === 1 && !__q(${J(OPT)})`, 5000);
    await sleep(100);
    assert.deepEqual(await queued(), [], "no reply left on a note that never was");
    assert.deepEqual((await state()).calls.map((c) => c.name), ["deliverable.note_add"]);

    // The note is a draft again, a reply waiting on it: a batch of both would be refused for ever.
    await replyInFlight("After the note", { slow: 900, refuse: ["deliverable.note_send_batch"] });
    await press(`${OPT} .dlv-reply-compose button[type=submit]`);
    await page.until(`__m.log.answered === 2 && !!__q(".dlv-tray-foot .dlv-refused")`, 5000);
    await page.run(`(__m.hub.refuse.clear(), true)`);
    await press(".dlv-tray-foot .is-primary");
    await page.until(`__m.log.answered === 3`, 5000);
    await sleep(150);
    let last = (await batches()).at(-1);
    assert.equal(last.notes.length, 1);
    assert.equal(last.replies, undefined, "the note alone");
    assert.deepEqual((await state()).alert, []);
    assert.deepEqual((await queued()).map(([, w]) => w), ["After the note"], "its reply still waits");
    await page.until(`!!__q(".dlv-tray-foot .is-primary")`, 2000);
    await press(".dlv-tray-foot .is-primary");
    await page.until(`__m.log.answered === 4`, 5000);
    await sleep(100);
    last = (await batches()).at(-1);
    assert.deepEqual(last.replies.map((r) => r.body), ["After the note"]);
    assert.deepEqual(await queued(), []);
    await noStandInSent();
  });

  test("a draft with a reply waiting on it, discarded: the reply goes with it, and the next Send goes", async () => {
    // Replied to as it was being sent; the Send refused, the note is a draft again, the reply still waiting on it.
    await replyInFlight("On a note let go of", { slow: 300, refuse: ["deliverable.note_send_batch"] });
    await press(`${OPT} .dlv-reply-compose button[type=submit]`);
    await page.until(`__m.log.answered === 2 && !!__q(".dlv-tray-foot .dlv-refused")`, 5000);
    const draft = `.dlv-ready ${REAL}.is-draft`;
    await page.until(`!!__btn("Discard", ${J(draft)})`, 2000);
    assert.equal((await state()).tray, "1 note", "its reply stays back, so it is not counted");
    assert.deepEqual((await queued()).map(([, w]) => w), ["On a note let go of"]);

    // The discard refused: the draft is back, and its reply with it.
    await page.run(`(__m.hub.refuse.add("deliverable.note_discard"), true)`);
    let s = await pressNow(`__btn("Discard", ${J(draft)}).click()`);
    assert.deepEqual(s.drafts, []);
    assert.equal(s.tray, null, "nothing counted while the discard is on its way");
    await page.until(`__m.log.answered === 3 && !!__q(${J(draft)})`, 5000);
    assert.equal((await state()).tray, "1 note", "the draft back");
    assert.deepEqual((await queued()).map(([, w]) => w), ["On a note let go of"]);

    await page.run(`(__m.hub.refuse.clear(), true)`);
    s = await pressNow(`__btn("Discard", ${J(draft)}).click()`);
    assert.equal(s.tray, null, "the tray goes with the draft at once");
    await page.until(`__m.log.answered === 4 && __m.log.said.includes("Note discarded")`, 5000);
    assert.deepEqual(await queued(), [], "no reply left on a note that is gone");
    assert.equal((await state()).tray, null);

    // The next note is sent: no batch is held up by the reply let go of.
    await type(".dlv-notes-field textarea", "The next one");
    await press(".dlv-notes-field button[type=submit]");
    await page.until(`__m.log.answered === 5 && !!__q(".dlv-tray-foot .is-primary")`, 5000);
    assert.match((await state()).tray, /^1 note$/);
    await press(".dlv-tray-foot .is-primary");
    await page.until(`__m.log.answered === 6`, 5000);
    await sleep(100);
    const last = (await batches()).at(-1);
    assert.equal(last.notes.length, 1);
    assert.equal(last.replies, undefined);
    s = await state();
    assert.deepEqual(s.alert, []);
    assert.deepEqual(s.drafts, []);
    assert.deepEqual(s.sent.map((n) => n.body), ["The next one"]);
    await noStandInSent();
  });

  test("Send over an edit the hub then refuses: the old words never go; the draft stays, its edit open on the new ones", async () => {
    const row = `.dlv-note[data-note="dnt_d1"]`;
    const saveThenSend = async (notes) => {
      await mount({ thread: T, slow: 500, refuse: ["deliverable.note_update"], notes });
      await page.until(`!!__btn("Edit", ${J(row)})`);
      await page.run(`(__btn("Edit", ${J(row)}).click(), true)`);
      await page.until(`!!__q(${J(`${row} textarea`)})`, 2000);
      await type(`${row} textarea`, "New words");
      await page.run(`(__btn("Save", ${J(row)}).click(), true)`);
      await page.until(`!__q(${J(`${row} textarea`)})`, 2000);
      const s = await pressNow(`__q(".dlv-tray-foot .is-primary").click()`);
      assert.equal(s.answered, 0, "Send pressed before the edit was answered");
      assert.deepEqual(s.drafts, [], "drawn as sent at once");
    };
    const stays = async (s) => {
      assert.deepEqual(s.drafts.map((x) => x.id), ["dnt_d1"], "back in Ready to send");
      assert.equal(await page.run(`__q(${J(`${row} textarea`)})?.value`), "New words", "its edit open on the words written");
      assert.deepEqual(s.alert, ["Edit not saved The hub refused it"]);
    };
    // Another draft waits too: that one goes.
    await saveThenSend([note("dnt_d1", { body: "Old words" }), note("dnt_d2", { body: "The other", created_at: 2 })]);
    await page.until(`__m.log.answered === 2`, 5000);
    await sleep(150);
    let s = await state();
    assert.deepEqual((await batches()).map((b) => b.notes), [["dnt_d2"]]);
    await stays(s);

    // Nothing else to send: no batch at all, and the tray is back for it.
    await saveThenSend([note("dnt_d1", { body: "Old words" })]);
    await page.until(`__m.log.answered === 1 && !!__q(${J(`${row} textarea`)})`, 5000);
    await sleep(700);
    s = await state();
    assert.deepEqual(s.calls.map((c) => c.name), ["deliverable.note_update"], "no batch");
    await stays(s);
    assert.match(s.tray ?? "", /1 note/);

    // Saved again, taken this time, then sent: the new words go.
    await page.run(`(__m.hub.refuse.clear(), __btn("Save", ${J(row)}).click(), true)`);
    await page.until(`!!__q(".dlv-tray-foot .is-primary") && !__q(${J(`${row} textarea`)})`, 2000);
    await press(".dlv-tray-foot .is-primary");
    await page.until(`__m.log.answered === 3`, 5000);
    assert.deepEqual((await batches()).map((b) => b.notes), [["dnt_d1"]]);
    assert.equal(await page.run(`__m.hub.notes[0].body`), "New words");
  });

  test("a hub that took a draft but named none: an edit, a discard and Send on it in flight never send its stand-in id, and say so", async () => {
    const UNNAMED = "That note is still being saved. Try again in a moment.";
    const opt = `.dlv-note[data-note^="opt:dnt:"]`;
    const noStandIn = async () => {
      for (const c of (await state()).calls) assert.doesNotMatch(J(c.args), /opt:dnt:/, `never the stand-in's id: ${c.name}`);
    };
    const addOne = async (words) => {
      await mount({ thread: T, slow: 700, readSlow: 4000, unnamed: true });
      await page.until(`!!__q(".dlv-notes-field textarea")`);
      await type(".dlv-notes-field textarea", words);
      await page.run(`(__q(".dlv-notes-field button[type=submit]").click(), true)`);
      await page.until(`!!__btn("Edit", ${J(opt)})`, 2000);
    };

    // Edit: nothing sent for it; said; its edit open again on the words written.
    await addOne("Unnamed, edited");
    await page.run(`(__btn("Edit", ${J(opt)}).click(), true)`);
    await page.until(`!!__q(${J(`${opt} textarea`)})`, 2000);
    await type(`${opt} textarea`, "Unnamed, rewritten");
    await page.run(`(__btn("Save", ${J(opt)}).click(), true)`);
    await page.until(`__m.log.answered === 1 && !!__q(${J(`${opt} textarea`)})`, 5000);
    let s = await state();
    assert.deepEqual(s.calls.map((c) => c.name), ["deliverable.note_add"], "no note_update by a stand-in id");
    assert.deepEqual(s.alert, [`Edit not saved ${UNNAMED}`]);
    assert.equal(await page.run(`__q(${J(`${opt} textarea`)}).value`), "Unnamed, rewritten", "nothing typed is lost");
    await noStandIn();

    // Discard: back, said; no note_discard.
    await addOne("Unnamed, discarded");
    s = await pressNow(`__btn("Discard", ${J(opt)}).click()`);
    assert.deepEqual(s.drafts, [], "gone at once");
    await page.until(`__m.log.answered === 1 && !!__q(${J(opt)})`, 5000);
    s = await state();
    assert.deepEqual(s.calls.map((c) => c.name), ["deliverable.note_add"]);
    assert.equal(s.drafts[0]?.body, "Unnamed, discarded", "back");
    assert.deepEqual(s.alert, [`Note not discarded ${UNNAMED}`]);
    assert.deepEqual(s.said, []);
    await noStandIn();

    // Send, with nothing else waiting: no batch, said in the tray, the draft back in Ready to send.
    await addOne("Unnamed, sent");
    await page.until(`!!__q(".dlv-tray-foot .is-primary")`, 2000);
    s = await pressNow(`__q(".dlv-tray-foot .is-primary").click()`);
    assert.equal(s.tray, null, "folded at once");
    await page.until(`__m.log.answered === 1 && !!__q(".dlv-tray-foot .dlv-refused")`, 5000);
    s = await state();
    assert.deepEqual(s.calls.map((c) => c.name), ["deliverable.note_add"], "no batch by a stand-in id");
    assert.deepEqual(s.drafts.map((d) => d.body), ["Unnamed, sent"], "back in Ready to send");
    assert.ok(s.alert.some((a) => a.includes(UNNAMED)), `said: ${J(s.alert)}`);
    await noStandIn();

    // Send, with a draft the hub knows waiting too: that one goes, the unnamed one stays, and why is said.
    await mount({ thread: T, slow: 700, readSlow: 4000, unnamed: true, notes: [note("dnt_known", { body: "Known to the hub" })] });
    await page.until(`!!__q(".dlv-notes-field textarea")`);
    await type(".dlv-notes-field textarea", "Unnamed, left behind");
    await page.run(`(__q(".dlv-notes-field button[type=submit]").click(), true)`);
    await page.until(`!!__q(${J(opt)}) && !!__q(".dlv-tray-foot .is-primary")`, 2000);
    await page.run(`(__q(".dlv-tray-foot .is-primary").click(), true)`);
    await page.until(`__m.log.answered === 2 && !!__q(".dlv-tray-foot")`, 5000);
    s = await state();
    assert.deepEqual(s.calls.filter((c) => c.name === "deliverable.note_send_batch").map((c) => c.args.notes), [["dnt_known"]], "one batch, the known draft alone");
    assert.deepEqual(s.drafts.map((d) => d.body), ["Unnamed, left behind"], "the other waits in Ready to send");
    assert.ok(s.alert.some((a) => a.includes("Not every draft was sent.") && a.includes(UNNAMED)), `said: ${J(s.alert)}`);
    await noStandIn();
  });
});

// ------------------------------------------------------------------------------------- the real app, real hub

/**
 * In the page: the hub's answers to a note's commands held back `slow` ms (`__noteGate`), and a command named in
 * `refuse` sent so that the hub itself refuses it, in its own words: a discard for a note already sent (as when the
 * draft went from another device), anything else for a note or a file it has not. Everything else goes as it is. Every
 * note command is kept in `log` as it was sent (its name, its args, and the hub's refusal, if it refused).
 */
const GATE = `(() => {
  const p = __pill.the();
  if (p.__noteGate) return true;
  const send = p.send.bind(p);
  window.__noteGate = { slow: 0, refuse: [], log: [] };
  const NONE = "dnt_00000000000000000000000000";
  const sentNote = () => document.querySelector('.dlv-note:not(.is-draft)[data-note^="dnt_"]')?.dataset.note ?? NONE;
  p.__noteGate = true;
  p.send = (name, args, opts) => {
    const g = window.__noteGate;
    if (!/^deliverable\\.note_/.test(name)) return send(name, args, opts);
    const kept = { name, args: JSON.parse(JSON.stringify(args ?? null)), done: false, error: null };
    g.log.push(kept);
    const said = (r) => (r?.answer?.then?.(() => void (kept.done = true), (e) => void ((kept.done = true), (kept.error = String(e?.message ?? e)))), r);
    if (!g.slow && !g.refuse.includes(name)) return said(send(name, args, opts));
    const bad = g.refuse.includes(name) ? { ...args, ...(/discard$/.test(name) ? { note: sentNote() } : args.note ? { note: NONE } : args.notes ? { notes: [NONE] } : { deliverable: "del_00000000000000000000000000" }) } : args;
    const answer = new Promise((r) => setTimeout(r, g.slow)).then(() => send(name, bad, opts).answer);
    return said({ answer });
  };
  return true;
})()`;

const TABLE_THREAD = "Budget by region";
const SURFACE = "section.dlv:not([data-placement=inline])";
const TABLE_WORDS = "Budget by region, as of this morning:\n\n| Region | Budget | Spent |\n| :--- | ---: | ---: |\n| Gulf | 42,000 | 31,200 |\n| Levant | 23,000 | 14,980 |";

const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false },
  { name: "tablet", width: 834, height: 1194, touch: true },
  { name: "phone", width: 390, height: 844, touch: true },
];

describe("Wave E2 in the real app, on the demo hub", { skip: (!process.env.CHROME && "CHROME is not set") || (!existsSync(HUB) && "needs target/release/pill-hub") }, () => {
  if (SHOTS) mkdirSync(SHOTS, { recursive: true });
  for (const d of DEVICES) {
    test(`${d.name} ${d.width}×${d.height}${d.touch ? " (a finger)" : ""}: Home's table preview cleaned; Notes drawn at once; a refusal taken back`, { timeout: 420_000 }, async (t) => {
      const { openApp, PHONE_MAX } = await import("./browser.mjs");
      const { seedShowcase } = await import("../demo/deliverables-showcase.mjs");
      const { cmd, rows } = await import("./deliverables-seed.mjs");
      const app = await openApp({ width: d.width, height: d.height, hover: !d.touch, scale: 1, signal: t.signal });
      const shot = async (name) => {
        if (!SHOTS) return;
        await sleep(350);
        const g = await app.send("Page.captureScreenshot", { format: "png" });
        writeFileSync(join(SHOTS, name), Buffer.from(g.data, "base64"));
      };
      try {
        await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 0, mobile: d.width <= PHONE_MAX });
        if (d.touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        // A Home thread whose last words end in a table, its separator row cut short.
        const made = await app.run(`__pill.the().send("thread.create", { project: null, title: ${J(TABLE_THREAD)}, harness: "claude-code" }).answer`);
        const home = made.output.row.id;
        const said = await fetch(`http://127.0.0.1:${app.port}/__demo/say`, { method: "POST", body: J({ thread: home, entries: [{ kind: "text", text: TABLE_WORDS }] }) }).then((r) => r.json());
        assert.equal(said.ok, true, J(said));
        const w = await seedShowcase(app.hub);
        const x = w.files.md ?? w.files.markdown ?? Object.values(w.files).find((f) => /\.md$/i.test(f.name ?? "")) ?? w.files.xlsx;
        cmd(app.hub, "deliverable.note_add", { deliverable: x.deliverable, revision: x.head, selector: { kind: "whole" }, body: "Check the Levant spend against the October actuals.", send: true }, w.thread);
        for (const mode of ["ink", "paper"]) {
          const tone = mode === "ink" ? "dark" : "light";
          const tag = `${d.name}-${d.width}x${d.height}${d.touch ? "-coarse" : ""}-${tone}`;
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
          await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === '${mode}' && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp`, 30_000);

          // Home: the row's preview, cleaned.
          await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`).catch(() => {});
          const row = `[data-row-id=${J(home)}]`;
          await app.until(`!!document.querySelector(${J(row)})`, 30_000).catch(() => {});
          // The hub's own last line holds the table's pipes; the row shows its words alone.
          const raw = String(rows(app.hub, "thread").find((t) => t.id === home)?.last_line ?? "");
          const line = await app.run(`document.querySelector(${J(`${row} .ht-line`)})?.textContent ?? null`);
          console.log(`  ${tag}: last_line ${J(raw)} -> ${J(line)}`);
          // Home's own list (App.tsx `HomeThreads`) is drawn beside the sidebar; a phone's Home is the Dock's, with no line.
          if (raw.includes("|") && d.width > PHONE_MAX) assert.ok(line && /Levant/.test(line), `the row's words shown: ${J(line)}`);
          if (line !== null) assert.doesNotMatch(line, /\||-{3}/, `no pipes or separator dashes in Home's preview: ${J(line)}`);
          if (line !== null) await app.run(`(document.querySelector(${J(row)}).scrollIntoView({ block: "center" }), true)`);
          await shot(`${tag}-01-home-table-preview.png`);

          // The deliverable, Expanded, its Notes open; the hub's answers held back.
          await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(x.deliverable)} } })`);
          try {
            await app.until(`!!document.querySelector(${J(`${SURFACE} .dlv-notes-btn`)})`, 40_000);
            if (!(await app.run(`document.querySelector(${J(SURFACE)})?.dataset.notes === "open"`))) await app.run(`(document.querySelector(${J(`${SURFACE} .dlv-notes-btn`)}).click(), true)`);
            await app.until(`!!document.querySelector(${J(`${SURFACE} .dlv-notes-field textarea`)})`, 20_000);
          } catch (e) {
            if (SHOTS) {
              const g = await app.send("Page.captureScreenshot", { format: "png" });
              writeFileSync(join(SHOTS, `${tag}-debug-open.png`), Buffer.from(g.data, "base64"));
            }
            const at = await app.run(`({ hash: location.hash, dlv: [...document.querySelectorAll("section.dlv")].map((s) => [s.dataset.placement, s.dataset.notes]), btn: !!document.querySelector(".dlv-notes-btn") })`);
            throw new Error(`${e.message}\n${J(at)}`);
          }
          await app.run(GATE);
          await app.run(`(window.__noteGate.slow = 1500, window.__noteGate.refuse = [], true)`);
          const field = `${SURFACE} .dlv-notes-field textarea`;
          const words = `Tighten the intro (${tone})`;
          await app.run(`(() => { const f = document.querySelector(${J(field)}); f.focus(); f.value = ${J(words)}; f.dispatchEvent(new InputEvent("input", { bubbles: true })); return true; })()`);
          const drawn = await app.run(`(async () => {
            document.querySelector(${J(`${SURFACE} .dlv-notes-field button[type=submit]`)}).click();
            await new Promise((r) => requestAnimationFrame(() => setTimeout(r, 0)));
            const li = [...document.querySelectorAll(".dlv-ready .dlv-note.is-draft")].find((x) => x.textContent.includes(${J(words)}));
            return { id: li?.dataset.note ?? null, field: document.querySelector(${J(field)}).value, tray: document.querySelector(".dlv-tray-summary")?.textContent.trim() ?? null };
          })()`);
          assert.match(drawn.id ?? "", /^opt:dnt:/, `drawn at once, before the hub answered: ${J(drawn)}`);
          assert.equal(drawn.field, "", "the field empty at once");
          assert.ok(drawn.tray, "the tray at once");
          await shot(`${tag}-02-notes-draft-at-once.png`);
          await app.until(`[...document.querySelectorAll(".dlv-ready .dlv-note.is-draft")].some((x) => x.dataset.note.startsWith("dnt_") && x.textContent.includes(${J(words)}))`, 15_000);

          // Send: in Open at once, the tray folded.
          const sent = await app.run(`(async () => {
            document.querySelector(".dlv-tray-foot .is-primary").click();
            await new Promise((r) => requestAnimationFrame(() => setTimeout(r, 0)));
            return { tray: !!document.querySelector(".dlv-tray-foot"), drafts: document.querySelectorAll(".dlv-ready .dlv-note.is-draft").length, open: [...document.querySelectorAll(".dlv-note")].some((x) => !x.classList.contains("is-draft") && x.textContent.includes(${J(words)})) };
          })()`);
          assert.deepEqual(sent, { tray: false, drafts: 0, open: true }, "sent at once");
          await shot(`${tag}-03-notes-sent-at-once.png`);
          await sleep(2200);

          // A refusal: a draft discarded that the hub has not; back, and said.
          await app.run(`(window.__noteGate.slow = 300, true)`);
          const keep = `Keep the totals note (${tone})`;
          await app.until(`!!document.querySelector(${J(field)})`, 10_000);
          await app.run(`(() => { const f = document.querySelector(${J(field)}); f.focus(); f.value = ${J(keep)}; f.dispatchEvent(new InputEvent("input", { bubbles: true })); return true; })()`);
          await app.until(`!document.querySelector(${J(`${SURFACE} .dlv-notes-field button[type=submit]`)}).disabled`, 5_000);
          await app.run(`(document.querySelector(${J(`${SURFACE} .dlv-notes-field button[type=submit]`)}).click(), true)`);
          await app.until(`[...document.querySelectorAll(".dlv-ready .dlv-note.is-draft")].some((x) => x.dataset.note.startsWith("dnt_") && x.textContent.includes(${J(keep)}))`, 15_000).catch(async (e) => {
            const at = await app.run(`({ field: document.querySelector(${J(field)})?.value ?? null, drafts: [...document.querySelectorAll(".dlv-ready .dlv-note.is-draft")].map((x) => [x.dataset.note, x.textContent.slice(0, 60)]), alerts: [...document.querySelectorAll("[role=alert]")].map((a) => a.textContent.trim()).filter(Boolean), gate: window.__noteGate })`);
            if (SHOTS) writeFileSync(join(SHOTS, `${tag}-debug-keep.png`), Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
            throw new Error(`${e.message}\n${J(at)}`);
          });
          await app.run(`(window.__noteGate.refuse = ["deliverable.note_discard"], true)`);
          await app.run(`([...document.querySelectorAll(".dlv-ready .dlv-note.is-draft")].find((x) => x.textContent.includes(${J(keep)})).querySelector(".dlv-row-actions .dlv-link:last-child").click(), true)`);
          const callout = (where) => `(() => { const c = document.querySelector(${J(`${SURFACE} `)} + ${J(where)}); if (!c) return null; const t = (s) => c.querySelector(s)?.textContent.trim() ?? null; const x = c.querySelector(".dlv-refused-x").getBoundingClientRect(); return { what: t(".dlv-refused-what"), why: t(".dlv-error"), x: [Math.round(x.width), Math.round(x.height)] }; })()`;
          const IN_NOTES = ".dlv-notes-list > .dlv-refused";
          const IN_TRAY = ".dlv-tray-foot > .dlv-refused";
          const toasts = `[...document.querySelectorAll(".u-toasts > *")].map((t) => t.textContent.trim())`;
          const kept = `[...document.querySelectorAll(".dlv-ready .dlv-note.is-draft")].find((x) => x.textContent.includes(${J(keep)}))`;
          const refusedAs = async (where, what, why) => {
            await app.until(`!!document.querySelector(${J(`${SURFACE} ${where}`)})`, 15_000);
            const c = await app.run(callout(where));
            assert.deepEqual([c.what, c.why], [what, why], `the hub's refusal in plain words: ${J(c)}`);
            assert.ok(c.x.every((n) => n >= (d.touch ? 44 : 28)), `Dismiss: ${J(c)}`);
          };
          await refusedAs(IN_NOTES, "Note not discarded", "Already sent. Resolve it instead.");
          await app.until(`!!${kept}`, 15_000);
          assert.ok(!(await app.run(toasts)).some((t) => /Note discarded/.test(t)), "never Note discarded over a draft that is back");
          await app.run(`(${kept}.scrollIntoView({ block: "nearest" }), true)`);
          await shot(`${tag}-04-notes-refusal-rolled-back.png`);

          // A draft's edit refused: its edit open again on the words written.
          const rewritten = `${keep}, and say which month they are for`;
          const editField = `${SURFACE} .dlv-edit-compose textarea`;
          await app.run(`(window.__noteGate.refuse = ["deliverable.note_update"], ${kept}.querySelector(".dlv-row-actions .dlv-link").click(), true)`);
          await app.until(`!!document.querySelector(${J(editField)})`, 5_000);
          await app.run(`(() => { const f = document.querySelector(${J(editField)}); f.focus(); f.value = ${J(rewritten)}; f.dispatchEvent(new InputEvent("input", { bubbles: true })); return true; })()`);
          await app.run(`([...document.querySelectorAll(${J(`${SURFACE} .dlv-edit-compose .dlv-btn`)})].at(-1).click(), true)`);
          await app.until(`!document.querySelector(${J(editField)})`, 2_000);
          await app.until(`document.querySelector(${J(editField)})?.value === ${J(rewritten)}`, 15_000);
          await refusedAs(IN_NOTES, "Edit not saved", "That note is no longer there.");
          // In view whole, its Save too, on a phone's half sheet as well: nothing here scrolls it.
          await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
          const seen = await app.run(`(() => { const l = document.querySelector(${J(`${SURFACE} .dlv-notes-scroll`)}).getBoundingClientRect(); const b = [...document.querySelectorAll(${J(`${SURFACE} .dlv-edit-compose .dlv-btn`)})].at(-1).getBoundingClientRect(); return [Math.round(b.top - l.top), Math.round(l.bottom - b.bottom)]; })()`);
          assert.ok(seen.every((n) => n >= -1), `Save in view once the edit is back: ${J(seen)}`);
          await shot(`${tag}-05-notes-edit-refused-reopened.png`);
          await app.run(`([...document.querySelectorAll(${J(`${SURFACE} .dlv-edit-compose .dlv-link`)})].find((b) => b.textContent.trim() === "Cancel").click(), document.querySelector(${J(`${SURFACE} ${IN_NOTES} .dlv-refused-x`)}).click(), true)`);
          await app.until(`!document.querySelector(${J(`${SURFACE} ${IN_NOTES}`)})`, 2_000);

          // Send refused: the tray back as it was, why over its line.
          await app.run(`(window.__noteGate.refuse = ["deliverable.note_send_batch"], document.querySelector(".dlv-tray-foot .is-primary").click(), true)`);
          await refusedAs(IN_TRAY, "Updates not sent", "That note is no longer there.");
          await app.until(`!!${kept}`, 5_000);
          await shot(`${tag}-06-tray-send-refused.png`);
          await app.run(`(document.querySelector(${J(`${SURFACE} ${IN_TRAY} .dlv-refused-x`)}).click(), true)`);
          await app.until(`!document.querySelector(${J(`${SURFACE} ${IN_TRAY}`)})`, 2_000);
          // Resolve refused: back in Open, said in Notes as the others are; the file itself never moves.
          await app.run(`(window.__noteGate.refuse = ["deliverable.note_update"], [...document.querySelectorAll(${J(`${SURFACE} .dlv-note:not(.is-draft) .dlv-note-acts .dlv-link`)})].find((b) => b.textContent.trim() === "Resolve").click(), true)`);
          await refusedAs(IN_NOTES, "Note not resolved", "That note is no longer there.");
          assert.equal(await app.run(`!!document.querySelector(${J(`${SURFACE} .dlv-refusal`)})`), false);
          await shot(`${tag}-07-notes-resolve-refused.png`);
          await app.run(`(document.querySelector(${J(`${SURFACE} ${IN_NOTES} .dlv-refused-x`)}).click(), true)`);
          // Tidy for the next tone: the draft goes for real, and only then is it said.
          await app.run(`(window.__noteGate.refuse = [], window.__noteGate.slow = 0, [...document.querySelectorAll(".dlv-ready .dlv-note.is-draft")].find((x) => x.textContent.includes(${J(keep)})).querySelector(".dlv-row-actions .dlv-link:last-child").click(), true)`);
          await app.until(`${toasts}.some((t) => /Note discarded/.test(t))`, 5_000);
          await sleep(600);
        }
      } finally {
        await app.close();
      }
    });
  }

  test("desktop 1440×900: Edit, Discard and Send updates on drafts whose note_add is still in flight reach the real hub by its own ids", { timeout: 300_000 }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const { seedShowcase } = await import("../demo/deliverables-showcase.mjs");
    const { rows } = await import("./deliverables-seed.mjs");
    const app = await openApp({ width: 1440, height: 900, hover: true, scale: 1, signal: t.signal });
    try {
      const w = await seedShowcase(app.hub);
      const x = w.files.md ?? w.files.markdown ?? Object.values(w.files).find((f) => /\.md$/i.test(f.name ?? "")) ?? w.files.xlsx;
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=ink` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp`, 30_000);
      await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(x.deliverable)} } })`);
      await app.until(`!!document.querySelector(${J(`${SURFACE} .dlv-notes-btn`)})`, 40_000);
      if (!(await app.run(`document.querySelector(${J(SURFACE)})?.dataset.notes === "open"`))) await app.run(`(document.querySelector(${J(`${SURFACE} .dlv-notes-btn`)}).click(), true)`);
      const field = `${SURFACE} .dlv-notes-field textarea`;
      const submit = `${SURFACE} .dlv-notes-field button[type=submit]`;
      await app.until(`!!document.querySelector(${J(field)})`, 20_000);
      await app.run(GATE);
      // Every note command held back 1.5s: each press below is made while its draft's note_add is still on its way.
      await app.run(`(window.__noteGate.slow = 1500, window.__noteGate.refuse = [], window.__noteGate.log = [], true)`);
      const draft = (words) => `[...document.querySelectorAll(${J(`${SURFACE} .dlv-ready .dlv-note.is-draft`)})].find((x) => x.textContent.includes(${J(words)}))`;
      const mine = () => rows(app.hub, "deliverable_note").filter((n) => n.deliverable === x.deliverable && n.author?.kind === "member");
      const untilHub = async (what, ok, ms = 20_000) => {
        const end = Date.now() + ms;
        for (;;) {
          const notes = mine();
          if (ok(notes)) return notes;
          if (Date.now() > end) throw new Error(`${what}: ${J(notes.map((n) => [n.id, n.body, n.batch_state]))} ${J(await app.run("window.__noteGate.log"))}`);
          await sleep(250);
        }
      };
      const add = async (words) => {
        await app.until(`!!document.querySelector(${J(field)})`, 5_000);
        await app.run(`(() => { const f = document.querySelector(${J(field)}); f.focus(); f.value = ${J(words)}; f.dispatchEvent(new InputEvent("input", { bubbles: true })); return true; })()`);
        await app.until(`!document.querySelector(${J(submit)}).disabled`, 5_000);
        await app.run(`(document.querySelector(${J(submit)}).click(), true)`);
        await app.until(`!!${draft(words)}`, 2_000);
        assert.match(await app.run(`${draft(words)}.dataset.note`), /^opt:dnt:/, `drawn before the hub answered: ${words}`);
      };
      const addsAnswered = `window.__noteGate.log.filter((c) => c.name === "deliverable.note_add" && c.done).length`;

      // Edit while note_add is in flight: the hub keeps the new words, on the draft's own id.
      const A = "In flight, then edited";
      const A2 = "In flight, edited before the hub named it";
      await add(A);
      await app.run(`(${draft(A)}.querySelector(".dlv-row-actions .dlv-link").click(), true)`);
      const editField = `${SURFACE} .dlv-edit-compose textarea`;
      await app.until(`!!document.querySelector(${J(editField)})`, 2_000);
      await app.run(`(() => { const f = document.querySelector(${J(editField)}); f.focus(); f.value = ${J(A2)}; f.dispatchEvent(new InputEvent("input", { bubbles: true })); return true; })()`);
      await app.run(`([...document.querySelectorAll(${J(`${SURFACE} .dlv-edit-compose .dlv-btn`)})].at(-1).click(), true)`);
      assert.equal(await app.run(addsAnswered), 0, "edited before note_add answered");
      await untilHub("the edit landed", (notes) => notes.some((n) => n.body === A2 && n.batch_state === "draft") && !notes.some((n) => n.body === A));

      // Discard while note_add is in flight: the hub has it no more, and it is never drawn back.
      const B = "In flight, then discarded";
      await add(B);
      await app.run(`(${draft(B)}.querySelector(".dlv-row-actions .dlv-link:last-child").click(), true)`);
      assert.equal(await app.run(`!!${draft(B)}`), false, "gone at once");
      assert.equal(await app.run(addsAnswered), 1, "discarded before its note_add answered");
      await app.until(`window.__noteGate.log.some((c) => c.name === "deliverable.note_discard" && c.done)`, 20_000);
      await untilHub("the discard landed", (notes) => notes.some((n) => n.body === B) === false);
      assert.equal(await app.run(`!!${draft(B)}`), false, "never drawn back");

      // Send updates while note_add is in flight: every draft goes, by the hub's ids.
      const C = "In flight, then sent";
      await add(C);
      await app.run(`(document.querySelector(${J(`${SURFACE} .dlv-tray-foot .is-primary`)}).click(), true)`);
      assert.equal(await app.run(addsAnswered), 2, "sent before its note_add answered");
      await untilHub("the batch landed", (notes) => [A2, C].every((b) => notes.some((n) => n.body === b && n.batch_state === "sent")));
      await app.until(`window.__noteGate.log.every((c) => c.done)`, 20_000);

      const log = await app.run("window.__noteGate.log");
      assert.deepEqual(log.map((c) => c.name).sort(), ["deliverable.note_add", "deliverable.note_add", "deliverable.note_add", "deliverable.note_discard", "deliverable.note_send_batch", "deliverable.note_update"].sort(), J(log));
      for (const c of log) {
        assert.doesNotMatch(J(c.args), /opt:dnt:/, `never a stand-in id sent to the hub: ${J(c)}`);
        assert.equal(c.error, null, `none refused: ${J(c)}`);
      }
      const batch = log.find((c) => c.name === "deliverable.note_send_batch");
      assert.equal(batch.args.notes.length, 2, J(batch));
      for (const id of batch.args.notes) assert.match(id, /^dnt_/);
      assert.deepEqual(await app.run(`[...document.querySelectorAll(${J(`${SURFACE} [role=alert]`)})].map((a) => a.textContent.trim()).filter(Boolean)`), [], "nothing refused, nothing said");
      await app.until(`document.querySelectorAll(${J(`${SURFACE} .dlv-ready .dlv-note.is-draft`)}).length === 0`, 15_000);
      assert.equal(await app.run(`[...document.querySelectorAll(${J(`${SURFACE} .dlv-note[data-note]`)})].filter((x) => x.dataset.note.startsWith("opt:")).length`), 0, "every draft named");
    } finally {
      await app.close();
    }
  });
});
