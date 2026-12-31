#!/usr/bin/env node
// The web app's browser-free unit test files: every test/*.test.mjs, and every
// src/**/*.test.mjs no file in test/ imports (which runs it), whose code drives
// no browser and starts no pill-hub, one path from the app's folder per line
// (sorted), for CI's "Web app unit tests (no browser)" step. The rest run in
// `npm test`, where Chrome and a built hub are.
//
// A file is read as code, not as text: comments are dropped, and a string,
// template or regex literal is a value, never a word to match. So a file that
// only names layout-lint, browser.mjs or a *-shots.mjs in a comment, an
// assertion's message, a regex, or a readFileSync() of its source stays here.
// It leaves only when its code needs one:
//   - it imports (`import … from`, `export … from`, `import(…)`) a browser or
//     hub helper — browser.mjs / *-browser.mjs, shots.mjs / *-shots.mjs,
//     controls.mjs, layout-lint.mjs, deliverables-(inline-)seed.mjs,
//     demo/run.mjs — or a local module that (transitively) does;
//   - it reads process.env.CHROME / HUB / PILL_HUB (also `process.env["…"]`
//     and `const { CHROME } = process.env`);
//   - a one-word literal (a path or a flag, not a title or a message) outside
//     an assertion or source inspection names target/{release,debug}/pill-hub,
//     demo/run.mjs or --headless;
//   - it runs, through node:child_process (spawn*, exec*, fork: imported by
//     name, as a default or `* as` namespace, `{ default: cp }` / `default as
//     cp`, destructured from such a namespace, require()d, createRequire()d,
//     import()ed or promisify()d), Chrome or Chromium, a pill-hub, or node on
//     layout-lint.mjs or a *-shots.mjs, or passes --headless. Only the
//     command (or node's script, past node's own flags and their values) is
//     matched, by its exact name: a local helper called spawn(), a method
//     (`db.exec(…)`, `/re/.exec(…)`), or a git call on a path that says
//     "Chrome", runs nothing. A command string (exec()/execSync()'s, any other
//     command with a space in it, or a shell's `-c` argument, also `-ec`,
//     `-eo pipefail -c`; zsh's `-O` takes no value) is read as shell: split,
//     outside quotes, into commands at `&&`, `||`, `;`, `|`, `&`, newlines and
//     subshell parens (`<(…)` / `>(…)`'s too), and into words at whitespace
//     and redirections (`>`, `2>&1`, `&>`, `<`: dropped with their targets),
//     with quotes and backslashes undone; `$((…))`, `((…))`, `for ((…))` and
//     `for((…))` are arithmetic (their `$(…)` and `` `…` `` command strings,
//     as are those in `"…"` and bare backticks, a `case` pattern's `)` no end
//     of one), a `((…))` or `[[ … ]]` (its `&&`, `||`, `( … )` groups and
//     newlines its own, as are an `=~` regex's `|` and `( … )`, glued to
//     the `=~` too; its `$(…)`, `<(…)` and `>(…)` command strings) in a
//     command's place a command of its own (never `for [[`, nor a `case`
//     pattern's `[[)`), and a `#` that starts a word a comment to the end
//     of its line. A heredoc's body (`<<EOF` / `<<-EOF`, the lines up to
//     its delimiter line) is text, unless a shell with no `-c`
//     and no script reads it (or a `<<<` here-string) on stdin: then it is a
//     command string; and an unquoted delimiter's body's `$(…)` and `` `…` ``
//     are command strings, whatever reads it (the delimiter itself runs
//     nothing). Each command is read past leading reserved words (`do`,
//     `then`, `if !`, `{`, `coproc`, `time -p -- !`, …), `VAR=value`, `env` (an
//     `env -S` string split into words in its place, ahead of the words after
//     it, as env does), `nohup`, `exec`, `time`, `timeout` and `xvfb-run`
//     (also by path, with their flags), a nested `sh -c "…"` read in turn. A
//     template's `${process.execPath}` (argv0, argv[0]) is node. fork() runs
//     node on its module: that module is the script.
//
// Usage, from pill/client/app (it prints paths relative to it):
//   node tools/list-unit-tests.mjs [--explain] [--excluded]
//   --explain   also print, to stderr, why each excluded file is excluded
//   --excluded  print the excluded files instead
// Exits 1 if no browser-free test file is found.
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { basename, dirname, join, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { runDirectly } from "./run-directly.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");

const KEYWORDS_BEFORE_EXPR = new Set([
  "return", "typeof", "instanceof", "in", "of", "new", "delete", "void", "throw",
  "case", "do", "else", "yield", "await", "export", "default", "extends",
]);

/**
 * Lex JavaScript source into code with every comment removed and every literal
 * (string, template chunk, regex) swapped for a placeholder: `"@L<n>@"` for a
 * string or template chunk, `/@R<n>@/` for a regex. `literals[n]` is its raw
 * text (without the quotes). Template `${…}` expressions stay code.
 * @param {string} src
 * @returns {{ code: string, literals: { kind: "string" | "template" | "regex", value: string }[] }}
 */
export function lex(src) {
  const literals = [];
  let out = "";
  let i = 0;
  const n = src.length;
  // The last token in code (one word, or one punctuator), to tell a regex from a division.
  let last = "";
  // Whether the next word character continues the word `last` holds.
  let inWord = false;
  if (src.startsWith("#!")) {
    while (i < n && src[i] !== "\n") i++;
  }
  const lit = (kind, value) => {
    literals.push({ kind, value });
    return literals.length - 1;
  };
  const regexAllowed = () => {
    if (last === "") return true;
    if (/^[\w$]+$/.test(last)) return KEYWORDS_BEFORE_EXPR.has(last);
    return !/^[)\]}"`]$/.test(last) && last !== "/re/";
  };
  // Stack of brace depths, one per open template `${`.
  const templates = [];
  let depth = 0;

  const readTemplate = () => {
    // At the char after a backtick (or after the `}` closing a `${`).
    let chunk = "";
    while (i < n) {
      const c = src[i];
      if (c === "\\") {
        chunk += src.slice(i, i + 2);
        i += 2;
        continue;
      }
      if (c === "`") {
        out += `"@L${lit("template", chunk)}@"\``;
        i++;
        last = "`";
        inWord = false;
        return;
      }
      if (c === "$" && src[i + 1] === "{") {
        out += `"@L${lit("template", chunk)}@"\${`;
        i += 2;
        templates.push(depth);
        depth++;
        last = "{";
        inWord = false;
        return;
      }
      chunk += c;
      i++;
    }
    out += `"@L${lit("template", chunk)}@"`;
  };

  while (i < n) {
    const c = src[i];
    const d = src[i + 1];
    if (c === "/" && d === "/") {
      while (i < n && src[i] !== "\n") i++;
      inWord = false;
      continue;
    }
    if (c === "/" && d === "*") {
      const end = src.indexOf("*/", i + 2);
      const stop = end < 0 ? n : end + 2;
      out += src.slice(i, stop).includes("\n") ? "\n" : " ";
      i = stop;
      inWord = false;
      continue;
    }
    if (c === "'" || c === '"') {
      let j = i + 1;
      let value = "";
      while (j < n && src[j] !== c && src[j] !== "\n") {
        if (src[j] === "\\") {
          value += src.slice(j, j + 2);
          j += 2;
          continue;
        }
        value += src[j];
        j++;
      }
      out += `"@L${lit("string", value)}@"`;
      i = j + 1;
      last = '"';
      inWord = false;
      continue;
    }
    if (c === "`") {
      out += "`";
      i++;
      readTemplate();
      continue;
    }
    if (c === "/" && regexAllowed()) {
      let j = i + 1;
      let inClass = false;
      let body = "";
      let closed = false;
      while (j < n && src[j] !== "\n") {
        const r = src[j];
        if (r === "\\") {
          body += src.slice(j, j + 2);
          j += 2;
          continue;
        }
        if (r === "[") inClass = true;
        else if (r === "]") inClass = false;
        else if (r === "/" && !inClass) {
          closed = true;
          break;
        }
        body += r;
        j++;
      }
      if (closed) {
        j++;
        while (j < n && /[a-z]/i.test(src[j])) j++;
        out += `/@R${lit("regex", body)}@/`;
        i = j;
        last = "/re/";
        inWord = false;
        continue;
      }
      // No closing slash on its line: not a regex after all, but a division.
    }
    if (c === "{") depth++;
    if (c === "}") {
      if (templates.length && templates[templates.length - 1] === depth - 1) {
        templates.pop();
        depth--;
        out += "}";
        i++;
        readTemplate();
        continue;
      }
      depth--;
    }
    out += c;
    i++;
    if (/\s/.test(c)) {
      inWord = false;
    } else if (/[\w$]/.test(c)) {
      last = inWord ? last + c : c;
      inWord = true;
    } else {
      last = c;
      inWord = false;
    }
  }
  return { code: out, literals };
}

const PLACEHOLDER = /"@L(\d+)@"/g;

// Helpers whose import means a browser or a hub: by base name.
const HELPER_NAMES = [
  /^browser\.mjs$/,
  /-browser\.mjs$/,
  /^shots\.mjs$/,
  /-shots\.mjs$/,
  /^controls\.mjs$/,
  /^layout-lint\.mjs$/,
  /^deliverables-seed\.mjs$/,
  /^deliverables-inline-seed\.mjs$/,
];

