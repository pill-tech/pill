// A shown file whose mint failed is never left on the skeleton for good (waves/active #22036, `IMG_0638`), and is tried
// again by itself (`#18388` PE1):
//
//   - `openTrouble`: a read that lands (every `REREAD_MS`, or a new line's) clears only its own failure, never the mint's,
//     so the reader's trouble and its Retry stay; a read that lands, or a new line, while the file is read but nothing
//     drawn and the last mint failed tries the mint again (`mintTries` one more); while that try is out the failure stays
//     (never the skeleton every reread) and the next read starts nothing over; only a mint that lands clears it; a mint
//     for another file or revision is not the failed one's; Retry (`clear`) starts over with neither.
//   - `DeliverableView` is wired to it: reads set `readFailed` alone and try a failed mint again, a mint's rejection is
//     the mint's, `mintTries` is part of what a mint is for (`mintKey`), a mint starts and lands through it, and `reset`
//     clears both.
//   - Only a failure that can pass by itself (`transientTrouble`) is minted again by each read; one that stays waits for
//     a new line or Try again (`#24173` PE1). A card, which never reads on a timer, reads again once its machine is
//     back (`#24173`).
//   - `#24949`: a path holding "timeout" or "did not answer" is never a timeout (R1); a 502 costs at most one mint more
//     (R4); a view behind what it is to draw (an older revision still drawn while its newer head's mint failed) mints
//     that head again as one with nothing drawn does (N3, `behindMint`).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const solid = await import(SOLID);
// Compiled together, so viewGuards is one module for both (`machineAway` the same function).
const [mod, guards] = await loadMany(["deliverables/openTrouble", "deliverables/viewGuards"], { "solid-js": `import { createEffect, createSignal, untrack } from ${JSON.stringify(SOLID)};` });

const tick = () => new Promise((r) => setTimeout(r, 0));
async function settle(n = 5) {
  for (let i = 0; i < n; i++) {
    solid.flush();
    await tick();
  }
}

/** A view's trouble, its line count and whether it has its file with nothing drawn, each set by the test. */
function view() {
  const [link, setLink] = solid.createSignal(0, { ownedWrite: true });
  const [unshown, setUnshown] = solid.createSignal(true, { ownedWrite: true });
  let t;
  const dispose = solid.createRoot((d) => {
    t = mod.openTrouble(link, unshown);
    return d;
  });
  return { t, newLine: () => setLink((n) => n + 1), setUnshown, dispose };
}

/** What the tests' mint is for: one file at one revision. */
const WHAT = "dlv_1|rev_1";

test("a read that lands never clears a mint that failed: the trouble and its Retry stay", async () => {
  const v = view();
  await settle();
  v.t.mintStarted(WHAT);
  v.t.mintRejected(WHAT, "Home server is offline");
  await settle();
  assert.equal(v.t.failed(), "Home server is offline");
  for (let i = 0; i < 3; i++) {
    v.t.setReadFailed(null);
    await settle();
    assert.equal(v.t.failed(), "Home server is offline", "never the skeleton with no Retry");
  }
  v.dispose();
});

test("a read's own failure shows first, and clearing it leaves the mint's", async () => {
  const v = view();
  v.t.mintRejected(WHAT, "the line dropped");
  v.t.setReadFailed("Home server is offline");
  await settle();
  assert.equal(v.t.failed(), "Home server is offline");
  v.t.setReadFailed(null);
  await settle();
  assert.equal(v.t.failed(), "the line dropped");
  v.dispose();
});

