// Layer 2 pictures and geometry for UI/UX Audit Wave E1 (waves/active #32976; the 4-layer UI gate,
// `engineering/ui-quality-gate`), with a simulated safe area (`--u-safe-t: 28px; --u-safe-b: 20px`), on an iPad on its
// side (1194 by 834, a finger), an iPad upright (834 by 1194, a finger), a phone (390 by 844, a finger) and a desktop
// (1440 by 900), in Ink and Paper:
//
//   - focus:    Expanded Notice Focus (`.akp-file[data-placement=fullpage]`, a phone's surface inside it), Notes open
//               on one sent note with a long quoted place and a long body, no drafts (UX-52, UX-51, UX-44);
//   - overlay:  the Deliverable Overlay (`.dlo`) on the same file, with a draft waiting: Ready to send over Open;
//   - no-foot:  an ask's pin Expanded with no host foot and nothing waiting: no foot at all (no Steer bar, #38561), and
//               the canvas ends clear of the home indicator (#40228 P2-1).
//   - compare:  an ask's pin in Compare on a proposal, no host foot: the decision (`.dlv-decide`) ends the box and clears
//               the home indicator, Notes stand aside (`data-notes=closed`) and Compare fills the body's width with no
//               empty right band, on every device (a phone keeps Compare too: Review from the ask's banner opens it).
//
// Each frame reads, in the page: the bar's top (>= the safe top, and never twice it), the foot's bottom padding (>= the
// safe bottom), the rail's rows, places and words against their boxes (nothing wider than its box: scrollWidth <=
// clientWidth), and the headings. It exits 1 when one fails; `audit.json` holds every number.
//
//   CHROME=… [IMG=1] node test/ux-audit-wave-e1-shots.mjs <folder>

import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createHash } from "node:crypto";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { evalInSession } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src");
const J = JSON.stringify;
const IMG = process.env.IMG === "1";
const SAFE_T = 28;
const SAFE_B = 20;
const out = resolve(process.argv[2] ?? "ux-e1-shots");
mkdirSync(out, { recursive: true });

