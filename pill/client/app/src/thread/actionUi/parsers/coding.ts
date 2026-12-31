// A file read or changed, files listed, code searched, a command run. A patch's lines carry the file's own numbers only
// where the patch says them (`@@ -61,7 +61,16 @@`): an edit given as its words before and after has none, so none are
// drawn.

import { parsePatch } from "../../../md/patch";
import { patchFiles } from "../../actionFile";
import { absoluteIn } from "../../../files/fileLinks";
import "../../../i18n/catalogs/en/thread";
import type { ActionPresentation, Fact, FileRow, MatchFile, Section } from "../types";
import { counted, exitSaid, say } from "../words";
import { LIST_MOST, fact, isOwn, nodeChip } from "./core";
import { bag, isCut, jsonOf, word } from "./universal";
import type { Bag, Kept, ToolCall } from "./universal";

type Shown = Omit<ActionPresentation, "raw">;

/** `before` and `after` as one hunk, the lines both share at either end kept as context. */
export function patchOf(before: string, after: string): string {
  const a = before ? before.replace(/\n$/, "").split("\n") : [];
  const b = after ? after.replace(/\n$/, "").split("\n") : [];
  let head = 0;
  while (head < a.length && head < b.length && a[head] === b[head]) head++;
  let foot = 0;
  while (foot < a.length - head && foot < b.length - head && a[a.length - 1 - foot] === b[b.length - 1 - foot]) foot++;
  const lines = [...a.slice(0, head).map((l) => ` ${l}`), ...a.slice(head, a.length - foot).map((l) => `-${l}`), ...b.slice(head, b.length - foot).map((l) => `+${l}`), ...(foot ? a.slice(-foot).map((l) => ` ${l}`) : [])];
  return `@@ -${a.length ? 1 : 0},${a.length} +${b.length ? 1 : 0},${b.length} @@\n${lines.join("\n")}`;
}

/** The patch's first `most` lines, its last hunk's header counted again for what is left of it. */
export function clipPatch(patch: string, most: number): string {
  let left = most;
  const out: string[] = [];
  for (const h of parsePatch(patch)) {
    if (left <= 0) break;
    const lines = h.lines.slice(0, left);
    left -= lines.length;
    const was = lines.filter((l) => l.kind !== "+").length;
    const is = lines.filter((l) => l.kind !== "-").length;
    out.push(`@@ -${h.oldStart},${was} +${h.newStart},${is} @@`, ...lines.map((l) => `${l.kind}${l.text}`));
  }
  return out.join("\n");
}

/** The tools that change a file. */
export const EDITS = /^(?:edit_?file|write_?file|apply_?patch|edit|write|str_replace)$/i;

/** Whether the node cut what a script's or a subagent's edit was given (`clip_input`, `entries.rs`): each text it cut ends in `…`, and what it left out is counted under one. */
const clipped = (a: Bag): boolean => a["\u2026"] !== undefined || ["patch", "diff", "patchText", "patch_text", "input", "old_string", "new_string", "content"].some((k) => word(a[k]).endsWith("\u2026"));

/** One file of a patch: its hunks, each as `clipPatch` reads one, and whether they say where in the file they are. */
interface FilePart {
  path: string;
  from: string;
  note: "" | "new" | "deleted";
  hunks: string[];
  numbered: boolean;
  added: number;
  removed: number;
}

/** The longest patch read file by file, and the most files of one. */
const PATCH_MOST = 1_000_000;
const PATCH_FILES_MOST = 300;
/** The most changes drawn: past it a file is its path and its lines alone. */
const CHANGES_MOST = 30;

const HUNK_AT = /^@@ -(\d{1,9})(?:,(\d{1,9}))? \+(\d{1,9})(?:,(\d{1,9}))? @@/;

/**
 * A patch as its files: `apply_patch`'s own form (`*** Update File: …`, whose hunks say no line of the file), or a
 * unified diff. Null for one that is not whole or not understood in any line: half a change is never drawn as all of it.
 */
