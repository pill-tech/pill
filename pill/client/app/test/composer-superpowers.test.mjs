// Composer superpowers (waves/active #45451): the `/` list and its registry (`thread/slash/registry.ts`), prompt snippets
// (`thread/slash/snippets.ts`), and Smart Paste (`thread/smartPaste.ts`). The pure parts first, then the app against a
// real hub: `/` opens the commands and snippets at the start of a word only (never in a path, an address or an open
// fence), filters as typed, puts a scaffold in with the caret where it belongs and sends nothing; `@` still lists the
// roles; a draft is saved as a snippet and put back by its slug; a paste of more than 40 lines becomes a chip in the
// words where it was pasted, opened in its own editor, and goes in its chip's place; `/model` opens the model picker
// outside a project. All of it only on a hub that offers it (`feat:composer_superpowers`, `src/features.ts`): on one that
// does not, `/` is a character and a long paste is words, while a draft's chip from before still opens and goes with its
// words; and a composer left open follows the hub's word both ways.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";
import { openApp, ownThread } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);

const R = await load("thread/slash/registry");
const S = await load("thread/slash/snippets");
const G = await load("asks/secretGuard");
// The draft store stood in by a map: the paste helpers' own logic, with no page; the token model and the plain-words
// reader compiled with them (one copy of each, so the paste label the helpers register is the reader's).
const [P, CM, UT, SP] = await loadMany(["thread/smartPaste", "thread/composerModel", "attach/userText", "thread/sentPaste"], {
  "../drafts": "const onDraftsWiped = (fn) => void (globalThis.__wiped = fn); const __parts = new Map(); const partOf = (part, key) => __parts.get(part + ':' + key) ?? []; const keepPart = (part, key, items) => void (items.length ? __parts.set(part + ':' + key, items) : __parts.delete(part + ':' + key));",
});

/** A message's words as an agent reads them, each long paste's marks taken off (`sentPaste.ts`; sent-paste.test.mjs). */
const unmarked = (text) => SP.stripSentPasteMarkers(text);

const ctx = (over = {}) => ({ thread: "thr_1", project: "prj_1", inProject: true, pinned: false, settled: false, draft: "", ...over });
function effects() {
  const calls = [];
  const fx = {
    insert: (w) => calls.push(["insert", w]),
    insertChip: (c) => calls.push(["chip", c]),
    insertRef: (kind, id, title) => calls.push(["ref", kind, id, title]),
    openModelPicker: () => (calls.push(["model"]), fx.pickerOpens),
    pin: (t, on) => calls.push(["pin", t, on]),
    settle: (t) => calls.push(["settle", t]),
    restore: (t) => calls.push(["restore", t]),
    settleIdle: (p) => calls.push(["settleIdle", p]),
    openSnippets: (o) => calls.push(["snippets", o ?? null]),
    openVaultPicker: () => calls.push(["vault"]),
    toast: (t) => calls.push(["toast", t]),
    focus: () => calls.push(["focus"]),
    pickerOpens: true,
  };
  return { fx, calls };
}
const byId = (list, id) => list.find((c) => c.id === id);

test("registry: the built-in commands follow the context, and each does its one thing", () => {
  R.resetSlashRegistry();
  const inThread = R.slashCommands(ctx());
  assert.deepEqual(inThread.map((c) => c.slug), ["model", "handoff", "brief", "vault", "pin", "settle"]);
  assert.equal(byId(inThread, "model").title, "Where it runs", "a project's composer names no model");
  assert.equal(byId(inThread, "pin").title, "Pin thread");
  assert.equal(byId(R.slashCommands(ctx({ pinned: true })), "pin").title, "Unpin thread");
  assert.equal(byId(R.slashCommands(ctx({ pinned: true })), "pin").meta, "Pinned");
  assert.equal(byId(R.slashCommands(ctx({ settled: true })), "settle").title, "Restore thread");
  const fresh = R.slashCommands(ctx({ thread: null }));
  assert.ok(!byId(fresh, "pin"), "no pin on a new discussion");
  assert.equal(byId(fresh, "settle").title, "Settle idle threads");
  assert.equal(byId(R.slashCommands(ctx({ inProject: false, project: null })), "model").title, "Switch model & effort");

  const run = (id, c) => {
    const { fx, calls } = effects();
    byId(R.slashCommands(c), id).run(c, fx);
    return { calls, fx };
  };
  assert.deepEqual(run("pin", ctx()).calls, [["pin", "thr_1", true]]);
  assert.deepEqual(run("pin", ctx({ pinned: true })).calls, [["pin", "thr_1", false]]);
  assert.deepEqual(run("settle", ctx()).calls, [["settle", "thr_1"]]);
  assert.deepEqual(run("settle", ctx({ settled: true })).calls, [["restore", "thr_1"]]);
  assert.deepEqual(run("settle", ctx({ thread: null })).calls, [["settleIdle", "prj_1"]]);
  assert.deepEqual(run("handoff", ctx()).calls, [["insert", R.HANDOFF_SCAFFOLD]]);
  assert.deepEqual(run("brief", ctx()).calls, [["insert", R.BRIEF_SCAFFOLD]]);
  assert.deepEqual(run("model", ctx({ inProject: false })).calls, [["model"]]);
  assert.deepEqual(run("vault", ctx()).calls, [["vault"]]);
  assert.ok(!byId(R.slashCommands(ctx({ chips: false })), "vault"), "no vault item where the words take no chips");
  // Nothing to open: said as a token, never a dead end.
  {
    const { fx, calls } = effects();
    fx.pickerOpens = false;
    byId(R.slashCommands(ctx()), "model").run(ctx(), fx);
    assert.deepEqual(calls, [["model"], ["toast", "Role-managed model, tag @role"]]);
  }
  assert.ok(R.HANDOFF_SCAFFOLD.includes("{{cursor}}") && R.BRIEF_SCAFFOLD.includes("{{cursor}}"));
});

test("registry: features add commands and providers, told of each change, and the matcher ranks the slug first", () => {
  R.resetSlashRegistry();
  let told = 0;
  const stop = R.onSlashRegistryChange(() => told++);
  const off = R.registerSlashCommand({ id: "poll", slug: "poll", title: "Insert poll", keywords: ["vote"], run: () => {} });
  const offP = R.registerSlashCommandProvider("ext", (c) => [
    { id: "ext.a", slug: "deploy", title: "Deploy preview", run: () => {} },
    { id: "ext.bad", slug: "Not A Slug", title: "Never offered", run: () => {} },
    { id: "ext.when", slug: "only-home", title: "Home only", when: (x) => !x.inProject, run: () => {} },
    ...(c.thread ? [{ id: "brief", slug: "brief", title: "Provider brief", run: () => {} }] : []),
  ]);
  assert.equal(told, 2);
  const list = R.slashCommands(ctx());
  assert.ok(byId(list, "poll") && byId(list, "ext.a"));
  assert.ok(!byId(list, "ext.bad"), "a command with no slug of its own is never offered");
  assert.ok(!byId(list, "ext.when"));
  assert.ok(byId(R.slashCommands(ctx({ inProject: false })), "ext.when"));
  assert.equal(byId(list, "brief").title, "Provider brief", "a provider's command stands in for a built-in of its id");
  // A provider that throws takes nothing else down.
  const offT = R.registerSlashCommandProvider("boom", () => {
    throw new Error("boom");
  });
  assert.ok(R.slashCommands(ctx()).length >= 5);
  offT();
  off();
  offP();
  assert.equal(told, 6);
  assert.ok(!byId(R.slashCommands(ctx()), "poll"));
  stop();
  R.registerSlashCommand({ id: "x", slug: "x", title: "X", run: () => {} });
  assert.equal(told, 6, "a listener stopped hears nothing more");
  R.resetSlashRegistry();

  const cmds = R.slashCommands(ctx({ inProject: false }));
  assert.deepEqual(R.matchSlashCommands("", cmds).map((c) => c.slug), cmds.map((c) => c.slug), "an empty query keeps the order");
  assert.equal(R.matchSlashCommands("b", cmds)[0].slug, "brief");
  assert.equal(R.matchSlashCommands("effort", cmds)[0].slug, "model", "a title word finds it");
  assert.equal(R.matchSlashCommands("archive", cmds)[0].slug, "settle", "a keyword finds it");
  assert.deepEqual(R.matchSlashCommands("zzz", cmds), []);
  assert.deepEqual(R.placeCursor("Goal: {{cursor}}\nDone: "), { text: "Goal: \nDone: ", cursor: 6 });
  assert.deepEqual(R.placeCursor("no marker"), { text: "no marker", cursor: null });
  assert.deepEqual([...R.RESERVED_SLUGS].sort(), ["brief", "handoff", "model", "pin", "settle", "snippet", "vault"]);
});

test("registry: a provider's command puts chips in at the caret (a feature's own picker)", () => {
  R.resetSlashRegistry();
  const chip = { type: "ref", value: "sec_1", label: "Deploy key" };
  const off = R.registerSlashCommandProvider("vault", () => [
    { id: "vault.key", slug: "vault", title: "Insert vault item", run: (_c, fx) => (fx.insertRef("secret", "sec_1", "Deploy key"), fx.insertChip(chip)) },
  ]);
  const { fx, calls } = effects();
  const c = ctx({ draft: "use " });
  byId(R.slashCommands(c), "vault.key").run(c, fx);
  assert.deepEqual(calls, [["ref", "secret", "sec_1", "Deploy key"], ["chip", chip]]);
  off();
  R.resetSlashRegistry();
});

test("drafts: signing out clears the snippets with the drafts and their pastes", async () => {
  const kept = new Map();
  globalThis.localStorage = {
    get length() {
      return kept.size;
    },
    key: (i) => [...kept.keys()][i] ?? null,
    getItem: (k) => (kept.has(k) ? kept.get(k) : null),
    setItem: (k, v) => void kept.set(k, String(v)),
    removeItem: (k) => void kept.delete(k),
  };
  try {
    const [D, SN] = await loadMany(["drafts", "thread/slash/snippets"], {
      "./attach/entities": `const entityOf = () => undefined; const resolveIds = () => Promise.resolve(new Map()); const titleNow = () => "";`,
    });
    SN.saveSnippet("prj_1", { title: "Ship", slug: "ship", body: "Ship it" });
    SN.saveSnippet("home", { title: "Note", slug: "", body: "A note" });
    D.keepDraft("thr_1", "half a thought");
    D.keepPart("pastes", "thr_1", [{ id: "sp_1", text: "a\nb", at: 1 }]);
    kept.set("pill.theme", "dark");
    assert.ok(kept.has("pill:snippets:prj_1") && kept.has("pill:snippets:home") && kept.has("pill:pastes:thr_1"));
    D.clearAllDrafts();
    assert.deepEqual([...kept.keys()].sort(), ["pill.theme", "pill:drafts:gen"], "only what is no draft or snippet stays (and the number of the drafts' writes)");
    assert.deepEqual(SN.snippetsOf("prj_1"), []);
    // A paste's words kept with no chip naming them (the chip deleted) are no draft.
    D.keepPart("pastes", "thr_2", [{ id: "sp_2", text: "x", at: 1 }]);
    assert.equal(D.hasDraft("thr_2"), false);
    D.keepDraft("thr_2", "see [[pill:paste:sp_2]]");
    assert.equal(D.hasDraft("thr_2"), true);
  } finally {
    delete globalThis.localStorage;
  }
});

test("snippets: slugs normalized and unique, saved, changed, deleted and put back, found by any word", () => {
  assert.equal(S.normalizeSlug("  /Release Notes_v2!! "), "release-notes-v2");
  assert.equal(S.normalizeSlug("Ça va—déjà"), "ca-vadeja");
  assert.equal(S.normalizeSlug("-a--b-"), "a-b");
  assert.equal(S.normalizeSlug("x".repeat(40)).length, S.SLUG_MOST);
  assert.equal(S.uniqueSlug("model", []), "model-2", "never a command's slug");
  assert.equal(S.uniqueSlug("deploy", ["deploy", "deploy-2"]), "deploy-3");
  assert.equal(S.uniqueSlug("", ["a"]), "");
  assert.equal(S.uniqueSlug("y".repeat(32), ["y".repeat(32)]).length, 32);
  assert.equal(S.snippetScope(null), "home");
  assert.equal(S.snippetScope("prj_9"), "prj_9");
  assert.equal(S.linesWord("a\nb\nc\n"), "3 lines");
  assert.equal(S.linesWord("one"), "1 line");

  // No storage here (a private window): the page keeps them.
  const scope = `t-${Date.now()}`;
  assert.equal(S.saveSnippet(scope, { title: "", slug: "", body: "   " }), null, "nothing for a body of only space");
  const a = S.saveSnippet(scope, { title: "", slug: "Release", body: "\nShip checklist\r\n- tag\n" }, 100);
  assert.equal(a.title, "Ship checklist", "its first line names it");
  assert.equal(a.slug, "release");
  assert.equal(a.body, "\nShip checklist\n- tag\n");
  const b = S.saveSnippet(scope, { title: "Second", slug: "release", body: "two" }, 200);
  assert.equal(b.slug, "release-2");
  const a2 = S.saveSnippet(scope, { id: a.id, title: "Ship", slug: "release", body: "changed" }, 300);
  assert.equal(a2.id, a.id);
  assert.equal(a2.slug, "release", "its own slug stays its own");
  assert.equal(a2.createdAt, 100);
  assert.equal(a2.updatedAt, 300);
  assert.deepEqual(S.snippetsOf(scope).map((s) => s.title), ["Ship", "Second"]);
  assert.deepEqual(S.searchSnippets(S.snippetsOf(scope), "/release-2").map((s) => s.title), ["Second"]);
  assert.deepEqual(S.searchSnippets(S.snippetsOf(scope), "CHANGED").map((s) => s.title), ["Ship"]);
  const gone = S.deleteSnippet(scope, a.id);
  assert.equal(gone.at, 0);
  assert.deepEqual(S.snippetsOf(scope).map((s) => s.title), ["Second"]);
  S.saveSnippet(scope, { title: "Took it", slug: "release", body: "x" });
  S.restoreSnippet(scope, gone.snippet, gone.at);
  const back = S.snippetsOf(scope);
  assert.equal(back[0].id, a.id, "put back where it stood");
  assert.equal(back[0].slug, "release-3", "its slug taken meanwhile: one of its own");
  S.restoreSnippet(scope, gone.snippet, 0);
  assert.equal(S.snippetsOf(scope).length, 3, "never put back twice");
});

test("smart paste: more than 40 lines, its kind and facts, kept with the draft and composed after the words", () => {
  const lines = (n, f = (i) => `line ${i}`) => Array.from({ length: n }, (_, i) => f(i)).join("\n");
  assert.equal(P.SMART_PASTE_LINE_THRESHOLD, 40);
  assert.equal(P.isSmartPaste(lines(40)), false);
  assert.equal(P.isSmartPaste(lines(40) + "\n"), false, "a last line end opens no line");
  assert.equal(P.isSmartPaste(lines(41)), true);
  assert.equal(P.isSmartPaste(lines(41).replaceAll("\n", "\r\n")), true);
  assert.equal(P.lineCount("a\rb\rc"), 3);
  assert.equal(P.lineCount(""), 0);

  assert.equal(P.detectPasteKind(J({ a: [1, 2, { b: "c" }] }, null, 2)), "JSON");
  assert.equal(P.detectPasteKind(lines(50, (i) => `2026-12-21T10:00:${String(i % 60).padStart(2, "0")}Z INFO hub: tick ${i}`)), "Log");
  assert.equal(P.detectPasteKind(lines(50, (i) => (i % 2 ? `[ERROR] failed ${i}` : `    at run (src/x.ts:${i}:2)`))), "Log");
  assert.equal(P.detectPasteKind(lines(45, (i) => (i % 3 === 0 ? `function f${i}() {` : i % 3 === 1 ? `  return ${i};` : "}"))), "Code");
  assert.equal(P.detectPasteKind(lines(45, (i) => (i % 5 === 0 ? `## Part ${i}` : i % 5 === 1 ? `- item ${i}` : `Some words about ${i}.`))), "Markdown");
  assert.equal(P.detectPasteKind(lines(45, (i) => `The quick brown fox ${i} jumps over the lazy dog.`)), "Text");
  assert.equal(P.detectPasteKind("{ not json"), "Text", "a brace alone is not JSON");

  assert.equal(P.sizeWord(812), "812 B");
  assert.equal(P.sizeWord(4300), "4.2 KB");
  assert.equal(P.sizeWord(1.3 * 1024 * 1024), "1.3 MB");
  assert.match(P.pasteMetrics(lines(84)), /^84 lines, \d+ B$/);
  assert.match(P.pasteMetrics(lines(84, (i) => `2026-12-21T10:00:00Z INFO hub: a longer line of log ${i}`)), /^84 lines, \d+\.\d KB$/);
  assert.equal(P.pasteMetrics("one"), "1 line, 3 B");
  assert.equal(P.pastePreview("\n\n   first words  \nsecond"), "first words");
  assert.equal(P.pastePreview("x".repeat(100), 10), `${"x".repeat(9)}…`);

  // Labels: kind and lines, never a sentence.
  assert.equal(P.pasteLabel(lines(84, (i) => `2026-12-21T10:00:00Z INFO hub: tick ${i}`)), "Log, 84 lines");
  assert.equal(P.pasteLabel("one"), "Text, 1 line");
  assert.deepEqual(P.pasteIdsIn("a [[pill:paste:sp_a]] b [[pill:paste:sp_b]] [[pill:paste:sp_a]] [[pill:paste:no id]]"), ["sp_a", "sp_b"]);

  // Each paste in place of its chip, where it stands, a blank line apart from the words around it; none no chip names.
  const A = { id: "sp_a", text: "log a1\r\nlog a2\n", at: 1 };
  const B = { id: "sp_b", text: "\n{\n  \"b\": 1\n}", at: 2 };
  const C = { id: "sp_c", text: "never named", at: 3 };
  const ex = P.expandInlinePastes("This is Log A: [[pill:paste:sp_a]] and this is Log B: [[pill:paste:sp_b]]", [A, B, C]);
  assert.equal(ex.text, 'This is Log A:\n\nlog a1\nlog a2\n\nand this is Log B:\n\n{\n  "b": 1\n}');
  assert.deepEqual(ex.used.map((p) => p.id), ["sp_a", "sp_b"], "only the pastes a chip names go");
  assert.equal(P.expandInlinePastes("[[pill:paste:sp_a]]", [A]).text, "log a1\nlog a2");
  assert.equal(P.expandInlinePastes("[[pill:paste:sp_a]][[pill:paste:sp_a]]", [A]).used.length, 1);
  assert.equal(P.expandInlinePastes("Line one\n[[pill:paste:sp_a]]\nLine two", [A]).text, "Line one\n\nlog a1\nlog a2\n\nLine two");
  assert.equal(P.expandInlinePastes("x [[pill:paste:sp_gone]] y", [A]).text, "x y", "a chip whose paste is gone goes as nothing");
  assert.equal(P.expandInlinePastes("no chips here", [A]).text, "no chips here");
  // Indentation inside a paste is its own: never trimmed away.
  assert.equal(P.expandInlinePastes("[[pill:paste:sp_i]]", [{ id: "sp_i", text: "    indented\n  code", at: 1 }]).text, "    indented\n  code");

  const key = "thr_paste";
  const one = P.addPaste(key, "a\r\nb");
  assert.equal(one.text, "a\nb");
  assert.match(one.id, /^sp_[a-z0-9]+$/);
  const two = P.addPaste(key, "second");
  assert.deepEqual(P.pastesFor(key).map((p) => p.id), [one.id, two.id]);
  P.changePaste(key, one.id, "changed");
  assert.equal(P.pastesFor(key)[0].text, "changed");
  assert.equal(P.pasteOf(one.id).text, "changed");
  assert.equal(P.pasteInfo(one.id).label, "Text, 1 line");
  assert.equal(P.pasteChipFor(one).type, "paste");
  const gone = P.dropPaste(key, one.id);
  assert.equal(gone.at, 0);
  assert.equal(P.pasteOf(one.id)?.id, one.id, "the page still holds it, for an undo");
  P.putPasteBack(key, gone.paste, gone.at);
  P.putPasteBack(key, gone.paste, gone.at);
  assert.deepEqual(P.pastesFor(key).map((p) => p.id), [one.id, two.id], "back where it stood, once");
  // A chip copied into another draft brings its words; those no chip names are let go.
  P.ensurePastesInDraft("thr_other", `see [[pill:paste:${two.id}]] and [[pill:paste:sp_unknown]]`);
  assert.deepEqual(P.pastesFor("thr_other").map((p) => p.id), [two.id]);
  P.pruneOrphanPastes(key, `only [[pill:paste:${two.id}]]`);
  assert.deepEqual(P.pastesFor(key).map((p) => p.id), [two.id]);
  P.restorePastes(key, [P.pasteOf(one.id)]);
  assert.deepEqual(P.pastesFor(key).map((p) => p.id), [one.id, two.id], "a refused send's pastes come back first");
  P.clearPastes(key);
  assert.deepEqual(P.pastesFor(key), []);
  assert.ok(P.pasteOf(one.id), "a plain clear keeps this page's copy (an Edit back may bring the chip)");
  // Let go for good: this page's copy goes too (never held in memory for the page's life).
  const kept = P.addPaste(key, "kept for good");
  P.clearPastes(key, { forget: true });
  assert.equal(P.pasteOf(kept.id), null);
  const orphan = P.addPaste(key, "orphan");
  const named = P.addPaste(key, "named");
  P.pruneOrphanPastes(key, `x [[pill:paste:${named.id}]]`, { forget: true });
  assert.equal(P.pasteOf(orphan.id), null);
  assert.ok(P.pasteOf(named.id));
  // A send with no words given back names none: the draft's pastes all go, and this page's copies.
  const sent = P.addPaste(key, "sent");
  P.pruneOrphanPastes(key, "", { forget: true });
  assert.deepEqual(P.pastesFor(key), []);
  assert.equal(P.pasteOf(named.id), null);
  assert.equal(P.pasteOf(sent.id), null);
  P.clearPastes("thr_never_had_any");

  // Off the device (words that look like a secret while one is asked for): this page's copy still goes with the words that
  // name it, and only with them, until it is let go; one the draft holds is read from the draft.
  P.clearPastes(key);
  const secret = P.addPaste(key, "a secret");
  const token = `x [[pill:paste:${secret.id}]]`;
  assert.deepEqual(P.pastesIn(key, token).map((p) => p.id), [secret.id], "once, while the draft holds it");
  P.clearPastes(key);
  assert.deepEqual(P.pastesFor(key), [], "nothing kept with the draft");
  assert.deepEqual(P.pastesIn(key, "x"), []);
  assert.equal(P.expandInlinePastes(token, P.pastesIn(key, token)).text, "x\n\na secret");
  assert.deepEqual(P.pastesFor(key), [], "read, never kept again by it");
  P.forgetPastes(token, token);
  assert.ok(P.pasteOf(secret.id), "still named by the words that stay");
  P.forgetPastes(token);
  assert.equal(P.pasteOf(secret.id), null);
  assert.deepEqual(P.pastesIn(key, token), []);

  // The token model: a paste's token, its chip, and words where this device holds no such paste.
  assert.deepEqual(CM.readToken("paste", "sp_x1"), { t: "paste", id: "sp_x1" });
  assert.equal(CM.readToken("paste", "not an id"), null);
  const chip = CM.pasteChip("sp_x1", "Log, 2 lines");
  const ser = CM.serialize(["a ", chip, " b"]);
  assert.equal(ser.text, "a [[pill:paste:sp_x1]] b");
  assert.deepEqual([ser.refs, ser.attachments, ser.files], [[], [], []], "never sent as a reference, an upload or a file");
  const parsed = CM.makeCodec(() => "", (id) => (id === "sp_x1" ? { label: "Log, 2 lines" } : null)).parse("a [[pill:paste:sp_x1]] b [[pill:paste:sp_zz]]");
  assert.equal(parsed.length, 3);
  assert.equal(parsed[1].type, "paste");
  assert.equal(parsed[2], " b [[pill:paste:sp_zz]]", "a paste not held stays words");
  assert.equal(CM.makeCodec().parse("[[pill:paste:sp_x1]]")[0], "[[pill:paste:sp_x1]]");

  // A draft's line and a queued strip read a chip by its name, never its token.
  const held = P.addPaste("thr_line", lines(84, (i) => `2026-12-21T10:00:00Z INFO hub: tick ${i}`));
  assert.equal(UT.plainOf(`Look: [[pill:paste:${held.id}]] ok`), "Look: Log, 84 lines ok");
  assert.equal(UT.plainOf("Look: [[pill:paste:sp_nothere]]"), "Look: Pasted text");
  assert.equal(UT.gistOf(`[[pill:paste:${held.id}]] then words`).words, "Log, 84 lines then words");
});

