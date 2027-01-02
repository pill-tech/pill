// A thread pane kept mounted out of sight for coming back to (shell/keptPanes.ts, thread/parked.ts): which are kept, in
// what order, and what stops while one is out of sight; the workspace's short lists watched once for every pane
// (thread/sharedRows.ts); what a pane last read of the hub, kept by thread (thread/threadCache.ts); the first threads of a
// list warmed (hive/warmTop.ts); and a transcript read once for one list of its pieces (thread/blocks.ts `readKept`).

import { test, mock } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { resolve } from "node:path";
import ts from "typescript";
import { SYNC_FRAMES, load, loadMany } from "./ts.mjs";

const J = JSON.stringify;
// Node resolves solid-js to its server build, which runs no effects: these tests need the browser's.
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const solid = await import(SOLID);
const { createRoot, createSignal, createMemo, flush } = solid;
const source = (rel) => readFileSync(resolve(import.meta.dirname, "../src", rel), "utf8");

const K = await load("shell/keptPanes");

/** The pool after each of `moves` (a thread's id, or null for another screen). */
const after = (moves, cap = 3, beside = null) => moves.reduce((was, id) => K.keepPanes(was, id, cap, beside), K.NO_PANES);

// ── The pool ────────────────────────────────────────────────────────────────────────────────────────────────────────

test("the pool is bounded, and lets go of the pane shown longest ago", () => {
  assert.equal(K.KEEP_ALIVE_DESKTOP, 6);
  assert.equal(K.KEEP_ALIVE_PHONE, 3);
  assert.deepEqual(after(["a", "b", "c"]).order, ["c", "b", "a"]);
  assert.deepEqual(after(["a", "b", "c", "d"]).order, ["d", "c", "b"], "a, the first shown, goes");
  assert.deepEqual(after(["a", "b", "c", "a", "d"]).order, ["d", "c", "a"], "a was gone back to: b goes instead");
  assert.equal(after(Array.from({ length: 40 }, (_, i) => `t${i}`), K.KEEP_ALIVE_DESKTOP).order.length, 6);
  assert.deepEqual(after(["a", "b", "c"], 0).order, ["c"], "never less than the one on screen");
});

test("a kept pane never moves in the page as another takes the screen, and a new one goes in before it", () => {
  const three = after(["a", "b", "c"]);
  const back = K.keepPanes(three, "a", 3);
  assert.equal(back.order.join(), "c,b,a", "going back moves no pane");
  assert.deepEqual(back.recent, ["a", "c", "b"], "only how lately each was shown changes");
  // What stays keeps its order whatever goes.
  assert.deepEqual(K.keepPanes(back, "d", 3).order, ["d", "c", "a"]);
});

test("a screen that is no thread's parks every pane and lets go of none", () => {
  const was = after(["a", "b"]);
  assert.equal(K.keepPanes(was, null, 3), was, "the very same pool: nothing is drawn again");
  assert.deepEqual(K.keepPanes(K.keepPanes(was, null, 3), "a", 3).order, ["b", "a"]);
});

test("a thread opened in the second pane is let go of here in the same step, and never kept while it is there", () => {
  const was = after(["a", "b", "c"]);
  assert.deepEqual(K.keepPanes(was, "c", 3, "a").order, ["c", "b"]);
  // The route moved onto the second pane's thread: it is the first pane's now, and the one it took the place of steps across.
  assert.deepEqual(K.keepPanes(K.keepPanes(was, "c", 3, "a"), "a", 3, "c").order, ["a", "b"]);
  assert.deepEqual(K.keepPanes(was, "c", 3, "c").order, ["c", "b", "a"], "the one on screen is never let go of for it");
});

test("a smaller pool (a window turned to a phone's) lets go at once; another hub keeps the one on screen alone", () => {
  const was = after(["a", "b", "c", "d", "e", "f"], 6);
  assert.deepEqual(K.keepPanes(was, "f", 3).order, ["f", "e", "d"]);
  assert.deepEqual(K.dropParked(was, "f"), { order: ["f"], recent: ["f"] });
  assert.deepEqual(K.dropParked(was, null), { order: [], recent: [] });
  const one = after(["a"]);
  assert.equal(K.dropParked(one, "a"), one);
});

// ── Out of sight ────────────────────────────────────────────────────────────────────────────────────────────────────

const P = await load("thread/parked", { "solid-js": `import { createContext, createEffect, useContext } from ${J(SOLID)};` });

test("what takes hold of the page starts as the pane is shown, stops as it goes out of sight, and never twice", () => {
  const log = [];
  const [away, setAway] = createSignal(false);
  const [active, setActive] = createSignal("a");
  const dispose = createRoot((d) => {
    // As a pane has it: a memo, so another thread taking the screen from a third starts nothing here.
    const parked = createMemo(() => away() || active() !== "a");
    P.whileShown(parked, () => (log.push("start"), () => log.push("stop")));
    P.onPark(parked, () => log.push("park"));
    P.onUnpark(parked, () => void log.push("back"));
    return d;
  });
  flush();
  assert.deepEqual(log.splice(0), ["start"], "made on screen: neither told gone nor told back");
  (setActive("b"), flush());
  assert.deepEqual(log.splice(0).sort(), ["park", "stop"]);
  (setActive("c"), flush());
  assert.deepEqual(log.splice(0), [], "still out of sight: nothing again");
  (setActive("a"), flush());
  assert.deepEqual(log.splice(0).sort(), ["back", "start"]);
  dispose();
  flush();
  assert.deepEqual(log, ["stop"], "gone with the pane");
});

test("a part drawn in no kept pane is never parked", () => {
  createRoot((d) => {
    assert.equal(P.useParked()(), false);
    d();
  });
});

