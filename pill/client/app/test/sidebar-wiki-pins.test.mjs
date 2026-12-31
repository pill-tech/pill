// Sidebar-pinned Wiki docs (waves/active #30646), their rules with no page: a synced row read as a pinned Wiki doc, a
// pin of either kind, its icon, title and kind word (the locked glossary's "Wiki doc"), the one pin of a doc on its
// project's sidebar interleaved with Views and Deliverables by rank, where an archived doc's More offers it, and the
// doc's live slug it opens at (a doc moved in the Wiki keeps its pin). Then the screens' own words, read from source:
// the Wiki's More keeps its prompt pin apart ("Pin to top of Wiki", "Unpin from top") from the sidebar's, and the
// sidebar's own Wiki row steps aside while a pinned doc is the open row.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const M = await load("views/model");
const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const src = (p) => asEnglish(readFileSync(resolve(SRC, p), "utf8"), { tr: "" });

const row = (id, extra = {}) => ({ id, slug: id.replace(/^spg_/, "").toLowerCase(), title: id, icon: "table", rank: "000010", status: "pinned", version: 1, created_at: 1, updated_at: 1, ...extra });
const ids = (rows) => rows.map((v) => v.id);

test("a synced row read as a pinned Wiki doc: a pin, never a View, with its own icon, title and kind word", () => {
  const v = M.viewOf({ id: "spg_w", project: "prj_1", wiki_page: "wk_1", slug: "wk-rules", title: "Rules", icon: "book-open", rank: "000010", status: "pinned" });
  assert.equal(v.wiki_page, "wk_1");
  assert.equal(v.deliverable, null);
  assert.equal(M.viewOf({ id: "spg_v" }).wiki_page, null, "a row from before wiki pins names none");
  assert.equal(M.isWikiPin(v), true);
  assert.equal(M.isPin(v), true);
  assert.equal(M.isPin({ deliverable: "del_1", wiki_page: null }), true);
  assert.equal(M.isPin({ deliverable: null, wiki_page: null }), false);
  assert.equal(M.isWikiPin({ deliverable: "del_1" }), false);
  const known = ["table", "file-text", "layout-dashboard", "book-open"];
  assert.equal(M.WIKI_PIN_ICON_DEFAULT, "book-open");
  assert.equal(M.iconOf({ icon: "", deliverable: null, wiki_page: "wk_1" }, known), "book-open");
  assert.equal(M.iconOf({ icon: "rocket", deliverable: null, wiki_page: "wk_1" }, known), "book-open");
  assert.equal(M.iconOf({ icon: "file-text", deliverable: null, wiki_page: "wk_1" }, known), "file-text", "a member's own icon kept");
  assert.equal(M.titleOf({ title: " ", deliverable: null, wiki_page: "wk_1" }), "Wiki doc");
  assert.equal(M.kindWord({ deliverable: null, wiki_page: "wk_1" }), "Wiki doc");
  assert.equal(M.kindWord({ deliverable: "del_1", wiki_page: null }), "Deliverable");
  assert.equal(M.kindWord({ deliverable: null }), "View");
});

test("a pinned Wiki doc sits after Roles with the Views and Deliverables, by rank, every one of them", () => {
  const rows = M.viewsOf([
    row("spg_v", { project: "prj_1", rank: "000030" }),
    row("spg_d", { project: "prj_1", rank: "000010", deliverable: "del_1" }),
    row("spg_w", { project: "prj_1", rank: "000020", wiki_page: "wk_1", icon: "book-open" }),
    row("spg_x", { project: "prj_2", rank: "000005", wiki_page: "wk_9" }),
  ]);
  assert.deepEqual(ids(M.pinnedIn(rows, "prj_1")), ["spg_d", "spg_w", "spg_v"]);
  assert.equal(M.wikiPinOf(rows, "wk_1", "prj_1").id, "spg_w");
  assert.equal(M.wikiPinOf(rows, "wk_1", "prj_2"), null, "only on its own project's sidebar");
  assert.deepEqual(M.slotOf(rows, "prj_1", false, true), { rows: M.pinnedIn(rows, "prj_1"), all: null });
});

