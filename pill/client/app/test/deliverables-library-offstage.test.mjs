// A file made to take for ever to draw never holds up the app (`src/deliverables/library/offstage.ts`, `still.ts`): the
// Library's own build of what draws an SVG file and a web page, on a page and a drawing frame served as a hub serves them
// (front.rs `APP_CSP`, `SANDBOX_FRAME_CSP`, `SANDBOX_DRAW_ISOLATION`), given files each of which once stopped a browser
// for seconds to minutes (Review 4 of the Library). Two hosts: one with the frame's page, and one from before it.
//
// Part of `npm test`'s browser lane, in Chromium, whose frames run apart. The app's own thread draws in the others:
// `PLAYWRIGHT_DIR=<folder with node_modules/playwright> BROWSER=webkit` (or firefox) runs it there.

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { BROWSER, launchBrowser } from "./playwright-launch.mjs";
import { load } from "./ts.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const FRONT = readFileSync(resolve(HERE, "../../../crates/hub/src/front.rs"), "utf8");
const said = (re) => re.exec(FRONT)?.slice(1) ?? assert.fail(`${re} in front.rs`);
const [APP_CSP] = said(/pub const APP_CSP: &str = "([^"]+)";/);
const [FRAME_CSP] = said(/pub const SANDBOX_FRAME_CSP: &str = "([^"]+)";/);
const [ISOLATION, ISOLATED] = said(/pub const SANDBOX_DRAW_ISOLATION: \(&str, &str\) = \("([^"]+)", "([^"]+)"\);/);
const page = (name) => readFileSync(resolve(HERE, `../public/sandbox/${name}.html`), "utf8");

const times = (n, of) => Array.from({ length: n }, (_, i) => of(i)).join("");
const DOTS = "border:1px dotted #000;border-radius:9px";
/** The files of Review 4 (P2-2), each a page's styles and what is in it. */
const HARM = {
  "dots round boxes tall by what is in them": `<style>b,i{display:block}b{${DOTS}}i{height:900000px}</style>${"<b><i></i></b>".repeat(2_600)}`,
  "dots round boxes tall by where they end": `<style>b{position:absolute;top:0;bottom:-900000px;width:9px;${DOTS}}</style>${"<b></b>".repeat(2_600)}`,
  "dots round boxes tall by their letters": `<style>b{display:block;font-size:1000px;height:150em;${DOTS}}</style>${"<b></b>".repeat(2_600)}`,
  "dots round boxes wide by a rule of its own": `<style>b{display:block;height:9px;${DOTS}}b{min-width:900000px}</style>${"<b></b>".repeat(2_600)}`,
  "one rule that looks through all there is": `<style>*:has(~ .x0 ~ *){top:0}</style>${"<i></i>".repeat(5_900)}`,
  "a long quote, twenty-two times each": `<style>q{quotes:"${"W".repeat(244)}" "x"}q::before{content:${"open-quote ".repeat(22)}}</style>${"<q></q>".repeat(5_900)}`,
  "a long way to count, nineteen times each": `<style>@counter-style w{system:cyclic;symbols:"${"W".repeat(4_000)}"}b::before{content:${"counter(a,w) ".repeat(19)}}</style>${"<b></b>".repeat(5_900)}`,
  "a long hyphen at each of many breaks": `<style>p{width:1px;hyphenate-character:"${"W".repeat(250)}"}</style><p>${"a\u00ad".repeat(350_000)}</p>`,
  "a grid's line by a power": `<style>:root{--n:pow(10,6)}p{display:grid}b{grid-area:var(--n)/var(--n)}</style>${"<p><b></b></p>".repeat(1_350)}`,
  "a grid's line by a division": `<style>:root{--n:calc(1 / .000001)}p{display:grid}b{grid-area:var(--n)/var(--n)}</style>${"<p><b></b></p>".repeat(900)}`,
  "words that each break the line": `<style>p{width:1px;word-break:break-all}</style><p>${"a ".repeat(1_000_000)}</p>`,
  "as many tracks as there is room for, both ways": `<style>p{display:grid;width:3000px;height:3000px;grid-template:repeat(auto-fill,1px)/repeat(auto-fill,1px)}</style>${"<p>x</p>".repeat(2_900)}`,
};
/** What was refused with them before, or is like it, and draws in no time. */
const ORDINARY = {
  "sixty rules that ask what is in an element": `<style>${times(60, (i) => `.c${i}:has(> svg){padding:4px}`)}.c1{background:#def}</style>${'<div class="c1"><b>One</b><i>Two</i></div>'.repeat(300)}`,
  "a day in minutes": `<style>.d{display:grid;grid-template-rows:repeat(1440, 1px)}.d b{background:#38c}</style><div class="d">${times(12, (i) => `<b style="grid-row:${i * 30 + 1}/span 25">Call ${i}</b>`)}</div>`,
  "a side that goes all the way down": `<style>main{display:grid;grid-template-columns:200px 1fr}nav{grid-row:1 / span 999;background:#123;color:#fff}</style><main><nav>Menu</nav>${"<p>Some words on it</p>".repeat(40)}</main>`,
  "a dashed line down four thousand points": `<style>.t{height:4000px;border-left:3px dashed #38c;padding:9px}</style><div class="t">${"<p>Some words on it</p>".repeat(20)}</div>`,
  "cards in as many columns as there is room for": `<style>.g{display:grid;gap:9px;grid-template-columns:repeat(auto-fill,minmax(220px,1fr))}.g b{background:#38c;height:90px}</style><div class="g">${"<b>Card</b>".repeat(30)}</div>`,
};
const htmlOf = (inside) => `<!doctype html><title>Made to harm</title><p>Some words on it</p>${inside}`;
const svgOf = (inside) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 760 500"><rect width="300" height="200" fill="#38c"/><foreignObject width="760" height="500"><div xmlns="http://www.w3.org/1999/xhtml">${inside}</div></foreignObject></svg>`;
const ICON = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="" width="24" height="24"><path d="M4 4h16v16H4z" fill="#38c"/></svg>';
/** Billions of parts in a few lines: gigabytes, wherever it is drawn. */
const MANY = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 9 9"><defs><g id="a0"><path d="M0 0h1v1z"/></g>${times(12, (i) => `<g id="a${i + 1}">${`<use href="#a${i}"/>`.repeat(10)}</g>`)}</defs><use href="#a12"/></svg>`;

