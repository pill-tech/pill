// UI/UX Audit Wave B (#32919), the Inbox, Home, onboarding preview, routine and New project items:
// UX-05 the Inbox's heading carries no count, and the sidebar's Inbox count is the Inbox's own open items, hidden at 0;
// UX-06 the Inbox's groups and Home's Getting started lie flat (no legacy `.sec` panel);
// UX-27 a phone's Home with no thread yet shows a compact Getting started under Home's list;
// UX-33 the onboarding preview's Home sidebar lists only rows the real Home has (no Memory);
// UX-34 "Clear … context at" never leaves "at" alone on a line, and Automatic says its ceiling in one short line;
// UX-41 the New project form keeps 16-24px under the roles' floor, clear of the sheet foot's hairline.
// Pure parts loaded from their sources; what screens say read from the source text.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const source = (rel) => readFileSync(resolve(here, "../src", rel), "utf8");

test("UX-05: the Inbox's heading is its title alone, never a count, empty or not", () => {
  const needs = source("asks/NeedsYou.tsx");
  const h1 = needs.match(/<h1 class="tt" tabindex="-1">([\s\S]*?)<\/h1>/);
  assert.ok(h1, "the Inbox's heading");
  assert.equal(h1[1].trim(), "Inbox");
  assert.doesNotMatch(needs, /Inbox<span class="np num">/);
  assert.doesNotMatch(needs, /const count = \(\) =>/, "no count left to draw");
});

test("UX-05: the sidebar's Inbox count is what the Inbox lists, and hidden at 0", async () => {
  const I = await load("shell/inbox");
  const threads = new Map([
    ["t1", { id: "t1" }],
    ["t2", { id: "t2", origin: { kind: "channel" } }],
  ]);
  const asks = [
    { id: "a1", thread: "t1" },
    { id: "a2", thread: "t1" },
    { id: "a3", thread: "t2" }, // a channel's: settled there, never listed or counted
  ];
  const projectOf = (a) => (a.id === "a2" ? "p1" : "");
  const requests = [{ id: "r1", state: "open", place: { kind: "project", project: "p1" } }, { id: "r2", state: "answered" }];
  const c = I.inboxCounts(asks, threads, projectOf, requests);
  assert.equal(c.total, 3, "two asks and the one open access request");
  assert.equal(I.inboxCountAt(c, null), 3, "Home counts everything");
  assert.equal(I.inboxCountAt(c, "p1"), 2);
  assert.equal(I.inboxCountAt(c, "p2"), 0);
  assert.equal(I.inboxCountAt(I.inboxCounts([], new Map(), () => ""), null), 0);
  // The row hides a 0: `some` turns it to null, and the row draws no count for null.
  const side = source("shell/Sidebar.tsx");
  assert.match(side, /const some = \(n: number\) => \(n > 0 \? n : null\);/);
  assert.match(side, /<SideRow name="Inbox" icon="h-inbox" count=\{some\(needs\(\)\)\}/);
});

