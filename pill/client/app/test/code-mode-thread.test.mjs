// Code Mode in a thread (wiki architecture/harness-code-mode, Wave CM-2): a harness's tool calls batched in one local
// script draw everything a direct call draws. Pure parts run with no page: the script's tool ids (`isCodeModeTool`),
// the entry's `inner_tools`, `inner_calls` and `created_entities` read onto its action, its source drawn as code
// (`givenOf`), its output without the harness's wrapper, its deliverable cards placed in its turn, one suggestion card
// per call (a direct call's and the hub's entry for it are one), an access request held at the script that asked, and
// its `Made` chips. What needs a page is read from its source.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { SYNC_FRAMES, load, loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (rel) => readFileSync(resolve(SRC, rel), "utf8");

/** Anything: callable, any property, iterable. */
const stub = new Proxy(function () {}, {
  get: (_, k) => (k === Symbol.iterator ? function* () {} : k === Symbol.toPrimitive ? () => "" : stub),
  apply: () => stub,
  construct: () => stub,
});

/** Imports `src/<rel>.tsx` with no page: its JSX draws nothing and every import is stood in for. */
async function loadTsx(rel) {
  const js = ts.transpileModule(source(`${rel}.tsx`), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" },
  }).outputText;
  const deps = `__cmd_${Math.random().toString(36).slice(2)}`;
  globalThis[deps] = stub;
  const body = js
    .replace(/^import\s+["'][^"']+["'];?\s*$/gm, "")
    .replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, names) => {
      const list = names.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
      return `const { ${list.join(", ")} } = globalThis.${deps};`;
    });
  assert.doesNotMatch(body, /^import\s/m, `an import of ${rel} was not stood in for`);
  const out = join(mkdtempSync(join(tmpdir(), "pill-cmd-")), `${rel.replaceAll("/", "__")}.mjs`);
  writeFileSync(out, `const __h = () => null; const __F = () => null;\n${body}`);
  return import(pathToFileURL(out).href);
}

const B = await load("thread/blocks", SYNC_FRAMES);
const C = await load("thread/codeMode");
const P = await load("thread/deliverablePlacement");
const M = await load("thread/mediaRender");
const E = await load("attach/entityIds");
const R = await loadTsx("settings/integrations/AccessRequestCard");
const L = await load("thread/actionLanguage");
const [I, G] = await loadMany(["thread/integrationIcon", "settings/integrations/icons.gen"]);

const ITM = "itm_01MAD0H0DAMHKQH8B5XTDCB5TV";
const PAG = "pag_01MAD0EFSFAY1ZAB9X028R5AW1";
const OUT = "out_01MACZ7GFGVND38GYGN4JQX0EQ";

const start = (seq) => ({ seq, at: seq, block: 0, turn: { mark: "started", harness: "pi", model: "m" } });
const end = (seq) => ({ seq, at: seq, block: 0, turn: { mark: "ended", outcome: "completed" } });
const act = (seq, label, extra = {}, state = "done", block = seq) => ({ seq, at: seq, block, entry: { kind: "action", label, state, ...extra } });
const script = (seq, extra = {}, state = "done", block = seq) => act(seq, "Ran 3 workspace actions", { tool_id: "codemode", category: "run", ...extra }, state, block);
const ag = (turns) => turns.find((t) => t.kind === "ag");

// ---- the script's own call ------------------------------------------------------------------------------------------

test("isCodeModeTool: each harness's script tool, the Pill prefixes taken off; never the shell's `exec`", () => {
  for (const id of ["codemode", "execute", "REPL", "repl", "Poll", "code_mode", "mcp__pill__codemode", "pill:execute"]) assert.equal(C.isCodeModeTool(id), true, id);
  for (const id of ["", null, undefined, "exec", "bash", "read", "poll", "Execute", "codemode_search", "item_file"]) assert.equal(C.isCodeModeTool(id), false, String(id));
});

test("isCodeModeCall: `exec` is a script only where it carries one or traced inner calls; a shell command never", () => {
  assert.equal(C.isCodeModeCall("codemode"), true);
  assert.equal(C.isCodeModeCall("exec"), false);
  assert.equal(C.isCodeModeCall("exec", { input: { kind: "exec", command: "cargo test" } }), false);
  assert.equal(C.isCodeModeCall("exec", { input: { command: "ls", code: "  " } }), false);
  assert.equal(C.isCodeModeCall("exec", { input: { code: "await tools.read({ path: 'a' })" } }), true);
  assert.equal(C.isCodeModeCall("exec", { input: { kind: "unknown", name: "exec", input: { source: "x()" } } }), true);
  assert.equal(C.isCodeModeCall("exec", { innerTools: ["read"] }), true);
  assert.equal(C.isCodeModeCall("exec", { innerCalls: [{ id: "a" }] }), true);
  assert.equal(C.isCodeModeCall("bash", { input: { code: "x" }, innerTools: ["read"] }), false);
});

test("a shell `exec` is a command, never a script: no request card, its command drawn as before", () => {
  const shell = B.read([start(1), act(2, "Ran cargo test", { tool_id: "exec", category: "run" }), end(3)]);
  assert.deepEqual(ag(shell).blocks.map((b) => b.kind), ["work"]);
  assert.equal(B.givenOf({ kind: "exec", command: "cargo test" }, false, "Ran cargo test", null, "exec").script, undefined);
  // Codex's script call under `exec`, known by what it traced or carries.
  const codex = B.read([start(1), act(2, "Ran a script", { tool_id: "exec", inner_tools: ["integration_request_access"] }), end(3)]);
  assert.deepEqual(ag(codex).blocks.map((b) => b.kind), ["work", "integration_request"]);
  assert.equal(B.givenOf({ code: "return 1" }, false, "Ran a script", null, "exec").script, true);
});

test("the entry's inner tools, calls and entities are read onto its action, camelCase or snake_case alike", () => {
  const meta = B.actionMeta({
    tool_id: "codemode",
    inner_tools: ["read", "mcp__pill__deliverable_register", "tools.pill.item_file", "pill__item_file", "read"],
    inner_calls: [
      { id: "c1", toolId: "read", label: "Read Thread.tsx", category: "read", ok: true, durationMs: 12, path: "src/thread/Thread.tsx" },
      { id: "c2", tool_id: "item_file", label: "Filed a task", ok: false, duration_ms: 1400, started_at: 5, created_entities: [ITM] },
      { id: "c3", toolId: "query", label: "Queried logs", integration: "better-stack", visibility: "internal", startedAt: 9, createdEntities: ["bad"] },
      { nonsense: true },
    ],
    created_entities: [ITM, "itm_bad", ITM, PAG],
  });
  assert.deepEqual(meta.innerTools, ["read", "deliverable_register", "item_file"]);
  assert.deepEqual(meta.innerCalls, [
    { id: "c1", toolId: "read", label: "Read Thread.tsx", category: "read", ok: true, durationMs: 12, path: "src/thread/Thread.tsx" },
    { id: "c2", toolId: "item_file", label: "Filed a task", ok: false, durationMs: 1400, startedAt: 5, createdEntities: [ITM] },
    { id: "c3", toolId: "query", label: "Queried logs", integration: "better-stack", visibility: "internal", startedAt: 9 },
  ]);
  assert.deepEqual(meta.createdEntities, [ITM, PAG]);
  // A transcript from before the four step fields reads as it did.
  assert.deepEqual(C.readInnerCalls([{ id: "a", toolId: "read", label: "Read" }]), [{ id: "a", toolId: "read", label: "Read" }]);
  assert.equal(C.readInnerCalls([{ id: "a", toolId: "x", label: "X", integration: "a b", startedAt: -1 }])[0].integration, undefined);
});
test("an action that says none of them carries none: a direct call reads as it always has", () => {
  const item = ag(B.read([start(1), act(2, "Read a file", { tool_id: "read", category: "read" }), end(3)])).blocks[0].items[0];
  for (const k of ["innerTools", "innerCalls", "createdEntities"]) assert.equal(k in item, false, k);
  assert.deepEqual(B.actionMeta({ tool_id: "read", inner_tools: [], inner_calls: "x", created_entities: null }), { toolId: "read" });
});

test("said again, the script's inner calls are what the node says now: a field it no longer says is gone", () => {
  const turns = B.read([
    start(1),
    script(2, { inner_tools: ["read"], inner_calls: [{ id: "c1", toolId: "read", label: "Reading a file" }] }, "running", 2),
    script(3, { inner_tools: ["read", "item_file"], inner_calls: [{ id: "c1", toolId: "read", label: "Read a file", ok: true }, { id: "c2", toolId: "item_file", label: "Filed a task", ok: true }], created_entities: [ITM] }, "done", 2),
    end(4),
  ]);
  // Its calls, each a line of its own, keyed by the script's block and the call: the said-again copy took the place.
  const items = ag(turns).blocks[0].items;
  assert.deepEqual(items.map((i) => [i.key, i.text, i.state]), [["b2~s~c1", "Read a file", "done"], ["b2~s~c2", "Filed a task", "done"]]);
  assert.deepEqual(items[1].createdEntities, [ITM]);
  const again = B.read([start(1), script(2, { created_entities: [ITM] }, "running", 2), script(3, {}, "done", 2), end(4)]);
  assert.equal("createdEntities" in ag(again).blocks[0].items[0], false);
});
// ---- what it was given, and what it returned ------------------------------------------------------------------------