/** The Library's build of what draws a file, as the app's own build makes it: its scripts and what they fetch, by address. */
async function built() {
  const entry = join(mkdtempSync(join(tmpdir(), "pill-offstage-")), "entry.ts");
  const src = (p) => JSON.stringify(resolve(HERE, "../src", p));
  writeFileSync(entry, `export { sitPicture, sitSite } from ${src("deliverables/library/darkroom.ts")};\nexport { offstage } from ${src("deliverables/library/offstage.ts")};\n`);
  const { build } = await import("vite");
  const out = await build({
    configFile: false,
    logLevel: "silent",
    root: resolve(HERE, ".."),
    publicDir: false,
    worker: { format: "es" },
    build: { write: false, minify: true, target: "es2022", modulePreload: false, rolldownOptions: { input: entry, preserveEntrySignatures: "strict", output: { entryFileNames: "bundle.js" } } },
  });
  return new Map((Array.isArray(out) ? out[0] : out).output.map((o) => [`/${o.fileName}`, o.type === "chunk" ? o.code : o.source]));
}

const HOST_JS = `
import * as b from "/bundle.js";
const beats = [];
setInterval(() => beats.push(performance.now()), 10);
/** The longest the app was held up since \`from\`. */
window.heldSince = (from) => { const b = [from, ...beats.filter((t) => t > from), performance.now()]; return Math.round(Math.max(...b.slice(1).map((t, i) => t - b[i]))); };
window.draw = async (kind, name, text, { abortAfter } = {}) => {
  const ctl = new AbortController();
  const bytes = new TextEncoder().encode(text);
  let late = false;
  const s = { name, ext: kind, mime: kind === "svg" ? "image/svg+xml" : "text/html", url: "", streams: false, size: bytes.length, signal: ctl.signal, bytes: async () => bytes, hold: (u) => u, timed: (run) => run(), late: () => (late = true) };
  if (abortAfter !== undefined) setTimeout(() => ctl.abort(), abortAfter);
  const from = performance.now();
  const got = await (kind === "svg" ? b.sitPicture(s) : b.sitSite(s)).catch((e) => ({ k: e.constructor.name === "DOMException" ? e.name : "refused", why: String(e) }));
  const took = Math.round(performance.now() - from);
  await new Promise((r) => setTimeout(r, 60));
  return { k: got.k, title: got.title ?? "", src: got.src ?? "", late, took, held: window.heldSince(from) };
};
/** Whether this browser draws a file apart from the app. */
window.apart = async () => (await b.offstage(new AbortController().signal, async () => true)) === true;
/** A View's frame: how long it takes to answer. */
window.view = () => new Promise((ok) => {
  const f = document.createElement("iframe");
  f.sandbox = "allow-scripts";
  const channel = "0123456789abcdef01234567";
  addEventListener("message", (e) => {
    if (e.source !== f.contentWindow || e.source === null) return;
    if (e.data.type === "pill-frame-ready") f.contentWindow.postMessage({ type: "pill-frame-doc", channel, html: "<script>onmessage = () => parent.postMessage({ pong: 1 }, '*'); parent.postMessage({ up: 1 }, '*')</" + "script>" }, "*");
    if (e.data.up) ok(() => new Promise((r) => { const at = performance.now(); addEventListener("message", function on(e) { if (e.data?.pong) (removeEventListener("message", on), r(Math.round(performance.now() - at))); }); f.contentWindow.postMessage(1, "*"); }));
  });
  f.src = "/sandbox/frame.html#" + channel;
  document.body.append(f);
});
window.up = true;
`;

