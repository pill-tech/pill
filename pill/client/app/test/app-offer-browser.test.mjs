// Pill's own app offered to a phone's browser at https://app.pill.link before it pairs or signs in (`AppOffer`,
// home/SignIn.tsx; main.tsx), in the built app at that address (`app-origin.mjs`). A pairing link is good once: no line is
// opened with it until "Continue in browser", and then it is that link's own token that pairs, read by a hub made up here.
// Who is offered it is `store-apps.test.mjs`'s; how it looks, `mobile-signin-shots.mjs`'s.

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { APP_ORIGIN, AT_APP_ORIGIN, LINES, atAppOrigin, relayHub } from "./app-origin.mjs";
import { J, wait } from "./tailnet-gate.mjs";

const IPHONE = "Mozilla/5.0 (iPhone; CPU iPhone OS 27_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.1 Mobile/15E148 Safari/604.1";
const ANDROID = "Mozilla/5.0 (Linux; Android 17; Pixel 11) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Mobile Safari/537.36";
const STORE = "https://apps.apple.com/app/apple-store/id6851017535?pt=130057360&ct=app_pill_link_offer&mt=8";
const PLAY = "https://play.google.com/store/apps/details?id=dev.pill.app&referrer=utm_source%3Dapp_pill_link%26utm_medium%3Dweb_offer%26utm_campaign%3Dapp_pill_link_offer";
const KEPT = "pill.app-offer";
const PHONE = [390, 844];
const LANDSCAPE = [844, 390];

/** By the address: `offline`, its own `/pill.json` not answered; `nokeep`, a browser that keeps nothing. Every config kept is noted, every click, and every camera asked for. */
const PAGE = `(() => {
  const q = new URLSearchParams(location.search);
  if (q.has("offline")) window.fetch = () => Promise.reject(new TypeError("Failed to fetch"));
  window.__kept = [];
  const get = Storage.prototype.getItem, set = Storage.prototype.setItem;
  Storage.prototype.getItem = function (k) { if (q.has("nokeep") && k === ${J(KEPT)}) throw new DOMException("no", "SecurityError"); return get.call(this, k); };
  Storage.prototype.setItem = function (k, v) { if (q.has("nokeep")) throw new DOMException("full", "QuotaExceededError"); if (k === "pill.hub") __kept.push(JSON.parse(v)); return set.call(this, k, v); };
  window.__clicks = [];
  addEventListener("click", (e) => __clicks.push({ e, on: e.target.closest?.("button, a")?.textContent.trim() ?? (e.target.closest?.(".fld") ? "the field" : ""), at: e.timeStamp }), true);
  window.__cams = 0;
  if (navigator.mediaDevices) navigator.mediaDevices.getUserMedia = () => (__cams++, new Promise(() => {}));
})();`;

const offers = (store) => `!!document.querySelector('.gate a[href=${J(store)}]')`;
const OFFER = offers(STORE);
/** What the offer says and has to press, in order. */
const SAYS = `[...document.querySelectorAll('.gate .gc :is(h1, p, a, button)')].map((e) => e.textContent.trim())`;
const LINK_TO = `(() => { const a = document.querySelector('.gate .si-a a'); return [a.getAttribute('href'), a.target]; })()`;
const SIGN_IN = `!!document.querySelector('.gate form input')`;
const pairing = (state) => `document.querySelector('.gpw[data-pairing]')?.dataset.pairing === '${state}'`;
const button = (words) => `[...document.querySelectorAll('.gate button')].find((b) => b.textContent.trim() === ${J(words)})`;
const press = (words) => `(() => { const b = ${button(words)}; b?.click(); return !!b; })()`;
const CONTINUE = "Continue in browser";
const lines = `__lines.map((l) => l.url)`;
const kept = `localStorage.getItem(${J(KEPT)})`;

const stop = new AbortController();
let app;
let hub;
before(async () => {
  hub = await relayHub();
  app = await openApp({ ...AT_APP_ORIGIN, signal: stop.signal });
  await atAppOrigin(app);
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: LINES + PAGE });
  await app.send("Emulation.setUserAgentOverride", { userAgent: IPHONE });
  await app.send("Emulation.setTimezoneOverride", { timezoneId: "Asia/Dubai" });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
});
after(async () => {
  await app?.close();
  stop.abort();
});