test("everything of a pane that hears the whole page lets go of it out of sight", () => {
  for (const [file, starts] of [
    ["thread/Thread.tsx", 4],
    ["thread/Composer.tsx", 5],
    ["thread/ThreadLayout.tsx", 1],
    ["thread/RichEditor.tsx", 1],
    ["thread/LeaseWait.tsx", 1],
    ["thread/search/useThreadSearch.ts", 1],
    ["settings/integrations/SetupSheet.tsx", 1],
  ]) {
    const n = source(file).match(/\bwhileShown\(/g)?.length ?? 0;
    assert.ok(n >= starts, `${file}: ${n} of ${starts}`);
  }
  const thread = source("thread/Thread.tsx");
  const pane = thread.slice(thread.indexOf("function Pane("));
  // Every listener the pane itself puts on the page is inside a `whileShown`.
  for (const m of pane.matchAll(/^( *)(document|globalThis|window)\.addEventListener\(/gm)) assert.ok(m[1].length >= 4, `at the pane's own level: ${m[0].trim()}`);
  const composer = source("thread/Composer.tsx");
  assert.match(composer, /whileShown\(parked, \(\) => takeStrayPastes\(taker\)\);/);
  assert.match(composer, /whileShown\(parked, \(\) => registerComposer\(held\)\);/);
  assert.match(composer, /if \(autoFocused \|\| untrack\(parked\)\) return;/);
});

test("the focus a pane out of sight still holds for a moment is no one's: the thread opened in its place may take it", async () => {
  const { pageFocus } = await load("thread/parked");
  const was = globalThis.document;
  const at = (parked) => ({ closest: (sel) => (sel === "[data-parked]" && parked ? {} : null) });
  try {
    for (const [active, free] of [[null, true], [at(true), true], [at(false), false]]) {
      globalThis.document = { activeElement: active };
      assert.equal(pageFocus(), free ? null : active);
    }
  } finally {
    globalThis.document = was;
  }
  const composer = source("thread/Composer.tsx");
  assert.match(composer, /focusGivenBack\(pageFocus\(\)\)/);
  assert.match(composer, /mayTakeFocus\(pageFocus\(\)\)/);
});

test("a pane out of sight keeps its classes, is inert and hidden, and is never drawn", () => {
  const thread = source("thread/Thread.tsx");
  assert.match(thread, /class="th pane"\s*data-parked=\{parked\(\) \? "" : undefined\}\s*aria-hidden=\{parked\(\) \? "true" : undefined\}\s*inert=\{parked\(\) \? true : undefined\}/);
  const css = source("thread/thread-lineage.css");
  assert.match(css, /^\[data-parked\]:not\(\[data-parked="ready"\]\)\{display:none !important\}$/m, "where the browser cannot skip what is in it");
  assert.match(css, /@supports \(content-visibility:hidden\)\{\s*\.app>\.th\[data-parked\]\{display:flex !important;content-visibility:hidden;position:absolute !important;inset:0 !important;pointer-events:none !important;z-index:-1 !important;/, "under the screen on show, whose own gestures it would else take the moves of (kept-pane-touch-browser.test.mjs)");
  assert.match(source("App.tsx"), /<ThreadPane id=\{shownThread\(\)\} \/>/);
  // The frame's own look at its panes hears a kept one put back: no part of the frame comes or goes then.
  assert.match(source("shell/viewport.ts"), /attributeFilter: \["class", "data-screen"\]/);
});

// ── Shared watches ──────────────────────────────────────────────────────────────────────────────────────────────────

async function sharedOn() {
  const watches = [];
  const engine = { is: {} };
  globalThis.__shared = { watches, engine, made: solid, status: { caughtUp: true } };
  const [S, H] = await loadMany(["thread/sharedRows", "shell/hubSwitch"], {
    "solid-js": `import { createRoot, onCleanup, runWithOwner } from ${J(SOLID)};`,
    "../sync": `import { onCleanup as gone } from ${J(SOLID)};
      const engine = () => globalThis.__shared.engine.is;
      const status = () => globalThis.__shared.status;
      const useRowsIn = (kind, spec) => {
        const w = { kind, spec: spec(), live: true };
        globalThis.__shared.watches.push(w);
        gone(() => (w.live = false));
        return { rows: () => [], loaded: () => true };
      };`,
  });
  return { S, H, watches, engine };
}

test("the workspace's short lists are watched once however many panes read them, and outlive a move between screens", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const { S, watches } = await sharedOn();
    const panes = [];
    const read = [];
    for (let i = 0; i < 6; i++) createRoot((d) => (panes.push(d), read.push(S.useSharedRows("role"), S.useSharedRows("account"))));
    assert.deepEqual(watches.map((w) => w.kind), ["role", "account"], "one watch a list");
    assert.deepEqual(watches[0].spec, { kind: "role", order: [{ field: "name" }] });
    assert.equal(read[0], read[2], "one data for every pane");
    assert.deepEqual(S.sharedRowsHeld(), { role: 6, account: 6 });
    for (const d of panes) d();
    mock.timers.tick(S.SHARED_GRACE_MS - 1);
    assert.ok(watches.every((w) => w.live), "kept a while after the last goes");
    let last;
    createRoot((d) => ((last = d), S.useSharedRows("role")));
    mock.timers.tick(S.SHARED_GRACE_MS);
    assert.deepEqual(watches.map((w) => w.live), [true, false], "the one read again stays, the other goes");
    last();
    mock.timers.tick(S.SHARED_GRACE_MS);
    assert.deepEqual(S.sharedRowsHeld(), {});
    assert.ok(watches.every((w) => !w.live));
  } finally {
    mock.timers.reset();
  }
});

test("another hub lets go of the watches nobody reads; another engine is never handed the last one's", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const { S, H, watches, engine } = await sharedOn();
    let one, two;
    createRoot((d) => ((one = d), S.useSharedRows("node")));
    createRoot((d) => ((two = d), S.useSharedRows("harness")));
    two();
    H.hubSwitched();
    assert.deepEqual(watches.map((w) => w.live), [true, false], "the one read stays, the one waiting to go goes now");
    engine.is = {};
    let three;
    createRoot((d) => ((three = d), S.useSharedRows("node")));
    assert.equal(watches.length, 3, "a watch of its own on the new engine");
    one();
    mock.timers.tick(S.SHARED_GRACE_MS);
    assert.deepEqual(watches.map((w) => w.live), [false, false, true], "the last engine's goes with its own reader");
    assert.deepEqual(S.sharedRowsHeld(), { node: 1 });
    three();
  } finally {
    mock.timers.reset();
  }
});

