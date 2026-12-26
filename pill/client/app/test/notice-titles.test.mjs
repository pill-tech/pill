// A notice is called the same by the app and by the hub: the cases both read
// (`crates/proto/fixtures/notice-titles.json`, `notice_parts` in crates/proto/src/plain_markdown.rs). Its title is its
// first words outside a code block, a heading's underline is never words, and `rest` is every other line's.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { load } from "./ts.mjs";

const cases = JSON.parse(readFileSync(new URL("../../../crates/proto/fixtures/notice-titles.json", import.meta.url), "utf8"));
const M = await load("asks/mobileInbox");

test("a notice's title and the words after it, as the hub reads them", () => {
  assert.ok(cases.length >= 10);
  for (const { what, text, title, rest } of cases) {
    assert.equal(M.noticeSheetParts(text).title || "Notice", title, `${what}: its page and its chip`);
    const row = M.noticePreviewParts(text);
    assert.deepEqual([row.title || "Notice", row.preview], [title, rest], `${what}: its row`);
  }
});
