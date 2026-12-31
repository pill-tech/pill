// When the Deliverables Library reads a file, and how it asks for it (`src/deliverables/library/sittings.ts`): over a
// relay no more than a card shows and no further once its tile has gone, the heavy ones in their own turn, and never
// again one that stopped the app. Pure: the hub's address, the reads and what draws a file are stand-ins of this test's.

import { beforeEach, test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const kept = new Map();
const onDevice = new Map();
globalThis.localStorage = { getItem: (k) => onDevice.get(k) ?? null, setItem: (k, v) => void onDevice.set(k, v) };
globalThis.sessionStorage = { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, v) };
/** What the stand-ins do, and what was asked of them. */
const T = (globalThis.__sit = { address: null, sit: null, asked: [], sat: [] });
const sitters = ["sitDeck", "sitFilm", "sitFolio", "sitModel", "sitPicture", "sitSite", "sitSound"];
const STUBS = {
  "../adapters/shared": `const fetchBounded = async () => ({ s: "ok", bytes: new TextEncoder().encode("# Words") }), textOf = (b) => new TextDecoder().decode(b);`,
  "../adapters/safety": `const PREVIEW_MOST = 1 << 20, TEXT_MOST = 1 << 20, isGzip = () => false;`,
  "../adapters/longText": `const rangeReadOf = () => async () => ({ bytes: new Uint8Array(8) });`,
  "../hubBridge": `const TOO_LARGE_TO_SHOW = "Too large to show", fileAddressOf = (...a) => (globalThis.__sit.asked.push(a), globalThis.__sit.address(...a));`,
  "../localBytes": `const dropLocalFile = () => {}, holdLocalFile = () => "blob:held", localFileOf = () => null;`,
  "../office/wasmClient": `const sharedOfficeWasm = () => { throw new Error("not here"); };`,
  "../release/releaseTypes": `const isReleaseMediaType = () => false, parseReleasePayload = () => null, releasePlatformLabel = () => "", versionSummary = () => "", webDeployEnvLabel = () => "", webDeployStatusLabel = () => "";`,
  "./darkroom": `const askOffice = null, officeBytes = null, openWorkbook = null, ${sitters.map((k) => `${k} = (s) => (globalThis.__sit.sat.push(s.name), globalThis.__sit.sit(s))`).join(", ")};`,
};
const fresh = () => load("deliverables/library/sittings", STUBS);
/** As `fresh`, with the bytes held on this device really held and read, and no more of them than was asked for: a file past that is refused, as the app's own reads do. */
const freshHeld = () => {
  const { "../localBytes": _held, ...rest } = STUBS;
  return load("deliverables/library/sittings", {
    ...rest,
    "../adapters/shared": `import { readHeldBounded } from "../localBytes"; const fetchBounded = (url, most, signal) => readHeldBounded(url, most, signal), textOf = (b) => new TextDecoder().decode(b);`,
    "../adapters/longText": `import { localFileOf as heldAt } from "../localBytes"; const rangeReadOf = (url) => async (at, length) => ({ bytes: new Uint8Array(await heldAt(url).slice(at, at + length).arrayBuffer()) });`,
  });
};
const PICTURE = { k: "picture", src: "", w: 1, h: 1, fit: "mat", mat: "", clear: false, edge: "" };
let made = 0;
const detail = (over = {}, head = {}) => ({ deliverable: { id: `del_${++made}`, name: "a.png", media_type: "image/png", source: { kind: "artifact" }, rev: 1, ...over }, head: { id: `rev_${made}`, byte_size: 40, ...head } });
/** What a tile is given first. The tile is then let go: one not reached is tried again 4 s on, in whichever test runs by then. */
const first = (ask) => {
  let letGo;
  return new Promise((ok) => (letGo = ask(ok))).finally(() => letGo?.());
};
const drawn = (S, d) => first((ok) => S.askSpecimen(d, (s) => ok(s)));
const turn = () => new Promise((r) => setTimeout(r, 5));

beforeEach(() => {
  kept.clear();
  onDevice.clear();
  Object.assign(T, { address: async () => ({ url: "/files/1", local: false }), sit: async () => PICTURE, asked: [], sat: [] });
});

