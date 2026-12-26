// The Deliverables Library under a hand, on the real app and hub: every file's tile drawn from what is in it, none left
// empty; what a tile off the screen holds; its live revision while a proposal waits; search by thread; Grid first, and the
// choice of List or Grid kept. On a hub that offers the grid; one that does not is deliverables-library-gate.test.mjs's,
// files made to do harm deliverables-library-hostile.test.mjs's, and what each file is read into -specimens.test.mjs's.

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { GRID_ON, seedLibrary } from "./deliverables-library-seed.mjs";
import { cmd, hubRead } from "./deliverables-seed.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";

const J = JSON.stringify;
let app;
let world;
const go = (screen, project = world.project) => app.run(`__pill.go({ project: ${J(project)}, screen: ${J(screen)} })`);
const tile = (name) => `[...document.querySelectorAll(".dlx-c")].find((e) => e.querySelector(".dlx-n")?.textContent === ${J(name)})`;
const size = (width, height) => app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: false });
const DRAWN = `document.querySelectorAll(".dlx-show[data-drawn]").length`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
/** Counts what the page reads of the hub from here on, by name (`__reads`); the names in `__down` are refused, as with the line down. */
const watchReads = () =>
  app.run(`(() => { const p = __pill.the(); if (!p.__was) { p.__was = p.read; p.read = (name, ...a) => (window.__reads.push(name), window.__down?.includes(name) ? Promise.reject(new Error("offline")) : p.__was.call(p, name, ...a)); } window.__reads = []; return true; })()`);
const readsOf = (name) => app.run(`window.__reads.filter((r) => r === ${J(name)}).length`);

// The app outlives `before`, whose own signal node:test never aborts: `after` aborts this one.
const stop = new AbortController();
before(async () => {
  app = await withHubEnv(GRID_ON, () => openApp({ width: 1440, height: 2600, webgl: true, hover: true, signal: stop.signal }));
  await app.listen();
  world = await seedLibrary(app.hub);
  await go({ kind: "deliverables" });
  await app.until(`document.querySelectorAll(".dlx-c").length >= 30`, 30_000);
});
after(async () => {
  await app?.close();
  stop.abort();
});

test("a device that never chose opens on the grid, and nothing is written for it", async () => {
  assert.equal(await app.run(`localStorage.getItem("pill.deliverables.view")`), null);
  assert.equal(await app.run(`document.querySelectorAll(".dlx-r").length`), 0);
  assert.deepEqual(await app.run(`[...document.querySelectorAll(".dlx-vw button")].map((b) => [b.getAttribute("aria-label"), b.getAttribute("aria-pressed") ?? b.getAttribute("aria-checked") ?? b.getAttribute("aria-selected")])`), [["Grid", "true"], ["List", "false"]]);
});

test("every file is drawn as its own family's specimen, each with its measure, and nothing left empty", async () => {
  assert.deepEqual(world.missed, []);
  await app.until(`${DRAWN} === document.querySelectorAll(".dlx-c").length`, 90_000);
  const got = Object.fromEntries(await app.run(`[...document.querySelectorAll(".dlx-c")].map((e) => [e.querySelector(".dlx-n").textContent, [e.querySelector(".sp > *")?.classList[0], e.querySelector(".dlx-plate").textContent.trim()]])`));
  const want = {
    "Launch plan.md": ["sp-prose", / words$/], "Board letter.docx": ["sp-prose", / words$/], "Press note.rtf": ["sp-prose", / words$/], "Handover.txt": ["sp-prose", / words$/],
    "Q4 budget.xlsx": ["sp-ledger", /^3 sheets$/], "Regional orders.csv": ["sp-ledger", /^\d+ rows$/], "Signups.jsonl": ["sp-ledger", /^41 rows$/],
    "pricing.ts": ["sp-code", /^TypeScript$/], "router.py": ["sp-code", /^Python$/], "release flags.json": ["sp-code", /^JSON$/], "Volume steps.diff": ["sp-code", /^\+5 −2$/],
    "Launch poster.png": ["sp-picture", /^1200 × 800$/], "Mark, ink.svg": ["sp-picture", /^240 × 120$/],
    "Founder interview.wav": ["sp-sound", /^1:14$/], "Launch film.mp4": ["sp-picture", /^0:06$/],
    "Launch brief.pdf": ["sp-folio", /^3 pages$/], "Launch Review Deck.pptx": ["sp-deck", /^6 slides$/],
    "Checkout walkthrough.html": ["sp-site", /^Web page$/], "Orders dashboard.html": ["sp-site", /^Web page$/],
    "Drive gear.stl": ["sp-picture", / faces$/], "Capsule.glb": ["sp-picture", / faces$/],
    "Brand kit.zip": ["sp-pack", /^14 files$/], "Floor plan.dwg": ["sp-plain", /^47 KB$/], "Launch archive.pillpack": ["sp-plain", / KB$/],
  };
  for (const [name, [kind, measure]] of Object.entries(want)) {
    assert.equal(got[name]?.[0], kind, `${name}: ${J(got[name])}`);
    assert.match(got[name][1], measure, name);
  }
  assert.deepEqual(app.said.filter((x) => x.level === "error").map((x) => x.text), [], "nothing went wrong on the way");
});

