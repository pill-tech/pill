// DL-2C Step 4c (`#14990`, `#14995`), checked by behaviour, not by reading the source:
//
//   - P1-N1: a stream address that ran out is minted again at most once per view of a file. The Media and PDF adapters
//     are mounted in a real headless Chrome (built by Vite as the app builds them) under a host whose `remintFileUrl`
//     passes the fresh address on as `fileUrl`, as `DeliverableView` does. A network error that persists reaches the
//     notice after exactly one re-mint, a format error after none, and the re-mint keeps the In/Out marks. A PDF the hub
//     answers 404 for good settles on its error after one re-mint; a 500 is never re-minted.
//   - P2-N4: `streamOrigin` names a direct stream origin only for this machine and the tailnet over TLS.
//   - P2-N5: bytes held as `blob:` always carry a type, never HTML or XML.
//   - P2-N1: the placements a move runs the close steps for (the hosts mount the file again after them).
//   - Files Streaming residuals (N2, ER1-M2): a long text in the Code adapter, read a window at a time from a stand-in
//     hub's tickets by Range: a ticket that ran out (404) is read again from a fresh one at the same place, which is kept
//     for the next window, never window 1 again; a reader who scrolls while a window is read stays where they scrolled.
//   - Step 4d (`#15123` P1-N2, P2-N3): the real DeliverableView and surface, over the app's own `sync.ts` with its line
//     stood in for, read again with the same ids: one mint, the same `<video>`, one GET of a PDF's bytes, and a card
//     whose parent refreshes reads nothing again.

import { after, afterEach, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { evalInSession, wordsSaid } from "./browser.mjs";
import { requestPath, sendFile } from "./static-files-lib.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src");

// ------------------------------------------------------------------------------------------------ pure rules

const STUBS = {
  "../sync": "const read = () => Promise.reject(new Error('no line')); const send = () => ({ answer: Promise.reject(new Error('no line')) }); const status = () => null; const the = () => null;",
  "../attach/transfer": "const uploadFile = () => Promise.reject(new Error('no upload'));",
  "../files/threadFile": "const readKept = () => Promise.reject(new Error('no read')); const readWholeBlob = () => Promise.reject(new Error('no read'));",
  "../md/imageRef": "const SVG_MOST = 2 * 1024 * 1024;",
};
const [bridge, bytes, types, remint, model] = await loadMany(["deliverables/hubBridge", "deliverables/localBytes", "deliverables/fileTypes", "deliverables/adapters/remint", "deliverables/surfaceModel"], STUBS);

/** A line's status with one active way. */
const on = (kind, url) => ({ activeRouteKind: kind, activeRouteId: "r1", routes: [{ id: "r1", kind, url }] });

describe("P2-N4: streamOrigin names only this machine and the tailnet over TLS", () => {
  test("loopback: any scheme, ws turned http", () => {
    assert.equal(bridge.streamOrigin(on("local", "ws://127.0.0.1:7600/")), "http://127.0.0.1:7600");
    assert.equal(bridge.streamOrigin(on("local", "ws://localhost:7600/")), "http://localhost:7600");
    assert.equal(bridge.streamOrigin(on("local", "ws://[::1]:7600/")), "http://[::1]:7600");
    assert.equal(bridge.streamOrigin(on("custom", "wss://127.0.0.1:7600/")), "https://127.0.0.1:7600");
  });

  test("plain ws:// to another machine is end to end only: none, whatever the kind", () => {
    assert.equal(bridge.streamOrigin(on("custom", "ws://hub.example.com:7600/")), null);
    assert.equal(bridge.streamOrigin(on("tailscale", "ws://100.101.102.103:7600/")), null);
    assert.equal(bridge.streamOrigin(on("tailscale", "ws://box.tail1234.ts.net:7600/")), null);
    assert.equal(bridge.streamOrigin(on("custom", "ws://hub.tail/")), null);
  });

  test("a custom address off the tailnet (behind a proxy) is refused by the hub: none", () => {
    assert.equal(bridge.streamOrigin(on("custom", "wss://hub.example.com/")), null);
    assert.equal(bridge.streamOrigin(on("custom", "https://pill.example.org/feed")), null);
    // Near misses of the tailnet's names and range.
    assert.equal(bridge.streamOrigin(on("custom", "wss://ts.net.example.com/")), null);
    assert.equal(bridge.streamOrigin(on("custom", "wss://example.tailnet/")), null);
    assert.equal(bridge.streamOrigin(on("custom", "wss://100.128.0.1/")), null);
    assert.equal(bridge.streamOrigin(on("custom", "wss://100.63.255.255/")), null);
    assert.equal(bridge.streamOrigin(on("custom", "wss://10.0.0.5/")), null);
  });

  test("the tailnet over TLS: MagicDNS, .tail names, 100.64.0.0/10 and Tailscale's IPv6", () => {
    assert.equal(bridge.streamOrigin(on("tailscale", "wss://box.tail1234.ts.net/")), "https://box.tail1234.ts.net");
    assert.equal(bridge.streamOrigin(on("custom", "wss://hub.tail/")), "https://hub.tail");
    assert.equal(bridge.streamOrigin(on("custom", "wss://hub.tail./")), "https://hub.tail.");
    assert.equal(bridge.streamOrigin(on("tailscale", "wss://100.64.0.1:7600/")), "https://100.64.0.1:7600");
    assert.equal(bridge.streamOrigin(on("tailscale", "wss://100.127.255.254/")), "https://100.127.255.254");
    assert.equal(bridge.streamOrigin(on("tailscale", "wss://[fd7a:115c:a1e0::1]:7600/")), "https://[fd7a:115c:a1e0::1]:7600");
  });

  test("relay and the local network have no stream address; a page the hub serves keeps its own origin", () => {
    assert.equal(bridge.streamOrigin(on("relay", "relay:line")), null);
    assert.equal(bridge.streamOrigin(on("lan", "ws://192.168.1.20:7600/")), null);
    assert.equal(bridge.streamOrigin(null), null);
    assert.equal(bridge.streamOrigin(on("custom", "wss://hub.tail/"), "https://hub.tail"), "https://hub.tail");
    assert.equal(bridge.streamOrigin(on("custom", "wss://hub.example.com/"), "https://hub.example.com"), null, "still refused by the hub");
  });
});

describe("#18047: a direct line and a tailnet page stream by Range", () => {
  test("one line straight to the hub (no active way): its directHttpOrigin, when the hub would answer it", () => {
    assert.equal(bridge.streamOrigin({ directHttpOrigin: "https://hub.tail" }), "https://hub.tail");
    assert.equal(bridge.streamOrigin({ directHttpOrigin: "https://hub.tail" }, "https://hub.tail"), "https://hub.tail");
    assert.equal(bridge.streamOrigin({ directHttpOrigin: "http://127.0.0.1:7777" }), "http://127.0.0.1:7777");
    assert.equal(bridge.streamOrigin({ directHttpOrigin: "http://localhost:7600" }, "http://localhost:7600"), "http://localhost:7600");
    assert.equal(bridge.streamOrigin({ directHttpOrigin: "https://box.tail1234.ts.net" }), "https://box.tail1234.ts.net");
    assert.equal(bridge.streamOrigin({ directHttpOrigin: "https://100.64.0.1:7600" }), "https://100.64.0.1:7600");
    // The hub answers `/files/stream/…` at its root: a path the address carries (the demo's `/feed`) is the feed's own,
    // never a base (it once sent the stream to the app's page, `<!doctype html>`, instead of the file).
    assert.equal(bridge.streamOrigin({ directHttpOrigin: "http://127.0.0.1:7777/feed" }, "http://127.0.0.1:7777"), "http://127.0.0.1:7777");
    assert.equal(bridge.streamUrl("/files/stream/ab12", bridge.streamOrigin({ directHttpOrigin: "https://box.tail1234.ts.net/feed" })), "https://box.tail1234.ts.net/files/stream/ab12");
  });

  test("a direct line the hub would refuse a stream on stays over the line", () => {
    assert.equal(bridge.streamOrigin({ directHttpOrigin: "https://hub.example.com" }), null, "an owner's TLS name off the tailnet: file_stream.rs refuses that peer");
    assert.equal(bridge.streamOrigin({ directHttpOrigin: "https://hub.example.com" }, "https://hub.example.com"), null);
    assert.equal(bridge.streamOrigin({ directHttpOrigin: "http://hub.tail" }), null, "plain HTTP to another machine");
    assert.equal(bridge.streamOrigin({ directHttpOrigin: "http://192.168.1.20:7600" }), null);
    assert.equal(bridge.streamOrigin({ directHttpOrigin: "https://user:pw@hub.tail" }), null);
    assert.equal(bridge.streamOrigin({ directHttpOrigin: "file:///etc/passwd" }), null);
    assert.equal(bridge.streamOrigin({ directHttpOrigin: "not a url" }), null);
    assert.equal(bridge.streamOrigin({ directHttpOrigin: null }), null);
    assert.equal(bridge.streamOrigin({}), null);
    assert.equal(bridge.streamOrigin(undefined, "https://hub.tail"), null, "no status yet: nothing is guessed from the page");
  });

  test("a chosen way wins over directHttpOrigin: a relay still has no address", () => {
    assert.equal(bridge.streamOrigin({ ...on("relay", "relay:line"), directHttpOrigin: "https://hub.tail" }), null);
    assert.equal(bridge.streamOrigin({ ...on("custom", "wss://hub.example.com/"), directHttpOrigin: "https://hub.tail" }), null);
  });

  const lan = (more = []) => ({
    activeRouteKind: "lan",
    activeRouteId: "l",
    routes: [{ id: "l", kind: "lan", url: "ws://192.168.1.20:7600/" }, ...more],
    directHttpOrigin: null,
  });

  test("the local network chosen while the hub itself serves the page over the tailnet: the page's origin", () => {
    const status = lan([{ id: "t", kind: "custom", url: "wss://hub.tail/" }]);
    assert.equal(bridge.streamOrigin(status, "https://hub.tail"), "https://hub.tail");
    assert.equal(bridge.streamOrigin(lan([{ id: "t", kind: "tailscale", url: "wss://box.tail1234.ts.net/" }]), "https://box.tail1234.ts.net"), "https://box.tail1234.ts.net");
    assert.equal(bridge.streamOrigin(lan([{ id: "o", kind: "local", url: "ws://127.0.0.1:7600/" }]), "http://127.0.0.1:7600"), "http://127.0.0.1:7600");
  });

  test("the local network otherwise stays end to end: no address", () => {
    const status = lan([{ id: "t", kind: "custom", url: "wss://hub.tail/" }]);
    assert.equal(bridge.streamOrigin(status), null, "no page");
    assert.equal(bridge.streamOrigin(status, "https://other.tail"), null, "a tailnet page that is not one of this hub's ways");
    assert.equal(bridge.streamOrigin(lan(), "https://hub.tail"), null, "no way of the hub's on the page's host");
    assert.equal(bridge.streamOrigin(lan(), "http://192.168.1.20:7600"), null, "a page on the local network itself");
    assert.equal(bridge.streamOrigin(lan([{ id: "c", kind: "custom", url: "wss://hub.example.com/" }]), "https://hub.example.com"), null, "off the tailnet");
    assert.equal(bridge.streamOrigin(lan([{ id: "r", kind: "relay", url: "wss://hub.tail/" }]), "https://hub.tail"), null, "a relay's address proves nothing");
    assert.equal(bridge.streamOrigin(lan([{ id: "t", kind: "custom", url: "wss://hub.tail/" }]), "http://hub.tail"), null, "plain HTTP to the tailnet");
  });

  test("validStreamOrigin is the file_stream.rs allowed_peer rule", () => {
    assert.equal(bridge.validStreamOrigin("wss://hub.tail/feed"), "https://hub.tail");
    assert.equal(bridge.validStreamOrigin("ws://127.0.0.1:7600/"), "http://127.0.0.1:7600");
    assert.equal(bridge.validStreamOrigin("ws://hub.tail/"), null);
    assert.equal(bridge.validStreamOrigin("wss://10.0.0.5/"), null);
    assert.equal(bridge.validStreamOrigin(""), null);
    assert.equal(bridge.validStreamOrigin(null), null);
  });

  test("Step 4 P2-2: a way that is not (or not yet known to be) the hub's never vouches for the page's origin", () => {
    const way = (state) => lan([{ id: "t", kind: "custom", url: "wss://hub.tail/", ...(state === undefined ? {} : { state }) }]);
    for (const state of ["mismatch", "failed", "unverified"]) {
      assert.equal(bridge.streamOrigin(way(state), "https://hub.tail"), null, `a ${state} way owns nothing`);
    }
    for (const state of ["ok", "idle", "trying", "blocked", undefined]) {
      assert.equal(bridge.streamOrigin(way(state), "https://hub.tail"), "https://hub.tail", `a way ${state ?? "with no state"} is still the hub's`);
    }
    // Another way of the hub's on the page's origin still vouches when the first is disowned.
    const both = lan([
      { id: "a", kind: "custom", url: "wss://hub.tail/", state: "failed" },
      { id: "b", kind: "tailscale", url: "wss://hub.tail:443/feed", state: "ok" },
    ]);
    assert.equal(bridge.streamOrigin(both, "https://hub.tail"), "https://hub.tail");
    // A chosen tailnet way off TLS falls back to the page, under the same rule.
    const raced = (state) => ({ activeRouteKind: "tailscale", activeRouteId: "p", routes: [{ id: "p", kind: "tailscale", url: "ws://hub.tail/", state }] });
    assert.equal(bridge.streamOrigin(raced("unverified"), "https://hub.tail"), null);
    assert.equal(bridge.streamOrigin(raced("ok"), "https://hub.tail"), null, "ws://hub.tail is not https://hub.tail");
  });
});

describe("P2-N5: held bytes are typed blobs, never HTML", () => {
  test("heldType: the Blob's type, else the host's, else the name's; HTML, XML and unknown types are bytes", () => {
    assert.equal(types.heldType("image/png"), "image/png");
    assert.equal(types.heldType("", { name: "shot.PNG" }), "image/png");
    assert.equal(types.heldType("", { type: "video/mp4" }), "video/mp4");
    assert.equal(types.heldType("application/octet-stream", { name: "clip.mov" }), "video/quicktime");
    assert.equal(types.heldType("", { name: "report.pdf" }), "application/pdf");
    assert.equal(types.heldType("audio/mpeg; codecs=mp3"), "audio/mpeg");
    for (const bad of ["text/html", "TEXT/HTML; charset=utf-8", "application/xhtml+xml", "text/xml", "application/xml", "image/svg+xml", "application/javascript", "text/javascript", "multipart/x-mixed-replace"]) {
      assert.equal(types.heldType(bad), "application/octet-stream", bad);
      assert.equal(types.heldType("", { type: bad }), "application/octet-stream", `hint ${bad}`);
    }
    assert.equal(types.heldType("", { name: "page.html" }), "application/octet-stream");
    assert.equal(types.heldType("", { name: "page.xhtml" }), "application/octet-stream");
    assert.equal(types.heldType("", { name: "mystery.bin" }), "application/octet-stream");
    assert.equal(types.heldType(""), "application/octet-stream");
    // The Blob says HTML: that is what it is, whatever its name says.
    assert.equal(types.heldType("text/html", { name: "photo.png" }), "application/octet-stream");
  });

  test("holdLocalFile gives every blob: address a type, an untyped HTML file bytes, an SVG never blob:", async () => {
    const html = "<!doctype html><script>alert(1)</script>";
    const cases = [
      [new Blob([html]), { name: "photo.png" }, "image/png"],
      [new Blob([html]), { name: "clip.mp4" }, "video/mp4"],
      [new Blob([html]), { name: "page.html" }, "application/octet-stream"],
      [new Blob([html]), {}, "application/octet-stream"],
      [new Blob([html], { type: "text/html" }), { name: "page.png" }, "application/octet-stream"],
      [new Blob(["%PDF-1.7"]), { name: "a.pdf" }, "application/pdf"],
      [new Blob([new Uint8Array([1, 2, 3])], { type: "image/webp" }), {}, "image/webp"],
    ];
    for (const [blob, hint, want] of cases) {
      const url = bytes.holdLocalFile(blob, hint);
      assert.match(url, /^blob:/);
      const held = bytes.localFileOf(url);
      assert.ok(held, "held");
      assert.equal(held.type, want, `${JSON.stringify(hint)} ${blob.type}`);
      assert.equal(held.size, blob.size, "the same bytes");
      assert.equal(await held.text(), await blob.text());
      bytes.dropLocalFile(url);
      assert.equal(bytes.localFileOf(url), null);
    }
    const svg = bytes.holdLocalFile(new Blob(["<svg/>"]), { name: "a.svg" });
    assert.match(svg, /^local:svg-\d+$/);
    bytes.dropLocalFile(svg);
  });
});

describe("P1-N1: the re-mint rules", () => {
  test("only a network error or a 404/410 may be a ticket that ran out", () => {
    assert.equal(remint.mediaErrorRemints(2), true);
    for (const c of [1, 3, 4, undefined, null]) assert.equal(remint.mediaErrorRemints(c), false, String(c));
    assert.equal(remint.statusRemints(404), true);
    assert.equal(remint.statusRemints(410), true);
    for (const s of [200, 401, 403, 500, 502]) assert.equal(remint.statusRemints(s), false, String(s));
    assert.equal(remint.isTicketAddress("https://hub.tail/files/stream/tkt_1"), true);
    for (const u of ["blob:https://x/1", "data:video/mp4;base64,AA", "local:svg-1", "", null]) assert.equal(remint.isTicketAddress(u), false, String(u));
  });

  test("the guard says yes once per view, and a new address in the same view leaves it spent", () => {
    const g = remint.remintGuard();
    const v1 = remint.viewKey({ id: "del_1" }, { id: "rev_1" });
    assert.equal(g.take(v1), true);
    assert.equal(g.take(v1), false);
    assert.equal(g.take(remint.viewKey({ id: "del_1" }, { id: "rev_1" })), false, "the same view by value");
    const v2 = remint.viewKey({ id: "del_1" }, { id: "rev_2" });
    assert.equal(g.take(v2), true, "another revision is another view");
    assert.equal(remint.viewKey({ id: "file:n:/a" }, null), "file:n:/a|");
  });

  test("one address's re-mint is shared: asked for once, waited on in flight, read from once landed, forgotten if it gave nothing", async () => {
    const shared = remint.sharedRemint();
    assert.equal(shared.of("/s/1"), null, "none asked for yet");
    let land;
    let mints = 0;
    const mint = () => (mints++, new Promise((r) => (land = r)));
    const first = shared.ask("/s/1", mint);
    assert.equal(shared.of("/s/1"), first, "in flight: whoever is refused second waits on it");
    assert.equal(shared.ask("/s/1", mint), first);
    assert.equal(shared.of("/s/2"), null, "another address's is its own");
    await Promise.resolve();
    land("/s/2");
    assert.equal(await first, "/s/2");
    assert.equal(await shared.of("/s/1"), "/s/2", "landed: still the address to read from");
    assert.equal(mints, 1);
    for (const nothing of [async () => null, async () => "/s/2", async () => Promise.reject(new Error("offline")), () => { throw new Error("no host"); }]) {
      assert.equal(await shared.ask("/s/2", nothing), null);
      assert.equal(shared.of("/s/2"), null, "forgotten: the guard says whether another is asked for");
    }
  });

  test("Step 4 P2-3: a fresh address that played re-arms the guard for its view; one that never loads does not", () => {
    const g = remint.remintGuard();
    const v1 = remint.viewKey({ id: "del_1" }, { id: "rev_1" });
    const v2 = remint.viewKey({ id: "del_1" }, { id: "rev_2" });
    assert.equal(g.take(v1), true, "the first ticket ran out");
    assert.equal(g.take(v1), false, "an error before the fresh address loaded: no second re-mint");
    g.reset(v2);
    assert.equal(g.spent(v1), true, "another view's reset leaves this one spent");
    g.reset(v1);
    assert.equal(g.spent(v1), false, "loaded: armed again");
    assert.equal(g.take(v1), true, "a second ticket that ran out later is minted again");
    assert.equal(g.take(v1), false, "and again only once until it loads");
  });

  test("#18969 R2-P2-1: however often it is armed again, a view is minted at most REMINT_MOST (3) times", () => {
    assert.equal(remint.REMINT_MOST, 3);
    const g = remint.remintGuard();
    const v1 = remint.viewKey({ id: "del_1" }, { id: "rev_1" });
    for (let i = 0; i < 3; i++) {
      assert.equal(g.take(v1), true, `re-mint ${i + 1}`);
      g.reset(v1);
    }
    assert.equal(g.take(v1), false, "a fourth, though armed again: the cap");
    assert.equal(g.spent(v1), true);
    const v2 = remint.viewKey({ id: "del_1" }, { id: "rev_2" });
    assert.equal(g.take(v2), true, "another view counts afresh");
    assert.equal(g.spent(v1), false, "the guard follows the view shown");
  });

  test("#19143 P2-1: the cap counts only fast failures in a row; an address that lived past the idle TTL starts it again", () => {
    const g = remint.remintGuard();
    const v1 = remint.viewKey({ id: "del_1" }, { id: "rev_1" });
    for (let i = 0; i < 3; i++) {
      assert.equal(g.take(v1, true), true, `fast re-mint ${i + 1}`);
      g.reset(v1);
    }
    assert.equal(g.take(v1, true), false, "a fourth fast one: the cap");
    assert.equal(g.take(v1, false), true, "one that failed after the idle TTL: the count starts again");
    g.reset(v1);
    assert.equal(g.take(v1, true), true);
    g.reset(v1);
    assert.equal(g.take(v1, true), true);
    g.reset(v1);
    assert.equal(g.take(v1, true), false, "three fast in a row again: the cap");
    const h = remint.remintGuard();
    assert.equal(h.take(v1, false), true);
    assert.equal(h.take(v1, false), false, "never armed again: a late failure is still refused");
  });

  test("#18969 R2-P2-1: a fresh address proves itself by playing past its resume point, or by outliving the idle TTL loaded, never by loading alone", () => {
    const p = (o) => remint.remintRearms({ at: 10, time: 10, loaded: false, ageMs: 0, ...o });
    assert.equal(remint.TICKET_IDLE_MS, 120_000, "the hub's idle time-to-live");
    assert.equal(p({ loaded: true }), false, "loaded at the resume point: not proven");
    assert.equal(p({ loaded: true, time: 11 }), false, "a second on: not yet");
    assert.equal(p({ time: 11.01 }), true, "past the resume point by more than a second");
    assert.equal(p({ loaded: true, ageMs: 119_999 }), false, "loaded, but younger than the TTL");
    assert.equal(p({ loaded: true, ageMs: 120_000 }), true, "loaded and as old as the TTL: its ticket may have run out idle");
    assert.equal(p({ loaded: false, ageMs: 600_000 }), false, "old but never loaded: never proven");
  });
});