async function openChrome(flags = []) {
  const chrome = process.env.CHROME;
  if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");
  const profile = await mkdtemp(join(tmpdir(), "pill-chrome-"));
  const proc = spawn(chrome, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--hide-scrollbars", ...flags, ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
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
  // The page's own exception keeps its details; a promise is held by the page till it settles (evalInSession).
  const run = (expression) => evalInSession(send, sessionId, expression);
  const until = async (expression, ms = 20_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expression}\nthe page said: ${said.join("\n") || "(nothing)"}`);
      await new Promise((r) => setTimeout(r, 50));
    }
  };
  let viewport = { width: 1200, height: 900 };
  const emulate = async (d) => {
    viewport = { width: d.width, height: d.height };
    await send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: d.mobile }, sessionId);
    await send("Emulation.setTouchEmulationEnabled", d.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false }, sessionId);
  };
  const shot = async (path) => {
    const g = await send("Page.captureScreenshot", { format: "png" }, sessionId);
    writeFileSync(path, Buffer.from(g.data, "base64"));
    if (IMG) {
      const j = await send("Page.captureScreenshot", { format: "jpeg", quality: 50, clip: { x: 0, y: 0, width: viewport.width, height: viewport.height, scale: 0.5 } }, sessionId);
      const name = path.split("/").pop().replace(/\.png$/, ".jpg");
      console.log(`IMG:${name}:${createHash("sha256").update(Buffer.from(j.data, "base64")).digest("hex").slice(0, 12)}:${j.data}`);
    }
  };
  const go = (url) => send("Page.navigate", { url }, sessionId);
  const close = async () => {
    ws.close();
    proc.kill("SIGKILL");
    await new Promise((r) => setTimeout(r, 200));
    await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }).catch(() => {});
  };
  return { run, until, emulate, shot, go, close, said };
}

const MD = `# Q4 board pack\n\nRevenue grew **12%** on the quarter; margin held at 41%.\n\n## Plan\n\n- Hire two engineers\n- Ship the Office editor\n- Close the EU entity\n\n> Numbers are unaudited.\n`;
const FILES = { "/f/plan.md": ["text/markdown", Buffer.from(MD)] };

// The owner's report: a quoted place far wider than the rail, a body with a long unbroken token in it.
const QUOTE = "UX-01 — Phone Landscape Web/PWA (844x390 coarse) keeps the composer over the keys and the Dock away";
const BODY =
  "The rail pushed this note off its right edge on the iPad: a long quoted place widened the row, and the body went with it. " +
  "It should wrap inside the rail, a long path too: pill/client/app/src/deliverables/notes/NotesOverlay.tsx#L246-L252-and-on-without-a-break.";

const ENTRY = `import { render } from "@solidjs/web";
import ${J(resolve(SRC, "design/unified.css"))};
import ${J(resolve(SRC, "deliverables/deliverables.css"))};
import ${J(resolve(SRC, "deliverables/adapters/adapters.css"))};
import ${J(resolve(SRC, "asks/ask-view.css"))};
import ${J(resolve(SRC, "deliverables/DeliverableOverlay.css"))};
import { bootDeliverables } from ${J(resolve(SRC, "deliverables/boot.ts"))};
import { DeliverableSurface } from ${J(resolve(SRC, "deliverables/DeliverableSurface.tsx"))};
import { PinFrame } from ${J(resolve(SRC, "asks/PinFrame.tsx"))};

const ME = { kind: "member", member: "mem_1" };
const AGENT = { kind: "thread", thread: "thr_a" };

function mount(o: any) {
  const host = document.createElement("div");
  document.body.append(host);
  const d = { id: "del_s", name: "Q4 board pack.md", media_type: "text/markdown", source: { kind: "artifact", attachment: "att_s" }, scope: "owner", revision_count: o.compare ? 2 : 1, head_revision: "rev_1", thread: "thr_a", archived: false, created_at: 0, updated_at: 0, created_by: AGENT, rev: 0, created_rev: 0 };
  const r = { id: "rev_1", deliverable: "del_s", seq: 1, state: "committed", parents: [], actor: AGENT, summary: "", created_at: 0, byte_size: 200 };
  // Compare: a proposal on the head, beside it.
  const p = { id: "rev_2", deliverable: "del_s", seq: 2, state: "proposed", parents: ["rev_1"], actor: AGENT, summary: "Tighten the plan", created_at: 1, byte_size: 210 };
  const notes: any[] = [
    { id: "dnt_1", deliverable: "del_s", revision: "rev_1", selector: { kind: "text", exact: ${J(QUOTE)} }, body: ${J(BODY)}, author: AGENT, batch_state: "sent", sent_at: 1, status: "open", remap_state: "exact", created_at: 1, updated_at: 1,
      replies: [{ id: "rpl_1", author: ME, body: "Seen on the iPad too: https://hub.tail/p/prj_01M97EWDP5QCEZDEZM20FGYDE0/deliverables/del_s?note=dnt_1&rev=rev_1", created_at: 2 }] },
  ];
  if (o.draft) notes.push({ id: "dnt_2", deliverable: "del_s", revision: "rev_1", selector: { kind: "whole" }, body: "Tighten the wording before Friday.", author: ME, batch_state: "draft", status: "open", remap_state: "exact", created_at: 3, updated_at: 3 });
  const surface = () => (
    <DeliverableSurface
      deliverable={d}
      revision={o.compare ? p : r}
      fileUrl="/f/plan.md"
      placement={o.compare ? "compare" : o.placement}
      compare={o.compare ? { revision: r, fileUrl: "/f/plan.md" } : undefined}
      proposedCount={o.compare ? 1 : 0}
      latestSeq={1}
      theme={o.theme}
      me={ME}
      notes={notes}
      sendCommand={async () => ({})}
      onPlacementChange={() => {}}
      onClose={() => {}}
      notesOpen
      authorName={(a: any) => (a.kind === "member" ? "You" : "Agent")}
      onSteer={o.noFoot ? async () => {} : undefined}
      foot={o.noFoot || o.compare ? undefined : <div class="akn-actions"><button type="button" class="btn">Dismiss</button><button type="button" class="btn">Start new thread</button></div>}
    />
  );
  const frame = () => (
    <PinFrame placement={o.compare ? "compare" : "fullpage"} onEscape={() => {}}>
      {surface()}
    </PinFrame>
  );
  render(() => (o.overlay ? <div class="dlo" role="dialog" aria-modal="true" aria-label="Q4 board pack.md">{frame()}</div> : frame()), host);
}

bootDeliverables();
(window as any).__t = { mount };
(window as any).__ready = true;
`;

async function build() {
  const { build } = await import("vite");
  const solid = (await import("@solidjs/vite-plugin")).default;
  const srcDir = mkdtempSync(join(here, ".ux-e1-shots-src-"));
  const outDir = mkdtempSync(join(tmpdir(), "pill-ux-e1-shots-out-"));
  writeFileSync(join(srcDir, "entry.tsx"), ENTRY);
  writeFileSync(join(srcDir, "index.html"), '<!doctype html><html data-mode="ink"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1,viewport-fit=cover"></head><body style="margin:0;background:var(--u-ground)"><script type="module" src="./entry.tsx"></script></body></html>\n');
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
    if (f) return void res.writeHead(200, { "content-type": f[0], "content-length": f[1].length }).end(f[1]);
    const file = join(outDir, path === "/" ? "index.html" : path.replace(/^\/+/, ""));
    if (!file.startsWith(outDir) || !existsSync(file)) return void res.writeHead(404).end();
    res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" }).end(readFileSync(file));
  });
}