test("givenOf: a script's source is its one target, drawn as code, never a field (code, script or source)", () => {
  const js = "// read the spec\nconst a = await tools.read({ path: 'x' });\nreturn a;";
  for (const key of ["code", "script", "source"]) {
    const got = B.givenOf({ [key]: js, timeout_ms: 5000 }, false, "Ran 3 workspace actions", null, "codemode");
    assert.deepEqual(got, { lead: js, code: true, fields: [["timeout_ms", 5000]], script: true }, key);
  }
  // Known by the name its call carries where no tool id came.
  assert.equal(B.givenOf({ kind: "unknown", name: "execute", input: { code: js } }).script, true);
  assert.equal(B.givenOf({ kind: "unknown", name: "execute", input: { code: js } }).lead, js);
  // A shell `exec` with a command stays a command; a call that is no script is read as it always was.
  assert.deepEqual(B.givenOf({ kind: "exec", command: "npm test" }, false, "Ran tests", null, "exec"), { lead: "npm test", code: true, fields: [] });
  assert.deepEqual(B.givenOf({ code: "x" }, false, "Read", null, "read"), { lead: "", code: false, fields: [["code", "x"]] });
  // A subagent's task is never a script.
  assert.equal(B.givenOf({ prompt: "Scan", code: js }, true, "Scan", null, "codemode").script, undefined);
});

test("a script folds past its first 10 lines, whole once opened", () => {
  const long = Array.from({ length: 14 }, (_, i) => `line ${i + 1}`).join("\n");
  assert.deepEqual(C.scriptClip(long, false), { text: long.split("\n").slice(0, 10).join("\n"), lines: 14, cut: true });
  assert.deepEqual(C.scriptClip(long, true), { text: long, lines: 14, cut: false });
  assert.deepEqual(C.scriptClip("a\nb\n\n", false), { text: "a\nb", lines: 2, cut: false });
  assert.equal(C.codeModeSource({ script: "  ", source: "x" }), "x");
  assert.equal(C.codeModeSource("code"), "");
});

test("the harness's wrapper is taken off a script's output: its head, its wall time, its part markers", () => {
  assert.equal(C.stripScriptWrapper("Script completed\nWall time 1.2 seconds\nOutput:\nhello\n"), "hello\n");
  assert.equal(C.stripScriptWrapper("Script failed\nWall time 0.4 seconds\nOutput:\nTypeError: x is undefined"), "TypeError: x is undefined");
  assert.equal(C.stripScriptWrapper("==> text 1/2 <==\nfirst\n==> text 2/2 <==\nsecond"), "first\nsecond");
  assert.equal(C.stripScriptWrapper("Script completed\nWall time 3.0 seconds\nOutput:\n==> text 1/1 <==\n{\"ok\":true}"), "{\"ok\":true}");
  // Words that only mention it are left alone.
  assert.equal(C.stripScriptWrapper("The Script completed early.\nWall time is fine"), "The Script completed early.\nWall time is fine");
  assert.equal(C.stripScriptWrapper(""), "");
});

// ---- deliverable cards ------------------------------------------------------------------------------------------

test("writesDeliverable: a script that registered, patched or proposed a deliverable, or published with AppDrop, inside it", () => {
  for (const t of ["deliverable_register", "deliverable_patch", "deliverable_propose", "integration_appdrop_publish", "mcp__pill__deliverable_register"]) {
    assert.equal(P.writesDeliverable({ kind: "action", toolId: "codemode", text: "Ran 2 workspace actions", innerTools: ["read", t] }), true, t);
  }
  assert.equal(P.writesDeliverable({ kind: "action", toolId: "codemode", innerCalls: [{ toolId: "deliverable_patch" }] }), true);
  assert.equal(P.writesDeliverable({ kind: "action", toolId: "codemode", innerTools: ["deliverable_inspect", "read"] }), false);
  assert.equal(P.writesDeliverable({ kind: "action", toolId: "codemode" }), false);
  // A direct call still reads as it did.
  assert.equal(P.writesDeliverable({ kind: "action", toolId: "deliverable_register" }), true);
  assert.equal(P.writesDeliverable({ kind: "thought", innerTools: ["deliverable_register"] }), false);
});

test("settledWrites: a running script's writes count as each returns, its own once it returned", () => {
  const running = { kind: "action", state: "running", toolId: "codemode", innerTools: ["deliverable_register"], innerCalls: [{ toolId: "deliverable_register" }] };
  assert.equal(P.settledWrites(running), 0);
  assert.equal(P.settledWrites({ ...running, innerCalls: [{ toolId: "deliverable_register", ok: true }] }), 1);
  assert.equal(P.settledWrites({ ...running, state: "done", innerCalls: [{ toolId: "deliverable_register", ok: true }] }), 2);
  assert.equal(P.settledWrites({ kind: "action", state: "done", toolId: "deliverable_patch" }), 1);
  assert.equal(P.settledWrites({ kind: "action", state: "done", toolId: "read" }), 0);
});

test("a deliverable a script wrote stands in the script's turn, as a direct call's does", () => {
  const T0 = 1_800_000_000_000;
  const turns = B.read([
    { seq: 1, at: T0, block: 0, turn: { mark: "started", harness: "pi", model: "m" } },
    { seq: 2, at: T0 + 1000, block: 2, entry: { kind: "action", label: "Ran 2 workspace actions", state: "done", tool_id: "codemode", inner_tools: ["deliverable_register"] } },
    { seq: 3, at: T0 + 2000, block: 0, turn: { mark: "ended", outcome: "completed" } },
    { seq: 4, at: T0 + 600_000, block: 0, turn: { mark: "started", harness: "pi", model: "m" } },
    { seq: 5, at: T0 + 601_000, block: 5, entry: { kind: "text", text: "Later." } },
    { seq: 6, at: T0 + 700_000, block: 0, turn: { mark: "ended", outcome: "completed" } },
  ]);
  const d = { id: "dlv_1", name: "Spec", rev: 1, revision_count: 1, created_at: T0 + 1500, updated_at: T0 + 1500 };
  const placed = P.placeDeliverables(turns, [d], { hasEarlier: false });
  const first = turns.filter((t) => t.kind === "ag")[0];
  assert.deepEqual(placed.at.get(first.key)?.map((p) => p.key), ["dlv_1|live"]);
});

test("Thread reads its files again as a script's writes settle", () => {
  const T = source("thread/Thread.tsx");
  assert.match(T, /for \(const it of b\.items\) n \+= settledWrites\(it\);/);
  assert.doesNotMatch(T, /writesDeliverable\(it\) && it\.state !== "running"/);
  // Its renders the same way (#58709 M4).
  assert.match(T, /for \(const it of b\.items\) n \+= settledRenders\(it\);/);
});

// ---- integration cards --------------------------------------------------------------------------------------------

const suggestEntry = (seq, extra = {}) => ({ seq, at: seq, block: seq, entry: { kind: "integration_suggest", integrations: ["sentry"], reason: "To read the errors", ...extra } });

test("a direct suggestion and the hub's entry for it are one card: the call's, with the entry's whole payload", () => {
  const turns = B.read([start(1), act(2, "Suggesting integrations", { tool_id: "integration_suggest" }, "running", 2), suggestEntry(3), act(4, "Suggested integrations", { tool_id: "integration_suggest" }, "done", 2), end(5)]);
  const cards = ag(turns).blocks.filter((b) => b.kind === "integration_suggest");
  assert.equal(cards.length, 1);
  assert.equal(cards[0].key, "i2");
  assert.deepEqual(cards[0].entry.integrations, ["sentry"]);
  assert.equal(cards[0].state, "done");
  assert.equal(cards[0].seq, 4);
});

test("a script's suggestion is the hub's entry alone: one card, after the script's run", () => {
  const turns = B.read([start(1), script(2, { inner_tools: ["integration_suggest"] }, "running", 2), suggestEntry(3), script(4, { inner_tools: ["integration_suggest"] }, "done", 2), end(5)]);
  const blocks = ag(turns).blocks;
  assert.deepEqual(blocks.map((b) => b.kind), ["work", "integration_suggest"]);
  assert.equal(blocks[1].entry.reason, "To read the errors");
  // The entry said again changes its card in place.
  const again = B.read([start(1), script(2, {}, "done"), suggestEntry(3), { ...suggestEntry(4, { state: "dismissed" }), block: 3 }, end(5)]);
  const cards = ag(again).blocks.filter((b) => b.kind === "integration_suggest");
  assert.equal(cards.length, 1);
  assert.equal(cards[0].entry.state, "dismissed");
});

test("two suggestions in a turn: a direct call's entry fills its card, a script's draws its own; a failed call's is passed over", () => {
  const turns = B.read([
    start(1),
    act(2, "Suggested integrations", { tool_id: "integration_suggest" }, "failed"),
    act(3, "Suggested integrations", { tool_id: "integration_suggest" }),
    suggestEntry(4, { integrations: ["datadog"] }),
    script(5, { inner_tools: ["integration_suggest"] }),
    suggestEntry(6, { integrations: ["sentry"] }),
    end(7),
  ]);
  const cards = ag(turns).blocks.filter((b) => b.kind === "integration_suggest");
  assert.deepEqual(cards.map((c) => [c.key, c.entry?.integrations?.[0] ?? null]), [["i2", null], ["i3", "datadog"], ["b6", "sentry"]]);
  // A new turn starts afresh: an entry never fills a call of a turn before.
  const later = B.read([start(1), act(2, "Suggested integrations", { tool_id: "integration_suggest" }), end(3), start(4), suggestEntry(5), end(6)]);
  assert.equal(later.filter((t) => t.kind === "ag").flatMap((t) => t.blocks).filter((b) => b.kind === "integration_suggest").length, 2);
});