describe("P2-N1: which moves run the close steps", () => {
  test("every move but Expand and back, and Expanded and Compare turned into each other (#59658)", () => {
    const closes = [
      ["panel", "compare"],
      ["compare", "panel"],
      ["mobile", "compare"],
      ["compare", "mobile"],
      ["inline", "fullpage"],
      ["inline", "panel"],
      ["fullpage", "inline"],
    ];
    for (const [a, b] of closes) assert.equal(model.placementCloses(a, b), true, `${a} -> ${b}`);
    for (const [a, b] of [
      ["panel", "fullpage"],
      ["fullpage", "panel"],
      ["panel", "mobile"],
      ["mobile", "panel"],
      ["fullpage", "mobile"],
      ["mobile", "fullpage"],
      ["fullpage", "compare"],
      ["compare", "fullpage"],
      ["panel", "panel"],
      ["mobile", "mobile"],
    ])
      assert.equal(model.placementCloses(a, b), false, `${a} -> ${b}`);
  });
});

// ------------------------------------------------------------------------------------------------ in Chrome

/** A headless Chrome on one page, spoken to over its debugging protocol. */
async function openChrome(url) {
  const chrome = process.env.CHROME;
  if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");
  const profile = await mkdtemp(join(tmpdir(), "pill-chrome-"));
  const proc = spawn(chrome, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--autoplay-policy=no-user-gesture-required", "--window-size=1200,900", ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  const wsUrl = await new Promise((res, rej) => {
    let text = "";
    proc.stderr.on("data", (d) => {
      text += d;
      const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
      if (m) res(m[1]);
    });
    proc.on("exit", (c) => rej(new Error(`the browser stopped (${c})`)));
  });
  const ws = new WebSocket(wsUrl);
  await new Promise((r) => (ws.onopen = r));
  let n = 0;
  const waiting = new Map();
  const said = [];
  const hear = wordsSaid(said, { consoleErrors: true });
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    hear(m);
    const w = waiting.get(m.id);
    if (!w) return;
    waiting.delete(m.id);
    m.error ? w.reject(new Error(m.error.message)) : w.resolve(m.result);
  };
  const send = (method, params = {}, sessionId) =>
    new Promise((resolve, reject) => {
      const id = ++n;
      waiting.set(id, { resolve, reject });
      ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
    });
  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  await send("Runtime.enable", {}, sessionId);
  await send("Page.enable", {}, sessionId);
  await send("Page.navigate", { url }, sessionId);
  /** `gesture`: as if the person had just pressed or clicked (full screen asks for that). */
  // The page's own exception keeps its details; a promise is held by the page till it settles (evalInSession).
  const run = (expression, { gesture = false } = {}) => evalInSession(send, sessionId, expression, { userGesture: gesture });
  const until = async (expression, ms = 15_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expression}\nthe page said: ${said.join("\n") || "(nothing)"}`);
      await new Promise((r) => setTimeout(r, 50));
    }
  };
  const close = async () => {
    ws.close();
    proc.kill("SIGKILL");
    await new Promise((r) => setTimeout(r, 200));
    await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }).catch(() => {});
  };
  return { run, until, close, said };
}

const ENTRY = `import { render } from "@solidjs/web";
import { createSignal } from "solid-js";
import { videoAdapter } from ${JSON.stringify(resolve(SRC, "deliverables/adapters/MediaAdapter.tsx"))};
import { pdfAdapter } from ${JSON.stringify(resolve(SRC, "deliverables/adapters/PdfAdapter.tsx"))};
import { DeliverableHostContext } from ${JSON.stringify(resolve(SRC, "deliverables/hostContext.ts"))};
import { dropLocalFile, holdLocalRange } from ${JSON.stringify(resolve(SRC, "deliverables/localBytes.ts"))};
import { RelayRangeSource } from ${JSON.stringify(resolve(SRC, "files/relayRange.ts"))};
import { sharedPdfBytes } from ${JSON.stringify(resolve(SRC, "deliverables/pdf/pdfEditController.ts"))};

/** Every address the page's code fetches, one refused before it leaves the page (\`local:\`) counted too. */
const fetched: string[] = [];
const pageFetch = window.fetch.bind(window);
window.fetch = (input: any, init?: any) => {
  fetched.push(typeof input === "string" ? input : (input.url ?? String(input)));
  return pageFetch(input, init);
};
/** A file held here as one read by range over pill.link is: \`asked\` counts the blocks read of it, \`whole\` its reads whole. */
async function overRelay(path: string) {
  const bytes = new Uint8Array(await (await pageFetch(path)).arrayBuffer());
  const log = { asked: 0, whole: 0 };
  const range = new RelayRangeSource(async (from: number, n: number) => (log.asked++, { bytes: bytes.slice(from, from + n), size: bytes.length }));
  const readAll = range.readAll.bind(range);
  range.readAll = (...a: any[]) => (log.whole++, (readAll as any)(...a));
  return { log, url: holdLocalRange(range, () => range.close()) };
}

const rev = (id: string, seq: number) => ({ id, deliverable: "del_t", seq, state: "committed", parents: [], actor: { kind: "hub" }, created_at: 0, byte_size: 1000 });

/**
 * Mounts one adapter under a host that re-mints as DeliverableView does: the fresh address is set as the adapter's
 * fileUrl before it is handed back, \`opts.remintDelay\` (10ms) after it is asked. \`opts.moved\`: the fresh address
 * instead, the adapter told of it well before the host's answer (\`first: "the view"\`) or well after. Every fresh address is the same kind as the first (\`/hang/…\` never answers,
 * \`/gone/…\` is 404 for good, \`/err/…\` is 500).
 */
function mount(kind: "video" | "pdf", first: string, opts: { remintDelay?: number; placement?: "compare"; moved?: { url: string; first: "the view" | "the reader" }; notes?: any[]; selected?: string; compareWith?: string } = {}) {
  const [url, setUrl] = createSignal(first);
  const [selected, setSelected] = createSignal<string | null>(opts.selected ?? null);
  const [revision, setRevision] = createSignal<any>(rev("rev_1", 1));
  const log = { remints: 0 };
  const base = first.replace(/\\d+$/, "");
  const host: any = {
    toolsMount: () => null,
    saveSink: null,
    remintFileUrl: async () => {
      await new Promise((r) => setTimeout(r, opts.remintDelay ?? 10));
      log.remints += 1;
      if (opts.moved) {
        const { url: to, first } = opts.moved;
        if (first === "the view") {
          setUrl(to);
          await new Promise((r) => setTimeout(r, 100));
        } else setTimeout(() => setUrl(to), 100);
        return to;
      }
      const next = base + (log.remints + 1);
      setUrl(next);
      return next;
    },
  };
  const A: any = kind === "video" ? videoAdapter.Component : pdfAdapter.Component;
  const el = document.createElement("div");
  el.style.cssText = "width:900px;height:600px;position:relative";
  document.body.append(el);
  const deliverable = { id: "del_t", name: kind === "video" ? "clip.mp4" : "paper.pdf", media_type: kind === "video" ? "video/mp4" : "application/pdf", source: { kind: "artifact", attachment: "att_1" }, scope: "owner", revision_count: 1, archived: false, created_at: 0, updated_at: 0, created_by: { kind: "hub" }, rev: 0, created_rev: 0 };
  const dispose = render(
    () => (
      <DeliverableHostContext value={host}>
        <A
          deliverable={deliverable}
          revision={revision()}
          fileUrl={url()}
          placement={opts.placement ?? "fullpage"}
          theme="light"
          dimPaper={false}
          readOnly={false}
          notes={opts.notes ?? []}
          selectedNoteId={selected()}
          activeSelection={null}
          compareWith={opts.compareWith ? { revision: rev("rev_0", 0) as any, fileUrl: opts.compareWith } : null}
          onSelectAnchor={() => {}}
          onNoteSelect={() => {}}
          onSaveStateChange={() => {}}
        />
      </DeliverableHostContext>
    ),
    el,
  );
  return {
    log,
    url,
    el,
    setUrl,
    setSelected,
    nextRevision: () => setRevision(rev("rev_2", 2)),
    dispose: () => {
      dispose();
      el.remove();
    },
  };
}

(window as any).__t = { mount, overRelay, dropLocalFile, fetched, pdfBytes: sharedPdfBytes };
(window as any).__ready = true;
`;

const PAGE_HELPERS = `
  window.__sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  window.__media = (t) => t.el.querySelector("video, audio");
  /** A media error as the element would raise it: its \`error.code\`, then the event. */
  window.__fail = (t, code) => {
    const m = window.__media(t);
    if (!m) return false;
    Object.defineProperty(m, "error", { configurable: true, get: () => ({ code, message: "" }) });
    m.dispatchEvent(new Event("error"));
    return true;
  };
  /** The player loaded and played on to \`s\` seconds: its position (kept settable), then the events it raises. */
  window.__played = (t, s) => {
    const m = window.__media(t);
    if (!m) return false;
    let at = s;
    Object.defineProperty(m, "currentTime", { configurable: true, get: () => at, set: (v) => void (at = v) });
    m.dispatchEvent(new Event("loadeddata"));
    m.dispatchEvent(new Event("timeupdate"));
    return true;
  };
  /** A tool's name: an icon's is its label, a word's its own text. */
  window.__tool = (b) => b.getAttribute("aria-label") || b.textContent.trim();
  /** The play state the view shows: a recording's Play or Pause tool; a video's (Video.js draws its button) as its \`data-playing\`. */
  window.__label = (t) => {
    const tool = [...t.el.querySelectorAll("button.dla-tool")].map(window.__tool).find((l) => l === "Play" || l === "Pause");
    if (tool) return tool;
    const v = t.el.querySelector(".dla-media-v");
    return v ? (v.hasAttribute("data-playing") ? "Pause" : "Play") : null;
  };
  window.__state = (t) => {
    const m = window.__media(t);
    const tool = (label) => [...t.el.querySelectorAll("button.dla-tool")].find((b) => window.__tool(b) === label);
    return {
      remints: t.log.remints,
      src: m ? m.getAttribute("src") || m.src || "" : null,
      notice: t.el.querySelector(".dla-notice-t")?.textContent ?? null,
      // \`#19158\`: no In or Out buttons; the marks are said on the player's root.
      markIn: String(!!t.el.querySelector(".dla-media")?.hasAttribute("data-mark-in")),
      markOut: String(!!t.el.querySelector(".dla-media")?.hasAttribute("data-mark-out")),
      tools: [...t.el.querySelectorAll("button.dla-tool")].map(window.__tool),
    };
  };
  window.__press = (t, label) => {
    const b = [...t.el.querySelectorAll("button.dla-tool")].find((x) => window.__tool(x) === label);
    if (!b) return false;
    b.click();
    return true;
  };
  true;
`;

/** A ~4.9 MB log, numbered lines with a three-byte dash: past TEXT_MOST, so it is read a window at a time. */
const LOG = Buffer.from(Array.from({ length: 100_000 }, (_, i) => `line ${String(i).padStart(6, "0")} — a step of the build, said in words\n`).join(""), "utf8");

/**
 * Test films made by ffmpeg where there is one (WebM, VP8, 1.2s, fading in from black over its first second, its length
 * in its header): served at `/film/<name>` by Range, so the tests below test the player and never a recording. In a
 * busy sandbox the page's own MediaRecorder gave films of a tenth of a second, or none. Without ffmpeg, the page
 * records them (the fallback, checked and recorded again where it falls short).
 */
const FILMS = new Map();
function ffmpegFilm(w, h, seconds = 1.2) {
  const dir = mkdtempSync(join(tmpdir(), "pill-dl4c-film-"));
  const file = join(dir, "film.webm");
  try {
    const src = `color=c=0x285aa0:s=${w}x${h}:r=30:d=${seconds}`;
    const r = spawnSync("ffmpeg", ["-y", "-loglevel", "error", "-f", "lavfi", "-i", src, "-vf", "drawbox=x=iw/10:y=ih*0.45:w=iw/3:h=ih/8:color=white:t=fill,fade=t=in:st=0:d=1,format=yuv420p", "-c:v", "libvpx", "-b:v", "500k", "-deadline", "realtime", "-cpu-used", "8", file], { timeout: 60_000 });
    return r.status === 0 ? readFileSync(file) : null;
  } catch {
    return null;
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}
/** Answers a read of a film, a part at a time when a Range is asked, as the hub's stream does. */
function serveFilm(req, res, bytes, type = "video/webm") {
  const m = /^bytes=(\d+)-(\d*)$/.exec(req.headers.range ?? "");
  if (!m) return void res.writeHead(200, { "content-type": type, "accept-ranges": "bytes", "content-length": String(bytes.length) }).end(bytes);
  const from = Number(m[1]);
  if (from >= bytes.length) return void res.writeHead(416, { "content-range": `bytes */${bytes.length}` }).end();
  const to = m[2] ? Math.min(Number(m[2]), bytes.length - 1) : bytes.length - 1;
  res.writeHead(206, { "content-type": type, "accept-ranges": "bytes", "content-range": `bytes ${from}-${to}/${bytes.length}`, "content-length": String(to - from + 1) }).end(bytes.subarray(from, to + 1));
}

/** A web page past what is read whole as text (`safety.ts` `TEXT_MOST`, 4 MiB): its Preview streams, with Cancel. */
const LARGE_PAGE = Buffer.from(`<!doctype html><title>Setup labels</title><h1>Setup labels</h1><!--${"x".repeat(5 << 20)}-->`);
/** `held`: a read of it whole stops part way. */
const largePage = { held: false };

/** A small PDF of one page, as a stand-in hub serves it. */
const PDF = "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n";

/**
 * A PDF of six pages, each saying its number after 600 KB of its own (more than pdf.js asks for at a time), its page
 * tree at the end: a page not turned to yet is not read yet.
 */
const LONG_PDF = (() => {
  const parts = [];
  const at = [];
  let size = 0;
  const put = (text) => {
    parts.push(text);
    size += text.length;
  };
  const obj = (n, body) => {
    at[n] = size;
    put(`${n} 0 obj\n${body}\nendobj\n`);
  };
  const N = 6;
  put("%PDF-1.4\n");
  for (let i = 0; i < N; i++) {
    const text = `${" ".repeat(600_000)}\nBT /F1 24 Tf 20 100 Td (Page ${i + 1}) Tj ET`;
    obj(10 + i, `<</Length ${text.length}>>stream\n${text}\nendstream`);
  }
  obj(1, "<</Type/Catalog/Pages 2 0 R>>");
  obj(2, `<</Type/Pages/Kids[${Array.from({ length: N }, (_, i) => `${4 + i} 0 R`).join(" ")}]/Count ${N}>>`);
  obj(3, "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>");
  for (let i = 0; i < N; i++) obj(4 + i, `<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]/Resources<</Font<</F1 3 0 R>>>>/Contents ${10 + i} 0 R>>`);
  const xref = size;
  put(`xref\n0 ${N + 10}\n0000000000 65535 f \n`);
  for (let n = 1; n < N + 10; n++) put(`${String(at[n]).padStart(10, "0")} 00000 n \n`);
  put(`trailer<</Size ${N + 10}/Root 1 0 R>>\nstartxref\n${xref}\n%%EOF\n`);
  return Buffer.from(parts.join(""), "latin1");
})();

/**
 * A page built by Vite as the app builds it (`files`: its entry and neighbours, written inside the app so their imports
 * resolve from its node_modules), served by a stand-in hub (`/hang/…` never answers, `/gone/…` is 404, `/err/…` is 500,
 * `/pdf/…` is a PDF), and opened in headless Chrome. `hits`: every path asked for.
 */
/**
 * A page built from `files` and served here. `block`: paths answered 404 (a chunk that can't be read, as when the app's
 * newer build replaced it), for the fallback a failed import leaves.
 */
async function harness(files, plugins = [], { block = null } = {}) {
  const { build } = await import("vite");
  const solid = (await import("@solidjs/vite-plugin")).default;
  const srcDir = mkdtempSync(join(here, ".dl4c-src-"));
  const outDir = mkdtempSync(join(tmpdir(), "pill-dl4c-out-"));
  const hits = [];
  const hung = new Set();
  /** `/log/<ticket>`: a long log read by Range; a ticket in `expired` answers 404 (it ran out); `hold` keeps one read. */
  const log = { reads: [], expired: new Set(), hold: false, held: [] };
  /** `/long/<ticket>`: `LONG_PDF` read by Range; a ticket in `longGone` answers 404 (it ran out). */
  const longGone = new Set();
  let server;
  let page;
  const close = async () => {
    await page?.close();
    for (const res of hung) res.destroy();
    await new Promise((r) => (server ? server.close(() => r()) : r()));
    for (const dir of [srcDir, outDir]) if (existsSync(dir)) rmSync(dir, { recursive: true, force: true });
  };
  try {
    for (const [name, text] of Object.entries(files)) writeFileSync(join(srcDir, name), text);
    writeFileSync(join(srcDir, "index.html"), '<!doctype html><html><head><meta charset="utf-8"></head><body><script type="module" src="./entry.tsx"></script></body></html>\n');
    await build({
      configFile: false,
      root: srcDir,
      logLevel: "warn",
      plugins: [...plugins, solid()],
      define: { __PILL_APP_VERSION__: JSON.stringify("") },
      resolve: { alias: SYNC_ALIAS },
      worker: { format: "es" },
      build: { outDir, emptyOutDir: true, target: "es2022", sourcemap: false, minify: false },
    });
    server = createServer((req, res) => {
      const path = requestPath(req, res);
      if (path === null) return;
      hits.push(path);
      if (path.startsWith("/hang/")) {
        // A stream that never answers: only the errors the test raises reach the element.
        hung.add(res);
        res.on("close", () => hung.delete(res));
        return;
      }
      if (path.startsWith("/gone/")) return void res.writeHead(404, { "content-type": "text/plain" }).end("no such ticket");
      if (path.startsWith("/err/")) return void res.writeHead(500, { "content-type": "text/plain" }).end("broken");
      if (path.startsWith("/pdf/")) return void res.writeHead(200, { "content-type": "application/pdf" }).end(PDF);
      if (path.startsWith("/long/")) return void (longGone.has(path) ? res.writeHead(404, { "content-type": "text/plain" }).end("no such ticket") : serveFilm(req, res, LONG_PDF, "application/pdf"));
      if (path.startsWith("/film/")) {
        const bytes = FILMS.get(path.slice(6));
        return void (bytes ? serveFilm(req, res, bytes) : res.writeHead(404).end());
      }
      if (path.startsWith("/large-page/")) {
        if (!largePage.held || req.headers.range) return void serveFilm(req, res, LARGE_PAGE, "text/html");
        // Part of it, then no more: its bar stands with Cancel until the reader presses it.
        res.writeHead(200, { "content-type": "text/html", "content-length": String(LARGE_PAGE.length) });
        return void res.write(LARGE_PAGE.subarray(0, 1 << 20));
      }
      if (path.startsWith("/log/")) {
        const range = req.headers.range ?? null;
        const ticket = path.slice(5);
        const status = log.expired.has(ticket) ? 404 : range ? 206 : 200;
        log.reads.push({ ticket, range, status });
        if (status === 404) return void res.writeHead(404, { "content-type": "text/plain" }).end("no such ticket");
        const answer = () => {
          const m = /^bytes=(\d+)-(\d+)$/.exec(range ?? "");
          if (!m) return void res.writeHead(200, { "content-type": "text/plain", "content-length": String(LOG.length) }).end(LOG);
          const from = Number(m[1]);
          if (from >= LOG.length) return void res.writeHead(416, { "content-range": `bytes */${LOG.length}` }).end();
          const to = Math.min(Number(m[2]), LOG.length - 1);
          res.writeHead(206, { "content-type": "text/plain", "content-range": `bytes ${from}-${to}/${LOG.length}`, "content-length": String(to - from + 1) }).end(LOG.subarray(from, to + 1));
        };
        if (log.hold && range) {
          log.hold = false;
          log.held.push(answer);
          return;
        }
        return void answer();
      }
      if (block?.test(path)) return void res.writeHead(404, { "content-type": "text/plain" }).end("gone");
      sendFile(res, outDir, path);
    });
    await new Promise((r) => server.listen(0, "127.0.0.1", r));
    page = await openChrome(`http://127.0.0.1:${server.address().port}/`);
    await page.until("window.__ready === true", 30_000);
    await page.run(PAGE_HELPERS);
  } catch (e) {
    await close();
    throw e;
  }
  /** Lets go of every stream left waiting (its player gone), so none holds a connection the next test needs. */
  const release = () => {
    for (const res of hung) res.destroy();
  };
  /** Answers the reads `log.hold` kept waiting. */
  const releaseLog = () => {
    for (const answer of log.held.splice(0)) answer();
  };
  return { page, hits, release, close, log, releaseLog, longGone };
}