test("a file is asked for as a card's, and the asking stops with its tile", async () => {
  const S = await fresh();
  const d = detail();
  T.address = () => new Promise(() => {});
  const letGo = S.askSpecimen(d, () => assert.fail("its tile has gone"));
  await turn();
  const [record, head, disposition, opts] = T.asked[0];
  assert.deepEqual([record, head, disposition, opts.card], [d.deliverable, d.head, undefined, true]);
  assert.equal(opts.stopped(), false);
  letGo();
  assert.equal(opts.stopped(), true);
});

test("one too large to be read over the line is said by its kind, and not asked for again", async () => {
  const S = await fresh();
  const d = detail({ name: "film.mp4", media_type: "video/mp4" }, { byte_size: 9e8 });
  T.address = async () => Promise.reject(new Error("Too large to show"));
  const s = await drawn(S, d);
  assert.deepEqual([s.k, s.size], ["plain", 9e8]);
  await drawn(S, d);
  assert.equal(T.asked.length, 1, "kept as what is known of it");
});

test("a heavy file waits its turn though only its path or its type says what it is", async () => {
  const S = await fresh();
  const [one, two] = [detail({ name: "Launch brief", media_type: "application/octet-stream", source: { kind: "node", path: "/w/brief.pdf" } }), detail({ name: "Drive gear", media_type: "application/octet-stream", source: { kind: "node", path: "/w/gear.glb" } })];
  let end;
  T.sit = () => new Promise((r) => (end = () => r(PICTURE)));
  const both = [drawn(S, one), drawn(S, two)];
  await turn();
  assert.deepEqual(T.sat, ["Launch brief"], "one at a time");
  end();
  await both[0];
  await turn();
  assert.deepEqual(T.sat, ["Launch brief", "Drive gear"]);
  end();
  await both[1];
});

test("a file the app stopped on is said by its kind when it is opened again, and only that one", async () => {
  const S = await fresh();
  const [stops, fine] = [detail(), detail()];
  await drawn(S, fine);
  T.sit = () => new Promise(() => {});
  S.askSpecimen(stops, () => {});
  await turn();
  // The app is gone, and is opened again in the same tab.
  T.sit = async () => PICTURE;
  T.sat = [];
  const again = await fresh();
  assert.equal((await drawn(again, stops)).k, "plain");
  assert.deepEqual(T.sat, [], "nothing opened it");
  assert.equal((await drawn(again, fine)).k, "picture");
  assert.equal((await drawn(again, { ...stops, head: { ...stops.head, id: "rev_next" } })).k, "picture", "its next revision is another file");
});

test("a drawing that held the app up is said by its kind from then on, in any tab, until its next revision", async (t) => {
  let ahead = 0;
  const real = Date.now;
  t.mock.method(Date, "now", () => real() + ahead);
  const S = await fresh();
  const [slow, quick] = [detail({ name: "a.svg" }), detail({ name: "b.svg" })];
  T.sit = (s) => s.timed(async () => ((ahead += s.name === "a.svg" ? 3_000 : 100), PICTURE));
  assert.deepEqual([(await drawn(S, slow)).k, (await drawn(S, quick)).k], ["plain", "picture"]);
  T.sat = [];
  // Another tab: nothing of this one's is there but what the device keeps.
  kept.clear();
  const again = await fresh();
  assert.deepEqual([(await drawn(again, slow)).k, (await drawn(again, quick)).k], ["plain", "picture"]);
  assert.deepEqual(T.sat, ["b.svg"], "the slow one was never opened again");
  assert.equal((await drawn(again, { ...slow, head: { ...slow.head, id: "rev_next" } })).k, "plain", "its next revision is drawn, and is as slow");
  assert.deepEqual(T.sat, ["b.svg", "a.svg"]);
});

test("one stopped where it held up nothing is known from then on too, in any tab, until its next revision", async () => {
  const S = await fresh();
  const slow = detail({ name: "a.svg" });
  T.sit = async (s) => (s.late(), Promise.reject(new Error("Too slow to be drawn")));
  assert.equal((await drawn(S, slow)).k, "plain");
  kept.clear();
  T.sit = async () => PICTURE;
  T.sat = [];
  const again = await fresh();
  assert.equal((await drawn(again, slow)).k, "plain");
  assert.deepEqual(T.sat, [], "nothing opened it");
  assert.equal((await drawn(again, { ...slow, head: { ...slow.head, id: "rev_next" } })).k, "picture");
});

