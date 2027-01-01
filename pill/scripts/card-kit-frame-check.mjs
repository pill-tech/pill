// Pill's card kit (`kit: 1`) in the app's own sandbox frame, in real Chromium,
// WebKit and Firefox (scripts/cards-browser-check.sh runs it, after the relay's
// checks): the page as the hub hands it to the app (its policy, bridge and kit,
// read from crates/hub/src/cards), in the app's frame host page
// (client/app/public/sandbox/frame.html) under that page's own header, dressed by
// the app's own sheet (client/app/src/design/cards.css), on a card in the app's
// Dark and Light on a device in either. Checks what is drawn there, not only what
// is said: the ground behind the words, by its pixels. The same of a page's own
// `prefers-color-scheme`, without the kit and with it: it follows the ground's
// tone, never the device's mode nor the mode's name, and follows it live, whether
// or not it says it is for both modes; and a page's own switch between them wins,
// and gives the choice back; and its own light-dark() colours are drawn as it
// wrote them. Then
// that the page's own sheet wins on what it wrote itself and takes nothing from what
// the kit draws; that figures side by side on a phone neither overlap nor leave
// the page, and keep their size where no smaller one would help; that a figure
// changed moves nothing the reader has scrolled; that a scroll its page starts
// comes to its end; and that a hand on a chart reads its values.
//   node card-kit-frame-check.mjs <pill folder>
// With CARDS_SHOTS=<folder>, pictures go there. Exits 1 on any failure.
import { readFileSync } from "node:fs";
import http from "node:http";
import { join, resolve } from "node:path";
import { chromium, firefox, webkit } from "playwright";

const PILL = resolve(process.argv[2] ?? ".");
const read = (p) => readFileSync(join(PILL, p), "utf8");
const app = read("crates/hub/src/cards/app.rs");
const said = (name) => new RegExp(`pub const ${name}: &str = r#"([\\s\\S]*?)"#;`).exec(app)[1];
const KIT_CSS = read("crates/hub/src/cards/kit/kit.css");
const KIT = `<style>${KIT_CSS}</style><script>${read("crates/hub/src/cards/kit/kit.js")}</script>`;
// And what the app puts in every page it hands to a frame (client/app/src/chat/frameScheme.ts).
const ONE = /const ONE = `(<script>[^`\\]*<\/script>)`;/.exec(read("client/app/src/chat/frameScheme.ts"))[1];
// A page of the kit's is given the app's typeface too (client/app/src/views/fonts.ts `sansFont`): without it every width
// here is that of whatever font the machine has. WIDE is the same one drawn as wide as DejaVu Sans (its figures are 1.14
// times as wide), which some Linux machines draw a page in that is given none: one at its public link.
const [, FAMILY, FILE, WEIGHT] = /const FACES\b[^=]*= \[\s*\{ family: "([^"]+)", file: "([^"]+)", weight: "([^"]+)" \}/.exec(read("client/app/src/views/fonts.ts"));
const face = (more = "") => `<style>@font-face{font-family:"${FAMILY}";src:url(data:font/woff2;base64,${readFileSync(join(PILL, "client/app/public", FILE)).toString("base64")}) format("woff2");font-weight:${WEIGHT};font-style:normal;font-display:block${more}}</style>`;
const FACE = face();
const WIDE = face(";size-adjust:115%");
const handed = (own, kit = KIT, font = FACE) => `<!doctype html>${said("PAGE_POLICY")}${ONE}${kit && font}${said("BRIDGE")}${kit}${own}`;
// The kit as the app hands it on (client/app/src/chat/kitTheme.ts): the ground's tone and its colours said over the kit's.
const [, IN_DARK, IN_LIGHT] = /^:root\{([^{}]*)\}@media \(prefers-color-scheme: ?light\)\{:root\{([^{}]*)\}\}/.exec(KIT_CSS);
const dressed = (tone) => `${KIT}<style>:root{${IN_DARK};${tone === "light" ? IN_LIGHT : ""};color-scheme:${tone}}</style>`;
const HOST = read("client/app/public/sandbox/frame.html");
const POLICY = /\n\/sandbox\/frame\.html\n[\s\S]*?\n {2}Content-Security-Policy: (.*)\n/.exec(read("client/app/public/_headers"))[1];
// The frame's scheme is its element's, said outright by the ground's tone in the app's own sheet, which dresses it here too.
const cards = read("client/app/src/design/cards.css");
if (!/\n\.iac-frame iframe \{[^}]*color-scheme: dark;/.test(cards) || !/\nhtml\[data-ground="paper"\] \.iac-frame iframe,[^{}]*\{\s*color-scheme: light;/.test(cards)) throw new Error("the app's sheet no longer says a frame's scheme by the ground's tone: this check draws another frame than the app's");
const CARD = { dark: [29, 30, 27], light: [231, 231, 226] };

const site = http.createServer((req, res) => {
  if (req.url.startsWith("/sandbox/frame.html")) return res.writeHead(200, { "content-type": "text/html", "content-security-policy": POLICY }).end(HOST);
  if (req.url === "/cards.css") return res.writeHead(200, { "content-type": "text/css" }).end(cards);
  res.writeHead(200, { "content-type": "text/html" }).end('<!doctype html><title>Card</title><link rel="stylesheet" href="/cards.css"><body></body>');
});
await new Promise((done) => site.listen(0, "127.0.0.1", done));
const origin = `http://127.0.0.1:${site.address().port}`;
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

/** The app's page takes a ground of tone `mode`, under the mode `named` (a member's Light may have a dark ground). */
const wear = (page, mode, named = mode) =>
  page.evaluate(
    ([mode, named, ground]) => {
      const root = document.documentElement;
      const word = (m) => (m === "dark" ? "ink" : "paper");
      [root.dataset.mode, root.dataset.ground] = [word(named), word(mode)];
      // The page's own scheme round the frame (app.css).
      root.style.colorScheme = mode;
      document.body.style.cssText = `margin:0;background:rgb(${ground})`;
    },
    [mode, named, CARD[mode].join(",")],
  );
