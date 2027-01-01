// DL-2B1: the Deliverable Surface, in Node with no page. The pure modules (wire types and selector checks, the safe
// link rule, the adapter registry, the Office engine's client and worker guard, the
// Notes overlay and Pending Tray commands, stale pins and `moved_by`) through the app's own TypeScript (`ts.mjs`);
// then the surface itself rendered on the server through the app's own Vite and Solid, in all five placements, to
// check the three-slot top bar, words-only save state and true white paper.

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { loadMany } from "./ts.mjs";
import ts from "typescript";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { asEnglish } from "./i18n-english.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");

const [types, contract, registry, surface, notes, guard, engine, anchors, sheet, formats, hostMod] = await loadMany([
  "deliverables/types",
  "deliverables/adapterContract",
  "deliverables/registry",
  "deliverables/surfaceModel",
  "deliverables/notes/notesModel",
  "deliverables/office/workerGuard",
  "deliverables/office/engineClient",
  "deliverables/office/anchors",
  "deliverables/office/sheetModel",
  "deliverables/office/officeFormats",
  "deliverables/hostContext",
]);

const [guards, library] = await loadMany(["deliverables/viewGuards", "deliverables/library"]);

// ------------------------------------------------------------------------------------------------------- fixtures

/** The files Office opens, by kind: their extensions and their types. */
const OOXML = {
  spreadsheet: ["xlsx", "xlsm", "xltx", "xltm"],
  document: ["docx", "docm", "dotx", "dotm"],
  presentation: ["pptx", "pptm", "potx", "potm", "ppsx", "ppsm"],
};
const OOXML_TYPES = [
  ["application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "spreadsheet"],
  ["application/vnd.openxmlformats-officedocument.spreadsheetml.template", "spreadsheet"],
  ["application/vnd.ms-excel.sheet.macroEnabled.12", "spreadsheet"],
  ["application/vnd.ms-excel.template.macroEnabled.12", "spreadsheet"],
  ["application/vnd.openxmlformats-officedocument.wordprocessingml.document", "document"],
  ["application/vnd.openxmlformats-officedocument.wordprocessingml.template", "document"],
  ["application/vnd.ms-word.document.macroEnabled.12", "document"],
  ["application/vnd.ms-word.template.macroEnabled.12", "document"],
  ["application/vnd.openxmlformats-officedocument.presentationml.presentation", "presentation"],
  ["application/vnd.openxmlformats-officedocument.presentationml.template", "presentation"],
  ["application/vnd.openxmlformats-officedocument.presentationml.slideshow", "presentation"],
  ["application/vnd.ms-powerpoint.presentation.macroEnabled.12", "presentation"],
  ["application/vnd.ms-powerpoint.template.macroEnabled.12", "presentation"],
  ["application/vnd.ms-powerpoint.slideshow.macroEnabled.12", "presentation"],
];

const ME = { kind: "member", member: "mem_owner" };
const AGENT = { kind: "thread", thread: "thr_agent" };
const OTHER = { kind: "member", member: "mem_other" };

const deliverable = (over = {}) => ({
  id: "del_1",
  project: "prj_1",
  scope: "work",
  thread: "thr_agent",
  name: "Q3 model.xlsx",
  media_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
  source: { kind: "node", node: "nod_1", path: "/work/Q3 model.xlsx" },
  head_revision: "rev_3",
  revision_count: 3,
  archived: false,
  created_at: 1,
  updated_at: 2,
  created_by: ME,
  rev: 10,
  created_rev: 1,
  ...over,
});

const revision = (over = {}) => ({
  id: "rev_3",
  deliverable: "del_1",
  seq: 3,
  parents: ["rev_2"],
  state: "committed",
  content_ref: { kind: "attachment", attachment: "att_1" },
  sha256: "a".repeat(64),
  byte_size: 4096,
  actor: ME,
  summary: "Updated Q3 numbers",
  created_at: 3,
  rev: 11,
  created_rev: 11,
  ...over,
});

let noteSeq = 0;
const note = (over = {}) => ({
  id: `dnt_${++noteSeq}`,
  deliverable: "del_1",
  revision: "rev_3",
  selector: { kind: "cells", sheet_name: "Q3", range: "C14:F18" },
  body: "Check these",
  author: ME,
  status: "open",
  batch_state: "sent",
  remap_state: "exact",
  created_at: noteSeq,
  updated_at: noteSeq,
  rev: 20 + noteSeq,
  created_rev: 20 + noteSeq,
  ...over,
});

// ------------------------------------------------------------------------------------------------------ selectors

describe("selectors (DL-1C wire)", () => {
  const every = [
    { kind: "cells", sheet_id: "1", sheet_name: "Q3", range: "C14:F18", value_quote: "42" },
    { kind: "text", exact: "net revenue", prefix: "the ", suffix: " rose", utf16_start: 10, utf16_end: 21 },
    { kind: "slide", slide_index: 0, rect: { x: 0.1, y: 0.2, w: 0.5, h: 0.5 } },
    { kind: "page", page_index: 0 },
    { kind: "time", start_us: 1000, end_us: 2000, frame_index: 24 },
    { kind: "geometry", x: 0, y: 0, w: 1, h: 1 },
    { kind: "model", world_pos: [0, 1, -2.5], normal: [0, 1, 0], camera: [1, 2, 3, 0, 0, 0] },
    { kind: "dom", css_selector: "#hero h1", text_quote: "Welcome" },
    { kind: "code", path: "src/main.rs", start_line: 1, end_line: 3 },
    { kind: "record", table: "users", primary_key: "42", column: "email" },
    { kind: "whole" },
  ];

  test("all 11 kinds, in the hub's snake_case, are accepted", () => {
    assert.deepEqual([...types.SELECTOR_KINDS], ["cells", "text", "slide", "page", "time", "geometry", "model", "dom", "code", "record", "whole"]);
    for (const s of every) assert.equal(types.validateSelector(s).ok, true, JSON.stringify(s));
  });

  test("what the hub refuses is refused here first", () => {
    const bad = [
      [{ kind: "Cells", sheet_name: "Q3", range: "A1" }, /unknown selector kind/],
      [{ kind: "cells", sheet_name: "Q3", range: "not a range" }, /A1/],
      [{ kind: "cells", sheetName: "Q3", range: "A1" }, /unexpected field/],
      [{ kind: "slide", slide_index: -1 }, /0-based/],
      [{ kind: "slide", slide_index: 1.5 }, /0-based/],
      [{ kind: "page", page_index: 0, rect: { x: 0.8, y: 0, w: 0.5, h: 0.1 } }, /inside \[0, 1\]/],
      [{ kind: "geometry", x: Number.NaN, y: 0, w: 0.1, h: 0.1 }, /\[0, 1\]/],
      [{ kind: "time", start_us: 2000, end_us: 1000 }, /at or after/],
      [{ kind: "time", start_us: 2 ** 53 }, /9007199254740991/],
      [{ kind: "time", start_us: 0, frame_index: 2 ** 53 }, /9007199254740991/],
      [{ kind: "code", start_line: 0, end_line: 3 }, /counts from 1/],
      [{ kind: "code", start_line: 5, end_line: 3 }, /at or after/],
      [{ kind: "text", exact: "abc", utf16_start: 0, utf16_end: 5 }, /UTF-16/],
      [{ kind: "model", world_pos: [0, 1] }, /three finite/],
      [{ kind: "whole", extra: 1 }, /unexpected field/],
      // DL-1C `DeliverableSelector::check`, rule for rule (#10613 P2-2).
      [{ kind: "text", exact: "a", prefix: "x".repeat(501) }, /prefix.*500/],
      [{ kind: "text", exact: "a", suffix: "x".repeat(501) }, /suffix.*500/],
      [{ kind: "dom", css_selector: "x".repeat(2001) }, /2000/],
      [{ kind: "dom", css_selector: "#a", xpath: "x".repeat(2001) }, /2000/],
      [{ kind: "record", table: "t", primary_key: "k".repeat(1025) }, /1024/],
      [{ kind: "cells", sheet_id: "", sheet_name: "Q3", range: "A1" }, /cannot be empty/],
      [{ kind: "page", page_index: 0, text_quote: "   " }, /cannot be empty/],
      [{ kind: "cells", sheet_name: "Q\u0000", range: "A1" }, /NUL/],
      [{ kind: "text", exact: "a\u0000b" }, /NUL/],
      [{ kind: "text", exact: "", utf16_start: 0, utf16_end: 0 }, /cannot be empty/],
      [{ kind: "text", exact: "abc", utf16_start: 0 }, /both/],
      [{ kind: "text", exact: "abc", utf16_end: 3 }, /both/],
      [{ kind: "cells", sheet_name: "Q3", range: "XFE1" }, /A1/],
      [{ kind: "cells", sheet_name: "Q3", range: "A1048577" }, /A1/],
      [{ kind: "cells", sheet_name: "Q3", range: "A0" }, /A1/],
      [{ kind: "model", world_pos: [0, 0, 0], normal: [0, 0, 0] }, /zero vector/],
      [{ kind: "code", path: "p".repeat(4097), start_line: 1, end_line: 1 }, /4096/],
      [{ kind: "page", page_index: 0, rect: { x: 0, y: 0, w: 1, h: 1, z: 1 } }, /unexpected field/],
    ];
    for (const [s, why] of bad) {
      const r = types.validateSelector(s);
      assert.equal(r.ok, false, JSON.stringify(s));
      assert.match(r.error, why, JSON.stringify(s));
    }
  });

  test("what the hub accepts at the edges is accepted here too", () => {
    for (const ok of [
      { kind: "cells", sheet_name: "Q3", range: "XFD1048576" },
      { kind: "cells", sheet_name: "Q3", range: "$A$1:$B$2" },
      { kind: "cells", sheet_name: "Q3", range: "B:D" },
      { kind: "cells", sheet_name: "Q3", range: "3:5" },
      { kind: "text", exact: "a", prefix: "", suffix: "x".repeat(500) },
      { kind: "code", path: "p".repeat(4096), start_line: 1, end_line: 1 },
      { kind: "record", table: "t", primary_key: "k".repeat(1024) },
      { kind: "dom", css_selector: "x".repeat(2000) },
      { kind: "model", world_pos: [0, 0, 0], normal: [0, 0, 1] },
    ]) {
      assert.equal(types.validateSelector(ok).ok, true, JSON.stringify(ok).slice(0, 120));
    }
  });

  test("UTF-16 lengths are what JS counts (an emoji is 2 units)", () => {
    assert.equal(types.validateSelector({ kind: "text", exact: "a😀", utf16_start: 4, utf16_end: 7 }).ok, true);
    assert.equal(types.validateSelector({ kind: "text", exact: "a😀", utf16_start: 4, utf16_end: 6 }).ok, false);
  });

  test("people read 1-based places; the wire stays 0-based", () => {
    assert.equal(types.describeSelector({ kind: "slide", slide_index: 0 }), "Slide 1");
    assert.equal(types.describeSelector({ kind: "page", page_index: 4 }), "Page 5");
    assert.equal(types.describeSelector({ kind: "cells", sheet_name: "P&L 2026", range: "b3:c4" }), "'P&L 2026'!B3:C4");
    assert.equal(types.describeSelector({ kind: "cells", sheet_name: "Q3", range: "A1" }), "Q3!A1");
    assert.equal(types.describeSelector({ kind: "time", start_us: 61_250_000, end_us: 62_000_000 }), "1:01.250 to 1:02.000");
    assert.equal(types.describeSelector({ kind: "code", start_line: 3, end_line: 3 }), "line 3");
    assert.equal(types.describeSelector({ kind: "whole" }), "Whole file");
    for (const s of every) assert.doesNotMatch(types.describeSelector(s), /·/);
  });

  test("selector keys group one place", () => {
    assert.equal(types.selectorKey({ kind: "cells", sheet_name: "Q3", range: "$c$14" }), types.selectorKey({ kind: "cells", sheet_name: "Q3", range: "C14" }));
    assert.notEqual(types.selectorKey({ kind: "slide", slide_index: 0 }), types.selectorKey({ kind: "slide", slide_index: 1 }));
  });
});

describe("links, versions and the JS number line", () => {
  test("isSafeProviderUrl takes http(s) and nothing that runs", () => {
    for (const ok of ["https://docs.google.com/spreadsheets/d/abc", "http://intranet.local:8080/x?y=1#z"]) assert.equal(types.isSafeProviderUrl(ok), true, ok);
    for (const bad of [
      "javascript:alert(1)",
      "JAVASCRIPT:alert(1)",
      " javascript:alert(1)",
      "java\tscript:alert(1)",
      "data:text/html,<script>alert(1)</script>",
      "file:///etc/passwd",
      "blob:https://x/1",
      "vbscript:x",
      "//evil.example/x",
      "/relative",
      "https://user:pass@example.com/",
      "https://exa mple.com/",
      "https://example.com/ ",
      "",
      null,
      42,
    ]) {
      assert.equal(types.isSafeProviderUrl(bad), false, String(bad));
    }
    assert.equal(types.isSafeFileUrl("/files/stream/tkt_1"), true);
    assert.equal(types.isSafeFileUrl("//evil.example/x"), false);
    assert.equal(types.isSafeFileUrl("javascript:alert(1)"), false);
  });

  // #31417: `URL.createObjectURL` under the app shells. iOS / iPadOS Capacitor serves `capacitor://localhost`, Tauri on
  // macOS / Linux `tauri://localhost`; WebKit names those blobs `blob:<scheme>://localhost/<uuid>` or, in some builds,
  // the opaque `blob:null/<uuid>`. Android Capacitor (`https://localhost`), Windows Tauri and the web keep `http(s)`.
  const UUID = "0f8fad5b-d9cb-469f-a165-70867728950e";
  const atLocation = (loc, fn) => {
    const had = Object.getOwnPropertyDescriptor(globalThis, "location");
    Object.defineProperty(globalThis, "location", { value: loc, configurable: true, writable: true });
    try {
      fn();
    } finally {
      if (had) Object.defineProperty(globalThis, "location", had);
      else delete globalThis.location;
    }
  };
  const shell = (scheme, origin = `${scheme}://localhost`) => ({ protocol: `${scheme}:`, host: "localhost", hostname: "localhost", origin, href: `${scheme}://localhost/index.html` });
  const web = (origin) => {
    const u = new URL(origin);
    return { protocol: u.protocol, host: u.host, hostname: u.hostname, origin: u.origin, href: `${u.origin}/` };
  };
  const NEVER = [
    "javascript:alert(1)",
    "data:text/html,<script>alert(1)</script>",
    "file:///etc/passwd",
    "//evil.example/x",
    `blob:https://evil.example/${UUID}`,
    `blob:capacitor://evil/${UUID}`,
    `blob:tauri://evil/${UUID}`,
    `blob:capacitor://user@localhost/${UUID}`,
    `blob:tauri://localhost:1420/${UUID}`,
    `blob:capacitor:localhost/${UUID}`,
    `capacitor://localhost/assets/x`,
    `tauri://localhost/assets/x`,
    "blob:capacitor://localhost/not-a-uuid",
    `blob:null/${UUID}x`,
    `blob:capacitor://localhost/${UUID}\n`,
  ];

  for (const scheme of ["capacitor", "tauri"]) {
    const other = scheme === "capacitor" ? "tauri" : "capacitor";
    for (const [name, loc] of [
      ["as WHATWG has it (origin null)", shell(scheme, "null")],
      ["as WebKit names it", shell(scheme)],
      ["only an origin", { origin: `${scheme}://localhost` }],
      ["only an address", { origin: "null", href: `${scheme}://localhost/` }],
    ]) {
      test(`isSafeFileUrl under ${scheme}://localhost, ${name}: its own blobs, never another's`, () => {
        atLocation(loc, () => {
          assert.equal(types.isSafeFileUrl(`blob:${scheme}://localhost/${UUID}`), true, "its own blob");
          assert.equal(types.isSafeFileUrl(`blob:null/${UUID}`), true, "WebKit's opaque name for its own blob");
          assert.equal(types.isSafeFileUrl(`blob:${scheme}://localhost/${UUID.toUpperCase()}`), true, "a UUID in either case");
          assert.equal(types.isSafeFileUrl("/files/stream/tkt_1"), true);
          assert.equal(types.isSafeFileUrl("https://docs.example/x"), true, "an http(s) file address, as anywhere");
          for (const bad of [`blob:https://localhost/${UUID}`, `blob:https://app.pill.link/${UUID}`, `blob:http://localhost/${UUID}`, `blob:${other}://localhost/${UUID}`, ...NEVER]) assert.equal(types.isSafeFileUrl(bad), false, bad);
        });
      });
    }

    test(`isSafeFileUrl under ${scheme}://evil: not a shell's localhost, so no shell blob and no blob:null`, () => {
      atLocation({ protocol: `${scheme}:`, host: "evil", hostname: "evil", origin: "null", href: `${scheme}://evil/` }, () => {
        // An opaque origin: its own blobs are named `null`, as on any opaque page.
        assert.equal(types.isSafeFileUrl(`blob:${scheme}://localhost/${UUID}`), false);
        assert.equal(types.isSafeFileUrl(`blob:${scheme}://evil/${UUID}`), false);
      });
      atLocation({ protocol: `${scheme}:`, host: "localhost:8080", hostname: "localhost", origin: `${scheme}://localhost:8080`, href: `${scheme}://localhost:8080/` }, () => {
        assert.equal(types.isSafeFileUrl(`blob:${scheme}://localhost/${UUID}`), false, "another port is another shell");
        assert.equal(types.isSafeFileUrl(`blob:null/${UUID}`), false);
      });
    });
  }

  for (const origin of ["https://app.pill.link", "https://localhost", "https://app.example", "http://tauri.localhost", "https://hub.tail:8443"]) {
    test(`isSafeFileUrl under ${origin}: its own blobs only, no shell's and no blob:null`, () => {
      atLocation(web(origin), () => {
        assert.equal(types.isSafeFileUrl(`blob:${origin}/${UUID}`), true, "its own blob");
        for (const bad of [`blob:capacitor://localhost/${UUID}`, `blob:tauri://localhost/${UUID}`, `blob:null/${UUID}`, `blob:https://other.example/${UUID}`, `blob:${origin.replace(/^https?/, (p) => (p === "https" ? "http" : "https"))}/${UUID}`, ...NEVER]) assert.equal(types.isSafeFileUrl(bad), false, bad);
      });
    });
  }

  test("isSafeFileUrl on an opaque page (origin null): blob:null is its own, no other origin's", () => {
    atLocation({ protocol: "https:", host: "sandboxed.example", hostname: "sandboxed.example", origin: "null", href: "https://sandboxed.example/" }, () => {
      assert.equal(types.isSafeFileUrl(`blob:null/${UUID}`), true);
      assert.equal(types.isSafeFileUrl(`blob:https://sandboxed.example/${UUID}`), false);
      assert.equal(types.isSafeFileUrl(`blob:capacitor://localhost/${UUID}`), false);
    });
  });

  test("isSafeFileUrl with no location (Node, SSR): a well-formed blob address is taken, nothing that runs", () => atLocation(undefined, () => {
    assert.equal(typeof location, "undefined");
    for (const ok of [`blob:https://app.example/${UUID}`, `blob:capacitor://localhost/${UUID}`, `blob:tauri://localhost/${UUID}`, `blob:null/${UUID}`]) assert.equal(types.isSafeFileUrl(ok), true, ok);
    // With no page there is no origin to compare: any well-formed blob address is taken, as before #31417.
    assert.equal(types.isSafeFileUrl(`blob:https://evil.example/${UUID}`), true, "no origin to hold it to");
    for (const bad of NEVER.filter((u) => !u.startsWith("blob:https://"))) assert.equal(types.isSafeFileUrl(bad), false, bad);
  }));

  // #39958: Edit and Compare read a relay PDF held now (`local:range-N`) through `isReadablePdfUrl` of their own; the
  // surface's guard stays shut to every `local:` address, held or not, so Download and Save never offer one. `t` and
  // `held` come from one `loadMany`, so they share one `localBytes` module: the addresses held here are the ones `t`
  // sees held (a guard reading `localRangeOf` would take them), not a second copy's empty maps.
  test("isSafeFileUrl never takes a local: address, even one held now", async () => {
    const [t, held] = await loadMany(["deliverables/types", "deliverables/localBytes"]);
    const range = held.holdLocalRange({ probe: async () => ({ size: 0, mime: "application/pdf", block0: new Uint8Array() }), readRange: async () => new Uint8Array(), readAll: async () => new Blob([]) }, () => {});
    const svg = held.holdLocalFile(new Blob(["<svg xmlns='http://www.w3.org/2000/svg'/>"], { type: "image/svg+xml" }), { name: "x.svg" });
    try {
      assert.equal(range, "local:range-1");
      assert.equal(svg, "local:svg-1");
      assert.ok(held.localRangeOf(range), "the range read is held");
      assert.ok(held.localFileOf(svg), "the SVG is held");
      for (const loc of [undefined, shell("capacitor"), shell("tauri"), web("https://localhost"), web("https://app.pill.link")]) {
        atLocation(loc, () => {
          for (const url of ["local:range-1", "local:svg-1", "local:range-999999", range, svg]) {
            assert.equal(t.isSafeFileUrl(url), false, `${url} at ${loc?.origin ?? "no page"} (shared module state)`);
            assert.equal(types.isSafeFileUrl(url), false, `${url} at ${loc?.origin ?? "no page"}`);
          }
        });
      }
    } finally {
      held.dropLocalFile(range);
      held.dropLocalFile(svg);
    }
    assert.equal(types.isSafeFileUrl("local:range-1"), false);
    assert.equal(types.isSafeFileUrl("local:svg-1"), false);
    assert.equal(t.isSafeFileUrl("local:range-1"), false);
    assert.equal(t.isSafeFileUrl("local:svg-1"), false);
  });

  test("mtime_ns is opaque text: a JS number is never taken", () => {
    assert.equal(types.mtimeNsText("1765584000123456789"), "1765584000123456789");
    assert.equal(types.mtimeNsText(1765584000123456789n), "1765584000123456789");
    assert.equal(types.mtimeNsText(1765584000123456789), null);
    assert.equal(types.mtimeNsText("-1"), null);
    assert.equal(types.mtimeNsText("1e9"), null);
  });

  test("freshness is revision id, sha256 or strong ETag; never mtime", () => {
    const sha = "b".repeat(64);
    assert.equal(types.sameVersion({ revision_id: "rev_1", mtime_ns: "1" }, { revision_id: "rev_1", mtime_ns: "2" }), true);
    assert.equal(types.sameVersion({ revision_id: "rev_1" }, { revision_id: "rev_2" }), false);
    assert.equal(types.sameVersion({ sha256: sha }, { strong_etag: `"sha256:${sha.toUpperCase()}"` }), true);
    assert.equal(types.sameVersion({ mtime_ns: "100" }, { mtime_ns: "100" }), null);
    assert.equal(types.sameVersion({ strong_etag: `W/"sha256:${sha}"` }, { sha256: sha }), null);
  });

  test("the largest whole number read is 2^53 - 1", () => {
    assert.equal(types.JS_MAX_SAFE_INT, Number.MAX_SAFE_INTEGER);
  });
});

// ------------------------------------------------------------------------------------------------------- registry

describe("adapter registry", () => {
  test("Office files go to the Office adapter, by extension or MIME", () => {
    assert.equal(registry.resolveDeliverableAdapter("application/octet-stream", "Q3 model.xlsx").id, "office");
    assert.equal(registry.resolveDeliverableAdapter("application/vnd.openxmlformats-officedocument.wordprocessingml.document; charset=binary", "").id, "office");
    assert.equal(registry.resolveDeliverableAdapter("", "deck.PPTX").id, "office");
    assert.equal(registry.resolveDeliverableAdapter("", "macros.xlsm").id, "office");
  });

  test("anything else gets the fallback card", () => {
    const a = registry.resolveDeliverableAdapter("application/pdf", "report.pdf");
    assert.equal(a, registry.fallbackAdapter);
    assert.deepEqual(a.capabilities("application/pdf", "pdf").selectors, ["whole"]);
  });

  test("DL-2B2 plugs in with one call; the newest wins; removal restores", () => {
    const Comp = () => null;
    const pdf = { id: "pdf", kind: "pdf", canHandle: (m, e) => m === "application/pdf" || e === "pdf", capabilities: () => ({ view: true, annotate: true, edit: false, search: true, outline: true, compare: true, selectors: ["page"], tierUpgrade: false }), Component: Comp };
    const broken = { id: "broken", kind: "data", canHandle: () => { throw new Error("boom"); }, capabilities: () => ({}), Component: Comp };
    const off = registry.registerDeliverableAdapters(pdf, broken);
    assert.equal(registry.resolveDeliverableAdapter("application/pdf", "r.pdf").id, "pdf");
    assert.equal(registry.resolveDeliverableAdapter("", "a.xlsx").id, "office");
    const override = { ...pdf, id: "pdf2" };
    const off2 = registry.registerDeliverableAdapters(override);
    assert.equal(registry.resolveDeliverableAdapter("application/pdf", "r.pdf").id, "pdf2");
    off2();
    off();
    assert.equal(registry.resolveDeliverableAdapter("application/pdf", "r.pdf").id, "fallback");
    assert.throws(() => registry.registerDeliverableAdapters({ id: "", canHandle: () => true, Component: Comp }));
    assert.throws(() => registry.registerDeliverableAdapters({ ...pdf, id: "fallback" }));
  });

  test("the contract's words: placements, save states, kinds", () => {
    assert.deepEqual([...contract.DELIVERABLE_PLACEMENTS], ["inline", "panel", "fullpage", "compare", "mobile"]);
    assert.deepEqual(contract.SAVE_STATE_WORDS, { saved: "Saved", saving: "Saving", unsaved: "Unsaved", conflict: "Conflict", readonly: "Read-only", proposed: "Proposed" });
    for (const w of Object.values(contract.SAVE_STATE_WORDS)) assert.doesNotMatch(w, /[·•●]/);
  });

  test("Office kinds and extensions", () => {
    for (const [kind, exts] of Object.entries(OOXML)) for (const ext of exts) assert.equal(formats.officeKindOf("", ext), kind, ext);
    assert.equal(formats.extensionOf("a/b/c.tar.GZ"), "tar.gz", "a gzipped tar's two endings are one");
    assert.equal(formats.extensionOf("a/b/c.sql.GZ"), "gz");
    assert.equal(formats.extensionOf(".hidden"), "");
  });
});

// ------------------------------------------------------------------------------------------- the top bar's model

describe("three-slot top bar and revision words", () => {
  test("the Notes sheet's other heights, for the kit's drag: whole above half, half under whole, nothing under half", () => {
    // A 650px body on a phone: half is 60% of it (390), whole all but 8px (642). Said of where the sheet rests (half,
    // or whole: stepped there, or held there by the keys while a note is written), never of its height at that moment:
    // taken while a press still eases it or a short lift springs back, its drag ends that motion, and a room measured
    // mid-way would be a height the sheet no longer has.
    assert.deepEqual(surface.sheetStops("half", 390, 642), { taller: 252, shorter: 0 }, "at half: room above it, and a pull down puts Notes away");
    assert.deepEqual(surface.sheetStops("whole", 390, 642), { taller: 0, shorter: 252 }, "whole: half is under it, and nothing above");
    assert.equal(surface.sheetStops.length, 3, "where it rests and its two heights: no height of the moment is read");
    // Its heights are whole pixels of room, and under 2px apart they are one: a body too short for two has one.
    assert.deepEqual(surface.sheetStops("half", 390.4, 642), { taller: 252, shorter: 0 });
    assert.deepEqual(surface.sheetStops("whole", 390, 641.4), { taller: 0, shorter: 251 });
    assert.deepEqual(surface.sheetStops("half", 390, 391.5), { taller: 0, shorter: 0 }, "a body too short for two heights has one");
    assert.deepEqual(surface.sheetStops("whole", 390, 391.5), { taller: 0, shorter: 0 });
    assert.deepEqual(surface.sheetStops("whole", 390, 392), { taller: 0, shorter: 2 });
    // Nothing measured yet (no layout): no stops, and the drag is the kit's plain pull down.
    assert.deepEqual(surface.sheetStops("half", Number.NaN, Number.NaN), { taller: 0, shorter: 0 });
    assert.deepEqual(surface.sheetStops("whole", 0, -8), { taller: 0, shorter: 0 });
    assert.equal("sheetSwipe" in surface, false, "one gesture system: the surface reads no swipe of its own");
  });

  test("the press a browser makes of a drag's lift is told by either clock: its stamps (Chrome) or when the page got to each (WebKit)", () => {
    // The time the browser gave an event, on `performance.now()`'s clock; none it can use: the time it was got to.
    assert.equal(surface.eventStamp({ timeStamp: 1234.5 }, 99), 1234.5);
    for (const none of [0, -5, Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY]) assert.equal(surface.eventStamp({ timeStamp: none }, 99), 99, `no usable stamp (${none}): now`);
    const fallback = surface.eventStamp({ timeStamp: 0 });
    assert.ok(Number.isFinite(fallback) && fallback > 0, "no stamp and no now given: performance.now()");

    const W = 240; // the kit's BACK_MS
    const never = { stamp: Number.NEGATIVE_INFINITY, seen: Number.NEGATIVE_INFINITY };
    assert.equal(surface.isPostDragPress(never, { stamp: 10, seen: 10 }, W), false, "never dragged: every press is its own");
    // Chrome stamps the press it makes of a touch with the touch's time: a page held up 500ms after the lift.
    assert.equal(surface.isPostDragPress({ stamp: 1000, seen: 1005 }, { stamp: 1030, seen: 1505 }, W), true, "Chrome: stamped 30ms after the lift, got to 500ms later");
    // WebKit stamps `touchend` with the touch's time but the press it makes of it with the time it makes it: a page held
    // up 300ms before it got to the lift pushes the press's stamp out, and the two are still 22ms apart as handled.
    assert.equal(surface.isPostDragPress({ stamp: 1000, seen: 1300 }, { stamp: 1320, seen: 1322 }, W), true, "WebKit: lift got to late, press stamped as made");
    // WebKit with `touchend` got to at once, and the page held up after the press was made.
    assert.equal(surface.isPostDragPress({ stamp: 1000, seen: 1002 }, { stamp: 1030, seen: 1330 }, W), true, "WebKit: press stamped promptly, got to late");
    // The window is open at its end, on both clocks; a press later on both is one of its own.
    assert.equal(surface.isPostDragPress({ stamp: 1000, seen: 1000 }, { stamp: 1240, seen: 1240 }, W), false, "exactly 240ms on both: its own");
    assert.equal(surface.isPostDragPress({ stamp: 1000, seen: 1002 }, { stamp: 1400, seen: 1500 }, W), false, "past 240ms on both: its own");
    assert.equal(surface.isPostDragPress({ stamp: 1000, seen: 1000 }, { stamp: 1239, seen: 1600 }, W), true, "within it on the stamps alone: the drag's");
    assert.equal(surface.isPostDragPress({ stamp: 1000, seen: 1000 }, { stamp: 1600, seen: 1239 }, W), true, "within it as handled alone: the drag's");
  });

  test("a name too long for the bar keeps its kind: the stem gives way, the extension stays whole", () => {
    assert.deepEqual(surface.nameParts("Launch Review Deck.pptx"), { stem: "Launch Review Deck", ext: ".pptx" });
    assert.deepEqual(surface.nameParts("archive.tar.gz"), { stem: "archive.tar", ext: ".gz" });
    assert.deepEqual(surface.nameParts("README"), { stem: "README", ext: "" });
    assert.deepEqual(surface.nameParts(".env"), { stem: ".env", ext: "" }, "a dot-file is all stem");
    assert.deepEqual(surface.nameParts("Notes v1. final draft"), { stem: "Notes v1. final draft", ext: "" }, "a sentence's full stop is no extension");
    assert.deepEqual(surface.nameParts("data.verylongextension"), { stem: "data.verylongextension", ext: "" });
    assert.deepEqual(surface.nameParts("trailing."), { stem: "trailing.", ext: "" });
    // A title written for people: its version's figures are no extension, a bracket is none, a kind with a figure is one.
    assert.deepEqual(surface.nameParts("Launch Brief v1.2"), { stem: "Launch Brief v1.2", ext: "" });
    assert.deepEqual(surface.nameParts("Budget 2026.10"), { stem: "Budget 2026.10", ext: "" });
    assert.deepEqual(surface.nameParts("Q1 Operating Plan (XLSX)"), { stem: "Q1 Operating Plan (XLSX)", ext: "" });
    assert.deepEqual(surface.nameParts("Plan.(Draft)"), { stem: "Plan.(Draft)", ext: "" });
    assert.deepEqual(surface.nameParts("Launch film.mp4"), { stem: "Launch film", ext: ".mp4" });
    assert.deepEqual(surface.nameParts("backup.7z"), { stem: "backup", ext: ".7z" });
    // The two parts read as the name whole, and only the stem is cut.
    const view = asEnglish(readFileSync(resolve(APP, "src/deliverables/DeliverableSurface.tsx"), "utf8"), { tr: "" });
    assert.match(view, /<h2 class="dlv-title" dir="auto" title=\{props\.deliverable\.name\} tabindex=\{-1\}>\s*<span class="dlv-title-stem">\{title\(\)\.stem\}<\/span>\s*<Show when=\{title\(\)\.ext\}>\s*<span class="dlv-title-ext">\{title\(\)\.ext\}<\/span>/);
    const css = readFileSync(resolve(APP, "src/deliverables/deliverables.css"), "utf8");
    assert.match(css, /\.dlv-title:has\(>\.dlv-title-stem\)\{display:flex\}/);
    assert.match(css, /\.dlv-title-stem\{flex:0 1 auto;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:pre\}/);
    assert.match(css, /\.dlv-title-ext\{flex:none;white-space:pre\}/);
  });

  test("every placement with a bar has exactly left, center, right; a card has none (5.6, 11.1)", () => {
    assert.deepEqual([...surface.BAR_SLOTS], ["left", "center", "right"]);
    for (const p of contract.DELIVERABLE_PLACEMENTS) {
      const m = surface.barModel(p);
      if (p === "inline") {
        assert.equal(m.bar, false);
        continue;
      }
      assert.ok(m.left.includes("title") && m.left.includes("save"), p);
    }
    assert.equal(surface.barModel("mobile").center, "bottom");
    assert.deepEqual(surface.barModel("panel").right, ["notes", "expand", "overflow", "close"]);
    // Expanded has the room: Find in file and Download stand in the bar as icons of their own, before Compare and Notes.
    assert.deepEqual(surface.barModel("fullpage").right, ["find", "download", "compare", "notes", "placement", "overflow"]);
    assert.deepEqual(surface.barModel("compare").right, ["compare"]);
    assert.deepEqual(surface.barModel("mobile").right, ["notes", "overflow"]);
    assert.ok(surface.barModel("mobile").left.includes("revision"));
    // The way out and the steps lead the bar everywhere; the Side Panel's Close stays at the end (ux/deliverable-navigation R2, R3).
    assert.deepEqual(surface.barModel("panel").left, ["steps", "title", "revision", "save"]);
    for (const p of ["fullpage", "compare", "mobile"]) assert.deepEqual(surface.barModel(p).left, ["close", "steps", "title", "revision", "save"], p);
  });

  test("short and wide: a phone on its side and a low split, never a phone upright, a tablet or a desktop", () => {
    for (const [w, h] of [[932, 430], [844, 390], [667, 375], [1280, 380], [601, 500], [814, 409]]) assert.equal(surface.isShortWide(w, h), true, `${w}×${h}`);
    for (const [w, h] of [[390, 844], [834, 1194], [1194, 834], [1440, 900], [600, 400], [568, 320], [932, 501], [932, 0], [0, 430], [0, 0], [932, NaN]]) assert.equal(surface.isShortWide(w, h), false, `${w}×${h}`);
    assert.equal(surface.PHONE_FIND_MAX, 600);
    assert.equal(surface.SHORT_WIDE_MAX_H, 500);
  });

  test("short and wide: a phone's tools fold into the bar's middle slot, and nothing else about any bar changes", () => {
    assert.equal(surface.barModel("mobile", false).center, "bottom");
    assert.equal(surface.barModel("mobile", true).center, "tools");
    for (const p of contract.DELIVERABLE_PLACEMENTS) assert.deepEqual({ ...surface.barModel(p, true), center: "" }, { ...surface.barModel(p), center: "" }, p);
    for (const p of contract.DELIVERABLE_PLACEMENTS.filter((x) => x !== "mobile")) assert.deepEqual(surface.barModel(p, true), surface.barModel(p), p);
  });

  test("the height a surface's shape is judged by: what is measured, but never what the on-screen keys took", () => {
    const h = surface.shapeHeight;
    assert.equal(h({ width: 0, height: 0 }, { width: 1194, height: 834 }, false), 834, "the first measure");
    assert.equal(h({ width: 0, height: 0 }, { width: 1194, height: 420 }, true), 420, "the first, with the keys up already");
    // A tablet on its side, Find's field taking the keys: still no short surface, so Find stays where it opened.
    assert.equal(h({ width: 1194, height: 834 }, { width: 1194, height: 420 }, true), 834);
    assert.equal(h({ width: 1194, height: 834 }, { width: 1194, height: 834 }, false), 834, "the keys away");
    assert.equal(h({ width: 1194, height: 834 }, { width: 1194, height: 420 }, false), 420, "a window drawn in: no keys");
    assert.equal(h({ width: 834, height: 1194 }, { width: 1194, height: 420 }, true), 420, "turned with the keys up: another width");
    assert.equal(h({ width: 932, height: 430 }, { width: 932, height: 932 }, true), 932, "taller is always read");
  });

  test("short and wide, as the surface reads it: one observer, one bar, any Find in it", () => {
    const code = asEnglish(readFileSync(resolve(APP, "src/deliverables/DeliverableSurface.tsx"), "utf8"), { tr: "" });
    assert.match(code, /const shortWide = createMemo\(\(\) => props\.placement !== "inline" && isShortWide\(surfaceWidth\(\), surfaceHeight\(\)\)\);/, "a card is never one");
    assert.match(code, /const chrome = createMemo\(\(\) => barModel\(props\.placement, shortWide\(\)\)\);/);
    assert.match(code, /const narrow = \(\) => underBar\(\) && !\(props\.placement === "mobile" && shortWide\(\)\);/, "a phone on its side draws no row of tools at any width");
    assert.match(code, /data-short-wide=\{shortWide\(\) \? "true" : undefined\}/);
    assert.match(code, /const barFind = \(\) => shortWide\(\) && props\.placement !== "compare";/);
    assert.match(code, /findBarMount: \(\) => \(phoneFind\(\) \|\| barFind\(\) \? findBarEl\(\) : null\),/);
    assert.match(code, /findFootMount: \(\) => \(phoneFind\(\) \? findFootEl\(\) : null\),/, "the Replace row is an upright phone's alone");
    assert.match(code, /sized\(entries\[0\]\?\.contentRect\.width \?\? 0, entries\[0\]\?\.contentRect\.height \?\? 0\)/);
    assert.equal(code.match(/surfaceH = shapeHeight\(/g)?.length, 1);
  });

  test("revision badge words", () => {
    const d = deliverable();
    assert.equal(surface.revisionLabel(revision(), d), "Rev 3");
    assert.equal(surface.revisionLabel(revision({ id: "rev_1", seq: 1 }), d, 3), "Viewing rev 1, latest is 3");
    assert.equal(surface.revisionLabel(revision({ id: "rev_4", seq: 4, state: "proposed" }), d), "Proposed rev 4");
    assert.equal(surface.revisionLabel(null, d), "");
  });

  test("old, proposed and archived revisions open read-only", () => {
    const d = deliverable();
    assert.equal(surface.effectiveReadOnly(false, revision(), d), false);
    assert.equal(surface.effectiveReadOnly(false, revision({ id: "rev_1" }), d), true);
    assert.equal(surface.effectiveReadOnly(false, revision({ state: "proposed" }), d), true);
    assert.equal(surface.effectiveReadOnly(false, revision(), deliverable({ archived: true })), true);
    assert.equal(surface.initialSaveState(true, revision()), "readonly");
    assert.equal(surface.initialSaveState(false, revision({ state: "proposed" })), "proposed");
    assert.equal(surface.compareLayout(1100), "side");
    assert.equal(surface.compareLayout(1099), "toggle");
  });

  test("Expanded's own Notes default: a sheet never, an empty rail only from 1024px, a rail with notes from 720px", () => {
    assert.equal(surface.NOTES_RAIL_MIN, 720);
    assert.equal(surface.NOTES_EMPTY_RAIL_MIN, 1024);
    // Under the rail's width Notes would be a sheet over the file's foot: closed, notes or not (a split view, a phone).
    for (const w of [390, 700, 719]) {
      assert.equal(surface.defaultNotesOpen(w, false), false, `${w} empty`);
      assert.equal(surface.defaultNotesOpen(w, true), false, `${w} with notes`);
    }
    // A tablet held upright (834px): the rail only when there is something in it.
    for (const w of [720, 834, 1023]) {
      assert.equal(surface.defaultNotesOpen(w, false), false, `${w} empty`);
      assert.equal(surface.defaultNotesOpen(w, true), true, `${w} with notes`);
    }
    // A desktop: the rail beside the file either way.
    for (const w of [1024, 1194, 1440]) {
      assert.equal(surface.defaultNotesOpen(w, false), true, `${w} empty`);
      assert.equal(surface.defaultNotesOpen(w, true), true, `${w} with notes`);
    }
  });
});

// ------------------------------------------------------------------------------------------- the view's reads

describe("the view's reads (DL-3B-QA-Fixes Step 4, #17877)", () => {
  test("P2-2: a slow read still lands while a newer one is in flight; never over a newer one applied, nor a start-over", () => {
    const o = guards.readOrder();
    // A timer's read (#1) is slow; a save's read (#2) is asked while it is in flight.
    const one = o.ask();
    const two = o.ask();
    assert.equal(o.current(one), true, "the slow read lands while the newer one is still in flight (no endless Opening)");
    o.applied(one);
    assert.equal(o.current(two), true, "the newer read lands after it");
    o.applied(two);
    // A read asked before another that already landed is dropped when it lands.
    const early = o.ask();
    const late = o.ask();
    o.applied(late);
    assert.equal(o.current(early), false, "a read asked before the newest one applied is dropped");
    // A newer read that failed (never applied) does not hold an older one back.
    const a = o.ask();
    o.ask();
    assert.equal(o.current(a), true);
    // A start-over (another file, a retry): everything asked before it is dropped, everything after lands.
    const before = o.ask();
    o.reset();
    assert.equal(o.current(before), false, "a read from before the start-over is dropped");
    const after = o.ask();
    assert.equal(o.current(after), true);
    // What landed never goes back.
    o.applied(after);
    o.applied(one);
    assert.equal(o.current(after), false);
  });

  test("the view orders its reads, starts over on reset, bounds the save's read and reads nothing once gone", () => {
    const view = asEnglish(readFileSync(resolve(APP, "src/deliverables/DeliverableView.tsx"), "utf8"), { tr: "" });
    assert.match(view, /const reads = readOrder\(\);/);
    assert.match(view, /const reset = \(\) => \{\n\s*reads\.reset\(\);/);
    assert.equal((view.match(/if \(stale\(\)\) return;\n\s*reads\.applied\(turn\);/g) ?? []).length, 2, "both kinds of read land in order");
    assert.match(view, /const stale = \(\) => !alive \|\| untrack\(key\) !== k \|\| !reads\.current\(turn\);/);
    // `#18087` minor: a read marked applied whose writes throw still says it did not load.
    assert.match(view, /if \(alive && untrack\(key\) === k && \(landed \|\| !stale\(\)\)\) setReadFailed\(/);
    assert.match(view, /reads\.applied\(turn\);\n\s*landed = true;/);
    assert.match(view, /const readAllNow = async \(\) => \{\n\s*if \(!alive\) return;/);
    assert.match(view, /onCleanup\(\(\) => \{\n\s*alive = false;/);
    // A save resolves once the file is read again (Approve with my edits at once), but never waits past SAVE_READ_MS.
    // The save's own read is bounded; the change is marked first, so the read that applies its head follows it off a
    // revision `?rev=` named (Iter 1F R2-1).
    assert.match(view, /const out = await inner\.save\(bytes, info\);\n(\s*\/\/.*\n)*\s*info\.onCommitted\?\.\(out\);\n\s*(\/\/.*\n\s*)*ownChangeMade\(from\);\n\s*await Promise\.race\(\[readAll\(\)\.catch\(\(\) => undefined\), new Promise<void>\(\(done\) => setTimeout\(done, SAVE_READ_MS\)\)\]\);\n\s*return out;/);
    assert.match(view, /const SAVE_READ_MS = 1_500;/);
    assert.match(view, /saveSink=\{sink\(\)\}/);
  });
});

// ------------------------------------------------------------------------------------------------------- Tier 1

/** A worker double: answers `open` and records what it was sent. */
function fakeWorker(answer = (req) => ({ ok: true, result: { kind: "xlsx", size: 10 } })) {
  const w = {
    sent: [],
    terminated: false,
    onmessage: null,
    onerror: null,
    postMessage(msg, transfer) {
      w.sent.push({ msg, transfer });
      const a = answer(msg);
      if (a) queueMicrotask(() => w.onmessage?.({ data: { id: msg.id, ...a } }));
    },
    terminate() {
      w.terminated = true;
    },
  };
  return w;
}

describe("Tier 1 engine worker", () => {
  test("the client opens, calls, hears events and ends cleanly", async () => {
    const w = fakeWorker((req) => (req.method === "open" ? { ok: true, result: { kind: "xlsx", size: 10, xlsx: { sheets: [] } } } : req.method === "xlsx.load" ? { ok: false, error: "no sheet 9" } : null));
    const c = new engine.OfficeEngineClient(() => w);
    const info = await c.open("https://hub.tail/files/stream/tkt_1", { name: "a.xlsx" });
    assert.equal(info.kind, "xlsx");
    assert.deepEqual(w.sent[0].msg, { id: 1, method: "open", args: ["https://hub.tail/files/stream/tkt_1", { name: "a.xlsx" }] });
    await assert.rejects(c.call("xlsx.load", 9), /no sheet 9/);
    const heard = [];
    c.on("docx:blocks", (b) => heard.push(b));
    w.onmessage({ data: { event: "docx:blocks", data: [{ t: "p" }] } });
    assert.deepEqual(heard, [[{ t: "p" }]]);
    const pending = c.call("save");
    c.destroy();
    await assert.rejects(pending, /Document closed/);
    assert.equal(w.terminated, true);
    await assert.rejects(c.call("dirty"), /Document closed/);
  });

  test("bytes are transferred, not copied", async () => {
    const w = fakeWorker();
    const c = new engine.OfficeEngineClient(() => w);
    const buf = new ArrayBuffer(8);
    await c.open(buf);
    assert.deepEqual(w.sent[0].transfer, [buf]);
    c.destroy();
  });

  test("a worker that crashes fails every waiting call", async () => {
    const w = fakeWorker(() => null);
    const c = new engine.OfficeEngineClient(() => w);
    const p = c.call("dirty");
    w.onerror({ message: "out of memory" });
    await assert.rejects(p, /out of memory/);
    c.destroy();
  });

  test("the worker guard lets only Tier 1's methods reach the engine", () => {
    const reached = [];
    const posted = [];
    const scope = { onmessage: (e) => reached.push(e.data.method), postMessage: (m) => posted.push(m) };
    assert.equal(guard.guardEngineScope(scope), true);
    scope.onmessage({ data: { id: 1, method: "open", args: ["x", {}] } });
    scope.onmessage({ data: { id: 2, method: "collab.xlsx.apply", args: [] } });
    scope.onmessage({ data: { id: 3, method: "part", args: ["xl/vbaProject.bin"] } });
    scope.onmessage({ data: { id: 4, method: "xlsx.set", args: "nope" } });
    scope.onmessage({ data: { method: "open", args: [] } });
    assert.deepEqual(reached, ["open"]);
    assert.deepEqual(posted.map((p) => [p.id, p.ok]), [[2, false], [3, false], [4, false]]);
    assert.equal(guard.guardEngineScope({ onmessage: null, postMessage() {} }), false);
  });

  test("requests that arrive while the engine loads wait, then pass the guard in order", async () => {
    const posted = [];
    const reached = [];
    const scope = { onmessage: null, postMessage: (m) => posted.push(m) };
    const started = guard.startGuardedEngine(scope, async () => {
      scope.onmessage({ data: { id: 1, method: "open", args: [] } });
      scope.onmessage({ data: { id: 2, method: "part", args: [] } });
      // What the prebuilt engine does when it loads: installs its own handler.
      scope.onmessage = (e) => reached.push(e.data.id);
    });
    assert.equal(await started, true);
    scope.onmessage({ data: { id: 3, method: "save", args: [] } });
    assert.deepEqual(reached, [1, 3]);
    assert.deepEqual(posted, [{ id: 2, ok: false, error: 'method "part" is not available' }]);
  });

  test("an engine that fails to load answers every request with an error", async () => {
    const posted = [];
    const scope = { onmessage: null, postMessage: (m) => posted.push(m) };
    const started = guard.startGuardedEngine(scope, async () => {
      scope.onmessage({ data: { id: 1, method: "open", args: [] } });
      throw new Error("chunk failed");
    });
    assert.equal(await started, false);
    scope.onmessage({ data: { id: 2, method: "open", args: [] } });
    assert.deepEqual(posted.map((p) => [p.id, p.ok]), [[1, false], [2, false]]);
    const silent = { onmessage: null, postMessage: (m) => posted.push(m) };
    assert.equal(await guard.startGuardedEngine(silent, async () => {}), false);
  });

  test("worker source is an ES module wrapping the engine's prebuilt worker", () => {
    const src = asEnglish(readFileSync(resolve(APP, "src/deliverables/office/engine.worker.ts"), "utf8"), { tr: "" });
    // The package lists no side effects for its prebuilt worker, so bundling it as a module drops the engine: it is
    // emitted as a file (`?url`) and imported at run time.
    assert.match(src, /import engineUrl from "@p10node\/office-engine\/worker\?url";/);
    assert.match(src, /import\(\/\* @vite-ignore \*\/ engineUrl\)/);
    assert.doesNotMatch(src, /^import "@p10node/m);
    assert.match(src, /startGuardedEngine/);
    const client = asEnglish(readFileSync(resolve(APP, "src/deliverables/office/engineClient.ts"), "utf8"), { tr: "" });
    assert.match(client, /new Worker\(new URL\("\.\/engine\.worker\.ts", import\.meta\.url\), \{ type: "module"/);
    const pkg = JSON.parse(readFileSync(resolve(APP, "package.json"), "utf8"));
    assert.equal(pkg.dependencies["@p10node/office-engine"], "0.23.1");
  });

  test("sheet cells, styles, markers and outlines", () => {
    assert.equal(engine.colName(0), "A");
    assert.equal(engine.colName(27), "AB");
    assert.equal(engine.a1Of(13, 2, 17, 5), "C14:F18");
    assert.deepEqual(anchors.anchorCell("C14:F18"), { r: 13, c: 2 });
    assert.deepEqual(sheet.cellStyle({ fontWeight: 700, color: "#ff0000", backgroundImage: "url(x)", backgroundColor: "url(javascript:x)", fontSize: 12 }), { "font-weight": "700", color: "#ff0000", "font-size": "12px" });
    const ns = [note({ selector: { kind: "cells", sheet_name: "Q3", range: "C14:F18" } }), note({ selector: { kind: "cells", sheet_name: "Other", range: "A1" } })];
    assert.deepEqual([...sheet.sheetMarkers(ns, "Q3").keys()], ["13:2"]);
    assert.equal(sheet.cellInput({ value: "42", formula: "SUM(A1:A3)" }), "=SUM(A1:A3)");
    const cell = anchors.anchorFromCells("Q3", 13, 2, 17, 5, "42");
    assert.deepEqual(cell, { kind: "cells", sheet_name: "Q3", range: "C14:F18", value_quote: "42" });
    const text = anchors.anchorFromText("The net revenue rose", 4, 15);
    assert.deepEqual(text, { kind: "text", exact: "net revenue", utf16_start: 4, utf16_end: 15, prefix: "The ", suffix: " rose" });
    assert.equal(anchors.anchorFromText("abc", 2, 2), null);
    // Context never splits a surrogate pair; a selection edge inside one is no anchor.
    const emoji = "😀".repeat(40) + "word" + "😀".repeat(40);
    const around = anchors.anchorFromText(emoji, 80, 84);
    assert.equal(around.exact, "word");
    assert.equal([...around.prefix].length, 32);
    assert.ok(!/[\uD800-\uDBFF]$/.test(around.prefix) && !/^[\uDC00-\uDFFF]/.test(around.suffix));
    assert.equal(types.validateSelector(around).ok, true);
    assert.equal(anchors.anchorFromText(emoji, 1, 84), null);
    // Tracked deletions are not text (#10613 P2-7).
    assert.equal(sheet.blockText({ t: "p", runs: [{ t: "text", text: "a flat hiring plan", tc: { k: "del" } }, { t: "text", text: "an additional 3 percent", tc: { k: "ins" } }] }), "an additional 3 percent");
    // Text notes find their paragraph by their words.
    const tn = note({ selector: { kind: "text", exact: "net revenue", prefix: "The " } });
    assert.deepEqual(sheet.blockNotes([tn], "The net revenue rose").map((n) => n.id), [tn.id]);
    assert.deepEqual(sheet.blockNotes([tn], "Our net revenue rose"), []);
    assert.equal(sheet.gridExtent([{ r: 0, cells: [[70, "x", 0, 0]] }], 200).colsCut, true);
  });
});

// ------------------------------------------------------------------------------------------- notes & pending tray

describe("Notes overlay and Pending Tray", () => {
  const sent1 = note({ created_at: 1 });
  const sent2 = note({ created_at: 2, selector: { kind: "cells", sheet_name: "Q3", range: "A1" }, remap_state: "mapped" });
  const resolved = note({ created_at: 3, status: "resolved", selector: { kind: "slide", slide_index: 1 } });
  const myDraft = note({ created_at: 4, batch_state: "draft", selector: { kind: "cells", sheet_name: "Q3", range: "B2" } });
  const theirDraft = note({ created_at: 5, batch_state: "draft", author: OTHER });
  const all = [theirDraft, myDraft, resolved, sent2, sent1];

  test("drafts are the viewer's own; others' drafts never show", () => {
    const p = notes.partitionNotes(all, ME);
    assert.deepEqual(p.drafts.map((n) => n.id), [myDraft.id]);
    assert.deepEqual(p.open.map((n) => n.id), [sent1.id, sent2.id]);
    assert.deepEqual(p.resolved.map((n) => n.id), [resolved.id]);
    assert.deepEqual(notes.visibleNotes(p, "resolved").map((n) => n.id), [resolved.id]);
    assert.ok(!notes.visibleNotes(p, "open").some((n) => n.id === theirDraft.id));
  });

  test("markers number by when, one number per place, drafts after", () => {
    const same = note({ created_at: 1.5, selector: { kind: "cells", sheet_name: "Q3", range: "C14:F18" } });
    const p = notes.partitionNotes([...all, same], ME);
    const n = notes.markerNumbers(p);
    // What adapters are handed carries these numbers (#10613 P1-2, P2-1).
    assert.deepEqual(notes.withNumbers([sent2, myDraft], n).map((x) => x.number), [2, 4]);
    assert.equal(n.get(sent1.id), 1);
    assert.equal(n.get(same.id), 1);
    assert.equal(n.get(sent2.id), 2);
    assert.equal(n.get(resolved.id), 3);
    assert.equal(n.get(myDraft.id), 4);
  });

  test("badges: exact, relocated, unresolved, resolved (words, not dots)", () => {
    assert.equal(types.noteAnchorBadge(sent1), "exact");
    assert.equal(types.noteAnchorBadge(sent2), "relocated");
    assert.equal(types.noteAnchorBadge(note({ remap_state: "ambiguous" })), "unresolved");
    assert.equal(types.noteAnchorBadge(note({ remap_state: "orphaned" })), "unresolved");
    assert.equal(types.noteAnchorBadge(resolved), "resolved");
    // DL-2C (Hive Round 5, #11519): "Not in this rev", never a word that collides with the locked noun.
    assert.deepEqual(Object.values(types.NOTE_BADGE_WORDS), ["Exact", "Relocated", "Not in this rev", "Resolved"]);
  });

  test("the tray's one line", () => {
    assert.equal(notes.traySummary(3, 2, "cellEdit"), "3 notes, 2 cell edits");
    assert.equal(notes.traySummary(1, 0), "1 note");
    assert.equal(notes.traySummary(0, 1, "slideEdit"), "1 slide edit");
    assert.equal(notes.traySummary(0, 0), "");
  });

  test("discard is the author's, on drafts only (deliverable.note_discard)", () => {
    assert.deepEqual(notes.planDiscard(myDraft, ME), { ok: true, command: "deliverable.note_discard", args: { note: myDraft.id } });
    assert.equal(notes.planDiscard(myDraft, OTHER).ok, false);
    assert.equal(notes.planDiscard(sent1, ME).ok, false);
  });

  test("draft edits are the author's, never empty, of any length", () => {
    assert.deepEqual(notes.planDraftEdit(myDraft, "Better words", ME), { ok: true, command: "deliverable.note_update", args: { note: myDraft.id, body: "Better words" } });
    assert.equal(notes.planDraftEdit(myDraft, "   ", ME).ok, false);
    const long = Array.from({ length: 800 }, (_, i) => `Paragraph ${i}: make the header bolder.`).join("\n\n");
    assert.ok(long.length > 25_000);
    assert.deepEqual(notes.planDraftEdit(myDraft, long, ME), { ok: true, command: "deliverable.note_update", args: { note: myDraft.id, body: long } });
    assert.equal(notes.planDraftEdit(sent1, "x", ME).ok, false);
  });

  test("batch send names exactly the viewer's drafts (deliverable.note_send_batch)", () => {
    const second = note({ batch_state: "draft", created_at: 6 });
    const plan = notes.planSendBatch("del_1", [myDraft, second, theirDraft, sent1], ME, "thr_agent");
    assert.deepEqual(plan, { ok: true, command: "deliverable.note_send_batch", args: { deliverable: "del_1", notes: [myDraft.id, second.id], thread: "thr_agent" } });
    assert.equal(notes.planSendBatch("del_1", [theirDraft], ME).ok, false);
  });

  test("proposal banner: proposed_count, viewing a proposal, stale pins and moved_by", () => {
    const head = "rev_3";
    assert.equal(notes.proposalBanner({ viewing: revision(), headRevision: head, proposedCount: 0, me: ME }).show, false);
    const waiting = notes.proposalBanner({ viewing: revision(), headRevision: head, proposedCount: 2, me: ME });
    assert.equal(waiting.show, true);
    assert.equal(waiting.head, "2 proposals wait");
    assert.equal(waiting.revision, null);

    const prop = revision({ id: "rev_4", seq: 4, state: "proposed", parents: ["rev_3"], actor: AGENT, change_set_summary: { headline: "14 cells proposed", changed_count: 14, conflict_count: 2 } });
    const fresh = notes.proposalBanner({ viewing: prop, headRevision: head, proposedCount: 1, me: ME });
    assert.equal(fresh.head, "Rev 4 is proposed");
    assert.equal(fresh.words, "14 cells proposed. 2 cells are ones you edited.");
    assert.equal(fresh.stale, false);
    assert.equal(fresh.canAccept, true);

    // The head moved past the proposal's parent: accepting would be refused.
    const moved = notes.proposalBanner({ viewing: prop, headRevision: "rev_5", proposedCount: 1, me: ME });
    assert.equal(moved.stale, true);
    assert.equal(moved.canAccept, false);

    // DL-1C's a_pinned_proposal_goes_stale_only_when_the_head_moves_past_it: the viewer committed, so the proposal
    // no longer builds on the head. It does not include their edits, and the hub refuses Accept (#10613 P1-3).
    const mine = notes.proposalBanner({ viewing: prop, headRevision: "rev_5", proposedCount: 1, pin: { is_stale: true, moved_by: ME, pinned_state: "proposed" }, me: ME });
    assert.equal(mine.stale, true);
    assert.equal(mine.movedByMe, false);
    assert.equal(mine.staleWords, "You changed the file since this was proposed");
    assert.equal(mine.canAccept, false);
    // Even when the pin says fresh, a proposal off the head is not acceptable: the parents check always runs.
    const pinFresh = notes.proposalBanner({ viewing: prop, headRevision: "rev_5", proposedCount: 1, pin: { is_stale: false, pinned_state: "proposed" }, me: ME });
    assert.equal(pinFresh.canAccept, false);
    assert.equal(pinFresh.stale, true);

    const theirs = notes.proposalBanner({ viewing: prop, headRevision: "rev_5", proposedCount: 1, pin: { is_stale: true, moved_by: OTHER, pinned_state: "proposed" }, me: ME });
    assert.equal(theirs.movedByMe, false);
    assert.equal(theirs.canAccept, false);
    assert.match(theirs.staleWords, /changed since this was proposed/);

    // A thread never accepts its own proposal.
    assert.equal(notes.proposalBanner({ viewing: prop, headRevision: head, proposedCount: 1, me: AGENT }).canAccept, false);
  });

  test("resolve proposal commands", () => {
    const prop = revision({ id: "rev_4", state: "proposed" });
    assert.deepEqual(notes.planResolveProposal(prop, "accept"), { ok: true, command: "deliverable.resolve_proposal", args: { revision: "rev_4", decision: "accept" } });
    assert.equal(notes.planResolveProposal(prop, "supersede").ok, false);
    assert.deepEqual(notes.planResolveProposal(prop, "supersede", "rev_5").args, { revision: "rev_4", decision: "supersede", superseded_by: "rev_5" });
    assert.equal(notes.planResolveProposal(revision(), "reject").ok, false);
  });

  test("pin freshness words", () => {
    assert.deepEqual(types.pinFreshness({ is_stale: false }, ME), { stale: false, movedByMe: false, blocksAccept: false, words: "" });
    assert.equal(types.pinFreshness({ is_stale: true, moved_by: OTHER }, ME).words, "The file changed since this was pinned");
    // "Includes your edits" only for a committed pin the viewer moved.
    assert.deepEqual(types.pinFreshness({ is_stale: true, moved_by: ME, pinned_state: "committed" }, ME), { stale: true, movedByMe: true, blocksAccept: false, words: "Includes your edits" });
    assert.equal(types.pinFreshness({ is_stale: true, moved_by: ME, pinned_state: "proposed" }, ME).blocksAccept, true);
    assert.equal(types.pinFreshness({ is_stale: true, moved_by: OTHER, pinned_state: "proposed" }, ME).blocksAccept, true);
  });
});

// --------------------------------------------------------------------------------------- Step 4 fix round

describe("Step 4: contract, mounts, guards and minors (#10613)", () => {
  test("the DL-2B2 contract check is compiled by typecheck, with no casts", () => {
    const src = asEnglish(readFileSync(resolve(APP, "src/deliverables/contractCompat.ts"), "utf8"), { tr: "" });
    // DL-2C: DL-2B2's own types are imported, never copied (a copy cannot catch later drift).
    assert.match(src, /from "\.\/adapters\/types"/);
    for (const name of ["B2DeliverableAdapterProps", "B2DeliverableAdapter", "B2DeliverableCapabilities", "B2OutlineItem"]) assert.match(src, new RegExp(`as ${name}\\b`));
    assert.doesNotMatch(src, /^\s*(interface|type) B2/m, "no copied contract");
    assert.match(src, /B2_ADAPTER_REGISTERS: Assignable<B2DeliverableAdapter, DeliverableAdapter> = true/);
    assert.match(src, /B2_ADAPTER_LIST_REGISTERS/);
    assert.doesNotMatch(src, /as unknown as|as any/);
    // tsconfig compiles everything under src, so `npm run typecheck` holds the check.
    assert.deepEqual(JSON.parse(readFileSync(resolve(APP, "tsconfig.json"), "utf8")).include, ["src"]);
  });

  test("capabilities are DL-2B2's shape", () => {
    const caps = formats.officeCapabilities("", "xlsx");
    assert.deepEqual(Object.keys(caps).sort(), ["annotate", "compare", "edit", "outline", "search", "selectors", "tierUpgrade", "view"]);
    assert.deepEqual(caps.selectors, ["cells", "whole"]);
  });

  test("the main canvas mounts per adapter, deliverable and revision; never per file address", () => {
    assert.equal(surface.mountKey("office", "del_1", "rev_3"), surface.mountKey("office", "del_1", "rev_3"));
    assert.equal(surface.mountStep("office|del_1|rev_3", "office|del_1|rev_3", "unsaved"), "keep");
    assert.equal(surface.mountStep("office|del_1|rev_3", "office|del_1|rev_4", "saved"), "remount");
    // Unsaved, saving or in conflict: a new revision waits rather than dropping the edits.
    for (const state of ["unsaved", "saving", "conflict"]) assert.equal(surface.mountStep("office|del_1|rev_3", "office|del_1|rev_4", state), "hold");
    for (const state of ["saved", "readonly", "proposed"]) assert.equal(surface.isDirty(state), false);
    const src = asEnglish(readFileSync(resolve(APP, "src/deliverables/DeliverableSurface.tsx"), "utf8"), { tr: "" });
    // The main canvas is rendered once, outside the Compare branch.
    assert.equal((src.match(/\{mainCanvas\(\)\}/g) ?? []).length, 1);
    assert.doesNotMatch(src, /fallback=\{[^}]*mainCanvas/);
  });

  test("#20494: in a conflict the tray counts no edits (the file's own notice speaks of them)", () => {
    // Instant auto-save (#43660): edits waiting their pause or a save landing are never counted (no "1 edit" flicker);
    // only edits a failed save left behind are.
    assert.equal(surface.trayEdits("unsaved", 1), 0);
    assert.equal(surface.trayEdits("saving", 1), 0);
    assert.equal(surface.trayEdits("unsaved", 2, true), 2);
    assert.equal(surface.trayEdits("conflict", 2, true), 0);
    assert.equal(surface.trayEdits("saved", 0), 0);
    assert.equal(surface.trayEdits("conflict", 1), 0);
    assert.equal(surface.trayEdits("conflict", 3), 0);
    assert.equal(notes.traySummary(0, surface.trayEdits("conflict", 1), "cellEdit", 0), "");
    assert.equal(surface.composerChips, undefined, "no composer chip of its own: the Steer field is gone (#38561)");
    const src = asEnglish(readFileSync(resolve(APP, "src/deliverables/DeliverableSurface.tsx"), "utf8"), { tr: "" });
    // Instant auto-save (#43660): the tray counts edits only once a save failed.
    assert.match(src, /const pendingEdits = \(\) => trayEdits\(saveState\(\), save\(\)\?\.detail\?\.pendingEdits \?\? 0, failed\(\)\);/);
    assert.match(src, /traySummary\(parts\(\)\.drafts\.length, pendingEdits\(\), editNoun\(\), repliesGoing\(\)\)/);
    // No Steer field reads the selection any more (#38561): what the member says about a part is a note, anchored there.
    assert.doesNotMatch(src, /SteerBar|dlv-steer/);
    assert.doesNotMatch(src, /traySummary\([^)]*save\(\)\?\.detail\?\.pendingEdits/);
  });

  test("a refused save says Conflict (#10613 P2-9)", () => {
    assert.equal(hostMod.isSaveConflict(new hostMod.DeliverableSaveConflict()), true);
    assert.equal(hostMod.isSaveConflict(Object.assign(new Error("x"), { conflict: true })), true);
    assert.equal(hostMod.isSaveConflict(new Error("network")), false);
  });

  test("minors: own-key extension lookup, dot-less names, relocated places, reply counts", () => {
    assert.equal(formats.officeKindOf("", "constructor"), null);
    assert.equal(formats.officeKindOf("", "__proto__"), null);
    assert.equal(registry.resolveDeliverableAdapter("", "x.constructor").id, "fallback");
    assert.equal(registry.bareExtension("README"), "");
    assert.equal(registry.bareExtension("Makefile"), "");
    // A dot-less word is a name (#10801 minor 7): only a dotted bare extension reads as one.
    for (const name of ["xlsx", "Plan", "NOTES", "pdf"]) assert.equal(registry.bareExtension(name), "", name);
    assert.equal(registry.resolveDeliverableAdapter("", "xlsx").id, "fallback");
    assert.equal(registry.bareExtension(".PPTX"), "pptx");
    assert.equal(registry.bareExtension("Q3 model.xlsx"), "xlsx");
    const moved = note({ selector: { kind: "cells", sheet_name: "Q3", range: "A1" }, remapped_selector: { kind: "cells", sheet_name: "Q3", range: "B7" }, remapped_revision: "rev_4", remap_state: "mapped", reply_count: 3 });
    // The relocated place on the revision it was relocated to, as the canvas draws it (#10801 minor 2).
    const row = notes.noteRow(moved, new Map([[moved.id, 1]]), "rev_4");
    assert.equal(row.place, "Q3!B7");
    assert.equal(row.replies, 3);
    assert.equal(row.badge, "relocated");
  });

  test("sent notes number in the order they were sent (#10613 P2-1)", () => {
    const old = note({ created_at: 1, sent_at: 50 });
    const newer = note({ created_at: 10, sent_at: 20, selector: { kind: "slide", slide_index: 0 } });
    const p = notes.partitionNotes([old, newer], ME);
    const n = notes.markerNumbers(p);
    assert.equal(n.get(newer.id), 1);
    assert.equal(n.get(old.id), 2);
  });
});

// ------------------------------------------------------------------------------------- which files Office takes

describe("the Office adapter takes modern OOXML files only", () => {
  const XLSX = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
  /** Formats Office no longer opens, with every type such a file is given. */
  const LEGACY = {
    xls: ["application/vnd.ms-excel"],
    doc: ["application/msword"],
    ppt: ["application/vnd.ms-powerpoint"],
    ods: ["application/vnd.oasis.opendocument.spreadsheet"],
    odt: ["application/vnd.oasis.opendocument.text"],
    odp: ["application/vnd.oasis.opendocument.presentation"],
    rtf: ["application/rtf", "text/rtf"],
  };
  const TABULAR = { csv: ["text/csv"], tsv: ["text/tab-separated-values"] };
  /** The type alone, the extension alone, both, the extension with plain bytes, and with a type that says OOXML. */
  const ways = (ext, mimes) => [["", ext], ["application/octet-stream", ext], [XLSX, ext], ...mimes.flatMap((m) => [[m, ""], [m, ext], [`${m}; charset=binary`, ext]])];
  let office, resolveAs, media;

  before(async () => {
    const [{ officeAdapter }, routing] = await loadMany(["deliverables/office/officeAdapter", "deliverables/adapters/routing"]);
    office = officeAdapter;
    // The app's own order: the media adapters' `canHandle` (`handles(kind)`) and Office's.
    media = ["pdf", "image", "audio", "video", "model3d", "data", "markdown", "diff", "html", "code"].map((kind) => ({ id: kind, kind, canHandle: routing.handles(kind), capabilities: () => ({}), Component: () => null }));
    resolveAs = (mime, name) => {
      const undo = registry.registerDeliverableAdapters(...media, officeAdapter);
      try {
        return registry.resolveDeliverableAdapter(mime, name);
      } finally {
        undo();
      }
    };
  });

  test("legacy Office, OpenDocument, RTF, CSV and TSV are not Office files, by name or by type", () => {
    for (const [ext, mimes] of Object.entries({ ...LEGACY, ...TABULAR })) {
      for (const [mime, e] of ways(ext, mimes)) {
        assert.equal(formats.officeKindOf(mime, e), null, `${ext}: "${mime}" .${e}`);
        assert.equal(office.canHandle(mime, e), false, `${ext}: "${mime}" .${e}`);
      }
    }
  });

  test("legacy files go to the fallback card, CSV and TSV to the data grid", () => {
    for (const [ext, mimes] of Object.entries(LEGACY)) {
      for (const [mime, e] of ways(ext, mimes)) assert.equal(resolveAs(mime, e ? `Q3 plan.${e}` : "Q3 plan"), registry.fallbackAdapter, `${ext}: "${mime}" .${e}`);
    }
    assert.equal(registry.fallbackAdapter.id, "fallback");
    for (const [ext, mimes] of Object.entries(TABULAR)) {
      for (const [mime, e] of ways(ext, mimes)) assert.equal(resolveAs(mime, e ? `Orders.${e}` : "Orders").id, "data", `${ext}: "${mime}" .${e}`);
    }
  });

  test("CAD files go to the fallback card with their own extension; the models three.js draws still go to the 3D view", () => {
    for (const [ext, mime] of [["step", "model/step"], ["stp", "model/step"], ["iges", "model/iges"], ["igs", "model/iges"], ["dxf", "image/vnd.dxf"]]) {
      for (const [m, e] of [["", ext], ["text/plain", ext], ["application/octet-stream", ext], [mime, ext], [mime, ""]]) assert.equal(resolveAs(m, e ? `Bracket.${e}` : "Bracket"), registry.fallbackAdapter, `"${m}" .${e}`);
      for (const m of ["text/plain", "application/octet-stream", mime]) assert.equal(formats.deliverableExt({ name: `Bracket.${ext}`, media_type: m }), ext, `"${m}" .${ext}`);
    }
    for (const [ext, mime] of [["glb", "model/gltf-binary"], ["gltf", "model/gltf+json"], ["stl", "model/stl"], ["obj", "model/obj"]]) for (const [m, e] of [["", ext], [mime, ext], [mime, ""]]) assert.equal(resolveAs(m, e ? `Bracket.${e}` : "Bracket").id, "model3d", `"${m}" .${e}`);
  });

  test("a CAD or mesh file titled without an extension goes by its type (#59269 minors 1 and 2)", () => {
    const ext = (name, media_type) => formats.deliverableExt({ name, media_type });
    for (const [mime, e] of [["model/step", "step"], ["application/step", "step"], ["model/iges", "iges"], ["image/vnd.dxf", "dxf"], ["image/dxf", "dxf"], ["image/vnd.dwg", "dwg"], ["image/x-dwg", "dwg"], ["image/dwg", "dwg"]]) {
      assert.equal(ext("Mounting bracket", mime), e, mime);
      assert.equal(ext("Bracket.final", mime), e, `${mime}: an unknown suffix gives way to the type`);
      assert.equal(resolveAs(mime, `.${e}`), registry.fallbackAdapter, mime);
    }
    // Their short names are known, and stay as the file has them.
    assert.equal(ext("Hinge pin.stp", "model/step"), "stp");
    assert.equal(ext("Housing.igs", "model/iges"), "igs");
    // An STL or a PLY known by its type alone has a loader's name, so the 3D view draws it.
    for (const [mime, e] of [["application/sla", "stl"], ["model/ply", "ply"]]) {
      assert.equal(ext("Bracket", mime), e, mime);
      assert.equal(resolveAs(mime, `.${e}`).id, "model3d", mime);
      assert.equal(resolveAs(mime, "Bracket").id, "model3d", mime);
    }
  });

  test("a file nothing draws is known before it opens, so its card in a thread is its head alone from its first paint (#59319)", () => {
    const undo = registry.registerDeliverableAdapters(...media, office);
    try {
      // The card asks by name and type alone (`library.ts` `previewable`); the registry is what draws it: the two never differ.
      const bare = (name, media_type, source) => {
        const ext = formats.deliverableExt({ name, media_type, source });
        const drawn = registry.resolveDeliverableAdapter(media_type, ext ? `.${ext}` : "") !== registry.fallbackAdapter;
        assert.equal(library.previewable(name, media_type, source), drawn, `${name} (${media_type})`);
        return !drawn;
      };
      for (const [name, mime] of [["Bracket.step", "model/step"], ["Bracket", "model/step"], ["Pin.stp", "text/plain"], ["Floor plan.dxf", "image/vnd.dxf"], ["Launch.zip", "application/zip"], ["Press note.rtf", "application/rtf"]]) assert.equal(bare(name, mime), true, name);
      for (const [name, mime] of [["Capsule.glb", "model/gltf-binary"], ["Bracket", "application/sla"], ["Q3 plan.xlsx", XLSX], ["Q3 plan", XLSX], ["Notes.md", "text/markdown"], ["Shot", "image/png"], ["main.rs", "text/plain"]]) assert.equal(bare(name, mime), false, name);
      // Titled in words, its type unsaid: its own file's ending tells, as it does where it opens.
      const at = (path) => ({ kind: "node", node: "nod_a", path });
      assert.equal(bare("Launch plan", "application/octet-stream", at("/w/plan.pdf")), false);
      assert.equal(bare("Launch bundle", "application/octet-stream", at("/w/launch.pillpack")), true);
    } finally {
      undo();
    }
    const read = (f) => asEnglish(readFileSync(new URL(`../src/${f}`, import.meta.url), "utf8"), { tr: "" });
    // Its one row, as a provider's file never pulled has; a live Google file is drawn by its own adapter, whatever its type.
    assert.match(read("thread/DeliverableCard.tsx"), /const drawn = \(\) => previewable\(props\.deliverable\.name, props\.deliverable\.media_type, props\.deliverable\.source\);/);
    assert.match(read("thread/DeliverableCard.tsx"), /data-compact=\{hasCrop\(\) \? undefined : "true"\}/);
    // The strip is for a file a card draws, too large for one: it says its size alone, never a file nothing draws.
    assert.match(read("thread/DeliverableCard.tsx"), /const bare = createMemo\(\(\) => props\.deliverable\.source\.kind !== "provider" && !release\(\) && !spared\(\) && drawn\(\) && cardSaysSize\(props\.deliverable, cropBytes\(\)\)\)/);
    assert.match(read("thread/thread-lineage.css"), /\.dlc\[data-bare\] \.dlc-crop\{height:72px\}/);
  });

  test("every modern OOXML file goes to Office, by its name or, with none, its type; exactly as `ooxmlKindOf` reads it", async () => {
    const [T] = await loadMany(["deliverables/office/officeTypes"]);
    const kinds = { xlsx: "spreadsheet", docx: "document", pptx: "presentation" };
    for (const [kind, exts] of Object.entries(OOXML)) {
      for (const ext of exts) {
        assert.equal(resolveAs("", `Q3 plan.${ext}`), office, ext);
        assert.equal(kinds[T.ooxmlKindOf(ext)], kind, ext);
      }
    }
    for (const [mime, kind] of OOXML_TYPES) {
      assert.equal(formats.officeKindOf(mime, ""), kind, mime);
      assert.equal(kinds[T.ooxmlKindOf("", mime)], kind, mime);
      assert.equal(resolveAs(mime, "Q3 plan"), office, mime);
    }
  });

  test("a legacy file keeps its own extension, for the fallback card's words", () => {
    for (const [ext, mimes] of Object.entries(LEGACY)) {
      assert.equal(formats.deliverableExt({ name: `Q3 plan.${ext}`, media_type: "application/octet-stream" }), ext);
      assert.equal(formats.deliverableExt({ name: "Q3 plan", media_type: mimes[0] }), ext);
    }
  });
});

// ------------------------------------------------------------------------------------- Fix Round 2 (#10801)

describe("Fix Round 2: sends, saves, tier switches (#10801, #10807)", () => {
  test("P1-5: a sent note is hidden only until a read shows it sent", () => {
    const d1 = note({ batch_state: "draft" });
    const d2 = note({ batch_state: "draft", selector: { kind: "cells", sheet_name: "Q3", range: "A1" } });
    const sentIds = new Set([d1.id, d2.id]);
    // Before the host reads again: still drafts in its answer, hidden so they can't be sent twice.
    assert.deepEqual(notes.liveNotes([d1, d2], new Set(), sentIds), []);
    // The host reads again with the same ids, now sent: they are back (Open list, count, markers).
    const reread = [{ ...d1, batch_state: "sent" }, { ...d2, batch_state: "sent" }];
    const live = notes.liveNotes(reread, new Set(), sentIds);
    assert.deepEqual(live.map((n) => n.id), [d1.id, d2.id]);
    const p = notes.partitionNotes(live, ME);
    assert.deepEqual(p.open.map((n) => n.id), [d1.id, d2.id]);
    assert.equal(notes.withNumbers(notes.visibleNotes(p, "open"), notes.markerNumbers(p)).length, 2);
    // A discarded draft never comes back (note_discard deletes it).
    assert.deepEqual(notes.liveNotes([{ ...d1, batch_state: "sent" }], new Set([d1.id]), new Set()), []);
    const src = asEnglish(readFileSync(resolve(APP, "src/deliverables/DeliverableSurface.tsx"), "utf8"), { tr: "" });
    assert.match(src, /liveNotes\(props\.notes, gone\(\), sent\(\)\)/);
    // DL-2C: one send sends every draft and reply (`planSendUpdates`); the drafts sent leave the tray at once.
    assert.match(src, /setSent\(\(s\) => new Set\(\[\.\.\.s, \.\.\.drafts\.map\(\(d\) => d\.id\)\]\)\)/);
  });

  test("P2-13: dropped edits reset the word, never say Saved", () => {
    const office = asEnglish(readFileSync(resolve(APP, "src/deliverables/office/OfficeView.tsx"), "utf8"), { tr: "" });
    // Never "saved" without a save: dropped edits reset the word instead.
    assert.match(office, /report\(props\.readOnly \? "readonly" : "saved", \{ reset: true \}\)/);
    assert.doesNotMatch(office, /message: "Edits discarded"/);
    const surfaceSrc = asEnglish(readFileSync(resolve(APP, "src/deliverables/DeliverableSurface.tsx"), "utf8"), { tr: "" });
    assert.match(surfaceSrc, /setSave\(detail\?\.reset \? null : \{ state, detail \}\)/);
  });

  test("minors: places on the viewed revision, torn-down mounts, formula bar, exports, reactive host", () => {
    const moved = note({ selector: { kind: "cells", sheet_name: "Q3", range: "A1" }, remapped_selector: { kind: "cells", sheet_name: "Q3", range: "B7" }, remapped_revision: "rev_4", remap_state: "mapped" });
    const nums = new Map([[moved.id, 1]]);
    assert.equal(notes.noteRow(moved, nums, "rev_4").place, "Q3!B7");
    assert.equal(notes.noteRow(moved, nums, "rev_3").place, "Q3!A1");
    const surfaceSrc = asEnglish(readFileSync(resolve(APP, "src/deliverables/DeliverableSurface.tsx"), "utf8"), { tr: "" });
    assert.match(surfaceSrc, /if \(!current\(\)\) return;/);
    // Instant auto-save (#43660): the host's sink, wrapped so each save's revision is this mount's own from the moment the
    // hub commits it; still none without the host's (`ownSink` is null then).
    assert.match(surfaceSrc, /get saveSink\(\) \{\n\s*return ownSink\(\);/);
    assert.match(surfaceSrc, /const ownSink = createMemo\(\(\): DeliverableSaveSink \| null => \{\s*const sink = props\.saveSink;\s*if \(!sink\) return null;/);
    assert.match(surfaceSrc, /<DeliverableHostContext value=\{host\}>/);
    const index = asEnglish(readFileSync(resolve(APP, "src/deliverables/index.ts"), "utf8"), { tr: "" });
    for (const name of ["DeliverableSaveConflict", "isSaveConflict", "type DeliverableSaveInfo", "type ConfirmDiscard"]) assert.ok(index.includes(name), name);
  });
});

// ------------------------------------------------------------------------------------- the surface, rendered

describe("DeliverableSurface rendered on the server", () => {
  let out;
  let src;
  let render;

  before(async () => {
    const { build } = await import("vite");
    const solid = (await import("@solidjs/vite-plugin")).default;
    // The entry sits inside the app so its imports (@solidjs/web, solid-js) resolve from the app's node_modules.
    src = mkdtempSync(join(here, ".dlv-ssr-src-"));
    // The bundle sits inside the app's node_modules so its external imports (solid-js, @solidjs/web) resolve there.
    out = mkdtempSync(join(APP, "node_modules", ".dlv-ssr-"));
    const surfacePath = resolve(APP, "src/deliverables/DeliverableSurface.tsx");
    writeFileSync(
      join(src, "entry.tsx"),
      `import { renderToString } from "@solidjs/web";
import { DeliverableSurface } from ${JSON.stringify(surfacePath)};
const Probe = (p: any) => <div data-probe={p.placement} data-dim={String(p.dimPaper)} data-readonly={String(p.readOnly)} data-notes={String(p.notes.length)} data-numbers={p.notes.map((n: any) => n.number).join(",")} />;
export const probe = { id: "probe", kind: "data", canHandle: () => true, capabilities: () => ({ view: true, annotate: true, edit: true, search: false, outline: false, compare: true, selectors: ["whole"], tierUpgrade: false }), Component: Probe };
export function render(props: any) {
  // An empty asset manifest: lazy adapters render their Loading fallback on the server.
  return renderToString(() => <DeliverableSurface {...props} />, { manifest: {} as any });
}
`,
    );
    await build({
      configFile: false,
      root: src,
      logLevel: "warn",
      plugins: [solid()],
      define: { __PILL_APP_VERSION__: JSON.stringify("") },
      resolve: { alias: SYNC_ALIAS },
      ssr: { noExternal: [/^@ui-sdk\//] },
      build: { ssr: join(src, "entry.tsx"), outDir: out, emptyOutDir: true, target: "node22", sourcemap: false },
    });
    // The bundle's chunks are ES modules wherever it sits.
    writeFileSync(join(out, "package.json"), '{"type":"module"}\n');
    const entry = ["entry.mjs", "entry.js"].map((f) => join(out, f)).find((f) => existsSync(f));
    assert.ok(entry, "the server bundle was written");
    const mod = await import(pathToFileURL(entry).href);
    render = (over) => mod.render({ adapter: mod.probe, deliverable: deliverable(), revision: revision(), fileUrl: "/files/stream/tkt_1", theme: "dark", me: ME, notes: [], ...over });
  });


  after(() => {
    for (const dir of [out, src]) if (dir && existsSync(dir)) rmSync(dir, { recursive: true, force: true });
  });

  /** The top bar's direct slots, in order, from the rendered markup. */
  const slotsOf = (html) => {
    const bar = /<header class="dlv-bar"[^>]*>([\s\S]*?)<\/header>/.exec(html);
    assert.ok(bar, "a top bar");
    return [...bar[1].matchAll(/data-slot="(left|center|right)"/g)].map((m) => m[1]);
  };

  for (const placement of ["inline", "panel", "fullpage", "compare", "mobile"]) {
    test(`${placement}: three slots (none in a card), the state word, true white paper`, () => {
      const html = render({ placement, onPlacementChange() {}, onClose() {}, onSteer() {}, compare: { revision: revision({ id: "rev_2", seq: 2 }), fileUrl: "/files/stream/tkt_0" } });
      assert.match(html, new RegExp(`data-placement="${placement}"`));
      if (placement === "inline") assert.doesNotMatch(html, /class="dlv-bar"/, "a card is the file alone");
      else {
        assert.deepEqual(slotsOf(html), ["left", "center", "right"]);
        // "Saved" only for a while after a save lands (5.2): a file just opened says nothing.
        assert.match(html, /class="dlv-save is-saved"[^>]*><\/span>/);
      }
      assert.match(html, /data-paper="white"/);
      assert.doesNotMatch(html, /·|&middot;|&#183;|status-dot|class="[^"]*\bdot\b/);
      assert.match(html, /Q3 model\.xlsx/);
      assert.match(html, new RegExp(`data-probe="${placement}"`));
      assert.match(html, /data-dim="false"/);
      if (placement === "mobile") assert.match(html, /class="dlv-nav dlv-bottom"/);
      else assert.doesNotMatch(html, /dlv-bottom/);
      // No Steer field anywhere (#38561); with nothing waiting no foot (Compare's decision only with a proposal to decide):
      // the canvas has the height.
      assert.doesNotMatch(html, /dlv-steer/);
      assert.doesNotMatch(html, /class="dlv-foot(?! dlv-decide)/);
      if (placement === "compare") assert.equal((html.match(/data-probe="compare"/g) ?? []).length, 2);
      if (placement !== "inline") assert.match(html, /Rev 3/);
    });
  }

  test("the bar: three .dlv-bar-slot rows, its actions drawn as the sprite's icons (waves/active #18077)", () => {
    const barOf = (html) => /<header class="dlv-bar"[^>]*>([\s\S]*?)<\/header>/.exec(html)?.[1] ?? "";
    for (const placement of ["panel", "fullpage", "compare", "mobile"]) {
      const html = render({ placement, onPlacementChange() {}, onClose() {}, canShowBeside: true, compare: { revision: revision({ id: "rev_2", seq: 2 }), fileUrl: "/files/stream/tkt_0" } });
      const bar = barOf(html);
      // The shared surface's host slot (display:contents) once took the bar's slots apart: the two never share a name.
      assert.doesNotMatch(html, /class="dlv-slot"/, `${placement}: no .dlv-slot`);
      assert.equal((bar.match(/<div class="dlv-bar-slot" data-slot="(left|center|right)"/g) ?? []).length, 3, `${placement}: three .dlv-bar-slot`);
      // No typed glyph stands in for an icon.
      assert.doesNotMatch(bar, /[‹⋯×]/, `${placement}: the bar's icons are the sprite's`);
      if (placement !== "compare") assert.match(bar, /<use href="#i-more"/, `${placement}: More is the sprite's icon`);
    }
    // A file that takes notes offers Notes; read only with none, no Notes at all (#38104 req 3); with some, Notes stays.
    const panel = barOf(render({ placement: "panel", onPlacementChange() {}, onClose() {}, sendCommand: async () => ({}) }));
    for (const placement of ["panel", "fullpage", "mobile"]) {
      assert.doesNotMatch(barOf(render({ placement, onPlacementChange() {}, onClose() {} })), /dlv-notes-btn/, `${placement}: read only with no notes, no Notes toggle`);
      const noted = [{ id: "dnt_1", deliverable: "del_1", revision: "rev_3", selector: { kind: "whole" }, body: "Kept", author: ME, status: "open", batch_state: "sent", remap_state: "exact", created_at: 1, updated_at: 1, rev: 1, created_rev: 1 }];
      assert.match(barOf(render({ placement, onPlacementChange() {}, onClose() {}, notes: noted })), /dlv-notes-btn/, `${placement}: read only with a note, Notes stays to read it`);
    }
    assert.match(panel, /<button[^>]*class="dlv-icon-btn dlv-expand"[^>]*aria-label="Expand"[^>]*title="Expand"[^>]*>[\s\S]{0,80}?<svg class="ic"[^>]*>[\s\S]{0,40}?<use href="#i-full"/, "Expand is an icon");
    assert.doesNotMatch(panel, />\s*Expand\s*</, "never a word's pill");
    assert.match(panel, /aria-label="Close"[^>]*>[\s\S]{0,80}?<svg class="ic"[^>]*>[\s\S]{0,40}?<use href="#i-x"/);
    // Notes is its icon: no word in the bar, and no count while there are no notes.
    assert.match(panel, /class="dlv-btn dlv-notes-btn[^"]*"[^>]*>[\s\S]{0,240}?<use href="#i-note"/);
    assert.doesNotMatch(panel, /dlv-notes-word|dlv-notes-n|>\s*Notes\s*</, "never a word's pill, never a count of none");
    // Its tip and its label say Notes whole (#18388).
    const notesBtn = panel.match(/<button[^>]*class="dlv-btn dlv-notes-btn[^"]*"[^>]*>/)?.[0] ?? "";
    for (const attr of ['data-count="0"', 'title="Notes"', 'aria-label="Notes, 0"']) assert.ok(notesBtn.includes(attr), `the Notes toggle carries ${attr} (${notesBtn})`);
    const full = barOf(render({ placement: "fullpage", onPlacementChange() {}, onClose() {}, canShowBeside: true }));
    assert.match(full, /<button[^>]*class="dlv-icon-btn dlv-beside"[^>]*aria-label="Show beside the thread"[^>]*title="Show beside the thread"[^>]*>[\s\S]{0,80}?<svg class="ic"[^>]*>[\s\S]{0,40}?<use href="#i-beside"/);
    assert.doesNotMatch(full, />\s*Show beside the thread\s*</);
    // Its start is Close, then the steps among the files it stands with: never a trail (ux/deliverable-navigation R1, R2).
    assert.doesNotMatch(full, /#i-back|u-cr/, "one file: no steps, never a dead pair");
    assert.match(full, /data-slot="left"[\s\S]*class="dlv-icon-btn dlv-close"[^>]*aria-label="Close"[\s\S]*class="dlv-title"/);
    const among = { at: 1, total: 5, counted: true, name: "b", before: "a.pdf", after: "c.pdf", onStep() {} };
    for (const placement of ["panel", "fullpage", "compare", "mobile"]) {
      const html = render({ placement, onPlacementChange() {}, onClose() {}, siblings: among });
      const bar = barOf(html);
      const order = ["dlv-close", 'data-step="-1"', 'data-step="1"', "dlv-sibs-n", "dlv-title"].map((x) => bar.indexOf(x));
      if (placement === "panel") assert.ok(order[0] > order[4], "the Side Panel's Close stays at the end");
      assert.deepEqual(order.slice(placement === "panel" ? 1 : 0), [...order.slice(placement === "panel" ? 1 : 0)].sort((a, b) => a - b), placement);
      assert.equal(bar.match(/dlv-close/g)?.length, 1, `${placement}: one way out`);
      assert.match(bar, /role="group"[^>]*aria-label="File 2 of 5"/, placement);
      assert.match(bar, /title="a\.pdf"/, `${placement}: a step's tip is the file it goes to`);
      assert.match(html, /<header class="dlv-bar"[^>]*data-steps="2"/, placement);
      assert.doesNotMatch(bar, /u-cr/, placement);
    }
    // Both ends stop; a list whose length is not known has no count, and one file has no steps.
    const last = barOf(render({ placement: "fullpage", onPlacementChange() {}, onClose() {}, siblings: { ...among, at: 4 } }));
    assert.match(last, /<button[^>]*data-step="1"[^>]*disabled/);
    const cut = barOf(render({ placement: "fullpage", onPlacementChange() {}, onClose() {}, siblings: { ...among, counted: false } }));
    assert.match(cut, /aria-label="Files"/);
    assert.doesNotMatch(cut, /dlv-sibs-n|dlv-at/);
    const alone = render({ placement: "fullpage", onPlacementChange() {}, onClose() {}, siblings: { ...among, at: 0, total: 1 } });
    assert.match(alone, /<header class="dlv-bar"/);
    assert.doesNotMatch(alone, /dlv-sibs|data-steps/);
  });

  test("Find in file opens its field on a phone too: a row of its own under the bar, the tools staying in the bottom bar", () => {
    // A phone's tools stand in the bottom bar and the tool row is not drawn, so Find in file (More, or its keys) once
    // opened nothing there.
    const code = asEnglish(readFileSync(resolve(APP, "src/deliverables/DeliverableSurface.tsx"), "utf8"), { tr: "" });
    // One element upright (a line under the bar's) and on its side (the bar), so a turn keeps the field and its keys.
    assert.match(code, /<Show when=\{finding\(\) && \(props\.placement === "mobile" \|\| barFind\(\)\)\}>\s*<div class=\{barFind\(\) \? "dlv-bar-find" : "dlv-find-row"\}>\{findBar\(\)\}<\/div>\s*<\/Show>/);
    const css = readFileSync(resolve(APP, "src/deliverables/deliverables.css"), "utf8");
    assert.match(css, /\.dlv-find-row \.dlv-find\{flex:1 1 auto;margin:0\}/);
    assert.match(css, /\.dlv-find-row \.dlv-find-input\{flex:1 1 0;width:auto;min-width:0\}/);
  });

  test("the bar's sheet: one slim flex row, 6px above and below (44px), the gutter at both ends, an empty middle drawn as nothing", () => {
    const noComments = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "");
    const css = readFileSync(resolve(APP, "src/deliverables/deliverables.css"), "utf8");
    assert.doesNotMatch(noComments(css), /\.dlv-slot\b/);
    assert.match(css, /\.dlv-bar\{display:flex;align-items:center;gap:12px;box-sizing:border-box;[^}]*min-height:calc\(44px \+ 1px\);padding:6px var\(--u-gutter\)/);
    assert.match(css, /\.dlv-bar-slot\[data-slot=left\]\{gap:8px;flex:1 1 0\}/);
    // Empty is what it shows: an adapter's portaled toolbar with no tool in it draws nothing either (#18388 M1).
    assert.match(css, /\.dlv-bar-slot\[data-slot=center\]:not\(:has\(\.dlv-tools>\*,\.dlv-find,\.dlv-stepper,\.dlv-cmpview\)\)\{display:none\}/);
    assert.doesNotMatch(css, /\.dlv-bar-slot\[data-slot=center\]:empty/);
    // The end of the row keeps the gutter alone; the group at its start has its first glyph on the other (#18388 M4).
    assert.match(css, /\.dlv-bar-slot\[data-slot=right\]>\.dlv-btn:last-child\{margin-inline-end:0\}/);
    assert.match(css, /\.dlv-bar \.dlv-lead:first-child\{margin-inline-start:-8px\}/);
    assert.match(css, /\.dlv-bar \.dlv-lead:first-child\{margin-inline-start:-12px\}/);
    assert.doesNotMatch(noComments(css), /\.u-cr\b/, "no trail in a file's bar");
    // Under a finger the bar's glyphs are 18px in 44px targets.
    assert.match(css, /@media \(pointer:coarse\)\{[\s\S]*?\.dlv-bar \.ic,:is\(\.dlv-tool,\.dlv-btn,\.dlv-icon-btn,\.dlv-tab\)>\.ic\{width:18px;height:18px\}/);
    // Notes is its icon at every count (Iter 1.5): as quiet as the bar's other icons, never a pill's or a circle's face.
    assert.match(css, /\.dlv-notes-btn\{flex:none;width:auto;min-width:var\(--u-tap\);padding:0 6px;gap:3px;background-color:transparent;color:var\(--u-text-2\)\}/);
    assert.doesNotMatch(css, /\.dlv-notes-btn\[data-count="0"\]/);
    assert.doesNotMatch(css, /dlv-notes-word/);
    // A tool drawn as its icon has no face at rest; the one that matters now takes the primary fill, never a dot.
    assert.match(css, /\.dlv-tool\.is-icon\{width:var\(--u-tap\);min-width:var\(--u-tap\);padding:0;background-color:transparent;color:var\(--u-text-2\)\}/);
    assert.match(css, /\.dlv-tool\.is-icon\.is-primary,\.dlv-tool\.is-icon\.is-primary:hover:not\(:disabled\)\{background-color:var\(--u-button\);color:var\(--u-on-button\)\}/);
    assert.match(css, /\.dlv-bar-slot\[data-slot=right\]\{[^}]*flex:none;[^}]*margin-inline-start:auto\}/);
    // Only beside a strip in a phone's bar on its side is the name held, so the strip has room: 112px at the least, and
    // 90px on the smallest while a word that needs the member (Save failed, Conflict) stands beside it.
    // (`max-content` is no limit: a signed file's name in a narrow bar, no wider than its words, so either way it reads it starts at the start.)
    const held = [...css.matchAll(/([^{}]*\.dlv-title)\{[^}]*max-width:([^;}]*)/g)].map((m) => [m[1].trim(), m[2]]).filter(([, most]) => most !== "max-content" && most !== "100%");
    const strip = ".dlv[data-placement=mobile][data-short-wide=true]>.dlv-bar:has([data-strip],.pdfe-bar)>.dlv-bar-slot[data-slot=left]";
    assert.deepEqual(held, [[`${strip}>.dlv-title`, "max(112px,18cqi)"], [`${strip}:has(>.dlv-head-btn)>.dlv-title`, "max(112px,14cqi)"], [`${strip.replace(">.dlv-bar-slot", ":has(.dlv-save:is(.is-error,.is-conflict))>.dlv-bar-slot")}>.dlv-title`, "90px"], [`${strip.replace(":has([data-strip],.pdfe-bar)", "[data-steps]:has(.dlv-tools>*):has(.dlv-save:is(.is-error,.is-conflict))")}>.dlv-title`, "90px"]], "the name takes what the actions leave it");
    assert.doesNotMatch(css, /\.dlv\[data-placement=mobile\] \.dlv-title\{[^}]*max-width/);
    assert.match(css, /@media \(pointer:coarse\)\{\s*\.dlv-bar\{min-height:calc\(50px \+ 1px\);padding-block:3px\}/);
    assert.match(css, /\.dlv\[data-placement=mobile\]\{[^}]*padding-top:var\(--u-safe-t\)/);
    const shared = readFileSync(resolve(APP, "src/deliverables/sharedSurface.css"), "utf8");
    assert.match(shared, /\.dlv-host-slot,\.dlv-shared\{display:contents\}/);
    assert.doesNotMatch(noComments(shared), /\.dlv-slot\b/);
    const md = readFileSync(resolve(APP, "src/deliverables/adapters/adapters.css"), "utf8");
    assert.match(md, /\.dla-md-body\{box-sizing:border-box;/);
  });

  test("a file opening or that did not load: a host's way out in the bar, Try again at its own size (waves/active #18129)", () => {
    const view = asEnglish(readFileSync(resolve(APP, "src/deliverables/DeliverableView.tsx"), "utf8"), { tr: "" });
    assert.match(view, /import \{ ReaderTrouble, type TroubleFile \} from "\.\.\/files\/ReaderTrouble";/);
    assert.match(view, /: props\.placement !== "inline" \? \(\s*<ReaderTrouble why=\{why\(\)\} machine=\{troubleMachine\(\)\} reason=\{deliverableReason\(why\(\)\)\} file=\{troubleFile\(why\(\), true\)\} onRetry=\{retry\} \/>/);
    assert.match(view, /<div class="dlv-state dlv-trouble" role="alert">\s*<p>\{loadErrorMessage\(record\(\)\?\.name, why\(\)\)\}<\/p>\s*<\/div>/, "a card's crop is inert: its words, no Retry it could never press");
    // The machine by name: a file on one (Files), or a deliverable whose source is one (#18388 M2).
    assert.match(view, /return machineName\(nodeTarget\(\)\?\.node \?\? \(src\?\.kind === "node" \? src\.node : null\)\) \|\| null;/);
    // It has no way back of its own, so it is an alert, announced on insertion (#18388 M3, Step 3 Minor #2).
    const rt = asEnglish(readFileSync(resolve(APP, "src/files/ReaderTrouble.tsx"), "utf8"), { tr: "" });
    assert.match(rt, /<div class="u-col" role="alert" data-reader-trouble="">/);
    assert.doesNotMatch(rt, /props\.back/);
    // Opening, cancelled and failed alike, outside a card: the surface's own bar, whether or not the host closes the file.
    assert.match(view, /<Show when=\{props\.placement !== "inline"\} fallback=\{stateBody\(\)\}>\s*<DeliverableStateShell\s/);
    assert.match(view, /<FileLead onClose=\{!panel\(\) && props\.onClose \? /);
    assert.match(view, /<Show when=\{panel\(\) && props\.onClose\}>\s*<FileClose /);
    assert.doesNotMatch(view, /fileTrail|props\.trail/);
    const css = readFileSync(resolve(APP, "src/deliverables/deliverables.css"), "utf8");
    // One .dlv-state rule (#18388 M6).
    assert.match(css, /\.dlv-state\{display:grid;gap:10px;align-self:start;align-content:start;box-sizing:border-box;margin:0;padding:24px var\(--u-gutter\)\}/);
    assert.equal(css.match(/(^|\n)\.dlv-state\{/g)?.length, 1, "one .dlv-state rule");
    // The phone's opening bar is the surface's height on any pointer (#18388 M4).
    assert.match(css, /\.dlv-state-shell\[data-placement=mobile\] \.dlv-bar\{min-height:calc\(50px \+ 1px\);padding-block:3px\}/);
    assert.match(css, /\.dlv\[data-placement=mobile\] \.dlv-bar\{min-height:calc\(50px \+ 1px\);padding-block:3px\}/, "the same height once it is open");
    assert.match(css, /\.dlv-state\.dlv-trouble\{justify-items:start\}/);
    assert.match(css, /\.dlv-state-shell\{display:grid;grid-template-rows:auto minmax\(0,1fr\);height:100%;/);
    assert.match(css, /\.dlv-fallback\{[^}]*align-content:start;align-self:start;/);
    // A file not read says its kind and size in the bar's own place and width, so a press of Cancel moves nothing away.
    const place = "align-self:center;justify-self:center;";
    const width = "width:min(360px,calc(100% - 2*var(--u-gutter)));";
    for (const at of [".dla-stream{", ".dlv-fallback.dla-tile.is-opened{"]) {
      const rule = css.slice(css.indexOf(`\n${at}`) + 1).split("\n")[0];
      assert.ok(rule.startsWith(at) && rule.includes(place) && rule.includes(width.slice(0, -1)) && rule.includes("margin:auto"), `${at} ${rule}`);
    }
  });

  test("Dim paper is opt-in and reaches the adapter", () => {
    const html = render({ placement: "panel", dimPaper: true });
    assert.match(html, /data-paper="dim"/);
    assert.match(html, /data-dim="true"/);
  });

  test("read-only and proposed revisions say so in words", () => {
    assert.match(render({ placement: "panel", readOnly: true }), /class="dlv-save is-readonly"[^>]*>Read-only</);
    const prop = revision({ id: "rev_4", seq: 4, state: "proposed", parents: ["rev_3"], actor: AGENT, summary: "Agent edits" });
    const html = render({ placement: "fullpage", revision: prop, proposedCount: 1, sendCommand: async () => ({}) });
    // A proposal in view reads Read-only; the revision pill already says Proposed (5.2).
    assert.match(html, /class="dlv-save is-proposed"[^>]*>Read-only</);
    assert.match(html, /Proposed rev 4/);
    assert.match(html, /class="dlv-proposal/);
    assert.match(html, />Accept</);
    assert.match(html, /data-readonly="true"/);
  });

  test("an old revision shows which one is latest", () => {
    assert.match(render({ placement: "fullpage", revision: revision({ id: "rev_1", seq: 1 }), latestSeq: 3 }), /Viewing rev 1, latest is 3/);
  });

  test("notes: the rail, the tray summary and only the viewer's drafts", () => {
    const html = render({
      placement: "fullpage",
      sendCommand: async () => ({}),
      notes: [
        note(),
        note({ batch_state: "draft", selector: { kind: "cells", sheet_name: "Q3", range: "A1" } }),
        note({ batch_state: "draft", created_at: 99, selector: { kind: "cells", sheet_name: "Q3", range: "B2" } }),
        note({ batch_state: "draft", author: OTHER }),
      ],
    });
    assert.match(html, /data-notes="open"/);
    // Drafts wait in Notes' "Ready to send"; the foot's tray bar says what waits and sends it in one (7.1).
    assert.match(html, /Ready to send/);
    // `#19158`: tokens, no prose ("2 notes", never "2 notes ready").
    assert.match(html, /2 notes/);
    assert.doesNotMatch(html, /2 notes ready/);
    // The Notes toggle counts them beside its icon, and its label says the same.
    assert.match(html, /aria-label="Notes, 3"/);
    assert.match(html, /<span class="dlv-notes-n">3<\/span>/);
    assert.match(html, /data-notes="3"/);
    // Adapters get the rail's numbers on every note.
    assert.match(html, /data-numbers="1,2,3"/);
  });

  test("the registry's own adapters render without a page", () => {
    const html = render({ placement: "panel", adapter: undefined });
    assert.deepEqual(slotsOf(html), ["left", "center", "right"]);
    assert.match(html, /data-adapter="office"/);
    const other = render({ placement: "panel", adapter: undefined, deliverable: deliverable({ name: "scan.tiff", media_type: "image/tiff" }) });
    assert.match(other, /data-adapter="fallback"/);
  });
});

// ------------------------------------------- DL-3B Track 3B-B P2-5: the scroll across Expanded and Panel (#29444)

/**
 * `sharedSurface.tsx` compiled as it is, with what it needs no page for stood in: Solid's signals as plain values (a
 * write calls `globalThis.__surfaceWrote`, as a page lays out again), the view as nothing; and handed out for the test,
 * its own `claim`, `release` and `current`, and the two nodes its host's refs would give it (`box`, `park`).
 */
async function sharedSurfaceModule({ render = false } = {}) {
  let text = asEnglish(readFileSync(resolve(APP, "src/deliverables/sharedSurface.tsx"), "utf8"), { tr: "" });
  const stub = (re, code) => {
    assert.match(text, re);
    text = text.replace(re, code);
  };
  // Drawn (`render`): `Show` draws its child with what it was given, and the view hands its props to `__surfaceView`.
  const show = render ? "const Show = (p) => (p.when ? (typeof p.children === \"function\" ? p.children(p.when) : p.children) : null);" : "const Show = () => null;";
  stub(/import \{[^}]*\} from "solid-js";/, `const createSignal = (v) => { let x = v; return [() => x, (n) => { x = typeof n === "function" ? n(x) : n; globalThis.__surfaceWrote?.(); return x; }]; }; const untrack = (f) => f(); const createMemo = (f) => f; const onSettled = () => {}; ${show}`);
  stub(/import type \{ JSX \} from "@solidjs\/web";/, "");
  stub(/import \{ DeliverableView[^;]*;/, `const DeliverableView = ${render ? "(p) => ((globalThis.__surfaceView = p), null)" : "() => null"}; const targetKey = (t) => JSON.stringify(t);`);
  stub(/import \{[^}]*\} from "\.\.\/shell\/spatialTransition";/, "const ORIGIN_TTL_MS = 400; const collapseGhost = () => {}; const differs = () => false; const expandFrom = () => {}; const peekOriginElement = () => null; const shrinkTarget = () => null; const takeOriginEntry = () => null;");
  // No file is carried here by a view transition or a finger (Wave N9e).
  stub(/import \{ morphing \} from "\.\.\/shell\/morph";/, "const morphing = () => false;");
  stub(/import \{ justLanded \} from "\.\.\/shell\/behind";/, "const justLanded = () => false;");
  stub(/import "\.\/sharedSurface\.css";/, "");
  // The two class names, from their own module as it is.
  stub(/import \{[^}]*\} from "\.\/sharedNames";/, readFileSync(resolve(APP, "src/deliverables/sharedNames.ts"), "utf8").replaceAll("export const", "const"));
  // Each plain re-insert counted (`surfaceMoves.ts`), as the test reads it.
  stub(/import \{ noteSurfaceReparented \} from "\.\/surfaceMoves";/, "const noteSurfaceReparented = () => void (globalThis.__surfaceReparented = (globalThis.__surfaceReparented ?? 0) + 1);");
  // The leave guard's reads (`surfaceLeaves`, waves/active #44160): no route, nothing beside.
  stub(/import \{ beforeLeave[^;]*;/, "const beforeLeave = () => () => {}; const phone = () => false;");
  stub(/import \{ besideOf[^;]*;/, "const besideOf = () => null; const sameTarget = () => false;");
  text += "\nexport { claim, release, current };\nexport const __parked = () => parkedScrolls;\nexport function __refs(b: HTMLDivElement, p: HTMLDivElement): void { box = b; park = p; }\n";
  const js = ts.transpileModule(text, { fileName: "sharedSurface.tsx", compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "h" } }).outputText;
  const dir = mkdtempSync(join(process.env.TMPDIR || "/tmp", "pill-shared-surface-"));
  const file = join(dir, "sharedSurface.mjs");
  const h = render ? "const h = (type, props, ...children) => (typeof type === \"function\" ? type({ ...(props ?? {}), children: children.length <= 1 ? children[0] : children }) : null);" : "const h = () => null;";
  writeFileSync(file, `${h}\n${js}`);
  return import(pathToFileURL(file).href);
}

// ------------------------------------------- #25660 Review 1 Minor 4: the shared surface's save state, relayed

describe("Review 1 Minor 4: SharedSurfaceHost relays saveCheck as it relays closeCheck (#25660)", () => {
  test("the host holding the surface reads its save state; a host that lets it go is cleared; the next is handed it at once", async () => {
    const mod = await sharedSurfaceModule({ render: true });
    try {
      const said = { a: [], b: [] };
      const closes = { a: [], b: [] };
      const host = (who) => () => ({ target: { kind: "deliverable", id: "del_1" }, placement: "panel", held: true, saveCheck: (c) => said[who].push(c), closeCheck: (c) => closes[who].push(c) });
      const a = mod.claim({}, host("a"));
      assert.deepEqual(said.a, [null], "nothing mounted yet: null, as its close steps");
      mod.SharedSurfaceHost();
      const view = globalThis.__surfaceView;
      assert.equal(typeof view?.saveCheck, "function", "the surface is given a saveCheck, never left without one");
      const unsaved = () => "Unsaved changes";
      view.saveCheck(unsaved);
      assert.equal(said.a.at(-1), unsaved, "relayed to the host holding it");
      const b = mod.claim({}, host("b"));
      assert.equal(said.b.at(-1), unsaved, "the next host is handed it at once");
      mod.release(b);
      assert.equal(said.b.at(-1), null, "taken back from the host that let it go");
      assert.equal(said.a.at(-1), unsaved, "handed back to the host still holding it");
      // As its close steps are: both relayed the same way.
      assert.deepEqual([closes.a.length, closes.b.length], [2, 2]);
      view.saveCheck(null);
      assert.equal(said.a.at(-1), null, "the surface gone: cleared");
      mod.release({ ...a, props: () => ({ ...host("a")(), held: false }) });
    } finally {
      delete globalThis.__surfaceView;
    }
  });

  // #46950 Review 1 m1: the file's phase (`onPhase`), which DeliverablePage says on the root (`data-u-dlv-edge`).
  test("onPhase: said again at once to the next host of the same file, to none while parked, forgotten once closed", async () => {
    const mod = await sharedSurfaceModule({ render: true });
    try {
      const said = {};
      const host = (who, id = "del_1", placement = "panel") => {
        said[who] = [];
        const h = { held: true };
        h.props = () => ({ target: { kind: "deliverable", id }, placement, held: h.held, onPhase: (ph) => said[who].push(ph) });
        return h;
      };
      const pa = host("panel");
      const a = mod.claim({}, pa.props);
      assert.deepEqual(said.panel, ["opening"], "nothing read yet: opening");
      mod.SharedSurfaceHost();
      const view = globalThis.__surfaceView;
      view.onPhase("ready");
      assert.deepEqual(said.panel, ["opening", "ready"], "relayed to the host holding it");
      // Side Panel -> Expanded: the same file is already drawn, so its page is told `ready` in the hand itself.
      const b = mod.claim({}, host("expanded", "del_1", "fullpage").props);
      assert.deepEqual(said.expanded, ["ready"], "the next host of the same file: ready, synchronously, never opening first");
      const c = mod.claim({}, host("other", "del_2", "fullpage").props);
      assert.deepEqual(said.other, ["opening"], "another file starts opening");
      mod.release(c);
      assert.deepEqual(said.expanded, ["ready", "ready"], "handed back: still ready");
      mod.release(b);
      mod.release(a);
      // Parked (no host holds it, HANDOFF_MS): what it says is kept, told to none.
      view.onPhase("failed");
      assert.deepEqual([said.panel.at(-1), said.expanded.at(-1)], ["ready", "ready"], "no host told while parked");
      const pa2 = host("again");
      const a2 = mod.claim({}, pa2.props);
      assert.deepEqual(said.again, ["failed"], "taken up from the park: what it last said");
      // Closed by its host (`held: false`): let go at once, its phase with it.
      pa2.held = false;
      mod.release(a2);
      const pd = host("after");
      const d = mod.claim({}, pd.props);
      assert.deepEqual(said.after, ["opening"], "closed: nothing kept, the same file opens afresh");
      pd.held = false;
      mod.release(d);
    } finally {
      delete globalThis.__surfaceView;
    }
  });

  test("in the source: hand and release carry saveCheck beside closeCheck, and the view's own is relayed", () => {
    const src = asEnglish(readFileSync(resolve(APP, "src/deliverables/sharedSurface.tsx"), "utf8"), { tr: "" });
    assert.match(src, /untrack\(\(\) => c\.props\(\)\.closeCheck\?\.\(check\)\);\s*untrack\(\(\) => c\.props\(\)\.saveCheck\?\.\(save\)\);/);
    assert.match(src, /untrack\(\(\) => c\.props\(\)\.closeCheck\?\.\(null\)\);\s*untrack\(\(\) => c\.props\(\)\.saveCheck\?\.\(null\)\);/);
    assert.match(src, /saveCheck=\{\(c\) => \{\s*save = c;\s*untrack\(\(\) => current\(\) && p\(\)\.saveCheck\?\.\(c\)\);\s*\}\}/);
  });
});

/**
 * A stand-in page: the park, an Expanded slot and a Panel slot; the surface's node with one scroller in it (a sheet's
 * grid, 714px of rows). The grid's height is what its host and placement give it: Expanded 563 (bottom 151), the
 * Panel 583 (bottom 131), and, the case of #29444, the Panel's placement laid out while the node is still parked: 623
 * (Expanded's bar gone, the tools not yet in two rows), bottom 91. A scroll past the bottom is clamped, as a browser's.
 */
function stage() {
  const grid = { isConnected: true, scrollHeight: 714, scrollLeft: 0, top: 0, clientHeight: 563 };
  Object.defineProperty(grid, "scrollTop", { get: () => grid.top, set: (v) => void (grid.top = Math.max(0, Math.min(v, grid.scrollHeight - grid.clientHeight))) });
  const st = { grid, placement: () => null, frames: [] };
  const heights = { expanded: { fullpage: 563 }, panel: { panel: 583 }, park: { fullpage: 563, panel: 623 } };
  st.layout = () => {
    grid.clientHeight = heights[st.box.parentElement.name]?.[st.placement()] ?? grid.clientHeight;
    grid.scrollTop = grid.top;
  };
  const node = (name) => ({ name, isConnected: true, style: {}, appendChild: (c) => ((c.parentElement = st[name]), st.layout()) });
  st.park = node("park");
  st.expanded = node("expanded");
  st.panel = node("panel");
  st.box = { isConnected: true, parentElement: st.park, firstElementChild: null, querySelectorAll: () => [grid] };
  st.flush = () => st.frames.splice(0).forEach((f) => f?.());
  return st;
}

describe("P2-5: a workbook's scroll survives Expanded → Panel → Expanded (#29444)", () => {
  /** One host's props, as `SharedSurface` gives them. */
  const host = (placement) => () => ({ target: { kind: "deliverable", id: "del_1" }, placement, held: true });

  test("the offsets are read before the next placement is laid out, and a clamp is undone where there is room again", async () => {
    const st = stage();
    globalThis.requestAnimationFrame = (f) => st.frames.push(f) - 1;
    globalThis.cancelAnimationFrame = (id) => void (st.frames[id] = null);
    globalThis.__surfaceWrote = () => st.layout();
    try {
      const mod = await sharedSurfaceModule();
      mod.__refs(st.box, st.park);
      st.placement = () => mod.current()?.props().placement ?? null;
      /** From one host to the next, as a screen change does it: the old one lets go (parked), the new one takes it. */
      const to = (from, slot, placement) => {
        if (from) mod.release(from);
        const c = mod.claim(st[slot], host(placement));
        assert.equal(st.box.parentElement, st[slot]);
        st.flush();
        return c;
      };

      let ex = to(null, "expanded", "fullpage");
      st.grid.scrollTop = 151;
      assert.equal(st.grid.scrollTop, 151, "Expanded's bottom");
      // Expanded → Panel: the Panel's placement is laid out while parked (bottom 91); its own slot's bottom is 131.
      let pa = to(ex, "panel", "panel");
      assert.equal(st.grid.scrollTop, 131, "the Panel's bottom, never the 91 the parked layout clamped to");
      // Panel → Expanded, not scrolled in the Panel: back to 151, not the Panel's 131.
      ex = to(pa, "expanded", "fullpage");
      assert.equal(st.grid.scrollTop, 151, "Expanded → Panel → Expanded: 151 → 131 → 151");

      // Short of the bottom: the parked layout's clamp never reaches the Panel (100, not 91).
      st.grid.scrollTop = 100;
      pa = to(ex, "panel", "panel");
      assert.equal(st.grid.scrollTop, 100);

      // Scrolled in the Panel: where the person scrolled wins over what Expanded had.
      ex = to(pa, "expanded", "fullpage");
      st.grid.scrollTop = 151;
      pa = to(ex, "panel", "panel");
      assert.equal(st.grid.scrollTop, 131);
      st.grid.scrollTop = 60;
      to(pa, "expanded", "fullpage");
      assert.equal(st.grid.scrollTop, 60, "Expanded (151) → Panel, scrolled to 60 → Expanded keeps 60");
    } finally {
      delete globalThis.__surfaceWrote;
      delete globalThis.requestAnimationFrame;
      delete globalThis.cancelAnimationFrame;
    }
  });

  test("Review 1 Minor 4: the parked offsets are let go with the file (closed, let go after the wait, mounted again)", async () => {
    const st = stage();
    globalThis.requestAnimationFrame = (f) => st.frames.push(f) - 1;
    globalThis.cancelAnimationFrame = (id) => void (st.frames[id] = null);
    globalThis.__surfaceWrote = () => st.layout();
    try {
      const mod = await sharedSurfaceModule();
      mod.__refs(st.box, st.park);
      st.placement = () => mod.current()?.props().placement ?? null;
      const open = () => {
        const c = mod.claim(st.expanded, host("fullpage"));
        st.flush();
        st.grid.scrollTop = 151;
        return c;
      };
      // Its host closed it (its props say held: false as it lets go): nothing parked is kept.
      let c = open();
      c.props = () => ({ ...host("fullpage")(), held: false });
      mod.release(c);
      assert.equal(mod.__parked(), null, "closed: nothing kept");
      // Parked for the next host, then let go once the wait ends with none.
      c = open();
      mod.release(c);
      assert.ok(mod.__parked()?.length, "parked: its offsets kept for the next host");
      await new Promise((r) => setTimeout(r, 450));
      assert.equal(mod.__parked(), null, "let go after the wait: nothing kept");
      // Parked, then mounted again in place.
      c = open();
      mod.release(c);
      assert.ok(mod.__parked()?.length);
      mod.remountSurface();
      assert.equal(mod.__parked(), null, "mounted again: nothing kept");
    } finally {
      delete globalThis.__surfaceWrote;
      delete globalThis.requestAnimationFrame;
      delete globalThis.cancelAnimationFrame;
    }
  });

  test("Review 1 P1 (HTML pages follow-up): every plain re-insert is counted, before the node moves; a moveBefore never is", async () => {
    const st = stage();
    globalThis.requestAnimationFrame = (f) => st.frames.push(f) - 1;
    globalThis.cancelAnimationFrame = (id) => void (st.frames[id] = null);
    globalThis.__surfaceReparented = 0;
    // Counted before the node is in its new slot: the screen catches up before a reloaded frame says anything.
    let seenAt = null;
    globalThis.__surfaceWrote = () => st.layout();
    try {
      const mod = await sharedSurfaceModule();
      mod.__refs(st.box, st.park);
      st.placement = () => mod.current()?.props().placement ?? null;
      const count = () => globalThis.__surfaceReparented;
      const real = st.expanded.appendChild;
      st.expanded.appendChild = (c) => ((seenAt = count()), real(c));
      // No moveBefore (WebKit): Park → Expanded, Expanded → Park → Panel, each one counted.
      const ex = mod.claim(st.expanded, host("fullpage"));
      assert.equal(st.box.parentElement, st.expanded);
      assert.equal(count(), 1, "the first plain move counted");
      assert.equal(seenAt, 1, "counted before the node moved");
      mod.release(ex);
      assert.equal(st.box.parentElement, st.park);
      assert.equal(count(), 2, "parked: counted");
      const pa = mod.claim(st.panel, host("panel"));
      assert.equal(st.box.parentElement, st.panel);
      assert.equal(count(), 3, "into the Panel: counted");
      // moveBefore (Chromium): the node moves with its frames as they are, and nothing is counted.
      let moved = 0;
      for (const slot of [st.park, st.expanded, st.panel])
        slot.moveBefore = function (c) {
          moved++;
          c.parentElement = this;
          st.layout();
        };
      mod.release(pa);
      mod.claim(st.expanded, host("fullpage"));
      assert.equal(st.box.parentElement, st.expanded);
      assert.ok(moved >= 2, `moved by moveBefore (${moved})`);
      assert.equal(count(), 3, "a moveBefore is never counted");
      // A moveBefore that throws falls back to a plain move, counted.
      st.panel.moveBefore = () => {
        throw new Error("HierarchyRequestError");
      };
      mod.claim(st.panel, host("panel"));
      assert.equal(st.box.parentElement, st.panel);
      assert.equal(count(), 4, "the fallback counted");
      st.flush();
    } finally {
      delete globalThis.__surfaceWrote;
      delete globalThis.__surfaceReparented;
      delete globalThis.requestAnimationFrame;
      delete globalThis.cancelAnimationFrame;
    }
  });

  test("hand reads the offsets before it sets the host; toPark reads them before it parks; a newer move's frame replaces an older one's", () => {
    const src = asEnglish(readFileSync(resolve(APP, "src/deliverables/sharedSurface.tsx"), "utf8"), { tr: "" });
    const hand = src.slice(src.indexOf("function hand(c: Claim)"), src.indexOf("function claim("));
    const kept = hand.indexOf("const kept = box && box.parentElement === park && parkedScrolls ? parkedScrolls : box ? scrolls(box) : [];");
    assert.ok(kept > 0 && kept < hand.indexOf("setCurrent(") && hand.indexOf("setCurrent(") < hand.indexOf("moveInto(c.slot, kept);"), "offsets, then the host, then the move");
    const park = src.slice(src.indexOf("function toPark()"), src.indexOf("function freeze("));
    assert.ok(park.indexOf("parkedScrolls = box ? scrolls(box) : null;") >= 0 && park.indexOf("parkedScrolls = box ? scrolls(box) : null;") < park.indexOf("moveInto(park, parkedScrolls ?? undefined);"));
    assert.match(src, /if \(restoring !== undefined && typeof cancelAnimationFrame === "function"\) cancelAnimationFrame\(restoring\);/);
    assert.match(src, /const clamped = new WeakMap<HTMLElement, \{ top: number; left: number; clampedTop: number; clampedLeft: number \}>\(\);/);
  });
});