describe("P1-N1: the adapters in Chrome", () => {
  let page;
  let h;
  /** Requests the stand-in hub had, by path. */
  let hits = [];

  before(async () => {
    h = await harness({ "entry.tsx": ENTRY });
    ({ page, hits } = h);
  });
  afterEach(() => h?.release());
  after(() => h?.close());

  test("#20060: a silent re-mint never opens the player's error dialog nor takes focus, and keeps speed and sound", async () => {
    // Watched the whole way, not only once the fresh player is up (#20466 m1): the mint is held 400ms, and the dialog's
    // \`data-open\` and every focus moving into the view are recorded from before the failure. Without the
    // \`stopImmediatePropagation\` the dialog opens in that window (the receipt's negative run removes it and sees this fail).
    const out = await page.run(`(async () => {
      const t = __t.mount("video", "/hang/e1", { remintDelay: 400 });
      // Focus elsewhere on the page (as on Notes), before anything fails.
      const elsewhere = document.createElement("button");
      elsewhere.textContent = "Notes";
      document.body.append(elsewhere);
      elsewhere.focus();
      const dialog = () => t.el.querySelector("video-skin")?.shadowRoot?.querySelector("media-error-dialog") ?? null;
      for (let i = 0; i < 200 && !dialog(); i++) await __sleep(50);
      const d = dialog();
      const had = !!d;
      const openedBefore = d?.hasAttribute("data-open") ?? null;
      const seen = { opened: 0, focusIn: 0 };
      const mo = new MutationObserver(() => void (d.hasAttribute("data-open") && (seen.opened += 1)));
      if (d) mo.observe(d, { attributes: true, attributeFilter: ["data-open"] });
      const onFocusIn = (e) => void (e.composedPath().includes(t.el) && (seen.focusIn += 1));
      document.addEventListener("focusin", onFocusIn, true);
      const old = __media(t);
      old.playbackRate = 1.5;
      old.muted = true;
      old.volume = 0.3;
      __fail(t, 2);
      // Mid-flight: the mint is still out, the old player holds the error. Long enough for the skin to have drawn an
      // open dialog (its store and its element update within a frame or two).
      await __sleep(200);
      const mid = {
        remints: t.log.remints,
        same: __media(t) === old,
        open: d?.hasAttribute("data-open") ?? null,
        focusKept: document.activeElement === elsewhere,
      };
      await __sleep(600);
      const fresh = __media(t);
      mo.disconnect();
      document.removeEventListener("focusin", onFocusIn, true);
      const out = {
        had,
        openedBefore,
        mid,
        seen,
        replaced: old !== fresh,
        remints: t.log.remints,
        notice: t.el.querySelector(".dla-notice-t")?.textContent ?? null,
        open: dialog()?.hasAttribute("data-open") ?? null,
        focusKept: document.activeElement === elsewhere,
        kept: { rate: fresh.playbackRate, muted: fresh.muted, volume: Math.round(fresh.volume * 10) / 10 },
      };
      elsewhere.remove();
      t.dispose();
      return out;
    })()`);
    assert.equal(out.had, true, "the skin is drawn, its error dialog in it");
    assert.equal(out.openedBefore, false, "the dialog starts closed");
    assert.deepEqual(out.mid, { remints: 0, same: true, open: false, focusKept: true }, "mid-flight (the mint still out): the dialog closed, focus where it was");
    assert.deepEqual(out.seen, { opened: 0, focusIn: 0 }, "the dialog never opened, nor did focus move into the player, at any moment");
    assert.equal(out.replaced, true, "a fresh player");
    assert.equal(out.remints, 1);
    assert.equal(out.notice, null);
    assert.equal(out.open, false, "the player's error dialog never opens for an error mended here");
    assert.equal(out.focusKept, true, "focus stays where it was");
    assert.deepEqual(out.kept, { rate: 1.5, muted: true, volume: 0.3 }, "speed and sound carried to the fresh player");
  });

  test("a network error that persists: one re-mint to a fresh address, then the notice", async () => {
    const out = await page.run(`(async () => {
      const t = __t.mount("video", "/hang/v1");
      await __sleep(100);
      const start = __state(t);
      __fail(t, 2);
      await __sleep(300);
      const once = __state(t);
      __fail(t, 2);
      await __sleep(300);
      const twice = __state(t);
      // Nothing more happens by itself: no loop.
      await __sleep(800);
      const later = __state(t);
      t.dispose();
      return { start, once, twice, later };
    })()`);
    assert.equal(out.start.remints, 0);
    assert.equal(out.start.notice, null);
    assert.equal(out.once.remints, 1, "re-minted once");
    assert.match(out.once.src, /\/hang\/v2$/, "playing the fresh address");
    assert.equal(out.once.notice, null, "still the player");
    assert.equal(out.twice.remints, 1, "the fresh address's error is not minted again");
    assert.equal(out.twice.notice, "This video can’t be played here");
    assert.equal(out.later.remints, 1);
    assert.equal(out.later.notice, "This video can’t be played here");
  });

  for (const loaded of ["loadeddata", "canplay"]) {
    test(`#18969 R2-P2-1: load (${loaded}) -> fail -> load -> fail at the resume point: one re-mint, then the notice`, async () => {
      const out = await page.run(`(async () => {
        const t = __t.mount("video", "/hang/v1");
        await __sleep(100);
        // The first address loads, then its ticket runs out.
        __media(t).dispatchEvent(new Event(${JSON.stringify(loaded)}));
        __fail(t, 2);
        await __sleep(300);
        const once = __state(t);
        // The fresh address decodes its start (it loads), but the next part can't be read: the same error at the same point.
        __media(t).dispatchEvent(new Event(${JSON.stringify(loaded)}));
        __fail(t, 2);
        await __sleep(300);
        const again = __state(t);
        await __sleep(500);
        const later = __state(t);
        t.dispose();
        return { once, again, later };
      })()`);
      assert.equal(out.once.remints, 1);
      assert.equal(out.once.notice, null);
      assert.equal(out.again.remints, 1, "loading alone never re-arms: not minted again at the same point");
      assert.equal(out.again.notice, "This video can’t be played here");
      assert.equal(out.later.remints, 1, "no loop");
    });
  }

  test("#18969 R2-P2-1: a fresh address that played on past its resume point is minted again, at most 3 times a view", async () => {
    const out = await page.run(`(async () => {
      const t = __t.mount("video", "/hang/v1");
      await __sleep(100);
      __fail(t, 2);
      await __sleep(300);
      const steps = [__state(t)];
      // Each fresh address loads and plays on well past where it resumed, then its own ticket runs out.
      for (const s of [5, 20, 40]) {
        __played(t, s);
        __fail(t, 2);
        await __sleep(300);
        steps.push(__state(t));
      }
      await __sleep(500);
      steps.push(__state(t));
      t.dispose();
      return steps;
    })()`);
    assert.deepEqual(out.map((s) => s.remints), [1, 2, 3, 3, 3], "re-armed by playing on; the cap stops the fourth");
    assert.match(out[2].src, /\/hang\/v4$/, "playing the third fresh address");
    assert.equal(out[2].notice, null, "still the player after the third");
    assert.equal(out[3].notice, "This video can’t be played here", "past the cap: the notice");
  });

  test("#19143 P2-1: spaced expiries (each address lived past the idle TTL, playing on) all re-mint, past the fast-loop cap", async () => {
    const out = await page.run(`(async () => {
      const real = Date.now;
      let off = 0;
      Date.now = () => real() + off;
      try {
        const t = __t.mount("video", "/hang/v1");
        await __sleep(100);
        const steps = [];
        for (let i = 1; i <= 5; i++) {
          // Each address plays on, then outlives its ticket's idle two minutes and runs out.
          __played(t, i * 30);
          off += 121_000;
          __fail(t, 2);
          await __sleep(300);
          steps.push(__state(t));
        }
        t.dispose();
        return steps;
      } finally {
        Date.now = real;
      }
    })()`);
    assert.deepEqual(out.map((s) => s.remints), [1, 2, 3, 4, 5], "every spaced expiry re-minted");
    assert.ok(out.every((s) => s.notice === null), "never the notice");
    assert.match(out[4].src, /\/hang\/v6$/, "playing the fifth fresh address");
  });

  test("#19143 M-2: the failed address is off trial while the new one is minted: its late timeupdate never arms the guard", async () => {
    const out = await page.run(`(async () => {
      const t = __t.mount("video", "/hang/v1");
      await __sleep(100);
      __fail(t, 2);
      await __sleep(300);
      // The fresh address proves itself, then fails; while its successor is minted it still reports moving on.
      __played(t, 5);
      __fail(t, 2);
      __played(t, 50);
      await __sleep(300);
      const again = __state(t);
      // The next address fails at once, never having played: not minted again.
      __fail(t, 2);
      await __sleep(300);
      const stop = __state(t);
      t.dispose();
      return { again, stop };
    })()`);
    assert.equal(out.again.remints, 2);
    assert.equal(out.stop.remints, 2, "the late timeupdate did not re-arm the guard");
    assert.equal(out.stop.notice, "This video can’t be played here");
  });

  test("#18969 R2-P2-1: a fresh address that only nudged (a second or less) past its resume point is not re-armed", async () => {
    const out = await page.run(`(async () => {
      const t = __t.mount("video", "/hang/v1");
      await __sleep(100);
      __played(t, 7);
      __fail(t, 2);
      await __sleep(300);
      const once = __state(t);
      __played(t, 8);
      __fail(t, 2);
      await __sleep(300);
      const again = __state(t);
      t.dispose();
      return { once, again };
    })()`);
    assert.equal(out.once.remints, 1);
    assert.equal(out.again.remints, 1, "7s -> 8s is not past the resume point by more than a second");
    assert.equal(out.again.notice, "This video can’t be played here");
  });

  for (const loaded of [true, false]) {
    test(`#18969 R2-P2-1: a fresh address ${loaded ? "that loaded" : "that never loaded"} and outlived the ticket's idle two minutes ${loaded ? "is" : "is not"} minted again`, async () => {
      const out = await page.run(`(async () => {
        const real = Date.now;
        try {
          const t = __t.mount("video", "/hang/v1");
          await __sleep(100);
          __fail(t, 2);
          await __sleep(300);
          const once = __state(t);
          ${loaded ? `__media(t).dispatchEvent(new Event("loadeddata"));` : ""}
          // Paused at the resume point past the hub's idle TTL, then played: the ticket ran out.
          Date.now = () => real() + 121_000;
          __fail(t, 2);
          await __sleep(300);
          const again = __state(t);
          t.dispose();
          return { once, again };
        } finally {
          Date.now = real;
        }
      })()`);
      assert.equal(out.once.remints, 1);
      assert.equal(out.again.remints, loaded ? 2 : 1, "minted again only once loaded");
      assert.equal(out.again.notice, loaded ? null : "This video can’t be played here");
    });
  }

  test("Step 4 P2-V1: a player already replaced is never heard: its late error neither re-mints nor fails the new one", async () => {
    const out = await page.run(`(async () => {
      const t = __t.mount("video", "/hang/v1");
      await __sleep(100);
      const old = __media(t);
      __fail(t, 2);
      await __sleep(300);
      const fresh = __media(t);
      // The replaced element raises an error late (its stream torn down): it is not the player now.
      Object.defineProperty(old, "error", { configurable: true, get: () => ({ code: 2, message: "" }) });
      old.dispatchEvent(new Event("error"));
      await __sleep(300);
      const after = __state(t);
      t.dispose();
      return { replaced: old !== fresh, after };
    })()`);
    assert.equal(out.replaced, true, "the re-mint built a new player");
    assert.equal(out.after.remints, 1, "the old player's error is not minted");
    assert.equal(out.after.notice, null, "nor does it fail the new one");
  });

  test("#18969 M2: a player already replaced firing play, pause or ended never flips the Play/Pause label of the new one", async () => {
    const out = await page.run(`(async () => {
      const t = __t.mount("video", "/hang/v1");
      await __sleep(100);
      const old = __media(t);
      __fail(t, 2);
      await __sleep(300);
      const fresh = __media(t);
      fresh.dispatchEvent(new Event("play"));
      await __sleep(50);
      const playing = __label(t);
      // The replaced element is torn down late: its pause and ended are not the player's now.
      old.dispatchEvent(new Event("pause"));
      old.dispatchEvent(new Event("ended"));
      await __sleep(50);
      const afterStale = __label(t);
      fresh.dispatchEvent(new Event("pause"));
      await __sleep(50);
      const paused = __label(t);
      // Nor does a stale play start it again.
      old.dispatchEvent(new Event("play"));
      await __sleep(50);
      const afterStalePlay = __label(t);
      t.dispose();
      return { replaced: old !== fresh, playing, afterStale, paused, afterStalePlay };
    })()`);
    assert.equal(out.replaced, true, "the re-mint built a new player");
    assert.equal(out.playing, "Pause", "the new player plays");
    assert.equal(out.afterStale, "Pause", "the old player's pause and ended are not heard");
    assert.equal(out.paused, "Play", "the new player's own pause is");
    assert.equal(out.afterStalePlay, "Play", "the old player's play is not heard");
  });

  test("#19143 M-1: a replacement player that did not start reads Play, never a stale Pause", async () => {
    const out = await page.run(`(async () => {
      const t = __t.mount("video", "/hang/v1");
      await __sleep(100);
      __media(t).dispatchEvent(new Event("play"));
      await __sleep(50);
      const before = __label(t);
      // The fresh player is mounted paused (as when autoplay is refused after the re-mint) and raises no event.
      __fail(t, 2);
      await __sleep(300);
      const after = { label: __label(t), paused: __media(t).paused, remints: t.log.remints };
      t.dispose();
      return { before, after };
    })()`);
    assert.equal(out.before, "Pause");
    assert.equal(out.after.remints, 1);
    assert.equal(out.after.paused, true);
    assert.equal(out.after.label, "Play", "the new paused player reads Play");
  });

  test("a format error: no re-mint, the notice at once", async () => {
    for (const code of [4, 3]) {
      const out = await page.run(`(async () => {
        const t = __t.mount("video", "/hang/f1");
        await __sleep(100);
        __fail(t, ${code});
        await __sleep(300);
        const s = __state(t);
        t.dispose();
        return s;
      })()`);
      assert.equal(out.remints, 0, `code ${code}`);
      assert.equal(out.notice, "This video can’t be played here", `code ${code}`);
    }
  });

  test("the re-minted address keeps the In/Out marks; another revision starts over, with a re-mint of its own", async () => {
    const out = await page.run(`(async () => {
      const t = __t.mount("video", "/hang/m1");
      await __sleep(100);
      // \`i\` and \`o\` mark In and Out (there are no buttons for them, #19158).
      const key = (k) => t.el.querySelector(".dla-media").dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true }));
      key("i");
      key("o");
      await __sleep(50);
      const marked = __state(t);
      __fail(t, 2);
      await __sleep(300);
      const reminted = __state(t);
      t.nextRevision();
      await __sleep(100);
      const next = __state(t);
      __fail(t, 2);
      await __sleep(300);
      const nextReminted = __state(t);
      t.dispose();
      return { marked, reminted, next, nextReminted };
    })()`);
    assert.equal(out.marked.markIn, "true");
    assert.equal(out.marked.markOut, "true");
    for (const gone of ["In", "Out", "Clear", "Note here"]) assert.ok(!out.marked.tools.includes(gone), `no ${gone} button`);
    assert.equal(out.reminted.remints, 1);
    assert.match(out.reminted.src, /\/hang\/m2$/);
    assert.equal(out.reminted.notice, null);
    assert.equal(out.reminted.markIn, "true", "In kept across the fresh address");
    assert.equal(out.reminted.markOut, "true", "Out kept across the fresh address");
    assert.equal(out.next.markIn, "false", "another revision clears the marks");
    assert.equal(out.next.markOut, "false");
    assert.equal(out.nextReminted.remints, 2, "another revision may re-mint once of its own");
    assert.equal(out.nextReminted.notice, null);
  });

  test("a PDF the hub answers 404 for good: one re-mint, then the error, and no more reads", async () => {
    const before = hits.filter((h) => h.startsWith("/gone/")).length;
    const out = await page.run(`(async () => {
      const t = __t.mount("pdf", "/gone/p1");
      const end = Date.now() + 20000;
      while (!t.el.querySelector(".dla-notice-t") && Date.now() < end) await __sleep(50);
      const settled = { remints: t.log.remints, notice: t.el.querySelector(".dla-notice-t")?.textContent ?? null, url: t.url() };
      await __sleep(1500);
      const later = { remints: t.log.remints, notice: t.el.querySelector(".dla-notice-t")?.textContent ?? null };
      t.dispose();
      return { settled, later };
    })()`);
    const reads = hits.filter((h) => h.startsWith("/gone/")).slice(before);
    assert.equal(out.settled.notice, "This PDF couldn’t be opened");
    assert.equal(out.settled.remints, 1, "minted again once");
    assert.equal(out.settled.url, "/gone/p2");
    assert.equal(out.later.remints, 1, "and never again");
    assert.equal(out.later.notice, "This PDF couldn’t be opened");
    assert.ok(reads.includes("/gone/p1") && reads.includes("/gone/p2"), `read the first address and the fresh one: ${reads}`);
    assert.ok(reads.length <= 3, `a bounded number of reads, no loop: ${reads}`);
    assert.ok(!reads.some((r) => r !== "/gone/p1" && r !== "/gone/p2"), `no third address: ${reads}`);
  });

  for (const [i, first] of ["the view", "the reader"].entries())
    test(`a PDF whose ticket runs out as its file moves to pill.link, ${first} told first: opened again from there on the page it was on, that address never fetched`, async () => {
      const ticket = `/long/p${i}`;
      const words = `(window.__p.el.querySelector(".textLayer")?.textContent ?? "").trim()`;
      const turn = async (n) => {
        await page.run(`(() => { const b = [...window.__p.el.querySelectorAll("button")].find((x) => window.__tool(x) === "Next page"); b.click(); return true; })()`);
        await page.until(`${words} === "Page ${n}"`);
      };
      await page.run(`(async () => {
        __t.fetched.length = 0;
        window.__r = await __t.overRelay("/long/whole");
        window.__p = __t.mount("pdf", ${JSON.stringify(ticket)}, { moved: { url: window.__r.url, first: ${JSON.stringify(first)} } });
        return true;
      })()`);
      try {
        await page.until(`${words} === "Page 1"`);
        await turn(2);
        assert.equal(await page.run(`window.__p.log.remints`), 0);
        // Idle past the ticket's time: the next page is asked for, refused, and minted again as an address held here.
        h.longGone.add(ticket);
        await turn(3);
        await turn(4);
        const s = await page.run(`({ remints: window.__p.log.remints, url: window.__p.url(), held: window.__r.url, asked: window.__r.log.asked, fetched: [...__t.fetched], notice: window.__p.el.querySelector(".dla-notice-t")?.textContent ?? null, lost: !!window.__p.el.querySelector(".dla-lost") })`);
        const say = JSON.stringify(s);
        assert.equal(s.remints, 1, say);
        assert.equal(s.url, s.held, say);
        assert.ok(s.asked > 1, `read over the line: ${say}`);
        assert.ok(s.fetched.includes(ticket) && !s.fetched.some((u) => /^(?:local|blob):/.test(u)), `never fetched: ${say}`);
        assert.equal(s.notice, null, say);
        assert.equal(s.lost, false, say);
      } finally {
        await page.run(`(window.__p.dispose(), __t.dropLocalFile(window.__r.url), true)`);
      }
    });

  test("a PDF read whole (Compare) whose ticket ran out as its file moved to pill.link: read from there, that address never fetched", async () => {
    h.longGone.add("/long/c1");
    const s = await page.run(`(async () => {
      __t.fetched.length = 0;
      const r = await __t.overRelay("/long/whole");
      const t = __t.mount("pdf", "/long/c1", { placement: "compare", moved: { url: r.url, first: "the view" } });
      const words = () => (t.el.querySelector(".textLayer")?.textContent ?? "").trim();
      const end = Date.now() + 15000;
      while (words() !== "Page 1" && Date.now() < end) await __sleep(50);
      // Past the host's answer, which the whole read waits on.
      await __sleep(500);
      const out = { words: words(), remints: t.log.remints, fetched: [...__t.fetched], notice: t.el.querySelector(".dla-notice-t")?.textContent ?? null };
      t.dispose();
      __t.dropLocalFile(r.url);
      return { ...out, whole: r.log.whole };
    })()`);
    // The view reads on by range: the whole read the fresh address superseded is never made.
    assert.deepEqual(s, { words: "Page 1", remints: 1, fetched: ["/long/c1"], notice: null, whole: 0 });
  });

  test("Compare's diff, its ticket run out as the file moved to pill.link: the diff the fresh address superseded reads nothing more", async () => {
    h.longGone.add("/long/d1");
    const s = await page.run(`(async () => {
      const r = await __t.overRelay("/long/whole");
      const t = __t.mount("pdf", "/long/d1", { placement: "compare", compareWith: "/long/other", moved: { url: r.url, first: "the view" } });
      const words = () => (t.el.querySelector(".textLayer")?.textContent ?? "").trim();
      const end = Date.now() + 15000;
      while ((words() !== "Page 1" || r.log.whole < 1) && Date.now() < end) await __sleep(50);
      // Past the host's answer, which the superseded reads wait on.
      await __sleep(1000);
      const out = { words: words(), remints: t.log.remints, whole: r.log.whole };
      t.dispose();
      __t.dropLocalFile(r.url);
      return out;
    })()`);
    // The new diff's read alone (the view reads by range): none for what the fresh address superseded.
    assert.deepEqual(s, { words: "Page 1", remints: 1, whole: 1 });
  });

  test("a PDF that reads on from a fresh address still says a part it lost, and Try again reads it", async () => {
    const words = `(window.__p.el.querySelector(".textLayer")?.textContent ?? "").trim()`;
    const next = `__press(window.__p, "Next page")`;
    await page.run(`(window.__p = __t.mount("pdf", "/long/l1"), true)`);
    try {
      await page.until(`${words} === "Page 1"`);
      await page.run(next);
      await page.until(`${words} === "Page 2"`);
      h.longGone.add("/long/l1");
      await page.run(next);
      await page.until(`${words} === "Page 3"`);
      assert.deepEqual(await page.run(`({ remints: window.__p.log.remints, url: window.__p.url(), lost: !!window.__p.el.querySelector(".dla-lost") })`), { remints: 1, url: "/long/l2", lost: false });
      // The fresh address refused at once: none is minted again so soon, and the part is lost.
      h.longGone.add("/long/l2");
      await page.run(next);
      await page.until(`!!window.__p.el.querySelector(".dla-lost")`);
      h.longGone.delete("/long/l2");
      await page.run(`__press(window.__p, "Try again")`);
      await page.until(`${words} === "Page 4"`);
      assert.deepEqual(await page.run(`({ remints: window.__p.log.remints, lost: !!window.__p.el.querySelector(".dla-lost") })`), { remints: 1, lost: false });
    } finally {
      await page.run(`(window.__p.dispose(), true)`);
    }
  });

  test("a PDF read whole (as Edit does) whose ticket then ran out: its bytes are held under the fresh address, never the old one, and let go with the view", async () => {
    const words = `(window.__p.el.querySelector(".textLayer")?.textContent ?? "").trim()`;
    const next = `__press(window.__p, "Next page")`;
    const held = `({ old: __t.pdfBytes.has("/long/b1"), fresh: __t.pdfBytes.has("/long/b2") })`;
    const size = await page.run(`__t.pdfBytes.size`);
    await page.run(`(window.__p = __t.mount("pdf", "/long/b1"), true)`);
    try {
      await page.until(`${words} === "Page 1"`);
      await page.run(next);
      await page.until(`${words} === "Page 2"`);
      await page.run(`__t.pdfBytes.read("/long/b1", async () => new Uint8Array(await (await fetch("/long/b1")).arrayBuffer())).then(() => true)`);
      assert.deepEqual(await page.run(held), { old: true, fresh: false });
      h.longGone.add("/long/b1");
      await page.run(next);
      await page.until(`${words} === "Page 3"`);
      assert.equal(await page.run(`window.__p.url()`), "/long/b2");
      assert.deepEqual(await page.run(held), { old: false, fresh: true });
      assert.equal(await page.run(`__t.pdfBytes.read("/long/b2", () => Promise.reject(new Error("read again"))).then((b) => b.length)`), LONG_PDF.length, "the next whole read asks the hub for nothing");
      assert.equal(await page.run(`__t.pdfBytes.size`), size + 1, "one address held");
    } finally {
      await page.run(`(window.__p.dispose(), true)`);
    }
    assert.equal(await page.run(`__t.pdfBytes.size`), size, "let go with the view");
  });

  test("a PDF opened again on the same view stays on the page turned to, a note still chosen; another note chosen goes to its page", async () => {
    const words = `(window.__p.el.querySelector(".textLayer")?.textContent ?? "").trim()`;
    const next = `__press(window.__p, "Next page")`;
    await page.run(`(async () => {
      const note = (n, page_index) => ({ id: "dnt_" + n, number: n, deliverable: "del_t", revision: "rev_1", selector: { kind: "page", page_index }, body: "Note " + n, author: { kind: "hub" }, status: "open", batch_state: "sent", remap_state: "exact", created_at: n, updated_at: n, rev: n, created_rev: n });
      window.__r = await __t.overRelay("/long/whole");
      window.__p = __t.mount("pdf", "/long/n1", { notes: [note(1, 2), note(2, 0)], selected: "dnt_1", moved: { url: window.__r.url, first: "the view" } });
      return true;
    })()`);
    try {
      // Chosen before the file opened: its page first.
      await page.until(`${words} === "Page 3"`);
      await page.run(next);
      await page.until(`${words} === "Page 4"`);
      h.longGone.add("/long/n1");
      await page.run(next);
      await page.until(`${words} === "Page 5"`);
      assert.equal(await page.run(`window.__p.url() === window.__r.url`), true, "opened again from the relay");
      await page.run(`(window.__p.setSelected("dnt_2"), true)`);
      await page.until(`${words} === "Page 1"`);
    } finally {
      await page.run(`(window.__p.dispose(), __t.dropLocalFile(window.__r.url), true)`);
    }
  });

  test("a PDF answered 500: never re-minted, the error at once", async () => {
    const before = hits.filter((h) => h.startsWith("/err/")).length;
    const out = await page.run(`(async () => {
      const t = __t.mount("pdf", "/err/p1");
      const end = Date.now() + 20000;
      while (!t.el.querySelector(".dla-notice-t") && Date.now() < end) await __sleep(50);
      await __sleep(500);
      const s = { remints: t.log.remints, notice: t.el.querySelector(".dla-notice-t")?.textContent ?? null };
      t.dispose();
      return s;
    })()`);
    const reads = hits.filter((h) => h.startsWith("/err/")).slice(before);
    assert.equal(out.remints, 0);
    assert.equal(out.notice, "This PDF couldn’t be opened");
    assert.deepEqual(reads, ["/err/p1"]);
  });
});

