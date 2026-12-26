// PC-3b: pill.link cards drawn in project threads and discussions. A reply's words (and the member's own message) are
// cut where they name a card (`[[pill:card:crd_…]]`, outside code); the card is read with the thread it is drawn in,
// so only a card that thread may show is drawn, and drawn as the In-app chat draws one. Pure and source checks here; the
// live pictures (desktop, iPad, phone, dark and light) are `thread-cards-shots.mjs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const source = (p) => readFileSync(resolve(here, "../src", p), "utf8");
const ID = "crd_01JDPC3B000000000000000001";
const ID2 = "crd_01JDPC3B000000000000000002";

/** One stand-in for the sync module, under both names it is imported by (`features.ts` reads the line too). */
const sameSync = (code) => ({ "../sync": code, "./sync": code });

test("a reply is cut where it names a card, in its place between the words; never inside code, never half-arrived", async () => {
  const { split, cardsIn, namesCard } = await load("md/split");
  const reply = `ENBD is up.\n\n[[pill:card:${ID}]]\n\nAnd the weight trend:\n  [[pill:card:${ID2}]]  \nDown 1.2%.`;
  const pieces = split(reply);
  assert.deepEqual(
    pieces.map((p) => (p.kind === "card" ? `card:${p.id}` : p.kind)),
    ["md", `card:${ID}`, "md", `card:${ID2}`, "md"],
  );
  assert.equal(pieces[1].raw, `[[pill:card:${ID}]]`);
  assert.equal(pieces[3].raw, `[[pill:card:${ID2}]]`, "a line of its own: spaces around it aside");
  // R1 Minor-5: only on a line of its own. In a sentence, a list, a table or a quote it stays words: none is cut in two.
  for (const words of [`The trend: [[pill:card:${ID}]] down.`, `1. First\n2. [[pill:card:${ID}]]\n3. Third`, `- [[pill:card:${ID}]]`, `| a | b |\n|---|---|\n| [[pill:card:${ID}]] | x |`, `> [[pill:card:${ID}]]`, `    [[pill:card:${ID}]]`]) {
    assert.deepEqual(split(words).map((p) => p.kind), ["md"], words);
  }
  // In code (inline or fenced) it is the writer's literal text.
  assert.deepEqual(cardsIn("Write `[[pill:card:" + ID + "]]` to show one.").map((p) => p.kind), ["md"]);
  assert.deepEqual(split("```md\n[[pill:card:" + ID + "]]\n```").map((p) => p.kind), ["md"]);
  // Still arriving (no `]]` yet): words until whole.
  assert.deepEqual(split(`Here: [[pill:card:${ID}`).map((p) => p.kind), ["md"]);
  // Only a card's id, whole: a bad id or another kind of chip stays words.
  assert.deepEqual(cardsIn("[[pill:card:crd_123]] [[pill:ref:item:itm_01JDPC3B000000000000000001]]").map((p) => p.kind), ["md"]);
  // An id written in small letters is the card's id all the same.
  assert.equal(cardsIn(`[[pill:card:${ID.toLowerCase()}]]`)[0].id, ID);
  // With the blocks the app draws too, in order.
  assert.deepEqual(split(`Trend:\n\`\`\`chart\n{"kind":"line","labels":["a"],"series":[]}\n\`\`\`\n[[pill:card:${ID}]]`).map((p) => p.kind), ["md", "chart", "card"]);
  // A wiki page names none: never cut there.
  assert.deepEqual(split(`[[pill:card:${ID}]]`, { wiki: true }).map((p) => p.kind), ["md"]);
  assert.equal(namesCard("no card here"), false);
});