test("held drafts: in this page's memory alone, by draft, until let go", () => {
  assert.equal(P.heldDraft("thr_held"), null);
  P.holdDraft("thr_held", "a secret [[pill:paste:sp_a]]", true);
  P.holdDraft("thr_other_held", "another");
  assert.deepEqual(P.heldDraft("thr_held"), { words: "a secret [[pill:paste:sp_a]]", dictated: true });
  assert.deepEqual(P.heldDraft("thr_other_held"), { words: "another", dictated: false });
  assert.deepEqual(P.pastesFor("thr_held"), [], "nothing kept with the draft");
  P.holdDraft("thr_held", "  \n");
  assert.equal(P.heldDraft("thr_held"), null, "blank words let go of it");
  assert.ok(P.heldDraft("thr_other_held"), "and of no other");
  P.holdDraft("thr_other_held", "");
});

test("held drafts: a paste one names outlives a send of its chip copied elsewhere, and everything goes as the device signs out", () => {
  const p = P.addPaste("thr_from", "a secret");
  const chip = `[[pill:paste:${p.id}]]`;
  P.clearPastes("thr_from");
  P.holdDraft("thr_from", `x ${chip}`);
  // Copied into another draft and sent there, each way a send lets go of its pastes.
  P.ensurePastesInDraft("thr_to", chip);
  P.clearPastes("thr_to", { forget: true });
  P.forgetPastes(chip);
  P.ensurePastesInDraft("thr_to", chip);
  P.pruneOrphanPastes("thr_to", "", { forget: true });
  assert.equal(P.pasteOf(p.id)?.text, "a secret", "still the held draft's");
  assert.equal(P.expandInlinePastes(`x ${chip}`, P.pastesIn("thr_from", `x ${chip}`)).text, "x\n\na secret");
  // Its own send: the draft let go first, then its paste with it.
  P.holdDraft("thr_from", "");
  P.forgetPastes(chip);
  assert.equal(P.pasteOf(p.id), null);

  const q = P.addPaste("thr_from", "another");
  P.clearPastes("thr_from");
  P.holdDraft("thr_from", `y [[pill:paste:${q.id}]]`, true);
  globalThis.__wiped();
  assert.equal(P.heldDraft("thr_from"), null);
  assert.equal(P.pasteOf(q.id), null);
});

test("looksSecret passes an ordinary log's request ids and commit hashes, and holds a secret in one", () => {
  // Made here, so no scanner takes one for real.
  const UUID = ["123e4567", "e89b", "12d3", "a456", "426614174000"].join("-");
  const SHA = "3f4692721bca0397" + "35dfa38ac758fca8be7ad260";
  const TOKEN = ["ghp", "LOG", "not", "a", "real", "token", "42"].join("_");
  const log = (last, n = 50) => [...Array.from({ length: n }, (_, i) => `2026-12-21T10:00:${String(i % 60).padStart(2, "0")}Z INFO hub: sync tick ${i}`), last].join("\n");
  const line = (says) => `2026-12-21T10:01:00Z INFO hub: ${says}`;
  for (const [what, words] of [
    ["plain", log(line("done"))],
    ["a request id", log(line(`request ${UUID} took 41 ms`))],
    ["a request id after its name", log(line(`request_id=${UUID} status=200`))],
    ["an id in a path", log(line(`GET /orders/${UUID} 200`))],
    ["a commit", log(line(`deployed ${SHA}`))],
    ["both, on CRLF lines", log(line(`request ${UUID} at ${SHA}`)).replaceAll("\n", "\r\n")],
    ["with words before it", `What went wrong here?\n\n${log(line(`request ${UUID} failed`))}`],
    ["a level first", Array.from({ length: 45 }, (_, i) => `[ERROR] request ${UUID} failed ${i}`).join("\n")],
  ]) assert.equal(G.looksSecret(words), false, `passed: ${what}`);
  for (const [what, words] of [
    ["a token", log(line(`using ${TOKEN}`))],
    ["a UUID named a key", log(line(`HEROKU_API_KEY=${UUID}`))],
    ["a hash named a token", log(line(`token ${SHA}`))],
    ["a UUID sent as Bearer", log(line(`Authorization: Bearer ${UUID}`))],
    ["a UUID named a password", log(line(`db password ${UUID}`))],
    ["a UUID on a line of its own", log(UUID)],
    ["a hash on a line of its own", log(SHA)],
    ["a UUID in words before the log", `It is ${UUID}\n${log(line("done"))}`],
    ["a hash joined to more", log(line(`using sk-${SHA}`))],
    ["64 hex digits", log(line(`using ${SHA}${SHA.slice(0, 24)}`))],
    ["32 hex digits", log(line(`using ${SHA.slice(0, 32)}`))],
    ["a mixed-case run", log(line("using aB3dE5fG7hI9jK1lM3nO5pQ7"))],
    ["one log line alone", line(`request ${UUID}`)],
    ["a few log lines", log(line(`request ${UUID}`), 10)],
    ["many lines, none a log's", Array.from({ length: 50 }, (_, i) => `row ${i}: ${UUID}`).join("\n")],
  ]) assert.equal(G.looksSecret(words), true, `held: ${what}`);

  // Labels, each beside either id.
  for (const says of [
    "LICENSE=", "licence: ", "HEROKU_API=", "MY_API = ", "otp ", "user_otp=", "totp=", "jwt ", "sig=", "x_sig=", "signing ", "hmac=", "csrf=", "xsrf=", "nonce=", "salt=", "pat=", "sid=", "connect_sid=", "sess=",
    "tok=", "api_id=", "DD_APP=", "dd_app = ", "access=", 'access="', "user_access=", "mnemonic=", "mnemonic: ", "webhook ", "webhook https://example.com/", "https://hooks.example.com/services/", "https://example.com/in?sig=", "curl -u admin:", "curl -u 'admin:", "curl --user=admin:", "postgres://user:", "https://user:",
  ]) for (const [id, v] of [["UUID", UUID], ["hash", SHA]]) {
    // An address is passed over for its hash, as it always was, but for one with a password in it.
    if (id === "hash" && /https:(?!\/\/user:)/.test(says)) continue;
    assert.equal(G.looksSecret(log(line(`${says}${v}`))), true, `held: ${says}<${id}>`);
  }
  // The short ones as a later part of a camelCase name, and the words that only hold one inside them.
  for (const v of [UUID, SHA]) {
    for (const name of [
      "userOtp", "accessJwt", "connectSid", "githubPat", "reqSig", "reqSigning", "refreshTok", "oauth2Sid", "userOtpCode", "reqSigV2",
      "otpCode", "jwtValue", "sigHash", "signingValue", "patValue", "sidValue", "tokValue", "OtpCode", "x_otpCode",
      "userOTP", "accessJWT", "githubPAT", "connectSID", "reqSIG", "reqSIGNING", "refreshTOK", "oauth2SID", "userOTPCode", "OTPCode", "JWTValue", "reqSIGV2",
    ]) assert.equal(G.looksSecret(log(line(`${name}=${v}`))), true, `held: ${name}`);
    for (const name of [
      "design", "redesignId", "filePath", "requestId", "outsideId", "rightSide", "bothSides", "urlPattern", "lastPatch", "userSignin", "newTokio", "Side", "Patch",
      "pathName", "patternId", "sideCar", "signalName", "tokioTask", "spatValue", "filePATH", "filePATHs", "filePATHName", "outSIDE", "lastPATCH", "urlPATTERN", "SIGNALName", "SIGTERM", "PATH",
    ]) assert.equal(G.looksSecret(log(line(`${name}=${v}`))), false, `passed: ${name}`);
  }
  // Labels that name one only right before it; a commit is pinned by its hash, never a PIN.
  assert.equal(G.looksSecret(log(line(`pin=${UUID}`))), true);
  for (const v of [`pin=${SHA}`, `spin=${UUID}`, `mapping=${UUID}`, `add_app=${UUID}`, `DD_APP_VERSION=${SHA}`, `GET /access request=${UUID}`, `access granted request_id=${UUID}`, `access: ${UUID} 200`, `last_access=1766311260 request=${UUID}`, `last_access=20261221 at ${SHA}`])
    assert.equal(G.looksSecret(log(line(v))), false, `passed: ${v}`);
  // The same two as a JSON key, escaped or not; never a key that only ends so, nor a commit pinned.
  for (const v of [`{"access":"${UUID}"}`, `{"access": "${SHA}"}`, `{"user_access" : "${UUID}"}`, `{'access': '${SHA}'}`, `{"pin":"${UUID}"}`, `{"user":"a","pin": "${UUID}"}`, `body="{\\"access\\":\\"${UUID}\\"}"`, `body="{\\"pin\\":\\"${UUID}\\"}"`])
    assert.equal(G.looksSecret(log(line(v))), true, `held: ${v}`);
  for (const v of [`{"pin":"${SHA}"}`, `{"access":"read","request_id":"${UUID}"}`, `{"access":true,"id":"${SHA}"}`, `{"last_access":1766311260,"request_id":"${UUID}"}`, `{"spin":"${UUID}"}`, `pin: ${UUID}`])
    assert.equal(G.looksSecret(log(line(v))), false, `passed: ${v}`);
  // Read in good time, whatever a log holds.
  for (const [what, words] of [
    ["a long line of spaces after a key", log(line(`"access"${" ".repeat(200_000)}x`))],
    ["keys that lead to nothing", log(line('"access": "pin": '.repeat(20_000)))],
    ["capitals", log(line("SIGPAT".repeat(40_000)))],
    ["many lines", Array.from({ length: 20_000 }, (_, i) => line(`filePATH=/a/${i} request ${UUID}`)).join("\n")],
  ]) {
    const from = performance.now();
    G.looksSecret(words);
    assert.ok(performance.now() - from < 5_000, `read in time: ${what}`);
  }
  // Named on the line before, however it is written; and no further back.
  const after = (label, next = line(SHA)) => log(`${line(label)}\n${next}`);
  for (const label of ['{"api_key":', "api_key:", "api_key: ", "client_secret: |", "TOKEN=", 'password: "', '"secrets": [', "auth: {", "the api token is", "here is the webhook", "token refreshed"]) {
    assert.equal(G.looksSecret(after(label)), true, `held after: ${label}`);
    assert.equal(G.looksSecret(after(label, line(`"${UUID}"`))), true, `held after: ${label} (UUID)`);
    assert.equal(G.looksSecret(after(label).replaceAll("\n", "\r\n")), true, `held after: ${label} (CRLF)`);
  }
  for (const label of ["request is", '{"request_id":', `token refreshed\n${line("done")}`]) assert.equal(G.looksSecret(after(label)), false, `passed after: ${label}`);
  // Past a blank line too, where a log's own line ends on the label; never the words a log is pasted under.
  for (const label of ['{"api_key":', "api_key: ", "client_secret: |", "TOKEN=", 'password: "', "the api token is", "userOtp="]) for (const blank of ["", "  "]) {
    const split = after(`${label}\n${blank}`);
    assert.equal(G.looksSecret(split), true, `held past a blank line: ${label}`);
    assert.equal(G.looksSecret(split.replaceAll("\n", "\r\n")), true, `held past a blank line: ${label} (CRLF)`);
  }
  for (const label of ["token refreshed\n", "request is\n", "api_key:\n\n"]) assert.equal(G.looksSecret(after(label)), false, `passed past a blank line: ${label}`);
  for (const intro of ["Why does auth fail here?", "Here is the token error:"]) assert.equal(G.looksSecret(`${intro}\n\n${log(line("done")).replace("sync tick 0", `request ${UUID}`)}`), false, `passed under: ${intro}`);
  // A part of more is no id; one a sentence, a range or a list ends on is.
  for (const v of [`x.${SHA}`, `${SHA}.sig`, `sha256:${SHA}`, `user:${SHA}`, `${SHA}:x`, `v1.${UUID}`, `${SHA}@example.com`]) assert.equal(G.looksSecret(log(line(`using ${v}`))), true, `held: ${v}`);
  for (const v of [`at ${SHA}.`, `${SHA}: ok`, `${SHA}..${SHA}`, `(${UUID})`, `"request_id":"${UUID}",`, `https://example.com:8080/orders/${UUID}`, `design ${SHA}`, `inside ${UUID}`, `assigning ${UUID}`, `spat ${UUID}`])
    assert.equal(G.looksSecret(log(line(v))), false, `passed: ${v}`);
  // 20 of a log's lines are a log, 19 are not, whatever else is there.
  assert.equal(G.looksSecret(log(line(`request ${UUID}`), 19)), false, "the 20th line");
  assert.equal(G.looksSecret(log(line(`request ${UUID}`), 18)), true, "19 lines");
  assert.equal(G.looksSecret(`${log(line(`request ${UUID}`), 18)}\nand words\nafter them`), true, "19 lines and others");
  // Outside a log: an address is passed over as before, but not one with a password in it.
  assert.equal(G.looksSecret(`https://example.com:8080/commit/${SHA}`), false);
  assert.equal(G.looksSecret(`https://user:${SHA}@example.com/`), true);
});

test("composer wiring: the secret guard reads each paste in place, a paste open holds the send, pastes go with every send", () => {
  const src = readFileSync(resolve(here, "../src/thread/Composer.tsx"), "utf8");
  const expanded = src.indexOf("expandInlinePastes(vaultsAsLinks(typed), pastesIn(draftKey(), typed))");
  const typedAt = src.indexOf("const going = expanded.text;");
  const guarded = src.indexOf("guardSecretWords(props.thread, going, !!openSecretAsk())");
  assert.ok(expanded > 0 && typedAt > expanded && guarded > typedAt, "the guard reads the words with each paste in place");
  assert.match(src, /const signed = editing\(\) && editBriefed \? resigned\(marked, spoken\) : signedIf\(marked, spoken\);/, "and what goes has each marked as a paste");
  const flushAt = src.indexOf("if (!editing() && !flushNoteEdits(draftKey())) return;");
  assert.ok(flushAt > 0 && flushAt < expanded, "a quote's comment still open is kept in the words before they are read");
  assert.match(src, /if \(pasteOpenNow\) return;/, "a paste open in its editor holds the send");
  assert.match(src, /secretLooking\(words\)\) return false;/, "a secret-looking paste is never kept on the device while a secret ask is open");
  assert.match(src, /sendLater\(how, \{ spoken, citedNow, x, b, pasted \}\)/, "a send waiting on its files carries the pastes");
  assert.match(src, /sendLater\(how, \{ spoken, citedNow, x, b, pasted, dictation \}\)/, "and so does one waiting on its dictation");
  assert.match(src, /if \(dictation && looksSecret\(withoutVaultChips\(expandInlinePastes\(text, pasted\)\.text\)\)/, "whose late secret check reads each paste's words, never its token");
  assert.match(src, /signedIf\(pastesToSend\(vaultsAsLinks\(text\.trim\(\)\), pasted\)\.text, spoken\)/, "and puts each in place as it goes");
  assert.match(src, /pruneOrphanPastes\(draftKey\(\), returned, \{ forget: !keepPasteCopies \}\);/, "a send clears them with the draft but those words given back name, and this page's copy unless an Edit back may come");
  assert.match(src, /if \(!keepPasteCopies\) forgetPastes\(was, returned\);/, "and this page's copy of those the draft never kept");
  assert.match(src, /draft=\{wordsExpanded\(text\(\)\)\}/, "Save draft as snippet takes each paste's words, never its token");
  assert.match(src, /const draft = wordsExpanded\(/, "and so does a command's draft");
  assert.ok(!/SmartPasteTray|sp-tray/.test(src), "no tray above the composer");
  // The draft given back or thrown away elsewhere (`drafts.ts`'s journal, another tab): its pastes before its words.
  assert.match(src, /lastKept = shown;\s*lastStored = words;\s*(?:\/\/[^\n]*\n\s*)*pastesFor\(key\);\s*if \(!secretLooking\(words\)\) ensurePastesInDraft\(key, words\);/);
  assert.match(src, /if \(!held && words\.includes\("\[\[pill:paste:"\)\) ensurePastesInDraft\(shownKey, words\);\s*keepDraft\(shownKey, held \? "" : words\);/, "a chip that came in: its paste is kept before the words that name it, never while they look like a secret asked for");
  const drafts = readFileSync(resolve(here, "../src/drafts.ts"), "utf8");
  assert.match(drafts, /const PREFIXES = \[[^\]]*PASTES[^\]]*\]/, "moved and cleared as any part of a draft");
  assert.doesNotMatch(drafts, /partOf\("pastes", key\)\.length/, "never a draft on their own");
});

