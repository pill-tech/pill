// The Deliverable View's address guards (`deliverables/viewGuards`), run in Node:
// - `remintShown` (`#13256` P2-4) against the View's 15 s read again (`itm_01M9ZSYTRYCYBR1N11Q356R7G5`): a read that
//   lands while a fresh address is being minted sets a new drawn object (and revision object) with the same key and
//   revision id. The fresh address must still land on it, or the video/PDF adapter falls to "can't be played"; it is
//   dropped only once another file or revision is drawn, a fresher address is drawn, or the View is gone.
// - `mintLands` (`#19817` M1): the main and Compare mints land only while the View is alive and no newer mint was asked;
//   one landing after unmount lets its local copy go, is never held in the drained list, and tells the host nothing.
// - `replaceBefore` (`#19817` M1): Compare's other side, replaced or cleared, lets go of the local copy it drew.
// - `alive` on every landing (`#20153` M1, M2): both mints' failure paths, and the live frame's microtask tell.
// - The main mint's turn is counted before its empty key (`#18388` Step 3 P2-1): Try again clears the record, so the key
//   empties; a mint still out then (the automatic re-mint, PE1) is overtaken and lands or fails into nothing, never over
//   the cleared trouble, and a fresh mint for the same file keeps nothing of it.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";

const [guards] = await loadMany(["deliverables/viewGuards"]);
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const solid = await import(SOLID);
const openTrouble = await load("deliverables/openTrouble", { "solid-js": `import { createEffect, createSignal, untrack } from ${JSON.stringify(SOLID)};` });

