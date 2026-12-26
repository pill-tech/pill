// Files of any size in the running app (demo/run.mjs: a real hub, a stand-in node, the built app), and pictures of them for
// looking at by eye (the 4-layer UI gate's layer 3): bugs/triage #55051 and itm_01MAN19P89T5XTHP4CXS61JARD, where a 13 MB page
// said "Too large to preview here" on an iPad. Held here on a desktop (1440 by 900), a tablet each way up (834 by 1194,
// 1194 by 834, a finger) and a phone (390 by 844, a finger), in Dark and Light, through a relay unless said:
//
//   - a 14.8 MB page: how far it has got with Cancel, then drawn; cancelled, its kind and size with Load preview; dropped
//     part way, Try again; a page of 34 MB drawn too, and its Source a window at a time;
//   - a 6 MB Markdown document: its Source, its Preview read whole, then drawn a part at a time, its tools kept as it is
//     read on; one of a single 5 MB fenced log, the page never held;
//   - a 40 MB table: its first rows at once, its whole size and Download; a small one that edits; a 5 MB log, past 4 MiB
//     with Load more to its end; a 3 MB code file, plain;
//   - a 9 MB picture, a 6 MB SVG, a 10 MB model and a 9 MB workbook read whole, their bars seen, then drawn; the workbook
//     cancelled, its kind and size where its bar stood; one past the engine's limits, which opens in Excel;
//   - a Download over the line: its toast's bar, its figures and Cancel, which stops it, clear of the file's own tools;
//   - a reply's picture of 17 MB coming in, and its drawing of 6 MB, which says its size, with Open;
//   - the page pinned on its ask, and in its thread's card: its kind and size, never read whole; a video's card where the
//     hub is on another origin;
//   - a file an older hub refuses for its size: its name, its size and Download, no Try again;
//   - straight from the hub, the page drawn with one read of its address;
//   - a picture whose line drops part way: the workbook's card, Try again (which draws it) and Download;
//   - the page pinned on a notice, and each pin's box: no line round it, a tone of its own, the file a well inside it;
//   - a picture, a PDF, a workbook, a table and a Word file pinned, the picture with its Notes open, and Find open in a
//     document: the well's corners under each file's own tools, Find's field and the step a control the keys are on takes;
//   - the pin's place while its file is read, and once that read failed: the same panel, Try again a step on it;
//   - the ask's own screen on the narrowest iPhone (375 by 812) too.
//
// No screen says a file is too large. The relay is stood in on the app's own status alone (`viaRelay` below): the way it
// says it is on. Every byte is then read over the line as through pill.link (`attachment.file`), from the real hub.
//
//   CHROME=… node test/deliverables-large-shots.mjs <folder> [desktop|tablet|landscape|phone|phone375] [dark|light] [<state>,…]
//
// One device (and mode) named: that one alone, on a demo of its own, so they run side by side. States named (`PICTURES`
// below, `office-streaming,html-preview`): their pictures alone, with every check of the steps that take them. Writes
// <state>-<device>-<mode>.png and manifest.json, or manifest-<device>-<mode>.json (with `checks`). Exits 1 when a check failed.

import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { VERSIONS, cmd, registerKept, rows, workbook } from "./deliverables-seed.mjs";
import { docxOf, para, section, words } from "./docx-fixture.mjs";
import { forest, generated, knot, lake, linesOf, recording, screenshot } from "./large-files.mjs";
import * as Unopened from "./office-unopened-files.mjs";
import { mixedPdf } from "./pdf-fixtures.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const out = resolve(process.argv[2] ?? "deliverables-large-shots");
mkdirSync(out, { recursive: true });
const only = process.argv[3] ?? "";

const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
  { name: "tablet", width: 834, height: 1194, touch: true, mobile: false },
  { name: "landscape", width: 1194, height: 834, touch: true, mobile: false },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true },
  // The narrowest iPhone still sold: the ask alone, where the card has the least room.
  { name: "phone375", width: 375, height: 812, touch: true, mobile: true, askAlone: true },
].filter((d) => !only || d.name === only);
if (!DEVICES.length) throw new Error(`no device called ${only}`);
const onlyMode = process.argv[4] ?? "";
const MODES = ["dark", "light"].filter((m) => !onlyMode || m === onlyMode);
/** The pictures each step takes, so a run asked for a few (the fifth argument, `office-streaming,html-preview`) takes its steps alone. */
const PICTURES = {
  page: ["html-streaming", "html-cancelled", "html-preview"],
  download: ["download-progress"],
  document: ["md-source", "md-streaming", "md-preview", "md-preview-far", "md-fenced-log"],
  table: ["csv-first-rows", "csv-editable", "log-window", "log-end", "code-plain"],
  pictures: ["picture-streaming", "picture-drawn", "svg-large", "picture-dropped"],
  office: ["office-streaming", "office-cancelled", "office-drawn", "office-opens-in"],
  model: ["model-streaming", "model-drawn"],
  reply: ["reply-streaming", "reply-tile"],
  ask: ["ask-streaming", "ask-preview", "older-hub"],
  pins: ["notice-pin", "pin-picture", "pin-pdf", "pin-workbook", "pin-table", "pin-word", "pin-notes", "pin-notes-open", "pin-find", "pin-loading", "pin-failed"],
  thread: ["card", "card-document", "card-row", "card-video", "side-panel-streaming"],
};
const asked = (process.argv[5] ?? "").split(",").filter(Boolean);
for (const a of asked) if (!Object.values(PICTURES).flat().includes(a)) throw new Error(`no picture called ${a}`);

const manifest = [];
const checks = [];
const check = (name, ok, detail = "") => {
  checks.push({ name, ok: !!ok, detail: String(detail).slice(0, 600) });
  console.log(`${ok ? "CHECK ok" : "CHECK FAIL"} ${name}${detail && !ok ? `: ${String(detail).slice(0, 600)}` : ""}`);
};

// ------------------------------------------------------------------------------------------------ the files

/** A review page of `n` screenshots written in it, as an agent hands one over. */
const page = (title, n, w, h) =>
  Buffer.from(`<html><head><title>${title}</title><style>body{font:16px/1.5 Inter,"DejaVu Sans","Liberation Sans",Arial,sans-serif;margin:32px;color:#222;background:#fff}h1{font-size:26px}main{display:grid;grid-template-columns:repeat(auto-fill,minmax(260px,1fr));gap:24px}figure{margin:0}img{width:100%;border-radius:12px;display:block}figcaption{margin-top:8px;color:#555}</style></head><body><h1>${title}</h1><main>
${Array.from({ length: n }, (_, i) => `<figure><img alt="Setup step ${i + 1}" src="data:image/png;base64,${screenshot(w, h, i).toString("base64")}"><figcaption>Setup step ${i + 1}</figcaption></figure>`).join("\n")}
</main></body></html>\n`);

