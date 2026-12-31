// Word's symbols in tracked changes: the owner's sign-off pictures, taken in the running app (its shell, its routes, a
// real hub told to offer `docx_track_changes_ui`), never a mock-up. A release checklist two people changed, its ticks and
// crosses struck, put in and written over among their words, in a table's cells and alone, opened on a desktop
// (1440×900, a mouse), a tablet upright (834×1194) and a phone (390×844), under a finger on both, Dark and Light:
//
//   - `all`: what was struck where it stood, its symbols too, before what was put in for it; each in its author's colour.
//   - `chosen` (Desktop): a struck symbol pressed, and the card it opens.
//   - `simple`, `clean` (Desktop): no struck symbol in either.
//   - `dimmed` (Desktop, Dark): the page dimmed, as Dim paper in the file's menu has it.
//   - `moved` (Desktop): a passage moved in the file, struck where it was and put in where it went, and the card it opens.
//   - `contrast` (Desktop, Light): under a high-contrast theme.
//
// Checked beside each (`docs-symbols-tracked-facts.json`): the page's text holds nothing struck and no symbol, each mark
// has its author's colour, a struck symbol has the struck words' own colour, the line through a symbol (or under one put
// in) stands on the very pixel rows of the line through the words beside it (two for a move, and still there under a
// high-contrast theme), no sideways scroll. The rows are read on two files: the checklist, and one set in Calibri, whose
// line stands lower, with the face the app ships for it. A screen's scale is its browser's from its launch, so another
// (`scale`: 1, 3) is a run of its own, which reads the rows on each device in Light and takes no pictures. Exits 1 on any
// fault.
//
//   CHROME=… node test/docs-symbols-tracked-shots.mjs <folder> [scale]

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { cmd, registerKept, rows } from "./deliverables-seed.mjs";
import { apart, pngPixels } from "./docs-paper-selection-probe.mjs";
import { docxOf, para, section } from "./docx-fixture.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const out = resolve(process.argv[2] ?? "docs-symbols-tracked-shots");
const SCALE = Number(process.argv[3] ?? 2);
const PICTURES = SCALE === 2;
mkdirSync(out, { recursive: true });
const DOCX = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
const MAIN = "section.dlv:not([data-placement=inline])";
const DOC = `${MAIN} .dlv-office-doc`;
/** The file's menu, where Dim paper is. */
const MORE = `${MAIN} [data-does=more]`;
const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
  { name: "tablet", width: 834, height: 1194, touch: true, mobile: false },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true },
];
const MAYA = "Maya Haddad";
const DANIEL = "Daniel Okafor";

const look = ({ size = 22, color, bold, font = "Aptos" } = {}) => `<w:rFonts w:ascii="${font}" w:hAnsi="${font}" w:cs="${font}"/>${bold ? "<w:b/>" : ""}${color ? `<w:color w:val="${color}"/>` : ""}<w:sz w:val="${size}"/>`;
const say = (t, o) => `<w:r><w:rPr>${look(o)}</w:rPr><w:t xml:space="preserve">${t}</w:t></w:r>`;
const gone = (t, o) => `<w:r><w:rPr>${look(o)}</w:rPr><w:delText xml:space="preserve">${t}</w:delText></w:r>`;
const sym = (font, char, o) => `<w:r><w:rPr>${look(o)}</w:rPr><w:sym w:font="${font}" w:char="${char}"/></w:r>`;
const TICK = sym("Wingdings", "F0FC", { color: "1F7A3D" });
const CROSS = sym("Wingdings", "F0FB", { color: "B3261E" });
const LOGO = sym("Wingdings", "F0FF");
let id = 100;
const change = (tag) => (who, inner) => `<w:${tag} w:id="${++id}" w:author="${who}" w:date="2026-12-${who === MAYA ? 14 : 15}T09:30:00Z">${inner}</w:${tag}>`;
const ins = change("ins");
const del = change("del");
const line = (...runs) => para(runs.join(""), '<w:spacing w:after="160"/>');
const cell = (w, inner) => `<w:tc><w:tcPr><w:tcW w:w="${w}" w:type="dxa"/></w:tcPr>${para(inner)}</w:tc>`;
const row = (...cells) => `<w:tr>${cells.map((c, i) => cell(i ? 2200 : 4600, c)).join("")}</w:tr>`;
const edge = (n) => `<w:${n} w:val="single" w:sz="4" w:space="0" w:color="BFBFBF"/>`;
const TABLE = `<w:tbl><w:tblPr><w:tblW w:w="9000" w:type="dxa"/><w:tblBorders>${["top", "left", "bottom", "right", "insideH", "insideV"].map(edge).join("")}</w:tblBorders></w:tblPr><w:tblGrid><w:gridCol w:w="4600"/><w:gridCol w:w="2200"/><w:gridCol w:w="2200"/></w:tblGrid>${[
  row(say("Check", { bold: true }), say("Staging", { bold: true }), say("Live", { bold: true })),
  row(say("Sign in"), TICK, del(MAYA, TICK) + ins(MAYA, CROSS)),
  row(say("Payments"), TICK, del(DANIEL, TICK + gone(" with notes"))),
].join("")}</w:tbl>`;

