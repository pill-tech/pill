// Pictures of the sign-in page and its pairing screens (home/SignIn.tsx) in the real app, Dark and Light: the phone app
// (the iOS shell stood in: Capacitor's global and a `PillNative`), and a browser on a page with no hub behind it or one
// the hub serves unpaired. On a phone upright and sideways, a tablet and a desktop. Each picture is measured too
// (notes.json): layout-lint's audit, anything past the window's sides, a target too small for a finger or
// too near the legal links, a frame drawn at rest, and where the words, the capsule and the buttons stand, which stay put from one pairing state
// to the next.
//
//   CHROME=… node test/mobile-signin-shots.mjs <folder> [--dist <built app>] [--only <words in a picture's name>]
//
// `--dist`: another build's pictures (the one before a change), taken the same way; a state it does not have is left out.

import { createHash, generateKeyPairSync } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { AUDIT_EXPR } from "./layout-lint.mjs";
import { J, KEY, SECURE, STANDINS, TAIL, gate, typeAndSubmit, wait } from "./tailnet-gate.mjs";

const args = process.argv.slice(2);
const option = (name) => (args.includes(name) ? args.splice(args.indexOf(name), 2)[1] : "");
const dist = option("--dist");
const only = option("--only").split(",").filter(Boolean);
const out = resolve(args[0] ?? "shots/mobile-signin");
mkdirSync(out, { recursive: true });

const IPHONE = "Mozilla/5.0 (iPhone; CPU iPhone OS 27_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148";
const IPAD = "Mozilla/5.0 (iPad; CPU OS 27_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148";
const ANDROID = "Mozilla/5.0 (Linux; Android 17; Pixel 11) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Mobile Safari/537.36";
const WINDOWS = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36";
const MAC = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.1 Safari/605.1.15";
/** `safe`: an iPhone's own insets, upright and sideways. */
const DEVICES = {
  phone: { width: 390, height: 844, touch: true, ua: IPHONE, safe: { top: 59, right: 0, bottom: 34, left: 0 } },
  small: { width: 320, height: 568, touch: true, ua: IPHONE, safe: { top: 20, right: 0, bottom: 0, left: 0 } },
  landscape: { width: 844, height: 390, touch: true, ua: IPHONE, safe: { top: 0, right: 59, bottom: 21, left: 59 } },
  tablet: { width: 834, height: 1194, touch: true, ua: IPAD, safe: { top: 24, right: 0, bottom: 20, left: 0 } },
  desktop: { width: 1440, height: 900, touch: false, ua: MAC, safe: { top: 0, right: 0, bottom: 0, left: 0 } },
};

/** The iOS app, as the page sees it. `?scan=` says how its camera answers: DENIED, UNAVAILABLE, BUSY. */
const IOS = `(() => {
  const plugin = {
    vaultGet: async () => ({ value: null }), vaultSet: async () => ({}), vaultDelete: async () => ({}),
    biometricsAvailable: async () => ({ kind: "none" }), keyboardInset: async () => ({ height: 0 }), appUrlOpen: async () => ({ url: null }),
    getPendingShare: async () => ({ share: null }), quickAnswersTake: async () => ({ answers: [] }), pushPermission: async () => ({ state: "prompt" }),
    qrScan: async () => { const code = new URLSearchParams(location.search).get("scan"); if (code) throw Object.assign(new Error(code), { code }); return { text: null }; },
    addListener: () => ({ remove() {} }),
  };
  window.Capacitor = { isNativePlatform: () => true, getPlatform: () => "ios", registerPlugin: () => plugin };
})();`;
/** Software WebGL counts as WebGL here (the capsule), and a page the hub serves unpaired (`?served`). Frames asked for are counted. */
const PAGE = `(() => {
  const next = window.requestAnimationFrame.bind(window);
  window.__frames = 0;
  window.requestAnimationFrame = (f) => (window.__frames++, next(f));
  for (const C of [HTMLCanvasElement, OffscreenCanvas]) {
    const own = C.prototype.getContext;
    C.prototype.getContext = function (kind, asked) { return own.call(this, kind, kind === "webgl2" ? { ...asked, failIfMajorPerformanceCaveat: false } : asked); };
  }
  const q = new URLSearchParams(location.search);
  if (q.has("served")) {
    const f = window.fetch;
    window.fetch = (u, o) => String(u?.url ?? u).endsWith("/pill.json") ? Promise.resolve(new Response('{"url":"/"}', { headers: { "content-type": "application/json" } })) : f(u, o);
  }
})();`;