test("rows from a copy kept from before are whole at once, and loaded only when the hub has caught up", async () => {
  const { S } = await sharedOn();
  let gone;
  const read = createRoot((d) => ((gone = d), S.useSharedRows("account")));
  globalThis.__shared.status = { caughtUp: false };
  assert.deepEqual([read.whole(), read.loaded()], [true, false], "no network: a model picker shows them, a composer still waits");
  globalThis.__shared.status = null;
  assert.equal(read.loaded(), false);
  globalThis.__shared.status = { caughtUp: true };
  assert.deepEqual([read.whole(), read.loaded()], [true, true]);
  gone();
});

/** What `SHARED_SPECS` is set to, as thread/sharedRows.ts writes it, and the kinds it names. */
const SPECS = ts
  .createSourceFile("sharedRows.ts", source("thread/sharedRows.ts"), ts.ScriptTarget.Latest, true)
  .statements.filter(ts.isVariableStatement)
  .flatMap((s) => [...s.declarationList.declarations])
  .find((d) => d.name.text === "SHARED_SPECS").initializer.expression;
const SHARED = SPECS.properties.map((p) => p.name.text);
/** The hooks that watch rows of the kind given first, and those that watch the list whose spec is given first. */
const BY_KIND = /^useRows(?:Loaded|In|Answered|Of|Settled)?$/;
const BY_SPEC = /^use(?:List|Picks)(?:Loaded)?$/;

/**
 * The shared lists `code` watches on its own, each as `hook kind`. A kind or a spec is followed to where the file says it:
 * through a name, each `return` of a function, a memo, both sides of a choice, a part of an object, and `SHARED_SPECS`.
 * One that cannot be (a parameter's, another file's) is given as `hook ?`, since it may be any of them.
 */
function watchedAlone(code, name = "sample.tsx") {
  const names = (n) => (ts.isIdentifier(n) ? [n.text] : n.elements.flatMap((e) => (e.name ? names(e.name) : [])));
  /** What the nearest scope that declares `id` sets it to: null if only running it tells, undefined if none declares it. */
  const declared = (id) => {
    for (let at = id.parent; at; at = at.parent) {
      if (ts.isFunctionLike(at) && at.parameters.some((p) => names(p.name).includes(id.text))) return null;
      for (const s of at.statements ?? []) {
        if (ts.isFunctionDeclaration(s) && s.name?.text === id.text) return s;
        const from = ts.isImportDeclaration(s) ? s.importClause?.namedBindings : undefined;
        const imported = from && ts.isNamedImports(from) ? from.elements.find((e) => e.name.text === id.text) : undefined;
        if (imported) return imported;
        const set = ts.isVariableStatement(s) ? s.declarationList.declarations.find((d) => names(d.name).includes(id.text)) : undefined;
        if (set) return ts.isIdentifier(set.name) && s.declarationList.flags & ts.NodeFlags.Const ? set.initializer : null;
      }
    }
    return undefined;
  };
  /** What a name from another file is called there; its own text if nothing here declares it; null for one of this file's. */
  const outside = (id) => {
    const to = declared(id);
    if (to === undefined) return id.text;
    return to && ts.isImportSpecifier(to) ? (to.propertyName ?? to.name).text : null;
  };
  /** Every expression `n` may come to, null left out; what cannot be followed stays as it is. `seen`: those being followed. */
  const ends = (n, seen = []) => {
    if (seen.includes(n)) return [n];
    const on = [...seen, n];
    const go = (m) => ends(m, on);
    if (n.kind === ts.SyntaxKind.NullKeyword || (ts.isIdentifier(n) && n.text === "undefined")) return [];
    if (ts.isParenthesizedExpression(n) || ts.isAsExpression(n) || ts.isSatisfiesExpression(n) || ts.isNonNullExpression(n)) return go(n.expression);
    if (ts.isConditionalExpression(n)) return [n.whenTrue, n.whenFalse].flatMap(go);
    if (ts.isBinaryExpression(n)) {
      const op = n.operatorToken.kind;
      if (op === ts.SyntaxKind.AmpersandAmpersandToken) return go(n.right);
      return op === ts.SyntaxKind.BarBarToken || op === ts.SyntaxKind.QuestionQuestionToken ? [n.left, n.right].flatMap(go) : [n];
    }
    if (ts.isIdentifier(n)) {
      if (outside(n) === "SHARED_SPECS") return [SPECS];
      const to = declared(n);
      return to ? go(to) : [n];
    }
    if (ts.isPropertyAccessExpression(n)) return go(n.expression).flatMap((o) => part(o, n.name.text, on));
    if (ts.isElementAccessExpression(n)) {
      const keys = go(n.argumentExpression);
      return keys.every(ts.isStringLiteralLike) ? go(n.expression).flatMap((o) => keys.flatMap((k) => part(o, k.text, on))) : [n];
    }
    if (ts.isCallExpression(n)) {
      if (ts.isIdentifier(n.expression) && outside(n.expression) === "createMemo") return go(n.arguments[0]);
      return go(n.expression).flatMap((f) => returned(f, on));
    }
    return [n];
  };
  /** What calling `f` may give: from its body, or from each `return` of its own. */
  const returned = (f, seen = []) => {
    if (!ts.isFunctionLike(f) || !f.body) return [f];
    if (!ts.isBlock(f.body)) return ends(f.body, seen);
    const out = [];
    const visit = (n) => {
      if (ts.isReturnStatement(n)) out.push(...(n.expression ? ends(n.expression, seen) : []));
      else if (!ts.isFunctionLike(n)) ts.forEachChild(n, visit);
    };
    visit(f.body);
    return out;
  };
  /** What `key` of the object `o` may be: as it is given there, else by what is spread into it. */
  const part = (o, key, seen = []) => {
    if (!ts.isObjectLiteralExpression(o)) return [o];
    const own = o.properties.find((p) => p.name?.text === key);
    if (own) return ts.isPropertyAssignment(own) ? ends(own.initializer, seen) : ts.isShorthandPropertyAssignment(own) ? ends(own.name, seen) : [own];
    return o.properties.filter(ts.isSpreadAssignment).flatMap((p) => ends(p.expression, seen)).flatMap((from) => part(from, key, seen));
  };
  const found = [];
  const visit = (n) => {
    ts.forEachChild(n, visit);
    if (!ts.isCallExpression(n) || !n.arguments.length) return;
    const to = n.expression;
    const hook = (ts.isIdentifier(to) ? outside(to) : ts.isPropertyAccessExpression(to) ? to.name.text : null) ?? "";
    const said = BY_KIND.test(hook)
      ? ends(n.arguments[0])
      : BY_SPEC.test(hook)
        ? ends(n.arguments[0]).flatMap((f) => returned(f)).flatMap((spec) => part(spec, "kind"))
        : [];
    for (const kind of new Set(said.map((k) => (ts.isStringLiteralLike(k) ? k.text : "?")))) if (kind === "?" || SHARED.includes(kind)) found.push(`${hook} ${kind}`);
  };
  visit(ts.createSourceFile(name, code, ts.ScriptTarget.Latest, true));
  return found;
}

