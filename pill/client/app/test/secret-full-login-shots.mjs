#!/usr/bin/env node
// A login that already has every website it can hold (32), replaced from its ask with one more, on the real app and a
// real hub (UI Quality Gate, layer 2): the hub refuses it, the bar says what to do and what was typed stays; the website
// emptied, the same Replace is taken. What was said goes as a field is edited, and is said again if refused again. On
// the ask's page it stands over the buttons, in their middle, answering in words too, and so does what a press with
// nothing typed still needs; in a card, under them. Over the ask's own page and its card in a thread, at Desktop
// (1440x900, mouse), Tablet (834x1194, finger) and Phone (390x844, finger), Dark (ink) and Light (paper), in English and
// both Chinese. Shots: `card` and `ask` (the refusal), `words` (sent with none), `why` (Replace with nothing typed).
// Findings go to `audit.json` beside the shots, and fail the run.
//
//   CHROME=… node test/secret-full-login-shots.mjs --out /tmp/full-login [--frames desk,tablet,phone] [--modes ink,paper] [--langs en,zh-CN,zh-TW]
//   (a release pill-hub, its `stand_in_node` example and a vite build; a Chinese font for the Chinese ones)

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { HOVER_FLAGS } from "./browser.mjs";
import { askOf } from "./asks-interactive-world.mjs";
import { J, cmd, goTo, openAsk, partOf, sleep, stock, type, vaultApp } from "./vault-password-world.mjs";

const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const OUT = flag("out", "/tmp/full-login");
const FRAMES = [
  { name: "desk", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
].filter((f) => flag("frames", "desk,tablet,phone").split(",").includes(f.name));
const MODES = flag("modes", "ink,paper").split(",");
const LANGS = flag("langs", "en,zh-CN,zh-TW").split(",");
const HTML = { en: "en", "zh-CN": "zh-Hans", "zh-TW": "zh-Hant" };
const SAID = {
  en: "SUPPLIER_LOGIN already has 32 websites, the most a login can hold. Leave the website blank, or remove one in Settings, Vault.",
  "zh-CN": "SUPPLIER_LOGIN 已有 32 个网站，达到单个登录项的上限。请将网站留空，或在设置的保险库中移除一个。",
  "zh-TW": "SUPPLIER_LOGIN 已有 32 個網站，達到單一登入資訊的上限。請將網站留空，或在設定的保險庫中移除一個。",
};
const WHY = {
  en: "Paste the new value to replace the saved one.",
  "zh-CN": "粘贴新值以替换已保存的值。",
  "zh-TW": "貼上新值以取代已儲存的值。",
};
const FINGER = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];
const NEW = { username: "billing@example.com", password: "a-new-login-0123", url: "https://one-more.example.com" };
const RS = ".um-secret-rs";
const CARD = "article.ask:has([data-part=l]:not([data-mode=sealed]))";
mkdirSync(OUT, { recursive: true });

