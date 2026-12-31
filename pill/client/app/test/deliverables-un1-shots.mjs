// Layer 2 pictures for `[Deliverables UX UN-1]` (`#19158`; the 4-layer UI gate, `engineering/ui-quality-gate`): the
// Deliverable Surface with the real adapters on real files of every kind, where the spec's subpage inventory asks, on a
// desktop (1440 by 900), a tablet (834 by 1194, a finger) and a phone (390 by 844, a finger), in Dark and in Light:
//
//   - card:            a thread's inline card (a tool-free glimpse: no Mark, no Note chrome), PDF, picture and video;
//   - <kind>-closed:   the Side Panel (desktop), Expanded (tablet) or Full screen (phone) with Notes closed and a place
//                      picked (the dot on the one Notes toggle), for PDF, picture, video, Markdown, XLSX, DOCX, PPTX
//                      and code;
//   - <kind>-open:     the same with Notes open: Ready to send (the edits line, a draft), the target chip and the kind's
//                      hint, the foot's "Your edits (rev 4 → 6) · 1 note" and Send updates to thread;
//   - steer:           Expanded's steer foot with the edits chip and Send updates to thread (" to thread" folded away on
//                      a phone);
//   - phone-sheet:     the phone's Notes sheet at both detents (44px targets);
//   - more-menu:       More, with Upload revised file.
//
// Not a test: a state that does not draw is still shot, and named in manifest.json with what was missing.
//
//   CHROME=… IMG=1 [DEVICES=desktop,tablet,phone] [MODES=dark,light] [PART=a|b|n] node test/deliverables-un1-shots.mjs <folder>
//
// PART=n (`#22245` residuals): code with Notes toggled on a drawn view (n5, its flash watched) and the steer foot (n3).
//
// IMG=1 also prints each picture as a 1x JPEG on a line of its own (`IMG:<name>.jpg:<sha12>:<base64>`), so it can be
// carried off a sandbox that is thrown away, in its job's output.

import { spawn, spawnSync } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { crc32 } from "node:zlib";
import { createHash } from "node:crypto";
import { workbook } from "./deliverables-seed.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { evalInSession } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src");
const J = JSON.stringify;
const IMG = process.env.IMG === "1";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const out = resolve(process.argv[2] ?? "un1-shots");
mkdirSync(out, { recursive: true });

