// Asks v2, slice 3. What an ask shows to be reviewed, drawn where it is: on the ask (read in full, above its parts,
// and named in a few words on its card), on a part, on an option of a choice. A picture opened full size; a gallery
// stepped through in the Deliverable Overlay; a small page with its width, theme and full screen; a diff, unified or split, a note on
// one of its lines going with the answer; things compared side by side, or in tabs on a narrow window; a quote, a
// chart, a table, facts, a link and a page. Never a raw id or hash on screen, never orange. At 1440, 834 and 390.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { deflateSync as zlibDeflate } from "node:zlib";
import { openApp } from "./browser.mjs";
import { bareControls } from "./controls.mjs";
import { ENDS, ROUND } from "./pill-ends.mjs";
import { load } from "./ts.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
/** A command sent as a thread (its seat, which the demo hub takes): what the thread's own tools send. */
const cmdAs = (hub, thread, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub, "--as-thread-id", thread], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    throw new Error(`${name} as ${thread}: ${e.stderr?.toString() || e.stdout?.toString() || e.message}`);
  }
};
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
const J = JSON.stringify;

/** An ask's card, in the thread that asked: in Focus, Needs you opens an ask on its own screen instead of a card. */
async function inThread(app, title) {
  const all = rows(app.hub, "ask").filter((x) => x.title === title);
  const a = all.find((x) => x.state === "open") ?? all[0];
  const t = rows(app.hub, "thread").find((x) => x.id === a?.thread);
  await app.run(`__pill.go({ project: ${J(t?.project ?? null)}, screen: { kind: "thread", id: ${J(a?.thread)} } })`);
  await app.until(`(() => { const c = [...document.querySelectorAll('article.ask')].find((x) => x.querySelector('h3 span')?.textContent === ${J(title)}); if (c) c.scrollIntoView({ block: 'center' }); return !!c; })()`, 20_000);
}
const step = (what) => console.log(`step: ${what}`);
const SHOTS = process.env.PILL_SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const waitFor = async (what, get, ms = 15_000) => {
  const end = Date.now() + ms;
  for (;;) {
    const v = get();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out: ${what}`);
    await sleep(150);
  }
};

/** Two hunks, far apart, with a removed line that starts `--` and an added one that starts `++`. */
const PATCH = "@@ -40,3 +52,4 @@\n function step(n) {\n---n;\n+++n;\n+  log(n);\n }\n@@ -90,2 +103,2 @@\n-  return 0;\n+  return n;\n }\n";
/** Text drawn inside an element and the shadow roots under it. */
const deepText = (el) => `((root) => { const out = []; const walk = (n) => { if (n.nodeType === 3) out.push(n.textContent); if (n.shadowRoot) walk(n.shadowRoot); for (const c of n.childNodes) walk(c); }; walk(root); return out.join(''); })(${el})`;
/** The line numbers drawn inside an element, as text or as the attributes its gutter draws them from. */
const deepNumbers = (el) => `((root) => { const out = []; const walk = (n) => { if (n.nodeType === 1) for (const a of n.attributes) if (/line|number/i.test(a.name)) out.push(a.value); if (n.nodeType === 3 && /^\\s*\\d+\\s*$/.test(n.textContent)) out.push(n.textContent.trim()); if (n.shadowRoot) walk(n.shadowRoot); for (const c of n.childNodes) walk(c); }; walk(root); return out; })(${el})`;

test("media and places in words, as pure functions: what may be shown, what it is, what it is called", async () => {
  // The app's own tables of endings and types (`files/fileLinks.ts`), as the app reads them.
  globalThis.__blocksLinks = await load("files/fileLinks");
  const M = await load("asks/askMedia", {
    "../pictures": "const awaitPicture = null, detectPictureMediaType = null, loadPicture = null, pictureInMemory = null, picturesOnline = null;",
    "../sync": "const read = null, link = null;",
    "../files/threadFile": "const readKept = null, readWhole = null, readWholeBlob = null, nodeFor = null, KEPT_PROBE = 65536, { extOf, PICTURE, MEDIA, safeMediaType } = globalThis.__blocksLinks;",
    "../md/imageRef": "const SVG = 'image/svg+xml', SVG_MOST = 1, blobUrl = () => '', dropUrl = () => {}, fileUrl = () => '';",
  });
  for (const ok of ["shots/hero.png", "/home/me/clip.mp4", `sha256:${"ab".repeat(32)}`, "pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FAV"]) assert.equal(M.mayShow(ok), true, ok);
  for (const no of ["https://example.com/a.png", "http://x/y.png", "javascript:alert(1)", "data:image/png;base64,AA", "blob:https://x/1", "file:///etc/passwd", "a\0b", ""]) assert.equal(M.mayShow(no), false, no);
  assert.equal(M.mediaKindOf({ src: "a/b.PNG" }), "image");
  assert.equal(M.mediaKindOf({ src: "a/b.webm" }), "video");
  assert.equal(M.mediaKindOf({ src: "a/b.m4a" }), "audio");
  assert.equal(M.mediaKindOf({ src: "a/b.pdf" }), "pdf");
  assert.equal(M.mediaKindOf({ src: "a/b.bin", media_kind: "audio" }), "audio", "as it says first");
  assert.equal(M.mediaKindOf({ src: `sha256:${"ab".repeat(32)}` }), "image");
  assert.equal(M.mediaKindOf({ src: "a/b.bin" }), null);
  assert.equal(M.mediaName({ src: `sha256:${"ab".repeat(32)}` }), "Picture", "never a hash");
  assert.equal(M.mediaName({ src: "pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FAV" }, "Clip"), "Clip", "never an attachment's id");
  assert.equal(M.mediaName({ src: "shots/hero.png" }), "hero.png");
  assert.equal(M.mediaName({ src: "shots/hero.png", title: " Hero " }), "Hero");

  const A = await load("asks/askNotes");
  const where = (anchor, title) => A.whereWords({ id: "n", anchor, text: "x", ...(title ? { title } : {}) });
  assert.equal(where({ on: "diff", path: "src/count.js", line: 103, side: "new", quote: "  return n;" }), "src/count.js:103 (after) “return n;”", "the file's line, its side and its words");
  assert.equal(where({ on: "diff", path: "src/count.js", line: 41, side: "old", quote: "--n;" }), "src/count.js:41 (before) “--n;”");
  assert.equal(where({ on: "diff", path: "a.rs", line: 7, side: "new", quote: "x".repeat(80) }), `a.rs:7 (after) “${"x".repeat(59)}…”`, "at most 60 characters");
  assert.equal(where({ on: "diff", path: "a.rs", line: 7 }), "a.rs:7");
  // The words picked out on a PDF's page go with the note, as a change's line does (`#26567` P2-2).
  assert.equal(
    where({ on: "pdf", name: "q3.pdf", page: 2, shape: { shape: "box", x: 0.1, y: 0.2, w: 0.3, h: 0.1 }, quote: "  Revenue   grew 14%  " }, "Q3 report"),
    "Q3 report, page 2, a box from 10% across, 20% down, 30% wide and 10% high “Revenue grew 14%”",
    "a PDF's quoted words, their spaces as one",
  );
  assert.equal(where({ on: "pdf", name: "q3.pdf", page: 4, quote: "y".repeat(90) }, "Q3 report"), `Q3 report, page 4 “${"y".repeat(59)}…”`, "at most 60 characters");
  assert.equal(where({ on: "pdf", name: "q3.pdf", page: 4 }, "Q3 report"), "Q3 report, page 4", "no words picked out: none quoted");

  assert.equal(M.mimeOf("talk/standup.mp3", "audio"), "audio/mpeg");
  assert.equal(M.mimeOf("talk/standup.M4A", "audio"), "audio/mp4");
  for (const [name, mime] of [["a.aac", "audio/aac"], ["a.wav", "audio/wav"], ["a.ogg", "audio/ogg"], ["a.oga", "audio/ogg"], ["a.flac", "audio/flac"]]) assert.equal(M.mimeOf(name, "audio"), mime, name);
  assert.equal(M.mimeOf("spec.pdf", "pdf"), "application/pdf");
  assert.equal(M.mimeOf("thing.bin", null), "application/octet-stream");

  const P = await load("md/patch");
  const hunks = P.parsePatch(PATCH);
  assert.deepEqual(hunks.map((h) => [h.oldStart, h.newStart, h.lines.length]), [[40, 52, 5], [90, 103, 3]], "two hunks, by the file's own lines");
  assert.equal(P.lineAt(hunks, "old", 41), "--n;", "a removed line starting -- is a line, not a header");
  assert.equal(P.lineAt(hunks, "new", 53), "++n;", "an added line starting ++ is a line, not a header");
  assert.equal(P.lineAt(hunks, "new", 103), "  return n;");
  assert.equal(P.lineAt(hunks, "old", 90), "  return 0;");
  assert.equal(P.lineAt(hunks, "new", 60), null, "a line the patch does not show");
  assert.deepEqual(P.linesOn(hunks, "new"), [52, 53, 54, 55, 103, 104]);
  assert.equal(P.firstChanged(hunks, "new"), 53);
  assert.equal(P.firstChanged(hunks, "old"), 41);
  const two = P.parsePatch(`diff --git a/x b/x\nindex 1..2 100644\n--- a/x\n+++ b/x\n${PATCH}diff --git a/y b/y\n--- a/y\n+++ b/y\n@@ -1 +1 @@\n-a\n+b\n`);
  assert.equal(two.length, 3, "file headers after a hunk ends are headers again");
  assert.deepEqual(two[2].lines.map((l) => l.kind + l.text), ["-a", "+b"]);
  assert.equal(P.withFileHeaders(PATCH, "src/count.js").split("\n").slice(0, 3).join("|"), "--- a/src/count.js|+++ b/src/count.js|@@ -40,3 +52,4 @@");
  assert.equal(P.withFileHeaders(`--- a/x\n+++ b/x\n${PATCH}`, "x"), `--- a/x\n+++ b/x\n${PATCH}`, "headers kept as they are");
  assert.deepEqual(P.sidesOf(hunks).after.split("\n"), ["function step(n) {", "++n;", "  log(n);", "}", "  return n;", "}"]);
  assert.equal(where({ on: "media", name: "standup.m4a", at_ms: 83_000 }), "standup.m4a at 1:23.0");
  assert.equal(where({ on: "media", name: `sha256:${"ab".repeat(32)}`, at_ms: 5_000 }), "Recording at 0:05.0", "a recording never by its hash");
  assert.equal(where({ on: "pdf", name: "att_01ARZ3NDEKTSV4RRFFQ69G5FAV", page: 3 }), "Document, page 3", "a document never by its id");
  assert.equal(where({ on: "pdf", name: "x.pdf", page: 2 }, "Spec"), "Spec, page 2");
  assert.equal(where({ on: "element", name: "Hero (view rd-ask-bk-2)", selector: "h1", html: "<h1>Hi</h1>" }), "Hero, h1");
  assert.equal(where({ on: "element", name: "view rd-ask-bk-2", selector: "h1", quote: "Hello" }), "View, “Hello”", "a view without a title never by its id");
});

/**
 * What `read` returns, its quickest run under 50 ms: run again until one is, or until two seconds have gone in running.
 * A busy machine holds up a few runs; a slow (quadratic) one is slow every time.
 */
function readFast(read, what) {
  let said;
  let quickest = Infinity;
  let spent = 0;
  while (quickest >= 50 && spent < 2_000) {
    const started = performance.now();
    said = read();
    const took = performance.now() - started;
    quickest = Math.min(quickest, took);
    spent += took;
  }
  assert.ok(quickest < 50, `${what}: ${quickest}ms at best`);
  return said;
}

test("a view's page: a whole document or a fragment, told apart in linear time", async () => {
  const V = await load("viz/view");
  // Many comments before a fragment, or one never closed: a lazy match inside a repeated group tried every way of
  // splitting them (exponential); read one way only, it is linear.
  for (const html of ["<!---->".repeat(50) + "<div>ok</div>", "<!---->".repeat(20_000) + "<div>ok</div>", "<!--".repeat(20_000), "<!-- -".repeat(20_000) + "<p>x</p>"]) {
    const whole = readFast(() => {
      const is = V.isWholeDoc(html);
      V.viewPage({ id: "v", html, height: 100 }, null, "tok", true);
      return is;
    }, `linear: ${html.slice(0, 20)}…`);
    assert.equal(whole, false, html.slice(0, 40));
  }
  const doc = '<!-- a -->\n<!-- b --->\n<!DOCTYPE html><html data-mode="dark" class="x"><head><title>T</title></head><body>hi</body></html>';
  const [whole, page] = readFast(() => [V.isWholeDoc(doc), V.viewPage({ id: "v", html: doc, height: 100 }, null, "tok", false)], "a whole document, read at once");
  assert.equal(whole, true);
  assert.ok(page.startsWith('<!doctype html><html data-mode="light"><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy"'), "the app's policy first, in the app's theme");
  assert.equal((page.match(/<!doctype/gi) ?? []).length, 1, "its own doctype taken off");
  for (const yes of ["<html>", "<HTML lang=en>", "  <body class=x>", "<head/>", "<!doctype html>", "<!---->\n<html>"]) assert.equal(V.isWholeDoc(yes), true, yes);
  for (const no of ["<html-card>x</html-card>", "<body-row>x</body-row>", "<header>x</header>", "<headline>", "<div><html></div>", "text <body>"]) assert.equal(V.isWholeDoc(no), false, `${no}: a fragment`);
  // Whether the page runs past its frame: said by the bridge over the view's own port, read only as a yes or no.
  // Against the root's client width, so a vertical scrollbar never hides a page running past its room.
  assert.match(page, /post\(\{ t: "width", spills: root\.scrollWidth > root\.clientWidth \+ 1 \}\)/);
  assert.doesNotMatch(page, /scrollWidth > innerWidth/);
  assert.deepEqual(V.readMessage({ t: "width", spills: true }), { t: "width", spills: true });
  assert.deepEqual(V.readMessage({ t: "width", spills: false, more: 1 }), { t: "width", spills: false });
  for (const bad of [{ t: "width", spills: "yes" }, { t: "width" }]) assert.equal(V.readMessage(bad), null, J(bad));
});

