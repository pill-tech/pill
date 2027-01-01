// A workbook IronCalc would trap on (or refuse) for what its stylesheet leaves out, made readable in a copy only
// IronCalc is given (`ironcalcCompat.ts`): with the real `@ironcalc/wasm-xlsx`, in Node. First what the package itself
// does with each, so an upgrade that reads them says so here; then the copy, calculated and edited; the zip around it
// (only the styles part differs); the bytes handed back untouched; and the worker, which reads a workbook once.

import { after, describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { crc32, deflateRawSync, inflateRawSync } from "node:zlib";
import { loadMany } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const OFFICE = resolve(here, "../src/deliverables/office");
const [X, B, C] = await loadMany(["deliverables/office/ironcalcCompat", "deliverables/office/ironcalcBridge", "deliverables/office/ironcalcClient"]);
const ensure = X.ensureIronCalcCompatibleXlsx;

const office = await import(pathToFileURL(join(OFFICE, "wasm/pill_office_wasm.js")).href);
office.initSync({ module: readFileSync(join(OFFICE, "wasm/pill_office_wasm_bg.wasm")) });
// The very module the worker imports, so what it starts is started already.
const icUrl = import.meta.resolve("@ironcalc/wasm-xlsx");
const ironcalc = await import(icUrl);
const icWasm = new WebAssembly.Module(readFileSync(new URL("./wasm_bg.wasm", icUrl)));
ironcalc.initSync({ module: icWasm });
const openWith = (ic) => (bytes) => ic.Model.fromXlsx(bytes, "Workbook", "en", "UTC", "en");

/** What an IronCalc of its own does with `bytes` (a trap spoils the instance): "ok", "trap" or "error". */
let instances = 0;
async function raw(bytes) {
  const ic = await import(`${icUrl}?own=${++instances}`);
  ic.initSync({ module: icWasm });
  try {
    const m = openWith(ic)(bytes);
    m.evaluate();
    m.getFormattedCellValue(0, 1, 2);
    return "ok";
  } catch (e) {
    return e instanceof WebAssembly.RuntimeError ? "trap" : "error";
  }
}

// ------------------------------------------------------------------------------------------------- workbooks

/** A zip of `[name, text]`s; `deflate`, `streamed` (sizes after each entry), `comment`. */
function zip(files, { deflate = false, streamed = false, comment = "" } = {}) {
  const locals = [];
  const centrals = [];
  let at = 0;
  for (const [name, text] of files) {
    const data = Buffer.from(text);
    const packed = deflate ? deflateRawSync(data) : data;
    const nameBytes = Buffer.from(name);
    const sums = Buffer.alloc(12);
    sums.writeUInt32LE(crc32(data) >>> 0, 0);
    sums.writeUInt32LE(packed.length, 4);
    sums.writeUInt32LE(data.length, 8);
    const head = Buffer.alloc(10);
    head.writeUInt16LE(20, 0);
    head.writeUInt16LE(streamed ? 8 : 0, 2);
    head.writeUInt16LE(deflate ? 8 : 0, 4);
    head.writeUInt16LE(0x21, 8);
    const names = Buffer.alloc(4);
    names.writeUInt16LE(nameBytes.length, 0);
    const local = Buffer.concat([Buffer.from("PK\x03\x04"), head, streamed ? Buffer.alloc(12) : sums, names, nameBytes, packed, ...(streamed ? [Buffer.from("PK\x07\x08"), sums] : [])]);
    const place = Buffer.alloc(14);
    place.writeUInt32LE(at, 10);
    centrals.push(Buffer.from("PK\x01\x02\x14\x00"), head, sums, names, place, nameBytes);
    locals.push(local);
    at += local.length;
  }
  const dir = Buffer.concat(centrals);
  const end = Buffer.alloc(22);
  end.write("PK\x05\x06", 0, "latin1");
  end.writeUInt16LE(files.length, 8);
  end.writeUInt16LE(files.length, 10);
  end.writeUInt32LE(dir.length, 12);
  end.writeUInt32LE(at, 16);
  end.writeUInt16LE(comment.length, 20);
  return new Uint8Array(Buffer.concat([...locals, dir, end, Buffer.from(comment)]));
}

/** A zip's entries by its directory: each one's name, place, packed bytes and text. */
function unzip(bytes) {
  const b = Buffer.from(bytes);
  const end = b.lastIndexOf("PK\x05\x06", undefined, "latin1");
  const out = [];
  let p = b.readUInt32LE(end + 16);
  for (let i = 0; i < b.readUInt16LE(end + 10); i++) {
    assert.equal(b.readUInt32LE(p), 0x02014b50);
    const n = b.readUInt16LE(p + 28);
    const name = b.toString("utf8", p + 46, p + 46 + n);
    const at = b.readUInt32LE(p + 42);
    assert.equal(b.readUInt32LE(at), 0x04034b50);
    const from = at + 30 + b.readUInt16LE(at + 26) + b.readUInt16LE(at + 28);
    const packed = b.subarray(from, from + b.readUInt32LE(p + 20));
    const data = b.readUInt16LE(p + 10) === 8 ? inflateRawSync(packed) : packed;
    assert.equal(data.length, b.readUInt32LE(p + 24), name);
    assert.equal(crc32(data) >>> 0, b.readUInt32LE(p + 16), name);
    out.push({ name, at, packed, text: data.toString("utf8") });
    p += 46 + n + b.readUInt16LE(p + 30) + b.readUInt16LE(p + 32);
  }
  assert.equal(p, end);
  return out;
}
const styled = (bytes) => unzip(bytes).filter((e) => e.name === "xl/styles.xml").map((e) => e.text);

const MAIN = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG = "http://schemas.openxmlformats.org/package/2006";
const PARTS = {
  fonts: '<fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts>',
  fills: '<fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills>',
  borders: '<borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders>',
  cellStyleXfs: '<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>',
  cellXfs: '<cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs>',
  cellStyles: '<cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles>',
  dxfs: '<dxfs count="0"/>',
};
const DECL = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>';
/** A whole stylesheet but for what `change` says of a part (its text, "" for none). */
const sheetOf = (change = {}) => `${DECL}<styleSheet xmlns="${MAIN}">${Object.values({ ...PARTS, ...change }).join("")}</styleSheet>`;
const NO_CELL_STYLES = sheetOf({ cellStyles: "" });

/** The workbook `deliverables-seed.mjs` writes (stored, no docProps), with a formula: A1 `a1`, B1 `=A1*3`. `styles` null: none. */
function book(styles, { path = "xl/styles.xml", target = "styles.xml", also = [], a1 = 2, ...how } = {}) {
  return zip(
    [
      ["[Content_Types].xml", `${DECL}<Types xmlns="${PKG}/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>`],
      ["_rels/.rels", `${DECL}<Relationships xmlns="${PKG}/relationships"><Relationship Id="rId1" Type="${REL}/officeDocument" Target="xl/workbook.xml"/></Relationships>`],
      ["xl/workbook.xml", `${DECL}<workbook xmlns="${MAIN}" xmlns:r="${REL}"><sheets><sheet name="Summary" sheetId="1" r:id="rId1"/></sheets></workbook>`],
      ["xl/_rels/workbook.xml.rels", `${DECL}<Relationships xmlns="${PKG}/relationships"><Relationship Id="rId1" Type="${REL}/worksheet" Target="worksheets/sheet1.xml"/>${target ? `<Relationship Id="rId2" Type="${REL}/styles" Target="${target}"/>` : ""}</Relationships>`],
      ...(styles === null ? [] : [[path, styles]]),
      ...also,
      ["xl/worksheets/sheet1.xml", `${DECL}<worksheet xmlns="${MAIN}"><sheetData><row r="1"><c r="A1"><v>${a1}</v></c><c r="B1"><f>A1*3</f></c></row></sheetData></worksheet>`],
    ],
    how,
  );
}
const SCAN = [{ name: "Summary", range: "A1:B1", formulas: 1 }];
const num = (value) => ({ type: "number", value });
const typed = (cell, value, sheet = "Summary") => ({ sheet, cell, input: String(value) });
const first = (bytes, key = "k1") => ({ key, prevKey: null, bytes, sheets: SCAN, edits: null });

/** `bytes` made readable are read by IronCalc, calculate, and take an edit; the bytes given are as they were. */
async function reads(bytes, label) {
  const was = bytes.slice();
  const out = await ensure(bytes);
  assert.deepEqual(bytes, was, `${label}: the workbook itself changed`);
  const core = new B.CalcCore(openWith(ironcalc));
  assert.deepEqual(core.recalc(first(out)).entries, [{ sheet: "Summary", cell: "B1", value: num(6) }], label);
  core.commit(true, "k1");
  const edited = core.recalc({ key: "k2", prevKey: "k1", bytes: out, sheets: SCAN, edits: [typed("A1", 5)] });
  assert.equal(edited.mode, "incremental", label);
  assert.deepEqual(edited.entries, [{ sheet: "Summary", cell: "B1", value: num(15) }], label);
  core.dispose();
  return out;
}

// ------------------------------------------------------------------------------------------------- what traps

/** Stylesheets IronCalc 0.9.1 can't read, and what it does with each. */
const UNREAD = {
  "no cellStyles": [NO_CELL_STYLES, "trap"],
  "cellStyles in a comment only": [sheetOf({ cellStyles: `<!-- ${PARTS.cellStyles} -->` }), "trap"],
  "no cellStyleXfs": [sheetOf({ cellStyleXfs: "" }), "trap"],
  "neither cellStyleXfs nor cellStyles": [sheetOf({ cellStyleXfs: "", cellStyles: "" }), "trap"],
  "no cellXfs": [sheetOf({ cellXfs: "" }), "trap"],
  "empty cellXfs": [sheetOf({ cellXfs: '<cellXfs count="0"/>' }), "error"],
  "no fonts": [sheetOf({ fonts: "" }), "trap"],
  "empty fonts": [sheetOf({ fonts: '<fonts count="0"/>' }), "trap"],
  "no fills": [sheetOf({ fills: "" }), "trap"],
  "empty fills": [sheetOf({ fills: '<fills count="0"><!-- none --></fills>' }), "trap"],
  "no borders": [sheetOf({ borders: "" }), "trap"],
  "empty borders": [sheetOf({ borders: '<borders count="0"></borders>' }), "trap"],
  "nothing at all": [`${DECL}<styleSheet xmlns="${MAIN}"></styleSheet>`, "trap"],
  "nothing at all, closed in its own tag": [`${DECL}<styleSheet xmlns="${MAIN}"/>`, "trap"],
  "a prefixed one with no cellStyles": [NO_CELL_STYLES.replace(/<(\/?)(?=[a-z])/gi, "<$1x:").replace("xmlns=", "xmlns:x="), "trap"],
};

describe("a stylesheet that leaves out what IronCalc takes for granted", () => {
  for (const [label, [styles, does]] of Object.entries(UNREAD))
    test(`${label}: IronCalc alone ${does === "trap" ? "traps" : "refuses it"}, the copy calculates`, async () => {
      for (const deflate of [false, true]) {
        const bytes = book(styles, { deflate });
        assert.equal(await raw(bytes), does);
        await reads(bytes, `${label}, ${deflate ? "deflated" : "stored"}`);
      }
    });

  test("what is put in stands where the schema has it, under the root's prefix", () => {
    const names = (xml) => [...xml.matchAll(/<((?:x:)?(?:fonts|fills|borders|cellStyleXfs|cellXfs|cellStyles|dxfs))[\s/>]/g)].map((m) => m[1]);
    const order = Object.keys(PARTS);
    assert.deepEqual(names(X.completeStyles(NO_CELL_STYLES)), order);
    assert.deepEqual(names(X.completeStyles(sheetOf({ fonts: "", fills: "<fills/>", cellXfs: "" }))), order);
    assert.deepEqual(names(X.completeStyles(`<styleSheet>${PARTS.dxfs}</styleSheet>`)), order);
    assert.deepEqual(names(X.completeStyles(UNREAD["a prefixed one with no cellStyles"][0])), order.map((n) => `x:${n}`));
    assert.match(X.completeStyles('<x:styleSheet xmlns:x="a>b"/>'), /^<x:styleSheet xmlns:x="a>b"><x:fonts .*<\/x:cellStyles><\/x:styleSheet>$/);
    // All the rest is as it was.
    assert.equal(X.completeStyles(NO_CELL_STYLES).replace(PARTS.cellStyles, ""), NO_CELL_STYLES);
  });

  test("no stylesheet, or a broken one: nothing is made of it", () => {
    for (const xml of ["", "text", "<worksheet/>", "<styleSheet>", "<styleSheet><fonts", '<styleSheet a="', "<styleSheet><!-- ", "</styleSheet>", "<!DOCTYPE a><styleSheet/>"]) assert.equal(X.completeStyles(xml), null, xml);
  });
});

describe("a styles part that is not where IronCalc opens it", () => {
  for (const [label, args] of Object.entries({
    "none, nor a relationship to one": [null, { target: null }],
    "none, but a relationship to one": [null, {}],
    "named in another case": [sheetOf(), { path: "xl/Styles.xml", target: "Styles.xml" }],
    "named in another case than its relationship, no cellStyles": [NO_CELL_STYLES, { path: "xl/Styles.xml" }],
    "elsewhere, by its relationship": [NO_CELL_STYLES, { path: "xl/theme/look.xml", target: "theme/look.xml" }],
    "elsewhere, from the package's root": [sheetOf(), { path: "styles/look.xml", target: "/styles/look.xml" }],
    "elsewhere, up a folder": [sheetOf(), { path: "styles/look.xml", target: "../styles/look.xml" }],
  }))
    test(label, async () => {
      const bytes = book(...args);
      assert.equal(await raw(bytes), "error");
      assert.equal(styled(await reads(bytes, label)).length, 1);
    });

  test("the part the relationship names is the one read, not another that has the name", async () => {
    const mine = sheetOf({ cellStyles: "", dxfs: "<!-- mine -->" });
    const out = await reads(book(mine, { path: "xl/look.xml", target: "look.xml", also: [["xl/styles.xml", sheetOf()]] }), "two");
    assert.deepEqual(styled(out).map((s) => s.includes("<!-- mine -->")), [true]);
  });
});

// ------------------------------------------------------------------------------------------------- the zip

describe("the copy", () => {
  for (const how of [{}, { deflate: true }, { deflate: true, streamed: true }, { comment: "a comment" }])
    test(`only the styles part differs (${JSON.stringify(how)})`, async () => {
      const bytes = book(NO_CELL_STYLES, how);
      const out = await reads(bytes, "copy");
      const others = (b) => unzip(b).filter((e) => e.name !== "xl/styles.xml").map(({ at, ...e }) => e);
      assert.deepEqual(others(out), others(bytes));
      assert.deepEqual(styled(out), [X.completeStyles(NO_CELL_STYLES)]);
      // Pill's own engine, which refuses a zip holding an entry its directory leaves out, finds it whole.
      assert.equal(office.inspect_document(out).kind, office.inspect_document(bytes).kind);
    });

  test("a workbook IronCalc reads already is handed on itself", async () => {
    for (const bytes of [office.create_blank("xlsx"), book(sheetOf()), book(sheetOf(), { deflate: true, streamed: true }), book(sheetOf({ cellStyles: '<cellStyles count="0"/>', cellStyleXfs: "<cellStyleXfs/>" }))]) {
      assert.equal(await raw(bytes), "ok");
      assert.equal(await ensure(bytes), bytes);
    }
  });

  test("bytes that are no zip, or one that can't be followed, are handed back as they came", async () => {
    const good = book(NO_CELL_STYLES);
    const end = good.length - 22;
    const broken = (change) => {
      const b = good.slice();
      change(new DataView(b.buffer), b);
      return b;
    };
    const dir = new DataView(good.buffer).getUint32(end + 16, true);
    for (const [label, bytes] of Object.entries({
      empty: new Uint8Array(0),
      text: new TextEncoder().encode("not a workbook, whatever its name says"),
      "cut short": good.slice(0, -30),
      "its first half gone": good.slice(good.length >> 1),
      ZIP64: broken((v) => v.setUint32(end + 16, 0xffffffff, true)),
      "a count past its entries": broken((v) => v.setUint16(end + 10, 40, true)),
      "a directory that is none": broken((v) => v.setUint32(dir, 0, true)),
      "every entry placed outside": broken((v) => {
        for (let p = dir; p < end; p += 46 + v.getUint16(p + 28, true)) v.setUint32(p + 42, 0xfffffff0, true);
      }),
      "two entries at one place": broken((v) => v.setUint32(dir + 46 + v.getUint16(dir + 28, true) + 42, 0, true)),
      "a stylesheet that is none": book("<html/>"),
      "a stylesheet in no UTF-8": book(Buffer.from([0x3c, 0xff, 0xfe, 0x3e])),
      "another kind of document": zip([["word/document.xml", "<document/>"]]),
    }))
      assert.equal(await ensure(bytes), bytes, label);
    // Bytes that start partway into a larger buffer, as a message's may.
    const shared = new Uint8Array(good.length + 7);
    shared.set(good, 7);
    await reads(shared.subarray(7), "a view");
  });
});

test("results the file caches that IronCalc can't calculate stay, with the bytes before the edit read too", async () => {
  const S1 = { name: "Sheet1" };
  const apply = (b, ops) => office.apply_operations(b, JSON.stringify(ops));
  const made = apply(office.create_blank("xlsx"), [
    { op: "xlsx_set_cell_value", sheet: S1, cell: "A1", value: num(2) },
    { op: "xlsx_set_cell_formula", sheet: S1, cell: "B1", formula: "A1*3" },
    { op: "xlsx_set_cell_formula", sheet: S1, cell: "C1", formula: "_xlfn.FOOBAR(A1)", cached_value: num(7) },
  ]);
  const prevBytes = zip(unzip(made).map((e) => [e.name, e.name === "xl/styles.xml" ? e.text.replace(/<cellStyles.*<\/cellStyles>/, "") : e.text]), { deflate: true });
  assert.equal(await raw(prevBytes), "trap");
  const ops = [{ op: "xlsx_set_cell_value", sheet: S1, cell: "A1", value: num(5) }];
  const bytes = apply(prevBytes, ops);
  const scans = (b) => B.sheetScans(office.inspect_document(b));
  const reader = X.compatibleReader(openWith(ironcalc));
  const core = new B.CalcCore(reader.load);
  const r = await reader.run(() => core.recalc({ key: "k2", prevKey: "k1", bytes, prevBytes, prevSheets: scans(prevBytes), sheets: scans(bytes), edits: B.editsOf(ops) }));
  assert.equal(r.mode, "incremental");
  assert.deepEqual(r.entries, [{ sheet: "Sheet1", cell: "B1", value: num(15) }]);
  core.dispose();
});

// ------------------------------------------------------------------------------------------------- the worker

describe("the worker", () => {
  const { fromXlsx } = ironcalc.Model;
  const { DecompressionStream } = globalThis;
  const zone = process.env.TZ;
  after(() => {
    ironcalc.Model.fromXlsx = fromXlsx;
    globalThis.DecompressionStream = DecompressionStream;
    delete globalThis.__calcScope;
    if (zone === undefined) delete process.env.TZ;
    else process.env.TZ = zone;
  });

  /** The worker itself, its page the test: a client on it, the time zones it read workbooks in, and whether it closed. */
  async function worker(read = fromXlsx) {
    const zones = [];
    ironcalc.Model.fromXlsx = (...args) => {
      zones.push(args[3]);
      return read.apply(ironcalc.Model, args);
    };
    const page = { onmessage: null, onerror: null, terminate() {}, postMessage: (data) => queueMicrotask(() => scope.onmessage({ data })) };
    const scope = { onmessage: null, closed: false, close: () => void (scope.closed = true), postMessage: (data) => queueMicrotask(() => page.onmessage?.({ data })) };
    globalThis.__calcScope = scope;
    await loadMany(["deliverables/office/ironcalc.worker"], { "@ironcalc/wasm-xlsx/wasm_bg.wasm?url": 'const wasmUrl = "wasm_bg.wasm";' }, "const self = globalThis.__calcScope;");
    return { client: new C.IronCalcClient(() => page), zones, scope };
  }

  test("calculates a workbook with no cellStyles, edit after edit, and looks in the file only when it reads it", async () => {
    let unpacked = 0;
    globalThis.DecompressionStream = class extends DecompressionStream {
      constructor(form) {
        super(form);
        unpacked++;
      }
    };
    const { client, zones, scope } = await worker();
    const bytes = book(NO_CELL_STYLES, { deflate: true });
    assert.deepEqual((await client.recalc(first(bytes))).entries, [{ sheet: "Summary", cell: "B1", value: num(6) }]);
    assert.equal(zones.length, 1);
    assert.ok(unpacked > 0);
    unpacked = 0;
    for (const [i, value] of [5, 7, 9].entries()) {
      client.commit(true, `k${i + 1}`);
      const r = await client.recalc({ key: `k${i + 2}`, prevKey: `k${i + 1}`, bytes, sheets: SCAN, edits: [typed("A1", value)] });
      assert.equal(r.mode, "incremental");
      assert.deepEqual(r.entries, [{ sheet: "Summary", cell: "B1", value: num(value * 3) }]);
    }
    assert.equal(zones.length, 1);
    assert.equal(unpacked, 0);
    // An edit the model can't take has the file read again, and read right.
    const again = await client.recalc({ key: "k5", prevKey: "k4", bytes, sheets: SCAN, edits: [typed("A1", 1, "Elsewhere")] });
    assert.equal(again.mode, "reload");
    assert.deepEqual(again.entries, [{ sheet: "Summary", cell: "B1", value: num(6) }]);
    assert.equal(zones.length, 2);
    assert.equal(scope.closed, false);
    client.dispose();
  });

  test("calculations asked for together are done in the order asked, however long each takes to be made ready", async () => {
    const { client } = await worker();
    const done = [];
    const ask = (key, bytes) => client.recalc(first(bytes, key)).then((r) => (done.push(key), r));
    // The first has parts to inflate, the second none; what is committed after is keyed to the second's model.
    const [, second] = await Promise.all([ask("k1", book(NO_CELL_STYLES, { deflate: true })), ask("k2", book(NO_CELL_STYLES, { a1: 10 }))]);
    assert.deepEqual(done, ["k1", "k2"]);
    assert.deepEqual(second.entries, [{ sheet: "Summary", cell: "B1", value: num(30) }]);
    client.commit(true, "k1");
    client.commit(true, "k2");
    const r = await client.recalc({ key: "k3", prevKey: "k2", bytes: book(NO_CELL_STYLES, { a1: 10 }), sheets: SCAN, edits: [typed("C1", 1)] });
    assert.equal(r.mode, "incremental");
    assert.deepEqual(r.entries, []);
    client.dispose();
  });

  test("a trap is never tried again on the same instance", async () => {
    process.env.TZ = "Asia/Dubai";
    const { client, zones, scope } = await worker(() => {
      throw new WebAssembly.RuntimeError("unreachable");
    });
    await assert.rejects(client.recalc(first(book(sheetOf()))), /unreachable/);
    assert.deepEqual(zones, ["Asia/Dubai"]);
    assert.equal(scope.closed, true);
  });

  test("a time zone IronCalc does not know is read in UTC; in UTC already, once", async () => {
    const refuses = function (...args) {
      if (args[3] !== "UTC") throw new Error("Invalid timezone");
      return fromXlsx.apply(this, args);
    };
    process.env.TZ = "Asia/Dubai";
    const known = await worker(refuses);
    assert.equal((await known.client.recalc(first(book(NO_CELL_STYLES)))).entries.length, 1);
    assert.deepEqual(known.zones, ["Asia/Dubai", "UTC"]);
    known.client.dispose();
    process.env.TZ = "UTC";
    const utc = await worker(() => {
      throw new Error("no workbook");
    });
    await assert.rejects(utc.client.recalc(first(book(sheetOf()))), /no workbook/);
    assert.deepEqual(utc.zones, ["UTC"]);
    assert.equal(utc.scope.closed, false);
    utc.client.dispose();
  });
});
