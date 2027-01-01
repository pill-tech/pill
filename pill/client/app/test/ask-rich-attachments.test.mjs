// B66: what an ask brings is shown where it is read, not only listed. On its card, a strip: pictures small and whole,
// a page by its title (opening on the ask's own screen, Back returning to the ask), the rest by name, past six how many
// more; each opens full size (a picture or a clip in Review, a recording in Review's player, a PDF in Review, text and a
// web page in the Deliverable Surface, never a popup: in Files or beside the ask's thread, DELIVERABLES_UNIFIED_SPEC
// 2.5, Back returning to the ask), and "+N" reads it all. Read in full, a picture is drawn whole in place with its
// note; a recording and a clip are read only when Play is pressed, then play in place, or say why and open full size;
// a PDF and any other file are named with their kind, and open full size; a file that is not there says why beside its name. A
// file whose name has no ending is read, played and opened as the type its asker gave. A picture the hub keeps is drawn
// in place. Every file is read with the ask's thread; a web address is never read. Rows are kept as the ask changes
// around them, never read again. At 1440, 834 and 390, in Dark and Light, nothing runs past the screen's edge, every
// floor of layout-lint holds, and on a phone every control takes a finger.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { resolve, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { bareControls } from "./controls.mjs";
import { GEOMETRY, judge } from "./ask-attached-shots.mjs";

/**
 * Text or a web page an open ask names opens in the Deliverable Overlay over the ask (`#26567` P2-1), its notes going
 * with the answer, never in Files or beside the thread: the ask stays where it is. Done goes back to it, as it was left.
 */
async function opensInSurface(app, name, press) {
  const ask = await app.run(`location.hash`);
  await app.run(press);
  const at = await app
    .until(`(() => {
    const o = document.querySelector('.dlo');
    if (!o || o.dataset.context !== 'ask' || !o.querySelector('.dlv-title')) return null;
    return { title: (o.querySelector('.dlv-title')?.textContent ?? '').trim(), back: o.querySelector('.dlv-bar .dlv-close')?.getAttribute('aria-label') ?? null, drawn: !!o.querySelector('.dlv[data-context]'), notes: !!o.querySelector('.dlo-count'), hash: location.hash };
  })()`, 15_000)
    .catch(async (e) => {
      throw new Error(`${e.message}: ${await app.run(`JSON.stringify({ hash: location.hash, dlo: !!document.querySelector('.dlo'), title: document.querySelector('.dlo .dlv-title')?.textContent ?? null, ctx: document.querySelector('.dlo .dlv')?.dataset.context ?? null, dlp: !!document.querySelector('.dlp') })`)}`);
    });
  assert.ok(at.title.includes(name.replace(/\.[^.]+$/, "")), `${name} named in the overlay: ${JSON.stringify(at)}`);
  assert.ok(at.back, "over the ask, with a way to close it, its notes for the answer");
  if (at.drawn) assert.equal(at.notes, true, "its notes go with the answer");
  assert.equal(at.hash, ask, "the ask stays where it is");
  assert.equal(await app.run(`!!document.querySelector('.rvx') || !!document.querySelector('.dlp')`), false, "no popup, never beside the thread");
  // Done once drawn; while it still opens, its Back (the same way out).
  await app.run(`(document.querySelector('.dlo .dlo-done') ?? document.querySelector('.dlo .dlv-bar .dlv-close')).click()`);
  await app.until(`!document.querySelector('.dlo') && !!document.querySelector('.main.akv .lge')`, 15_000);
}

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const cmd = (hub, name, args, thread) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    throw new Error(`${name} refused: ${String(e.stdout ?? "").slice(0, 800)} ${String(e.stderr ?? "").slice(0, 400)}`);
  }
};
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
const step = (what) => console.log(`step: ${what}`);
const J = JSON.stringify;

// One opaque pixel, a whole PNG.
const PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

