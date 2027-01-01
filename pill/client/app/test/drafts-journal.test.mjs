// A draft thrown away stays away when WebKit starts the page on an older copy of `localStorage` than the one last
// written (an installed app closed before its removals reached the disk): `drafts.ts` puts the copy right from its
// journal in IndexedDB (`draftJournal.ts`). Here a page is a fresh copy of the real modules over a device's stores that
// outlive it, and an older copy is one taken before the change and put back.

import { after, test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import ts from "typescript";
import { loadMany } from "./ts.mjs";

const HOME = "new:home";
const PROJECT = "new:prj_01ARZ3NDEKTSV4RRFFQ69G5FAP";
const THREAD = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV";
const PART = "ask:ask_01ARZ3NDEKTSV4RRFFQ69G5FAK:p1";
const GEN = "pill:drafts:gen";
const DAY = 24 * 60 * 60_000;
const UNREAD = "pill:drafts:unread";
/** What is kept beside the drafts, and holds nothing of them: the last write's number and time. */
const COUNTS = [GEN, "pill:drafts:at"];
const words = (key) => `pill:draft:${key}`;
const tick = () => new Promise((r) => setTimeout(r, 0));

// Every module compiled here goes in one folder, `loadMany`'s too (it asks `tmpdir`), and goes with the run.
const built = mkdtempSync(join(tmpdir(), "pill-drafts-journal-"));
process.env.TMPDIR = built;
after(() => rmSync(built, { recursive: true, force: true }));

class Store {
  kept = new Map();
  get length() {
    return this.kept.size;
  }
  key(i) {
    return [...this.kept.keys()][i] ?? null;
  }
  getItem(k) {
    return this.kept.get(k) ?? null;
  }
  /** The most characters it holds (names and values), as a browser's quota; a write past it throws and changes nothing. */
  room = Infinity;
  /** Whether `room` is the drafts' alone: what is kept beside them always fits. */
  draftsOnly = false;
  setItem(k, v) {
    const counts = (name) => !this.draftsOnly || !name.startsWith("pill:drafts:");
    let used = k.length + String(v).length;
    for (const [name, value] of this.kept) if (name !== k && counts(name)) used += name.length + value.length;
    if (counts(k) && used > this.room) throw new DOMException("full", "QuotaExceededError");
    this.kept.set(k, String(v));
  }
  removeItem(k) {
    this.kept.delete(k);
  }
}

/** An IndexedDB of one store in memory: transactions one after another, each done once nothing more is asked of it. */
class Idb {
  rows = new Map();
  writes = 0;
  opened = 0;
  /** How many of the next transactions find the connection lost. */
  lost = 0;
  /** Set: it refuses to open. */
  refused = false;
  /** Set: opening waits for it. */
  gate = null;
  made = false;
  #last = Promise.resolve();
  open() {
    const req = {};
    const { refused } = this;
    void (this.gate ?? Promise.resolve()).then(() => {
      if (refused) return req.onerror?.();
      this.opened++;
      req.result = { objectStoreNames: { contains: () => this.made }, createObjectStore: () => (this.made = true), close() {}, transaction: (_, mode) => this.#transaction(mode) };
      if (!this.made) req.onupgradeneeded?.();
      req.onsuccess?.();
    });
    return req;
  }
  #transaction(mode) {
    if (this.lost > 0) {
      this.lost--;
      throw new DOMException("Connection to Indexed Database server lost", "InvalidStateError");
    }
    const ops = [];
    const tx = { commit() {} };
    const ask = (run) => {
      const req = { transaction: tx };
      ops.push(() => {
        req.result = run();
        req.onsuccess?.();
      });
      return req;
    };
    const store = {
      put: (r) => ask(() => (this.writes++, this.rows.set(r.name, structuredClone(r)))),
      get: (k) => ask(() => structuredClone(this.rows.get(k))),
      getAll: () => ask(() => structuredClone([...this.rows.values()])),
      delete: (k) => ask(() => void this.rows.delete(k)),
      clear: () => ask(() => this.rows.clear()),
    };
    tx.objectStore = () => store;
    this.transactions = (this.transactions ?? 0) + (mode === "readwrite" ? 1 : 0);
    this.#last = this.#last.then(async () => {
      await null;
      while (ops.length) {
        ops.shift()();
        await null;
      }
      tx.oncomplete?.();
    });
    return tx;
  }
}

function device(idb = new Idb()) {
  return { local: new Store(), session: new Store(), idb };
}

/** Starts the page again on a device: the page before it is left first, as a browser leaves one. */
async function page(d, { settle = true, pastes = false } = {}) {
  globalThis.window?.dispatchEvent(new Event("pagehide"));
  await tick();
  globalThis.window = new EventTarget();
  globalThis.document = Object.assign(new EventTarget(), { visibilityState: "visible" });
  const stand = (name, value) => Object.defineProperty(globalThis, name, { configurable: true, writable: true, value });
  stand("localStorage", d.local);
  stand("sessionStorage", d.session);
  stand("indexedDB", d.idb);
  const [D, P] = await loadMany(["drafts", "thread/smartPaste"], { "./attach/entities": 'const entityOf = () => undefined; const resolveIds = () => {}; const titleNow = () => "";' });
  if (settle) await settled();
  return pastes ? { D, P } : D;
}
async function settled() {
  for (let i = 0; i < 6; i++) await tick();
}
/** Leaves the page as an app put away does, everything journaled. */
async function away() {
  document.visibilityState = "hidden";
  document.dispatchEvent(new Event("visibilitychange"));
  await settled();
}
async function back() {
  document.visibilityState = "visible";
  document.dispatchEvent(new Event("visibilitychange"));
  await settled();
}
const copyOf = (d) => new Map(d.local.kept);
/** The older copy put back; `gen`: with the write number of now, as a copy that lost the removal alone. */
function rollBack(d, copy, { gen = false } = {}) {
  const now = d.local.getItem(GEN);
  d.local.kept = new Map(copy);
  if (gen && now !== null) d.local.setItem(GEN, now);
}

for (const gen of [false, true]) {
  const which = gen ? "the removal alone lost" : "an older copy whole";
  test(`${which}: a draft thrown away (a new thread's, a discussion's, a thread's, an ask part's) stays away, and what it carried with it`, async () => {
    const d = device();
    let D = await page(d);
    for (const key of [HOME, PROJECT, THREAD, PART]) D.keepDraft(key, `words of ${key}`);
    for (const part of ["cites", "notes", "refs"]) D.keepPart(part, THREAD, [{ id: part }]);
    D.keepDictated(THREAD, true);
    await away();
    const older = copyOf(d);
    for (const key of [HOME, PROJECT, THREAD]) D.clearDraft(key);
    // As Reading's words go, and a composer emptied by hand.
    D.keepDraft(PART, "");
    await settled();
    rollBack(d, older, { gen });
    assert.ok(d.local.getItem(words(HOME)), "back in the older copy");
    D = await page(d);
    for (const key of [HOME, PROJECT, THREAD, PART]) {
      assert.equal(D.hasDraft(key), false, key);
      assert.equal(d.local.getItem(words(key)), null, `${key} off the device too`);
    }
    assert.equal(D.dictatedOf(THREAD), false);
    assert.deepEqual(D.draftedThreads(), []);
  });

  test(`${which}: every draft thrown away at once stays away, ones from before the journal too`, async () => {
    const d = device();
    d.local.setItem(words(PROJECT), "kept before the journal was");
    let D = await page(d);
    D.keepDraft(HOME, "one");
    D.keepDraft(THREAD, "two");
    await away();
    const older = copyOf(d);
    D.clearAllDrafts();
    await settled();
    assert.deepEqual([...d.local.kept.keys()], [GEN]);
    rollBack(d, older, { gen });
    D = await page(d);
    for (const key of [HOME, PROJECT, THREAD]) assert.equal(D.hasDraft(key), false, key);
    assert.deepEqual([...d.local.kept.keys()].filter((k) => !COUNTS.includes(k)), []);
  });
}

const LONG = Array.from({ length: 60 }, (_, i) => `10:00:${String(i).padStart(2, "0")} INFO tick ${i}`).join("\n");
const pastes = (key) => `pill:pastes:${key}`;

test("a long paste goes with the draft thrown away, and is not back from an older copy, nor readable in the journal", async () => {
  for (const gen of [false, true]) {
    const d = device();
    let { D, P } = await page(d, { pastes: true });
    const p = P.addPaste(THREAD, LONG);
    D.keepDraft(THREAD, `See [[pill:paste:${p.id}]]`);
    await away();
    const older = copyOf(d);
    D.clearDraft(THREAD);
    await settled();
    rollBack(d, older, { gen });
    assert.ok(d.local.getItem(pastes(THREAD)), "back in the older copy");
    ({ D, P } = await page(d, { pastes: true }));
    assert.equal(D.draftOf(THREAD), "");
    assert.deepEqual(P.pastesFor(THREAD), []);
    assert.equal(d.local.getItem(pastes(THREAD)), null, "off the device too");
    assert.ok(!JSON.stringify([...d.idb.rows.values()]).includes("INFO tick"), "its words are not in the journal");
  }
});

test("a long paste the older copy lost, or holds as it was before a change, is given back with the words that name it", async () => {
  const d = device();
  let { D, P } = await page(d, { pastes: true });
  D.keepDraft(THREAD, "See");
  let older = copyOf(d);
  const p = P.addPaste(THREAD, LONG);
  D.keepDraft(THREAD, `See [[pill:paste:${p.id}]]`);
  await away();
  rollBack(d, older);
  ({ D, P } = await page(d, { pastes: true }));
  assert.equal(P.expandInlinePastes(D.draftOf(THREAD), P.pastesFor(THREAD)).text, `See\n\n${LONG}`);
  older = copyOf(d);
  P.changePaste(THREAD, p.id, `${LONG}\nCHANGED`);
  await away();
  rollBack(d, older);
  ({ D, P } = await page(d, { pastes: true }));
  assert.equal(P.expandInlinePastes(D.draftOf(THREAD), P.pastesFor(THREAD)).text, `See\n\n${LONG}\nCHANGED`);
});

test("a paste let go with an older copy's words, before the journal gives back the ones that name it, is held again", async () => {
  const d = device();
  let { D, P } = await page(d, { pastes: true });
  const p = P.addPaste(THREAD, LONG);
  const named = `See [[pill:paste:${p.id}]]`;
  D.keepDraft(THREAD, named);
  // Its chip taken off, the paste still kept; then the chip back by an undo, which the older copy misses.
  D.keepDraft(THREAD, "See");
  const older = copyOf(d);
  D.keepDraft(THREAD, named);
  await away();
  rollBack(d, older);
  let open;
  d.idb.gate = new Promise((r) => (open = r));
  ({ D, P } = await page(d, { pastes: true, settle: false }));
  // As the composer opens its draft (`Composer.tsx`), before the journal was read.
  assert.equal(D.draftOf(THREAD), "See");
  P.pruneOrphanPastes(THREAD, D.draftOf(THREAD));
  assert.deepEqual(P.pastesFor(THREAD), []);
  open();
  await settled();
  assert.deepEqual(P.pastesFor(THREAD), [], "let go here, later than all the journal holds");
  assert.equal(D.draftOf(THREAD), named, "the words are given back");
  // As it follows them.
  P.ensurePastesInDraft(THREAD, D.draftOf(THREAD));
  assert.equal(P.expandInlinePastes(D.draftOf(THREAD), P.pastesFor(THREAD)).text, `See\n\n${LONG}`);
  await away();
  ({ D, P } = await page(d, { pastes: true }));
  assert.equal(P.expandInlinePastes(D.draftOf(THREAD), P.pastesFor(THREAD)).text, `See\n\n${LONG}`, "and after a reload");
});

test("an older copy under a live page, another draft written first: a long paste and the words that name it stand together", async () => {
  for (const next of ["reload", "shown"]) {
    const d = device();
    let { D, P } = await page(d, { pastes: true });
    D.keepDraft(THREAD, "See");
    const older = copyOf(d);
    const p = P.addPaste(THREAD, LONG);
    D.keepDraft(THREAD, `See [[pill:paste:${p.id}]]`);
    await away();
    document.visibilityState = "visible";
    rollBack(d, older);
    // Itself a paste: two writes, the paste and then the words.
    const q = P.addPaste(HOME, `${LONG}\nELSEWHERE`);
    D.keepDraft(HOME, `And [[pill:paste:${q.id}]]`);
    await away();
    if (next === "shown") await back();
    else ({ D, P } = await page(d, { pastes: true }));
    assert.equal(P.expandInlinePastes(D.draftOf(THREAD), P.pastesFor(THREAD)).text, `See\n\n${LONG}`, next);
    assert.equal(P.expandInlinePastes(D.draftOf(HOME), P.pastesFor(HOME)).text, `And\n\n${LONG}\nELSEWHERE`, next);
    assert.ok(d.local.getItem(pastes(THREAD)), `${next}: in the store again`);
  }
});

test("a long paste taken off and put back as it was, the journal never told: it is kept with the words that name it", async () => {
  const d = device();
  let { D, P } = await page(d, { pastes: true });
  const p = P.addPaste(THREAD, LONG);
  const named = `See [[pill:paste:${p.id}]]`;
  D.keepDraft(THREAD, named);
  await away();
  document.visibilityState = "visible";
  D.keepDraft(THREAD, "See");
  const off = P.dropPaste(THREAD, p.id);
  await away();
  const rows = structuredClone(d.idb.rows);
  document.visibilityState = "visible";
  P.putPasteBack(THREAD, off.paste, off.at);
  D.keepDraft(THREAD, named);
  await away();
  d.idb.rows = rows;
  for (const start of [1, 2]) {
    ({ D, P } = await page(d, { pastes: true }));
    assert.equal(P.expandInlinePastes(D.draftOf(THREAD), P.pastesFor(THREAD)).text, `See\n\n${LONG}`, `start ${start}`);
    await away();
  }
});

test("the store full, no room for a long paste but room for the words that name it: both are there on the next start", async () => {
  const d = device();
  let { D, P } = await page(d, { pastes: true });
  D.keepDraft(THREAD, "See");
  d.local.room = [...d.local.kept].reduce((n, [k, v]) => n + k.length + v.length, 0) + 200;
  const p = P.addPaste(THREAD, LONG);
  const named = `See [[pill:paste:${p.id}]]`;
  D.keepDraft(THREAD, named);
  assert.equal(d.local.getItem(pastes(THREAD)), null, "no room for it");
  assert.equal(d.local.getItem(words(THREAD)), named);
  await away();
  // Another tab, which had room for its own, says the store is up to date.
  d.local.setItem(GEN, String(d.idb.rows.get("__meta__").gen + 1));
  ({ D, P } = await page(d, { pastes: true }));
  assert.equal(P.expandInlinePastes(D.draftOf(THREAD), P.pastesFor(THREAD)).text, `See\n\n${LONG}`);
});