test("composer wiring: the hub's word gates the two ways in alone, never a chip already in the words", () => {
  const src = readFileSync(resolve(here, "../src/thread/Composer.tsx"), "utf8");
  assert.match(src, /const superpowers = createMemo\(\(\) => hasFeature\("composer_superpowers"\)\);/);
  assert.equal((src.match(/composer_superpowers"/g) ?? []).length, 1, "asked in one place");
  // Its readers: the long paste, the `/` trigger, and what closes them once the word is taken back.
  assert.equal((src.match(/(?<!-)\bsuperpowers\b/g) ?? []).length, 4, "its own line and three readers");
  assert.match(src, /const takePaste = \(words: string\): boolean => \{\s*(?:\/\/[^\n]*\n\s*)*if \(!superpowers\(\)\) return false;/, "a long paste is words before anything of it is kept");
  assert.match(src, /\.\.\.\(superpowers\(\) \? \[\{ char: "\/",/, "no `/` trigger at all, the @ one first so its place never moves");
  assert.match(src, /createEffect\(superpowers, \(on\) => \{\s*if \(on\) return;\s*if \(menu\.getMatch\(\)\?\.trigger === "\/"\) menu\.close\(\);\s*if \(untrack\(snippetsOpen\)\) setSnippetsOpen\(null\);\s*setVaultOpen\(false\);\s*\}\);/);
  // Reading, drawing, opening, checking and expanding a chip ask nothing of the hub.
  for (const file of ["thread/smartPaste.ts", "thread/PasteModal.tsx", "thread/RichEditor.tsx", "thread/composerModel.ts", "thread/UploadSend.tsx", "attach/userText.ts", "drafts.ts"]) {
    assert.doesNotMatch(readFileSync(resolve(here, "../src", file), "utf8"), /hasFeature|composer_superpowers/, file);
  }
});

// ---------------------------------------------------------------------------------------------------------------------
// The app.

const FEATURE = "feat:composer_superpowers";
/** What is typed and kept here is this device's alone: sharing it between devices is composer-sync-browser.test.mjs's. */
const UNSYNCED = "-synced_snippets,-synced_drafts";
const OFFERED = { PILL_HUB_FEATURES: `composer_superpowers,sent_paste_chips,${UNSYNCED}` };
/** A hub from before sent chips: it offers Smart Paste, and does not say it reads a sent paste's marks. */
const BEFORE_SENT_CHIPS = { PILL_HUB_FEATURES: `composer_superpowers,-sent_paste_chips,${UNSYNCED}` };
/** The app on a demo hub started with `env` more (features-live.test.mjs's own). */
async function appOn(t, env, opts = {}) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J(env);
  try {
    return await openApp({ ...opts, signal: t.signal });
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
}
const offeredNow = `(__pill.the().status.features ?? []).includes(${J(FEATURE)})`;

/** Types the field's words as a keyboard does: the field emptied, then each word inserted at the caret. */
async function typed(app, value) {
  await app.run(`(() => {
    const t = document.querySelector('#msg');
    t.focus();
    t.value = '';
    t.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'deleteContentBackward' }));
    return true;
  })()`);
  if (value) await app.send("Input.insertText", { text: value });
  return true;
}
async function key(app, key, code = key) {
  const keyCode = { Enter: 13, Tab: 9, Escape: 27, ArrowDown: 40, ArrowUp: 38 }[key] ?? 0;
  await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key, code, windowsVirtualKeyCode: keyCode, nativeVirtualKeyCode: keyCode });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key, code, windowsVirtualKeyCode: keyCode, nativeVirtualKeyCode: keyCode });
}
/** Enter as a keyboard gives it, held `ms`: its press (which presses a button that has the focus), its repeats, its release. */
async function holdEnter(app, ms = 0) {
  const press = { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13, text: "\r", unmodifiedText: "\r" };
  await app.send("Input.dispatchKeyEvent", { type: "keyDown", ...press });
  for (let t = 0; t < ms; t += 40) {
    await new Promise((r) => setTimeout(r, 40));
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", autoRepeat: true, ...press });
  }
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13 });
}
/** What a screen reader calls the element `sel` finds: its name as the browser computes it, never an attribute read back. */
async function nameOf(app, sel) {
  const { result } = await app.send("Runtime.evaluate", { expression: `document.querySelector(${J(sel)})` });
  const { nodes } = await app.send("Accessibility.getPartialAXTree", { objectId: result.objectId, fetchRelatives: false });
  return String(nodes?.[0]?.name?.value ?? "");
}
const listOpen = `!!document.querySelector('[data-slot=trigger-menu-content][data-open]')`;
const slashOpen = `!!document.querySelector('[data-slot=trigger-menu-content][data-open].slp')`;
const titles = `[...document.querySelectorAll('[data-slot=trigger-menu-content] [role=option]:not([hidden])')].map((o) => o.querySelector('.sli-t, .pkn')?.textContent ?? '')`;
const groups = `[...document.querySelectorAll('[data-slot=trigger-menu-content] .mng:not([hidden]) .mng-lbl')].map((l) => l.textContent)`;
const value = `document.querySelector('#msg').value`;
/**
 * `id`'s thread on `page`, its field there to stay. A page still loading draws its thread again as its rows come, the
 * field with it: words put in between a focus and that would go nowhere.
 */
async function settledOn(page, id) {
  await page.run("(window.__field = null, true)");
  const field = `__pill.the().status.caughtUp === true && !!__pill.the().row('thread', ${J(id)}) && __pillRoute.place().screen?.id === ${J(id)} && !!document.querySelector('form.comp:not([data-parked] *) [data-mic]') && document.querySelector('#msg')`;
  await page.until(`(() => { const f = ${field}; if (!f) return false; const same = window.__field === f; window.__field = f; window.__since = same ? window.__since : performance.now(); return same && performance.now() - window.__since > 500; })()`, 30_000);
}
const spy = `(() => { const p = __pill.the(); if (p.__spy) return true; const o = p.send.bind(p); p.__spy = true; window.__sent = []; p.send = (n, a, x) => { window.__sent.push([n, a]); return o(n, a, x); }; return true; })()`;
const paste = (text) => `(() => {
  const t = document.querySelector('#msg');
  t.focus();
  const dt = new DataTransfer();
  dt.setData('text/plain', ${J(text)});
  t.dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }));
  return true;
})()`;
const HUB = resolve(here, "../../../target/release/pill-hub");
const hubCmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    return { ok: false, said: `${e.stdout ?? ""}${e.stderr ?? ""}`.slice(0, 1500) };
  }
};
const hubRows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const pause = (ms = 150) => new Promise((r) => setTimeout(r, ms));
// Uploads held until let go (as composer-upload-send.test.mjs holds them), and a file pasted as a screenshot is.
const gate = `(() => { const p = __pill.the(); if (p.__gated) return true; p.__gated = p.send; const o = p.send.bind(p); window.__held = []; window.__ups = []; p.send = (n, a, x) => { if (n !== 'attachment.upload') return o(n, a, x); window.__ups.push(a.name); let res; const answer = new Promise((r) => (res = r)); window.__held.push({ name: a.name, go: (ok) => (ok ? o(n, a, x).answer.then(res) : res({ ok: false, reason: 'The hub could not keep it' })) }); return { id: 'held', answer }; }; return true; })()`;
const ungate = `(() => { const p = __pill.the(); for (const h of window.__held ?? []) h.go(true); window.__held = []; if (p.__gated) (p.send = p.__gated, delete p.__gated); return true; })()`;
const pasteFile = (name) =>
  `(() => { const t = document.querySelector('#msg'); t.focus(); const d = new DataTransfer(); d.items.add(new File([new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13])], ${J(name)}, { type: "image/png" })); t.dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true })); return true; })()`;
const JSONP = JSON.stringify({ items: Array.from({ length: 18 }, (_, i) => ({ id: `itm_${i}`, state: i % 3 ? "open" : "done" })) }, null, 2);
const LOG = Array.from({ length: 84 }, (_, i) => `2026-12-21T10:${String(Math.floor(i / 60)).padStart(2, "0")}:${String(i % 60).padStart(2, "0")}Z INFO hub: sync tick ${i}`).join("\n");

test("in the app: / commands, snippets and Smart Paste in a project's discussion; /model outside one", async (t) => {
  const app = await appOn(t, OFFERED);
  const fail = async (e, what) => {
    throw new Error(`${e.message}: ${J(await app.run(`({ value: ${value}, open: ${listOpen}, titles: ${titles}, groups: ${groups} })`))} ${what ?? ""}`);
  };
  try {
    await app.run(spy);
    const project = app.world.projects[0];
    await app.until(offeredNow, 30_000);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
    await app.until(`!!document.querySelector('.comp #msg')`);

    step("/ at the start lists the commands and the snippets' actions");
    await typed(app, "/");
    await app.until(slashOpen).catch((e) => fail(e));
    assert.deepEqual(await app.run(groups), ["Commands", "Snippets"]);
    const all = await app.run(titles);
    for (const t of ["Where it runs", "Insert handoff brief", "Insert structured brief", "Settle idle threads", "Manage snippets"]) assert.ok(all.includes(t), J(all));
    assert.ok(!all.includes("Pin thread"), "no pin before the thread exists");
    assert.equal(await app.run(`document.querySelector('[data-slot=trigger-menu-content] [role=listbox]').getAttribute('aria-label')`), "Commands and snippets");
    assert.ok(!(await app.run(`document.querySelector('[data-slot=trigger-menu-content]').textContent`)).match(/rol_|thr_|prj_/));

    step("typing narrows it; Enter puts the scaffold in with the caret on its first part, sending nothing");
    await typed(app, "Plan: /bri");
    await app.until(`(${titles})[0] === 'Insert structured brief'`).catch((e) => fail(e));
    const before = await app.run(`window.__sent.length`);
    await key(app, "Enter");
    await app.until(`${value}.includes('Goal: ')`).catch((e) => fail(e));
    await app.until(`!(${listOpen})`);
    assert.ok(!(await app.run(value)).includes("/bri"), "the /query is taken out");
    assert.ok((await app.run(value)).startsWith("Plan:\nBrief\nGoal: "), J(await app.run(value)));
    await app.send("Input.insertText", { text: "ship it" });
    await app.until(`${value}.includes('Goal: ship it\\n')`).catch((e) => fail(e, "the caret stood after Goal:"));
    assert.equal(await app.run(`window.__sent.length`), before, "a scaffold sends nothing");

    step("never inside a word, a path, an address or an open fence; Escape keeps the words");
    for (const words of ["see foo/", "see foo/bar", "https://pill.dev/", "/usr/"]) {
      await typed(app, words);
      await new Promise((r) => setTimeout(r, 150));
      assert.equal(await app.run(slashOpen), false, words);
    }
    await typed(app, "```\n");
    await app.send("Input.insertText", { text: "/" });
    await new Promise((r) => setTimeout(r, 150));
    assert.equal(await app.run(listOpen), false, "inside an open fence the / is the code's");
    await typed(app, "/han");
    await app.until(slashOpen).catch((e) => fail(e));
    await key(app, "Escape");
    await app.until(`!(${listOpen})`);
    assert.equal(await app.run(value), "/han");

    step("@ still lists the roles");
    await typed(app, "@");
    await app.until(listOpen).catch((e) => fail(e));
    assert.equal(await app.run(slashOpen), false);
    assert.ok((await app.run(groups)).includes("Roles"), J(await app.run(groups)));

    step("the draft saved as a snippet, then put back by its slug");
    await typed(app, "Release checklist for the hub /snip");
    await app.until(`(${titles})[0] === 'Save draft as snippet'`).catch((e) => fail(e));
    await key(app, "Enter");
    await app.until(`!!document.querySelector('.snp-sheet .snp-b')`).catch((e) => fail(e, "the snippet form"));
    assert.equal(await app.run(`document.querySelector('.snp-sheet .snp-b').value`), "Release checklist for the hub");
    const fill = (sel, v) =>
      app.run(`(() => { const i = document.querySelector(${J(sel)}); const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(i), 'value').set; set.call(i, ${J(v)}); i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    await fill(".snp-sheet .snp-title input", "Release checklist");
    await fill(".snp-sheet .snp-slugf input", "Rel Check");
    await app.until(`document.querySelector('.snp-sheet .snp-slugf input')?.value === 'rel-check'`).catch((e) => fail(e, "the slug as it may be"));
    assert.equal(await app.run(`document.querySelector('.snp-sheet .snp-will').textContent`), "", "its own: nothing more is said of it");
    await app.run(`document.querySelector('.snp-sheet .snp-save').click()`);
    await app.until(`!!document.querySelector('.snp-sheet .snp-row')`).catch((e) => fail(e, "the list after Save"));
    const stored = await app.run(`JSON.parse(localStorage.getItem(${J(`pill:snippets:${project}`)}) ?? '[]')`);
    assert.equal(stored.length, 1);
    assert.equal(stored[0].slug, "rel-check");
    assert.equal(await app.run(`document.querySelector('.snp-sheet .snp-count').textContent`), "Project · 1");
    await key(app, "Escape");
    await app.until(`!document.querySelector('.snp-sheet')`);
    await typed(app, "Use: /rel");
    await app.until(`(${titles})[0] === 'Release checklist'`).catch((e) => fail(e));
    await key(app, "Enter");
    await app.until(`${value} === 'Use: Release checklist for the hub'`).catch((e) => fail(e));

    step("a paste of 84 lines is a chip in the words where it was pasted; two read as Log A and Log B");
    await typed(app, "This is Log A: ");
    await app.run(paste(LOG));
    await app.until(`document.querySelectorAll('.rte:not([data-parked] *) .ich[data-type="paste"]').length === 1`).catch((e) => fail(e, "the first chip"));
    // A chip put in is spaced as a dropped one is: the words typed next follow its space.
    await app.send("Input.insertText", { text: "and this is Log B: " });
    await app.run(paste(JSONP));
    await app.until(`document.querySelectorAll('.rte:not([data-parked] *) .ich[data-type="paste"]').length === 2`).catch((e) => fail(e, "the second chip"));
    const chips = await app.run(`[...document.querySelectorAll('.rte:not([data-parked] *) .ich[data-type="paste"]')].map((c) => c.querySelector('.icht').textContent)`);
    assert.deepEqual(chips, ["Log 84 lines", `JSON ${JSONP.split("\n").length} lines`]);
    const words = await app.run(value);
    assert.match(words, /^This is Log A: \[\[pill:paste:sp_[a-z0-9]+\]\] and this is Log B: \[\[pill:paste:sp_[a-z0-9]+\]\] ?$/, J(words));
    assert.equal((await app.run(`JSON.parse(localStorage.getItem(${J(`pill:pastes:new:${project}`)}) ?? '[]')`)).length, 2, "kept with the draft");
    assert.ok(!(await app.run(`document.querySelector('.cmp:not([data-parked] *)').textContent`)).includes("[[pill:"), "never a raw token on the screen");

    step("a reload keeps the chips where they stood");
    await app.send("Page.reload", {});
    await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
    await app.run(spy);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
    await app.until(`document.querySelectorAll('.rte:not([data-parked] *) .ich[data-type="paste"]').length === 2`, 15_000).catch((e) => fail(e, "the chips after a reload"));
    assert.equal(await app.run(value), words);

    step("Save draft as snippet takes each paste's words in place, never its token");
    await app.run(`(() => { const t = document.querySelector('#msg'); t.focus(); const r = document.createRange(); r.selectNodeContents(t); r.collapse(false); const s = getSelection(); s.removeAllRanges(); s.addRange(r); return true; })()`);
    await app.send("Input.insertText", { text: " /snip" });
    await app.until(`(${titles})[0] === 'Save draft as snippet'`).catch((e) => fail(e));
    await key(app, "Enter");
    await app.until(`!!document.querySelector('.snp-sheet .snp-b')`).catch((e) => fail(e, "the snippet form"));
    const snippetBody = await app.run(`document.querySelector('.snp-sheet .snp-b').value`);
    assert.ok(snippetBody.startsWith(`This is Log A:\n\n${LOG.split("\n")[0]}`) && !snippetBody.includes("[[pill:paste:"), J(snippetBody.slice(0, 200)));
    await key(app, "Escape");
    await app.until(`!document.querySelector('.snp-sheet')`);
    await app.until(`document.querySelectorAll('.rte:not([data-parked] *) .ich[data-type="paste"]').length === 2`);

    step("opened from its chip, changed and saved: its chip says so");
    await app.run(`document.querySelector('.rte:not([data-parked] *) .ich[data-type="paste"]').click()`);
    await app.until(`!!document.querySelector('.pm-sheet .pm-t')`).catch((e) => fail(e, "the paste's editor"));
    assert.equal(await app.run(`document.querySelector('.pm-sheet .pm-t').value`), LOG);
    assert.match(await app.run(`document.querySelector('.pm-sheet .pm-m').textContent`), /^84 lines, \d+\.\d KB$/);
    await app.run(`(() => { const t = document.querySelector('.pm-sheet .pm-t'); const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set; set.call(t, t.value + '\\nEDITED LAST LINE'); t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    await app.run(`document.querySelector('.pm-sheet .pm-save').click()`);
    await app.until(`!document.querySelector('.pm-sheet') && document.querySelector('.rte:not([data-parked] *) .ich[data-type="paste"] .icht').textContent === 'Log 85 lines'`).catch((e) => fail(e, "saved"));

    step("sent with each paste in place of its chip, a blank line apart; the pastes go with the send");
    // The editor's close gives the focus back to the words (`closePaste`): Enter waits for it there.
    await app.until(`document.activeElement === document.querySelector('#msg')`, 5_000).catch((e) => fail(e, "the focus back in the words"));
    await key(app, "Enter");
    await app.until(`window.__sent.some(([n, a]) => n === 'thread.send' && a.text?.includes('EDITED LAST LINE'))`, 15_000).catch((e) => fail(e, "the send"));
    const sent = await app.run(`window.__sent.find(([n, a]) => n === 'thread.send' && a.text?.includes('EDITED LAST LINE'))[1].text`);
    assert.equal(unmarked(sent), `This is Log A:\n\n${LOG}\nEDITED LAST LINE\n\nand this is Log B:\n\n${JSONP}`);
    assert.ok(!sent.includes("[[pill:paste:"), "never a paste's token on the wire");
    assert.equal(await app.run(`localStorage.getItem(${J(`pill:pastes:new:${project}`)})`), null);

    step("/pin in the thread just made");
    // The address changes before the screen does: the thread's own composer, never the new discussion's on its way out.
    await app.until(`location.hash.includes('thr_') && !document.querySelector('.th.fresh') && !!document.querySelector('#th-title') && !!document.querySelector('.th .comp #msg')`, 15_000).catch((e) => fail(e, "the thread's screen"));
    await typed(app, "/pin");
    await app.until(`(${titles})[0] === 'Pin thread'`).catch((e) => fail(e));
    await key(app, "Enter");
    await app.until(`window.__sent.some(([n, a]) => n === 'thread.pin' && a.on === true)`, 10_000).catch((e) => fail(e, "the pin"));
    await app.until(`${value} === ''`);

    const thread = /thr_[0-9A-HJKMNP-TV-Z]{26}/.exec(await app.run(`location.hash`))?.[0];
    assert.ok(thread, "the thread made");

    step("a message waiting on its upload shows a paste's chip by its name, then goes with the paste's words in place");
    const PASTE3 = Array.from({ length: 42 }, (_, i) => `trace ${i}: waiting on the upload`).join("\n");
    await app.run(gate);
    await typed(app, "Trace: ");
    await app.run(paste(PASTE3));
    await app.until(`document.querySelectorAll('.rte:not([data-parked] *) .ich[data-type="paste"]').length === 1`).catch((e) => fail(e, "the chip before the upload"));
    await app.run(pasteFile("shot.png"));
    await app.until(`!!document.querySelector('#msg .ich[data-pending]') && window.__ups.length === 1`, 10_000).catch((e) => fail(e, "the upload held"));
    await app.run(`(document.querySelector('form.comp:not([data-parked] *)').requestSubmit(), true)`);
    // Drawn as a bubble in the thread (sent) or in the composer's strip (queued behind a turn), as the thread stands.
    const waitingSel = `document.querySelector('.th .msgs .me-up, .cmp-up-i')`;
    await app.until(`!!${waitingSel}`, 5_000).catch((e) => fail(e, "the waiting message"));
    const waiting = await app.run(`${waitingSel}.textContent`);
    // The bubble draws the paste's chip; the strip, one line, says its name.
    assert.ok(/Log,? 42 lines/.test(waiting) && !waiting.includes("[[pill:"), J(waiting));
    await app.run(ungate);
    await app.until(`window.__sent.some(([n, a]) => (n === 'thread.send_attached' || n === 'thread.send') && a.text?.includes('trace 41: waiting on the upload'))`, 15_000).catch((e) => fail(e, "sent once the upload was kept"));
    const went = await app.run(`window.__sent.find(([n, a]) => a?.text?.includes('trace 41: waiting on the upload'))[1].text`);
    assert.ok(unmarked(went).startsWith(`Trace:\n\n${PASTE3}`) && !went.includes("[[pill:paste:"), J(went.slice(0, 120)));

    step("Expand inline puts its words where its chip stood, Undo the chip back; Remove takes the chip out, Undo back");
    const PASTE2 = Array.from({ length: 45 }, (_, i) => `row ${i}: the scheduler kept the lease`).join("\n");
    const chip1 = `document.querySelector('.rte:not([data-parked] *) .ich[data-type="paste"]')`;
    const undo = `([...document.querySelectorAll('button')].filter((b) => b.textContent.trim() === 'Undo').pop()?.click(), true)`;
    await typed(app, "See ");
    await app.run(paste(PASTE2));
    await app.until(`!!${chip1}`).catch((e) => fail(e, "the chip in the thread"));
    await app.run(`${chip1}.click()`);
    await app.until(`!!document.querySelector('.pm-sheet .pm-inl')`);
    await app.run(`document.querySelector('.pm-sheet .pm-inl').click()`);
    await app.until(`!${chip1} && ${value}.startsWith('See\\nrow 0: the scheduler')`).catch((e) => fail(e, "expanded in place"));
    await app.run(undo);
    await app.until(`!!${chip1} && ${value}.includes('[[pill:paste:')`).catch((e) => fail(e, "the chip back"));
    await app.run(`${chip1}.click()`);
    await app.until(`!!document.querySelector('.pm-sheet .pm-rm')`);
    await app.run(`document.querySelector('.pm-sheet .pm-rm').click()`);
    await app.until(`!${chip1} && !${value}.includes('[[pill:paste:')`).catch((e) => fail(e, "removed"));
    await app.run(undo);
    await app.until(`!!${chip1}`).catch((e) => fail(e, "the chip back after Remove"));

    step("a chip taken off by its x comes back whole with Cmd/Ctrl+Z");
    await app.run(`${chip1}.querySelector('.icx').click()`);
    await app.until(`!${chip1}`);
    await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "z", code: "KeyZ", modifiers: 2, windowsVirtualKeyCode: 90, nativeVirtualKeyCode: 90 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "z", code: "KeyZ", modifiers: 2, windowsVirtualKeyCode: 90, nativeVirtualKeyCode: 90 });
    await app.until(`!!${chip1} && ${chip1}.querySelector('.icht').textContent === 'Text 45 lines'`).catch((e) => fail(e, "the chip back by undo"));


    step("a secret in a pasted chip is held by the secret guard while a secret ask is open, never sent");
    const TOKEN = "ghp_" + "Z7k2Qm9Lr4Tx8Wp1Ns6Vb3Hc5Jd0Fg2Ya4E";
    const SECRET_PASTE = Array.from({ length: 44 }, (_, i) => (i === 20 ? `export GITHUB_TOKEN=${TOKEN}` : `step ${i}: build the release`)).join("\n");
    await app.send("Input.insertText", { text: " Deploy with this: " });
    await app.run(paste(SECRET_PASTE));
    await app.until(`document.querySelectorAll('.rte:not([data-parked] *) .ich[data-type="paste"]').length === 2`).catch((e) => fail(e, "the secret chip"));
    const raised = hubCmd(app.hub, "ask.raise", { thread, title: "Add the release token", context: "The composer test needs a token.", parts: [{ id: "s", kind: "secret", name: "n14-release-token", what: "A token for the test" }] });
    assert.ok(raised.ok !== false, J(raised).slice(0, 400));
    const ask = await (async () => {
      const end = Date.now() + 15_000;
      for (;;) {
        const a = hubRows(app.hub, "ask").find((x) => x.title === "Add the release token" && x.thread === thread);
        if (a) return a;
        if (Date.now() > end) throw new Error("the secret ask never came");
        await pause();
      }
    })();
    await app.until(`!!__pill.the().row("ask", ${J(ask.id)})`, 15_000);
    await key(app, "Enter");
    await app.until(`!!document.querySelector('.um-secret-cg')`, 5_000).catch((e) => fail(e, "the secret guard"));
    await pause(400);
    assert.equal(await app.run(`window.__sent.filter(([n, a]) => JSON.stringify(a ?? {}).includes(${J(TOKEN)})).length`), 0, "held, not sent");
    assert.equal(await app.run(`document.querySelectorAll('.rte:not([data-parked] *) .ich[data-type="paste"]').length`), 2, "the chips stay");

    step("/model outside a project opens the model picker");
    await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
    await app.until(`!!document.querySelector('.comp #msg')`);
    await typed(app, "/mod");
    await app.until(`(${titles})[0] === 'Switch model & effort'`).catch((e) => fail(e));
    await key(app, "Enter");
    await app.until(`!!document.querySelector('.u-mp[data-open]')`, 5_000).catch((e) => fail(e, "the model picker open"));
    assert.equal(await app.run(value), "");

    // Last: a finger stays on to the end (touch emulation turned off leaves headless Chrome no mouse; browser.mjs).
    step("to a finger, a chip taken off by its x comes back whole with the toast's Undo");
    await key(app, "Escape");
    await app.until(`!document.querySelector('.u-mp[data-open]')`, 5_000).catch((e) => fail(e, "the model picker closed"));
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.until(`matchMedia('(pointer: coarse)').matches && !matchMedia('(any-hover: hover)').matches`, 10_000).catch((e) => fail(e, "a finger"));
    await typed(app, "See ");
    await app.run(paste(PASTE2));
    await app.until(`!!${chip1}`).catch((e) => fail(e, "the chip for a finger"));
    await app.run(`${chip1}.querySelector('.icx').click()`);
    await app.until(`!${chip1} && !${value}.includes('[[pill:paste:')`).catch((e) => fail(e, "taken off by a finger"));
    await app.until(`[...document.querySelectorAll('.u-toast-item')].some((t) => t.textContent.includes('Paste removed'))`, 5_000).catch((e) => fail(e, "the Paste removed toast"));
    await app.run(undo);
    await app.until(`!!${chip1} && ${chip1}.querySelector('.icht').textContent === 'Text 45 lines' && ${value}.includes('[[pill:paste:')`, 5_000).catch((e) => fail(e, "the chip back by the toast's Undo"));
    assert.equal(await app.run(`[...document.querySelectorAll('.u-toast-item')].some((t) => t.textContent.includes('Undo unavailable'))`), false, "the Undo applied");
  } finally {
    await app.close();
  }
});

test("in the app: the snippets' modal: a card says a snippet's words, the filter comes with many, New and the way back", async (t) => {
  const app = await appOn(t, OFFERED);
  const sheet = (sel) => `document.querySelector('.snp-sheet ${sel}')`;
  const has = (sel) => `!!${sheet(sel)}`;
  const text = (sel) => app.run(`${sheet(sel)}?.textContent ?? null`);
  const press = (sel) => app.run(`(${sheet(sel)}.click(), true)`);
  const focused = (sel) => `!!${sheet(sel)} && document.activeElement === ${sheet(sel)}`;
  const names = `[...document.querySelectorAll('.snp-sheet .snp-t')].map((e) => e.textContent)`;
  const fill = (sel, v) =>
    app.run(`(() => { const i = ${sheet(sel)}; Object.getOwnPropertyDescriptor(Object.getPrototypeOf(i), 'value').set.call(i, ${J(v)}); i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
  try {
    const project = app.world.projects[0];
    const kept = `pill:snippets:${project}`;
    const snippet = (n, title, slug, body) => ({ id: `snp_t${n}`, title, slug, body, createdAt: n, updatedAt: n });
    const open = async (list, words = "") => {
      await app.run(`(${list ? `localStorage.setItem(${J(kept)}, ${J(J(list))})` : "0"}, window.dispatchEvent(new StorageEvent('storage', { key: ${J(kept)} })), true)`);
      await typed(app, `${words}/manage`);
      await app.until(`(${titles})[0] === 'Manage snippets'`);
      await key(app, "Enter");
      await app.until(has(".snp-list-v"));
    };
    const shut = async () => {
      await key(app, "Escape");
      await app.until(`!document.querySelector('.snp-sheet')`);
    };
    await app.until(offeredNow, 30_000);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
    await app.until(`!!document.querySelector('.comp #msg')`);
    const lit = `!!document.querySelector('.snp-sheet .snp-ins:focus-visible')`;

    step("none: a few words and New, no filter, no count of nothing");
    await open([]);
    assert.equal(await text(".snp-none p"), "No snippets");
    assert.equal(await text(".snp-count"), "Project");
    assert.equal(await app.run(has(".snp-search")), false);
    assert.equal(await app.run(has(".snp-from")), false, "no draft to keep");
    await app.until(focused(".snp-new"));
    await shut();

    step("one: its name, its slug, its words; the focus on the list and no card chosen, no filter");
    await open([snippet(1, "Ship", "ship", "Ship\n\n- [ ] Tag it\n- Post {{cursor}}\n1. Watch:\nthen rest")]);
    assert.equal(await text(".snp-count"), "Project · 1");
    assert.equal(await text(".snp-slug"), "/ship");
    assert.equal(await text(".snp-p"), "Tag it · Post · Watch: then rest", "run on as one: no title twice, no list marks, no {{cursor}}");
    assert.equal(await app.run(has(".snp-search")), false);
    await app.until(focused(".snp-list"));
    assert.equal(await app.run(lit), false);
    assert.equal(await nameOf(app, ".snp-sheet"), "Snippets Project · 1");

    step("Edit, and its trail back to it with nothing changed");
    await press(".snp-ed");
    await app.until(focused(".snp-title input"));
    assert.equal(await nameOf(app, ".snp-sheet"), "Edit snippet", "the way back is no part of it");
    assert.equal(await text(".u-sheet-h .u-cr-a"), "Snippets");
    assert.equal(await text(".snp-will"), "", "its own slug is not another's");
    await press(".u-sheet-h .u-cr-a");
    await app.until(focused(".snp-ins"));
    assert.equal(await app.run(has(".u-sheet-h .u-cr")), false, "the list is no step of another");

    step("New: an empty prompt is refused, a command's slug says what it gets instead, Ctrl+Enter saves; then it has the focus");
    await press(".snp-new");
    await app.until(focused(".snp-title input"));
    assert.equal(await nameOf(app, ".snp-sheet"), "New snippet");
    await press(".snp-save");
    await app.until(`${has(".snp-why")}`);
    assert.equal(await text(".snp-why"), "Prompt required");
    assert.equal(await app.run(focused(".snp-b")), true);
    await fill(".snp-slugf input", "ship");
    await app.until(`${sheet(".snp-will")}.textContent === 'Saves as /ship-2'`);
    await fill(".snp-slugf input", "model");
    await app.until(`${sheet(".snp-will")}.textContent === 'Saves as /model-2'`);
    await fill(".snp-b", "Pick a model\nfor this");
    await app.until(`${sheet(".snp-title input")}.placeholder === 'Pick a model'`);
    await app.run(`(${sheet(".snp-b")}.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true, bubbles: true, cancelable: true })), true)`);
    await app.until(`document.activeElement?.getAttribute('aria-label') === 'Insert Pick a model'`);
    assert.deepEqual(await app.run(`JSON.parse(localStorage.getItem(${J(kept)})).map((s) => [s.title, s.slug])`), [["Ship", "ship"], ["Pick a model", "model-2"]]);
    assert.equal(await app.run(`document.querySelectorAll('.snp-sheet .snp-l').length`), 2, "each of two lines or more says how many");

    step("Delete: the focus to the one left; Undo puts it back");
    await press(".snp-rm");
    await app.until(`(${names}).join() === 'Pick a model' && ${focused(".snp-ins")}`);
    await app.run(`([...document.querySelectorAll('.u-toast-item button')].find((b) => b.textContent.trim() === 'Undo').click(), true)`);
    await app.until(`(${names}).join() === 'Ship,Pick a model'`);
    await shut();

    step("many: a filter, focused; none found clears it; a card puts its words in at the caret");
    await open(Array.from({ length: 8 }, (_, i) => snippet(i + 1, `Snippet ${i + 1}`, `s-${i + 1}`, `Words of ${i + 1}`)), "Then: ");
    await app.until(focused(".snp-search input"));
    const height = await app.run(`document.querySelector('.snp-sheet').offsetHeight`);
    await app.send("Input.insertText", { text: "of 7" });
    await app.until(`(${names}).join() === 'Snippet 7'`);
    assert.equal(await app.run(`document.querySelector('.snp-sheet').offsetHeight`), height, "filtering never moves the window");
    await fill(".snp-search input", "nothing");
    await app.until(has(".snp-clear"));
    assert.equal(await text(".snp-none p"), "No matches");
    await press(".snp-clear");
    await app.until(`(${names}).length === 8 && ${focused(".snp-search input")}`);

    step("Save draft beside New while there is a draft: its words the new snippet's");
    await press(".snp-from");
    await app.until(has(".snp-b"));
    assert.equal(await app.run(`${sheet(".snp-b")}.value`), "Then:");
    await press(".snp-cancel");
    await app.until(has(".snp-row"));
    await app.run(`(document.querySelectorAll('.snp-sheet .snp-ins')[2].click(), true)`);
    await app.until(`!document.querySelector('.snp-sheet') && ${value} === 'Then: Words of 3'`);

    step("the draft put in anew while they are open, so no caret is known: the one chosen goes in at its end");
    await open(null, "Then: ");
    await app.run(`(document.querySelector('#msg').__api.load('Kept elsewhere:'), true)`);
    // Slow frames: the words have the focus back, the browser's caret with it, well before the snippet goes in.
    await app.run(`(window.__raf = window.requestAnimationFrame, window.requestAnimationFrame = (fn) => window.__raf(() => setTimeout(() => fn(performance.now()), 60)), true)`);
    await app.run(`(document.querySelectorAll('.snp-sheet .snp-ins')[2].click(), true)`);
    await app.until(`!document.querySelector('.snp-sheet') && ${value}.includes('Words of 3')`);
    await app.run(`(window.requestAnimationFrame = window.__raf, true)`);
    assert.equal(await app.run(value), "Kept elsewhere: Words of 3");

    step("a card never says its title twice, however its first line is written; one line is not counted");
    await open([
      snippet(1, "# Migration plan", "", "# Migration plan\n- Freeze writes\n- Backfill"),
      snippet(2, "Check {{cursor}} first", "", "Check {{cursor}} first\nthen ship"),
      snippet(3, "{{cursor}}", "", "{{cursor}}\nfirst\nsecond"),
      snippet(4, "Standup", "standup", "Yesterday, today, blockers"),
    ]);
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.snp-sheet .snp-p')].map((e) => e.textContent)`), ["Freeze writes · Backfill", "then ship", "first · second", "Yesterday, today, blockers"]);
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.snp-sheet .snp-row')].map((r) => r.querySelector('.snp-m')?.textContent ?? null)`), ["3 lines", "2 lines", "3 lines", "/standup"]);
    await shut();

    step("six, filtered, one deleted: the filter and the focus in it stay as it is cleared");
    await open(Array.from({ length: 6 }, (_, i) => snippet(i + 1, `Snippet ${i + 1}`, `s-${i + 1}`, `Words of ${i + 1}`)));
    await app.until(focused(".snp-search input"));
    await app.send("Input.insertText", { text: "of 2" });
    await app.until(`(${names}).join() === 'Snippet 2'`);
    await press(".snp-rm");
    await app.until(has(".snp-clear"));
    await app.run(`(${sheet(".snp-search input")}.focus(), true)`);
    await press(".u-search-x");
    await app.until(`(${names}).length === 5`);
    assert.equal(await app.run(focused(".snp-search input")), true);
    await shut();
  } finally {
    await app.close();
  }
});