/** `wait`, or after ten seconds an error that says what never came, and of which page: a check that hangs says nothing. */
function soon(wait, what, own) {
  let late;
  const over = new Promise((_, no) => (late = setTimeout(() => no(new Error(`${what} within 10 s: ${own.replace(/\s+/g, " ").slice(0, 200)}`)), 10_000)));
  return Promise.race([wait, over]).finally(() => clearTimeout(late));
}
/** Draws `own` on a card `width` wide on a ground of tone `mode`, `down` the page, and answers its frame. */
async function put(page, own, { mode = "dark", named = mode, kit = KIT, font = FACE, width = 354, down = 0 } = {}) {
  await page.goto(`${origin}/`);
  await wear(page, mode, named);
  const up = page.evaluate(
    ([width, down]) =>
      new Promise((ready) => {
        const box = document.createElement("div");
        box.className = "iac-frame";
        box.style.cssText = `margin-top:${down}px;width:${width}px;height:560px`;
        const frame = document.createElement("iframe");
        frame.setAttribute("sandbox", "allow-scripts allow-forms");
        frame.src = "/sandbox/frame.html#0123456789abcdef01234567";
        window.addEventListener("message", (e) => e.data?.type === "pill-frame-ready" && ready());
        box.append(frame);
        document.body.append(box);
      }),
    [width, down],
  );
  await soon(up, "the frame never said it was ready", own);
  const frame = await (await page.$(".iac-frame iframe")).contentFrame();
  await frame.waitForURL("**/sandbox/frame.html#*");
  // Firefox may load a frame before it gives it its size: a page written then is 0 wide as its scripts run, and has
  // nothing to scroll. By a timer, as a frame out of view may be drawn no frames.
  await soon(frame.evaluate(() => new Promise((done) => { const look = () => (innerWidth > 0 ? done() : setTimeout(look, 5)); look(); })), "the frame had no width", own);
  const told = page.evaluate(
    (html) =>
      new Promise((done) => {
        window.addEventListener("message", (e) => e.data?.pillCard === "size" && setTimeout(done, 700));
        document.querySelector(".iac-frame iframe").contentWindow.postMessage({ type: "pill-frame-doc", channel: "0123456789abcdef01234567", html }, "*");
      }),
    handed(own, kit, font),
  );
  await soon(told, "the page never said its size", own);
  return frame;
}
/** The colour drawn at a point of the page. */
async function pixel(page, x, y) {
  const png = (await page.screenshot({ clip: { x, y, width: 2, height: 2 } })).toString("base64");
  return page.evaluate(async (png) => {
    const at = document.createElement("canvas").getContext("2d");
    const img = new Image();
    img.src = `data:image/png;base64,${png}`;
    await img.decode();
    at.drawImage(img, 0, 0);
    return [...at.getImageData(0, 0, 1, 1).data].slice(0, 3);
  }, png);
}
const lum = (c) => c.map((v) => v / 255).map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((s, v, i) => s + v * [0.2126, 0.7152, 0.0722][i], 0);
const contrast = (a, b) => (Math.max(lum(a), lum(b)) + 0.05) / (Math.min(lum(a), lum(b)) + 0.05);
const rgb = (s) => s.match(/[\d.]+/g).slice(0, 3).map(Number);