/** Where a full-screen view sits and how its parts are sized, measured in the page. */
const fullGeometry = (full) => `(() => {
  const f = ${full};
  const r = f.getBoundingClientRect();
  const head = f.querySelector(':scope > .vh').getBoundingClientRect();
  const frame = f.querySelector('iframe').getBoundingClientRect();
  const doneEl = f.querySelector('.vhv-close');
  const done = doneEl.getBoundingClientRect();
  const hit = document.elementFromPoint((done.left + done.right) / 2, (done.top + done.bottom) / 2);
  const stage = f.querySelector('.vpw');
  const sr = stage.getBoundingClientRect();
  return { w: r.width, h: r.height, top: r.top, right: r.right, iw: innerWidth, ih: innerHeight, head: head.height, barInHead: !!f.querySelector(':scope > .vh > .vtb'),
    frame: frame.height, frameW: frame.width, frameRight: frame.right, stageW: stage.clientWidth, stageRight: sr.left + stage.clientLeft + stage.clientWidth,
    doneW: done.width, doneH: done.height, doneRight: done.right, doneTop: done.top, doneHit: !!hit && hit.closest('.vhv-close') === doneEl,
    doneName: doneEl.textContent.trim(), doneLabel: doneEl.getAttribute('aria-label'), filler: !!f.querySelector(':scope > .vh > .vzt') && !f.querySelector(':scope > .vh > .vzt').textContent.trim(),
    inside: !!f.closest('.sheet, .rbk-ci, .akv-a, .rbk-html'), overflowX: document.documentElement.scrollWidth > innerWidth + 1 };
})()`;

