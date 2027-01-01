// The In-app channel's client (waves/active #27865): the chat's address (`#/in-app`, `#/assistant/in-app` read as it)
// and the dock stepping aside for it; the conversation laid out as a messages app lays it out (runs of one side with
// tight corners and a tail on the last, stamps over a quiet gap, tapbacks read from names or emoji, Delivered then
// Read under the member's last message, an optimistic send never shown twice); Open on, kept on the device and
// falling back to Home; a new thread's draft moved whole when the place it starts in is switched; Home's entry for the
// chat, one card right under Home's title with nothing at its end but a count and a chevron. Pure modules are run; the wiring is read as source.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"));

/** `route.ts` with what it reads of the page stood in for. */
async function loadRoute() {
  const g = globalThis;
  const keep = { location: g.location, window: g.window, history: g.history };
  g.location = { hash: "" };
  g.history = { state: null, replaceState() {}, pushState() {}, back() {}, go() {} };
  g.window = { matchMedia: () => ({ matches: false, addEventListener() {} }), addEventListener() {} };
  try {
    return await load("route", { "./sync": "const the = () => ({ view() {} }); const warm = () => {};" });
  } finally {
    Object.assign(g, keep);
  }
}

// ------------------------------------------------------------------ the address and the dock

test("#/in-app opens the chat at Home; #/assistant/in-app and a project's are read as it; it writes back as #/in-app", async () => {
  const { parseHash, hashOf } = await loadRoute();
  const place = { project: null, screen: { kind: "in-app" } };
  assert.deepEqual(parseHash("#/in-app"), place);
  assert.deepEqual(parseHash("#/assistant/in-app"), place, "the alias");
  assert.deepEqual(parseHash("#/p/prj_a/in-app"), place, "never a project's");
  assert.equal(hashOf(place), "#/in-app");
  assert.deepEqual(parseHash(hashOf(place)), place, "round trip");
  assert.deepEqual(parseHash("#/assistant/lines"), { project: null, screen: { kind: "assistant", tab: "lines" } }, "its neighbours as they were");
});

test("the phone's dock steps aside on the In-app chat (its own composer at the foot), and the chat is no root", async () => {
  const { dockShown, isRoot, dockTab } = await load("shell/dock");
  const inApp = { project: null, screen: { kind: "in-app" } };
  assert.equal(dockShown(inApp), false);
  assert.equal(isRoot(inApp), false, "it has Back");
  assert.equal(dockTab(inApp), "home");
  assert.equal(dockShown({ project: null, screen: { kind: "none" } }), true, "Home keeps it");
});

// ------------------------------------------------------------------ the conversation

const T0 = new Date(2026, 11, 18, 9, 41).getTime();
const MIN = 60_000;
const msg = (id, side, at, extra = {}) => ({ message_id: id, side, text: `${side} ${id}`, attachments: [], at, ...extra });

test("runs: one side's messages close together stack (first, mid, last), the tail on the last; a reply starts its own", async () => {
  const { layout } = await load("chat/inApp", { "../times": "const hm = (at) => { const d = new Date(at); return String(d.getHours()).padStart(2, '0') + ':' + String(d.getMinutes()).padStart(2, '0'); };" });
  const feed = {
    messages: [msg("a", "out", T0), msg("b", "out", T0 + 10_000), msg("c", "out", T0 + 20_000), msg("d", "in", T0 + MIN), msg("e", "in", T0 + MIN + 5_000, { reply_to: "a" })],
    reactions: {},
    typing: false,
  };
  const lines = layout(feed, T0 + 2 * MIN);
  const shape = lines.map((l) => (l.kind === "run" ? `${l.side}:${l.bubbles.map((b) => `${b.message.message_id}/${b.place}${b.tail ? "*" : ""}`).join(",")}` : l.kind));
  assert.deepEqual(shape, ["stamp", "out:a/first,b/mid,c/last*", "in:d/solo*", "in:e/solo*"]);
  const reply = lines.at(-1).bubbles[0];
  assert.deepEqual(reply.quote, { id: "a", text: "out a" }, "the quote reads what it answers");
});

