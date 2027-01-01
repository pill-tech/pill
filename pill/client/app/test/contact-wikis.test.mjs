// Contact wikis, the web client (S2; board waves/active #8532 and its Post-Stage-3 addendum #15797): a contact's wiki
// (the owner's `You` among them) at `#/assistant/wiki/<contact>`, drawn by the one wiki engine with what only a project's
// wiki has left out (Hive Review, Playbooks, watched paths, the fixed Rules page); a contact's page with its Wiki row, a
// group's Member wikis, Remove saying what it deletes, and the Contact wiki choice in Access. The pure modules are run
// here and the wiring read as source; `contact-wikis-browser.test.mjs` drives the screens on a real hub.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"));
const J = JSON.stringify;

/** `route.ts` with what it reads of the page stood in for (as `uux-wave1-nav.test.mjs` loads it). */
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

const OWNER = "ctc_01JDAS00000000000000000001";
const MARA = "ctc_01JDAS00000000000000000002";

// ------------------------------------------------------------------ the list

test("LISTS.contactWiki: a contact's own pages, by slug, archived ones too; never a project's or another contact's", async () => {
  const { LISTS, List, specKey } = await load("../../sync/src/lists");
  const spec = LISTS.contactWiki(MARA);
  assert.deepEqual(spec, { kind: "wiki_page", where: { contact: MARA }, order: [{ field: "slug" }] });
  assert.notEqual(specKey(spec), specKey(LISTS.wiki(MARA)), "a contact's list is never a project's");
  const rows = [
    ["a", { slug: "trips/lisbon", contact: MARA }],
    ["b", { slug: "food", contact: MARA, archived: true }],
    ["c", { slug: "rules", project: "prj_1" }],
    ["d", { slug: "food", contact: OWNER }],
  ];
  const list = new List(spec, rows);
  assert.deepEqual(list.keys, ["b", "a"], "Mara's two, by slug");
  // The project's list still holds only its own (contact pages carry no project).
  assert.deepEqual(new List(LISTS.wiki("prj_1"), rows).keys, ["c"]);
});

// ------------------------------------------------------------------ the address

test("route: a contact's wiki, a page in it and a sub-wiki's overview, read and written back the same", async () => {
  const { parseHash, hashOf } = await loadRoute();
  const cases = [
    [`#/assistant/wiki/${MARA}`, { project: null, screen: { kind: "wiki", contact: MARA } }],
    [`#/assistant/wiki/${MARA}/trips%2Flisbon`, { project: null, screen: { kind: "wiki", contact: MARA, slug: "trips/lisbon" } }],
    [`#/assistant/wiki/${MARA}/trips%2F`, { project: null, screen: { kind: "wiki", contact: MARA, folder: "trips" } }],
    [`#/assistant/wiki/${MARA}/%2F`, { project: null, screen: { kind: "wiki", contact: MARA, folder: "" } }],
    [`#/assistant/wiki/${OWNER}/rules`, { project: null, screen: { kind: "wiki", contact: OWNER, slug: "rules" } }],
  ];
  for (const [hash, place] of cases) {
    assert.deepEqual(parseHash(hash), place, hash);
    assert.equal(hashOf(place), hash, J(place));
  }
  // A heading after the page (a link to it) still opens the page.
  assert.deepEqual(parseHash(`#/assistant/wiki/${MARA}/food/%23breakfast`), { project: null, screen: { kind: "wiki", contact: MARA, slug: "food" } });
  // A project's wiki is unchanged, and the Assistant's own addresses still read as before.
  assert.deepEqual(parseHash("#/p/prj_a/wiki/runbooks%2Fdeploy"), { project: "prj_a", screen: { kind: "wiki", slug: "runbooks/deploy" } });
  assert.equal(hashOf({ project: "prj_a", screen: { kind: "wiki", folder: "runbooks" } }), "#/p/prj_a/wiki/runbooks%2F");
  assert.deepEqual(parseHash("#/assistant/approved/you-0"), { project: null, screen: { kind: "assistant", tab: "approved", sel: "you-0" } });
  assert.deepEqual(parseHash("#/assistant/wiki"), { project: null, screen: { kind: "assistant" } }, "no contact: the Assistant");
  // A contact's wiki is no project's, even under one in the address.
  assert.deepEqual(parseHash(`#/p/prj_a/assistant/wiki/${MARA}`), { project: null, screen: { kind: "wiki", contact: MARA } });
});