// Pages with `prefers-color-scheme` rules of their own: without the kit, its words and a panel; with it, a panel under the kit's words.
const PANEL = { dark: [42, 43, 39], light: [239, 239, 234] };
const ASKS = `<style>.panel{margin-top:20px;height:80px;padding:12px;background:rgb(${PANEL.light})}@media (prefers-color-scheme:dark){.panel{background:rgb(${PANEL.dark})}}</style><p id="w">Words</p><div class="panel">On the panel</div>`;
const BARE = `<meta name="color-scheme" content="light dark"><style>:root{color-scheme:light dark}body{margin:0;padding:18px;color:#121311;background:transparent}@media (prefers-color-scheme:dark){body{color:#f4f4f1}}</style>${ASKS}`;
// The same said in a <meta> alone; and a page for Light alone, which has no colours for Dark.
const META = BARE.replace(":root{color-scheme:light dark}", "");
// The same with nowhere said that it is for both.
const NONE = META.replace('<meta name="color-scheme" content="light dark">', "");
// A page that asks nothing: black words, on whatever a browser puts behind them.
const PLAIN = "<style>body{margin:0;padding:18px}</style><p>Words</p>";
const LIGHT = `<style>:root{color-scheme:light}body{margin:0;padding:18px;color:#121311;background:#fff}</style><p>Words</p>`;
// A button and grey words in colours of the page's own that name both modes and no colour by a word: they are no scheme.
const OWN_INKS = { dark: { btn: [51, 51, 51], grey: [153, 153, 153] }, light: { btn: [17, 17, 17], grey: [102, 102, 102] } };
const COLOURS = `<style>:root{--btn:light-dark(#111111, #333333);--muted:light-dark(#666, #999)}.btn{width:200px;height:40px;color:#fff;background:var(--btn)}.grey{color:var(--muted)}</style><div class="btn">Pay</div><p class="grey">Grey words</p>`;
// Pages with a switch of their own: how each says its colours, and how it is switched ("" gives the choice back).
const INKS = { dark: "#f4f4f1", light: "#121311" };
const inks = (m) => `--ink:${INKS[m]};--panel:rgb(${PANEL[m]})`;
const TURNS = `:root[data-theme=light]{color-scheme:light;${inks("light")}}:root[data-theme=dark]{color-scheme:dark;${inks("dark")}}`;
const PAIRED = `:root{--ink:light-dark(${INKS.light},${INKS.dark});--panel:light-dark(rgb(${PANEL.light}),rgb(${PANEL.dark}))}`;
const RULED = `:root{${inks("light")}}@media (prefers-color-scheme:dark){:root{${inks("dark")}}}`;
const switched = (css) => `<style>${css}body{margin:0;padding:18px;color:var(--ink);background:transparent}.panel{margin-top:20px;height:80px;padding:12px;background:var(--panel)}</style><p id="w">Words</p><div class="panel">On the panel</div>`;
const byAttribute = (to) => (to ? (document.documentElement.dataset.theme = to) : delete document.documentElement.dataset.theme);
const byStyle = (to) => (document.documentElement.style.colorScheme = to || "light dark");
const byMeta = (to) => (document.querySelector("meta[name=color-scheme]").content = to || "light dark");
const SWITCHES = [
  ["by an attribute, its colours by media rules", switched(`:root{color-scheme:light dark}${RULED}${TURNS}`), byAttribute],
  ["by an attribute, its colours by light-dark()", switched(`:root{color-scheme:light dark}${PAIRED}:root[data-theme=light]{color-scheme:light}:root[data-theme=dark]{color-scheme:dark}`), byAttribute],
  ["by its root's style, its colours by light-dark()", switched(`:root{color-scheme:light dark}${PAIRED}`), byStyle],
  ["by its meta, its colours by light-dark()", `<meta name="color-scheme" content="light dark">${switched(PAIRED)}`, byMeta],
  ["by an attribute, never said to be for both", switched(`${RULED}${TURNS}`), byAttribute],
];
const near = (a, b) => a.every((v, i) => Math.abs(v - b[i]) <= 3);
const PLAN = `<body class="stack"><div><pill-figure currency="AED" value="446400"></pill-figure></div><pill-chart id="c"></pill-chart><pill-tabs options="One,Two,Three" value="1"></pill-tabs><label><input id="k" type="checkbox" checked>On</label><label><input id="o" type="radio">Off</label><script>c.series=[{name:'Paid',values:[0,10000,180000]},{name:'Grown',values:[0,500,-29310]}];c.labels=['2026','2031','2036']</script></body>`;
const OWN = `<style>*{margin:0;padding:0;box-sizing:border-box}button{padding:12px 20px;border:1px solid red;border-radius:4px;background:rgb(0,90,0);width:100%;margin-top:9px}.qty{width:72px;border-radius:4px;padding:0 6px}.danger{background:rgb(200,0,0)}.link{color:rgb(1,2,3)}</style><body><pill-tabs id="t" options="One,Two,Three" value="1"></pill-tabs><input class="qty" id="q" type="number" value="4"><button class="danger" id="b">Delete</button><a class="link" id="a" href="#x">More</a><input id="plain"></body>`;
const two = (a, b) => `<pill-figure currency="AED" value="${a}"></pill-figure>|<pill-figure currency="AED" value="${b}"></pill-figure>`.split("|");
const [A, B] = two(446400, 98500);
const PAIRS = {
  columns: `<body><div style="display:grid;grid-template-columns:1fr 1fr;gap:12px"><div>${A}<p class="soft">a month</p></div><div>${B}<p class="soft">in all</p></div></div></body>`,
  "even columns": `<body><div style="display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:12px">${A}${B}</div></body>`,
  row: `<body class="stack"><div class="row">${A}${B}</div></body>`,
  "row of two": `<body class="stack"><div class="row"><div>${A}<p class="soft">a month</p></div><div>${B}<p class="soft">in all</p></div></div></body>`,
  "right to left": `<html dir="rtl"><body class="stack"><div class="row"><div>${A}</div><div>${B}</div></div></body></html>`,
  "a banner out to the page's edges": `<body class="stack"><div style="margin:0 -18px;padding:12px 18px;background:var(--raised)"><div class="row"><div>${A}</div><div>${B}</div></div></div></body>`,
  "a banner as wide as the page's window": `<body class="stack"><div style="width:100vw;margin-left:-18px;padding:12px 18px;background:var(--raised)"><div class="row"><div>${A}</div><div>${B}</div></div></div></body>`,
  "two cards in a row, each cutting off what is past it": `<body class="stack"><div style="display:flex;gap:12px">${[A, B].map((f) => `<div style="flex:none;overflow:hidden;padding:12px;border-radius:16px;background:var(--raised)">${f}</div>`).join("")}</div></body>`,
  "a box that scrolls down": `<body class="stack"><div style="max-height:200px;overflow-y:auto"><div class="row"><div>${A}</div><div>${B}</div></div><div style="height:600px"></div></div></body>`,
  "a box taller than what is in it": `<body class="stack"><div style="height:300px;overflow-y:auto"><div class="row"><div>${A}</div><div>${B}</div></div></div></body>`,
  "an app's main part, not yet full": `<style>body{box-sizing:border-box;height:500px;display:flex;flex-direction:column}main{flex:1;overflow-y:auto}</style><body><main><div class="row"><div>${A}</div><div>${B}</div></div></main></body>`,
  "a box that scrolls either way, as tall as what is in it": `<style>.box{overflow:auto !important}</style><body class="stack"><div class="box"><div class="row"><div>${A}</div><div>${B}</div></div></div></body>`,
  "a box that scrolls down by where it stands on its page": `<style>body > :nth-child(2){overflow-y:auto}</style><body class="stack"><p>Loan</p><div><div class="row"><div>${A}</div><div>${B}</div></div></div></body>`,
  "a page where everything takes its time to change": `<style>*{transition:all .2s}</style><body class="stack"><div class="row"><div>${A}</div><div>${B}</div></div></body>`,
  "a box in a form whose fields are named as what an element says of itself": `<body class="stack"><form>${["attributes", "children", "localName", "namespaceURI"].map((n) => `<input type="hidden" name="${n}">`).join("")}<div style="overflow-y:auto"><div class="row"><div>${A}</div><div>${B}</div></div></div></form></body>`,
  "a form with a field named as what an element is asked, in a box that scrolls down": `<body class="stack"><div style="overflow-y:auto"><form><input type="hidden" name="contains"><div class="row"><div>${A}</div><div>${B}</div></div></form></div></body>`,
  "a box that cuts off what is past it": `<body class="stack"><div style="overflow:hidden;border-radius:16px"><div class="row"><div>${A}</div><div>${B}</div></div></div></body>`,
};
// What runs past its room or over another whatever its figures' size, as its page means it to: they keep the size they have
// alone. `[the size, the page]`.
const MID = `<pill-figure class="mid" currency="AED" value="1240"></pill-figure>`;
const ring = (at) => `<svg viewBox="0 0 120 120" width="120" height="120" style="${at}"><circle cx="60" cy="60" r="54" fill="none" stroke="var(--blue)" stroke-width="10"></circle></svg>`;
const tile = (figure, wide = "") => `<div style="flex:none;${wide}padding:12px;border-radius:16px;background:var(--raised)">${figure}<p class="soft">a month</p></div>`;
const tiles = (figure, wide) => `<body class="stack"><div style="display:flex;gap:12px;overflow-x:auto">${tile(figure, wide).repeat(4)}</div></body>`;
const wrapped = (inner) => `<body class="stack"><div style="overflow-x:auto"><div style="display:flex;gap:12px">${inner}</div></div></body>`;
const menu = (way) => `<body class="stack"><div style="overflow:auto;${way}"><div style="display:flex;gap:12px"><div style="flex:none;width:90px">Menu</div><div style="flex:1;min-width:0;display:flex;gap:12px">${tile(MID).repeat(5)}</div></div></div></body>`;
const full = (inner, main = "") => `<style>body{box-sizing:border-box;height:500px;display:flex;flex-direction:column}main{flex:1;overflow-y:auto;${main}}</style><body><main>${inner}</main></body>`;
const KEPT = {
  "a number in a ring, in one cell of a grid": [24, `<body class="stack"><div style="display:grid;place-items:center">${ring("grid-area:1/1")}<div style="grid-area:1/1">${MID}</div></div></body>`],
  "a figure itself in that cell, at its end": [24, `<body class="stack"><div style="display:grid;place-items:center end">${ring("grid-area:1/1")}${MID.replace("class", 'style="grid-area:1/1" class')}</div></body>`],
  "a number drawn up over a gauge": [24, `<body class="stack"><div>${ring("display:block;margin:0 auto")}<div style="margin-top:-72px;text-align:center">${MID}</div></div></body>`],
  "a row of tiles that scrolls sideways": [24, tiles(MID, "width:140px;")],
  "a row of tiles that scrolls sideways, each as wide as its words": [24, tiles(MID, "")],
  "a row of large tiles that scrolls sideways": [46, tiles(A, "")],
  "six tiles in a row, in a box that scrolls sideways": [24, wrapped(tile(MID).repeat(6))],
  "three tiles in a row, in a box that scrolls sideways": [24, wrapped(tile(MID).repeat(3))],
  "six tiles in a row, in a box that scrolls either way": [24, wrapped(tile(MID).repeat(6)).replace("overflow-x", "overflow")],
  "five tiles in a row, in a box that scrolls either way": [24, wrapped(tile(MID).repeat(5)).replace("overflow-x", "overflow")],
  "three large tiles in a row, in a box that scrolls sideways": [46, wrapped(tile(A).repeat(3))],
  "three figures alone in a row, in a box that scrolls sideways": [46, wrapped(A.repeat(3))],
  "three large tiles in a row, in a box that scrolls sideways and says it never does down": [46, wrapped(tile(A).repeat(3)).replace("overflow-x:auto", "overflow-x:auto;overflow-y:hidden")],
  "four large tiles in a row, in a box that scrolls either way": [46, wrapped(tile(A).repeat(4)).replace("overflow-x", "overflow")],
  "five tiles beside a menu, in a box that scrolls either way": [24, menu("")],
  "five tiles beside a menu, in a box that scrolls either way, right to left": [24, menu("direction:rtl;")],
  "five tiles in a row, a button placed in the room at their box's side": [24, `<body class="stack"><div style="position:relative;overflow:auto;padding-right:40px"><button style="position:absolute;top:8px;right:0;width:36px;padding:0">+</button><div style="display:flex;gap:12px">${tile(MID).repeat(5)}</div></div></body>`],
  "five tiles in a row, a rail fixed over the room at its page's side": [24, full(`<nav style="position:fixed;top:0;right:0;width:40px;height:300px"></nav><div style="display:flex;gap:12px">${tile(MID).repeat(5)}</div>`, "padding-right:40px;")],
  "a wide table in a box that scrolls either way": [24, `<body class="stack"><div style="overflow:auto"><table style="width:900px"><tr><td>${MID}</td><td>one</td><td>two</td></tr></table></div></body>`],
  "a wide table in a box that scrolls": [24, `<body class="stack"><div style="overflow-x:auto"><table style="width:900px"><tr><td>${MID}</td><td>one</td><td>two</td></tr></table></div></body>`],
  "one in a banner out to the page's edges": [46, `<body class="stack"><div style="margin:0 -18px;padding:12px 18px;background:var(--raised)">${A}</div></body>`],
  "one in a banner as wide as the page's window": [46, `<body class="stack"><div style="width:100vw;margin-left:-18px;padding:12px 18px;background:var(--raised)">${A}</div></body>`],
  "a number in a ring, placed over it": [24, `<body class="stack"><div style="position:relative;width:120px;height:120px">${ring("display:block")}<div style="position:absolute;inset:0;display:grid;place-items:center">${MID}</div></div></body>`],
};
// Columns too narrow for what is in them alone, in a box that scrolls: made smaller, never drawn over one another. By the
// text of each and its number, as a word or a picture beside a number is drawn over as well.
const LONG = `<div style="height:900px"></div>`;
const even = (n, each, gap = 12) => `<div style="display:grid;grid-template-columns:repeat(${n},minmax(0,1fr));gap:${gap}px">${each.repeat(n)}</div>`;
const padded = `<div style="padding:12px;border-radius:16px;background:var(--raised)">${A}<p class="soft">a month</p></div>`;
const beside = (what) => `<div style="padding:8px"><div style="display:flex;gap:4px;align-items:center">${what}${A}</div></div>`;
const words = (at) => full(`<div style="display:grid;grid-template-columns:repeat(4,minmax(0,1fr));gap:12px;align-items:${at}">${padded}${`<span class="soft">Due</span>`.repeat(3)}</div>${LONG}`);
const styled = (style) => padded.replace('style="', `style="box-sizing:border-box;${style}`);
const [WORD, PICTURE] = ["a word", "a picture"].map((what) => `four columns of ${what} and a number in an app's main part`);
const NARROW = {
  "four padded tiles in an app's main part, more in it than it shows": full(even(4, padded) + LONG),
  "four padded tiles in an app's main part, not yet full": full(even(4, padded)),
  "four padded tiles in a box that scrolls either way": `<body class="stack"><div style="overflow:auto">${even(4, padded)}</div></body>`,
  "four padded tiles, their columns the main part's own": full(padded.repeat(4) + LONG, "display:grid;grid-template-columns:repeat(4,minmax(0,1fr));gap:12px;"),
  "four padded tiles, each in an element of no box, in an app's main part": full(even(4, `<div style="display:contents">${padded}</div>`) + LONG),
  "four padded tiles placed by the page in an app's main part": full(`<div style="position:relative;height:120px">${[0, 1, 2, 3].map((i) => padded.replace('style="', `style="box-sizing:border-box;position:absolute;top:0;left:${i * 25}%;width:23%;`)).join("")}</div>${LONG}`),
  "four padded tiles in a line, in an element of no kind, in an app's main part": full(`<x-cards>${styled("display:inline-block;width:23%;").repeat(4)}</x-cards>${LONG}`),
  "four padded tiles floated, in an element of no kind, in an app's main part": full(`<x-cards>${styled("float:left;width:23%;margin-right:2%;").repeat(4)}</x-cards>${LONG}`),
  "four padded tiles in a row laid out from its end, in an app's main part": full(`<div style="display:flex;flex-direction:row-reverse;gap:12px">${styled("flex:1;min-width:0;").repeat(4)}</div>${LONG}`),
  "a padded tile beside short words at its top, in an app's main part": words("start"),
  "a padded tile beside short words at its foot, in an app's main part": words("end"),
  [WORD]: full(even(4, beside(`<span class="soft">Due</span>`)) + LONG),
  [PICTURE]: full(even(4, beside(`<svg viewBox="0 0 20 20" width="20" height="20" style="flex:none"><circle cx="10" cy="10" r="9" fill="var(--blue)"></circle></svg>`)) + LONG),
};
// Those of them too narrow even for figures at their least (11px, under which none can be read): left at that, over what is
// beside them by no more than this many px, as making room is their page's to do. By the font they are drawn in.
const FONTS = [["", FACE, { [PICTURE]: 2 }], [", in a font as wide as DejaVu Sans", WIDE, { [WORD]: 4, [PICTURE]: 12 }]];
// What a reader has scrolled, beside a pair whose sizes are found again as one of them changes: `s` is what is scrolled.
// The browser is told not to keep a page's place by itself (`overflow-anchor`): WebKit to 26 does not, and one that does
// hides a page drawn back.
const PAIR = `<div class="row"><div>${A}</div><div>${B}</div></div>`;
const FOOT = `<div style="height:900px"></div><input type="range" id="r">`;
const STAYS = {
  "a page at its foot": `<html id="s"><body class="stack">${PAIR}${FOOT}</body></html>`,
  "a page at its foot, tiles in it": `<html id="s"><body class="stack">${PAIR}<div style="display:flex;gap:12px;overflow-x:auto">${tile(A).repeat(4)}</div>${FOOT}</body></html>`,
  "a row of tiles at its end": `<body class="stack">${PAIR}<div id="s" style="display:flex;gap:12px;overflow-x:auto">${tile(A).repeat(4)}</div><input type="range" id="r"></body>`,
  "a box at its foot, the pair in it": `<body class="stack"><div id="s" style="height:300px;overflow-y:auto">${PAIR}${FOOT}</div></body>`,
  "a box at its foot, the pair in another in it": `<body class="stack"><div id="s" style="height:300px;overflow-y:auto"><div style="overflow-y:auto">${PAIR}</div>${FOOT}</div></body>`,
  "a box at its foot that cuts off its sides, the pair in it": `<body class="stack"><div id="s" style="height:300px;overflow:hidden auto">${PAIR}${FOOT}</div></body>`,
};
// What the page scrolls itself: as it is read, before the kit has looked at it. `[the page, its box's own style]`.
const ROW = "display:flex;gap:12px;overflow-x:auto";
const LOADS = {
  "a row of tiles": [`<body class="stack"><div id="s" style="${ROW}">${tile(A).repeat(4)}</div><script>document.getElementById("s").scrollTo(120, 0)</script></body>`, ROW],
  "a row of tiles, dressed by a class": [`<style>.tiles{${ROW}}</style><body class="stack"><div id="s" class="tiles">${tile(A).repeat(4)}</div><script>document.getElementById("s").scrollTo(120, 0)</script></body>`, null],
  "a row of tiles, dressed by where it stands": [`<style>body > :nth-child(2){${ROW}}</style><body class="stack"><p>Loans</p><div id="s">${tile(A).repeat(4)}</div><script>document.getElementById("s").scrollTo(120, 0)</script></body>`, null],
  "a box that scrolls down": [`<body class="stack"><div id="s" style="height:300px;overflow-y:auto">${A}<div style="height:900px"></div></div><script>document.getElementById("s").scrollTo(0, 120)</script></body>`, "height:300px;overflow-y:auto"],
};
// What a page scrolls smoothly before the kit has looked at the row: to 400 each time, by its `go()`. `[the page, how often]`.
const smooth = (inner, script) => `<body class="stack">${inner}<script>const s = document.getElementById("s"); const to = () => s.scrollTo({ left: 400, behavior: "smooth" }); ${script}</script></body>`;
const rowUnder = (by, before = "", as = (row) => row) => `<style>x-row{display:block}${by}{${ROW}}</style>${smooth(before + as(`<div id="s" class="tiles">${tile(A).repeat(4)}</div>`), "to(); const go = () => {}")}`;
const STARTS = `<script>let made = 0; customElements.define("x-row", class extends HTMLElement { constructor() { super(); made++; } connectedCallback() { made++; } })</script>`;
// What is asked of the row and what it then does, said where it does not come to its end: every scroll asked for, by the page
// or the kit, and each place it is seen at. `[ms, what, …]`.
const WATCH = `<script>
  var told = [];
  {
    const say = (e, ...what) => e.id === "s" && told.push([Math.round(performance.now()), ...what, "at " + Math.round(left.get.call(e)), "of " + (e.scrollWidth - e.clientWidth)]);
    const left = Object.getOwnPropertyDescriptor(Element.prototype, "scrollLeft");
    for (const name of ["scrollTo", "scroll", "scrollBy", "scrollIntoView"]) {
      const was = Element.prototype[name];
      Element.prototype[name] = function (...to) { say(this, name, JSON.stringify(to)); return was.apply(this, to); };
    }
    Object.defineProperty(Element.prototype, "scrollLeft", { ...left, set(to) { say(this, "scrollLeft =", to); left.set.call(this, to); } });
    for (const type of ["scroll", "scrollend"]) addEventListener(type, (e) => e.target.id && say(e.target, type), true);
  }
</script>`;
const SMOOTH = {
  "as its page is read": [smooth(`<div id="s" style="${ROW}">${tile(A).repeat(4)}</div>`, "to(); const go = () => {}"), 1],
  "as its page is read, a pair on it": [smooth(`${PAIR}<div id="s" style="${ROW}">${tile(A).repeat(4)}</div>`, "to(); const go = () => {}"), 1],
  "as its page is read, by its style": [smooth(`<div id="s" style="${ROW};scroll-behavior:smooth">${tile(A).repeat(4)}</div>`, "s.scrollLeft = 400; const go = () => {}"), 1],
  "each time its page draws it again": [smooth(`<div id="list"></div>`, `const go = () => { list.innerHTML = '<div style="${ROW}">' + ${JSON.stringify(tile(A).repeat(4))} + "</div>"; list.firstChild.id = "s"; document.getElementById("s").scrollTo({ left: 400, behavior: "smooth" }); }`), 3],
  "dressed by a word that starts as a handler does": [rowUnder("[only]", "", (row) => row.replace("<div", "<div only")), 1],
  "dressed by the figures in it": [rowUnder(".tiles:has(pill-figure)"), 1],
  "dressed by what stands before it": [rowUnder("p + .tiles", "<p>Loans</p>"), 1],
  "dressed as an element of no kind": [rowUnder("x-row", "", (row) => row.replace(/^<div/, "<x-row").replace(/div>$/, "x-row>")), 1],
  "dressed as an element of the page's own": [rowUnder("x-row", STARTS, (row) => row.replace(/^<div/, "<x-row").replace(/div>$/, "x-row>")), 1],
  "dressed by an element of the page's own round it": [rowUnder("x-row .tiles", STARTS, (row) => `<x-row>${row}</x-row>`), 1],
  "as its first figure is put in it": [smooth(`<div id="s" style="${ROW}">${tile("").repeat(9)}</div>`, `const go = () => { s.insertAdjacentHTML("beforeend", ${JSON.stringify(tile(A))}); to(); }`), 1],
};

let failed = 0;
for (const [name, type] of [["chromium", chromium], ["webkit", webkit], ["firefox", firefox]]) {
  const errors = [];
  // The device's own mode. Playwright's `colorScheme` is forced on every frame in Chromium, over the scheme a frame has
  // from its element, which no device does: there the browser is started in that mode instead, and nothing is forced.
  // Nor are its letters fitted to whole pixels, as headless Chromium fits them on Linux by its own default (full hinting),
  // whatever the machine's font settings say: the same typeface is then wider at 11px than it is in the other two browsers.
  const started = async (device) => {
    const own = name === "chromium";
    const browser = await type.launch(own ? { args: ["--font-render-hinting=none", `--blink-settings=preferredColorScheme=${device === "dark" ? 0 : 1}`] } : {});
    const page = await (await browser.newContext({ viewport: { width: 390, height: 600 }, colorScheme: own ? null : device })).newPage();
    page.on("pageerror", (e) => errors.push(e.message));
    page.on("console", (m) => m.type() === "error" && errors.push(m.text()));
    await page.goto(`${origin}/`);
    if ((await page.evaluate(() => matchMedia("(prefers-color-scheme: dark)").matches)) !== (device === "dark")) throw new Error(`${name} did not start as a ${device} device`);
    return [browser, page];
  };
  const check = (ok, what) => {
    if (!ok) failed++;
    console.log(`${ok ? "PASS" : "FAIL"} ${name}: ${what}`);
  };
  let [browser, page] = await started("light");
  const shot = (what) => process.env.CARDS_SHOTS && page.screenshot({ path: `${process.env.CARDS_SHOTS}/frame-${name}-${what}.png` });
  try {
    for (const device of ["light", "dark"]) {
      if (device === "dark") {
        await browser.close();
        [browser, page] = await started(device);
      }
      for (const mode of ["dark", "light"]) {
        const frame = await put(page, PLAN, { mode });
        const ink = rgb(await frame.evaluate(() => getComputedStyle(document.body).color));
        const ground = await pixel(page, 250, 24);
        check(near(ground, CARD[mode]) && contrast(ink, ground) >= 7, `app ${mode} on a ${device} device: the card shows through (${ground}), its words ${contrast(ink, ground).toFixed(1)}:1 on it`);
        if (mode !== device) await shot(`app-${mode}-device-${device}`);
      }
      // What a page asks for itself. `[the page, the ground's tone, the mode's name]`.
      const drawn = async (what, frame, mode) => {
        const at = await frame.evaluate(() => { const r = document.querySelector(".panel").getBoundingClientRect(); return { dark: matchMedia("(prefers-color-scheme: dark)").matches, light: matchMedia("(prefers-color-scheme: light)").matches, ink: getComputedStyle(document.body).color, y: r.y + r.height / 2 }; });
        const scheme = await page.evaluate(() => getComputedStyle(document.querySelector(".iac-frame iframe")).colorScheme);
        const [ground, panel, ink] = [await pixel(page, 250, 8), await pixel(page, 250, at.y), rgb(at.ink)];
        check(scheme === mode && at.dark === (mode === "dark") && at.light === (mode === "light") && near(ground, CARD[mode]) && near(panel, PANEL[mode]) && contrast(ink, ground) >= 7 && contrast(ink, panel) >= 7, `${what}: its frame is ${scheme}, it is told ${at.dark ? "dark" : "light"}, its words ${contrast(ink, ground).toFixed(1)}:1 on the card (${ground}) and ${contrast(ink, panel).toFixed(1)}:1 on its panel (${panel})`);
      };
      for (const [kind, own, kitted] of [["without the kit", BARE, false], ["that names both in a meta alone", META, false], ["that names neither", NONE, false], ["of the kit's", ASKS, true], ["of the kit's that names both", `<style>:root{color-scheme:light dark}</style>${ASKS}`, true]]) {
        for (const [mode, named] of [["dark", "dark"], ["light", "light"], ["dark", "light"], ["light", "dark"]]) {
          const frame = await put(page, own, { mode, named, kit: kitted ? dressed(mode) : "" });
          await drawn(`a page ${kind} with rules of its own, app ${named}${named === mode ? "" : ` with a ${mode} ground`} on a ${device} device`, frame, mode);
          if (mode !== device && named === mode && (own === BARE || own === ASKS || own === NONE)) await shot(`own-${kitted ? "kit" : own === NONE ? "none" : "bare"}-app-${mode}-device-${device}`);
        }
      }
      for (const mode of ["dark", "light"]) {
        const frame = await put(page, LIGHT, { mode, kit: "" });
        const at = await frame.evaluate(() => [getComputedStyle(document.documentElement).colorScheme, document.documentElement.getAttribute("style")]);
        const ground = await pixel(page, 250, 8);
        check(at[0] === "light" && at[1] === null && ground.every((v) => v >= 252), `a page for Light alone keeps to it, app ${mode} on a ${device} device (${at}; ${ground})`);
        const bare = await (await put(page, PLAIN, { mode, kit: "" })).evaluate(() => [getComputedStyle(document.documentElement).colorScheme, document.documentElement.getAttribute("style"), document.styleSheets.length].join());
        check(bare === "normal,,1", `a page that asks nothing is left as it is, app ${mode} on a ${device} device (${bare})`);
      }
      for (const [kind, own, only] of [["for both", BARE], ["for Light alone", LIGHT, "light"], ["of the kit's", ASKS]]) {
        for (const mode of ["dark", "light"]) {
          const frame = await put(page, own + COLOURS, { mode, kit: own === ASKS ? dressed(mode) : "" });
          const at = await frame.evaluate(() => { const b = document.querySelector(".btn"), r = b.getBoundingClientRect(); return { x: r.right - 10, y: r.y + r.height / 2, label: getComputedStyle(b).color, grey: getComputedStyle(document.querySelector(".grey")).color }; });
          const [button, label, grey, is] = [await pixel(page, at.x, at.y), rgb(at.label), rgb(at.grey), OWN_INKS[only ?? mode]];
          check(near(button, is.btn) && near(grey, is.grey) && contrast(label, button) >= 7, `a page ${kind} keeps its own light-dark() colours, app ${mode} on a ${device} device: its button ${button}, the label ${contrast(label, button).toFixed(1)}:1 on it, its grey words ${grey}`);
        }
      }
      for (const [kind, own] of [["", BARE], [" that names neither", NONE]]) {
        const open = await put(page, own, { mode: "dark", kit: "" });
        for (const mode of ["light", "dark"]) {
          await wear(page, mode);
          await sleep(400);
          await drawn(`a page${kind} left open as the app turns ${mode} on a ${device} device`, open, mode);
        }
      }
      for (const [kind, own, turn] of SWITCHES) {
        for (const mode of ["dark", "light"]) {
          const other = mode === "dark" ? "light" : "dark";
          const frame = await put(page, own, { mode, kit: "" });
          const where = `a page switched ${kind}, on a ${device} device`;
          /** Drawn in `to`: on the card where that is the app's too, else on what the browser puts behind it. */
          const chosen = async (what, app, to) => {
            await sleep(200);
            const at = await frame.evaluate(() => { const r = document.querySelector(".panel").getBoundingClientRect(); return { ink: getComputedStyle(document.body).color, y: r.y + r.height / 2 }; });
            const [ground, panel, ink] = [await pixel(page, 250, 8), await pixel(page, 250, at.y), rgb(at.ink)];
            check((app !== to || near(ground, CARD[to])) && near(panel, PANEL[to]) && contrast(ink, ground) >= 7 && contrast(ink, panel) >= 7, `${where}, ${what}: its words ${contrast(ink, ground).toFixed(1)}:1 on ${ground} and ${contrast(ink, panel).toFixed(1)}:1 on its panel (${panel})`);
          };
          await frame.evaluate(turn, other);
          await chosen(`to ${other} in a ${mode} app`, mode, other);
          await frame.evaluate(turn, mode);
          await chosen(`back to ${mode} in a ${mode} app`, mode, mode);
          await wear(page, other);
          await chosen(`left at ${mode} as the app turns ${other}`, other, mode);
          await frame.evaluate(turn, "");
          await chosen(`given back in a ${other} app`, other, other);
          await wear(page, mode);
          await chosen(`given back, as the app turns ${mode}`, mode, mode);
        }
      }
    }

    let frame = await put(page, PLAN);
    const faces = await frame.evaluate(() => [...document.fonts].map((f) => `${f.family.replaceAll('"', "")} ${f.status}`));
    check(faces.join() === `${FAMILY} loaded`, `its words and figures are in the app's own typeface, not the machine's (${faces})`);
    const plot = await frame.locator("pill-chart").boundingBox();
    const svg = await frame.locator("pill-chart svg").boundingBox();
    const ends = () => frame.evaluate(() => [...document.querySelectorAll("pill-chart .ends > span")].map((e) => e.textContent));
    const rest = await ends();
    await page.mouse.move(plot.x + plot.width / 2, svg.y + 40);
    await page.mouse.down();
    const held = await ends();
    const faint = await frame.evaluate(() => { const s = getComputedStyle(document.querySelector("pill-chart svg")); return s.maskImage || s.webkitMaskImage; });
    await sleep(250);
    await shot("hand-on-chart");
    await page.mouse.up();
    check(JSON.stringify([rest, held, await ends()]) === JSON.stringify([["2026", "2036"], ["2031", "10,000500"], ["2026", "2036"]]), `a hand on the chart reads its values, and lets go of them (${JSON.stringify([rest, held])})`);
    check(/gradient/.test(faint) && (await frame.locator("pill-chart").boundingBox()).height === plot.height, "what comes after is fainter, and nothing moves");
    const tick = await frame.evaluate(() => { const of = (i) => { const e = document.getElementById(i); const s = getComputedStyle(e); return [e.offsetWidth, e.offsetHeight, s.borderTopLeftRadius, getComputedStyle(e, "::before").width]; }; return [of("k"), of("o")]; });
    check(tick[0].join() === "20,20,999px,14px" && tick[1].slice(0, 3).join() === "20,20,999px", `a round tick (${tick})`);

    frame = await put(page, OWN);
    const own = () => frame.evaluate(() => { const of = (e) => getComputedStyle(e); const [q, b, a, plain] = ["q", "b", "a", "plain"].map((i) => document.getElementById(i)); const tab = document.querySelector("pill-tabs button"); const box = document.querySelector("pill-tabs").getBoundingClientRect(); return { field: [q.offsetWidth, of(q).borderTopLeftRadius, of(q).paddingLeft], button: of(b).backgroundColor, link: of(a).color, plain: [of(plain).borderTopLeftRadius, of(plain).paddingLeft], body: of(document.body).paddingLeft, tab: [of(tab).borderTopWidth, of(tab).backgroundColor, of(tab).marginTop, of(tab).borderTopLeftRadius], tabs: Math.round(box.height), inside: [...document.querySelectorAll("pill-tabs button")].every((e) => e.getBoundingClientRect().right <= box.right) }; });
    let got = await own();
    check(got.field.join() === "72,4px,6px" && got.link === "rgb(1, 2, 3)", `a page's class wins on its field and its link (${got.field}; ${got.link})`);
    check(got.body === "18px" && got.plain.join() === "999px,14px", `its reset leaves the card's room and a plain field's (${got.body}; ${got.plain})`);
    check(got.tab.join("|") === "0px|rgba(0, 0, 0, 0)|0px|999px" && got.tabs === 34 && got.inside, `its own buttons' look does not reach the tabs (${got.tab}, ${got.tabs}px)`);
    await frame.locator("#b").hover();
    await sleep(400);
    got = await own();
    check(got.button === "rgb(200, 0, 0)", `and its button keeps its colour under a mouse (${got.button})`);

    for (const [as, font] of FONTS) {
      for (const [what, html] of Object.entries(PAIRS)) {
        frame = await put(page, html, { width: 390, font });
        const at = await frame.evaluate(() => ({ figures: [...document.querySelectorAll("pill-figure")].map((f) => { const l = f.firstElementChild.getBoundingClientRect(); const r = f.lastElementChild.getBoundingClientRect(); return { l: l.left, r: r.right, size: parseFloat(getComputedStyle(f).fontSize) }; }).sort((a, b) => a.l - b.l), wide: document.documentElement.scrollWidth, at: innerWidth }));
        const [x, y] = at.figures;
        check(x.r <= y.l && x.l >= 17.5 && y.r <= at.at - 17.5 && at.wide <= at.at && Math.min(x.size, y.size) >= 15, `two figures in ${what} at 390px${as}: ${x.l.toFixed(0)} to ${x.r.toFixed(0)}, ${y.l.toFixed(0)} to ${y.r.toFixed(0)} of ${at.at}, at ${x.size.toFixed(1)} and ${y.size.toFixed(1)}px, the page ${at.wide} wide`);
        if (what === "columns" && font === FACE) await shot("two-figures");
      }
    }
    for (const [what, [size, html]] of Object.entries(KEPT)) {
      frame = await put(page, html, { width: 390 });
      const sizes = await frame.evaluate(() => [...document.querySelectorAll("pill-figure")].map((f) => parseFloat(getComputedStyle(f).fontSize)));
      check(sizes.length > 0 && sizes.every((s) => s === size), `${what}: ${size}px, as alone (${sizes})`);
    }
    const tiled = [];
    for (const [as, font, over] of FONTS) {
      frame = await put(page, wrapped(tile(A).repeat(3)).replace("overflow-x", "overflow"), { width: 390, font });
      const three = await frame.evaluate(() => { const s = document.querySelector("body > div"); return [s.scrollWidth - s.clientWidth, ...[...document.querySelectorAll("pill-figure")].map((f) => parseFloat(getComputedStyle(f).fontSize))]; });
      check(three[0] === 0 && three.slice(1).every((s) => s > (font === WIDE ? 11 : 15) && s < 46), `three large tiles in a row, in a box that scrolls either way${as}: fitted, and nothing left to scroll (${three})`);
      tiled.push(three.slice(1));
      for (const [what, html] of Object.entries(NARROW)) {
        frame = await put(page, html, { width: 390, font });
        const at = await frame.evaluate(() => {
          const drawn = [...document.querySelectorAll("pill-figure, span.soft, svg")].filter((e) => !e.parentElement.closest("pill-figure, svg")).map((e) => { const held = e.localName === "pill-figure"; return { l: (held ? e.firstElementChild : e).getBoundingClientRect().left, r: (held ? e.lastElementChild : e).getBoundingClientRect().right }; }).sort((a, b) => a.l - b.l);
          return { laps: drawn.slice(1).map((s, i) => Math.max(0, +(drawn[i].r - s.l).toFixed(1))), sizes: [...document.querySelectorAll("pill-figure")].map((f) => parseFloat(getComputedStyle(f).fontSize)) };
        });
        const most = over[what];
        check(at.laps.length > 1 && at.laps.every((l) => l <= (most ?? 0.5)) && new Set(at.sizes).size === 1 && (!most || at.sizes[0] === 11), `${what}${as}: ${most ? `at their least, none over another by more than ${most}px` : "none drawn over another"} (${at.laps}), at ${at.sizes}px`);
      }
    }
    // Else all that is checked in the wide font is checked in the app's own twice.
    const [usual, wide] = tiled;
    check(wide.length === 3 && wide.every((s, i) => s < usual[i]), `the wide font is drawn wider than the app's typeface: the three tiles are smaller in it (${wide}; ${usual})`);
    for (const [what, html] of Object.entries(STAYS)) {
      frame = await put(page, `<style>*{overflow-anchor:none}</style>${html}`, { width: 390 });
      const at = () => frame.evaluate(() => { const s = document.getElementById("s"); return [s.scrollLeft, s.scrollTop, document.getElementById("r").getBoundingClientRect().top].map(Math.round); });
      await frame.evaluate(() => document.getElementById("s").scrollTo({ left: 9999, top: 9999, behavior: "instant" }));
      await sleep(200);
      const was = await at();
      const moved = [];
      for (const value of [446500, 447200, 451900]) {
        await frame.evaluate((v) => (document.querySelector("pill-figure").value = v), value);
        await sleep(500);
        moved.push(await at());
      }
      const small = await frame.evaluate(() => parseFloat(getComputedStyle(document.querySelector("pill-figure")).fontSize));
      check(was[0] + was[1] > 100 && small < 46 && moved.every((m) => m.join() === was.join()), `${what} stays where it is as a figure changes (${was}; ${moved.join(" / ")})`);
    }
    for (const [what, [html, style]] of Object.entries(LOADS)) {
      frame = await put(page, html, { width: 390 });
      const at = await frame.evaluate(() => { const s = document.getElementById("s"); return [s.scrollLeft + s.scrollTop, s.getAttribute("style")]; });
      check(at[0] === 120 && at[1] === style, `${what} its page scrolled as it was read is where it was put, its style as written (${JSON.stringify(at)})`);
    }
    for (const [what, [html, times]] of Object.entries(SMOOTH)) {
      frame = await put(page, WATCH + html, { width: 390 });
      const ends = [];
      for (let i = 0; i < times; i++) {
        ends.push(await frame.evaluate(async () => {
          go();
          await new Promise((done) => setTimeout(done, 2000));
          return Math.round(document.getElementById("s").scrollLeft);
        }));
      }
      check(ends.every((e) => e === 400), `a row of tiles scrolls on smoothly to 400 ${what} (${ends})`);
      if (html.includes(STARTS)) check((await frame.evaluate(() => made)) === 2, `and that element is started once`);
      if (ends.some((e) => e !== 400)) console.log(`     ${name}: ${JSON.stringify(await frame.evaluate(() => told))}`);
    }
    // A page's own element round it all is started once, and what the kit asks of its boxes leaves nothing on the page.
    frame = await put(page, `<body class="stack"><script>let made = 0; customElements.define("x-app", class extends HTMLElement { connectedCallback() { made++; this.innerHTML = ${JSON.stringify(`<div style="overflow-y:auto">${PAIR}</div>`)}; } })</script><x-app></x-app></body>`, { width: 390 });
    const once = await frame.evaluate(() => [made, document.querySelectorAll("body").length, document.querySelectorAll("pill-figure").length, parseFloat(getComputedStyle(document.querySelector("pill-figure")).fontSize)]);
    check(once.slice(0, 3).join() === "1,1,2" && once[3] < 46, `a page's own element is started once, and its pair fits (${once})`);
    // Nor what the page says of its window since: its `<body onresize>` is not put back, nor an element of its own made of
    // one of the browser's (which WebKit has none of) started again.
    frame = await put(page, `<body class="stack" onresize="window.old = 1"><script>let made = 0; try { customElements.define("x-part", class extends HTMLDivElement { connectedCallback() { made++; } constructor() { super(); made += 10; } }, { extends: "div" }); } catch {} window.onresize = () => (window.now = 1);</script><div is="x-part"><div style="overflow-y:auto">${PAIR}</div></div></body>`, { width: 390 });
    const since = await frame.evaluate(() => { window.dispatchEvent(new Event("resize")); return [window.old ?? 0, window.now ?? 0, made, parseFloat(getComputedStyle(document.querySelector("pill-figure")).fontSize)]; });
    check(since[0] === 0 && since[1] === 1 && since[2] === (name === "webkit" ? 0 : 11) && since[3] < 46, `what a page says of its window since is kept, its part started once, and its pair fits (${since})`);
    // A press that scrolls a row of tiles smoothly and changes a figure, which changes again on the way.
    frame = await put(page, `<body class="stack">${PAIR}<div id="s" style="display:flex;gap:12px;overflow-x:auto">${tile(A).repeat(4)}</div></body>`, { width: 390 });
    const gone = await frame.evaluate(async () => {
      const [s, f] = [document.getElementById("s"), document.querySelector("pill-figure")];
      const wait = (ms) => new Promise((done) => setTimeout(done, ms));
      s.scrollTo({ left: 400, behavior: "smooth" });
      f.value = 446500;
      await wait(120);
      f.value = 447200;
      await wait(2000);
      return [Math.round(s.scrollLeft), s.scrollWidth - s.clientWidth, parseFloat(getComputedStyle(f).fontSize)];
    });
    check(gone[0] === 400 && gone[1] > 400 && gone[2] < 46, `a row of tiles scrolls on smoothly as figures change (${gone[0]} of 400, ${gone[1]} at most, the pair at ${gone[2]}px)`);
    // Four in columns too narrow for them at any size: as small as they go, not drawn over one another.
    frame = await put(page, `<body><div style="display:grid;grid-template-columns:repeat(4,minmax(0,1fr));gap:12px">${`<div>${A}</div>`.repeat(4)}</div></body>`, { width: 300 });
    const least = await frame.evaluate(() => [...document.querySelectorAll("pill-figure")].map((f) => parseFloat(getComputedStyle(f).fontSize)));
    check(least.every((s) => s === 11), `four in columns narrower than they can be: their least (${least})`);
    frame = await put(page, `<body class="stack"><div><pill-figure id="f" currency="AED" value="446400"></pill-figure></div><table style="width:900px"><tr><td>wide</td></tr></table></body>`, { width: 390 });
    check((await frame.evaluate(() => getComputedStyle(document.getElementById("f")).fontSize)) === "46px", "one alone is as large as ever, whatever else on the page is too wide");
    frame = await put(page, `<body class="stack"><div style="text-align:right"><pill-figure currency="AED" value="446400"></pill-figure></div></body>`, { width: 390 });
    check((await frame.evaluate(() => document.documentElement.scrollWidth)) === 390, "nor does one at the page's far edge make it go sideways");
    // Scrolled out of view a frame may be drawn no frames at all: its figures are to have their size, and it its height, before it is seen.
    frame = await put(page, PAIRS["row of two"], { down: 6000 });
    await sleep(1500);
    const unseen = await frame.evaluate(() => [document.documentElement.scrollWidth, innerWidth]);
    check(unseen[0] <= unseen[1], `two figures fit in a frame not yet scrolled to (${unseen[0]} of ${unseen[1]})`);
    check(errors.length === 0, `nothing thrown or refused (${errors.join("; ")})`);
  } catch (e) {
    check(false, String(e?.stack ?? e).slice(0, 600));
  }
  await browser.close();
}
site.close();
console.log(failed ? `${failed} failed` : "card kit frame: all pass");
process.exit(failed ? 1 : 0);
