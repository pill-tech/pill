// The Dark pictures in src/craft/art, drawn by the app's own engine in a review build (craft/ReviewBar.tsx, `art`), as <id>-dark.webp.
// Given a review build from before a change as well, it draws every capsule as the app draws it, Dark and Light, in both
// builds, and compares the canvases pixel for pixel: it fails if any differs. The files in src/craft/art can't tell: WebP
// loses some of each picture, and what it loses changes with the browser that made it.
//   CHROME=… node test/capsule-art-small.mjs <review build's dist> <out folder> [dist of a review build from before]
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
const args = process.argv.slice(2);
if (args.length < 2 || args.length > 3 || args.includes("")) {
  console.error("usage: CHROME=… node test/capsule-art-small.mjs <review build's dist> <out folder> [dist of a review build from before]");
  process.exit(2);
}
const [dist, out, was] = args.map((p) => resolve(p));
for (const d of was ? [dist, was] : [dist]) if (!existsSync(join(d, "index.html"))) throw new Error(`no build in ${d}: it has no index.html`);
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "capsules" });
mkdirSync(out, { recursive: true });
const IDS = ["moss", "porcelain", "cobalt", "butter", "ink", "lilac", "plum", "celadon"];
const J = JSON.stringify;
// Software WebGL will do; and `__raw` is the canvas last made a picture of, before WebP.
const PAGE = `for (const C of [HTMLCanvasElement, OffscreenCanvas]) { const own = C.prototype.getContext; C.prototype.getContext = function (kind, asked) { return own.call(this, kind, kind === "webgl2" ? { ...asked, failIfMajorPerformanceCaveat: false } : asked); }; }
{ const own = HTMLCanvasElement.prototype.toDataURL; HTMLCanvasElement.prototype.toDataURL = function (...as) { const url = own.apply(this, as); globalThis.__raw = this.getContext("2d")?.getImageData(0, 0, this.width, this.height).data; return url; }; }`;
/** Opens the build in `dir` and hands `use` its `art`: a capsule's picture, and its canvas's own pixels (RGBA). */
async function drawing(dir, use) {
  const stop = new AbortController();
  const app = await openApp({ dist: dir, webgl: true, signal: stop.signal });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: PAGE });
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?film=1&capsule=on#/` });
    await app.until("typeof __film !== 'undefined' && !!__film.art", 60_000);
    return await use(async (id, dark, lit) => {
      let url = "";
      let raw = "";
      for (let i = 0; i < 60 && url.length < 2000; i++) {
        [url, raw] = JSON.parse(await app.run(`(() => { const url = __film.art(${J(id)}, ${dark}, 120, ${lit}); let s = ""; for (const b of __raw) s += String.fromCharCode(b); return JSON.stringify([url, btoa(s)]); })()`));
        await new Promise((r) => setTimeout(r, 300));
      }
      if (!url.startsWith("data:image/webp") || url.length < 2000) throw new Error(`${id}: ${url.slice(0, 80)} (${url.length})`);
      return { file: Buffer.from(url.split(",")[1], "base64"), raw: Buffer.from(raw, "base64") };
    });
  } finally {
    await app.close();
    stop.abort();
  }
}
/** Each capsule as the app draws it, by its name and the page it is on. */
async function asDrawn(art) {
  const drawn = new Map();
  for (const id of IDS) for (const dark of [true, false]) drawn.set(`${id} ${dark ? "dark" : "light"}`, (await art(id, dark, false)).raw);
  return drawn;
}
const now = await drawing(dist, async (art) => {
  for (const id of IDS) {
    const { file } = await art(id, true, true);
    writeFileSync(join(out, `${id}-dark.webp`), file);
    console.log(id, file.length, "bytes");
  }
  return was ? asDrawn(art) : null;
});
if (was) {
  const before = await drawing(was, asDrawn);
  const changed = [];
  for (const [name, a] of now) {
    const b = before.get(name);
    if (a.length !== b.length) {
      changed.push(`${name}: another size`);
      continue;
    }
    let values = 0;
    let most = 0;
    for (let k = 0; k < a.length; k++) if (a[k] !== b[k]) (values++, (most = Math.max(most, Math.abs(a[k] - b[k]))));
    if (values) changed.push(`${name}: ${values} of ${a.length} values differ, by ${most} at most`);
  }
  if (changed.length) throw new Error(`the drawn capsules have changed:\n  ${changed.join("\n  ")}`);
  console.log(`the drawn capsules are the same, pixel for pixel (${now.size} compared)`);
}