test("scope: what the hub is told, the key the device keeps, the places, and the way back to the contact's page", async () => {
  const S = await load("wiki/scope");
  const p = S.projectWiki("prj_a");
  const c = S.contactWiki(MARA);
  assert.deepEqual(S.scopeArgs(p), { project: "prj_a" });
  assert.deepEqual(S.scopeArgs(c), { contact: MARA }, "never both");
  assert.equal(S.scopeKey(p), "prj_a", "a project's key is its id as ever: what the device kept stays found");
  assert.equal(S.scopeKey(c), `contact:${MARA}`);
  assert.equal(S.projectOnly(p), true);
  assert.equal(S.projectOnly(c), false);
  assert.ok(S.sameScope(c, S.contactWiki(MARA)) && !S.sameScope(c, S.contactWiki(OWNER)) && !S.sameScope(p, c));
  assert.deepEqual(S.wikiPlace(c, { slug: "food" }), { project: null, screen: { kind: "wiki", contact: MARA, slug: "food" } });
  assert.deepEqual(S.wikiPlace(c, { folder: "" }), { project: null, screen: { kind: "wiki", contact: MARA, folder: "" } });
  assert.deepEqual(S.wikiPlace(p), { project: "prj_a", screen: { kind: "wiki" } });
  assert.deepEqual(S.scopeOfPlace({ project: null, screen: { kind: "wiki", contact: MARA } }), c);
  assert.deepEqual(S.scopeOfPlace({ project: "prj_a", screen: { kind: "wiki", slug: "x" } }), p);
  assert.equal(S.scopeOfPlace({ project: null, screen: { kind: "assistant" } }), null);
  assert.deepEqual(S.contactPagePlace(OWNER, true), { project: null, screen: { kind: "assistant", tab: "approved", sel: "you-0" } });
  assert.deepEqual(S.contactPagePlace(MARA, false), { project: null, screen: { kind: "assistant", tab: "approved", sel: MARA } });
});

// ------------------------------------------------------------------ links between pages

test("wikiLinks: a contact's pages link within its wiki, and a link names which wiki it is", async () => {
  const L = await load("wiki/wikiLinks");
  const S = await load("wiki/scope");
  const c = S.contactWiki(MARA);
  assert.equal(L.pageHref(c, "trips/lisbon", null), `#/assistant/wiki/${MARA}/trips%2Flisbon`);
  assert.equal(L.pageHref(c, "food", "Breakfast"), `#/assistant/wiki/${MARA}/food/%23breakfast`);
  assert.equal(L.pageHref("prj_X", "a", null), "#/p/prj_X/wiki/a", "a project's id alone, as before");
  assert.deepEqual(L.hrefTarget(`#/assistant/wiki/${MARA}/food/%23breakfast`), { kind: "page", scope: c, slug: "food", heading: "breakfast" });
  assert.deepEqual(L.hrefTarget("#/p/prj_X/wiki/a"), { kind: "page", scope: S.projectWiki("prj_X"), slug: "a", heading: null });
  assert.equal(L.hrefTarget(`#/assistant/wiki/${MARA}`), null, "the wiki's top is no page");
  assert.equal(L.hrefTarget(`#/assistant/approved/${MARA}`), null);
  const out = L.linkify("See [[trips/lisbon]] and [[nowhere]].", "food", c, (s) => (s === "trips/lisbon" ? "Lisbon" : null));
  assert.equal(out, `See [Lisbon](#/assistant/wiki/${MARA}/trips%2Flisbon) and [nowhere](#pill-wiki-new:nowhere).`);
  // Backlinks are kept per wiki: Mara's `food` and yours are two pages.
  const memo = new Map();
  const mara = [{ slug: "food", body: "x" }, { slug: "trips", body: "[[food]]" }];
  const yours = [{ slug: "food", body: "y" }, { slug: "mornings", body: "[[food]]" }];
  assert.deepEqual(L.backlinks(mara, "food", memo, S.scopeKey(c)).map((p) => p.slug), ["trips"]);
  assert.deepEqual(L.backlinks(yours, "food", memo, S.scopeKey(S.contactWiki(OWNER))).map((p) => p.slug), ["mornings"]);
  assert.ok([...memo.keys()].some((k) => k.startsWith(`contact:${MARA}\u0000`)) && [...memo.keys()].some((k) => k.startsWith(`contact:${OWNER}\u0000`)));
});

