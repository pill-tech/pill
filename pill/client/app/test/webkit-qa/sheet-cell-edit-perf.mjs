// What one cell's edit costs a frame in a spreadsheet beside its thread (itm_01MABYYDRNVQC5D73V7B4M1SZN; waves/active
// #48442, split from #42414): Chromium laid out the whole page uncached (~440 ms) for one cell's new words. The app as a
// person meets it (demo/run.mjs: a real hub, a stand-in node, the built app, the realistic seed), the seeded workbook
// ("Q4 budget.xlsx", deliverables-seed.mjs) opened beside its thread from its card, at Desktop 1440x900 (mouse) and
// iPad Pro 1376x1032 (touch), in Chromium and WebKit.
//
//   --mode bench (default)  per engine and view:
//     raw      one cell's words changed from the page and laid out at once (forced), its median and p95 over 24 changes
//     inline   a real edit: the cell double-clicked, typed into, Enter; each frame from Enter until the grid is still
//     bar      the same through the formula bar
//     open     the inline editor opened (F2 on a picked cell, in view) until the page is still: its blocks, and the
//              grid's focus and scroll calls in it, the editor's input's own focus apart
//     of each edit, as the page itself saw it: `drawnMs` from the Enter until the cell's words changed, `paintedMs` until
//     the frame holding them was handed on, and whether the editor was built again after it (`rebuilt`)
//     each frame's interval (rAF to rAF), the layout forced at its start (what the last task left to lay out) and, in
//     Chromium, its long-animation-frame entries (script, style and layout); and the grid's own focus and scroll calls
//     in it (N1b), timed: the style and layout each forces, and how many scroll.
//   --mode pairs            two builds (`--dist` against `--against`) edited by turns on one machine, a pair of the same
//     edit at a time: each figure the median of the pairs' own differences, so a machine that slows as the run goes
//     slows both. `drawMs` is the drawing alone (from the file engine's last answer), `busyDraw` its longest block.
//   --mode dom              the grid read after each of a few steps (sheet-cell-edit-dom-diff.mjs compares two builds),
//     then the reveal steps below (`--reveal 0` leaves them out).
//   --mode reveal           off-screen moves (arrows past every fold, Enter and Tab commits from the last cell in view,
//     the formula bar's Enter with its cell scrolled away, the inline editor opened (F2) on a cell scrolled away, under
//     the heads or cut off at an edge, one closed (Escape) as soon as it opened, Find's jump, on its own sheet and onto a
//     shorter one, a zoom from the sheet's end and its middle, frozen panes' edges and an editor opened in and under a
//     frozen pane (there right after the scroll too), in a frozen column scrolled down and in a frozen row scrolled
//     sideways), then the steps of `everywhere` below: where the grid scrolled and whether the active cell shows after
//     each; `--strict-reveal 1` fails the run on one that does not, or was never read. `clear` says at which of its left
//     end, middle and right end the cell shows clear of the heads and the panes (one larger than the room they leave: at
//     its start alone): strict fails on any but 111 or start. On tablet and phone the arrows past every fold and back, the
//     workbook Expanded, with no panes and with panes, on the phone at 150% zoom too, then `everywhere`. A step that
//     throws fails the run, strict or not.
//   --mode shots            screenshots for a visual sign-off (--shots <folder>), Dark and Light: on desktop and ipad the
//     inline editor opened on a cell scrolled away (beside its thread), on tablet and phone (834x1194, 390x844, by
//     touch) the workbook Expanded and its editor opened by a double tap, then on that cell scrolled away; and, but for
//     `--everywhere 0`, on each the steps of `everywhere` (`--strict-reveal 1` fails the run as it does above).
//   --mode freeze           a workbook with three frozen rows and one frozen column, borders round its figures, Expanded,
//     Dark and Light, at every View › Zoom: the heads' and the panes' own pixels with the grid scrolled under them held
//     to the same pixels at another scroll (nothing scrolled ever shows over them or through a seam), and what a point in the
//     panes' corner hits; then the inline editor opened (F2) on a cell scrolled away and on one under the panes, each to
//     show clear of them. Then, at each of `--dprs` (1,2,3) and every zoom: each gridline of the panes and the heads
//     where the body draws it and as wide; the panes' rule one line from end to end; each edge of a merged cell in the
//     panes as a plain cell's beside it; the panes
//     and what a point in their corner hits with merged headers scrolled across; no line left standing beside them; a
//     formula's references outlined on frozen cells; the panes' rule once a filter hides their last row; the same lines,
//     and the panes' own pixels, with rows alone or columns alone frozen; every side of a merged cell with a border of its
//     own, in the panes and past them, and the gridlines round one with none, before or above one with a border too, and
//     the panes' pixels with each of these scrolled under them both ways; a table's own border under a filled header, gridlines on and off. `--books` reads
//     only those workbooks. Fails the run on one that differs or is covered. With --shots, each one's picture.
//   --mode diag             Chromium and WebKit: which change costs (a cell's words, its text node's data, an attribute,
//     words in a hidden box, in a box of its own, in the thread, in the sidebar), with which rules taken away (`:has()`,
//     `:dir()`, structural pseudo-classes, counters, anchoring, animations), with which part of the page hidden, and
//     (Chromium) a trace of what each slow Layout holds.
//
//   PLAYWRIGHT_DIR=<folder with node_modules/playwright> node test/webkit-qa/sheet-cell-edit-perf.mjs \
//     --out <file.json> [--label before] [--dist <built app>] [--mode bench|pairs|diag|dom|reveal|shots|freeze] [--against <built app> (--mode pairs)] [--engines chromium,webkit,firefox]
//     [--views desktop,ipad (tablet,split,phone: --mode reveal, shots, freeze)] [--edits 8] [--book frozen|large (--mode bench: panes frozen; 2,000 rows with formulas)] [--gap 2500 (--mode bench: each edit's save lands before the next)] [--strict-reveal 1] [--steps caret,clipboard,wide,wide-merged,wide-list,zoom,hung,keys,fast,away,... (--mode reveal)] [--zooms 75,100,150 (its zoom, hung and keys steps)] [--runs 4 (its fast step's, at each pace)] [--shots <folder>] [--scheme dark (--mode reveal: or light)]
//
// Needs a built app (dist/, or --dist) and the hub and stand-in node in pill/target/release (sheet-cell-edit-perf-boat.sh).

import { spawn } from "node:child_process";
import { createRequire } from "node:module";
import { createServer } from "node:net";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { apart, pngPixels } from "../docs-paper-selection-probe.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const APP = resolve(HERE, "../..");
const J = JSON.stringify;
/**
 * What lies under a point of a sheet, in the page. By touch the fill handle answers over an unseen layer of its own above
 * the grid (`.dlv-fill-area`, sheet-po2b.css): read as the handle, so as part of the cell the handle stands in.
 */
const UNDER = `((x, y) => { const e = document.elementFromPoint(x, y); return e?.matches('.dlv-fill-area') ? e.closest('.dlv-grid-wrap').querySelector('.dlv-fill-handle') : e; })`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const arg = (name, fallback) => {
  const i = process.argv.indexOf(`--${name}`);
  return i > 0 ? process.argv[i + 1] : fallback;
};
const OUT = resolve(arg("out", join(tmpdir(), "sheet-cell-edit.json")));
const LABEL = arg("label", "run");
const DIST = arg("dist", "");
/** `--against <built app>`: the build `--mode pairs` times `--dist` against, edit by edit. */
const AGAINST = arg("against", "");
const MODE = arg("mode", "bench");
/** `--gap 2500`: how long each edit of `--mode bench` is left alone once drawn, so its save lands before the next, ms. */
const GAP = Number(arg("gap", "0"));
const ENGINES = arg("engines", "chromium,webkit").split(",").filter(Boolean);
const VIEW_IDS = arg("views", "desktop,ipad").split(",").filter(Boolean);
const EDITS = Number(arg("edits", "8"));
const ONLY = (arg("only", "") ?? "").split(",").filter(Boolean);
/** `--strict-reveal 1`: a move that leaves its active cell out of view fails the run (`--mode dom` and `reveal`). */
const STRICT_REVEAL = arg("strict-reveal", "0") === "1";
/** `--steps caret,wide`: of `--mode reveal`, those steps of `everywhere` alone. */
const STEPS = arg("steps", "").split(",").filter(Boolean);
/** `--shots <folder>`: a screenshot of each reveal step that opens an editor on a cell scrolled away, as it shows. */
const SHOTS = arg("shots", "");
/** The colours `--mode reveal` runs `everywhere` in: dark or light. */
const SCHEME = arg("scheme", "dark");
if (SHOTS) mkdirSync(resolve(SHOTS), { recursive: true });

const IPAD_UA = "Mozilla/5.0 (iPad; CPU OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1";
const IPHONE_UA = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1";
// `tablet`, `split` and `phone` (--mode reveal, shots and freeze only): the workbook Expanded, as a narrow screen opens it, never beside its thread.
const VIEWS = [
  { id: "desktop", width: 1440, height: 900, coarse: false, dsf: 2 },
  { id: "ipad", width: 1376, height: 1032, coarse: true, dsf: 2, ua: IPAD_UA },
  { id: "tablet", width: 834, height: 1194, coarse: true, dsf: 2, ua: IPAD_UA },
  // An iPad's Split View: the one width here where a cell wider than the room leaves it 400px in (`MIDS`).
  { id: "split", width: 560, height: 1032, coarse: true, dsf: 2, ua: IPAD_UA },
  { id: "phone", width: 390, height: 844, coarse: true, dsf: 3, ua: IPHONE_UA },
].filter((v) => VIEW_IDS.includes(v.id));

const GRID = ".dlp .dlv-grid";
/** The cell edited: a value cell well inside the grid (row 5, column 2), drawn on every view. */
const CELL = `${GRID} td[data-cell="5:2"]`;

// ------------------------------------------------------------------------------------------------------------ the demo

function freePort() {
  return new Promise((res, rej) => {
    const s = createServer();
    s.on("error", rej);
    s.listen(0, "127.0.0.1", () => {
      const { port } = s.address();
      s.close(() => res(port));
    });
  });
}

/**
 * Each demo's hub folder and process (two in `--mode pairs`), taken down however the run ends: done, failed, or stopped
 * by a signal. A demo runs in a process group of its own (spawned detached) with the hub and the stand-in node it starts, and the whole
 * group goes: demo/run.mjs only signals its children as it exits, never waits for them.
 */
const lives = [];
/** Signals the demo's whole group; whether any of it was still there. */
const signalGroup = (demo, sig) => {
  try {
    process.kill(-demo.pid, sig);
    return true;
  } catch {
    return false;
  }
};
const stopDemo = () => Promise.all(lives.splice(0).map(stopOne));
async function stopOne({ demo, dir }) {
  if (demo?.pid) {
    if (demo.exitCode === null && demo.signalCode === null) {
      const gone = new Promise((r) => demo.once("exit", r));
      signalGroup(demo, "SIGTERM");
      const late = setTimeout(() => signalGroup(demo, "SIGKILL"), 5000);
      await gone;
      clearTimeout(late);
    }
    // The hub and the node it started, once the demo is gone: a moment to stop as asked, then killed.
    for (let i = 0; i < 50 && signalGroup(demo, 0); i++) await sleep(100);
    signalGroup(demo, "SIGKILL");
  }
  if (dir) rmSync(dir, { recursive: true, force: true, maxRetries: 3 });
}
for (const sig of ["SIGINT", "SIGTERM", "SIGHUP"]) process.once(sig, () => void stopDemo().finally(() => process.exit(130)));
// Whatever ends the process, an uncaught exception too: only synchronous work runs here, the demo's whole group (the
// hub and the node with it) killed before its folder goes.
process.on("exit", () => {
  for (const { demo, dir } of lives) {
    if (demo?.pid) signalGroup(demo, "SIGKILL");
    if (dir) rmSync(dir, { recursive: true, force: true, maxRetries: 3 });
  }
});

/**
 * A budget as a person styles one, by the app's own engine: a title, a line under it and a filled header frozen with the
 * first column (B4; the line a merge that runs past it, A2:F2), thin black borders round every figure under them, wider and taller than any view.
 */
async function borderedBook() {
  const office = join(APP, "src/deliverables/office/wasm");
  const glue = await import(pathToFileURL(join(office, "pill_office_wasm.js")).href);
  glue.initSync({ module: readFileSync(join(office, "pill_office_wasm_bg.wasm")) });
  const sheet = { name: "Regions" };
  const ops = [{ op: "xlsx_rename_sheet", sheet: { index: 0 }, new_name: sheet.name }];
  const put = (r, c, v) => ops.push({ op: "xlsx_set_cell_value", sheet, cell: `${String.fromCharCode(65 + c)}${r + 1}`, value: typeof v === "number" ? { type: "number", value: v } : { type: "text", value: v } });
  const regions = ["Gulf", "Levant", "Maghreb", "Europe", "Egypt", "Jordan", "Iraq", "Yemen"];
  put(0, 0, "Budget");
  put(0, 1, "Q4");
  put(1, 0, "In 000s");
  for (let c = 0; c < 20; c++) put(2, c, c === 0 ? "Region" : `Week ${c}`);
  for (let r = 3; r < 70; r++) for (let c = 0; c < 20; c++) put(r, c, c === 0 ? regions[r % regions.length] : 8000 + ((r * 37 + c * 101) % 900));
  ops.push(
    { op: "xlsx_set_cell_style", sheet, range: "A1:B1", style: { bold: true } },
    { op: "xlsx_set_cell_style", sheet, range: "A3:T3", style: { bold: true, fill_color: "E8EEF7" } },
    { op: "xlsx_set_cell_style", sheet, range: "A3:T70", style: { border: { style: "thin" } } },
    { op: "xlsx_merge_cells", sheet, range: "A2:F2" },
    { op: "xlsx_set_freeze_panes", sheet, rows: 3, cols: 1 },
  );
  // The engine takes at most 1000 operations at a time.
  let bytes = glue.create_blank("xlsx");
  for (let i = 0; i < ops.length; i += 1000) bytes = glue.apply_operations(bytes, J(ops.slice(i, i + 1000)));
  return Buffer.from(bytes);
}

/** The merged ranges of the workbook below: a header two rows tall and one three tall, one in the corner, one down a frozen column. */
const MERGED = ["A1:A2", "C1:C2", "D1:D3", "B5:B7"];
/**
 * A plan with grouped headers, three rows and two columns frozen, no fill and no border of its own; its filter's rows
 * begin on the last frozen row, the only one with "Draft" in column E, so a filter can hide that row alone.
 */
async function mergedBook() {
  const { zipEntries, zipOf } = await import("../zip.mjs");
  const office = join(APP, "src/deliverables/office/wasm");
  const glue = await import(pathToFileURL(join(office, "pill_office_wasm.js")).href);
  glue.initSync({ module: readFileSync(join(office, "pill_office_wasm_bg.wasm")) });
  const sheet = { name: "Plan" };
  const ops = [{ op: "xlsx_rename_sheet", sheet: { index: 0 }, new_name: sheet.name }];
  const put = (r, c, v) => ops.push({ op: "xlsx_set_cell_value", sheet, cell: `${String.fromCharCode(65 + c)}${r + 1}`, value: typeof v === "number" ? { type: "number", value: v } : { type: "text", value: v } });
  const regions = ["Gulf", "Levant", "Maghreb", "Europe", "Egypt", "Jordan", "Iraq", "Yemen"];
  const heads = [["Region", "Desk", "Plan", "Actual", "Status"], [null, "Lead", null, null, "Now"], ["All", "Any", "000s", null, "Draft"]];
  for (let r = 0; r < 50; r++)
    for (let c = 0; c < 16; c++) {
      const v = r < 3 ? (c < 5 ? heads[r][c] : r === 0 ? `Week ${c - 4}` : r === 1 ? "Spend" : "000s") : c === 0 ? regions[r % regions.length] : c === 1 ? (r === 5 || r === 6 ? null : `Desk ${r - 2}`) : c === 4 ? "Final" : 100 + ((r * 37 + c * 101) % 900);
      if (v !== null) put(r, c, v);
    }
  ops.push({ op: "xlsx_set_cell_style", sheet, range: "A1:P3", style: { bold: true } }, ...MERGED.map((range) => ({ op: "xlsx_merge_cells", sheet, range })), { op: "xlsx_set_freeze_panes", sheet, rows: 3, cols: 2 });
  let bytes = glue.create_blank("xlsx");
  for (let i = 0; i < ops.length; i += 1000) bytes = glue.apply_operations(bytes, J(ops.slice(i, i + 1000)));
  return zipOf(zipEntries(Buffer.from(bytes)).map((e) => (e.name === "xl/worksheets/sheet1.xml" ? { name: e.name, data: Buffer.from(e.data.toString("utf8").replace("</sheetData>", '</sheetData><autoFilter ref="A2:P50"/>'), "utf8") } : e)));
}

/**
 * Plans whose merged cells have a border round them and nothing else has one, by the panes each freezes: merges that run
 * past the frozen columns with a frozen column before them, past the frozen rows, and whole in one pane.
 */
const OUTLINED = {
  "outlined-both": { rows: 3, cols: 2, merges: ["B2:D6", "B8:D9", "B11:B13", "F1:F2", "H2:H5"] },
  "outlined-cols": { rows: 0, cols: 2, merges: ["B2:D6", "B8:D9", "B11:B13"] },
  "outlined-rows": { rows: 3, cols: 0, merges: ["B2:B6", "D1:D2", "F8:G9"] },
  "outlined-tall": { rows: 3, cols: 2, merges: ["B2:B6", "D3:E4"] },
};
/** Merges past the panes on one side or both, with no border of their own: the plain gridlines round them. */
const PLAIN_MERGES = { rows: 3, cols: 2, merges: ["B2:B6", "C2:C3", "D3:E4", "B8:D9"] };
/**
 * Merges with no border of their own before or above one that has it (Review 3 P2-1): the border lies on a part of the
 * plain one's side, which draws its gridline along the rest of it.
 */
const BESIDE = {
  "beside-tall": { rows: 3, cols: 2, plain: ["A5:A12", "C2:H2", "A15:A20", "B18:B19"], merges: ["B7:B8", "E3:F4", "B16:B17"] },
  "beside-wide": { rows: 3, cols: 2, plain: ["A5:A12", "C1:H1", "G2:J2"], merges: ["B7:D8", "E2:F2", "H3:I5"] },
  "beside-down": { rows: 3, cols: 2, plain: ["A2:A6", "F2:F6"], merges: ["B4:D5", "G3:G4"] },
  // Review 4 (#73303): a raised cell or merge over a bordered one below it, or after it; a title beside a tall merge.
  "beside-below": { rows: 3, cols: 2, plain: ["A2:A7", "A9:B9"], merges: ["B10"] },
  "beside-over": { rows: 4, cols: 3, plain: ["A2:A7"], merges: ["B1:E4", "A9:B9"] },
  "beside-shared": { rows: 3, cols: 2, plain: ["B1:F1", "A1:A8"], merges: ["B2:B6"] },
  "beside-left": { rows: 4, cols: 2, plain: ["A4:A7"], merges: ["B1:E4"] },
  "beside-title": { rows: 3, cols: 2, plain: ["A1:F1", "A2:A9"], merges: ["B5:B6", "A10:A11", "D2:E2"] },
};
/**
 * Gridlines left out once scrolled sideways, told and never failed (`KNOWN` in freeze-layouts.mjs): A1:A8's one side is
 * clear for B2:B6's border, so its part in row 1 has no line while the title that drew it there is scrolled away.
 */
const KNOWN_CLEAR = { "beside-shared": ["A1:A8 right at row 1 "] };
/** A header and a first column filled and frozen, no border of their own, over a table with lines on its own top and left. */
const FILLED = { rows: 3, cols: 2, top: "C4:F4", left: "C4:C12" };
/** A plain table of figures, panes frozen, dressed by `style` (the engine's own operations). */
async function panesBook({ rows, cols }, style) {
  const office = join(APP, "src/deliverables/office/wasm");
  const glue = await import(pathToFileURL(join(office, "pill_office_wasm.js")).href);
  glue.initSync({ module: readFileSync(join(office, "pill_office_wasm_bg.wasm")) });
  const sheet = { name: "Plan" };
  const ops = [{ op: "xlsx_rename_sheet", sheet: { index: 0 }, new_name: sheet.name }];
  for (let r = 0; r < 50; r++) for (let c = 0; c < 16; c++) ops.push({ op: "xlsx_set_cell_value", sheet, cell: `${String.fromCharCode(65 + c)}${r + 1}`, value: { type: "number", value: 100 + ((r * 37 + c * 101) % 900) } });
  ops.push(...style(sheet), { op: "xlsx_set_freeze_panes", sheet, rows, cols });
  let bytes = glue.create_blank("xlsx");
  for (let i = 0; i < ops.length; i += 1000) bytes = glue.apply_operations(bytes, J(ops.slice(i, i + 1000)));
  return Buffer.from(bytes);
}
/** Each merged, with all four borders (a merged cell is drawn in its first cell's style). */
const outlined = (merges) => (sheet) => merges.flatMap((range) => [...(range.includes(":") ? [{ op: "xlsx_merge_cells", sheet, range }] : []), { op: "xlsx_set_cell_style", sheet, range, style: { border: { style: "thin" } } }]);
const mergedPlain = (merges) => (sheet) => merges.map((range) => ({ op: "xlsx_merge_cells", sheet, range }));
const filled = (sheet) => [
  { op: "xlsx_set_cell_style", sheet, range: "A1:P3", style: { fill_color: "E8EEF7" } },
  { op: "xlsx_set_cell_style", sheet, range: "A4:B50", style: { fill_color: "E8EEF7" } },
  { op: "xlsx_set_cell_style", sheet, range: FILLED.top, style: { border: { top: true, style: "thin" } } },
  { op: "xlsx_set_cell_style", sheet, range: FILLED.left, style: { border: { left: true, style: "thin" } } },
];

/** The wide workbooks' columns (from 0) and their widths in characters: past a phone's room, or past what panes leave. */
const WIDE_COLS = { 3: 80, 6: 55, 9: 30, 12: 45 };

async function startDemo(dist = DIST) {
  const live = { dir: "", demo: null };
  lives.push(live);
  const port = await freePort();
  const dir = (live.dir = mkdtempSync(join(tmpdir(), "pill-sheet-cell-edit-")));
  const args = [join(APP, "demo/run.mjs"), "--port", String(port), "--dir", dir, "--threads", "0", "--realistic", ...(dist ? ["--dist", resolve(dist)] : [])];
  const demo = (live.demo = spawn(process.execPath, args, { stdio: ["ignore", "pipe", "pipe"], detached: true }));
  let log = "";
  demo.stderr.on("data", (d) => (log += d));
  await new Promise((res, rej) => {
    const t = setTimeout(() => rej(new Error(`the demo did not start in 600s: ${log.slice(-3000)}`)), 600_000);
    demo.stdout.on("data", (d) => {
      log += d;
      if (String(d).includes("app: http")) clearTimeout(t), res();
    });
    demo.on("exit", (c) => (clearTimeout(t), rej(new Error(`the demo stopped (${c}): ${log.slice(-3000)}`))));
  });
  const { cmd, hubRead, seedDeliverables, registerKept, workbook, workbookOf } = await import("../deliverables-seed.mjs");
  const hub = join(dir, "hub");
  // For pictures, the thread's title as a person writes it.
  const file = seedDeliverables(hub, { plain: !!SHOTS });
  // The seeded workbook's newest revision is a proposal, which opens View only: the edits go to a workbook of its own
  // beside it in the same thread, one revision committed, every one of its 40 rows by 18 columns filled.
  const table = [Array.from({ length: 18 }, (_, c) => (c === 0 ? "Line" : `M${c}`))];
  for (let r = 1; r < 40; r++) table.push(Array.from({ length: 18 }, (_, c) => (c === 0 ? `Line ${r}` : (r * 37 + c * 101) % 9000)));
  const mime = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
  const editable = registerKept(hub, { project: file.project, thread: file.thread, name: "Q4 detail.xlsx", mime, bytes: workbook(table) });
  // The same table with its first two rows and columns frozen (the file's own panes), for the reveal steps' frozen edges.
  const { zipEntries, zipOf } = await import("../zip.mjs");
  const pane = `<sheetViews><sheetView workbookViewId="0"><pane xSplit="2" ySplit="2" topLeftCell="C3" activePane="bottomRight" state="frozen"/></sheetView></sheetViews>`;
  const withHead = (head, foot = "") => zipOf(zipEntries(workbook(table)).map((e) => (e.name === "xl/worksheets/sheet1.xml" ? { name: e.name, data: Buffer.from(e.data.toString("utf8").replace("<sheetData>", `${head}<sheetData>`).replace("</sheetData>", `</sheetData>${foot}`), "utf8") } : e)));
  const frozen = registerKept(hub, { project: file.project, thread: file.thread, name: "Q4 frozen.xlsx", mime, bytes: withHead(pane) });
  // And with wide columns (WIDE_COLS), with no panes and with those.
  const cols = `<cols>${Object.entries(WIDE_COLS).map(([c, chars]) => `<col min="${+c + 1}" max="${+c + 1}" width="${chars}" customWidth="1"/>`).join("")}</cols>`;
  const wide = registerKept(hub, { project: file.project, thread: file.thread, name: "Q4 wide.xlsx", mime, bytes: withHead(cols) });
  const wideFrozen = registerKept(hub, { project: file.project, thread: file.thread, name: "Q4 wide frozen.xlsx", mime, bytes: withHead(pane + cols) });
  // C6:C9 merged beside the widest column, D.
  const wideMerged = registerKept(hub, { project: file.project, thread: file.thread, name: "Q4 wide merged.xlsx", mime, bytes: withHead(cols, '<mergeCells count="1"><mergeCell ref="C6:C9"/></mergeCells>') });
  // Every cell under the head with a list of its own, and the sheet's filter on: what hangs from their buttons.
  const lists = (at) => `<dataValidations count="1"><dataValidation type="list" allowBlank="1" showErrorMessage="1" sqref="${at}"><formula1>"Open,Held,Closed"</formula1></dataValidation></dataValidations>`;
  const wideList = registerKept(hub, { project: file.project, thread: file.thread, name: "Q4 wide list.xlsx", mime, bytes: withHead(pane + cols, lists("D2:D40")) });
  const wideKeys = registerKept(hub, { project: file.project, thread: file.thread, name: "Q4 wide keys.xlsx", mime, bytes: withHead(cols, lists("D2:D40")) });
  const hung = registerKept(hub, { project: file.project, thread: file.thread, name: "Q4 lists.xlsx", mime, bytes: withHead("", `<autoFilter ref="A1:R40"/>${lists("B2:R40")}`) });
  // One of those lists' cells with a note too (E14), its marker beside the button.
  const told = hubRead(hub, "deliverables.get", { deliverable: hung });
  cmd(hub, "deliverable.note_add", { deliverable: hung, revision: told.head?.id ?? told.deliverable?.head_revision, selector: { kind: "cells", sheet_name: "Summary", range: "E14" }, body: "Check E14 against the October actuals.", send: true }, file.thread);
  // A long sheet and a short one, for what shrinks the grid under a reveal: a zoom out, and Find's jump onto the other.
  const rowsOf = (n, name) => Array.from({ length: n }, (_, r) => Array.from({ length: 8 }, (_, c) => (c === 0 ? `${name} ${r + 1}` : (r * 37 + c * 101) % 9000)));
  const tall = registerKept(hub, { project: file.project, thread: file.thread, name: "Q4 ledger.xlsx", mime, bytes: workbookOf({ Long: rowsOf(200, "Entry"), Short: rowsOf(30, "Total") }) });
  // One whose second sheet has frozen panes, for Find's jump onto it from the end of the first.
  const heldPane = `<sheetViews><sheetView workbookViewId="0"><pane xSplit="1" ySplit="3" topLeftCell="B4" activePane="bottomRight" state="frozen"/></sheetView></sheetViews>`;
  const heldBytes = zipOf(zipEntries(workbookOf({ Long: rowsOf(200, "Entry"), Held: rowsOf(90, "Kept") })).map((e) => (e.name === "xl/worksheets/sheet2.xml" ? { name: e.name, data: Buffer.from(e.data.toString("utf8").replace("<sheetData>", `${heldPane}<sheetData>`), "utf8") } : e)));
  const held = registerKept(hub, { project: file.project, thread: file.thread, name: "Q4 held.xlsx", mime, bytes: heldBytes });
  const bordered = registerKept(hub, { project: file.project, thread: file.thread, name: "Q4 regions.xlsx", mime, bytes: await borderedBook() });
  const merged = registerKept(hub, { project: file.project, thread: file.thread, name: "Q4 plan.xlsx", mime, bytes: await mergedBook() });
  // A long one with formulas (2,000 rows of 18 columns, each row summed beside it): what opening a workbook again
  // costs. Its styles name Normal: IronCalc 0.9.1 traps on a file whose styles name none, and with no results
  // recalculated every edit would open the workbook whole, whatever the build.
  const summed = zipOf(zipEntries(workbook([table[0], ...Array.from({ length: 1999 }, (_, r) => table[1 + (r % 39)])])).map((e) => (e.name === "xl/worksheets/sheet1.xml" ? { name: e.name, data: Buffer.from(e.data.toString("utf8").replace(/<row r="(\d+)">(.*?)<\/row>/g, (all, r, cells) => (r === "1" ? all : `<row r="${r}">${cells}<c r="S${r}"><f>SUM(B${r}:R${r})</f><v>${table[1 + ((r - 2) % 39)].slice(1).reduce((a, b) => a + b, 0)}</v></c></row>`)), "utf8") } : e.name === "xl/styles.xml" ? { name: e.name, data: Buffer.from(e.data.toString("utf8").replace("</styleSheet>", `<cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>`), "utf8") } : e)));
  const large = registerKept(hub, { project: file.project, thread: file.thread, name: "Q4 lines.xlsx", mime, bytes: summed });
  const books = {};
  const keep = (id, bytes) => (books[id] = registerKept(hub, { project: file.project, thread: file.thread, name: `${id}.xlsx`, mime, bytes }));
  if (MODE === "freeze") {
    keep("rows-only", await panesBook({ rows: 1, cols: 0 }, () => []));
    keep("cols-only", await panesBook({ rows: 0, cols: 1 }, () => []));
    for (const [id, o] of Object.entries(OUTLINED)) keep(id, await panesBook(o, outlined(o.merges)));
    keep("plain-merges", await panesBook(PLAIN_MERGES, mergedPlain(PLAIN_MERGES.merges)));
    for (const [id, o] of Object.entries(BESIDE)) keep(id, await panesBook(o, (sheet) => [...mergedPlain(o.plain)(sheet), ...outlined(o.merges)(sheet)]));
    keep("filled", await panesBook(FILLED, filled));
  }
  return { port, dir, file: { ...file, editable, frozen, wide, wideFrozen, wideMerged, wideList, wideKeys, hung, tall, held, bordered, merged, large, ...books }, demo };
}

// --------------------------------------------------------------------------------------------------------- in the page

const INIT = `(() => {
  globalThis.__PILL_TEST__ = true;
  // A box in the viewport's px, as this harness reads every one (\`mine\`): WebKit 18 tells those in a zoomed grid over the zoom.
  Element.prototype.__box = function () {
    const b = this.getBoundingClientRect(), t = this.closest('table.dlv-grid'), z = (t && Number(t.style.zoom)) || 1;
    if (z === 1 || Math.abs(t.getBoundingClientRect().width / t.offsetWidth - z) < 0.02) return b;
    return Object.fromEntries(['left', 'top', 'right', 'bottom', 'width', 'height'].map((k) => [k, b[k] * z]));
  };
  // Chromium: every long animation frame kept, read per edit.
  const L = (window.__loaf = []);
  try { new PerformanceObserver((l) => { for (const e of l.getEntries()) L.push({ start: e.startTime, dur: e.duration, block: e.blockingDuration, render: e.renderStart, styleLayout: e.styleAndLayoutStart, scripts: (e.scripts || []).map((s) => ({ dur: s.duration, inv: String(s.invoker || '').slice(0, 80), src: String(s.sourceFunctionName || '').slice(0, 60), forced: s.forcedStyleAndLayoutDuration })) }); }).observe({ type: 'long-animation-frame', buffered: false }); } catch {}
  // N1b: the grid's own focus and scroll calls while a frame record runs, each timed (the style and layout it forces,
  // in every engine): which, with preventScroll or not, and how long. The harness's own calls run with it off.
  const V = (window.__reveal = { on: false, calls: [] });
  for (const [proto, name] of [[HTMLElement.prototype, 'focus'], [Element.prototype, 'scrollIntoView'], [Element.prototype, 'scrollIntoViewIfNeeded']]) {
    const f = proto[name];
    if (typeof f !== 'function') continue;
    proto[name] = function (...a) {
      if (!V.on || !(this.closest && this.closest('.dlv-grid'))) return f.apply(this, a);
      const t = performance.now();
      try { return f.apply(this, a); } finally { V.calls.push({ name, tag: this.tagName, ms: performance.now() - t, prevent: !!(a[0] && typeof a[0] === 'object' && a[0].preventScroll) }); }
    };
  }
})()`;