test("PE1: every read that lands tries a failed mint again, its Try again kept until one lands", async () => {
  const v = view();
  await settle();
  v.t.mintStarted(WHAT);
  v.t.mintRejected(WHAT, "Home server is offline");
  await settle();
  // The 15s reread lands: the mint is tried again (the machine may be back) ...
  v.t.setReadFailed(null);
  v.t.retryMint();
  await settle();
  assert.equal(v.t.mintTries(), 1, "one more: the mint's key changes, so it mints again");
  // ... and its start keeps the failure: the pane stays on Try again, never flips to an Opening skeleton.
  v.t.mintStarted(WHAT);
  await settle();
  assert.equal(v.t.failed(), "Home server is offline", "the same mint's failure stays while it is tried again");
  // The next reread, with that try still out, starts nothing over.
  v.t.retryMint();
  await settle();
  assert.equal(v.t.mintTries(), 1, "a try still out is never started over by a read");
  // It fails again (still offline): the next read tries again.
  v.t.mintRejected(WHAT, "Home server is offline");
  await settle();
  assert.equal(v.t.failed(), "Home server is offline");
  v.t.retryMint();
  await settle();
  assert.equal(v.t.mintTries(), 2, "tried again with each read while it still fails");
  // Back online: the mint lands, and only then is the failure gone.
  v.t.mintStarted(WHAT);
  await settle();
  assert.equal(v.t.failed(), "Home server is offline");
  v.t.mintLanded();
  v.setUnshown(false);
  await settle();
  assert.equal(v.t.failed(), null, "a mint that lands clears it");
  v.t.retryMint();
  await settle();
  assert.equal(v.t.mintTries(), 2, "nothing failed: a read mints nothing again");
  v.dispose();
});

/** What the hub and the app say when a file did not open: those that can pass by themselves, and those that stay. */
const TRANSIENT = ["offline", "the line dropped", "The file's address ran out. Try again.", "Home server is offline", "Studio is away", "the machine went away", "the machine did not answer", "no machine is connected", "/Users/me/a.docx is on none of the connected machines (Studio did not answer)"];
const PERMANENT = [
  "This file can only be read where the hub is reached directly",
  "/Users/me/a.docx: No such file or directory (os error 2)",
  "att_01ABCDEF is no longer kept",
  "/Users/me/a.docx: Permission denied (os error 13)",
  "the file is over 64 MiB",
  "Too large to show",
  "that revision's bytes are a snapshot kept on its machine: restore it to read it",
  "Failed to fetch",
  "",
  null,
];

test("transientTrouble: only a failure that can pass by itself (the line, this device, the machine, the address)", () => {
  for (const why of TRANSIENT) assert.equal(mod.transientTrouble(why), true, why);
  for (const why of PERMANENT) assert.equal(mod.transientTrouble(why), false, String(why));
  for (const why of TRANSIENT.slice(3)) assert.equal(mod.machineAway(why), true, why);
  for (const why of [...TRANSIENT.slice(0, 3), ...PERMANENT]) assert.equal(mod.machineAway(why), false, String(why));
});

/** What the hub, its stream and a node say for a moment, none of them a machine away (`#24614` minor 3). */
const TRANSIENT_HUB = [
  "The file did not load (502)", "The file did not load (503)", "The file did not load (504)",
  "access changed while preparing the file: try again",
  "/Users/me/a.docx: Operation timed out (os error 60)", "the read timed out", "Studio: did not answer",
  "/Users/me/a.docx: Connection timed out (os error 110)", "the reader's files.read timed out after 30s", "files.read: timed out after 30s",
  "/Users/me/a.docx: file I/O queue timed out",
];
const PERMANENT_HUB = [
  "The file did not load (500)", "The file did not load (403)", "/Users/me/timeout notes.docx: No such file or directory (os error 2)",
  // `#24949` R1: a path that holds the words, its reason after it. The hub's refusal with its prefix (the tail after the
  // last ": " is the path and the refusal) ...
  "refused: /Users/me/timeouts/.env holds secrets, which are never read",
  "this thread may not read the deliverable's file: /Users/me/did not answer/.env holds secrets, which are never read",
  // ... and with no colon at all (the tail is the whole reason).
  "/Users/me/did not answer.docx is no longer kept",
  "/Users/me/timed out/a.docx is outside the folders this thread may read",
  "C:\\Users\\me\\timeout.docx is no longer kept",
  // A path alone, ending in the words: still a path, never a time.
  "/Users/me/notes timed out",
  "refused: ~/did not answer",
];