// ------------------------------------------------------------------------- Step 4d: through the real host (`#15123`)

const SYNC_TS = resolve(SRC, "sync.ts");

/**
 * The app's own `sync.ts`, with its line stood in for: `read` answers from `globalThis.__standIn` (set by `standin.ts`),
 * its status names this page's host as the hub's direct way, and `__standIn.bumpLink()` says a line opened again (which
 * reads everything again, as a new line does).
 *
 * The rewritten `sync.ts` imports `standin.ts` itself: Rollup may put `sync.ts` in a shared chunk (`ui-*.js`) that the
 * entry's chunk imports, and a shared chunk runs before the entry's own modules, its first import included. As a
 * dependency of `sync.ts`, the stand-in runs first wherever either lands.
 */
let standInRoot = "";
const standInLine = {
  name: "stand-in-line",
  enforce: "pre",
  configResolved(config) {
    standInRoot = config.root;
  },
  transform(code, id) {
    if (id.split("?")[0] !== SYNC_TS) return null;
    let out = code;
    const swap = (from, to) => {
      if (!out.includes(from)) throw new Error(`sync.ts no longer has: ${from}`);
      out = out.replace(from, to);
    };
    swap("return the().read<T>(name, args as never);", "return (globalThis as any).__standIn.read(name, args) as Promise<T>;");
    swap("const [status, setStatus] = createStatus();", "const [status, setStatus] = createSignal<Status | null>((globalThis as any).__standIn.status, { ownedWrite: true });");
    return `import ${JSON.stringify(join(standInRoot, "standin.ts"))};\n${out}\n(globalThis as any).__standIn.bumpLink = () => setLink((n) => n + 1);\n`;
  },
};

const STAND_IN = `const log = { reads: {} as Record<string, number>, tickets: 0, ticketsFor: {} as Record<string, number> };
let kind: "video" | "pdf" = "video";
/** How many committed revisions the file has: 2 for Compare (rev 2 the head, on rev 1). */
let revs = 1;
/** How many open notes the file has (R1-M2: Expanded's own Notes default reads whether there are any). */
let notesN = 0;
/** Their status: "open" or "resolved". */
let notesStatus = "open";
const rec = () =>
  kind === "video"
    ? { id: "del_v", name: "clip.mp4", media_type: "video/mp4" }
    : { id: "del_p", name: "paper.pdf", media_type: "application/pdf" };
const record = () => ({ ...rec(), project: "prj_t", source: { kind: "artifact", attachment: "att_1" }, head_revision: "rev_" + revs, scope: "owner", revision_count: revs, archived: false, created_at: 0, updated_at: 0, created_by: { kind: "hub" }, rev: 0, created_rev: 0 });
const revisionAt = (seq: number) => ({ id: "rev_" + seq, deliverable: rec().id, seq, state: "committed", parents: seq > 1 ? ["rev_" + (seq - 1)] : [], actor: { kind: "hub" }, created_at: seq, byte_size: 2000 });
const revision = () => revisionAt(revs);
(globalThis as any).__standIn = {
  log,
  setKind: (k: "video" | "pdf") => (kind = k),
  setRevs: (n: number) => (revs = n),
  setNotes: (n: number, status = "open") => ((notesN = n), (notesStatus = status)),
  status: { activeRouteKind: "local", activeRouteId: "r1", routes: [{ id: "r1", kind: "local", url: "ws://" + location.host + "/" }] },
  // Every read answers new objects with the same ids, as the hub's answers are.
  read: async (name: string, args: any) => {
    log.reads[name] = (log.reads[name] ?? 0) + 1;
    await new Promise((r) => setTimeout(r, 5));
    if (name === "deliverables.get") return { deliverable: record(), head: revision(), proposed: [], proposed_count: 0 };
    if (name === "deliverables.revisions") return { deliverable: rec().id, revisions: Array.from({ length: revs }, (_, i) => revisionAt(revs - i)) };
    if (name === "deliverables.notes") {
      // A read filtered by status answers only those notes (the hub's own filter).
      const n = args?.status && args.status !== notesStatus ? 0 : notesN;
      return {
        deliverable: rec().id,
        notes: Array.from({ length: n }, (_, i) => ({ id: "dnt_" + (i + 1), deliverable: rec().id, revision: "rev_" + revs, selector: { kind: "time", start_us: (i + 1) * 1_000_000 }, body: "Note " + (i + 1), author: { kind: "hub" }, status: notesStatus, batch_state: "sent", remap_state: "exact", created_at: i + 1, updated_at: i + 1, rev: i + 1, created_rev: i + 1 })),
      };
    }
    if (name === "files.stream_ticket") {
      log.tickets += 1;
      const rev = String(args?.target?.revision ?? "head");
      log.ticketsFor[rev] = (log.ticketsFor[rev] ?? 0) + 1;
      // With two revisions the address names the revision it is for: /hang/rev_1-t2.
      const path = (kind === "video" ? "/hang/" : "/pdf/") + (revs > 1 ? rev + "-" : "") + "t" + log.tickets;
      return { url_path: path, ticket: "t" + log.tickets, expires_at: 0, size: 2000, media_type: rec().media_type, name: rec().name };
    }
    throw new Error("no stand-in for " + name);
  },
};
`;

const VIEW_ENTRY = `import "./standin";
import { render } from "@solidjs/web";
import { createSignal } from "solid-js";
import { bootDeliverables } from ${JSON.stringify(resolve(SRC, "deliverables/boot.ts"))};
import { DeliverableView } from ${JSON.stringify(resolve(SRC, "deliverables/DeliverableView.tsx"))};

bootDeliverables();
const si = (globalThis as any).__standIn;

/**
 * The host as a thread's card or Expanded mounts it: the target written in place, read from a parent's row that the
 * parent replaces on its own refresh (\`useThreadDeliverables\`' 20s read), with the same ids.
 */
function mount(kind: "video" | "pdf", placement: "inline" | "fullpage" | "compare", width = 1400) {
  si.setKind(kind);
  si.setRevs(placement === "compare" ? 2 : 1);
  const id = kind === "video" ? "del_v" : "del_p";
  const [row, setRow] = createSignal({ id });
  const el = document.createElement("div");
  // Wide enough for Compare's two sides at once (1100px of surface).
  el.style.cssText = "width:" + width + "px;height:700px;position:relative;display:grid";
  document.body.append(el);
  const dispose = render(() => <DeliverableView target={{ kind: "deliverable", id: row().id }} placement={placement} />, el);
  return {
    el,
    refreshParent: () => setRow({ id }),
    dispose: () => {
      dispose();
      el.remove();
    },
  };
}

(window as any).__v = { mount, si };
(window as any).__ready = true;
`;

describe("P1-N2, P2-N3: reads again with the same ids, through DeliverableView and the surface", () => {
  let page;
  let h;
  let hits = [];

  before(async () => {
    h = await harness({ "entry.tsx": VIEW_ENTRY, "standin.ts": STAND_IN }, [standInLine]);
    ({ page, hits } = h);
  });
  afterEach(() => h?.release());
  after(() => h?.close());

  /** Waits in the page until `cond` holds (an expression over `t`). */
  const waitFor = (cond) => `(async () => { const end = Date.now() + 20000; while (!(${cond}) && Date.now() < end) await __sleep(50); return !!(${cond}); })()`;

  test("a video read again 4 times: one mint, the same <video> element, no notice", async () => {
    const out = await page.run(`(async () => {
      const si = __v.si;
      si.log.tickets = 0; si.log.reads = {};
      const t = __v.mount("video", "fullpage");
      window.__t4 = t;
      const shown = await ${waitFor("t.el.querySelector('video')")};
      const first = t.el.querySelector("video");
      const firstSrc = first?.getAttribute("src") ?? first?.src ?? "";
      const reads0 = si.log.reads["deliverables.get"] ?? 0;
      for (let i = 0; i < 4; i++) {
        si.bumpLink();
        await __sleep(150);
      }
      await __sleep(300);
      const now = t.el.querySelector("video");
      const out = {
        shown,
        firstSrc,
        reads: (si.log.reads["deliverables.get"] ?? 0) - reads0,
        tickets: si.log.tickets,
        same: !!now && now === first,
        src: now?.getAttribute("src") ?? now?.src ?? "",
        notice: t.el.querySelector(".dla-notice-t")?.textContent ?? null,
      };
      t.dispose();
      return out;
    })()`);
    assert.equal(out.shown, true, "the player is drawn");
    assert.match(out.firstSrc, /\/hang\/t1$/);
    assert.equal(out.reads, 4, "read again 4 times");
    assert.equal(out.tickets, 1, "minted once");
    assert.equal(out.same, true, "the same <video> element");
    assert.match(out.src, /\/hang\/t1$/, "on the first address");
    assert.equal(out.notice, null);
  });

  test("a PDF read again 4 times: one mint, one GET of its bytes", async () => {
    const before = hits.filter((x) => x.startsWith("/pdf/")).length;
    const out = await page.run(`(async () => {
      const si = __v.si;
      si.log.tickets = 0; si.log.reads = {};
      const t = __v.mount("pdf", "fullpage");
      const drawn = await ${waitFor("[...t.el.querySelectorAll('.dla-readout')].some((e) => e.textContent === 'of 1') || t.el.querySelector('.dla-notice-t')")};
      await __sleep(300);
      const reads0 = si.log.reads["deliverables.get"] ?? 0;
      for (let i = 0; i < 4; i++) {
        si.bumpLink();
        await __sleep(150);
      }
      await __sleep(500);
      const out = { drawn, reads: (si.log.reads["deliverables.get"] ?? 0) - reads0, tickets: si.log.tickets, notice: t.el.querySelector(".dla-notice-t")?.textContent ?? null };
      t.dispose();
      return out;
    })()`);
    const gets = hits.filter((x) => x.startsWith("/pdf/")).slice(before);
    assert.equal(out.drawn, true, "the PDF opened");
    assert.equal(out.notice, null, "and drew");
    assert.equal(out.reads, 4, "read again 4 times");
    assert.equal(out.tickets, 1, "minted once");
    assert.deepEqual(gets, ["/pdf/t1"], "its bytes read once");
  });

  test("a card whose parent refreshes 4 times with the same revision reads once", async () => {
    const out = await page.run(`(async () => {
      const si = __v.si;
      si.log.tickets = 0; si.log.reads = {};
      const t = __v.mount("video", "inline");
      await ${waitFor("t.el.querySelector('video')")};
      await __sleep(200);
      const reads0 = si.log.reads["deliverables.get"] ?? 0;
      for (let i = 0; i < 4; i++) {
        t.refreshParent();
        await __sleep(150);
      }
      await __sleep(300);
      const out = { first: reads0, after: (si.log.reads["deliverables.get"] ?? 0) - reads0, tickets: si.log.tickets, notes: si.log.reads["deliverables.notes"] ?? 0 };
      t.dispose();
      return out;
    })()`);
    assert.equal(out.first, 1, "the card read once as it opened");
    assert.equal(out.after, 0, "no read for a parent's refresh with the same revision");
    assert.equal(out.tickets, 1, "minted once");
    assert.equal(out.notes, 1, "a card reads the notes list alone: no reply bodies");
  });
  test("Compare read again 4 times: each side minted once, the same left <video>", async () => {
    const out = await page.run(`(async () => {
      const si = __v.si;
      si.log.tickets = 0; si.log.ticketsFor = {}; si.log.reads = {};
      const t = __v.mount("video", "compare");
      const both = await ${waitFor("t.el.querySelector('video[src*=\"rev_1-\"]') && t.el.querySelector('video[src*=\"rev_2-\"]')")};
      const left = t.el.querySelector('video[src*="rev_1-"]');
      const leftSrc = left?.getAttribute("src") ?? "";
      const reads0 = si.log.reads["deliverables.get"] ?? 0;
      for (let i = 0; i < 4; i++) {
        si.bumpLink();
        await __sleep(150);
      }
      await __sleep(400);
      const now = t.el.querySelector('video[src*="rev_1-"]');
      const out = {
        both,
        leftSrc,
        reads: (si.log.reads["deliverables.get"] ?? 0) - reads0,
        ticketsFor: { ...si.log.ticketsFor },
        same: !!now && now === left,
        videos: t.el.querySelectorAll("video").length,
      };
      t.dispose();
      return out;
    })()`);
    assert.equal(out.both, true, "both sides drawn");
    assert.equal(out.reads, 4, "read again 4 times");
    assert.deepEqual(out.ticketsFor, { rev_1: 1, rev_2: 1 }, "each side minted once");
    assert.equal(out.same, true, "the same left <video> element");
    assert.equal(out.videos, 2);
  });

  test("Compare of a PDF read again 4 times: one GET of each side's bytes", async () => {
    const before = hits.filter((x) => x.startsWith("/pdf/")).length;
    const out = await page.run(`(async () => {
      const si = __v.si;
      si.log.tickets = 0; si.log.ticketsFor = {}; si.log.reads = {};
      const t = __v.mount("pdf", "compare");
      const drawn = await ${waitFor("[...t.el.querySelectorAll('.dla-readout')].filter((e) => e.textContent === 'of 1').length >= 2 || t.el.querySelector('.dla-notice-t')")};
      await __sleep(300);
      const reads0 = si.log.reads["deliverables.get"] ?? 0;
      for (let i = 0; i < 4; i++) {
        si.bumpLink();
        await __sleep(150);
      }
      await __sleep(500);
      const out = { drawn, reads: (si.log.reads["deliverables.get"] ?? 0) - reads0, ticketsFor: { ...si.log.ticketsFor }, notice: t.el.querySelector(".dla-notice-t")?.textContent ?? null };
      t.dispose();
      return out;
    })()`);
    const gets = hits.filter((x) => x.startsWith("/pdf/")).slice(before).sort();
    assert.equal(out.drawn, true, "both sides opened");
    assert.equal(out.notice, null);
    assert.equal(out.reads, 4, "read again 4 times");
    assert.deepEqual(out.ticketsFor, { rev_1: 1, rev_2: 1 }, "each side minted once");
    assert.equal(gets.length, 2, `one GET per side: ${gets}`);
    assert.ok(gets.some((g) => g.startsWith("/pdf/rev_1-")) && gets.some((g) => g.startsWith("/pdf/rev_2-")), `the left side's and the right's: ${gets}`);
  });
});