/** Runs `expression` in every sandboxed view page open now: Chrome draws each in a process of its own, a target apart. */
const viewSessions = new Map();
async function inViewFrames(app, expression) {
  const out = [];
  const { targetInfos } = await app.cdp("Target.getTargets", {});
  for (const t of targetInfos.filter((x) => x.type === "iframe" && x.url.includes("/sandbox/frame"))) {
    try {
      let session = viewSessions.get(t.targetId);
      if (!session) {
        ({ sessionId: session } = await app.cdp("Target.attachToTarget", { targetId: t.targetId, flatten: true }));
        viewSessions.set(t.targetId, session);
      }
      const r = await app.cdp("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true }, session);
      out.push(r.result?.value);
    } catch {
      // A page that has gone since it was listed.
    }
  }
  assert.ok(out.some(Boolean), `no view page took it: ${J(out)}`);
  return out;
}

const card = (title) => `[...document.querySelectorAll('article.ask')].find((a) => a.querySelector('h3 span')?.textContent === ${J(title)})`;
const typeInto = (el, text) => `(() => { const f = ${el}; const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(f), 'value').set; set.call(f, ${J(text)}); f.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
const click = (scope, sel, text) => `[...${scope}.querySelectorAll(${J(sel)})].find((b) => b.textContent.trim() === ${J(text)}).click()`;
const orangeish = `((c) => { const m = c.match(/\\d+(\\.\\d+)?/g)?.map(Number) ?? []; const [r, g, b] = m; return r > 180 && b < 120 && r - b > 90 && g > 60 && g < 200; })`;
/** Ids and hashes as the hub keeps them: never on screen. */
const RAW = String.raw`/sha256:|pill-att:|\b[a-z]{2,8}_[0-9A-HJKMNP-TV-Z]{26}\b/`;
const PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

for (const [width, height] of [
  [1440, 900],
  [834, 1112],
  [390, 844],
]) {
  test(`review blocks at ${width}: drawn on the ask, a part and an option; noted, and the notes go with the answer`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    await app.listen();
    try {
      const project = app.world.projects[0];
      const routines = rows(app.hub, "routine");
      const routine = routines.find((r) => r.scope?.project === project) ?? routines[0];
      assert.ok(routine, "the seed has a routine");
      // A routine's run: a thread that takes no messages, so every note goes with the answer.
      const ran = madeId(cmd(app.hub, "thread.create", { project, title: `Routine run with blocks ${width}`, origin: { kind: "routine", routine: routine.id } }));
      assert.ok(ran, "the run");
      const kept = cmd(app.hub, "picture.upload", { data: PNG });
      const at = kept?.result?.output?.at ?? kept?.output?.at ?? kept?.result?.at ?? null;
      assert.ok(at, J(kept).slice(0, 300));
      const page = madeId(cmd(app.hub, "page.create", { project, title: `hero-brief ${width}.md`, kind: "markdown", content: "# Hero brief\n\nBold, and one line of words." }));
      assert.ok(page, "the page");

      const TITLE = `Pick the hero ${width}`;
      const raised = cmd(app.hub, "ask.raise", {
        thread: ran,
        title: TITLE,
        context: "The landing page needs its hero before Friday's launch.",
        blocks: [
          { kind: "media", src: at, title: "Hero", alt: "The hero picture" },
          { kind: "gallery", title: "Takes", items: [{ src: at, title: "First take" }, { src: at, title: "Second take" }] },
          { kind: "diff", path: "src/count.js", patch: PATCH },
          {
            kind: "compare",
            title: "Copy",
            items: [
              { label: "Before", block: { kind: "quote", text: "Make it bolder.", author: "Ana", url: "https://example.com/m/1" } },
              { label: "After", note: "Tighter", block: { kind: "meta", items: [{ label: "Words", value: "6" }] } },
            ],
          },
          { kind: "chart", title: "Visits", spec: { kind: "bar", labels: ["Mon", "Tue"], series: [{ name: "Visits", values: [3, 5] }] } },
          { kind: "table", spec: { columns: [{ key: "v", label: "Version" }], rows: [{ v: "1" }] } },
          { kind: "link", url: "https://example.com/brief", title: "Brief" },
          { kind: "html_view", title: "Hero", html: "<h1 style='margin:0'>Hello</h1><p>One line of words.</p>", height: 240 },
          { kind: "page", page, note: "What the hero should say" },
        ],
        parts: [
          {
            kind: "choice",
            question: "Which hero?",
            blocks: [{ kind: "quote", text: "Ship the bold one.", author: "Sam" }],
            options: [
              { id: "bold", label: "Bold", consequence: "Ships Friday.", blocks: [{ kind: "meta", items: [{ label: "Weight", value: "800" }] }] },
              { id: "calm", label: "Calm", consequence: "Ships Monday." },
            ],
          },
        ],
      });
      const ask = rows(app.hub, "ask").find((a) => a.title === TITLE && a.state === "open");
      assert.ok(ask, J(raised).slice(0, 800));
      assert.equal(ask.blocks.length, 9);

      step(`${width} the card names what the ask shows, in words`);
      await inThread(app, TITLE);
      const c = card(TITLE);
      await app.until(`!!${c}?.querySelector('.rbk-sum')`, 20_000);
      const sum = await app.run(`${c}.querySelector('.rbk-sum').textContent.trim()`);
      assert.equal(sum, "Picture, Gallery, Diff, Comparison, Chart, Table, Link, View, Deliverable, Quote, Facts");
      assert.equal(await app.run(`${orangeish}(getComputedStyle(${c}.querySelector('.rbk-sum')).backgroundColor)`), false);

      step(`${width} read in full: the ask's blocks above its parts, the part's and the option's in place`);
      await app.run(`${c}.querySelector('.rbk-sum').click()`);
      const pane = `document.querySelector(${J(`.main.akv[data-ask="${ask.id}"]`)})`;
      await app.until(`!!${pane}?.querySelector('.rbks .rbk-media .rbk-img img')?.getAttribute('src')`, 20_000);
      const order = await app.run(`[...${pane}.querySelector('.rbks').children].map((e) => [...e.classList].find((k) => k.startsWith('rbk-')) ?? e.className)`);
      assert.deepEqual(order, ["rbk-media", "rbk-gallery", "rbk-diff", "rbk-compare", "rbk-chart", "rbk-table", "rbk-link", "rbk-html", "rbk-page"]);
      assert.ok(await app.run(`${pane}.querySelector('.rbks').compareDocumentPosition(${pane}.querySelector('.aop')) & Node.DOCUMENT_POSITION_FOLLOWING`), "above the parts");
      await app.until(`!!${pane}.querySelector('.rbk-chart svg') && !!${pane}.querySelector('.rbk-table table')`);
      await app.until(`(${pane}.querySelector('.rbk-page .pgc')?.textContent ?? '').includes('Hero brief')`, 20_000);
      assert.equal(await app.run(`${pane}.querySelectorAll('.aop-list > .aop-o')[0].nextElementSibling?.querySelector('.rbk-meta dd')?.textContent.trim()`), "800", "the option's facts on its row");
      assert.equal(await app.run(`${pane}.querySelectorAll('.aop-list .rbk-meta').length`), 1, "an option without blocks shows none");
      assert.ok((await app.run(`[...${pane}.querySelectorAll('.rbk-quote blockquote')].map((q) => q.textContent).join('|')`)).includes("Ship the bold one."), "the part's quote");
      const link = await app.run(`(() => { const a = ${pane}.querySelector('a.rbk-link'); return [a.getAttribute('href'), a.getAttribute('rel'), a.getAttribute('target')]; })()`);
      assert.deepEqual(link, ["https://example.com/brief", "noreferrer", "_blank"]);
      const shown = await app.run(`[...${pane}.querySelectorAll('.rbks')].map((b) => b.innerText).join('\\n')`);
      assert.ok(!new RegExp(RAW.slice(1, -1)).test(shown), `no raw ids or hashes on screen: ${shown.match(new RegExp(RAW.slice(1, -1)))?.[0]}`);
      const quoteRule = await app.run(`getComputedStyle(${pane}.querySelector('.rbk-quote .qt')).borderLeftColor`);
      assert.equal(await app.run(`${orangeish}(${J(quoteRule)})`), false, `a quote's rule is ink: ${quoteRule}`);

      step(`${width} things compared: side by side on a wide window, one at a time on a narrow one`);
      const narrow = width < 700;
      await app.until(`!!${pane}.querySelector(${J(narrow ? ".rbk-compare .rbk-tabs" : ".rbk-compare .rbk-cmp")})`);
      if (narrow) {
        await app.run(click(`${pane}.querySelector('.rbk-compare .rbk-tabs')`, "[data-slot=tabs-tab]", "After"));
        await app.until(`(${pane}.querySelector('.rbk-compare')?.textContent ?? '').includes('Tighter')`);
      } else {
        const cols = await app.run(`[...${pane}.querySelectorAll('.rbk-cmp > .rbk-ci')].map((e) => Math.round(e.getBoundingClientRect().top))`);
        assert.equal(cols.length, 2);
        assert.equal(cols[0], cols[1], "side by side");
        await app.run(click(`${pane}.querySelector('.rbk-compare .rbk-h')`, "[data-slot=segmented-control-item]", "Tabs"));
        await app.until(`!!${pane}.querySelector('.rbk-compare .rbk-tabs')`);
      }

      step(`${width} a gallery stepped through in the Deliverable Overlay, over the ask`);
      await app.run(`${pane}.querySelector('.rbk-grid li button').click()`);
      const nav = `(document.querySelector('.dlo .dlv-sibs-n')?.textContent ?? '').trim()`;
      const titled = `(document.querySelector('.dlo .dlv-title')?.textContent ?? '').trim()`;
      await app.until(`${nav} === '1 / 2' && ${titled} === 'First take' && !!document.querySelector('.dlo .dla-img')`, 15_000);
      assert.equal(await app.run(`!!document.querySelector('.rvx')`), false, "never the legacy Review");
      await app.run(`document.querySelector('.dlo .dlv-sibs [data-step="1"]').click()`);
      await app.until(`${nav} === '2 / 2' && ${titled} === 'Second take'`);
      await app.run(`document.querySelector('.dlo .dlo-done').click()`);
      await app.until(`!document.querySelector('.dlo')`);

      step(`${width} a small page: Mobile in a narrow room and Desktop in a wider one until picked; Dark; full screen, Done and Escape`);
      const view = `${pane}.querySelector('.rbk-html .vhv')`;
      const frameOf = `${view}?.querySelector('iframe')`;
      await app.until(`!!${frameOf}`);
      await app.until(`${view}.querySelector('.vpw').getBoundingClientRect().width > 0`);
      const room = await app.run(`${view}.querySelector('.vpw').clientWidth`);
      assert.equal(await app.run(`${frameOf}.hasAttribute('data-narrow')`), room <= 560, `Mobile at first in a room 560px wide or less, Desktop in a wider one (${room}px)`);
      if (width <= 700) assert.ok(room <= 560, `a phone's room is a narrow one: ${room}`);
      await app.run(click(`${view}.querySelector('.vtb')`, "[data-slot=segmented-control-item]", "Mobile"));
      // Mobile: a phone on a stage when the room has its width and a wing to spare each side (48px), else the room's
      // whole width, edge to edge.
      await app.until(`(() => { const f = ${frameOf}; const w = ${view}.querySelector('.vpw').clientWidth; return f.hasAttribute('data-narrow') && (w >= 486 ? f.style.width === '390px' : f.style.width === '' && Math.abs(f.getBoundingClientRect().width - w) < 2); })()`);
      await app.run(click(`${view}.querySelector('.vtb')`, "[data-slot=segmented-control-item]", "Dark"));
      await app.until(`__pillFrameDoc(${frameOf}).includes('<html data-mode="dark">')`);
      // A toast up as full screen opens: it, and what the app says, stay live beside it (as beside a sheet).
      const toastBtn = `document.querySelector('.u-toast-item[data-toast="vhv-live"]:not([data-leaving]) .u-toast-a')`;
      await app.run(`__pill.toast({ id: 'vhv-live', text: 'Saved', duration: 0, action: { label: 'Open', run: () => {}, keepOpen: true } })`);
      await app.until(`!!${toastBtn}`, 5_000);
      const inertBefore = await app.run(`[...document.querySelectorAll('[inert]')].filter((e) => !e.closest('.u-toasts')).length`);
      const bodyOverflow = await app.run(`document.body.style.overflow + '|' + document.documentElement.style.overflow`);
      await app.run(`${view}.querySelector('.vtb button[aria-label="Full screen"]').click()`);
      const full = `document.querySelector('.vhv-scrim > .vhv.vfull')`;
      await app.until(`!!${full}?.querySelector('iframe') && !${pane}.querySelector('.rbk-html .vhv') && !!${pane}.querySelector('.rbk-html .vhv-spot')`);
      await sleep(300);
      const geo = await app.run(fullGeometry(full));
      assert.equal(geo.inside, false, "full screen is over the app, not inside the ask it was in");
      assert.ok(geo.w >= geo.iw - 40 && geo.h >= geo.ih - 40, `full screen fills the window: ${J(geo)}`);
      assert.ok(geo.head <= 120 && geo.barInHead, `its head is one compact block at the top: ${J(geo)}`);
      assert.ok(geo.frame >= geo.ih * 0.62, `the page fills most of the window: ${J(geo)}`);
      assert.ok(geo.doneW >= (width <= 700 ? 44 : 36) && geo.doneH >= (width <= 700 ? 44 : 36), `Done is big enough to tap: ${J(geo)}`);
      assert.ok(geo.doneRight >= geo.right - 40 && geo.doneTop <= geo.top + 60, `Done sits at the top right: ${J(geo)}`);
      assert.equal(geo.overflowX, false, `nothing runs past the window: ${J(geo)}`);
      assert.ok(geo.doneHit, `Done is what a press at its centre reaches: ${J(geo)}`);
      assert.ok(geo.doneName === "Done" && geo.doneLabel === null, `Done is named by what it says: ${J(geo)}`);
      assert.equal(geo.filler, false, "no empty title in the head");
      if (SHOTS) await app.shot(join(SHOTS, `ask-blocks-view-full-${width}.png`));
      // A modal: everything around it inert while it is open, and only that; the page's own overflow untouched.
      const around = await app.run(`(() => { const KEEP = '.u-toasts, [data-announcer], [data-ui-sdk-announcer]'; const s = document.querySelector('.vhv-scrim'); let n = s, all = true, count = 0; while (n && n !== document.body && n.parentElement) { for (const sib of n.parentElement.children) { if (sib === n || sib.tagName === 'SCRIPT' || sib.tagName === 'STYLE' || sib.matches(KEEP) || sib.querySelector(KEEP)) continue; count++; if (!sib.hasAttribute('inert')) all = false; } n = n.parentElement; } const kept = [...document.querySelectorAll(KEEP)]; return { all, count, kept: kept.length, keptLive: kept.every((k) => !k.closest('[inert]')), toasts: !!document.querySelector('.u-toasts'), announcer: !!document.querySelector('[data-announcer]'), pane: !!${pane}.closest('[inert]'), scrim: !!s.closest('[inert]'), overflow: document.body.style.overflow + '|' + document.documentElement.style.overflow }; })()`);
      assert.ok(around.all && around.count > 0 && around.pane && !around.scrim, `what is under full screen is inert: ${J(around)}`);
      assert.ok(around.toasts && around.announcer && around.keptLive, `the toasts and the announcer stay live: ${J(around)}`);
      // Escape in the toast is the toast's: full screen stays.
      await app.run(`${toastBtn}.focus()`);
      await app.run(`document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))`);
      await sleep(300);
      assert.equal(await app.run(`!!${full}`), true, "Escape in a toast leaves full screen open");
      assert.equal(around.overflow, `${bodyOverflow}`, "the body's overflow is the app's own (app.css), not set by hand");
      await app.run(`${full}.querySelector('.vhv-close').click()`);
      await app.until(`!document.querySelector('.vhv.vfull') && !!${frameOf}`);
      assert.equal(await app.run(`!!${pane} && !${pane}.querySelector('.rbk-html .vgo')`), true, "Done leaves full screen; the view is not closed");
      await app.until(`document.activeElement === ${view}.querySelector('.vtb button[aria-label="Full screen"]')`, 5_000);
      assert.equal(await app.run(`[...document.querySelectorAll('[inert]')].filter((e) => !e.closest('.u-toasts')).length`), inertBefore, "what was made inert is free again");
      assert.equal(await app.run(`!!${pane}.closest('[inert]')`), false, "the ask takes presses again");
      await app.run(`${view}.querySelector('.vtb button[aria-label="Full screen"]').click()`);
      await app.until(`!!${full}?.querySelector('iframe')`);
      await app.run(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
      await app.until(`!document.querySelector('.vhv.vfull') && !!${frameOf}`);
      await sleep(300);
      assert.equal(await app.run(`!!document.querySelector(${J(`.main.akv[data-ask="${ask.id}"]`)})`), true, "Escape leaves full screen and leaves the ask open");
      assert.equal(await app.run(`document.body.style.overflow + '|' + document.documentElement.style.overflow`), bodyOverflow, "the page's overflow as it was");

      step(`${width} a note on the page written in full screen: Escape cancels a Pick first, never takes words typed, and the words go back inline`);
      const escAt = (el) => app.run(`(${el} ?? document).dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))`);
      const noteBtn = `${full}?.querySelector('.vpk .lk')`;
      await app.run(`${view}.querySelector('.vtb button[aria-label="Full screen"]').click()`);
      await app.until(`!!${full}?.querySelector('iframe') && document.activeElement === ${full}.querySelector('.vhv-close')`, 5_000);
      await app.run(`${noteBtn}.click()`);
      await app.until(`${noteBtn}.getAttribute('aria-pressed') === 'true'`);
      await escAt("null");
      await app.until(`${noteBtn}?.getAttribute('aria-pressed') === 'false'`);
      assert.equal(await app.run(`!!${full}`), true, "Escape while picking cancels the Pick; full screen stays");
      await app.run(`${noteBtn}.click()`);
      await app.until(`${noteBtn}.getAttribute('aria-pressed') === 'true'`);
      await sleep(300);
      // The heading picked in the view's own page (a sandboxed frame runs as a target of its own): a click in every
      // view page there is, as only the one picking answers, and only the one shown is heard.
      await inViewFrames(app, `(() => { const h = document.querySelector('h1'); if (h) h.click(); return !!h; })()`);
      await app.until(`!!${full}.querySelector('.cmb textarea')`, 10_000);
      const box = `${full}.querySelector('.cmb textarea')`;
      await app.run(`${box}.focus()`);
      await app.run(typeInto(box, "Make the hero bigger"));
      await escAt(box);
      await sleep(300);
      assert.equal(await app.run(`!!${full} && ${box}?.value`), "Make the hero bigger", "Escape in a note being written keeps the words and full screen");
      // Light, beside Done: the page drawn again in the other theme, the note and its words kept.
      await app.run(click(`${full}.querySelector('.vtb')`, "[data-slot=segmented-control-item]", "Light"));
      await app.until(`__pillFrameDoc(${full}.querySelector('iframe')).includes('<html data-mode="light">')`);
      await sleep(200);
      assert.equal(await app.run(`${box}?.value`), "Make the hero bigger", "Light or Dark keeps the note and its words");
      await app.run(`${full}.querySelector('.vhv-close').click()`);
      await app.until(`!document.querySelector('.vhv.vfull') && !!${view}?.querySelector('.cmb textarea')`);
      assert.equal(await app.run(`${view}.querySelector('.cmb textarea').value`), "Make the hero bigger", "the note and its words go back inline");
      await app.until(`document.activeElement === ${view}.querySelector('.cmb textarea')`, 5_000);
      await app.run(`${view}.querySelector('.vtb button[aria-label="Full screen"]').click()`);
      await app.until(`!!${full}?.querySelector('.cmb textarea')`);
      assert.equal(await app.run(`${box}.value`), "Make the hero bigger", "and into full screen again");
      await app.until(`document.activeElement === ${box}`, 5_000);
      await app.run(typeInto(box, ""));
      await escAt(box);
      await app.until(`!${full}?.querySelector('.cmb')`);
      assert.equal(await app.run(`!!${full}`), true, "Escape in an empty note closes the note alone");
      if (width > 700) {
        // A selection dragged out of the view onto the backdrop never leaves; a press on the backdrop does.
        const pts = await app.run(`(() => { const s = document.querySelector('.vhv-scrim').getBoundingClientRect(); const h = ${full}.querySelector(':scope > .vh').getBoundingClientRect(); const out = { x: Math.round(s.left + 6), y: Math.round(s.top + 6) }; const hit = document.elementFromPoint(out.x, out.y); return { in: { x: Math.round(h.left + 6), y: Math.round(h.top + h.height / 2) }, out, backdrop: hit === document.querySelector('.vhv-scrim') }; })()`);
        assert.ok(pts.backdrop, `the backdrop is there to press: ${J(pts)}`);
        await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...pts.in });
        await app.send("Input.dispatchMouseEvent", { type: "mousePressed", ...pts.in, button: "left", clickCount: 1 });
        await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...pts.out, button: "left", buttons: 1 });
        await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", ...pts.out, button: "left", clickCount: 1 });
        await sleep(300);
        assert.equal(await app.run(`!!${full}`), true, "a drag from inside onto the backdrop keeps full screen");
        await app.send("Input.dispatchMouseEvent", { type: "mousePressed", ...pts.out, button: "left", clickCount: 1 });
        await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", ...pts.out, button: "left", clickCount: 1 });
        await app.until(`!document.querySelector('.vhv.vfull') && !!${frameOf}`);
      } else {
        await escAt("null");
        await app.until(`!document.querySelector('.vhv.vfull') && !!${frameOf}`);
      }
      assert.equal(await app.run(`!!${view}.querySelector('.cmb')`), false, "the note closed stays closed");

      step(`${width} a patch, split, and a note on one of its lines by the file's own number`);
      const diff = `${pane}.querySelector('.rbk-diff')`;
      await app.until(`(() => { const t = ${deepText(`${pane}.querySelector('.rbk-diff .pz-d')`)}; return t.includes('--n;') && t.includes('++n;') && t.includes('return n;'); })()`, 15_000);
      const numbers = await app.run(deepNumbers(`${pane}.querySelector('.rbk-diff .pz-d')`));
      assert.ok(numbers.includes("52") && numbers.includes("103"), `drawn with the file's own line numbers: ${J(numbers).slice(0, 300)}`);
      await app.run(click(`${diff}.querySelector('.rbk-h')`, "[data-slot=segmented-control-item]", "Split"));
      await app.until(`${diff}.querySelector('.rbk-h [data-slot=segmented-control-item][aria-checked=true], .rbk-h [data-slot=segmented-control-item][aria-pressed=true]')?.textContent.trim() === 'Split'`);
      await app.run(click(diff, ".rbk-a button", "Note on a line"));
      await app.until(`!!${diff}.querySelector('.rbk-line input')`);
      assert.equal(await app.run(`${diff}.querySelector('.rbk-line input').value`), "53", "the first line changed, by its number in the file");
      await app.until(`!!${diff}.querySelector('.cmb textarea')`);
      await app.run(typeInto(`${diff}.querySelector('.cmb textarea')`, "Return the count."));
      await app.run(typeInto(`${diff}.querySelector('.rbk-line input')`, "70"));
      await app.until(`(${diff}.querySelector('.rbk-line [role=status]')?.textContent ?? '').includes("Line 70 isn't in this change")`);
      await app.run(click(`${diff}.querySelector('.cmb')`, "button", "Add note"));
      await sleep(300);
      assert.equal(await app.run(`${diff}.querySelector('.cmb textarea')?.value`), "Return the count.", "a line not in the change takes no note; the words stay");
      await app.run(typeInto(`${diff}.querySelector('.rbk-line input')`, "103"));
      await app.until(`!${diff}.querySelector('.rbk-line [role=status]')`);
      await app.run(click(`${diff}.querySelector('.cmb')`, "button", "Add note"));
      await app.until(`[...document.querySelectorAll('.ank .ankc')].some((ch) => ch.textContent.includes('src/count.js:103'))`, 10_000);
      assert.equal(await app.run(`[...document.querySelectorAll('.ank .ankc')].some((ch) => ${new RegExp(RAW.slice(1, -1)).toString()}.test(ch.textContent))`), false, "a chip names its place in words");

      const overflow = await app.run(`(() => { const out = []; const r = ${pane}.getBoundingClientRect(); for (const e of ${pane}.querySelectorAll('.rbks > .rbk')) { const b = e.getBoundingClientRect(); if (b.width && (b.right > r.right + 0.5 || b.left < r.left - 0.5)) out.push(e.className); } return out; })()`);
      assert.deepEqual(overflow, [], `${width}: no block runs past the page`);
      assert.deepEqual(await app.run(bareControls), [], `${width}: a bare control`);
      if (SHOTS) await app.shot(join(SHOTS, `ask-blocks-${width}.png`));

      step(`${width} back on its card, Choose: the choice, and the line's note in its comment`);
      // The ask's own Back (a phone's), else the sidebar's one Back, beside which it draws none (#38479).
      await app.run(`((x) => (x ? x.click() : __pillRoute.back()))(${pane}.querySelector('.akv-x'))`);
      await app.until(`!!${c}?.querySelector('.aop-o input[value="bold"]')`);
      await app.run(`${c}.querySelector('.aop-o input[value="bold"]').click()`);
      await app.until(`!${c}.querySelector('.acts .btn.pri')?.disabled`);
      await app.run(click(c, ".acts .btn", "Choose"));
      const answer = await waitFor("chosen", () => rows(app.hub, "ask").find((a) => a.title === TITLE)?.parts?.[0]?.answer ?? null);
      assert.deepEqual(answer.value, { kind: "chosen", options: ["bold"] });
      assert.match(answer.note ?? "", /1\. src\/count\.js:103 \(after\) “return n;”: Return the count\./, J(answer));

      const errors = app.said.filter((s) => (s.level === "error" && !s.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(s.text));
      assert.deepEqual(errors, [], "no errors on the console");
    } finally {
      await app.close();
    }
  });
}