test("PE1: the hub's 502/503/504, its own try again and a node's timeout can pass by themselves, and are not a machine away", () => {
  for (const why of TRANSIENT_HUB) {
    assert.equal(mod.transientTrouble(why), true, why);
    assert.equal(mod.machineAway(why), false, why);
  }
  for (const why of PERMANENT_HUB) assert.equal(mod.transientTrouble(why), false, why);
});

test("R1: the timeout branch reads only a reason that ends in the words, never a path that holds them", () => {
  for (const why of PERMANENT_HUB.slice(3)) {
    assert.equal(mod.transientTrouble(why), false, why);
    assert.equal(mod.machineAway(why), false, why);
  }
  // The same paths with a node's timeout after them still pass by themselves.
  for (const why of ["/Users/me/timeouts/.env: Operation timed out (os error 60)", "/Users/me/did not answer.docx: did not answer"]) assert.equal(mod.transientTrouble(why), true, why);
});

test("R1: a mint refused for a path holding \"timeout\" is never minted again by each read", async () => {
  for (const why of PERMANENT_HUB.slice(3)) {
    const v = view();
    await settle();
    v.t.mintStarted(WHAT);
    v.t.mintRejected(WHAT, why);
    await settle();
    for (let i = 0; i < 3; i++) {
      v.t.setReadFailed(null);
      v.t.retryMint();
      await settle();
    }
    assert.equal(v.t.mintTries(), 0, `no mint every REREAD_MS for "${why}"`);
    v.dispose();
  }
});

test("R4: a 502 costs at most one mint more: the next ticket says a failure that stays in the node's own words", async () => {
  const v = view();
  await settle();
  v.t.mintStarted(WHAT);
  v.t.mintRejected(WHAT, "The file did not load (502)");
  await settle();
  v.t.retryMint();
  await settle();
  assert.equal(v.t.mintTries(), 1, "a 502 may be a machine gone mid-read: tried again");
  // The new ticket reads the file's first byte on its node: the file is gone, said as the node says it.
  v.t.mintStarted(WHAT);
  v.t.mintRejected(WHAT, "/Users/me/a.docx: No such file or directory (os error 2)");
  await settle();
  for (let i = 0; i < 3; i++) {
    v.t.retryMint();
    await settle();
  }
  assert.equal(v.t.mintTries(), 1, "never again by each read");
  assert.equal(v.t.failed(), "/Users/me/a.docx: No such file or directory (os error 2)");
  v.dispose();
  // What the bound stands on: the hub's stream answers 502 for a first piece its node did not give, and a node file's
  // ticket reads its first byte before it is made, so a failure that stays fails the ticket in the node's words.
  const hub = readFileSync(resolve(SRC, "../../../crates/hub/src/file_stream.rs"), "utf8");
  assert.match(hub, /_ => return plain\(stream, 502, &\[\], true, head_only\)\.await,/);
  const at = hub.indexOf("async fn node_source(");
  assert.ok(at >= 0, "node_source is there");
  const nodeSource = hub.slice(at, hub.indexOf("#[cfg(test)]", at));
  assert.match(nodeSource, /let \(_, size, node\) = pieces\.read\(0, 1\)\.await\?;/);
  assert.match(hub, /Target::Node \{[^}]*\} => \{[^}]*node_source\(NodePieces/);
  // The app says a stream's status as `localCopy` does.
  const bridge = readFileSync(resolve(SRC, "deliverables/hubBridge.ts"), "utf8");
  assert.match(bridge, /`The file did not load \(\$\{res\.status\}\)`/);
});

