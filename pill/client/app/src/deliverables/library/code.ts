// A code file's specimen: its first lines that say something. A licence, a shebang and the imports are passed over for the
// first line of the file's own; a file written on one line is laid out. Its words are told apart by one small scanner for
// every language here (comments, strings, numbers, keywords, names), in the app's own code tones: no highlighter, no
// grammar and no shadow root is loaded for a tile. Pure.

import { extensionOf } from "../office/officeFormats";
import { laysOut } from "./bounds";
import type { CodeLine, Specimen, Tone } from "./specimen";

type Code = Extract<Specimen, { k: "code" }>;
type Diff = Extract<Specimen, { k: "diff" }>;

/** The lines a tile shows, and the most of one drawn. */
const LINES_MOST = 14;
const LINE_MOST = 96;
const HEAD_MOST = 64_000;
/** The most of a line looked at: a file on one line is one line, and is never read end to end a character at a time. */
const LOOKED_MOST = 1_000;

/** How a language writes a comment, and which words are its own. */
type Style = "c" | "hash" | "sql" | "xml" | "lua" | "json" | "css" | "none";
const LANGS: Record<string, [string, Style]> = {
  ts: ["TypeScript", "c"], tsx: ["TypeScript", "c"], js: ["JavaScript", "c"], jsx: ["JavaScript", "c"], mjs: ["JavaScript", "c"], cjs: ["JavaScript", "c"],
  rs: ["Rust", "c"], go: ["Go", "c"], java: ["Java", "c"], kt: ["Kotlin", "c"], kts: ["Kotlin", "c"], swift: ["Swift", "c"], c: ["C", "c"], h: ["C", "c"],
  cc: ["C++", "c"], cpp: ["C++", "c"], hpp: ["C++", "c"], cs: ["C#", "c"], php: ["PHP", "c"], scala: ["Scala", "c"], dart: ["Dart", "c"], zig: ["Zig", "c"], proto: ["Protobuf", "c"], groovy: ["Groovy", "c"], gradle: ["Gradle", "c"],
  css: ["CSS", "css"], scss: ["Sass", "c"], less: ["Less", "c"],
  py: ["Python", "hash"], rb: ["Ruby", "hash"], sh: ["Shell", "hash"], bash: ["Shell", "hash"], zsh: ["Shell", "hash"], fish: ["Shell", "hash"], ps1: ["PowerShell", "hash"],
  yaml: ["YAML", "hash"], yml: ["YAML", "hash"], toml: ["TOML", "hash"], ini: ["Config", "hash"], cfg: ["Config", "hash"], conf: ["Config", "hash"], env: ["Config", "hash"], tf: ["Terraform", "hash"], hcl: ["HCL", "hash"],
  r: ["R", "hash"], jl: ["Julia", "hash"], pl: ["Perl", "hash"], ex: ["Elixir", "hash"], exs: ["Elixir", "hash"], nim: ["Nim", "hash"], nix: ["Nix", "hash"], dockerfile: ["Dockerfile", "hash"], makefile: ["Makefile", "hash"], cmake: ["CMake", "hash"], graphql: ["GraphQL", "hash"], gql: ["GraphQL", "hash"],
  sql: ["SQL", "sql"], lua: ["Lua", "lua"], hs: ["Haskell", "sql"],
  xml: ["XML", "xml"], vue: ["Vue", "xml"], svelte: ["Svelte", "xml"], astro: ["Astro", "xml"],
  json: ["JSON", "json"], jsonl: ["JSON Lines", "json"], ndjson: ["JSON Lines", "json"], sarif: ["SARIF", "json"],
  log: ["Log", "none"], lock: ["Lockfile", "none"], mmd: ["Mermaid", "none"], mermaid: ["Mermaid", "none"],
};

