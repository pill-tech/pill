// The pull request card (NI-W2, `feat:git_forges_pr_card`) in the real app on a real hub, in Chrome: on a hub told to
// leave it out, a pull request deliverable is a plain file wherever it stands (its thread's card, Expanded, a notice, an
// ask that pins it, answered there by the ask's own buttons), with nothing of the card on the screen; on a Stable one,
// as on a Redpill one, the same places draw the card and its actions. test/pr-deliverable-browser.test.mjs holds the
// card itself.
//
//   CHROME=… node --test test/pr-deliverable-gate.test.mjs   (needs pill/target/release/pill-hub and a vite build)

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { seedPrDeliverables } from "../demo/pr-deliverables.mjs";

const J = JSON.stringify;
const skip = !process.env.CHROME && "CHROME is not set";

/** The app on a demo hub told `features` (`PILL_HUB_FEATURES`). */
async function appOn(features, t) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: features });
  try {
    return await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
}

/** What each place draws of the seeded pull requests: `card`, `file`, and the ask's buttons. */
async function walk(app) {
  const w = seedPrDeliverables(app.hub);
  assert.ok(w.ask && w.notice, "an ask and a notice were seeded");
  await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp === true", 30_000);
  const go = (screen) => app.run(`(__pill.go({ project: ${J(w.project)}, screen: ${J(screen)} }), true)`);
  // Either drawn: which one is what the test holds.
  const drawn = async (at) => {
    await app.until(`(() => { const c = document.querySelector(${J(at)}); c?.scrollIntoView({ block: "center" }); return !!c?.querySelector(".fpr, .dlv-fallback"); })()`, 30_000);
    return app.run(`(() => { const c = document.querySelector(${J(at)}); return c.querySelector(".fpr") ? "card" : "file"; })()`);
  };
  const said = {};
  await go({ kind: "thread", id: w.thread });
  const card = `.dlc-list > .dlc[data-deliverable="${w.github.deliverable}"]`;
  said.thread = await drawn(card);
  said.marked = await app.run(`document.querySelector(${J(card)}).dataset.pr === "true"`);
  await go({ kind: "deliverable", id: w.github.deliverable });
  said.expanded = await drawn("section.dlv:not([data-placement=inline])");
  await go({ kind: "needs", notice: w.notice });
  said.notice = await drawn(".main.akn-focus");
  await go({ kind: "needs", ask: w.ask });
  await app.until("!!document.querySelector('.main.akv .fpp-acts .fpr-merge-b, .main.akv .nip-acts .u-btn.pri')", 30_000);
  said.ask = await app.run("document.querySelector('.main.akv .fpp-acts') ? 'card' : 'file'");
  said.pinned = await app.run("document.querySelectorAll('.main.akv .nip-files .nip-file').length");
  return said;
}

const FILE = { thread: "file", marked: false, expanded: "file", notice: "file", ask: "file", pinned: 1 };
const CARD = { thread: "card", marked: true, expanded: "card", notice: "card", ask: "card", pinned: 0 };
for (const [name, features, want] of [
  ["a hub told to leave the card out draws a plain file in every place", "-git_forges_pr_card", FILE],
  ["a hub told to offer nothing draws a plain file in every place", "none", FILE],
  ["a Stable hub draws the card and its actions", "stable", CARD],
  ["a Redpill hub draws the card and its actions", "redpill", CARD],
]) {
  test(name, { skip, timeout: 240_000 }, async (t) => {
    const app = await appOn(features, t);
    try {
      assert.deepEqual(await walk(app), want);
    } finally {
      await app.close();
    }
  });
}