const COARSE_FLAGS = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];
const DEVICES = [
  { name: "ipad-land", width: 1194, height: 834, touch: true, mobile: false, coarse: true, placement: "fullpage" },
  { name: "ipad-port", width: 834, height: 1194, touch: true, mobile: false, coarse: true, placement: "fullpage" },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true, coarse: true, placement: "mobile" },
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false, coarse: false, placement: "fullpage" },
];
const MODES = [
  { name: "ink", mode: "ink", theme: "dark" },
  { name: "paper", mode: "paper", theme: "light" },
];
const SCENES = [
  { name: "focus", overlay: false, draft: false },
  { name: "overlay", overlay: true, draft: true },
  // An ask's pin Expanded with nothing to answer or send: no foot at all, the canvas ends clear of the home indicator.
  { name: "no-foot", overlay: false, draft: false, noFoot: true },
  // An ask's pin in Compare on a proposal: no host foot, so Compare's decision ends the box (R2-N2), on a phone too.
  { name: "compare", overlay: false, draft: false, compare: true },
];

/** Every number a frame is judged on, read in the page. */
const MEASURE = `(() => {
  const q = (s) => document.querySelector(s);
  const box = (el) => el && el.getBoundingClientRect();
  const bar = q(".dlv-bar");
  const foot = q(".dlv-host-foot");
  const rail = q(".dlv-notes");
  const scroll = q(".dlv-notes-scroll");
  const railBox = box(rail);
  const over = (el) => ({ cls: el.className, sw: el.scrollWidth, cw: el.clientWidth });
  const wide = [];
  for (const el of document.querySelectorAll(".dlv-notes-scroll, .dlv-notes-scroll > section, .dlv-note-rows, .dlv-note, .dlv-note-head, .dlv-note-body, .dlv-note-by, .dlv-replies, .dlv-reply"))
    if (el.scrollWidth > el.clientWidth + 0.5) wide.push(over(el));
  const outside = [];
  for (const el of document.querySelectorAll(".dlv-notes .dlv-note-head, .dlv-notes .dlv-place, .dlv-notes .dlv-note-body, .dlv-notes .dlv-reply"))
    { const b = box(el); if (railBox && (b.right > railBox.right + 0.5 || b.left < railBox.left - 0.5)) outside.push({ cls: el.className, left: b.left, right: b.right }); }
  const place = q(".dlv-notes .dlv-place");
  return {
    barTop: box(bar)?.top ?? null,
    footPadB: foot ? parseFloat(getComputedStyle(foot).paddingBottom) : null,
    steerFoot: !!q(".dlv-steer-foot, .dlv-steer"),
    trayPadB: (() => { const t = q(".dlv-tray-foot"); return t ? parseFloat(getComputedStyle(t).paddingBottom) : null; })(),
    anyFoot: !!q(".dlv > .dlv-foot"),
    bodyBottom: (() => { const b = q(".dlv > .dlv-body"); return b ? Math.round(b.getBoundingClientRect().bottom) : null; })(),
    vh: innerHeight,
    decide: (() => { const de = q(".dlv-decide"); return de ? { pb: parseFloat(getComputedStyle(de).paddingBottom), last: de.parentElement?.classList.contains("dlv") && !de.nextElementSibling, bottom: box(de).bottom, vh: innerHeight, boxPb: (() => { const d = de.parentElement; return d ? parseFloat(getComputedStyle(d).paddingBottom) : null; })(), buttons: [...de.querySelectorAll("button")].map((x) => x.textContent.trim()) } : null; })(),
    cmp: (() => { const s = q(".dlv"), b = q(".dlv > .dlv-body"), c = q(".dlv-compare"); return s && b && c ? { notes: s.dataset.notes ?? null, rail: !!q(".dlv-notes"), bodyW: Math.round(box(b).width), bodyR: Math.round(box(b).right), cmpW: Math.round(box(c).width), cmpR: Math.round(box(c).right) } : null; })(),
    listPadT: (() => { const sec = q(".dlv-notes-scroll > section:first-child"); return sec ? { ready: sec.classList.contains("dlv-ready"), pt: parseFloat(getComputedStyle(sec).paddingTop) } : null; })(),
    footBottom: box(foot)?.bottom ?? null,
    frame: (() => { const f = q(".akp-file"); const cs = f && getComputedStyle(f); return f && { pt: cs.paddingTop, pl: cs.paddingLeft, pr: cs.paddingRight, top: box(f).top }; })(),
    surface: (() => { const s = q(".dlv"); return s && { placement: s.dataset.placement, top: box(s).top, pt: getComputedStyle(s).paddingTop }; })(),
    rail: railBox && { left: railBox.left, right: railBox.right, width: railBox.width },
    scroll: scroll && over(scroll),
    place: place && { sw: place.scrollWidth, cw: place.clientWidth, ellipsis: getComputedStyle(place).textOverflow },
    wide,
    outside,
    page: { sw: document.documentElement.scrollWidth, vw: innerWidth },
    headings: [...document.querySelectorAll(".dlv-notes .dlv-sec")].map((h) => h.textContent.trim()),
    replyStacked: (() => { const by = q(".dlv-notes .dlv-reply > .dlv-note-by"); const w = by && by.nextElementSibling; return !!(by && w && box(w).top >= box(by).bottom - 0.5); })(),
  };
})()`;

