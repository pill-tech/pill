// pill-router as a first-class way in (#39412), for the UI gate's visual pass and the owner's sign-off: Desktop
// (1440x900, a mouse), Tablet (834x1194, a finger) and Phone (390x844, a finger), in Ink (dark) and Paper (light),
// on a workspace with no account at all and a stand-in pill-router on this machine. Not a test (`pill-router.test.mjs`
// and `onboarding.test.mjs` are):
//
//   CHROME=… node test/pill-router-only-ux-shots.mjs <folder> [--dist <built app>]
//
// Shots, each surface the Step 0 inventory names:
//   1. #/onboarding/harnesses: pill-router not connected, its form open; Claude Code's way in on pill-router (its
//      form in the row); then connected, with the one tap and Claude Code's three-way choice
//   2. #/onboarding/agent: the neutral prompt and the checklist's way in
//   3. #/ (Home, Getting started): Connect AI
//   4. #/settings/models/provider/add: pill-router first
//   5. #/settings/models/provider/add/router: the connect page with the harnesses to put on it
//   6. #/settings/models/provider/router: pill-router's page, a switch a harness, Pi held on with its hint
//
// Writes <folder>/png/*.png and <folder>/notes.json (what each shot measured, and anything missed). Exits 1 on a miss.

import { execFileSync } from "node:child_process";
import { createServer } from "node:http";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { PHONE_MAX, openApp } from "./browser.mjs";

const args = process.argv.slice(2);
const distAt = args.indexOf("--dist");
const dist = distAt >= 0 ? resolve(args[distAt + 1]) : "";
const root = resolve(args.find((a, i) => !a.startsWith("--") && args[i - 1] !== "--dist") ?? "pill-router-only-ux-shots");
const out = join(root, "png");
mkdirSync(out, { recursive: true });

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, a) => JSON.parse(execFileSync(HUB, ["cmd", name, J(a), "--data", hub]).toString());
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

/** A stand-in pill-router: `/v1/capabilities` as pill-router 0.2 answers it. */
async function standIn() {
  const capabilities = {
    service: "pill-router",
    version: "0.2.0",
    auth: { data_plane_protected: false },
    grant_brokers: { antigravity: { available: false } },
    models: [
      { id: "gpt-6-sol", wires: ["openai_responses", "openai_chat"], recommended_harnesses: ["codex", "opencode", "pi"] },
      { id: "claude-opus-5-5", wires: ["anthropic"], recommended_harnesses: ["claude-code"] },
    ],
  };
  const server = createServer((req, res) => {
    res.writeHead(req.url === "/v1/capabilities" ? 200 : 404, { "content-type": "application/json" });
    res.end(req.url === "/v1/capabilities" ? J(capabilities) : "{}");
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  return { url: `http://127.0.0.1:${server.address().port}`, close: () => server.close() };
}

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
];
const MODES = ["ink", "paper"];

/**
 * What a shot measures in its scope: the text (no mid-dot or dash, no retired word), status dots, the targets a finger
 * can't hit (under 44px tall on a coarse pointer), and controls within 8px of the screen's edge.
 */
const MEASURE = (scope, coarse) => `(() => {
  const root = document.querySelector(${J(scope)}) ?? document.body;
  const text = root.innerText;
  const shown = (e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 && r.bottom > 0 && r.top < innerHeight && getComputedStyle(e).visibility !== 'hidden'; };
  const name = (e) => (e.getAttribute('aria-label') || e.textContent || e.tagName).trim().replace(/\\s+/g, ' ').slice(0, 48);
  // A control's own hidden native input (a switch's, a segment's) is no target: only what a finger sees.
  const targets = [...root.querySelectorAll('button, input:not([type=hidden]):not([type=radio]):not([type=checkbox]), a[href], [role=switch]')].filter(shown).filter((e) => { const r = e.getBoundingClientRect(); return r.width >= 4 && r.height >= 4 && getComputedStyle(e).opacity !== '0'; });
  // What a finger can hit: the control's box, or the hit area the app draws round a small mark (an info tip's \`::before\`, forms.css).
  const hit = (e) => { const b = getComputedStyle(e, '::before'); const h = b.content !== 'none' && b.position === 'absolute' ? parseFloat(b.height) || 0 : 0; return Math.max(h, e.getBoundingClientRect().height); };
  const small = ${coarse} ? targets.filter((e) => !e.matches('[role=switch], [data-slot=segmented-control-item]') && hit(e) < 43.5).map((e) => name(e) + '@' + Math.round(e.getBoundingClientRect().height * 10) / 10 + (e.tagName === 'INPUT' ? '(' + e.type + (e.id ? '#' + e.id : '') + ')' : '')) : [];
  // The app bar's Back is the shell's, the same on every page: said apart, never this change's.
  const near = targets.filter((e) => { const r = e.getBoundingClientRect(); return r.left < 8 || r.right > innerWidth - 8; });
  const edge = near.filter((e) => !e.closest('.u-bar')).map(name);
  const shellEdge = near.filter((e) => e.closest('.u-bar')).map(name);
  return {
    pointer: ['(any-hover: hover)', '(any-hover: none)', '(pointer: fine)', '(pointer: coarse)'].filter((q) => matchMedia(q).matches).join(' '),
    bad: (text.match(/[·—–]/g) ?? []).length,
    retired: (text.match(/\\b(Needs you|Sidebar page|Agent discussions|grant broker)\\b|\\bNodes?\\b/g) ?? []),
    dots: root.querySelectorAll('.dot').length,
    small,
    edge,
    shellEdge,
    routes: [...root.querySelectorAll('.pr-harnesses li, .pr-route li')].map((li) => li.dataset.harness),
    spellcheck: [...root.querySelectorAll('input[inputmode=url], input[type=password]')].filter((i) => i.getAttribute('spellcheck') !== 'false').map(name),
  };
})()`;

const taken = [];
const missed = [];
const notes = [];
const router = await standIn();

async function go(app, mode, hash, ready) {
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}#${hash}` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await app.until(ready, 30_000);
  await app.run(`document.fonts.ready.then(() => true)`);
}

