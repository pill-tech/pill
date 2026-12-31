// No frame the app makes may ask for the microphone or the camera. The desktop app's permission handler
// (pill/desktop/src/permissions.rs) hears the window's own page, not which frame asks, so a frame from another origin
// given `allow="microphone"` would have the app's own microphone. Read as source, every script under src/. A frame is
// an `<iframe>` or a `<Dynamic component="iframe">`, one made with createElement("iframe"), or one written as markup in
// one string, template or `+` of them. Its `allow` must be a plain string that names neither, by attribute,
// setAttribute, property (`f.allow`, `f["allow"]`) or in an object literal given to createElement or Object.assign:
// cast, in parentheses or behind a condition too, and never with a spread that could carry one.
//
// Not seen: any other way, and what only running it tells. Among them: a tag, a property or an attribute named by a
// variable (`f[key] = ...`); an object built elsewhere (`Object.assign(f, attrs)`); a frame from another factory
// (`h("iframe")`); `allow` set by another call (`Reflect.set`, an `assign` taken off Object); markup joined through a
// variable, `+=`, `.concat()` or an array; or `allow` set in a file that makes no frame itself.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const SRC = join(APP, "src");
const HELD = /microphone|camera/i;

// The files that make a frame. The merge train runs this test before a change merges to a script under src/ that says
// `iframe` (FRAME_TEST in pill/scripts/pill-merge-train.mjs), or to one whose whole `src/...` path is written here: one
// deleted, or that no longer says it. The test holds this to what the scan finds: add a new one, and drop one that
// makes no frame any more.
const MAKERS = [
  "src/chat/InAppCard.tsx",
  "src/deliverables/adapters/ProviderAdapter.tsx",
  "src/deliverables/library/offstage.ts",
  "src/sidebar-pages/sandbox.ts",
  "src/thread/LiveSessionPreview.tsx",
  "src/viz/HtmlView.tsx",
  "src/wiki/Mermaid.tsx",
];

// Files whose text only names `<iframe>` in words, which reads as markup, and each such string, whole. Any other is a
// frame. The test fails on one that is gone, file or words.
const MENTIONS = new Map([["src/sidebar-pages/lint.ts", ["No <iframe>, <object>, <embed> or <base> in a Page."]]]);

/** Stands in markup for what is computed: `${...}`, or a joined part that is no string. */
const COMPUTED = "\0";

/** The attributes of each `<iframe` in `markup`, as [name, value] pairs: read as HTML does, a quoted `>` in its value. */
function markupFrames(markup) {
  return [...markup.matchAll(/<iframe(?=[\s/>\0]|$)/gi)].map((tag) => {
    const attrs = [];
    const attr = /[\s/]*([^\s/>=]+)(?:\s*=\s*(?:"([^"]*)"?|'([^']*)'?|([^\s>]*)))?/y;
    attr.lastIndex = tag.index + tag[0].length;
    for (let m = attr.exec(markup); m; m = attr.exec(markup)) attrs.push([m[1], m[2] ?? m[3] ?? m[4] ?? ""]);
    return attrs;
  });
}

/**
 * What is wrong with the frames in a source (`bad`), and what makes them (`made`): the whole text of each string of
 * markup with a frame in it, null for a frame made any other way. A frame's `allow` must be readable here: a plain
 * string, never a computed value or a spread that could carry one. Anywhere in a file that makes a frame, `allow` set
 * by `setAttribute`, by property or by Object.assign is held to the same.
 */