/** Whether an import specifier names a browser or hub helper. */
export function isHelperSpecifier(spec) {
  const clean = spec.replace(/[?#].*$/, "");
  if (/(^|\/)demo\/run\.mjs$/.test(clean)) return true;
  const name = clean.split("/").pop();
  return HELPER_NAMES.some((re) => re.test(name));
}

// Calls whose literal arguments are looked at, never run: assertions and source inspection.
const INSPECTING = /^(?:assert(?:\.\w+)*|expect|t\.assert(?:\.\w+)*|.*\.(?:includes|match|matchAll|doesNotMatch|indexOf|lastIndexOf|startsWith|endsWith|test|search|split|replace|replaceAll)|(?:fs\.)?readFile(?:Sync)?)$/;
// node:child_process's functions that run a command.
const CHILD_PROCESS_RUNS = new Set(["spawn", "spawnSync", "execFile", "execFileSync", "exec", "execSync", "fork"]);

// Literal text that, run, means a hub or a browser of its own.
const HUB_OR_BROWSER_LITERAL = /target\/(?:release|debug)\/pill-hub\b|(?:^|[^\w-])demo\/run\.mjs\b|--headless\b/;
// A command, by its base name, that is a browser or a hub.
const BROWSER_OR_HUB_COMMAND = /^(?:chrome|chromium|chromium-browser|google-chrome(?:-stable|-beta|-unstable)?|chrome-headless-shell|headless_shell|pill-hub)(?:\.exe)?$/i;
// A script node runs, by its base name, that drives a browser.
const BROWSER_SCRIPT = /^(?:layout-lint|shots|[\w.-]+-shots)\.mjs$/;
// A command, by its base name, that is node.
const NODE_COMMAND = /^node(?:\.exe)?$/i;
// node itself as a command, in code: process.execPath, process.argv0, process.argv[0].
const NODE_IN_CODE = /^process\s*\.\s*(?:execPath|argv0|argv\s*\[\s*0\s*\])$/;
// A command, by its base name, that is a shell (its `-c` argument is a command string).
const SHELL_COMMAND = /^(?:sh|bash|zsh|dash)(?:\.exe)?$/i;
// node's flags that take their value as the next argument (`--require x`, not `--require=x`).
const NODE_VALUE_FLAGS = new Set([
  "-r", "--require", "--import", "--loader", "--experimental-loader", "-C", "--conditions",
  "--env-file", "--env-file-if-exists", "--input-type", "--redirect-warnings", "--title",
  "--diagnostic-dir", "--cpu-prof-dir", "--heap-prof-dir", "--test-reporter",
  "--test-reporter-destination", "--test-name-pattern", "--test-skip-pattern", "--test-shard",
  "--disable-warning", "--test-concurrency", "--test-timeout", "--watch-path", "--inspect-port",
  "--allow-fs-read", "--allow-fs-write", "--unhandled-rejections", "--dns-result-order",
  "--experimental-default-type", "--localstorage-file", "--test-coverage-include",
  "--test-coverage-exclude", "--test-isolation", "--report-dir",
]);
// node's flags whose value is code to run, not a script: no script follows.
const NODE_EVAL_FLAG = /^(?:--eval|--print)(?:=|$)|^-(?:e|p|pe|ep)$/;
// Collection calls whose callback only computes a value for the call around them.
const PREDICATE = /\.(?:every|some|filter|find|findIndex|map|flatMap)$/;

// The callee before a `(`: a dotted name, with a leading `.` / `?.` when its receiver is no
// name (`/re/.exec`, `f().exec`, `xs[0].every`), never the last dot of a spread (`...f`).
const CALLEE = /((?:(?<!\.)\??\.\s*)?(?:[\w$]+\s*\??\.\s*)*[\w$]+)\s*$/;
// A `(` that opens a control-flow head: the `{` after its `)` is a block, not a function body.
const CONTROL_PAREN = /(?:^|[^\w$.])(?:if|for(?:\s+await)?|while|switch|with|catch)\s*$/;

/**
 * Every call in lexed `code` (callee, the spans of its arguments) and, for each
 * placeholder, the callees of the calls it sits inside (innermost last). A
 * function body (`=> {`, `) {`) starts afresh: a string inside a callback, such
 * as `t.test("…", () => { … })`'s or `assert.rejects(async () => { … })`'s, is
 * that body's, not an argument the outer call inspects. Except a collection
 * predicate's (`.every`, `.some`, `.filter`, `.find`, `.findIndex`, `.map`,
 * `.flatMap`): its body only computes the value the call around it gets, so in
 * `assert.ok(files.every((f) => { return f !== "…"; }))` the string is still the
 * assertion's. On its own (`files.every((f) => { … })`) nothing inspects it.
 * A control-flow block (`if (…) {`, `for (…) {`, `while`, `switch`, `with`,
 * `catch`) is no function body: it runs in the body around it.
 *
 * A callee is the dotted name before `(` (`a.b?.c` as `a.b.c`); a member call on
 * a receiver that is no name (`/re/.exec(…)`, `f().exec(…)`, `xs[0].every(…)`,
 * `[…].every(…)`) keeps its leading dot (`.exec`, `.every`), so it is never read
 * as a bare call of the same name. `...f(…)` (spread) is `f`.
 * @param {string} code
 */
function scanCalls(code) {
  const contexts = new Map();
  const calls = [];
  const stack = [];
  // The last `(` frame closed: a `{` right after its `)` opens its block.
  let closed = null;
  const callees = () => {
    const out = [];
    for (let k = stack.length - 1; k >= 0; k--) {
      const f = stack[k];
      if (f.type === "{" && f.body) {
        const under = stack[k - 1];
        if (under && under.type === "(" && PREDICATE.test(under.callee)) continue;
        break;
      }
      if (f.type === "(") out.unshift(f.callee);
    }
    return out;
  };
  for (let i = 0; i < code.length; i++) {
    const c = code[i];
    if (c === "(") {
      const before = code.slice(Math.max(0, i - 200), i);
      const m = CALLEE.exec(before);
      const callee = m ? m[1].replace(/\s+/g, "").replace(/\?\./g, ".") : "";
      stack.push({ type: "(", callee, from: i + 1, args: [], control: CONTROL_PAREN.test(before) });
    } else if (c === "[") {
      stack.push({ type: "[" });
    } else if (c === "{") {
      const before = code.slice(Math.max(0, i - 40), i);
      const afterControl = /\)\s*$/.test(before) && closed !== null && closed.control;
      stack.push({ type: "{", body: /(?:=>|\))\s*$/.test(before) && !afterControl });
    } else if (c === "," && stack.length && stack[stack.length - 1].type === "(") {
      const f = stack[stack.length - 1];
      f.args.push([f.from, i]);
      f.from = i + 1;
    } else if (c === ")" || c === "]" || c === "}") {
      const want = c === ")" ? "(" : c === "]" ? "[" : "{";
      while (stack.length) {
        const f = stack.pop();
        if (f.type !== want) continue;
        if (f.type === "(") {
          closed = f;
          if (code.slice(f.from, i).trim()) f.args.push([f.from, i]);
          if (f.callee) calls.push({ callee: f.callee, args: f.args });
        }
        break;
      }
    } else if (c === '"' && code.startsWith('"@L', i)) {
      const m = /^"@L(\d+)@"/.exec(code.slice(i));
      if (m) {
        contexts.set(Number(m[1]), callees());
        i += m[0].length - 1;
      }
    }
  }
  return { contexts, calls };
}

/**
 * The names a module calls node:child_process's runners by: `{ spawn, execFileSync as run }`
 * (named), and `cp` for `import cp from` / `import * as cp from` / `const cp = await import(…)` /
 * `const cp = require(…)` / `const cp = createRequire(…)(…)`, and `{ default as cp }` /
 * `const { default: cp } = await import(…)`. Also `const { spawn, execFile: ef } = cp`
 * (destructured from one of those) and `const run = promisify(execFile)` / `util.promisify(cp.exec)`.
 * Each maps a local name to the runner it is (`named`).
 * @returns {{ named: Map<string, string>, spaces: Set<string> }}
 */
function childProcessNames(code, literals) {
  const named = new Map();
  const spaces = new Set();
  const isCp = (n) => /^(?:node:)?child_process$/.test(literals[Number(n)].value);
  const names = (list, as) => {
    for (const part of list.split(",")) {
      const [orig, local] = part.split(as).map((x) => x.trim().replace(/\s*=.*$/, ""));
      if (CHILD_PROCESS_RUNS.has(orig)) named.set(local || orig, orig);
      else if (orig === "default" && local) spaces.add(local);
    }
  };
  for (const m of code.matchAll(/\bimport\s+([^;]*?)\s*\bfrom\s*"@L(\d+)@"/g)) {
    if (!isCp(m[2])) continue;
    const clause = m[1];
    const braces = /\{([^}]*)\}/.exec(clause);
    if (braces) names(braces[1], /\s+as\s+/);
    const ns = /\*\s*as\s+([\w$]+)/.exec(clause);
    if (ns) spaces.add(ns[1]);
    const def = /^\s*([\w$]+)\s*(?:,|$)/.exec(clause);
    if (def) spaces.add(def[1]);
  }
  // import(…), require(…) (or any name require is kept under), createRequire(…)(…).
  const LOAD = /\b(?:const|let|var)\s+(\{[^}]*\}|[\w$]+)\s*=\s*(?:await\s+)?(?:[\w$]+|createRequire\s*\((?:[^()]|\([^()]*\))*\))\s*\(\s*"@L(\d+)@"\s*\)/g;
  for (const m of code.matchAll(LOAD)) {
    if (!isCp(m[2])) continue;
    if (m[1].startsWith("{")) names(m[1].slice(1, -1), ":");
    else spaces.add(m[1]);
  }
  for (const m of code.matchAll(/\b(?:const|let|var)\s+\{([^}]*)\}\s*=\s*([\w$]+)\s*(?=[;,)\n]|$)/g)) {
    if (spaces.has(m[2])) names(m[1], ":");
  }
  for (const m of code.matchAll(/\b(?:const|let|var)\s+([\w$]+)\s*=\s*(?:[\w$]+\s*\.\s*)?promisify\s*\(\s*([\w$]+)(?:\s*\.\s*([\w$]+))?\s*\)/g)) {
    const [, local, a, b] = m;
    if (b === undefined && named.has(a)) named.set(local, named.get(a));
    else if (b !== undefined && spaces.has(a) && CHILD_PROCESS_RUNS.has(b)) named.set(local, b);
  }
  return { named, spaces };
}