test("the guard below finds a shared list watched alone, however its kind or spec is given", () => {
  assert.deepEqual(SHARED, ["role", "harness", "account", "compartment", "node"]);
  const finds = (code, ...found) => assert.deepEqual(watchedAlone(code), found, code);
  for (const kind of SHARED) {
    for (const hook of ["useRows", "useRowsLoaded", "useRowsIn", "useRowsAnswered"]) finds(`const rows = ${hook}("${kind}", () => ({ kind: "${kind}" }));`, `${hook} ${kind}`);
    for (const hook of ["useRowsOf", "useRowsSettled"]) finds(`const rows = ${hook}("${kind}", keys);`, `${hook} ${kind}`);
    for (const hook of ["useList", "useListLoaded", "usePicks", "usePicksLoaded"]) {
      finds(`const keys = ${hook}(() => ({ kind: "${kind}" }), ["name"]);`, `${hook} ${kind}`);
      finds(`const keys = ${hook}(() => SHARED_SPECS.${kind}, ["name"]);`, `${hook} ${kind}`);
    }
  }
  finds('const keys = useList(() =>\n  on() ? { order: [{ field: "name" }], kind: "node" } : null,\n);', "useList node");
  // A body with statements before its `return`, and more than one of them.
  finds('const keys = useList(() => { const on = open(); if (!on) return null; return { kind: "account" }; });', "useList account");
  finds('const keys = useList(function () { if (a()) { return { kind: "role" }; } return { kind: "node" }; });', "useList role", "useList node");
  // The spec by a name: a function's, a memo's, an object's, one it is spread into.
  finds('const spec = () => ({ kind: "account" });\nconst keys = useList(spec);', "useList account");
  finds('function spec() { const order = []; return { kind: "account", order }; }\nconst keys = useList(spec);', "useList account");
  finds('const spec = createMemo(() => (on() ? { kind: "harness" } : null));\nconst keys = useListLoaded(spec), again = useList(() => spec());', "useListLoaded harness", "useList harness");
  finds('const ACCOUNTS = { kind: "account" } satisfies ListSpec;\nconst keys = usePicks(() => on() && ACCOUNTS, ["name"]);', "usePicks account");
  finds('const keys = useList(() => ({ ...SHARED_SPECS.node, limit: 1 }));', "useList node");
  finds('const SPECS = { mine: { kind: "compartment" } };\nconst keys = useList(() => SPECS["mine"]);', "useList compartment");
  // The kind by a name, and the hooks and specs by another.
  finds('const kind = "role";\nconst rows = useRowsOf(kind, keys), list = useList(() => ({ kind }));', "useRowsOf role", "useList role");
  finds('const rows = useRowsSettled(on() ? "thread" : "node", keys);', "useRowsSettled node");
  finds('import { useList as listed } from "../sync";\nimport { SHARED_SPECS as S } from "./sharedRows";\nconst keys = listed(() => S.role);', "useList role");
  finds('import * as sync from "../sync";\nconst rows = sync.useRowsOf("account", keys);', "useRowsOf account");
  // One that only running it, or another file, can tell.
  finds("const useOf = (kind) => useRowsOf(kind, keys);", "useRowsOf ?");
  finds("const useOf = (kind: SharedKind) => useList(() => SHARED_SPECS[kind]);", "useList ?");
  finds('import { spec } from "./specs";\nconst keys = useList(spec);', "useList ?");
  finds('let spec = { kind: "thread" };\nspec = other();\nconst keys = useList(() => spec);', "useList ?");
  finds("const spec = () => spec();\nconst keys = useList(spec);", "useList ?");
  // Another list, a kind named beside one or within it, a name of another scope's, and the shared watch itself.
  finds('const a = useList(() => ({ kind: "thread" }));\nconst b = { kind: "account" };');
  finds('const a = useList(() => { const b = { kind: "account" }; const c = () => { return b; }; return { kind: "thread", where: { kind: "node" } }; });');
  finds('const spec = () => ({ kind: "account" });\nfunction one() { const spec = () => ({ kind: "thread" }); return useList(spec); }');
  finds('const a = useRowsOf("thread", keys), b = useRowsSettled("run", () => roles("role")), c = useRow("role", id);');
  finds('const a = useSharedRows("account").rows;\n// useRowsOf("account", keys)\nconst b = \'useRows("role")\';');
});

test("no pane, composer or picker, nor a part a pane draws, watches one of those lists on its own", () => {
  const own = ["thread/Thread.tsx", "thread/Composer.tsx", "thread/pickerData.ts", "thread/ExecBadge.tsx", "thread/VerificationCard.tsx", "thread/MoveTo.tsx"];
  for (const file of [...own, "settings/useTargets.ts", "settings/reachRows.ts", "shell/hub.ts", "asks/ReviewBlocks.tsx", "asks/SecretPart.tsx", "attach/RefPicker.tsx"])
    assert.deepEqual(watchedAlone(source(file), file), [], `${file}: useSharedRows gives these; a kind it says as "?" is to be written where it is used`);
  // The parts drawn in a pane, each list they read: from the shared watch.
  const reads = (file) => [...source(file).matchAll(/useSharedRows\("(\w+)"\)/g)].map((m) => m[1]).sort();
  assert.deepEqual(reads("thread/ExecBadge.tsx"), ["node", "role"]);
  assert.deepEqual(reads("thread/VerificationCard.tsx"), ["account", "role"]);
  assert.deepEqual(reads("thread/MoveTo.tsx"), ["role"]);
  assert.deepEqual(reads("settings/useTargets.ts"), ["compartment", "node"]);
  assert.deepEqual(reads("settings/reachRows.ts"), ["compartment"]);
  assert.deepEqual(reads("shell/hub.ts"), ["account", "harness"]);
  assert.deepEqual(reads("asks/ReviewBlocks.tsx"), ["node"]);
  assert.deepEqual(reads("asks/SecretPart.tsx"), ["compartment"]);
  assert.deepEqual(reads("attach/RefPicker.tsx"), ["compartment"]);
});