function frames(name, text) {
  const file = ts.createSourceFile(name, text, ts.ScriptTarget.Latest, true, /\.[jt]sx$/.test(name) ? ts.ScriptKind.TSX : ts.ScriptKind.TS);
  const bad = [];
  const made = [];
  const sets = [];
  // An expression without its parentheses and casts: `(x)`, `x as T`, `<T>x`, `x satisfies T`, `x!`.
  const bare = (e) =>
    e && (ts.isParenthesizedExpression(e) || ts.isAsExpression(e) || ts.isTypeAssertionExpression(e) || ts.isSatisfiesExpression(e) || ts.isNonNullExpression(e)) ? bare(e.expression) : e;
  const plain = (e) => {
    const x = bare(e);
    return x && ts.isJsxExpression(x) ? plain(x.expression) : x && ts.isStringLiteralLike(x) ? x.text : null;
  };
  const at = (node, why) => bad.push(`${name}:${file.getLineAndCharacterOfPosition(node.getStart()).line + 1}: ${why}`);
  const hold = (node, value) => {
    const allow = plain(value);
    if (allow === null) at(node, "a frame's allow is not a plain string");
    else if (HELD.test(allow)) at(node, `a frame is given ${allow}`);
  };
  // `o.name` or `o["name"]`: the name, or null.
  const member = (e) => (ts.isPropertyAccessExpression(e) ? e.name.text : ts.isElementAccessExpression(e) ? plain(e.argumentExpression) : null);
  // The `allow` of an object literal: `{ allow: x }`, `{ "allow": x }`, `{ allow }`, `{ get allow() {} }`. Through
  // casts, either side of a condition (`on && {}`, `on ? {} : {}`), and a literal spread in it; any other spread may
  // carry one. An object that is no literal is not read.
  const holdObject = (e) => {
    const o = bare(e);
    if (!o) return;
    if (ts.isConditionalExpression(o)) [o.whenTrue, o.whenFalse].forEach(holdObject);
    else if (isChoice(o)) [o.left, o.right].forEach(holdObject);
    if (!ts.isObjectLiteralExpression(o)) return;
    for (const p of o.properties) {
      if (ts.isSpreadAssignment(p)) {
        if (isWritten(p.expression)) holdObject(p.expression);
        else sets.push([p, null, "a frame's properties are spread: its allow cannot be read"]);
      } else if ((ts.isComputedPropertyName(p.name) ? plain(p.name.expression) : p.name.text) === "allow") sets.push([p, ts.isPropertyAssignment(p) ? p.initializer : null]);
    }
  };
  const isChoice = (e) =>
    ts.isBinaryExpression(e) && [ts.SyntaxKind.AmpersandAmpersandToken, ts.SyntaxKind.BarBarToken, ts.SyntaxKind.QuestionQuestionToken].includes(e.operatorToken.kind);
  // Whether what `e` spreads is all written here: a literal, or a condition with one on each side it can give
  // (`on && {}` spreads the literal or nothing).
  const isWritten = (e) => {
    const o = bare(e);
    if (ts.isConditionalExpression(o)) return isWritten(o.whenTrue) && isWritten(o.whenFalse);
    if (isChoice(o)) return isWritten(o.right) && (o.operatorToken.kind === ts.SyntaxKind.AmpersandAmpersandToken || isWritten(o.left));
    return ts.isObjectLiteralExpression(o) || o.kind === ts.SyntaxKind.NullKeyword || (ts.isIdentifier(o) && o.text === "undefined");
  };
  // `x`, or the `x` of `window.x`: what is called or named, whatever holds it.
  const lastName = (e) => (ts.isIdentifier(e) ? e.text : member(e));
  const isFrameTag = (el) =>
    el.tagName.getText() === "iframe" || el.attributes.properties.some((a) => ts.isJsxAttribute(a) && a.name.getText() === "component" && plain(a.initializer)?.toLowerCase() === "iframe");
  // `=`, and `+=`, `||=`, `??=`... too.
  const isAssignment = (kind) => kind >= ts.SyntaxKind.FirstAssignment && kind <= ts.SyntaxKind.LastAssignment;
  const isJoin = (n) => ts.isBinaryExpression(n) && n.operatorToken.kind === ts.SyntaxKind.PlusToken;
  // A string, a template or a `+` of them, as the text it makes; `joined` keeps the parts already read in a whole.
  const joined = new Set();
  const written = (e) => {
    const n = bare(e);
    joined.add(n);
    if (ts.isStringLiteralLike(n)) return n.text;
    if (isJoin(n)) return written(n.left) + written(n.right);
    if (ts.isTemplateExpression(n)) return n.head.text + n.templateSpans.map((s) => written(s.expression) + s.literal.text).join("");
    joined.delete(n);
    return COMPUTED;
  };
  const visit = (node) => {
    if ((ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) && isFrameTag(node)) {
      made.push(null);
      for (const a of node.attributes.properties) {
        if (ts.isJsxSpreadAttribute(a)) at(a, "a frame's attributes are spread: its allow cannot be read");
        else if (/^(?:attr:|prop:)?allow$/i.test(a.name.getText())) hold(a, a.initializer);
      }
    }
    if (ts.isCallExpression(node)) {
      const callee = bare(node.expression);
      const called = lastName(callee) ?? "";
      const args = node.arguments;
      if (/^createElement(NS)?$/.test(called) && args.some((a) => plain(a)?.toLowerCase() === "iframe")) {
        made.push(null);
        args.forEach(holdObject);
      }
      if (called === "assign" && !ts.isIdentifier(callee) && lastName(bare(callee.expression)) === "Object") args.forEach(holdObject);
      const named = called === "setAttribute" ? 0 : called === "setAttributeNS" ? 1 : -1;
      if (named >= 0 && plain(args[named])?.toLowerCase() === "allow") sets.push([node, args[named + 1]]);
    }
    if (ts.isBinaryExpression(node) && isAssignment(node.operatorToken.kind) && member(bare(node.left)) === "allow") sets.push([node, node.right]);
    // Markup in a string, a template or a join of them: `<iframe allow="…">` for an innerHTML or a srcdoc.
    if (!joined.has(node) && (ts.isStringLiteralLike(node) || ts.isTemplateExpression(node) || isJoin(node))) {
      const markup = written(node);
      const found = markupFrames(markup);
      if (found.length > 0) made.push(markup);
      for (const attrs of found) {
        for (const [key, value] of attrs) {
          if (key.includes(COMPUTED)) at(node, "a frame's attributes in markup are computed: its allow cannot be read");
          else if (key.toLowerCase() !== "allow") continue;
          else if (value.includes(COMPUTED)) at(node, "a frame's allow in markup is computed");
          else if (HELD.test(value)) at(node, `a frame in markup is given ${value}`);
        }
      }
    }
    ts.forEachChild(node, visit);
  };
  visit(file);
  if (made.length > 0) for (const [node, value, why] of sets) why ? at(node, why) : hold(node, value);
  return { made, bad };
}

