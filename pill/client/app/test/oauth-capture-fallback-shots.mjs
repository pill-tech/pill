// An account's sign-in whose port is taken here ("Port 1455 in use"), its link pasted by hand, in the built app on a real
// hub told to offer the capture (`feat:oauth_loopback_capture`), in Playwright's Chromium and WebKit: desktop 1440x900
// with a mouse, tablet 834x1194 and phone 390x844 with a finger, Ink and Paper. What the Linux app (WebKitGTK) once drew
// wrong is measured in each: the fold's chevron as a black 300x150 and the link's field at a browser's 20 letters, both
// left to rules of a board's `@scope (.bd)`.
//
//   port-in-use     Codex's page of Models, the fallback      token-open   its fold open, a token's fields
//   help            the "Not working?" sheet of one that waits
//   guide           the setup guide's Connect (`.s10g`), the same fallback
//
// `--no-scope`: every `@scope (.bd)` of the app's sheets matches nothing, as an engine without it (or that misses it)
// draws the app; only what is measured is asked of it. Exits 1 when a measure or a picture is not as asked.
// `--engine webkitgtk`: the Linux app's own engine (its MiniBrowser, oauth-capture-webkitgtk.mjs), the desktop alone. No
// board's scope reaches inside an open <details> there, which neither Playwright's WebKit nor `--no-scope` shows whole.
//
//   PLAYWRIGHT_DIR=… node test/oauth-capture-fallback-shots.mjs <folder> [--engine chromium|webkit] [--no-scope] [--dist <built app>]
//   GDK_SCALE=2 xvfb-run -a -s "-screen 0 3200x2400x24" node test/oauth-capture-fallback-shots.mjs <folder> --engine webkitgtk
// (PLAYWRIGHT_DIR: a folder where `npm i playwright && npx playwright install --with-deps chromium webkit` ran; for
// webkitgtk, `apt-get install webkit2gtk-driver xvfb`.)

import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseAppPort } from "./browser.mjs";
import { DEVICE } from "./oauth-capture-device.mjs";
import { webkitgtk, withScript } from "./oauth-capture-webkitgtk.mjs";

const J = JSON.stringify;
const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const args = process.argv.slice(2);
const arg = (name) => (args.includes(name) ? args[args.indexOf(name) + 1] : undefined);
const out = resolve(args[0] && !args[0].startsWith("--") ? args[0] : "/tmp/oauth-capture-fallback");
const engine = arg("--engine") ?? "chromium";
const noScope = args.includes("--no-scope");
const gtk = engine === "webkitgtk";
if (gtk && noScope) throw new Error("--no-scope is Playwright's engines' alone");
mkdirSync(out, { recursive: true });

const IPHONE = "Mozilla/5.0 (iPhone; CPU iPhone OS 19_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/19.0 Mobile/15E148 Safari/604.1";
const IPAD = "Mozilla/5.0 (iPad; CPU OS 19_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/19.0 Mobile/15E148 Safari/604.1";
const VIEWS = [["desktop", 1440, 900], ["tablet", 834, 1194, IPAD], ["phone", 390, 844, IPHONE]].filter(([view]) => !gtk || view === "desktop");