/** A relay pairing link's key and the hub id it gives. */
function relayHub() {
  const raw = generateKeyPairSync("ed25519").publicKey.export({ format: "der", type: "spki" }).subarray(-32);
  const abc = "abcdefghijklmnopqrstuvwxyz234567";
  let [hub, buffer, bits] = ["", 0, 0];
  for (const b of createHash("sha256").update("pill-link/v1/hub-id").update(raw).digest().subarray(0, 20)) {
    buffer = (buffer << 8) | b;
    for (bits += 8; bits >= 5; bits -= 5) hub += abc[(buffer >>> (bits - 5)) & 31];
  }
  return { k: raw.toString("base64url"), hub };
}
const relayLink = (relay) => {
  const { k, hub } = relayHub();
  return { q: `relay=${encodeURIComponent(relay)}&hub=${hub}`, hash: `#k=${k}&t=pd_demo` };
};
const press = (words) => `(() => { const b = [...document.querySelectorAll('.gate button')].find((b) => b.textContent.trim() === ${J(words)}); b?.click(); return !!b; })()`;
const pairing = (state) => `document.querySelector('.gpw[data-pairing]')?.dataset.pairing === '${state}'`;
const start = `!!document.querySelector('.gate form')`;

/** Each picture: the shell it is in, its address, what makes it, and where it is taken. A `make` that says false has no such state in this build. */
const ALL = ["phone", "landscape", "tablet", "desktop"];
const STATES = [
  { name: "app-start", app: true, ready: start, on: ["phone", "small", "landscape", "tablet"] },
  { name: "app-link", app: true, ready: start, on: ["phone", "small", "landscape", "tablet"], make: (a) => a.run(press("Use a pairing link")) },
  // An iPhone's keys up, as shell/viewport.ts says them (336px of them): said last, or its own measures take it back.
  { name: "app-link-keys", app: true, ready: start, on: ["phone"], make: (a) => a.run(press("Use a pairing link")), last: `(() => { const r = document.documentElement; r.setAttribute("data-u-kb", ""); r.style.setProperty("--app-h", "508px"); return true; })()` },
  { name: "app-link-error", app: true, ready: start, on: ["phone"], make: async (a) => ((await a.run(press("Use a pairing link"))), await typeAndSubmit(a, ".gate input", "127.0.0.1:1"), a.until(`!!document.querySelector('#si-e')`)) },
  { name: "app-camera-denied", app: true, q: "scan=DENIED", ready: start, on: ["phone", "small", "landscape"], make: async (a) => ((await a.run(press("Scan QR code"))), a.until(`/use the camera/.test(document.querySelector('.gate').textContent)`)) },
  { name: "app-no-camera", app: true, q: "scan=UNAVAILABLE", ready: start, on: ["phone"], make: async (a) => ((await a.run(press("Scan QR code"))), a.until(`/no camera/.test(document.querySelector('.gate').textContent)`)) },
  { name: "app-link-refused", app: true, ready: `document.querySelector('#si-e')?.textContent.includes('a different device')`, on: ["phone"], ...(() => { const a = relayLink("https://pill.link"); const b = relayLink("https://pill.link"); return { q: a.q, hash: b.hash }; })() },
  // A link that only works near the computer it came from: under the field, and as a heading where one was opened.
  { name: "app-link-near", app: true, ready: start, on: ["phone", "small", "tablet"], make: async (a) => ((await a.run(press("Use a pairing link"))), await typeAndSubmit(a, ".gate input", `http://127.0.0.1:7420/#k=${KEY}&t=pd_demo`), a.until(`/only works on/.test(document.querySelector('#si-e')?.textContent ?? '')`)) },
  { name: "web-link-near", ready: start, on: ALL, make: async (a) => (await typeAndSubmit(a, ".gate input", `http://192.168.1.20:7420/#k=${KEY}&t=pd_demo`), a.until(`/only works on/.test(document.querySelector('#si-e')?.textContent ?? '')`)) },
  { name: "web-pairing-near", ready: start, on: ALL, make: async (a) => (await typeAndSubmit(a, ".gate input", `http://127.0.0.1:1/#k=${KEY}&t=pd_demo`), a.until(`document.querySelector('.gpr #si-e')?.textContent === 'This link only works on the computer it came from'`)) },
  { name: "web-start", ready: start, on: ALL },
  { name: "web-unpaired", q: "served=1", ready: `!!document.querySelector('#si-e')`, on: ["phone", "desktop"] },
  { name: "web-unreachable", ready: start, on: ["phone", "desktop"], make: async (a) => (await typeAndSubmit(a, ".gate input", "127.0.0.1:1"), a.until(`!!document.querySelector('#si-e')`)) },
  { name: "web-asking", ready: start, on: ["phone", "desktop"], make: async (a) => (await a.run(`(window.fetch = () => new Promise(() => {}), true)`), await typeAndSubmit(a, ".gate input", TAIL), a.until(`!!document.querySelector('.gate button[aria-busy=true]')`)) },
  { name: "pairing-connecting", app: true, q: "stall=1", hash: `#k=${KEY}&t=pd_demo`, ready: pairing("asking"), on: ALL },
  { name: "pairing-waiting", app: true, q: "waitpair=1", hash: `#k=${KEY}&t=pd_demo`, ready: pairing("waiting"), on: ALL },
  // The longest names a device gives itself, on the capsule.
  { name: "pairing-waiting-android", app: true, ua: ANDROID, q: "waitpair=1", hash: `#k=${KEY}&t=pd_demo`, ready: pairing("waiting"), on: ["phone"] },
  { name: "pairing-waiting-windows", ua: WINDOWS, q: "waitpair=1", hash: `#k=${KEY}&t=pd_demo`, ready: pairing("waiting"), on: ["phone", "desktop"] },
  { name: "pairing-unreachable", app: true, q: "served=1", hash: `#k=${KEY}&t=pd_demo`, ready: `document.querySelector('#si-e')?.textContent === 'No answer'`, on: ALL },
  { name: "pairing-relay", app: true, ...relayLink("https://relay.harbour-studio.example"), ready: `!!document.querySelector('[data-relay-confirm]')`, on: [...ALL, "small"] },
  { name: "pairing-relay-long", app: true, ...relayLink("https://pairing-relay.eu-central-1.internal.harbour-studio-infrastructure.example:8443"), ready: `!!document.querySelector('[data-relay-confirm]')`, on: ["phone"] },
];

