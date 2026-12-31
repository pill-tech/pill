// A text file's bytes as the deliverable adapters show them (`adapters/shared.tsx` `textOf`), with no page: UTF-16 by
// its byte-order mark (little or big end), UTF-8 with a mark or none, the mark never in the text; and a UTF-16 file is
// never one the editor would write back (as UTF-8).

import { test } from "node:test";
import assert from "node:assert/strict";
import { loadMany } from "./ts.mjs";

const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const [shared, edit] = await loadMany(["deliverables/adapters/shared", "deliverables/adapters/textEdit"], {
  "solid-js": `import { Show, createContext, createEffect, createMemo, createSignal, onCleanup, untrack, useContext } from ${JSON.stringify(SOLID)};`,
  "../attach/transfer": "const bytesOfBase64 = () => new Uint8Array(0);",
});

// Past ASCII and past one code unit (an emoji is a surrogate pair), with both kinds of line end.
const TEXT = "# Café — naïve\r\nمرحبا 日本語 🎉\nend\n";
const le = Buffer.from(TEXT, "utf16le");
const utf16le = new Uint8Array([0xff, 0xfe, ...le]);
const utf16be = new Uint8Array([0xfe, 0xff, ...Buffer.from(le).swap16()]);
const utf8 = new Uint8Array(Buffer.from(TEXT, "utf8"));
const utf8Bom = new Uint8Array([0xef, 0xbb, 0xbf, ...utf8]);

test("UTF-16LE with its byte-order mark reads as its words", () => {
  assert.equal(edit.encodingOf(utf16le), "utf-16le");
  assert.equal(shared.textOf(utf16le), TEXT);
  assert.equal(edit.isUtf8(utf16le), false, "never edited and written back as UTF-8");
});

test("UTF-16BE with its byte-order mark reads as its words", () => {
  assert.equal(edit.encodingOf(utf16be), "utf-16be");
  assert.equal(shared.textOf(utf16be), TEXT);
  assert.equal(edit.isUtf8(utf16be), false, "never edited and written back as UTF-8");
});

test("UTF-8 with a byte-order mark reads as its words, the mark dropped", () => {
  assert.equal(shared.textOf(utf8Bom), TEXT);
  assert.equal(edit.isUtf8(utf8Bom), true);
});

test("only a file's first byte-order mark is dropped: a second is a character of its text", () => {
  for (const bytes of [[0xff, 0xfe, 0xff, 0xfe], [0xfe, 0xff, 0xfe, 0xff], [0xef, 0xbb, 0xbf, 0xef, 0xbb, 0xbf]]) assert.equal(shared.textOf(new Uint8Array(bytes)), "\ufeff");
});

test("plain UTF-8 reads as it is; bytes that are not UTF-8 are replaced, never thrown", () => {
  assert.equal(shared.textOf(utf8), TEXT);
  assert.equal(shared.textOf(new Uint8Array([0x61, 0xff, 0x62])), "a\ufffdb");
});

test("a view into a larger buffer, an empty file and a lone mark", () => {
  const held = new Uint8Array([0x7a, 0x7a, ...utf16be, 0x7a]);
  assert.equal(shared.textOf(held.subarray(2, 2 + utf16be.length)), TEXT);
  for (const bytes of [[], [0xff, 0xfe], [0xfe, 0xff], [0xef, 0xbb, 0xbf]]) assert.equal(shared.textOf(new Uint8Array(bytes)), "");
});
