#!/usr/bin/env node
// NI-W1's live-app contact sheet (4-layer UI Quality Gate, layers 2 and 3; rule: live-app previews only): the Web Deploy
// Release Card in the REAL app (the built `dist/`, its shell, sidebar and routes) on a REAL isolated hub (demo/run.mjs:
// `pill-hub run` with a stand-in node, in a scratch folder), seeded through the hub's own program (`pill-hub cmd`) as the
// member and as the thread that deployed, the way the hub's own web deploy hook keeps them:
//   - pill-site (Vercel): Deploy #1 Preview, ready, can promote; the member's Promote to Prod then raises the hub's own
//     pre-flight ask (`integration.web_deploy_promote_ask`), shot in Inbox;
//   - pill-app (Vercel): #1 Preview, #2 Prod promoted from it, can roll back (its inline confirm shot open);
//   - pill-www (Vercel): #1 Preview, #2 Prod, #3 Rolled back (Compare #1 against #2, and #2 against #3);
//   - docs-site (Netlify): #1 Preview, building; pill-api (Fly.io): #2 Prod, failed, with warnings.
// That hub is told to offer web deploys (`PILL_HUB_FEATURES=web_deploy_release`: the feature is hidden until its release
// stage says otherwise). A second hub, told nothing, holds the same deploys: it refuses the promotion, and its cards offer
// neither action.
// Shot at Desktop 1440x900 (mouse), Tablet 834x1194 (finger) and Phone 390x844 (finger), Dark and Light: the thread's
// inline cards (the rollback refused by this hub, which has no Vercel account; a tablet's QR code opened), the Side Panel
// (Full screen on a phone), Expanded with its spec sheet (Prod, Preview, failed), Compare, and the Inbox ask. Each frame
// is held to `WD_AUDIT` (no box outline, ring or rest shadow, every control a pill, no status dot, no mid-dot, no orange,
// nothing past the card or the viewport, 44px under a finger, tabular figures, the QR plate at 15:1 or more, one solid
// button a card, no fact cut short with room to spare). Fail-loud: any finding, a step that throws or an uncaught page
// error makes the exit code 1 (2: the harness could not start).
//
//   CHROME=<headless chrome> node test/web-deploy-live-shots.mjs --out <dir> [--only desktop-dark,...] [--emit all|<cell>[:<state>],...]
//
// Needs `npm run build` (dist/), and the hub and stand-in node in pill/target/release (`cargo build --release -p
// pill-hub` and `npm -C ../sync run stand-in`), as demo/run.mjs does. Playwright: `playwright-core` from this app's
// node_modules (or PLAYWRIGHT_DIR's `playwright`). Writes <dir>/<cell>-<state>.png and manifest.json (every check, every
// picture's sha256). `--emit` also prints each named picture as `IMG:<name>.jpg:<sha12>:<base64>` (CSS pixels), for a
// sandbox whose folder does not outlive the job.
//
// Imported (web-deploy-release-browser.test.mjs), it starts nothing: it gives `WD_AUDIT` and `serveWebDeployLab`.

import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { createRequire } from "node:module";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { carryNamed } from "./deliverables-seed.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const APP = resolve(HERE, "..");
const HUB = resolve(APP, "../../target/release/pill-hub");
const LAB_DIR = join(HERE, "fixtures/web-deploy-release-lab");
const TOOL = "pill/client/app/test/web-deploy-live-shots.mjs";
const RELEASE = "application/vnd.pill.release+json";
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/**
 * What every frame is held to, in the page, scoped to the web deploy card and its ledger: its findings, none when it is
 * clean. Anti-boxy: no border, ring or shadow on anything in the card, every button, chip and address a pill; no status
 * dot, no mid-dot, no orange; nothing past the card or the viewport; 44px under a finger; tabular figures; links with no
 * drag; the QR plate's modules at 15:1 or more on their plate; one solid button a card at most, none in Compare; no fact
 * cut short while its line has room for it.
 */