const LARGE = page("Integration setup, link labels", 42, 332, 265);
const FILES = {
  large: { name: "int-setup-link-labels.html", mime: "text/html", bytes: LARGE },
  // Nothing here draws it, whatever its size: its card is one row, beside the large page's strip.
  bundle: { name: "Launch assets.zip", mime: "application/zip", bytes: Buffer.concat([Buffer.from("504b0304", "hex"), Buffer.alloc(9 << 20, 0x5a)]) },
  huge: { name: "Full screen archive.html", mime: "text/html", bytes: page("Full screen archive", 42, 520, 390) },
  guide: {
    name: "Operations handbook.md",
    mime: "text/markdown",
    bytes: Buffer.from(
      `# Operations handbook\n\nHow the service is run, week by week.\n\n${Array.from({ length: 32_000 }, (_, i) => `## Week ${i + 1}\n\nThe on-call engineer checks **${(i * 37) % 90} alerts**, writes up what changed, and hands over with [the rota](https://example.com/rota/${i}).\n\n- Restarted ${(i * 7) % 12} workers\n- Closed ${(i * 13) % 40} tickets\n\n`).join("")}The last week ends here.\n`,
    ),
  },
  drawing: { name: "Forest at dusk.svg", mime: "image/svg+xml", bytes: forest(6.2 * (1 << 20)) },
  log: { name: "release-build.log", mime: "text/plain", bytes: Buffer.from(Array.from({ length: 72_000 }, (_, i) => `09:${String(i % 60).padStart(2, "0")} step ${i} — compiled one more unit of the release build\n`).join("")) },
  picture: { name: "Lake, full size.png", mime: "image/png", bytes: lake(2000, 1550) },
  table: { name: "Orders export.csv", mime: "text/csv", bytes: Buffer.from(`order,region,total\n${Array.from({ length: 1_600_000 }, (_, i) => `${100_000 + i},Region ${i % 9},${(i * 37) % 9973}.50`).join("\n")}\n`) },
  book: { name: "Orders with photos.xlsx", mime: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", bytes: Unopened.padded(workbook(VERSIONS[0]), 9 << 20) },
  // Nothing wrong with it, past what the engine unpacks: it opens in its own program.
  ledger: { name: "Sales ledger 2026.xlsx", mime: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", bytes: Unopened.large(workbook(VERSIONS[0])) },
  code: { name: "routes.gen.ts", mime: "text/typescript", bytes: generated(3 << 20) },
  model: { name: "Knot, print quality.stl", mime: "model/stl", bytes: knot(10 << 20) },
  small: { name: "Regions.csv", mime: "text/csv", bytes: Buffer.from(`region,lead,orders,total\n${Array.from({ length: 60 }, (_, i) => `Region ${i + 1},Team ${(i % 7) + 1},${(i * 37) % 400},${(i * 991) % 9973}.50`).join("\n")}\n`) },
  runlog: { name: "Nightly run.md", mime: "text/markdown", bytes: Buffer.from(`# Nightly run\n\nEvery check of the night, as it was printed.\n\n\`\`\`log\n${linesOf(5 << 20, (i) => `02:${String(Math.floor(i / 60) % 60).padStart(2, "0")}:${String(i % 60).padStart(2, "0")} check ${i} passed in ${(i * 37) % 900} ms`)}\n\`\`\`\n`) },
  clip: { name: "Walkthrough.mp4", mime: "video/mp4", bytes: recording(12 << 20) },
};
/** Small files, each pinned on an ask of its own: what the pin looks like round each kind. `drawn`: once it shows; `band`: its own tools. */
const PINS = {
  picture: { name: "Setup, first step.png", mime: "image/png", bytes: screenshot(900, 640, 0), drawn: ".dla-stage:not([data-wait]) img", band: ".dla-tools" },
  pdf: { name: "Vendor renewal.pdf", mime: "application/pdf", bytes: Buffer.from(mixedPdf()), drawn: ".dla-pdf-page:not([hidden]) canvas", band: ".dla-tools" },
  workbook: { name: "Q4 budget.xlsx", mime: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", bytes: workbook(VERSIONS[1]), drawn: ".dlv-grid-wrap table", band: ".dlv-formula, .dlv-sheet-chrome" },
  table: { name: "Orders by region.csv", mime: "text/csv", bytes: Buffer.from(`order,region,total\n${Array.from({ length: 60 }, (_, i) => `${1000 + i},Region ${i % 9},${(i * 37) % 997}.50`).join("\n")}\n`), drawn: ".dla-grid-row", band: ".dla-tools" },
  word: { name: "Renewal summary.docx", mime: "application/vnd.openxmlformats-officedocument.wordprocessingml.document", bytes: Buffer.from(docxOf(["Renewal summary", "The contract renews on 1 March for twelve months.", "Spend stays inside the agreed budget."].map((t) => para(words(t))).join("") + section(12240, 15840), screenshot(8, 8, 0))), drawn: ".dlv-office-docwrap", band: ".dlv-docs-head" },
  notes: { name: "Setup notes.md", mime: "text/markdown", bytes: Buffer.from(`# Setup notes\n\n${["Every link now says where it goes.", "The setup sheet opens on the first step.", "Each step names the screen it leads to."].join("\n\n")}\n`), drawn: ".dla-md-body" },
};
const MiB = 1 << 20;
/** The hub's own refusal of a kept file asked for whole (`visual_render.rs` `kept_bytes`), word for word. */
const REFUSED = "that file is over 8 MiB: read it in pieces, with `offset` and `length`";
const mb = (n) => `${Math.round(n / MiB)} MB`;
/** The app's own words for a size that stands still: one decimal under 10. */
const mbWords = (n) => (n < 10 * MiB ? `${Math.round((n / MiB) * 10) / 10} MB` : mb(n));
/** A bar's: its decimal always there under 10, so the figures keep their width. */
const barWords = (n) => (n < 10 * MiB ? `${(Math.round((n / MiB) * 10) / 10).toFixed(1)} MB` : mb(n));
/** How far two opaque `rgb()` colours stand apart (WCAG 2). */
const contrast = (a, b) => {
  const lum = (c) => c.match(/[\d.]+/g).slice(0, 3).map((v) => (v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4).reduce((t, v, i) => t + v * [0.2126, 0.7152, 0.0722][i], 0);
  const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
};

// -------------------------------------------------------------------------------------------------- the run

const app = await openApp({ width: 1440, height: 900, quiet: true, webgl: true });
await app.listen();
try {
  const project = rows(app.hub, "project")[0]?.id ?? null;
  const title = "Link labels in integration setup";
  cmd(app.hub, "thread.create", { ...(project ? { project } : { project: null }), title, harness: "claude-code" });
  const thread = rows(app.hub, "thread").find((t) => t.title === title).id;
  for (const f of Object.values(FILES)) {
    f.id = registerKept(app.hub, { project, thread, name: f.name, mime: f.mime, bytes: f.bytes });
    console.log(`seeded ${f.name} ${f.bytes.length} bytes ${f.id}`);
  }
  check("the seeded page is the size of the one reported", LARGE.length > 14 * MiB && LARGE.length < 16 * MiB, LARGE.length);
  check("the table is past what a table is read whole", FILES.table.bytes.length > 32 * MiB, FILES.table.bytes.length);
  check("the archive is past what a page once was read to", FILES.huge.bytes.length > 32 * MiB, FILES.huge.bytes.length);
  check("the document and the drawing are past 4 MiB", FILES.guide.bytes.length > 5 * MiB && FILES.drawing.bytes.length > 5 * MiB, J([FILES.guide.bytes.length, FILES.drawing.bytes.length]));
  const askTitle = "Sign off the new setup link labels";
  cmd(app.hub, "ask.raise", { thread, title: askTitle, context: "The setup sheet's links now say where they go. Every step is in the page.", parts: [{ id: "ok", kind: "approve", action: "Approve the new labels", does: "Merges the change.", where: FILES.large.name, undo: "Ask for changes before the next release." }] }, thread);
  const ask = rows(app.hub, "ask").find((a) => a.title === askTitle).id;
  const head = rows(app.hub, "deliverable").find((d) => d.id === FILES.large.id).head_revision;
  cmd(app.hub, "deliverable.pin", { ask, deliverables: [{ deliverable: FILES.large.id, revision: head }] });

  // A reply with a picture too large to come in one read, and a drawing too large to be read unasked.
  const film = join(dirname(app.hub), "files", "Film", "Lamp");
  mkdirSync(film, { recursive: true });
  const poster = join(film, "Lake poster.png");
  const plan = join(film, "Forest at dusk.svg");
  writeFileSync(poster, lake(2700, 2200));
  writeFileSync(plan, FILES.drawing.bytes);
  const chat = "Posters for the lake house";
  cmd(app.hub, "thread.create", { project: null, title: chat, harness: "claude-code" });
  const talk = rows(app.hub, "thread").find((t) => t.title === chat).id;
  const member = rows(app.hub, "member")[0]?.id;
  const told = await fetch(`http://127.0.0.1:${app.port}/__demo/say`, {
    method: "POST",
    body: J({ thread: talk, entries: [{ kind: "message", from: { kind: "member", member }, text: "Show me both posters at full size." }, { kind: "text", text: `Both are ready to print.\n\n![Lake poster](${encodeURI(poster)})\n\n![Forest at dusk](${encodeURI(plan)})\n\nThe lake is the one for the hall.` }] }),
  }).then((r) => r.json());
  check("the reply with its pictures is told", told.ok, J(told));

  const posted = cmd(app.hub, "notice.post", { text: "The setup link labels are ready.", key: "large-setup-labels", ...(project ? { project } : {}), thread }, thread);
  const notice = J(posted).match(/ntc_[0-9A-HJKMNP-TV-Z]{26}/)?.[0] ?? rows(app.hub, "notice").find((n) => n.key === "large-setup-labels")?.id;
  cmd(app.hub, "deliverable.pin", { notice, deliverables: [{ deliverable: FILES.large.id, revision: head }] });

  // On a thread of their own: the first thread's cards are counted by the bytes they read.
  const pinsTitle = "Files for sign-off";
  cmd(app.hub, "thread.create", { ...(project ? { project } : { project: null }), title: pinsTitle, harness: "claude-code" });
  const pinsThread = rows(app.hub, "thread").find((t) => t.title === pinsTitle).id;
  for (const f of Object.values(PINS)) {
    f.id = registerKept(app.hub, { project, thread: pinsThread, name: f.name, mime: f.mime, bytes: f.bytes });
    const signOff = `Sign off ${f.name}`;
    cmd(app.hub, "ask.raise", { thread: pinsThread, title: signOff, context: "Ready for a last look before it goes out.", parts: [{ id: "ok", kind: "approve", action: "Approve the file", does: "Sends it on.", where: f.name, undo: "Ask for changes before Friday." }] }, pinsThread);
    f.ask = rows(app.hub, "ask").find((a) => a.title === signOff).id;
    cmd(app.hub, "deliverable.pin", { ask: f.ask, deliverables: [{ deliverable: f.id }] });
  }

  const DLV = "section.dlv:not([data-placement=inline])";
  const go = (screen) => app.run(`__pill.go({ project: ${J(project)}, screen: ${J(screen)} })`);
  const wait = (expr, ms = 30_000) => app.until(expr, ms).then(() => true, () => false);
  /**
   * A fresh page, its line on a relay (`relay`), every `attachment.file` read of it counted, and `refuse`: the hub's own
   * refusal of a large kept file, given to each of those reads while it is on.
   */
  const reload = async (relay, elsewhere = false) => {
    // Off the file first: a page that loads on it asks for its address before anything here is counted.
    await go({ kind: "none" });
    await sleep(200);
    await app.send("Page.reload", { ignoreCache: false });
    await sleep(500);
    await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
    await go({ kind: "none" });
    await app.run(`(() => {
      const P = __pill.the();
      const as = (s) => ({ ...s, directHttpOrigin: null, routes: [{ id: "r_relay", kind: "relay", url: "relay:line", state: "ok" }], activeRouteKind: "relay", activeRouteId: "r_relay", sync: { ...(s.sync ?? {}), viaRelay: true } });
      const other = (s) => ({ ...s, directHttpOrigin: location.origin.replace("127.0.0.1", "localhost"), routes: [], activeRouteKind: null, activeRouteId: null });
      if (${J(!!relay || elsewhere)}) {
        const fns = [...P.statusListeners];
        P.statusListeners.clear();
        for (const fn of fns) { const to = ${J(elsewhere)} ? other : as; P.statusListeners.add((s) => fn(to(s))); fn(to(P.status)); }
      }
      // A machine's file read over the line, held the same way (\`filesAt\`).
      const files = P.files.bind(P);
      P.files = async (args) => {
        while (args?.what === "file" && __lg.filesAt && args.offset >= __lg.filesAt) await new Promise((r) => setTimeout(r, 50));
        return files(args);
      };
      // \`holdAt\`: a read from there on waits while it is set; \`dropAt\`: a read from there on fails as a dropped line does.
      globalThis.__lg = { bytes: 0, tickets: 0, refuse: "", holdAt: 0, dropAt: 0, filesAt: 0, pins: "" };
      const read = P.read.bind(P);
      P.read = async (name, args) => {
        if (name === "files.stream_ticket") __lg.tickets++;
        if (name === "deliverables.pins") {
          while (__lg.pins === "wait") await new Promise((r) => setTimeout(r, 50));
          if (__lg.pins === "fail") throw new Error("the pins read failed");
        }
        if (name !== "attachment.file") return read(name, args);
        if (__lg.refuse) throw new Error(__lg.refuse);
        while (__lg.holdAt && args.offset >= __lg.holdAt) await new Promise((r) => setTimeout(r, 50));
        if (__lg.dropAt && args.offset >= __lg.dropAt) throw new Error("the line dropped");
        const got = await read(name, args);
        __lg.bytes += got?.bytes?.length ?? Math.floor(((got?.bytes_b64?.length ?? 0) * 3) / 4);
        return got;
      };
      return true;
    })()`);
    await sleep(300);
  };
  /** `streamed`: how many reads of a stream address the browser itself made since the page loaded. */
  const counted = () => app.run(`({ ...__lg, streamed: performance.getEntriesByType("resource").filter((e) => e.name.includes("/files/stream/")).length })`);
  const press = (sel) => app.run(`(() => { const b = document.querySelector(${J(sel)}); if (!b) return false; b.click(); return true; })()`);
  /** What is on screen at `sel`: its words, its buttons (size, radius, border, shadow), and anything sideways. */
  const measure = (sel) =>
    app.run(`(() => {
      const box = document.querySelector(${J(sel)});
      if (!box) return null;
      const btns = [...box.querySelectorAll("button")].filter((b) => b.getClientRects().length).map((b) => {
        const r = b.getBoundingClientRect(), s = getComputedStyle(b);
        return { label: b.textContent.trim(), l: Math.round(r.left), r: Math.round(r.right), h: Math.round(r.height), pill: parseFloat(s.borderTopLeftRadius) >= Math.floor(r.height / 2), border: s.borderTopStyle === "none" || /, 0\\)$|transparent/.test(s.borderTopColor) ? 0 : parseFloat(s.borderTopWidth), shadow: s.boxShadow };
      });
      const r = box.getBoundingClientRect();
      return { words: box.innerText.replace(/\\s+/g, " ").trim(), btns, l: Math.round(r.left), r: Math.round(r.right), vw: innerWidth, sideways: document.documentElement.scrollWidth > innerWidth };
    })()`);
  const craft = (tag, m, touch) => {
    check(`${tag}: pill buttons, no outline or shadow`, m?.btns.length && m.btns.every((b) => b.pill && b.border === 0 && b.shadow === "none"), J(m));
    check(`${tag}: 8px or more off each edge, nothing sideways`, m && !m.sideways && m.btns.every((b) => b.l >= 8 && b.r <= m.vw - 8), J(m));
    if (touch) check(`${tag}: a finger's height (44px)`, m?.btns.every((b) => b.h >= 44), J(m));
  };
  const shoot = async (state, device, mode, facts) => {
    if (!Object.values(PICTURES).flat().includes(state)) throw new Error(`${state} is in no step's list`);
    const said = await app.run(`[...document.querySelectorAll("body *")].filter((e) => !e.children.length && e.getClientRects().length && /too (large|big)|draws it all at once|a part at a time/i.test(e.textContent)).map((e) => e.textContent.trim().slice(0, 120))`);
    check(`${state}/${device.name}/${mode}: nothing says too large`, said.length === 0, J(said));
    if (!device.touch) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: device.width - 4, y: device.height - 4 });
    await sleep(500);
    if (asked.length && !asked.includes(state)) return;
    const f = `${state}-${device.name}-${mode}.png`;
    await app.shot(join(out, f));
    manifest.push({ file: f, state, device: device.name, mode, facts });
    console.log(`SHOT ${f}`);
  };
  /** The middle of what is drawn at `sel`, and how wide it is. */
  const middle = (sel) => app.run(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return null; const r = e.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, w: r.width, h: r.height }; })()`);
  /** Every Download on screen in the file's own surface, by where it is. */
  const downloads = () => app.run(`[...document.querySelectorAll(${J(`${DLV} button`)})].filter((b) => b.getClientRects().length && /^Download/.test(b.getAttribute("aria-label") ?? b.textContent.trim())).map((b) => (b.closest(".dlv-bar") ? "bar" : "body"))`);
  const once = async (tag) => {
    const at = await downloads();
    check(`${tag}: Download once`, at.length === 1, J(at));
  };
  /** How many lines the tools at `sel` stand on. */
  const lines = (sel) => app.run(`(() => { const tops = []; for (const e of document.querySelector(${J(sel)})?.children ?? []) { const r = e.getBoundingClientRect(); if (r.height && !tops.some((t) => Math.abs(t - (r.top + r.height / 2)) < 12)) tops.push(r.top + r.height / 2); } return tops.length; })()`);
  /** The page once loaded: the app's interactive view's frame (`__pillFrameDoc`: what it was handed). */
  const PAGE = `${DLV} .dla-html-live iframe.vfr`;
  const TILE = `${DLV} .dla-tile`;
  const TROUBLE = "[data-reader-trouble]";
  const BAR = `${DLV} .dla-stream`;
  const TOAST = ".u-toast-item:not([data-leaving]) .u-toast-stream";
  const inView = (sel) => app.run(`(document.querySelector(${J(sel)})?.scrollIntoView({ block: "center" }), true)`);
  const lg = (words) => app.run(`(Object.assign(__lg, ${J(words)}), true)`);
  const drawn = (f) => `(__pillFrameDoc(document.querySelector(${J(PAGE)})) ?? "").length > ${f.bytes.length}`;
  /** A bar as drawn: its figures, how full, its shape, and its pills. */
  const barAt = (sel) =>
    app.run(`(() => {
      const box = document.querySelector(${J(sel)});
      if (!box) return null;
      const track = box.querySelector(".u-stream-track"), fill = box.querySelector(".u-stream-fill");
      const t = track.getBoundingClientRect(), f = fill.getBoundingClientRect(), s = getComputedStyle(track), n = getComputedStyle(box.querySelector(".u-stream-n")), page = getComputedStyle(document.body);
      const ground = (e) => { for (let at = e; at; at = at.parentElement) { const c = getComputedStyle(at).backgroundColor; if (!/, 0\\)$|transparent/.test(c)) return c; } return page.backgroundColor; };
      return {
        words: box.querySelector(".u-stream-n").textContent.trim(),
        now: Number(track.getAttribute("aria-valuenow")),
        named: track.getAttribute("aria-label"),
        full: Math.round((f.width / t.width) * 100),
        pill: parseFloat(s.borderTopLeftRadius) >= t.height / 2,
        flat: s.boxShadow === "none" && (s.borderTopStyle === "none" || parseFloat(s.borderTopWidth) === 0) && s.outlineStyle === "none",
        tabular: n.fontVariantNumeric.includes("tabular-nums"),
        // As it looks: a see-through track laid over what it stands on.
        track: (() => { const c = document.createElement("canvas").getContext("2d", { willReadFrequently: true }); for (const v of [ground(box), s.backgroundColor]) { c.fillStyle = v; c.fillRect(0, 0, 1, 1); } const [r, g, b] = c.getImageData(0, 0, 1, 1).data; return "rgb(" + [r, g, b].join(", ") + ")"; })(),
        fill: getComputedStyle(fill).backgroundColor,
        ground: ground(box),
        l: Math.round(t.left), r: Math.round(t.right), vw: innerWidth,
        btns: [...box.querySelectorAll("button")].map((b) => b.textContent.trim()),
      };
    })()`);
  /** The bar is what it should be: `N / total`, part full, a capsule that shows on what it stands on, with no outline. */
  const barOk = (tag, b, size) => {
    check(`${tag}: how much of how much`, b && new RegExp(`^[\\d.]+ (KB|MB) / ${barWords(size).replace(".", "\\.")}$`).test(b.words), J(b));
    check(`${tag}: part full, as it says`, b && b.now > 0 && b.now < 100 && Math.abs(b.full - b.now) <= 3, J(b));
    check(`${tag}: a flat capsule, its figures in line`, b?.pill && b.flat && b.tabular, J(b));
    check(`${tag}: its track shows on its ground, its fill on the track`, b && b.track !== b.ground && contrast(b.fill, b.track) >= 3, J(b));
    check(`${tag}: inside the screen`, b && b.l >= 8 && b.r <= b.vw - 8, J(b));
  };

  /**
   * The ask round its pin: Approve's place from the pin's top and left, the pin's height, where the pin, Why and the row
   * Approve is in start, and how far the middle of each line of that row's buttons is from the pin's (one line, or more
   * where they wrap).
   */
  const askLines = () =>
    app.run(`(() => {
      const pin = document.querySelector(".akp-file")?.getBoundingClientRect();
      const said = (words, sel) => [...document.querySelectorAll(sel)].find((e) => e.textContent.trim() === words && e.getClientRects().length);
      const button = said("Approve", "button"), row = button?.closest(".akp-answers, .akb-acts"), why = said("Why", ".main *")?.getBoundingClientRect();
      if (!pin || !row || !why) return null;
      const approve = button.getBoundingClientRect(), lines = new Map();
      for (const b of row.querySelectorAll("button")) {
        if (!b.getClientRects().length) continue;
        const r = b.getBoundingClientRect(), y = Math.round(r.top + r.height / 2), l = lines.get(y);
        lines.set(y, { left: Math.min(l?.left ?? r.left, r.left), right: Math.max(l?.right ?? r.right, r.right) });
      }
      return { approve: Math.round(approve.top - pin.top), across: Math.round(approve.left - pin.left), height: Math.round(pin.height), left: [pin, why, row.getBoundingClientRect()].map((b) => Math.round(b.left)), off: [...lines.values()].map((l) => Math.round((l.left + l.right) / 2 - (pin.left + pin.right) / 2)) };
    })()`);
  /** The pin's own box: no line and no shadow, a tone of its own over the pane, and the file a well inside it. */
  const pinTones = async (tag) => {
    const t = await app.run(`(() => {
      const pin = document.querySelector('.akp-file[data-placement="panel"]'), well = pin?.querySelector(".dlv-body");
      if (!well) return null;
      const bg = (e) => { for (; e; e = e.parentElement) { const c = getComputedStyle(e).backgroundColor; if (!/^(transparent|rgba\\(.*, 0\\))$/.test(c)) return c; } return null; };
      const s = getComputedStyle(pin), bar = getComputedStyle(pin.querySelector(".dlv-bar")), a = pin.getBoundingClientRect(), b = well.getBoundingClientRect();
      return { border: s.borderTopWidth, shadow: s.boxShadow, outline: s.outlineStyle, pane: bg(pin.parentElement), pin: bg(pin), bar: bar.backgroundColor, rule: bar.borderBottomColor, canvas: bg(well.querySelector(".dla") ?? well), inset: [b.left - a.left, a.right - b.right, a.bottom - b.bottom].map(Math.round) };
    })()`);
    check(`${tag}: the pin has no line round it, a flat tone step over the pane`, t && t.border === "0px" && t.shadow === "none" && t.outline === "none" && t.pin !== t.pane && t.bar === t.pin && t.canvas !== t.pin && /, 0\)$/.test(t.rule) && t.inset.every((v) => v === 4), J(t));
    // Each track over the pin's own tone, and its choice made a fill of its own over the track (in Light the panel's control tone is the ground's).
    const tracks = await app.run(`[...document.querySelectorAll('.akp-file[data-placement="panel"] .vsg')].map((v) => ({ track: getComputedStyle(v, "::before").backgroundColor, on: getComputedStyle(v.querySelector('[aria-checked="true"]')).backgroundColor }))`);
    const gaps = await app.run(`(() => { const top = document.querySelector('.akp-file[data-placement="panel"] .dlv-body').getBoundingClientRect().top; return [...document.querySelectorAll('.akp-file[data-placement="panel"] .vsg')].map((v) => Math.round((top - v.getBoundingClientRect().bottom + parseFloat(getComputedStyle(v, "::before").bottom)) * 10) / 10); })()`);
    check(`${tag}: the tracks stand 8px off the file`, gaps.length === 3 && gaps.every((g) => Math.abs(g - 8) <= 1), J(gaps));
    check(`${tag}: the choice made shows on each of the pin's tracks`, tracks.length === 3 && tracks.every((v) => v.on !== v.track && v.track !== t?.pin && !/, 0\)$/.test(v.on)), J(tracks));
  };
  /** How far the fill of `a` stands from `b`'s (elements, as expressions; WCAG), each laid over the pin's own tone: `color-mix` colours read off a canvas. */
  const fills = (a, b) =>
    app.run(`(() => {
      const g = Object.assign(document.createElement("canvas"), { width: 1, height: 1 }).getContext("2d");
      const base = getComputedStyle(document.querySelector('.akp-file[data-placement="panel"], .akp-wait, .akp-fail')).backgroundColor;
      const lum = (e) => { for (const c of [base, getComputedStyle(e).backgroundColor]) { g.fillStyle = c; g.fillRect(0, 0, 1, 1); } return [...g.getImageData(0, 0, 1, 1).data].slice(0, 3).map((v) => (v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4).reduce((t, v, i) => t + v * [0.2126, 0.7152, 0.0722][i], 0); };
      const [hi, lo] = [lum(${a}), lum(${b})].sort((x, y) => y - x);
      return Math.round(((hi + 0.05) / (lo + 0.05)) * 1000) / 1000;
    })()`);
  const PIN = '.akp-file[data-placement="panel"]';
  /** What is really painted at `points` ({ x, y } of the window, in CSS px): a picture taken and read back, each as [r, g, b]. */
  const painted = async (points) => {
    const { data } = await app.send("Page.captureScreenshot", { format: "png" });
    return app.run(`(async () => {
      const bmp = await createImageBitmap(new Blob([Uint8Array.from(atob(${J(data)}), (c) => c.charCodeAt(0))], { type: "image/png" }));
      const g = new OffscreenCanvas(bmp.width, bmp.height).getContext("2d");
      g.drawImage(bmp, 0, 0);
      const by = bmp.width / innerWidth;
      return ${J(points)}.map((p) => [...g.getImageData(Math.floor(p.x * by), Math.floor(p.y * by), 1, 1).data].slice(0, 3));
    })()`);
  };
  const rgb = (c) => c.match(/[\d.]+/g).slice(0, 3).map(Number);
  const apart = (a, b) => Math.max(...a.map((v, i) => Math.abs(v - b[i])));
  /** Each control in the pin's bar and rows with the keyboard on it: how far its fill stands from the bar. */
  const focusSteps = async () => {
    for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Tab", code: "Tab", windowsVirtualKeyCode: 9, nativeVirtualKeyCode: 9 });
    const labels = await app.run(`[...document.querySelectorAll(${J(`${PIN} :is(.dlv-bar, .dlv-row) button:not(:disabled, [role=radio])`)})].filter((b) => b.getClientRects().length).map((b, i) => (b.dataset.fs = i, b.getAttribute("aria-label") ?? b.textContent.trim()))`);
    const steps = [];
    for (const [i, label] of labels.entries()) {
      const b = `document.querySelector('[data-fs="${i}"]')`;
      const seen = await app.run(`(${b}.focus(), ${b}.matches(":focus-visible"))`);
      await sleep(200);
      steps.push({ label, seen, by: await fills(b, `document.querySelector(${J(`${PIN} .dlv-bar`)})`) });
    }
    await app.run("(document.activeElement?.blur(), true)");
    return steps;
  };

  for (const device of DEVICES) {
    await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 0, mobile: device.mobile });
    await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    for (const mode of MODES) {
      const at = `${device.name}/${mode}`;
      const step = async (name, run) => {
        if (asked.length && !PICTURES[name]?.some((p) => asked.includes(p))) return;
        if (device.askAlone && name !== "ask") return;
        try {
          await run();
        } catch (e) {
          check(`${name}, ${at}: ran`, false, String(e?.stack ?? e));
        }
      };
      await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), true)`);

      await step("page", async () => {
        await reload(true);
        await lg({ holdAt: 6 * MiB });
        await go({ kind: "deliverable", id: FILES.large.id });
        check(`page/${at}: its bar comes up by itself`, await wait(`(document.querySelector(${J(`${BAR} .u-stream-track`)})?.getAttribute("aria-valuenow") ?? 0) > 20`), J(await measure(DLV)));
        await sleep(300);
        const bar = await barAt(BAR);
        barOk(`page/${at}`, bar, LARGE.length);
        check(`page/${at}: Cancel beside it`, J(bar?.btns) === J(["Cancel"]), J(bar));
        craft(`page streaming/${at}`, await measure(BAR), device.touch);
        await shoot("html-streaming", device, mode, bar);
        const stood = await middle(BAR);
        await press(`${BAR} [data-cancel]`);
        check(`page/${at}: cancelled, its kind, its size and Load preview`, await wait(`document.querySelector(${J(TILE)})?.innerText.replace(/\\s+/g, " ").includes(${J(`HTML ${mb(LARGE.length)}`)})`), J(await measure(DLV)));
        const tile = await measure(TILE);
        // Download beside Load preview only where the bar above has none.
        const barHas = (await downloads()).includes("bar");
        check(`page/${at}: Load preview${barHas ? "" : ", then Download"}`, J(tile?.btns.map((b) => b.label)) === J(barHas ? ["Load preview"] : ["Load preview", "Download"]), J(tile));
        await once(`page cancelled/${at}`);
        const stands = await middle(TILE);
        check(`page/${at}: the tile stands where the bar stood, as wide`, stood && stands && Math.abs(stood.x - stands.x) <= 1 && Math.abs(stood.y - stands.y) <= 2 && Math.abs(stood.w - stands.w) <= 1, J({ stood, stands }));
        craft(`page cancelled/${at}`, tile, device.touch);
        await shoot("html-cancelled", device, mode, tile);
        await lg({ holdAt: 0, dropAt: 9 * MiB });
        await press(`${TILE} [data-load]`);
        check(`page/${at}: a load that drops says so, with Try again`, await wait(`(() => { const g = document.querySelector(${J(TILE)}); return g?.innerText.includes("The preview didn’t load") && g.querySelector("[data-load]")?.textContent.trim() === "Try again"; })()`), J(await measure(DLV)));
        await lg({ dropAt: 0 });
        await press(`${TILE} [data-load]`);
        check(`page/${at}: drawn whole`, await wait(drawn(FILES.large), 90_000), J(await counted()));
        await sleep(1500);
        await shoot("html-preview", device, mode, await counted());
      });

      // A Download over the line, on the page it is of: its toast's bar, then Cancel.
      await step("download", async () => {
        await lg({ holdAt: 5 * MiB, bytes: 0 });
        const bar = `document.querySelector(${J(`${DLV} .dlv-download-btn`)})`;
        if (await app.run(`!!${bar} && ${bar}.getClientRects().length > 0`)) await app.run(`(${bar}.click(), true)`);
        else {
          await app.run(`([...document.querySelectorAll(${J(`${DLV} .dlv-bar button`)})].find((b) => /^More/.test(b.getAttribute("aria-label") ?? b.title ?? ""))?.click(), true)`);
          await wait(`[...document.querySelectorAll("[role=menuitem]")].some((m) => m.textContent.trim() === "Download")`, 10_000);
          await app.run(`([...document.querySelectorAll("[role=menuitem]")].find((m) => m.textContent.trim() === "Download")?.click(), true)`);
        }
        check(`download/${at}: its bar comes up`, await wait(`(document.querySelector(${J(`${TOAST} .u-stream-track`)})?.getAttribute("aria-valuenow") ?? 0) > 15`), J(await app.run("document.querySelector('.u-toasts')?.innerText ?? null")));
        await sleep(600);
        const got = await barAt(TOAST);
        barOk(`download/${at}`, got, LARGE.length);
        const card = await app.run(`(() => { const c = document.querySelector(${J(TOAST)})?.closest(".u-toast-item"); return c ? { words: c.querySelector(".u-toast-t").textContent, btns: [...c.querySelectorAll(".u-toast-a, .u-stream-b")].map((b) => b.textContent.trim()), foot: !!c.querySelector(".u-toast-foot") } : null; })()`);
        check(`download/${at}: Downloading its name, with Cancel`, J(card) === J({ words: `Downloading ${FILES.large.name}`, btns: ["Cancel"], foot: false }), J(card));
        const under = await app.run(`(() => { const c = document.querySelector(${J(TOAST)})?.closest(".u-toast-item")?.getBoundingClientRect(), row = document.querySelector(${J(`${DLV} .dlv-tool-row`)})?.getBoundingClientRect(); return { toast: c?.top ?? null, row: row?.height ? row.bottom : 0 }; })()`);
        check(`download/${at}: clear of the file's own tools`, under.toast !== null && under.toast >= under.row, J(under));
        await shoot("download-progress", device, mode, { ...got, card });
        await app.run(`(() => { globalThis.__saved = 0; const click = HTMLAnchorElement.prototype.click; HTMLAnchorElement.prototype.click = function () { if (this.download) __saved++; else click.call(this); }; document.querySelector(${J(TOAST)}).querySelector("[data-cancel]").click(); return true; })()`);
        // Its pieces still held on the line: Download is the person's again at once.
        await sleep(400);
        const free = await app.run(`({ busy: document.querySelector(${J(`${DLV} .dlv-download-btn`)})?.getAttribute("aria-disabled") ?? null, up: !!document.querySelector(${J(TOAST)}) })`);
        check(`download/${at}: Cancel ends it at once`, free.busy === null && !free.up, J(free));
        await lg({ holdAt: 0 });
        await sleep(1500);
        const after = await app.run(`({ saved: __saved, toasts: [...document.querySelectorAll(".u-toast-item:not([data-leaving]) .u-toast-t")].map((t) => t.textContent) })`);
        check(`download/${at}: nothing is saved, and nothing said to have failed`, after.saved === 0 && !after.toasts.some((t) => /Downloading|did not|Couldn/.test(t)), J(after));
      });

      await step("document", async () => {
        await reload(true);
        await go({ kind: "deliverable", id: FILES.guide.id });
        check(`document/${at}: opens on its Source`, await wait(`document.querySelector(${J(`${DLV} .dla-long pre`)})?.textContent.startsWith("# Operations handbook")`), J(await measure(DLV)));
        const TOOL = (name) => `[...document.querySelectorAll(${J(`${DLV} .dla-tools .dla-seg button`)})].find((b) => b.textContent.trim() === ${J(name)})`;
        check(`document/${at}: Preview there to press`, await app.run(`${TOOL("Preview")}?.disabled === false`));
        const said = await app.run(`document.querySelector(${J(DLV)}).innerText.match(/[\\d.]+ (KB|MB)/g)`);
        check(`document/${at}: its size said once`, said?.length === 3 && said[1] === mbWords(FILES.guide.bytes.length) && /^\+?256 KB$/.test(said[2]), J(said));
        const edges = await app.run(`(() => { const l = (s) => document.querySelector(${J(DLV)} + " " + s)?.getBoundingClientRect().left, pre = document.querySelector(${J(`${DLV} .dla-long pre`)}); return [l(".dla-seg"), pre.getBoundingClientRect().left + parseFloat(getComputedStyle(pre).paddingLeft), l(".dla-more-t")].map(Math.round); })()`);
        check(`document/${at}: one left edge`, Math.max(...edges) - Math.min(...edges) <= 1, J(edges));
        await once(`document/${at}`);
        await shoot("md-source", device, mode, await measure(`${DLV} .dla-more`));
        await lg({ holdAt: 3 * MiB });
        await app.run(`(${TOOL("Preview")}.click(), true)`);
        check(`document/${at}: its Preview's bar`, await wait(`(document.querySelector(${J(`${BAR} .u-stream-track`)})?.getAttribute("aria-valuenow") ?? 0) > 20`), J(await measure(DLV)));
        await sleep(300);
        barOk(`document/${at}`, await barAt(BAR), FILES.guide.bytes.length);
        await shoot("md-streaming", device, mode, await barAt(BAR));
        await lg({ holdAt: 0 });
        check(`document/${at}: drawn`, await wait(`!!document.querySelector(${J(`${DLV} .dla-md-body h1`)})`, 60_000), J(await measure(DLV)));
        await sleep(600);
        await shoot("md-preview", device, mode, null);
        const quick = await app.run(`(async () => { const t = performance.now(); await new Promise((r) => requestAnimationFrame(() => setTimeout(r, 0))); return Math.round(performance.now() - t); })()`);
        check(`document/${at}: the page answers while the rest is drawn`, quick < 1500, quick);
        // Far down it, Preview and Source are still there to press.
        const BODY = `document.querySelector(${J(`${DLV} .dla-md`)})`;
        const rowTop = `document.querySelector(${J(`${DLV} .dla-md > .dla-tools`)}).getBoundingClientRect().top`;
        const was = await app.run(rowTop);
        await app.run(`(${BODY}.scrollTop = 60000, true)`);
        await sleep(900);
        check(`document/${at}: its tools stay as it is read on`, Math.abs((await app.run(rowTop)) - was) <= 1 && (await app.run(`${BODY}.scrollTop`)) > 20000, J([was, await app.run(rowTop)]));
        await shoot("md-preview-far", device, mode, null);
        // One fenced log of 5 MB: drawn as plain windows, the page never held.
        await reload(true);
        await go({ kind: "deliverable", id: FILES.runlog.id });
        await wait(`!!${TOOL("Preview")}`);
        await app.run(`(() => { globalThis.__held = 0; let last = performance.now(); const tick = () => { const now = performance.now(); __held = Math.max(__held, now - last); last = now; setTimeout(tick, 0); }; tick(); return true; })()`);
        await app.run(`(${TOOL("Preview")}.click(), true)`);
        check(`fenced log/${at}: drawn`, await wait(`document.querySelectorAll(${J(`${DLV} .dla-md-code`)}).length > 60`, 60_000), J(await measure(DLV)));
        const held = Math.round(await app.run("__held"));
        check(`fenced log/${at}: the page is never held 3 s`, held < 3000, held);
        await shoot("md-fenced-log", device, mode, { held });
      });

      await step("table", async () => {
        await reload(true);
        await go({ kind: "deliverable", id: FILES.table.id });
        const FACTS = `${DLV} .dla-data .dla-facts`;
        check(`table/${at}: its first rows, its columns and its size`, await wait(`/^First [\\d,]+ rows3 columns${mb(FILES.table.bytes.length)}$/.test(document.querySelector(${J(FACTS)})?.textContent.trim() ?? "")`), J(await app.run(`document.querySelector(${J(DLV)})?.innerText.slice(0, 300)`)));
        const read = await counted();
        check(`table/${at}: no more of it read than is drawn`, read.bytes < 12 * MiB, J(read));
        await sleep(400);
        const badge = await app.run(`document.querySelector(${J(`${DLV} .dla-badge`)})?.textContent.trim() ?? null`);
        check(`table/${at}: View only, with no word of its size`, badge === null || badge === "View only", J(badge));
        await once(`table/${at}`);
        if (device.name === "phone") check(`table/${at}: the filter and the tools on one line, the facts under them`, (await lines(`${DLV} .dla-tools`)) === 2, J(await lines(`${DLV} .dla-tools`)));
        await shoot("csv-first-rows", device, mode, await app.run(`document.querySelector(${J(FACTS)})?.textContent`));
        await go({ kind: "deliverable", id: FILES.small.id });
        check(`editable table/${at}: its tools`, await wait(`!!document.querySelector(${J(`${DLV} [aria-label="Add row"]`)})`), J(await measure(DLV)));
        await sleep(400);
        craft(`editable table/${at}`, await measure(`${DLV} .dla-data .dla-tools`), device.touch);
        if (device.name === "phone") check(`editable table/${at}: the filter and the facts on one line, the tools under them`, (await lines(`${DLV} .dla-tools`)) === 2, J(await lines(`${DLV} .dla-tools`)));
        await shoot("csv-editable", device, mode, await lines(`${DLV} .dla-tools`));
        await go({ kind: "deliverable", id: FILES.log.id });
        const LONG = `${DLV} .dla-long pre`;
        check(`log/${at}: its first window`, await wait(`document.querySelector(${J(LONG)})?.textContent.startsWith("09:00 step 0 ")`), J(await measure(DLV)));
        const words = await app.run(`document.querySelector(${J(`${DLV} .dla-more-t`)}).textContent`);
        check(`log/${at}: how much is shown, in figures`, words === `256 KB / ${mbWords(FILES.log.bytes.length)}Plain text`, words);
        craft(`log/${at}`, await measure(`${DLV} .dla-more`), device.touch);
        await once(`log/${at}`);
        await shoot("log-window", device, mode, words);
        const LEN = `document.querySelector(${J(LONG)}).textContent.length`;
        for (let i = 0; i < 40 && (await app.run(`!!document.querySelector(${J(`${DLV} [data-more]`)})`)); i++) {
          const n = await app.run(LEN);
          await press(`${DLV} [data-more]`);
          await wait(`${LEN} > ${n}`);
          await sleep(60);
        }
        check(`log/${at}: loaded past 4 MiB to its end`, FILES.log.bytes.length > 4 * MiB && (await app.run(`${LEN} === ${FILES.log.bytes.toString("utf8").length}`)), await app.run(LEN));
        await app.run(`(() => { const b = document.querySelector(${J(`${DLV} .dla-long-scroll`)}); b.scrollTop = b.scrollHeight; return true; })()`);
        await sleep(300);
        check(`log/${at}: its end, its whole size and no more to load`, await app.run(`document.querySelector(${J(`${DLV} .dla-more-t`)}).textContent === ${J(`${mbWords(FILES.log.bytes.length)}Plain text`)} && !document.querySelector(${J(`${DLV} [data-more]`)})`));
        await shoot("log-end", device, mode, await app.run(`document.querySelector(${J(`${DLV} .dla-more-t`)}).textContent`));
        await go({ kind: "deliverable", id: FILES.code.id });
        const PLAIN = `${DLV} .dla-code-a .dla-facts`;
        check(`code/${at}: a 3 MB file plain, its size said in a token`, await wait(`document.querySelector(${J(PLAIN)})?.textContent === ${J(`${mbWords(FILES.code.bytes.length)}Plain text`)}`), J(await measure(DLV)));
        await sleep(400);
        await shoot("code-plain", device, mode, await app.run(`document.querySelector(${J(PLAIN)})?.textContent`));
      });

      await step("pictures", async () => {
        await reload(true);
        await lg({ holdAt: 4 * MiB });
        await go({ kind: "deliverable", id: FILES.picture.id });
        check(`picture/${at}: its bar`, await wait(`(document.querySelector(${J(`${BAR} .u-stream-track`)})?.getAttribute("aria-valuenow") ?? 0) > 20`), J(await measure(DLV)));
        await sleep(300);
        barOk(`picture/${at}`, await barAt(BAR), FILES.picture.bytes.length);
        const tools = `[...document.querySelectorAll(${J(`${DLV} .dla-image > .dla-tools button`)})]`;
        const idle = await app.run(`({ live: ${tools}.filter((b) => !b.disabled).length, all: ${tools}.length, zoom: document.querySelector(${J(`${DLV} .dla-zoom`)}).textContent })`);
        check(`picture/${at}: its tools wait for it`, idle.live === 0 && idle.all === 5 && idle.zoom === "—", J(idle));
        await shoot("picture-streaming", device, mode, await barAt(BAR));
        await lg({ holdAt: 0 });
        check(`picture/${at}: drawn`, await wait(`document.querySelector(${J(`${DLV} .dla-image img`)})?.naturalWidth === 2000`), J(await measure(DLV)));
        await sleep(600);
        const ready = await app.run(`({ live: ${tools}.filter((b) => !b.disabled).length, zoom: document.querySelector(${J(`${DLV} .dla-zoom`)}).textContent })`);
        check(`picture/${at}: its tools are there with it`, ready.live === 5 && /^\d+%$/.test(ready.zoom), J(ready));
        await shoot("picture-drawn", device, mode, ready);
        await go({ kind: "deliverable", id: FILES.drawing.id });
        check(`drawing/${at}: a 6 MB SVG drawn, from its data: address`, await wait(`(() => { const i = document.querySelector(${J(`${DLV} .dla-image img`)}); return i?.naturalWidth === 1200 && i.src.startsWith("data:image/svg+xml;base64,"); })()`, 60_000), J(await measure(DLV)));
        await sleep(400);
        await shoot("svg-large", device, mode, null);
        // A picture whose line drops part way: the workbook's own card, Download, and Try again, which reads on and draws it.
        await reload(true);
        await lg({ dropAt: 5e6 });
        await go({ kind: "deliverable", id: FILES.picture.id });
        const LOST = `${DLV} .dla-image .dlv-fallback`;
        check(`picture, relay/${at}: one that drops says it didn't load`, await wait(`document.querySelector(${J(LOST)})?.innerText.includes("This picture didn’t load")`), J(await measure(DLV)));
        const dropped = await measure(LOST);
        check(`picture, relay/${at}: Try again, then Download`, J(dropped?.btns.map((b) => b.label)) === J(["Try again", "Download"]), J(dropped));
        const faces = await app.run(`[...document.querySelectorAll(${J(`${LOST} button`)})].map((b) => getComputedStyle(b).backgroundColor)`);
        check(`picture, relay/${at}: Try again is the filled one`, faces.length === 2 && faces[0] !== faces[1] && (await app.run(`document.querySelector(${J(`${LOST} button`)}).matches(".is-primary")`)), J(faces));
        craft(`picture, relay/${at}`, dropped, device.touch);
        await shoot("picture-dropped", device, mode, dropped);
        await lg({ dropAt: 0 });
        const had = (await counted()).bytes;
        await press(`${LOST} .is-primary`);
        check(`picture, relay/${at}: Try again draws the picture`, await wait(`document.querySelector(${J(`${DLV} .dla-image img`)})?.naturalWidth === 2000`), J(await measure(DLV)));
        const now = (await counted()).bytes;
        check(`picture, relay/${at}: read on from the blocks it had`, now - had < FILES.picture.bytes.length, J({ had, now }));
      });

      await step("office", async () => {
        await reload(true);
        await lg({ holdAt: 4 * MiB });
        await go({ kind: "deliverable", id: FILES.book.id });
        check(`workbook/${at}: its bar`, await wait(`(document.querySelector(${J(`${BAR} .u-stream-track`)})?.getAttribute("aria-valuenow") ?? 0) > 20`), J(await measure(DLV)));
        await sleep(300);
        barOk(`workbook/${at}`, await barAt(BAR), FILES.book.bytes.length);
        const stage = await middle(`${DLV} .dlv-office`);
        const stood = await middle(BAR);
        check(`workbook/${at}: the bar in the middle of the page`, stage && stood && stage.h > 3 * stood.h && Math.abs(stage.x - stood.x) <= 2 && Math.abs(stage.y - stood.y) <= 2, J({ stage, stood }));
        await shoot("office-streaming", device, mode, await barAt(BAR));
        await press(`${BAR} [data-cancel]`);
        check(`workbook/${at}: cancelled, its kind, its size and Load file`, await wait(`(() => { const t = document.querySelector(${J(TILE)}); return t?.innerText.replace(/\\s+/g, " ").includes(${J(`XLSX ${mbWords(FILES.book.bytes.length)}`)}) && t.querySelector("[data-load]")?.textContent.trim() === "Load file"; })()`), J(await measure(DLV)));
        await once(`workbook cancelled/${at}`);
        const stands = await middle(TILE);
        check(`workbook/${at}: the tile stands where the bar stood, as wide`, stood && stands && Math.abs(stood.x - stands.x) <= 1 && Math.abs(stood.y - stands.y) <= 2 && Math.abs(stood.w - stands.w) <= 1, J({ stood, stands }));
        craft(`workbook cancelled/${at}`, await measure(TILE), device.touch);
        await shoot("office-cancelled", device, mode, await measure(TILE));
        await lg({ holdAt: 0 });
        await press(`${TILE} [data-load]`);
        check(`workbook/${at}: drawn`, await wait(`!!document.querySelector(${J(`${DLV} .dlv-grid`)})`, 60_000), J(await measure(DLV)));
        await sleep(900);
        await shoot("office-drawn", device, mode, null);
        await go({ kind: "deliverable", id: FILES.ledger.id });
        const SAID = `${DLV} .dlv-office > .dlv-fallback`;
        check(`ledger/${at}: Opens in Excel, its kind and its size`, await wait(`(() => { const c = document.querySelector(${J(SAID)}); return c?.querySelector(".dlv-fallback-why")?.textContent === "Opens in Excel" && c.querySelector(".dlv-fallback-meta")?.textContent === ${J(`XLSX${mbWords(FILES.ledger.bytes.length)}`)} && !c.querySelector(".dlv-fallback-next"); })()`, 60_000), J(await measure(DLV)));
        await sleep(400);
        await shoot("office-opens-in", device, mode, await measure(SAID));
      });

      await step("model", async () => {
        await reload(true);
        await lg({ holdAt: 5 * MiB });
        await go({ kind: "deliverable", id: FILES.model.id });
        check(`model/${at}: its bar`, await wait(`(document.querySelector(${J(`${BAR} .u-stream-track`)})?.getAttribute("aria-valuenow") ?? 0) > 20`), J(await measure(DLV)));
        await sleep(300);
        barOk(`model/${at}`, await barAt(BAR), FILES.model.bytes.length);
        const turns = `[...document.querySelectorAll(${J(`${DLV} .dla-3d > .dla-tools button`)})].map((b) => b.disabled)`;
        check(`model/${at}: its tools wait for it`, J(await app.run(turns)) === "[true,true]", J(await app.run(turns)));
        await shoot("model-streaming", device, mode, await barAt(BAR));
        await lg({ holdAt: 0 });
        check(`model/${at}: drawn`, await wait(`!!document.querySelector(${J(`${DLV} canvas.dla-3d-canvas`)}) && !!document.querySelector(${J(`${DLV} .dla-3d .dla-tools-end`)})`, 90_000), J(await measure(DLV)));
        await sleep(2500);
        check(`model/${at}: its tools are there with it`, J(await app.run(turns)) === "[false,false]", J(await app.run(turns)));
        await shoot("model-drawn", device, mode, null);
      });

      await step("reply", async () => {
        await reload(true);
        await lg({ filesAt: 7 * MiB });
        await go({ kind: "thread", id: talk });
        const COMING = ".th .limg-w-bar";
        check(`reply/${at}: its picture's bar, in its place`, await wait(`(document.querySelector(${J(`${COMING} .u-stream-track`)})?.getAttribute("aria-valuenow") ?? 0) > 20`, 45_000), J(await app.run("document.querySelector('.th')?.innerText.slice(0, 300) ?? null")));
        const inside = await app.run(`!!document.querySelector(${J(COMING)})?.closest("[role=img]")`);
        check(`reply/${at}: the bar is no part of the picture a screen reader is told of`, !inside);
        const tile = ".th .limg-err[data-why=large]";
        check(`reply/${at}: a drawing past what is read unasked says its size, with Open`, await wait(`document.querySelector(${J(`${tile} .limg-err-s`)})?.textContent === ${J(mbWords(FILES.drawing.bytes.length))} && document.querySelector(${J(`${tile} button`)})?.textContent.trim() === "Open"`), J(await measure(tile)));
        craft(`reply tile/${at}`, await measure(tile), device.touch);
        const flat = await app.run(`(() => { const s = getComputedStyle(document.querySelector(${J(tile)})), b = getComputedStyle(document.querySelector(${J(`${tile} button`)})); return { edge: s.borderTopWidth, shadow: s.boxShadow, tile: s.backgroundColor, button: b.backgroundColor }; })()`);
        check(`reply tile/${at}: flat, its button a step up`, flat.edge === "0px" && flat.shadow === "none" && flat.tile !== flat.button, J(flat));
        await inView(COMING);
        const coming = await barAt(COMING);
        check(`reply/${at}: its bar's track shows on its frame`, coming && contrast(coming.track, coming.ground) >= 1.2, J({ ...coming, contrast: coming && contrast(coming.track, coming.ground) }));
        await shoot("reply-streaming", device, mode, coming);
        await lg({ filesAt: 0 });
        check(`reply/${at}: drawn`, await wait(`document.querySelector(".th .limg-i")?.naturalWidth === 2700`, 60_000));
        await sleep(400);
        await inView(tile);
        await shoot("reply-tile", device, mode, await measure(tile));
      });

      await step("ask", async () => {
        await reload(true);
        await lg({ holdAt: 6 * MiB });
        await go({ kind: "needs", ask });
        check(`ask/${at}: the page pinned streams in its place`, await wait(`(document.querySelector(${J(`${BAR} .u-stream-track`)})?.getAttribute("aria-valuenow") ?? 0) > 20`), J(await measure(DLV)));
        await inView(BAR);
        craft(`ask/${at}`, await measure(BAR), device.touch);
        await pinTones(`ask/${at}`);
        const lines = [await askLines()];
        check(`ask/${at}: the pin starts where Why and the answers' row do`, lines[0] && Math.max(...lines[0].left) - Math.min(...lines[0].left) <= 1, J(lines[0]));
        check(`ask/${at}: Approve and the answers beside it are in the middle of the pin`, lines[0] && lines[0].off.every((v) => Math.abs(v) <= 1), J(lines[0]));
        await shoot("ask-streaming", device, mode, await barAt(BAR));
        await lg({ holdAt: 0 });
        check(`ask/${at}: drawn`, await wait(drawn(FILES.large), 90_000), J(await counted()));
        await sleep(1500);
        await inView(PAGE);
        lines.push(await askLines());
        check(`ask/${at}: Approve never moves from coming in to drawn`, lines.every((l) => l && l.approve === lines[0].approve && l.across === lines[0].across && l.height === lines[0].height), J(lines));
        await shoot("ask-preview", device, mode, null);

        // Refused by its hub for its size: the pin still says what it is, and Download.
        await reload(true);
        await lg({ refuse: REFUSED });
        await go({ kind: "needs", ask });
        check(`ask refused/${at}: said`, await wait(`!!document.querySelector(${J(TROUBLE)})`));
        await inView(TROUBLE);
        const refused = await measure(TROUBLE);
        check(`ask refused/${at}: its name, its size, Download and no Try again`, refused?.words.includes(FILES.large.name) && refused.words.includes(mb(LARGE.length)) && J(refused.btns.map((b) => b.label)) === J(["Download"]), J(refused));
        craft(`ask refused/${at}`, refused, device.touch);
        const [frame, card] = [await middle(".akp-file"), await middle(TROUBLE)];
        check(`ask refused/${at}: in the middle of the pin`, frame && card && Math.abs(frame.y - card.y) <= 60, J({ frame, card }));

        await reload(true);
        await lg({ refuse: REFUSED });
        await go({ kind: "deliverable", id: FILES.large.id });
        check(`older hub/${at}: said`, await wait(`!!document.querySelector(${J(TROUBLE)})`));
        const own = await measure(TROUBLE);
        check(`older hub/${at}: nothing is wrong with the file`, !own?.words.includes("No preview") && (await app.run(`document.querySelector(${J(`${TROUBLE} use`)})?.getAttribute("href")`)) === "#i-doc", J(own));
        check(`older hub/${at}: its name, its size, Download and no Try again`, own?.words.includes(FILES.large.name) && own.words.includes(mb(LARGE.length)) && own.btns[0]?.label === "Download" && !own.words.includes("Try again"), J(own));
        await shoot("older-hub", device, mode, own);
      });

      await step("pins", async () => {
        // The same page pinned on a notice: Notice Focus draws the ask's own pin.
        await reload(true);
        await lg({ holdAt: 6 * MiB });
        await go({ kind: "needs", notice });
        check(`notice, relay/${at}: the page streams in its pin`, await wait(`(document.querySelector(${J(`.akn-focus ${BAR} .u-stream-track`)})?.getAttribute("aria-valuenow") ?? 0) > 20`), J(await measure(DLV)));
        await inView(BAR);
        await pinTones(`notice, relay/${at}`);
        await shoot("notice-pin", device, mode, await barAt(BAR));
        await lg({ holdAt: 0 });

        // The pin round every other kind of file, each with tools of its own at the well's top.
        for (const [kind, f] of Object.entries(PINS)) {
          await reload(false);
          await go({ kind: "needs", ask: f.ask });
          check(`${kind} pin/${at}: drawn`, await wait(`!!document.querySelector(${J(`${PIN} ${f.drawn}`)})`, 60_000), J(await measure(".akpin")));
          await inView(PIN);
          await sleep(kind === "word" || kind === "workbook" ? 2000 : 800);
          if (f.band) {
            const corners = await app.run(`(() => { const b = ${J(f.band.split(", ").map((x) => `${PIN} ${x}`))}.map((q) => document.querySelector(q)).find(Boolean); if (!b) return null; const a = getComputedStyle(b, "::after"), body = document.querySelector(${J(`${PIN} .dlv-body`)}); return { band: getComputedStyle(b).backgroundColor, bar: getComputedStyle(document.querySelector(${J(`${PIN} .dlv-bar`)})).backgroundColor, h: a.height, r: getComputedStyle(body).borderBottomLeftRadius, drawn: a.content !== "none" }; })()`);
            check(`${kind} pin/${at}: its tools are the pin's own tone, the well's corners under them as round as its foot's`, corners && corners.drawn && corners.h === corners.r && corners.r === "8px", J(corners));
          }
          if (f.band) {
            // The corners as painted, not as styled: a header that sticks over the grid once covered the left one (#65720 m5).
            const at4 = await app.run(`(() => { const b = ${J(f.band.split(", ").map((x) => `${PIN} ${x}`))}.map((q) => document.querySelector(q)).find(Boolean).getBoundingClientRect(); return [1.5, 2].flatMap((d) => [{ x: b.left + d, y: b.bottom + d }, { x: b.right - d, y: b.bottom + d }]); })()`);
            const tone = rgb(await app.run(`getComputedStyle(document.querySelector(${J(`${PIN} .dlv-bar`)})).backgroundColor`));
            // A phone's scrollbar lies over the page, the right corner too: put away while the corners are read, by a sheet of
            // the document's own (`Emulation.setScrollbarsHidden` leaves the bar of a box already drawn).
            const bars = (hidden) => app.run(`new Promise((r) => { document.getElementById("lg-bars")?.remove(); if (${hidden}) document.head.append(Object.assign(document.createElement("style"), { id: "lg-bars", textContent: ".akp-file *{scrollbar-width:none!important}.akp-file ::-webkit-scrollbar{display:none!important}" })); requestAnimationFrame(() => requestAnimationFrame(() => r(true))); })`);
            if (device.mobile) await bars(true);
            const got = await painted(at4);
            if (device.mobile) await bars(false);
            check(`${kind} pin/${at}: both top corners are painted in the pin's tone, left as right`, got.every((c) => apart(c, tone) <= 3), J({ tone, got }));
          }
          await shoot(`pin-${kind}`, device, mode, null);
          if (kind === "picture") {
            await press(`${PIN} .dlv-notes-btn`);
            check(`${kind} pin/${at}: Notes opens in it`, await wait(`!!document.querySelector(${J(`${PIN} .dlv-notes`)})`));
            await sleep(900);
            // From 720px of pin the notes stand beside the file, a rail; under it, under a finger, a sheet over its foot.
            const rail = await app.run(`document.querySelector(${J(PIN)}).getBoundingClientRect().width >= 720`);
            if (rail) {
              const at2 = await app.run(`(() => { const n = document.querySelector(${J(`${PIN} .dlv-notes`)}).getBoundingClientRect(), f = document.querySelector(${J(`${PIN} .dla`)}).getBoundingClientRect(); return { notes: [n.left, n.top, n.bottom].map(Math.round), file: [f.right, f.top, f.bottom].map(Math.round) }; })()`);
              check(`notes over a pin/${at}: they stand beside the file, as tall, never over it`, at2.notes[0] >= at2.file[0] - 1 && Math.abs(at2.notes[2] - at2.file[2]) <= 1, J(at2));
            } else if (device.touch) {
              // A sheet over the file's foot: what shows outside its round corners is the well, never the sheet's own tone.
              const s = await app.run(`(() => { const e = document.querySelector(${J(`${PIN} .dlv-notes`)}), r = e.getBoundingClientRect(), c = getComputedStyle(e), n = document.createElement("i"); n.style.cssText = "position:absolute;background:var(--u-ground)"; document.querySelector(${J(PIN)}).append(n); const ground = getComputedStyle(n).backgroundColor; n.remove(); return { at: [{ x: r.left + 1.5, y: r.top + 1.5 }, { x: r.right - 1.5, y: r.top + 1.5 }], sheet: c.backgroundColor, ground, radius: c.borderTopLeftRadius }; })()`);
              const got = await painted(s.at);
              check(`notes over a pin/${at}: the ground shows outside both of the sheet's round corners`, s.radius === "20px" && got.every((c) => apart(c, rgb(s.ground)) < apart(c, rgb(s.sheet))), J({ ...s, got }));
            }
            await shoot("pin-notes-open", device, mode, null);
          }
          if (kind === "notes") {
            await app.run(`(() => { const t = document.querySelector(${J(`${PIN} .dlv-more, ${PIN} .dlv-bar button`)}); t.focus(); const mac = /Mac/.test(navigator.platform); t.dispatchEvent(new KeyboardEvent("keydown", { key: "f", code: "KeyF", ctrlKey: !mac, metaKey: mac, bubbles: true, cancelable: true })); return true; })()`);
            const field = `document.querySelector(${J(`${PIN} .dlv-find-input`)})`;
            check(`find in a pin/${at}: opens`, await wait(`!!${field}`), J(await measure(PIN)));
            // Where the bar itself holds Find, its well draws the field's shape (`.dlv-find-well`), the field inside it none.
            const by = await fills(`(${field}.closest(".dlv-find-well") ?? ${field})`, `document.querySelector(${J(`${PIN} .dlv-bar`)})`);
            check(`find in a pin/${at}: its field has a shape of its own over the bar`, by >= 1.1, by);
            await shoot("pin-find", device, mode, { field: by });
            const steps = await focusSteps();
            check(`find in a pin/${at}: every control the keys are on shows it, Close find too`, steps.some((x) => x.label === "Close find") && steps.every((x) => x.seen && x.by >= 1.15), J(steps));
          }
        }

        // The pin's place while its file is read, and once that read failed.
        await reload(false);
        await app.run(`(__lg.pins = "wait", true)`);
        await go({ kind: "needs", ask: PINS.picture.ask });
        const place = (sel) => app.run(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return null; const s = getComputedStyle(e); return { border: s.borderTopWidth, shadow: s.boxShadow, bg: s.backgroundColor, pane: getComputedStyle(document.body).backgroundColor, radius: s.borderTopLeftRadius }; })()`);
        const flat = (p) => p && p.border === "0px" && p.shadow === "none" && !/, 0\)$/.test(p.bg) && p.bg !== p.pane && p.radius === "12px";
        check(`loading pin/${at}: its place shows`, await wait(`!!document.querySelector(".akp-wait")`));
        await inView(".akp-wait");
        const waits = await place(".akp-wait");
        check(`loading pin/${at}: the pin's own panel, no line round it`, flat(waits), J(waits));
        await shoot("pin-loading", device, mode, waits);
        await app.run(`(__lg.pins = "fail", true)`);
        check(`failed pin/${at}: said, with Try again`, await wait(`!!document.querySelector(".akp-fail button")`));
        await inView(".akp-fail");
        const fails = await place(".akp-fail");
        const again = await fills(`document.querySelector(".akp-fail button")`, `document.querySelector(".akp-fail")`);
        check(`failed pin/${at}: the same panel, Try again a step on it`, flat(fails) && again >= 1.1, J({ ...fails, again }));
        await shoot("pin-failed", device, mode, { ...fails, again });
        await app.run(`(__lg.pins = "", true)`);
        await press(".akp-fail button");
        check(`failed pin/${at}: Try again brings the file`, await wait(`!!document.querySelector(${J(`${PIN} .dla-viewport`)})`));
      });

      await step("thread", async () => {
        await reload(true);
        await go({ kind: "thread", id: thread });
        const card = `.dlc[data-deliverable=${J(FILES.large.id)}]`;
        check(`card/${at}: its kind and size`, await wait(`(document.querySelector(${J(card)})?.scrollIntoView({ block: "center" }), document.querySelector(${J(`${card} .dla-tile`)})?.innerText.replace(/\\s+/g, " ").includes(${J(`HTML ${mb(LARGE.length)}`)}))`), J(await measure(card)));
        await sleep(600);
        const inCard = await counted();
        check(`card/${at}: the thread's cards read no large file whole`, inCard.bytes < 30 * MiB, J(inCard));
        const tall = `Math.round(document.querySelector(${J(`${card} .dlc-crop`)}).getBoundingClientRect().height)`;
        check(`card/${at}: a strip as tall as its words`, (await app.run(tall)) === 72, await app.run(tall));
        await inView(card);
        await shoot("card", device, mode, await measure(card));
        // Every card that says its size alone, on the one tone step.
        const steps = await app.run(`[...document.querySelectorAll(".dlc .dla-tile")].map((t) => { for (let e = t; e && !e.matches(".dlc"); e = e.parentElement) { const c = getComputedStyle(e).backgroundColor; if (!/, 0\\)$|transparent/.test(c)) return c; } return "none"; })`);
        check(`card/${at}: each such card on one step`, steps.length > 1 && new Set(steps).size === 1 && steps[0] !== "none", J(steps));
        // A document's card is its first part drawn, never its marks.
        const doc = `.dlc[data-deliverable=${J(FILES.guide.id)}]`;
        check(`card/${at}: a large document's first part drawn`, await wait(`(document.querySelector(${J(doc)})?.scrollIntoView({ block: "center" }), !!document.querySelector(${J(`${doc} .dla-md-body h1`)}))`), J(await measure(doc)));
        await sleep(400);
        await shoot("card-document", device, mode, null);
        // A file nothing here draws, as large: one row and no crop, never the strip.
        const row = `.dlc[data-deliverable=${J(FILES.bundle.id)}]`;
        const rowed = await app.run(`(() => { const c = document.querySelector(${J(row)}); c?.scrollIntoView({ block: "center" }); return { compact: c?.dataset.compact ?? null, bare: c?.dataset.bare ?? null, crop: !!c?.querySelector(".dlc-crop"), tall: Math.round(c?.getBoundingClientRect().height ?? 0), name: c?.querySelector(".dlc-name")?.textContent ?? null }; })()`);
        check(`row card/${at}: one row, no crop`, rowed.compact === "true" && rowed.bare === null && !rowed.crop && rowed.tall > 0 && rowed.tall <= 64 && rowed.name === FILES.bundle.name, J(rowed));
        await sleep(400);
        await shoot("card-row", device, mode, null);
        // The hub on another origin, whose video no player here takes: its kind and size, never a fault of its format.
        await reload(false, true);
        await go({ kind: "thread", id: thread });
        const clip = `.dlc[data-deliverable=${J(FILES.clip.id)}]`;
        check(`video card/${at}: its kind and size`, await wait(`(document.querySelector(${J(clip)})?.scrollIntoView({ block: "center" }), document.querySelector(${J(`${clip} .dla-tile`)})?.innerText.replace(/\\s+/g, " ").includes("MP4 12 MB"))`), J(await measure(clip)));
        const words = await app.run(`document.querySelector(${J(clip)}).innerText`);
        check(`video card/${at}: nothing said of its format`, !/played|format|browser/i.test(words), words);
        check(`video card/${at}: as tall as its words`, (await app.run(tall.replace(card, clip))) === 72, await app.run(tall.replace(card, clip)));
        await shoot("card-video", device, mode, await measure(clip));
        await reload(true);
        await go({ kind: "thread", id: thread });
        await wait(`(document.querySelector(${J(card)})?.scrollIntoView({ block: "center" }), !!document.querySelector(${J(`${card} .dla-tile`)}))`);
        if (device.name !== "desktop") return;
        await lg({ holdAt: 6 * MiB });
        await app.run(`(() => { const c = document.querySelector(${J(card)}); (c.querySelector(".dlc-crop") ?? c.querySelector(".dlc-act") ?? c).click(); return true; })()`);
        check(`side panel/${at}: streams beside the thread`, await wait(`(document.querySelector("section.dlv[data-placement=panel] .dla-stream .u-stream-track")?.getAttribute("aria-valuenow") ?? 0) > 20`), J(await measure(DLV)));
        await sleep(500);
        await shoot("side-panel-streaming", device, mode, await barAt(BAR));
      });

      if (device.name !== "phone" || mode !== "dark") continue;
      await step("the rest", async () => {
        await reload(true);
        await go({ kind: "deliverable", id: FILES.book.id });
        check("relay: a 9 MB workbook opens", await wait(`!!document.querySelector(${J(`${DLV} .dlv-grid`)})`), J(await measure(DLV)));
        await go({ kind: "deliverable", id: FILES.huge.id });
        check("relay: a 34 MB page is drawn", await wait(drawn(FILES.huge), 120_000), J(await counted()));
        const SOURCE = `[...document.querySelectorAll(${J(`${DLV} .dla-page-tools button`)})].find((b) => b.textContent.trim() === "Source" || b.getAttribute("aria-label") === "Source")`;
        await app.run(`(${SOURCE}?.click(), true)`);
        check("relay: its Source a window at a time", await wait(`!!document.querySelector(${J(`${DLV} .dla-long pre`)})`), J(await measure(DLV)));
        const lined = await counted();
        check("relay: none of them read a stream address", lined.tickets === 0 && lined.streamed === 0 && lined.bytes > 0, J(lined));
        // An Office file whose line drops part way: Try again reads on, as a picture's does.
        await reload(true);
        await lg({ dropAt: 5e6 });
        await go({ kind: "deliverable", id: FILES.book.id });
        const CARD = `${DLV} .dlv-office > .dlv-fallback`;
        check("relay: a workbook that drops says it didn't load, with Try again", await wait(`document.querySelector(${J(CARD)})?.innerText.includes("didn’t load") && document.querySelector(${J(`${CARD} button`)})?.textContent.trim() === "Try again"`), J(await measure(DLV)));
        await lg({ dropAt: 0 });
        await press(`${CARD} button`);
        check("relay: Try again opens the workbook", await wait(`!!document.querySelector(${J(`${DLV} .dlv-grid`)})`), J(await measure(DLV)));
        // Straight from the hub.
        await reload(false);
        await go({ kind: "deliverable", id: FILES.large.id });
        check("direct: the page is drawn unasked, from its stream address", await wait(drawn(FILES.large), 60_000), J(await counted()));
        const direct = await counted();
        check("direct: nothing of it over the line", direct.tickets > 0 && direct.streamed > 0 && direct.bytes === 0, J(direct));
      });
    }
  }
  const errors = app.said.filter((s) => s.level === "error" && !/Failed to load resource/.test(s.text));
  check("the page threw nothing", errors.length === 0, J(errors.slice(0, 4)));
} finally {
  writeFileSync(join(out, only ? `manifest-${[only, onlyMode].filter(Boolean).join("-")}.json` : "manifest.json"), J({ manifest, checks }, null, 2));
  await app.close();
}
const failed = checks.filter((c) => !c.ok);
console.log(`${manifest.length} pictures, ${checks.length - failed.length}/${checks.length} checks ok`);
process.exit(failed.length ? 1 : 0);
