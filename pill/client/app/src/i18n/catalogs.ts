// The Chinese catalogs, each one chunk fetched when it is first wanted: a page that speaks English asks for none.

import type { Catalog, LazyLocale, SupportedLocale } from "./types";

type Words = Readonly<Record<string, Catalog>>;

const FETCH: Readonly<Record<LazyLocale, () => Promise<{ words: Words }>>> = {
  "zh-CN": () => import("./catalogs/zh-CN/index"),
  "zh-TW": () => import("./catalogs/zh-TW/index"),
};
export const LAZY_LOCALES = Object.keys(FETCH) as readonly LazyLocale[];

const held = new Map<SupportedLocale, Words>();
const coming = new Map<SupportedLocale, Promise<void>>();
/** How many files in Chinese are on their way: these, and the integrations' names (`integrationSaid.ts`). */
let onTheWay = 0;

/** A file in Chinese as it is fetched, counted until it is in or has failed (`catalogFailed`). */
export function fetching<T>(file: Promise<T>): Promise<T> {
  onTheWay++;
  return file.finally(() => void onTheWay--);
}

/** Whether a language's words are here. English always is: it comes with the screens that say it. */
export const catalogIn = (locale: SupportedLocale): boolean => locale === "en" || held.has(locale);
export const wordsOf = (locale: SupportedLocale, namespace: string): Catalog | undefined => held.get(locale)?.[namespace];

/** Brings a language's words in, once. One that did not come may be asked for again. */
export function loadCatalog(locale: SupportedLocale): Promise<void> {
  if (locale === "en" || held.has(locale)) return Promise.resolve();
  let on = coming.get(locale);
  if (!on) {
    on = fetching(FETCH[locale]())
      .then((m) => void held.set(locale, m.words))
      .finally(() => coming.delete(locale));
    coming.set(locale, on);
  }
  return on;
}

/**
 * Whether `error` is a chunk in Chinese that would not load: a catalog's, or the integrations' names. It is no reason to
 * load the page again, as another chunk's is (`main.tsx`): one asked for ahead by a pointer passing over the row would
 * take the page away, one that was chosen says so and changes nothing, and names that do not come stay in English. WebKit
 * names no file, so there it is one while any is on its way.
 */
export function catalogFailed(error: unknown): boolean {
  const said = String((error as { message?: unknown } | null)?.message ?? error);
  return /\.js\b/.test(said) ? /\/i18n-zh-(?:CN|TW)-[\w-]*\.js/.test(said) : onTheWay > 0;
}