/**
 * `--mode bench` and `pairs`: every call the page makes of its Office workers (the file's own engine, IronCalc, the drawing engine),
 * when it was sent and answered. So an edit says itself whether its workbook was opened again to be drawn, and how much
 * of its time was the drawing: the same measure on any build, told from outside it.
 */
const CALLS = `(() => {
  const C = (window.__calls = []), W = window.Worker;
  window.Worker = class extends W {
    constructor(url, o) {
      super(url, o);
      this.__name = String((o && o.name) || '').replace(/^pill-(office-)?/, '');
      this.__sent = new Map();
      this.addEventListener('message', (e) => { const c = this.__sent.get(e.data && e.data.id); if (c) { c.done = performance.now(); this.__sent.delete(e.data.id); } });
    }
    postMessage(m, t) {
      if (m && typeof m.id === 'number') { const c = { to: this.__name, what: String(m.method || m.type), at: performance.now(), done: 0 }; C.push(c); this.__sent.set(m.id, c); }
      return super.postMessage(m, t);
    }
  };
})()`;

/** Each frame from now on: its rAF time, the interval, and the layout forced at its start (what the last task left). */
const REC_START = `(() => {
  const R = (window.__rec = { frames: [], on: true });
  window.__reveal.calls = [];
  window.__reveal.on = true;
  let last = 0;
  (function f(ts) {
    if (!R.on) return;
    const t = performance.now(); void document.body.offsetHeight; const lay = performance.now() - t;
    R.frames.push({ ts, at: t, dt: last ? ts - last : 0, lay });
    last = ts;
    requestAnimationFrame(f);
  })(0);
  return true;
})()`;
/**
 * When the cell drew the edit, told by the page itself and not by the 80 ms between two looks at it (`shownMs`): from
 * the Enter's own time until its words changed (`drawn`), and until the frame that holds them was handed on (`painted`).
 */
const WATCH = (sel, value) => `(() => {
  const W = (window.__watch = { key: 0, drawn: 0, painted: 0 });
  addEventListener('keydown', (e) => { if (e.key === 'Enter' && !W.key) W.key = performance.now(); }, { capture: true, once: true });
  const says = () => !!document.querySelector(${J(sel + " .dlv-cell-v")})?.textContent?.includes(${J(value)});
  const mo = new MutationObserver(() => {
    if (!W.key || W.drawn || !says()) return;
    W.drawn = performance.now();
    mo.disconnect();
    requestAnimationFrame(() => { const ch = new MessageChannel(); ch.port1.onmessage = () => (W.painted = performance.now()); ch.port2.postMessage(0); });
  });
  mo.observe(document.querySelector('.dlp') ?? document.body, { subtree: true, childList: true, characterData: true });
  // The editor as it stands: one built again (its whole workbook opened anew) is another element.
  const office = document.querySelector('.dlp .dlv-office');
  if (office) office.__stood = true;
  return true;
})()`;
const REBUILT = `!document.querySelector('.dlp .dlv-office')?.__stood`;
const REC_STOP = `(() => { const R = window.__rec; R.on = false; const B = window.__busy; B.on = false; const V = window.__reveal; V.on = false; return { frames: R.frames.slice(1), gaps: B.gaps, reveal: V.calls }; })()`;
/**
 * The main thread's blocks, the same in every engine: a task posted again as soon as it runs (a MessageChannel ping),
 * each gap between two pings longer than 8 ms kept. A gap is everything that ran in between: script, style, layout,
 * paint. A frame under 16.7 ms of work never leaves a gap over it.
 */
const BUSY_START = `(() => {
  const B = (window.__busy = { gaps: [], on: true });
  let last = performance.now();
  const ch = new MessageChannel();
  ch.port1.onmessage = () => { const t = performance.now(); if (t - last > 8) B.gaps.push({ at: last, g: t - last }); last = t; if (B.on) ch.port2.postMessage(0); };
  ch.port2.postMessage(0);
  return true;
})()`;
/** Where an edit did not take: what is under the point, what has the focus, which cell is active, the edit chrome. */
const WHY = (x, y, sel) => `(() => {
  const at = document.elementFromPoint(${x}, ${y});
  const d = (e) => e ? e.tagName.toLowerCase() + (e.className && typeof e.className === 'string' ? '.' + e.className.trim().split(/\\s+/).slice(0, 3).join('.') : '') + (e.dataset?.cell ? '[' + e.dataset.cell + ']' : '') : null;
  const cell = document.querySelector(${J(sel)});
  const r = cell?.getBoundingClientRect();
  return { at: d(at), inCell: !!(at && cell && cell.contains(at)), focus: d(document.activeElement), active: document.querySelector('.dlp .dlv-formula .dlv-formula-at')?.textContent ?? null, bar: !!document.querySelector('.dlp .dlv-formula input.dlv-input'), barRO: document.querySelector('.dlp .dlv-formula input.dlv-input')?.readOnly ?? null, viewOnly: !!document.querySelector('.dlp .dlv-view-only'), editing: !!document.querySelector('.dlp .dlv-cell-input'), editingAt: document.querySelector('.dlp .dlv-cell-input')?.closest('td')?.dataset.cell ?? null, cellRect: r ? [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)] : null, sel: cell?.getAttribute('aria-selected'), text: cell?.textContent?.slice(0, 20) };
})()`;

/** Shared in-page helpers: a forced layout timed, medians, a change's toggler. */
const LIB = `
  const q = (s) => document.querySelector(s);
  const raf = () => new Promise((d) => requestAnimationFrame(d));
  const time = (f) => { void document.body.offsetHeight; const t = performance.now(); f(); void document.body.offsetHeight; return performance.now() - t; };
  const stat = (xs) => { const s = [...xs].sort((a, b) => a - b); const r = (x) => Math.round(x * 10) / 10; return { p50: r(s[Math.floor(s.length / 2)]), p95: r(s[Math.min(s.length - 1, Math.floor(s.length * 0.95))]), max: r(s[s.length - 1]) }; };
  const toggle = (set) => { let on = false; return () => { on = !on; set(on); }; };
  const box = (css) => { const d = document.createElement('div'); d.className = 'perf-probe'; d.style.cssText = css; d.textContent = 'x'; document.body.appendChild(d); return d; };
  const VARIANTS = {
    'cell-text': () => { const c = q(${J(CELL + " .dlv-cell-v")}); const was = c.textContent; return toggle((on) => (c.textContent = on ? was + '1' : was)); },
    'cell-data': () => { const c = q(${J(CELL + " .dlv-cell-v")}); const t = c.firstChild && c.firstChild.nodeType === 3 ? c.firstChild : c.appendChild(document.createTextNode('')); const was = t.data; return toggle((on) => (t.data = on ? was + '1' : was)); },
    'cell-attr': () => { const c = q(${J(CELL)}); return toggle((on) => c.toggleAttribute('data-perf', on)); },
    'cell-class': () => { const c = q(${J(CELL + " .dlv-cell-v")}); return toggle((on) => c.classList.toggle('perf-x', on)); },
    'cell-pad': () => { const c = q(${J(CELL + " .dlv-cell-v")}); return toggle((on) => c.style.setProperty('padding-left', on ? '1px' : '')); },
    'hidden-text': () => { const d = box('display:none'); return toggle((on) => (d.textContent = on ? 'xy' : 'x')); },
    'own-box-text': () => { const d = box('position:fixed;top:0;left:0;width:20px;height:20px;overflow:hidden;contain:strict;pointer-events:none;opacity:0'); return toggle((on) => (d.textContent = on ? 'xy' : 'x')); },
    'msgs-text': () => { const p = q('.th .msgs p'); if (!p) return null; const was = p.textContent; return toggle((on) => (p.textContent = on ? was + '1' : was)); },
    'col-text': () => { const e = [...document.querySelectorAll('.app.r27 > .col *')].find((x) => x.children.length === 0 && (x.textContent || '').trim().length > 2); if (!e) return null; const was = e.textContent; return toggle((on) => (e.textContent = on ? was + '1' : was)); },
  };
  const measure = async (id, n = 16) => { const mk = VARIANTS[id]; const st = mk && mk(); if (!st) return null; await raf(); const xs = []; for (let i = 0; i < n; i++) xs.push(time(st)); if (n % 2) st(); document.querySelectorAll('.perf-probe').forEach((d) => d.remove()); await raf(); await raf(); return stat(xs); };
`;

const RAW = (ids, n = 16) => `(async () => { ${LIB} const out = {}; for (const id of ${J(ids)}) out[id] = await measure(id, ${n}); return out; })()`;

/** Rules whose selector matches `re` taken away, wherever they sit (media, supports, layers, scopes, containers). */
const DROP_RULES = (re) => `(() => {
  const RE = new RegExp(${J(re)});
  let n = 0;
  const walk = (list, owner) => { for (let i = list.length - 1; i >= 0; i--) { const r = list[i]; if (r.cssRules && !(r.selectorText)) { walk(r.cssRules, r); continue; } if (r.selectorText && RE.test(r.selectorText)) { owner.deleteRule(i); n++; continue; } if (r.cssRules && r.cssRules.length) walk(r.cssRules, r); } };
  for (const s of document.styleSheets) { try { walk(s.cssRules, s); } catch {} }
  return n;
})()`;

/** Each ablation: a sheet, rules dropped, or a script; read against the same page's base (each a fresh page). */
const ABLATIONS = [
  { id: "base" },
  { id: "drop-has", drop: ":has\\(" },
  { id: "drop-dir", drop: ":dir\\(" },
  { id: "drop-struct", drop: ":(empty|first-child|last-child|only-child|nth-|first-of-type|last-of-type|only-of-type)" },
  { id: "drop-focus", drop: ":(focus-within|focus-visible|focus)" },
  { id: "no-dirauto", js: `(document.querySelectorAll('[dir=auto]').forEach((e) => e.removeAttribute('dir')), true)` },
  { id: "no-counters", css: `*,*::before,*::after,*::marker{counter-reset:none!important;counter-increment:none!important;counter-set:none!important}` },
  { id: "no-anchor", css: `*{overflow-anchor:none!important}` },
  { id: "no-anim", css: `*,*::before,*::after{animation:none!important;transition:none!important}` },
  { id: "no-anchor-pos", css: `*{anchor-name:none!important;position-anchor:auto!important}` },
  { id: "hide-shell", css: `.app.r27>:not(.th){display:none!important}` },
  { id: "hide-th-kids", css: `.app.r27>.th>:not(.dlp){display:none!important}` },
  { id: "hide-msgs", css: `.th .msgs{display:none!important}` },
  { id: "only-grid", css: `.app.r27>:not(.th){display:none!important}.app.r27>.th>:not(.dlp){display:none!important}` },
];

/** The page's children hidden one at a time (shell, pane, panel surface): the cell's cost with each gone. */
const BISECT = `(async () => {
  ${LIB}
  const name = (e) => e.tagName.toLowerCase() + (e.classList.length ? '.' + [...e.classList].slice(0, 3).join('.') : '');
  const targets = [];
  const kids = (sel) => { const p = q(sel); if (p) for (const c of p.children) if (!c.querySelector(${J(CELL)}) && !c.matches(${J(CELL)})) targets.push(c); };
  kids('body'); kids('.app.r27'); kids('.app.r27 > .th'); kids('.dlp'); kids('.dlp .dlv'); kids('.dlp .dlv-body'); kids('.dlp .dlv-main');
  const out = { base: (await measure('cell-text', 8)).p50 };
  for (const t of targets) {
    const was = t.style.getPropertyValue('display'), pri = t.style.getPropertyPriority('display');
    t.style.setProperty('display', 'none', 'important');
    await raf();
    let r; try { r = (await measure('cell-text', 8))?.p50; } catch (e) { r = String(e).slice(0, 60); }
    if (was) t.style.setProperty('display', was, pri); else t.style.removeProperty('display');
    await raf();
    out[name(t) + '<' + name(t.parentElement)] = r;
  }
  return out;
})()`;

/** The page's shape where it bears on a cell's change: the cell's ancestors and what in the page could reach it. */
const SHAPE = `(() => {
  const c = document.querySelector(${J(CELL)});
  const chain = [];
  for (let e = c; e && e !== document.documentElement; e = e.parentElement) {
    const cs = getComputedStyle(e);
    chain.push([e.tagName.toLowerCase() + '.' + [...e.classList].slice(0, 3).join('.'), cs.display, cs.position, cs.overflowX + '/' + cs.overflowY, cs.contain, cs.containerType, cs.width, cs.height, cs.direction, e.getAttribute('dir') || ''].join(' | '));
  }
  const all = [...document.querySelectorAll('*')];
  const count = (f) => all.filter((e) => { try { return f(getComputedStyle(e), e); } catch { return false; } }).length;
  let has = 0, dir = 0, rules = 0;
  const walk = (list) => { for (const r of list) { if (r.selectorText) { rules++; if (/:has\\(/.test(r.selectorText)) has++; if (/:dir\\(/.test(r.selectorText)) dir++; } if (r.cssRules) walk(r.cssRules); } };
  for (const s of document.styleSheets) { try { walk(s.cssRules); } catch {} }
  return { chain, dom: all.length, dirAuto: count((cs, e) => e.getAttribute('dir') === 'auto'), sticky: count((cs) => cs.position === 'sticky'), anchors: count((cs) => cs.anchorName && cs.anchorName !== 'none'), counters: count((cs) => cs.counterIncrement && cs.counterIncrement !== 'none'), containers: count((cs) => cs.containerType && cs.containerType !== 'normal'), rules, hasRules: has, dirRules: dir };
})()`;

/** The cell's words changed 6 times, for a trace of what each slow Layout holds. */
const TRACE_STEPS = `(async () => {
  const c = document.querySelector(${J(CELL + " .dlv-cell-v")}); const was = c.textContent;
  for (let i = 0; i < 6; i++) { c.textContent = i % 2 ? was : was + '1'; void document.body.offsetHeight; await new Promise((d) => requestAnimationFrame(d)); }
  return true;
})()`;

async function traced(p, run) {
  const cdp = await p.ctx.newCDPSession(p.page);
  const events = [];
  cdp.on("Tracing.dataCollected", (m) => events.push(...m.value));
  await cdp.send("Tracing.start", {
    traceConfig: { includedCategories: ["devtools.timeline", "disabled-by-default-devtools.timeline", "disabled-by-default-devtools.timeline.invalidationTracking", "blink", "blink.debug", "blink_style", "disabled-by-default-blink.debug.layout", "disabled-by-default-blink.invalidation", "v8.execute", "loading"] },
    transferMode: "ReportEvents",
  });
  await run();
  const done = new Promise((r) => cdp.once("Tracing.tracingComplete", r));
  await cdp.send("Tracing.end");
  await done;
  await cdp.detach();
  return events;
}

/** What each slow Layout (>20 ms) holds: every event on its thread inside it, by name; and invalidation reasons. */
function traceSummary(events) {
  const slow = events.filter((e) => e.name === "Layout" && e.ph === "X" && (e.dur ?? 0) > 20_000);
  const inside = {};
  for (const L of slow) {
    for (const e of events) {
      if (e === L || e.tid !== L.tid || e.ph !== "X" || e.ts < L.ts || e.ts + (e.dur ?? 0) > L.ts + L.dur) continue;
      const b = (inside[e.name] ??= { n: 0, ms: 0 });
      b.n++;
      b.ms += (e.dur ?? 0) / 1000;
    }
  }
  const reasons = {};
  const nodes = {};
  for (const e of events) {
    if (e.name !== "LayoutInvalidationTracking" && e.name !== "StyleInvalidatorInvalidationTracking" && e.name !== "StyleRecalcInvalidationTracking") continue;
    const d = e.args?.data ?? {};
    const k = `${e.name.replace("InvalidationTracking", "")}:${d.reason ?? d.invalidationList?.[0]?.classes ?? "?"}`;
    reasons[k] = (reasons[k] ?? 0) + 1;
    const n = `${e.name.slice(0, 6)} ${String(d.nodeName ?? "?").slice(0, 70)}`;
    nodes[n] = (nodes[n] ?? 0) + 1;
  }
  const top = (o, k = 14) => Object.entries(o).sort((a, b) => (b[1].ms ?? b[1]) - (a[1].ms ?? a[1])).slice(0, k);
  const layouts = events.filter((e) => e.name === "Layout" && e.ph === "X").map((e) => [e.args?.beginData?.dirtyObjects, e.args?.beginData?.totalObjects, e.args?.beginData?.partialLayout, Math.round((e.dur ?? 0) / 100) / 10]).slice(0, 10);
  const recalc = events.filter((e) => (e.name === "UpdateLayoutTree" || e.name === "RecalculateStyles") && e.ph === "X" && (e.dur ?? 0) > 1000).map((e) => [e.name, e.args?.elementCount ?? e.args?.beginData?.elementCount, Math.round((e.dur ?? 0) / 100) / 10]).slice(0, 8);
  return { layouts, recalc, inside: top(inside, 24).map(([k, v]) => `${k} ${v.n}x ${Math.round(v.ms)}ms`), reasons: top(reasons), nodes: top(nodes) };
}

/** A CPU profile's functions by self time (ms), the top 25, named by function and where it sits. */
function topSelf(prof) {
  const dt = new Map();
  const ts = prof.timeDeltas ?? [];
  (prof.samples ?? []).forEach((id, i) => dt.set(id, (dt.get(id) ?? 0) + (ts[i] ?? 0) / 1000));
  const by = new Map();
  for (const n of prof.nodes) {
    const ms = dt.get(n.id) ?? 0;
    if (!ms) continue;
    const f = n.callFrame;
    const k = `${f.functionName || "(anon)"} ${String(f.url).replace(/^.*\//, "")}:${f.lineNumber + 1}:${f.columnNumber + 1}`;
    by.set(k, (by.get(k) ?? 0) + ms);
  }
  return [...by.entries()].sort((a, b) => b[1] - a[1]).slice(0, 25).map(([k, v]) => `${Math.round(v * 10) / 10}ms ${k}`);
}

/** A commit's trace: the main thread's long tasks and what each holds by name (Layout with its objects, style). */
function commitTrace(events) {
  const tasks = events.filter((e) => e.ph === "X" && (e.name === "RunTask" || e.name === "ThreadControllerImpl::RunTask") && (e.dur ?? 0) > 8000);
  return tasks
    .sort((a, b) => b.dur - a.dur)
    .slice(0, 4)
    .map((t) => {
      const inside = {};
      for (const e of events) {
        if (e === t || e.tid !== t.tid || e.ph !== "X" || e.ts < t.ts || e.ts + (e.dur ?? 0) > t.ts + t.dur) continue;
        const k = e.name === "Layout" ? `Layout(${e.args?.beginData?.dirtyObjects}/${e.args?.beginData?.totalObjects})` : e.name === "UpdateLayoutTree" ? `UpdateLayoutTree(${e.args?.elementCount ?? "?"})` : e.name;
        const b = (inside[k] ??= { n: 0, ms: 0 });
        b.n++;
        b.ms += (e.dur ?? 0) / 1000;
      }
      return { ms: Math.round(t.dur / 100) / 10, inside: Object.entries(inside).sort((a, b) => b[1].ms - a[1].ms).slice(0, 14).map(([k, v]) => `${k} ${v.n}x ${Math.round(v.ms * 10) / 10}ms`) };
    });
}

/**
 * What had the browser style elements again during a commit, the most first: the element a change was made on, the change,
 * and `all` where everything in it was then styled (one of those on the grid is every cell drawn).
 */
function restyled(events) {
  const by = new Map();
  for (const e of events) {
    if (!/^(StyleRecalc|StyleInvalidator|ScheduleStyle)InvalidationTracking$/.test(e.name)) continue;
    const d = e.args?.data ?? {};
    const set = d.invalidationList?.[0];
    const all = d.subtree || set?.allDescendantsMightBeInvalid || /subtree/i.test(d.reason ?? "");
    const what = [d.reason, d.extraData, d.invalidationSet, d.changedClass, d.changedId, d.changedAttribute, d.changedPseudo, d.selectorPart].filter(Boolean).join(" ");
    const k = `${e.name.replace("InvalidationTracking", "")} ${String(d.nodeName ?? "?").slice(0, 90)}: ${what.slice(0, 120)}${all ? " all" : ""}`;
    by.set(k, (by.get(k) ?? 0) + 1);
  }
  const most = [...by.entries()].sort((a, b) => Number(b[0].endsWith(" all")) - Number(a[0].endsWith(" all")) || b[1] - a[1]);
  return most.slice(0, 24).map(([k, n]) => `${n}x ${k}`);
}

// ------------------------------------------------------------------------------------------------------------ the page

/** A browser for `view`: Firefox's pointer is set as it starts (1 a coarse one, 6 a fine one that hovers). */
const launchFor = (pw, engine, view) => {
  const pointer = view.coarse ? 1 : 6;
  return pw[engine].launch(engine === "firefox" ? { firefoxUserPrefs: { "ui.primaryPointerCapabilities": pointer, "ui.allPointerCapabilities": pointer } } : {});
};

/** The harness's own code, its boxes read by `__box` (INIT); the app's are its own to read. */
const mine = (expr) => expr.replaceAll(".getBoundingClientRect()", ".__box()");
async function openPage(browser, view, scheme = "dark") {
  // Firefox has no `isMobile` to ask for: its coarse pointer is the browser's own setting (`launchFor`).
  const mobile = browser.browserType().name() === "firefox" ? {} : { isMobile: view.coarse };
  const ctx = await browser.newContext({ viewport: { width: view.width, height: view.height }, deviceScaleFactor: view.dsf, hasTouch: view.coarse, ...mobile, ...(view.ua ? { userAgent: view.ua } : {}), colorScheme: scheme });
  await ctx.addInitScript(INIT);
  if (MODE === "bench" || MODE === "pairs") await ctx.addInitScript(CALLS);
  const page = await ctx.newPage();
  const errors = [];
  // WebKit's ResizeObserver loop notice is no error: the late callbacks run on the next frame (sheet-select-fill-e2e.mjs).
  page.on("pageerror", (e) => /ResizeObserver loop completed with undelivered notifications/.test(e?.message ?? e) || errors.push(String(e?.message ?? e).slice(0, 300)));
  const run = (expr) => page.evaluate(mine(expr));
  const until = async (expr, ms = 30_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await page.evaluate(mine(expr)).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expr.slice(0, 200)}`);
      await sleep(80);
    }
  };
  return { ctx, page, run, until, errors, view };
}

const STILL = `(async () => { let last = '', same = 0; for (let n = 0; n < 240 && same < 3; n++) { await new Promise(requestAnimationFrame); const now = document.getElementsByTagName('*').length + ''; same = now === last ? same + 1 : 0; last = now; } return true; })()`;

/** The thread, a workbook opened beside it from its card (the seeded one, or with `edit` the editable one), the grid
 *  drawn and still; with `edit`, until it may be edited (its edit session open). */
async function openFile(p, demo, edit = false, which = edit ? demo.file.editable : demo.file.deliverable, scheme = "dark") {
  await p.page.goto(`http://127.0.0.1:${demo.port}/?mode=${scheme === "light" ? "paper" : "ink"}`);
  if ((await p.run(`matchMedia('(pointer: coarse)').matches`)) !== p.view.coarse) throw new Error(`the pointer is not ${p.view.coarse ? "coarse" : "fine"}`);
  await p.until(`typeof __pill !== 'undefined' && !!document.querySelector('.app.r27 > .col')`, 60_000);
  await p.run(`(__pill.go({ project: ${J(demo.file.project)}, screen: { kind: "thread", id: ${J(demo.file.thread)} } }), true)`);
  const { openDeliverableBeside } = await import("../sidebar-resize-panel.mjs");
  await openDeliverableBeside({ run: p.run, until: p.until }, which);
  await p.until(`!!document.querySelector('.dlp[data-mode=beside] > .dlp-grip') && !!document.querySelector(${J(CELL + " .dlv-cell-v")})`, 90_000);
  await p.run(STILL);
  if (edit) {
    const ready = await p.until(`(() => { const b = document.querySelector('.dlp .dlv-formula input.dlv-input'); return !!b && !b.readOnly && !document.querySelector('.dlp .dlv-view-only'); })()`, 45_000).then(() => true, () => false);
    if (!ready) throw new Error(`the workbook never became editable: ${J(await p.run(`({ viewOnly: !!document.querySelector('.dlp .dlv-view-only'), bar: !!document.querySelector('.dlp .dlv-formula input.dlv-input'), title: document.querySelector('.dlp .dlv-title')?.textContent ?? null, panel: (document.querySelector('.dlp')?.innerText ?? '').slice(0, 300) })`))} errors ${J(p.errors.slice(0, 3))}`);
    await p.run(STILL);
  }
  await sleep(600);
}

async function ablate(p, a) {
  let note = null;
  if (a.css) await p.page.addStyleTag({ content: a.css });
  if (a.drop) note = { dropped: await p.run(DROP_RULES(a.drop)) };
  if (a.js) await p.run(a.js);
  await p.run(`new Promise((d) => requestAnimationFrame(() => requestAnimationFrame(d)))`);
  await sleep(250);
  return note;
}

// ------------------------------------------------------------------------------------------------------------ the edits

const r1 = (x) => Math.round(x * 10) / 10;
const pct = (xs, q) => {
  if (!xs.length) return 0;
  const s = [...xs].sort((a, b) => a - b);
  return s[Math.min(s.length - 1, Math.floor((q / 100) * s.length))];
};

/**
 * One real edit: the cell (row 5 + i % 4, column 2) entered (double-click, or a click and the formula bar), its words
 * replaced, Enter. Frames recorded from just before Enter until the cell shows the new words and the page is still.
 */