test("in the app: Enter in the snippets: the one that opened them, held or pressed twice, puts nothing in; one held on a snippet never sends it", async (t) => {
  const app = await appOn(t, OFFERED);
  const has = (sel) => `!!document.querySelector('.snp-sheet ${sel}')`;
  const focused = (sel) => `${has(sel)} && document.activeElement === document.querySelector('.snp-sheet ${sel}')`;
  const rest = (ms) => new Promise((r) => setTimeout(r, ms));
  try {
    const project = app.world.projects[0];
    const kept = `pill:snippets:${project}`;
    const some = (n) => Array.from({ length: n }, (_, i) => ({ id: `snp_e${i}`, title: `Snippet ${i + 1}`, slug: `s-${i + 1}`, body: `Words of ${i + 1}`, createdAt: i, updatedAt: i }));
    await app.run(spy);
    await app.until(offeredNow, 30_000);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
    await app.until(`!!document.querySelector('.comp #msg')`);
    const sent = () => app.run(`window.__sent.filter(([n]) => n.startsWith('thread.')).map(([n]) => n)`);
    /** The menu's row lit, its Enter still to press. */
    const menu = async (list, words, row = "Manage snippets", query = "/manage") => {
      await app.run(`(localStorage.setItem(${J(kept)}, ${J(J(list))}), window.dispatchEvent(new StorageEvent('storage', { key: ${J(kept)} })), true)`);
      await typed(app, `${words}${query}`);
      await app.until(`(${titles})[0] === ${J(row)}`);
    };
    const shut = async () => {
      await key(app, "Escape");
      await app.until(`!document.querySelector('.snp-sheet')`);
    };
    const nothing = async (what) => {
      await rest(200);
      assert.equal(await app.run(`!!document.querySelector('.snp-sheet')`), true, `${what}: still open`);
      assert.equal((await app.run(value)).trim(), "Then:", `${what}: nothing put in`);
      assert.deepEqual(await sent(), [], `${what}: nothing sent`);
    };

    for (const [n, what] of [[0, "none"], [2, "a few"], [8, "many, on the filter"]]) {
      step(`${what}: the Enter that opens them held, then pressed twice`);
      await menu(some(n), "Then: ");
      await holdEnter(app, 700);
      await nothing(`${what}, held`);
      await shut();
      await menu(some(n), "Then: ");
      await holdEnter(app);
      await rest(250);
      if (n) {
        await holdEnter(app);
        await nothing(`${what}, twice`);
      }
      await shut();
    }

    step("Save draft as snippet, held: the form waits, nothing saved");
    await menu([], "Then: ", "Save draft as snippet", "/snip");
    await holdEnter(app, 700);
    await app.until(has(".snp-b"));
    await nothing("the form");
    assert.equal(await app.run(`localStorage.getItem(${J(kept)}) === '[]' || localStorage.getItem(${J(kept)}) === null`), true);
    await shut();

    step("Down and Up through them; Enter held on one puts it in once, as it is let go, and sends nothing");
    await menu(some(3), "Then: ");
    await holdEnter(app);
    await app.until(focused(".snp-list"));
    const at = `document.activeElement?.getAttribute('aria-label')`;
    for (const [k, to] of [["ArrowDown", "Snippet 1"], ["ArrowDown", "Snippet 2"], ["ArrowDown", "Snippet 3"], ["ArrowDown", "Snippet 3"], ["ArrowUp", "Snippet 2"]]) {
      await key(app, k);
      await app.until(`${at} === 'Insert ${to}'`);
    }
    await holdEnter(app, 700);
    await app.until(`!document.querySelector('.snp-sheet') && ${value} === 'Then: Words of 2'`);
    await rest(200);
    assert.deepEqual(await sent(), []);

    step("from the filter: Down to the first it found and Up back; Enter held puts that one in, once, and sends nothing");
    await menu(some(8), "Then: ");
    await holdEnter(app);
    await app.until(focused(".snp-search input"));
    await app.send("Input.insertText", { text: "of 7" });
    await app.until(`document.querySelectorAll('.snp-sheet .snp-row').length === 1`);
    await key(app, "ArrowDown");
    await app.until(`${at} === 'Insert Snippet 7'`);
    await key(app, "ArrowUp");
    await app.until(focused(".snp-search input"));

    step("a key the input method holds is its own: Down picks its word, and Enter confirms it and puts nothing in");
    /** A key given to what has the focus, as a browser gives one: whether its own effect was left to it. */
    const give = (type, k, more = {}) =>
      app.run(`document.activeElement.dispatchEvent(new KeyboardEvent(${J(type)}, { key: ${J(k)}, bubbles: true, cancelable: true, ...${J(more)} }))`);
    for (const ime of [{ isComposing: true, keyCode: 229 }, { isComposing: true }, { keyCode: 229 }]) {
      for (const k of ["ArrowDown", "ArrowUp"]) {
        assert.equal(await give("keydown", k, ime), true, `${k} ${J(ime)} left to the input method`);
        assert.equal(await app.run(focused(".snp-search input")), true, `${k} ${J(ime)}: the focus stays in the filter`);
      }
      // An Enter whose release never came (the window left while it was down), then one that confirms a word.
      await give("keydown", "Enter", { keyCode: 13 });
      await give("keydown", "Enter", ime);
      await give("keyup", "Enter", { keyCode: 13 });
      await nothing(`Enter ${J(ime)}`);
    }

    await holdEnter(app, 700);
    await app.until(`!document.querySelector('.snp-sheet') && ${value} === 'Then: Words of 7'`);
    await rest(200);
    assert.deepEqual(await sent(), []);
  } finally {
    await app.close();
  }
});

const chipCount = `document.querySelectorAll('.rte:not([data-parked] *) .ich[data-type="paste"]').length`;
/** The words inserted at the caret, as typed after what is there. */
const more = (app, text) => app.send("Input.insertText", { text });
/** Still no list a while after the words were typed (it opens in the same task they come in). */
async function noList(app, what) {
  await pause(300);
  assert.equal(await app.run(listOpen), false, what);
}
const ctrlSpace = async (app) => {
  for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: " ", code: "Space", modifiers: 2, windowsVirtualKeyCode: 32, nativeVirtualKeyCode: 32 });
};