test("an older copy with the draft half typed: it goes all the same", async () => {
  const d = device();
  let D = await page(d);
  D.keepDraft(THREAD, "half");
  const older = copyOf(d);
  D.keepDraft(THREAD, "half typed, then finished");
  D.clearDraft(THREAD);
  await settled();
  rollBack(d, older);
  D = await page(d);
  assert.equal(D.draftOf(THREAD), "");
});

test("words typed that the older copy lost are given back", async () => {
  const d = device();
  let D = await page(d);
  D.keepDraft(THREAD, "first");
  const older = copyOf(d);
  D.keepDraft(THREAD, "first and second");
  await away();
  rollBack(d, older);
  D = await page(d);
  assert.equal(D.draftOf(THREAD), "first and second");
  assert.equal(d.local.getItem(words(THREAD)), "first and second");
});

test("a draft written again after one was thrown away is kept, in other words or the same", async () => {
  for (const again of ["other words", "the same words"]) {
    const d = device();
    let D = await page(d);
    D.keepDraft(THREAD, "the same words");
    D.clearDraft(THREAD);
    D.keepDraft(THREAD, again);
    await away();
    await back();
    assert.equal(D.draftOf(THREAD), again);
    D = await page(d);
    assert.equal(D.draftOf(THREAD), again, "and after a reload");
    // Thrown away on one page, written again on the next.
    D.clearDraft(THREAD);
    D = await page(d);
    D.keepDraft(THREAD, again);
    D = await page(d);
    assert.equal(D.draftOf(THREAD), again);
  }
});

test("words put straight in the store since (an older version of the app) are left as they are", async () => {
  const d = device();
  let D = await page(d);
  D.keepDraft(THREAD, "gone");
  D.clearDraft(THREAD);
  await settled();
  d.local.setItem(words(THREAD), "fresh");
  D = await page(d);
  assert.equal(D.draftOf(THREAD), "fresh");
});

test("thrown away while this page remembers nothing: what the stores hold goes, for good", async () => {
  const d = device();
  let D = await page(d);
  assert.equal(D.draftOf(THREAD), "", "read as none");
  d.local.setItem(words(THREAD), "left over");
  d.session.setItem(words(THREAD), "left over in the tab");
  D.clearDraft(THREAD);
  assert.equal(d.local.getItem(words(THREAD)), null);
  assert.equal(d.session.getItem(words(THREAD)), null);
  await settled();
  d.local.setItem(words(THREAD), "left over");
  D = await page(d);
  assert.equal(D.draftOf(THREAD), "");
});

test("the page shown again, or given back whole, puts an older copy right without a reload", async () => {
  for (const how of ["visibilitychange", "pageshow"]) {
    const d = device();
    let D = await page(d);
    D.keepDraft(THREAD, "gone");
    await away();
    const older = copyOf(d);
    D.clearDraft(THREAD);
    D = await page(d);
    rollBack(d, older);
    if (how === "pageshow") {
      window.dispatchEvent(Object.assign(new Event("pageshow"), { persisted: true }));
      await settled();
    } else await back();
    assert.equal(D.draftOf(THREAD), "", how);
    assert.equal(d.local.getItem(words(THREAD)), null, how);
  }
});

/** Each way a page still open is shown again. */
const SHOWN = {
  visibilitychange: back,
  pageshow: async () => {
    window.dispatchEvent(Object.assign(new Event("pageshow"), { persisted: true }));
    await settled();
  },
};
/** The page shown again, and what is read of `key` then: before the journal answered, and after. */
async function shown(how, D, key) {
  const going = SHOWN[how]();
  const first = D.draftOf(key);
  await going;
  return [first, D.draftOf(key)];
}

for (const how of Object.keys(SHOWN)) {
  test(`${how}, the same page: a draft thrown away here is not back from an older copy, nor after a reload`, async () => {
    // The whole copy older (the draft whole, or half typed), or the removal alone lost.
    for (const [half, gen] of [[false, false], [true, false], [false, true]]) {
      const d = device();
      let D = await page(d);
      if (half) D.keepDraft(THREAD, "deleted");
      else D.keepDraft(THREAD, "deleted words");
      const older = copyOf(d);
      if (half) D.keepDraft(THREAD, "deleted words");
      D.clearDraft(THREAD);
      await away();
      rollBack(d, older, { gen });
      const which = `half: ${half}, gen: ${gen}`;
      assert.deepEqual(await shown(how, D, THREAD), ["", ""], `never shown, not for a moment (${which})`);
      assert.equal(d.local.getItem(words(THREAD)), null, which);
      D = await page(d);
      assert.equal(D.draftOf(THREAD), "", `after a reload (${which})`);
    }
  });

  test(`${how}, the same page: words typed on here stand over an older copy, and after a reload`, async () => {
    const d = device();
    let D = await page(d);
    D.keepDraft(THREAD, "first");
    const older = copyOf(d);
    D.keepDraft(THREAD, "first and second");
    await away();
    rollBack(d, older);
    assert.deepEqual(await shown(how, D, THREAD), ["first and second", "first and second"]);
    assert.equal(d.local.getItem(words(THREAD)), "first and second", "the store put right");
    D = await page(d);
    assert.equal(D.draftOf(THREAD), "first and second");
  });

  test(`${how}, the store full: the words on screen stand, the store is never numbered past what it holds, and a reload has them`, async () => {
    const d = device();
    let D = await page(d);
    D.keepDraft(THREAD, "short");
    const held = Number(d.local.getItem(GEN));
    d.local.room = [...d.local.kept].reduce((n, [k, v]) => n + k.length + v.length, 0) + 1;
    const long = "short, then more than there is room for";
    D.keepDraft(THREAD, long);
    D.keepDraft(HOME, "a new draft with no room at all");
    assert.equal(d.local.getItem(words(THREAD)), "short", "the store kept nothing of it");
    assert.equal(Number(d.local.getItem(GEN)), held, "nor says it did");
    await away();
    assert.deepEqual(await shown(how, D, THREAD), [long, long]);
    assert.equal(D.draftOf(HOME), "a new draft with no room at all");
    assert.equal(Number(d.local.getItem(GEN)), held, "still behind, and says so");
    D = await page(d);
    assert.equal(D.draftOf(THREAD), long, "given back from the journal");
    assert.equal(D.draftOf(HOME), "a new draft with no room at all");
    // Room again: the store has it all, and says so.
    d.local.room = Infinity;
    await away();
    await SHOWN[how]();
    assert.equal(d.local.getItem(words(THREAD)), long);
    assert.ok(Number(d.local.getItem(GEN)) > held);
  });
}

test("the same page, no journal to be had: words with no room in the store, or lost from it, stand all the same", async () => {
  const d = device();
  d.idb = undefined;
  const D = await page(d);
  D.keepDraft(THREAD, "short");
  const older = copyOf(d);
  D.keepDraft(THREAD, "short, then on");
  D.keepDraft(HOME, "gone");
  D.clearDraft(HOME);
  await away();
  rollBack(d, older);
  assert.deepEqual(await shown("visibilitychange", D, THREAD), ["short, then on", "short, then on"]);
  assert.equal(d.local.getItem(words(THREAD)), "short, then on");
  d.local.room = 0;
  D.keepDraft(THREAD, "short, then on and on");
  await away();
  assert.deepEqual(await shown("visibilitychange", D, THREAD), ["short, then on and on", "short, then on and on"]);
});

test("a write kept while another draft is still behind does not hide it from the next start", async () => {
  const d = device();
  let D = await page(d);
  D.keepDraft(THREAD, "first");
  const older = copyOf(d);
  D.keepDraft(THREAD, "first and second");
  await away();
  rollBack(d, older);
  // Shown again, the journal not read yet, and words typed elsewhere: the page then goes at once.
  document.visibilityState = "visible";
  document.dispatchEvent(new Event("visibilitychange"));
  D.keepDraft(HOME, "typed at once");
  assert.ok(Number(d.local.getItem(GEN)) < d.idb.rows.get(words(THREAD)).gen, "still says it is an older copy");
  const cut = copyOf(d);
  await away();
  rollBack(d, cut);
  D = await page(d);
  assert.equal(D.draftOf(THREAD), "first and second");
  assert.equal(D.draftOf(HOME), "typed at once");
});

test("another tab wrote while this page was put away whole: its words stand, and its removals, over this page's own", async () => {
  for (const theirs of ["written there", null, "mine"]) {
    const d = device();
    const D = await page(d);
    D.keepDraft(THREAD, "mine");
    // Removed here, then the very same words written there.
    if (theirs === "mine") D.clearDraft(THREAD);
    await away();
    // The other tab, as it leaves the device's stores: no event is told to a page in the back-forward cache.
    const gen = Number(d.local.getItem(GEN)) + 1;
    if (theirs === null) d.local.removeItem(words(THREAD));
    else d.local.setItem(words(THREAD), theirs);
    d.local.setItem(GEN, String(gen));
    d.idb.rows.set(words(THREAD), { name: words(THREAD), value: theirs, gen, at: Date.now() });
    const [, after] = await shown("pageshow", D, THREAD);
    assert.equal(after, theirs ?? "");
    assert.equal(d.local.getItem(words(THREAD)), theirs);
  }
});

test("another tab threw every draft away: one held here alone, for want of room, goes too", async () => {
  const d = device();
  const D = await page(d);
  d.local.room = 0;
  for (let i = 0; i < 5; i++) D.keepDraft(THREAD, `no room ${i}`);
  await away();
  d.local.room = Infinity;
  // Counted from the store's own number: the other tab never knew of this one.
  d.local.setItem(GEN, "1");
  d.idb.rows.clear();
  d.idb.rows.set("__meta__", { name: "__meta__", gen: 1, clearedAllGen: 1, at: Date.now() });
  await back();
  assert.equal(D.draftOf(THREAD), "");
  assert.equal(d.local.getItem(words(THREAD)), null);
  await away();
  await back();
  assert.equal(D.draftOf(THREAD), "", "and stays gone");
});

test("the journal refused as the page started, then read: what the older copy held is not taken for words typed here", async () => {
  const d = device();
  let D = await page(d);
  D.keepDraft(THREAD, "deleted words");
  const older = copyOf(d);
  D.clearDraft(THREAD);
  await away();
  rollBack(d, older);
  const idb = d.idb;
  d.idb = { open() { const req = {}; queueMicrotask(() => req.onerror?.()); return req; } };
  D = await page(d);
  assert.equal(D.draftOf(THREAD), "deleted words", "nothing says otherwise yet");
  Object.defineProperty(globalThis, "indexedDB", { configurable: true, writable: true, value: idb });
  await away();
  await back();
  assert.equal(D.draftOf(THREAD), "");
  assert.equal(d.local.getItem(words(THREAD)), null);
  assert.equal(idb.rows.get(words(THREAD)).value, null);
});

test("written before the journal was read: never put back, and known as the newest from then on", async () => {
  const d = device();
  let D = await page(d);
  D.keepDraft(THREAD, "old");
  const older = copyOf(d);
  for (const w of ["a", "b", "c", "d"]) D.keepDraft(HOME, w);
  D.clearDraft(THREAD);
  await away();
  rollBack(d, older);
  let open;
  d.idb.gate = new Promise((r) => (open = r));
  D = await page(d, { settle: false });
  D.keepDraft(THREAD, "typed at once");
  open();
  await settled();
  assert.equal(D.draftOf(THREAD), "typed at once");
  assert.equal(D.draftOf(HOME), "d", "the rest put right from the copy the page started on");
  await away();
  const r = d.idb.rows.get(words(THREAD));
  assert.equal(r.value, "typed at once");
  assert.ok(r.gen > 7, `numbered after all the journal held: ${r.gen}`);
  assert.equal(Number(d.local.getItem(GEN)), d.idb.rows.get("__meta__").gen);
});

test("another tab's words, kept while this page reads the journal, are not taken for a draft come back", async () => {
  const d = device();
  let D = await page(d);
  D.keepDraft(THREAD, "again");
  D.clearDraft(THREAD);
  await settled();
  let open;
  d.idb.gate = new Promise((r) => (open = r));
  D = await page(d, { settle: false });
  d.local.setItem(words(THREAD), "again");
  window.dispatchEvent(Object.assign(new Event("storage"), { key: words(THREAD), storageArea: d.local }));
  open();
  await settled();
  assert.equal(D.draftOf(THREAD), "again");
});

test("every draft thrown away while the journal is read: none is given back from it", async () => {
  const d = device();
  let D = await page(d);
  const older = copyOf(d);
  D.keepDraft(THREAD, "lost by the older copy");
  await away();
  rollBack(d, older);
  let open;
  d.idb.gate = new Promise((r) => (open = r));
  D = await page(d, { settle: false });
  D.clearAllDrafts();
  open();
  await settled();
  assert.equal(D.hasDraft(THREAD), false);
  D = await page(d);
  assert.equal(D.hasDraft(THREAD), false);
});

test("no IndexedDB, one that throws or one that never opens: drafts are kept as before, and nothing throws", async () => {
  const throwing = { open() { throw new DOMException("denied", "SecurityError"); } };
  const refusing = { open() { const req = {}; queueMicrotask(() => req.onerror?.()); return req; } };
  for (const idb of [undefined, throwing, refusing, { open: () => ({}) }]) {
    const d = device();
    d.idb = idb;
    let D = await page(d);
    D.keepDraft(THREAD, "words");
    await away();
    await back();
    D = await page(d);
    assert.equal(D.draftOf(THREAD), "words");
    D.clearDraft(THREAD);
    D.keepDraft(HOME, "more");
    D.clearAllDrafts();
    await settled();
    assert.equal(D.hasDraft(THREAD) || D.hasDraft(HOME), false);
  }
});

test("a connection lost in the background: opened again, and the removal journaled", async () => {
  const d = device();
  const D = await page(d);
  D.keepDraft(THREAD, "gone");
  await away();
  const opened = d.idb.opened;
  d.idb.lost = 1;
  D.clearDraft(THREAD);
  await settled();
  assert.equal(d.idb.opened, opened + 1);
  assert.equal(d.idb.rows.get(words(THREAD)).value, null);
});