test("no editor, player, frame or canvas is mounted for a tile, and every picture in one loads", async () => {
  assert.equal(await app.run(`document.querySelectorAll(".dlx :is(iframe,canvas,video,audio,.dlv)").length`), 0);
  assert.deepEqual(await app.run(`[...document.querySelectorAll(".dlx-show img")].filter((i) => !(i.complete && i.naturalWidth > 0)).map((i) => i.closest(".dlx-c").querySelector(".dlx-n").textContent)`), []);
});

test("a web page is a picture of itself: its script never ran, and nothing it names was fetched", async () => {
  assert.equal(await app.run(`${tile("Checkout walkthrough.html")}.querySelector(".sp-address").textContent`), "Checkout walkthrough", "not the title its script would set");
  assert.equal(await app.run(`performance.getEntriesByType("resource").filter((r) => r.name.includes("example.com")).length`), 0);
  assert.match(await app.run(`${tile("Orders dashboard.html")}.querySelector(".sp-said").textContent`), /Orders dashboard.*Live orders by region/, "a page only its script draws is said in its own words");
});

test("a waiting proposal is said, and never taken for the live revision", async () => {
  assert.deepEqual(await app.run(`[...${tile("Q4 budget.xlsx")}.querySelectorAll(".dlx-tok")].map((e) => e.textContent)`), ["Proposal", "Rev 2"]);
  assert.deepEqual(await app.run(`[...${tile("Launch poster.png")}.querySelectorAll(".dlx-tok")].map((e) => e.textContent)`), ["Rev 2", "2 notes"]);
});

test("a tile well off the screen lets go of what it drew, and has it again at once when it is back", async () => {
  await size(1440, 700);
  const scroller = `(() => { let s = document.querySelector(".dlx-c"); while (s && !(s.scrollHeight > s.clientHeight + 40 && /auto|scroll/.test(getComputedStyle(s).overflowY))) s = s.parentElement; return s; })()`;
  await app.until(`${DRAWN} < document.querySelectorAll(".dlx-c").length`, 10_000);
  const first = `${tile("Launch plan.md")}.querySelector(".dlx-show").hasAttribute("data-drawn")`;
  assert.equal(await app.run(first), true);
  await app.run(`(${scroller}.scrollTop = 1e6, true)`);
  await app.until(`!${first}`, 10_000);
  assert.equal(await app.run(`${tile("Launch plan.md")}.querySelectorAll(".sp").length`), 0, "nothing of it is left on the page");
  await app.run(`(${scroller}.scrollTop = 0, true)`);
  await app.until(first, 2_000);
  assert.equal(await app.run(`${tile("Launch plan.md")}.querySelector(".sp").hasAttribute("data-fresh")`), false, "kept, not read again");
  await size(1440, 2600);
});

