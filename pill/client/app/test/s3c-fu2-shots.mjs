// Pictures of Wave S3c-FU2 for looking at by eye (UI Quality Gate L3, #29273 Layer 1 inventory): a device holding a
// bounded working set, on a hub that scopes pages (`threads_page_scopes`). Seeded so one outcome's check-ins are older
// than a page of newer check-ins of another outcome in the same project, then the device starts cold on the project.
// The four surfaces:
//   1. an outcome's Check-ins fold, its own check-ins past a page, every row shown, then `Load more · N`;
//   2. an outcome with no check-ins in that busy project: no fold at all;
//   3. ⌘K, Discussions alone: settled discussions older than a first page, then Load more;
//   4. ⌘K, Threads alone: settled threads older than a first page, then Load more.
// Desktop 1440x900, tablet 834x1194 and phone 390x844 (both touch, coarse pointer), Ink (dark) and Paper (light), PNG.
// Not a test: a step the build lacks is noted, and its picture taken as the screen stands. Each picture's facts (the
// paging controls drawn, their words and heights, the fold, the page's width against the window's) go to `facts.json`;
// a paging control under 44px on a touch device is listed (`small`) and fails the run.
// CHROME=… node test/s3c-fu2-shots.mjs <folder>

import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { reloadCold } from "./cold-device.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const cmd = (hub, name, args, thread) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", hub]).toString());
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const made = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? null;
const out = resolve(process.argv[2] ?? "shots/s3c-fu2");
mkdirSync(out, { recursive: true });
const notes = [];
const facts = [];
const wait = (ms = 600) => new Promise((r) => setTimeout(r, ms));
const only = (process.env.FU2_SURFACES ?? "").split(",").filter(Boolean);
const want = (s) => only.length === 0 || only.includes(s);
const devices = (process.env.FU2_DEVICES ?? "desktop,tablet,phone").split(",");
const two = (i) => String(i + 1).padStart(2, "0");

function seed(hub) {
  const cobalt = rows(hub, "project").find((p) => p.name === "Cobalt")?.id;
  const tried = (what, fn) => {
    try {
      return fn();
    } catch (e) {
      notes.push(`seed: ${what}: ${String(e.message ?? e).slice(0, 200)}`);
      return null;
    }
  };
  const id = (name, args, as) => tried(name, () => made(cmd(hub, name, args, as)));
  const checkIn = (outcome) =>
    id("thread.create", { project: cobalt, title: "Hive check-in", harness: "claude-code", origin: { kind: "hub", why: "Hive check-in", hidden: true, scope: { kind: "outcome", outcome } } });
  // Ours first (the oldest), past a page; then far more newer ones of another outcome: the device's newest 60 are theirs.
  const goal = id("outcome.create", { project: cobalt, title: "Juniper launch" });
  const busy = id("outcome.create", { project: cobalt, title: "Juniper ops" });
  const quiet = id("outcome.create", { project: cobalt, title: "Juniper quiet" });
  for (let i = 0; i < 70 && goal; i++) checkIn(goal);
  for (let i = 0; i < 120 && busy; i++) checkIn(busy);
  // ⌘K: settled discussions (the member's own, in Cobalt) and settled threads (another thread started them) past a page.
  const lead = id("thread.create", { project: cobalt, title: "Juniper lead", harness: "claude-code" });
  const talks = [];
  for (let i = 0; i < 70; i++) talks.push(id("thread.create", { project: cobalt, title: `Juniper talk ${two(i)}`, harness: "claude-code" }));
  const tasks = [];
  for (let i = 0; i < 70 && lead; i++) tasks.push(id("thread.create", { project: cobalt, title: `Juniper task ${two(i)}`, harness: "claude-code", origin: { kind: "thread", thread: lead } }));
  for (const t of [...talks, ...tasks]) if (t) tried("thread.archive", () => cmd(hub, "thread.archive", { thread: t }));
  return { cobalt, goal, busy, quiet };
}

/** What a picture shows: the paging controls drawn, their words and heights, the fold, the page against the window. */
const factsOf = `(() => {
  const vis = (e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0; };
  const pagers = [...document.querySelectorAll('button, [role=option]')].filter((e) => vis(e) && /^(Load more|Loading|Show \\d+ more|Show more|Show all)/.test(e.textContent.trim()));
  const doc = document.documentElement;
  const fold = document.querySelector('.tkci');
  return {
    pagers: pagers.map((e) => [e.textContent.trim().slice(0, 24), Math.round(e.getBoundingClientRect().height), e.getAttribute('aria-label')]),
    fold: fold ? fold.textContent.trim().slice(0, 40) : null,
    kind: document.querySelector('.skd [aria-checked=true]')?.textContent.trim() ?? null,
    busy: document.querySelectorAll('[aria-busy=true]').length,
    nothing: [...document.querySelectorAll('*')].some((e) => vis(e) && e.children.length === 0 && /^(No results|Nothing found)$/.test(e.textContent.trim())),
    overflowX: doc.scrollWidth > doc.clientWidth + 1,
    ws: !!window.__pill?.the?.().workingSetActive,
    filters: !!window.__pill?.the?.().threadsPageFilters,
    scopes: !!window.__pill?.the?.().threadsPageScopes,
  };
})()`;