test("a reach's compartments come by name from the shared list, which has no order, as a list ordered by name gives them", async () => {
  const [rows, setRows] = createSignal([], { ownedWrite: true });
  globalThis.__reach = { rows };
  const R = await load("settings/reachRows", {
    "solid-js": `import { createEffect, createMemo } from ${J(SOLID)};`,
    "@pill/sync": "const coversThread = () => true, reachOf = () => null, reachingWork = () => null;",
    "../sync": "const hydrator = {}, link = () => 0, useReachParents = () => () => [], useRows = () => () => [], useRowsOf = () => () => [], workingSetActive = () => false;",
    "../thread/sharedRows": "const useSharedRows = (kind) => ({ rows: () => (kind === 'compartment' ? globalThis.__reach.rows() : []) });",
    "../ui": "const str = (v) => (typeof v === 'string' ? v : '');",
    "./threadReach": "const parentStateFrom = () => null, resolveThreadReaching = () => ({}), sameReaching = () => true;",
  });
  const { comparer } = await load("../../sync/src/lists");
  const given = [["c5", "apps"], ["c2", "Zoo"], ["c4", "Ärzte"], ["c3", "Apps"], ["c1", "apps"], ["c6", "Apps 2"]].map(([id, name]) => ({ id, name }));
  const byName = comparer({ kind: "compartment", order: [{ field: "name" }] });
  const ordered = (list) => list.map((r) => [r.id, r]).sort(byName).map(([id]) => id);
  let gone;
  const reach = createRoot((d) => ((gone = d), R.useReachRows()));
  setRows(given);
  flush();
  assert.deepEqual(reach.compartments().map((r) => r.id), ["c3", "c6", "c2", "c1", "c5", "c4"], "no locale, and one name twice by id");
  assert.deepEqual(reach.compartments().map((r) => r.id), ordered(given), "as the sync package orders them");
  assert.equal(given[0].id, "c5", "the list every pane shares is left as it was");
  const renamed = given.map((r) => (r.id === "c2" ? { ...r, name: "Aardvark" } : r));
  setRows(renamed);
  flush();
  assert.deepEqual(reach.compartments().map((r) => r.id), ordered(renamed), "a name changed moves its row");
  assert.equal(reach.name.compartment("c2"), "Aardvark");
  gone();
});

test("whether the hub can run a thread is asked again as a harness is added or an account comes or goes, never as one only changes", async () => {
  const signal = (v) => createSignal(v, { ownedWrite: true });
  const [harnesses, setHarnesses] = signal([{ id: "h1", name: "codex", state: "ready" }, { id: "h2", name: "claude-code", state: "available" }]);
  const [accounts, setAccounts] = signal([{ id: "a1" }]);
  const said = { asked: [], rows: { harness: harnesses, account: accounts } };
  globalThis.__setup = said;
  const H = await load("shell/hub", {
    "solid-js": `import { createEffect, createMemo, createRoot, createSignal, onCleanup, runWithOwner, untrack } from ${J(SOLID)};`,
    "../platform/foreground": "const isForeground = () => true, onForegroundEvent = () => () => {};",
    "../sync": "const status = () => null, link = () => 0, pairedRelay = () => false, useRows = () => () => [], the = () => ({ read: async (what) => (globalThis.__setup.asked.push(what), { setup: { ready: true, needs: [] } }) });",
    "../thread/sharedRows": "const useSharedRows = (kind) => ({ rows: globalThis.__setup.rows[kind] });",
  });
  let gone, hub;
  createRoot((d) => ((gone = d), (hub = H.useHubSetup())));
  const asks = (set, rows) => (set && set(rows), flush(), said.asked.length);
  assert.equal(asks(), 1);
  await new Promise((r) => setImmediate(r));
  flush();
  assert.deepEqual(hub.setup(), { ready: true, needs: [] });
  assert.equal(asks(setHarnesses, [{ id: "h2", name: "claude-code", state: "available" }, { id: "h1", name: "codex", state: "ready", version: "2" }]), 1, "busier, and in another order");
  assert.equal(asks(setAccounts, [{ id: "a1", used: 3 }]), 1, "an account only used");
  assert.equal(asks(setHarnesses, harnesses().map((h) => ({ ...h, state: "ready" }))), 2, "a harness added");
  assert.equal(asks(setAccounts, [{ id: "a1" }, { id: "a2" }]), 3, "an account added");
  assert.equal(asks(setAccounts, [{ id: "a2" }]), 4, "an account gone");
  assert.deepEqual([...new Set(said.asked)], ["hub.status"]);
  gone();
});

// ── Kept by thread ──────────────────────────────────────────────────────────────────────────────────────────────────

test("what a thread last read is kept for the threads used last, and forgotten with the hub", async () => {
  const [C, H] = await loadMany(["thread/threadCache", "shell/hubSwitch"]);
  assert.equal(C.THREADS_CACHED, 64);
  const c = C.threadCache(3);
  for (const k of ["a", "b", "c"]) c.set(k, k.toUpperCase());
  assert.equal(c.get("a"), "A");
  c.set("d", "D");
  assert.equal(c.get("b"), undefined, "b, used longest ago, goes; a was just read");
  assert.equal(c.size(), 3);
  H.hubSwitched();
  assert.equal(c.size(), 0);
  assert.equal(c.get("a"), undefined);
});

