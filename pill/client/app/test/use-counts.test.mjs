// When the counts of a project's Overview are read again (outcome/useCounts.ts) by the clock and on a return to the window:
// how many pages a minute asks of the hub in a project of many outcomes, and how much less a slow line is asked. The hook
// itself, over a hub, a clock and a window stood in for; on the real app: project-overview-v2-counts.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { pathToFileURL } from "node:url";
import { loadMany } from "./ts.mjs";

// solid-js's browser build: Node's own runs no effects.
const require = createRequire(import.meta.url);
const solidUrl = pathToFileURL(join(dirname(require.resolve("solid-js/package.json")), "dist/solid.js")).href;
const { createRoot, createSignal, flush } = await import(solidUrl);

// `slept`: what the wall clock has gone beyond the other, which may stand while the device sleeps. `soon`: what waits a moment.
const clock = (globalThis.__clock = { now: 1_000, slept: 0, every: new Set(), soon: new Set() });
const [link, setLink] = createSignal(1);
const [lineReady, setReady] = createSignal(true);
globalThis.__line = { link, lineReady, workingSetActive: () => true };
const page = Object.assign(new EventTarget(), { visibilityState: "visible" });
globalThis.window = new EventTarget();
globalThis.document = page;
const [{ useCounts }, { due }, L] = await loadMany(
  ["outcome/useCounts", "outcome/figures", "lowBandwidth"],
  {
    "../sync": "const { link, lineReady, workingSetActive } = globalThis.__line;",
    "solid-js": `import { createEffect, createSignal, onCleanup, untrack } from "${solidUrl}";`,
  },
  "const performance = { now: () => globalThis.__clock.now }, Date = { now: () => globalThis.__clock.now + globalThis.__clock.slept }, setTimeout = (f) => (globalThis.__clock.soon.add(f), f), clearTimeout = (f) => void globalThis.__clock.soon.delete(f), setInterval = (f) => (globalThis.__clock.every.add(f), f), clearInterval = (f) => void globalThis.__clock.every.delete(f);",
);

const settle = async () => {
  for (let i = 0; i < 3; i++) {
    flush();
    await new Promise((r) => setTimeout(r));
  }
};
const names = (n) => Array.from({ length: n }, (_, i) => `o${i}`);
/** What the device holds: one row of each of `lists`. */
const holding = (...lists) => new Map(lists.map((l) => [l, new Map([[`row of ${l}`, 0]])]));
/**
 * The hook on `n` lists, its first reading done. `asks`: the lists asked for since last looked. `takes`: ms a page takes.
 * `holds`: what the device holds at first. `waits`: what a page waits for. `says`: the
 * hub's number for every list.
 */
async function counting(n, { fails = () => false, takes = 0, holds = new Map(), waits = () => null, says = () => 5 } = {}) {
  let asks = [], rev = 0, at = clock.now;
  const [lists, setLists] = createSignal(names(n));
  const [held, setHeld] = createSignal(holds);
  let counts;
  const dispose = createRoot((d) => {
    counts = useCounts(lists, held, async (list) => {
      asks.push(list);
      clock.now += takes;
      const wait = waits(list);
      if (wait) await wait;
      if (fails(list)) throw new Error("busy");
      return { rows: [], total: says(), rev: ++rev, hasMore: false };
    });
    return d;
  });
  await settle();
  const taken = () => asks.splice(0);
  const pass = (ms) => void (clock.now = at += ms);
  return {
    first: taken(),
    counts: () => counts(),
    /** `ms` after the last of these, with the clock's own reading if `tick`, a new line, or a look back at the window. */
    async after(ms, how = "tick") {
      pass(ms);
      if (how === "tick") for (const f of [...clock.every]) f();
      else if (how === "line") setLink((n) => n + 1);
      else window.dispatchEvent(new Event("focus"));
      await settle();
      return taken();
    },
    /** The device holds `now`, and the moment a change waits for more of them is over. */
    async holds(now) {
      setHeld(now);
      await settle();
      pass(800);
      for (const f of [...clock.soon]) clock.soon.delete(f), f();
      await settle();
      return taken();
    },
    async lists(now) {
      setLists(now);
      await settle();
      return taken();
    },
    taken,
    dispose,
  };
}