test("a script that asked for an integration's access holds its request card where it stands, as a direct call does", () => {
  const turns = B.read([start(1), act(2, "Read a file", { tool_id: "read" }), script(3, { inner_tools: ["integration_request_access"] }), act(4, "Ran the tests", { tool_id: "bash" }), end(5)]);
  const blocks = ag(turns).blocks;
  assert.deepEqual(blocks.map((b) => b.kind), ["work", "integration_request", "work"]);
  assert.equal(blocks[1].key, "i3");
  // Each call inside is a card of its own; said again with more, only the new ones are added, in place after the run.
  const two = B.read([
    start(1),
    script(2, { inner_calls: [{ id: "a", toolId: "integration_request_access", label: "Asked for Sentry" }] }, "running", 2),
    act(3, "Ran the tests", { tool_id: "bash" }),
    script(4, { inner_calls: [{ id: "a", toolId: "integration_request_access", label: "Asked for Sentry" }, { id: "b", toolId: "mcp__pill__integration_request_access", label: "Asked for Linear" }] }, "done", 2),
    end(5),
  ]);
  const b2 = ag(two).blocks;
  assert.deepEqual(b2.map((b) => b.key), ["w2", "i2", "i2.2", "w3"]);
  // A direct call that is no script, whatever it says inside, draws no request.
  const direct = B.read([start(1), act(2, "Read a file", { tool_id: "read", inner_tools: ["integration_request_access"] }), end(3)]);
  assert.deepEqual(ag(direct).blocks.map((b) => b.kind), ["work"]);
});

test("placeRequests holds the request at the script's card, never loose at the bottom", () => {
  const T0 = 1_800_000_000_000;
  const turns = B.read([
    { seq: 1, at: T0, block: 0, turn: { mark: "started", harness: "pi", model: "m" } },
    { seq: 2, at: T0 + 1000, block: 2, entry: { kind: "action", label: "Ran a script", state: "done", tool_id: "codemode", inner_tools: ["integration_request_access"] } },
    { seq: 3, at: T0 + 9000, block: 0, turn: { mark: "ended", outcome: "completed" } },
  ]);
  // As Thread gathers them.
  const calls = [];
  for (const t of turns) if (t.kind === "ag") for (const b of t.blocks) if (b.kind === "integration_request") calls.push({ key: b.key, at: b.at });
  const placed = R.placeRequests(calls, [{ id: "irq_1", created_at: T0 + 1500 }]);
  assert.equal(placed.at.get("i2"), "irq_1");
  assert.deepEqual(placed.loose, []);
});

// ---- Made chips ---------------------------------------------------------------------------------------------------

test("madeIds: the entities a script's calls made, each a whole id once, at most four", () => {
  assert.deepEqual(E.madeIds([ITM, "nope", ITM, PAG]).map((f) => [f.id, f.kind]), [[ITM, "item"], [PAG, "page"]]);
  assert.deepEqual(E.madeIds(null), []);
  const many = ["itm", "out", "thr", "pag", "ask"].map((p) => `${p}_01MAD0H0DAMHKQH8B5XTDCB5TV`);
  assert.equal(E.madeIds(many).length, 4);
  assert.equal(E.madeIds(many, 12).length, 5);
});

test("creatingInside and createdInScript: a script that filed, created or raised something, read from its trace", () => {
  assert.equal(E.creatingInside(["read", "item_file", "page_create"]), "item_file");
  assert.equal(E.creatingInside(["read"]), null);
  assert.equal(E.creatingInside(undefined), null);
  const calls = [
    { toolId: "read", output: `saw ${PAG}` },
    { toolId: "item_file", output: JSON.stringify({ id: ITM }), input: { outcome: OUT } },
    { toolId: "page_create", output: `made ${PAG}` },
  ];
  // Each call's own made ids first; an id only its input named (the outcome it was filed under) is no chip.
  assert.deepEqual(E.createdInScript(calls, "", ["item_file"]).map((f) => f.id), [ITM, PAG]);
  // No creating call in its trace: the script's own output, for the first creating tool it called.
  // No trace of its calls (a node before CM-1): each creating tool it named counts as one call that kept no output.
  assert.deepEqual(E.createdInScript([], `Filed ${ITM}`, ["read", "item_file"]).map((f) => f.id), [ITM]);
  assert.deepEqual(E.createdInScript([], `Filed ${ITM}`, null), []);
});

test("Made: a script's chips are its entry's ids at once, else read from its detail's trace once it returned", () => {
  const T = source("thread/Thread.tsx");
  const made = T.slice(T.indexOf("function Made("), T.indexOf("/** How far a subagent has got"));
  assert.match(made, /const script = \(\) => props\.item\.kind === "action" && isCodeModeCall\(props\.item\.toolId, props\.item\);/);
  assert.match(made, /madeIds\(saidKey\(\) \? saidKey\(\)\.split\(" "\) : \[\]\)/);
  assert.match(made, /if \(script\(\)\) return creatingInside\(props\.item\.innerTools\);/);
  assert.match(made, /createdInScript\(readCodeModeCalls\(whole\?\.code_mode_calls\), str\(whole\?\.output\), props\.item\.innerTools, 4, props\.thread\)/);
  assert.match(made, /if \(!t \|\| given \|\| seq === undefined \|\| state === "running" \|\| state === "failed"\) return;/);
  assert.match(made, /const shown = createMemo\(\(\) => \(said\(\)\.length \? said\(\) : ids\(\)\)\.filter\(\(f\) => f\.id !== props\.thread\)\);/);
});

// ---- the opened script, as drawn -----------------------------------------------------------------------------------

// ---- Step 4 fix round (Review 1 #46674, Hive audit #46702) --------------------------------------------------------

/** Pieces at real times (ms): a suggestion call's start and end, and the hub's entry, placed apart as they come. */
const T0 = 1_800_000_000_000;
const ms = (s) => T0 + s * 1000;
const at = (seq, s, piece) => ({ ...piece, seq, at: ms(s) });
const call = (seq, s, state, block) => at(seq, s, act(seq, "Suggested integrations", { tool_id: "integration_suggest" }, state, block));
const entryAt = (seq, s, extra = {}) => at(seq, s, suggestEntry(seq, extra));
const cardsOf = (turns) => turns.filter((t) => t.kind === "ag").flatMap((t) => t.blocks).filter((b) => b.kind === "integration_suggest");
const said = (c) => [c.key, c.entry?.integrations?.[0] ?? null];

test("P2-1: a first call that found nothing never takes the retry's entry: the retry's card holds it, one card offers", () => {
  const turns = B.read([start(1), call(2, 1, "running", 2), call(3, 2, "done", 2), call(4, 3, "running", 4), entryAt(5, 3.5, { integrations: ["sentry"] }), call(6, 4, "done", 4), end(7)]);
  assert.deepEqual(cardsOf(turns).map(said), [["i2", null], ["i4", "sentry"]]);
});

test("P2-1: an entry that lands before its call's start piece folds into the call's card, under the call's key", () => {
  const turns = B.read([start(1), entryAt(2, 1, { integrations: ["sentry"] }), call(3, 1.2, "running", 3), call(4, 2, "done", 3), end(5)]);
  const cards = cardsOf(turns);
  assert.deepEqual(cards.map(said), [["i3", "sentry"]]);
  assert.equal(cards[0].state, "done");
  // Read again with the entry said once more (its state moved): still the call's card, never a second.
  const again = B.read([start(1), entryAt(2, 1), call(3, 1.2, "running", 3), { ...entryAt(4, 1.5, { state: "dismissed" }), block: 2 }, call(5, 2, "done", 3), end(6)]);
  assert.deepEqual(cardsOf(again).map((c) => [c.key, c.entry?.state]), [["i3", "dismissed"]]);
});

test("P2-1: two calls in flight each take their own entry, in the order they were made", () => {
  const turns = B.read([
    start(1),
    call(2, 1, "running", 2),
    call(3, 1.1, "running", 3),
    entryAt(4, 1.5, { integrations: ["sentry"] }),
    entryAt(5, 1.6, { integrations: ["datadog"] }),
    call(6, 2, "done", 2),
    call(7, 2.1, "done", 3),
    end(8),
  ]);
  assert.deepEqual(cardsOf(turns).map(said), [["i2", "sentry"], ["i3", "datadog"]]);
});

test("P2-1: a runner that takes no hub entries draws the call's card alone; an entry far from any call (a script's) keeps its own", () => {
  const bare = B.read([start(1), call(2, 1, "running", 2), call(3, 2, "done", 2), end(4)]);
  assert.deepEqual(cardsOf(bare).map(said), [["i2", null]]);
  const far = B.read([start(1), call(2, 1, "done", 2), script(3, { inner_tools: ["integration_suggest"] }), entryAt(4, 30, { integrations: ["sentry"] }), end(5)]);
  assert.deepEqual(cardsOf(far).map(said), [["i2", null], ["b4", "sentry"]]);
  // Never across turns.
  const later = B.read([start(1), call(2, 1, "done", 2), end(3), start(4), entryAt(5, 1.5), end(6)]);
  assert.equal(cardsOf(later).length, 2);
  assert.equal(B.SUGGEST_SLACK_MS, 5000);
});

