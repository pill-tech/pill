// An ask's or a notice's pinned files while they are read (`itm_01MAACRJ0CT8YM801VSF6G8CG4`): their place drawn at
// once when the synced row says how many are coming (`pinned_deliverables_count`), nothing for an ask with none, a
// delayed place when nothing is known (an older hub), a pin that lands while the ask is open read at once (`pins_rev`)
// without the files shown swapped back to their place, and a failed read said with Try again. Plus the ledger's
// Measured label on its table's top line, never under the table.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (f) => asEnglish(readFileSync(resolve(SRC, f), "utf8"));
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`\\])\/\/.*$/gm, "$1");

const pins = await load("asks/askPin");

describe("pinsExpected: how many files the synced row says are coming", () => {
  test("a written count is the count, 0 a known none (always written by a hub that keeps it)", () => {
    assert.equal(pins.pinsExpected(3), 3);
    assert.equal(pins.pinsExpected(1), 1);
    assert.equal(pins.pinsExpected("2"), 2);
    assert.equal(pins.pinsExpected(0), 0);
  });
  test("no count at all (a row an older hub wrote): not known", () => {
    assert.equal(pins.pinsExpected(undefined), undefined);
    assert.equal(pins.pinsExpected(null), undefined);
    assert.equal(pins.pinsExpected("x"), undefined);
    assert.equal(pins.pinsExpected(-1), undefined);
  });
});

describe("pinsShown: what the pins' block shows", () => {
  const at = (o) => pins.pinsShown({ files: false, reading: false, failed: false, slow: false, expected: undefined, ...o });

  test("a known count: the files' place from the first frame while they are read", () => {
    assert.equal(at({ reading: true, expected: 1 }), "loading");
    assert.equal(at({ reading: true, expected: 4 }), "loading");
  });

  test("a known 0: nothing at all, whatever the read does (no flash on a slow line, no error)", () => {
    assert.equal(at({ reading: true, expected: 0 }), "none");
    assert.equal(at({ reading: true, slow: true, expected: 0 }), "none");
    assert.equal(at({ failed: true, expected: 0 }), "none");
  });

  test("not known (an older hub): nothing for a fast read, the place once the read is slow (over PINS_SLOW_MS)", () => {
    assert.equal(pins.PINS_SLOW_MS, 200);
    assert.equal(at({ reading: true }), "none");
    assert.equal(at({ reading: true, slow: true }), "loading");
    assert.equal(at({ reading: false, slow: true }), "none", "settled with none: gone");
  });

  test("files read stay while they are read again (a pin landed, the line back) and when that read fails", () => {
    assert.equal(at({ files: true, reading: true, expected: 2 }), "files");
    assert.equal(at({ files: true, reading: true, slow: true }), "files");
    assert.equal(at({ files: true, failed: true, expected: 2 }), "files");
  });

  test("a failed read, count known or not: the error, with Try again; Try again draws the place again", () => {
    assert.equal(at({ failed: true, expected: 2 }), "error");
    assert.equal(at({ failed: true }), "error");
    assert.equal(at({ reading: true, expected: 2 }), "loading");
    assert.equal(at({ reading: true, slow: true }), "loading", "not known: Try again's read is marked slow at once");
  });

  test("the ask's own answer bar stands aside while files are shown or known to come, failed read included", () => {
    assert.equal(pins.pinsHoldAnswers("files", undefined), true);
    assert.equal(pins.pinsHoldAnswers("loading", 2), true);
    assert.equal(pins.pinsHoldAnswers("error", 1), true, "no yes without the files in view");
    assert.equal(pins.pinsHoldAnswers("loading", undefined), false);
    assert.equal(pins.pinsHoldAnswers("error", undefined), false, "not known to be there: the ask is still answered");
    assert.equal(pins.pinsHoldAnswers("none", 0), false);
  });

  test("the words: a count, one file or several; Notice Focus's delivered file", () => {
    assert.deepEqual(pins.askPinsWords(1), { loading: "Loading pinned file", failed: "Pinned file unavailable" });
    assert.deepEqual(pins.askPinsWords(3), { loading: "Loading 3 pinned files", failed: "Pinned files unavailable" });
    assert.deepEqual(pins.askPinsWords(undefined), { loading: "Loading pinned files", failed: "Pinned files unavailable" });
    assert.deepEqual(pins.NOTICE_PIN_WORDS, { loading: "Loading delivered file", failed: "Delivered file unavailable" });
    assert.equal(pins.noticePinsWords(undefined), pins.NOTICE_PIN_WORDS);
    assert.equal(pins.noticePinsWords(1), pins.NOTICE_PIN_WORDS);
    assert.deepEqual(pins.noticePinsWords(3), { loading: "Loading 3 delivered files", failed: "Delivered files unavailable" });
  });

  test("samePin: any field the block draws changed is a new pin; none changed is the same", () => {
    const p = { deliverable: "del_1", name: "a.xlsx", revision: "rev_2", is_stale: false, head_revision: "rev_2", compare_from: "rev_1", pinned_state: "committed", title: "Q3", summary: "s" };
    assert.equal(pins.samePin(p, { ...p }), true);
    for (const [k, v] of [["compare_from", "rev_0"], ["pinned_state", "proposed"], ["title", "Q4"], ["summary", "t"], ["revision", "rev_3"], ["head_revision", "rev_3"], ["is_stale", true], ["name", "b.xlsx"]]) {
      assert.equal(pins.samePin(p, { ...p, [k]: v }), false, k);
    }
  });
});

describe("AskPin: its place, its live refresh, its error", () => {
  const a = code(read("asks/AskPin.tsx"));

  test("read again on the ask, the line, a save, a pin landed (pins_rev, the count) and Try again", () => {
    // The count and `pins_rev`; on a row with no count (an older hub's), the ask's own revision, never read by the effect.
    assert.match(a, /const pinsKey = createMemo\(\(\) => pinsKeyOf\(props\.pinnedCount, props\.pinsRev, props\.askRev\)\);/);
    assert.match(read("asks/askWarm.ts"), /pinsKeyOf = [^\n]*count === undefined \? `row\|\$\{askRev \?\? ""\}` : `\$\{pinsRev \?\? 0\}\|\$\{count\}`/);
    assert.match(a, /createEffect\(\s*\(\) => \[props\.ask, link\(\), again\(\), pinsKey\(\), retried\(\)\] as const,/);
  });

  test("the files shown are never cleared by a read again: only another ask's are", () => {
    const at = a.indexOf("const asked = ++pinsAsked;");
    const block = a.slice(at, a.indexOf("const shown = createMemo", at));
    assert.equal((block.match(/setPins\(\[\]\)/g) ?? []).length, 1);
    assert.match(block, /if \(readFor !== null && readFor !== ask\) \{\s*readFor = null;\s*setPins\(\[\]\);\s*\}/);
    // A failed read is an error only while none were read for this ask.
    assert.match(block, /if \(readFor !== ask\) setFailed\(true\);/);
    // The slow mark is timed and dropped with its read.
    assert.match(block, /setTimeout\(\(\) => asked === pinsAsked && setSlow\(true\), PINS_SLOW_MS\)/);
    assert.match(block, /return \(\) => clearTimeout\(timer\);/);
  });

  test("the block's state is pinsShown's, from the row's count", () => {
    assert.match(a, /const shown = createMemo\(\(\) => pinsShown\(\{ files: pins\(\)\.length > 0, reading: reading\(\), failed: failed\(\), slow: slow\(\), expected: props\.pinnedCount \}\)\);/);
    assert.match(a, /<Show when=\{shown\(\) === "loading"\}>\s*<PinsWait label=\{askPinsWords\(props\.pinnedCount\)\.loading\} focus=\{retrying\(\)\} \/>/);
    assert.match(a, /<Show when=\{shown\(\) === "error"\}>\s*<PinsFailed label=\{askPinsWords\(props\.pinnedCount\)\.failed\} onRetry=\{retry\} \/>/);
    // Try again: its read's place at once, and focused.
    assert.match(a, /const retry = \(\) => \{\s*setRetrying\(true\);\s*setRetried\(\(n\) => n \+ 1\);\s*\};/);
    assert.match(a, /setSlow\(untrack\(retrying\)\);/);
  });

  test("the ask's own answer bar stands aside from the first frame when files are known to come, a failed read too", () => {
    assert.match(a, /\(\) => pinsHoldAnswers\(shown\(\), props\.pinnedCount\),\s*\(any\) => \{\s*props\.onPinned\?\.\(any\);/);
    // Never told imperatively from a read any more: one source of truth.
    assert.equal((a.match(/props\.onPinned\?\.\(/g) ?? []).length, 1);
  });

  test("a check before a yes that is the newest read settles the block's read too", () => {
    assert.match(a, /if \(asked === pinsAsked\) \{\s*takePins\(fresh\);\s*setReading\(false\);\s*\}/);
  });

  test("the ask's screen hands it the live row's count and pins_rev through memos, never a held-back copy's", () => {
    const v = code(read("asks/AskView.tsx"));
    assert.match(v, /const pinnedCount = createMemo\(\(\) => pinsExpected\(live\(\)\?\.pinned_deliverables_count\)\);/);
    assert.match(v, /const pinsRev = createMemo\(\(\) => Number\(live\(\)\?\.pins_rev \?\? 0\) \|\| undefined\);/);
    assert.match(v, /pinnedCount=\{pinnedCount\(\)\}\s*pinsRev=\{pinsRev\(\)\}/);
  });

  test("the pins as read are kept while no field the block draws changed (samePin)", () => {
    assert.match(a, /was\.every\(\(p, i\) => samePin\(p, all\[i\]!\)\)/);
  });
});

describe("Notice Focus: the same place, refresh and error", () => {
  const n = code(read("asks/NoticeView.tsx"));

  test("its pins are read again when pins_rev moves, and Try again", () => {
    assert.match(n, /const pinsKey = createMemo\(\(\) => `\$\{pinsRev\(\)\}\|\$\{pinsCount\(\) \?\? ""\}`\);/);
    assert.match(n, /const pins = usePins\(\(\) => props\.id, false, again, \(\) => held\(\)\?\.rev, pinsKey\);/);
    assert.match(n, /\(\) => \[notice\(\), link\(\), again\(\), rev\(\), changed\(\), pinsKey\(\), retried\(\)\] as const,/);
    assert.match(n, /a\.every\(\(p, i\) => samePin\(p, b\[i\]!\)\)/);
    assert.match(n, /setPins\(\(was\) => \(was && samePins\(was, all\) \? was : all\)\);/);
  });

  test("a count already synced draws the place on frame 0: the read is under way from the start", () => {
    assert.match(n, /const \[reading, setReading\] = createSignal\(true, \{ ownedWrite: true \}\);/);
    assert.match(code(read("asks/AskPin.tsx")), /const \[reading, setReading\] = createSignal\(true, \{ ownedWrite: true \}\);/);
  });

  test("files shown stay when a read again fails; none yet: the read failed", () => {
    assert.match(n, /if \(\(untrack\(pins\)\?\.length \?\? 0\) > 0\) return;\s*setPins\(NO_PINS\);\s*setFailed\(true\);/);
  });

  test("the page is drawn once the notice is read; the file's block says when the file is still read", () => {
    assert.match(n, /<Show\s+when=\{notice\(\) !== undefined\}\s+fallback=/);
    assert.doesNotMatch(n, /notice\(\) !== undefined && pins\(\) !== undefined/);
    assert.match(n, /const pinState = \(\) => pinsShown\(\{ files: \(pins\(\)\?\.length \?\? 0\) > 0, reading: pins\.reading\(\), failed: pins\.failed\(\), slow: pins\.slow\(\), expected: pinsCount\(\) \}\);/);
    assert.match(n, /<Show when=\{pinState\(\) === "loading"\}>\s*<PinsWait label=\{noticePinsWords\(pinsCount\(\)\)\.loading\} focus=\{pins\.retrying\(\)\} \/>/);
    assert.match(n, /<Show when=\{pinState\(\) === "error"\}>\s*<PinsFailed label=\{noticePinsWords\(pinsCount\(\)\)\.failed\} onRetry=\{pins\.retry\} \/>/);
  });

  test("Start thread waits for the file: never pressable while it is read or its read failed", () => {
    assert.match(n, /const pinPending = \(\) => !pins\(\)\?\.length && pinsCount\(\) !== 0 && \(pins\(\) === undefined \|\| pins\.reading\(\) \|\| pins\.failed\(\)\);/);
    assert.match(n, /disabled=\{starting\(\) \|\| pinPending\(\)\} onClick=\{startThread\}/);
  });

  test("the Inbox's cards still read their pins in one read", () => {
    assert.match(n, /usePins\(\(\) => props\.notice, true, undefined, \(\) => row\(\)\?\.rev\)/);
  });
});

describe("the place and the error themselves", () => {
  const w = code(read("asks/PinsWait.tsx"));
  const css = read("asks/ask-view.css");

  test("the place is a polite status, its bars hidden from reading; the error an alert with Try again", () => {
    assert.match(w, /<section class="akpin akpin-loading" role="status" aria-live="polite" aria-busy="true">\s*<div\s+class="akp-wait"\s+tabindex=\{-1\}/);
    assert.match(w, /const take = \(\) => el\.isConnected && \(el\.focus\(\{ preventScroll: true \}\), true\);/);
    assert.match(w, /if \(props\.focus\) queueMicrotask\(\(\) => take\(\) \|\| requestAnimationFrame\(\(\) => void take\(\)\)\);/);
    assert.equal((w.match(/<span class="akp-bar" aria-hidden="true" \/>/g) ?? []).length, 3);
    assert.match(w, /<section class="akpin akpin-error" role="alert">/);
    assert.match(w, /<button type="button" class="btn" onClick=\{\(\) => props\.onRetry\(\)\}>\s*Try again\s*<\/button>/);
  });

  test("one compact frame (140 to 180px), never a file's full height per file; the error as tall as it says, never clipped", () => {
    assert.match(css, /\.akp-wait\{min-height:140px;max-height:180px;overflow:hidden\}/);
    assert.match(css, /\.akp-fail\{min-height:0\}/);
    assert.doesNotMatch(css, /\.akp-wait,\.akp-fail\{[^}]*min-height/);
    assert.doesNotMatch(css, /\.akp-fail\{[^}]*(max-height|overflow:hidden)/);
    assert.doesNotMatch(css, /\.akp-wait,\.akp-fail\{[^}]*(max-height|overflow)/);
    assert.doesNotMatch(css, /\.akp-wait[^{]*\{[^}]*clamp\(360px/);
  });

  test("Notice Focus: an action held back reads as held back", () => {
    assert.match(css, /\.akn-actions \.btn:disabled\{opacity:var\(--u-dim\);cursor:default\}/);
  });

  test("it moves only for those who allow motion; Try again is a finger's size on a coarse pointer", () => {
    assert.match(css, /@media \(prefers-reduced-motion:no-preference\)\{\s*\.akp-wait \.akp-dot,\.akp-wait \.akp-bar\{animation:akp-pulse/);
    assert.doesNotMatch(css.replace(/@media \(prefers-reduced-motion:no-preference\)\{[\s\S]*?\n\}/, ""), /animation:akp-pulse/);
    assert.match(css, /@media \(pointer:coarse\)\{\s*:is\(\.akn-actions,\.akp-answers,\.akp-fail\) \.btn\{min-height:44px;min-width:44px\}/);
  });
});

describe("the ledger's Measured label", () => {
  const css = read("design/asks-focus.css");

  test("the label stands over the table at every width, as every label of the story over its words", () => {
    assert.match(css, /\.bd \.akl>\.akl-r\{display:grid;grid-template-columns:minmax\(0,1fr\);row-gap:4px;min-width:0\}/);
    assert.doesNotMatch(css, /--lab|akl-fgk/, "no label column, so no offset of its own");
    assert.match(read("asks/Ledger.tsx"), /<dt>Measured<\/dt>/);
  });
});