/** Each paragraph, the text the page holds of it, and its marks: `[author, struck, what is drawn]`. */
const LINES = [
  [line(say("Release checklist", { size: 40, bold: true })), "Release checklist", []],
  [line(say("Security review: "), del(MAYA, TICK + gone(" yes")), say(" signed off on Friday")), "Security review:  signed off on Friday", [[MAYA, true, "\u2713 yes"]]],
  [line(say("Load test: "), del(MAYA, TICK + gone(" passed")), ins(DANIEL, CROSS + say(" failed twice"))), "Load test:  failed twice", [[MAYA, true, "\u2713 passed"], [DANIEL, false, "\u{1F5F6}"], [DANIEL, false, " failed twice"]]],
  [line(say("Rollback plan "), ins(MAYA, say("written ")), ins(DANIEL, TICK), ins(MAYA, say(" and rehearsed"))), "Rollback plan written  and rehearsed", [[MAYA, false, "written "], [DANIEL, false, "\u2713"], [MAYA, false, " and rehearsed"]]],
  [line(say("Draft "), del(DANIEL, sym("Wingdings", "F0E8") + gone(" Review ") + sym("Wingdings", "F0E8") + gone(" Legal")), say(" Approved")), "Draft  Approved", [[DANIEL, true, "\u{1F87A} Review \u{1F87A} Legal"]]],
  [line(say("Runs on "), del(MAYA, LOGO), say(" and "), ins(DANIEL, LOGO)), "Runs on  and ", [[MAYA, true, ""], [DANIEL, false, ""]]],
  [line(del(DANIEL, sym("Webdings", "F059", { size: 36 }) + sym("Wingdings", "F0AB", { size: 36 }))), "", [[DANIEL, true, "\u{1F394}\u2605"]]],
];
/** A passage moved, by its ends' own marks: Word pairs the two by the name, and each is a Move. */
const moved = (tag, name, inner) => `<w:${tag}RangeStart w:id="${++id}" w:author="${MAYA}" w:date="2026-12-14T09:30:00Z" w:name="${name}"/>${change(tag)(MAYA, inner)}<w:${tag}RangeEnd w:id="${id - 1}"/>`;
const CALIBRI = { font: "Calibri" };
/** Its words, none with a stroke below the line, where an underline is broken. */
const MOVED = TICK + say(" contract sent to ", CALIBRI) + LOGO + say(" for review", CALIBRI);
/** A second file, in Calibri: a passage moved with its symbols, a symbol among words struck and among words put in. */
const NOTES = [
  line(say("Handover notes", { ...CALIBRI, size: 40, bold: true })),
  line(say("Before launch: ", CALIBRI), moved("moveFrom", "move1", MOVED), say(" and support is staffed.", CALIBRI)),
  line(say("After launch: ", CALIBRI), moved("moveTo", "move1", MOVED), say(" within a week.", CALIBRI)),
  line(say("Backups: ", CALIBRI), del(DANIEL, TICK + gone(" tested ", CALIBRI) + CROSS + gone(" restored", CALIBRI)), say(" daily", CALIBRI)),
  line(say("Owner: ", CALIBRI), ins(DANIEL, LOGO + say(" main team", CALIBRI)), say(" from Monday", CALIBRI)),
  line(del(MAYA, sym("Wingdings", "F0AB", { size: 52 }) + gone(" Pilot", { ...CALIBRI, size: 52 }))),
];
const HANDOVER = docxOf(NOTES.join("") + section(11906, 16838), Buffer.alloc(0));
const CALIBRI_FACE = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../src/deliverables/office/fonts/CelebornCF-Regular.ttf")).toString("base64");
const FILE = docxOf([...LINES.map(([x]) => x), TABLE, line(say("Signed off."))].join("") + section(11906, 16838), Buffer.alloc(0));