// A picture that could not be read says why, with Try again: asked, it is read again at once, with no reload and no
// wait for the line to open again.
test("a picture that could not be read offers Try again, and reads it again when asked", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  await app.listen();
  try {
    const project = app.world.projects[0];
    const routines = rows(app.hub, "routine");
    const routine = routines.find((r) => r.scope?.project === project) ?? routines[0];
    const ran = madeId(cmd(app.hub, "thread.create", { project, title: "Routine run with a missing picture", origin: { kind: "routine", routine: routine.id } }));
    assert.ok(ran, "the run");
    const TITLE = "Pick the missing hero";
    cmd(app.hub, "ask.raise", { thread: ran, title: TITLE, context: "Its picture is not there.", blocks: [{ kind: "media", src: "shots/not-there.png", title: "Hero" }], parts: [{ kind: "choice", question: "Which hero?", options: [{ id: "bold", label: "Bold", consequence: "Ships Friday." }, { id: "calm", label: "Calm", consequence: "Ships Monday." }] }] });
    assert.ok(rows(app.hub, "ask").some((a) => a.title === TITLE), "raised");
    await inThread(app, TITLE);
    const c = card(TITLE);
    await app.until(`!!${c}?.querySelector('.rbk-sum')`, 20_000);
    await app.run(`${c}.querySelector('.rbk-sum').click()`);
    const ask = rows(app.hub, "ask").find((a) => a.title === TITLE);
    const pane = `document.querySelector(${J(`.main.akv[data-ask="${ask.id}"]`)})`;
    const again = `[...(${pane}?.querySelectorAll('.rbk-media .rbk-w button.lk') ?? [])].find((b) => b.textContent.trim() === 'Try again')`;
    await app.until(`!!${again}`, 30_000);
    const said = await app.run(`${pane}.querySelector('.rbk-media .rbk-w').textContent.replace('Try again', '').trim()`);
    assert.ok(said && said !== "Loading", `why it could not be read: ${said}`);
    assert.ok(!new RegExp(RAW.slice(1, -1)).test(said), "in words, never an id");
    assert.deepEqual(await app.run(bareControls), [], "Try again is no bare control");
    // Asked: read again (the button pressed goes while it reads), said again once it fails again, all in the one line
    // that says how the read goes, which keeps the focus.
    await app.run(`(() => { window.__ta = ${again}; window.__st = ${pane}.querySelector('.rbk-media .rbk-w[role=status]'); return true; })()`);
    assert.ok(await app.run(`!!window.__st && window.__st.contains(window.__ta)`), "Try again is inside the status line");
    await app.run(`window.__ta.click()`);
    await app.until(`!window.__ta.isConnected`, 10_000);
    assert.equal(await app.run(`document.activeElement === window.__st`), true, "focus stays on the status line, not the page");
    await app.until(`!!${again} && ${again} !== window.__ta`, 30_000);
    assert.equal(await app.run(`window.__st.isConnected && window.__st.contains(${again})`), true, "the same status line says it again, with a fresh Try again");
    assert.equal(await app.run(`document.activeElement === window.__st`), true, "and the focus is still there");
    const errors = app.said.filter((s) => (s.level === "error" && !s.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(s.text));
    assert.deepEqual(errors, [], "no errors on the console");
  } finally {
    await app.close();
  }
});

// The owner's case: a desktop mockup (a rail, a top bar and two columns of cards, a whole document that styles
// `html[data-mode]`) compared in an ask, read at a computer's width with a mouse and an iPad's and a phone's with a
// finger, in Dark and Light. Inline, it has the room's width (a phone's nearly whole width), Mobile on a phone and
// Desktop wider, and Desktop in a narrow room is the desktop layout drawn smaller, never crushed. Full screen is over
// the whole app with Done at the top right, the page filling the rest, at Mobile and at Desktop. With PILL_SHOTS, each
// state's picture (and a half-size WebP beside it), its sha256 and its measures printed.
const MOCKUP = (name, accent) => `<!doctype html><html lang="en" data-mode="dark" class="mock"><head><title>${name}</title><style>
:root{--bg:#121311;--panel:#1b1c1a;--line:#2c2d2a;--ink:#f4f4f1;--ink2:#a3a49c;--acc:${accent}}
html[data-mode=light]{--bg:#f4f4f1;--panel:#ffffff;--line:#deded9;--ink:#121311;--ink2:#5a5c54}
*{box-sizing:border-box}body{margin:0;min-width:960px;background:var(--bg);color:var(--ink);font:14px/1.45 system-ui,sans-serif}
.app{display:grid;grid-template-columns:232px minmax(0,1fr);min-height:740px}
.rail{display:grid;align-content:start;gap:4px;padding:18px 14px;border-right:1px solid var(--line);background:var(--panel)}
.brand{display:flex;align-items:center;gap:10px;margin:0 6px 14px;font-weight:700}.brand i{width:22px;height:22px;border-radius:7px;background:var(--acc)}
.rail a{display:flex;align-items:center;gap:10px;padding:8px 10px;border-radius:8px;color:var(--ink2);text-decoration:none}
.rail a.on{background:color-mix(in srgb,var(--ink) 8%,transparent);color:var(--ink)}.rail a b{width:16px;height:16px;border-radius:5px;border:1.5px solid currentColor}
.top{display:flex;align-items:center;justify-content:space-between;gap:16px;height:60px;padding:0 28px;border-bottom:1px solid var(--line)}
.top h1{margin:0;font-size:18px}.search{width:280px;height:34px;padding:0 12px;border:1px solid var(--line);border-radius:9px;color:var(--ink2);line-height:32px}
.cards{display:grid;grid-template-columns:1fr 1fr;gap:16px;padding:28px}
.card{display:grid;grid-template-columns:40px minmax(0,1fr);gap:14px;padding:18px;border:1px solid var(--line);border-radius:14px;background:var(--panel)}
.card i{width:40px;height:40px;border-radius:11px;background:color-mix(in srgb,var(--acc) 22%,transparent);border:1.5px solid var(--acc)}
.card h2{margin:0 0 4px;font-size:15px}.card p{margin:0;color:var(--ink2)}
</style></head><body><div class="app"><aside class="rail"><div class="brand"><i></i>${name}</div>
<a class="on" href="#"><b></b>Overview</a><a href="#"><b></b>Threads</a><a href="#"><b></b>Outcomes</a><a href="#"><b></b>Files</a><a href="#"><b></b>Settings</a></aside>
<main><header class="top"><h1>Overview</h1><div class="search">Search everything</div></header><section class="cards">
${["Billing export", "Weekly digest", "Release notes", "Mobile dock", "Usage alerts", "Team access"].map((t, i) => `<article class="card"><i></i><div><h2>${t}</h2><p>${["Three runs waiting on review.", "Sent every Monday morning.", "Drafted, waiting on sign-off.", "Ready for the iPad pass.", "Two thresholds crossed today.", "Four people, two roles."][i]}</p></div></article>`).join("")}
</section></main></div></body></html>`;

