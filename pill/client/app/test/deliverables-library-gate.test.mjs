// The Deliverables Library where the hub does not offer its grid (`deliverables_library_v2`, `src/features.ts`): one told
// to leave it out, as a hub from before it is. The list, whole, with where each file stands; no choice of Grid; and no
// file opened, nor what opens one loaded, whatever this device chose before. Then the same page as its hub becomes a
// Stable one told nothing, which offers the grid unasked, and one told to leave it out again.

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { GRID_OFF, seedLibrary } from "./deliverables-library-seed.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let app;
let world;
// The app outlives `before`, whose own signal node:test never aborts: `after` aborts this one.
const stop = new AbortController();
const open = () => app.run(`(__pill.go({ project: ${J(world.project)}, screen: { kind: "deliverables" } }), true)`);
const row = (name) => `[...document.querySelectorAll(".dlx-r")].find((e) => e.querySelector(".dlx-n")?.textContent === ${J(name)})`;
/** What was asked for to show a file by what is in it: its bytes, and the code that reads them. */
const opened = () => app.requests.map((r) => r.url).filter((u) => /\/files\/stream\/|\/assets\/(?:sittings|darkroom|pdf[.-]|engine|three|RoomEnvironment|\w*[wW]asm)/.test(u));

/** Counts what the page reads of the hub from here on, by name (`__reads`); the names in `__down` are refused, as with the line down. */
const watchReads = () =>
  app.run(`(() => { const p = __pill.the(); if (!p.__was) { p.__was = p.read; p.read = (name, ...a) => (window.__reads.push(name), window.__down?.includes(name) ? Promise.reject(new Error("offline")) : p.__was.call(p, name, ...a)); } window.__reads = []; return true; })()`);
const readsOf = (name) => app.run(`window.__reads.filter((r) => r === ${J(name)}).length`);

before(async () => {
  app = await withHubEnv(GRID_OFF, () => openApp({ width: 1440, height: 2600, webgl: true, hover: true, restartable: true, signal: stop.signal }));
  world = await seedLibrary(app.hub);
  await app.run(`(localStorage.setItem("pill.deliverables.view", "grid"), true)`);
  await app.watchFrames();
});
after(async () => {
  await app?.close();
  stop.abort();
});

test("a hub that does not offer it: the list, no choice of layout, and not one file opened", async () => {
  assert.equal(await app.run(`(__pill.the().status.features ?? []).includes("feat:deliverables_library_v2")`), false);
  await open();
  await app.until(`document.querySelectorAll(".dlx-r").length >= 30`, 30_000);
  // Every row has been read for where it stands, and time enough gone by for a tile to have asked for its file.
  await app.until(`!!(${row("Q4 budget.xlsx")})?.querySelector(".dlx-tok")`, 10_000);
  await sleep(2_500);
  assert.equal(await app.run(`document.querySelectorAll(".dlx-vw, .dlx-gl, .dlx-c, .dlx-show, .sp").length`), 0);
  assert.deepEqual(opened(), []);
  assert.equal(await app.run(`document.querySelectorAll(".dlx :is(iframe,canvas,video,audio,img:not(.dlx-pi *))").length`), 0);
  assert.equal(await app.run(`localStorage.getItem("pill.deliverables.view")`), "grid", "what this device chose is left as it was");
});

test("the list says what each file is and where it stands, and is searched by thread", async () => {
  const toks = (name) => app.run(`[...${row(name)}.querySelectorAll(".dlx-tok")].map((e) => e.textContent)`);
  assert.deepEqual(await toks("Q4 budget.xlsx"), ["Proposal", "Rev 2"], "a proposal that waits is never the live revision");
  assert.deepEqual(await toks("Launch poster.png"), ["Rev 2", "2 notes"]);
  const icon = (name) => app.run(`${row(name)}.querySelector(".dlx-i use")?.getAttribute("href")`);
  const icons = await Promise.all(["Launch plan.md", "Founder interview.wav", "Launch film.mp4", "Launch Review Deck.pptx", "Drive gear.stl"].map(icon));
  assert.equal(new Set(icons).size, 5, J(icons));
  await app.run(`(() => { const i = document.querySelector(".dlx-q input"); i.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(i, "carrier routing"); i.dispatchEvent(new Event("input", { bubbles: true })); return true; })()`);
  await app.until(`!!(${row("router.py")}) && !(${row("Launch plan.md")})`, 5_000);
  await app.run(`(() => { const i = document.querySelector(".dlx-q input"); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(i, ""); i.dispatchEvent(new Event("input", { bubbles: true })); return true; })()`);
  await app.until(`!!(${row("Launch plan.md")})`, 5_000);
});

test("the list read again asks where each file on screen stands no more than once", async () => {
  // The rows a search brought back have asked for theirs.
  await sleep(2_000);
  await watchReads();
  await app.until(`window.__reads.includes("deliverables.list")`, 45_000);
  await sleep(1_000);
  const [asked, rows] = [await readsOf("deliverables.get"), await app.run(`document.querySelectorAll(".dlx-r").length`)];
  assert.ok(asked <= rows, `${asked} asked of ${rows}`);
});

test("a revision is said by the list itself, before a file's own record is read; one that did not come is asked for again", async () => {
  await app.run(`(window.__down = ["deliverables.get"], __pill.go({ project: null, screen: { kind: "needs" } }), true)`);
  await app.until(`!document.querySelector(".dlx-r")`, 10_000);
  await open();
  await app.until(`document.querySelectorAll(".dlx-r").length >= 30`, 30_000);
  const toks = (name) => `[...(${row(name)}).querySelectorAll(".dlx-tok")].map((e) => e.textContent).join()`;
  await sleep(1_000);
  assert.ok((await readsOf("deliverables.get")) > 0);
  // The list counts a proposal with the rest: which is live, only its record says.
  assert.deepEqual([await app.run(toks("Launch poster.png")), await app.run(toks("Q4 budget.xlsx"))], ["Rev 2", "Rev 3"]);
  await app.run(`(window.__down = [], true)`);
  await app.until(`${toks("Q4 budget.xlsx")} === "Proposal,Rev 2" && ${toks("Launch poster.png")} === "Rev 2,2 notes"`, 45_000);
});

test("a row opens its file", async () => {
  await app.run(`(${row("Launch plan.md")}.click(), true)`);
  await app.until(`location.hash.includes(${J(world.files["Launch plan.md"])})`, 10_000);
});

test("the hub is told nothing: the grid is there on a Stable one; told to leave it out again, and it is gone", async () => {
  await app.run(`(localStorage.removeItem("pill.deliverables.view"), true)`);
  await app.send("Page.navigate", { url: "about:blank" });
  await app.restartHub("1.0.1", { PILL_HUB_FEATURES: " " });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/` });
  await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 60_000);
  await open();
  await app.until(`document.querySelectorAll(".dlx-c").length >= 30 && !!document.querySelector(".dlx-vw")`, 30_000);
  await app.until(`document.querySelectorAll(".dlx-show[data-drawn]").length >= 10`, 60_000);
  assert.ok(opened().some((u) => /\/files\/stream\//.test(u)) && opened().some((u) => /\/assets\/sittings/.test(u)), "and this is how the test above would have seen a file opened");

  // The page open all the while.
  await app.restartHub("1.0.1", GRID_OFF);
  await app.until(`document.querySelectorAll(".dlx-r").length >= 30 && !document.querySelector(".dlx-c, .dlx-vw, .sp")`, 60_000);
});