export function patchParts(patch: string): FilePart[] | null {
  if (patch.length > PATCH_MOST) return null;
  const lines = patch.split("\n").map((l) => (l.endsWith("\r") ? l.slice(0, -1) : l));
  const parts = lines.some((l) => l.startsWith("*** ")) ? ownForm(lines) : unifiedForm(lines);
  if (!parts?.length || parts.length > PATCH_FILES_MOST || parts.some((p) => !p.path)) return null;
  // Read as the thread reads which files a patch is of: one it names and this does not is a patch misread.
  const found = new Set(parts.flatMap((p) => [p.path, p.from]));
  return patchFiles(patch).every((f) => found.has(f)) ? parts : null;
}

const partOf = (path: string, note: FilePart["note"] = "", numbered = false): FilePart => ({ path: path.trim(), from: "", note, hunks: [], numbered, added: 0, removed: 0 });

function ownForm(lines: readonly string[]): FilePart[] | null {
  const parts: FilePart[] = [];
  let hunk: string[] = [];
  const end = () => {
    const part = parts.at(-1);
    if (!hunk.length || !part) return;
    const added = hunk.filter((l) => l[0] === "+").length;
    const removed = hunk.filter((l) => l[0] === "-").length;
    const old = hunk.length - added;
    const now = hunk.length - removed;
    part.hunks.push(`@@ -${old ? 1 : 0},${old} +${now ? 1 : 0},${now} @@\n${hunk.join("\n")}`);
    part.added += added;
    part.removed += removed;
    hunk = [];
  };
  for (const [at, line] of lines.entries()) {
    const head = /^\*\*\* (Add File|Update File|Delete File|Move to|Begin Patch|End Patch|End of File)(?:: ?(.*))?$/.exec(line.trimEnd());
    const part = parts.at(-1);
    if (head) {
      const path = head[2] ?? "";
      if (head[1] === "End of File") continue;
      end();
      if (head[1] === "Move to") {
        if (!part || part.from) return null;
        part.from = part.path;
        part.path = path.trim();
      } else if (head[1]!.endsWith(" File")) parts.push(partOf(path, head[1] === "Add File" ? "new" : head[1] === "Delete File" ? "deleted" : ""));
    } else if (line.startsWith("@@")) end();
    else if (part && /^[ +-]/.test(line)) hunk.push(line);
    // A blank line of context may have lost its space; one at the patch's end is none of it.
    else if (line === "" && part && at < lines.length - 1 && hunk.length) hunk.push(" ");
    else if (line.trim()) return null;
  }
  end();
  return parts;
}

/** A name on a `---` or `+++` line: up to a tab, less Git's `a/` or `b/`. */
const nameAt = (rest: string, side: "a/" | "b/"): string => {
  const name = rest.split("\t", 1)[0]!.trim();
  return name.startsWith(side) ? name.slice(2) : name;
};