test("P2-2: a script's requests hold its cards in the order made, and its first keeps its card as the script makes more", () => {
  const calls = [{ key: "i5", at: 100 }, { key: "i5.2", at: 100 }, { key: "i5.3", at: 100 }];
  const rows = [{ id: "r1", created_at: 200 }, { id: "r2", created_at: 300 }, { id: "r3", created_at: 400 }];
  assert.deepEqual([...R.placeRequests(calls, rows).at], [["i5", "r1"], ["i5.2", "r2"], ["i5.3", "r3"]]);
  // Mid-run: one call and one request, then a second call before its request exists: r1 stays on i5.
  assert.deepEqual([...R.placeRequests(calls.slice(0, 1), rows.slice(0, 1)).at], [["i5", "r1"]]);
  assert.deepEqual([...R.placeRequests(calls.slice(0, 2), rows.slice(0, 1)).at], [["i5", "r1"]]);
  assert.deepEqual([...R.placeRequests(calls.slice(0, 2), rows.slice(0, 2)).at], [["i5", "r1"], ["i5.2", "r2"]]);
  // A newer call still takes a request made after it, as before.
  const placed = R.placeRequests([{ key: "i1", at: 100 }, { key: "i9", at: 900 }], [{ id: "r", created_at: 950 }]);
  assert.deepEqual([...placed.at], [["i9", "r"]]);
  // As Thread gathers them from a script said again with more calls.
  const two = B.read([
    start(1),
    script(2, { inner_calls: [{ id: "a", toolId: "integration_request_access", label: "Asked for Sentry" }] }, "running", 2),
    script(3, { inner_calls: [{ id: "a", toolId: "integration_request_access", label: "Asked for Sentry" }, { id: "b", toolId: "integration_request_access", label: "Asked for Linear" }] }, "done", 2),
    end(4),
  ]);
  const gathered = [];
  for (const t of two) if (t.kind === "ag") for (const b of t.blocks) if (b.kind === "integration_request") gathered.push({ key: b.key, at: b.at });
  assert.deepEqual([...R.placeRequests(gathered, [{ id: "r1", created_at: 3 }]).at], [["i2", "r1"]]);
});