test("on a hub that does not offer it: / is a character, a long paste is words, and a draft's chip from before still opens and goes with its words", async (t) => {
  // Every hub offers it unless told to leave it out.
  const app = await appOn(t, { PILL_HUB_FEATURES: `-composer_superpowers,${UNSYNCED}` });
  const fail = async (e, what) => {
    throw new Error(`${e.message}: ${J(await app.run(`({ value: ${value}.slice(0, 300), open: ${listOpen}, chips: ${chipCount} })`))} ${what ?? ""}`);
  };
  try {
    await app.until("__pill.the().status.caughtUp === true && Array.isArray(__pill.the().status.features)", 30_000);
    assert.equal(await app.run(offeredNow), false, "left out by name");
    await app.run(spy);
    const project = app.world.projects[0];
    const draftOfNew = `localStorage.getItem(${J(`pill:draft:new:${project}`)})`;
    const pastesOfNew = `localStorage.getItem(${J(`pill:pastes:new:${project}`)})`;
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
    await app.until(`!!document.querySelector('.comp #msg')`);

    step("off: / opens nothing, however it is typed; @ still lists the roles");
    for (const words of ["/", "/bri", "Plan: /model", "Release notes /snip"]) {
      await typed(app, words);
      await noList(app, words);
      assert.equal(await app.run(value), words);
      await ctrlSpace(app);
      await noList(app, `${words}, asked for by its shortcut`);
      assert.equal((await app.run(value)).trim(), words);
    }
    assert.equal(await app.run(`!!document.querySelector('.snp-sheet, .u-mp[data-open]')`), false);
    await typed(app, "@");
    await app.until(listOpen).catch((e) => fail(e, "the @ list"));
    assert.ok((await app.run(groups)).includes("Roles"), J(await app.run(groups)));
    assert.equal(await app.run(`document.querySelector('[data-slot=trigger-menu-content] [role=listbox]').getAttribute('aria-label')`), "Roles, projects, threads, outcomes, tasks and views");
    await key(app, "Escape");
    await app.until(`!(${listOpen})`);

    step("off: a paste of 84 lines is words in the field, no chip and nothing kept beside the draft");
    await typed(app, "");
    await app.run(paste(LOG));
    await app.until(`${value}.includes('sync tick 83')`).catch((e) => fail(e, "the pasted words"));
    assert.equal((await app.run(value)).trim(), LOG);
    assert.equal(await app.run(chipCount), 0);
    assert.equal(await app.run(pastesOfNew), null);
    assert.ok((await app.run(draftOfNew))?.includes("sync tick 83"), "kept as any words are");

    step("off: a draft's chip from before is drawn, opened, changed, and sent with its words");
    await typed(app, "");
    // Another place's composer on screen while the draft is written, so nothing of this one's is kept over it.
    await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
    await app.until(`!location.hash.includes(${J(project)}) && !!document.querySelector('.comp #msg')`);
    await pause(300);
    await app.run(`(() => {
      localStorage.setItem(${J(`pill:pastes:new:${project}`)}, ${J(J([{ id: "sp_before1", text: LOG, at: 1797878000000 }]))});
      localStorage.setItem(${J(`pill:draft:new:${project}`)}, "See [[pill:paste:sp_before1]] for the ticks");
      return true;
    })()`);
    await app.send("Page.reload", {});
    await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
    await app.run(spy);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
    await app.until(`${chipCount} === 1`, 15_000).catch((e) => fail(e, "the draft's chip"));
    await app.until("__pill.the().status.caughtUp === true && Array.isArray(__pill.the().status.features)", 30_000);
    assert.equal(await app.run(offeredNow), false);
    assert.equal(await app.run(`document.querySelector('.rte:not([data-parked] *) .ich[data-type="paste"] .icht').textContent`), "Log 84 lines");
    assert.ok(!(await app.run(`document.querySelector('.cmp:not([data-parked] *)').textContent`)).includes("[[pill:"), "never a raw token on the screen");
    await app.run(`document.querySelector('.rte:not([data-parked] *) .ich[data-type="paste"]').click()`);
    await app.until(`document.querySelector('.pm-sheet .pm-t')?.value === ${J(LOG)}`).catch((e) => fail(e, "the paste's editor"));
    await app.run(`(() => { const t = document.querySelector('.pm-sheet .pm-t'); const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set; set.call(t, t.value + '\\nONE MORE LINE'); t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    await app.run(`document.querySelector('.pm-sheet .pm-save').click()`);
    await app.until(`!document.querySelector('.pm-sheet') && document.querySelector('.rte:not([data-parked] *) .ich[data-type="paste"] .icht')?.textContent === 'Log 85 lines'`).catch((e) => fail(e, "saved"));
    await app.until(`document.activeElement === document.querySelector('#msg')`, 5_000).catch((e) => fail(e, "the focus back in the words"));
    await key(app, "Enter");
    await app.until(`window.__sent.some(([n, a]) => n === 'thread.send' && a.text?.includes('ONE MORE LINE'))`, 15_000).catch((e) => fail(e, "the send"));
    const sent = await app.run(`window.__sent.find(([n, a]) => n === 'thread.send' && a.text?.includes('ONE MORE LINE'))[1].text`);
    assert.equal(unmarked(sent), `See\n\n${LOG}\nONE MORE LINE\n\nfor the ticks`);
    assert.equal(await app.run(`JSON.stringify(window.__sent).includes('[[pill:paste:')`), false, "never a paste's token on the wire");
  } finally {
    await app.close();
  }
});

/**
 * The hub's word on the part held back from the page, then given and taken as `__offer` says: the engine's own status
 * message (`Status.features`, the welcome's) with the word left out, as before the first welcome or from a hub that
 * does not say it, and the last one told again as it changes, as the next welcome's is. All else is as the engine said.
 */
const HOLD_WORD = `(() => {
  const F = ${J(FEATURE)};
  const Real = globalThis.Worker;
  const told = new Map();
  let offered = false;
  const as = (d) => (offered ? d : { ...d, status: { ...d.status, features: d.status.features?.filter((f) => f !== F) } });
  const tell = (fn, d) => fn(new MessageEvent("message", { data: as(d) }));
  globalThis.Worker = class extends Real {
    addEventListener(type, fn, o) {
      if (type !== "message" || typeof fn !== "function") return super.addEventListener(type, fn, o);
      super.addEventListener(type, (e) => {
        if (e.data?.op !== "status") return fn(e);
        told.set(fn, e.data);
        tell(fn, e.data);
      }, o);
    }
  };
  globalThis.__heard = () => [...told.values()].some((d) => d.status.features?.includes(F));
  globalThis.__offer = (on) => { offered = on; for (const [fn, d] of told) tell(fn, d); return true; };
})()`;

test("a composer left open follows the hub's word: / and Smart Paste come with a welcome, and go with one, the words and chips kept", async (t) => {
  const app = await appOn(t, OFFERED);
  const fail = async (e, what) => {
    throw new Error(`${e.message}: ${J(await app.run(`({ value: ${value}.slice(0, 300), open: ${listOpen}, titles: ${titles}, chips: ${chipCount}, offered: ${offeredNow} })`))} ${what ?? ""}`);
  };
  const offer = async (on) => {
    await app.run(`__offer(${on})`);
    await app.until(`${offeredNow} === ${on}`);
    await pause(100);
  };
  const same = async (what) => assert.equal(await app.run("window.__field === document.querySelector('#msg') && window.__field.isConnected"), true, `the same composer all the while: ${what}`);
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: HOLD_WORD });
    await app.send("Page.reload", {});
    await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && typeof __offer === 'function'", 30_000);
    await app.until("__heard()", 30_000);
    assert.equal(await app.run(offeredNow), false, "the hub's word held back");
    await app.run(spy);
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
    await app.until(`!!document.querySelector('.comp #msg')`);
    await app.run("(window.__field = document.querySelector('#msg'), true)");

    step("before the word: a / and a long paste are words");
    await typed(app, "");
    await app.run(paste(LOG));
    await app.until(`${value}.includes('sync tick 83')`).catch((e) => fail(e, "the pasted words"));
    assert.equal(await app.run(chipCount), 0);
    await typed(app, "Plan: /");
    await noList(app, "before the word");

    step("the word comes: the list never opens by itself, and opens at the next letter of the / already typed");
    await offer(true);
    await noList(app, "nothing typed since");
    await more(app, "b");
    await app.until(slashOpen).catch((e) => fail(e, "the list once offered"));
    assert.equal(await app.run(`(${titles})[0]`), "Insert structured brief");
    await same("offered");

    step("the word goes while the list is open: it closes, the words stay, and no key is the list's");
    await offer(false);
    await app.until(`!(${listOpen})`).catch((e) => fail(e, "the list closed"));
    assert.equal(await app.run(value), "Plan: /b");
    await more(app, "ri");
    await noList(app, "typed on");
    assert.equal(await app.run(value), "Plan: /bri");
    const before = await app.run("window.__sent.length");
    await key(app, "Tab");
    await pause();
    assert.equal(await app.run(value), "Plan: /bri", "Tab takes no row");
    assert.equal(await app.run("window.__sent.length"), before);

    step("the @ list is left open as the word comes and goes");
    await typed(app, "@");
    await app.until(listOpen).catch((e) => fail(e, "the @ list"));
    await offer(true);
    assert.equal(await app.run(`${listOpen} && !(${slashOpen})`), true, "as it comes");
    await offer(false);
    assert.equal(await app.run(`${listOpen} && !(${slashOpen})`), true, "as it goes");
    await key(app, "Escape");
    await app.until(`!(${listOpen})`);

    step("the word goes while the snippets are open: they close, the words stay");
    await offer(true);
    await typed(app, "Keep these words /manage");
    await app.until(`(${titles})[0] === 'Manage snippets'`).catch((e) => fail(e));
    await key(app, "Enter");
    await app.until(`!!document.querySelector('.snp-sheet')`).catch((e) => fail(e, "the snippets"));
    await offer(false);
    await app.until(`!document.querySelector('.snp-sheet')`).catch((e) => fail(e, "the snippets closed"));
    assert.equal((await app.run(value)).trim(), "Keep these words");

    step("a chip made while offered: its editor stays open as the word goes, and it is sent with its words");
    await offer(true);
    await typed(app, "Here: ");
    await app.run(paste(LOG));
    await app.until(`${chipCount} === 1`).catch((e) => fail(e, "the chip once offered"));
    await app.run(`document.querySelector('.rte:not([data-parked] *) .ich[data-type="paste"]').click()`);
    await app.until(`document.querySelector('.pm-sheet .pm-t')?.value === ${J(LOG)}`).catch((e) => fail(e, "the paste's editor"));
    await offer(false);
    await pause(400);
    assert.equal(await app.run(`document.querySelector('.pm-sheet .pm-t')?.value === ${J(LOG)}`), true, "the editor still open");
    await app.run(`(() => { const t = document.querySelector('.pm-sheet .pm-t'); const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set; set.call(t, t.value + '\\nSAVED WHILE OFF'); t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    await app.run(`document.querySelector('.pm-sheet .pm-save').click()`);
    await app.until(`!document.querySelector('.pm-sheet') && document.querySelector('.rte:not([data-parked] *) .ich[data-type="paste"] .icht')?.textContent === 'Log 85 lines'`).catch((e) => fail(e, "saved"));
    await app.until(`document.activeElement === document.querySelector('#msg')`, 5_000).catch((e) => fail(e, "the focus back in the words"));
    // A second long paste, now that it is not offered: words, beside the chip.
    const SECOND = Array.from({ length: 41 }, (_, i) => `second ${i}: words in the field`).join("\n");
    await app.run(paste(SECOND));
    await app.until(`${value}.includes('second 40: words in the field')`).catch((e) => fail(e, "the second paste's words"));
    assert.equal(await app.run(chipCount), 1);
    await same("to the send");
    await key(app, "Enter");
    await app.until(`window.__sent.some(([n, a]) => n === 'thread.send' && a.text?.includes('SAVED WHILE OFF'))`, 15_000).catch((e) => fail(e, "the send"));
    const sent = await app.run(`window.__sent.find(([n, a]) => n === 'thread.send' && a.text?.includes('SAVED WHILE OFF'))[1].text`);
    assert.ok(unmarked(sent).startsWith(`Here:\n\n${LOG}\nSAVED WHILE OFF\n`) && sent.endsWith(SECOND), J(sent.slice(-200)));
    assert.equal(await app.run(`JSON.stringify(window.__sent).includes('[[pill:paste:')`), false, "never a paste's token on the wire");
  } finally {
    await app.close();
  }
});

test("on a hub that does not say it reads a sent paste's marks, a paste goes as its words alone: from Send, after an upload, and in an edit", { timeout: 300_000 }, async (t) => {
  const app = await appOn(t, BEFORE_SENT_CHIPS);
  const fail = async (e, what) => {
    throw new Error(`${e.message}: ${J(await app.run(`({ value: ${value}, sent: (window.__sent ?? []).map(([n, a]) => [n, String(a?.text ?? '').slice(0, 120)]) })`))} ${what ?? ""}`);
  };
  const went = (words) => `window.__sent.filter(([n, a]) => /^thread\\.(send|steer|send_attached|edit)$/.test(n) && a.text?.includes(${J(words)}))`;
  try {
    await app.until(offeredNow, 30_000);
    assert.equal(await app.run(`__pill.the().status.features.includes("feat:sent_paste_chips")`), false);
    await ownThread(app, "Older hub");
    await app.run(spy);

    step("sent: its words, no mark");
    await typed(app, "See ");
    await app.run(paste(LOG));
    await app.until(`${chipCount} === 1`).catch((e) => fail(e, "the chip in the composer"));
    await key(app, "Enter");
    await app.until(`${went("sync tick 83")}.length === 1`, 15_000).catch((e) => fail(e, "the send"));
    assert.equal(await app.run(`${went("sync tick 83")}[0][1].text`), `See\n\n${LOG}`);
    await app.until(`[...document.querySelectorAll('.th article.me[data-k]')].some((m) => m.textContent.includes('sync tick 83'))`, 60_000).catch((e) => fail(e, "drawn as words"));

    step("edited: words again");
    await app.until(`!!document.querySelector('.th article.me[data-k] .me-edit')`, 30_000).catch((e) => fail(e, "Edit"));
    await app.run(`document.querySelector('.th article.me[data-k] .me-edit').click()`);
    await app.until(`!!document.querySelector('.me-ed-t')`);
    await app.run(`(() => { const t = document.querySelector('.me-ed-t'); Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, t.value.replace('See', 'Look at')); t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    await app.run(`document.querySelector('.me-ed').requestSubmit()`);
    await app.until(`${went("Look at")}.length === 1`, 10_000).catch((e) => fail(e, "the edit"));

    step("behind an upload: words too");
    const WAITED = Array.from({ length: 42 }, (_, i) => `trace ${i}: waiting on the upload`).join("\n");
    await app.run(gate);
    await typed(app, "Trace: ");
    await app.run(paste(WAITED));
    await app.until(`${chipCount} === 1`).catch((e) => fail(e, "the chip before the upload"));
    await app.run(pasteFile("shot.png"));
    await app.until(`!!document.querySelector('#msg .ich[data-pending]') && window.__ups.length === 1`, 10_000).catch((e) => fail(e, "the upload held"));
    await app.run(`(document.querySelector('form.comp:not([data-parked] *)').requestSubmit(), true)`);
    await app.until(`!!document.querySelector('.th .msgs .me-up, .cmp-up-i')`, 5_000).catch((e) => fail(e, "the waiting message"));
    await app.run(ungate);
    // Given to the turn the edit started while it runs; that turn ended meanwhile, once more as a message (`steerAttached`).
    await app.until(`${went("trace 41")}.length > 0`, 15_000).catch((e) => fail(e, "sent once the upload was kept"));
    await app.until(`!document.querySelector('.th .msgs .me-up, .cmp-up-i')`, 15_000).catch((e) => fail(e, "taken"));
    const waited = await app.run(`${went("trace 41")}.map(([, a]) => [a.steer === true, a.text])`);
    assert.ok(waited.filter(([steer]) => !steer).length <= 1 && waited.filter(([steer]) => steer).length <= 1, J(waited.map(([steer]) => steer)));
    for (const [, text] of waited) assert.ok(text.startsWith(`Trace:\n\n${WAITED}`));
    assert.equal(await app.run(`JSON.stringify(window.__sent).includes('pill:paste')`), false, "no mark ever sent");
  } finally {
    await app.close();
  }
});

test("a long paste keeps its chip once sent: after a reload, opened to read, copied, brought back by Up, edited; an outside sender's marks are words", { timeout: 300_000 }, async (t) => {
  const app = await appOn(t, OFFERED, { threads: 2 });
  const sentChips = `[...document.querySelectorAll('.th .msgs .me .ech[data-paste]')]`;
  const fail = async (e, what) => {
    throw new Error(`${e.message}: ${J(await app.run(`({ value: ${value}, me: [...document.querySelectorAll('.th .msgs .me')].slice(-3).map((m) => m.outerHTML.slice(0, 700)), sheet: document.querySelector('.pm-sheet')?.outerHTML.slice(0, 600) ?? null })`))} ${what ?? ""}`);
  };
  const say = async (thread, entries) => {
    const r = await fetch(`http://127.0.0.1:${app.port}/__demo/say`, { method: "POST", body: J({ thread, entries }) }).then((x) => x.json());
    assert.ok(r.ok, J(r));
  };
  try {
    await app.until(offeredNow, 30_000);
    const own = await ownThread(app, "Sent pastes");
    await app.run(spy);

    step("drawn as chips from Send, in the words where they stood");
    await typed(app, "This is Log A: ");
    await app.run(paste(LOG));
    await app.until(`${chipCount} === 1`).catch((e) => fail(e, "the first chip"));
    await app.send("Input.insertText", { text: "and this is Log B: " });
    await app.run(paste(JSONP));
    await app.until(`${chipCount} === 2`).catch((e) => fail(e, "the second chip"));
    // Watched from Send: the marks are never drawn, not for a frame.
    await app.run(`(() => { window.__marks = 0; const look = () => { if (/pill:paste/.test(document.querySelector('.th')?.textContent ?? '')) window.__marks++; }; new MutationObserver(look).observe(document.body, { childList: true, subtree: true, characterData: true }); return true; })()`);
    await key(app, "Enter");
    await app.until(`${sentChips}.length === 2`, 15_000).catch((e) => fail(e, "the chips in the bubble"));
    const label = `JSON ${JSONP.split("\n").length} lines`;
    const bubbleWords = `${sentChips}[0].closest('.utx').textContent`;
    assert.equal(await app.run(bubbleWords), `This is Log A: Log 84 lines and this is Log B: ${label}`);
    const wire = await app.run(`window.__sent.find(([n]) => n === 'thread.send')[1].text`);
    assert.equal(unmarked(wire), `This is Log A:\n\n${LOG}\n\nand this is Log B:\n\n${JSONP}`);

    step("and after the page is loaded again, from the hub's copy");
    await app.until(`[...document.querySelectorAll('.th .msgs article.me[data-k] .ech[data-paste]')].length === 2`, 60_000).catch((e) => fail(e, "the transcript's copy"));
    assert.equal(await app.run("window.__marks"), 0);
    await app.send("Page.reload", {});
    await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
    await app.run(spy);
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(own.id)} } })`);
    await app.until(`${sentChips}.length === 2`, 30_000).catch((e) => fail(e, "the chips after a reload"));
    assert.equal(await app.run(bubbleWords), `This is Log A: Log 84 lines and this is Log B: ${label}`);
    assert.equal(await app.run(`${sentChips}[0].getAttribute('aria-label')`), "Open pasted Log, 84 lines");

    step("pressed, it opens to read: its words whole, in no field, with Copy and Close alone");
    await app.run(`(Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: async (t) => { window.__copied = t; } } }), true)`);
    await app.run(`${sentChips}[0].click()`);
    await app.until(`document.querySelector('.pm-sheet pre.pm-t')?.textContent === ${J(LOG)}`).catch((e) => fail(e, "the viewer"));
    assert.match(await app.run(`document.querySelector('.pm-sheet .pm-m').textContent`), /^84 lines, \d+\.\d KB$/);
    assert.equal(await app.run(`document.querySelectorAll('.pm-sheet :is(textarea, input, [contenteditable]), .pm-sheet .pm-a').length`), 0);
    await app.run(`document.querySelector('.pm-sheet .pm-cp').click()`);
    await app.until(`window.__copied === ${J(LOG)}`, 5_000).catch((e) => fail(e, "copied"));
    await key(app, "Escape");
    await app.until(`!document.querySelector('.pm-sheet')`).catch((e) => fail(e, "closed"));

    step("Copy on the message takes its words, no mark among them");
    await app.run(`(window.__copied = null, ${sentChips}[0].closest('article.me').querySelector('.me-copy').click(), true)`);
    await app.until(`window.__copied === ${J(unmarked(wire))}`, 5_000).catch((e) => fail(e, "the message copied"));

    step("Up brings it back with its chips, to change and send again");
    await typed(app, "");
    await key(app, "ArrowUp");
    await app.until(`${chipCount} === 2`, 15_000).catch((e) => fail(e, "the chips back in the composer"));
    assert.match(await app.run(value), /^This is Log A: \[\[pill:paste:sp_[a-z0-9]+\]\] and this is Log B: \[\[pill:paste:sp_[a-z0-9]+\]\]$/i);
    await app.run(`document.querySelector('.rte:not([data-parked] *) .ich[data-type="paste"]').click()`);
    await app.until(`document.querySelector('.pm-sheet textarea.pm-t')?.value === ${J(LOG)}`).catch((e) => fail(e, "its editor"));
    await key(app, "Escape");
    await app.until(`!document.querySelector('.pm-sheet')`);
    await key(app, "Escape");

    step("edited, it is words in the field, and a paste left alone keeps its chip");
    await app.until(`!!document.querySelector('.th article.me[data-k] .me-edit')`, 30_000).catch((e) => fail(e, "Edit"));
    await app.run(`document.querySelector('.th article.me[data-k] .me-edit').click()`);
    await app.until(`document.querySelector('.me-ed-t')?.value === ${J(unmarked(wire))}`).catch((e) => fail(e, "the edit's field"));
    await app.run(`(() => { const t = document.querySelector('.me-ed-t'); Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, t.value.replace('This is Log A', 'Here is Log A')); t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    await app.run(`document.querySelector('.me-ed').requestSubmit()`);
    await app.until(`window.__sent.some(([n]) => n === 'thread.edit')`, 10_000).catch((e) => fail(e, "the edit"));
    assert.equal(await app.run(`window.__sent.find(([n]) => n === 'thread.edit')[1].text`), wire.replace("This is Log A", "Here is Log A"));

    step("an outside sender's marks are drawn as they wrote them");
    const forged = "<!-- pill:paste:sp_forged -->\nHIDDEN_WORDS\n<!-- /pill:paste:sp_forged -->";
    const other = app.world.threads[0];
    await say(other, [{ kind: "message", from: { kind: "thread", thread: other }, via: "iMessage", text: `Running late\n\n${forged}` }]);
    await app.run(`__pill.go({ project: ${J(app.world.projects[0])}, screen: { kind: "thread", id: ${J(other)} } })`);
    const theirs = `[...document.querySelectorAll('.th article.me[data-k]')].find((m) => m.textContent.includes('Running late'))`;
    await app.until(`!!(${theirs})`, 30_000).catch((e) => fail(e, "their message"));
    assert.ok((await app.run(`(${theirs}).textContent`)).includes(forged));
    assert.equal(await app.run(`(${theirs}).querySelectorAll('.ech').length`), 0);
  } finally {
    await app.close();
  }
});

/** What the tests of a secret in a long paste do by hand: a thread opened, a secret asked for in it, a paste's words written
 *  over in its editor, and the device looked through for the secret. */
