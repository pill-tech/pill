// A harness by the name a person knows it by (`harnessNames.ts`), on the screens that once showed its id: the @ list, a
// task's Holder list and the board's agent card, and no screen after them; nor by a helper's words, or by a former name.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join, posix, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const code = (rel) => asEnglish(readFileSync(join(SRC, rel), "utf8"));

test("the @ list says a model's harness by its name, and sends its id", async () => {
  const T = await load("thread/mentions", {
    "../ui": 'const str = (v) => (typeof v === "string" ? v : v == null ? "" : String(v)); const cap = (n) => n;',
    "./modelHarnesses": 'import { knownHarnessName } from "../harnessNames"; const couldRun = (m) => m.on; const harnessLabel = (h) => knownHarnessName(h) ?? h;',
  });
  const on = ["claude-code", "codex", "codex-security", "muse", "opencode", "hermes"];
  const offered = T.modelCandidates([{ name: "a-model", on }], [], [], () => null);
  assert.deepEqual(offered.map((c) => c.hint), ["Claude", "ChatGPT", "Codex Security", "Muse", "OpenCode", "hermes"]);
  assert.deepEqual(offered.map((c) => c.mention.harness), on);
});

test("the @ list is searched by a harness's id too: @codex and @claude-code still find its models", () => {
  const src = code("thread/Composer.tsx");
  const body = src.match(/const keywordsOf = \(c: Candidate\): string\[\] => (.*);\n/)?.[1];
  assert.ok(body, "keywordsOf");
  const keywordsOf = new Function("c", "str", "hintOf", `return ${body}`);
  const str = (v) => (typeof v === "string" ? v : "");
  assert.deepEqual(keywordsOf({ hint: "ChatGPT", mention: { kind: "model", model: "gpt-6-sol", harness: "codex" } }, str, (c) => c.hint), ["ChatGPT", "gpt-6-sol", "codex"]);
  assert.deepEqual(keywordsOf({ hint: "Sonnet 5.5", mention: { kind: "role", role: "rol_1", name: "Review" } }, str, (c) => c.hint), ["Sonnet 5.5"]);
  // A hint the app says in its own language is found by those words and by the hub's.
  assert.deepEqual(keywordsOf({ hint: "Paused", mention: { kind: "project" } }, str, () => "已暂停"), ["已暂停", "Paused"]);
});

test("a task's Holder list and the board's agent card say a harness by its name", () => {
  const task = code("outcome/Task.tsx");
  assert.match(task, /<span class="pka">\{harnessName\(str\(r\.harness\)\)\}<\/span>/);
  assert.match(task, /, in \$\{harnessName\(str\(role\(\)!\.harness\)\)\}/);
  assert.match(code("board/AgentCard.tsx"), /<dt>Harness<\/dt>\s*<dd>\{harnessName\(str\(thread\(\)\?\.harness\)\)\}<\/dd>/);
});

/** Every source, parsed: `path` from src, with no extension. */
const SOURCES = readdirSync(SRC, { recursive: true })
  .filter((f) => /\.tsx?$/.test(f) && !f.endsWith(".d.ts"))
  .map((file) => file.replaceAll("\\", "/"))
  .map((file) => parsed(file, code(file)));

function parsed(file, text) {
  const kind = file.endsWith("x") ? ts.ScriptKind.TSX : ts.ScriptKind.TS;
  return { file, path: file.replace(/\.tsx?$/, ""), tree: ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true, kind) };
}
const walk = (node, see) => {
  see(node);
  ts.forEachChild(node, (child) => walk(child, see));
};
const lineOf = (s, node) => `${s.file}:${s.tree.getLineAndCharacterOfPosition(node.getStart(s.tree)).line + 1}`;

/** What a function gives back: its arrow's expression, or each `return` of its own. */
function givenBack(fn) {
  if (fn.body && !ts.isBlock(fn.body)) return [fn.body];
  const out = [];
  const look = (n) => {
    if (ts.isReturnStatement(n) && n.expression) out.push(n.expression);
    if (!ts.isFunctionLike(n)) ts.forEachChild(n, look);
  };
  if (fn.body) ts.forEachChild(fn.body, look);
  return out;
}

/** A module's named functions, a memo's among them (`const f = () => …`, `createMemo(() => …)`, `function f() …`). */
function functionsOf(s) {
  const out = [];
  walk(s.tree, (n) => {
    if (ts.isFunctionDeclaration(n) && n.name) out.push([n.name.text, n]);
    if (!ts.isVariableDeclaration(n) || !ts.isIdentifier(n.name) || !n.initializer) return;
    const init = ts.isCallExpression(n.initializer) && n.initializer.expression.getText(s.tree) === "createMemo" ? n.initializer.arguments[0] : n.initializer;
    if (init && (ts.isArrowFunction(init) || ts.isFunctionExpression(init))) out.push([n.name.text, init]);
  });
  return out;
}