const baseName = (path) => path.replace(/[?#].*$/, "").split(/[\\/]/).pop();

/**
 * Where node's script is in its arguments (`words`: each a literal's text, or
 * null for code), past node's own flags and the values they take, or -1 if it
 * runs no script (`-e`/`--eval`/`-p`/`--print`, `-` for stdin, none left).
 * @param {(string | null)[]} words
 */
function nodeScriptAt(words) {
  for (let k = 0; k < words.length; k++) {
    const w = words[k];
    if (w === null) return k;
    if (w === "--") return k + 1 < words.length ? k + 1 : -1;
    if (w === "-" || NODE_EVAL_FLAG.test(w)) return -1;
    if (!w.startsWith("-")) return k;
    if (NODE_VALUE_FLAGS.has(w)) k++;
  }
  return -1;
}

// What stands in a rebuilt command string for a template's `${…}`.
const OPAQUE = "${…}";

// A JS string or template escape, and what it stands for (an escape not listed keeps its backslash).
const JS_ESCAPES = { n: "\n", r: "\r", t: "\t", "\\": "\\", '"': '"', "'": "'", "`": "`", $: "$" };

/** A literal's raw text with its JS escapes undone (`\n` a newline, `\"` a quote, `\` + line break nothing). */
function unescapeJs(raw) {
  return raw.replace(/\\(\r\n|[\s\S])/g, (all, c) => (/^[\r\n\u2028\u2029]/.test(c) ? "" : JS_ESCAPES[c] ?? all));
}

/**
 * The command text an argument's code spells, its JS escapes undone: a template
 * literal rebuilt whole (each `${…}` as OPAQUE, or `node` for
 * `${process.execPath}` / `${process.argv0}` / `${process.argv[0]}`), else each
 * literal in it on its own.
 * @returns {string[]}
 */
function commandTexts(spanCode, literals) {
  const span = spanCode.trim();
  if (!span.startsWith("`") || !span.endsWith("`")) return [...span.matchAll(PLACEHOLDER)].map((m) => unescapeJs(literals[Number(m[1])].value));
  let text = "";
  for (let i = 1; i < span.length - 1; ) {
    const m = /^"@L(\d+)@"/.exec(span.slice(i));
    if (m) {
      text += unescapeJs(literals[Number(m[1])].value);
      i += m[0].length;
    } else if (span.startsWith("${", i)) {
      let depth = 1;
      i += 2;
      const from = i;
      while (i < span.length && depth > 0) {
        if (span[i] === "{") depth++;
        else if (span[i] === "}") depth--;
        i++;
      }
      text += NODE_IN_CODE.test(span.slice(from, i - 1).trim()) ? "node" : OPAQUE;
    } else {
      i++;
    }
  }
  return [text];
}

/**
 * A shell command string split into its commands, each a list of words, in one
 * pass (shellTokens). Outside quotes, a command ends at `&&`, `||`, `;`, `|`,
 * `&`, a newline or a subshell paren (`(`, `)`); words end at whitespace and at
 * a redirection operator, which is a word of its own (with an fd before it:
 * `2>`; with the fd it duplicates: `2>&1`, `>&-`), so `pill-hub&>/dev/null` is
 * `pill-hub`, `&>`, `/dev/null`. Quotes and backslashes are undone as the shell
 * does: `'…'` is literal; `"…"` undoes only `\"`, `\\`, `\$`, `` \` `` and drops
 * `\` + newline; outside quotes `\` + newline is nothing and `\x` is `x`. Quoted
 * pieces join their word (`-m"a; b"`, `"/opt/my dir/pill-hub"`). A heredoc
 * (`<<` or `<<-` and its delimiter word; `<<<` is a here-string) takes the
 * lines after the next unquoted newline as its body, up to a line that is its
 * delimiter (past leading tabs for `<<-`, a trailing `\r` aside) or the end:
 * text, never commands here (shellRuns reads what a shell runs of it). Several
 * on one line take their bodies in turn. `$((…))` is arithmetic, a piece of its
 * word (its `<<` no heredoc), and so is a `((…))` that starts a word or ends a
 * reserved word it is glued to (`for((…))`), a word of its own; `<((…))` /
 * `>((…))` is a subshell in a process substitution. A `((…))` or a `[[ … ]]`
 * in a command's place (each word before it an unquoted reserved word a
 * compound command may follow) ends its command, so a reserved word may come
 * next (`for ((…)) do …`, `if [[ … ]] then …`; `time -p --` keeps a
 * command's place; `for [[` names a loop variable, and a `[[` with a `)`
 * right after it is a `case` pattern's). Inside a `[[ … ]]`, `&&`, `||`, `(`
 * and `)` are words of it, a newline is whitespace, a `$(…)` / `<(…)` /
 * `>(…)` is a piece of its word whose command string runs, a `${…}` one
 * whose spaces and operators are its text, and an `=~`
 * regex word (glued to the `=~` too) takes `|` and each `( … )` to its
 * matching `)` (quotes, `;`, whitespace and newlines inside it, its `$(…)`,
 * `` `…` ``, `<(…)` and `>(…)` command strings) as bash does; so does the word
 * after an unquoted `==`, `=` or `!=` each extglob group (`@(…)`, `!(…)`,
 * `+(…)`, `*(…)`, `?(…)`), and no other. Each is an operator only after a
 * left operand (`-n =~` tests a string). A `$(…)` in `"…"` and a bare
 * `` `…` `` are pieces of their word (their quotes and parens their own);
 * so is a `$(…)` in a heredoc's delimiter word, which substitutes nothing.
 * A `#` that starts a word comments out the rest of its line.
 * @param {string} text
 * @returns {string[][]}
 */
export function shellCommands(text) {
  return shellTokens(text).map((c) => c.words);
}

// A redirection operator at the start of the rest of a command string, longest first.
const REDIRECT = /^(?:&>>|&>|>>|>&|>\||<<<|<<-|<<|<&|<>|>|<)/;
// Reserved words a `((` arithmetic command may be glued to (`for((…))`, `{((…))`): the word ends
// there. Unquoted, every word before a `((…))` or `[[` is one of them when it is in a command's place.
const ARITHMETIC_AFTER = /^(?:for|while|until|if|elif|then|else|do|time|coproc|!|\{)$/;
// The unary operators of a `[[ … ]]` (bash 5.2): unquoted at the start of a term, one takes the next word as
// its operand. And its binary ones that take neither a regex nor a pattern: the next word is their operand too.
const COND_UNARY = /^-[a-hknopr-xzGLNORS]$/;
const COND_BINARY = /^(?:<|>|-(?:eq|ne|lt|le|gt|ge|nt|ot|ef))$/;

/**
 * shellCommands' commands, each with its redirections: `redirects` maps the
 * index of each operator word to whether its target is the next word (`>`,
 * `2>`, `&>`, `<`), not inside it (`2>&1`, `>&-`); `heredocs` maps the index
 * of each `<<` / `<<-` word to its heredoc (`delim`, `body`, and `quoted`:
 * whether a quote or backslash made any of the delimiter); `subs` lists the
 * command strings it substitutes: each `$(…)` and `` `…` `` inside its
 * arithmetic (`$((…))`, and a `((…))` / `for ((…))` arithmetic command, each
 * one word: heredocSubstitutions) or a `"…"`, and each bare `` `…` ``
 * (substitutionScanner), whose `<<`, `(` and `;` are no operators here.
 * @param {string} text
 * @returns {{ words: string[], redirects: Map<number, boolean>, heredocs: Map<number, { delim: string, stripTabs: boolean, quoted: boolean, body: string }>, subs: string[] }[]}
 */
function shellTokens(text) {
  const commands = [];
  let words = [];
  let redirects = new Map();
  let word = "";
  // Whether a word has begun (`""` is a word, empty), and whether a quote or backslash made any of it.
  let open = false;
  let quoted = false;
  // A `<<` / `<<-` waiting for its delimiter, the next word (`stripTabs`: `<<-`); and the heredocs
  // whose bodies start after the next unquoted newline, first come first.
  let wantDelim = null;
  const pendingHeredocs = [];
  // This command's heredocs, by the index of their operator word; the command strings it substitutes
  // (in arithmetic, in `"…"` and in bare backticks).
  let heredocs = new Map();
  let subs = [];
  // Whether every word so far is an unquoted reserved word a compound command may follow (ARITHMETIC_AFTER,
  // or the `time` keyword's `-p` / `--`), so a `((…))` or `[[` here is in a command's place; whether a
  // `[[ … ]]` is open in this command (0 if not, else the word count up to its `[[`: a `)` right after it
  // ends a `case` pattern, never a group); what its next word is (condNext: the start of a "term", an
  // operator's "operand", an `=~`'s "regex", the "pattern" of an `==` / `=` / `!=`, else maybe a binary "operator";
  // "" outside a `[[ … ]]`); how many `${` are open in it; and in such a pattern, the word's length up to an
  // unquoted `@`, `!`, `+`, `*` or `?` (0 if none yet, or a quote came after it, even an empty one): a `(` right
  // there opens an extglob group.
  let place = true;
  let cond = 0;
  let expect = "";
  let braces = 0;
  let extglob = 0;
  // A `((` before here is no arithmetic: a try that failed spans to here, and is not tried again inside.
  let noArithmetic = 0;
  // The command strings a `"…"`'s `$(…)` / `` `…` `` and a bare `` `…` `` substitute.
  const substitution = substitutionScanner(text);
  const flush = () => {
    if (words.length) commands.push({ words, redirects, heredocs, subs });
    words = [];
    redirects = new Map();
    heredocs = new Map();
    subs = [];
    place = true;
    cond = 0;
    expect = "";
  };
  const endWord = () => {
    // `]]` closes a `[[` in a command's place: a reserved word may follow it (`if [[ x ]] then …`).
    let closes = false;
    if (open) {
      words.push(word);
      if (wantDelim) {
        const doc = { delim: word, stripTabs: wantDelim.stripTabs, quoted, body: "" };
        pendingHeredocs.push(doc);
        heredocs.set(wantDelim.at, doc);
      }
      wantDelim = null;
      // `for [[ …` names a loop variable: no `[[` opens there (`for` stays for `for ((…))`).
      const prev = words[words.length - 2];
      if (!quoted && word === "[[" && place && prev !== "for") {
        cond = words.length;
        expect = "term";
      } else if (!quoted && word === "]]" && cond) closes = true;
      else if (cond) expect = condNext(expect, word, quoted);
      // `time -p`, `time --`, `time -p --` (bash takes one `-p`): with `place` still on, a `-p` before is time's.
      const timeOption = (word === "-p" && prev === "time") || (word === "--" && (prev === "time" || prev === "-p"));
      place = place && !quoted && (ARITHMETIC_AFTER.test(word) || timeOption);
    }
    word = "";
    open = false;
    quoted = false;
    extglob = 0;
    if (closes) flush();
  };
  const endCommand = () => {
    endWord();
    flush();
  };
  // Whether the `((` whose first `(` is at `from` is arithmetic; if so, it becomes `word`'s next piece.
  const arithmetic = (from, start) => {
    if (from < noArithmetic) return false;
    const span = arithmeticSpan(text, from);
    if (!span.arithmetic) {
      noArithmetic = span.end;
      return false;
    }
    const piece = text.slice(start, span.end);
    word += piece;
    open = true;
    // One by one: a spread of 130k+ substitutions overflows the call stack. A heredoc's delimiter
    // word is never expanded: it substitutes nothing (also in `"…"` and backticks below).
    if (!wantDelim) for (const sub of heredocSubstitutions(piece)) subs.push(sub);
    return span.end;
  };
  const n = text.length;
  // The `"…"` at `from`: its text, its escapes undone (`\"`, `\\`, `\$`, `` \` ``; `\` + newline nothing), and
  // the index of its closing quote (or the end). `"$(…)"` and `"`…`"` run their command strings (their own
  // quotes and parens no end of this one: `subs`); `"$((…))"` reads on.
  const dquote = (from) => {
    let value = "";
    let j = from + 1;
    for (; j < n && text[j] !== '"'; j++) {
      if (text[j] === "\\" && j + 1 < n && '"\\$`\n'.includes(text[j + 1])) {
        j++;
        if (text[j] !== "\n") value += text[j];
        continue;
      }
      if (text[j] === "$" && text[j + 1] === "$") {
        // `$$` is the shell's process id, whatever follows it: `"$$(x)"` runs nothing.
        value += "$$";
        j++;
        continue;
      }
      const sub = text[j] === "$" || text[j] === "`" ? substitution(j) : null;
      if (sub) {
        value += text.slice(j, sub.end);
        if (sub.inner !== null && !wantDelim) subs.push(sub.inner);
        j = sub.end - 1;
      } else {
        value += text[j];
      }
    }
    return { value, end: j };
  };
  // Where the `( … )` at `from` in a `[[ … =~ … ]]` regex word, or of an extglob group in a `[[ … == … ]]` pattern,
  // ends: past its matching `)`, or the end. As bash reads it, its quotes and backslashes are its own and every
  // other character (`|`, `;`, `&&`, `<`, `#`, whitespace, newlines, nested parens) is its text, but its `$(…)` and
  // `` `…` `` (also in `"…"`), `<(…)` and `>(…)` run (`subs`); a `$((…))`'s parens count as any, and so do those
  // after a `$$`. One forward pass.
  const patternGroup = (from) => {
    let depth = 0;
    for (let j = from; j < n; j++) {
      const d = text[j];
      const process = d === "<" || d === ">";
      const sub = process || d === "$" || d === "`" ? substitution(j, process) : null;
      if (d === "\\" || (d === "$" && text[j + 1] === "$")) j++;
      else if (d === "'") {
        const e = text.indexOf("'", j + 1);
        j = e < 0 ? n : e;
      } else if (d === '"') j = dquote(j).end;
      else if (sub && sub.inner !== null) {
        subs.push(sub.inner);
        j = sub.end - 1;
      } else if (d === "(") depth++;
      else if (d === ")" && --depth === 0) return j + 1;
    }
    return n;
  };
  for (let i = 0; i < n; i++) {
    const c = text[i];
    if (c === "\\") {
      if (text[i + 1] === "\n") {
        i++;
        continue;
      }
      word += i + 1 < n ? text[++i] : c;
      open = true;
      quoted = true;
      continue;
    }
    if (c === "'") {
      const end = text.indexOf("'", i + 1);
      const stop = end < 0 ? n : end;
      word += text.slice(i + 1, stop);
      open = true;
      quoted = true;
      extglob = 0;
      i = stop;
      continue;
    }
    if (c === '"') {
      const { value, end } = dquote(i);
      word += value;
      open = true;
      quoted = true;
      extglob = 0;
      i = end;
      continue;
    }
    if (c === "`") {
      // A bare `` `…` `` is a piece of its word whose command string runs.
      const sub = substitution(i);
      word += text.slice(i, sub.end);
      if (!wantDelim) subs.push(sub.inner);
      open = true;
      i = sub.end - 1;
      continue;
    }
    if (cond && c === "$" && text[i + 1] === "$") {
      // Inside `[[ … ]]`, `$$` is the shell's process id, whatever follows it: the `{` of a `$${` and the `(` of a
      // `$$(` are read as if alone, and a `$$${x}` is a `$$` and a `${x}`.
      word += "$$";
      open = true;
      i++;
      continue;
    }
    const opens = cond && c === "$" && text[i + 1] === "{";
    if (opens || (braces && !(text[i + 1] === "(" && "$<>".includes(c)))) {
      // Inside `[[ … ]]`, a `${…}` is a piece of its word, to its `}`: a space, `|`, `#`, `=~` or paren in it is its
      // text. Its quotes and backticks (above), `$(…)`, `<(…)` and `>(…)` (below) are read as anywhere.
      if (opens) braces++;
      else if (c === "}") braces--;
      word += c;
      open = true;
      continue;
    }
    // A `(` or `|` glued to an operator `=~` (`=~(a|b)`, `=~|a`) starts its regex word: `=~` ends there.
    if (expect === "operator" && word === "=~" && (c === "(" || c === "|")) endWord();
    if ((expect === "regex" && (c === "(" || c === "|")) || (extglob && c === "(" && word.length === extglob)) {
      // In a `[[ … =~ … ]]` regex word, `|` is regex text and a `( … )` one piece of it, to its matching `)`; so is
      // an extglob group's `( … )` in a `[[ … == … ]]` pattern.
      const end = c === "(" ? patternGroup(i) : i + 1;
      word += text.slice(i, end);
      open = true;
      i = end - 1;
      continue;
    }
    if (c === "$" && text[i + 1] === "(" && text[i + 2] === "(") {
      // `$((…))` is arithmetic, one piece of its word: its `<<`, `(` and `;` are no operators.
      const end = arithmetic(i + 1, i);
      if (end) {
        i = end - 1;
        continue;
      }
    }
    if (c === "(" && text[i + 1] === "(" && text[i - 1] !== "<" && text[i - 1] !== ">" && (!open || (!quoted && ARITHMETIC_AFTER.test(word)))) {
      // So is a `((…))` that starts a word (`(( x <<= 1 ))`, `for ((…))`), or ends a reserved word it is glued to
      // (`for((…))`, `if((…))`): a word of its own. `<((…))` / `>((…))` is a process substitution's subshell.
      endWord();
      const head = place;
      const end = arithmetic(i, i);
      if (end) {
        endWord();
        // In a command's place it is a command of its own: a reserved word may follow it (`for ((…)) do …`).
        if (head) flush();
        i = end - 1;
        continue;
      }
    }
    if (c === "$" && text[i + 1] === "(" && wantDelim) {
      // A heredoc's delimiter word (`<<$(x)`) is never expanded: its `$(…)` is a piece of it, and runs nothing.
      const sub = substitution(i);
      word += text.slice(i, sub.end);
      open = true;
      i = sub.end - 1;
      continue;
    }
    if (cond && (c === "$" || c === "<" || c === ">") && text[i + 1] === "(") {
      // Inside `[[ … ]]`, a `$(…)` (no arithmetic: above) and a `<(…)` / `>(…)` are pieces of their word whose
      // command strings run, never an end of it.
      const sub = substitution(i, c !== "$");
      word += text.slice(i, sub.end);
      open = true;
      if (sub.inner !== null) subs.push(sub.inner);
      i = sub.end - 1;
      continue;
    }
    if (c === "(" || c === ")" || c === "\n") {
      // Inside `[[ … ]]` (a `[[` glued before one opens it, a `]]` closes it first), `(` and `)` group its
      // expression (words of their own) and a newline is whitespace (its heredocs still start after it).
      endWord();
      if (c === ")" && cond && words.length === cond) {
        // A `)` right after a `[[` (`case x in [[) …`, `[[ )`) is a `case` pattern's end: the `[[` opened nothing.
        cond = 0;
      }
      if (cond && c !== "\n") {
        words.push(c);
        // A term starts after a `(`. No regex is due after a `)` (`(a =~)||(b)`: an empty one), but an operator may
        // be: bash reads some parens as a piece of a left operand (`@(a) =~ b`, a `$((…))` in a `(( … ) )`).
        expect = c === "(" ? "term" : "operator";
        continue;
      }
      if (cond) {
        if (pendingHeredocs.length) i = heredocBodiesEnd(text, i + 1, pendingHeredocs.splice(0)) - 1;
        continue;
      }
    }
    if (c === "\n" || c === ";" || c === "(" || c === ")") {
      endCommand();
      // `<<` with no word before the separator has no delimiter: no heredoc.
      wantDelim = null;
      if (c === "\n" && pendingHeredocs.length) i = heredocBodiesEnd(text, i + 1, pendingHeredocs.splice(0)) - 1;
      continue;
    }
    const op = c === "<" || c === ">" || (c === "&" && text[i + 1] === ">") ? REDIRECT.exec(text.slice(i, i + 3))[0] : "";
    if (op) {
      // An unquoted all-digit word right before it is its fd (`2>`); anything else is a word of its own.
      if (!(open && !quoted && /^\d+$/.test(word))) endWord();
      wantDelim = null;
      word += op;
      i += op.length - 1;
      let target = true;
      if (op === ">&" || op === "<&") {
        const dup = /^(?:\d+|-)/.exec(text.slice(i + 1));
        if (dup) {
          word += dup[0];
          i += dup[0].length;
          target = false;
        }
      }
      redirects.set(words.length, target);
      open = true;
      endWord();
      if (op === "<<" || op === "<<-") wantDelim = { stripTabs: op === "<<-", at: words.length - 1 };
      continue;
    }
    if ((c === "&" || c === "|") && text[i + 1] === c) {
      // A `]]` glued to it (`[[ a ]]&& x`) closes its `[[` first.
      endWord();
      if (cond) {
        // Inside `[[ … ]]`, `&&` and `||` join its expression: a word of their own, and a term starts after it
        // (also past an `=~` with an empty regex: `a =~ && ( … )` groups).
        words.push(c + c);
        expect = "term";
        i++;
        continue;
      }
    }
    if (c === "&" || c === "|") {
      endCommand();
      wantDelim = null;
      if (text[i + 1] === c) i++;
      continue;
    }
    if (/\s/.test(c)) {
      endWord();
      continue;
    }
    if (c === "#" && !open) {
      // A `#` that starts a word is a comment, to the end of the line (the newline still ends the command).
      const nl = text.indexOf("\n", i);
      i = (nl < 0 ? n : nl) - 1;
      continue;
    }
    word += c;
    open = true;
    if (expect === "pattern" && "@!+*?".includes(c)) extglob = word.length;
  }
  endCommand();
  return commands;
}

/**
 * What the word after `word` is in a `[[ … ]]`, `word` being what `expect`
 * says (shellTokens). An unquoted `!` starts its term over. A word is an
 * operand only right after a term's start or an operator; after any other, an
 * operator may come: a left operand that is one word to bash can be several
 * here, one of them an operator's look-alike (`$[ 1 < 3 ]`).
 * @param {string} expect
 * @param {string} word
 * @param {boolean} quoted
 */
function condNext(expect, word, quoted) {
  if (quoted) return "operator";
  if (expect === "term") return word === "!" ? "term" : COND_UNARY.test(word) ? "operand" : "operator";
  if (expect !== "operator") return "operator";
  if (word === "=~") return "regex";
  if (word === "==" || word === "=" || word === "!=") return "pattern";
  return COND_BINARY.test(word) ? "operand" : "operator";
}

/**
 * How bash reads a `((` whose first `(` is at `from` (just past a `$`, or
 * starting a word): arithmetic when the `)` that closes its second `(` comes
 * right before another `)`, `end` past that one; also when its second `(`
 * never closes, `end` the end of the text. Else (`((a) && b)`, `$((a) b)`) a
 * subshell in a subshell or a command substitution, no arithmetic, `end` past
 * that `)`. One forward pass, by parens alone.
 * @param {string} text
 * @param {number} from
 * @returns {{ end: number, arithmetic: boolean }}
 */
function arithmeticSpan(text, from) {
  let depth = 0;
  for (let j = from + 1; j < text.length; j++) {
    if (text[j] === "(") depth++;
    else if (text[j] === ")" && --depth === 0) return text[j + 1] === ")" ? { end: j + 2, arithmetic: true } : { end: j + 1, arithmetic: false };
  }
  return { end: text.length, arithmetic: true };
}

/**
 * Where text resumes after heredoc bodies that start at `pos`: each heredoc in
 * `docs`, in turn, takes lines up to and including the one that is its
 * `delim` (past leading tabs, never spaces, when `stripTabs`; a trailing `\r`
 * aside), or to the end; its `body` is set to the lines before that delimiter
 * line. One forward pass.
 * @param {string} text
 * @param {number} pos
 * @param {{ delim: string, stripTabs: boolean }[]} docs
 */
function heredocBodiesEnd(text, pos, docs) {
  const n = text.length;
  for (const doc of docs) {
    const { delim, stripTabs } = doc;
    const start = pos;
    let end = n;
    while (pos < n) {
      const line = pos;
      const nl = text.indexOf("\n", pos);
      let from = pos;
      let to = nl < 0 ? n : nl;
      pos = nl < 0 ? n : nl + 1;
      if (stripTabs) while (from < to && text[from] === "\t") from++;
      if (to > from && text[to - 1] === "\r") to--;
      if (to - from === delim.length && text.startsWith(delim, from)) {
        end = line;
        break;
      }
    }
    doc.body = text.slice(start, end);
  }
  return pos;
}

/** A command's words without its redirections (each operator, and the target that follows it). */
function withoutRedirects({ words, redirects }) {
  const out = [];
  for (let k = 0; k < words.length; k++) {
    if (!redirects.has(k)) out.push(words[k]);
    else if (redirects.get(k)) k++;
  }
  return out;
}

// Wrappers that run the command after their own flags (by base name): each flag that takes a
// value (`-u HOME`, `-uHOME`, `-iu HOME`, `--unset HOME`, `--unset=HOME`), and those whose value
// is itself a command line (`env -S "node x.mjs"`).
const WRAPPERS = {
  env: { values: new Set(["-u", "--unset", "-C", "--chdir", "-S", "--split-string"]), split: new Set(["-S", "--split-string"]) },
  nohup: { values: new Set() },
  exec: { values: new Set(["-a"]) },
  timeout: { values: new Set(["-s", "--signal", "-k", "--kill-after"]) },
  // The `time` keyword (`time -p …`) and GNU time.
  time: { values: new Set(["-f", "--format", "-o", "--output"]) },
  "xvfb-run": { values: new Set(["-n", "--server-num", "-f", "--auth-file", "-e", "--error-file", "-p", "--xauth-protocol", "-s", "--server-args", "-w", "--wait"]) },
};

// Reserved words that start a command and run the one after them (`do pill-hub`, `if ! chromium`, `{ pill-hub; }`,
// `coproc pill-hub`).
const RESERVED_BEFORE_COMMAND = new Set(["!", "{", "if", "then", "elif", "else", "while", "until", "do", "coproc"]);
// Reserved words that start a compound command: after `coproc NAME`, NAME names the coprocess.
const COMPOUND_START = new Set(["{", "if", "while", "until", "for", "case", "select", "[["]);

// The most `env -S` strings split into one command's words: deeper or later ones are passed over.
const MAX_ENV_SPLITS = 4;

// What a backslash escape stands for in an `env -S` string (an escape not listed is its character).
const ENV_ESCAPES = { n: "\n", t: "\t", r: "\r", f: "\f", v: "\v" };

/**
 * An `env -S` / `--split-string` value split into words as GNU env does, in one
 * pass: at whitespace; `'…'` is literal but for `\'` and `\\`; elsewhere `\x`
 * is `x` (`\n`, `\t`, `\r`, `\f`, `\v` their characters; `\_` a space inside
 * `"…"`, a word break outside); `\c` ends the string, and so does a `#` that
 * starts a word (a comment). `${VAR}` stays as written.
 * @param {string} text
 * @returns {string[]}
 */
export function envSplitWords(text) {
  const words = [];
  let word = "";
  let open = false;
  let quote = "";
  const endWord = () => {
    if (open) words.push(word);
    word = "";
    open = false;
  };
  const n = text.length;
  for (let i = 0; i < n; i++) {
    const c = text[i];
    if (quote === "'") {
      if (c === "'") quote = "";
      else if (c === "\\" && (text[i + 1] === "'" || text[i + 1] === "\\")) word += text[++i];
      else word += c;
      continue;
    }
    if (c === "\\" && i + 1 < n) {
      const e = text[++i];
      if (e === "c") break;
      if (e === "_" && !quote) endWord();
      else {
        word += e === "_" ? " " : ENV_ESCAPES[e] ?? e;
        open = true;
      }
      continue;
    }
    if (c === '"' || (c === "'" && !quote)) {
      quote = quote ? "" : c;
      open = true;
      continue;
    }
    if (!quote && /\s/.test(c)) {
      endWord();
      continue;
    }
    if (!quote && !open && c === "#") break;
    word += c;
    open = true;
  }
  endWord();
  return words;
}

/**
 * Where a shell command's command is in its words (`at`, in the `words` it
 * returns): past leading reserved words (`!`, `{`, `if`, `then`, `elif`,
 * `else`, `while`, `until`, `do`, `coproc` and the NAME before a compound
 * command, and the `time` keyword, with its `-p`, before one of them or
 * itself), `VAR=value`, and `env`, `nohup`, `exec`, `time`, `timeout` (and
 * its duration) and `xvfb-run` (by base name: `/usr/bin/env` too), each with
 * its own flags (short ones alone or clustered, the values they take, next or
 * attached) and a `--`. An `env -S` / `--split-string` value is split into
 * words (envSplitWords) that take the place of the flag and its value, ahead
 * of the words after them, as env does: `env -S "node --no-warnings" x.mjs` is
 * `env node --no-warnings x.mjs`, and the split words' own flags, `VAR=value`s
 * and wrappers are read in turn. At most MAX_ENV_SPLITS per command.
 * @param {string[]} input
 * @returns {{ at: number, words: string[] }}
 */
function commandAt(input) {
  let words = input;
  let splits = 0;
  let k = 0;
  // Only first, before any `VAR=value`: after one, `if` is a command's name.
  while (k < words.length) {
    const w = words[k];
    if (RESERVED_BEFORE_COMMAND.has(w)) {
      k += w === "coproc" && COMPOUND_START.has(words[k + 2]) ? 2 : 1;
      continue;
    }
    // The `time` keyword before a reserved word or itself (`time ! x`, `time -p { x; }`, `time -- ! x`,
    // `time time ! x`); else it is a wrapper, below.
    let j = k + 1;
    if (w === "time") while (words[j] === "-p") j++;
    if (w === "time" && words[j] === "--") j++;
    if (w !== "time" || !(RESERVED_BEFORE_COMMAND.has(words[j]) || words[j] === "time")) break;
    k = j;
  }
  while (k < words.length) {
    const w = words[k];
    if (/^[A-Za-z_]\w*=/.test(w)) {
      k++;
      continue;
    }
    const name = baseName(w);
    const wrapper = Object.hasOwn(WRAPPERS, name) ? WRAPPERS[name] : null;
    if (!wrapper) break;
    k++;
    // (`env -` is `env -i`.)
    while (k < words.length && words[k].startsWith("-") && (words[k] !== "-" || name === "env")) {
      const from = k;
      const f = words[k];
      if (f === "--") {
        k++;
        break;
      }
      // The flag that takes a value, if any, and its value: attached, or the next word (`next`).
      let flag = null;
      let value;
      let next = false;
      if (f.startsWith("--")) {
        const eq = f.indexOf("=");
        if (eq >= 0) [flag, value] = [f.slice(0, eq), f.slice(eq + 1)];
        else if (wrapper.values.has(f)) [flag, next] = [f, true];
      } else {
        // A short cluster: the first flag in it that takes a value takes the rest of it, or the next word.
        for (let p = 1; p < f.length; p++) {
          if (!wrapper.values.has(`-${f[p]}`)) continue;
          flag = `-${f[p]}`;
          if (p + 1 < f.length) value = f.slice(p + 1);
          else next = true;
          break;
        }
      }
      if (next) value = words[k + 1];
      k += next ? 2 : 1;
      if (flag && value !== undefined && wrapper.split?.has(flag) && splits < MAX_ENV_SPLITS) {
        splits++;
        words = [...words.slice(0, from), ...envSplitWords(value), ...words.slice(k)];
        k = from;
      }
    }
    // timeout's duration comes before its command.
    if (name === "timeout") k++;
  }
  return { at: k, words };
}

// A shell's short flags, alone or clustered, set (`-`) or unset (`+`).
const SHORT_CLUSTER = /^[-+][A-Za-z]+$/;

/**
 * How many words a short cluster's flags take as values: one per `o` (`-euo pipefail`), and per `O`
 * (bash's shopt name, `-eO extglob`) but in zsh, where `-O` is CORRECT_ALL and takes none.
 */
const optionValues = (cluster, zsh) => cluster.length - cluster.replace(zsh ? /o/g : /[oO]/g, "").length;
// zsh, by base name: its `-O` takes no value.
const ZSH_COMMAND = /^zsh(?:\.exe)?$/i;

/**
 * Where a shell's command string is in its arguments (`words`: each a literal's
 * text, or null for code): once `-c` (alone or in a cluster: `-lc`, `-ce`) has
 * come, the first word that is no option, as the shell reads it, past the
 * shell's other flags (and the value each `o` / `O` in a `-` / `+` cluster takes,
 * one word each: `-o`, `-euo pipefail`, `-oo a b`, never zsh's `O`: optionValues;
 * `--rcfile`, `--init-file`'s)
 * and a `--` (`bash -c -e '…'`, `sh -c -- '…'`, `bash -eo pipefail -c '…'`); code
 * after `-c` is that string. -1 with no `-c`, or if a script (a word
 * no option) comes before it, so `sh script.sh -c '…'` passes `-c` to the script.
 * Code before `-c` might be a flag: it is passed over.
 * @param {(string | null)[]} words
 * @param {boolean} [zsh] the shell is zsh
 */
function shellCArgIndex(words, zsh = false) {
  let hasC = false;
  for (let k = 0; k < words.length; k++) {
    const w = words[k];
    if (w === null) {
      if (hasC) return k;
      continue;
    }
    if (w === "--" || w === "-") return hasC && k + 1 < words.length ? k + 1 : -1;
    if (SHORT_CLUSTER.test(w)) {
      if (w[0] === "-" && w.includes("c")) hasC = true;
      k += optionValues(w, zsh);
    } else if (w === "--rcfile" || w === "--init-file") k++;
    else if (!/^[-+]/.test(w)) return hasC ? k : -1;
  }
  return -1;
}

/**
 * Whether a shell, given its arguments (`words`, redirections gone), reads its
 * commands from stdin: no `-c` (alone or in a cluster), and no script, the
 * first word that is no option, past the values a cluster's `o` / `O` take
 * (shellCArgIndex), `--rcfile`, `--init-file`'s and a `--` / `-`; or `-s`
 * (alone or in a cluster) before any such word (`sh -s a b`: its words are the
 * script's arguments).
 * @param {string[]} words
 * @param {boolean} [zsh] the shell is zsh
 */
function shellReadsStdin(words, zsh = false) {
  let s = false;
  for (let k = 0; k < words.length; k++) {
    const w = words[k];
    if (w === "--" || w === "-") return s || k + 1 === words.length;
    if (SHORT_CLUSTER.test(w)) {
      if (w[0] === "-" && w.includes("c")) return false;
      if (w[0] === "-" && w.includes("s")) s = true;
      k += optionValues(w, zsh);
    } else if (w === "--rcfile" || w === "--init-file") k++;
    else if (!/^[-+]/.test(w)) return s;
  }
  return true;
}

/**
 * A command's stdin, when a heredoc or a here-string is the last thing it
 * redirects stdin from (`<<`, `<<-`, `<<<`, also as fd 0; `<` and `<>` from a
 * file, `<&` from another fd, are no text): that heredoc's body, or the
 * here-string's word. Else null.
 * @param {{ words: string[], redirects: Map<number, boolean>, heredocs: Map<number, { body: string }> }} command
 * @returns {string | null}
 */
function stdinText({ words, redirects, heredocs }) {
  let last = -1;
  for (const k of redirects.keys()) if (/^0?</.test(words[k])) last = k;
  if (last < 0) return null;
  const op = words[last].replace(/^0/, "");
  if (op === "<<" || op === "<<-") {
    const doc = heredocs.get(last);
    return doc ? doc.body : null;
  }
  if (op === "<<<" && last + 1 < words.length) return words[last + 1];
  return null;
}

/**
 * The command strings an unquoted heredoc's body (or an arithmetic expression)
 * substitutes, as the shell reads it: each outermost `$(…)` (to its closing
 * paren, past quoted parens inside) and `` `…` `` (`` \` ``, `\$`, `\\` undone),
 * in one forward pass, inside `$((…))` arithmetic too (`$(( $(a) + 1 ))`; a
 * `$((` within one is more of it, never tried again: arithmeticSpan). `\$` and
 * `` \` `` are literal; quotes in the body itself are text.
 * @param {string} text
 * @returns {string[]}
 */
export function heredocSubstitutions(text) {
  const out = [];
  const at = substitutionScanner(text);
  for (let i = 0; i < text.length; i++) {
    if (text[i] === "\\") {
      i++;
      continue;
    }
    const sub = at(i);
    if (!sub) continue;
    if (sub.inner !== null) out.push(sub.inner);
    i = sub.end - 1;
  }
  return out;
}

/**
 * What starts at a position of `text` the caller reads forward, escapes passed
 * over: a `` `…` `` (`` \` ``, `\$`, `\\` undone; to the end if unclosed) or a
 * `$(…)` (to its closing paren, past quoted parens inside and the parens of a
 * `case … esac`'s patterns, one forward pass) is a command string,
 * `inner`; a `$((` that is arithmetic (arithmeticSpan) has none, its text read
 * on past the `$((` (a `$((` within it is more of it, never tried again; a try
 * that failed is never retried inside what it spanned). `end`: where reading
 * resumes. null if neither starts there. With `process`, a `<(…)` / `>(…)`
 * instead (no arithmetic). A `case` is one only in a command's place: first,
 * after a separator or `(`, or after a reserved word that runs the command
 * after it, the `time` keyword, or its `-p` / `--` (`time -p -- case …`; never
 * `echo if case …`). Calls must go forward.
 * @param {string} text
 * @returns {(i: number, process?: boolean) => { end: number, inner: string | null } | null}
 */
function substitutionScanner(text) {
  const n = text.length;
  // Arithmetic runs to `inside`; a `$((` before `noArithmetic` is no arithmetic.
  let inside = 0;
  let noArithmetic = 0;
  return (i, process = false) => {
    if (process) {
      if ((text[i] !== "<" && text[i] !== ">") || text[i + 1] !== "(") return null;
    } else if (text[i] === "`") {
      let inner = "";
      let j = i + 1;
      for (; j < n && text[j] !== "`"; j++) {
        if (text[j] === "\\" && j + 1 < n && "$`\\".includes(text[j + 1])) j++;
        inner += text[j];
      }
      return { end: j + 1, inner };
    } else if (text[i] !== "$" || text[i + 1] !== "(") return null;
    if (!process && text[i + 2] === "(" && (i < inside || i >= noArithmetic)) {
      const span = i < inside ? { arithmetic: true } : arithmeticSpan(text, i + 1);
      if (span.arithmetic) {
        if (i >= inside) inside = span.end;
        return { end: i + 3, inner: null };
      }
      noArithmetic = span.end;
    }
    let depth = 0;
    // The `case … in … esac`s open here (innermost last), each at the paren depth it opened at: a
    // pattern's `)` (and its optional leading `(`) is the case's, never a paren that closes the
    // substitution. `phase`: "subject" before its `in`, "pattern", "body" after a pattern's `)`.
    const cases = [];
    // The unquoted word being read (a quote or a backslash in it makes it no reserved word), whether
    // it is in a command's place, and the `time` keyword word before it, if any ("time", or its "-p").
    let w = "";
    let at = true;
    let timed = "";
    const endW = () => {
      if (!w) return;
      const was = timed;
      timed = "";
      const top = cases.length ? cases[cases.length - 1] : null;
      const here = top !== null && top.depth === depth;
      if (here && top.phase === "subject") {
        if (w === "in") top.phase = "pattern";
        at = false;
      } else if (here && (top.phase === "pattern" || at) && w === "esac") {
        cases.pop();
        at = false;
      } else if (here && top.phase === "pattern") {
        top.started = true;
      } else if (at && w === "case") {
        cases.push({ depth, phase: "subject", started: false, parens: 0 });
        at = false;
      } else {
        // In a command's place only (`echo if case` has no `case`), a reserved word that runs the command
        // after it keeps the place, and so do the `time` keyword and its `-p` / `--` (bash takes
        // `time -p -- case …`, never a second `-p`).
        const option = (was === "time" && w === "-p") || (was !== "" && w === "--");
        at = at && (RESERVED_BEFORE_COMMAND.has(w) || w === "time" || option);
        if (at && (w === "time" || (option && w === "-p"))) timed = w;
      }
      w = "";
    };
    let j = i + 1;
    for (; j < n; j++) {
      const d = text[j];
      if (d === "\\") {
        w += "\\";
        j++;
      } else if (d === "'" || d === '"') {
        // To the closing quote (a `\"` inside "…" aside): its parens are text.
        let e = j + 1;
        while (e < n && text[e] !== d) e += d === '"' && text[e] === "\\" ? 2 : 1;
        j = e;
        w += d;
      } else if (d === "(" || d === ")") {
        endW();
        timed = "";
        const top = cases.length ? cases[cases.length - 1] : null;
        if (top !== null && top.depth === depth && top.phase === "pattern") {
          // A pattern's own parens (`(y)`, `@(a|b))`); its last `)` starts the body.
          if (d === "(") {
            if (top.started) top.parens++;
            top.started = true;
          } else if (top.parens > 0) top.parens--;
          else {
            top.phase = "body";
            top.started = false;
            at = true;
          }
        } else if (d === "(") {
          depth++;
          at = true;
        } else {
          at = false;
          if (--depth === 0) break;
        }
      } else if (d === ";" || d === "&" || d === "|" || d === "\n") {
        endW();
        timed = "";
        const top = cases.length ? cases[cases.length - 1] : null;
        // `;;`, `;&` and `;;&` end a case's body: a pattern comes next.
        if (d === ";" && (text[j + 1] === ";" || text[j + 1] === "&") && top !== null && top.depth === depth && top.phase === "body") {
          top.phase = "pattern";
          j += text[j + 1] === ";" && text[j + 2] === "&" ? 2 : 1;
        }
        at = true;
      } else if (d === " " || d === "\t") endW();
      else w += d;
    }
    return { end: j + 1, inner: text.slice(i + 2, j) };
  };
}

/**
 * What a shell command string runs that means a browser or a hub: each command
 * (shellTokens), without its redirections, past `VAR=value` and its wrappers
 * (commandAt, with any `env -S` string split in place); its command by base
 * name, node's script by base name, a nested shell's `-c` command string, or,
 * with neither `-c` nor a script (or with `-s`), the heredoc or here-string it
 * reads on stdin (shellReadsStdin, stdinText), or any --headless word. Any
 * heredoc's body is text, but an unquoted delimiter's (`<<EOF`, not `<<'EOF'`,
 * `<<"EOF"` or `<<\EOF`) `$(…)` and `` `…` `` run (heredocSubstitutions) in
 * the shell around it, even where the shell that reads the body as commands
 * sees them quoted or in a comment; so do those in arithmetic, in `"…"` and
 * bare backticks (`subs`). Each nested string is read in turn, at most 4 deep.
 * Each found once.
 * @param {string} text
 * @returns {string[]}
 */
export function shellRuns(text, depth = 0) {
  const found = [];
  for (const command of shellTokens(text)) {
    const { at: k, words } = commandAt(withoutRedirects(command));
    const cmd = words[k];
    const rest = words.slice(k + 1);
    if (cmd && BROWSER_OR_HUB_COMMAND.test(baseName(cmd))) found.push(cmd);
    else if (cmd && NODE_COMMAND.test(baseName(cmd))) {
      const at = nodeScriptAt(rest);
      if (at >= 0 && BROWSER_SCRIPT.test(baseName(rest[at]))) found.push(rest[at]);
    } else if (cmd && SHELL_COMMAND.test(baseName(cmd)) && depth < 4) {
      const zsh = ZSH_COMMAND.test(baseName(cmd));
      const at = shellCArgIndex(rest, zsh);
      const stdin = at < 0 && shellReadsStdin(rest, zsh) ? stdinText(command) : null;
      // One by one, here and below: a spread of 130k+ hits overflows the call stack.
      if (at >= 0) for (const f of shellRuns(rest[at], depth + 1)) found.push(f);
      else if (stdin !== null) for (const f of shellRuns(stdin, depth + 1)) found.push(f);
    }
    if (depth < 4) {
      for (const doc of command.heredocs.values()) {
        if (doc.quoted) continue;
        for (const sub of heredocSubstitutions(doc.body)) for (const f of shellRuns(sub, depth + 1)) found.push(f);
      }
      for (const sub of command.subs) for (const f of shellRuns(sub, depth + 1)) found.push(f);
    }
    for (const w of words) if (/^--headless(?:=|$)/.test(w)) found.push(w);
  }
  return [...new Set(found)];
}

/**
 * What a node:child_process call (`kind`: spawn, execFileSync, fork, …) runs
 * that means a browser or a hub, if anything: its command (the first argument)
 * by exact name; with node (`process.execPath`, `process.argv0`,
 * `process.argv[0]`, `"node"`) as the command, its script (the first argv entry
 * past node's flags); for fork(), its module; a command string read as shell
 * (shellRuns) where a shell reads it: exec()/execSync()'s command always (never
 * matched whole when, its JS escapes undone, it has whitespace, a shell operator
 * or a quote: `git log -- crates/pill-hub` runs git), any other
 * command with whitespace (`shell: true`), and `sh`/`bash`/`zsh`/`dash`'s `-c`
 * argument (shellCArgIndex); or a --headless flag. A spawn*() / execFile*()
 * command is also matched whole, so an unquoted `C:\Program Files\…\chrome.exe`
 * is still Chrome.
 */
function spawnedBrowserOrHub(code, literals, args, kind) {
  const literalsIn = ([a, b]) => [...code.slice(a, b).matchAll(PLACEHOLDER)].map((m) => literals[Number(m[1])].value);
  const found = [];
  if (!args.length) return found;
  const [cmdFrom, cmdTo] = args[0];
  const cmd = code.slice(cmdFrom, cmdTo).trim();
  const cmdLiterals = literalsIn(args[0]);
  if (kind === "fork") {
    for (const v of cmdLiterals) if (BROWSER_SCRIPT.test(baseName(v))) found.push(v);
  } else {
    const shell = kind === "exec" || kind === "execSync";
    for (const v of cmdLiterals) if (!(shell && /[\s;&|<>()"']/.test(unescapeJs(v))) && BROWSER_OR_HUB_COMMAND.test(baseName(v))) found.push(v);
    for (const text of commandTexts(code.slice(cmdFrom, cmdTo), literals)) if (shell || /\s/.test(text)) for (const f of shellRuns(text)) found.push(f);
  }
  const isNode = NODE_IN_CODE.test(cmd) || cmdLiterals.some((v) => NODE_COMMAND.test(baseName(v)));
  const isShell = kind !== "fork" && cmdLiterals.some((v) => SHELL_COMMAND.test(baseName(v)));
  if ((isNode || isShell) && args[1]) {
    const argv = code.slice(args[1][0], args[1][1]).trim();
    if (argv.startsWith("[")) {
      const els = splitTop(argv.slice(1, argv.lastIndexOf("]")));
      const words = els.map((el) => {
        const one = /^\s*"@L(\d+)@"\s*$/.exec(el);
        return one ? literals[Number(one[1])].value : null;
      });
      if (isNode && kind !== "fork") {
        // node's script: its first argv entry past node's own flags (and their values).
        const at = nodeScriptAt(words);
        if (at >= 0) {
          for (const m of els[at].matchAll(PLACEHOLDER)) {
            const v = literals[Number(m[1])].value;
            if (BROWSER_SCRIPT.test(baseName(v))) found.push(v);
          }
        }
      }
      if (isShell) {
        // `sh -c '…'` (or -lc, -ce, -c -o pipefail, -c --, …): its command string.
        const at = shellCArgIndex(words, cmdLiterals.some((v) => ZSH_COMMAND.test(baseName(v))));
        if (at >= 0) {
          for (const text of commandTexts(els[at], literals)) for (const f of shellRuns(text)) found.push(f);
        }
      }
    }
  }
  for (const span of args) for (const v of literalsIn(span)) if (/^--headless(?:=|$)/.test(v)) found.push(v);
  return found;
}

/** Split `text` on its top-level commas (outside (), [] and {}). */
function splitTop(text) {
  const parts = [];
  let depth = 0;
  let from = 0;
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (c === "(" || c === "[" || c === "{") depth++;
    else if (c === ")" || c === "]" || c === "}") depth--;
    else if (c === "," && depth === 0) {
      parts.push(text.slice(from, i));
      from = i + 1;
    }
  }
  if (text.slice(from).trim()) parts.push(text.slice(from));
  return parts;
}

/**
 * The import specifiers a module's code loads (static, re-export, and dynamic
 * `import(…)` with a literal inside its argument).
 */
export function importSpecifiers(code, literals) {
  return importLiterals(code).map((n) => literals[n].value);
}

/** The placeholder numbers of the import specifiers in lexed `code`. */
function importLiterals(code) {
  const specs = [];
  const add = (n) => specs.push(Number(n));
  for (const m of code.matchAll(/\b(?:import|export)\b[^;()"`]*?\bfrom\s*"@L(\d+)@"/g)) add(m[1]);
  for (const m of code.matchAll(/(?:^|[^\w$.])import\s*"@L(\d+)@"/g)) add(m[1]);
  for (const m of code.matchAll(/(?:^|[^\w$.])import\s*\(/g)) {
    // The argument span of import(…), balanced.
    let i = m.index + m[0].length;
    let depth = 1;
    const start = i;
    while (i < code.length && depth > 0) {
      if (code[i] === "(") depth++;
      else if (code[i] === ")") depth--;
      i++;
    }
    for (const p of code.slice(start, i - 1).matchAll(PLACEHOLDER)) add(p[1]);
  }
  return specs;
}

/**
 * Why a module's own code needs a browser or a hub (empty if it needs none),
 * not following its local imports.
 * @param {string} src
 * @returns {{ reasons: string[], specs: string[] }}
 */
export function ownReasons(src) {
  const { code, literals } = lex(src);
  const reasons = [];
  const specLiterals = new Set(importLiterals(code));
  const specs = [...specLiterals].map((n) => literals[n].value);
  for (const spec of specs) if (isHelperSpecifier(spec)) reasons.push(`imports ${spec}`);

  const ENV = /^(?:CHROME|HUB|PILL_HUB)$/;
  for (const m of code.matchAll(/\bprocess\s*\.\s*env\s*\.\s*([\w$]+)/g)) {
    if (ENV.test(m[1])) reasons.push(`reads process.env.${m[1]}`);
  }
  for (const m of code.matchAll(/\bprocess\s*\.\s*env\s*\[\s*"@L(\d+)@"\s*\]/g)) {
    const name = literals[Number(m[1])].value;
    if (ENV.test(name)) reasons.push(`reads process.env.${name}`);
  }
  for (const m of code.matchAll(/\{([^{}]*)\}\s*=\s*process\s*\.\s*env\b/g)) {
    for (const name of m[1].split(",").map((s) => s.split(/[:=]/)[0].replace(/^\s*\.\.\./, "").trim())) {
      if (ENV.test(name)) reasons.push(`reads process.env.${name}`);
    }
  }

  const { contexts, calls } = scanCalls(code);
  const cp = childProcessNames(code, literals);
  for (const { callee, args } of calls) {
    const parts = callee.split(".");
    const kind = parts.length === 1 ? cp.named.get(callee) : parts.length === 2 && cp.spaces.has(parts[0]) && CHILD_PROCESS_RUNS.has(parts[1]) ? parts[1] : undefined;
    if (!kind) continue;
    for (const v of spawnedBrowserOrHub(code, literals, args, kind)) reasons.push(`spawns ${JSON.stringify(v)}`);
  }
  literals.forEach((l, n) => {
    if (l.kind === "regex" || specLiterals.has(n)) return;
    const calls = contexts.get(n) ?? [];
    // A path or flag is one word: a title or message that says it ("needs target/release/pill-hub") runs nothing.
    if (reasons.includes(`spawns ${JSON.stringify(l.value)}`)) return;
    if (!/\s/.test(l.value) && HUB_OR_BROWSER_LITERAL.test(l.value) && !calls.some((callee) => INSPECTING.test(callee))) {
      reasons.push(`names ${JSON.stringify(l.value)}`);
    }
  });
  return { reasons: [...new Set(reasons)], specs };
}

/** Resolve a relative specifier from `file` to a local .mjs/.js file under `root`, if there is one. */
function resolveLocal(file, spec, root) {
  if (!spec.startsWith("./") && !spec.startsWith("../")) return null;
  const clean = spec.replace(/[?#].*$/, "");
  const target = resolve(dirname(file), clean);
  if (!target.startsWith(root + sep)) return null;
  if (!/\.(?:mjs|js)$/.test(target)) return null;
  return existsSync(target) ? target : null;
}

/**
 * A module's own reasons and its local imports, read once per file.
 * @param {string} file
 * @param {{ root: string, modules: Map<string, { reasons: string[], locals: { spec: string, file: string }[] }> }} ctx
 */
function moduleInfo(file, ctx) {
  let info = ctx.modules.get(file);
  if (info) return info;
  const { reasons, specs } = ownReasons(readFileSync(file, "utf8"));
  const locals = [];
  for (const spec of specs) {
    if (isHelperSpecifier(spec)) continue;
    const local = resolveLocal(file, spec, ctx.root);
    if (local) locals.push({ spec, file: local });
  }
  info = { reasons, locals };
  ctx.modules.set(file, info);
  return info;
}

/**
 * Why a file needs a browser or a hub, following its local imports (empty: it
 * needs neither). Each module's own reasons are read once (`modules`, shared);
 * what a file reaches is walked afresh from it, so an import cycle never makes
 * the answer depend on which file was asked first.
 * @param {string} file absolute path
 * @param {{ root?: string, modules?: Map<string, any> }} [opts] `root`: local imports outside it are not followed (default: the app)
 * @returns {string[]}
 */
export function needsBrowserOrHub(file, opts = {}) {
  const ctx = { root: resolve(opts.root ?? APP), modules: opts.modules ?? new Map() };
  const visited = new Set([file]);
  // The first reason a module reaches, through its own code or its imports, or null.
  const reach = (from) => {
    const info = moduleInfo(from, ctx);
    if (info.reasons.length) return info.reasons[0];
    for (const { spec, file: next } of info.locals) {
      if (visited.has(next)) continue;
      visited.add(next);
      const why = reach(next);
      if (why) return `imports ${spec} (${why})`;
    }
    return null;
  };
  const own = moduleInfo(file, ctx);
  const all = [...own.reasons];
  for (const { spec, file: next } of own.locals) {
    if (visited.has(next)) continue;
    visited.add(next);
    const why = reach(next);
    if (why) all.push(`imports ${spec} (${why})`);
  }
  return all;
}

/**
 * The test files in `dir` (test/*.test.mjs) and those kept beside the code they test (`src/` under `root`, at any
 * depth), split into browser-free and not. One in src/ that a file in `dir` imports runs there, so is not listed again.
 * @param {string} [dir]
 * @param {string} [root] local imports outside it are not followed (default: the app)
 */
export function classify(dir = resolve(APP, "test"), root = APP) {
  const modules = new Map();
  const isTest = (f) => f.endsWith(".test.mjs");
  const files = readdirSync(dir).filter(isTest).map((f) => ({ rel: `${basename(dir)}/${f}`, file: resolve(dir, f) }));
  const imported = new Set(files.flatMap(({ file }) => moduleInfo(file, { root, modules }).locals.map((l) => l.file)));
  const src = resolve(root, "src");
  for (const f of existsSync(src) ? readdirSync(src, { recursive: true }).filter(isTest) : []) {
    const file = join(src, f);
    if (!imported.has(file)) files.push({ rel: `src/${f.split(sep).join("/")}`, file });
  }
  files.sort((a, b) => (a.rel < b.rel ? -1 : 1));
  const unit = [];
  const excluded = [];
  for (const { rel, file } of files) {
    const reasons = needsBrowserOrHub(file, { root, modules });
    if (reasons.length) excluded.push({ file: rel, reasons });
    else unit.push(rel);
  }
  return { unit, excluded };
}

if (runDirectly(import.meta.url)) {
  const args = new Set(process.argv.slice(2));
  const { unit, excluded } = classify();
  if (args.has("--explain")) {
    for (const { file, reasons } of excluded) console.error(`${file}: ${reasons.join("; ")}`);
  }
  if (args.has("--excluded")) {
    for (const { file } of excluded) console.log(file);
  } else {
    if (unit.length === 0) {
      console.error("list-unit-tests: no browser-free test file found");
      process.exit(1);
    }
    for (const file of unit) console.log(file);
  }
}