/** The hub's `files` read stood in for: each file read is noted with its thread and path. A real, short recording (WAV). */
const FAKE_FILES = `(() => {
  const W = (window.__ev = { calls: [], files: {} });
  const p = __pill.the();
  p.files = async (args) => {
    if (args.what === "file") W.calls.push({ thread: args.thread ?? null, path: args.path });
    const f = W.files[args.path];
    if (f === undefined) return { piece: { error: "No such file" } };
    return { piece: f };
  };
  const text = (t) => ({ size: t.length, text: t });
  const bin = (b64) => ({ size: atob(b64).length, base64: b64 });
  const wav = (() => {
    const n = 1600, rate = 8000, b = new Uint8Array(44 + n), v = new DataView(b.buffer);
    const s = (o, t) => [...t].forEach((c, i) => (b[o + i] = c.charCodeAt(0)));
    s(0, "RIFF"); v.setUint32(4, 36 + n, true); s(8, "WAVE"); s(12, "fmt "); v.setUint32(16, 16, true); v.setUint16(20, 1, true); v.setUint16(22, 1, true);
    v.setUint32(24, rate, true); v.setUint32(28, rate, true); v.setUint16(32, 1, true); v.setUint16(34, 8, true); s(36, "data"); v.setUint32(40, n, true); b.fill(128, 44);
    return btoa(String.fromCharCode(...b));
  })();
  W.files["out/hero.png"] = bin(${J(PNG)});
  W.files["/tmp/legacy.png"] = bin(${J(PNG)});
  W.files["shots/chart.png"] = bin(${J(PNG)});
  W.files["out/take.wav"] = bin(wav);
  W.files["out/voiceover"] = bin(wav);
  W.files["out/launch.webm"] = bin(btoa("not really a clip"));
  W.files["docs/brief.pdf"] = bin(btoa("%PDF-1.4 not really a document %%EOF"));
  W.files["docs/scan"] = bin(btoa("%PDF-1.4 a scan, with no ending %%EOF"));
  W.files["out/notes.md"] = text("The notes, in full");
  W.files["out/page.html"] = text("<!doctype html><p>Hello from the page</p>");
  return true;
})()`;

const PAGE_TITLE = "Rollout plan";
/** What an ask brings, the page and the kept picture filled in once made. */
const attached = (page, kept) => [
  { kind: "file", at: "out/hero.png", title: "Hero shot", note: "The new header" },
  { kind: "page", page },
  { kind: "file", at: "out/take.wav", title: "Voice-over" },
  { kind: "file", at: "out/launch.webm" },
  { kind: "file", at: "docs/brief.pdf", note: "Two pages" },
  { kind: "file", at: "out/notes.md" },
  { kind: "file", at: "out/missing.png" },
  { kind: "link", at: "/tmp/legacy.png", title: "Legacy link" },
  { kind: "picture", at: "shots/chart.png" },
  { kind: "link", at: "https://example.com/launch", title: "Launch plan" },
  { kind: "file", at: "out/voiceover", media_type: "audio/mpeg", title: "Raw take" },
  { kind: "file", at: "docs/scan", media_type: "application/pdf", title: "Signed scan" },
  { kind: "file", at: "out/page.html" },
  { kind: "picture", at: kept },
];
const COUNT = 14;

async function seed(app, title) {
  await app.run(FAKE_FILES);
  const project = app.world.projects[0];
  const hive = new Set(rows(app.hub, "role").filter((r) => r.project_role === "hive").map((r) => r.id));
  const discussion = rows(app.hub, "thread").find((t) => t.project === project && hive.has(t.role) && t.state !== "archived" && !(Number(t.snoozed_until ?? 0) > Date.now()) && t.origin?.kind !== "routine" && t.parent?.as !== "helper");
  assert.ok(discussion, "the seed has a discussion");
  const page = madeId(cmd(app.hub, "page.create", { project, title: PAGE_TITLE, kind: "markdown", content: "# Rollout plan\n\nShip on Monday, in three waves." }));
  assert.ok(page, "a page made");
  const up = cmd(app.hub, "picture.upload", { data: PNG });
  const kept = up?.result?.output?.at ?? up?.output?.at ?? up?.result?.at ?? null;
  assert.ok(kept, J(up).slice(0, 300));
  const out = cmd(app.hub, "ask.raise", {
    thread: discussion.id,
    title,
    context: "Two cuts of the launch video are ready; the voice-over and the brief go with them.",
    blocking: false,
    attachments: attached(page, kept),
    parts: [{ kind: "approve", action: "Ship the cut", does: "Publishes the launch video.", where: "the site", undo: "Take it down" }],
  });
  const ask = rows(app.hub, "ask").find((a) => a.title === title && a.state === "open");
  assert.ok(ask, J(out).slice(0, 600));
  return { project, discussion, page, ask: ask.id };
}