/** The frame's script is put in its page as it was built: it must import and export nothing. */
const scriptOf = (files) => [...files].find(([path]) => /offstage\.frame/.test(path) && path.endsWith(".js"))?.[1].toString();

let browser;
const hosts = [];
/** Pages of the app on a host with the drawing frame's page, and on one from before it. */
let now;
let old;
before(async () => {
  const files = await built();
  assert.ok(scriptOf(files), `the frame's script, among ${[...files.keys()].filter((f) => f.endsWith(".js"))}`);
  assert.doesNotMatch(scriptOf(files), /(?:^|[;}\n])\s*(?:import|export)\s*[{"'*\w]|\bimport\(/);
  const serve = async (draws) => {
    const server = createServer((req, res) => {
      const path = new URL(req.url, "http://x").pathname;
      const html = (body, more) => res.writeHead(200, { "content-type": "text/html; charset=utf-8", "cache-control": "no-store", ...more }).end(body);
      if (path === "/") return html('<!doctype html><title>App</title><body><script type="module" src="/host.js"></script></body>', { "content-security-policy": APP_CSP });
      if (path === "/sandbox/frame.html") return html(page("frame"), { "content-security-policy": FRAME_CSP });
      if (path === "/sandbox/draw.html" && draws) return html(page("draw"), { "content-security-policy": FRAME_CSP, [ISOLATION]: ISOLATED });
      const body = path === "/host.js" ? HOST_JS : files.get(path);
      if (body === undefined) return res.writeHead(404).end();
      res.writeHead(200, { "content-type": /\.m?js$/.test(path) ? "text/javascript" : path.endsWith(".wasm") ? "application/wasm" : "application/octet-stream" }).end(body);
    });
    await new Promise((r) => server.listen(0, "127.0.0.1", r));
    hosts.push(server);
    const p = await browser.newPage();
    p.on("pageerror", (e) => console.error(`page: ${e.message}`));
    await p.goto(`http://127.0.0.1:${server.address().port}/`);
    await p.waitForFunction("window.up === true", undefined, { timeout: 30_000 });
    return p;
  };
  // As every other browser test of the app's runs Chrome, and as Chrome itself runs on a computer.
  browser = await launchBrowser({ flags: ["--site-per-process"] });
  [now, old] = [await serve(true), await serve(false)];
});
after(async () => {
  await browser?.close();
  for (const h of hosts) h.closeAllConnections(), h.close();
});

const draw = (p, kind, name, text, opts) => p.evaluate(([k, n, t, o]) => window.draw(k, n, t, o), [kind, name, text, opts]);
/** The most the app may be held up: by what it does for a file drawn apart, and by drawing one itself. */
const [APART_MOST, HERE_MOST] = [250, 1_500];

test("the drawing frame's page is the sandbox host page, word for word, but for what it says of itself", () => {
  const script = (html) => /<script>([^]*)<\/script>/.exec(html)[1];
  assert.equal(script(page("draw")), script(page("frame")));
  const desktop = readFileSync(resolve(HERE, "../../../desktop/src/page_server.rs"), "utf8");
  assert.ok(desktop.includes(`("${ISOLATION}", "${ISOLATED}")`), "and the desktop app serves it as the hub does");
});

test("a frame is taken to run apart only where the app ran while it was busy", async () => {
  const { apartFrom } = await load("deliverables/library/offstage", { "./offstage.frame.ts?worker&url": 'const scriptUrl = "";' });
  assert.equal(apartFrom([100, 110, 118, 131], 100, 130), true);
  // On one thread nothing of the app's runs in between, however soon before or after.
  assert.equal(apartFrom([98, 99, 100, 130, 131, 132], 100, 130), false);
  assert.equal(apartFrom([101, 102, 128, 129], 100, 130), false, "a clock a little off between two processes");
  assert.equal(apartFrom([115], 100, 130), false);
  assert.equal(apartFrom([], 100, 130), false);
});

test("which way a file is drawn: apart in Chrome, here in the others and on a host from before the frame", async () => {
  for (const [p, apart] of [[now, BROWSER === "chromium"], [old, false]]) {
    const [got, took] = await p.evaluate(async () => { const from = performance.now(); return [await window.apart(), performance.now() - from]; });
    assert.equal(got, apart);
    assert.ok(took < 4_000, `known in ${took} ms: the first drawing waits for it`);
  }
});

test("no file made to take for ever holds up the app, in a page or in a drawing, and what comes after it is drawn", { timeout: 600_000 }, async () => {
  const apart = await now.evaluate(() => window.apart());
  let stopped = 0;
  for (const [p, host, most] of [[now, "now", apart ? APART_MOST : HERE_MOST], [old, "before", HERE_MOST]]) {
    for (const [name, inside] of Object.entries(HARM))
      for (const [kind, text] of [["html", htmlOf(inside)], ["svg", svgOf(inside)]]) {
        const got = await draw(p, kind, name, text);
        console.log(`${BROWSER} ${host} ${kind} ${name}: held ${got.held} ms, ${got.took} ms in all, ${got.late ? "stopped" : got.src ? "drawn" : got.k}`);
        assert.ok(got.held < most, `${host}, ${kind}, ${name}: the app was held up ${got.held} ms`);
        assert.ok(got.took < 8_000, `${host}, ${kind}, ${name}: ${got.took} ms`);
        if (kind === "html") assert.deepEqual([got.k, got.title], ["site", "Made to harm"], `${name}: said in its words at the least`);
        if (got.late) stopped++;
      }
    const next = await draw(p, "svg", "After", svgOf("<p>Some words on it</p>"));
    assert.ok(next.src && next.took < 2_000, `${host}: the next is drawn, in ${next.took} ms`);
  }
  if (apart) assert.ok(stopped >= 4, `${stopped}: these are files that take for ever where nothing is taken out of them`);
});

test("one that comes to billions of parts is refused at once, wherever it is drawn", async () => {
  for (const p of [now, old])
    for (const [kind, text] of [["svg", MANY], ["html", htmlOf(MANY)]]) {
      const got = await draw(p, kind, "Many", text);
      assert.deepEqual([got.src, got.late, got.took < 1_000], ["", false, true], `${kind}: ${got.took} ms`);
    }
});

test("what a person makes is drawn, though a rule for harm once refused it", async () => {
  for (const [p, host] of [[now, "now"], [old, "before"]]) {
    for (const [name, inside] of Object.entries(ORDINARY)) {
      const got = await draw(p, "html", name, `<!doctype html><title>Made with care</title><p>Some words on it</p>${inside}`);
      assert.ok(got.k === "site" && got.src && !got.late, `${host}, ${name}: ${JSON.stringify(got)}`);
      assert.ok(got.held < HERE_MOST, `${host}, ${name}: ${got.held} ms`);
    }
    const icon = await draw(p, "svg", "Icon", ICON);
    assert.ok(icon.k === "picture" && icon.src, `${host}: an icon whose box says nothing: ${JSON.stringify(icon)}`);
  }
});

test("a file whose tile has gone is stopped where it is, and a View on the screen is never held up with one", { skip: BROWSER !== "chromium" && "files are drawn on the app's own thread here" }, async () => {
  const slow = htmlOf(HARM["a long quote, twenty-two times each"]);
  await draw(now, "svg", "Warm", svgOf("<p>Some words on it</p>"));
  const gone = await draw(now, "html", "Gone", slow, { abortAfter: 600 });
  assert.deepEqual([gone.k, gone.late], ["AbortError", false], "not known as slow: it was not given its time");
  assert.ok(gone.took < 900 && gone.held < APART_MOST, JSON.stringify(gone));
  const next = await draw(now, "svg", "After", svgOf("<p>Some words on it</p>"));
  assert.ok(next.src && next.took < 1_500, `the next is drawn, in ${next.took} ms`);
  const [answers, got] = await now.evaluate(async (text) => {
    const ask = await window.view();
    const drawing = window.draw("html", "Beside", text);
    const answers = [];
    for (let i = 0; i < 6; i++) (await new Promise((r) => setTimeout(r, 400)), answers.push(await ask()));
    return [answers, await drawing];
  }, slow);
  assert.equal(got.late, true);
  assert.ok(Math.max(...answers) < 250, `a View beside it answers in ${answers} ms`);
});