test("typing is journaled together, a removal at once; the words thrown away are never readable in it", async () => {
  const d = device();
  const D = await page(d);
  const before = d.idb.writes;
  for (let i = 1; i <= 50; i++) D.keepDraft(THREAD, "hunter2-".repeat(i));
  await settled();
  assert.equal(d.idb.writes, before, "nothing yet");
  D.clearDraft(THREAD);
  await settled();
  // The draft's six names, and the journal's own record.
  assert.ok(d.idb.writes - before <= 7, `${d.idb.writes - before} writes`);
  const r = d.idb.rows.get(words(THREAD));
  assert.equal(r.value, null);
  assert.equal(r.cleared.length, 1);
  assert.doesNotMatch(JSON.stringify([...d.idb.rows.values()]), /hunter2/);
  for (let i = 0; i < 40; i++) {
    D.keepDraft(THREAD, `draft ${i}`);
    D.clearDraft(THREAD);
  }
  await settled();
  assert.equal(d.idb.rows.get(words(THREAD)).cleared.length, 16);
  assert.deepEqual(D.draftedThreads(), [], "the write number is no draft");
});

test("old removals are let go: past 30 days, and past the newest 500", async () => {
  const d = device();
  await page(d);
  const now = Date.now();
  d.idb.rows.set("pill:draft:old", { name: "pill:draft:old", value: null, gen: 1, at: now - 31 * DAY });
  d.idb.rows.set("pill:draft:kept", { name: "pill:draft:kept", value: "still a draft", gen: 1, at: now - 90 * DAY });
  for (let i = 0; i < 510; i++) d.idb.rows.set(`pill:draft:n${i}`, { name: `pill:draft:n${i}`, value: null, gen: i + 2, at: now - i });
  await page(d);
  const tombs = [...d.idb.rows.values()].filter((r) => r.value === null).map((r) => r.name);
  assert.equal(tombs.length, 500);
  assert.ok(tombs.includes("pill:draft:n0") && !tombs.includes("pill:draft:n505") && !tombs.includes("pill:draft:old"));
  assert.ok(d.idb.rows.has("pill:draft:kept"), "a draft is never let go");
});

// The store went back under a page that stays open, and another draft is written before the page is next shown.
for (const removed of [true, false]) {
  test(`an older copy under a live page, another draft written first: the ${removed ? "removal" : "words typed on"} stands, here and after a reload`, async () => {
    for (const next of ["reload", "shown", "cut off"]) {
      const d = device();
      let D = await page(d);
      D.keepDraft(THREAD, "first");
      const older = copyOf(d);
      if (removed) D.clearDraft(THREAD);
      else D.keepDraft(THREAD, "first and second");
      const want = removed ? "" : "first and second";
      D.keepDraft(PROJECT, "elsewhere");
      await away();
      document.visibilityState = "visible";
      rollBack(d, older);
      D.keepDraft(HOME, "another draft");
      assert.ok(Number(d.local.getItem(GEN)) < d.idb.rows.get(words(THREAD)).gen, "an older copy is not said to be the newest");
      D.keepDraft(HOME, "another draft, typed on");
      D.clearDraft(PART);
      if (next === "shown") {
        await away();
        assert.deepEqual(await shown("visibilitychange", D, THREAD), [want, want]);
      }
      const cut = copyOf(d);
      await away();
      if (next === "cut off") rollBack(d, cut);
      D = await page(d);
      assert.equal(D.draftOf(THREAD), want, next);
      assert.equal(D.draftOf(PROJECT), "elsewhere", next);
      assert.equal(D.draftOf(HOME), "another draft, typed on", next);
      assert.equal(d.local.getItem(words(THREAD)), want || null, next);
    }
  });
}

test("the journal refused as the page started on an older copy: read at last, however much was written since, it puts the copy right", async () => {
  for (const writes of [0, 12, 60]) {
    const d = device();
    let D = await page(d);
    D.keepDraft(THREAD, "deleted words");
    D.keepDraft(PROJECT, "first");
    const older = copyOf(d);
    D.clearDraft(THREAD);
    D.keepDraft(PROJECT, "first and second");
    D.keepDraft(PART, "only the journal has this");
    D.keepDraft(HOME, "written over below");
    await away();
    rollBack(d, older);
    d.idb.refused = true;
    D = await page(d);
    for (let i = 1; i <= writes; i++) D.keepDraft(HOME, `typed ${i}`);
    // Shown again with the journal still refused: nothing is forgotten by it.
    await away();
    await back();
    if (writes) D.keepDraft(HOME, "typed last");
    d.idb.refused = false;
    await away();
    await back();
    const check = (when) => {
      assert.equal(D.draftOf(THREAD), "", `${writes} writes, ${when}`);
      assert.equal(D.draftOf(PROJECT), "first and second", `${writes} writes, ${when}`);
      assert.equal(D.draftOf(PART), "only the journal has this", `${writes} writes, ${when}`);
      assert.equal(D.draftOf(HOME), writes ? "typed last" : "written over below", `${writes} writes, ${when}`);
    };
    check("shown");
    assert.equal(d.local.getItem(words(THREAD)), null);
    D = await page(d);
    check("after a reload");
  }
});

test("every draft thrown away while the journal is refused: none is given back once it is read", async () => {
  const d = device();
  let D = await page(d);
  D.keepDraft(THREAD, "deleted words");
  await away();
  d.idb.refused = true;
  D = await page(d);
  D.keepDraft(HOME, "typed");
  D.clearAllDrafts();
  await away();
  d.idb.refused = false;
  await back();
  for (const key of [THREAD, HOME]) assert.equal(D.hasDraft(key), false, key);
  D = await page(d);
  for (const key of [THREAD, HOME]) assert.equal(D.hasDraft(key), false, `${key}, after a reload`);
});

test("the very words removed, written again and the journal never told: they are kept, on every start from then on", async () => {
  for (const after of [null, "and another draft"]) {
    const d = device();
    let D = await page(d);
    D.keepDraft(THREAD, "the same words");
    D.clearDraft(THREAD);
    await away();
    const rows = structuredClone(d.idb.rows);
    document.visibilityState = "visible";
    D.keepDraft(THREAD, "the same words");
    if (after) D.keepDraft(HOME, after);
    await away();
    // The page was killed before any of it was journaled.
    d.idb.rows = rows;
    for (const start of [1, 2, 3]) {
      D = await page(d);
      assert.equal(D.draftOf(THREAD), "the same words", `start ${start}`);
      D.keepDraft(PROJECT, `written on start ${start}`);
      await away();
    }
    assert.equal(d.idb.rows.get(words(THREAD)).value, "the same words", "and the journal says so");
    D.clearDraft(THREAD);
    D = await page(d);
    assert.equal(D.draftOf(THREAD), "", "thrown away again, they go");
  }
});

test("a write the journal refused is told to it again when the page is next shown", async () => {
  for (const again of ["the same words", null]) {
    const d = device();
    let D = await page(d);
    D.keepDraft(THREAD, "the same words");
    if (again) D.clearDraft(THREAD);
    await away();
    document.visibilityState = "visible";
    // Both tries.
    d.idb.lost = 2;
    if (again) D.keepDraft(THREAD, again);
    else D.clearDraft(THREAD);
    await away();
    assert.notEqual(d.idb.rows.get(words(THREAD)).value, again, "refused");
    await back();
    await away();
    assert.equal(d.idb.rows.get(words(THREAD)).value, again);
    D = await page(d);
    assert.equal(D.draftOf(THREAD), again ?? "");
  }
});

// The journal cannot be had for as long as a page is open, on an older copy; the next page can read it.
test("the journal refused for a whole session on an older copy, then a reload: what was thrown away or typed before it is put right, what was written in it stands", async () => {
  for (const [writes, sessions, how] of [1, 3, 12, 60].flatMap((w) => [1, 2].flatMap((s) => ["refused", "never answered"].map((h) => [w, s, h])))) {
    const which = `${writes} writes, ${sessions} sessions, ${how}`;
    const d = device();
    let D = await page(d);
    D.keepDraft(THREAD, "deleted words");
    D.keepDraft(PROJECT, "first");
    D.keepDraft(PART, "deleted here, typed again there");
    const older = copyOf(d);
    D.clearDraft(THREAD);
    D.clearDraft(PART);
    D.keepDraft(PROJECT, "first and second");
    for (let i = 0; i < 5; i++) D.keepDraft(HOME, `written over ${i}`);
    await away();
    rollBack(d, older);
    if (how === "refused") d.idb.refused = true;
    else d.idb.gate = new Promise(() => {});
    for (let s = 0; s < sessions; s++) {
      D = await page(d);
      for (let i = 1; i <= writes; i++) D.keepDraft(HOME, `typed ${s} ${i}`);
      if (!s) {
        D.keepDraft(PART, "");
        D.keepDraft(PART, "deleted here, typed again there");
      }
      await away();
    }
    d.idb.refused = false;
    d.idb.gate = null;
    for (const start of [1, 2]) {
      D = await page(d);
      assert.equal(D.draftOf(THREAD), "", `${which}, start ${start}`);
      assert.equal(D.draftOf(PROJECT), "first and second", `${which}, start ${start}`);
      assert.equal(D.draftOf(HOME), `typed ${sessions - 1} ${writes}`, `${which}, start ${start}`);
      assert.equal(D.draftOf(PART), "deleted here, typed again there", `${which}, start ${start}`);
      assert.equal(d.local.getItem(words(THREAD)), null);
      assert.equal(d.local.getItem(UNREAD), null, "read: nothing more to keep");
      await away();
    }
    assert.equal(d.idb.rows.get(words(THREAD)).value, null, "never journaled as a draft");
  }
});

test("the journal refused for a whole session, no room to say what was written in it: nothing typed is put back as it was", async () => {
  const d = device();
  let D = await page(d);
  D.keepDraft(THREAD, "an older draft, and a long one, of many words");
  await away();
  d.idb.refused = true;
  D = await page(d);
  D.keepDraft(HOME, "typed");
  assert.ok(d.local.getItem(UNREAD));
  d.local.room = [...d.local.kept].reduce((n, [k, v]) => n + k.length + v.length, 0);
  D.keepDraft(THREAD, "cut down");
  await away();
  assert.equal(d.local.getItem(UNREAD), null, "not said by halves");
  d.idb.refused = false;
  D = await page(d);
  assert.equal(D.draftOf(THREAD), "cut down");
  assert.equal(D.draftOf(HOME), "typed");
});

test("the journal refused, and the store gone back to an older copy under the page: what was thrown away before it does not come back", async () => {
  const d = device();
  let D = await page(d);
  D.keepDraft(THREAD, "deleted words");
  const older = copyOf(d);
  D.clearDraft(THREAD);
  await away();
  d.idb.refused = true;
  D = await page(d);
  rollBack(d, older);
  for (let i = 0; i < 20; i++) D.keepDraft(HOME, `typed ${i}`);
  await away();
  await back();
  d.idb.refused = false;
  await away();
  await back();
  assert.equal(D.draftOf(THREAD), "", "once the journal is read");
  D = await page(d);
  assert.equal(D.draftOf(THREAD), "", "after a reload");
  assert.equal(D.draftOf(HOME), "typed 19");
});

test("the journal refused, a draft written on the page and then the store gone back to an older copy: its older words are not taken for newer ones", async () => {
  for (const kind of ["emptied", "typed on"])
    for (const writes of [1, 12])
      for (const how of ["the same page", "a page after it"]) {
        const which = `${kind}, ${writes} writes, ${how}`;
        const d = device();
        let D = await page(d);
        D.keepDraft(THREAD, "first");
        const older = copyOf(d);
        if (kind === "emptied") D.clearDraft(THREAD);
        else D.keepDraft(THREAD, "first and second");
        await away();
        d.idb.refused = true;
        D = await page(d);
        D.keepDraft(THREAD, "first, second and third");
        if (kind === "emptied") D.keepDraft(THREAD, "");
        if (how !== "the same page") {
          await away();
          D = await page(d);
        }
        rollBack(d, older);
        for (let i = 1; i <= writes; i++) D.keepDraft(HOME, `typed ${i}`);
        await away();
        d.idb.refused = false;
        for (const start of [1, 2]) {
          D = await page(d);
          assert.equal(D.draftOf(THREAD), kind === "emptied" ? "" : "first, second and third", `${which}, start ${start}`);
          assert.equal(D.draftOf(HOME), `typed ${writes}`, `${which}, start ${start}`);
          await away();
        }
      }
});

test("the journal refused as the page started on an older copy, and a still older one put back under it: what the first held is not taken for words written since", async () => {
  for (const last of ["", "a, b and c"])
    for (const writes of [1, 12]) {
      const which = `${last || "thrown away"}, ${writes} writes`;
      const d = device();
      let D = await page(d);
      D.keepDraft(THREAD, "a");
      await away();
      const oldest = copyOf(d);
      document.visibilityState = "visible";
      D.keepDraft(THREAD, "a and b");
      await away();
      const older = copyOf(d);
      document.visibilityState = "visible";
      D.keepDraft(THREAD, last);
      await away();
      rollBack(d, older);
      d.idb.refused = true;
      D = await page(d);
      assert.equal(D.draftOf(THREAD), "a and b", "all there is to go by");
      rollBack(d, oldest);
      for (let i = 1; i <= writes; i++) D.keepDraft(HOME, `typed ${i}`);
      await away();
      d.idb.refused = false;
      for (const start of [1, 2]) {
        D = await page(d);
        assert.equal(D.draftOf(THREAD), last, `${which}, start ${start}`);
        assert.equal(D.draftOf(HOME), `typed ${writes}`, `${which}, start ${start}`);
        await away();
      }
    }
});

test("an older copy still saying what was written with no journal before it was read: it says nothing of what was written later", async () => {
  const d = device();
  let D = await page(d);
  D.keepDraft(THREAD, "first");
  D.keepDraft(PROJECT, "first");
  await away();
  d.idb.refused = true;
  D = await page(d);
  D.keepDraft(THREAD, "second");
  D.keepDraft(PROJECT, "second");
  await away();
  const older = copyOf(d);
  assert.ok(older.has(UNREAD));
  d.idb.refused = false;
  D = await page(d);
  D.keepDraft(THREAD, "third");
  D.clearDraft(PROJECT);
  await away();
  rollBack(d, older);
  d.idb.refused = true;
  D = await page(d);
  for (let i = 0; i < 12; i++) D.keepDraft(HOME, `typed ${i}`);
  D.keepDraft(THREAD, "fourth");
  await away();
  d.idb.refused = false;
  for (const start of [1, 2]) {
    D = await page(d);
    assert.equal(D.draftOf(THREAD), "fourth", `start ${start}`);
    assert.equal(D.draftOf(PROJECT), "", `start ${start}`);
    assert.equal(D.draftOf(HOME), "typed 11", `start ${start}`);
    await away();
  }
});

