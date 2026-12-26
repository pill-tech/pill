// Unified UX Stage 3, wave U4-A, the chat (UNIFIED_SPEC section 7.8, The chat and Names and groups; section 9 R4,
// R5, Assistant 3 and Assistant 4 on the chat's side, and K15 for the two style menus), with no page: the words and
// the runs (`chat/parts.ts`, loaded), and what the screen draws read from its source (`chat/ChannelChat.tsx`,
// `chat/StyleField.tsx`, `design/chat.css`).
//
// R4: one centred reading column of 760px that is the only scroller and opens at its foot, `role="log"` named
// "Messages"; 14px between one speaker's clusters and 2px inside one; a native pill bubble (18px, at most 72% or 520px,
// 82% on the phone), the reader's own side in blue and the other in the quiet in-tone (#32663 Round 2, Pill's own
// In-app chat's), the inner corners of a cluster closed and its tail on its last; a long word wraps inside its bubble; the
// foot is one read-only line with "Full thread, {name}", and no field or send button anywhere. R5: the contact column
// from 880px of the pane, measured on the screen itself, a sheet under that. Assistant 3: a group told apart and never
// named by one member's number, each member's run named once by who they are (in the resolver's order), a member named
// only where the hub keeps names (gap G44). Assistant 4: an empty chat is one line; a blocked contact has no chat.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { SYNC_FRAMES, load } from "./ts.mjs";

const UI = { "../ui": 'const str = (v) => (typeof v === "string" ? v : v == null ? "" : String(v));' };
const { read } = await load("thread/blocks", SYNC_FRAMES);
const P = await load("chat/parts", UI);
const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => readFileSync(resolve(SRC, path), "utf8");
const CHAT = source("chat/ChannelChat.tsx");
const STYLE = source("chat/StyleField.tsx");
const CSS = source("design/chat.css");

const GROUP = "ctc_padel";
const OWNER_ADDR = "+15550100100";
const msg = (seq, at, text, extra = {}) => ({ seq, at, block: seq, entry: { kind: "message", text, from: { kind: "contact", contact: GROUP }, mentions: [], via: "iMessage", ...extra } });
const groupChat = { channel: "iMessage", contact: GROUP, owner: false, group: true };
const MIN = 60_000;

// ------------------------------------------------------------ runs

test("R4 a run ends on a new day or after half an hour of quiet", () => {
  const nine = new Date(2026, 11, 13, 9, 0).getTime();
  assert.equal(P.QUIET_MS, 30 * MIN);
  assert.equal(P.breaksRun(nine, nine + 29 * MIN), false);
  assert.equal(P.breaksRun(nine, nine + 31 * MIN), true, "half an hour of quiet");
  const late = new Date(2026, 11, 13, 23, 50).getTime();
  assert.equal(P.breaksRun(late, late + 15 * MIN), true, "a new day");
});

test("R4 one contact's messages back to back stay one run until half an hour of quiet", () => {
  const t0 = new Date(2026, 11, 13, 9, 0).getTime();
  const chat = { channel: "iMessage", contact: GROUP, owner: false };
  const parts = P.stitch([P.partsOf(read([msg(1, t0, "one"), msg(2, t0 + MIN, "two"), msg(3, t0 + 45 * MIN, "three")]), chat, [])]);
  assert.deepEqual(parts.map((p) => p.texts), [["one", "two"], ["three"]]);
});

// ------------------------------------------------------------ Assistant 3: a group's runs, by sender (gap G44)

test("Assistant 3 who wrote each message of a group: read from its pieces, where the hub keeps it", () => {
  const pieces = [
    msg(1, 1, "hi", { via_from: { kind: "phone", address: "+15550100101" } }),
    msg(2, 2, "yo", { via_from: { kind: "phone", address: "+15550100102" }, sender_name: "Ivo" }),
    msg(3, 3, "plain"),
    { seq: 4, at: 4, block: 0, turn: { mark: "started" } },
  ];
  const who = P.sendersOf(pieces);
  assert.deepEqual(who.get("m1"), { from: "+15550100101", sent: "", kind: "phone" });
  assert.deepEqual(who.get("m2"), { from: "+15550100102", sent: "Ivo", kind: "phone" });
  assert.equal(who.has("m3"), false, "a hub with no sender names none: no by-line, no break");
  assert.equal(who.size, 2);
});

test("Assistant 3 in a group each member's messages are a run of their own, and the owner's stand with them", () => {
  const t0 = new Date(2026, 11, 13, 9, 0).getTime();
  const A = { kind: "phone", address: "+15550100101" };
  const B = { kind: "phone", address: "+15550100102" };
  const pieces = [msg(1, t0, "a1", { via_from: A }), msg(2, t0 + 1, "a2", { via_from: A }), msg(3, t0 + 2, "b1", { via_from: B, sender_name: "Bo" }), msg(4, t0 + 3, "me", { via_from: { kind: "phone", address: OWNER_ADDR } })];
  const parts = P.stitch([P.partsOf(read(pieces), groupChat, [], false, undefined, pieces)]);
  assert.deepEqual(
    parts.map((p) => [p.texts.join("+"), p.from, p.sent ?? ""]),
    [
      ["a1+a2", "+15550100101", ""],
      ["b1", "+15550100102", "Bo"],
      ["me", OWNER_ADDR, ""],
    ],
  );
  assert.ok(parts.every((p) => p.side === "in"), "every member at the start side");
  // Not a group: no sender is read, and the run is one.
  const one = P.stitch([P.partsOf(read(pieces), { ...groupChat, group: false }, [], false, undefined, pieces)]);
  assert.equal(one.length, 1);
  assert.equal(one[0].from, undefined);
});

