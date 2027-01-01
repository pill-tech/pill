// A pairing link's secret leaves the address the moment it is read, and a link through a relay other than pill.link
// waits for the person to confirm it (`home/relayLink.ts`, `home/SignIn.tsx`, `main.tsx`). Pure: no page.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createHash, generateKeyPairSync } from "node:crypto";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));

/** A pill.link hub's key and id, as a relay link names them. */
function relayHub() {
  const raw = generateKeyPairSync("ed25519").publicKey.export({ format: "der", type: "spki" }).subarray(-32);
  const digest = createHash("sha256").update("pill-link/v1/hub-id").update(raw).digest().subarray(0, 20);
  const abc = "abcdefghijklmnopqrstuvwxyz234567";
  let out = "";
  let buffer = 0;
  let bits = 0;
  for (const b of digest) {
    buffer = (buffer << 8) | b;
    bits += 8;
    while (bits >= 5) {
      out += abc[(buffer >>> (bits - 5)) & 31];
      bits -= 5;
    }
  }
  return { k: raw.toString("base64url"), hub: out };
}

const where = (href) => {
  const u = new URL(href);
  return { pathname: u.pathname, search: u.search, hash: u.hash, href: u.href, origin: u.origin };
};

test("a pairing link is taken out of the address as it is read, and kept whole in memory", async () => {
  const { takeOpenedLink, cleanAddress } = await load("home/relayLink");
  const { k, hub } = relayHub();
  const opened = `https://app.pill.link/?mode=paper&relay=${encodeURIComponent("https://pill.link")}&hub=${hub}&keep=1#k=${k}&t=pd_secret`;
  const replaced = [];
  const link = takeOpenedLink(where(opened), (url) => replaced.push(url));
  // Replaced once, at once (the call is synchronous: nothing awaited first), with no fragment, relay or hub left,
  // as an absolute address on the page's own origin.
  assert.deepEqual(replaced, ["https://app.pill.link/?mode=paper&keep=1"]);
  assert.doesNotMatch(replaced[0], /pd_secret|#|relay=|hub=/);
  assert.deepEqual(link, { k, t: "pd_secret", raw: `https://pill.link/pair/${hub}#k=${k}&t=pd_secret` });

  // A direct link: kept whole as opened (its address is the hub's), and the fragment still leaves the address.
  const direct = [];
  const d = takeOpenedLink(where("https://hub.example.com/#k=hpk_abc&t=pt_x"), (url) => direct.push(url));
  assert.deepEqual(direct, ["https://hub.example.com/"]);
  assert.deepEqual(d, { k: "hpk_abc", t: "pt_x", raw: "https://hub.example.com/#k=hpk_abc&t=pt_x" });

  // A short relay link on a page of its own (`/pair/<hub>`): the path stays, the fragment goes.
  const short = [];
  takeOpenedLink(where(`https://relay.example.com/pair/${hub}#k=${k}&t=pd_x`), (url) => short.push(url));
  assert.deepEqual(short, [`https://relay.example.com/pair/${hub}`]);

  // No pairing link (an app route, or half a link): the address is left as it is.
  for (const href of ["https://app.pill.link/#/", "https://app.pill.link/#k=abc", "https://app.pill.link/#t=pd_x", "https://app.pill.link/?relay=x&hub=y"]) {
    const none = [];
    assert.equal(takeOpenedLink(where(href), (url) => none.push(url)), null, href);
    assert.deepEqual(none, [], href);
  }
  assert.equal(cleanAddress({ pathname: "/a", search: "?relay=x&hub=y" }), "/a");
});

test("a path that starts with // is never handed to replaceState as another host, and a refusal never stops the start", async () => {
  const { takeOpenedLink, cleanUrl } = await load("home/relayLink");
  const { k, hub } = relayHub();
  // `//x/` alone would be read as https://x/ (a SecurityError); `//` alone does not even parse as a URL.
  for (const [href, want] of [
    [`https://app.pill.link//x/#k=${k}&t=pd_x`, "https://app.pill.link//x/"],
    [`https://app.pill.link//#k=${k}&t=pd_x`, "https://app.pill.link//"],
    [`https://app.pill.link//x/?relay=${encodeURIComponent("https://pill.link")}&hub=${hub}&keep=1#k=${k}&t=pd_x`, "https://app.pill.link//x/?keep=1"],
  ]) {
    const got = [];
    const at = where(href);
    assert.ok(at.pathname.startsWith("//"), href);
    const link = takeOpenedLink(at, (url) => got.push(url));
    assert.deepEqual(got, [want], href);
    // Same origin, same path: what the browser would accept.
    const u = new URL(got[0], at.href);
    assert.equal(u.origin, at.origin);
    assert.equal(u.pathname, at.pathname);
    assert.equal(u.hash, "");
    assert.equal(link.t, "pd_x");
  }
  // With no origin to stand on (an opaque one), the leading slashes fold into one: never a host.
  assert.equal(cleanUrl({ pathname: "//x/", search: "", origin: "null" }), "/x/");
  assert.equal(cleanUrl({ pathname: "//", search: "?relay=a&hub=b" }), "/");
  assert.equal(cleanUrl({ pathname: "/a", search: "?mode=paper", origin: "https://app.pill.link" }), "https://app.pill.link/a?mode=paper");

  // A browser that refuses the address: the link is still read whole and kept in memory, and nothing throws.
  const warned = [];
  const warn = console.warn;
  console.warn = (m) => warned.push(String(m));
  try {
    const link = takeOpenedLink(where(`https://app.pill.link/?relay=${encodeURIComponent("https://pill.link")}&hub=${hub}#k=${k}&t=pd_x`), () => {
      throw Object.assign(new Error("refused"), { name: "SecurityError" });
    });
    assert.deepEqual(link, { k, t: "pd_x", raw: `https://pill.link/pair/${hub}#k=${k}&t=pd_x` });
  } finally {
    console.warn = warn;
  }
  assert.equal(warned.length, 1);
  assert.match(warned[0], /SecurityError/);
  assert.doesNotMatch(warned[0], /pd_x|#k=/, "the secret is never logged");
});

test("main.tsx reads the link through takeOpenedLink before anything is awaited, and never puts it back", () => {
  const main = readFileSync(resolve(here, "../src/main.tsx"), "utf8");
  // Written over through the router (#31374), so the entry keeps its place in the session's Back: the clean address
  // only, the secret never kept in the entry's state either (`replaceAddress` stamps the address the bar shows after).
  assert.match(main, /takeOpenedLink\(location, \(url\) => replaceAddress\(url\)\)/);
  const route = readFileSync(resolve(here, "../src/route.ts"), "utf8");
  assert.match(route, /export function replaceAddress\(url: string\): void \{\s*history\.replaceState\(null, "", url\);\s*const at = location\.hash;\s*history\.replaceState\(stamp\(at\), "", url\);/);
  // The first thing `config()` does, before the kept hub is read or the address asked.
  const body = main.slice(main.indexOf("async function config()"));
  assert.ok(body.indexOf("openedLink()") < body.indexOf("await"), "the link is taken before the first await");
  // The kept hub is read through `openHub` (the phone's vault, Wave M-Store-2) or `heldHub` (the browser's storage).
  const kept = body.search(/\b(?:openHub\(|heldHub\(\))/);
  assert.ok(kept > 0 && body.indexOf("openedLink()") < kept, "and before a signed-in screen returns");
  // The hashchange path reads through the same function, so a link opened in this tab leaves the address too.
  assert.match(main, /const opened = \(\) => \{\s*const link = openedLink\(\);/);
  assert.doesNotMatch(main, /location\.hash\s*=/);
});

test("an installed web app opens at the root, never at the pairing link it was installed from", () => {
  // With no `start_url`, a browser takes the address the page was opened at, and `id` and `scope` from it: the manifest
  // is read from the head before main.tsx cleans the address, so the link's secret would be kept in the installed app.
  const manifest = JSON.parse(readFileSync(resolve(here, "../public/site.webmanifest"), "utf8"));
  const html = readFileSync(resolve(here, "../index.html"), "utf8");
  assert.match(html, /<link rel="manifest" href="\/site\.webmanifest" \/>/);
  // Exactly the root: no path, no query, no fragment.
  for (const key of ["id", "start_url", "scope"]) assert.equal(manifest[key], "/", key);
});

test("only a relay other than pill.link asks first, naming the relay and the hub its key gives", async () => {
  const { relayToConfirm, shortHub, DEFAULT_RELAY } = await load("home/relayLink");
  // The same default as the sync package's.
  const relaySrc = readFileSync(resolve(here, "../../sync/src/relay.ts"), "utf8");
  assert.match(relaySrc, new RegExp(`export const DEFAULT_RELAY = "${DEFAULT_RELAY.replace(/[.]/g, "\\.")}";`));
  assert.equal(DEFAULT_RELAY, "https://pill.link");

  const hub = "abcdefgh".repeat(4);
  assert.equal(relayToConfirm({ mode: "relay", relayUrl: "https://pill.link", hubId: hub, hubKey: "x", token: "t" }), null, "pill.link pairs at once");
  assert.deepEqual(relayToConfirm({ mode: "relay", relayUrl: "https://relay.example.com", hubId: hub }), { relay: "https://relay.example.com", hub });
  assert.deepEqual(relayToConfirm({ mode: "relay", relayUrl: "http://127.0.0.1:8787", hubId: hub }), { relay: "http://127.0.0.1:8787", hub });
  // pill.link under a base path, or on another port, is not pill.link itself.
  assert.deepEqual(relayToConfirm({ mode: "relay", relayUrl: "https://pill.link/other", hubId: hub }), { relay: "https://pill.link/other", hub });
  assert.deepEqual(relayToConfirm({ mode: "relay", relayUrl: "https://pill.link:8443", hubId: hub }), { relay: "https://pill.link:8443", hub });
  // A direct link goes to its hub's own address: no relay to confirm.
  assert.equal(relayToConfirm({ mode: "direct", hubUrl: "https://hub.example.com", token: "t" }), null);
  // Fails closed: a relay link that reads with no relay or no hub is an error, never one that pairs unasked.
  assert.throws(() => relayToConfirm({ mode: "relay", hubId: hub }), /no relay or hub/);
  assert.throws(() => relayToConfirm({ mode: "relay", relayUrl: "https://relay.example.com" }), /no relay or hub/);
  assert.throws(() => relayToConfirm({ mode: "relay", relayUrl: "", hubId: hub }), /no relay or hub/);
  assert.equal(shortHub(hub), "abcdefgh");
});

test("the relay and hub asked about are the vendored parser's: canonical origin, and the id derived from the key", async () => {
  const { parsePairLink } = await load("../../sync/src/relay");
  const { relayToConfirm, redirectedLink } = await load("home/relayLink");
  const { k, hub } = relayHub();
  // Written loosely (case, default port, trailing slash): asked about as its canonical origin.
  const raw = redirectedLink(`?relay=${encodeURIComponent("HTTPS://Relay.Example.com:443/")}&hub=${hub}`, `#k=${k}&t=pd_x`);
  const asked = relayToConfirm(await parsePairLink(raw));
  assert.deepEqual(asked, { relay: "https://relay.example.com", hub });
  // pill.link, however written: no question.
  const def = redirectedLink(`?relay=${encodeURIComponent("https://PILL.link:443")}&hub=${hub}`, `#k=${k}&t=pd_x`);
  assert.equal(relayToConfirm(await parsePairLink(def)), null);
  // A hub id in the address that is not the key's: refused before any question (and so before any pairing).
  const { hub: other } = relayHub();
  await assert.rejects(parsePairLink(redirectedLink(`?relay=${encodeURIComponent("https://relay.example.com")}&hub=${other}`, `#k=${k}&t=pd_x`)), /another hub/i);
});