/**
 * What `sources` ([name, text] pairs) say of frames: `makers`, the files that make one; `bad`, what is wrong with them;
 * `stale`, what `mentions` lists that is not there: a file that was not scanned, or words it no longer says.
 */
function scan(sources, mentions) {
  const makers = [];
  const bad = [];
  const stale = [];
  const unseen = new Set(mentions.keys());
  for (const [name, text] of sources) {
    unseen.delete(name);
    const words = mentions.get(name) ?? [];
    if (words.length === 0 && !/iframe/i.test(text)) continue;
    const found = frames(name, text);
    const rest = [...found.made];
    for (const said of words) {
      const at = rest.indexOf(said);
      if (at < 0) stale.push(`${name} does not say ${JSON.stringify(said)}`);
      else rest.splice(at, 1);
    }
    if (rest.length > 0) makers.push(name);
    bad.push(...found.bad);
  }
  for (const name of unseen) stale.push(`${name} was not scanned`);
  return { makers: makers.sort(), bad, stale };
}

test("no frame under src/ is given the microphone or the camera", () => {
  const sources = readdirSync(SRC, { recursive: true, withFileTypes: true }).filter((e) => e.isFile() && /\.[cm]?[jt]sx?$/.test(e.name));
  const paths = sources.map((e) => join(e.parentPath, e.name));
  const { makers, bad, stale } = scan(paths.map((path) => [relative(APP, path), readFileSync(path, "utf8")]), MENTIONS);
  assert.deepEqual(bad, []);
  assert.deepEqual(stale, [], "MENTIONS is the words that only name a frame, whole, and their files: update it");
  assert.deepEqual(makers, [...MAKERS].sort(), "MAKERS is the files that make a frame: add a new one, drop one that makes none");
});

test("a mention is its exact words in a file that is there; anything else there is a frame", () => {
  const mentions = new Map([["src/lint.ts", ["No <iframe> in a Page."]]]);
  const said = `const no = "No <iframe> in a Page.";`;
  const frame = `const f = document.createElement("iframe");`;
  const of = (...sources) => {
    const { makers, stale } = scan(sources, mentions);
    return { makers, stale };
  };
  const reworded = ['src/lint.ts does not say "No <iframe> in a Page."'];
  assert.deepEqual(of(["src/lint.ts", said], ["src/a.ts", "let a;"]), { makers: [], stale: [] });
  assert.deepEqual(of(["src/lint.ts", `${said} ${frame}`]), { makers: ["src/lint.ts"], stale: [] }, "a frame beside it");
  assert.deepEqual(of(["src/lint.ts", frame]), { makers: ["src/lint.ts"], stale: reworded }, "a frame in its place");
  assert.deepEqual(of(["src/lint.ts", `const no = "No <iframe> here.";`]), { makers: ["src/lint.ts"], stale: reworded }, "other words");
  assert.deepEqual(of(["src/lint.ts", "let a;"]), { makers: [], stale: reworded }, "no words left");
  assert.deepEqual(of(["src/a.ts", "let a;"]), { makers: [], stale: ["src/lint.ts was not scanned"] }, "the file deleted");
  assert.deepEqual(of(["src/lint.ts", said], ["src/a.ts", said]), { makers: ["src/a.ts"], stale: [] }, "the same words elsewhere");
});

