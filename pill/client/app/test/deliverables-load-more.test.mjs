// A text file too large to read whole (past 4 MiB), opened from Files in the Deliverable Surface (`DeliverableView`,
// `CodeAndDocsAdapter`): its start shows at once, plain, a 256 KiB window cut after its last whole line, with a bar under
// it saying how much is shown, Load more (+256 KB) and Download full file. Load more adds the next window where the last
// ended (every line once, in order), and the place being read and the focus on the button stay where they were, past
// 4 MiB to the file's very end, where only Download is left and the focus moves on to it. Download full file saves the whole file
// through the surface's own Download, never a link that leaves the app. Another file opened while a window is read
// never shows that window. A Markdown document past 1 MiB opens on its Source, its Preview a press away, one past
// 4 MiB too: read whole and drawn a part at a time. On a phone, the bar is on screen with finger-sized buttons. A Markdown deliverable's Preview is not
// drawn again by the 15 s re-read. (A ticket that ran out, and a reader who scrolls while a window is read, are
// `deliverables-step4c.test.mjs`'s: the demo hub's line holds a file's bytes on the device, with no ticket to run out.)
// (Replaces the retired FileSheet's `files-load-more.test.mjs`.)

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { seedTextDeliverable } from "./deliverables-seed.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const WINDOW = 256 << 10;

/** `n` numbered lines (a dash that is more than one byte in each, so a window's edge is never a byte count alone). */
const numbered = (prefix, n) => Array.from({ length: n }, (_, i) => `${prefix} ${String(i).padStart(6, "0")} — a step of the build, said in words\n`).join("");

const dir = mkdtempSync(join(tmpdir(), "pill-load-more-"));
const BIG = join(dir, "build.log");
const OTHER = join(dir, "other.log");
const MD = join(dir, "notes.md");
const HUGE_MD = join(dir, "handbook.md");
writeFileSync(BIG, numbered("line", 100_000)); // ~4.9 MiB
writeFileSync(OTHER, numbered("row", 100_000));
const para = (i) => `## Part ${i}\n\nThe words of part ${i}, with a [link](https://example.com/${i}) and **bold** words in them.\n\n`;
writeFileSync(MD, Array.from({ length: 13_000 }, (_, i) => para(i)).join("")); // ~1.5 MB
writeFileSync(HUGE_MD, Array.from({ length: 50_000 }, (_, i) => para(i)).join("")); // ~5.5 MB
test.after(() => rmSync(dir, { recursive: true, force: true }));

const SURFACE = `document.querySelector('.main section.dlv')`;
const q = (sel) => `${SURFACE}?.querySelector(${J(sel)})`;
/** What the windowed view shows: the text's size, its line numbers in order, the bar's words, and where focus is. */
const STATE = `(() => {
  const s = ${SURFACE};
  const pre = s?.querySelector('.dla-long .dla-plain');
  const text = pre?.textContent ?? '';
  const nums = [...text.matchAll(/^(?:line|row) (\\d{6})/gm)].map((m) => Number(m[1]));
  let inOrder = nums.length > 0 && nums[0] === 0;
  for (let i = 1; i < nums.length && inOrder; i++) inOrder = nums[i] === nums[i - 1] + 1;
  const more = s?.querySelector('.dla-more [data-more]');
  const down = s?.querySelector('.dla-more [data-download]');
  const box = s?.querySelector('.dla-long-scroll');
  return {
    bytes: new TextEncoder().encode(text).length,
    lines: nums.length,
    inOrder,
    endsWholeLine: text.endsWith('\\n'),
    prefix: text.slice(0, 4),
    readout: s?.querySelector('.dla-more-t')?.textContent ?? null,
    more: more ? more.textContent.trim() : null,
    download: down ? down.textContent.trim() : null,
    focusMore: !!more && document.activeElement === more,
    focusDownload: !!down && document.activeElement === down,
    top: box ? box.scrollTop : null,
    scrollable: box ? box.scrollHeight > box.clientHeight : false,
    notice: s?.querySelector('.dla-notice')?.textContent ?? null,
  };
})()`;

