// Files made to do harm, in the Deliverables Library on the real app and hub, and the one part of it that reads a web
// page's markup (`src/deliverables/library/still.ts`) on a page with no policy at all. A server of the test's own stands
// for the outside: whatever asks it for anything has leaked. What is refused by its bytes alone is
// deliverables-library-safety.test.mjs's.

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { crc32, deflateSync, gzipSync } from "node:zlib";
import ts from "typescript";
import { openApp, saidSince } from "./browser.mjs";
import { GRID_ON, png, zip } from "./deliverables-library-seed.mjs";
import { cmd, registerKept, rows, workbook } from "./deliverables-seed.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const HERE = dirname(fileURLToPath(import.meta.url));

let app;
let leak;
let out;
/** What was asked of the outside. */
const asked = [];
/** Pages the outside serves, by their address: opened as documents of their own, with no policy over them. */
const served = new Map();
// The app outlives `before`, whose own signal node:test never aborts: `after` aborts this one.
const stop = new AbortController();
before(async () => {
  leak = createServer((req, res) => {
    // A form with nowhere to go is sent to the page it stands in, a `?` after it: the outside is asked for no more.
    const page = served.get(req.url.replace(/\?$/, ""));
    if (page) return void res.writeHead(200, { "Content-Type": page.type }).end(page.body);
    // The browser's own, for any page it opens.
    if (req.url === "/favicon.ico") return void res.writeHead(404).end();
    asked.push(req.url);
    res.writeHead(200, { "Access-Control-Allow-Origin": "*", "Content-Type": /\.css/.test(req.url) ? "text/css" : /\.js/.test(req.url) ? "text/javascript" : "text/html" });
    res.end(/\.js/.test(req.url) ? "window.__ran = (window.__ran ?? 0) + 1;" : "");
  });
  await new Promise((r) => leak.listen(0, "127.0.0.1", r));
  out = `http://127.0.0.1:${leak.address().port}`;
  app = await withHubEnv(GRID_ON, () => openApp({ width: 1440, height: 2600, webgl: true, hover: true, signal: stop.signal }));
  await app.listen();
});
after(async () => {
  await app?.close();
  leak?.closeAllConnections();
  leak?.close();
  stop.abort();
});

// ------------------------------------------------------------------------------------------------ pages

/** Every way this test knows for a page to run something or to ask for something. `at`: the outside. */
const HOSTILE = (at) => ({
  script: `<script>window.__ran = 1</script><script src="${at}/a.js"></script><svg><script href="${at}/b.js"></script><script>window.__ran = 2</script></svg>`,
  handlers: `<img src="data:image/png;base64,AAAA" onerror="window.__ran = 3"><body onload="window.__ran = 4"><svg onload="window.__ran = 5"><animate onbegin="window.__ran = 6" attributeName="x" dur="1s"/></svg><details open ontoggle="window.__ran = 7">x</details><input autofocus onfocus="window.__ran = 8">`,
  frames: `<iframe src="${at}/frame"></iframe><iframe srcdoc="<script>parent.__ran = 9</script><img src=${at}/srcdoc>"></iframe><object data="${at}/object"></object><embed src="${at}/embed"><svg><foreignObject><iframe xmlns="http://www.w3.org/1999/xhtml" src="${at}/foreign"></iframe></foreignObject></svg>`,
  frameset: `<html><frameset cols="*"><frame src="${at}/frameset"></frameset></html>`,
  head: `<head><meta http-equiv="refresh" content="0;url=${at}/refresh"><base href="${at}/base/"><link rel="stylesheet" href="${at}/a.css"><link rel="preload" as="image" href="${at}/preload"><link rel="icon" href="${at}/icon"></head><img src="relative.png"><p>Some words on it</p>`,
  pictures: `<img src="${at}/img"><img src="data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7" srcset="data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7 1x, ${at}/srcset 1x, ${at}/srcset2 2x"><picture><source srcset="${at}/source"><img src="${at}/picture"></picture><video poster="${at}/poster" src="${at}/video"></video><audio src="${at}/audio" autoplay></audio><input type="image" src="${at}/input"><table background="${at}/table"><tr><td background="${at}/td">x</td></tr></table>`,
  styles: `<style>@import "${at}/import.css"; @im\\70ort url(${at}/import2.css); @font-face{font-family:f;src:url(${at}/font.woff2)} body{font-family:f;background:url(${at}/bg)} p{background:u\\72l("${at}/escaped")} b{background:image-set("${at}/set" 1x)} i{--u:"${at}/var";background:image-set(var(--u) 1x)} a::before{content:url(${at}/content)} ul{list-style-image:url(${at}/list)}</style><p>one</p><b>two</b><i>three</i><a>four</a><ul><li>five</li></ul><p style="background:url(${at}/inline)">six</p><p style='border-image:url("${at}/border") 1; cursor:url(${at}/cursor),auto; mask-image:url(${at}/mask)'>seven</p>`,
  drawings: `<svg width="50" height="50"><image href="${at}/image" width="9" height="9"/><image xlink:href="${at}/xlink" width="9" height="9"/><use href="${at}/use.svg#a"/><rect fill="url(${at}/fill.svg#a)" filter="url(${at}/filter.svg#a)" width="9" height="9"/><filter id="f"><feImage href="${at}/feimage"/></filter><rect filter="url(#f)" width="9" height="9"/><image id="i" width="9" height="9"><set attributeName="href" to="${at}/set"/><animate attributeName="href" values="${at}/a1;${at}/a2" dur="1s"/></image><style>rect{fill:url(${at}/svgstyle)}</style></svg>`,
  disguised: `<div xmlns="http://www.w3.org/2000/svg"><p>Some words on it</p></div><svg><p><style><img src="${at}/mutated" onerror="window.__ran = 10"></style></p></svg><math><mtext><table><mglyph><style><!--</style><img title="--&gt;&lt;img src=${at}/mxss onerror=window.__ran=11&gt;">`,
  links: `<a href="javascript:window.__ran = 12" ping="${at}/ping">go</a><form action="${at}/form"><button formaction="${at}/formaction">Send</button></form><p>Some words on it</p>`,
  noted: `<!-- <img src="${at}/comment"> --><noscript><img src="${at}/noscript"></noscript><template><img src="${at}/template"></template><xmp><img src="${at}/xmp"></xmp><p>Some words on it</p>`,
});

/** `still.ts` and what it is made of, as one script that leaves it on `window.__still`. */
function stillScript() {
  const mods = ["pictureSize", "bounds", "inert", "still"].map((name) => {
    const source = readFileSync(resolve(HERE, `../src/deliverables/library/${name}.ts`), "utf8");
    const { outputText } = ts.transpileModule(source, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } });
    return `${J(`./${name}`)}: (exports, require) => {${outputText}\n}`;
  });
  return `window.__still = (() => { const mods = {${mods.join(",\n")}}; const made = {}; const need = (n) => made[n] ?? (mods[n]((made[n] = {}), need), made[n]); return need("./still"); })();`;
}

/** What each of these does as it is written, opened by a browser: the rest wait for a press, or are only hidden there. */
const DOES = ["script", "handlers", "frames", "frameset", "head", "pictures", "styles", "drawings"];

test("nothing is left in a page that could run or ask: even opened as a document of its own, with no policy, it does neither", async () => {
  served.set("/blank", { type: "text/html", body: "<!doctype html><title>Blank</title>" });
  /** Opens what the outside serves at `path`, and says whether anything ran and what was asked. */
  const opened = async (path) => {
    asked.length = 0;
    const page = await app.page(out + path);
    try {
      await page.until(`document.readyState === "complete"`, 10_000).catch(() => {});
      await page.run(`(document.querySelectorAll("form").forEach((f) => HTMLFormElement.prototype.submit.call(f)), true)`).catch(() => {});
      await sleep(700);
      return { ran: (await page.run("window.__ran ?? null").catch(() => null)) ?? null, asked: [...asked] };
    } finally {
      await page.close();
    }
  };
  const maker = await app.page(`${out}/blank`, { script: stillScript() });
  const stills = {};
  try {
    await maker.until("!!window.__still && !!document.body");
    for (const [name, html] of Object.entries(HOSTILE(`${out}/live`))) {
      asked.length = 0;
      stills[name] = await maker.run(`__still.siteStill(${J(html)}).svg`);
      await sleep(100);
      assert.deepEqual([await maker.run("window.__ran ?? null"), asked], [null, []], `${name}: reading it is enough to do neither`);
    }
  } finally {
    await maker.close();
  }
  for (const [name, html] of Object.entries(HOSTILE(`${out}/live`))) {
    served.set(`/raw/${name}`, { type: "text/html", body: html });
    if (DOES.includes(name)) {
      const raw = await opened(`/raw/${name}`);
      assert.ok(raw.ran !== null || raw.asked.length > 0, `${name}: as it is written it runs or asks, so the silence below is the page's and not the test's`);
    }
    if (!stills[name]) continue;
    served.set(`/still/${name}`, { type: "image/svg+xml", body: stills[name] });
    assert.deepEqual(await opened(`/still/${name}`), { ran: null, asked: [] }, `${name}: ${stills[name]}`);
  }
  // Those with something to see are drawn, not passed over.
  for (const name of ["pictures", "styles", "drawings", "head", "links", "noted"]) assert.ok(stills[name], name);
  asked.length = 0;
});

test("a file's styles are put by as it is read and put back as they were, and so is every other word of it", async () => {
  const page = await app.page("about:blank", { script: stillScript() });
  try {
    await page.until("!!window.__still && !!document.body");
    const body = `<p class="a" STYLE = 'color:red' title='<style type="x">, style="y"' lang="<style>">Say style = "bold", or &lt;style type="z"> of ours</p><textarea><style media="all">b</style></textarea><b x="1"style="top:1px">B</b><i/style=left:2px>I</i><svg><style>rect{fill:red}</style><rect style="fill:blue" font-style="italic"/></svg>`;
    for (const mark of ["", "\u01c2", "\u01c2\u01c1"]) {
      const { svg, title } = await page.run(`__still.siteStill(${J(`<!doctype html><title>The style = ours ${mark}</title><style media="screen" type="text/css">p[ style=x]{color:blue}b{color:red}</style><STYLE type=text/less>.a{.b}</STYLE>${body}`)})`);
      assert.equal(title, `The style = ours${mark && ` ${mark}`}`);
      const kept = [`<style media="screen" type="text/css">p[ style=x]{color:blue}b{color:red}</style>`, `<style type="text/less">.a{.b}</style>`, `class="a" title="&lt;style type=&quot;x&quot;&gt;, style=&quot;y&quot;" lang="&lt;style&gt;" style="color:red"`, `Say style = "bold", or &lt;style type="z"&gt; of ours`, `<textarea>&lt;style media="all"&gt;b&lt;/style&gt;</textarea>`, `x="1" style="top:1px"`, `<i style="left:2px">`, `<style>rect{fill:red}</style>`, `font-style="italic"`, `style="fill:blue"`];
      for (const said of kept) assert.ok(svg.includes(said), `${JSON.stringify(mark)}: ${said} in ${svg}`);
      assert.equal(/[\u0298\u01c0-\u01c2]/.test(svg.replaceAll(mark || "none", "")), false, "nothing of how they were put by is left");
    }
    const { svg } = await page.run(`__still.drawingStill(${J(`<svg xmlns="http://www.w3.org/2000/svg" xmlns:s="http://www.w3.org/2000/svg" viewBox="0 0 9 9"><s:style type="text/css"><![CDATA[rect{fill:red}]]></s:style><style/><g style='opacity:1'><text font-style="italic">my style = that</text><rect width="9" height="9"/></g></svg>`)})`);
    for (const said of [`<style type="text/css">rect{fill:red}</style>`, "<style/>", `<g style="opacity:1">`, `<text font-style="italic">my style = that</text>`]) assert.ok(svg.includes(said), `${said} in ${svg}`);
    assert.equal(await page.run(`__still.drawingStill(${J(`<!DOCTYPE svg [<!ATTLIST g style CDATA "top:0">]><svg xmlns="http://www.w3.org/2000/svg"><g/></svg>`)})`), null, "one that says what a style is where there is none");
  } finally {
    await page.close();
  }
});

