#!/usr/bin/env node
// The vault on the real app (VUX-1): a real hub holding 55 items, the real shell, Settings, Inbox and thread, at Desktop
// (1440x900, mouse), iPad upright and on its side (834x1194 and 1194x834, finger) and Phone (390x844, finger), Dark (ink)
// and Light (paper). Each frame is measured: no sideways scroll, nothing cut at the window's edge, every control 44px
// under a finger, and what stands on one line down a page does (EDGES: the table's checks, marks and columns, the tools'
// end, the panel's names, values and presses, the finder's marks and words). An ask is answered from the finder and the
// hub asked what it holds. `--many`: how long a letter typed takes to show at hundreds.
//
//   CHROME=… node test/vault-table-shots.mjs --out /tmp/vault [--frames desk,tablet,land,phone] [--modes ink,paper] [--shots list,item] [--no-sync] [--lock] [--anywhere] [--rtl] [--many 450] [--tag nosync_]
//   (needs target/release/pill-hub, stand_in_node and a vite build)

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { HOVER_FLAGS } from "./browser.mjs";
import { J, PASSWORD, fill, fullVaultApp, rows, sleep } from "./vault-full-world.mjs";

const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const OUT = flag("out", "/tmp/vault");
const MODES = flag("modes", "ink,paper").split(",");
const ONLY = flag("shots", "").split(",").filter(Boolean);
const SYNC = !argv.includes("--no-sync");
const LOCK = argv.includes("--lock");
/** The hub lets a login go anywhere (`vault_login_anywhere`), a job's variable too. */
const ANYWHERE = argv.includes("--anywhere");
/** Right to left: the page's own direction, as the app reads it; the same lines are measured from the other side. */
const RTL = argv.includes("--rtl");
const TAG = flag("tag", "");
const MANY = Number(flag("many", "0"));
const FRAMES = [
  { name: "desk", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "land", width: 1194, height: 834, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
].filter((f) => flag("frames", "desk,tablet,land,phone").split(",").includes(f.name));
const FINGER = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];
mkdirSync(OUT, { recursive: true });
const audit = [];
const failed = [];