const viewSource = () =>
  readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../src/deliverables/DeliverableView.tsx"), "utf8")
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/(^|[^:"'`])\/\/.*$/gm, "$1");

const rev = (id, over = {}) => ({ id, deliverable: "del_1", state: "committed", ...over });
const shown = (key, revision, url = "https://hub.tail/files/stream/tkt_old", local = false) => ({ key, revision, address: { url, local } });

/** A View's drawn signal, and a mint the test lets land when it says. */
function rig(start) {
  let view = start;
  // DeliverableView's `alive`: false once its cleanup ran (and let go of `held`); its `view` keeps its last value.
  let alive = true;
  const writes = [];
  const dropped = [];
  const held = [];
  let release;
  const minted = [];
  const io = {
    read: () => (alive ? view : null),
    write: (next) => {
      writes.push(next);
      view = next;
    },
    mint: (revision) => {
      minted.push(revision);
      return new Promise((r) => (release = r));
    },
    hold: (a) => {
      if (a.local) held.push(a.url);
      return a;
    },
    drop: (url) => dropped.push(url),
  };
  return {
    io,
    writes,
    dropped,
    held,
    minted,
    get view() {
      return view;
    },
    set view(v) {
      view = v;
    },
    unmount: () => {
      alive = false;
      held.length = 0;
    },
    land: (a) => release(a),
  };
}

const FRESH = { url: "https://hub.tail/files/stream/tkt_new", local: false };

test("sameShown: same key and revision id are the same drawn thing, whatever the objects", () => {
  const a = shown("del_1|rev_3", rev("rev_3"));
  assert.equal(guards.sameShown(a, { ...a, revision: rev("rev_3", { state: "proposed" }), address: { url: "x", local: false } }), true);
  assert.equal(guards.sameShown(shown("del_1|live", null), shown("del_1|live", null)), true);
  assert.equal(guards.sameShown(a, shown("del_2|rev_3", rev("rev_3"))), false, "another key");
  assert.equal(guards.sameShown(a, shown("del_1|rev_3", rev("rev_4"))), false, "another revision id");
  assert.equal(guards.sameShown(a, shown("del_1|rev_3", null)), false, "a revision against none");
  assert.equal(guards.sameShown(a, null), false);
  assert.equal(guards.sameShown(null, null), false);
});

test("a read again landing mid-remint (new objects, same key + revision.id) still takes the fresh address", async () => {
  const r = rig(shown("del_1|rev_3", rev("rev_3")));
  const out = guards.remintShown(r.io);
  assert.equal(r.minted[0].id, "rev_3", "mints the revision drawn");
  // The 15 s read again: DeliverableView's revision effect sets `{ ...v, revision: now }`.
  const polled = { ...r.view, revision: rev("rev_3", { summary: "read again" }) };
  r.view = polled;
  r.land(FRESH);
  assert.equal(await out, FRESH.url);
  assert.equal(r.writes.length, 1);
  assert.equal(r.view.address.url, FRESH.url, "the fresh address is drawn");
  assert.equal(r.view.key, "del_1|rev_3");
  assert.equal(r.view.revision, polled.revision, "the read again's revision object is kept, not the stale one");
  assert.deepEqual(r.dropped, []);
});

test("another key drawn mid-remint: the fresh address is dropped", async () => {
  const r = rig(shown("del_1|rev_3", rev("rev_3")));
  const out = guards.remintShown(r.io);
  const other = shown("del_2|rev_9", rev("rev_9"), "https://hub.tail/files/stream/tkt_other");
  r.view = other;
  r.land({ url: "local:copy-1", local: true });
  assert.equal(await out, null);
  assert.equal(r.writes.length, 0);
  assert.equal(r.view, other, "what is drawn now is left alone");
  assert.deepEqual(r.dropped, ["local:copy-1"], "a local copy minted for nothing is let go");
  assert.deepEqual(r.held, []);
});

test("another revision drawn under the same deliverable mid-remint: the fresh address is dropped", async () => {
  const r = rig(shown("del_1|rev_3", rev("rev_3")));
  const out = guards.remintShown(r.io);
  // Same key words would be unusual, but a revision id change alone must refuse too.
  const moved = shown("del_1|rev_3", rev("rev_4"), "https://hub.tail/files/stream/tkt_4");
  r.view = moved;
  r.land(FRESH);
  assert.equal(await out, null);
  assert.equal(r.writes.length, 0);
  assert.equal(r.view, moved);
  assert.deepEqual(r.dropped, [], "a ticket address holds nothing on this device");
});

test("nothing drawn mid-remint (reset): dropped; nothing drawn or bytes held here: nothing minted", async () => {
  const r = rig(shown("del_1|rev_3", rev("rev_3")));
  const out = guards.remintShown(r.io);
  r.view = null;
  r.land({ url: "local:copy-2", local: true });
  assert.equal(await out, null);
  assert.deepEqual(r.dropped, ["local:copy-2"]);

  const empty = rig(null);
  assert.equal(await guards.remintShown(empty.io), null);
  const local = rig(shown("del_1|rev_3", rev("rev_3"), "blob:held", true));
  assert.equal(await guards.remintShown(local.io), null);
  assert.equal(empty.minted.length + local.minted.length, 0);
});

test("a stream over pill.link is minted again on error: the fresh stream lands, the replaced one is let go (#31391 B#6)", async () => {
  // iOS brought its media proxy back on another port: the old stream's address fails; a re-mint opens one on the new.
  const old = "http://127.0.0.1:49152/m/" + "a".repeat(32) + "?t=" + "f".repeat(64);
  const fresh = { url: "http://127.0.0.1:49200/m/" + "b".repeat(32) + "?t=" + "f".repeat(64), local: true, stream: true };
  const r = rig({ key: "del_1|rev_3", revision: rev("rev_3"), address: { url: old, local: true, stream: true } });
  const out = guards.remintShown(r.io);
  assert.equal(r.minted.length, 1, "a stream is minted again, never refused as held bytes");
  r.land(fresh);
  assert.equal(await out, fresh.url);
  assert.equal(r.view.address.url, fresh.url, "the fresh stream is drawn");
  assert.deepEqual(r.held, [fresh.url], "and held");
  assert.deepEqual(r.dropped, [old], "the replaced stream is let go: unregistered, closed, off the held list");
  // The web's stream worker address alike.
  const sw = rig({ key: "del_1|rev_3", revision: rev("rev_3"), address: { url: "https://app.pill.link/__pill_stream/" + "c".repeat(32), local: true, stream: true } });
  const again = guards.remintShown(sw.io);
  sw.land({ url: "https://app.pill.link/__pill_stream/" + "d".repeat(32), local: true, stream: true });
  assert.match(await again, /d{32}$/);
  assert.deepEqual(sw.dropped, ["https://app.pill.link/__pill_stream/" + "c".repeat(32)]);
  // A ticket replaced by a ticket: nothing held, nothing dropped.
  const t = rig(shown("del_1|rev_3", rev("rev_3")));
  const ticket = guards.remintShown(t.io);
  t.land(FRESH);
  await ticket;
  assert.deepEqual(t.dropped, []);
});

test("DeliverableView.remint lets a replaced stream go through releaseHeld", () => {
  assert.match(viewSource(), /remintShown\(\{[^}]*hold, drop: releaseHeld \}\)/);
});

test("a cross-origin mint read into this device is held when it lands", async () => {
  const r = rig(shown("del_1|rev_3", rev("rev_3")));
  const out = guards.remintShown(r.io);
  r.view = { ...r.view, revision: rev("rev_3") };
  r.land({ url: "local:copy-3", local: true });
  assert.equal(await out, "local:copy-3");
  assert.deepEqual(r.held, ["local:copy-3"]);
  assert.deepEqual(r.dropped, []);
});

test("another mint drew a local copy mid-remint (same key + revision): it is kept, the fresh local copy let go", async () => {
  const r = rig(shown("del_1|rev_3", rev("rev_3")));
  const out = guards.remintShown(r.io);
  // The mint effect re-drew the same key while this was in flight, with bytes read into this device and held.
  const redrawn = { ...r.view, revision: rev("rev_3"), address: { url: "blob:redrawn", local: true } };
  r.view = redrawn;
  r.held.push("blob:redrawn");
  r.land({ url: "local:copy-4", local: true });
  assert.equal(await out, "blob:redrawn", "the address drawn now is fresher than the one this replaced");
  assert.equal(r.writes.length, 0, "the drawn local copy is never written over (it would leak)");
  assert.equal(r.view, redrawn);
  assert.deepEqual(r.dropped, ["local:copy-4"], "the copy minted for nothing is let go");
  assert.deepEqual(r.held, ["blob:redrawn"], "the drawn copy stays held, never dropped");
});

test("another mint drew a new ticket mid-remint: it is kept, a fresh ticket is not written over it", async () => {
  const r = rig(shown("del_1|rev_3", rev("rev_3")));
  const out = guards.remintShown(r.io);
  const redrawn = { ...r.view, address: { url: "https://hub.tail/files/stream/tkt_other_mint", local: false } };
  r.view = redrawn;
  r.land(FRESH);
  assert.equal(await out, "https://hub.tail/files/stream/tkt_other_mint");
  assert.equal(r.writes.length, 0);
  assert.equal(r.view, redrawn);
  assert.deepEqual(r.dropped, []);
});

test("the View unmounts mid-remint: a local copy landing after is dropped, never held, and nothing is drawn", async () => {
  const r = rig(shown("del_1|rev_3", rev("rev_3")));
  const out = guards.remintShown(r.io);
  r.unmount();
  r.land({ url: "local:copy-5", local: true });
  assert.equal(await out, null);
  assert.equal(r.writes.length, 0);
  assert.deepEqual(r.held, [], "nothing pushed into the already-drained held list");
  assert.deepEqual(r.dropped, ["local:copy-5"], "the Blob address is let go, not leaked until reload");
});

test("DeliverableView.remint goes through remintShown, never object identity on `view`", () => {
  const here = dirname(fileURLToPath(import.meta.url));
  const src = readFileSync(resolve(here, "../src/deliverables/DeliverableView.tsx"), "utf8")
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/(^|[^:"'`])\/\/.*$/gm, "$1");
  assert.match(src, /const remint = \(\): Promise<string \| null> =>\s*remintShown\(/);
  assert.match(src, /remintShown\(\{\s*read: \(\) => \(alive \? untrack\(view\) : null\)/, "an unmounted View reads nothing drawn");
  assert.doesNotMatch(src, /untrack\(view\)\s*!==\s*v\b/);
});

/**
 * A View's two mints as DeliverableView lands them: `minted`/`mintedBefore` turns, `alive`, the `held` list its cleanup
 * drains, Compare's `before` and the host's `onLoaded`.
 */
function sides() {
  const st = { alive: true, minted: 0, mintedBefore: 0, held: [], dropped: [], view: null, before: null, loaded: 0 };
  const releaseHeld = (url) => {
    const i = st.held.indexOf(url);
    if (i >= 0) st.held.splice(i, 1);
    st.dropped.push(url);
  };
  const hold = (a) => {
    if (a.local) st.held.push(a.url);
    return a;
  };
  const drop = (url) => st.dropped.push(url);
  const setOther = (next) => guards.replaceBefore({ read: () => st.before, write: (b) => (st.before = b), release: releaseHeld }, next);
  const pending = (n) => {
    let land;
    const p = new Promise((r) => (land = r));
    return { n, p, land };
  };
  return {
    st,
    setOther,
    main() {
      const m = pending(++st.minted);
      const done = m.p.then((a) => {
        if (!guards.mintLands(a, st.alive && m.n === st.minted, drop)) return;
        st.view = { address: hold(a) };
        st.loaded++;
      });
      return { land: (a) => (m.land(a), done) };
    },
    other(revision) {
      const m = pending(++st.mintedBefore);
      const done = m.p.then((a) => {
        if (!guards.mintLands(a, st.alive && m.n === st.mintedBefore, drop)) return;
        setOther({ revision, fileUrl: hold(a).url });
      });
      return { land: (a) => (m.land(a), done) };
    },
    clear() {
      ++st.mintedBefore;
      setOther(null);
    },
    unmount() {
      st.alive = false;
      for (const u of st.held) drop(u);
      st.held.length = 0;
    },
  };
}

test("mintLands: a current mint lands; a stale or unmounted one lets its local copy go, a ticket left alone", () => {
  const dropped = [];
  const drop = (u) => dropped.push(u);
  assert.equal(guards.mintLands({ url: "blob:a", local: true }, true, drop), true);
  assert.deepEqual(dropped, []);
  assert.equal(guards.mintLands({ url: "blob:b", local: true }, false, drop), false);
  assert.equal(guards.mintLands(FRESH, false, drop), false);
  assert.deepEqual(dropped, ["blob:b"]);
});

test("the View unmounts mid main mint: the local copy is dropped, never held in the drained list, onLoaded not told", async () => {
  const v = sides();
  const m = v.main();
  v.unmount();
  await m.land({ url: "blob:main-late", local: true });
  assert.deepEqual(v.st.held, []);
  assert.deepEqual(v.st.dropped, ["blob:main-late"]);
  assert.equal(v.st.view, null);
  assert.equal(v.st.loaded, 0);
});

test("the View unmounts mid Compare mint: the local copy is dropped, never held, before left alone", async () => {
  const v = sides();
  const m = v.other(rev("rev_1"));
  v.unmount();
  await m.land({ url: "blob:before-late", local: true });
  assert.deepEqual(v.st.held, []);
  assert.deepEqual(v.st.dropped, ["blob:before-late"]);
  assert.equal(v.st.before, null);
});

test("a main mint overtaken by a newer one is dropped; the newer lands, held and told", async () => {
  const v = sides();
  const old = v.main();
  const now = v.main();
  await old.land({ url: "blob:old", local: true });
  await now.land({ url: "blob:new", local: true });
  assert.deepEqual(v.st.held, ["blob:new"]);
  assert.deepEqual(v.st.dropped, ["blob:old"]);
  assert.equal(v.st.loaded, 1);
});

test("Compare's other side replaced: the local copy it drew is let go, the new one held", async () => {
  const v = sides();
  await v.other(rev("rev_1")).land({ url: "blob:before-1", local: true });
  assert.deepEqual(v.st.held, ["blob:before-1"]);
  await v.other(rev("rev_2")).land({ url: "blob:before-2", local: true });
  assert.equal(v.st.before.fileUrl, "blob:before-2");
  assert.equal(v.st.before.revision.id, "rev_2");
  assert.deepEqual(v.st.held, ["blob:before-2"], "the replaced copy is no longer held until unmount");
  assert.deepEqual(v.st.dropped, ["blob:before-1"]);
});

test("Compare's other side cleared: the local copy it drew is let go; a mint in flight then is dropped", async () => {
  const v = sides();
  await v.other(rev("rev_1")).land({ url: "blob:before-1", local: true });
  const late = v.other(rev("rev_2"));
  v.clear();
  assert.equal(v.st.before, null);
  assert.deepEqual(v.st.held, []);
  assert.deepEqual(v.st.dropped, ["blob:before-1"]);
  await late.land({ url: "blob:before-2", local: true });
  assert.equal(v.st.before, null);
  assert.deepEqual(v.st.held, []);
  assert.deepEqual(v.st.dropped, ["blob:before-1", "blob:before-2"]);
});

test("replaceBefore: the same address set again is not let go; clearing nothing releases nothing", () => {
  const released = [];
  let b = { revision: rev("rev_1"), fileUrl: "https://hub.tail/files/stream/tkt_b" };
  const io = { read: () => b, write: (n) => (b = n), release: (u) => released.push(u) };
  guards.replaceBefore(io, { revision: rev("rev_1"), fileUrl: "https://hub.tail/files/stream/tkt_b" });
  assert.deepEqual(released, []);
  guards.replaceBefore(io, null);
  assert.deepEqual(released, ["https://hub.tail/files/stream/tkt_b"]);
  guards.replaceBefore(io, null);
  assert.deepEqual(released, ["https://hub.tail/files/stream/tkt_b"]);
});

test("DeliverableView lands both mints through mintLands with alive, and sets Compare's other side through replaceBefore", () => {
  const src = viewSource();
  assert.match(src, /if \(!mintLands\(a, alive && n === minted, dropLocalFile\)\) return;\s*trouble\.mintLanded\(\);\s*setOpening\(null\);\s*const was = untrack\(view\);\s*setView\(\{ key: k, revision: rev, address: hold\(a\) \}\)/);
  assert.match(src, /if \(!mintLands\(a, alive && n === mintedBefore, dropLocalFile\)\) return;\s*setOther\(\{ revision: base, fileUrl: hold\(a\)\.url \}\)/);
  assert.match(src, /const setOther = [\s\S]*?=>\s*replaceBefore\(\{ read: \(\) => untrack\(before\), write: \(b\) => void setBefore\(b\), release: releaseHeld \}, next\)/);
  const writes = [...src.matchAll(/setBefore\(/g)].length;
  assert.equal(writes, 1, "before is written only through setOther, so every replace or clear lets go of the copy it drew");
  assert.doesNotMatch(src, /n !== minted(Before)?\b/, "no stale check without alive");
  assert.match(src, /const was = untrack\(view\);\s*setView\(null\);\s*if \(was\?\.address\.local\) releaseHeld\(was\.address\.url\);\s*setOther\(null\);/, "start-over lets both drawn copies go");
});

test("DeliverableView's failing mints and live-frame tell are guarded by alive too (`#20153` M1, M2)", () => {
  const src = viewSource();
  // Error paths: a mint failing after unmount (or overtaken) sets no trouble and clears no other side.
  assert.match(src, /\(e: unknown\) => \{\s*said\.stop\(\);\s*if \(!\(alive && n === minted\)\) return;[^]{0,420}?trouble\.mintRejected\(what,/, "main mint's failure lands only while alive and newest");
  assert.match(src, /\(\) => void \(alive && n === mintedBefore && setOther\(null\)\),/, "Compare mint's failure lands only while alive and newest");
  // A provider's live frame tells its host a microtask later: never once the View is gone.
  assert.match(src, /queueMicrotask\(\(\) => void \(alive && tellLoaded\(\)\)\);/);
  assert.doesNotMatch(src, /queueMicrotask\(\(\) => tellLoaded\(\)\)/);
  // `reset` lets Compare's other side go through `setOther`, declared before it (no forward reference).
  assert.ok(src.indexOf("const setOther = ") < src.indexOf("const reset = "), "setOther is declared before reset");
});

/**
 * DeliverableView's main mint effect against the real `openTrouble`: `minted` counted (as the View does) before the empty
 * key, or (`countFirst` false) after it, as before `#18388` Step 3 P2-1. `run(k)` is the effect running for key `k`; it
 * returns the mint it started (land or reject it), or null for the empty key.
 */
function mainMint(countFirst = true) {
  const st = { alive: true, minted: 0, view: null, dropped: [] };
  let t;
  const dispose = solid.createRoot((d) => {
    t = openTrouble.openTrouble(() => 0, () => !st.view);
    return d;
  });
  const run = (k) => {
    let n;
    if (countFirst) n = ++st.minted;
    if (!k) return null;
    if (!countFirst) n = ++st.minted;
    const what = k.slice(0, k.lastIndexOf("|"));
    t.mintStarted(what);
    let ok, no;
    const p = new Promise((r, j) => ((ok = r), (no = j)));
    const done = p.then(
      (a) => {
        if (!guards.mintLands(a, st.alive && n === st.minted, (u) => st.dropped.push(u))) return;
        t.mintLanded();
        st.view = { key: k, address: a };
      },
      (e) => {
        if (st.alive && n === st.minted) t.mintRejected(what, e.message);
      },
    );
    return { land: (a) => (ok(a), done), reject: (why) => (no(new Error(why)), done) };
  };
  /** Try again: DeliverableView's `reset` (the record cleared, so the key empties) and the trouble cleared. */
  const retry = () => {
    st.view = null;
    t.clear();
    return run("");
  };
  return { st, t, run, retry, dispose };
}

test("P2-1: an automatic re-mint failing after Try again sets no trouble; a fresh mint keeps nothing of it", async () => {
  const m = mainMint();
  await m.run("del_1|rev_1|0").reject("Home server is offline");
  solid.flush();
  assert.equal(m.t.failed(), "Home server is offline");
  // A read lands: the failed mint is tried again (PE1) and is out when the member presses Try again.
  const auto = m.run("del_1|rev_1|1");
  assert.equal(m.retry(), null, "the empty key mints nothing");
  solid.flush();
  assert.equal(m.t.failed(), null, "Try again cleared the trouble");
  await auto.reject("Home server is offline");
  solid.flush();
  assert.equal(m.t.failed(), null, "the overtaken try fails into nothing");
  assert.equal(m.t.mintFailed(), null);
  // The record read again: a fresh mint for the same file and revision starts with no trouble kept for it.
  const fresh = m.run("del_1|rev_1|1");
  solid.flush();
  assert.equal(m.t.failed(), null, "no stale failure kept for the fresh mint (the skeleton, not Try again)");
  await fresh.land({ url: "https://hub.tail/files/stream/tkt_fresh", local: false });
  solid.flush();
  assert.equal(m.t.failed(), null);
  assert.equal(m.st.view.address.url, "https://hub.tail/files/stream/tkt_fresh");
  m.dispose();
});

test("P2-1: an automatic re-mint landing after Try again draws nothing and lets its local copy go", async () => {
  const m = mainMint();
  await m.run("del_1|rev_1|0").reject("the line dropped");
  const auto = m.run("del_1|rev_1|1");
  m.retry();
  await auto.land({ url: "blob:stale", local: true });
  solid.flush();
  assert.equal(m.st.view, null, "nothing drawn over the start-over");
  assert.deepEqual(m.st.dropped, ["blob:stale"]);
  assert.equal(m.t.failed(), null);
  // A fresh mint for the same file then lands as usual.
  await m.run("del_1|rev_1|1").land({ url: "https://hub.tail/files/stream/tkt_fresh", local: false });
  assert.equal(m.st.view.address.url, "https://hub.tail/files/stream/tkt_fresh");
  m.dispose();
});

test("P2-1: counted after the empty key (as before), the overtaken re-mint's failure lands over Try again", async () => {
  // The hazard the order guards against: kept here so the tests above are known to tell the two orders apart.
  const m = mainMint(false);
  await m.run("del_1|rev_1|0").reject("Home server is offline");
  const auto = m.run("del_1|rev_1|1");
  m.retry();
  await auto.reject("Home server is offline");
  solid.flush();
  assert.equal(m.t.failed(), "Home server is offline");
  m.dispose();
});

test("DeliverableView counts the main mint's turn before its empty key, as Compare's", () => {
  const src = viewSource();
  assert.match(src, /mintKey,\s*\(k\) => \{\s*const n = \+\+minted;\s*minting\?\.abort\(\);\s*minting = null;\s*if \(!k\) return;/);
  assert.match(src, /beforeKey,\s*\(k\) => \{\s*const n = \+\+mintedBefore;\s*if \(!k\) return void setOther\(null\);/);
});