/** What a string's own method gives back is still its words (`str(x.harness).trim()`), but for one that asks or splits. */
const SAME_WORDS = /^(?:trim(?:Start|End)?|to(?:Locale)?(?:Lower|Upper)Case|toString|normalize|slice|substring|charAt|at|concat|replace(?:All)?|pad(?:Start|End))$/;

/**
 * Whether an expression's words are a harness as the record keeps it: `x.harness`, through `str(…)`, a string's method, a
 * choice of several, a template, or a helper of `raw`'s names. Any other call makes words of its own of it
 * (`harnessName(x.harness)`).
 */
function isRaw(e, raw) {
  // A helper drawn uncalled (`{on}`), or what a keyed `Show` hands on.
  if (ts.isIdentifier(e)) return raw.has(e.text);
  if (ts.isParenthesizedExpression(e) || ts.isNonNullExpression(e) || ts.isAsExpression(e)) return isRaw(e.expression, raw);
  // A table of words (`W.harness`) is no row.
  if (ts.isPropertyAccessExpression(e)) return e.name.text === "harness" && !(ts.isIdentifier(e.expression) && /^[A-Z]/.test(e.expression.text));
  if (ts.isCallExpression(e) && ts.isIdentifier(e.expression)) return raw.has(e.expression.text) || (["str", "String"].includes(e.expression.text) && e.arguments.some((a) => isRaw(a, raw)));
  if (ts.isCallExpression(e) && ts.isPropertyAccessExpression(e.expression)) return SAME_WORDS.test(e.expression.name.text) && isRaw(e.expression.expression, raw);
  if (ts.isConditionalExpression(e)) return isRaw(e.whenTrue, raw) || isRaw(e.whenFalse, raw);
  if (ts.isTemplateExpression(e)) return e.templateSpans.some((t) => isRaw(t.expression, raw));
  if (ts.isBinaryExpression(e)) {
    const { BarBarToken, QuestionQuestionToken, PlusToken, AmpersandAmpersandToken } = ts.SyntaxKind;
    const op = e.operatorToken.kind;
    if (op === AmpersandAmpersandToken) return isRaw(e.right, raw);
    return [BarBarToken, QuestionQuestionToken, PlusToken].includes(op) && (isRaw(e.left, raw) || isRaw(e.right, raw));
  }
  return false;
}

/** The picker's rows say the name they were made with (`kitRows`, which the test below holds to `harnessLabel`'s). */
const NAMED_ROW = "kit/modelPick harnessName";

/** The module an import or a re-export of `s` names, a folder's `index` among them; none of a package's, nor a type's. */
function moduleOf(s, n, modules) {
  if (!n.moduleSpecifier?.text.startsWith(".")) return undefined;
  const at = posix.join(posix.dirname(s.path), n.moduleSpecifier.text).replace(/\/$/, "");
  return [at, at.replace(/\.[jt]sx?$/, ""), posix.join(at, "index")].map((path) => modules.get(path)).find(Boolean);
}

/**
 * The names, in each module, of the helpers that give a harness back as the record keeps it: its own, those it imports,
 * and those it exports again.
 */
function rawHelpers(sources) {
  const raw = new Map(sources.map((s) => [s.path, new Set()]));
  const functions = new Map(sources.map((s) => [s.path, functionsOf(s)]));
  for (let grew = true; grew; ) {
    grew = false;
    const add = (path, name) => `${path} ${name}` !== NAMED_ROW && !raw.get(path).has(name) && (raw.get(path).add(name), (grew = true));
    for (const s of sources) {
      for (const [name, fn] of functions.get(s.path)) if (givenBack(fn).some((e) => isRaw(e, raw.get(s.path)))) add(s.path, name);
      for (const n of s.tree.statements) {
        if (!ts.isImportDeclaration(n) && !ts.isExportDeclaration(n)) continue;
        // `export { a as b }` of its own names has no module to look in but this one.
        const from = n.moduleSpecifier ? moduleOf(s, n, raw) : raw.get(s.path);
        if (!from) continue;
        const names = ts.isImportDeclaration(n) ? n.importClause?.namedBindings : n.exportClause;
        if (ts.isExportDeclaration(n) && !names) for (const name of [...from]) add(s.path, name);
        if (names && (ts.isNamedImports(names) || ts.isNamedExports(names))) for (const i of names.elements) if (from.has((i.propertyName ?? i.name).text)) add(s.path, i.name.text);
      }
    }
  }
  return raw;
}