const MEASURE = `(() => {
  const out = [];
  const de = document.documentElement;
  if (de.scrollWidth > innerWidth + 1) out.push("the page scrolls sideways by " + (de.scrollWidth - innerWidth));
  const finger = matchMedia("(pointer: coarse)").matches;
  const root = document.querySelector(".u-sheet") ?? document.querySelector(".vt-area, .main.akv .um-secret-wrap, .um-secret-inl, .vpk");
  if (!root) return out;
  const said = (e) => (e.getAttribute("aria-label") || e.textContent || e.className || e.tagName).trim().replace(/\\s+/g, " ").slice(0, 40);
  const seen = (e) => { const r = e.getBoundingClientRect(); if (!r.width || !r.height || getComputedStyle(e).visibility === "hidden") return null; for (let p = e.parentElement; p; p = p.parentElement) { const s = getComputedStyle(p); if (/auto|scroll|hidden/.test(s.overflowX + s.overflowY)) { const q = p.getBoundingClientRect(); if (r.right <= q.left || r.left >= q.right || r.bottom <= q.top || r.top >= q.bottom) return null; } } return r; };
  // An info mark is drawn smaller than what takes the press: its ::before is the target.
  const target = (e, r) => { if (!e.matches(".inf")) return r; const s = getComputedStyle(e, "::before"); return { width: Math.max(r.width, parseFloat(s.width) || 0), height: Math.max(r.height, parseFloat(s.height) || 0) }; };
  const strip = (e) => { for (let p = e.parentElement; p; p = p.parentElement) if (/auto|scroll/.test(getComputedStyle(p).overflowX) && p.scrollWidth > p.clientWidth + 1) return true; return false; };
  for (const e of root.querySelectorAll("button, input, select, a[href], [role=radio]")) {
    const r = seen(e);
    if (!r) continue;
    if ((r.right > innerWidth + 1 || r.left < -1) && !strip(e)) out.push("cut at the edge: " + said(e));
    if (finger && r.height > 1.5 && r.top < innerHeight && r.bottom > 0 && target(e, r).height < 43.5 && !e.closest(".vfd-f, .u-search, .vf-box, .vpf-box, .vpk-f, .u-seg, .u-switch, .um-secret-url") && !(e.matches("input") && e.closest(".vt-ck, label, .u-switch, .u-toggle"))) out.push("short under a finger (" + Math.round(target(e, r).height) + "): " + said(e));
  }
  if (finger) for (const e of root.querySelectorAll("button")) { const r = seen(e); if (r && r.height > 1.5 && r.top < innerHeight && r.bottom > 0 && target(e, r).width < 43.5 && !e.closest(".u-search, .u-switch, .u-seg")) out.push("narrow under a finger (" + Math.round(target(e, r).width) + "): " + said(e)); }
  // What stands on one line down the page.
  const vis = (sel, within = document) => [...within.querySelectorAll(sel)].filter((e) => seen(e));
  const flip = document.documentElement.dir === "rtl" ? { left: "right", right: "left" } : {};
  const line = (name, els, on = "left", slack = 1) => { const side = flip[on] ?? on; const xs = els.map((e) => { const r = e.getBoundingClientRect(); return side === "mid" ? r.left + r.width / 2 : r[side]; }); if (xs.length && Math.max(...xs) - Math.min(...xs) > slack) out.push(name + " are not on one line: " + [...new Set(xs.map((x) => Math.round(x * 10) / 10))].join(", ")); };
  // The table scrolls under its tools; the panel beside it and the bar over it are whole in the window.
  const whole = (name, e, foot = innerHeight) => { if (!e) return; const r = e.getBoundingClientRect(); if (r.top < -1 || r.left < -1 || r.right > innerWidth + 1 || r.bottom > foot + 1) out.push(name + " is not whole in the window: " + [r.left, r.top, r.right, r.bottom].map(Math.round).join(", ")); };
  const led = document.querySelector(".vt-led");
  if (led && document.documentElement.dataset.uAt === "desk") {
    whole("the table's pane", led);
    whole("the search", led.querySelector(".vt-top"));
    whole("the panel", led.querySelector(".vt-ins"));
    if (!led.querySelector(".vt-ins")?.scrollTop) whole("the panel's head", led.querySelector(".vt-ins .vt-head"));
    const now = led.querySelector(".vt-r[aria-current=true]")?.getBoundingClientRect(), under = led.querySelector(".vt-table > thead")?.getBoundingClientRect();
    if (now && under && !document.querySelector(".u-sheet") && getComputedStyle(led.querySelector(".vt-root")).visibility !== "hidden" && now.top < under.bottom - 1) out.push("the open row is under the columns' names");
    const pane = led.querySelector(".vt-root");
    if (led.querySelectorAll(".vt-r").length > 30 && pane.scrollHeight <= pane.clientHeight + 1) out.push("the table does not scroll in its pane");
    for (let p = led.parentElement; p; p = p.parentElement) if (p.scrollTop > 0) out.push("scrolled over the table: " + p.className);
  }
  const bulk = document.querySelector(".vt-bulk");
  if (bulk && getComputedStyle(bulk).visibility !== "hidden") {
    whole("the bar", bulk, document.querySelector(".dock, .u-dock")?.getBoundingClientRect().top || innerHeight);
    const r = bulk.getBoundingClientRect(), q = document.querySelector(".vt-root").getBoundingClientRect();
    if (Math.abs(r.left + r.width / 2 - q.left - q.width / 2) > 1.5) out.push("the bar is not in the middle of the table");
    // Whose grant its presses change is there at every width, and nothing in it is cut or stands on another.
    const parts = [...bulk.querySelectorAll(".vt-bulk-n, .vt-bulk-k > span, .u-btn, .u-ib")], at = parts.map((e) => e.getBoundingClientRect());
    if (bulk.querySelector(".vt-bulk-g") && !seen(bulk.querySelector(".vt-bulk-k > span"))) out.push("the bar does not say whose grant it is");
    parts.forEach((e, i) => { if (e.scrollWidth > e.clientWidth + 1) out.push("cut short in the bar: " + said(e)); if (at[i].left < r.left - 0.5 || at[i].right > r.right + 0.5) out.push("past the bar's end: " + said(e)); if (at.some((b, j) => j > i && at[i].left < b.right - 0.5 && b.left < at[i].right - 0.5 && at[i].top < b.bottom - 0.5 && b.top < at[i].bottom - 0.5)) out.push("over another in the bar: " + said(e)); });
  }
  for (const row of document.querySelectorAll(".vt-spend-r")) { const m = (e) => { const r = e.getBoundingClientRect(); return r.top + r.height / 2; }; if (Math.abs(m(row.querySelector("dt")) - m(row.querySelector(".vi-row"))) > 1) out.push("the card's name is off its row's middle"); }
  if (led && !document.querySelector(".u-sheet") && !led.querySelector(".vt-table-src")) {
    const phone = document.documentElement.dataset.uAt === "phone";
    line("checks and chevrons", [...vis(".vt-ck-b", led), ...(phone ? [] : vis(".vt-g-b > .u-ic", led))], "mid");
    for (const e of vis(".vt-ck-b", led)) { const m = (x) => { const r = x.getBoundingClientRect(); return r.top + r.height / 2; }; if (Math.abs(m(e) - m(e.closest("tr"))) > 1) { out.push("a check is off its row's middle by " + Math.round((m(e) - m(e.closest("tr"))) * 10) / 10); break; } }
    line("names", [...vis(".vt-h .vt-c-name", led), ...(led.dataset.pick === "" ? [] : vis(".vt-g-n", led)), ...vis(".vt-r-b > .vt-mk", led)]);
    for (const c of ["acc", "key", "alw", "src"]) line("column " + c, vis(".vt-c-" + c, led));
    line("start edge", [...vis(".vt-top > .u-search", led), ...vis(".vt-tabs", led), ...vis(".vt-table", led), ...vis("#us-t")].filter((e) => !(phone && e.id)));
    for (const e of vis(".vt-c-alw, .vt-who-t, .vt-src-t", led)) if (e.scrollWidth > e.clientWidth + 1) out.push("cut short in its column: " + said(e));
    const beside = getComputedStyle(led.querySelector(".vt-r:not([data-on]) .vt-ck-b") ?? led).opacity;
    if (!phone && !finger && !bulk && !led.querySelector(".vt-r:is(:hover, :focus-within)") && beside !== "0") out.push("the rows' checks stand there with nothing picked");
    line("end edge", [...vis(".vt-add-b", led), ...vis(".vt-tools > :last-child, .vt-view", led), ...vis(".vt-table", led)], "right");
    const bar = vis(".vt-tab, .vt-tool", led).map((e) => { const r = e.getBoundingClientRect(); return r.top + r.height / 2; });
    const tall = vis(".vt-tab, .vt-tool", led).map((e) => e.clientHeight);
    if (tall.length && Math.max(...tall) - Math.min(...tall) > 1) out.push("the tabs and tools differ in height: " + [...new Set(tall)].join(", "));
    if (bar.length && Math.max(...bar) - Math.min(...bar) > 1) out.push("the tools take a second line");
    const d = led.querySelector(".vt-ins");
    if (d) {
      line("the panel's names", [...vis(".vt-head > .vt-mk", d), ...vis(".vt-facts dt", d), ...vis(".us-sec-h > h2", d), ...vis(".vt-set-r .vt-set-n", d)]);
      line("the panel's values", vis(".vt-fact-v", d));
      line("the panel's presses, start", vis(".vt-fact-e > .u-btn", d));
      line("the panel's end edge", [...vis(".vt-head-a > .u-ib:last-child > .u-ic", d), ...vis(".vt-fact-e > .u-btn", d), ...vis(".vt-set-e > :last-child", d)], "right", 1.5);
      line("a grant's controls", [...vis(".vt-seg", d), ...vis(".vt-cap-in", d)]);
      line("what is under a grant", vis(".vt-cap-n", d));
      const hs = vis(".vt-cap-in > *, .vt-seg", d).map((e) => e.getBoundingClientRect().height);
      if (hs.length && Math.max(...hs) - Math.min(...hs) > 1) out.push("a limit's pills differ in height: " + hs.map(Math.round).join(", "));
      const mids = vis(".vt-head > *", d).map((e) => { const r = e.getBoundingClientRect(); return r.top + r.height / 2; });
      if (Math.max(...mids) - Math.min(...mids) > 1) out.push("the panel's head is not on one middle");
    }
  }
  // A card's grants, beside the table or on a page of their own: each limit on its choice's two edges, its amount whole.
  for (const cap of vis("[data-vault=access] .vt-cap-in")) {
    line("a limit and its choice, start", [cap, cap.closest("li").previousElementSibling.querySelector(".vt-seg")]);
    line("a limit and its choice, end", [cap, cap.closest("li").previousElementSibling.querySelector(".vt-seg")], "right");
    const amt = cap.querySelector(".vt-amt");
    if (amt.scrollWidth > amt.clientWidth) out.push("an amount is cut short: " + amt.value);
  }
  for (const f of document.querySelectorAll(".vfd")) {
    if (!seen(f)) continue;
    const p = f.closest(".um-secret");
    line("the finder's outer edge", [f, ...vis(".um-secret-facts dt", p), ...vis(".um-secret-seg", p)]);
    // What is asked for is one table at every size: its values start on one line.
    line("the ask's values", vis(".um-secret-facts dd", p));
    for (const u of vis(".um-secret-url", p)) { const r = [...u.querySelectorAll(".um-secret-path")].map((e) => e.getBoundingClientRect()); if (r.length > 1 && r[1].top > r[0].top + 4 && r[0].width + r[1].width < u.parentElement.clientWidth) out.push("an address is broken inside its path"); }
    line("the finder's marks", [...vis(".vfd-r > .vt-mk", f), ...(f.querySelector(".vfd-h")?.clientHeight > 60 ? vis(".vfd-kb:first-child", f) : [])]);
    // Where the list is cut, it is cut through an item, never at a heading or flush under one.
    const l = f.querySelector(".vfd-l"), foot = l.getBoundingClientRect().bottom, over = l.scrollHeight - l.scrollTop - l.clientHeight > 1 && getComputedStyle(l).overflowY !== "visible";
    if (over !== /end|both/.test(l.dataset.fade ?? "")) out.push("the finder's end does not say there is more: " + l.dataset.fade);
    const last = over && [...l.children].filter((e) => e.getBoundingClientRect().top < foot - 1).at(-1);
    if (last && !l.scrollTop && (last.matches(".vfd-g") || foot - last.getBoundingClientRect().top < 20 || last.getBoundingClientRect().bottom <= foot + 1)) out.push("the finder is cut at " + said(last));
    line("the finder's words", [...vis(".vfd-f > input", f), ...vis(".vfd-r > .vi", f), ...vis(".vfd-all > span", f), ...vis(".vfd-w > span:first-of-type", f)]);
  }
  return [...new Set(out)];
})()`;