test("Pin to sidebar in a doc's More: shown for a live doc (Rules too), hidden on an archived one unless it is pinned", () => {
  assert.deepEqual(M.wikiPinState(null, false), { pinned: false, shown: true });
  assert.deepEqual(M.wikiPinState({ status: "pinned" }, false), { pinned: true, shown: true });
  assert.deepEqual(M.wikiPinState({ status: "archived" }, false), { pinned: false, shown: true }, "a hidden pin is pinned again in place");
  assert.deepEqual(M.wikiPinState(null, true), { pinned: false, shown: false }, "an archived doc is never pinned anew");
  assert.deepEqual(M.wikiPinState({ status: "draft" }, true), { pinned: false, shown: false });
  assert.deepEqual(M.wikiPinState({ status: "pinned" }, true), { pinned: true, shown: true }, "still unpinned");
});

test("a pinned Wiki doc opens at its doc's live slug, in its own project's wiki alone", () => {
  assert.equal(M.wikiPinSlug({ id: "wk_1", project: "prj_1", slug: "product/launch-spec" }, "prj_1"), "product/launch-spec");
  assert.equal(M.wikiPinSlug({ id: "wk_1", project: "prj_2", slug: "spec" }, "prj_1"), null);
  assert.equal(M.wikiPinSlug({ id: "wk_1", contact: "ctc_1", slug: "spec" }, "prj_1"), null);
  assert.equal(M.wikiPinSlug(null, "prj_1"), null);
  assert.equal(M.wikiPinSlug({ id: "wk_1", project: "prj_1", slug: "" }, "prj_1"), null);
});