function unifiedForm(lines: readonly string[]): FilePart[] | null {
  const parts: FilePart[] = [];
  let hunk: string[] = [];
  let oldLeft = 0;
  let newLeft = 0;
  let named = false;
  let old = "";
  for (const line of lines) {
    const part = parts.at(-1);
    if (oldLeft > 0 || newLeft > 0) {
      const mark = line[0] ?? " ";
      if (mark === "\\") continue;
      if (mark === "-" && oldLeft > 0) (oldLeft--, part!.removed++);
      else if (mark === "+" && newLeft > 0) (newLeft--, part!.added++);
      else if (mark === " " && oldLeft > 0 && newLeft > 0) (oldLeft--, newLeft--);
      // Its header counts lines that are not there: cut short, or edited by hand.
      else return null;
      hunk.push(line || " ");
      if (!oldLeft && !newLeft) part!.hunks.push(hunk.join("\n"));
      continue;
    }
    const at = HUNK_AT.exec(line);
    if (at) {
      if (!part) return null;
      oldLeft = at[2] === undefined ? 1 : Number(at[2]);
      newLeft = at[4] === undefined ? 1 : Number(at[4]);
      hunk = [at[0]];
    } else if (line.startsWith("diff --git ")) {
      // Its name is on the lines under it, or where none are (a mode, a picture) the second half of this one.
      const half = line.lastIndexOf(" b/");
      parts.push(partOf(half > 0 ? line.slice(half + 3) : "", "", true));
      named = false;
      old = "";
    } else if (line.startsWith("--- ")) {
      if (!part || named || part.hunks.length) parts.push(partOf("", "", true));
      named = true;
      old = nameAt(line.slice(4), "a/");
    } else if (line.startsWith("+++ ")) {
      if (!part || !old) return null;
      const now = nameAt(line.slice(4), "b/");
      part.path = now === "/dev/null" ? old : now;
      part.note = now === "/dev/null" ? "deleted" : old === "/dev/null" ? "new" : part.note;
    } else if (part && line.startsWith("rename from")) part.from = line.slice(11).trim();
    else if (part && line.startsWith("rename to ")) part.path = line.slice(10).trim();
    else if (part && line.startsWith("new file mode")) part.note = "new";
    else if (part && line.startsWith("deleted file mode")) part.note = "deleted";
    // A hunk that says no line of its file is no unified diff's.
    else if (line.startsWith("@@")) return null;
    // A line past what its header counts is still of the change: counted short, none of it is. `-- ` ends a mailed patch.
    else if (part?.hunks.length && /^[ +-]/.test(line) && line !== "-- ") return null;
  }
  return oldLeft > 0 || newLeft > 0 ? null : parts;
}

/** A patch file by file: each its path and its own lines over its change. One file alone is the drawer's subject. `elsewhere`: another server changed them, and none is this machine's to open. */
function filesChanged(parts: readonly FilePart[], elsewhere: boolean): Shown {
  const several = parts.length > 1;
  const noteOf = (p: FilePart) => (p.from ? say("thread.native.tool.movedFrom", { path: p.from }) : p.note ? say(p.note === "new" ? "thread.native.tool.new" : "thread.native.tool.deleted") : "");
  const sections = parts.flatMap((p, nth): Section[] => {
    const note = noteOf(p);
    const head = several || note ? { added: p.added, removed: p.removed, ...(note ? { note } : {}), ...(elsewhere || p.note === "deleted" ? { gone: true } : {}) } : undefined;
    // Hunks that say no line of the file have no order to be put in: each is a change of its own.
    const drawn = nth >= CHANGES_MOST ? [] : p.numbered && p.hunks.length ? [p.hunks.join("\n")] : p.hunks;
    const all = drawn.map((patch): Section => ({ kind: "diff", path: p.path, patch, numbered: p.numbered, lines: parsePatch(patch).reduce((n, h) => n + h.lines.length, 0) }));
    if (!head) return all;
    const [first] = all;
    return first?.kind === "diff" ? [{ ...first, head }, ...all.slice(1)] : [{ kind: "diff", path: p.path, patch: "", numbered: false, lines: 0, head }];
  });
  return {
    chip: { delta: { added: parts.reduce((n, p) => n + p.added, 0), removed: parts.reduce((n, p) => n + p.removed, 0) } },
    subject: several ? { text: counted("file", parts.length) } : { text: parts[0]!.path, mono: true },
    facts: [],
    sections,
  };
}

/**
 * `kept`: what the call was given may have been cut. A change is counted only from all of it, else as `delta` says, which
 * the node read before the cut. A new file's first lines are shown, and an edit cut on either side is left to its words:
 * lines it lost would read as lines taken out.
 */
