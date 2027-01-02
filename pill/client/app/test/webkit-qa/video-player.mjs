// The video deliverable's player in Safari's engine (Playwright WebKit), for #19703: the stage a WebKit host once
// collapsed to 0px while the sound played. No hub: the video adapter alone is built (Vite, as the app builds it) and
// served here with a real film (ffmpeg's, by Range, as the hub's stream answers), then WebKit opens it and checks:
//   - the Side Panel (`panel`, 900x420): the stage at its 200px floor or more, a frame really decoded and drawn
//     (`videoWidth` > 0, a canvas read of it brighter than black), Video.js's skin drawn with its controls;
//   - a canvas whose height is auto (WebKit's stretch of a grid area leaves one): the stage still 200px or more;
//   - a phone's Full screen (`mobile`, 390 wide, a finger): every button of the skin's bar 44px or more, inside the stage.
// Each is shot (`<name>.png`) and every check written to report.json. Exit 0: every check passed; 1: one failed;
// 2: it could not start (no ffmpeg, no Playwright, no WebKit).
//
//   PLAYWRIGHT_DIR=<folder with node_modules/playwright> node test/webkit-qa/video-player.mjs --out <dir>
//
// Needs the app's node_modules (`npm ci`). Playwright's WebKit as test/webkit-qa/boat.sh installs it.

import { spawnSync } from "node:child_process";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { SYNC_ALIAS } from "../sync-alias.mjs";
import { requestPath, sendFile } from "../static-files-lib.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const APP = resolve(HERE, "../..");
const SRC = resolve(APP, "src");
const J = JSON.stringify;
const arg = (name, fallback) => {
  const i = process.argv.indexOf(`--${name}`);
  return i > 0 ? process.argv[i + 1] : fallback;
};
const OUT = resolve(arg("out", join(tmpdir(), "pill-webkit-video")));
mkdirSync(OUT, { recursive: true });

