#!/usr/bin/env node
// What an ask says when its answer and what is kept under its name are past what one secret holds, on the real app and a
// real hub: a login with 32 websites answered with another, a custom secret with other fields answered past 16, and one
// with a long value answered with another. Each at Desktop (1440x900, mouse), Tablet (834x1194, finger) and Phone
// (390x844, finger), in Dark (ink) and Light (paper), and held to its words, their place on
// the screen, the page's width and what stays typed. The first also on its card in the thread, on the Phone.
//
//   CHROME=/path/to/chrome node test/secret-over-limit-shots.mjs --out /tmp/over-limit
//
// Every name and value is made up.

import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { openApp } from "./browser.mjs";
import { J, cmd, rows, sleep } from "./asks-interactive-world.mjs";

const argv = process.argv.slice(2);
const OUT = argv.includes("--out") ? argv[argv.indexOf("--out") + 1] : "/tmp/over-limit";
mkdirSync(OUT, { recursive: true });

const FRAMES = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
const LONG = "x".repeat(40 * 1024);
const custom = (fields) => J({ fields });
const CASES = [
  {
    state: "websites",
    name: "SUPPLIER_LOGIN",
    kind: "password",
    kept: J({ username: "accounts@example.com", password: "sample-kept-0123", urls: Array.from({ length: 32 }, (_, i) => `https://site${i + 1}.example.com`) }),
    part: { what: "The supplier portal's login", secret_kind: "password" },
    typed: { username: "accounts@example.com", password: "sample-new-0123", url: "https://portal.example.org" },
    says: "SUPPLIER_LOGIN already has 32 websites, the most a login can hold. Leave the website blank, or remove one in Settings, Vault.",
    keeps: true,
  },
  {
    state: "fields",
    name: "BANK_DETAILS",
    kind: "custom",
    kept: custom(Object.fromEntries(Array.from({ length: 15 }, (_, i) => [`field${i + 1}`, "kept"]))),
    part: { what: "The bank's sign-in", secret_kind: "custom", fields: [{ key: "user", label: "User number", input: "text" }, { key: "pin", label: "PIN", input: "secret" }] },
    typed: { user: "1234567", pin: "0000" },
    says: /^With what BANK_DETAILS already holds, this is over 16 fields\. .+ has to ask for another name\.$/,
    keeps: false,
  },
  {
    state: "size",
    name: "SERVER_KEYS",
    kind: "custom",
    kept: custom({ first: LONG }),
    part: { what: "The server's second key", secret_kind: "custom", fields: [{ key: "second", label: "Second key", input: "secret" }] },
    typed: { second: LONG },
    says: "With what SERVER_KEYS already holds, this is over 64 KB. Use a shorter value.",
    keeps: true,
  },
];

