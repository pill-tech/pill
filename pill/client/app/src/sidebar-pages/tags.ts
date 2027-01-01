// Where a Page's tags stand, as the HTML parser reads them: shared by the lint (`lint.ts`), the frame's assembly
// (`sandbox.ts`), and what puts a View's settings in its page (`customize.ts`), so what one of them passes over the
// others pass over too. The hub's lint and smoke check (`pill/crates/hub/src/sidebar_page_lint.rs`, `sidebar_page_smoke.rs`)
// end a name, a tag, a comment and a body alike; the `tags` cases of test/fixtures/sidebar-pages-lint.json hold the two so.

/** Elements whose body the parser does not read as markup: the lint passes over it (scripts and styles are read apart). */
export const RAW_BODY: ReadonlySet<string> = new Set(["script", "style", "xmp", "iframe", "noembed", "noframes", "noscript", "plaintext"]);
/** Elements whose body is text, not markup. */
export const TEXT_BODY: ReadonlySet<string> = new Set(["textarea", "title"]);

export const isSpace = (c: string | undefined): boolean => c === " " || c === "\n" || c === "\t" || c === "\r" || c === "\f";

/**
 * Where a start tag ends, `from` just past its name: after the first `>` that is in no quoted value. A quote opens a value
 * only right after `=`, as the HTML parser reads it, so a stray quote in a name or in a bare value cannot hide the rest of
 * the bundle; an unclosed value runs to the end (the parser drops it all). The hub's `tag_end` ends it alike.
 */
export function tagEnd(html: string, from: number): number {
  const n = html.length;
  let i = from;
  while (i < n) {
    if (html[i] === ">") return i + 1;
    if (isSpace(html[i]) || html[i] === "/") {
      i++;
      continue;
    }
    // An attribute's name, whose first character may be anything.
    i++;
    while (i < n && !isSpace(html[i]) && html[i] !== "/" && html[i] !== ">" && html[i] !== "=") i++;
    let j = i;
    while (j < n && isSpace(html[j])) j++;
    if (html[j] !== "=") continue;
    j++;
    while (j < n && isSpace(html[j])) j++;
    const q = html[j];
    if (q === '"' || q === "'") {
      const close = html.indexOf(q, j + 1);
      if (close < 0) return n;
      i = close + 1;
    } else {
      while (j < n && !isSpace(html[j]) && html[j] !== ">") j++;
      i = j;
    }
  }
  return n;
}

/** `s` with its ASCII letters small, every offset kept: `toLowerCase` makes two characters of one (`\u0130`), and what is after it moves. */
export const asciiLower = (s: string): string => s.replace(/[A-Z]+/g, (caps) => caps.toLowerCase());

const NAME = /[a-zA-Z][^ \t\n\r\f/>]*/y;
/**
 * A tag's name as written, `at` just past its `<` (or its `</`), ended as HTML ends it: at ASCII whitespace alone, so a
 * `<script-box>` is no script, nor is one with a no-break space after its name. Null for none.
 */
export function tagName(html: string, at: number): string | null {
  NAME.lastIndex = at;
  return NAME.exec(html)?.[0] ?? null;
}

const COMMENT_END = /--!?>/g;
/**
 * Where a comment ends, `from` just past its `<!--`, as HTML ends it: an abrupt `<!-->` or `<!--->`, else the first `-->`
 * or `--!>`, else the page's end. The hub's `comment_end`.
 */
export function commentEnd(html: string, from: number): number {
  if (html[from] === ">") return from + 1;
  if (html.startsWith("->", from)) return from + 2;
  COMMENT_END.lastIndex = from;
  return COMMENT_END.test(html) ? COMMENT_END.lastIndex : html.length;
}

/**
 * Where the end tag of an element whose body is no markup stands, from `from`: its name whole, then whitespace, `/`, `>` or
 * the page's end (`</scriptx>` ends nothing). The page's end for none. `lower`: the page by `asciiLower`. The hub's
 * `end_tag`.
 */
export function endTag(lower: string, name: string, from: number): number {
  const close = `</${name}`;
  for (let at = lower.indexOf(close, from); at >= 0; at = lower.indexOf(close, at + 1)) {
    const after = lower[at + close.length];
    if (after === undefined || after === "/" || after === ">" || isSpace(after)) return at;
  }
  return lower.length;
}

/**
 * Where the body of the element whose start tag ends at `from` ends, if it is no markup; `from` itself for any other. Only
 * a `title` or a `textarea` may close itself (an SVG's `<title/>` holds nothing): a `<style/>` or a `<script/>` is open.
 */
export function bodyEnd(lower: string, name: string, from: number): number {
  const closed = lower[from - 2] === "/" && lower[from - 1] === ">";
  return RAW_BODY.has(name) || (TEXT_BODY.has(name) && !closed) ? endTag(lower, name, from) : from;
}

/** A start tag of a page: its name in small letters, where it starts, its name ends and it ends. */
export interface TagAt {
  name: string;
  at: number;
  nameEnd: number;
  end: number;
}

/** The bodies the hub's own pass for the settings block (`customize_tags`) passes over: it reads any other as markup. */
const HUB_BODY: ReadonlySet<string> = new Set(["script", "style", ...TEXT_BODY]);