const report = { browser: null, film: null, checks: [], errors: [] };
const check = (name, ok, detail) => {
  report.checks.push({ name, ok: !!ok, detail: detail === undefined ? undefined : typeof detail === "string" ? detail : J(detail) });
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${detail === undefined ? "" : ` ${typeof detail === "string" ? detail : J(detail)}`}`);
  return !!ok;
};
const done = (code) => {
  writeFileSync(join(OUT, "report.json"), J(report, null, 1));
  const failed = report.checks.filter((c) => !c.ok).length;
  console.log(`WEBKIT_VIDEO ${failed ? "FAIL" : code === 0 ? "PASS" : "ERROR"} checks=${report.checks.length} failed=${failed} out=${OUT}`);
  process.exit(code);
};

/** A 4s film, bright from its first frame, with a white bar (so a decoded frame is plainly not black). WebM (VP8). */
function film() {
  const dir = mkdtempSync(join(tmpdir(), "pill-wk-film-"));
  try {
    const file = join(dir, "film.webm");
    const r = spawnSync("ffmpeg", ["-y", "-loglevel", "error", "-f", "lavfi", "-i", "color=c=0x285aa0:s=1280x720:r=30:d=4", "-vf", "drawbox=x=iw/10:y=ih*0.45:w=iw/3:h=ih/8:color=white:t=fill,format=yuv420p", "-c:v", "libvpx", "-b:v", "500k", "-deadline", "realtime", "-cpu-used", "8", file], { timeout: 60_000 });
    return r.status === 0 ? readFileSync(file) : null;
  } catch {
    return null;
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

const ENTRY = `import { render } from "@solidjs/web";
import ${J(resolve(SRC, "design/unified.css"))};
import ${J(resolve(SRC, "deliverables/deliverables.css"))};
import ${J(resolve(SRC, "deliverables/adapters/adapters.css"))};
import { videoAdapter } from ${J(resolve(SRC, "deliverables/adapters/MediaAdapter.tsx"))};
import { DeliverableHostContext } from ${J(resolve(SRC, "deliverables/hostContext.ts"))};

const deliverable = { id: "del_v", name: "film.webm", media_type: "video/webm", source: { kind: "artifact", attachment: "att_v" }, scope: "owner", revision_count: 1, archived: false, created_at: 0, updated_at: 0, created_by: { kind: "hub" }, rev: 0, created_rev: 0 };
const revision = { id: "rev_v", deliverable: "del_v", seq: 1, state: "committed", parents: [], actor: { kind: "hub" }, created_at: 0, byte_size: 1000 };
const host: any = { toolsMount: () => null, saveSink: null };

/** The player in a frame: a fixed box (a panel's, a phone's), or a canvas whose height is auto. */
function mount(placement: "panel" | "mobile", width: number, height: number, auto = false) {
  const el = document.createElement("div");
  el.style.cssText = "position:relative;margin:0";
  el.innerHTML = auto
    ? '<div class="dlv-canvas" style="width:' + width + 'px;height:auto;min-height:0;overflow:visible"><div class="t-host"></div></div>'
    : '<div style="width:' + width + 'px;height:' + height + 'px;display:flex;flex-direction:column"><div class="t-host" style="flex:1 1 0;min-height:0"></div></div>';
  document.body.append(el);
  const A: any = videoAdapter.Component;
  const dispose = render(
    () => (
      <DeliverableHostContext value={host}>
        <A deliverable={deliverable} revision={revision} fileUrl="/film.webm" placement={placement} theme="dark" dimPaper={false} readOnly={false} notes={[]} selectedNoteId={null} activeSelection={null} onSelectAnchor={() => {}} onNoteSelect={() => {}} onSaveStateChange={() => {}} />
      </DeliverableHostContext>
    ),
    el.querySelector(".t-host") as HTMLElement,
  );
  return { el, dispose: () => (dispose(), el.remove()) };
}
(window as any).__t = { mount };
(window as any).__ready = true;
`;

/** What the page says of the player mounted as \`__m\`. */
const FACTS = `(() => {
  const box = (e) => e ? (({ top, bottom, left, right, width, height }) => ({ top, bottom, left, right, width, height }))(e.getBoundingClientRect()) : null;
  const v = __m.el.querySelector("video");
  const root = __m.el.querySelector("video-skin")?.shadowRoot ?? null;
  let maxRgb = 0;
  try {
    if (v && v.videoWidth) {
      const c = document.createElement("canvas");
      c.width = 64;
      c.height = 36;
      const g = c.getContext("2d");
      g.drawImage(v, 0, 0, 64, 36);
      maxRgb = Math.max(...g.getImageData(0, 0, 64, 36).data.filter((_, i) => i % 4 !== 3));
    }
  } catch (e) {
    maxRgb = "unreadable: " + e.message;
  }
  const buttons = root ? [...root.querySelectorAll(".media-button")].filter((b) => { const r = b.getBoundingClientRect(); return r.width > 0 && r.height > 0 && getComputedStyle(b).visibility !== "hidden"; }).map((b) => { const r = b.getBoundingClientRect(); return { cls: b.className.split(" ").find((c) => /^media-.*-button$/.test(c)), w: Math.round(r.width), h: Math.round(r.height), left: Math.round(r.left), right: Math.round(r.right) }; }) : [];
  return {
    readyState: v?.readyState ?? -1,
    size: v ? [v.videoWidth, v.videoHeight] : null,
    stage: box(__m.el.querySelector(".dla-video-stage")),
    video: box(v),
    canvas: box(__m.el.querySelector(".dlv-canvas")),
    skin: __m.el.querySelector(".dla-media")?.dataset.skin ?? null,
    controls: root ? ["media-play-button", "media-time-slider", "media-mute-button", "media-fullscreen-button"].filter((t) => root.querySelector(t)) : [],
    barUp: !!root?.querySelector(".video-controls-content[data-started][data-visible]"),
    buttons,
    maxRgb,
  };
})()`;

async function main() {
  const bytes = film();
  if (!bytes) {
    report.errors.push("no ffmpeg: no film to play");
    return done(2);
  }
  report.film = { bytes: bytes.length, codec: "vp8", size: "1280x720", seconds: 4 };

  let pw;
  try {
    const dir = process.env.PLAYWRIGHT_DIR;
    pw = dir ? createRequire(join(resolve(dir), "package.json"))("playwright") : await import("playwright");
  } catch (e) {
    report.errors.push(`no Playwright: ${String(e?.message ?? e).slice(0, 300)}`);
    return done(2);
  }

  // The adapter, built as the app builds it.
  const srcDir = mkdtempSync(join(HERE, ".wk-video-src-"));
  const outDir = mkdtempSync(join(tmpdir(), "pill-wk-video-out-"));
  let server;
  let browser;
  try {
    writeFileSync(join(srcDir, "entry.tsx"), ENTRY);
    writeFileSync(join(srcDir, "index.html"), '<!doctype html><html><head><meta charset="utf-8"></head><body style="margin:0;background:#111"><script type="module" src="./entry.tsx"></script></body></html>\n');
    const { build } = await import("vite");
    const solid = (await import("@solidjs/vite-plugin")).default;
    await build({ configFile: false, root: srcDir, logLevel: "warn", plugins: [solid()], define: { __PILL_APP_VERSION__: J("") }, resolve: { alias: SYNC_ALIAS }, build: { outDir, emptyOutDir: true, target: "es2022", sourcemap: false, minify: false } });

    server = createServer((req, res) => {
      const path = requestPath(req, res);
      if (path === null) return;
      if (path === "/film.webm") {
        const m = /^bytes=(\d+)-(\d*)$/.exec(req.headers.range ?? "");
        if (!m) return void res.writeHead(200, { "content-type": "video/webm", "accept-ranges": "bytes", "content-length": String(bytes.length) }).end(bytes);
        const from = Number(m[1]);
        if (from >= bytes.length) return void res.writeHead(416, { "content-range": `bytes */${bytes.length}` }).end();
        const to = m[2] ? Math.min(Number(m[2]), bytes.length - 1) : bytes.length - 1;
        return void res.writeHead(206, { "content-type": "video/webm", "accept-ranges": "bytes", "content-range": `bytes ${from}-${to}/${bytes.length}`, "content-length": String(to - from + 1) }).end(bytes.subarray(from, to + 1));
      }
      sendFile(res, outDir, path);
    });
    await new Promise((r) => server.listen(0, "127.0.0.1", r));
    const url = `http://127.0.0.1:${server.address().port}/`;

    try {
      browser = await pw.webkit.launch();
    } catch (e) {
      report.errors.push(`WebKit did not start: ${String(e?.message ?? e).slice(0, 600)}`);
      return done(2);
    }
    report.browser = `WebKit ${browser.version()} (Playwright)`;

    const open = async (viewport, touch) => {
      const ctx = await browser.newContext({ viewport, deviceScaleFactor: 2, hasTouch: touch, isMobile: touch });
      const page = await ctx.newPage();
      page.on("pageerror", (e) => report.errors.push(`page error: ${String(e?.message ?? e).slice(0, 400)}`));
      await page.goto(url);
      await page.waitForFunction("window.__ready === true", null, { timeout: 30_000 });
      return { ctx, page };
    };
    const until = (page, expr, ms = 20_000) => page.waitForFunction(expr, null, { timeout: ms }).then(() => true, () => false);
    /** Played a moment (muted) and paused, into its second second: the bar up, a frame well into the film. */
    const showFrame = (page) =>
      page.evaluate(`(async () => { const v = __m.el.querySelector("video"); v.muted = true; await v.play().catch(() => {}); await new Promise((r) => setTimeout(r, 400)); v.pause(); v.currentTime = 1.5; await new Promise((r) => { const t = setTimeout(r, 3000); v.addEventListener("seeked", () => (clearTimeout(t), r()), { once: true }); }); return true; })()`);

    // ---------------------------------------------------------------- the Side Panel
    {
      const { ctx, page } = await open({ width: 1000, height: 600 }, false);
      await page.evaluate(`(window.__m = __t.mount("panel", 900, 420), true)`);
      const loaded = await until(page, `(() => { const v = __m.el.querySelector("video"); return !!v && v.readyState >= 2 && !!__m.el.querySelector("video-skin")?.shadowRoot; })()`);
      check("panel: the film loads and Video.js's skin is drawn", loaded, await page.evaluate(FACTS));
      await showFrame(page);
      const f = await page.evaluate(FACTS);
      check("panel: the stage is at its 200px floor or more (never collapsed)", f.stage && f.stage.height >= 200, f.stage);
      check("panel: the <video> fills the stage", f.video && f.stage && f.video.height >= 200 && Math.abs(f.video.height - f.stage.height) < 1.5, { video: f.video, stage: f.stage });
      check("panel: a frame is decoded (videoWidth > 0)", f.size && f.size[0] > 0 && f.size[1] > 0, f.size);
      check("panel: the frame is drawn, not black (maxRgb > 0)", typeof f.maxRgb === "number" && f.maxRgb > 0, f.maxRgb);
      check("panel: the skin's controls are there", f.controls.length === 4, f.controls);
      check("panel: the skin's bar is up once played", f.barUp, f.barUp);
      await page.screenshot({ path: join(OUT, "panel.png") });
      await ctx.close();
    }

    // ---------------------------------------------------------------- a canvas whose height is auto
    {
      const { ctx, page } = await open({ width: 1000, height: 600 }, false);
      await page.evaluate(`(window.__m = __t.mount("panel", 640, 0, true), true)`);
      await until(page, `(__m.el.querySelector("video")?.readyState ?? 0) >= 1`);
      const f = await page.evaluate(FACTS);
      check("auto-height canvas: the stage keeps its 200px floor", f.stage && f.stage.height >= 200, { stage: f.stage, canvas: f.canvas });
      check("auto-height canvas: the <video> is never collapsed (>= 150px)", f.video && f.video.height >= 150, f.video);
      await page.screenshot({ path: join(OUT, "auto-height.png") });
      await ctx.close();
    }

    // ---------------------------------------------------------------- a phone's Full screen, a finger
    {
      const { ctx, page } = await open({ width: 390, height: 844 }, true);
      await page.evaluate(`(window.__m = __t.mount("mobile", 390, 640), true)`);
      await until(page, `(() => { const v = __m.el.querySelector("video"); return !!v && v.readyState >= 2 && !!__m.el.querySelector("video-skin")?.shadowRoot; })()`);
      await showFrame(page);
      await until(page, `!!__m.el.querySelector("video-skin").shadowRoot.querySelector(".video-controls-content[data-started][data-visible]")`, 5000);
      const f = await page.evaluate(FACTS);
      check("phone: the frame is drawn (maxRgb > 0)", typeof f.maxRgb === "number" && f.maxRgb > 0, f.maxRgb);
      check("phone: the skin's bar has its buttons", f.buttons.length >= 3, f.buttons);
      const small = f.buttons.filter((b) => b.w < 44 || b.h < 44);
      check("phone: every button of the skin is 44px or more", f.buttons.length > 0 && small.length === 0, small.length ? small : f.buttons);
      const out = f.buttons.filter((b) => b.left < f.stage.left - 0.5 || b.right > f.stage.right + 0.5);
      check("phone: every button sits inside the stage", out.length === 0, out.length ? { out, stage: f.stage } : f.stage);
      await page.screenshot({ path: join(OUT, "phone.png") });
      await ctx.close();
    }
  } catch (e) {
    report.errors.push(`the run threw: ${String(e?.stack ?? e).slice(0, 1500)}`);
    check("the run completes", false, String(e?.message ?? e));
  } finally {
    await browser?.close().catch(() => {});
    await new Promise((r) => (server ? server.close(() => r()) : r()));
    rmSync(srcDir, { recursive: true, force: true });
    rmSync(outDir, { recursive: true, force: true });
  }
  for (const e of report.errors) if (e.startsWith("page error")) check("no uncaught error in the page", false, e);
  return done(report.checks.some((c) => !c.ok) ? 1 : 0);
}

await main();