test("a drawing that held the app up is known though the page was reloaded or put away for it", async (t) => {
  let ahead = 0;
  const real = Date.now;
  t.mock.method(Date, "now", () => real() + ahead);
  const heard = {};
  const page = { hidden: false, addEventListener: (what, on) => (heard[what] = on) };
  t.after(() => (delete globalThis.addEventListener, delete globalThis.document));
  Object.assign(globalThis, { addEventListener: (what, on) => (heard[what] = on), document: page });
  for (const [how, leave] of [["reloaded", () => heard.pagehide()], ["put away", () => ((page.hidden = true), heard.visibilitychange())]]) {
    const S = await fresh();
    heard.pageshow();
    const d = detail({ name: "a.svg" });
    let end;
    T.sit = (s) => s.timed(() => new Promise((ok) => (end = ok)));
    S.askSpecimen(d, () => {});
    await turn();
    ahead += 30_000;
    leave();
    if (how === "put away") end(PICTURE);
    await turn();
    page.hidden = false;
    // A new start, on the same device.
    kept.clear();
    T.sit = async () => PICTURE;
    T.sat = [];
    assert.equal((await drawn(await fresh(), d)).k, "plain", how);
    assert.deepEqual(T.sat, [], `${how}: it is not opened again`);
  }
});

test("a drawing that ended the app is not drawn in the next tab; one being drawn in another tab now is asked for again", async (t) => {
  let ahead = 0;
  const real = Date.now;
  t.mock.method(Date, "now", () => real() + ahead);
  const S = await fresh();
  const stops = detail({ name: "a.svg" });
  T.sit = (s) => s.timed(() => new Promise(() => {}));
  S.askSpecimen(stops, () => {});
  await turn();
  kept.clear();
  T.sit = async () => PICTURE;
  T.sat = [];
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const soon = await fresh();
  assert.equal((await drawn(soon, stops)).k, "plain");
  assert.deepEqual(T.sat, [], "not known yet: its kind, until it is");
  ahead += 5_000;
  assert.equal((await drawn(await fresh(), stops)).k, "plain");
  assert.deepEqual(T.sat, []);
  assert.deepEqual(JSON.parse(onDevice.get("pill.deliverables.slow")), { slow: [`${stops.deliverable.id}|${stops.head.id}`], begun: [] });
  // As the next test starts: nothing known of it on the device, and the clock running on.
  onDevice.clear();
  t.mock.timers.tick(5_000);
  for (let i = 0; i < 50; i++) await new Promise((r) => setImmediate(r));
  assert.deepEqual(T.sat, [], "its tile was let go, and it is not tried again");
});

test("a page an agent wrote is read as the file it is opened as: its words from whoever has them, never from the hub's files, and once", async () => {
  const S = await fresh();
  const words = { md: 0, html: 0 };
  const ask = (page, text) => first((ok) => S.askPage({ revs: 2, ...page }, async () => (words[page.ext]++, text), (s, isNew) => ok([s, isNew])));
  const [plan, isNew] = await ask({ id: "pag_1", name: "Rollout plan v1.2", ext: "md" }, "# Words");
  assert.deepEqual([plan.k, plan.title, isNew], ["prose", "Words", true]);
  await ask({ id: "pag_2", name: "Board", ext: "html" }, "<h1>Board</h1>");
  assert.deepEqual(T.sat, ["Board.html"], "a web page goes the way of any other, its walls and its clock with it");
  assert.equal((await ask({ id: "pag_1", name: "Rollout plan v1.2", ext: "md" }, "# Words"))[1], false, "kept, by its version");
  assert.deepEqual([words, T.asked], [{ md: 1, html: 1 }, []]);
  await ask({ id: "pag_1", name: "Rollout plan v1.2", ext: "md", revs: 3 }, "# Words");
  assert.equal(words.md, 2, "its next version is another page");
});

test("a page whose words did not come is said by its kind, never kept as that; and one left is let go", async () => {
  const S = await fresh();
  const page = { id: "pag_9", name: "Rollout plan", ext: "md", revs: 1 };
  let leave;
  const s = await new Promise((ok) => (leave = S.askPage(page, async () => Promise.reject(new Error("offline")), ok)));
  // Else it is tried again, for as long as its tile is there.
  leave();
  assert.deepEqual([s.k, s.ext], ["plain", "md"]);
  assert.equal((await new Promise((ok) => S.askPage(page, async () => "# Words", ok))).k, "prose", "read again as soon as it is asked for");
  let come;
  const letGo = S.askPage({ ...page, revs: 2 }, () => new Promise((ok) => (come = ok)), () => assert.fail("its tile has gone"));
  await turn();
  letGo();
  come("# Words");
  await turn();
});