/** What a `<Show when={x.harness}>` (or a `Match`) hands its child's function is that harness: the function, and its name for it. */
function handedOn(n, raw, tree) {
  if (!ts.isJsxElement(n) || !["Show", "Match"].includes(n.openingElement.tagName.getText(tree))) return [];
  const when = n.openingElement.attributes.properties.find((a) => ts.isJsxAttribute(a) && a.name.getText(tree) === "when")?.initializer;
  if (!when || !ts.isJsxExpression(when) || !when.expression || !isRaw(when.expression, raw)) return [];
  return n.children
    .map((c) => ts.isJsxExpression(c) && c.expression)
    .filter((fn) => fn && (ts.isArrowFunction(fn) || ts.isFunctionExpression(fn)) && fn.parameters[0] && ts.isIdentifier(fn.parameters[0].name))
    .map((fn) => [fn, fn.parameters[0].name.text]);
}

/** Where a screen draws one: an element's words, or what it is called. */
function drawnRaw(sources) {
  const helpers = rawHelpers(sources);
  const out = [];
  for (const s of sources) {
    const look = (n, raw, handed) => {
      for (const [fn, name] of handedOn(n, raw, s.tree)) handed = new Map(handed).set(fn, name);
      if (handed.has(n)) raw = new Set(raw).add(handed.get(n));
      if (ts.isJsxExpression(n) && n.expression) {
        const words = ts.isJsxAttribute(n.parent) ? ["aria-label", "title", "label", "alt", "placeholder"].includes(n.parent.name.getText(s.tree)) : true;
        const fn = handed.get(n.expression);
        const drawn = fn ? givenBack(n.expression).some((e) => isRaw(e, new Set(raw).add(fn))) : isRaw(n.expression, raw);
        if (words && drawn) out.push(`${lineOf(s, n)} ${n.getText(s.tree)}`);
      }
      ts.forEachChild(n, (child) => look(child, raw, handed));
    };
    look(s.tree, helpers.get(s.path), new Map());
  }
  return out;
}

