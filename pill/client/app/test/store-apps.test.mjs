// Which phone's browser is offered Pill's own app before it pairs or signs in (`home/storeApps.ts`), and what is kept of
// one that went on without it. The screen itself is `app-offer-browser.test.mjs`'s.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const { APPLE_CAMPAIGN_PROVIDER_TOKEN, OFFER_DECLINED_KEY, STORE_APPS, appleCampaignUrl, declineOffer, isOfferDeclined, storeAppFor } = await load("home/storeApps");

const IPHONE = "Mozilla/5.0 (iPhone; CPU iPhone OS 27_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.1 Mobile/15E148 Safari/604.1";
const ANDROID = "Mozilla/5.0 (Linux; Android 17; Pixel 11) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Mobile Safari/537.36";
const ANDROID_FIREFOX = "Mozilla/5.0 (Android 17; Mobile; rv:155.0) Gecko/155.0 Firefox/155.0";
const UA = {
  "an iPad": "Mozilla/5.0 (iPad; CPU OS 27_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.1 Mobile/15E148 Safari/604.1",
  // An iPad's own default, and an iPhone asking for the desktop site.
  "a Mac, or an iPad that says it is one": "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.1 Safari/605.1.15",
  Windows: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36",
  "an Android tablet": "Mozilla/5.0 (Linux; Android 17; Pixel Tablet) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36",
  "an Android tablet, in Firefox": "Mozilla/5.0 (Android 17; Tablet; rv:155.0) Gecko/155.0 Firefox/155.0",
};
const AT = { kind: "web", origin: "https://app.pill.link", ua: IPHONE, standalone: false, timeZone: "Asia/Dubai" };

test("an iPhone's browser at app.pill.link is offered the App Store's Pill", () => {
  const app = storeAppFor(AT);
  assert.equal(app, STORE_APPS.ios);
  assert.deepEqual([app.device, app.store, app.href], ["iPhone", "App Store", "https://apps.apple.com/app/apple-store/id6851017535?pt=130057360&ct=app_pill_link_offer&mt=8"]);
  // Another browser on an iPhone is on an iPhone.
  assert.equal(storeAppFor({ ...AT, ua: IPHONE.replace("Version/27.1", "CriOS/159.0.0.0") }), STORE_APPS.ios);
});

test("an Android phone's is offered Google Play's", () => {
  const app = storeAppFor({ ...AT, ua: ANDROID });
  assert.equal(app, STORE_APPS.android);
  assert.deepEqual([app.device, app.store, app.href], ["Android", "Google Play", "https://play.google.com/store/apps/details?id=dev.pill.app&referrer=utm_source%3Dapp_pill_link%26utm_medium%3Dweb_offer%26utm_campaign%3Dapp_pill_link_offer"]);
  assert.equal(storeAppFor({ ...AT, ua: ANDROID_FIREFOX }), STORE_APPS.android);
});

test("no other device is offered either, a tablet among them", () => {
  for (const [what, ua] of Object.entries(UA)) assert.equal(storeAppFor({ ...AT, ua }), null, what);
});

test("nor Pill where it is installed already, nor any other address", () => {
  for (const ua of [IPHONE, ANDROID]) assert.equal(storeAppFor({ ...AT, ua, standalone: true }), null, "opened from the Home Screen");
  for (const kind of ["ios", "android", "desktop"]) assert.equal(storeAppFor({ ...AT, kind }), null, kind);
  for (const origin of ["https://pill.link", "https://secrets.pill.link", "http://app.pill.link", "https://app.pill.link:8443", "https://app.pill.link.example.com", "https://hub.tail", "http://192.168.1.20:7420", "http://127.0.0.1:7420", "capacitor://localhost", "null"])
    assert.equal(storeAppFor({ ...AT, origin }), null, origin);
});

test("a hub's own page and the apps are never asked about the device", () => {
  const read = [];
  const at = (over) => storeAppFor({ ...AT, ...over, get standalone() { return read.push("standalone"), false; }, get timeZone() { return read.push("timeZone"), "Asia/Dubai"; } });
  assert.equal(at({ kind: "ios" }), null);
  assert.equal(at({ origin: "https://hub.tail" }), null);
  assert.deepEqual(read, []);
  // Nor is a computer's time zone, there being no store to look for.
  assert.equal(at({ ua: UA.Windows }), null);
  assert.deepEqual(read, ["standalone"]);
  assert.equal(at({}), STORE_APPS.ios);
  assert.deepEqual(read, ["standalone", "standalone", "timeZone"]);
});

