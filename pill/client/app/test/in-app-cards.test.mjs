// pill.link cards in the app (PC-3, `architecture/pill-link-cards` §4): what the hub says of a card read into what the
// chat draws (its view, its content, the In-app feed's card messages); the six quick cards' figures worked out as the
// hub's own templates work them (`crates/hub/src/cards/templates.rs`: grouped, money, the change's sign, a compare's best
// pick, a timeline's current step, a breakdown's shares and colours); what a card and a ledger row say of their link;
// the share sheet's arguments; the mini-app frame's messages and its sandbox. Pure modules are run; the wiring is read
// as source.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"));
const TIMES = { "../times": "const hm = (at) => { const d = new Date(at); return String(d.getHours()).padStart(2, '0') + ':' + String(d.getMinutes()).padStart(2, '0'); };" };

const VIEW = {
  id: "crd_01JD0000000000000000000001",
  url: "https://pill.link/c/hub/tok/",
  version: 3,
  kind: "structured",
  subkind: "stat",
  title: "Weight",
  visibility: "public_link",
  og_mode: "rich",
  password: true,
  status: "active",
  created_at: 1,
  updated_at: 2,
  expires_at: 1_000 + 6 * 86_400_000 + 5,
};

/** One stand-in for the sync module, under both names it is imported by (`features.ts` reads the line too). */
const sameSync = (code) => ({ "../sync": code, "./sync": code });

test("a card's view is read as the hub says it, never more: an id that is no card's is nothing", async () => {
  const { readView } = await load("chat/cards");
  const v = readView(VIEW);
  assert.equal(v.id, VIEW.id);
  assert.equal(v.password, true);
  assert.equal(v.visibility, "public_link");
  assert.equal(v.project, null);
  assert.equal(readView({ ...VIEW, id: "att_01JD0000000000000000000001" }), null);
  assert.equal(readView(null), null);
  const odd = readView({ id: VIEW.id, kind: "weird", status: "weird", visibility: "weird" });
  assert.deepEqual([odd.kind, odd.status, odd.visibility, odd.url], ["structured", "active", "in_app_only", null]);
});

test("each kind's content is read whole: a template's data, a mini-app's page, a preview's table, page or picture", async () => {
  const { readContent } = await load("chat/cards");
  const s = readContent({ kind: "structured", template: "stat", title: "Weight", data: { value: 81.4 } });
  assert.deepEqual([s.template, s.data.value, s.subtitle], ["stat", 81.4, ""]);
  const m = readContent({ kind: "interactive_html", title: "Poll", page: "<p>hi</p>" });
  assert.equal(m.kit, false);
  assert.deepEqual([1, 2, "1", true].map((kit) => readContent({ kind: "interactive_html", title: "Loan", page: "<p>hi</p>", kit }).kit), [true, false, false, false]);
  assert.equal(m.page, "<p>hi</p>");
  const t = readContent({ kind: "preview", preview: "accounting", title: "Q3", table: { columns: ["Line", "AED"], rows: [["Revenue", 128400]], total: 1 } });
  assert.deepEqual(t.table, { columns: ["Line", "AED"], rows: [["Revenue", 128400]], total: 1 });
  const p = readContent({ kind: "preview", preview: "image", title: "Site", picture: "data:image/png;base64,AA", source: { kind: "attachment", attachment: "att_x" }, media_type: "image/png", size: 4 });
  assert.equal(p.picture, "data:image/png;base64,AA");
  assert.deepEqual(p.source, { kind: "attachment", attachment: "att_x" });
  // Only a picture given inline is drawn: never a URL the page would fetch.
  assert.equal(readContent({ kind: "preview", preview: "image", title: "x", picture: "https://example.com/a.png" }).picture, null);
  assert.equal(readContent({ kind: "nope" }), null);
});

test("the In-app feed carries a card as its own message; a quote of it says its title", async () => {
  const { readFeed, quoteOf } = await load("chat/inApp", TIMES);
  const feed = readFeed({
    messages: [
      { message_id: "m1", side: "in", text: "", attachments: [], at: 5, card: { id: VIEW.id, title: "Weight as sent", view: VIEW } },
      { message_id: "m2", side: "in", text: "Here", attachments: [], at: 4, card: { id: "not-a-card" } },
    ],
  });
  const [words, card] = feed.messages;
  assert.equal(words.card, undefined, "no card for an id that is none");
  assert.equal(card.card.id, VIEW.id);
  assert.equal(card.card.view.version, 3);
  assert.equal(quoteOf(card), "Weight");
  assert.equal(quoteOf({ ...card, card: { id: VIEW.id, title: "Weight as sent", view: null, gone: false } }), "Weight as sent");
});