test("which lists are due: the longest unread first, those never read before them, in their order, and no more than asked", () => {
  const at = new Map([["a", 90], ["b", 10], ["c", 40]]);
  const all = () => 50;
  assert.deepEqual(due(["a", "b", "c", "d", "e", "d"], at, 100, all), ["d", "e", "b", "c"]);
  assert.deepEqual(due(["a", "b", "c", "d", "e"], at, 100, all, 3), ["d", "e", "b"]);
  assert.deepEqual(due(["a", "b", "c"], at, 100, (l) => (l === "b" ? 91 : 10)), ["c", "a"], "each by its own time");
  assert.deepEqual(due([], at, 100, all), []);
  assert.deepEqual(due(["a", "b", "c"], at, 30, () => 10, 2), ["a", "c"], "a time yet to come, the clock set back, is as never");
});

test("a project of a few outcomes is read whole once a minute, and on a look back at the window half a minute on", async () => {
  const c = await counting(5);
  assert.deepEqual(c.first, names(5));
  assert.deepEqual(await c.after(60_000), names(5));
  assert.deepEqual(await c.after(10_000, "focus"), [], "read just now");
  assert.deepEqual(await c.after(20_000, "focus"), names(5));
  page.visibilityState = "hidden";
  assert.deepEqual(await c.after(60_000), [], "not while it is off screen");
  page.visibilityState = "visible";
  c.dispose();
  assert.equal(clock.every.size, 0);
});

test("a project of many is read a share a minute, every list in its turn, and whole on a look back", async () => {
  const c = await counting(150);
  assert.equal(c.first.length, 150, "each once at first, so every number is known");
  const [one, two, three] = [await c.after(60_000), await c.after(60_000), await c.after(60_000)];
  assert.deepEqual([one.length, two.length, three.length], [60, 60, 60]);
  assert.equal(new Set([...one, ...two, ...three]).size, 150, "none is left out");
  assert.equal((await c.after(30_000, "focus")).length, 150);
  c.dispose();
});

test("on a slow line no list is read again before the fifth minute, by the clock or on a look back; off it, within the minute", async () => {
  L.showLowBandwidth({ mode: "on" });
  try {
    const c = await counting(5);
    assert.deepEqual(c.first, names(5), "the numbers are read all the same");
    for (let i = 0; i < 4; i++) assert.deepEqual(await c.after(60_000), [], `minute ${i + 1}`);
    assert.deepEqual(await c.after(20_000, "focus"), []);
    assert.deepEqual(await c.after(40_000), names(5), "the fifth");
    assert.deepEqual(await c.after(60_000), []);
    L.showLowBandwidth({ mode: "off" });
    await settle();
    assert.deepEqual(await c.after(60_000), names(5), "the line is well again");
    c.dispose();
  } finally {
    L.showLowBandwidth(null);
  }
});

test("a list whose page never came is tried again within the minute, on a slow line too, and not on every look back", async () => {
  L.showLowBandwidth({ mode: "on" });
  try {
    let busy = true;
    const c = await counting(3, { fails: (l) => busy && l === "o1" });
    assert.equal(c.first.filter((l) => l === "o1").length, 3, "three tries");
    assert.equal(c.counts().has("o1"), false);
    assert.deepEqual(await c.after(1_000, "focus"), []);
    busy = false;
    assert.deepEqual(await c.after(59_000), ["o1"]);
    assert.equal(c.counts().get("o1").total, 5);
    c.dispose();
  } finally {
    L.showLowBandwidth(null);
  }
});

/** `run` with the line taken as a slow one. */
const slowly = async (run) => {
  L.showLowBandwidth({ mode: "on" });
  try {
    await run();
  } finally {
    L.showLowBandwidth(null);
  }
};

