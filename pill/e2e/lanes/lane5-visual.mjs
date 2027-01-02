// Lane 5: UI, visual, spacing and alignment.
//
//   layout-lint          client/app/test/layout-lint.mjs, 0 issues (its own walk of every width and mode)
//   no-legacy-playbooks  System Settings has no Playbooks tab (playbooks live in projects)
//   screenshots          screens × 1440x900, 834x1194, 390x844 × light (Paper) / dark (Ink),
//                        PNGs in artifacts/screenshots and screenshots.json for the visual reviewer
//   taste-inspect        `taste inspect --app` (advisory: warn unless PILL_E2E_VISUAL_STRICT=1)
//   impeccable-detect    `impeccable detect --json client/app/src` (advisory, same)
//   Both run with the sandbox's environment, never the person's.
//
// --fast takes three core screens; --live takes every screen, plus the empty
// workspace and a dense one.

import { existsSync, mkdirSync, statSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { APP_DIR, appPrereqs, startApp } from "../lib/app.mjs";
import { findChrome, launchChrome } from "../lib/chrome.mjs";
import { PILL_ROOT } from "../lib/hub.mjs";
import { runCommand, sleep } from "../lib/proc.mjs";

export const id = 5;
export const name = "UI visual & layout matrix";

export const VIEWPORTS = [
  { name: "desktop", width: 1440, height: 900 },
  { name: "ipad", width: 834, height: 1194 },
  { name: "iphone", width: 390, height: 844 },
];
export const THEMES = [
  { name: "light", mode: "paper" },
  { name: "dark", mode: "ink" },
];

/** Screens by how the app routes to them (`__pill.go`); `world` is the seed's ids. */
export const SCREENS = [
  { key: "home", core: true, go: () => ({ project: null, screen: { kind: "none" } }) },
  { key: "project", core: true, go: (w) => (w.projects?.[0] ? { project: w.projects[0], screen: { kind: "none" } } : null) },
  { key: "thread", core: true, go: (w) => (w.threads?.[0] ? { project: w.projects?.[0] ?? null, screen: { kind: "thread", id: w.threads[0] } } : null) },
  { key: "needs-you", go: () => ({ project: null, screen: { kind: "needs" } }) },
  { key: "assistant", go: () => ({ project: null, screen: { kind: "assistant", tab: "requests" } }) },
  { key: "queue", go: () => ({ project: null, screen: { kind: "queue" } }) },
  { key: "board", go: (w) => (w.projects?.[0] ? { project: w.projects[0], screen: { kind: "board" } } : null) },
  { key: "runs", go: () => ({ project: null, screen: { kind: "runs" } }) },
  { key: "new-thread", go: () => ({ project: null, screen: { kind: "new" } }) },
  { key: "system-settings", system: true },
];

export function plan(ctx, lane) {
  lane.plan("layout-lint", "client/app/test/layout-lint.mjs --shots artifacts/lint-shots; 0 issues");
  lane.plan("no-legacy-playbooks-tab", "System Settings lists no Playbooks tab");
  const screens = SCREENS.filter((s) => ctx.plan.live || s.core);
  lane.plan("screenshots", `${screens.length} screens × ${VIEWPORTS.length} viewports × ${THEMES.length} themes = ${screens.length * VIEWPORTS.length * THEMES.length} PNGs${ctx.plan.live ? " + empty and dense workspaces" : ""}`);
  lane.plan("taste-inspect", "advisory: taste inspect --app");
  lane.plan("impeccable-detect", "advisory: impeccable detect --json client/app/src");
}

const sizeOf = (p) => (existsSync(p) ? statSync(p).size : 0);

export async function run(ctx, lane) {
  const missing = appPrereqs();
  const chrome = findChrome();
  if (!chrome) missing.push("a headless Chrome (PILL_CHROME_BIN, CHROME or CHROME_PATH)");
  if (missing.length) {
    lane.fail("prerequisites", `needs ${missing.join(", ")}`);
    return;
  }
  const env = ctx.sandbox.env({ CHROME: chrome });

  // --------------------------------------------------------------- layout-lint
  await lane.check("layout-lint", async () => {
    const shots = join(ctx.sandbox.artifacts, "lint-shots");
    mkdirSync(shots, { recursive: true });
    // Ink and Paper each in a process of its own, side by side: one after the other they take most of an hour.
    const modes = THEMES.map((t) => t.mode);
    const runs = await Promise.all(modes.map((mode) => runCommand(process.execPath, [join(APP_DIR, "test/layout-lint.mjs"), "--modes", mode, "--shots", shots], { cwd: PILL_ROOT, env, timeoutMs: 2_700_000 })));
    const walked = runs.map((r, i) => {
      const log = join(ctx.sandbox.artifacts, `layout-lint-${modes[i]}.log`);
      writeFileSync(log, `${r.stdout}\n--- stderr ---\n${r.stderr}`);
      lane.artifact(log, "log");
      const m = r.stdout.match(/checked (\d+) views, found (\d+) issue/);
      return { mode: modes[i], r, views: m ? Number(m[1]) : null, issues: m ? Number(m[2]) : null };
    });
    // Null, not a part count, when either mode never said how it went.
    const sum = (k) => (walked.every((w) => w[k] !== null) ? walked.reduce((n, w) => n + w[k], 0) : null);
    const views = sum("views");
    const issues = sum("issues");
    lane.metric("layoutLintViews", views);
    lane.metric("layoutLintIssues", issues);
    ctx.report.visualChecks.lint = { views, issues, exit: walked.find((w) => w.r.code !== 0)?.r.code ?? 0 };
    const stale = walked.find((w) => w.r.code === 3);
    if (stale) throw new Error(`stale or missing client/app/dist: ${stale.r.stderr.slice(-600)}`);
    const failed = walked.filter((w) => w.r.code !== 0 || w.issues !== 0);
    if (failed.length) throw new Error(failed.map(({ mode, r, issues }) => `${mode}: exit ${r.code}, ${issues ?? "?"} issue(s): ${r.stdout.split("\n").filter((l) => l.trim().startsWith("[")).slice(0, 15).join("\n") || (r.stderr || r.stdout).slice(-1200)}`).join("\n"));
    return `${views} views, 0 issues`;
  });

  // ------------------------------------------------------- screenshots + UI checks
  const dir = join(ctx.sandbox.artifacts, "screenshots");
  mkdirSync(dir, { recursive: true });
  const manifest = [];
  const worlds = [{ name: "seeded", opts: {} }];
  if (ctx.plan.live) worlds.unshift({ name: "empty", opts: { bare: true } }), worlds.push({ name: "dense", opts: { threads: Number(process.env.PILL_E2E_DENSE_THREADS ?? 1000) } });
  for (const world of worlds) {
    const app = await startApp(ctx.sandbox, { ...world.opts, name: `lane5-${world.name}` });
    const browser = await launchChrome({ chrome, tmp: ctx.sandbox.tmp });
    try {
      if (world.name === "seeded") {
        await lane.check("no-legacy-playbooks-tab", async () => {
          const page = await browser.newPage();
          await page.navigate(app.url);
          await page.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 60_000);
          await page.run("(() => { __pill.openSystem(); return true; })()");
          // Settings is a place (`#/settings`), its areas the sidebar's list: no dialog and no tabs.
          const tabs = await page.until(`(() => { const t = location.hash.startsWith("#/settings") ? [...document.querySelectorAll(".us-side .us-side-g[role=group] .us-side-row")].map((b) => b.textContent.trim()).filter(Boolean) : []; return t.length ? t : null; })()`, 15_000);
          await page.close();
          if (tabs.some((t) => /^playbooks$/i.test(t))) throw new Error(`Settings still has a Playbooks area: ${tabs.join(", ")}`);
          return `Settings areas: ${tabs.join(", ")}`;
        });
      }
      const screens = SCREENS.filter((s) => ctx.plan.live || s.core);
      await lane.check(`screenshots-${world.name}`, async () => {
        let n = 0;
        const skipped = [];
        for (const vp of VIEWPORTS) {
          for (const theme of THEMES) {
            const page = await browser.newPage({ width: vp.width, height: vp.height });
            await page.setTheme(theme.name);
            await page.navigate(`${app.url}?mode=${theme.mode}`);
            await page.until("typeof __pill !== 'undefined' && (!!document.querySelector('.col') || !!document.querySelector('.scr'))", 60_000);
            for (const s of screens) {
              if (s.system) {
                await page.run("(() => { __pill.openSystem?.(); return true; })()");
              } else {
                const to = s.go(app.world ?? {});
                if (!to) {
                  skipped.push(`${s.key} (nothing seeded)`);
                  continue;
                }
                await page.run(`__pill.go(${JSON.stringify(to)})`);
              }
              await sleep(350);
              const file = join(dir, `${world.name}-${s.key}-${vp.name}-${theme.name}.png`);
              await page.screenshot(file);
              manifest.push({ world: world.name, screen: s.key, viewport: `${vp.width}x${vp.height}`, device: vp.name, theme: theme.name, path: file, bytes: sizeOf(file) });
              n++;
              if (s.system) await page.run("document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))");
            }
            await page.close();
          }
        }
        const blank = manifest.filter((m) => m.world === world.name && m.bytes < 2_000);
        if (blank.length) throw new Error(`${blank.length} screenshot(s) look blank: ${blank.map((b) => b.path.split("/").pop()).slice(0, 5).join(", ")}`);
        return `${n} screenshots${skipped.length ? `; not seeded: ${[...new Set(skipped)].join(", ")}` : ""}`;
      });
    } finally {
      await browser.close();
      await app.stop();
    }
  }
  const manifestPath = join(ctx.sandbox.artifacts, "screenshots.json");
  writeFileSync(manifestPath, JSON.stringify({ runId: ctx.runId, viewports: VIEWPORTS, themes: THEMES, shots: manifest, review: "For the vision reviewer: fail on any P0/P1 layout defect (misalignment, cramped padding, overlaps, inconsistent radii, broken dark borders, orphaned badges)." }, null, 2));
  lane.artifact(manifestPath, "json", "screenshot manifest");
  ctx.report.visualChecks.screenshots.push(...manifest);
  lane.metric("screenshots", manifest.length);

  // ------------------------------------------------------- advisory design tools
  const strict = process.env.PILL_E2E_VISUAL_STRICT === "1";
  const advisory = (name, r, summary) => {
    writeFileSync(join(ctx.sandbox.artifacts, `${name}.log`), `${r.stdout}\n--- stderr ---\n${r.stderr}`);
    if (r.code === 0) return { detail: summary };
    if (strict) throw new Error(`${summary} (exit ${r.code})`);
    return { status: "warn", detail: `advisory: ${summary} (exit ${r.code}; PILL_E2E_VISUAL_STRICT=1 makes this fail)` };
  };
  const taste = (await runCommand("/bin/sh", ["-c", "command -v taste"], { timeoutMs: 5_000 })).stdout.trim();
  if (!taste) lane.skip("taste-inspect", "skipped_tool_not_installed", "taste is not on PATH");
  else
    await lane.check("taste-inspect", async () => {
      const app = await startApp(ctx.sandbox, { name: "lane5-taste" });
      try {
        const out = join(ctx.sandbox.artifacts, "taste");
        const r = await runCommand(taste, ["inspect", app.url, "--app", "--out", out, "--widths", "1440,834,390"], { cwd: PILL_ROOT, env: ctx.sandbox.env({ CHROME: chrome }), timeoutMs: 600_000 });
        return advisory("taste-inspect", r, `taste inspect --app: ${(r.stdout.match(/FAIL/g) ?? []).length} FAIL line(s)`);
      } finally {
        await app.stop();
      }
    });
  const impeccable = [process.env.PILL_E2E_IMPECCABLE, join(homedir(), ".config/opencode/skills/creative/impeccable/scripts/impeccable")].find((p) => p && existsSync(p));
  if (!impeccable) lane.skip("impeccable-detect", "skipped_tool_not_installed", "impeccable is not installed");
  else
    await lane.check("impeccable-detect", async () => {
      const r = await runCommand(impeccable, ["detect", "--json", join(APP_DIR, "src")], { cwd: PILL_ROOT, env: ctx.sandbox.env(), timeoutMs: 600_000 });
      let findings = null;
      try {
        const j = JSON.parse(r.stdout);
        findings = Array.isArray(j) ? j.length : (j.findings?.length ?? null);
      } catch {}
      lane.metric("impeccableFindings", findings);
      return advisory("impeccable-detect", r, `impeccable detect: ${findings ?? "?"} finding(s)`);
    });
}