test("nor where the store has no Pill", () => {
  // Monaco and France's overseas departments have no App Store of their own: an iPhone there is taken to be on France's.
  assert.deepEqual(STORE_APPS.ios.offIn, ["Europe/Paris", "Europe/Monaco", "America/Martinique", "America/Guadeloupe", "America/Cayenne", "Indian/Reunion", "Indian/Mayotte", "Asia/Shanghai", "Asia/Urumqi"]);
  // Google Play has Pill in France, and is not in mainland China at all.
  assert.deepEqual(STORE_APPS.android.offIn, ["Asia/Shanghai", "Asia/Urumqi"]);
  const elsewhere = ["Asia/Hong_Kong", "Asia/Taipei", "Europe/London", "Asia/Dubai", "UTC", ""];
  for (const [ua, app, sold] of [[IPHONE, STORE_APPS.ios, elsewhere], [ANDROID, STORE_APPS.android, ["Europe/Paris", ...elsewhere]]]) {
    // Each as an engine says it of a device set there: one it folds into another zone would never match.
    for (const timeZone of app.offIn) assert.equal(new Intl.DateTimeFormat("en", { timeZone }).resolvedOptions().timeZone, timeZone);
    for (const timeZone of app.offIn) assert.equal(storeAppFor({ ...AT, ua, timeZone }), null, `${app.store}: ${timeZone}`);
    for (const timeZone of sold) assert.equal(storeAppFor({ ...AT, ua, timeZone }), app, `${app.store}: ${timeZone || "none said"}`);
  }
});

test("a listing that is not up is not offered", () => {
  for (const [ua, app] of [[IPHONE, STORE_APPS.ios], [ANDROID, STORE_APPS.android]]) {
    const { live } = app;
    try {
      app.live = false;
      assert.equal(storeAppFor({ ...AT, ua }), null, app.store);
    } finally {
      app.live = live;
    }
  }
});

test("a store's address says which offer sent the person, the same for everyone, and nothing of who they are", () => {
  const ios = new URL(STORE_APPS.ios.href);
  assert.equal(ios.pathname, "/app/apple-store/id6851017535");
  assert.deepEqual([...ios.searchParams], [["pt", "130057360"], ["ct", "app_pill_link_offer"], ["mt", "8"]]);
  const android = new URL(STORE_APPS.android.href);
  assert.deepEqual([...android.searchParams.keys()], ["id", "referrer"]);
  assert.equal(android.searchParams.get("id"), "dev.pill.app");
  // One value to the store, whole: its own `&` and `=` do not end it.
  assert.deepEqual([...new URLSearchParams(android.searchParams.get("referrer"))], [["utm_source", "app_pill_link"], ["utm_medium", "web_offer"], ["utm_campaign", "app_pill_link_offer"]]);
});

test("an App Store address becomes Apple's campaign link, and with no provider token is left as it is", () => {
  const listing = "https://apps.apple.com/app/id6851017535";
  assert.equal(APPLE_CAMPAIGN_PROVIDER_TOKEN, "130057360");
  assert.equal(appleCampaignUrl(listing, "pill_dev_hero"), "https://apps.apple.com/app/apple-store/id6851017535?pt=130057360&ct=pill_dev_hero&mt=8");
  assert.equal(appleCampaignUrl(listing, "pill_dev_hero", "42"), "https://apps.apple.com/app/apple-store/id6851017535?pt=42&ct=pill_dev_hero&mt=8");
  for (const none of [null, ""]) assert.equal(appleCampaignUrl(listing, "pill_dev_hero", none), listing);
  // A name that is not a plain one stays one value.
  const odd = new URL(appleCampaignUrl(listing, "a&pt=1#b c", "4 2"));
  assert.deepEqual([...odd.searchParams, odd.hash], [["pt", "4 2"], ["ct", "a&pt=1#b c"], ["mt", "8"], ""]);
  // Told twice, it is told once.
  assert.equal(appleCampaignUrl(appleCampaignUrl(listing, "one"), "two"), "https://apps.apple.com/app/apple-store/id6851017535?pt=130057360&ct=two&mt=8");
});

test("going on without it is kept, and a browser that keeps nothing is no error", () => {
  const was = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
  const stand = (value) => Object.defineProperty(globalThis, "localStorage", { configurable: true, ...value });
  try {
    const kept = new Map();
    stand({ value: { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, v) } });
    assert.equal(isOfferDeclined(), false);
    declineOffer();
    assert.deepEqual([...kept], [[OFFER_DECLINED_KEY, "browser"]]);
    assert.equal(isOfferDeclined(), true);
    stand({ get: () => { throw new Error("SecurityError"); } });
    assert.equal(isOfferDeclined(), false);
    declineOffer();
  } finally {
    if (was) Object.defineProperty(globalThis, "localStorage", was);
    else delete globalThis.localStorage;
  }
});