describe("R1-M2: Expanded's own Notes default follows the surface's width until the member says otherwise", () => {
  let page;
  let h;

  before(async () => {
    h = await harness({ "entry.tsx": VIEW_ENTRY, "standin.ts": STAND_IN }, [standInLine]);
    page = h.page;
  });
  afterEach(() => h?.release());
  after(() => h?.close());

  /** The surface's Notes state once the width `w` (px) is measured (two frames on, and the notes read). */
  const at = async (w) => {
    if (w) await page.run(`(window.__n.el.style.width = "${w}px", true)`);
    await page.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(() => r(true), 60))))`);
    return page.run(`(() => { const s = window.__n.el.querySelector("section.dlv"); return { w: Math.round(s?.getBoundingClientRect().width ?? 0), notes: s?.dataset.notes ?? null, pressed: s?.querySelector(".dlv-notes-btn")?.getAttribute("aria-pressed") ?? null }; })()`);
  };
  const mount = async (notes) => {
    await page.run(`(() => { __v.si.setNotes(${notes}); window.__n = __v.mount("video", "fullpage"); return true; })()`);
    await page.until(`!!window.__n.el.querySelector("section.dlv .dlv-notes-btn")`, 20_000);
    // The notes read (or none): the toggle's name counts them.
    await page.until(`window.__n.el.querySelector("section.dlv .dlv-notes-btn").getAttribute("aria-label") === "Notes, ${notes}"`, 20_000);
  };
  const press = () => page.run(`(window.__n.el.querySelector("section.dlv .dlv-notes-btn").click(), true)`);

  test("no notes: a rail from 1024px, none on a tablet or a split view, and every resize decides again", async () => {
    await mount(0);
    try {
      let s = await at(1400);
      assert.equal(s.notes, "open", `a desktop: the rail beside the file (${JSON.stringify(s)})`);
      s = await at(834);
      assert.equal(s.notes, "closed", `a tablet upright: no empty rail taking 320px (${JSON.stringify(s)})`);
      s = await at(1400);
      assert.equal(s.notes, "open", `wide again: the rail again, the default still the surface's (${JSON.stringify(s)})`);
      s = await at(700);
      assert.equal(s.notes, "closed", `a split view: never a sheet over the foot (${JSON.stringify(s)})`);

      // The member opens Notes: theirs from now on, whatever the width.
      await press();
      s = await at();
      assert.equal(s.notes, "open", JSON.stringify(s));
      for (const w of [1400, 834, 700]) {
        s = await at(w);
        assert.equal(s.notes, "open", `opened by hand stays open at ${w}px: ${JSON.stringify(s)}`);
      }
      // And closes it: closed at every width.
      await press();
      for (const w of [700, 834, 1400]) {
        s = await at(w);
        assert.equal(s.notes, "closed", `closed by hand stays closed at ${w}px: ${JSON.stringify(s)}`);
        assert.equal(s.pressed, "false", JSON.stringify(s));
      }
    } finally {
      await page.run(`(window.__n.dispose(), true)`);
    }
  });

  test("with notes: a rail from 720px (a tablet upright), closed in a split view, open again when wide", async () => {
    await mount(2);
    try {
      let s = await at(834);
      assert.equal(s.notes, "open", `a tablet upright with notes: the rail (${JSON.stringify(s)})`);
      s = await at(700);
      assert.equal(s.notes, "closed", `a split view: closed, never a sheet over the foot (${JSON.stringify(s)})`);
      s = await at(834);
      assert.equal(s.notes, "open", JSON.stringify(s));
      // Closed by hand at 834: stays closed when the surface grows.
      await press();
      s = await at(1400);
      assert.equal(s.notes, "closed", JSON.stringify(s));
    } finally {
      await page.run(`(window.__n.dispose(), __v.si.setNotes(0), true)`);
    }
  });

  test("P2-1, P2-2: at 834px from the first measure, notes landing later open the rail with no resize; resolved-only notes never do", async () => {
    // Late open notes: closed at the first measure (none yet), open once "Notes, 2" lands with a later read (another
    // member's notes, the next re-read), the width never touched.
    await page.run(`(() => { __v.si.setNotes(0); window.__n = __v.mount("video", "fullpage", 834); return true; })()`);
    try {
      await page.until(`window.__n.el.querySelector("section.dlv .dlv-notes-btn")?.getAttribute("aria-label") === "Notes, 0"`, 20_000);
      let s = await at();
      assert.equal(s.w, 834, JSON.stringify(s));
      assert.equal(s.notes, "closed", `no notes yet at the first measure: no empty rail (${JSON.stringify(s)})`);
      await page.run(`(__v.si.setNotes(2), __v.si.bumpLink(), true)`);
      await page.until(`window.__n.el.querySelector("section.dlv .dlv-notes-btn").getAttribute("aria-label") === "Notes, 2"`, 20_000);
      s = await at();
      assert.equal(s.notes, "open", `the notes landed: the rail opens by itself, no resize (${JSON.stringify(s)})`);
      // The last open note goes (resolved elsewhere, read again): the rail the member is reading stays.
      await page.run(`(__v.si.setNotes(0), __v.si.bumpLink(), true)`);
      await page.until(`window.__n.el.querySelector("section.dlv .dlv-notes-btn").getAttribute("aria-label") === "Notes, 0"`, 20_000);
      s = await at();
      assert.equal(s.notes, "open", `never snapped shut when the last listed note goes (${JSON.stringify(s)})`);
    } finally {
      await page.run(`(window.__n.dispose(), __v.si.setNotes(0), true)`);
    }
    // Resolved notes only: the rail would list nothing on its Open filter, so it stays closed at 834px.
    await page.run(`(() => { __v.si.log.reads = {}; __v.si.setNotes(2, "resolved"); window.__n = __v.mount("video", "fullpage", 834); return true; })()`);
    try {
      await page.until(`!!window.__n.el.querySelector("section.dlv .dlv-notes-btn") && (__v.si.log.reads["deliverables.notes"] ?? 0) >= 3`, 20_000);
      await new Promise((r) => setTimeout(r, 300));
      const s = await at();
      assert.equal(s.w, 834, JSON.stringify(s));
      assert.equal(s.notes, "closed", `resolved-only notes: no empty "No notes yet" rail (${JSON.stringify(s)})`);
      // They are there, as resolved: Notes opened by hand lists them under Resolved.
      await press();
      await page.until(`/Resolved 2/.test(window.__n.el.querySelector("section.dlv .dlv-seg")?.textContent ?? "")`, 10_000);
    } finally {
      await page.run(`(window.__n.dispose(), __v.si.setNotes(0), true)`);
    }
  });
});

// ------------------------------------------------------------------------------------------------ a long text's tickets

const LOG_ENTRY = `import { render } from "@solidjs/web";
import { createSignal } from "solid-js";
import { codeAdapter } from ${JSON.stringify(resolve(SRC, "deliverables/adapters/CodeAndDocsAdapter.tsx"))};
import { DeliverableHostContext } from ${JSON.stringify(resolve(SRC, "deliverables/hostContext.ts"))};

/**
 * A long log in the Code adapter under a host that re-mints as DeliverableView does: the fresh address (the next
 * ticket, \`/log/t2\`, …) is set as the adapter's fileUrl before it is handed back.
 */
function mount() {
  const [url, setUrl] = createSignal("/log/t1");
  const log = { remints: 0 };
  const host: any = {
    toolsMount: () => null,
    saveSink: null,
    remintFileUrl: async () => {
      log.remints += 1;
      const next = "/log/t" + (log.remints + 1);
      setUrl(next);
      return next;
    },
    download: () => {},
  };
  const el = document.createElement("div");
  el.style.cssText = "width:900px;position:relative";
  document.body.append(el);
  const deliverable = { id: "del_log", name: "build.log", media_type: "text/plain", source: { kind: "artifact", attachment: "att_1" }, scope: "owner", revision_count: 1, archived: false, created_at: 0, updated_at: 0, created_by: { kind: "hub" }, rev: 0, created_rev: 0 };
  const A: any = codeAdapter.Component;
  const dispose = render(
    () => (
      <DeliverableHostContext value={host}>
        <A deliverable={deliverable} revision={null} fileUrl={url()} placement="fullpage" theme="light" dimPaper={false} readOnly={true} notes={[]} selectedNoteId={null} activeSelection={null} onSelectAnchor={() => {}} onNoteSelect={() => {}} onSaveStateChange={() => {}} />
      </DeliverableHostContext>
    ),
    el,
  );
  return { log, url, el, dispose: () => (dispose(), el.remove()) };
}

// The text's own box scrolls (the app's adapters.css, as far as this needs).
const style = document.createElement("style");
style.textContent = ".dla-long-scroll{height:400px;overflow:auto}";
document.head.append(style);
(window as any).__l = { mount };
(window as any).__ready = true;
`;

/** What the windowed log shows: its size, whether its lines run in order from the first, the bar's words, its place. */
const LOG_STATE = `((t) => {
  const pre = t.el.querySelector('.dla-long .dla-plain');
  const text = pre?.textContent ?? '';
  const nums = [...text.matchAll(/^line (\\d{6})/gm)].map((m) => Number(m[1]));
  let inOrder = nums.length > 0 && nums[0] === 0;
  for (let i = 1; i < nums.length && inOrder; i++) inOrder = nums[i] === nums[i - 1] + 1;
  const box = t.el.querySelector('.dla-long-scroll');
  const more = t.el.querySelector('.dla-more [data-more]');
  return { bytes: new TextEncoder().encode(text).length, inOrder, endsWholeLine: text.endsWith('\\n'), remints: t.log.remints, url: t.url(), top: box ? box.scrollTop : null, focusMore: !!more && document.activeElement === more, readout: t.el.querySelector('.dla-more-t')?.textContent ?? null, alert: t.el.querySelector('.dla-more-err')?.textContent ?? null, notice: t.el.querySelector('.dla-notice-t')?.textContent ?? null };
})`;

describe("N2, ER1-M2: a long text read a window at a time from stream tickets, in Chrome", () => {
  const WINDOW = 256 << 10;
  /** `CodeAndDocsAdapter`'s `SCROLL_NUDGE`. */
  const SCROLL_NUDGE_PX = 2;
  let page;
  let h;

  before(async () => {
    h = await harness({ "entry.tsx": LOG_ENTRY });
    page = h.page;
  });
  after(() => h?.close());

  /** Presses Load more (focused first, as a person would) and waits for the text to grow past `bytes`. */
  const loadMore = async (bytes) => {
    await page.run(`(() => { const b = window.__t.el.querySelector('.dla-more [data-more]'); b.focus(); b.click(); return true; })()`);
    await page.until(`${LOG_STATE}(window.__t).bytes > ${bytes}`, 15_000);
    await page.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
    return page.run(`${LOG_STATE}(window.__t)`);
  };

  test("a ticket that ran out (404): Load more reads the same window from a fresh one, kept after; never window 1 again", async () => {
    await page.run(`(window.__t = __l.mount(), true)`);
    await page.until(`!!window.__t.el.querySelector('.dla-more [data-more]')`, 15_000);
    let s = await page.run(`${LOG_STATE}(window.__t)`);
    assert.ok(s.inOrder && s.bytes <= WINDOW && s.bytes > WINDOW - 200, JSON.stringify(s));
    // Two minutes idle: the ticket ran out.
    h.log.expired.add("t1");
    const from = h.log.reads.length;
    const was = s;
    s = await loadMore(s.bytes);
    const reads = h.log.reads.slice(from);
    const say = JSON.stringify({ s, reads });
    assert.deepEqual(
      reads.map((r) => [r.ticket, r.status]),
      [
        ["t1", 404],
        ["t2", 206],
      ],
      `refused once, then read from the fresh ticket: ${say}`,
    );
    assert.equal(reads[0].range, reads[1].range, `the same window asked for again: ${say}`);
    assert.match(reads[1].range, new RegExp(`^bytes=${was.bytes}-`), `from where the shown text ends: ${say}`);
    assert.equal(s.remints, 1, say);
    assert.equal(s.url, "/log/t2", `the fresh address adopted as the file's: ${say}`);
    assert.ok(s.inOrder && s.endsWholeLine, `every line once, from the first: ${say}`);
    assert.ok(s.bytes > was.bytes + WINDOW - 200 && s.bytes <= 2 * WINDOW, `the second window added on, the first not read again: ${say}`);
    assert.equal(s.alert, null, say);
    assert.equal(s.notice, null, say);

    // The fresh ticket is kept: the next window is read from it at once, with no refusal and no re-mint.
    const n = h.log.reads.length;
    const second = s;
    s = await loadMore(s.bytes);
    const next = h.log.reads.slice(n);
    assert.deepEqual(
      next.map((r) => [r.ticket, r.status]),
      [["t2", 206]],
      JSON.stringify({ s, next }),
    );
    assert.match(next[0].range, new RegExp(`^bytes=${second.bytes}-`));
    assert.equal(s.remints, 1);
    assert.ok(s.inOrder && s.bytes > 2 * WINDOW - 400 && s.bytes <= 3 * WINDOW, JSON.stringify(s));
    assert.ok(!h.log.reads.slice(from).some((r) => r.range && /^bytes=0-/.test(r.range)), "never back to window 1");
  });

  test("a reader who scrolls while a window is read stays where they scrolled; one who did not keeps the place pressed", async () => {
    // Left where it was pressed: the place is put back as it was.
    await page.run(`(window.__t.el.querySelector('.dla-long-scroll').scrollTop = 1200, true)`);
    let s = await loadMore((await page.run(`${LOG_STATE}(window.__t)`)).bytes);
    assert.equal(s.top, 1200, JSON.stringify(s));
    assert.ok(s.focusMore, JSON.stringify(s));
    // Scrolled on while the window is read: where they scrolled, never snapped back to the press.
    h.log.hold = true;
    const before = s.bytes;
    const n = h.log.reads.length;
    await page.run(`(() => { const b = window.__t.el.querySelector('.dla-more [data-more]'); b.focus(); b.click(); return true; })()`);
    for (let i = 0; i < 100 && h.log.held.length === 0; i++) await new Promise((r) => setTimeout(r, 50));
    assert.equal(h.log.held.length, 1, `the window's read is waiting: ${JSON.stringify(h.log.reads.slice(n))}`);
    await page.run(`(window.__t.el.querySelector('.dla-long-scroll').scrollTop = 5200, true)`);
    h.releaseLog();
    await page.until(`${LOG_STATE}(window.__t).bytes > ${before}`, 15_000);
    await page.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
    s = await page.run(`${LOG_STATE}(window.__t)`);
    assert.equal(s.top, 5200, `not snapped back to where Load more was pressed: ${JSON.stringify(s)}`);
    assert.ok(s.inOrder && s.focusMore, JSON.stringify(s));
    await page.run(`(window.__t.dispose(), true)`);
  });

  test("Review 2 #17786 #2: a reader at the very end keeps the place as the busy bar takes fewer lines; a wheel turned while a window is read is the reader's own", async () => {
    // The box takes what the bar leaves, as in the app; the busy bar ("Loading more…") a line shorter than the readout,
    // as when the readout wraps on a narrow surface: the box grows by that much while the window is read. (The first
    // test's ticket ran out on purpose: a fresh view's first ticket is good again.)
    h.log.expired.clear();
    await page.run(`(() => {
      const st = document.createElement('style');
      st.id = 'reflow';
      st.textContent = '.rf .dla-long{display:flex;flex-direction:column;height:600px}.rf .dla-long-scroll{height:auto;flex:1 1 0;min-height:0}.rf .dla-more{display:block;box-sizing:border-box;height:120px;overflow:hidden}.rf .dla-more[aria-busy=true]{height:60px}';
      document.head.append(st);
      window.__t = __l.mount();
      window.__t.el.classList.add('rf');
      return true;
    })()`);
    await page.until(`!!window.__t.el.querySelector('.dla-more [data-more]')`, 15_000);
    const BOX = `window.__t.el.querySelector('.dla-long-scroll')`;
    const boxAt = `(() => { const b = ${BOX}; return { top: b.scrollTop, h: b.clientHeight, end: b.scrollHeight - b.clientHeight }; })()`;
    /** Presses Load more with the read held, runs `during` while it waits, then lets it land; the state two frames on. */
    const heldMore = async (during) => {
      const before = (await page.run(`${LOG_STATE}(window.__t)`)).bytes;
      h.log.hold = true;
      await page.run(`(() => { const b = window.__t.el.querySelector('.dla-more [data-more]'); b.focus(); b.click(); return true; })()`);
      for (let i = 0; i < 100 && h.log.held.length === 0; i++) await new Promise((r) => setTimeout(r, 50));
      assert.equal(h.log.held.length, 1, "the window's read is waiting");
      await page.until(`!!window.__t.el.querySelector('.dla-more[aria-busy=true]')`, 5_000);
      await page.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
      const busy = await page.run(boxAt);
      await during?.();
      h.releaseLog();
      await page.until(`${LOG_STATE}(window.__t).bytes > ${before}`, 15_000);
      await page.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
      return { busy, s: await page.run(`${LOG_STATE}(window.__t)`), box: await page.run(boxAt) };
    };

    // Parked at the very end: the box growing while the window is read pulls it up by the bar's lost line, which is
    // not the reader moving; the place is put back where Load more was pressed.
    const end = await page.run(`(() => { const b = ${BOX}; b.scrollTop = b.scrollHeight; return ${boxAt}; })()`);
    assert.ok(end.top > 0 && end.top === end.end, JSON.stringify(end));
    let r = await heldMore();
    const say = JSON.stringify({ end, ...r });
    assert.equal(r.busy.h - end.h, 60, `the box grew by the bar's lost line while the window was read: ${say}`);
    assert.ok(r.busy.top <= end.top - 60 + 1 && r.busy.top < end.top - SCROLL_NUDGE_PX, `pulled up past the nudge (the case this covers): ${say}`);
    assert.equal(r.box.h, end.h, `the box back to its height once the bar's words came back: ${say}`);
    assert.equal(r.s.top, end.top, `the place kept where Load more was pressed: ${say}`);
    assert.ok(r.s.inOrder && r.s.focusMore, say);

    // A wheel turned in the text while the window is read: the reader's own place, even a pixel from the press (inside
    // what the bar's words alone could nudge it), never written back to the press.
    const pressedAt = await page.run(`(() => { const b = ${BOX}; b.scrollTop = 1200; return b.scrollTop; })()`);
    r = await heldMore(() => page.run(`(() => { const b = ${BOX}; b.dispatchEvent(new WheelEvent('wheel', { deltaY: 1, bubbles: true, cancelable: true })); b.scrollTop = ${pressedAt} + 1; return b.scrollTop; })()`));
    assert.equal(r.s.top, pressedAt + 1, `a wheel is the reader moving: left where they took it (${JSON.stringify(r)})`);

    // A scroll key pressed in the text is the reader moving too; any other key is not, and a pixel's nudge with it is
    // put back to the press.
    const key = (k) => () => page.run(`(() => { const b = ${BOX}; b.dispatchEvent(new KeyboardEvent('keydown', { key: ${JSON.stringify(k)}, bubbles: true })); b.scrollTop = ${pressedAt} + 1; return b.scrollTop; })()`);
    await page.run(`(${BOX}.scrollTop = ${pressedAt}, true)`);
    r = await heldMore(key("PageDown"));
    assert.equal(r.s.top, pressedAt + 1, `PageDown is the reader moving: ${JSON.stringify(r)}`);
    await page.run(`(${BOX}.scrollTop = ${pressedAt}, true)`);
    r = await heldMore(key("a"));
    assert.equal(r.s.top, pressedAt, `a key that scrolls nothing is not the reader moving: ${JSON.stringify(r)}`);
    await page.run(`(window.__t.dispose(), document.getElementById('reflow')?.remove(), true)`);
  });
});