test("the Share sheet mutes the expiry choices not taken by the segment's own state (a radio's aria-checked), never the chosen one", () => {
  const css = source("design/cards.css");
  assert.match(css, /\.iac-share \.u-seg > button:not\(\[aria-checked="true"\]\) \{\s*color: var\(--u-text-2\);/);
  assert.doesNotMatch(css, /\.iac-share[^{]*aria-pressed/, "a segment says aria-checked (@ui-sdk's radio), never aria-pressed: that would match all four");
  assert.match(source("design/unified.css"), /\.u-seg > button\[aria-checked="true"\]/, "the chosen one's ink, the kit's");
});

test("a card's message has no words yet is never blank: it is laid out and counted unread, whatever its title", async () => {
  const { readFeed, blank, layout, unreadOf } = await load("chat/inApp", TIMES);
  const feed = readFeed({
    messages: [
      { message_id: "m1", side: "in", text: "", attachments: [], at: 5, card: { id: VIEW.id, title: "", view: VIEW } },
      { message_id: "m2", side: "in", text: " ", attachments: [], at: 6 },
    ],
  });
  const [card, empty] = feed.messages;
  assert.equal(blank(card), false, "a card alone is drawn");
  assert.equal(blank(empty), true, "words that say nothing still are blank");
  const drawn = layout({ ...feed, typing: false }, 10).flatMap((l) => (l.kind === "run" ? l.bubbles.map((b) => b.message.message_id) : []));
  assert.deepEqual(drawn, ["m1"], "the card's bubble is laid out, the blank one is not");
  assert.equal(unreadOf(feed.messages, 0), 1, "and counted unread");
});

test("figures read as the templates write them: grouped, money by its sign or code, the true minus", async () => {
  const { grouped, money, sign, decimalsOf } = await load("chat/cards");
  // The hub's `grouped`: 0 decimals from 1,000 up, 2 from 1 up, 4 below; a negative zero is never "-0".
  assert.equal(grouped(1234567.891), "1,234,568");
  assert.equal(grouped(81.4), "81.40");
  assert.equal(grouped(0.123456), "0.1235");
  assert.equal(grouped(-0.00001, 2), "0.00");
  assert.equal(grouped(-1250.5, 1), "-1,250.5");
  assert.equal(money(1250, "USD"), "$1,250");
  assert.equal(money(1250, "AED"), "AED 1,250");
  assert.equal(money(3.5, null, 1), "3.5");
  assert.equal(sign(-1), "\u2212");
  assert.equal(sign(0), "+");
  assert.equal(decimalsOf({ decimals: 2 }), 2);
  assert.equal(decimalsOf({ decimals: 9 }), null);
});

test("price: ranges in the templates' order, the change from `prev` (else the first point), the one asked for on", async () => {
  const { priceModel } = await load("chat/cards");
  const m = priceModel({ value: 110, currency: "USD", range: "1D", series: { "1Y": { points: [[1, 50], [2, 100]] }, "1D": { points: [[1, 100], [2, 105]], prev: 100 } } });
  assert.deepEqual(m.ranges.map((r) => r.name), ["1D", "1Y"]);
  assert.equal(m.on, 0);
  assert.equal(m.ranges[0].change, 10);
  assert.equal(m.ranges[0].pct.toFixed(2), "10.00");
  assert.equal(m.ranges[1].pct.toFixed(2), "120.00");
  assert.deepEqual(m.ranges[0].pts.at(-1), [3, 110], "the line ends at the value");
  assert.equal(m.big.text, "$110.00");
  assert.equal(priceModel({ value: 1, series: { "1M": [[1, 2]] }, range: "nope" }).on, 0);
});

test("stat: a number's change with its sign to one place, a worded change as written; a currency's code apart", async () => {
  const { statModel } = await load("chat/cards");
  const m = statModel({ value: 81.4, unit: "kg", change: -1.24, change_note: "vs last month", points: [1, 2, 3], stats: [{ label: "Low", value: "80.1" }] });
  assert.deepEqual([m.big.text, m.big.unit, m.change, m.up, m.pts.length], ["81.40", "kg", "\u22121.2%", false, 3]);
  assert.deepEqual(statModel({ value: 5, change: "steady" }).up, null);
  const aed = statModel({ value: 12500, currency: "AED" });
  assert.deepEqual([aed.big.code, aed.big.text], ["AED", "12,500"]);
});

test("compare: the best pick by index, by name, or by a field (min unless max), as qcard picks it", async () => {
  const { compareModel, looseNumber } = await load("chat/cards");
  const options = [
    { name: "Flat A", values: { Rent: "AED 9,500", Size: "80 m2" } },
    { name: "Flat B", values: { Rent: "AED 8,200", Size: "70 m2" } },
    { name: "Flat C", values: { Rent: "AED 8,900" } },
  ];
  assert.equal(compareModel({ options, best_by: "Rent" }).best, 1);
  assert.equal(compareModel({ options, best_by: "Rent", best_dir: "max" }).best, 0);
  assert.equal(compareModel({ options, best: "Flat C" }).best, 2);
  assert.equal(compareModel({ options, best: 7 }).best, null);
  const m = compareModel({ options, best: 1 });
  assert.deepEqual([m.headline, m.verdict, m.fields], ["Flat B", "Best of 3", ["Rent", "Size"]]);
  assert.equal(compareModel({ options }).headline, "3 options");
  assert.equal(looseNumber("$1,250"), 1250);
  assert.equal(looseNumber("AED 9,500"), 9500);
});

test("list, timeline: a checklist's count, the current step (`now`, else the first not done), done before it", async () => {
  const { listModel, timelineModel } = await load("chat/cards");
  const l = listModel({ items: ["Milk", { text: "Eggs", done: true }, { text: "Bread", value: "AED 6" }] });
  assert.deepEqual([l.check, l.done, l.headline, l.sub], [true, 1, "1 of 3", "done"]);
  assert.deepEqual([listModel({ items: ["a", "b"] }).headline, listModel({ items: ["a"] }, "groceries").sub], ["2", "groceries"]);
  const t = timelineModel({ events: [{ when: "Mon", text: "Ordered" }, { when: "Tue", text: "Shipped" }, { when: "Thu", text: "Delivered" }] });
  assert.deepEqual([t.now, t.headline, t.when, t.events.map((e) => e.state)], [0, "Ordered", "Mon", ["now", "", ""]]);
  const u = timelineModel({ events: [{ text: "A", state: "done" }, { text: "B", state: "done" }, { text: "C" }] });
  assert.deepEqual([u.now, u.events.map((e) => e.state)], [2, ["done", "done", "now"]]);
  assert.equal(timelineModel({ events: [{ text: "A", state: "now" }], big: "On its way" }).headline, "On its way");
});

test("breakdown: sorted unless told, shares of the sum, bars of the largest, the palette in order with no orange", async () => {
  const { breakdownModel, PALETTE, donutArcs } = await load("chat/cards");
  const m = breakdownModel({ currency: "USD", items: [{ label: "Food", value: 25 }, { label: "Rent", value: 75, colour: "#123456" }] });
  assert.deepEqual(m.items.map((i) => [i.label, Math.round(i.share), Math.round(i.bar), i.colour, i.shown]), [
    ["Rent", 75, 100, "#123456", "$75.00"],
    ["Food", 25, 33, PALETTE[1], "$25.00"],
  ]);
  assert.equal(m.big.text, "$100.00");
  assert.deepEqual(breakdownModel({ sort: false, items: [{ label: "a", value: 1 }, { label: "b", value: 2 }] }).items.map((i) => i.label), ["a", "b"]);
  assert.equal(breakdownModel({ items: [{ label: "x", value: -1 }] }).items.length, 0, "a negative part is none");
  // No orange: a colour of hue 15 to 45 degrees is only a grey (saturation under a fifth).
  const hsv = (hex) => {
    const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);
    const max = Math.max(r, g, b);
    const d = max - Math.min(r, g, b);
    if (d === 0) return { h: null, s: 0 };
    const h = max === r ? ((g - b) / d) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
    return { h: (h * 60 + 360) % 360, s: d / max };
  };
  // R1 M7: an orange an agent gives a part is never drawn: the palette's colour stands in.
  const { orange } = await load("chat/cards");
  assert.deepEqual(["#f97316", "#FF8C00", "#f90", "#ea580c"].map(orange), [true, true, true, true]);
  assert.deepEqual(["#3E6A8A", "#6B665E", "#9A948A", "#123456", "#ff0000"].map(orange), [false, false, false, false, false]);
  const tinted = breakdownModel({ items: [{ label: "A", value: 2, colour: "#f97316" }, { label: "B", value: 1, color: "#22894B" }] });
  assert.deepEqual(tinted.items.map((i) => i.colour), [PALETTE[0], "#22894B"]);
  for (const c of PALETTE) {
    const { h, s } = hsv(c);
    assert.ok(h === null || h < 15 || h > 45 || s < 0.2, `${c} is no orange (hue ${h}, saturation ${s})`);
  }
  assert.equal(donutArcs([{ share: 100, colour: "#000" }], 60, 46).length, 1, "a whole circle is one arc");
});

test("what a card and a ledger row say: how long a link has left, live links first; a card says nothing of being in-app", async () => {
  const { typeWord, expiryWord, linkNote, ledgerOrder, live } = await load("chat/cards");
  const at = 1_800_000_000_000;
  const link = { visibility: "public_link", status: "active", expires_at: at + 6 * 86_400_000 };
  assert.equal(linkNote({ ...link, visibility: "in_app_only", expires_at: null }, at), "", "kept in the app: the quiet default");
  assert.equal(linkNote(link, at), "", "days to go: the ledger's to say");
  assert.equal(linkNote({ ...link, expires_at: null }, at), "", "no expiry");
  assert.equal(linkNote({ ...link, expires_at: at + 5 * 3_600_000 }, at), "5h left", "ends within a day");
  assert.equal(linkNote({ ...link, expires_at: at + 60_000 }, at), "Under 1h");
  assert.equal(linkNote({ ...link, expires_at: at }, at), "Link expired");
  assert.equal(linkNote({ ...link, status: "expired" }, at), "Link expired");
  assert.equal(linkNote({ ...link, status: "revoked" }, at), "", "revoked: the card's own line says it");
  assert.deepEqual(
    [
      typeWord({ kind: "structured", subkind: "breakdown" }),
      typeWord({ kind: "interactive_html", subkind: null }),
      typeWord({ kind: "preview", subkind: "accounting" }),
      typeWord({ kind: "preview", subkind: "website" }),
    ],
    ["Breakdown", "Mini-app", "Report", "Website"],
  );
  const now = 1_000;
  assert.equal(expiryWord(VIEW, now), "6d left");
  assert.equal(expiryWord({ status: "active", expires_at: now + 5 * 3_600_000 }, now), "5h left");
  assert.equal(expiryWord({ status: "active", expires_at: now + 60_000 }, now), "Under 1h");
  assert.equal(expiryWord({ status: "active", expires_at: null }, now), "No expiry");
  assert.equal(expiryWord({ status: "active", expires_at: now }, now), "Expired");
  assert.equal(expiryWord({ status: "revoked", expires_at: null }, now), "Revoked");
  assert.equal(live({ status: "active", expires_at: now - 1 }, now), false);
  const a = { ...VIEW, id: "crd_a", expires_at: now + 9 * 86_400_000, updated_at: 5 };
  const b = { ...VIEW, id: "crd_b", expires_at: now + 1 * 86_400_000, updated_at: 4 };
  const c = { ...VIEW, id: "crd_c", expires_at: null, updated_at: 9 };
  const d = { ...VIEW, id: "crd_d", status: "revoked", updated_at: 99 };
  assert.deepEqual(ledgerOrder([a, d, c, b], now).map((v) => v.id), ["crd_b", "crd_a", "crd_c", "crd_d"]);
});

test("share as pill.link: seven days unless picked, no expiry said so, a password only when given and long enough", async () => {
  const { shareArgs, passwordTrouble, EXPIRY_CHOICES } = await load("chat/cards");
  assert.deepEqual(EXPIRY_CHOICES.map((c) => c.days), [1, 7, 30, 0]);
  assert.deepEqual(shareArgs("crd_a", 7, "", false), { card: "crd_a", hide_preview_metadata: false, expires_in_days: 7 });
  assert.deepEqual(shareArgs("crd_a", 0, "sesame!", true), { card: "crd_a", hide_preview_metadata: true, no_expiry: true, password: "sesame!" });
  // R1 P2-2: a password always hides the preview, said so whatever the switch says; the sheet starts as the card is.
  assert.equal(shareArgs("crd_a", 7, "sesame!", false).hide_preview_metadata, true);
  assert.equal(shareArgs("crd_a", 7, "   ", false).hide_preview_metadata, false, "blank is no password");
  assert.equal("password" in shareArgs("crd_a", 7, "       ", false), false, "nor sent as one (R2 nit)");
  const sheet = source("chat/InAppCard.tsx");
  assert.match(sheet, /createSignal\(props\.view\.og_mode === "minimal"/);
  assert.match(sheet, /setHide\(props\.view\.og_mode === "minimal"\)/);
  assert.doesNotMatch(sheet, /setHide\(false\)/);
  assert.equal(passwordTrouble(""), "");
  assert.equal(passwordTrouble("12345"), "At least 6 characters");
  assert.equal(passwordTrouble("123456"), "");
  assert.equal(passwordTrouble("x".repeat(257)), "At most 256 characters");
  assert.equal(passwordTrouble("       "), "Not only spaces", "spaces alone are no password: said, never sent unguarded");
});

test("a mini-app's frame posts only an action (a JSON object) or its height; it runs sandboxed with no origin of the app's", async () => {
  const { readFrameMessage, inlineHeight, FRAME_SANDBOX } = await load("chat/cards");
  assert.deepEqual(readFrameMessage({ pillCard: "action", payload: { choice: "yes" } }), { kind: "action", payload: { choice: "yes" } });
  assert.equal(readFrameMessage({ pillCard: "action", payload: [1] }), null);
  assert.equal(readFrameMessage({ pillCard: "action", payload: "x" }), null);
  assert.deepEqual(readFrameMessage({ pillCard: "size", height: 480 }), { kind: "size", height: 480 });
  assert.equal(readFrameMessage({ type: "other" }), null);
  assert.deepEqual([inlineHeight(null), inlineHeight(40), inlineHeight(900), inlineHeight(260)], [220, 120, 320, 260]);
  assert.equal(FRAME_SANDBOX, "allow-scripts allow-forms");
  const card = source("chat/InAppCard.tsx");
  assert.match(card, /sandbox=\{FRAME_SANDBOX\}/);
  // R1 P1-1: never srcdoc (it takes the app's own policy, which runs no inline script): the app's sandbox host page on
  // a channel of its own, handed the page once it is ready, emptied when the bubble goes.
  assert.doesNotMatch(card, /\bsrcdoc=/, "no srcdoc frame");
  assert.match(card, /src=\{frameSrc\(m\.channel\)\}/);
  assert.match(card, /const face = props\.kit \? sansFont\(\) : null;\s*const page = face \? \(\) => face\.then\(\(rule\) => oneScheme\(afterPolicy\(afterKit\(m\.page, \(css = untrack\(theme\)\)\), rule\)\)\) : oneScheme\(m\.page\);\s*(?:\/\/[^\n]*\s*)*unhand = handDoc\(el, m\.channel, page, window/, "a page of the card kit's with the app's typeface and the theme there is as its frame loads, any other as it came, each held to its frame's scheme");
  assert.match(card, /emptyFrame\(frame\)/);
  assert.match(card, /e\.source !== frame\.contentWindow/, "a message is heard only from its own frame");
  // R2 M3/M4: a frame stays for the same page (held by its text), and frames load as they near the view.
  assert.match(card, /createMemo\(\(\) => props\.page, \{ equals: \(a, b\) => a === b \}\)/);
  assert.match(card, /channel: channel\(\) \}\)\)/);
  assert.match(card, /loading="lazy"/);
  assert.equal(card.match(/A mini-app's page, or a website's, in a sandboxed frame/g)?.length, 1, "one JSDoc");
  assert.doesNotMatch(card, /allow-same-origin|allow-top-navigation|allow-popups/);
  const { frameSrc } = await load("shell/sandboxFrame");
  assert.equal(frameSrc("0123456789abcdef01234567"), "/sandbox/frame.html#0123456789abcdef01234567");
});