test("the journal refused, words the store had no room for put in it once there is: they are the newest on the next start", async () => {
  const d = device();
  let D = await page(d);
  D.keepDraft(THREAD, "short");
  await away();
  d.idb.refused = true;
  D = await page(d);
  d.local.room = [...d.local.kept].reduce((n, [k, v]) => n + k.length + v.length, 0);
  D.keepDraft(THREAD, "short, then more than there is room for");
  assert.equal(d.local.getItem(words(THREAD)), "short");
  d.local.room = Infinity;
  await away();
  await back();
  assert.equal(d.local.getItem(words(THREAD)), "short, then more than there is room for");
  await away();
  d.idb.refused = false;
  D = await page(d);
  assert.equal(D.draftOf(THREAD), "short, then more than there is room for");
});

test("the journal refused and room for one or the other: a draft's words are kept before what is said of them", async () => {
  const d = device();
  let D = await page(d);
  D.keepDraft(THREAD, "short");
  await away();
  d.idb.refused = true;
  D = await page(d);
  D.keepDraft(HOME, "typed");
  assert.ok(d.local.getItem(UNREAD));
  d.local.room = [...d.local.kept].reduce((n, [k, v]) => n + k.length + v.length, 0);
  D.keepDraft(HOME, "typed, and then more of it");
  assert.equal(d.local.getItem(words(HOME)), "typed, and then more of it");
  await away();
  D = await page(d);
  assert.equal(D.draftOf(HOME), "typed, and then more of it");
});

test("the journal refused and words the store had no room for: the older ones it holds are not taken for them", async () => {
  const d = device();
  let D = await page(d);
  D.keepDraft(THREAD, "short");
  D.keepDraft(PROJECT, "first");
  await away();
  document.visibilityState = "visible";
  d.local.room = [...d.local.kept].reduce((n, [k, v]) => n + k.length + v.length, 0);
  D.keepDraft(THREAD, "short, then more than there is room for");
  await away();
  d.idb.refused = true;
  D = await page(d);
  D.keepDraft(THREAD, "short, then other words, no room for them either");
  d.local.room = Infinity;
  D.keepDraft(PROJECT, "first and second");
  await away();
  d.idb.refused = false;
  D = await page(d);
  assert.equal(D.draftOf(THREAD), "short, then more than there is room for", "the last the journal was told");
  assert.equal(D.draftOf(PROJECT), "first and second");
});

test("a value kept for the unread journal that makes no sense is passed over", async () => {
  for (const value of ["", "{", "null", "[]", "7", '{"gen":"x","names":3}', '{"names":[1,null]}', '{"gen":1,"names":[[1,2],["pill:draft:x"],["pill:draft:y","z"],[]]}']) {
    const d = device();
    let D = await page(d);
    D.keepDraft(THREAD, "words");
    await away();
    d.local.setItem(UNREAD, value);
    D = await page(d);
    assert.equal(D.draftOf(THREAD), "words", value);
    assert.equal(d.local.getItem(UNREAD), null, value);
  }
});

test("the store full, a draft cut back to the very words it holds and the page killed at once: the longer words do not come back", async () => {
  const d = device();
  let D = await page(d);
  D.keepDraft(THREAD, "short");
  await away();
  document.visibilityState = "visible";
  d.local.room = [...d.local.kept].reduce((n, [k, v]) => n + k.length + v.length, 0);
  D.keepDraft(THREAD, "short, and then longer");
  await away();
  document.visibilityState = "visible";
  D.keepDraft(THREAD, "short");
  await settled();
  // Killed: what was on its way to the journal never gets there.
  const rows = structuredClone(d.idb.rows);
  await away();
  d.idb.rows = rows;
  D = await page(d);
  assert.equal(D.draftOf(THREAD), "short");
});

// Every draft thrown away with the journal not read: it may never be told of it by the page that did.
test("signed out with the journal not to be had, on an older copy: no draft from before comes back once it is, and what was typed since stays", async () => {
  for (const how of ["refused", "never answered"])
    for (const next of ["shown again", "reload"]) {
      if (how === "never answered" && next === "shown again") continue;
      const which = `${how}, ${next}`;
      const d = device();
      let D = await page(d);
      D.keepDraft(PROJECT, "first");
      const older = copyOf(d);
      D.keepDraft(PROJECT, "first and second");
      D.keepDraft(THREAD, "only the journal has this");
      for (let i = 0; i < 9; i++) D.keepDraft(HOME, `written over ${i}`);
      await away();
      rollBack(d, older);
      if (how === "refused") d.idb.refused = true;
      else d.idb.gate = new Promise(() => {});
      D = await page(d);
      D.clearAllDrafts();
      D.keepDraft(PART, "typed since");
      await away();
      d.idb.refused = false;
      d.idb.gate = null;
      if (next === "shown again") await back();
      else D = await page(d);
      for (const start of [1, 2]) {
        for (const key of [PROJECT, THREAD, HOME]) assert.equal(D.hasDraft(key), false, `${which}, ${key}, look ${start}`);
        assert.equal(D.draftOf(PART), "typed since", `${which}, look ${start}`);
        assert.equal(d.local.getItem(UNREAD), null, "told: nothing more to keep");
        await away();
        assert.doesNotMatch(JSON.stringify([...d.idb.rows.values()]), /only the journal has this/, "nor readable in the journal");
        D = await page(d);
      }
    }
});

test("signed out with the journal not to be had: the drafts' names are not kept on the device", async () => {
  const d = device();
  d.idb.refused = true;
  const D = await page(d);
  D.keepDraft(THREAD, "words");
  D.clearAllDrafts();
  await away();
  await back();
  D.keepDraft(HOME, "typed");
  await away();
  assert.ok(d.local.getItem(UNREAD), "still not read");
  assert.doesNotMatch(JSON.stringify([...d.local.kept]), new RegExp(THREAD));
});

test("signed out, then an older copy from before it, still saying what was written with no journal: nothing signed out comes back", async () => {
  for (const journal of ["read", "not read"]) {
    const d = device();
    d.idb.refused = true;
    let D = await page(d);
    D.keepDraft(THREAD, "signed out words");
    await away();
    const older = copyOf(d);
    assert.ok(older.has(UNREAD));
    if (journal === "read") d.idb.refused = false;
    D = await page(d);
    D.clearAllDrafts();
    D.keepDraft(HOME, "typed since");
    await away();
    d.idb.refused = false;
    D = await page(d);
    await away();
    // Its removal let go of, as one past the newest 500 is.
    for (const name of [...d.idb.rows.keys()]) if (name.endsWith(THREAD)) d.idb.rows.delete(name);
    rollBack(d, older);
    for (const start of [1, 2]) {
      D = await page(d);
      assert.equal(D.draftOf(THREAD), "", `journal ${journal}, start ${start}`);
      assert.equal(D.draftOf(HOME), "typed since", `journal ${journal}, start ${start}`);
      await away();
    }
  }
});

test("signed out, the clock set back, then words typed with the journal not to be had: they are kept", async () => {
  const d = device();
  const real = Date.now;
  try {
    let D = await page(d);
    D.keepDraft(THREAD, "signed out words");
    D.clearAllDrafts();
    await away();
    Date.now = () => real() - 60 * 60_000;
    d.idb.refused = true;
    D = await page(d);
    D.keepDraft(THREAD, "typed since");
    await away();
    d.idb.refused = false;
    for (const start of [1, 2]) {
      D = await page(d);
      assert.equal(D.draftOf(THREAD), "typed since", `start ${start}`);
      await away();
    }
  } finally {
    Date.now = real;
  }
});

test("many drafts thrown away with the journal not to be had: one thrown away before still does not come back", async () => {
  const d = device();
  let D = await page(d);
  D.keepDraft(THREAD, "deleted words");
  const older = copyOf(d);
  D.clearDraft(THREAD);
  for (let i = 0; i < 5; i++) D.keepDraft(HOME, `written over ${i}`);
  await away();
  rollBack(d, older);
  d.idb.refused = true;
  D = await page(d);
  // Six names each: far past 200 names, not 200 drafts.
  for (let i = 0; i < 60; i++) {
    D.keepDraft(`thr_${i}`, "sent");
    D.clearDraft(`thr_${i}`);
  }
  await away();
  d.idb.refused = false;
  D = await page(d);
  assert.equal(D.draftOf(THREAD), "");
  // Past 200 drafts nothing is said, so none written is put back as it was.
  d.idb.refused = true;
  D = await page(d);
  for (let i = 0; i < 201; i++) D.keepDraft(`thr_${i}`, `kept ${i}`);
  await away();
  assert.equal(d.local.getItem(UNREAD), null);
  d.idb.refused = false;
  D = await page(d);
  for (let i = 0; i < 201; i++) assert.equal(D.draftOf(`thr_${i}`), `kept ${i}`);
});