export const WD_AUDIT = `(() => {
  const out = [];
  const vw = innerWidth;
  const de = document.documentElement;
  if (de.scrollWidth > vw + 1) out.push("sideways scroll: " + de.scrollWidth + " > " + vw);
  const roots = [...document.querySelectorAll(".wdc, .wdc-delta")];
  if (!roots.length) out.push("nothing drawn");
  const nameOf = (c) => String(c.className?.baseVal ?? c.className ?? c.tagName).trim().split(/\\s+/).slice(0, 3).join(".") || c.tagName;
  const rgb = (v) => { const m = /rgba?\\(([\\d.]+),\\s*([\\d.]+),\\s*([\\d.]+)(?:,\\s*([\\d.]+))?/.exec(v || ""); return m ? { r: +m[1], g: +m[2], b: +m[3], a: m[4] === undefined ? 1 : +m[4] } : null; };
  const orange = (v) => {
    const c = rgb(v);
    if (!c || c.a < 0.05) return false;
    const [r, g, b] = [c.r, c.g, c.b].map((n) => n / 255);
    const mx = Math.max(r, g, b), mn = Math.min(r, g, b), d = mx - mn;
    if (d < 0.2 || mx !== r) return false;
    const h = (60 * ((g - b) / d) + 360) % 360;
    return h >= 18 && h <= 48;
  };
  const lum = (c) => { const f = (v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }; return 0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b); };
  const hex = (h) => ({ r: parseInt(h.slice(1, 3), 16), g: parseInt(h.slice(3, 5), 16), b: parseInt(h.slice(5, 7), 16) });
  const coarse = matchMedia("(pointer: coarse)").matches;
  const seen = new Set();
  const say = (s) => { if (!seen.has(s)) { seen.add(s); out.push(s); } };
  for (const el of roots) {
    const r = el.getBoundingClientRect();
    if (r.width && (r.left < -0.5 || r.right > vw + 0.5)) say("past the viewport: " + nameOf(el));
    if ((el.innerText || "").includes("\\u00b7")) say("a mid-dot in " + nameOf(el));
    for (const c of [el, ...el.querySelectorAll("*")]) {
      const cr = c.getBoundingClientRect();
      if (!cr.width && !cr.height) continue;
      const cs = getComputedStyle(c);
      if (cr.right > r.right + 1 && cs.position !== "absolute") say("overflow: " + nameOf(c) + " " + Math.round(cr.right - r.right) + "px");
      for (const side of ["Top", "Right", "Bottom", "Left"]) if (cs["border" + side + "Style"] !== "none" && parseFloat(cs["border" + side + "Width"]) > 0) { say("a border: " + nameOf(c)); break; }
      if (cs.boxShadow && cs.boxShadow !== "none") say("a shadow or ring: " + nameOf(c));
      if (cs.outlineStyle !== "none" && parseFloat(cs.outlineWidth) > 0) say("an outline: " + nameOf(c));
      if (orange(cs.backgroundColor) || orange(cs.color) || (c instanceof SVGElement && orange(cs.fill))) say("orange: " + nameOf(c));
      const bg = rgb(cs.backgroundColor);
      if (cr.width >= 4 && cr.width <= 12 && Math.abs(cr.width - cr.height) < 1 && bg && bg.a > 0.05 && parseFloat(cs.borderTopLeftRadius) >= cr.width / 2 - 0.5) say("a status dot: " + nameOf(c));
    }
    for (const b of el.querySelectorAll(".u-btn, .wdc-pill, .wdc-url")) {
      const br = b.getBoundingClientRect();
      if (!br.height) continue;
      if (parseFloat(getComputedStyle(b).borderTopLeftRadius) + 0.5 < br.height / 2) say("not a pill: " + nameOf(b) + " " + (b.textContent || "").trim().slice(0, 30));
    }
    for (const n of el.querySelectorAll(".num")) if (!/tabular-nums/.test(getComputedStyle(n).fontVariantNumeric)) say("figures not tabular: " + n.textContent.trim());
    for (const a of el.querySelectorAll("a[href]")) if (a.getAttribute("draggable") !== "false" || a.target !== "_blank" || !/noopener/.test(a.rel)) say("a link that drags or tells its opener: " + a.textContent.trim());
    if (coarse) for (const c of el.querySelectorAll("button, a[href]")) {
      const b = c.getBoundingClientRect();
      if (!b.width) continue;
      if (b.height + 0.5 < 44 || b.width + 0.5 < 44) say("target under 44px: " + (c.getAttribute("aria-label") || c.textContent.trim()) + " " + Math.round(b.width) + "x" + Math.round(b.height));
    }
  }
  for (const el of document.querySelectorAll(".wdc")) {
    const solid = [...el.querySelectorAll(".u-btn.pri")].filter((b) => b.getBoundingClientRect().height);
    if (solid.length > (el.dataset.placement === "compare" ? 0 : 1)) say(solid.length + " solid buttons on one card: " + solid.map((b) => b.textContent.trim()).join(", "));
    for (const t of el.querySelectorAll(".wdc-tok > span")) if (t.scrollWidth > t.clientWidth + 1 && t.scrollWidth + 24 < t.closest(".wdc-meta").clientWidth) say("a fact cut short: " + t.textContent.trim());
  }
  for (const q of document.querySelectorAll(".wdc-qr svg")) {
    const plate = q.querySelector("rect")?.getAttribute("fill"), dark = q.querySelector("path")?.getAttribute("fill");
    if (!/^#[0-9a-f]{6}$/i.test(plate || "") || !/^#[0-9a-f]{6}$/i.test(dark || "")) { say("a QR plate with no colours"); continue; }
    const ratio = (lum(hex(plate)) + 0.05) / (lum(hex(dark)) + 0.05);
    if (ratio < 15) say("QR contrast " + ratio.toFixed(1) + ":1 under 15:1");
  }
  return out;
})()`;

/** The lab served for a browser (web-deploy-release-browser.test.mjs): its page's address and a way to stop it. */
export async function serveWebDeployLab() {
  const { LAB_PATH, labServer } = await import("./fixtures/web-deploy-release-lab/lab.mjs");
  const port = await freePort();
  const server = await labServer({ port });
  await server.listen();
  return { base: `http://127.0.0.1:${port}${LAB_PATH}`, close: () => server.close() };
}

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

// ------------------------------------------------------------------------------------------------------ the hub