async function openFile(app, node, path, view) {
  await app.run(`__pill.go({ project: null, screen: { kind: "files", node: ${J(node)}, path: ${J(path)}${view ? `, view: ${J(view)}` : ""} } })`);
}

/** Presses Load more as a person would (focused, then pressed), and waits for the next window to be on screen. */
async function loadMore(app, before) {
  await app.run(`(() => { const b = ${q(".dla-more [data-more]")}; b.focus(); b.click(); return true; })()`);
  await app.until(`(${STATE}).bytes > ${before}`, 30_000);
  // The place is put back on the next frame: two frames on, it is where it will stay.
  await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
  return app.run(STATE);
}

test("a text past 4 MiB opens a window at a time: Load more keeps the place and the focus, then Download gets the whole file", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const node = rows(app.hub, "node").find((n) => !n.revoked) ?? rows(app.hub, "node")[0];
    const size = statSync(BIG).size;
    await openFile(app, node.id, BIG);
    await app.until(`!!${q(".dla-long .dla-plain")}`, 45_000);
    let s = await app.run(STATE);
    const say = () => J(s);
    // The first window: plain, cut after a whole line, never "too large to open here".
    assert.equal(s.notice, null, say());
    assert.ok(s.bytes <= WINDOW && s.bytes > WINDOW - 200, `one window, cut after its last whole line: ${say()}`);
    assert.ok(s.endsWholeLine && s.inOrder, say());
    assert.equal(s.more, "Load more (+256 KB)", say());
    assert.equal(s.download, "Download full file", say());
    assert.match(s.readout, /^256 KB \/ \d\.\d MBPlain text$/, say());
    assert.ok(s.scrollable, `the text scrolls inside its own box, the bar outside it: ${say()}`);

    // Load more: the next window below, the place being read and the focus kept.
    await app.run(`(() => { const b = ${q(".dla-long-scroll")}; b.scrollTop = 2400; return b.scrollTop; })()`);
    const was = s;
    s = await loadMore(app, s.bytes);
    assert.ok(s.bytes > was.bytes + WINDOW - 200 && s.bytes <= 2 * WINDOW, `a second window: ${say()}`);
    assert.ok(s.inOrder && s.endsWholeLine, `every line once, in order, the seam a whole line: ${say()}`);
    assert.equal(s.top, 2400, `the place being read stays: ${say()}`);
    assert.ok(s.focusMore, `the focus stays on Load more: ${say()}`);
    assert.match(s.readout, /^512 KB \/ \d\.\d MBPlain text$/, say());

    // On past 4 MiB to the end of it: then only Download, and the focus moves on to it.
    let past = false;
    for (let i = 0; i < 40 && s.more; i++) {
      s = await loadMore(app, s.bytes);
      past ||= s.bytes > 4 << 20 && !!s.more;
    }
    assert.ok(past, `Load more past 4 MiB: ${say()}`);
    assert.equal(s.more, null, say());
    assert.equal(s.bytes, size, `all of it: ${say()}`);
    assert.ok(s.inOrder && s.endsWholeLine, say());
    assert.ok(s.focusDownload, `the focus moves on to Download full file: ${say()}`);
    assert.match(s.readout, /^\d\.\d MBPlain text$/, say());

    // Download full file: the surface's own Download, the whole file, by a link that never takes the app away.
    await app.run(`(() => {
      window.__saved = [];
      const click = HTMLAnchorElement.prototype.click;
      HTMLAnchorElement.prototype.click = function () { if (this.download) window.__saved.push({ href: this.href, name: this.download }); else click.call(this); };
      ${q(".dla-more [data-download]")}.click();
      return true;
    })()`);
    await app.until(`window.__saved.length > 0`, 20_000);
    const saved = await app.run(`(async () => { const s = window.__saved[0]; const r = await fetch(s.href); const b = await r.arrayBuffer(); return { name: s.name, local: s.href.startsWith(location.origin) || s.href.startsWith('blob:'), size: b.byteLength }; })()`);
    assert.equal(saved.name, "build.log", J(saved));
    assert.ok(saved.local, `a link to the hub's own address, or bytes held here: ${J(saved)}`);
    assert.equal(saved.size, size, `the whole file, not what is shown: ${J(saved)}`);
    assert.equal(await app.run(`!!document.querySelector('.main.fx section.dlv')`), true, "the app is still on Files, the file open");

    // Another file opened while a window is read never shows that window: the log opened afresh (another file first,
    // so its view starts over), Load more pressed, and the other file opened before that window lands.
    await openFile(app, node.id, OTHER);
    await app.until(`(${STATE}).prefix === 'row '`, 45_000);
    await openFile(app, node.id, BIG);
    await app.until(`(${STATE}).prefix === 'line' && !!${q(".dla-more [data-more]")}`, 45_000);
    await app.run(`(${q(".dla-more [data-more]")}.click(), true)`);
    await openFile(app, node.id, OTHER);
    await app.until(`(${STATE}).prefix === 'row '`, 45_000);
    await sleep(1500);
    s = await app.run(STATE);
    assert.equal(s.prefix, "row ", say());
    assert.ok(s.inOrder && s.bytes <= WINDOW, `only the new file's first window: ${say()}`);
    assert.match(s.readout, /^256 KB \/ /, say());
  } finally {
    await app.close();
  }
});

