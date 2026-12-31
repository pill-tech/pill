// Live-app pictures of the Findings built-in View (Direction A, owner-locked) and its offer card, for the owner's visual
// sign-off (`itm_01MACDPRQCW3VKR3GPX8XJNS24`). Everything drawn by the real app on a real hub (the realistic workspace,
// `openApp({ realistic: true })`): Cobalt's rail and sidebar, the published Findings View on its own screen (the real
// ViewScreen bar and its sandboxed `/sandbox/frame.html` frame), a real security-triage discussion the demo's node
// answers, ending in the suggested Findings view's offer card, and Pill's own New discussion opened by the View's
// Discuss (`pill.discuss`), its brief prefilled and not sent.
//
//   CHROME=… node test/findings-live-shots.mjs <folder>
//
// 12 2x PNGs (manifest.json says each one's facts). Each is taken only once the View said `pill.ready()` and its stage
// is ready. What is held, per picture, and said as CHECK when it misses (the run exits 1 when any does): no sideways
// overflow in the app or the View's frame, no status dot, no orange outside the logo, no raw id, no retired word; in the
// desktop register no title cut short; Discuss opens `#/p/<project>/new` with a brief naming FND-014; the offer's three
// actions share one row and one height at every width, none past the card's edge, each 44px or more under a finger, and
// on a phone the card takes no more than 124px of the thread.

import { mkdirSync, writeFileSync } from "node:fs";
import { resolve, join } from "node:path";
import { openApp, evalInSession } from "./browser.mjs";
import { cmd, hubRead, rows } from "./deliverables-seed.mjs";
import { FINDINGS_ASKS } from "../demo/seed.mjs";
import { findingsHtml, MANIFEST, OFFER_NOTE } from "./findings-view.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const out = resolve(process.argv[2] ?? "findings-live");
mkdirSync(out, { recursive: true });

const DESKTOP = { name: "desktop", width: 1440, height: 900, touch: false, mobile: false };
const TABLET = { name: "tablet", width: 834, height: 1194, touch: true, mobile: false };
const PHONE = { name: "phone", width: 390, height: 844, touch: true, mobile: true };
/** Each picture: its file, device, mode and what it shows. Grouped by device and mode: one reload per group. */
const SHOTS = [
  { file: "findings-desktop-dark.png", device: DESKTOP, mode: "dark", surface: "findings" },
  { file: "findings-discuss-desktop-dark.png", device: DESKTOP, mode: "dark", surface: "discuss" },
  { file: "offer-desktop-dark.png", device: DESKTOP, mode: "dark", surface: "offer" },
  { file: "findings-desktop-light.png", device: DESKTOP, mode: "light", surface: "findings" },
  { file: "offer-desktop-light.png", device: DESKTOP, mode: "light", surface: "offer" },
  { file: "findings-tablet-dark.png", device: TABLET, mode: "dark", surface: "findings" },
  { file: "findings-tablet-light.png", device: TABLET, mode: "light", surface: "findings" },
  { file: "findings-phone-list-dark.png", device: PHONE, mode: "dark", surface: "findings" },
  { file: "findings-phone-detail-dark.png", device: PHONE, mode: "dark", surface: "detail" },
  { file: "offer-phone-dark.png", device: PHONE, mode: "dark", surface: "offer" },
  { file: "findings-phone-list-light.png", device: PHONE, mode: "light", surface: "findings" },
  { file: "findings-phone-detail-light.png", device: PHONE, mode: "light", surface: "detail" },
  { file: "offer-phone-light.png", device: PHONE, mode: "light", surface: "offer" },
];