/** A demo hub of its own, told to offer `features` (`PILL_HUB_FEATURES`); none: a hub as it ships. */
async function startDemo(features = null) {
  const port = await freePort();
  const dir = mkdtempSync(join(tmpdir(), "pill-web-deploy-"));
  const { PILL_HUB_FEATURES: _, ...given } = JSON.parse(process.env.PILL_DEMO_HUB_ENV || "{}");
  const env = { ...process.env, PILL_DEMO_HUB_ENV: J({ ...given, ...(features ? { PILL_HUB_FEATURES: features } : {}) }) };
  const demo = spawn(process.execPath, [join(APP, "demo/run.mjs"), "--port", String(port), "--dir", dir, "--threads", "0", "--quiet"], { env, stdio: ["ignore", "pipe", "pipe"] });
  let log = "";
  demo.stderr.on("data", (d) => (log += d));
  await new Promise((res, rej) => {
    const t = setTimeout(() => rej(new Error(`the demo did not start in 120s: ${log.slice(-3000)}`)), 120_000);
    demo.stdout.on("data", (d) => {
      log += d;
      if (String(d).includes("app: http")) clearTimeout(t), res();
    });
    demo.on("exit", (c) => (clearTimeout(t), rej(new Error(`the demo stopped (${c}): ${log.slice(-3000)}`))));
  });
  const world = JSON.parse(readFileSync(join(dir, "seeded.json"), "utf8"));
  return { port, dir, hub: join(dir, "hub"), world, demo };
}

