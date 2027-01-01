// A web page's styles with nothing left in them that could ask for anything. Read as a browser reads CSS (its strings,
// comments and escapes, so `u\72l(` is `url(`), and written out again: an address is kept only when it is a part of the
// page itself (`#id`) or a small picture or font written in it (`data:`). Everything else that names a file, in any of
// the ways CSS has, names nothing. The page is then drawn as an image, where a browser fetches nothing anyway
// (`still.ts`): this is the wall in front of that one. What is kept is counted for the page as a whole (`Held`). Pure.

import { addressSize, dataHead, PIXELS_MOST } from "./bounds";

/** How a font a browser opens begins: WOFF, WOFF 2, OpenType, a collection, TrueType in its two forms. */
const FONT = /^(?:wOFF|wOF2|OTTO|ttcf|true|\0\x01\0\0)/;
/** An address that is one, and nothing. */
const NOTHING = 'url("data:,")';

/** Whether `text` declares an entity: a few lines of them come to gigabytes as they are read, so none is ever parsed. */
export const declares = (text: string): boolean => /<!ENTITY/i.test(text);

/** The words of a drawing (an SVG) written in an address; null for one in another form than plain UTF-8. */
export function drawingIn(address: string): string | null {
  // A browser ends an address at its `#`.
  const u = address.split("#", 1)[0]!;
  for (const said of u.slice(5, u.indexOf(",")).split(";").slice(1)) {
    // Its spaces and quotes are taken off apart: a pattern that may leave each to the next takes seconds over a line of them.
    const form = /^\s*charset\s*=([^]*)$/i.exec(said)?.[1]?.trim().replace(/^"|"$/g, "").trim();
    if (form !== undefined && !/^utf-?8$/i.test(form)) return null;
  }
  const bytes = dataHead(u, u.length);
  if (!bytes || bytes.includes(0) || (bytes[0]! >= 0xfe && bytes[1]! >= 0xfe)) return null;
  const text = new TextDecoder().decode(bytes);
  return declares(text) ? null : text;
}

/** What a page, or a drawing, holds so far of what it may. Every picture counts each time it is written: a browser decodes each. */
export class Held {
  /** The points of its pictures, all together (`PIXELS_MOST`). */
  points = 0;
  /** A picture was left out of it: of too many points with those before it, or of a size that can't be read. */
  short = false;
  constructor(
    /** Whether it has a part of this name. */
    readonly has: (id: string) => boolean = () => true,
    /** The address of a drawing written in it, made as harmless as the page; null for one that may not be drawn. None may, unless it is said how. */
    readonly redraw: (svg: string) => string | null = () => null,
  ) {}
}

/** The names a `#` address may mean, as browsers differ: as it is written, and with its escapes read. */
export function partNames(address: string): string[] {
  const id = address.slice(address.indexOf("#") + 1);
  try {
    return [...new Set([id, decodeURIComponent(id)])];
  } catch {
    return [id];
  }
}

/**
 * An address in a page, as it is kept: a part of the page itself (`#id`), or a picture (or, `fonts`, a font) held in it
 * whole. Null for any other, for a part the page has not, and for a picture past what `held` may still take.
 */
