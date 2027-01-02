// What Review 1 found of files of any size (waves/active #69251), in the running app: a card's small `.svgz` that opens to
// 40 MB is said by its kind and size, never unpacked past what a card reads; a video's card where the hub is on another
// origin says the same, never that the browser can't play it; one long table, list or fenced log is drawn a part at a
// time, so the page answers all the while; a Download that fails once its view is closed still says so, and one whose
// toast was put away brings it back when it is pressed again. And notes on a long document's words, marked as its parts
// arrive: none is said to be missing before the whole of it is drawn, and a picked one is reached wherever it is.

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { gzipSync } from "node:zlib";
import { openApp } from "./browser.mjs";
import { cmd, hubRead, registerKept, rows } from "./deliverables-seed.mjs";
import { MiB, linesOf, recording } from "./large-files.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const DLV = "section.dlv:not([data-placement=inline])";

const nights = (half, mib = 1.5) => linesOf(mib * MiB, (i) => (i % 40 ? `Round ${half}.${i} passed the yard and found all well.\n` : `## Hour ${half}.${i / 40}\n`));
const FILES = {
  bomb: { name: "Badge.svgz", mime: "image/svg+xml", bytes: gzipSync(Buffer.concat([Buffer.from('<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40">'), Buffer.alloc(40 * MiB, " "), Buffer.from('<rect width="40" height="40"/></svg>')])) },
  clip: { name: "Walkthrough.mp4", mime: "video/mp4", bytes: recording(9 * MiB) },
  call: { name: "Stand-up.m4a", mime: "audio/mp4", bytes: recording(9 * MiB) },
  archive: { name: "Backup.zip", mime: "application/zip", bytes: Buffer.concat([Buffer.from("504b0304", "hex"), Buffer.alloc(9 * MiB, 0x5a)]) },
  table: { name: "One table.md", mime: "text/markdown", bytes: Buffer.from(`# Orders\n\n| id | region | note |\n|---|---|---|\n${linesOf(6 * MiB, (i) => `| ${i} | Region ${i % 9} | paid |`)}\n\nThe end.\n`) },
  // Past 2 MiB, where a document is drawn in parts: this one and the next.
  turns: { name: "Turning table.md", mime: "text/markdown", bytes: Buffer.from(`# Orders\n\n| id | region | note |\n|---|---|---|\n${linesOf(2.2 * MiB, (i) => `| ${i} | Region ${i % 9} | paid |`)}\n\nThe end.\n`) },
  wide: { name: "Wide table.md", mime: "text/markdown", bytes: Buffer.from(`# Orders\n\n| id |${" region |".repeat(24)}\n|---|${"---|".repeat(24)}\n${linesOf(2.2 * MiB, (i) => `| ${i} |${` Region ${i % 9} |`.repeat(24)}`)}\n\nThe end.\n`) },
  list: { name: "One list.md", mime: "text/markdown", bytes: Buffer.from(`# Steps\n\n${linesOf(6 * MiB, (i) => `- step ${i}, done by the night run`)}\n\nThe end.\n`) },
  log: { name: "One log.md", mime: "text/markdown", bytes: Buffer.from(`# Log\n\n\`\`\`log\n${linesOf(6 * MiB, (i) => `02:00:00 check ${i} passed`)}\n\`\`\`\n\nThe end.\n`) },
  notes: { name: "Night log.md", mime: "text/markdown", bytes: Buffer.from(`# Night log\n\nThe first watch opens the gate.\n\n${nights(0)}\n\nThe middle watch counts the lamps.\n\n${nights(1)}\n\nThe last watch shuts the gate.\n`) },
  // Two headings whose words stand earlier too: one in the contents, in view as the file opens; one a third of the way in.
  orders: { name: "Standing orders.md", mime: "text/markdown", bytes: Buffer.from(`# Standing orders\n\n- Orders for the keeper\n- Orders for the boat\n\n${nights(2, 0.7)}\n\nSee also: Signals at dusk, below.\n\n${nights(3, 0.7)}\n\nThe yard was quiet.\n\n## Orders for the keeper\n\nLight the lamp first.\n\n${nights(4, 0.4)}\n\nThe tide had turned.\n\n## Signals at dusk\n\nTwo short, one long.\n\n${nights(5, 0.4)}\n\nThe end.\n`) },
  headings: { name: "Many headings.md", mime: "text/markdown", bytes: Buffer.from(`# Index\n\n${linesOf(2.2 * MiB, (i) => `## Entry ${i}\n\n${"Words of the entry, and a few more. ".repeat(7)}\n`)}\n`) },
  page: { name: "Report.html", mime: "text/html", bytes: Buffer.from(`<h1>Report</h1>${"<p>Words of the report.</p>".repeat(400_000)}`) },
};

let app, project, thread;
const stop = new AbortController();
before(async () => {
  // A hub that lists no archives: a zip is then a file whose bytes come in before its surface can mount.
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "-deliverable_archive_browser" });
  app = await openApp({ width: 1440, height: 900, hover: true, signal: stop.signal }).finally(() => delete process.env.PILL_DEMO_HUB_ENV);
  project = rows(app.hub, "project")[0]?.id ?? null;
  const title = "Files of any size";
  cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
  thread = rows(app.hub, "thread").find((t) => t.title === title).id;
  for (const f of Object.values(FILES)) f.id = registerKept(app.hub, { project, thread, name: f.name, mime: f.mime, bytes: f.bytes });
});
after(async () => {
  await app?.close();
  stop.abort();
});

