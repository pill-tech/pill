#!/usr/bin/env node
// A card saved on file, its contact sheet on the real app (UI Quality Gate, layer 2): a real hub that offers it, the real
// Inbox, thread and `/secret` page, at Desktop (1440x900, mouse), Tablet (834x1194, finger) and Phone (390x844, finger),
// Dark (ink) and Light (paper). With no Vault password and with one: the ask's page, the card in its thread, Inbox's row,
// saving allowed, denied, and the link's form. Each frame is measured: no sideways scroll, no mid-dot, no figure, the risk
// word for word with nothing cut, in view with the yes, no card's end while locked, every control 44px under a finger.
// Findings go to `audit.json` beside the shots, and fail the run.
//
// `--extra` draws what that walk leaves out, measured alike: the longest words an asker may give, a wrong password, a phone
// with its keyboard up, a 360px phone, a member who is not the owner, and both Chinese catalogs on a phone.
// Chinese needs a font that has it (fonts-noto-cjk): without one, every word is drawn as an empty box.
//
// `--with asks_notices_ux_v2` (or any features, comma between) draws the same walk on a hub that offers those too; with that
// one, the receipt its thread keeps once it is allowed as well.
//
//   CHROME=… node test/vault-card-save-shots.mjs --out /tmp/card-save [--frames desk,tablet,phone] [--modes ink,paper] [--extra] [--with <features>]

import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";
import { HOVER_FLAGS } from "./browser.mjs";
import { J, PASSWORD, askCardSave, cmd, goTo, linkFor, openAsk, openInbox, partOf, press, rows, sleep, stock, type, vaultApp } from "./vault-password-world.mjs";

const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const OUT = flag("out", "/tmp/card-save");
const EXTRA = argv.includes("--extra");
const WITH = flag("with", "").split(",").filter(Boolean);
const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const FRAMES = [
  { name: "desk", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
  { name: "small", width: 360, height: 640, finger: true },
].filter((f) => flag("frames", EXTRA ? "desk,tablet,phone,small" : "desk,tablet,phone").split(",").includes(f.name));
const MODES = flag("modes", "ink,paper").split(",");
const FINGER = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];
const riskIn = (locale) => /"unlock\.cardSaveRisk": "([^"]+)"/.exec(readFileSync(new URL(`../src/i18n/catalogs/${locale}/secretForm.ts`, import.meta.url), "utf8"))[1];
/** What a phone's keyboard leaves of the page. */
const KEYS = 336;
/** The longest an asker may give, or within a few letters of it: 80, 200 and 120. */
const LONG = {
  vendor: "Example Cloud Infrastructure and Managed Databases, Billing Entity for Europe SE",
  purpose: "Keep the test workspace, its two databases and the nightly export running after the trial ends on the 31st, so that the reports the finance team reads every Monday still have last week's numbers",
  billing_terms: "Billed monthly on the first for what was used the month before, with a minimum charge once a database has been created",
};
/** The page's member made a plain one, in the demo's own record, and another the owner: no command makes a second yet (`secret-lease-owner-shots.mjs`). */
const OWNER = "mem_01JD00000000000000000000BE";
function as(hub, member, name, args) {
  const out = JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub, "--as-member", member], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  if (out.ok === false) throw new Error(`${name}: ${J(out).slice(0, 400)}`);
}
function demote(hub) {
  const me = readFileSync(join(hub, "owner"), "utf8").trim();
  const db = new DatabaseSync(join(hub, "record.db"));
  try {
    db.exec("PRAGMA busy_timeout = 5000");
    db.prepare("INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) SELECT ?1, rev, created_rev, 0, json_set(body, '$.id', ?1, '$.name', 'New member'), revoked FROM r_member WHERE id = ?2").run(OWNER, me);
    db.prepare("UPDATE r_member SET body = json_set(body, '$.role', 'member') WHERE id = ?").run(me);
  } finally {
    db.close();
  }
  as(hub, OWNER, "member.rename", { member: OWNER, name: "Bea" });
  as(hub, OWNER, "member.rename", { member: me, name: "Sam" });
}
mkdirSync(OUT, { recursive: true });

