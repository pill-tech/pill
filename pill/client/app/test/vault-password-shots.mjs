#!/usr/bin/env node
// The Vault password's contact sheet on the real app (VP-2; UI Quality Gate, layer 2): a real hub that offers it, the
// real Settings, Inbox, thread and `/secret` page, at Desktop (1440x900, mouse), Tablet (834x1194, finger) and Phone
// (390x844, finger), Dark (ink) and Light (paper). Each frame is measured: no sideways scroll, no mid-dot, every control
// of it at least 44px under a finger. Findings go to `audit.json` beside the shots.
//
//   CHROME=… node test/vault-password-shots.mjs --out /tmp/vp2 [--frames desk,tablet,phone] [--modes ink,paper]

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { HOVER_FLAGS } from "./browser.mjs";
import { J, PASSWORD, askSpend, askUnlock, cmd, goTo, keySaved, linkFor, openAsk, openInbox, UNLOCKED, openLock, openVault, press, rows, setPassword, sleep, stock, type, vaultApp } from "./vault-password-world.mjs";

const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const OUT = flag("out", "/tmp/vp2");
const FRAMES = [
  { name: "desk", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
].filter((f) => flag("frames", "desk,tablet,phone").split(",").includes(f.name));
const MODES = flag("modes", "ink,paper").split(",");
const FINGER = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];
mkdirSync(OUT, { recursive: true });

const audit = [];
const failed = [];
/** One stretch of the walk: what stops it is said (and fails the run at its end), and the next goes on. */
const stretch = async (app, name, fn) => {
  try {
    await fn();
  } catch (e) {
    failed.push(name);
    console.log(`STOPPED ${name}: ${e instanceof Error ? e.message : e}`);
    const shot = await app.send("Page.captureScreenshot", { format: "png" }).catch(() => null);
    if (shot) writeFileSync(join(OUT, `stopped-${name}.png`), Buffer.from(shot.data, "base64"));
  }
};
const MEASURE = `(() => {
  const out = [];
  if (document.documentElement.scrollWidth > innerWidth + 1) out.push("sideways scroll: " + document.documentElement.scrollWidth);
  const scope = [...document.querySelectorAll(".vt-area, .vt-lk, .nip[data-kind=vault_unlock], [data-vault-card], .vf-page")];
  // A switch at a row's end reaches 6px past it for a finger (settings2.css): room to press, nothing drawn.
  for (const el of scope) {
    if (el.textContent.includes("\\u00b7")) out.push("mid-dot in " + el.className);
    // On an entry's page the bare mark at its head's end reaches 12 past it on a phone, of the page's own 16 (vault.css, .vt-head-a).
    const room = el.querySelector(".vt-head-a > .u-ib:last-child") ? 12 : 8;
    if (el.getClientRects().length && el.scrollWidth > el.clientWidth + room) out.push("overflow inside " + el.className + ": " + (el.scrollWidth - el.clientWidth));
    for (let p = el; p; p = p.parentElement) if (/auto|scroll/.test(getComputedStyle(p).overflowX) && p.scrollWidth > p.clientWidth + 1) out.push("scrolls sideways: " + p.className);
    if (matchMedia("(pointer: coarse)").matches)
      for (const c of el.querySelectorAll(".vpf button, .vpf input, .vt-lock button, .nip-acts > .u-btn, .vf-acts > .u-btn, .vpf-ck, .vpf-copy")) {
        const r = c.getBoundingClientRect();
        if (r.width && r.height < 43.5 && !c.matches(".u-switch")) out.push("under 44px: " + (c.getAttribute("aria-label") || c.textContent.trim() || c.id) + " " + Math.round(r.height));
      }
  }
  const box = (el) => el.getBoundingClientRect();
  const shown = (sel) => [...document.querySelectorAll(sel)].filter((el) => el.getClientRects().length);
  // A waiting primary is one flat tint; the link's card has no outline; its chips share a line; a key's lines are even.
  for (const b of shown(".vpf-pri[aria-disabled=true]")) if (getComputedStyle(b).opacity !== "1") out.push("dimmed whole: " + b.textContent.trim());
  for (const c of shown(".vf-page[data-vault] .vf-card")) if (getComputedStyle(c).boxShadow !== "none") out.push("outlined card");
  for (const g of shown(".vf-item-c")) if (new Set([...g.children].map((x) => Math.round(box(x).top))).size > 1) out.push("chips on two lines");
  for (const k of shown(".vpf-key-c")) {
    const lines = Object.values(Object.groupBy([...k.children], (x) => Math.round(box(x).top))).map((l) => l.length);
    if (!["7,7", "5,5,4"].includes(lines.join())) out.push("key lines " + lines);
    if (k.scrollWidth > k.clientWidth) out.push("key cut");
  }
  // What is pressed never lies over another press.
  for (const a of shown(".vpf-alt")) for (const b of shown(".vpf-box, .u-sheet-x")) {
    const [x, y] = [box(a), box(b)];
    if (Math.min(x.right, y.right) - Math.max(x.left, y.left) > 1 && Math.min(x.bottom, y.bottom) - Math.max(x.top, y.top) > 1) out.push("over " + b.className);
  }
  return [...new Set(out)];
})()`;

