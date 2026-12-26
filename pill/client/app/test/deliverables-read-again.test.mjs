// A deliverable read by range over pill.link whose line drops part way (Review 1 #57422 P2-1): the read says it broke off
// (`Bytes` `dropped`), Try again reads on from the blocks it has, and a new line does it by itself; one refused is never
// tried again. A ticket's address is minted afresh first, once, and a reader that follows its address
// is not told twice. With no page: `useBytes`, `useBytesAgain` and `useReread` (`adapters/shared.tsx`) over the real
// `RelayRangeSource`; each adapter's own Try again is pinned by its source.

import { after, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const solid = await import(SOLID);
const [shared, held, relay] = await loadMany(["deliverables/adapters/shared", "deliverables/localBytes", "files/relayRange"], {
  "solid-js": `import { Show, createContext, createEffect, createMemo, createSignal, onCleanup, untrack, useContext } from ${JSON.stringify(SOLID)};`,
  "../attach/transfer": "const bytesOfBase64 = () => new Uint8Array(0);",
});

const BLOCK = 510 * 1024;
const tick = () => new Promise((r) => setTimeout(r, 0));
async function until(fn, what) {
  for (let i = 0; i < 400; i++) {
    solid.flush();
    if (fn()) return;
    await tick();
  }
  assert.fail(`never: ${what}`);
}
/** Time enough for anything that would be read, or said, to have been. */
async function settle() {
  for (let i = 0; i < 20; i++) {
    solid.flush();
    await tick();
  }
}

/** A file of `blocks` blocks on a line that drops every read from `dropFrom` on while it is set. */
function world(blocks, dropFrom) {
  const file = new Uint8Array(blocks * BLOCK - 7);
  for (let i = 0; i < file.length; i += 997) file[i] = i & 255;
  const w = { file, dropFrom, asked: [] };
  const source = new relay.RelayRangeSource(async (offset, length) => {
    w.asked.push(offset / BLOCK);
    await tick();
    if (w.dropFrom !== null && offset >= w.dropFrom * BLOCK) throw new Error("the line dropped");
    return { bytes: file.slice(offset, offset + length), size: file.length };
  });
  w.url = held.holdLocalRange(source, () => source.close());
  return w;
}
const roots = [];
after(() => roots.forEach((d) => d()));
const root = (fn) => solid.createRoot((d) => (roots.push(d), fn()));

test("a range read dropped part way says so; Try again reads on from the blocks it has", async () => {
  const w = world(12, 6);
  const r = root(() => shared.useBytesAgain(() => w.url, 32 << 20));
  await until(() => r.bytes().s === "no", "the read failed");
  assert.equal(r.dropped(), true);
  const before = w.asked.length;
  r.retry();
  await until(() => r.bytes().s === "no" && w.asked.length > before, "still down: said again");
  assert.equal(r.dropped(), true, "Try again stays");
  w.dropFrom = null;
  w.asked.length = 0;
  r.retry();
  await until(() => r.bytes().s === "ok", "the file came in");
  assert.deepEqual(r.bytes().bytes, w.file);
  assert.equal(r.dropped(), false);
  assert.ok(Math.min(...w.asked) >= 6, `only what was missing crossed the line again (${w.asked})`);
  held.dropLocalFile(w.url);
});

test("a file past its caller's most, or one refused, is no dropped read", async () => {
  const w = world(4, null);
  const big = root(() => shared.useBytesAgain(() => w.url, BLOCK));
  await until(() => big.bytes().s === "big", "past the most");
  assert.equal(big.dropped(), false);
  held.dropLocalFile(w.url);
  globalThis.fetch = async () => new Response("no", { status: 403 });
  const refused = root(() => shared.useBytesAgain(() => "https://hub.tail/files/stream/abc", BLOCK));
  await until(() => refused.bytes().s === "no", "refused");
  assert.equal(refused.dropped(), false);
  globalThis.fetch = async () => {
    throw new TypeError("Failed to fetch");
  };
  const off = root(() => shared.useBytesAgain(() => "https://hub.tail/files/stream/abc", BLOCK));
  await until(() => off.bytes().s === "no", "broke off");
  assert.equal(off.dropped(), true, "a direct read that broke off is worth it too");
});

test("a new line tries a dropped read again by itself, once, and nothing that did not drop", async () => {
  const [line, setLine] = solid.createSignal(1, { ownedWrite: true });
  const [dropped, setDropped] = solid.createSignal(false, { ownedWrite: true });
  let n = 0;
  root(() => shared.useReread(dropped, () => "local:range-9", () => n++, { host: { line } }));
  await settle();
  assert.equal(n, 0, "nothing as it mounts");
  setLine(2);
  await settle();
  assert.equal(n, 0, "nothing dropped, nothing read again");
  setDropped(true);
  await settle();
  assert.equal(n, 0, "never by itself on the same line");
  setLine(3);
  await settle();
  assert.equal(n, 1);
});

test("a ticket's address is minted afresh first, one mint at a time; a reader that follows its address is not told twice", async () => {
  const was = "https://hub.tail/files/stream/old";
  let give;
  let mints = 0;
  const host = { remintFileUrl: () => (mints++, new Promise((ok, no) => (give = { ok, no }))) };
  const told = [];
  const follows = root(() => shared.useReread(() => true, () => was, (u) => told.push(u), { host }));
  follows();
  follows();
  assert.equal(mints, 1, "pressed twice, minted once");
  give.ok("https://hub.tail/files/stream/new");
  await settle();
  assert.deepEqual(told, [], "its new address reads it again by itself");
  follows();
  give.ok(was);
  await settle();
  assert.deepEqual(told, [was], "the same address back is read again");
  follows();
  give.no(new Error("offline"));
  await settle();
  assert.deepEqual(told, [was, null], "none to give: the one it has");
  told.length = 0;
  const once = root(() => shared.useReread(() => true, () => was, (u) => told.push(u), { host, follows: false }));
  once();
  give.ok("https://hub.tail/files/stream/newer");
  await settle();
  assert.deepEqual(told, ["https://hub.tail/files/stream/newer"], "one that reads once is handed it");
});

test("each adapter offers Try again for a read that broke off, never in a card", () => {
  const of = (p) => readFileSync(resolve(SRC, "deliverables", p), "utf8");
  const text = of("adapters/CodeAndDocsAdapter.tsx");
  assert.match(text, /<Show when=\{props\.t\.dropped\(\)\}[^]*?action=\{inline\(\) \? undefined : \{ label: "Try again", run: \(\) => props\.t\.reread\(\) \}\}/);
  assert.match(of("adapters/DataGridAdapter.tsx"), /dropped\(\) && props\.placement !== "inline" \? \{ action: \{ label: "Try again", run: reread \} \}/);
  assert.match(of("adapters/Model3dAdapter.tsx"), /dropped\(\) && props\.placement !== "inline" \? \{ action: \{ label: "Try again", run: reread \} \}/);
  const picture = of("adapters/ImageAdapter.tsx");
  assert.match(picture, /setRaster\(\{ s: "no", why: b\.why, lost: b\.dropped \}\)/);
  assert.match(picture, /if \(isTicketAddress\(untrack\(address\)\)\) remintOrSay\(\);\s*else setBroken\("load"\);/);
  const office = of("office/OfficeView.tsx");
  assert.match(office, /<Match when=\{phase\(\) === "dropped"\}>\s*<FallbackCard [^\n]*action: \{ label: OFFICE_WORDS\.tryAgain, run: reread \}/);
  // The surface hands every adapter the hub's line count, and says when a Download is reading over it.
  assert.match(of("DeliverableView.tsx"), /downloading=\{downloading\(\)\}\s*line=\{link\(\)\}/);
  assert.match(of("DeliverableView.tsx"), /if \(readingOver\) return readingOver\.raise\(\);\s*if \(!r\) return;/);
});

test("a page of any size loads its Preview unasked, never in a card, never over the reader's Cancel", () => {
  assert.match(readFileSync(resolve(SRC, "deliverables/adapters/CodeAndDocsAdapter.tsx"), "utf8"), /const unasked = \(\) => props\.placement !== "inline" && t\.size\(\) !== null && !source\(\) && t\.whole\(\) === null;/);
});