for (const d of [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
]) {
  test(`a desktop mockup compared at ${d.width}: inline at the room's width, Desktop drawn smaller to fit, full screen over the app with Done`, async (t) => {
    const app = await openApp({ width: d.width, height: d.height, hover: !d.finger, signal: t.signal });
    await app.listen();
    const measures = [];
    try {
      const project = app.world.projects[0];
      const routines = rows(app.hub, "routine");
      const routine = routines.find((r) => r.scope?.project === project) ?? routines[0];
      const ran = madeId(cmd(app.hub, "thread.create", { project, title: `Routine run with a mockup ${d.width}`, origin: { kind: "routine", routine: routine.id } }));
      assert.ok(ran, "the run");
      const TITLE = `Pick the direction ${d.width}`;
      cmd(app.hub, "ask.raise", {
        thread: ran,
        title: TITLE,
        context: "Two directions for the overview page.",
        blocks: [
          {
            kind: "compare",
            title: "Directions",
            items: [
              { label: "Direction A", note: "Split rail and two columns of icon cards", block: { kind: "html_view", title: "Direction A", html: MOCKUP("Direction A", "#3987e5"), height: 760 } },
              { label: "Direction B", block: { kind: "html_view", title: "Direction B", html: MOCKUP("Direction B", "#1baf7a"), height: 760 } },
            ],
          },
        ],
        parts: [{ kind: "choice", question: "Which direction?", options: [{ id: "a", label: "Direction A", consequence: "Ships first." }, { id: "b", label: "Direction B", consequence: "Ships second." }] }],
      });
      const ask = rows(app.hub, "ask").find((a) => a.title === TITLE && a.state === "open");
      assert.ok(ask, "raised");
      const pane = `document.querySelector(${J(`.main.akv[data-ask="${ask.id}"]`)})`;
      const view = `${pane}?.querySelector('.rbk-compare .rbk-html .vhv')`;
      const frameOf = `${view}?.querySelector('iframe')`;
      const full = `document.querySelector('.vhv-scrim > .vhv.vfull')`;
      const pick = (scope, text) => app.run(click(`${scope}.querySelector('.vtb')`, "[data-slot=segmented-control-item]", text));
      const OVER = `document.documentElement.scrollWidth > innerWidth + 1 || (${pane}?.scrollWidth ?? 0) > (${pane}?.clientWidth ?? 0) + 1`;
      const shot = async (mode, name, extra = {}) => {
        await sleep(500);
        const m = { shot: `${d.name}-${mode === "ink" ? "dark" : "light"}-${name}`, ...extra };
        if (SHOTS) {
          const file = join(SHOTS, `${m.shot}.png`);
          await app.shot(file);
          const g = await app.send("Page.captureScreenshot", { format: "webp", quality: 40, clip: { x: 0, y: 0, width: d.width, height: d.height, scale: 0.5 } });
          writeFileSync(join(SHOTS, `${m.shot}.webp`), Buffer.from(g.data, "base64"));
          m.sha256 = createHash("sha256").update(readFileSync(file)).digest("hex").slice(0, 16);
        }
        measures.push(m);
      };
      for (const mode of ["ink", "paper"]) {
        step(`${d.name} ${mode}: the ask read in full`);
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col')`, 30_000);
        if (d.finger) {
          await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
          await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
        }
        await inThread(app, TITLE);
        const c = card(TITLE);
        await app.until(`!!${c}?.querySelector('.rbk-sum')`, 20_000);
        await app.run(`${c}.querySelector('.rbk-sum').click()`);
        await app.until(`!!${frameOf}`, 20_000);
        await app.run(`${pane}.querySelector('.rbk-compare').scrollIntoView({ block: 'start' })`);
        await app.until(`${view}.querySelector('.vpw').getBoundingClientRect().width > 0 && !!${frameOf}.style.height`);
        const look = mode === "ink" ? "dark" : "light";
        assert.ok(await app.run(`__pillFrameDoc(${frameOf}).startsWith('<!doctype html><html data-mode="${look}"><head>')`), "the mockup follows the app's theme");
        assert.equal(await app.run(`(__pillFrameDoc(${frameOf}).match(/<!doctype/gi) ?? []).length`), 1, "a whole document is not nested in a body");
        // As the frame's parser reads it: one root, in the app's theme (not the page's own `data-mode`), its other
        // attributes kept, and the app's policy and bridge before anything of the page's.
        const parsed = await app.run(`(() => { const d = new DOMParser().parseFromString(__pillFrameDoc(${frameOf}), 'text/html'); const h = [...d.head.children]; return { mode: d.documentElement.dataset.mode, cls: d.documentElement.className, lang: d.documentElement.lang, roots: d.getElementsByTagName('html').length, first: [h[0]?.getAttribute('charset'), h[1]?.getAttribute('http-equiv')], bridge: h.findIndex((e) => e.tagName === 'SCRIPT'), own: h.findIndex((e) => e.tagName === 'TITLE') }; })()`);
        assert.ok(parsed.mode === look && parsed.cls === "mock" && parsed.lang === "en" && parsed.roots === 1, `one root, in the app's theme: ${J(parsed)}`);
        assert.ok(parsed.first[0] === "utf-8" && parsed.first[1] === "Content-Security-Policy" && parsed.bridge > 1 && parsed.bridge < parsed.own, `the policy and the bridge first: ${J(parsed)}`);

        step(`${d.name} ${mode}: views compared side by side only where each column is wide enough to read`);
        const cmp = await app.run(`(() => { const f = ${pane}.querySelector('.rbk-compare'); const cs = getComputedStyle(f); return { room: Math.round(f.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight)), tabs: !!f.querySelector('.rbk-tabs'), cols: [...f.querySelectorAll('.rbk-cmp > .rbk-ci')].map((e) => Math.round(e.getBoundingClientRect().width)) }; })()`);
        if (d.width <= 700) assert.equal(cmp.tabs, true, `one at a time on a phone: ${J(cmp)}`);
        else assert.equal(cmp.tabs, (cmp.room - 12) / 2 < 400, `Tabs exactly when a column would be under 400px: ${J(cmp)}`);
        if (!cmp.tabs) assert.ok(cmp.cols.length === 2 && cmp.cols.every((w) => w >= 399), `side by side, each column readable: ${J(cmp)}`);
        measures.push({ compare: cmp });

        step(`${d.name} ${mode}: inline, at first`);
        const inline = await app.run(`(() => { const f = ${frameOf}; const r = f.getBoundingClientRect(); return { frameW: Math.round(r.width), frameH: Math.round(r.height), narrow: f.hasAttribute('data-narrow'), scale: Number(f.dataset.scale ?? 1), stage: Math.round(${view}.querySelector('.vpw').getBoundingClientRect().width) }; })()`);
        assert.equal(inline.narrow, inline.stage <= 560, `Mobile at first only in a room 560px wide or less: ${J(inline)}`);
        if (d.width <= 700) assert.equal(inline.narrow, true, `a phone's room starts at Mobile: ${J(inline)}`);
        if (d.width <= 700) assert.ok(inline.frameW >= 330, `nearly the phone's whole width: ${J(inline)}`);
        if (!inline.narrow) assert.equal(inline.scale < 1, inline.stage < 1024, `Desktop drawn smaller only in a room narrower than a desktop: ${J(inline)}`);
        assert.equal(await app.run(OVER), false, "nothing runs past the window");
        assert.deepEqual(await app.run(bareControls), [], "a bare control");
        // Step 3 QA-1: the title keeps a readable width; the toolbar takes a row of its own before it squeezes the
        // title (at 390 the title was 10.6px wide, cut to a letter or two a line).
        const head = await app.run(`(() => { const h = ${view}.querySelector('.vh'); const t = h.querySelector('.vzt').getBoundingClientRect(); const b = h.querySelector('.vtb').getBoundingClientRect(); return { head: h.clientWidth, over: h.scrollWidth > h.clientWidth + 1, title: Math.round(t.width), titleBottom: Math.round(t.bottom), barTop: Math.round(b.top), bar: Math.round(b.width) }; })()`);
        assert.ok(head.title >= 140, `the title is never crushed beside the toolbar: ${J(head)}`);
        assert.equal(head.over, false, `nothing runs past the view's head: ${J(head)}`);
        if (head.head - head.bar - 8 < 160) assert.ok(head.barTop >= head.titleBottom - 1, `the toolbar on a row of its own: ${J(head)}`);
        if (d.width <= 700) assert.ok(head.barTop >= head.titleBottom - 1, `on a phone, the toolbar wraps under the title: ${J(head)}`);
        measures.push({ head });
        // Its window is one soft panel with no edge drawn round it, the page set into it as a sheet (the same mat at
        // each side and under it, corners of its own), its tracks pills with no ring; one of things compared keeps no
        // tinted box of its own round the window.
        const win = await app.run(`(() => {
          const v = ${view}, s = getComputedStyle(v), o = v.getBoundingClientRect(), p = v.querySelector(':scope > .vpw'), r = p.getBoundingClientRect(), box = v.closest('.rbk-ci');
          const parts = [...v.querySelectorAll('.vh [data-slot=segmented-control-item]')];
          const tools = [...v.querySelectorAll('.vh .vtb .vsg, .vh .vta .lk, .vh .vta > .ib')];
          // What is painted of a tool: its box less the clear edge a finger's taller target keeps round its face.
          const face = (el) => { const b = el.getBoundingClientRect(), c = getComputedStyle(el); return [b.left + parseFloat(c.borderLeftWidth), b.right - parseFloat(c.borderRightWidth)]; };
          const clear = (c) => c === 'transparent' || /^rgba\\(.*,\\s*0\\)$/.test(c) || /\\/\\s*0\\)$/.test(c);
          return {
            edge: s.borderTopWidth, corner: s.borderTopLeftRadius, mat: [Math.round(r.left - o.left), Math.round(o.right - r.right), Math.round(o.bottom - r.bottom)], sheet: getComputedStyle(p).borderTopLeftRadius,
            line: getComputedStyle(v.querySelector(':scope > .vh')).borderBottomWidth, rings: [...parts, ...tools].map((b) => getComputedStyle(b).boxShadow).filter((x) => x !== 'none'),
            pills: [...parts, ...v.querySelectorAll('.vh .vta .lk, .vh .vta > .ib')].every((b) => ${ENDS}(b).off <= ${ROUND}),
            toned: !clear(s.backgroundColor), faces: [...v.querySelectorAll('.vh .vta .lk, .vh .vta > .ib')].every((b) => !clear(getComputedStyle(b).backgroundColor)),
            name: Math.round(v.querySelector('.vh .vzt').getBoundingClientRect().left - r.left),
            bar: [Math.round(Math.min(...tools.map((t) => face(t)[0])) - r.left), Math.round(r.right - Math.max(...tools.map((t) => face(t)[1])))],
            nested: box ? [getComputedStyle(box).paddingLeft, getComputedStyle(box).backgroundColor] : null,
          };
        })()`);
        const mat = d.width <= 700 ? 4 : 8;
        assert.deepEqual([win.edge, win.corner, win.line, win.rings, win.pills], ["0px", "12px", "0px", [], true], `a soft window: no edge, no line under its bar, pills with no ring: ${J(win)}`);
        assert.ok(win.toned && win.faces, `a tone step from the ask it stands on, Note and Full screen pills of the tracks' tone: ${J(win)}`);
        assert.deepEqual([win.mat, win.sheet], [[mat, mat, mat], `${12 - mat}px`], `the page set into its window: ${J(win)}`);
        // One left edge and one right one: the name starts where the sheet does, and the tools' line (the tracks first,
        // Full screen's face last) never runs past the sheet's two edges, ending on its right one.
        assert.ok(win.name === 0 && win.bar[0] >= 0 && win.bar[1] === 0, `the bar on the sheet's own two edges: ${J(win)}`);
        assert.ok(win.nested && win.nested[0] === "0px" && /(, 0\)|\/ 0\)|transparent)$/.test(win.nested[1]), `no box of its own round the window: ${J(win.nested)}`);
        measures.push({ window: win });
        await shot(mode, "inline", inline);

        step(`${d.name} ${mode}: inline, the other width`);
        await pick(view, inline.narrow ? "Desktop" : "Mobile");
        await app.until(`${frameOf}.hasAttribute('data-narrow') === ${!inline.narrow}`);
        await sleep(200);
        const other = await app.run(`(() => { const f = ${frameOf}; const r = f.getBoundingClientRect(); return { frameW: Math.round(r.width), frameH: Math.round(r.height), narrow: f.hasAttribute('data-narrow'), scale: Number(f.dataset.scale ?? 1), styleW: f.style.width, stage: Math.round(${view}.querySelector('.vpw').getBoundingClientRect().width) }; })()`);
        if (other.narrow) assert.ok(other.stage >= 486 ? other.styleW === "390px" : Math.abs(other.frameW - other.stage) < 2, `Mobile: a phone on its stage, or the room's whole width: ${J(other)}`);
        else {
          assert.ok(other.stage >= 1024 ? other.scale === 1 : other.scale < 1 && Math.abs(other.frameW - other.stage) < 2, `Desktop: the room's width, or a desktop's drawn smaller to it: ${J(other)}`);
          assert.equal(await app.run(`__pillFrameDoc(${frameOf}).length > 0 && ${frameOf}.style.width`), other.scale < 1 ? "1024px" : "", "a desktop's own width, drawn smaller");
        }
        assert.equal(await app.run(OVER), false, "nothing runs past the window");
        await shot(mode, `inline-${other.narrow ? "mobile" : "desktop"}`, other);

        for (const width of ["Mobile", "Desktop"]) {
          step(`${d.name} ${mode}: full screen at ${width}`);
          await pick(view, width);
          await app.until(`${frameOf}.hasAttribute('data-narrow') === ${width === "Mobile"}`);
          await app.run(`${view}.querySelector('.vtb button[aria-label="Full screen"]').click()`);
          await app.until(`!!${full}?.querySelector('iframe') && !!${full}.querySelector('iframe').style`);
          await app.until(`document.activeElement === ${full}.querySelector('.vhv-close')`, 5_000);
          await sleep(400);
          const geo = await app.run(fullGeometry(full));
          geo.scale = await app.run(`Number(${full}.querySelector('iframe').dataset.scale ?? 1)`);
          assert.equal(geo.inside, false, `over the app: ${J(geo)}`);
          assert.ok(geo.w >= geo.iw - 40 && geo.h >= geo.ih - 40, `fills the window: ${J(geo)}`);
          assert.ok(geo.head <= 120 && geo.barInHead, `a compact head: ${J(geo)}`);
          assert.ok(geo.doneW >= (d.finger ? 44 : 36) && geo.doneH >= (d.finger ? 44 : 36), `Done is big enough: ${J(geo)}`);
          assert.ok(geo.doneRight >= geo.right - 40 && geo.doneTop <= geo.top + 60, `Done at the top right: ${J(geo)}`);
          assert.equal(geo.overflowX, false, `nothing past the window: ${J(geo)}`);
          assert.ok(geo.doneHit && geo.doneName === "Done" && geo.doneLabel === null, `Done is reached at its centre, named by what it says: ${J(geo)}`);
          if (width === "Desktop") {
            // A desktop's layout whole: drawn smaller in any stage narrower than a desktop (an iPad upright), never cut at the right.
            assert.equal(geo.scale < 1, geo.stageW < 1024, `drawn smaller only in a stage narrower than a desktop: ${J(geo)}`);
            assert.ok(geo.frameRight <= geo.stageRight + 1 && (geo.scale === 1 || Math.abs(geo.frameW - geo.stageW) < 2), `the whole desktop page in the stage: ${J(geo)}`);
          }
          if (geo.scale < 1) {
            const stage = await app.run(`(() => { const s = ${full}.querySelector('.vpw'); return { h: s.clientHeight, inner: s.scrollHeight, x: s.scrollWidth > s.clientWidth + 1 }; })()`);
            assert.ok(stage.inner >= stage.h - 1 && !stage.x, `drawn smaller, it fills the stage and scrolls only down: ${J(stage)}`);
          } else assert.ok(geo.frame >= geo.ih * 0.62, `the page fills most of the window: ${J(geo)}`);
          assert.deepEqual(await app.run(bareControls), [], "a bare control");
          await shot(mode, `full-${width.toLowerCase()}`, geo);
          await app.run(`${full}.querySelector('.vhv-close').click()`);
          await app.until(`!document.querySelector('.vhv.vfull') && !!${frameOf}`);
          assert.equal(await app.run(`!${pane}.querySelector('.rbk-html .vgo')`), true, "leaving full screen does not close the view");
        }
      }
      const errors = app.said.filter((s) => (s.level === "error" && !s.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(s.text));
      assert.deepEqual(errors, [], "no errors on the console");
    } finally {
      console.log(`measures ${d.name}: ${J(measures)}`);
      await app.close();
    }
  });
}

// A mockup that flows to its room (no `min-width`, one column on a phone) read at Mobile, and two fragments read at
// Desktop in a room narrower than a desktop's: one that flows stays at the room's own width, sharp; one laid out wider
// than the room is drawn at a desktop's width, smaller. Each page is asked, inside its own frame, whether it runs past it.
const FLUID = `<!doctype html><html lang="en"><head><title>Fluid</title><style>
*{box-sizing:border-box}body{margin:0;font:15px/1.5 system-ui,sans-serif}
.top{display:flex;align-items:center;justify-content:space-between;gap:12px;padding:14px 16px;border-bottom:1px solid #8884}
.top h1{margin:0;font-size:18px}.search{padding:6px 10px;border:1px solid #8884;border-radius:8px}
.cards{display:grid;grid-template-columns:repeat(auto-fill,minmax(min(100%,220px),1fr));gap:12px;padding:16px}
.card{padding:14px;border:1px solid #8884;border-radius:12px}.card h2{margin:0 0 4px;font-size:16px}.card p{margin:0}
@media (max-width:600px){.search{display:none}}
</style></head><body id="fx" data-name="fluid"><header class="top"><h1>Overview</h1><div class="search">Search everything</div></header><section class="cards">
${["Billing export", "Weekly digest", "Release notes", "Usage alerts"].map((t) => `<article class="card"><h2>${t}</h2><p>Waiting on review, with the words wrapping as the room narrows.</p></article>`).join("")}
</section></body></html>`;
const FRAG_FLUID = `<div id="fx" data-name="frag-fluid"><h2 style="margin:0 0 6px">Weekly digest</h2><p style="margin:0">Sent every Monday morning, with what changed since the last one.</p></div>`;
const FRAG_WIDE = `<div id="fx" data-name="frag-wide" style="width:960px;display:grid;grid-template-columns:repeat(4,1fr);gap:12px">${["One", "Two", "Three", "Four"].map((t) => `<div style="padding:14px;border:1px solid #8884;border-radius:12px">${t}</div>`).join("")}</div>`;

