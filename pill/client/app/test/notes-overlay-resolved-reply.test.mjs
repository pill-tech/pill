// A `Reply & reopen` that waits on a resolved note, while Notes shows Open (waves/active #55159): it stands in "Ready to
// send" with its own Edit and Remove, never an empty heading over nothing.
//
// 1. NotesOverlay rendered on the server through the app's own Vite and Solid: which replies are listed, and what an
//    empty list says.
// 2. The Deliverable Surface built as the app builds it, over a stand-in hub, driven by Playwright in Chrome
//    (playwright-launch.mjs: a missing browser fails, never skips): the tray's press, Edit and its field kept as the
//    notes are read again, Cancel, Escape, Remove and Send updates to thread; at a desktop's, an iPad's and a phone's size.
//    A reply on an open note and a draft's edit keep their field the same way, and a reply on a note that is gone is
//    never counted nor sent. A resolved card's times move on by the clock.
//
//   CHROME=… node --test test/notes-overlay-resolved-reply.test.mjs

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { dirname, extname, join, resolve, sep } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { launchBrowser } from "./playwright-launch.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";

const J = JSON.stringify;
const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src");

const T = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV";
const ME = { kind: "member", member: "mem_1" };
const AGENT = { kind: "thread", thread: T };
const note = (id, over = {}) => ({ id, deliverable: "del_v", revision: "rev_6", selector: { kind: "whole" }, body: "b", author: AGENT, batch_state: "sent", sent_at: 1, status: "open", remap_state: "exact", created_at: 1, updated_at: 1, rev: 1, created_rev: 1, ...over });
const OPEN = note("dnt_open", { body: "Check this against the ledger." });
const DONE = note("dnt_done", { body: "Round the totals.", status: "resolved", resolved_at: 3, resolved_by: AGENT, created_at: 2 });
const DRAFT = note("dnt_draft", { body: "Tighten the wording.", author: ME, batch_state: "draft", sent_at: undefined, created_at: 3 });
const WORDS = "Totals moved, look again.";

const dirs = [];
const temp = (at, name) => {
  const dir = mkdtempSync(join(at, name));
  dirs.push(dir);
  return dir;
};
after(() => {
  for (const dir of dirs) if (existsSync(dir)) rmSync(dir, { recursive: true, force: true });
});

/** The app's own Vite and Solid, over an entry written to `root`. */
async function bundle(root, over) {
  const { build } = await import("vite");
  const solid = (await import("@solidjs/vite-plugin")).default;
  await build({ configFile: false, root, logLevel: "warn", plugins: [solid()], define: { __PILL_APP_VERSION__: J("") }, resolve: { alias: SYNC_ALIAS }, ...over });
}