export function ownAddress(raw: string, held = new Held(), fonts = false): string | null {
  // As a browser reads one: no line's end is in it, so none can shift what is measured here from what is drawn.
  const u = raw.replace(/[\t\n\r]+/g, "").trim();
  if (u.startsWith("#")) return partNames(u).some(held.has) ? u : null;
  if (fonts && /^data:(?:font\/|application\/(?:x-)?font)/i.test(u)) {
    // By what it is, never by what it is called: a browser draws a picture whatever its address says it holds.
    const head = dataHead(u, 256);
    return head && FONT.test(String.fromCharCode(...head.subarray(0, 4))) ? u : null;
  }
  if (!/^data:image\//i.test(u)) return null;
  const kept = ownPicture(u, held);
  if (kept === null) held.short = true;
  return kept;
}

function ownPicture(u: string, held: Held): string | null {
  if (/^data:image\/svg/i.test(u)) {
    const text = drawingIn(u);
    return text === null ? null : held.redraw(text);
  }
  const size = addressSize(u);
  if (!size || held.points + size.w * size.h > PIXELS_MOST) return null;
  held.points += size.w * size.h;
  return u;
}

const HEX = /[0-9a-f]{1,6}/iy;
/** Whether a name has the letter `code` stands for in it, unescaped. Asked of every letter of a sheet: a pattern is many times slower at it. */
const NAMED = Uint8Array.from({ length: 128 }, (_, code) => (/[-\w]/.test(String.fromCharCode(code)) ? 1 : 0));
const inName = (code: number): boolean => code >= 128 || NAMED[code] === 1;
const SPACE = /[ \t\n]+/y;
/** A name that needs no escape to be written. */
const PLAIN = /^(?:--|-?[a-z_])[\w-]*$/i;
/** What asks for a file by a string, or by one a variable holds, or draws an element again: gone whole, whatever is in it. */
const ASKS = /^(?:-[a-z]+-)?(?:image-set|image|src|element)$/;

// What is written another way where a page is drawn on the app's own thread (`spare`), as nothing there can stop it: what
// a few letters of CSS can make take minutes, for a look no tile is large enough to show. Not counted, but gone: how much
// each comes to depends on how large a box turns out, what is in it and what its letters measure, which only drawing it tells.
/** Lines of as many pieces as they are long: drawn whole. */
const PIECED = /^(?:dotted|dashed|wavy)$/;
/** Words written out again for every element, or every line of one, however long they are. */
const REPEATED = /^(?:(?:no-)?(?:open|close)-quote|quotes|(?:-webkit-)?hyphenate-character)$/;
/** As many tracks as there is room for. */
const FILLED = /^auto-fi(?:ll|t)$/;
/**
 * The functions a value is worked out by that a tile needs. By any other (`pow`, `sibling-index`) a small number is a vast
 * one, and by `attr`, `counters` or `symbols` a short value a long one; `:has` looks through all there is for each element.
 */
const WORKED = /^(?:-(?:webkit|moz)-)?(?:has|attr|counters|symbols|if|random|sibling-(?:index|count)|pow|sqrt|hypot|log|exp|a?(?:sin|cos|tan)|atan2|mod|rem|round|abs|sign|progress|calc-size)$/;

/**
 * How deep brackets go, of every kind together, a sheet's rules with them: a page made with care has ten or so. A browser
 * reads what is in each once more for each it is in, so a thousand in each other take it seconds before a thing is drawn.
 */
export const NESTED_MOST = 32;
const CLOSES: Record<string, string> = { "(": ")", "[": "]", "{": "}" };

/** As many tracks as `auto-fill` comes to in a tile's window, by the first length in the `repeat` it opens: a few, always. */
const tracks = (after: string): number => {
  const [, n = "", unit] = /^[^);{}]{0,200}?(\d+(?:\.\d+)?|\.\d+)(px|r?em)/i.exec(after) ?? [];
  const wide = Number(n) * (unit?.toLowerCase() === "px" ? 1 : 16);
  return wide ? Math.min(12, Math.max(1, Math.floor(720 / wide))) : 3;
};

const at = (re: RegExp, s: string, i: number): string => {
  re.lastIndex = i;
  return re.exec(s)?.[0] ?? "";
};

/** The escape at `i` (its backslash): what it stands for, and where it ends. Null for a backslash that escapes nothing. */
function escape(s: string, i: number): { c: string; end: number } | null {
  if (i + 1 >= s.length || s[i + 1] === "\n") return null;
  const hex = at(HEX, s, i + 1);
  if (!hex) {
    const c = String.fromCodePoint(s.codePointAt(i + 1)!);
    return { c, end: i + 1 + c.length };
  }
  const code = parseInt(hex, 16);
  const end = i + 1 + hex.length;
  return { c: !code || code > 0x10ffff || (code >= 0xd800 && code < 0xe000) ? "\ufffd" : String.fromCodePoint(code), end: /[ \t\n]/.test(s[end] ?? "") ? end + 1 : end };
}

/** The name at `i`, its escapes read; "" where none starts. */
function nameAt(s: string, i: number): { name: string; end: number } {
  let name = "";
  for (;;) {
    const from = i;
    while (inName(s.charCodeAt(i))) i++;
    name += s.slice(from, i);
    const e = s[i] === "\\" ? escape(s, i) : null;
    if (!e) return { name, end: i };
    (name += e.c), (i = e.end);
  }
}

