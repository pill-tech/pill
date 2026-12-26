// Notice Focus's head, drawn in the app against a real hub (waves/active #38740, itm_01MAAJTCWARJQ0Q64MRP2PHK4V): a
// notice whose first line is `**Merged to main: …**` is headed by its words alone (no `**`), its body is the rest, and
// Dismiss's Undo toast names it in words alone; a title line with a link, bold and code is drawn as its markdown, the
// link a real `<a>` in the head, no mark left standing, and the head never runs under the Delivered chip or More. On a
// desktop, a tablet and a phone (coarse pointer), dark and light. `SHOTS_DIR=<folder>` also writes the pictures the
// 4-layer UI gate's Step 3 looks at. The pure rules are held by `notice-title-markdown.test.mjs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const canDrive =
  !!process.env.CHROME &&
  (() => {
    try {
      return statSync(HUB).isFile();
    } catch {
      return false;
    }
  })();
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;

const MERGED = "**Merged to main: Wiki Page Horizontal Overflow & History Row Fix**";
const MERGED_WORDS = "Merged to main: Wiki Page Horizontal Overflow & History Row Fix";
const MERGED_BODY = "The wiki page no longer scrolls sideways, and the history rows line up again.";
const LINKED = "**PR ready:** [#4821](https://example.com/pr/4821) with `NoticeView`";
const LINKED_WORDS = "PR ready: #4821 with NoticeView";

const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false },
  { name: "tablet", width: 834, height: 1194, touch: true },
  { name: "phone", width: 390, height: 844, touch: true },
];

