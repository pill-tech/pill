#!/usr/bin/env node
// The contact sheet of what agents keep in the vault (AVW-2; UI Quality Gate, layer 3), on the real app and a real hub
// that offers it, its entries stored by threads as agents store them (vault-agent-world.mjs): Settings' Vault and its
// filter, a login, a one-time code, a key and Home's login, a card's grants, a key by hand, and Restore asked, at Desktop
// (1440x900, mouse), Tablet (834x1194 and 1194x834, finger) and Phone (390x844, finger), Dark (ink) and Light (paper). Each page is
// taken as its screen shows it, and scrolled to its end where it is longer. Each frame is measured: no sideways scroll, no
// mid-dot, every control at least 44px under a finger, no name cut to a stub, no column off its line. Findings go to
// `audit.json` beside the shots.
//
//   CHROME=… node test/vault-agent-shots.mjs --out /tmp/avw2 [--frames desktop,tablet,landscape,phone] [--modes ink,paper]

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { HOVER_FLAGS } from "./browser.mjs";
import { J, PASSWORD, cmd, keySaved, openVault, press, setPassword, sleep } from "./vault-password-world.mjs";
import { agentVaultApp, backdate, stockAgents } from "./vault-agent-world.mjs";

const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const OUT = flag("out", "/tmp/avw2");
const FRAMES = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "landscape", width: 1194, height: 834, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
].filter((f) => flag("frames", "desktop,tablet,landscape,phone").split(",").includes(f.name));
const MODES = flag("modes", "ink,paper").split(",");
const FINGER = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];
mkdirSync(OUT, { recursive: true });

const MEASURE = `(() => {
  const out = [];
  if (document.documentElement.scrollWidth > innerWidth + 1) out.push("sideways scroll: " + document.documentElement.scrollWidth);
  const box = (el) => el.getBoundingClientRect();
  const shown = (el) => el.getClientRects().length > 0;
  const scope = [...document.querySelectorAll(".vt-area, .u-confirm")].filter(shown);
  if (!scope.length) out.push("nothing drawn");
  for (const el of scope) {
    if (el.innerText.includes("\\u00b7")) out.push("mid-dot in " + el.className);
    if (el.scrollWidth > el.clientWidth + 8) out.push("overflow inside " + el.className);
    if (matchMedia("(pointer: coarse)").matches)
      for (const c of el.querySelectorAll("button, select, input, a[href]")) {
        if (!shown(c) || c.matches(".u-switch, .u-switch *, [role=switch]")) continue;
        const r = box(c.parentElement.matches(".u-seg") ? c.parentElement : c);
        // A switch's own box, hidden under what is drawn of it.
        if (r.height < 2) continue;
        // A chip's reach over and under itself (inline-composer.css, .ech::after).
        const tall = c.matches(".ech") ? parseFloat(getComputedStyle(c, "::after").height) || r.height : r.height;
        if (tall < 43.5) out.push("under 44px: " + (c.getAttribute("aria-label") || c.textContent.trim().slice(0, 30) || c.className) + " " + Math.round(tall));
      }
    for (const c of el.querySelectorAll("button:not([role=tab]), .u-chip, .ech, select")) {
      if (!shown(c) || c.matches(".us-row, .us-table-b")) continue;
      // Settings paints 36 of a finger's 44, in a clear border of its own (settings2.css): the pill is what is painted.
      const s = getComputedStyle(c);
      const painted = box(c).height - (s.backgroundClip === "padding-box" ? parseFloat(s.borderTopWidth) + parseFloat(s.borderBottomWidth) : 0);
      if (parseFloat(s.borderTopLeftRadius) < painted / 2 - 1) out.push("not a pill: " + (c.className || c.tagName));
    }
  }
  for (const n of document.querySelectorAll(".vt-name-n, .vt-src-t, .vt-author-m, .vt-head-n, .vt-nc-t")) if (shown(n) && n.scrollWidth > n.clientWidth + 1) out.push("cut short: " + n.textContent.trim() + " in " + n.clientWidth);
  for (const t of document.querySelectorAll(".vt-table")) for (let i = 0; i < 9; i++) {
    const cells = [...t.querySelectorAll("tr > :nth-child(" + (i + 1) + ")")].filter((c) => shown(c) && !c.matches(".num, .end"));
    if (new Set(cells.map((c) => Math.round(box(c).left))).size > 1) out.push("a column off its line: " + i);
  }
  return [...new Set(out)];
})()`;