async function shoot(app, tag, scope, coarse, into) {
  if (into) await app.run(`(() => { const e = ${into}; e?.scrollIntoView({ block: 'center' }); return !!e; })()`);
  await wait(450);
  const file = join(out, `${tag}.png`);
  await app.shot(file);
  taken.push(file);
  const m = await app.run(MEASURE(scope, coarse));
  notes.push({ shot: tag, ...m });
  if (m.bad) missed.push(`${tag}: ${m.bad} mid-dot or dash`);
  if (m.retired.length) missed.push(`${tag}: retired words ${J(m.retired)}`);
  if (m.dots) missed.push(`${tag}: ${m.dots} status dots`);
  if (m.small.length) missed.push(`${tag}: under 44px for a finger ${J(m.small)}`);
  if (m.edge.length) missed.push(`${tag}: within 8px of the edge ${J(m.edge)}`);
  if (m.spellcheck.length) missed.push(`${tag}: spellcheck not off ${J(m.spellcheck)}`);
}

const click = (sel) => `(() => { const e = ${sel}; e?.click(); return !!e; })()`;
const segItem = (row, words) => `[...document.querySelectorAll('.onb .onb-hr[data-harness=${row}] .onb-seg [data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === ${J(words)})`;

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, hover: !finger, dist, bare: true });
  const at = (shot, mode) => `${shot}-${view}-${width}x${height}${finger ? "-coarse" : ""}-${mode === "ink" ? "dark" : "light"}`;
  const run = async (shot, mode, fn) => {
    try {
      await fn(at(shot, mode));
    } catch (e) {
      missed.push(`${at(shot, mode)}: ${String(e.message ?? e).slice(0, 300)}`);
    }
  };
  try {
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const media = finger ? ["none", "coarse"] : ["hover", "fine"];
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: media[0] }, { name: "pointer", value: media[1] }, { name: "any-hover", value: media[0] }, { name: "any-pointer", value: media[1] }] });
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: width <= PHONE_MAX });
    // No account anywhere: Claude Code added with nothing to run it on, Pi installed.
    for (const a of rows(app.hub, "account")) cmd(app.hub, "account.remove", { account: a.name });
    for (const h of ["claude-code", "pi"]) {
      if (rows(app.hub, "harness").some((r) => r.name === h && r.state !== "available")) continue;
      const added = cmd(app.hub, "harness.add", { name: h, version: "latest" });
      if (!added.ok) missed.push(`${view}: harness.add ${h}: ${J(added).slice(0, 300)}`);
    }
    notes.push({ view, harnesses: rows(app.hub, "harness").map((r) => [r.name, r.state ?? null]) });
    await app.run(`(localStorage.setItem('pill.welcome-seen', '1'), true)`);

    // ---- not connected
    for (const mode of MODES) {
      await run("1a-onboarding-harnesses-router-form", mode, async (tag) => {
        await go(app, mode, "/onboarding/harnesses", `!!document.querySelector('.onb .onb-pr')`);
        await app.run(click(`document.querySelector('.onb .onb-pr [aria-label="Connect pill-router"]')`));
        await app.until(`!!document.querySelector('.onb .onb-pr form')`);
        await shoot(app, tag, ".onb", finger, `document.querySelector('#onb-h')`);
      });
      await run("1b-onboarding-harnessauth-seg-router", mode, async (tag) => {
        await go(app, mode, "/onboarding/harnesses", `!!document.querySelector('.onb .onb-hr[data-harness=claude-code]')`);
        if ((await app.run(`document.querySelector('.onb .onb-hr[data-harness=claude-code] .onb-hb')?.getAttribute('aria-expanded')`)) !== "true") await app.run(click(`document.querySelector('.onb .onb-hr[data-harness=claude-code] .onb-hb')`));
        await app.until(`!!${segItem("claude-code", "pill-router")}`, 10_000);
        await app.run(click(segItem("claude-code", "pill-router")));
        await app.until(`!!document.querySelector('.onb .onb-hr[data-harness=claude-code] form[aria-label="Connect pill-router"]')`, 10_000);
        await shoot(app, tag, ".onb", finger, `document.querySelector('.onb .onb-hr[data-harness=claude-code]')`);
      });
      await run("2-onboarding-agent", mode, async (tag) => {
        await go(app, mode, "/onboarding/agent", `!!document.querySelector('.onb .onb-prompt pre')`);
        await shoot(app, tag, ".onb", finger, `document.querySelector('.onb [data-check=harness]')`);
      });
      await run("3-home-getting-started", mode, async (tag) => {
        await go(app, mode, "/", `[...document.querySelectorAll('.gs .one, .one')].some((e) => e.textContent.trim() === 'Connect AI')`);
        await shoot(app, tag, ".gs", finger, `[...document.querySelectorAll('.one')].find((e) => e.textContent.trim() === 'Connect AI')`);
      });
      await run("4-settings-add-provider", mode, async (tag) => {
        await go(app, mode, "/settings/models/provider/add", `!!document.querySelector('.us-page .acx-router')`);
        await shoot(app, tag, ".us-page", finger);
      });
      await run("5-settings-router-connect", mode, async (tag) => {
        await go(app, mode, "/settings/models/provider/add/router", `!!document.querySelector('.us-page .pr-route li')`);
        await shoot(app, tag, ".us-page", finger);
      });
      // A sibling sheet of Models under a finger on the desktop frame (an API provider's): the coarse floor that
      // accounts.css gives Connect pill-router's fields reaches it too, and must sit as the kit's 36-in-44 there.
      if (view === "tablet")
        await run("7-settings-api-provider-sheet", mode, async (tag) => {
          await go(app, mode, "/settings/models/provider/add", `!!document.querySelector('.us-page .acx-preset .u-row')`);
          await app.run(click(`document.querySelector('.us-page .acx-preset .u-row')`));
          await app.until(`!!document.querySelector('.us-page .u-set-models .stf .fld input')`, 10_000);
          await shoot(app, tag, ".us-page", finger);
        });
    }

    // ---- connected: Claude Code still to set up, Pi on it with no API provider to take it off
    const done = cmd(app.hub, "pill_router.connect", { url: router.url });
    if (!done.ok) throw new Error(`pill_router.connect: ${J(done)}`);
    const piOn = cmd(app.hub, "harness.set_auth", { harness: "pi", mode: "pill_router" });
    notes.push({ view, piOn, routing: rows(app.hub, "workspace")[0]?.routing ?? null });
    for (let i = 0; i < 100 && !rows(app.hub, "workspace")[0]?.pill_router?.status; i++) await wait(100);
    for (const mode of MODES) {
      await run("6-settings-router-page", mode, async (tag) => {
        // By Models' own row (as a person goes), never a deep link raced by the workspace's first read.
        const prRow = `document.querySelector('.us-page ul[aria-label=Providers] > li:first-child .u-row')`;
        await go(app, mode, "/settings/models", `!!${prRow} && ${prRow}.querySelector('.u-set-v')?.textContent !== 'Not connected'`);
        await app.run(`${prRow}.click()`);
        await app.until(`!!document.querySelector('.us-page .pr-harnesses li [role=switch]')`, 20_000);
        await shoot(app, tag, ".us-page", finger, `document.querySelector('.us-page .pr-harnesses')`);
      });
      await run("1c-onboarding-harnesses-connected", mode, async (tag) => {
        await go(app, mode, "/onboarding/harnesses", `[...document.querySelectorAll('.onb .onb-pr button')].some((b) => /^Use for /.test(b.textContent.trim()))`);
        if ((await app.run(`document.querySelector('.onb .onb-hr[data-harness=claude-code] .onb-hb')?.getAttribute('aria-expanded')`)) !== "true") await app.run(click(`document.querySelector('.onb .onb-hr[data-harness=claude-code] .onb-hb')`));
        await app.until(`!!${segItem("claude-code", "pill-router")}`, 10_000);
        await shoot(app, tag, ".onb", finger, `document.querySelector('#onb-h')`);
      });
    }
  } catch (e) {
    missed.push(`${view}: ${String(e.stack ?? e).slice(0, 400)}`);
  } finally {
    await app.close();
  }
}
router.close();

writeFileSync(join(root, "notes.json"), J({ taken: taken.length, missed, notes }, null, 2));
console.log(`shots: ${taken.length} taken, ${missed.length} missed`);
for (const m of missed) console.log(`missed: ${m}`);
process.exit(taken.length && !missed.length ? 0 : 1);