const cardOf = (title) => `[...document.querySelectorAll('article.ask')].find((x) => x.querySelector('h3 span')?.textContent === ${J(title)})`;

/** The ask's card, in the thread that asked. */
async function card(app, thread, project, title) {
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
  await app.until(`(() => { const c = ${cardOf(title)}; if (c) c.scrollIntoView({ block: 'center' }); return !!c?.querySelector('.ask-att'); })()`, 20_000);
}

/** The ask read in full, from the project's Needs you. */
async function readInFull(app, project, title) {
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
  await app.until(`(() => { for (const b of document.querySelectorAll('.gp h2 .fw[aria-expanded=false]')) b.click(); for (const b of document.querySelectorAll('.gp .sa')) b.click(); return [...document.querySelectorAll('.ar')].some((r) => r.textContent.includes(${J(title)})); })()`, 20_000);
  await app.run(`[...document.querySelectorAll('.ar')].find((r) => r.textContent.includes(${J(title)})).click()`);
  await app.until(`document.querySelectorAll('.main.akv .lge li').length >= ${COUNT}`, 20_000);
}
const ROW = (text) => `[...document.querySelectorAll('.main.akv .lge li')].find((li) => [...li.querySelectorAll('button, a, span')].some((b) => b.textContent.trim() === ${J(text)}))`;
/** The type of the bytes a `blob:` address holds. */
const typeAt = (src) => `fetch(${src}).then((r) => r.blob()).then((b) => b.type)`;

async function closeReview(app) {
  await app.run(`(document.querySelector('.dlo .dlo-done') ?? document.querySelector('.dlo .dlv-bar .dlv-close')).click()`);
  await app.until(`!document.querySelector('.dlo')`);
}

/**
 * What the Deliverable Overlay opened over the ask, once it names `title` (never the legacy Review): whether its
 * picture is drawn, and whether it takes notes (its foot counts them, once the file is drawn).
 */
const inOverlay = (app, title) =>
  app.until(`(() => { const o = document.querySelector('.dlo'); if (!o || document.querySelector('.rvx') || (o.querySelector('.dlv-title')?.textContent ?? '').trim() !== ${JSON.stringify(title)}) return null; const i = o.querySelector('img.dla-img'); return { img: !!i && i.complete && i.naturalWidth > 0, notes: !!o.querySelector('.dlo-count'), context: o.querySelector('section.dlv')?.dataset.context ?? null }; })()`, 15_000);

