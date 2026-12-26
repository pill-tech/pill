// Iter 1.5 · Minimal Office & PDF chrome, measured in a page: shared by `minimal-chrome-parity.test.mjs` (which holds
// the numbers) and `minimal-chrome-shots.mjs` (which writes them next to its pictures). Opening a file of the File
// Format Showcase (`demo/deliverables-showcase.mjs`) Expanded (Full screen on a phone), its proposed revision through
// Version history, and a PDF's editor with its Text box tool chosen; then one read of the chrome around it. `still` and
// `awayFromFiles` are shared with `office-menu-bars-probe.mjs` too.

const J = JSON.stringify;
export const MAIN = "section.dlv:not([data-placement=inline])";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** What draws each kind, once it has. */
export const READY = { xlsx: ".dlv-grid td", docx: ".dlv-office-doc .dlv-para", pdf: ".dla-pdf-canvas" };

/**
 * What a page expression reads once the page has come to rest: the same on three reads a drawn frame apart, `ok`
 * holding of it, and nothing in `scope` (a selector, its elements and all under them) still moving (a transition or an
 * animation running). It answers as soon as the page is still, never after a fixed wait, and says what it last read if
 * the page is not still in `ms`.
 */
export async function still(app, expr, { ok = (v) => v != null, scope = "", what = "the page", reads = 3, ms = 8_000 } = {}) {
  const moving = scope ? `[...document.querySelectorAll(${J(scope)})].reduce((n, e) => n + e.getAnimations({ subtree: true }).filter((a) => a.playState === "running").length, 0)` : "0";
  const read = `(async () => { await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))); return { v: ${expr}, moving: ${moving} }; })()`;
  const end = Date.now() + ms;
  let before = null;
  let same = 0;
  // The last read that threw (a page between documents, an expression that failed), kept to say why if the page never
  // comes to rest: a later read that answers does not drop it.
  let failed = null;
  for (;;) {
    const now = await app.run(read).catch((e) => ((failed = e), null));
    const text = now ? J(now.v) : null;
    same = now && now.moving === 0 && ok(now.v) ? (text === before ? same + 1 : 1) : 0;
    before = text;
    if (same >= reads) return now.v;
    if (Date.now() > end) {
      const why = failed ? `; last thrown: ${String(failed?.message ?? failed).slice(0, 600)}` : "";
      throw new Error(`${what}: not at rest in ${ms} ms (last read ${String(J(now)).slice(0, 600)}${why})`, failed ? { cause: failed } : undefined);
    }
  }
}

/**
 * Away from any file, so the next one opens afresh: the shared surface waits a moment, parked, for a next host
 * (sharedSurface.tsx `HANDOFF_MS`) and would take the same file up again. Waited for by what the page holds: no
 * surface drawn, and none parked.
 */
export async function awayFromFiles(app) {
  await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
  await app.until(`!document.querySelector(${J(MAIN)}) && !document.querySelector(".dlv-park section.dlv")`, 15_000);
}