test("a Markdown deliverable's Preview is not drawn again by the 15 s re-read", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const md = `# Release notes\n\n${Array.from({ length: 40 }, (_, i) => para(i)).join("")}\n\n\`\`\`mermaid\ngraph TD\nA-->B\n\`\`\`\n\nThe end.\n`;
    const w = seedTextDeliverable(app.hub, { name: "release-notes.md", mime: "text/markdown", text: md });
    await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(w.deliverable)} } })`);
    // Its last part too: they are drawn a few at once, and one still to come is no part drawn again.
    await app.until(`document.querySelector('section.dlv .dla-md-body .dla-md-part:last-child')?.textContent.includes("The end.")`, 45_000);
    await app.run(`(window.__part = document.querySelector('section.dlv .dla-md-body .dla-md-part'), window.__parts = document.querySelectorAll('section.dlv .dla-md-part').length, true)`);
    // Every \`deliverables.get\` the view reads from here on, counted as it is asked and as its answer comes back, so a
    // re-read that never ran (a timer gone, a hidden page) can't pass this for one that ran and changed nothing (R1-M4).
    const watched = await app.run(`(() => {
      const pill = __pill.the();
      if (typeof pill?.read !== "function") return false;
      const read = pill.read.bind(pill);
      window.__gets = { asked: 0, answered: 0 };
      pill.read = (name, ...rest) => {
        const p = read(name, ...rest);
        if (name === "deliverables.get") {
          window.__gets.asked += 1;
          Promise.resolve(p).then(() => (window.__gets.answered += 1), () => undefined);
        }
        return p;
      };
      return true;
    })()`);
    assert.equal(watched, true, "the app's line reads through one read the test can watch");
    // Past one re-read (15 s) and a little more.
    await sleep(17_500);
    const after = await app.run(`({ connected: window.__part.isConnected, parts: document.querySelectorAll('section.dlv .dla-md-part').length, was: window.__parts, gets: window.__gets })`);
    assert.ok(after.gets.answered >= 1, `a 15 s re-read ran and was answered while the Preview was watched: ${J(after)}`);
    assert.equal(after.connected, true, `the same Preview, not one drawn again: ${J(after)}`);
    assert.equal(after.parts, after.was, J(after));
  } finally {
    await app.close();
  }
});

test("a Markdown document past 1 MiB opens on its Source, Preview a press away; past 4 MiB, windowed, its Preview too", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const node = rows(app.hub, "node").find((n) => !n.revoked) ?? rows(app.hub, "node")[0];
    const tools = (label) => `(() => { const t = ${q(`.dla-tools[aria-label="${label}"]`)}; if (!t) return null; const b = (w) => [...t.querySelectorAll('button')].find((x) => x.textContent.trim() === w); return { preview: b('Preview')?.getAttribute('aria-pressed'), previewOff: !!b('Preview')?.disabled, source: b('Source')?.getAttribute('aria-pressed'), note: t.querySelector('.dla-readout')?.textContent ?? '' }; })()`;

    await openFile(app, node.id, MD);
    await app.until(`!!${q(".dla-md .dla-plain")}`, 45_000);
    let t = await app.run(tools("Document view"));
    assert.ok(t, "a Preview and Source row");
    assert.equal(t.source, "true", J(t));
    assert.equal(t.preview, "false", J(t));
    assert.equal(t.previewOff, false, J(t));
    assert.equal(await app.run(`!!${q(".dla-md-body")}`), false, "not drawn unasked");
    await app.run(`([...${q('.dla-tools[aria-label="Document view"]')}.querySelectorAll('button')].find((x) => x.textContent.trim() === 'Preview').click(), true)`);
    await app.until(`!!${q(".dla-md-body .dla-md-part")}`, 60_000);
    t = await app.run(tools("Document view"));
    assert.equal(t.preview, "true", J(t));

    await openFile(app, node.id, HUGE_MD);
    await app.until(`!!${q(".dla-md .dla-long .dla-plain")}`, 45_000);
    t = await app.run(tools("Document view"));
    assert.equal(t.previewOff, false, J(t));
    assert.equal(t.source, "true", J(t));
    assert.equal(t.note, "", `its size is the bar's to say, once: ${J(t)}`);
    assert.match(await app.run(`${q(".dla-more-t")}?.textContent ?? ""`), /^256 KB \/ \d\.\d MB/);
    assert.equal(await app.run(`${q(".dla-more [data-more]")}?.textContent.trim()`), "Load more (+256 KB)");
    await app.run(`([...${q('.dla-tools[aria-label="Document view"]')}.querySelectorAll('button')].find((x) => x.textContent.trim() === 'Preview').click(), true)`);
    await app.until(`!!${q(".dla-md-body .dla-md-part")}`, 60_000);
    const drawnAt = await app.run(`${SURFACE}.querySelectorAll('.dla-md-part').length`);
    // Drawn a part at a time: its last words come in after its first, the page answering meanwhile.
    const began = Date.now();
    await app.until(`${SURFACE}.querySelector('.dla-md-part:last-child')?.textContent.includes('The words of part 49999')`, 120_000).catch(async (e) => {
      throw new Error(`${e.message}: ${await app.run(`${SURFACE}.querySelectorAll('.dla-md-part').length`)} parts after ${Date.now() - began} ms`);
    });
    console.log(`# drawn whole in ${Date.now() - began} ms`);
    assert.ok((await app.run(`${SURFACE}.querySelectorAll('.dla-md-part').length`)) > drawnAt, "more parts than at first");
    t = await app.run(tools("Document view"));
    assert.equal(t.preview, "true", J(t));
  } finally {
    await app.close();
  }
});

