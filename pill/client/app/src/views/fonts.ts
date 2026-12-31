// The app's own faces for a View's frame (Sidebar Pages S4): Instrument Sans and JetBrains Mono as `@font-face` rules
// with data: sources. The frame's policy loads fonts from data: alone (`font-src data:`), and the kit names both faces,
// so without these a View falls back to whatever the system has. Read once per session from the app's own files.

const VIEW_SIGNS_RANGE = "U+2190,U+2192,U+2194,U+2197,U+22EE-22EF,U+25B4,U+25B8,U+25BE,U+25C2";

export const FACES: ReadonlyArray<{ family: string; file: string; weight: string; unicodeRange?: string }> = [
  { family: "Instrument Sans", file: "/fonts/InstrumentSans-latin.woff2", weight: "400 700" },
  // The signs that one has not drawn (² ³ ½ ₹ …), in the range design/fonts.css gives them.
  {
    family: "Instrument Sans",
    file: "/fonts/InstrumentSans-companion.woff2",
    weight: "400 700",
    unicodeRange: "U+B1-B3,U+B5,U+B9,U+BC-BE,U+E3F,U+2032-2033,U+2070,U+2074-2079,U+207B,U+20A6,U+20A9-20AB,U+20B1,U+20B4,U+20B9-20BA,U+20BD,U+2153-2154,U+215B-215E,U+2248,U+2260,U+2264-2265",
  },
  { family: "JetBrains Mono", file: "/fonts/JetBrainsMono-latin.woff2", weight: "100 800" },
  // The signs a View types where an icon would stand (`Decide ▾`, `⋯`, `W12 → W14`): Pill's own chevron and dots, and
  // each typeface's own arrows (tools/fonts/instrument-view-signs.py). In no other face here, so without these they are
  // the machine's, or an empty box. The app takes the arrows alone from them (design/fonts.css) and draws icons for the
  // rest. In code each is one character wide.
  { family: "Instrument Sans", file: "/fonts/InstrumentSans-view-signs.woff2", weight: "400 700", unicodeRange: VIEW_SIGNS_RANGE },
  { family: "JetBrains Mono", file: "/fonts/JetBrainsMono-view-signs.woff2", weight: "100 800", unicodeRange: VIEW_SIGNS_RANGE },
];

/** Bytes as base64, in slices (a whole font through one `String.fromCharCode` call overflows the stack). */
export function base64Of(bytes: Uint8Array): string {
  let bin = "";
  for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(bin);
}

/** One face's rule, for the letters of `unicodeRange` alone when it has one; nothing for a face that did not load. */
export function faceRule(family: string, weight: string, b64: string, unicodeRange = ""): string {
  const range = unicodeRange && `;unicode-range:${unicodeRange}`;
  return b64 ? `@font-face{font-family:"${family}";src:url(data:font/woff2;base64,${b64}) format("woff2");font-weight:${weight};font-style:normal;font-display:block${range}}` : "";
}

/** One face, read from the app's own files; null where it did not load. */
async function read(f: (typeof FACES)[number]): Promise<string | null> {
  try {
    const r = await fetch(f.file);
    if (!r.ok) return null;
    return faceRule(f.family, f.weight, base64Of(new Uint8Array(await r.arrayBuffer())), f.unicodeRange);
  } catch {
    return null;
  }
}

let pending: Promise<string> | null = null;

/** The frame's font rules: the faces that loaded (a face that did not is left out, and asked for again next time). */
export function frameFonts(): Promise<string> {
  if (pending) return pending;
  if (typeof fetch !== "function" || typeof btoa !== "function") return Promise.resolve("");
  const run = Promise.all(FACES.map(read)).then((rules) => {
    if (rules.some((r) => r === null)) pending = null;
    return rules.filter((r): r is string => !!r).join("");
  });
  pending = run;
  return run;
}

let sans: Promise<string> | null = null;

/** Instrument Sans alone, for a page dressed by Pill's card kit (`cards2/kit`): nothing where it did not load, or not within `most` ms, so the page never waits on it. */
export function sansFont(most = 1500): Promise<string> {
  if (typeof fetch !== "function" || typeof btoa !== "function") return Promise.resolve("");
  sans ??= read(FACES[0]!).then((rule) => {
    if (rule === null) sans = null;
    return rule ?? "";
  });
  let late: ReturnType<typeof setTimeout> | undefined;
  return Promise.race([sans, new Promise<string>((done) => (late = setTimeout(() => done(""), most)))]).finally(() => clearTimeout(late));
}

/** How the hub starts every card's page (`cards::app::with_bridge`): its doctype, then its policy, whole. */
export const POLICY_FIRST = /^<!doctype html><meta http-equiv="Content-Security-Policy" content="[^"<>]*">/;

/** `page` with `rules` in a sheet of their own right after its policy, never before it; as it came where it does not start with one, or there are none. */
export function afterPolicy(page: string, rules: string): string {
  const first = rules && POLICY_FIRST.exec(page)?.[0];
  return first ? `${first}<style>${rules}</style>${page.slice(first.length)}` : page;
}