const audit = [];
const stopped = [];
let n = 0;
for (const finger of [false, true]) {
  const frames = FRAMES.filter((f) => f.finger === finger);
  if (!frames.length) continue;
  const app = await vaultApp({ features: "vault_sync_ui,i18n_chinese", width: frames[0].width, height: frames[0].height, chrome: finger ? FINGER : HOVER_FLAGS });
  try {
    const { project, thread } = stock(app);
    const urls = Array.from({ length: 32 }, (_, i) => `https://site${i}.supplier.example`);
    const kept = cmd(app.hub, "secret.save", { name: "SUPPLIER_LOGIN", kind: "password", label: "Supplier portal", value: J({ username: "accounts@example.com", password: "hunter2-correct", urls }), replace: true });
    if (kept.ok === false) throw new Error(J(kept).slice(0, 400));
    for (const f of frames)
      for (const lang of LANGS)
        for (const mode of MODES) {
          const of = `${f.name}-${lang}-${mode === "ink" ? "dark" : "light"}`;
          /** What the bar in `scope` says is wrong (`why`: what a press still needs), on screen: null when nothing is. */
          const said = (scope, line = "err") => `([...document.querySelectorAll(${J(`${scope} .um-secret-${line}`)})].find((e) => e.getClientRects().length)?.textContent.trim() || null)`;
          /** What `shot` says as drawn in `scope`: its words, whole, on screen, in its place; and what was typed still in its fields. */
          const measure = (scope, shot) => app.run(`(() => {
            const out = [];
            if (document.documentElement.scrollWidth > innerWidth + 1) out.push("sideways scroll: " + document.documentElement.scrollWidth);
            const seen = (sel) => [...document.querySelectorAll(${J(`${scope} .um-secret-bar > `)} + sel)].find((x) => x.getClientRects().length);
            const shot = ${J(shot)};
            const e = seen(shot === "why" ? ".um-secret-why" : ".um-secret-err");
            if (!e) return [...out, "nothing is said"];
            const words = ${J({ card: SAID[lang], ask: SAID[lang], why: WHY[lang] })}[shot];
            if (words ? e.textContent.trim() !== words : !e.textContent.trim()) out.push("said: " + e.textContent.trim());
            const r = e.getBoundingClientRect();
            if (r.top < 0 || r.left < 0 || r.bottom > innerHeight + 1 || r.right > innerWidth + 1) out.push("off the screen: " + JSON.stringify(r));
            if (e.scrollWidth > e.clientWidth + 1) out.push("cut");
            const mark = e.querySelector("svg");
            if (shot === "why") {
              if (mark || seen(".um-secret-err")) out.push("said as a fault");
            } else if (!mark?.getClientRects().length || !mark.querySelector("use")?.getAttribute("href")?.endsWith("#i-fault")) out.push("no fault mark");
            else {
              // The mark stands on the first line, beside the words: every line of them starts on one edge, clear of it.
              const m = mark.getBoundingClientRect();
              const range = document.createRange();
              range.selectNodeContents(e.querySelector("span"));
              const lines = [...range.getClientRects()].filter((l) => l.width);
              if (m.top < lines[0].top - 1 || m.bottom > lines[0].bottom + 1) out.push("the mark is off the first line: " + JSON.stringify([m, lines[0]]));
              if (lines.some((l) => Math.abs(l.left - lines[0].left) > 1 || l.left < m.right)) out.push("its lines do not share an edge: " + JSON.stringify(lines));
            }
            const acts = seen(".um-secret-acts").getBoundingClientRect();
            const page = ${scope === ".akv"};
            if (page && Math.abs(r.left + r.right - acts.left - acts.right) > 3) out.push("not in the buttons' middle: " + JSON.stringify([r, acts]));
            if (!page && Math.abs(r.left - acts.left) > 1) out.push("not on the buttons' edge: " + JSON.stringify([r, acts]));
            if (page ? r.bottom > acts.top : r.top < acts.bottom) out.push("on the wrong side of the buttons: " + JSON.stringify([r, acts]));
            if (shot === "words") {
              const kept = seen(".um-secret-alw")?.getBoundingClientRect();
              if (!kept || r.top < kept.bottom) out.push("not under the field's own line: " + JSON.stringify([r, kept]));
            }
            if (!words || shot === "why") return out;
            for (const [key, value] of ${J(Object.entries(NEW))})
              if (document.querySelector(${J(scope)} + " [data-key=" + key + "] input")?.value !== value) out.push("not kept: " + key);
            return out;
          })()`);
          const save = async (name, scope) => {
            await app.run("document.fonts.ready.then(() => true)");
            await app.run(`(document.querySelector(${J(`${scope} .um-secret-bar`)})?.scrollIntoView({ block: "nearest" }), true)`);
            await sleep(450);
            const findings = await measure(scope, name);
            const file = join(OUT, `${String(++n).padStart(3, "0")}-${name}-${of}.png`);
            const shot = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
            writeFileSync(file, Buffer.from(shot.data, "base64"));
            audit.push({ file, shot: name, of, findings });
            console.log(`shot: ${file}${findings.length ? `  FINDINGS: ${findings.join("; ")}` : ""}`);
          };
          const replace = async (scope) => {
            await app.run(`(document.querySelector(${J(`${scope} .um-secret-bar .u-btn.pri`)}).click(), true)`);
            await app.until(`!!document.querySelector('${RS} .u-sheet-f')`, 10_000);
            await app.run(`(document.querySelector('${RS} .u-btn.danger').click(), true)`);
            await app.until(`!document.querySelector('${RS}')`, 10_000);
          };
          /** New value: the login's fields, with nothing typed. */
          const open = async (scope) => {
            await app.until(`!!document.querySelector(${J(`${scope} .um-secret[data-mode=saved] .um-secret-seg`)})`, 20_000);
            await app.run(`([...document.querySelectorAll(${J(`${scope} .um-secret-seg button, ${scope} .um-secret-seg [role=radio]`)})].at(-1).click(), true)`);
            await app.until(`!!document.querySelector(${J(`${scope} [data-key=url] input`)})?.getClientRects().length`, 10_000);
          };
          /** A login with one more website typed, and Replace, up to the hub's refusal. */
          const refused = async (scope) => {
            for (const [key, value] of Object.entries(NEW)) await app.run(type(`${scope} [data-key=${key}] input`, value));
            await sleep(50);
            const needs = await app.run(said(scope, "why"));
            if (needs) throw new Error(`still needed after it was typed: ${needs}`);
            await replace(scope);
            await app.until(`!!${said(scope)}`, 20_000);
          };
          /** The website typed over: what was said of the last one goes at once, before any press. */
          const website = async (scope, value) => {
            await app.run(type(`${scope} [data-key=url] input`, value));
            await sleep(50);
            const still = await app.run(said(scope));
            if (still) throw new Error(`still said after an edit: ${still}`);
          };
          try {
            cmd(app.hub, "member.set_ui_prefs", { locale: lang });
            const ask = askOf(cmd(app.hub, "ask.raise", { title: `Sign in to the supplier portal`, context: "The supplier posts its invoices on its own portal.", parts: [{ id: "l", kind: "secret", secret_kind: "password", name: "SUPPLIER_LOGIN", what: "The login for the supplier portal", service: "Supplier portal" }] }, thread))?.id;
            if (!ask) throw new Error("not asked");
            await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: f.finger });
            if (f.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
            await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: mode === "paper" ? "light" : "dark" }] });
            const u = new URL("/", `http://127.0.0.1:${app.port}`);
            u.searchParams.set("mode", mode);
            await app.send("Page.navigate", { url: u.href });
            await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && document.documentElement.lang === ${J(HTML[lang])} && !!document.querySelector('.col, .main')`, 30_000);
            await goTo(app, { project, screen: { kind: "thread", id: thread } });
            await open(CARD);
            await refused(CARD);
            await save("card", CARD);
            await openAsk(app, ask);
            // In words, sent with none: the same line, between the field and its button. Then back to the secret.
            const swap = `(document.querySelector('.akv .um-secret-bar .um-secret-lk').click(), true)`;
            await app.until("!!document.querySelector('.akv .um-secret-bar .um-secret-lk')", 20_000);
            await app.run(swap);
            await app.until("!!document.querySelector('.akv .um-secret-bar textarea')", 10_000);
            await app.run("(document.querySelector('.akv .um-secret-bar .u-btn.pri').click(), true)");
            await app.until(`!!${said(".akv")}`, 10_000);
            await save("words", ".akv");
            await app.run(swap);
            // Replace, with nothing typed: what it still needs, in the same place, gone once the login is typed.
            await open(".akv");
            await app.run("(document.querySelector('.akv .um-secret-bar .u-btn.pri').click(), true)");
            await app.until(`!!${said(".akv", "why")}`, 10_000);
            await save("why", ".akv");
            await refused(".akv");
            await save("ask", ".akv");
            if (partOf(app, ask)?.answer) throw new Error("a refused login answered the ask");
            // Another website is refused as the first was, and said again.
            await website(".akv", "https://another.example.com");
            await replace(".akv");
            await app.until(`${said(".akv")} === ${J(SAID[lang])}`, 20_000);
            // What it says to do works: the website emptied, the same login is taken.
            await website(".akv", "");
            await replace(".akv");
            await app.until("!!document.querySelector('.akv .um-secret[data-mode=sealed]')", 20_000);
            if (partOf(app, ask)?.answer?.value?.how_kept !== "replaced") throw new Error("the ask was not answered");
          } catch (e) {
            stopped.push(of);
            console.log(`STOPPED ${of}: ${e instanceof Error ? e.message : e}`);
            const shot = await app.send("Page.captureScreenshot", { format: "png" }).catch(() => null);
            if (shot) writeFileSync(join(OUT, `stopped-${of}.png`), Buffer.from(shot.data, "base64"));
          }
        }
  } finally {
    await app.close();
  }
}
writeFileSync(join(OUT, "audit.json"), JSON.stringify(audit, null, 1));
const bad = audit.filter((a) => a.findings.length);
console.log(`${audit.length} shots, ${bad.length} with findings, ${stopped.length} stopped${stopped.length ? `: ${stopped.join(", ")}` : ""}`);
if (stopped.length || bad.length || !audit.length) process.exitCode = 1;