for (const d of [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
]) {
  test(`views that flow at ${d.width}: a responsive mockup at Mobile never runs past its frame; a fluid fragment at Desktop is drawn at the room's width, a wide one smaller`, async (t) => {
    const app = await openApp({ width: d.width, height: d.height, hover: !d.finger, signal: t.signal });
    await app.listen();
    try {
      const project = app.world.projects[0];
      const routines = rows(app.hub, "routine");
      const routine = routines.find((r) => r.scope?.project === project) ?? routines[0];
      const ran = madeId(cmd(app.hub, "thread.create", { project, title: `Routine run with fluid views ${d.width}`, origin: { kind: "routine", routine: routine.id } }));
      assert.ok(ran, "the run");
      const TITLE = `Check the fluid views ${d.width}`;
      cmd(app.hub, "ask.raise", {
        thread: ran,
        title: TITLE,
        context: "Three small pages.",
        blocks: [
          { kind: "html_view", title: "Fluid", html: FLUID, height: 520 },
          { kind: "html_view", title: "Fluid fragment", html: FRAG_FLUID, height: 160 },
          { kind: "html_view", title: "Wide fragment", html: FRAG_WIDE, height: 160 },
        ],
        parts: [{ kind: "choice", question: "Good?", options: [{ id: "y", label: "Yes", consequence: "Ships." }, { id: "n", label: "No", consequence: "Waits." }] }],
      });
      const ask = rows(app.hub, "ask").find((a) => a.title === TITLE && a.state === "open");
      assert.ok(ask, "raised");
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
      if (d.finger) {
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
      }
      // What each frame last said of its width, as the app hears it: over the view's own port (viz/view.ts `linkView`),
      // never the app's window, so heard through the app's test hook.
      await app.run(`(window.__spills = new Map(), window.__pillViewHeard = (f, m) => { if (m?.t === 'width') __spills.set(f, m.spills); }, true)`);
      await inThread(app, TITLE);
      const c = card(TITLE);
      await app.until(`!!${c}?.querySelector('.rbk-sum')`, 20_000);
      await app.run(`${c}.querySelector('.rbk-sum').click()`);
      const pane = `document.querySelector(${J(`.main.akv[data-ask="${ask.id}"]`)})`;
      const viewAt = (i) => `${pane}?.querySelectorAll('.rbks > .rbk-html .vhv')[${i}]`;
      const frameAt = (i) => `${viewAt(i)}?.querySelector('iframe')`;
      await app.until(`[0, 1, 2].every((i) => !!${frameAt("i")}?.style.height && ${viewAt("i")}.querySelector('.vpw').getBoundingClientRect().width > 0)`, 20_000);
      // Picked as a person picks it: on the view in sight (a frame off screen is not drawn, so it says nothing of the
      // width it is given until it is scrolled to; the bar is just above the page, so a view picked is one in sight).
      const pickIn = async (i, text) => {
        await app.run(`${viewAt(i)}.scrollIntoView({ block: 'center' })`);
        await sleep(150);
        return app.run(click(`${viewAt(i)}.querySelector('.vtb')`, "[data-slot=segmented-control-item]", text));
      };
      const measure = (i) =>
        app.run(`(() => { const f = ${frameAt(i)}; const r = f.getBoundingClientRect(); return { frameW: Math.round(r.width), narrow: f.hasAttribute('data-narrow'), scale: Number(f.dataset.scale ?? 1), styleW: f.style.width, stage: ${viewAt(i)}.querySelector('.vpw').clientWidth, spills: __spills.get(f) ?? null }; })()`);
      /**
       * Asked inside the frame drawing `name` at `width` (the one on screen: another page of the same view, one not shown,
       * may still be listed): whether its page runs past the frame. Every page of that name is printed. The browser's 2x
       * is its launch scale (browser.mjs), so a view's frame, drawn in a process of its own, lays its page out at the
       * frame's own width (`innerWidth` 1024 in a 1024px frame): the page is found at exactly that width, never half.
       * Whether it runs past is asked against `clientWidth` (the width less any vertical scrollbar), so a sideways spill
       * narrower than a scrollbar is still caught.
       */
      const inside = async (name, width) => {
        const all = (await inViewFrames(app, `(() => { const fx = document.getElementById('fx'); if (fx?.dataset.name !== ${J(name)}) return null; const root = document.documentElement; return { name: fx.dataset.name, scrollW: root.scrollWidth, clientW: root.clientWidth, innerW: innerWidth }; })()`)).filter(Boolean);
        const shown = await app.run(`[...document.querySelectorAll('iframe.vfr')].map((f) => { const r = f.getBoundingClientRect(); return { w: f.clientWidth, rectW: Math.round(r.width), h: Math.round(r.height), style: f.style.width, in: f.closest('.rbk-html') ? 'ask' : 'other' }; })`);
        console.log(`frames ${d.name} ${name}: pages ${J(all)} drawn ${J(shown)}`);
        return all.find((x) => x.innerW === width) ?? { missing: width, all };
      };

      step(`${d.name}: the responsive mockup at Mobile`);
      if (!(await measure(0)).narrow) await pickIn(0, "Mobile");
      await app.until(`${frameAt(0)}.hasAttribute('data-narrow')`);
      await app.until(`__spills.get(${frameAt(0)}) === false`, 10_000);
      await sleep(300);
      const mobile = await measure(0);
      if (d.width <= 700) assert.ok(mobile.frameW >= 330, `nearly the phone's whole width: ${J(mobile)}`);
      else assert.ok(mobile.stage >= 486 ? mobile.styleW === "390px" : Math.abs(mobile.frameW - mobile.stage) < 2, `a phone on its stage in a room with a wing to spare each side, else the room's whole width: ${J(mobile)}`);
      const mIn = await inside("fluid", await app.run(`${frameAt(0)}.clientWidth`));
      assert.ok(mIn && mIn.scrollW <= mIn.clientW + 1, `the page never runs past its frame at Mobile: ${J(mIn)}`);
      assert.equal(mobile.spills, false, `and says so: ${J(mobile)}`);

      step(`${d.name}: a fluid fragment at Desktop`);
      if ((await measure(1)).narrow) await pickIn(1, "Desktop");
      await app.until(`!${frameAt(1)}.hasAttribute('data-narrow') && __spills.get(${frameAt(1)}) === false`, 10_000);
      await sleep(300);
      const fluid = await measure(1);
      assert.equal(fluid.scale, 1, `a fragment that fits its room is drawn at it, never smaller: ${J(fluid)}`);
      assert.ok(Math.abs(fluid.frameW - fluid.stage) < 2 && fluid.styleW === "", `the room's own width: ${J(fluid)}`);

      step(`${d.name}: a wide fragment at Desktop`);
      if ((await measure(2)).narrow) await pickIn(2, "Desktop");
      await app.until(`!${frameAt(2)}.hasAttribute('data-narrow')`);
      const room = (await measure(2)).stage;
      if (room < 1024) {
        await app.until(`!!${frameAt(2)}.dataset.scale`, 10_000);
        await sleep(500);
        const wide = await measure(2);
        assert.ok(wide.scale < 1 && wide.styleW === "1024px" && Math.abs(wide.frameW - wide.stage) < 2, `wider than its room: a desktop's width, drawn smaller: ${J(wide)}`);
        // Its page is the one laid out at a desktop's width, and its 960px fits there: drawn smaller, never cut.
        const wIn = await inside("frag-wide", 1024);
        assert.ok(wIn && !wIn.missing, `the wide page is the one drawn at a desktop's width: ${J(wIn)}`);
        assert.ok(wIn.scrollW <= wIn.clientW + 1, `the wide page fits its desktop-width frame: ${J(wIn)}`);
      } else assert.equal((await measure(2)).scale, 1, "a desktop's room: drawn at it");
      assert.equal(await app.run(`document.documentElement.scrollWidth > innerWidth + 1 || ${pane}.scrollWidth > ${pane}.clientWidth + 1`), false, "nothing runs past the window");
      const errors = app.said.filter((s) => (s.level === "error" && !s.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(s.text));
      assert.deepEqual(errors, [], "no errors on the console");
    } finally {
      await app.close();
    }
  });
}

// #37192: an ask comparing two phone captures under long tab labels, and a gallery of them, every one a kept file named
// by its id alone (`pill-att://att_…`, no type said), as `ask_01MAA0H6AGPXAER7DQGAXP0N37` was raised. The comparison
// stays inside the screen at every width (its tab strip scrolls sideways inside it, never the page), and every capture
// is drawn: told a picture by its bytes, never "This file can't be shown here.". Phone and tablet with a finger, desktop
// with a mouse, Dark and Light; with PILL_SHOTS, one picture of each.
{
  /** A PNG of `w`×`h`, drawn as a phone capture: a ground, a bar along its foot, and a card above that (`tone` 0 or 1). */
  const capture = (w, h, tone) => {
    const crcTable = Array.from({ length: 256 }, (_, n) => {
      let c = n;
      for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
      return c >>> 0;
    });
    const crc = (buf) => {
      let c = 0xffffffff;
      for (const b of buf) c = crcTable[(c ^ b) & 0xff] ^ (c >>> 8);
      return (c ^ 0xffffffff) >>> 0;
    };
    const chunk = (type, data) => {
      const len = Buffer.alloc(4);
      len.writeUInt32BE(data.length);
      const body = Buffer.concat([Buffer.from(type, "latin1"), data]);
      const sum = Buffer.alloc(4);
      sum.writeUInt32BE(crc(body));
      return Buffer.concat([len, body, sum]);
    };
    const ground = tone ? [24, 24, 27] : [245, 245, 247];
    const panel = tone ? [44, 44, 48] : [255, 255, 255];
    const ink = tone ? [120, 120, 128] : [200, 200, 206];
    const raw = Buffer.alloc((w * 3 + 1) * h);
    for (let y = 0; y < h; y++) {
      raw[y * (w * 3 + 1)] = 0;
      for (let x = 0; x < w; x++) {
        const bar = y > h * 0.9;
        const card = y > h * 0.62 && y < h * 0.86 && x > w * 0.06 && x < w * 0.94;
        const line = card && (Math.abs(y - h * 0.68) < 4 || Math.abs(y - h * 0.73) < 3) && x < w * 0.7;
        const c = line ? ink : card || bar ? panel : ground;
        raw.set(c, y * (w * 3 + 1) + 1 + x * 3);
      }
    }
    const head = Buffer.alloc(13);
    head.writeUInt32BE(w, 0);
    head.writeUInt32BE(h, 4);
    head.set([8, 2, 0, 0, 0], 8);
    return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), chunk("IHDR", head), chunk("IDAT", zlibDeflate(raw)), chunk("IEND", Buffer.alloc(0))]).toString("base64");
  };
  /** A one-page PDF, its cross-reference table at the offsets it says. */
  const pdf = () => {
    const objs = ["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [3 0 R] /Count 1 >>", "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>"];
    let out = "%PDF-1.4\n";
    const at = [];
    objs.forEach((o, i) => {
      at.push(out.length);
      out += `${i + 1} 0 obj\n${o}\nendobj\n`;
    });
    const xref = out.length;
    out += `xref\n0 ${objs.length + 1}\n0000000000 65535 f \n${at.map((n) => `${String(n).padStart(10, "0")} 00000 n \n`).join("")}`;
    out += `trailer\n<< /Size ${objs.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
    return Buffer.from(out, "latin1").toString("base64");
  };
  /** A tenth of a second of a 440 Hz tone: 8 kHz, 16-bit, mono WAV. */
  const wav = () => {
    const n = 800;
    const b = Buffer.alloc(44 + n * 2);
    b.write("RIFF", 0, "latin1");
    b.writeUInt32LE(36 + n * 2, 4);
    b.write("WAVEfmt ", 8, "latin1");
    b.writeUInt32LE(16, 16);
    b.writeUInt16LE(1, 20);
    b.writeUInt16LE(1, 22);
    b.writeUInt32LE(8000, 24);
    b.writeUInt32LE(16000, 28);
    b.writeUInt16LE(2, 32);
    b.writeUInt16LE(16, 34);
    b.write("data", 36, "latin1");
    b.writeUInt32LE(n * 2, 40);
    for (let i = 0; i < n; i++) b.writeInt16LE(Math.round(Math.sin((2 * Math.PI * 440 * i) / 8000) * 8000), 44 + i * 2);
    return b.toString("base64");
  };
  const PHONE = 600;
  const FAIL = "This file can't be shown here.";
  const ASK_TITLE = "Visual Sign-Off: Phone 'Updating the hub…' Card Placement Under Native Keyboard Bar";
  const LABELS = ["Phone Dark — Dock visible (unchanged)", "Phone Dark — Native keyboard bar (updated)"];

  test("a comparison of bare pill-att:// captures under long tab labels: inside the screen and drawn, at 390, 834 and 1440, Dark and Light", async (t) => {
    const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
    await app.listen();
    let touched = false;
    const setSize = async (width, height) => {
      const touch = width < 1440;
      if (!touch && touched) {
        await app.renew();
        touched = false;
      }
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: width <= PHONE });
      if (touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      touched ||= touch;
      const media = touch ? "(pointer: coarse)" : "(pointer: fine)";
      await app.until(`innerWidth === ${width} && matchMedia(${J(media)}).matches`, 15_000);
    };
    const setMode = async (mode) => {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}#/` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.pd')`, 30_000);
    };
    try {
      const project = app.world.projects[0];
      step("two captures and a third, uploaded as the member's own files: kept, named by their ids alone");
      const ids = [];
      for (const [i, tone] of [[0, 1], [1, 1], [2, 0]]) {
        const data = capture(390, 844, tone);
        const up = await app.run(`__pill.the().send("attachment.upload", { data: ${J(data)}, name: ${J(`capture-${i}.png`)} }).answer`);
        const id = J(up).match(/att_[0-9A-HJKMNP-TV-Z]{26}/)?.[0];
        assert.ok(id, `uploaded: ${J(up).slice(0, 300)}`);
        ids.push(id);
      }
      // A PDF and a recording, named by their ids alone too: no drawable copy, so told by their bytes (`attachment.file`).
      const keep = async (data, name) => {
        const up = await app.run(`__pill.the().send("attachment.upload", { data: ${J(data)}, name: ${J(name)} }).answer`);
        const id = J(up).match(/att_[0-9A-HJKMNP-TV-Z]{26}/)?.[0];
        assert.ok(id, `uploaded ${name}: ${J(up).slice(0, 300)}`);
        return id;
      };
      const pdfId = await keep(pdf(), "brief.pdf");
      const wavId = await keep(wav(), "voice-note.wav");
      // A routine's run, as the review blocks above are raised on: its asker's work, so the member's own files show in it.
      const routines = rows(app.hub, "routine");
      const routine = routines.find((r) => r.scope?.project === project) ?? routines[0];
      assert.ok(routine, "the seed has a routine");
      const thread = madeId(cmd(app.hub, "thread.create", { project, title: "Keyboard bar sign-off run", origin: { kind: "routine", routine: routine.id } }));
      assert.ok(thread, "the run");
      const att = (id) => `pill-att://${id}`;
      // The hub's own words when it refuses, never only "Command failed".
      const raiseOrSay = (args) => {
        try {
          return cmd(app.hub, "ask.raise", args);
        } catch (e) {
          throw new Error(`ask.raise refused: ${String(e.stdout ?? "")}${String(e.stderr ?? "")}`.slice(0, 2000));
        }
      };
      const raised = raiseOrSay({
        thread,
        title: ASK_TITLE,
        context: "The card that says the hub is updating sits under the phone's native keyboard bar.",
        blocks: [
          { kind: "compare", title: "Before and after", layout: "tabs", items: LABELS.map((label, i) => ({ label, block: { kind: "media", src: att(ids[i]), title: label } })) },
          { kind: "compare", title: "Side by side", items: LABELS.map((label, i) => ({ label, block: { kind: "media", src: att(ids[i]) } })) },
          { kind: "gallery", title: "Every capture", items: ids.map((id, i) => ({ src: att(id), title: `Capture ${i + 1}` })) },
          { kind: "media", src: att(pdfId), title: "Placement brief" },
          { kind: "media", src: att(wavId), title: "Voice note" },
        ],
        parts: [{ kind: "choice", question: "Ship the updated placement?", options: [{ id: "ship", label: "Ship it", consequence: "It goes out in the next release." }, { id: "hold", label: "Hold", consequence: "It waits for another round." }] }],
      });
      const ask = rows(app.hub, "ask").find((a) => a.title === ASK_TITLE && a.state === "open");
      assert.ok(ask, J(raised).slice(0, 800));
      const pane = `document.querySelector(${J(`.main.akv[data-ask="${ask.id}"]`)})`;

      for (const [width, height] of [
        [390, 844],
        [834, 1194],
        [1440, 900],
      ]) {
        for (const mode of ["ink", "paper"]) {
          const at = `${width} ${mode === "ink" ? "Dark" : "Light"}`;
          await setSize(width, height);
          await setMode(mode);
          step(`${at}: the ask on its own screen`);
          await app.run(`__pill.go({ project: null, screen: { kind: "needs", ask: ${J(ask.id)} } })`);
          await app.until(`!!${pane}?.querySelector('.rbk-compare')`, 30_000);
          // Every capture drawn, in both comparisons (the one in Tabs shows its first) and the gallery.
          await app.until(`(() => { const imgs = [...${pane}.querySelectorAll('.rbk-img img')]; return imgs.length >= 5 && imgs.every((i) => i.complete && i.naturalWidth > 0); })()`, 30_000);
          await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
          const m = await app.run(`(() => {
            const p = ${pane};
            const doc = document.documentElement;
            const cmps = [...p.querySelectorAll('.rbk-compare')].map((c) => Math.round(c.getBoundingClientRect().right));
            const tabs = p.querySelector('.rbk-compare .rbk-tabs');
            const tab = tabs?.querySelector('[data-slot=tabs-tab]');
            const att = [...p.querySelectorAll('.rbk-img img')].map((i) => [i.complete, i.naturalWidth]);
            return { sw: doc.scrollWidth, cw: doc.clientWidth, vw: innerWidth, cmps, fail: p.innerText.includes(${J(FAIL)}),
              tabsRight: tabs ? Math.round(tabs.getBoundingClientRect().right) : null, cmpRight: Math.round(p.querySelector('.rbk-compare').getBoundingClientRect().right),
              tabsScroll: tabs ? tabs.scrollWidth > tabs.clientWidth : null, tabH: tab ? Math.round(tab.getBoundingClientRect().height) : null, att,
              tabsOverflow: tabs ? getComputedStyle(tabs).overflowX : null };
          })()`);
          assert.ok(m.sw <= m.cw, `${at}: the page never scrolls sideways (${m.sw} > ${m.cw})`);
          for (const r of m.cmps) assert.ok(r <= m.vw, `${at}: a comparison inside the screen (right ${r} > ${m.vw})`);
          assert.equal(m.fail, false, `${at}: every capture shown`);
          assert.ok(m.att.every(([c, w]) => c && w > 0), `${at}: every capture drawn ${J(m.att)}`);
          assert.ok(m.tabsRight !== null && m.tabsRight <= m.cmpRight, `${at}: the tab strip inside its comparison (${m.tabsRight} > ${m.cmpRight})`);
          assert.equal(m.tabsOverflow, "auto", `${at}: long labels scroll inside the strip`);
          if (width < 1440) assert.ok(m.tabH >= 44, `${at}: a finger's 44px on a tab (${m.tabH})`);
          if (width <= PHONE) assert.equal(m.tabsScroll, true, `${at}: the labels run past a phone's width, so the strip scrolls`);
          // The second tab, reached and drawn.
          await app.run(`[...${pane}.querySelectorAll('.rbk-compare .rbk-tabs [data-slot=tabs-tab]')].find((t) => t.textContent.trim() === ${J(LABELS[1])}).click()`);
          await app.until(`(() => { const i = [...${pane}.querySelector('.rbk-compare').querySelectorAll('.rbk-ci .rbk-img img')].find((x) => x.alt === ${J(LABELS[1])}); return !!i && i.complete && i.naturalWidth > 0; })()`, 15_000);
          assert.ok(await app.run(`document.documentElement.scrollWidth <= document.documentElement.clientWidth`), `${at}: still inside once the second tab shows`);
          if (SHOTS) {
            await app.run(`(() => { ${pane}.querySelector('.rbk-compare').scrollIntoView({ block: 'start' }); return true; })()`);
            await app.run(`new Promise((r) => setTimeout(r, 300))`);
            await app.shot(join(SHOTS, `ask-compare-att-${width}-${mode === "ink" ? "dark" : "light"}.png`));
          }
        }
      }

      step("a bare pill-att:// PDF is told by its first piece and opens as a PDF; a bare pill-att:// recording plays");
      await app.until(`(() => { const b = ${pane}.querySelector('.rbk-media .rbk-pdf'); return !!b && !b.disabled && b.getClientRects().length > 0; })()`, 30_000);
      await app.until(`!!${pane}.querySelector('.rbk-media audio.rbk-au[src^="blob:"]')`, 30_000);
      assert.equal(await app.run(`${pane}.innerText.includes(${J(FAIL)})`), false, "the PDF and the recording shown");
      await app.run(`${pane}.querySelector('.rbk-media .rbk-pdf').click()`);
      await app.until(`!!document.querySelector('.dlo .dla-pdf')`, 30_000);
      await app.run(`document.querySelector('.dlo .dlo-done').click()`);
      await app.until(`!document.querySelector('.dlo')`);

      step("a bare pill-att:// capture opens full size in the Deliverable Overlay, from the bytes already drawn");
      await app.run(`${pane}.querySelector('.rbk-grid li button').click()`);
      await app.until(`!!document.querySelector('.dlo .dla-img')`, 15_000);
      assert.equal(await app.run(`(document.querySelector('.dlo .dlv-sibs-n')?.textContent ?? '').trim()`), "1 / 3");
      await app.run(`document.querySelector('.dlo .dlo-done').click()`);
      await app.until(`!document.querySelector('.dlo')`);

      step("the ask read in full from its thread: inside the screen and drawn too");
      await inThread(app, ASK_TITLE);
      const c = card(ASK_TITLE);
      await app.until(`!!${c}?.querySelector('.rbk-sum')`, 20_000);
      await app.run(`${c}.querySelector('.rbk-sum').click()`);
      const rd = `document.querySelector(${J(`.main.akv[data-ask="${ask.id}"]`)})`;
      await app.until(`(() => { const imgs = [...(${rd}?.querySelectorAll('.rbk-img img') ?? [])]; return imgs.length >= 5 && imgs.every((i) => i.complete && i.naturalWidth > 0); })()`, 30_000);
      const side = await app.run(`(() => { const p = ${rd}; return { fail: p.innerText.includes(${J(FAIL)}), sw: document.documentElement.scrollWidth, cw: document.documentElement.clientWidth, right: Math.max(...[...p.querySelectorAll('.rbk-compare')].map((c) => c.getBoundingClientRect().right)), pr: p.getBoundingClientRect().right }; })()`);
      assert.equal(side.fail, false, "every capture shown, opened from the thread");
      assert.ok(side.sw <= side.cw && side.right <= side.pr + 0.5, `inside its pane ${J(side)}`);
    } finally {
      await app.close();
    }
  });
}

