// A to-do item's words and a table cell's, each in an isolate of their own (`.md-own`), so right to left they keep their
// own order while the item and the cell stay plain blocks of the page's direction (design/structured-content.css). The
// block itself never takes `unicode-bidi: plaintext`: WebKit (the Mac app, an iPhone, an iPad) then swaps the room at its
// start and its end on each line that reads left to right, which drew a to-do's box over its words and stood a cell off
// its column's edge. These are the renderer's HTML hooks: they run on the text of each update, before it is patched in,
// so words that stream in are only ever added to. A cell has its isolate only while the page reads right to left, as a
// long table has very many; drawn again as the page turns (`Words.tsx` `turned`).

/** What stands on lines of its own inside an item: never part of a run of words. */
const BLOCK = new Set(["p", "ul", "ol", "div", "table", "blockquote", "pre", "section", "h1", "h2", "h3", "h4", "h5", "h6"]);

/** Words in their isolate, the spaces round them left outside; nothing for no words. */
function own(html: string): string {
  const from = html.search(/\S/);
  if (from < 0) return html;
  const to = html.trimEnd().length;
  return `${html.slice(0, from)}<bdi class="md-own">${html.slice(from, to)}</bdi>${html.slice(to)}`;
}

/** Each run of words of an item in an isolate; the blocks among them (a list, code, a quote) as they are. */
function ownRuns(html: string): string {
  const tags = /<(\/?)([a-z][a-z0-9]*)\b[^>]*>/g;
  let out = "";
  let from = 0;
  let depth = 0;
  for (let m = tags.exec(html); m; m = tags.exec(html)) {
    const rule = m[2] === "hr";
    if (!rule && !BLOCK.has(m[2]!)) continue;
    if (depth === 0) {
      out += own(html.slice(from, m.index));
      from = m.index;
    }
    if (!rule) depth += m[1] ? -1 : 1;
    if (depth === 0) {
      out += html.slice(from, tags.lastIndex);
      from = tags.lastIndex;
    }
  }
  return out + (depth === 0 ? own(html.slice(from)) : html.slice(from));
}

const TODO = /^<li\b([^>]*>\s*)(?:<p\b([^>]*>))?(<input\b[^>]*\btype="checkbox"[^>]*>)/;

/** A list's item that opens with a box, marked `.md-todo` (in a loose list its first paragraph too), its words isolated. */
export function todoHook(html: string): string {
  const m = TODO.exec(html);
  if (!m) return html;
  const [lead, item, para, box] = m;
  const rest = html.slice(lead.length);
  const end = para === undefined ? rest.lastIndexOf("</li>") : rest.indexOf("</p>");
  if (end < 0) return html;
  const words = rest.slice(0, end);
  return `<li class="md-todo"${item}${para === undefined ? `${box}${ownRuns(words)}` : `<p class="md-todo"${para}${box}${own(words)}`}${rest.slice(end)}`;
}

/** A table's cell, its words isolated: run only while the page reads right to left (`Words.tsx` `CELLS`). */
export function cellHook(html: string): string {
  const from = html.indexOf(">") + 1;
  const to = html.lastIndexOf("</");
  return to < from ? html : html.slice(0, from) + own(html.slice(from, to)) + html.slice(to);
}

/**
 * While words stream in, the renderer stands its caret after the last words of a block: put inside their isolate, it
 * follows them whichever way they read. The renderer takes it out by itself before its next update.
 */
export function caretIn(root: HTMLElement): void {
  const caret = root.querySelector('[data-markdown="caret"]');
  const words = caret?.previousSibling;
  if (caret && words instanceof HTMLElement && words.classList.contains("md-own")) words.append(caret);
}