/** Where the parts stand, and what a finger or a narrow window would find wrong. */
const MEASURE = `(() => {
  const box = (s) => { const e = document.querySelector(s); if (!e) return null; const r = e.getBoundingClientRect(); return [r.left, r.top, r.right, r.bottom].map(Math.round); };
  const small = matchMedia("(pointer: coarse)").matches ? [...document.querySelectorAll(".gate button, .gate a, .gate .fld")].filter((e) => e.getClientRects().length).map((e) => [e.textContent.trim() || "field", Math.round(e.getBoundingClientRect().height)]).filter(([, h]) => h < 44) : [];
  const g = document.querySelector(".gate");
  const wide = [...document.querySelectorAll(".gate :is(h1, p, button, a, label, code, .fld)")].filter((e) => { const r = e.getBoundingClientRect(); return r.width && (r.left < 0 || r.right > innerWidth + 0.5); }).map((e) => e.className || e.tagName);
  const last = [...document.querySelectorAll(".gate .gc button")].at(-1)?.getBoundingClientRect();
  // None while a keyboard is up: the page ends at its own foot then.
  const legal = document.querySelector(".gate .gft");
  const foot = legal?.getClientRects().length ? legal.getBoundingClientRect() : { top: g.getBoundingClientRect().bottom };
  // From the last thing pressed to the first legal link's own target: a thumb's miss lands in between.
  const apart = last && legal?.getClientRects().length ? Math.round(Math.min(...[...legal.children].map((a) => a.getBoundingClientRect().top)) - last.bottom) : null;
  const words = document.querySelector(".gate .si-w")?.getBoundingClientRect();
  const first = Math.min(...[...document.querySelectorAll(".gate .si-a > *")].map((e) => e.getBoundingClientRect().top));
  return { words: box(".si-w"), capsule: box(".gcp"), actions: box(".si-a"), how: document.querySelector(".gcp")?.dataset.how, small, apart, wide, scrolls: g.scrollHeight - g.clientHeight, overFoot: last && foot ? Math.max(0, Math.round(last.bottom - foot.top)) : 0, overWords: words && Number.isFinite(first) ? Math.max(0, Math.round(words.bottom - first)) : 0, dots: /\\u00b7/.test(g.textContent) };
})()`;
/** The hairline sweep half way across in every picture, never wherever it happened to be. */
const MIDWAY = `(() => { for (const a of document.getAnimations()) if (a.animationName === 'sy-sweep') { a.pause(); a.currentTime = 800; } return true; })()`;
const notes = [];
let faults = 0;