/**
 * The page's start tags in order, as the lint's own pass meets them: one in a comment, in a script, a style or other raw
 * text, or in another tag's value is none. `asHub`: as the hub meets them where it looks for the settings block, which
 * takes for a tag some that a browser does not (one inside an `<xmp>`, or in an end tag).
 */
export function* startTags(html: string, asHub = false): Generator<TagAt> {
  const lower = asciiLower(html);
  const n = html.length;
  let i = 0;
  for (;;) {
    const lt = html.indexOf("<", i);
    if (lt < 0) return;
    if (html.startsWith("<!--", lt)) {
      i = commentEnd(html, lt + 4);
      continue;
    }
    const c = html[lt + 1];
    if (!asHub && (c === "!" || c === "?" || c === "/")) {
      const end = html.indexOf(">", lt + 2);
      i = end < 0 ? n : end + 1;
      continue;
    }
    const written = tagName(html, lt + 1);
    if (!written) {
      i = lt + 1;
      continue;
    }
    const nameEnd = lt + 1 + written.length;
    const tag = { name: asciiLower(written), at: lt, nameEnd, end: tagEnd(html, nameEnd) };
    yield tag;
    i = asHub && !HUB_BODY.has(tag.name) ? tag.end : bodyEnd(lower, tag.name, tag.end);
  }
}

// ------------------------------------------------------------------------------------------------ attributes

export interface Attr {
  name: string;
  /** The value as written. */
  raw: string;
  /** The value with its character references read. */
  value: string;
  at: number;
  /** Where `raw` starts; just past the name of one with no value. */
  from: number;
}

/** The named references read, those of the hub's `references`. */
const NAMED_REFS: Record<string, string> = { colon: ":", tab: "\t", newline: "\n", num: "#", lpar: "(", rpar: ")", quot: '"', apos: "'", amp: "&", lt: "<", gt: ">", sol: "/", bsol: "\\", period: ".", comma: ",", semi: ";", excl: "!", quest: "?", equals: "=", percnt: "%", nbsp: "\u00a0" };

const REFS = /&(?:#(\d{1,8})|#[xX]([0-9a-fA-F]{1,7})|([a-zA-Z]{2,8})(?![a-zA-Z0-9]));?/g;
/** What one of REFS spells: itself, when it is no reference. */
function refSays(all: string, dec: string | undefined, hex: string | undefined, name: string | undefined): string {
  if (dec || hex) {
    const cp = dec ? parseInt(dec, 10) : parseInt(hex!, 16);
    return cp > 0 && cp <= 0x10ffff ? String.fromCodePoint(cp) : all;
  }
  return NAMED_REFS[name!.toLowerCase()] ?? all;
}

/** Reads the character references in `s` that could hide a colour, a URL or an emoji. */
export function decode(s: string): string {
  return s.includes("&") ? s.replace(REFS, refSays) : s;
}

/** Where in `raw` the character at an offset of `decode(raw)` is written: ask in order, each offset at or past the last. */
export const writtenAt = (raw: string) => writtenIn(raw, REFS, refSays);

/**
 * Where in `raw` the character at an offset of `raw.replace(escapes, says)` is written, asked as {@link writtenAt} is.
 * `says` takes the match and its groups alone.
 */
export function writtenIn(raw: string, escapes: RegExp, says: (all: string, ...groups: (string | undefined)[]) => string): (at: number) => number {
  const refs = raw.matchAll(escapes);
  let ref = refs.next();
  // Where the last escape before it ends, as read and as written.
  let read = 0;
  let written = 0;
  return (at) => {
    while (!ref.done) {
      const m = ref.value;
      const end = read + (m.index - written) + says(...(m as unknown as [string])).length;
      if (end > at) break;
      read = end;
      written = m.index + m[0].length;
      ref = refs.next();
    }
    return written + (at - read);
  };
}

/** The attributes of the start tag `html[from..end)`, `from` just past its name. */
export function attrsOf(html: string, from: number, end: number): Attr[] {
  const out: Attr[] = [];
  let i = from;
  while (i < end) {
    while (i < end && (isSpace(html[i]) || html[i] === "/")) i++;
    if (i >= end || html[i] === ">") break;
    const s = i;
    i++;
    while (i < end && !isSpace(html[i]) && html[i] !== "/" && html[i] !== ">" && html[i] !== "=") i++;
    const name = html.slice(s, i).toLowerCase();
    let j = i;
    while (j < end && isSpace(html[j])) j++;
    let raw = "";
    let valueAt = i;
    if (html[j] === "=") {
      j++;
      while (j < end && isSpace(html[j])) j++;
      const q = html[j];
      if (q === '"' || q === "'") {
        const close = html.indexOf(q, j + 1);
        const stop = close < 0 || close >= end ? end : close;
        valueAt = j + 1;
        raw = html.slice(valueAt, stop);
        i = stop + 1;
      } else {
        valueAt = j;
        while (j < end && !isSpace(html[j]) && html[j] !== ">") j++;
        raw = html.slice(valueAt, j);
        i = j;
      }
    }
    out.push({ name, raw, value: decode(raw), at: s, from: valueAt });
  }
  return out;
}