const go = (screen) => app.run(`__pill.go({ project: ${J(project)}, screen: ${J(screen)} })`);
/** A fresh page whose line says it goes `way`: through a relay, or straight to a hub on another origin. */
async function open(way) {
  await go({ kind: "none" });
  await sleep(200);
  await app.send("Page.reload", { ignoreCache: false });
  await sleep(500);
  await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
  await go({ kind: "none" });
  await app.run(`(() => {
    const P = __pill.the();
    const ways = {
      relay: (s) => ({ ...s, directHttpOrigin: null, routes: [{ id: "r_relay", kind: "relay", url: "relay:line", state: "ok" }], activeRouteKind: "relay", activeRouteId: "r_relay", sync: { ...(s.sync ?? {}), viaRelay: true } }),
      elsewhere: (s) => ({ ...s, directHttpOrigin: location.origin.replace("127.0.0.1", "localhost"), routes: [], activeRouteKind: null, activeRouteId: null }),
    };
    const fns = [...P.statusListeners];
    P.statusListeners.clear();
    for (const fn of fns) { P.statusListeners.add((s) => fn(ways[${J(way)}](s))); fn(ways[${J(way)}](P.status)); }
    globalThis.__lg = { holdAt: 0, dropAt: 0 };
    const read = P.read.bind(P);
    P.read = async (name, args) => {
      if (name !== "attachment.file") return read(name, args);
      while (__lg.holdAt && args.offset >= __lg.holdAt) await new Promise((r) => setTimeout(r, 30));
      if (__lg.dropAt && args.offset >= __lg.dropAt) throw new Error("the line dropped");
      return read(name, args);
    };
    return true;
  })()`);
  await sleep(300);
}
const toasts = `[...document.querySelectorAll(".u-toast-item:not([data-leaving]) .u-toast-t")].map((t) => t.textContent)`;
const card = (f) => `.dlc[data-deliverable=${J(f.id)}]`;
/** A thread's card once it says what its file is: its words, and how tall its crop stands. */
async function carded(f) {
  await app.until(`(document.querySelector(${J(card(f))})?.scrollIntoView({ block: "center" }), !!document.querySelector(${J(`${card(f)} .dla-tile`)}))`, 30_000);
  await sleep(300);
  return app.run(`(() => { const c = document.querySelector(${J(card(f))}); return { words: c.querySelector(".dla-tile").innerText.replace(/\\s+/g, " ").trim(), all: c.innerText, crop: Math.round(c.querySelector(".dlc-crop").getBoundingClientRect().height), drawn: !!c.querySelector("img, video, audio") }; })()`);
}

test("P2-1: a card never unpacks an .svgz past what a card reads; opened, it is drawn", async () => {
  assert.ok(FILES.bomb.bytes.length < 128 << 10, "small as it stands");
  await open("relay");
  await go({ kind: "thread", id: thread });
  const c = await carded(FILES.bomb);
  assert.match(c.words, /^SVG \d+ KB$/);
  assert.equal(c.drawn, false, J(c));
  await go({ kind: "deliverable", id: FILES.bomb.id });
  await app.until(`document.querySelector(${J(`${DLV} .dla-image img`)})?.naturalWidth > 0`, 60_000);
});