const audit = [];
const failed = [];
/** What is wrong with the frame. `risk`: whether what is shown says it (open, or allowed); `locked`: a Vault password is on. */
const measure = ({ risk, locked, locale = "en" }) => `(() => {
  const out = [];
  if (document.documentElement.scrollWidth > innerWidth + 1) out.push("sideways scroll: " + document.documentElement.scrollWidth);
  const shown = (sel) => [...document.querySelectorAll(sel)].filter((el) => el.getClientRects().length);
  const inView = (el) => { const r = el.getBoundingClientRect(); return r.top >= 0 && r.bottom <= innerHeight && r.left >= 0 && r.right <= innerWidth; };
  const parts = shown("[data-kind=card_save], .vf-page .vf-card[data-state=form]").filter((el) => el.closest(".akv, .vf-page") || inView(el));
  for (const el of parts) {
    const text = el.innerText;
    if (text.includes("\\u00b7")) out.push("mid-dot");
    if (/[$\\u20ac]|\\bfree\\b|verif|Card saved/i.test(text)) out.push("a word it never says: " + text.slice(0, 120));
    if (${locked} && !el.closest(".vf-page") && /4242|12\\/30/.test(text)) out.push("the card's end while locked");
    if (el.scrollWidth > el.clientWidth + 8) out.push("overflow inside " + el.className);
    const risks = [...el.querySelectorAll(".vt-risk")];
    if (${risk} && (risks.length !== 1 || risks[0].innerText.trim() !== ${J(riskIn(locale))})) out.push("the risk is not said once, word for word");
    if (!${risk} && risks.length) out.push("the risk is said of nothing");
    for (const r of risks) {
      if (r.scrollWidth > r.clientWidth || r.scrollHeight > r.clientHeight) out.push("the risk is cut");
      const yes = [...el.querySelectorAll(".vpf-pri")].find((b) => b.getClientRects().length);
      if (yes && !(inView(r) && inView(yes))) out.push("the risk and the yes are not in view together");
      if (yes && r.getBoundingClientRect().bottom > yes.getBoundingClientRect().top) out.push("the yes is over the risk");
    }
    if (matchMedia("(pointer: coarse)").matches)
      for (const c of el.querySelectorAll(".vpf button, .vpf input, .nip-acts .u-btn, .vf-acts > .u-btn")) {
        const r = c.getBoundingClientRect();
        if (r.width && r.height < 43.5) out.push("under 44px: " + (c.getAttribute("aria-label") || c.textContent.trim() || c.id) + " " + Math.round(r.height));
      }
  }
  return [...new Set(out)];
})()`;