test("no screen draws a harness as the record keeps it, itself or by a helper", () => {
  const helper = 'export const ranOn = (r: Row) => str(r.harness) || "none";';
  for (const bad of [
    "<dd>{str(thread()?.harness)}</dd>",
    '<span class="pka">{str(r.harness)}</span>',
    "<i aria-label={`Holder, in ${str(role()!.harness)}`} />",
    "<b>{on()}</b>",
    "<b>{memo()}</b>",
    "<b title={said(r)} />",
    "<b>{ranOn(r)}</b>",
    "<b>{r.name || r.harness}</b>",
    "<b>{str(r.harness).trim()}</b>",
    "<b title={r.harness?.toUpperCase()} />",
    "<b>{on}</b>",
    "<Show when={r.harness}>{(h) => h()}</Show>",
    "<Show when={str(r.harness)}>{(h) => <b>{h().trim()}</b>}</Show>",
    "<Show when={r.harness} keyed>{(h) => <b>{h}</b>}</Show>",
    "<Match when={on()}>{(h) => { return <b title={h()} />; }}</Match>",
    "<b>{again(r)}</b>",
    "<b>{everyOne(r)}</b>",
    "<b>{ofFolder(r)}</b>",
    "<b>{ofOwn(r)}</b>",
  ]) {
    const screen = `import { ranOn } from "../bad/helper";
      import { again } from "./again";
      import { ranOn as everyOne } from "./every";
      import { ranOn as ofFolder } from "../kit";
      import { own as ofOwn } from "../kit/";
      const on = () => str(row()?.harness) || props.detail?.harness || "";
      const memo = createMemo(() => { if (!row()) return ""; return row().harness; });
      function said(r: Row) { return \`Runs on \${on()}\`; }
      const X = () => ${bad};`;
    const between = [
      parsed("bad/again.ts", 'export { ranOn as again } from "./helper";'),
      parsed("bad/every.ts", 'export * from "./helper";'),
      parsed("kit/index.ts", 'import { ranOn } from "../bad/helper"; export { ranOn, ranOn as own };'),
    ];
    assert.equal(drawnRaw([parsed("bad/helper.ts", helper), ...between, parsed("bad/Screen.tsx", screen)]).length, 1, bad);
  }
  for (const good of [
    "<b>{harnessName(str(r.harness))}</b>",
    "<Pg harness={str(r.harness)} />",
    "<b aria-label={W.harness} />",
    "<Show when={str(r.harness)}>x</Show>",
    "<b>{harnessName(str(r.harness).trim())}</b>",
    '<b>{r.harness.startsWith("acp.") ? "Registry" : ""}</b>',
    "<Show when={r.harness}>{(h) => <b>{harnessName(h())}</b>}</Show>",
    "<Show when={r.harness}>{(h) => <Pg harness={h()} />}</Show>",
    // The name is the harness only in that `Show`.
    "<><Show when={r.harness}>{(h) => <Pg harness={h()} />}</Show><Show when={r.name}>{(h) => <b>{h()}</b>}</Show></>",
  ]) {
    assert.deepEqual(drawnRaw([parsed("good/Screen.tsx", `const X = () => ${good};`)]), [], good);
  }
  assert.ok(SOURCES.length > 300, `${SOURCES.length} files`);
  assert.deepEqual(drawnRaw(SOURCES), []);
  assert.match(code("thread/pickRows.ts"), /const out: KitRow = \{ harness: r\.harness, harnessName: r\.face\.name,/);
  const faces = [...code("thread/modelHarnesses.ts").matchAll(/\{ harness, name: ([^,]+), provider: /g)].map((m) => m[1]);
  assert.deepEqual(faces, ["harnessLabel(harness)", "harnessLabel(harness)"]);
});

const FORMER = /Claude Code|\bCodex\b(?! Security)|Muse Code/;

test("no words of the app call a harness what it was called before", () => {
  // Every string, template and element's text, a helper's label among them; never a comment, a pattern or a type.
  const said = [];
  for (const s of SOURCES) {
    walk(s.tree, (n) => {
      if ((ts.isStringLiteralLike(n) || ts.isTemplateHead(n) || ts.isTemplateMiddle(n) || ts.isTemplateTail(n) || ts.isJsxText(n)) && FORMER.test(n.text)) said.push(`${s.file}: ${n.text.trim()}`);
    });
  }
  assert.deepEqual(said.sort(), [
    // What a machine on an older release reports, in the setup guide's sample: drawn by its name.
    "onboarding/flow/sample.ts: Claude Code",
    "onboarding/flow/sample.ts: Codex",
    // The former names Settings is searched by.
    "settings/findSettings.ts: Claude Code",
    "settings/findSettings.ts: Codex",
    "settings/findSettings.ts: Muse Code",
  ]);
});

test("every helper that names a harness says its name, however the record wrote it", async () => {
  const sync = { "@pill/sync": "const rateFor = () => null, valueOf = () => ({});" };
  const { harnessName, knownHarnessName } = await load("harnessNames");
  // `ui.tsx` needs a page: its one function is run by itself.
  const ui = code("ui.tsx").match(/export function harnessName\(name: string \| null \| undefined\): string \{\n([\s\S]*?)\n\}/)?.[1];
  assert.ok(ui, "ui.tsx harnessName");
  const { leaseWaitTitle } = await load("thread/leaseWait");
  const uiName = new Function("name", "knownHarnessName", "str", ui);
  const helpers = {
    "harnessNames.ts harnessName": harnessName,
    "harnessNames.ts knownHarnessName": knownHarnessName,
    "memory/found.ts harnessLabel": (await load("memory/found", sync)).harnessLabel,
    "settings/nodeStorageModel.ts harnessLabel": (await load("settings/nodeStorageModel")).harnessLabel,
    "thread/leaseWait.ts harnessLabel": (harness) => leaseWaitTitle({ harness, kind: "quota" }).replace(/ quota limit$/, ""),
    "thread/modelHarnesses.ts harnessLabel": (await load("thread/modelHarnesses")).harnessLabel,
    "ui.tsx harnessName": (name) => uiName(name, knownHarnessName, (v) => (typeof v === "string" ? v : "")),
    "usage/price.ts harnessName": (await load("usage/price", sync)).harnessName,
  };
  // A new one is held to the same names: add it here.
  const found = SOURCES.flatMap((s) => functionsOf(s).filter(([name]) => /^(?:known)?harness(?:Name|Label)$/i.test(name)).map(([name]) => `${s.file} ${name}`));
  assert.deepEqual(found.filter((f) => f.replace(".ts ", " ") !== NAMED_ROW).sort(), Object.keys(helpers).sort());
  const names = {
    Claude: ["claude-code", "Claude Code", "claude"],
    ChatGPT: ["codex", "Codex", "ChatGPT"],
    "Codex Security": ["codex-security", "Codex Security"],
    Muse: ["muse", "Muse Code", "muse-code"],
    OpenCode: ["opencode", "OpenCode"],
    Antigravity: ["antigravity"],
    Pi: ["pi"],
  };
  for (const [helper, say] of Object.entries(helpers)) for (const [name, written] of Object.entries(names)) for (const w of written) assert.equal(say(w), name, `${helper}: ${w}`);
});