test("P2-3: Made keys its detail read on a memo, so a settled call never reads its detail again as pieces stream", () => {
  const T = source("thread/Thread.tsx");
  const made = T.slice(T.indexOf("function Made("), T.indexOf("/** How far a subagent has got"));
  assert.match(made, /const readKey = createMemo\(\(\) => `\$\{tool\(\) \?\? ""\}\|\$\{props\.item\.state \?\? ""\}\|\$\{props\.item\.codeModeStepId \? stepReadOn\(props\.item\) : \(props\.item\.seq \?\? ""\)\}\|/);
  assert.match(made, /createEffect\(\s*readKey,\s*\(key\) => \{/);
  assert.doesNotMatch(made, /createEffect\(\s*\(\) =>/, "no effect keyed on a bare getter");
});

test("M1: the wrapper's head goes, bare or with CRLF; words that only start so stay", () => {
  assert.equal(C.stripScriptWrapper("Script completed"), "");
  assert.equal(C.stripScriptWrapper("Script completed\n"), "");
  assert.equal(C.stripScriptWrapper("Script completed\r\nWall time 1.0 seconds\r\nOutput:\r\nhi\r\n"), "hi\r\n");
  assert.equal(C.stripScriptWrapper("Script failed  \nboom"), "boom");
  assert.equal(C.stripScriptWrapper("Script completed in 3 steps\nnext"), "Script completed in 3 steps\nnext");
  assert.equal(C.stripScriptWrapper("==> text 1/2 <==\r\na\r\n==> text 2/2 <==\r\nb"), "a\r\nb");
});

test("M2: another server's tool that shares a script tool's name is that server's tool, as its line reads it", () => {
  assert.equal(B.givenOf({ kind: "mcp", server: "sandbox", tool: "execute", input: { code: "print(1)" } }).script, undefined);
  assert.deepEqual(B.givenOf({ kind: "mcp", server: "sandbox", tool: "execute", input: { code: "print(1)" } }).fields, [["code", "print(1)"]]);
  assert.equal(B.givenOf({ kind: "mcp", server: "pill", tool: "codemode", input: { code: "x()" } }).script, true);
  assert.equal(B.givenOf({ kind: "mcp", server: "sandbox", tool: "execute", input: { code: "x()" } }, false, "", null, "codemode").script, true, "its tool id decides");
});

test("M5: Poll, REPL and execute read as running something", () => {
  for (const id of ["Poll", "REPL", "execute", "codemode", "code_mode"]) assert.equal(L.effectiveCategory({ text: "", toolId: id }), "run", id);
});

test("M8: steps that share an id are told apart, the same way in the entry and the detail, so they still match", () => {
  const entry = C.readInnerCalls([{ id: "a", toolId: "read", label: "Read x" }, { id: "a", toolId: "read", label: "Read y" }, { id: "a", toolId: "grep", label: "Searched" }]);
  assert.deepEqual(entry.map((x) => x.id), ["a", "a~2", "a~3"]);
  const detail = C.readCodeModeCalls([{ id: "a", tool_id: "read", label: "Read x" }, { id: "a", tool_id: "read", label: "Read y", output: "y" }, { id: "a", tool_id: "grep", label: "Searched" }]);
  assert.deepEqual(detail.map((x) => x.id), ["a", "a~2", "a~3"]);
  assert.equal(detail[1].output, "y");
  assert.deepEqual(C.readInnerCalls([{ toolId: "read", label: "Read" }, { id: "s0", toolId: "read", label: "Read" }]).map((x) => x.id), ["s0", "s0~2"]);
});

// ---- CM-3 dogfood fixes -------------------------------------------------------------------------------------------

test("dogfood: OpenCode keeps no per-step output, so a script's creating step says nothing and its own output is read", () => {
  const steps = [{ toolId: "read", output: "" }, { toolId: "item_file", output: "", input: { title: "Fix the build", outcome: OUT } }];
  assert.deepEqual(E.createdInScript(steps, JSON.stringify({ output: { item: ITM } }), ["read", "item_file"]).map((f) => f.id), [ITM]);
  // A step that did keep its output still wins over the script's.
  assert.deepEqual(E.createdInScript([{ toolId: "page_create", output: `made ${PAG}` }], `also ${ITM}`, ["page_create"]).map((f) => f.id), [PAG]);
  assert.deepEqual(E.createdInScript(steps, "", ["item_file"]), []);
});

test("dogfood: Made never draws a chip for the thread it stands in (an answer may echo its caller's thread)", () => {
  const T = source("thread/Thread.tsx");
  const made = T.slice(T.indexOf("function Made("), T.indexOf("/** How far a subagent has got"));
  assert.match(made, /\.filter\(\(f\) => f\.id !== props\.thread\)/);
  assert.match(made, /<For each=\{shown\(\)\}>/);
  // The same rule, run: a Pi `outcome_propose` answer naming its outcome, its ask and the calling thread.
  const THR = "thr_01MAD0N6B8DHHAXRH481WSDK6Y";
  const ASK = "ask_01MAD0EFSFAY1ZAB9X028R5AW1";
  const found = E.createdIds("outcome_propose", JSON.stringify({ outcome: OUT, ask: ASK, thread: THR }));
  assert.deepEqual(found.filter((f) => f.id !== THR).map((f) => f.id), [OUT, ASK]);
  assert.deepEqual(E.madeIds([THR, ITM]).filter((f) => f.id !== THR).map((f) => f.id), [ITM]);
});

// ---- Review 2c: unambiguous chips, parity with CM-1's `created_entities` -------------------------------------------

const ids5 = ["A", "B", "C", "D", "E"].map((x) => `itm_01MAD0H0DAMHKQH8B5XTDCB5T${x}`);

test("unambiguous chips: a script that listed items and filed one, its answer naming them all, draws no guessed chip", () => {
  const steps = [{ toolId: "items_list", output: "", ok: true }, { toolId: "item_file", output: "", ok: true }];
  const answer = JSON.stringify({ open: ids5.slice(0, 4), filed: ids5[4] });
  assert.deepEqual(E.createdInScript(steps, answer, ["items_list", "item_file"]), []);
  // Two filed, two named: both are its own.
  const two = [{ toolId: "item_file", output: "", ok: true }, { toolId: "item_file", output: "", ok: true }];
  assert.deepEqual(E.createdInScript(two, JSON.stringify({ filed: ids5.slice(0, 2) }), ["item_file"]).map((f) => f.id), ids5.slice(0, 2));
});

test("unambiguous chips: a filing that failed and was caught made nothing, whatever the answer names", () => {
  const caught = [{ toolId: "item_file", output: "", ok: false, error: `outcome ${OUT} is closed` }];
  assert.deepEqual(E.createdInScript(caught, `outcome ${OUT} is closed`, ["item_file"]), []);
  const errorOnly = [{ toolId: "item_file", error: "refused" }];
  assert.deepEqual(E.createdInScript(errorOnly, `tried ${ids5[0]}`, ["item_file"]), []);
});

test("unambiguous chips: one filing with no output of its own, one item in the answer: its chip, of its own kind only", () => {
  const one = [{ toolId: "item_file", output: "", input: { outcome: OUT }, ok: true }];
  assert.deepEqual(E.createdInScript(one, JSON.stringify({ output: { item: ids5[0] } }), ["item_file"]).map((f) => f.id), [ids5[0]]);
  // An outcome the answer names beside it is no chip of a filing's.
  assert.deepEqual(E.createdInScript(one, JSON.stringify({ item: ids5[0], outcome: OUT }), ["item_file"]).map((f) => f.id), [ids5[0]]);
  // The thread itself never counts: a thread made beside the caller's own echoed is still unambiguous.
  const THR = "thr_01MAD0N6B8DHHAXRH481WSDK6Y";
  const MADE = "thr_01MAD0P1SDBCKG3PTKTWXPZCH3";
  const spawn = [{ toolId: "thread_create", output: "", ok: true }];
  assert.deepEqual(E.createdInScript(spawn, JSON.stringify({ thread: MADE, parent: THR }), ["thread_create"], 4, THR).map((f) => f.id), [MADE]);
  // An id a step's own output named is that step's, never counted again from the answer.
  const mixed = [{ toolId: "item_file", output: `filed ${ids5[0]}`, ok: true }, { toolId: "item_file", output: "", ok: true }];
  assert.deepEqual(E.createdInScript(mixed, JSON.stringify({ items: [ids5[0], ids5[1]] }), ["item_file"]).map((f) => f.id), [ids5[0], ids5[1]]);
});

// ---- r3: a script's calls are individual actions (owner direction on ask_01MADPQGEZ4YD3KQJQ3V7M2MXD) ---------------

const T1 = 1_800_000_000_000;
const traced = (seq, calls, extra = {}, state = "done", block = seq) => script(seq, { inner_calls: calls, ...extra }, state, block);
const stepsIn = (turns) => ag(turns).blocks.filter((b) => b.kind === "work").flatMap((b) => b.items);

test("expandCodeModeWork: a traced script is drawn as its calls, each a full action with a stable key", () => {
  const calls = [
    { id: "a", toolId: "read", label: "Read Thread.tsx", category: "read", ok: true, durationMs: 12, path: "src/thread/Thread.tsx", startedAt: T1 },
    { id: "b", toolId: "search_code", label: "Searched GitHub for useDetail", category: "integration", integration: "github", ok: true, startedAt: T1 + 20, durationMs: 300 },
    { id: "c", toolId: "item_file", label: "Filed a task", category: "task", ok: true, createdEntities: [ITM] },
    { id: "d", toolId: "searchTools", label: "Checked available tools", category: "other", visibility: "internal", ok: true },
  ];
  const items = stepsIn(B.read([start(1), act(2, "Read a file", { tool_id: "read", category: "read" }), traced(3, calls), end(4)]));
  assert.deepEqual(items.map((i) => i.key), ["b2", "b3~s~a", "b3~s~b", "b3~s~c", "b3~s~d"]);
  const [, a, b, c, d] = items;
  assert.deepEqual(
    { ...a },
    { kind: "action", text: "Read Thread.tsx", state: "done", key: "b3~s~a", at: T1, end: T1 + 12, codeModeStepId: "a", seq: 3, toolId: "read", category: "read", stepPath: "src/thread/Thread.tsx" },
  );
  assert.equal(b.integration, "github");
  assert.equal(b.end, T1 + 320);
  assert.deepEqual(c.createdEntities, [ITM]);
  assert.equal(c.at, 3, "no start said: the script's");
  assert.equal(d.visibility, "internal");
  for (const i of items.slice(1)) for (const k of ["innerTools", "innerCalls"]) assert.equal(k in i, false, k);
});

test("a script still running: its calls read live, the one with no answer yet runs and is the live end", () => {
  const turns = B.read([start(1), traced(2, [{ id: "a", toolId: "read", label: "Read a.ts", ok: true }, { id: "b", toolId: "grep", label: "Searching for TODO", category: "search" }], {}, "running")]);
  const items = stepsIn(turns);
  assert.deepEqual(items.map((i) => [i.text, i.state]), [["Read a.ts", "done"], ["Searching for TODO", "running"]]);
  assert.deepEqual(B.liveEnd(ag(turns)), { block: "w2", item: "b2~s~b" });
  // The turn ends with the script never said again: its call that had no answer settles with it, its words in the past.
  const ended = stepsIn(B.read([start(1), traced(2, [{ id: "b", toolId: "grep", label: "Searching for TODO", category: "search" }], {}, "running"), { seq: 3, at: 3, block: 0, turn: { mark: "ended", outcome: "completed" } }]));
  assert.deepEqual(ended.map((i) => [i.text, i.state]), [["Searched for TODO", "done"]]);
});

test("its run reads as what was done, never 'Ran N workspace actions'; one call unwraps; plumbing tucks away", () => {
  const calls = [
    { id: "a", toolId: "read", label: "Read a.ts", category: "read", ok: true },
    { id: "b", toolId: "read", label: "Read b.ts", category: "read", ok: true },
    { id: "c", toolId: "search_code", label: "Searched GitHub", category: "integration", integration: "github", ok: true },
    { id: "d", toolId: "item_update", label: "Updated a task", category: "task", ok: true },
    { id: "e", toolId: "searchTools", label: "Checked available tools", category: "other", visibility: "internal", ok: true },
  ];
  const work = ag(B.read([start(1), traced(2, calls), end(3)])).blocks[0];
  const s = B.summary(work.items);
  assert.doesNotMatch(s.line, /workspace actions|script/i);
  assert.match(s.line, /2 files/);
  const split = L.summarizeWork(work.items);
  assert.equal(split.visible.length, 4);
  assert.equal(split.internal.length, 1);
  // One visible call: one line, no fold to open.
  const one = ag(B.read([start(1), traced(2, [calls[0], calls[4]]), end(3)])).blocks[0];
  assert.equal(L.summarizeWork(one.items).visible.length, 1);
  // Plumbing is never the live end.
  const live = ag(B.read([start(1), traced(2, [{ ...calls[0] }, { id: "x", toolId: "searchTools", label: "Checking tools", visibility: "internal" }], {}, "running")]));
  assert.equal(B.liveEnd(live), null);
});

test("each call leads with its integration's own icon: the node's word, else its tool", () => {
  const items = stepsIn(B.read([
    start(1),
    traced(2, [
      { id: "a", toolId: "dns_records", label: "Listed DNS records", integration: "cloudflare", ok: true },
      { id: "b", toolId: "mcp:better-stack:query", label: "Queried logs", ok: true },
      { id: "c", toolId: "desk_open", label: "Opened the desk", integration: "com.example.desk", ok: true },
      { id: "d", toolId: "read", label: "Read a.ts", ok: true },
    ]),
    end(3),
  ]));
  const none = () => undefined;
  assert.equal(I.resolveActionIntegrationIcon(items[0], none), G.INTEGRATION_ICONS.cloudflare);
  assert.equal(I.resolveActionIntegrationIcon(items[1], none), G.INTEGRATION_ICONS["better-stack"]);
  const svg = '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/></svg>';
  assert.ok(I.resolveActionIntegrationIcon(items[2], (m) => (m("com.example.desk") ? svg : undefined)), "a custom plugin's own icon");
  assert.equal(I.resolveActionIntegrationIcon(items[3], none), null, "no integration: the line keeps its own icon");
  // The line draws it as any action's (WorkLine's brand()).
  const T = source("thread/Thread.tsx");
  assert.match(T, /const brand = createMemo\(\(\) => \(isAction\(\) && !props\.agent && !step\(\) && !parts\(\) \? integrationIconOf\(props\.item\) : null\)\);/);
});

test("a script that failed outside its calls ends with one failed 'Ran code' line; one whose call failed says it there", () => {
  const ok = [{ id: "a", toolId: "read", label: "Read a.ts", ok: true }];
  const failed = stepsIn(B.read([start(1), traced(2, ok, {}, "failed"), end(3)]));
  assert.deepEqual(failed.map((i) => [i.key, i.text, i.state]), [["b2~s~a", "Read a.ts", "done"], ["b2~err", "Ran code", "failed"]]);
  assert.equal(failed[1].toolId, "codemode", "opened, it shows the script and its error");
  assert.equal(failed[1].category, "run");
  const own = stepsIn(B.read([start(1), traced(2, [...ok, { id: "b", toolId: "bash", label: "Ran the tests", ok: false }], {}, "failed"), end(3)]));
  assert.deepEqual(own.map((i) => i.state), ["done", "failed"]);
  // A call with no answer in a script that failed failed with it.
  const lost = stepsIn(B.read([start(1), traced(2, [{ id: "a", toolId: "bash", label: "Running the tests" }], {}, "failed"), end(3)]));
  assert.deepEqual(lost.map((i) => [i.text, i.state]), [["Ran the tests", "failed"]]);
});

test("a script with no trace (none said, or kept back) stays one line: its source behind it, its wrapper stripped", () => {
  const items = stepsIn(B.read([start(1), script(2, { inner_tools: ["read"] }), end(3)]));
  assert.deepEqual(items.map((i) => i.key), ["b2"]);
  assert.equal(items[0].toolId, "codemode");
  const T = source("thread/Thread.tsx");
  const body = T.slice(T.indexOf("function ActionBody("), T.indexOf("function ScriptSource("));
  assert.match(body, /<ScriptSource source=\{given\(\)\.lead\}/);
  assert.match(body, /stripScriptWrapper\(str\(d\(\)\?\.output\)\)/);
  assert.doesNotMatch(T, /CodeModeSteps|CodeModeStepLine|stepFile/);
  assert.doesNotMatch(source("design/thread-tools.css"), /\.ald-steps?\b|\.ald-s[mlbfdot]\b/);
  // A shell `exec` with inner fields it never has stays a command too.
  assert.deepEqual(stepsIn(B.read([start(1), act(2, "Ran ls", { tool_id: "bash", inner_calls: [{ id: "a", toolId: "read", label: "Read" }] }), end(3)])).map((i) => i.key), ["b2"]);
  assert.equal(C.readInnerCalls(Array.from({ length: 50 }, (_, i) => ({ id: `s${i}`, toolId: "read", label: "Read" }))).length, C.STEPS_MOST);
});

test("stepDetailOf: a call's opened line reads its own input, output or error from the script's detail", () => {
  const detail = {
    tool: "codemode",
    input: { code: "await tools.read({ path: 'a.ts' })" },
    output: "Script completed\nOutput:\n{...whole script...}",
    closed_by_node: false,
    code_mode_calls: [
      { id: "a", tool_id: "read", label: "Read a.ts", ok: true, input: { path: "a.ts" }, output: "export const a = 1;" },
      { id: "b", tool_id: "bash", label: "Ran the tests", ok: false, input: { command: "npm test" }, error: "exit 1: 2 failed" },
    ],
  };
  assert.deepEqual(B.stepDetailOf(detail, { codeModeStepId: "a", toolId: "read" }), { tool: "read", input: { path: "a.ts" }, output: "export const a = 1;", closed_by_node: false });
  assert.deepEqual(B.stepDetailOf(detail, { codeModeStepId: "b", toolId: "bash" }), { tool: "bash", input: { command: "npm test" }, output: "exit 1: 2 failed", closed_by_node: false });
  // A call the detail no longer holds, or one that kept nothing it was given (OpenCode): its file, never the script.
  assert.deepEqual(B.stepDetailOf(detail, { codeModeStepId: "z", stepPath: "src/x.ts", toolId: "read" }), { tool: "read", input: { path: "src/x.ts" }, output: null, closed_by_node: false });
  assert.equal(B.stepDetailOf(undefined, { codeModeStepId: "a" }), undefined);
  assert.equal(B.stepDetailOf(null, { codeModeStepId: "a" }), null);
  assert.equal(B.stepDetailOf(detail, {}), detail, "a line that is no script's call reads its own detail");
  // Opened, the failed call shows its reason as any failed action does.
  assert.equal(B.failReason(B.stepDetailOf(detail, { codeModeStepId: "b" })), "exit 1: 2 failed");
});

test("WorkLine projects the script's detail to its call, and opens a call's file by its step's path", () => {
  const T = source("thread/Thread.tsx");
  const line = T.slice(T.indexOf("function WorkLine("), T.indexOf("function Work("));
  assert.match(line, /const detail = createMemo\(\(\) => \(props\.item\.codeModeStepId \? stepDetailOf\(read\(\), props\.item\) : read\(\)\)\);/);
  assert.match(line, /const projected = props\.item\.codeModeStepId \? stepDetailOf\(d, props\.item\) : d;/);
  assert.match(line, /fileTargetOfInput\(projected\?\.input, p\) \?\? \(props\.item\.stepPath \? \{ path: props\.item\.stepPath \} : null\)/);
  assert.match(line, /<ActionBody item=\{props\.item\} detail=\{detail\(\)\}/);
});

test("Made: chips under each call that made them; a transcript from before steps said them hands the script's by kind", () => {
  const two = [
    { id: "a", toolId: "items_list", label: "Listed tasks", ok: true },
    { id: "b", toolId: "item_file", label: "Filed a task", ok: true },
    { id: "c", toolId: "page_create", label: "Wrote a page", ok: true },
  ];
  const items = stepsIn(B.read([start(1), traced(2, two, { created_entities: [ITM, PAG] }), end(3)]));
  assert.deepEqual(items.map((i) => i.createdEntities ?? null), [null, [ITM], [PAG]]);
  // Two filings, two items: in order. Two filings, one item: whose it is is unknown, so neither shows it.
  const ITM2 = "itm_01MAD0H0DAMHKQH8B5XTDCB5TW";
  const files = [{ id: "a", toolId: "item_file", label: "Filed", ok: true }, { id: "b", toolId: "item_file", label: "Filed", ok: true }];
  assert.deepEqual(stepsIn(B.read([start(1), traced(2, files, { created_entities: [ITM, ITM2] }), end(3)])).map((i) => i.createdEntities), [[ITM], [ITM2]]);
  assert.deepEqual(stepsIn(B.read([start(1), traced(2, files, { created_entities: [ITM] }), end(3)])).map((i) => i.createdEntities ?? null), [null, null]);
  // A failed filing makes nothing.
  const fail = [{ id: "a", toolId: "item_file", label: "Filed", ok: false }, { id: "b", toolId: "item_file", label: "Filed", ok: true }];
  assert.deepEqual(stepsIn(B.read([start(1), traced(2, fail, { created_entities: [ITM] }), end(3)])).map((i) => i.createdEntities ?? null), [null, [ITM]]);
  // Steps that say their own: the script's list is never handed out again.
  const own = [{ id: "a", toolId: "item_file", label: "Filed", ok: true, createdEntities: [ITM2] }, { id: "b", toolId: "page_create", label: "Wrote", ok: true }];
  assert.deepEqual(stepsIn(B.read([start(1), traced(2, own, { created_entities: [ITM, PAG] }), end(3)])).map((i) => i.createdEntities ?? null), [[ITM2], null]);
  // Drawn per line, read from the call's own detail where none was said.
  const T = source("thread/Thread.tsx");
  const made = T.slice(T.indexOf("function Made("), T.indexOf("/** How far a subagent has got"));
  assert.match(made, /\|\$\{props\.item\.codeModeStepId \?\? ""\}`\);/);
  assert.match(made, /const detail = stepId \? stepDetailOf\(whole, \{ codeModeStepId: stepId, stepPath: props\.item\.stepPath, toolId: props\.item\.toolId \}\) : whole;\s*setIds\(createdIds\(made, str\(detail\?\.output\), detail\?\.input\)\);/);
  assert.match(made, /\.filter\(\(f\) => f\.id !== props\.thread\)/);
});