/** The string that opens at `i`: what it says, and where it ends (its line's end when it is never closed). */
function stringAt(s: string, i: number): { said: string; end: number; whole: boolean } {
  const q = s[i]!;
  const run = q === '"' ? /[^"\\\n]+/y : /[^'\\\n]+/y;
  let said = "";
  for (i++; i < s.length; ) {
    const plain = at(run, s, i);
    if (plain) (said += plain), (i += plain.length);
    else if (s[i] === q) return { said, end: i + 1, whole: true };
    else if (s[i] === "\n") return { said, end: i, whole: false };
    else {
      const e = escape(s, i);
      if (e) (said += e.c), (i = e.end);
      // A line carried on by a backslash; one at the very end stands for nothing.
      else i += s[i + 1] === "\n" ? 2 : 1;
    }
  }
  return { said, end: i, whole: true };
}

/** What is to be done with a name, by the lists above. */
interface Kind {
  low: string;
  plain: boolean;
  pieced: boolean;
  filled: boolean;
  repeated: boolean;
  worked: boolean;
  asks: boolean;
}
const kindOf = (name: string): Kind => {
  const low = name.toLowerCase();
  return { low, plain: PLAIN.test(name), pieced: PIECED.test(low), filled: FILLED.test(low), repeated: REPEATED.test(low), worked: WORKED.test(low), asks: ASKS.test(low) };
};

const quoted = (s: string): string => `"${s.replace(/["\\]/g, "\\$&").replace(/\n/g, "\\a ")}"`;

/**
 * CSS (a sheet's, a `style`'s or one value's) that asks for nothing: each address in it is what `keep` makes of it, or
 * nothing. `spare`: with nothing left in it, either, that a little of can take for ever to draw.
 */
export function cssInert(css: string, keep: (address: string) => string | null = (u) => ownAddress(u, undefined, true), spare = false): string {
  const s = css.replace(/\r\n?|\f/g, "\n").replace(/\0/g, "\ufffd");
  let out = "";
  /** The names said so far: a sheet says the same few over and over. */
  const kinds = new Map<string, Kind>();
  /** How many brackets deep in something that is being left out. */
  let mute = 0;
  /** What closes each bracket that is open, the last one last: any other closes nothing. */
  const open: string[] = [];
  /** A bracket past the most there may be: a space, unless there is one. */
  const blank = () => say(last === " " ? "" : " ");
  /** A bracket opened, after its function's `name`; past the most there may be both are left out, and what closes it: with no bracket after it, a name is a word again. */
  const opens = (c: string, name = "") => {
    if (mute) return;
    open.push(CLOSES[c]!);
    if (spare && open.length > NESTED_MOST) blank();
    else say(name + c);
  };
  /** The last letter said: reading it off `out` would lay all of it out again each time. */
  let last = "";
  const say = (t: string) => {
    if (mute || !t) return;
    out += t;
    last = t[t.length - 1]!;
  };
  const sayAddress = (said: string) => {
    if (mute) return;
    const kept = keep(said.trim());
    say(kept === null ? NOTHING : `url(${quoted(kept)})`);
  };
  for (let i = 0; i < s.length; ) {
    const c = s[i]!;
    if (c === "/" && s[i + 1] === "*") {
      const end = s.indexOf("*/", i + 2);
      // Kept as an empty one: what stood on its two sides is never read as one word.
      say("/**/");
      i = end < 0 ? s.length : end + 2;
    } else if (c === '"' || c === "'") {
      const got = stringAt(s, i);
      say(got.whole ? quoted(got.said) : "\n");
      i = got.end;
    } else if (c === "@") {
      const { name, end } = nameAt(s, i + 1);
      // No browser knows the rule this becomes: it is passed over to its end, with all it says.
      say(/^import$/i.test(name) || (spare && /^(?:counter-style|function)$/i.test(name)) ? `@x-${name.toLowerCase()}` : s.slice(i, end));
      i = end;
    } else if (c === "\\" || inName(s.charCodeAt(i))) {
      const { name, end } = nameAt(s, i);
      if (!name) {
        // The last letter of all stands for one that is not known: what is closed after it is not escaped by it.
        say(spare && i + 1 === s.length ? "\\fffd " : c);
        i++;
        continue;
      }
      let kind = kinds.get(name);
      if (!kind) kinds.set(name, (kind = kindOf(name)));
      const { low } = kind;
      // A name spelt in escapes is written plainly, so whoever reads this for what it draws reads what a browser does.
      const plain = kind.plain ? name : s.slice(i, end);
      if (s[end] !== "(") {
        // Never a class, an id or an attribute of that name: those are the page's own.
        const own = spare && !".#[=|".includes(last || " ");
        if (own && kind.pieced) say("solid");
        else if (own && kind.filled) say(String(tracks(s.slice(end, end + 240))));
        else say(own && kind.repeated ? `x-${low}` : plain);
        i = end;
      } else if (low === "url") {
        i = end + 1;
        i += at(SPACE, s, i).length;
        let said = "";
        if (s[i] === '"' || s[i] === "'") {
          const got = stringAt(s, i);
          said = got.whole ? got.said : "";
          sayAddress(said);
          i = got.end;
          // To its own bracket: what else it says of the address goes with it.
          mute++;
        } else {
          for (; i < s.length && s[i] !== ")"; ) {
            const e = s[i] === "\\" ? escape(s, i) : null;
            if (e) (said += e.c), (i = e.end);
            else {
              const run = /[^)\\]+/y;
              const some = at(run, s, i) || s[i]!;
              (said += some), (i += some.length);
            }
          }
          i++;
          sayAddress(said);
        }
      } else {
        if (kind.asks) {
          say(NOTHING);
          mute++;
        } else if (mute) mute++;
        else opens("(", `${spare && kind.worked ? "x-" : ""}${plain}`);
        i = end + 1;
      }
    } else {
      if (c === "(" && mute) mute++;
      else if (c === ")" && mute) mute--;
      else if (CLOSES[c]) opens(c);
      else if (!mute && c === open.at(-1)) spare && open.length > NESTED_MOST ? blank() : say(c), open.pop();
      else say(c);
      i++;
    }
  }
  // Whoever reads this in parts, put in another order, finds each part whole.
  if (spare) for (mute = 0; open.length; open.pop()) if (open.length <= NESTED_MOST) say(open.at(-1)!);
  return out;
}