/** What of the panel under `root` is measured: its fold's chevron, its link's field, every icon, and the page's width. */
const MEASURE = (root) => `(() => {
  const root = document.querySelector(${J(root)});
  const seen = (e) => e.getClientRects().length > 0 && getComputedStyle(e).visibility !== 'hidden';
  const r1 = (v) => Math.round(v * 10) / 10;
  const size = (e) => { const r = e.getBoundingClientRect(); return { w: r1(r.width), h: r1(r.height) }; };
  const drawn = (e) => { const s = getComputedStyle(e); return { ...size(e), fill: s.fill, stroke: s.stroke }; };
  const face = (e) => { const s = getComputedStyle(e); return { ground: s.backgroundColor, round: parseFloat(s.borderTopLeftRadius), pad: parseFloat(s.paddingLeft), line: s.borderTopWidth }; };
  const pair = (f) => { const i = f.querySelector('input'), a = size(f), b = size(i); return { fldW: a.w, fldH: a.h, inputW: b.w, inputH: b.h, words: i.placeholder, cut: i.scrollWidth > i.clientWidth, border: getComputedStyle(i).borderTopWidth, hint: getComputedStyle(i, '::placeholder').color, ...face(f) }; };
  // The device code's Copy is another way in's, so its icon is measured where that would stand.
  const row = root.querySelector('.acx')?.appendChild(Object.assign(document.createElement('div'), { className: 'acx-code-row', innerHTML: '<button class="btn ton acx-cp"><svg class="ic s"><use href="#i-copy"></use></svg>Copy</button>' }));
  const copy = row ? drawn(row.querySelector('svg')) : null;
  row?.remove();
  return {
    chevrons: [...root.querySelectorAll('.psx > summary > .ic')].filter(seen).map(drawn),
    link: [...root.querySelectorAll('.acx-open > .fld')].filter(seen).map(pair)[0] ?? null,
    fields: [...root.querySelectorAll('.stf .fld:has(input)')].filter(seen).map(pair),
    icons: [...root.querySelectorAll('svg.ic, svg.u-ic')].filter(seen).map(drawn),
    marks: [...root.querySelectorAll('.psxb .inf')].filter(seen).map(face), quiet: (() => { const i = root.appendChild(document.createElement('i')); i.style.color = 'var(--u-text-2)'; const c = getComputedStyle(i).color; i.remove(); return c; })(),
    copy, coarse: matchMedia('(pointer: coarse)').matches, scoped: typeof CSSScopeRule !== 'undefined',
    sideways: document.documentElement.scrollWidth - innerWidth,
  };
})()`;

const clear = (c) => c === "transparent" || /, 0\)$/.test(c);
const notes = [];
const wrong = [];
function hold(name, m, want) {
  const bad = [];
  const line = (what, i) => {
    if (!(i.w <= 18 && i.h <= 18 && i.w >= 10 && i.h >= 10)) bad.push(`${what} ${i.w}x${i.h}`);
    if (i.fill !== "none") bad.push(`${what} filled ${i.fill}`);
    if (!i.stroke || i.stroke === "none") bad.push(`${what} has no stroke`);
  };
  const fills = (what, f) => {
    if (!(f.inputW >= f.fldW - 36)) bad.push(`${what}: its input is ${f.inputW} of the pill's ${f.fldW}`);
    if (f.cut) bad.push(`${what}: "${f.words}" is cut`);
    if (f.border !== "0px") bad.push(`${what}: a line round its input`);
    if (clear(f.ground) || f.round < 16 || f.pad < 12) bad.push(`${what}: no pill (${f.ground}, ${f.round} round, ${f.pad} in)`);
    // WebKitGTK gives a hint's own colour to nobody who asks: the picture shows it.
    if (!gtk && f.hint !== m.quiet) bad.push(`${what}: its hint is ${f.hint}, not ${m.quiet}`);
  };
  if (want.chevron && !m.chevrons.length) bad.push("no chevron");
  for (const c of m.chevrons) line("the chevron", c);
  if (m.copy) line("Copy's icon", m.copy);
  for (const i of m.icons) if (i.w > 24 || i.h > 24) bad.push(`an icon ${i.w}x${i.h}`);
  if (want.link) {
    if (!m.link) bad.push("no field for the link");
    else {
      if (m.link.words !== "Paste the link you land on") bad.push(`its words are "${m.link.words}"`);
      fills("the link", m.link);
    }
  }
  if (want.fields && m.fields.length < want.fields) bad.push(`${m.fields.length} fields, not ${want.fields}`);
  for (const f of m.fields) fills(`"${f.words}"`, f);
  for (const k of m.marks) if (k.line !== "0px" || !clear(k.ground)) bad.push(`the info mark is the browser's own button (${k.line}, ${k.ground})`);
  if (m.sideways > 0) bad.push(`sideways ${m.sideways}px`);
  notes.push({ name, ...m, wrong: bad });
  const c = m.chevrons[0];
  console.log(`${name}: ${bad.length ? `FAIL ${bad.join("; ")}` : "ok"} | chevron ${c ? `${c.w}x${c.h} fill ${c.fill} stroke ${c.stroke}` : "-"} | link ${m.link ? `${m.link.inputW} of ${m.link.fldW}` : "-"} | copy ${m.copy ? `${m.copy.w}x${m.copy.h} ${m.copy.fill}` : "-"} | sideways ${m.sideways} | coarse ${m.coarse}`);
  if (bad.length) wrong.push(`${name}: ${bad.join("; ")}`);
}