test("cards and files stay once each: a script's calls of requests, suggestions and deliverables", () => {
  const T0 = 1_800_000_000_000;
  const turns = B.read([
    { seq: 1, at: T0, block: 0, turn: { mark: "started", harness: "pi", model: "m" } },
    {
      seq: 2,
      at: T0 + 1000,
      block: 2,
      entry: {
        kind: "action",
        label: "Ran a script",
        state: "done",
        tool_id: "codemode",
        inner_calls: [
          { id: "a", toolId: "integration_request_access", label: "Asked for Sentry", ok: true },
          { id: "b", toolId: "deliverable_register", label: "Registered a deliverable", ok: true, startedAt: T0 + 1100, durationMs: 50 },
          { id: "c", toolId: "integration_suggest", label: "Suggested integrations", ok: true },
        ],
      },
    },
    { seq: 3, at: T0 + 1200, block: 3, entry: { kind: "integration_suggest", integrations: ["sentry"], reason: "logs" } },
    { seq: 4, at: T0 + 9000, block: 0, turn: { mark: "ended", outcome: "completed" } },
  ]);
  const blocks = ag(turns).blocks;
  assert.deepEqual(blocks.map((b) => b.kind), ["work", "integration_request", "integration_suggest"]);
  assert.equal(blocks[0].items.length, 3);
  // The deliverable writing call is a line of its own: the file's card stands in this turn.
  assert.equal(P.writesDeliverable(blocks[0].items[1]), true);
  const placed = P.placeDeliverables(turns, [{ id: "dlv_1", name: "Spec", rev: 1, revision_count: 1, created_at: T0 + 1150, updated_at: T0 + 1150 }], { hasEarlier: false });
  assert.equal([...placed.at.values()].flat().length, 1);
});

// ---- r3 Step 4 (Review 2 #49780) ----------------------------------------------------------------------------------