test("the list read again asks where each file on screen stands, once; no file is opened, and nothing is drawn again", async () => {
  await app.until(`${DRAWN} === document.querySelectorAll(".dlx-c").length`, 90_000);
  // Long enough for what was read as they were drawn to be old.
  await sleep(26_000);
  await watchReads();
  const streamed = () => app.run(`performance.getEntriesByType("resource").filter((r) => r.name.includes("/files/stream/")).length`);
  const was = await streamed();
  const toks = () => app.run(`[...${tile("Launch plan.md")}.querySelectorAll(".dlx-tok")].map((e) => e.textContent)`);
  assert.deepEqual(await toks(), ["1 note"]);
  // A note moves neither its file's time nor how many revisions it has had: the list says the same of it as before.
  const id = world.files["Launch plan.md"];
  const { head, deliverable } = hubRead(app.hub, "deliverables.get", { deliverable: id });
  cmd(app.hub, "deliverable.note_add", { deliverable: id, revision: head.id, selector: { kind: "whole" }, body: "Say when it ends as well.", send: true }, deliverable.thread);
  await app.run(`(document.querySelectorAll(".sp").forEach((e) => (e.__same = true)), true)`);
  await app.until(`window.__reads.includes("deliverables.list")`, 45_000);
  await sleep(1_000);
  await app.until(`[...${tile("Launch plan.md")}.querySelectorAll(".dlx-tok")].some((e) => e.textContent === "2 notes")`, 10_000);
  const [asked, tiles] = [await readsOf("deliverables.get"), await app.run(`document.querySelectorAll(".dlx-c").length`)];
  assert.ok(asked > 0 && asked <= tiles, `${asked} asked of ${tiles}`);
  assert.equal(await streamed(), was, "no file was opened for it");
  assert.equal(await app.run(`[...document.querySelectorAll(".dlx-show")].filter((e) => !e.querySelector(".sp")?.__same).length`), 0);
});

test("search finds a file by the thread it came out of", async () => {
  const type = (text) => app.run(`(() => { const i = document.querySelector(".dlx-q input"); i.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(i, ${J(text)}); i.dispatchEvent(new Event("input", { bubbles: true })); return true; })()`);
  await type("carrier routing");
  await app.until(`document.querySelectorAll(".dlx-c").length > 0 && !(${tile("Launch plan.md")})`, 5_000);
  assert.equal(await app.run(`!!(${tile("router.py")})`), true, "its thread's words, though its name has none of them");
  await type("");
  await app.until(`!!(${tile("Launch plan.md")})`, 5_000);
});

test("List and Grid are this device's choice, kept", async () => {
  await app.run(`document.querySelector('.dlx-vw button[aria-label="List"]').click()`);
  await app.until(`document.querySelectorAll(".dlx-r").length >= 30 && !document.querySelector(".dlx-c")`, 5_000);
  assert.equal(await app.run(`localStorage.getItem("pill.deliverables.view")`), "list");
  await app.send("Page.reload", { ignoreCache: false });
  await app.until(`typeof __pill !== "undefined" && document.querySelectorAll(".dlx-r").length >= 30`, 30_000);
  await app.run(`document.querySelector('.dlx-vw button[aria-label="Grid"]').click()`);
  await app.until(`document.querySelectorAll(".dlx-c").length >= 30`, 5_000);
  assert.equal(await app.run(`localStorage.getItem("pill.deliverables.view")`), "grid");
});

test("a deck says how many slides it has as every other tile says its measure, in a pill of the same make", async () => {
  await app.until(`!!${tile("Launch Review Deck.pptx")}?.querySelector(".sp-count")`, 30_000);
  const make = (el) => app.run(`(() => { const e = ${el}, c = getComputedStyle(e), r = e.getBoundingClientRect(); return { h: r.height, round: parseFloat(c.borderRadius) >= r.height / 2, ground: c.backgroundColor, ink: c.color, font: c.font, icon: !!e.querySelector(".ic") }; })()`);
  assert.deepEqual(await make(`${tile("Launch Review Deck.pptx")}.querySelector(".sp-count")`), await make(`${tile("pricing.ts")}.querySelector(".dlx-plate")`));
  assert.deepEqual(await app.run(`(() => { const t = ${tile("Launch Review Deck.pptx")}, c = t.querySelector(".sp-count").getBoundingClientRect(); return [getComputedStyle(t.querySelector(".dlx-plate")).display, [...t.querySelectorAll(".sp-deck img")].some((i) => { const r = i.getBoundingClientRect(); return r.width > 0 && r.right > c.left + 0.5 && r.bottom > c.top + 0.5; })]; })()`), ["none", false], "said once, over no slide");
});