let n = 0;
for (const finger of [false, true]) {
  const frames = FRAMES.filter((f) => f.finger === finger);
  if (!frames.length) continue;
  const app = await vaultApp({ width: frames[0].width, height: frames[0].height, webgl: true, chrome: finger ? FINGER : HOVER_FLAGS });
  try {
    await app.listen();
    const { project, thread } = stock(app);
    const save = async (name, f, mode, take = app) => {
      await take.run("document.fonts.ready.then(() => true)");
      await sleep(450);
      const found = await take.run(MEASURE);
      const said = app.said.splice(0).filter((s) => s.level === "error").map((s) => s.text.slice(0, 300)).filter((e) => !/favicon|ResizeObserver|net::ERR/.test(e));
      const file = join(OUT, `${String(++n).padStart(2, "0")}-${name}-${f.name}-${mode === "ink" ? "dark" : "light"}.png`);
      const shot = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
      writeFileSync(file, Buffer.from(shot.data, "base64"));
      audit.push({ file, shot: name, frame: f.name, mode, findings: found, errors: said });
      console.log(`shot: ${file}${found.length ? `  FINDINGS: ${found.join("; ")}` : ""}${said.length ? `  ERRORS: ${said.join("; ")}` : ""}`);
    };
    const at = async (f, mode, path = "/") => {
      await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: f.finger });
      if (f.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: mode === "paper" ? "light" : "dark" }] });
      // `/secret` reads its fragment as it loads: the page is left first, so a new link is never a move within it.
      if (path !== "/") await app.send("Page.navigate", { url: "about:blank" });
      const u = new URL(path, `http://127.0.0.1:${app.port}`);
      u.searchParams.set("mode", mode);
      await app.send("Page.navigate", { url: u.href });
    };
    const ready = (mode) => app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);
    const type_ = (sel, words) => app.run(type(sel, words));

    const lockOn = () => rows(app.hub, "workspace")[0].vault_lock?.enabled === true;
    for (const f of frames) for (const mode of MODES) {
      const of = `${f.name}-${mode === "ink" ? "dark" : "light"}`;
      if (lockOn()) cmd(app.hub, "vault.password_disable", { password: PASSWORD });
      await stretch(app, `settings-${of}`, async () => {
      // With none set: the row, the sheet, the recovery key.
      await at(f, mode);
      await ready(mode);
      await openVault(app);
      await app.until("!!document.querySelector('.vt-r')", 20_000);
      await openLock(app, false);
      await save("settings-off", f, mode);
      await app.run(press(".vt-lock", "Set password"));
      await app.until("!!document.querySelector('#vt-lk-np-new')");
      await type_("#vt-lk-np-new", PASSWORD);
      await type_("#vt-lk-np-again", "a long vault passwor");
      await app.run("(document.activeElement.blur(), true)");
      await save("sheet-set", f, mode);
      await app.run(press(".vt-lk", "Cancel"));
      await app.until("!document.querySelector('.vt-lk .vpf-in')");
      await setPassword(app);
      await save("sheet-recovery-key", f, mode);
      await app.run("(document.querySelector('#vt-lk-key-saved').click(), true)");
      await save("sheet-recovery-key-saved", f, mode);
      await app.run("(document.querySelector('#vt-lk-key-saved').click(), true)");
      await keySaved(app);
      // On, and unlocked.
      await app.until(`${UNLOCKED} && !!document.querySelector('.vt-r')`, 20_000);
      await save("list-unlocked", f, mode);
      await openLock(app, true);
      await save("settings-unlocked", f, mode);
      await app.run(press(".vt-lock", "Change"));
      await app.until("!!document.querySelector('#vt-lk-pw')");
      await app.run("(document.querySelector('.vt-lk .u-switch').click(), true)");
      await save("sheet-change", f, mode);
      await app.run(press(".vt-lk", "Cancel"));
      await app.until("!document.querySelector('.vt-lk .vpf-in')");
      await openLock(app, true);
      await app.run(press(".vt-lock", "Turn off"));
      await app.until("!!document.querySelector('#vt-lk-pw')");
      await save("sheet-turn-off", f, mode);
      await app.run(press(".vt-lk", "Cancel"));
      await app.until("!document.querySelector('.vt-lk .vpf-in')");
      await openVault(app, "TRAVEL_CARD");
      await app.until("!!document.querySelector('.vt-paused')", 20_000);
      await app.run("(document.querySelector('[data-vault=access]').scrollIntoView({ block: 'center' }), true)");
      await save("access-paused", f, mode);
      // The gate, and a wrong password on it.
      await openVault(app);
      await app.run("(document.querySelector('.vt-lock-b').click(), true)");
      await app.until("!!document.querySelector('[data-vault=gate]')");
      await save("gate", f, mode);
      await type_("[data-vault=gate] .vpf-in", "not the password");
      await save("gate-typed", f, mode);
      await app.run(press("[data-vault=gate]", "Unlock"));
      await app.until("document.querySelector('[data-vault=gate] .vpf-why')?.innerText.includes('Wrong')", 20_000);
      await save("gate-wrong", f, mode);

      });

      // The asks: Inbox's page, open and settled, and the thread's card.
      if (!lockOn()) cmd(app.hub, "vault.password_enable", { password: PASSWORD });
      const tag = ` (${f.name}, ${mode === "ink" ? "dark" : "light"})`;
      const unlock = askUnlock(app, thread, `Download the supplier invoices${tag}`);
      const spend = askSpend(app, thread, `Renew the hosting${tag}`);
      await stretch(app, `asks-${of}`, async () => {
      await at(f, mode);
      await ready(mode);
      await openAsk(app, unlock);
      await app.until("!!document.querySelector('.akv .vpf-in')", 20_000);
      await type_(".akv .vpf-in", PASSWORD);
      await save("inbox-unlock", f, mode);
      await openAsk(app, spend);
      await save("inbox-spend", f, mode);
      await goTo(app, { project, screen: { kind: "thread", id: thread } });
      await app.until("document.querySelectorAll('article.ask .vpf-in').length > 0", 20_000);
      await app.run("([...document.querySelectorAll('article.ask')].at(-1).scrollIntoView({ block: 'center' }), true)");
      await save("thread-cards", f, mode);
      await openInbox(app);
      await app.until(`!!document.querySelector('[data-ask-id="${unlock}"], li.mbi-ask')`, 20_000);
      await app.run(`(document.querySelector('[data-ask-id="${unlock}"]')?.scrollIntoView({ block: 'center' }), true)`);
      await save("inbox-rows", f, mode);

      });

      // The links: an unlock (open, a wrong password, done), a purchase, a denial.
      await stretch(app, `links-${of}`, async () => {
      const link = linkFor(app, { mode: "vault_unlock", ask: unlock, part: "u" }, thread);
      await at(f, mode, link);
      await app.until("!!document.querySelector('.vf-card .vpf-in')", 20_000);
      await save("link-unlock", f, mode);
      await type_(".vf-card .vpf-in", "not it at all");
      await sleep(50);
      await app.run(press(".vf-card", "Unlock & Allow"));
      await app.until("document.querySelector('.vf-card .vpf-why')?.innerText.includes('left')", 40_000);
      await save("link-unlock-wrong", f, mode);
      await type_(".vf-card .vpf-in", PASSWORD);
      // The band names the hub, and says the line is sealed, for a link through a relay alone, and these go straight to
      // the hub: both chips are stood in, as the form draws them (SecretForm.tsx, `.vf-band-c`).
      await app.run(`((c) => {
        c.querySelector(".vf-self").innerHTML = '<span class="vf-hub" title="k7m2qx9d">Hub <code>k7m2qx9d</code></span>';
        c.insertAdjacentHTML("beforeend", '<span class="u-chip"><svg class="u-ic" aria-hidden="true"><use href="#i-shield"/></svg>End-to-end encrypted</span>');
        return true;
      })(document.querySelector(".vf-band-c"))`);
      await save("link-unlock-typed", f, mode);
      await app.run(press(".vf-card", "Unlock & Allow"));
      await app.until("document.querySelector('.vf-card')?.dataset.state === 'done'", 40_000);
      await save("link-unlock-done", f, mode);
      await at(f, mode, linkFor(app, { mode: "vault_unlock", ask: spend, part: "s" }, thread));
      await app.until("!!document.querySelector('.vf-card .vpf-in')", 20_000);
      await save("link-spend", f, mode);
      await app.run(press(".vf-card", "Deny"));
      await app.until("document.querySelector('.vf-card')?.dataset.state === 'done'", 20_000);
      await save("link-denied", f, mode);

      // Settled in Inbox.
      await at(f, mode);
      await ready(mode);
      await openAsk(app, unlock);
      await app.until("document.querySelector('.akv [data-kind=vault_unlock]')?.dataset.state === 'allowed'", 20_000);
      await save("inbox-unlock-allowed", f, mode);
      });

      // Off again, and set up from a link.
      if (lockOn()) cmd(app.hub, "vault.password_disable", { password: PASSWORD });
      await stretch(app, `setup-${of}`, async () => {
      await at(f, mode, linkFor(app, { mode: "vault_password_setup" }));
      await app.until("!!document.querySelector('#vf-np-new')", 20_000);
      await save("link-setup", f, mode);
      await type_("#vf-np-new", PASSWORD);
      await type_("#vf-np-again", PASSWORD);
      await sleep(50);
      await app.run(press(".vf-card", "Enable Vault password"));
      await app.until("!!document.querySelector('.vpf-key-c')", 30_000);
      await save("link-setup-key", f, mode);
      await app.run("(document.querySelector('#vf-rk-saved').click(), true)");
      await sleep(50);
      await app.run(press(".vf-card", "Done"));
      await app.until("document.querySelector('.vf-card')?.dataset.state === 'done'");
      await save("link-setup-done", f, mode);
      });
    }
  } finally {
    await app.close();
  }
}
writeFileSync(join(OUT, "audit.json"), JSON.stringify(audit, null, 1));
const bad = audit.filter((a) => a.findings.length || a.errors.length);
console.log(`${audit.length} shots, ${bad.length} with findings, ${failed.length} stretches stopped${failed.length ? `: ${failed.join(", ")}` : ""}`);
if (failed.length) process.exitCode = 1;