test("P2-2: a video's or a recording's card where the hub is on another origin says its kind and size, never a fault of its format", async () => {
  await open("elsewhere");
  await go({ kind: "thread", id: thread });
  for (const [f, words] of [[FILES.clip, "MP4 9 MB"], [FILES.call, "M4A 9 MB"]]) {
    const c = await carded(f);
    assert.equal(c.words, words);
    assert.equal(c.drawn, false, "no player mounted to fail");
    assert.doesNotMatch(c.all, /can.t be played|format|browser/i);
    assert.equal(c.crop, 72, "a strip as tall as its words");
  }
});

test("P2-3: one table, list or fenced log of 6 MB is drawn a part at a time: the page answers all the while", async () => {
  for (const [f, block] of [[FILES.table, "table tr"], [FILES.list, "li"], [FILES.log, ".dla-md-code"]]) {
    await open("relay");
    await go({ kind: "deliverable", id: f.id });
    const tool = `[...document.querySelectorAll(${J(`${DLV} .dla-tools .dla-seg button`)})].find((b) => b.textContent.trim() === "Preview")`;
    await app.until(`!!${tool}`, 30_000);
    // The longest the page's own thread was held, from the press on.
    await app.run(`(() => { globalThis.__held = 0; let last = performance.now(); const tick = () => { const now = performance.now(); __held = Math.max(__held, now - last); last = now; setTimeout(tick, 0); }; tick(); ${tool}.click(); return true; })()`);
    const from = Date.now();
    await app.until(`(document.querySelector(${J(`${DLV} .dla-md-body`)})?.textContent ?? "").includes("The end.")`, 150_000);
    const ms = Date.now() - from;
    await sleep(500);
    const got = await app.run(`({ held: Math.round(__held), parts: document.querySelectorAll(${J(`${DLV} .dla-md-part`)}).length, there: document.querySelectorAll(${J(`${DLV} .dla-md-body ${block}`)}).length })`);
    console.log(`drawn whole: ${f.name} in ${ms} ms ${J(got)}`);
    assert.ok(got.parts > 60 && got.there > 60, J(got));
    assert.equal(await app.run(`document.querySelectorAll(${J(`${DLV} .dla-md-body :is(td, th) > .md-own`)}).length`), 0, "left to right a cell's words stand in no element of their own");
    // It was 25 s for the log and past 60 s for the table drawn as one; a shared runner is given room.
    assert.ok(got.held < 5000, `${f.name} held the page ${got.held} ms`);
    // Its middle is there to be read.
    await app.run(`(() => { const b = document.querySelector(${J(`${DLV} .dla-md`)}); b.scrollTop = b.scrollHeight / 2; return true; })()`);
    await sleep(800);
    assert.ok(await app.run(`(() => { const r = document.querySelector(${J(`${DLV} .dla-md`)}).getBoundingClientRect(); const at = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return !!at?.closest(".dla-md-part"); })()`));
    // Closed, it goes at once: it was minutes for the table, every cell styled to be asked where it was scrolled to.
    const shut = Date.now();
    await go({ kind: "none" });
    await app.until(`!document.querySelector(${J(`${DLV} .dla-md-body`)})`, 30_000);
    const closed = Date.now() - shut;
    console.log(`closed: ${f.name} in ${closed} ms`);
    assert.ok(closed < 10_000, `${f.name} took ${closed} ms to close`);
  }
});

