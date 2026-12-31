// Live-app pictures and checks of any stock Built-In View package, for its owner sign-off and its niche's parallel
// build: every `pill/crates/hub/stock_views/<niche>/<slug>/` (manifest.json, index.html, sample.json), or one niche's,
// or one View's, published into the realistic workspace's first project and drawn by the real app on a real hub.
//
//   CHROME=… node test/stock-views-shots.mjs [--niche <niche> | --view <template_id>] [--out <folder>]
//
// Per View, 8 2x PNGs (`<niche>-<slug>-<device>-<mode>[-detail].png`): Desktop 1440×900 and Tablet 834×1194 (coarse)
// Dark and Light, and Phone 390×844 (coarse) list and detail Dark and Light; the detail is the first row of its split
// pane opened. Each is taken once the View said `pill.ready()`. Held per View, each miss said as CHECK (the run exits 1
// when any is): its manifest's closed keys; the kit's lint (`lintPage`, every rule, under its manifest's kit) on its bundle; no sideways overflow
// in the app or its frame; no table cell over another, no status dot, no h1, no orange outside the logo, no raw id, no retired word. With
// TASTE_SKILL and IMPECCABLE_SKILL naming those skills' folders, `taste lint`, `taste inspect --app` and `impeccable
// detect --json` also run on each View's frame as drawn (their results said, never held: the kit's own rules are).

import { mkdirSync, readdirSync, readFileSync, writeFileSync, existsSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp, evalInSession } from "./browser.mjs";
import { cmd, hubRead, rows } from "./deliverables-seed.mjs";
import { load } from "./ts.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const HERE = dirname(fileURLToPath(import.meta.url));
export const STOCK = resolve(HERE, "../../../crates/hub/stock_views");
/** A manifest's keys, closed (as `build.rs` holds them). */
export const MANIFEST_KEYS = ["contracts", "icon", "kit", "layout", "niche", "scope", "spec", "summary", "template_id", "template_version", "title", "workflow_id"];

/** Every package under `stock_views/`, sorted by template id. */
export function packages(root = STOCK) {
  const out = [];
  for (const niche of existsSync(root) ? readdirSync(root, { withFileTypes: true }) : []) {
    if (!niche.isDirectory()) continue;
    for (const slug of readdirSync(join(root, niche.name), { withFileTypes: true })) {
      if (!slug.isDirectory()) continue;
      const dir = join(root, niche.name, slug.name);
      const manifest = JSON.parse(readFileSync(join(dir, "manifest.json"), "utf8"));
      out.push({ niche: niche.name, slug: slug.name, dir, manifest, html: readFileSync(join(dir, "index.html"), "utf8"), sample: readFileSync(join(dir, "sample.json"), "utf8") });
    }
  }
  return out.sort((a, b) => (a.manifest.template_id < b.manifest.template_id ? -1 : 1));
}

const arg = (name) => {
  const i = process.argv.indexOf(`--${name}`);
  return i > 0 ? process.argv[i + 1] : undefined;
};

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) await main();