test("the choice made stands off its track, in Dark and in Light", async () => {
  const ratio = `(() => { const lum = (css) => { const c = document.createElement("canvas").getContext("2d"); c.fillStyle = css; c.fillRect(0, 0, 1, 1); const [r, g, b] = [...c.getImageData(0, 0, 1, 1).data].map((v) => ((v /= 255), v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
    return [".dlx-k", ".dlx-vw"].map((q) => { const track = document.querySelector(q), [a, b] = [track, track.querySelector('[aria-checked="true"]')].map((e) => lum(getComputedStyle(e).backgroundColor) + 0.05); return Math.max(a, b) / Math.min(a, b); }); })()`;
  try {
    for (const mode of ["dark", "light"]) {
      await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), true)`);
      await app.send("Page.reload", { ignoreCache: false });
      await app.until(`typeof __pill !== "undefined" && document.querySelectorAll(".dlx-c").length >= 30`, 30_000);
      for (const got of await app.run(ratio)) assert.ok(got >= 1.45, `${mode}: ${got.toFixed(2)}`);
    }
  } finally {
    await app.run(`(localStorage.removeItem("pill.theme"), true)`);
  }
});

test("where the keys are shows on a tile and on a row: a tint and never a ring, and in High Contrast a tile's edge alone, or the system's selection in the app's own ring", async () => {
  const pick = (view) => app.run(`(document.querySelector('.dlx-vw button[aria-label="${view}"]').click(), true)`);
  const at = (what, on, part) =>
    app.run(`(() => { const e = document.querySelectorAll(${J(what)})[1]; const look = () => { const c = getComputedStyle(e${part ? `, ${J(part)}` : ""}); return [c.backgroundColor, parseFloat(c.borderTopWidth), c.outlineStyle]; }; document.activeElement?.blur?.(); const rest = look(); e.focus({ focusVisible: true }); const now = look(), sys = Object.assign(document.createElement("i"), { style: "forced-color-adjust:none;color:Highlight" }); document.body.append(sys); const got = { on: e.matches(":focus-visible"), tint: rest[0] !== now[0], edge: now[1], ring: now[2], system: now[0] === getComputedStyle(sys).color }; sys.remove(); e.blur(); return ${on}; })()`);
  await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
  try {
    assert.deepEqual(await at(".dlx-cb", "[got.on, got.tint, got.edge, got.ring]", "::after"), [true, true, 0, "none"]);
    await pick("List");
    await app.until(`document.querySelectorAll(".dlx-r").length >= 30`, 5_000);
    assert.deepEqual(await at(".dlx-r", "[got.on, got.tint, got.edge, got.ring]"), [true, true, 0, "none"]);
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "forced-colors", value: "active" }] });
    assert.deepEqual(await at(".dlx-r", "[got.on, got.system, got.ring]"), [true, true, "solid"]);
    await pick("Grid");
    await app.until(`document.querySelectorAll(".dlx-c").length >= 30`, 5_000);
    assert.deepEqual(await at(".dlx-cb", "[got.on, got.edge, got.ring]", "::after"), [true, 3, "none"]);
    assert.deepEqual(await at(".dlx-cb", "[got.on, got.ring]"), [true, "none"], "one edge round the whole tile, and no ring round its words inside it");
    assert.equal(await app.run(`getComputedStyle(document.querySelector(".dlx-show")).borderTopWidth`), "1px", "a tile has an edge of its own there");
  } finally {
    await app.send("Emulation.setEmulatedMedia", { features: [] });
    await pick("Grid");
  }
});

test("on a phone no tile's press reaches over the next one's, and each is a finger's at the least", async () => {
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 0, mobile: true });
    await app.until(`document.documentElement.dataset.uAt === "phone" && getComputedStyle(document.querySelector(".dlx-gl")).gridTemplateColumns.split(" ").length === 2`, 10_000);
    const press = await app.run(`[...document.querySelectorAll(".dlx-gl")].flatMap((g) => { const all = [...g.querySelectorAll(".dlx-c")].map((c) => { const r = c.getBoundingClientRect(), a = getComputedStyle(c.querySelector(".dlx-cb"), "::after"); return { l: r.left + parseFloat(a.left), r: r.right - parseFloat(a.right), t: r.top + parseFloat(a.top), b: r.bottom - parseFloat(a.bottom) }; });
      return all.flatMap((x, i) => [...(x.r - x.l < 44 || x.b - x.t < 44 ? ["small " + i] : []), ...all.slice(i + 1).filter((y) => x.l < y.r - 0.1 && y.l < x.r - 0.1 && x.t < y.b - 0.1 && y.t < x.b - 0.1).map(() => "over " + i)]); })`);
    assert.deepEqual(press, []);
    // The search and the choice of layout beside it are one height, and the choice made no narrower than it is tall.
    const [q, v, w, h] = await app.run(`(() => { const box = (s) => document.querySelector(s).getBoundingClientRect(), on = box('.dlx-vw [aria-checked="true"]'); return [box(".dlx-q").height, box(".dlx-vw").height, on.width, on.height]; })()`);
    assert.ok(q === v && w >= h, J([q, v, w, h]));
  } finally {
    await size(1440, 2600);
  }
});

test("a file the line could not reach is said by its kind, and drawn as itself once it can be: never kept as unknown", async () => {
  await app.send("Network.enable");
  await app.send("Network.setBlockedURLs", { urls: ["*/files/stream/*"] });
  await app.send("Page.reload", { ignoreCache: false });
  await app.until(`typeof __pill !== "undefined" && document.querySelectorAll(".dlx-c").length >= 30`, 30_000);
  await app.until(`!!(${tile("Launch plan.md")})?.querySelector(".sp-plain")`, 20_000);
  await app.send("Network.setBlockedURLs", { urls: [] });
  // Nothing pressed or scrolled: it is tried again by itself.
  await app.until(`!!(${tile("Launch plan.md")})?.querySelector(".sp-prose")`, 30_000);
  await app.until(`!!(${tile("Launch brief.pdf")})?.querySelector(".sp-folio")`, 60_000);
});

test("what draws files, if it did not load, is asked for again once the hub answers", async () => {
  await app.send("Network.setBlockedURLs", { urls: ["*/assets/sittings*"] });
  await app.send("Page.reload", { ignoreCache: false });
  await app.until(`typeof __pill !== "undefined" && document.querySelectorAll(".dlx-c").length >= 30`, 30_000);
  await sleep(4_000);
  // The app reloads itself once for a part that does not load.
  await app.until(`typeof __pill !== "undefined" && document.querySelectorAll(".dlx-c").length >= 30`, 30_000);
  assert.equal(await app.run(DRAWN), 0);
  await app.send("Network.setBlockedURLs", { urls: [] });
  await app.until(`${DRAWN} > 10`, 60_000);
});

test("a file the app stopped on is said by its kind when the app is opened again; the rest as themselves", async () => {
  const id = world.files["Interview notes.md"];
  const key = `${id}|${hubRead(app.hub, "deliverables.get", { deliverable: id }).head.id}`;
  // As a tab that stopped leaves it: nothing had the time to say it was only left.
  const { identifier } = await app.send("Page.addScriptToEvaluateOnNewDocument", { source: `sessionStorage.setItem("pill.deliverables.opening", ${J(J({ open: [key], shut: [] }))})` });
  await app.send("Page.reload", { ignoreCache: false });
  await app.until(`typeof __pill !== "undefined" && !!(${tile("Interview notes.md")})?.querySelector(".sp") && !!(${tile("Launch plan.md")})?.querySelector(".sp")`, 60_000);
  const kind = (name) => app.run(`${tile(name)}.querySelector(".sp > *").classList[0]`);
  assert.deepEqual([await kind("Interview notes.md"), await kind("Launch plan.md")], ["sp-plain", "sp-prose"]);
  await app.send("Page.removeScriptToEvaluateOnNewDocument", { identifier });
});

test("a press anywhere on a tile opens its file", async () => {
  const at = await app.run(`(() => { const r = ${tile("Launch plan.md")}.querySelector(".dlx-show").getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`);
  for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at, button: "left", clickCount: 1 });
  await app.until(`location.hash.includes(${J(world.files["Launch plan.md"])})`, 10_000);
});