export function fileChange(call: ToolCall, kept = false, delta?: { added: number; removed: number }): Omit<ActionPresentation, "raw"> | null {
  if (!EDITS.test(call.tool)) return null;
  const a: Bag = call.args;
  const given = word(a.patch) || word(a.diff) || word(a.patchText) || word(a.patch_text) || (/patch/i.test(call.tool) ? word(a.input) : "");
  const path = word(a.path) || word(a.file_path) || (Array.isArray(a.paths) && a.paths.length === 1 ? word(a.paths[0]) : "");
  const short = kept && clipped(a);
  // Several files in one patch, or one in `apply_patch`'s own form: each its own change. Cut, it is left to its words.
  if (!path || /^\*\*\* /m.test(given) || (given.match(/^\+\+\+ /gm)?.length ?? 0) > 1) {
    const parts = given && !short ? patchParts(given) : null;
    return parts && filesChanged(parts, !isOwn(call));
  }
  const numbered = /^@@ -\d/m.test(given);
  const old = word(a.old_string);
  const now = word(a.new_string) || word(a.content);
  if (short && (given || old || word(a.new_string))) return null;
  const patch = numbered ? given : old || now ? patchOf(old, now) : "";
  const lines = parsePatch(patch).flatMap((h) => h.lines);
  if (!lines.length) return null;
  return {
    chip: short ? (delta ? { delta } : null) : { delta: { added: lines.filter((l) => l.kind === "+").length, removed: lines.filter((l) => l.kind === "-").length } },
    subject: { text: path, mono: true },
    facts: [],
    sections: [{ kind: "diff", path, patch, numbered, lines: lines.length }],
  };
}

/** `path:line:text`, as grep and ripgrep print it, gathered by file. */
export function readMatches(output: string): MatchFile[] | null {
  const files = new Map<string, MatchFile>();
  // A file with Windows' line ends has its `\r` at each line's end: no part of what was found.
  const lines = output.split("\n").map((l) => (l.endsWith("\r") ? l.slice(0, -1) : l)).filter((l) => l.trim());
  for (const l of lines) {
    const m = /^([^:\s][^:]*):(\d+)[:-](.*)$/.exec(l);
    // In a search of one file its line's number is first, and what looks like a line's is the file's own (`7:12:30:01 …`).
    if (!m || /^\d+$/.test(m[1]!)) return null;
    const f = files.get(m[1]!) ?? { path: m[1]!, lines: [] };
    f.lines.push({ n: Number(m[2]), text: m[3]! });
    files.set(f.path, f);
  }
  return files.size ? [...files.values()] : null;
}

/** A tool that searches code, by its name. */
export const searchesCode = (tool: string): boolean => /^(?:search|grep)$/i.test(tool);

/** The machine a call named or its answer says, and that machine as its drawer may say it: a name, never an id. */
const nodeOf = (call: ToolCall, answer: Bag | null): string => word(answer?.node) || word(call.args.node);
const machine = (call: ToolCall): Fact[] => (/^nod_/.test(word(call.args.node)) ? [] : fact(say("thread.native.fact.machine"), word(call.args.node)));

// ------------------------------------------------------------------------------------------------------- a file read

/** The tools that read one file. */
const READS = /^(?:read_?file|read|view_?file|view|files_read_from_node)$/i;
const numberOf = (v: unknown): number => (typeof v === "number" && Number.isSafeInteger(v) && v > 0 ? v : 0);

/**
 * Lines a tool put the file's own numbers before (`     7\tuse …`, `7→use …`), without them. Null where any line has
 * none, or one out of its order: they are the file's words then. `loose`: `7\tuse …` and `7: use …` too, which a table or
 * a list may be written as itself, so never for a file of such a kind.
 */