test("wired: the chat draws a card message; Project settings and the Assistant's Sharing page show the switch and the ledger", () => {
  const chat = source("chat/InAppChat.tsx");
  assert.match(chat, /<InAppCard card=\{c\(\)\} thread=\{feed\(\)\.thread\} onLoad=\{settled\} \/>/);
  const project = source("settings/ProjectParts.tsx");
  assert.match(project, /<Part id="pj-sh" title="Sharing">/, "a project's Sharing section");
  assert.match(project, /save\("card\.set_public_links", \{ project: id\(\), allow: on \}\)/);
  assert.match(project, /<ActiveLinks scope=\{\{ project: id\(\) \}\}/);
  const lines = source("assistant/Lines.tsx");
  assert.match(lines, /act\("card\.set_public_links", \{ allow: v \}\)/, "the Assistant's: no project");
  assert.match(lines, /<ActiveLinks scope=\{\{ assistant: true \}\}/);
  assert.match(lines, /<Match when=\{props\.sel === SHARING_SEL && cardsOnHub\(\)\}>/);
  const data = source("chat/cardsData.ts");
  for (const read of ["cards.get", "cards.list", "cards.share", "cards.revoke", "cards.action"]) assert.match(data, new RegExp(`read\\("${read.replace(".", "\\.")}"`), read);
  // The strip: Expand, Share or Copy link, a lock when a password guards it, Revoke; zero status dots, zero orange.
  const card = source("chat/InAppCard.tsx");
  for (const words of [">Expand<", ">Copy link<", ">Share<", ">Revoke<", "Share as pill.link", "Copy link, password required"]) assert.ok(card.includes(words), words);
  // The owner's word on it (ask_01MADHHEGA4CB1K6J174MT4Z4F): no metadata on a card. No in-app badge, no type word drawn
  // (its name for a screen reader alone), no media type, and the current step or the pick never said twice.
  assert.doesNotMatch(card, /In-app only|iac-card-k|iac-chip|media_type|>Now</);
  assert.equal((card.match(/typeWord\(/g) ?? []).length, 1, "the type in the card's accessible name alone");
  assert.match(card, /aria-label=\{labelled\(view\(\) \? typeWord\(view\(\)!\) : "Card", title\(\)\)\}/);
  assert.doesNotMatch(card, /class="iac-q"/, "never the reply quote's class (in-app.css)");
  const css = source("design/cards.css");
  // The kit's reset (`:is(.u-page, .u-sheet, .u-kit) :is(p, ...)`) outweighs one class: a card's paragraphs are held under the card.
  for (const sel of [".iac-card .iac-card-cap {", ".iac-card .iac-card-gone {", ".iac-card .iac-more {", ".shl .shl-empty {"]) assert.ok(css.includes(sel), sel);
  assert.doesNotMatch(css, /(^|\n)\.iac-q \{/, "never the reply quote's class");
  assert.doesNotMatch(css.replace(/\/\*[\s\S]*?\*\//g, ""), /\.iac-chip\b/, "never the composer's attached files' class (in-app.css): its 40px chip took a card's 22");
  assert.doesNotMatch(css, /#(?:f97316|fb923c|ff7a00|ff8c00|ffa500|f59e0b|ea580c)\b/i, "no orange");
  assert.doesNotMatch(css, /status-dot|\.dot\b/, "no status dots");
  assert.match(source("design/late.ts"), /import "\.\/cards\.css";/, "with every later screen (`kit/later.tsx`)");
});

test("the ledger's counts are the hub's, whatever its list's limit cut; an older hub's list is counted as it came (R1 P2-3)", async () => {
  const { readListed } = await load("chat/cardsData", sameSync("const read = () => { throw new Error('no hub'); }; const lineDown = () => false; const status = () => null;"));
  const live = { ...VIEW, id: "crd_01JD0000000000000000000002", expires_at: Date.now() + 86_400_000 };
  const out = readListed({ cards: [live], counts: { open: 1, ended: 205 }, relay: true });
  assert.deepEqual([out.cards.length, out.counts, out.relay], [1, { open: 1, ended: 205 }, true]);
  const older = readListed({ cards: [live, { ...live, id: "crd_01JD0000000000000000000003", status: "revoked" }], relay: false });
  assert.deepEqual([older.counts, older.relay], [{ open: 1, ended: 1 }, false]);
  const ledger = source("chat/SharedLinks.tsx");
  assert.match(ledger, /<span class="shl-n num">\{counts\(\)\.open\}<\/span>/);
  assert.doesNotMatch(ledger, /typeWord|iac-chip/, "a row is its title, its lock and its time left");
  assert.match(ledger, /<Show when=\{v\(\)\.url\}>/, "no Copy without a link (R1 P2-4)");
  const strip = source("chat/InAppCard.tsx");
  assert.match(strip, /<Show when=\{props\.view\.url\} fallback=\{<span class="iac-card-n">pill\.link off<\/span>\}>/, "no Copy link without a link (R1 P2-4)");
  assert.match(strip, /if \(!out\.view\.url\) toast\("Shared · pill\.link is off on this hub"\)/, "never 'link copied' without a link");
  assert.match(strip, /"Card removed"/, "an in-app card revoked is no link turned off (R1 M4)");
});

const CARDS = "feat:pill_link_cards";
/** `cardsData` on a line whose welcome lists `features` (null: not welcomed yet), and every read it sent. */
async function onLine(features) {
  const line = (globalThis.__cardsLine = { status: features && { features }, reads: [] });
  const sync = "const read = async (name, args) => { globalThis.__cardsLine.reads.push(name); return globalThis.__cardsLine.answer?.(name, args) ?? {}; }; const lineDown = () => false; const status = () => globalThis.__cardsLine.status;";
  return { D: await load("chat/cardsData", sameSync(sync)), line };
}

test("cards are on only where the hub's welcome names them: never before it, nor on a hub that names other features alone", async () => {
  const { D, line } = await onLine(null);
  const at = (status) => ((line.status = status), [D.cardsFeatureState(), D.cardsOnHub()]);
  // No welcome yet (a cold start, or offline from the kept copy): not known, which is neither on nor off.
  for (const s of [null, undefined, {}, { features: undefined }]) assert.deepEqual(at(s), ["unknown", false], JSON.stringify(s));
  for (const s of [{ features: [] }, { features: ["binary_bytes", "binary_files", "catch_up_parts", "notifications_v1"] }, { features: ["pill_link_cards", "feat:pill_link_cards_v2", "feat:inbox_history"] }]) {
    assert.deepEqual(at(s), ["off", false], JSON.stringify(s));
  }
  for (const s of [{ features: [CARDS] }, { features: ["binary_bytes", CARDS] }]) assert.deepEqual(at(s), ["on", true], JSON.stringify(s));
  // A stand-in is on before any welcome.
  D.standInCards({ cards: [] });
  assert.deepEqual(at(null), ["on", true]);
  D.standInCards(null);
  assert.deepEqual(line.reads, [], "asked nothing to know it");
});

test("a hub with cards off is never sent a cards read: not to ask whether it has them, nor by any helper", async () => {
  const id = VIEW.id;
  for (const features of [null, [], ["binary_bytes", "binary_files"]]) {
    const { D, line } = await onLine(features);
    assert.equal(D.cardsOnHub(), false);
    const calls = {
      getCard: () => D.getCard(id),
      readCardIn: () => D.readCardIn(id, "thr_01JD0000000000000000000001", { fresh: true }),
      listLinks: () => D.listLinks({ assistant: true }),
      shareCard: () => D.shareCard({ card: id }),
      revokeCard: () => D.revokeCard(id),
      cardAction: () => D.cardAction(id, { choice: "yes" }),
    };
    for (const [name, call] of Object.entries(calls)) await assert.rejects(call(), /Cards are not enabled on this hub/, name);
    await new Promise((done) => setTimeout(done, 0));
    assert.deepEqual(line.reads, [], `welcome ${JSON.stringify(features)}: nothing sent`);
  }
  // The welcome that names them arrives: on at once, no read to find out; a card refused before it is read now.
  const { D, line } = await onLine(null);
  line.answer = (name) => (name === "cards.list" ? { cards: [] } : { card: VIEW, content: null });
  await assert.rejects(D.getCard(id), /not enabled/);
  line.status = { features: [CARDS] };
  assert.equal(D.cardsOnHub(), true);
  assert.deepEqual(line.reads, [], "asked nothing to know it");
  assert.equal((await D.getCard(id)).view.id, id);
  await D.readCardIn(id, "thr_01JD0000000000000000000001", { fresh: true });
  await D.listLinks({ assistant: true });
  await D.shareCard({ card: id });
  await D.revokeCard(id);
  await D.cardAction(id, { choice: "yes" });
  assert.deepEqual(line.reads, ["cards.get", "cards.get", "cards.list", "cards.share", "cards.revoke", "cards.action"]);
  // The stand-in is on whatever the line says, and off again once taken out.
  line.status = null;
  D.standInCards({ cards: [{ card: VIEW, content: null }] });
  assert.equal(D.cardsOnHub(), true);
  assert.equal((await D.getCard(id)).view.id, id);
  D.standInCards(null);
  assert.equal(D.cardsOnHub(), false);
  assert.equal(line.reads.length, 6, "the stand-in sends nothing");
});

test("with cards off, a card's message in the chat is its title in words: no empty bubble, counted unread as it is drawn", async () => {
  const { blank, layout, quoteOf, readFeed, unreadOf, withoutCards } = await load("chat/inApp", TIMES);
  const msg = (n, more) => ({ message_id: `m${n}`, side: "in", text: "", attachments: [], at: n * 1000, ...more });
  const feed = readFeed({
    messages: [
      msg(1, { text: "Here it is" }),
      msg(2, { card: { id: VIEW.id, title: "Q3 revenue" } }),
      msg(3, { card: { id: VIEW.id, title: "Sent as", view: { ...VIEW, title: "Weight" } } }),
      msg(4, { card: { id: VIEW.id, title: "" } }),
      msg(5, { card: { id: VIEW.id, title: "Taken back" }, unsent: true }),
    ],
  });
  const off = withoutCards(feed);
  assert.deepEqual(off.messages.map((m) => m.text), ["Here it is", "Q3 revenue", "Weight", "Card", ""]);
  assert.ok(off.messages.every((m) => !("card" in m) && !blank(m)));
  assert.deepEqual(off.messages.map(quoteOf), feed.messages.map(quoteOf), "quoted as with cards on");
  assert.equal(unreadOf(off.messages, 0), unreadOf(feed.messages, 0));
  const bubbles = (f) => layout(f, 10_000).flatMap((l) => (l.kind === "run" ? l.bubbles : [])).map((b) => b.key);
  assert.deepEqual(bubbles(off), bubbles(feed), "each keeps its bubble as cards come on");
  assert.equal(feed.messages[1].card.id, VIEW.id, "the feed itself is left as it was");
  const plain = readFeed({ messages: [msg(1, { text: "Hi" })] });
  assert.equal(withoutCards(plain), plain, "no card: the same feed");
});

test("wired: every screen of cards stands behind the hub's welcome, and only cardsData sends a cards read", () => {
  const data = source("chat/cardsData.ts");
  assert.match(data, /if \(standIn \|\| hasFeatureIn\(s, "pill_link_cards"\)\) return "on";/, "the app's one reading of a welcome (`features.ts`)");
  assert.doesNotMatch(data, /feat:pill_link_cards|PILL_LINK_CARDS_FEATURE/, "no second copy of its name");
  assert.doesNotMatch(data, /limit: 1 \}|is not one of the reads/, "no read to find out whether the hub has cards");
  assert.equal((data.match(/if \(cardsOff\(\)\) return refused\(\);/g) ?? []).length, 8, "each helper that reads, a share's terms and its approval among them");
  assert.match(source("settings/ProjectParts.tsx"), /<Show when=\{cardsOnHub\(\)\}>\s*<Part id="pj-sh" title="Sharing">/);
  const lines = source("assistant/Lines.tsx");
  assert.match(lines, /<Show when=\{cardsOnHub\(\)\}>\s*<div class="alg">\s*<h2 class="alab">Sharing<\/h2>/);
  assert.match(lines, /<Match when=\{props\.sel === SHARING_SEL && cardsOnHub\(\)\}>\s*<SharingPage \/>/);
  const chat = source("chat/InAppChat.tsx");
  // The card last, so what is handed on is the card, never `true`.
  assert.match(chat, /<Show when=\{cardsOn\(\) && !x\(\)\.unsent && x\(\)\.card\}>\{\(c\) => <InAppCard card=\{c\(\)\}/);
  assert.match(chat, /cardsOn\(\) \? whole\(\) : withoutCards\(whole\(\)\)/);
  const senders = readdirSync(SRC, { recursive: true }).filter((f) => /\.tsx?$/.test(f) && /read\(\s*["'`]cards\./.test(source(f)));
  assert.deepEqual(senders.map((f) => f.replaceAll("\\", "/")), ["chat/cardsData.ts"]);
});

test("a finger's targets are 44px, the ledger has no rules, and a card's strip is one row of quiet words (V-P1, V-Minor)", () => {
  const css = source("design/cards.css");
  const coarse = [...css.matchAll(/@media \(pointer: coarse\) \{([\s\S]*?)\n\}/g)].map((m) => m[1]).join("\n");
  for (const sel of [".iac-card-b {", ".iac-frame-more {", ".iac-q-tabs button {"]) assert.ok(coarse.includes(sel), sel);
  assert.match(coarse, /\.iac-card-b \{[^}]*min-height: 44px;[^}]*min-width: 44px;/);
  assert.match(coarse, /\.iac-frame-more \{[^}]*width: 44px;[^}]*height: 44px;/);
  assert.ok(css.lastIndexOf(".iac-frame-more {\n    width: 44px") > css.lastIndexOf("width: 28px"), "said after the size by a mouse, or that one wins");
  assert.match(coarse, /\.iac-q-tabs button \{[^}]*min-height: 44px;[^}]*min-width: 44px;/);
  assert.match(css, /html\[data-u-at="desk"\] \.pjp \.shl-r \{[^}]*border-top: 0;/);
  // The pill geometry rule (#45421): depth by flat tone steps, no rings or box lines on the card, its frame, table,
  // compare options or marks; no hairlines in the strip, the rows, the lists, the table or the ledger; no square marks.
  const rule = (sel) => css.match(new RegExp(`(^|\\n)${sel.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")} \\{([^}]*)\\}`))?.[2] ?? "";
  for (const sel of [".iac-card", ".iac-card.fresh", ".iac-frame", ".iac-tbl-w", ".iac-q-opts li", ".iac-q-box", ".iac-q-mk", ".iac-tag"]) {
    assert.ok(rule(sel), `${sel} is drawn`);
    assert.doesNotMatch(rule(sel), /box-shadow|border:|outline/, `${sel}: a tone, never a ring`);
  }
  assert.doesNotMatch(css, /\.iac-q-opts li\.best \{/, "the best option is its chip, not a ring");
  for (const sel of [".iac-card-acts", ".iac-q-list li", ".iac-q-rows", ".iac-tbl", ".shl-r"]) {
    assert.ok(rule(sel), `${sel} is drawn`);
    assert.doesNotMatch(rule(sel), /border-(top|bottom)/, `${sel}: spacing, no hairline`);
  }
  assert.doesNotMatch(css, /\b1px solid|inset 0 0 0/, "no box line, rule or ring anywhere on a card, its sheets or the ledger");
  assert.match(css, /\.shl \.shl-l > \.shl-r \{\s*border: 0;/, "nor one a settings page would draw between rows");
  assert.match(rule(".iac-q-box"), /border-radius: 999px;/, "a round mark, never a square");
  assert.match(css, /--iac-card: var\(--u-panel\);/);
  assert.match(css, /--iac-inset: var\(--u-control\);/);
  assert.match(css, /html\[data-u-at="desk"\] \.pjp \.shl-r:hover::before \{/);
  assert.match(css, /\.iac-card \.iac-q-opts \.iac-q-note \{\s*padding: 6px 0 0;/);
  assert.match(rule(".iac-card-b.bad"), /margin-inline-start: auto;/, "Revoke at the far end, away from what is pressed often");
  assert.match(rule(":is(.iac-card, .shl) .iac-card-b"), /color: var\(--u-text-2\);/, "quiet at rest, over the kit's own reset: the card's figures lead");
  // The boards' one-letter classes (`.tr`, `.n`, `.mk`) drew a breakdown's bars and a step's note their own way: none here.
  const drawn = source("chat/InAppCard.tsx") + source("chat/SharedLinks.tsx");
  assert.deepEqual([...drawn.matchAll(/class="([a-z]{1,2})(?: num)?"/g)].map((m) => m[1]), [], "every class of a card's its own");
  assert.doesNotMatch(drawn, /\b(?:wide|two): /, "nor the boards' `.wide` (696px at the least), which took an expanded compare past a phone's edge");
  assert.match(rule(".iac-card-sheet"), /--iac-card: var\(--u-panel\);\s*--iac-inset: var\(--u-control\);/, "expanded from the member's bubble: the sheet's own tones");
  assert.match(source("chat/InAppCard.tsx"), /height\(\) !== null \? Math\.max\(180, Math\.min\(height\(\)!, 2000\)\) : 560/, "expanded: the page's own height once said (V-Minor-2)");
});
