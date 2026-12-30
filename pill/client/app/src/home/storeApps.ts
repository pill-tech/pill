// Pill in the phones' own stores, and which of them a phone's browser at https://app.pill.link is offered before it
// pairs or signs in (`AppOffer`, SignIn.tsx). The page and its device are passed in, so it is tested with no page, and
// only the sign-in page's chunk imports it.

import { APP_ORIGIN } from "./relayLink";

/** Pill's own page in a phone's store. */
export interface StoreApp {
  /** The phone, and its store, by their own names: never translated. */
  device: string;
  store: string;
  href: string;
  /** Whether the listing is up. */
  live: boolean;
  /** The time zones of the places the store has no Pill in: there its page is an error, so nothing is offered. */
  offIn: readonly string[];
}

/**
 * France, and Monaco and its overseas departments, each with a time zone of its own. Apple has no store for any of
 * those (none is in App Store Connect's list of them), so an iPhone there is taken to be on France's. All of them go
 * once Pill is on sale in France.
 */
const FRANCE = ["Europe/Paris", "Europe/Monaco", "America/Martinique", "America/Guadeloupe", "America/Cayenne", "Indian/Reunion", "Indian/Mayotte"];
/** Mainland China: Pill is not in its App Store, and it has no Google Play. */
const CHINA = ["Asia/Shanghai", "Asia/Urumqi"];

export const STORE_APPS: { readonly ios: StoreApp; readonly android: StoreApp } = {
  ios: { device: "iPhone", store: "App Store", href: "https://apps.apple.com/app/id6851017535", live: true, offIn: [...FRANCE, ...CHINA] },
  android: { device: "Android", store: "Google Play", href: "https://play.google.com/store/apps/details?id=dev.pill.app", live: true, offIn: CHINA },
};

/** The page and the device it is on, as the browser says them. */
export interface OfferAt {
  /** The shell (`getPlatform().kind`). */
  kind: string;
  origin: string;
  ua: string;
  /** Opened from the Home Screen: Pill is there already. */
  standalone: boolean;
  timeZone: string;
}

/**
 * The app a page offers: on a phone alone, in a browser's tab, at pill.dev's own address (a hub's own page never
 * matches), and where the phone's store has it. An iPad says it is a Mac or an iPad, and an Android tablet leaves
 * `Mobile` out, so neither is taken for a phone. The shell and the address are looked at first, and the time zone last:
 * the page reads the device for each only as it is asked (`offeredApp`), so a hub's own page and the apps never do.
 */
export function storeAppFor(at: OfferAt): StoreApp | null {
  if (at.kind !== "web" || at.origin !== APP_ORIGIN || at.standalone) return null;
  const app = /iPhone/.test(at.ua) ? STORE_APPS.ios : /Android/.test(at.ua) && /Mobile/.test(at.ua) ? STORE_APPS.android : null;
  return app?.live && !app.offIn.includes(at.timeZone) ? app : null;
}

/** Where a browser keeps that its person went on without the app. */
export const OFFER_DECLINED_KEY = "pill.app-offer";
const DECLINED = "browser";

/** Whether this browser went on without the app before. One that keeps nothing says no. */
export function isOfferDeclined(): boolean {
  try {
    return localStorage.getItem(OFFER_DECLINED_KEY) === DECLINED;
  } catch {
    return false;
  }
}

/** Keeps that this browser goes on without the app. Where nothing can be kept, that holds until the page loads again. */
export function declineOffer(): void {
  try {
    localStorage.setItem(OFFER_DECLINED_KEY, DECLINED);
  } catch {
    // Storage off or full: the page still goes on.
  }
}