async function main() {
  const out = resolve(arg("out") ?? "stock-views-shots");
  const niche = arg("niche");
  const view = arg("view");
  const picked = packages().filter((p) => (!niche || p.niche === niche) && (!view || p.manifest.template_id === view));
  if (!picked.length) throw new Error(`no stock View package matches ${J({ niche, view })} under ${STOCK}`);
  mkdirSync(join(out, "frames"), { recursive: true });
  const { lintPage } = await load("sidebar-pages/lint");

  const DEVICES = [
    { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
    { name: "tablet", width: 834, height: 1194, touch: true, mobile: false },
    { name: "phone", width: 390, height: 844, touch: true, mobile: true },
  ];
  const checks = [];
  const check = (who, why) => checks.push(`${who}: ${why}`);

  for (const p of picked) {
    const who = p.manifest.template_id;
    const keys = Object.keys(p.manifest).sort();
    if (J(keys) !== J(MANIFEST_KEYS)) check(who, `manifest keys ${J(keys)}, not ${J(MANIFEST_KEYS)}`);
    const lint = lintPage(p.html, { kit: p.manifest.kit });
    for (const l of lint) check(who, `lint ${l.rule ?? l.id ?? ""}: ${l.message ?? J(l)}`);
    console.log(`${who}: lint ${lint.length ? `${lint.length} issue(s)` : "clean"}`);
  }

  const manifest = [];
  // The hub offers kit 3 whatever its release says, or it refuses a kit 3 View's publish.
  const hubEnv = JSON.parse(process.env.PILL_DEMO_HUB_ENV || "{}");
  process.env.PILL_DEMO_HUB_ENV = J({ ...hubEnv, PILL_HUB_FEATURES: [hubEnv.PILL_HUB_FEATURES, "views_kit_3"].filter(Boolean).join(",") });
  // A phone's and a tablet's scrollbar lies over the page: a desktop's would take 10px of each.
  const app = await openApp({ width: 1440, height: 900, realistic: true, chrome: ["--hide-scrollbars"] });
  await app.listen();
  try {
    const hub = app.hub;
    const project = rows(hub, "project").find((x) => x.name === "Cobalt")?.id ?? rows(hub, "project")[0]?.id;
    // A Home View sits on Home's sidebar (`scope: "home"`), any other on the project's.
    const home = (p) => p.manifest.scope === "home";
    const go = (screen, p) => app.run(`(__pill.go({ project: ${J(p && home(p) ? null : project)}, screen: ${J(screen)} }), true)`);
    const viewRow = (slug, p) => rows(hub, "sidebar_page").find((v) => (p && home(p) ? !v.project : v.project === project) && v.slug === slug) ?? null;
    const slugOf = (p) => p.manifest.template_id.replace(/[._]/g, "-");
    for (const p of picked) {
      const m = p.manifest;
      if (!viewRow(slugOf(p), p))
        cmd(hub, "sidebar_page.upsert", { ...(home(p) ? { home: true } : { project }), slug: slugOf(p), title: m.title, icon: m.icon, layout: m.layout, html: p.html, contracts: m.contracts });
      if (!viewRow(slugOf(p), p)) check(m.template_id, "the View was not published");
    }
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
    const FRAME = `(() => { const d = document.documentElement; const vis = (e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0; };
      return { overflowX: Math.max(0, d.scrollWidth - d.clientWidth), h1: document.querySelectorAll("h1").length,
        dots: [...document.querySelectorAll("*")].filter(vis).filter((e) => { const r = e.getBoundingClientRect(); const cs = getComputedStyle(e); return r.width <= 10 && r.height <= 10 && Math.abs(r.width - r.height) < 1 && parseFloat(cs.borderRadius) >= r.width / 2 - 0.5 && cs.backgroundColor !== "rgba(0, 0, 0, 0)"; }).length,
        cellsOver: [...document.querySelectorAll(".u-table tr")].reduce((n, r) => { const c = [...r.cells].map((x) => x.getBoundingClientRect()).filter((x) => x.width > 0 && x.height > 0); return n + c.reduce((m, x, i) => m + c.slice(i + 1).filter((y) => Math.min(x.right, y.right) - Math.max(x.left, y.left) > 0.5 && Math.min(x.bottom, y.bottom) - Math.max(x.top, y.top) > 0.5).length, 0); }, 0),
        detail: document.querySelector(".u-split")?.getAttribute("data-show") ?? null }; })()`;
    const APP = `(() => { const vis = (e) => { const r = e.getBoundingClientRect(); const cs = getComputedStyle(e); return r.width > 0 && r.height > 0 && cs.visibility !== "hidden" && cs.display !== "none"; };
      const words = document.body.innerText;
      return { overflowX: Math.max(0, document.documentElement.scrollWidth - innerWidth),
        orange: [...document.querySelectorAll("body *")].filter(vis).some((e) => { const m = /rgb\\((\\d+), (\\d+), (\\d+)\\)/.exec(getComputedStyle(e).color); return m && +m[1] > 200 && +m[2] > 90 && +m[2] < 170 && +m[3] < 80 && !e.closest(".lkp, .wmk, svg"); }),
        rawId: (words.match(/\\b(spg|del|thr|prj|ask|nod|out|itm)_[0-9A-HJKMNP-TV-Z]{20,}\\b/) ?? [null])[0],
        retired: (words.match(/Sidebar page|\\bNode\\b/) ?? [null])[0],
        stage: document.querySelector(".vw-stage")?.getAttribute("data-state") ?? null }; })()`;
    // The first row of its split pane, opened as a finger would.
    // In order of preference (a row, never a group's heading): the first selector that finds one wins.
    const OPEN_FIRST = `(() => { for (const s of ['.u-split-list .u-wrow[data-key]', '.u-split-list [role="option"]', '.u-split-list tbody tr[data-key]', '.u-split-list [data-id]', '.u-split-list li']) { const r = document.querySelector(s); if (r) { r.click(); return true; } } return false; })()`;

    for (const device of DEVICES) {
      for (const mode of ["dark", "light"]) {
        await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 0, mobile: device.mobile });
        await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
        await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), true)`);
        await app.send("Page.reload", { ignoreCache: false });
        await sleep(500);
        await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
        for (const p of picked) {
          const who = p.manifest.template_id;
          const base = `${p.niche}-${p.slug}-${device.name}-${mode}`;
          await go({ kind: "none" }, p);
          await sleep(250);
          await go({ kind: "view", slug: slugOf(p) }, p);
          const ready = await app.until(`!!document.querySelector('.vw-stage[data-state="ready"] iframe')`, 30_000).then(() => true, () => false);
          await sleep(1_400);
          if (!ready) {
            let diag = null;
            try {
              diag = hubRead(hub, "sidebar_page.diagnostics", { page: viewRow(slugOf(p), p)?.id });
            } catch (e) {
              diag = String(e?.message ?? e);
            }
            check(who, `${base}: never said it was ready: ${J(diag).slice(0, 400)}`);
          }
          const shots = [{ file: `${base}.png`, detail: false }];
          if (device.name === "phone") shots.push({ file: `${base}-detail.png`, detail: true });
          for (const s of shots) {
            if (s.detail) {
              const opened = await inFrame(OPEN_FIRST);
              await sleep(900);
              if (opened !== true) check(who, `${s.file}: no row to open`);
            } else if (device.name === "desktop") {
              const h = await inFrame("document.documentElement.outerHTML");
              if (typeof h === "string") writeFileSync(join(out, "frames", `${base}.html`), `<!doctype html>${h.replace(/<script\b[\s\S]*?<\/script>/gi, "").replace(/<meta http-equiv="Content-Security-Policy"[^>]*>/gi, "")}`);
            }
            const f = await app.run(APP).catch((e) => ({ error: String(e?.message ?? e) }));
            const fr = await inFrame(FRAME);
            await app.shot(join(out, s.file));
            if (f.error) check(who, `${s.file}: ${f.error}`);
            if (f.orange) check(who, `${s.file}: orange outside the logo`);
            if (f.rawId) check(who, `${s.file}: raw id ${f.rawId}`);
            if (f.retired) check(who, `${s.file}: retired word "${f.retired}"`);
            if (f.overflowX) check(who, `${s.file}: ${f.overflowX}px sideways in the app`);
            if (fr?.overflowX) check(who, `${s.file}: ${fr.overflowX}px sideways in the frame`);
            if (fr?.dots) check(who, `${s.file}: ${fr.dots} dot-like marks`);
            if (fr?.cellsOver) check(who, `${s.file}: ${fr.cellsOver} table cells drawn over another`);
            if (fr?.h1) check(who, `${s.file}: an h1 in the frame`);
            manifest.push({ view: who, device: device.name, mode, file: s.file, facts: f, frame: fr });
            console.log(`SHOT ${s.file} ${J(f)} frame ${J(fr)}`);
          }
        }
      }
    }
  } finally {
    writeFileSync(join(out, "manifest.json"), J(manifest, null, 1));
    await app.close();
  }

  // The design skills on each View's frame as drawn: said, never held.
  const TASTE = process.env.TASTE_SKILL;
  const IMP = process.env.IMPECCABLE_SKILL;
  for (const p of picked) {
    const frames = ["dark", "light"].map((m) => join(out, "frames", `${p.niche}-${p.slug}-desktop-${m}.html`)).filter(existsSync);
    if (!frames.length) continue;
    if (TASTE) {
      const lint = spawnSync(process.execPath, [join(TASTE, "scripts/lint.mjs"), "--app", ...frames], { encoding: "utf8" });
      console.log(`TASTE LINT ${p.manifest.template_id}\n${(lint.stdout + lint.stderr).split("\n").slice(-12).join("\n")}`);
      const insp = spawnSync(process.execPath, [join(TASTE, "scripts/inspect.mjs"), "--app", frames[0], "--widths", "1440,834", "--out", join(out, "taste", `${p.niche}-${p.slug}`)], { encoding: "utf8" });
      console.log(`TASTE INSPECT ${p.manifest.template_id}\n${(insp.stdout + insp.stderr).split("\n").filter((l) => /FAIL|WARN|RESULT|\[/.test(l)).join("\n")}`);
    }
    if (IMP) {
      const det = spawnSync(join(IMP, "scripts/impeccable"), ["detect", "--json", join(p.dir, "index.html"), ...frames], { encoding: "utf8" });
      writeFileSync(join(out, `${p.niche}-${p.slug}-impeccable.json`), det.stdout || "[]");
      console.log(`IMPECCABLE ${p.manifest.template_id}: ${det.stdout.trim().slice(0, 2000) || det.stderr.slice(0, 400)}`);
    }
  }

  for (const c of checks) console.log(`CHECK ${c}`);
  console.log(`${manifest.length} pictures of ${picked.length} View(s) in ${out}; ${checks.length} CHECK`);
  process.exit(checks.length ? 1 : 0);
}