/** A page of its own at app.pill.link, with nothing kept from the one before unless `keep`, once `ready` holds. */
async function open(ready, { q = "", hash = "", size = PHONE, keep = false, origin = APP_ORIGIN } = {}) {
  await app.send("Emulation.setDeviceMetricsOverride", { width: size[0], height: size[1], deviceScaleFactor: 0, mobile: size[0] <= 600 });
  await app.send("Page.navigate", { url: "about:blank" });
  if (!keep) await app.send("Storage.clearDataForOrigin", { origin, storageTypes: "local_storage" });
  await app.send("Page.navigate", { url: `${origin}/${q ? `?${q}` : ""}${hash}` });
  await app.until(ready, 30_000);
}
/** The address, and whether anything of a link is left in it or in the tab's history state. */
const clean = async (what) => {
  const { href, state } = await app.run(`({ href: location.href, state: JSON.stringify(history.state) ?? "" })`);
  assert.ok(!/[#&?](?:k|t|relay|hub)=/.test(href) && !href.includes("pd_") && !state.includes("pd_"), `${what}: ${href} ${state}`);
};

test("a pill.link pairing link: the app is offered, and no line is opened until Continue, then the link's own token pairs", async () => {
  const { q, hash } = hub.link("pd_offered");
  await open(OFFER, { q, hash });
  assert.deepEqual(await app.run(SAYS), ["Get Pill for iPhone", "Install it, then scan the code or open the link again", "Open App Store", CONTINUE]);
  assert.deepEqual(await app.run(LINK_TO), [STORE, ""], "in this tab, with the offer named and nothing of the person");
  await clean("offered");
  // As long as a person may look at it: nothing is sent, and neither page is there.
  await wait(1500);
  assert.deepEqual(await app.run(`({ lines: ${lines}, signIn: ${SIGN_IN}, pairing: !!document.querySelector('.gpw'), kept: ${kept} })`), { lines: [], signIn: false, pairing: false, kept: null });

  await app.run(press(CONTINUE));
  await app.until(pairing("asking"));
  await clean("connecting");
  const { asked, say } = await hub.take(app, 0);
  assert.deepEqual([asked.t, asked.token, asked.hub_key], ["pair", "pd_offered", hub.key]);
  const urls = await app.run(lines);
  assert.equal(urls.length, 1);
  assert.ok(urls[0].startsWith("wss://pill.link/") && urls[0].endsWith(hub.id), urls[0]);
  await say({ t: "pair_waiting", request: "prq_1", expires_at: Date.now() + 900_000 });
  await app.until(pairing("waiting"));
  await clean("waiting");
  await say({ t: "paired", device: "dev_1", member: "mem_1", token: "token-1", hub_key: hub.key });
  await app.until(`__kept.length > 0`);
  assert.deepEqual(await app.run(`[__kept[0].device, __kept[0].relayUrl ?? __kept[0].routes?.length > 0, ${kept}]`).then(([device, way]) => [device, !!way]), ["dev_1", true]);
  await clean("signed in");
});

test("an Android phone: Google Play's Pill, before a pairing link and on a direct visit", async () => {
  await app.send("Emulation.setUserAgentOverride", { userAgent: ANDROID });
  try {
    await open(offers(PLAY), hub.link("pd_android"));
    assert.deepEqual(await app.run(SAYS), ["Get Pill for Android", "Install it, then scan the code or open the link again", "Open Google Play", CONTINUE]);
    assert.deepEqual(await app.run(LINK_TO), [PLAY, ""], "in this tab, with the offer named and nothing of the person");
    await clean("offered");
    await wait(1500);
    assert.deepEqual(await app.run(`({ lines: ${lines}, signIn: ${SIGN_IN}, pairing: !!document.querySelector('.gpw'), kept: ${kept} })`), { lines: [], signIn: false, pairing: false, kept: null });
    await app.run(press(CONTINUE));
    await app.until(pairing("asking"));
    await clean("connecting");
    const { asked } = await hub.take(app, 0);
    assert.deepEqual([asked.t, asked.token, asked.hub_key], ["pair", "pd_android", hub.key]);
    assert.equal(await app.run(`__lines.length`), 1);

    await open(offers(PLAY));
    assert.deepEqual(await app.run(SAYS), ["Get Pill for Android", "Open Google Play", CONTINUE], "a title alone");
    assert.deepEqual(await app.run(LINK_TO), [PLAY, ""]);
    await app.run(press(CONTINUE));
    await app.until(`${SIGN_IN} && !(${offers(PLAY)})`);
    assert.deepEqual(await app.run(`({ lines: ${lines}, kept: ${kept} })`), { lines: [], kept: "browser" });
  } finally {
    await app.send("Emulation.setUserAgentOverride", { userAgent: IPHONE });
  }
});

test("the store opened keeps nothing: the offer is there again", async () => {
  await open(OFFER);
  assert.equal(await app.run(`(addEventListener('click', (e) => e.preventDefault()), document.querySelector('.gate .si-a a').click(), ${kept})`), null);
  await open(OFFER, { keep: true });
});

test("a direct visit: Continue is the sign-in page, and no offer after a reload", async () => {
  await open(OFFER);
  assert.equal(await app.run(`document.querySelector('.gate .gc p')`), null, "a title alone");
  await app.run(press(CONTINUE));
  await app.until(`${SIGN_IN} && !(${OFFER})`);
  assert.equal(await app.run(kept), "browser");
  await open(SIGN_IN, { keep: true });
  assert.equal(await app.run(OFFER), false);
  // Nor before a link opened later: it pairs at once.
  await open(pairing("asking"), { ...hub.link("pd_later"), keep: true });
  assert.equal((await hub.take(app, 0)).asked.token, "pd_later");
});

test("Cancel after Continue: the sign-in page, with no offer", async () => {
  await open(OFFER, hub.link("pd_cancelled"));
  await app.run(press(CONTINUE));
  await app.until(`${pairing("asking")} && __lines.length === 1`);
  await app.run(press("Cancel"));
  await app.until(SIGN_IN);
  await wait(300);
  assert.deepEqual(await app.run(`({ offer: ${OFFER}, lines: __lines.length, closed: __lines[0].closed > 0 })`), { offer: false, lines: 1, closed: true });
});

test("a newer link opened with the offer up takes the first one's place", async () => {
  await open(OFFER);
  const { q, hash } = hub.link("pd_newer");
  await app.run(`(history.replaceState(history.state, "", ${J(`/?${q}${hash}`)}), dispatchEvent(new HashChangeEvent("hashchange")), true)`);
  await app.until(`${OFFER} && !!document.querySelector('.gate .gc p')`);
  await clean("heard");
  assert.deepEqual(await app.run(lines), []);
  await app.run(press(CONTINUE));
  assert.equal((await hub.take(app, 0)).asked.token, "pd_newer");
});

test("another relay's link opened with the offer up: asked about at once, with nothing sent or kept, and no offer after it", async () => {
  for (const first of [{}, hub.link("pd_first")]) {
    await open(OFFER, first);
    const { q, hash } = hub.link("pd_other", "https://relay.example.com");
    await app.run(`(history.replaceState(history.state, "", ${J(`/?${q}${hash}`)}), dispatchEvent(new HashChangeEvent("hashchange")), true)`);
    await app.until(`document.querySelector('[data-relay]')?.dataset.relay === "https://relay.example.com"`);
    await clean("heard");
    assert.deepEqual(await app.run(`({ offer: ${OFFER}, lines: ${lines}, kept: ${kept} })`), { offer: false, lines: [], kept: null });
    await app.run(press("Cancel"));
    await app.until(SIGN_IN);
    assert.deepEqual(await app.run(`({ offer: ${OFFER}, lines: ${lines}, kept: ${kept} })`), { offer: false, lines: [], kept: null });
  }
  // The person never went on without the app: offered again on the next visit.
  await open(OFFER, { keep: true });
});

test("a link through another relay is asked about at once, with no offer and nothing sent", async () => {
  await open(`!!document.querySelector('[data-relay-confirm]')`, hub.link("pd_other", "https://relay.example.com"));
  assert.deepEqual(await app.run(`({ offer: ${OFFER}, lines: ${lines}, kept: ${kept} })`), { offer: false, lines: [], kept: null });
});

test("no offer over a fault, nor at any other address", async () => {
  await open(`${SIGN_IN} && !!document.querySelector('#si-e')`, { q: "offline=1" });
  assert.equal(await app.run(OFFER), false);
  await open(SIGN_IN, { origin: `http://127.0.0.1:${app.port}` });
  assert.equal(await app.run(OFFER), false);
});

test("a double tap on Continue: its second opens no camera, and gives no pairing up", async () => {
  const tap = async ({ x, y }) => {
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y, id: 1 }] });
    await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  };
  for (const [size, link, under] of [
    [PHONE, false, "Scan QR code"],
    [LANDSCAPE, false, "the field"],
    [PHONE, true, "Cancel"],
    [LANDSCAPE, true, "Cancel"],
  ]) {
    const what = `${size[0]} x ${size[1]}, ${link ? "a pairing link" : "a direct visit"}`;
    console.log(`step: ${what}`);
    // The second has to land within the guard to say anything of it: on a busy machine it may come late, and it is tried again.
    for (let again = 1; ; again++) {
      await open(OFFER, { size, ...(link ? hub.link("pd_twice") : {}) });
      await wait(700);
      const spot = await app.run(`(() => { const r = ${button(CONTINUE)}.getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`);
      await tap(spot);
      await wait(120);
      await tap(spot);
      await app.until(`__clicks.length === 2`);
      const [first, second] = await app.run(`__clicks.map(({ e, on, at }) => ({ on, at, real: e.isTrusted, dropped: e.defaultPrevented }))`);
      assert.ok(first.real && second.real, "real input, not scripted clicks");
      assert.deepEqual([first.on, second.on], [CONTINUE, under], `${what}: what stands where it was`);
      if (second.at - first.at < 450) {
        assert.deepEqual([first.dropped, second.dropped], [false, true], what);
        break;
      }
      assert.ok(again < 6, "no second tap landed in time");
    }
    await wait(500);
    const stands = await app.run(`({ signIn: ${SIGN_IN}, asking: ${pairing("asking")}, scanner: !!document.querySelector('.scn'), cams: __cams, closed: __lines.map((l) => l.closed) })`);
    assert.deepEqual(stands, { signIn: !link, asking: link, scanner: false, cams: 0, closed: link ? [0] : [] }, what);
  }
});