test("Assistant 3 whoIs: the group's name for them, You, a known contact, the name the channel sent, then the handle", () => {
  const contacts = [
    { id: "ctc_sam", name: "Sam Rivera", addresses: [{ channel: "iMessage", address: "+15550100103", kind: "phone" }] },
    { id: "ctc_family", name: "Family", addresses: [{ channel: "iMessage", address: "+15550100104", kind: "group_id" }] },
  ];
  const n = { names: new Map([["+15550100101", "Ivo Keller"]]), own: [OWNER_ADDR], contacts };
  assert.equal(P.whoIs("+15550100101", n, "Ivo K"), "Ivo Keller", "the group's own name first");
  assert.equal(P.whoIs(OWNER_ADDR, n), "You");
  assert.equal(P.whoIs("+15550100103", n, "Sammy"), "Sam Rivera", "a known contact over what the channel sent");
  assert.equal(P.whoIs("+15550100104", n), "+15550100104", "a group is never a member's contact");
  assert.equal(P.whoIs("+15550100105", n, "Dock hand"), "Dock hand", "what the channel sent");
  assert.equal(P.whoIs("@dockhand_42", n), "@dockhand_42", "else the handle");
  // So a new name shows on every past run at once: it is worked out as it is drawn.
  const renamed = { ...n, names: new Map([["+15550100103", "Sam (padel)"]]) };
  assert.equal(P.whoIs("+15550100103", renamed), "Sam (padel)");
});

test("a group member known only by a provider's id: Someone, never the id, as the name, under it or in the field (P4b follow-up)", () => {
  const contacts = [{ id: "ctc_sam", name: "Sam", addresses: [{ channel: "Telegram", address: "5550001", kind: "user_id" }] }];
  const n = { names: new Map([["5550003", "Coach"]]), own: [OWNER_ADDR], contacts };
  // Unnamed, and a Telegram numeric id (kind `user_id`) or WhatsApp's `user:…` (whatever kind): Someone, nothing else.
  assert.deepEqual(P.memberShown("7123456789", "user_id", n), { name: P.SOMEONE, known: false, handle: "", hold: "" });
  assert.deepEqual(P.memberShown("user:4242", "", n), { name: "Someone", known: false, handle: "", hold: "" });
  // Named here, a known contact, or the name the channel sent: that name alone, never the id under it.
  assert.deepEqual(P.memberShown("5550003", "user_id", n), { name: "Coach", known: true, handle: "", hold: "" });
  assert.deepEqual(P.memberShown("5550001", "user_id", n), { name: "Sam", known: true, handle: "", hold: "Sam" });
  assert.deepEqual(P.memberShown("7123456789", "user_id", n, "Kai"), { name: "Kai", known: true, handle: "", hold: "Kai" });
  // The same digits as a phone number, or a username: shown as before.
  assert.deepEqual(P.memberShown("+15550100105", "phone", n), { name: "+15550100105", known: false, handle: "+15550100105", hold: "+15550100105" });
  assert.deepEqual(P.memberShown("@kai", "username", n), { name: "@kai", known: false, handle: "@kai", hold: "@kai" });
  assert.equal(P.memberShown(OWNER_ADDR, "phone", n).name, "You");
  // The chat's People read from who wrote, where the row lists none: each keeps the kind of address they wrote from.
  const pieces = [msg(1, 1, "hi", { via_from: { kind: "user_id", address: "7123456789" } }), msg(2, 2, "yo", { via_from: { kind: "username", address: "@kai" } })];
  const parts = P.stitch([P.partsOf(read(pieces), groupChat, [], false, undefined, pieces)]);
  assert.deepEqual(
    P.membersOf({ id: GROUP }, parts).map((m) => [m.handle, m.kind]),
    [["7123456789", "user_id"], ["@kai", "username"]],
  );
  // Read from a piece alone (a turn that names no via_from), the kind comes from the piece.
  assert.equal(P.sendersOf(pieces).get("m1").kind, "user_id");
});

test("Assistant 3 a group is told apart and is never named by one member's number", () => {
  const g = (name) => ({ id: GROUP, name, addresses: [{ channel: "iMessage", address: "chat123456", kind: "group_id" }] });
  assert.equal(P.isGroup(g("Padel"), "iMessage"), true);
  assert.equal(P.isGroup(g("Padel"), "Telegram"), false, "a group on the channel this chat is on");
  assert.equal(P.isGroup({ addresses: [{ channel: "iMessage", address: "+1", kind: "phone" }] }), false);
  assert.equal(P.chatTitle(g("Padel Sat 8am"), "iMessage"), "Padel Sat 8am");
  assert.equal(P.GROUP_CHAT, "Group chat");
  assert.equal(P.chatTitle(g(""), "iMessage"), "Group chat");
  assert.equal(P.chatTitle(g("chat123456"), "iMessage"), "Group chat", "its own id");
  assert.equal(P.chatTitle(g("+1 (555) 010-0101"), "iMessage"), "Group chat", "a member's number");
  assert.equal(P.chatTitle({ name: "Noor", addresses: [{ channel: "iMessage", address: "+1", kind: "phone" }] }, "iMessage"), "Noor");
  assert.equal(P.groupLine("iMessage", 4), "iMessage group, 4 people");
  assert.equal(P.groupLine("Telegram", 1), "Telegram group, 1 person");
  assert.equal(P.chatSub("iMessage", false, 0), "On iMessage");
  assert.equal(P.chatSub("iMessage", true, 3), "iMessage group, 3 people");
  assert.equal(P.chatSub("Telegram", true, 0), "Telegram group", "never 0 people while no member is known (P2-5)");
  assert.equal(P.chatTitle({ name: "-100123456", addresses: [{ channel: "Telegram", address: "x", kind: "group_id" }] }, "Telegram"), "Group chat", "a provider's numeric id is no title");
});