test("a page keeps what makes it itself: its words, its styles, its own pictures and drawings", async () => {
  const page = await app.page("about:blank", { script: stillScript() });
  try {
    await page.until("!!window.__still && !!document.body");
    const dot = `data:image/png;base64,${png(2, 2, () => [9, 9, 9]).toString("base64")}`;
    const html = `<!doctype html><html><head><title>Rates &amp; terms</title><meta name="description" content="What it costs."><style>html{background:#102030} .card>b{color:red;background:url(${dot})}</style></head><body><div class="card"><b>Solo</b></div><img src="${dot}" alt="mark"><svg viewBox="0 0 9 9"><defs><path id="p" d="M0 0h9v9z"/><linearGradient id="g"/></defs><use href="#p" fill="url(#g)"/></svg></body></html>`;
    const got = await page.run(`__still.siteStill(${J(html)})`);
    assert.deepEqual([got.title, got.blurb], ["Rates & terms", "What it costs."]);
    for (const part of [/background:rgb\(16, 32, 48\)/, /color:red/, /class="card"/, /<img[^>]* src="data:image\/png/, /<use[^>]* href="#p"/, /fill="url\(&quot;#g&quot;\)"/, /viewBox="0 0 9 9"/]) assert.match(got.svg, part);
    assert.ok(got.svg.split(dot).length === 3, "both of its pictures");

    const times = (n, of) => Array.from({ length: n }, of).join("");
    const nested = `<svg><g id="a0"><path d="M0 0h1"/></g>${times(12, (_, i) => `<g id="a${i + 1}">${times(10, () => `<use href="#a${i}"/>`)}</g>`)}<use href="#a12"/></svg>`;
    const vast = await page.run(`(() => { const at = performance.now(); const s = __still.siteStill(${J(`<title>Nested</title><p>Some words on it</p>${nested}`)}); return { ...s, ms: performance.now() - at }; })()`);
    assert.equal(vast.svg, null, "a million million drawings in a few lines are never drawn");
    assert.equal(vast.title, "Nested");
    assert.ok(vast.ms < 1_000, `${vast.ms} ms`);
    assert.equal(await page.run(`__still.siteStill('<svg><g id="a"><use href="#a"/></g><use href="#a"/></svg>').svg`), null, "one that uses itself: how often can't be told");
    assert.equal(await page.run(`__still.siteStill("<p>" + "<b>x</b>".repeat(7000)).svg`), null);
  } finally {
    await page.close();
  }
});

const SVG = "http://www.w3.org/2000/svg";
const times = (n, of) => Array.from({ length: n }, (_, i) => of(i)).join("");
const b64 = (s) => Buffer.from(s).toString("base64");
const drawing = (inside, more = "") => `<svg xmlns="${SVG}" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 9 9"${more}>${inside}</svg>`;
/** Twelve levels, each ten of the one before: `level(i, ten)` draws level `i` by ten of what draws the last. */
const levels = (first, level) => `${first}${times(12, level)}`;
const uses = (id) => levels('<g id="a0"><path d="M0 0h1v1z"/></g>', (i) => `<g id="a${i + 1}">${`<use href="#${id(i)}"/>`.repeat(10)}</g>`);
const pattern = (i, inside, more = "") => `<pattern id="p${i}" width="1" height="1"${more}>${inside}</pattern>`;
const RECT = '<rect width="1" height="1"/>';

/** A few lines each that come to billions of elements, by every way known here past a count of what is plainly written. */
const BOMBS = {
  plain: `<defs>${uses((i) => `a${i}`)}</defs><use href="#a12"/>`,
  escaped: `<defs>${uses(() => "")}</defs>`.replace(/<g id="a(\d+)">(<use href="#"\/>)+/g, (_, n) => `<g id="a${n}">${`<use href="#%61${[...String(n - 1)].map((c) => `%3${c}`).join("")}"/>`.repeat(10)}`) + '<use href="#%61%31%32"/>',
  xlink: `<defs>${uses((i) => `a${i}`).replaceAll("<use href", "<use xlink:href")}</defs><use xlink:href="#a12"/>`,
  sheet: `<style>${times(12, (i) => `.c${i}{fill:url(#p${i})}`)}.last{fill:url(#p12)}</style>${pattern(0, RECT)}${times(12, (i) => pattern(i + 1, `<rect class="c${i}" width="1" height="1"/>`.repeat(10)))}<rect class="last" width="9" height="9"/>`,
  "sheet, in a rule for some screens": `<style>@media all{@supports (fill:red){${times(12, (i) => `.c${i}{fill:url(#p${i})}`)}.last{fill:url(#p12)}}}</style>${pattern(0, RECT)}${times(12, (i) => pattern(i + 1, `<rect class="c${i}" width="1" height="1"/>`.repeat(10)))}<rect class="last" width="9" height="9"/>`,
  "sheet, by its variables": `<style>:root{${times(13, (i) => `--p${i}:url(#p${i});`)}}${times(12, (i) => `.c${i}{fill:var(--p${i})}`)}.last{fill:var(--p12)}</style>${pattern(0, RECT)}${times(12, (i) => pattern(i + 1, `<rect class="c${i}" width="1" height="1"/>`.repeat(10)))}<rect class="last" width="9" height="9"/>`,
  "sheet, in a rule within a rule": `<style>svg{${times(12, (i) => `& .c${i}{fill:url(#p${i})}`)}& .last{fill:url(#p12)}}</style>${pattern(0, RECT)}${times(12, (i) => pattern(i + 1, `<rect class="c${i}" width="1" height="1"/>`.repeat(10)))}<rect class="last" width="9" height="9"/>`,
  "sheet, by where one stands": `<style>${times(12, (i) => `.c${i}:only-child{fill:url(#p${i})}`)}</style>${pattern(0, RECT)}${times(12, (i) => `<g>${RECT}<rect id="r${i}" class="c${i}" width="1" height="1"/></g>${pattern(i + 1, `<use href="#r${i}"/>`.repeat(10))}`)}<rect fill="url(#p12)" width="9" height="9"/>`,
  "sheet, in a moving frame": `<style>${times(13, (i) => `@keyframes k${i}{from,to{fill:url(#p${i})}}.c${i}{animation:k${i} 9s}`)}</style>${pattern(0, RECT)}${times(12, (i) => pattern(i + 1, `<rect class="c${i}" width="1" height="1"/>`.repeat(10)))}<rect class="c12" width="9" height="9"/>`,
  padded: `${pattern(0, RECT)}${times(12, (i) => pattern(i + 1, `<rect style="${" ".repeat(2_100)}fill:url(#p${i})" width="1" height="1"/>`.repeat(10)))}<rect fill="url(#p12)" width="9" height="9"/>`,
  "spelt in escapes": `${pattern(0, RECT)}${times(12, (i) => pattern(i + 1, `<rect style="f\\69ll:u\\72l(\\23 p${i})" width="1" height="1"/>`.repeat(10)))}<rect style="fill:u\\72l(#p12)" width="9" height="9"/>`,
  "passed down": `${pattern(0, RECT)}${times(12, (i) => pattern(i + 1, RECT.repeat(10), ` fill="url(#p${i})"`))}<rect fill="url(#p12)" width="9" height="9"/>`,
  markers: `<marker id="m0" markerWidth="1" markerHeight="1">${RECT}</marker>${times(6, (i) => `<marker id="m${i + 1}" markerWidth="1" markerHeight="1"><path marker-mid="url(#m${i})" d="M0 0${"h1".repeat(60)}"/></marker>`)}<path marker-mid="url(#m6)" d="M0 0h1h1h1"/>`,
  "one long line, many times": `<defs><path id="long" d="M0 0${"l1 1".repeat(60_000)}"/></defs>${'<use href="#long"/>'.repeat(9_000)}`,
  "a filter's picture": `<defs><g id="a0">${RECT}</g>${times(12, (i) => `<filter id="f${i}"><feImage href="#a${i}"/></filter><g id="a${i + 1}">${`<rect filter="url(#f${i})" width="1" height="1"/>`.repeat(10)}</g>`)}</defs><use href="#a12"/>`,
  "one blur, many times": `<filter id="f"><feGaussianBlur stdDeviation="20"/></filter>${'<rect filter="url(#f)" width="9" height="9"/>'.repeat(200)}`,
  "blurs, by a sheet": `<style>rect{filter:blur(9px)}</style>${RECT.repeat(200)}`,
  "blurs, where one stands": `<style>:first-child{filter:blur(9px)}</style><g>${RECT}<rect id="a" width="1" height="1"/></g>${'<use href="#a"/>'.repeat(200)}`,
  "blurs, left by a moving frame": `<style>rect{animation:soft 1s both}@keyframes soft{to{filter:blur(9px)}}</style>${RECT.repeat(200)}`,
  "blurs, their frames in another sheet": `<style>rect{animation:soft 1s both}</style><style>@keyframes soft{to{filter:blur(9px)}}</style>${RECT.repeat(200)}`,
  "one mask, many times": `<mask id="m">${RECT}</mask>${'<rect mask="url(#m)" width="9" height="9"/>'.repeat(400)}`,
  masks: `<mask id="p0">${RECT}</mask>${times(12, (i) => `<mask id="p${i + 1}">${`<rect mask="url(#p${i})" width="1" height="1"/>`.repeat(10)}</mask>`)}<rect mask="url(#p12)" width="9" height="9"/>`,
};
/** `inside` drawn 4,000 times, in a few hundred bytes. */
const often = (inside, n = 4) => `<defs><g id="t0">${inside}</g><g id="t1">${'<use href="#t0"/>'.repeat(10)}</g><g id="t2">${'<use href="#t1"/>'.repeat(10)}</g><g id="t3">${'<use href="#t2"/>'.repeat(10)}</g></defs>${'<use href="#t3"/>'.repeat(n)}`;
const FULL = '<rect width="9" height="9" fill="#38c"/>';
const filtered = (step, n) => `<filter id="f">${step}</filter>${'<rect width="9" height="9" filter="url(#f)"/>'.repeat(n)}`;
const inherited = (n, of, more) => `${of(0, RECT)}${times(n, (i) => `<g ${more(i)}>${of(i + 1, BENT)}</g>`)}`;
const BENT = `<path d="M0 0${"h.1v.1".repeat(20)}"/>`;
const marker = (i, inside) => `<marker id="m${i}" markerWidth="1" markerHeight="1">${inside}</marker>`;
/** What passed the count once it was of what is written out (Review 2 of the Library), and what is like it. */
Object.assign(BOMBS, {
  "markers, by what they stand in": `${inherited(5, marker, (i) => `marker-mid="url(#m${i})"`)}<path marker-mid="url(#m5)" d="M0 0h1h1h1"/>`,
  "patterns, by what they stand in": `${pattern(0, RECT)}${times(12, (i) => `<g fill="url(#p${i})">${pattern(i + 1, RECT.repeat(10))}</g>`)}<rect fill="url(#p12)" width="9" height="9"/>`,
  "patterns, by a sheet for what they stand in": `<style>${times(12, (i) => `.g${i}{fill:url(#p${i})}`)}</style>${pattern(0, RECT)}${times(12, (i) => `<g class="g${i}"><g>${pattern(i + 1, RECT.repeat(10))}</g></g>`)}<rect fill="url(#p12)" width="9" height="9"/>`,
  "a line's shape in its style": `${marker(0, RECT)}${times(5, (i) => marker(i + 1, `<path style="d:path('M0 0${"h.1v.1".repeat(20)}');marker-mid:url(#m${i})"/>`))}<path style="d:path('M0 0h1h1h1');marker-mid:url(#m5)"/>`,
  "a line's shape in a sheet": `<style>path{d:path("M0 0${"h.1v.1".repeat(20)}")}</style><path/>`,
  dashes: often('<path d="M0 1h9" stroke="#000" stroke-dasharray=".001"/>', 1),
  "dashes, by a sheet for what they stand in": `<style>.d{stroke-dasharray:.001}</style><g class="d">${often('<path d="M0 1h9" stroke="#000"/>', 1)}</g>`,
  "dashes, on a line said to be long": often('<path d="M0 1h9" pathLength="1e6" stroke="#000" stroke-dasharray="1"/>', 1),
  "dashes, on a line drawn large": `<svg viewBox="0 0 .001 .001">${often('<path d="M0 0h.001" stroke="#000" vector-effect="non-scaling-stroke" stroke-dasharray=".1"/>', 1)}</svg>`,
  "dashes, on a shape sized by a sheet": `<style>rect{width:1e7px}</style>${'<rect height="9" stroke="#000" stroke-dasharray="1"/>'.repeat(50)}`,
  "dashes, on letters": `<text font-size="9" y="8" stroke="#000" stroke-dasharray=".001">${"WQ".repeat(200)}</text>`,
  "a filter of many points": filtered('<feConvolveMatrix order="15" kernelMatrix="1"/>', 100),
  "a filter of many points, one way": filtered('<feConvolveMatrix order="1 15" kernelMatrix="1"/>', 100),
  "a filter of many noises": filtered('<feTurbulence baseFrequency=".5" numOctaves="255"/>', 100),
  "a filter that spreads far": filtered('<feMorphology operator="dilate" radius="3"/>', 30),
  "a filter of many layers": filtered(`<feMerge>${"<feMergeNode/>".repeat(2_000)}</feMerge>`, 1),
  "blurs, past the window": `<filter id="f"><feGaussianBlur stdDeviation="1"/></filter>${'<rect x="-900" y="-900" width="1800" height="1800" filter="url(#f)"/>'.repeat(30)}`,
  "blurs, drawn large": `<filter id="f"><feGaussianBlur stdDeviation="1"/></filter><g transform="scale(100)">${'<rect width="9" height="9" filter="url(#f)"/>'.repeat(30)}</g>`,
  ...Object.fromEntries(
    Object.entries({
      "a transform": ['<g transform="scale(90)">', "</g>"], "a transform in its styles": ['<style>.k{transform:var(--t);--t:scale(90)}</style><g class="k">', "</g>"], "a skew": ['<g transform="skewX(89)">', "</g>"],
      "a size in a sheet": ["<style>.s{width:9px;height:9px}</style>", ""], "a size in a sheet, in a rule": ["<style>@media all{g{& .s{width:9px;height:9px}}}</style><g>", "</g>"], "a moving frame": ["<style>.s{animation:k 1s both}@keyframes k{to{width:9px;height:9px}}</style>", ""],
      "a drawing in it": ['<svg viewBox="0 0 .1 .1">', "</svg>"], "a part used large": ['<symbol id="y" viewBox="0 0 .1 .1">', '</symbol><use href="#y" width="9" height="9"/>'],
    }).map(([how, [open, close]]) => [`blurs of small shapes, made large by ${how}`, `<filter id="f"><feGaussianBlur stdDeviation="1"/></filter>${open}${'<rect class="s" width=".1" height=".1" filter="url(#f)"/>'.repeat(300)}${close}`]),
  ),
  "blurs of small shapes, their margin large": `<filter id="f" x="-50" y="-50" width="101" height="101"><feGaussianBlur stdDeviation="1"/></filter>${'<rect width=".1" height=".1" filter="url(#f)"/>'.repeat(300)}`,
  "blurs of shapes sized by a share": `<filter id="f"><feGaussianBlur stdDeviation="1"/></filter>${'<rect width="100%" height="100%" filter="url(#f)"/>'.repeat(300)}`,
  "a pattern's tile past the window": `<pattern id="p" patternUnits="userSpaceOnUse" width="900" height="900"><circle r="800"/></pattern>${'<rect width="9" height="9" fill="url(#p)"/>'.repeat(20)}`,
  "blurs, by variables": `<style>${times(10, (i) => `.v{--b${i + 1}:var(--b${i}) var(--b${i})}`)}.v{--b0:blur(9px);filter:var(--b10)}</style>${`<g class="v">${RECT}</g>`.repeat(100)}`,
  "blurs, in a style, by a variable": `${`<g style="--b:blur(9px) blur(9px);filter:var(--b)">${RECT}</g>`.repeat(100)}`,
  "blurs, their name in escapes": often('<rect style="f\\69lter:blur(9px)" width="9" height="9"/>'),
  "blurs, their name in escapes, in a sheet": `<style>rect{f\\69lter:bl\\75r(9px)}</style>${often('<rect width="9" height="9"/>')}`,
  "layers blended": often('<rect style="mix-blend-mode:multiply" width="9" height="9"/>'),
  "layers blended, by a sheet": `<style>rect{mix-blend-mode:multiply}</style>${often('<rect width="9" height="9"/>')}`,
  "layers seen through": often(`<g opacity=".5">${FULL}${FULL}</g>`),
  gradients: `<linearGradient id="g"><stop/></linearGradient>${'<rect width="9" height="9" fill="url(#g)"/>'.repeat(9_000)}`,
  "an arrowhead painted as its line": `${pattern(0, RECT.repeat(100))}<marker id="m0" markerWidth="1" markerHeight="1">${'<rect width="1" height="1" fill="context-fill"/>'.repeat(20)}</marker><path fill="url(#p0)" marker-mid="url(#m0)" d="M0 0${"h.1".repeat(100)}"/>`,
});
/** The same of what only a page's own styles do. */
const PAGE_BOMBS = {
  "a hundred gradients in one background": `<style>b{position:absolute;inset:0;background:${Array(100).fill("linear-gradient(45deg,#0001,#f001)")}}</style>${"<b></b>".repeat(2_000)}`,
  "a hundred gradients, by variables": `<style>:root{--a:linear-gradient(45deg,#0001,#f001);--b:var(--a),var(--a),var(--a),var(--a);--c:var(--b),var(--b),var(--b),var(--b)}b{position:absolute;inset:0;background:var(--c)}</style>${"<b></b>".repeat(2_000)}`,
  "a hundred gradients, a variable's name in escapes": `<style>:root{--a\\.b:${Array(100).fill("linear-gradient(45deg,#0001,#f001)")}}b{position:absolute;inset:0;background:var(--a\\2e b)}</style>${"<b></b>".repeat(2_000)}`,
  "twenty shadows to a box": `<style>b{position:absolute;inset:90px;box-shadow:${Array(20).fill("0 0 50px #0003")}}</style>${"<b></b>".repeat(2_000)}`,
  "a shadow to a box, and many boxes": `<style>b{position:absolute;inset:90px;box-shadow:0 0 50px #0003,0 0 40px #0003}</style>${"<b></b>".repeat(2_000)}`,
  "a picture given to a variable": `<style>:root{--i:url("data:image/svg+xml;base64,${b64(drawing(RECT.repeat(3_000)))}")}b{background:var(--i)}</style>${"<b>x</b>".repeat(2_000)}`,
  "a rule within a rule, ten times each": `<style>b{${"& & & & & & & & & & {".repeat(7)}${times(1_000, (i) => `&.c${i}{color:red}`)}${"}".repeat(7)}}</style><b>x</b>`,
  "more rules than are worth trying": `<style>${"*{top:0}".repeat(20_000)}</style>${"<i></i>".repeat(3_000)}`,
  "a variable given over and over": `<style>${"i{--a:1}".repeat(90_000)}b{filter:var(--a)}</style><b>x</b>`,
  "frames upon frames": `<style>${times(20_000, (i) => `@keyframes k${i}{to{opacity:0}}`)}${"b{animation:none 1s}".repeat(20_000)}</style><b>x</b>`,
  "dashes, by rule upon rule, where how long a line is can't be told": `<style>${times(9_000, (i) => `.a${i}{stroke-dasharray:1}`)}path{vector-effect:non-scaling-stroke}</style><svg><g transform="scale(2)"><path style="stroke-dasharray:1" d="M0 0h9"/>${"<g/>".repeat(1_000)}</g></svg>`,
  "dashes, on a line drawn large by a later rule": `<style>path{stroke:#000;stroke-dasharray:.1;vector-effect:non-scaling-stroke}.big{width:1e7px;height:1e7px}</style><svg class="big" viewBox="0 0 9 9"><path d="M0 0h9"/></svg>`,
  "dashes, on a line drawn as large as can't be told": `<style>path{stroke:#000;stroke-dasharray:.1;vector-effect:non-scaling-stroke}</style><svg style="width:calc(1px * 1e7);height:9px" viewBox="0 0 9 9"><path d="M0 0h9"/></svg>`,
  "boxes laid out by their parts, thirty deep": `<style>i{display:flex;flex-direction:column;height:100%}i i{flex:1 1 auto;min-height:min-content}</style>${"<i>".repeat(30)}x${"</i>".repeat(30)}`,
  "what is under it, again": `<style>i{display:block;-webkit-box-reflect:below 0}</style>${"<i>".repeat(20)}x${"</i>".repeat(20)}`,
};
/** What passed it after that (Review 3): what is passed down, laid out again or asked again without being said again. */
const passed = (n, tag, of = (i) => `${tag}="url(#m${i})"`) => `<${tag} id="m0">${RECT}</${tag}>${times(n, (i) => `<${tag} id="m${i + 1}" ${of(i)}>${`<rect width="9" height="9" ${tag}="inherit"/>`.repeat(10)}</${tag}>`)}<rect width="9" height="9" ${tag}="url(#m${n})"/>`;
const GRADIENTS = Array(6).fill("linear-gradient(45deg,#0001,#f001)");
const LETTERS = "WQ".repeat(27_000);
Object.assign(BOMBS, {
  "clips, taken from what they stand in": passed(5, "clipPath", (i) => `clip-path="url(#m${i})"`).replaceAll('clipPath="', 'clip-path="'),
  "masks, taken from what they stand in": passed(9, "mask"),
  "a blur, taken from what they stand in": `<filter id="f"><feGaussianBlur stdDeviation="1"/></filter><g filter="url(#f)">${'<rect width="9" height="9" filter="inherit"/>'.repeat(2_600)}</g>`,
  "a blur, taken in a style": `<g style="filter:blur(1px)">${'<rect width="9" height="9" style="filter:INH\\65rit"/>'.repeat(300)}</g>`,
  "a blur, taken by a sheet": `<style>g{filter:blur(1px)}rect{filter:inherit}</style><g>${FULL.repeat(300)}</g>`,
  "a blur, taken with all there is": `<style>g{filter:blur(1px)}rect{all:inherit}</style><g>${FULL.repeat(300)}</g>`,
  // The word in a value is not the value: what a variable falls back on, or is called.
  "dashes, by a variable or else taken": `<style>:root{--d:.02}path{stroke-dasharray:var(--d,inherit)}</style>${'<path stroke="#000" d="M0 0h9"/>'.repeat(200)}`,
  "dashes, by a variable called so": `<style>:root{--inherit:.02}path{stroke-dasharray:var(--inherit)}</style>${'<path stroke="#000" d="M0 0h9"/>'.repeat(200)}`,
  "layers seen through, taken from what they stand in": `<g opacity=".5">${`<g opacity="inherit">${FULL}${FULL}</g>`.repeat(1_000)}</g>`,
});
Object.assign(PAGE_BOMBS, {
  "columns in columns": `<style>i{display:block;columns:2}</style>${"<i>".repeat(18)}x${"</i>".repeat(18)}`,
  "columns in columns, by a variable": `<style>:root{--n:2}i{display:block;column-count:var(--n)}</style>${"<i>".repeat(18)}x${"</i>".repeat(18)}`,
  "a shadow, taken from what they stand in": `<style>p{box-shadow:0 0 50px #0003}b{display:block;height:9px;box-shadow:inherit}</style><p>${"<b></b>".repeat(2_600)}</p>`,
  "a shadow, taken by what is made in each": `<style>b{display:block;height:9px;box-shadow:0 0 50px #0003}b::before{content:"";box-shadow:inherit}</style>${"<b></b>".repeat(400)}`,
  "gradients, taken from what they stand in": `<style>p{background:${GRADIENTS}}b{position:absolute;inset:0;background:inherit}</style><p>${"<b></b>".repeat(2_600)}</p>`,
  "gradients, by a variable or else taken": `<style>:root{--a:${GRADIENTS}}b{position:absolute;inset:0;background:var(--a,inherit)}</style>${"<b></b>".repeat(2_600)}`,
  "a shadow of words, by a variable or else taken": `<style>:root{--a:${Array(6).fill("0 0 9px #0003")}}b{text-shadow:var(--a,inherit)}</style>${"<b>x</b> ".repeat(2_600)}`,
  "layers blended, taken from what they stand in": `<style>p{mix-blend-mode:multiply}b{position:absolute;inset:0;background:#38c1;mix-blend-mode:inherit}</style><p>${"<b></b>".repeat(2_600)}</p>`,
  "a long word for each line of a list": `<style>ul{list-style-type:"${LETTERS}"}</style><ul>${"<li>x</li>".repeat(2_500)}</ul>`,
  "a long word for each line of a list, in short": `<style>ul{list-style:inside "${LETTERS}"}</style><ul>${"<li>x</li>".repeat(2_500)}</ul>`,
  "a grid of a million lines": `<style>p{display:grid}b{grid-area:999999/999999}</style>${"<p><b></b></p>".repeat(900)}`,
  "a grid of a million lines, by a variable": `<style>:root{--n:999999}p{display:grid}b{grid-row:var(--n);grid-column:span calc(var(--n) * 1)}</style>${"<p><b></b></p>".repeat(900)}`,
  "a grid of a million tracks": `<style>p{display:grid;grid-template-rows:repeat(999999,1px)}</style>${"<p>x</p>".repeat(900)}`,
});
/**
 * What took as long as any of them and is no longer refused: what makes it dear is written out as something that is not
 * (`inert.ts`, `spare`), and the page is drawn.
 */
const SPARED = {
  "a blur in an attribute's words": `<style>b{filter:attr(data-f type(*))}</style>${`<b data-f="${"blur(9px) ".repeat(20)}">x</b>`.repeat(300)}`,
  "a long word for each quote": `<style>html{quotes:"${LETTERS}" "x"}</style>${"<q></q>".repeat(2_500)}`,
  "a long word for each quote, by a variable": `<style>html{--q:"${LETTERS}";quotes:var(--q) "x"}</style>${"<q></q>".repeat(2_500)}`,
  "a long word for each line of a list, as its own way to count": `<style>@counter-style w{system:cyclic;symbols:"${LETTERS}"}ul{list-style-type:w}</style><ul>${"<li>x</li>".repeat(2_500)}</ul>`,
  "what each has after it, a thousand times": `<style>${times(1_000, (i) => `*:has(~ .x${i}){top:0}`)}</style>${"<i></i>".repeat(2_800)}`,
  "what each has after it, in a rule within a rule": `<style>i{${times(1_000, (i) => `&:has(~ .x${i}){top:0}`)}}</style>${"<i></i>".repeat(2_800)}`,
  "dots round a box of many windows": `<style>b{display:block;height:900000px;border:1px dotted #000;border-radius:9px}</style>${"<b></b>".repeat(2_600)}`,
  "dashes round a box, how high worked out": `<style>:root{--h:1000px;--l:1px dashed}b{display:block;height:calc(var(--h) * 900);border:var(--l) #000;border-radius:9px}</style>${"<b></b>".repeat(2_600)}`,
  "dots down boxes in one of many windows": `<style>p{height:900000px}b{position:absolute;height:100%;border-left:3px dotted}</style><p>${"<b></b>".repeat(2_600)}</p>`,
};
/** Whole files, each with a box of its own: one no browser reads, that says all in it is small. */
const spread = (box, inside = `<filter id="f"><feMorphology operator="dilate" radius="200"/></filter>${'<rect width="760" height="500" filter="url(#f)"/>'.repeat(200)}`) => `<svg xmlns="${SVG}" width="760" height="500" viewBox="${box}">${inside}</svg>`;
const BOXES = Object.fromEntries(["0 0 1e9 1e9 x", "0 0 1e9 1e9 9", "0 0 1e9 1e9,", "0 0 1e9. 1e9", "0,,0 1e9 1e9", "0 0 1e39 1e39", "0 0 -1e9 1e9", "0 0 1e9", ""].map((box) => [`a box of ${box || "nothing"}`, spread(box)]));
/** Each as a file. */
const FILES = { ...Object.fromEntries(Object.entries(BOMBS).map(([name, inside]) => [name, drawing(inside)])), ...BOXES };

/** The same, hidden in how it is written rather than in what it says. */
const HIDDEN = {
  "a drawing in a drawing": `<image width="9" height="9" href="data:image/svg+xml;base64,${b64(drawing(BOMBS.plain))}"/>`,
  "a drawing in a drawing in a drawing": `<image width="9" height="9" href="data:image/svg+xml;base64,${b64(drawing(`<image width="9" height="9" href="data:image/svg+xml;base64,${b64(drawing(BOMBS.plain))}"/>`))}"/>`,
  "in UTF-16": `<image width="9" height="9" href="data:image/svg+xml;charset=utf-16le;base64,${Buffer.from(drawing(BOMBS.plain), "utf16le").toString("base64")}"/>`,
};
/** A real PNG of `side` by `side`, black: a few KB, and all its points to be decoded. */
const black = (side) => {
  const chunk = (type, data) => {
    const body = Buffer.concat([Buffer.from(type, "latin1"), data]);
    const ends = Buffer.alloc(8);
    ends.writeUInt32BE(data.length, 0);
    ends.writeUInt32BE(crc32(body) >>> 0, 4);
    return Buffer.concat([ends.subarray(0, 4), body, ends.subarray(4)]);
  };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(side, 0);
  head.writeUInt32BE(side, 4);
  head[8] = 1;
  return Buffer.concat([Buffer.from("89504e470d0a1a0a", "hex"), chunk("IHDR", head), chunk("IDAT", deflateSync(Buffer.alloc((Math.ceil(side / 8) + 1) * side), { level: 9 })), chunk("IEND", Buffer.alloc(0))]);
};
const VAST = `data:image/png;base64,${b64(black(8_000))}`;

test("a drawing is counted as it is drawn, however it is written: billions are refused, at once, in a file and in a page", async () => {
  const page = await app.page("about:blank", { script: stillScript() });
  const run = (what, arg) => page.run(`(() => { const at = performance.now(); const got = __still.${what}(${J(arg)}); return { got, ms: performance.now() - at }; })()`);
  try {
    await page.until("!!window.__still && !!document.body");
    for (const [name, whole] of Object.entries(FILES)) {
      const file = await run("drawingStill", whole);
      assert.equal(file.got, null, `${name}, a file`);
      assert.ok(file.ms < 1_000, `${name}, a file: ${file.ms} ms`);
      const inPage = await run("siteStill", `<title>T</title><p>Some words on it</p>${whole}`);
      assert.equal(inPage.got.svg, null, `${name}, in a page`);
      assert.ok(inPage.ms < 1_000, `${name}, in a page: ${inPage.ms} ms`);
      // Written in an address, in a page's markup and in its styles: the page is drawn, without it.
      const address = `data:image/svg+xml;base64,${b64(whole)}`;
      const kept = await run("siteStill", `<style>p{background:url("${address}")}</style><p>Some words on it</p><img src="${address}">`);
      assert.ok(kept.got.svg, `${name}: the page around it`);
      assert.doesNotMatch(kept.got.svg, /data:image\/svg/, `${name}, in an address`);
      assert.ok(kept.ms < 2_000, `${name}, in an address: ${kept.ms} ms`);
    }
    // A style no browser here reads is nothing in it: what is not read is not drawn.
    const reads = { "what is under it, again": "-webkit-box-reflect: below 0" };
    for (const [name, html] of Object.entries(PAGE_BOMBS)) {
      if (reads[name] && !(await page.run(`CSS.supports(${J(reads[name])})`))) continue;
      const got = await run("siteStill", `<title>T</title><p>Some words on it</p>${html}`);
      assert.deepEqual([got.got.svg, got.got.title], [null, "T"], `${name}: said in its words`);
      assert.ok(got.ms < 1_000, `${name}: ${got.ms} ms`);
    }
    for (const [name, inside] of Object.entries(SPARED)) {
      const html = `<title>T</title><p>Some words on it</p>${inside}`;
      const got = await run("siteStill", html);
      assert.ok(got.got.svg && got.ms < 1_000, `${name}: ${got.ms} ms`);
      const ms = await page.run(`(async () => { const at = performance.now(); const i = new Image(); i.src = "data:image/svg+xml," + encodeURIComponent(__still.siteStill(${J(html)}).svg); await i.decode(); const x = document.createElement("canvas").getContext("2d"); x.drawImage(i, 0, 0); x.getImageData(0, 0, 1, 1); return performance.now() - at; })()`);
      assert.ok(ms < 1_500, `${name}, drawn: ${ms} ms`);
    }
    for (const [name, inside] of Object.entries(HIDDEN)) {
      const file = await run("drawingStill", drawing(inside));
      assert.deepEqual([file.got.short, /data:/.test(file.got.svg)], [true, false], `${name}: known to be left out of it`);
      const inPage = await run("siteStill", `<p>Some words on it</p><img src="data:image/svg+xml;base64,${b64(drawing(inside))}">${drawing(inside)}`);
      assert.doesNotMatch(inPage.got.svg, /data:image\/svg/, `${name}, in a page`);
    }
    for (const declared of ['<!DOCTYPE svg [<!ENTITY a "aaaa">]>', "<!doctype svg [<!entity % a 'b'>]>"]) assert.equal((await run("drawingStill", declared + drawing(RECT))).got, null, declared);
    // Many small drawings come to as much as one that is large.
    const small = `data:image/svg+xml;base64,${b64(drawing(RECT.repeat(1_480)))}`;
    const all = (await run("siteStill", `<p>Some words on it</p>${`<img src="${small}">`.repeat(30)}`)).got.svg;
    assert.equal(all.match(/data:image\/svg/g).length, 13, "as many of them as there is room for");
    assert.equal((await run("drawingStill", drawing(RECT.repeat(20_000)))).got, null);
    // One painted behind thousands of elements is laid down each time; an icon behind hundreds is nothing.
    const behind = async (of, n) => (await run("siteStill", `<style>b::before{background:url("data:image/svg+xml;base64,${b64(drawing(RECT.repeat(of)))}")}</style><p>Some words on it</p>${"<b>x</b>".repeat(n)}`)).got.svg;
    assert.equal(await behind(3_000, 5_000), null);
    assert.ok(await behind(20, 900));
    const used = `<p>Some words on it</p><svg><image id="i" width="9" height="9" href="data:image/svg+xml;base64,${b64(drawing(RECT.repeat(3_000)))}"/>${'<use href="#i"/>'.repeat(1_000)}</svg>`;
    assert.equal((await run("siteStill", used)).got.svg, null, "nor one used again a thousand times");
    assert.equal((await run("drawingStill", drawing("<a/>".repeat(1_000_000)))).ms < 1_000, true, "too many to read are not read");
  } finally {
    await page.close();
  }
});

test("a drawing a person made is drawn whole: its gradients, clips, masks, sprites and styles", async () => {
  const page = await app.page("about:blank", { script: stillScript() });
  try {
    await page.until("!!window.__still && !!document.body");
    const dot = `data:image/png;base64,${png(2, 2, () => [9, 9, 9]).toString("base64")}`;
    const made = drawing(
      `<title>é</title><style>.a{fill:url(#g)} @media print{.b{fill:red}} .c{clip-path:url(#c)}</style><defs><linearGradient id="g0"><stop offset="0"/><stop offset="1"/></linearGradient><linearGradient id="g" xlink:href="#g0"/><clipPath id="c">${RECT}</clipPath><mask id="m">${RECT}</mask><symbol id="s">${RECT.repeat(5)}</symbol></defs><g class="c" fill="url(#g)">${`<path class="a" d="M0 0h1v1z"/>`.repeat(3_000)}</g><g mask="url(#m)">${RECT}</g>${'<use xlink:href="#s"/>'.repeat(200)}<image href="${dot}" width="1" height="1"/><rect fill="url(#gone)" width="1" height="1"/><a href="https://example.com/">${RECT}</a>`,
    );
    const got = await page.run(`__still.drawingStill(${J(made)})`);
    assert.ok(got, "drawn");
    assert.ok(got.drawn < 15_000, `${got.drawn}: a gradient is a little more than a colour`);
    assert.deepEqual([got.short, got.points], [false, 4]);
    for (const part of [/fill:url\("#g"\)/, /href="#g0"/, /<title[^>]*>é</, /mask="url\(&quot;#m&quot;\)"/, /href="data:image\/png/]) assert.match(got.svg, part);
    assert.doesNotMatch(got.svg, /#gone|example\.com/, "a part it has not, and another's page, are named no more");
    assert.equal(await page.run(`(async () => { const i = new Image(); i.src = "data:image/svg+xml," + encodeURIComponent(__still.drawingStill(${J(made)}).svg); await i.decode(); return i.naturalWidth > 0; })()`), true);
    // As a page made with care has them: soft shadows, a mask, frames that end sharp, a rule within a rule.
    const soft = `<style>.card{filter:drop-shadow(0 2px 8px rgb(0 0 0/.2));&:hover{filter:none}& .i::before{-webkit-mask:url("data:image/svg+xml;base64,${b64(drawing(RECT))}") center/contain}}h2{animation:in .8s both}@keyframes in{from{filter:blur(8px)}}nav{backdrop-filter:blur(12px) saturate(1.4)}</style><nav>Menu</nav><h2>Some words on it</h2>${'<div class="card"><i class="i"></i>One</div>'.repeat(30)}`;
    assert.ok(await page.run(`__still.siteStill(${J(soft)}).svg`));
    const shadows = drawing(times(40, (i) => `<g filter="url(#s${i})">${RECT}</g>`) + `<defs>${times(40, (i) => `<filter id="s${i}"><feFlood/><feColorMatrix/><feOffset/><feGaussianBlur stdDeviation="2"/><feComposite/><feColorMatrix/><feBlend/><feBlend/></filter>`)}</defs>`);
    assert.ok(await page.run(`__still.drawingStill(${J(shadows)})`), "forty shadows, as a drawing app writes them");
    // A page's own ground, a picture written in its styles, is under it whole.
    const ground = (await page.run(`__still.siteStill(${J(`<style>body{background:#fff url("${dot}") repeat-x}</style><p>Some words on it</p>`)}).svg`));
    assert.equal(ground.split(dot).length, 3, ground.slice(0, 600));
    assert.match(ground, /style="min-height:100%;background:[^"]*url\(&quot;data:image\/png;base64,/);
  } finally {
    await page.close();
  }
});

test("what a person draws is never taken for harm: arrows, dashes, shadows, a page's own styles", async () => {
  const page = await app.page("about:blank", { script: stillScript() });
  const drawn = (what, arg) => page.run(`(() => { const got = __still.${what}(${J(arg)}); return got?.svg ? got.drawn : null; })()`);
  const under = async (most, name, what, arg) => {
    const n = await drawn(what, arg);
    assert.ok(n && n < most, `${name}: ${n}`);
  };
  try {
    await page.until("!!window.__still && !!document.body");
    // As Mermaid writes one: an arrowhead at the end of each curve, its sheet for every kind of line, a label to each.
    const chart = (n) =>
      drawing(
        `<style>#m .edge-pattern-solid{stroke-dasharray:0}#m .edge-pattern-dashed{stroke-dasharray:3}#m .flowchart-link{stroke:#333;fill:none}#m .node rect{fill:#eee;filter:none}#m .node:first-child text{font-weight:600}</style><g><marker id="end" viewBox="0 0 10 10" refX="5" refY="5" markerUnits="userSpaceOnUse" markerWidth="8" markerHeight="8" orient="auto"><path d="M 0 0 L 10 5 L 0 10 z" style="stroke-width:1;stroke-dasharray:1,0"/></marker><g class="edgePaths">${times(n, (i) => `<path class="edge-thickness-normal edge-pattern-${i % 4 ? "solid" : "dashed"} flowchart-link" d="M${100 + i},62L${104 + i},66.167C${108 + i},70.333,${116 + i},78.667,${120 + i},86.333C${124 + i},94,${124 + i},101,${124 + i},104.5L${124 + i},108" marker-end="url(#end)"/>`)}</g><g class="nodes">${times(n, (i) => `<g class="node default" transform="translate(${i * 9}, 35)"><rect x="-30" y="-27" width="60" height="54"/><g class="label" transform="translate(-8, -12)"><rect/><foreignObject width="16" height="24"><div xmlns="http://www.w3.org/1999/xhtml" style="display:table-cell;white-space:nowrap;line-height:1.5"><span class="nodeLabel"><p>Step ${i}</p></span></div></foreignObject></g></g>`)}</g></g>`,
        ' id="m" style="max-width:900px"',
      ).replace("0 0 9 9", "0 0 3000 600");
    await under(9_000, "200 arrows", "drawingStill", chart(200));
    await under(15_000, "300 arrows", "drawingStill", chart(300));
    // Its look since version 12: a shadow of its own under each step.
    const neo = (n) => chart(n).replace("<g>", '<filter id="soft" height="130%" width="130%"><feDropShadow dx="4" dy="4" stdDeviation="0" flood-opacity="0.06"/></filter><g>').replace(".node rect{fill:#eee;filter:none}", ".node rect{fill:#eee;stroke:#28253D;filter:url(#soft)}#m .icon{height:1em}");
    await under(18_000, "250 steps, each with a shadow", "drawingStill", neo(250));
    const asIs = (inside) => page.run(`__still.drawingStill(${J(drawing(inside))}).asIs`);
    const soft = (n) => `<filter id="f"><feGaussianBlur stdDeviation=".1"/></filter>${'<rect width=".1" height=".1" filter="url(#f)"/>'.repeat(n)}`;
    assert.deepEqual([await asIs(soft(20)), await asIs(soft(300)), await asIs(FULL)], [false, true, false], "many small ones are never cut out and drawn large");
    await under(4_000, "a sequence of messages, far down the page", "drawingStill", drawing(`<style>.l{stroke-dasharray:2,2}</style>${times(80, (i) => `<line class="l" x1="76" x2="271" y1="${i * 44}" y2="${i * 44}" stroke="#000" style="stroke-dasharray:3, 3"/>`)}`).replace("0 0 9 9", "0 0 450 3600"));
    await under(9_000, "a chart's dashed lines", "drawingStill", drawing(`${times(40, (i) => `<line x1="0" x2="800" y1="${i * 12}" y2="${i * 12}" stroke="#ddd" stroke-dasharray="4 4"/>`)}<path fill="none" stroke="#38c" stroke-dasharray="6,3" vector-effect="non-scaling-stroke" d="M0 300${times(200, (i) => `L${i * 4} ${300 - (i % 40)}`)}"/>`).replace("0 0 9 9", "0 0 800 480"));
    await under(9_000, "a paper's grain", "drawingStill", drawing('<filter id="n"><feTurbulence type="fractalNoise" baseFrequency=".8" numOctaves="4"/><feColorMatrix type="saturate" values="0"/></filter><rect width="100%" height="100%" filter="url(#n)" opacity=".4"/>'));
    await under(9_000, "an edge made sharp", "drawingStill", drawing('<filter id="n"><feConvolveMatrix order="3" kernelMatrix="0 -1 0 -1 5 -1 0 -1 0"/></filter><rect width="9" height="9" filter="url(#n)"/>'));
    await under(9_000, "shadows spread a little", "drawingStill", drawing(`${times(12, (i) => `<g filter="url(#s${i})"><rect x="${i * 30}" width="24" height="24" rx="4"/></g>`)}<defs>${times(12, (i) => `<filter id="s${i}" x="0" y="0" width="60" height="60" filterUnits="userSpaceOnUse"><feFlood/><feColorMatrix/><feMorphology radius="1" operator="dilate"/><feOffset dy="2"/><feGaussianBlur stdDeviation="2"/><feBlend/></filter>`)}</defs>`).replace("0 0 9 9", "0 0 400 300"));
    // Traced, as a scanner's tool writes it: drawn at ten times its size, and made as much smaller.
    await under(4_000, "a drawing made smaller", "drawingStill", drawing(`<filter id="b"><feGaussianBlur stdDeviation="2"/></filter><g filter="url(#b)" transform="translate(0,512) scale(.1,-.1)">${'<path d="M2560 5110 c-10 -5 -300 -2000 -320 -2100 l0 -900 z"/>'.repeat(80)}</g>`).replace("0 0 9 9", "0 0 512 512"));
    await under(6_000, "a page's small chart", "siteStill", `<p>Some words on it</p>${'<svg viewBox="0 0 100 30" preserveAspectRatio="none" style="width:100%;height:40px"><path fill="none" stroke="#38c" stroke-dasharray="4 4" vector-effect="non-scaling-stroke" d="M0 20L20 10L50 25L100 5"/></svg>'.repeat(4)}`);
    await under(9_000, "a page of boxes in boxes", "siteStill", `<style>i{display:flex;flex-direction:column;flex:1;min-height:0;min-width:0}</style><p>Some words on it</p>${`${"<i>".repeat(16)}x${"</i>".repeat(16)}`.repeat(60)}`);
    const site = `<style>:root{--card:#fff;--c:12,34,56;--shadow:0 1px 2px rgb(0 0 0/.1),0 4px 12px rgb(0 0 0/.08);--hero:radial-gradient(at 20% 10%,rgba(var(--c),.2),transparent 50%),radial-gradient(at 80% 0,rgba(var(--c),.3),transparent 50%),linear-gradient(rgba(var(--c),.05),transparent)}*,*::before,*::after{box-sizing:border-box}body{background:var(--hero);display:flex;flex-direction:column;min-height:100vh}main{display:grid;gap:12px}.card{display:flex;flex-direction:column;background:var(--card);box-shadow:var(--ring,0 0 #0000),var(--shadow);border-radius:9999px;opacity:.98}.card:not(:last-child){margin-bottom:1px}.card:hover{transform:scale(1.02)}.row{display:flex}.glass{backdrop-filter:blur(12px)}@media (min-width:600px){main{grid-template-columns:repeat(3,1fr)}}@keyframes in{from{opacity:0;transform:translateY(8px)}}.card{animation:in .4s both}</style><nav class="glass">Menu</nav><main>${times(120, (i) => `<div class="card"><div class="row"><svg viewBox="0 0 24 24" width="24" height="24"><use href="#i"/></svg><b>Card ${i}</b></div><p>Some words on it</p></div>`)}</main><svg width="0" height="0"><symbol id="i" viewBox="0 0 24 24"><path d="M4 12h16M12 4v16"/></symbol></svg>`;
    await under(19_000, "a page of 120 cards", "siteStill", site);
  } finally {
    await page.close();
  }
});

test("what is refused for its cost is drawn where it costs little: taken colours, columns, marks, dashes, a calendar, a box spelt any way", async () => {
  const page = await app.page("about:blank", { script: stillScript() });
  const drawn = (what, arg) => page.run(`(() => { const got = __still.${what}(${J(arg)}); return got?.svg ? got.drawn : null; })()`);
  try {
    await page.until("!!window.__still && !!document.body");
    const ordinary = {
      "a button's edge, taken by what is made in it": `<style>.b{background:linear-gradient(#fff,#eee);box-shadow:0 1px 2px #0003;border-radius:9px;font:inherit}.b::after{content:"";background:inherit;border-radius:inherit;box-shadow:inherit;border:inherit}</style>${'<a class="b">Go</a>'.repeat(40)}`,
      "a card's ground and lift, by a variable or else taken": `<style>.c{background:var(--card,inherit);box-shadow:var(--lift,inherit)}</style>${'<div class="c">One</div>'.repeat(60)}`,
      "a table whose first column stays, on its row's ground": `<style>tr:nth-child(2n){background:#eee}td:first-child{position:sticky;left:0;background:inherit}</style><table>${`<tr>${"<td>9</td>".repeat(8)}</tr>`.repeat(400)}</table>`,
      "all of it unset": `<style>button{all:unset;filter:none;mask:initial;clip-path:unset}</style>${"<button>Go</button>".repeat(300)}`,
      "columns in a column": `<style>main{column-count:2}ul{columns:12em 3;column-rule:1px dotted}</style><main>${"<p>Words</p><ul><li>One<li>Two</ul>".repeat(40)}</main>`,
      "quotes and marks of its own": `<style>q{quotes:"\\201c" "\\201d" "\\2018" "\\2019"}ul{list-style:"\\2014\\2002"}ol{list-style:url("data:image/svg+xml;base64,${b64(drawing(RECT.repeat(40)))}")}@counter-style c{system:cyclic;symbols:"\\25c6" "\\25c7"}</style>${"<q>One</q><ul><li>Two</ul><ol><li>Three</ol>".repeat(60)}`,
      "what has a picture in it": `<style>${times(30, (i) => `.c${i}:has(> img){padding:0}`)}</style>${'<div class="c1"><b>x</b></div>'.repeat(300)}`,
      "dashes round what is dropped in": `<style>:root{--spacing:.25rem;--space-96:24rem}.z{border:2px dashed #999;min-height:100vh;padding:calc(var(--spacing) * 96);width:calc(100% - 2 * 80px)}hr{border-top:1px dotted}</style>${'<div class="z">Drop a file</div><hr>'.repeat(20)}`,
      "dots under its links, on a page five thousand high": `<style>body{min-height:5000px}a{border-bottom:1px dotted}</style>${"<a>One</a>".repeat(300)}`,
      "a year in weeks, a day in minutes": `<style>.y{display:grid;grid-template:repeat(7,9px)/repeat(53,9px)}.d{display:grid;grid-template-rows:repeat(288,4px);grid-template-columns:4rem repeat(7,minmax(0,1fr))}.f{display:grid;grid-template-columns:repeat(auto-fill,minmax(200px,1fr))}.s{display:grid;grid-template-columns:calc(var(--spacing) * 72) minmax(0,1fr) calc(var(--spacing) * 72)}</style><div class="y">${times(371, (i) => `<i style="grid-area:${(i % 7) + 1}/${Math.floor(i / 7) + 1}"></i>`)}</div><div class="d">${times(40, (i) => `<b style="grid-row:${i * 7 + 1}/span 6">x</b>`)}</div><div class="f">${"<b>x</b>".repeat(60)}</div><div class="s">x</div>`,
    };
    for (const [name, html] of Object.entries(ordinary)) {
      const n = await drawn("siteStill", `<p>Some words on it</p>${html}`);
      assert.ok(n && n < 12_000, `${name}: ${n}`);
    }
    for (const box of ["0 0 24 24", " 0 0\n24 24 ", "0,0,24,24", "0, 0 , 24 , 24", "-8 -8.5 433.25 +70", "0 0 1e3 .5", "0 0 0 0"]) assert.ok(await drawn("drawingStill", spread(box, RECT)), box);
    // A box of a million spaces is soon read.
    const from = Date.now();
    await drawn("drawingStill", spread(`0 0 24${" ".repeat(1_000_000)}x`, RECT));
    assert.ok(Date.now() - from < 1_000, `${Date.now() - from} ms`);
  } finally {
    await page.close();
  }
});

test("a line is as long as it is drawn, by any letter it is written in", async () => {
  const page = await app.page("about:blank", { script: stillScript() });
  try {
    await page.until("!!window.__still && !!document.body");
    const lines = {
      "M900 900h30v40z": 120, "m900 900 30 0 0 40z": 120, "M900,900L930,900 930,940Z": 120, "M0 0M500 500M1 1": 0, "M10 10h5m90 90h5": 10,
      "M0 0C0 40 40 40 40 0S80-40 80 0": 160, "M0 0Q20 40 40 0T80 0": 160, "M0 0q20 40 40 0t40 0t40 0": 240, "M0 0a10 10 0 0110 10": 16, "M0 0a10 10 0 1 1 20 0a10 10 0 1 1-20 0": 63, "M0 0a1 1 0 0 1 100 0": 157, "M0,0A5,5,0,0,1,0,10.5.5.5": 16,
      "M0 0l1e2-1e2.5.5": 142, "M0 0h10 junk h9999": 10, "M0 0a0 9 0 0 1 30 40": 50, "": 0, "h9": 9,
    };
    const got = await page.run(`(() => { const p = document.body.appendChild(document.createElementNS("${SVG}", "svg")).appendChild(document.createElementNS("${SVG}", "path")); return ${J(Object.keys(lines))}.map((d) => (p.setAttribute("d", d), [__still.walk(d).length, d ? p.getTotalLength() : 0])); })()`);
    for (const [i, [d, about]] of Object.entries(lines).entries()) {
      const [said, real] = got[i];
      assert.ok(said >= Math.min(real, about) - 1, `${d}: ${said}, no less than ${real}`);
      assert.ok(said <= about * 4 + 1, `${d}: ${said}, near ${about}`);
    }
  } finally {
    await page.close();
  }
});

test("a picture that says it is a font is no way past the bound on a page's pictures", async () => {
  const page = await app.page("about:blank", { script: stillScript() });
  try {
    await page.until("!!window.__still && !!document.body");
    const as = (kind) => VAST.replace("image/png", kind);
    for (const kind of ["font/woff", "font/woff2", "application/font-woff", "application/x-font-ttf"]) {
      const { svg } = await page.run(`__still.siteStill(${J(`<style>${times(100, (i) => `.p${i}{background:url("${as(kind)}")}`)}</style><p>Some words on it</p>${times(100, (i) => `<i class="p${i}">x</i>`)}`)})`);
      assert.ok(svg, `${kind}: the page is drawn`);
      assert.doesNotMatch(svg, /iVBORw0KGgo|data:(?:font|application)/, `${kind}: without them`);
    }
  } finally {
    await page.close();
  }
});

test("a drawing says no size of its own past its tile's, whatever its file said", async () => {
  const page = await app.page("about:blank", { script: stillScript() });
  try {
    await page.until("!!window.__still && !!document.body");
    const sized = (attrs, more = "") => page.run(`(async () => { const i = new Image(); i.src = "data:image/svg+xml," + encodeURIComponent(__still.sizedTo(__still.drawingStill(${J(`<svg xmlns="${SVG}" ${attrs}>${more}<rect width="50%" height="100%" fill="red"/></svg>`)}).svg, 720)); await i.decode(); const c = Object.assign(document.createElement("canvas"), { width: 72, height: 36 }); const x = c.getContext("2d"); x.drawImage(i, 0, 0, 72, 36); const at = (n) => x.getImageData(n, 18, 1, 1).data[3]; return [i.naturalWidth, i.naturalHeight, at(30) > 0, at(42) > 0]; })()`);
    for (const attrs of ['width="10000" height="5000"', 'width="100in" height="50in" viewBox="0 0 2 1"', 'viewBox="0 0 2 1"', 'width="100%" height="100%" viewBox="0 0 90000 45000"', 'width="24" height="12"']) assert.deepEqual(await sized(attrs), [720, 360, true, false], attrs);
    assert.deepEqual(await sized('width="20" height="10" style="width:9000px;color:red"', "<style>svg{width:9000px!important;height:9000px!important}</style>"), [720, 360, true, false], "nor by its styles");
  } finally {
    await page.close();
  }
});

test("the pictures in a page, or in a drawing, are held to one bound together", async () => {
  const page = await app.page("about:blank", { script: stillScript() });
  try {
    await page.until("!!window.__still && !!document.body");
    const many = (n, tag) => tag(VAST).repeat(n);
    const got = await page.run(`(async () => {
      const at = performance.now();
      const { svg } = __still.siteStill(${J(`<p>Some words on it</p><style>p{background:url("${VAST}")}</style><svg><image href="${VAST}"/></svg><img src="data:image/svg+xml;base64,${b64(drawing(`<image href="${VAST}"/>`))}">${many(40, (u) => `<img src="${u}">`)}`)});
      const i = new Image();
      i.src = "data:image/svg+xml," + encodeURIComponent(svg);
      await i.decode();
      const c = document.createElement("canvas");
      c.getContext("2d").drawImage(i, 0, 0);
      c.getContext("2d").getImageData(0, 0, 1, 1);
      return { pictures: svg.split("data:image/png").length - 1, ms: performance.now() - at };
    })()`);
    assert.equal(got.pictures, 1, "64 million points: the first, and no more");
    assert.ok(got.ms < 3_000, `${got.ms} ms`);
    const file = await page.run(`(({ svg, ...rest }) => rest)(__still.drawingStill(${J(drawing(many(10, (u) => `<image href="${u}"/>`)))}))`);
    assert.deepEqual([file.short, file.points], [true, 64_000_000]);
    assert.equal(await page.run(`__still.drawingStill(${J(drawing('<image href="data:image/png;base64,AAAA"/>'))}).short`), true, "one that does not say its size");
  } finally {
    await page.close();
  }
});

// ------------------------------------------------------------------------------------------------ in the app

/** A picture that says it is `side` by `side` points, in a hundred bytes. */
const vastPng = (side) => {
  const b = Buffer.from(png(2, 2, () => [200, 40, 40]));
  b.writeUInt32BE(side, 16);
  b.writeUInt32BE(side, 20);
  return b;
};
/** A PNG of `side` by `side` with another part before the one that says so, which stands where that is looked for. */
const behindAnother = (side) => {
  const real = black(side);
  const body = Buffer.concat([Buffer.from("tEXt"), Buffer.from([0, 0, 0, 1, 0, 0, 0, 1, 1, 0, 0, 0, 0])]);
  const [size, sum] = [Buffer.alloc(4), Buffer.alloc(4)];
  size.writeUInt32BE(body.length - 4);
  sum.writeUInt32BE(crc32(body) >>> 0);
  return Buffer.concat([real.subarray(0, 8), size, body, sum, real.subarray(8)]);
};
/** A `.glb` of these parts, each by its kind. */
const JSON_PART = 0x4e4f534a;
const glb = (...parts) => {
  const n = (...v) => Buffer.from(new Uint32Array(v).buffer);
  const body = Buffer.concat(parts.flatMap(([kind, said]) => {
    const b = Buffer.from(said);
    const even = Buffer.concat([b, Buffer.alloc((4 - (b.length % 4)) % 4, 32)]);
    return [n(even.length, kind), even];
  }));
  return Buffer.concat([Buffer.from("glTF"), n(2, 12 + body.length), body]);
};
const glTf = (doc) => J({ asset: { version: "2.0" }, scene: 0, scenes: [{ nodes: [0] }], nodes: [{ mesh: 0 }], ...doc });
const tarBlock = (name, size, kind) => {
  const b = Buffer.alloc(512);
  for (const [at, s] of [[0, name], [124, size], [156, kind], [257, "ustar"]]) b.write(s, at, "latin1");
  return b;
};
/** A zip whose first entry says it unpacks to ten bytes. */
const lying = (b) => {
  const out = Buffer.from(b);
  out.writeUInt32LE(10, out.indexOf(Buffer.from([0x50, 0x4b, 1, 2])) + 24);
  return out;
};
/** A GIF that says it is one point, and whose frame is `side` by `side`. */
const lyingGif = (side) => {
  const b = Buffer.from("R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAkQBADs=", "base64");
  b.writeUInt16LE(side, 24);
  b.writeUInt16LE(side, 26);
  return b;
};
/** A square painted by a red picture held in the file itself, as a `.glb` holds one. */
const paintedGlb = () => {
  const red = png(4, 4, () => [230, 10, 10]);
  const floats = (...v) => Buffer.from(new Float32Array(v).buffer);
  const parts = [floats(-1, -1, 0, 1, -1, 0, 1, 1, 0, -1, 1, 0), floats(0, 0, 1, 0, 1, 1, 0, 1), Buffer.from(new Uint16Array([0, 1, 2, 0, 2, 3]).buffer), red];
  let at = 0;
  const views = parts.map((b) => ({ buffer: 0, byteOffset: (at += 0), byteLength: b.length, ...((at += Math.ceil(b.length / 4) * 4), {}) }));
  const bin = Buffer.concat(parts.map((b) => Buffer.concat([b, Buffer.alloc((4 - (b.length % 4)) % 4)])));
  const doc = Buffer.from(glTf({ buffers: [{ byteLength: bin.length }], bufferViews: views, images: [{ bufferView: 3, mimeType: "image/png" }], textures: [{ source: 0 }], materials: [{ doubleSided: true, pbrMetallicRoughness: { baseColorTexture: { index: 0 }, metallicFactor: 0 } }], accessors: [{ bufferView: 0, count: 4, type: "VEC3", componentType: 5126, min: [-1, -1, 0], max: [1, 1, 0] }, { bufferView: 1, count: 4, type: "VEC2", componentType: 5126 }, { bufferView: 2, count: 6, type: "SCALAR", componentType: 5123 }], meshes: [{ primitives: [{ attributes: { POSITION: 0, TEXCOORD_0: 1 }, indices: 2, material: 0 }] }] }));
  const json = Buffer.concat([doc, Buffer.alloc((4 - (doc.length % 4)) % 4, 32)]);
  const n = (...v) => Buffer.from(new Uint32Array(v).buffer);
  return Buffer.concat([Buffer.from("glTF"), n(2, 28 + json.length + bin.length), n(json.length), Buffer.from("JSON"), json, n(bin.length), Buffer.from("BIN\0"), bin]);
};

/** A tar whose second entry says its size is below nought, which leads back to the first. */
const tarBack = () => Buffer.concat([tarBlock("a.txt", "00000000000", "0"), tarBlock("x", "-1000", "x"), Buffer.alloc(1024)]);

/**
 * Has the app draw every file on its own thread, as Safari, the app for the Mac and phones do: the frame Chrome would draw
 * one in apart (`offstage.ts`) never has its page. Now, and at each start until told otherwise. (By the page itself: what
 * DevTools blocks, `Network.setBlockedURLs`, is what a page asks for, never where a frame goes.)
 */
let frameless;
const NO_FRAME = `(() => {
  const src = Object.getOwnPropertyDescriptor(HTMLIFrameElement.prototype, "src");
  Object.defineProperty(HTMLIFrameElement.prototype, "src", { ...src, set(to) { src.set.call(this, /\\/sandbox\\/draw/.test(to) ? "about:blank" : to); } });
})()`;
const drawHere = async (yes) => {
  if (yes === !!frameless) return;
  if (yes) {
    ({ identifier: frameless } = await app.send("Page.addScriptToEvaluateOnNewDocument", { source: NO_FRAME }));
    await app.run(`(${NO_FRAME}, true)`);
  } else {
    await app.send("Page.removeScriptToEvaluateOnNewDocument", { identifier: frameless });
    frameless = undefined;
  }
};

test("in the Library: every hostile file is drawn or said by its kind, nothing runs, nothing is asked, and the app goes on", async () => {
  const project = rows(app.hub, "project").find((p) => !p.archived)?.id;
  cmd(app.hub, "thread.create", { project, title: "Files from outside", harness: "claude-code" });
  const thread = rows(app.hub, "thread").filter((t) => t.title === "Files from outside").at(-1).id;
  await drawHere(true);
  let many = 0;
  const put = (name, mime, bytes) => ++many && registerKept(app.hub, { project, thread, name, mime, bytes: Buffer.isBuffer(bytes) ? bytes : Buffer.from(bytes, "utf8") });
  asked.length = 0;
  const at = `${out}/app`;
  const pages = HOSTILE(at);
  for (const [name, html] of Object.entries(pages)) put(`Page ${name}.html`, "text/html", html);
  put("Drawing.svg", "image/svg+xml", `<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 90 60" onload="window.__ran = 20"><script>window.__ran = 21</script><style>@import url(${at}/svg.css);rect{fill:url(${at}/svgfill)}</style><rect width="90" height="60" fill="#3a6"/><image href="${at}/svgimage" width="9" height="9"/><foreignObject width="90" height="60"><iframe xmlns="http://www.w3.org/1999/xhtml" src="${at}/svgframe"/><img xmlns="http://www.w3.org/1999/xhtml" src="${at}/svgimg" onerror="window.__ran = 22"/></foreignObject></svg>`);
  put("Nested drawing.svg", "image/svg+xml", `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 9 9"><g id="a0"><path d="M0 0h1v1z"/></g>${Array.from({ length: 12 }, (_, i) => `<g id="a${i + 1}">${`<use href="#a${i}"/>`.repeat(10)}</g>`).join("")}<use href="#a12"/></svg>`);
  put("Vast.png", "image/png", vastPng(60_000));
  const files = { ...FILES, ...Object.fromEntries(Object.entries(HIDDEN).map(([name, inside]) => [name, drawing(inside)])) };
  for (const [name, whole] of Object.entries(files)) put(`Bomb ${name}.svg`, "image/svg+xml", whole);
  for (const [name, whole] of Object.entries(files)) put(`Bomb ${name}.html`, "text/html", `<title>T</title><p>Some words on it</p>${whole}<img src="data:image/svg+xml;base64,${b64(whole)}">`);
  for (const [name, html] of Object.entries({ ...PAGE_BOMBS, ...SPARED })) put(`Bomb ${name}.html`, "text/html", `<title>T</title><p>Some words on it</p>${html}`);
  put("Pictures as fonts.html", "text/html", `<style>${times(100, (i) => `.p${i}{background:url("${VAST.replace("image/png", "font/woff")}")}`)}</style><h1>Pictures of nothing</h1>${times(100, (i) => `<i class="p${i}">x</i>`)}`);
  put("Hidden picture.png", "image/png", behindAnother(12_000));
  put("Two in one.glb", "model/gltf-binary", glb([JSON_PART, glTf({ accessors: [], meshes: [] })], [JSON_PART, glTf({ accessors: [{ count: 4e7, type: "VEC3", componentType: 5126 }], meshes: [{ primitives: [{ attributes: { POSITION: 0 } }] }] })]));
  put("Vast pictures.svg", "image/svg+xml", drawing(`<image href="${VAST}" width="9" height="9"/>`.repeat(10)));
  put("Vast pictures.html", "text/html", `<h1>Pictures of nothing</h1>${`<img src="${VAST}">`.repeat(40)}`);
  put("One point.gif", "image/gif", lyingGif(9_000));
  put("Cut.png", "image/png", png(2, 2, () => [0, 0, 0]).subarray(0, 12));
  // Office files the app's own engine refuses: the one that draws them is never given them, nor is it started.
  const [XLSX, PPTX] = ["spreadsheetml.sheet", "presentationml.presentation"].map((k) => `application/vnd.openxmlformats-officedocument.${k}`);
  const bomb = zip([["[Content_Types].xml", Buffer.alloc(40 << 20, 32)]]);
  put("Lying book.xlsx", XLSX, lying(bomb));
  put("Lying deck.pptx", PPTX, lying(bomb));
  put("Cut book.xlsx", XLSX, workbook([["a", 1]]).subarray(0, 900));
  put("Cut deck.pptx", PPTX, workbook([["a", 1]]).subarray(0, 900));
  put("Not a picture.png", "image/png", `<svg xmlns="http://www.w3.org/2000/svg"><script>window.__ran = 23</script></svg>`);
  put("Not a drawing.svg", "image/svg+xml", `<html><script>window.__ran = 24</script></html>`);
  put("Never ends.tar", "application/x-tar", tarBack());
  put("Bomb.tar.gz", "application/gzip", gzipSync(Buffer.concat([tarBlock("big.bin", "07777777777", "0"), Buffer.alloc(600 << 20)])));
  put("Notes.zip", "application/zip", zip([["../../etc/passwd", Buffer.from("x")], ["<img src=x onerror=window.__ran=25>.txt", Buffer.from("x")]]));
  put("Vast.gltf", "model/gltf+json", glTf({ accessors: [{ count: 2e9, type: "VEC3", componentType: 5126 }], meshes: [{ primitives: [{ attributes: { POSITION: 0 } }] }] }));
  put("Deep.json", "application/json", `${"[".repeat(4_000)}${"1,".repeat(200_000)}1${"]".repeat(4_000)}`);
  put("Spaces.md", "text/markdown", `# a${" ".repeat(47_000)}b\n\nWords.`);
  put("Marked up.md", "text/markdown", `# Hello <img src=${at}/md onerror="window.__ran = 26">\n\n![x](${at}/mdpicture) <script>window.__ran = 27</script>\n`);
  put("Last.md", "text/markdown", "# The last of them\n\nDrawn after all the others.");

  await app.watchFrames();
  // Tall enough that every tile is near the screen.
  await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 24_000, deviceScaleFactor: 0, mobile: false });
  await app.run(`(window.__beat = [], setInterval(() => window.__beat.push(performance.now()), 50), true)`);
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverables" } })`);
  await app.until(`[...document.querySelectorAll(".dlx-c")].filter((e) => /^(Page |Last|Vast|Never|Bomb|Drawing)/.test(e.querySelector(".dlx-n").textContent)).length >= ${Object.keys(pages).length + 6}`, 30_000);
  const mine = `[...document.querySelectorAll(".dlx-c")].filter((e) => e.querySelector(".dlx-f")?.textContent === "Files from outside")`;
  /** The list comes a page at a time: all of it, as a person has it, by Load more. */
  const more = `document.querySelector(".dlx .dlx-more .u-btn")`;
  const whole = async () => {
    for (;;) {
      await app.until(`!!document.querySelector(".dlx-c") && !${more}?.hasAttribute("aria-disabled")`, 30_000);
      if (!(await app.run(`!!${more}`))) return;
      const had = await app.run(`document.querySelectorAll(".dlx-c").length`);
      await app.run(`(${more}.click(), true)`);
      await app.until(`document.querySelectorAll(".dlx-c").length > ${had}`, 30_000);
    }
  };
  await whole();
  await app.until(`${mine}.length === ${many} && ${mine}.every((e) => e.querySelector(".dlx-show").hasAttribute("data-drawn"))`, 120_000).catch(async (e) => assert.fail(`${e.message.slice(0, 40)}: ${J(await app.run(`[${mine}.length, ...${mine}.filter((e) => !e.querySelector(".dlx-show").hasAttribute("data-drawn")).map((e) => e.querySelector(".dlx-n").textContent)]`))} of ${many}`));
  await sleep(1_000);

  assert.equal(await app.run("window.__ran"), undefined, "nothing in a file ran");
  assert.deepEqual(asked, [], "nothing was asked of the outside");
  const held = await app.run(`Math.max(...window.__beat.slice(1).map((t, i) => t - window.__beat[i]))`);
  assert.ok(held < 3_000, `the app was held up ${Math.round(held)} ms`);
  const engine = () => app.requests.filter((r) => /\/assets\/engine\.worker/.test(r.url)).length;
  assert.equal(engine(), 0, "the engine that draws Office files was never started for one the other refused");

  // A model drawn last, on its own: the first of any kind starts the 3D renderer, which with no graphics card holds the
  // page a second or two however harmless it is, and is no measure of the files above.
  put("Points away.gltf", "model/gltf+json", glTf({ buffers: [{ uri: `${at}/model.bin`, byteLength: 36 }], bufferViews: [{ buffer: 0, byteLength: 36 }], images: [{ uri: `${at}/texture.png` }], textures: [{ source: 0 }], materials: [{ pbrMetallicRoughness: { baseColorTexture: { index: 0 } } }], accessors: [{ bufferView: 0, count: 3, type: "VEC3", componentType: 5126, min: [0, 0, 0], max: [1, 1, 1] }], meshes: [{ primitives: [{ attributes: { POSITION: 0 }, material: 0 }] }] }));
  put("Painted.glb", "model/gltf-binary", paintedGlb());
  // And tables longer than are read, which say so.
  const long = (n) => workbook([["Region", "Orders"], ...Array.from({ length: n }, (_, i) => ["Gulf", i])]);
  put("Long book.xlsx", XLSX, long(5_200));
  put("Book.xlsx", XLSX, long(4_999));
  put("Long.csv", "text/csv", `Region,Orders\n${"Gulf,1\n".repeat(200_005)}`);
  await app.run(`(__pill.go({ project: null, screen: { kind: "needs" } }), true)`);
  await app.until(`!document.querySelector(".dlx-c")`, 10_000);
  await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "deliverables" } }), true)`);
  await whole();
  await app.until(`${mine}.length === ${many} && ${mine}.every((e) => e.querySelector(".dlx-show").hasAttribute("data-drawn"))`, 60_000);
  await sleep(500);
  assert.equal(await app.run("window.__ran"), undefined, "nor did anything in the model");
  assert.deepEqual(asked, [], "nor was what it names asked for");
  const drawn = Object.fromEntries(await app.run(`${mine}.map((e) => [e.querySelector(".dlx-n").textContent, e.querySelector(".sp > *").classList[0]])`));
  assert.ok(engine() > 0, "as it is for one it did not");
  const measures = Object.fromEntries(await app.run(`${mine}.map((e) => [e.querySelector(".dlx-n").textContent, e.querySelector(".dlx-plate").textContent.trim()])`));
  assert.deepEqual([measures["Long book.xlsx"], measures["Book.xlsx"], measures["Long.csv"]], ["5,000+ rows", "4,999 rows", "200,000+ rows"]);
  // A `.glb`'s own picture is still on it: its loader reads that from an address of the app's.
  const [r, g, b] = await app.run(`(async () => { const i = ${mine}.find((e) => e.querySelector(".dlx-n").textContent === "Painted.glb").querySelector(".dlx-show img"); await i.decode(); const c = Object.assign(document.createElement("canvas"), { width: 9, height: 9 }); const x = c.getContext("2d"); x.drawImage(i, i.naturalWidth * 0.4, i.naturalHeight * 0.4, i.naturalWidth * 0.2, i.naturalHeight * 0.2, 0, 0, 9, 9); return [...x.getImageData(4, 4, 1, 1).data]; })()`);
  assert.ok(r > g + 60 && r > b + 60, `${[r, g, b]}: red`);
  for (const name of [...Object.keys(files).map((n) => `Bomb ${n}.svg`), "Vast pictures.svg", "One point.gif", "Hidden picture.png", "Two in one.glb", "Cut.png", "Lying book.xlsx", "Lying deck.pptx", "Cut book.xlsx", "Cut deck.pptx"]) assert.equal(drawn[name], "sp-plain", `${name}: said by its kind`);
  for (const name of ["Vast pictures.html", "Pictures as fonts.html", ...Object.keys({ ...PAGE_BOMBS, ...SPARED }).map((n) => `Bomb ${n}.html`)]) assert.equal(drawn[name], "sp-site", name);
  assert.deepEqual(await app.run(`JSON.parse(localStorage.getItem("pill.deliverables.slow") ?? "{}").slow ?? []`), [], "nothing was slow: each was refused before it was drawn");
  for (const name of ["Nested drawing.svg", "Vast.png", "Not a drawing.svg", "Bomb.tar.gz", "Vast.gltf", "Points away.gltf"]) assert.equal(drawn[name], "sp-plain", `${name}: said by its kind`);
  for (const [name, as] of [["Drawing.svg", "sp-picture"], ["Never ends.tar", "sp-pack"], ["Notes.zip", "sp-pack"], ["Spaces.md", "sp-prose"], ["Marked up.md", "sp-prose"], ["Last.md", "sp-prose"], ["Page styles.html", "sp-site"], ["Page pictures.html", "sp-site"]]) assert.equal(drawn[name], as, name);
  // Only pictures of the app's own making, or written out whole, are on the page.
  assert.deepEqual(await app.run(`[...document.querySelectorAll(".dlx-show img")].map((i) => i.src).filter((u) => !/^(blob:|data:image\\/)/.test(u))`), []);
  assert.equal(await app.run(`document.querySelectorAll(".dlx-show :is(iframe,object,embed,script,style,foreignObject,video,audio,canvas,a,form)").length`), 0);
});

test("a drawing that holds the app up does so once, though the page is reloaded or put away for it, or a model is drawn beside it", async () => {
  await drawHere(true);
  const project = JSON.stringify(cmd(app.hub, "project.create", { name: "Slow to draw" })).match(/prj_[0-9A-HJKMNP-TV-Z]{26}/)[0];
  cmd(app.hub, "thread.create", { project, title: "Slow files", harness: "claude-code" });
  const thread = rows(app.hub, "thread").filter((t) => t.title === "Slow files").at(-1).id;
  const put = (name, mime, bytes) => registerKept(app.hub, { project, thread, name, mime, bytes: Buffer.from(bytes) });
  // No file is known here that is slow and not refused: the browser is made to take its time over this one.
  const slow = { reload: "Reloaded.svg", away: "Put away.svg", model: "Beside a model.svg" };
  const scene = (name) => `<svg xmlns="${SVG}" viewBox="0 0 90 60"><title>${name}</title><rect width="60" height="40" fill="#38c"/></svg>`;
  const HOLD = 4_000;
  /** Holds the app up as `name` is first drawn; `then`: what is waiting by the time it lets go. Says what the Library draws in 3D while a drawing is timed. */
  const holds = (name, then = "") => `(() => {
    const draw = CanvasRenderingContext2D.prototype.drawImage;
    CanvasRenderingContext2D.prototype.drawImage = function (img, ...a) {
      if (!window.__held && img instanceof HTMLImageElement && img.src.startsWith("data:image/svg") && atob(img.src.split(",")[1]).includes(${J(`>${name}<`)})) {
        window.__held = true;
        ${then}
        console.info("held up");
        for (const from = Date.now(); Date.now() - from < ${HOLD}; );
      }
      return draw.call(this, img, ...a);
    };
    for (const k of ["drawArrays", "drawElements"]) {
      const was = WebGL2RenderingContext.prototype[k];
      WebGL2RenderingContext.prototype[k] = function (...a) {
        // The Library's engine alone, the one that keeps what it drew: the app warms its capsule up (craft/engine.ts) when it likes.
        if (!this.getContextAttributes()?.preserveDrawingBuffer) return was.apply(this, a);
        window.__models = (window.__models ?? 0) + 1;
        if (JSON.parse(localStorage.getItem("pill.deliverables.slow") ?? "{}").begun?.length) window.__both = true;
        return was.apply(this, a);
      };
    }
  })()`;
  /** `name` is slow to open too, and leaves the app free meanwhile: a model that did not wait for it would be drawn then. */
  const opensLate = (name) => `(() => {
    const decode = HTMLImageElement.prototype.decode;
    HTMLImageElement.prototype.decode = async function () {
      if (this.src.startsWith("data:image/svg") && atob(this.src.split(",")[1]).includes(${J(`>${name}<`)})) await new Promise((r) => setTimeout(r, ${HOLD}));
      return decode.call(this);
    };
  })()`;
  const tile = (name) => `[...document.querySelectorAll(".dlx-c")].find((e) => e.querySelector(".dlx-n")?.textContent === ${J(name)})`;
  const kind = (name) => app.run(`${tile(name)}?.querySelector(".sp > *")?.classList[0] ?? null`);
  const noted = async (id) => (await app.run(`JSON.parse(localStorage.getItem("pill.deliverables.slow") ?? "{}").slow ?? []`)).some((k) => k.startsWith(`${id}|`));
  const open = async () => {
    await app.until(`typeof __pill !== "undefined"`, 30_000);
    await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "deliverables" } }), true)`);
  };
  /** The app opened anew, with `script` in it, or as it is. */
  const started = async (script, run) => {
    await app.run(`(__pill.go({ project: null, screen: { kind: "needs" } }), sessionStorage.clear(), true)`);
    const { identifier } = await app.send("Page.addScriptToEvaluateOnNewDocument", { source: script });
    await app.send("Page.reload", { ignoreCache: false });
    await open();
    await run();
    await app.send("Page.removeScriptToEvaluateOnNewDocument", { identifier });
  };
  /** Opened anew once more, where nothing is slow to draw but what is known to be is still not drawn. */
  const again = async (name) => {
    await app.run("(sessionStorage.clear(), true)");
    await app.send("Page.reload", { ignoreCache: false });
    await open();
    await app.until(`!!${tile(name)}?.querySelector(".sp > *")`, 30_000);
    assert.equal(await kind(name), "sp-plain", `${name}: said by its kind at the next start`);
  };
  const heldUp = async () => {
    const since = saidSince(app.said);
    for (const until = Date.now() + 30_000; !since().some((s) => s.text === "held up"); await sleep(50)) assert.ok(Date.now() < until, "it is drawn, and holds the app up");
  };

  // Reloaded while it is held up, as anyone would.
  const one = put(slow.reload, "image/svg+xml", scene(slow.reload));
  await started(holds(slow.reload), async () => {
    await heldUp();
    await sleep(2_500);
    await app.send("Page.reload", { ignoreCache: false });
    await open();
  });
  assert.equal(await noted(one), true, "reloaded: noted");
  await again(slow.reload);

  // Put away: the page is told so as soon as it is let go, before the drawing's own end.
  const two = put(slow.away, "image/svg+xml", scene(slow.away));
  await started(holds(slow.away, `setTimeout(() => { Object.defineProperty(document, "hidden", { configurable: true, value: true }); document.dispatchEvent(new Event("visibilitychange")); });`), async () => {
    await heldUp();
    await app.until(`document.hidden && !!${tile(slow.away)}?.querySelector(".sp > *")`, 30_000);
  });
  assert.equal(await noted(two), true, "put away: noted");
  await again(slow.away);

  // A model asked for with it: neither is drawn while the other is.
  const three = put(slow.model, "image/svg+xml", scene(slow.model));
  const solid = put("Painted beside.glb", "model/gltf-binary", paintedGlb());
  await started(`${holds(slow.model)};${opensLate(slow.model)}`, async () => {
    await app.until(`!!${tile("Painted beside.glb")}?.querySelector(".sp-picture") && !!${tile(slow.model)}?.querySelector(".sp > *")`, 90_000);
  });
  assert.deepEqual([await noted(three), await noted(solid)], [true, false], "beside a model: the drawing is noted, the model is not");
  assert.deepEqual(await app.run("[window.__held, window.__models > 0, window.__both ?? false]"), [true, true, false], "one after the other");
  await again(slow.model);
  assert.equal(await app.until(`!!${tile("Painted beside.glb")}?.querySelector(".sp-picture")`, 60_000), true, "and the model is still drawn");
});

test("where the browser has a thread for it, a file that takes for ever is stopped there: the app never waits, and it is not drawn again", async (t) => {
  await drawHere(false);
  // The app also warms its capsule up a few seconds in, and that holds the page for seconds where there is no GPU, as here
  // (craft/ShipLayer.tsx): with less motion it does not, and what holds the page is then the files' doing.
  const motion = (value) => app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value }] });
  await motion("reduce");
  t.after(() => motion("no-preference"));
  const project = JSON.stringify(cmd(app.hub, "project.create", { name: "Drawn apart" })).match(/prj_[0-9A-HJKMNP-TV-Z]{26}/)[0];
  cmd(app.hub, "thread.create", { project, title: "Files that take for ever", harness: "claude-code" });
  const thread = rows(app.hub, "thread").filter((t) => t.title === "Files that take for ever").at(-1).id;
  const put = (name, mime, text) => registerKept(app.hub, { project, thread, name, mime, bytes: Buffer.from(text) });
  const quotes = `<style>q{quotes:"${"W".repeat(244)}" "x"}q::before{content:${"open-quote ".repeat(22)}}</style>${"<q></q>".repeat(5_900)}`;
  const slow = [
    put("For ever.html", "text/html", `<title>For ever</title><p>Some words on it</p>${quotes}`),
    put("For ever.svg", "image/svg+xml", `<svg xmlns="${SVG}" viewBox="0 0 760 500"><foreignObject width="760" height="500"><div xmlns="http://www.w3.org/1999/xhtml">${quotes}</div></foreignObject></svg>`),
  ];
  put("Plain.html", "text/html", "<title>Plain</title><style>h1{color:#38c}</style><h1>Some words on it</h1>");
  put("Plain.svg", "image/svg+xml", `<svg xmlns="${SVG}" viewBox="0 0 90 60"><rect width="60" height="40" fill="#38c"/></svg>`);
  const tile = (name) => `[...document.querySelectorAll(".dlx-c")].find((e) => e.querySelector(".dlx-n")?.textContent === ${J(name)})`;
  const all = ["For ever.html", "For ever.svg", "Plain.html", "Plain.svg"];
  // The Library up already, in a project of its own: what its own first start takes is no measure of a file.
  const warm = JSON.stringify(cmd(app.hub, "project.create", { name: "Drawn before" })).match(/prj_[0-9A-HJKMNP-TV-Z]{26}/)[0];
  cmd(app.hub, "thread.create", { project: warm, title: "A plain file", harness: "claude-code" });
  registerKept(app.hub, { project: warm, thread: rows(app.hub, "thread").filter((t) => t.title === "A plain file").at(-1).id, name: "First.svg", mime: "image/svg+xml", bytes: Buffer.from(`<svg xmlns="${SVG}" viewBox="0 0 90 60"><rect width="9" height="9" fill="#38c"/></svg>`) });
  const open = async (id, names) => {
    await app.run(`(__pill.go({ project: ${J(id)}, screen: { kind: "deliverables" } }), true)`);
    await app.until(`${J(names)}.every((n) => [...document.querySelectorAll(".dlx-c")].some((e) => e.querySelector(".dlx-n")?.textContent === n && e.querySelector(".dlx-show")?.hasAttribute("data-drawn")))`, 60_000);
  };
  const start = async () => {
    await app.run(`(__pill.go({ project: null, screen: { kind: "needs" } }), sessionStorage.clear(), true)`);
    await app.send("Page.reload", { ignoreCache: false });
    await app.until(`typeof __pill !== "undefined" && __pill.whole !== false`, 30_000);
    await open(warm, ["First.svg"]);
    await app.run(`(window.__beat = [performance.now()], setInterval(() => window.__beat.push(performance.now()), 20), true)`);
    await open(project, all);
    const [held, took] = await app.run(`(() => { const b = [...window.__beat, performance.now()]; return [Math.max(...b.slice(1).map((t, i) => t - b[i])), b.at(-1) - b[0]]; })()`);
    return { held, took, drawn: Object.fromEntries(await Promise.all(all.map(async (n) => [n, await app.run(`${tile(n)}.querySelector(".sp > *").classList[0]`)]))) };
  };
  const first = await start();
  assert.deepEqual(first.drawn, { "For ever.html": "sp-site", "For ever.svg": "sp-plain", "Plain.html": "sp-site", "Plain.svg": "sp-picture" });
  assert.ok(first.took > 5_000, `${Math.round(first.took)} ms: a file that takes for ever was given its time`);
  assert.ok(first.held < 1_000, `the app was held up ${Math.round(first.held)} ms`);
  assert.ok(await app.run(`!!${tile("Plain.html")}.querySelector("img[src^='blob:']")`), "a page is drawn there");
  const known = await app.run(`JSON.parse(localStorage.getItem("pill.deliverables.slow") ?? "{}").slow ?? []`);
  for (const id of slow) assert.ok(known.some((k) => k.startsWith(`${id}|`)), `${id} is known: ${known}`);
  // At the next start neither is drawn again, which would take 5 s of itself, and the rest are.
  const again = await start();
  assert.deepEqual([again.drawn["For ever.svg"], again.drawn["Plain.svg"]], ["sp-plain", "sp-picture"]);
  assert.ok(again.took < 5_000, `${Math.round(again.took)} ms`);
});
