// Pictures of a View's bar and the way to another View beside its name, on the running app and a real hub, for looking
// at by eye: a short name, one too long for the bar (and as it syncs), the menu open, and the short one right to left.
// Desktop 1440x900 (a mouse), Tablet 834x1194 and Phone 390x844 (a finger), Dark and Light. Not a test
// (`views-ux-v2-browser.test.mjs` measures it): a state that does not open is still shot and named.
//
//   CHROME=… node test/views-switch-bar-shots.mjs --out <folder> [--dist <built app>] [--devices phone] [--modes dark]
//     [--surfaces short,long]

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { seedAboutViews, viewHtml } from "./views-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const arg = (name, fallback = "") => {
  const i = process.argv.indexOf(`--${name}`);
  return i > 0 ? process.argv[i + 1] : fallback;
};
const list = (name) => arg(name).split(",").map((x) => x.trim()).filter(Boolean);
const pick = (all, names) => (names.length ? all.filter((x) => names.includes(x.name)) : all);
const out = resolve(arg("out", "views-switch-bar-shots"));
mkdirSync(out, { recursive: true });
const DEVICES = pick(
  [
    { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
    { name: "tablet", width: 834, height: 1194, touch: true, mobile: false },
    { name: "phone", width: 390, height: 844, touch: true, mobile: true },
  ],
  list("devices"),
);
const MODES = pick([{ name: "dark" }, { name: "light" }], list("modes"));

process.env.PILL_DEMO_HUB_ENV ??= J({ PILL_HUB_REDPILL: "1" });
const app = await openApp({ width: 1440, height: 900, realistic: true, room: 40, dist: arg("dist") });
const manifest = [];
try {
  const project = rows(app.hub, "project").find((p) => p.name === "Cobalt")?.id ?? rows(app.hub, "project")[0].id;
  // Growth has datasets to fill, so its bar has Refresh.
  const seeded = seedAboutViews(app.hub, project);
  // A machine that never connects: the hub asks it nothing as the View is published, and nothing runs.
  cmd(app.hub, "node.pair", { name: "Away for the bar", public_key: `sha256:${"7c".repeat(32)}` });
  const node = rows(app.hub, "node").find((n) => n.name === "Away for the bar").id;
  cmd(app.hub, "sidebar_page.upsert", {
    project,
    slug: "signups-by-channel",
    title: "Weekly signups",
    icon: "activity",
    html: viewHtml("Signups", [["Search", "918"], ["Newsletter", "233"], ["Podcast", "142"]]),
    actions: [{ name: "refresh-signups", interpreter: "sh", script: "echo '{}'\n", target_node: node, dataset: "signups" }],
  });
  // Longer than an agent may publish it: a person renamed it.
  const long = rows(app.hub, "sidebar_page").find((r) => r.slug === "signups-by-channel" && r.project === project).id;
  cmd(app.hub, "sidebar_page.update_meta", { page: long, title: "Weekly signups by channel, region and plan" });
  console.log(`seeded ${J({ project, said: seeded.said })}`);
  await sleep(1500);
  const shown = (sel, ms = 15_000) => app.until(`(() => { const e = document.querySelector(${J(sel)}); return !!e && e.getBoundingClientRect().height > 0; })()`, ms).then(() => true, () => false);
  const view = async (slug) => {
    for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
    await sleep(350);
    await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "view", slug: ${J(slug)} } }), true)`);
    const ok = await shown('.vw-stage[data-state="ready"]', 20_000);
    await sleep(1200);
    return ok ? null : `${slug} was not ready`;
  };
  let touch = false;
  const SURFACES = pick(
    [
      { name: "short", open: () => view("growth") },
      { name: "long", open: () => view("signups-by-channel") },
      {
        name: "long-syncing",
        open: async () => {
          const miss = await view("signups-by-channel");
          if (miss) return miss;
          await app.run(`__pill.showSync({ phase: "history", initial: false, rows: 3460, totalRows: 10175 }).then(() => true)`);
          return (await shown(".vw-screen .u-bar-tools > .sy-st", 5000)) ? null : "no sync words";
        },
        after: () => app.run("__pill.showSync(null).then(() => true)"),
      },
      {
        name: "switch",
        open: async () => {
          const miss = await view("growth");
          if (miss) return miss;
          const at = await app.run("(() => { const b = document.querySelector('.vw-screen .vw-switch')?.getBoundingClientRect(); return b ? { x: b.left + b.width / 2, y: b.top + b.height / 2 } : null; })()");
          if (!at) return "no way to another view";
          // Pressed as the device is: a script's click reads as the keyboard's, and lights the menu's first line.
          if (touch) {
            await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at] });
            await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
          } else for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at, button: "left", clickCount: type === "mouseMoved" ? 0 : 1 });
          return (await shown("[role=menuitem]", 5000)) ? null : "no menu";
        },
      },
      { name: "short-rtl", rtl: true, open: () => view("growth") },
    ],
    list("surfaces"),
  );
  for (const device of DEVICES) {
    await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 0, mobile: device.mobile });
    await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    // A finger alone, with no mouse or trackpad beside it.
    await app.send("Emulation.setEmulatedMedia", { features: device.touch ? [["hover", "none"], ["pointer", "coarse"], ["any-hover", "none"], ["any-pointer", "coarse"]].map(([name, value]) => ({ name, value })) : [] });
    touch = device.touch;
    for (const mode of MODES) {
      await app.run(`(localStorage.setItem("pill.theme", ${J(mode.name)}), true)`);
      await app.send("Page.reload", { ignoreCache: false });
      await sleep(600);
      await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col, .vw-host, .main')", 30_000);
      await sleep(600);
      for (const s of SURFACES) {
        if (s.rtl) await app.run(`(document.documentElement.dir = "rtl", true)`);
        const missing = (await s.open().catch((e) => `failed: ${String(e?.message ?? e).slice(0, 300)}`)) ?? null;
        await sleep(450);
        const file = `${s.name}-${device.name}-${mode.name}.png`;
        const gap = await app
          .run(`(() => {
            const name = document.querySelector(".vw-screen .u-bar-t"), glyph = document.querySelector(".vw-screen .vw-switch svg");
            if (!name || !glyph) return null;
            const words = document.createRange();
            words.selectNodeContents(name);
            const [w, n, g] = [words, name, glyph].map((e) => e.getBoundingClientRect());
            const px = getComputedStyle(name).direction === "rtl" ? Math.max(w.left, n.left) - g.right : g.left - Math.min(w.right, n.right);
            return Math.round(px * 10) / 10;
          })()`)
          .catch(() => null);
        await app.shot(join(out, file));
        manifest.push({ file, missing, gap });
        console.log(`${missing ? "MISSING" : "SHOT"} ${file}${missing ? `: ${missing}` : ""} gap ${gap}`);
        if (s.after) await s.after().catch(() => {});
        if (s.rtl) await app.run(`(document.documentElement.removeAttribute("dir"), true)`);
      }
    }
  }
} finally {
  writeFileSync(join(out, "manifest.json"), J(manifest, null, 1));
  await app.close();
}
const missed = manifest.filter((m) => m.missing).length;
console.log(`${manifest.length} pictures in ${out}; ${missed} with something missing`);
process.exit(missed ? 1 : 0);