// ------------------------------------------------------------------ what only a project's wiki has

test("words: a contact's `rules` is an ordinary doc, and its `playbooks` an ordinary sub-wiki", async () => {
  const W = await load("wiki/words");
  const pages = [
    { slug: "rules", title: "Rules" },
    { slug: "food", title: "Food" },
    { slug: "playbooks/trip", title: "Trip" },
    { slug: "trips/lisbon", title: "Lisbon" },
  ];
  const project = W.topicTree(pages);
  assert.equal(project.rules?.slug, "rules", "a project's Rules stands apart, first");
  assert.deepEqual(project.folders.map((f) => f.path), ["playbooks", "trips"], "Playbooks first");
  const contact = W.topicTree(pages, false, false);
  assert.equal(contact.rules, null);
  assert.deepEqual(contact.pages.map((p) => p.slug), ["food", "rules"], "rules sorts with the other docs");
  assert.deepEqual(contact.folders.map((f) => f.path), ["playbooks", "trips"], "by name: no Playbooks of its own");
  assert.deepEqual(W.topicTree([{ slug: "food", title: "Food" }], false, false).folders, [], "no empty Playbooks");
  // Moving: a project's Rules stays; a contact's moves like any page.
  assert.equal(W.moveProblem("rules", "old/rules", pages), "The Rules doc stays where it is");
  assert.equal(W.moveProblem("rules", "old/rules", pages, false, false), "");
  assert.equal(W.moveProblem("food", "rules", [{ slug: "food" }], false, false), "");
  assert.equal(W.planMove("rules", "old", "rules", pages, false, false).off, false);
  assert.equal(W.planMove("rules", "old", "rules", pages).off, true);
  assert.equal(W.folderStays("playbooks"), true);
  assert.equal(W.folderStays("playbooks", false), false);
  assert.equal(W.folderStays("", false), true, "the top never moves");
  const more = (playbooks) => W.subWikiMore({ folder: "playbooks", movable: true, overview: null, online: true, history: false, about: false, playbooks }).find((l) => l !== "-" && l.value === "new");
  assert.equal(more(undefined).label, "New playbook");
  assert.equal(more(false).label, "New doc here");
  // What the device keeps per wiki: a project's keys are as they were.
  assert.equal(W.shutKey("prj_a"), "pill.wiki.shut.prj_a");
  assert.equal(W.openKey(`contact:${MARA}`), `pill.wiki.open.contact:${MARA}`);
});

// ------------------------------------------------------------------ pictures

test("a contact's wiki pictures are read and sent with the contact, never a project", async () => {
  const R = await load("md/imageRef");
  const WAS = "was_01JDAS00000000000000000001";
  assert.deepEqual(R.wikiOfKey(`contact:${MARA}`), { contact: MARA });
  assert.deepEqual(R.wikiOfKey("prj_A"), { project: "prj_A" });
  assert.equal(R.wikiOfKey(""), null);
  assert.equal(R.wikiOfKey("contact:"), null);
  const asked = [];
  const answer = (extra) => async (name, args) => (asked.push([name, args]), { id: WAS, bytes_b64: "AAAA", filename: "a.png", ...extra });
  const got = await R.readWikiAsset(answer({ contact: MARA }), `contact:${MARA}`, WAS);
  assert.equal(got.filename, "a.png");
  assert.deepEqual(asked.at(-1), ["wiki.asset_read", { asset: WAS, contact: MARA }]);
  // An answer for another contact, or for a project, is refused.
  await assert.rejects(R.readWikiAsset(answer({ contact: OWNER }), `contact:${MARA}`, WAS));
  await assert.rejects(R.readWikiAsset(answer({ project: "prj_A" }), `contact:${MARA}`, WAS));
  await assert.rejects(R.readWikiAsset(answer({ project: "prj_A", contact: MARA }), "prj_A", WAS));
  assert.ok((await R.readWikiAsset(answer({ project: "prj_A" }), "prj_A", WAS)).bytes.length > 0, "a project's as before");
});