test("where every page is refused, a minute still tries no more lists than its share, each list in its turn", async () => {
  let busy = true;
  const c = await counting(150, { fails: () => busy });
  assert.equal(c.first.length, 450, "three tries each at first");
  const seen = new Set();
  for (let i = 0; i < 3; i++) {
    const asks = await c.after(60_000);
    assert.equal(new Set(asks).size, 60, `minute ${i + 1}`);
    assert.equal(asks.length, 180);
    for (const l of asks) seen.add(l);
  }
  assert.equal(seen.size, 150, "none is left out");
  busy = false;
  for (let i = 0; i < 3; i++) await c.after(60_000);
  assert.equal(c.counts().size, 150, "and every number is in once the hub answers");
  c.dispose();
});

test("on a slow line whose pages take a while, every list is still read again by the fifth minute", () =>
  slowly(async () => {
    const c = await counting(5, { takes: 2_000 });
    assert.deepEqual(c.first, names(5));
    for (let round = 0; round < 2; round++) {
      for (let i = 0; i < 4; i++) assert.deepEqual(await c.after(60_000), [], `minute ${i + 1}`);
      assert.deepEqual(await c.after(60_000), names(5), "the fifth");
    }
    c.dispose();
  }));

test("on a slow line a known number whose reading again failed is tried again within the minute", () =>
  slowly(async () => {
    let busy = false;
    const c = await counting(3, { fails: (l) => busy && l === "o1" });
    for (let i = 0; i < 4; i++) await c.after(60_000);
    busy = true;
    assert.equal((await c.after(60_000)).filter((l) => l === "o1").length, 3, "three tries");
    assert.equal(c.counts().get("o1").total, 5, "the last number stands");
    assert.deepEqual(await c.after(10_000, "focus"), [], "not at once");
    busy = false;
    assert.deepEqual(await c.after(50_000), ["o1"]);
    assert.deepEqual(await c.after(60_000), [], "read: it waits with the others again");
    c.dispose();
  }));

test("a line that comes back reads every list again; a slow one only those with no number, or whose time has come", async () => {
  const well = await counting(5);
  assert.deepEqual(await well.after(1_000, "line"), names(5));
  well.dispose();
  await slowly(async () => {
    let busy = true;
    const c = await counting(5, { fails: (l) => busy && l === "o1" });
    busy = false;
    assert.deepEqual(await c.after(1_000, "line"), ["o1"], "no number yet");
    for (let i = 0; i < 4; i++) assert.deepEqual(await c.after(30_000, "line"), [], `line ${i + 1}`);
    assert.deepEqual(await c.after(160_000, "line"), ["o0", "o2", "o3", "o4", "o1"], "their minutes are out, the longest unread first");
    c.dispose();
  });
});

test("on a slow line that goes while lists are read again, those it took with it are read on the next", () =>
  slowly(async () => {
    let drops = false;
    const gone = () => (setLink((n) => n + 1), flush(), (drops = false), true);
    const c = await counting(3, { fails: (l) => drops && l === "o1" && gone() });
    for (let i = 0; i < 4; i++) await c.after(60_000);
    drops = true;
    assert.deepEqual(await c.after(60_000), ["o0", "o1", "o2"], "the one not come to yet is read on the new line");
    assert.deepEqual(await c.after(10_000, "line"), ["o0", "o1"], "its page came too late, or never");
    assert.deepEqual(await c.after(50_000), []);
    assert.deepEqual(await c.after(60_000), []);
    c.dispose();
  }));

test("on a slow line a list whose row went while the line was not ready is read as it is ready again, and no other", () =>
  slowly(async () => {
    const c = await counting(3, { holds: holding("o0", "o1") });
    await c.after(40_000, "focus");
    setReady(false);
    assert.deepEqual(await c.holds(holding("o0")), [], "no line to ask on");
    assert.equal(c.counts().get("o1").total, 4, "one fewer, as far as is seen here");
    setReady(true);
    assert.deepEqual(await c.after(1_000, "line"), ["o1"]);
    assert.equal(c.counts().get("o1").total, 5, "opened again meanwhile: the hub's number");
    assert.deepEqual(await c.after(1_000, "line"), [], "read: nothing more is wanted");
    c.dispose();
  }));