const KEYWORDS = new Set(
  (
    "abstract and as async await break case catch class const continue crate debugger def default defer del delete do elif else end enum except export extends extern final finally fn for foreach from func function global go goto guard if impl implements import in instanceof interface internal is lambda let loop match mod module move mut namespace new not or override package pass private protected protocol pub public raise readonly record ref return sealed select self static struct super switch template then this throw throws trait try type typealias typedef typeof union unless unsafe until use using val var virtual void where while with yield " +
    "alter begin by create cross distinct drop exists group having index inner insert into join key left limit null on order outer primary references right set table update values view"
  ).split(" "),
);
const LITERAL = new Set(["true", "false", "null", "none", "nil", "undefined", "nan"]);
/** What comes before the name of a thing being made. */
const MAKES = /(?:^|[^\p{L}\p{N}_])(?:class|def|fn|func|function|struct|enum|trait|interface|type|module|namespace)\s*\*?\s*$/u;

/** What a line leaves open for the next: a block comment, or a string over several lines (its closer). */
type Open = { close: string; t: Tone } | null;

const WORD = /[\p{L}_$][\p{L}\p{N}_$-]*/uy;
const NUMBER = /(?:0[xob][\da-f_]+|\d[\d_]*(?:\.\d+)?(?:e[-+]?\d+)?)(?:[a-z%]{0,4})\b/iy;