// ---------------------------------------------------------------------------------------------- a large page's Load preview

const PAGE_ENTRY = `import { render } from "@solidjs/web";
import { htmlAdapter } from ${JSON.stringify(resolve(SRC, "deliverables/adapters/CodeAndDocsAdapter.tsx"))};
import { DeliverableHostContext } from ${JSON.stringify(resolve(SRC, "deliverables/hostContext.ts"))};

/** A large page in its adapter, its tools drawn in place, and a button of the page's own beside it. */
function mount(id: string) {
  const host: any = { toolsMount: () => null, saveSink: null, download: () => {} };
  const el = document.createElement("div");
  el.style.cssText = "width:900px;height:600px;position:relative";
  const beside = document.createElement("button");
  beside.textContent = "Beside";
  document.body.append(el, beside);
  const deliverable = { id, name: "Setup labels.html", media_type: "text/html", source: { kind: "artifact", attachment: "att_1" }, scope: "owner", revision_count: 1, archived: false, created_at: 0, updated_at: 0, created_by: { kind: "hub" }, rev: 0, created_rev: 0 };
  const A: any = htmlAdapter.Component;
  const dispose = render(
    () => (
      <DeliverableHostContext value={host}>
        <A deliverable={deliverable} revision={null} fileUrl="/large-page/t1" placement="fullpage" theme="light" dimPaper={false} readOnly={true} notes={[]} selectedNoteId={null} activeSelection={null} onSelectAnchor={() => {}} onNoteSelect={() => {}} onSaveStateChange={() => {}} />
      </DeliverableHostContext>
    ),
    el,
  );
  return { el, beside, dispose: () => (dispose(), el.remove(), beside.remove()) };
}
(window as any).__p = { mount };
(window as any).__ready = true;
`;

describe("#58360: Load preview hands its focus on to the Preview tool, in Chrome", () => {
  let page;
  let h;

  before(async () => {
    h = await harness({ "entry.tsx": PAGE_ENTRY });
    page = h.page;
  });
  after(() => h?.close());

  const CANCEL = "window.__t.el.querySelector('.dla-stream [data-cancel]')";
  const LOAD = "window.__t.el.querySelector('.dla-tile [data-load]')";
  const FRAME = "!window.__t.el.querySelector('.dla-tile') && !!window.__t.el.querySelector('iframe')";
  /** Two frames on: the focus is handed on a frame after the page is drawn. */
  const settled = () => page.run("new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))");
  /** What holds the focus: its word, whether it is the chosen one, and whether it stands in the page's tools. */
  const focus = () =>
    page.run(`(() => {
      const e = document.activeElement;
      return { body: e === document.body, word: e.textContent.trim().slice(0, 40), chosen: e.getAttribute("aria-checked"), tools: !!e.closest(".dla-page-tools") };
    })()`);
  /** The page mounted, its read cancelled part way, and Load preview pressed as a keyboard does: focused, then clicked. */
  const pressLoad = async (id) => {
    largePage.held = true;
    await page.run(`(window.__t = __p.mount(${JSON.stringify(id)}), true)`);
    await page.until(`!!${CANCEL}`, 15_000);
    largePage.held = false;
    await page.run(`(${CANCEL}.click(), true)`);
    await page.until(`!!${LOAD}`, 15_000);
    assert.equal(await page.run(`(() => { const b = ${LOAD}; b.focus(); const held = document.activeElement === b; b.click(); return held; })()`), true, "the focus was on Load preview");
  };

  for (const [what, id] of [
    ["an HTML file", "del_page"],
    ["a hub page", "page:pag_1"],
  ]) {
    test(`${what}: the focus lands on Preview, never dropped on the body`, async () => {
      await pressLoad(id);
      await page.until(FRAME, 30_000);
      await settled();
      assert.deepEqual(await focus(), { body: false, word: "Preview", chosen: "true", tools: true });
      await page.run("(window.__t.dispose(), true)");
    });
  }

  test("a focus moved on while the page loads stays where it was put", async () => {
    await pressLoad("del_page");
    await page.run("(window.__t.beside.focus(), true)");
    await page.until(FRAME, 30_000);
    await settled();
    assert.equal((await focus()).word, "Beside");
    await page.run("(window.__t.dispose(), true)");
  });
});

// ------------------------------------------------------------------------- #18047: the video card in Chrome

const LAYOUT_ENTRY = `import { render } from "@solidjs/web";
import { Show, createSignal } from "solid-js";
import ${JSON.stringify(resolve(SRC, "design/unified.css"))};
import ${JSON.stringify(resolve(SRC, "deliverables/deliverables.css"))};
import ${JSON.stringify(resolve(SRC, "deliverables/adapters/adapters.css"))};
import ${JSON.stringify(resolve(SRC, "thread/thread-lineage.css"))};
import { audioAdapter, videoAdapter } from ${JSON.stringify(resolve(SRC, "deliverables/adapters/MediaAdapter.tsx"))};
import { DeliverableHostContext } from ${JSON.stringify(resolve(SRC, "deliverables/hostContext.ts"))};
import { useNearViewport } from ${JSON.stringify(resolve(SRC, "deliverables/viewport.ts"))};

const deliverable = { id: "del_v", name: "film.mp4", media_type: "video/mp4", source: { kind: "artifact", attachment: "att_v" }, scope: "owner", revision_count: 1, archived: false, created_at: 0, updated_at: 0, created_by: { kind: "hub" }, rev: 0, created_rev: 0 };
const revision = { id: "rev_v", deliverable: "del_v", seq: 1, state: "committed", parents: [], actor: { kind: "hub" }, created_at: 0, byte_size: 1000 };
const host: any = { toolsMount: () => null, saveSink: null };

/** A card as the Inbox and a thread draw one (its head and its 152px crop), or a Notice Focus frame (panel). */
function frame(placement: "inline" | "panel" | "mobile" | "compare", width: number, height = 400, auto = false) {
  const el = document.createElement("div");
  el.style.cssText = "position:relative;margin:16px";
  if (auto) {
    // A canvas whose height is auto (as WebKit can leave a stretched grid area's child): the adapter's height:100%
    // resolves to nothing, and only the video stage's own floor holds the picture open.
    el.innerHTML = '<div class="dlv-canvas" style="width:' + width + 'px;height:auto;min-height:0;overflow:visible"><div class="t-host"></div></div>';
  } else if (placement === "inline") {
    el.innerHTML = '<article class="dlc" style="width:' + width + 'px;background:var(--u-panel);border-radius:12px"><header class="dlc-head"><span class="dlc-name">film.mp4</span></header><div class="dlc-crop"><div class="dlc-crop-in"><div class="t-host" style="height:100%"></div></div></div></article>';
  } else {
    el.innerHTML = '<div style="width:' + width + 'px;height:' + height + 'px;display:flex;flex-direction:column;border:1px solid var(--u-line)"><div class="t-host" style="flex:1 1 0;min-height:0"></div></div>';
  }
  document.body.append(el);
  return { el, host: el.querySelector(".t-host") as HTMLElement };
}

/** A recording, for an audio card: \`byteSize\` past the waveform's download cap makes it one too big to draw. */
const recording = { ...deliverable, id: "del_a", name: "call.m4a", media_type: "audio/mp4" };

/** What a mount was given beyond its file: notes, read-only, an auto-height canvas; and what it said back. */
type Opts = { notes?: any[]; readOnly?: boolean; auto?: boolean; notesOpen?: boolean };

function mount(placement: "inline" | "panel" | "mobile" | "compare", url: string, width = 640, height = 400, kind: "video" | "audio" = "video", byteSize = 1000, opts: Opts = {}) {
  const f = frame(placement, width, height, !!opts.auto);
  const A: any = kind === "video" ? videoAdapter.Component : audioAdapter.Component;
  const d = kind === "video" ? deliverable : recording;
  const r = { ...revision, deliverable: d.id, byte_size: byteSize };
  const said = { anchors: [] as any[], chosen: [] as string[] };
  const [selected, setSelected] = createSignal<string | null>(null);
  const [active, setActive] = createSignal<any>(null);
  const [notesOpen, setNotesOpen] = createSignal(!!opts.notesOpen);
  const dispose = render(
    () => (
      <DeliverableHostContext value={host}>
        <A
          deliverable={d}
          revision={r}
          fileUrl={url}
          placement={placement}
          theme="dark"
          dimPaper={false}
          readOnly={!!opts.readOnly}
          notes={opts.notes ?? []}
          selectedNoteId={selected()}
          activeSelection={active()}
          notesOpen={notesOpen()}
          onSelectAnchor={(s: any) => (said.anchors.push(s), setActive(s))}
          onNoteSelect={(id: string) => (said.chosen.push(id), setSelected(id))}
          onSaveStateChange={() => {}}
        />
      </DeliverableHostContext>
    ),
    f.host,
  );
  return { el: f.el, said, setActive, setNotesOpen, dispose: () => (dispose(), f.el.remove()) };
}

/** A crop waiting for its file: the bars a card shows (the crop's own stand-in, or DeliverableView's while it opens). */
function skeleton(width = 640) {
  const f = frame("inline", width);
  f.host.outerHTML = '<div class="dlv-state" role="status" aria-label="Opening"><span class="dlv-skel"></span><span class="dlv-skel"></span><span class="dlv-skel"></span></div>';
  return { el: f.el, dispose: () => f.el.remove() };
}

/** A scroller 300px tall holding a crop 2000px down: it opens only once scrolled near (300px ahead). */
function deferred() {
  const el = document.createElement("div");
  el.style.cssText = "height:300px;overflow:auto;position:relative";
  document.body.append(el);
  const Far = () => {
    const [crop, setCrop] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
    const near = useNearViewport(crop);
    return (
      <div style="height:3000px">
        <div style="height:2000px" />
        <div class="far" ref={(x: HTMLElement) => setCrop(x)} style="height:152px">
          <Show when={near()} fallback={<span class="far-wait" />}>
            <span class="far-open" />
          </Show>
        </div>
      </div>
    );
  };
  const dispose = render(() => <Far />, el);
  return { el, dispose: () => (dispose(), el.remove()) };
}

(window as any).__t = { mount, skeleton, deferred };
(window as any).__ready = true;
`;

const LAYOUT_HELPERS = `
  window.__sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  /** A real video made here (a canvas recorded to WebM), fading in from black like a film's first frames. */
  window.__makeVideo = async (w, h, ms = 1200) => {
    const c = document.createElement("canvas");
    c.width = w;
    c.height = h;
    const g = c.getContext("2d");
    const rec = new MediaRecorder(c.captureStream(30), { mimeType: "video/webm" });
    const parts = [];
    rec.ondataavailable = (e) => e.data.size && parts.push(e.data);
    const t0 = performance.now();
    const draw = () => {
      const k = Math.min(1, (performance.now() - t0) / ms);
      g.fillStyle = "rgb(" + Math.round(40 * k) + "," + Math.round(90 * k) + "," + Math.round(160 * k) + ")";
      g.fillRect(0, 0, w, h);
      g.fillStyle = "rgba(255,255,255," + k + ")";
      g.font = Math.round(h / 6) + "px sans-serif";
      g.fillText("Pill", w * 0.1, h * 0.6);
    };
    draw();
    const timer = setInterval(draw, 33);
    rec.start(100);
    await window.__sleep(ms);
    rec.stop();
    await new Promise((r) => (rec.onstop = r));
    clearInterval(timer);
    return URL.createObjectURL(new Blob(parts, { type: "video/webm" }));
  };
  /** A real recording made here: a mono 8 kHz WAV tone of seconds, its length known from its header at once. */
  window.__makeWav = (seconds) => {
    const rate = 8000;
    const n = Math.round(seconds * rate);
    const buf = new DataView(new ArrayBuffer(44 + n * 2));
    const str = (o, t) => [...t].forEach((c, i) => buf.setUint8(o + i, c.charCodeAt(0)));
    str(0, "RIFF"); buf.setUint32(4, 36 + n * 2, true); str(8, "WAVE"); str(12, "fmt ");
    buf.setUint32(16, 16, true); buf.setUint16(20, 1, true); buf.setUint16(22, 1, true); buf.setUint32(24, rate, true);
    buf.setUint32(28, rate * 2, true); buf.setUint16(32, 2, true); buf.setUint16(34, 16, true); str(36, "data"); buf.setUint32(40, n * 2, true);
    for (let i = 0; i < n; i++) buf.setInt16(44 + i * 2, Math.round(Math.sin((i / rate) * 2 * Math.PI * 440) * 12000), true);
    return URL.createObjectURL(new Blob([buf.buffer], { type: "audio/wav" }));
  };
  /** A recorded WebM says no length until read to its end: asked once, as a player would, then back to the start. */
  window.__length = (t) => {
    const v = t.el.querySelector("video");
    if (!v || v.readyState < 1) return false;
    if (!Number.isFinite(v.duration)) {
      v.currentTime = 1e7;
      return false;
    }
    if (v.currentTime > 0 && !v.seeking) v.currentTime = 0;
    return true;
  };
  window.__box = (e) => (e ? (({ top, bottom, left, right, width, height }) => ({ top, bottom, left, right, width, height }))(e.getBoundingClientRect()) : null);
  window.__shown = (e) => !!e && getComputedStyle(e).display !== "none" && e.getBoundingClientRect().height > 0;
  window.__geo = (t) => {
    const q = (s) => t.el.querySelector(s);
    return {
      crop: __box(q(".dlc-crop")),
      stage: __box(q(".dla-media-stage")),
      video: __box(q("video")),
      track: __box(q(".dla-track")),
      tools: __box(q(".dla-tools")),
      review: __box(q(".dla-review")),
      reviewShown: __shown(q(".dla-review")),
      player: !!q("video-player"),
      skinDrawn: !!q("video-skin")?.shadowRoot?.querySelector("media-container"),
      audioOnly: __shown(q(".dla-video-audio")),
      trackShown: __shown(q(".dla-track")),
      toolsShown: __shown(q(".dla-tools")),
      wait: __shown(q(".dla-media-wait")),
      waitMark: __shown(q(".dla-media-wait-i")),
      waitBar: __shown(q(".dla-media-wait-bar")),
      bars: t.el.querySelectorAll(".dla-wave-bar").length,
      barsShown: __shown(q(".dla-wave")),
      ready: q(".dla-media")?.hasAttribute("data-ready") ?? null,
      stageBg: q(".dla-media-stage") ? getComputedStyle(q(".dla-media-stage")).backgroundColor : null,
      waitRole: q(".dla-media-wait")?.getAttribute("role") ?? null,
      badgeShown: __shown(q(".dla-media-badge")),
      badge: q(".dla-media-badge")?.textContent.trim() ?? null,
      readyState: q("video")?.readyState ?? -1,
    };
  };
  /** A computed colour as sRGB bytes, through a canvas (it reads color-mix() and color(srgb …) alike). */
  window.__rgb = (css) => {
    const c = document.createElement("canvas");
    c.width = c.height = 1;
    const g = c.getContext("2d");
    g.fillStyle = css;
    g.fillRect(0, 0, 1, 1);
    return [...g.getImageData(0, 0, 1, 1).data].slice(0, 3);
  };
  /** The brightest channel in the video's frame now (0: nothing drawn), through a canvas. */
  window.__maxRgb = (t) => {
    const v = t.el.querySelector("video");
    if (!v || !v.videoWidth) return 0;
    const c = document.createElement("canvas");
    c.width = 64;
    c.height = 36;
    const g = c.getContext("2d");
    g.drawImage(v, 0, 0, 64, 36);
    return Math.max(...g.getImageData(0, 0, 64, 36).data.filter((_, i) => i % 4 !== 3));
  };
  window.__ratio = (a, b) => {
    const lum = ([r, g, bl]) => [r, g, bl].map((v) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((s, v, i) => s + v * [0.2126, 0.7152, 0.0722][i], 0);
    const [x, y] = [lum(__rgb(a)), lum(__rgb(b))].sort((p, q) => q - p);
    return (x + 0.05) / (y + 0.05);
  };
  true;
`;

/** One note on a film, as JSON for a mount: the review row is drawn while a note shows (`#19158`). */
const ONE_NOTE = JSON.stringify([{ id: "nte_r", selector: { kind: "time", start_us: 200_000 }, body: "r", status: "open", number: 1 }]);