const dir = mkdtempSync(join(tmpdir(), "pill-oac-fallback-"));
let demo, browser;
try {
  const launcher = gtk ? webkitgtk : createRequire(join(resolve(process.env.PLAYWRIGHT_DIR ?? "."), "package.json"))("playwright")[engine];
  // WebKitGTK's driver runs nothing before a page's own scripts: the app is served with the bridge written into its page.
  const dist = gtk ? withScript(resolve(arg("--dist") ?? resolve(here, "../dist")), join(dir, "dist"), `globalThis.__PILL_TEST__ = true;\n${DEVICE}`) : arg("--dist") && resolve(arg("--dist"));
  demo = spawn(process.execPath, [resolve(here, "../demo/run.mjs"), "--port", "0", "--dir", join(dir, "demo"), "--quiet", ...(dist ? ["--dist", dist] : [])], {
    stdio: ["ignore", "pipe", "pipe"],
    env: { ...process.env, PILL_DEMO_HUB_ENV: J({ PILL_HUB_FEATURES: "oauth_loopback_capture,onboarding_flow" }) },
  });
  let said = "";
  demo.stderr.on("data", (d) => (said += d));
  const port = await new Promise((res, rej) => {
    let text = "";
    demo.stdout.on("data", (d) => {
      text += d;
      const p = parseAppPort(text);
      if (p) res(p);
    });
    demo.on("error", rej);
    demo.on("exit", (c) => rej(new Error(`the demo stopped (${c}): ${said.slice(-2000)}`)));
  });
  const cmd = (name, a) => execFileSync(HUB, ["cmd", name, J(a), "--data", join(dir, "demo", "hub")], { stdio: "ignore" });
  const forget = () => {
    try {
      cmd("account.remove", { account: "codex" });
    } catch {
      // None there yet.
    }
  };
  // Unhinted: a headless Chromium's hinting closes the spaces between words.
  browser = await launcher.launch(engine === "chromium" ? { args: ["--font-render-hinting=none"] } : {});
  console.log(`${engine} ${browser.version()}${noScope ? ", no @scope (.bd)" : ""}`);

  for (const [view, width, height, userAgent] of VIEWS) {
    const finger = !!userAgent;
    for (const mode of ["ink", "paper"]) {
      const tag = `${view}-${mode === "ink" ? "dark" : "light"}`;
      const context = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: 2, colorScheme: mode === "ink" ? "dark" : "light", serviceWorkers: "block", ...(finger ? { userAgent, hasTouch: true, isMobile: true } : {}) });
      const page = await context.newPage();
      const file = (name) => `${name}-${tag}${engine === "chromium" ? "" : `-${engine}`}${noScope ? "-no-scope" : ""}`;
      const until = (js, timeout = 15_000) => page.waitForFunction(js, null, { timeout });
      const press = async (re) => {
        const b = `[...document.querySelectorAll('.u-sheet, .onb, .us-page')].flatMap((r) => [...r.querySelectorAll('button, summary, a.btn')]).filter((b) => b.getClientRects().length && getComputedStyle(b).visibility !== 'hidden' && !b.disabled && ${re}.test(b.textContent.trim())).at(-1)`;
        await until(`!!(${b})`);
        await page.evaluate(`(() => { const b = ${b}; b.scrollIntoView({ block: 'center' }); b.click(); })()`);
      };
      const shot = async (name, root, want) => {
        // Still: an eased turn or a sheet's rise over.
        await page.waitForTimeout(500);
        hold(file(name), await page.evaluate(MEASURE(root)), want);
        await page.screenshot({ path: join(out, `${file(name)}.png`) });
      };
      const open = async (hash) => {
        forget();
        await page.goto("about:blank");
        await page.goto(`http://127.0.0.1:${port}/?mode=${mode}#/`);
        await until("typeof __pill !== 'undefined' && __pill.the().status.caughtUp === true && !!document.querySelector('.col, .main')", 60_000);
        if (hash) {
          await page.evaluate(`(location.hash = ${J(hash)}, true)`);
          await until("!!document.querySelector('.us-page #us-t')?.textContent", 20_000);
        }
        await page.waitForTimeout(400);
      };
      const paste = (root) => until(`(() => { const r = document.querySelector(${J(root)}); return !!r?.querySelector('.acx-open input') && r.querySelector('.oac .u-chip')?.textContent.trim() === 'Port 1455 in use'; })()`, 20_000);
      try {
        // Signed in as a browser first, the demo's own page of this machine: an app with no hub kept asks to be paired.
        await context.addInitScript({ content: "globalThis.__PILL_TEST__ = true;" });
        await page.goto(`http://127.0.0.1:${port}/`);
        await until("typeof __pill !== 'undefined' && __pill.the().status.caughtUp === true && !!localStorage.getItem('pill.hub')", 60_000);
        await context.addInitScript({ content: DEVICE });
        if (noScope)
          await page.route(/\.css(\?|$)/, async (route) => {
            const r = await route.fetch();
            await route.fulfill({ response: r, body: (await r.text()).replace(/@scope\s*\(\s*\.bd\s*\)/g, "@scope (.no-such-board)") });
          });
        cmd("harness.set_auth", { harness: "codex", mode: "account" });

        await open("#/settings/models/codex");
        await page.evaluate("(__oac.taken.push(1455), true)");
        await press("/^Sign in$/");
        if (finger) await press("/^Open the sign-in page$/");
        await paste(".us-page");
        await shot("port-in-use", ".us-page", { chevron: true, link: true });
        await press("/^Use a token or auth file$/");
        await until("!!document.querySelector('.us-page .psx[open] .psxb input')");
        await shot("token-open", ".us-page", { chevron: true, fields: 2 });

        await open("#/settings/models/codex");
        await press("/^Sign in$/");
        if (finger) await press("/^Open the sign-in page$/");
        await until("__oac.open().length === 1");
        await page.waitForTimeout(300);
        await page.evaluate("__oac.late()");
        await press("/^Not working\\?$/");
        await until("!!document.querySelector('.u-sheet .um-int-steps input')");
        await shot("help", ".u-sheet", {});

        await open("");
        await page.evaluate("(__oac.taken.push(1455), __pill.onboarding.open('harnesses'), true)");
        const row = ".onb .onb-hr[data-harness=codex]";
        await until(`!!document.querySelector('${row}')`, 20_000);
        await page.evaluate(`(() => { const b = document.querySelector('${row} .onb-hb'); if (b.getAttribute('aria-expanded') !== 'true') b.click(); })()`);
        await until(`!!document.querySelector('${row} .acx-acct')`);
        await press("/^Sign in with /");
        if (finger) await press("/^Open the sign-in page$/");
        await paste(row);
        await page.evaluate(`document.querySelector('${row}').scrollIntoView({ block: 'center' })`);
        await shot("guide", row, { chevron: true, link: true });
      } catch (e) {
        wrong.push(`${file("walk")}: ${String(e.message ?? e).slice(0, 400)}`);
        console.log(`${file("walk")}: FAIL ${String(e.message ?? e).slice(0, 400)}\n  it said: ${String(await page.evaluate("document.body.innerText").catch(() => "")).replace(/\s+/g, " ").slice(0, 700)}`);
        await page.screenshot({ path: join(out, `${file("failed")}.png`) }).catch(() => {});
      } finally {
        await context.close();
      }
    }
  }
} finally {
  await browser?.close();
  if (demo && demo.exitCode === null) {
    const gone = new Promise((r) => demo.on("exit", r));
    demo.kill("SIGTERM");
    await Promise.race([gone, new Promise((r) => setTimeout(r, 10_000))]);
  }
  rmSync(dir, { recursive: true, force: true });
}
writeFileSync(join(out, `measures-${engine}${noScope ? "-no-scope" : ""}.json`), `${J(notes, null, 1)}\n`);
console.log(wrong.length ? `not as asked:\n  ${wrong.join("\n  ")}` : `every measure as asked (${notes.length})`);
process.exitCode = wrong.length ? 1 : 0;