const app = await openApp({ width: 1440, height: 900, hover: true });
const faults = [];
let n = 0;
try {
  const thread = rows(app.hub, "thread").find((t) => t.title === "Weekend plans" && !t.project)?.id;
  if (!thread) throw new Error("the seeded thread is not there");
  for (const c of CASES) {
    cmd(app.hub, "secret.save", { name: c.name, kind: c.kind, value: c.kept });
    const title = `Update ${c.name}`;
    cmd(app.hub, "ask.raise", { thread, title, context: "The monthly bills are due this week, and paying them needs this.", parts: [{ id: "s", kind: "secret", name: c.name, ...c.part }] });
    c.ask = rows(app.hub, "ask").find((a) => a.title === title && a.state === "open")?.id;
    if (!c.ask) throw new Error(`"${title}" was not asked`);
  }
  // Where the composer begins, in a thread; the 28px over it is its fade (thread-reading.css).
  const desk = "document.querySelector('#msg').closest('.th').querySelector(':scope > .desk').getBoundingClientRect().top";
  // One case on one screen: `root`, the part as the page finds it (the ask's page, or its card in the thread).
  const take = async (at, c, mode, hash, root) => {
    const inThread = hash.startsWith("/t/");
    // Another address first: the same one again is no navigation, and what was typed would stay.
    await app.send("Page.navigate", { url: "about:blank" });
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#${hash}` });
    await app.until(`document.documentElement.dataset.mode === ${J(mode)} && !!${root}?.querySelector('.um-secret')`, 30_000);
    await sleep(600);
    // One kept already opens on From vault.
    await app.run(`(() => { const b = [...${root}.querySelectorAll('.um-secret-seg button, .um-secret-seg [role=radio]')].find((x) => x.textContent.trim() === "New value"); b?.click(); return !!b; })()`);
    await app.until(`!!${root}.querySelector('.um-secret-typed:not([hidden]) .vf-in')`, 10_000);
    for (const [key, text] of Object.entries(c.typed)) {
      await app.run(`(${root}.querySelector(${J(`.um-secret-typed [data-key="${key}"] .vf-in`)}).focus(), true)`);
      await app.send("Input.insertText", { text });
    }
    await sleep(200);
    if (inThread) {
      // Scrolled by hand until the button stands just above the composer: what comes under it starts out of sight.
      await app.run("(document.activeElement?.blur(), true)");
      await sleep(2_500);
      const gap = `(${desk} - ${root}.querySelector('.um-secret-bar .u-btn.pri').getBoundingClientRect().bottom)`;
      for (let i = 0; i < 12 && Math.abs((await app.run(gap)) - 6) > 4; i++) {
        await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: 195, y: 300, deltaX: 0, deltaY: Math.round(6 - (await app.run(gap))) });
        await sleep(400);
      }
      const stands = await app.run(gap);
      if (stands < 0 || stands > 24) faults.push(`${at}: the button is ${stands}px over the composer`);
    }
    await app.run(`(${root}.querySelector('.um-secret-bar .u-btn.pri').click(), true)`);
    await app.until(`!!document.querySelector(".um-secret-rs .u-btn.danger")`, 10_000);
    await sleep(300);
    await app.run(`(document.querySelector(".um-secret-rs .u-btn.danger").click(), true)`);
    const line = `${root}?.querySelector('.um-secret-bar .um-secret-err:not([hidden])')`;
    await app.until(`!!${line}?.textContent.trim()`, 20_000);
    await sleep(600);
    const said = await app.run(`${line}.textContent.trim()`);
    if (typeof c.says === "string" ? said !== c.says : !c.says.test(said)) faults.push(`${at}: says ${J(said)}`);
    const seen = await app.run(`(() => { const e = ${line}; const r = e.getBoundingClientRect(); const on = (y) => e.contains(document.elementFromPoint(r.left + 8, y)); return r.top >= 0 && r.bottom <= ${inThread ? `${desk} - 28` : "innerHeight"} && on(r.top + 3) && on(r.bottom - 3); })()`);
    if (!seen) faults.push(`${at}: its words are not on the screen`);
    const left = await app.run(`[...${root}.querySelectorAll('.um-secret-typed .vf-in')].filter((e) => e.value).length`);
    if (left !== (c.keeps ? Object.keys(c.typed).length : 0)) faults.push(`${at}: ${left} fields still hold something`);
    if (await app.run("document.documentElement.scrollWidth > innerWidth + 1")) faults.push(`${at}: sideways scroll`);
    await app.shot(join(OUT, `${at}.png`));
    n++;
  };
  const MODES = [["ink", "dark"], ["paper", "light"]];
  for (const f of FRAMES) {
    await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: f.finger });
    if (f.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const [mode, light] of MODES) for (const c of CASES) await take(`${c.state}-${f.name}-${light}`, c, mode, `/inbox/${c.ask}`, `document.querySelector(${J(`.main.akv[data-ask="${c.ask}"]`)})`);
  }
  // Its card in the thread, on the Phone still.
  const [card] = CASES;
  for (const [mode, light] of MODES) await take(`${card.state}-thread-phone-${light}`, card, mode, `/t/${thread}`, `[...document.querySelectorAll('.um-secret-inl')].find((x) => x.textContent.includes(${J(card.name)}))`);
} finally {
  await app.close();
}
console.log(`secret-over-limit-shots: ${n} shots in ${OUT}`);
for (const fault of faults) console.log(`  ✖ ${fault}`);
process.exit(faults.length || n !== (FRAMES.length * CASES.length + 1) * 2 ? 1 : 0);