test("stamps: the first message, a gap of 15 minutes, and a new day each put one over the next message", async () => {
  const { layout, stampWord, dayWord } = await load("chat/inApp", { "../times": "const hm = (at) => { const d = new Date(at); return String(d.getHours()).padStart(2, '0') + ':' + String(d.getMinutes()).padStart(2, '0'); };" });
  const feed = { messages: [msg("a", "out", T0), msg("b", "in", T0 + 14 * MIN), msg("c", "in", T0 + 30 * MIN)], reactions: {}, typing: false };
  const stamps = layout(feed, T0).filter((l) => l.kind === "stamp").map((l) => l.text);
  assert.deepEqual(stamps, ["Today 09:41", "Today 10:11"]);
  assert.equal(stampWord(T0 - 86_400_000, T0), "Yesterday 09:41");
  assert.equal(dayWord(T0 - 3 * 86_400_000, T0), ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"][new Date(T0 - 3 * 86_400_000).getDay()]);
  assert.equal(dayWord(new Date(2026, 9, 2).getTime(), T0), "2 Oct");
  assert.equal(dayWord(new Date(2025, 9, 2).getTime(), T0), "2 Oct 2025");
});

test("tapbacks: named or kept as emoji, each read as its tapback; the member's own marked; one no tapback means is left out", async () => {
  const { badgesOf, tapbackOf, mineOn, layout } = await load("chat/inApp", { "../times": "const hm = () => '';" });
  assert.equal(tapbackOf("love"), "love");
  assert.equal(tapbackOf("\u2764\ufe0f"), "love");
  assert.equal(tapbackOf("\ud83d\udc4d"), "like");
  assert.equal(tapbackOf("\ud83d\ude02"), "laugh");
  assert.equal(tapbackOf("\u203c\ufe0f"), "emphasize");
  assert.equal(tapbackOf("?"), "question");
  assert.equal(tapbackOf("\ud83c\udf55"), null);
  const reactions = [
    { emoji: "like", by: "assistant", at: 1 },
    { emoji: "\u2764\ufe0f", by: "member", at: 3 },
    { emoji: "\ud83c\udf55", by: "assistant", at: 4 },
  ];
  assert.deepEqual(badgesOf(reactions), [
    { tapback: "love", mine: true, count: 1 },
    { tapback: "like", mine: false, count: 1 },
  ]);
  assert.equal(mineOn(reactions), "love");
  const lines = layout({ messages: [msg("a", "in", T0)], reactions: { a: reactions }, typing: false }, T0);
  assert.equal(lines[1].bubbles[0].badges.length, 2, "the bubble carries them (room is made above it)");
});

test("Delivered, then Read at the time the assistant took it: only under the member's last message, never while it is on its way", async () => {
  const { layout, cueOf } = await load("chat/inApp", { "../times": "const hm = (at) => { const d = new Date(at); return String(d.getHours()).padStart(2, '0') + ':' + String(d.getMinutes()).padStart(2, '0'); };" });
  const read = T0 + 2 * MIN;
  const feed = { messages: [msg("a", "out", T0, { read_at: read }), msg("b", "in", T0 + MIN), msg("c", "out", T0 + 3 * MIN)], reactions: {}, typing: true };
  const runs = layout(feed, T0).filter((l) => l.kind === "run");
  assert.deepEqual(
    runs.map((r) => r.cue),
    [null, null, "Delivered"],
  );
  assert.equal(cueOf(msg("x", "out", T0, { read_at: read })), "Read 09:43");
  assert.equal(cueOf(msg("x", "out", T0, { pending: true })), null);
  assert.equal(cueOf(msg("x", "out", T0, { failed: "Refused" })), null);
  assert.equal(cueOf(msg("x", "in", T0)), null);
  assert.equal(layout(feed, T0).at(-1).kind, "typing", "the three dots at the foot while the assistant writes");
  assert.equal(layout(feed, T0, { typing: false }).at(-1).kind, "run", "and none when typing indicators are off");
});

test("a send is drawn at once and never twice: the hub's copy (by client id or message id) takes the echo's place", async () => {
  const { withPending, unreadOf, readFeed } = await load("chat/inApp", { "../times": "const hm = () => '';" });
  const hub = { rev: 1, channel: "In-app", thread: "thr_1", messages: [msg("m1", "out", T0, { client_msg_id: "c1" })], reactions: {}, typing: false };
  const echoes = [msg("pending-c1", "out", T0, { client_msg_id: "c1", pending: true }), msg("pending-c2", "out", T0 + 1, { client_msg_id: "c2", pending: true })];
  assert.deepEqual(
    withPending(hub, echoes).messages.map((m) => m.message_id),
    ["m1", "pending-c2"],
  );
  assert.equal(withPending(hub, []), hub);
  assert.equal(unreadOf([msg("a", "in", 5), msg("b", "in", 10), msg("c", "out", 20), msg("d", "in", 30, { unsent: true })], 5), 1);
  const got = readFeed({ rev: 3, messages: [{ message_id: "z", side: "out", text: "hi", at: 2, attachments: [{ id: "att_1", name: "p.png", media_type: "image/png" }] }, { side: "in" }, { message_id: "y", side: "in", text: "first", at: 1 }], reactions: { z: [{ emoji: "love", by: "member", at: 3 }, { by: "x" }] } });
  assert.deepEqual(
    got.messages.map((m) => m.message_id),
    ["y", "z"],
    "oldest first, a message with no id dropped",
  );
  assert.equal(got.messages[1].attachments[0].image, true, "a picture known by its type");
  const image = (f) => readFeed({ messages: [{ message_id: "z", side: "out", text: "", at: 2, attachments: [{ id: "att_1", name: "f", ...f }] }] }).messages[0].attachments[0].image;
  for (const media_type of ["image/vnd.dxf", "image/x-dwg", "image/dwg"]) assert.deepEqual([image({ media_type }), image({ media_type, image: true })], [false, false], `a drawing is a file, whatever the hub says: ${media_type}`);
  assert.deepEqual([image({ media_type: "image/png", image: true }), image({ media_type: "image/png", image: false }), image({ media_type: "", image: true })], [true, false, true], "else as the hub says");
  assert.deepEqual(got.reactions.z, [{ emoji: "love", by: "member", at: 3 }]);
  assert.equal(got.typing, false);
});

// ------------------------------------------------------------------ Open on

test("Open on: kept on the device, read back whole, and where it opens, falling back to Home when what it names is gone", async () => {
  const o = await load("settings/openOn");
  const ws = { projects: [{ id: "prj_a" }, { id: "prj_b", archived: true }], hasInApp: true };
  const home = { project: null, screen: { kind: "none" } };
  assert.deepEqual(o.resolveOpenOn({ kind: "home" }, ws), home);
  assert.deepEqual(o.resolveOpenOn({ kind: "new" }, ws), { project: null, screen: { kind: "new" } });
  assert.deepEqual(o.resolveOpenOn({ kind: "inbox" }, ws), { project: null, screen: { kind: "needs" } });
  assert.deepEqual(o.resolveOpenOn({ kind: "in_app" }, ws), { project: null, screen: { kind: "in-app" } });
  assert.deepEqual(o.resolveOpenOn({ kind: "in_app" }, { ...ws, hasInApp: false }), home, "In-app off: Home");
  assert.deepEqual(o.resolveOpenOn({ kind: "project", projectId: "prj_a" }, ws), { project: "prj_a", screen: { kind: "none" } });
  assert.deepEqual(o.resolveOpenOn({ kind: "project", projectId: "prj_b" }, ws), home, "archived: Home");
  assert.deepEqual(o.resolveOpenOn({ kind: "project", projectId: "prj_gone" }, ws), home, "removed: Home");
  for (const v of [{ kind: "home" }, { kind: "new" }, { kind: "inbox" }, { kind: "in_app" }, { kind: "project", projectId: "prj_a" }]) {
    assert.deepEqual(o.openOnOfValue(o.openOnValue(v)), v, "a menu value round trips");
    assert.deepEqual(o.parseOpenOn(JSON.stringify(v)), v, "a kept choice round trips");
  }
  assert.deepEqual(o.parseOpenOn("{not json"), { kind: "home" });
  assert.deepEqual(o.parseOpenOn(JSON.stringify({ kind: "project" })), { kind: "home" }, "a project with no id is Home");
  assert.deepEqual(o.parseOpenOn(null), { kind: "home" });
  assert.equal(o.waitsForRows({ kind: "project", projectId: "prj_a" }), true);
  assert.equal(o.waitsForRows({ kind: "in_app" }), true);
  assert.equal(o.waitsForRows({ kind: "inbox" }), false);
  for (const h of ["", "#", "#/"]) assert.equal(o.bareAddress(h), true, h);
  assert.equal(o.bareAddress("#/inbox"), false);
  // Kept on the device: written, read back; Home is the default and keeps nothing.
  const kept = new Map();
  globalThis.localStorage = { getItem: (k) => (kept.has(k) ? kept.get(k) : null), setItem: (k, v) => kept.set(k, String(v)), removeItem: (k) => kept.delete(k) };
  try {
    o.keepOpenOn({ kind: "project", projectId: "prj_a" });
    assert.deepEqual(o.readOpenOn(), { kind: "project", projectId: "prj_a" });
    o.keepOpenOn({ kind: "home" });
    assert.equal(kept.has(o.OPEN_ON_KEY), false);
    assert.deepEqual(o.readOpenOn(), { kind: "home" });
  } finally {
    delete globalThis.localStorage;
  }
  const row = source("settings/openOnBoot.ts");
  assert.match(row, /bareAddress\(COLD_HASH\)/, "only a start on no address of its own");
  assert.match(source("settings/Settings.tsx"), /name="Appearance"[^\n]*\n\s*(?:<\/Show>\s*)?<OpenOnRow \/>/, "right below Appearance, under This device");
});

// ------------------------------------------------------------------ the new thread's place

test("transferDraft: a new thread's whole draft follows the place it is switched to, never over a draft waiting there", async () => {
  const kept = new Map();
  globalThis.localStorage = { getItem: (k) => (kept.has(k) ? kept.get(k) : null), setItem: (k, v) => kept.set(k, String(v)), removeItem: (k) => kept.delete(k) };
  try {
    const d = await load("drafts", {
      "./attach/entities": "const entityOf = () => undefined; const resolveIds = async () => {}; const titleNow = () => '';",
      "./attach/userText": "const carriedLabel = () => ''; const gistOf = (w) => ({ words: w, attachments: [] });",
    });
    d.keepDraft("new:home", "Plan the offsite");
    d.keepDictated("new:home", true);
    d.keepCites("new:home", [{ id: "c1", excerpt: "agenda" }]);
    d.keepPart("refs", "new:home", [{ kind: "thread", id: "thr_1", title: "Budget" }]);
    assert.equal(d.transferDraft("new:home", "new:prj_a"), true);
    assert.equal(d.draftOf("new:prj_a"), "Plan the offsite");
    assert.equal(d.dictatedOf("new:prj_a"), true, "spoken stays spoken");
    assert.equal(d.citesOf("new:prj_a").length, 1);
    assert.equal(d.partOf("refs", "new:prj_a").length, 1);
    assert.equal(d.hasDraft("new:home"), false, "nothing left behind");
    assert.equal(d.dictatedOf("new:home"), false);
    // A draft already waiting at the place switched to stays, and so does the one moving.
    d.keepDraft("new:home", "Second idea");
    assert.equal(d.transferDraft("new:home", "new:prj_a"), false);
    assert.equal(d.draftOf("new:prj_a"), "Plan the offsite");
    assert.equal(d.draftOf("new:home"), "Second idea");
    assert.equal(d.transferDraft("new:home", "new:home"), false);
    assert.equal(d.transferDraft("new:prj_empty", "new:prj_b"), false, "nothing to move");
  } finally {
    delete globalThis.localStorage;
  }
});

test("the places a new thread starts in: Home first, then the open projects, narrowed by a search", async () => {
  const { startPlaces } = await load("shell/newTarget");
  const projects = [
    { id: "prj_p", name: "Pill" },
    { id: "prj_c", name: "Orbix" },
    { id: "prj_x", name: "Old", state: "archived" },
  ];
  assert.deepEqual(
    startPlaces(projects, "").map((p) => p.id),
    [null, "prj_p", "prj_c"],
  );
  assert.deepEqual(
    startPlaces(projects, "rb").map((p) => p.name),
    ["Orbix"],
  );
  assert.deepEqual(
    startPlaces(projects, "HOME").map((p) => p.id),
    [null],
  );
  const picker = source("shell/NewTargetPicker.tsx");
  assert.match(picker, /transferDraft\(newDraftKey\(from\), newDraftKey\(to\)\)/, "the draft goes along");
  assert.match(picker, /e\.metaKey \|\| e\.ctrlKey/, "Cmd+J or Ctrl+J");
  assert.match(picker, /title="Start in"/, "the phone's sheet");
  assert.match(source("App.tsx"), /<NewTargetPicker project=\{props\.project\} \/>/, "beside the title");
});

// ------------------------------------------------------------------ Home's row and the drawn marks

test("Home's entry: one card right under Home's title on every frame, the assistant's picture or the bubble in its well, the name, a count only when unread, a chevron", async () => {
  const { inAppRowShown } = await load("shell/columnNav");
  assert.equal(inAppRowShown(false, true), true);
  assert.equal(inAppRowShown(true, true), false, "never in a project");
  assert.equal(inAppRowShown(false, false), false, "nor without In-app on");
  const side = source("shell/Sidebar.tsx");
  assert.doesNotMatch(side, /InAppRow/, "the old row is gone");
  const entry = side.slice(side.indexOf("function InAppEntry"), side.indexOf("export function Column"));
  assert.match(entry, /<div class="ia-wrap">\s*<button type="button" class="ia-card" data-in-app="" aria-current=\{place\(\)\.screen\.kind === "in-app" \? "true" : undefined\}/);
  assert.match(
    entry,
    /<AssistantAvatar\s+size=\{24\}\s+class="ia-aav"\s+fallback=\{\s*<span class="ia-mark" aria-hidden="true">\s*<Ic i="i-bubble" class="ic s" \/>\s*<\/span>\s*\}\s*\/>\s*<span class="ia-name">/,
    "the assistant's picture where one is set, else the bubble in its well; then the name",
  );
  assert.equal(entry.split('class="ia-mark"').length - 1, 1, "the well is the fallback alone, never beside the picture");
  assert.match(entry, /<span class="ia-name">\{name\(\)\}<\/span>/);
  assert.match(entry, /<Show when=\{unread\(\) > 0\}>\s*<span class="np num">/, "only a count, and only when there is one");
  assert.match(entry, /<span class="sr">\{unread\(\) === 1 \? " unread message" : " unread messages"\}<\/span>/);
  assert.match(entry, /<Ic i="i-chev" class="ic s ia-chev" \/>\s*<\/button>/, "the chevron last");
  assert.doesNotMatch(entry, /In-app<|Online|Chat with|\u00b7|class="[^"]*dot/, "no caption, no status, no dot");
  // Rendered once, gated as before, right after Home's title and before the list (desktop's Inbox and the phone's pins).
  assert.equal(side.split("<InAppEntry />").length - 1, 1, "one render");
  const col = side.slice(side.indexOf("export function Column"));
  const head = col.indexOf('<h2 class="pjn">Home</h2>');
  const mine = col.search(/<Show when=\{inAppRow\(\)\}>\s*<InAppEntry \/>/);
  const list = col.indexOf("<Show when={nav().list}>");
  assert.ok(head > 0 && head < mine && mine < list, "under Home, above the list");
  assert.match(col, /const inAppRow = \(\) => inAppRowShown\(!!projectId\(\), inAppOn\(\)\);/);
});

