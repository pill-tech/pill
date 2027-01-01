// What the markdown renderer made of finished words, kept a while: a long thread draws only the turns near the screen,
// so a turn scrolled past and back to is drawn anew each time, and reading its markdown and colouring its code again is
// most of what that costs. The renderer's formatter (`@pierre/words` `createHtmlRenderer`) is stood in for by one that
// gives the HTML it made before for the same words read the same way. Everything after it is as ever: the renderer puts
// that HTML on the page through its own patching, and the app marks what is drawn (`Words.tsx` `paint`). Only what the
// formatter gave is kept, its links and pictures already judged (`urlTransform`, `imgHook`): never the page's own HTML,
// with the chips, buttons and pictures put in it since. Words still arriving are never read from here.

import type { HtmlOptions, createHtmlRenderer } from "@pierre/words/html";

export type Formatter = ReturnType<typeof createHtmlRenderer>;
type Formatted = ReturnType<Formatter["render"]>;

/** At most this many texts kept, of at most this many characters in all (their words and their HTML); none longer than `EACH_MOST`. */
export const KEEP_MOST = 256;
export const KEEP_CHARS = 2 << 20;
export const EACH_MOST = KEEP_CHARS >> 2;

interface Kept {
  stable: string;
  pending: string;
}
const sizeOf = (key: string, k: Kept) => key.length + k.stable.length + k.pending.length;

const kept = new Map<string, Kept>();
let chars = 0;

function drop(key: string): void {
  const k = kept.get(key);
  if (!k) return;
  kept.delete(key);
  chars -= sizeOf(key, k);
}

/** The HTML kept under `key`, now the last to be let go of. */
function find(key: string): Kept | undefined {
  const k = kept.get(key);
  if (!k) return undefined;
  kept.delete(key);
  kept.set(key, k);
  return k;
}

function keep(key: string, k: Kept): void {
  drop(key);
  const size = sizeOf(key, k);
  if (size > EACH_MOST) return;
  kept.set(key, k);
  chars += size;
  // The one shown longest ago first.
  while (kept.size > KEEP_MOST || chars > KEEP_CHARS) drop(kept.keys().next().value!);
}

/** How much is kept now, and nothing kept any more: for the tests. */
export const wordsCacheState = () => ({ texts: kept.size, chars });
export function resetWordsCache(): void {
  kept.clear();
  chars = 0;
}

/** Each highlighter there was, by number: told by the very object, so whatever it was made of, its words are its own. */
const made = new WeakMap<object, number>();
let named = 0;
function madeBy({ plugins }: HtmlOptions): string {
  if (!plugins) return "";
  let n = made.get(plugins);
  if (n === undefined) made.set(plugins, (n = ++named));
  return `h${n}`;
}

/**
 * A formatter that gives what was made before of finished words, and makes one of the renderer's own (`make`) only once
 * there is something to make. `kind`: how the words are read, apart from the options that are data: which links and
 * pictures its hooks let through. Two that let through different things never share it.
 */
export function keptFormatter(kind: () => string, options: HtmlOptions, make: (options: HtmlOptions) => Formatter): Formatter {
  let own: Formatter | null = null;
  // Given from what was kept, before `own` was made: its revisions go on from there, as the renderer draws only a new one.
  let given = 0;
  let last: { source: string; out: Formatted } | null = null;
  // And by which highlighter (`madeBy`), if any: words drawn before it is here are drawn again once it is, and another
  // palette chosen makes another one, whose colours are in the HTML.
  // And through which hooks: a cell's words stand in an isolate of their own only while the page reads right to left.
  const keyOf = (source: string) => `${kind()}\u0000${options.idPrefix ?? ""}\u0000${madeBy(options)}\u0000${Object.keys(options.components ?? {}).join()}\u0000${source}`;
  return {
    configure(next, reset = true) {
      options = next;
      if (reset) last = null;
      own?.configure(next, reset);
    },
    render(source, incomplete, active = false) {
      const done = !incomplete && !active;
      if (!own && done) {
        if (last?.source === source) return last.out;
        const k = find(keyOf(source));
        if (k) {
          const out: Formatted = { html: k.stable + k.pending, stable: k.stable, addition: "", pending: k.pending, code: undefined, reset: true, revision: ++given };
          last = { source, out };
          return out;
        }
      }
      own ??= make(options);
      const out = own.render(source, incomplete, active);
      if (done) keep(keyOf(source), { stable: out.stable, pending: out.pending });
      if (!given) return out;
      return {
        get html() {
          return out.html;
        },
        stable: out.stable,
        addition: out.addition,
        get pending() {
          return out.pending;
        },
        code: out.code,
        reset: out.reset,
        revision: out.revision + given,
      };
    },
    dispose() {
      own?.dispose();
    },
  };
}