// ------------------------------------------------------------------ access

test("access: Contact wiki in both presets, Fine-tune's four choices, and a row kept before contact wikis", async () => {
  const L = await load("assistant/logic");
  assert.equal(L.PRESETS.trusted.wiki, "all_read_own_write");
  assert.equal(L.PRESETS.read_only.wiki, "own");
  assert.deepEqual(L.WIKI_MODE_OPTIONS(), [
    ["off", "Off"],
    ["own", "Own wiki"],
    ["all_read_own_write", "Read trusted, edit own"],
    ["all_read_write", "Read & edit trusted"],
  ]);
  assert.ok(L.CAPS_META().some((m) => m.key === "wiki" && m.name === "Contact wiki"));
  // A Fine-tuned row with no wiki (kept before contact wikis) reads as Own, as the hub reads it; an unknown one too.
  assert.equal(L.capsFrom({ auto_reply: true, memory: "read" }).wiki, "own");
  assert.equal(L.capsFrom({ wiki: "everything" }).wiki, "own");
  assert.equal(L.capsFrom({ wiki: "all_read_write" }).wiki, "all_read_write");
  assert.equal(L.capsOf("owner").wiki, "all_read_write");
  assert.equal(L.capsOf("blocked").wiki, "off");
  assert.equal(L.seedFineTune("trusted").wiki, "all_read_own_write", "Fine-tune starts from the preset it came from");
  assert.deepEqual(L.accessArg("custom", { ...L.capsOf("read_only"), wiki: "off" }).caps.wiki, "off", "sent with the capabilities");
  // What the hub reads a contact's conversation as (`Contact::wiki_mode`).
  const at = (tier, caps) => ({ access: { tier, ...(caps ? { caps } : {}) } });
  assert.equal(L.wikiModeOf(at("trusted")), "all_read_own_write");
  assert.equal(L.wikiModeOf(at("read_only")), "own");
  assert.equal(L.wikiModeOf(at("owner")), "all_read_write");
  assert.equal(L.wikiModeOf(at("custom", { wiki: "off" })), "off");
  assert.equal(L.wikiModeOf(at("custom", {})), "own");
  assert.equal(L.wikiModeOf(at("blocked", { wiki: "all_read_write" })), "off", "blocked is off whatever its caps say");
  assert.equal(L.wikiModeOf({}), "own", "a contact made before tiers is Read only");
});