test("a thread's card is read with its thread: only one that thread may show, said why in a line when not", async () => {
  const D = await load("chat/cardsData", sameSync("const read = () => { throw new Error('no hub'); }; const lineDown = (e) => /offline/i.test(String(e?.message ?? e)); const status = () => null;"));
  const view = (id, more = {}) => ({ id, url: null, version: 2, project: "prj_01JDPC3B000000000000000001", thread: "thr_01JDPC3B000000000000000001", kind: "structured", subkind: "stat", title: "Weight", visibility: "in_app_only", og_mode: "rich", password: false, status: "active", created_at: 1, updated_at: 1, expires_at: null, revoked_at: null, ...more });
  D.standInCards({ cards: [{ card: view(ID), content: { kind: "structured", template: "stat", title: "Weight", data: {} } }, { card: view(ID2), content: null }], shownIn: { [ID2]: ["thr_01JDPC3B000000000000000009"] } });
  const got = await D.readCardIn(ID, "thr_01JDPC3B000000000000000001");
  assert.equal(got.view.id, ID);
  // Kept for the card's own read of that version: nothing read past the wall after it.
  assert.equal((await D.getCard(ID, 2)).view.id, ID);
  await assert.rejects(D.readCardIn(ID2, "thr_01JDPC3B000000000000000001"), /no card of this thread/);
  assert.equal(D.whyNotDrawn(new Error(`${ID2} is no card of this thread`)), "Not a card of this thread");
  assert.equal(D.whyNotDrawn(new Error(`${ID2} names no card`)), "This card is no longer kept");
  assert.equal(D.whyNotDrawn(new Error("offline")), "Offline");
  assert.equal(D.whyNotDrawn(new Error(`${ID} expired, files let go`)), "Expired \u00b7 files removed", "as `cards::app::page_gone` says it");
  for (const words of [`the note on ${ID} expired, files let go`, "a file expired, files let go"]) assert.equal(D.whyNotDrawn(new Error(words)), "Couldn't load this card", words);
  assert.equal(D.whyNotDrawn(new Error("boom")), "Couldn't load this card");
  // The hub's read names the thread it is drawn in.
  assert.match(source("chat/cardsData.ts"), /read\("cards\.get", \{ card: id, thread \}\)/);
  // R1 P2-1: drawn again in the same thread, from what passed its wall: never the whole card again; `fresh` reads anew.
  const T = "thr_01JDPC3B000000000000000001";
  const first = D.readCardIn(ID, T);
  await first;
  assert.equal(D.readCardIn(ID, T), first, "drawn again: the same read");
  assert.notEqual(D.readCardIn(ID, T, { fresh: true }), first, "a turn ended: read anew");
  // R2 P2: the thread opened anew reads its cards again once; scrolled within it after that, from what it read.
  const before = D.readCardIn(ID, T);
  await before;
  D.forgetThread(T);
  const reopened = D.readCardIn(ID, T);
  assert.notEqual(reopened, before, "reopened: read anew");
  await reopened;
  assert.equal(D.readCardIn(ID, T), reopened, "then drawn from it again");
  // R2 Minor-1: the pass is the thread's in its project: moved to another project, the wall is asked again.
  const inOne = D.readCardIn(ID, T, { project: "prj_01JDPC3B000000000000000001" });
  await inOne;
  assert.equal(D.readCardIn(ID, T, { project: "prj_01JDPC3B000000000000000001" }), inOne);
  assert.notEqual(D.readCardIn(ID, T, { project: "prj_01JDPC3B000000000000000002" }), inOne, "a moved thread passes anew");
  // R1 P2-2: a press goes to the thread the card is drawn in, behind the same wall.
  await D.cardAction(ID, { choice: "yes" }, T);
  assert.deepEqual(D.standInActions().at(-1), { card: ID, payload: { choice: "yes" }, thread: T });
  await assert.rejects(D.cardAction(ID2, { choice: "yes" }, T), /no card of this thread/);
  await D.cardAction(ID2, { choice: "no" });
  assert.deepEqual(D.standInActions().at(-1), { card: ID2, payload: { choice: "no" } }, "drawn nowhere: its own thread's, as before");
});