/** A PNG of `w`×`h`, a soft diagonal of two inks: a real picture to draw in a tile, made here (zlib, no image tools). */
function gradientPng(w, h, from, to) {
  const { deflateSync } = process.getBuiltinModule("node:zlib");
  const table = Array.from({ length: 256 }, (_, n) => {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    return c >>> 0;
  });
  const crc = (buf) => {
    let c = 0xffffffff;
    for (const b of buf) c = table[(c ^ b) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  const chunk = (type, data) => {
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length);
    const body = Buffer.concat([Buffer.from(type, "ascii"), data]);
    const sum = Buffer.alloc(4);
    sum.writeUInt32BE(crc(body));
    return Buffer.concat([len, body, sum]);
  };
  const raw = Buffer.alloc((w * 3 + 1) * h);
  for (let y = 0; y < h; y++) {
    raw[y * (w * 3 + 1)] = 0;
    for (let x = 0; x < w; x++) {
      const t = (x / w + y / h) / 2;
      for (let i = 0; i < 3; i++) raw[y * (w * 3 + 1) + 1 + x * 3 + i] = Math.round(from[i] + (to[i] - from[i]) * t);
    }
  }
  const head = Buffer.alloc(13);
  head.writeUInt32BE(w, 0);
  head.writeUInt32BE(h, 4);
  head[8] = 8;
  head[9] = 2;
  return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), chunk("IHDR", head), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]);
}

const LOGO_SVG = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 240"><rect width="320" height="240" fill="#e9e4dc"/><rect x="96" y="84" width="128" height="72" rx="36" fill="#2b2622"/><circle cx="132" cy="120" r="18" fill="#e9e4dc"/></svg>`;