test("the words: the Wiki keeps its prompt pin apart from the sidebar's, in the locked toast copy", () => {
  const wiki = src("wiki/Wiki.tsx");
  assert.match(wiki, /"Pin to top of Wiki"/);
  assert.match(wiki, /"Unpin from top"/);
  assert.match(wiki, /"Pin to sidebar"/);
  assert.match(wiki, /"Unpin from sidebar"/);
  assert.doesNotMatch(wiki, /"Pin to the top"|label: [^,]*"Unpin" /, "the old, unclear prompt-pin words are gone");
  // The prompt pin keeps its rule (never for Rules); the sidebar's is apart from it.
  assert.match(wiki, /value: "pin", label: p\.pinned \|\| fixed \? "Unpin from top" : "Pin to top of Wiki", disabled: off \|\| fixed/);
  assert.match(wiki, /value: "sidebar", label: state\.pinned \? "Unpin from sidebar" : "Pin to sidebar", disabled: off \}/);
  const pins = src("views/pins.ts");
  assert.match(pins, /pinnedWords = \(\) => "Pinned to sidebar"/);
  assert.match(pins, /unpinnedWords = \(\) => "Unpinned from sidebar"/);
  // A sidebar pin is `sidebar_page.upsert` with `wiki_page`, never `wiki.pin`.
  assert.match(src("views/commands.ts"), /act\("sidebar_page\.upsert", \{ wiki_page: wikiPage, project \}/);
  assert.doesNotMatch(pins, /act\("wiki\.pin"|send\("wiki\.pin"/);
  // The ledger counts each kind its own.
  assert.match(src("views/ViewsIndex.tsx"), /docs && \(docs === 1 \? `\$\{docs\} wiki doc` : `\$\{docs\} wiki docs`\)/);
});

test("the open pinned Wiki doc: on its project's sidebar, its doc's live slug the Wiki's; the Wiki row steps aside for it", () => {
  const rows = M.viewsOf([
    row("spg_w", { project: "prj_1", wiki_page: "wk_1" }),
    row("spg_h", { project: "prj_1", wiki_page: "wk_2", status: "archived" }),
    row("spg_x", { project: "prj_2", wiki_page: "wk_9" }),
  ]);
  const docs = [
    { id: "wk_1", project: "prj_1", slug: "ops/runbook" },
    { id: "wk_2", project: "prj_1", slug: "old" },
    { id: "wk_3", project: "prj_1", slug: "decisions" },
  ];
  assert.equal(M.openWikiPin(rows, docs, "prj_1", "ops/runbook").id, "spg_w");
  assert.equal(M.openWikiPin(rows, docs, "prj_1", "old"), null, "a hidden pin is drawn nowhere: the Wiki row stays the open one");
  assert.equal(M.openWikiPin(rows, docs, "prj_1", "decisions"), null, "a doc pinned nowhere");
  assert.equal(M.openWikiPin(rows, docs, "prj_2", "ops/runbook"), null, "another project's sidebar");
  assert.equal(M.openWikiPin(rows, docs, "prj_1", undefined), null, "the Wiki's top");
  assert.equal(M.openWikiPin(rows, docs, null, "ops/runbook"), null);
  // The sidebar's Wiki row is current only while no pinned doc row is (one open row in the nav), its drag untouched.
  const sidebar = src("shell/Sidebar.tsx");
  assert.match(sidebar, /<SideRow name="Wiki"[^\n]*current=\{[^\n]*&& !openWikiPin\(views\(\), wiki\(\), place\(\)\.project \?\? null, \(place\(\)\.screen as \{ slug\?: string \}\)\.slug\)\}/);
});

test("a pinned Wiki doc's All views menu: Open, Pin to sidebar only while its doc is live, then Unpin or Remove", () => {
  assert.deepEqual(M.wikiPinMenu({ status: "pinned" }, false), ["open", "unpin"]);
  assert.deepEqual(M.wikiPinMenu({ status: "pinned" }, true), ["open", "unpin"], "an archived doc's pin is still unpinned");
  assert.deepEqual(M.wikiPinMenu({ status: "archived" }, false), ["open", "pin", "remove"]);
  assert.deepEqual(M.wikiPinMenu({ status: "archived" }, true), ["open", "remove"], "never put back while its doc is archived");
  assert.deepEqual(M.wikiPinMenu({ status: "draft" }, true), ["open", "remove"]);
});

test("unpinning with no pin row says nothing: no success toast for what was never done", () => {
  const pins = src("views/pins.ts");
  const body = pins.slice(pins.indexOf("export async function toggleWikiPin"), pins.indexOf("/** Unpin by the pin's own row"));
  assert.match(body, /if \(!row\) return;/);
  assert.doesNotMatch(body, /if \(!row\) return void toast\(unpinnedWords\(\)\)/);
});

test("a suggestion's quiet line: a pin reads Suggested pin, an archived Wiki doc's too; a View Suggested view (UX-37)", () => {
  assert.equal(M.draftWord({ deliverable: null, wiki_page: "wk_1" }), "Suggested pin", "a live Wiki doc");
  assert.equal(M.draftWord({ deliverable: "dlv_1", wiki_page: null }), "Suggested pin", "a Deliverable");
  assert.equal(M.draftWord({ deliverable: null, wiki_page: null }), "Suggested view", "an agent's View");
  // An archived doc keeps its word on the card: the line reads the row alone (never the doc's archive), and it is drawn
  // before and outside Pin to sidebar's Show, so an archived doc loses only that button (draftCanPin false).
  assert.equal(M.draftWord.length, 1, "draftWord takes the row alone");
  const card = src("views/DraftViewCard.tsx");
  const line = card.indexOf('<span class="vwd-s">{draftWord(props.view)}</span>');
  const pin = card.indexOf("<Show when={canPin()}>");
  assert.ok(line > 0 && pin > line, "the quiet line comes before, and outside, Pin to sidebar's Show");
  const body = card.slice(card.indexOf("export function DraftViewCard("), card.indexOf("export function DraftViewCards("));
  const before = body.slice(0, body.indexOf('<span class="vwd-s">'));
  assert.equal((before.match(/<Show\b/g) ?? []).length, (before.match(/<\/Show>/g) ?? []).length, "no Show (canPin's or any) wraps the quiet line");
  // With no View yet, the empty hint names both pins a member can make from a More menu.
  assert.match(src("views/ViewsIndex.tsx"), /text="Ask an agent for a tracker or a dashboard, or pin a Deliverable or a Wiki doc from its More menu\."/);
  // A View's facts are tokens set apart by space, never a mid-dot (UX-09).
  assert.doesNotMatch(src("design/views.css"), /\.vw-ls[^{]*::before\s*\{\s*content:\s*"·"/);
});

test("a thread's suggested pin: Pin to sidebar unless its Wiki doc is archived; a View or a Deliverable pin always", () => {
  assert.equal(M.draftCanPin({ wiki_page: "wk_1" }, false), true, "a live doc's suggested pin is pinned");
  assert.equal(M.draftCanPin({ wiki_page: "wk_1" }, true), false, "an archived doc is never pinned anew");
  assert.equal(M.draftCanPin({ wiki_page: null }, false), true);
  assert.equal(M.draftCanPin({ wiki_page: null }, true), true, "only a Wiki doc pin reads its doc's archive");
  // The card hides the button (as the doc's More and All views do), guards the command, and opens at the doc's live slug.
  const card = src("views/DraftViewCard.tsx");
  assert.match(card, /const docs = useWikiDocState\(docsOf\)/);
  assert.match(card, /useWikiSlugs\(docsOf\)/);
  assert.match(card, /const docsOf = \(\) => \(props\.view\.wiki_page \? props\.view\.project : null\)/, "no Wiki subscription for a View's card");
  assert.match(card, /const canPin = \(\) => draftCanPin\(props\.view, wikiDocBlocksPin\(docs\(\), props\.view\.wiki_page\)\)/);
  assert.match(card, /<Show when=\{canPin\(\)\}>\s*<Btn onClick=\{pin\}>Pin to sidebar<\/Btn>\s*<\/Show>/);
  assert.match(card, /if \(!canPin\(\)\) return;/);
  assert.match(card, /openView\(props\.view, slugs\(\)\)/);
  assert.match(card, /data-no-pin=\{!canPin\(\) \? "" : undefined\}/);
  // A phone: Dismiss and Open share the row, with no empty third track.
  const css = src("design/views.css");
  const phone = css.slice(css.indexOf("@media (max-width: 600px) {\n  .vwd {"));
  assert.match(phone.slice(0, phone.indexOf("\n}\n")), /\.vwd-a\[data-no-pin\] \{\s*grid-template-columns: minmax\(0, 1fr\) minmax\(0, 1fr\);\s*\}/);
});

test("a Wiki doc pin waits until its doc is known live (#36990): fail-closed while its docs are read, archived or gone", () => {
  const state = (loaded, live = []) => ({ loaded, live: new Set(live) });
  // Still being read: neither a live nor an archived doc is offered, so an archived one never flashes Pin to sidebar.
  assert.equal(M.wikiDocBlocksPin(state(false), "wk_1"), true, "loading: blocked");
  assert.equal(M.wikiDocBlocksPin(state(false, ["wk_1"]), "wk_1"), true, "loading with a row already in: still blocked");
  assert.equal(M.wikiDocBlocksPin(state(true, ["wk_1"]), "wk_1"), false, "known live: pinned");
  assert.equal(M.wikiDocBlocksPin(state(true, []), "wk_1"), true, "archived: not among the live docs, so blocked");
  assert.equal(M.wikiDocBlocksPin(state(true, ["wk_2"]), "wk_1"), true, "gone (deleted, or another project's): blocked");
  // A View or a Deliverable pin never waits on the Wiki, read or not.
  for (const page of [null, undefined, ""]) {
    assert.equal(M.wikiDocBlocksPin(state(false), page), false, String(page));
    assert.equal(M.wikiDocBlocksPin(state(true), page), false, String(page));
  }
  // The card and All views both read it, from one hook on the same `wiki_page` list as the slugs (no second watch).
  const data = src("views/data.ts");
  assert.match(data, /export function useWikiDocState\(project: \(\) => string \| null\): Accessor<WikiDocState>/);
  assert.match(data, /useRowsLoaded\("wiki_page", \(\) => \(project\(\) \? \{ kind: "wiki_page", where: \{ project: project\(\)! \} \} : null\)\)/);
  assert.match(data, /useRows\("wiki_page", \(\) => \(project\(\) \? \{ kind: "wiki_page", where: \{ project: project\(\)! \} \} : null\)\)/, "the slugs' list, the same spec");
  assert.doesNotMatch(data, /useWikiArchived/, "the archive-only read that took unread docs for live is gone");
  const index = src("views/ViewsIndex.tsx");
  assert.match(index, /const docs = useWikiDocState\(\(\) => props\.project\)/);
  assert.match(index, /wikiPinMenu\(v, wikiDocBlocksPin\(docs\(\), v\.wiki_page\)\)/);
  // Dismiss and Open are drawn whatever the Wiki says: only Pin to sidebar's Show reads it.
  const card = src("views/DraftViewCard.tsx");
  const from = card.indexOf('<span class="vwd-a"');
  const acts = card.slice(from, card.indexOf("</section>", from));
  const [dismiss, open, pin] = [">\n          Dismiss", ">\n          Open", "<Show when={canPin()}>"].map((x) => acts.indexOf(x));
  assert.ok(dismiss > 0 && open > dismiss && pin > open, "Dismiss and Open come before, and outside, Pin to sidebar's Show");
});