test("wired: a reply and the member's message draw a card as the In-app chat does, read again once the turn settles", () => {
  const reply = source("md/Reply.tsx");
  assert.match(reply, /\|\| namesCard\(text\)/, "a reply naming a card is cut");
  assert.match(reply, /<Match when=\{p\(\)\.kind === "card" && cardsFeatureState\(\) === "on"\}>\s*<ThreadCard id=\{\(p\(\) as Extract<Piece, \{ kind: "card" \}>\)\.id\} thread=\{props\.thread\} messageable=\{props\.messageable !== false\} \/>/);
  // No welcome yet: the card's place, held between the two, which reads nothing.
  assert.match(reply, /<Match when=\{p\(\)\.kind === "card" && cardsFeatureState\(\) === "unknown"\}>\s*<CardWaiting id=/);
  // Cards off on the hub: the token stays the words it was written as (after the card's Match, so a later welcome draws
  // the card in the same slot); `special` never asks the hub, so the reply is cut the same either way.
  assert.match(reply, /<\/Match>\s*\{\/\*[^*]*\*\/\}\s*<Match when=\{p\(\)\.kind === "card"\}>\s*<Words text=\{\(p\(\) as Extract<Piece, \{ kind: "card" \}>\)\.raw\}/);
  assert.equal((reply.match(/<ThreadCard /g) ?? []).length, 1);
  const sent = source("attach/Sent.tsx");
  assert.match(sent, /const cards = createMemo\(\(\) => !!props\.cards && !!props\.thread && namesCard\(props\.text\) && cardsFeatureState\(\) !== "off"\);/, "the member's own message too, in a thread, unless cards are off");
  assert.match(sent, /<Show when=\{cardsFeatureState\(\) === "on"\} fallback=\{<CardWaiting id=\{c\(\)\.id\} \/>\}>\s*<ThreadCard /);
  assert.match(sent, /b\.t === "text" && cards\(\) && namesCard\(b\.s\)/);
  assert.equal((sent.match(/<ThreadCard /g) ?? []).length, 1);
  // R1 Minor-2: only a message that may carry blocks: never an outside sender's (a channel's, a contact's) words.
  const thread = source("thread/Thread.tsx");
  assert.match(thread, /<Paragraphs text=\{p\.text\}[^>]*cards=\{props\.allowAttached !== false\}/, "each of its words' parts (a citation apart)");
  assert.equal((thread.match(/cards=\{/g) ?? []).length, 2, "the member's words alone (and Paragraphs passing it on)");
  assert.match(sent, /<ThreadCard id=\{c\(\)\.id\} thread=\{props\.thread!\} messageable=\{props\.messageable !== false\} \/>/);
  const card = source("chat/ThreadCard.tsx");
  assert.doesNotMatch(/export function CardWaiting[\s\S]*?\n\}/.exec(card)[0], /readCardIn|useRow|createEffect/, "a place held reads nothing");
  assert.match(card, /readCardIn\(id, thread, \{ project: p \?\? "" \}\)/, "read once its row (its project) is here");
  assert.match(card, /r\.state === "running" \? "running"/, "never a read on each streamed word");
  // R1 P2-1: read again only when a turn ends (running, then not), never as the row first arrives nor on an idle bump.
  assert.match(card, /const ended = was === "running" && phase === "settled";/);
  assert.match(card, /readCardIn\(props\.id, props\.thread, \{ fresh: true, project: project\(\) \?\? "" \}\)/);
  // Every read of it walled, the card's own too (Share, Revoke); its press to this thread (R1 P2-2).
  // R2 Minor-2: a press goes to the thread only when it takes messages (`canMessageThread`), else to the card's own.
  assert.match(card, /drawnIn=\{props\.messageable === false \? undefined : props\.thread\} read=\{read\}/);
  // R2 P2: the thread view opened anew forgets its cards' passes.
  assert.match(source("thread/Thread.tsx"), /\(id\) => void \(id && forgetThread\(id\)\)/);
  assert.match(source("chat/InAppCard.tsx"), /\(props\.read \?\? getCard\)\(id, Number\(version\) \|\| 0\)/);
  assert.match(source("chat/InAppCard.tsx"), /cardAction\(props\.card, m\.payload, props\.drawnIn\)/);
  // R1 Minor-1: a refusal takes the card away; offline it stays.
  assert.match(card, /if \(refused\(w\)\) setView\(null\);/);
  assert.match(card, /<InAppCard card=\{\{ id: props\.id, title: v\(\)\.title, view: v\(\), gone: false \}\} thread=\{props\.thread\}/, "drawn as the In-app chat draws one, once read past the wall");
  const css = source("design/cards.css");
  assert.match(css, /\.tcard \{\s*width: min\(100%, 440px\);\s*max-width: 100%;/);
  // In the member's own message: the bubble widens for it, the card one tone step off the bubble's (no ring).
  assert.match(css, /\.me-b:has\(\.tcard\) \{\s*width: 472px;\s*max-width: 100%;/);
  assert.match(css, /\.me-b \.tcard \{\s*--iac-card: var\(--u-control\);\s*--iac-inset: var\(--u-panel\);/);
});
