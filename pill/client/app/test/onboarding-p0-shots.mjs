// Pictures of the guide's harness set-up in its narrow panes (itm_01MAHXHE7ZKSFR43C9MB1BB2S7), each checked as it is
// taken: a machine with no harness (Claude Code and Codex suggested, pill-router folded under Advanced), Advanced open
// (its row, its form, connected), and every state of a harness's way in on both steps that show one: an account idle,
// a browser sign-in waiting (Claude Code's code, Codex's address), its token form open, a device code waiting, a
// sign-in that failed, an account signed in, the provider list, a preset's form and a custom one's. Desktop 1440x900
// with a mouse, tablet 834x1194 and phone 390x844 with a finger, Ink and Paper.
//
// What each is held to: nothing scrolls sideways; every part of an open panel ends inside its card and the screen; no
// field under 200 wide, nor one with no fill of its own; no word cut; under a finger every target 44.
//
// A bare demo hub of its own (demo/run.mjs). Claude Code's and Codex's sign-ins are the hub's own (their address is
// made here; nothing is opened or finished). OpenCode's is stood in on the page (account-layer.mjs): its device code
// comes from its provider. The demo's node answers no look for harnesses, so that read is answered on the page: none.
//
// CHROME=… node test/onboarding-p0-shots.mjs <folder> [--dist <built app>] [--before]
// Writes <folder>/*.png and manifest.json; exits 1 when a check failed. --before: the way-in states alone, of an app
// built before this change, their checks said and never failing.

import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { execFileSync } from "node:child_process";
import { createServer } from "node:http";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { LAYER, signedOpenCode } from "./account-layer.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const wait = (ms = 400) => new Promise((r) => setTimeout(r, ms));
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
const arg = (name) => (process.argv.includes(name) ? process.argv[process.argv.indexOf(name) + 1] : "");
const BEFORE = process.argv.includes("--before");
const out = resolve(process.argv[2] ?? "shots");
mkdirSync(out, { recursive: true });

const VIEWPORTS = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
const MODES = [["dark", "ink"], ["light", "paper"]];

const router = await new Promise((done) => {
  const caps = { service: "pill-router", version: "0.2.0", auth: { data_plane_protected: false }, grant_brokers: { antigravity: { available: false } }, models: [{ id: "gpt-6-sol", wires: ["openai_responses", "openai_chat"], recommended_harnesses: ["codex"] }] };
  const server = createServer((req, res) => {
    res.writeHead(req.url === "/v1/capabilities" ? 200 : 404, { "content-type": "application/json" });
    res.end(req.url === "/v1/capabilities" ? J(caps) : "{}");
  });
  server.listen(0, "127.0.0.1", () => done({ url: `http://127.0.0.1:${server.address().port}`, close: () => server.close() }));
});

