// Settings → Integrations, Your Browser's browser choice (wiki `architecture/integrations/your-browser-and-dia-unification`
// 3.2): which browsers the sheet offers first, which wait under "Other browsers", which one it starts on, and whether
// the browser that answered a pairing is the one chosen (Ruling 38). Pure, so it is read in a test with no page.
//
// Every Chromium browser pairs the BrowserSkill extension (`your-browser`, `stores[]`); Dia, on a Mac, is its own
// integration underneath (`dia`, a local permission), offered here as one more browser.

import type { RawStore } from "./types";

/** One browser the choice offers: a store's (`chrome`, `brave`, `opera_gx`), or Dia's. */
export interface BrowserOption {
  id: string;
  name: string;
}

/** Dia's option: offered on a Mac alone, set up by its own integration. */
export const DIA: BrowserOption = { id: "dia", name: "Dia" };

/** What the choice shows where the machine has said nothing (offline, a node from before, none found): Chrome, Edge, Dia. */
const FALLBACK = ["chrome", "edge", "dia"];

/**
 * The Chromium browsers whose BrowserSkill comes from the Chrome Web Store and that a helper may name as Chrome or
 * Chromium all the same (Ruling 38's exception): an answer of "Chrome" for one of them is the browser chosen.
 */
export const CHROME_STORE_FORKS: ReadonlySet<string> = new Set(["brave", "arc", "vivaldi", "opera", "opera_gx", "chromium", "helium", "comet", "chrome_beta", "chrome_canary"]);

/** Every option in its one order: the stores', with Dia (where it is offered) third, after Chrome and Edge. */
export function browserOptions(stores: readonly Pick<RawStore, "browser" | "name">[], dia: boolean): BrowserOption[] {
  const all = stores.map((s) => ({ id: s.browser, name: s.name }));
  if (dia) all.splice(all.findIndex((o) => o.id === "edge") + 1 || all.length, 0, DIA);
  return all;
}

/**
 * The options drawn first and the rest, under "Other browsers": the browsers the machine has, in the options' order;
 * where it has said none, Chrome, Edge (and Dia, on a Mac), or the first two for a manifest without them. Never by
 * which one is chosen: a chip keeps its place when it is pressed.
 */
export function browserChoices(options: readonly BrowserOption[], detected: readonly string[]): { primary: BrowserOption[]; others: BrowserOption[] } {
  const has = new Set(detected);
  let primary = options.filter((o) => has.has(o.id));
  if (!primary.length) primary = options.filter((o) => FALLBACK.includes(o.id));
  if (!primary.length) primary = options.slice(0, 2);
  return { primary, others: options.filter((o) => !primary.includes(o)) };
}

/** The chips drawn: all of them once opened; closed, the first ones, then the chosen one where it is among the rest. */
export function shownBrowsers(options: readonly BrowserOption[], detected: readonly string[], chosen: string, more: boolean): BrowserOption[] {
  const { primary, others } = browserChoices(options, detected);
  return [...primary, ...(more ? others : others.filter((o) => o.id === chosen))];
}

/**
 * The browser the choice starts on: the one asked for (Dia's own setup, a profile paired again), else the first the
 * machine has that is not connected there yet, else the first it has, else the first option (Chrome). Dia is started
 * on only where it is asked for or is all the machine has: its setup is another sheet's body, never swapped in under
 * the member as the machine answers.
 */
export function firstPick(o: { options: readonly BrowserOption[]; detected: readonly string[]; connected?: readonly string[]; asked?: string }): string {
  const known = (id: string | undefined) => !!id && o.options.some((x) => x.id === id);
  if (known(o.asked)) return o.asked!;
  const on = o.options.filter((x) => o.detected.includes(x.id));
  const chromium = on.filter((x) => x.id !== DIA.id);
  const taken = new Set(o.connected ?? []);
  const fresh = chromium.find((x) => !taken.has(x.id)) ?? on.find((x) => x.id === DIA.id && !taken.has(DIA.id));
  return (fresh ?? chromium[0] ?? o.options.find((x) => x.id !== DIA.id) ?? o.options[0])?.id ?? "";
}

/**
 * The store a browser's name or app names, where one does: its id or name exactly ("Opera GX", "brave"), else the
 * longest a name holds ("Google Chrome Beta" is Chrome Beta, not Chrome; "Brave Browser" is Brave).
 */
export function storeNamed<S extends Pick<RawStore, "browser" | "name">>(stores: readonly S[], name: string | undefined): S | undefined {
  const n = (name ?? "").toLowerCase().trim();
  if (!n) return undefined;
  const words = (s: S) => [s.browser.toLowerCase(), s.browser.toLowerCase().replaceAll("_", " "), s.name.toLowerCase()];
  const exact = stores.find((s) => words(s).includes(n));
  if (exact) return exact;
  let best: S | undefined;
  let size = 0;
  for (const s of stores) {
    for (const w of words(s)) {
      if (w.length > size && n.includes(w)) {
        best = s;
        size = w.length;
      }
    }
  }
  return best;
}

/** Whether a helper's answer names Chrome or Chromium in general ("chrome", "Google Chrome", "Chromium"). */
export const genericChromium = (name: string | undefined): boolean => /^(google\s+)?chrom(e|ium)$/i.test((name ?? "").trim());

/**
 * Whether an answer may be of another browser than the one chosen, by its name alone: the real helper names Chrome,
 * Brave, Vivaldi, Chromium and Chrome Beta all "chrome", and the machine has more than one Chrome Web Store browser.
 */
export const unsureWhich = (answered: string | undefined, detected: readonly string[]): boolean =>
  genericChromium(answered) && detected.filter((d) => d === "chrome" || CHROME_STORE_FORKS.has(d)).length > 1;

/**
 * Ruling 38, with its exception: the browser that answered is another than the one chosen. A Chrome Web Store fork
 * (Brave, Arc, Vivaldi, Opera, Chromium, Helium, Comet, Chrome Beta and Canary) that a helper names as Chrome or
 * Chromium is the one chosen; any other browser is another (Edge for Brave, Chrome for Edge, Brave for Arc).
 */
export function answeredOther(chosen: string, answered: { id?: string; name?: string }): boolean {
  if (!answered.id || answered.id === chosen) return false;
  if (CHROME_STORE_FORKS.has(chosen) && (answered.id === "chrome" || answered.id === "chromium" || genericChromium(answered.name))) return false;
  return true;
}
