// The rules held to a screen (`.s10h`, `.s10e`, `.s10g`) or to a card in a thread (`.th .ask`), as tools/boards.py writes
// them into screens.css and ask.css.
//
// They were `S:where(R, R *)`. Nothing in that says `R` must be an ancestor, so a browser tried ~2,800 of them against
// every element of every thread that shared a class with a board. `hold()` writes the same match as plain selectors with
// `R` an ancestor of its own, which is thrown out before any matching. Here: the sheets are as it writes them, nothing
// of the old form is left, each selector weighs what it did, and old and new match the same elements (random trees,
// with a matcher of this file's own). Also the three facts of the app that `hold()` leans on.

import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { splitList } from "./css-selectors.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const TOOL = join(APP, "tools/boards.py");
const SHEETS = ["ask.css", "screens.css"].map((n) => join(APP, "src/design", n));
const run = (...args) => spawnSync("python3", ["-I", TOOL, ...args], { encoding: "utf8", maxBuffer: 1 << 26 });
const bare = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "");

/** `sels` in the old form, one a rule, as `--rescope` writes them: the selectors each became. */
function rescoped(sels) {
  const dir = mkdtempSync(join(tmpdir(), "boards-scope-"));
  try {
    const file = join(dir, "probe.css");
    writeFileSync(file, `@scope (.bd) {\n${sels.map((s) => `${s}{top:0}`).join("\n")}\n}\n`);
    const got = run("--rescope", file);
    assert.equal(got.status, 0, got.stderr);
    const lines = readFileSync(file, "utf8").trim().split("\n").slice(1, -1);
    assert.equal(lines.length, sels.length);
    return lines.map((l) => splitList(l.replace(/\{top:0\}$/, "")));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

// ---- A matcher and a weight of this file's own: tags, classes, attributes, the pseudo-classes below, four combinators ----

/** One complex selector: `[{ comb, parts }]`, the subject last. */
function parse(sel) {
  const out = [];
  let i = 0, comb = "", parts = [];
  const close = (at) => { let d = 0; for (let k = at; k < sel.length; k++) { if (sel[k] === "(") d++; else if (sel[k] === ")" && !--d) return k; } throw new Error(sel); };
  while (i < sel.length) {
    const rest = sel.slice(i);
    let m;
    if ((m = rest.match(/^\s*([>+~])\s*|^\s+/))) { if (parts.length || out.length) out.push({ comb, parts }); comb = m[1] ?? " "; parts = []; i += m[0].length; continue; }
    if ((m = rest.match(/^\*/))) parts.push({ any: true });
    else if ((m = rest.match(/^\.([\w-]+)/))) parts.push({ cls: m[1] });
    else if ((m = rest.match(/^\[([\w-]+)(?:=["']?([^\]"']*)["']?)?\]/))) parts.push({ attr: m[1], value: m[2] });
    else if ((m = rest.match(/^:([\w-]+)\(/))) {
      const end = close(i + m[0].length - 1);
      parts.push({ fn: m[1], list: splitList(sel.slice(i + m[0].length, end)).map(parse) });
      i = end + 1;
      continue;
    } else if ((m = rest.match(/^:([\w-]+)/))) parts.push({ state: m[1] });
    else if ((m = rest.match(/^[a-z][\w-]*/))) parts.push({ tag: m[0] });
    else throw new Error(`not read: ${rest} in ${sel}`);
    i += m[0].length;
  }
  out.push({ comb, parts });
  return out;
}
const kids = (el) => el.kids;
const under = (el) => el.kids.flatMap((k) => [k, ...under(k)]);
const simple = (p, el) => {
  if (p.any) return true;
  if (p.cls) return el.cls.has(p.cls);
  if (p.tag) return el.tag === p.tag;
  if (p.attr) return p.attr in el.attrs && (p.value === undefined || el.attrs[p.attr] === p.value);
  if (p.fn === "is" || p.fn === "where") return p.list.some((s) => matches(s, el));
  if (p.fn === "not") return !p.list.some((s) => matches(s, el));
  if (p.fn === "has") return p.list.some((s) => (s[0].comb === ">" ? kids(el) : under(el)).some((k) => matches(s, k, el)));
  if (p.state === "first-child") return !el.parent || el.parent.kids[0] === el;
  if (p.state === "last-child") return !el.parent || el.parent.kids.at(-1) === el;
  if (p.state === "only-child") return !el.parent || el.parent.kids.length === 1;
  if (p.state) return el.states.has(p.state);
  throw new Error(JSON.stringify(p));
};
/** Whether `el` is what `sel` selects; `top`: for `:has()`, the element its first combinator starts from. */
function matches(sel, el, top, n = sel.length - 1) {
  if (!sel[n].parts.every((p) => simple(p, el))) return false;
  const { comb } = sel[n];
  if (n === 0) return !top || (comb === ">" ? el.parent === top : true);
  const before = el.parent ? el.parent.kids.slice(0, el.parent.kids.indexOf(el)) : [];
  if (comb === ">") return !!el.parent && matches(sel, el.parent, top, n - 1);
  if (comb === "+") return before.length > 0 && matches(sel, before.at(-1), top, n - 1);
  if (comb === "~") return before.some((b) => matches(sel, b, top, n - 1));
  for (let p = el.parent; p; p = p.parent) if (matches(sel, p, top, n - 1)) return true;
  return false;
}
/** A selector's weight, `[ids, classes, tags]`. */
function weight(sel) {
  const w = [0, 0, 0];
  const add = (x) => x.forEach((v, k) => (w[k] += v));
  const most = (list) => list.map(weight).sort((a, b) => b[0] - a[0] || b[1] - a[1] || b[2] - a[2])[0];
  for (const { parts } of sel) for (const p of parts) {
    if (p.tag) w[2]++;
    else if (p.cls || p.attr || p.state) w[1]++;
    else if (p.fn && p.fn !== "where") add(["is", "not", "has"].includes(p.fn) ? most(p.list) : [0, 1, 0]);
  }
  return w;
}

test("the sheets are as tools/boards.py holds a rule to its screen, and writing them again changes nothing", () => {
  const got = run("--check");
  assert.equal(got.status, 0, got.stderr.split("\n").slice(0, 20).join("\n"));
  const dir = mkdtempSync(join(tmpdir(), "boards-scope-"));
  try {
    for (const sheet of SHEETS) {
      const copy = join(dir, "copy.css");
      writeFileSync(copy, readFileSync(sheet));
      assert.equal(run("--rescope", copy).status, 0);
      assert.equal(readFileSync(copy, "utf8"), readFileSync(sheet, "utf8"), relative(APP, sheet));
    }
    // The check itself: the old form, a rule held to nothing, and a place left out are each refused.
    for (const bad of [".l1:where(.s10e, .s10e *){top:0}", ".l1{top:0}", ":where(.s10e) .l1{top:0}", ":where(.s10e) .a .b,.a .b:where(.s10e){top:0}", ":where(.s10e) .a>i:has(.b),.a:where(.s10e)>i:has(.b){top:0}"]) {
      const probe = join(dir, "probe.css");
      writeFileSync(probe, `@scope (.bd) {\n${bad}\n}\n`);
      assert.equal(run("--check", probe).status, 1, bad);
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("no root is asked for with a star: `:where(R, R *)` is in neither sheet", () => {
  for (const sheet of SHEETS) {
    const css = bare(readFileSync(sheet, "utf8"));
    assert.deepEqual(css.match(/:(?:where|is)\((?:\.s\d+[a-z]|\.th \.ask)(?:,[^()]*| \*)\)/g) ?? [], [], relative(APP, sheet));
    assert.ok((css.match(/:where\((?:\.s10[a-z]|\.th \.ask)\)/g) ?? []).length > 1000, "the rules are still held");
  }
});

// Every shape of selector the two sheets hold, over a small vocabulary so that random trees meet it often.
const SHAPES = [
  "S", ".a", ".a.b", "*", "i", "[x]", ".a:hover", ".a:first-child", ":first-child", ":is(.a,i)", ":where(i,div)", ":is(i,[x=k])[hidden]", ".a:not(.b)", ".a:has(>.b)",
  ".a .b", ".a>.b", ".a+.b", ".a~.b", ".a i", ".a>*", ".a+*", "i .a", "[x]>.a", ".a .b .c", ".a .b>.c", ".a>.b .c", ".a>.b>.c", ".a .b+.c", ".a+.b .c", ".a .b .c>i",
  ".a:hover .b", ".a:has(>.b) .c", ".a .b:has(.c)>i", ".a :is(.b,.c)", ".a :is(i,[x=k])", ".a :is(i,[x=k]):hover", ".a i:not([x])", ".a .b :first-child", ".a .b :where(i,.c)", ".a .b [x]", ".a .b div", ".a:not(.phn *) .b .c",
  ".scr .a", ".phn .a .b", ".phn .a .b .c", ".scr.phn .a>.b", ".phn>.a", ".phn>.a .b", ".phn>.a .b .c", ":where(.scr) i", ":where(.scr) :where(i,div)", ":is(.phn,.a) .b", ":is(.phn,.a) .b .c", ".scr:not(.phn) .a.s10e:has(.b) .c", ".scr:is(.phn,.b) .a+.b", ".scr *", "article", "article .b", "article>.b .c", "div.a .b .c",
  ".a i:has(.b)", ".a>i:has(.b)", ".a i:not(:has(.b,.c))", ".a>:not(:has(.b))", ":is(.c,.a>div:has(>.b))", ".a>div:has(.b) .c", ".a .b>div:has(.c)", ":is(.a,.b)>i:has(.c)", ".phn .a>div:has(.b)",
].filter((s) => s !== "S");

test("a rule held as hold() writes it weighs the same and matches the same elements as `S:where(R, R *)`", () => {
  let seed = 7;
  const rnd = (n) => ((seed = (seed * 1103515245 + 12345) & 0x7fffffff) >> 8) % n;
  for (const [root, one] of [[".s10e", ["s10e"]], [".th .ask", ["ask"]]]) {
    const old = SHAPES.map((s) => `${s}:where(${root}, ${root} *)`);
    const now = rescoped(old);
    const pairs = SHAPES.map((s, k) => ({ s, old: parse(old[k]), now: now[k].map(parse), text: now[k] }));
    for (const p of pairs) for (const [k, n] of p.now.entries()) assert.deepEqual(weight(n), weight(p.old), `${p.s} -> ${p.text[k]}`);
    const node = (parent, tag, cls) => { const el = { parent, tag, cls: new Set(cls), attrs: {}, states: new Set(), kids: [] }; parent?.kids.push(el); return el; };
    let met = 0;
    for (let t = 0; t < 500; t++) {
      // As the app is: the frame outside every root, a root a <div> or an <article>.
      const frame = node(node(null, "div", ["bd"]), "div", ["scr", ...(rnd(2) ? ["phn"] : []), ...(rnd(3) ? [] : ["b"])]);
      const all = [];
      const grow = (parent, depth) => {
        for (let n = 1 + rnd(3); n--; ) {
          const tag = ["div", "i", "article"][rnd(3)];
          const cls = ["a", "b", "c", "th"].filter(() => !rnd(3));
          if (tag !== "i" && !rnd(4)) cls.push(...one);
          const el = node(parent, tag, cls);
          if (!rnd(3)) el.attrs.x = rnd(2) ? "k" : "";
          if (!rnd(6)) el.attrs.hidden = "";
          if (!rnd(3)) el.states.add("hover");
          all.push(el);
          if (depth) grow(el, depth - 1);
        }
      };
      grow(frame, 3);
      for (const p of pairs) for (const el of all) {
        const was = matches(p.old, el), is = p.now.some((n) => matches(n, el));
        if (was) met++;
        if (was !== is) assert.fail(`${p.s} held to ${root}: ${was ? "lost" : "new"} on <${el.tag} class="${[...el.cls].join(" ")}"> by ${p.text.join(" , ")}`);
      }
    }
    assert.ok(met > 5000, `the trees meet the rules: ${met}`);
  }
});

test("no `:has()` is asked of an element before its parent is", () => {
  assert.deepEqual(rescoped([".stk>:not(:has(.phn)):where(.s10e, .s10e *)", ":is(.acts,.mtp>div:has(>.btn)):where(.s10e, .s10e *)", ".go li:has(.seg):where(.s10e, .s10e *)", ".ask:has(.btn):where(.s10e, .s10e *)"]), [
    [":where(.s10e) .stk>:where(.stk>*):not(:has(.phn))", ".stk:where(.s10e)>:where(.stk>*):not(:has(.phn))", ".stk>:where(.stk>*):not(:has(.phn)):where(.s10e)"],
    [":where(.s10e) :is(.acts,.mtp>div:where(.mtp>*):has(>.btn))", ":is(.acts,.mtp>div:where(.mtp>*):has(>.btn)):where(.s10e)"],
    [":where(.s10e) .go li:where(.go *):has(.seg)", ".go:where(.s10e) li:where(.go *):has(.seg)", ".go :where(.s10e) li:where(.go *):has(.seg)"],
    [":where(.s10e) .ask:has(.btn)", ".ask:has(.btn):where(.s10e)"],
  ]);
  for (const sheet of SHEETS) {
    const css = bare(readFileSync(sheet, "utf8"));
    assert.deepEqual(css.match(/[ >](?:[a-z][a-z0-9]*)?(?::not\()?:has\([^{]*/g) ?? [], [], relative(APP, sheet));
  }
});

test("a pseudo-element stays last, and a rule nested in a held one is held by it", () => {
  assert.deepEqual(rescoped([".a:where(.s10h, .s10h *)::before", ".scr :where(.s10h, .s10h *)::selection", ".a .b .c:where(.s10h, .s10h *):after"]), [
    [":where(.s10h) .a::before", ".a:where(.s10h)::before"],
    [".scr :where(.s10h) *::selection", ".scr :where(.s10h)::selection"],
    [":where(.s10h) .c:is(.a .b :where(.c)):after", ".a .b .c:where(.s10h):after"],
  ]);
  const nested = ".pz-d [data-gutter]:where(.th .ask, .th .ask *){top:0;& i:where(.th .ask, .th .ask *){top:1px}&:where(.th .ask, .th .ask *):before{top:2px}}";
  const dir = mkdtempSync(join(tmpdir(), "boards-scope-"));
  try {
    const file = join(dir, "nested.css");
    writeFileSync(file, nested);
    assert.equal(run("--rescope", file).status, 0);
    assert.equal(readFileSync(file, "utf8"), ":where(.th .ask) .pz-d [data-gutter]{top:0;& i{top:1px}&:before{top:2px}}");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("a pull of the boards writes held rules the same way, and no `::selection` for every element", () => {
  const dir = mkdtempSync(join(tmpdir(), "boards-pull-"));
  try {
    // The tool writes beside itself (../src/design): a copy of it, and boards made up for it.
    const boards = join(dir, "publish");
    for (const d of [boards, join(dir, "tools")]) mkdirSync(d);
    copyFileSync(TOOL, join(dir, "tools/boards.py"));
    const css = ":root{--text:#111}\n.scr{--tap:32px}\n.scr ::selection{background:var(--text)}\n.bd .l1{top:0}\n.go li:has(.seg){top:1px}\n@media (pointer:coarse){.a .b::before{top:2px}}\n/* ================= round 21 (brief-r21-picker.md) */\n.pk{top:3px}\n/* round 27 on board 9c */\n";
    for (const n of ["9a", "9b", "9c", "10e", "10f", "10g", "10h", "14a", "16a"]) writeFileSync(join(boards, `board${n}.built.html`), `<style>${css}</style><svg width="0" height="0"><symbol id="i-${n}"></symbol></svg>`);
    const got = spawnSync("python3", ["-I", join(dir, "tools/boards.py"), boards], { encoding: "utf8" });
    assert.equal(got.status, 0, got.stderr);
    const out = (n) => readFileSync(join(dir, "src/design", n), "utf8");
    for (const n of ["board9a.css", "board9c.css"]) {
      assert.doesNotMatch(out(n), /::selection/, n);
      assert.match(out(n), /\n\.l1\{top:0\}\n/, `${n} keeps the rest`);
    }
    for (const [n, root] of [["ask.css", ".th .ask"], ["screens.css", ".s10e"]]) {
      const s = out(n);
      assert.match(s, /^[^\n]*\n@scope \(\.bd\) \{\n/, `${n}: in the scope its rules win by`);
      for (const rule of [`.scr :where(${root}) *::selection,.scr :where(${root})::selection{`, `:where(${root}) .l1,.l1:where(${root}){top:0}`, `:where(${root}) .go li:where(.go *):has(.seg),`, `@media (pointer:coarse){:where(${root}) .b:is(.a :where(.b))::before,.a .b:where(${root})::before{top:2px}}`]) assert.ok(s.includes(rule), `${n}: ${rule}`);
    }
    const check = run("--check", join(dir, "src/design/ask.css"), join(dir, "src/design/screens.css"));
    assert.equal(check.status, 0, check.stderr);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("what hold() leans on: a root is a <div> or an <article>, and the frame and a diff's box are never one, and none is in a diff's box", () => {
  const files = [];
  const walk = (dir) => { for (const n of readdirSync(dir)) { const p = join(dir, n); if (statSync(p).isDirectory()) walk(p); else if (/\.tsx?$/.test(n)) files.push(p); } };
  walk(join(APP, "src"));
  let roots = 0;
  for (const p of files) {
    const src = readFileSync(p, "utf8");
    // Every opening tag whose class names a root, `class="…"`, `class={…}` or `class={{ …: true }}`.
    for (const m of src.matchAll(/<([A-Za-z][\w.]*)\b((?:(?!<[A-Za-z/])[\s\S]){0,400}?)\bclass=("[^"]*"|\{\{[^}]*\}\}|\{`[^`]*`\}|\{[^}]*\})/g)) {
      const names = new Set(m[3].match(/[A-Za-z][\w-]*/g) ?? []);
      const root = [...names].find((n) => /^s10[heg]$/.test(n)) ?? (names.has("ask") && !/^\{[^{`]*\}$/.test(m[3]) ? "ask" : null);
      if (!root) continue;
      roots++;
      const at = `${relative(APP, p)}: <${m[1]} class=${m[3].slice(0, 80)}>`;
      assert.match(m[1], /^(div|article)$/, at);
      for (const never of ["bd", "scr", "pd", "app", "r27", "phn", "gate", "pz-d"]) assert.ok(!names.has(never), `.${never} on a root: ${at}`);
    }
  }
  assert.ok(roots >= 18, `the roots are found: ${roots}`);
  // A diff's box is drawn by these alone, each round code and its notes: no card and no screen is ever put in one.
  const boxes = files.filter((p) => /["'`]pz-d\b/.test(readFileSync(p, "utf8"))).map((p) => relative(join(APP, "src"), p)).sort();
  assert.deepEqual(boxes, ["deliverables/adapters/CodeAndDocsAdapter.tsx", "md/Code.tsx", "thread/Changes.tsx"]);
  for (const p of boxes) assert.doesNotMatch(readFileSync(join(APP, "src", p), "utf8"), /\bAskCard\b|\bQuestions\b|class="[^"]*\b(?:ask|s10[a-z])\b/, p);
  // The frame is drawn by the app's shell and the pages before it, never by a screen.
  const frames = files.filter((p) => /class=(?:"|\{\{ ?)(?:scr|bd)\b/.test(readFileSync(p, "utf8"))).map((p) => relative(join(APP, "src"), p)).sort();
  assert.deepEqual(frames, ["App.tsx", "home/SignIn.tsx", "onboarding/flow/Choosing.tsx", "shell/InitialSync.tsx"]);
});