test("after the device slept, a slow line's lists are read by the time that went, though the page's own clock stood", () =>
  slowly(async () => {
    try {
      const c = await counting(3);
      assert.deepEqual(await c.after(1_000, "line"), []);
      clock.slept += 2 * 3_600_000;
      assert.deepEqual(await c.after(1_000, "line"), names(3), "on the new line");
      clock.slept += 2 * 3_600_000;
      assert.deepEqual(await c.after(1_000, "focus"), names(3), "on a look back");
      clock.slept -= 3_600_000;
      assert.deepEqual(await c.after(1_000), names(3), "the clock set back an hour does not hold them for one");
      assert.deepEqual(await c.after(60_000), []);
      c.dispose();
    } finally {
      clock.slept = 0;
    }
  }));

test("on a slow line a list waiting to be read again is still read where the lists change first", () =>
  slowly(async () => {
    let open = null, wait = null;
    const c = await counting(3, { holds: holding("o0", "o1", "o2"), waits: () => wait });
    wait = new Promise((r) => (open = r));
    assert.deepEqual(await c.holds(holding("o1", "o2")), ["o0"]);
    assert.deepEqual(await c.holds(holding()), [], "they wait for the page asked for");
    assert.deepEqual(await c.lists(["o0", "o1", "o3"]), []);
    wait = null;
    open();
    await settle();
    assert.deepEqual(c.taken(), ["o3", "o1"], "the new one and the one that waited, not the one that is gone");
    c.dispose();
  }));

/** A promise, and what settles it. */
const gate = () => {
  let open;
  return Object.assign(new Promise((r) => (open = r)), { open: () => open() });
};

for (const n of [1, 8, 150])
  test(`on a slow line found dead as the device wakes, every number of ${n} is right as soon as the line is back`, () =>
    slowly(async () => {
      let dead = false, wait = null, total = 5;
      const c = await counting(n, { fails: () => dead, waits: () => wait, says: () => total });
      try {
        total = 7;
        clock.slept += 2 * 3_600_000;
        const sent = (wait = gate());
        const first = names(n).slice(0, 4);
        assert.deepEqual(await c.after(1_000, "focus"), first, "asked of a line that still seems ready");
        // As the engine has it: the pages on their way fail first, then the line is said to be gone, and what was asked
        // between the two fails after. `link` stands until the next line opens.
        dead = true;
        const between = (wait = gate());
        sent.open();
        await settle();
        const more = c.taken();
        assert.ok(more.length <= 4, "no more than are read at once");
        setReady(false);
        await settle();
        between.open();
        await settle();
        assert.deepEqual(c.taken(), [], "nothing is asked with no line");
        dead = false;
        wait = null;
        assert.deepEqual(await c.after(8_000, "line"), [], "open, and not ready yet");
        setReady(true);
        await settle();
        assert.deepEqual(c.taken().sort(), names(n).sort(), "each once");
        assert.ok([...c.counts().values()].every((x) => x.total === 7));
        assert.deepEqual(await c.after(1_000, "line"), [], "and a line after that asks for none again");
      } finally {
        setReady(true);
        clock.slept = 0;
        c.dispose();
      }
    }));

test("on a slow line not ready for a moment, the lists being read go on where they were as it is ready again", () =>
  slowly(async () => {
    let wait = null;
    const c = await counting(8, { waits: () => wait });
    for (let i = 0; i < 4; i++) await c.after(60_000);
    const held = (wait = gate());
    assert.deepEqual(await c.after(60_000), names(4));
    setReady(false);
    await settle();
    wait = null;
    held.open();
    await settle();
    assert.deepEqual(c.taken(), [], "none while it is not ready");
    setReady(true);
    await settle();
    assert.deepEqual(c.taken(), ["o4", "o5", "o6", "o7"], "the same line: those read stand");
    c.dispose();
  }));

test("on a slow line a list the hub kept refusing before the line went waits its own time on the next", () =>
  slowly(async () => {
    let busy = false;
    const c = await counting(3, { fails: (l) => busy && l === "o1" });
    for (let i = 0; i < 4; i++) await c.after(60_000);
    busy = true;
    assert.equal((await c.after(60_000)).filter((l) => l === "o1").length, 3, "three tries");
    setReady(false);
    await settle();
    setReady(true);
    assert.deepEqual(await c.after(1_000, "line"), []);
    busy = false;
    assert.deepEqual(await c.after(59_000), ["o1"]);
    c.dispose();
  }));