/** The line as a test has it: down or up, time in its hands, and what is kept to be asked for when it is back (`DeliverablesIndex.tsx`'s `missedBy`). */
function outage(t) {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const settle = async () => {
    for (let i = 0; i < 50; i++) await new Promise((r) => setImmediate(r));
  };
  const L = { down: true, asked: 0, missed: 0, kept: new Set(), given: [] };
  L.on = (s, isNew, reached) => L.given.push([s.k, isNew, reached]);
  L.missedBy = (ask) => (L.missed++, L.kept.add(ask), () => void L.kept.delete(ask));
  L.reach = async (what) => (L.asked++, L.down ? Promise.reject(new Error("offline")) : what);
  L.wait = async (ms) => (t.mock.timers.tick(ms), await settle());
  L.back = async () => {
    const all = [...L.kept];
    L.kept.clear();
    for (const ask of all) ask();
    await settle();
  };
  return L;
}

test("a file or a page the line fails through every try is asked for once more as the list is next read, and drawn", async (t) => {
  for (const [what, k, ask] of [
    ["page", "prose", (S, L) => S.askPage({ id: "pag_out", name: "Rollout plan", ext: "md", revs: 1 }, () => L.reach("# Words"), L.on, L.missedBy)],
    ["file", "picture", (S, L) => ((T.address = () => L.reach({ url: "/files/1", local: false })), S.askSpecimen(detail(), L.on, L.missedBy))],
  ]) {
    await t.test(what, async (t) => {
      const [S, L] = [await fresh(), outage(t)];
      const leave = ask(S, L);
      await L.wait(0);
      for (const ms of [4_000, 15_000]) await L.wait(ms);
      await L.wait(59_999);
      assert.deepEqual([L.asked, L.missed], [3, 0], "its own tries are not over");
      await L.wait(1);
      assert.deepEqual([L.asked, L.missed, L.kept.size], [4, 1, 1], "left to the list, once");
      await L.wait(600_000);
      assert.deepEqual([L.asked, L.missed], [4, 1], "and not asked for by the clock again");
      // The list was read, the file still was not.
      await L.back();
      assert.deepEqual([L.asked, L.missed, L.kept.size], [5, 2, 1], "kept for the next time");
      assert.deepEqual(L.given, [["plain", true, false]], "its kind is drawn once, however often it is tried");
      L.down = false;
      await L.back();
      assert.deepEqual(L.given, [["plain", true, false], [k, true, true]], "and it is told from its file");
      assert.deepEqual([L.asked, L.missed, L.kept.size], [6, 2, 0], "nothing left to ask for");
      leave();
    });
  }
});

test("a tile that leaves is not asked for as the list is next read, whether its tries were over or not", async (t) => {
  const page = { id: "pag_left", name: "Rollout plan", ext: "md", revs: 1 };
  const [S, L] = [await fresh(), outage(t)];
  const early = S.askPage(page, () => L.reach("# Words"), L.on, L.missedBy);
  await L.wait(0);
  for (const ms of [4_000, 15_000]) await L.wait(ms);
  early();
  await L.wait(60_000);
  assert.deepEqual([L.asked, L.missed], [3, 0], "let go before its last try");
  // Let go while its last try is under way.
  let fail;
  let last = 0;
  const during = S.askPage({ ...page, revs: 2 }, () => (++last < 4 ? Promise.reject(new Error("offline")) : new Promise((_, no) => (fail = no))), L.on, L.missedBy);
  await L.wait(0);
  for (const ms of [4_000, 15_000, 60_000]) await L.wait(ms);
  during();
  fail(new Error("offline"));
  await L.wait(0);
  assert.deepEqual([last, L.missed], [4, 0]);
  const late = S.askPage({ ...page, revs: 3 }, () => L.reach("# Words"), L.on, L.missedBy);
  await L.wait(0);
  for (const ms of [4_000, 15_000, 60_000]) await L.wait(ms);
  assert.equal(L.kept.size, 1);
  late();
  assert.equal(L.kept.size, 0, "forgotten with its tile");
});