test("Home's entry is drawn in tokens alone, Ink and Paper alike: flat tone steps, no hairline, no shadow, no glow, no orange; the chevron turns right to left", () => {
  const css = source("design/in-app.css");
  const block = css.slice(css.indexOf(".ia-wrap {"), css.indexOf("/* ---- the In-app channel's page"));
  assert.match(block, /\.ia-card \{[^}]*border-radius: var\(--u-r-panel\);\s*background: var\(--u-panel\);/s);
  assert.match(block, /@media \(hover: hover\) \{\s*\.ia-card:hover \{\s*background: color-mix\(in srgb, var\(--u-text\) 5%, var\(--u-panel\)\);/);
  assert.match(block, /\.ia-card:active \{\s*background: color-mix\(in srgb, var\(--u-text\) 8%, var\(--u-panel\)\);/);
  assert.match(block, /\.ia-card\[aria-current="true"\] \{\s*background: color-mix\(in srgb, var\(--u-text\) 9%, var\(--u-panel\)\);\s*\}/);
  assert.doesNotMatch(block, /--u-control|--u-signal|orange|#[0-9a-f]{3,8}\b|gradient|drop-shadow/i, "tokens alone; never --u-control");
  assert.doesNotMatch(block, /box-shadow|--u-rule|border: [^0]/, "the steps alone tell it from the ground, open or not: no hairline, ring or shadow");
  assert.match(block, /\.ia-card > \.ia-chev:is\(\[dir="rtl"\], \[dir="rtl"\] \*\) \{\s*transform: scaleX\(-1\);/);
  assert.doesNotMatch(block, /:dir\(|focus-visible|outline:/, "no :dir() (not matched in this app's tree); no focus outline (no-focus-outline.css)");
  assert.doesNotMatch(css, /\.iarow/, "the old row's styles are gone");
  // The picture takes the well's place at the well's size: 24px at a mouse (AssistantAvatar's own size), 28px under a finger and on the phone.
  assert.match(block, /@media \(pointer: coarse\) \{\s*\.ia-card > \.ia-mark,\s*\.ia-card > \.aav\.ia-aav \{\s*width: 28px;\s*height: 28px;\s*\}/);
  assert.match(block, /\.phn \.ia-card > \.ia-mark,\s*\.phn \.ia-card > \.aav\.ia-aav \{\s*width: 28px;\s*height: 28px;\s*\}/);
  assert.match(block, /\.ia-card > \.aav\.ia-aav > img \{\s*pointer-events: none;\s*\}/, "a right-click or a long press is the card's, never the browser's Save image");
  assert.doesNotMatch(block, /!important/);
  // The frame's measures and the column's rhythm (sidebar-ux.css): the phone's card on the 16px reading column, 48px tall.
  const ux = source("design/sidebar-ux.css");
  assert.match(ux, /\.bd \.app\.r27\.phn>\.col>\.ia-wrap>\.ia-card\{box-sizing:border-box;width:calc\(100% - 32px\);margin-inline:16px;min-height:48px;/);
  assert.match(ux, /\.bd \.app\.r27:not\(\.phn\)>\.col>\.pj:has\(\+\.ia-wrap\)\{margin-bottom:-10px\}/);
  assert.match(ux, /\.bd \.app\.r27:not\(\.phn\)>\.col>\.ia-wrap\{margin-bottom:-8px\}/);
  assert.match(ux, /\.bd \.app\.r27\.phn>\.col>\.pj:has\(\+\.ia-wrap\)\{margin-bottom:-8px\}/);
  assert.match(ux, /\.bd \.app\.r27\.phn>\.col>\.ia-wrap\{margin-bottom:-12px\}/);
  assert.match(ux, /@media \(pointer:coarse\)\{\s*\.bd \.app\.r27:not\(\.phn\)>\.col>\.ia-wrap>\.ia-card\{min-height:44px;/);
  assert.doesNotMatch(ux, /\.bd \.app\.r27:not\(\.phn\)>\.col>\.ia-wrap>\.ia-card\{width:100%/, "a mouse's measures are in-app.css's alone");
  assert.match(block, /\.ia-card \{[^}]*min-height: 36px;\s*margin: 0;\s*padding: 6px 10px 6px 8px;/s);
});

test("the chat draws its tapbacks and marks as vector paths, never emoji characters; the blue is the accessible one", () => {
  const chat = source("chat/InAppChat.tsx");
  assert.doesNotMatch(chat, /[\u{1F300}-\u{1FAFF}\u{2600}-\u{27BF}\u{203C}\u{2753}-\u{2757}]/u, "no emoji in the screen's source");
  const css = source("design/in-app.css");
  assert.match(css, /--iac-blue: #006ee6;/, "Ink");
  assert.match(css, /html\[data-mode="paper"\] \{\s*--iac-blue: #0068db;/, "Paper");
  assert.doesNotMatch(css, /\u00b7/, "no mid-dots");
  // White on the blue: at least 4.8:1 in both modes (WCAG AA).
  const lum = (hex) => {
    const c = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
    return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
  };
  for (const blue of ["#006ee6", "#0068db"]) assert.ok(1.05 / (lum(blue) + 0.05) >= 4.8, `${blue} carries white words`);
});

// ------------------------------------------------------------------ Step 4: when the feed is read again (P1-2)

test("P1-2: a thread's progress (its rev alone) never reads the feed again; the In-app channel's rev, or the turn's state, does", async () => {
  const { refetchOn, feedKey, unreadKey } = await load("chat/inApp", { "../times": "const hm = () => '';" });
  const reads = [];
  // As `useInAppFeed` wires it: each change of the rows it watches is offered; the feed is read only on a new key.
  const offer = refetchOn(feedKey, (channel) => reads.push(`channel.in_app_feed ${channel.name}@${channel.rev}`));
  const channel = (rev) => ({ name: "In-app", rev });
  const thread = (rev, state) => ({ rev, state });
  assert.equal(offer(channel(5), thread(100, "idle")), true, "the first look reads it");
  for (let rev = 101; rev < 140; rev++) assert.equal(offer(channel(5), thread(rev, "running")) && rev === 101, rev === 101, "a turn starting reads once");
  assert.equal(reads.length, 2, `a turn's progress (39 thread revs) read nothing more: ${JSON.stringify(reads)}`);
  assert.equal(offer(channel(6), thread(140, "running")), true, "a send, a delivery or a tapback (the channel's rev) reads it");
  assert.equal(offer(channel(6), thread(141, "running")), false);
  assert.equal(offer(channel(6), thread(142, "idle")), true, "the turn ending (the dots go) reads it");
  assert.equal(reads.length, 4);
  assert.equal(offer(null, thread(150, "idle")), false, "no channel, no read");
  assert.equal(feedKey(channel(1), thread(1, "idle")), feedKey(channel(1), thread(99, "idle")), "the thread's rev is no part of the key");
  // Home's count: the channel's rev and what is seen, never the thread.
  assert.notEqual(unreadKey(channel(1), 10), unreadKey(channel(2), 10));
  assert.notEqual(unreadKey(channel(1), 10), unreadKey(channel(1), 20));
  assert.notEqual(unreadKey(channel(1), null), unreadKey(channel(1), 0));
  const src = source("chat/inAppData.ts");
  assert.match(src, /refetchOn[^(]*\(feedKey,/, "the open chat reads by `feedKey`");
  assert.match(src, /after: mark[^\n]*limit: 100/, "Home's count reads only what came after the member's mark, at most 100");
  assert.doesNotMatch(src.slice(src.indexOf("export function useInAppUnread"), src.indexOf("// ------------------------------------------------------------------ writing")), /useInAppFeed\(/, "never the whole feed for the count");
});

test("P2-5 and M9: no device seeds a mark of its own (the hub's first delivery does); bubbles keep the id this device made", async () => {
  const { layout, readFeed } = await load("chat/inApp", { "../times": "const hm = () => '';" });
  assert.equal(readFeed({ newest_in_at: 1234 }).newest_in_at, 1234);
  assert.equal(readFeed({}).newest_in_at, null);
  const echo = { message_id: "pending-c9", side: "out", text: "hi", attachments: [], at: 5, client_msg_id: "c9", pending: true };
  const kept = { ...echo, message_id: "inapp_1", pending: false };
  const keyOf = (m) => layout({ messages: [m], reactions: {}, typing: false }, 5)[1].bubbles[0].key;
  assert.equal(keyOf(echo), keyOf(kept), "the echo and the hub's copy are one bubble");
  // IM-2: the hub seeds the member's mark itself (just before the first delivery), so no device seeds its own.
  const src = source("chat/inAppData.ts");
  assert.doesNotMatch(src, /seedSeen|keepSeen/);
  // m4: the run and the stamp a send begins keep their keys when the hub's copy takes the echo's place.
  const lines = (m) => layout({ messages: [m], reactions: {}, typing: false }, 5);
  assert.equal(lines(echo)[0].key, lines(kept)[0].key, "the stamp");
  assert.equal(lines(echo)[1].key, lines(kept)[1].key, "the run");
});

test("H-3: a feed read already on its way never takes off a tapback given after it began", () => {
  const src = source("chat/inAppData.ts");
  assert.match(src, /const mine = \{ t: tapback, after: Infinity \};/, "unanswered: kept whatever reads land");
  assert.match(src, /\{ t: tapback, after: begun \}/, "answered: only a read begun after it lets it go");
  assert.match(src, /filter\(\(\[, v\]\) => v\.after >= n\)/);
});

test("P2-3, H-4, M14: the keyboard reaches each message; a file opens; the picker is a combobox with a Projects group", () => {
  const chat = source("chat/InAppChat.tsx");
  assert.match(chat, /<div class="iac-bw" tabindex=\{live\(\) \? 0 : -1\} role="group" aria-label=\{said\(\)\} aria-describedby=\{described\(\)\} onKeyDown=\{onKeys\}>/);
  assert.match(chat, /e\.key !== "Enter" && e\.key !== " "/);
  assert.match(chat, /<button type="button" class="iac-file"/);
  assert.match(chat, /openKeptFile\(props\.thread, props\.file\.id/);
  const css = source("design/in-app.css");
  const acts = css.slice(css.indexOf(".iac-acts {"), css.indexOf("}", css.indexOf(".iac-acts {")));
  assert.match(acts, /visibility: hidden;/);
  assert.doesNotMatch(acts, /display: none/);
  const picker = source("shell/NewTargetPicker.tsx");
  assert.match(picker, /e\.code !== "KeyJ"/);
  assert.match(picker, /role="combobox"/);
  assert.match(picker, /role="group" aria-label="Projects"/);
  assert.doesNotMatch(picker, /role="presentation"/);
  assert.match(picker, /toast\(`Draft kept in \$\{fromName\}`\)/);
  assert.match(css, /\.ntp \{\s*display: grid;\s*grid-template-columns: minmax\(0, 1fr\);/);
});

test("the chat never pans sideways: its log scrolls down only, and a finger's layout has no React and Reply beside a bubble", () => {
  const css = source("design/in-app.css");
  const rule = (from, name) => from.slice(from.indexOf(`${name} {`), from.indexOf("}", from.indexOf(`${name} {`)));
  const log = rule(css, "\n.iac-log");
  assert.match(log, /overflow-x: hidden;/);
  assert.match(log, /overflow-y: auto;/);
  // Kept in the layout for a mouse (the keyboard reaches them), hidden; taken out of it for a finger.
  const acts = rule(css, "\n.iac-acts");
  assert.match(acts, /visibility: hidden;/);
  assert.doesNotMatch(acts, /display: none/);
  const at = css.indexOf("@media (hover: none), (pointer: coarse) {");
  assert.ok(at > css.indexOf("\n.iac-acts {"), "after the base rule, which it overrides");
  const coarse = css.slice(at, css.indexOf("}\n}", at));
  assert.match(coarse, /\n {2}\.iac-acts \{\s*display: none;\s*\}/);
});

test("the pane's rows meet, and the composer is as wide as the pane: a 604px window never puts Send past its edge", () => {
  const css = source("design/in-app.css");
  const rule = (name) => css.slice(css.indexOf(`${name} {`), css.indexOf("}", css.indexOf(`${name} {`)));
  // `.main` spaces its parts 12px apart (board9c.css): with the offline bar's and the search's rows empty, 36px stood
  // under the bar.
  assert.match(rule("\n.bd .app.r27 > .main.iac,\n.bd .app.r27.phn > .main.iac"), /\n {2}gap: 0;/);
  const foot = rule("\n.iac-foot");
  assert.match(foot, /\n {2}grid-template-columns: minmax\(0, 1fr\);/, "never the widest part's own width");
  assert.match(foot, /\n {2}min-width: 0;/);
  assert.match(rule("\n.iac-comp"), /\n {2}min-width: 0;/);
  assert.match(rule("\n.iac-field textarea"), /\n {2}flex: 1;[^}]*\n {2}width: 0;\n {2}min-width: 0;/, "a textarea asks for its 20 columns unless told its width");
});

test("a reply's quote is never wider than its message, and a long draft scrolls with no bar in the composer", () => {
  const css = source("design/in-app.css");
  const rule = (name) => css.slice(css.indexOf(`${name} {`), css.indexOf("}", css.indexOf(`${name} {`)));
  // 320px alone ran a quote under the log's scrollbar (past its start, on the member's side) in a 604px window.
  assert.match(rule("\n.iac-q"), /\n {2}max-width: min\(100%, 320px\);/);
  assert.match(rule("\n.iac-field textarea"), /\n {2}scrollbar-width: none;/);
  assert.match(rule("\n.iac-field textarea::-webkit-scrollbar"), /\n {2}display: none;/);
  assert.doesNotMatch(rule("\n.iac-field textarea"), /\n {2}overflow(-y)?: (hidden|clip)/, "it still scrolls");
});

test("Send's arrow is white on the blue, Ink and Paper: its colour outranks the page's ink on every button", () => {
  const css = source("design/in-app.css");
  const rule = (name) => css.slice(css.indexOf(`${name} {`), css.indexOf("}", css.indexOf(`${name} {`)));
  // `.scr button` is a class and an element: one class alone lost to it, and the arrow was the page's ink in Paper.
  assert.match(source("design/board9c.css"), /\n\.scr button\{[^}]*color:inherit/, "the rule it outranks");
  assert.match(rule("\n.iac-field .iac-send"), /\n {2}color: var\(--iac-on-blue\);/);
  assert.match(css, /--iac-on-blue: #ffffff;/);
  assert.equal(css.match(/--iac-on-blue:/g).length, 1, "one white for both");
  // Its colour is said nowhere else: not by the class alone, nor when there is nothing to send (dimmed instead).
  for (const name of ["\n.iac-send", "\n.iac-send:disabled"]) assert.doesNotMatch(rule(name), /\n {2}color:/, name);
});

test("P2-2: a link to the assistant's own thread opens the In-app chat while In-app is on; anything else as before", async () => {
  const { inAppLinkHash } = await load("chat/inApp", { "../times": "const hm = () => '';" });
  const A = "thr_assistant";
  assert.equal(inAppLinkHash({ kind: "thread", id: A }, A, true), "#/in-app");
  assert.equal(inAppLinkHash({ kind: "discussion", id: A }, A, true), "#/in-app");
  assert.equal(inAppLinkHash({ kind: "thread", id: "thr_other" }, A, true), null, "another thread opens itself");
  assert.equal(inAppLinkHash({ kind: "thread", id: A }, A, false), null, "In-app off or paused: the thread");
  assert.equal(inAppLinkHash({ kind: "thread", id: A }, null, true), null, "no assistant thread known yet");
  assert.equal(inAppLinkHash({ kind: "inbox", id: A }, A, true), null);
  assert.match(source("shell/BridgeRuntime.tsx"), /const hash = inAppHashOf\(t\) \?\? hashFor\(t\);/, "every surface's taps and links go through it");
});

// ------------------------------------------------------------------ residual hardening (itm_01MA7956E5EYX9A5Y73JXFDD1W)

test("m5: a move keeps what a composer holds first (a word still being composed) and the place it left is never written back", async () => {
  const kept = new Map();
  globalThis.localStorage = { getItem: (k) => (kept.has(k) ? kept.get(k) : null), setItem: (k, v) => kept.set(k, String(v)), removeItem: (k) => kept.delete(k) };
  try {
    const d = await load("drafts", {
      "./attach/entities": "const entityOf = () => undefined; const resolveIds = async () => {}; const titleNow = () => '';",
      "./attach/userText": "const carriedLabel = () => ''; const gistOf = (w) => ({ words: w, attachments: [] });",
    });
    // A composer on Home: "Plan the off" kept, "site" still being composed (IME) in its field.
    let field = "Plan the offsite";
    let lastKept = "Plan the off";
    d.keepDraft("new:home", lastKept);
    const shown = "new:home";
    const movesAt = d.draftMoves(shown);
    const flush = () => {
      if (d.draftMoves(shown) !== movesAt || field === lastKept) return;
      d.keepDraft(shown, field);
      lastKept = field;
    };
    const unregister = d.onDraftFlush(flush);
    assert.equal(d.transferDraft("new:home", "new:prj_a"), true);
    assert.equal(d.draftOf("new:prj_a"), "Plan the offsite", "the composition moved with the rest");
    assert.equal(d.hasDraft("new:home"), false);
    assert.equal(d.draftMoves("new:home"), movesAt + 1, "moved away, counted");
    // The composition finishes as the screen goes: its unmount flush keeps nothing at the place the draft left.
    field = "Plan the offsite!";
    flush();
    unregister();
    assert.equal(d.hasDraft("new:home"), false, "never written back to Home");
    assert.equal(d.draftMoves("new:prj_a"), 0, "the place it went is untouched");
    // Let go: a move later calls it no more.
    d.keepDraft("new:home", "Next");
    field = "Next idea";
    lastKept = "Next";
    assert.equal(d.transferDraft("new:home", "new:prj_b"), true);
    assert.equal(d.draftOf("new:prj_b"), "Next");
  } finally {
    delete globalThis.localStorage;
  }
});

test("m5: the composer keeps its field before a move and never writes back to a draft moved from under it", () => {
  const cmp = source("thread/Composer.tsx");
  assert.match(cmp, /onCleanup\(onDraftFlush\(flush\)\);/, "registered while on screen");
  assert.match(cmp, /if \(!field \|\| editing\(\) \|\| draftMoves\(shownKey\) !== movesAt\) return;/, "moved since: nothing written back");
  assert.match(cmp, /shownKey = key;\n\s*movesAt = draftMoves\(key\);/, "read again with each draft given back");
  assert.match(source("drafts.ts"), /flushDrafts\(\);\n\s*const holds/, "kept before the move is decided");
});

test("m3: the tapback bar follows the message in the keyboard's order, takes the focus from the keyboard, and gives it back", () => {
  const chat = source("chat/InAppChat.tsx");
  const bw = chat.indexOf('<div class="iac-bw"');
  const bar = chat.indexOf('<div class="iac-bar" role="toolbar"');
  assert.ok(bw > 0 && bar > bw, "the bar after the message, never before it");
  assert.match(chat, /<div class="iac-bar" role="toolbar" aria-label="Tapback" ref=\{barDrawn\} onKeyDown=\{barKeys\} onFocusIn=\{barFocus\}>/);
  assert.match(chat, /if \(finePointer\(\) && reactions\(\)\) openBar\(x\(\)\.message_id, true\);/, "Enter on a message opens it from the keyboard");
  assert.match(chat, /onClick=\{\(e\) => openBar\(x\(\)\.message_id, e\.detail === 0\)\}/, "React pressed from the keyboard too");
  assert.match(chat, /focusEl\(el\.querySelector<HTMLButtonElement>\('\.iac-opt\[tabindex="0"\]'\), true, true\)/, "the focus goes to the bar's one tab stop, as the keyboard's, scrolled to (#41843 R-2)");
  // m-2: one tab stop (APG toolbar): the tapback in force, else the first, holds tabindex 0; the arrows move it.
  assert.match(chat, /tabindex=\{TAPBACKS\.indexOf\(t\) === roving\(\) \? 0 : -1\}/);
  assert.match(chat, /const start = \(\) => Math\.max\(0, TAPBACKS\.indexOf\(mine\(\) as Tapback\)\);/);
  assert.match(chat, /const barDrawn = \(el: HTMLDivElement\) => \{\s*setRoving\(start\(\)\);/);
  assert.match(chat, /setAt\(next\);\s*focusEl\(all\[next\], true\);/);
  assert.match(chat, /const barKeys = toolbarKeys\(setRoving\);/);
  // m-b: any pick from the bar gives the message the focus back (a Firefox screen reader's click says detail 1, as a
  // mouse's). P2-A: a keyboard's pick (detail 0) gives it back as the keyboard's; a mouse's plainly, so m-1 holds.
  assert.match(chat, /onClick=\{\(e\) => void react\(x\(\)\.message_id, t, e\.detail === 0\)\}/);
  assert.match(chat, /const react = async \(id: string, t: Tapback, byKeys = false\) => \{\s*const had = mineOn\(feed\(\)\.reactions\[id\]\);\s*if \(inBar\(\)\) refocus\(id, byKeys\);/);
  assert.match(chat, /if \(bar\) return void \(e\.preventDefault\(\), inMessage\(bar\) && refocus\(bar, true\), setBarFor\(null\)\);/, "Escape gives the message the focus back, as the keyboard's (from anywhere in it, #41843 R-1)");
  assert.match(chat, /e\.key === "ArrowRight" \? at \+ fwd : e\.key === "ArrowLeft" \? at - fwd/, "arrows walk the toolbar");
  const css = source("design/in-app.css");
  assert.match(css, /\.iac-b > \.iac-bar \{\s*order: -1;/, "still drawn over the message");
  assert.match(css, /\.iac-b > \.iac-q \{\s*order: -2;/, "and under what it quotes, as before");
});

test("m3, P2-1: a coarse pointer tints the message the keyboard is on; its name is who said it, its words describe it", () => {
  const css = source("design/in-app.css");
  const coarse = css.slice(css.indexOf("@media (hover: none), (pointer: coarse) {"));
  const rules = coarse.slice(0, coarse.indexOf("}\n}"));
  assert.match(rules, /\.iac-run\.in \.iac-bw:focus-visible \.iac-bub \{\s*background: color-mix\(in srgb, var\(--iac-blue\) 34%, var\(--iac-in\)\);/, "the assistant's bubble tinted");
  assert.match(rules, /\.iac-run\.out \.iac-bw:focus-visible \.iac-bub \{\s*background: color-mix\(in srgb, var\(--iac-blue\) 72%, #000\);/, "the member's deepened");
  assert.match(rules, /\.iac-bw:focus-visible \.iac-tail/, "the tail with it");
  assert.doesNotMatch(rules, /outline|box-shadow/, "a fill, never a ring");
  const chat = source("chat/InAppChat.tsx");
  // P2-1: the words stay in the tree as text and describe the message; its name is who said it (and ", edited").
  assert.match(chat, /<span class="iac-w" id=\{wordsId\} lang=\{contentLang\(words\(\)\)\}>\s*\{words\(\)\}/, "the words read as text, by line, word or character");
  assert.match(chat, /<span class="iac-w iac-un" id=\{wordsId\}>\s*Unsent/);
  assert.doesNotMatch(chat, /class="iac-w[^"]*"[^>]*aria-hidden/, "never hidden from a screen reader");
  assert.match(chat, /const said = \(\) => x\(\)\.edited_text !== undefined && !x\(\)\.unsent \? `\$\{p\.side === "out" \? "You" : name\(\)\}, edited` : p\.side === "out" \? "You" : name\(\);/, "the name: who, and edited; never the words");
  assert.match(chat, /if \(words\(\)\.trim\(\) \|\| x\(\)\.unsent\) return wordsId;/);
  assert.match(chat, /<span class="iac-ed" aria-hidden="true">/, "Edited said in the name instead");
});

test("#37162 m-a..m-d: a message of a photo alone is described by it; the bar keeps the focus; the sheet's tapbacks are one tab stop", () => {
  const chat = source("chat/InAppChat.tsx");
  // m-a: no words, so the first attachment (photos, then files, as drawn) describes the message, never "You" alone.
  assert.match(chat, /const fileId = \(i: number\) => `\$\{wordsId\}-f\$\{i\}`;/);
  assert.match(chat, /<For each=\{pics\(\)\}>\{\(f, i\) => <Picture id=\{fileId\(i\(\)\)\}/);
  assert.match(chat, /<For each=\{docs\(\)\}>\{\(f, i\) => <FileChip id=\{fileId\(pics\(\)\.length \+ i\(\)\)\}/);
  assert.match(chat, /<button type="button" class="iac-photo" id=\{props\.id\}/);
  assert.match(chat, /fallback=\{<FileChip id=\{props\.id\}/, "a photo not read keeps its id as a chip");
  assert.match(chat, /<button type="button" class="iac-file" id=\{props\.id\}/);
  // m-b: React and Reply show for a keyboard's focus alone, never pinned by a mouse's click.
  const css = source("design/in-app.css");
  const fine = css.slice(css.indexOf("@media (hover: hover) and (pointer: fine) {\n  .iac-bw:hover"));
  const shown = fine.slice(0, fine.indexOf("{", fine.indexOf("{") + 1));
  assert.match(shown, /\.iac-bw:focus-visible > \.iac-acts,/);
  assert.match(shown, /\.iac-bw:has\(:focus-visible\) > \.iac-acts,/);
  assert.doesNotMatch(shown, /:focus-within/);
  // m-c: the sheet's toolbar is one tab stop, walked with the arrows; it starts on the tapback in force.
  assert.match(chat, /<div class="iac-sh-taps" role="toolbar" aria-label="Tapback" onKeyDown=\{sheetKeys\} onFocusIn=\{sheetFocus\}>/);
  assert.match(chat, /tabindex=\{TAPBACKS\.indexOf\(t\) === sheetRoving\(\) \? 0 : -1\}/);
  assert.match(chat, /const sheetKeys = toolbarKeys\(setSheetRoving\);/);
  assert.match(chat, /setSheetRoving\(Math\.max\(0, TAPBACKS\.indexOf\(mineOn\(feed\(\)\.reactions\[x\.message_id\]\) as Tapback\)\)\);\s*setSheetFor\(x\);/);
  assert.doesNotMatch(chat, /setSheetFor\(x\(\)\)/, "the sheet always opens through openSheet");
  // m-d: the tab stop follows the focus however it came in.
  assert.match(chat, /const toolbarFocus = \(setAt: \(i: number\) => void\) => \(e: FocusEvent\) => \{\s*const at = Array\.from\(\(e\.currentTarget as HTMLElement\)\.querySelectorAll\("\.iac-opt"\)\)\.indexOf\(e\.target as Element\);\s*if \(at >= 0\) setAt\(at\);/);
  assert.match(chat, /const barFocus = toolbarFocus\(setRoving\);/);
  // A run is no named group: the speaker's name is said once, by the message.
  assert.match(chat, /<div class=\{`iac-run \$\{p\.run\.side\}`\}>/);
});

test("#37162 Step 4: focus moved by script is unscrolled and the keyboard's; tapbacks and React tinted for the keyboard; modifiers and right to left; every attachment describes", () => {
  const chat = source("chat/InAppChat.tsx");
  // P2-A + m-g: one helper, never scrolling; keyboard-driven moves ask for focusVisible.
  assert.match(chat, /const focusEl = \(el: HTMLElement \| null \| undefined, visible = false, scroll = false\): void =>\s*el\?\.focus\(\{ preventScroll: !scroll, \.\.\.\(visible \? \{ focusVisible: true \} : \{\}\) \} as FocusOptions\);/);
  assert.match(chat, /const refocus = \(id: string, visible = false\) => requestAnimationFrame\(\(\) => focusEl\(scroller\?\.querySelector<HTMLElement>\(`\[data-mid="\$\{CSS\.escape\(id\)\}"\] > \.iac-bw`\), visible\)\);/);
  assert.doesNotMatch(chat, /\.iac-bw`\)\?\.focus\(\)/, "no bare focus() back to the message");
  // m-e: a modifier's arrow is left alone; no move from outside the bar; right to left walks as drawn.
  const keys = chat.slice(chat.indexOf("const toolbarKeys"), chat.indexOf("const toolbarFocus"));
  assert.match(keys, /if \(e\.altKey \|\| e\.metaKey \|\| e\.ctrlKey\) return;/);
  assert.match(keys, /if \(at < 0\) return;/);
  assert.match(keys, /const fwd = getComputedStyle\(bar\)\.direction === "rtl" \? -1 : 1;/);
  // m-f: whitespace is no words; with none, every attachment (photos, then files) describes the message.
  assert.match(chat, /const n = pics\(\)\.length \+ docs\(\)\.length;\s*return n \? Array\.from\(\{ length: n \}, \(_, i\) => fileId\(i\)\)\.join\(" "\) : undefined;/);
  // A message sent while its spoken words are written down has a bubble too (waves/active #50045): "Transcribing…".
  assert.match(chat, /<Show when=\{words\(\)\.trim\(\) \|\| docs\(\)\.length \|\| x\(\)\.unsent \|\| x\(\)\.transcribing\}>/);
  // P2-B: the keyboard's tint on a tapback, the picked one deeper, React and Reply as on hover; never a ring.
  const css = source("design/in-app.css");
  assert.match(css, /\.iac-opt:hover,\s*\.iac-opt:focus-visible \{\s*background: color-mix\(in srgb, var\(--u-text\) 12%, transparent\);\s*color: var\(--u-text\);/);
  assert.match(css, /\.iac-opt\.picked:focus-visible \{\s*background: color-mix\(in srgb, var\(--iac-blue\) 72%, #000\);\s*color: var\(--iac-on-blue\);/);
  assert.match(css, /\.iac-act:hover,\s*\.iac-act:focus-visible,\s*\.iac-act\[aria-expanded="true"\] \{\s*background: var\(--u-hover\);/);
  assert.ok(css.indexOf(".iac-opt.picked:focus-visible") > css.indexOf(".iac-opt.picked {"), "the picked one's focus after its rest, so it wins");
  const opt = css.slice(css.indexOf(".iac-opt:hover,"), css.indexOf("/* Delivered, Read"));
  assert.doesNotMatch(opt, /outline|box-shadow/, "a fill, never a ring");
});

test("#41843 R-1..R-3: Escape gives the message the focus from anywhere in it; a bar the keyboard opens is scrolled to; whitespace alone draws nothing", async () => {
  const chat = source("chat/InAppChat.tsx");
  // R-1: Escape with the bar up gives the message the focus when it is anywhere in that message (React after a pointer's
  // click, which hides as the bar goes), not only in the bar; elsewhere (the composer) it is left where it is.
  assert.match(chat, /const inMessage = \(id: string\) => typeof document !== "undefined" && !!document\.activeElement\?\.closest\(`\[data-mid="\$\{CSS\.escape\(id\)\}"\]`\);/);
  const esc = chat.slice(chat.indexOf("const esc = (e: KeyboardEvent)"), chat.indexOf("document.addEventListener(\"pointerdown\", away, true);"));
  assert.match(esc, /inMessage\(bar\) && refocus\(bar, true\)/);
  assert.doesNotMatch(esc, /inBar\(\)/, "never the bar alone");
  // A tapback picked still returns the focus only from the bar (a mouse's pick elsewhere is the mouse's).
  assert.match(chat, /if \(inBar\(\)\) refocus\(id, byKeys\);/);
  // R-2: only the bar's first keyboard entry scrolls; refocus and the arrows' roving never do (m-g).
  assert.equal(chat.match(/focusEl\([^;]*, true, true\)/g)?.length, 1, "one focus that scrolls: the bar drawn");
  assert.match(chat, /const barDrawn = [\s\S]*?focusEl\(el\.querySelector<HTMLButtonElement>\('\.iac-opt\[tabindex="0"\]'\), true, true\)/);
  assert.match(chat, /const refocus = \(id: string, visible = false\) => requestAnimationFrame\(\(\) => focusEl\(scroller\?\.querySelector<HTMLElement>\(`\[data-mid="\$\{CSS\.escape\(id\)\}"\] > \.iac-bw`\), visible\)\);/);
  assert.match(chat, /setAt\(next\);\s*focusEl\(all\[next\], true\);/);
  // R-3: a message of whitespace alone, with nothing attached, has no bubble: no empty group the keyboard stops on.
  const { layout, blank, unreadOf, quoteOf } = await load("chat/inApp", { "../times": "const hm = () => '09:41';" });
  const T = 1_700_000_000_000;
  const m = (id, side, text, extra = {}) => ({ message_id: id, side, text, attachments: [], at: T + Number(id.slice(1)) * 1000, ...extra });
  const pic = [{ id: "att_1", name: "a.jpg", media_type: "image/jpeg", image: true }];
  const msgs = [
    m("m1", "out", "Hi"),
    m("m2", "in", "  \n\t "),
    m("m3", "in", "", { attachments: pic }),
    m("m4", "in", "", { unsent: true }),
    m("m5", "in", "words", { edited_text: "   " }),
    m("m6", "out", " ", { failed: "offline", client_msg_id: "c6" }),
    m("m7", "in", "Sure", { reply_to: "m2" }),
    m("m8", "out", "   "),
  ];
  assert.deepEqual(msgs.map(blank), [false, true, false, false, true, false, false, true]);
  const ids = layout({ messages: msgs, reactions: {}, typing: false }, T).filter((l) => l.kind === "run").flatMap((r) => r.bubbles.map((b) => b.message.message_id));
  assert.deepEqual(ids, ["m1", "m3", "m4", "m6", "m7"], "whitespace alone (and an edit to it) draws nothing; a photo, Unsent and a refused send stay");
  const runs = layout({ messages: [m("m1", "out", "Hi"), m("m2", "out", " ")], reactions: {}, typing: false }, T).filter((l) => l.kind === "run");
  assert.equal(runs.length, 1);
  assert.equal(runs[0].cue, "Delivered", "the cue stays under the last message drawn, never lost to a blank one after it");
  assert.equal(runs[0].bubbles[0].tail, true, "and the tail on it");
  assert.equal(quoteOf(msgs[1]), "Message", "a reply still quotes it");
  assert.equal(unreadOf(msgs, 0), 2, "the photo and the reply; a blank message drawn nowhere is never counted unread");
});

test("R-3 parity: blank() reads words as the hub's unread count does (one table, test/fixtures/in-app-blank.json)", async () => {
  const { blank, unreadOf } = await load("chat/inApp", { "../times": "const hm = () => '';" });
  const { cases } = JSON.parse(readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "fixtures/in-app-blank.json"), "utf8"));
  assert.ok(cases.length >= 10);
  const m = (words, extra = {}) => ({ message_id: "m", side: "in", text: words, attachments: [], at: 10, ...extra });
  for (const { words, blank: want } of cases) {
    assert.equal(blank(m(words)), want, JSON.stringify(words));
    assert.equal(blank(m("Before", { edited_text: words })), want, `edited to ${JSON.stringify(words)}`);
    assert.equal(unreadOf([m(words)], 0), want ? 0 : 1, `counted: ${JSON.stringify(words)}`);
  }
});

// ------------------------------------------------------------------ IM-2: the synced read mark and every surface's count

test("IM-2 count: the hub's unread_count by the member's synced mark; read here further, at once; none from an older hub", async () => {
  const { unreadNow, readFeed, laterMark, badgeText } = await load("chat/inApp", { "../times": "const hm = () => '';" });
  const f = readFeed({ in_app_read_at: 100, unread_count: 3 });
  assert.deepEqual([f.in_app_read_at, f.unread_count], [100, 3]);
  assert.deepEqual([readFeed({}).in_app_read_at, readFeed({}).unread_count], [null, null], "an older hub says neither");
  assert.equal(readFeed({ unread_count: -1 }).unread_count, null);
  const m = (id, at, more = {}) => ({ message_id: id, side: "in", text: "Hi", attachments: [], at, ...more });
  const got = { messages: [m("a", 110), m("b", 120), m("c", 130), { ...m("o", 125), side: "out" }], count: 3, readAt: 100 };
  assert.equal(unreadNow(got, 100), 3, "the hub's count, by the mark it counted from");
  assert.equal(unreadNow(got, 120), 1, "read here up to 120: only what came after, at once");
  assert.equal(unreadNow(got, 130), 0);
  assert.equal(unreadNow({ ...got, count: 250 }, 100), 250, "the hub counts the whole chat, past what the read holds");
  assert.equal(unreadNow({ ...got, count: null }, 100), 0, "an older hub: none");
  assert.equal(unreadNow(got, null), 0, "no mark at all: none");
  assert.equal(unreadNow(null, 100), 0);
  assert.deepEqual([laterMark(null, 5), laterMark(5, null), laterMark(3, 9), laterMark(null, null)], [5, 5, 9, null]);
  assert.deepEqual([badgeText(0), badgeText(1), badgeText(99), badgeText(100)], [null, "1", "99", "99+"]);
});

test("IM-2 read mark: opening the chat sends member.mark_in_app_read once, never back; the old device-only mark carried over once", () => {
  const src = source("chat/inAppData.ts");
  assert.doesNotMatch(src, /localStorage\?\.setItem/, "nothing kept on the device alone any more");
  const mark = src.slice(src.indexOf("export function markInAppRead"), src.indexOf("// What this device kept before"));
  assert.match(mark, /if \(was !== null && read <= was\) return;/, "never back");
  assert.match(mark, /if \(untrack\(standInSig\) \|\| read <= sentMark\) return;/, "never sent twice");
  assert.match(mark, /if \(held !== null && read <= held\) return;/, "nor what the hub already holds");
  assert.match(src, /const LEGACY_SEEN_KEY = "pill\.in_app\.seen";/);
  assert.match(src, /globalThis\.localStorage\?\.removeItem\(LEGACY_SEEN_KEY\);/, "let go once carried over");
  assert.match(src, /hubMark === null \|\| v > hubMark\)\) markInAppRead\(v\)/, "only a newer one");
  // One count for the page: Home's row, the rail, the dock and the badge read the same.
  assert.match(src, /const sharedCount = \(\) => \(shared \?\?= runWithOwner\(null, \(\) => createRoot\(countUnread\)\)!\);/);
  assert.match(src, /useSeenWhileShown[^]*markWhenInUse\(inUse, newest, markInAppRead\)/, "read only while in use");
  assert.doesNotMatch(src.slice(src.indexOf("export function useSeenWhileShown")), /visibilityState/, "never visibility alone");
  // M-4: a refused or failed mark is let go, so the count comes back and the next look sends it again.
  assert.match(mark, /void act\("member\.mark_in_app_read", \{ read_at: read \}\)\.then\(\(out\) => !out\.ok && undo\(\), undo\);/);
  assert.match(mark, /if \(untrack\(markSig\) === read\) setMarkSig\(was\);\s*if \(sentMark === read\) sentMark = sentBefore;/);
  // M-1: the count says whether it is known yet (its first read answered).
  assert.match(src, /return \{ count, known: \(\) => !!standInSig\(\) \|\| got\(\) !== null \};/);
});

test("IM-2 surfaces: the rail's Home away from Home (never on a phone), the phone's dock Home, both 1..99+ with their names", async () => {
  const side = source("shell/Sidebar.tsx");
  const rail = side.slice(side.indexOf("export function Rail"), side.indexOf("function SideRow"));
  assert.match(rail, /const homeUnread = \(\) => \(!phone\(\) && !homeHere\(\) && inAppOn\(\) \? badgeText\(inAppUnread\(\)\) : null\);/);
  assert.match(rail, /aria-label=\{homeUnread\(\) \? inAppUnread\(\) === 1 \? `Home, \$\{inAppUnread\(\)\} unread message` : `Home, \$\{inAppUnread\(\)\} unread messages` : "Home"\}/);
  assert.match(rail, /<b class="rail-n num" aria-hidden="true">/);
  const css = readFileSync(resolve(SRC, "design/sidebar-ux.css"), "utf8");
  assert.match(css, /\.bd \.app\.r27>\.rail \.hmi>\.rail-n\{position:absolute;[^}]*background:var\(--text\);color:var\(--ground\)/, "ink, never a colour of its own");
  assert.match(css, /\.bd \.app\.r27\.phn>\.rail \.hmi>\.rail-n\{display:none\}/);
  const { homeName } = await load("shell/dock");
  assert.equal(homeName(0), "Home");
  assert.equal(homeName(1), "Home, 1 unread message");
  assert.equal(homeName(12), "Home, 12 unread messages");
  const dock = source("shell/Dock.tsx");
  assert.match(dock, /tab === "home" \? homeName\(unread\(\)\)/);
  assert.match(dock, /<Show when=\{t\.tab === "home" && dockCount\(unread\(\)\)\}>\s*\{\(n\) => \(\s*<b class="u-dock-n num" aria-hidden="true">/);
  assert.match(dock, /const unread = \(\) => \(inAppOn\(\) \? inAppUnread\(\) : 0\);/);
});

test("IM-2 P2-1: the chat is read only while in use: never under a phone's root list, behind the lock, unfocused or hidden; read as it comes back into use", async () => {
  const { chatOnScreen, chatInUse, markWhenInUse } = await load("chat/inApp", { "../times": "const hm = () => '';" });
  const open = { screen: "in-app", covered: false, locked: false, focused: true, visible: true };
  assert.equal(chatInUse(open), true);
  for (const [why, s] of [
    ["another screen", { ...open, screen: "none" }],
    ["a phone's root list up over it", { ...open, covered: true }],
    ["behind the App lock", { ...open, locked: true }],
    ["the window not focused", { ...open, focused: false }],
    ["the page hidden", { ...open, visible: false }],
  ])
    assert.equal(chatInUse(s), false, why);
  // On screen (the hub's focus surface) needs no focus: a desktop window behind another still shows the chat.
  assert.equal(chatOnScreen({ ...open, focused: false, visible: false }), true);
  assert.equal(chatOnScreen({ ...open, covered: true }), false);
  assert.equal(chatOnScreen({ ...open, locked: true }), false);
  // As useSeenWhileShown drives it: each (in use, newest) the effect sees, in order.
  const sent = [];
  const mark = (at) => sent.push(at);
  const step = (s, newest) => markWhenInUse(chatInUse(s), newest, mark);
  step({ ...open, covered: true }, 100); // opened with the root list up
  step({ ...open, locked: true }, 100); // behind the lock
  step({ ...open, focused: false }, 120); // a new message while unfocused
  step({ ...open, visible: false }, 120); // hidden
  assert.deepEqual(sent, [], "nothing read while not in use");
  step(open, 120); // focused again / unlocked / list taken down / shown again
  assert.deepEqual(sent, [120], "read as it comes back into use, up to the newest");
  step(open, 150); // a new message while in use
  assert.deepEqual(sent, [120, 150]);
  assert.equal(markWhenInUse(true, 0, mark), false, "no message from the assistant yet: nothing to read");
});