test("the comparison has a Contact wiki row: Own wiki for Read only, Trusted wikis, edit own for Trusted", async () => {
  const L = await load("assistant/logic");
  const parts = source("assistant/parts.tsx");
  const block = parts.slice(parts.indexOf("// words:start"), parts.indexOf("// words:end"));
  const js = ts.transpileModule(block, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
  const W = await import(`data:text/javascript;base64,${Buffer.from(js).toString("base64")}`);
  const row = W.CMP_ROWS().find((r) => r.key === "wiki");
  assert.equal(row?.name, "Contact wiki");
  assert.equal(W.cmpCell("wiki", L.PRESETS.read_only.wiki).text, "Own wiki");
  assert.equal(W.cmpCell("wiki", L.PRESETS.trusted.wiki).text, "Trusted wikis, edit own");
  assert.equal(W.cmpCell("wiki", "off").yes, false, "a word, never a check");
  // The comparison's words for each choice are Fine-tune's own, but Trusted's, said beside the presets' other cells
  // (AHM-S4: "Trusted wikis, edit own" is Fine-tune's "Read trusted, edit own").
  for (const [mode, words] of L.WIKI_MODE_OPTIONS()) if (mode !== "all_read_own_write") assert.equal(W.cmpCell("wiki", mode).text, words, mode);
  // Fine-tune draws the choice as a select named for the contact.
  assert.match(parts, /<Match when=\{m\.key === "wiki"\}>\s*<Sel value=\{props\.caps\.wiki\} options=\{WIKI_MODE_OPTIONS\(\)\} label=\{`Contact wiki for \$\{props\.who\}`\}/);
});

// ------------------------------------------------------------------ a group's people's wikis

test("memberWikis: a Trusted group reaches its people's wikis but a walled one's, a Read-only one its Read-only people's alone", async () => {
  const L = await load("assistant/logic");
  const c = (id, name, tier, address, extra = {}) => ({ id, name, addresses: [{ channel: "Telegram", address, kind: "username" }], access: { tier }, ...extra });
  const owner = c("ctc_1", "Alex", "owner", "@alex");
  const omar = c("ctc_2", "Omar", "read_only", "@omar_rides");
  const ali = c("ctc_3", "Ali Karim", "custom", "@ali_karim", { access: { tier: "custom", caps: { wiki: "all_read_write" } } });
  const spam = c("ctc_4", "Spam", "blocked", "@spam");
  const bea = c("ctc_5", "bea", "trusted", "@bea");
  const members = ["@alex", "@OMAR_rides", "@ali_karim", "@spam", "@bea", "@stranger", "@omar_rides"].map((address) => ({ channel: "Telegram", address, kind: "username" }));
  const group = (tier, caps) => ({ id: "ctc_9", name: "Weekend", addresses: [{ channel: "Telegram", address: "-100", kind: "group_id" }], access: { tier, ...(caps ? { caps } : {}) }, members });
  const all = [owner, omar, ali, spam, bea];
  // Trusted: everyone it matches but the blocked and the walled (Omar, Read only: S1's wall, `walled_from_contacts`),
  // once each (a handle's case aside), the owner first, then by name.
  assert.deepEqual(L.memberWikis(group("trusted"), all), [
    { id: "ctc_1", name: "Alex", owner: true },
    { id: "ctc_3", name: "Ali Karim", owner: false },
    { id: "ctc_5", name: "bea", owner: false },
  ]);
  // A person kept private from other contacts is walled too; the owner never is, whatever their caps say.
  const quiet = { ...ali, access: { tier: "custom", caps: { wiki: "all_read_write", private_from_contacts: true } } };
  const ownerPrivate = { ...owner, access: { tier: "owner", caps: { private_from_contacts: true } } };
  assert.deepEqual(L.memberWikis(group("trusted"), [ownerPrivate, omar, quiet, spam, bea]).map((m) => m.id), ["ctc_1", "ctc_5"]);
  // Read-only: Omar alone; never the owner, a Trusted or a Fine-tuned one, whatever their own wiki mode.
  assert.deepEqual(L.memberWikis(group("read_only"), all), [{ id: "ctc_2", name: "Omar", owner: false }]);
  assert.deepEqual(L.memberWikis(group("custom", { wiki: "own" }), all).map((m) => m.id), ["ctc_2"]);
  assert.deepEqual(L.memberWikis(group("custom", { wiki: "off" }), all), [], "off: none");
  assert.deepEqual(L.memberWikis(group("blocked"), all), [], "blocked: none");
  assert.deepEqual(L.memberWikis({ ...owner }, all), [], "a person is no group");
  // The owner by the line's own address for them in its groups.
  const lineOwn = { ...group("trusted"), members: [{ channel: "Telegram", address: "@me_on_line", kind: "username" }] };
  assert.deepEqual(L.memberWikis(lineOwn, all, (ch) => (ch === "Telegram" ? "@me_on_line" : "")), [{ id: "ctc_1", name: "Alex", owner: true }]);
  // A person on another line is not this member.
  const other = { ...omar, addresses: [{ channel: "iMessage", address: "@omar_rides" }] };
  assert.deepEqual(L.memberWikis(group("trusted"), [other]), []);
  assert.equal(L.memberWikisLine("all_read_own_write"), "Uses members’ wikis (read & write).");
  assert.equal(L.memberWikisLine("all_read_write"), "Uses members’ wikis (read & write).");
  assert.equal(L.memberWikisLine("own"), "Uses read-only members’ wikis (read-only).");
});

test("the words: a wiki's count, and what Remove deletes (Review 2, m4)", async () => {
  const L = await load("assistant/logic");
  assert.equal(L.docsWords(0), "No docs yet");
  assert.equal(L.docsWords(1), "1 doc");
  assert.equal(L.docsWords(12), "12 docs");
  assert.equal(L.removeWords("Mara", false, 3), "Removes Mara and permanently deletes their 3 wiki docs.");
  assert.equal(L.removeWords("Mara", false, 1), "Removes Mara and permanently deletes their 1 wiki doc.");
  assert.equal(L.removeWords("Mara", false, 0), "Removes Mara and permanently deletes their wiki.");
  assert.equal(L.removeWords("Weekend", true, 0), "Removes Weekend from your assistant.", "a group's people keep their wikis");
  for (const w of [L.removeWords("Mara", false, 3), L.memberWikisLine("own"), L.docsWords(2), ...L.WIKI_MODE_OPTIONS().map(([, x]) => x)]) assert.deepEqual(L.hygiene(w), [], w);
});

// ------------------------------------------------------------------ the dock and the sidebar

test("a contact's wiki is the Assistant's: More in the dock, Assistant in the sidebar, and never a root", async () => {
  const D = await load("shell/dock");
  const contactWiki = { project: null, screen: { kind: "wiki", contact: MARA } };
  assert.equal(D.dockTab(contactWiki), "more");
  assert.equal(D.isRoot(contactWiki), false, "it has Back, to the contact's page");
  assert.equal(D.dockTab({ project: "prj_a", screen: { kind: "wiki" } }), "home", "a project's wiki is its project's");
  assert.equal(D.isRoot({ project: "prj_a", screen: { kind: "wiki" } }), false, "pushed from its project's list: it has Back (#62368)");
  const side = source("shell/Sidebar.tsx");
  assert.match(side, /name="Assistant"[^\n]*place\(\)\.screen\.kind === "wiki" && !!\(place\(\)\.screen as \{ contact\?: string \}\)\.contact/);
  assert.match(side, /name="Wiki"[^\n]*current=\{place\(\)\.screen\.kind === "wiki" && !\(place\(\)\.screen as \{ contact\?: string \}\)\.contact(?: && !openWikiPin\([^\n]*?\))?\}/);
});

// ------------------------------------------------------------------ the wiring

test("the wiring: the App draws a contact's wiki, and the Wiki leaves out what only a project's has", () => {
  const app = source("App.tsx");
  assert.match(app, /<Wiki scope=\{contactWiki\(id\)\} \/>/);
  assert.match(app, /<Wiki scope=\{projectWiki\(id\)\} \/>/);
  const wiki = source("wiki/Wiki.tsx");
  // Hive Review only with a project to review: every one of them.
  const hive = [...wiki.matchAll(/<HiveReviewButton\b/g)].length;
  const gated = [...wiki.matchAll(/hiveProject\(\)\}>\{\(id\) => <HiveReviewButton|hiveProject\(\)\}>\s*\{\(id\) => \(\s*<div class="wk-foot">\s*<HiveReviewButton/g)].length;
  assert.equal(hive, 4);
  assert.equal(gated, hive, "every Hive Review is a project's");
  assert.doesNotMatch(wiki, /\bprops\.project\b/, "the screen names its wiki by scope alone");
  assert.match(wiki, /topicTree\(visible\(\), isProject\(\), isProject\(\)\)/, "no Playbooks, no fixed Rules in a contact's");
  assert.match(wiki, /const fixed = isProject\(\) && isRules\(s\)/);
  assert.match(wiki, /<Notes page=\{p\(\)\} paths=\{projectOnly\(props\.scope\)\} \/>/, "no watched paths in a contact's");
  // Every command and read names the wiki by its scope.
  for (const f of ["wiki/Wiki.tsx", "wiki/WikiMove.tsx", "wiki/WikiBody.tsx", "wiki/WikiFolder.tsx", "wiki/WikiEditor.tsx"]) assert.doesNotMatch(source(f), /\{ project: props\.(m\.)?project/, f);
  assert.match(source("wiki/WikiMove.tsx"), /send\("wiki\.move", \{ \.\.\.scopeArgs\(props\.m\.scope\)/);
  assert.match(source("wiki/assetUpload.ts"), /sent\("wiki\.asset_upload", \{ \.\.\.of,/);
});

test("the wiring: a contact's page has its Wiki row under Channels, a group its Member wikis, and Remove says what goes", () => {
  const a = source("assistant/Approved.tsx");
  const chats = a.indexOf('data-sec="chats"');
  const wikiRow = a.indexOf('data-sec="wiki"');
  const people = a.indexOf("<People c={props.c} />");
  const members = a.indexOf("<MemberWikis c={props.c} />");
  assert.ok(chats > 0 && wikiRow > chats && people > wikiRow && members > people, "Channels, Wiki, then a group's People and Member wikis");
  assert.match(a, /<Show when=\{!wikiGroup\(\) && !blocked\(\)\}>\s*<section class="ads" data-sec="wiki"/, "a person's, not a group's, not a blocked one's");
  // A group as the hub tells one (every address a group's id) decides the wiki's parts (Review 1, m1).
  assert.match(a, /const wikiGroup = \(\) => hubGroup\(props\.c\);/);
  assert.match(a, /const docs = useWikiDocs\(\(\) => \(wikiGroup\(\) \? null : id\(\)\)\);/);
  assert.match(a, /<Show when=\{wikiGroup\(\)\}>\s*<Show when=\{!blocked\(\) && wikiModeOf\(props\.c\) !== "off"\}>\s*<MemberWikis/);
  // The row says live docs once loaded (m5); Remove says every page it deletes, archived ones too (P2-1).
  assert.match(a, /<span class="al2 num"><bdi>\{docsLine\(docs\(\)\)\}<\/bdi><\/span>/);
  assert.match(a, /\{owner\(\) \? "Your wiki" : "Wiki"\}/);
  assert.match(a, /No accessible member wikis yet\./);
  assert.match(a, /\{removeWords\(nameOf\(props\.c\), wikiGroup\(\), docs\(\)\.all\)\}/);
  const data = source("assistant/data.ts");
  assert.match(data, /useRowsLoaded\("wiki_page", \(\) => \(contact\(\) \? LISTS\.contactWiki\(contact\(\)!\) : null\)\)/);
  assert.match(data, /return \{ live: rows\.filter\(\(r\) => r\.archived !== true\)\.length, all: rows\.length, loaded: f \? true : real\.loaded\(\) \};/);
});

test("a contact with live and archived docs: the row counts the live ones, Remove every page it deletes (P2-1, m5)", async () => {
  const L = await load("assistant/logic");
  // Omar in the stand-in: one live doc and one archived.
  const docs = { live: 1, all: 2, loaded: true };
  assert.equal(L.docsLine(docs), "1 doc");
  assert.equal(L.removeWords("Omar (driver)", false, docs.all), "Removes Omar (driver) and permanently deletes their 2 wiki docs.");
  // Before the contact's pages are in, the row says nothing rather than "No docs yet".
  assert.equal(L.docsLine({ live: 0, all: 0, loaded: false }), "");
  assert.equal(L.docsLine({ live: 0, all: 3, loaded: true }), "No docs yet", "only archived docs: none on show");
});

test("a group is one as the hub tells it: every address a group's id; one with a person's address too is a person (m1)", async () => {
  const L = await load("assistant/logic");
  const G = await load("chat/group");
  const owner = { id: "ctc_1", name: "Alex", addresses: [{ channel: "Telegram", address: "@alex", kind: "username" }], access: { tier: "owner" } };
  const mixed = { id: "ctc_2", name: "Sam", addresses: [{ channel: "Telegram", address: "@sam", kind: "username" }, { channel: "Telegram", address: "-100", kind: "group_id" }], access: { tier: "trusted" } };
  const group = { id: "ctc_9", name: "Weekend", addresses: [{ channel: "Telegram", address: "-200", kind: "group_id" }], access: { tier: "trusted" }, members: ["@alex", "@sam"].map((address) => ({ channel: "Telegram", address, kind: "username" })) };
  assert.equal(G.isGroup(mixed), false, "a person to the hub, with a wiki of their own");
  assert.equal(G.isGroup(group), true);
  assert.deepEqual(L.memberWikis(group, [owner, mixed, group]).map((m) => m.id), ["ctc_1", "ctc_2"], "the mixed contact's wiki is reached as a person's");
  assert.deepEqual(L.memberWikis({ ...mixed, members: group.members }, [owner, mixed, group]), [], "a mixed contact is no group");
});

test("a contact's wiki: its full name said, the page it came from above it, and no wiki for a group, a blocked or an unknown contact (m3, m4, m6)", () => {
  const wiki = source("wiki/Wiki.tsx");
  assert.match(wiki, /const wikiTitle = \(\) => \(owner\(\) \? "Your wiki" : `\$\{contactName\(\)\}’s wiki`\);/);
  assert.doesNotMatch(wiki, /contactName\(\)\.split\(/);
  // The page it was opened from is kept while the wiki is walked (Review 2, n2): theirs by id, or yours by `you-<n>`.
  // Looked for past every screen of this wiki on the stack, so a reload deep in it finds the page too (#54888 M1).
  assert.match(wiki, /const p = beforeFlow\(\(at\) => at\.screen\.kind === "wiki" && at\.screen\.contact === id\);/);
  assert.match(wiki, /if \(p && sel !== null && \(sel === id \|\| \(owner\(\) && \/\^you-\\d\+\$\/\.test\(sel\)\)\)\) return \{ key: id, place: p \};\s*return prev\?\.key === id \? prev : null;/);
  assert.match(wiki, /const contactPage = \(\) => origin\(\)\?\.place \?\? contactPagePlace\(contactId\(\) \?\? "", owner\(\)\);/);
  // That page stands above the wiki (#31374 Review 1 P2-2): going up steps back over the contact's docs walked through at
  // once, or is written over them (`climb`), so the two never send each other round.
  assert.match(wiki, /contactId\(\) \? \{ at: wikiPlace\(props\.scope\), up: contactPage\(\), name: contactName\(\) \} : null/);
  for (const why of ["No contact at this address", "Groups use their members’ wikis"]) assert.ok(wiki.includes(`"${why}"`), why);
  // A blocked contact's docs stay until Remove: unblocking opens them again (Review 2, n1).
  assert.ok(wiki.includes("return `Unblock ${contactName()} to open their wiki`;"), "blocked, with no period, as its siblings");
  assert.doesNotMatch(wiki, /Blocked contacts have no wiki/);
  // A blocked group is told it uses its members' wikis, never to unblock one it has not (S2 Polish M1).
  assert.match(wiki, /if \(hubGroup\(c\)\) return "Groups use their members’ wikis";\s*\/\/[^\n]*\n\s*if \(str\(\(c\.access as Row \| undefined\)\?\.tier\) === "blocked"\)/);
  assert.match(wiki, /<Show\s+when=\{!unavailable\(\)\}\s+fallback=\{/);
});

test("the bar reads the open doc's last row while it goes, and the Wiki row holds its count's line (Review 2, n3, n4)", () => {
  const wiki = source("wiki/Wiki.tsx");
  assert.match(wiki, /const barPage = createMemo<Row \| null>\(\(prev\) => page\(\) \?\? prev \?\? null\);/);
  // The page part of the bar: no accessor of a `<Show>` that may have gone false, only `bp()`.
  const part = wiki.slice(wiki.indexOf("const PagePart = () => ("), wiki.indexOf("const PhoneBar = () => ("));
  assert.match(part, /<Show when=\{!making\(\) && folder\(\) === null && page\(\)\}>\s*<>/);
  assert.doesNotMatch(part, /\{\(p\) =>|\bp\(\)\./);
  assert.match(wiki, /label=\{`More for \$\{str\(barPage\(\)\?\.title\)\}`\}/);
  assert.doesNotMatch(wiki, /page\(\)!\./);
  assert.match(source("design/r5a-assistant.css"), /\.ait\.awiki \.al2\{min-height:1lh\}/);
});