test("a long table open as the page turns right to left, and back, is drawn again a part at a time, the one on screen first, each cell's words in their own order", async () => {
  await open("relay");
  await go({ kind: "deliverable", id: FILES.turns.id });
  const tool = `[...document.querySelectorAll(${J(`${DLV} .dla-tools .dla-seg button`)})].find((b) => b.textContent.trim() === "Preview")`;
  await app.until(`!!${tool} || !!document.querySelector(${J(`${DLV} .dla-md-body`)})`, 30_000);
  await app.run(`(${tool}?.click(), true)`);
  await app.until(`(document.querySelector(${J(`${DLV} .dla-md-body`)})?.textContent ?? "").includes("The end.")`, 150_000);
  const COUNT = `(() => { const b = document.querySelector(${J(`${DLV} .dla-md-body`)}); return { cells: b.querySelectorAll("td, th").length, own: b.querySelectorAll(":is(td, th) > .md-own").length, words: b.textContent.length }; })()`;
  const ltr = await app.run(COUNT);
  assert.ok(ltr.cells > 1000 && ltr.own === 0, J(ltr));
  // Read from its middle on, so the part on screen is neither the first drawn nor the last.
  await app.run(`(() => { const b = document.querySelector(${J(`${DLV} .dla-md`)}); b.scrollTop = b.scrollHeight / 2; return true; })()`);
  await sleep(1000);
  // Turned once the browser has told what the scroll brought on screen, as it does with the frame it draws it in: a part
  // this long can take longer than that to lay out.
  await app.run(`(() => {
    const r = document.querySelector(${J(`${DLV} .dla-md`)}).getBoundingClientRect(), words = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2).closest(".dla-md-part").querySelector(".pz-w");
    globalThis.__told = false;
    new IntersectionObserver((seen, w) => { if (seen.some((e) => e.isIntersecting)) (w.disconnect(), (__told = true)); }).observe(words);
    return true;
  })()`);
  await app.until("__told", 20_000);
  try {
    for (const [dir, want] of [["rtl", ltr.cells], ["ltr", 0]]) {
      await app.run(`(() => {
        const r = document.querySelector(${J(`${DLV} .dla-md`)}).getBoundingClientRect(), seen = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2).closest(".dla-md-part");
        const parts = [...document.querySelectorAll(${J(`${DLV} .dla-md-part`)})].filter((p) => p.querySelector("td")), again = (p) => !!p.querySelector(":is(td, th) > .md-own") === ${dir === "rtl"};
        globalThis.__first = { parts: parts.length, at: parts.indexOf(seen) };
        new MutationObserver((_, w) => { if (again(seen)) (w.disconnect(), (__first.before = parts.filter((p) => p !== seen && again(p)).length)); }).observe(seen, { childList: true, subtree: true });
        globalThis.__held = 0; let last = performance.now(); clearTimeout(globalThis.__tick); const tick = () => { const now = performance.now(); __held = Math.max(__held, now - last); last = now; __tick = setTimeout(tick, 0); }; tick();
        document.documentElement.dir = ${J(dir)};
        return true;
      })()`);
      const from = Date.now();
      await app.until(`(${COUNT}).own === ${want}`, 150_000);
      const got = { ms: Date.now() - from, ...(await app.run(COUNT)), held: Math.round(await app.run("__held")), first: await app.run("__first") };
      console.log(`turned ${dir}: ${J(got)}`);
      assert.deepEqual([got.cells, got.words], [ltr.cells, ltr.words], "the same table");
      assert.ok(got.first.at > 3 && got.first.parts > 20 && got.first.before <= 3, `the part on screen first: ${J(got.first)}`);
      // Turning this much text at all, nothing of it drawn again, is most of the longest hold, and a slow runner takes some
      // four times as long over it: there the hold is told from the whole drawn in one piece by its share of the time.
      assert.ok(got.held < Math.max(5000, got.ms / 4), `turned ${dir}, the page was held ${got.held} ms of ${got.ms}`);
    }
  } finally {
    await app.run(`(clearTimeout(globalThis.__tick), document.documentElement.removeAttribute("dir"), true)`);
  }
});

const MD = `${DLV} .dla-md`;

test("a long table wider than its pane: a part off the screen is not measured as it is added, and is a tab stop once it is reached", async () => {
  await open("relay");
  await go({ kind: "deliverable", id: FILES.wide.id });
  const tool = `[...document.querySelectorAll(${J(`${DLV} .dla-tools .dla-seg button`)})].find((b) => b.textContent.trim() === "Preview")`;
  await app.until(`!!${tool} || !!document.querySelector(${J(`${DLV} .dla-md-body`)})`, 30_000);
  await app.run(`(${tool}?.click(), true)`);
  await app.until(`(document.querySelector(${J(`${DLV} .dla-md-body`)})?.textContent ?? "").includes("The end.")`, 60_000);
  await sleep(500);
  const BOXES = `[...document.querySelectorAll(${J(`${DLV} .dla-md-part .pz-tw`)})]`;
  const SAID = `((b) => b && [b.getAttribute("tabindex"), b.getAttribute("role"), b.getAttribute("aria-label")])`;
  const at = await app.run(`({ boxes: ${BOXES}.length, stops: ${BOXES}.filter((b) => b.tabIndex === 0).length, first: ${SAID}(${BOXES}[0]), last: ${SAID}(${BOXES}.at(-1)) })`);
  console.log(`a wide table: ${J(at)}`);
  assert.ok(at.boxes > 15, J(at));
  assert.deepEqual(at.first, ["0", "region", "Scrollable table"], "the one on the screen");
  assert.deepEqual(at.last, [null, null, null], "the last, far off the screen, is not laid out to be measured");
  await app.until(`((m) => { m.scrollTop = m.scrollHeight; return ${BOXES}.at(-1).tabIndex === 0; })(document.querySelector(${J(MD)}))`, 20_000);
  assert.deepEqual(await app.run(`${SAID}(${BOXES}.at(-1))`), ["0", "region", "Scrollable table"], "once it is reached");
});