/** Drawn, and still: the capsule the same three looks running (software draws it here, a frame a second or slower). */
async function still(app, flat) {
  await app.run(`document.fonts.ready.then(() => true)`);
  // The program that draws it is made in software too, which takes seconds: no flat one is taken for the picture.
  if (!flat) await app.until(`!['', 'flat'].includes(document.querySelector('.gcp')?.dataset.how)`, 30_000);
  const look = () => app.run(`(() => { const c = document.querySelector('.gcp canvas'); return c && c.width > 1 ? c.toDataURL() : ''; })()`);
  for (let was = null, same = 0, i = 0; same < 3 && i < 60; i++) {
    await wait(900);
    const now = await look();
    same = now === was ? same + 1 : 0;
    was = now;
  }
}
async function picture(app, name, { last, flat } = {}) {
  await still(app, flat);
  if (last) await app.run(last).then(() => wait(150));
  await app.run(MIDWAY).then(() => wait(100));
  await app.shot(join(out, `${name}.png`));
  const m = await app.run(MEASURE);
  // At rest it asks for no frame: a phone left on this page spends nothing on it.
  m.idleFrames = await app.run(`new Promise((r) => { const was = window.__frames ?? 0; setTimeout(() => r((window.__frames ?? 0) - was), 1000); })`);
  const audit = await app.run(AUDIT_EXPR).catch((e) => [{ rule: "audit", detail: String(e).slice(0, 200) }]);
  const bad = !!(m.small.length || m.wide.length || m.overFoot || m.overWords || m.dots || (!dist && m.apart !== null && m.apart < 12) || (!dist && m.idleFrames) || audit.length);
  if (bad) faults++;
  notes.push({ name, ...m, audit });
  console.log(bad ? "FAULT" : "ok   ", name, J({ ...m, audit: audit.slice(0, 6) }));
}