test("Assistant 3 members and their names: read only where the hub keeps them (gap G44)", () => {
  assert.equal(P.namesMembers({ id: GROUP }), false, "main of 13 December: no member is offered a name");
  assert.equal(P.namesMembers({ id: GROUP, member_names: {} }), true);
  assert.equal(P.namesMembers({ id: GROUP, members: [] }), true);
  assert.deepEqual([...P.memberNamesOf({ member_names: { "+1": "Ivo", "+2": " " } })], [["+1", "Ivo"]]);
  assert.deepEqual([...P.memberNamesOf({ member_names: [{ handle: "+1", name: "Ivo" }, { address: "+2", name: "Bo" }] })], [["+1", "Ivo"], ["+2", "Bo"]]);
  assert.deepEqual([...P.memberNamesOf({})], []);
  // Listed by the row, else everyone who wrote, in the order they first wrote.
  const listed = P.membersOf({ members: [{ handle: "+1", sender_name: "Ivo K" }, { address: "+2" }], member_names: { "+2": "Bo" } }, []);
  assert.deepEqual(listed, [{ handle: "+1", name: "", sent: "Ivo K" }, { handle: "+2", name: "Bo", sent: "" }]);
  const seen = P.membersOf({}, [
    { kind: "msg", from: "+2", sent: "" },
    { kind: "msg", from: "+1", sent: "Ivo" },
    { kind: "msg", from: "+2", sent: "Bo" },
    { kind: "msg" },
  ]);
  assert.deepEqual(seen, [{ handle: "+2", name: "", sent: "Bo" }, { handle: "+1", name: "", sent: "Ivo" }]);
});

// ------------------------------------------------------------ Assistant 4: an empty chat, no chat to open

test("Assistant 4 an empty chat is one line where the first message will stand; a blocked contact has no chat", () => {
  assert.equal(P.emptyLine({ group: false, owner: false, name: "Jordan Lee", channel: "iMessage" }), "Messages with Jordan Lee on iMessage will show here.");
  assert.equal(P.emptyLine({ group: false, owner: true, name: "You", channel: "Telegram" }), "Your messages with your assistant on Telegram will show here.");
  assert.equal(P.emptyLine({ group: true, owner: false, name: "Group chat", channel: "iMessage" }), "Messages in this group will show here.");
  assert.equal(P.noChatText("Ray", true), "Ray is blocked. Unblock them to open a chat.");
  assert.equal(P.CHAT_WORDS.noChat, "No chat to open");
  assert.equal(P.CHAT_WORDS.goApproved, "Go to Approved");
  assert.match(CHAT, /tierOf\(contact\(\)\) === "blocked"/);
  assert.match(CHAT, /title=\{CHAT_WORDS\.noChat\}/);
  assert.match(CHAT, /<Btn onClick=\{back\}>\{CHAT_WORDS\.goApproved\}<\/Btn>/);
  assert.match(CHAT, /emptyLine\(\{ group: group\(\), owner: owner\(\), name: name\(\), channel: channelName\(\) \}\)/);
  assert.doesNotMatch(CHAT, /No messages yet/);
  assert.equal(P.CHAT_WORDS.failed, "This chat did not load. Check the connection and try again.");
  assert.match(CHAT, /<Skeleton lines=\{6\} \/>/, "loading: six skeleton lines");
});

// ------------------------------------------------------------ R4: the column, the log, the foot

test("R4 the transcript: one log named Messages, opening at its foot, in one 760px column", () => {
  assert.match(CHAT, /role="log"\s+aria-label="Messages"/);
  assert.match(CHAT, /class="cccol"/);
  assert.match(CSS, /\.s10k \.cccol\{[^}]*max-width:var\(--u-read\)[^}]*margin-inline:auto/);
  assert.match(CSS, /\.s10k \.cccol>:where\(:not\(:first-child\)\)\{margin-top:14px\}/, "14px between one speaker's cluster and the next");
  assert.match(CSS, /\.s10k \.cccol>\.rn\[data-cont\]\{margin-top:2px\}/, "2px between the runs of one cluster");
  assert.match(CSS, /\.s10k \.rn\{[^}]*gap:2px/, "2px between the bubbles of one run");
  assert.match(CSS, /@media \(any-hover:hover\)\{\.s10k \.cccol>\.rn\+\.rn:not\(\[data-cont\]\):has\(>\.by\)\{margin-top:18px\}\}/, "4px more over a name where the time comes up on hover");
  assert.doesNotMatch(CSS, /\.s10k \.rn\{[^}]*margin/, "a run sets no margin: written after the column's 14px, it would win over it");
  assert.match(CSS, /\.s10k \.dy,\.s10k \.tm\{margin:14px 0 4px;/, "a day or a pause said with air round it");
  assert.match(CSS, /\.s10k \.trx\{[^}]*overflow-y:auto/, "the transcript is the scroller");
  assert.match(CSS, /\.s10k \.cccol::before\{content:"";flex:1 0 0\}/, "it opens at its foot");
  // #38756: older messages come in by themselves near the top, never by a button.
  assert.doesNotMatch(CHAT, /Show earlier/, "no Show earlier");
  assert.doesNotMatch(CHAT, /class="lk more"/);
  assert.match(CHAT, /<div\s+class="cc-top"\s+aria-hidden="true"/, "the 1px line at the column's top");
});

