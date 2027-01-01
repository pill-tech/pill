// A web page as one still picture, made without opening it: its own markup and styles laid out inside an SVG, which the
// browser draws as an image. Two walls, each enough alone. In an image no script runs, nothing is fetched, no form or
// link works and nothing scrolls. And before that nothing is left in the page that could: no script, frame, player or
// form's target, no handler, no address but a part of the page itself, in its markup or its styles (`inert.ts`).
//
// A drawing (an SVG file, one written in a page, a slide's) goes the same way (`drawingStill`). What is drawn is only ever
// what was written out again here, so it is what was counted: no other spelling, encoding or nesting of it is ever drawn.
//
// How much of it is counted goes by where it is drawn (`Where`). On a thread of its own (`offstage.ts`) nothing it does
// holds up the app and what takes too long is stopped, so it is drawn as it was written, held only to the memory it takes.
// On the app's own thread nothing could stop it: what a few letters of CSS can make take for ever is written out as
// something that can't (`cssInert`, `spare`), and what the rest comes to is counted before any of it is drawn.

import { clip, PIXELS_MOST } from "./bounds";
import { cssInert, declares, Held, NESTED_MOST, ownAddress, partNames } from "./inert";

/** The window a page is laid out in: narrow enough that its words can be made out in a tile. */
export const [SITE_W, SITE_H] = [760, 500];

const NAME = /^[A-Za-z_][\w.-]*$/;
/** A page of more elements than this is said in its words: laying it out for a tile would hold up the app. */
const ELEMENTS_MOST = 6_000;
/** The most elements a drawing comes to once each `use`, pattern and mask is drawn as often as it is asked for: a second or so, at the worst. */
export const DRAWN_MOST = 20_000;
/** An element counts once more for each so many characters it is written in: one long path is as much to draw as many short. */
const LONG = 256;

/** What runs, opens a page of its own, plays, sends or changes an address by itself. By name, in HTML and in SVG alike. */
const GONE = "script,noscript,template,iframe,frame,frameset,object,embed,applet,param,portal,fencedframe,video,audio,source,track,bgsound,link,meta,base,animate,animateMotion,animateTransform,set,handler,listener";
/** The addresses that may stay, where they are the page's own (`ownAddress`). */
const DRAWS = /^(?:src|href|xlink:href|background)$/i;
/** What else asks for a file, sends to one or says where the page is: never kept, whatever it says. */
const ASKS = /^(?:on.*|srcset|imagesrcset|srcdoc|poster|data|action|formaction|ping|manifest|archive|codebase|classid|longdesc|cite|lowsrc|dynsrc|sizes|pattern|autofocus|xmlns)$/i;
const LINKS = /^(?:a|area)$/;
const XHTML = "http://www.w3.org/1999/xhtml";

/**
 * The most letters laid out on the app's own thread: many times what a tile's window holds, and each may be a line of its
 * own. What comes after them, down the page, is left out. And the most `q`s given their marks: each looks for the one before.
 */
const [LETTERS_MOST, QUOTED_MOST] = [100_000, 200];

/** Where a page or a drawing is to be drawn: on the app's own thread, or apart from it, where it can be stopped. */
export type Where = "here" | "apart";
/**
 * The most elements a drawing drawn apart comes to once each `use` is all it uses: each is a real one, a kilobyte or two
 * of memory, and a few lines of them come to gigabytes before the time they are given is up. All else only takes time.
 */
export const SPREAD_MOST = 100_000;

// ------------------------------------------------------------------------------------------------ what it comes to

/** A part drawn for an element: `once`, for each of its `lines` (an arrowhead) or of their `points`, or for `each` thing painted under it (what it passes down). */
interface Ask {
  address: string;
  how: "once" | "lines" | "points" | "each";
}
/** What declarations have drawn: parts of the page, and, as so many elements, what else they cost each time. */
interface Asks {
  parts: Ask[];
  price: number;
  /** What its filters cost, over the whole window. */
  broad: number;
  /** It is a filter's or a mask's. */
  looks: boolean;
  /** Made as one layer, and then laid down: little, unless there is more in the element than itself. */
  group: number;
  /** Painted in a gradient. */
  graded: boolean;
  /** The dashes in each unit of the lines under it. */
  dash: number;
  /** How large its shape is said to be, more than can be told of a share; its box, in the page; and how much larger what is in it is drawn. */
  reach: number;
  box: number;
  scale: number;
  /** Laid out by its parts (`flex`, `grid`); and they by it, so that each is laid out again for the other. */
  boxes: boolean;
  mutual: boolean;
  /** Of its price, what its shadows and grounds are; and whether it takes those of what it stands in (`inherit`). */
  lends: number;
  takes: boolean;
  /** Set in columns. */
  columned: boolean;
  /** The furthest row and column a grid's words in it name, or make; whether it is placed by the grid's own end, or a name. */
  rows: number;
  cols: number;
  ends: boolean;
  /** Each thing in it is put in the first place there is room (`dense`): all of it is looked through again for each. */
  dense: boolean;
  /** Its parts are parts of the grid it is in itself: it has no box, or takes that one's lines. */
  through: boolean;
}
/** What an element comes to, all that is drawn for it with it. */
interface Cost {
  /** In elements. */
  drawn: number;
  /** Of that, what its filters are. */
  broad: number;
  /** How far past the window it goes, in windows: a filter is made as large as what it is of, seen or not. */
  far: number;
  lines: number;
  points: number;
  length: number;
  /** Its shapes painted in no gradient of their own. */
  plain: number;
  /** What its filters were let off, for being of small shapes. */
  spared: number;
}
/** What a value comes to with its variables put in: how long it is, how many layers it lists, what the drawings in it cost. */
interface Weight {
  size: number;
  layers: number;
  drawn: number;
  graded: boolean;
  /** The largest number in it that is no length (a line of a grid, how often one is repeated). */
  most: number;
  /** No less than what it comes to where it is part of a sum (`calc`). */
  worth: number;
  /** How many tracks of a grid it is, each `repeat` once. */
  tracks: number;
  /** Those of the variables being weighed that it asks for again: it is what they are further out. */
  loops: readonly string[];
}
const NO_WEIGHT: Weight = { size: 0, layers: 1, drawn: 0, graded: false, most: 0, worth: 1, tracks: 0, loops: [] };
/** What can't be told how far a grid goes by. */
const VAST = { most: Infinity, worth: Infinity, tracks: Infinity };

const ONCE = /^(?:clip-path|(?:-webkit-)?mask(?:-image)?|(?:-webkit-)?filter|(?:-webkit-)?backdrop-filter)$/;
const EACH = /^(?:fill|stroke)$/;
const ENDS = /^marker-(?:start|end)$/;
/** A gradient is colour: it draws nothing of its own. */
const GRADIENT = /^(?:linear|radial)Gradient$/;
/** What a line of a drawing is, and what else can be drawn round in one. */
const LINE = /^(?:path|line|polyline|polygon)$/;
const SHAPE = /^(?:rect|circle|ellipse)$/;
/** An attribute that is a drawing's own and never CSS: a line's points, a shape's size, what it is called. */
const OWN = /^(?:d|points|id|class|(?:xlink:)?href|x|y|[xy][12]|[rc][xy]?|width|height|viewBox|transform|pathLength)$/;

/** The most rules times elements matched to place what a sheet asks for, and tried by a browser at all. */
const [MATCHED_MOST, TRIED_MOST] = [3_000_000, 20_000_000];
/** The longest selector, once each rule within a rule says those it is in: ten `&` a level grow tenfold a level. */
const SELECTOR_MOST = 4_096;
/** The longest value with its variables put in: one that asks for another twice doubles each time. */
const SPELT_MOST = 65_536;
/** The most rules in its sheets, and the most kinds of movement that cost something. */
const [RULES_MOST, FRAMES_MOST] = [20_000, 500];
/** The most layers in one background, mask or list of shadows: a page made with care has two or three, and six at the most. */
const LAYERS_MOST = 6;
/** The most points across that a filter weighs for each it makes, and the most noises laid over each other. */
const [ORDER_MOST, OCTAVES_MOST] = [5, 4];
/** The most columns set in columns: each is laid out again for the one it is in. */
const COLUMNS_MOST = 4;
/** The most a grid's lines are numbered to, and its tracks repeated (a day in minutes); and so many take as long as an element. */
const [GRID_MOST, TRACKS] = [1_500, 50];
/** The most cells a grid comes to, its rows by its columns; and so many that one thing lies over take as long as an element. */
const [CELLS_MOST, CELLS] = [250_000, 1_250];
/** The most elements stand one in the other: past what a browser makes of any web page (512), as only a drawing's words can say. */
const DEEP_MOST = 600;
/**
 * The longest one file may hold up the app before any of it is drawn, from when it is first read until it is counted,
 * whatever it is that takes so long: each thing counted has its own bound, and this is for the one that was not thought
 * of. Many times what a page made with care takes.
 */
const COUNTED_MOST_MS = 1_000;
/** The most letters of styles a file has, all together but for the pictures and fonts written in them: as many as its rules may be (`RULES_MOST`), at fifty each. */
const STYLED_MOST = 1_000_000;