test("an ask's things show on its card and in full, each opening full size; recordings and clips read only on Play", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const TITLE = "Which cut goes out";
    const { project, discussion, ask } = await seed(app, TITLE);
    const CARD = cardOf(TITLE);

    step("on the card: pictures small, a page by its title, the rest by name, six and how many more");
    await card(app, discussion.id, project, TITLE);
    await app.until(`${CARD}.querySelectorAll('.ask-att .ask-att-pic img[src^="blob:"]').length === 1 && [...${CARD}.querySelectorAll('.ask-att-c')].some((b) => b.textContent.trim() === ${J(PAGE_TITLE)})`, 15_000);
    const strip = await app.run(`[...${CARD}.querySelectorAll('.ask-att > li > *')].map((e) => ({ c: e.className, t: e.getAttribute('aria-label') ?? e.textContent.trim() }))`);
    assert.deepEqual(
      strip.map((s) => s.t),
      ["Open Hero shot", PAGE_TITLE, "Voice-over", "launch.webm", "brief.pdf", "notes.md", `${COUNT - 6} more attached: read it all`],
      J(strip),
    );
    assert.equal(strip.at(-1).c.includes("ask-att-more"), true);
    assert.equal(await app.run(`${CARD}.querySelector('.ask-att-pic img').getBoundingClientRect().width > 0 && getComputedStyle(${CARD}.querySelector('.ask-att-pic img')).objectFit`), "contain", "a small picture is whole, never cropped");
    assert.ok(await app.run(`__ev.calls.every((c) => c.thread === ${J(discussion.id)})`), "read with the ask's thread");
    assert.equal(await app.run(`__ev.calls.some((c) => /take\\.wav|brief\\.pdf|launch\\.webm|voiceover|docs\\/scan/.test(c.path))`), false, "a card reads only its pictures");

    step("a picture on the card opens in the Deliverable Overlay from the bytes it shows, taking notes for the answer");
    await app.run(`__ev.calls.length = 0, ${CARD}.querySelector('.ask-att-pic').click()`);
    await app.until(`(() => { const o = document.querySelector('.dlo'); const i = o?.querySelector('img.dla-img'); return !!i && i.complete && i.naturalWidth > 0 && !!o.querySelector('.dlo-count') && !document.querySelector('.rvx'); })()`, 15_000);
    assert.deepEqual(await app.run(`__ev.calls`), [], "never read again");
    await closeReview(app);
    assert.ok(await app.run(`${CARD}.querySelector('.ask-att-pic img').complete && ${CARD}.querySelector('.ask-att-pic img').naturalWidth > 0`), "its address is still good once the overlay closes");

    step("a recording and a PDF on the card open at once in the overlay, never read whole here first");
    await app.run(`__ev.calls.length = 0, [...${CARD}.querySelectorAll('.ask-att-c')].find((b) => b.textContent.trim() === 'Voice-over').click()`);
    await inOverlay(app, "Voice-over.wav");
    assert.deepEqual(await app.run(`__ev.calls`), [], "nothing read here first");
    await closeReview(app);
    await app.run(`[...${CARD}.querySelectorAll('.ask-att-c')].find((b) => b.textContent.trim() === 'brief.pdf').click()`);
    await inOverlay(app, "brief.pdf");
    await closeReview(app);

    step("the page on the card opens on the ask's own screen; Back returns to the ask");
    await app.run(`[...${CARD}.querySelectorAll('.ask-att-c')].find((b) => b.textContent.trim() === ${J(PAGE_TITLE)}).click()`);
    await app.until(`!!document.querySelector('.pgv .pgr') && (document.querySelector('.pgv')?.textContent ?? '').includes('three waves')`, 15_000);
    await app.run(`document.querySelector('.pgv .pgb button').click()`);
    await app.until(`!document.querySelector('.pgv') && !!document.querySelector('.main.akv .lge li .lge-pic')`, 15_000);
    // The ask's own Back (a phone's), else the sidebar's one Back, beside which it draws none (#38479).
    await app.run(`((x) => (x ? x.click() : __pillRoute.back()))(document.querySelector('.main.akv .akv-x'))`);
    await app.until(`!document.querySelector('.main.akv') && !!${CARD}?.querySelector('.ask-att-more')`, 15_000);

    step(`+${COUNT - 6} reads it all, the page named by its title`);
    await app.run(`${CARD}.querySelector('.ask-att-more').click()`);
    await app.until(`!!document.querySelector('.lge li .lge-pic') && [...document.querySelectorAll('.lge li button')].some((b) => b.textContent.trim() === ${J(PAGE_TITLE)})`, 15_000);

    step("read in full: pictures drawn whole with their notes, a kept picture too; recordings and clips not read yet");
    await app.run(`__ev.calls.length = 0`);
    await readInFull(app, project, TITLE);
    await app.until(`document.querySelectorAll('.main.akv .lge li .lge-pic img[src^="blob:"]').length >= 3`, 15_000);
    await app.until(`[...document.querySelectorAll('.main.akv .lge li .lge-pic')].some((b) => b.textContent.trim() === 'Picture' && (b.querySelector('img')?.getAttribute('src') ?? '').startsWith('data:image/'))`, 15_000);
    const pic = await app.run(`(() => { const i = ${ROW("Hero shot")}.querySelector('.lge-pic img'), s = getComputedStyle(i); return { fit: s.objectFit, max: s.maxHeight, w: i.getBoundingClientRect().width }; })()`);
    assert.deepEqual({ fit: pic.fit, max: pic.max }, { fit: "contain", max: "220px" }, "whole, bounded in height");
    assert.ok(pic.w >= 64, `drawn large enough to compare: ${J(pic)}`);
    assert.equal(await app.run(`${ROW("Hero shot")}.querySelector('.q').textContent`), "The new header");
    assert.equal(await app.run(`__ev.calls.some((c) => /take\\.wav|launch\\.webm|voiceover|brief\\.pdf|docs\\/scan/.test(c.path))`), false, "nothing played is read before Play");
    for (const name of ["Voice-over", "launch.webm", "Raw take"]) {
      assert.equal(await app.run(`!!${ROW(name)}.querySelector('audio, video')`), false, `${name}: no player before Play`);
      assert.equal(await app.run(`${ROW(name)}.querySelector('button.lge-go').textContent.trim()`), "Play");
    }
    assert.equal(await app.run(`${ROW("Raw take")}.querySelector('.q').textContent`), "Recording", "a file with no ending, by the type it was given");
    const face = (name) => app.run(`(() => { const t = ${ROW(name)}.querySelector('.lge-t'), s = getComputedStyle(t); return { mono: /mono/i.test(s.fontFamily), line: s.textDecorationLine }; })()`);
    for (const name of ["Voice-over", "Raw take", "Signed scan", PAGE_TITLE, "Launch plan", "Hero shot"]) assert.deepEqual(await face(name), { mono: false, line: "none" }, `${name}: a title in the name type, never underlined`);
    for (const name of ["launch.webm", "brief.pdf", "notes.md"]) assert.deepEqual(await face(name), { mono: true, line: "none" }, `${name}: an untitled file's own name in the code face, never underlined`);
    assert.equal(await app.run(`${ROW("brief.pdf")}.querySelector('.q').textContent`), "Two pages");
    assert.equal(await app.run(`${ROW("Signed scan")}.querySelector('.q').textContent`), "PDF");
    assert.equal(await app.run(`${ROW("page.html")}.querySelector('.q').textContent`), "Web page");
    assert.equal(await app.run(`!!${ROW("notes.md")}.querySelector('.q')`), false, "no word that only says again what its name does");
    // Why, beside its name, in its row's own words: never what the machine said (a path, an OS error).
    assert.equal(await app.run(`${ROW("missing.png")}.querySelector('.q').textContent`), "Preview unavailable", "why, beside its name");
    assert.equal(await app.run(`${ROW("Launch plan")}.querySelector('a').getAttribute('target')`), "_blank");
    assert.ok(await app.run(`!!${ROW(PAGE_TITLE)}`), "the page by its title");
    assert.equal(await app.run(`__ev.calls.some((c) => /example\\.com/.test(c.path))`), false, "a web address is never read");

    step("rows are kept as the ask changes around them: nothing drawn or read again");
    await app.run(`${ROW("Hero shot")}.querySelector('.lge-pic img').__kept = true, __ev.calls.length = 0`);
    const rev = await app.run(`__pill.the().row('ask', ${J(ask)})?.rev ?? 0`);
    // As the member, who raised it (`seed`).
    cmd(app.hub, "ask.update", { ask, reason: "The brief says which week.", brief: { context: "Two cuts of the launch video are ready; ship in the second week." } });
    await app.until(`(__pill.the().row('ask', ${J(ask)})?.rev ?? 0) !== ${J(rev)}`, 15_000);
    await new Promise((r) => setTimeout(r, 600));
    assert.equal(await app.run(`${ROW("Hero shot")}.querySelector('.lge-pic img')?.__kept === true`), true, "the same picture, not drawn again");
    assert.deepEqual(await app.run(`__ev.calls.map((c) => c.path)`), [], "and nothing read again");

    step("Play reads a recording then, and plays it in place");
    await app.run(`${ROW("Voice-over")}.querySelector('button.lge-go').click()`);
    await app.until(`(() => { const a = ${ROW("Voice-over")}.querySelector('audio.lge-au'); return !!a && a.getAttribute('src').startsWith('blob:') && a.readyState >= 1 && !a.hidden; })()`, 15_000);
    assert.deepEqual(await app.run(`__ev.calls.map((c) => [c.thread, c.path])`), [[discussion.id, "out/take.wav"]]);
    assert.equal(await app.run(`!!${ROW("Voice-over")}.querySelector('button.lge-go')`), false, "the player takes Play's place");

    step("a clip this browser cannot play says why, and opens full size in the overlay");
    await app.run(`${ROW("launch.webm")}.querySelector('button.lge-go').click()`);
    await app.until(`${ROW("launch.webm")}.querySelector('.q').textContent === "Playback unavailable" && ${ROW("launch.webm")}.querySelector('button.lge-go')?.textContent.trim() === 'Open'`, 15_000);
    await app.run(`${ROW("launch.webm")}.querySelector('button.lge-go').click()`);
    await inOverlay(app, "launch.webm");
    await closeReview(app);

    step("a recording with no ending: read typed as its asker said, in place, and opened in the overlay");
    await app.run(`${ROW("Raw take")}.querySelector('button.lge-go').click()`);
    await app.until(`(${ROW("Raw take")}.querySelector('audio.lge-au')?.getAttribute('src') ?? '').startsWith('blob:')`, 15_000);
    assert.equal(await app.run(typeAt(`${ROW("Raw take")}.querySelector('audio.lge-au').src`)), "audio/mpeg");
    await app.run(`${ROW("Raw take")}.querySelector('button.ln').click()`);
    await inOverlay(app, "Raw take");
    await closeReview(app);
    assert.equal(await app.run(typeAt(`${ROW("Raw take")}.querySelector('audio.lge-au').src`)), "audio/mpeg", "still good in place once the overlay closes");

    step("a PDF with no ending opens in the overlay as a PDF; a web page in the Deliverable Surface");
    await app.run(`__ev.calls.length = 0, ${ROW("Signed scan")}.querySelector('button').click()`);
    await inOverlay(app, "Signed scan");
    assert.deepEqual(await app.run(`__ev.calls`), [], "never read whole here first");
    await closeReview(app);
    await opensInSurface(app, "page.html", `${ROW("page.html")}.querySelector('button').click()`);

    step("each opens full size from its name");
    await app.run(`__ev.calls.length = 0, ${ROW("brief.pdf")}.querySelector('button').click()`);
    await inOverlay(app, "brief.pdf");
    assert.deepEqual(await app.run(`__ev.calls`), [], "a PDF is never read whole first");
    await closeReview(app);
    await opensInSurface(app, "notes.md", `${ROW("notes.md")}.querySelector('button').click()`);
    await app.run(`__ev.calls.length = 0, ${ROW("Hero shot")}.querySelector('.lge-pic').click()`);
    const hero = await inOverlay(app, "Hero shot.png");
    assert.equal(hero.img, true, "drawn from the bytes it shows");
    assert.deepEqual(await app.run(`__ev.calls`), [], "never read again");
    await closeReview(app);
  } finally {
    await app.close();
  }
});