/** A line's runs of one tone, and what it leaves open. */
export function toneLine(text: string, style: Style, open: Open = null): { runs: CodeLine["runs"]; open: Open } {
  const runs: CodeLine["runs"] = [];
  const put = (t: Tone, s: string) => {
    if (!s) return;
    const last = runs[runs.length - 1];
    if (last && last.t === t) last.s += s;
    else runs.push({ t, s });
  };
  let i = 0;
  if (open) {
    const end = text.indexOf(open.close);
    if (end < 0) return { runs: [{ t: open.t, s: text }], open };
    put(open.t, text.slice(0, end + open.close.length));
    i = end + open.close.length;
  }
  if (style === "none") return { runs: [{ t: "", s: text }], open: null };
  while (i < text.length) {
    const c = text[i]!;
    const two = text.slice(i, i + 2);
    const line = (style === "c" && two === "//") || (style === "hash" && c === "#" && (i === 0 || /\s/.test(text[i - 1]!))) || ((style === "sql" || style === "lua") && two === "--");
    if (line) {
      put("c", text.slice(i));
      return { runs, open: null };
    }
    const block = (style === "c" || style === "css" || style === "sql") && two === "/*" ? "*/" : style === "xml" && text.startsWith("<!--", i) ? "-->" : "";
    if (block) {
      const end = text.indexOf(block, i + 2);
      if (end < 0) {
        put("c", text.slice(i));
        return { runs, open: { close: block, t: "c" } };
      }
      put("c", text.slice(i, end + block.length));
      i = end + block.length;
      continue;
    }
    if (c === '"' || c === "'" || c === "`") {
      const triple = text.startsWith(c.repeat(3), i) && style === "hash" ? c.repeat(3) : "";
      const close = triple || c;
      let j = i + close.length;
      while (j < text.length && !text.startsWith(close, j)) j += text[j] === "\\" ? 2 : 1;
      if (j >= text.length && (triple || c === "`")) {
        put("s", text.slice(i));
        return { runs, open: { close, t: "s" } };
      }
      // An apostrophe in words (`don't`), or a lifetime (`'a`), opens nothing.
      if (j >= text.length && c === "'") {
        put("", c);
        i++;
        continue;
      }
      const end = Math.min(text.length, j + close.length);
      // JSON's and YAML's keys are written as strings, and read as names.
      put(/^\s*:/.test(text.slice(end)) && (style === "json" || style === "hash") ? "p" : "s", text.slice(i, end));
      i = end;
      continue;
    }
    NUMBER.lastIndex = i;
    const num = /\d/.test(c) && !/[\p{L}_$]/u.test(text[i - 1] ?? "") ? NUMBER.exec(text) : null;
    if (num) {
      put("n", num[0]);
      i += num[0].length;
      continue;
    }
    WORD.lastIndex = i;
    const word = WORD.exec(text);
    if (word) {
      let w = word[0];
      // A dash belongs to a name only where names carry one: in CSS, markup and settings, never in `a-b`.
      if (w.includes("-") && style !== "css" && style !== "xml" && style !== "hash") w = w.slice(0, w.indexOf("-"));
      const after = text.slice(i + w.length);
      const before = text.slice(0, i).trimEnd();
      const low = w.toLowerCase();
      const named = (style === "hash" && /^\s*[:=](?!=)/.test(after) && !before) || (style === "css" && /^\s*:/.test(after)) || (style === "c" && /^\??:(?!:)/.test(after)) || (style === "xml" && /^=/.test(after));
      const own = !before.endsWith(".") && style !== "css" && style !== "xml" && style !== "json" && KEYWORDS.has(style === "sql" ? low : w);
      const t: Tone = named
        ? "p"
        : MAKES.test(before + " ") && style !== "css" && style !== "sql"
          ? "f"
          : LITERAL.has(low) && style !== "xml"
            ? "n"
            : own
              ? "k"
              : (style === "xml" && /<\/?$/.test(before)) || /^\(/.test(after) || (/^[A-Z]/.test(w) && style !== "hash" && style !== "sql")
                ? "f"
                : "";
      put(t, w);
      i += w.length;
      continue;
    }
    // A bracket, an operator, a comma: quieter than the words between them.
    put(/\s/.test(c) ? (runs[runs.length - 1]?.t ?? "") : "c", c);
    i++;
  }
  return { runs, open: null };
}

const styleOf = (ext: string): [string, Style] => (Object.hasOwn(LANGS, ext) ? LANGS[ext]! : [ext ? ext.toUpperCase() : "Text", "c"]);

/** The first line of the file's own: past a shebang, a licence, a module's opening comment only when it is one, and its imports. */
function openingLine(lines: readonly string[], style: Style): number {
  if (style === "json" || style === "none" || style === "xml") return 0;
  const LEGAL = /licen[cs]e|copyright|spdx|all rights reserved|eslint|prettier|@ts-|generated/i;
  const comment = (s: string) => /^\s*(\/\/|\/\*|\*|#(?!\[|!\[|include|define)|--)/.test(s);
  const brings = (s: string) => /^\s*(import\b|from\s+\S+\s+import\b|use\s+[\w:{]|using\s+[\w.]+;|#include\b|require\(|const\s+[\w{},\s]+=\s*require\(|package\s+[\w.]+;?\s*$|"use (strict|client|server)")/.test(s);
  let i = 0;
  if (/^#!/.test(lines[0] ?? "")) i++;
  for (;;) {
    while (i < lines.length && !lines[i]!.trim()) i++;
    const from = i;
    if (comment(lines[i] ?? "")) {
      let j = i;
      // A block's lines are its comment until one of them closes it.
      let open = /^\s*\/\*/.test(lines[i]!);
      while (j < lines.length && (comment(lines[j]!) || open)) if (lines[j++]!.includes("*/")) open = false;
      if (LEGAL.test(lines.slice(i, j).join("\n"))) i = j;
    } else if (brings(lines[i] ?? "")) {
      // An import laid over several lines ends where its bracket does.
      let depth = 0;
      do {
        for (const c of lines[i]!) depth += c === "{" || c === "(" ? 1 : c === "}" || c === ")" ? -1 : 0;
        i++;
      } while (i < lines.length && depth > 0);
    }
    if (i === from) break;
  }
  // A file of nothing else is shown from its top.
  return i >= lines.length - 1 ? 0 : i;
}

/** The same lines without the imports that follow a module's own opening words: what it says of itself, then what it does. */
function pastImports(lines: readonly string[], style: Style): readonly string[] {
  if (style !== "hash" && style !== "c") return lines;
  const quote = /^\s*("""|''')/.exec(lines[0] ?? "")?.[1];
  if (!quote) return lines;
  let i = 0;
  if (lines[0]!.trim().length < 6 || !lines[0]!.trimEnd().endsWith(quote)) while (++i < lines.length && !lines[i]!.includes(quote));
  const rest = lines.slice(i + 1);
  const from = openingLine(rest, style);
  return from > 0 ? [...lines.slice(0, i + 1), "", ...rest.slice(from)] : lines;
}

function toned(lines: readonly string[], style: Style): CodeLine[] {
  const body = lines.map((l) => l.replace(/\t/g, "  ").trimEnd());
  // What every line is set in by is dropped, and never two blank lines together: the tile's few are all of the file's own.
  const least = Math.min(...body.filter(Boolean).map((l) => l.length - l.trimStart().length), 40);
  const out: CodeLine[] = [];
  let open: Open = null;
  for (const l of body) {
    if (out.length >= LINES_MOST) break;
    const text = l.slice(Number.isFinite(least) ? least : 0);
    if (!text && !out[out.length - 1]?.runs.length) continue;
    const indent = text.length - text.trimStart().length;
    const got = toneLine(text.trimStart().slice(0, LINE_MOST), style, open);
    open = got.open;
    out.push({ runs: got.runs, indent });
  }
  while (out.length && !out[out.length - 1]!.runs.some((r) => r.s.trim())) out.pop();
  return out;
}

/** A JSON document laid out as it is read, two spaces a step; its own text when it is not one, or is too long to. */
export function layOutJson(text: string): string {
  if (/\n\s+"/.test(text.slice(0, 2_000)) || text.length > 2_000_000 || !laysOut(text)) return text;
  try {
    return JSON.stringify(JSON.parse(text), null, 2);
  } catch {
    return text;
  }
}

export function readCode(source: string, name: string): Code {
  const base = name.slice(name.lastIndexOf("/") + 1);
  const ext = extensionOf(base) || base.toLowerCase();
  const [lang, style] = styleOf(ext);
  const text = style === "json" && ext !== "jsonl" && ext !== "ndjson" ? layOutJson(source) : source;
  const all = text.slice(0, HEAD_MOST).split(/\r?\n/).map((l) => l.slice(0, LOOKED_MOST));
  let count = 1;
  for (let i = text.indexOf("\n"); i >= 0; i = text.indexOf("\n", i + 1)) count++;
  if (text.endsWith("\n")) count--;
  return { k: "code", lang, lines: toned(pastImports(all.slice(openingLine(all, style)), style), style), count: Math.max(1, count) };
}

/** A change: its files named, and what each adds and takes away, from the first line that does. */
export function readDiff(source: string): Diff {
  const lines: CodeLine[] = [];
  let [added, removed, files] = [0, 0, 0];
  let style: Style = "c";
  const all = source.split(/\r?\n/);
  for (let i = 0; i < all.length; i++) {
    const l = (all[i] = all[i]!.slice(0, LOOKED_MOST));
    const file = /^\+\+\+ (?:b\/)?(.+?)(?:\t.*)?$/.exec(l);
    if (/^--- /.test(l) && /^\+\+\+ /.test(all[i + 1] ?? "")) continue;
    if (file && /^--- /.test(all[i - 1] ?? "")) {
      files++;
      const path = file[1] === "/dev/null" ? /^--- (?:a\/)?(.+?)(?:\t.*)?$/.exec(all[i - 1]!)![1]! : file[1]!;
      style = styleOf(extensionOf(path))[1];
      if (lines.length < LINES_MOST) lines.push({ runs: [{ t: "", s: path.slice(-LINE_MOST * 2) }], indent: 0, sign: "f" });
      continue;
    }
    if (/^(diff |index |new file|deleted file|similarity|rename |old mode|new mode|Binary )/.test(l)) continue;
    const at = /^@@ [^@]*@@ ?(.*)$/.exec(l);
    if (at) {
      if (lines.length < LINES_MOST && at[1]) lines.push({ runs: [{ t: "c", s: at[1].slice(0, LINE_MOST) }], indent: 0, sign: "@" });
      continue;
    }
    const sign = l[0] === "+" ? "+" : l[0] === "-" ? "-" : undefined;
    if (sign === "+") added++;
    if (sign === "-") removed++;
    if (lines.length >= LINES_MOST || (!sign && l[0] !== " ")) continue;
    const text = l.slice(1).replace(/\t/g, "  ").trimEnd();
    if (!text && !sign) continue;
    lines.push({ runs: toneLine(text.trimStart().slice(0, LINE_MOST), style).runs, indent: text.length - text.trimStart().length, ...(sign ? { sign } : {}) });
  }
  return { k: "diff", lines, added, removed, files: Math.max(1, files) };
}