process.env.PILL_DEMO_HUB_ENV = J({ ...JSON.parse(process.env.PILL_DEMO_HUB_ENV || "{}"), PILL_HUB_FEATURES: "docx_track_changes_ui" });
const app = await openApp({ width: 1440, height: 900, hover: true, scale: SCALE });
const facts = [];
const faults = [];
try {
  const project = rows(app.hub, "project")[0]?.id ?? null;
  const title = `Docs tracked symbols ${Date.now().toString(36)}`;
  cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
  const thread = rows(app.hub, "thread").find((t) => t.title === title)?.id;
  const until = (expr, ms = 30_000) => app.until(expr, ms);
  const shot = async (name, said) => {
    if (!PICTURES) return;
    await app.run(`document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`).catch(() => {});
    await sleep(400);
    const { data } = await app.send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(out, `${name}.png`), Buffer.from(data, "base64"));
    facts.push({ name, ...said });
    console.log(`SHOT ${name} ${J(said)}`);
  };
  const press = async (sel, words = "") => {
    const at = await app.run(`(() => { const e = [...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length > 0 && x.textContent.includes(${J(words)})); if (!e) return null; const b = e.getClientRects()[0]; return { x: b.left + b.width / 2, y: b.top + b.height / 2 }; })()`);
    if (!at) return faults.push(`nothing to press: ${sel} ${words}`);
    for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
  };
  const escape = async () => {
    for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  };
  /** What is drawn: each paragraph's text and marks, and each struck symbol's own look. */
  const SEEN = `(() => {
    const doc = document.querySelector(${J(DOC)});
    const drawn = (e) => e.matches(".dlv-doc-sym") ? e.dataset.sym : (e.dataset.words ?? "") + [...e.childNodes].map((n) => (n.nodeType === 3 ? n.data : drawn(n))).join("");
    const lines = [...Array(${LINES.length}).keys()].map((k) => doc.querySelector('[data-block="' + k + '"]'));
    const marks = (e) => [...e.querySelectorAll(".dlv-rl-ins,.dlv-rl-del")].map((m) => [m.dataset.author, m.matches(".dlv-rl-del"), drawn(m)]);
    return {
      text: lines.map((e) => e.querySelector("[data-text]").textContent),
      marks: lines.map(marks),
      cells: ["1:2", "2:2"].map((c) => marks(doc.querySelector('td[data-cell="' + c + '"]'))),
      struck: [...doc.querySelectorAll(".dlv-rl-del .dlv-doc-sym")].filter((e) => e.getClientRects().length).map((e) => { const d = e.closest("del"); return { sym: e.dataset.sym, own: getComputedStyle(e).color === getComputedStyle(d).color, wide: e.getBoundingClientRect().width, line: parseFloat(getComputedStyle(e, "::after").width) }; }),
      bars: doc.querySelectorAll(".dlv-rl-changebar").length,
      size: getComputedStyle(lines[6].querySelector(".dlv-doc-sym") ?? doc).fontSize,
      overflowX: document.documentElement.scrollWidth > innerWidth + 1,
    };
  })()`;

  /**
   * Each tracked symbol in `sel` and the words of its own change on its line: the pixel rows that are the change's colour
   * from side to side (`ink`, else its line's own, as `dim` leaves it), counted from one top. The line through a symbol is
   * the one through its words where the two are the same rows; none where it is lost on a solid symbol, or falls short.
   */
  const linesOf = async (sel, { ink: as, dim = 1 } = {}) => {
    const at = await app.run(`(() => {
      const root = document.querySelector(${J(sel)});
      const inkOf = (e) => getComputedStyle(e).textDecorationColor.match(/[\\d.]+/g).slice(0, 3).map(Number);
      const box = (b) => ({ x: b.left, y: b.top, width: b.width, height: b.height });
      const marks = [...root.querySelectorAll(".dlv-rl-del,.dlv-rl-ins")].map((m) => {
        const syms = [...m.querySelectorAll(".dlv-doc-sym")].filter((e) => m.matches(".dlv-rl-del") || e.matches(".is-unknown"));
        const said = [...m.querySelectorAll("[data-words]")].flatMap((e) => [...e.getClientRects()]);
        if (m.matches(".dlv-rl-ins") && !m.querySelector(".dlv-doc-sym")) { const r = document.createRange(); r.selectNodeContents(m); said.push(...r.getClientRects()); }
        return { rev: m.dataset.rev, struck: m.matches(".dlv-rl-del"), move: m.matches(".is-move"), ink: inkOf(m), syms: syms.map((e) => ({ sym: e.dataset.sym, ...box(e.getBoundingClientRect()) })), said: said.map(box) };
      });
      return marks.flatMap((m) => m.syms.map((s) => {
        const line = (b) => b.width > 6 && b.y < s.y + s.height && s.y < b.y + b.height;
        const near = (b) => Math.min(Math.abs(b.x - s.x - s.width), Math.abs(s.x - b.x - b.width));
        const words = marks.filter((o) => o.rev === m.rev && o.struck === m.struck).flatMap((o) => o.said).filter(line).sort((a, b) => near(a) - near(b))[0] ?? null;
        return { sym: s.sym, struck: m.struck, move: m.move, ink: m.ink, box: box({ left: s.x, top: s.y, width: s.width, height: s.height }), words };
      }));
    })()`);
    const seen = [];
    for (const { box, words, ink: own, ...m } of at) {
      const all = [box, ...(words ? [words] : [])];
      const [left, top] = [Math.min(...all.map((b) => b.x)), Math.min(...all.map((b) => b.y)) - 8].map(Math.floor);
      const clip = { x: left, y: top, width: Math.ceil(Math.max(...all.map((b) => b.x + b.width)) - left), height: Math.ceil(Math.max(...all.map((b) => b.y + b.height)) - top + 8) };
      const { data } = await app.send("Page.captureScreenshot", { format: "png", clip: { ...clip, scale: 1 } });
      const px = pngPixels(Buffer.from(data, "base64"));
      const ink = (as ?? own).map((c) => c * dim);
      const rows = (b) => {
        const [from, to] = [Math.ceil((b.x - left) * SCALE) + 1, Math.floor((b.x + b.width - left) * SCALE) - 1];
        return [...Array(px.h).keys()].filter((y) => {
          let hit = 0;
          for (let x = from; x < to; x++) if (apart(px.rgb(x, y), ink) < 40) hit++;
          return hit / (to - from) > 0.97;
        });
      };
      seen.push({ ...m, rows: rows(box), words: words && rows(words), tall: px.h });
    }
    return seen;
  };

  /** How many lines those rows are: rows that touch are one. */
  const linesIn = (rows) => rows.filter((y, i) => y - 1 !== rows[i - 1]).length;

  /** Every line through, or under, a symbol in the paragraphs `blocks`, held to its words' own; `least`: how many stand by words. */
  const heldLines = async (fault, view, blocks, least, how) => {
    let beside = 0;
    for (const k of blocks) {
      for (const s of await linesOf(`${DOC} [data-block="${k}"]`, how)) {
        const what = `${view}, line ${k}: the line ${s.struck ? "through" : "under"} ${s.sym || "a capsule"}`;
        const lines = s.move ? 2 : 1;
        // A capsule put in is as black as its underline under a high-contrast theme: the underline is what is lowest.
        const mine = !s.struck && how?.ink ? s.rows.filter((_, i) => linesIn(s.rows.slice(i)) <= lines) : s.rows;
        console.log(`LINE ${SCALE}x ${what}: ${J(mine)}, its words' ${J(s.words)}`);
        if (!mine.length) fault(`${what} is not there`);
        if (linesIn(mine) !== lines) fault(`${what} is ${linesIn(mine)} lines`);
        if (!s.words) continue;
        beside++;
        if (J(mine) !== J(s.words)) fault(`${what} is on rows ${J(mine)}, its words' on ${J(s.words)}`);
      }
    }
    if (beside < least) fault(`${view}: ${beside} symbols read beside their words, of ${least}`);
  };

  /** How many pixels inside `sel` are bare paper: none in a change that is chosen, which its tint fills. */
  const paperIn = async (sel) => {
    const clip = await app.run(`(() => { const b = document.querySelector(${J(sel)}).getBoundingClientRect(); return { x: b.left + 2, y: b.top + 2, width: b.width - 4, height: b.height - 4 }; })()`);
    const { data } = await app.send("Page.captureScreenshot", { format: "png", clip: { ...clip, scale: 1 } });
    const px = pngPixels(Buffer.from(data, "base64"));
    let bare = 0;
    for (let y = 0; y < px.h; y++) for (let x = 0; x < px.w; x++) if (apart(px.rgb(x, y), [255, 255, 255]) < 12) bare++;
    return bare;
  };

  for (const device of DEVICES) {
    await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: SCALE, mobile: device.mobile });
    await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    for (const theme of PICTURES ? ["dark", "light"] : ["light"]) {
      const base = `docs-symbols-tracked-${device.name}-${theme}`;
      const fault = (what) => faults.push(`${base}: ${what}`);
      await app.run(`(localStorage.setItem("pill.theme", ${J(theme)}), true)`);
      await app.send("Page.reload", { ignoreCache: false });
      await sleep(500);
      await until("typeof __pill !== 'undefined' && !!document.querySelector('.col, .main') && !!__pill.the()?.status?.features");
      await app.run(`(async () => { const b = Uint8Array.from(atob(${J(CALIBRI_FACE)}), (c) => c.charCodeAt(0)); document.fonts.add(await new FontFace("Calibri", b).load()); return true; })()`);
      const keep = (name, bytes) => registerKept(app.hub, { project, thread, name: `${name} (${device.name} ${theme}).docx`, mime: DOCX, bytes: Buffer.from(bytes) });
      const open = (file) => app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(file)} } })`);
      const checklist = keep("Release checklist", FILE);
      await open(checklist);
      await until(`document.querySelectorAll(${J(`${DOC} .dlv-rl-del .dlv-doc-sym`)}).length >= 8`).catch(() => fault("struck symbols were not drawn"));
      await until(`[...document.fonts].some((f) => /Pill Office Symbols/.test(f.family) && f.status === "loaded")`);

      const seen = await app.run(SEEN);
      await shot(`${base}-all`, seen);
      if (J(seen.text) !== J(LINES.map(([, t]) => t))) fault(`the text reads ${J(seen.text)}`);
      const colours = new Map();
      for (const [k, [, , want]] of LINES.entries()) {
        const got = seen.marks[k];
        if (J(got.map(([, s, d]) => [s, d])) !== J(want.map(([, s, d]) => [s, d]))) fault(`line ${k} is marked ${J(got)}`);
        for (const [i, [who]] of want.entries()) if ((colours.get(who) ?? colours.set(who, got[i]?.[0]).get(who)) !== got[i]?.[0]) fault(`line ${k}: ${who}'s mark ${i} has another's colour`);
      }
      if (new Set(colours.values()).size !== 2) fault(`two people, colours ${J([...colours])}`);
      if (J(seen.cells.map((c) => c.map(([, s, d]) => [s, d]))) !== J([[[true, "\u2713"], [false, "\u{1F5F6}"]], [[true, "\u2713 with notes"]]])) fault(`the cells are marked ${J(seen.cells)}`);
      for (const s of seen.struck) if (!s.own || s.wide < 3 || Math.abs(s.line - s.wide) > 0.5) fault(`a struck symbol ${J(s)}`);
      await heldLines(fault, "all", [1, 2, 4, 5, 6], 4);
      const cells = await linesOf(`${DOC} td[data-cell="2:2"]`);
      if (cells.length !== 1 || !cells[0].words || J(cells[0].rows) !== J(cells[0].words)) fault(`the cell's symbol is lined through at ${J(cells)}`);
      if (seen.bars) fault(`${seen.bars} change bars beside changes the words show`);
      if (seen.overflowX) fault("scrolls sideways");

      await open(keep("Handover notes", HANDOVER));
      await until(`document.querySelectorAll(${J(`${DOC} :is(.dlv-rl-del,.dlv-rl-ins).is-move .dlv-doc-sym`)}).length === 4 && document.querySelector(${J(`${DOC} [data-block="5"] .dlv-rl-del .dlv-doc-sym`)})`).catch(() => fault("the moved symbols were not drawn"));
      await sleep(400);
      const face = await app.run(`getComputedStyle(document.querySelector(${J(`${DOC} [data-block="3"] .dlv-rl-del`)})).fontFamily`);
      if (!/^"?Calibri/.test(face)) fault(`the second file is set in ${face}`);
      await heldLines(fault, "Calibri", [1, 2, 3, 4, 5], 7);
      if (device.name === "desktop" && PICTURES) {
        await press(`${DOC} [data-block="1"] .dlv-rl-del .dlv-doc-sym`);
        await until(`document.querySelector(".dlv-rl-card[data-on]")`).catch(() => fault("a moved symbol pressed did not open its card"));
        await sleep(1200);
        const cards = await app.run(`[...document.querySelectorAll(".dlv-rl-card")].map((e) => e.textContent)`);
        await shot(`${base}-moved`, { cards });
        if (cards.filter((c) => /Move/.test(c)).length !== 2) fault(`the moved passage's cards read ${J(cards)}`);
      }
      const contrast = async (view, blocks, least) => {
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "forced-colors", value: "active" }] });
        if (view === "contrast") await shot(`${base}-contrast`, { forced: await app.run(`matchMedia("(forced-colors: active)").matches`) });
        await heldLines(fault, view, blocks, least, { ink: [0, 0, 0] });
        await app.send("Emulation.setEmulatedMedia", { features: [] });
      };
      if (theme === "light") await contrast("contrast, Calibri", [1, 2, 3, 4, 5], 7);
      await open(checklist);
      await until(`document.querySelectorAll(${J(`${DOC} .dlv-rl-del .dlv-doc-sym`)}).length >= 8`).catch(() => fault("the checklist did not open again"));
      await sleep(400);
      if (device.name !== "desktop") continue;
      if (theme === "light") await contrast("contrast", [1, 2, 4, 5, 6], 4);
      if (!PICTURES) continue;
      if (theme === "dark") {
        const dim = async () => {
          await press(MORE);
          await until(`[...document.querySelectorAll("[role=menuitemcheckbox]")].some((e) => /Dim paper/.test(e.textContent))`).catch(() => fault("the menu has no Dim paper"));
          await press("[role=menuitemcheckbox]", "Dim paper");
          // The menu stays open on a choice that is on or off.
          await escape();
          await until(`!document.querySelector("[role=menuitemcheckbox]")`).catch(() => fault("the menu did not close"));
          await sleep(500);
        };
        await dim();
        if ((await app.run(`document.querySelector(${J(DOC)}).dataset.paper`)) !== "dim") fault("the paper was not dimmed");
        await shot(`${base}-dimmed`, {});
        await heldLines(fault, "dimmed", [1, 2, 4, 5, 6], 4, { dim: 0.82 });
        await dim();
        if ((await app.run(`document.querySelector(${J(DOC)}).dataset.paper`)) === "dim") fault("the paper stayed dimmed");
      }
      await press(`${DOC} [data-block="2"] .dlv-rl-del .dlv-doc-sym`);
      await until(`document.querySelector(".dlv-rl-card[data-on]")?.textContent.includes("passed")`).catch(() => fault("a struck symbol pressed did not open its card"));
      await sleep(1200);
      await shot(`${base}-chosen`, { card: await app.run(`document.querySelector(".dlv-rl-card[data-on]")?.textContent ?? null`) });
      const on = `${DOC} [data-block="2"] .dlv-rl-del.is-on`;
      const bare = await paperIn(on);
      console.log(`CHOSEN ${base}: ${bare} bare pixels`);
      if (bare) fault(`${bare} pixels of a chosen change are bare paper`);
      await heldLines(fault, "chosen", [2], 1);
      await press(`${DOC} [data-block="3"] .dlv-rl-ins .dlv-doc-sym`);
      const cardOf = await app.run(`document.querySelector(".dlv-rl-card[data-on]")?.textContent ?? ""`);
      if (theme === "dark") console.log(`CARD of a symbol put in alone: ${J(cardOf)}`);
      // The press opened its paragraph's box, which hides its symbols until it closes.
      await escape();
      await until(`!document.querySelector(${J(`${DOC} textarea`)})`).catch(() => fault("the box did not close"));
      for (const view of ["Simple", "Clean"]) {
        await press(".dlv-rl-row [role=radio]", view);
        await until(`!document.querySelector(${J(`${DOC} .dlv-rl-del`)})`).catch(() => fault(`${view} shows words struck`));
        const left = await app.run(`({ symbols: [...document.querySelectorAll(${J(`${DOC} .dlv-doc-sym`)})].map((e) => e.dataset.sym).join(" "), marks: document.querySelectorAll(${J(`${DOC} :is(.dlv-rl-ins,.dlv-rl-del)`)}).length, bars: document.querySelectorAll(${J(`${DOC} .dlv-rl-changebar`)}).length })`);
        await shot(`${base}-${view.toLowerCase()}`, left);
        if (left.symbols !== "\u{1F5F6} \u2713  \u2713 \u{1F5F6} \u2713" || left.marks) fault(`${view}: ${J(left)}`);
        if ((view === "Simple") !== left.bars > 0) fault(`${view}: ${left.bars} change bars`);
      }
    }
  }
} catch (e) {
  faults.push(String(e?.stack ?? e));
  const { data } = await app.send("Page.captureScreenshot", { format: "png" }).catch(() => ({}));
  if (data) writeFileSync(join(out, "fault.png"), Buffer.from(data, "base64"));
} finally {
  await app.close();
}
writeFileSync(join(out, "docs-symbols-tracked-facts.json"), J({ facts, faults }, null, 2));
console.log(`docs-symbols-tracked-shots at ${SCALE}x: ${facts.length} pictures, ${faults.length} faults`);
for (const f of faults) console.log(`FAULT ${f}`);
process.exit(faults.length || facts.length !== (PICTURES ? 16 : 0) ? 1 : 0);