// What is made of a whole layer rather than drawn, in elements that take as long (measured over the whole window, near
// the slowest of three browsers): one that looks round each point (a blur), one that does not (a colour, a shift), a
// mask, a picture, a layer blended with what is under it, a box's shadow, a gradient; each point a filter weighs, each
// point of the window it spreads a shape by.
const [ROUND, FLAT, MASK, PICTURE, BLEND, SHADOW, GRADED, WEIGHED, SPREAD] = [160, 30, 60, 10, 50, 30, 3, 40, 100];
/** So many dashes take as long as an element; and a layer of one shape alone, that share of one of more. */
const [DASHES, ALONE] = [3, 3];
/** The least a filter costs, however small what it is of; and the most rules of size looked through to tell how small. */
const [SMALL, SIZES_MOST] = [12, 200];
const LAYER = /^(?:-webkit-)?(?:backdrop-)?filter$/;
/** What makes a shape larger than its own attributes say, by its styles. */
const RESIZED = /(?:^|[;{\s])(?:width|height|r|rx|ry|d)\s*:/i;
const MASKS = /^(?:-webkit-)?mask(?:-image)?$/;
const SHADOWS = /^(?:-webkit-)?box-shadow$|^text-shadow$/;
const LISTS = /^background(?:-image)?$/;
const UNSET = /^(?:none|normal|initial|unset)?$/;
/** Taken from what it stands in: as dear here as it is there. */
const TAKEN = /\binherit\b/;
/** Words that are passed down to all there is in an element, and written out for each. */
const WORDS = /^list-style(?:-type)?$/;
const COLUMNS = /^(?:-(?:webkit|moz)-)?column(?:s|-count|-width)$/;
const LOOKS_ROUND = /^fe(?:GaussianBlur|DropShadow|Morphology|DisplacementMap|DiffuseLighting|SpecularLighting|Turbulence|ConvolveMatrix)$/;
/** A drawing painted behind many elements is made once and laid down: each time costs this share of it. */
const LAID = 16;
/**
 * What has a price, or names what has: the rest of a page's styles are passed over. All of a file is read by this: what
 * comes before a name is asked for as a letter that is none of one, as WebKit takes forty times as long to look behind it.
 */
const COSTS = /url|inherit|filter|mask|marker|shadow|blend|(?:^|[\s;])opacity|isolation|background|dash|column|list-style|reflect|animation|display|content|grid|height|transform|scale|zoom|(?:^|[^-\w\x80-\uffff])--[-\w\x80-\uffff]*\(|attr\(|(?:^|[\s;])(?:d|width|height|r|rx|ry)\s*:/i;

/**
 * What says several things at once. Where one that holds a variable has a part of it said again, each of its other parts is
 * nothing in the browser's own words for it (`grid-row-start: ;`), and its value is nowhere but in the file's.
 */
const WHOLE = /(?:^|[^-\w\x80-\uffff\\])(all|(?:-(?:webkit|moz)-)?(?:animation|columns|mask)|background|grid(?:-(?:area|column|row|template))?|list-style|marker)[ \t\n\r\f]*:/gi;
/** Which of them may have said a part of one. */
const wholesOf = (part: string): string[] => {
  const name = part.replace(/^-(?:webkit|moz)-/, "");
  const lane = /^(grid-(?:row|column))-(?:start|end)$/.exec(name)?.[1];
  if (lane) return ["all", "grid-area", lane];
  if (name.startsWith("grid-template-")) return ["all", "grid", "grid-template"];
  if (name.startsWith("grid-auto-")) return ["all", "grid"];
  return ["all", name.startsWith("column-") ? "columns" : (/^(?:animation|background|list-style|marker|mask)(?=-)/.exec(name)?.[0] ?? "all")];
};

/** A selector that goes by where an element stands: one drawn again by a `use` stands alone, and what is made before or after one is no element. */
const PLACED = /::|:(?:before|after|first|last|only|nth|empty|root|has|not)/i;
/** In no other brackets of a selector does more that matches what is in them mean that it matches more. */
const WIDENS = /^(?:is|where|has|matches|-(?:webkit|moz)-any)$/i;
/** Every element there is, and one that goes by where it stands (`PLACED`), as what it is written for may. */
const ANY = ":not(:not(*))";

/** What can't be told how often it is drawn, is drawn within itself, or is nothing a page made with care has: taken as too much. */
class Untold extends Error {}
/** The time to count it in is up: too much, all of it, and not only the rule it was at. */
class Late extends Error {}

// Every pattern below reads what a file says, on the app's own thread, so none may have two ways to read the same
// letters: one that then finds no match tries them all.
const NUMBER = /[-+]?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?/gi;
const numbers = (s: string | null): number[] => (s?.match(NUMBER) ?? []).map(Number);
const largest = (n: readonly number[]): number => n.reduce((a, b) => Math.max(a, Math.abs(b)), 0);
const total = (n: readonly number[]): number => n.reduce((a, b) => a + Math.abs(b), 0);
/** What a string says, and strings, as `evened` leaves them. */
const SAID = String.raw`[^"\\]*(?:\\[^][^"\\]*)*`;
const STRINGS = new RegExp(`"${SAID}"`, "g");
const PARTED = new RegExp(`"${SAID}"|[()[\\]{};]`, "g");
const CLOSED: Record<string, string> = { "(": ")", "[": "]", "{": "}" };
/** What in a selector is a name's own letters, whatever they look like: a string, an escape. */
const CALLED = `"${SAID}"|\\\\(?:[0-9a-f]{1,6}[ \\t\\n\\r\\f]?|[^])`;
const NAMES = new RegExp(CALLED, "gi");
/** What is made in an element and is none itself. */
const MADE = String.raw`(?:::[\w-]+(?:\([^)]*\))?|:(?:before|after|first-line|first-letter)\b)`;
/** That, or a name that only looks like it. */
const MADE_IN = new RegExp(`${CALLED}|(^|[\\s>+~,(])?${MADE}`, "gi");
/** The same, and the brackets it may be in: each ends at its own, and any other in it closes nothing (`declared`). */
const MADE_WITHIN = new RegExp(`${CALLED}|${MADE}|:([-\\w]+)\\(|[()[\\]{}]`, "gi");
/**
 * A selector that tells what is made in an element by the element: what it matches, or more. In a bracket that matches
 * less for more in it, one not of `WIDENS`, that would be less: what is made in an element is none, and all are not it.
 */
const madeIn = (own: string): string => {
  const open: [string, boolean][] = [];
  for (const [c, fn] of own.matchAll(MADE_WITHIN)) {
    if (CLOSED[c] || fn) open.push([CLOSED[c] ?? ")", !fn || WIDENS.test(fn)]);
    else if (c === open.at(-1)?.[0]) open.pop();
    else if (c[0] === ":" && open.some(([, wide]) => !wide)) return ANY;
  }
  return own.replace(MADE_IN, (c, before?: string) => (/^["\\]/.test(c) ? c : before === undefined ? "" : `${before}*`));
};
/**
 * Whether a selector, `said`, goes by a name's namespace, which the page can't be asked for: it takes `h|p` for nothing,
 * alone or in an `:is()`. `*|p` it knows, and `[lang|="en"]` is none. Where a sheet has a namespace of its own (`spaced`)
 * any name is in that: less than what the page is asked for, and so more by what it is not, or is the first of.
 */
const foreign = (said: string, spaced: boolean): boolean => {
  const bare = said.replace(NAMES, "_");
  return /[^*]\|(?!=)/.test(bare) || (spaced && /:not\(|\sof\s/i.test(bare));
};
/** What in a selector stands for others (`&`, `:scope`, and what one that starts with `>` starts from), and what only looks like it: a string, an escape. */
const STOOD = new RegExp(`"${SAID}"|\\\\[^]|:([-\\w]+)\\(|[()[\\]{}]|&|:scope(?![-\\w\\x80-\\uffff])|(?:^|,)[ \\t\\n\\r\\f]*(?=[>+~])`, "gi");
/**
 * A rule's selector as the page is asked for it: `&` as the rule it is in (`under`), `:scope` as what its `@scope` starts
 * from (`scope`), which the page itself would take for its root. What it matches, or more: never less. `start`: it is
 * where a scope starts, which is in no rule unless it says so.
 */
const reached = (said: string, under: string, scope: string, start = false): string => {
  const its = under || scope;
  if (!its) return said;
  // Told before it is put together: putting it together is what would stop the app.
  const times = said.match(/&|:scope|(?:^|,)\s*[>+~]/gi)?.length || (under && !start ? 1 : 0);
  if (times && said.length + times * (Math.max(under.length, scope.length) + 5) > SELECTOR_MOST) throw new Untold();
  let [stands, told] = [false, true];
  const open: [string, boolean][] = [];
  const out = said.replace(STOOD, (c, fn?: string) => {
    if (CLOSED[c] || fn) open.push([CLOSED[c] ?? ")", !fn || WIDENS.test(fn)]);
    else if (c === open.at(-1)?.[0]) open.pop();
    else if (c === "&" || (scope && c[0] === ":")) {
      stands ||= c === "&";
      // All that may be meant is more than what is: less of it is matched by what it is not.
      if ((scope || its.includes(ANY)) && open.some(([, wide]) => !wide)) told = false;
      return `:is(${c === "&" ? its : scope})`;
    } else if (!open.length && /^,?\s*$/.test(c)) return (stands = true), `${c}:is(${its}) `;
    return c;
  });
  return !told ? ANY : under && !stands && !start ? `:is(${under}) ${out}` : out;
};
/** Declarations, `evened`, one by one: a `;` in a string, or in brackets, ends none. */
const declared = (css: string): string[] => {
  const got: string[] = [];
  const open: string[] = [];
  let from = 0;
  for (const { 0: c, index } of css.matchAll(PARTED)) {
    if (CLOSED[c]) open.push(CLOSED[c]);
    // Any other than the last one's own closes nothing, as a browser has it.
    else if (c === open.at(-1)) open.pop();
    else if (c === ";" && !open.length) got.push(css.slice(from, index)), (from = index + 1);
  }
  return [...got, css.slice(from)].filter((one) => one.trim());
};
/** What is given from `from` on, `evened`: to its `;`, or to the end of the rule it is in. */
const valueAt = (css: string, from: number): string => {
  const open: string[] = [];
  const parted = new RegExp(PARTED);
  parted.lastIndex = from;
  for (let got = parted.exec(css); got; got = parted.exec(css)) {
    const [c] = got;
    if (CLOSED[c]) open.push(CLOSED[c]);
    else if (c === open.at(-1)) open.pop();
    else if (!open.length && (c === ";" || c === "}")) return css.slice(from, got.index);
  }
  return css.slice(from);
};
/** What CSS takes for a space. `trim`, and `\s`, take letters of its names for one too. */
const SPACES = " \t\n\r\f";
const trimmed = (said: string): string => {
  let [from, to] = [0, said.length];
  while (from < to && SPACES.includes(said[from]!)) from++;
  while (to > from && SPACES.includes(said[to - 1]!)) to--;
  return said.slice(from, to);
};
/** What a declaration gives, without the word that it goes before others. */
const givenIn = (said: string): string => trimmed(said.replace(/!\s*important\s*$/i, ""));
/**
 * Declarations that can be read by their letters alone: what is escaped in them is no bracket, slash, quote or `;`, but
 * for in a string, and each string is in `"` and has an end.
 */
const evened = (css: string): string => {
  const plain = css.replaceAll("/**/", " ");
  if (!/[\\']/.test(plain)) return plain;
  let [out, open] = ["", ""];
  for (const [c] of plain.matchAll(/[^"'\\]+|\\[^]|["'\\]/g)) {
    if (c[0] === "\\") out += !open ? "\\_" : c.length > 1 ? c : "";
    else if (c !== '"' && c !== "'") out += c;
    else if (!open || c === open) (open = open ? "" : c), (out += '"');
    else out += c === '"' ? '\\"' : c;
  }
  return open ? `${out}"` : out;
};
/** An address as a browser, or `cssInert`, writes it, and what it says once its escapes are read. */
const ADDRESS = new RegExp(`\\burl\\("(${SAID})"\\)`, "g");
const plainly = (said: string): string => said.replace(/\\([^])/g, "$1");

/** A length in points, near enough to tell a large one: all the numbers in it, each by its unit. */
const UNIT: Record<string, number> = { "%": 8, em: 16, rem: 16, ex: 8, ch: 8, vw: 8, vh: 5, vmin: 5, vmax: 8, in: 96, cm: 38, mm: 3.8, pt: 1.4, pc: 16 };
const inPoints = (said: string): number => [...said.matchAll(/([-+]?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?)(%|[a-z]+)?/gi)].reduce((n, [, v, unit]) => n + Math.abs(Number(v)) * (UNIT[unit?.toLowerCase() ?? ""] ?? 1), 0);
/** The numbers in it that stand alone: no length, no part of a name. */
const alone = (said: string): number[] => (said.match(/(?<![\w.#-])[-+]?(?:\d+(?:\.\d*)?|\.\d+)(?:e[-+]?\d+)?(?![\w.%-])/gi) ?? []).map(Number);
/**
 * Each sum in it (`calc`, and what works one out as `calc` does), whole, however deep its brackets go; one never closed
 * goes to the end. One in another is not told by itself: what the outer one is held to, all in it is.
 */
const sums = (said: string): string[] => {
  const got: string[] = [];
  let past = 0;
  for (const { 0: { length }, index } of said.matchAll(/(?<!min)(?:calc|min|max|clamp)\(/gi)) {
    if (index < past) continue;
    const from = index + length;
    let [deep, i] = [1, from];
    for (; i < said.length; i++) if ((deep += said[i] === "(" ? 1 : said[i] === ")" ? -1 : 0) === 0) break;
    got.push(said.slice(from, i));
    past = i;
  }
  return got;
};
/** What stands for something else than is written there, slashes, words and all; `env`, for what it falls back on. */
const STANDS = /\b(?:var|env|inherit)\(/i;
/** A variable asked for, by its name, however that is spelt: here, or (`inherit`) as what this stands in has it. */
const ASKED = /\b(var|inherit)\([ \t\n\r\f]*([^ \t\n\r\f,()]*)/gi;
/**
 * What no grid's words have beside a variable, strings apart: a letter that ends one thing or begins another in some place
 * and not in others, a space that is none in CSS, a function that is not read here.
 */
const ODD = /[\0-\x08\v\x0e-\x1f!#$&':;<=>?@\\^`{|}~\x7f-\xa0\u1680\u2000-\u206f\u3000\ufeff]|(?:^|[^-\w\x80-\uffff])(?!(?:var|env|inherit|(?:-(?:webkit|moz)-)?calc|min|max|clamp|minmax|repeat|fit-content)\(|x-)[-\w\x80-\uffff]+\(/i;
/** What a value's layers and variables are told by: its strings, passed over, and its brackets and commas. */
const HELD = new RegExp(`"${SAID}"|${ASKED.source}|\\benv\\(|[(),]`, "gi");
/**
 * No less than what a sum comes to as a number, whatever its brackets and whatever its variables stand for, `worth` of
 * each: all in it multiplied, twice over for each time two are added, and by as much again as what it is divided by is
 * under one. Divided by anything but a number written there, it can't be told: only so does a length ever make a number.
 */
const worked = (of: string, worth: (name: string, by: string) => number): number => {
  const bare = of.replace(/--[-\w]+/g, " ");
  if (/\binfinity\b/i.test(bare)) return Infinity;
  const over = [...bare.matchAll(/\/\s*([-+]?(?:\d+(?:\.\d*)?|\.\d+)(?:e[-+]?\d+)?)(?![\w.%-])/gi)].map(([, v]) => Math.abs(Number(v)));
  if (over.length < bare.split("/").length - 1) return Infinity;
  const added = bare.match(/\+(?![\d.])|-(?![\w.-])/g)?.length ?? 0;
  const named = bare.match(/\b(?:pi|e)\b/gi)?.length ?? 0;
  let n = 2 ** added * 4 ** named;
  for (const v of alone(bare)) n *= Math.max(1, Math.abs(v));
  for (const v of over) n *= Math.max(1, 1 / v);
  for (const [, by, name] of of.matchAll(ASKED)) n *= worth(name!, by!);
  return n;
};
/** Whether a sum that can be told is one of lengths, and so no number. Not where a variable is in it: one it falls back on may never be used. */
const ofLengths = (of: string): boolean => !STANDS.test(of) && /(?<![\w.#-])[-+]?(?:\d+(?:\.\d*)?|\.\d+)(?:e[-+]?\d+)?(?:%|(?!e[-+]?\d)[a-z])/i.test(of);
/** A value's parts between the slashes it is written with, but for those in its brackets. */
const slashed = (said: string): string[] => {
  const got: string[] = [];
  let [deep, from] = [0, 0];
  for (const { 0: c, index } of said.matchAll(/[()/]/g)) {
    if (c !== "/") deep += c === "(" ? 1 : -1;
    else if (!deep) got.push(said.slice(from, index)), (from = index + 1);
  }
  return [...got, said.slice(from)];
};
/** How many tracks are written in it, or a few more: a function's as one but for what a variable falls back on, and a `repeat`'s once; or, of a drawing of the grid in strings, its rows. */
const tracksIn = (said: string): number => {
  // One with no end is taken to the end, and left as it is.
  let bare = said.replace(STRINGS, " s ").replace(/repeat\([^,]*(,?)/gi, (all, end) => (end ? " " : all)).replace(/\[[^\]]*(\]?)/g, (all, end) => (end ? " " : all));
  for (let i = 0; i < 3; i++) bare = bare.replace(/(?<![\w-])(?!(?:var|env|inherit)\()[\w-]+\([^()]*\)/gi, "f");
  return bare.match(/[^\s(),]+/g)?.length ?? 0;
};
/** A drawing's box as every browser reads one: four numbers, and nothing else. */
const BOX = /^ ?(?:[-+]?(?:\d+(?:\.\d+)?|\.\d+)(?:e[-+]?\d+)?(?: ?, ?(?!$)| (?!$)| ?$)){4}$/i;
const isBox = (said: string): boolean => {
  const plain = said.replace(/[ \t\r\n]+/g, " ");
  if (plain.length > LONG) return false;
  const all = numbers(plain);
  return BOX.test(plain) && all[2]! >= 0 && all[3]! >= 0 && largest(all) < 1e30;
};
/** How much larger (or smaller) a transform draws what it is of; one that only turns it or moves it is 1. */
const scaleOf = (said: string): number => [...said.matchAll(/\b(scale\w*|matrix(?:3d)?)\(([^)]*)/gi)].reduce((n, [, fn, of]) => n * largest(/^scale/i.test(fn!) ? numbers(of!) : numbers(of!).slice(0, fn!.length > 6 ? 11 : 4)), 1);

/** How many numbers each letter of a path takes. */
const TAKES: Record<string, number> = { m: 2, l: 2, h: 1, v: 1, c: 6, s: 4, q: 4, t: 2, a: 7 };
/** A line's points, no less than its length, how far from nought it goes, and the box it is in. A path that is damaged ends where it is. */
export function walk(d: string): { points: number; length: number; far: number; w: number; h: number } {
  const [GAP, ONE, FLAG] = [/[\s,]*/y, new RegExp(NUMBER.source, "iy"), /[01]/y];
  let at = 0;
  const next = (re: RegExp): string => {
    re.lastIndex = at;
    const got = re.exec(d)?.[0] ?? "";
    at += got.length;
    return got;
  };
  let [x, y, sx, sy, bx, by, points, length, far] = [0, 0, 0, 0, 0, 0, 0, 0, 0];
  let letter = "";
  let [x0, y0, x1, y1] = [Infinity, Infinity, -Infinity, -Infinity];
  const seen = (px: number, py: number, by = 0) => {
    (x0 = Math.min(x0, px - by)), (y0 = Math.min(y0, py - by)), (x1 = Math.max(x1, px + by)), (y1 = Math.max(y1, py + by));
    far = Math.max(far, Math.abs(px) + by, Math.abs(py) + by);
  };
  const to = (nx: number, ny: number, long: number) => {
    (length += long), points++;
    (x = nx), (y = ny);
    seen(x, y);
  };
  for (;;) {
    next(GAP);
    if (at >= d.length) break;
    if (/[a-z]/i.test(d[at]!)) {
      letter = d[at++]!;
      // Not one a line has: a browser draws it to here.
      if (!/[mlhvcsqtaz]/i.test(letter)) break;
      if (/z/i.test(letter)) to(sx, sy, Math.hypot(x - sx, y - sy));
      continue;
    }
    const kind = letter.toLowerCase();
    const n = TAKES[kind];
    if (!n) break;
    const v: number[] = [];
    while (v.length < n) {
      next(GAP);
      const got = next(kind === "a" && (v.length === 3 || v.length === 4) ? FLAG : ONE);
      if (!got) break;
      v.push(Number(got));
    }
    if (v.length < n) break;
    const [ox, oy] = letter === kind ? [x, y] : [0, 0];
    if (kind === "h") to(ox + v[0]!, y, Math.abs(ox + v[0]! - x));
    else if (kind === "v") to(x, oy + v[0]!, Math.abs(oy + v[0]! - y));
    else if (kind === "a") {
      const [ex, ey] = [ox + v[5]!, oy + v[6]!];
      const straight = Math.hypot(ex - x, ey - y);
      const [small, large] = [Math.min(Math.abs(v[0]!), Math.abs(v[1]!)), Math.max(Math.abs(v[0]!), Math.abs(v[1]!))];
      // One too small to reach from end to end is drawn as much larger as it must be.
      const round = small ? 2 * Math.PI * large * Math.max(1, straight / 2 / small) : straight;
      seen(x, y, round / 3);
      to(ex, ey, round);
    } else {
      // From corner to corner of what bends it: never shorter than the curve.
      const corners: [number, number][] = kind === "s" || kind === "t" ? [[2 * x - bx, 2 * y - by]] : [];
      for (let i = 0; i < n; i += 2) corners.push([ox + v[i]!, oy + v[i + 1]!]);
      let [long, px, py] = [0, x, y];
      for (const [qx, qy] of corners) (long += Math.hypot(qx - px, qy - py)), (px = qx), (py = qy), seen(qx, qy);
      [bx, by] = corners.at(-2) ?? [px, py];
      // A move draws nothing.
      to(px, py, kind === "m" ? 0 : long);
      if (kind === "m") (sx = x), (sy = y), (letter = letter === "m" ? "l" : "L");
    }
    if (!/[csqt]/.test(kind)) (bx = x), (by = y);
  }
  return { points, length, far, w: Math.max(0, x1 - x0), h: Math.max(0, y1 - y0) };
}

/** A shape of a drawing, by its own attributes: its points, no less than its length round, and how far it goes. */
function shapeOf(el: Element): { points: number; length: number; far: number; w: number; h: number } {
  const said = (k: string) => inPoints(el.getAttribute(k) ?? "");
  if (el.localName === "path") return walk(el.getAttribute("d") ?? "");
  if (el.localName === "polyline" || el.localName === "polygon") return walk(`M${numbers(el.getAttribute("points")).join(" ")}${el.localName === "polygon" ? "z" : ""}`);
  if (el.localName === "line") return walk(`M${said("x1")} ${said("y1")}L${said("x2")} ${said("y2")}`);
  const [w, h] = [said("width") + 2 * Math.max(said("r"), said("rx")), said("height") + 2 * Math.max(said("r"), said("ry"))];
  return { points: 5, w, h, length: 4 * (w + h), far: Math.max(said("x") + said("cx") + w, said("y") + said("cy") + h) };
}

/**
 * How many elements `root` comes to as it is drawn: one that uses another counts all of that one, each time, and a
 * filter or a mask as many as take as long. A few lines that use each other ten at a time come to billions, and drawing
 * them would stop the app. More than `most`: too many, or more than can be told: a part that is not there, one drawn
 * within itself, one nested too deep to count; or what is only made to cost (`Untold`): that is refused, never priced.
 * `until`: when the time to count its file in is up. `inside`: what the drawing in a `data:` address comes to. `asIs`: only at the size it says it is, for drawn any larger
 * what is small in it would be too much.
 */
function drawnCount(root: Element, until: number, inside: (address: string) => number = () => 0, most = DRAWN_MOST): { drawn: number; asIs: boolean } {
  const inTime = (): void => {
    if (performance.now() > until) throw new Late();
  };
  const doc = root.ownerDocument;
  const all = [root, ...root.querySelectorAll("*")];
  const known = new Map<Element, Cost>();
  const open = new Set<Element>();
  const styled = new Map<Element, Asks>();
  /** The moving frames that cost something, by name: an element is left as its last frame has it. */
  const moving = new Map<string, Asks>();
  /** What each of its variables is given, wherever it is. */
  const variables = new Map<string, string[]>();

  /** The elements an address may name, but for gradients. */
  const named = (address: string): Element[] => {
    const found = partNames(address).flatMap((id) => doc.getElementById(id) ?? []);
    if (!found.length) throw new Untold();
    return found.filter((el) => !GRADIENT.test(el.localName));
  };
  /** Whether it, or its styles, say anything of `what`. */
  const says = (what: RegExp): boolean => all.some((el) => (el.localName === "style" ? what.test(el.textContent ?? "") : [...el.attributes].some((a) => what.test(a.name) || (a.name === "style" && what.test(a.value)))));
  const dashed = says(/dasharray/i);

  const nothing = (): Asks => ({ parts: [], price: 0, broad: 0, looks: false, group: 0, graded: false, dash: 0, reach: 0, box: 0, scale: 1, boxes: false, mutual: false, lends: 0, takes: false, columned: false, rows: 0, cols: 0, ends: false, dense: false, through: false });
  const some = (a: Asks): boolean => a.parts.length > 0 || a.looks || a.graded || a.boxes || a.mutual || a.takes || a.columned || a.dense || a.through || a.rows + a.cols > 0 || a.price + a.group + a.dash + a.reach + a.box > 0 || a.scale > 1;
  /** Two that both hold; `either`: one or the other does. */
  const joined = (a: Asks, b: Asks, either = false): Asks => {
    const both = either ? Math.max : (x: number, y: number) => x + y;
    return {
      parts: [...a.parts, ...b.parts],
      price: both(a.price, b.price),
      broad: both(a.broad, b.broad),
      looks: a.looks || b.looks,
      group: Math.max(a.group, b.group),
      graded: a.graded || b.graded,
      // One of them is the one that holds.
      dash: Math.max(a.dash, b.dash),
      reach: Math.max(a.reach, b.reach),
      box: Math.max(a.box, b.box),
      scale: either ? Math.max(a.scale, b.scale) : a.scale * b.scale,
      boxes: a.boxes || b.boxes,
      mutual: a.mutual || b.mutual,
      lends: both(a.lends, b.lends),
      takes: a.takes || b.takes,
      columned: a.columned || b.columned,
      rows: Math.max(a.rows, b.rows),
      cols: Math.max(a.cols, b.cols),
      ends: a.ends || b.ends,
      dense: a.dense || b.dense,
      through: a.through || b.through,
    };
  };

  const weights = new Map<string, Weight>();
  /** The variables being weighed, each for the one before it; and the last of them. */
  const inHand = new Set<string>();
  let last = "";
  /** How many elements stand one in the other, at the most. */
  let deepest = 1;
  /** What a variable comes to, as the most it is ever given: asked for `by` a `var`, or an `inherit`. */
  const weightOf = (name: string, by: string): Weight => {
    // Spelt another way, it may be, than where it is given: which one it is can't be told.
    if (name.includes("\\") || !name.startsWith("--")) return { ...NO_WEIGHT, ...VAST, size: Infinity };
    // One that asks for itself stands for nothing. By way of another, or of what it stands in, it is what that one has
    // further out, and may be as much more again for each element it is in.
    if (inHand.has(name)) return name === last && !/^inherit$/i.test(by) ? NO_WEIGHT : { ...NO_WEIGHT, ...VAST, loops: [name] };
    let its = weights.get(name);
    if (its) return its;
    its = NO_WEIGHT;
    const before = last;
    inHand.add((last = name));
    for (const v of variables.get(name) ?? []) {
      const w = weigh(v);
      its = { worth: Math.max(its.worth, w.worth), tracks: Math.max(its.tracks, w.tracks), size: Math.max(its.size, w.size), layers: Math.max(its.layers, w.layers), drawn: Math.max(its.drawn, w.drawn), graded: its.graded || w.graded, most: Math.max(its.most, w.most), loops: [...new Set([...its.loops, ...w.loops])].filter((of) => of !== name) };
    }
    inHand.delete(name);
    last = before;
    // Weighed as part of one that is in hand, it is not all it comes to by itself.
    if (!its.loops.length) weights.set(name, its);
    return its;
  };
  /** What `value` comes to with its variables put in, each as the most it is ever given. */
  const weigh = (value: string): Weight => {
    inTime();
    // Neither what is in a string nor a variable's name is a number in it. One too long to read is none a grid has.
    const told = value.replace(STRINGS, " ");
    const bare = told.replace(/--[-\w]+/g, " ");
    const whole = value.length <= SPELT_MOST / 8;
    const got: Weight = { size: value.length > LONG ? value.replace(/data:[^"]*/gi, "").length : value.length, layers: 1, drawn: 0, graded: /gradient\(|url\(/i.test(value), most: 0, worth: 1, tracks: 0, loops: [] };
    const read = whole && !(STANDS.test(told) && ODD.test(told));
    Object.assign(got, read ? { most: largest(alone(bare)), tracks: tracksIn(value) } : VAST);
    for (const [, u] of value.matchAll(ADDRESS)) if (/^data:/i.test(u!)) got.drawn += Math.ceil(inside(plainly(u!)) / LAID);
    // The layers in each bracket that is open. One that stands for something (`its` layers) is a list where it stands: that,
    // or what it falls back on, after its first comma.
    const open: { layers: number; its: number | null }[] = [{ layers: 1, its: 0 }];
    let again = 0;
    const close = () => {
      const { layers, its } = open.pop()!;
      if (its !== null) open.at(-1)!.layers += Math.max(its, layers) - 1;
    };
    for (const [c, by, name] of value.matchAll(HELD)) {
      if (c === ",") open.at(-1)!.layers++;
      else if (c === "(") open.push({ layers: 0, its: null });
      else if (c === ")") open.length > 1 && close();
      else if (by) {
        const its = weightOf(name!, by);
        (got.size += its.size), (got.drawn += its.drawn), (got.graded ||= its.graded);
        if (its.loops.length) again++, (got.loops = [...got.loops, ...its.loops]);
        (got.most = Math.max(got.most, its.most)), (got.tracks += its.tracks);
        open.push({ layers: 0, its: its.layers });
      } else if (c[0] !== '"') open.push({ layers: 0, its: 1 });
    }
    while (open.length > 1) close();
    got.layers = open[0]!.layers;
    // What it is further out, and this: as much more for each element it is in, and twice that, more than once, has no end.
    if (again) {
      const more = again > 1 ? Infinity : deepest;
      (got.size *= more), (got.drawn &&= got.drawn * more), (got.layers = again > 1 ? Infinity : 1 + (got.layers - 1) * more);
    }
    if (!read) return got;
    const worth = (name: string, by: string) => weightOf(name, by).worth;
    for (const of of sums(told)) {
      const n = worked(of, worth);
      if (n === Infinity || !ofLengths(of)) got.most = Math.max(got.most, n);
    }
    // Asked for in a sum, it is as if it stood there.
    got.worth = worked(told, worth);
    return got;
  };

  /** What `css` (declarations, as a browser writes them: a rule's, a `style`'s, or an attribute's as one) has drawn: too much, where that is refused. */
  const asksOf = (css: string): Asks => {
    try {
      return read(css);
    } catch (e) {
      // Only where it is asked for: a rule for nothing in it draws nothing.
      if (e instanceof Untold) return { ...nothing(), price: Infinity };
      throw e;
    }
  };
  /** What each that says several things at once, with a variable in it, comes to at the most, wherever in the file it is. */
  let wholes: Map<string, Set<string>> | null = null;
  const whole = new Map<string, Asks>();
  const wholeOf = (name: string): Asks => {
    let its = whole.get(name);
    if (its) return its;
    if (!wholes) {
      wholes = new Map();
      for (const el of all) {
        // A sheet may be seen itself, and have a `style` of its own.
        for (const css of [el.getAttribute("style"), el.localName === "style" && el.textContent]) {
          const said = evened(css || "");
          for (const { 0: { length }, 1: what, index } of said.matchAll(WHOLE)) {
            inTime();
            const value = valueAt(said, index + length);
            if (!STANDS.test(value)) continue;
            const plain = what!.toLowerCase().replace(/^-(?:webkit|moz)-/, "");
            wholes.set(plain, (wholes.get(plain) ?? new Set()).add(value));
          }
        }
      }
    }
    its = nothing();
    for (const value of wholes.get(name) ?? []) its = joined(its, asksOf(`${name}:${value}`), true);
    whole.set(name, its);
    return its;
  };
  const read = (css: string): Asks => {
    let asks = nothing();
    if (css.length <= LONG && !COSTS.test(css)) return asks;
    /** Those that said a part of it which is told nowhere else: each is counted once. */
    const gone = new Set<string>();
    for (const one of declared(evened(css))) {
      const colon = one.indexOf(":");
      const name = trimmed(one.slice(0, colon)).toLowerCase();
      const value = givenIn(one.slice(colon + 1));
      const words = value.replace(STRINGS, '""').toLowerCase();
      for (const [, said] of value.matchAll(ADDRESS)) {
        const address = plainly(said!);
        if (/^data:/i.test(address) || !address.includes("#")) continue;
        const parts = named(address);
        if (!parts.length) asks.graded = true;
        // Kept in a variable, it is drawn wherever that is asked for: no one place.
        else if (!/^-?[a-z][a-z-]*$/.test(name)) throw new Untold();
        else asks.parts.push({ address, how: ONCE.test(name) ? "once" : EACH.test(name) ? "each" : ENDS.test(name) ? "lines" : "points" });
      }
      // What a variable is given costs where it is asked for.
      if (name.startsWith("--")) continue;
      if (!value) {
        for (const of of wholesOf(name)) if (!gone.has(of)) gone.add(of), (asks = joined(asks, wholeOf(of)));
        continue;
      }
      if (/^(?:(?:min-|max-)?height|grid(?:-(?:template|auto).*)?)$/.test(name) && (STANDS.test(words) || (name.startsWith("grid") ? /%|content|auto/ : /%|content/).test(words))) asks.mutual = true;
      const weight = weigh(value);
      const { size, layers, drawn, graded, most } = weight;
      // Too long once put together, or put together from what is not read here: a function of the page's own, an attribute's words.
      if (size > SPELT_MOST || (name !== "content" && /(?:^|[^-\w\x80-\uffff])(?:--[-\w\x80-\uffff]*|attr)\(/.test(words))) throw new Untold();
      asks.price += Math.floor(size / LONG) + drawn;
      const taken = TAKEN.test(words);
      // A part, or all there is, taken from what it stands in: drawn again within itself, each time at one more remove.
      if (taken && (name === "all" || ONCE.test(name))) throw new Untold();
      if (WORDS.test(name) && size > LONG) throw new Untold();
      // A number or two before a heading is nothing; each is worked out from all those before it.
      if (name === "content") asks.price += Math.floor((words.split("counter(").length - 1) / 3);
      if (COLUMNS.test(name)) asks.columned ||= !/^(?:auto|initial|unset|\s)*$/.test(words);
      else if (name.startsWith("grid")) {
        if (!(most <= GRID_MOST)) throw new Untold();
        // How many tracks it comes to: no more than are written, each time they are.
        asks.price += Math.floor((most * size) / LONG + most / TRACKS);
        reaches(asks, name, value, words, weight);
      }
      if (LAYER.test(name)) {
        for (const [, fn] of words.matchAll(/(?<![\w-])([\w-]+)\(/g)) {
          // Kept in variables that ask for each other, one blur is a thousand.
          if (fn === "var" || fn === "inherit") throw new Untold();
          asks.broad += /^(?:blur|drop-shadow)$/.test(fn!) ? ROUND : fn === "url" ? 0 : FLAT;
          asks.looks = true;
        }
      } else if (LISTS.test(name) || MASKS.test(name) || SHADOWS.test(name)) {
        if (layers > LAYERS_MOST) throw new Untold();
        if (!MASKS.test(name)) {
          // Free where it is only what it stands in has: a variable that falls back on that is what the variable holds.
          const its = words === "inherit" || UNSET.test(words) ? 0 : SHADOWS.test(name) ? layers * SHADOW : graded ? layers * GRADED : 0;
          (asks.price += its), (asks.lends += its + drawn), (asks.takes ||= taken);
        } else if (words.includes("(")) (asks.price += layers * MASK), (asks.looks = true);
      } else if (name === "mix-blend-mode" || name === "background-blend-mode") asks.price += UNSET.test(words.replace(/normal|[\s,]/g, "")) ? 0 : BLEND;
      else if (name === "isolation") asks.group = words === "isolate" || taken ? BLEND : asks.group;
      else if (name === "opacity") asks.group = /^(?:1|1\.0*|100%)$/.test(words) || UNSET.test(words) ? asks.group : BLEND;
      // A line's shape said where its points are not counted, and what draws all it is of a second time.
      else if (name === "d" || name === "-webkit-box-reflect") {
        if (!UNSET.test(words)) throw new Untold();
      } else if (name === "stroke-dasharray") asks.dash = Math.max(asks.dash, dashesOf(words));
      else if (/^(?:width|height|r|rx|ry|min-width|min-height)$/.test(name)) {
        // How large is asked only of what is vast, or where a line's length is.
        const reach = inPoints(words);
        if (dashed) asks.box = Math.max(asks.box, words.includes("(") ? Infinity : reach);
        if (dashed || reach > 4 * SITE_W) asks.reach = Math.max(asks.reach, dashed && /[^-+\d.epx\s]/.test(words) && !/^auto$/.test(words) ? Infinity : reach);
      } else if (name === "transform") asks.scale *= Math.max(1, scaleOf(words));
      else if (name === "scale" || name === "zoom") asks.scale *= Math.max(1, largest(numbers(words)) / (words.includes("%") ? 100 : 1));
      else if (name === "display") (asks.boxes ||= /flex|grid/.test(words) || STANDS.test(words)), (asks.through ||= /contents/.test(words) || STANDS.test(words));
      else if (/^(?:-webkit-)?animation(?:-name)?$/.test(name)) for (const [frames, its] of moving) if (value.includes(frames) || STANDS.test(value) || value.includes("\\")) asks = joined(asks, its);
    }
    return asks;
  };

  /** Takes note of how far down and across a grid goes by what `value`, which comes to `weight`, says of it: of its tracks, or of where in them something lies. */
  const reaches = (asks: Asks, name: string, value: string, words: string, weight: Weight): void => {
    const [, of = ""] = /^grid(?:-(.*))?$/.exec(name) ?? [];
    if (of === "auto-flow" || !of) asks.dense ||= words.includes("dense") || STANDS.test(words);
    if (/gap|flow/.test(of)) return;
    const placed = /^(?:area|(?:row|column)(?:-start|-end)?)$/.test(of);
    // By its letters, a string is as good as an empty one.
    const parts = slashed(value.replace(STRINGS, '""'));
    // An area has four, and is none with more.
    if (parts.length > 4) throw new Untold();
    const weighed = parts.length > 1 ? parts.map(weigh) : [weight];
    const down = /^(?:row|(?:template|auto)-rows)/.test(of);
    const across = /^(?:column|(?:template|auto)-columns)/.test(of);
    // Rows and columns by turns, but where what stands for something else may hold a slash of its own.
    const turns = !down && !across && !STANDS.test(words);
    // Where a name or the grid's own end says, it is one at the least: how far that is, the grid says.
    const ends = placed && /[-a-z_(\\\u0080-\uffff]/.test(words.replace(/\b(?:span|auto)\b/g, ""));
    asks.ends ||= ends;
    const far = (its: Weight[]): number => its.reduce((n, { most, tracks }) => Math.max(n, most, placed ? 0 : Math.max(1, most) * tracks), ends ? 1 : 0);
    if (!across) asks.rows = Math.max(asks.rows, far(turns ? weighed.filter((_, i) => i % 2 === 0) : weighed));
    if (!down) asks.cols = Math.max(asks.cols, far(turns ? weighed.filter((_, i) => i % 2 === 1) : weighed));
    if (placed) return;
    asks.through ||= words.includes("subgrid");
    if (down || across) return;
    // Drawn in strings: as many columns as there are words in one, and in a variable they may be anything.
    for (const [said] of value.matchAll(STRINGS)) asks.cols = Math.max(asks.cols, said.trim().split(/\s+/).length);
    if (!turns) asks.cols = Math.max(asks.cols, weight.size / 2);
  };

  /** How many dashes a line has for each unit of its length. */
  const dashesOf = (value: string): number => {
    // One that takes them from what it stands in is counted there, for all there is in it: where that is all it says, and
    // never where it is what a variable falls back on, or the variable's name.
    if (UNSET.test(value) || value === "inherit") return 0;
    const own = numbers(value);
    // In a share of the drawing, or worked out: how short can't be told.
    if (!own.length || /[^\s,]/.test(value.replace(NUMBER, "").replaceAll("px", ""))) throw new Untold();
    // Of no length at all, it is a whole line.
    return total(own) ? own.length / total(own) : 0;
  };
  let stretched = 0;
  /**
   * How many times longer a line may be on the screen than it is written, where its dashes are the screen's own. A
   * drawing is shown at its tile's size (`sizedTo`); one in a page at what its styles make of it, once all are placed.
   */
  const stretch = (): number => {
    if (stretched) return stretched;
    if (!says(/vector-effect/i)) return (stretched = 1);
    // Made larger on the way, by a part of it or its styles: how much can't be told.
    if (all.some((el) => /scale|matrix|zoom/i.test(`${el.getAttribute("transform") ?? ""}${el.getAttribute("style") ?? ""}${el.localName === "style" ? el.textContent : ""}`))) return (stretched = Infinity);
    const page = root.firstElementChild?.localName === "foreignObject";
    const times = all.map((el) => {
      if (!el.hasAttribute("viewBox")) return 1;
      const [, , w = 0, h = 0] = numbers(el.getAttribute("viewBox"));
      const fitted = !/none|slice/i.test(el.getAttribute("preserveAspectRatio") ?? "");
      if (el === root) return (2 * SITE_W) / (fitted ? Math.max(w, h) : Math.min(w, h));
      // A drawing in a drawing in a drawing; or a symbol, drawn as large as each use of it says.
      if (el.localName !== "svg" || !page || el.parentElement!.closest("svg") !== root) return Infinity;
      return Math.max(4 * SITE_W, inPoints(el.getAttribute("width") ?? ""), inPoints(el.getAttribute("height") ?? ""), asksBy(el).box) / Math.min(w, h);
    });
    return (stretched = Math.max(1, largest(times)));
  };
  let lettered = 0;
  /** The largest letters anywhere in it: what is written in dashes is as long as they are large. */
  const letters = (): number =>
    (lettered ||= Math.max(16, largest(all.flatMap((el) => [inPoints(el.getAttribute("font-size") ?? ""), ...[...`${el.getAttribute("style") ?? ""};${el.localName === "style" ? el.textContent : ""}`.matchAll(/font(?:-size)?\s*:([^;}]*)/gi)].map(([, v]) => inPoints(v!))]))));

  /** The rules that say how large something is; none can be told where a moving frame does. */
  const sizes: string[] = [];
  let resized = false;
  let matched = 0;
  let tried = 0;
  const elements = doc.getElementsByTagName("*").length;
  /** Whether the sheet that is placed has a namespace of its own, and what it stands in. */
  let [spaced, parent]: [boolean, Element | null] = [false, null];
  const toldOf = (said: string, under: string, scope: string, start = false): string => (foreign(said, spaced) ? ANY : reached(said, under, scope, start));
  /**
   * Gives each rule of the page's own sheets to the elements it is drawn for. `under`: the selector of the rule it is in;
   * `scope`: of what the `@scope` it is in starts from. `at`: what one that says no start has for it, its sheet's parent:
   * it reaches that and what is in it, and `:scope` is that as it is asked.
   */
  const place = (rules: CSSRuleList, under = "", scope = "", at: Element | null = null): void => {
    for (const r of rules) {
      inTime();
      const kind = r.constructor.name;
      const { cssRules, style, selectorText = "" } = r as CSSStyleRule;
      const own = kind === "CSSNestedDeclarations" ? under || scope : toldOf(selectorText, under, scope);
      if (kind === "CSSStyleRule" || kind === "CSSNestedDeclarations") {
        const share = elements * (1 + own.length / LONG);
        if ((tried += share) > TRIED_MOST) throw new Untold();
        if (sizes.length <= SIZES_MOST && RESIZED.test(style.cssText)) sizes.push(at ? ANY : own);
        const asks = asksOf(style.cssText);
        if (some(asks)) {
          // Only what is priced may be told by the element it is made in; a part, or an element drawn again, may not.
          if (PLACED.test(own) && (asks.parts.length || (asks.looks && PLACED.test(own.replace(MADE_IN, "")) && doc.querySelector("use")))) throw new Untold();
          if ((matched += share) > MATCHED_MOST) throw new Untold();
          const on = madeIn(own);
          if (at?.matches(on)) styled.set(at, joined(styled.get(at) ?? nothing(), asks));
          for (const el of (at ?? doc).querySelectorAll(on)) inTime(), styled.set(el, joined(styled.get(el) ?? nothing(), asks));
        }
      } else if (!/^CSS(?:Media|Supports|LayerBlock|Container|Scope|StartingStyle|MozDocument)Rule$/.test(kind)) {
        // A rule that is not known, with others in it: what they do can't be told.
        if (cssRules?.length && !/^CSS(?:Keyframes|FontFeatureValues|Page)Rule$/.test(kind)) throw new Untold();
        // A font, a page's margins: who draws a part named there can't be told. Moving frames were read before.
        if (!/^CSS(?:Keyframes|Property)Rule$/.test(kind) && /url\("#/i.test(cssInert(r.cssText, (u) => u))) throw new Untold();
        continue;
      }
      // Whether it holds or not here: counted as if it did. In a scope `&` is what that starts from, not the rule it is in.
      if (kind === "CSSScopeRule") {
        const { start } = r as CSSScopeRule;
        start ? place(cssRules, "", toldOf(start, under, scope, true), at) : place(cssRules, "", ":scope", parent);
      } else if (cssRules?.length) place(cssRules, kind === "CSSStyleRule" ? own : under, scope, at);
    }
  };
  /** Takes note of the variables that declarations give. */
  const noted = (css: string): void => {
    if (!css.includes("--")) return;
    for (const one of declared(evened(css))) {
      const colon = one.indexOf(":");
      const name = trimmed(one.slice(0, colon));
      if (!name.startsWith("--")) continue;
      const [value, given] = [givenIn(one.slice(colon + 1)), variables.get(name)];
      given ? given.push(value) : variables.set(name, [value]);
    }
  };
  let ruled = 0;
  /** Each rule of a sheet, and each in one, before any is placed: one before them may name them. */
  const every = (rules: CSSRuleList, on: (r: CSSRule) => void): void => {
    if ((ruled += rules.length) > 2 * RULES_MOST) throw new Untold();
    for (const r of rules) {
      inTime();
      on(r);
      const within = (r as CSSGroupingRule).cssRules;
      if (within) every(within, on);
    }
  };
  const frames = (r: CSSRule): void => {
    if (r.constructor.name !== "CSSKeyframesRule") return;
    for (const frame of (r as CSSKeyframesRule).cssRules) {
      const { cssText } = (frame as CSSKeyframeRule).style;
      resized ||= RESIZED.test(cssText);
      const asks = asksOf(cssText);
      if (asks.parts.length) throw new Untold();
      const { name } = r as CSSKeyframesRule;
      if (some(asks)) moving.set(name, joined(moving.get(name) ?? nothing(), asks, true));
      // Each is looked for in each rule that moves something.
      if (moving.size > FRAMES_MOST) throw new Untold();
    }
  };

  const scratch = document.createElementNS("http://www.w3.org/2000/svg", "g");
  /** Declarations as this browser reads them, and so as it draws them: no other spelling of one is left. */
  const spelt = (css: string): string => {
    scratch.style.cssText = css;
    return scratch.style.cssText;
  };
  const asked = new Map<Element, Asks>();
  /** All that is asked for an element: by its sheets, its `style`, and in SVG its attributes, which are CSS too. */
  const asksBy = (el: Element): Asks => {
    const was = asked.get(el);
    if (was) return was;
    inTime();
    let asks = styled.get(el) ?? nothing();
    for (const a of el.attributes) {
      const css = `${a.name}:${a.value}`;
      if (a.name === "style") asks = joined(asks, asksOf(spelt(a.value)));
      // One that is no CSS here is read as it stands.
      else if (el.namespaceURI !== XHTML && !OWN.test(a.name) && COSTS.test(css)) asks = joined(asks, asksOf(spelt(css) || cssInert(css, (u) => u)));
    }
    asked.set(el, asks);
    return asks;
  };
  const apart = new Map<Element, boolean>();
  /**
   * Whether an element takes nothing that is drawn from those it stands in. A marker or a pattern is painted as they say
   * and drawn elsewhere, each time it is asked for, where what they pass down to it was never counted.
   */
  const standsApart = (el: Element): boolean => {
    const up = el.parentElement;
    if (!up) return true;
    let is = apart.get(up);
    if (is === undefined) {
      const { parts, dash } = asksBy(up);
      apart.set(up, (is = !dash && parts.every((p) => p.how === "once") && standsApart(up)));
    }
    return is;
  };
  const nested = new Map<Element, number>();
  /** How many boxes it is in, one in the other, that are laid out by their parts and their parts by them. */
  const nestedIn = (el: Element): number => {
    const up = el.parentElement;
    if (!up) return 0;
    let n = nested.get(up);
    if (n === undefined) nested.set(up, (n = nestedIn(up) + (asksBy(up).boxes && asksBy(up).mutual ? 1 : 0)));
    return n;
  };
  /** What is told of an element by it and by each of those it stands in, `told` from the outermost in. */
  const inward = (told: (its: Asks, up: number) => number) => {
    const known = new Map<Element, number>();
    const of = (el: Element | null): number => {
      if (!el) return 0;
      let n = known.get(el);
      if (n === undefined) known.set(el, (n = told(asksBy(el), of(el.parentElement))));
      return n;
    };
    return of;
  };
  /** How many columns it is in, one in the other; what it may take of shadows and grounds. */
  const columnsIn = inward((its, up) => up + (its.columned ? 1 : 0));
  const lentTo = inward((its, up) => Math.max(up, its.lends));
  /** How many rows and columns a grid comes to, by the element that makes it: by what it says of it, and what each thing in it does. */
  const grids = new Map<Element, [rows: number, cols: number]>();
  const measured = (): void => {
    // The last first: all there is in an element has been told by when it is. What each says is said of the grid it is
    // put in too, and of that one's, for as long as what is in between has no grid of its own.
    for (let i = all.length - 1; i >= 0; i--) {
      const el = all[i]!;
      const { rows, cols, through } = asksBy(el);
      const [r0, c0] = grids.get(el) ?? [0, 0];
      const [r, c] = [Math.max(r0, rows), Math.max(c0, cols)];
      if (!r && !c) continue;
      grids.set(el, [Math.max(1, r), Math.max(1, c)]);
      if (!el.parentElement) continue;
      const [ur, uc] = grids.get(el.parentElement) ?? [0, 0];
      grids.set(el.parentElement, [Math.max(ur, through ? r : rows), Math.max(uc, through ? c : cols)]);
    }
    // Every row has a place for every column.
    for (const [r, c] of grids.values()) if (!(r * c <= CELLS_MOST)) throw new Untold();
  };
  const outward = new Map<Element, { down: number; across: number; dense: boolean }>();
  /** The most of any grid that what is put in `el` may be put in: its own, and on out as long as that has none. */
  const gridsOf = (el: Element | null): { down: number; across: number; dense: boolean } => {
    const way: Element[] = [];
    let up = el;
    for (; up && !outward.has(up); up = asksBy(up).through ? up.parentElement : null) way.push(up);
    let its = (up && outward.get(up)) || { down: 1, across: 1, dense: false };
    for (const at of way.reverse()) {
      const [down, across] = grids.get(at) ?? [1, 1];
      outward.set(at, (its = { down: Math.max(its.down, down), across: Math.max(its.across, across), dense: its.dense || asksBy(at).dense }));
    }
    return its;
  };
  /** How many cells of its grid an element lies over, or is tried in: as many as it says, or all there are where only the grid says how far it goes. */
  const cellsOf = (el: Element, { rows, cols, ends }: Asks): number => {
    const { down, across, dense } = gridsOf(el.parentElement);
    const [own, wide] = (ends && grids.get(el)) || [1, 1];
    const r = dense || (ends && rows) ? Math.max(rows, own, down) : rows;
    const c = dense || (ends && cols) ? Math.max(cols, wide, across) : cols;
    // Down alone, or across alone, it is in one of the other at the least.
    return Math.max(1, r) * Math.max(1, c);
  };
  /** The window an element is drawn in, by its own drawing's box. */
  const windowOf = (el: Element): number => {
    const svg = el.localName === "svg" ? el : el.closest("svg");
    const [, , w = 0, h = 0] = numbers(svg?.getAttribute("viewBox") ?? null);
    return Math.max(w, h) || Math.max(inPoints(svg?.getAttribute("width") ?? ""), inPoints(svg?.getAttribute("height") ?? "")) || SITE_W;
  };

  /** What one of a filter's steps costs: more for each point it weighs, and past a few never made. */
  const stepCost = (el: Element): number => {
    const own = numbers(el.getAttribute(el.localName === "feConvolveMatrix" ? "order" : el.localName === "feTurbulence" ? "numOctaves" : "radius"));
    if (el.localName === "feConvolveMatrix") {
      const [x = 3, y = x] = own;
      if (Math.max(...own, 0) > ORDER_MOST) throw new Untold();
      return Math.max(ROUND, WEIGHED * x * y);
    }
    if (el.localName === "feTurbulence" && Math.max(...own, 0) > OCTAVES_MOST) throw new Untold();
    if (el.localName === "feMorphology") return ROUND + SPREAD * SITE_W * (largest(own) / (el.parentElement?.getAttribute("primitiveUnits") === "objectBoundingBox" ? 1 : windowOf(el)));
    return LOOKS_ROUND.test(el.localName) ? ROUND : FLAT;
  };
  /** What a pattern's one tile costs, or how far a filter goes: `width` by `height`, in windows. */
  const spanOf = (el: Element): [w: number, h: number] => {
    const own = el.getAttribute(el.localName === "pattern" ? "patternUnits" : "filterUnits") === "userSpaceOnUse";
    const [w, h] = ["width", "height"].map((k) => {
      const v = el.getAttribute(k) ?? "";
      return largest(numbers(v)) / (v.includes("%") ? 100 : own ? windowOf(el) : 1);
    });
    return [w!, h!];
  };

  let larger: boolean | null = null;
  /** Whether anything in it may be drawn larger than it is written: by a transform, by how it is fitted, by its styles. */
  const enlarges = (): boolean =>
    (larger ??=
      resized ||
      sizes.length > SIZES_MOST ||
      /slice/i.test(root.getAttribute("preserveAspectRatio") ?? "") ||
      all.some((el) => {
        const [moved, own] = [el.getAttribute("transform") ?? "", el.localName === "style" ? el.textContent : el.getAttribute("style")];
        return /skew/i.test(moved) || scaleOf(moved) > 1 || /scale|matrix|zoom|perspective|skew|translatez|3d\(/i.test(own ?? "");
      }));
  /**
   * How much of the window a filter is made over: of a plain shape in a drawing, as much as the shape and the filter's
   * margin are of the drawing. The whole of it for anything whose size is not all in what it is written as.
   */
  const shareOf = (el: Element, filter: Element): number => {
    const [, , vw = 0, vh = 0] = numbers(root.getAttribute("viewBox"));
    if (!(vw > 0 && vh > 0) || !(LINE.test(el.localName) || SHAPE.test(el.localName)) || el.parentElement?.closest("svg,symbol,marker,pattern,mask,clipPath") !== root) return 1;
    if (filter.getAttribute("filterUnits") === "userSpaceOnUse" || [...filter.attributes].some((a) => /href$/i.test(a.name)) || enlarges()) return 1;
    if (RESIZED.test(el.getAttribute("style") ?? "") || sizes.some((s) => el.matches(s))) return 1;
    // In the drawing's own points alone: a share of something else is not told.
    const own = ["x1", "x2", "y1", "y2", "width", "height", "r", "rx", "ry"].map((k) => el.getAttribute(k) ?? "0");
    if (own.some((v) => !/^\s*[-+]?[\d.]+(?:px)?\s*$/.test(v))) return 1;
    const [bx1, bx2, by1, by2, bw, bh, r, rx, ry] = own.map((v) => Math.abs(parseFloat(v))) as [number, number, number, number, number, number, number, number, number];
    const line = LINE.test(el.localName) && el.localName !== "line" ? shapeOf(el) : { w: 0, h: 0 };
    const [w, h] = [Math.max(line.w, bw, 2 * r, bw ? 0 : 2 * rx, bx1 + bx2), Math.max(line.h, bh, 2 * r, bh ? 0 : 2 * ry, by1 + by2)];
    // Not told, it is a tenth more on each side.
    const [mw, mh] = spanOf(filter).map((k) => Math.max(1, k || 1.2)) as [number, number];
    return Math.min(1, (w * mw * h * mh) / (vw * vh));
  };

  const count = (el: Element): Cost => {
    const was = known.get(el);
    if (was) return was;
    if (open.has(el)) throw new Untold();
    inTime();
    open.add(el);
    const cost: Cost = { drawn: 1, broad: 0, far: 1, lines: 0, points: 0, length: 0, plain: 0, spared: 0 };
    const add = (c: Partial<Cost>, times = 1) => {
      cost.drawn += (c.drawn ?? 0) * times;
      cost.broad += (c.broad ?? 0) * times;
      cost.far = Math.max(cost.far, c.far ?? 0);
      cost.lines += (c.lines ?? 0) * times;
      cost.points += (c.points ?? 0) * times;
      cost.length += (c.length ?? 0) * times;
      cost.plain += (c.plain ?? 0) * times;
      cost.spared += (c.spared ?? 0) * times;
      if (!(cost.drawn <= most)) throw new Untold();
    };
    const asks = asksBy(el);
    add({ drawn: asks.price + asks.broad + (el.children.length ? asks.group : Math.ceil(asks.group / ALONE)), broad: asks.broad });
    if (asks.columned && columnsIn(el) > COLUMNS_MOST) throw new Untold();
    add({ drawn: asks.takes ? lentTo(el) : 0 });
    // It is written down in each cell it lies over.
    add({ drawn: Math.floor(cellsOf(el, asks) / CELLS) });
    // Each box in another is laid out twice for each time that one is: a browser that keeps no count of it stops at thirty.
    if (asks.boxes && asks.mutual) add({ drawn: 2 ** nestedIn(el) / 4 });
    if (LINE.test(el.localName) || SHAPE.test(el.localName)) {
      const { points, length, far } = shapeOf(el);
      // Said to be so long, it is dashed as if it were.
      const said = largest(numbers(el.getAttribute("pathLength")));
      add({ lines: 1, points: points + 1, plain: 1, length: Math.max(length, said) + 8 * asks.reach, far: far / windowOf(el) });
    } else if (el.localName === "text" && dashed) add({ length: (el.textContent?.length ?? 0) * 10 * letters() });
    if (Number.isFinite(asks.reach)) add({ far: asks.reach / windowOf(el) });
    if (/^(?:image|img)$/.test(el.localName)) add({ drawn: PICTURE });
    else if (el.parentElement?.localName === "filter") {
      const step = stepCost(el);
      add({ drawn: step, broad: step });
      // Each of what is laid one over the other is a layer.
    } else if (el.localName === "feMergeNode") add({ drawn: FLAT, broad: FLAT });
    let long = 0;
    for (const a of el.attributes) {
      long += a.value.length > LONG ? a.value.replace(/data:[^"]*/gi, "").length : a.value.length;
      if (!/^(?:xlink:)?href$/i.test(a.name)) continue;
      if (/^data:/i.test(a.value)) add({ drawn: Math.ceil(inside(a.value) / LAID) });
      else if (!LINKS.test(el.localName) && a.value.trim().startsWith("#"))
        for (const other of named(a.value.trim())) {
          // One used again is painted as where it is used says; a filter's picture or a pattern's pattern as where it stands does.
          if (!/^(?:use|textPath|mpath)$/.test(el.localName) && !standsApart(other)) throw new Untold();
          add(count(other));
        }
    }
    if (el.localName !== "style") for (const c of el.childNodes) if (c.nodeType === 3 || c.nodeType === 4) long += c.nodeValue?.length ?? 0;
    add({ drawn: Math.floor(long / LONG) });
    // A filter costs what it does where it is asked for, and nothing where it only stands.
    for (const c of el.children) add(c.localName === "filter" ? { drawn: 1 } : count(c));
    if (el.localName === "filter") add({ far: Math.max(...spanOf(el)) });
    // A tile is made whole, however little of it is seen.
    if (el.localName === "pattern") {
      const [w, h] = spanOf(el);
      add({ drawn: Math.ceil(24 * w * h * Math.max(1, scaleOf(el.getAttribute("patternTransform") ?? "")) ** 2) });
    }
    if (asks.graded) (cost.drawn += GRADED * cost.plain), (cost.plain = 0);
    // What it passes down is drawn for all there is under it, itself with them, and for the arrowheads on their lines.
    const under = { ...cost };
    if (asks.dash) add({ drawn: Math.ceil((under.length * asks.dash * stretch()) / DASHES) });
    let heads = 0;
    for (const how of ["once", "lines", "points", "each"] as const)
      for (const a of asks.parts)
        if (a.how === how)
          for (const other of named(a.address)) {
            if (!standsApart(other)) throw new Untold();
            const whole = count(other);
            const share = other.localName === "filter" && whole.broad ? Math.max(Math.min(1, SMALL / whole.broad), shareOf(el, other)) : 1;
            const its = { ...whole, drawn: whole.drawn - whole.broad * (1 - share), broad: whole.broad * share, spared: whole.spared + whole.broad * (1 - share) };
            const times = how === "once" ? 1 : how === "each" ? under.drawn + heads : under[how];
            if (how === "lines" || how === "points") heads += its.drawn * times;
            add({ drawn: its.drawn, broad: its.broad, far: its.far, spared: its.spared }, times);
          }
    cost.far *= asks.scale * scaleOf(el.getAttribute("transform") ?? "");
    // A drawing in a drawing, or a part used again, is drawn as large as it is said to be there.
    if (/^(?:svg|use)$/.test(el.localName) && el !== root) cost.far *= Math.max(1, Math.max(inPoints(el.getAttribute("width") ?? ""), inPoints(el.getAttribute("height") ?? "")) / windowOf(el.parentElement!));
    open.delete(el);
    known.set(el, cost);
    return cost;
  };

  try {
    const deep = new Map<Element, number>();
    for (const el of all) {
      const its = (deep.get(el.parentElement ?? el) ?? 0) + 1;
      if (its > DEEP_MOST) throw new Untold();
      deep.set(el, its);
      deepest = Math.max(deepest, its);
    }
    // Read by a browser as none, a box says nothing of how large what is in it is drawn.
    if (all.some((el) => el.namespaceURI !== XHTML && el.hasAttribute("viewBox") && !isBox(el.getAttribute("viewBox")!))) throw new Untold();
    const sheets = all.flatMap((el) => {
      if (el.localName !== "style" || !el.textContent?.trim()) return [];
      const sheet = new CSSStyleSheet();
      sheet.replaceSync(el.textContent);
      return [{ sheet, of: el.parentElement }];
    });
    // All of them before any is placed: what one sheet's rule names may be in another.
    for (const el of all) if (el.getAttribute("style")?.includes("--")) noted(spelt(el.getAttribute("style")!));
    for (const { sheet: { cssRules } } of sheets) every(cssRules, (r) => (r.constructor.name === "CSSPropertyRule" ? noted(`${(r as CSSPropertyRule).name}:${(r as CSSPropertyRule).initialValue}`) : noted((r as CSSStyleRule).style?.cssText ?? "")));
    for (const { sheet: { cssRules } } of sheets) every(cssRules, frames);
    for (const { sheet: { cssRules }, of } of sheets) {
      spaced = [...cssRules].some((r) => r.constructor.name === "CSSNamespaceRule" && !(r as CSSNamespaceRule).prefix);
      parent = of;
      place(cssRules);
    }
    measured();
    const { drawn, broad, far, spared } = count(root);
    // Past the window a filter costs as if it were seen, to four windows each way; a little over its edge is nothing.
    const whole = Math.ceil(drawn + broad * (far > 1.5 ? Math.min(far, 4) ** 2 - 1 : 0));
    return { drawn: Math.min(most + 1, whole), asIs: whole + spared > most || stretched > 1 };
  } catch {
    return { drawn: most + 1, asIs: true };
  }
}

/** How many elements `root` comes to with all that each `use` in it uses, each time: what it takes of memory, whatever it is. One that uses itself has no end. */
function spreadOf(root: Element): number {
  const doc = root.ownerDocument;
  const known = new Map<Element, number>();
  const open = new Set<Element>();
  const of = (el: Element): number => {
    const was = known.get(el);
    if (was !== undefined) return was;
    if (open.has(el)) return Infinity;
    open.add(el);
    let n = 1;
    if (el.localName === "use") for (const a of el.attributes) if (/^(?:xlink:)?href$/i.test(a.name)) for (const id of partNames(a.value.trim())) n += of(doc.getElementById(id) ?? doc.createElement("i"));
    for (const c of el.children) n += of(c);
    open.delete(el);
    known.set(el, n);
    return n;
  };
  try {
    return of(root);
  } catch {
    // Nested too deep to be told.
    return Infinity;
  }
}

// ------------------------------------------------------------------------------------------------ made harmless

const written = (el: Element): string => new XMLSerializer().serializeToString(el).replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f\ufffe\uffff]/g, "");

/** Letters that may stand in a name, in HTML and XML alike, and that next to no file has: one it has not is what its styles are put by with. */
const MARKS = ["\u01c2", "\u01c1", "\u01c0", "\u0298"];
/** What a browser reads as CSS as it reads the file, whatever else it is: put by always, or only where it has brackets (a drawing has thousands of sizes). */
const PUT = "style|sizes|media|content|pattern";
const SIZED = "value|x|y|width|height|r|[rcf][xy]|fr|[xy][12]|ref[XY]|marker(?:Width|Height)|textLength|startOffset|d[xy]";
const PUTS = new RegExp(`([\\t\\n\\f\\r "'/](?:(?:${PUT})(?=[\\t\\n\\f\\r ]*=)|(?:${SIZED})(?=[\\t\\n\\f\\r ]*=[\\t\\n\\f\\r ]*(?:"[^"]*[&([{]|'[^']*[&([{]|[^\\t\\n\\f\\r "'>]{0,16}[&([{]|[^\\t\\n\\f\\r "'>]{17}))))`, "gi");
const PUT_BACK = new RegExp(`^(?:${SIZED})$`, "i");
const GIVEN = new RegExp(`[\\t\\n\\r ](?:${PUT}|${SIZED})[\\t\\n\\r ]+[A-Z(]`);
/**
 * A file's words with its styles put by under a name that is none, for `makeInert` to put back once they are harmless. A
 * browser reads a sheet, an element's `style`, what a picture (`sizes`) or a sheet (`media`) is for, a page's colour (a
 * `meta`'s `content`), one to be picked (an `input`'s `value`) and a shape's size as it reads the file, for a page nobody
 * sees too: a few thousand brackets in each other, forty kilobytes of them, hold one up for seconds and end another, before
 * a thing here is asked. It tries an `input`'s words by its `pattern` then too, which may have no end.
 * Null for a file that has every such letter, or more sheets than a page has elements, or that says in its own grammar
 * what `style` is where there is none.
 */
function putBy(text: string, xml: boolean): { text: string; by: string } | null {
  const by = MARKS.find((c) => !text.includes(c));
  if (!by || text.split(/<style/i, ELEMENTS_MOST + 1).length > ELEMENTS_MOST || (xml && /<!ATTLIST/i.test(text) && GIVEN.test(text))) return null;
  const named = text.replace(PUTS, `$1${by}`);
  if (xml) return { by, text: named.replace(/(<\/?(?:[^\t\n\r <>/:="']*:)?style)(?=[\t\n\r />])/g, `$1${by}`) };
  // Of another name, what is in it would be read as markup: it is of a type no browser knows instead, and its own is put
  // by. With no quotes to it, as what looks like a sheet may be words in some other element's.
  const typed = (_: string, tag: string, own: string) => `${tag} type=${by} ${own.replace(/([\t\n\f\r "'/]type)(?=[\t\n\f\r ]*=)/gi, `$1${by}`)}`;
  return { by, text: named.replace(/(<style)(?=[\t\n\f\r />])([^>]*)/gi, typed) };
}
/** Whether its brackets go deeper in each other than any page's do: `align`, and others like it, some browsers read as CSS. */
const delves = (said: string): boolean => {
  let deep = 0;
  for (const [c] of said.matchAll(/[()[\]{}]/g)) if ((deep = CLOSED[c] ? deep + 1 : Math.max(0, deep - 1)) > NESTED_MOST) return true;
  return false;
};
/** Words as they were before `putBy`, wherever in a file they stand. */
const asWas = (said: string, by: string): string => (by && said.includes(by) ? said.replaceAll(` type=${by} `, "").replaceAll(by, "") : said);

/** Words of XML as a drawing, read with no page: null for what is none. */
function drawingRoot(text: string): Element | null {
  const root = new DOMParser().parseFromString(text, "image/svg+xml").documentElement;
  return root.localName === "svg" && root.namespaceURI === "http://www.w3.org/2000/svg" && !root.getElementsByTagName("parsererror").length ? root : null;
}

/** The most either comes to, by where it is drawn. */
const MOST: Record<Where, number> = { here: DRAWN_MOST, apart: SPREAD_MOST };

/** A drawing made harmless, and what it comes to. `short`: a picture in it was left out. */
export interface Drawing {
  svg: string;
  drawn: number;
  points: number;
  short: boolean;
  /** Never to be drawn larger than whole in its tile (`drawnCount`). */
  asIs: boolean;
}

/** A drawing's words written out again, harmless and counted for `where` it is drawn, before `until` where that is here. Null for what is no drawing, or too much of one. */
export function drawingStill(text: string, where: Where = "here", until = performance.now() + COUNTED_MOST_MS): Drawing | null {
  // Each element opens with one `<` and most close with another: past this it is too many before it is read.
  if (declares(text) || text.split("<", DRAWN_MOST * 3).length >= DRAWN_MOST * 3) return null;
  const its = where === "here" ? putBy(text, true) : { text, by: "" };
  const root = its && drawingRoot(its.text);
  if (!root || root.getElementsByTagName("*").length >= DRAWN_MOST) return null;
  const doc = root.ownerDocument;
  // A drawing in a drawing is left out of it: one in another, each time at one more remove, has no end.
  const held = new Held((id) => !!doc.getElementById(id));
  if (!makeInert(doc, held, where, its.by)) return null;
  const { drawn, asIs } = where === "apart" ? { drawn: spreadOf(root), asIs: false } : drawnCount(root, until);
  return drawn > MOST[where] ? null : { svg: written(root), drawn, points: held.points, short: held.short, asIs };
}

/**
 * A drawing that says it is `side` along its longer one, and draws what it did: its box is as it was, not what it is
 * shown in. A browser may make a filter as large as the drawing says it is, however small it is drawn.
 */
export function sizedTo(svg: string, side: number): string {
  const tag = /^<svg\b[^>]*>/.exec(svg)?.[0];
  if (!tag) return svg;
  const said = (k: string) => new RegExp(`\\s${k}="([^"]*)"`).exec(tag)?.[1] ?? "";
  const [, , bw = 0, bh = 0] = numbers(said("viewBox"));
  // A share of a page it is in none of says nothing.
  const [sw, sh] = ["width", "height"].map((k) => (said(k).includes("%") ? 0 : inPoints(said(k))));
  const [w, h] = sw && sh ? [sw, sh] : [bw, bh];
  // With neither, a browser gives it a small window of its own.
  if (!(w > 0 && h > 0)) return svg;
  const k = side / Math.max(w, h);
  const style = `${said("style").trimEnd().replace(/;$/, "")};width:${w * k}px!important;height:${h * k}px!important`;
  const own = tag.replace(/\s(?:width|height|style)="[^"]*"/g, "").replace(/\/?>$/, "").trimEnd();
  return `${own}${bw && bh ? "" : ` viewBox="0 0 ${w} ${h}"`} width="${w * k}" height="${h * k}" style="${style.replace(/^;/, "")}"${tag.endsWith("/>") ? "/" : ""}>${svg.slice(tag.length)}`;
}

/** The page's ground, which a browser paints to its window's edges from `html` or `body`. Read from styles made inert. */
function groundOf(doc: Document): string {
  let ground = "";
  for (const st of doc.querySelectorAll("style")) {
    try {
      const sheet = new CSSStyleSheet();
      sheet.replaceSync(st.textContent ?? "");
      for (const r of sheet.cssRules)
        if (r instanceof CSSStyleRule && /(^|,)\s*(html|body|:root)\s*(,|$)/i.test(r.selectorText)) {
          const own = r.style.background || r.style.backgroundColor || r.style.backgroundImage;
          if (own && own !== "none" && own !== "initial") ground = own;
        }
    } catch {
      // A style this browser does not read says nothing of the ground.
    }
  }
  return doc.body.style.background || doc.body.style.backgroundColor || ground;
}

/**
 * Takes out of a parsed page (never one on screen) all that could run, ask or send, and what is past what `held` may take;
 * and for one drawn `here`, what a little of can take for ever (`cssInert`, `spare`), its styles put back where they were
 * put `by`. False for one of more styles than are read there, which is then not to be drawn.
 */
export function makeInert(doc: Document, held: Held, where: Where = "here", by = ""): boolean {
  let styled = 0;
  const css = (raw: string): string => {
    const said = asWas(raw, by);
    if (where === "here" && (styled += said.length > LONG ? said.replace(/data:[^"'(){}]*/gi, "").length : said.length) > STYLED_MOST) return "";
    return cssInert(said, (u) => ownAddress(u, held, true), where === "here");
  };
  for (const el of doc.querySelectorAll(GONE)) el.remove();
  const walk = doc.createTreeWalker(doc.documentElement, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_COMMENT | NodeFilter.SHOW_PROCESSING_INSTRUCTION);
  const drop: ChildNode[] = [];
  for (let n: Node | null = walk.currentNode; n; n = walk.nextNode()) {
    if (!(n instanceof Element)) {
      drop.push(n as ChildNode);
      continue;
    }
    let el = n;
    // Harmless before it has its name in the page, or its type, again: from then on a browser reads it.
    if (by && n.localName === `style${by}`) {
      el = doc.createElementNS(n.namespaceURI, "style");
      for (const a of [...n.attributes]) el.setAttributeNode(n.removeAttributeNode(a));
      el.textContent = css(n.textContent ?? "");
      n.replaceWith(el);
      walk.currentNode = el;
    } else if (n.localName === "style") n.textContent = css(n.textContent ?? "");
    const html = el.namespaceURI === XHTML;
    for (const a of [...el.attributes]) {
      if (by && (a.name.endsWith(by) || a.value.includes(by))) {
        const [name, value] = [asWas(a.name, by), a.value === by ? "" : asWas(a.value, by)];
        if (name === a.name && value) a.value = value;
        else {
          el.removeAttributeNode(a);
          if (name === "style" || (name === "media" && el.localName === "style")) el.setAttribute(name, css(value));
          else if (name === "type" && value) el.setAttribute(name, value);
          else if (PUT_BACK.test(name) && !delves(value)) el.setAttribute(name, !html && /[(\\]/.test(value) ? css(value) : value);
          continue;
        }
      }
      const plain = NAME.test(a.name) || a.name === "xlink:href" || a.name === "xml:space";
      // A box of nothing is none, in every browser.
      if (!plain || ASKS.test(a.name) || (a.name === "viewBox" && !a.value.trim())) el.removeAttributeNode(a);
      else if (DRAWS.test(a.name)) {
        const part = a.value.trim().startsWith("#");
        // A link's place in the page draws nothing. A drawing uses parts of its own page alone; a picture may be written in its address.
        const kept = LINKS.test(el.localName) ? (part ? a.value : null) : part || el.localName !== "use" ? ownAddress(a.value, held) : null;
        if (kept === null) el.removeAttributeNode(a);
        else a.value = kept;
        // A `style`, and in SVG any attribute, is CSS: `fill="url(…)"`.
      } else if (a.name === "style" || (!html && (!OWN.test(a.name) || /[(\\]/.test(a.value)))) a.value = css(a.value);
      else if (where === "here" && delves(a.value)) el.removeAttributeNode(a);
    }
    if (el.localName === "img" && !el.getAttribute("src")) el.removeAttribute("alt");
    // A name XML does not take (a framework's `x:slot`): its children stand in its place.
    if (!NAME.test(el.localName)) drop.push(el);
  }
  for (const n of drop) n instanceof Element ? n.replaceWith(...n.childNodes) : n.remove();
  if (where === "here") fewer(doc, by);
  return styled <= STYLED_MOST;
}

/** Leaves of a page's words what a tile can show some of. */
function fewer(doc: Document, by: string): void {
  let left = LETTERS_MOST;
  const words = doc.createTreeWalker(doc.documentElement, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_CDATA_SECTION);
  for (let n = words.nextNode() as CharacterData | null; n; n = words.nextNode() as CharacterData | null) {
    if (n.parentElement?.localName === "style") continue;
    // A place a word may be broken at, seen only where it is: a line for every letter.
    const was = asWas(n.data, by);
    const said = was.includes("\u00ad") ? was.replaceAll("\u00ad", "") : was;
    if (said.length > left || said !== n.data) n.data = said.slice(0, left);
    left -= Math.min(left, said.length);
  }
  if (doc.querySelectorAll("q").length > QUOTED_MOST) {
    const bare = doc.createElementNS(doc.documentElement.namespaceURI, "style");
    bare.textContent = "q::before,q::after{content:none!important}";
    doc.documentElement.append(bare);
  }
}

/** A page as an SVG to be drawn as an image, `where` it says. Null for one with nothing in it until its script runs, or too much. */
export function siteStill(html: string, where: Where = "here"): { svg: string | null; title: string; blurb: string; drawn: number } {
  const until = performance.now() + COUNTED_MOST_MS;
  const its = where === "here" ? putBy(html, false) : { text: html, by: "" };
  const doc = new DOMParser().parseFromString(its?.text ?? "", "text/html");
  const said = (sel: string, attr?: string) => clip(asWas((attr ? doc.querySelector(sel)?.getAttribute(attr) : doc.querySelector(sel)?.textContent) ?? "", its?.by ?? "").slice(0, 4_000).replace(/\s+/g, " ").trim(), 220);
  const title = said("title") || said("h1");
  const blurb = said('meta[name="description" i]', `content${its?.by ?? ""}`) || said("main p, body p");
  if (!its || doc.getElementsByTagName("*").length > ELEMENTS_MOST) return { svg: null, title, blurb, drawn: 0 };
  const made = new Map<string, Drawing | null>();
  /** What the drawings written in it come to, by the address each is given. */
  const inside = new Map<string, number>();
  let drawn = 0;
  const held: Held = new Held(
    (id) => !!doc.getElementById(id),
    (text) => {
      if (!made.has(text)) made.set(text, drawingStill(text, where, until));
      const got = made.get(text);
      if (!got || got.short || drawn + got.drawn > MOST[where] || held.points + got.points > PIXELS_MOST) return null;
      drawn += got.drawn;
      held.points += got.points;
      const address = `data:image/svg+xml,${encodeURIComponent(got.svg)}`;
      inside.set(address, got.drawn);
      return address;
    },
  );
  if (!makeInert(doc, held, where, its.by)) return { svg: null, title, blurb, drawn: 0 };
  // A page of frames alone has no body once they are gone.
  if (!doc.body) return { svg: null, title, blurb, drawn: 0 };
  if ((doc.body.textContent ?? "").trim().length <= 12 && !doc.body.querySelector("svg,img[src]")) return { svg: null, title, blurb, drawn: 0 };
  const still = doc.createElement("style");
  // Seen as it comes to rest: an entrance at its end, never at its first, unseen frame.
  still.textContent = "*,*::before,*::after{animation-delay:0s!important;animation-duration:0s!important;transition:none!important}html{overflow:hidden}";
  (doc.head ?? doc.documentElement).append(still);
  // Read back as a browser writes it, and made inert again: it leaves the page's own styles for one of this picture's.
  const ground = cssInert(groundOf(doc), (u) => ownAddress(u, held, true), where === "here");
  const under = doc.createElement("div");
  under.setAttribute("style", `min-height:100%;background:${ground || "transparent"}`);
  under.append(doc.documentElement);
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${SITE_W}" height="${SITE_H}" viewBox="0 0 ${SITE_W} ${SITE_H}"><foreignObject width="${SITE_W}" height="${SITE_H}"><div xmlns="http://www.w3.org/1999/xhtml" style="width:${SITE_W}px;height:${SITE_H}px;overflow:hidden;color-scheme:light;background:#fff">${written(under)}</div></foreignObject></svg>`;
  // Counted as it stands in the picture, where a page's selectors can reach what they did not in the page.
  const root = drawingRoot(svg);
  const all = !root ? Infinity : drawn + (where === "apart" ? spreadOf(root) : drawnCount(root, until, (u) => inside.get(u) ?? 0).drawn);
  return { svg: all <= MOST[where] ? svg : null, title, blurb, drawn: all };
}