test("an iPhone held sideways in Safari: the offer and the sign-in page after it are all on screen", async () => {
  try {
    for (const [size, side, bottom] of [
      [[852, 340], 59, 21],
      [[667, 325], 0, 0],
    ]) {
      const insets = { top: 0, topMax: 0, bottom, bottomMax: bottom, left: side, leftMax: side, right: side, rightMax: side };
      await app.send("Emulation.setSafeAreaInsetsOverride", { insets });
      const page = () => app.run(`(() => { const g = document.querySelector('.gate'); return { finger: matchMedia('(pointer: coarse)').matches, past: g.scrollHeight - g.clientHeight, least: Math.min(...[...g.querySelectorAll('.si-b, .si-f')].map((e) => e.getBoundingClientRect().height)) }; })()`);
      await open(OFFER, { size });
      assert.deepEqual(await page(), { finger: true, past: 0, least: 52 }, `the offer at ${size}`);
      await app.run(press(CONTINUE));
      await app.until(SIGN_IN);
      assert.deepEqual(await page(), { finger: true, past: 0, least: 44 }, `the sign-in page at ${size}`);
    }
  } finally {
    await app.send("Emulation.setSafeAreaInsetsOverride", { insets: {} });
  }
});

test("a browser that keeps nothing: Continue still goes on, for as long as the page is open", async () => {
  await open(OFFER, { q: "nokeep=1" });
  await app.run(press(CONTINUE));
  await app.until(`${SIGN_IN} && !(${OFFER})`);
  await open(OFFER, { q: `nokeep=1&${hub.link("x").q}`, hash: hub.link("pd_nokeep").hash });
  await app.run(press(CONTINUE));
  assert.equal((await hub.take(app, 0)).asked.token, "pd_nokeep");
});
