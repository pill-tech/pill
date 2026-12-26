// The phone's app streams a file from the hub's tailnet address when its line runs over home Wi-Fi (waves/active #22036):
//
//   - `fallbackStreamOrigins`: with no stream origin from the line's own way (`lan` end to end, `capacitor://localhost`),
//     the hub's `local`, `tailscale` and `custom` ways the hub answers a stream address from (loopback, or the tailnet
//     over TLS), in that order, none in a state that disowns it; none through a relay.
//   - `probedStream` / the file addresses: a ticket minted once, its address asked by `HEAD` (credentials omitted,
//     `FALLBACK_PROBE_MS` at most, the hub's file only) on each such way; the first that answered streams. None
//     answering, or none worth trying, reads over the line as before, never failing the load; a way that did not
//     answer is passed over for `FALLBACK_MISS_MS` on the same line, and tried again on a new one.
//   - `canStreamCrossOriginMedia`: only the phone's app (`capacitor:`) plays another origin's media from its address
//     itself (`https:`, or this machine's), a video or a recording; `app.pill.link`, the desktop app, other files and
//     downloads are read into this device (`localCopy`), and `DeliverableView` asks it before `localCopy`.

import { beforeEach, describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");

const STUBS = {
  "../sync":
    "const read = (...a) => globalThis.__fb.read(...a); const send = () => ({ answer: Promise.reject(new Error('no line')) }); const status = () => globalThis.__fb.status; const the = () => null; const link = () => globalThis.__fb.line;",
  "../attach/transfer": "const uploadFile = () => Promise.reject(new Error('no upload')); class ReadStopped extends Error { constructor() { super('Stopped reading'); this.name = 'ReadStopped'; } }",
  "../files/threadFile":
    "const readKept = async (thread, attachment, opts) => (globalThis.__fb.calls.push(['kept', thread, attachment, ...(opts ? [Object.keys(opts)] : [])]), opts?.stopped?.() && (globalThis.__fb.stoppedSeen = true), { blob: new Blob(['kept']) }); const readWholeBlob = async (thread, path, opts) => (globalThis.__fb.calls.push(['whole', thread, path, opts]), { blob: new Blob(['node']) });",
  "../md/imageRef": `const SVG_MOST = ${2 * 1024 * 1024};`,
};
const [bridge] = await loadMany(["deliverables/hubBridge"], STUBS);

const PAGE = "capacitor://localhost";
const NODE = "nod_01A";
const PATH = "/Users/me/clip.mp4";
/** The hub's ways on home Wi-Fi with Tailscale on: the line on the local network, end to end. */
const ROUTES = [
  { id: "r_lan", kind: "lan", url: "http://192.168.1.20:7420", state: "ok" },
  { id: "r_ts", kind: "tailscale", url: "wss://hub.example.ts.net", state: "idle" },
  { id: "r_custom", kind: "custom", url: "https://hub.tail", state: "idle" },
  { id: "r_relay", kind: "relay", url: "relay:line" },
];
const on = (id, routes = ROUTES) => ({ activeRouteKind: routes.find((r) => r.id === id).kind, activeRouteId: id, routes });
const TICKET = { url_path: "/files/stream/abc123", ticket: "abc123", expires_at: 0, size: 11_000_000, media_type: "video/mp4", name: "clip.mp4" };
const FILE = { "content-disposition": 'inline; filename="clip.mp4"' };

/** The world: the line's status, what each origin answers a `HEAD` with (`"file"`, `"page"`, `"down"`, `"hang"`). */
function world({ status = on("r_lan"), answers = {}, line = 1 } = {}) {
  const fetches = [];
  const tickets = [];
  const aborted = [];
  globalThis.location = { origin: PAGE, protocol: "capacitor:" };
  globalThis.__fb = {
    calls: [],
    status,
    line,
    read: async (name, args) => {
      assert.equal(name, "files.stream_ticket");
      tickets.push(args);
      return TICKET;
    },
  };
  globalThis.fetch = (url, init = {}) => {
    fetches.push([init.method ?? "GET", String(url), init.credentials]);
    const said = answers[new URL(url).origin] ?? "down";
    if (said === "file") return Promise.resolve(new Response(null, { status: 200, headers: FILE }));
    if (said === "page") return Promise.resolve(new Response("<html>", { status: 200 }));
    if (said === "hang")
      return new Promise((_, reject) =>
        init.signal?.addEventListener("abort", () => (aborted.push(new URL(url).origin), reject(new DOMException("aborted", "AbortError")))),
      );
    return Promise.reject(new TypeError("Load failed"));
  };
  return { fetches, tickets, aborted, setLine: (n) => (globalThis.__fb.line = n) };
}

beforeEach(() => bridge.clearFallbackMisses());

describe("fallbackStreamOrigins: the hub's other ways it answers a stream address from", () => {
  test("lan on capacitor://localhost: the tailnet over TLS and the owner's tailnet name, in order", () => {
    assert.equal(bridge.streamOrigin(on("r_lan"), PAGE), null, "the line's own way gives none");
    assert.deepEqual(bridge.fallbackStreamOrigins(on("r_lan"), PAGE), ["https://hub.example.ts.net", "https://hub.tail"]);
  });

  test("a loopback way first; a plain tailnet way, a LAN address, a disowned way and the relay never", () => {
    const routes = [
      { id: "r_lan", kind: "lan", url: "http://192.168.1.20:7420" },
      { id: "r_ts", kind: "tailscale", url: "ws://100.64.0.10:7420" },
      { id: "r_custom", kind: "custom", url: "https://hub.tail", state: "mismatch" },
      { id: "r_custom2", kind: "custom", url: "https://hub.example.com" },
      { id: "r_local", kind: "local", url: "ws://127.0.0.1:7420" },
      { id: "r_ts2", kind: "tailscale", url: "wss://hub.example.ts.net", state: "failed" },
      { id: "r_relay", kind: "relay", url: "relay:line" },
    ];
    assert.deepEqual(bridge.fallbackStreamOrigins(on("r_lan", routes), PAGE), ["http://127.0.0.1:7420"]);
  });

  test("through a relay none is tried", () => {
    assert.deepEqual(bridge.fallbackStreamOrigins(on("r_relay"), PAGE), []);
  });

  test("the app's single line through pill.link (sync.viaRelay, no ways raced) is a relay too; a way raced wins", () => {
    // Review 1 P1-1 (#22418): `Pill.start` runs one `Line`, so `activeRouteKind` is never set on a phone paired through pill.link.
    assert.equal(bridge.throughRelay({ sync: { viaRelay: true } }), true);
    assert.deepEqual(bridge.fallbackStreamOrigins({ sync: { viaRelay: true }, routes: ROUTES }, PAGE), []);
    assert.equal(bridge.throughRelay({ sync: { viaRelay: false } }), false);
    assert.equal(bridge.throughRelay({ activeRouteKind: "lan", sync: { viaRelay: true } }), false, "the way raced says where the line is");
    assert.equal(bridge.throughRelay({ activeRouteKind: "relay" }), true);
    assert.equal(bridge.throughRelay(null), false);
  });
});

describe("the file addresses: a probed way streams, else the line reads as before", () => {
  test("lan with a reachable TLS tailnet way: one ticket, a HEAD with no credentials, and the tailnet streams", async () => {
    const w = world({ answers: { "https://hub.example.ts.net": "file", "https://hub.tail": "file" } });
    const a = await bridge.nodeFileAddress(NODE, PATH);
    assert.deepEqual(a, { url: "https://hub.example.ts.net/files/stream/abc123", local: false, crossOrigin: true });
    assert.equal(w.tickets.length, 1, "one ticket for every way");
    assert.deepEqual(w.tickets[0].target, { kind: "node", path: PATH, node: NODE });
    assert.ok(w.fetches.every(([m, , c]) => m === "HEAD" && c === "omit"), "a HEAD, credentials omitted");
    assert.deepEqual(globalThis.__fb.calls, [], "nothing read over the line");
  });

  test("the first way down, the second answering: the second streams", async () => {
    world({ answers: { "https://hub.example.ts.net": "down", "https://hub.tail": "file" } });
    const a = await bridge.keptFileAddress("att_01K", "thr_01T", "clip.mp4");
    assert.deepEqual(a, { url: "https://hub.tail/files/stream/abc123", local: false, crossOrigin: true });
  });

  test("a deliverable's revision streams from the probed way, its disposition kept", async () => {
    const w = world({ answers: { "https://hub.example.ts.net": "file" } });
    const d = { id: "del_01A", name: "clip.mp4", media_type: "video/mp4", head_revision: "rev_02", source: { kind: "node", node: NODE, path: PATH } };
    const a = await bridge.fileAddressOf(d, { id: "rev_02", content_ref: { kind: "node_snapshot", node: NODE, path: PATH } }, "inline");
    assert.equal(a.url, "https://hub.example.ts.net/files/stream/abc123");
    assert.deepEqual(w.tickets[0], { target: { kind: "deliverable_revision", deliverable: "del_01A", revision: "rev_02" }, disposition: "inline" });
  });

  test("a way answering with another server's page is no answer: read over the line", async () => {
    world({ answers: { "https://hub.example.ts.net": "page", "https://hub.tail": "page" } });
    const a = await bridge.nodeFileAddress(NODE, PATH);
    assert.equal(a.local, true);
    assert.deepEqual(globalThis.__fb.calls, [["whole", null, PATH, { node: NODE, most: 32 << 20 }]]);
  });

  test("Tailscale off: the probe gives up within FALLBACK_PROBE_MS, the line reads it, and the next open waits on nothing", async () => {
    const w = world({ answers: { "https://hub.example.ts.net": "hang", "https://hub.tail": "hang" } });
    const t0 = Date.now();
    const a = await bridge.nodeFileAddress(NODE, PATH);
    const took = Date.now() - t0;
    assert.equal(a.local, true, "never failing the load");
    assert.ok(took >= bridge.FALLBACK_PROBE_MS - 100 && took < bridge.FALLBACK_PROBE_MS + 1500, `gave up in ${took}ms`);
    assert.deepEqual(globalThis.__fb.calls, [["whole", null, PATH, { node: NODE, most: 32 << 20 }]]);
    // The next open, the same line: no ticket, no probe, straight over the line.
    const before = w.fetches.length;
    const t1 = Date.now();
    await bridge.nodeFileAddress(NODE, PATH);
    assert.ok(Date.now() - t1 < 500, "no wait");
    assert.equal(w.fetches.length, before, "no probe");
    assert.equal(w.tickets.length, 1, "no ticket minted for nothing");
    // A new line tries them again.
    w.setLine(2);
    globalThis.__fb.status = on("r_lan");
    const fetchesBefore = w.fetches.length;
    // Answering now.
    globalThis.fetch = (url, init = {}) => (w.fetches.push([init.method, String(url), init.credentials]), Promise.resolve(new Response(null, { status: 200, headers: FILE })));
    const b = await bridge.nodeFileAddress(NODE, PATH);
    assert.equal(b.url, "https://hub.example.ts.net/files/stream/abc123");
    assert.ok(w.fetches.length > fetchesBefore);
  });

  test("a ticket the hub refuses reads over the line", async () => {
    world({ answers: { "https://hub.example.ts.net": "file" } });
    globalThis.__fb.read = async () => {
      throw new Error("the line dropped");
    };
    const a = await bridge.keptFileAddress("att_01K", "thr_01T", "clip.mp4");
    assert.equal(a.local, true);
    // A preview over the line: its first piece says whether it is within its cap (`overLineCap`).
    assert.deepEqual(globalThis.__fb.calls, [["kept", "thr_01T", "att_01K", ["more"]]]);
  });

  test("the first way in order that answers is taken at once: a later one still asking is let go, and not held against", async () => {
    // Review 1 m1 (#22418): never waiting on a lower way that hangs.
    const routes = [{ id: "r_local", kind: "local", url: "ws://127.0.0.1:7420" }, ...ROUTES];
    const w = world({ status: on("r_lan", routes), answers: { "http://127.0.0.1:7420": "down", "https://hub.example.ts.net": "file", "https://hub.tail": "hang" } });
    const t0 = Date.now();
    const a = await bridge.nodeFileAddress(NODE, PATH);
    assert.ok(Date.now() - t0 < 1_000, `settled in ${Date.now() - t0}ms, never waiting on the way that hangs`);
    assert.equal(a.url, "https://hub.example.ts.net/files/stream/abc123");
    await new Promise((r) => setTimeout(r, 0));
    assert.deepEqual(w.aborted, ["https://hub.tail"], "the ask still out is let go");
    // The next open, the same line: the way that said no is passed over; the one let go is asked again.
    w.fetches.length = 0;
    await bridge.nodeFileAddress(NODE, PATH);
    const asked = w.fetches.map(([, u]) => new URL(u).origin);
    assert.ok(!asked.includes("http://127.0.0.1:7420"), "the way that failed is passed over");
    assert.ok(asked.includes("https://hub.tail"), "the way let go is not held against");
  });

  test("a later way that answers first still waits for an earlier one still asking", async () => {
    world({ answers: { "https://hub.example.ts.net": "hang", "https://hub.tail": "file" } });
    const t0 = Date.now();
    const a = await bridge.nodeFileAddress(NODE, PATH);
    const took = Date.now() - t0;
    assert.equal(a.url, "https://hub.tail/files/stream/abc123", "taken once the earlier one gave up");
    assert.ok(took >= bridge.FALLBACK_PROBE_MS - 100, `waited for the earlier way (${took}ms)`);
  });

  test("through a relay nothing is probed and no ticket minted", async () => {
    const w = world({ status: on("r_relay"), answers: { "https://hub.example.ts.net": "file" } });
    await bridge.keptFileAddress("att_01K", "thr_01T", "clip.mp4");
    assert.equal(w.fetches.length, 0);
    assert.equal(w.tickets.length, 0);
  });

  test("a way the line's own gives (https://hub.tail serving the page) is used as before, never probed", async () => {
    const w = world({ answers: {} });
    globalThis.location = { origin: "https://hub.tail", protocol: "https:" };
    const a = await bridge.nodeFileAddress(NODE, PATH);
    assert.deepEqual(a, { url: "https://hub.tail/files/stream/abc123", local: false, crossOrigin: false });
    assert.equal(w.fetches.length, 0);
  });
});

describe("canStreamCrossOriginMedia: only the phone's app plays another origin's media from its address", () => {
  const URL_TS = "https://hub.example.ts.net/files/stream/abc";
  test("capacitor:, a video or a recording, over https (or this machine's)", () => {
    assert.equal(bridge.canStreamCrossOriginMedia("video/mp4", URL_TS, "capacitor:"), true);
    assert.equal(bridge.canStreamCrossOriginMedia("video/quicktime", URL_TS, "capacitor:"), true);
    assert.equal(bridge.canStreamCrossOriginMedia("audio/mpeg", URL_TS, "capacitor:"), true);
    assert.equal(bridge.canStreamCrossOriginMedia("video/mp4", "http://127.0.0.1:7420/files/stream/abc", "capacitor:"), true);
  });
  test("never another page, another file, plain http to another machine, or a local copy", () => {
    assert.equal(bridge.canStreamCrossOriginMedia("video/mp4", URL_TS, "https:"), false, "app.pill.link");
    assert.equal(bridge.canStreamCrossOriginMedia("video/mp4", URL_TS, "tauri:"), false, "the desktop app");
    assert.equal(bridge.canStreamCrossOriginMedia("video/mp4", URL_TS, null), false);
    assert.equal(bridge.canStreamCrossOriginMedia("image/png", URL_TS, "capacitor:"), false);
    assert.equal(bridge.canStreamCrossOriginMedia("application/pdf", URL_TS, "capacitor:"), false);
    assert.equal(bridge.canStreamCrossOriginMedia(undefined, URL_TS, "capacitor:"), false);
    assert.equal(bridge.canStreamCrossOriginMedia("video/mp4", "http://100.64.0.10:7420/files/stream/abc", "capacitor:"), false);
    assert.equal(bridge.canStreamCrossOriginMedia("video/mp4", "blob:capacitor://localhost/x", "capacitor:"), false);
    assert.equal(bridge.canStreamCrossOriginMedia("video/mp4", "not a url", "capacitor:"), false);
  });
  test("its page's protocol is read from location when not given", () => {
    globalThis.location = { origin: PAGE, protocol: "capacitor:" };
    assert.equal(bridge.canStreamCrossOriginMedia("video/mp4", URL_TS), true);
    globalThis.location = { origin: "https://app.pill.link", protocol: "https:" };
    assert.equal(bridge.canStreamCrossOriginMedia("video/mp4", URL_TS), false);
  });
  test("canStreamCrossOriginPdf: a PDF from an https address (or this machine's) is read by range from it, anywhere", () => {
    assert.equal(bridge.canStreamCrossOriginPdf("application/pdf", URL_TS), true);
    assert.equal(bridge.canStreamCrossOriginPdf("application/pdf", "http://127.0.0.1:7777/files/stream/x"), true);
    assert.equal(bridge.canStreamCrossOriginPdf("application/pdf", "http://192.168.1.4:7777/files/stream/x"), false, "a LAN http address is mixed content: copied as before");
    assert.equal(bridge.canStreamCrossOriginPdf("video/mp4", URL_TS), false, "media keeps its own rule");
    assert.equal(bridge.canStreamCrossOriginPdf("application/pdf", "blob:https://x/1"), false);
    assert.equal(bridge.canStreamCrossOriginPdf("application/pdf", "not a url"), false);
  });
  test("DeliverableView asks it before reading media into this device; a download is always read in", () => {
    const src = readFileSync(resolve(SRC, "deliverables/DeliverableView.tsx"), "utf8");
    assert.match(src, /a\.crossOrigin && disposition !== "attachment" && !unread && !canStreamCrossOriginMedia\(r\.media_type, a\.url\) && !canStreamCrossOriginPdf\(r\.media_type, a\.url\) \? localCopy\(a\.url, r\.media_type, following\) : a/);
  });
});

describe("a thread's card past what a card reads", () => {
  const MiB = 1 << 20;
  const away = { url: "https://hub.example.ts.net/files/stream/abc", crossOrigin: true };
  const file = (name, media_type) => ({ name, media_type });
  test("a video or a recording on another origin has no player here: its kind and size are said, never a fault of its format", () => {
    globalThis.location = { origin: "https://app.pill.link", protocol: "https:" };
    assert.equal(bridge.cardCannotPlay(away, file("clip.mp4", "video/mp4")), true);
    assert.equal(bridge.cardCannotPlay(away, file("clip.mov", "application/octet-stream")), true, "as its viewer is chosen: by its name");
    assert.equal(bridge.cardCannotPlay(away, file("call.m4a", "audio/mp4")), true);
    assert.equal(bridge.cardCannotPlay({ ...away, crossOrigin: false }, file("clip.mp4", "video/mp4")), false, "the page's own origin plays");
    assert.equal(bridge.cardCannotPlay(away, file("shot.png", "image/png")), false, "a picture says so itself");
    globalThis.location = { origin: PAGE, protocol: "capacitor:" };
    assert.equal(bridge.cardCannotPlay(away, file("clip.mp4", "video/mp4")), false, "the phone's app plays from the address");
  });
  test("DeliverableView says so before any player is mounted, as a card's file refused for its size is, and never of a download", () => {
    const src = readFileSync(resolve(SRC, "deliverables/DeliverableView.tsx"), "utf8");
    assert.match(src, /return at\.then\(\(a\) => \{\s*if \(unread && disposition !== "attachment" && cardCannotPlay\(a, r\)\) throw new Error\(TOO_LARGE_TO_SHOW\);/);
    assert.match(src, /\) : tooLargeHere\(why\(\)\) \? \([^]{0,200}?<FileTile kind=\{stateKind\(\)\} icon=\{stateIcon\(\)\} size=\{wanted\(\)\?\.byte_size \?\? null\} inline \/>/);
  });
  test("cardSaysSize: which cards say a size alone, told before the file is opened", () => {
    const at = (name, mb, reach, mime = "") => bridge.cardSaysSize(file(name, mime), mb * MiB, reach);
    // The page's own origin: what each viewer says for itself in a card.
    for (const [name, mb, said] of [["a.html", 14, true], ["a.html", 5, true], ["a.html", 3, false], ["a.svg", 9, true], ["a.svg", 6, false], ["a.json", 9, true], ["a.csv", 40, false], ["a.ndjson", 40, false], ["a.glb", 9, true], ["a.xlsx", 9, true], ["a.xlsx", 7, false], ["a.png", 40, false], ["a.mp4", 400, false], ["a.md", 40, false], ["a.log", 40, false], ["a.pdf", 40, false]]) assert.equal(at(name, mb, "page"), said, `${name} ${mb} MB`);
    // Another origin's: no picture or player here loads it.
    for (const [name, mb, said] of [["a.png", 9, true], ["a.png", 7, false], ["a.mp4", 9, true], ["a.m4a", 9, true], ["a.mp4", 7, false], ["a.csv", 40, false], ["a.pdf", 40, false]]) assert.equal(at(name, mb, "elsewhere"), said, `${name} ${mb} MB, elsewhere`);
    // Over the line a card is read less of.
    for (const [name, mb, said] of [["a.html", 2, true], ["a.html", 0.5, false], ["a.svg", 3, true], ["a.png", 9, true], ["a.mp4", 40, false], ["a.md", 40, false]]) assert.equal(at(name, mb, "line"), said, `${name} ${mb} MB, over the line`);
    for (const none of [null, undefined, 0]) assert.equal(bridge.cardSaysSize(file("a.html"), none, "page"), false, "not known yet: as any file's card");
  });
  test("fileReach: the page's own origin, another, or the line alone", () => {
    globalThis.location = { origin: "https://app.pill.link", protocol: "https:" };
    assert.equal(bridge.fileReach(on("r_custom"), "https://app.pill.link"), "elsewhere");
    assert.equal(bridge.fileReach(on("r_relay"), "https://app.pill.link"), "line");
    globalThis.location = { origin: "https://hub.tail", protocol: "https:" };
    assert.equal(bridge.fileReach(on("r_custom"), "https://hub.tail"), "page");
    globalThis.location = { origin: PAGE, protocol: "capacitor:" };
    assert.equal(bridge.fileReach(on("r_custom"), PAGE), "page", "the phone's app loads from the hub's address as from its own");
    assert.equal(bridge.fileReach(on("r_lan"), PAGE), "page", "on home Wi-Fi, from the tailnet address its files stream from");
    assert.equal(bridge.fileReach(on("r_relay"), PAGE), "line");
    assert.equal(bridge.fileReach(on("r_lan", ROUTES.filter((r) => r.id === "r_lan")), PAGE), "line", "no other way to stream from");
  });
  test("the phone's app on home Wi-Fi: a large video's or picture's card is a full crop, as it is on the tailnet", () => {
    globalThis.location = { origin: PAGE, protocol: "capacitor:" };
    for (const way of ["r_lan", "r_custom"]) {
      const reach = bridge.fileReach(on(way), PAGE);
      assert.equal(bridge.cardSaysSize(file("clip.mp4", "video/mp4"), 9 * MiB, reach), false, `the video, ${way}`);
      assert.equal(bridge.cardSaysSize(file("shot.png", "image/png"), 9 * MiB, reach), false, `the picture, ${way}`);
      assert.equal(bridge.cardSaysSize(file("a.html", "text/html"), 14 * MiB, reach), true, `a page still says its size, ${way}`);
    }
  });
});

test("a copy whose request stalls is let go of at once, before its first piece", async () => {
  world();
  let asked = null;
  globalThis.fetch = (url, init = {}) => ((asked = init.signal), new Promise((_, reject) => init.signal?.addEventListener("abort", () => reject(new DOMException("aborted", "AbortError")))));
  const ctl = new AbortController();
  const read = bridge.localCopy("https://hub.tail/files/stream/abc", "text/html", { stopped: () => ctl.signal.aborted, signal: ctl.signal });
  ctl.abort();
  await assert.rejects(read, (e) => e.name === "AbortError");
  assert.equal(asked, ctl.signal);
});

describe("a read over the line is given its view's stop (addendum, #22036)", () => {
  const stopped = () => true;
  test("readOverLine passes stopped to a node file's read and a kept file's read; none when none is given", async () => {
    world({ status: on("r_relay") });
    await bridge.readOverLine({ kind: "node", node: NODE, path: PATH }, null, null, { stopped });
    await bridge.readOverLine({ kind: "attachment", attachment: "att_01K", thread: "thr_01T" }, null, null, { stopped });
    await bridge.readOverLine({ kind: "node", node: NODE, path: PATH }, null);
    assert.deepEqual(globalThis.__fb.calls, [
      ["whole", null, PATH, { node: NODE, stopped }],
      ["kept", "thr_01T", "att_01K", ["stopped"]],
      ["whole", null, PATH, { node: NODE }],
    ]);
    assert.equal(globalThis.__fb.stoppedSeen, true);
  });

  test("the file addresses pass it on when they read over the line", async () => {
    world({ status: on("r_relay") });
    await bridge.nodeFileAddress(NODE, PATH, null, { stopped });
    await bridge.keptFileAddress("att_01K", "thr_01T", "clip.mp4", { stopped });
    const d = { id: "del_01A", name: "clip.zip", media_type: "application/zip", head_revision: "rev_02", source: { kind: "node", node: NODE, path: PATH } };
    await bridge.fileAddressOf(d, { id: "rev_02", content_ref: { kind: "node_snapshot", node: NODE, path: PATH } }, undefined, { stopped });
    assert.deepEqual(globalThis.__fb.calls, [
      ["whole", null, PATH, { node: NODE, most: 32 << 20, stopped }],
      ["kept", "thr_01T", "att_01K", ["stopped", "more"]],
      ["whole", null, PATH, { node: NODE, most: 32 << 20, stopped }],
    ]);
  });

  test("a video, a recording or a PDF read by range over the line, its view stopped: ReadStopped, never read whole (#31391 M5)", async () => {
    world({ status: on("r_relay") });
    const d = { id: "del_01A", name: "clip.mp4", media_type: "video/mp4", head_revision: "rev_02", source: { kind: "node", node: NODE, path: PATH } };
    await assert.rejects(bridge.fileAddressOf(d, { id: "rev_02", content_ref: { kind: "node_snapshot", node: NODE, path: PATH } }, undefined, { stopped }), (e) => e.name === "ReadStopped");
    await assert.rejects(bridge.keptFileAddress("att_01K", "thr_01T", "deck.pdf", { stopped, mediaType: "application/pdf" }), (e) => e.name === "ReadStopped");
    assert.deepEqual(globalThis.__fb.calls, [], "nothing read whole");
  });
});