// The owner's case: an ask's gallery of screenshots a thread kept with it (`pill-att://`, as the hub now keeps them),
// beside one the hub no longer keeps and one on a machine that cannot be read. The pictures and the SVG drawn in their
// 4:3 tiles; the others the same 4:3, in their two words with Try again (a finger's size on a touch screen), never a
// path or an OS error, never running past the tile. At a computer's width with a mouse and an iPad's and a phone's with
// a finger, in Dark and Light; with PILL_SHOTS, each drawn.
for (const d of [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
]) {
  test(`kept gallery media at ${d.width}: pictures and an SVG drawn, the unavailable in clean 4:3 tiles`, async (t) => {
    const app = await openApp({ width: d.width, height: d.height, hover: !d.finger, signal: t.signal });
    await app.listen();
    try {
      const project = app.world.projects[0];
      const routines = rows(app.hub, "routine");
      const routine = routines.find((r) => r.scope?.project === project) ?? routines[0];
      const ran = madeId(cmd(app.hub, "thread.create", { project, title: `Routine run with kept shots ${d.width}`, origin: { kind: "routine", routine: routine.id } }));
      assert.ok(ran, "the run");
      const keep = (name, mime, bytes) => {
        const out = J(cmd(app.hub, "attachment.upload", { name, mime, data: Buffer.from(bytes).toString("base64") }));
        const id = out.match(/att_[0-9A-HJKMNP-TV-Z]{26}/)?.[0];
        assert.ok(id, out.slice(0, 400));
        return `pill-att://${id}`;
      };
      const form = keep("002-ink-desk-form-card-filled.png", "image/png", gradientPng(640, 480, [43, 38, 34], [196, 184, 168]));
      const hero = keep("003-hero.png", "image/png", gradientPng(640, 480, [233, 228, 220], [120, 110, 100]));
      const logo = keep("logo.svg", "image/svg+xml", LOGO_SVG);
      // Kept as the ask is raised (the hub refuses an ask naming one it does not keep), and gone after it.
      const lost = keep("005-lost.png", "image/png", gradientPng(320, 240, [90, 80, 70], [20, 30, 40]));
      const TITLE = `Check the step 4b shots ${d.width}`;
      cmd(app.hub, "ask.raise", {
        thread: ran,
        title: TITLE,
        context: "The form card, filled, in both themes.",
        blocks: [
          {
            kind: "gallery",
            title: "Step 4b",
            items: [
              { src: form, title: "Form card, filled", mime: "image/png", media_kind: "image" },
              { src: hero, title: "Hero", mime: "image/png", media_kind: "image" },
              { src: logo, title: "Logo", mime: "image/svg+xml", media_kind: "image" },
              { src: lost, title: "Gone from the hub", mime: "image/png", media_kind: "image" },
              { src: "/workspace/vc3-shots-4b/vc3-step4b-shots/004-not-there.png", title: "On a sandbox", media_kind: "image" },
            ],
          },
        ],
        parts: [{ kind: "choice", question: "Ship these?", options: [{ id: "y", label: "Ship", consequence: "Ships." }, { id: "n", label: "Redo", consequence: "Waits." }] }],
      });
      const ask = rows(app.hub, "ask").find((a) => a.title === TITLE && a.state === "open");
      assert.ok(ask, "raised");
      rmSync(resolve(app.hub, "uploads/.index", `${lost.slice("pill-att://".length)}.json`));
      const pane = `document.querySelector(${J(`.main.akv[data-ask="${ask.id}"]`)})`;
      const grid = `${pane}?.querySelector('.rbk-gallery .rbk-grid')`;
      for (const mode of ["ink", "paper"]) {
        const look = mode === "ink" ? "dark" : "light";
        step(`${d.name} ${look}: the gallery read in full`);
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col')`, 30_000);
        if (d.finger) {
          await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
          await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
        }
        await inThread(app, TITLE);
        const c = card(TITLE);
        await app.until(`!!${c}?.querySelector('.rbk-sum')`, 20_000);
        await app.run(`${c}.querySelector('.rbk-sum').click()`);
        await app.until(`${grid}?.querySelectorAll('li').length === 5`, 20_000);
        await app.run(`${grid}.scrollIntoView({ block: 'center' })`);
        // Three drawn, two said in words with Try again.
        await app.until(`[...${grid}.querySelectorAll('li')].slice(0, 3).every((li) => li.querySelector('img')?.complete && li.querySelector('img').naturalWidth > 0)`, 30_000);
        await app.until(`[...${grid}.querySelectorAll('li')].slice(3).every((li) => !!li.querySelector('.rbk-w button.lk'))`, 30_000);
        const tiles = await app.run(`[...${grid}.querySelectorAll('li')].map((li) => { const t = li.querySelector('.rbk-img, .rbk-w'); const r = t.getBoundingClientRect(); const w = li.querySelector('.rbk-w'); const b = w?.querySelector('button.lk'); return { w: Math.round(r.width), h: Math.round(r.height), top: Math.round(r.top), said: w ? w.textContent.replace('Try again', '').trim() : null, src: li.querySelector('img')?.getAttribute('src')?.slice(0, 5) ?? null, over: w ? w.scrollHeight > w.clientHeight + 1 || w.scrollWidth > w.clientWidth + 1 : false, tap: b ? Math.round(b.getBoundingClientRect().height) : null }; })`);
        step(`${d.name} ${look}: ${J(tiles)}`);
        const [first] = tiles;
        for (const t of tiles) {
          assert.ok(Math.abs(t.w - first.w) <= 1 && Math.abs(t.h - first.h) <= 1, `every tile the same size: ${J(tiles)}`);
          assert.ok(Math.abs(t.h - (t.w * 3) / 4) <= 2, `4:3: ${J(t)}`);
          assert.equal(t.over, false, `nothing runs past its tile: ${J(t)}`);
        }
        assert.equal(tiles[2].src, "data:", "the SVG drawn from a data: address, never blob:");
        for (const t of tiles.slice(3)) {
          assert.ok(["Preview unavailable", "Source offline"].includes(t.said), `in two words: ${t.said}`);
          if (d.finger) assert.ok(t.tap >= 44, `Try again a finger's size: ${t.tap}`);
        }
        assert.equal(tiles[3].said, "Preview unavailable", "one the hub keeps no more");
        // At a larger text size a tile grows rather than cut Try again off, and never runs past its column.
        await app.run(`(() => { const s = document.createElement('style'); s.id = '__big'; s.textContent = '.rbk-grid .rbk-w{font-size:22px !important;line-height:30px !important}'; document.head.append(s); return true; })()`);
        await sleep(100);
        const big = await app.run(`[...${grid}.querySelectorAll('li .rbk-w')].map((w) => { const r = w.getBoundingClientRect(); const b = w.querySelector('button.lk').getBoundingClientRect(); return { inside: b.top >= r.top - 0.5 && b.bottom <= r.bottom + 0.5 && b.left >= r.left - 0.5 && b.right <= r.right + 0.5, wide: w.scrollWidth <= w.clientWidth + 1, col: Math.round(r.width) }; })`);
        assert.ok(big.every((t) => t.inside && t.wide && Math.abs(t.col - first.w) <= 1), `Try again whole at a larger text size: ${J(big)}`);
        await app.run(`document.getElementById('__big')?.remove()`);
        const shown = await app.run(`${pane}.querySelector('.rbk-gallery').innerText`);
        assert.ok(!/\/workspace|\/Users|\/Volumes|os error|No such file/i.test(shown), `no path or OS error on screen: ${shown}`);
        assert.ok(!new RegExp(RAW.slice(1, -1)).test(shown), "no raw ids");
        assert.equal(await app.run(`document.documentElement.scrollWidth > innerWidth + 1`), false, "nothing runs past the window");
        assert.deepEqual(await app.run(bareControls), [], "no bare control");
        if (SHOTS) {
          await sleep(400);
          await app.shot(join(SHOTS, `ask-media-gallery-${d.name}-${look}.png`));
        }
        if (mode === "ink") {
          step(`${d.name}: a kept picture opened full size`);
          await app.run(`${grid}.querySelector('li .rbk-img').click()`);
          const nav = `(document.querySelector('.dlo .dlv-sibs-n')?.textContent ?? '').trim()`;
          await app.until(`${nav} === '1 / 5' && !!document.querySelector('.dlo .dla-img')`, 20_000);
          if (SHOTS) {
            await sleep(500);
            await app.shot(join(SHOTS, `ask-media-gallery-${d.name}-${look}-open.png`));
          }
          await app.run(`document.querySelector('.dlo .dlo-done').click()`);
          await app.until(`!document.querySelector('.dlo')`);
        }
      }
      const errors = app.said.filter((s) => (s.level === "error" && !s.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(s.text));
      assert.deepEqual(errors, [], "no errors on the console");
    } finally {
      await app.close();
    }
  });
}

// The owner's case end to end: a thread raises an ask naming its screenshots, an SVG and a clip by their paths on its
// machine; the hub keeps each with the ask and the files are then deleted. Every one still shows: the untitled
// screenshots called by their files' names (never all "Picture"), the SVG picture it brings drawn from a `data:` address
// with its name, the clip it brings a row to play in place, never a card to download.
for (const d of [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
]) {
  test(`an ask's files kept by the hub from its thread's paths at ${d.width}: shown once the files are gone, each by its name`, async (t) => {
    const app = await openApp({ width: d.width, height: d.height, hover: !d.finger, signal: t.signal });
    await app.listen();
    const dir = mkdtempSync(join(tmpdir(), "ask-media-"));
    try {
      // A thread on a machine that is connected now (the demo's stand-in, which reads this machine's own files).
      const nodes = JSON.parse(execFileSync(HUB, ["get", "nodes", "{}", "--data", app.hub]).toString()).result?.nodes ?? [];
      const up = new Set(nodes.filter((n) => n.connected).map((n) => n.id));
      const thread = rows(app.hub, "thread").find((t) => up.has(t.node) && t.project && !t.assistant && !t.archived && t.state !== "archived");
      assert.ok(thread, `a thread on a connected machine: ${J(nodes.map((n) => [n.id, n.name, n.connected]))}`);
      writeFileSync(join(dir, "001-form-card-filled.png"), gradientPng(640, 480, [43, 38, 34], [196, 184, 168]));
      writeFileSync(join(dir, "002-hero.png"), gradientPng(640, 480, [233, 228, 220], [120, 110, 100]));
      writeFileSync(join(dir, "logo.svg"), LOGO_SVG);
      writeFileSync(join(dir, "walk.mp4"), Buffer.from("\0\0\0\x18ftypmp42\0\0\0\0mp42isom a short clip", "latin1"));
      const TITLE = `Check the kept shots ${d.width}`;
      const raised = cmdAs(app.hub, thread.id, "ask.raise", {
        title: TITLE,
        context: "The form card and the hero from step 4b, in both themes, before they ship on Friday.",
        blocks: [{ kind: "gallery", title: "Step 4b", items: [{ src: join(dir, "001-form-card-filled.png") }, { src: join(dir, "002-hero.png") }] }],
        attachments: [{ kind: "picture", at: join(dir, "logo.svg") }, { kind: "file", at: join(dir, "walk.mp4") }],
        parts: [{ kind: "choice", question: "Ship these?", options: [{ id: "y", label: "Ship", consequence: "Ships." }, { id: "n", label: "Redo", consequence: "Waits." }] }],
      });
      const ask = rows(app.hub, "ask").find((a) => a.title === TITLE);
      assert.ok(ask, J(raised).slice(0, 600));
      const items = ask.blocks[0].items;
      assert.ok(items.every((m) => /^pill-att:\/\/att_/.test(m.src)), `kept by the hub: ${J(items)}`);
      assert.deepEqual(items.map((m) => m.title), ["001-form-card-filled.png", "002-hero.png"], "called by their files' names");
      assert.deepEqual(ask.attachments.map((a) => [a.kind, a.title, a.media_type]), [["file", "logo.svg", "image/svg+xml"], ["file", "walk.mp4", "video/mp4"]]);
      rmSync(dir, { recursive: true, force: true });
      const pane = `document.querySelector(${J(`.main.akv[data-ask="${ask.id}"]`)})`;
      const grid = `${pane}?.querySelector('.rbk-gallery .rbk-grid')`;
      for (const mode of ["ink", "paper"]) {
        const look = mode === "ink" ? "dark" : "light";
        step(`${d.name} ${look}: the kept ask read in full, its files gone from the machine`);
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col')`, 30_000);
        if (d.finger) {
          await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
          await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
        }
        await inThread(app, TITLE);
        const c = card(TITLE);
        await app.until(`!!${c}?.querySelector('.rbk-sum')`, 20_000);
        await app.run(`${c}.querySelector('.rbk-sum').click()`);
        await app.until(`[...(${grid}?.querySelectorAll('li img') ?? [])].length === 2 && [...${grid}.querySelectorAll('li img')].every((i) => i.complete && i.naturalWidth > 0)`, 30_000);
        const names = await app.run(`[...${grid}.querySelectorAll('li .rbk-gc')].map((n) => n.textContent.trim())`);
        assert.deepEqual(names, ["001-form-card-filled.png", "002-hero.png"], "each by its own name");
        const opens = await app.run(`[...${grid}.querySelectorAll('li .rbk-img')].map((b) => b.getAttribute('aria-label'))`);
        assert.deepEqual(opens, ["Open 001-form-card-filled.png", "Open 002-hero.png"]);
        // The SVG it brings, drawn in place from a data: address with its name; the clip a row to play in place.
        const svg = `${pane}.querySelector('.lge-item.lge-media img')`;
        await app.until(`!!${svg}?.getAttribute('src')?.startsWith('data:image/svg+xml') && ${svg}.complete && ${svg}.naturalWidth > 0`, 30_000);
        assert.equal(await app.run(`${pane}.querySelector('.lge-item.lge-media .lge-t').textContent.trim()`), "logo.svg");
        assert.equal(await app.run(`${pane}.querySelector('.lge-item.lge-play .lge-t')?.textContent.trim() ?? null`), "walk.mp4", "a clip it brings plays in place");
        assert.ok(await app.run(`!!${pane}.querySelector('.lge-item.lge-play button.lge-go[aria-label="Play walk.mp4"]')`), "with Play");
        const shown = await app.run(`${pane}.innerText`);
        assert.ok(!/\/tmp\/|ask-media-|os error|No such file|Preview unavailable/i.test(shown), `no path, no OS error, nothing unavailable: ${shown.slice(0, 400)}`);
        assert.ok(!new RegExp(RAW.slice(1, -1)).test(shown), "no raw ids");
        assert.equal(await app.run(`document.documentElement.scrollWidth > innerWidth + 1`), false, "nothing runs past the window");
        assert.deepEqual(await app.run(bareControls), [], "no bare control");
        if (SHOTS) {
          await app.run(`${grid}.scrollIntoView({ block: 'start' })`);
          await sleep(400);
          await app.shot(join(SHOTS, `ask-media-kept-${d.name}-${look}.png`));
        }
        if (mode === "ink") {
          step(`${d.name}: each opened full size by its own name`);
          await app.run(`${grid}.querySelector('li .rbk-img').click()`);
          const nav = `(document.querySelector('.dlo .dlv-sibs-n')?.textContent ?? '').trim()`;
          const titled = `(document.querySelector('.dlo .dlv-title')?.textContent ?? '').trim()`;
          await app.until(`${nav} === '1 / 2' && ${titled} === '001-form-card-filled.png'`, 20_000);
          await app.run(`document.querySelector('.dlo .dlv-sibs [data-step="1"]').click()`);
          await app.until(`${nav} === '2 / 2' && ${titled} === '002-hero.png'`, 15_000);
          await app.run(`document.querySelector('.dlo .dlo-done').click()`);
          await app.until(`!document.querySelector('.dlo')`);
        }
      }
      const errors = app.said.filter((s) => (s.level === "error" && !s.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(s.text));
      assert.deepEqual(errors, [], "no errors on the console");
    } finally {
      rmSync(dir, { recursive: true, force: true });
      await app.close();
    }
  });
}
