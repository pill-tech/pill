// The web searched, a page read, a question answered from it: what was asked, and what came back, whether as JSON, as
// Exa's `Title:` / `URL:` words, or as Perplexity's numbered lists. A page's own words are read as Markdown, whose
// pictures are never fetched and whose links lead to pages alone (`web`, `md/webLinks.ts`), and every other address goes
// through `httpsHref`.

import "../../../i18n/catalogs/en/thread";
import { webBase } from "../../../md/webLinks";
import type { ActionPresentation, Fact, ResultRow, Section, Subject } from "../types";
import { counted, say } from "../words";
import { fact, nodeChip } from "./core";
import { answerOf, bag, httpsHref, isCut, jsonOf, listOf, timeOf, trimOf, word } from "./universal";
import type { Kept, ToolCall } from "./universal";

type Shown = Omit<ActionPresentation, "raw">;

const day = (v: string): number | undefined => timeOf(v) ?? (/^\d{4}-\d\d-\d\d$/.test(v) ? Date.parse(v) : undefined);
const hostOf = (href: string): string => new URL(href).hostname.replace(/^www\./, "");
/** The most of a page's text its snippet is made from. */
const SNIPPET_FROM = 2_000;
/** A page's words as one plain line: its marks of Markdown left out, and a first line that is only its title again. */
function snippetOf(text: string, title: string): string {
  const [head = "", ...rest] = text.slice(0, SNIPPET_FROM).trim().split("\n");
  const again = rest.length > 0 && head.replace(/^#{1,6} /, "").trim().toLowerCase() === title.toLowerCase();
  return (again ? rest : [head, ...rest])
    .join("\n")
    .replace(/\[([^\][\n]{1,200})\]\([^()\s]{1,500}\)/g, "$1")
    .replace(/(\*{1,3})([^\s*][^*\n]{0,300})\1/g, "$2")
    .replace(/`/g, "")
    .replace(/\s+/g, " ")
    .trim()
    .slice(0, 280);
}

function row(title: string, url: string, date: string, text: string): ResultRow | null {
  const href = httpsHref(url);
  if (!href) return null;
  const at = day(date.trim());
  const snippet = snippetOf(text, title.trim());
  return { title: title.trim() || href, host: hostOf(href), href, ...(at !== undefined ? { at } : {}), ...(snippet ? { snippet } : {}) };
}

/** The words an answer holds: itself, or the one text of its JSON (`{ "results": "Found 2 …" }`, `{ "response": "…" }`). */
function wordsIn(output: string): string {
  const b = bag(jsonOf(output));
  if (!b) return output;
  const [only, ...rest] = Object.values(b);
  return !rest.length && typeof only === "string" ? only : output;
}

/** An answer in no shape known here, as any call's is read, its words the web's: `from`, the page's address. */
const asAny = (output: string, how: Kept, from = ""): Section[] => answerOf(output, [], { ...how, read: true }).sections.map((s) => (s.kind === "words" ? { ...s, web: from } : s));

/** Perplexity's list: `1. **Title**`, its `URL:` on the line under that, what it says of the page, and its `Date:`. */
function numbered(text: string): ResultRow[] {
  const lines = text.split("\n");
  const heads = lines.flatMap((l, at) => {
    const m = /^\d{1,3}\. \*\*(.{1,1000})\*\*$/.exec(l.trimEnd());
    const url = m && /^ {1,6}URL: (\S{1,4000})$/.exec((lines[at + 1] ?? "").trimEnd());
    return url ? [{ at, title: m[1]!, url: url[1]! }] : [];
  });
  return heads.flatMap(({ at, title, url }, n) => {
    const under = lines.slice(at + 2, heads[n + 1]?.at ?? lines.length);
    const dated = under.filter((l) => /^ {1,6}Date: /.test(l)).at(-1);
    const said = under.filter((l) => !/^ {1,6}(?:Date|Last updated): /.test(l) && !/^\s*(?:\.\.\.|\u2026|```)\s*$/.test(l)).slice(0, 40).map((l) => l.trim());
    // A heading is no part of the sentence under it, and is said where there is nothing else.
    const words = said.filter((l) => l && !/^#{1,6} /.test(l));
    return row(title, url, dated ? dated.slice(dated.indexOf(":") + 1) : "", (words.length ? words : said.map((l) => l.replace(/^#{1,6} /, ""))).join(" ")) ?? [];
  });
}

export function readResults(output: string): ResultRow[] {
  const list = listOf(jsonOf(output));
  if (!list && /^Found \d{1,4} search results/.test(wordsIn(output).trimStart())) return numbered(wordsIn(output));
  const rows = list
    ? list.map((r) => row(word(r.title), word(r.url) || word(r.link), word(r.publishedDate) || word(r.date), word(r.text) || word(r.snippet) || word(r.summary)))
    : output
        .split(/^(?=Title: )/m)
        .filter((b) => b.startsWith("Title: "))
        .map((b) => {
          const f = (name: string) => new RegExp(`^${name}: (.*)$`, "m").exec(b)?.[1] ?? "";
          return row(f("Title"), f("URL"), f("Published Date") || f("Published"), /^(?:Text|Highlights|Summary):([\s\S]*)$/m.exec(b)?.[1] ?? "");
        });
  return rows.filter((r) => r !== null);
}

/** A tool that searches the web, by its name, as the node tells one (`searches_the_web`, `row_hint.rs`). */
export const searchesWeb = (tool: string): boolean => /web_?search|^perplexity_search$/i.test(tool);

/** The web searched or read; `registry.ts` asks this for every reading of it. */
export function webSearch(call: ToolCall, output: string, how: Kept = {}): Shown | null {
  return pagesFound(call, output, how) ?? pagesRead(call, output, how) ?? answered(call, output, how);
}

function pagesFound(call: ToolCall, output: string, how: Kept): Shown | null {
  const { cut = false } = how;
  if (!searchesWeb(call.tool)) return null;
  const query = word(call.args.query);
  const rows = readResults(output);
  if (!query) return null;
  if (output.trim() && !rows.length) return { chip: null, subject: { text: query, query: true }, facts: [], sections: asAny(output, how) };
  const json = jsonOf(output);
  // Pages cut short are shown and never counted.
  const counts = rows.length > 0 && (json !== undefined || !(cut || isCut(output)));
  // The node counts a list of records and Exa's words, not Perplexity's: the folded line says what it does.
  const hinted = counts && (json === undefined ? /^Title: /m.test(output) : !!listOf(json));
  return { chip: hinted ? { count: counted("result", rows.length) } : null, subject: { text: query, query: true }, facts: [], ...(counts ? { tally: [counted("result", rows.length)] } : {}), sections: rows.length ? [{ kind: "results", rows }] : [] };
}

// ------------------------------------------------------------------------------------------------------- a page read

const FETCHES = /^(?:web_?fetch(?:_exa)?|fetch_?url|read_url_content|perplexity_context)$/i;
/** The most pages of one call that are read. */
const PAGES_MOST = 50;

/**
 * An address as its drawer says it: the host it really opens and where on it, never a name or a password before the
 * host, nor what follows a `?` (a token, often). Null for one that is no web address.
 */
function pageAt(url: string): Subject | null {
  const href = httpsHref(url);
  try {
    const u = new URL(url.trim());
    if (!/^https?:$/.test(u.protocol) || !u.hostname) return null;
    return { text: `${u.host}${trimOf(u.pathname, "/")}`, ...(href ? { href } : {}) };
  } catch {
    return null;
  }
}

interface PageRead {
  title: string;
  url: string;
  at: string;
  body: string;
}

/** Exa's pages, one after another: `# Title`, its `URL:` on the next line, a line or two about it, then its words. */
export function readPages(text: string): PageRead[] {
  const lines = text.split("\n");
  const heads = lines.flatMap((l, at) => (l.startsWith("# ") && lines[at + 1]?.startsWith("URL: ") ? [at] : [])).slice(0, PAGES_MOST);
  return heads.map((at, n) => {
    let from = at + 2;
    let when = "";
    for (; /^(?:Published(?: Date)?|Author): /.test(lines[from] ?? ""); from++) if (lines[from]!.startsWith("Published")) when = lines[from]!.slice(lines[from]!.indexOf(":") + 1).trim();
    return { title: lines[at]!.slice(2).trim(), url: lines[at + 1]!.slice(5).trim(), at: when, body: lines.slice(from, heads[n + 1] ?? lines.length).join("\n").trim() };
  });
}

/** Pages as records, by the names tools give their words. */
function pagesOf(output: string): PageRead[] {
  const json = jsonOf(output);
  if (json === undefined) return readPages(output);
  const one = bag(json);
  const list = listOf(json) ?? (one && word(one.url) ? [one] : []);
  return list.slice(0, PAGES_MOST).flatMap((r) => {
    const body = word(r.markdown) || word(r.text) || word(r.content);
    return word(r.url) && (body || word(r.title)) ? [{ title: word(r.title) || word(bag(r.metadata)?.title), url: word(r.url), at: word(r.publishedDate), body }] : [];
  });
}

/** The longest thing asked of a page that is a chip; longer, it is a row of its own. */
const ASKED_MOST = 80;

function pagesRead(call: ToolCall, output: string, { cut = false, part = false }: Kept): Shown | null {
  if (!FETCHES.test(call.tool)) return null;
  const a = call.args;
  const urls = (Array.isArray(a.urls) ? a.urls.map(word) : [word(a.url) || word(a.Url)]).filter(Boolean);
  if (!urls.length) return null;
  const at = urls.length === 1 ? pageAt(urls[0]!) : null;
  const prompt = word(a.prompt);
  const short = prompt.length <= ASKED_MOST && !prompt.includes("\n");
  const facts: Fact[] = short ? fact(say("thread.native.tool.fact.prompt"), prompt) : [];
  const count = (n: number) => say(n === 1 ? "thread.native.tool.pages.one" : "thread.native.tool.pages.many", { n });
  const shown: Shown = {
    chip: nodeChip(call, output, { cut, part }),
    subject: urls.length > 1 ? { text: count(urls.length) } : at,
    facts,
    sections: prompt && !short ? [{ kind: "facts", rows: [{ k: say("thread.native.tool.fact.prompt"), v: prompt }] }] : [],
  };
  if (!output.trim()) return shown;
  const pages = pagesOf(output);
  if (urls.length > 1 && pages.length > 1) {
    const rows = pages.flatMap((p) => row(p.title, p.url, p.at, p.body) ?? []);
    // Asked for several, how many came is said where it is not all of them.
    const whole = !part && (jsonOf(output) !== undefined || !(cut || isCut(output)));
    if (rows.length) return { ...shown, tally: whole && rows.length < urls.length ? [say("thread.native.tool.ofTotal", { n: rows.length, total: urls.length })] : [], sections: [...shown.sections, { kind: "results", rows }] };
  }
  const [page] = pages;
  if (page) {
    // Its title is over its words, where they do not start with it themselves.
    const body = !page.title || page.body.replace(/^#{1,6} /, "").startsWith(page.title) ? page.body : `# ${page.title}\n\n${page.body}`;
    const landed = pageAt(page.url);
    // Sent on to another host, it is that page's words that are read: said whose.
    const moved = at && landed && new URL(page.url).host !== new URL(urls[0]!.trim()).host ? [landed.text] : [];
    return { ...shown, tally: moved, sections: [...shown.sections, ...(body.trim() ? [{ kind: "words" as const, body, web: webBase(page.url) }] : [])] };
  }
  const from = urls.length === 1 ? webBase(urls[0]!) : "";
  if (jsonOf(output) !== undefined && wordsIn(output) === output) return { ...shown, sections: [...shown.sections, ...asAny(output, { cut, part }, from)] };
  // What a harness's own reader says of a page, or a page with no head on it.
  return { ...shown, sections: [...shown.sections, { kind: "words", body: wordsIn(output).trim(), web: from }] };
}

// -------------------------------------------------------------------------------------------------- a question answered

const ANSWERS = /^perplexity_(?:ask|reason|research)$/i;
const QUESTION_MOST = 200;

/** An answer and the pages it cites (`Citations:`, then `[1] https://…` a line). Null pages where the list is not all there, in order: its numbers are what the answer refers to. */
export function readAnswer(text: string): { body: string; cited: ResultRow[] | null } {
  const at = text.lastIndexOf("\nCitations:\n");
  if (at < 0) return { body: text.trim(), cited: null };
  const lines = text.slice(at + "\nCitations:\n".length).split("\n").map((l) => l.trim()).filter(Boolean);
  const cited = lines.flatMap((l, n): ResultRow[] => {
    const m = /^\[(\d{1,3})\] (\S{1,4000})$/.exec(l);
    if (!m || Number(m[1]) !== n + 1) return [];
    const href = httpsHref(m[2]);
    const said = pageAt(m[2]!);
    if (!said) return [];
    // The page by where it is, its host beside it: an answer's sources come with no titles.
    const url = new URL(m[2]!.trim());
    return [{ title: trimOf(url.pathname, "/", true) || url.hostname, host: url.hostname.replace(/^www\./, ""), href }];
  });
  return cited.length && cited.length === lines.length ? { body: text.slice(0, at).trim(), cited } : { body: text.trim(), cited: null };
}

function answered(call: ToolCall, output: string, { cut = false, part = false }: Kept): Shown | null {
  if (!ANSWERS.test(call.tool) || call.server === "pill") return null;
  const messages = Array.isArray(call.args.messages) ? call.args.messages.map(bag) : [];
  const question = word(messages.filter((m) => m?.role === "user").at(-1)?.content) || word(call.args.query);
  if (!question) return null;
  const line = question.trim().split("\n", 1)[0]!;
  const shown: Shown = { chip: nodeChip(call, output, { cut, part }), subject: { text: line.length > QUESTION_MOST ? `${line.slice(0, QUESTION_MOST).trimEnd()}\u2026` : line, query: true }, facts: [], sections: [] };
  const text = wordsIn(output);
  if (!text.trim()) return shown;
  const { body, cited } = readAnswer(text);
  const counts = !!cited && !part && (jsonOf(output) !== undefined || !(cut || isCut(output)));
  const sections: Section[] = [...(body ? [{ kind: "words" as const, body, web: "" }] : []), ...(cited ? [{ kind: "results" as const, rows: cited }] : [])];
  return { ...shown, ...(counts ? { tally: [say(cited.length === 1 ? "thread.native.tool.sources.one" : "thread.native.tool.sources.many", { n: cited.length })] } : {}), sections };
}