test("work put off past the first frame runs once after it, in a background page all the same, and can be taken back", async () => {
  const had = [globalThis.requestAnimationFrame, globalThis.cancelAnimationFrame];
  const A = await load("kit/afterPaint");
  let ran = 0;
  delete globalThis.requestAnimationFrame;
  A.afterPaint(() => ran++);
  assert.equal(ran, 1, "no frames here: at once");
  const frames = new Map();
  let n = 0;
  globalThis.requestAnimationFrame = (fn) => (frames.set(++n, fn), n);
  globalThis.cancelAnimationFrame = (id) => frames.delete(id);
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    A.afterPaint(() => ran++);
    [...frames.values()].forEach((f) => f());
    assert.equal(ran, 1, "not in the frame's own callback, which comes before it is painted");
    mock.timers.tick(1);
    assert.equal(ran, 2);
    mock.timers.tick(1000);
    assert.equal(ran, 2, "once");
    frames.clear();
    A.afterPaint(() => ran++);
    mock.timers.tick(400);
    assert.equal(ran, 3, "a page that paints nothing");
    A.afterPaint(() => ran++)();
    [...frames.values()].forEach((f) => f());
    mock.timers.tick(1000);
    assert.equal(ran, 3, "taken back");
  } finally {
    mock.timers.reset();
    [globalThis.requestAnimationFrame, globalThis.cancelAnimationFrame] = had;
  }
});

// ── A transcript read once ──────────────────────────────────────────────────────────────────────────────────────────

test("the same list of pieces is read once; another list, thread or kind of thread is read again", async () => {
  const B = await load("thread/blocks", SYNC_FRAMES);
  const pieces = [{ seq: 1, at: 1000, entry: { kind: "member", text: "Hello", member: "mem_1" } }];
  const first = B.readKept(pieces, "thr_a");
  assert.equal(B.readKept(pieces, "thr_a"), first, "the very same turns");
  assert.equal(B.readKept(pieces, "thr_a", { legacyChannel: false }), first, "said or left out, the same");
  assert.deepEqual(first, B.read(pieces, "thr_a"), "what a plain read gives");
  assert.notEqual(B.readKept([...pieces], "thr_a"), first, "a new list is a changed transcript");
  assert.notEqual(B.readKept(pieces, "thr_a", { legacyChannel: true }), first);
  assert.notEqual(B.readKept(pieces, "thr_b"), first);
  assert.match(source("thread/Thread.tsx"), /^  readKept as read,$/m, "the pane reads its transcript through it alone");
});

// ── Warmed ahead ────────────────────────────────────────────────────────────────────────────────────────────────────

test("a list's first threads are warmed once it settles, never the one on screen, nor for the same ones in another order", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  const warmed = (globalThis.__warmed = []);
  const [status, setStatus] = createSignal(null);
  globalThis.__warmStatus = status;
  const W = await load("hive/warmTop", {
    "solid-js": `import { createEffect, createMemo } from ${J(SOLID)};`,
    "../sync": "const status = () => globalThis.__warmStatus(), warm = (id) => globalThis.__warmed.push(id);",
  });
  const [ids, setIds] = createSignal(["a", "b", "c", "d", "e", "f", "g"]);
  const settle = () => (flush(), mock.timers.tick(W.WARM_TOP_MS), mock.timers.tick(1));
  const dispose = createRoot((d) => (W.useWarmTop(ids, () => "b"), d));
  try {
    settle();
    assert.deepEqual(warmed.splice(0), [], "not before the copy has caught up");
    setStatus({ caughtUp: true });
    settle();
    assert.deepEqual(warmed.splice(0), ["a", "c", "d", "e", "f"]);
    setIds(["c", "a", "b", "f", "e", "d", "g"]);
    settle();
    assert.deepEqual(warmed.splice(0), [], "the same five, moved about");
    setIds(["x", "y"]);
    flush();
    mock.timers.tick(W.WARM_TOP_MS - 1);
    setIds(["z"]);
    settle();
    assert.deepEqual(warmed.splice(0), ["z"], "a list passed through warms nothing");
  } finally {
    dispose();
    mock.timers.reset();
  }
});