test("on a phone, the bar is on screen under the text, its buttons finger-sized", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const node = rows(app.hub, "node").find((n) => !n.revoked) ?? rows(app.hub, "node")[0];
    await openFile(app, node.id, BIG);
    await app.until(`!!${q(".dla-more [data-more]")}`, 45_000);
    const at = await app.run(`(() => {
      const bar = ${q(".dla-more")};
      const r = bar.getBoundingClientRect();
      const buttons = [...bar.querySelectorAll('button')].map((b) => { const x = b.getBoundingClientRect(); const hit = document.elementFromPoint(x.left + x.width / 2, x.top + x.height / 2); return { w: Math.round(x.width), h: Math.round(x.height), right: Math.round(x.right), top: hit === b || b.contains(hit) }; });
      return { placement: ${SURFACE}.dataset.placement, top: Math.round(r.top), bottom: Math.round(r.bottom), w: innerWidth, h: innerHeight, buttons };
    })()`);
    const say = J(at);
    assert.equal(at.placement, "mobile", say);
    assert.ok(at.top >= 0 && at.bottom <= at.h, `the bar is on screen: ${say}`);
    assert.equal(at.buttons.length, 2, say);
    for (const b of at.buttons) {
      assert.ok(b.h >= 44, `finger-sized: ${say}`);
      assert.ok(b.right <= at.w, `inside the screen: ${say}`);
      assert.ok(b.top, `nothing drawn over it: ${say}`);
    }
  } finally {
    await app.close();
  }
});