const audit = [];
const fails = [];
const outDir = await build();
const server = serve(outDir);
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const URL_ = `http://127.0.0.1:${server.address().port}/`;

try {
  for (const dev of DEVICES) {
    const b = await openChrome(dev.coarse ? COARSE_FLAGS : []);
    try {
      await b.emulate(dev);
      for (const m of MODES)
        for (const s of SCENES) {
          await b.go(URL_);
          await b.until("window.__ready === true");
          await b.run(`(() => { const h = document.documentElement; h.dataset.mode = ${J(m.mode)}; h.style.setProperty("--u-safe-t", "${SAFE_T}px"); h.style.setProperty("--u-safe-b", "${SAFE_B}px"); window.__t.mount(${J({ placement: dev.placement, theme: m.theme, overlay: s.overlay, draft: s.draft, noFoot: !!s.noFoot, compare: !!s.compare })}); return true; })()`);
          await b.until(`!!document.querySelector(".dlv-bar") && !!document.querySelector(${J(s.compare ? ".dlv-decide" : ".dlv-notes .dlv-note-body")}) && !!document.querySelector(".dla-md, .dla-doc, article")`);
          await b.run("document.fonts && document.fonts.ready.then(() => true)");
          await new Promise((r) => setTimeout(r, 600));
          const v = await b.run(MEASURE);
          const name = `${s.name}-${dev.name}-${m.name}`;
          await b.shot(join(out, `${name}.png`));
          const bad = [];
          if (v.barTop === null || v.barTop < SAFE_T - 0.5) bad.push(`bar top ${v.barTop} < ${SAFE_T}`);
          if (v.barTop !== null && v.barTop > SAFE_T + 0.5) bad.push(`bar top ${v.barTop} > ${SAFE_T}: padded twice`);
          if (s.compare) {
            // Notes stand aside in Compare: the decision is the foot, last in the box, clear of the home indicator.
            if (v.footPadB !== null) bad.push("a host foot drawn where none was given");
            if (!v.decide) bad.push("no decision drawn");
            else {
              if (v.decide.pb < SAFE_B - 0.5) bad.push(`decision padding-bottom ${v.decide.pb} < ${SAFE_B}`);
              // Never padded twice: the decision alone clears the home indicator, the box under it adds nothing (M1).
              if (v.decide.boxPb !== 0) bad.push(`the box under the decision pads ${v.decide.boxPb}px too`);
              if (v.decide.pb > Math.max(12, SAFE_B) + 0.5) bad.push(`decision padding-bottom ${v.decide.pb} > ${Math.max(12, SAFE_B)}: padded twice`);
              if (!v.decide.last) bad.push("the decision is not the box's last row");
              if (v.decide.bottom > v.decide.vh + 0.5) bad.push(`the decision runs past the window: ${v.decide.bottom} > ${v.decide.vh}`);
              if (J(v.decide.buttons) !== J(["Reject", "Accept"])) bad.push(`decision buttons ${J(v.decide.buttons)}`);
            }
            // Notes stand aside: data-notes and the rail share one truth, so the body reserves no empty right band.
            if (!v.cmp) bad.push("no Compare drawn");
            else {
              if (v.cmp.notes !== "closed") bad.push(`data-notes=${v.cmp.notes} in Compare`);
              if (v.cmp.rail) bad.push("a Notes rail drawn in Compare");
              if (v.cmp.bodyW - v.cmp.cmpW > 1) bad.push(`Compare ${v.cmp.cmpW}px leaves an empty band in a ${v.cmp.bodyW}px body`);
              if (v.cmp.bodyR - v.cmp.cmpR > 1) bad.push(`Compare ends ${v.cmp.bodyR - v.cmp.cmpR}px short of the body's right edge`);
            }
            if (v.page.sw > v.page.vw) bad.push(`the page scrolls sideways: ${v.page.sw} > ${v.page.vw}`);
            audit.push({ name, device: dev.name, mode: m.name, scene: s.name, ok: bad.length === 0, bad, ...v });
            for (const x of bad) fails.push(`${name}: ${x}`);
            console.log(`${bad.length ? "FAIL" : "ok  "} ${name} bar=${v.barTop} decide=${J(v.decide)} cmp=${J(v.cmp)}`);
            continue;
          }
          if (s.noFoot) {
            if (v.footPadB !== null) bad.push("a host foot drawn where none was given");
            // No Steer bar (#38561) and nothing waiting: no foot at all, and the canvas ends clear of the home indicator
            // (#40228 P2-1); a tray, were one drawn, clears it itself.
            if (v.steerFoot) bad.push("a Steer bar is drawn");
            if (v.anyFoot) bad.push("a foot drawn with nothing waiting");
            if (v.bodyBottom === null || v.bodyBottom > v.vh - SAFE_B + 0.5) bad.push(`the canvas ends at ${v.bodyBottom}, under the home indicator (${v.vh - SAFE_B})`);
            if (v.trayPadB !== null && v.trayPadB < SAFE_B - 0.5) bad.push(`tray padding-bottom ${v.trayPadB} < ${SAFE_B}`);
          } else if (v.footPadB === null || v.footPadB < SAFE_B - 0.5) bad.push(`foot padding-bottom ${v.footPadB} < ${SAFE_B}`);
          // The sent list alone under the tabs keeps 4px of air; under Ready to send, Ready to send leads (M1).
          if (!v.listPadT || (s.draft ? !v.listPadT.ready : v.listPadT.ready || Math.abs(v.listPadT.pt - 4) > 0.5)) bad.push(`first section ${J(v.listPadT)}`);
          if (v.wide.length) bad.push(`wider than their box: ${J(v.wide)}`);
          if (v.outside.length) bad.push(`outside the rail: ${J(v.outside)}`);
          if (v.page.sw > v.page.vw) bad.push(`the page scrolls sideways: ${v.page.sw} > ${v.page.vw}`);
          if (!v.place || v.place.ellipsis !== "ellipsis") bad.push(`the place is not cut with an ellipsis: ${J(v.place)}`);
          if (!v.replyStacked) bad.push("a reply's author and its words share a line");
          const want = s.draft ? ["Ready to send", "Open"] : [];
          if (J(v.headings) !== J(want)) bad.push(`headings ${J(v.headings)}, want ${J(want)}`);
          audit.push({ name, device: dev.name, mode: m.name, scene: s.name, ok: bad.length === 0, bad, ...v });
          for (const x of bad) fails.push(`${name}: ${x}`);
          console.log(`${bad.length ? "FAIL" : "ok  "} ${name} bar=${v.barTop} footPadB=${v.footPadB} trayPadB=${v.trayPadB} listPadT=${v.listPadT?.pt} rail=${v.rail?.width} scroll=${v.scroll?.sw}/${v.scroll?.cw} place=${v.place?.sw}/${v.place?.cw} headings=${J(v.headings)}`);
        }
      if (b.said.length) console.log(`${dev.name} said: ${b.said.join(" | ").slice(0, 2000)}`);
    } finally {
      await b.close();
    }
  }
} finally {
  server.close();
  rmSync(outDir, { recursive: true, force: true });
  writeFileSync(join(out, "audit.json"), J({ safe: { top: SAFE_T, bottom: SAFE_B }, frames: audit, fails }, null, 1));
}
console.log(fails.length ? `\n${fails.length} failed:\n${fails.join("\n")}` : `\nall ${audit.length} frames hold`);
process.exit(fails.length ? 1 : 0);