test("P2-1: a call opened while its script runs reads again when the script closes, and then shows its own output", () => {
  const call = { id: "a", toolId: "read", label: "Read a.ts", ok: true };
  const turns = (closed) =>
    B.read([start(1), traced(2, [call], {}, "running", 2), ...(closed ? [traced(3, [call], {}, "done", 2)] : [])]);
  const live = stepsIn(turns(false))[0];
  const done = stepsIn(turns(true))[0];
  // The call settled before its script did: its state holds, only the piece it reads its detail by moves on.
  assert.deepEqual([live.state, live.seq], ["done", 2]);
  assert.deepEqual([done.state, done.seq], ["done", 3]);
  // The script's detail while it runs keeps none of its calls; once closed, the call's own.
  assert.deepEqual(B.stepDetailOf({ tool: "codemode", input: { code: "x" }, output: "" }, done), { tool: "read", output: null });
  const closed = { tool: "codemode", output: "Script completed\nOutput:\nok", code_mode_calls: [{ id: "a", tool_id: "read", label: "Read a.ts", ok: true, input: { path: "a.ts" }, output: "export {}" }] };
  assert.deepEqual(B.stepDetailOf(closed, done), { tool: "read", input: { path: "a.ts" }, output: "export {}" });
  // So a call's line reads its detail again on its script's piece, not on its state alone.
  const T = source("thread/Thread.tsx");
  const use = T.slice(T.indexOf("function useDetail("), T.indexOf("/** A field of what an action was given"));
  assert.match(use, /const readOn = createMemo\(\(\) => \{\s*const it = item\(\);\s*return `\$\{it\.state \?\? ""\}\|\$\{stepReadOn\(it\)\}`;\s*\}\);/);
  assert.match(use, /createEffect\(\s*readOn,\s*\(state, was\) => \{\s*if \(was === undefined \|\| state === was\) return;\s*\/\/[^\n]*\n\s*if \(open\(\)\) load\(true\);/);
});

test("P2-2: a call its script never said the end of shows the script's own error (a timeout, a throw)", () => {
  const detail = {
    tool: "codemode",
    output: "Script failed\nWall time 30.0 seconds\nOutput:\nError: timed out after 30s",
    code_mode_calls: [
      { id: "a", tool_id: "read", label: "Read a.ts", ok: true, output: "x" },
      { id: "b", tool_id: "bash", label: "Ran the tests", ok: false, error: C.CODE_MODE_UNSETTLED },
      { id: "c", tool_id: "bash", label: "Ran lint", ok: false },
      { id: "d", tool_id: "bash", label: "Ran build", ok: false, error: "exit 2: build failed" },
    ],
  };
  const scriptState = "failed";
  assert.equal(B.stepDetailOf(detail, { codeModeStepId: "b", scriptState }).output, "Error: timed out after 30s");
  assert.equal(B.stepDetailOf(detail, { codeModeStepId: "c", scriptState }).output, "Error: timed out after 30s", "no word of its own");
  assert.equal(B.stepDetailOf(detail, { codeModeStepId: "d", scriptState }).output, "exit 2: build failed", "its own reason stands");
  assert.equal(B.stepDetailOf({ ...detail, output: "" }, { codeModeStepId: "b", scriptState }).output, "Stopped before it returned", "no script error: plain words, never the node's marker");
  assert.equal(B.failReason(B.stepDetailOf(detail, { codeModeStepId: "b", scriptState })), "Error: timed out after 30s");
  assert.equal(C.unsettledError(" Its script ended before this step said how it went. "), true);
  assert.equal(C.unsettledError("exit 1"), false);
  // A timeout mid-call: its last call failed, so it says it there (no second line).
  const timeout = stepsIn(B.read([start(1), traced(2, [{ id: "a", toolId: "read", label: "Read a.ts", ok: true }, { id: "b", toolId: "bash", label: "Ran the tests", ok: false }], {}, "failed"), end(3)]));
  assert.deepEqual(timeout.map((i) => i.key), ["b2~s~a", "b2~s~b"]);
});

test("P2-2: a call that failed and was caught, then later calls and a throw: the script's failure still has its own line", () => {
  const calls = [
    { id: "a", toolId: "item_file", label: "Filed a task", ok: false },
    { id: "b", toolId: "read", label: "Read a.ts", ok: true },
  ];
  const items = stepsIn(B.read([start(1), traced(2, calls, {}, "failed"), end(3)]));
  assert.deepEqual(items.map((i) => [i.key, i.state]), [["b2~s~a", "failed"], ["b2~s~b", "done"], ["b2~err", "failed"]]);
  assert.equal(items[2].toolId, "codemode");
  assert.equal(items[2].seq, 2);
  // A script that ended well after a call it caught failing: no such line.
  assert.deepEqual(stepsIn(B.read([start(1), traced(2, calls, {}, "done"), end(3)])).map((i) => i.key), ["b2~s~a", "b2~s~b"]);
});

// ---- follow-up polish (itm_01MAF2HH8FHSPW30ABPJ9WQ3HG) --------------------------------------------------------------

const reads = (n) => Array.from({ length: n }, (_, i) => ({ id: `s${i}`, toolId: "read", label: `Read f${i}.ts`, category: "read", ok: true }));
const SHOT = "/Users/me/Library/Application Support/pill/uploads/tool-0a-image.png";
const SHOT2 = "/Users/me/Library/Application Support/pill/uploads/tool-0b-image.jpg";

test("a script past 32 steps counts the rest on one line, live and settled, and its run counts them too", () => {
  const live = B.read([start(1), traced(2, reads(32), { inner_past: 8 }, "running")]);
  const more = stepsIn(live).at(-1);
  assert.deepEqual({ ...more }, { kind: "action", text: "+8 more steps", state: "running", key: "b2~more", at: 2, end: 2, category: "other", more: 8 });
  // The newest steps are among them: the line is the live end, and grows in place.
  assert.deepEqual(B.liveEnd(ag(live)), { block: "w2", item: "b2~more" });
  assert.equal(L.shownLabel(more), "+8 more steps", "its words are drawn as they are");
  const done = B.read([start(1), traced(2, reads(32), { inner_past: 9 }), end(3)]);
  assert.equal(stepsIn(done).length, 33);
  assert.deepEqual([stepsIn(done).at(-1).text, stepsIn(done).at(-1).state], ["+9 more steps", "done"]);
  assert.equal(B.summary(ag(done).blocks[0].items).line, "Read 32 files, and 9 more");
  assert.equal(B.moreStepsWords(1), "+1 more step");
  // None past, or a word that is no count: no such line.
  for (const inner_past of [undefined, 0, -3, 1.5, "8", null]) assert.equal(stepsIn(B.read([start(1), traced(2, reads(32), { inner_past }), end(3)])).length, 32, String(inner_past));
});

test("a script's writes and renders past 32 steps still move what the thread reads again, as each returns (#105025)", () => {
  const sum = (settled, pieces) => stepsIn(B.read(pieces)).reduce((n, it) => n + settled(it), 0);
  const at = (settled, tools, inner_past, state = "running") => sum(settled, [start(1), traced(2, reads(32), { inner_tools: ["read", ...tools], inner_past }, state)]);
  for (const [settled, tool] of [[P.settledWrites, "deliverable_register"], [P.settledWrites, "deliverable_promote"], [M.settledRenders, "deliverable_promote"], [M.settledRenders, "media_render_start"], [M.settledRenders, "media_render_update"]]) {
    const say = `${settled.name} ${tool}`;
    // Step 33 on its way: nothing settled. Each later step says the one before it returned, the script's end the last.
    assert.deepEqual([1, 2, 3].map((n) => at(settled, [tool], n)), [0, 1, 2], say);
    for (const state of ["done", "failed"]) assert.ok(at(settled, [tool], 3, state) > at(settled, [tool], 3), `${say}: ${state}`);
    // A script that never called one, or whose tools were not said: nothing to read again.
    for (const state of ["running", "done"]) assert.equal(at(settled, [], 9, state), 0, `${say}: reads only`);
    assert.equal(sum(settled, [start(1), traced(2, reads(32), { inner_past: 9 }, "running")]), 0, say);
  }
  // Counted on top of those its trace holds.
  const calls = [...reads(31), { id: "p", toolId: "deliverable_promote", label: "Promoted a deliverable", ok: true }];
  const both = [start(1), traced(2, calls, { inner_tools: ["read", "deliverable_promote"], inner_past: 3 }, "running")];
  assert.deepEqual([sum(P.settledWrites, both), sum(M.settledRenders, both)], [3, 3]);
  // The line draws as it did: no tool of its own, so nothing places a card by it.
  const more = stepsIn(B.read(both)).at(-1);
  assert.deepEqual([more.key, more.toolId, more.innerTools, P.writesDeliverable(more)], ["b2~more", undefined, undefined, false]);
});

test("a script past 32 steps that failed still says so, whatever its last kept call came to", () => {
  const calls = [...reads(31), { id: "z", toolId: "bash", label: "Ran lint", ok: false }];
  const items = stepsIn(B.read([start(1), traced(2, calls, { inner_past: 3 }, "failed"), end(3)]));
  assert.deepEqual(items.slice(-3).map((i) => [i.key, i.state]), [["b2~s~z", "failed"], ["b2~more", "done"], ["b2~err", "failed"]]);
});

test("a picture a call returned is that call's; one the script showed itself has a line of its own", () => {
  const calls = [{ id: "a", toolId: "screenshot", label: "Took a screenshot", category: "browser", ok: true, images: [SHOT] }, ...reads(1)];
  const items = stepsIn(B.read([start(1), traced(2, calls, { images: [SHOT2] }), end(3)]));
  assert.deepEqual(items.map((i) => [i.key, i.text, i.images ?? null]), [
    ["b2~s~a", "Took a screenshot", [SHOT]],
    ["b2~s~s0", "Read f0.ts", null],
    ["b2~pics", "Showed a picture", [SHOT2]],
  ]);
  assert.equal(items[2].toolId, "codemode", "opened, it shows the script");
  assert.equal(B.summary(items).line, "Used the browser, read a file", "the pictures' line is no action to count");
  assert.equal(stepsIn(B.read([start(1), traced(2, calls, { images: [SHOT, SHOT2] }), end(3)])).at(-1).text, "Showed 2 pictures");
  // Its last call failed, and it showed a picture: the failure is still said once.
  const failed = stepsIn(B.read([start(1), traced(2, [{ id: "a", toolId: "bash", label: "Ran lint", ok: false }], { images: [SHOT] }, "failed"), end(3)]));
  assert.deepEqual(failed.map((i) => i.key), ["b2~s~a", "b2~pics"]);
  // A script that only showed a picture, or whose calls are all plumbing.
  assert.deepEqual(stepsIn(B.read([start(1), script(2, { images: [SHOT] }), end(3)])).map((i) => [i.key, i.images]), [["b2", [SHOT]]]);
  const plumbing = stepsIn(B.read([start(1), traced(2, [{ id: "a", toolId: "tool_search", label: "Looked up tools", visibility: "internal", ok: true }], { images: [SHOT] }), end(3)]));
  assert.equal(B.summary(plumbing).line, "Showed a picture");
  // Said again without them: gone.
  assert.equal("images" in stepsIn(B.read([start(1), script(2, { images: [SHOT] }, "running", 2), script(3, {}, "done", 2), end(4)]))[0], false);
});

test("readImages takes only a raster picture at an absolute path, each once; its source reads back as written", async () => {
  const ref = await load("md/imageRef");
  assert.deepEqual(C.readImages([SHOT, SHOT, "C:\\pill\\a.webp", "shot.png", "//host/a.png", "/\\host/a.png", "https://x.test/a.png", "file:///a.png", "/a.svg", "/etc/passwd", "", 4, null]), [SHOT, "C:\\pill\\a.webp"]);
  assert.equal(C.readImages("x").length, 0);
  assert.equal(C.readImages(Array.from({ length: 40 }, (_, i) => `/u/${i}.png`)).length, C.IMAGES_MOST);
  for (const path of [SHOT, "/data/100%25 done/a b#1?.png", "/data/\u0635\u0648\u0631/a.png", "C:/pill data/a.png", "C:\\pill data\\a.png", "d:\\Users\\Ana\\AppData\\100% done\\tool-0a-image.png"]) {
    const got = ref.imageRef(C.pictureSrc(path));
    // A Windows path is said with forward slashes: the same file to the machine that reads it.
    const same = /^[a-z]:/i.test(path) ? path.replaceAll("\\", "/") : path;
    assert.deepEqual([got?.kind, got?.path, got?.picture], ["file", same, true], path);
  }
  // One that climbs out of a folder it names is never taken, with either slash; dots in a name are only a name.
  assert.deepEqual(C.readImages(["/u/../etc/a.png", "/../a.png", "C:\\u\\..\\a.png", "C:/u/..\\a.png", "/u/a..b/..c.png"]), ["/u/a..b/..c.png"]);
});

test("pictures are drawn under their line, keyed by file and called by the line's words; counted steps open nothing", () => {
  const T = source("thread/Thread.tsx");
  const pics = T.slice(T.indexOf("function LinePictures("), T.indexOf("/** A script's steps past those"));
  assert.match(pics, /<For each=\{props\.item\.images\} keyed=\{\(path\) => path\}>/);
  assert.match(pics, /<LocalImage thread=\{props\.thread\} src=\{pictureSrc\(path\(\)\)\} alt=\{called\(at\(\)\)\} title=\{called\(at\(\)\)\}/);
  assert.match(pics, /pictureName\(saidLabel\(props\.item\), at, props\.item\.images\?\.length \?\? 0\)/);
  // Several are a group with a name; a bare span would keep its name to itself.
  assert.match(pics, /<span class="al-pics".* role=\{n\(\) > 1 \? "group" : undefined\} aria-label=\{picturesName\(saidLabel\(props\.item\), n\(\)\)\}>/);
  // Its class is its own: `.alp` is the assistant's list panel, whose padding and ground it would take.
  assert.match(pics, /class="al-pics"/);
  assert.doesNotMatch(source("design/assistant.css"), /\.al-pics\b/);
  // Under what its line opens, so a press shows the detail right there and never past a picture.
  const line = T.slice(T.indexOf("function WorkLine("), T.indexOf("function Work("));
  assert.ok(line.indexOf("<ActionBody ") > 0 && line.indexOf("<LinePictures ") > line.indexOf("<ActionBody "), "its pictures come after its detail");
  // Flat in every state (a picture, one being read, one that cannot be shown), and the pointer's step is told from the page.
  const css = source("design/thread-tools.css");
  assert.match(css, /\.al-pics :is\(\.limg-b,\.limg-w,\.limg-err\)\{border:0;/);
  assert.doesNotMatch(css, /\.al-pics[^{}]*:hover\{[^}]*(?:background|--mat):var\(--u-control\)/, "Light's control step is the page itself");
  const more = T.slice(T.indexOf("function MoreSteps("), T.indexOf("/** How far a subagent has got"));
  assert.doesNotMatch(more, /<button|onClick/);
  assert.match(T, /<Show when=\{!x\(\)\.more\} fallback=\{<MoreSteps item=\{x\(\)\} \/>\}>/);
});

test("N1, N2: a call's own words come before its script's, and a script that ended well is never a failure's reason", () => {
  const detail = {
    output: "Script completed\nOutput:\nall good",
    code_mode_calls: [
      { id: "a", tool_id: "bash", label: "Ran lint", ok: false, error: C.CODE_MODE_UNSETTLED },
      { id: "b", tool_id: "bash", label: "Ran lint", ok: false, output: "2 problems" },
      { id: "c", tool_id: "bash", label: "Ran lint", ok: false },
    ],
  };
  // A call the script never waited for.
  assert.equal(B.stepDetailOf(detail, { codeModeStepId: "a" }).output, "Stopped before it returned");
  assert.equal(B.stepDetailOf(detail, { codeModeStepId: "c" }).output, null);
  for (const scriptState of [undefined, "failed"]) assert.equal(B.stepDetailOf(detail, { codeModeStepId: "b", scriptState }).output, "2 problems");
  const [failed] = stepsIn(B.read([start(1), traced(2, [{ id: "a", toolId: "bash", label: "Ran lint", ok: false }], {}, "failed"), end(3)]));
  assert.equal(failed.scriptState, "failed");
});

test("N3, M3: a call's detail is read again once its script closes, never for each piece the script streams", () => {
  const call = { id: "a", toolId: "item_file", label: "Filed a task", ok: true };
  const at = (...pieces) => stepsIn(B.read([start(1), ...pieces]))[0];
  const first = at(traced(2, [call], {}, "running", 2));
  const later = at(traced(2, [call], {}, "running", 2), traced(3, [call], {}, "running", 2));
  const closed = at(traced(2, [call], {}, "running", 2), traced(4, [call], {}, "done", 2));
  assert.deepEqual([first.seq, later.seq, closed.seq], [2, 3, 4]);
  assert.deepEqual([first, later, closed].map(B.stepReadOn), ["", "", "4"]);
  assert.equal(B.stepReadOn({ seq: 4 }), "", "any other action goes by its state alone");
  const T = source("thread/Thread.tsx");
  const made = T.slice(T.indexOf("function Made("), T.indexOf("/** How far a subagent has got"));
  assert.match(made, /\$\{props\.item\.codeModeStepId \? stepReadOn\(props\.item\) : \(props\.item\.seq \?\? ""\)\}/);
});

// ---- Step 4 (Review 1 #54036, audit #54023) ------------------------------------------------------------------------

test("M1: a running script whose later step returned a picture still counts its steps live, after the pictures", () => {
  const live = B.read([start(1), traced(2, reads(32), { inner_past: 4, images: [SHOT] }, "running")]);
  assert.deepEqual(stepsIn(live).slice(-2).map((i) => [i.key, i.state]), [["b2~pics", "done"], ["b2~more", "running"]]);
  assert.deepEqual(B.liveEnd(ag(live)), { block: "w2", item: "b2~more" });
  // Settled, and failed: the same order, the failure last.
  const failed = stepsIn(B.read([start(1), traced(2, reads(32), { inner_past: 4, images: [SHOT] }, "failed"), end(3)]));
  assert.deepEqual(failed.slice(-3).map((i) => i.key), ["b2~pics", "b2~more", "b2~err"]);
});

test("M2: the pictures' line, opened while its script runs, reads its detail again once the script closes", () => {
  const pics = (...pieces) => stepsIn(B.read([start(1), ...pieces])).find((i) => i.key === "b2~pics");
  const shown = { inner_past: 1, images: [SHOT] };
  const first = pics(traced(2, reads(32), shown, "running", 2));
  const later = pics(traced(2, reads(32), shown, "running", 2), traced(3, reads(32), shown, "running", 2));
  const closed = pics(traced(2, reads(32), shown, "running", 2), traced(4, reads(32), shown, "done", 2));
  // Its own state never moves, so the script's close is what tells it: never a piece that only streamed in.
  assert.deepEqual([first, later, closed].map((i) => i.state), ["done", "done", "done"]);
  assert.deepEqual([first, later, closed].map(B.stepReadOn), ["", "", "4"]);
  assert.equal(B.stepReadOn(pics(traced(2, reads(32), shown, "failed", 2))), "2");
});

test("M4: pictures side by side are told apart by their place; one alone is called by its line's words", () => {
  assert.equal(C.pictureName("Took a screenshot", 0, 1), "Took a screenshot");
  assert.deepEqual([0, 1].map((at) => C.pictureName("Showed 2 pictures", at, 2)), ["Picture 1 of 2", "Picture 2 of 2"]);
  // Together they are called by the line's words; one alone has them already, and is not said twice.
  assert.equal(C.picturesName("Showed 2 pictures", 2), "Showed 2 pictures");
  assert.equal(C.picturesName("Took a screenshot", 1), undefined);
});
