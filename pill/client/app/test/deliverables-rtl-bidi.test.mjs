// A Deliverable's own words keep their own order in a right-to-left app (itm_01MADA8BN7MW90Z5YV7A3CZ1EA): under
// `<html dir="rtl">` the bar's `Storefront.png` read `png.Storefront`, a picture's `1200 × 800` read `800 × 1200` and a
// note's `Picture note 1.` read `.Picture note 1`.
//
//   - the file's name in the bar takes the name's own direction (`dir="auto"`): a Latin name's stem then its extension
//     left to right, an Arabic name's right to left, in either app direction;
//   - a figure the bar reads out (a picture's width × height, its zoom, a film's time, a model's size, a table's size)
//     is isolated left to right (`<bdi dir="ltr">`) inside a readout that keeps the bar's direction (its place at the
//     bar's end never moves);
//   - what a person wrote (a note, a reply, the field it is written in) lays out each paragraph in its own direction
//     (`unicode-bidi: plaintext`), its indent on the app's start side (logical margins, never a physical left).
//
// The source checks run with no browser. The browser check opens a real app against a real hub (test/browser.mjs) with
// `Storefront.png` (1200 by 800), an Arabic-named picture and two notes, Expanded on a desktop (1440 by 900, a mouse),
// a tablet (834 by 1194, a finger) and Full screen on a phone (390 by 844, a finger), Dark and Light, right to left and
// left to right, and reads where each character is drawn. With RTL_BIDI_SHOTS=<folder> it also writes a picture of each.
//
//   CHROME=… [RTL_BIDI_SHOTS=<folder>] node --test test/deliverables-rtl-bidi.test.mjs

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src/deliverables");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const read = (p) => readFileSync(join(SRC, p), "utf8");