test("N3 behindMint: behind with nothing drawn, or with another key's mint drawn; never with no file", () => {
  const table = [
    // [key, shown, behind]
    ["", null, false, "no file yet"],
    ["", { key: "dlv_1|rev_1|0" }, false, "no file (Try again empties the key)"],
    ["dlv_1|rev_1|0", null, true, "nothing drawn"],
    ["dlv_1|rev_1|0", undefined, true, "nothing drawn"],
    ["dlv_1|rev_1|0", { key: "dlv_1|rev_1|0" }, false, "its own mint drawn"],
    ["dlv_1|rev_2|0", { key: "dlv_1|rev_1|0" }, true, "an older revision drawn while its newer head is minted"],
    ["dlv_1|rev_2|1", { key: "dlv_1|rev_1|0" }, true, "still the older revision while the head is tried again"],
    ["dlv_1|live|0", { key: "dlv_1|live|0" }, false, "a provider's live frame"],
  ];
  for (const [key, shown, want, why] of table) assert.equal(mod.behindMint(key, shown), want, why);
});

/**
 * A view as DeliverableView wires it (`behindMint(mintKey(), view())`): its record's revision, its try count and what it
 * draws. `mint(rev)` runs the mint effect for the key now, returning a mint to land or reject.
 */
function wiredView() {
  const [link, setLink] = solid.createSignal(0, { ownedWrite: true });
  const st = { rev: "rev_1", shown: null };
  let t;
  const key = () => `dlv_1|${st.rev}|${t.mintTries()}`;
  const dispose = solid.createRoot((d) => {
    t = mod.openTrouble(link, () => mod.behindMint(key(), st.shown));
    return d;
  });
  const mint = () => {
    const k = key();
    const what = k.slice(0, k.lastIndexOf("|"));
    t.mintStarted(what);
    return {
      land: () => {
        t.mintLanded();
        st.shown = { key: k };
      },
      reject: (why) => t.mintRejected(what, why),
    };
  };
  return { st, t: () => t, mint, newLine: () => setLink((n) => n + 1), dispose };
}

test("N3: an older revision still drawn while its newer head's mint failed (machine away) mints the head again once it can", async () => {
  const v = wiredView();
  await settle();
  v.mint().land();
  assert.deepEqual(v.st.shown, { key: "dlv_1|rev_1|0" });
  // A read brings a newer head; its mint fails with the machine away, the older revision still drawn.
  v.st.rev = "rev_2";
  v.mint().reject("Studio is offline");
  await settle();
  v.t().retryMint();
  await settle();
  assert.equal(v.t().mintTries(), 1, "behind: the head is tried again by a read (a card's once its machine is back)");
  // Still away: it fails again; the next read tries again.
  v.mint().reject("Studio is offline");
  await settle();
  v.t().retryMint();
  await settle();
  assert.equal(v.t().mintTries(), 2);
  // Back: the head lands and is drawn; nothing is minted again after.
  v.mint().land();
  await settle();
  assert.deepEqual(v.st.shown, { key: "dlv_1|rev_2|2" });
  assert.equal(v.t().failed(), null);
  v.t().retryMint();
  v.newLine();
  await settle();
  assert.equal(v.t().mintTries(), 2, "drawn and current: nothing again");
  v.dispose();
});

test("N3: an older revision drawn, its head refused for good, is never minted again by each read; a new line tries once", async () => {
  const v = wiredView();
  await settle();
  v.mint().land();
  v.st.rev = "rev_2";
  v.mint().reject("refused: /Users/me/timeouts/.env holds secrets, which are never read");
  await settle();
  for (let i = 0; i < 3; i++) {
    v.t().retryMint();
    await settle();
  }
  assert.equal(v.t().mintTries(), 0);
  v.newLine();
  await settle();
  assert.equal(v.t().mintTries(), 1, "a new line tries it once");
  v.dispose();
});