test("the scan catches a frame given either, however it is written", () => {
  const made = `const f = document.createElement("iframe"); `;
  const refused = [
    `<iframe allow="microphone" />`,
    `<iframe allow="autoplay; Camera 'src'"></iframe>`,
    `<iframe allow={"clipboard-read; microphone *"} />`,
    "<iframe allow={`camera`} />",
    `<iframe attr:allow="microphone" />`,
    `<iframe allow={policy()} />`,
    `<iframe allow={on ? "camera" : ""} />`,
    `<iframe {...rest} />`,
    `<Dynamic component="iframe" allow="microphone" />`,
    `<Dynamic component={"iframe"} allow={policy} />`,
    `${made}f.setAttribute("allow", "microphone");`,
    `${made}f.setAttributeNS(null, "allow", "microphone");`,
    `${made}f["setAttribute"]("allow", policy);`,
    `${made}f.allow = "camera";`,
    `${made}f.allow = policy;`,
    `${made}f.allow += "; camera";`,
    `${made}f["allow"] = "camera";`,
    `${made}f["allow"] = policy;`,
    `${made}(f as HTMLIFrameElement).allow = policy;`,
    `${made}Object.assign(f, { src, allow: "camera" });`,
    `${made}Object.assign(f, { allow });`,
    `${made}Object.assign(f, { allow: "camera" } as any);`,
    `${made}Object.assign(f, ({ allow: "camera" }));`,
    `${made}Object.assign(f, on && { allow: "camera" });`,
    `${made}Object.assign(f, on ? { allow: "camera" } : {});`,
    `${made}Object.assign(f, { ...rest });`,
    `${made}Object.assign(f, { ...(on && { allow: "camera" }) });`,
    `${made}Object.assign(f, { ...(on ? rest : {}) });`,
    `${made}Object.assign(f, { get allow() { return "camera"; } });`,
    `${made}(Object as any)["assign"](f, { allow: "camera" });`,
    `${made}window.Object.assign(f, { allow: "camera" });`,
    `React.createElement("iframe", { "allow": "microphone" });`,
    `React.createElement("iframe", { ...rest });`,
    `createElement("iframe", { allow: "camera" });`,
    `createElement("iframe" as const, { allow: "camera" } satisfies Attrs);`,
    `el.innerHTML = '<iframe src="x" allow="microphone"></iframe>';`,
    "el.innerHTML = `<iframe src='${src}' allow='autoplay; camera'></iframe>`;",
    'el.innerHTML = `<iframe allow="${policy}"></iframe>`;',
    "el.innerHTML = `<iframe allow=${policy}></iframe>`;",
    'el.innerHTML = `<iframe src="x" ${attrs}></iframe>`;',
    `el.innerHTML = '<iframe allow="' + policy + '"></iframe>';`,
    `el.innerHTML = '<iframe src="' + src + '" allow="camera"></iframe>';`,
    `el.innerHTML = ("<iframe allow='" as string) + policy + "'>";`,
    `el.innerHTML = (("<iframe allow='" + policy) as string)! + "'>";`,
    `el.innerHTML = "<iframe " + ("allow='camera'" satisfies string) + ">";`,
    "el.innerHTML = `<iframe ${\"allow='camera'\" as const}>`;",
    `el.innerHTML = '<iframe title="a > b" allow="camera"></iframe>';`,
    `el.innerHTML = "<IFRAME ALLOW=\\"camera\\">";`,
    'el.innerHTML = `<div>${on ? `<iframe allow="camera">` : ""}</div>`;',
    `el.innerHTML = '<iframe src="x"></iframe>'; el.firstChild.allow = policy;`,
  ];
  for (const text of refused) assert.equal(frames("x.tsx", text).bad.length, 1, `${text}\n${frames("x.tsx", text).bad.join("\n")}`);
  assert.equal(frames("x.mts", `${made}f["allow"] = <string>policy;`).bad.length, 1, "a .mts file, read as TypeScript");
  const fine = [
    `<iframe src="x" />`,
    `<iframe allow="autoplay; clipboard-read; clipboard-write" />`,
    `<Dynamic component="iframe" allow="autoplay" />`,
    `<Dynamic component="video" allow="microphone" />`,
    `${made}f.setAttribute("allow", "");`,
    `${made}f["allow"] = "autoplay";`,
    `${made}Object.assign(f, { src: "x", allow: "autoplay" });`,
    `${made}Object.assign(f, on && { allow: "autoplay" as const }, { ...{ src: "x" }, ...(on && { title: "y" }) });`,
    `${made}store.assign({ allow: policy });`,
    `${made}this.store.assign({ ...rest });`,
    `${made}const allow = f.allow === "camera";`,
    `createElement("iframe", { allow: "autoplay" });`,
    `createElement("video", { allow: "camera" });`,
    'el.innerHTML = `<iframe src="${src}" title="${a > b}" allow="autoplay"></iframe>`;',
    `el.innerHTML = '<iframe src="x"></iframe><p allow="camera">';`,
    `el.innerHTML = ("<iframe allow='" as string) + ("autoplay" as const) + "'>";`,
    `const no = "No <iframe>, <object> or microphone in a Page.";`,
    `<video allow="microphone" />`,
    `o.allow = x;`,
    `Object.assign(o, { allow });`,
  ];
  for (const text of fine) assert.deepEqual(frames("x.tsx", text).bad, [], text);
});