/** A Chrome of the script's own (`CHROME`), driven over its DevTools socket. */
async function openChrome(url, flags = []) {
  const chrome = process.env.CHROME;
  if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");
  const profile = await mkdtemp(join(tmpdir(), "pill-chrome-"));
  const proc = spawn(chrome, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--window-size=1200,900", ...flags, ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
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
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    if (m.method === "Runtime.exceptionThrown") said.push(m.params.exceptionDetails?.exception?.description ?? m.params.exceptionDetails?.text ?? "exception");
    if (m.method === "Runtime.consoleAPICalled" && m.params.type === "error") said.push((m.params.args ?? []).map((a) => a.value ?? a.description ?? "").join(" "));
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
  await send("Emulation.setDeviceMetricsOverride", { width: 1200, height: 900, deviceScaleFactor: 1, mobile: false }, sessionId);
  await send("Page.navigate", { url }, sessionId);
  // The page's own exception keeps its details; a promise is held by the page till it settles (evalInSession).
  const run = (expression) => evalInSession(send, sessionId, expression);
  const until = async (expression, ms = 15_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expression}\nthe page said: ${said.join("\n") || "(nothing)"}`);
      await new Promise((r) => setTimeout(r, 50));
    }
  };
  /** A real mouse: `press` at the first point, `move` through the rest, `release` at the last. */
  const drag = async (points) => {
    const [first, ...rest] = points;
    await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: first.x, y: first.y }, sessionId);
    await send("Input.dispatchMouseEvent", { type: "mousePressed", x: first.x, y: first.y, button: "left", buttons: 1, clickCount: 1 }, sessionId);
    for (const p of rest) await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: p.x, y: p.y, button: "left", buttons: 1 }, sessionId);
    const last = rest.at(-1) ?? first;
    await send("Input.dispatchMouseEvent", { type: "mouseReleased", x: last.x, y: last.y, button: "left", buttons: 0, clickCount: 1 }, sessionId);
  };
  const close = async () => {
    ws.close();
    proc.kill("SIGKILL");
    await new Promise((r) => setTimeout(r, 200));
    await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }).catch(() => {});
  };
  let viewport = { width: 1200, height: 900 };
  const shot = async (path) => {
    const g = await send("Page.captureScreenshot", { format: "png" }, sessionId);
    writeFileSync(path, Buffer.from(g.data, "base64"));
    if (IMG) {
      // Carried off a sandbox that is thrown away, in the job's output: a 1x JPEG per picture on a line of its own.
      const j = await send("Page.captureScreenshot", { format: "jpeg", quality: Number(process.env.IMGQ ?? 45), clip: { x: 0, y: 0, width: viewport.width, height: viewport.height, scale: Number(process.env.IMGSCALE ?? 0.5) } }, sessionId);
      const name = path.split("/").pop().replace(/\.png$/, ".jpg");
      console.log(`IMG:${name}:${createHash("sha256").update(Buffer.from(j.data, "base64")).digest("hex").slice(0, 12)}:${j.data}`);
    }
  };
  const emulate = async (d) => {
    viewport = { width: d.width, height: d.height };
    await send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: d.mobile }, sessionId);
    await send("Emulation.setTouchEmulationEnabled", d.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false }, sessionId);
    await send("Emulation.setEmitTouchEventsForMouse", { enabled: !!d.touch, configuration: d.mobile ? "mobile" : "desktop" }, sessionId);
  };
  return { run, until, drag, close, said, shot, emulate };
}

// ------------------------------------------------------------------------------------------------- the files
function storedZip(files) {
  const locals = [];
  const centrals = [];
  let at = 0;
  for (const [name, text] of Object.entries(files)) {
    const data = Buffer.from(text, "utf8");
    const n = Buffer.from(name, "utf8");
    const crc = crc32(data) >>> 0;
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt32LE(crc, 14);
    local.writeUInt32LE(data.length, 18);
    local.writeUInt32LE(data.length, 22);
    local.writeUInt16LE(n.length, 26);
    const central = Buffer.alloc(46);
    central.writeUInt32LE(0x02014b50, 0);
    central.writeUInt16LE(20, 4);
    central.writeUInt16LE(20, 6);
    central.writeUInt32LE(crc, 16);
    central.writeUInt32LE(data.length, 20);
    central.writeUInt32LE(data.length, 24);
    central.writeUInt16LE(n.length, 28);
    central.writeUInt32LE(at, 42);
    locals.push(local, n, data);
    centrals.push(central, n);
    at += 30 + n.length + data.length;
  }
  const cd = Buffer.concat(centrals);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(Object.keys(files).length, 8);
  end.writeUInt16LE(Object.keys(files).length, 10);
  end.writeUInt32LE(cd.length, 12);
  end.writeUInt32LE(at, 16);
  return Buffer.concat([...locals, cd, end]);
}
const XML = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>';
const REL = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG = "http://schemas.openxmlformats.org/package/2006/relationships";
function docx() {
  const paras = Array.from({ length: 30 }, (_, i) => `<w:p><w:r><w:t>Paragraph ${i + 1} of the Q4 board pack: revenue, margin and the plan for next year.</w:t></w:r></w:p>`).join("");
  return storedZip({
    "[Content_Types].xml": `${XML}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>`,
    "_rels/.rels": `${XML}<Relationships xmlns="${PKG}"><Relationship Id="rId1" Type="${REL}/officeDocument" Target="word/document.xml"/></Relationships>`,
    "word/document.xml": `${XML}<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>${paras}<w:sectPr/></w:body></w:document>`,
  });
}

function pptx() {
  const P = "http://schemas.openxmlformats.org/presentationml/2006/main";
  const A = "http://schemas.openxmlformats.org/drawingml/2006/main";
  const tree = (body) => `<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>${body}</p:spTree></p:cSld>`;
  const title = `<p:sp><p:nvSpPr><p:cNvPr id="2" name="Title"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="457200" y="457200"/><a:ext cx="8229600" cy="1143000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr/><a:p><a:r><a:t>Q4 board pack</a:t></a:r></a:p></p:txBody></p:sp>`;
  return storedZip({
    "[Content_Types].xml": `${XML}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/><Override PartName="/ppt/slides/slide1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/><Override PartName="/ppt/slideLayouts/slideLayout1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml"/><Override PartName="/ppt/slideMasters/slideMaster1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml"/><Override PartName="/ppt/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/></Types>`,
    "_rels/.rels": `${XML}<Relationships xmlns="${PKG}"><Relationship Id="rId1" Type="${REL}/officeDocument" Target="ppt/presentation.xml"/></Relationships>`,
    "ppt/presentation.xml": `${XML}<p:presentation xmlns:a="${A}" xmlns:r="${REL}" xmlns:p="${P}"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldIdLst><p:sldId id="256" r:id="rId2"/></p:sldIdLst><p:sldSz cx="9144000" cy="6858000"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>`,
    "ppt/_rels/presentation.xml.rels": `${XML}<Relationships xmlns="${PKG}"><Relationship Id="rId1" Type="${REL}/slideMaster" Target="slideMasters/slideMaster1.xml"/><Relationship Id="rId2" Type="${REL}/slide" Target="slides/slide1.xml"/><Relationship Id="rId3" Type="${REL}/theme" Target="theme/theme1.xml"/></Relationships>`,
    "ppt/slides/slide1.xml": `${XML}<p:sld xmlns:a="${A}" xmlns:r="${REL}" xmlns:p="${P}">${tree(title)}</p:sld>`,
    "ppt/slides/_rels/slide1.xml.rels": `${XML}<Relationships xmlns="${PKG}"><Relationship Id="rId1" Type="${REL}/slideLayout" Target="../slideLayouts/slideLayout1.xml"/></Relationships>`,
    "ppt/slideLayouts/slideLayout1.xml": `${XML}<p:sldLayout xmlns:a="${A}" xmlns:r="${REL}" xmlns:p="${P}">${tree("")}</p:sldLayout>`,
    "ppt/slideLayouts/_rels/slideLayout1.xml.rels": `${XML}<Relationships xmlns="${PKG}"><Relationship Id="rId1" Type="${REL}/slideMaster" Target="../slideMasters/slideMaster1.xml"/></Relationships>`,
    "ppt/slideMasters/slideMaster1.xml": `${XML}<p:sldMaster xmlns:a="${A}" xmlns:r="${REL}" xmlns:p="${P}">${tree("")}<p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst></p:sldMaster>`,
    "ppt/slideMasters/_rels/slideMaster1.xml.rels": `${XML}<Relationships xmlns="${PKG}"><Relationship Id="rId1" Type="${REL}/slideLayout" Target="../slideLayouts/slideLayout1.xml"/><Relationship Id="rId2" Type="${REL}/theme" Target="../theme/theme1.xml"/></Relationships>`,
    "ppt/theme/theme1.xml": `${XML}<a:theme xmlns:a="${A}" name="Office"><a:themeElements><a:clrScheme name="Office"><a:dk1><a:srgbClr val="000000"/></a:dk1><a:lt1><a:srgbClr val="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="1F497D"/></a:dk2><a:lt2><a:srgbClr val="EEECE1"/></a:lt2><a:accent1><a:srgbClr val="4F81BD"/></a:accent1><a:accent2><a:srgbClr val="C0504D"/></a:accent2><a:accent3><a:srgbClr val="9BBB59"/></a:accent3><a:accent4><a:srgbClr val="8064A2"/></a:accent4><a:accent5><a:srgbClr val="4BACC6"/></a:accent5><a:accent6><a:srgbClr val="F79646"/></a:accent6><a:hlink><a:srgbClr val="0000FF"/></a:hlink><a:folHlink><a:srgbClr val="800080"/></a:folHlink></a:clrScheme><a:fontScheme name="Office"><a:majorFont><a:latin typeface="Calibri"/><a:ea typeface=""/><a:cs typeface=""/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/><a:ea typeface=""/><a:cs typeface=""/></a:minorFont></a:fontScheme><a:fmtScheme name="Office"><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w="9525"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="25400"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="38100"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>`,
  });
}

/** A PDF of two pages with words on them (Helvetica), small enough to write by hand; pdf.js mends its missing table. */
function pdf() {
  const page = (n, lines) => {
    const text = lines.map((l, i) => `BT /F1 14 Tf 56 ${720 - i * 24} Td (${l}) Tj ET`).join("\n");
    return { n, text };
  };
  const pages = [page(1, ["Q4 board pack", "Revenue grew 12% on the quarter.", "Margin held at 41%.", "The plan for next year is attached."]), page(2, ["Appendix", "Regional detail follows."])];
  const objs = [];
  objs.push("<</Type/Catalog/Pages 2 0 R>>");
  objs.push(`<</Type/Pages/Kids[${pages.map((_, i) => `${4 + i * 2} 0 R`).join(" ")}]/Count ${pages.length}>>`);
  objs.push("<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>");
  for (const [i, p] of pages.entries()) {
    objs.push(`<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>/Contents ${5 + i * 2} 0 R>>`);
    objs.push(`<</Length ${p.text.length}>>stream\n${p.text}\nendstream`);
  }
  let body = "%PDF-1.4\n";
  const at = [];
  objs.forEach((o, i) => {
    at.push(body.length);
    body += `${i + 1} 0 obj${o}endobj\n`;
  });
  const xref = body.length;
  body += `xref\n0 ${objs.length + 1}\n0000000000 65535 f \n${at.map((a) => `${String(a).padStart(10, "0")} 00000 n \n`).join("")}trailer<</Size ${objs.length + 1}/Root 1 0 R>>\nstartxref\n${xref}\n%%EOF\n`;
  return Buffer.from(body, "latin1");
}
function film() {
  const dir = mkdtempSync(join(tmpdir(), "pill-un1-film-"));
  const file = join(dir, "film.webm");
  try {
    const r = spawnSync("ffmpeg", ["-y", "-loglevel", "error", "-f", "lavfi", "-i", "color=c=0x285aa0:s=1280x720:r=30:d=6", "-vf", "drawbox=x=iw/10:y=ih*0.45:w=iw/3:h=ih/8:color=white:t=fill,format=yuv420p", "-c:v", "libvpx", "-b:v", "400k", "-deadline", "realtime", "-cpu-used", "8", file], { timeout: 60_000 });
    return r.status === 0 ? readFileSync(file) : null;
  } catch {
    return null;
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}
const MD = `# Q4 board pack\n\nRevenue grew **12%** on the quarter; margin held at 41%.\n\n## Plan\n\n- Hire two engineers\n- Ship the Office editor\n- Close the EU entity\n\n> Numbers are unaudited.\n`;
const CODE = `// The quarter's totals, from the ledger.\nexport function total(rows: { amount: number }[]): number {\n  return rows.reduce((n, r) => n + r.amount, 0);\n}\n\nexport function margin(revenue: number, cost: number): number {\n  return revenue === 0 ? 0 : (revenue - cost) / revenue;\n}\n`;
const FILES = {
  "/f/board.pdf": ["application/pdf", pdf()],
  "/f/plan.md": ["text/markdown", Buffer.from(MD)],
  "/f/totals.ts": ["text/plain", Buffer.from(CODE)],
  "/f/budget.xlsx": ["application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", workbook([["Region", "Q3", "Q4"], ["North", 120, 132], ["South", 98, 110], ["East", 75, 81], ["West", 60, 66]])],
  "/f/memo.docx": ["application/vnd.openxmlformats-officedocument.wordprocessingml.document", docx()],
  "/f/deck.pptx": ["application/vnd.openxmlformats-officedocument.presentationml.presentation", pptx()],
};
const filmBytes = film();
if (filmBytes) FILES["/f/clip.webm"] = ["video/webm", filmBytes];

// --------------------------------------------------------------------------------------------- the page
const ENTRY = `import { render } from "@solidjs/web";
import { createSignal } from "solid-js";
import ${J(resolve(SRC, "design/unified.css"))};
import ${J(resolve(SRC, "deliverables/deliverables.css"))};
import ${J(resolve(SRC, "deliverables/adapters/adapters.css"))};
import ${J(resolve(SRC, "thread/thread-lineage.css"))};
import { bootDeliverables } from ${J(resolve(SRC, "deliverables/boot.ts"))};
import { DeliverableSurface } from ${J(resolve(SRC, "deliverables/DeliverableSurface.tsx"))};

const ME = { kind: "member", member: "mem_1" };
const AGENT = { kind: "thread", thread: "thr_a" };
const EDITS = { fromRevision: "rev_4", fromSeq: 4, toRevision: "rev_6", toSeq: 6, editRevisionIds: ["rev_5", "rev_6"], headline: "Your edits (rev 4 → 6)" };

function mount(o: any) {
  const el = document.createElement("div");
  el.className = "t-shot";
  const frame = o.frame;
  el.style.cssText = "position:fixed;inset:0;display:flex;justify-content:flex-end;background:var(--u-ground);color:var(--u-text)";
  el.innerHTML = frame.thread ? '<div class="t-thread" style="flex:1;min-width:0;padding:24px;color:var(--u-text-2);font:var(--u-t-ui)">Thread · Q4 board pack</div>' : "";
  const host = document.createElement("div");
  host.style.cssText = "display:grid;min-width:0;" + (frame.width ? "width:" + frame.width + "px;flex:none;" : "flex:1;") + (frame.height ? "height:" + frame.height + "px;align-self:" + (frame.align ?? "center") + ";" : "height:100%;") + (frame.thread ? "border-left:1px solid var(--u-line);" : "");
  el.append(host);
  document.body.append(el);
  const d = { id: "del_s", name: o.name, media_type: o.type, source: { kind: "artifact", attachment: "att_s" }, scope: "owner", revision_count: 6, head_revision: "rev_6", thread: "thr_a", archived: false, created_at: 0, updated_at: 0, created_by: AGENT, rev: 0, created_rev: 0 };
  const r = { id: "rev_6", deliverable: "del_s", seq: 6, state: "committed", parents: ["rev_5"], actor: ME, summary: "Edited in Pill", created_at: 0, byte_size: o.size ?? 1000 };
  const sel = o.notesFor ?? { kind: "whole" };
  const notes = o.notes ? [
    { id: "dnt_1", deliverable: "del_s", revision: "rev_6", selector: sel, body: "Check this against the ledger.", author: AGENT, batch_state: "sent", sent_at: 1, status: "open", remap_state: "exact", created_at: 1, updated_at: 1 },
    { id: "dnt_2", deliverable: "del_s", revision: "rev_6", selector: { kind: "whole" }, body: "Tighten the wording before Friday.", author: ME, batch_state: "draft", status: "open", remap_state: "exact", created_at: 2, updated_at: 2 },
  ] : [];
  const send = async () => ({});
  const dispose = render(
    () => (
      <DeliverableSurface
        deliverable={d}
        revision={r}
        fileUrl={o.url}
        placement={o.placement}
        theme={o.theme}
        me={ME}
        notes={notes}
        sendCommand={send}
        edits={o.edits ? EDITS : null}
        onEditsReturned={() => {}}
        onUploadRevision={async () => {}}
        onSteer={o.steer ? async () => {} : undefined}
        onPlacementChange={() => {}}
        onClose={() => {}}
        notesOpen={o.notesOpen}
        authorName={(a: any) => (a.kind === "member" ? "You" : "Agent")}
      />
    ),
    host,
  );
  return { el, dispose: () => (dispose(), el.remove()) };
}

bootDeliverables();
(window as any).__t = { mount };
(window as any).__ready = true;
`;

async function build() {
  const { build } = await import("vite");
  const solid = (await import("@solidjs/vite-plugin")).default;
  const srcDir = mkdtempSync(join(here, ".dlun1-shots-src-"));
  const outDir = mkdtempSync(join(tmpdir(), "pill-dlun1-shots-out-"));
  writeFileSync(join(srcDir, "entry.tsx"), ENTRY);
  writeFileSync(join(srcDir, "index.html"), '<!doctype html><html data-mode="ink"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"></head><body style="margin:0;background:var(--u-ground)"><script type="module" src="./entry.tsx"></script></body></html>\n');
  try {
    await build({
      configFile: false,
      root: srcDir,
      logLevel: "warn",
      plugins: [solid()],
      define: { __PILL_APP_VERSION__: JSON.stringify("") },
      resolve: { alias: SYNC_ALIAS },
      worker: { format: "es" },
      build: { outDir, emptyOutDir: true, target: "es2022", sourcemap: false, minify: false },
    });
  } finally {
    rmSync(srcDir, { recursive: true, force: true });
  }
  return outDir;
}

const TYPES = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".css": "text/css", ".wasm": "application/wasm", ".woff2": "font/woff2", ".svg": "image/svg+xml" };
function serve(outDir) {
  return createServer((req, res) => {
    const path = decodeURIComponent((req.url ?? "/").split("?")[0]);
    const f = FILES[path];
    if (f) {
      const [type, bytes] = f;
      const range = /bytes=(\d+)-(\d*)/.exec(req.headers.range ?? "");
      if (range) {
        const a = Number(range[1]);
        const b = range[2] ? Math.min(Number(range[2]), bytes.length - 1) : bytes.length - 1;
        res.writeHead(206, { "content-type": type, "content-range": `bytes ${a}-${b}/${bytes.length}`, "accept-ranges": "bytes", "content-length": b - a + 1 });
        return void res.end(bytes.subarray(a, b + 1));
      }
      res.writeHead(200, { "content-type": type, "accept-ranges": "bytes", "content-length": bytes.length });
      return void res.end(bytes);
    }
    const file = join(outDir, path === "/" ? "index.html" : path.replace(/^\/+/, ""));
    if (!file.startsWith(outDir) || !existsSync(file)) return void res.writeHead(404).end();
    res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" }).end(readFileSync(file));
  });
}

/** A finger's Chrome: \`pointer: coarse\` and no hover, as a tablet or a phone reports them (the 44px rules apply). */
const COARSE_FLAGS = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];