async function realEdit(p, how, i, engine) {
  const r = 5 + (i % 4);
  const sel = `${GRID} td[data-cell="${r}:2"]`;
  const value = String(1000 + i * 7 + (how === "bar" ? 3 : 0));
  const where = async () => {
    await p.run(`(() => { const e = document.querySelector(${J(sel)}); e.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' }); return true; })()`);
    await p.run(`new Promise((d) => requestAnimationFrame(() => requestAnimationFrame(d)))`);
    return p.run(`(() => { const b = document.querySelector(${J(sel)}).getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
  };
  let [x, y] = await where();
  const why = () => p.run(WHY(x, y, sel));
  let entered = "";
  if (how === "inline") {
    await p.page.mouse.dblclick(x, y);
    const open = await p.until(`!!document.querySelector(${J(sel + " input.dlv-cell-input")})`, 2500).then(() => true, () => false);
    if (open) entered = "dblclick";
    else {
      // The keyboard's way in: the cell picked, its first key typed opens the editor with it.
      const w0 = await why();
      await p.page.mouse.click(x, y);
      await p.run(`(document.querySelector(${J(sel)}).focus({ preventScroll: true }), true)`);
      await p.page.keyboard.press("F2");
      const open2 = await p.until(`!!document.querySelector(${J(sel + " input.dlv-cell-input")})`, 2500).then(() => true, () => false);
      if (!open2) throw new Error(`no inline editor: ${J({ dbl: w0, f2: await why() })}`);
      entered = "f2";
    }
    await p.run(`(() => { const e = document.querySelector(${J(sel + " input.dlv-cell-input")}); e.select(); return true; })()`);
  } else {
    await p.page.mouse.click(x, y);
    const picked = await p.until(`document.querySelector('.dlp .dlv-formula .dlv-formula-at')?.textContent === ${J(`C${r + 1}`)}`, 2500).then(() => true, () => false);
    if (!picked) {
      await p.run(`(document.querySelector(${J(sel)}).dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0 })), true)`);
      const picked2 = await p.until(`document.querySelector('.dlp .dlv-formula .dlv-formula-at')?.textContent === ${J(`C${r + 1}`)}`, 2500).then(() => true, () => false);
      if (!picked2) throw new Error(`cell not picked: ${J(await why())}`);
      entered = "mousedown";
    } else entered = "click";
    await p.page.click(".dlp .dlv-formula input.dlv-input");
    await p.run(`(document.querySelector('.dlp .dlv-formula input.dlv-input').select(), true)`);
  }
  await p.page.keyboard.type(value);
  await p.run(STILL);
  await p.run(`(window.__loaf.length = 0, window.__calls.length = 0, true)`);
  await p.run(REC_START);
  await p.run(BUSY_START);
  await p.run(WATCH(sel, value));
  const t0 = await p.run(`performance.now()`);
  await p.page.keyboard.press("Enter");
  const ok = await p
    .until(`document.querySelector(${J(sel + " .dlv-cell-v")})?.textContent?.includes(${J(value)})`, 8000)
    .then(() => true)
    .catch(() => false);
  const tShown = await p.run(`performance.now()`);
  await p.run(STILL);
  await sleep(150);
  const { frames: all, gaps: allGaps, reveal } = await p.run(REC_STOP);
  const watch = await p.run(`window.__watch`);
  const calls = await p.run(`window.__calls.map((c) => ({ ...c }))`);
  // Its save lands before the next edit starts, where `--gap` leaves it the time.
  if (GAP) await sleep(GAP);
  const rebuilt = await p.run(REBUILT);
  const frames = all.filter((f) => f.at >= t0);
  const gaps = allGaps.filter((g) => g.at >= t0 - 1).map((g) => g.g);
  const loaf = engine === "chromium" ? await p.run(`window.__loaf.filter((e) => e.start + e.dur >= ${t0})`) : [];
  const dts = frames.map((f) => f.dt).filter((d) => d > 0);
  const lays = frames.map((f) => f.lay);
  const out = {
    how,
    entered,
    ok,
    shownMs: r1(tShown - t0),
    drawnMs: watch.drawn ? r1(watch.drawn - watch.key) : null,
    paintedMs: watch.painted ? r1(watch.painted - watch.key) : null,
    rebuilt,
    ...callsOf(calls, watch),
    busyDraw: busyDrawOf(calls, watch, allGaps),
    frames: frames.length,
    dtP50: r1(pct(dts, 50)),
    dtP95: r1(pct(dts, 95)),
    dtMax: r1(Math.max(0, ...dts)),
    over: dts.filter((d) => d > 16.7 * 1.5).length,
    busyMax: r1(Math.max(0, ...gaps)),
    busyOver: gaps.filter((g) => g > 16.7).length,
    busyTop: [...gaps].sort((a, b) => b - a).slice(0, 4).map(r1),
    layMax: r1(Math.max(0, ...lays)),
    layP95: r1(pct(lays, 95)),
    loafMax: r1(Math.max(0, ...loaf.map((e) => e.dur))),
    loafStyleLayoutMax: r1(Math.max(0, ...loaf.map((e) => (e.styleLayout ? e.start + e.dur - e.styleLayout : 0)))),
    loafScriptMax: r1(Math.max(0, ...loaf.map((e) => e.scripts.reduce((s, x) => s + x.dur, 0)))),
    ...revealOf(reveal),
    loafTop: loaf
      .sort((a, b) => b.dur - a.dur)
      .slice(0, 2)
      .map((e) => ({ dur: r1(e.dur), styleLayout: r1(e.styleLayout ? e.start + e.dur - e.styleLayout : 0), scripts: e.scripts.slice(0, 3).map((s) => ({ ...s, dur: r1(s.dur), forced: r1(s.forced ?? 0) })) })),
  };
  if (!ok) out.why = await why();
  return out;
}

/**
 * An edit's calls to the Office workers until its cell drew it: whether the drawing engine opened the workbook again
 * (`opened`; null when it was not drawn), and the time from the last answer of the file's engine or IronCalc until the
 * cell drew it (`drawMs`: the drawing alone, what comes before it is the edit's own).
 */
function callsOf(calls, { key, drawn }) {
  if (!key || !drawn) return { opened: null, drawMs: null, calls: [] };
  const until = calls.filter((c) => c.at >= key && c.at <= drawn);
  const file = until.filter((c) => c.to !== "engine" && c.done && c.done <= drawn);
  return {
    opened: until.some((c) => c.to === "engine" && c.what === "open"),
    drawMs: file.length ? r1(drawn - Math.max(...file.map((c) => c.done))) : null,
    calls: until.map((c) => `${c.to}.${c.what} ${r1(c.at - key)}+${c.done ? r1(c.done - c.at) : "?"}`),
  };
}

/** An edit's longest main-thread block once the file's engine and IronCalc had answered: the drawing's, and what follows it. */
function busyDrawOf(calls, { key, drawn }, gaps) {
  if (!key || !drawn) return null;
  const file = calls.filter((c) => c.at >= key && c.to !== "engine" && c.done && c.done <= drawn);
  if (!file.length) return null;
  const from = Math.max(...file.map((c) => c.done));
  return r1(Math.max(0, ...gaps.filter((g) => g.at + g.g > from).map((g) => g.g)));
}

/**
 * The grid's focus and scroll calls in an edit's record (N1b): how many, how long in all (the style and layout each
 * forced), how many scrolled (scrollIntoView, or a focus without preventScroll, which scrolls as it focuses).
 */
function revealOf(calls = []) {
  return {
    revealCalls: calls.length,
    revealMs: r1(calls.reduce((s, c) => s + c.ms, 0)),
    revealScrolls: calls.filter((c) => c.name !== "focus" || !c.prevent).length,
  };
}

function summarizeEdits(xs) {
  const ok = xs.filter((x) => !x.error);
  const k = (f, q) => r1(pct(ok.map(f), q));
  const at = (key, q) => r1(pct(ok.map((x) => x[key]).filter((v) => v !== null), q));
  return {
    n: ok.length,
    failed: xs.length - ok.length,
    shown: xs.filter((x) => x.ok).length,
    shownP50: k((x) => x.shownMs, 50),
    drawnP50: at("drawnMs", 50),
    drawnP95: at("drawnMs", 95),
    paintedP50: at("paintedMs", 50),
    paintedP95: at("paintedMs", 95),
    rebuilt: ok.filter((x) => x.rebuilt).length,
    opened: ok.filter((x) => x.opened).length,
    drawP50: at("drawMs", 50),
    drawP95: at("drawMs", 95),
    dtP50: k((x) => x.dtP50, 50),
    dtP95: k((x) => x.dtP95, 95),
    dtMax: r1(Math.max(0, ...ok.map((x) => x.dtMax))),
    over: ok.reduce((s, x) => s + x.over, 0),
    busyP50: k((x) => x.busyMax, 50),
    busyP95: k((x) => x.busyMax, 95),
    busyMax: r1(Math.max(0, ...ok.map((x) => x.busyMax))),
    busyOver: ok.reduce((s, x) => s + x.busyOver, 0),
    entered: [...new Set(ok.map((x) => x.entered))].join("+"),
    framesTotal: ok.reduce((s, x) => s + x.frames, 0),
    layP50: k((x) => x.layMax, 50),
    layP95: k((x) => x.layMax, 95),
    loafMaxP95: k((x) => x.loafMax, 95),
    loafStyleLayoutP95: k((x) => x.loafStyleLayoutMax, 95),
    loafScriptP95: k((x) => x.loafScriptMax, 95),
    revealMsP50: k((x) => x.revealMs, 50),
    revealMsP95: k((x) => x.revealMs, 95),
    revealMsMax: r1(Math.max(0, ...ok.map((x) => x.revealMs ?? 0))),
    revealScrolls: ok.reduce((s, x) => s + (x.revealScrolls ?? 0), 0),
  };
}

/** Every DOM change from now on, tallied: attributes by name, nodes added and removed by what they are, text. */
const CENSUS_START = `(() => {
  const C = (window.__census = { attrs: {}, attrEls: {}, added: {}, removed: {}, text: 0, records: 0 });
  const d = (n) => n.nodeType === 3 ? '#text' : n.nodeType === 1 ? n.tagName.toLowerCase() + (n.classList.length ? '.' + n.classList[0] : '') : '#' + n.nodeType;
  const mo = (window.__censusMo = new MutationObserver((l) => {
    for (const m of l) {
      C.records++;
      if (m.type === 'attributes') { const k = d(m.target) + '@' + m.attributeName; C.attrs[k] = (C.attrs[k] || 0) + 1; }
      else if (m.type === 'characterData') C.text++;
      else { for (const n of m.addedNodes) C.added[d(n)] = (C.added[d(n)] || 0) + 1; for (const n of m.removedNodes) C.removed[d(n)] = (C.removed[d(n)] || 0) + 1; }
    }
  }));
  mo.observe(document.body, { subtree: true, childList: true, attributes: true, characterData: true });
  return true;
})()`;
const CENSUS_STOP = `(() => { window.__censusMo.takeRecords(); window.__censusMo.disconnect(); const C = window.__census; const top = (o) => Object.entries(o).sort((a, b) => b[1] - a[1]).slice(0, 16); return { records: C.records, text: C.text, attrs: top(C.attrs), added: top(C.added), removed: top(C.removed) }; })()`;

/**
 * The inline editor opened alone (F2 on a picked cell in view, the cell row 10 + i % 4, column 3) until the page is
 * still, then closed (Escape): its main-thread blocks, the grid's focus and scroll calls, the input's focus apart.
 */
async function editorOpen(p, i) {
  const sel = `${GRID} td[data-cell="${10 + (i % 4)}:3"]`;
  await p.run(`(document.querySelector(${J(sel)}).scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' }), true)`);
  const [x, y] = await p.run(`(() => { const b = document.querySelector(${J(sel)}).getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
  await p.page.mouse.click(x, y);
  await p.run(STILL);
  await p.run(REC_START);
  await p.run(BUSY_START);
  const t0 = await p.run(`performance.now()`);
  await p.page.keyboard.press("F2");
  await p.until(`!!document.querySelector(${J(sel + " input.dlv-cell-input")})`, 5000);
  await p.run(STILL);
  await sleep(100);
  const { gaps, reveal } = await p.run(REC_STOP);
  await p.page.keyboard.press("Escape");
  await p.until(`!document.querySelector(${J(sel + " input.dlv-cell-input")})`, 5000);
  await p.run(STILL);
  const g = gaps.filter((x) => x.at >= t0 - 1).map((x) => x.g);
  const input = reveal.filter((c) => c.name === "focus" && c.tag === "INPUT");
  return { busyMax: r1(Math.max(0, ...g)), busyTop: [...g].sort((a, b) => b - a).slice(0, 3).map(r1), inputFocusMs: r1(input.reduce((s, c) => s + c.ms, 0)), inputFocusScrolls: input.filter((c) => !c.prevent).length, ...revealOf(reveal) };
}

/** A selection's move alone (ArrowDown from a picked cell): its main-thread blocks and DOM changes. */
async function arrowMove(p, i) {
  const sel = `${GRID} td[data-cell="${10 + (i % 4)}:3"]`;
  await p.run(`(document.querySelector(${J(sel)}).scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' }), true)`);
  const [x, y] = await p.run(`(() => { const b = document.querySelector(${J(sel)}).getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
  await p.page.mouse.click(x, y);
  await p.run(STILL);
  await p.run(REC_START);
  await p.run(BUSY_START);
  const t0 = await p.run(`performance.now()`);
  await p.page.keyboard.press("ArrowDown");
  await p.run(STILL);
  await sleep(100);
  const { gaps, reveal } = await p.run(REC_STOP);
  const g = gaps.filter((x) => x.at >= t0 - 1).map((x) => x.g);
  return { busyMax: r1(Math.max(0, ...g)), busyTop: [...g].sort((a, b) => b - a).slice(0, 3).map(r1), ...revealOf(reveal) };
}

// ------------------------------------------------------------------------------------------------------------ the runs

async function bench(browser, view, demo, engine, report) {
  const p = await openPage(browser, view);
  try {
    await openFile(p, demo, true, demo.file[arg("book", "editable")]);
    const raw = await p.run(RAW(["cell-text", "cell-data", "own-box-text"], 24));
    const edits = { inline: [], bar: [] };
    for (const how of ["inline", "bar"]) {
      // One edit first, unrecorded: the editor's first open loads what it needs.
      try {
        await realEdit(p, how, 99, engine);
      } catch (e) {
        edits[how].push({ error: `warm: ${String(e?.message ?? e).slice(0, 200)}` });
      }
      for (let i = 0; i < EDITS; i++) {
        try {
          edits[how].push(await realEdit(p, how, i, engine));
        } catch (e) {
          edits[how].push({ error: String(e?.message ?? e).slice(0, 300) });
        }
      }
    }
    // What one commit and one move change in the page.
    const census = {};
    for (const how of ["inline", "bar"]) {
      try {
        await p.run(CENSUS_START);
        const one = await realEdit(p, how, 60, engine);
        census[how] = { busyMax: one.busyMax, ...(await p.run(CENSUS_STOP)) };
      } catch (e) {
        census[how] = { error: String(e?.message ?? e).slice(0, 200) };
      }
    }
    const opens = [];
    await editorOpen(p, 99).catch(() => undefined);
    for (let i = 0; i < EDITS; i++) opens.push(await editorOpen(p, i).catch((e) => ({ error: String(e?.message ?? e).slice(0, 160) })));
    const openOk = opens.filter((o) => !o.error);
    const open = { n: openOk.length, failed: opens.length - openOk.length, busyP50: r1(pct(openOk.map((o) => o.busyMax), 50)), busyMax: r1(Math.max(0, ...openOk.map((o) => o.busyMax))), inputFocusMsP50: r1(pct(openOk.map((o) => o.inputFocusMs), 50)), inputFocusMsP95: r1(pct(openOk.map((o) => o.inputFocusMs), 95)), inputFocusScrolls: openOk.reduce((s, o) => s + o.inputFocusScrolls, 0), revealMsP50: r1(pct(openOk.map((o) => o.revealMs), 50)), revealScrolls: openOk.reduce((s, o) => s + o.revealScrolls, 0) };
    console.log(`${LABEL} ${engine} ${view.id} open ${J(open)}`);
    for (const o of opens.filter((o) => o.error)) console.log(`${LABEL} ${engine} ${view.id} OPEN ERROR ${o.error}`);
    const moves = [];
    for (let i = 0; i < 6; i++) moves.push(await arrowMove(p, i).catch((e) => ({ error: String(e?.message ?? e).slice(0, 120) })));
    try {
      await p.run(CENSUS_START);
      await arrowMove(p, 9);
      census.move = await p.run(CENSUS_STOP);
    } catch (e) {
      census.move = { error: String(e?.message ?? e).slice(0, 200) };
    }
    const moveBusy = moves.filter((m) => !m.error).map((m) => m.busyMax);
    const moveOk = moves.filter((m) => !m.error);
    const move = { busyP50: r1(pct(moveBusy, 50)), busyMax: r1(Math.max(0, ...moveBusy)), revealMsP50: r1(pct(moveOk.map((m) => m.revealMs), 50)), revealMsMax: r1(Math.max(0, ...moveOk.map((m) => m.revealMs))), revealScrolls: moveOk.reduce((s, m) => s + m.revealScrolls, 0) };
    console.log(`${LABEL} ${engine} ${view.id} move ${J(move)}`);
    console.log(`${LABEL} ${engine} ${view.id} CENSUS ${J(census)}`);
    // Chromium: one more commit under the profiler and the tracer, for what its blocks hold.
    let profile = null;
    if (engine === "chromium") {
      try {
        const cdp = await p.ctx.newCDPSession(p.page);
        await cdp.send("Profiler.enable");
        await cdp.send("Profiler.setSamplingInterval", { interval: 100 });
        await cdp.send("Profiler.start");
        let one = null;
        const events = await traced(p, async () => (one = await realEdit(p, "inline", 50, engine)));
        const { profile: prof } = await cdp.send("Profiler.stop");
        await cdp.detach();
        profile = { edit: one, top: topSelf(prof), trace: commitTrace(events), restyled: restyled(events) };
        console.log(`${LABEL} ${engine} ${view.id} PROFILE ${J(profile)}`);
      } catch (e) {
        console.log(`${LABEL} ${engine} ${view.id} PROFILE ERROR ${String(e?.message ?? e).slice(0, 300)}`);
      }
    }
    const row = { label: LABEL, engine, view: view.id, raw, inline: summarizeEdits(edits.inline), bar: summarizeEdits(edits.bar), open, opens, move, census, edits, profile, errors: p.errors.slice(0, 5) };
    report.bench.push(row);
    // Each edit's drawing (`!`: the workbook opened again for it), and one edit's calls in full.
    for (const how of ["inline", "bar"]) {
      const drew = edits[how].filter((x) => !x.error);
      console.log(`${LABEL} ${engine} ${view.id} DRAW ${how} ${drew.map((x) => `${x.drawMs ?? "-"}${x.opened ? "!" : ""}/${x.drawnMs ?? "-"}`).join(" ")} CALLS ${drew.at(-1)?.calls.join(", ") ?? ""}`);
    }
    console.log(`${LABEL} ${engine} ${view.id} raw ${J(raw)}`);
    console.log(`${LABEL} ${engine} ${view.id} inline ${J(row.inline)}`);
    console.log(`${LABEL} ${engine} ${view.id} bar ${J(row.bar)}`);
    const worst = [...edits.inline, ...edits.bar].filter((x) => !x.error).sort((a, b) => b.dtMax - a.dtMax)[0];
    if (worst) console.log(`${LABEL} ${engine} ${view.id} worst ${J(worst)}`);
    for (const x of [...edits.inline, ...edits.bar].filter((x) => x.error)) console.log(`${LABEL} ${engine} ${view.id} EDIT ERROR ${x.error}`);
    for (const x of [...edits.inline, ...edits.bar].filter((x) => !x.error && !x.ok)) console.log(`${LABEL} ${engine} ${view.id} NOT SHOWN ${x.how} ${J(x.why)}`);
  } catch (e) {
    report.bench.push({ label: LABEL, engine, view: view.id, error: String(e?.message ?? e).slice(0, 500), errors: p.errors.slice(0, 5) });
    console.log(`${LABEL} ${engine} ${view.id}: ERROR ${e?.message ?? e}`);
  } finally {
    await p.ctx.close();
  }
}

/** What `pairs` compares of each edit: the drawing alone, the edit whole, and the main thread's longest blocks. */
const PAIRED = ["drawMs", "drawnMs", "shownMs", "busyDraw", "busyMax"];
/**
 * Two builds' edits by turns on one machine (`--against` the one, `--dist` the other), each in a browser and a demo of its
 * own, the same edit on both a few seconds apart and either first as often: what the machine does meanwhile (another
 * job's load, a clock that drops) falls on both. Each figure is the median of the pairs' own differences, with the pairs
 * in which the second build took less, and the two builds' medians beside it.
 */
async function pairs(pw, view, demos, engine, report) {
  const sides = [];
  try {
    for (const [label, demo] of Object.entries(demos)) {
      const browser = await launchFor(pw, engine, view);
      const side = { label, browser };
      sides.push(side);
      side.p = await openPage(browser, view);
      await openFile(side.p, demo, true, demo.file[arg("book", "editable")]);
    }
    for (const how of ["inline", "bar"]) {
      for (const s of sides) await realEdit(s.p, how, 99, engine);
      const got = [];
      for (let i = 0; i < EDITS; i++) {
        const pair = {};
        for (const s of i % 2 ? [...sides].reverse() : sides) pair[s.label] = await realEdit(s.p, how, i, engine).catch((e) => ({ error: String(e?.message ?? e).slice(0, 300) }));
        got.push(pair);
      }
      const both = got.filter((x) => Object.values(x).every((e) => !e.error && e.ok));
      const row = { engine, view: view.id, how, pairs: got.length, both: both.length, opened: {}, notShown: {} };
      for (const { label } of sides) {
        row.opened[label] = got.filter((x) => x[label].opened).length;
        row.notShown[label] = got.filter((x) => !x[label].error && !x[label].ok).length;
        for (const x of got) if (x[label].error) console.log(`${label} ${engine} ${view.id} EDIT ERROR ${x[label].error}`);
      }
      for (const k of PAIRED) {
        const of = both.filter((x) => x.before[k] !== null && x.after[k] !== null);
        const diff = of.map((x) => x.after[k] - x.before[k]);
        row[k] = { before: r1(pct(of.map((x) => x.before[k]), 50)), after: r1(pct(of.map((x) => x.after[k]), 50)), diff: r1(pct(diff, 50)), less: `${diff.filter((d) => d < 0).length}/${diff.length}` };
      }
      report.bench.push({ ...row, edits: got });
      console.log(`PAIR ${arg("book", "editable")} ${J(row)}`);
      console.log(`EACH ${engine} ${view.id} ${how} ${both.map((x) => PAIRED.map((k) => `${x.before[k]}>${x.after[k]}`).join(",")).join(" ")}`);
    }
  } catch (e) {
    report.bench.push({ engine, view: view.id, error: String(e?.message ?? e).slice(0, 500) });
    console.log(`PAIR ${engine} ${view.id}: ERROR ${e?.message ?? e}`);
  } finally {
    for (const s of sides) await s.browser.close();
  }
}

/** The grid as its cells say it: every cell's attributes (but `style`'s order) and words, and the row and column heads'. */
const GRID_DOM = `(() => {
  const g = document.querySelector(${J(GRID)});
  if (!g) return null;
  const out = [];
  for (const e of g.querySelectorAll('th, td')) {
    const a = [...e.attributes].map((x) => x.name + '=' + (x.name === 'class' ? x.value.split(/\\s+/).filter(Boolean).sort().join(' ') : x.value)).sort().join(' ');
    const inner = [...e.querySelectorAll('*')].map((k) => k.tagName.toLowerCase() + '.' + [...k.classList].sort().join('.')).join(',');
    out.push(e.tagName + '|' + a + '|' + (e.textContent || '').trim() + '|' + inner);
  }
  return out;
})()`;

/**
 * The same steps on a build, the grid read after each: picked, moved, a range stretched, typed into, committed, moved
 * on, the bar committed. Two builds whose readings match draw the same grid at every step.
 */
async function domSteps(browser, view, demo, engine, report) {
  const p = await openPage(browser, view);
  const steps = {};
  const settle = async () => { await p.run(STILL); await sleep(200); };
  const click = async (sel, opts = {}) => {
    const [x, y] = await p.run(`(() => { const e = document.querySelector(${J(sel)}); e.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' }); const b = e.getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
    if (opts.dbl) await p.page.mouse.dblclick(x, y);
    else if (opts.shift) { await p.page.keyboard.down("Shift"); await p.page.mouse.click(x, y); await p.page.keyboard.up("Shift"); }
    else await p.page.mouse.click(x, y);
  };
  const td = (r, c) => `${GRID} td[data-cell="${r}:${c}"]`;
  try {
    await openFile(p, demo, true);
    steps.rest = await p.run(GRID_DOM);
    await click(td(3, 2)); await settle(); steps.picked = await p.run(GRID_DOM);
    await p.page.keyboard.press("ArrowDown"); await settle(); steps.moved = await p.run(GRID_DOM);
    await click(td(7, 5), { shift: true }); await settle(); steps.stretched = await p.run(GRID_DOM);
    await click(td(5, 2), { dbl: true }); await p.until(`!!document.querySelector(${J(td(5, 2) + " input.dlv-cell-input")})`, 5000); await settle(); steps.editing = await p.run(GRID_DOM);
    await p.page.keyboard.press("Control+A"); await p.page.keyboard.type("4321"); await p.page.keyboard.press("Enter");
    await p.until(`document.querySelector(${J(td(5, 2) + " .dlv-cell-v")})?.textContent?.includes('4321')`, 8000); await settle(); steps.committed = await p.run(GRID_DOM);
    await p.page.keyboard.press("ArrowRight"); await settle(); steps.right = await p.run(GRID_DOM);
    await click(".dlp .dlv-formula input.dlv-input"); await p.page.keyboard.press("Control+A"); await p.page.keyboard.type("=1+2"); await p.page.keyboard.press("Enter");
    await p.until(`document.querySelector(${J(td(6, 3) + " .dlv-cell-v")})?.textContent?.trim() === '3'`, 8000); await settle(); steps.bar = await p.run(GRID_DOM);
    await p.page.keyboard.press("Escape"); await settle(); steps.escaped = await p.run(GRID_DOM);
  } catch (e) {
    steps.error = String(e?.message ?? e).slice(0, 400);
  } finally {
    await p.ctx.close();
  }
  report.dom.push({ label: LABEL, engine, view: view.id, steps });
  console.log(`${LABEL} ${engine} ${view.id} DOM ${Object.entries(steps).map(([k, v]) => `${k}:${Array.isArray(v) ? v.length : v}`).join(" ")}`);
}

/**
 * Of cell `c`: 1 at its left end, middle and right end where it shows from top to bottom, 0 where anything lies over it (a
 * head, a frozen pane, the scroller's edge). One larger than the room the heads and the panes leave: `start` where its
 * start shows, else `under`.
 */
const IS_CLEAR = `((c) => {
  if (!c) return null;
  const w = c.closest('.dlv-grid-wrap'), r = w.getBoundingClientRect(), b = c.getBoundingClientRect();
  const hit = (x, ys) => ys.every((y) => c.contains(${UNDER}(x, y)));
  // The room: past the corner, and past the last frozen column's and row's own heads.
  const past = (side, axis) => Math.max(...[...w.querySelectorAll('.dlv-corner, thead th[data-col], tbody tr>th')].filter((e) => e.matches('.dlv-corner') || (getComputedStyle(e)[axis] !== 'auto' && (axis === 'left' ? e.matches('thead th') : e.matches('tbody th')))).map((e) => e.getBoundingClientRect()[side]));
  const room = [Math.min(r.left + w.clientLeft + w.clientWidth, innerWidth) - past('right', 'left'), Math.min(r.top + w.clientTop + w.clientHeight, innerHeight) - past('bottom', 'top')];
  const stuck = getComputedStyle(c).position === 'sticky';
  if (!stuck && (b.width > room[0] + 0.5 || b.height > room[1] + 0.5)) return hit(b.left + Math.min(6, room[0] / 2), [b.top + 3, b.top + Math.min(b.height, room[1]) / 2]) ? 'start' : 'under';
  return [b.left + 3, b.left + b.width / 2, b.right - 3].map((x) => (hit(x, [b.top + 3, b.top + b.height / 2, b.bottom - 3]) ? 1 : 0)).join('');
})`;

/**
 * Where the grid sits after each move that may carry its active cell out of view (N1b): the active cell, the focus,
 * the scroller's and the window's scroll, whether the cell shows whole in the scroller (`inView`), and whether it shows
 * clear of what lies over the grid, the heads and the frozen panes, which `inView` does not count (`clear`). Read after
 * the move has settled, so two builds that scroll at different moments but to the same place read the same; `misses`
 * counts the moves along a run of keys after which the active cell was not in view, or not clear. `root`: the workbook
 * read, beside its thread or Expanded.
 */
const REVEAL_READ = (root = ".dlp") => `(() => {
  const root = document.querySelector(${J(root)});
  const w = root.querySelector('.dlv-grid-wrap');
  const a = document.activeElement;
  const cell = a && a.closest ? a.closest('td[data-cell]') : null;
  const tab = root.querySelector('.dlv-grid td[tabindex="0"]');
  const el = cell || tab;
  const r = w.getBoundingClientRect();
  const port = { top: r.top + w.clientTop, left: r.left + w.clientLeft, bottom: r.top + w.clientTop + w.clientHeight, right: r.left + w.clientLeft + w.clientWidth };
  const b = el ? el.getBoundingClientRect() : null;
  const inView = !!b && b.top >= port.top - 1 && b.left >= port.left - 1 && b.bottom <= port.bottom + 1 && b.right <= port.right + 1 && b.bottom <= innerHeight + 1 && b.right <= innerWidth + 1 && b.top >= -1 && b.left >= -1;
  const R = (x) => Math.round(x);
  const why = inView || !b ? null : 'cell ' + [b.top, b.bottom, b.left, b.right].map(R).join(',') + ' port ' + [port.top, port.bottom, port.left, port.right].map(R).join(',') + ' window ' + innerWidth + 'x' + innerHeight;
  return { at: root.querySelector('.dlv-formula .dlv-formula-at')?.textContent ?? null, focus: cell ? cell.dataset.cell : null, active: tab ? tab.dataset.cell : null, scroll: Math.round(w.scrollTop) + ',' + Math.round(w.scrollLeft), win: Math.round(scrollX) + ',' + Math.round(scrollY), inView, clear: ${IS_CLEAR}(el), why };
})()`;
/** A reading's word that says something lies over what it was read of, or that nothing was there. */
const covered = (w) => /^clear=/.test(w) && w !== "clear=111" && w !== "clear=start";
const revealWords = (x, misses) => [`at=${x.at}`, `focus=${x.focus}`, `active=${x.active}`, `scroll=${x.scroll}`, `win=${x.win}`, `inView=${x.inView}`, `clear=${x.clear}`, ...(x.why ? [`why=${x.why}`] : []), ...(misses === undefined ? [] : [`misses=${misses}`])];
/** The last row (in column `c`) or column (in row `r`) drawn whole inside the grid's scroller. */
const LAST_WHOLE = (axis, at) => `(() => {
  const w = document.querySelector('.dlp .dlv-grid-wrap');
  const r = w.getBoundingClientRect();
  const bottom = r.top + w.clientTop + w.clientHeight, right = r.left + w.clientLeft + w.clientWidth;
  let best = -1;
  for (const td of document.querySelectorAll('.dlp .dlv-grid td[data-cell]')) {
    const [rr, cc] = td.dataset.cell.split(':').map(Number);
    const b = td.getBoundingClientRect();
    if (${J(axis)} === 'row' && cc === ${at} && b.bottom <= bottom - 30 && b.top >= r.top) best = Math.max(best, rr);
    if (${J(axis)} === 'col' && rr === ${at} && b.right <= right - 30 && b.left >= r.left) best = Math.max(best, cc);
  }
  return best;
})()`;

/**
 * `key` pressed `n` times on page `p`, each move settled and read: how many left the active cell out of view or under a
 * head or a pane (and which: `missed`), and the scroller's scroll after each (`path`, compared between builds). With `trace`, the grid's focus and scroll calls of
 * each press are logged too (never compared: a build that skips a call in view makes fewer).
 */
async function keyRun(p, key, n, trace = "", root = ".dlp") {
  const missed = [];
  const path = [];
  const calls = [];
  for (let i = 0; i < n; i++) {
    if (trace) await p.run(`(window.__reveal.calls = [], window.__reveal.on = true, true)`);
    await p.page.keyboard.press(key);
    await p.run(`new Promise((d) => requestAnimationFrame(() => requestAnimationFrame(d)))`);
    await sleep(60);
    const x = await p.run(REVEAL_READ(root));
    if (!(x.inView || x.clear === "start") || covered(`clear=${x.clear}`)) missed.push(`${x.active}@${x.scroll.replace(",", "/")}:${x.clear}`);
    path.push(x.scroll.replace(",", "/"));
    if (trace) calls.push(`${x.active}@${x.scroll}:` + (await p.run(`(window.__reveal.on = false, window.__reveal.calls.map((c) => c.name === 'focus' ? (c.prevent ? 'fp' : 'f') : c.name === 'scrollIntoView' ? 's' : 'n').join('+'))`)));
  }
  await p.run(STILL);
  if (trace) console.log(`${LABEL} REVEAL_TRACE ${trace} ${calls.join(" ")}`);
  return [...revealWords(await p.run(REVEAL_READ(root)), missed.length), ...(missed.length ? [`missed=${missed.join(" ")}`] : []), `path=${path.join(" ")}`];
}

/** `IS_CLEAR` of the open editor's cell, or, with none open, of `sel`. */
const CLEAR = (sel) => `${IS_CLEAR}(document.querySelector('input.dlv-cell-input')?.closest('td') ?? document.querySelector(${J(sel)}))`;
/** The grid scrolled so that cell `sel` lies under the heads (and any panes), 4px into the scroller's own top left. */
const SCROLL_UNDER = (sel) => `(() => { const w = document.querySelector('.dlp .dlv-grid-wrap'); const r = w.getBoundingClientRect(), b = document.querySelector(${J(sel)}).getBoundingClientRect(); w.scrollBy(b.left - r.left - 4, b.top - r.top - 4); return true; })()`;
const SCROLL_FAR = `(() => { const w = document.querySelector('.dlp .dlv-grid-wrap'); w.scrollTo(w.scrollWidth, w.scrollHeight); return true; })()`;

/**
 * Where the grid's scroller is put before a step: `foot`, cell `sel`'s middle on the bottom and
 * right edges; `head`, its middle under the edges of the column and row heads. Cut off, never out of view.
 */
const PLACE = (sel, where) => `(() => {
  const w = document.querySelector('.dlp .dlv-grid-wrap');
  const r = w.getBoundingClientRect(), b = document.querySelector(${J(sel)}).getBoundingClientRect(), k = w.querySelector('.dlv-corner').getBoundingClientRect();
  const x = b.left + b.width / 2, y = b.top + b.height / 2;
  if (${J(where)} === 'foot') w.scrollBy(x - (r.left + w.clientLeft + w.clientWidth), y - (r.top + w.clientTop + w.clientHeight));
  else w.scrollBy(x - k.right, y - k.bottom);
  return true;
})()`;

/**
 * The inline editor opened with F2 on cell `sel`, picked by `pick`, once the grid has been scrolled (`away`: to its far
 * corner): read with the editor open (where its input's focus left the grid), then closed with Escape.
 * `atOnce`: no wait between the pick, the scroll and F2: the scroll's event may then come only once the editor has asked
 * to be shown, and the pick's own reveal be read but not told.
 */
async function editAway(p, sel, pick, shot = "", away = SCROLL_FAR, atOnce = false) {
  await pick();
  if (!atOnce) await p.run(STILL);
  await p.run(away);
  if (!atOnce) {
    await p.run(`new Promise((d) => requestAnimationFrame(() => requestAnimationFrame(d)))`);
    await sleep(60);
  }
  await p.page.keyboard.press("F2");
  const opened = await p.until(`!!document.querySelector(${J(sel + " input.dlv-cell-input")})`, 5000).then(() => true, () => false);
  if (!opened) return [...revealWords(await p.run(REVEAL_READ())), `editor=not opened`, `editingAt=${await p.run(`document.querySelector('.dlp .dlv-cell-input')?.closest('td')?.dataset.cell ?? null`)}`];
  await p.run(`new Promise((d) => requestAnimationFrame(() => requestAnimationFrame(d)))`);
  await sleep(60);
  const open = revealWords(await p.run(REVEAL_READ()));
  if (SHOTS && shot) await p.page.screenshot({ path: join(resolve(SHOTS), `${shot}-${LABEL}.png`) }).catch(() => undefined);
  await p.page.keyboard.press("Escape");
  await p.until(`!document.querySelector(${J(sel + " input.dlv-cell-input")})`, 5000);
  await p.run(STILL);
  return open;
}

/** `label` chosen in the sheet's View menu, from its menu bar or, where there is no room for one, its Menus button. */
async function viewMenu(p, label) {
  const at = (sel, words) => `(() => { const e = [...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length && (x.querySelector('.dlv-mi-t') ?? x).textContent.trim() === ${J(words)}); if (!e) return null; e.scrollIntoView({ block: 'nearest' }); const b = e.getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`;
  const press = async (sel, words) => p.page.mouse.click(...(await p.until(at(sel, words), 5000)));
  if (await p.run(at(".dlp .dlv-mb-t", "View"))) await press(".dlp .dlv-mb-t", "View");
  else {
    await p.page.click(".dlp .dlv-mb-compact");
    await press("[role=menu] [role^=menuitem]", "View");
  }
  await p.run(STILL);
  await press("[role=menu] [role^=menuitem]", label);
  await p.until(`!document.querySelector('[role=menu]')`, 5000);
}

/**
 * What draws the grid at another size under a reveal: the browser moves the scroller to fit (to the end of a sheet that
 * got shorter; WebKit, on any zoom, to keep what it showed in place), and says so with a scroll event no one made. The
 * active cell shows after each all the same, `TIMES` over: whether it does may hang on the frame.
 */
const TIMES = 3;
async function resizedSteps(browser, view, demo, steps) {
  const p = await openPage(browser, view);
  const td = (r, c) => `${GRID} td[data-cell="${r}:${c}"]`;
  const settle = async () => { await p.run(STILL); await p.run(`new Promise((d) => requestAnimationFrame(() => requestAnimationFrame(d)))`); await sleep(100); };
  const read = async (sel) => [...revealWords(await p.run(REVEAL_READ())), `clear=${await p.run(CLEAR(sel))}`];
  const to = async (y) => { await p.run(`(document.querySelector('.dlp .dlv-grid-wrap').scrollTo(0, ${y}), true)`); await settle(); };
  const pick = async (sel) => {
    const [x, y] = await p.run(`(() => { const e = document.querySelector(${J(sel)}); e.scrollIntoView({ block: 'center', inline: 'nearest', behavior: 'instant' }); const b = e.getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
    await p.page.mouse.click(x, y);
    await settle();
  };
  const tab = async (name) => {
    await p.run(`([...document.querySelectorAll('.dlp .dlv-tab')].find((t) => t.textContent.trim() === ${J(name)}).click(), true)`);
    await p.until(`document.querySelector('.dlp .dlv-tab[aria-selected=true]')?.textContent.trim() === ${J(name)} && document.querySelector(${J(td(3, 0))})?.textContent.startsWith(${J(name === "Long" ? "Entry" : "Total")})`, 8000);
    await settle();
  };
  try {
    await openFile(p, demo, true, demo.file.tall);
    for (const [from, out] of [[100, 75], [150, 75], [75, 125]]) {
      for (const [where, y] of [["end", 1e6], ["middle", 1500]]) {
        for (let i = 0; i < TIMES; i++) {
          await viewMenu(p, `${from}%`);
          await settle();
          await pick(td(2, 1));
          await to(y);
          await viewMenu(p, `${out}%`);
          await settle();
          steps[`zoom-${from}-${out}-${where}-${i + 1}`] = await read(td(2, 1));
        }
      }
    }
    await viewMenu(p, "100%");
    for (let i = 0; i < TIMES; i++) {
      await tab("Long");
      await to(1e6);
      await p.run(`(() => { const i = document.querySelector('.dlp input[aria-label="Find in sheet"]'); i.focus({ preventScroll: true }); i.value = 'Total 5'; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
      await p.page.keyboard.press("Enter");
      await p.until(`document.querySelector('.dlp .dlv-tab[aria-selected=true]')?.textContent.trim() === 'Short' && document.querySelector('.dlp .dlv-formula .dlv-formula-at')?.textContent === 'A5'`, 8000);
      await settle();
      steps[`find-sheet-${i + 1}`] = await read(td(4, 0));
    }
  } catch (e) {
    steps["resized-error"] = [String(e?.message ?? e).slice(0, 300)];
  } finally {
    await p.ctx.close();
  }
}

/**
 * Off-screen moves, read on a build (N1b): arrows past the bottom and right folds and back past the top and left,
 * an Enter and a Tab commit from the last cell in view, the formula bar's Enter with the cell scrolled away, the inline
 * editor opened (F2) on a cell scrolled away (its input's focus brings it back) or cut off, Find's jump, and arrows
 * across frozen panes' edges (a workbook frozen at C3 in the file itself) then an editor opened on a frozen cell and on
 * one past the panes, each scrolled away; then what draws the grid at another size (`resizedSteps`). In view after every
 * move, and (with sheet-cell-edit-dom-diff.mjs) the same scroll as the build before.
 */
async function revealSteps(browser, view, demo, engine, report) {
  const p = await openPage(browser, view);
  const steps = {};
  const settle = async () => { await p.run(`new Promise((d) => requestAnimationFrame(() => requestAnimationFrame(d)))`); await sleep(60); };
  const read = async (misses) => revealWords(await p.run(REVEAL_READ()), misses);
  const td = (r, c) => `${GRID} td[data-cell="${r}:${c}"]`;
  const click = async (sel, opts = {}) => {
    const [x, y] = await p.run(`(() => { const e = document.querySelector(${J(sel)}); e.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' }); const b = e.getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
    if (opts.dbl) await p.page.mouse.dblclick(x, y);
    else await p.page.mouse.click(x, y);
  };
  /** `key` pressed `n` times, each move settled and read: how many left the active cell out of view. */
  const run = (key, n) => keyRun(p, key, n);
  const commitFrom = async (r, c, value, key) => {
    await click(td(r, c), { dbl: true });
    await p.until(`!!document.querySelector(${J(td(r, c) + " input.dlv-cell-input")})`, 5000);
    await p.page.keyboard.press("Control+A");
    await p.page.keyboard.type(value);
    await p.page.keyboard.press(key);
    await p.until(`document.querySelector(${J(td(r, c) + " .dlv-cell-v")})?.textContent?.includes(${J(value)})`, 8000);
    await p.run(STILL);
    await settle();
    return read();
  };
  try {
    await openFile(p, demo, true);
    await click(td(1, 1));
    await p.run(STILL);
    steps.start = await read();
    steps["down-fold"] = await run("ArrowDown", 44);
    steps["right-fold"] = await run("ArrowRight", 20);
    steps["up-fold"] = await run("ArrowUp", 44);
    steps["left-fold"] = await run("ArrowLeft", 20);
    // An Enter from the last row in view, and a Tab from the last column in view: the next cell is past the fold.
    await p.run(`(document.querySelector('.dlp .dlv-grid-wrap').scrollTo(0, 0), true)`);
    await settle();
    const lastRow = await p.run(LAST_WHOLE("row", 2));
    steps["enter-fold"] = lastRow >= 0 ? await commitFrom(lastRow, 2, "2468", "Enter") : ["no row in view"];
    await p.run(`(document.querySelector('.dlp .dlv-grid-wrap').scrollTo(0, 0), true)`);
    await settle();
    const lastCol = await p.run(LAST_WHOLE("col", 3));
    steps["tab-fold"] = lastCol >= 0 ? await commitFrom(3, lastCol, "1357", "Tab") : ["no column in view"];
    // The formula bar's Enter with its cell scrolled out of view: the focus goes back to the cell, which shows.
    await p.run(`(document.querySelector('.dlp .dlv-grid-wrap').scrollTo(0, 0), true)`);
    await settle();
    await click(td(2, 2));
    await p.run(STILL);
    await p.run(`(() => { const w = document.querySelector('.dlp .dlv-grid-wrap'); w.scrollTo(w.scrollWidth, w.scrollHeight); return true; })()`);
    await settle();
    await p.page.click(".dlp .dlv-formula input.dlv-input");
    await p.page.keyboard.press("Control+A");
    await p.page.keyboard.type("=2+5");
    await p.page.keyboard.press("Enter");
    await p.until(`document.querySelector(${J(td(2, 2) + " .dlv-cell-v")})?.textContent?.trim() === '7'`, 8000);
    await p.run(STILL);
    await settle();
    steps["bar-away"] = await read();
    // The inline editor opened (F2) on its cell scrolled out of view: the input's focus brings the cell back.
    steps["inline-away"] = await editAway(p, td(4, 3), () => click(td(4, 3)), `${engine}-${view.id}-inline-away`);
    // And on its cell scrolled under the heads: in view to the browser, seen by no one.
    steps["inline-under"] = await editAway(p, td(9, 4), () => click(td(9, 4)), `${engine}-${view.id}-inline-under`, SCROLL_UNDER(td(9, 4)));
    // On a cell cut off: by the bottom and right folds, then by the column and row heads.
    // Picked from the sheet's start: a cell scrolled up to lies under the column heads, which would take the click.
    const fromStart = async (sel) => {
      await p.run(`(document.querySelector('.dlp .dlv-grid-wrap').scrollTo(0, 0), true)`);
      await settle();
      await click(sel);
    };
    steps["inline-foot"] = await editAway(p, td(30, 12), () => fromStart(td(30, 12)), "", PLACE(td(30, 12), "foot"));
    steps["inline-head"] = await editAway(p, td(4, 3), () => fromStart(td(4, 3)), "", PLACE(td(4, 3), "head"));
    // Opened on a cell cut off and closed again (Escape) at once: within the frame it opened in, and in the next.
    for (const [name, wait] of [["closed-task", "setTimeout(d, 0)"], ["closed-frame", "requestAnimationFrame(d)"]]) {
      await fromStart(td(30, 12));
      await p.run(PLACE(td(30, 12), "foot"));
      await settle();
      await p.run(`(async () => {
        const key = (k) => document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }));
        const typing = () => document.activeElement.matches('input.dlv-cell-input');
        key('F2');
        for (let i = 0; i < 100 && !typing(); i++) await Promise.resolve();
        if (!typing()) throw new Error('no editor to close');
        await new Promise((d) => ${wait});
        key('Escape');
        return true;
      })()`);
      await p.run(STILL);
      await settle();
      steps[name] = await read();
    }
    // Find's jump to a row past the fold.
    await p.run(`(document.querySelector('.dlp .dlv-grid-wrap').scrollTo(0, 0), true)`);
    await settle();
    const find = await p.run(`(() => { const i = document.querySelector('.dlp input[aria-label="Find in sheet"]'); if (!i || !i.getClientRects().length) return false; i.focus({ preventScroll: true }); i.value = 'Line 37'; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    if (find) {
      await p.page.keyboard.press("Enter");
      await p.until(`document.querySelector('.dlp .dlv-formula .dlv-formula-at')?.textContent === 'A38'`, 8000).catch(() => undefined);
      await p.run(STILL);
      await settle();
      steps["find-jump"] = await read();
    } else steps["find-jump"] = ["find not shown"];
  } catch (e) {
    steps.error = String(e?.message ?? e).slice(0, 400);
  } finally {
    await p.ctx.close();
  }
  // Frozen panes (the file's own: two rows and two columns): arrows past the folds and back across the panes' edges.
  const f = await openPage(browser, view);
  try {
    await openFile(f, demo, true, demo.file.frozen);
    const stuck = await f.until(STUCK(".dlp"), 15_000).then(() => true, () => false);
    if (!stuck) steps["frozen-down"] = ["the file's panes never stuck"];
    else {
      const fclick = async (sel) => {
        const [x, y] = await f.run(`(() => { const e = document.querySelector(${J(sel)}); const b = e.getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
        await f.page.mouse.click(x, y);
      };
      await fclick(td(2, 2));
      await f.run(STILL);
      const frun = (key, n) => keyRun(f, key, n, `${engine} ${view.id} frozen ${key}`);
      steps["frozen-down"] = await frun("ArrowDown", 40);
      steps["frozen-right"] = await frun("ArrowRight", 18);
      steps["frozen-up"] = await frun("ArrowUp", 40);
      steps["frozen-left"] = await frun("ArrowLeft", 18);
      await frozenWays(f, steps, "frozen-");
      // An editor opened on a frozen cell (its pane stuck) and on one past the panes, each with the grid scrolled away.
      // Picked with the keys from A1 (where frozen-left ends), the way a person moves: B2 in the panes, then D5 past them.
      const keys = async (...ks) => {
        for (const k of ks) await f.page.keyboard.press(k);
        await f.run(STILL);
      };
      steps["frozen-inline"] = await editAway(f, td(1, 1), () => keys("ArrowDown", "ArrowRight"), `${engine}-${view.id}-frozen-inline`);
      steps["frozen-inline-away"] = await editAway(f, td(4, 3), () => keys("ArrowDown", "ArrowDown", "ArrowDown", "ArrowRight", "ArrowRight"), `${engine}-${view.id}-frozen-inline-away`);
      // Frozen one way only, scrolled away the other: B5 in a frozen column, D2 in a frozen row.
      steps["frozen-col-away"] = await editAway(f, td(4, 1), () => keys("ArrowLeft", "ArrowLeft"));
      steps["frozen-row-away"] = await editAway(f, td(1, 3), () => keys("ArrowUp", "ArrowUp", "ArrowUp", "ArrowRight", "ArrowRight"));
      // Each step starts where the one before ends: from D2, E10 put under the panes.
      steps["frozen-inline-under"] = await editAway(f, td(9, 4), () => keys(...Array(8).fill("ArrowDown"), "ArrowRight"), `${engine}-${view.id}-frozen-inline-under`, SCROLL_UNDER(td(9, 4)));
      // F2 right after the scroll, E10 still picked: whether its event comes after F2 is chance (about 1 in 2), so 10 times.
      // Then as often with E10 clicked first, F2 following that too (rarer still: 1 in 40 missed, before it was fixed).
      for (let i = 1; i <= 10; i++) steps[`frozen-inline-at-once-${i}`] = await editAway(f, td(9, 4), async () => {}, "", SCROLL_UNDER(td(9, 4)), true);
      for (let i = 1; i <= 10; i++) steps[`frozen-inline-click-at-once-${i}`] = await editAway(f, td(9, 4), () => fclick(td(9, 4)), "", SCROLL_UNDER(td(9, 4)), true);
      // A zoom, a cell past the panes the active one: it shows past them, not only past the heads.
      await keys("ArrowUp");
      await f.run(SCROLL_FAR);
      await f.run(STILL);
      await viewMenu(f, "75%");
      await f.run(STILL);
      await sleep(100);
      steps["frozen-zoom"] = [...revealWords(await f.run(REVEAL_READ())), `clear=${await f.run(CLEAR(td(8, 4)))}`];
    }
  } catch (e) {
    steps["frozen-error"] = [String(e?.message ?? e).slice(0, 300)];
  } finally {
    await f.ctx.close();
  }
  await resizedSteps(browser, view, demo, steps);
  await everywhere(browser, view, demo, SCHEME, steps);
  revealDone(view, engine, report, steps);
}

/**
 * From A1 of a workbook with two rows and two columns frozen, back to it: along a frozen row and back, the cells coming
 * back from under the frozen columns, then down a frozen column and back, from under the frozen rows.
 */
async function frozenWays(p, steps, prefix, root = ".dlp") {
  for (const [name, key, n] of [["row-right", "ArrowRight", 17], ["row-left", "ArrowLeft", 17], ["col-down", "ArrowDown", 39], ["col-up", "ArrowUp", 39]]) steps[`${prefix}${name}`] = await keyRun(p, key, n, "", root);
}

/** A view's reveal steps, reported: a step that failed is a miss, and one that threw fails the run, strict or not. */
function revealDone(view, engine, report, steps) {
  report.dom.push({ label: LABEL, engine, view: `${view.id}/reveal`, steps });
  // A step never read (the frozen panes' steps threw, the panes never stuck, an editor never opened) is a miss too.
  const threw = (k) => /(^|-)error$/.test(k);
  const bad = Object.entries(steps).filter(([k, v]) => failed(v) || threw(k));
  const missed = bad.length > 0;
  if (Object.keys(steps).some(threw)) report.revealThrew = (report.revealThrew ?? 0) + 1;
  console.log(`${LABEL} ${engine} ${view.id} REVEAL_FAILED ${bad.length} of ${Object.keys(steps).length} ${J(Object.fromEntries(bad))}`);
  console.log(`${LABEL} ${engine} ${view.id} REVEAL ${missed ? "MISSED" : "IN VIEW"} ${J(steps)}`);
  if (missed) report.revealMissed = (report.revealMissed ?? 0) + 1;
}

/**
 * The arrows across every fold and back on the workbook Expanded, as a tablet or a phone opens it (with a keyboard): a
 * sheet with no panes, then one with two rows and two columns frozen; on the phone, both again at 150% zoom. At the far
 * edge WebKit moves the grid of itself there (the fill handle's touch area reaches past the table's end), and at 150% as
 * row 1 is reached (#57379 M1). Then `everywhere`.
 */
async function revealExpanded(browser, view, demo, engine, report) {
  const steps = {};
  for (const pct of view.id === "phone" ? [100, 150] : [100]) {
    for (const [name, which] of [["", demo.file.editable], ["frozen-", demo.file.frozen]]) {
      const at = `${pct === 100 ? "" : `zoom${pct}-`}${name}`;
      const p = await openPage(browser, view);
      try {
        await openExpanded(p, demo, "dark", which);
        if (which === demo.file.frozen) await p.until(STUCK(EXPANDED), 15_000);
        if (pct !== 100) await zoomTo(p, pct);
        const [x, y] = await p.run(`(() => { const b = document.querySelector(${J(`${EXPANDED} .dlv-grid td[data-cell="0:0"]`)}).getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
        await p.page.mouse.click(x, y);
        await p.run(STILL);
        for (const [step, key, n] of [["down-first", "ArrowDown", 20], ["up-first", "ArrowUp", 20], ["down-fold", "ArrowDown", 44], ["right-fold", "ArrowRight", 20], ["up-fold", "ArrowUp", 44], ["left-fold", "ArrowLeft", 20]]) steps[at + step] = await keyRun(p, key, n, "", EXPANDED);
        if (which === demo.file.frozen) await frozenWays(p, steps, at, EXPANDED);
        if (p.errors.length) throw new Error(p.errors[0]);
      } catch (e) {
        steps[`${at}error`] = [String(e?.message ?? e).slice(0, 300)];
      } finally {
        await p.ctx.close();
      }
    }
  }
  await everywhere(browser, view, demo, SCHEME, steps);
  revealDone(view, engine, report, steps);
}
async function revealSome(browser, view, demo, engine, report) {
  const steps = {};
  await everywhere(browser, view, demo, SCHEME, steps);
  if (!Object.keys(steps).length) throw new Error(`no such steps: ${STEPS}`);
  revealDone(view, engine, report, steps);
}
/** Whether the frozen panes of `root`'s workbook stick yet. */
const STUCK = (root) => `[...document.querySelectorAll(${J(`${root} .dlv-grid-wrap style`)})].some((s) => s.textContent.includes('position:sticky;top:'))`;

/** The workbook Expanded (a narrow screen's way: its own page, not beside the thread), once it may be edited. */
const EXPANDED = "section.dlv:not([data-placement=inline])";
async function openExpanded(p, demo, scheme, which = demo.file.editable) {
  await p.page.goto(`http://127.0.0.1:${demo.port}/?mode=${scheme === "light" ? "paper" : "ink"}`, { timeout: 120_000 });
  await p.until(`typeof __pill !== 'undefined' && !!document.querySelector('.app.r27')`, 60_000);
  await p.run(`(__pill.go({ project: ${J(demo.file.project)}, screen: { kind: "deliverable", id: ${J(which)} } }), true)`);
  await p.until(`!!document.querySelector(${J(`${EXPANDED} .dlv-grid tr[data-r="3"]>td`)})`, 90_000);
  await p.run(STILL);
  const ready = await p.until(`(() => { const b = document.querySelector(${J(`${EXPANDED} .dlv-formula input.dlv-input`)}); return !!b && !b.readOnly && !document.querySelector(${J(`${EXPANDED} .dlv-view-only`)}); })()`, 45_000).then(() => true, () => false);
  if (!ready) throw new Error("the Expanded workbook never became editable");
  await p.run(STILL);
  await sleep(600);
}

// ------------------------------------------------------------------------------------------- everywhere: on each screen

/** What a step does in the page, timed to the frame: the grid of `root`, its cells by `r:c`, its keys as the page gets them. */
const DRIVE = (root) => `(() => {
  const wrap = () => document.querySelector(${J(`${root} .dlv-grid-wrap`)});
  const td = (k) => wrap().querySelector('td[data-cell="' + k + '"]');
  const frame = () => new Promise((d) => requestAnimationFrame(d));
  const sleep = (ms) => new Promise((d) => setTimeout(d, ms));
  const rest = async () => { await frame(); await frame(); await sleep(80); };
  const key = (k) => document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }));
  const typing = () => !!document.activeElement?.matches('input.dlv-cell-input');
  /** F2, its editor open in the same task. */
  const open = async () => { key('F2'); for (let i = 0; i < 200 && !typing(); i++) await Promise.resolve(); if (!typing()) throw new Error('F2 opened no editor'); };
  /** What the scroller shows, its borders and scrollbars left out, and what the heads and the panes leave of it. */
  const port = () => { const w = wrap(), r = w.getBoundingClientRect(), left = r.left + w.clientLeft, top = r.top + w.clientTop; return { left, top, right: Math.min(left + w.clientWidth, innerWidth), bottom: Math.min(top + w.clientHeight, innerHeight) }; };
  const at = () => [wrap().scrollLeft, wrap().scrollTop];
  const read = (k) => {
    const p = port(), c = td(k), b = c.getBoundingClientRect(), R = (x) => Math.round(x * 10) / 10;
    const out = Math.max(0, b.bottom - p.bottom, b.right - p.right, p.top - b.top, p.left - b.left);
    const clear = [b.left + 3, b.left + b.width / 2, b.right - 3].map((x) => ([b.top + 3, b.top + b.height / 2, b.bottom - 3].every((y) => c.contains(${UNDER}(x, y))) ? 1 : 0)).join('');
    return ['at=' + k, 'scroll=' + at().map(R).join(','), 'cutOff=' + R(out), 'inView=' + (out <= 0.5), 'clear=' + clear];
  };
  /** Cell \`k\` picked well inside the grid: where its middle is, to be clicked. */
  const middle = async (k) => {
    const w = wrap(); w.scrollTo(0, 0); await frame();
    const p = port(), b = td(k).getBoundingClientRect();
    w.scrollBy(Math.max(0, b.left + b.width / 2 - (p.left + p.right) / 2 - 20), Math.max(0, b.top + b.height / 2 - (p.top + p.bottom) / 2 - 20)); await rest();
    const c = td(k).getBoundingClientRect(); return [c.left + c.width / 2, c.top + c.height / 2];
  };
  window.__sheet = { wrap, td, frame, sleep, rest, key, typing, open, port, at, read, middle };
  return true;
})()`;

/** How long after an act someone scrolls (or an editor is closed), in the page. */
const SOON = { task: "await sleep(0)", frame: "await frame()", "frame-5": "await frame(); await sleep(5)", frames: "await frame(); await frame()", "50ms": "await sleep(50)" };
/** And later still: past where WebKit's scroll to an editor's caret comes. */
const LATER = { ...SOON, "frames-5": "await frame(); await frame(); await sleep(5)", "frames-3": "await frame(); await frame(); await frame()", "frames-4": "await frame(); await frame(); await frame(); await frame()", "150ms": "await sleep(150)" };

/**
 * On every screen, beside its thread or Expanded, in `scheme`: an editor opened, and closed at once by Escape and Enter, on
 * a cell cut off by the foot of a scroller whose scrollbars take up space (a clear border, 15px, as a browser here draws
 * none); a frozen pane's cells picked, typed in and moved between with the grid scrolled both ways, which never moves it
 * along the axis they stick on (`moved`); Find's jump from a long sheet's end onto one with frozen panes; an editor opened
 * as the grid still coasts, shown once it rests, and a scroll after that let stand; scrolls made just after an act,
 * never undone (`stands`); an editor closed by Escape at each moment from its opening on, WebKit's scroll to its caret
 * never taking the grid away; a copy and a paste right after Escape (`reached`: they come to the cell, in Firefox);
 * how often an arrow lays the page out, in Chromium; cells wider than the room (`wideSteps`, `mergedStretch`, `wideChoice`);
 * and at each of `ZOOMS` the arrows (`zoomed`), what hangs from the grid's buttons (`hangs`) and a cell's list opened and
 * gone through by keys (`listKeys`), down a column at speed (`listFast`), and closed by a press elsewhere (`listAway`).
 */
async function everywhere(browser, view, demo, scheme, steps, prefix = "") {
  const beside = view.id === "desktop" || view.id === "ipad";
  const root = beside ? ".dlp" : EXPANDED;
  const using = async (what, file, body) => {
    if (STEPS.length && !STEPS.includes(what)) return;
    const p = await openPage(browser, view, scheme);
    try {
      if (beside) await openFile(p, demo, true, file, scheme);
      else await openExpanded(p, demo, scheme, file);
      await p.run(DRIVE(root));
      const page = (code) => p.run(`(async () => { const { wrap, td, frame, sleep, rest, key, typing, open, port, at, read, middle } = window.__sheet; ${code} })()`);
      const pick = async (k) => {
        await p.page.mouse.click(...(await page(`return middle(${J(k)})`)));
        await page(`await rest(); if (document.activeElement !== td(${J(k)})) throw new Error('${k} not picked');`);
      };
      const shut = async () => page(`if (typing()) key('Escape'); await rest();`);
      await body({ p, page, pick, shut, note: (name, words) => (steps[`${prefix}${name}`] = words) });
      if (p.errors.length) throw new Error(p.errors[0]);
    } catch (e) {
      steps[`${prefix}${what}-error`] = [String(e?.message ?? e).slice(0, 300)];
    } finally {
      await p.ctx.close();
    }
  };

  await using("bars", demo.file.editable, async ({ p, page, pick, shut, note }) => {
    await p.page.addStyleTag({ content: `${root} .dlv-grid-wrap{border-right:15px solid transparent!important;border-bottom:15px solid transparent!important}` });
    for (const cut of [6, 12]) {
      for (const [name, close, wait] of [["open"], ["escape-task", "Escape", "task"], ["escape-frame", "Escape", "frame-5"], ["enter-task", "Enter", "task"], ["enter-frame", "Enter", "frame-5"]]) {
        await pick("30:9");
        const words = await page(`
          const b = td('30:9').getBoundingClientRect(), v = port();
          wrap().scrollBy(b.right - v.right - ${cut}, b.bottom - v.bottom - ${cut}); await rest();
          const was = read('30:9')[2];
          await open();
          ${close ? `${SOON[wait]}; key(${J(close)}); await rest(); await rest(); await sleep(200);` : "await rest(); await rest();"}
          return [...read(${J(close === "Enter" ? "31:9" : "30:9")}), 'before=' + was];`);
        note(`bars-${name}-${cut}`, words);
        await shut();
      }
    }
  });

  await using("frozen", demo.file.frozen, async ({ p, page, pick, note }) => {
    // A cell in each pane, away from its edges: one in either frozen column, one in either frozen row.
    for (const [name, axis, n] of [["col-0", 0, 0], ["col-1", 0, 1], ["row-0", 1, 0], ["row-1", 1, 1]]) {
      // The last one's pick put away past the panes: by touch its handle answers over the next row's cells too, and a phone has room for few.
      await pick("30:9");
      const k = await page(`
        const w = wrap(); w.scrollTo(150, 260); await rest();
        if (w.scrollLeft < 40 || w.scrollTop < 100) throw new Error('nowhere to scroll: ' + at());
        const cells = [...w.querySelectorAll('td[data-cell]')].filter((e) => { const [r, c] = e.dataset.cell.split(':').map(Number); return ${axis === 0 ? `c === ${n} && r > 1` : `r === ${n} && c > 1`}; });
        // Whole and clear: one the panes cover is brought out from under them, along the axis it scrolls on.
        const clear = cells.map((e) => e.dataset.cell).filter((k) => { const r = read(k); return r.includes('inView=true') && r.includes('clear=111'); });
        if (!clear.length) throw new Error('no cell clear of the panes');
        return clear[clear.length >> 1];`);
      const path = [], from = await page(`return at()`);
      let moved = 0;
      // Whether the grid moved: at all for what leaves the cell where it is, else along the axis its pane sticks on.
      const look = async (what, both) => {
        const [x, y] = await page(`await rest(); return at()`);
        moved = Math.max(moved, axis === 0 || both ? Math.abs(x - from[0]) : 0, axis === 1 || both ? Math.abs(y - from[1]) : 0);
        path.push(`${what}:${Math.round(x)}/${Math.round(y)}`);
      };
      const press = async () => p.page.mouse.click(...(await page(`const b = td(${J(k)}).getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]`)));
      await press();
      await look("click", true);
      for (let i = 0; i < 2; i++) {
        await page(`await open()`);
        await look("F2", true);
        if (i === 0) note(`frozen-${name}-open`, await page(`return read(${J(k)})`));
        await page(`key('Escape')`);
        await look("Escape", true);
        await press();
        await look("click", true);
      }
      const words = await page(`return read(${J(k)})`);
      const [on, back] = axis === 0 ? ["ArrowDown", "ArrowUp"] : ["ArrowRight", "ArrowLeft"];
      for (const q of [on, on, on, back, back, back]) {
        await p.page.keyboard.press(q);
        await look(q, false);
      }
      note(`frozen-${name}`, [...words, `moved=${Math.round(moved * 10) / 10}`, `path=${path.join(" ")}`]);
    }
  });

  // Opened with the grid still going, on a long sheet with frozen panes: the cell left under them, then far out of view;
  // and at the sheet's end, where the scroll has nowhere left to go as F2 is pressed.
  await using("coast", demo.file.held, async ({ p, page, note }) => {
    await p.run(`([...document.querySelectorAll(${J(`${root} .dlv-tab`)})].find((t) => t.textContent.trim() === 'Held').click(), true)`);
    await p.until(`window.__sheet.td('3:0')?.textContent.startsWith('Kept') && getComputedStyle(window.__sheet.td('3:0')).position === 'sticky'`, 15_000);
    for (const [name, k, far] of [["under", "40:3", 90], ["away", "40:3", 1500], ["end", "", 400]]) {
      for (const early of [1, 6, "slow"]) {
        const at = k || (await page(`
          const w = wrap(); w.scrollTo(0, w.scrollHeight); await rest();
          // The first cell the panes cut off with the sheet at its end.
          const foot = td('2:0').getBoundingClientRect().bottom;
          return [...w.querySelectorAll('td[data-cell$=":3"]')].find((e) => e.dataset.cell !== '0:3' && Number(e.dataset.cell.split(':')[0]) > 2 && e.getBoundingClientRect().bottom > foot + 1).dataset.cell;`));
        await p.page.mouse.click(...(await page(`return middle(${J(at)})`)));
        const [words, stands] = await page(`
          await rest(); if (document.activeElement !== td(${J(at)})) throw new Error('${at} not picked');
          const b = td(${J(at)}).getBoundingClientRect(), f = td('2:0').getBoundingClientRect(), w = wrap();
          // To the panes' edge first, so that a little more goes under them.
          w.scrollBy(b.left - f.right, b.top - f.bottom); await rest();
          // Slowing as a trackpad's does, each frame's step less than the last; F2 ${early === "slow" ? "2 frames in, on a page that took 200ms over it" : `${early} frames in`}, between two of them.
          let left = ${far};
          const path = [];
          for (let i = 0; i < 30; i++) {
            await frame();
            const by = Math.max(1, left * 0.18); left -= by;
            // A wheel's own event comes with each step, as from a trackpad, whether or not there is anything left to scroll.
            td(${J(at)}).dispatchEvent(new WheelEvent('wheel', { deltaY: by, bubbles: true }));
            w.scrollBy(0, by); path.push(Math.round(w.scrollTop));
            if (i === ${early === "slow" ? 2 : early}) { ${early === "slow" ? "for (const from = performance.now(); performance.now() - from < 200; );" : "await sleep(0);"} await open(); }
          }
          // At rest: the same place for as long as an editor is waited for, and more.
          for (let i = 0, was = -1, same = 0; i < 60 && same < 8; i++) { await sleep(50); same = w.scrollTop === was ? same + 1 : 0; was = w.scrollTop; }
          const shown = [...read(${J(at)}), 'path=' + path.join('/')];
          w.scrollTo(w.scrollWidth, 0); const to = at().join(); await sleep(400);
          return [shown, at().join() === to];`);
        note(`coast-${name}-${early}`, [...words, `stands=${stands}`]);
        await page(`if (typing()) key('Escape'); await rest();`);
      }
    }
    // The same by a real wheel, where there is one.
    if (!view.coarse) {
      await p.page.mouse.click(...(await page(`return middle('40:3')`)));
      await page(`await rest()`);
      for (let i = 0; i < 16; i++) {
        await p.page.mouse.wheel(0, 100 - i * 6);
        if (i === 4) await p.page.keyboard.press("F2");
        await sleep(12);
      }
      note("coast-wheel", await page(`await sleep(900); if (!typing()) throw new Error('the wheel: no editor'); const r = read('40:3'); key('Escape'); await rest(); return r;`));
    }
  });

  await using("find-held", demo.file.held, async ({ p, page, note }) => {
    const tab = (name) => `[...document.querySelectorAll(${J(`${root} .dlv-tab`)})].find((t) => t.textContent.trim() === ${J(name)})`;
    for (let i = 1; i <= FINDS; i++) {
      await p.run(`(${tab("Long")}.click(), true)`);
      await p.until(`${tab("Long")}.getAttribute('aria-selected') === 'true' && window.__sheet.td('3:0')?.textContent.startsWith('Entry')`, 8000);
      await page(`await rest(); wrap().scrollTo(0, 1e6); await rest();`);
      const shown = await p.run(`(() => { const i = document.querySelector(${J(`${root} input[aria-label="Find in sheet"]`)}); if (!i || !i.getClientRects().length) return false; i.focus({ preventScroll: true }); i.value = 'Kept 40'; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
      if (!shown) throw new Error("no Find to jump with");
      await p.page.keyboard.press("Enter");
      await p.until(`${tab("Held")}.getAttribute('aria-selected') === 'true' && document.querySelector(${J(`${root} .dlv-formula .dlv-formula-at`)})?.textContent === 'A40'`, 30_000);
      note(`find-held-${i}`, await page(`await rest(); await rest(); return read('39:0')`));
    }
  });

  await using("stands", demo.file.editable, async ({ page, pick, shut, note }) => {
    let undone = 0, made = 0;
    const which = [];
    const acts = {
      // Opened on a cell in view: what scrolls once its frame is read is someone's.
      open: [`await open();`, ["frames", "50ms"]],
      escape: [`await open(); await rest(); key('Escape');`, Object.keys(SOON)],
      "escape-at-once": [`await open(); await frame(); key('Escape');`, Object.keys(SOON)],
      arrow: [`key('ArrowDown');`, Object.keys(SOON)],
    };
    for (const [act, [code, soon]] of Object.entries(acts)) {
      for (const when of soon) {
        await pick("9:2");
        // At rest: a scroll still going as the editor opens is another matter (above).
        await page(`await sleep(200); await rest()`);
        const ok = await page(`${code} ${SOON[when]}; const w = wrap(); w.scrollTo(w.scrollWidth, w.scrollHeight); const to = at().join(); await sleep(350); return at().join() === to;`);
        made++;
        if (!ok) undone++, which.push(`${act}/${when}`);
        await shut();
      }
    }
    note("scrolls-stand", [`inView=true`, `made=${made}`, `undone=${undone}`, `stands=${undone === 0}`, ...(which.length ? [`which=${which.join(" ")}`] : [])]);
  });

  await using("caret", demo.file.editable, async ({ page, pick, shut, note }) => {
    for (const [name, cut] of [["whole", false], ["cut", true]]) {
      const away = [], ends = [];
      for (const [when, wait] of Object.entries(LATER)) {
        await pick("30:9");
        const [ok, moved, seen] = await page(`
          const b = td('30:9').getBoundingClientRect(), v = port();
          ${cut ? "wrap().scrollBy(b.right - v.right - 40, b.bottom - v.bottom - 12); await rest();" : ""}
          const from = at();
          await open(); ${wait}; key('Escape'); await rest(); await rest(); await sleep(150);
          const r = read('30:9'), to = at();
          return [r.includes('inView=true') && r.includes('clear=111'), Math.max(Math.abs(to[0] - from[0]), Math.abs(to[1] - from[1])), r.join(' ')];`);
        // Whole and clear where it was: nothing to move for. Cut off: brought in, by no more than its own size and margins.
        if (!ok || moved > (cut ? 200 : 1)) away.push(`${when}:${Math.round(moved)}[${seen}]`);
        ends.push(`${when}:${Math.round(moved)}`);
        await shut();
      }
      note(`caret-${name}`, [`inView=${away.length === 0}`, `moves=${ends.join(" ")}`, ...(away.length ? [`away=${away.join(" ")}`] : [])]);
    }
  });

  await using("clipboard", demo.file.editable, async ({ p, page, pick, note }) => {
    await pick("6:3");
    await page(`window.__clip = []; for (const t of ['copy', 'paste']) window.addEventListener(t, (e) => window.__clip.push(t + '=' + (e.target.closest?.('td[data-cell]')?.dataset.cell ?? e.target.nodeName)), true);`);
    const words = [];
    // Opened, settled, closed, and the shortcut pressed at once, by the browser's own keys.
    for (const [what, key] of [["copy", "Control+C"], ["paste", "Control+V"]]) {
      await page(`await open(); await rest(); await sleep(200);`);
      await p.page.keyboard.press("Escape");
      await p.page.keyboard.press(key);
      words.push((await page(`await sleep(300); return window.__clip.splice(0).join('+')`)) || `${what}=none`);
    }
    // Chromium's and WebKit's own ways with a clipboard key and no selection are the grid's to answer (`armClipboardKey`).
    const reached = browser.browserType().name() !== "firefox" || (words[0] === "copy=6:3" && words[1] === "paste=6:3");
    note("escape-clipboard", [...(await page(`return read('6:3')`)), ...words, `reached=${reached}`]);
  });

  // How often Chromium lays the page out for one arrow (N1b), its cell in view: past the panes, in a frozen row and in a
  // frozen column. Read, never judged: compared between two builds.
  if (browser.browserType().name() === "chromium") await using("layouts", demo.file.frozen, async ({ p, page, pick, note }) => {
    const cdp = await p.ctx.newCDPSession(p.page);
    await cdp.send("Performance.enable");
    const count = async () => Object.fromEntries((await cdp.send("Performance.getMetrics")).metrics.map((m) => [m.name, m.value]));
    const words = [];
    for (const [where, k, keys] of [["past", "6:3", ["ArrowDown", "ArrowUp"]], ["row", "1:3", ["ArrowRight", "ArrowLeft"]], ["col", "6:1", ["ArrowDown", "ArrowUp"]]]) {
      await pick(k);
      await page(`await sleep(300)`);
      const each = [];
      for (let i = 0; i < 12; i++) {
        const from = await count();
        await p.page.keyboard.press(keys[i % 2]);
        await page(`await rest()`);
        const to = await count();
        each.push([to.LayoutCount - from.LayoutCount, to.RecalcStyleCount - from.RecalcStyleCount]);
      }
      const mid = (i) => each.map((x) => x[i]).sort((a, b) => a - b)[6];
      words.push(`${where}=${mid(0)} layouts, ${mid(1)} styles`);
    }
    note("layouts", ["inView=true", ...words]);
  });

  for (const [name, file] of [["wide", demo.file.wide], ["wide-frozen", demo.file.wideFrozen]]) await using(name, file, (o) => wideSteps(o, name, root, view));
  await using("wide-merged", demo.file.wideMerged, (o) => mergedStretch(o, view));
  await using("wide-list", demo.file.wideList, (o) => wideChoice(o, root, view));
  await zoomed(browser, view, demo, scheme, steps, prefix);
  await hangs(browser, view, demo, scheme, steps, prefix);
  await listKeys(browser, view, demo, scheme, steps, prefix);
  await listFast(browser, view, demo, scheme, steps, prefix);
  await listAway(browser, view, demo, scheme, steps, prefix);
}

/** The zooms `zoomed` reads at (`--zooms`). */
const ZOOMS = arg("zooms", "75,100,150").split(",").map(Number);
/**
 * At each of `ZOOMS`, the workbook Expanded, with no panes and with two rows and two columns frozen: the arrows from A1 to
 * the far corner and back. After each its cell shows whole and clear (`missed`), and the grid never moves for one that
 * stood whole, clear and its scroll margins in before the key (`needless`). With panes, scrolled both ways, each frozen head
 * and cell stands on the edge of the one before it (`gap`, px): what `measureFreeze` measured, as it is drawn. WebKit 18
 * tells the boxes this is all read from over the zoom (itm_01MAH8C9VPPNSSMJ5YATQEPF5Q).
 */
async function zoomed(browser, view, demo, scheme, steps, prefix) {
  if (STEPS.length && !STEPS.includes("zoom")) return;
  for (const [name, file] of [["plain", demo.file.editable], ["frozen", demo.file.frozen]])
    for (const pct of ZOOMS) {
      const at = `${prefix}zoom${pct}-${name}`;
      const p = await openPage(browser, view, scheme);
      try {
        await openExpanded(p, demo, scheme, file);
        if (name === "frozen") await p.until(STUCK(EXPANDED), 15_000);
        if (pct !== 100) await zoomTo(p, pct);
        await p.run(DRIVE(EXPANDED));
        const page = (code) => p.run(`(async () => { const { wrap, td, frame, sleep, rest, port, at, read } = window.__sheet; ${code} })()`);
        await p.page.mouse.click(...(await page(`wrap().scrollTo(0, 0); await rest(); const b = td('0:0').getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]`)));
        await page(`await rest()`);
        let [r, c] = [0, 0];
        for (const [key, dr, dc, n] of [["ArrowDown", 1, 0, 38], ["ArrowRight", 0, 1, 16], ["ArrowUp", -1, 0, 38], ["ArrowLeft", 0, -1, 16]]) {
          const missed = [], needless = [];
          for (let i = 0; i < n; i++) {
            const k = `${(r += dr)}:${(c += dc)}`;
            // The cell's margins (sheet-po2b.css) at the zoom: 48px before it across, 24px after it both ways.
            const [stood, from] = await page(`const z = ${pct / 100}, p = port(), b = td(${J(k)}).getBoundingClientRect(); return [read(${J(k)})[4] === 'clear=111' && b.left - 48 * z >= p.left && b.right + 24 * z <= p.right && b.bottom + 24 * z <= p.bottom, at().join('/')]`);
            await p.page.keyboard.press(key);
            const [words, to, on] = await page(`await rest(); return [read(${J(k)}), at().join('/'), document.activeElement?.dataset?.cell ?? null]`);
            if (on !== k || !words.includes("inView=true") || !words.includes("clear=111")) missed.push(`${k}[${words.slice(1).join(" ")} focus=${on}]`);
            if (stood && to !== from) needless.push(`${k}:${from}>${to}`);
          }
          steps[`${at}-${key}`] = [`inView=${missed.length === 0 && needless.length === 0}`, `missed=${missed.length} of ${n}`, `needless=${needless.length}`, ...missed.slice(0, 4), ...needless.slice(0, 4)];
        }
        if (name === "frozen") {
          const gap = await page(`
            wrap().scrollTo(90, 130); await rest();
            const w = wrap(), box = (s) => w.querySelector(s).getBoundingClientRect(), off = [];
            const [corner, r0, r1, c0, c1] = ['.dlv-corner', 'tr[data-r="0"]>th', 'tr[data-r="1"]>th', 'thead th[data-col="0"]', 'thead th[data-col="1"]'].map(box);
            off.push(r0.top - corner.bottom, r1.top - r0.bottom, c0.left - corner.right, c1.left - c0.right);
            const [a, b] = [box('td[data-cell="0:0"]'), box('td[data-cell="1:1"]')];
            off.push(a.top - r0.top, a.left - c0.left, b.top - r1.top, b.left - c1.left);
            return Math.max(...off.map(Math.abs));`);
          steps[`${at}-panes`] = [`inView=${gap <= 0.5}`, `gap=${Math.round(gap * 1000) / 1000}`];
        }
        if (p.errors.length) throw new Error(p.errors[0]);
      } catch (e) {
        steps[`${at}-error`] = [String(e?.message ?? e).slice(0, 300)];
      } finally {
        await p.ctx.close();
      }
    }
}

/** In the page: until what `el` finds is the same element at the same place for half a second (a slow page's redraw, a sheet still rising). */
const still = (el) => `for (let last = null, was = '', n = 0, i = 0; n < 5 && i < 200; i++) { const e = ${el}, b = e?.getBoundingClientRect(), now = b ? [b.left, b.top, b.width, b.height].map(Math.round).join() : ''; n = e && e === last && now === was ? n + 1 : 0; last = e; was = now; await sleep(100); await frame(); }`;
/**
 * `btn` pressed, always for real: every point of its face in the window is its own to press (the fill handle's 13px box at
 * the cell's corner aside), or this says what lies over it. Under a finger the fill handle beside a list button keeps its
 * 44px area but for the cell's own quarter, where the button is (itm_01MAVKEGWZ5709XBEAGM39DXNC: it lay over the button's
 * middle), and the cell below keeps the rest of its height, right under the handle too (itm_01MAZZRMCXVZ6Y13MQJJX8HHS1: it had
 * none of it there).
 */
async function openFrom(p, page, btn) {
  await page(still(btn));
  const { x, y, over, handle } = await page(`
    const e = ${btn}, b = e.getBoundingClientRect(), cell = e.closest('td'), f = cell?.querySelector('.dlv-fill-handle'), fb = f?.getBoundingClientRect(), v = port(), over = [], handle = [];
    const own = (x, y) => fb && x >= fb.left - 0.5 && x <= fb.right + 0.5 && y >= fb.top - 0.5 && y <= fb.bottom + 0.5;
    for (const [i, j] of [[0.5, 0.5], [0.5, 0.15], [0.5, 0.85], [0.15, 0.5], [0.85, 0.5]]) {
      const [x, y] = [b.left + b.width * i, b.top + b.height * j], h = document.elementFromPoint(x, y);
      if (x > 0 && y > 0 && x < innerWidth && y < Math.min(innerHeight, v.bottom) && !own(x, y) && !e.contains(h)) over.push([i, j, String(h?.className)].join(' '));
    }
    if (f && matchMedia('(pointer:coarse)').matches) {
      // From the handle's middle; end: the way the row runs on.
      const [cx, cy, z, end] = [(fb.left + fb.right) / 2, (fb.top + fb.bottom) / 2, fb.width / 13, getComputedStyle(cell).direction === 'rtl' ? -1 : 1];
      const seen = (x, y) => x > v.left + 1 && x < Math.min(innerWidth, v.right) - 1 && y < Math.min(innerHeight, v.bottom) - 1;
      for (const [dx, dy] of [[0, 0], [0, 20], [-20, 4], [-20, 20], [20, 4], [20, 20], [20, -4], [20, -20], [4, -20]]) {
        const [x, y] = [cx + end * dx * z, cy + dy * z];
        if (seen(x, y) && ${UNDER}(x, y)?.closest('.dlv-fill-handle') !== f) handle.push([dx, dy, String(document.elementFromPoint(x, y)?.className)].join(' '));
      }
      const [r, c] = cell.dataset.cell.split(':').map(Number), next = td((r + cell.rowSpan) + ':' + c), nb = next?.getBoundingClientRect();
      if (nb) for (const dx of [-20, -11, -3]) {
        const [x, y] = [cx + end * dx * z, nb.bottom - 6 * z];
        if (seen(x, y) && document.elementFromPoint(x, y)?.closest('td') !== next) handle.push(['below', dx, String(document.elementFromPoint(x, y)?.className)].join(' '));
      }
    }
    return { x: b.left + b.width / 2, y: b.top + b.height / 2, over, handle };`);
  if (over.length || handle.length) throw new Error(`${over.length ? `the button is covered at ${over.join(", ")}` : ""}${handle.length ? ` the fill handle's area, or the cell's below it, is not its own at ${handle.join(", ")}` : ""}`);
  await p.page.mouse.click(x, y);
}
/**
 * At each of `ZOOMS`, the workbook Expanded: a column's filter list opened from its head, and a cell's own list from its
 * button, in the middle of the grid, at its right edge and at its foot. Each hangs by its button (`gap`, a filter's 4px and
 * a cell's 6px, at the zoom it is drawn at) with its edge on the button's (`off`, px), or as far along as keeps it 8px in
 * from the window's side, and shows whole in the window. A cell's stands 1px or more clear of the ring round the cell
 * (`ring`, px). `drawn`: the page finds it where its box says, so the box read is where it is. On a phone the filter list is
 * a sheet from the foot, the screen's width. Under a finger, a tap right below the fill handle then picks the cell there
 * (`below`), left to right and right to left. Then another column's
 * button pressed with the first's list open (a phone's sheet over it shut first), and right after it: the list takes that
 * column's name and values, hangs from its button, and filters it alone.
 */
async function hangs(browser, view, demo, scheme, steps, prefix) {
  if (STEPS.length && !STEPS.includes("hung")) return;
  for (const pct of ZOOMS) {
    const p = await openPage(browser, view, scheme);
    const at = `${prefix}hung${pct}`;
    try {
      await openExpanded(p, demo, scheme, demo.file.hung);
      await p.until(`!!document.querySelector(${J(`${EXPANDED} .dlv-filter-btn`)})`, 15_000);
      if (pct !== 100) await zoomTo(p, pct);
      await p.run(DRIVE(EXPANDED));
      const page = (code) => p.run(`(async () => { const { wrap, td, frame, sleep, rest, port, at, read, middle } = window.__sheet; ${code} })()`);
      const shut = (sel) => p.until(`![...document.querySelectorAll(${J(sel)})].some((e) => e.getClientRects().length)`, 5000);
      const look = async (name, btn, sel, end, more) => {
        await openFrom(p, page, btn);
        await p.until(`[...document.querySelectorAll(${J(sel)})].some((e) => e.getBoundingClientRect().height > 20)`, 8000);
        const words = (await more?.()) ?? [];
        await page(still(`document.querySelector(${J(sel)})`));
        const x = await page(`
          const e = document.querySelector(${J(sel)}), b = (${btn}).getBoundingClientRect(), m = e.getBoundingClientRect(), W = innerWidth, H = innerHeight;
          const [cx, cy] = [m.left + m.width / 2, m.top + m.height / 2], on = (x, y) => e.contains(document.elementFromPoint(x, y));
          const drawn = [[m.left + 3, cy], [m.right - 3, cy], [cx, m.top + 3], [cx, m.bottom - 3]].every(([x, y]) => on(x, y)) && ![[m.left - 3, cy], [m.right + 3, cy], [cx, m.top - 3], [cx, m.bottom + 3]].some(([x, y]) => on(x, y));
          const ring = ${end ? `(${btn}).closest('td').querySelector('.dlv-sel')?.getBoundingClientRect()` : "null"};
          const want = Math.max(8, Math.min(${end ? "b.right - m.width" : "b.left"}, W - m.width - 8)), R = (v) => Math.round(v * 10) / 10;
          const s = getComputedStyle(e), faced = /^rgb\\(/.test(s.backgroundColor) && parseFloat(s.borderTopLeftRadius) >= 8;
          return { sheet: e.matches('.pksh'), faced, drawn, gap: R(m.top >= b.bottom - 1 ? m.top - b.bottom : b.top - m.bottom), clear: ring ? R(m.top >= b.bottom - 1 ? m.top - ring.bottom : ring.top - m.bottom) : null, off: R(m.left - want), moved: want !== (${end ? "b.right - m.width" : "b.left"}), whole: m.left >= 0 && m.top >= 0 && m.right <= W + 0.5 && m.bottom <= H + 0.5, foot: Math.abs(m.bottom - H) <= 1 && Math.abs(m.width - W) <= 1, button: [b.left, b.top, b.right, b.bottom].map(R).join(','), box: [m.left, m.top, m.right, m.bottom].map(R).join(','), window: W + 'x' + H };`);
        if (SHOTS) await p.page.screenshot({ path: join(resolve(SHOTS), `${browser.browserType().name()}-${view.id}-${scheme}-${name}-${pct}-${LABEL}.png`) });
        const z = pct / 100, from = end ? 6 : 4;
        // Its own surface, opaque and round.
        const ok = !words.some((w) => /=false$/.test(w)) && x.faced && x.drawn && x.whole && (x.sheet ? x.foot : x.gap >= from * Math.min(z, 1) - 1 && x.gap <= from * Math.max(z, 1) + 1 && (!end || (x.clear !== null && x.clear >= 1)) && Math.abs(x.off) <= (x.moved ? 6 : 2));
        steps[`${at}-${name}`] = [`inView=${ok}`, `gap=${x.gap}`, ...(end ? [`ring=${x.clear}`] : []), `off=${x.off}`, `faced=${x.faced}`, `drawn=${x.drawn}`, `whole=${x.whole}`, `button=${x.button}`, `box=${x.box}`, `window=${x.window}`, ...(x.sheet ? ["sheet"] : []), ...words];
        if (more) return;
        await p.page.keyboard.press("Escape");
        await shut(sel);
        await page(`await rest()`);
      };
      // A finger on the cell below, right under the fill handle and its area: that cell is picked, and nothing is filled.
      const tapBelow = async (k, way = "") => {
        const [r, c] = k.split(":").map(Number), next = `${r + 1}:${c}`;
        const [x, y] = await page(`const f = td(${J(k)}).querySelector('.dlv-fill-handle').getBoundingClientRect(), b = td(${J(next)}).getBoundingClientRect(), rtl = getComputedStyle(td(${J(k)})).direction === 'rtl'; return [(f.left + f.right) / 2 + (rtl ? 6 : -6), b.bottom - 6 * ${pct / 100}]`);
        const shoot = async (what) => { if (SHOTS) await p.page.screenshot({ path: join(resolve(SHOTS), `${browser.browserType().name()}-${view.id}-${scheme}-${what}${way}-${pct}-${LABEL}.png`) }); };
        await shoot("handle-beside-list");
        await p.page.touchscreen.tap(x, y);
        const picked = await page(`await rest(); await sleep(200); return [...wrap().querySelectorAll('td[aria-selected=true]')].map((e) => e.dataset.cell).join()`);
        await shoot("cell-below-picked");
        steps[`${at}-below${way}`] = [`inView=${picked === next}`, `picked=${picked}`, `asked=${next}`];
      };
      const heads = `[...wrap().querySelectorAll('thead th[data-col] .dlv-filter-btn')].filter((e) => { const b = e.getBoundingClientRect(); return b.left >= port().left + 40 && b.right <= port().right - 2; })`;
      await page(`wrap().scrollTo(0, 0); await rest()`);
      await look("filter-left", `${heads}[0]`, ".dlv-filter-pop", false);
      await look("filter-right", `${heads}.at(-1)`, ".dlv-filter-pop", false);
      for (const [name, k, dx, dy] of [["middle", "12:6"], ["right", "12:8", 1, 0], ["foot", "20:6", 0, 1], ["corner", "20:8", 1, 1]]) {
        await p.page.mouse.click(...(await page(`return middle(${J(k)})`)));
        await p.until(`!!window.__sheet.td(${J(k)}).querySelector('.dlv-list-btn')`, 8000);
        if (dx !== undefined) await page(`const b = td(${J(k)}).getBoundingClientRect(), v = port(); wrap().scrollBy(${dx} * (b.right - v.right + 6), ${dy} * (b.bottom - v.bottom + 6)); await rest();`);
        await look(`list-${name}`, `td(${J(k)}).querySelector('.dlv-list-btn')`, ".dlv-list-menu", true);
        if (!view.coarse || name !== "middle") continue;
        await tapBelow(k);
        // A noted cell's (E14): its marker's area beside the button's.
        await p.page.mouse.click(...(await page(`return middle('13:4')`)));
        await p.until(`!!window.__sheet.td('13:4').querySelector('.dlv-list-btn') && !!window.__sheet.td('13:4').querySelector('.dlv-marker')`, 20_000);
        await look("list-noted", `td('13:4').querySelector('.dlv-list-btn')`, ".dlv-list-menu", true);
        await tapBelow("13:4", "-noted");
        // The same right to left, where the button and the handle are at the cell's left end.
        await page(`wrap().setAttribute('dir', 'rtl'); await rest(); td(${J(k)}).scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' }); await rest();`);
        await p.page.mouse.click(...(await page(`const b = td(${J(k)}).getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]`)));
        await p.until(`!!window.__sheet.td(${J(k)}).querySelector('.dlv-list-btn')`, 8000);
        await openFrom(p, page, `td(${J(k)}).querySelector('.dlv-list-btn')`);
        await p.until(`!!document.querySelector('.dlv-list-menu')`, 8000);
        await p.page.keyboard.press("Escape");
        await shut(".dlv-list-menu");
        await tapBelow(k, "-rtl");
        await page(`wrap().removeAttribute('dir'); await rest();`);
      }
      await page(`wrap().scrollTo(0, 0); await rest()`);
      const col = (i) => page(`const e = ${heads}[${i}].closest('th'); return [e.dataset.col, String.fromCharCode(65 + Number(e.dataset.col))]`);
      const title = (c) => p.until(`document.querySelector('.dlv-filter-pop .dlv-filter-title-c')?.textContent.trim() === ${J(c)}`, 8000);
      const first = await col(0), second = await col(1);
      const values = () => page(`return [...document.querySelectorAll('.dlv-filter-pop .dlv-filter-item')].slice(0, 5).map((e) => e.textContent.trim()).join()`);
      for (const [name, both] of [["filter-switch", false], ["filter-switch-at-once", true]]) {
        let was = "";
        if (both) await page(`${heads}[0].click(); await Promise.resolve();`);
        else {
          await openFrom(p, page, `${heads}[0]`);
          await title(first[1]);
          was = await values();
        }
        // A phone's sheet lies over that button, whole or in part: a finger shuts it first, as here.
        const under = ["phone", "split"].includes(view.id) && (await page(`const b = (${heads}[1]).getBoundingClientRect(); ${still(`document.querySelector('.dlv-filter-pop')`)} return [0.15, 0.5, 0.85].some((j) => !!document.elementFromPoint(b.left + b.width / 2, b.top + b.height * j)?.closest('.dlv-filter-pop.pksh'))`));
        if (under) {
          await p.page.keyboard.press("Escape");
          await shut(".dlv-filter-pop");
          await page(`await rest()`);
        }
        await look(name, `${heads}[1]`, ".dlv-filter-pop", false, async () => {
          await title(second[1]);
          // An answer for the first column come late would show by now.
          await sleep(500);
          await title(second[1]);
          const now = await values();
          return [`column=${second[1]}`, `reread=${!!now && now !== was}`, ...(under ? ["shut first"] : [])];
        });
        // Its first value left out: the second column is filtered, never the first.
        await p.run(`(document.querySelector('.dlv-filter-pop .dlv-filter-item input').click(), true)`);
        await p.run(`([...document.querySelectorAll('.dlv-filter-pop .dlv-filter-actions .dlv-btn')].find((e) => e.textContent.trim() === 'Apply').click(), true)`);
        await shut(".dlv-filter-pop");
        const on = await page(`await sleep(300); return [...wrap().querySelectorAll('.dlv-filter-btn[aria-pressed=true]')].map((e) => e.closest('th').dataset.col).join()`);
        steps[`${at}-${name}-applied`] = [`inView=${on === second[0]}`, `filtered=${on}`, `asked=${second[0]}`];
        await openFrom(p, page, `${heads}[1]`);
        await title(second[1]);
        await p.run(`([...document.querySelectorAll('.dlv-filter-pop .dlv-filter-actions .dlv-btn')].find((e) => e.textContent.trim() === 'Reset').click(), true)`);
        await shut(".dlv-filter-pop");
        await page(`await rest()`);
      }
      if (p.errors.length) throw new Error(p.errors[0]);
    } catch (e) {
      steps[`${at}-error`] = [String(e?.message ?? e).slice(0, 300)];
    } finally {
      await p.ctx.close();
    }
  }
}

/**
 * A cell's list opened by Alt+ArrowDown, beside its thread and at each of `ZOOMS` Expanded: the focus is in it, on its first value; ArrowDown, End and Home go through it; Escape gives the focus back to the
 * cell; Enter takes a value, and the list opened again has the focus on that one. The list shows whole, 8px in from the
 * window's sides, its end on the button's, or where the button is out of sight on the end of what shows of the cell. The grid
 * stays through all of it for a cell wider than the room, from its start, its far end or neither in sight, and one that fits
 * is brought in whole (itm_01MAVTG1MVDXN2HRRP9W4KKX8P: the focus stayed on the cell, the list 83px past the window). The
 * workbooks are kept, and every run writes to them: each cell is first given the value the steps start from.
 */
async function listKeys(browser, view, demo, scheme, steps, prefix) {
  if (STEPS.length && !STEPS.includes("keys")) return;
  // WebKit 18.2 on an iPad screen, beside the thread: up to 8s for one redraw, and the thread's previews redraw at each save.
  const SLOW = 60_000;
  // The list's 8px from the window's side, which WebKit 18 draws at the grid's zoom.
  const edge = (pct) => 8 * (browser.browserType().name() === "webkit" && parseInt(browser.version(), 10) <= 18 ? Math.max(pct / 100, 1) : 1) + 1;
  const ways = [...(view.id === "desktop" || view.id === "ipad" ? [[".dlp", 100]] : []), ...ZOOMS.map((z) => [EXPANDED, z])];
  // Each cell reached with a key from the one before it, then scrolled: its end `inset` px in from the scroller's, or out of sight.
  const wide = [["start", 5], ["far", 8, 30], ["neither", 11, -60], ["away", 14, "away"]];
  const books = [["wide", demo.file.wideKeys, 3, wide], ["wide-frozen", demo.file.wideList, 3, wide], ["plain", demo.file.hung, 6, [["whole", 12], ["cut", 15, -30], ["away", 18, "away"]]]];
  for (const [root, pct] of ways) for (const [book, file, c, cells] of books) {
    // A phone's panes leave no room at 150%.
    if (book === "wide-frozen" && pct !== 100) continue;
    const p = await openPage(browser, view, scheme);
    const at = `${prefix}keys${root === EXPANDED ? pct : "-beside"}-${book}`;
    try {
      if (root === EXPANDED) await openExpanded(p, demo, scheme, file);
      else await openFile(p, demo, true, file, scheme);
      if (book === "wide-frozen") await p.until(STUCK(root), 15_000);
      if (pct !== 100) await zoomTo(p, pct);
      await p.run(DRIVE(root));
      const page = (code) => p.run(`(async () => { const { wrap, td, frame, sleep, rest, port, at, read, middle, typing } = window.__sheet; ${code} })()`);
      const list = `[...document.querySelectorAll('.dlv-list-menu')].find((e) => e.getClientRects().length)`;
      const on = () => p.run(`(() => { const a = document.activeElement; return a?.closest('.dlv-list-menu [role^=menuitem]')?.textContent.trim() ?? a?.closest('td[data-cell]')?.dataset.cell ?? a?.className ?? null; })()`);
      for (const [name, r, inset] of cells) {
        const k = `${r}:${c}`, bad = [];
        const want = (what, ok, got) => ok || bad.push(`${what}: ${J(got)}`);
        const holds = (v) => p.until(`window.__sheet.td(${J(k)})?.querySelector('.dlv-cell-v').textContent.trim() === ${J(v)}`, SLOW);
        await p.page.mouse.click(...(await page(`return middle(${J(`${r}:${c - 1}`)})`)));
        await page(`await rest(); if (document.activeElement !== td(${J(`${r}:${c - 1}`)})) throw new Error('${r}:${c - 1} not picked');`);
        await p.page.keyboard.press("ArrowRight");
        await p.until(`!!window.__sheet.td(${J(k)}).querySelector('.dlv-list-btn')`, SLOW);
        if ((await page(`return td(${J(k)}).querySelector('.dlv-cell-v').textContent.trim()`)) !== "Open") {
          await p.page.keyboard.type("Open");
          await p.page.keyboard.press("Enter");
          await holds("Open");
          await page(`await rest()`);
          await p.page.keyboard.press("ArrowUp");
          await p.until(`document.activeElement === window.__sheet.td(${J(k)}) && !!document.activeElement.querySelector('.dlv-list-btn')`, SLOW);
        }
        await page(still(`td(${J(k)}).querySelector('.dlv-list-btn')`));
        if (inset === "away") await page(`wrap().scrollTo(wrap().scrollWidth, wrap().scrollHeight); await rest();`);
        else if (inset) await page(`wrap().scrollBy(td(${J(k)}).getBoundingClientRect().right - port().right + ${inset}, 0); await rest();`);
        // Off the grid: WebKit sends a resting mouse a move once the list is drawn under it, and the menu goes to that item.
        await p.page.mouse.move(2, view.height - 2);
        await page(`await sleep(200)`);
        const [wider] = await page(`return ${ROOM(k)}`);
        const open = async (value) => {
          await p.page.keyboard.press("Alt+ArrowDown");
          await p.until(`document.activeElement?.closest('.dlv-list-menu [role^=menuitem]')`, SLOW).catch(() => { throw new Error(`${name}: the focus never came to the list`); });
          want("opened on", (await on()) === value, await on());
          await page(still(list));
        };
        const from = await page(`return at()[0]`);
        await open("Open");
        const x = await page(`
          const m = ${list}, b = m.getBoundingClientRect(), c = td(${J(k)}).getBoundingClientRect(), h = td(${J(k)}).querySelector('.dlv-list-btn').getBoundingClientRect(), g = td(${J(k)}).querySelector('.dlv-sel')?.getBoundingClientRect(), v = port(), W = innerWidth, H = innerHeight;
          const y = b.top + b.height / 2, R = Math.round;
          return { at: at()[0], whole: b.left >= 5 && b.right <= W - 7 && b.top >= 0 && b.bottom <= H, gap: b.top >= h.bottom - 1 ? b.top - h.bottom : h.top - b.bottom, clear: g ? (b.top >= h.bottom - 1 ? b.top - g.bottom : g.top - b.bottom) : null, off: b.right - Math.min(h.right, v.right, W - 8), left: b.left, drawn: [b.left + 4, b.right - 4].every((x) => m.contains(document.elementFromPoint(x, y))), shows: c.right > v.left && c.left < v.right && c.top >= v.top - 1 && c.bottom <= v.bottom + 1, cell: c.left >= v.left - 1 && c.right <= v.right + 1, box: [b.left, b.top, b.right, b.bottom].map(R).join(), button: [h.left, h.top, h.right, h.bottom].map(R).join(), window: W + 'x' + H };`);
        if (SHOTS) await p.page.screenshot({ path: join(resolve(SHOTS), `${browser.browserType().name()}-${view.id}-${scheme}-${at}-${name}-${LABEL}.png`) });
        want("whole in the window", x.whole && x.drawn, x);
        // Held in from the window's left side where it is wider than what shows of the cell.
        want("by the cell", Math.abs(x.off) <= 6 || (x.left <= edge(pct) && x.off > 0), x);
        // 6px over or under the button at the zoom it is drawn at, as `hangs` has it.
        want("over or under its button", x.gap >= 6 * Math.min(pct / 100, 1) - 1 && x.gap <= 6 * Math.max(pct / 100, 1) + 1, x);
        want("clear of the cell's ring", x.clear !== null && x.clear >= 1, x);
        want("the cell shows", x.shows && (wider || x.cell), x);
        if (wider && inset !== "away") want("the grid stays", Math.abs(x.at - from) <= STAYS, x.at - from);
        const go = async (key, value) => (await p.page.keyboard.press(key), want(key, (await on()) === value, await on()));
        await go("ArrowDown", "Held");
        await go("End", "Closed");
        await go("Home", "Open");
        const closed = async (what) => {
          await p.until(`!${list}`, SLOW);
          const [to, cell, typed, picked] = await page(`await rest(); await sleep(300); return [at()[0], document.activeElement === td(${J(k)}), typing(), td(${J(k)}).getAttribute('aria-selected')]`);
          want(what, Math.abs(to - x.at) <= STAYS && cell && !typed && picked === "true", { moved: to - x.at, focused: cell, editor: typed, picked, on: await on() });
        };
        await p.page.keyboard.press("Escape");
        await closed("Escape");
        await open("Open");
        await go("ArrowDown", "Held");
        await p.page.keyboard.press("Enter");
        await holds("Held");
        await closed("Enter");
        await open("Held");
        await p.page.keyboard.press("Escape");
        await closed("Escape after a value");
        steps[`${at}-${name}`] = [`inView=${bad.length === 0}`, `wide=${wider}`, `box=${x.box}`, `button=${x.button}`, `window=${x.window}`, `gap=${Math.round(x.gap * 10) / 10}`, `ring=${x.clear === null ? null : Math.round(x.clear * 10) / 10}`, `off=${Math.round(x.off * 10) / 10}`, ...bad];
      }
      if (p.errors.length) throw new Error(p.errors[0]);
    } catch (e) {
      steps[`${at}-error`] = [String(e?.message ?? e).slice(0, 300)];
    } finally {
      await p.ctx.close();
    }
  }
}

/** The values of every list in the workbooks here, in its order. */
const LISTED = ["Open", "Held", "Closed"];
const RUNS = Number(arg("runs", "4"));
/**
 * A value picked in each of five rows by keys alone, as fast as someone who knows them: Alt+ArrowDown, ArrowDown, Enter,
 * ArrowDown, `ms` between one key and the next, never waiting for a value to land. Each of the five takes the value after
 * its own, and the four under them keep theirs (#83585 P1: rows were missed, and one below was written over). The last
 * pace is the page's own keys, all but at once: every one of them comes before the next cell's list is read. Each run on a
 * page opened anew, in a column of its own.
 */
async function listFast(browser, view, demo, scheme, steps, prefix) {
  if (STEPS.length && !STEPS.includes("fast")) return;
  for (const [n, ms] of [100, 250, 500, 0].entries()) for (let i = 0; i < RUNS; i++) {
    const c = 1 + ((n * RUNS + i) % 17), name = `${prefix}fast-${ms || "at-once"}-${i + 1}`;
    const p = await openPage(browser, view, scheme);
    try {
      await openExpanded(p, demo, scheme, demo.file.hung);
      await p.run(DRIVE(EXPANDED));
      const page = (code) => p.run(`(async () => { const { wrap, td, frame, sleep, rest, middle } = window.__sheet; ${code} })()`);
      const rows = () => page(`return [3, 4, 5, 6, 7, 8, 9, 10, 11].map((r) => td(r + ':${c}').querySelector('.dlv-cell-v').textContent.trim())`);
      const was = await rows();
      const want = was.map((v, k) => (k < 5 ? LISTED[(Math.max(0, LISTED.indexOf(v)) + 1) % 3] : v));
      await p.page.mouse.click(...(await page(`return middle('3:${c}')`)));
      await p.until(`!!window.__sheet.td('3:${c}').querySelector('.dlv-list-btn')`, 60_000);
      await p.page.mouse.move(2, view.height - 2);
      await page(`await sleep(200)`);
      if (ms) {
        for (let r = 0; r < 5; r++) for (const key of ["Alt+ArrowDown", "ArrowDown", "Enter", "ArrowDown"]) await Promise.all([p.page.keyboard.press(key), sleep(ms)]);
      } else {
        await page(`for (let r = 0; r < 5; r++) for (const [key, altKey] of [['ArrowDown', true], ['ArrowDown'], ['Enter'], ['ArrowDown']]) { (document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', { key, altKey: !!altKey, bubbles: true, cancelable: true })); await sleep(0); }`);
      }
      const landed = `[3, 4, 5, 6, 7].every((r, k) => window.__sheet.td(r + ':${c}').querySelector('.dlv-cell-v').textContent.trim() === ${J(want)}[k])`;
      const all = await p.until(landed, 60_000).then(() => true, () => false);
      await page(`await rest(); await sleep(1500);`);
      const now = await rows();
      const [on, list] = await page(`return [document.activeElement?.dataset?.cell ?? document.activeElement?.className ?? null, !!document.querySelector('.dlv-list-menu')]`);
      const ok = all && J(now) === J(want) && on === `8:${c}` && !list;
      steps[name] = [`inView=${ok}`, `rows=${now.slice(0, 5)}`, ...(ok ? [] : [`was=${was}`, `want=${want}`, `now=${now}`, `on=${on}`, `list=${list ? "open" : "none"}`])];
      if (p.errors.length) throw new Error(p.errors[0]);
    } catch (e) {
      steps[`${name}-error`] = [String(e?.message ?? e).slice(0, 300)];
    } finally {
      await p.ctx.close();
    }
  }
}

/**
 * A cell's list opened by Alt+ArrowDown or by its button, then closed by a press (a tap, on a touch screen) on another
 * cell, on the sheet's foot past its tabs, or on the formula bar. The focus is on a cell again, the grid where it was, and
 * an arrow moves the selection at once (#83585 P2: the focus was on nothing, and no key did anything). The bar pressed has
 * the focus itself, and an arrow leaves the selection.
 */
async function listAway(browser, view, demo, scheme, steps, prefix) {
  if (STEPS.length && !STEPS.includes("away")) return;
  const p = await openPage(browser, view, scheme);
  const at = `${prefix}away`;
  try {
    await openExpanded(p, demo, scheme, demo.file.hung);
    await p.run(DRIVE(EXPANDED));
    const page = (code) => p.run(`(async () => { const { wrap, td, frame, sleep, rest, port, at, middle } = window.__sheet; ${code} })()`);
    const list = `[...document.querySelectorAll('.dlv-list-menu')].find((e) => e.getClientRects().length)`;
    const press = (x, y) => (view.coarse ? p.page.touchscreen.tap(x, y) : p.page.mouse.click(x, y));
    const root = `document.querySelector(${J(EXPANDED)})`;
    const targets = {
      cell: `const b = td('12:4').getBoundingClientRect(); return [b.left + 12, b.top + b.height / 2]`,
      foot: `const f = ${root}.querySelector('.dlv-sheet-foot').getBoundingClientRect(), t = [...${root}.querySelectorAll('.dlv-sheet-foot .dlv-tab')].at(-1).getBoundingClientRect(); return [Math.min(t.right + 12, f.right - 4), f.top + f.height / 2]`,
      bar: `const b = ${root}.querySelector('.dlv-formula input.dlv-input').getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]`,
    };
    for (const how of ["key", "button"]) for (const [what, where] of Object.entries(targets)) {
      await p.page.mouse.click(...(await page(`return middle('9:3')`)));
      await p.until(`!!window.__sheet.td('9:3').querySelector('.dlv-list-btn') && document.activeElement === window.__sheet.td('9:3')`, 60_000);
      await page(still(`td('9:3').querySelector('.dlv-list-btn')`));
      if (how === "key") {
        await p.page.keyboard.press("Alt+ArrowDown");
        await p.until(`document.activeElement?.closest('.dlv-list-menu [role^=menuitem]')`, 60_000);
      } else await openFrom(p, page, `td('9:3').querySelector('.dlv-list-btn')`);
      await p.until(`!!${list}`, 60_000);
      await page(still(list));
      const from = await page(`return at()`);
      const [x, y] = await page(where);
      const under = await page(`return !!document.elementFromPoint(${x}, ${y})?.closest('.dlv-list-menu')`);
      if (under) throw new Error(`${how} ${what}: the list lies over what is pressed`);
      await press(x, y);
      await p.until(`!${list}`, 60_000);
      const read = `(() => { const a = document.activeElement; return [a?.dataset?.cell ?? null, a?.className ?? a?.tagName ?? null, [...document.querySelectorAll(${J(`${EXPANDED} td[aria-selected=true]`)})].map((e) => e.dataset.cell).join()]; })()`;
      await page(`await rest(); await sleep(300);`);
      const [cell, on, picked] = await p.run(read), to = await page(`return at()`);
      const bar = /dlv-input/.test(on ?? "");
      let ok = (what === "bar" ? bar && picked === "9:3" : cell !== null && cell === picked) && to[0] === from[0] && to[1] === from[1], after = null;
      if (ok) {
        const [r, c] = picked.split(":").map(Number);
        await p.page.keyboard.press("ArrowDown");
        await page(`await rest(); await sleep(200);`);
        after = await p.run(read);
        ok = bar ? J(after) === J([null, on, picked]) : after[0] === `${r + 1}:${c}` && after[2] === after[0];
      }
      steps[`${at}-${how}-${what}`] = [`inView=${ok}`, `focus=${bar ? "the bar" : (cell ?? on)}`, `picked=${picked}`, `then=${after?.[2] ?? ""}`, ...(ok ? [] : [`scroll=${from}>${to}`, `after=${J(after)}`])];
    }
    if (p.errors.length) throw new Error(p.errors[0]);
  } catch (e) {
    steps[`${at}-error`] = [String(e?.message ?? e).slice(0, 300)];
  } finally {
    await p.ctx.close();
  }
}

/**
 * Cells wider than the room the heads and the panes leave (WIDE_COLS), and narrower ones between them. The arrows across
 * them all and back: each shows whole, a wider one from its start. Then a press (a tap, on a touch screen) near the end of
 * each wide one, its end just in view: the grid stays, and an arrow away and back shows it from its start. A drag down the
 * widest column at several speeds, its far end in view: the grid stays at every frame (#58625 P2-1: it went 198px, the
 * last cell's reveal carried out once the next was pressed). Then the widest reached with a key, its far end scrolled to:
 * a menu's command (a right-click's Copy, View's Gridlines) leaves the grid there, and one run with the cell out of sight
 * shows it from its start. And the fill handle let go down that column, and double-clicked. Then the presses, drags and
 * menus again with that far end `MIDS` in from the view's edge, where a browser's own reveal takes it out to the edge
 * (126 and 376px, #79510 M1), and in a frozen row. A cell wider than the room stays to the pixel (`STAYS`); one that fits may
 * have what of its scroll margin is out of view brought in (`MARGIN`).
 */
const MARGIN = 24;
const STAYS = 1;
/** How far in from the scroller's right edge a wide cell's far end is put, where the room has that much and some to press. */
const MIDS = [150, 400];
/**
 * What a step for cells wider than the room says on a tablet, which has the room for the widest (650px of it with two columns
 * frozen too). On any other view the widest never fits: its column's width was not drawn, and the run fails.
 */
const fits = (view, room) => {
  if (view.id !== "tablet") throw new Error(`the widest cell fits the room on ${view.id}, ${room}px: its column's width not drawn`);
  return ["inView=true", `skipped=the widest cell fits the room, ${room}px`];
};
/** Whether cell `k` is wider than the room the heads and the panes leave, and that room, in the page. */
const ROOM = (k) => `(() => { const w = wrap(), left = Math.max(...[...w.querySelectorAll('.dlv-corner, thead th[data-col]')].filter((e) => e.matches('.dlv-corner') || getComputedStyle(e).left !== 'auto').map((e) => e.getBoundingClientRect().right)); const room = port().right - left; return [td(${J(k)}).getBoundingClientRect().width > room, Math.round(room)]; })()`;
async function wideSteps({ p, page, pick, note }, name, root, view) {
  if (name === "wide-frozen") await p.until(STUCK(root), 15_000);
  const settle = () => page(`await rest()`);
  const wide = Object.keys(WIDE_COLS).map(Number);
  /** Cell `k`'s end put `inset` px inside the scroller, the sheet at its top: where to press it, near its end. */
  const farEnd = async (k, inset = 30) => page(`
    const w = wrap(); w.scrollTo(w.scrollLeft, 0); await frame();
    w.scrollBy(td(${J(k)}).getBoundingClientRect().right - port().right + ${inset}, 0); await rest();
    const off = port().right - td(${J(k)}).getBoundingClientRect().right - ${inset};
    if (Math.abs(off) > 1.5) throw new Error('the end of ${k} not ${inset}px in: ' + off);
    const b = td(${J(k)}).getBoundingClientRect(), x = b.right - 45, y = b.top + b.height / 2;
    if (!td(${J(k)}).contains(${UNDER}(x, y))) throw new Error('nothing of ${k} to press at ' + x + ',' + y);
    return [x, y];`);

  const [wider, room] = await page(`return ${ROOM("5:3")}`);
  if (!wider) return note(`${name}-skipped`, fits(view, room));
  const mids = MIDS.filter((px) => px <= room - 60);

  const missed = [], wides = [];
  const landed = async (key, k) => {
    await p.page.keyboard.press(key);
    await settle();
    const x = await p.run(REVEAL_READ(root));
    if (x.active !== k || covered(`clear=${x.clear}`) || !(x.inView || x.clear === "start")) missed.push(`${key}>${k}: active=${x.active} clear=${x.clear} scroll=${x.scroll}`);
    if (wide.includes(Number(k.split(":")[1]))) wides.push(`${key}>${k}:${x.clear}`);
  };
  await pick("5:2");
  for (let c = 3; c <= 14; c++) await landed("ArrowRight", `5:${c}`);
  for (let c = 13; c >= 2; c--) await landed("ArrowLeft", `5:${c}`);
  note(`${name}-arrows`, [`inView=${missed.length === 0}`, ...wides, ...missed.map((m) => `missed ${m}`)]);

  // Each on a row of its own: two at one place are a double click, which opens the editor.
  missed.length = wides.length = 0;
  const presses = [];
  const press = async (k, inset) => {
    const [x, y] = await farEnd(k, inset);
    const from = await page(`return at()`);
    const [held] = await page(`return ${ROOM(k)}`);
    if (view.coarse) await p.page.touchscreen.tap(x, y);
    else await p.page.mouse.click(x, y);
    await p.until(`window.__sheet.td(${J(k)}).getAttribute('aria-selected') === 'true'`, 5000);
    await settle();
    await sleep(100);
    const to = await page(`return typing() ? null : at()`);
    const jump = to ? Math.round(to[0] - from[0]) : NaN;
    if (!(Math.abs(jump) <= (held ? STAYS : MARGIN))) missed.push(`press ${k}: ${to ? `jump ${jump}` : "an editor open"}`);
    return jump;
  };
  for (const [i, c] of wide.entries()) {
    const k = `${4 + 3 * i}:${c}`;
    presses.push(`${WIDE_COLS[c]}ch:${await press(k)}`);
    await landed("ArrowDown", `${5 + 3 * i}:${c}`);
    await landed("ArrowUp", k);
  }
  note(`${name}-press`, [`inView=${missed.length === 0}`, `jumps=${presses.join(" ")}`, ...wides, ...missed.map((m) => `missed ${m}`)]);

  missed.length = presses.length = 0;
  for (const [i, px] of mids.entries()) {
    for (const k of [`${5 + 3 * i}:3`, ...(name === "wide-frozen" ? [`${i}:3`] : [])]) {
      presses.push(`${k}@${px}:${await press(k, px)}`);
      await sleep(600);
    }
  }
  // A phone's panes leave no room for any of them: nothing pressed, nothing said.
  if (mids.length) note(`${name}-press-mid`, [`inView=${missed.length === 0}`, `room=${room}`, `jumps=${presses.join(" ")}`, ...missed]);

  missed.length = 0;
  const drags = [];
  for (const [speed, px] of [...[150, 300, 450, 600, 900, 1200, 1800, 2400].map((v) => [v, 30]), ...mids.flatMap((px) => [[300, px], [1200, px]])]) {
    for (let i = 0; i < 2; i++) {
      const [x, y] = await farEnd("5:3", px);
      const foot = await page(`const b = td('12:3').getBoundingClientRect(); return b.top + b.height / 2`);
      // The furthest the grid stands from where it was at any frame of the drag, and after it.
      await page(`const from = wrap().scrollLeft; window.__drag = { on: true, most: 0 }; const look = () => { const D = window.__drag; D.most = Math.max(D.most, Math.abs(wrap().scrollLeft - from)); if (D.on) requestAnimationFrame(look); }; look();`);
      await p.page.mouse.move(x, y);
      await p.page.mouse.down();
      const start = Date.now();
      for (let to = y; to < foot; ) {
        await sleep(8);
        to = Math.min(foot, y + (speed * (Date.now() - start)) / 1000);
        await p.page.mouse.move(x, to);
      }
      await p.page.mouse.up();
      await settle();
      const [most, picked] = await page(`await sleep(60); window.__drag.on = false; await frame(); return [window.__drag.most, [5, 12].every((r) => td(r + ':3').getAttribute('aria-selected') === 'true')]`);
      drags.push(`${speed}${px === 30 ? "" : `@${px}`}:${Math.round(most)}${picked ? "" : "!"}`);
      if (most > STAYS || !picked) missed.push("drag");
    }
  }
  const dragged = missed.filter((m) => m === "drag").length;
  note(`${name}-drag`, [`inView=${dragged === 0}`, `jumped=${dragged} of ${drags.length}`, `most=${drags.join(" ")}`]);

  // Reached with a key, which lets go of the cell pressed; its row in view beside it.
  const reach = async (inset) => {
    await pick("5:2");
    await p.page.keyboard.press("ArrowRight");
    await settle();
    return farEnd("5:3", inset);
  };
  const gridlinesItem = async () => (root === EXPANDED ? fromView(p, "Gridlines") : viewMenu(p, "Gridlines"));
  const stays = async (what, run, inset) => {
    const [x, y] = await reach(inset);
    const from = await page(`return at()[0]`);
    await run(x, y);
    await p.until(`!document.querySelector('[role=menu]')`, 5000);
    await settle();
    const [to, on] = await page(`await sleep(300); return [at()[0], document.activeElement === td('5:3')]`);
    note(`${name}-${what}${inset ? `-${inset}` : ""}`, [`inView=${Math.abs(to - from) <= STAYS && on}`, `jump=${Math.round(to - from)}`, `focused=${on}`]);
  };
  const copy = async (x, y) => {
    await p.page.mouse.click(x, y, { button: "right" });
    const [ix, iy] = await p.until(`(() => { const e = [...document.querySelectorAll('[role=menu] [role^=menuitem]')].find((x) => x.getClientRects().length && (x.querySelector('.dlv-mi-t') ?? x).textContent.trim() === 'Copy'); if (!e) return null; const b = e.getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`, 5000);
    await sleep(250);
    await p.page.mouse.click(ix, iy);
  };
  for (const px of [undefined, ...mids]) {
    await stays("menu-copy", copy, px);
    await stays("menu-bar", gridlinesItem, px);
  }
  await reach();
  await page(`wrap().scrollTo(wrap().scrollWidth, wrap().scrollHeight); await rest();`);
  await gridlinesItem();
  await settle();
  const back = await page(`await sleep(300); return at()`);
  const shown = await p.run(REVEAL_READ(root));
  note(`${name}-menu-away`, [`inView=${shown.active === "5:3" && (shown.clear === "start" || shown.clear === "111")}`, `clear=${shown.clear}`, `scroll=${back.map(Math.round).join("/")}`]);

  const [x, y] = await farEnd("5:3");
  await p.page.mouse.click(x, y);
  await settle();
  const [hx, hy, tx, ty] = await page(`const h = td('5:3').querySelector('.dlv-fill-handle').getBoundingClientRect(), b = td('8:3').getBoundingClientRect(); return [h.left + h.width / 2, h.top + h.height / 2, b.right - 45, b.top + b.height / 2]`);
  const from = await page(`return at()[0]`);
  await p.page.mouse.move(hx, hy);
  await p.page.mouse.down();
  for (let i = 1; i <= 8; i++) {
    await p.page.mouse.move(hx + ((tx - hx) * i) / 8, hy + ((ty - hy) * i) / 8);
    await sleep(16);
  }
  await p.page.mouse.up();
  await p.until(`window.__sheet.td('8:3').getAttribute('aria-selected') === 'true'`, 10_000);
  await settle();
  const jump = Math.round((await page(`await sleep(200); return at()[0]`)) - from);
  note(`${name}-fill`, [`inView=${Math.abs(jump) <= STAYS}`, `jump=${jump}`]);

  // Double-clicked: filled down to where the column beside it ends, the last row shown, the grid no further across.
  await p.page.mouse.click(...(await farEnd("9:3")));
  await settle();
  const [dx, dy] = await page(`${still("td('9:3').querySelector('.dlv-fill-handle')")} const h = td('9:3').querySelector('.dlv-fill-handle').getBoundingClientRect(); return [h.left + h.width / 2, h.top + h.height / 2]`);
  const stood = await page(`return at()[0]`);
  await p.page.mouse.dblclick(dx, dy);
  await p.until(`window.__sheet.td('39:3').getAttribute('aria-selected') === 'true'`, 10_000);
  await settle();
  const [far, words] = await page(`await sleep(300); const b = td('39:3').getBoundingClientRect(); return [at()[0], b.bottom <= port().bottom + 1]`);
  note(`${name}-fill-double`, [`inView=${Math.abs(far - stood) <= STAYS && words}`, `jump=${Math.round(far - stood)}`]);
}

/**
 * A value chosen from a wide cell's own list, past two frozen rows and columns, the cell reached with a key and its far end
 * then scrolled to 30px and `MIDS` in: the grid stays (it went to the cell's start, #79510 M2), the cell takes the value and
 * the focus. By a click, then by End or Down and Enter, whose keys are the list's alone: no editor opens in the cell
 * (`typing`), nor is another picked (#80783 P2). Chosen with the cell scrolled out of sight under the list, it shows from
 * its start.
 */
async function wideChoice({ p, page, pick, note }, root, view) {
  await p.until(STUCK(root), 15_000);
  const [wider, room] = await page(`return ${ROOM("5:3")}`);
  if (!wider) return note("wide-list-skipped", fits(view, room));
  const item = (words) => `(() => { const e = [...document.querySelectorAll('.dlv-list-menu [role^=menuitem]')].find((x) => x.getClientRects().length && x.textContent.trim() === ${J(words)}); if (!e) return null; const b = e.getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`;
  const held = () => page(`return td('5:3').querySelector('.dlv-cell-v').textContent.trim()`);
  /** `words` clicked in the list, or what `key` goes to there taken by Enter. */
  const choose = async (words, inset, { away, key } = {}) => {
    await pick("5:2");
    await p.page.keyboard.press("ArrowRight");
    await p.until(`!!window.__sheet.td('5:3').querySelector('.dlv-list-btn')`, 8000);
    // The list's button comes with a reveal of its own: the grid at rest first.
    await page(`${still("td('5:3').querySelector('.dlv-list-btn')")} wrap().scrollBy(td('5:3').getBoundingClientRect().right - port().right + ${inset}, 0); await rest();`);
    await openFrom(p, page, `td('5:3').querySelector('.dlv-list-btn')`);
    await p.until(item(words ?? "Open"), 5000);
    await sleep(400);
    const from = await page(`return at()[0]`);
    if (key) {
      await p.page.keyboard.press(key);
      words = await p.until(`document.activeElement?.closest('.dlv-list-menu [role^=menuitem]')?.textContent.trim()`, 5000);
      if (words === (await held())) throw new Error(`${key} went to ${words}, which the cell holds already`);
    }
    if (away) await page(`wrap().scrollTo(wrap().scrollWidth, wrap().scrollHeight); await rest();`);
    // The list goes out of sight with its button: chosen by script then.
    if (key) await p.page.keyboard.press("Enter");
    else if (away) await p.run(`([...document.querySelectorAll('.dlv-list-menu [role^=menuitem]')].find((x) => x.textContent.trim() === ${J(words)}).click(), true)`);
    else await p.page.mouse.click(...(await p.until(item(words), 5000)));
    await p.until(`window.__sheet.td('5:3').querySelector('.dlv-cell-v').textContent.trim() === ${J(words)}`, 10_000);
    await page(`await rest(); await sleep(400);`);
    return [...(await page(`return [Math.round(at()[0] - ${from}), document.activeElement === td('5:3'), typing()]`)), words];
  };
  const values = ["Open", "Held", "Closed"];
  const insets = [30, ...MIDS.filter((v) => v <= room - 60)];
  const said = (what, [jump, on, typed, chosen]) => note(`wide-list-${what}`, [`inView=${Math.abs(jump) <= STAYS && on && !typed}`, `jump=${jump}`, `focused=${on}`, `editor=${typed ? "open" : "none"}`, `chosen=${chosen}`]);
  for (const [i, px] of insets.entries()) said(px, await choose(values[i], px));
  // End goes to the last value, Down to one before it: each finds the cell holding another.
  for (const px of insets) for (const key of ["End", "ArrowDown"]) said(`${key}-${px}`, await choose(null, px, { key }));
  await choose("Closed", 30, { away: true });
  const shown = await p.run(REVEAL_READ(root));
  note("wide-list-away", [`inView=${shown.focus === "5:3" && shown.clear === "start"}`, `clear=${shown.clear}`, `scroll=${shown.scroll}`]);
}

/**
 * C5 stretched to D7 with a pointer, C6:C9 merged and D wider than the room, its far end in view: the range takes the merge
 * in whole, so D9 is its far corner, and the grid stays (it went to D9's start, 191-241px). By Shift+click, and by a drag, the
 * grid scrolled under it (a phone shows no more of the two columns at once), D's end 30px and `MIDS` in; then
 * Shift+ArrowDown shows D10 from its start.
 */
async function mergedStretch({ p, page, pick, note }, view) {
  const settle = () => page(`await rest()`);
  const farEnd = (px) => `wrap().scrollBy(td('6:3').getBoundingClientRect().right - port().right + ${px}, 0); await rest(); const b = td('6:3').getBoundingClientRect(); return [b.right - 45, b.top + b.height / 2, at()[0]];`;
  const [wider, room] = await page(`return ${ROOM("6:3")}`);
  if (!wider) return note("wide-merged-skipped", fits(view, room));
  const done = async (what, from) => {
    await p.until(`window.__sheet.td('8:3').getAttribute('aria-selected') === 'true'`, 5000);
    await settle();
    const [to, picked] = await page(`await sleep(200); return [at()[0], ['4:2', '5:2', '8:3'].every((k) => td(k).getAttribute('aria-selected') === 'true') && td('9:3').getAttribute('aria-selected') !== 'true']`);
    note(`wide-merged-${what}`, [`inView=${Math.abs(to - from) <= STAYS && picked}`, `jump=${Math.round(to - from)}`, `picked=${picked}`]);
  };
  const insets = [...MIDS.filter((px) => px <= room - 60), 30];
  const as = (what, px) => (px === 30 ? what : `${what}-${px}`);
  for (const px of insets) {
    await pick("4:2");
    const [x, y, from] = await page(farEnd(px));
    await p.page.keyboard.down("Shift");
    await p.page.mouse.click(x, y);
    await done(as("shift-click", px), from);
    if (px !== 30) await p.page.keyboard.up("Shift");
  }
  await p.page.keyboard.press("ArrowDown");
  await p.page.keyboard.up("Shift");
  await settle();
  const key = await page(`await sleep(200); const b = td('9:3').getBoundingClientRect(), k = wrap().querySelector('.dlv-corner').getBoundingClientRect(); return [td('9:3').getAttribute('aria-selected') === 'true', b.left - k.right]`);
  note("wide-merged-shift-arrow", [`inView=${key[0] && key[1] >= -1 && key[1] <= 60}`, `start=${Math.round(key[1])}`]);

  for (const px of insets) {
    await p.page.mouse.move(...(await page(`return middle('4:2')`)));
    await p.page.mouse.down();
    await settle();
    const [tx, ty, held] = await page(farEnd(px));
    await p.page.mouse.move(tx, ty - 1);
    await p.page.mouse.move(tx, ty);
    await done(as("drag", px), held);
    await p.page.mouse.up();
    await sleep(600);
  }
}
/** How many times Find jumps onto a sheet with frozen panes: the miss it had came about 1 time in 48. */
const FINDS = 12;
/** Whether step `v` failed: never read, or its cell not shown whole and clear, moved, or a scroll undone. */
const failed = (v) => Array.isArray(v) && (!v.some((w) => /^inView=/.test(w)) || v.some((w) => w === "inView=false" || w === "editor=not opened" || w === "stands=false" || w === "reached=false" || covered(w) || (/^(misses|moved)=/.test(w) && Number(w.split("=")[1]) >= 1)));

/**
 * Screenshots for a visual sign-off, Dark and Light (`--shots`): on desktop and ipad the inline editor opened (F2) on
 * a cell scrolled away beside its thread; on tablet and phone the workbook Expanded, a cell in view double-tapped
 * open (F2 where a double tap does not open it). What each shows is read too: where the edited cell sits.
 */
async function shotSteps(browser, view, demo, engine, report) {
  const steps = {};
  for (const scheme of ["dark", "light"]) {
    const p = await openPage(browser, view, scheme);
    const name = (what) => `${engine}-${view.id}-${scheme}-${what}`;
    try {
      if (view.id === "desktop" || view.id === "ipad") {
        await openFile(p, demo, true, demo.file.editable, scheme);
        const sel = `${GRID} td[data-cell="4:3"]`;
        steps[`${scheme}-inline-away`] = await editAway(p, sel, async () => {
          const [x, y] = await p.run(`(() => { const e = document.querySelector(${J(sel)}); e.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' }); const b = e.getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
          await p.page.mouse.click(x, y);
        }, name("inline-away"));
      } else {
        await openExpanded(p, demo, scheme);
        const sel = `${EXPANDED} .dlv-grid td[data-cell="3:2"]`;
        const [x, y] = await p.run(`(() => { const e = document.querySelector(${J(sel)}); e.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' }); const b = e.getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
        await p.page.mouse.dblclick(x, y);
        let how = "double-tap";
        if (!(await p.until(`!!document.querySelector(${J(sel + " input.dlv-cell-input")})`, 3000).then(() => true, () => false))) {
          how = "F2";
          await p.page.mouse.click(x, y);
          await p.page.keyboard.press("F2");
          await p.until(`!!document.querySelector(${J(sel + " input.dlv-cell-input")})`, 5000);
        }
        await p.run(STILL);
        await sleep(200);
        const at = await p.run(`(() => { const b = document.querySelector(${J(sel)}).getBoundingClientRect(); const R = Math.round; return { cell: [b.top, b.bottom, b.left, b.right].map(R).join(","), window: innerWidth + "x" + innerHeight, inView: b.top >= 0 && b.left >= 0 && b.bottom <= innerHeight && b.right <= innerWidth, focus: document.activeElement?.classList?.contains("dlv-cell-input") ?? false }; })()`);
        steps[`${scheme}-editor-open`] = [`opened=${how}`, `focus=${at.focus}`, `inView=${at.inView}`, `cell=${at.cell}`, `window=${at.window}`];
        if (SHOTS) await p.page.screenshot({ path: join(resolve(SHOTS), `${name("editor-open")}-${LABEL}.png`) });
        // The same cell's editor once the grid is scrolled to its far corner: it shows in the grid's scroller.
        await p.page.keyboard.press("Escape");
        await p.until(`!document.querySelector(${J(sel + " input.dlv-cell-input")})`, 5000);
        await p.run(`(() => { const w = document.querySelector(${J(`${EXPANDED} .dlv-grid-wrap`)}); w.scrollTo(w.scrollWidth, w.scrollHeight); return true; })()`);
        await p.run(STILL);
        await p.page.keyboard.press("F2");
        await p.until(`!!document.querySelector(${J(sel + " input.dlv-cell-input")})`, 5000);
        await p.run(STILL);
        await sleep(200);
        const away = await p.run(`(() => { const w = document.querySelector(${J(`${EXPANDED} .dlv-grid-wrap`)}), r = w.getBoundingClientRect(), b = document.querySelector(${J(sel)}).getBoundingClientRect(), R = Math.round; const port = [r.top + w.clientTop, r.top + w.clientTop + w.clientHeight, r.left + w.clientLeft, r.left + w.clientLeft + w.clientWidth]; return { cell: [b.top, b.bottom, b.left, b.right].map(R).join(","), port: port.map(R).join(","), scroll: R(w.scrollTop) + "," + R(w.scrollLeft), inView: b.top >= port[0] - 1 && b.bottom <= port[1] + 1 && b.left >= port[2] - 1 && b.right <= port[3] + 1 }; })()`);
        steps[`${scheme}-editor-away`] = [`inView=${away.inView}`, `scroll=${away.scroll}`, `cell=${away.cell}`, `port=${away.port}`, `clear=${await p.run(CLEAR(sel))}`];
        if (SHOTS) await p.page.screenshot({ path: join(resolve(SHOTS), `${name("editor-away")}-${LABEL}.png`) });
      }
    } catch (e) {
      steps[`${scheme}-error`] = [String(e?.message ?? e).slice(0, 300)];
    } finally {
      await p.ctx.close();
    }
    if (arg("everywhere", "1") !== "0") await everywhere(browser, view, demo, scheme, steps, `${scheme}-`);
  }
  report.dom.push({ label: LABEL, engine, view: `${view.id}/shots`, steps });
  console.log(`${LABEL} ${engine} ${view.id} SHOTS ${J(steps)}`);
  const bad = Object.entries(steps).filter(([k, v]) => failed(v) || /(^|-)error$/.test(k));
  console.log(`${LABEL} ${engine} ${view.id} SHOTS_FAILED ${bad.length} of ${Object.keys(steps).length} ${J(Object.fromEntries(bad))}`);
  if (Object.keys(steps).some((k) => k.endsWith("-error")) || (STRICT_REVEAL && Object.values(steps).some(failed))) report.shotsFailed = (report.shotsFailed ?? 0) + 1;
}

/** View › `words`, from the menu bar or, where the menus are folded, from Menus. */
async function fromView(p, words) {
  const item = (words) => `[...document.querySelectorAll('[role=menu] [role^=menuitem]')].find((x) => x.getClientRects().length > 0 && x.textContent.trim() === ${J(words)})`;
  const press = async (expr) => {
    await p.until(`!!(${expr})`, 8000);
    await p.run(`new Promise((d) => setTimeout(d, 250))`);
    await p.run(`((${expr})?.click(), true)`);
  };
  const bar = `[...document.querySelectorAll(${J(`${EXPANDED} .dlv-sheet-menubar .dlv-mb-t`)})].find((b) => b.getClientRects().length > 0 && b.textContent.trim() === 'View')`;
  if (await p.run(`!!(${bar})`)) await press(bar);
  else {
    await press(`document.querySelector(${J(`${EXPANDED} .dlv-mb-compact`)})`);
    await press(item("View"));
  }
  await press(item(words));
}
/** View › Zoom › `pct`. */
async function zoomTo(p, pct) {
  await fromView(p, `${pct}%`);
  await p.until(`Math.abs(Number(getComputedStyle(document.querySelector(${J(`${EXPANDED} table.dlv-grid`)})).zoom) - ${pct / 100}) < 0.001`, 8000);
  await p.run(STILL);
  await sleep(300);
}

/** View › Gridlines, on or off. */
async function gridlines(p, on) {
  const off = `document.querySelector(${J(`${EXPANDED} table.dlv-grid`)}).classList.contains('is-nogrid')`;
  if ((await p.run(off)) === !on) return;
  await fromView(p, "Gridlines");
  await p.until(`${off} === ${!on}`, 8000);
  await p.run(STILL);
  await sleep(300);
}

/** The grid's scroller, where the last frozen row and column end, and the merged line that runs past the panes. */
const PANES = `(() => {
  const w = document.querySelector(${J(`${EXPANDED} .dlv-grid-wrap`)});
  const r = w.getBoundingClientRect();
  const row = w.querySelector('tbody tr[data-r="2"]>th').getBoundingClientRect(), col = w.querySelector('thead th[data-col="0"]').getBoundingClientRect();
  const line = w.querySelector('td[data-cell="1:0"]').getBoundingClientRect();
  return { line: { x: line.left, top: line.top, bottom: line.bottom }, x: r.left + w.clientLeft, y: r.top + w.clientTop, w: w.clientWidth, h: w.clientHeight, bottom: row.bottom, right: col.right, most: [w.scrollWidth - w.clientWidth, w.scrollHeight - w.clientHeight] };
})()`;
const CORNER_HITS = `(() => { const bad = []; for (const r of [0, 2]) { const b = document.querySelector(${J(EXPANDED)} + ' .dlv-grid td[data-cell="' + r + ':0"]').getBoundingClientRect(); const at = ${UNDER}(b.left + b.width / 2, b.top + b.height / 2)?.closest('td,th'); if (at?.dataset.cell !== r + ':0') bad.push(r + ':0>' + (at?.dataset.cell ?? at?.tagName)); } return bad; })()`;

/** The header's cells (row 3, those whole in view) with no black line along their top edge. */
async function blackTops(p) {
  const boxes = await p.run(`(() => {
    const w = document.querySelector(${J(`${EXPANDED} .dlv-grid-wrap`)}).getBoundingClientRect();
    return [...document.querySelectorAll(${J(`${EXPANDED} .dlv-grid tr[data-r="2"]>td`)})]
      .map((c) => ({ at: c.dataset.cell, b: c.getBoundingClientRect(), own: (c.getAttribute('style') ?? '').includes('--cb-t') }))
      .filter((c) => c.own && c.b.right < Math.min(w.right, innerWidth) - 2)
      .map((c) => ({ at: c.at, x: c.b.left + 6, y: c.b.top - 2, width: c.b.width - 12, height: 4 }));
  })()`);
  const bare = boxes.length ? [] : ["none in view"];
  for (const { at, ...clip } of boxes) {
    const img = pngPixels(await p.page.screenshot({ clip }));
    let dark = 0;
    for (let x = 0; x < img.w; x++) dark += Array.from({ length: img.h }, (_, y) => Math.max(...img.rgb(x, y))).some((v) => v < 90) ? 1 : 0;
    if (dark < img.w * 0.95) bare.push(at);
  }
  return bare;
}

/** Frozen panes over a scrolled grid, each view at each zoom, Dark and Light (`--mode freeze`). */
async function freezeSteps(browser, view, demo, engine, report) {
  for (const scheme of ["dark", "light"]) {
    const p = await openPage(browser, view, scheme);
    const steps = {};
    try {
      await openExpanded(p, demo, scheme, demo.file.bordered);
      await p.until(`[...document.querySelectorAll(${J(`${EXPANDED} .dlv-grid-wrap style`)})].some((s) => s.textContent.includes('position:sticky;top:'))`, 15_000);
      for (const pct of arg("zooms", "100,75,90,125,150").split(",").map(Number)) {
        if (pct !== 100) await zoomTo(p, pct);
        for (const lines of pct === 100 ? [true, false] : [true]) {
          await p.run(`(document.querySelector(${J(`${EXPANDED} table.dlv-grid`)}).classList.toggle('is-nogrid', ${!lines}), true)`);
          const at = async (x, y) => {
            await p.run(`(() => { const w = document.querySelector(${J(`${EXPANDED} .dlv-grid-wrap`)}); w.scrollTo(${x}, ${y}); return true; })()`);
            await p.run(`new Promise((d) => requestAnimationFrame(() => requestAnimationFrame(d)))`);
          };
          await at(3, 3);
          const g = await p.run(PANES);
          const clip = { x: Math.ceil(g.x), y: Math.ceil(g.y), width: Math.floor(g.w) - 1, height: Math.floor(g.h) - 1 };
          const picture = async () => pngPixels(await p.page.screenshot({ clip }));
          // Each move is held to the grid scrolled 3px the same way, never to it unscrolled: a head sits a hair lower until
          // it sticks. Anything that shows through differs between the two, whatever is under the panes at either.
          const stills = {};
          for (const [way, x, y] of [["down", 0, 3], ["across", 3, 0], ["both", 3, 3]]) {
            await at(x, y);
            stills[way] = await picture();
          }
          const still = stills.down;
          const k = still.w / clip.width;
          const [down, across] = [Math.floor((g.bottom - pct / 100 - clip.y) * k), Math.floor((g.right - pct / 100 - clip.x) * k)];
          // Up to the line the panes share with the cells past them, which is those cells' own.
          // Down: the heads and the frozen rows, all the way across. Across: the heads and the frozen column, all the way
          // down. Both: where they meet.
          const moves = [...[7, 12.5, 24, 37, 100.5, 311, 500].map((y) => ["down", 0, y, still.w, down]), ...[13, 40.5, 72, 190].map((x) => ["across", x, 0, across, still.h]), ...[[31, 47], [120.5, 260], [240, 505]].map(([x, y]) => ["both", x, y, across, down])];
          // The merged line (A2:F2) scrolls across with its columns, by design: its row is read going down only.
          const [lx, l0, l1] = [Math.floor((g.line.x - 1 - clip.x) * k), Math.floor((g.line.top - 1 - clip.y) * k), Math.ceil((g.line.bottom + 1 - clip.y) * k)];
          const bad = [];
          for (const [way, x, y, w, h] of moves) {
            await at(x, y);
            const now = await picture();
            let n = 0;
            let most = 0;
            const rows = new Map();
            const cols = new Map();
            for (let j = 0; j < h; j++)
              for (let i = 0; i < w; i++) {
                if (way !== "down" && j >= l0 && j < l1 && i >= lx) break;
                const d = apart(now.rgb(i, j), stills[way].rgb(i, j));
                if (d <= 12) continue;
                n++;
                most = Math.max(most, d);
                rows.set(j, (rows.get(j) ?? 0) + 1);
                cols.set(i, (cols.get(i) ?? 0) + 1);
              }
            const top = (m) => [...m].sort((a, b) => b[1] - a[1]).slice(0, 5).map(([q, c]) => `${Math.round((q / k) * 10) / 10}:${c}`).join(" ");
            if (n) bad.push(`${x},${y} ${n}px (most ${most}; y ${top(rows)}; x ${top(cols)})`);
          }
          // At rest every border of the file is in sight: the black line over the header (A3:T3), under a merged line that
          // runs past the panes (A2:F2), across each of its columns.
          await at(0, 0);
          const bare = pct === 100 ? await blackTops(p) : [];
          if (bare.length) bad.push(`no border over ${bare.join("+")}`);
          // Nor does a cell leave a mark on the merged line under it: past the 1px they share, A2's ground alone.
          const mark = await p.run(`(() => { const b = document.querySelector(${J(`${EXPANDED} .dlv-grid td[data-cell="0:0"]`)}).getBoundingClientRect(); return { x: b.left + 6, y: b.bottom + ${pct / 100}, width: b.width - 12, height: 3 }; })()`);
          const under = pngPixels(await p.page.screenshot({ clip: mark }));
          const ground = under.rgb(0, under.h - 1);
          const marked = Array.from({ length: under.h }, (_, j) => apart(under.rgb(Math.floor(under.w / 2), j), ground)).filter((d) => d > 6).length;
          if (marked > 1) bad.push(`a band ${marked}px deep under A1`);
          await at(120, 505);
          const hits = await p.run(CORNER_HITS);
          if (SHOTS) await p.page.screenshot({ path: join(resolve(SHOTS), `${engine}-${view.id}-${scheme}-frozen-${pct}${lines ? "" : "-nogrid"}-${LABEL}.png`) });
          steps[`${scheme}-${pct}${lines ? "" : "-nogrid"}`] = [`moves=${moves.length}`, `differ=${bad.length}`, `corner=${hits.length ? hits.join("+") : "own"}`, ...bad];
          if (bad.length || hits.length) report.freezeFailed = (report.freezeFailed ?? 0) + 1;
        }
      }
      // The editor opened (F2) on E10 with the grid scrolled to its far corner, then with E10 under the panes.
      await zoomTo(p, 100);
      const cell = `${EXPANDED} .dlv-grid td[data-cell="9:4"]`;
      const wrap = `document.querySelector(${J(`${EXPANDED} .dlv-grid-wrap`)})`;
      const still = () => p.run(`new Promise((d) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(d, 120))))`);
      for (const [name, away] of [["editor-away", `${wrap}.scrollTo(99999, 99999)`], ["editor-under", `(() => { const w = ${wrap}, r = w.getBoundingClientRect(), b = document.querySelector(${J(cell)}).getBoundingClientRect(); w.scrollBy(b.left - r.left - 4, b.top - r.top - 4); })()`]]) {
        await p.run(`(${wrap}.scrollTo(150, 0), true)`);
        await still();
        const [x, y] = await p.run(`(() => { const b = document.querySelector(${J(cell)}).getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
        await p.page.mouse.click(x, y);
        await p.until(`document.querySelector(${J(cell)}).getAttribute('aria-selected') === 'true'`, 5000);
        await p.run(`(${away}, true)`);
        await still();
        await p.page.keyboard.press("F2");
        await p.until(`!!document.querySelector(${J(`${cell} input.dlv-cell-input`)})`, 5000);
        await still();
        const clear = (await p.run(CLEAR(cell))) === "111";
        steps[`${scheme}-${name}`] = [`moves=1`, `differ=${clear ? 0 : 1}`, `clear=${clear}`, `scroll=${await p.run(`Math.round(${wrap}.scrollTop) + ',' + Math.round(${wrap}.scrollLeft)`)}`];
        if (!clear) report.freezeFailed = (report.freezeFailed ?? 0) + 1;
        if (SHOTS) await p.page.screenshot({ path: join(resolve(SHOTS), `${engine}-${view.id}-${scheme}-frozen-${name}-${LABEL}.png`) });
        await p.page.keyboard.press("Escape");
        await still();
      }
      if (p.errors.length) throw new Error(p.errors[0]);
    } catch (e) {
      steps[`${scheme}-error`] = [String(e?.message ?? e).slice(0, 300)];
      report.freezeFailed = (report.freezeFailed ?? 0) + 1;
    } finally {
      await p.ctx.close();
    }
    report.dom.push({ label: LABEL, engine, view: `${view.id}/freeze`, steps });
    for (const [name, words] of Object.entries(steps)) console.log(`${LABEL} ${engine} ${view.id} FREEZE ${name} ${words.slice(0, 7).join(" | ")}`);
  }
}

// ---------------------------------------------------------------------------- the panes' own lines, at every zoom and density

const WRAP = `document.querySelector(${J(`${EXPANDED} .dlv-grid-wrap`)})`;
/** The heads as they stand (each column's sides, each row's), the panes' last ones, and the scroller's own box. */
const HEADS = `(() => {
  const w = ${WRAP}, r = w.getBoundingClientRect();
  const of = (s) => [...w.querySelectorAll(s)].map((e) => [e, e.getBoundingClientRect()]);
  const c = w.querySelector('thead th.dlv-corner').getBoundingClientRect();
  return {
    port: { x: r.left + w.clientLeft, y: r.top + w.clientTop, right: Math.min(r.left + w.clientLeft + w.clientWidth, innerWidth), bottom: Math.min(r.top + w.clientTop + w.clientHeight, innerHeight) },
    corner: { left: c.left, top: c.top, right: c.right, bottom: c.bottom },
    cols: of('thead th[data-col]').map(([e, b]) => ({ i: +e.dataset.col, a: b.left, b: b.right })),
    rows: of('tbody tr>th[data-row]').map(([e, b]) => ({ i: +e.dataset.row, a: b.top, b: b.bottom })),
  };
})()`;
/** The cells' looks that are not lines (the active cell's, its heads'), out of the way of a picture read for lines. */
const PLAIN = `${EXPANDED} .dlv-grid td{outline:0!important}${EXPANDED} .dlv-sel{display:none!important}${EXPANDED} .dlv-grid td[aria-selected=true]{background-color:#fff!important}${EXPANDED} .dlv-grid th.is-on{background:#EFEFEA!important}${EXPANDED} .dlv-fill-handle{display:none!important}`;

/** Colours in words, for a check that failed. */
const inks = (px) => px.map((c) => c.map((v) => v.toString(16).padStart(2, "0")).join("")).join(" ");

/** A picture of the grid's scroller with the page's own px told into it. */
async function gridPicture(p, port) {
  const clip = { x: Math.ceil(port.x), y: Math.ceil(port.y), width: Math.floor(port.right - Math.ceil(port.x)), height: Math.floor(port.bottom - Math.ceil(port.y)) };
  const img = pngPixels(await p.page.screenshot({ clip }));
  const k = img.w / clip.width;
  const at = (x, y) => img.rgb(Math.min(img.w - 1, Math.max(0, x)), Math.min(img.h - 1, Math.max(0, y)));
  /** The pixels along `axis` from `a` to `b`, `across` px along the other: `[picture px, colour]`. */
  const along = (axis, across, a, b) => {
    const [o, q] = axis === "x" ? [clip.x, clip.y] : [clip.y, clip.x];
    const [from, to, on] = [Math.round((a - o) * k), Math.round((b - o) * k), Math.floor((across - q) * k)];
    return Array.from({ length: Math.max(0, to - from) }, (_, i) => [from + i, axis === "x" ? at(from + i, on) : at(on, from + i)]);
  };
  /** The lines met along it: each run of pixels off the ground (the commonest colour), its first pixel and its width. */
  const lines = (...how) => {
    const px = along(...how);
    const seen = new Map();
    for (const [, c] of px) seen.set(c.join(), (seen.get(c.join()) ?? 0) + 1);
    const ground = ([...seen].sort((a, b) => b[1] - a[1])[0]?.[0] ?? "255,255,255").split(",").map(Number);
    const out = [];
    let was = false;
    for (const [i, c] of px) {
      const on = apart(c, ground) > 8;
      if (on && was) out.at(-1)[1]++;
      else if (on) out.push([i, 1]);
      was = on;
    }
    return out;
  };
  return { along, lines, k };
}
const scrollGrid = async (p, x, y) => {
  await p.run(`(${WRAP}.scrollTo(${x}, ${y}), true)`);
  await p.run(`new Promise((d) => requestAnimationFrame(() => requestAnimationFrame(d)))`);
};

/**
 * Each gridline the body draws, drawn in the heads and the panes too, at the same pixels and as wide; and between the
 * panes' own rows and columns, one for each. What is missing, or not where the body's is, by name.
 */
async function missingLines(p, panes, z) {
  const h = await p.run(HEADS);
  const pic = await gridPicture(p, h.port);
  const [lastC, lastR] = [h.cols.find((c) => c.i === panes.cols - 1), h.rows.find((r) => r.i === panes.rows - 1)];
  // With rows or columns alone frozen, the other axis' panes are its heads.
  const [endX, endY] = [lastC?.b ?? h.corner.right, lastR?.b ?? h.corner.bottom];
  const cols = h.cols.filter((c) => c.i >= panes.cols && c.a > endX + 1 && c.b < h.port.right - 3);
  const rows = h.rows.filter((r) => r.i >= panes.rows && r.a > endY + 1 && r.b < h.port.bottom - 3);
  const bad = [];
  let read = 0;
  const hold = (axis, name, strips, a, b, want) => {
    if (want <= 0) return;
    const got = strips.map(([who, across]) => [who, pic.lines(axis, across, a, b)]);
    const body = got.at(-1)[1];
    for (const [who, l] of got) {
      read += want;
      if (l.length !== want) bad.push(`${name} ${who} ${l.length}/${want}`);
      else if (J(l) !== J(body)) bad.push(`${name} ${who} not the body's (${J(l.slice(0, 3))} ${J(body.slice(0, 3))})`);
    }
  };
  const over = 2.5 * z;
  const [row, col] = [rows[1] ?? rows[0], cols[0]];
  const [headY, headX] = [h.corner.top + over, h.corner.left + over];
  const frozenRows = h.rows.filter((r) => r.i < panes.rows).map((r) => [`row${r.i + 1}`, r.a + over]);
  const frozenCols = h.cols.filter((c) => c.i < panes.cols).map((c) => [`col${c.i + 1}`, c.a + over]);
  const [first, end] = [cols[0], cols.at(-1)];
  if (first) hold("x", "vertical", [["heads", headY], ...frozenRows, ["body", row.a + over]], first.a + 2, end.b + 2, cols.length);
  hold("y", "horizontal", [["heads", headX], ...frozenCols, ...(col ? [["body", col.a + over]] : [])], rows[0].a + 2, rows.at(-1).b + 2, rows.length);
  hold("x", "vertical in the panes", [["heads", headY], ...frozenRows, ["body", row.a + over]], h.corner.right + 2, endX - 4 * z, panes.cols - 1);
  hold("y", "horizontal in the panes", [["heads", headX], ...frozenCols, ...(col ? [["body", col.a + over]] : [])], h.corner.bottom + 2, endY - 4 * z, panes.rows - 1);
  return { bad, read };
}

/** The panes' rule (`--sheet-freeze`). */
const FREEZE_INK = [0xa9, 0xaf, 0xa6];
/** The panes' outer edges with the grid scrolled a little: every row's (and column's) alike, no line left standing beside one. */
async function stillLines(p, panes, z) {
  const bad = [];
  for (const [axis, x, y] of [["x", 11, 0], ["y", 0, 11]]) {
    if (!(axis === "x" ? panes.cols : panes.rows)) continue;
    await scrollGrid(p, x, y);
    const h = await p.run(HEADS);
    const pic = await gridPicture(p, h.port);
    // Along the frozen column's edge, the first rows past the panes; along the frozen rows', the first columns.
    const [edge, list, from] = axis === "x" ? [h.cols.find((c) => c.i === panes.cols - 1).b, h.rows, panes.rows] : [h.rows.find((r) => r.i === panes.rows - 1).b, h.cols, panes.cols];
    const end = axis === "x" ? h.port.bottom : h.port.right;
    const strips = list.filter((s) => s.i >= from && s.i <= from + 2 && s.a + 4 * z < end).map((s) => pic.along(axis, s.a + 2.5 * z, edge - 3 * z, edge + 2 * z).map(([, c]) => c));
    if (!strips.at(-1)?.some((c) => apart(c, FREEZE_INK) <= 12)) bad.push(`no rule ${axis === "x" ? "right of" : "under"} the panes (${inks(strips.at(-1) ?? [])})`);
    strips.slice(0, -1).forEach((s, i) => {
      if (s.some((c, j) => apart(c, strips.at(-1)[j]) > 12)) bad.push(`${axis === "x" ? "row" : "col"}${from + i + 1} at the panes' edge (${inks(s)}, another ${inks(strips.at(-1))})`);
    });
  }
  return bad;
}

/**
 * The panes' rule along its whole length, on a sheet with no border of its own: one line, through the heads and past every
 * row and column, where each gridline used to cut it. Closer to its ink than to a gridline's: Chromium at an emulated
 * density blends a px where two boxes meet.
 */
async function wholeRule(p, panes, z) {
  const h = await p.run(HEADS);
  const pic = await gridPicture(p, h.port);
  const bad = [];
  let read = 0;
  const [col, row] = [h.cols.find((c) => c.i === panes.cols - 1), h.rows.find((r) => r.i === panes.rows - 1)];
  for (const [what, axis, across, from, to] of [
    ["down the panes' side", "y", col.b - 2 * z, h.corner.top + 2 * z, Math.min(h.port.bottom, h.rows.at(-1).b) - 4 * z],
    ["along the panes' foot", "x", row.b - 2 * z, h.corner.left + 2 * z, Math.min(h.port.right, h.cols.at(-1).b) - 4 * z],
  ]) {
    const px = pic.along(axis, across, from, to);
    read += px.length;
    const cut = px.filter(([, c]) => apart(c, FREEZE_INK) > 24);
    if (cut.length) bad.push(`${what} ${cut.length}/${px.length}px off, first at ${cut[0][0]} (${inks([cut[0][1]])})`);
  }
  return { bad, read };
}

/** Each merged range's edges, read across them at every row or column it spans, held to a plain cell's edge on the same line. */
async function mergeEdges(p, z) {
  const h = await p.run(HEADS);
  const pic = await gridPicture(p, h.port);
  const cell = (a1) => [Number(a1.slice(1)) - 1, a1.charCodeAt(0) - 65];
  const merges = MERGED.map((m) => m.split(":").map(cell)).map(([[r0, c0], [r1, c1]]) => ({ r0, c0, r1, c1 }));
  const covered = (r, c) => merges.some((m) => r >= m.r0 && r <= m.r1 && c >= m.c0 && c <= m.c1);
  const row = (i) => h.rows.find((r) => r.i === i);
  const col = (i) => h.cols.find((c) => c.i === i);
  // In sight: whole in the scroller, not under what sticks before it.
  const paneEnd = { x: col(1).b, y: row(2).b };
  const rowSeen = (i) => row(i) && row(i).b < h.port.bottom - 6 * z && (i < 3 || row(i).a >= paneEnd.y - 0.5);
  const colSeen = (i) => col(i) && col(i).b < h.port.right - 6 * z && (i < 2 || col(i).a >= paneEnd.x - 0.5);
  const over = 2.5 * z;
  const reach = 5 * z;
  const bad = [];
  let read = 0;
  const same = (what, axis, edge, mine, plain) => {
    read++;
    const [a, b] = [mine, plain].map((across) => pic.along(axis, across, edge - reach, edge + reach).map(([, c]) => c));
    const off = a.filter((c, i) => apart(c, b[i]) > 12).length;
    if (off) bad.push(`${what} ${off}px off (${inks(a)}, a plain cell ${inks(b)})`);
  };
  merges.forEach((m, n) => {
    if (!colSeen(m.c0) || !rowSeen(m.r0)) return;
    const plainRow = h.rows.find((r) => r.i >= 7 && rowSeen(r.i));
    for (let r = m.r0; r <= m.r1 && plainRow; r++) {
      if (!rowSeen(r)) continue;
      same(`${MERGED[n]} right of row ${r + 1}`, "x", col(m.c1).b, row(r).a + over, plainRow.a + over);
      if (m.c0 > 0) same(`${MERGED[n]} left of row ${r + 1}`, "x", col(m.c0).a, row(r).a + over, plainRow.a + over);
    }
    for (const [side, edge, r] of [["under", row(m.r1).b, m.r1], ["over", row(m.r0).a, m.r0 - 1]]) {
      if (r < 0) continue;
      const plain = [0, 1, 4].find((c) => colSeen(c) && !covered(r, c) && !covered(r + 1, c));
      if (plain !== undefined) same(`${side} ${MERGED[n]}`, "y", edge, col(m.c0).a + over, col(plain).a + over);
    }
  });
  return { bad, read };
}

/** The workbook with merged headers scrolled across under its panes: what of them changed, and what their corner hits. */
async function mergedAcross(p, z, engine) {
  const bad = [];
  const soft = [];
  const shot = async (x) => {
    await scrollGrid(p, x, 0);
    const h = await p.run(HEADS);
    return { h, pic: await gridPicture(p, h.port) };
  };
  const still = await shot(3);
  // Up to the line the panes share with the cells past them, which is those cells' own.
  const [right, bottom] = [still.h.cols.find((c) => c.i === 1).b - z - 1 / still.pic.k, still.h.port.bottom - 2];
  const most = await p.run(`${WRAP}.scrollWidth - ${WRAP}.clientWidth`);
  for (const x of [13, 40.5, 75, 131, 260].filter((v) => v < most)) {
    const { pic } = await shot(x);
    let n = 0;
    const where = new Set();
    for (let y = still.h.port.y + 1; y < bottom; y += 1 / pic.k) {
      const [a, b] = [pic, still.pic].map((q) => q.along("x", y, still.h.port.x + 1, right));
      const off = a.flatMap(([, c], i) => (apart(c, b[i][1]) > 12 ? [i] : []));
      n += off.length;
      if (off.length) where.add(`y${(y - still.h.port.y).toFixed(2)} x${off[0]}-${off.at(-1)}/${a.length} ${inks(a.slice(Math.max(0, off[0] - 2), off[0] + 3).map(([, c]) => c))}, was ${inks(b.slice(Math.max(0, off[0] - 2), off[0] + 3).map(([, c]) => c))}`);
    }
    // At 3x WebKit softens the join of a line drawn and one left clear: a lone pixel there, a third of a px, is told, not failed.
    if (n === 1 && pic.k >= 3 && engine === "webkit") soft.push(`${[...where][0]}`);
    else if (n) bad.push(`across ${x}: ${n}px (${[...where].slice(0, 6).join(", ")})`);
    const hits = await p.run(`(() => { const bad = []; for (const c of document.querySelectorAll(${J(`${EXPANDED} .dlv-grid tr[data-r]>td`)})) { const [r, k] = c.dataset.cell.split(':').map(Number); if (r > 2 || k > 1) continue; const b = c.getBoundingClientRect(); for (const f of [0.1, 0.5, 0.9]) { const at = ${UNDER}(b.left + b.width * f, b.top + b.height * f)?.closest('td,th'); if (at !== c) bad.push(c.dataset.cell + '>' + (at?.dataset.cell ?? at?.tagName)); } } return bad; })()`);
    if (hits.length) bad.push(`across ${x}: ${hits.join("+")}`);
  }
  // The first row past the panes, beside the frozen column: as the rows after the merge below it.
  const { h, pic } = await shot(75);
  const edge = h.cols.find((c) => c.i === 1).b;
  const [first, other] = [3, 8].map((i) => pic.along("x", h.rows.find((r) => r.i === i).a + 2.5 * z, edge - 3 * z, edge + z).map(([, c]) => c));
  if (first.some((c, i) => apart(c, other[i]) > 12)) bad.push(`row4 at the panes' edge (${inks(first)}, row9 ${inks(other)})`);
  return { bad, soft };
}

/** The file's own black borders, in the frozen column and the body: each one line, as wide as the heads' gridline on that edge, never two beside each other. */
async function blackLines(p, z) {
  const h = await p.run(HEADS);
  const pic = await gridPicture(p, h.port);
  const col = (i) => h.cols.find((c) => c.i === i);
  const rows = h.rows.filter((r) => r.i >= 5 && r.i <= 10 && r.b < h.port.bottom - 6 * z);
  const bad = [];
  let read = 0;
  const hold = (what, axis, across, edge) => {
    read++;
    const wide = pic.lines(axis, (axis === "x" ? h.corner.top : h.corner.left) + 2.5 * z, edge - 5 * z, edge + 5 * z)[0]?.[1];
    const px = pic.along(axis, across, edge - 5 * z, edge + 5 * z).map(([, c]) => Math.max(...c) < 128);
    const n = px.filter(Boolean).length;
    if (n !== wide || px.lastIndexOf(true) - px.indexOf(true) + 1 !== n) bad.push(`${what} ${px.map((v) => (v ? "#" : ".")).join("")} (a gridline: ${wide})`);
  };
  for (const r of rows) {
    hold(`A${r.i + 1} under`, "y", col(0).a + 2.5 * z, r.b);
    hold(`B${r.i + 1} under`, "y", col(1).a + 2.5 * z, r.b);
    hold(`B${r.i + 1} right`, "x", r.a + 2.5 * z, col(1).b);
  }
  return { bad, read };
}

/**
 * At 3x WebKit softens the join of a line drawn and one left clear, or one scrolled under it, at some zooms: a lone pixel
 * there, a third of a px. Whether what differs (picture px, `[x, y]`) is no more than that: four at most, none within
 * three px of another, so never a piece of a line, a digit or a border.
 */
const joinsOnly = (px, k, engine) => engine === "webkit" && k >= 3 && px.length <= 4 && px.every(([x, y], i) => px.every(([u, v], j) => i === j || Math.max(Math.abs(x - u), Math.abs(y - v)) > 3));

/**
 * The heads and the panes with the grid scrolled under them: the same pixels wherever it is, and their cells what a point
 * in them hits. With `merges`, those that run out of the panes on the way it scrolls go with it, by design: their rows (or
 * columns) are left out, and nothing else is. `aside`: how far it stands scrolled the other way meanwhile.
 * What `joinsOnly` lets by is told in `soft`.
 */
async function panesHold(p, panes, z, engine, merges = [], aside = 0, far = [7, 12.5, 24, 37, 53, 79, 100.5, 311]) {
  const bad = [];
  const soft = [];
  const spans = merges.map(rangeOf);
  const shot = async (x, y) => {
    await scrollGrid(p, x, y);
    const h = await p.run(HEADS);
    return { h, pic: await gridPicture(p, h.port) };
  };
  for (const [axis, n] of [["y", panes.rows], ["x", panes.cols]]) {
    if (!n) continue;
    const to = (d) => (axis === "y" ? [aside, d] : [d, aside]);
    const loose = spans.filter((m) => (axis === "y" ? m.r0 < n && m.r1 >= n : m.c0 < n && m.c1 >= n));
    // Held to the grid scrolled 3px the same way: a head sits a hair lower until it sticks.
    const { h, pic: still } = await shot(...to(3));
    const { port } = h;
    // Up to the end of the panes' rule as drawn: the line after it is the next cells' own, left clear for them. Never
    // reckoned from the layout: Chromium at an emulated density draws a box on whole page px, up to half a one off it.
    // Read past the other panes, where no merge crosses or covers the edge.
    const [list, past] = axis === "y" ? [h.cols, h.cols.find((e) => e.i === panes.cols - 1)?.b ?? 0] : [h.rows, h.rows.find((e) => e.i === panes.rows - 1)?.b ?? 0];
    const clearOf = (e) => (e.i < (axis === "y" ? panes.cols : panes.rows) || e.a >= past - 1) && !spans.some((m) => (axis === "y" ? e.i >= m.c0 && e.i <= m.c1 && m.r0 < n && m.r1 >= n - 1 : e.i >= m.r0 && e.i <= m.r1 && m.c0 < n && m.c1 >= n - 1));
    // In sight, or through the heads, which the rule crosses too: on a phone a wide title leaves no column clear of it there.
    const seen = axis === "y" ? port.right : port.bottom;
    const free = list.find((e) => e.i >= 1 && clearOf(e) && e.b < seen) ?? list.find((e) => clearOf(e) && e.a + 5 * z < seen) ?? { a: axis === "y" ? h.corner.left : h.corner.top };
    const [edge, across] = [(axis === "y" ? h.rows : h.cols).find((e) => e.i === n - 1).b, free.a + 2.5 * z];
    // The rows or columns left out, a line more on each side: the border of a merge that scrolls lies on its neighbours'.
    const out = loose.map((m) => {
      const [a, b] = axis === "y" ? [m.c0, m.c1] : [m.r0, m.r1];
      const [first, last] = [list.find((e) => e.i === a), list.find((e) => e.i === b)];
      return first && last ? [first.a - 2 * z, last.b + 2 * z] : [Infinity, 0];
    });
    // Scrolled between rows, the line under the frozen rows is no cell's (the next row's to draw, while it stands there):
    // with half a px more on both sides, as Chromium at an emulated density draws a box up to that far off its layout.
    const under = axis === "x" && aside && panes.rows ? h.rows.find((e) => e.i === panes.rows - 1).b : undefined;
    if (under !== undefined) out.push([under - z - 1 / still.k - 0.5, under + 1 / still.k + 0.5]);
    const skip = (v) => out.some(([a, b]) => v >= a && v <= b);
    const drawn = still.along(axis, across, edge - 5 * z, edge + 1).filter(([, c]) => apart(c, FREEZE_INK) <= 12).at(-1)?.[0];
    const end = drawn === undefined ? -1 : Math.ceil(axis === "y" ? port.y : port.x) + (drawn + 1) / still.k - 0.001;
    if (edge - end > 2.01) {
      bad.push(`${axis}: the panes' rule ${drawn === undefined ? "is not drawn" : `ends ${(edge - end).toFixed(2)}px short of their edge`}`);
      continue;
    }
    const [right, bottom] = axis === "y" ? [port.right - 2, end] : [end, port.bottom - 2];
    for (const d of far) {
      const { pic } = await shot(...to(d));
      const px = new Map();
      const where = new Set();
      for (let y = port.y + 1; y < bottom; y += 1 / pic.k) {
        if (axis === "x" && skip(y)) continue;
        const was = still.along("x", y, port.x + 1, right);
        const now = pic.along("x", y, port.x + 1, right);
        const at = now.flatMap(([, c], i) => (apart(c, was[i][1]) > 12 && !(axis === "y" && skip(port.x + 1 + i / pic.k)) ? [i] : []));
        const row = Math.floor((y - Math.ceil(port.y)) * pic.k);
        for (const i of at) px.set(`${now[i][0]},${row}`, [now[i][0], row]);
        if (at.length) where.add(`y${(y - port.y).toFixed(1)}:${at.length} x${at[0]}-${at.at(-1)} ${inks([now[at[0]][1]])}, was ${inks([was[at[0]][1]])}`);
      }
      if (px.size) (joinsOnly([...px.values()], pic.k, engine) ? soft : bad).push(`${axis} ${d}: ${px.size}px (${[...where].slice(0, 5).join(" ")}${under === undefined ? "" : `; the frozen rows end at y${(under - port.y).toFixed(2)}`})`);
      // A point in a cell: with nothing aside, where none of the panes' cells stands under another of them.
      const gone = J(loose.map((m) => `${m.r0}:${m.c0}`));
      const hits = aside ? [] : await p.run(`(() => { const bad = []; const r0 = ${WRAP}.getBoundingClientRect(); for (const c of document.querySelectorAll(${J(`${EXPANDED} .dlv-grid tr[data-r]>td`)})) { const [r, k] = c.dataset.cell.split(':').map(Number); if (${axis === "y" ? `r >= ${n} || k > 8` : `k >= ${n} || r > 8`} || ${gone}.includes(c.dataset.cell)) continue; const b = c.getBoundingClientRect(); const [x, y] = [b.left + b.width / 2, b.top + b.height / 2]; if (x > Math.min(innerWidth, r0.right) - 4 || y > Math.min(innerHeight, r0.bottom) - 4) continue; const at = ${UNDER}(x, y)?.closest('td,th'); if (at !== c) bad.push(c.dataset.cell + '>' + (at?.dataset.cell ?? at?.tagName)); } return bad; })()`);
      if (hits.length) bad.push(`${axis} ${d}: ${hits.join("+")}`);
    }
  }
  return { bad, soft };
}

/**
 * A merge down the last frozen column scrolled out of the frozen rows. Under the frozen cell above it (row 1), then away:
 * that cell's edge stays as it was. Whole rows on, that column's own cells stand beside the frozen rows, the panes' rule
 * and the line after it as they are in the rows below.
 */
async function scrolledOut(p, panes, z) {
  await scrollGrid(p, 0, 0);
  const rest = await p.run(HEADS);
  const tall = (i) => rest.rows.find((r) => r.i === i).a;
  const edge = rest.cols.find((c) => c.i === panes.cols - 1).b;
  const above = async () => {
    const [h, first] = [await p.run(HEADS), rest.rows.find((r) => r.i === 0)];
    return (await gridPicture(p, h.port)).along("x", (first.a + first.b) / 2, edge - 4 * z, edge).map(([, c]) => c);
  };
  const was = await above();
  const over = [];
  for (const y of [1.5, 2.5, 4].map((n) => n * (tall(5) - tall(4)))) {
    await scrollGrid(p, 0, y);
    const now = await above();
    if (now.some((c, i) => apart(c, was[i]) > 12)) over.push(`row1 at the panes' edge, scrolled ${y.toFixed(1)} (${inks(now)}, was ${inks(was)})`);
  }
  await scrollGrid(p, 0, tall(16) - tall(4));
  const h = await p.run(HEADS);
  const pic = await gridPicture(p, h.port);
  const end = h.rows.find((r) => r.i === panes.rows - 1).b;
  const strip = (r) => pic.along("x", (r.a + r.b) / 2, edge - 4 * z, edge).map(([, c]) => c);
  const below = strip(h.rows.find((r) => r.a > end + 1));
  const bad = below.some((c) => apart(c, FREEZE_INK) <= 12) ? over : [...over, `no rule below the frozen rows (${inks(below)})`];
  for (const i of [1, 2]) {
    const mine = strip(h.rows.find((r) => r.i === i));
    if (mine.some((c, j) => apart(c, below[j]) > 12)) bad.push(`row${i + 1} at the panes' edge (${inks(mine)}, a row below ${inks(below)})`);
  }
  return bad;
}

/**
 * A title over a tall merge (A1:F1 over A2:A9): scrolled down, the title is what stands in row 1; scrolled across past its
 * end as well, row 1's own cells are, and column A's beside the rows under it. How many points were read, with what was wrong.
 */
async function titleStands(p) {
  const most = await p.run(`${WRAP}.scrollWidth - ${WRAP}.clientWidth`);
  const hit = (r, x, y) => p.run(`(() => { const w = ${WRAP}, b = w.querySelector('tbody tr[data-r="${r}"]>th').getBoundingClientRect(), a = w.querySelector('thead th[data-col="0"]').getBoundingClientRect(); return document.elementFromPoint(a.left + a.width * ${x}, b.top + b.height * ${y})?.closest('td,th')?.dataset.cell ?? ''; })()`);
  const width = await p.run(`${WRAP}.querySelector('td[data-cell="0:0"]').getBoundingClientRect().width`);
  const bad = [];
  let read = 0;
  for (const [x, y] of [[0, 60], [75, 60], [0, 300], [width + 40, 60], [width + 40, 300]]) {
    if (x > most) continue;
    await scrollGrid(p, x, y);
    const past = x > width;
    for (const [r, want] of [[0, past ? /^0:(?!0$)/ : /^0:0$/], [1, y > 60 ? /^\d+:0$/ : /^1:0$/], [2, y > 60 ? /^\d+:0$/ : /^1:0$/]]) {
      read++;
      const got = await hit(r, 0.5, 0.5);
      if (!want.test(got)) bad.push(`column A of row ${r + 1} at ${x},${y}: ${got}`);
    }
  }
  return { bad, read };
}

const isBlack = (c) => Math.max(...c) < 128;
const isGridline = (c) => apart(c, [0xe4, 0xe4, 0xde]) <= 12;
/** Each line looked for, drawn on the very pixels of the heads' gridline on that edge (a row's may be thinner than a column's), none beside it. */
async function edgesDrawn(p, z, want, ink = isBlack, [x, y] = [0, 0]) {
  await scrollGrid(p, x, y);
  const h = await p.run(HEADS);
  const pic = await gridPicture(p, h.port);
  const [col, row] = [(i) => h.cols.find((c) => c.i === i), (i) => h.rows.find((r) => r.i === i)];
  const bad = [];
  let read = 0;
  for (const [what, axis, i, side, at] of want) {
    // `axis` x: a line down the side of column `i`, read across it in row `at`; y: one along row `i`, read in column `at`.
    const [on, over] = axis === "x" ? [col(i), row(at)] : [row(i), col(at)];
    if (!on || !over) continue;
    const edge = side === "before" ? on.a : on.b;
    if (axis === "x" ? edge > h.port.right - 6 * z || over.b > h.port.bottom - 2 : edge > h.port.bottom - 6 * z || over.a + 4 * z > h.port.right) continue;
    read++;
    const px = pic.along(axis, over.a + 2.5 * z, edge - 5 * z, edge + 5 * z).map(([, c]) => c);
    const head = pic.along(axis, (axis === "x" ? h.corner.top : h.corner.left) + 2.5 * z, edge - 5 * z, edge + 5 * z).map(([, c]) => c);
    const [mine, line] = [px.map(ink), head.map((c) => apart(c, [0xd6, 0xd6, 0xcf]) <= 6)].map((l) => l.map((v) => (v ? "#" : ".")).join(""));
    if (mine !== line || !line.includes("#")) bad.push(`${what} ${mine} (the heads' ${line}; ${inks(px)})`);
  }
  return { bad, read };
}
/** A merged range's first and last row and column. */
const rangeOf = (name) => {
  const [[c0, r0], [c1, r1] = [c0, r0]] = name.split(":").map((k) => [k.charCodeAt(0) - 65, Number(k.slice(1)) - 1]);
  return { r0, c0, r1, c1 };
};
/** Every side of each outlined merge, at each row and column it spans. */
const outlineSides = (merges) =>
  merges.flatMap((name) => {
    const { r0, c0, r1, c1 } = rangeOf(name);
    const span = (a, b) => Array.from({ length: b - a + 1 }, (_, i) => a + i);
    return [
      ...span(r0, r1).flatMap((r) => [...(c0 > 0 ? [[`${name} left at row ${r + 1}`, "x", c0, "before", r]] : []), [`${name} right at row ${r + 1}`, "x", c1, "after", r]]),
      ...span(c0, c1).flatMap((c) => [...(r0 > 0 ? [[`${name} top at column ${c + 1}`, "y", r0, "before", c]] : []), [`${name} bottom at column ${c + 1}`, "y", r1, "after", c]]),
    ];
  });
/** Every side of each plain merge that is a gridline: where an outlined one's border lies on it, it is that border. */
const gridlineSides = ({ plain, merges }) => {
  const line = ([, axis, i, side, at]) => `${axis}${side === "before" ? i : i + 1}:${at}`;
  const black = new Set(outlineSides(merges).map(line));
  return outlineSides(plain).filter((s) => !black.has(line(s)));
};
/** The lines of the table past the filled panes: its own top under the header, its own left beside the first columns. */
const FILLED_SIDES = [...[2, 3, 4, 5].map((c) => [`top of ${String.fromCharCode(65 + c)}4`, "y", 3, "before", c]), ...[3, 4, 5, 6, 7, 8].map((r) => [`left of C${r + 1}`, "x", 2, "before", r])];

/** A formula typed in a cell of the body, its references in the panes and out of them: each outlined on all four sides. */
async function refOutlines(p, z) {
  const REFS = [["B1", "0:1", [58, 109, 184]], ["C1", "0:2", [180, 83, 42]], ["A5", "4:0", [91, 127, 58]], ["C5", "4:2", [122, 79, 163]]];
  await scrollGrid(p, 0, 0);
  const cell = `${EXPANDED} .dlv-grid td[data-cell="7:2"]`;
  const [x, y] = await p.run(`(() => { const b = document.querySelector(${J(cell)}).getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
  await p.page.mouse.click(x, y);
  await p.until(`document.querySelector(${J(cell)}).getAttribute('aria-selected') === 'true'`, 5000);
  await p.page.keyboard.type(`=${REFS.map(([a]) => a).join("+")}`);
  await p.until(`document.querySelector(${J(`${cell} input.dlv-cell-input`)})?.value.endsWith("C5")`, 5000);
  await p.run(`new Promise((d) => requestAnimationFrame(() => requestAnimationFrame(d)))`);
  await scrollGrid(p, 0, 0);
  const { port } = await p.run(HEADS);
  const pic = await gridPicture(p, port);
  const bad = [];
  for (const [name, key, ink] of REFS) {
    const b = await p.run(`(() => { const b = document.querySelector(${J(`${EXPANDED} .dlv-grid td[data-cell="${key}"]`)}).getBoundingClientRect(); return { l: b.left, t: b.top, r: b.right, b: b.bottom }; })()`);
    const over = 3 * z;
    for (const [side, axis, across, a, c] of [["left", "x", b.t + over, b.l - 1, b.l + 4 * z], ["right", "x", b.t + over, b.r - 4 * z, b.r + 1], ["top", "y", b.l + over, b.t - 1, b.t + 4 * z], ["bottom", "y", b.l + over, b.b - 4 * z, b.b + 1]])
      if (axis === "x" ? c > port.right && side === "right" : c > port.bottom) continue;
      else if (!pic.along(axis, across, a, c).some(([, q]) => apart(q, ink) <= 40)) bad.push(`${name} ${side}`);
    // Whole at its last corner too, where the panes' rule runs on past the cell: its foot no shorter than its side is far
    // (at 90% WebKit rounds the foot a px past it, on every cell).
    const [side, foot] = [b.t + over, b.b - 2 * z].map((across) => pic.along("x", across, b.r - 4 * z, b.r + 1).filter(([, q]) => apart(q, ink) <= 40).at(-1)?.[0]);
    if (b.r + 1 <= port.right && !(foot >= side)) bad.push(`${name} corner (its foot ends at ${foot}, its side at ${side})`);
  }
  await p.page.keyboard.press("Escape");
  await p.until(`!document.querySelector(${J(`${cell} input.dlv-cell-input`)})`, 5000);
  return bad;
}

/** The last frozen row hidden by the sheet's filter: the panes end on the row before it, with the same rule and no more. */
async function filteredEdge(p) {
  const edge = async () => {
    const h = await p.run(HEADS);
    const pic = await gridPicture(p, h.port);
    const last = h.rows.filter((r) => r.i < 3).at(-1);
    // In the row's head, a frozen column (B) and past the panes (C, and D under its merge).
    const at = [h.corner.left + 2.5, ...[1, 2, 3].map((i) => h.cols.find((c) => c.i === i)).filter((c) => c && c.b < h.port.right).map((c) => c.a + 2.5)];
    return { last: last.i, across: at.map((x) => pic.along("y", x, last.b - 8, last.b + 8).map(([, c]) => c)) };
  };
  await scrollGrid(p, 0, 0);
  const before = await edge();
  const pop = `[...document.querySelectorAll('.dlv-filter-pop')].find((e) => e.getClientRects().length > 0)`;
  await p.run(`(document.querySelectorAll(${J(`${EXPANDED} .dlv-filter-btn`)})[4].click(), true)`);
  await p.until(`!!(${pop})?.querySelector('.dlv-filter-item')`, 8000);
  await sleep(400);
  await p.run(`([...(${pop}).querySelectorAll('.dlv-filter-item')].find((e) => e.textContent.trim() === 'Draft').querySelector('input').click(), true)`);
  await p.run(`([...(${pop}).querySelectorAll('.dlv-filter-actions button')].find((e) => e.textContent.trim() === 'Apply').click(), true)`);
  await p.until(`!document.querySelector(${J(`${EXPANDED} .dlv-grid tr[data-r="2"]`)})`, 8000);
  await p.run(STILL);
  await sleep(300);
  await scrollGrid(p, 0, 0);
  const after = await edge();
  if (before.last !== 2 || after.last !== 1) return [`the filter hid the wrong row (${before.last}, ${after.last})`];
  return after.across.flatMap((px, i) => (px.filter((c, j) => apart(c, before.across[i][j]) > 12).length ? [`${["row head", "B", "C", "D"][i]}: ${px.map((c) => c[0].toString(16)).join(" ")}, was ${before.across[i].map((c) => c[0].toString(16)).join(" ")}`] : []));
}

/** The workbooks `lineSteps` reads, all or those of `--books`. */
const BOOKS = arg("books", ["frozen", "merged", "bordered", "rows-only", "cols-only", ...Object.keys(OUTLINED), "plain-merges", ...Object.keys(BESIDE), "filled"].join(",")).split(",").filter(Boolean);
/** The panes' lines, merges, references and filter (`--mode freeze`), at each density of `--dprs` and each zoom. */
async function lineSteps(browser, view, demo, engine, report) {
  const steps = {};
  const note = (name, read, bad) => {
    steps[name] = [`read=${read}`, `differ=${bad.length}`, ...bad.slice(0, 8)];
    if (bad.length || !read) report.freezeFailed = (report.freezeFailed ?? 0) + 1;
  };
  const holds = async (name, ...how) => {
    const { bad, soft } = await panesHold(...how);
    note(name, 1, bad);
    if (soft.length) steps[name].push(`soft=${soft.join("; ")}`);
  };
  const ready = async (p, which) => {
    await openExpanded(p, demo, "dark", which);
    await p.until(`[...document.querySelectorAll(${J(`${EXPANDED} .dlv-grid-wrap style`)})].some((s) => /position:sticky;(top|left):/.test(s.textContent))`, 15_000);
  };
  const zooms = arg("zooms", "100,75,90,125,150").split(",").map(Number);
  for (const dsf of arg("dprs", "1,2,3").split(",").map(Number)) {
    for (const book of BOOKS) {
      const p = await openPage(browser, { ...view, dsf });
      const name = (what) => `${dsf}x-${what}`;
      try {
        await ready(p, demo.file[book]);
        for (const pct of zooms) {
          const z = pct / 100;
          if (pct !== zooms[0] || pct !== 100) await zoomTo(p, pct);
          if (book === "frozen") note(name(`${pct}-refs`), 16, await refOutlines(p, z));
          const plain = await p.page.addStyleTag({ content: PLAIN });
          const alone = { "rows-only": { rows: 1, cols: 0 }, "cols-only": { rows: 0, cols: 1 } }[book];
          if (alone) {
            for (const [x, y] of [[0, 0], [97, 131], [40.5, 505]]) {
              await scrollGrid(p, x, y);
              const { bad, read } = await missingLines(p, alone, z);
              note(name(`${pct}-${book}-lines-at-${x},${y}`), read, bad);
            }
            note(name(`${pct}-${book}-still-lines`), 1, await stillLines(p, alone, z));
            await holds(name(`${pct}-${book}-panes-hold`), p, alone, z, engine);
          }
          if (OUTLINED[book]) {
            const { bad, read } = await edgesDrawn(p, z, outlineSides(OUTLINED[book].merges));
            note(name(`${pct}-${book}`), read, bad);
          }
          if (book === "plain-merges") {
            const { bad, read } = await edgesDrawn(p, z, outlineSides(PLAIN_MERGES.merges), isGridline);
            note(name(`${pct}-${book}`), read, bad);
          }
          const beside = BESIDE[book];
          if (beside) {
            const black = await edgesDrawn(p, z, outlineSides(beside.merges));
            note(name(`${pct}-${book}`), black.read, black.bad);
            // A title's left border in the frozen rows as others come up beside it.
            if (book === "beside-left")
              for (const y of [60, 200]) {
                const { bad, read } = await edgesDrawn(p, z, outlineSides(beside.merges).filter(([, axis, , side]) => axis === "x" && side === "before"), isBlack, [0, y]);
                note(name(`${pct}-${book}-left-at-0,${y}`), read, bad);
              }
            // At rest, and those inside the panes with the grid scrolled under them, the merges that go with it left out: and
            // the line between a title and one of those, which it draws and takes along where the title leaves its side clear.
            const goes = ([, axis, i, side, at]) => axis === "y" && side === "after" && beside.plain.map(rangeOf).some((m) => m.r0 === i + 1 && m.r0 < beside.rows && m.r1 >= beside.rows && at >= m.c0 && at <= m.c1);
            const inside = (way, n, last) => gridlineSides({ ...beside, plain: beside.plain.filter((m) => rangeOf(m)[last] < n) }).filter(([, axis, i, side]) => axis === way && i + (side === "before" ? 0 : 1) < n);
            for (const [x, y, on] of [[0, 0, gridlineSides(beside)], [75, 0, inside("x", beside.cols, "c1")], [0, 60, inside("y", beside.rows, "r1").filter((s) => !goes(s))]]) {
              if (!on.length) continue;
              const { bad, read } = await edgesDrawn(p, z, on, isGridline, [x, y]);
              const known = x ? bad.filter((b) => KNOWN_CLEAR[book]?.some((k) => b.startsWith(k))) : [];
              note(name(`${pct}-${book}-gridlines-at-${x},${y}`), read, bad.filter((b) => !known.includes(b)));
              if (known.length) steps[name(`${pct}-${book}-gridlines-at-${x},${y}`)].push(`known=${known.join("; ")}`);
            }
          }
          const held = OUTLINED[book] ?? (book === "plain-merges" ? PLAIN_MERGES : beside);
          if (held) {
            const all = [...held.merges, ...(held.plain ?? [])];
            for (const aside of [0, 60]) await holds(name(`${pct}-${book}-panes-hold${aside ? "-aside" : ""}`), p, held, z, engine, all, aside, [13, 40.5, 75, 131]);
            if (book === "beside-title") {
              const { bad, read } = await titleStands(p);
              note(name(`${pct}-${book}-stands`), read, bad);
            }
            // Then with the merge down the last frozen column scrolled out of the frozen rows, its place the column's own.
            if (held.merges.includes("B2:B6") && held.cols === 2 && held.rows) {
              await holds(name(`${pct}-${book}-panes-hold-gone`), p, held, z, engine, all, 200, [40.5, 75, 131]);
              note(name(`${pct}-${book}-scrolled-out`), 1, await scrolledOut(p, held, z));
            }
          }
          if (book === "filled")
            for (const lines of [true, false]) {
              await gridlines(p, lines);
              const { bad, read } = await edgesDrawn(p, z, FILLED_SIDES);
              note(name(`${pct}-filled${lines ? "" : "-nogrid"}`), read, bad);
              if (!lines) await gridlines(p, true);
            }
          if (alone || held || book === "filled") {
            await plain.evaluate((e) => e.remove());
            continue;
          }
          if (book === "bordered") {
            await scrollGrid(p, 0, 0);
            const { bad, read } = await blackLines(p, z);
            note(name(`${pct}-borders`), read, bad);
            await plain.evaluate((e) => e.remove());
            continue;
          }
          // At rest, scrolled both ways, and by an odd distance.
          for (const [x, y] of book === "frozen" ? [[0, 0], [97, 131], [40.5, 505]] : [[0, 0], [0, 88]]) {
            await scrollGrid(p, x, y);
            const { bad, read } = book === "frozen" ? await missingLines(p, { rows: 2, cols: 2 }, z) : await mergeEdges(p, z);
            note(name(`${pct}-${book === "frozen" ? "lines" : "edges"}-at-${x},${y}`), read, bad);
            const rule = await wholeRule(p, book === "frozen" ? { rows: 2, cols: 2 } : { rows: 3, cols: 2 }, z);
            note(name(`${pct}-${book}-rule-at-${x},${y}`), rule.read, rule.bad);
          }
          if (book === "frozen") note(name(`${pct}-still-lines`), 1, await stillLines(p, { rows: 2, cols: 2 }, z));
          if (book === "merged") {
            const { bad, soft } = await mergedAcross(p, z, engine);
            note(name(`${pct}-merged-across`), 1, bad);
            if (soft.length) steps[name(`${pct}-merged-across`)].push(`soft=${soft.join("; ")}`);
          }
          await plain.evaluate((e) => e.remove());
        }
        if (book === "merged") {
          await zoomTo(p, 100);
          const plain = await p.page.addStyleTag({ content: PLAIN });
          note(name("filtered"), 1, await filteredEdge(p));
          await plain.evaluate((e) => e.remove());
        }
        if (p.errors.length) throw new Error(p.errors[0]);
      } catch (e) {
        steps[name(`${book}-error`)] = [String(e?.message ?? e).slice(0, 300)];
        report.freezeFailed = (report.freezeFailed ?? 0) + 1;
      } finally {
        await p.ctx.close();
      }
    }
  }
  if (SHOTS)
    for (const scheme of ["dark", "light"]) {
      for (const book of ["outlined-both", "outlined-cols", "outlined-tall", ...Object.keys(BESIDE), "rows-only", "cols-only", "filled"].filter((b) => BOOKS.includes(b))) {
        const p = await openPage(browser, view, scheme);
        try {
          await openExpanded(p, demo, scheme, demo.file[book]);
          if (book === "filled") await gridlines(p, false);
          for (const [at, x, y] of [["rest", 0, 0], ...(book === "outlined-cols" || book === "filled" ? [] : [["scrolled", 75, 60]])]) {
            await scrollGrid(p, x, y);
            await p.page.screenshot({ path: join(resolve(SHOTS), `${engine}-${view.id}-${scheme}-${book}-${at}-${LABEL}.png`) });
          }
        } finally {
          await p.ctx.close();
        }
      }
      if (!BOOKS.includes("merged")) continue;
      const p = await openPage(browser, view, scheme);
      try {
        await openExpanded(p, demo, scheme, demo.file.merged);
        for (const pct of [100, 75, 150]) {
          if (pct !== 100) await zoomTo(p, pct);
          await scrollGrid(p, 75, 0);
          await p.page.screenshot({ path: join(resolve(SHOTS), `${engine}-${view.id}-${scheme}-merged-across-${pct}-${LABEL}.png`) });
        }
      } finally {
        await p.ctx.close();
      }
    }
  report.dom.push({ label: LABEL, engine, view: `${view.id}/lines`, steps });
  for (const [name, words] of Object.entries(steps)) console.log(`${LABEL} ${engine} ${view.id} FREEZE ${name} ${words.join(" | ")}`);
}

async function diag(browser, view, demo, engine, report) {
  const variants = ["cell-text", "cell-data", "cell-attr", "cell-class", "cell-pad", "hidden-text", "own-box-text", "msgs-text", "col-text"];
  const list = ONLY.length ? ABLATIONS.filter((a) => a.id === "base" || ONLY.includes(a.id)) : ABLATIONS;
  for (const a of list) {
    const p = await openPage(browser, view);
    try {
      await openFile(p, demo);
      const note = await ablate(p, a);
      const raw = await p.run(RAW(a.id === "base" ? variants : ["cell-text", "cell-data", "own-box-text"], 12));
      const row = { label: LABEL, engine, view: view.id, ablation: a.id, note, raw };
      if (a.id === "base") {
        row.shape = await p.run(SHAPE);
        row.bisect = await p.run(BISECT);
        if (engine === "chromium") row.trace = traceSummary(await traced(p, () => p.run(TRACE_STEPS)));
        console.log(`SHAPE ${engine} ${view.id} ${J(row.shape)}`);
        console.log(`BISECT ${engine} ${view.id} ${J(row.bisect)}`);
        if (row.trace) console.log(`TRACE ${engine} ${view.id} ${J(row.trace)}`);
      }
      report.diag.push(row);
      console.log(`DIAG ${engine} ${view.id} ${a.id}${note ? " " + J(note) : ""}: ${Object.entries(raw).map(([k, v]) => `${k} ${v ? `${v.p50}/${v.p95}` : "-"}`).join(" · ")}`);
    } catch (e) {
      report.diag.push({ label: LABEL, engine, view: view.id, ablation: a.id, error: String(e?.message ?? e).slice(0, 500) });
      console.log(`DIAG ${engine} ${view.id} ${a.id}: ERROR ${e?.message ?? e}`);
    } finally {
      await p.ctx.close();
    }
  }
}

function table(report) {
  const head = "| label | engine | view | raw cell p50/p95 | inline block p50/p95/max | inline blocks >16.7 | inline layout p95 | inline LoAF p95 (style+layout) | inline reveal ms p50/p95/max · scrolls | bar block p50/p95/max | bar blocks >16.7 | bar layout p95 | bar reveal ms p50/p95/max · scrolls | move block p50/max | move reveal ms p50/max · scrolls | open block p50/max | open input focus ms p50/p95 · scrolls | shown |";
  const lines = [head, head.replace(/[^|]+/g, "---")];
  for (const s of report.bench) {
    if (s.error) {
      lines.push(`| ${s.label} | ${s.engine} | ${s.view} | ERROR ${s.error.slice(0, 80)} |`);
      continue;
    }
    const c = s.raw["cell-text"];
    const rv = (x) => `${x.revealMsP50}/${x.revealMsP95}/${x.revealMsMax} · ${x.revealScrolls}`;
    lines.push(`| ${s.label} | ${s.engine} | ${s.view} | ${c.p50}/${c.p95} | ${s.inline.busyP50}/${s.inline.busyP95}/${s.inline.busyMax} | ${s.inline.busyOver} | ${s.inline.layP95} | ${s.inline.loafMaxP95} (${s.inline.loafStyleLayoutP95}) | ${rv(s.inline)} | ${s.bar.busyP50}/${s.bar.busyP95}/${s.bar.busyMax} | ${s.bar.busyOver} | ${s.bar.layP95} | ${rv(s.bar)} | ${s.move?.busyP50}/${s.move?.busyMax} | ${s.move?.revealMsP50}/${s.move?.revealMsMax} · ${s.move?.revealScrolls} | ${s.open?.busyP50}/${s.open?.busyMax} | ${s.open?.inputFocusMsP50}/${s.open?.inputFocusMsP95} · ${s.open?.inputFocusScrolls} | ${s.inline.shown}+${s.bar.shown}/${s.inline.n + s.bar.n} |`);
  }
  return lines.join("\n");
}

async function main() {
  const req = createRequire(join(resolve(process.env.PLAYWRIGHT_DIR || "/tmp/pw-webkit"), "package.json"));
  const pw = req("playwright");
  let demo, before;
  try {
    demo = await startDemo();
    if (MODE === "pairs") before = await startDemo(AGAINST);
  } catch (e) {
    await stopDemo();
    throw e;
  }
  console.log(`demo up (${LABEL}, ${MODE}): file ${J(demo.file && { thread: demo.file.thread, deliverable: demo.file.deliverable })}`);
  const report = { label: LABEL, mode: MODE, started: new Date().toISOString(), browsers: {}, bench: [], diag: [], dom: [] };
  try {
    for (const engine of ENGINES) {
      for (const view of VIEWS) {
        if (MODE === "pairs") {
          await pairs(pw, view, { before, after: demo }, engine, report);
          writeFileSync(OUT, J(report, null, 1));
          continue;
        }
        const browser = await launchFor(pw, engine, view);
        report.browsers[engine] = browser.version();
        try {
          if (MODE === "diag") await diag(browser, view, demo, engine, report);
          else if (MODE === "dom") {
            await domSteps(browser, view, demo, engine, report);
            if (arg("reveal", "1") !== "0") await revealSteps(browser, view, demo, engine, report);
          } else if (MODE === "reveal") await (STEPS.length ? revealSome : view.id === "desktop" || view.id === "ipad" ? revealSteps : revealExpanded)(browser, view, demo, engine, report);
          else if (MODE === "freeze") {
            if (arg("panes", "1") !== "0") await freezeSteps(browser, view, demo, engine, report);
            await lineSteps(browser, view, demo, engine, report);
          }
          else if (MODE === "shots") await shotSteps(browser, view, demo, engine, report);
          else await bench(browser, view, demo, engine, report);
          writeFileSync(OUT, J(report, null, 1));
        } finally {
          await browser.close();
        }
      }
    }
  } finally {
    await stopDemo();
  }
  if (MODE === "bench") {
    report.table = table(report);
    console.log("\n" + report.table + "\n");
  }
  writeFileSync(OUT, J(report, null, 1));
  const bad = MODE === "shots" ? !!report.shotsFailed : MODE === "freeze" ? !!report.freezeFailed : MODE === "diag" ? report.diag.some((s) => s.error) : MODE === "dom" || MODE === "reveal" ? !!report.revealThrew || report.dom.some((s) => s.steps.error) || (STRICT_REVEAL && !!report.revealMissed) : report.bench.some((s) => s.error);
  return bad ? 1 : 0;
}

main().then(
  (code) => process.exit(code),
  (e) => {
    console.error(e);
    process.exit(2);
  },
);