describe("#18047: the video card's loading state, containment and inline glimpse, in Chrome", () => {
  let page;
  let h;
  const J = JSON.stringify;

  before(async () => {
    h = await harness({ "entry.tsx": LAYOUT_ENTRY });
    page = h.page;
    await page.run(LAYOUT_HELPERS);
    // The films come from ffmpeg (FILMS). Without it the page records them, and a film recorded on a busy machine can
    // come out unplayable or a fraction of its length (MediaRecorder gave too little): each is loaded once to check it
    // draws a frame and runs near its length, and recorded again (up to three times) if not, so the tests below test the
    // player, not the recording. What each attempt gave is said in the log.
    for (const [name, w, hh] of [["wide.webm", 1280, 720], ["square.webm", 720, 720]]) {
      const bytes = ffmpegFilm(w, hh);
      if (bytes) FILMS.set(name, bytes);
    }
    console.log(`films by ffmpeg: ${[...FILMS.keys()].join(", ") || "none (the page records them)"}`);
    const made = await page.run(`(async () => {
      // Playable: it draws a frame, and its length (read to its end, as a recorded WebM says none before) is near the
      // 1.2s recorded; a starved recorder can give a tenth of a second, which no seek test can use.
      const playable = (url) => new Promise((r) => {
        const v = document.createElement("video");
        v.muted = true;
        v.preload = "auto";
        const done = (ok) => (clearTimeout(t), r({ ok, len: v.duration }));
        const t = setTimeout(() => done(false), 5000);
        const judge = () => Number.isFinite(v.duration) && done(v.videoWidth > 0 && v.duration >= 0.8);
        v.onloadeddata = () => (Number.isFinite(v.duration) ? judge() : (v.currentTime = 1e7));
        v.ondurationchange = judge;
        v.onerror = () => done(false);
        v.src = url;
      });
      const film = async (w, h, tries) => {
        for (let i = 1; i <= 3; i++) {
          const url = await __makeVideo(w, h);
          const size = (await (await fetch(url)).blob()).size;
          const { ok, len } = await playable(url);
          tries.push({ w, h, i, size, len, ok });
          if (ok) return url;
        }
        return null;
      };
      const tries = [];
      window.__wide = ${J(FILMS.has("wide.webm"))} ? "/film/wide.webm" : await film(1280, 720, tries);
      window.__square = ${J(FILMS.has("square.webm"))} ? "/film/square.webm" : await film(720, 720, tries);
      return { ok: !!window.__wide && !!window.__square, tries };
    })()`);
    console.log(`films: ${JSON.stringify(made.tries)}`);
    assert.ok(made.ok, `the page recorded no playable film in three tries: ${JSON.stringify(made.tries)}`);
  });
  after(async () => {
    await h?.close();
  });
  afterEach(async () => {
    await page.run(`(window.__m?.dispose(), window.__m = null, document.documentElement.removeAttribute("data-mode"), true)`);
    h.release();
  });

  for (const mode of ["ink", "paper"]) {
    test(`a waiting crop's bars stand out from the card and the ground (${mode})`, async () => {
      const r = await page.run(`(() => {
        ${mode === "paper" ? `document.documentElement.dataset.mode = "paper";` : ""}
        window.__m = __t.skeleton();
        const st = getComputedStyle(document.documentElement);
        const state = __m.el.querySelector(".dlv-state");
        const bars = [...__m.el.querySelectorAll(".dlv-skel")];
        const crop = __box(__m.el.querySelector(".dlc-crop"));
        const skel = getComputedStyle(bars[0]).backgroundColor;
        return {
          panel: __ratio(skel, st.getPropertyValue("--u-panel").trim()),
          ground: __ratio(skel, getComputedStyle(state).backgroundColor),
          crop,
          bars: bars.map((b) => __box(b)),
          stateBox: __box(state),
          animation: getComputedStyle(bars[0]).animationName,
        };
      })()`);
      assert.ok(r.panel >= 1.3, `bars against the card's panel: ${r.panel.toFixed(2)}:1`);
      assert.ok(r.ground >= 1.3, `bars against the crop's ground: ${r.ground.toFixed(2)}:1`);
      assert.equal(Math.round(r.crop.height), 152, "the crop keeps its size while it waits");
      assert.ok(Math.abs(r.stateBox.height - r.crop.height) < 1, "the stand-in fills the crop");
      for (const b of r.bars) assert.ok(b.top >= r.crop.top && b.bottom <= r.crop.bottom, "every bar inside the crop");
      const mid = (r.bars[0].top + r.bars.at(-1).bottom) / 2;
      assert.ok(Math.abs(mid - (r.crop.top + r.crop.bottom) / 2) <= 2, `the bars sit in the crop's middle (${mid} vs ${(r.crop.top + r.crop.bottom) / 2})`);
      assert.equal(r.animation, "dlv-skel-pulse", "a quiet pulse where motion is welcome");
    });
  }

  test("inline: the loading surface shows until the video can draw, then the frame alone and a play mark with its length", async () => {
    // A stream that never answers: the loading surface stays, and no timeline or tools show in the crop.
    await page.run(`(window.__m = __t.mount("inline", "/hang/v1"), true)`);
    await page.until(`__geo(__m).video !== null`);
    let g = await page.run(`__geo(__m)`);
    assert.equal(g.wait, true, "the loading surface shows before the metadata");
    assert.equal(g.waitRole, "status");
    assert.equal(g.badgeShown, false, "no play mark before the video can draw");
    assert.equal(g.trackShown, false, "no timeline in a glimpse");
    assert.equal(g.toolsShown, false, "no tools in a glimpse");
    await page.run(`(window.__m.dispose(), window.__m = null, true)`);
    h.release();

    for (const which of ["__wide", "__square"]) {
      await page.run(`(window.__m = __t.mount("inline", window.${which}), true)`);
      await page.until(`!__geo(__m).wait && __geo(__m).badgeShown`);
      await page.until(`__length(__m)`);
      await page.until(`/^\\d+:\\d\\d$/.test(__geo(__m).badge ?? "")`);
      g = await page.run(`__geo(__m)`);
      assert.equal(g.trackShown, false, `${which}: no timeline in a glimpse`);
      assert.equal(g.toolsShown, false, `${which}: no tools in a glimpse`);
      assert.equal(g.player, false, `${which}: no Video.js player in a glimpse: the bare frame`);
      assert.equal(g.reviewShown, false, `${which}: no review row in a glimpse`);
      assert.equal(await page.run(`__m.el.querySelector("video").muted`), true, `${which}: the glimpse is muted`);
      assert.equal(Math.round(g.crop.height), 152);
      assert.ok(g.video.top >= g.crop.top - 0.5 && g.video.bottom <= g.crop.bottom + 0.5, `${which}: the video stays inside the crop ${J(g.video)} in ${J(g.crop)}`);
      assert.ok(g.video.left >= g.crop.left - 0.5 && g.video.right <= g.crop.right + 0.5, `${which}: and inside its width`);
      assert.ok(Math.abs(g.video.height - g.crop.height) < 1, `${which}: the stage is the whole crop, edge to edge`);
      await page.run(`(window.__m.dispose(), window.__m = null, true)`);
    }
  });

  for (const placement of ["inline", "panel"]) {
    test(`#19022 M1 / #19143 M-3: while a ${placement} video waits (Light), the player itself is clear; once it draws, black`, async () => {
      await page.run(`(document.documentElement.dataset.mode = "paper", window.__m = __t.mount(${JSON.stringify(placement)}, "/hang/v5"), true)`);
      await page.until(`__geo(__m).video !== null`);
      let r = await page.run(`({ g: __geo(__m), video: getComputedStyle(__m.el.querySelector("video")).backgroundColor })`);
      assert.equal(r.g.wait, true, "waiting");
      assert.equal(r.g.ready, false);
      assert.equal(r.video, "rgba(0, 0, 0, 0)", "the <video> is transparent beneath the loading surface");
      if (placement === "inline") assert.equal(r.g.stageBg, "rgba(0, 0, 0, 0)", "and so is its stage");
      await page.run(`(window.__m.dispose(), window.__m = null, true)`);
      h.release();
      await page.run(`(window.__m = __t.mount(${JSON.stringify(placement)}, window.__wide), true)`);
      await page.until(`!__geo(__m).wait && __geo(__m).ready`);
      r = await page.run(`({ g: __geo(__m), video: getComputedStyle(__m.el.querySelector("video")).backgroundColor })`);
      assert.equal(r.video, "rgb(0, 0, 0)", "ready: the player's black is back");
      if (placement === "inline") assert.equal(r.g.stageBg, "rgb(0, 0, 0)", "and the inline stage is black");
    });
  }

  test("Step 4 P2-1: an inline recording with no waveform (length unknown, or too big to draw) is plain bars and a play mark, never blank", async () => {
    // Its length never known (the stream never answers): plain bars at once, the mark alone.
    await page.run(`(window.__m = __t.mount("inline", "/hang/a1", 640, 400, "audio"), true)`);
    await page.until(`__geo(__m).bars > 0 && __geo(__m).badgeShown`);
    let g = await page.run(`__geo(__m)`);
    assert.equal(g.bars, 160, "a full row of plain bars");
    assert.equal(g.barsShown, true);
    assert.equal(g.badgeShown, true, "the play mark");
    assert.equal(g.badge, "", "no length while none is known: the mark alone");
    assert.equal(g.trackShown, false, "no timeline in a glimpse");
    assert.equal(g.toolsShown, false, "no tools in a glimpse");
    assert.equal(await page.run(`!!__m.el.querySelector(".dla-wave[data-real]")`), false, "plain, never passed off as the recording's own");
    await page.run(`(window.__m.dispose(), window.__m = null, true)`);
    h.release();

    // A recording past the waveform's download cap (here 100 MiB, its length known): plain bars and the length.
    await page.run(`(window.__m = __t.mount("inline", __makeWav(2), 640, 400, "audio", 100 * 1024 * 1024), true)`);
    await page.until(`/^\\d+:\\d\\d$/.test(__geo(__m).badge ?? "")`);
    g = await page.run(`__geo(__m)`);
    assert.equal(g.badge, "0:02");
    assert.equal(g.bars, 160);
    assert.equal(g.trackShown, false);
    assert.equal(g.toolsShown, false);
    assert.equal(await page.run(`!!__m.el.querySelector(".dla-wave[data-real]")`), false, "too big to decode: never read whole");
    assert.equal(Math.round(g.crop.height), 152, "the crop keeps its size");
    const wave = await page.run(`__box(__m.el.querySelector(".dla-wave"))`);
    assert.ok(wave.top >= g.crop.top && wave.bottom <= g.crop.bottom, `the bars inside the crop ${J(wave)} in ${J(g.crop)}`);
    await page.run(`(window.__m.dispose(), window.__m = null, true)`);

    // In a panel, a recording with no waveform still shows no plain bars: the timeline and tools are there instead.
    await page.run(`(window.__m = __t.mount("panel", "/hang/a2", 640, 400, "audio"), true)`);
    await page.until(`__geo(__m).trackShown`);
    g = await page.run(`__geo(__m)`);
    assert.equal(g.bars, 0, "the panel's timeline stands for it");
    assert.equal(g.badgeShown, false, "the play mark is the glimpse's alone");
  });

  for (const mode of ["ink", "paper"]) {
    test(`Step 4 P2-V1: the loading surface reads as a video on its way, and no black shows behind the crop while it waits (${mode})`, async () => {
      const r = await page.run(`(async () => {
        ${mode === "paper" ? `document.documentElement.dataset.mode = "paper";` : ""}
        window.__m = __t.mount("inline", "/hang/v3");
        await __sleep(150);
        const wait = __m.el.querySelector(".dla-media-wait");
        const mark = __m.el.querySelector(".dla-media-wait-i");
        const bar = __m.el.querySelector(".dla-media-wait-bar");
        // The surface at its least distinct moment: its base colour, never mid-pulse.
        wait.style.animation = "none";
        const base = getComputedStyle(wait).backgroundColor;
        return {
          geo: __geo(__m),
          mark: __ratio(getComputedStyle(mark).backgroundColor, base),
          bar: __ratio(getComputedStyle(bar).backgroundColor, base),
          glyph: __ratio(getComputedStyle(mark).color, getComputedStyle(mark).backgroundColor),
          markBox: __box(mark),
          barBox: __box(bar),
          waitBox: __box(wait),
        };
      })()`);
      assert.equal(r.geo.wait, true);
      assert.equal(r.geo.waitMark, true, "a play mark in the loading surface");
      assert.equal(r.geo.waitBar, true, "a bar under it");
      assert.ok(r.mark >= 1.3, `the mark against the surface: ${r.mark.toFixed(2)}:1`);
      assert.ok(r.bar >= 1.3, `the bar against the surface: ${r.bar.toFixed(2)}:1`);
      assert.ok(r.glyph >= 2.8, `the triangle on the mark (about 3:1, Dark its lowest): ${r.glyph.toFixed(2)}:1`);
      assert.equal(Math.round(r.markBox.width), 36);
      assert.equal(Math.round(r.markBox.height), 36);
      assert.equal(Math.round(r.barBox.width), 64);
      assert.ok(r.barBox.top >= r.markBox.bottom, "the bar under the mark");
      const mid = (r.markBox.top + r.barBox.bottom) / 2;
      assert.ok(Math.abs(mid - (r.waitBox.top + r.waitBox.bottom) / 2) <= 2, "the two sit in the surface's middle");
      assert.equal(r.geo.ready, false);
      assert.match(r.geo.stageBg, /rgba\(0, 0, 0, 0\)|transparent/, `no black stage while it waits: ${r.geo.stageBg}`);
      await page.run(`(window.__m.dispose(), window.__m = null, true)`);
      h.release();

      await page.run(`(window.__m = __t.mount("inline", window.__wide), true)`);
      await page.until(`!__geo(__m).wait && __geo(__m).ready`);
      assert.equal((await page.run(`__geo(__m)`)).stageBg, "rgb(0, 0, 0)", "black behind the frame once it draws");
    });
  }

  test("Step 4 P2-V1: a player that declines even the metadata (idle, nothing read) gives the loading surface up; one still reading keeps it", async () => {
    await page.run(`(window.__m = __t.mount("inline", "/hang/v4"), true)`);
    await page.until(`__geo(__m).video !== null && __geo(__m).wait`);
    // Still reading (NETWORK_LOADING): a slow line, the surface stays.
    await page.run(`(() => {
      const v = __m.el.querySelector("video");
      Object.defineProperty(v, "networkState", { configurable: true, get: () => 2 });
      v.dispatchEvent(new Event("suspend"));
      return true;
    })()`);
    await page.run(`__sleep(100)`);
    assert.equal((await page.run(`__geo(__m)`)).wait, true, "still loading: the surface stays");
    // Idle with nothing (NETWORK_IDLE, readyState 0), as iOS Low Power Mode leaves a preload it declined.
    await page.run(`(() => {
      const v = __m.el.querySelector("video");
      Object.defineProperty(v, "networkState", { configurable: true, get: () => 1 });
      v.dispatchEvent(new Event("suspend"));
      return true;
    })()`);
    await page.until(`!__geo(__m).wait`);
    const g = await page.run(`__geo(__m)`);
    assert.equal(g.badgeShown, true, "the play mark stands for it: a tap plays");
  });

  for (const mode of ["ink", "paper"]) {
    test(`Step 4 P2-V2: a recording's timeline stands out from the player's ground by its tone alone (${mode})`, async () => {
      // A video's timeline is Video.js's now (its scrub bar on its own controls); a recording keeps Pill's.
      const r = await page.run(`(async () => {
        ${mode === "paper" ? `document.documentElement.dataset.mode = "paper";` : ""}
        window.__m = __t.mount("panel", "/hang/a5", 640, 400, "audio");
        await __sleep(150);
        const track = __m.el.querySelector(".dla-track");
        const ground = getComputedStyle(__m.el.querySelector(".dla")).backgroundColor;
        const t = getComputedStyle(track);
        return { fill: __ratio(t.backgroundColor, ground), ring: t.boxShadow };
      })()`);
      // Its fill now does what its edge did (1.2:1, rul_01MACWFTBZBF11Q0BDW97AMY11).
      assert.ok(r.fill >= 1.2, `the timeline's fill against the ground: ${r.fill.toFixed(3)}:1`);
      assert.equal(r.ring, "none", "and no line round it");
    });
  }

  for (const [w, hgt] of [[900, 400], [390, 360]]) {
    test(`panel ${w}x${hgt}: Video.js plays the frame on a definite stage; the review row sits under it, never under the frame`, async () => {
      await page.run(`(window.__m = __t.mount("panel", "/hang/v2", ${w}, ${hgt}), true)`);
      await page.until(`__geo(__m).video !== null`);
      assert.equal((await page.run(`__geo(__m)`)).wait, true, "the loading surface shows in the panel too");
      await page.run(`(window.__m.dispose(), window.__m = null, true)`);
      h.release();

      // A note, so the review row has its chip (`#19158`: an empty row is drawn no more).
      await page.run(`(window.__m = __t.mount("panel", window.__wide, ${w}, ${hgt}, "video", 1000, { notes: ${ONE_NOTE} }), true)`);
      await page.until(`!__geo(__m).wait && __geo(__m).readyState >= 2 && __geo(__m).skinDrawn`);
      const g = await page.run(`__geo(__m)`);
      assert.equal(g.player, true, "a <video-player> holds it");
      assert.equal(g.badgeShown, false, "the play mark is the glimpse's alone");
      assert.equal(g.trackShown, false, "no hand-rolled timeline: the scrub bar is Video.js's");
      assert.equal(g.toolsShown, false, "no hand-rolled playback toolbar");
      assert.equal(g.reviewShown, true, "the review row, with the notes' chips");
      assert.ok(g.video.height >= 200, `the frame is drawn at its floor or more, never collapsed: ${g.video.height}`);
      assert.ok(g.video.bottom <= g.stage.bottom + 0.5 && g.video.top >= g.stage.top - 0.5, `the video stays inside its stage ${J(g.video)} in ${J(g.stage)}`);
      assert.ok(g.stage.bottom <= g.review.top + 0.5, "the stage ends above the review row");
      assert.ok(g.review.height <= 48, `one quiet row: ${g.review.height}`);
      // The skin's own controls: play, the scrub bar, mute and volume, speed (its settings menu), picture-in-picture, full screen.
      const controls = await page.run(`(() => { const r = __m.el.querySelector("video-skin").shadowRoot; return ["media-play-button", "media-time-slider", "media-mute-button", "media-volume-slider", "media-playback-rate-radio-group", "media-pip-button", "media-fullscreen-button"].filter((t) => r.querySelector(t)); })()`);
      assert.deepEqual(controls, ["media-play-button", "media-time-slider", "media-mute-button", "media-volume-slider", "media-playback-rate-radio-group", "media-pip-button", "media-fullscreen-button"], "Video.js draws every playback control");
      assert.equal(await page.run(`__m.el.querySelector("video").controls`), false, "no native controls under the skin");
      // The frame is really drawn: past the film's fade from black.
      await page.run(`(() => { const v = __m.el.querySelector("video"); v.currentTime = Math.min(1, (v.duration || 1.2) - 0.05); return true; })()`);
      await page.until(`__maxRgb(__m) > 0`);
    });
  }

  test("WebKit regression: with the canvas's height auto, the video stage keeps its floor (never 0px)", async () => {
    await page.run(`(window.__m = __t.mount("panel", window.__wide, 640, 400, "video", 1000, { auto: true }), true)`);
    await page.until(`!__geo(__m).wait && __geo(__m).readyState >= 1`);
    const g = await page.run(`__geo(__m)`);
    const canvas = await page.run(`__box(__m.el.querySelector(".dlv-canvas"))`);
    assert.ok(g.stage.height >= 200, `the stage holds its 200px floor: ${J(g.stage)}`);
    assert.ok(g.video.height >= 150, `the video is never collapsed: ${J(g.video)}`);
    assert.ok(canvas.height >= g.stage.height, `the auto canvas grows round it: ${J(canvas)}`);
  });

  test("the loading surface gives way to any sign of playing (play, playing, timeupdate): a playing video is never under it", async () => {
    for (const type of ["play", "playing", "timeupdate"]) {
      await page.run(`(window.__m = __t.mount("panel", "/hang/v6-${type}"), true)`);
      await page.until(`__geo(__m).video !== null && __geo(__m).wait`);
      await page.run(`(__m.el.querySelector("video").dispatchEvent(new Event(${J(type)})), true)`);
      await page.until(`!__geo(__m).wait`);
      assert.equal((await page.run(`__geo(__m)`)).ready, true, `${type}: ready`);
      await page.run(`(window.__m.dispose(), window.__m = null, true)`);
      h.release();
    }
    // The surface never takes a press: it passes to the player beneath.
    await page.run(`(window.__m = __t.mount("panel", "/hang/v7"), true)`);
    await page.until(`__geo(__m).wait`);
    assert.equal(await page.run(`getComputedStyle(__m.el.querySelector(".dla-media-wait")).pointerEvents`), "none");
  });

  test("a video whose picture can't be decoded here (its sound plays, no frame) says so, never blocking the player", async () => {
    // A recording given as a video: the browser reads its sound, and its videoWidth and videoHeight stay 0.
    await page.run(`(window.__m = __t.mount("panel", __makeWav(2), 640, 400), true)`);
    await page.until(`__geo(__m).audioOnly`);
    const r = await page.run(`(() => { const n = __m.el.querySelector(".dla-video-audio"); return { text: n.textContent.trim(), role: n.getAttribute("role"), events: getComputedStyle(n).pointerEvents, flag: __m.el.querySelector(".dla-media").hasAttribute("data-audio-only"), player: !!__m.el.querySelector("video-player") }; })()`);
    assert.equal(r.text, "This browser can’t decode the video track (audio only). Download to watch externally.");
    assert.equal(r.role, "status");
    assert.equal(r.events, "none", "it never takes a press from the player");
    assert.equal(r.flag, true);
    assert.equal(r.player, true, "the player stays: its sound is still controllable");
    await page.run(`(window.__m.dispose(), window.__m = null, true)`);
    h.release();
    // On a phone's Full screen (a narrow stage, where the skin puts picture-in-picture and full screen at its top) the
    // notice sits under those controls, never over them.
    await page.run(`(window.__m = __t.mount("mobile", __makeWav(2), 390, 640), true)`);
    await page.until(`__geo(__m).audioOnly && __geo(__m).skinDrawn`);
    await page.run(`(async () => { const v = __m.el.querySelector("video"); await v.play().catch(() => {}); await __sleep(300); v.pause(); return true; })()`);
    const over = await page.run(`(() => {
      const n = __box(__m.el.querySelector(".dla-video-audio"));
      const top = [...__m.el.querySelector("video-skin").shadowRoot.querySelectorAll(".video-controls-top-controls .media-button")].map((b) => __box(b)).filter((b) => b.width > 0 && b.height > 0);
      return { n, top, hit: top.filter((b) => !(b.bottom <= n.top || b.top >= n.bottom || b.right <= n.left || b.left >= n.right)) };
    })()`);
    assert.equal(over.hit.length, 0, `the notice clear of the skin's top controls: ${J(over)}`);
    await page.run(`(window.__m.dispose(), window.__m = null, true)`);
    h.release();
    // Nor in a card's glimpse (132px of crop): the player in the Side Panel says it.
    await page.run(`(window.__m = __t.mount("inline", __makeWav(2)), true)`);
    await page.until(`__geo(__m).readyState >= 1`);
    await page.run(`(__m.el.querySelector("video").dispatchEvent(new Event("loadeddata")), true)`);
    await page.until(`__m.el.querySelector(".dla-media").hasAttribute("data-audio-only")`);
    assert.equal(await page.run(`!!__m.el.querySelector(".dla-video-audio")`), false, "no audio-only notice in a glimpse, though the view knows");
    await page.run(`(window.__m.dispose(), window.__m = null, true)`);
    h.release();
    // A real picture never says it.
    await page.run(`(window.__m = __t.mount("panel", window.__wide, 640, 400), true)`);
    await page.until(`__geo(__m).readyState >= 2`);
    await page.run(`__sleep(200)`);
    assert.equal((await page.run(`__geo(__m)`)).audioOnly, false);
  });

  test("the review row: the notes' chips seek and choose; with Notes open the playhead anchors, i / o mark a range (not picture-in-picture); no In, Out or Note buttons", async () => {
    const notes = [
      { id: "nte_1", selector: { kind: "time", start_us: 400_000 }, body: "a", status: "open", number: 1 },
      { id: "nte_2", selector: { kind: "time", start_us: 200_000, end_us: 800_000 }, body: "b", status: "resolved", number: 2 },
    ];
    await page.run(`(window.__m = __t.mount("panel", window.__wide, 900, 420, "video", 1000, { notes: ${J(notes)}, notesOpen: true }), true)`);
    await page.until(`__geo(__m).readyState >= 1 && __geo(__m).reviewShown`);
    // A recorded WebM says no length (and so can't be sought) until read to its end: asked once, as a player would.
    await page.until(`__length(__m)`);
    await page.until(`__m.el.querySelector("video").currentTime === 0`);
    let r = await page.run(`(() => [...__m.el.querySelectorAll(".dla-review-chip")].map((c) => ({ text: c.textContent.replace(/\\s+/g, " ").trim(), resolved: c.hasAttribute("data-resolved") })))()`);
    // Whole seconds floored, as the player's own clock reads them (#20062 M7): 0.8s is 0:00, never 0:01.
    assert.deepEqual(r, [{ text: "#1 0:00", resolved: false }, { text: "#2 0:00–0:00", resolved: true }]);
    // `#19158`: the review row holds the chips alone; notes are made in Notes.
    assert.equal(await page.run(`__m.el.querySelectorAll(".dla-review .dla-tool").length`), 0, "no In, Out, Clear or Note buttons");
    assert.equal(await page.run(`__m.el.querySelector(".dla-media").hasAttribute("data-annotating")`), true);
    // Notes open: the playhead is the anchor at once (the moment it stands at).
    await page.until(`__m.said.anchors.length > 0`);
    let last = await page.run(`__m.said.anchors.at(-1)`);
    assert.equal(last.kind, "time");
    assert.equal(last.end_us, undefined, "a moment, no range");
    const diag = `(() => { const v = __m.el.querySelector("video"); const sk = v.seekable; return { t: v.currentTime, d: v.duration, seeking: v.seeking, rs: v.readyState, seekable: [...Array(sk.length)].map((_, i) => [sk.start(i), sk.end(i)]), chosen: __m.said.chosen, videos: __m.el.querySelectorAll("video").length }; })()`;
    const before = await page.run(diag);
    await page.run(`(__m.el.querySelectorAll(".dla-review-chip")[0].click(), true)`);
    const landed = await page.until(`Math.abs(__m.el.querySelector("video").currentTime - 0.4) < 0.05`, 5000).then(() => true, () => false);
    assert.ok(landed, `the chip seeks to its note: before ${J(before)}, after ${J(await page.run(diag))}`);
    assert.deepEqual(await page.run(`__m.said.chosen`), ["nte_1"]);
    await page.until(`__m.el.querySelectorAll(".dla-review-chip")[0].hasAttribute("data-selected")`);
    // The anchor follows the playhead (paused: exactly where it stands).
    await page.until(`Math.abs((__m.said.anchors.at(-1).start_us ?? -1) - 400_000) < 50_000`);
    // `i` on the player marks In: Pill's key, ahead of the skin's picture-in-picture. The anchor is In's moment.
    await page.run(`(() => { const v = __m.el.querySelector("video"); v.currentTime = 0.2; return true; })()`);
    await page.until(`Math.abs(__m.el.querySelector("video").currentTime - 0.2) < 0.05`);
    await page.run(`(() => { __m.el.querySelector("video-skin").shadowRoot.querySelector("media-container").dispatchEvent(new KeyboardEvent("keydown", { key: "i", bubbles: true, composed: true, cancelable: true })); return true; })()`);
    await page.until(`__m.el.querySelector(".dla-media").hasAttribute("data-mark-in")`);
    assert.equal(await page.run(`!!document.pictureInPictureElement`), false, "no picture-in-picture from i");
    await page.run(`(() => { const v = __m.el.querySelector("video"); v.currentTime = 0.6; return true; })()`);
    await page.until(`Math.abs(__m.el.querySelector("video").currentTime - 0.6) < 0.05`);
    await page.run(`(() => { __m.el.querySelector(".dla-media").dispatchEvent(new KeyboardEvent("keydown", { key: "o", bubbles: true, cancelable: true })); return true; })()`);
    // In and Out: the anchor is the range, whole microseconds.
    await page.until(`__m.said.anchors.at(-1).end_us !== undefined`);
    const sel = await page.run(`__m.said.anchors.at(-1)`);
    assert.equal(sel.kind, "time");
    assert.ok(Number.isInteger(sel.start_us) && Number.isInteger(sel.end_us), `whole microseconds: ${J(sel)}`);
    assert.ok(Math.abs(sel.start_us - 200_000) < 50_000 && Math.abs(sel.end_us - 600_000) < 50_000, `the range marked: ${J(sel)}`);
    // The surface lets go of the range (the × on its chip): back to the moment the playhead stands at.
    await page.run(`(__m.setActive(null), true)`);
    await page.until(`!__m.el.querySelector(".dla-media").hasAttribute("data-mark-in") && __m.said.anchors.at(-1).end_us === undefined`);
    // Let go of the moment too: the whole file, until the playhead moves again.
    const count = await page.run(`(__m.setActive(null), __m.said.anchors.length)`);
    await page.run(`__sleep(150)`);
    assert.equal(await page.run(`__m.said.anchors.length`), count, "the whole file: no anchor made while the playhead stays");
    await page.run(`(() => { const v = __m.el.querySelector("video"); v.currentTime = 0.5; return true; })()`);
    await page.until(`__m.said.anchors.length > ${count} && Math.abs(__m.said.anchors.at(-1).start_us - 500_000) < 50_000`);
    // Caps Lock on: "I" marks In as "i" does.
    await page.run(`(__m.el.querySelector(".dla-media").dispatchEvent(new KeyboardEvent("keydown", { key: "I", bubbles: true, cancelable: true })), true)`);
    await page.until(`__m.el.querySelector(".dla-media").hasAttribute("data-mark-in")`);
    // Notes closed: the playhead is no anchor (nothing more is made as it moves).
    await page.run(`(__m.setNotesOpen(false), true)`);
    await page.until(`!__m.el.querySelector(".dla-media").hasAttribute("data-annotating")`);
    await page.run(`(window.__m.dispose(), window.__m = null, true)`);
    h.release();

    // Read-only with no notes: no review row at all. Read-only with notes: the chips alone.
    await page.run(`(window.__m = __t.mount("panel", window.__wide, 640, 400, "video", 1000, { readOnly: true }), true)`);
    await page.until(`__geo(__m).readyState >= 1`);
    assert.equal((await page.run(`__geo(__m)`)).reviewShown, false, "read-only, no notes: no review row");
    await page.run(`(window.__m.dispose(), window.__m = null, true)`);
    h.release();
    await page.run(`(window.__m = __t.mount("panel", window.__wide, 640, 400, "video", 1000, { readOnly: true, notes: ${J(notes.slice(0, 1))} }), true)`);
    await page.until(`__geo(__m).reviewShown`);
    r = await page.run(`({ chips: __m.el.querySelectorAll(".dla-review-chip").length, tools: __m.el.querySelectorAll(".dla-review .dla-tool").length })`);
    assert.deepEqual(r, { chips: 1, tools: 0 }, "read-only: the chips alone");
    await page.run(`(window.__m.dispose(), window.__m = null, true)`);
    h.release();
    // Editable with no notes: no review row either (`#19158`: nothing to press there; Notes makes notes).
    await page.run(`(window.__m = __t.mount("panel", window.__wide, 640, 400, "video", 1000, {}), true)`);
    await page.until(`__geo(__m).readyState >= 1`);
    assert.equal((await page.run(`__geo(__m)`)).reviewShown, false, "editable, no notes: no review row");
  });

  test("under a finger (a phone's Full screen) the skin's buttons are 44px or more, and its bar fits the stage", async () => {
    await page.run(`(window.__m = __t.mount("mobile", window.__wide, 390, 640), true)`);
    await page.until(`__geo(__m).readyState >= 2 && __geo(__m).skinDrawn`);
    // Played a moment and paused: the bar is up.
    await page.run(`(async () => { const v = __m.el.querySelector("video"); v.muted = true; await v.play().catch(() => {}); await __sleep(300); v.pause(); return true; })()`);
    await page.until(`!!__m.el.querySelector("video-skin").shadowRoot.querySelector(".video-controls-content[data-started][data-visible]")`);
    const r = await page.run(`(() => {
      const root = __m.el.querySelector("video-skin").shadowRoot;
      const stage = __box(__m.el.querySelector(".dla-video-stage"));
      const buttons = [...root.querySelectorAll(".media-button")].filter((b) => { const x = b.getBoundingClientRect(); return x.width > 0 && x.height > 0 && getComputedStyle(b).visibility !== "hidden"; });
      return {
        stage,
        sizes: buttons.map((b) => { const x = b.getBoundingClientRect(); return { cls: b.className.split(" ").find((c) => /^media-.*-button$/.test(c)), w: Math.round(x.width), h: Math.round(x.height), left: Math.round(x.left), right: Math.round(x.right) }; }),
      };
    })()`);
    assert.ok(r.sizes.length >= 3, `the bar's buttons are drawn: ${J(r.sizes)}`);
    for (const b of r.sizes) assert.ok(b.w >= 44 && b.h >= 44, `${b.cls} is ${b.w}x${b.h}, under 44px: ${J(r.sizes)}`);
    // The bar fits the stage: every one of its buttons inside it (its container lays out as no box of its own).
    for (const b of r.sizes) assert.ok(b.left >= r.stage.left - 0.5 && b.right <= r.stage.right + 0.5, `${b.cls} inside the stage ${J(r.stage)}: ${J(b)}`);
  });

  test("#20062 M4/M6/M7: one tab stop with its ring inside the stage, no Video.js link in the menu, and Full screen in Pill's words", async () => {
    await page.run(`(window.__m = __t.mount("panel", window.__wide, 640, 400), true)`);
    await page.until(`__geo(__m).readyState >= 1 && __geo(__m).skinDrawn`);
    // The words are a layer Video.js reads as it draws; the fullscreen button's label says when it has.
    await page.until(`/full screen/.test(__m.el.querySelector("video-skin").shadowRoot.querySelector("media-fullscreen-button.media-button")?.getAttribute("aria-label") ?? "")`);
    const r = await page.run(`(async () => {
      const view = __m.el.querySelector(".dla-media");
      const root = __m.el.querySelector("video-skin").shadowRoot;
      const box = root.querySelector("media-container");
      box.focus({ focusVisible: true });
      // The skin moves its ring's offset in a short transition: read where it comes to rest.
      await Promise.all(box.getAnimations().map((a) => a.finished.catch(() => undefined)));
      await __sleep(250);
      const cs = getComputedStyle(box);
      const ring = { visible: box.matches(":focus-visible"), style: cs.outlineStyle, width: cs.outlineWidth, offset: cs.outlineOffset };
      box.blur();
      const menu = root.querySelector("media-context-menu");
      const words = [...root.querySelectorAll("*")].flatMap((e) => [e.getAttribute("aria-label") ?? "", ...[...e.childNodes].filter((n) => n.nodeType === 3).map((n) => n.textContent)]).join(" | ");
      return {
        view: view.tabIndex,
        container: box.tabIndex,
        ring,
        about: !!root.querySelector(".media-context-menu-about, a[href*='videojs.org'], videojs-version"),
        menuItems: menu ? menu.querySelectorAll("[role^=menuitem]").length : -1,
        lastIsRule: menu?.querySelector(".media-context-menu-content")?.lastElementChild?.localName === "media-menu-separator",
        fullscreenWord: /Fullscreen|fullscreen/.test(words),
        fullScreenWord: /Full screen/.test(words),
      };
    })()`);
    assert.equal(r.view, -1, "the view is focusable but no tab stop of its own while the skin is drawn");
    assert.equal(r.container, 0, "the player's container is the one stop");
    assert.deepEqual(r.ring, { visible: true, style: "solid", width: "2px", offset: "-2px" }, "its ring drawn inside its edge, never clipped by the stage");
    assert.equal(r.about, false, "no Video.js link (nor its version) in the right-click menu");
    assert.ok(r.menuItems >= 5, `the menu keeps its own items: ${r.menuItems}`);
    assert.equal(r.lastIsRule, false, "no rule left dangling at the menu's end");
    assert.equal(r.fullscreenWord, false, "never Fullscreen");
    assert.equal(r.fullScreenWord, true, "Full screen, as Pill says it");

    // In full screen the container is the whole screen: no ring round it (#20941 P2-1). Left again whatever happens.
    const fs = await page.run(
      `(async () => {
        const box = __m.el.querySelector("video-skin").shadowRoot.querySelector("media-container");
        box.focus({ focusVisible: true });
        try {
          await box.requestFullscreen();
          await Promise.all(box.getAnimations().map((a) => a.finished.catch(() => undefined)));
          await __sleep(250);
          const cs = getComputedStyle(box);
          return { full: box.matches(":fullscreen"), offset: cs.outlineOffset };
        } catch (e) {
          return { error: String(e) };
        } finally {
          if (document.fullscreenElement) await document.exitFullscreen().catch(() => undefined);
          box.blur();
        }
      })()`,
      { gesture: true },
    );
    assert.equal(fs.full, true, `the container is in full screen: ${JSON.stringify(fs)}`);
    assert.notEqual(fs.offset, "-2px", "no inset ring framing the film in full screen");
    assert.equal(await page.run(`!document.fullscreenElement`), true, "full screen left");
  });

  test("#20060: a host shorter than the stage and the review row scrolls the view; the row is never clipped away", async () => {
    await page.run(`(window.__m = __t.mount("panel", window.__wide, 640, 220, "video", 1000, { notes: ${ONE_NOTE} }), true)`);
    await page.until(`__geo(__m).reviewShown`);
    const r = await page.run(`(() => {
      const view = __m.el.querySelector(".dla-media");
      view.scrollTop = 1e6;
      const v = __box(view);
      const row = __box(__m.el.querySelector(".dla-review"));
      return { overflowY: getComputedStyle(view).overflowY, scrolls: view.scrollHeight > view.clientHeight, view: v, row, stage: __box(__m.el.querySelector(".dla-video-stage")) };
    })()`);
    assert.equal(r.overflowY, "auto");
    assert.equal(r.scrolls, true, "the view scrolls in so short a host");
    assert.ok(r.stage.height >= 200, `the stage keeps its floor: ${J(r.stage)}`);
    assert.ok(r.row.bottom <= r.view.bottom + 0.5 && r.row.top >= r.view.top - 0.5, `the row is reached, whole: ${J(r)}`);
  });

  test("a video is never played elsewhere (Cast, AirPlay): its address is this session's ticket", async () => {
    for (const placement of ["panel", "inline"]) {
      await page.run(`(window.__m = __t.mount(${J(placement)}, window.__wide), true)`);
      await page.until(`__geo(__m).video !== null`);
      const r = await page.run(`(() => { const v = __m.el.querySelector("video"); return { remote: v.disableRemotePlayback, attr: v.hasAttribute("disableremoteplayback"), airplay: v.getAttribute("x-webkit-airplay") }; })()`);
      assert.deepEqual(r, { remote: true, attr: true, airplay: "deny" }, placement);
      await page.run(`(window.__m.dispose(), window.__m = null, true)`);
      h.release();
    }
  });

  test("Compare: a read-only side with no notes keeps an unseen row as tall as the editable side's, so the stages line up", async () => {
    await page.run(`(window.__m = __t.mount("compare", window.__wide, 640, 400, "video", 1000, { readOnly: true }), true)`);
    await page.until(`__geo(__m).video !== null`);
    const ro = await page.run(`(() => { const s = __m.el.querySelector(".dla-review-spacer"); return s ? { hidden: s.getAttribute("aria-hidden"), vis: getComputedStyle(s).visibility, h: Math.round(s.getBoundingClientRect().height), stage: Math.round(__m.el.querySelector(".dla-video-stage").getBoundingClientRect().height) } : null; })()`);
    await page.run(`(window.__m.dispose(), window.__m = null, true)`);
    h.release();
    await page.run(`(window.__m = __t.mount("compare", window.__wide, 640, 400, "video", 1000, { notes: ${ONE_NOTE} }), true)`);
    await page.until(`__geo(__m).reviewShown`);
    const rw = await page.run(`(() => ({ spacer: !!__m.el.querySelector(".dla-review-spacer"), h: Math.round(__m.el.querySelector(".dla-review").getBoundingClientRect().height), stage: Math.round(__m.el.querySelector(".dla-video-stage").getBoundingClientRect().height) }))()`);
    assert.ok(ro, "the read-only side has its spacer");
    assert.equal(ro.hidden, "true");
    assert.equal(ro.vis, "hidden");
    assert.equal(rw.spacer, false, "the side with notes has its real row, no spacer");
    assert.equal(ro.h, rw.h, `the rows are one height: ${J({ ro, rw })}`);
    assert.equal(ro.stage, rw.stage, `the stages are one height: ${J({ ro, rw })}`);
  });

  test("a crop far down a scroller opens only once scrolled near", async () => {
    await page.run(`(window.__m = __t.deferred(), true)`);
    await page.run(`__sleep(300)`);
    assert.equal(await page.run(`!!__m.el.querySelector(".far-wait") && !__m.el.querySelector(".far-open")`), true, "2000px down, it waits");
    // 1500px down, the crop is 200px below what shows: within the 300px ahead, where the browser grows a scroller's clip
    // (`scrollMargin`); one without it counts from the scroller's edge, so it is scrolled into view there.
    const grows = await page.run(`"scrollMargin" in IntersectionObserver.prototype`);
    await page.run(`(__m.el.scrollTop = ${grows ? 1500 : 1900}, true)`);
    await page.until(`!!__m.el.querySelector(".far-open")`, 5_000);
    // Scrolled away again, it stays open.
    await page.run(`(__m.el.scrollTop = 0, true)`);
    await page.run(`__sleep(200)`);
    assert.equal(await page.run(`!!__m.el.querySelector(".far-open")`), true, "once near, it stays open");
  });
});