test("a long document taken beside its thread and back to Full screen is there in seconds, where it was, a table scrolled sideways off the screen too", async () => {
  await open("relay");
  await go({ kind: "deliverable", id: FILES.wide.id });
  const tool = `[...document.querySelectorAll(${J(`${DLV} .dla-tools .dla-seg button`)})].find((b) => b.textContent.trim() === "Preview")`;
  await app.until(`!!${tool} || !!document.querySelector(${J(`${DLV} .dla-md-body`)})`, 30_000);
  await app.run(`(${tool}?.click(), true)`);
  await app.until(`(document.querySelector(${J(`${DLV} .dla-md-body`)})?.textContent ?? "").includes("The end.")`, 60_000);
  await app.run(`(() => { const d = document.querySelector(${J(DLV)}); globalThis.__was = { d, t: d.querySelector(".dla-md-part .pz-tw") }; __was.t.scrollLeft = 120; return true; })()`);
  await sleep(300);
  await app.run(`((m) => { m.scrollTop = m.scrollHeight / 2; return true; })(document.querySelector(${J(MD)}))`);
  await sleep(800);
  // `plain`: a browser with no `moveBefore`, whose own move forgets every offset.
  for (const [press, there, plain] of [[".dlv-beside", "panel", false], [".dlv-expand", "fullpage", true]]) {
    const from = Date.now();
    await app.run(`(() => { if (${plain}) delete Element.prototype.moveBefore; document.querySelector(${J(`${DLV} ${press}`)}).click(); return true; })()`);
    await app.until(`document.querySelector(${J(DLV)})?.dataset.placement === ${J(there)}`, 30_000);
    await app.run("new Promise((r) => requestAnimationFrame(() => setTimeout(() => r(true), 0)))");
    const ms = Date.now() - from;
    const got = await app.run(`({ same: document.querySelector(${J(DLV)}) === __was.d, left: __was.t.isConnected && __was.t.scrollLeft, top: document.querySelector(${J(MD)}).scrollTop > 1000 })`);
    console.log(`moved: ${there} in ${ms} ms ${J(got)}`);
    assert.deepEqual(got, { same: true, left: 120, top: true }, there);
    // The browser styles the parts anew for each place, some 12 to 19 s of it in all on a slow runner. Asking every
    // element for its offset, as a move once did, had it do so for each part in turn: 146 s and 282 s there.
    assert.ok(ms < 40_000, `${there} took ${ms} ms`);
  }
});

/** What a long document says of its notes: its numbers, what it lists as not shown, and the picked passage's place in the page. */
const NOTED = `(() => {
  const box = document.querySelector(${J(MD)}), v = box?.getBoundingClientRect();
  const on = [...(CSS.highlights.get("dlv-note-on") ?? [])].filter((r) => r.startContainer.isConnected)[0], r = on?.getBoundingClientRect();
  const mark = document.querySelector(${J(`${DLV} .dla-mk[data-selected]`)})?.getBoundingClientRect();
  return {
    parts: document.querySelectorAll(${J(`${DLV} .dla-md-part`)}).length,
    marks: [...document.querySelectorAll(${J(`${DLV} .dla-mk`)})].map((b) => b.textContent.trim()).join(),
    listed: [...document.querySelectorAll(${J(`${DLV} .dla-quote`)})].map((b) => b.querySelector(".dla-pin-n").textContent).join(),
    whole: (document.querySelector(${J(`${DLV} .dla-md-body`)})?.textContent ?? "").includes("The last watch"),
    top: Math.round(box?.scrollTop ?? -1), picked: on?.toString() ?? null, inView: !!r && r.top >= v.top && r.bottom <= v.bottom,
    // Its words are what is drawn there, never a part laid over where they would be.
    met: !!r && !!on.startContainer.parentElement.closest(".dla-md-part").contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2)),
    beside: !!r && !!mark && Math.abs(mark.top + mark.height / 2 - (r.top + r.height / 2)) < 4,
  };
})()`;