for (const finger of [false, true]) {
  const frames = FRAMES.filter((f) => f.finger === finger);
  if (!frames.length) continue;
  const app = await fullVaultApp({ sync: SYNC, lock: LOCK, anywhere: ANYWHERE, many: MANY, width: frames[0].width, height: frames[0].height, chrome: finger ? FINGER : HOVER_FLAGS });
  try {
    await app.listen?.();
    const world = await fill(app, { sync: SYNC, anywhere: ANYWHERE });
    if (LOCK) world.lock(PASSWORD);
    let first = true;
    for (const f of frames) for (const mode of MODES) {
      const of = `${f.name}-${mode === "ink" ? "dark" : "light"}`;
      const save = async (name) => {
        await app.run("document.fonts.ready.then(() => true)");
        await sleep(450);
        const found = await app.run(MEASURE);
        const said = (app.said ?? []).splice(0).filter((s) => s.level === "error").map((s) => s.text.slice(0, 400)).filter((e) => !/favicon|ResizeObserver|net::ERR/.test(e));
        const file = join(OUT, `${TAG}${name}-${of}.png`);
        const shot = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
        writeFileSync(file, Buffer.from(shot.data, "base64"));
        audit.push({ file, findings: found, errors: said });
        if (found.length || said.length) console.log(`${TAG}${name}-${of}: ${[...found.slice(0, 8), ...said.map((e) => `ERROR ${e}`)].join("; ")}`);
      };
      const take = async (name, fn) => {
        if (ONLY.length && !ONLY.includes(name)) return;
        try {
          await fn();
          await save(name);
        } catch (e) {
          failed.push(`${TAG}${name}-${of}`);
          console.log(`STOPPED ${TAG}${name}-${of}: ${e instanceof Error ? e.message.slice(0, 700) : e}`);
          await save(`stopped-${name}`).catch(() => null);
        }
      };
      await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: f.finger });
      if (f.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: mode === "paper" ? "light" : "dark" }] });
      const open = async () => {
        await app.send("Page.navigate", { url: "about:blank" });
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);
        if (RTL) await app.run("(document.documentElement.dir = 'rtl', true)");
      };
      const goTo = (to) => app.run(`(__pill.go(${J(to)}), true)`);
      const vault = async (...path) => {
        await goTo({ project: null, screen: { kind: "settings-page", area: "vault", ...(path.length ? { path } : {}) } });
        await app.until(`!!document.querySelector('.vt-gate, ${path.length ? ".vt-detail, [data-vault=source-head]" : ".vt-r, .vt-table-src, .vt-rows"}')`, 20_000);
        await sleep(200);
      };
      const press = (sel) => app.run(`(() => { const e = document.querySelector(${J(sel)}); if (!e) throw new Error("not there: " + ${J(sel)}); e.scrollIntoView({ block: "nearest" }); e.click(); return true; })()`);
      const pressWords = (within, words) => app.run(`(() => { const e = [...document.querySelectorAll(${J(`${within} button, ${within} [role=menuitem]`)})].find((b) => b.textContent.trim().replace(/, chosen$/, "") === ${J(words)}); if (!e) throw new Error("no press: " + ${J(words)}); e.click(); return true; })()`);
      const type = async (sel, words) => {
        await app.run(`(() => { const e = document.querySelector(${J(sel)}); if (!e) throw new Error("no field: " + ${J(sel)}); e.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(e, ${J(words)}); e.dispatchEvent(new InputEvent("input", { bubbles: true })); return true; })()`);
        await sleep(250);
      };
      const pickMixed = async () => {
        if (f.name === "phone") {
          await press(".vt-view");
          await app.until("!!document.querySelector('.u-menu')", 5000);
          await pressWords(".u-menu", "Select items");
          await app.until("!!document.querySelector('.vt-led[data-pick]')", 5000);
        }
        // Looked at to its end, the list draws the cards, which stand last.
        await app.until(`(() => { const p = document.querySelector(".vt-root"), s = p.scrollHeight > p.clientHeight + 1 ? p : p.closest(".u-body, .main") ?? p; s.scrollTop = s.scrollHeight; return !!document.querySelector('[data-secret="TRAVEL_CARD"]'); })()`, 10_000);
        for (const n of ["STRIPE_LIVE_KEY", "SUPPLIER_PORTAL", "TRAVEL_CARD"]) await app.run(`(document.querySelector('[data-secret="${n}"] .vt-ck input').click(), true)`);
        await app.until(`document.querySelector(".vt-bulk-k")?.textContent.includes("2 of 3")`, 5000);
        await app.run(`(document.activeElement?.blur(), true)`);
      };
      const FIELD = ".vt-area .u-search-in";
      const FIND = ".main.akv .vfd-f input";
      const ask = async (id, there = ".um-secret .vfd") => {
        // From another screen each time: an ask drawn again keeps what was typed and opened in it.
        await goTo({ project: null, screen: { kind: "settings-page", area: "updates" } });
        await app.until("!document.querySelector('.main.akv')", 10_000);
        await goTo({ project: rows(app.hub, "ask").find((a) => a.id === id)?.project ?? null, screen: { kind: "needs", ask: id } });
        await app.until(`!!document.querySelector('.main.akv[data-ask="${id}"] ${there}')`, 20_000);
        await sleep(400);
      };
      const toFinder = () => app.run(`(document.querySelector('.main.akv .vfd').scrollIntoView({ block: "center" }), true)`);
      const item = SYNC ? "1p/github-release-bot" : "GITHUB_RELEASE_BOT_LOGIN";

      await open();
      if (MANY) {
        // From the letter typed to the frame that shows what it found.
        // `work`: the app's own part, its script with the styles and the layout; `shown`: to the second frame, this machine's
        // painting in software with it. `idle` is what those two frames take with nothing done.
        const time = (what) => app.run(`new Promise((done) => { const at = performance.now(); ${what}; queueMicrotask(() => setTimeout(() => { void document.body.offsetHeight; const work = performance.now() - at; requestAnimationFrame(() => requestAnimationFrame(() => done({ work, shown: performance.now() - at }))); }, 0)); })`);
        const mid = (xs) => [...xs].sort((a, b) => a - b)[Math.floor(xs.length / 2)];
        const say = (runs) => ["work", "shown"].map((k) => `${k} ${Math.round(mid(runs.map((r) => r[k])))} (first ${Math.round(runs[0][k])}, most ${Math.round(Math.max(...runs.map((r) => r[k])))})`).join(" ");
        const set = (sel, v) => `{ const e = document.querySelector(${J(sel)}); e.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(e, ${J(v)}); e.dispatchEvent(new InputEvent("input", { bubbles: true })); }`;
        const typing = async (sel) => {
          const out = [];
          const all = new Map(["c", "cl", "client 2", "g", "github", ""].map((v) => [v, []]));
          for (let i = 0; i < 7; i++) for (const [v, runs] of all) runs.push(await time(set(sel, v))), await sleep(300);
          for (const [v, runs] of all) out.push(`\n    ${J(v)}: ${say(runs)}`);
          return out.join("");
        };
        const quiet = [];
        for (let i = 0; i < 7; i++) quiet.push(await time("")), await sleep(300);
        await vault();
        console.log(`TIME ${of}: ${await app.run("document.querySelector('.vt-tab .vt-tab-n')?.textContent")} items, idle: ${say(quiet)}; ms; table: ${await typing(FIELD)}`);
        await ask(world.asks.find);
        console.log(`TIME ${of}: finder: ${await typing(FIND)}`);
        await take("many", () => vault());
        continue;
      }
      if (LOCK) {
        // Shut, an ask still offers names; Settings is the gate till the password is typed, on this screen alone.
        await take("ask-shut", async () => (await ask(world.asks.find), await toFinder()));
        // A job's variable, shut: a key, a login's password or a plain secret, each by its own mark and word, in Inbox and on
        // its thread; and a login asked for its code, a login still.
        const drawn = async (within, icon, facts, use = "Give to a job") => {
          const said = await app.run(`(() => { const p = document.querySelector(${J(`${within} [data-kind=vault_unlock]`)}); return { icon: p.querySelector(".vt-mk use")?.getAttribute("href") ?? null, facts: [...p.querySelectorAll(".vi-s > *")].map((e) => e.textContent), text: p.innerText, field: !!p.querySelector("[data-vault=unlock] input") }; })()`);
          if (!said.icon?.endsWith(`#${icon}`) || J(said.facts) !== J(facts) || !said.text.includes(use) || !said.field) throw new Error("the unlock is drawn as " + J(said));
        };
        await take("unlock-key", async () => (await ask(world.asks.unlockKey.ask, "[data-kind=vault_unlock]"), await drawn(".main.akv", "i-code", ["MAPBOX_TOKEN"])));
        if (ANYWHERE) {
          const LOGIN = ["i-key", ["Password", "SUPPLIER_PORTAL"]];
          await take("unlock-login", async () => (await ask(world.asks.unlockLogin.ask, "[data-kind=vault_unlock]"), await drawn(".main.akv", ...LOGIN)));
          await take("unlock-secret", async () => (await ask(world.asks.unlockSecret.ask, "[data-kind=vault_unlock]"), await drawn(".main.akv", "i-lock", ["POSTGRES_STAGING_URL"])));
          await take("unlock-code", async () => (await ask(world.asks.unlockCode.ask, "[data-kind=vault_unlock]"), await drawn(".main.akv", "i-key", ["Password", "MERCURY_LOGIN"], "One-time code")));
          await take("unlock-login-card", async () => {
            await goTo({ project: world.project, screen: { kind: "thread", id: world.asks.unlockLogin.thread } });
            await app.until("!!document.querySelector('.nip-inl[data-kind=vault_unlock]')", 20_000);
            await sleep(400);
            await app.run(`(document.querySelector('.nip-inl[data-kind=vault_unlock]').scrollIntoView({ block: "center" }), true)`);
            await drawn("", ...LOGIN);
          });
        }
        await take("gate", () => vault());
        const unlock = async () => {
          await vault();
          if (!(await app.run("!!document.querySelector('.vt-gate')"))) return;
          await type(".vt-gate input", PASSWORD);
          await press(".vt-gate .u-btn.pri");
          await app.until("!!document.querySelector('.vt-r')", 20_000);
        };
        await take("unlocked", unlock);
        await take("settings", async () => {
          await unlock();
          await press(".vt-gear");
          await app.until("!!document.querySelector('.vt-sets .vt-lock')", 10_000);
        });
        await take("paused", async () => (await unlock(), await vault("SOFTWARE_CARD"), await sleep(300), await app.run(`(document.querySelector('[data-vault=access]').scrollIntoView({ block: "nearest" }), true)`)));
        await take("bulk-paused", async () => (await open(), await unlock(), await vault(), await pickMixed()));
        if (/^(desk|land)$/.test(f.name)) await take("bulk-paused-split", async () => (await open(), await unlock(), await vault(), await vault("SOFTWARE_CARD"), await pickMixed(), await sleep(300)));
        await open();
        await take("project-cards", async () => {
          await unlock();
          await goTo({ project: null, screen: { kind: "settings-page", area: "projects", path: [world.project] } });
          await app.until("!!document.querySelector('.vt-pj [data-paused]')", 20_000);
          await app.run(`(document.querySelector('.vt-pj').scrollIntoView({ block: "start" }), true)`);
        });
        await take("ask-open", async () => (await unlock(), await ask(world.asks.find)));
        await take("unlock", () => ask(world.asks.unlock, "[data-kind=vault_unlock]"));
        await take("spend-locked", () => ask(world.asks.spend, "[data-vault-card]"));
        continue;
      }
      await take("list", () => vault());
      // Under the pointer a row is filled once, whole: no cell has a fill or a shadow of its own.
      if (!f.finger) await take("hover", async () => {
        await vault();
        const at = await app.run(`(() => { const r = document.querySelectorAll(".vt-r")[3].getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
        await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at });
        await sleep(400);
        const said = await app.run(`(() => { const r = document.querySelectorAll(".vt-r")[3], none = "rgba(0, 0, 0, 0)"; const seen = (v) => v !== none && v !== "transparent" && !/ 0\\)$/.test(v); return { on: r.matches(":hover"), row: getComputedStyle(r).backgroundColor, cells: [...r.children].filter((c) => { const s = getComputedStyle(c); return seen(s.backgroundColor); }).length }; })()`);
        if (!said.on || said.row === "rgba(0, 0, 0, 0)" || said.cells) throw new Error("the row under the pointer: " + J(said));
      });
      if (!f.finger) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 2, y: 2 });
      await take("item", async () => (await vault(), await vault("SOFTWARE_CARD"), await sleep(400)));
      // A card's grants, each with its limit: the Assistant's, then the projects'.
      await take("access", async () => (await vault(), await vault("SOFTWARE_CARD"), await app.until("document.querySelectorAll('[data-vault=access] .vt-cap-in').length >= 2", 10_000), await app.run(`(document.querySelector('[data-vault=access]').scrollIntoView({ block: "center" }), true)`), await sleep(400)));
      await take("login", async () => (await vault(), await vault(item), await sleep(400)));
      await take("fill-on", async () => {
        await vault();
        await vault("SUPPLIER_PORTAL");
        await sleep(400);
        const said = await app.run(`(() => { const e = document.querySelector("#vt-ad-in"); e.closest(".vt-tf").scrollIntoView({ block: "center" }); return e.placeholder; })()`);
        if (said !== "Any of its websites") throw new Error("Fill only on says " + J(said));
      });
      // What it does, behind its info mark: pressed, the tip is whole in the window, off the field it is about and a step off all it lies over, and the field is left alone.
      await take("fill-on-help", async () => {
        const MARK = `document.querySelector('.vt-tf[data-chips=vt-ad] > .us-row-nb > button.us-help[aria-label="Fill only on help"]')`;
        const TIP = `document.querySelector("#vt-ad-tip")`;
        const shown = `!!${TIP}?.getClientRects().length`;
        const look = () => app.run(`(() => {
          const m = ${MARK}, t = ${TIP}, r = t.getBoundingClientRect(), q = m.getBoundingClientRect(), c = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
          const rgb = (v) => { c.clearRect(0, 0, 1, 1); c.fillStyle = v; c.fillRect(0, 0, 1, 1); return [...c.getImageData(0, 0, 1, 1).data]; };
          const lum = (v) => { const [r, g, b] = v.map((x) => ((x /= 255) <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
          const under = (e) => { for (let p = e; p; p = p.parentElement) { const v = rgb(getComputedStyle(p).backgroundColor); if (v[3] === 255) return v; } return [0, 0, 0, 255]; };
          const contrast = (e) => { const a = lum(rgb(getComputedStyle(e).color)), b = lum(under(e)); return Math.round(((Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05)) * 10) / 10; };
          const at = document.elementFromPoint(q.left + q.width / 2, q.top + q.height / 2);
          // What lies under the tip along its edges, and the least its fill differs from any of it.
          const fill = lum(under(t)), over = [];
          for (let i = 0; i <= 12; i++) for (const y of [r.top + 2, r.top + r.height / 2, r.bottom - 2]) {
            const e = document.elementsFromPoint(r.left + 14 + ((r.width - 28) * i) / 12, y).find((x) => !t.contains(x) && !x.contains(t));
            if (e) { const b = lum(under(e)); over.push((Math.max(fill, b) + 0.05) / (Math.min(fill, b) + 0.05)); }
          }
          const w = document.createRange(), fr = m.closest(".vt-tf").querySelector(".vt-tf-f").getBoundingClientRect();
          w.selectNodeContents(t);
          const lines = new Set([...w.getClientRects()].map((x) => Math.round(x.top))).size;
          return { text: t.textContent.trim(), box: [r.left, r.top, r.right, r.bottom].map(Math.round), inside: r.left >= 7.5 && r.top >= 7.5 && r.right <= innerWidth - 7.5 && r.bottom <= innerHeight - 7.5, cut: t.scrollWidth > t.clientWidth + 1 || t.scrollHeight > t.clientHeight + 1, mark: contrast(m), words: contrast(t), lit: getComputedStyle(m).color === getComputedStyle(document.querySelector(".vt-tf-n[for=vt-ad-in]")).color, own: !!at && m.contains(at), field: document.activeElement?.id === "vt-ad-in", inLabel: !!m.closest("label"), covers: r.left < fr.right && r.right > fr.left && r.top < fr.bottom && r.bottom > fr.top, lines, step: over.length ? Math.round(Math.min(...over) * 1000) / 1000 : 0 };
        })()`);
        const HELP = ANYWHERE ? "Add websites to allow only those." : "Leave empty to fill on this login's saved websites. Add websites to limit it further.";
        const right = (how, s) => {
          if (s.text !== HELP || !s.inside || s.cut || s.mark < 4.5 || s.words < 4.5 || !s.lit || !s.own || s.field || s.inLabel || s.covers || s.lines !== (ANYWHERE ? 1 : 2) || s.step < 1.08) throw new Error(`the tip, ${how}: ${J(s)}`);
          console.log(`${TAG}fill-on-help-${of}, ${how}: mark ${s.mark}:1, words ${s.words}:1, ${s.step}:1 off what it lies over, ${s.lines} lines, at ${s.box.join(", ")}`);
        };
        await vault();
        await vault("SUPPLIER_PORTAL");
        await sleep(400);
        const at = await app.run(`(() => { const m = ${MARK}; m.closest(".vt-tf").scrollIntoView({ block: "center" }); const r = m.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
        if (!f.finger) {
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at });
          await app.until(shown, 5000);
          await sleep(300);
          right("under a mouse", await look());
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 2, y: 2 });
          await app.until(`!(${shown})`, 5000);
          await app.run(`(${MARK}.click(), true)`);
        } else {
          await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at] });
          await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
        }
        await app.until(shown, 5000);
        await sleep(400);
        right("pressed", await look());
      });
      await take("key", async () => (await vault(), await vault("STRIPE_LIVE_KEY"), await sleep(400)));
      await take("search", async () => (await vault(), await type(FIELD, "stripe")));
      await type(FIELD, "").catch(() => null);
      await take("view", async () => {
        await vault();
        const sel = await app.run(`document.querySelector('.vt-view')?.getClientRects().length ? ".vt-view" : ".vt-group"`);
        await press(sel);
        await app.until("!!document.querySelector('.u-menu')", 5000);
      });
      await app.run("(document.activeElement?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })), true)");
      await take("bulk", async () => {
        await open();
        await vault();
        if (f.name === "phone") {
          await press(".vt-view");
          await app.until("!!document.querySelector('.u-menu')", 5000);
          await pressWords(".u-menu", "Select items");
          await app.until("!!document.querySelector('.vt-led[data-pick]')", 5000);
        }
        for (const n of SYNC ? ["1p/aws-console", "1p/figma", "1p/github"] : ["AWS_CONSOLE_LOGIN", "FIGMA_LOGIN", "GITHUB_LOGIN"]) await app.run(`(document.querySelector('[data-secret="${n}"] .vt-ck input').click(), true)`);
        await app.run(`(document.querySelector('.vt-root').scrollTop = 0, document.activeElement?.blur(), true)`);
      });
      // The most the bar ever says: some with a grant and one with none, all the owner's own, so Delete too.
      await take("bulk-mixed", async () => (await open(), await vault(), await pickMixed()));
      // (On an iPad upright the open item stands in the table's place, the bar with it.)
      if (/^(desk|land)$/.test(f.name)) await take("bulk-split", async () => (await open(), await vault(), await vault("SOFTWARE_CARD"), await pickMixed(), await sleep(300)));
      await take("bulk-delete", async () => (await open(), await vault(), await pickMixed(), await pressWords(".vt-bulk", "Delete"), await app.until("!!document.querySelector('.u-confirm')", 5000)));
      // A synced login with its own access, kept to one website: what a reset lets go, its website limits among it.
      if (SYNC) await take("reset", async () => {
        await open();
        await vault();
        await vault("1p/vercel");
        await app.until("!!document.querySelector('[data-vault=access] #vt-ad-in')", 10_000);
        const at = await app.run(`({ sites: document.querySelector("#vt-ad-in").closest(".vt-tf").textContent, home: !!document.querySelector("[data-grant=home]") })`);
        if (!at.sites.includes("vercel.com")) throw new Error("no website is listed: " + J(at));
        await pressWords("[data-vault=access]", "Reset to source default");
        await app.until("!!document.querySelector('.u-confirm')", 5000);
        const said = await app.run("document.querySelector('.u-confirm').innerText");
        const lead = at.home ? "Also clears Home access, project access and website limits." : "Also clears project access and website limits.";
        if (!said.includes("Reset to source default?") || !said.includes(lead)) throw new Error("the reset asks " + J(said));
      });
      await open();
      if (SYNC) await take("sources", async () => (await open(), await vault("sources").catch(() => null), await app.until("!!document.querySelector('.vt-table-src, .vt-rows')", 10_000)));
      await open();
      await take("replace", async () => {
        await vault("STRIPE_LIVE_KEY");
        await press(".vt-edit-b");
        await app.until("!!document.querySelector('.vt-replace .vf-in')", 10_000);
      });
      await open();
      await take("ask", () => ask(world.asks.find));
      await take("ask-type", async () => (await ask(world.asks.find), await type(FIND, "git"), await toFinder()));
      await take("ask-picked", async () => (await ask(world.asks.find), await press(".main.akv .vfd-r[data-name=STRIPE_LIVE_KEY]"), await sleep(300)));
      if (f.name === "phone") await take("ask-all", async () => (await ask(world.asks.find), await press(".main.akv .vfd-all"), await sleep(300), await toFinder()));
      await take("ask-exact", () => ask(world.asks.exact));
      await take("ask-new", async () => (await ask(world.asks.find), await pressWords(".main.akv .um-secret-seg", "New value")));
      await take("card", async () => {
        await goTo({ project: world.project, screen: { kind: "thread", id: world.thread } });
        await app.until(`!!document.querySelector('.um-secret-inl .vfd')`, 20_000);
        await sleep(400);
        await app.run(`(document.querySelector('.um-secret-inl .vfd').scrollIntoView({ block: "center" }), true)`);
      });
      await take("spend", () => ask(world.asks.spend, ".vi-row"));
      await take("picker", async () => {
        await goTo({ project: world.project, screen: { kind: "thread", id: world.plain } });
        await app.until("!!document.querySelector('.comp [contenteditable=true], .comp textarea')", 20_000);
        await app.run("(document.querySelector('.comp [contenteditable=true], .comp textarea').focus(), true)");
        await app.send("Input.insertText", { text: "/vault" });
        await sleep(500);
        for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
        await app.until("!!document.querySelector('.vpk [data-secret]')", 10_000);
        await type(".vpk-f input", "stripe");
      });
      // The whole way, on an ask of its own: found by typing, sent, and what the hub then holds.
      if (first || f.name === "phone") await take("sent", async () => {
        const id = world.raise(`Stripe key ${of}`, "The payout check needs it.", [{ id: "s", kind: "secret", name: "STRIPE_SECRET_KEY", what: "A Stripe key that can read payouts", service: "Stripe" }]);
        await sleep(400);
        await ask(id);
        if (await app.run("!!document.querySelector('.main.akv .vfd-r[aria-selected=true]')")) throw new Error("something was picked for the member");
        await type(FIND, "stripe test");
        await app.run(`(document.querySelector(${J(FIND)}).dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })), true)`);
        await sleep(300);
        await press(".main.akv .um-secret-acts .u-btn.pri");
        await app.until("!!document.querySelector('.main.akv .um-secret[data-mode=sealed]')", 15_000);
        const v = rows(app.hub, "ask").find((a) => a.id === id)?.parts?.[0]?.answer?.value;
        if (v?.kept !== "STRIPE_TEST_KEY") throw new Error(`the hub holds ${J(v)}`);
      });
      first = false;
    }
  } finally {
    await app.close();
  }
}
writeFileSync(join(OUT, `${TAG}audit.json`), J(audit, null, 1));
console.log(`${audit.length} shots, ${audit.filter((a) => a.findings.length).length} with findings, ${audit.filter((a) => a.errors.length).length} with errors, ${failed.length} stopped${failed.length ? `: ${failed.join(", ")}` : ""}`);
process.exit(failed.length ? 1 : 0);