export function numberedLines(text: string, loose = false): { start: number; lines: string[] } | null {
  const lines: string[] = [];
  let start = 0;
  for (const line of text.split("\n")) {
    const m = /^( {0,8}\d{1,7})(\t|\u2192|: ?)/.exec(line);
    // A table's first column may count too: a tab's number is set to the right, six wide, as `cat -n` sets it.
    if (!m || (!loose && ((m[2] === "\t" && m[1]!.length < 6) || m[2]![0] === ":"))) return null;
    const n = Number(m[1]);
    if (!lines.length) start = n;
    else if (n !== start + lines.length) return null;
    lines.push(line.slice(m[0].length));
  }
  // One line alone is in no order to tell by, but a file's first.
  return start > 0 && (!loose || lines.length > 1 || start === 1 || /^ {5}|\u2192/.test(text)) ? { start, lines } : null;
}

/** Files whose own lines may start with a number, a tab or a colon: what a tool put before them is not told from that. */
const COUNTS_ITSELF = /\.(?:tsv|tab|csv|txt|ya?ml|log)$/i;

/** What part of its file a call asked for. */
function rangeOf(a: Bag): string {
  const from = numberOf(a.start_line) || numberOf(a.StartLine);
  const to = numberOf(a.end_line) || numberOf(a.EndLine);
  const last = numberOf(a.tail_lines);
  if (last) return say("thread.native.tool.lastLines", { n: last });
  if (to && (from || 1) === to) return say("thread.native.tool.line", { n: String(to) });
  if (to) return say("thread.native.tool.range", { from: String(from || 1), to: String(to) });
  return from ? say("thread.native.tool.rangeFrom", { n: String(from) }) : "";
}

/** A file as it was read: lines of code, numbered where the answer says which they are. Its path is the bar over it (`ActionFiles`, Thread.tsx), by `file` where its line names none. */
function fileRead(call: ToolCall, output: string, how: Kept): Shown | null {
  if (!READS.test(call.tool) || !isOwn(call)) return null;
  const a = call.args;
  const path = word(a.path) || word(a.file_path) || word(a.filePath) || word(a.AbsolutePath);
  if (!path) return null;
  const range = rangeOf(a);
  const node = word(a.node);
  const place = word(a.place);
  const file = { path, ...(node ? { node } : {}), ...(place ? { place } : {}) };
  const shown: Shown = { chip: nodeChip(call, output, how), subject: null, file, facts: [...(range ? [{ v: range }] : []), ...machine(call)], sections: [] };
  const piece = call.tool === "files_read_from_node" ? bag(bag(jsonOf(output))?.piece) : null;
  const text = piece ? word(piece.text) : output;
  // An answer of the hub's cut inside itself, or a file that is no text.
  if (piece ? !text : call.tool === "files_read_from_node") return { ...shown, sections: output.trim() ? [{ kind: "text", text: word(piece?.error) || output }] : [] };
  if (!text.trim()) return shown;
  const plain = text.replace(/\r\n/g, "\n").replace(/\n$/, "");
  const own = numberedLines(plain, !piece && !COUNTS_ITSELF.test(path));
  const lines = own?.lines ?? plain.split("\n");
  const start = own?.start ?? numberOf(piece?.start_line);
  const whole = !how.part && (!!piece || !(how.cut || isCut(output)));
  const total = numberOf(piece?.total_lines);
  const said = total > lines.length ? say("thread.native.tool.linesOf", { n: lines.length, total }) : lines.length === 1 ? say("thread.native.tool.lines.one") : say("thread.native.tool.lines.many", { n: lines.length });
  const patch = `@@ -${start || 1},${lines.length} +${start || 1},${lines.length} @@\n${lines.map((l) => ` ${l}`).join("\n")}`;
  return { ...shown, ...(whole ? { tally: [said] } : {}), sections: [{ kind: "diff", path, patch, numbered: start > 0, lines: lines.length, read: true }] };
}

// ------------------------------------------------------------------------------------------------------ files listed