test("R4 bubbles (#32663 Round 2): native pills, the reader's own side in blue and the other in the in-tone, each on the reader's side (#33571), a long word wraps", () => {
  assert.match(CSS, /\.s10k\{--cc-out:#006ee6;--cc-on-out:#ffffff;--cc-in:#232421;--cc-on-in:var\(--u-text\)\}/, "Ink: the In-app chat's blue and in-tone");
  assert.match(CSS, /html\[data-mode="paper"\] \.s10k\{--cc-out:#0068db;--cc-in:#e5e5e0\}/, "Paper");
  assert.match(CSS, /\.s10k \.bu\{[^}]*max-width:min\(72%,520px\);[^}]*padding:8px 14px;border-radius:18px;background:var\(--cc-in\);color:var\(--cc-on-in\);[^}]*overflow-wrap:anywhere/);
  assert.match(CSS, /\.s10k \.rn\[data-side=out\] \.bu\{background:var\(--cc-out\);color:var\(--cc-on-out\)\}/);
  assert.match(CSS, /\.s10k \.rn\[data-side=out\] \.bu::selection[^{]*\{background:rgba\(255,255,255,\.34\)\}/);
  // No outline box and no orange anywhere: solid, borderless grounds on both sides.
  assert.doesNotMatch(CSS, /\.bu\{[^}]*border:1px solid/, "no wireframe outline");
  assert.doesNotMatch(CSS, /\.rn\[data-from=assistant\] \.bu\{/, "the ground is the side's, never the sender's");
  assert.doesNotMatch(CSS, /orange|#f[0-9a-f]{2}0[0-9a-f]{2}\b/i);
  // The side is the reader's (`part.side`): the end side is the reader's own, never keyed on who sent it.
  assert.match(CSS, /\.s10k \.rn\[data-side=out\]\{justify-items:end\}/);
  assert.doesNotMatch(CSS, /\.rn\[data-from=assistant\]\{justify-items/, "the side is never the sender's");
  assert.match(CHAT, /data-side=\{props\.part\.side\}/);
  assert.match(CHAT, /<div class="rn" data-from="assistant" data-side=\{props\.side\}/, "the writing dots on the assistant's side");
  assert.match(CHAT, /fallback=\{<Writing side=\{r\(\)\.part\.side\} \/>\}/);
  assert.match(CSS, /html\[data-u-at="phone"\] \.s10k \.bu[^{]*\{max-width:82%\}/);
  assert.match(CHAT, /data-from=\{props\.part\.who === "assistant" \? "assistant" : "them"\}/);
  // The byline sets the owner apart (main's group chat S2: `own`), so its class is a list.
  assert.match(CHAT, /class=(?:"by"|\{\{ by: true[^}]*\}\}) id=\{`\$\{props\.id\}-by`\}/, "a group's run is named once, over its first bubble");
  // The writing dots: a native pill that breathes, still where less motion is asked for.
  assert.match(CSS, /\.s10k \.bu\.wt\{padding:12px 15px\}/);
  assert.match(CSS, /@keyframes cc-dot\{/);
  assert.match(CSS, /@media \(prefers-reduced-motion:reduce\)\{\.s10k \.ty i\{animation:none\}/);
});

test("R4 clusters (#32663 Round 2): one speaker's runs back to back read as one, drawn only (stitch's parts unchanged), the tail on the last", () => {
  // One speaker: the same sender on the same side, with no day or pause said between; a group's member by their key.
  assert.match(CHAT, /const sameSpeaker = \(a: Part, b: Part\): boolean =>\s*a\.kind === "msg" && b\.kind === "msg" && a\.who === b\.who && a\.side === b\.side && \(a\.sender \?\? a\.from \?\? ""\) === \(b\.sender \?\? b\.from \?\? ""\);/);
  assert.match(CHAT, /i > 0 && gaps\[i\] === null && sameSpeaker\(all\[i - 1\]!, part\)/);
  assert.match(CHAT, /head: !joins\[i\], foot: !joins\[i \+ 1\]/);
  assert.match(CHAT, /const parts = createMemo\(\(\) => stitch\(visible\(\)\.map/, "stitch's runs, as they were");
  assert.match(CHAT, /data-cont=\{props\.head \? undefined : ""\}/);
  assert.match(CHAT, /data-pos=\{pos\(i\(\)\)\}/);
  // Progressive inner corners, logical, on the side the cluster stands on.
  assert.match(CSS, /\.s10k \.rn\[data-side=out\] \.bu:is\(\[data-pos=first\],\[data-pos=mid\]\)\{border-end-end-radius:6px\}/);
  assert.match(CSS, /\.s10k \.rn\[data-side=out\] \.bu:is\(\[data-pos=mid\],\[data-pos=last\]\)\{border-start-end-radius:6px\}/);
  assert.match(CSS, /\.s10k \.rn\[data-side=in\] \.bu:is\(\[data-pos=first\],\[data-pos=mid\]\)\{border-end-start-radius:6px\}/);
  assert.match(CSS, /\.s10k \.rn\[data-side=in\] \.bu:is\(\[data-pos=mid\],\[data-pos=last\]\)\{border-start-start-radius:6px\}/);
  // The tail: the In-app chat's own path, on the cluster's last bubble only, in its ground, mirrored right to left.
  assert.match(CHAT, /<svg class="cctail" viewBox="0 0 11 16" aria-hidden="true">\s*<path fill="currentColor" d="M0 0h5c0 7 2 11 6 14-5 1-8\.5-\.5-11-3\.5V0z" \/>/);
  assert.equal((CHAT.match(/=== "solo" \|\| pos\([^)]*\)\) === "last"/g) ?? []).length, 2, "a text's or a file's, when it ends the cluster");
  assert.match(CSS, /\.s10k \.rn\[data-side=out\] \.cctail\{[^}]*color:var\(--cc-out\)/);
  assert.match(CSS, /\.s10k \.cctail\{[^}]*color:var\(--cc-in\);transform:scaleX\(-1\)/);
  assert.match(CSS, /\.s10k \.rn\[data-side=out\] \.cctail:is\(\[dir=rtl\] \*\)\{transform:scaleX\(-1\)\}/);
  // A cluster's time once, under its last run: none between its bubbles. With no assistant picture set it is the time
  // alone, as ever (the fallback); with one, the assistant's run wears it beside that same one time (Wave 2, #45157).
  assert.match(CHAT, /<Show when=\{props\.foot\}>\s*(?:\{\/\*[\s\S]*?\*\/\}\s*)?<Show when=\{props\.part\.who === "assistant" && picture\(\)\} fallback=\{<Stamp at=\{props\.part\.end\} class="chts" \/>\}>\s*<div class="rn-aav">\s*<AssistantAvatar size=\{20\} \/>\s*<Stamp at=\{props\.part\.end\} class="chts" \/>\s*<\/div>\s*<\/Show>\s*<\/Show>/);
  assert.equal((CHAT.match(/<Stamp at=\{props\.part\.end\} class="chts" \/>/g) ?? []).length, 2, "one time per cluster: the fallback's or the picture's, never both");
  assert.match(CSS, /@media \(any-hover:hover\)\{\.s10k \.rn>\.chts\{position:absolute;/, "at rest, no room kept for a hidden time");
  assert.match(CSS, /@media \(any-hover:none\)\{\.s10k \.chts\{opacity:1\}\.s10k \.rn>\.chts\{margin-top:2px\}/);
});

test("R5 the contact column's facts read as the phone's About sheet: the name at the start, the value at the end, an address on one line", () => {
  assert.match(CSS, /:is\(\.s10k \.ccx,html\[data-u-at="desk"\] \.ccsheet\) \.u-facts>div\{grid-template-columns:minmax\(min-content,1fr\) auto;column-gap:12px;/);
  assert.match(CSS, /:is\(\.s10k \.ccx,html\[data-u-at="desk"\] \.ccsheet\) \.u-facts dd\{[^}]*text-align:end;font-variant-numeric:tabular-nums\}/);
});

test("R4 the foot: read only, Full thread named with the contact; no field and no send button anywhere", () => {
  assert.equal(P.CHAT_WORDS.readOnly, "Read only. Your assistant answers here.");
  assert.match(CHAT, /<div class="ccfoot">\s*<Ic i="i-lock" class="u-ic" \/>\s*<p>\{CHAT_WORDS\.readOnly\}<\/p>/);
  assert.match(CHAT, /aria-label=\{`Full thread, \$\{name\(\)\}`\}/);
  // The foot is drawn whatever the channel's state: a channel switched off reads the same.
  const foot = CHAT.slice(CHAT.indexOf('<div class="ccfoot">') - 200, CHAT.indexOf('<div class="ccfoot">'));
  assert.doesNotMatch(foot, /paused/);
  for (const no of [/<textarea/, /type="submit"/, /act\("channel\.send"/, /aria-label="Send/]) assert.doesNotMatch(CHAT, no);
  // The dock's room has one owner, the frame (design/sidebar-ux.css): the chat keeps none of its own, or the foot
  // would stand a second dock's height above it (Review 1, P2-1).
  assert.doesNotMatch(CSS, /\.cctr[^{]*\{[^}]*var\(--u-dock\)/, "the chat adds no dock room of its own");
  // Back's outer box starts where the bar's padding puts it (8px off the pane's start on the desktop frame, the screen's
  // edge on the phone; header alignment parity, #32652): no negative start margin pulls it out past that (P2-8).
  assert.doesNotMatch(CSS, /\.ccback\{[^}]*margin-inline-start:calc\([^}]*-/, "Back does not hang out to the start");
});

test("R4 the bar: Back to the contact's page on both frames, the name, On {channel}, the pencil and About this contact", () => {
  // Named for where it goes (#31374): the screen the chat was opened from, else the contact's page.
  assert.match(CHAT, /<IconBtn icon="i-back" label=\{`Back to \$\{backWhere\(\)\}`\} class="ccback" onClick=\{back\} \/>/);
  assert.match(CHAT, /const back = \(\) => void goBack\(contactPlace\(\)\);/);
  assert.doesNotMatch(CHAT, /<Show when=\{phone\(\)\}[^>]*>\s*<IconBtn icon="i-back"/, "Back on both frames");
  // On a desktop or an iPad, none beside the sidebar's own Back (`.sh-back`): the phone, the sidebar folded away or
  // nothing behind (#38479).
  assert.match(CHAT, /<Show when=\{detailBack\(\)\}>\s*<IconBtn icon="i-back" label=\{`Back to \$\{backWhere\(\)\}`\} class="ccback"/);
  assert.match(CHAT, /screen: \{ kind: "assistant", tab: "approved", sel: str\(c\.id\) \}/);
  assert.match(CHAT, /sel: `you-\$\{Math\.max\(0, at\)\}`/, "the owner's own page, by the line this chat is on");
  assert.match(CHAT, /chatSub\(channelName\(\), group\(\), members\(\)\.length\)/);
  assert.equal(P.CHAT_WORDS.about, "About this contact");
  assert.equal(P.CHAT_WORDS.aboutGroup, "People in this group");
  assert.match(CHAT, /<Show when=\{!beside\(\) && contact\(\) && !blocked\(\)\}>\s*<IconBtn icon=\{group\(\) \? "i-users" : "i-contact"\} label=\{aboutName\(\)\}/);
  assert.match(CHAT, /<Ic i="i-users" class="u-ic ccg" \/>/, "a group's one quiet people icon");
});

// ------------------------------------------------------------ R5: the contact column, by the pane

test("R5 the contact column stands beside from 880px of the pane, measured on the screen; a sheet under that", () => {
  assert.match(CHAT, /export const BESIDE_FROM = 880;/);
  assert.match(CHAT, /new ResizeObserver\(\(\[e\]\) => e && setWidth\(e\.contentRect\.width\)\)\)\.observe\(el\)/);
  assert.match(CHAT, /<section ref=\{measure\}/, "the screen's own box");
  assert.doesNotMatch(CHAT, /innerWidth|matchMedia/, "never the window");
  assert.match(CHAT, /const beside = \(\) => !phone\(\) && width\(\) >= BESIDE_FROM;/);
  assert.match(CHAT, /<Show when=\{beside\(\)\}>\s*<aside class="ccx"/);
  assert.match(CHAT, /<Sheet open=\{about\(\) && !beside\(\)\}/);
  assert.match(CSS, /\.s10k\.ccw \.ccbody\{grid-template-columns:minmax\(0,1fr\) 288px\}/);
  // The card: for a group "People" first, then the facts, then "Threads" with the one in view "Showing".
  const card = CHAT.slice(CHAT.indexOf("const card = () => ("));
  assert.ok(card.indexOf("CHAT_WORDS.people") < card.indexOf("<Facts") && card.indexOf("<Facts") < card.indexOf("CHAT_WORDS.threads"));
  assert.match(card, /trail=\{isCurrent\(t\(\)\) \? CHAT_WORDS\.showing : undefined\}/);
  assert.match(card, /current=\{isCurrent\(t\(\)\) \? "true" : undefined\}/);
  assert.equal(P.CHAT_WORDS.peopleHint, "A name here only labels them in this group. It does not let them message your assistant one to one.");
});

// ------------------------------------------------------------ Assistant 3: renames in place

test("Assistant 3 a contact's name and a group's title are renamed in place, never the owner's", () => {
  // What it sends is main's `renameArgs`: an emptied name, or the one it has, sends nothing (the hub keeps every contact named).
  assert.match(CHAT, /const args = renameArgs\(props\.contact, text, was\);\s*if \(!args\) return stopRename\(\);\s*const out = done\(await act\("assistant\.contact\.update", args\)/);
  assert.match(CHAT, /<Show when=\{contact\(\) && !owner\(\) && !blocked\(\)\}>/, "no pencil for the owner");
  assert.match(CHAT, /icon="i-edit"\s+label=\{CHAT_WORDS\.rename\}/);
  assert.match(CHAT, /<IconBtn icon="i-x" label=\{CHAT_WORDS\.cancel\} onClick=\{\(\) => stopRename\(\)\} \/>/);
  assert.match(CHAT, /e\.key === "Enter"[^\n]*props\.onSave/);
  assert.match(CHAT, /e\.key === "Escape"[^\n]*props\.onCancel/);
  // A refused save keeps the field and its words, and says the hub's reason.
  assert.match(CHAT, /if \(out\.ok\) stopRename\(\);\s*else setWhy\(out\.reason \|\| CHAT_WORDS\.nameRefused\);/);
  assert.match(CHAT, /<p class="ccwhy cctop" role="alert">/);
  // A member is named only where the hub keeps names (G44), and the owner never.
  assert.match(CHAT, /const can = \(\) => namesMembers\(contact\(\)\) && shownAs\(\) !== "You";/);
  assert.match(CHAT, /member_names: next/);
});

// ------------------------------------------------------------ K15: the style menus' second lines

test("K15 How it writes: each choice's sample under its name; As channel, {style} carries its sample; Instructions", () => {
  assert.match(STYLE, /export const NOT_IN_USE = "Not in use until it has words\.";/);
  assert.match(STYLE, /export const asChannel = \(inherits: Style \| null \| undefined\): string => `As channel, \$\{presetName\(inherits\?\.preset\)\}`;/);
  assert.match(STYLE, /<span class="pkn">\{asChannel\(props\.inherits\)\}<\/span>\s*<span class="sr">, <\/span>\s*<span class="styx">\{sampleOf\(props\.inherits\?\.preset\)\}<\/span>/);
  assert.match(STYLE, /<span class="pkn">\{p\.name\}<\/span>\s*<span class="sr">, <\/span>\s*<span class="styx">\{p\.example\}<\/span>/);
  assert.match(STYLE, /<span class="styk" aria-hidden="true">\s*Instructions\s*<\/span>/);
  assert.match(STYLE, /<Show when=\{!words\(\)\}>\s*<p class="styh" id=\{hintId\}>\s*\{NOT_IN_USE\}/);
  // The presets and their samples, as shipped (chat/chat.ts): Custom reads "Your own instructions".
  const chat = source("chat/chat.ts");
  for (const name of ["Texting", "Casual", "Direct", "Custom"]) assert.match(chat, new RegExp(`name: "${name}"`));
  assert.match(chat, /value: "custom", name: "Custom", example: "Your own instructions"/);
});

// ------------------------------------------------------------ the owner's conversation: only conversations, his own thread current (#32663)

test("#32663 a chat's threads are its conversations: never a helper, a handoff, a detached child, a routine's run or a settled one", () => {
  const own = "thr_own";
  const row = (id, extra = {}) => ({ id, state: "asleep", origin: { kind: "member" }, parent: null, ...extra });
  assert.equal(P.isConversationThread(row(own), own), true, "the owner's assistant thread");
  assert.equal(P.isConversationThread(row("thr_c", { origin: { kind: "channel", channel: "iMessage", contact: "ctc_noor" } }), own), true, "a conversation a channel began");
  assert.equal(P.isConversationThread(row("thr_h", { parent: { thread: own, as: "helper" } }), own), false, "a helper");
  assert.equal(P.isConversationThread(row("thr_ho", { origin: { kind: "thread", thread: own }, parent: { thread: own, as: "handoff" } }), own), false, "a handoff");
  assert.equal(P.isConversationThread(row("thr_d", { origin: { kind: "thread", thread: own } }), own), false, "a handoff whose parent went");
  assert.equal(P.isConversationThread(row("thr_r", { origin: { kind: "routine", routine: "rtn_1" } }), own), false, "a routine's run");
  assert.equal(P.isConversationThread(row("thr_a", { state: "archived" }), own), false, "a settled one");
  // The owner's own is kept whatever began it, never when settled or a routine's.
  assert.equal(P.isConversationThread(row(own, { origin: { kind: "thread", thread: "thr_x" }, parent: { thread: "thr_x", as: "handoff" } }), own), true);
  assert.equal(P.isConversationThread(row(own, { state: "archived" }), own), false);
  assert.equal(P.isConversationThread(row(own, { parent: { thread: "thr_x", as: "helper" } }), null), false, "no owner: no thread kept by its id");
  // The sheet filters through it, the owner's id handed in only for the owner.
  assert.match(CHAT, /if \(seen\.has\(str\(t\.id\)\) \|\| !isConversationThread\(t, mine\)\) return false;/);
  assert.match(CHAT, /const ownId = \(\) => \(owner\(\) \? str\(workspace\(\)\[0\]\?\.assistant_thread\) \|\| null : null\);/);
});

test("#33571 the owner's own messages sit at the end side and his assistant's at the start, as on his phone; anyone else's the other way", () => {
  const sent = (seq, contact) => ({ seq, at: seq, channel: "iMessage", contact, member: contact === null, messages: [`sent ${seq}`] });
  const came = (seq, from) => ({ seq, at: seq, block: seq, entry: { kind: "message", text: `said ${seq}`, from, mentions: [], via: "iMessage" } });
  const sides = (chat, from, contact) => {
    const parts = P.partsOf(read([came(1, from), { seq: 2, at: 2, block: 0, turn: { mark: "started", harness: "h", model: "m" } }]), chat, [sent(3, contact)], true, 3, []);
    return parts.map((p) => (p.kind === "wk" ? `wk:${p.side}` : `${p.who}:${p.side}`));
  };
  const owner = { channel: "iMessage", contact: "ctc_owner", owner: true };
  const noor = { channel: "iMessage", contact: "ctc_noor", owner: false };
  assert.deepEqual(sides(owner, { kind: "member", member: "mem_x" }, null), ["person:out", "assistant:in", "wk:in"]);
  assert.deepEqual(sides(noor, { kind: "contact", contact: "ctc_noor" }, "ctc_noor"), ["person:in", "assistant:out", "wk:out"]);
});

test("#33571 R2 a conversation's feed asks for its sends again when a thread it began moves: their newest rev held, by starter, in one pass", () => {
  const own = "thr_own";
  const t = (id, rev, extra = {}) => ({ id, rev, state: "asleep", origin: { kind: "member" }, ...extra });
  const rows = [
    t(own, 50),
    t("thr_h", 61, { parent: { thread: own, as: "helper" } }),
    t("thr_ho", 63, { parent: { thread: own, as: "handoff" }, origin: { kind: "thread", thread: own } }),
    t("thr_d", 62, { origin: { kind: "thread", thread: own } }),
    t("thr_hh", 70, { parent: { thread: "thr_h", as: "helper" } }),
    // Never the conversation's: a routine's run, a project's thread, a session with an agent, another's helper.
    t("thr_r", 90, { parent: { thread: own, as: "helper" }, origin: { kind: "routine", routine: "rtn_1" } }),
    t("thr_p", 91, { parent: { thread: own, as: "helper" }, project: "prj_x" }),
    t("thr_ag", 92, { parent: { thread: own, as: "helper" }, assistant: { contact_id: "ctc_noor", agent: true } }),
    t("thr_x", 93, { parent: { thread: "thr_other", as: "helper" } }),
    // One whose parent is another, though delegated from it: the parent's (the starter reads the parent first).
    t("thr_e", 94, { parent: { thread: "thr_other", as: "helper" }, origin: { kind: "thread", thread: own } }),
  ];
  assert.equal(P.startedRev(rows, own, own), 70, "its helper's helper is the newest");
  assert.equal(P.startedRev(rows, "thr_h", own), 70);
  assert.equal(P.startedRev(rows, "thr_hh", own), 0, "none it began");
  assert.equal(P.startedRev([], own, own), 0);
  // The owner's own assistant thread is never another's sub-thread, whatever stamped it so; a loop ends.
  assert.equal(P.startedRev([t(own, 99, { parent: { thread: "thr_h", as: "handoff" } }), t("thr_h", 5, { parent: { thread: own, as: "helper" } })], "thr_h", own), 0);
  assert.equal(P.startedRev([t("thr_a", 5, { parent: { thread: "thr_b", as: "helper" } }), t("thr_b", 6, { parent: { thread: "thr_a", as: "helper" } })], "thr_a", null), 6);
  // The sheet hands each feed the threads it began among its tagged rows, the owner's id with them; the feed's key holds it.
  assert.match(CHAT, /startedRev=\{startedRev\(tagged\(\), str\(t\(\)\.id\), ownId\(\)\)\}/);
  assert.match(CHAT, /\$\{endedSince\(\)\}\\u0001\$\{Number\(props\.startedRev \?\? 0\)\}/);
});

test("#32663 Full thread, Showing and Find are the thread the conversation goes on in: the owner's assistant thread, never a newer one", () => {
  assert.match(CHAT, /const current = \(\) => \(owner\(\) && own\(\) && own\(\)!\.state !== "archived" \? \(mineHeld\(\) \?\? own\(\)!\) : newest\(\)\);/);
  assert.match(CHAT, /<Show when=\{current\(\)\}>\s*<Btn aria-label=\{`Full thread, \$\{name\(\)\}`\} onClick=\{\(\) => open\(current\(\)\)\}>/);
  assert.match(CHAT, /thread: \(\) => str\(current\(\)\?\.id\) \|\| null,/);
  assert.doesNotMatch(CHAT, /open\(newest\(\)\)|=== newest\(\)/, "never the newest where the owner's is current");
  // His thread is always among those drawn, however many newer ones there are.
  assert.match(CHAT, /return threads\(\)\.filter\(\(t, i\) => i >= from \|\| t === mine\);/);
});

test("#32663 the empty-chat line never stands while older threads or pieces are still to read; #38756 they load by themselves", () => {
  assert.match(CHAT, /const hasEarlier = \(\) => threads\(\)\.length > visible\(\)\.length \|\| hubEarlier\(\) \|\| piecesEarlier\(\);/);
  assert.match(CHAT, /<Show when=\{\(threads\(\)\.length === 0 \|\| quiet\(\)\) && !hasEarlier\(\)\}>\s*<p class="emp">/);
  // A load reads the shown threads' older pieces first, then older threads; never two at once.
  assert.match(CHAT, /const earlier = \(\) => \{\s*if \(loadingEarlier\(\) \|\| !hasEarlier\(\)\) return;/);
  assert.match(CHAT, /if \(piecesEarlier\(\)\) \{[\s\S]{0,240}if \(p\?\.hasMore && !p\.loading\) p\.more\(\);[\s\S]{0,80}\} else \{/);
  // Loading while a page, a shown thread's older pieces, or a thread just shown is still landing.
  assert.match(CHAT, /const feedsPending = \(\) => lineOpen\(\) && visible\(\)\.some\(\(t\) => !\(str\(t\.id\) in feeds\(\)\)\);/);
  assert.match(CHAT, /const loadingEarlier = \(\) => contactPage\.state\(\)\.loading \|\| reading\(\) \|\| pageArriving\(\) \|\| piecesLoading\(\) \|\| feedsPending\(\);/);
  // Said quietly while a load the chat began is under way, never a control; Try again only where the hub's page, the
  // next step, failed (#38756 Step 4: P2-2, M2).
  assert.match(CHAT, /<Show when=\{earlierActive\(\) && loadingEarlier\(\) && !showErr\(\)\}>\s*<p class="cc-more">\s*Loading earlier…\s*<\/p>/);
  assert.match(CHAT, /<div class="cc-hud" role="status" aria-live="polite" data-find-skip="">/, "one live region that stays (#38756 R2-4)");
  assert.match(CHAT, /const hubNext = \(\) => !piecesEarlier\(\) && threads\(\)\.length <= visible\(\)\.length && hubEarlier\(\);/);
  assert.match(CHAT, /const showErr = \(\) => !!earlierError\(\) && hubNext\(\) && nearTop\(\);/);
  assert.match(CHAT, /Couldn’t load earlier messages/);
  assert.match(CHAT, /const canAuto = \(\) => hasEarlier\(\) && !loadingEarlier\(\) && lineOpen\(\) && !\(earlierError\(\) && hubNext\(\)\);/);
  assert.match(CHAT, /keepScroll\(el, \{ canLoad: \(\) => untrack\(canAuto\), load: \(\) => untrack\(earlier\), onNearTop: setNearTop \}\)/);
  assert.match(CHAT, /<ThreadFeed thread=\{t\(\)\} chat=\{chat\(\)\} report=\{report\} onPager=\{onPager\}(?: startedRev=\{[^}]*\})? \/>/);
});

test("#32663 a feed reads back older pieces by itself while its window holds nothing said here, at most six pages", () => {
  assert.equal(P.MAX_AUTO_PAGES, 6);
  const w = (extra = {}) => ({ pieces: [1], more: true, loading: false, after: 400, ...extra });
  const base = { msgs: 0, lineOpen: true, paged: 0, askedAt: null };
  assert.equal(P.autoPaging({ ...base, window: w() }), true, "nothing said here, older pieces to read");
  assert.equal(P.autoPaging({ ...base, window: w(), msgs: 1 }), false, "a message here: what it holds is shown");
  assert.equal(P.autoPaging({ ...base, window: w({ more: false }) }), false, "the thread's start is held");
  assert.equal(P.autoPaging({ ...base, window: w(), lineOpen: false }), false, "offline: nothing can be read");
  assert.equal(P.autoPaging({ ...base, window: w({ failed: "gone" }) }), false);
  assert.equal(P.autoPaging({ ...base, window: w({ detached: true }) }), false, "a window jumped to is the member's");
  assert.equal(P.autoPaging({ ...base, window: null }), false);
  assert.equal(P.autoPaging({ ...base, window: w(), paged: 6 }), false, "the cap: Show earlier reads on");
  assert.equal(P.autoPaging({ ...base, window: w({ loading: true }), paged: 6 }), true, "the last page still out");
  assert.equal(P.autoPaging({ ...base, window: w(), paged: 6, askedAt: 400 }), true, "asked at this start, not come yet");
  assert.equal(P.autoPaging({ ...base, window: w({ after: 200 }), paged: 6, askedAt: 400 }), false, "come: the window moved on");
  // Show earlier reads on for one more message than it holds, at most MAX_AUTO_PAGES more pages a press.
  assert.equal(P.autoPaging({ ...base, window: w(), msgs: 1, targetMsgs: 2, paged: 6, limit: 12 }), true, "a press under messages drawn");
  assert.equal(P.autoPaging({ ...base, window: w(), msgs: 2, targetMsgs: 2, paged: 7, limit: 12 }), false, "one more came");
  assert.equal(P.autoPaging({ ...base, window: w(), msgs: 0, targetMsgs: 1, paged: 12, limit: 12 }), false, "the press's pages spent");
  // While it reads back, the sheet is not told it holds nothing; once shown, what it showed stays.
  const ready = { window: w(), parts: 0, lineOpen: true, sentSettled: true };
  assert.equal(P.feedReady({ ...ready }), true);
  assert.equal(P.feedReady({ ...ready, autoPaging: true }), false);
  assert.equal(P.feedReady({ ...ready, autoPaging: true, shown: true }), true);
});

test("#32663 Approved's last line of a contact is never a helper's or a handoff's, unless it is the owner's own thread", () => {
  const data = source("assistant/data.ts");
  assert.match(data, /const mine = !!own && str\(t\.id\) === own;\s*if \(tag\.agent === true \|\| str\(o\.kind\) === "routine" \|\| \(!mine && \(!!t\.parent \|\| str\(o\.kind\) === "thread"\)\)\) continue;/);
});