for (const device of devices) {
  const [width, height] = device === "desktop" ? [1440, 900] : device === "tablet" ? [834, 1194] : [390, 844];
  const app = await openApp({ width, height });
  const touch = device !== "desktop";
  const step = async (what, fn) => {
    try {
      await fn();
    } catch (e) {
      notes.push(`${device}: ${what}: ${String(e.message ?? e).slice(0, 240)}`);
    }
  };
  const both = async (name) => {
    for (const mode of ["ink", "paper"]) {
      await app.run(`(() => { const s = document.querySelector('.scr.app'); if (s) s.dataset.mode = ${J(mode)}; document.documentElement.dataset.mode = ${J(mode)}; })()`);
      await wait(350);
      await app.shot(join(out, `fu2-${device}-${name}-${mode}.png`));
      facts.push({ device, name, mode, ...(await app.run(factsOf)) });
    }
  };
  /** Scrolls the first control whose words match into the middle, so it is in the picture. */
  const toControl = (re, within = "document") =>
    app.run(`(() => { const b = [...${within}.querySelectorAll('button, [role=option]')].find((e) => ${re}.test(e.textContent.trim())); if (!b) return false; b.scrollIntoView({ block: 'center' }); return true; })()`);
  try {
    const s = seed(app.hub);
    if (touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const go = async (project, screen = { kind: "none" }) => {
      await app.run(`__pill.go({ project: ${J(project)}, screen: ${J(screen)} })`);
      await wait(1200);
    };
    // Start cold on Cobalt: the copy this device kept is let go, so the hub sends a working set.
    await go(s.cobalt);
    await reloadCold(app);
    await app.until(`!!window.__pill?.the?.().status?.caughtUp`, 30_000);
    notes.push(`${device}: workingSetActive=${await app.run(`window.__pill.the().workingSetActive`)} threadsPageScopes=${await app.run(`window.__pill.the().threadsPageScopes`)}`);
    if (want("checkins")) {
      await step("checkins", async () => {
        if (!s.goal) return void notes.push(`${device}: checkins: no outcome`);
        // The busy outcome first, so the device holds its newer check-ins before ours is opened.
        if (s.busy) await go(s.cobalt, { kind: "outcome", id: s.busy });
        await wait(1500);
        await go(s.cobalt, { kind: "outcome", id: s.goal });
        await wait(2500);
        await app.run(`(() => { const f = document.querySelector('.tkci'); const h = f?.querySelector('[aria-expanded=false]'); h?.click(); return !!f; })()`);
        await wait(800);
        for (let i = 0; i < 4; i++) {
          const more = await app.run(`(() => { const b = [...document.querySelectorAll('.tkci button')].find((e) => /^Show \\d+ more/.test(e.textContent.trim())); b?.click(); return !!b; })()`);
          if (!more) break;
          await wait(500);
        }
        await toControl(/^Load more/, "(document.querySelector('.tkci') ?? document)");
        await wait(400);
        await both("checkins-paged");
      });
      await step("checkins-empty", async () => {
        if (!s.quiet) return void notes.push(`${device}: checkins-empty: no outcome`);
        await go(s.cobalt, { kind: "outcome", id: s.quiet });
        await wait(2500);
        await both("checkins-empty");
      });
    }
    for (const [cat, words] of [["discussions", "juniper talk"], ["threads", "juniper task"]]) {
      if (!want(`search-${cat}`)) continue;
      await step(`search-${cat}`, async () => {
        await go(s.cobalt);
        await app.run(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true, ctrlKey: true, bubbles: true })); window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true, ctrlKey: true, bubbles: true }));`);
        await wait(1200);
        await app.run(`(() => { const i = document.querySelector('.srw input'); if (!i) return false; i.focus(); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, ${J(words)}); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
        await wait(1500);
        const picked = await app.run(`(() => { const b = [...document.querySelectorAll('.skd .skd-k')].find((e) => e.textContent.trim() === ${J(cat === "discussions" ? "Discussions" : "Threads")}); b?.click(); return !!b; })()`);
        if (!picked) notes.push(`${device}: search-${cat}: no kind picker`);
        await wait(1500);
        for (let i = 0; i < 6; i++) {
          const label = await app.run(`(() => { const m = [...document.querySelectorAll('.rr.mo')].at(-1); if (!m) return null; const t = m.textContent.trim(); if (/^Load more/.test(t)) return t; m.click(); return t; })()`);
          if (!label || /^Load more/.test(label)) break;
          await wait(900);
        }
        await toControl(/^(Load more|Show more)/);
        await wait(400);
        await both(`search-${cat}`);
        await app.run(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
        await wait(500);
      });
    }
  } finally {
    await app.close();
  }
}
// The finger's floor on every paging control a touch device draws (layout-lint walks ⌘K with a mouse alone).
const small = facts.filter((f) => f.device !== "desktop").flatMap((f) => f.pagers.filter((p) => p[1] < 44).map((p) => `${f.device} ${f.name} ${f.mode}: ${p[0]} ${p[1]}px`));
writeFileSync(join(out, "facts.json"), J({ facts, notes, small }, null, 1));
console.log(J({ shots: facts.length, notes, small }));
if (small.length) process.exitCode = 1;