test("UX-06: the Inbox's groups lie flat: no legacy .sec panel; snoozed and settled under a hairline", () => {
  const needs = source("asks/NeedsYou.tsx");
  assert.doesNotMatch(needs, /class="sec ng/);
  assert.match(needs, /<div class="ng">/);
  assert.match(needs, /<div class="ng nya">/);
  const focus = source("design/asks-focus.css");
  assert.doesNotMatch(focus, /\.akn \.sec\.ng/, "no rule left for the old card");
  // The hairline over Snoozed and Settled, after the open groups or "Nothing in your Inbox", 20 of room each side.
  assert.match(focus, /\.bd \.akn \.akn-l>:is\(\.ng,\.nil\)\+\.ng\{border-top:1px solid var\(--u-rule\);padding-top:20px\}/);
});

test("UX-06: Home's Getting started lies flat, its rows' words on the heading's edge", () => {
  const gs = source("home/GettingStarted.tsx");
  assert.doesNotMatch(gs, /class="sec gs"/);
  assert.match(gs, /<section class=\{props\.compact \? "gs gs-phn" : "gs"\}/);
  assert.doesNotMatch(gs, /style=\{\{ "margin-left": "auto" \}\}/, "the heading row spaces its link itself");
  const css = source("design/start.css");

  assert.match(css, /\.gsh\{[^}]*justify-content:space-between/);
  // A done step's name and value 12 apart on every frame, over screens.css's drawer `.dn` (2px gap) on the phone.
  // One label column for every done step (subgrid), 12 to the value, over board9c's scoped drawer `.dn` on the phone.
  assert.match(css, /\.gs \.gs-steps\{grid-template-columns:minmax\(64px,max-content\) minmax\(0,1fr\);gap:2px 12px;margin-inline:-8px\}/);
  assert.match(css, /\.gs \.gs-steps>li\{display:grid;grid-column:1\/-1;grid-template-columns:subgrid\}/);
  assert.match(css, /\.bd \.gs \.gs-steps \.gr\.dn\{grid-template-columns:subgrid;column-gap:12px;row-gap:0;align-content:center;padding:0 8px;overflow:visible\}/);
  // The zero focus-outline rule (no-focus-outline.css): no outline of the wave's own.
  assert.doesNotMatch(css, /button\.gr:focus-visible\{outline/);
});

test("UX-27: a phone's Home with no thread yet shows Getting started under Home's list", () => {
  const app = source("App.tsx");
  assert.match(app, /<Column visible=\{sideShown\} \/>[\s\S]{0,200}<Show when=\{phone\(\) && side\(\) && shown\(\)\.kind === "none" && !shownProject\(\)\}>\s*<GettingStarted compact \/>/);
  const gs = source("home/GettingStarted.tsx");
  // The same guard as the desktop's: never before the first sync says there is no thread.
  assert.match(gs, /useSteady\(\(\) => syncSettled\(\) && anyThread\(\)\?\.length === 0\)/);
  const css = source("design/start.css");
  // The phone's frame is a flex column: the steps stretch to its whole width (never shrunk to their words).
  assert.match(css, /\.bd \.app\.r27\.phn>\.gs-phn\{box-sizing:border-box;flex:0 1 auto;min-height:0;align-self:stretch;/);
  assert.doesNotMatch(css, /grid-area:gs/, "no grid row the flex frame would ignore");
  assert.match(css, /\.gs-phn \.gsh\{min-height:44px\}/, "a finger's height");
  assert.match(css, /\.bd \.app\.r27\.phn>\.gs-phn\{box-sizing:border-box;flex:0 1 auto;min-height:0;align-self:stretch;max-height:calc\(100% - 12px\);/, "its 12 top margin inside the frame");
});

test("UX-33: the onboarding preview's Home sidebar lists only what the real Home lists", () => {
  const mini = source("onboarding/MiniPreview.tsx");
  const home = mini.slice(mini.indexOf("function SbHome("), mini.indexOf("const Head ="));
  const rows = [...home.matchAll(/<MRow label="([^"]+)"/g)].map((m) => m[1]);
  assert.deepEqual(rows, ["Inbox", "Assistant", "Routines", "Files", "Usage"]);
  assert.doesNotMatch(mini, /<SbHome[^>]*\bmemory\b/);
});

test("UX-34: \"at\" is held to its word, and Automatic says its ceiling in one short line", async () => {
  const T = await load("runs/target");
  for (const p of [false, true]) {
    assert.match(T.rotateLabel(p), /context\u00a0at$/);
    assert.doesNotMatch(T.rotateLabel(p), / at$/);
    assert.equal(T.rotateHint(p).split(/\.\s/).length <= 2, true, "no narrative");
  }
  const words = source("runs/words.ts");
  assert.doesNotMatch(words, /Past this, the next run clears context in place/);
  assert.match(words, /"Automatic", `Up to \$\{put\(CONTEXT_DEFAULT\)\} tokens, or the model's limit if lower`/);
});

test("UX-41: the New project form keeps 16-24px under the roles' floor", () => {
  const css = source("design/new-project.css");
  const desk = css.match(/\n\.np-form \{([^}]*)\}/);
  assert.ok(desk);
  const px = Number(desk[1].match(/padding-bottom: (\d+)px/)?.[1]);
  assert.ok(px >= 16 && px <= 24, `desktop ${px}px`);
  const phone = css.slice(css.indexOf('html[data-u-at="phone"] {', css.indexOf("The phone ─")));
  const ph = Number(phone.match(/\.np-form \{[^}]*padding-bottom: (\d+)px/)?.[1]);
  assert.ok(ph >= 16 && ph <= 24, `phone ${ph}px`);
});