/** What does not fit in the open panels (or, with none open, in the step's pane), each with where it stands. */
const FIT = (finger) => `(() => {
  const bad = [];
  const px = (n) => Math.round(n * 10) / 10;
  const say = (e) => (e.tagName.toLowerCase() + '.' + String(e.getAttribute('class') ?? '').trim().split(/\\s+/).join('.')).slice(0, 60) + ' ' + JSON.stringify((e.value || e.placeholder || e.textContent || '').trim().slice(0, 32));
  if (document.documentElement.scrollWidth > innerWidth) bad.push('the page scrolls sideways: ' + document.documentElement.scrollWidth);
  const scroller = document.querySelector('.onbw');
  if (scroller && scroller.scrollWidth > scroller.clientWidth) bad.push('the guide scrolls sideways: ' + scroller.scrollWidth);
  const open = [...document.querySelectorAll('.onb .onb-hr.open, .onb .onb-ck .sub.onb-hx')];
  for (const box of open.length ? open : document.querySelectorAll('.onb .onb-body')) {
    const c = box.getBoundingClientRect();
    for (const e of box.querySelectorAll('*')) {
      if (e.closest('svg') && e.tagName !== 'svg') continue;
      if (e.closest('.sr, .tip, option') || !e.checkVisibility({ visibilityProperty: true })) continue;
      const r = e.getBoundingClientRect();
      if (r.width < 1 || r.height < 1) continue;
      const cs = getComputedStyle(e);
      if (cs.position === 'absolute' && cs.clipPath !== 'none') continue;
      if (r.right > innerWidth + 0.5 || r.right > c.right + 1 || r.left < c.left - 1) bad.push(say(e) + ' past its card: ' + px(r.left) + ' to ' + px(r.right) + ' in ' + px(c.left) + ' to ' + px(c.right));
      const field = e.matches('input:not([type=checkbox]), textarea');
      if (field && r.width < 200) bad.push(say(e) + ' only ' + px(r.width) + ' wide');
      if (e.matches('.fld, .btn.ton, .acx-code') && open.length && (cs.backgroundColor === getComputedStyle(box).backgroundColor || cs.backgroundColor === 'rgba(0, 0, 0, 0)')) bad.push(say(e) + ' has no fill on its card');
      if (e.matches('.stf select')) {
        const f = box.querySelector('.stf .fld');
        if (f && getComputedStyle(f).paddingLeft !== cs.paddingLeft) bad.push(say(e) + ' starts its words ' + cs.paddingLeft + ' in, the fields beside it ' + getComputedStyle(f).paddingLeft);
        if (f && getComputedStyle(f).backgroundColor !== cs.backgroundColor) bad.push(say(e) + ' is not the tone of the fields beside it');
      }
      if (e.matches('.chip') && cs.paddingLeft !== cs.paddingRight) bad.push(say(e) + ' sits off centre');
      if (e.matches('.stfr') && !e.querySelector(':scope > .stfv')?.getBoundingClientRect().height) bad.push(say(e) + ' a name over nothing: ' + e.outerHTML.slice(0, 900));
      if (!field && cs.overflowX === 'hidden' && e.scrollWidth > e.clientWidth + 1 && e.textContent.trim()) bad.push(say(e) + ' cut');
      if (${finger} && e.matches('button, a[href], input:not([type=checkbox]), select, summary') && !e.closest('[data-slot=segmented-control], .onb-seg') && (e.matches('[role=switch]') ? (e.closest('label, li') ?? e).getBoundingClientRect().height : r.height) < 43.5 && !e.matches('.inf')) bad.push(say(e) + ' only ' + px(r.height) + ' high');
    }
  }
  return [...new Set(bad)];
})()`;
const BAD_COPY = /[·—–]/;