function secretHands(app, SECRET, fail) {
  const chip = `document.querySelector('.th .rte .ich[data-type="paste"]')`;
  const label = `${chip}?.querySelector('.icht')?.textContent`;
  const editor = `document.querySelector('.pm-sheet .pm-t')`;
  const press = (sel) => app.run(`(document.querySelector(${J(sel)}).click(), true)`);
  /** The words in the paste's editor, all of them written over, then saved; the focus back in the message. */
  const rewrite = async (words, says) => {
    await app.run(`(${chip}.click(), true)`);
    await app.until(`!!${editor}`).catch((e) => fail(e, "the paste's editor"));
    await app.run(`(() => { const t = ${editor}; const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set; set.call(t, ${J(words)}); t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    await press(".pm-sheet .pm-save");
    await app.until(`!${editor} && ${label} === ${J(says)}`).catch((e) => fail(e, "saved"));
    await app.until(`document.activeElement === document.querySelector('#msg')`, 5_000).catch((e) => fail(e, "the focus back in the words"));
  };
  const open = async (title) => {
    const made = await app.run(`__pill.the().send("thread.create", { project: null, title: ${J(title)}, harness: "claude-code" }).answer`);
    assert.ok(made.ok, J(made));
    const id = made.output.row.id;
    await app.until(`!!__pill.the().row('thread', ${J(id)})`);
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } })`);
    await settledOn(app, id).catch((e) => fail(e, "the new thread's composer"));
    return id;
  };
  const askSecret = async (thread, name, more = {}) => {
    const title = `Add ${name}`;
    const out = hubCmd(app.hub, "ask.raise", { thread, title, context: "The release pipeline needs it to push the tagged build.", parts: [{ id: "s", kind: "secret", name, what: "A token to push the release with", service: "GitHub" }], ...more });
    assert.ok(out.ok !== false, J(out).slice(0, 400));
    const ask = hubRows(app.hub, "ask").find((a) => a.title === title && a.state === "open")?.id;
    assert.ok(ask, "the ask is open");
    await app.until(`!!__pill.the().row('ask', ${J(ask)})`, 15_000);
    await pause(300);
    return ask;
  };
  /** The ask closed, unanswered: no secret is asked for in its thread any more. */
  const closeAsk = async (ask) => {
    const out = hubCmd(app.hub, "ask.withdraw", { ask });
    assert.ok(out.ok !== false, J(out).slice(0, 400));
    await app.until(`__pill.the().row('ask', ${J(ask)})?.state !== 'open'`, 15_000).catch((e) => fail(e, "the ask closed"));
    await pause(300);
  };
  const [draftOf, pastesOf, dictatedOf] = ["draft", "pastes", "dictated"].map((part) => (id) => `localStorage.getItem(${J(`pill:${part}:`)} + ${J(id)})`);
  /** Nothing of the secret in the device's stores or the drafts' journal, nor written to a store even for a moment. */
  const clean = async (id, what) => {
    assert.deepEqual(await app.run(`[${draftOf(id)}, ${pastesOf(id)}, ${dictatedOf(id)}]`), [null, null, null], `no draft kept: ${what}`);
    assert.deepEqual(await app.run("window.__wrote"), [], `never written: ${what}`);
    assert.equal(await app.run(`JSON.stringify([Object.entries(localStorage), Object.entries(sessionStorage)]).includes(${J(SECRET)})`), false, `not in a store: ${what}`);
    await app.until(`${journaled}.then((r) => !JSON.stringify(r).includes(${J(SECRET)}) && !r[${J(`pill:dictated:${id}`)}])`, 5_000).catch((e) => fail(e, `the journal: ${what}`));
  };
  /** Every write of the secret to a store of the device from here on, by its name. */
  const watchWrites = () =>
    app.run(`(() => { window.__wrote = []; const set = Storage.prototype.setItem; Storage.prototype.setItem = function (k, v) { if (String(v).includes(${J(SECRET)})) window.__wrote.push(k); return set.call(this, k, v); }; return true; })()`);
  return { press, rewrite, open, askSecret, closeAsk, draftOf, pastesOf, dictatedOf, clean, watchWrites };
}

test("a long paste with a secret in it, while a secret is asked for in its thread: held at its send, back by Edit, and never on the device", { timeout: 300_000 }, async (t) => {
  const app = await appOn(t, OFFERED);
  // Made here, so no scanner takes it for a real one.
  const SECRET = ["ghp", "PASTE", "not", "a", "real", "token", "42"].join("_");
  const WITH = `${LOG}\n2026-12-21T10:01:24Z INFO hub: token ${SECRET}`;
  const chip = `document.querySelector('.th .rte .ich[data-type="paste"]')`;
  const label = `${chip}?.querySelector('.icht')?.textContent`;
  const editor = `document.querySelector('.pm-sheet .pm-t')`;
  const bubble = `document.querySelector('.th .msgs article.me-up.me-up-dic')`;
  const guard = `document.querySelector('.um-secret-cg')`;
  const fail = async (e, what) => {
    throw new Error(`${e.message}: ${J(await app.run(`({ value: ${value}?.slice(0, 300), label: ${label}, editor: !!${editor}, guard: !!${guard}, bubble: ${bubble}?.innerText, place: location.hash, wrote: window.__wrote, store: Object.keys(localStorage).filter((k) => /^pill:(draft|pastes):/.test(k)) })`))} ${what ?? ""}`);
  };
  const { press, rewrite, open, askSecret, draftOf, pastesOf, clean, watchWrites } = secretHands(app, SECRET, fail);
  try {
    await app.until(offeredNow, 30_000);
    await app.run(spy);
    await watchWrites();

    step("a dictated send with a paste: the composer empties, the bubble names the paste");
    const T = await open("Paste and speak");
    await typed(app, "Deploy log: ");
    await app.run(paste(WITH));
    await app.until(`${label} === 'Log 85 lines'`).catch((e) => fail(e, "the chip"));
    assert.ok((await app.run(pastesOf(T)))?.includes(SECRET), "kept with the draft while no secret is asked for");
    await app.run(`__pill.dictation.stage("recording")`);
    await app.until(`!!document.querySelector('form.comp:not([data-parked] *).comp-rec .vcb')`);
    await app.run(`__pill.dictation.stage("working")`);
    await app.until(`!!document.querySelector('.vcb .vcb-send:not(:disabled)')`);
    await press(".vcb .vcb-send");
    await app.until(`!document.querySelector('form.comp:not([data-parked] *).comp-rec') && !!${bubble}`).catch((e) => fail(e, "the bubble"));
    assert.equal(await app.run(chipCount), 0);
    const waiting = await app.run(`${bubble}.innerText`);
    assert.ok(waiting.includes("Deploy log:") && waiting.includes("Log 85 lines") && !waiting.includes("[[pill:"), J(waiting));

    step("a secret asked for before the words come: held, with Edit and no Retry, nothing sent");
    await askSecret(T, "paste-held-token");
    await app.run("(window.__wrote = [], true)");
    assert.equal(await app.run(`__pill.dictation.settle({ ok: true, text: "from the build box" })`), true);
    await app.until(`${bubble}?.dataset.phase === 'error'`, 10_000).catch((e) => fail(e, "held"));
    assert.match(await app.run(`${bubble}.innerText`), /Looks like a secret/);
    assert.deepEqual(await app.run(`[!!${bubble}.querySelector('.me-up-retry'), !!${bubble}.querySelector('.me-up-b')]`), [false, true]);
    const messages = `window.__sent.filter(([n]) => /^thread\\.(send|steer|send_attached)$/.test(n))`;
    assert.deepEqual(await app.run(messages), []);
    await clean(T, "held in its bubble");

    step("Edit: the words, the chip and what was said are back, and none of it is kept on the device");
    await press(".th .msgs article.me-up .me-up-b");
    await app.until(`!${bubble} && ${label} === 'Log 85 lines' && ${value}.includes('from the build box')`, 5_000).catch((e) => fail(e, "back in the composer"));
    assert.ok((await app.run(value)).startsWith("Deploy log: [[pill:paste:"), J(await app.run(value)));
    await clean(T, "after Edit");
    await app.run(`(document.querySelector('#msg').focus(), true)`);
    await more(app, " today");
    await app.until(`${value}.includes('today')`);
    await clean(T, "typed on");
    await rewrite(`${WITH}\nONE MORE LINE`, "Log 86 lines");
    await clean(T, "the paste changed in its editor");

    step("Send: the guard holds it, chip and all; Send as words sends every word of it, signed as spoken");
    await key(app, "Enter");
    await app.until(`!!${guard}`, 5_000).catch((e) => fail(e, "the guard"));
    assert.deepEqual(await app.run(messages), []);
    assert.equal(await app.run(label), "Log 86 lines");
    await clean(T, "held by the guard");
    await press(".um-secret-cg .um-secret-acts .u-btn:not(.pri)");
    await app.until(`${messages}.length === 1`, 15_000).catch((e) => fail(e, "the send"));
    const sent = await app.run(`${messages}[0][1].text`);
    assert.ok(unmarked(sent).startsWith(`Deploy log:\n\n${WITH}\nONE MORE LINE\n\n`), J(sent.slice(0, 200)));
    for (const said of ["from the build box", "today", "[Sent with dictation"]) assert.ok(sent.includes(said), `${said}: ${J(sent.slice(-400))}`);
    assert.ok(!sent.includes("[[pill:paste:"), "never a paste's token on the wire");

    step("a paste kept before the secret was asked for: the guard's hold takes it off the device, the chip stays");
    const T2 = await open("Kept before");
    await typed(app, "See ");
    await app.run(paste(WITH));
    await app.until(`${label} === 'Log 85 lines' && ${pastesOf(T2)}?.includes(${J(SECRET)}) && ${draftOf(T2)}?.includes('[[pill:paste:')`).catch((e) => fail(e, "kept"));
    await askSecret(T2, "paste-kept-token");
    await app.run("(window.__wrote = [], document.querySelector('#msg').focus(), true)");
    await key(app, "Enter");
    await app.until(`!!${guard}`, 5_000).catch((e) => fail(e, "the guard"));
    assert.equal(await app.run(label), "Log 85 lines");
    await clean(T2, "held by the guard");

    step("the secret taken out in the paste's editor: the draft is kept again, whole; put back, it goes again");
    await rewrite(LOG, "Log 84 lines");
    await app.until(`${pastesOf(T2)}?.includes('sync tick 83') && ${draftOf(T2)}?.includes('[[pill:paste:')`, 5_000).catch((e) => fail(e, "kept again"));
    assert.deepEqual(await app.run("window.__wrote"), [], "never with the words as they were");
    await rewrite(WITH, "Log 85 lines");
    await clean(T2, "put back");

    step("Move it to the secret field: all of the words go there, and the composer keeps nothing");
    await key(app, "Enter");
    await app.until(`!!${guard}`, 5_000).catch((e) => fail(e, "the guard again"));
    await press(".um-secret-cg .um-secret-acts .u-btn.pri");
    await app.until(`[...document.querySelectorAll('.um-secret-in')].some((f) => f.value.includes(${J(SECRET)}))`, 15_000).catch((e) => fail(e, "in the secret field"));
    assert.equal(await app.run(chipCount), 0);
    await clean(T2, "moved");
    assert.equal(await app.run(`${messages}.length`), 1, "nothing more sent");
  } finally {
    await app.close();
  }
});

