// What the built-in integrations are called and what each is for, in the app's language. A manifest says both in English
// alone (`summary`, `display_name`), and it is the hub's, so the Chinese is the app's own, by catalog id (`said/`), a file
// of its own for each language: fetched as the catalog is first read in that language, never by an app in English
// (`chunks.ts`). Until it is in, and for an integration a newer hub has that this app does not know, the manifest's stand.

import { createSignal } from "solid-js";
import { fetching } from "../../i18n/catalogs";
import { localeNow } from "../../i18n/current";
import type { LazyLocale, SupportedLocale } from "../../i18n/types";

/** Each by its catalog id: its line, then its name where that is a description and no brand's ("Email"). */
export type Said = Readonly<Record<string, readonly [line: string, name?: string]>>;

const FETCH: Readonly<Record<LazyLocale, () => Promise<{ said: Said }>>> = {
  "zh-CN": () => import("./said/zh-CN"),
  "zh-TW": () => import("./said/zh-TW"),
};
const [held, setHeld] = createSignal<Readonly<Partial<Record<SupportedLocale, Said>>>>({}, { ownedWrite: true });
const coming = new Map<LazyLocale, Promise<void>>();

/** Brings a language's in, once; one that did not come is asked for again as it is next read. Never rejects. */
export function loadIntegrationsSaid(locale: SupportedLocale): Promise<void> {
  if (locale === "en" || held()[locale]) return Promise.resolve();
  let on = coming.get(locale);
  if (!on) {
    on = fetching(FETCH[locale]())
      .then((m) => void setHeld((was) => ({ ...was, [locale]: m.said })))
      .catch((e: unknown) => console.warn("The integrations' names did not load", e))
      .finally(() => coming.delete(locale));
    coming.set(locale, on);
  }
  return on;
}

/** What one is called and what it is for in the language the app speaks now; undefined in English, and until they are in. */
export function integrationSaid(id: string): Said[string] | undefined {
  const locale = localeNow();
  if (locale === "en") return undefined;
  const words = held()[locale];
  if (!words) void loadIntegrationsSaid(locale);
  return words && Object.hasOwn(words, id) ? words[id] : undefined;
}

// Asked for as this file is read, which comes with Settings ahead of its first opening: its first draw is in one language.
void loadIntegrationsSaid(localeNow());