const manifest = [];
const failures = [];
const app = await openApp({ bare: true, width: 1440, height: 900, hover: true, dist: arg("--dist") });
try {
  await app.until(`typeof __pill !== 'undefined'`, 30_000);
  const added = () => rows(app.hub, "harness").filter((h) => h.state !== "available").map((h) => h.name);
  const only = async (...names) => {
    for (const h of added()) if (!names.includes(h)) cmd(app.hub, "harness.remove", { harness: h });
    for (const n of names) if (!added().includes(n)) cmd(app.hub, "harness.add", { name: n, version: "1" });
  };
  const noAccounts = () => rows(app.hub, "account").forEach((a) => cmd(app.hub, "account.remove", { account: a.name }));
  const row = (h) => `document.querySelector('.onb .onb-hr[data-harness=${J(h)}]')`;
  const agent = `document.querySelector('.onb .onb-ck [data-check=harness] .sub.onb-hx')`;
  const btn = (within, words) => `[...(${within})?.querySelectorAll('button, a, summary, .u-row') ?? []].find((b) => b.textContent.trim() === ${J(words)} || (b.matches('.u-row') && b.querySelector('.u-row-n')?.textContent.trim() === ${J(words)}))`;
  const press = async (within, words, ready) => {
    await app.until(`!!${btn(within, words)}`, 15_000);
    await app.run(`${btn(within, words)}.click(); true`);
    await app.until(ready, 20_000);
  };
  let loads = 0;

  for (const vp of VIEWPORTS)
    for (const [theme, mode] of MODES) {
      const tag = `${vp.name}-${theme}`;
      const fresh = async (step, ready) => {
        await app.send("Emulation.setDeviceMetricsOverride", { width: vp.width, height: vp.height, deviceScaleFactor: 2, mobile: vp.width <= 600 });
        await app.send("Emulation.setTouchEmulationEnabled", vp.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}&load=${++loads}#/` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === '${mode}'`, 30_000);
        await app.send("Emulation.setEmulatedMedia", { features: vp.finger ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [{ name: "hover", value: "hover" }, { name: "pointer", value: "fine" }] });
        await app.run(LAYER);
        await app.run(`(() => { __pill.onboarding.close(); const p = __pill.the(); const read = p.read.bind(p); p.read = (name, args) => (name === 'memory.detect' ? Promise.resolve({ machines: [{ node: 'n', name: 'This Mac', connected: true, harnesses: [] }] }) : read(name, args)); return true; })()`);
        await app.until(`!document.querySelector('.onb')`, 10_000);
        await app.run(`__pill.onboarding.open(${J(step)}); true`);
        await app.until(ready, 20_000);
        await wait(900);
      };
      /** One state: its picture (two where the panel runs past the screen), and what does not fit in it. */
      const shoot = async (state, at) => {
        await app.run(`document.activeElement?.blur?.(); true`);
        const files = [];
        for (let i = 1; i <= 3; i++) {
          const more = await app.run(`(() => { const s = document.querySelector('.onbw'); const e = ${at || "null"}; if (!e) { s.scrollTop = ${i - 1} * (s.clientHeight - 120); return ${i} < 2 && s.scrollHeight > s.clientHeight * 1.4 && innerWidth < 700; } const r = e.getBoundingClientRect(); const top = r.top + s.scrollTop; const pad = innerWidth < 700 ? 72 : 120; if (${i} === 1) { if (r.bottom > s.clientHeight - 24 || r.top < 0) s.scrollTop = top - pad; } else s.scrollTop += s.clientHeight - 160; return e.getBoundingClientRect().bottom > s.clientHeight + 8; })()`);
          await wait(300);
          const file = `${state}-${tag}${i > 1 ? `-${i}` : ""}.png`;
          await app.shot(join(out, file));
          files.push(file);
          if (!more) break;
        }
        const failed = await app.run(FIT(vp.finger));
        if (BAD_COPY.test(await app.run(`document.querySelector('.onb').innerText`))) failed.push("a mid-dot or dash in the guide");
        manifest.push({ state, viewport: `${vp.width}x${vp.height}`, theme, files, failed });
        if (!BEFORE) for (const w of failed) failures.push(`${state} [${tag}]: ${w}`);
        console.log(`${failed.length ? "FAIL" : "ok  "} ${state} [${tag}]${failed.length ? `:\n       ${failed.join("\n       ")}` : ""}`);
      };
      const harnesses = (h) => `document.querySelector('.onb .onb-stage')?.dataset.step === 'harnesses' && !!${row(h)}`;
      const open = async (h) => {
        await fresh("harnesses", harnesses(h));
        await app.run(`(() => { const r = ${row(h)}; if (!r.classList.contains('open')) r.querySelector('.onb-hb').click(); return true; })()`);
        await app.until(`!!${row(h)}.querySelector('.onb-seg')`, 10_000);
        await wait(400);
      };

      if (!BEFORE) {
        // A machine with nothing on it: the two suggested, the rest and pill-router folded.
        noAccounts();
        await only();
        await fresh("harnesses", `[...document.querySelectorAll('.onb .onb-lab')].some((l) => l.textContent.trim() === 'Suggested')`);
        await shoot("01-fresh");
        await app.run(`document.querySelector('.onb .onb-adv button').click(); true`);
        await app.until(`document.querySelector('.onb .onb-pr')?.checkVisibility()`, 5_000);
        await wait(400);
        await shoot("02-advanced", `document.querySelector('.onb .onb-adv')`);
        await app.run(`document.querySelector('.onb .onb-pr [aria-label="Connect pill-router"]').click(); true`);
        await app.until(`!!document.querySelector('.onb .onb-pr .onb-prf')`, 5_000);
        await shoot("03-advanced-connect", `document.querySelector('.onb .onb-adv')`);
      }

      await only("claude-code", "codex", "opencode");
      noAccounts();
      const waiting = (within) => `!!(${within})?.querySelector('.acx-open')`;
      // Claude Code: its account idle, then its browser sign-in, then the token form under it.
      await open("claude-code");
      await shoot("04-claude-account", row("claude-code"));
      await press(row("claude-code"), "Sign in", waiting(row("claude-code")));
      await wait(400);
      await shoot("05-claude-browser", row("claude-code"));
      // The Agent step with the same sign-in waiting.
      await app.run(`__pill.onboarding.open('agent'); true`);
      await app.until(waiting(agent), 20_000);
      await wait(700);
      await shoot("06-agent-claude-browser", `document.querySelector('.onb .onb-ck')`);
      await press(agent, "Use a token or auth file", `!!${agent}.querySelector('details.psx[open] .stfr')`);
      await shoot("07-agent-claude-token", agent);
      await app.run(`__pill.onboarding.open('harnesses'); true`);
      await app.until(harnesses("claude-code"), 20_000);
      await wait(400);
      await app.run(`(() => { const r = ${row("claude-code")}; if (!r.classList.contains('open')) r.querySelector('.onb-hb').click(); return true; })()`);
      await app.until(waiting(row("claude-code")), 10_000);
      await press(row("claude-code"), "Use a token or auth file", `!!${row("claude-code")}.querySelector('details.psx[open] .stfr')`);
      await shoot("08-claude-token", row("claude-code"));

      // Codex: the address its sign-in lands on.
      noAccounts();
      await open("codex");
      await press(row("codex"), "Sign in", waiting(row("codex")));
      await wait(400);
      await shoot("09-codex-browser", row("codex"));

      // An API provider: none yet, the list, a preset's form, a custom one's with its capabilities.
      noAccounts();
      await open("codex");
      await press(row("codex"), "API provider", `!!${row("codex")}.querySelector('.hx-api')`);
      await shoot("10-provider-none", row("codex"));
      await press(row("codex"), "Add a provider", `!!${row("codex")}.querySelector('.acx-add .acx-preset')`);
      await shoot("11-provider-list", row("codex"));
      await press(row("codex"), "OpenRouter", `!!${row("codex")}.querySelector('.acx-add form.stf')`);
      await shoot("12-provider-preset", row("codex"));
      await app.run(`${btn(row("codex"), "Cancel")}.click(); true`);
      await app.until(`!!${btn(row("codex"), "Add a provider")}`, 5_000);
      await press(row("codex"), "Add a provider", `!!${row("codex")}.querySelector('.acx-add .acx-preset')`);
      await press(row("codex"), "Custom", `!!${row("codex")}.querySelector('.acx-add form.stf')`);
      await press(row("codex"), "Capabilities", `!!${row("codex")}.querySelector('details.acx-capsx[open]')`);
      await shoot("13-provider-custom", row("codex"));
      await fresh("agent", `!!${agent}?.querySelector('.onb-seg')`);
      await press(agent, "API provider", `!!${agent}.querySelector('.hx-api')`);
      await press(agent, "Add a provider", `!!${agent}.querySelector('.acx-add .acx-preset')`);
      await press(agent, "OpenRouter", `!!${agent}.querySelector('.acx-add form.stf')`);
      await shoot("14-agent-provider-preset", agent);

      // OpenCode: a device code waiting, the sign-in failed, then signed in.
      await open("opencode");
      await press(row("opencode"), "Sign in", `!!${row("opencode")}.querySelector('.acx-code')`);
      await shoot("15-opencode-device", row("opencode"));
      await app.run(`window.__shot.signIn("opencode", "failed", "The code expired before it was entered"); true`);
      await app.until(`!${row("opencode")}.querySelector('.acx-code')`, 5_000);
      await wait(300);
      await shoot("16-opencode-failed", row("opencode"));
      await app.run(`(window.__shot.clearSignIns("opencode"), window.__shot.account("opencode", ${J(signedOpenCode(true))}), true)`);
      await app.until(`!!${btn(row("opencode"), "Sign in again")}`, 5_000);
      await shoot("17-opencode-signed-in", row("opencode"));

      // pill-router connected: said on the fold, and a way in of each harness again.
      if (!BEFORE) {
        await open("codex");
        await app.run(`__pill.the().send("pill_router.connect", { url: ${J(router.url)} }).answer.then((a) => a.ok !== false)`);
        await app.until(`document.querySelector('.onb .onb-adv .onb-tag')?.textContent === 'pill-router connected' && ${row("codex")}.querySelectorAll('.onb-seg [data-slot=segmented-control-item]').length === 3`, 20_000);
        await wait(400);
        await shoot("18-router-connected");
        await app.run(`document.querySelector('.onb .onb-adv button').click(); true`);
        await app.until(`document.querySelector('.onb .onb-pr')?.checkVisibility()`, 5_000);
        await wait(300);
        await shoot("19-router-connected-advanced", `document.querySelector('.onb .onb-adv')`);
        await app.run(`__pill.the().send("pill_router.disconnect", {}).answer.then(() => true)`);
        await app.until(`!document.querySelector('.onb .onb-adv .onb-tag')`, 20_000);
      }
    }
} finally {
  await app.close();
  router.close();
}
writeFileSync(join(out, "manifest.json"), J(manifest, null, 2));
console.log(`${manifest.length} states, ${manifest.reduce((n, m) => n + m.files.length, 0)} pictures, ${failures.length} failures`);
for (const f of failures) console.log(`FAIL ${f}`);
process.exit(failures.length ? 1 : 0);