/** Another tab of this device (drafts.test.mjs's own): the same storage, its own page. */
async function sameDevice(app) {
  const { targetId } = await app.cdp("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await app.cdp("Target.attachToTarget", { targetId, flatten: true });
  await app.cdp("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false }, sessionId);
  await app.cdp("Page.enable", {}, sessionId);
  await app.cdp("Page.addScriptToEvaluateOnNewDocument", { source: "globalThis.__PILL_TEST__ = true;" }, sessionId);
  await app.cdp("Page.navigate", { url: `http://127.0.0.1:${app.port}/` }, sessionId);
  const run = async (expression) => {
    const r = await app.cdp("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true }, sessionId);
    if (r.exceptionDetails) throw new Error(J(r.exceptionDetails).slice(0, 1500));
    return r.result.value;
  };
  const until = async (expression, ms = 15_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time (the other tab): ${expression}`);
      await pause(50);
    }
  };
  await until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
  return { run, until, close: () => app.cdp("Target.closeTarget", { targetId }) };
}
/** A draft's records in the journal (`draftJournal.ts`), by name. */
const journaled = `new Promise((done, fail) => {
  const open = indexedDB.open('pill-drafts-v1');
  open.onerror = () => fail(open.error);
  open.onsuccess = () => {
    try {
      const all = open.result.transaction('entries').objectStore('entries').getAll();
      all.onerror = () => fail(all.error);
      all.onsuccess = () => done(Object.fromEntries(all.result.map((r) => [r.name, r.value])));
    } catch (e) {
      fail(e);
    } finally {
      open.result.close();
    }
  };
})`;

test("a paste's chip follows its draft: changed or thrown away in another tab, and put right after an older copy of the store", async (t) => {
  const app = await appOn(t, OFFERED);
  const chip = `document.querySelector('.th .rte .ich[data-type="paste"]')`;
  const label = `${chip}?.querySelector('.icht')?.textContent`;
  const editor = `document.querySelector('.pm-sheet .pm-t')`;
  const fail = async (e, what) => {
    throw new Error(`${e.message}: ${J(await app.run(`({ value: ${value}?.slice(0, 300), label: ${label}, editor: !!${editor}, store: Object.keys(localStorage).filter((k) => /^pill:(draft|pastes):/.test(k)) })`))} ${what ?? ""}`);
  };
  const append = (words) => `(() => { const t = ${editor}; const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set; set.call(t, t.value + ${J(`\n${words}`)}); t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
  const press = (sel) => `(document.querySelector(${J(sel)}).click(), true)`;
  try {
    const project = app.world.projects[0];
    const names = [`pill:draft:new:${project}`, `pill:pastes:new:${project}`];
    const [words, kept] = names.map((n) => `localStorage.getItem(${J(n)})`);
    const show = async (at, kind = "new") => {
      await at.run(`__pill.go({ project: ${J(project)}, screen: { kind: ${J(kind)} } })`);
      await at.until(kind === "new" ? `!!document.querySelector('.comp #msg')` : `!document.querySelector('.comp #msg')`, 20_000);
    };
    /** The draft thrown away by its row in the sidebar, in the other tab. */
    const discardThere = async (tab) => {
      await show(tab, "wiki");
      await tab.until(`!!document.querySelector('.col li.ndr button[aria-label="Discard draft"]')`);
      await tab.run(press('.col li.ndr button[aria-label="Discard draft"]'));
      await tab.until(`${words} === null && ${kept} === null`);
    };
    const withChip = async (lead) => {
      await typed(app, lead);
      await app.run(paste(LOG));
      await app.until(`${label} === 'Log 84 lines'`).catch((e) => fail(e, "the chip"));
    };
    await app.until(offeredNow, 30_000);
    await show(app);
    await withChip("Ticks: ");
    const tab = await sameDevice(app);
    try {
      step("changed in another tab: the chip here says so, and opens on the changed words");
      await show(tab);
      await tab.until(`${label} === 'Log 84 lines'`);
      await tab.run(`(${chip}.click(), true)`);
      await tab.until(`!!${editor}`);
      await tab.run(append("FROM THE OTHER TAB"));
      await tab.run(press(".pm-sheet .pm-save"));
      await app.until(`${label} === 'Log 85 lines'`).catch((e) => fail(e, "the chip follows"));
      await app.run(`(${chip}.click(), true)`);
      await app.until(`${editor}?.value.endsWith('FROM THE OTHER TAB')`).catch((e) => fail(e, "opened on them"));

      step("thrown away there while its editor is open here: the editor stays, and Save keeps the draft again, whole");
      await discardThere(tab);
      await pause(400);
      assert.equal(await app.run(`!!${editor} && !!${chip}`), true, "nothing taken from under the editor");
      await app.run(append("SAVED HERE"));
      await app.run(press(".pm-sheet .pm-save"));
      await app.until(`!${editor} && ${label} === 'Log 86 lines'`).catch((e) => fail(e, "saved"));
      await app.until(`${words}?.includes('[[pill:paste:') && ${kept}?.includes('SAVED HERE')`).catch((e) => fail(e, "both kept again"));

      step("thrown away there, the editor let go here with nothing changed: the field empties, and nothing is kept again");
      await app.run(`(${chip}.click(), true)`);
      await app.until(`!!${editor}`);
      await discardThere(tab);
      await pause(300);
      await app.run(press(".pm-sheet .pm-no"));
      await app.until(`!${editor} && !${chip} && ${value} === ''`).catch((e) => fail(e, "the field follows"));
      await app.run(`(() => {
        for (const v of ['hidden', 'visible']) {
          Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => v });
          document.dispatchEvent(new Event('visibilitychange'));
        }
        delete document.visibilityState;
        return true;
      })()`);
      await pause(400);
      assert.deepEqual(await app.run(`[${words}, ${kept}]`), [null, null]);
    } finally {
      await tab.close();
    }

    /** The page started again on the store as `copy` had it, put back after all the page writes itself as it goes. */
    const DRAFTS = "/^pill:(draft|pastes|cites|notes|refs|dictated|drafts):/";
    const copy = () => app.run(`JSON.stringify(Object.entries(localStorage).filter(([k]) => ${DRAFTS}.test(k)))`);
    const startOn = async (was) => {
      await app.run(`(() => { addEventListener('pagehide', () => { for (const k of Object.keys(localStorage)) if (${DRAFTS}.test(k)) localStorage.removeItem(k); for (const [k, v] of ${was}) localStorage.setItem(k, v); }); window.__before = true; location.reload(); return true; })()`);
      await app.until("!window.__before && typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
      await show(app);
    };

    step("a page started on an older copy from before the paste: the chip is back, and sent with its words");
    await typed(app, "Older words");
    let was = await copy();
    await withChip("Newer: ");
    await app.until(`${journaled}.then((r) => !!r[${J(names[0])}]?.includes('[[pill:paste:') && !!r[${J(names[1])}])`);
    await startOn(was);
    await app.until(`${label} === 'Log 84 lines' && ${value}.startsWith('Newer: ')`).catch((e) => fail(e, "given back"));
    await app.run(spy);
    await app.run(`(document.querySelector('#msg').focus(), true)`);
    was = await copy();
    await key(app, "Enter");
    await app.until(`window.__sent.some(([n, a]) => n === 'thread.send' && a.text?.startsWith('Newer:'))`, 15_000).catch((e) => fail(e, "the send"));
    assert.equal(unmarked(await app.run(`window.__sent.find(([n, a]) => n === 'thread.send' && a.text?.startsWith('Newer:'))[1].text`)), `Newer:\n\n${LOG}`);

    step("a page started on an older copy with what was sent: neither the words nor the paste are back");
    await app.until(`${journaled}.then((r) => r[${J(names[0])}] === null && r[${J(names[1])}] === null)`, 15_000);
    await startOn(was);
    await app.until(`${words} === null && ${kept} === null`).catch((e) => fail(e, "put right"));
    await app.until(`!${chip} && ${value} === ''`).catch((e) => fail(e, "nothing in the field"));
  } finally {
    await app.close();
  }
});

/** The parts every test below shares: a paste with a secret in it, and what is on screen when a wait fails. */
function secretPaste(app) {
  const SECRET = ["ghp", "HELD", "not", "a", "real", "token", "42"].join("_");
  const WITH = `${LOG}\n2026-12-21T10:01:24Z INFO hub: token ${SECRET}`;
  const chip = `document.querySelector('.th .rte .ich[data-type="paste"]')`;
  const label = `${chip}?.querySelector('.icht')?.textContent`;
  const editor = `document.querySelector('.pm-sheet .pm-t')`;
  const guard = `document.querySelector('.um-secret-cg')`;
  const messages = `window.__sent.filter(([n]) => /^thread\\.(send|steer|send_attached)$/.test(n))`;
  const fail = async (e, what) => {
    throw new Error(`${e.message}: ${J(await app.run(`({ value: ${value}?.slice(0, 300), label: ${label}, editor: !!${editor}, guard: !!${guard}, place: location.hash, wrote: window.__wrote, sent: ${messages}.length, store: Object.keys(localStorage).filter((k) => /^pill:(draft|pastes):/.test(k)) })`))} ${what ?? ""}`);
  };
  const undo = `([...document.querySelectorAll('button')].filter((b) => b.textContent.trim() === 'Undo').pop()?.click(), true)`;
  const goTo = async (id) => {
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } })`);
    await settledOn(app, id).catch((e) => fail(e, "the thread's composer"));
  };
  /** A paste with the secret, in words of its own, kept with `id`'s draft as no secret is asked for yet. */
  const kept = async (hands, id) => {
    await typed(app, "See ");
    await app.until(`${value} === 'See '`, 5_000).catch((e) => fail(e, "the words before the paste"));
    await app.run(paste(WITH));
    await app.until(`${label} === 'Log 85 lines' && ${value}.startsWith('See ') && ${hands.pastesOf(id)}?.includes(${J(SECRET)}) && ${hands.draftOf(id)}?.includes('[[pill:paste:')`).catch((e) => fail(e, "kept with the draft"));
  };
  return { SECRET, WITH, chip, label, editor, guard, messages, fail, undo, goTo, kept, hands: secretHands(app, SECRET, fail) };
}

test("while a secret is asked for: a paste's chip taken out takes its words off the device at once, Undo brings them back; Expand inline keeps nothing", { timeout: 300_000 }, async (t) => {
  const app = await appOn(t, OFFERED);
  const { SECRET, chip, label, editor, fail, undo, kept, hands } = secretPaste(app);
  const { press, open, askSecret, pastesOf, draftOf, clean, watchWrites } = hands;
  /** Off the device, the words left kept as any draft. */
  const gone = async (id, what) => {
    await app.until(`!${chip} && ${pastesOf(id)} === null && ${draftOf(id)} !== null && !${draftOf(id)}.includes('[[pill:paste:')`, 5_000).catch((e) => fail(e, what));
    assert.equal(await app.run(`JSON.stringify([Object.entries(localStorage), Object.entries(sessionStorage)]).includes(${J(SECRET)})`), false, `not in a store: ${what}`);
    await app.until(`${journaled}.then((r) => !JSON.stringify(r).includes(${J(SECRET)}))`, 5_000).catch((e) => fail(e, `the journal: ${what}`));
    assert.deepEqual(await app.run("window.__wrote"), [], `never written: ${what}`);
  };
  const back = async (id, what) => {
    await app.until(`${label} === 'Log 85 lines' && ${value}.includes('[[pill:paste:')`, 5_000).catch((e) => fail(e, what));
    await clean(id, what);
    await app.run(`(${chip}.click(), true)`);
    await app.until(`${editor}?.value.includes(${J(SECRET)})`, 5_000).catch((e) => fail(e, `${what}, whole`));
    await press(".pm-sheet .pm-no");
    await app.until(`!${editor} && document.activeElement === document.querySelector('#msg')`, 5_000).catch((e) => fail(e, "the editor let go"));
  };
  try {
    await app.until(offeredNow, 30_000);
    await app.run(spy);
    await watchWrites();

    step("Remove in its editor");
    const T1 = await open("Removed in the editor");
    await kept(hands, T1);
    await askSecret(T1, "chip-editor-token");
    assert.ok((await app.run(pastesOf(T1)))?.includes(SECRET), "on the device until something is changed");
    await app.run("(window.__wrote = [], true)");
    await app.run(`(${chip}.click(), true)`);
    await app.until(`!!${editor}`).catch((e) => fail(e, "the editor"));
    await press(".pm-sheet .pm-rm");
    await gone(T1, "removed in the editor");
    await app.run(undo);
    await back(T1, "back by the toast's Undo");

    step("its x, and Cmd/Ctrl+Z");
    const T2 = await open("Taken off by its x");
    await kept(hands, T2);
    await askSecret(T2, "chip-x-token");
    await app.run("(window.__wrote = [], true)");
    await app.run(`(${chip}.querySelector('.icx').click(), true)`);
    await gone(T2, "taken off by its x");
    for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "z", code: "KeyZ", modifiers: 2, windowsVirtualKeyCode: 90, nativeVirtualKeyCode: 90 });
    await back(T2, "back by undo");

    step("Backspace");
    const T3 = await open("Backspaced");
    await kept(hands, T3);
    await askSecret(T3, "chip-backspace-token");
    await app.run("(window.__wrote = [], document.querySelector('#msg').focus(), true)");
    // The first may take the space after the chip, or pick the chip: pressed until it is gone, never past the words.
    for (let i = 0; i < 3 && (await app.run(`!!${chip}`)); i++) {
      for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8, nativeVirtualKeyCode: 8 });
      await pause();
    }
    await gone(T3, "backspaced");

    step("Expand inline: the words in place, none of them kept; Undo the chip back, nor then");
    const T4 = await open("Expanded");
    await kept(hands, T4);
    await askSecret(T4, "chip-expand-token");
    await app.run("(window.__wrote = [], true)");
    await app.run(`(${chip}.click(), true)`);
    await app.until(`!!document.querySelector('.pm-sheet .pm-inl')`).catch((e) => fail(e, "the editor"));
    await press(".pm-sheet .pm-inl");
    await app.until(`!${chip} && ${value}.includes('sync tick 83') && ${value}.includes(${J(SECRET)})`, 5_000).catch((e) => fail(e, "expanded in place"));
    await clean(T4, "expanded");
    await app.run(undo);
    await back(T4, "the chip back after Expand");
  } finally {
    await app.close();
  }
});

test("a draft held off the device while a secret is asked for: there again on coming back to its thread, gone once sent, moved or the page loaded again", { timeout: 300_000 }, async (t) => {
  const app = await appOn(t, OFFERED);
  const { SECRET, label, guard, messages, fail, goTo, kept, hands } = secretPaste(app);
  const { press, open, askSecret, draftOf, clean, watchWrites } = hands;
  const held = async (id, words, what) => {
    await app.until(`${label} === 'Log 85 lines' && ${words.map((w) => `${value}.includes(${J(w)})`).join(" && ")}`, 10_000).catch((e) => fail(e, what));
    await clean(id, what);
  };
  const empty = async (what) => {
    await app.until(`${value} === ''`, 10_000).catch((e) => fail(e, what));
    assert.equal(await app.run(chipCount), 0, what);
  };
  try {
    await app.until(offeredNow, 30_000);
    await app.run(spy);
    await watchWrites();
    const AWAY = await open("Elsewhere");
    const T = await open("Held here");
    await kept(hands, T);
    await askSecret(T, "held-draft-token");
    await app.run("(window.__wrote = [], document.querySelector('#msg').focus(), true)");

    step("typed on, then another thread and back: the words and the chip, whole, and nothing on the device");
    await more(app, " typed on");
    await held(T, ["See ", "typed on"], "typed on");
    await goTo(AWAY);
    assert.equal(await app.run(value), "", "the other thread's own draft");
    await clean(T, "away");
    await goTo(T);
    await held(T, ["See ", "typed on"], "back");

    step("by a screen with no composer, and typed on again there");
    await app.run(`__pill.go({ project: null, screen: { kind: "settings" } })`);
    await app.until(`!document.querySelector('.th #msg')`, 15_000).catch((e) => fail(e, "away from the thread"));
    await goTo(T);
    await held(T, ["See ", "typed on"], "back from settings");
    await app.run(`(document.querySelector('#msg').focus(), true)`);
    await more(app, " and more");
    await held(T, ["and more"], "typed on after");

    step("words the store was given meanwhile come after the held ones, all of them held");
    await goTo(AWAY);
    await inAnotherTab(app, T, async (tab) => {
      await tab.run(`(() => { const t = document.querySelector('#msg'); t.focus(); t.value = "from another tab"; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
      await app.until(`${draftOf(T)} === 'from another tab'`).catch((e) => fail(e, "the other tab's words"));
    });
    await goTo(T);
    await held(T, ["and more", "from another tab"], "joined");
    assert.ok((await app.run(value)).endsWith("\n\nfrom another tab"));

    step("held by the guard, away and back: the words, and no stale guard; Send as words lets go of them");
    await key(app, "Enter");
    await app.until(`!!${guard}`, 5_000).catch((e) => fail(e, "the guard"));
    await goTo(AWAY);
    await goTo(T);
    await held(T, ["See ", "from another tab"], "after the guard");
    assert.equal(await app.run(`!!${guard}`), false, "no stale guard");
    await app.run(`(document.querySelector('#msg').focus(), true)`);
    await key(app, "Enter");
    await app.until(`!!${guard}`, 5_000).catch((e) => fail(e, "the guard again"));
    await press(".um-secret-cg .um-secret-acts .u-btn:not(.pri)");
    await app.until(`${messages}.length === 1`, 15_000).catch((e) => fail(e, "the send"));
    const sent = await app.run(`${messages}[0][1].text`);
    assert.ok(sent.includes(SECRET) && sent.includes("from another tab") && !sent.includes("[[pill:paste:"), J(sent.slice(-300)));
    await empty("sent");
    await goTo(AWAY);
    await goTo(T);
    await empty("nothing back once sent");

    step("held by the guard as its words stood on the device before, away and back, then moved: nothing back");
    const M = await open("Moved from here");
    await kept(hands, M);
    await askSecret(M, "moved-draft-token");
    await app.run("(window.__wrote = [], document.querySelector('#msg').focus(), true)");
    await key(app, "Enter");
    await app.until(`!!${guard}`, 5_000).catch((e) => fail(e, "the guard"));
    await goTo(AWAY);
    await goTo(M);
    await held(M, ["See "], "held by the guard alone");
    await app.run(`(document.querySelector('#msg').focus(), true)`);
    await key(app, "Enter");
    await app.until(`!!${guard}`, 5_000).catch((e) => fail(e, "the guard on coming back"));
    await press(".um-secret-cg .um-secret-acts .u-btn.pri");
    await empty("moved");
    await goTo(AWAY);
    await goTo(M);
    await empty("nothing back once moved");

    step("the page loaded again: nothing is left of it");
    const L = await open("Loaded again");
    await kept(hands, L);
    await askSecret(L, "reloaded-draft-token");
    await app.run("(window.__wrote = [], document.querySelector('#msg').focus(), true)");
    await more(app, " typed on");
    await held(L, ["typed on"], "held before the page goes");
    await app.send("Page.reload", {});
    await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp === true", 30_000);
    await goTo(L);
    await empty("nothing back after a reload");
    assert.equal(await app.run(`JSON.stringify([Object.entries(localStorage), Object.entries(sessionStorage)]).includes(${J(SECRET)})`), false);
  } finally {
    await app.close();
  }
});

/** Another tab of the device on `id`'s thread, where a draft held here shows nothing, for `write` to write in; then closed. */
async function inAnotherTab(app, id, write) {
  const tab = await sameDevice(app);
  try {
    await tab.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } })`);
    await settledOn(tab, id);
    assert.equal(await tab.run(value), "", "held by the page that has it alone");
    await write(tab);
  } finally {
    await tab.close();
  }
}

test("a held draft joined with another tab's: a mark either had stays with it, and once the ask has closed nothing is kept until the member types", { timeout: 300_000 }, async (t) => {
  const app = await appOn(t, OFFERED);
  const { SECRET, label, fail, goTo, kept, hands } = secretPaste(app);
  const { open, askSecret, closeAsk, draftOf, pastesOf, dictatedOf, clean, watchWrites } = hands;
  const pill = `!!document.querySelector('form.comp:not([data-parked] *) .vcd-pill')`;
  const joined = (words) => `${label} === 'Log 85 lines' && ${value}.startsWith('See ') && ${value}.endsWith(${J(`\n\n${words}`)})`;
  /** Held in `title`'s thread, which is then left. */
  const heldThenLeft = async (title, name) => {
    const id = await open(title);
    await kept(hands, id);
    const ask = await askSecret(id, name);
    await app.run("(window.__wrote = [], document.querySelector('#msg').focus(), true)");
    await more(app, " typed on");
    await app.until(`${value}.includes('typed on')`, 5_000).catch((e) => fail(e, "typed on"));
    await clean(id, "held");
    await goTo(AWAY);
    return { id, ask };
  };
  let AWAY;
  try {
    await app.until(offeredNow, 30_000);
    await app.run(spy);
    await watchWrites();
    AWAY = await open("Elsewhere");

    step("typed here, spoken in another tab: the joined words keep the mark, across threads");
    const S = await heldThenLeft("Spoken there", "joined-spoken-token");
    await inAnotherTab(app, S.id, async (tab) => {
      await tab.run(`__pill.dictation.stage("recording")`);
      await tab.run(`__pill.dictation.stage(null, { text: "spoken there" })`);
      await app.until(`${draftOf(S.id)} === 'spoken there' && ${dictatedOf(S.id)} === '1'`).catch((e) => fail(e, "the other tab's words, spoken"));
      await pause(300);
    });
    for (const what of ["joined", "away and back"]) {
      await goTo(S.id);
      await app.until(`${joined("spoken there")} && ${pill}`, 10_000).catch((e) => fail(e, what));
      await clean(S.id, what);
      await goTo(AWAY);
      assert.equal(await app.run(pill), false, "the other thread's own draft");
    }

    step("the ask closed meanwhile: joined on coming back, and the device as the other tab left it");
    const C = await heldThenLeft("Closed meanwhile", "joined-closed-token");
    await inAnotherTab(app, C.id, async (tab) => {
      await tab.run(`(() => { const t = document.querySelector('#msg'); t.focus(); t.value = "from another tab"; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
      await app.until(`${draftOf(C.id)} === 'from another tab'`).catch((e) => fail(e, "the other tab's words"));
      await pause(300);
    });
    await closeAsk(C.ask);
    const untouched = async (what) => {
      await app.until(joined("from another tab"), 10_000).catch((e) => fail(e, what));
      assert.equal((await app.run(value)).split("from another tab").length, 2, `once: ${what}`);
      // The page put away and shown again keeps what was typed: nothing was.
      await app.run(`(() => {
        for (const v of ['hidden', 'visible']) {
          Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => v });
          document.dispatchEvent(new Event('visibilitychange'));
        }
        delete document.visibilityState;
        return true;
      })()`);
      await pause(400);
      assert.deepEqual(await app.run(`[${draftOf(C.id)}, ${pastesOf(C.id)}]`), ["from another tab", null], what);
      assert.deepEqual(await app.run("window.__wrote"), [], `never written: ${what}`);
      assert.equal(await app.run(`${journaled}.then((r) => JSON.stringify(r).includes(${J(SECRET)}))`), false, `the journal: ${what}`);
    };
    await goTo(C.id);
    await untouched("back");
    await goTo(AWAY);
    await goTo(C.id);
    await untouched("back again");

    step("typed on: kept as any draft, whole");
    await app.run(`(document.querySelector('#msg').focus(), true)`);
    await more(app, "!");
    await app.until(`${draftOf(C.id)}?.includes('[[pill:paste:') && /from another tab/.test(${draftOf(C.id)}) && ${draftOf(C.id)}.includes('!') && ${pastesOf(C.id)}?.includes(${J(SECRET)})`, 5_000).catch((e) => fail(e, "kept once typed on"));
  } finally {
    await app.close();
  }
});