const hubJson = (args) => JSON.parse(execFileSync(HUB, args, { maxBuffer: 64 << 20, timeout: 30_000, stdio: ["ignore", "pipe", "pipe"] }).toString());
const rows = (hub, kind) => hubJson(["get", "rows", J({ kind }), "--data", hub]).result.map((r) => r.row);
const hubRead = (hub, name, args) => hubJson(["read", name, J(args), "--data", hub]).result;
/** A command as the member, or as `thread` (its files carried into its project first); throws with what the hub said when it is refused. */
function cmd(hub, name, args, thread) {
  carryNamed(hub, name, args, thread);
  let v;
  try {
    v = hubJson(["cmd", name, J(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", hub]);
  } catch (e) {
    throw new Error(`${name} refused: ${`${e.stdout ?? ""}${e.stderr ?? ""}${e.message ?? ""}`.slice(0, 1500)}`);
  }
  if (v && v.ok === false) throw new Error(`${name} refused: ${J(v).slice(0, 1500)}`);
  return v;
}
const idIn = (v, prefix) => J(v).match(new RegExp(`"(${prefix}_[0-9A-HJKMNP-TV-Z]{26})"`))?.[1] ?? null;
const sha256 = (b) => createHash("sha256").update(b).digest("hex");
const snapshot = (name) => JSON.parse(readFileSync(join(LAB_DIR, `${name}.json`), "utf8"));

/**
 * One web deploy deliverable, as the hub's hook keeps one (`web_deploy::after_exec`): registered by the thread that
 * deployed (`DeliverableSource::Provider`), each snapshot committed as its next revision. Its id and its revisions' ids.
 */
function keepDeploy(hub, { project, thread, provider, external, url, name, snaps }) {
  const reg = cmd(hub, "deliverable.register", { ...(project ? { project } : {}), thread, name, media_type: RELEASE, source: { kind: "provider", provider, external_id: external, url } }, thread);
  const deliverable = idIn(reg, "del");
  if (!deliverable) throw new Error(`deliverable.register gave no id: ${J(reg).slice(0, 600)}`);
  const revs = [];
  let head = null;
  snaps.forEach((snap, i) => {
    const bytes = Buffer.from(JSON.stringify({ ...snap, name, revision: i + 1 }, null, 2));
    const up = cmd(hub, "attachment.upload", { name: `${provider}-${external}-rev-${i + 1}.json`, mime: RELEASE, data: bytes.toString("base64") });
    const att = up?.output?.id ?? up?.result?.id ?? idIn(up, "att");
    if (!att) throw new Error(`attachment.upload gave no id: ${J(up).slice(0, 600)}`);
    cmd(
      hub,
      "deliverable.commit_revision",
      { deliverable, state: "committed", content_ref: { kind: "attachment", attachment: att }, sha256: sha256(bytes), byte_size: bytes.length, summary: `Deploy #${i + 1}`, external_version: `rev-${i + 1}`, ...(head ? { expect_head: head, parents: [head] } : {}) },
      thread,
    );
    const d = hubRead(hub, "deliverables.get", { deliverable });
    head = d.head?.id ?? d.deliverable?.head_revision;
    if (!head) throw new Error(`no revision read back after commit ${i + 1}: ${J(d).slice(0, 800)}`);
    revs.push(head);
  });
  return { deliverable, revs };
}

function seed(demo) {
  const hub = demo.hub;
  const project = demo.world.projects?.[0] ?? rows(hub, "project")[0]?.id ?? null;
  const title = "Ship the pill.dev web stack";
  cmd(hub, "thread.create", { ...(project ? { project } : { project: null }), title, harness: "claude-code" });
  const thread = rows(hub, "thread").find((t) => t.title === title)?.id;
  if (!thread) throw new Error("the thread was not made");
  const [preview, prod, rolled, building, failed] = ["vercel-preview-r1", "vercel-prod-r2", "vercel-rolled-r3", "netlify-building-r1", "flyctl-failed-r2"].map(snapshot);
  const prodOk = { ...failed, status: "ready", revision: 1, warnings: [], can_rollback: false, previous_healthy_deploy_id: null, previous_healthy_url: null, previous_healthy_commit: null, commit: "0a1b2c3d4e5f60718293a4b5c6d7e8f901234567", deploy_id: "01JH5A1B2C3D4E5F6G7H8J9K0M" };
  const site = keepDeploy(hub, { project, thread, provider: "vercel", external: "pill-site", url: preview.url, name: "pill-site", snaps: [preview] });
  const app = keepDeploy(hub, { project, thread, provider: "vercel", external: "pill-app", url: "https://app.pill.dev", name: "pill-app", snaps: [preview, { ...prod, url: "https://app.pill.dev", target_domain: "app.pill.dev" }] });
  const www = keepDeploy(hub, { project, thread, provider: "vercel", external: "pill-www", url: "https://pill.dev", name: "pill-www", snaps: [preview, prod, rolled] });
  const docs = keepDeploy(hub, { project, thread, provider: "netlify", external: "docs-site", url: building.url, name: "docs-site", snaps: [building] });
  const api = keepDeploy(hub, { project, thread, provider: "flyctl", external: "pill-api", url: failed.url, name: "pill-api", snaps: [prodOk, failed] });
  // The member presses Promote to Prod: the hub raises its own pre-flight ask, pinning the preview deliverable.
  let ask = null;
  let promoteError = null;
  try {
    const raised = cmd(hub, "integration.web_deploy_promote_ask", { deliverable: site.deliverable, revision: site.revs[0] });
    ask = idIn(raised, "ask") ?? rows(hub, "ask").find((a) => a.title === "Promote preview to Production" && a.state === "open")?.id ?? null;
  } catch (e) {
    promoteError = String(e?.message ?? e);
  }
  // A Notice delivering the Prod deploy (Notice Focus): the release pinned at its head, as a Hive delivers one.
  let notice = null;
  let noticeError = null;
  try {
    const key = `ni-w1-notice-${Date.now().toString(36)}`;
    const text = "pill-app is live on Production.";
    const posted = cmd(hub, "notice.post", { text, key, ...(project ? { project } : {}), thread }, thread);
    notice = idIn(posted, "ntc") ?? rows(hub, "notice").find((n) => n.key === key || n.text === text)?.id ?? null;
    if (notice) cmd(hub, "deliverable.pin", { notice, deliverables: [{ deliverable: app.deliverable, revision: app.revs[app.revs.length - 1] }] }, thread);
  } catch (e) {
    noticeError = String(e?.message ?? e);
  }
  return { project, thread, site, app, www, docs, api, ask, promoteError, notice, noticeError };
}

// ------------------------------------------------------------------------------------------------------ the cells

const DEVICES = [
  { name: "desktop", width: 1440, height: 900, finger: false, dsf: 1 },
  { name: "tablet", width: 834, height: 1194, finger: true, dsf: 1 },
  { name: "phone", width: 390, height: 844, finger: true, dsf: 2 },
];
const MODES = [
  { name: "dark", param: "ink" },
  { name: "light", param: "paper" },
];

const arg = (name, fallback) => {
  const i = process.argv.indexOf(`--${name}`);
  return i > 0 ? process.argv[i + 1] : fallback;
};
const list = (s) => (s ?? "").split(",").map((x) => x.trim()).filter(Boolean);

async function playwright() {
  const dir = process.env.PLAYWRIGHT_DIR;
  if (dir) return createRequire(join(resolve(dir), "package.json"))("playwright");
  return createRequire(join(APP, "package.json"))("playwright-core");
}

/** What the hub this page is on said of web deploys, in its own welcome. */
const SAYS = `(__pill.the().status.features ?? []).filter((f) => /web_deploy/.test(f)).sort()`;

async function runCell(browser, demo, s, dark, cell, report, emit) {
  const { device, mode } = cell;
  const rec = { id: cell.id, checks: [], shots: [], errors: [], findings: {} };
  report.cells.push(rec);
  let step = "boot";
  const check = (name, ok, detail = "") => {
    rec.checks.push({ step, name, ok: !!ok, detail: ok ? "" : String(detail).slice(0, 1200) });
    if (!ok) console.log(`  x ${cell.id} [${step}] ${name}: ${String(detail).slice(0, 300)}`);
  };
  const ctx = await browser.newContext({ viewport: { width: device.width, height: device.height }, deviceScaleFactor: device.dsf, hasTouch: device.finger, isMobile: device.finger, colorScheme: mode.name });
  await ctx.addInitScript("globalThis.__PILL_TEST__ = true;");
  const page = await ctx.newPage();
  page.on("pageerror", (e) => {
    rec.errors.push(String(e?.message ?? e).slice(0, 400));
    check("no uncaught error in the page", false, String(e?.stack ?? e));
  });
  const run = (expr) => page.evaluate(expr);
  const until = async (expr, ms = 25_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await page.evaluate(expr).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expr.slice(0, 240)}`);
      await sleep(100);
    }
  };
  /**
   * The thread's five release cards, each drawn: a card's crop opens only once it comes near the screen
   * (`useNearViewport`), so each is scrolled into view in turn and waited for, then the thread goes back to its top.
   */
  const reveal = async () => {
    const cards = `document.querySelectorAll('.dlc[data-release="true"]')`;
    await until(`${cards}.length >= 5`, 40_000).catch(async (e) => {
      const seen = await run(`({ cards: document.querySelectorAll('.dlc').length, releases: ${cards}.length, drawn: document.querySelectorAll('.wdc').length, loose: document.querySelectorAll('.dlc-loose .dlc').length })`).catch(() => null);
      throw new Error(`${e.message} (seen: ${J(seen)})`);
    });
    const n = await run(`${cards}.length`);
    // A thread that just opened holds itself at its end for a moment: each card is scrolled to again on every poll
    // until its crop is drawn.
    await sleep(800);
    for (let i = 0; i < n; i++) {
      await until(`(() => { const c = ${cards}[${i}]; if (!c) return false; if (c.querySelector('.wdc')) return true; c.scrollIntoView({ block: "center" }); return false; })()`, 30_000);
    }
    await until(`document.querySelectorAll('.dlc[data-release="true"] .wdc').length >= 5`, 10_000);
  };
  const shoot = async (state, within = null) => {
    await sleep(400);
    const name = `${cell.id}-${state}`;
    let png;
    const loc = within ? (typeof within === "string" ? page.locator(within) : within).first() : null;
    if (loc) {
      await loc.scrollIntoViewIfNeeded().catch(() => {});
      await sleep(150);
      png = await loc.screenshot({ path: join(report.out, `${name}.png`), animations: "disabled" });
    } else png = await page.screenshot({ path: join(report.out, `${name}.png`), animations: "disabled" });
    const sha = sha256(png);
    rec.shots.push({ file: `${name}.png`, state, bytes: png.length, sha256: sha });
    if (emit(state)) {
      const jpg = loc
        ? await loc.screenshot({ type: "jpeg", quality: 55, scale: "css", animations: "disabled" })
        : await page.screenshot({ type: "jpeg", quality: 55, scale: "css", animations: "disabled" });
      console.log(`IMG:${name}.jpg:${sha.slice(0, 12)}:${jpg.toString("base64")}`);
    }
  };
  const audit = async (where) => {
    const found = await run(WD_AUDIT);
    rec.findings[where] = found;
    check(`${where}: anti-boxy audit`, found.length === 0, found.join("; "));
  };
  const phase = async (name, fn) => {
    step = name;
    try {
      await fn();
    } catch (e) {
      check("step completes", false, String(e?.stack ?? e));
      await shoot(`FAIL-${name}`).catch(() => {});
    }
  };
  const go = (hash) => run(`(location.hash = ${J(hash)}, true)`);
  const P = s.project ? `#/p/${encodeURIComponent(s.project)}` : "#";
  /** A thread's card, found by its deploy's name (never by order). */
  const card = (name) => page.locator('.dlc[data-release="true"]').filter({ has: page.locator(".wdc-name", { hasText: new RegExp(`^${name}$`) }) });
  try {
    await phase("boot", async () => {
      await page.goto(`http://127.0.0.1:${demo.port}/?mode=${mode.param}`);
      await until(`typeof __pill !== 'undefined' && !!document.querySelector('.col, .u-dock, .main')`, 60_000);
      await until(`document.documentElement.dataset.mode === ${J(mode.param)}`, 10_000);
      const env = await run(`({ coarse: matchMedia('(pointer: coarse)').matches, iw: innerWidth })`);
      await until(`Array.isArray(__pill.the().status.features)`, 20_000);
      const says = await run(SAYS);
      check("the hub itself offers web deploys", J(says) === J(["feat:web_deploy_release", "web_deploy_actions"]), J(says));
      check(`the viewport is ${device.width} wide`, env.iw === device.width, J(env));
      check(`the pointer is ${device.finger ? "coarse" : "fine"}`, env.coarse === device.finger, J(env));
    });
    await phase("thread", async () => {
      await go(`${P}/t/${encodeURIComponent(s.thread)}`);
      await reveal();
      await until(`[...document.querySelectorAll('.dlc[data-release="true"] .dlc-name')].some((n) => n.textContent.trim() === "Web deploy")`);
      check("the card head says Web deploy", await run(`[...document.querySelectorAll('.dlc[data-release="true"] .dlc-name')].every((n) => n.textContent.trim() === "Web deploy")`));
      await audit("thread");
      await shoot("thread");
      // Each card on its own, newest first as the thread draws them; found by name, never by order.
      for (const [state, name] of [["thread-preview", "pill-site"], ["thread-prod", "pill-app"], ["thread-rolled", "pill-www"], ["thread-building", "docs-site"], ["thread-failed", "pill-api"]]) {
        await shoot(state, card(name));
      }
      // The Preview card in the whole app as it is seen: shell, sidebar and thread around it.
      await card("pill-site").first().evaluate((el) => el.scrollIntoView({ block: "center" }));
      await shoot("thread-preview-shell");
      check("Preview offers Promote to Prod", await run(`[...document.querySelectorAll('.wdc')].some((c) => c.querySelector('.wdc-name')?.textContent.trim() === "pill-site" && [...c.querySelectorAll('button')].some((b) => b.textContent.trim() === "Promote to Prod"))`));
      check("Fly.io offers no Roll back: the hub plans none", await run(`[...document.querySelectorAll('.wdc')].some((c) => c.querySelector('.wdc-name')?.textContent.trim() === "pill-api" && ![...c.querySelectorAll('button')].some((b) => b.textContent.trim() === "Roll back"))`));
      check("Promote to Prod is Preview's one solid button", (await run(`(() => { const c = [...document.querySelectorAll('.wdc')].find((c) => c.querySelector('.wdc-name')?.textContent.trim() === "pill-site"); return [...c.querySelectorAll('.u-btn.pri')].map((b) => b.textContent.trim()).join("|"); })()`)) === "Promote to Prod");
      if (device.name === "tablet") {
        // The code one tap away, shot open.
        const shown = await run(`(() => { const c = [...document.querySelectorAll('.wdc')].find((c) => c.querySelector('.wdc-name')?.textContent.trim() === "pill-site"); const b = c?.querySelector('.wdc-btns > .wdc-qr-t'); if (!b) return false; b.click(); return true; })()`);
        check("Show QR code stands with the other buttons", shown);
        if (shown) {
          await until(`!!document.querySelector('.wdc-qr-more .wdc-qr svg')`);
          await audit("qr-open");
          await shoot("thread-qr-open", card("pill-site"));
          await run(`document.querySelector('.wdc-qr-t[aria-expanded="true"]')?.click()`);
        }
      }
      // Prod: Roll back opens its inline confirm, shot open; Cancel closes it (nothing is rolled back here).
      const opened = await run(`(() => { const c = [...document.querySelectorAll('.wdc')].find((c) => c.querySelector('.wdc-name')?.textContent.trim() === "pill-app"); const b = c && [...c.querySelectorAll('button')].find((b) => b.textContent.trim() === "Roll back"); if (!b) return false; b.click(); return true; })()`);
      check("Prod offers Roll back", opened);
      if (opened) {
        await until(`!!document.querySelector('.wdc-confirm')`);
        check("the confirm names what it goes back to", /^Revert to [0-9a-f]{7}$/.test(await run(`[...document.querySelectorAll('.wdc-target > span')].map((x) => x.textContent.trim()).join(" ")`)));
        await audit("rollback-confirm");
        await shoot("thread-rollback-confirm", card("pill-app"));
        await card("pill-app").first().evaluate((el) => el.scrollIntoView({ block: "center" }));
        await shoot("thread-rollback-confirm-shell");
        check("the confirm is the card's one solid button", (await run(`(() => { const c = document.querySelector('.wdc-confirm').closest('.wdc'); return [...c.querySelectorAll('.u-btn.pri')].map((b) => b.textContent.trim()).join("|"); })()`)) === "Confirm rollback");
        // Confirmed on this hub, which has no Vercel account: its real refusal, as the card says it. Nothing rolls back.
        await run(`[...document.querySelectorAll('.wdc-confirm button')].find((b) => b.textContent.trim() === "Confirm rollback")?.click()`);
        await until(`!!document.querySelector('.wdc-confirm .wdc-pill.is-fault')`);
        const fault = await run(`(() => { const f = document.querySelector('.wdc-confirm .wdc-pill.is-fault'); return { word: f.textContent.trim(), title: f.title }; })()`);
        check("a refused rollback is a few words, the hub's reason on hover", fault.word === "Vercel not connected" && /is not connected/.test(fault.title), J(fault));
        await audit("rollback-refused");
        await shoot("thread-rollback-refused", card("pill-app"));
        await run(`[...document.querySelectorAll('.wdc-confirm button')].find((b) => b.textContent.trim() === "Cancel")?.click()`);
      }
    });
    await phase("panel", async () => {
      // The card's Open: the Side Panel beside the thread at a desk or on a tablet, Full screen on a phone.
      await go(`${P}/t/${encodeURIComponent(s.thread)}`);
      await reveal();
      const opened = await run(`(() => { const c = [...document.querySelectorAll('.dlc[data-release="true"]')].find((c) => c.querySelector('.wdc-name')?.textContent.trim() === "pill-app"); const b = c?.querySelector('.dlc-head .dlc-act, .dlc-head button'); if (!b) return false; b.click(); return true; })()`);
      check("the card opens", opened);
      await until(`document.querySelectorAll('.wdc').length > 5 || !!document.querySelector('.rba[data-placement="panel"] .wdc, .rba[data-placement="mobile"] .wdc, .rba[data-placement="fullpage"] .wdc')`, 20_000);
      await audit(device.name === "phone" ? "fullscreen" : "panel");
      await shoot(device.name === "phone" ? "fullscreen" : "panel");
    });
    await phase("expanded", async () => {
      await go(`${P}/deliverable/${encodeURIComponent(s.app.deliverable)}`);
      await until(`!!document.querySelector('.rba[data-placement="fullpage"] .wdc, .rba[data-placement="mobile"] .wdc, .rba[data-placement="panel"] .wdc')`, 30_000);
      const facts = await run(`[...document.querySelectorAll('.wdc-fact > dt')].map((x) => x.textContent.trim())`);
      check("Expanded ends on the spec sheet", J(facts) === J(["Provider", "Environment", "Status", "Revision", "Build time", "Domain", "URL", "Branch", "Commit", "Deploy ID"]), J(facts));
      check("the sheet stands in place of the tokens", await run(`!document.querySelector('.rba:is([data-placement="fullpage"],[data-placement="mobile"]) .wdc-meta')`));
      await audit("expanded");
      await shoot("expanded");
    });
    for (const [state, d, name] of [
      ["expanded-preview", s.site, "pill-site"],
      ["expanded-failed", s.api, "pill-api"],
    ]) {
      await phase(state, async () => {
        await go(`${P}/deliverable/${encodeURIComponent(d.deliverable)}`);
        await until(`[...document.querySelectorAll('.rba:is([data-placement="fullpage"],[data-placement="mobile"]) .wdc-name')].some((n) => n.textContent.trim() === ${J(name)})`, 30_000);
        await audit(state);
        await shoot(state);
      });
    }
    for (const [state, d, before, after] of [
      ["compare-promote", s.www, 0, 1],
      ["compare-rollback", s.www, 1, 2],
    ]) {
      await phase(state, async () => {
        await go(`${P}/deliverable/${encodeURIComponent(d.deliverable)}/compare?rev=${encodeURIComponent(d.revs[after])}&compare=${encodeURIComponent(d.revs[before])}`);
        // The ledger of exactly these two deploys, with what moved marked: never the one the last Compare left.
        await until(`[...document.querySelectorAll('.wdc-delta [role="table"]')].some((t) => t.textContent.includes("Deploy #${before + 1}") && t.textContent.includes("Deploy #${after + 1}")) && document.querySelectorAll('.wdc-dr[data-changed="true"]').length > 0`, 30_000);
        const changed = await run(`[...document.querySelectorAll('.wdc-dr[data-changed="true"]')].map((r) => r.dataset.key)`);
        check(`${state}: the ledger marks what moved`, changed.length > 0, J(changed));
        check(`${state}: no Warnings row when neither deploy has one`, await run(`!document.querySelector('.wdc-dr[data-key="warnings"]')`));
        await audit(state);
        await shoot(state);
      });
    }
    await phase("files", async () => {
      // The thread's Deliverables and files: each deploy a row that says what it is.
      await go(`${P}/t/${encodeURIComponent(s.thread)}`);
      await until(`!!document.querySelector('.te-ab')`, 30_000);
      await run(`document.querySelector('.te-assets .te-r') ? true : (document.querySelector('.te-ab').click(), true)`);
      await until(`document.querySelectorAll('.te-assets .te-r[data-category="deliverable"]').length >= 5`, 20_000);
      const types = await run(`[...document.querySelectorAll('.te-assets .te-r[data-category="deliverable"]')].map((r) => r.querySelector('.te-tk')?.textContent.trim())`);
      check("every deploy in Deliverables and files says Web deploy", types.length >= 5 && types.every((t) => t === "Web deploy"), J(types));
      await shoot("files");
      await run(`document.querySelector('.te-assets .te-x')?.click()`);
    });
    await phase("notice", async () => {
      if (!s.notice) return check("a Notice delivers the release", false, s.noticeError ?? "no notice");
      // Notice Focus: the delivered release drawn whole, its head saying what it is.
      await run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "needs", notice: ${J(s.notice)} } })`);
      await until(`!!document.querySelector('.wdc')`, 30_000);
      // Notice Focus draws the release itself, with no card head over it: it is Delivered, and nothing calls it an app build.
      check("the Notice says it is Delivered", await run(`document.querySelector('.akn-focus .akn-chip')?.textContent.trim() === "Delivered"`));
      check("nothing on the Notice says App build", await run(`!!document.querySelector('.akn-focus') && !document.querySelector('.akn-focus').innerText.includes("App build")`));
      check("the Notice draws the deploy's card", await run(`[...document.querySelectorAll('.wdc .wdc-name')].some((n) => n.textContent.trim() === "pill-app")`));
      await audit("notice");
      await shoot("notice");
    });
    await phase("dark-hub", async () => {
      // The same deploys on a hub as it ships, `web_deploy_release` hidden: it takes no promotion, and no card offers an action.
      check("a dark hub refuses the promotion", !dark.s.ask && /not turned on in this hub/.test(dark.s.promoteError ?? ""), dark.s.promoteError ?? `raised ${dark.s.ask}`);
      const D = dark.s.project ? `#/p/${encodeURIComponent(dark.s.project)}` : "#";
      const plain = await browser.newContext({ viewport: { width: device.width, height: device.height }, deviceScaleFactor: device.dsf, hasTouch: device.finger, isMobile: device.finger, colorScheme: mode.name });
      try {
        await plain.addInitScript("globalThis.__PILL_TEST__ = true;");
        const p = await plain.newPage();
        p.on("pageerror", (e) => check("no uncaught error on a dark hub", false, String(e?.stack ?? e)));
        await p.goto(`http://127.0.0.1:${dark.port}/?mode=${mode.param}`);
        await p.waitForFunction(`typeof __pill !== 'undefined' && Array.isArray(__pill.the().status.features) && !!document.querySelector('.col, .u-dock, .main')`, null, { timeout: 60_000 });
        const says = await p.evaluate(SAYS);
        check("a dark hub takes the commands' names and offers no web deploys", J(says) === J(["web_deploy_actions"]), J(says));
        for (const [d, name] of [[dark.s.site, "pill-site"], [dark.s.app, "pill-app"]]) {
          await p.evaluate(`(location.hash = ${J(`${D}/deliverable/${encodeURIComponent(d.deliverable)}`)}, true)`);
          await p.waitForFunction(`[...document.querySelectorAll('.wdc-name')].some((n) => n.textContent.trim() === ${J(name)})`, null, { timeout: 30_000 });
          await sleep(300);
          const words = await p.evaluate(`[...document.querySelectorAll('.wdc button')].map((b) => b.textContent.trim())`);
          check(`${name} on a dark hub: neither Promote to Prod nor Roll back`, !words.includes("Promote to Prod") && !words.includes("Roll back"), J(words));
        }
        await p.screenshot({ path: join(report.out, `${cell.id}-dark-hub.png`), animations: "disabled" });
      } finally {
        await plain.close().catch(() => {});
      }
    });
    await phase("inbox", async () => {
      if (!s.ask) return check("the hub raised the promotion's pre-flight ask", false, s.promoteError ?? "no ask");
      await go(`${P}/inbox/${encodeURIComponent(s.ask)}`);
      await until(`[...document.querySelectorAll('.main')].some((m) => m.textContent.includes("Promote preview to Production"))`, 30_000);
      check("the pre-flight pins the release", await run(`document.body.textContent.includes("pill-site")`));
      check("Promote to Prod and Keep on Preview are its answers", await run(`(() => { const t = [...document.querySelectorAll('.main button')].map((b) => b.textContent.trim()); return t.includes("Promote to Prod") && t.includes("Keep on Preview"); })()`));
      await shoot("inbox-ask");
    });
  } finally {
    await ctx.close().catch(() => {});
  }
  const bad = rec.checks.filter((k) => !k.ok).length;
  console.log(`   ${bad ? "FAIL" : "pass"} ${cell.id}: ${rec.checks.length - bad}/${rec.checks.length} checks, ${rec.shots.length} shots`);
}