test("machineAway is one classifier: openTrouble's is viewGuards', and loadReason calls it", () => {
  assert.equal(mod.machineAway, guards.machineAway);
  const bridge = readFileSync(resolve(SRC, "deliverables/hubBridge.ts"), "utf8");
  assert.match(bridge, /import \{ machineAway \} from "\.\/viewGuards";/);
  assert.match(bridge, /if \(machineAway\(r\)\) return "Its machine is offline\. It shows again once the machine is back\.";/);
  assert.equal(bridge.match(/is on none of the connected machines/g), null, "no copy of its regex");
});

test("machinesUp: the card's machine alone when known, else every machine up; null with no health", () => {
  const places = [
    { kind: "node", id: "nod_a", name: "Home server", up: true },
    { kind: "node", id: "nod_b", name: "Studio", up: false },
    { kind: "node", id: "nod_c", name: "Laptop" },
    { kind: "sandbox", id: "sbx_1", up: true },
  ];
  const table = [
    // [places, node, up]
    [places, "nod_a", "nod_a"],
    [places, "nod_b", ""],
    [places, "nod_zz", "", "a machine the health row does not name is not up"],
    [places, null, "nod_a\u0000nod_c", "not known: every machine up, sorted, never a sandbox"],
    [[], null, ""],
    [[], "nod_a", ""],
    [undefined, "nod_a", null, "no health row"],
    [{ places: [] }, null, null, "a health row without places"],
  ];
  for (const [p, node, up, why] of table) assert.equal(guards.machinesUp(p, node), up, why ?? `${node}`);
});

test("cardBack: a card's first look follows away, then only a machine newly up reads again", () => {
  const table = [
    // [samples, reads again at each]
    [["nod_a"], [true], "first look up: the machine was already back (a flap shorter than the health beat)"],
    [[""], [false], "first look down"],
    [["", "nod_a"], [false, true], "down, then up"],
    [["nod_a", "nod_a", "nod_a"], [true, false, false], "at most one read more per spell"],
    [["nod_a", "", "nod_a"], [true, false, true], "up, down, up again"],
    [["a", "a\u0000b", "b"], [true, true, false], "not known: any machine newly up"],
    [[null, "nod_a"], [false, true], "no health yet, then up"],
    [["nod_a", null, "nod_a"], [true, false, true], "a spell ended (no longer waiting): the next sample is a first look"],
  ];
  for (const [samples, want, why] of table) {
    const edge = guards.cardBack();
    assert.deepEqual(samples.map((s) => edge.step(s)), want, why);
  }
});

test("PE1: a failure that stays (gone, refused, too large, the refusal over the line) is never minted again by each read", async () => {
  for (const why of PERMANENT.filter(Boolean)) {
    const v = view();
    await settle();
    v.t.mintStarted(WHAT);
    v.t.mintRejected(WHAT, why);
    await settle();
    for (let i = 0; i < 3; i++) {
      v.t.setReadFailed(null);
      v.t.retryMint();
      await settle();
    }
    assert.equal(v.t.mintTries(), 0, `no mint every REREAD_MS for "${why}"`);
    assert.equal(v.t.failed(), why, "its trouble and Try again stay");
    // A new line still tries it once: what stayed over the old line may not over the new one.
    v.newLine();
    await settle();
    assert.equal(v.t.mintTries(), 1, `a new line tries "${why}" again`);
    v.dispose();
  }
});

test("a mint for another file or revision is not the failed one's: it opens on the skeleton", async () => {
  const v = view();
  await settle();
  v.t.mintStarted(WHAT);
  v.t.mintRejected(WHAT, "Home server is offline");
  await settle();
  v.t.mintStarted("dlv_1|rev_2");
  await settle();
  assert.equal(v.t.failed(), null);
  v.dispose();
});

test("a new line while nothing is drawn and the last mint failed mints again, even with a try out", async () => {
  const v = view();
  await settle();
  v.t.mintStarted(WHAT);
  v.t.mintRejected(WHAT, "the line dropped");
  await settle();
  v.newLine();
  await settle();
  assert.equal(v.t.mintTries(), 1, "one more: the mint's key changes, so it mints again");
  // That try went over the line that dropped: a new line tries again though it is out.
  v.t.mintStarted(WHAT);
  v.newLine();
  await settle();
  assert.equal(v.t.mintTries(), 2, "each new line while it still failed");
  v.dispose();
});