const audit = [];
let n = 0;
for (const finger of [false, true]) {
  const frames = FRAMES.filter((f) => f.finger === finger);
  if (!frames.length) continue;
  const app = await agentVaultApp({ password: true, width: frames[0].width, height: frames[0].height, webgl: true, chrome: finger ? FINGER : HOVER_FLAGS });
  try {
    await app.listen();
    const { names } = await stockAgents(app);
    backdate(app);
    cmd(app.hub, "secret.set_policy", { secret: names.card, home: { mode: "blanket", max_amount_minor: 25_000, currency: "USD" } });
    for (const f of frames) for (const mode of MODES) {
      const snap = async (name) => {
        await app.run("document.fonts.ready.then(() => true)");
        await sleep(450);
        // A sheet scales as it opens: measured, and taken, once what moves is at rest. Never waited on for long: one paused
        // or without an end says it is done never.
        await app.run("Promise.race([Promise.allSettled(document.getAnimations().map((a) => a.finished)), new Promise((r) => setTimeout(r, 1500))]).then(() => true)");
        const found = await app.run(MEASURE);
        const said = app.said.splice(0).filter((s) => s.level === "error").map((s) => s.text.slice(0, 300)).filter((e) => !/favicon|ResizeObserver|net::ERR/.test(e));
        const file = join(OUT, `${String(++n).padStart(2, "0")}-${f.name}-${mode === "ink" ? "dark" : "light"}-${name}.png`);
        const shot = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
        writeFileSync(file, Buffer.from(shot.data, "base64"));
        audit.push({ file, shot: name, frame: f.name, mode, findings: found, errors: said });
        console.log(`shot: ${file}${found.length ? `  FINDINGS: ${found.join("; ")}` : ""}${said.length ? `  ERRORS: ${said.join("; ")}` : ""}`);
      };
      /** The page's own scroller moved to `sel`, or to its end; whether it moved. */
      const down = (sel) => app.run(`(() => { const from = document.querySelector(".vt-area"); let s = from; while (s && !(s.scrollHeight > s.clientHeight + 4 && /auto|scroll/.test(getComputedStyle(s).overflowY))) s = s.parentElement; s ??= document.scrollingElement; const was = s.scrollTop; const to = ${sel ? `document.querySelector(${J(sel)})` : "null"}; if (to) to.scrollIntoView({ block: "start" }); else s.scrollTop = s.scrollHeight; return s.scrollTop > was + 4; })()`);
      const entry = async (name, ready) => {
        await openVault(app, name);
        await app.until(`document.querySelector('.vt-area .vt-nm')?.textContent === ${J(name)} && ${ready}`, 20_000);
        // The page before it may have been left scrolled.
        await app.run(`(() => { for (let s = document.querySelector(".vt-area"); s; s = s.parentElement) s.scrollTop = 0; return true; })()`);
      };
      await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: f.finger });
      if (f.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: mode === "paper" ? "light" : "dark" }] });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);

      await openVault(app);
      await app.until("document.querySelectorAll('.vt-table tbody tr, .vt-rows [data-secret]').length >= 10", 20_000);
      await snap("list");
      // The filter: its button is the bar's, or by the search in a narrow column.
      await app.run("([...document.querySelectorAll('.vt-filter-d, .vt-filter-b')].find((b) => b.getClientRects().length).click(), true)");
      await app.until("[...document.querySelectorAll('[role^=menuitem]')].some((x) => x.textContent.includes('Agent-created'))", 5_000);
      await snap("list-filter-menu");
      await app.run("([...document.querySelectorAll('[role^=menuitem]')].find((x) => x.textContent.includes('Agent-created')).click(), true)");
      await app.until("!!document.querySelector('.vt-on')", 5_000);
      await snap("list-agent-created");
      await app.run("(document.querySelector('.vt-on').click(), true)");

      const restoring = async (of) => {
        await app.run("(document.querySelector('[data-version=\"1\"] .vt-restore').click(), true)");
        await app.until("!!document.querySelector('.u-confirm .vt-re')", 5_000);
        await snap(`${of}-restore`);
        await app.run(press(".u-confirm", "Cancel"));
        await app.until("!document.querySelector('.u-confirm')", 5_000);
      };
      const threads = "document.querySelectorAll('.vt-by .ech').length";
      await entry(names.login, `${threads} === 2 && document.querySelectorAll('[data-version]').length === 2`);
      await snap("login");
      if (await down()) await snap("login-end");
      await restoring("login");
      await entry(names.code, `${threads} === 1 && document.querySelectorAll('[data-version]').length === 3`);
      await snap("code");
      if (await down()) await snap("code-end");
      await restoring("code");
      await entry(names.long, `${threads} === 2 && document.querySelectorAll('[data-version]').length === 1`);
      await snap("long-project");
      await entry(names.sealed, `${threads} === 1 && !!document.querySelector('[data-vault=access] [data-project]')`);
      await snap("sealed-login");
      await entry(names.key, `${threads} === 2 && document.querySelectorAll('[data-version]').length === 5`);
      await snap("key");
      if (await down()) await snap("key-end");
      await entry(names.home, `${threads} === 1`);
      await snap("home-login");
      await entry(names.card, "!!document.querySelector('[data-grant=home]')");
      await snap("card");
      if (await down("[data-vault=access]")) await snap("card-access");
      await entry(names.own, "!!document.querySelector('[data-vault=scope]')");
      await snap("key-by-hand");
      // With a Vault password on, what is always allowed waits.
      await setPassword(app);
      await keySaved(app);
      await entry(names.home, "!!document.querySelector('[data-grant=home] .vt-paused')");
      await snap("home-login-paused");
      if (await down("[data-vault=access]")) await snap("home-login-paused-access");
      cmd(app.hub, "vault.password_disable", { password: PASSWORD });
    }
  } finally {
    await app.close();
  }
}
writeFileSync(join(OUT, "audit.json"), JSON.stringify(audit, null, 1));
const bad = audit.filter((a) => a.findings.length || a.errors.length);
console.log(`${audit.length} shots, ${bad.length} with findings`);
if (bad.length) process.exitCode = 1;