/** layout-lint's own checks (spacing, overflow, inner scrollers, status dots, orange, contrast, phone targets). */
function lintChecks() {
  const src = readFileSync(join(here, "layout-lint.mjs"), "utf8");
  const body = (start, end = "})()`;") => {
    const i = src.indexOf(start);
    assert.ok(i >= 0, `layout-lint.mjs has ${start}`);
    const from = i + start.length;
    const to = src.indexOf(end, from);
    return src.slice(from, to + end.length - 2);
  };
  const audit = new Function(`return \`${body("const AUDIT_EXPR = `")}\`;`)();
  const floors = new Function("phone", `return \`${body("const FLOORS_EXPR = (phone) => `")}\`;`);
  return { audit, floors };
}

for (const [width, height] of [
  [1440, 900],
  [834, 1194],
  [390, 844],
]) {
  test(`at ${width}, in Dark and Light: the strip and the rows fit, every floor of layout-lint held${width <= 600 ? ", every control a finger's size" : ""}`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    const lint = lintChecks();
    const phone = width <= 600;
    try {
      for (const mode of ["ink", "paper"]) {
        const tag = `${width} ${mode}`;
        if (mode === "paper") {
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
          await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === 'paper' && !!document.querySelector('.col, .main')`, 30_000);
        }
        const TITLE = `Which cut goes out, ${tag}`;
        const { project, discussion } = await seed(app, TITLE);
        const CARD = cardOf(TITLE);
        const check = async (where, scope, end = false) => {
          // At the end of its scroll: on a phone the answer bar is docked at the ask's foot and rows pass under it as
          // the ask scrolls (as every row does); at the end it sits below the last of them.
          if (end) await app.run(`(() => { for (let e = ${scope}; e; e = e.parentElement) if (e.scrollHeight > e.clientHeight + 1) e.scrollTop = e.scrollHeight; document.scrollingElement.scrollTop = document.scrollingElement.scrollHeight; return true; })()`);
          if (end) await new Promise((r) => setTimeout(r, 250));
          const wide = await app.run(`document.scrollingElement.scrollWidth - window.innerWidth`);
          assert.ok(wide <= 1, `${tag} ${where}: the page runs ${wide}px past the screen`);
          assert.deepEqual(await app.run(bareControls), [], `${tag} ${where}: a bare control`);
          const issues = [];
          for (const x of await app.run(lint.audit)) issues.push(x);
          const floors = await app.run(lint.floors(phone));
          for (const x of floors.issues) issues.push(x);
          for (const x of floors.taps.cut) issues.push({ rule: "touch-target-cut", detail: x.detail, within: x.within });
          const mine = issues.filter((x) => /ask-att|lge|akl|akv|Attached/.test(J(x)));
          assert.deepEqual(mine, [], `${tag} ${where}: layout-lint`);
          const fit = await app.run(`(() => {
            const box = ${scope}, r = box.getBoundingClientRect();
            return [...box.querySelectorAll('li > *')].filter((e) => e.getBoundingClientRect().right > r.right + 0.5).map((e) => e.className || e.tagName);
          })()`);
          assert.deepEqual(fit, [], `${tag} ${where}: past its edge`);
          if (phone) {
            // A row's name takes the whole row (its ::before): the row is its tap area.
            const short = await app.run(`[...${scope}.querySelectorAll('button, a')].filter((b) => b.getClientRects().length && (b.classList.contains('lge-open') ? b.closest('li') : b).getBoundingClientRect().height < 44).map((b) => b.className + ':' + b.textContent.trim())`);
            assert.deepEqual(short, [], `${tag} ${where}: a control smaller than a finger`);
          }
          // The rows read in full (#19707): flat rows, never a subgrid; the label on them, a recording's caption under
          // its name, 8px between rows, a press on a caption reaching the name, no name underlined, the code face only
          // on an untitled file's own name.
          if (scope.includes(".lge")) {
            for (const [name, ok, detail] of judge(await app.run(GEOMETRY(scope)), { finger: phone, phone390: width === 390 })) assert.ok(ok, `${tag} ${where}: ${name}: ${detail}`);
          }
        };

        step(`${tag} the card's strip`);
        await card(app, discussion.id, project, TITLE);
        await app.until(`${CARD}.querySelectorAll('.ask-att .ask-att-pic img[src^="blob:"]').length === 1 && [...${CARD}.querySelectorAll('.ask-att-c')].some((b) => b.textContent.trim() === ${J(PAGE_TITLE)})`, 15_000);
        await check("the strip", `${CARD}.querySelector('.ask-att')`);

        step(`${tag} read in full, a recording playing and a clip that can't`);
        await readInFull(app, project, TITLE);
        await app.until(`document.querySelectorAll('.main.akv .lge li .lge-pic img[src^="blob:"]').length >= 3`, 15_000);
        await check("the rows", `document.querySelector('.main.akv .lge')`, true);
        await app.run(`${ROW("Voice-over")}.querySelector('button.lge-go').click(), ${ROW("launch.webm")}.querySelector('button.lge-go').click()`);
        await app.until(`!!${ROW("Voice-over")}.querySelector('audio.lge-au:not([hidden])') && ${ROW("launch.webm")}.querySelector('button.lge-go')?.textContent.trim() === 'Open'`, 15_000);
        await check("the rows, played", `document.querySelector('.main.akv .lge')`, true);
      }
    } finally {
      await app.close();
    }
  });
}