test("a new line or a read with no mint failed, or with the file drawn, mints nothing again", async () => {
  const v = view();
  await settle();
  v.newLine();
  v.t.retryMint();
  await settle();
  assert.equal(v.t.mintTries(), 0, "no mint failed");
  v.t.mintRejected(WHAT, "the line dropped");
  v.setUnshown(false);
  await settle();
  v.newLine();
  v.t.retryMint();
  await settle();
  assert.equal(v.t.mintTries(), 0, "something is drawn already");
  v.dispose();
});

test("clear (another file, or Retry) starts over with neither failure", async () => {
  const v = view();
  v.t.mintRejected(WHAT, "the line dropped");
  v.t.setReadFailed("Home server is offline");
  v.t.clear();
  await settle();
  assert.equal(v.t.failed(), null);
  assert.equal(v.t.readFailed(), null);
  assert.equal(v.t.mintFailed(), null);
  // A mint for the same file after Retry is a fresh one: nothing of the old failure is kept for it.
  v.t.mintStarted(WHAT);
  await settle();
  assert.equal(v.t.failed(), null);
  v.dispose();
});

test("DeliverableView is wired to it: reads, mints, the mint's key and reset", () => {
  const src = readFileSync(resolve(SRC, "deliverables/DeliverableView.tsx"), "utf8");
  // Behind (`#24949` N3): nothing drawn, or an older revision drawn while its head's mint failed.
  assert.match(src, /const trouble = openTrouble\(link, \(\) => behindMint\(mintKey\(\), view\(\)\)\);/);
  assert.match(src, /import \{ behindMint, openTrouble \} from "\.\/openTrouble";/);
  assert.ok(src.indexOf("const mintKey = createMemo(") < src.indexOf("const cardWaits = createMemo("), "the card reads mintKey once it is made");
  assert.doesNotMatch(src, /\bsetFailed\(|\bsetMintFailed\(/, "one failure for both is gone; a mint's goes through its start, rejection and landing");
  // `readAll` sets the reads' failure alone, and every read that lands tries a failed mint again (PE1): the deliverable's
  // reads, a page's, and a machine's file (the Files reader), which has nothing of the hub's to read.
  const readAll = src.slice(src.indexOf("const readAll = async"), src.indexOf("/** Another file in the same place, or a retry"));
  assert.match(readAll, /setReadFailed\(null\);\s*\/\/[^\n]*\n\s*trouble\.retryMint\(\);/);
  assert.match(readAll, /setReadFailed\(e instanceof Error \? e\.message : String\(e\)\)/);
  assert.match(readAll, /if \(!untrack\(record\)\) setRecord\(withOverrides\(fileRecord\(t\), untrack\(\(\) => props\.titleOverride\), untrack\(\(\) => props\.mimeOverride\)\)\);\s*else trouble\.retryMint\(\);/);
  assert.equal(readAll.match(/trouble\.retryMint\(\)/g)?.length, 3, "each kind of read");
  assert.doesNotMatch(readAll, /mintRejected|mintLanded|mintStarted/, "a read never clears the mint's failure");
  // A mint starts for what it is (its key without the try count), and its rejection and landing are the mint's.
  assert.match(src, /const what = k\.slice\(0, k\.lastIndexOf\("\|"\)\);\s*trouble\.mintStarted\(what\);[^]{0,300}?mint\(rev, undefined, \{ stopped: \(\) => !\(alive && n === minted\), signal: mine\.signal \}, undefined, untrack\(isCard\) \? undefined : said\)\.then\(/);
  assert.match(src, /if \(!mintLands\(a, alive && n === minted, dropLocalFile\)\) return;\s*trouble\.mintLanded\(\);/);
  assert.match(src, /if \(!\(alive && n === minted\)\) return;\s*const why = e instanceof Error \? e\.message : String\(e\);[^]{0,420}?trouble\.mintRejected\(what, why\);/);
  assert.match(src, /if \(untrack\(live\)\) \{\s*trouble\.mintLanded\(\);/);
  // Try again empties the key: a mint still out is overtaken first, so its rejection never lands over the cleared
  // trouble (`#18388` Step 3 P2-1).
  assert.match(src, /mintKey,\s*\(k\) => \{\s*(\/\/[^\n]*\n\s*)*const n = \+\+minted;\s*minting\?\.abort\(\);\s*minting = null;\s*if \(!k\) return;/);
  // A read over the line stops once the view is gone or minted again (addendum, #22036): Compare's other side too.
  assert.match(src, /void mint\(base, undefined, \{ stopped: \(\) => !\(alive && n === mintedBefore\), signal: mine\.signal \}\)\.then\(/);
  // Every kind reads with the same options (`read`): the mint's own (its stop, its type), and a drag out's cap on top
  // where one is asked (Wave N4).
  assert.match(src, /const read = most !== undefined \? \{ \.\.\.opts, most, noProbe: true \} : untrack\(isCard\) \? \{ \.\.\.opts, card: true \} : opts;/);
  assert.match(src, /fileAddressOf\(r, rev, disposition, read\)/);
  // A machine's file and a kept one take the mint's disposition too: Download asks for `attachment` (Step 4 P2-3).
  assert.match(src, /nodeFileAddress\(t\.node, t\.path, t\.thread \?\? null, read, disposition\)/);
  assert.match(src, /keptFileAddress\(t\.attachment, t\.thread \?\? null, t\.name, read, disposition\)/);
  assert.match(src, /return `\$\{r\.id\}\|\$\{live\(\) \? "live" : \(wanted\(\)\?\.id \?\? ""\)\}\|\$\{mintTries\(\)\}`;/);
  // Start over: both cleared.
  const reset = src.slice(src.indexOf("const reset = () => {"), src.indexOf("createEffect(key, reset"));
  assert.match(reset, /trouble\.clear\(\);/);
  // A card never reads on a timer: one that failed with its machine away reads again once that machine (or, not known,
  // any machine) is back, the hub's health watched only while it waits so (`#24173`).
  // Only while behind: with nothing drawn, or still showing an older revision (it shows that, not the words, `#24614`
  // nit) whose newer head's mint failed with its machine away, minted again once that machine is back (`#24949` N3).
  assert.match(src, /const cardWaits = createMemo\(\(\) => isCard\(\) && behindMint\(mintKey\(\), view\(\)\) && machineAway\(failed\(\)\)\);/);
  assert.match(src, /const health = useRow\("health", \(\) => \(cardWaits\(\) \? "workspace" : null\)\);/);
  assert.match(src, /if \(!cardWaits\(\)\) return null;\s*const src = record\(\)\?\.source;\s*return machinesUp\(health\(\)\?\.places, nodeTarget\(\)\?\.node \?\? \(src\?\.kind === "node" \? src\.node : null\)\);/);
  // The edge is `cardBack`'s (tested above): its first look follows away (`#24614` minor 1).
  assert.match(src, /const cardEdge = cardBack\(\);\s*createEffect\(cardMachinesUp, \(up\) => \{\s*if \(cardEdge\.step\(up\)\) void readAll\(\);\s*\}\);/);
  assert.doesNotMatch(src, /upBefore/, "no edge of its own in the View");
  // The skeleton shows only while nothing failed.
  assert.match(src, /<Show\s+when=\{failed\(\)\}\s+fallback=\{\s*<Show\s+when=\{cancelled\(\)\}\s+fallback=\{\s*<Streaming[^]*?<div class="dlv-state" role="status" aria-label="Opening">/);
});