// ------------------------------------------------------------------------------------- 1. what is listed
describe("which waiting replies Ready to send lists, rendered", () => {
  let mod;
  before(async () => {
    const src = temp(here, ".nrr-ssr-src-");
    const out = temp(join(APP, "node_modules"), ".nrr-ssr-");
    writeFileSync(join(src, "sync-stub.ts"), "export function read() { return Promise.reject(new Error('no hub in a server render')); }\n");
    writeFileSync(
      join(src, "entry.tsx"),
      `import { renderToString } from "@solidjs/web";
import { NotesOverlay } from ${J(resolve(SRC, "deliverables/notes/NotesOverlay.tsx"))};
export const overlay = (props: any) =>
  renderToString(() => <NotesOverlay notes={[]} openCount={0} resolvedCount={0} numbers={new Map()} filter="open" onFilter={() => {}} selectedNoteId={null} onSelect={() => {}} onReply={() => {}} {...props} />, { manifest: {} as any });
`,
    );
    await bundle(src, {
      resolve: { alias: [{ find: /^\.\.\/\.\.\/sync$/, replacement: join(src, "sync-stub.ts") }, ...SYNC_ALIAS] },
      ssr: { noExternal: [/^@ui-sdk\//] },
      build: { ssr: join(src, "entry.tsx"), outDir: out, emptyOutDir: true, target: "node22", sourcemap: false },
    });
    writeFileSync(join(out, "package.json"), '{"type":"module"}\n');
    const entry = ["entry.mjs", "entry.js"].map((f) => join(out, f)).find((f) => existsSync(f));
    assert.ok(entry, "the server bundle was written");
    mod = await import(pathToFileURL(entry).href);
  });

  /** What the rail says: its headings, its cards (note id and classes), its empty line, and its words. */
  const shown = (props) => {
    const html = mod.overlay(props).replace(/<!--[\s\S]*?-->/g, "");
    const cards = [...html.matchAll(/<li\b[^>]*>/g)].map(([tag]) => ({ id: tag.match(/data-note="([^"]*)"/)?.[1], cls: (tag.match(/class="([^"]*)"/)?.[1] ?? "").trim().split(/\s+/) })).filter((c) => c.id);
    return {
      html,
      heads: [...html.matchAll(/<h3 class="dlv-sec"[^>]*>([\s\S]*?)<\/h3>/g)].map((m) => m[1].trim()),
      ids: cards.map((c) => c.id),
      waiting: cards.filter((c) => c.cls.includes("is-reply")),
      empty: html.match(/<p class="dlv-empty-t"[^>]*>([^<]*)<\/p>/)?.[1] ?? null,
      times: html.split(WORDS).length - 1,
    };
  };
  const reply = (id = "dnt_done") => ({ replies: new Map([[id, WORDS]]), reopenReplies: new Set([id]) });

  test("on a resolved note, under Open: its card, its words and what it does, above the open notes", () => {
    const s = shown({ notes: [OPEN], allNotes: [OPEN, DONE], ...reply() });
    assert.deepEqual(s.heads, ["Ready to send", "Open"]);
    assert.deepEqual(s.ids, ["dnt_done", "dnt_open"]);
    assert.equal(s.waiting.length, 1);
    assert.equal(s.times, 1, "its words, once");
    assert.match(s.html, /You, reopening, not sent/);
    assert.match(s.html, />\s*Edit\s*</);
    assert.match(s.html, />\s*Remove\s*</);
    assert.equal(s.empty, null);
  });

  test("the card is marked while its note is the chosen one", () => {
    const at = (selectedNoteId) => shown({ allNotes: [DONE], selectedNoteId, ...reply() }).waiting[0].cls.includes("is-selected");
    assert.equal(at("dnt_done"), true);
    assert.equal(at(null), false);
  });

  test("where nothing can be written: the reply is read, with no Edit and no Remove", () => {
    const s = shown({ allNotes: [DONE], onReply: undefined, ...reply() });
    assert.equal(s.times, 1);
    assert.doesNotMatch(s.html, />\s*(Edit|Remove)\s*</);
  });

  test("on a note that is gone: no card, no heading over nothing, and the empty line is back", () => {
    for (const allNotes of [[], undefined]) {
      const s = shown({ allNotes, ...reply("dnt_gone") });
      assert.deepEqual([s.heads, s.ids, s.empty], [[], [], "No notes yet"]);
    }
    // Beside one that is there: only that one.
    const both = shown({ allNotes: [DONE], replies: new Map([["dnt_gone", "Lost"], ["dnt_done", WORDS]]), reopenReplies: new Set(["dnt_done"]) });
    assert.deepEqual(both.ids, ["dnt_done"]);
    assert.doesNotMatch(both.html, /Lost/);
  });

  test("a note whose card is in the list keeps its reply inside it, never twice", () => {
    const resolved = shown({ notes: [DONE], allNotes: [OPEN, DONE], filter: "resolved", ...reply() });
    const reopened = shown({ notes: [OPEN, { ...DONE, status: "open" }], allNotes: [OPEN, { ...DONE, status: "open" }], ...reply() });
    for (const s of [resolved, reopened]) {
      assert.equal(s.times, 1);
      assert.equal(s.ids.filter((id) => id === "dnt_done").length, 1);
      assert.equal(s.waiting.length, 0);
      assert.deepEqual(s.heads, [], "no Ready to send");
    }
  });

  test("Resolved with nothing resolved says so, whatever waits under Open", () => {
    const s = shown({ notes: [], allNotes: [OPEN, DRAFT], drafts: [DRAFT], filter: "resolved", replies: new Map([["dnt_open", WORDS]]) });
    assert.deepEqual([s.heads, s.ids, s.empty], [[], [], "No resolved notes"]);
  });

  test("`allNotes` left out: the notes shown are all there are", () => {
    const inCard = shown({ notes: [OPEN], replies: new Map([["dnt_open", WORDS]]) });
    assert.deepEqual([inCard.ids, inCard.times, inCard.waiting.length], [["dnt_open"], 1, 0]);
    const unknown = shown({ notes: [OPEN], ...reply() });
    assert.deepEqual([unknown.ids, unknown.times, unknown.heads], [["dnt_open"], 0, []]);
  });
});

// ------------------------------------------------------------------------------------- 2. in the browser
const ENTRY = `import { render } from "@solidjs/web";
import { createSignal } from "solid-js";
import ${J(resolve(SRC, "design/unified.css"))};
import ${J(resolve(SRC, "deliverables/deliverables.css"))};
import ${J(resolve(SRC, "deliverables/adapters/adapters.css"))};
import sprite from ${J(resolve(SRC, "design/sprite.svg") + "?raw")};
import { bootDeliverables } from ${J(resolve(SRC, "deliverables/boot.ts"))};
import { DeliverableSurface } from ${J(resolve(SRC, "deliverables/DeliverableSurface.tsx"))};
import { queueReply, clearReplies, queuedReplies, reopenReplies } from ${J(resolve(SRC, "deliverables/replyQueue.ts"))};

document.body.insertAdjacentHTML("afterbegin", sprite);
const ME = ${J(ME)};
const AGENT = ${J(AGENT)};
const clone = (v: any) => JSON.parse(JSON.stringify(v));
const probe = { id: "probe", kind: "data", canHandle: () => true, capabilities: () => ({ view: true, annotate: true, edit: true, search: false, outline: false, compare: false, selectors: ["cells"] }), Component: () => <div>Q4 plan</div> };
let dispose: (() => void) | undefined;

function mount(o: any) {
  dispose?.();
  clearReplies("del_v");
  for (const r of o.queued ?? []) queueReply("del_v", r.note, r.body, false, !!r.reopen);
  const host = document.createElement("div");
  host.style.cssText = "position:fixed;inset:0;display:grid;background:var(--u-ground);color:var(--u-text)";
  document.body.append(host);
  let hub = clone(o.notes);
  const [notes, setNotes] = createSignal<any[]>(clone(hub));
  const t = (window as any).t;
  t.calls = [];
  t.closed = 0;
  /** The hub read again: every note a new object, as a poll hands them over; \`change\`: what moved on it since. */
  t.reread = (change: any = {}) => {
    hub = hub.map((n: any) => ({ ...n, ...(change[n.id] ?? {}) }));
    setNotes(clone(hub));
  };
  t.queued = () => ({ replies: [...queuedReplies("del_v")], reopen: [...reopenReplies("del_v")] });
  const send = async (name: string, args: any) => {
    t.calls.push({ name, args: clone(args) });
    if (name === "deliverable.note_send_batch") {
      // As the hub: one reply on no note refuses the whole batch.
      for (const r of args.replies ?? []) if (!hub.some((x: any) => x.id === r.note)) throw new Error("No such note " + r.note);
      for (const id of args.notes ?? []) Object.assign(hub.find((x: any) => x.id === id), { batch_state: "sent", sent_at: 9 });
      for (const r of args.replies ?? []) {
        const n = hub.find((x: any) => x.id === r.note);
        n.replies = [...(n.replies ?? []), { author: ME, body: r.body, at: 9 }];
        if (r.reopen) Object.assign(n, { status: "open", resolved_at: undefined, resolved_by: undefined });
      }
    }
    setTimeout(() => t.reread(), 10);
    return { kind: "done", deliverable: {} };
  };
  const d: any = { id: "del_v", name: "plan.md", media_type: "text/markdown", source: { kind: "artifact", attachment: "att_v" }, scope: "owner", project: "prj_01ARZ3NDEKTSV4RRFFQ69G5FAW", revision_count: 6, head_revision: "rev_6", thread: ${J(T)}, archived: false, created_at: 0, updated_at: 0, created_by: AGENT, rev: 0, created_rev: 0 };
  const r: any = { id: "rev_6", deliverable: "del_v", seq: 6, state: "committed", parents: ["rev_5"], actor: ME, summary: "Edited in Pill", created_at: 0, byte_size: 400 };
  const off = render(
    () => (
      <DeliverableSurface
        deliverable={d}
        revision={r}
        fileUrl="/f/plan.md"
        placement={o.placement ?? "fullpage"}
        theme="dark"
        me={ME as any}
        notes={notes()}
        thread={${J(T)}}
        sendCommand={send as any}
        adapter={probe as any}
        onPlacementChange={() => {}}
        onClose={() => t.closed++}
        notesOpen={o.notesOpen ?? true}
        authorName={(a: any) => (a.kind === "member" ? "You" : "Agent")}
      />
    ),
    host,
  );
  dispose = () => (off(), host.remove());
}

bootDeliverables();
(window as any).t = { mount, ready: true };
`;

describe("a Reply & reopen that waits, on the Deliverable Surface in Chrome", () => {
  let server;
  let browser;
  let base;

  before(async () => {
    const src = temp(here, ".nrr-src-");
    const out = temp(tmpdir(), "pill-nrr-out-");
    writeFileSync(join(src, "entry.tsx"), ENTRY);
    writeFileSync(join(src, "index.html"), '<!doctype html><html data-mode="ink"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"></head><body style="margin:0"><script type="module" src="./entry.tsx"></script></body></html>\n');
    await bundle(src, { worker: { format: "es" }, build: { outDir: out, emptyOutDir: true, target: "es2022", sourcemap: false, minify: false } });
    const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".woff2": "font/woff2", ".wasm": "application/wasm" };
    server = createServer((req, res) => {
      let path;
      try {
        path = decodeURIComponent((req.url ?? "/").split("?")[0]);
      } catch {
        return void res.writeHead(400).end(); // a malformed escape (`/%zz`)
      }
      if (path === "/f/plan.md") return void res.writeHead(200, { "content-type": "text/markdown" }).end("# Q4 plan\n");
      const file = join(out, path === "/" ? "index.html" : path.replace(/^\/+/, ""));
      if (!file.startsWith(out + sep) || !existsSync(file)) return void res.writeHead(404).end();
      res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" }).end(readFileSync(file));
    });
    await new Promise((r) => server.listen(0, "127.0.0.1", r));
    base = `http://127.0.0.1:${server.address().port}/`;
    browser = await launchBrowser();
  });
  after(async () => {
    await browser?.close();
    await new Promise((r) => (server ? server.close(r) : r()));
  });

  const QUEUED = [{ note: "dnt_done", body: WORDS, reopen: true }];

  /** Runs `body` on a page of its own, the surface mounted as `o` says (`clock`: the page's time, moved by hand); no page error is let by. */
  async function on(o, body, context = { viewport: { width: 1440, height: 900 } }) {
    const ctx = await browser.newContext(context);
    try {
      const page = await ctx.newPage();
      page.setDefaultTimeout(10_000);
      if (o.clock) await page.clock.install({ time: o.clock });
      const errors = [];
      page.on("pageerror", (e) => errors.push(e.message));
      await page.goto(base);
      await page.waitForFunction(() => window.t?.ready === true);
      await page.evaluate((opts) => window.t.mount(opts), { notes: [OPEN, DONE], queued: QUEUED, ...o });
      const ready = page.locator('.dlv-ready[aria-label="Ready to send"]');
      const card = ready.locator('.dlv-note.is-reply[data-note="dnt_done"]');
      const v = {
        page,
        ready,
        card,
        field: card.locator("textarea"),
        press: (name) => card.getByRole("button", { name, exact: true }).click(),
        tab: (name) => page.locator(".dlv-seg [aria-checked]").filter({ hasText: name }),
        tray: page.locator(".dlv-tray-summary"),
        queued: () => page.evaluate(() => window.t.queued()),
      };
      await body(v);
      assert.deepEqual(errors, [], "no page error");
    } finally {
      await ctx.close();
    }
  }
  const gone = (locator) => locator.waitFor({ state: "detached" });

  for (const [name, placement, context] of [
    ["Desktop", "fullpage", { viewport: { width: 1440, height: 900 } }],
    ["iPad", "fullpage", { viewport: { width: 834, height: 1194 }, hasTouch: true }],
    ["Phone", "mobile", { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true }],
  ]) {
    test(`${name}: the tray's "1 reply" opens Notes on the reply it counts, and its Edit opens there`, async () => {
      await on(
        { placement, notesOpen: false },
        async ({ tray, card, field, press }) => {
          assert.equal((await tray.innerText()).trim(), "1 reply");
          await tray.click();
          await card.waitFor();
          assert.match(await card.innerText(), /You, reopening, not sent[\s\S]*Totals moved, look again\./);
          await press("Edit");
          await field.waitFor();
          assert.equal(await field.inputValue(), WORDS);
        },
        context,
      );
    });
  }

  test("the tray pressed after Resolved was read: back on Open, the reply in Ready to send, once", async () => {
    await on({}, async ({ page, tab, tray, card }) => {
      await tab("Resolved").click();
      const inCard = page.locator('.dlv-note[data-note="dnt_done"] [data-reply="waiting"]');
      await inCard.waitFor();
      assert.equal(await page.getByText(WORDS).count(), 1, "in its own card alone");
      await page.getByRole("button", { name: "Hide notes" }).click();
      await gone(page.locator(".dlv-notes-list"));
      await tray.click();
      await card.waitFor();
      assert.equal(await tab("Open").getAttribute("aria-checked"), "true");
      assert.equal(await page.getByText(WORDS).count(), 1);
    });
  });

  test("Edit: the reply's own field, kept (its words, the focus, the caret) as the notes are read again, and saved", async () => {
    await on({}, async ({ page, card, field, press, queued }) => {
      await press("Edit");
      await field.waitFor();
      assert.equal(await field.getAttribute("aria-label"), "Reply and reopen");
      assert.equal(await field.getAttribute("placeholder"), "Reply and reopen…");
      assert.equal(await page.locator(".dlv-reply-compose").count(), 1, "one field, in its card");
      await field.fill("Totals moved again");
      await field.evaluate((el) => (el.setSelectionRange(6, 6), (window.mine = el)));
      // Read again as it was, then with an answer on the note itself: the same field both times, never one like it.
      for (const change of [{}, { dnt_done: { replies: [{ author: AGENT, body: "Noted.", at: 5 }], rev: 2 } }, { dnt_open: { body: "Check it twice.", rev: 2 } }]) {
        await page.evaluate((c) => window.t.reread(c), change);
        await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => setTimeout(r, 0))));
        const now = await field.evaluate((el) => ({ same: el === window.mine, focus: document.activeElement === el, value: el.value, caret: el.selectionStart }));
        assert.deepEqual(now, { same: true, focus: true, value: "Totals moved again", caret: 6 }, J(change));
      }
      await page.getByText("Check it twice.").waitFor(); // The reads were drawn.
      await page.keyboard.type("!");
      assert.equal(await field.inputValue(), "Totals! moved again");
      await press("Reply & reopen");
      await gone(field);
      assert.match(await card.innerText(), /You, reopening, not sent[\s\S]*Totals! moved again/);
      assert.deepEqual(await queued(), { replies: [["dnt_done", "Totals! moved again"]], reopen: ["dnt_done"] });
    });
  });

  test("Cancel and Escape: the field put away, the reply as it was, Notes still open; Ctrl+Enter saves", async () => {
    await on({}, async ({ page, card, field, press, queued }) => {
      for (const leave of [() => press("Cancel"), () => field.press("Escape")]) {
        await press("Edit");
        await field.fill("Never mind");
        await leave();
        await gone(field);
        assert.match(await card.innerText(), /Totals moved, look again\./);
        assert.deepEqual(await queued(), { replies: [["dnt_done", WORDS]], reopen: ["dnt_done"] });
      }
      assert.equal(await page.evaluate(() => window.t.closed), 0, "Escape was the field's alone");
      await press("Edit");
      assert.equal(await field.inputValue(), WORDS, "its own words again, not the ones let go of");
      await field.fill("By the keys");
      await field.press("Control+Enter");
      await gone(field);
      assert.deepEqual(await queued(), { replies: [["dnt_done", "By the keys"]], reopen: ["dnt_done"] });
    });
  });

  test("Edit open as the tab changes: the words go with it to the note's own card and back", async () => {
    await on({}, async ({ page, tab, ready, field, press }) => {
      await press("Edit");
      await field.fill("Half wri");
      await tab("Resolved").click();
      await gone(ready);
      const own = page.locator('.dlv-note[data-note="dnt_done"] .dlv-reply-compose textarea');
      assert.equal(await own.inputValue(), "Half wri");
      assert.equal(await page.locator(".dlv-reply-compose").count(), 1);
      await tab("Open").click();
      await field.waitFor();
      assert.equal(await field.inputValue(), "Half wri");
    });
  });

  test("Remove: the reply, its heading and the tray go; with nothing else, No notes yet", async () => {
    await on({ notes: [DONE] }, async ({ page, ready, tray, press, queued }) => {
      await press("Remove");
      await gone(ready);
      await gone(tray);
      assert.equal(await page.locator(".dlv-empty-t").innerText(), "No notes yet");
      assert.deepEqual(await queued(), { replies: [], reopen: [] });
    });
  });

  test("Send updates to thread: the reply goes with its reopen, and its note is in Open with it", async () => {
    await on({}, async ({ page, ready, tab, queued }) => {
      await ready.waitFor();
      await page.locator(".dlv-tray-foot .is-primary").click();
      await gone(ready);
      const thread = page.locator('.dlv-note[data-note="dnt_done"] .dlv-thread .dlv-reply').filter({ hasText: WORDS });
      await thread.waitFor();
      await page.waitForFunction(() => window.t.calls.length === 1);
      const [call] = await page.evaluate(() => window.t.calls);
      assert.equal(call.name, "deliverable.note_send_batch");
      assert.deepEqual(call.args.replies, [{ note: "dnt_done", body: WORDS, reopen: true }]);
      assert.equal((await tab("Open").innerText()).replace(/\s+/g, " ").trim(), "Open 2");
      assert.deepEqual(await queued(), { replies: [], reopen: [] });
    });
  });

  // A reply on an open note and a draft's edit, each half written as the notes are read again: `change` is what a read
  // brings on the field's own note, `drawn` what shows it was drawn.
  for (const [name, o] of [
    ["a reply on an open note", { row: "dnt_open", open: "Reply", form: ".dlv-reply-compose", change: { body: "Check this twice.", replies: [{ author: AGENT, body: "Noted.", at: 5 }], rev: 2 }, drawn: ["Check this twice.", "Noted."] }],
    ["a draft's edit", { row: "dnt_draft", open: "Edit", form: ".dlv-edit-compose", change: { selector: { kind: "cells", sheet_name: "Costs", range: "B3" }, rev: 2 }, drawn: ["Costs!B3"] }],
  ]) {
    test(`${name}: its field kept (the words, the focus, the caret) as the notes are read again`, async () => {
      await on({ notes: [OPEN, DONE, DRAFT], queued: [] }, async ({ page }) => {
        const row = page.locator(`.dlv-note[data-note="${o.row}"]`);
        const field = row.locator(`${o.form} textarea`);
        await row.getByRole("button", { name: o.open, exact: true }).click();
        await field.waitFor();
        await field.fill("Half written");
        await field.evaluate((el) => (el.setSelectionRange(4, 4), (window.mine = el)));
        // Read again as it was; with news on the note itself; with another note joining the list.
        for (const change of [{}, { [o.row]: o.change }, { dnt_done: { status: "open", rev: 2 } }]) {
          await page.evaluate((c) => window.t.reread(c), change);
          await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => setTimeout(r, 0))));
          const now = await field.evaluate((el) => ({ same: el === window.mine, focus: document.activeElement === el, value: el.value, caret: [el.selectionStart, el.selectionEnd] }));
          assert.deepEqual(now, { same: true, focus: true, value: "Half written", caret: [4, 4] }, J(change));
        }
        // The reads were drawn, in the row that stayed.
        for (const words of o.drawn) await row.getByText(words).first().waitFor();
        await page.locator('.dlv-notes-scroll > section:not(.dlv-ready) .dlv-note[data-note="dnt_done"]').waitFor();
        await page.keyboard.type("-");
        assert.equal(await field.inputValue(), "Half- written", "typed on where the caret was");
      });
    });
  }

  test("a resolved card's times (resolved, and its reply's) move on by the clock, and stay right as the notes are read again", async () => {
    const at = Date.UTC(2026, 11, 23, 9);
    const done = { ...DONE, resolved_at: at, replies: [{ author: AGENT, body: "Rounded.", at }] };
    await on({ notes: [OPEN, done], queued: [], clock: at }, async ({ page, tab }) => {
      await tab("Resolved").click();
      const row = page.locator('.dlv-note[data-note="dnt_done"]');
      await row.waitFor();
      await row.evaluate((el) => (window.mine = el));
      const times = async () => ({ head: (await row.locator(".dlv-note-status .dlv-tok-at").innerText()).trim(), reply: (await row.locator(".dlv-reply .dlv-tok-at").innerText()).trim(), same: await row.evaluate((el) => el === window.mine) });
      assert.deepEqual(await times(), { head: "now", reply: "now", same: true });
      const drawn = () => page.evaluate(() => new Promise((r) => requestAnimationFrame(() => setTimeout(r, 0))));
      // No read between: the clock's own tick is enough.
      await page.clock.fastForward("05:30");
      await drawn();
      assert.deepEqual(await times(), { head: "5 min", reply: "5 min", same: true }, "by the clock alone");
      await page.clock.fastForward("03:00:00");
      await page.evaluate(() => window.t.reread());
      await drawn();
      assert.deepEqual(await times(), { head: "3 h", reply: "3 h", same: true }, "in the row that stayed, read again");
    });
  });

  test("a reply on a note that is gone: never counted, and never in the way of the next Send", async () => {
    await on({ notes: [OPEN, DRAFT], queued: [{ note: "dnt_gone", body: WORDS }, { note: "dnt_open", body: "On one that is here" }] }, async ({ page, tray }) => {
      assert.match((await tray.innerText()).replace(/\s+/g, " "), /1 reply/, "the one whose note is here");
      await page.locator(".dlv-tray-foot .is-primary").click();
      await gone(page.locator(".dlv-tray-foot"));
      await page.locator('.dlv-note[data-note="dnt_open"] .dlv-thread .dlv-reply').filter({ hasText: "On one that is here" }).waitFor();
      const [call] = await page.evaluate(() => window.t.calls);
      assert.deepEqual(call.args.notes, ["dnt_draft"]);
      assert.deepEqual(call.args.replies, [{ note: "dnt_open", body: "On one that is here" }]);
      assert.equal(await page.locator("[role=alert]").count(), 0, "not refused");
    });
  });

  test("a reply on a note that is gone: no Ready to send and no card of it", async () => {
    await on({ queued: [{ note: "dnt_gone", body: WORDS, reopen: true }] }, async ({ page, ready, tray }) => {
      await page.locator('.dlv-note[data-note="dnt_open"]').waitFor();
      assert.equal(await ready.count(), 0);
      assert.equal(await tray.count(), 0, "nothing waits");
      assert.equal(await page.locator('[data-note="dnt_gone"]').count(), 0);
    });
  });
});