for (const [at, d] of Object.entries(DEVICES)) {
  const states = STATES.filter((s) => s.on.includes(at)).flatMap((s) => ["ink", "paper"].map((mode) => ({ ...s, mode, file: `${s.name}-${at}-${mode === "ink" ? "dark" : "light"}` }))).filter((s) => !only.length || only.some((w) => s.file.includes(w)));
  for (const shell of [true, false]) {
    const mine = states.filter((s) => !!s.app === shell);
    if (!mine.length) continue;
    const app = await openApp({ width: d.width, height: d.height, gate: true, webgl: true, dist });
    try {
      await app.send("Page.addScriptToEvaluateOnNewDocument", { source: `${shell ? IOS : ""}${PAGE}${STANDINS}` });
      await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 0, mobile: at === "phone" });
      await app.send("Emulation.setTouchEmulationEnabled", d.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      if (d.touch) await app.send("Emulation.setEmulatedMedia", { features: [{ name: "pointer", value: "coarse" }, { name: "any-pointer", value: "coarse" }, { name: "hover", value: "none" }, { name: "any-hover", value: "none" }] });
      const insets = Object.fromEntries(Object.entries(d.safe).flatMap(([k, v]) => [[k, v], [`${k}Max`, v]]));
      await app.send("Emulation.setSafeAreaInsetsOverride", { insets }).catch(() => {});
      for (const s of mine) {
        try {
          await app.send("Emulation.setUserAgentOverride", { userAgent: s.ua ?? d.ua });
          // Its own document each time, with nothing left of the state before it.
          await app.send("Page.navigate", { url: "about:blank" });
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${s.mode}${s.q ? `&${s.q}` : ""}${s.hash ?? ""}` });
          await app.until(`!!document.querySelector('.gate[data-mode=${s.mode}]') && ${s.ready}`, 30_000);
          if (s.make && (await s.make(app)) === false) {
            console.log("none ", s.file);
            continue;
          }
          await picture(app, s.file, s);
        } catch (e) {
          faults++;
          notes.push({ name: s.file, failed: String(e?.message ?? e).slice(0, 400) });
          console.log("FAILED", s.file, String(e?.message ?? e).slice(0, 400));
        }
      }
    } finally {
      await app.close();
    }
  }
}

// Plain http refused by an https page: the longest thing the field says. On an https origin of its own, in a Chrome with
// nothing to draw the capsule with, so its flat one is seen here too, in each of its poses. This build's pictures alone.
if (!dist) {
  const PAIR = `#k=${KEY}&t=pd_demo`;
  const FLAT = [
    { name: "web-mixed", on: ["phone", "desktop"], at: SECURE, make: async (a) => (await a.until(`!!document.querySelector('.gate input') && location.protocol === 'https:'`, 20_000), await typeAndSubmit(a, ".gate input", TAIL), a.until(`/plain http/.test(document.querySelector('#si-e')?.textContent ?? '')`)) },
    { name: "flat-connecting", on: ["phone"], q: "stall=1", hash: PAIR, make: (a) => a.until(pairing("asking"), 20_000) },
    { name: "flat-waiting", on: ["phone", "desktop"], q: "waitpair=1", hash: PAIR, make: (a) => a.until(pairing("waiting"), 20_000) },
    { name: "flat-unreachable", on: ["phone"], q: "lost=1", hash: PAIR, make: (a) => a.until(`document.querySelector('#si-e')?.textContent === 'No answer'`, 20_000) },
  ];
  for (const at of ["phone", "desktop"]) {
    const { width, height, touch, ua, safe } = DEVICES[at];
    const mine = FLAT.filter((s) => s.on.includes(at)).flatMap((s) => ["ink", "paper"].map((mode) => ({ ...s, mode, file: `${s.name}-${at}-${mode === "ink" ? "dark" : "light"}` }))).filter((s) => !only.length || only.some((w) => s.file.includes(w)));
    if (!mine.length) continue;
    const app = await gate(width, height);
    try {
      // A hub that is not there, for `?lost`: every ask fails.
      await app.send("Page.addScriptToEvaluateOnNewDocument", { source: `if (new URLSearchParams(location.search).has("lost")) window.fetch = () => Promise.reject(new TypeError("Failed to fetch"));` });
      await app.send("Emulation.setUserAgentOverride", { userAgent: touch ? ua : WINDOWS });
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: touch });
      if (touch) await app.send("Emulation.setEmulatedMedia", { features: [{ name: "pointer", value: "coarse" }, { name: "hover", value: "none" }] });
      const insets = Object.fromEntries(Object.entries(safe).flatMap(([k, v]) => [[k, v], [`${k}Max`, v]]));
      await app.send("Emulation.setSafeAreaInsetsOverride", { insets }).catch(() => {});
      for (const s of mine) {
        try {
          await app.send("Page.navigate", { url: "about:blank" });
          await app.send("Page.navigate", { url: `${s.at ?? app.origin}/?mode=${s.mode}${s.q ? `&${s.q}` : ""}${s.hash ?? ""}` });
          await s.make(app);
          await app.until(`document.querySelector('.gcp')?.dataset.how === 'flat'`, 10_000);
          await picture(app, s.file, { flat: true });
        } catch (e) {
          faults++;
          notes.push({ name: s.file, failed: String(e?.message ?? e).slice(0, 400) });
          console.log("FAILED", s.file, String(e?.message ?? e).slice(0, 400));
        }
      }
    } finally {
      await app.close();
    }
  }
}
writeFileSync(join(out, "notes.json"), `${JSON.stringify(notes, null, 1)}\n`);
console.log(J({ pictures: notes.length, faults }));
if (faults && !dist) process.exitCode = 1;
