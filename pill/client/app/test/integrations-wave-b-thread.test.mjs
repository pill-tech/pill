// Integrations Wave B, Surface D (INTEGRATIONS_UNIFIED_SPEC 8): the setup card an agent's suggestion becomes in its
// thread, and the access request in its thread and in Inbox. No page: the thread's reading of a call is read from
// `thread/blocks`, the cards' pure parts from their sources (a `.tsx` module compiled with its JSX and its imports
// stood in for), and what the cards say and send from the source text.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { SYNC_FRAMES, load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"));
/** Code alone: no comment says what the screen says. */
const code = (rel) => source(rel).replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`])\/\/.*$/gm, "$1").replace(/\{\/\*[\s\S]*?\*\/\}/g, "");

/** Anything: callable, any property, iterable. */
const stub = new Proxy(function () {}, {
  get: (_, k) => (k === Symbol.iterator ? function* () { yield stub; yield stub; } : k === Symbol.toPrimitive ? () => "" : stub),
  apply: () => stub,
  construct: () => stub,
});

/** Imports `src/<rel>.tsx` with no page: its JSX draws nothing and every import is stood in for but those in `real`. */
async function loadTsx(rel, real = {}) {
  const js = ts.transpileModule(source(`${rel}.tsx`), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" },
  }).outputText;
  const deps = `__intd_${Math.random().toString(36).slice(2)}`;
  globalThis[deps] = { real, stub };
  const body = js
    .replace(/^import\s+["'][^"']+["'];?\s*$/gm, "")
    .replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, names, spec) => {
      const list = names.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
      return `const { ${list.join(", ")} } = new Proxy(globalThis.${deps}.real[${JSON.stringify(spec)}] ?? {}, { get: (t, k) => (k in t ? t[k] : globalThis.${deps}.stub) });`;
    });
  assert.doesNotMatch(body, /^import\s/m, `an import of ${rel} was not stood in for`);
  const out = join(mkdtempSync(join(tmpdir(), "pill-intd-")), `${rel.replaceAll("/", "__")}.mjs`);
  writeFileSync(out, `const __h = () => null; const __F = () => null;\n${body}`);
  return import(pathToFileURL(out).href);
}

const B = await load("thread/blocks", SYNC_FRAMES);
const S = await loadTsx("settings/integrations/ThreadSuggestCard");
// Whose Inbox lists a request is the Inbox's own rule: the real one.
const R = await loadTsx("settings/integrations/AccessRequestCard", { "../../asks/inboxScope": await load("asks/inboxScope"), "../../asks/leaving": { isLeaving: () => false } });

const start = (seq) => ({ seq, at: seq, block: 0, turn: { mark: "started", harness: "claude-code", model: "opus" } });
const end = (seq) => ({ seq, at: seq, block: 0, turn: { mark: "ended", outcome: "completed" } });
const act = (seq, label, state = "done", block = seq) => ({ seq, at: seq, block, entry: { kind: "action", label, state } });
const words = (seq, text) => ({ seq, at: seq, block: seq, entry: { kind: "text", text } });

test("blocks: a suggestion's call stays in its run and its card stands after it, where the agent asked", () => {
  const turns = B.read([start(1), act(2, "Read the deploy log"), act(3, "Suggested integrations"), act(4, "Ran the tests"), words(5, "Done."), end(6)]);
  const ag = turns.find((t) => t.kind === "ag");
  assert.deepEqual(ag.blocks.map((b) => b.kind), ["work", "integration_suggest", "work", "text"]);
  const card = ag.blocks[1];
  assert.equal(card.seq, 3);
  assert.equal(card.key, "i3");
  assert.equal(card.entry, null);
  // The call is still a line of the run before it: "Ran 2 actions".
  assert.equal(ag.blocks[0].items.length, 2);
});

test("blocks: a call said again (it returned) changes its card in place, never draws a second", () => {
  const turns = B.read([start(1), act(2, "Suggested integrations", "running", 2), act(3, "Suggested integrations", "done", 2), end(4)]);
  const cards = turns.find((t) => t.kind === "ag").blocks.filter((b) => b.kind === "integration_suggest");
  assert.equal(cards.length, 1);
  assert.equal(cards[0].state, "done");
  assert.equal(cards[0].seq, 3);
});

test("blocks: a request for access is its own block; the tool's raw name is read where no label came", () => {
  const turns = B.read([start(1), act(2, "Asked for an integration"), act(3, "pill: integration_suggest"), end(4)]);
  const kinds = turns.find((t) => t.kind === "ag").blocks.map((b) => b.kind);
  assert.deepEqual(kinds, ["work", "integration_request", "work", "integration_suggest"]);
  assert.equal(B.integrationCardOf("Suggested integrations"), "integration_suggest");
  assert.equal(B.integrationCardOf("pill: integration_request_access"), "integration_request");
  assert.equal(B.integrationCardOf("Ran an integration"), null);
  assert.equal(B.integrationCardOf("my_integration_suggestions"), null);
});

test("blocks: an entry the hub writes (`integration_suggest`) is a card with what it says", () => {
  const e = { kind: "integration_suggest", key: "k1", integrations: ["sentry", "betterstack"], reason: "To read the errors", state: "open", connected: [] };
  const turns = B.read([start(1), { seq: 2, at: 2, block: 2, entry: e }, end(3)]);
  const card = turns.find((t) => t.kind === "ag").blocks[0];
  assert.equal(card.kind, "integration_suggest");
  assert.equal(card.entry, e);
});

test("blocks: a card is never what the turn is doing now (the live end reads the run of work)", () => {
  assert.equal(B.isFlowLine({ kind: "integration_suggest" }), true);
  assert.equal(B.isFlowLine({ kind: "integration_request" }), true);
  const turns = B.read([start(1), act(2, "Read a file", "running"), act(3, "Suggested integrations", "running")]);
  const ag = turns.find((t) => t.kind === "ag");
  assert.equal(B.lastActive(ag).kind, "work");
});

test("the suggestion: read from the entry, or from the call's task and what it returned", () => {
  assert.deepEqual(S.readSuggestion({ integrations: ["sentry", { id: "betterstack" }], reason: "Why", state: "dismissed", connected: ["sentry", "other"] }, null), {
    integrations: ["sentry", "betterstack"],
    connected: ["sentry"],
    reason: "Why",
    state: "dismissed",
  });
  const detail = {
    input: { task: "read the checkout errors" },
    output: JSON.stringify({ suggestions: [{ id: "sentry", connected: false }, { id: "github", connected: true }, { id: "betterstack", connected: false }] }),
  };
  // The hub's ranked list: the best one not connected alone; the agent's own named ones are all offered (above).
  assert.deepEqual(S.readSuggestion(null, detail), { integrations: ["sentry"], connected: [], reason: "read the checkout errors", state: "open" });
  // Every one connected already: nothing to offer, so no card.
  assert.equal(S.readSuggestion(null, { input: { task: "x" }, output: { suggestions: [{ id: "github", connected: true }] } }), null);
  // Nothing returned, nothing drawn.
  assert.equal(S.readSuggestion(null, { input: { task: "x" }, output: "" }), null);
  assert.equal(S.readSuggestion(null, null), null);
  assert.equal(S.readSuggestion({ integrations: [] }, null), null);
  // Words with JSON in them.
  assert.deepEqual(S.answerOf('result: {"suggestions":[]}'), { suggestions: [] });
});

test("the suggestion: a best fit that is connected never gives way to a weaker one that is not (the hub's own rule)", () => {
  // As the hub's `a_suggestion_is_said_as_the_card_of_a_direct_call_offers_it` has them (crates/hub, integrations/tests/suggest.rs).
  const telegram = { id: "telegram", connected: true };
  const emails = { id: "emails", connected: true };
  const hospitable = { id: "hospitable", connected: false };
  const read = (input, suggestions) => S.readSuggestion(null, { input: { task: "message @example on Telegram", ...input }, output: JSON.stringify({ suggestions }) });
  const card = (integrations, connected = []) => ({ integrations, connected, reason: "message @example on Telegram", state: "open" });
  assert.equal(read({}, [telegram, emails, hospitable]), null);
  assert.equal(read({}, [telegram, hospitable]), null);
  // The best fit not connected: it alone, whatever follows.
  assert.deepEqual(read({}, [hospitable, telegram, { id: "linear", connected: false }]), card(["hospitable"]));
  // One with no id, or none at all: nothing, never the next.
  assert.equal(read({}, [{ connected: false }, hospitable]), null);
  assert.equal(read({}, []), null);
  // What the agent named is its own ask: offered as named, whatever the ranking says.
  assert.deepEqual(read({ integrations: ["hospitable", "telegram"] }, [telegram, hospitable]), card(["hospitable", "telegram"], ["telegram"]));
  assert.deepEqual(read({ integration: "hospitable" }, [telegram, emails]), card(["hospitable"]));
});

test("the suggestion: one the member said Not now to in this thread is never offered, nor another in its place", () => {
  const suggestions = [{ id: "linear", connected: false }, { id: "notion", connected: false }];
  const read = (input, output) => S.readSuggestion(null, { input: { task: "x", ...input }, output: JSON.stringify(output) });
  assert.equal(read({}, { dismissed: ["linear"], suggestions }), null);
  assert.equal(read({ integrations: ["dev.pill.Linear"] }, { dismissed: ["linear"], suggestions }), null, "named, by either id");
  assert.deepEqual(read({ integrations: ["linear", "notion"] }, { dismissed: ["linear"], suggestions })?.integrations, ["notion"]);
  assert.equal(read({ integrations: ["linear", "notion"] }, { unreadable: ["notion"], dismissed: ["linear"], suggestions }), null);
  assert.deepEqual(read({}, { dismissed: ["notion"], suggestions })?.integrations, ["linear"], "another's Not now holds back none but it");
  // The thread's own row puts an earlier card away on every device: once every one it still offers was declined.
  const row = { suggestions_dismissed: ["linear", "sentry"] };
  assert.equal(S.declinedIn(row, ["linear"]), true);
  assert.equal(S.declinedIn(row, ["dev.pill.Linear", "sentry"]), true);
  assert.equal(S.declinedIn(row, ["linear", "notion"]), false);
  for (const none of [{}, null, undefined, { suggestions_dismissed: [] }]) assert.equal(S.declinedIn(none, ["linear"]), false);
});

test("the suggestion: one the hub could not read is never offered, nor another in its place", () => {
  const suggestions = [{ id: "notion", connected: false }, { id: "github", connected: true }];
  const read = (input, output) => S.readSuggestion(null, { input: { task: "x", ...input }, output: JSON.stringify(output) });
  const card = (integrations, connected = []) => ({ integrations, connected, reason: "x", state: "open" });
  // Every one the agent named: no card, by either of a built-in's ids, in any case.
  for (const input of [{ integration: "sentry" }, { integrations: ["sentry"] }, { integrations: ["dev.pill.Sentry", "SENTRY"] }]) {
    assert.equal(read(input, { suggestions, unreadable: ["sentry"] }), null, JSON.stringify(input));
    assert.equal(read(input, { suggestions: [suggestions[1]], unreadable: ["sentry"] }), null, `${JSON.stringify(input)}: nor those connected`);
  }
  // Some of them: the rest, as named.
  assert.deepEqual(read({ integrations: ["sentry", "betterstack", "github"] }, { suggestions, unreadable: ["sentry"] }), card(["betterstack", "github"], ["github"]));
  // None named, as the hub answers it: one it could not read is not listed, so the first listed is the next best, and
  // `best_unreadable` says so. No card, whatever follows; what the agent named is offered as ever.
  const weaker = [{ id: "gitlab", connected: false }, { id: "forgejo", connected: false }];
  assert.equal(read({}, { suggestions: weaker, unreadable: ["github"], best_unreadable: true }), null, "the best fit unread: no weaker one in its place");
  assert.equal(read({}, { suggestions: [], unreadable: ["github"], best_unreadable: true }), null);
  assert.deepEqual(read({ integrations: ["forgejo"] }, { suggestions: weaker, unreadable: ["github"], best_unreadable: true }), card(["forgejo"]), "named");
  // One further down unread: the best fit is offered, as it was listed first.
  assert.deepEqual(read({}, { suggestions: weaker, unreadable: ["github"] }), card(["gitlab"]), "a weaker one unread");
  // Never one that could not be read, were it listed.
  assert.equal(read({}, { suggestions, unreadable: ["notion"] }), null);
  assert.equal(read({}, { suggestions, unreadable: ["notion", "github"] }), null);
  // None unread, said or not (a hub from before says nothing): as ever.
  for (const output of [{ suggestions }, { suggestions, unreadable: [] }]) {
    assert.deepEqual(read({ integrations: ["sentry"] }, output), card(["sentry"]));
    assert.deepEqual(read({}, output), card(["notion"]));
  }
});

test("the suggestion: cut short by its harness, one the hub could not read is still never offered", () => {
  // As the hub writes it: `unreadable` first, then rows long enough to be cut.
  const row = (id, connected) => ({ id, connected, description: `${id} says "{[…]}" `.repeat(60) });
  const suggestions = [row("notion", false), row("github", true), row("linear", false)];
  const whole = (unreadable) => JSON.stringify(unreadable ? { unreadable, suggestions } : { suggestions });
  // OpenCode keeps 4,096 bytes and an ellipsis; the others more, and say so.
  const cuts = [(text) => `${Buffer.from(text).subarray(0, 4096).toString("utf8")}…`, (text) => `${text.slice(0, 4000)}\n… [truncated]`];
  const card = (integrations) => ({ integrations, connected: [], reason: "x", state: "open" });
  for (const cut of cuts) {
    const read = (input, unreadable) => {
      const output = cut(whole(unreadable));
      assert.throws(() => JSON.parse(output), "the premise: no JSON");
      assert.ok(Buffer.byteLength(whole(unreadable)) > 4096, "the premise: cut");
      return S.readSuggestion(null, { input: { task: "x", ...input }, output });
    };
    for (const input of [{ integration: "sentry" }, { integrations: ["sentry"] }, { integrations: ["dev.pill.Sentry", "SENTRY"] }]) assert.equal(read(input, ["sentry"]), null, JSON.stringify(input));
    assert.equal(read({ integrations: ["sentry", "betterstack"] }, ["betterstack", "sentry"]), null, "every one named");
    // Some of them: the rest, as named.
    assert.deepEqual(read({ integrations: ["sentry", "betterstack"] }, ["sentry"]), card(["betterstack"]));
    // None unread: what the agent named is offered, as ever; with none named there is nothing to tell from.
    assert.deepEqual(read({ integrations: ["sentry"] }, null), card(["sentry"]));
    assert.equal(read({}, null), null);
    assert.equal(read({}, ["sentry"]), null);
  }
  // Not now, said after those unread or first: told of a cut answer too.
  assert.deepEqual(S.answerOf('{"dismissed":["linear"],"suggestions":[{"id":"linear"…'), { dismissed: ["linear"] });
  assert.deepEqual(S.answerOf('{"unreadable":["sentry"],"dismissed":["linear"],"suggestions":[{"id":"linear"…'), { unreadable: ["sentry"], dismissed: ["linear"] });
  assert.deepEqual(S.answerOf('{"unreadable":["sentry"],"dismissed":["lin…'), { unreadable: ["sentry"] });
  // Then that the best fit is one of those unread.
  assert.deepEqual(S.answerOf('{"unreadable":["sentry"],"best_unreadable":true,"suggestions":[{"id":"linear"…'), { unreadable: ["sentry"], best_unreadable: true });
  assert.deepEqual(S.answerOf('{"unreadable":["sentry"],"dismissed":["linear"],"best_unreadable":true,"suggestions":[{"id":"linear"…'), { unreadable: ["sentry"], dismissed: ["linear"], best_unreadable: true });
  assert.deepEqual(S.answerOf('{"unreadable":["sentry"],"suggestions":[{"id":"a","best_unreadable":true},{"id"…'), { unreadable: ["sentry"] }, "a row's own is not the answer's");
  // Only what the answer begins with counts, never words within a row; a list itself cut tells nothing and throws nothing.
  assert.deepEqual(S.answerOf('{"suggestions":[{"id":"a","note":"{\\"unreadable\\":[\\"sentry\\"]}"},{"id"…'), {});
  assert.deepEqual(S.answerOf('{"unreadable":["sen…'), {});
  assert.deepEqual(S.answerOf('result: { "unreadable": ["sentry"], "suggestions": [{…'), { unreadable: ["sentry"] });
});

test("the setup card's words: its question, its buttons, its first line", () => {
  assert.equal(S.askOf([{ name: "Sentry", auth: "oauth_pkce" }]), "Connect Sentry?");
  assert.equal(S.askOf([{ name: "Sentry", auth: "oauth_pkce" }, { name: "Better Stack", auth: "api_key_guided" }]), "Connect Sentry or Better Stack?");
  assert.equal(S.askOf([{ name: "jq", auth: "none" }]), "Set up jq?");
  assert.equal(S.either(["A", "B", "C"]), "A, B or C");
  assert.equal(S.verb({ auth: "none" }), "Set up");
  assert.equal(S.verb({ auth: "device_code" }), "Connect");
  assert.equal(S.metaOf("Atlas", false), "Suggested integration, for Atlas");
  assert.equal(S.metaOf("Atlas", true), "For Atlas");
  assert.equal(S.metaOf("", false), "Suggested integration");
  assert.equal(S.metaOf("", true), "");
  assert.equal(S.keptKey("thr_1", "i3"), "pill.int-suggest.thr_1.i3");
});

test("where a thread runs: its machine, or a sandbox", () => {
  assert.deepEqual(S.runsWhere({ node: "n1" }, { id: "n1" }), { node: "n1", sandbox: false });
  assert.deepEqual(S.runsWhere({ node: "n2" }, { id: "n2", sandbox: "e2b" }), { node: "", sandbox: true });
  assert.deepEqual(S.runsWhere({ target: "vm:n1" }, null), { node: "", sandbox: true });
  assert.deepEqual(S.runsWhere({ target: "node:n3" }, null), { node: "n3", sandbox: false });
  assert.deepEqual(S.runsWhere(null, null), { node: "", sandbox: false });
});

test("the setup card: Connect opens the sheet in place, for the thread's project; Not now folds it", () => {
  const src = code("settings/integrations/ThreadSuggestCard.tsx");
  assert.match(src, /openSetup\(\{\s*integration: x\.id,\s*project: projectId\(\) \|\| undefined,\s*thread: props\.thread,\s*remote: w\.remote,/);
  assert.ok(src.includes('class="ue-card u-on-panel um-int-card"') && src.includes('data-kind="integration_suggest"'));
  assert.ok(src.includes('class="ue-kids um-int-made"') && src.includes('class="ue-kid"'));
  assert.ok(src.includes("Not now") && src.includes('"Connected"') && src.includes('"Suggested integration"'));
  assert.ok(src.includes('state: "dismissed", open: false'), "Not now folds the card and keeps it folded");
  // Not now is kept on the thread by the ids it was said to (8.1), through api.ts: put away here at once, and nothing said
  // of how the keeping went.
  assert.match(src, /const later = \(\) => \{\s*keep\(\{ \.\.\.kept\(\), state: "dismissed", open: false \}\);\s*toHead\(\);\s*void declineSuggestion\(props\.thread, off\(\)\.map\(\(x\) => x\.id\)\);\s*\};/);
  assert.match(src, /said1\(\)\?\.state === "dismissed" \|\| declined\(\) \? "dismissed"/, "said on another device, it is put away here");
  assert.match(src, /declinedIn\(props\.row, off\(\)\.map\(\(x\) => x\.id\)\)/);
  assert.doesNotMatch(src, /toast|thread\.send/);
  // Nothing to offer: no card at all, not its shell.
  assert.match(src, /return \(\s*<Show when=\{all\(\)\.length > 0\}>\s*<details/);
  assert.match(source("thread/Thread.tsx"), /<Match when=\{b\(\)\.kind === "integration_suggest"\}>\s*<ThreadSuggestCard [^\n]*\/>\s*<\/Match>/, "nothing is drawn around it");
  // A record (ruling 13), with one exception (Wave 2C, itm_01MACQPEW11Z32P18T5JZ460FE): a connection is said Connected
  // only once it is ready (Settings' own `readyHealth`); one made from this card stays the record's word.
  assert.match(src, /splitCard\(all\(\), connected\(\), new Set\(\(kept\(\)\.made \?\? \[\]\)\.map\(\(x\) => x\.id\)\)/);
  assert.equal((src.match(/health\(/g) ?? []).length, 1, "health is read once, for whether it is ready");
  assert.ok(!/localStorage[\s\S]{0,200}(secret|token|account)/i.test(src), "nothing secret is kept");
});

test("Not now sends no message: it is kept on the thread silently, and a hub that cannot keep it is sent nothing", async () => {
  const sent = [];
  let features = ["integration_suggest_dismiss"];
  let answer = () => Promise.resolve({ ok: true });
  globalThis.__notNow = { status: () => features && { features }, send: (name, args) => (sent.push([name, args]), { answer: answer() }) };
  const A = await load("settings/integrations/api", {
    "../../features": `const hasFeature = () => false, suggestDismissOffered = () => globalThis.__notNow.status()?.features?.includes("integration_suggest_dismiss") === true;`,
    "../../sync": "const send = (name, args) => globalThis.__notNow.send(name, args); const read = async () => ({}); const hubTakesSignInCodes = () => true; const useHealth = () => ({}); const useRow = () => undefined; const useRows = () => []; const useRowsLoaded = () => true;",
    "@pill/sync": "const keptOffDevice = () => true;",
    "../shared": "const shared = (f) => f;",
    "./roster.gen": "const BUNDLED_MANIFESTS = [];",
    "./catalog": "const buildCatalog = () => []; const osWord = (o) => o;",
    "./types": "const LEVELS = [];",
  });
  try {
    await A.declineSuggestion("thr_1", ["linear", "notion"]);
    assert.deepEqual(sent.splice(0), [["integration.suggest_dismiss", { thread: "thr_1", integrations: ["linear", "notion"] }]]);
    // Refused, or the line lost: nothing thrown, nothing sent in its place.
    for (const bad of [() => Promise.resolve({ ok: false, reason: "no such thread" }), () => Promise.reject(new Error("offline"))]) {
      answer = bad;
      assert.equal(await A.declineSuggestion("thr_1", ["linear"]), undefined);
      assert.deepEqual(sent.splice(0).map(([name]) => name), ["integration.suggest_dismiss"]);
    }
    // A hub from before it, or none yet: no command it does not know, and no message.
    for (const older of [["view_sections", "feat:integration_suggest_dismiss"], [], null]) {
      features = older;
      await A.declineSuggestion("thr_1", ["linear"]);
    }
    features = ["integration_suggest_dismiss"];
    await A.declineSuggestion("thr_1", []);
    assert.deepEqual(sent, []);
  } finally {
    delete globalThis.__notNow;
  }
});

test("the access request's words, from the record", () => {
  const projects = [{ id: "prj_a", name: "Atlas" }];
  assert.equal(R.placeWord({ kind: "project", project: "prj_a" }, projects), "Atlas");
  assert.equal(R.placeWord({ kind: "home" }, projects), "Personal & Home");
  assert.equal(R.requestTitle("Atlas", "GitHub", "Personal"), "Let Atlas use GitHub's Personal profile");
  assert.equal(R.requestTitle("Atlas", "GitLab", null), "Let Atlas use GitLab");
  assert.equal(R.answerWord("grant_to_project", "Atlas"), "Grant to Atlas");
  assert.equal(R.answerWord("grant_to_project", "Personal & Home"), "Grant to Personal & Home");
  assert.equal(R.answerWord("allow_once", "Atlas"), "Allow once");
  assert.equal(R.answerWord("deny", "Atlas"), "Deny");
  assert.deepEqual([...R.DECISIONS], ["grant_to_project", "allow_once", "deny"]);
  assert.equal(R.answerSays("grant_to_project", "Atlas", "read_only", "Workhorse"), "Every thread in Atlas can read with it from now on.");
  assert.equal(R.answerSays("allow_once", "Atlas", "read_only", "Workhorse"), "This thread only.");
  assert.equal(R.answerSays("deny", "Atlas", "read_only", "Workhorse"), "Workhorse carries on without it.");
  assert.equal(R.profileSays({ name: "Personal", account_label: "okafor-at-home" }), "Personal, okafor-at-home");
  assert.equal(R.profileSays(null), "Every profile");
  assert.equal(R.onlyOnSays("Studio"), "Off, Studio only");
  assert.equal(R.onlyOnSays(""), "Off", "its machine not listed: never named");
  assert.equal(R.isAccessRequestId("irq_01ABC"), true);
  assert.equal(R.isAccessRequestId("ask_01ABC"), false);
});

test("each request stands at the call that made it; one with no call is loose", () => {
  const calls = [{ key: "i2", at: 2000 }, { key: "i9", at: 9000 }];
  const rows = [{ id: "irq_b", created_at: 9100 }, { id: "irq_a", created_at: 2100 }, { id: "irq_c", created_at: 9200 }];
  const placed = R.placeRequests(calls, rows);
  assert.equal(placed.at.get("i2"), "irq_a");
  assert.equal(placed.at.get("i9"), "irq_b");
  assert.deepEqual(placed.loose, ["irq_c"]);
  assert.deepEqual(R.placeRequests([], [{ id: "irq_x", created_at: 5 }]).loose, ["irq_x"]);
});

test("Inbox lists the open requests, under its place", () => {
  const rows = [
    { id: "irq_1", place: { kind: "project", project: "prj_a" }, state: "open", blocking: false },
    { id: "irq_2", place: { kind: "home" }, state: "open", blocking: true },
    { id: "irq_3", place: { kind: "project", project: "prj_a" }, state: "answered" },
  ];
  const ids = (xs) => xs.map((r) => r.id);
  assert.deepEqual(ids(R.inboxRequests(rows, null)), ["irq_1", "irq_2"]);
  assert.deepEqual(ids(R.inboxRequests(rows, "prj_a")), ["irq_1"]);
  assert.deepEqual(ids(R.inboxRequests(rows, "prj_b")), []);
  assert.deepEqual(ids(R.inboxRequests(rows, "home")), ["irq_2"], "Home's own: those of no project");
  assert.equal(R.inboxRequests.length, 2, "no filter picks left to pass: the place is the only scope");
});

test("a profile's account: a line may end after an address's @, never inside a handle or another name", () => {
  assert.deepEqual(R.atBreaks("Personal, alexandra.k@north-wholesale.example"), ["Personal, alexandra.k@", "north-wholesale.example"]);
  assert.deepEqual(R.atBreaks("a@one.example, b@two.example"), ["a@", "one.example, b@", "two.example"]);
  for (const whole of ["Every profile", "Work, octo-work", "Work, @octo", "Work, @octo.dev", "Work, octo@home", "Work, a @ b.example", ""]) assert.deepEqual(R.atBreaks(whole), [whole], whole);
});

test("the access request card: three answers of its own, no Dismiss beside Deny (Ruling 2)", () => {
  const src = code("settings/integrations/AccessRequestCard.tsx");
  assert.ok(!/Dismiss/.test(src), "no Dismiss");
  // Owner (20 Dec 2026): an open request says no mode word, never "In the background" nor "Waiting on you" (the thread's
  // head says it); once answered its head says "Answered". Its `data-mode` still carries the mode.
  assert.ok(!src.includes("In the background"), "never In the background");
  assert.ok(!src.includes("Waiting on you"), "never Waiting on you");
  assert.ok(!/\bue-card-m\b|\bue-card-2\b|\bword\(\)/.test(src), "no mode chip");
  assert.ok(/<Show when=\{!open\(\)\}>\s*<span class="ue-card-s">Answered<\/span>\s*<\/Show>/.test(src), "Answered, once answered");
  assert.ok(src.includes('data-mode={open() ? (r().blocking ? "you" : "background") : undefined}'), "the mode, as data-mode");
  for (const w of ["Grant to ${place}", '"Allow once"', '"Deny"', '"This thread only."', "Asked you: ", "Answered", "You answered", '"Every profile"', "Question for you"]) assert.ok(src.includes(w), w);
  assert.ok(src.includes('class="u-facts um-int-asked"'), "the facts, on the kit's dl");
  assert.ok(src.includes('class="ue-kids um-int-made"'), "after a grant, a row to Settings");
  assert.ok(src.includes("await answerInTurn(r, d, enablesProxy(d, proxy()))") && src.includes("await resolveAccessRequest(r.id, d, { enable_proxy: enable })"), "answered through the one call");
  assert.ok(src.includes("<dt>Other machines</dt>"), "Ruling 36: a fact, never a sentence");
  assert.ok(src.includes("useAccessRequest(id)"), "Inbox and its thread draw the same row");
});

test("Surface D's words: Inbox never Needs you, no mid-dot, no raw password field", () => {
  for (const f of ["settings/integrations/ThreadSuggestCard.tsx", "settings/integrations/AccessRequestCard.tsx", "design/integrations.css"]) {
    const s = source(f);
    assert.ok(!s.includes("·") && !s.includes("&middot;"), `${f}: no mid-dot`);
    assert.ok(!/Needs you/.test(s), `${f}: Inbox, never Needs you`);
    assert.ok(!/type="password"/.test(s), f);
    assert.ok(!/orange/i.test(s), f);
    if (f.endsWith(".tsx")) assert.ok(!/\bNode\b/.test(code(f)), `${f}: Machine, never Node`);
  }
  const card = code("settings/integrations/AccessRequestCard.tsx");
  // Its trail says where the request stands: the thread it was opened from, else Inbox.
  assert.ok(card.includes('<ScreenTrail shape="stacked" onGo={goUp} />') && card.includes("return backToList();"), "its trail, and the Inbox its own way back to the list");
  assert.ok(!card.includes("backLabelFor"), "no Back of its own");
  // Inbox and the ask's page carry the requests.
  const needs = source("asks/NeedsYou.tsx");
  assert.ok(needs.includes("<AccessRequestGroup") && needs.includes("requests().length"), "listed and counted in Inbox");
  const view = source("asks/AskView.tsx");
  assert.match(view, /<Show when=\{!isAccessRequestId\(props\.id\)\} fallback=\{<AccessRequestPage id=\{props\.id\} \/>\}>/);
  // The thread draws both cards and the sheet's host.
  const thread = source("thread/Thread.tsx");
  assert.ok(thread.includes("<ThreadSuggestCard") && thread.includes("<AccessRequestCard") && thread.includes("<SetupHost />"));
  assert.ok(thread.includes("placeRequests(calls, mine)"));
});

test("the scratch styles: tokens only, the phone's 44px rows, the start edge kept", () => {
  const css = source("design/integrations.css");
  // Comments cite issues (`#19439`), never colours: only the rules are held to tokens.
  assert.ok(!/#[0-9a-f]{3,8}\b/i.test(css.replace(/\/\*[\s\S]*?\*\//g, "")), "no colour of its own");
  assert.match(css, /html\[data-u-at="phone"\] \.um-int-card \.ue-card-2 \{[^}]*display: block/, "the suggestion card's second part, on the phone");
  assert.ok(!/\.ue-card-m\b/.test(css), "no dead mode-chip rule");
  assert.ok(!css.includes('.um-int-card[data-kind="ask"] .ue-card-2'), "no dead ask second-part rule");
  assert.match(css, /min-height: var\(--u-row\)/);
  assert.ok(!/margin-inline-start:\s*-/.test(css) && !/margin-left:\s*-/.test(css), "no negative inline-start overhang");
});
