#!/usr/bin/env node
// The proof sheets, drawn by a real browser at 2x: `CHROME=... node tools/render-proofs.mjs --out <dir>`
// (playwright-core comes from pill/client/app's own node_modules).

import { mkdirSync, readFileSync, readdirSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { signal, tone } from "./build.mjs";

const HERE = join(dirname(fileURLToPath(import.meta.url)), "..");
const APP = resolve(HERE, "../../../pill/client/app");
const { chromium } = createRequire(join(APP, "package.json"))("playwright-core");
const OUT = resolve(process.argv[process.argv.indexOf("--out") + 1]);
mkdirSync(OUT, { recursive: true });

const font = readFileSync(join(APP, "public/fonts/InstrumentSans-latin.woff2")).toString("base64");
const load = (d) => Object.fromEntries(readdirSync(join(HERE, d)).filter((n) => n.endsWith(".svg")).map((n) => [n.slice(0, -4).replace("pill-", ""), readFileSync(join(HERE, d, n), "utf8")]));
const H = load("hallmarks"), U = load("ui");
const before = readFileSync(join(HERE, "inventory/sprite-before.svg"), "utf8");
const MARKS = [
  ["hive", "Hive", "Four lanes, one shared mind", null],
  ["outcome", "Outcome", "The flag on the summit", "flag"],
  ["inbox", "Inbox", "What needs you, in one tray", "ask"],
  ["deliverable", "Deliverable", "Finished work, stamped", "doc"],
  ["vault", "Vault", "A sealed capsule, a pill for a keyhole", "lock"],
  ["sandbox", "Sandbox", "A pill under a bell jar", "cloud"],
  ["wiki", "Wiki", "An open book, a pill on its page", "book"],
];
const SMALL = [["home", "Home", "home"], ["search", "Search", "search"], ["compose", "New", "compose"], ["threads", "Threads", "bubble"], ["files", "Files", "folder"], ["page", "Page", "doc"], ["routines", "Routines", "rout"], ["usage", "Usage", "chart"], ["overview", "Overview", "overview"], ["views", "Views", "layers"], ["settings", "Settings", "gear"], ["roles", "Roles", "users"], ["person", "Person", "user"], ["bell", "Notifications", null], ["models", "Models", null], ["skills", "Skills", null], ["integrations", "Integrations", "plug"], ["memory", "Memory", "memory"], ["voice", "Voice", "mic"], ["places", "Places", "server"], ["devices", "Devices", "laptop"], ["updates", "Updates", "dl"], ["channels", "Channels", null], ["clock", "Clock", "clock"], ["send", "Send", "send"], ["plus", "Add", "plus"], ["check", "Done", "check"], ["lock", "Lock", "lock"], ["key", "Key", "key"]];

const at = (svg, px) => svg.replace(/ width="\d+" height="\d+"/, ` width="${px}" height="${px}"`);
const old = (id, px) => {
  const m = before.match(new RegExp(`<symbol id="i-${id}" viewBox="([^"]+)">([\\s\\S]*?)</symbol>`));
  return m ? `<svg width="${px}" height="${px}" viewBox="${m[1]}" fill="none" stroke="currentColor" stroke-width="${px <= 14 ? 2 : 1.6}" stroke-linecap="round" stroke-linejoin="round">${m[2]}</svg>` : `<span class="none" style="width:${px}px;height:${px}px"></span>`;
};
/** The two directions not taken, made from the same drawings so only the idea differs. */
const filled = (svg) => svg.replace(/(<(?:circle|rect)[^>]*?data-part="body"|<path data-part="body"(?=[^>]*[zZ]"))/g, '$1 fill="currentColor"');
/** A pill inside its body is knocked out of it; one that stands outside (a handle, a clapper) stays, so this direction is judged fairly. */
const allSolid = (svg, k) => (k === "search" || k === "bell" ? filled(svg) : filled(svg).replace(/<path data-part="body"(?![^>]*fill=)/g, '<path stroke="var(--ground)"').replace(/(data-part="dose") fill="currentColor"/, '$1 fill="var(--ground)"'));
const open = (svg) => svg.replace(/(<(?:circle|rect)[^>]*?data-part="body"|<path data-part="body"(?=[^>]*[zZ]"))/g, '$1 fill="currentColor" fill-opacity=".2"');

/** A mark on its construction grid: the 16 modules, the 3-unit margin, the pill's own outline. */
const built = (svg, px) => {
  const lines = Array.from({ length: 17 }, (_, i) => `<path d="M${i * 3} 0V48M0 ${i * 3}H48" stroke="currentColor" stroke-opacity="${i % 4 ? 0.1 : 0.22}" stroke-width=".12"/>`).join("");
  const d = svg.match(/data-part="dose"[^>]*x="([\d.]+)" y="([\d.]+)" width="([\d.]+)" height="([\d.]+)" rx="([\d.]+)"/).slice(1);
  const body = tone(svg).replace(/^[\s\S]*?<svg[^>]*>/, "").replace(/<\/svg>\s*$/, "").replace('opacity=".4"', 'opacity=".28"');
  return `<svg width="${px}" height="${px}" viewBox="0 0 48 48" fill="currentColor">${lines}<rect x="3" y="3" width="42" height="42" fill="none" stroke="currentColor" stroke-opacity=".5" stroke-width=".16" stroke-dasharray=".8 .8"/>${body}<rect x="${d[0]}" y="${d[1]}" width="${d[2]}" height="${d[3]}" rx="${d[4]}" fill="none" stroke="var(--ground)" stroke-width=".3"/></svg>`;
};

/** The first round's drawing of each icon the second one changed. */
const FIRST = JSON.parse(readFileSync(join(HERE, "inventory/round-1.json"), "utf8"));
/** A drawing at 16 real pixels, each shown 6 wide: what the size does to it, not what a retina screen makes of it. */
const pixels = (svg) => `<canvas class="px" width="16" height="16" data-svg="${encodeURIComponent(svg)}"></canvas>`;

const css = `
@font-face{font-family:"Instrument Sans";src:url(data:font/woff2;base64,${font}) format("woff2");font-weight:400 700}
*{box-sizing:border-box;margin:0}
body{background:#000}
.sheet{--ground:#121311;--panel:#1D1E1B;--text:#F4F4F1;--quiet:#9FA197;width:1600px;padding:88px 96px 96px;background:var(--ground);color:var(--text);font:500 15px/20px "Instrument Sans";-webkit-font-smoothing:antialiased}
.sheet.light{--ground:#F4F4F1;--panel:#E7E7E2;--text:#121311;--quiet:#5A5C54}
h1{font:600 56px/60px "Instrument Sans";letter-spacing:-.028em;max-width:22ch;text-wrap:balance}
h1+p{margin-top:16px;max-width:60ch;color:var(--quiet);font:400 19px/28px "Instrument Sans"}
svg{display:block;flex:none}
.q{color:var(--quiet)}
.seven{display:grid;grid-template-columns:repeat(7,1fr);margin-top:80px}
.seven>div{display:grid;grid-row:span 4;grid-template-rows:subgrid;justify-items:start;gap:8px}
.seven .big{margin:0 0 24px -8px}
.seven b{font-weight:600;font-size:17px}
.seven .q{max-width:17ch;font-size:14px}
.sizes{display:flex;align-items:flex-end;gap:20px;margin:28px 0 0 -3px}
.grid{display:grid;grid-template-columns:repeat(4,1fr);gap:56px 40px;margin-top:72px}
.grid .q{margin-top:4px;font-size:14px;max-width:32ch}
.grid b{display:block;margin-top:18px;font-weight:600;font-size:17px}
.facts{display:grid;grid-template-columns:auto 1fr;gap:10px 28px;align-content:center;font-size:16px;line-height:24px}
.facts dt{color:var(--quiet)}
.facts dd{margin:0}
.pairs{display:grid;grid-template-columns:repeat(3,1fr);gap:0 64px;margin-top:64px}
.pairs .h,.pairs .r{display:grid;grid-template-columns:1fr 28px 28px 40px 28px 28px 48px;align-items:center;justify-items:center;gap:0 6px;height:48px}
.pairs .h{color:var(--quiet);font-size:13px}
.pairs :is(.h,.r)>:first-child{justify-self:start}
.pairs .h .w{grid-column:span 2}
.none{display:block}
.dirs{display:grid;grid-template-columns:repeat(3,1fr);gap:40px;margin-top:64px}
.dirs>div{padding:36px;border-radius:16px}
.dirs>.on{background:var(--panel);--ground:var(--panel)}
.dirs h2{font:600 24px/30px "Instrument Sans";letter-spacing:-.01em}
.dirs p{margin-top:8px;color:var(--quiet);font:400 16px/24px "Instrument Sans";min-height:96px}
.dirs .set{display:grid;grid-template-columns:repeat(4,48px);gap:32px 36px;margin-top:32px}
.dirs .tiny{display:flex;gap:18px;margin-top:40px;color:var(--quiet)}
.states{display:grid;grid-template-columns:repeat(4,1fr);gap:40px;margin-top:72px}
.states h2{font:600 17px/24px "Instrument Sans"}
.states p{color:var(--quiet);font-size:14px}
.states .row{display:flex;gap:28px;margin:24px 0 20px;align-items:center;height:56px}
.round{display:grid;grid-template-columns:repeat(6,1fr);gap:0 32px;margin-top:72px}
.round>div{display:grid;gap:20px;justify-items:start;align-content:start}
.round b{font-weight:600;font-size:17px}
.round .was{color:var(--quiet)}
.round .pair{display:flex;gap:20px;align-items:center}
.px{width:96px;height:96px;image-rendering:pixelated}
.round .cap{font-size:13px;color:var(--quiet);margin-top:8px}
.lines{display:grid;grid-template-columns:repeat(7,1fr);gap:44px 32px;margin-top:88px}
.lines .pair{display:flex;gap:20px;align-items:center;margin-bottom:12px}
.lines .was{color:var(--quiet);opacity:.75}
.lines span{font-size:14px}
.brand{padding:112px 96px}
.brand .line{display:flex;justify-content:space-between;margin-top:88px}
`;
const sheet = (id, theme, html, cls = "") => `<section class="sheet ${theme} ${cls}" id="${id}-${theme}">${html}</section>`;
const sheets = [];
for (const theme of ["dark", "light"]) {
  sheets.push(sheet("01-hallmarks", theme, `<h1>One width. One pill.</h1><p>Seven marks for the seven things only Pill has. Each is solid, cut by one seam, and holds exactly one capsule in the brand's own 2:1.</p><div class="seven">${MARKS.map(([k, n, w]) => `<div><span class="big">${at(H[k], 128)}</span><b>${n}</b><span class="q">${w}</span><span class="sizes">${[48, 24, 16].map((s) => at(H[k], s)).join("")}</span></div>`).join("")}</div>`));
  sheets.push(sheet("02-construction", theme, `<h1>Drawn on 16 pixels, scaled to any</h1><div class="grid">${MARKS.map(([k, n]) => `<div>${built(H[k], 300)}<b>${n}</b></div>`).join("")}<dl class="facts"><dt>Grid</dt><dd>48 units, 16 modules of 3</dd><dt>Live area</dt><dd>42, margin 3</dd><dt>Seam</dt><dd>3, exactly 1px at 16</dd><dt>Lane</dt><dd>6 or 9, exactly 2 or 3px at 16</dd><dt>Pill</dt><dd>2:1, 6 to 12 thick</dd><dt>Ink</dt><dd>One colour, no strokes</dd></dl></div>`));
  const rows = [...MARKS.map(([k, n, , o]) => [H[k], n, o]), ...SMALL.map(([k, n, o]) => [U[k], n, o])], third = Math.ceil(rows.length / 3);
  sheets.push(sheet("03-before-after", theme, `<h1>Before and after, at the sizes the app uses</h1><div class="pairs">${[0, 1, 2].map((c) => `<div><div class="h"><span></span><span class="w">Before</span><span></span><span class="w">After</span><span></span></div>${rows.slice(c * third, (c + 1) * third).map(([svg, n, o]) => `<div class="r"><span>${n}</span><span class="old">${o ? old(o, 16) : ""}</span><span class="old">${o ? old(o, 20) : ""}</span><span></span>${at(svg, 16)}${at(svg, 20)}${at(svg, 32)}</div>`).join("")}</div>`).join("")}</div>`));
  const six = ["home", "search", "threads", "files", "bell", "clock", "overview", "page"], oldOf = { home: "home", search: "search", threads: "bubble", files: "folder", bell: null, clock: "clock", overview: "overview", page: "doc" };
  const bellOld = `<svg width="PX" height="PX" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M6 9a6 6 0 0 1 12 0c0 5 2 6.5 2 6.5H4S6 14 6 9"/><path d="M10.3 19.500a2 2 0 0 0 3.400 0"/></svg>`;
  const thin = (k, px) => (k === "bell" ? bellOld.replaceAll("PX", px) : old(oldOf[k], px));
  sheets.push(sheet("04-directions", theme, `<h1>Three directions, one recommendation</h1><div class="dirs">${[["on", "One width, one pill", "Recommended. One line of 2 and one solid capsule in every icon; Pill's own nouns go fully solid. Nobody else's set can be mistaken for it.", (k, px) => at(U[k], px)], ["", "Thin line, tidied", "Rejected. Fixes the drift and stays anonymous: at 18px its line is 1.2px, and any product could ship it.", thin], ["", "All solid", "Rejected. Loud and legible, but every row shouts equally, so nothing is left to mark what is Pill's own or what is open.", (k, px) => at(allSolid(U[k], k), px)]].map(([on, n, w, f]) => `<div class="${on}"><h2>${n}</h2><p>${w}</p><div class="set">${six.map((k) => f(k, 48)).join("")}</div><div class="tiny">${six.map((k) => f(k, 18)).join("")}</div></div>`).join("")}</div>`));
  const pick = ["home", "files", "threads"];
  sheets.push(sheet("05-states", theme, `<h1>The shape never changes, only its tone</h1><div class="states"><div><h2>At rest</h2><div class="row q">${[...pick.map((k) => at(U[k], 40)), at(H.inbox, 40)].join("")}</div><p>Secondary ink</p></div><div><h2>Pointed at</h2><div class="row">${[...pick.map((k) => at(U[k], 40)), at(H.inbox, 40)].join("")}</div><p>Full ink</p></div><div><h2>Open</h2><div class="row">${[...pick.map((k) => at(open(U[k]), 40)), at(H.inbox, 40)].join("")}</div><p>Full ink, closed bodies filled at 20%</p></div><div><h2>Empty page, 48 and up</h2><div class="row">${["deliverable", "wiki", "sandbox"].map((k) => at(tone(H[k]), 56)).join("")}</div><p>Body at 40%, the pill at full ink</p></div></div>`));
  const redone = MARKS.filter(([k]) => FIRST[`hallmarks/pill-${k}`]), lined = SMALL.filter(([k]) => FIRST[`ui/${k}`]);
  sheets.push(sheet("07-second-look", theme, `<h1>What the second look changed</h1><p>${{ 6: "Six" }[redone.length] ?? redone.length} hallmarks redrawn, each shown at 16 real pixels. First round in grey, now in full ink.</p><div class="round">${redone.map(([k, n]) => `<div><b>${n}</b><span class="was">${pixels(FIRST[`hallmarks/pill-${k}`])}</span>${pixels(H[k])}<span class="pair"><span class="was">${at(FIRST[`hallmarks/pill-${k}`], 48)}</span>${at(H[k], 48)}</span></div>`).join("")}</div><div class="lines">${lined.map(([k, n]) => `<div><div class="pair"><span class="was">${at(FIRST[`ui/${k}`], 40)}</span>${at(U[k], 40)}</div><span>${n}</span></div>`).join("")}</div>`));
  sheets.push(sheet("06-signal-edition", theme, `<h1>One dose of red</h1><p>For the site, films and social. Inside the app the pill stays neutral.</p><div class="line">${MARKS.map(([k]) => at(signal(H[k], theme === "dark" ? "#F4F4F1" : "#121311"), 144)).join("")}</div>`, "brand"));
}
const browser = await chromium.launch({ executablePath: process.env.CHROME, args: ["--no-sandbox"] });
const page = await browser.newPage({ viewport: { width: 1600, height: 1200 }, deviceScaleFactor: 2 });
await page.setContent(`<!doctype html><meta charset="utf-8"><style>${css}</style>${sheets.join("")}`);
await page.evaluate(() => document.fonts.ready);
await page.evaluate(() => Promise.all([...document.querySelectorAll("canvas.px")].map(async (c) => {
  const i = new Image();
  i.src = `data:image/svg+xml,${encodeURIComponent(decodeURIComponent(c.dataset.svg).replaceAll("currentColor", getComputedStyle(c).color).replace(/ width="\d+" height="\d+"/, ' width="16" height="16"'))}`;
  await i.decode();
  c.getContext("2d").drawImage(i, 0, 0, 16, 16);
})));
// The label's own stem, so a claim about weight is a measured one: the ink of an "l", in px at 13px.
console.log("stem at 13px:", await page.evaluate(() => [500, 600].map((w) => {
  const c = Object.assign(document.createElement("canvas"), { width: 1300, height: 1600 }), x = c.getContext("2d");
  x.font = `${w} 1300px "Instrument Sans"`;
  x.fillText("l", 200, 1300);
  const row = x.getImageData(0, 800, 1300, 1).data;
  let n = 0;
  for (let i = 3; i < row.length; i += 4) n += row[i] / 255;
  return `${w}: ${(n / 100).toFixed(2)}px`;
}).join(", ")));
for (const el of await page.$$(".sheet")) {
  const wide = await el.evaluate((n) => [...n.querySelectorAll("*")].filter((e) => e.getBoundingClientRect().right > n.getBoundingClientRect().right - 40).length);
  await el.screenshot({ path: join(OUT, `${await el.getAttribute("id")}.png`) });
  console.log(`${await el.getAttribute("id")}${wide ? `  ${wide} past the margin` : ""}`);
}
await browser.close();
