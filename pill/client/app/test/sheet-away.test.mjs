// A sheet gives way to what one of its rows opens (kit/sheetAway.ts): a file over the screen, a file beside the thread and a
// long paste each wait until it has let go of the page, and open at once where no sheet is up. The app itself is
// `composer-short-room-browser.test.mjs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { flush } from "solid-js";
import { loadMany } from "./ts.mjs";

const [S, O, B, P] = await loadMany(["kit/sheetAway", "deliverables/overlayStore", "thread/besideStore", "thread/sentPasteView"]);
const settle = async () => {
  for (let i = 0; i < 16; i++) await Promise.resolve();
  flush();
};
/** A sheet that is up, and lets go of the page when the test says. */
function sheet() {
  const s = { left: 0 };
  s.takeBack = S.givesWay(() => (s.left++, new Promise((r) => (s.gone = r))));
  return s;
}
const page = (id) => ({ target: { kind: "page", page: id } });

test("each opener has the sheet close first, and opens once it is gone", async () => {
  const thread = "thr_1";
  for (const [what, open, shown] of [
    ["a file over the screen", () => O.openDeliverableOverlay(page("pag_1")), () => O.overlayOpen()],
    ["a file beside the thread", () => B.openBeside(thread, page("pag_1")), () => B.besideOf(thread) !== null],
    ["a long paste", () => P.openSentPaste({ id: "sp_a", text: "words" }), () => P.sentPasteOpen() !== null],
  ]) {
    const s = sheet();
    void open();
    await settle();
    assert.deepEqual([s.left, shown()], [1, false], `${what} waits`);
    s.gone();
    await settle();
    assert.equal(shown(), true, `${what} opens`);
    assert.equal(S.sheetAway(), null, "nothing left in the way");
  }
  O.closeDeliverableOverlay();
  P.closeSentPaste();
});

test("with no sheet up, or one closed by itself, nothing waits", async () => {
  assert.equal(S.sheetAway(), null);
  sheet().takeBack();
  assert.equal(S.sheetAway(), null);
  assert.ok(O.openDeliverableOverlay(page("pag_2")), "opened at once");
  O.closeDeliverableOverlay();
});

test("two pressed while it closes: it closes once and both wait for it; an older sheet's going never takes back a newer one's", async () => {
  const s = sheet();
  const [a, b] = [S.sheetAway(), S.sheetAway()];
  assert.equal(a, b);
  assert.equal(s.left, 1);
  s.gone();
  await a;
  const older = sheet(), newer = sheet();
  older.takeBack();
  const away = S.sheetAway();
  assert.deepEqual([older.left, newer.left], [0, 1]);
  newer.gone();
  await away;
});