test("a held draft with another tab left open on its thread: typed on, it takes none of that tab's mark; once the ask has closed it follows that tab's edits and its send, and no key writes older words over them", { timeout: 300_000 }, async (t) => {
  const app = await appOn(t, OFFERED);
  const { SECRET, label, fail, goTo, kept, hands } = secretPaste(app);
  const { open, askSecret, closeAsk, draftOf, pastesOf, dictatedOf, clean, watchWrites } = hands;
  const pill = `!!document.querySelector('form.comp:not([data-parked] *) .vcd-pill')`;
  /** The held words here, then `words` as the other tab has them now, or alone. */
  const shows = (words, own = " typed on") => `${label} === 'Log 85 lines' && ${value}.startsWith('See ') && ${value}.trimEnd().endsWith(${J(words ? `${own}\n\n${words}` : own)})`;
  /** Typed here, on `title`'s thread, while a secret is asked for in it. */
  const heldIn = async (title, name) => {
    const id = await open(title);
    await kept(hands, id);
    const ask = await askSecret(id, name);
    await app.run("(window.__wrote = [], document.querySelector('#msg').focus(), true)");
    await more(app, " typed on");
    await app.until(shows(""), 5_000).catch((e) => fail(e, "typed on"));
    // This thread's alone: an earlier one's draft, its ask closed, is on the device by right.
    assert.deepEqual(await app.run(`[${draftOf(id)}, ${pastesOf(id)}, ${dictatedOf(id)}, window.__wrote]`), [null, null, null, []], "held");
    return { id, ask };
  };
  const writes = async (tab, id, words) => {
    await tab.run(`(() => { const t = document.querySelector('#msg'); t.focus(); t.value = ${J(words)}; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    await app.until(`${draftOf(id)} === ${J(words)}`).catch((e) => fail(e, `the other tab's words: ${words}`));
  };
  const speaks = async (tab, id) => {
    await tab.run(`__pill.dictation.stage("recording")`);
    await tab.run(`__pill.dictation.stage(null, { text: "spoken there" })`);
    await app.until(`${draftOf(id)} === 'spoken there' && ${dictatedOf(id)} === '1'`).catch((e) => fail(e, "the other tab's words, spoken"));
    await pause(300);
  };
  /** Shown here, and the device as the other tab left it. */
  const follows = async (id, words, what) => {
    await app.until(shows(words), 10_000).catch((e) => fail(e, what));
    await pause(300);
    assert.deepEqual(await app.run(`[${draftOf(id)}, ${pastesOf(id)}]`), [words || null, null], what);
    assert.deepEqual(await app.run("window.__wrote"), [], `never written: ${what}`);
  };
  const type = async (text) => {
    await app.run(`(document.querySelector('#msg').focus(), true)`);
    await more(app, text);
  };
  try {
    await app.until(offeredNow, 30_000);
    // Typed in here with the other tab in front.
    await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    await app.run(spy);
    await watchWrites();
    const AWAY = await open("Elsewhere");

    step("typed here, spoken in the other tab meanwhile, typed on: the words here alone, and no mark on them");
    const S = await heldIn("Typed over it", "typed-over-token");
    await inAnotherTab(app, S.id, async (tab) => {
      await speaks(tab, S.id);
      assert.equal(await app.run(shows("")), true, "held as it was");
      await type(" and on");
      await app.until(`${shows("", " typed on and on")} && ${draftOf(S.id)} === null`, 5_000).catch((e) => fail(e, "typed on"));
    });
    await goTo(AWAY);
    await goTo(S.id);
    await app.until(shows("", " typed on and on"), 10_000).catch((e) => fail(e, "back"));
    await pause(300);
    assert.equal(await app.run(pill), false, "typed, never spoken");
    await clean(S.id, "back");

    step("the same with the ask closed before the next key: kept as any draft, and no mark on the device");
    const K = await heldIn("Kept over it", "kept-over-token");
    await inAnotherTab(app, K.id, async (tab) => {
      await speaks(tab, K.id);
      await closeAsk(K.ask);
      await type("!");
      await app.until(`${draftOf(K.id)}?.endsWith('typed on!') && ${pastesOf(K.id)}?.includes(${J(SECRET)})`, 5_000).catch((e) => fail(e, "kept"));
      await pause(300);
      assert.equal(await app.run(dictatedOf(K.id)), null, "typed, never spoken: kept");
      assert.equal(await app.run(pill), false, "typed, never spoken: shown");
    });

    for (const sent of [false, true]) {
      step(`joined and not kept, the other tab ${sent ? "edits, then sends" : "edits"}: followed, and the next key keeps ${sent ? "none of what went" : "its newer words"}`);
      const C = await heldIn(sent ? "Sent there" : "Edited there", sent ? "sent-there-token" : "edited-there-token");
      await goTo(AWAY);
      await inAnotherTab(app, C.id, async (tab) => {
        await writes(tab, C.id, "first words");
        await closeAsk(C.ask);
        await goTo(C.id);
        await follows(C.id, "first words", "joined");
        await writes(tab, C.id, "first words, and more");
        await follows(C.id, "first words, and more", "added to there");
        // Put before what it had: no words given back by a page that is gone, which would be kept at once.
        await writes(tab, C.id, "above\n\nfirst words, and more");
        await follows(C.id, "above\n\nfirst words, and more", "written above there");
        await writes(tab, C.id, "newer words");
        await follows(C.id, "newer words", "written over there");
        if (sent) {
          await tab.run(`(document.querySelector('form.comp:not([data-parked] *)').requestSubmit(), true)`);
          await tab.until(`${value} === ''`);
          await follows(C.id, "", "sent there");
        }
        await type("!");
        await app.until(`${draftOf(C.id)}?.includes('!') && ${pastesOf(C.id)}?.includes(${J(SECRET)})`, 5_000).catch((e) => fail(e, "kept once typed on"));
        const now = await app.run(draftOf(C.id));
        // Wherever the caret stood: all but the key typed.
        const whole = now.replace("!", "").trimEnd();
        assert.ok(whole.startsWith("See [[pill:paste:") && whole.endsWith(sent ? " typed on" : " typed on\n\nnewer words") && !whole.includes("first words"), now);
        // The other tab follows in its turn: both show one draft.
        await tab.until(`${value} === ${J(now)}`);
      });
    }
  } finally {
    await app.close();
  }
});

test("a held draft comes back after a queued message's edit, let go or saved: whole, and none of it on the device", { timeout: 300_000 }, async (t) => {
  const app = await appOn(t, OFFERED);
  const { label, fail, goTo, kept, hands } = secretPaste(app);
  const { press, open, askSecret, clean, watchWrites } = hands;
  const editing = `!!document.querySelector('.cmp-ed')`;
  const edit = `document.querySelector('.qs .qr [aria-label="Edit in the composer"]')`;
  const back = async (id, what) => {
    await app.until(`!${editing} && ${label} === 'Log 85 lines' && ${value}.startsWith('See ') && ${value}.includes('typed on')`, 10_000).catch((e) => fail(e, what));
    await clean(id, what);
  };
  try {
    await app.until(offeredNow, 30_000);
    await app.run(spy);
    await watchWrites();
    const AWAY = await open("Elsewhere");
    const T = await open("Edited in the queue");
    await kept(hands, T);
    // An ask that blocks: what is sent meanwhile waits in the queue, however long the test takes.
    await askSecret(T, "queued-edit-token", { blocking: true });
    await app.run("(window.__wrote = [], document.querySelector('#msg').focus(), true)");
    await more(app, " typed on");
    await back(T, "held");
    const sent = await app.run(`__pill.the().send("thread.send", ${J({ thread: T, text: "first in the queue" })}).answer`);
    assert.ok(sent.ok, J(sent));
    const queued = () => (hubRows(app.hub, "thread").find((x) => x.id === T)?.queued ?? []).map((q) => String(q.text));
    const startEdit = async (words) => {
      await app.until(`!!${edit} || !!document.querySelector('.qs .qh')`, 15_000).catch((e) => fail(e, "the queue"));
      if (!(await app.run(`!!${edit}`))) await press(".qs .qh");
      await app.until(`!!${edit}`, 5_000).catch((e) => fail(e, "its Edit"));
      await app.run(`(${edit}.click(), true)`);
      await app.until(`${editing} && ${value} === ${J(words)}`, 5_000).catch((e) => fail(e, "the queued message in the words"));
      await clean(T, "while it is edited");
    };

    step("let go");
    await startEdit("first in the queue");
    await more(app, " thrown away");
    await press(".cmp-ed .cmp-edx");
    await back(T, "let go");
    assert.deepEqual(queued(), ["first in the queue"]);

    step("saved, then another thread and back");
    await startEdit("first in the queue");
    await more(app, ", changed");
    await key(app, "Enter");
    await back(T, "saved");
    for (const end = Date.now() + 10_000; !queued().includes("first in the queue, changed"); await pause()) assert.ok(Date.now() < end, J(queued()));
    await goTo(AWAY);
    await goTo(T);
    await back(T, "away and back");
  } finally {
    await app.close();
  }
});

/** The next message to a thread refused by "the hub" (never sent), counted with the rest in `window.__sent`. */
const refuseNext = `(() => { const p = __pill.the(); window.__refuse = 1; if (p.__refusing) return true; const o = p.send.bind(p); p.__refusing = true; p.send = (n, a, x) => { if (/^thread\\.(send|steer|send_attached)$/.test(n) && window.__refuse > 0) { window.__refuse--; window.__sent.push([n, a]); return { id: p.newId('cmd_'), answer: Promise.resolve({ ok: false, reason: 'refused for the test' }) }; } return o(n, a, x); }; return true; })()`;

test("a refused send gives its paste's chip back, whole: kept with the draft, or by the page alone while a secret is asked for", { timeout: 300_000 }, async (t) => {
  const app = await appOn(t, OFFERED);
  const { SECRET, chip, label, editor, guard, messages, fail, kept, hands } = secretPaste(app);
  const { press, open, askSecret, draftOf, pastesOf, clean, watchWrites } = hands;
  const refusedWith = async (n, name) => {
    await app.until(`${messages}.length === ${n} && window.__refuse === 0`, 15_000).catch((e) => fail(e, "the refused send"));
    const [sentAs, args] = await app.run(`${messages}[${n - 1}]`);
    assert.equal(sentAs, name);
    assert.ok(args.text.includes(SECRET) && !args.text.includes("[[pill:paste:"), "every word of the paste went");
    await app.until(`/refused for the test/i.test(document.querySelector('.cmp:not([data-parked] *) .cmpw[data-refused]')?.textContent ?? '')`, 10_000).catch((e) => fail(e, "why it was refused"));
    await app.until(`${label} === 'Log 85 lines' && ${value}.startsWith('See') && ${value}.includes('[[pill:paste:')`, 5_000).catch((e) => fail(e, "the words and the chip back"));
  };
  const whole = async () => {
    await app.run(`(${chip}.click(), true)`);
    await app.until(`${editor}?.value.includes(${J(SECRET)}) && ${editor}.value.includes('sync tick 83')`, 5_000).catch((e) => fail(e, "the paste, whole"));
    await press(".pm-sheet .pm-no");
    await app.until(`!${editor} && document.activeElement === document.querySelector('#msg')`, 5_000).catch((e) => fail(e, "the editor let go"));
  };
  try {
    await app.until(offeredNow, 30_000);
    await app.run(spy);
    await watchWrites();
    let n = 0;
    const OTHER = await open("Referred to");
    for (const [title, name, before] of [
      ["Refused, words alone", "thread.send", async () => {}],
      ["Refused, with a reference", "thread.send_attached", (id) => app.run(`(__pill.canvas.addRef(${J(id)}, { kind: 'thread', id: ${J(OTHER)}, title: 'Referred to' }), true)`)],
    ]) {
      step(`${name}: back in the composer and kept with the draft`);
      const T = await open(title);
      await kept(hands, T);
      await before(T);
      await pause(300);
      await app.run(refuseNext);
      await key(app, "Enter");
      await refusedWith(++n, name);
      await app.until(`${draftOf(T)}?.includes('[[pill:paste:') && ${pastesOf(T)}?.includes(${J(SECRET)})`, 5_000).catch((e) => fail(e, "kept with the draft again"));
      await whole();

      step(`${name}, past the guard while a secret is asked for: back in the composer, none of it on the device`);
      await askSecret(T, `refused-${n}-token`);
      await key(app, "Enter");
      await app.until(`!!${guard}`, 5_000).catch((e) => fail(e, "the guard"));
      await app.run("(window.__wrote = [], true)");
      await app.run(refuseNext);
      await press(".um-secret-cg .um-secret-acts .u-btn:not(.pri)");
      await refusedWith(++n, name);
      await clean(T, `refused, ${name}`);
      await whole();
    }
  } finally {
    await app.close();
  }
});

test("a held draft's dictated mark: with it across threads and a refused send, never on the device, and gone once taken off", { timeout: 300_000 }, async (t) => {
  const app = await appOn(t, OFFERED);
  const { SECRET, label, guard, messages, fail, goTo, kept, hands } = secretPaste(app);
  const { press, open, askSecret, clean, watchWrites } = hands;
  const pill = `!!document.querySelector('form.comp:not([data-parked] *) .vcd-pill')`;
  const marked = async (id, what) => {
    await app.until(`${label} === 'Log 85 lines' && ${value}.includes('spoken here') && ${pill}`, 10_000).catch((e) => fail(e, what));
    await clean(id, what);
    assert.deepEqual(await app.run("window.__marks"), [], `the mark never written: ${what}`);
  };
  try {
    await app.until(offeredNow, 30_000);
    await app.run(spy);
    await watchWrites();
    await app.run(`(() => { window.__marks = []; const set = Storage.prototype.setItem; Storage.prototype.setItem = function (k, v) { if (String(k).startsWith('pill:dictated:')) window.__marks.push(k); return set.call(this, k, v); }; return true; })()`);
    const AWAY = await open("Elsewhere");
    let n = 0;
    for (const [title, name, before] of [
      ["Spoken, words alone", "thread.send", async () => {}],
      ["Spoken, with a reference", "thread.send_attached", (id) => app.run(`(__pill.canvas.addRef(${J(id)}, { kind: 'thread', id: ${J(AWAY)}, title: 'Elsewhere' }), true)`)],
    ]) {
      step(`${name}: spoken into a held draft, then another thread and back`);
      const T = await open(title);
      await kept(hands, T);
      await askSecret(T, `spoken-${name.replaceAll(/\W|_/g, "-")}-token`);
      await app.run("(window.__wrote = [], window.__marks = [], document.querySelector('#msg').focus(), true)");
      await more(app, " typed on");
      await app.run(`__pill.dictation.stage("recording")`);
      await app.run(`__pill.dictation.stage(null, { text: "spoken here" })`);
      await marked(T, "spoken");
      await goTo(AWAY);
      assert.equal(await app.run(pill), false, "the other thread's own draft");
      await goTo(T);
      await marked(T, "back");

      step(`${name}: refused past the guard, the words and the mark back`);
      await before(T);
      await pause(300);
      await app.run(`(document.querySelector('#msg').focus(), true)`);
      await key(app, "Enter");
      await app.until(`!!${guard}`, 5_000).catch((e) => fail(e, "the guard"));
      await app.run(refuseNext);
      await press(".um-secret-cg .um-secret-acts .u-btn:not(.pri)");
      await app.until(`${messages}.length === ${++n} && /refused for the test/i.test(document.querySelector('.cmp:not([data-parked] *) .cmpw[data-refused]')?.textContent ?? '')`, 15_000).catch((e) => fail(e, "refused"));
      const [sentAs, args] = await app.run(`${messages}[${n - 1}]`);
      assert.equal(sentAs, name);
      assert.ok(args.text.includes(SECRET) && args.text.includes("[Sent with dictation"), J(args.text.slice(-300)));
      await marked(T, "refused");
      await goTo(AWAY);
      await goTo(T);
      await marked(T, "refused, away and back");

      step(`${name}: the mark taken off stays off`);
      await press("form.comp .vcd-pill .vcd-x");
      await app.until(`!${pill}`, 5_000).catch((e) => fail(e, "taken off"));
      await goTo(AWAY);
      await goTo(T);
      await app.until(`${label} === 'Log 85 lines' && ${value}.includes('spoken here')`, 10_000).catch((e) => fail(e, "the words, unmarked"));
      assert.equal(await app.run(pill), false, "still off");
      await clean(T, "unmarked");
    }
  } finally {
    await app.close();
  }
});

// Each way a paste's chip goes or its editor closes, then Ctrl+Z at once, with an Undo of something else up ("Pinned"):
// the press is the words', never that toast's, and the page's body never has the focus between (#61721). Each is pressed
// by a mouse and by a script in turn, the chord sent without waiting on what the page made of the press.
// PILL_UNDO_ROUNDS: how many times each is run (a stress run asks for more).
test("Ctrl+Z at once after a paste's editor closes, its toast's Undo or a chip's x: the words', never another toast's", { timeout: 1_800_000 }, async (t) => {
  const ROUNDS = Math.max(1, Number(process.env.PILL_UNDO_ROUNDS) || 2);
  const app = await appOn(t, OFFERED, { hover: true });
  const PASTED = Array.from({ length: 45 }, (_, i) => `row ${i}: the scheduler kept the lease`).join("\n");
  const chip = `document.querySelector('.th .rte .ich[data-type="paste"]')`;
  const label = `${chip}?.querySelector('.icht')?.textContent`;
  const editor = `document.querySelector('.pm-sheet .pm-t')`;
  const state = `({ value: ${value}.slice(0, 80), chip: !!${chip}, stolen: window.__stolen, body: window.__body, keyAt: window.__keyAt, active: document.activeElement?.id || document.activeElement?.className || document.activeElement?.tagName, sheet: !!document.querySelector('.u-sheet'), toasts: [...document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-t')].map((e) => e.textContent) })`;
  const until = (what, expr, ms = 5_000) =>
    app.until(expr, ms).catch(async (e) => {
      throw new Error(`${what}: ${e.message}: ${J(await app.run(state))}`);
    });
  const X = `${chip}.querySelector('.icx')`;
  const inEditor = (part) => `document.querySelector('.pm-sheet .${part}')`;
  const toastUndo = (words) => `[...document.querySelectorAll('.u-toast-item:not([data-leaving])')].find((e) => e.querySelector('.u-toast-t')?.textContent === ${J(words)})?.querySelector('.u-toast-a')`;
  /**
   * The press of `el`: by a mouse where it stands, sent and not waited on (a key sent next comes after it, both in the
   * page's one queue of input); or by a script, run before anything else is sent (a script and a key are in no order).
   */
  const press = async (el, mouse) => {
    if (!mouse) {
      await app.run(`(${el}.click(), true)`);
      return [];
    }
    const at = await app.until(`(() => { const e = ${el}; if (!e || e.closest('.u-toast-item')?.getAnimations({ subtree: true }).length) return false; const r = e.getBoundingClientRect(); const x = r.left + r.width / 2, y = r.top + r.height / 2; return r.width && e.contains(document.elementFromPoint(x, y)) ? { x, y } : false; })()`, 5_000);
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at });
    return ["mousePressed", "mouseReleased"].map((type) => app.send("Input.dispatchMouseEvent", { type, ...at, button: "left", clickCount: 1 }));
  };
  const keys = (list) => list.map(([type, key, code, vk, modifiers]) => app.send("Input.dispatchKeyEvent", { type, key, code, modifiers, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk }));
  /** Ctrl+Z as a keyboard gives it: Ctrl goes down first. */
  const chord = () => keys([["rawKeyDown", "Control", "ControlLeft", 17, 2], ["rawKeyDown", "z", "KeyZ", 90, 2], ["keyUp", "z", "KeyZ", 90, 2], ["keyUp", "Control", "ControlLeft", 17, 0]]);
  const escape = () => keys([["rawKeyDown", "Escape", "Escape", 27, 0], ["keyUp", "Escape", "Escape", 27, 0]]);
  const open = async (mouse) => {
    await Promise.all(await press(`${chip}.querySelector('.icht')`, mouse));
    await until("the paste's editor", `!!${editor} && document.activeElement === ${editor}`);
  };
  /** The chip's x, then Ctrl+Z. */
  const offAndUndo = async (mouse) => Promise.all([...(await press(X, mouse)), ...chord()]);
  const closed = () => until("the editor closed", `!document.querySelector('.u-sheet')`);
  const back = `!!${chip} && ${value} === window.__words`;
  // Each: what is done, and what the words read once Ctrl+Z had its say.
  const CASES = {
    "Remove": async (mouse) => (await open(mouse), await Promise.all([...(await press(inEditor("pm-rm"), mouse)), ...chord()]), back),
    "Expand inline": async (mouse) => (await open(mouse), await Promise.all([...(await press(inEditor("pm-inl"), mouse)), ...chord()]), back),
    "Cancel": async (mouse) => (await open(mouse), await Promise.all([...(await press(inEditor("pm-no"), mouse)), ...chord()]), `!${chip}`),
    "Cancel, its x": async (mouse) => (await open(mouse), await Promise.all(await press(inEditor("pm-no"), mouse)), await closed(), await offAndUndo(mouse), back),
    "Escape, its x": async (mouse) => (await open(mouse), await Promise.all(escape()), await closed(), await offAndUndo(mouse), back),
    "Save, its x": async (mouse) => {
      await open(mouse);
      await app.send("Input.insertText", { text: "first line\n" });
      await Promise.all(await press(inEditor("pm-save"), mouse));
      await until("saved", `${label} === 'Text 46 lines'`);
      await offAndUndo(mouse);
      return `${label} === 'Text 46 lines' && ${value} === window.__words`;
    },
    "Paste removed, Undo, its x": async (mouse) => {
      await open(mouse);
      await Promise.all(await press(inEditor("pm-rm"), mouse));
      await until("removed", `!${chip} && !!${toastUndo("Paste removed")}`);
      await Promise.all(await press(toastUndo("Paste removed"), mouse));
      await until("back by the toast", back);
      await offAndUndo(mouse);
      return back;
    },
    "Paste expanded, Undo, its x": async (mouse) => {
      await open(mouse);
      await Promise.all(await press(inEditor("pm-inl"), mouse));
      await until("expanded", `!${chip} && !!${toastUndo("Paste expanded")}`);
      await Promise.all(await press(toastUndo("Paste expanded"), mouse));
      await until("back by the toast", back);
      await offAndUndo(mouse);
      return back;
    },
    "its x, nothing focused": async (mouse) => {
      await app.run(`(window.__watch = false, document.activeElement.blur(), true)`);
      await until("nothing focused", `document.activeElement === document.body`);
      await offAndUndo(mouse);
      return back;
    },
    // A sheet that names no return: the focus goes back to the words that opened it (`refocus`).
    "the snippets, Escape": async () => {
      await app.send("Input.insertText", { text: " /manage" });
      await until("Manage snippets", `(${titles})[0] === 'Manage snippets'`);
      await key(app, "Enter");
      await until("the snippets", `!!document.querySelector('.snp-sheet') && !!document.activeElement.closest('.snp-sheet')`);
      await Promise.all([...escape(), ...chord()]);
      await closed();
      return `true`;
    },
  };
  try {
    await app.until(offeredNow, 30_000);
    await ownThread(app, "Whose undo is it");
    await app.run(`(() => {
      window.__stolen = 0; window.__body = 0; window.__keyAt = [];
      const lost = () => { if (window.__watch && document.activeElement === document.body) window.__body++; };
      const from = (e) => { if (e.type === 'click' ? e.target.closest?.('.pm-sheet button, .icx, .u-toast-a') : e.key === 'Escape') { window.__watch = true; setTimeout(lost, 0); } };
      window.addEventListener('click', from);
      window.addEventListener('keydown', from);
      window.addEventListener('keydown', (e) => { if (e.key === 'z') window.__keyAt.push(document.activeElement === document.body ? 'body' : document.activeElement.id || document.activeElement.className); }, true);
      const frame = () => (lost(), requestAnimationFrame(frame));
      requestAnimationFrame(frame);
      return true;
    })()`);
    const tally = {};
    for (let i = 0; i < ROUNDS; i++) {
      for (const [name, run] of Object.entries(CASES)) {
        const mouse = i % 2 === 0;
        const mine = (tally[name] ??= { runs: 0, stolen: 0, lost: 0, body: 0, said: [] });
        await app.run(`(window.__watch = false, [...document.querySelectorAll('.u-toast-item:not([data-leaving])')].filter((e) => e.dataset.toast !== 'pinned').forEach((e) => e.querySelector('.u-toast-x').click()), true)`);
        await app.run(`(window.__stolen = 0, __pill.toast({ id: 'pinned', text: 'Pinned', duration: 600000, actions: [{ label: 'Undo', undo: true, run: () => { window.__stolen++; } }] }), true)`);
        await until("nothing over the thread", `!document.querySelector('.u-sheet') && !!document.querySelector('.u-toast-item[data-toast="pinned"]:not([data-leaving], [data-entering])')`);
        await typed(app, "See ");
        await app.run(paste(PASTED));
        await until("the chip", `${label} === 'Text 45 lines'`);
        await app.run(`(window.__words = ${value}, window.__body = 0, window.__keyAt = [], true)`);
        let failed = "";
        const kept = await run(mouse).then((want) => app.until(want, 2_000)).then(() => true, (e) => ((failed = String(e.message).slice(0, 300)), false));
        const focused = await app.until(`document.activeElement === document.querySelector('#msg')`, 2_000).then(() => true, () => false);
        const s = await app.run(state);
        mine.runs++;
        if (s.stolen) mine.stolen++;
        if (!kept) mine.lost++;
        if (s.body || s.keyAt.includes("body") || !focused) mine.body++;
        if ((s.stolen || !kept || s.body || s.keyAt.includes("body") || !focused) && mine.said.length < 2) mine.said.push({ mouse, ...s, failed });
      }
    }
    const all = Object.values(tally);
    const sum = (k) => all.reduce((n, c) => n + c[k], 0);
    console.log(`UNDO ${J({ runs: sum("runs"), stolen: sum("stolen"), lost: sum("lost"), body: sum("body") })}`);
    for (const [name, c] of Object.entries(tally)) console.log(`UNDO ${name}: ${J(c)}`);
    assert.deepEqual({ stolen: sum("stolen"), lost: sum("lost"), body: sum("body") }, { stolen: 0, lost: 0, body: 0 }, J(tally));
  } finally {
    await app.close();
  }
});

// A phone's composer folds to one line once nothing is in it and nobody writes there (`rests`, Composer.tsx). A draft's one
// paste taken out empties it in the moment its editor gives the focus back: given it (a narrow window with a mouse), it is
// open before a frame is drawn; not given it (a finger, whose keyboard would come up), it folds, and Undo opens it again.
test("on a phone, a draft's one paste taken out in its editor: the words given the focus back stay open, else they fold", { timeout: 300_000 }, async (t) => {
  const app = await appOn(t, OFFERED, { width: 390, height: 844, hover: true });
  const chip = `document.querySelector('.th .rte .ich[data-type="paste"]')`;
  const M = `document.querySelector('#msg')`;
  const rest = `!!document.querySelector('form.comp:not([data-parked] *).comp-rest')`;
  const focused = `document.activeElement === ${M}`;
  const PASTED = Array.from({ length: 45 }, (_, i) => `row ${i}: the scheduler kept the lease`).join("\n");
  const state = `({ rest: ${rest}, focused: ${focused}, chip: !!${chip}, value: ${value}.slice(0, 60), frames: window.__frames })`;
  const until = (what, expr, ms = 10_000) =>
    app.until(expr, ms).catch(async (e) => {
      throw new Error(`${what}: ${e.message}: ${J(await app.run(state))}`);
    });
  const at = (sel) => app.until(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return false; const r = e.getBoundingClientRect(); const x = r.left + r.width / 2, y = r.top + r.height / 2; return r.width && e.contains(document.elementFromPoint(x, y)) ? { x, y } : false; })()`, 10_000);
  /** Each frame from here on: folded or not, the focus in the words or not. */
  const watch = `(() => { window.__frames = []; const f = window.__frames; let n = 40; const go = () => { f.push([${rest}, ${focused}]); if (--n) requestAnimationFrame(go); }; window.addEventListener('click', () => requestAnimationFrame(go), { capture: true, once: true }); return true; })()`;
  const tap = async (sel) => {
    const q = await at(sel);
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [q] });
    await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  };
  /** The editor opened from the chip, by `press`: one opened by a key gives the focus back under a finger too. */
  const opened = async (press) => {
    await typed(app, "");
    await app.run(paste(PASTED));
    await until("the chip", `!!${chip}`);
    await press('.th .rte .ich[data-type="paste"] .icht');
    await until("its editor", `!!document.querySelector('.pm-sheet .pm-rm')`);
    // Longer than the composer waits before it is at rest.
    await pause(600);
    assert.equal(await app.run(rest), false, "a draft keeps it open");
  };
  try {
    await app.until(offeredNow, 30_000);
    // In a project, which picks the model: one outside it whose model is not known yet never folds.
    await ownThread(app, "Folds on a phone", app.world.projects[0]);
    await app.run(`(document.activeElement?.blur?.(), true)`);
    await until("at rest to begin with", rest);

    step("with a mouse: open, the words focused, in every frame drawn; Ctrl+Z at once is theirs");
    const click = async (sel) => {
      const p = await at(sel);
      for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...p, button: "left", clickCount: 1 });
    };
    await opened(click);
    await app.run(watch);
    await click(".pm-sheet .pm-rm");
    await until("taken out", `!${chip} && !document.querySelector('.pm-sheet')`);
    await until("watched", `window.__frames.length === 40`);
    assert.deepEqual(await app.run(`window.__frames.filter(([folded, on]) => folded || !on)`), [], "never folded, nor the focus lost");
    for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "z", code: "KeyZ", modifiers: 2, windowsVirtualKeyCode: 90, nativeVirtualKeyCode: 90 });
    await until("the chip back", `!!${chip}`);

    step("with a finger: folded, never focused; the toast's Undo opens it, the words not focused either");
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "pointer", value: "coarse" }, { name: "any-pointer", value: "coarse" }, { name: "hover", value: "none" }, { name: "any-hover", value: "none" }] });
    await until("a finger", `matchMedia('(pointer: coarse)').matches && !matchMedia('(any-hover: hover)').matches`);
    await opened(tap);
    await app.run(`(window.__took = 0, document.addEventListener('focusin', (e) => { if (e.target === ${M}) window.__took++; }, true), true)`);
    await tap(".pm-sheet .pm-rm");
    await until("folded", `!${chip} && ${rest}`);
    await pause(900);
    assert.deepEqual(await app.run(`[${rest}, ${focused}, window.__took]`), [true, false, 0]);
    await tap(".u-toast-item:not([data-leaving]) .u-toast-a");
    await until("the chip back, open", `!!${chip} && !(${rest})`);
    await pause(900);
    assert.deepEqual(await app.run(`[${rest}, ${focused}, window.__took]`), [false, false, 0]);
  } finally {
    await app.close();
  }
});