test("a file refused, or out of time in its engine, through every try is never left to the list: it would be opened again at each read of it", async (t) => {
  for (const [what, d, stubs, takes] of [
    ["refused (404)", { name: "Notes.md", media_type: "text/markdown" }, { "../adapters/shared": `const fetchBounded = async () => (globalThis.__sit.sat.push("read"), { s: "no", why: "This file isn’t there anymore", status: 404 }), textOf = (b) => new TextDecoder().decode(b);` }, 0],
    ["out of time", { name: "Plan.pdf", media_type: "application/pdf" }, { "./darkroom": `import { within } from "./keep"; ${STUBS["./darkroom"].replace(/sitFolio = .*?(?=, sitModel)/, `sitFolio = (s) => (globalThis.__sit.sat.push(s.name), within(30_000, () => new Promise(() => {})))`)}` }, 30_000],
  ]) {
    await t.test(what, async (t) => {
      T.sat = [];
      T.address = async () => ({ url: "/files/1", local: false });
      const [S, L] = [await load("deliverables/library/sittings", { ...STUBS, ...stubs }), outage(t)];
      const leave = S.askSpecimen(detail(d), L.on, L.missedBy);
      await L.wait(0);
      await L.wait(takes);
      for (const ms of [4_000, 15_000, 60_000]) {
        await L.wait(ms);
        await L.wait(takes);
      }
      assert.equal(T.sat.length, 4, "opened, and tried three times more");
      assert.deepEqual([L.missed, L.kept.size], [0, 0], "never left to the list");
      for (let i = 0; i < 5; i++) {
        await L.back();
        await L.wait(30_000);
      }
      assert.equal(T.sat.length, 4, "not opened again, however often the list is read");
      assert.deepEqual(L.given, [["plain", true, false]], "said by its kind");
      leave();
    });
  }
});

/** A page looked at for longer than a file not reached is tried again for: all its tile was given, and how often its words were asked for. */
async function lookedAt(t, S, page, text) {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const settle = async () => {
    for (let i = 0; i < 50; i++) await new Promise((r) => setImmediate(r));
  };
  const got = { given: [], asked: 0 };
  const ask = () => S.askPage(page, async () => (got.asked++, text), (s, isNew) => got.given.push([s, isNew]));
  const leave = ask();
  await settle();
  for (const ms of [4_000, 15_000, 60_000]) {
    t.mock.timers.tick(ms);
    await settle();
  }
  leave();
  // Scrolled back to.
  ask()();
  return got;
}

test("a page of words too long to be read whole is drawn by its first lines, asked for once and kept", async (t) => {
  for (const [ext, title] of [["md", "Release notes"], ["txt", null]]) {
    await t.test(ext, async (t) => {
      const text = `# Release notes\n\nWhat changed, and why.\n\n${"One more line of it.\n".repeat(60_000)}`;
      assert.ok(text.length > 1 << 20);
      const { given, asked } = await lookedAt(t, await freshHeld(), { id: `pag_long_${ext}`, name: "Notes", ext, revs: 1 }, text);
      assert.equal(asked, 1, "its words were asked for once");
      assert.deepEqual(given.map(([s, isNew]) => [s.k, isNew]), [["prose", true], ["prose", false]], "drawn, and kept");
      if (title) assert.equal(given[0][0].title, title);
      assert.match(JSON.stringify(given[0][0]), /What changed, and why/);
      assert.equal(given[0][0].words, 0, "words not all read are not counted");
    });
  }
});

test("a web page known to be slow is said by its kind and its size however long it is, asked for once and kept", async (t) => {
  const text = `<h1>Board</h1>${"<p>One more line of it.</p>".repeat(4_000)}`;
  assert.ok(text.length > 65_536);
  onDevice.set("pill.deliverables.slow", JSON.stringify({ slow: ["pag_slow|r1"], begun: [] }));
  const { given, asked } = await lookedAt(t, await freshHeld(), { id: "pag_slow", name: "Board", ext: "html", revs: 1 }, text);
  assert.equal(asked, 1, "its words were asked for once");
  assert.deepEqual(given.map(([s, isNew]) => [s.k, s.ext, s.size, isNew]), [["plain", "html", text.length, true], ["plain", "html", text.length, false]], "its kind and its size, and kept");
  assert.deepEqual(T.sat, [], "and never drawn again");
});