test("notes on a long document are marked as its parts arrive, and a picked one is reached wherever it is", async () => {
  const f = FILES.notes;
  const revision = rows(app.hub, "deliverable").find((d) => d.id === f.id).head_revision;
  const said = ["The first watch opens the gate.", "The middle watch counts the lamps.", "The last watch shuts the gate.", "Words this log never had."];
  for (const exact of said) cmd(app.hub, "deliverable.note_add", { deliverable: f.id, revision, selector: { kind: "text", exact }, body: `On: ${exact}`, send: true }, thread);
  const notes = hubRead(app.hub, "deliverables.notes", { deliverable: f.id }).notes;
  const [first, middle, last] = said.map((exact) => notes.find((n) => n.body === `On: ${exact}`).id);
  await sleep(400);

  /** Opened afresh by a note's own link, and what it said of its notes all the while it was drawn. */
  const opened = async (note) => {
    await open("relay");
    await app.run(`(() => { globalThis.__seen = []; globalThis.__held = 0; let was = performance.now(); clearInterval(globalThis.__look); __look = setInterval(() => { const now = performance.now(); __held = Math.max(__held, now - was); was = now; if (document.querySelector(${J(MD)})) __seen.push(${NOTED}); }, 60); return true; })()`);
    await go({ kind: "deliverable", id: f.id, note });
    await app.until(`document.querySelectorAll(${J(`${DLV} .dla-md-part`)}).length > 2`, 60_000);
  };
  const done = async () => {
    await app.until(`(() => { const n = ${NOTED}; return n.whole && n.marks === "1,2,3" && n.listed === "4"; })()`, 90_000);
    await sleep(1500);
    return app.run(`(clearInterval(__look), { ...${NOTED}, held: Math.round(__held), seen: __seen })`);
  };

  // The last one's link: its words arrive last, and are reached then. Until the end nothing is said to be missing.
  await opened(last);
  const end = await done();
  const during = end.seen.filter((s) => !s.whole);
  console.log(`notes on a long document: ${J({ ...end, seen: during.length, ways: [...new Set(during.map((s) => `${s.marks}|${s.listed}`))] })}`);
  assert.ok(end.parts > 40, J(end.parts));
  assert.ok(during.some((s) => s.marks === "1"), "the first is marked while the rest is still coming");
  // The middle one as its part lands, or a moment on: its words are looked for again only so often. Never out of turn.
  const ways = [...new Set(end.seen.map((s) => s.marks))];
  assert.deepEqual(ways, ["", "1", "1,2", "1,2,3"].filter((w) => ways.includes(w)), "each in its turn, and none taken back");
  assert.deepEqual([...new Set(during.map((s) => s.listed))], [""], "none is said to be missing before the whole is drawn");
  assert.deepEqual([end.picked, end.inView, end.met, end.beside], [said[2], true, true, true], J({ ...end, seen: 0 }));
  assert.ok(end.held < 5000, `held the page ${end.held} ms`);

  // Picked in Notes once it is all there: up to the middle, then the top, each in view with its number beside it.
  for (const [id, words] of [[middle, said[1]], [first, said[0]], [middle, said[1]]]) {
    await go({ kind: "deliverable", id: f.id, note: id });
    await app.until(`(() => { const n = ${NOTED}; return n.picked === ${J(words)} && n.inView; })()`, 10_000).catch(() => {});
    await sleep(1500);
    const at = await app.run(NOTED);
    assert.deepEqual([at.picked, at.inView, at.met, at.beside], [words, true, true, true], J(at));
  }
  // Picked while its words are under the Preview and Source row, which stands over the page's top: brought out from it.
  await app.run(`(() => { const b = document.querySelector(${J(MD)}), r = [...CSS.highlights.get("dlv-note")].find((r) => r.toString() === ${J(said[0])}).getBoundingClientRect(); b.scrollTop += r.top - b.getBoundingClientRect().top - 10; return true; })()`);
  await sleep(500);
  await go({ kind: "deliverable", id: f.id, note: first });
  await app.until(`(${NOTED}).picked === ${J(said[0])}`, 10_000);
  await sleep(1500);
  const under = await app.run(NOTED);
  assert.deepEqual([under.picked, under.inView, under.met], [said[0], true, true], J(under));
  // The reader's own scrolling is theirs: a new size of the window never takes them back.
  await app.run(`(document.querySelector(${J(MD)}).scrollTop = 0, true)`);
  await sleep(500);
  await app.send("Emulation.setDeviceMetricsOverride", { width: 1300, height: 860, deviceScaleFactor: 0, mobile: false });
  await sleep(1500);
  assert.equal((await app.run(NOTED)).top, 0);
  await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });

  // Opened by the last one's link again, and scrolled on before its words arrive: they stay where they are reading.
  await opened(last);
  const v = await app.run(`(() => { const r = document.querySelector(${J(MD)}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: v.x, y: v.y, deltaX: 0, deltaY: 400 });
  await app.until(`(${NOTED}).top > 100`, 5_000);
  assert.equal((await app.run(NOTED)).whole, false, "scrolled while it was still coming");
  const left = await done();
  assert.ok(left.top < 2000 && !left.inView, J({ ...left, seen: 0 }));
  assert.equal(left.picked, said[2], "its words are tinted all the same");
});

test("P2-8: a note's link goes to its own copy of its words, though an earlier one arrives first", async () => {
  const f = FILES.orders;
  const revision = rows(app.hub, "deliverable").find((d) => d.id === f.id).head_revision;
  for (const [exact, prefix, suffix] of [["Orders for the keeper", "The yard was quiet.\n", "\nLight the lamp first."], ["Signals at dusk", "The tide had turned.\n", "\nTwo short, one long."]]) {
    cmd(app.hub, "deliverable.note_add", { deliverable: f.id, revision, selector: { kind: "text", exact, prefix, suffix }, body: `On: ${exact}`, send: true }, thread);
    const note = hubRead(app.hub, "deliverables.notes", { deliverable: f.id }).notes.find((n) => n.body === `On: ${exact}`).id;
    await sleep(400);
    await open("relay");
    await app.run(`(() => { globalThis.__tops = []; clearInterval(globalThis.__look); __look = setInterval(() => { const b = document.querySelector(${J(MD)}); if (b) __tops.push(Math.round(b.scrollTop)); }, 30); return true; })()`);
    await go({ kind: "deliverable", id: f.id, note });
    await app.until(`(document.querySelector(${J(`${DLV} .dla-md-body`)})?.textContent ?? "").includes("The end.")`, 90_000);
    await app.until(`(() => { const n = ${NOTED}; return n.picked === ${J(exact)} && n.inView && n.top > 5000; })()`, 15_000).catch(() => {});
    await sleep(1500);
    const at = await app.run(`(clearInterval(__look), { ...${NOTED}, heading: [...CSS.highlights.get("dlv-note-on")][0]?.startContainer.parentElement.closest("h2, [data-markdown=h2]") !== null, stops: [...new Set(__tops)] })`);
    assert.deepEqual([at.picked, at.inView, at.met, at.heading], [exact, true, true, true], J(at));
    assert.ok(at.top > 5000, J(at));
    // Never by way of the other copy: from the top, once, to where it stands (and on, as the parts round it settle).
    assert.ok(at.stops.every((y) => y === 0 || Math.abs(y - at.top) < 40_000), J(at.stops));
  }
});

test("P2-9: a long document of thousands of headings opens at once: no outline of it is built", async () => {
  await open("relay");
  await app.run(`(() => { globalThis.__held = 0; let was = performance.now(); clearInterval(globalThis.__look); __look = setInterval(() => { const now = performance.now(); __held = Math.max(__held, now - was); was = now; }, 10); return true; })()`);
  await go({ kind: "deliverable", id: FILES.headings.id });
  await app.until(`(document.querySelector(${J(MD)})?.textContent ?? "").includes("Entry 1")`, 60_000);
  await sleep(1500);
  const held = await app.run("(clearInterval(__look), Math.round(__held))");
  console.log(`many headings: held ${held} ms`);
  // It was 8 s with its outline built; a shared runner is given room.
  assert.ok(held < 3000, `held the page ${held} ms`);
});

test("a file still coming in before its surface can mount has its name and its way up, and Cancel leaves both", async () => {
  await open("relay");
  await app.run(`(__lg.holdAt = 5 * 1048576, true)`);
  await go({ kind: "deliverable", id: FILES.archive.id });
  const SHELL = ".dlv-state-shell";
  await app.until(`!!document.querySelector(${J(`${SHELL} .u-stream-track`)})`, 30_000);
  const said = `({ title: document.querySelector(${J(`${SHELL} .dlv-title`)})?.textContent.trim(), up: !!document.querySelector(${J(`${SHELL} .dlv-bar .dlv-close`)})?.getClientRects().length })`;
  assert.deepEqual(await app.run(said), { title: "Backup.zip", up: true });
  await app.run(`(document.querySelector(${J(`${SHELL} [data-cancel]`)}).click(), true)`);
  await app.until(`document.querySelector(${J(`${SHELL} .dla-tile`)})?.innerText.replace(/\\s+/g, " ").includes("ZIP 9 MB")`, 5_000);
  assert.deepEqual(await app.run(said), { title: "Backup.zip", up: true });
  await app.run(`(__lg.holdAt = 0, true)`);
});

const press = `document.querySelector(${J(`${DLV} .dlv-download-btn`)})`;
const BAR = ".u-toast-item:not([data-leaving]) .u-toast-stream";

test("P2-4: a Download that fails once its view is closed says so", async () => {
  await open("relay");
  await go({ kind: "deliverable", id: FILES.page.id });
  await app.until(`!!${press}`, 30_000);
  await app.run(`(__lg.holdAt = 5 * 1048576, ${press}.click(), true)`);
  await app.until(`!!document.querySelector(${J(BAR)})`, 15_000);
  await go({ kind: "none" });
  await app.until(`!document.querySelector(${J(DLV)})`, 10_000);
  assert.ok(await app.run(`!!document.querySelector(${J(BAR)})`), "it reads on");
  // Looked at as the page first says so, not some time after: the bar is down by then, never beside the words.
  const said = `${toasts}.some((t) => t.startsWith("Report.html did not download."))`;
  await app.run(`(() => {
    const look = new MutationObserver(() => {
      if (!${said}) return;
      look.disconnect();
      __lg.barAsSaid = !!document.querySelector(${J(BAR)});
    });
    look.observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true, attributeFilter: ["data-leaving"] });
    return Object.assign(__lg, { dropAt: 5 * 1048576, holdAt: 0 }), true;
  })()`);
  await app.until(`__lg.barAsSaid !== undefined`, 15_000);
  assert.equal(await app.run(`__lg.barAsSaid`), false, "its bar goes before its failure is said");
  assert.equal(await app.run(`!!document.querySelector(${J(BAR)})`), false, "and stays down");
});

test("a Download whose toast was put away brings it back when pressed again; its own Cancel says nothing went wrong", async () => {
  await open("relay");
  await go({ kind: "deliverable", id: FILES.page.id });
  await app.until(`!!${press}`, 30_000);
  await app.run(`(__lg.holdAt = 5 * 1048576, ${press}.click(), true)`);
  await app.until(`!!document.querySelector(${J(BAR)})`, 15_000);
  await app.run(`(document.querySelector(${J(BAR)}).closest(".u-toast-item").querySelector(".u-toast-x").click(), true)`);
  await app.until(`!document.querySelector(${J(BAR)})`, 5_000);
  await sleep(400);
  assert.equal(await app.run(`${press}.getAttribute("aria-disabled")`), "true", "still coming in");
  await app.run(`(${press}.click(), true)`);
  await app.until(`!!document.querySelector(${J(BAR)})`, 5_000);
  await app.run(`(document.querySelector(${J(`${BAR} [data-cancel]`)}).click(), true)`);
  await app.until(`!document.querySelector(${J(BAR)}) && ${press}.getAttribute("aria-disabled") === null`, 5_000);
  await app.run(`(__lg.holdAt = 0, true)`);
  await sleep(1000);
  assert.deepEqual((await app.run(toasts)).filter((t) => /did not|Couldn/.test(t)), []);
});
