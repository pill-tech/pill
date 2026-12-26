// What an address says of its hub (`/pill.json`), and what this screen takes from it (`home/hubFeed.ts`, asked by
// `home/pair.ts` `ask`): the feed on the host that answered, and never in the clear when it was asked over TLS. Pure: no page.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { load } from "./ts.mjs";

const { hubFeedAt } = await load("home/hubFeed");
const at = (said, base) => hubFeedAt(said, new URL(base));

test("a hub's feed is taken on the host that answered", () => {
  for (const [said, base, feed] of [
    ["/", "https://hub.example.com/", "wss://hub.example.com/"],
    ["/", "http://192.168.1.20:7420/", "ws://192.168.1.20:7420/"],
    ["/feed", "http://127.0.0.1:7420/", "ws://127.0.0.1:7420/feed"],
    ["wss://hub.example.com/feed", "https://hub.example.com/", "wss://hub.example.com/feed"],
    ["https://hub.example.com:443/", "https://hub.example.com/", "wss://hub.example.com/"],
    ["ws://127.0.0.1:7420/", "http://127.0.0.1:7420/", "ws://127.0.0.1:7420/"],
    ["ws://[fd7a:115c:a1e0::1]:7420/", "http://[FD7A:115C:A1E0::1]:7420/", "ws://[fd7a:115c:a1e0::1]:7420/"],
    // From plain to TLS on the same host is no loss.
    ["wss://hub.example.com/", "http://hub.example.com/", "wss://hub.example.com/"],
  ]) assert.equal(at(said, base), feed, `${said} at ${base}`);
});

test("never another host, another port, in the clear after TLS, or no address at all", () => {
  for (const [said, base] of [
    ["ws://hub.example.com/", "https://hub.example.com/"],
    ["http://hub.example.com/", "https://hub.example.com/"],
    ["ws://hub.example.com:443/", "https://hub.example.com/"],
    ["wss://evil.example/", "https://hub.example.com/"],
    ["//evil.example/", "https://hub.example.com/"],
    ["ws://192.168.1.66:7420/", "http://192.168.1.20:7420/"],
    ["wss://hub.example.com:8443/", "https://hub.example.com/"],
    ["wss://hub.example.com.evil.example/", "https://hub.example.com/"],
    ["wss://hub.example.com@evil.example/", "https://hub.example.com/"],
    ["wss://user:pw@hub.example.com/", "https://hub.example.com/"],
    ["javascript:alert(1)", "https://hub.example.com/"],
    ["ftp://hub.example.com/", "http://hub.example.com/"],
    ["http://[", "https://hub.example.com/"],
    ["https://", "https://hub.example.com/"],
  ]) assert.equal(at(said, base), null, `${said} at ${base}`);
});

test("an address is asked one way, which takes a feed no other way and says one refused is no hub", () => {
  const read = (at) => readFileSync(new URL(`../src/${at}`, import.meta.url), "utf8");
  const pair = read("home/pair.ts");
  const ask = pair.slice(pair.indexOf("export async function ask("), pair.indexOf("/** This screen's system and browser"));
  assert.match(ask, /const url = hubFeedAt\(c\.url, base\);\s+if \(!url\) \{\s+warn\([^)]*\);\s+return "wrong";\s+\}\s+return \{ url, token:/);
  assert.equal(ask.match(/c\.url/g).length, 2, "read to be checked, and nowhere else");
  // The sign-in page, the state machine it shares with the guide's connect screen, and that screen: none reads one itself.
  assert.match(read("home/SignIn.tsx"), /import \{ ask, [^}]*\} from "\.\/pair";/);
  assert.match(read("home/usePairing.ts"), /import \{ ask, [^}]*pairWith[^}]*\} from "\.\/pair";/);
  assert.match(read("onboarding/flow/Join.tsx"), /import \{[^}]*usePairing[^}]*\} from "\.\.\/\.\.\/home\/usePairing";/);
  for (const at of ["home/SignIn.tsx", "home/usePairing.ts", "onboarding/flow/Join.tsx"]) assert.doesNotMatch(read(at), /pill\.json"|function ask\(/, at);
});