const manifest = [];
const app = await openApp({ width: 1440, height: 900, realistic: true });
await app.listen();
try {
  const hub = app.hub;
  const project = rows(hub, "project").find((p) => p.name === "Cobalt")?.id ?? rows(hub, "project")[0]?.id;
  const place = rows(hub, "place").find((p) => p.name === "This Mac")?.id ?? null;
  const viewRow = (slug) => rows(hub, "sidebar_page").find((v) => v.project === project && v.slug === slug) ?? null;
  const go = (screen, p = project) => app.run(`(__pill.go({ project: ${J(p)}, screen: ${J(screen)} }), true)`);
  const has = (words, ms) => app.until(`document.body.innerText.includes(${J(words)})`, ms).then(() => true, () => false);

  // The discussion: a thread on This Mac, its two turns answered by the demo's node.
  const title = "Gateway release triage";
  let thread = rows(hub, "thread").find((t) => t.project === project && t.title === title)?.id ?? null;
  if (!thread) {
    cmd(hub, "thread.create", { project, title, harness: "claude-code", ...(place ? { place } : {}) });
    thread = rows(hub, "thread").find((t) => t.project === project && t.title === title)?.id ?? null;
  }
  if (!thread) throw new Error("no triage thread");
  // The outcome the finding ships under, from the realistic seed.
  const outcomeRow = rows(hub, "outcome").find((o) => o.project === project && /Signed artifacts live/.test(String(o.title ?? o.name ?? "")));
  // The stock package as the hub ships it: its bundle byte for byte (it finds its discussion and outcome by title), its
  // manifest's layout and contract slot (no source bound: it shows its sample).
  const html = findingsHtml();
  console.log(`links in the workspace ${J({ thread: !!thread, outcome: !!outcomeRow })}`);
  if (!viewRow("findings")) cmd(hub, "sidebar_page.upsert", { project, slug: "findings", title: MANIFEST.title, icon: MANIFEST.icon, layout: MANIFEST.layout, html, contracts: MANIFEST.contracts });
  console.log(`findings view ${J(!!viewRow("findings"))}`);

  await go({ kind: "thread", id: thread });
  await sleep(800);
  if (!(await has("Reconciled.", 1_000))) {
    cmd(hub, "thread.send", { thread, text: FINDINGS_ASKS[0] });
    if (!(await has("Reconciled.", 60_000))) console.log("CHECK the first turn was not answered in 60 s");
    await sleep(2_500);
    cmd(hub, "thread.send", { thread, text: FINDINGS_ASKS[1] });
    if (!(await has("Two today.", 60_000))) console.log("CHECK the second turn was not answered in 60 s");
    await sleep(2_500);
  }
  // The suggestion, from the thread's own seat: a draft whose note is the offer's signal.
  if (!viewRow("findings-suggested"))
    cmd(hub, "sidebar_page.upsert", { slug: "findings-suggested", title: MANIFEST.title, icon: MANIFEST.icon, layout: MANIFEST.layout, html, status: "draft", note: OFFER_NOTE }, thread);
  // Only the registry confers stock identity (Review 1 P2-2): the offer card shows only for a View the hub made from
  // its registry (origin built_in). A thread's own draft never becomes one (the record refuses it), and F4-A's offers
  // are host-only cards (`view_offer.current`) that the app does not draw yet: so until a slice draws them, the offer
  // pictures are not taken (said as SKIP, never as a pass), and the thread's draft here shows as the plain suggestion.
  const OFFER_STAGED = viewRow("findings-suggested")?.origin?.state === "built_in";
  console.log(`draft ${J({ status: viewRow("findings-suggested")?.status, by: viewRow("findings-suggested")?.created_by_thread === thread, origin: viewRow("findings-suggested")?.origin ?? null })}`);

  const reload = async () => {
    await app.send("Page.reload", { ignoreCache: false });
    await sleep(500);
    await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
    await sleep(400);
  };

  /** Runs `expression` in the View's frame (its own out-of-process target), or null when there is none. */
  const inFrame = async (expression) => {
    try {
      const { targetInfos } = await app.cdp("Target.getTargets", {});
      const t = targetInfos.find((x) => x.type === "iframe" && /\/sandbox\/frame\.html/.test(x.url));
      if (!t) return null;
      const { sessionId } = await app.cdp("Target.attachToTarget", { targetId: t.targetId, flatten: true });
      try {
        return (await evalInSession(app.cdp, sessionId, expression)) ?? null;
      } catch (e) {
        // The page's own exception reads as nothing there, as it always has here; any other failure is said below.
        if (e?.exceptionDetails) return null;
        throw e;
      } finally {
        await app.cdp("Target.detachFromTarget", { sessionId }).catch(() => {});
      }
    } catch (e) {
      return { error: String(e?.message ?? e).slice(0, 200) };
    }
  };
  const FRAME_FACTS = `(() => { const d = document.documentElement; const vis = (e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0; };
    const cut = [...document.querySelectorAll(".fx-rt")].filter(vis).filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => e.textContent);
    return { frame: d.getAttribute("data-frame"), overflowX: Math.max(0, d.scrollWidth - d.clientWidth),
      dots: [...document.querySelectorAll("*")].filter(vis).filter((e) => { const r = e.getBoundingClientRect(); const cs = getComputedStyle(e); return r.width <= 10 && r.height <= 10 && Math.abs(r.width - r.height) < 1 && parseFloat(cs.borderRadius) >= r.width / 2 - 0.5 && cs.backgroundColor !== "rgba(0, 0, 0, 0)"; }).length,
      h1: document.querySelectorAll("h1").length, rows: document.querySelectorAll(".fx-row").length, cut,
      selected: document.querySelector('.fx-row[aria-selected="true"]')?.getAttribute("data-id") ?? null,
      detail: document.getElementById("fx-split")?.getAttribute("data-show") ?? null,
      tabs: (() => { const bar = document.querySelector(".fx-tool .u-filterbar-tabs"); const all = [...document.querySelectorAll(".fx-tool .u-filterbar-tab")].filter(vis); if (!bar || !all.length) return null; const b = bar.getBoundingClientRect(); const last = all[all.length - 1].getBoundingClientRect(); return { n: all.length, barRight: Math.round(b.right * 10) / 10, lastRight: Math.round(last.right * 10) / 10, scrolled: bar.scrollWidth > bar.clientWidth + 1, labels: all.map((t) => t.textContent.replace(/\\s+/g, " ").trim()) }; })(),
      back: [...document.querySelectorAll(".fx-pbar .u-btn")].filter(vis).map((b) => b.textContent.trim())[0] ?? null,
      footRows: new Set([...document.querySelectorAll(".fx-pfoot .u-btn")].filter(vis).map((b) => Math.round(b.getBoundingClientRect().top))).size,
      confOver: (() => { const pane = document.querySelector(".u-insp"); const rows = document.querySelector(".fx-conf-r"); if (!pane || !rows || !vis(rows)) return 0; const pr = pane.getBoundingClientRect().right - parseFloat(getComputedStyle(pane).paddingRight || "0"); return Math.max(0, Math.round([...rows.querySelectorAll("dd, dt")].reduce((m, e) => Math.max(m, e.getBoundingClientRect().right), 0) - pr)); })(),
      sample: document.getElementById("fx-src-w")?.textContent.startsWith("Sample") ?? false,
      linked: [...document.querySelectorAll(".u-insp-link")].map((b) => b.textContent.replace(/\\s+/g, " ").trim()),
      boxes: [...document.querySelectorAll(".u-insp > *")].filter(vis).filter((e) => { const cs = getComputedStyle(e); return cs.borderTopStyle !== "none" && cs.borderLeftStyle !== "none" && cs.borderRightStyle !== "none" && parseFloat(cs.borderLeftWidth) > 0 && parseFloat(cs.borderRightWidth) > 0; }).map((e) => e.className),
      orphanDot: [...document.querySelectorAll(".fx-conf-r dd")].filter(vis).some((e) => /^\\s*·/.test(e.innerText) || /\\n\\s*·/.test(e.innerText)),
      words: document.body.innerText.slice(0, 4000) }; })()`;
  /**
   * On a phone or a tablet the View's frame is drawn as a touch device draws it: its scrollbar over the page, taking no
   * width. Headless Chrome gives an out-of-process frame a desktop's bar whatever is emulated, so it is put away here.
   */
  const overlayBars = async () => {
    await inFrame(`(document.documentElement.style.setProperty("scrollbar-width", "none"), true)`);
    await sleep(300);
  };
  const snapFrame = async (name) => {
    const h = await inFrame("document.documentElement.outerHTML");
    if (typeof h !== "string") return;
    mkdirSync(join(out, "frames"), { recursive: true });
    writeFileSync(join(out, "frames", name), `<!doctype html>${h.replace(/<script\b[\s\S]*?<\/script>/gi, "").replace(/<meta http-equiv="Content-Security-Policy"[^>]*>/gi, "")}`);
  };

  const facts = () =>
    app
      .run(`(() => {
        const vis = (e) => { const r = e.getBoundingClientRect(); const cs = getComputedStyle(e); return r.width > 0 && r.height > 0 && cs.visibility !== "hidden" && cs.display !== "none"; };
        const finger = matchMedia("(pointer: coarse)").matches;
        const controls = [...document.querySelectorAll("button, a[href], [role=menuitem], input, select, textarea")].filter(vis).filter((e) => !e.closest("[inert], [aria-hidden=true]"));
        let target = Infinity, small = null;
        for (const c of controls) {
          const r = c.getBoundingClientRect();
          if (r.right <= 0 || r.left >= innerWidth || r.bottom <= 0 || r.top >= innerHeight || r.width <= 2 || r.height <= 2) continue;
          const t = Math.min(r.width, r.height);
          if (finger && t < target && c.closest(".vwo")) { target = t; small = (c.getAttribute("aria-label") || c.textContent || "").trim().slice(0, 40); }
        }
        const words = document.body.innerText;
        const orange = [...document.querySelectorAll("body *")].filter(vis).some((e) => { const m = /rgb\\((\\d+), (\\d+), (\\d+)\\)/.exec(getComputedStyle(e).color); return m && +m[1] > 200 && +m[2] > 90 && +m[2] < 170 && +m[3] < 80 && !e.closest(".lkp, .wmk, svg"); });
        const box = (s) => { const e = document.querySelector(s); if (!e) return null; const r = e.getBoundingClientRect(); return { w: Math.round(r.width * 10) / 10, h: Math.round(r.height * 10) / 10 }; };
        const brief = document.querySelector(".brc");
        return {
          hash: location.hash,
          bar: document.querySelector(".vw-screen .u-bar") ? Math.round(document.querySelector(".vw-screen .u-bar").getBoundingClientRect().height) : null,
          offerTarget: finger && Number.isFinite(target) ? Math.round(target) : null, small: finger ? small : null,
          orange,
          rawId: (words.match(/\\b(spg|del|thr|prj|ask|nod|out|itm)_[0-9A-HJKMNP-TV-Z]{20,}\\b/) ?? [null])[0],
          retired: (words.match(/Sidebar page|\\bNode\\b/) ?? [null])[0],
          overflowX: Math.max(0, document.documentElement.scrollWidth - innerWidth),
          stage: document.querySelector(".vw-stage")?.getAttribute("data-state") ?? null,
          offer: document.querySelector(".vwo") ? { card: box(".vwo"), actions: box(".vwo-a"), preview: box(".vwo-pri"), later: box(".vwo-sec"), dismiss: box(".vwo-q"), rows: new Set([...document.querySelectorAll(".vwo-b")].map((b) => Math.round(b.getBoundingClientRect().top))).size, past: Math.max(0, Math.round(Math.max(...[...document.querySelectorAll(".vwo *")].map((e) => e.getBoundingClientRect().right)) - document.querySelector(".vwo").getBoundingClientRect().right)) } : null,
          brief: brief ? brief.textContent.replace(/\\s+/g, " ").trim().slice(0, 200) : null,
          briefOpen: brief ? brief.querySelector(".brt")?.getAttribute("aria-expanded") === "true" && !!brief.querySelector(".brf") && brief.querySelector(".brp")?.getBoundingClientRect().height > 0 : null,
          previewText: document.querySelector(".vwo-pri") ? document.querySelector(".vwo-pri").innerText.replace(/\\s+/g, " ").trim() : null,
        };
      })()`)
      .catch((e) => ({ error: String(e?.message ?? e).slice(0, 200) }));

  const openFindings = async () => {
    await go({ kind: "none" });
    await sleep(250);
    await go({ kind: "view", slug: "findings" });
    const ok = await app.until(`!!document.querySelector('.vw-stage[data-state="ready"] iframe')`, 30_000).then(() => true, () => false);
    await sleep(1_400);
    if (ok) return null;
    // Why: what the View threw, as the host recorded it.
    const id = viewRow("findings")?.id;
    let diag = null;
    try {
      diag = id ? hubRead(hub, "sidebar_page.diagnostics", { page: id }) : null;
    } catch (e) {
      diag = String(e?.message ?? e);
    }
    return `the Findings View never said it was ready: ${J(diag).slice(0, 600)}`;
  };
  const SURFACES = {
    findings: openFindings,
    async detail() {
      const missing = await openFindings();
      if (missing) return missing;
      await inFrame(`(document.querySelector('.fx-row[data-id="FND-014"]').click(), true)`);
      await sleep(900);
      const shown = await inFrame(`document.getElementById("fx-split").getAttribute("data-show")`);
      return shown === "detail" ? null : `tapping FND-014 showed ${shown}`;
    },
    async discuss() {
      const missing = await openFindings();
      if (missing) return missing;
      // A real press (pill.discuss opens only from a tap or a key press): the button's place in the frame, the frame's in
      // the page, and the pointer pressed and let go there, as a person would.
      const inner = await inFrame(`(() => { const b = [...document.querySelectorAll(".u-insp-acts .u-btn")].find((x) => x.textContent.trim() === "Discuss"); const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      const outer = await app.run(`(() => { const f = document.querySelector('.vw-stage iframe'); const r = f.getBoundingClientRect(); return { x: r.left, y: r.top }; })()`);
      if (!inner || inner.error || !outer) return `no Discuss to press: ${J(inner)}`;
      const at = { x: Math.round(outer.x + inner.x), y: Math.round(outer.y + inner.y) };
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at });
      await app.send("Input.dispatchMouseEvent", { type: "mousePressed", ...at, button: "left", clickCount: 1 });
      await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", ...at, button: "left", clickCount: 1 });
      const opened = await app.until(`/\\/new$/.test(location.hash) && !!document.querySelector(".brc")`, 15_000).then(() => true, () => false);
      await sleep(600);
      // The brief opened, so its facts, the instruction and Not sent are all in the picture above the composer.
      if (opened) await app.run(`(() => { const t = document.querySelector(".brc .brt"); if (t && t.getAttribute("aria-expanded") !== "true") t.click(); return true; })()`);
      await sleep(900);
      return opened ? null : "Discuss opened no New discussion with a brief";
    },
    async offer() {
      await go({ kind: "none" });
      await sleep(250);
      await go({ kind: "thread", id: thread });
      if (!(await app.until(`!!document.querySelector('.vwo')`, 20_000).then(() => true, () => false))) return "no offer card in the thread";
      await app.run(`(() => { const c = document.querySelector('.vwo'); let p = c.parentElement; while (p && !(p.scrollHeight > p.clientHeight + 4 && /auto|scroll/.test(getComputedStyle(p).overflowY))) p = p.parentElement; if (p) p.scrollTop = p.scrollHeight; else c.scrollIntoView({ block: "end" }); return true; })()`);
      await sleep(700);
      return null;
    },
  };

  let at = null;
  for (const shot of SHOTS) {
    if (shot.surface === "offer" && !OFFER_STAGED) {
      manifest.push({ ...shot, device: shot.device.name, skipped: "no built-in offer to draw: F4-A's offer cards (view_offer.current) are not drawn by the app yet, and a thread's draft never becomes a stock View" });
      console.log(`SKIP ${shot.file}: no built-in offer the app draws yet (F4-A's view_offer cards have no app surface)`);
      continue;
    }
    const { device, mode } = shot;
    const group = `${device.name}-${mode}`;
    if (at !== group) {
      await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 0, mobile: device.mobile });
      await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), true)`);
      await reload();
      at = group;
    }
    let missing = null;
    try {
      missing = await SURFACES[shot.surface]();
    } catch (e) {
      missing = `failed: ${String(e?.message ?? e).slice(0, 300)}`;
    }
    await sleep(300);
    if (device.touch && (shot.surface === "findings" || shot.surface === "detail")) await overlayBars();
    const f = await facts();
    const frame = shot.surface === "findings" || shot.surface === "detail" ? await inFrame(FRAME_FACTS) : null;
    if (shot.surface === "findings" && device.name !== "phone") await snapFrame(shot.file.replace(/\.png$/, ".html"));
    await app.shot(join(out, shot.file));
    if (frame) delete frame.words;
    manifest.push({ ...shot, device: device.name, missing, facts: f, frame });
    console.log(`${missing ? "SHOT (missing)" : "SHOT"} ${shot.file}${missing ? `: ${missing}` : ""} ${J(f)} frame ${J(frame)}`);
  }
} finally {
  writeFileSync(join(out, "manifest.json"), J(manifest, null, 1));
  await app.close();
}

let bad = 0;
for (const m of manifest) {
  if (m.skipped) continue;
  const f = m.facts ?? {};
  const why = [];
  if (m.missing) why.push(m.missing);
  if (f.error) why.push(`facts: ${f.error}`);
  if (f.orange) why.push("orange outside the logo");
  if (f.rawId) why.push(`raw id ${f.rawId}`);
  if (f.retired) why.push(`retired word "${f.retired}"`);
  if (f.overflowX) why.push(`${f.overflowX}px sideways overflow in the app`);
  if (m.frame) {
    if (m.frame.error) why.push(`frame: ${m.frame.error}`);
    if (m.frame.overflowX) why.push(`${m.frame.overflowX}px sideways overflow in the frame`);
    if (m.frame.dots) why.push(`${m.frame.dots} dot-like marks in the frame`);
    if (m.frame.h1) why.push("an h1 in the frame");
    if (m.surface === "findings" && m.device === "desktop" && m.frame.cut?.length) why.push(`titles cut short: ${m.frame.cut.join(", ")}`);
    if (m.surface === "findings" && m.frame.rows !== 13) why.push(`${m.frame.rows} rows, not 13`);
    if (m.surface === "findings" && m.frame.tabs && (m.frame.tabs.n !== 5 || m.frame.tabs.lastRight > m.frame.tabs.barRight + 0.5 || m.frame.tabs.scrolled)) why.push(`filter tabs past the bar: ${J(m.frame.tabs)}`);
    if (m.frame.orphanDot) why.push("an alias line starts with a middot");
    if (m.surface === "detail" && m.frame.back !== "\u2039 All findings") why.push(`inner back reads ${J(m.frame.back)}`);
    if ((m.surface === "detail" || (m.surface === "findings" && m.device === "desktop")) && m.frame.linked?.length !== 2) why.push(`Linked in Pill found ${J(m.frame.linked)}`);
    if (m.frame.boxes?.length) why.push(`boxed inspector sections: ${J(m.frame.boxes)}`);
    if (m.surface === "detail" && m.frame.footRows > 1) why.push(`the phone's actions wrap onto ${m.frame.footRows} rows`);
    if (m.surface === "findings" && !m.frame.sample) why.push("the sample does not say Sample");
    if (m.frame.confOver > 0) why.push(`the alias rows run ${m.frame.confOver}px past the inspector`);
  }
  if (m.surface === "discuss" && !(/^#\/p\/[^/]+\/new$/.test(f.hash ?? "") && /FND-014/.test(f.brief ?? ""))) why.push(`Discuss: at ${f.hash}, brief ${J(f.brief)}`);
  if (m.surface === "discuss" && f.briefOpen !== true) why.push("the brief is folded in the Discuss picture");
  if (m.surface === "offer") {
    const o = f.offer;
    if (!o) why.push("no offer card");
    else {
      if (f.previewText !== "Preview") why.push(`Preview reads ${J(f.previewText)}`);
      if (!(Math.abs(o.preview.h - o.later.h) <= 1 && Math.abs(o.later.h - o.dismiss.h) <= 1)) why.push("offer buttons differ in height");
      if (o.rows !== 1) why.push(`the offer's actions wrap onto ${o.rows} rows`);
      if (o.past) why.push(`the offer runs ${o.past}px past its card`);
      if (f.offerTarget !== null && f.offerTarget < 44) why.push(`a ${f.offerTarget}px finger target (${f.small})`);
      if (m.device === "phone" && o.card.h > 124) why.push(`the offer takes ${o.card.h}px of a phone`);
    }
  }
  if (why.length) bad++;
  console.log(why.length ? `CHECK ${m.file}: ${why.join("; ")}` : `OK ${m.file}`);
}
console.log(`${manifest.filter((m) => !m.skipped).length} pictures in ${out}; ${manifest.filter((m) => m.skipped).length} skipped; ${bad} with a CHECK`);
process.exit(bad || manifest.length !== SHOTS.length ? 1 : 0);

