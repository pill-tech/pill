// Deliverables that would not load on a phone, the local network, a relay or `https://hub.tail` (waves/active #18439),
// checked by behaviour:
//
//   - `streamOrigin`: a line that raced onto a local network way or a plain `ws://` tailnet way still streams from the
//     page's own origin when the hub serves that page (loopback, or the tailnet over TLS, on a host of its own ways);
//     never a relay, a plain `http://` page on the local network, or a page another host serves.
//   - `readOverLine` / `fileAddressOf`: with no direct way, the head of a deliverable whose source is a file on a machine
//     is that file now, read over the line (`file_stream.rs` `deliverable_read`), a preview within `overLineCap`; an older
//     revision, a snapshot, another file or an inline patch is still refused (`#13256` P1-6).
//   - `loadReason` / `loadErrorMessage` / `deliverableReason`: why a file did not load, only in words this app knows (an
//     allowlist); anything else (an exception, a store's error, a path) is said as the connection. Every host's
//     `ReaderTrouble` is given the reason.

import { beforeEach, describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (rel) => readFileSync(resolve(SRC, rel), "utf8");

const SVG_MOST = 2 * 1024 * 1024;

const STUBS = {
  "../sync":
    "const read = (...a) => globalThis.__ld.read(...a); const send = () => ({ answer: Promise.reject(new Error('no line')) }); const status = () => globalThis.__ld.status; const the = () => null;",
  "../attach/transfer": "const uploadFile = () => Promise.reject(new Error('no upload')); class ReadStopped extends Error { constructor() { super('Stopped reading'); this.name = 'ReadStopped'; } }",
  "../files/threadFile":
    "const readKept = async (thread, attachment) => (globalThis.__ld.calls.push(['kept', thread, attachment]), { blob: new Blob(['kept']) }); const readWholeBlob = async (thread, path, opts) => (globalThis.__ld.calls.push(['whole', thread, path, opts]), { blob: new Blob(['node']) });",
  "../md/imageRef": `const SVG_MOST = ${SVG_MOST};`,
};
const [bridge] = await loadMany(["deliverables/hubBridge"], STUBS);
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const [trouble] = await loadMany(["deliverables/openTrouble"], { "solid-js": `import { createEffect, createSignal, untrack } from ${JSON.stringify(SOLID)};` });

/** The hub's ways as `hub.tail`'s hub advertises them, the line on `kind`. */
const ROUTES = [
  { id: "r_lan", kind: "lan", url: "http://192.168.1.20:7420" },
  { id: "r_ts", kind: "tailscale", url: "http://100.64.0.10:7420" },
  { id: "r_custom", kind: "custom", url: "https://hub.tail" },
  { id: "r_relay", kind: "relay", url: "relay:line" },
];
const on = (id, routes = ROUTES) => ({ activeRouteKind: routes.find((r) => r.id === id).kind, activeRouteId: id, routes });

describe("streamOrigin: the page's own origin when the hub serves it", () => {
  test("a local network or plain ws:// tailnet way on https://hub.tail streams from https://hub.tail", () => {
    assert.equal(bridge.streamOrigin(on("r_lan"), "https://hub.tail"), "https://hub.tail");
    assert.equal(bridge.streamOrigin(on("r_ts"), "https://hub.tail"), "https://hub.tail");
    const ws = [{ id: "r_ts", kind: "tailscale", url: "ws://100.64.0.10:7420/" }, { id: "r_c", kind: "custom", url: "wss://hub.tail/feed" }];
    assert.equal(bridge.streamOrigin(on("r_ts", ws), "https://hub.tail"), "https://hub.tail");
  });

  test("a page another host serves, or one the hub names no way to, reads over the line", () => {
    assert.equal(bridge.streamOrigin(on("r_lan"), "capacitor://localhost"), null);
    assert.equal(bridge.streamOrigin(on("r_lan"), "https://app.pill.link"), null);
    assert.equal(bridge.streamOrigin(on("r_lan"), null), null);
    const noTail = ROUTES.filter((r) => r.kind !== "custom");
    assert.equal(bridge.streamOrigin(on("r_lan", noTail), "https://hub.tail"), null, "no way of the hub's is on hub.tail");
    assert.equal(bridge.streamOrigin(on("r_ts", noTail), "https://hub.tail"), null);
    assert.equal(bridge.streamOrigin(on("r_lan"), "https://other.tail"), null, "another tailnet host");
  });

  test("a relay never streams, whatever the page", () => {
    assert.equal(bridge.streamOrigin(on("r_relay"), "https://hub.tail"), null);
    assert.equal(bridge.streamOrigin(on("r_relay"), "http://localhost:7420"), null);
  });

  test("a plain http:// page on the local network or the tailnet never streams", () => {
    assert.equal(bridge.streamOrigin(on("r_lan"), "http://192.168.1.20:7420"), null);
    assert.equal(bridge.streamOrigin(on("r_ts"), "http://100.64.0.10:7420"), null, "the tailnet only over TLS");
    const plainTail = [{ id: "r_lan", kind: "lan", url: "http://192.168.1.20:7420" }, { id: "r_c", kind: "custom", url: "http://hub.tail" }];
    assert.equal(bridge.streamOrigin(on("r_lan", plainTail), "http://hub.tail"), null);
  });

  test("a loopback page the hub serves streams from itself; a relay's way names no host", () => {
    const local = [{ id: "r_lan", kind: "lan", url: "http://192.168.1.20:7420" }, { id: "r_l", kind: "local", url: "ws://localhost:7420/" }];
    assert.equal(bridge.streamOrigin(on("r_lan", local), "http://localhost:7420"), "http://localhost:7420");
    assert.equal(bridge.streamOrigin(on("r_lan", local), "http://localhost:5173"), null, "another port is another server");
    const relayed = [{ id: "r_lan", kind: "lan", url: "http://192.168.1.20:7420" }, { id: "r_r", kind: "relay", url: "wss://hub.tail/relay" }];
    assert.equal(bridge.streamOrigin(on("r_lan", relayed), "https://hub.tail"), null, "a relay's address is no way of the hub's");
  });

  test("a way owns the page only at the page's own origin: scheme and port too", () => {
    const plain = [{ id: "r_lan", kind: "lan", url: "http://192.168.1.20:7420" }, { id: "r_c", kind: "custom", url: "http://hub.tail" }];
    assert.equal(bridge.streamOrigin(on("r_lan", plain), "https://hub.tail"), null, "http://hub.tail (:80) is not https://hub.tail (:443)");
    const ws = [{ id: "r_lan", kind: "lan", url: "http://192.168.1.20:7420" }, { id: "r_c", kind: "custom", url: "ws://hub.tail/feed" }];
    assert.equal(bridge.streamOrigin(on("r_lan", ws), "https://hub.tail"), null, "ws://hub.tail is not https://hub.tail");
    const port = [{ id: "r_lan", kind: "lan", url: "http://192.168.1.20:7420" }, { id: "r_c", kind: "custom", url: "wss://hub.tail:8443/" }];
    assert.equal(bridge.streamOrigin(on("r_lan", port), "https://hub.tail"), null, "another port");
    assert.equal(bridge.streamOrigin(on("r_lan", port), "https://hub.tail:8443"), "https://hub.tail:8443");
    const dflt = [{ id: "r_lan", kind: "lan", url: "http://192.168.1.20:7420" }, { id: "r_c", kind: "custom", url: "wss://hub.tail:443/feed" }];
    assert.equal(bridge.streamOrigin(on("r_lan", dflt), "https://hub.tail"), "https://hub.tail", "wss:443 is https://hub.tail");
  });

  test("a way found to be another hub's owns nothing", () => {
    const other = [{ id: "r_lan", kind: "lan", url: "http://192.168.1.20:7420", state: "ok" }, { id: "r_c", kind: "custom", url: "https://hub.tail", state: "mismatch" }];
    assert.equal(bridge.streamOrigin(on("r_lan", other), "https://hub.tail"), null);
    const fine = [{ id: "r_lan", kind: "lan", url: "http://192.168.1.20:7420", state: "ok" }, { id: "r_c", kind: "custom", url: "https://hub.tail", state: "blocked" }];
    assert.equal(bridge.streamOrigin(on("r_lan", fine), "https://hub.tail"), "https://hub.tail", "a way the page blocks is still the hub's");
  });

  test("the active way still comes first", () => {
    assert.equal(bridge.streamOrigin(on("r_custom"), "https://hub.tail"), "https://hub.tail");
    assert.equal(bridge.streamOrigin(on("r_custom"), "capacitor://localhost"), "https://hub.tail");
    assert.equal(bridge.streamOrigin(null, "https://hub.tail"), null);
  });
});

// ------------------------------------------------------------------------------------------ over the line

const NODE = "nod_01HOME";
const PATH = "/Users/me/Reports/Q3 brief.docx";
const deliverable = (over = {}) => ({
  id: "del_01A",
  thread: "thr_01T",
  project: "prj_01P",
  name: "Q3 brief.docx",
  media_type: "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
  source: { kind: "node", node: NODE, path: PATH },
  head_revision: "rev_02",
  ...over,
});
const revision = (id, content_ref) => ({ id, content_ref });

beforeEach(() => {
  globalThis.__ld = {
    calls: [],
    status: on("r_relay"),
    read: async (name) => {
      throw new Error(`no direct way: ${name}`);
    },
  };
});

describe("readOverLine: a node file's head is that file now; nothing else is drawn under a revision's name", () => {
  test("the head, naming the deliverable's own file with no snapshot, is read from its machine over the line", async () => {
    const d = deliverable();
    const a = await bridge.fileAddressOf(d, revision("rev_02", { kind: "node_snapshot", node: NODE, path: ` ${PATH} ` }));
    assert.equal(a.local, true);
    assert.match(a.url, /^blob:/);
    // A preview: an Office file is read to 8 MiB at most over the line (`overLineCap`, DL-2C follow-up R3).
    assert.deepEqual(globalThis.__ld.calls, [["whole", null, PATH, { node: NODE, most: 8 << 20 }]], "the member's own read, never the thread's (its kept copy)");
  });

  test("the head is read with no thread even when the deliverable's thread is named, or passed alone", async () => {
    const d = deliverable({ thread: "thr_01STAGED" });
    const rev = revision("rev_02", { kind: "node_snapshot", node: NODE, path: PATH });
    await bridge.readOverLine({ kind: "deliverable_revision", deliverable: d.id, revision: "rev_02" }, rev, d);
    await bridge.readOverLine({ kind: "deliverable_revision", deliverable: d.id }, rev, d);
    assert.deepEqual(globalThis.__ld.calls, [["whole", null, PATH, { node: NODE }], ["whole", null, PATH, { node: NODE }]]);
  });

  test("an SVG head is shown from SVG_MOST at most over the line (`overLineCap`); a read with no cap, a download's, is any size", async () => {
    const svg = "/Users/me/art/logo.svg";
    const d = deliverable({ name: "logo.svg", media_type: "image/svg+xml", source: { kind: "node", node: NODE, path: svg } });
    await bridge.fileAddressOf(d, revision("rev_02", { kind: "node_snapshot", node: NODE, path: svg }));
    assert.deepEqual(globalThis.__ld.calls, [["whole", null, svg, { node: NODE, most: SVG_MOST }]]);
    globalThis.__ld.calls.length = 0;
    await bridge.nodeFileAddress(NODE, "/a/b.SVGZ");
    assert.deepEqual(globalThis.__ld.calls, [["whole", null, "/a/b.SVGZ", { node: NODE, most: SVG_MOST }]]);
    globalThis.__ld.calls.length = 0;
    await bridge.readOverLine({ kind: "node", node: NODE, path: "/a/b.SVGZ" }, null);
    assert.deepEqual(globalThis.__ld.calls, [["whole", null, "/a/b.SVGZ", { node: NODE }]]);
  });

  const refused = async (d, rev, target) => {
    await assert.rejects(target ? bridge.readOverLine(target, rev, d) : bridge.fileAddressOf(d, rev), (e) => e.message === bridge.OVER_LINE_REFUSAL);
    assert.deepEqual(globalThis.__ld.calls, [], "nothing was read");
  };

  test("an older revision on its machine is refused", async () => {
    await refused(deliverable(), revision("rev_01", { kind: "node_snapshot", node: NODE, path: PATH }));
  });

  test("a snapshot is refused, even at the head", async () => {
    await refused(deliverable(), revision("rev_02", { kind: "node_snapshot", node: NODE, path: PATH, snapshot_id: "snap_1" }));
  });

  test("a head naming another file or machine is refused", async () => {
    await refused(deliverable(), revision("rev_02", { kind: "node_snapshot", node: NODE, path: "/etc/passwd" }));
    await refused(deliverable(), revision("rev_02", { kind: "node_snapshot", node: "nod_01OTHER", path: PATH }));
    await refused(deliverable({ source: { kind: "artifact", attachment: "att_01X" } }), revision("rev_02", { kind: "node_snapshot", node: NODE, path: PATH }));
  });

  test("an inline patch, a deliverable with no head, and a revision not the one asked for are refused", async () => {
    await refused(deliverable(), revision("rev_02", { kind: "inline_patch" }));
    await refused(deliverable({ head_revision: undefined }), revision("rev_02", { kind: "node_snapshot", node: NODE, path: PATH }), { kind: "deliverable_revision", deliverable: "del_01A", revision: "rev_02" });
    await refused(deliverable(), revision("rev_02", { kind: "node_snapshot", node: NODE, path: PATH }), { kind: "deliverable_revision", deliverable: "del_01A", revision: "rev_01" });
    await refused(deliverable(), "rev_02");
  });

  test("a kept copy is read as before, with the thread alone or the deliverable", async () => {
    const rev = revision("rev_01", { kind: "attachment", attachment: "att_01K" });
    const target = { kind: "deliverable_revision", deliverable: "del_01A", revision: "rev_01" };
    await bridge.readOverLine(target, rev, "thr_01T");
    await bridge.readOverLine(target, rev, deliverable());
    assert.deepEqual(globalThis.__ld.calls, [["kept", "thr_01T", "att_01K"], ["kept", "thr_01T", "att_01K"]]);
  });

  test("with a direct way the head streams from the hub, never read over the line", async () => {
    globalThis.location = { origin: "https://hub.tail" };
    globalThis.__ld.status = on("r_lan");
    globalThis.__ld.read = async (name, args) => {
      assert.equal(name, "files.stream_ticket");
      assert.deepEqual(args.target, { kind: "deliverable_revision", deliverable: "del_01A", revision: "rev_02" });
      return { url_path: "/files/stream/t", ticket: "t", expires_at: 0, size: 1, media_type: "x", name: "x" };
    };
    try {
      const a = await bridge.fileAddressOf(deliverable(), revision("rev_02", { kind: "node_snapshot", node: NODE, path: PATH }));
      assert.deepEqual(a, { url: "https://hub.tail/files/stream/t", local: false, crossOrigin: false });
      assert.deepEqual(globalThis.__ld.calls, []);
    } finally {
      delete globalThis.location;
    }
  });
});

// ------------------------------------------------------------------------------------------ why it failed

describe("loadReason / loadErrorMessage: why a file did not load, only in words this app knows", () => {
  test("the allowlist, each in the app's words", () => {
    const cases = [
      [bridge.OVER_LINE_REFUSAL, "This version can only be opened where the hub is reached directly."],
      ["The file's address ran out. Try again.", "Its address ran out. Try again."],
      ["Home server is offline", "Its machine is offline. It shows again once the machine is back."],
      ["the machine did not answer", "Its machine is offline. It shows again once the machine is back."],
      ["that revision's bytes are a snapshot kept on its machine: restore it to read it", "This version is a snapshot kept on its machine."],
      ["that revision names a file other than the deliverable's own: it is not streamed", "This version names another file, so it is not shown."],
      ["the synced copy was removed: Pull a copy from Google to inspect or co-edit in Pill", "Its synced copy is no longer kept here."],
      ["att_01ABCDEF is no longer kept", "It may have been moved or removed."],
      ["that file is kept on another machine", "This file is kept on another machine."],
      ["Too large to show", "It is past the hub's size limit."],
      ["the file is over 64 MiB", "It is past the hub's size limit."],
      ["del_01ABCD has no revision rev_01WXYZ", "It may have been moved or removed."],
      ["/Users/me/a.docx: No such file or directory (os error 2)", "It may have been moved or removed."],
      ["/Users/me/a.docx: Permission denied (os error 13)", "Its machine refused to read it."],
    ];
    for (const [why, said] of cases) assert.equal(bridge.loadReason(why), said, why);
    assert.equal(bridge.loadErrorMessage("Q3 brief.docx", bridge.OVER_LINE_REFUSAL), "Q3 brief.docx did not load. This version can only be opened where the hub is reached directly.");
    assert.doesNotMatch(bridge.loadReason("that revision's bytes are a snapshot kept on its machine: restore it to read it"), /restore/i, "no action this state offers");
  });

  test("a connection failure, nothing said, or anything else is said as the connection, never shown raw", () => {
    const raw = [
      "", "   ", null, undefined, "offline", "the line dropped", "Failed to fetch", "Load failed", "NetworkError when attempting to fetch resource.", "The file did not load (502)", "Refused",
      // A client exception, the engine's words, a store's error, an OS error with a path: never on screen.
      "Cannot read properties of undefined (reading 'trim')", "The user aborted a request.", "No way to the hub is open", "not needed",
      "the deliverable could not be read: missing field `name` at line 1 column 234", "database is locked",
      "/Users/me/Reports/Q3 brief.docx: Is a directory (os error 21)", "my_file1.docx could not be opened",
      "Pull a copy from Google to inspect or co-edit in Pill", `the hub would not say ${"why ".repeat(80)}`,
    ];
    for (const why of raw) {
      assert.equal(bridge.loadReason(why), null, String(why));
      assert.equal(bridge.loadErrorMessage("my_file1.docx", why), "my_file1.docx did not load. Check the connection and try again.", String(why));
    }
    assert.equal(bridge.loadErrorMessage(null, ""), "This file did not load. Check the connection and try again.");
    assert.equal(bridge.loadErrorMessage("  ", "offline"), "This file did not load. Check the connection and try again.");
  });
});

describe("a card's words and when it tries again agree (#24173)", () => {
  test("a failure the card says shows again once the machine is back is one it reads again for, and only those", () => {
    const BACK = "Its machine is offline. It shows again once the machine is back.";
    const reasons = [
      "Home server is offline", "Studio is away", "the machine went away", "the machine did not answer", "no machine is connected",
      "/Users/me/a.docx is on none of the connected machines (Studio did not answer)",
      bridge.OVER_LINE_REFUSAL, "The file's address ran out. Try again.", "offline", "the line dropped", "Too large to show",
      "att_01ABCDEF is no longer kept", "/Users/me/a.docx: Permission denied (os error 13)", "Failed to fetch", "",
    ];
    for (const why of reasons) assert.equal(trouble.machineAway(why), bridge.loadReason(why) === BACK, why);
    // What the card says to try again for can pass by itself too: a read that lands mints it again.
    for (const why of reasons) if (/Try again|once the machine is back/.test(bridge.loadReason(why) ?? "")) assert.equal(trouble.transientTrouble(why), true, why);
    assert.equal(trouble.transientTrouble(bridge.OVER_LINE_REFUSAL), false);
  });
});

describe("deliverableReason: what the reader's trouble would only call the connection", () => {
  test("a deliverable's own reason, where the reader's words are \"Can't read this here\"", () => {
    assert.equal(bridge.deliverableReason(bridge.OVER_LINE_REFUSAL), "This version can only be opened where the hub is reached directly.");
    assert.equal(bridge.deliverableReason("The file's address ran out. Try again."), "Its address ran out. Try again.");
    assert.equal(bridge.deliverableReason("that revision's bytes are a snapshot kept on its machine: restore it to read it"), "This version is a snapshot kept on its machine.");
  });

  test("none where the reader says it itself (a machine away, a file gone, the line), or for raw words", () => {
    for (const why of ["Home server is offline", "No such file or directory", "offline", "the line dropped", "Permission denied", "that file is kept on another machine", "database is locked", "", null]) {
      assert.equal(bridge.deliverableReason(why), null, String(why));
    }
  });
});

describe("every host's reader trouble is given the reason", () => {
  test("ReaderTrouble says a host's reason in place of the connection, only where its own words are \"Can't read this here\"", () => {
    const rt = source("files/ReaderTrouble.tsx");
    assert.match(rt, /reason\?: string \| null;/);
    assert.match(rt, /return props\.reason && !said\.gone && readError\(props\.why, props\.machine\) === "Can't read this here" \? \{ \.\.\.said, text: props\.reason \} : said;/);
  });

  test("Expanded, Compare and the phone's Full screen (DeliverablePage), the Side Panel and the card (DeliverableView)", () => {
    const page = source("deliverables/DeliverablePage.tsx");
    assert.match(page, /fallback=\{\(why, retry, file\) => <ReaderTrouble why=\{why\} reason=\{deliverableReason\(why\)\} file=\{file\} onRetry=\{retry\} back=\{\{ label: backLabel\(\), run: back \}\} \/>\}/);
    const view = source("deliverables/DeliverableView.tsx");
    assert.match(view, /props\.fallback \? \(\s*props\.fallback\(why\(\), retry, troubleFile\(why\(\), steppedTo\)\)\s*\) : props\.placement !== "inline" \? \(\s*<ReaderTrouble why=\{why\(\)\} machine=\{troubleMachine\(\)\} reason=\{deliverableReason\(why\(\)\)\} file=\{troubleFile\(why\(\), shelled\)\} onRetry=\{retry\} \/>\s*\) : tooLargeHere\(why\(\)\) \? \([^]*?<FileTile kind=\{stateKind\(\)\} icon=\{stateIcon\(\)\} size=\{wanted\(\)\?\.byte_size \?\? null\} inline \/>\s*\) : \(\s*<div class="dlv-state dlv-trouble" role="alert">\s*<p>\{loadErrorMessage\(record\(\)\?\.name, why\(\)\)\}<\/p>/);
    assert.doesNotMatch(view, /did not load`\}/, "no second title under the bar that names the file");
  });
});