async function main() {
  const out = resolve(arg("out", join(APP, "qa-out/web-deploy-live")));
  const only = list(arg("only", ""));
  const emitArg = arg("emit", "");
  const emits = (id) => (state) => emitArg === "all" || list(emitArg).some((e) => e === id || e === `${id}:${state}`);
  if (existsSync(out) && readdirSync(out).length) {
    let tool = null;
    try {
      tool = JSON.parse(readFileSync(join(out, "manifest.json"), "utf8"))?.tool ?? null;
    } catch {}
    if (tool !== TOOL) {
      console.error(`web-deploy-live-shots: --out ${out} is not empty and holds no manifest.json of this script's: not wiped`);
      process.exit(2);
    }
  }
  rmSync(out, { recursive: true, force: true });
  mkdirSync(out, { recursive: true });
  const report = { tool: TOOL, sha: process.env.PILL_SHOT_SHA || null, out, started: new Date().toISOString(), browser: null, seed: null, cells: [], ok: false };
  const save = () => writeFileSync(join(out, "manifest.json"), J(report, null, 2));
  let demo = null;
  let darkDemo = null;
  let code = 1;
  try {
    if (!existsSync(HUB)) throw new Error(`no pill-hub at ${HUB}: cargo build --release -p pill-hub`);
    const pw = await playwright();
    demo = await startDemo("web_deploy_release");
    const s = seed(demo);
    darkDemo = await startDemo();
    const dark = { port: darkDemo.port, s: seed(darkDemo) };
    report.seed = { project: s.project, thread: s.thread, ask: s.ask, promoteError: s.promoteError, deliverables: Object.fromEntries(["site", "app", "www", "docs", "api"].map((k) => [k, s[k]])) };
    console.log(`demo on :${demo.port}; thread ${s.thread}; ask ${s.ask ?? `none (${s.promoteError})`}; out ${out}`);
    const browser = await pw.chromium.launch(process.env.CHROME ? { executablePath: process.env.CHROME, args: ["--no-sandbox"] } : {});
    report.browser = `chromium ${browser.version()}`;
    try {
      for (const device of DEVICES)
        for (const mode of MODES) {
          const id = `${device.name}-${mode.name}`;
          if (only.length && !only.includes(id)) continue;
          console.log(`== ${id}`);
          await runCell(browser, demo, s, dark, { id, device, mode }, report, emits(id)).catch((e) => {
            report.cells.push({ id, checks: [{ step: "cell", name: "cell runs", ok: false, detail: String(e?.stack ?? e).slice(0, 1200) }], shots: [] });
            console.log(`  x ${id}: ${e?.message ?? e}`);
          });
          save();
        }
    } finally {
      await browser.close().catch(() => {});
    }
    report.ok = report.cells.length > 0 && report.cells.every((c) => c.checks.length > 0 && c.checks.every((k) => k.ok));
    code = report.ok ? 0 : 1;
  } catch (e) {
    report.harness_error = String(e?.stack ?? e).slice(0, 4000);
    console.error(`harness error: ${report.harness_error}`);
    code = 2;
  } finally {
    report.finished = new Date().toISOString();
    save();
    for (const d of [demo, darkDemo].filter(Boolean)) {
      d.demo.kill("SIGTERM");
      await sleep(500);
      rmSync(d.dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
    }
  }
  const checks = report.cells.flatMap((c) => c.checks);
  const failed = checks.filter((k) => !k.ok).length;
  console.log(`WEB_DEPLOY_LIVE_SHOTS ${report.ok ? "PASS" : "FAIL"} sha=${report.sha ?? "-"} cells=${report.cells.length} checks=${checks.length - failed}/${checks.length} shots=${report.cells.reduce((a, c) => a + c.shots.length, 0)} exit=${code}`);
  process.exit(code);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();