test("the bar's name takes its own direction, figures are isolated left to right, a person's words lay out by paragraph", () => {
  const surface = read("DeliverableSurface.tsx");
  assert.match(surface, /<h2 class="dlv-title" dir="auto" title=\{props\.deliverable\.name\}/, "the Surface's name: its own direction");
  assert.match(read("DeliverableView.tsx"), /<h2 class="dlv-title" dir="auto" title=\{stateName\(\)\}>/, "the opening/failed bar's name: its own direction");

  const image = read("adapters/ImageAdapter.tsx");
  assert.match(image, /<span class="dla-readout dla-tools-end">\s*<bdi dir="ltr">\{`\$\{n\(\)\.w\} × \$\{n\(\)\.h\}`\}<\/bdi>/, "width × height isolated, the readout itself not turned");
  assert.match(image, /<span class="dla-readout dla-zoom" aria-live="polite">\s*<bdi dir="ltr">/, "the zoom figure isolated");
  assert.doesNotMatch(image, /class="dla-readout[^"]*" dir=/, "no readout of its own turned left to right (its logical margin would move it)");
  assert.match(read("adapters/Model3dAdapter.tsx"), /<span class="dla-readout dla-tools-end"><bdi dir="ltr">\{`\$\{d\(\)\[0\]\} × \$\{d\(\)\[1\]\} × \$\{d\(\)\[2\]\}`\}<\/bdi><\/span>/);
  assert.match(read("adapters/MediaAdapter.tsx"), /<span class="dla-readout" aria-live="off">\s*<bdi dir="ltr">\{`\$\{formatUs\(secondsToUs\(time\(\)\)\)\} \/ \$\{formatUs\(secondsToUs\(duration\(\)\)\)\}`\}<\/bdi>/);
  assert.match(read("office/DocumentEditor.tsx"), /<span class="dlv-docs-tablesize dlv-docs-num" aria-hidden="true"><bdi dir="ltr">\{`\$\{pick\(\)\.rows\} × \$\{pick\(\)\.cols\}`\}<\/bdi><\/span>/);

  // Docs' and Compare's own counts and words: each isolated inside a readout that keeps the app's direction.
  const docs = read("office/DocumentEditor.tsx");
  assert.match(docs, /<span class="dlv-doc-table-more-n"><bdi dir="ltr">\{words\(\)\}<\/bdi><\/span>/);
  // Find's count is empty before anything is typed, and hidden so (`:empty`): no wrapper stands in it then.
  assert.match(docs, /dlv-docfind-count" aria-live="polite">\s*(?:\{\/\*[^*]*\*\/\}\s*)?<Show when=\{findCountWord\([^\n]*findQuery\(\)\)\}>\{\(n\) => <bdi dir="ltr">\{n\(\)\}<\/bdi>\}<\/Show>\s*<\/span>/);
  assert.match(read("office/css/office.css"), /\.dlv-mfind-n\{unicode-bidi:plaintext\}/, "a phone's, in its own order by the stylesheet");
  assert.match(read("office/OfficeView.tsx"), /<span class="dlv-office-diff-sum"><bdi dir="ltr">\{d\(\)\.summary\}<\/bdi><\/span>/);
  assert.match(docs, /<bdi dir="ltr">Showing the first \{DOC_BLOCKS_MOST/);
  const foot = docs.slice(docs.indexOf("const statusBar = () => ("), docs.indexOf("const page = () => ("));
  assert.equal((foot.match(/dlv-docs-num"/g) ?? []).length, 14);
  assert.equal((foot.match(/dlv-docs-num"><bdi dir="ltr">/g) ?? []).length, 14, "every count, the review's two too, and the zoom");
  const compare = read("CompareView.tsx");
  for (const words of ["{h().name}", "{stepperWords(props.at, total())}", "{here()!.where} {here()!.how}", "{`${x.c.where} ${x.c.how}`}"]) assert.ok(compare.includes(`<bdi dir="ltr">${words}</bdi>`), words);
  assert.doesNotMatch(foot + compare, /<(?:footer|p|div|dl|dd)[^>]* dir=/, "no readout of its own turned");

  const css = read("deliverables.css");
  assert.equal((css.match(/\.dlv-para \.dlv-marker\{[^}]*margin-inline-start:/g) ?? []).length, 2, "a note's number a little after the words, on either side");
  assert.doesNotMatch(css, /\.dlv-para \.dlv-marker\{[^}]*margin-(?:left|right)/);
  assert.match(css, /\n\.dlv-note-body,\.dlv-reply>span:not\(\.dlv-note-by\),\.dlv-notes textarea\.dlv-input\{unicode-bidi:plaintext\}/);
  assert.match(css, /\n\.dlv-note-body,\.dlv-note-by\{margin-block:4px 0;margin-inline:30px 0;/);
  assert.match(css, /\n\.dlv-replies\{margin-block:6px 0;margin-inline:30px 0;/);
  assert.match(css, /\n\.dlv-row-actions\{display:flex;gap:16px;margin-block:6px 0;margin-inline:30px 0\}/);
  assert.match(css, /\n\.dlv-badge\{margin-inline-start:auto;/);
  assert.match(css, /\n\.dlv-notes\{text-align:start\}\n\.dlv-note-body,\.dlv-reply>span:not\(\.dlv-note-by\)\{text-align:left\}\n\.dlv-note-body:is\(\[dir=rtl\],\[dir=rtl\] \*\),\.dlv-reply>span:not\(\.dlv-note-by\):is\(\[dir=rtl\],\[dir=rtl\] \*\)\{text-align:right\}/, "the rail's lines at the app's start, a person's words with the column");
  // No physical left indent is left on a note's rows (it stayed on the left in a right-to-left app).
  assert.doesNotMatch(css, /\.dlv-(?:note-body|note-by|replies|row-actions)\{[^}]*margin:[^;}]*30px/);
});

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

const LATIN = "Storefront.png";
const ARABIC = "واجهة المتجر.png";
const NOTE = "Picture note 1.";
const NOTE_AR = "ملاحظة الصورة ٢.";
const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
  { name: "tablet", width: 834, height: 1194, touch: true, mobile: false },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true },
];
const MODES = ["dark", "light"];
const DIRS = ["rtl", "ltr"];
const OPEN = "section.dlv:not([data-placement=inline])";

/**
 * Where the page draws what this change is about, read character by character: the bar's name (its stem and extension
 * and their first characters), the size readout (its `1` and `8`), and each note's first and last character, with the
 * note's indent from its row on each side.
 */
const MEASURE = `(() => {
  const root = document.querySelector(${J(OPEN)});
  if (!root) return { missing: "no open surface" };
  const at = (node, i) => { const r = document.createRange(); r.setStart(node, i); r.setEnd(node, i + 1); const b = r.getBoundingClientRect(); return { l: b.left, r: b.right, w: b.width }; };
  const text = (el) => { const w = document.createTreeWalker(el, NodeFilter.SHOW_TEXT); let n; while ((n = w.nextNode())) if (n.data.trim()) return n; return null; };
  const h2 = root.querySelector(".dlv-bar .dlv-title");
  const stem = h2?.querySelector(".dlv-title-stem"), ext = h2?.querySelector(".dlv-title-ext");
  const title = h2 && stem && ext ? {
    dir: h2.getAttribute("dir"), direction: getComputedStyle(h2).direction, words: h2.textContent,
    stem: (({ left, right }) => ({ l: left, r: right }))(stem.getBoundingClientRect()),
    ext: (({ left, right }) => ({ l: left, r: right }))(ext.getBoundingClientRect()),
    dot: at(text(ext), 0), p: at(text(ext), 1),
  } : null;
  const bdi = root.querySelector(".dla-readout.dla-tools-end > bdi");
  const size = bdi ? (() => { const n = text(bdi); const s = n.data; return { words: s, dir: bdi.getAttribute("dir"), direction: getComputedStyle(bdi).direction, readoutDirection: getComputedStyle(bdi.parentElement).direction, first: at(n, 0), second: at(n, s.indexOf("×") + 2) }; })() : null;
  const notes = [...root.querySelectorAll(".dlv-note-body")].filter((b) => b.getBoundingClientRect().height > 0).map((b) => {
    const n = text(b), row = b.parentElement.getBoundingClientRect(), box = b.getBoundingClientRect();
    const by = b.parentElement.querySelector(".dlv-note-by"), byText = by && text(by);
    return {
      words: b.textContent, bidi: getComputedStyle(b).unicodeBidi, align: getComputedStyle(b).textAlign, first: at(n, 0), last: at(n, n.data.length - 1),
      box: { l: box.left, r: box.right }, startGap: Math.round(box.left - row.left), endGap: Math.round(row.right - box.right),
      by: byText ? { l: at(byText, 0).l, r: at(byText, byText.data.length - 1).r, box: (({ left, right }) => ({ l: left, r: right }))(by.getBoundingClientRect()) } : null,
    };
  });
  return { title, size, notes, appDir: document.documentElement.dir || "ltr" };
})()`;

/** What `m` (MEASURE) should say for `name` in an app of direction `dir`; each failure is a line. */
function wrongs(m, name, dir) {
  const out = [];
  if (!m || m.missing) return [m?.missing ?? "nothing measured"];
  const t = m.title;
  if (!t) out.push("no name in the bar");
  else {
    const rtlName = name === ARABIC;
    if (t.dir !== "auto") out.push(`the name's dir is ${t.dir}`);
    if (t.direction !== (rtlName ? "rtl" : "ltr")) out.push(`the name's direction is ${t.direction}`);
    // Latin: stem, then its extension, left to right; Arabic: the stem on the right, its extension to its left.
    if (rtlName ? !(t.ext.r <= t.stem.l + 1) : !(t.stem.r <= t.ext.l + 1)) out.push(`the stem and extension are out of order: ${J(t)}`);
    // The extension's full stop leads `png` on its side (`.png`, or in Arabic text `png.`, the stop by the stem).
    if (rtlName ? !(t.dot.l >= t.p.r - 1) : !(t.dot.r <= t.p.l + 1)) out.push(`the extension's full stop is on the wrong side: ${J(t)}`);
  }
  if (name === LATIN) {
    const s = m.size;
    if (!s) out.push("no size readout");
    else {
      if (s.words !== "1200 × 800") out.push(`the size reads ${J(s.words)}`);
      if (s.dir !== "ltr" || s.direction !== "ltr") out.push(`the figure is not isolated left to right: ${J(s)}`);
      if (s.readoutDirection !== dir) out.push(`the readout itself turned (${s.readoutDirection} in a ${dir} app)`);
      if (!(s.first.r <= s.second.l + 1)) out.push(`width × height is turned: ${J(s)}`);
    }
    const want = [
      { words: NOTE, rtl: false },
      { words: NOTE_AR, rtl: true },
    ];
    for (const w of want) {
      const n = m.notes.find((x) => x.words === w.words);
      if (!n) {
        out.push(`no note ${J(w.words)} drawn`);
        continue;
      }
      if (n.bidi !== "plaintext") out.push(`${J(w.words)} is ${n.bidi}`);
      // Its last character (the full stop) at its reading end: the right for Latin, the left for Arabic.
      if (w.rtl ? !(n.last.r <= n.first.l + 1) : !(n.first.r <= n.last.l + 1)) out.push(`${J(w.words)} reads out of order: ${J(n)}`);
      // The rail's one inner edge (notes-rail.css): the words start where their author line does, on the app's start side.
      if (n.by && (dir === "rtl" ? Math.abs(n.box.r - n.by.box.r) : Math.abs(n.box.l - n.by.box.l)) > 1) out.push(`${J(w.words)} and its author line do not share the app's start edge: ${J(n)}`);
      // Its words, and its author's line above it, stand against that start edge (never held left right to left).
      const from = Math.min(n.first.l, n.last.l), to = Math.max(n.first.r, n.last.r);
      if (dir === "rtl" ? n.box.r - to > 2 : from - n.box.l > 2) out.push(`${J(w.words)} is not against the app's start edge: ${J(n)}`);
      if (n.by && (dir === "rtl" ? n.by.box.r - Math.max(n.by.l, n.by.r) > 2 : Math.min(n.by.l, n.by.r) - n.by.box.l > 2)) out.push(`${J(w.words)}'s author line is not at the app's start: ${J(n.by)}`);
    }
  }
  return out;
}

/** A picture drawn in the page: base64 PNG bytes, a storefront-like gradient with its size written across it. */
const picture = (app, w, h, label) =>
  app.run(`(async () => {
    const c = document.createElement("canvas"); c.width = ${w}; c.height = ${h};
    const g = c.getContext("2d");
    const gr = g.createLinearGradient(0, 0, ${w}, ${h}); gr.addColorStop(0, "#14324f"); gr.addColorStop(0.6, "#3a6ea5"); gr.addColorStop(1, "#d9a441");
    g.fillStyle = gr; g.fillRect(0, 0, ${w}, ${h});
    g.fillStyle = "rgba(255,255,255,.9)"; g.font = "600 " + Math.round(${h} / 9) + "px sans-serif"; g.textAlign = "center"; g.textBaseline = "middle";
    g.fillText(${J(label)}, ${w} / 2, ${h} / 2);
    const b = await new Promise((r) => c.toBlob(r, "image/png"));
    const buf = new Uint8Array(await b.arrayBuffer());
    let s = ""; for (let i = 0; i < buf.length; i += 0x8000) s += String.fromCharCode(...buf.subarray(i, i + 0x8000));
    return btoa(s);
  })()`);

test("in a real app, right to left and left to right, the name, the size and the notes keep their own order on every device", { skip: canDrive ? false : "needs CHROME and a built pill-hub", timeout: 900_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, rows, registerKept } = await import("./deliverables-seed.mjs");
  const SHOTS = process.env.RTL_BIDI_SHOTS ? resolve(process.env.RTL_BIDI_SHOTS) : null;
  if (SHOTS) mkdirSync(SHOTS, { recursive: true });
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  const manifest = [];
  try {
    const project = rows(app.hub, "project")[0]?.id ?? null;
    const titleWords = `Storefront pictures ${Date.now().toString(36)}`;
    cmd(app.hub, "thread.create", { project, title: titleWords, harness: "claude-code" });
    const thread = rows(app.hub, "thread").find((t) => t.title === titleWords)?.id;
    assert.ok(thread, "the thread was made");
    const latin = registerKept(app.hub, { project, thread, name: LATIN, mime: "image/png", bytes: Buffer.from(await picture(app, 1200, 800, "Storefront"), "base64") });
    const arabic = registerKept(app.hub, { project, thread, name: ARABIC, mime: "image/png", bytes: Buffer.from(await picture(app, 600, 400, "واجهة المتجر"), "base64") });
    for (const body of [NOTE, NOTE_AR]) cmd(app.hub, "deliverable.note_add", { deliverable: latin, selector: { kind: "whole" }, body, send: true, thread });
    await sleep(500);

    const reload = async () => {
      await app.send("Page.reload", { ignoreCache: false });
      await sleep(500);
      await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
      await sleep(300);
    };
    const drawn = `(() => { const p = document.querySelector(${J(OPEN + " .dla-image")}); return !!p && !p.querySelector(".dla-img-wait") && (p.querySelector("img.dla-img")?.naturalWidth ?? 0) > 0; })()`;
    const open = async (id) => {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(id)} } })`);
      await app.until(drawn, 30_000);
      await sleep(400);
    };
    /** Notes shown beside or over the file: pressed open where the placement keeps them shut (a phone's Full screen). */
    const notesShown = async () => {
      const shown = `[...document.querySelectorAll(${J(OPEN + " .dlv-note-body")})].some((b) => b.getBoundingClientRect().height > 0)`;
      if (await app.run(shown)) return;
      await app.run(`(document.querySelector(${J(OPEN + " .dlv-notes-btn")})?.click(), true)`);
      await app.until(shown, 15_000);
      await sleep(500);
    };

    const failures = [];
    for (const device of DEVICES) {
      await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 2, mobile: device.mobile });
      await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      await app.send("Emulation.setEmulatedMedia", {
        features: device.touch
          ? [{ name: "pointer", value: "coarse" }, { name: "any-pointer", value: "coarse" }, { name: "hover", value: "none" }, { name: "any-hover", value: "none" }]
          : [],
      });
      for (const mode of MODES) {
        await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), true)`);
        await reload();
        for (const dir of DIRS) {
          await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
          for (const [key, id, name] of [["latin", latin, LATIN], ["arabic", arabic, ARABIC]]) {
            const tag = `${key}-${device.name}-${mode}-${dir}`;
            let m;
            try {
              await open(id);
              if (key === "latin") await notesShown();
              m = await app.run(MEASURE);
            } catch (e) {
              m = { missing: String(e?.message ?? e).slice(0, 400) };
            }
            const bad = wrongs(m, name, dir);
            if (bad.length) failures.push(`${tag}: ${bad.join("; ")}`);
            if (SHOTS) {
              const g = await app.send("Page.captureScreenshot", { format: "png" });
              writeFileSync(join(SHOTS, `${tag}.png`), Buffer.from(g.data, "base64"));
            }
            manifest.push({ tag, ok: bad.length === 0, bad, m });
            console.log(`${bad.length ? "WRONG" : "ok"} ${tag}${bad.length ? `: ${bad.join("; ")}` : ""}`);
            await app.run(`document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }))`).catch(() => {});
          }
        }
        await app.run(`(document.documentElement.removeAttribute("dir"), true)`);
      }
    }
    assert.deepEqual(failures, [], `out of order:\n${failures.join("\n")}`);
  } finally {
    if (SHOTS) writeFileSync(join(SHOTS, "manifest.json"), J(manifest, null, 1));
    await app.close();
  }
});
