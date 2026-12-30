// The Dark pictures in src/craft/art, drawn by the app's own engine in a review build (craft/ReviewBar.tsx, `art`), as <id>-dark.webp.
// It also draws both older pictures of each as they were, and says how far they are from the files here: what the drawn
// capsules look like has not changed if they are the same.
//   CHROME=… node test/capsule-art-small.mjs <review build's dist> <out folder> [folder of the files as they were]
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
const [dist, out, was] = process.argv.slice(2).map((p) => resolve(p));
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "capsules" });
mkdirSync(out, { recursive: true });
const stop = new AbortController();
const app = await openApp({ dist, webgl: true, signal: stop.signal });
const J = JSON.stringify;
const FAR = `(async (a, b) => { const px = async (u) => { const i = new Image(); i.src = u; await i.decode(); const c = document.createElement('canvas'); c.width = i.width; c.height = i.height; const x = c.getContext('2d'); x.drawImage(i, 0, 0); return x.getImageData(0, 0, i.width, i.height).data; }; const [p, q] = [await px(a), await px(b)]; if (p.length !== q.length) return 'another size'; let sum = 0, most = 0; for (let k = 0; k < p.length; k++) { const d = Math.abs(p[k] - q[k]); sum += d; most = Math.max(most, d); } return 'mean ' + (sum / p.length).toFixed(3) + ', most ' + most; })`;
try {
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: `for (const C of [HTMLCanvasElement, OffscreenCanvas]) { const own = C.prototype.getContext; C.prototype.getContext = function (kind, asked) { return own.call(this, kind, kind === "webgl2" ? { ...asked, failIfMajorPerformanceCaveat: false } : asked); }; }` });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?film=1&capsule=on#/` });
  await app.until("typeof __film !== 'undefined' && !!__film.art", 60_000);
  const art = async (id, dark, lit) => {
    let url = "";
    for (let i = 0; i < 60 && url.length < 2000; i++) (url = await app.run(`__film.art(${J(id)}, ${dark}, 120, ${lit})`)), await new Promise((r) => setTimeout(r, 300));
    if (!url.startsWith("data:image/webp") || url.length < 2000) throw new Error(`${id}: ${url.slice(0, 80)} (${url.length})`);
    return url;
  };
  for (const id of ["moss", "porcelain", "cobalt", "butter", "ink", "lilac", "plum", "celadon"]) {
    const url = await art(id, true, true);
    const file = Buffer.from(url.split(",")[1], "base64");
    writeFileSync(join(out, `${id}-dark.webp`), file);
    const old = [];
    for (const dark of was && existsSync(was) ? [true, false] : []) old.push(`as it was ${dark ? "dark" : "light"}: ${await app.run(`${FAR}(${J(await art(id, dark, false))}, ${J(`data:image/webp;base64,${readFileSync(join(was, `${id}-${dark ? "dark" : "light"}.webp`)).toString("base64")}`)})`)}`);
    console.log(id, file.length, "bytes;", old.join("; "));
  }
} finally {
  await app.close();
  stop.abort();
}