/** A file Expanded, afresh (away from any file first), once it is drawn and the surface has come to rest. */
export async function openFile(app, w, key) {
  await awayFromFiles(app);
  await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(w.files[key].deliverable)} } })`);
  await app.until(`!!document.querySelector(${J(`${MAIN} ${READY[key]}`)})`, 45_000);
  await still(app, PROBE, { scope: MAIN, what: `the ${key} file Expanded`, ms: 15_000 });
}

/** The workbook's proposed revision (Rev 3), picked in Version history: read only, its View-only strip drawn. */
export async function openProposed(app, w) {
  await openFile(app, w, "xlsx");
  await app.run(`(document.querySelector(${J(`${MAIN} .dlv-bar .dlv-rev-btn`)}).click(), true)`);
  await app.until(`!!document.querySelector('[role=menu][aria-label="Version history"] .dlv-rev-row')`, 8_000);
  await app.run(`(() => { const r = [...document.querySelectorAll('[role=menu][aria-label="Version history"] .dlv-rev-row')].find((x) => /Proposed/.test(x.querySelector(".dlv-rev-tag")?.textContent ?? "")); r?.click(); return !!r; })()`);
  await app.until(`!!document.querySelector(${J(`${MAIN} [data-readonly-chrome="true"]`)}) && !!document.querySelector(${J(`${MAIN} .dlv-grid td`)})`, 30_000);
  // The menu hands the focus back to its trigger: let it go, so the bar is seen as it rests.
  await app.run(`(document.activeElement?.blur?.(), true)`);
  await sleep(700);
}

/** A PDF with its editor on and Text box chosen: the editor's bar and its size stepper under it. */
export async function openPdfText(app, w) {
  await openFile(app, w, "pdf");
  await app.until(`!!document.querySelector(${J(`${MAIN} .pdfe-toggle`)})`, 10_000);
  await app.run(`(document.querySelector(${J(`${MAIN} .pdfe-toggle`)}).click(), true)`);
  await app.until(`!!document.querySelector(${J(`${MAIN} .pdfe-bar`)})`, 30_000);
  await app.run(`(document.querySelector(${J(`${MAIN} .pdfe-groups button[aria-label="Text box"]`)})?.click(), true)`);
  await app.until(`!!document.querySelector(${J(`${MAIN} .pdfe-size`)})`, 8_000).catch(() => {});
  await sleep(600);
}

/**
 * One read of the surface's chrome: the bar's height; Notes at rest (its fill, its corners, the face a finger's
 * target paints); every row stacked between the bar and the file; the strip (one line, where it stands); the
 * View-only strip and the formula bar; the PDF editor's bars, its size stepper and any words in its bar.
 */
export const PROBE = `(() => {
  const s = document.querySelector(${J(MAIN)});
  if (!s) return null;
  const shown = (e) => !!e && e.getClientRects().length > 0 && getComputedStyle(e).visibility !== "hidden";
  const R = (e) => { const r = e.getBoundingClientRect(); return { top: Math.round(r.top), bottom: Math.round(r.bottom), left: Math.round(r.left), right: Math.round(r.right), w: Math.round(r.width), h: Math.round(r.height) }; };
  const cs = (e) => getComputedStyle(e);
  const face = (e) => { if (!e) return null; const c = cs(e); const r = e.getBoundingClientRect(); return { w: Math.round(r.width - parseFloat(c.borderLeftWidth) - parseFloat(c.borderRightWidth)), h: Math.round(r.height - parseFloat(c.borderTopWidth) - parseFloat(c.borderBottomWidth)), target: { w: Math.round(r.width), h: Math.round(r.height) }, radius: parseFloat(c.borderTopLeftRadius), fill: c.backgroundColor, clip: c.backgroundClip }; };
  const bar = s.querySelector(".dlv-bar");
  const notes = s.querySelector(".dlv-notes-btn");
  const strip = s.querySelector("[data-strip]");
  // Docs' tools stand in one block inside their strip: the line is that block's.
  const run = strip?.querySelector(":scope > .dlv-strip-run") ?? strip;
  const kids = run ? [...run.children].filter(shown) : [];
  const tops = kids.map((k) => Math.round(k.getBoundingClientRect().top + k.getBoundingClientRect().height / 2));
  const firstTool = strip ? [...strip.querySelectorAll(".dlv-tool.is-icon")].find(shown) : null;
  // Rows between the bar and the file's first line (a sheet's grid, a document's page, a PDF's page).
  const body = s.querySelector(".dlv-grid-wrap, .dlv-office-doc, .dlv-pages-page, .dla-pdf-view");
  const bodyTop = body ? body.getBoundingClientRect().top : 0;
  const rows = [...s.querySelectorAll(".dlv-tool-row, .dlv-docs-menubar, .dlv-sheet-menubar, .dlv-office-tools, .dlv-formula, .dla-tools, .pdfe-groups, .pdfe-sub")]
    .filter(shown).filter((e) => !e.closest(".dlv-bottom")).filter((e) => e.getBoundingClientRect().bottom <= bodyTop + 1)
    .map((e) => ({ cls: e.className.split(" ")[0], h: Math.round(e.getBoundingClientRect().height) }));
  const ro = s.querySelector("[data-readonly-chrome='true']");
  const formula = s.querySelector(".dlv-formula input");
  const size = s.querySelector(".pdfe-size select");
  const sizeBox = s.querySelector(".pdfe-size");
  // A control that has a face is a pill, with no ring (rul_01MACWFTBZBF11Q0BDW97AMY11): the face's own corner, inside any
  // clear border, at least half the face's height across and down. A corner is drawn as the browser draws it: a
  // percentage of the box, and all of them scaled down together where two would meet.
  const pill = (b) => {
    const c = cs(b), w = b.offsetWidth, h = b.offsetHeight, bi = parseFloat(c.borderLeftWidth), bb = parseFloat(c.borderTopWidth);
    const at = (v, side) => (v.endsWith("%") ? (parseFloat(v) / 100) * side : parseFloat(v));
    const corners = ["TopLeft", "TopRight", "BottomRight", "BottomLeft"].map((k) => { const v = c["border" + k + "Radius"].split(" "); return [at(v[0], w), at(v.at(-1), h)]; });
    const [tl, tr, br, bl] = corners;
    const fit = Math.min(1, w / Math.max(tl[0] + tr[0], bl[0] + br[0], 1), h / Math.max(tl[1] + bl[1], tr[1] + br[1], 1));
    return corners.every(([rx, ry]) => Math.min(rx * fit - bi, ry * fit - bb) >= (h - bb * 2) / 2 - 0.5);
  };
  const square = [...s.querySelectorAll(".dlv-bar .dlv-tools button, [data-strip] button, .dla-tools button, .pdfe-bar button")].filter(shown)
    .filter((b) => !b.closest(".pdfe-swatches")).filter((b) => cs(b).backgroundColor !== "rgba(0, 0, 0, 0)" && (!pill(b) || cs(b).boxShadow.includes("inset")))
    .map((b) => b.getAttribute("aria-label") ?? b.textContent.trim().slice(0, 20));
  return {
    placement: s.dataset.placement, narrow: s.hasAttribute("data-narrow"), coarse: matchMedia("(pointer: coarse)").matches, vw: innerWidth,
    bar: bar ? R(bar) : null,
    notes: notes ? { ...face(notes), pressed: notes.getAttribute("aria-pressed"), count: notes.dataset.count, n: notes.querySelector(".dlv-notes-n")?.textContent ?? null, nColor: notes.querySelector(".dlv-notes-n") ? cs(notes.querySelector(".dlv-notes-n")).color : null } : null,
    toolRow: [...s.querySelectorAll(".dlv-tool-row")].some(shown),
    rows,
    strip: strip ? { where: strip.closest(".dlv-bottom") ? "foot" : "head", wrap: cs(run).flexWrap, oneLine: tops.every((t) => Math.abs(t - tops[0]) <= 2), box: R(strip), history: !!strip.querySelector(".dlv-strip-history"), save: !!strip.querySelector(".dlv-save-tool, [aria-label=Save]"), menus: shown(strip.querySelector(".dlv-docs-menus, .dlv-mb-compact")), viewSwitchTop: (() => { const v = strip.querySelector(".dlv-office-viewswitch"); return v ? Math.round(v.getBoundingClientRect().top + v.getBoundingClientRect().height / 2) : null; })(), firstTop: tops[0] ?? null, tool: face(firstTool) } : null,
    menubar: shown(s.querySelector(".dlv-docs-menubar, .dlv-sheet-menubar")),
    navHistory: !!s.querySelector(".dlv-bar .dlv-nav-history"),
    readOnly: ro ? { shown: shown(ro), viewOnly: [...s.querySelectorAll(".dlv-view-only")].filter(shown).map((e) => e.textContent.trim()), view: shown(s.querySelector(".dlv-sheet-viewmenu")), copy: shown(s.querySelector("[data-strip] button[aria-label=Copy]")), find: shown(s.querySelector(".dlv-sheet-find input")) } : null,
    formula: formula ? { shown: shown(formula), readOnly: formula.readOnly, disabled: formula.disabled } : null,
    tabs: [...s.querySelectorAll(".dlv-sheet-foot .dlv-tab")].filter(shown).length,
    pdf: s.querySelector(".dla-pdf") ? { viewRow: shown(s.querySelector(".dla-tools")), zoomInBar: shown(s.querySelector(".pdfe-groups .pdfe-view [aria-label='Zoom in']")), hint: !!s.querySelector(".pdfe-hint"), barWords: [...s.querySelectorAll(".pdfe-bar span")].filter(shown).filter((e) => !e.closest("button,label,select") && /\\w{4,}/.test(e.textContent)).map((e) => e.textContent.trim().slice(0, 40)), size: size ? { clipped: size.scrollWidth > size.clientWidth + 1, w: Math.round(size.getBoundingClientRect().width), text: size.value } : null, sizeFace: sizeBox ? Math.round(parseFloat(getComputedStyle(sizeBox, "::before").height)) : null } : null,
    square,
    // P1-2: under a finger a plated control's fill stays inside its 32px face (\`background-clip:padding-box\`).
    bleed: [...s.querySelectorAll(".dlv-bar button, [data-strip] button, .dlv-sheet-foot .dlv-tab, .dlv-office-viewswitch button, .dla-tools button, .pdfe-bar button, .dlv-sheet-stat-pick")].filter(shown)
      .filter((b) => { const c = cs(b); return parseFloat(c.borderTopWidth) >= 6 && c.backgroundColor !== "rgba(0, 0, 0, 0)" && c.backgroundClip !== "padding-box"; })
      .map((b) => b.getAttribute("aria-label") ?? b.textContent.trim().slice(0, 20)),
    // P1-1: a view row's tool under a mouse paints its whole box (never the finger's 32px-in-44px face).
    dlaFace: face([...s.querySelectorAll(".dla-tools .dla-tool, .pdfe-view .dla-tool")].find(shown)),
    // R2-1: every painted button in the PDF editor's bars (Undo, Redo; no Save: every edit saves itself) shows a face at
    // most 32px tall.
    pdfBarFaces: [...s.querySelectorAll(".pdfe-bar button")].filter(shown).map((b) => ({ label: b.getAttribute("aria-label") ?? b.textContent.trim().slice(0, 20), ...face(b) })).filter((f) => f.fill !== "rgba(0, 0, 0, 0)"),
    bottom: (() => { const b = s.querySelector(".dlv-bottom"); return b ? { shown: shown(b), pdfBar: !!b.querySelector(".pdfe-bar"), strip: !!b.querySelector("[data-strip]") } : null; })(),
    editInBar: !!s.querySelector(".dlv-bar .pdfe-toggle"),
    overflowX: Math.max(0, Math.round(document.scrollingElement.scrollWidth - document.scrollingElement.clientWidth)),
  };
})()`;

/**
 * An edit staged on the PDF whose editor is on with Text box chosen: a box typed on the page and put down (its field
 * let go), so it saves itself a moment later. Resolves once Undo can be pressed in the editor's bar.
 */
export async function makePdfDirty(app) {
  const at = await app.run(`(() => { const r = document.querySelector(${J(`${MAIN} .dla-pdf-page`)}).getBoundingClientRect(); return { x: Math.round(r.left + r.width * 0.3), y: Math.round(r.top + Math.min(r.height * 0.4, 260)) }; })()`);
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: 1 });
  await app.until(`document.activeElement?.classList.contains("pdfe-typing")`, 8_000);
  await app.send("Input.insertText", { text: "Iter" });
  await sleep(200);
  // Put down as the PDF suites do: its field let go (pdf-acrobat-parity.test.mjs \`typeTextBox\`).
  await app.run(`(document.activeElement.blur(), true)`);
  await app.until(`!!document.querySelector(${J(`${MAIN} .pdfe-bar [aria-label="Undo"]:not(:disabled)`)})`, 15_000);
  await sleep(300);
}

/**
 * A document's paragraph typed in and let go: it saves itself (instant auto-save, no Save tool). Resolves, once that
 * save has landed, with what the strip and the bar show: any Save tool, the bar's state word, whether Undo is live.
 */
export async function editDocAutosaved(app) {
  const at = await app.run(`(() => { const p = document.querySelectorAll(${J(`${MAIN} .dlv-office-doc .dlv-para`)})[2]; p.scrollIntoView({ block: "center" }); const r = p.getBoundingClientRect(); return { x: Math.round(r.left + Math.min(r.width - 4, 60)), y: Math.round(r.top + r.height / 2) }; })()`);
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: 1 });
  await app.until(`document.activeElement?.classList.contains("dlv-office-edit")`, 8_000);
  await app.send("Input.insertText", { text: " ok" });
  await sleep(200);
  await app.run(`(document.activeElement.blur(), true)`);
  // 700ms after the edit, and its upload.
  await sleep(2500);
  return app.run(`(() => {
    const s = document.querySelector(${J(MAIN)});
    const w = s.querySelector(".dlv-save");
    const undo = s.querySelector('[aria-label="Undo"]');
    return { saveTool: !!s.querySelector(".dlv-save-tool, [aria-label=Save]"), word: w ? w.textContent.trim() : null, cls: w ? w.className : null, undo: undo ? !undo.disabled : null };
  })()`);
}

/** Leaves the PDF's editor with its edits dropped, so the next device opens it clean. */
export async function dropPdfEdits(app) {
  await app.run(`(window.confirm = () => true, sessionStorage.clear(), document.querySelector(${J(`${MAIN} .pdfe-toggle`)})?.click(), true)`);
  await sleep(400);
}

/** The four devices the spec names: a desktop under a mouse, an iPad on its side and upright, a phone, under a finger. */
export const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
  { name: "ipad-land", width: 1194, height: 834, touch: true, mobile: false },
  { name: "ipad-port", width: 834, height: 1194, touch: true, mobile: false },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true },
];

/** The page as the device is: its size, a finger or not, a phone's own screen. */
export async function device(app, d, dsf = 0) {
  await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: dsf, mobile: d.mobile });
  await app.send("Emulation.setTouchEmulationEnabled", d.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await sleep(300);
}