const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false, placement: "panel", frame: { width: 640, thread: true } },
  { name: "tablet", width: 834, height: 1194, touch: true, mobile: false, placement: "fullpage", frame: {} },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true, placement: "mobile", frame: {} },
];
const MODES = [
  { name: "dark", mode: "ink", theme: "dark" },
  { name: "light", mode: "paper", theme: "light" },
];
const KINDS = [
  { kind: "pdf", name: "Q4 board pack.pdf", type: "application/pdf", url: "/f/board.pdf", ready: ".dla-pdf-canvas", notesFor: { kind: "page", page_index: 0, rect: { x: 0.08, y: 0.07, w: 0.5, h: 0.08 } } },
  { kind: "image", name: "Storefront.png", type: "image/png", url: "__png", ready: ".dla-img", notesFor: { kind: "geometry", x: 0.42, y: 0.38, w: 0, h: 0 } },
  { kind: "video", name: "Launch clip.webm", type: "video/webm", url: "/f/clip.webm", ready: "video", notesFor: { kind: "time", start_us: 1_200_000 } },
  { kind: "markdown", name: "Plan.md", type: "text/markdown", url: "/f/plan.md", ready: ".dla-md, .dla-doc, article" },
  { kind: "xlsx", name: "Q4 budget.xlsx", type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", url: "/f/budget.xlsx", ready: ".dlv-grid td, table", notesFor: { kind: "cells", sheet_name: "Sheet1", range: "B2" } },
  { kind: "docx", name: "Board memo.docx", type: "application/vnd.openxmlformats-officedocument.wordprocessingml.document", url: "/f/memo.docx", ready: ".dlv-office-docwrap, .dlv-office-edit" },
  { kind: "pptx", name: "Board deck.pptx", type: "application/vnd.openxmlformats-officedocument.presentationml.presentation", url: "/f/deck.pptx", ready: ".dlv-od-film, .dlv-od-main img" },
  { kind: "code", name: "totals.ts", type: "text/plain", url: "/f/totals.ts", ready: ".dla-code, pre, code" },
];

// A run may take a part (each job's output carries its pictures): DEVICES=desktop,phone MODES=dark PART=a|b.
const pickList = (v) => (v ? new Set(v.split(",").map((x) => x.trim()).filter(Boolean)) : null);
const ONLY_DEVICES = pickList(process.env.DEVICES);
const ONLY_MODES = pickList(process.env.MODES);
const PART = process.env.PART ?? "";
const PART_A = new Set(["pdf", "image", "video", "markdown"]);
const inPart = (kind) => PART !== "n" && (!PART || (PART === "a" ? PART_A.has(kind) : !PART_A.has(kind)));

const manifest = [];
const outDir = await build();
const server = serve(outDir);
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const URL_ = `http://127.0.0.1:${server.address().port}/`;
let page = null;
let pageCoarse = null;
/** The Chrome for a device: a mouse's for the desktop, a finger's (coarse, no hover) for a tablet or a phone. */
const ready = async (coarse) => {
  if (page && pageCoarse === coarse) return;
  await page?.close();
  page = await openChrome(URL_, coarse ? COARSE_FLAGS : []);
  pageCoarse = coarse;
  await page.until("window.__ready === true", 30_000);
  await makePicture();
};
const makePicture = () =>
  page.run(`(async () => {
    const c = document.createElement("canvas"); c.width = 1600; c.height = 1000;
    const x = c.getContext("2d");
    const g = x.createLinearGradient(0, 0, 1600, 1000); g.addColorStop(0, "#2f5d8a"); g.addColorStop(1, "#c98a3b");
    x.fillStyle = g; x.fillRect(0, 0, 1600, 1000);
    x.fillStyle = "#f4efe6"; x.fillRect(240, 300, 1120, 560);
    x.fillStyle = "#1d2b36"; x.fillRect(320, 380, 300, 480); x.fillRect(700, 380, 580, 260);
    x.fillStyle = "#ffffff"; x.font = "bold 72px sans-serif"; x.fillText("STOREFRONT", 560, 240);
    const b = await new Promise((r) => c.toBlob(r, "image/png"));
    window.__png = URL.createObjectURL(b);
    return true;
  })()`);
try {
  const shoot = async (file, o, wantSel, prep) => {
    let missing = null;
    try {
      const url = o.url === "__png" ? "__png" : o.url;
      await page.run(`(window.__m?.dispose(), window.__m = __t.mount({ ...${J(o)}, url: ${url === "__png" ? "window.__png" : J(url)} }), true)`);
      if (wantSel) await page.until(`!!document.querySelector(${J(wantSel)})`, 15_000).catch(() => (missing = `not drawn: ${wantSel}`));
      await sleep(700);
      if (prep) await prep();
      await sleep(300);
    } catch (e) {
      missing = `failed: ${String(e?.message ?? e).slice(0, 240)}`;
    }
    const facts = await page
      .run(`(() => { const s = document.querySelector("section.dlv"); if (!s) return null; const r = s.getBoundingClientRect(); const coarse = matchMedia("(pointer: coarse)").matches; const btn = [...s.querySelectorAll("button")].map((b) => b.textContent.trim()).filter((t) => /^(Mark|Note here|Note on page|In|Out|Clear)$/.test(t)); return { coarse, placement: s.dataset.placement, notes: s.dataset.notes, w: Math.round(r.width), h: Math.round(r.height), retired: btn, dot: !!s.querySelector(".dlv-notes-dot"), tray: s.querySelector(".dlv-tray-summary")?.textContent.trim() ?? null, send: s.querySelector(".dlv-tray-foot .is-primary")?.textContent.trim() ?? null, chip: s.querySelector(".dlv-target")?.textContent.trim() ?? null, hint: s.querySelector(".dlv-compose-hint")?.textContent.trim() ?? null, queued: (() => { const sc = s.querySelector(".dlv-notes-scroll"); const n = sc && [...sc.querySelectorAll(".dlv-note")].find((x) => x.querySelector(".dlv-row-actions")); if (!n) return null; const v = sc.getBoundingClientRect(); const seen = (el) => !!el && el.getBoundingClientRect().bottom <= v.bottom + 0.5 && el.getBoundingClientRect().top >= v.top - 0.5; return { body: seen(n.querySelector(".dlv-note-body")), actions: seen(n.querySelector(".dlv-row-actions")), scrollH: Math.round(v.height) }; })(), small: [...s.querySelectorAll("button")].filter((b) => b.getClientRects().length && getComputedStyle(b).display !== "none").map((b) => b.getBoundingClientRect()).filter((r) => r.width > 0 && (r.height < 44 || r.width < 44)).length }; })()`)
      .catch(() => null);
    if (facts?.retired?.length) missing = `${missing ? missing + "; " : ""}retired buttons drawn: ${facts.retired.join(", ")}`;
    facts && (facts.said = page.said.splice(0).slice(-6).map((x) => String(x).slice(0, 240)));
    await page.shot(join(out, file));
    manifest.push({ file, missing, facts });
    console.log(`${missing ? "SHOT (missing)" : "SHOT"} ${file}${missing ? `: ${missing}` : ""} ${J(facts)}`);
  };
  /**
   * A place picked while Notes is closed (the dot on the one Notes toggle), the way a member picks one: a cell clicked,
   * or a few words selected. A picture or a film anchors nothing while reading (by design): no dot there.
   */
  const pick = (k) => async () => {
    if (k.kind === "image" || k.kind === "video") return;
    await page.run(`(() => {
      const c = document.querySelector('section.dlv .dlv-canvas[data-side="main"]');
      if (!c) return false;
      const cell = c.querySelector(".dlv-grid td:not(:empty), table td:not(:empty)");
      if (cell) {
        for (const t of ["pointerdown", "mousedown", "pointerup", "mouseup", "click"]) cell.dispatchEvent(new MouseEvent(t, { bubbles: true, button: 0 }));
        return true;
      }
      const walker = document.createTreeWalker(c, NodeFilter.SHOW_TEXT, { acceptNode: (n) => (n.textContent.trim().length > 8 ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_SKIP) });
      const node = walker.nextNode();
      if (!node) return false;
      const r = document.createRange();
      r.setStart(node, 0);
      r.setEnd(node, Math.min(node.textContent.length, 12));
      const sel = getSelection();
      sel.removeAllRanges();
      sel.addRange(r);
      const el = node.parentElement;
      for (const t of ["pointerup", "mouseup"]) el.dispatchEvent(new MouseEvent(t, { bubbles: true, button: 0 }));
      document.dispatchEvent(new Event("selectionchange"));
      return true;
    })()`);
  };

  /** A film played a moment and paused: Video.js shows its bar (play, the scrub bar), as a person sees it. */
  const playPause = async () => {
    await page
      .run(`(async () => { const v = document.querySelector("section.dlv video"); if (!v) return false; v.muted = true; await v.play().catch(() => {}); await new Promise((r) => setTimeout(r, 500)); v.pause(); return true; })()`)
      .catch(() => false);
    await page.until(`!!document.querySelector("section.dlv video-skin")?.shadowRoot?.querySelector("media-time-slider")`, 5000).catch(() => null);
  };
  for (const device of DEVICES.filter((d) => !ONLY_DEVICES || ONLY_DEVICES.has(d.name))) {
    await ready(device.touch);
    await page.emulate(device);
    for (const mode of MODES.filter((m) => !ONLY_MODES || ONLY_MODES.has(m.name))) {
      await page.run(`(document.documentElement.dataset.mode = ${J(mode.mode)}, true)`);
      const base = { theme: mode.theme, placement: device.placement, frame: device.frame };
      // A thread's card: a glimpse of the file alone (no Notes chrome), for the canvases that had Mark buttons.
      for (const k of KINDS.filter((k) => ["pdf", "image", "video"].includes(k.kind) && inPart(k.kind))) {
        if (k.kind === "video" && !FILES["/f/clip.webm"]) continue;
        const cardFrame = { width: Math.min(560, device.width - 32), height: 152, thread: false, align: "flex-start" };
        await shoot(`card-${k.kind}-${device.name}-${mode.name}.png`, { ...k, ...base, placement: "inline", frame: cardFrame, notes: false }, ".dlv-body");
      }
      for (const k of KINDS.filter((k) => inPart(k.kind))) {
        if (k.kind === "video" && !FILES["/f/clip.webm"]) {
          manifest.push({ file: `${k.kind}-*-${device.name}-${mode.name}.png`, missing: "no ffmpeg: no film to show", facts: null });
          continue;
        }
        const film = k.kind === "video" ? playPause : null;
        await shoot(`${k.kind}-closed-${device.name}-${mode.name}.png`, { ...k, ...base, notes: true, edits: true, notesOpen: false }, k.ready, film ?? pick(k));
        await shoot(`${k.kind}-open-${device.name}-${mode.name}.png`, { ...k, ...base, notes: true, edits: true, notesOpen: true }, k.ready, film ?? undefined);
      }
      if (PART === "a") continue;
      if (PART === "n") {
        // `#22245` n5: Notes toggled on a drawn code file. The same view wraps in place: watched for the plain-text
        // fallback (a flash) and for a jump of the scroll, and shot with the lines picked still marked.
        const code = KINDS.find((k) => k.kind === "code");
        await shoot(`n5-code-toggled-${device.name}-${mode.name}.png`, { ...code, ...base, notes: true, edits: true, notesOpen: false }, ".dla-code-host", async () => {
          await page.until(`!document.querySelector("section.dlv .dla-code-host > pre.out")`, 8000).catch(() => {});
          const flash = await page.run(`(async () => {
            const host = document.querySelector("section.dlv .dla-code-host");
            if (!host) return { host: false };
            let plain = 0;
            const watch = new MutationObserver(() => { if (host.querySelector(":scope > pre.out")) plain++; });
            watch.observe(host, { childList: true, subtree: false });
            const before = host.firstElementChild;
            const btn = document.querySelector("section.dlv .dlv-notes-btn");
            btn?.click();
            await new Promise((r) => setTimeout(r, 900));
            watch.disconnect();
            return { host: true, toggled: !!btn, plainFlashes: plain, sameView: host.firstElementChild === before };
          })()`);
          console.log(`N5 ${device.name}-${mode.name} ${J(flash)}`);
          manifest.push({ file: `n5-code-toggled-${device.name}-${mode.name}.facts`, missing: flash?.plainFlashes ? "plain-text flash on Notes toggle" : null, facts: flash });
        });
        // `#22245` n3: the tray at the foot while a save is held back (Expanded; Full screen on a phone). No Steer field
        // any more (#38561): what waits is the tray's.
        const md = KINDS.find((k) => k.kind === "markdown");
        await shoot(`n3-tray-${device.name}-${mode.name}.png`, { ...md, ...base, placement: device.name === "phone" ? "mobile" : "fullpage", frame: {}, notes: true, edits: true, steer: true, notesOpen: false }, ".dlv-tray-foot");
        continue;
      }
      // Expanded's foot with something waiting: the tray (on a phone, Full screen's).
      const md = KINDS.find((k) => k.kind === "markdown");
      await shoot(`tray-${device.name}-${mode.name}.png`, { ...md, ...base, placement: device.name === "phone" ? "mobile" : "fullpage", frame: {}, notes: true, edits: true, steer: true, notesOpen: false }, ".dlv-tray-foot");
      // More, with Upload revised file.
      await shoot(`more-menu-${device.name}-${mode.name}.png`, { ...md, ...base, notes: false, edits: false, notesOpen: false }, '[aria-label="More"]', async () => {
        await page.run(`(document.querySelector('section.dlv [aria-label="More"]').click(), true)`);
        await page.until(`[...document.querySelectorAll('[role="menuitem"]')].some((i) => i.textContent.trim() === "Upload revised file")`, 5000).catch(() => {});
      });
      await page.run(`document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }))`).catch(() => {});
      if (device.name === "phone") {
        const xlsx = KINDS.find((k) => k.kind === "xlsx");
        await shoot(`phone-sheet-half-${mode.name}.png`, { ...xlsx, ...base, notes: true, edits: true, notesOpen: true }, ".dlv-notes");
        await shoot(`phone-sheet-full-${mode.name}.png`, { ...xlsx, ...base, notes: true, edits: true, notesOpen: true }, ".dlv-notes", async () => {
          await page.run(`(document.querySelector(".dlv-sheet-handle")?.click(), true)`);
        });
      }
    }
  }
} finally {
  writeFileSync(join(out, "manifest.json"), J(manifest, null, 1));
  await page?.close();
  server.close();
  rmSync(outDir, { recursive: true, force: true });
}
const missed = manifest.filter((m) => m.missing);
console.log(`${manifest.length} pictures in ${out}; ${missed.length} with something missing`);
process.exit(0);