let n = 0;
const RUNS = [false, true].map((finger) => ({ frames: FRAMES.filter((f) => f.finger === finger), finger, locales: ["en"] }));
if (EXTRA) RUNS.push({ frames: FRAMES.filter((f) => f.name === "phone"), finger: true, locales: ["zh-CN", "zh-TW"] });
for (const { frames, finger, locales } of RUNS) {
  if (!frames.length) continue;
  const app = await vaultApp({ features: ["vault_sync_ui", ...(locales[0] === "en" ? [] : ["i18n_chinese"]), ...WITH].join(","), width: frames[0].width, height: frames[0].height, webgl: true, chrome: finger ? FINGER : HOVER_FLAGS });
  try {
    await app.listen();
    const { project, thread } = stock(app);
    const lock = (on) => {
      if ((rows(app.hub, "workspace")[0].vault_lock?.enabled === true) !== on) cmd(app.hub, on ? "vault.password_enable" : "vault.password_disable", { password: PASSWORD });
    };
    const agent = locales[0] === "en" ? "" : await app.run("navigator.userAgent");
    const at = async (f, mode, path = "/") => {
      await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: f.finger });
      if (f.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: mode === "paper" ? "light" : "dark" }] });
      // `/secret` reads its fragment as it loads: the page is left first, so a new link is never a move within it.
      if (path !== "/") await app.send("Page.navigate", { url: "about:blank" });
      const u = new URL(path, `http://127.0.0.1:${app.port}`);
      u.searchParams.set("mode", mode);
      await app.send("Page.navigate", { url: u.href });
      if (path === "/") await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);
    };
    const walk = async (f, mode, locale, owner) => {
      const light = mode === "ink" ? "dark" : "light";
      const save = async (name, says) => {
        await app.run("document.fonts.ready.then(() => true)");
        await sleep(450);
        const findings = await app.run(measure(says));
        const errors = app.said.splice(0).filter((s) => s.level === "error").map((s) => s.text.slice(0, 300)).filter((e) => !/favicon|ResizeObserver|net::ERR/.test(e));
        const file = join(OUT, `${String(++n).padStart(EXTRA ? 3 : 2, "0")}-${name}-${f.name}-${light}.png`);
        const shot = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
        writeFileSync(file, Buffer.from(shot.data, "base64"));
        audit.push({ file, shot: name, frame: f.name, mode, findings, errors });
        console.log(`shot: ${file}${findings.length ? `  FINDINGS: ${findings.join("; ")}` : ""}${errors.length ? `  ERRORS: ${errors.join("; ")}` : ""}`);
      };
      /** One stretch of the walk: what stops it is said (and fails the run at its end), and the next goes on. */
      const stretch = async (name, fn) => {
        try {
          await fn();
        } catch (e) {
          failed.push(`${name}-${f.name}-${light}`);
          console.log(`STOPPED ${name} (${f.name}, ${light}): ${e instanceof Error ? e.message : e}`);
          const shot = await app.send("Page.captureScreenshot", { format: "png" }).catch(() => null);
          if (shot) writeFileSync(join(OUT, `stopped-${name}-${f.name}-${light}.png`), Buffer.from(shot.data, "base64"));
        }
      };
      const PART = ".akv [data-kind=card_save]";
      const settled = (ask, state) => app.until(`document.querySelector(${J(PART)})?.dataset.state === ${J(state)}`, 40_000).then(() => partOf(app, ask));
      const inThread = async (ask, title = "Keep the test workspace running") => {
        await goTo(app, { project, screen: { kind: "thread", id: thread } });
        const card = `[...document.querySelectorAll("article.ask")].find((a) => a.getAttribute("aria-label") === ${J(title)} && a.querySelector("[data-kind=card_save][data-state=open]"))`;
        await app.until(`!!${card}`, 20_000);
        await app.run(`(${card}.scrollIntoView({ block: "center" }), true)`);
        return ask;
      };
      if (EXTRA) {
        if (agent) await app.send("Emulation.setUserAgentOverride", { userAgent: agent, acceptLanguage: locale });
        const zh = locale !== "en";
        const tag = zh ? `${locale.toLowerCase()}-` : owner ? "" : "member-";
        const YES = ".vpf-pri";
        /** The risk, the field and the answers brought into view together, as a person scrolls to them. */
        const bring = (scope) => app.run(`(document.querySelector(${J(`${scope} .vt-risk`)})?.scrollIntoView({ block: "center" }), true)`);
        const page = async (ask) => {
          await at(f, mode);
          if (zh) await app.until(`document.documentElement.lang === ${J(locale === "zh-CN" ? "zh-Hans" : "zh-Hant")}`, 30_000);
          await openAsk(app, ask);
          await app.until(`!!document.querySelector(${J(`${PART} .nip-acts`)})`, 20_000);
          await bring(PART);
        };
        const form = async (ask) => {
          await at(f, mode, linkFor(app, { mode: "vault_unlock", ask, part: "c" }, thread));
          await app.until("!!document.querySelector('.vf-card .vpf-in')", 20_000);
          await bring(".vf-card");
        };
        const yes = (scope) => app.run(`(document.querySelector(${J(`${scope} ${YES}`)}).click(), true)`);
        const typed = async (scope, words) => {
          await app.run(type(`${scope} .vpf-in`, words));
          await sleep(50);
        };
        const wrong = async (scope) => {
          await typed(scope, "not the password");
          await yes(scope);
          await app.until(`!!document.querySelector(${J(`${scope} .vpf-why`)})?.innerText.trim() && !document.querySelector(${J(`${scope} .vpf-box[data-busy]`)})`, 30_000);
          await bring(scope);
        };
        const keys = async (scope) => {
          await app.run(`(document.querySelector(${J(`${scope} .vpf-in`)}).focus(), true)`);
          await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height - KEYS, deviceScaleFactor: 2, mobile: true });
          // The browser brings the field it was typing in back into view a moment after the page shrinks: scrolled before that, it is undone.
          await sleep(1_000);
          await app.run(`(document.querySelector(${J(`${scope} ${YES}`)}).scrollIntoView({ block: "end" }), true)`);
        };
        const drop = (ask) => cmd(app.hub, "ask.withdraw", { ask, note: "Drawn" }, thread);
        /** An ask of its own for one case, let go after. */
        const one = (name, title, more, fn) =>
          stretch(tag + name, async () => {
            const ask = askCardSave(app, thread, title, more);
            try {
              await fn(ask, title);
            } finally {
              drop(ask);
            }
          });
        const locked = { risk: true, locked: true, locale };
        const open = { risk: true, locked: false, locale };
        const plain = "Keep the staging workspace running";
        const base = zh || !owner || f.name === "small";
        if (base) {
          if (owner) lock(false);
          await one("page-unlocked", plain, {}, async (ask) => {
            await page(ask);
            await save(`${tag}page-unlocked`, open);
          });
        }
        if (!owner) as(app.hub, OWNER, "vault.password_enable", { password: PASSWORD });
        else lock(true);
        if (base)
          await one("locked", plain, {}, async (ask, title) => {
            await page(ask);
            await save(`${tag}page-locked`, locked);
            await inThread(ask, title);
            await bring("article.ask");
            await save(`${tag}inline-locked`, locked);
            if (!owner) return;
            await form(ask);
            await save(`${tag}form`, locked);
          });
        if (!owner) {
          as(app.hub, OWNER, "vault.password_disable", { password: PASSWORD });
          return;
        }
        await one("long", "Keep the test databases running", LONG, async (ask, title) => {
          if (zh) return;
          await page(ask);
          await save("long-page", locked);
          await inThread(ask, title);
          await save("long-inline", locked);
          await form(ask);
          await save("long-form", locked);
        });
        // Each wrong one is followed by the right one, so the vault makes no one wait.
        for (const [name, go, scope, done] of [
          ["page", page, PART, `document.querySelector(${J(PART)})?.dataset.state === "allowed"`],
          ["form", form, ".vf-card", "document.querySelector('.vf-card')?.dataset.state === 'done'"],
        ])
          await stretch(`${tag}wrong-${name}`, async () => {
            const ask = askCardSave(app, thread, "Keep the demo workspace running");
            await go(ask);
            if (f.finger && f.name !== "tablet" && !zh) {
              await keys(scope);
              await save(`keyboard-${name}`, locked);
              await go(ask);
            }
            await wrong(scope);
            await save(`${tag}wrong-${name}`, locked);
            await typed(scope, PASSWORD);
            await yes(scope);
            await app.until(done, 40_000);
            if (base && name === "page") await save(`${tag}allowed-locked`, locked);
          });
        lock(false);
        return;
      }
      for (const locked of [false, true]) {
        const word = locked ? "locked" : "unlocked";
        const open = { risk: true, locked };
        lock(locked);
        const first = askCardSave(app, thread);
        await stretch(`page-${word}`, async () => {
          await at(f, mode);
          await openAsk(app, first);
          await app.until(`!!document.querySelector(${J(`${PART} .nip-acts`)})`, 20_000);
          await save(`page-${word}`, open);
          if (locked) {
            await app.run(type(".akv .vpf-in", PASSWORD));
            await save("page-locked-typed", open);
          }
        });
        await stretch(`inline-${word}`, async () => {
          await inThread(first);
          await save(`inline-${word}`, open);
        });
        await stretch(`row-${word}`, async () => {
          await openInbox(app);
          await app.until(`!!document.querySelector('[data-ask-id="${first}"], li.mbi-ask')`, 20_000);
          await app.run(`(document.querySelector('[data-ask-id="${first}"]')?.scrollIntoView({ block: "center" }), true)`);
          await save(`inbox-row-${word}`, open);
        });
        if (locked)
          await stretch("form", async () => {
            await at(f, mode, linkFor(app, { mode: "vault_unlock", ask: first, part: "c" }, thread));
            await app.until("!!document.querySelector('.vf-card .vpf-in')", 20_000);
            await save("form", open);
            await app.run(type(".vf-card .vpf-in", PASSWORD));
            await save("form-typed", open);
          });
        await stretch(`allowed-${word}`, async () => {
          await at(f, mode);
          await openAsk(app, first);
          await app.until(`!!document.querySelector(${J(`${PART} .nip-acts`)})`, 20_000);
          if (locked) await app.run(type(".akv .vpf-in", PASSWORD));
          await sleep(50);
          await app.run(press(PART, locked ? "Unlock & Allow saving" : "Allow saving"));
          await settled(first, "allowed");
          await save(`allowed-${word}`, open);
        });
        if (WITH.includes("asks_notices_ux_v2"))
          await stretch(`receipt-${word}`, async () => {
            const title = "Keep the reporting workspace running";
            const kept = `[...document.querySelectorAll(".arc")].filter((a) => a.innerText.includes(${J(title)}) && a.innerText.includes("Saving allowed"))`;
            const card = "article.ask [data-kind=card_save]";
            await inThread(askCardSave(app, thread, title), title);
            await sleep(600);
            const before = await app.run(`${kept}.length`);
            if (locked) await app.run(type(`${card} .vpf-in`, PASSWORD));
            await sleep(50);
            await app.run(press(card, locked ? "Unlock & Allow saving" : "Allow saving"));
            await app.until(`${kept}.length > ${before}`, 40_000);
            await app.run(`(${kept}.at(-1).scrollIntoView({ block: "center" }), true)`);
            await save(`receipt-${word}`, open);
          });
        if (!locked)
          await stretch("denied", async () => {
            const no = askCardSave(app, thread, "Keep the staging workspace running");
            await openAsk(app, no);
            await app.until(`document.querySelector(${J(PART)})?.dataset.state === "open"`, 20_000);
            await app.run(press(PART, "Deny"));
            await settled(no, "denied");
            await save("denied", { risk: false, locked });
          });
      }
      lock(false);
    };
    for (const f of frames) for (const mode of MODES) for (const locale of locales) await walk(f, mode, locale, true);
    if (EXTRA && locales[0] === "en") {
      demote(app.hub);
      for (const f of frames) for (const mode of MODES) await walk(f, mode, "en", false);
    }
  } finally {
    await app.close();
  }
}
writeFileSync(join(OUT, "audit.json"), JSON.stringify(audit, null, 1));
const bad = audit.filter((a) => a.findings.length || a.errors.length);
console.log(`${audit.length} shots, ${bad.length} with findings, ${failed.length} stretches stopped${failed.length ? `: ${failed.join(", ")}` : ""}`);
if (failed.length || bad.length) process.exitCode = 1;