test("Agent Activity, Search and the split's picker warm a thread as the sidebar does", () => {
  const agents = source("agents/AgentDiscussions.tsx");
  assert.equal(agents.match(/\{\.\.\.near\}/g)?.length, 2, "the table's rows and the folded ones");
  for (const file of ["agents/AgentDiscussions.tsx", "search/Search.tsx", "shell/SplitWorkspace.tsx"]) {
    const s = source(file);
    for (const on of [/onPointerEnter[^\n]*warmIntent\(/, /onPointerLeave[^\n]*cancelWarmIntent\(/, /onPointerDown[^\n]*\bwarm\(/]) assert.match(s, on, file);
  }
});

test("a composer out of sight keeps its chips as they were fitted, and fits them again only if something changed", () => {
  const s = source("thread/Picker.tsx");
  assert.match(s, /const fit = \(\) => \{\s*if \(untrack\(parked\) \|\| !row\.getClientRects\(\)\.length\) \{\s*asked = true;\s*return;\s*\}\s*asked = false;/);
  assert.match(s, /if \(!width && !height\) return void \(away = true\);\s*const same = away && !asked && box === `\$\{width\}x\$\{height\}`;/);
  assert.match(s, /if \(!same\) fit\(\);\s*\}\);\s*ro\?\.observe\(row\);/);
  // Its words compared before its chips are fitted again: a row told anew that says the same tries nothing.
  assert.match(s, /const chipWords = createMemo\(\(\) => \(placeShown\(\) \|\| lockShown\(\) \? \[[^\n]*\n\s*createEffect\(\s*chipWords,/);
});

test("what looks through the page for a thread leaves out those kept out of sight, and no size read says one is seen", () => {
  // A kept pane has the classes, and the size, of one on screen. Every selector of the app's own that starts at the page
  // or its frame and names `.th` says which it means.
  const files = readdirSync(resolve(import.meta.dirname, "../src"), { recursive: true }).map(String).filter((f) => /\.tsx?$/.test(f));
  const FROM_PAGE = /(?:\.app(?:\.r27)?(?::not\(\.phn\))? ?> ?(?::is\([^)]*)?|:scope ?> ?(?::is\([^)]*)?|(?:document|doc)\??\.querySelector(?:All)?(?:<[^>]*>)?\(["'`][^"'`]*)\.th\b(?!-)/g;
  // Matched against what was pressed or focused, which is never in a pane out of sight; Home's own pane is never kept.
  const FINE = [/const TAP_AWAY = /, /\.home-th > \.thh/];
  const loose = [];
  for (const f of files)
    for (const [n, line] of source(f).split("\n").entries()) {
      if (/^\s*(?:\/\/|\*|\/\*)/.test(line) || FINE.some((re) => re.test(line))) continue;
      for (const m of line.matchAll(FROM_PAGE)) if (!/^(?:\.pane|\))?:not\(\[data-parked\]\)/.test(line.slice(m.index + m[0].length))) loose.push(`${f}:${n + 1} ${line.trim().slice(0, 120)}`);
    }
  assert.deepEqual(loose, []);
  assert.match(source("thread/virtual.ts"), /const shown = \(el: HTMLElement\) => !o\.away\?\.\(\) && /);
  assert.match(source("thread/Thread.tsx"), /away: \(\) => untrack\(parked\),/);
  assert.match(source("thread/useClamp.ts"), /if \(untrack\(parked\)\) return void \(missed = true\);/);
  assert.match(source("thread/Desk.tsx"), /if \(untrack\(parked\)\) return void \(missed = true\);/);
  assert.match(source("thread/Thread.tsx"), /if \(untrack\(parked\)\) return void \(unmeasured = true\);/);
  assert.match(source("asks/Note.tsx"), /if \(box && !untrack\(parked\) && box\.clientHeight > 0/);
});

test("each menu, popover and full screen of a pane's own closes as the pane goes out of sight", () => {
  // The library's own menu would stay open under the hidden pane, its layer still taking the next Escape and press.
  for (const file of ["thread/Thread.tsx", "thread/Composer.tsx", "asks/DismissAsk.tsx"]) {
    const s = source(file);
    assert.match(s, /import \{ PaneMenu as Menu \} from "[^"]*\/PaneMenu";/, file);
    assert.doesNotMatch(s, /import \{ Menu,[^}]*\} from "@ui-sdk\/solid\/menu";/, file);
  }
  assert.match(source("thread/PaneMenu.tsx"), /onPark\(useParked\(\), \(\) => setOpen\(false\)\);/);
  // The library's popovers a thread can draw: each says what closes it. `later` is one the composer closes itself.
  const later = { "thread/slash/VaultPicker.tsx": ["thread/Composer.tsx", /onPark\(parked, \(\) => \{[^}]*setVaultOpen\(false\);/] };
  for (const file of ["thread/Picker.tsx", "thread/RichEditor.tsx", "thread/slash/VaultPicker.tsx", "dictation/DictatedBadge.tsx", "asks/ProposalEditor.tsx", "shell/SessionChromePill.tsx", "attach/Chips.tsx", "attach/RefPicker.tsx", "viz/HtmlView.tsx"]) {
    const [where, how] = later[file] ?? [file, /onPark\((?:useParked\(\)|parked), \(\) =>/];
    assert.match(source(where), how, file);
  }
  // Attach, from an ask's comment: a window, so what it leaves inert is the whole page. Closed with its thread, and as
  // the screen under it changes.
  const attach = source("attach/RefPicker.tsx");
  assert.match(attach, /onPark\(useParked\(\), \(\) => untrack\(isOpen\) && close\(\)\);\s*onAddressChange\(\(\) => untrack\(isOpen\) && close\(\)\);/);
  // Every part that opens a menu, a popover or a window of the library's, in each folder a thread draws from: those a
  // pane holds say above what closes them; the rest are no pane's, and why.
  const ELSEWHERE = {
    "asks/AskView.tsx": "an ask's own page",
    "asks/InboxScopePicker.tsx": "Inbox",
    "asks/ReviewQueueBar.tsx": "Inbox",
    "asks/RowChooser.tsx": "Inbox",
    "chat/StyleField.tsx": "the Assistant's lines",
    "deliverables/CompareView.tsx": "the one shared surface, drawn beside every pane",
    "deliverables/DeliverableSignatureBadge.tsx": "the shared surface's bar; a card has its token alone",
    "deliverables/DeliverableSurface.tsx": "the shared surface",
    "deliverables/adapters/ProviderAdapter.tsx": "the shared surface's bar",
  };
  const IN_A_PANE = ["asks/DismissAsk.tsx", "asks/ProposalEditor.tsx", "attach/RefPicker.tsx", "dictation/DictatedBadge.tsx", "thread/Composer.tsx", "thread/PaneMenu.tsx", "thread/Picker.tsx", "thread/PromptCacheItems.tsx", "thread/RichEditor.tsx", "thread/Thread.tsx", "thread/slash/VaultPicker.tsx"];
  const drawn = ["thread", "asks", "attach", "chat", "viz", "md", "dictation", "voice", "deliverables"].flatMap((d) =>
    readdirSync(resolve(import.meta.dirname, "../src", d), { recursive: true })
      .map((f) => `${d}/${f}`)
      .filter((f) => f.endsWith(".tsx") && !f.startsWith("deliverables/office/") && /@ui-sdk\/solid\/(?:popover|menu|dialog|alert-dialog)"/.test(source(f))),
  );
  assert.deepEqual(drawn.sort(), [...IN_A_PANE, ...Object.keys(ELSEWHERE)].sort(), "a new one says how it closes, here too");
  // The kit's own window and question (a job's, a card's, a paste's) close as the address changes under them.
  assert.equal(source("kit/Sheet.tsx").match(/^  onAddressChange\(/gm)?.length, 2, "Sheet and Confirm");
});

test("what a pane says, holds or was typed a secret goes with it as it goes out of sight, as when it was taken down", () => {
  assert.match(source("thread/SecretComposerGuard.tsx"), /onPark\(useParked\(\), \(\) => calmSecretGuard\(props\.thread\)\);/, "no stale guard on the way back");
  assert.match(source("asks/SecretPart.tsx"), /onPark\(useParked\(\), \(\) => \{\s*field\?\.clear\(false\);\s*typedFields\?\.wipe\(\);\s*if \(words\) words\.value = "";\s*lastWords = "";\s*wordsBack = "";\s*\}\);/, "no value left in a field that is not on the screen");
  for (const [file, how] of [
    ["asks/SecretLeasePart.tsx", /onPark\(parked, forget\);/],
    ["asks/SecretLeasePart.tsx", /const asking = \(\) => !parked\(\) && props\.live/],
    ["asks/VaultUnlockPart.tsx", /onPark\(useParked\(\), \(\) => proof\?\.wipe\(\)\);/],
    ["asks/SecretPart.tsx", /onPark\(useParked\(\), \(\) => away\(\)\);/],
    ["asks/SecretPart.tsx", /const away = \(\) => \{\s*if \(!waits\(\)\) left = true;\s*shutReplace\(\);\s*\};/],
    ["asks/SecretPart.tsx", /const shutReplace = \(\) => \{\s*proof\?\.wipe\(\);/],
    ["asks/CardApprovalPart.tsx", /onPark\(useParked\(\), \(\) => \{\s*setPassword\(""\);\s*setShown\(false\);\s*\}\);/],
    ["chat/InAppCard.tsx", /if \(!open\) return void setPassword\(""\);/],
  ])
    assert.match(source(file), how, `${file}: no value left in it, nor shown`);
  // Every part of an ask's that takes a secret is one of these: a new one says what empties it.
  const takes = readdirSync(resolve(import.meta.dirname, "../src/asks")).filter((f) => f.endsWith(".tsx") && /type="password"|\? "text" : "password"|<ProofField|<TypedSecretFields|<SealedSecretField|<CoveredLine/.test(source(`asks/${f}`)));
  assert.deepEqual(takes.sort(), ["CardApprovalPart.tsx", "SecretLeasePart.tsx", "SecretPart.tsx", "VaultUnlockPart.tsx"]);
  assert.match(source("thread/Tray.tsx"), /\(\) => \[parked\(\) \? "" : props\.thread, !parked\(\) && props\.ready !== false,/, "the background group counts unsaid");
  assert.match(source("thread/Thread.tsx"), /\(\) => \[parked\(\) \? null : props\.id, windowFresh\(\) \? \(window\(\) as Window \| undefined\) : undefined\] as const,\s*\(\[id, w\]\) => news\.see\(id, w\),/, "a turn that failed meanwhile is history");
  assert.match(source("thread/Composer.tsx"), /onUnpark\(parked, \(\) => \{\s*if \(untrack\(editing\) \|\| field\?\.serialized\(\)\.pending\) return;\s*untrack\(\(\) => openDraft\(shownKey\)\);\s*\}\);/, "the draft, as opened again");
});

test("what runs on by itself stops as its pane goes out of sight", () => {
  // A sign-in's return is listened for no longer than its card is on screen, and again as it comes back.
  const hold = source("thread/signInHold.ts");
  assert.match(hold, /const shown = \(\) => s\.signingIn\(\) && s\.step\(\) === "signin" && !s\.dismissed\(\) && !s\.pooled\(\) && !s\.ended\(\) && !s\.parked\(\);/, "(sign-in-hold.test.mjs)");
  assert.match(hold, /createMemo\(\(\) => \(s\.starting\(\) \|\| shown\(\) \? s\.account\(\) : ""\)\)/, "but through its start, whose link is on its way");
  const thread = source("thread/Thread.tsx");
  assert.match(thread, /for \(const m of sectionEl\?\.querySelectorAll<HTMLMediaElement>\("audio, video"\) \?\? \[\]\) if \(!m\.paused\) m\.pause\(\);/, "sound and film");
  // A page in a frame: there is none out of sight, never one emptied in place (a step of the browser's own history).
  assert.match(source("viz/HtmlView.tsx"), /if \(parked\(\) \|\| !basis\(\)\) return \{ key: "", channel: "", html: "" \};/);
  assert.match(source("chat/InAppCard.tsx"), /const made = createMemo\(\(\) => \(parked\(\) \? null : \{ page: page\(\), channel: channel\(\) \}\)\);/);
  assert.match(source("chat/InAppCard.tsx"), /whileShown\(parked, \(\) => \{\s*window\.addEventListener\("message", hear\);/, "a press of its page's is heard on screen alone");
  for (const f of ["chat/InAppCard.tsx", "viz/HtmlView.tsx"]) assert.match(source(f), /=> \{\s*(?:clearTimeout\(late\);\s*)?if \(again\) tall\.hold\(\);/, `${f}: held from when its page starts, however late that is`);
  assert.match(source("thread/TurnScrubber.tsx"), /onPark\(useParked\(\), gone\);/, "a peek still to open");
  assert.match(source("thread/ConsultCard.tsx"), /whileShown\(useParked\(\), \(\) => \{[^}]*\}, WARM_TICK_MS\);\s*return stopTicking;\s*\}\);/, "the warm session's minutes");
  assert.match(source("chat/ThreadCard.tsx"), /onUnpark\(useParked\(\), \(\) => \{[^}]*afterPaint\(\(\) => \(stop = untrack\(again\)\)\);/, "a card revoked meanwhile says so");
  const composer = source("thread/Composer.tsx");
  assert.match(composer, /if \(untrack\(parked\)\) return void toast\(\{ text: t\("composer\.paste\.discarded"\)/, "a paste let go of by leaving has no Undo");
  assert.match(composer, /onPark\(parked, \(\) => \{\s*if \(discarded !== undefined\) dismissToast\(discarded\);/);
});

test("a page loaded again keeps its height while it says it is shorter, then takes the last it said", async () => {
  const { heldHeight } = await load("shell/sandboxFrame");
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    let h = 300;
    const set = [];
    const held = heldHeight(() => h, (n) => (set.push(n), (h = n)));
    held.say(120);
    assert.deepEqual(set.splice(0), [120], "not held: taken as it is said");
    h = 300;
    held.hold();
    for (const n of [8, 140, 300]) held.say(n);
    assert.deepEqual(set.splice(0), [300], "grown back to what it was: never shorter on the way");
    mock.timers.tick(5_000);
    assert.deepEqual(set.splice(0), []);
    held.hold();
    held.say(90);
    held.say(180);
    assert.deepEqual(set.splice(0), []);
    mock.timers.tick(5_000);
    assert.deepEqual(set.splice(0), [180], "shorter for good: said once it settled");
    held.hold();
    held.say(420);
    assert.deepEqual(set.splice(0), [420], "taller at once");
    held.say(410);
    held.stop();
    mock.timers.tick(5_000);
    assert.deepEqual(set.splice(0), [], "let go of, nothing is said after");
  } finally {
    mock.timers.reset();
  }
});