// ------------------------------------------------------------------------- #19703: when Video.js can't be read

describe("#19703: a video whose player can't be read falls back to the browser's own controls, in Chrome", () => {
  let page;
  let h;

  before(async () => {
    // Video.js's two chunks (`player-…`, `skin-…`) answer 404, as a build replaced under an open app would.
    h = await harness({ "entry.tsx": LAYOUT_ENTRY }, [], { block: /\/assets\/(player|skin)-[^/]*\.js$/ });
    page = h.page;
    await page.run(LAYOUT_HELPERS);
    if (!FILMS.has("wide.webm")) {
      const bytes = ffmpegFilm(1280, 720);
      if (bytes) FILMS.set("wide.webm", bytes);
    }
  });
  after(async () => {
    await h?.close();
  });

  test("the <video> keeps its frame and gets native controls; no Video.js skin, no blank", async (t) => {
    if (!FILMS.has("wide.webm")) return t.skip("no ffmpeg here to make the film");
    await page.run(`(window.__m = __t.mount("panel", "/film/wide.webm", 640, 400, "video", 1000, { notes: ${ONE_NOTE} }), true)`);
    await page.until(`__m.el.querySelector(".dla-media")?.dataset.skin === "off"`);
    await page.until(`__geo(__m).readyState >= 2`);
    const r = await page.run(`(() => { const v = __m.el.querySelector("video"); return { controls: v.controls, defined: !!customElements.get("video-skin"), shadow: !!__m.el.querySelector("video-skin")?.shadowRoot, video: __box(v), stage: __box(__m.el.querySelector(".dla-video-stage")), review: !!__m.el.querySelector(".dla-review") }; })()`);
    assert.equal(r.controls, true, "the browser's own controls");
    assert.equal(r.defined, false, "Video.js was never defined");
    assert.equal(r.shadow, false, "no skin drawn");
    assert.ok(r.video.height >= 200 && Math.abs(r.video.height - r.stage.height) < 1, `the frame fills its stage: ${JSON.stringify(r)}`);
    assert.equal(r.review, true, "the review row (its note's chip) stays");
    assert.ok(h.hits.some((p) => /\/assets\/(player|skin)-/.test(p)), "the player's chunks were asked for (and refused)");
  });
});