/** The tools that list files, by a pattern or a folder. */
const LISTS = /^(?:glob|find|files_find|list_?dir|list_?files|ls|files_list(?:_on_node)?)$/i;
const PATH_MOST = 1024;
/** Whether a line is a path and no sentence: one with a space in it has a folder's mark too, and a `:` is a drive's alone (`src/a.rs:7` is what a search counted). */
const isPath = (l: string): boolean => l.length <= PATH_MOST && l === l.trim() && !/[\p{Cc}":]/u.test(l.replace(/^[a-z]:(?=[\\/])/i, "")) && (/[\\/]/.test(l) || !/\s/.test(l));

/** What a search finds, as it says so itself: never in capitals, as a folder's own name may have it (`No Files in Trash`). */
const FOUND = "(?:match(?:es)?|results?|files?|hits?|lines?|occurrences?|entries|items?|paths?|folders?|director(?:y|ies))";
/** The ways a tool says what it found, or did not, before it names where. */
const SAYINGS = [
  /^(?:[Ss]earch(?:ed|ing)|[Ss]cann(?:ed|ing)|[Bb]inary file|[Nn]o such)\s/,
  /^(?:[Ss]kipp(?:ed|ing)|[Ii]gnor(?:ed|ing)|[Nn]othing (?:in|under|within|for))\s(?!\p{Lu})/u,
  /^(?:[Ff]ound (?:no|none|nothing|zero|\d[\d,]*)|[Nn](?:othing|one) (?:found|match\w*))\s/,
  /(?:\bnot|n['’]t) (?:be )?(?:found|find|match\w*)\s/,
  new RegExp(`^(?:[Nn]o|[Zz]ero|[Oo]nly|\\d[\\d,]*) (?:\\S+ ){0,3}?${FOUND} (?:\\S+ ){0,3}?(?:in|for|under|within|inside|matching|matched|found)\\s`),
  /^(?:[Mm]atches|[Rr]esults|[Hh]its|[Ff]iles) (?:found )?(?:in|for|under|within|matching)\s(?!\p{Lu})/u,
];
/** Whether a line is what a tool said, though it names a path (`No matches in src/a`): by its words before the first folder's mark. A folder may have several of its own (`Q4 Board Deck/fees.md`, `Work in Progress/a.md`). */
const isSaying = (l: string): boolean => {
  const said = l.slice(0, PATH_MOST).split(/[\\/]/, 1)[0]!;
  return SAYINGS.some((way) => way.test(said));
};

/** Paths, one a line; `more` where the tool said in brackets under them that there are others. Null where any line is none. */
export function readPaths(output: string): { paths: string[]; more: boolean } | null {
  const lines = output.split("\n").map((l) => l.trimEnd()).filter(Boolean);
  const more = /^\(.{1,300}\)$/.test(lines.at(-1) ?? "");
  if (more) lines.pop();
  return lines.length && lines.every((l) => isPath(l) && !isSaying(l)) ? { paths: lines, more } : null;
}

/** A path under the folder it was said from; as it is where that is not known. */
const under = (folder: string, path: string): string => (folder.length <= PATH_MOST && path.length <= PATH_MOST ? (absoluteIn(folder, path) ?? path) : path);

/** What the hub's file tools answer with, as rows, and how many there are where they say it. */
function hubFiles(call: ToolCall, b: Bag): { rows: FileRow[]; total: number; more: boolean } | null {
  const node = nodeOf(call, b);
  const at = node ? { node } : {};
  const bags = (v: unknown): Bag[] | null => (Array.isArray(v) ? v.map(bag).filter((x) => x !== null) : null);
  const page = bag(b.page);
  const entries = bags(page?.entries);
  if (entries) {
    const folder = word(page!.path);
    const rows = entries.flatMap((e): FileRow[] => (word(e.name) ? [{ path: word(e.name), open: under(folder, word(e.name)), ...at, ...(e.kind === "folder" ? { folder: true } : {}) }] : []));
    return { rows, total: rows.length, more: !!word(page!.after) };
  }
  const hits = bags(b.hits);
  if (!hits) return null;
  const rows = hits.flatMap((h): FileRow[] => (word(h.path) ? [{ path: word(h.path), ...at, ...(h.kind === "folder" ? { folder: true } : {}) }] : []));
  const total = numberOf(b.total_matched);
  return { rows, total: Math.max(total, rows.length), more: false };
}

function filesListed(call: ToolCall, output: string, how: Kept): Shown | null {
  if (!LISTS.test(call.tool) || !isOwn(call)) return null;
  const a = call.args;
  const query = word(a.pattern) || word(a.query) || word(a.glob);
  const folder = word(a.path) || word(a.root) || word(a.folder) || word(a.DirectoryPath);
  if (!query && !folder) return null;
  const facts = [...(query ? fact(say("thread.native.fact.in"), folder, { mono: true }) : []), ...machine(call)];
  const shown: Shown = { chip: nodeChip(call, output, how), subject: query ? { text: query, mono: true, query: true } : { text: folder, mono: true }, facts, sections: [] };
  if (!output.trim()) return shown;
  const json = jsonOf(output);
  const listed = bag(json);
  const hub = listed && hubFiles(call, listed);
  // Records of another shape are the general view's to read.
  if (json !== undefined && !hub) return null;
  // The hub's own file tools answer in JSON alone: cut, it is no list of paths.
  const read = hub || /^files_/.test(call.tool) ? null : readPaths(output);
  const whole = !how.part && (json !== undefined || !(how.cut || isCut(output)));
  if (hub ? !hub.rows.length : !read) return { ...shown, sections: hub ? [] : [{ kind: "text", text: output.trimEnd() }] };
  // Cut to a size, its last line may be half a name.
  const paths = read ? (whole || read.paths.length === 1 ? read.paths : read.paths.slice(0, -1)) : [];
  const rows = hub?.rows ?? paths.map((path): FileRow => ({ path: path.replace(/[\\/]$/, "") || path, ...(/[\\/]$/.test(path) ? { folder: true } : {}) }));
  const more = hub?.more ?? read!.more;
  const total = hub?.total ?? rows.length;
  // A page that is not the last says how many are on it, never that they are all.
  const some = more || total > rows.length;
  const said = !some ? (rows.some((r) => r.folder) ? say(rows.length === 1 ? "thread.native.tool.entries.one" : "thread.native.tool.entries.many", { n: rows.length }) : counted("file", rows.length)) : total > rows.length ? say("thread.native.tool.ofTotal", { n: rows.length, total }) : say("thread.native.tool.shown", { n: rows.length });
  return { ...shown, ...(whole ? { tally: [said] } : {}), sections: [{ kind: "files", rows: rows.slice(0, LIST_MOST) }] };
}

/** `files_grep`: matches as records, their folder and machine beside them. */
function hubSearch(call: ToolCall, output: string, how: Kept): Shown | null {
  const query = word(call.args.query);
  if (call.tool !== "files_grep" || !isOwn(call) || !query) return null;
  const facts = [...fact(say("thread.native.fact.in"), word(call.args.path), { mono: true }), ...fact(say("thread.native.tool.fact.glob"), word(call.args.glob), { mono: true }), ...machine(call)];
  const shown: Shown = { chip: nodeChip(call, output, how), subject: { text: query, mono: true, query: true }, facts, sections: [] };
  if (!output.trim()) return shown;
  const b = bag(jsonOf(output));
  if (!b || !Array.isArray(b.matches)) return { ...shown, sections: [{ kind: "text", text: output.trimEnd() }] };
  const node = nodeOf(call, b);
  const folder = word(b.path) || word(b.folder);
  const files = new Map<string, MatchFile>();
  for (const m of b.matches.slice(0, LIST_MOST).map(bag)) {
    const path = word(m?.path);
    if (!path) continue;
    const f = files.get(path) ?? { path, lines: [], open: under(folder, path), ...(node ? { node } : {}) };
    if (numberOf(m!.line)) f.lines.push({ n: numberOf(m!.line), text: word(m!.text).replace(/\r$/, "") });
    files.set(path, f);
  }
  const found = [...files.values()];
  if (!found.length) return shown;
  // Looked for in names alone, what came back is files.
  if (found.every((f) => !f.lines.length)) return { ...shown, tally: [b.truncated === true ? say("thread.native.tool.shown", { n: found.length }) : counted("file", found.length)], sections: [{ kind: "files", rows: found.map(({ path, open, node: on }) => ({ path, ...(open ? { open } : {}), ...(on ? { node: on } : {}) })) }] };
  const total = found.reduce((n, f) => n + f.lines.length, 0);
  // One that stopped at its limit found more than it says.
  const all = b.truncated !== true && b.timed_out !== true;
  return { ...shown, tally: all ? [counted("match", total), counted("file", found.length)] : [say("thread.native.tool.shown", { n: total })], sections: [{ kind: "matches", query, files: found, total }] };
}

/** Files read, listed and searched; `registry.ts` asks this for every reading of files that is no change. */
export function codeSearch(call: ToolCall, output: string, how: Kept = {}): Shown | null {
  return matchesFound(call, output, how) ?? fileRead(call, output, how) ?? filesListed(call, output, how) ?? hubSearch(call, output, how);
}

function matchesFound(call: ToolCall, output: string, how: Kept): Shown | null {
  if (!searchesCode(call.tool)) return null;
  const { cut = false } = how;
  const query = word(call.args.pattern) || word(call.args.query);
  // Cut to a size, its last line is half of one; what is left is shown and never counted.
  const files = readMatches(cut ? output.slice(0, output.lastIndexOf("\n") + 1) : output);
  const counts = !!files && !cut && !isCut(output);
  // Nothing back yet, or nothing found and nothing said: what was looked for, all the same.
  if (!query) return null;
  if (!files && output.trim()) return filesWith(call, query, output, how);
  const total = (files ?? []).reduce((n, f) => n + f.lines.length, 0);
  const path = word(call.args.path);
  const found = files && (isOwn(call) ? files : files.map((f) => ({ ...f, gone: true })));
  return {
    chip: counts ? { count: counted("match", total) } : null,
    subject: { text: query, mono: true, query: true },
    facts: path ? [{ k: say("thread.native.fact.in"), v: path, mono: true }] : [],
    ...(files && counts ? { tally: [counted("match", total), counted("file", files.length)] } : {}),
    sections: found ? [{ kind: "matches", query, files: found, total }] : [],
  };
}

/** A search that answers with the files alone (`rg -l`): each a row. Null for words that are no paths. */
function filesWith(call: ToolCall, query: string, output: string, how: Kept): Shown | null {
  const read = !how.cut && !isCut(output) ? readPaths(output) : null;
  // A lone word may be anything a tool says of itself.
  if (!read || !read.paths.some((p) => /[\\/.]/.test(p))) return null;
  return {
    chip: null,
    subject: { text: query, mono: true, query: true },
    facts: fact(say("thread.native.fact.in"), word(call.args.path), { mono: true }),
    tally: [read.more ? say("thread.native.tool.shown", { n: read.paths.length }) : counted("file", read.paths.length)],
    sections: [{ kind: "files", rows: read.paths.slice(0, LIST_MOST).map((path) => ({ path, ...(isOwn(call) ? {} : { gone: true }) })) }],
  };
}

/** A command and what it printed. One that failed is this too, its exit beside why: the output is what a reader opens it for. */
export function commandRun(call: ToolCall, output: string, exit: number | null): Omit<ActionPresentation, "raw"> | null {
  if (call.tool !== "exec") return null;
  const command = word(call.args.command);
  if (!command) return null;
  return { chip: exit ? { count: exitSaid(exit) } : null, subject: null, facts: exit ? [{ v: exitSaid(exit) }] : [], status: exit === 0 ? "exit 0" : undefined, sections: [{ kind: "console", command, output }] };
}