/** The head as drawn: its title's words and boxes, the link in it, the chip's and More's boxes. */
const HEAD = `(() => {
  const h = document.querySelector('.akn-focus');
  const t = h?.querySelector('.akv-t');
  if (!h || !t) return null;
  const R = (e) => { if (!e) return null; const r = e.getBoundingClientRect(); return { l: r.left, r: r.right, t: r.top, b: r.bottom, w: r.width, h: r.height }; };
  // The title's own boxes: its text's lines, never the h1's room (which may reach past its words).
  const range = document.createRange(); range.selectNodeContents(t);
  // What of it shows: one line, cut at the title's own box.
  const box = t.getBoundingClientRect();
  const lines = [...range.getClientRects()].filter((r) => r.width > 0 && r.height > 0 && r.left < box.right).map((r) => ({ l: r.left, r: Math.min(r.right, box.right), t: r.top, b: r.bottom }));
  const a = t.querySelector('a');
  const words = document.querySelector('.akn-focus .akn-words');
  return {
    text: t.textContent.replace(/\\s+/g, ' ').trim(),
    html: t.innerHTML.slice(0, 600),
    link: a ? { href: a.getAttribute('href'), text: a.textContent.trim() } : null,
    title: R(t), lines, chip: R(h.querySelector('.akn-chip')), ways: R(h.querySelector('.akn-ways')),
    // Drawn as markdown: every box between the title and its words inline, else the title ends with no ellipsis; its type the title's.
    md: [...t.querySelectorAll('.akn-tw, .akn-tw p')].map((e) => { const c = getComputedStyle(e), o = getComputedStyle(t); return [c.display, c.fontSize === o.fontSize && c.fontWeight === o.fontWeight && c.fontFamily === o.fontFamily]; }),
    ends: getComputedStyle(t).textOverflow,
    body: words ? words.textContent.replace(/\\s+/g, ' ').trim() : '',
    sideways: document.documentElement.scrollWidth > innerWidth + 1,
    coarse: matchMedia('(pointer: coarse)').matches,
  };
})()`;
const overlaps = (a, b) => !!a && !!b && a.l < b.r - 0.5 && b.l < a.r - 0.5 && a.t < b.b - 0.5 && b.t < a.b - 0.5;
const RAW = /\*\*|__|~~|`|!\[|\]\(/;

test("Notice Focus heads a bold or linked title in its words, its link live, its toast plain, on every device", { skip: canDrive ? false : "needs CHROME and a built pill-hub" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, rows, seedDeliverables } = await import("./deliverables-seed.mjs");
  const shots = process.env.SHOTS_DIR ? resolve(process.env.SHOTS_DIR) : null;
  if (shots) mkdirSync(shots, { recursive: true });
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  await app.listen();
  try {
    const world = seedDeliverables(app.hub, { plain: true });
    assert.ok(world.notice, "the demo's notice posted and pinned the file");
    const posted = (out, text) => J(out).match(/ntc_[0-9A-HJKMNP-TV-Z]{26}/)?.[0] ?? rows(app.hub, "notice").find((n) => n.text === text)?.id;
    const post = (text, tag) => {
      const id = posted(cmd(app.hub, "notice.post", { text, key: `ntm-${tag}-${Date.now().toString(36)}`, ...(world.project ? { project: world.project } : {}), thread: world.thread }, world.thread), text);
      assert.ok(id, `the ${tag} notice posted`);
      cmd(app.hub, "deliverable.pin", { notice: id, deliverables: [{ deliverable: world.deliverable, revision: world.head }] });
      return id;
    };
    const mergedText = `${MERGED}\n\n${MERGED_BODY}`;
    const merged = post(mergedText, "merged");
    const linked = post(`${LINKED}\n\nReview 1 is next.`, "linked");

    const shot = async (name) => {
      if (!shots) return;
      const g = await app.send("Page.captureScreenshot", { format: "png" });
      writeFileSync(join(shots, `${name}.png`), Buffer.from(g.data, "base64"));
    };
    const device = async ({ width, height, touch }, theme) => {
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
      await app.send("Emulation.setTouchEmulationEnabled", touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      await app.run(`(localStorage.setItem("pill.theme", ${J(theme)}), true)`);
      await app.send("Page.reload", { ignoreCache: false });
      await sleep(500);
      await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
      await sleep(300);
    };
    const openNotice = async (id) => {
      await app.run(`__pill.go({ project: null, screen: { kind: "needs", notice: ${J(id)} } })`);
      await app.until(`!!document.querySelector('.akn-focus .akv-t') && !!document.querySelector('.akn-focus section.dlv')`, 30_000);
      await sleep(600);
    };
    const checkHead = (h, tag, { words, link }) => {
      assert.ok(h, `${tag}: the head is drawn`);
      assert.equal(h.text, words, `${tag}: the title in words alone: ${J(h.html)}`);
      assert.doesNotMatch(h.text, RAW, `${tag}: no markdown left standing`);
      if (link) {
        assert.deepEqual(h.link, link, `${tag}: the link is live in the head: ${J(h.html)}`);
        assert.ok(h.md.length >= 2 && h.md.every(([display, own]) => display === "inline" && own), `${tag}: the title's own line and type: ${J(h.md)}`);
      } else assert.equal(h.link, null, `${tag}: no link`);
      assert.equal(h.ends, "ellipsis", tag);
      assert.ok(h.lines.length > 0, `${tag}: the title has its line`);
      // By its words' own boxes: on a phone the title's is a finger's 44px, pressed to read it whole.
      const tall = Math.max(...h.lines.map((l) => l.b)) - Math.min(...h.lines.map((l) => l.t));
      assert.ok(h.lines.length > 0 && tall <= 32, `${tag}: one line, however long: ${J({ tall, title: h.title, lines: h.lines })}`);
      for (const box of h.lines) {
        assert.ok(!overlaps(box, h.chip), `${tag}: the title never runs under Delivered: ${J({ box, chip: h.chip })}`);
        assert.ok(!overlaps(box, h.ways), `${tag}: the title never runs under More: ${J({ box, ways: h.ways })}`);
      }
      assert.ok(!overlaps(h.chip, h.ways), `${tag}: Delivered and More apart`);
      assert.equal(h.sideways, false, `${tag}: the page never scrolls sideways`);
    };

    for (const theme of ["dark", "light"]) {
      for (const d of DEVICES) {
        const tag = `${d.name} ${theme}`;
        await device(d, theme);
        await openNotice(merged);
        const m = await app.run(HEAD);
        checkHead(m, `${tag} bold`, { words: MERGED_WORDS, link: null });
        assert.equal(m.coarse, d.touch, `${tag}: the pointer is ${d.touch ? "coarse" : "fine"}`);
        assert.equal(m.body, MERGED_BODY, `${tag}: the body is the rest, the title never said twice`);
        await shot(`notice-focus-bold-${d.name}-${theme}`);

        await openNotice(linked);
        const l = await app.run(HEAD);
        checkHead(l, `${tag} linked`, { words: LINKED_WORDS, link: { href: "https://example.com/pr/4821", text: "#4821" } });
        assert.equal(l.body, "Review 1 is next.", `${tag}: the linked notice's body`);
        await shot(`notice-focus-linked-${d.name}-${theme}`);
      }
    }

    // Dismiss: the Undo toast names the notice in words alone, and Undo brings it back.
    await device(DEVICES[0], "dark");
    await openNotice(merged);
    await app.run(`[...document.querySelectorAll('.akn-focus button')].find((b) => b.textContent.trim() === 'Dismiss').click()`);
    const TOAST = `[...document.querySelectorAll('.u-toast-item')].map((t) => t.textContent.replace(/\\s+/g, ' ').trim()).find((t) => t.includes('Dismissed'))`;
    await app.until(`!!(${TOAST})`, 10_000);
    const said = await app.run(TOAST);
    assert.ok(said.includes(`Dismissed “${MERGED_WORDS}”`), `the toast names it in words alone: ${J(said)}`);
    assert.doesNotMatch(said, RAW, `no markdown in the toast: ${J(said)}`);
    // Drawn once it has come in (the kit's toast fades and slides in): the picture shows it, not its way in.
    await app.until(`(() => { const t = [...document.querySelectorAll('.u-toast-item')].find((t) => t.textContent.includes('Dismissed')); if (!t) return false; const r = t.getBoundingClientRect(); return Number(getComputedStyle(t).opacity) > 0.99 && r.top >= 0 && r.bottom <= innerHeight && r.left >= 0 && r.right <= innerWidth && !t.getAnimations().some((a) => a.playState === 'running'); })()`, 5_000);
    await sleep(300);
    await shot("notice-dismiss-toast-desktop-dark");
    assert.ok(await app.run(`(() => { const u = document.querySelector('.u-toast-item .u-toast-a[data-undo]'); if (!u) return false; u.click(); return true; })()`), "the toast has its Undo");

    // The Inbox row's Dismiss names it plainly too (`noticeLead`, "Dismiss: …"): the merged notice's row, back after
    // Undo, is looked for by its id, so the check can never pass on an Inbox with no rows drawn.
    await app.run(`(window.__pill.go({ project: null, screen: { kind: "needs" } }), true)`);
    const ROW_X = `document.querySelector('.main.akn li.akno[data-notice-id=${J(merged)}] > .akno-x')`;
    await app.until(`!!document.querySelector('.main.akn li.akno > .akno-x')`, 15_000);
    await app.run(`(${ROW_X} || document.querySelector('.main.akn .gp[data-group=notices] .lk.sa')?.click(), true)`);
    await app.until(`!!${ROW_X}`, 15_000);
    assert.equal(await app.run(`${ROW_X}.getAttribute('aria-label')`), "Dismiss: Merged to main: Wiki Page Horizontal…", "the merged row's Dismiss names it in its first words");
    const labels = await app.run(`[...document.querySelectorAll('[aria-label^="Dismiss: "]')].map((b) => b.getAttribute('aria-label'))`);
    assert.ok(labels.length > 0, "the Inbox draws its rows' Dismiss");
    for (const label of labels) {
      assert.doesNotMatch(label, RAW, `a row's Dismiss names it plainly: ${J(label)}`);
      assert.ok(label.length > "Dismiss: ".length, `a row's Dismiss always names it: ${J(label)}`);
    }

    const errors = app.said.filter((s) => (s.level === "error" && !s.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(s.text));
    assert.deepEqual(errors, [], "no errors on the console");
    assert.ok(rows(app.hub, "notice").some((n) => n.id === merged), "the merged notice is the hub's");
  } finally {
    await app.close();
  }
});