// Several tabs at once: each its own copy of the modules, run on a window, a document and timers of its own.
const js = (name) => ts.transpileModule(readFileSync(new URL(`../src/${name}.ts`, import.meta.url), "utf8"), { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
const DRAFTS = js("drafts")
  .replace(/from "solid-js"/, `from "${import.meta.resolve("solid-js")}"`)
  .replace(/^import .* from "\.\/attach\/.*$/gm, "")
  .replace(/^import .* from "\.\/i18n\/t".*$/m, "const t = (key) => key;")
  .replace(/^import .* from "\.\/thread\/slash\/snippets".*$/m, "const clearAllSnippets = () => {};")
  .replace(/from "\.\/draftJournal"/, 'from "./journal.mjs"');
const JOURNAL = js("draftJournal");
let tabs = 0;
/** The tabs' clock: each step of a run takes a second. */
let clock = Date.parse("2026-01-01");

/** A browser: one device, its tabs open side by side, each with a view of the store of its own, as browsers keep one: a write
 *  is in the writer's at once, and in another tab's as it is told of it, one name at a time. */
class Browser {
  d = device();
  open = [];
  /** `journal`: false, a tab that never has one, whatever the others have. */
  async tab({ journal = true } = {}) {
    const n = tabs++;
    const { d } = this;
    const own = { queue: [], timers: new Map(), window: new EventTarget(), document: Object.assign(new EventTarget(), { visibilityState: "visible" }) };
    const view = (own.view = new Store());
    view.kept = new Map(d.local.kept);
    /** The device's store changed under `k`, by this tab. */
    const wrote = (k, was) => {
      const now = d.local.getItem(k);
      if (now === null) view.removeItem(k);
      else view.setItem(k, now);
      // What it is still to be told of `k` is older than its own.
      for (const told of own.queue) if (told.key === k) told.late = true;
      if (now !== was) for (const t of this.open) if (t !== own) t.queue.push({ key: k, newValue: now });
    };
    const local = {
      get length() {
        return view.length;
      },
      key: (i) => view.key(i),
      getItem: (k) => view.getItem(k),
      setItem: (k, v) => {
        const was = d.local.getItem(k);
        d.local.setItem(k, v);
        wrote(k, was);
      },
      removeItem: (k) => {
        const was = d.local.getItem(k);
        d.local.removeItem(k);
        wrote(k, was);
      },
    };
    let timer = 0;
    own.global = {
      window: own.window, document: own.document, localStorage: local, sessionStorage: new Store(), indexedDB: journal ? d.idb : Object.assign(new Idb(), { refused: true }),
      setTimeout: (run) => (own.timers.set(++timer, run), timer), clearTimeout: (id) => own.timers.delete(id), Date: { now: () => clock },
    };
    (globalThis.__draftTabs ??= [])[n] = own.global;
    const dir = mkdtempSync(join(built, "tab-"));
    const page = `const __tab = globalThis.__draftTabs[${n}];\n`;
    const names = "const { window, document, setTimeout, clearTimeout, Date } = __tab;\n";
    // `globalThis` is the tab's own from here on.
    const wrap = (code) => `import { __tab } from "./tab.mjs";\nconst globalThis = __tab;\n${names}${code}`;
    writeFileSync(join(dir, "tab.mjs"), `${page}export { __tab };`);
    writeFileSync(join(dir, "journal.mjs"), wrap(JOURNAL));
    writeFileSync(join(dir, "drafts.mjs"), wrap(DRAFTS));
    this.open.push(own);
    own.D = await import(pathToFileURL(join(dir, "drafts.mjs")).href);
    await this.settled();
    return own;
  }
  async settled() {
    for (let i = 0; i < 5; i++) {
      await new Promise((r) => setImmediate(r));
      for (const t of this.open)
        for (const told of t.queue.splice(0)) this.#tell(t, told);
    }
  }
  #reach(t, { key, newValue, late }) {
    if (!late && newValue === null) t.view.removeItem(key);
    else if (!late) t.view.setItem(key, newValue);
  }
  #tell(t, told) {
    this.#reach(t, told);
    if (!t.frozen) t.window.dispatchEvent(Object.assign(new Event("storage"), { key: told.key, newValue: told.newValue, storageArea: t.global.localStorage }));
  }
  /** Told of the first `most` changes only: its view of the store has the rest before it is told of them. */
  ahead(t, most) {
    for (const told of t.queue.splice(0, most)) this.#tell(t, told);
    for (const told of t.queue) this.#reach(t, told), (told.late = true);
  }
  /** An older copy of the store put back, under every tab. */
  rollBack(copy) {
    rollBack(this.d, copy);
    for (const t of this.open) {
      t.view.kept = new Map(this.d.local.kept);
      for (const told of t.queue) told.late = true;
    }
  }
  /** Hears of nothing until it is given back. */
  freeze = (t) => void (t.frozen = true);
  thaw = (t) => ((t.frozen = false), this.#see(t, "visible"));
  /** Time passes: what was typed is journaled. */
  async later() {
    clock += 1000;
    for (const t of this.open) for (const [id, run] of [...t.timers]) (t.timers.delete(id), run());
    await this.settled();
  }
  async #see(t, state) {
    t.document.visibilityState = state;
    t.document.dispatchEvent(new Event("visibilitychange"));
    await this.settled();
  }
  hide = (t) => this.#see(t, "hidden");
  show = (t) => this.#see(t, "visible");
  async close(t) {
    t.window.dispatchEvent(new Event("pagehide"));
    await this.settled();
    this.kill(t);
  }
  /** Gone at once: nothing it had yet to journal is, and it hears of nothing more. */
  kill(t) {
    this.open.splice(this.open.indexOf(t), 1);
  }
  /** One gone so given back, on the store as it is now. */
  giveBack(t) {
    t.view.kept = new Map(this.d.local.kept);
    t.queue = [];
    this.open.push(t);
  }
  /** No room for anything longer than what is there. */
  fill() {
    this.d.local.room = [...this.d.local.kept].reduce((n, [k, v]) => n + k.length + v.length, 0);
  }
}

test("the store full, two tabs on one draft: the one put away and shown again takes the other's newer words, never the reverse", async () => {
  const b = new Browser();
  const [one, two] = [await b.tab(), await b.tab()];
  one.D.keepDraft(THREAD, "short");
  await b.later();
  b.fill();
  // Many writes here, so this tab counts far ahead of the other.
  for (let i = 0; i < 20; i++) one.D.keepDraft(THREAD, `short, and older words typed here ${i}`);
  await b.later();
  two.D.keepDraft(THREAD, "short, and the newer words of the other tab");
  await b.later();
  await b.hide(one);
  await b.show(one);
  assert.equal(one.D.draftOf(THREAD), "short, and the newer words of the other tab");
  // And typed on here, it is this tab's again.
  one.D.keepDraft(THREAD, "short, and typed on here after that, the newest");
  await b.later();
  await b.hide(two);
  await b.show(two);
  assert.equal(two.D.draftOf(THREAD), "short, and typed on here after that, the newest");
  // Removed there, it goes here.
  two.D.clearDraft(THREAD);
  await b.later();
  await b.hide(one);
  await b.show(one);
  assert.equal(one.D.draftOf(THREAD), "");
});

test("the store full, one tab's words not in it: another tab that had room for its own does not hide them from the next start", async () => {
  const b = new Browser();
  const [one, two] = [await b.tab(), await b.tab()];
  one.D.keepDraft(THREAD, "short");
  one.D.keepDraft(HOME, "a draft to throw away");
  await b.later();
  b.fill();
  one.D.keepDraft(THREAD, "short, then more than there is room for");
  await b.later();
  two.D.clearDraft(HOME);
  await b.later();
  await b.close(one);
  await b.close(two);
  const next = await b.tab();
  assert.equal(next.D.draftOf(THREAD), "short, then more than there is room for");
  assert.equal(next.D.draftOf(HOME), "");
});

test("the store full, two tabs on one draft, the clock set back an hour: the newer words win all the same", async () => {
  const b = new Browser();
  const [one, two] = [await b.tab(), await b.tab()];
  one.D.keepDraft(THREAD, "short");
  await b.later();
  b.fill();
  for (let i = 0; i < 20; i++) one.D.keepDraft(THREAD, `short, and older words typed here ${i}`);
  await b.later();
  clock -= 60 * 60_000;
  two.D.keepDraft(THREAD, "short, and the newer words of the other tab");
  await b.later();
  await b.hide(one);
  await b.show(one);
  assert.equal(one.D.draftOf(THREAD), "short, and the newer words of the other tab");
  await b.close(one);
  await b.close(two);
  const next = await b.tab();
  assert.equal(next.D.draftOf(THREAD), "short, and the newer words of the other tab");
});

test("an older copy under a tab put away, one opened on it with no journal typed on far past it: a draft thrown away is not shown again, and what was typed stands", async () => {
  for (const refused of [false, true]) {
    const b = new Browser();
    const one = await b.tab();
    one.D.keepDraft(THREAD, "deleted words");
    one.D.keepDraft(HOME, "first");
    await b.later();
    const older = copyOf(b.d);
    one.D.clearDraft(THREAD);
    await b.later();
    await b.hide(one);
    b.rollBack(older);
    b.d.idb.refused = true;
    const two = await b.tab();
    // Kept whole while away, it hears nothing.
    b.open.splice(b.open.indexOf(one), 1);
    for (let i = 0; i < 30; i++) two.D.keepDraft(HOME, `typed ${i}`);
    await b.later();
    b.giveBack(one);
    assert.ok(Number(b.d.local.getItem(GEN)) > b.d.idb.rows.get(words(THREAD)).gen, "numbered past the removal");
    // This tab's own connection is still there, or lost.
    if (!refused) b.d.idb.refused = false;
    else b.d.idb.lost = 2;
    one.document.visibilityState = "visible";
    one.document.dispatchEvent(new Event("visibilitychange"));
    assert.equal(one.D.draftOf(THREAD), "", "as it is shown");
    await b.settled();
    const which = refused ? "journal refused" : "journal read";
    assert.equal(one.D.draftOf(THREAD), "", `once looked through, ${which}`);
    assert.equal(one.D.draftOf(HOME), "typed 29", which);
    await b.later();
    await b.close(one);
    await b.close(two);
    b.d.idb.refused = false;
    b.d.idb.lost = 0;
    const next = await b.tab();
    assert.equal(next.D.draftOf(THREAD), "", `the next start, ${which}`);
    assert.equal(next.D.draftOf(HOME), "typed 29", `the next start, ${which}`);
  }
});

/** Leaves a tab as the back-forward cache keeps one: it hears of no write until it is given back. */
async function frozen(b, t, run) {
  await b.hide(t);
  b.open.splice(b.open.indexOf(t), 1);
  await run();
  await b.later();
  b.giveBack(t);
}

test("the very words removed in a tab put away, written again in another: they stand when it is given back with no journal to be had", async () => {
  for (const other of ["journaled", "with no journal either"]) {
    const b = new Browser();
    const one = await b.tab();
    one.D.keepDraft(THREAD, "ship it");
    one.D.keepDictated(THREAD, true);
    await b.later();
    one.D.clearDraft(THREAD);
    await b.later();
    if (other !== "journaled") b.d.idb.refused = true;
    const two = await b.tab();
    await frozen(b, one, () => {
      two.D.keepDraft(THREAD, "ship it");
      two.D.keepDictated(THREAD, true);
    });
    b.d.idb.refused = true;
    b.d.idb.lost = 2;
    await b.show(one);
    for (const t of [one, two]) assert.deepEqual([t.D.draftOf(THREAD), t.D.dictatedOf(THREAD)], ["ship it", true], other);
    await b.later();
    await b.close(one);
    await b.close(two);
    b.d.idb.refused = false;
    b.d.idb.lost = 0;
    const next = await b.tab();
    assert.deepEqual([next.D.draftOf(THREAD), next.D.dictatedOf(THREAD)], ["ship it", true], `${other}, the next start`);
  }
});

test("two tabs with no journal on an older copy, one with no room to say what it wrote: the other still knows, and nothing deleted comes back", async () => {
  const b = new Browser();
  const first = await b.tab();
  first.D.keepDraft(THREAD, "deleted words");
  first.D.keepDraft(PROJECT, "short");
  await b.later();
  const older = copyOf(b.d);
  first.D.clearDraft(THREAD);
  for (let i = 0; i < 3; i++) first.D.keepDraft(HOME, `written over ${i}`);
  await b.later();
  await b.close(first);
  b.rollBack(older);
  b.d.idb.refused = true;
  const [one, two] = [await b.tab(), await b.tab()];
  one.D.keepDraft(HOME, "typed");
  await b.later();
  b.fill();
  one.D.keepDraft(HOME, "typed, and more of it");
  await b.later();
  assert.equal(b.d.local.getItem(UNREAD), null, "no room for both");
  b.d.local.room = Infinity;
  for (let i = 0; i < 12; i++) two.D.keepDraft(PROJECT, `short, typed on ${i}`);
  await b.later();
  await b.close(one);
  await b.close(two);
  b.d.idb.refused = false;
  const next = await b.tab();
  assert.equal(next.D.draftOf(THREAD), "");
  assert.equal(next.D.draftOf(HOME), "typed, and more of it");
  assert.equal(next.D.draftOf(PROJECT), "short, typed on 11");
});

test("the very words removed, written again in a tab with no journal, another tab writing after it: they are kept", async () => {
  const b = new Browser();
  const one = await b.tab();
  one.D.keepDraft(THREAD, "ship it");
  await b.later();
  one.D.clearDraft(THREAD);
  await b.later();
  b.d.idb.refused = true;
  const two = await b.tab();
  two.D.keepDraft(THREAD, "ship it");
  await b.later();
  one.D.keepDraft(HOME, "typed");
  await b.later();
  await b.close(two);
  await b.close(one);
  b.d.idb.refused = false;
  for (const start of [1, 2]) {
    const next = await b.tab();
    assert.equal(next.D.draftOf(THREAD), "ship it", `start ${start}`);
    assert.equal(next.D.draftOf(HOME), "typed", `start ${start}`);
    await b.close(next);
  }
});

test("a draft written and emptied in a tab with no journal, then an older copy put back: another tab that heard of it does not take the older words for newer", async () => {
  for (const last of ["", "the last words"]) {
    const b = new Browser();
    const one = await b.tab();
    b.d.idb.refused = true;
    const two = await b.tab();
    two.D.keepDraft(THREAD, "older words");
    await b.later();
    const older = copyOf(b.d);
    assert.ok(older.has(UNREAD));
    two.D.keepDraft(THREAD, last);
    await b.later();
    await b.hide(one);
    b.rollBack(older);
    await b.show(one);
    assert.equal(one.D.draftOf(THREAD), last);
    await b.later();
    await b.close(two);
    await b.close(one);
    b.d.idb.refused = false;
    const next = await b.tab();
    assert.equal(next.D.draftOf(THREAD), last, "the next start");
  }
});

test("words heard of from a tab with no journal, another draft journaled since, then an older copy put back: what was heard stands", async () => {
  for (const last of ["first line and the second", ""]) {
    const b = new Browser();
    const one = await b.tab();
    b.d.idb.refused = true;
    const two = await b.tab();
    two.D.keepDraft(THREAD, "first line");
    await b.later();
    const older = copyOf(b.d);
    two.D.keepDraft(THREAD, last);
    await b.later();
    await b.close(two);
    one.D.keepDraft(HOME, "elsewhere");
    await b.later();
    assert.equal(b.d.idb.rows.get(words(HOME)).value, "elsewhere", "this tab has its journal");
    await b.hide(one);
    b.rollBack(older);
    await b.show(one);
    assert.equal(one.D.draftOf(THREAD), last, "shown again");
    await b.later();
    await b.close(one);
    b.d.idb.refused = false;
    const next = await b.tab();
    assert.equal(next.D.draftOf(THREAD), last, "the next start");
    assert.equal(next.D.draftOf(HOME), "elsewhere", "the next start");
  }
});

test("the store full, a tab with no journal typing past its room, another tab journaling the words that fitted: the later ones win once there is room", async () => {
  const b = new Browser();
  const one = await b.tab();
  one.D.keepDraft(THREAD, "words and more");
  await b.later();
  b.d.idb.refused = true;
  const two = await b.tab();
  b.fill();
  two.D.keepDraft(THREAD, "short");
  await b.later();
  two.D.keepDraft(THREAD, "short, then more than there is room for");
  await b.later();
  assert.equal(b.d.local.getItem(words(THREAD)), "short");
  b.d.local.room = Infinity;
  two.D.keepDraft(HOME, "typed");
  await b.later();
  await b.hide(one);
  await b.show(one);
  await b.later();
  assert.equal(b.d.idb.rows.get(words(THREAD)).value, "short", "the tab with a journal told it what fitted");
  await b.hide(two);
  await b.show(two);
  assert.equal(b.d.local.getItem(words(THREAD)), "short, then more than there is room for");
  await b.close(one);
  await b.close(two);
  b.d.idb.refused = false;
  const next = await b.tab();
  assert.equal(next.D.draftOf(THREAD), "short, then more than there is room for");
  assert.equal(next.D.draftOf(HOME), "typed");
});

// Journaled as it is said to be written, both at one time (the tabs' clock stands still within a step): the journal has it,
// and an older copy put back since says nothing newer. No tab is shown again before it closes, but where that is said.
test("the journal to be had only after the page started, the store full: a draft thrown away and journaled does not come back from an older copy", async () => {
  const b = new Browser();
  let t = await b.tab();
  t.D.keepDraft(THREAD, "deleted words");
  await b.later();
  const older = copyOf(b.d);
  b.fill();
  await b.close(t);
  b.d.idb.refused = true;
  t = await b.tab();
  b.d.idb.refused = false;
  t.D.keepDraft(HOME, "far more words than there is any room for in the store");
  await b.later();
  t.D.clearDraft(THREAD);
  await b.later();
  assert.equal(b.d.idb.rows.get(words(THREAD)).value, null, "the journal was told");
  b.rollBack(older);
  b.d.local.room = Infinity;
  t.D.keepDraft(HOME, "typed");
  await b.later();
  await b.close(t);
  for (const start of [1, 2]) {
    t = await b.tab();
    assert.equal(t.D.draftOf(THREAD), "", `start ${start}`);
    assert.equal(t.D.draftOf(HOME), "typed", `start ${start}`);
    await b.later();
    await b.close(t);
    assert.equal(b.d.idb.rows.get(words(THREAD)).value, null, `start ${start}: not journaled as a draft`);
  }
});

test("an older copy that says what was written with no journal, put back twice under a page: a new draft typed in between is kept", async () => {
  const b = new Browser();
  b.d.idb.refused = true;
  let t = await b.tab();
  t.D.keepDraft(PROJECT, "first");
  b.d.idb.refused = false;
  await b.later();
  const older = copyOf(b.d);
  assert.ok(older.has(UNREAD));
  await b.close(t);
  t = await b.tab();
  t.D.keepDraft(PROJECT, "first and second");
  await b.later();
  b.rollBack(older);
  t.D.keepDraft(THREAD, "new words");
  await b.later();
  assert.equal(b.d.idb.rows.get(words(THREAD)).value, "new words", "the journal was told");
  b.rollBack(older);
  t.D.keepDraft(HOME, "typed");
  await b.later();
  await b.close(t);
  for (const start of [1, 2]) {
    t = await b.tab();
    assert.equal(t.D.draftOf(THREAD), "new words", `start ${start}`);
    assert.equal(t.D.draftOf(PROJECT), "first and second", `start ${start}`);
    assert.equal(t.D.draftOf(HOME), "typed", `start ${start}`);
    await b.later();
    await b.close(t);
  }
});

test("an older copy put back under a tab put away, one with no journal typing on far past it: the newest words, journaled, win as the first is shown again", async () => {
  for (const writes of [1, 12]) {
    const b = new Browser();
    const one = await b.tab();
    b.d.idb.refused = true;
    let two = await b.tab();
    two.D.keepDraft(HOME, "first");
    await b.later();
    one.D.keepDraft(THREAD, "older");
    await b.later();
    const older = copyOf(b.d);
    assert.ok(older.has(UNREAD));
    await b.close(two);
    one.D.keepDraft(THREAD, "newest");
    await b.later();
    assert.equal(b.d.idb.rows.get(words(THREAD)).value, "newest", "the journal was told");
    await frozen(b, one, async () => {
      b.rollBack(older);
      two = await b.tab();
      for (let i = 1; i <= writes; i++) {
        two.D.keepDraft(HOME, `typed ${i}`);
        await b.later();
      }
      await b.hide(two);
    });
    await b.show(one);
    assert.equal(one.D.draftOf(THREAD), "newest", `${writes} writes, shown again`);
    await b.later();
    await b.close(one);
    await b.close(two);
    b.d.idb.refused = false;
    for (const start of [1, 2]) {
      const next = await b.tab();
      assert.equal(next.D.draftOf(THREAD), "newest", `${writes} writes, start ${start}`);
      assert.equal(next.D.draftOf(HOME), `typed ${writes}`, `${writes} writes, start ${start}`);
      await b.later();
      await b.close(next);
    }
  }
});

/** The next starts, the journal to be had: each draft as it was last written. */
async function startsWith(b, want, which) {
  b.d.idb.refused = false;
  b.d.idb.lost = 0;
  for (const start of [1, 2]) {
    const t = await b.tab();
    for (const [key, last] of want) assert.equal(t.D.draftOf(key), last, `${which}, ${key}, start ${start}`);
    await b.later();
    await b.close(t);
  }
}

test("words typed on in another tab, its journal never told, a tab with no journal put away meanwhile: it does not say they are its own older ones", async () => {
  for (const how of ["killed", "its database gone"])
    for (const landed of [false, true]) {
      const which = `${how}, ${landed ? "one write journaled" : "none journaled"}`;
      const b = new Browser();
      const two = await b.tab({ journal: false });
      two.D.keepDraft(THREAD, "first");
      await b.later();
      const one = await b.tab();
      await b.later();
      assert.equal(b.d.idb.rows.get(words(THREAD)).value, "first", "told by the tab with a journal");
      await b.hide(two);
      b.kill(two);
      if (landed) {
        one.D.keepDraft(THREAD, "first, then");
        await b.later();
        assert.equal(b.d.idb.rows.get(words(THREAD)).value, "first, then");
      }
      if (how === "killed") {
        one.D.keepDraft(THREAD, "first, then second");
        await b.settled();
        b.kill(one);
      } else {
        b.d.idb.refused = true;
        b.d.idb.lost = Infinity;
        for (const w of ["first, then s", "first, then second"]) {
          one.D.keepDraft(THREAD, w);
          await b.later();
        }
        await b.close(one);
      }
      b.giveBack(two);
      await b.show(two);
      assert.equal(two.D.draftOf(THREAD), "first, then second", which);
      two.D.keepDraft(HOME, "typed");
      await b.later();
      await b.close(two);
      await startsWith(b, [[THREAD, "first, then second"], [HOME, "typed"]], which);
    }
});

test("an older copy put back while a tab with no journal is away: what it finds changed is not taken for later than the journal", async () => {
  const b = new Browser();
  const two = await b.tab({ journal: false });
  two.D.keepDraft(THREAD, "first");
  await b.later();
  const one = await b.tab();
  await frozen(b, two, async () => {
    one.D.keepDraft(THREAD, "first and second");
    await b.later();
    const older = copyOf(b.d);
    one.D.keepDraft(THREAD, "the newest");
    await b.later();
    await b.close(one);
    b.rollBack(older);
  });
  await b.show(two);
  two.D.keepDraft(HOME, "typed");
  await b.later();
  await b.close(two);
  await startsWith(b, [[THREAD, "the newest"], [HOME, "typed"]], "the next start");
});

test("words heard of from a tab with no journal, an older copy put back, then others typed on it: the tab that heard takes the later ones", async () => {
  for (const last of ["newer words", ""]) {
    const b = new Browser();
    const one = await b.tab();
    const two = await b.tab({ journal: false });
    two.D.keepDraft(THREAD, "older");
    await b.later();
    const older = copyOf(b.d);
    // Many writes, so what was heard is numbered far past the older copy.
    for (let i = 0; i < 9; i++) two.D.keepDraft(THREAD, `heard ${i}`);
    await b.later();
    one.D.keepDraft(HOME, "elsewhere");
    await b.later();
    await b.close(two);
    await frozen(b, one, async () => {
      b.rollBack(older);
      const three = await b.tab({ journal: false });
      three.D.keepDraft(THREAD, "newer words");
      if (!last) three.D.clearDraft(THREAD);
      await b.later();
      await b.close(three);
    });
    await b.show(one);
    assert.equal(one.D.draftOf(THREAD), last);
    await b.later();
    await b.close(one);
    await startsWith(b, [[THREAD, last], [HOME, "elsewhere"]], last || "thrown away");
  }
});

test("words found in the store as the page started, no room then to say when they were written, and an older copy put back under it: they win over the journal's older ones", async () => {
  const b = new Browser();
  let t = await b.tab();
  t.D.keepDraft(THREAD, "x");
  await b.later();
  const older = copyOf(b.d);
  t.D.keepDraft(THREAD, "first");
  await b.later();
  await b.close(t);
  t = await b.tab({ journal: false });
  b.fill();
  t.D.keepDraft(THREAD, "again");
  await b.later();
  assert.equal(b.d.local.getItem(words(THREAD)), "again");
  assert.equal(b.d.local.getItem(UNREAD), null, "no room to say so");
  b.d.local.room = Infinity;
  b.kill(t);
  t = await b.tab({ journal: false });
  assert.equal(t.D.draftOf(THREAD), "again");
  b.rollBack(older);
  t.D.keepDraft(HOME, "typed");
  await b.later();
  await b.close(t);
  assert.equal(b.d.idb.rows.get(words(THREAD)).value, "first", "the journal was never told");
  await startsWith(b, [[THREAD, "again"], [HOME, "typed"]], "the next start");
});

test("a tab given back after another typed on an older copy, with no journal: it takes the newer words, not its own", async () => {
  for (const own of ["no journal", "its write lost"]) {
    const b = new Browser();
    const one = await b.tab({ journal: own !== "no journal" });
    one.D.keepDraft(THREAD, "first");
    await b.later();
    const older = copyOf(b.d);
    if (own !== "no journal") b.d.idb.lost = Infinity;
    // Numbered far past the older copy.
    for (let i = 0; i < 9; i++) one.D.keepDraft(THREAD, `its own ${i}`);
    await b.later();
    b.d.idb.lost = 0;
    await frozen(b, one, async () => {
      b.rollBack(older);
      const two = await b.tab({ journal: false });
      two.D.keepDraft(THREAD, "newer");
      await b.later();
      await b.close(two);
    });
    one.document.visibilityState = "visible";
    one.document.dispatchEvent(new Event("visibilitychange"));
    assert.equal(one.D.draftOf(THREAD), "newer", `${own}, as it is shown`);
    await b.settled();
    assert.equal(one.D.draftOf(THREAD), "newer", `${own}, once looked through`);
    one.D.keepDraft(HOME, "typed");
    await b.later();
    await b.close(one);
    await startsWith(b, [[THREAD, "newer"], [HOME, "typed"]], own);
  }
});

test("an older copy put back under two tabs, one with its journal and the other's list taken in: the first keeps what it journaled", async () => {
  for (const last of ["first and second", ""]) {
    const which = last || "thrown away";
    const b = new Browser();
    const one = await b.tab();
    const two = await b.tab({ journal: false });
    one.D.keepDraft(THREAD, "first");
    await b.later();
    const older = copyOf(b.d);
    if (last) one.D.keepDraft(THREAD, last);
    else one.D.clearDraft(THREAD);
    await b.later();
    two.D.keepDraft(HOME, "typed there");
    await b.later();
    one.D.keepDraft(PROJECT, "typed here");
    await b.later();
    assert.equal(b.d.idb.rows.get(words(THREAD)).value, last || null, `${which}, the journal was told`);
    b.rollBack(older);
    await b.hide(one);
    await b.show(one);
    assert.equal(one.D.draftOf(THREAD), last, `${which}, shown again`);
    await b.later();
    await b.close(two);
    await b.close(one);
    await startsWith(b, [[THREAD, last], [PROJECT, "typed here"]], which);
  }
});

test("an older copy put back under two tabs with no journal: the one that only heard of a write does not take the older words for it", async () => {
  for (const last of ["first", ""])
    for (const next of ["typed in", "shown again"]) {
      const which = `${last || "thrown away"}, ${next}`;
      const b = new Browser();
      const one = await b.tab({ journal: false });
      one.D.keepDraft(THREAD, "f");
      await b.later();
      const older = copyOf(b.d);
      const two = await b.tab({ journal: false });
      if (last) for (const w of ["fi", "fir", "firs", "first"]) two.D.keepDraft(THREAD, w);
      else two.D.clearDraft(THREAD);
      await b.later();
      b.rollBack(older);
      one.D.keepDraft(HOME, "typed here");
      await b.later();
      if (next === "typed in") two.D.keepDraft(PROJECT, "typed there");
      else {
        await b.hide(two);
        await b.show(two);
      }
      await b.later();
      await b.close(one);
      await b.close(two);
      await startsWith(b, [[THREAD, last], [HOME, "typed here"], [PROJECT, next === "typed in" ? "typed there" : ""]], which);
    }
});

test("signed out in a tab with no journal, on an older copy: another such tab, that counts far past it, does not forget it", async () => {
  const b = new Browser();
  const first = await b.tab();
  const older = copyOf(b.d);
  for (const w of ["signed", "signed out", "signed out words"]) first.D.keepDraft(THREAD, w);
  await b.later();
  await b.close(first);
  assert.equal(b.d.idb.rows.get(words(THREAD)).value, "signed out words", "the journal was told");
  const two = await b.tab({ journal: false });
  for (let i = 0; i < 9; i++) two.D.keepDraft(HOME, `written over ${i}`);
  await b.later();
  b.rollBack(older);
  const one = await b.tab({ journal: false });
  one.D.clearAllDrafts();
  await b.later();
  two.D.keepDraft(PROJECT, "typed since");
  await b.later();
  await b.close(one);
  await b.close(two);
  await startsWith(b, [[THREAD, ""], [HOME, ""], [PROJECT, "typed since"]], "the next start");
});

test("the store full, a tab with no journal given back on an older copy, no room for its list: words typed there since stand", async () => {
  const b = new Browser();
  const one = await b.tab({ journal: false });
  one.D.keepDraft(THREAD, "thrown away");
  await b.later();
  const older = copyOf(b.d);
  for (let i = 0; i < 9; i++) one.D.keepDraft(PROJECT, `written over ${i}`);
  one.D.clearDraft(THREAD);
  one.D.clearDraft(PROJECT);
  await b.later();
  await frozen(b, one, async () => {
    b.rollBack(older);
    const two = await b.tab({ journal: false });
    two.D.keepDraft(THREAD, "typed since");
    await b.later();
    await b.close(two);
    b.fill();
  });
  await b.show(one);
  assert.equal(b.d.local.getItem(UNREAD), null, "no room for all it knows");
  assert.equal(one.D.draftOf(THREAD), "typed since");
  assert.equal(b.d.local.getItem(words(THREAD)), "typed since", "in the store still");
});

/** Plays `steps`, a moment apart, then closes every window: the next starts have each draft as it was last written. A window
 *  is named by its place in the order they were opened. `soon` before a step: the next follows once the others heard of it,
 *  what was typed not journaled yet; `atOnce`: before they do. */
async function played(which, steps) {
  const b = new Browser();
  const at = [];
  const want = new Map([THREAD, PROJECT, HOME].map((k) => [k, ""]));
  let older = null;
  const does = {
    open: async (journal) => at.push(await b.tab({ journal: journal === "journal" })),
    type: (n, key, w) => (at[n].D.keepDraft(key, w), want.set(key, w)),
    clear: (n, key) => (at[n].D.clearDraft(key), want.set(key, "")),
    signOut: (n) => (at[n].D.clearAllDrafts(), want.forEach((_, k) => want.set(k, ""))),
    copy: () => (older = copyOf(b.d)),
    putBack: () => b.rollBack(older),
    freeze: (n) => b.freeze(at[n]),
    show: (n) => b.show(at[n]),
    hide: (n) => b.hide(at[n]),
    awayAndBack: async (n) => (await b.hide(at[n]), await b.show(at[n])),
    close: (n) => b.close(at[n]),
    kill: (n) => b.kill(at[n]),
    clockBack: () => (clock -= 60 * 60_000),
    // The step after it is at the very time of the one before.
    sameMoment: () => void (clock -= 20),
    ahead: (n, most = 0) => b.ahead(at[n], most),
    roomFor: (most) => ((b.d.local.draftsOnly = true), (b.d.local.room = most)),
    full: (but = 0) => (b.fill(), (b.d.local.room += but)),
    roomAgain: () => (b.d.local.room = Infinity),
    // For every window there is by then: opened again by none of them.
    journalDies: () => ((b.d.idb.refused = true), (b.d.idb.lost = Infinity)),
  };
  for (const [step, ...of] of steps) {
    clock += 10;
    if (step in does) await does[step](...of);
    else await does[of[0]](...of.slice(1));
    // The others hear of it a little after it was made.
    if (step === "soon") {
      clock += 10;
      await b.settled();
    } else if (step !== "atOnce") await b.later();
  }
  for (const t of b.open) if (t.frozen) await b.thaw(t);
  for (const t of [...b.open]) await b.close(t);
  await startsWith(b, want, which);
}

test("signed out, an older copy put back, then words typed in another window not shown since: they are kept", async () => {
  await played("signed out with the journal", [
    ["open", "journal"], ["open", "journal"], ["copy"], ["type", 0, PROJECT, "signed out"], ["signOut", 0], ["putBack"], ["type", 1, THREAD, "typed since"],
  ]);
  await played("words signed out that the journal was never told of", [
    ["open", "none"], ["open", "journal"], ["open", "journal"], ["copy"], ["type", 0, HOME, "signed out"], ["signOut", 2], ["putBack"], ["type", 1, PROJECT, "typed since"],
  ]);
});

test("an older copy from before a sign-out put back under a window that never saw what it holds: writing there does not bring it back", async () => {
  await played("signed out before it was opened", [
    ["open", "none"], ["type", 0, HOME, "signed out"], ["copy"], ["signOut", 0], ["open", "journal"], ["putBack"], ["type", 1, THREAD, "typed since"],
  ]);
});

test("an older copy a tab with no journal counted on from, up to a later write's number: it is not taken for as new as that", async () => {
  await played("a window with its journal writes next", [
    ["open", "journal"], ["open", "journal"], ["copy"], ["type", 1, PROJECT, "journaled"], ["clear", 1, HOME], ["putBack"],
    ["open", "none"], ["type", 2, HOME, "typed there"], ["close", 0], ["type", 1, THREAD, "typed here"],
  ]);
  await played("the window with no journal that wrote it is shown", [
    ["open", "none"], ["open", "journal"], ["copy"], ["type", 0, HOME, "typed here"], ["putBack"], ["open", "none"], ["type", 2, THREAD, "typed there"], ["show", 0],
  ]);
  await played("the window with no journal that wrote it writes next", [
    ["open", "none"], ["open", "none"], ["copy"], ["type", 1, HOME, "typed there"], ["clear", 0, THREAD], ["putBack"],
    ["open", "none"], ["type", 2, THREAD, "over it"], ["type", 0, THREAD, "over that"],
  ]);
});

test("an older copy put back, all a window with its journal knows in it again: what a tab with no journal threw away stays away", async () => {
  await played("one draft", [
    ["open", "none"], ["type", 0, PROJECT, "kept"], ["copy"], ["type", 0, HOME, "thrown away"], ["open", "journal"], ["clear", 0, HOME], ["putBack"], ["type", 1, THREAD, "typed since"],
  ]);
  await played("every draft", [
    ["open", "none"], ["open", "journal"], ["type", 0, HOME, "signed out"], ["copy"], ["type", 0, PROJECT, "signed out too"], ["awayAndBack", 1], ["signOut", 0], ["putBack"], ["type", 1, HOME, "typed since"],
  ]);
});

test("a draft thrown away on an older copy without it, the journal gone meanwhile: another tab does not put it back", async () => {
  await played("one draft", [
    ["open", "journal"], ["journalDies"], ["copy"], ["type", 0, HOME, "kept"], ["type", 0, PROJECT, "thrown away"], ["open", "none"], ["putBack"], ["clear", 0, PROJECT], ["awayAndBack", 1],
  ]);
});

test("signed out in one tab: every tab hears of it once, as it is done or as one that missed it is shown again, and none for a draft thrown away", async () => {
  const b = new Browser();
  const tabs = [await b.tab(), await b.tab(), await b.tab()];
  const heard = tabs.map(() => 0);
  tabs.forEach((t, i) => t.D.onDraftsWiped(() => heard[i]++));
  const [one, , missed] = tabs;
  one.D.keepDraft(THREAD, "words");
  await b.later();
  one.D.clearDraft(THREAD);
  await b.later();
  assert.deepEqual(heard, [0, 0, 0]);
  one.D.clearAllDrafts();
  missed.queue.length = 0;
  await b.later();
  assert.deepEqual(heard, [1, 1, 0]);
  for (let i = 0; i < 2; i++)
    for (const t of tabs) {
      await b.hide(t);
      await b.show(t);
    }
  assert.deepEqual(heard, [1, 1, 1], "once each");
  // A tab opened after hears nothing of it, and one that stopped listening nothing more.
  const next = await b.tab();
  const off = next.D.onDraftsWiped(() => assert.fail("heard after"));
  await b.hide(next);
  await b.show(next);
  off();
  one.D.clearAllDrafts();
  await b.later();
  assert.deepEqual(heard, [2, 2, 2]);
});

test("signing out leaves nothing of a held draft or a paste in the page's memory", async () => {
  const { D, P } = await page(device(), { pastes: true });
  const p = P.addPaste(THREAD, "a long paste");
  P.clearPastes(THREAD);
  P.holdDraft(THREAD, `x [[pill:paste:${p.id}]]`);
  assert.ok(P.heldDraft(THREAD) && P.pasteOf(p.id));
  D.clearAllDrafts();
  assert.equal(P.heldDraft(THREAD), null);
  assert.equal(P.pasteOf(p.id), null);
});

test("signed out in one window, an older copy put back: a tab with no journal does not bring back what it knew", async () => {
  await played("the other window signed out", [
    ["open", "none"], ["open", "journal"], ["type", 0, HOME, "signed out"], ["copy"], ["signOut", 1], ["type", 0, PROJECT, "typed since"], ["open", "none"], ["putBack"], ["show", 2], ["type", 0, THREAD, "typed last"],
  ]);
  await played("the copy counted on from since", [
    ["open", "none"], ["type", 0, PROJECT, "signed out"], ["type", 0, HOME, "first"], ["copy"], ["type", 0, HOME, "signed out"], ["signOut", 0], ["type", 0, THREAD, "typed since"], ["putBack"],
    ["open", "journal"], ["type", 0, THREAD, "typed last"],
  ]);
  await played("words typed since, the window that heard of it shown again", [
    ["open", "none"], ["open", "journal"], ["type", 0, HOME, "first"], ["copy"], ["type", 1, HOME, "signed out"], ["signOut", 0], ["type", 0, HOME, "typed since"], ["putBack"], ["awayAndBack", 1],
  ]);
  await played("three windows, each writing since", [
    ["open", "journal"], ["open", "journal"], ["type", 0, HOME, "signed out"], ["open", "none"], ["copy"], ["signOut", 1], ["type", 1, PROJECT, "typed since"], ["putBack"],
    ["type", 0, PROJECT, "typed over it"], ["type", 2, THREAD, "typed there"], ["type", 0, PROJECT, "typed last"],
  ]);
});

test("the clock set back, then signed out on an older copy: words another window wrote before that do not come back", async () => {
  await played("the clock set back", [
    ["open", "journal"], ["open", "none"], ["type", 0, THREAD, "signed out"], ["clockBack"], ["copy"], ["type", 0, PROJECT, "signed out too"], ["putBack"], ["signOut", 1],
  ]);
  await played("signed out in a window opened after they were written", [
    ["open", "journal"], ["open", "none"], ["type", 1, HOME, "first"], ["clockBack"], ["copy"], ["type", 0, HOME, "signed out"], ["open", "none"], ["putBack"], ["signOut", 2],
  ]);
});

test("the clock set back, then signed out in a window with no journal that heard of a draft: it does not come back", async () => {
  await played("the store never went back", [
    ["open", "none"], ["open", "none"], ["type", 0, PROJECT, "signed out"], ["clockBack"], ["type", 1, THREAD, "signed out too"], ["open", "journal"], ["signOut", 1], ["open", "journal"], ["type", 1, THREAD, "typed since"],
  ]);
  await played("an older copy put back after", [
    ["open", "none"], ["open", "none"], ["type", 1, THREAD, "signed out"], ["clockBack"], ["type", 0, HOME, "signed out too"], ["copy"], ["signOut", 0], ["putBack"], ["type", 0, HOME, "typed since"],
  ]);
});

test("the clock set back, an older copy put back: what is typed is later than a write heard of before, its time told after its words", async () => {
  await played("written with the journal, typed on with none", [
    ["open", "journal"], ["open", "none"], ["copy"], ["clear", 0, THREAD], ["putBack"], ["close", 0], ["clockBack"], ["type", 1, THREAD, "typed since"],
  ]);
});

test("the clock set back, then signed out on an older copy: a write heard of late is dated as it was made, and does not come back", async () => {
  await played("signed out where it was written", [
    ["open", "none"], ["open", "journal"], ["type", 0, PROJECT, "signed out"], ["copy"], ["soon", "type", 0, HOME, "signed out too"], ["soon", "clockBack"], ["soon", "putBack"], ["soon", "signOut", 0],
  ]);
});

test("signed out, an older copy put back, the clock set back: words typed since are later than all another window says it heard of", async () => {
  await played("typed where it was signed out", [
    ["open", "none"], ["open", "none"], ["type", 0, THREAD, "signed out"], ["copy"], ["signOut", 0], ["open", "journal"], ["putBack"], ["clockBack"], ["awayAndBack", 1], ["type", 0, THREAD, "typed since"],
  ]);
});

test("an older copy put back, then words typed in one window: another that hears of them takes them for later than its journal's", async () => {
  await played("signed out before", [
    ["open", "journal"], ["open", "journal"], ["copy"], ["signOut", 1], ["putBack"], ["type", 0, PROJECT, "typed since"],
  ]);
  await played("typed as the window looks the store through", [
    ["open", "journal"], ["open", "journal"], ["type", 0, HOME, "first"], ["copy"], ["type", 1, PROJECT, "signed out"], ["signOut", 1], ["putBack"], ["awayAndBack", 0], ["type", 0, HOME, "typed since"],
  ]);
  await played("typed over a draft just thrown away", [
    ["open", "journal"], ["open", "journal"], ["copy"], ["soon", "clear", 1, HOME], ["soon", "putBack"], ["kill", 1], ["soon", "type", 0, HOME, "typed since"],
  ]);
  await played("thrown away in a window still open, its time told after the words", [
    ["soon", "open", "journal"], ["soon", "open", "journal"], ["soon", "copy"], ["soon", "clear", 1, THREAD], ["soon", "putBack"], ["soon", "type", 0, THREAD, "typed since"],
  ]);
});

test("an older copy put back before a window hears of the last write: what the copy holds is not taken for that write", async () => {
  await played("the window that wrote it killed", [
    ["open", "journal"], ["open", "journal"], ["copy"], ["atOnce", "type", 1, THREAD, "journaled"], ["putBack"], ["kill", 1], ["type", 0, HOME, "typed since"],
  ]);
});

test("a write heard of before the store's number is: it is as new as that number, and stands over an older copy put back", async () => {
  await played("another draft emptied since", [
    ["open", "journal"], ["open", "journal"], ["copy"], ["type", 1, THREAD, "journaled"], ["putBack"], ["clear", 0, HOME],
  ]);
  await played("the window that wrote it closed", [
    ["open", "journal"], ["open", "journal"], ["copy"], ["type", 0, THREAD, "journaled"], ["close", 0], ["putBack"], ["type", 1, PROJECT, "typed since"],
  ]);
});

test("an older copy put back, then words typed in a window that only heard of the ones it lost: both are kept", async () => {
  await played("every window with its journal", [
    ["open", "journal"], ["open", "journal"], ["copy"], ["type", 0, THREAD, "lost"], ["putBack"], ["type", 1, HOME, "typed since"],
  ]);
  await played("typed since in a window with no journal", [
    ["open", "journal"], ["open", "none"], ["copy"], ["type", 1, HOME, "lost"], ["putBack"], ["open", "none"], ["type", 2, PROJECT, "typed since"],
  ]);
});

test("an older copy put back, then the very words it holds typed: they stand over the later ones heard of", async () => {
  await played("heard of from another window", [
    ["open", "journal"], ["type", 0, PROJECT, "first"], ["open", "journal"], ["copy"], ["type", 1, PROJECT, "second"], ["putBack"], ["type", 0, PROJECT, "first"],
  ]);
  await played("thrown away in another window", [
    ["open", "journal"], ["open", "journal"], ["type", 0, THREAD, "first"], ["copy"], ["clear", 1, THREAD], ["putBack"], ["type", 0, THREAD, "first"],
  ]);
});

test("signed out in another window while this one was away, an older copy put back: the words signed out are not journaled again", async () => {
  await played("typed on before it heard", [
    ["open", "journal"], ["type", 0, PROJECT, "signed out"], ["open", "none"], ["copy"], ["freeze", 0], ["signOut", 1], ["type", 0, THREAD, "typed since"], ["putBack"],
  ]);
});

test("words typed since a sign-out in another window, not journaled yet as an older copy is put back: they are kept", async () => {
  const b = new Browser();
  const [one, two] = [await b.tab(), await b.tab()];
  const older = copyOf(b.d);
  one.D.clearAllDrafts();
  await b.settled();
  two.D.keepDraft(THREAD, "typed since");
  await b.settled();
  b.rollBack(older);
  one.D.keepDraft(PROJECT, "typed last");
  await b.settled();
  await b.later();
  for (const t of [...b.open]) await b.close(t);
  await startsWith(b, [[THREAD, "typed since"], [PROJECT, "typed last"], [HOME, ""]], "the next start");
});

test("a draft another window throws away with nothing in the store to take out: gone here as it is heard of, and from a copy that has it", async () => {
  for (const journal of [true, false]) {
    const b = new Browser();
    const [one, two] = [await b.tab(), await b.tab({ journal })];
    const older = copyOf(b.d);
    one.D.keepDraft(THREAD, "thrown away");
    await b.later();
    const between = copyOf(b.d);
    b.rollBack(older);
    const heard = [];
    two.window.addEventListener("storage", (e) => e.key === words(THREAD) && heard.push([e.newValue, two.D.draftOf(THREAD)]));
    one.D.clearDraft(THREAD);
    await b.later();
    assert.deepEqual(heard, [["", ""], [null, ""]], "told of twice, a draft neither time");
    b.rollBack(between);
    await b.hide(two);
    await b.show(two);
    assert.equal(two.D.draftOf(THREAD), "", `journal: ${journal}`);
    assert.equal(b.d.local.getItem(words(THREAD)), null);
  }
});

test("two windows writing at once, before either hears of the other: the last words are kept", async () => {
  await played("one with no journal, its number written over", [
    ["open", "none"], ["open", "journal"], ["atOnce", "type", 0, THREAD, "first"], ["atOnce", "type", 0, HOME, "second"], ["atOnce", "type", 1, PROJECT, "third"], ["atOnce", "open", "none"],
    ["atOnce", "type", 1, THREAD, "fourth"], ["atOnce", "close", 1], ["atOnce", "type", 2, HOME, "typed over it"], ["type", 0, PROJECT, "typed last"],
  ]);
});

test("an older copy put back, a draft typed on in a window that only heard of it: told apart from the journal's by the time, not the number", async () => {
  await played("put away as the copy is put back", [
    ["open", "journal"], ["open", "journal"], ["hide", 1], ["copy"], ["type", 0, PROJECT, "journaled"], ["type", 0, THREAD, "first"], ["putBack"], ["type", 1, THREAD, "typed last"],
  ]);
  await played("signed out before", [
    ["open", "journal"], ["open", "journal"], ["copy"], ["hide", 1], ["signOut", 0], ["type", 0, THREAD, "first"], ["putBack"], ["type", 1, THREAD, "typed last"],
  ]);
});

test("signed out, an older copy put back as the journal is lost: a draft in it this window never saw does not come back", async () => {
  await played("typed on in the window that lost it", [
    ["open", "none"], ["type", 0, THREAD, "signed out"], ["copy"], ["open", "none"], ["signOut", 1], ["open", "journal"], ["putBack"], ["journalDies"], ["type", 2, HOME, "typed since"],
  ]);
});

test("words heard of from a window counting from an older copy: a sign-out it was never told of still takes the ones before it", async () => {
  await played("the journal's window signed out by one with none", [
    ["open", "none"], ["open", "journal"], ["soon", "type", 0, HOME, "first"], ["copy"], ["soon", "type", 1, THREAD, "signed out"], ["soon", "signOut", 0], ["soon", "type", 0, HOME, "typed since"], ["putBack"], ["soon", "open", "journal"],
  ]);
});

test("signed out in one window as another types: the words typed after it are kept, though the store was never told their number", async () => {
  await played("typed in a window with no journal", [
    ["soon", "open", "journal"], ["soon", "open", "none"], ["atOnce", "type", 0, HOME, "signed out"], ["atOnce", "signOut", 0], ["type", 1, PROJECT, "typed since"], ["type", 0, HOME, "typed last"],
  ]);
});

test("signed out, an older copy put back, the store full: words typed since are kept by the journal's word on when", async () => {
  await played("room for one draft", [
    ["open", "journal"], ["type", 0, HOME, "signed out"], ["roomFor", 50], ["copy"], ["open", "journal"], ["signOut", 0], ["putBack"], ["type", 1, PROJECT, "w4"],
  ]);
});

test("an older copy put back, the store full, then signed out at once: what another window journals again does not outlive it", async () => {
  await played("room for one of two", [
    ["open", "journal"], ["copy"], ["roomFor", 50], ["type", 0, THREAD, "w2"], ["open", "journal"], ["putBack"], ["type", 0, HOME, "w3"], ["signOut", 0],
  ]);
});

test("signed out with the journal lost, the clock set back: words typed in a window opened since are later than that", async () => {
  await played("another opened after", [
    ["open", "journal"], ["journalDies"], ["signOut", 0], ["clockBack"], ["open", "none"], ["type", 1, THREAD, "typed since"], ["open", "none"],
  ]);
});

test("a window opened since the clock was set back, on a copy then put back older: what it writes is later than what it read", async () => {
  await played("signed out before", [
    ["soon", "open", "journal"], ["soon", "open", "none"], ["soon", "type", 1, PROJECT, "signed out"], ["soon", "copy"], ["soon", "signOut", 0], ["soon", "clockBack"], ["soon", "type", 1, HOME, "second"],
    ["soon", "open", "journal"], ["soon", "putBack"], ["soon", "type", 2, HOME, "typed since"],
  ]);
});

test("signed out in a window with no journal, an older copy put back: shown again, it knows its own words went with the rest", async () => {
  await played("the journal read by another since", [
    ["soon", "open", "none"], ["soon", "type", 0, THREAD, "signed out"], ["soon", "copy"], ["soon", "open", "none"], ["soon", "signOut", 1], ["soon", "putBack"], ["soon", "open", "journal"], ["awayAndBack", 1],
  ]);
});

test("an older copy a window with no journal wrote on, another such window's words not in it: they are given back", async () => {
  await played("both typing on", [
    ["soon", "open", "none"], ["soon", "type", 0, THREAD, "first"], ["soon", "open", "none"], ["soon", "copy"], ["soon", "type", 1, HOME, "kept"], ["soon", "clear", 0, PROJECT], ["soon", "putBack"],
    ["soon", "open", "journal"], ["soon", "type", 0, THREAD, "second"], ["type", 1, THREAD, "typed last"],
  ]);
});

test("an older copy put back, holding a draft another window threw away: one that heard of it does not say it was written since", async () => {
  await played("signed out there", [
    ["open", "none"], ["open", "none"], ["type", 0, HOME, "signed out"], ["copy"], ["signOut", 1], ["kill", 1], ["putBack"], ["open", "journal"], ["type", 0, PROJECT, "typed since"], ["awayAndBack", 0],
  ]);
  // No window hears of words typed just as the store has them: only that something was written.
  await played("the very words typed again in the other window", [
    ["open", "none"], ["open", "journal"], ["type", 1, THREAD, "the same"], ["copy"], ["signOut", 1], ["putBack"], ["type", 1, THREAD, "the same"], ["type", 0, PROJECT, "typed since"], ["awayAndBack", 0],
  ]);
});

test("words typed in another window, in the store before this one is told of them: writing here does not say they are older", async () => {
  await played("typed in a window with no journal", [
    ["open", "journal"], ["open", "journal"], ["open", "none"], ["type", 0, HOME, "first"], ["atOnce", "type", 2, HOME, "typed since"], ["atOnce", "ahead", 1], ["atOnce", "type", 1, PROJECT, "typed here"],
  ]);
  await played("thrown away in a window with no journal", [
    ["open", "journal"], ["open", "journal"], ["open", "none"], ["type", 0, HOME, "first"], ["atOnce", "clear", 2, HOME], ["atOnce", "ahead", 1], ["atOnce", "type", 1, PROJECT, "typed here"],
  ]);
  await played("typed in a window with its journal, not journaled before the next is opened", [
    ["open", "journal"], ["open", "none"], ["type", 0, PROJECT, "first"], ["atOnce", "type", 0, PROJECT, "typed since"], ["atOnce", "ahead", 1], ["atOnce", "type", 1, HOME, "typed here"], ["open", "journal"],
  ]);
  // Hearing of the one moves this window's own time past the other's. The window typed in goes before its journal has it.
  await played("typed since a sign-out, the sign-out alone heard of", [
    ["open", "journal"], ["open", "journal"], ["atOnce", "type", 1, THREAD, "signed out"], ["soon", "open", "none"], ["atOnce", "signOut", 1], ["atOnce", "type", 0, THREAD, "typed since"],
    ["atOnce", "ahead", 2, 3], ["atOnce", "type", 2, HOME, "typed here"], ["atOnce", "ahead", 1], ["kill", 0],
  ]);
  // Neither has heard of the other, so both writes have one time.
  await played("typed in two windows at one moment, the first alone heard of", [
    ["open", "none"], ["open", "none"], ["open", "journal"], ["atOnce", "type", 2, PROJECT, "first"], ["atOnce", "sameMoment"], ["atOnce", "type", 0, PROJECT, "typed since"],
    ["atOnce", "ahead", 1, 3], ["atOnce", "type", 1, THREAD, "typed here"],
  ]);
});

test("signed out, the clock set back: words typed in a window opened since are kept by one that missed them", async () => {
  await played("no store put back", [
    ["open", "none"], ["open", "journal"], ["signOut", 1], ["open", "none"], ["freeze", 0], ["clockBack"], ["type", 2, THREAD, "typed since"],
  ]);
  await played("typed in one that missed the sign-out", [
    ["open", "none"], ["open", "journal"], ["freeze", 0], ["open", "journal"], ["signOut", 1], ["clockBack"], ["show", 0], ["type", 0, PROJECT, "typed since"], ["show", 2],
  ]);
  // Numbered past the sign-out by a window that read its journal, it is an older copy all the same.
  const older = [
    ["open", "none"], ["open", "none"], ["type", 1, THREAD, "signed out"], ["type", 0, HOME, "signed out too"], ["copy"], ["signOut", 1], ["open", "none"], ["putBack"], ["open", "journal"],
  ];
  await played("an older copy put back, numbered again", [...older, ["show", 2]]);
  await played("and typed on since in another window", [...older, ["open", "none"], ["clockBack"], ["type", 4, PROJECT, "typed since"], ["show", 2]]);
});

test("the store full, then room again: words a window puts back are not taken for newer than those typed since in another", async () => {
  await played("put back as it is shown", [
    ["open", "journal"], ["open", "none"], ["full"], ["type", 1, HOME, "first"], ["type", 0, HOME, "typed over it"], ["roomAgain"], ["awayAndBack", 1], ["show", 0],
  ]);
  await played("signed out meanwhile, unheard", [
    ["open", "none"], ["open", "journal"], ["full"], ["type", 0, HOME, "signed out"], ["signOut", 1], ["roomAgain"], ["type", 0, PROJECT, "typed since"], ["awayAndBack", 0], ["freeze", 1],
  ]);
  // Names and words short enough for what room there is, when they were written too long for it.
  await played("no room to say when words were written", [
    ["open", "journal"], ["open", "none"], ["copy"], ["signOut", 0], ["full", 20], ["type", 1, "P", "here"], ["putBack"], ["type", 0, "H", "w1"], ["roomAgain"], ["awayAndBack", 1],
  ]);
});

/** A run of random steps against what a member would expect: each draft holds what was last written of it, in any tab. */
async function randomRun(seed, { two = false, rolls = false, full = false, refused = false, unread = false }) {
  let n = seed * 7919 + 13;
  const random = () => {
    n = (Math.imul(n ^ (n >>> 15), 2246822519) + 0x9e3779b9) | 0;
    return ((n ^ (n >>> 13)) >>> 0) / 4294967296;
  };
  const pick = (of) => of[Math.floor(random() * of.length)];
  const b = new Browser();
  const at = [await b.tab()];
  if (two) at.push(await b.tab());
  const keys = [THREAD, PROJECT, HOME];
  const want = new Map(keys.map((k) => [k, ""]));
  const log = [];
  let on = 0;
  let copy = null;
  const check = () => {
    for (const k of keys) assert.equal(at[on].D.draftOf(k), want.get(k), `seed ${seed}, ${k}: ${log.join(" | ")}`);
  };
  const awayAndBack = async (from) => {
    await b.later();
    await b.hide(from);
    await b.show(at[on]);
  };
  for (let i = 0; i < 30; i++) {
    clock += 1000;
    const x = random();
    if (x < 0.45) {
      const [k, w] = [pick(keys), pick(["x", "words", "words and more", "x again, longer than before"])];
      log.push(`${on}: ${k} = ${w}`);
      at[on].D.keepDraft(k, w);
      want.set(k, w);
      await b.settled();
    } else if (x < 0.6) {
      const k = pick(keys);
      log.push(`${on}: clear ${k}`);
      at[on].D.clearDraft(k);
      want.set(k, "");
      await b.settled();
    } else if (x < 0.68 && rolls) {
      log.push("copy taken");
      copy = copyOf(b.d);
    } else if (x < 0.76 && copy && !(unread && b.d.idb.refused)) {
      // Words kept nowhere but in the store are not there to give back: `unread`, it goes back only while they are journaled.
      log.push("older copy put back");
      await b.later();
      b.rollBack(copy);
    } else if (x < 0.76 && full) {
      if (b.d.local.room === Infinity) b.fill();
      else b.d.local.room = Infinity;
      log.push(b.d.local.room === Infinity ? "room" : "full");
    } else if (x < 0.84 && two) {
      // The other window, both in view: what this one shows of the last one's words is settled once it is shown again.
      await b.later();
      on = 1 - on;
      log.push(`to ${on}`);
    } else if (x < 0.93) {
      const from = at[on];
      if (two && random() < 0.5) on = 1 - on;
      log.push(`away, back on ${on}`);
      await awayAndBack(from);
      if (at[on] !== from) await awayAndBack(at[on]);
      if (!b.d.idb.refused) check();
    } else {
      // `unread`: the page goes without the journal ever read.
      if (b.d.idb.refused && !unread) {
        b.d.idb.refused = false;
        log.push("journal to be had");
        await awayAndBack(at[on]);
        check();
      }
      await b.later();
      b.d.idb.refused = refused && random() < 0.6;
      log.push(`reload${b.d.idb.refused ? ", the journal refused" : ""}`);
      await b.close(at[on]);
      at[on] = await b.tab();
      if (!b.d.idb.refused) check();
    }
  }
}
for (const [what, how] of [
  ["one tab, older copies put back at any moment", { rolls: true }],
  ["one tab, the store full at times", { full: true }],
  ["one tab, older copies and the journal refused at times", { rolls: true, refused: true }],
  ["one tab, an older copy and the journal refused for whole sessions", { rolls: true, refused: true, unread: true }],
  ["two tabs side by side", { two: true }],
  ["two tabs side by side, the store full at times", { two: true, full: true }],
])
  test(`random steps, ${what}: every draft holds what was last written of it`, async () => {
    for (let seed = 1; seed <= 120; seed++) await randomRun(seed, how);
  });

/** Random steps in one of two windows at a time, the other frozen: each has its journal or never does, one may be killed
 *  with its last write not journaled, and the member may sign out. The store itself is always the newest. */
async function randomFaults(seed) {
  let n = seed * 7919 + 13;
  const random = () => {
    n = (Math.imul(n ^ (n >>> 15), 2246822519) + 0x9e3779b9) | 0;
    return ((n ^ (n >>> 13)) >>> 0) / 4294967296;
  };
  const b = new Browser();
  const keys = [THREAD, HOME];
  const want = new Map(keys.map((k) => [k, ""]));
  const log = [];
  const start = () => {
    const journal = random() < 0.5;
    log.push(`a tab, ${journal ? "its journal to be had" : "no journal"}`);
    return b.tab({ journal });
  };
  let t = await start();
  let other = null;
  for (let i = 0; i < 16; i++) {
    clock += 1000;
    const x = random();
    const key = keys[Math.floor(random() * keys.length)];
    const journaled = random() < 0.5;
    if (x < 0.5) {
      const w = random() < 0.2 ? "the same" : `words ${i}`;
      log.push(`${key} = ${w}`);
      t.D.keepDraft(key, w);
      want.set(key, w);
    } else if (x < 0.56) {
      log.push(`clear ${key}`);
      t.D.clearDraft(key);
      want.set(key, "");
    } else if (x < 0.58) {
      log.push("signed out");
      t.D.clearAllDrafts();
      for (const k of keys) want.set(k, "");
    } else if (x < 0.8) {
      log.push("to the other");
      await b.hide(t);
      b.kill(t);
      const next = other;
      other = t;
      if (next) {
        b.giveBack(next);
        await b.show(next);
      }
      t = next ?? (await start());
    } else {
      log.push("killed");
      b.kill(t);
      t = other ?? (await start());
      if (other) {
        b.giveBack(other);
        await b.show(other);
      }
      other = null;
    }
    await (journaled ? b.later() : b.settled());
  }
  b.kill(t);
  const last = await b.tab();
  for (const k of keys) assert.equal(last.D.draftOf(k), want.get(k), `seed ${seed}, ${k}: ${log.join(" | ")}`);
}
test("random steps, two windows with a journal each or none, one frozen, killed at times: the next start has what was last written", async () => {
  for (let seed = 1; seed <= 120; seed++) await randomFaults(seed);
});
