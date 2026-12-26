// CAD files in the running app (demo/run.mjs: a real hub, a stand-in node, the built app), and pictures of them for
// looking at by eye (the 4-layer UI gate's layer 3). Nothing converts STEP, IGES or DXF, so each opens on the card for a
// file with no preview: its kind, its size and Download, under the bar that names it. Held here, on a desktop (1440 by
// 900), a tablet (834 by 1194, a finger) and a phone (390 by 844, a finger), in Dark and Light:
//
//   - each kind on its own screen: named, sized, nothing said to be on its way, and a Download that saves its very bytes;
//   - a STEP file sent as plain text, which is no code file;
//   - a STEP file whose title has no extension (`title`), which still says STEP and is saved as one;
//   - the card in the middle of the file's page;
//   - its card in the thread (`thread`), a strip 72px tall while it opens and after, the name whole on a phone; and
//     beside the thread on a desktop (`panel`);
//   - a GLB, which the 3D view still draws, its card in the thread as tall as ever.
//
//   CHROME=… node test/deliverables-cad-shots.mjs <folder>
//
// Writes <state>-<device>-<mode>.png and manifest.json (with `checks`). Exits 1 when a check failed.

import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, registerKept, rows } from "./deliverables-seed.mjs";
import { showcaseFiles } from "../demo/deliverables-showcase.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const out = resolve(process.argv[2] ?? "deliverables-cad-shots");
mkdirSync(out, { recursive: true });

const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
  { name: "tablet", width: 834, height: 1194, touch: true, mobile: false },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true },
];
const manifest = [];
const checks = [];
const check = (name, ok, detail = "") => {
  checks.push({ name, ok: !!ok, detail: String(detail).slice(0, 600) });
  console.log(`${ok ? "CHECK ok" : "CHECK FAIL"} ${name}${detail && !ok ? `: ${String(detail).slice(0, 600)}` : ""}`);
};

// Made up, and only their frames: nothing here reads past the first lines of one.
const lines = (n, line) => Array.from({ length: n }, (_, i) => line(i + 1)).join("\n");
const STEP = Buffer.from(`ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('Bracket'),'2;1');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n${lines(46_000, (i) => `#${i}=CARTESIAN_POINT('',(${i % 97}.5,${i % 53}.25,${i % 31}.));`)}\nENDSEC;\nEND-ISO-10303-21;\n`);
const FILES = {
  step: { name: "Mounting bracket.step", mime: "model/step", bytes: STEP, kind: "STEP", size: "1.9 MB" },
  text: { name: "Hinge pin.stp", mime: "text/plain", bytes: STEP.subarray(0, 48_000), kind: "STP", size: "47 KB" },
  iges: { name: "Housing.iges", mime: "model/iges", bytes: Buffer.from(`${lines(3_000, (i) => `${`110,${i % 89}.0,0.0,0.0,${i % 71}.0,10.0,0.0;`.padEnd(72)}P${String(i).padStart(7)}`)}\n`), kind: "IGES", size: "237 KB" },
  dxf: { name: "Floor plan.dxf", mime: "image/vnd.dxf", bytes: Buffer.from(`0\nSECTION\n2\nENTITIES\n${lines(1_500, (i) => `0\nLINE\n8\nWalls\n10\n${i % 83}.0\n20\n0.0\n11\n${i % 61}.0\n21\n40.0`)}\n0\nENDSEC\n0\nEOF\n`), kind: "DXF", size: "67 KB" },
};
FILES.title = { name: "Mounting bracket", mime: "model/step", bytes: STEP, kind: "STEP", size: "1.9 MB" };
const WAITS = /being prepared|converted|once it.s ready|check again|can.t be shown/i;

const app = await openApp({ width: 1440, height: 900, quiet: true, webgl: true });
await app.listen();
const saved = mkdtempSync(join(tmpdir(), "pill-cad-"));
try {
  await app.cdp("Browser.setDownloadBehavior", { behavior: "allowAndName", downloadPath: saved, eventsEnabled: true });
  const project = rows(app.hub, "project")[0]?.id ?? null;
  const title = "Bracket and housing, first drawings";
  cmd(app.hub, "thread.create", { ...(project ? { project } : { project: null }), title, harness: "claude-code" });
  const thread = rows(app.hub, "thread").find((t) => t.title === title).id;
  const glb = (await showcaseFiles()).find((f) => f.key === "glb");
  const GLB = { name: glb.name, mime: glb.mime, bytes: glb.revisions[0].bytes };
  for (const f of [...Object.values(FILES), GLB]) {
    f.id = registerKept(app.hub, { project, thread, name: f.name, mime: f.mime, bytes: f.bytes });
    console.log(`seeded ${f.name} ${f.bytes.length} bytes ${f.id}`);
  }

  const DLV = "section.dlv:not([data-placement=inline])";
  const CARD = `${DLV} .dlv-fallback`;
  const go = (screen) => app.run(`__pill.go({ project: ${J(project)}, screen: ${J(screen)} })`);
  const wait = (expr, ms = 30_000) => app.until(expr, ms).then(() => true, () => false);
  const there = (sel) => `!!document.querySelector(${J(sel)})`;
  /** What the surface says of the file: its bar's name, its card's words and tokens, Download's shape, anything sideways. */
  const measure = () =>
    app.run(`(() => {
      const s = document.querySelector(${J(DLV)}), c = document.querySelector(${J(CARD)});
      if (!s) return null;
      const b = c && [...c.querySelectorAll("button")].find((x) => x.getClientRects().length), r = b?.getBoundingClientRect(), st = b && getComputedStyle(b), cr = c?.getBoundingClientRect();
      return {
        title: s.querySelector(".dlv-title")?.textContent.replace(/\\s+/g, " ").trim() ?? "", words: s.innerText.replace(/\\s+/g, " ").trim().slice(0, 400), adapter: s.dataset.adapter ?? "",
        why: c?.querySelector(".dlv-fallback-why")?.textContent ?? "", meta: [...(c?.querySelectorAll(".dlv-fallback-meta span") ?? [])].map((x) => x.textContent),
        button: b && { label: b.textContent.trim(), h: Math.round(r.height), pill: parseFloat(st.borderTopLeftRadius) >= Math.floor(r.height / 2), border: st.borderTopStyle === "none" ? 0 : parseFloat(st.borderTopWidth), shadow: st.boxShadow },
        icon: c?.querySelector(".dlv-fallback-i use")?.getAttribute("href") ?? "", dot: c?.querySelector(".dlv-fallback-meta span + span") ? getComputedStyle(c.querySelector(".dlv-fallback-meta span + span"), "::before").content : "",
        gaps: cr && (() => { const p = c.parentElement.getBoundingClientRect(); return [cr.left - p.left, p.left + c.parentElement.clientWidth - cr.right]; })(),
        l: cr && Math.round(cr.left), r: cr && Math.round(cr.right), vw: innerWidth, sideways: document.documentElement.scrollWidth > innerWidth,
      };
    })()`);
  const shoot = async (state, device, mode, facts) => {
    if (!device.touch) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: device.width - 4, y: device.height - 4 });
    await app.run("document.fonts.ready.then(() => true)");
    await sleep(500);
    const f = `${state}-${device.name}-${mode}.png`;
    await app.shot(join(out, f));
    manifest.push({ file: f, state, device: device.name, mode, facts });
    console.log(`SHOT ${f}`);
  };

  for (const device of DEVICES) {
    await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 0, mobile: device.mobile });
    await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    for (const mode of ["dark", "light"]) {
      const at = `${device.name}/${mode}`;
      try {
        await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), true)`);
        await go({ kind: "none" });
        await app.send("Page.reload", { ignoreCache: false });
        await sleep(500);
        await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);

        for (const [key, f] of Object.entries(FILES)) {
          await go({ kind: "none" });
          await sleep(500);
          await go({ kind: "deliverable", id: f.id });
          check(`${key}/${at}: opens on the card`, await wait(there(CARD)), J(await measure()));
          const m = await measure();
          check(`${key}/${at}: the bar names it`, m?.title.replace(/\s/g, "") === f.name.replace(/\s/g, ""), J(m));
          check(`${key}/${at}: no preview, its kind and size`, m?.why === "No preview for this kind of file" && m.meta[0] === f.kind && m.meta.length === 2 && m.meta[1] === f.size, J(m));
          check(`${key}/${at}: nothing is said to be on its way`, m && !WAITS.test(m.words), J(m));
          check(`${key}/${at}: Download, a pill with no outline or shadow`, m?.button?.label === "Download" && m.button.pill && m.button.border === 0 && m.button.shadow === "none" && (!device.touch || m.button.h >= 44), J(m));
          check(`${key}/${at}: the card is in the middle of the page`, m?.gaps && Math.abs(m.gaps[0] - m.gaps[1]) <= 1, J(m));
          check(`${key}/${at}: the list's file icon, a dot between kind and size`, m?.icon === "#i-box" && m.dot === '"·"', J(m));
          check(`${key}/${at}: 8px or more off each edge, nothing sideways`, m && !m.sideways && m.l >= 8 && m.r <= m.vw - 8, J(m));
          if (key !== "text") await shoot(key, device, mode, m);
        }

        // The file saved is the file sent (once a device: a finger's page saves the same way in either mode).
        if (mode === "dark") for (const [key, f, as] of [["title", FILES.title, "Mounting bracket.step"], ["dxf", FILES.dxf, FILES.dxf.name]]) {
          await go({ kind: "none" });
          await sleep(500);
          await go({ kind: "deliverable", id: f.id });
          await wait(there(CARD));
          const had = app.downloads.length;
          await app.run(`([...document.querySelectorAll(${J(`${CARD} button`)})].find((b) => b.textContent.trim() === "Download").click(), true)`);
          for (let i = 0; i < 100 && app.downloads[had]?.state !== "completed"; i++) await sleep(100);
          const d = app.downloads[had];
          const file = d && join(saved, d.guid);
          check(`${key}/${at}: Download saves the file, by its name`, d?.state === "completed" && d.name === as && existsSync(file) && readFileSync(file).equals(f.bytes), J({ d, seen: app.downloads.length }));
        }

        // A model the 3D view draws is still drawn.
        await go({ kind: "none" });
        await sleep(500);
        await go({ kind: "deliverable", id: GLB.id });
        check(`glb/${at}: the 3D view draws it`, (await wait(there(`${DLV} canvas.dla-3d-canvas`))) && (await wait(there(`${DLV} .dla-readout`))) && !(await app.run(there(CARD))), J(await measure()));

        // Its card in the thread, then beside it.
        await go({ kind: "none" });
        await sleep(500);
        await go({ kind: "thread", id: thread });
        const card = `.dlc[data-deliverable="${FILES.step.id}"]`;
        check(`thread/${at}: the thread's card is there`, await wait(there(card)));
        // A thread opens at its newest words, and a card draws its file only near the screen: once it has come to rest, then.
        await sleep(1500);
        await app.run(`(document.querySelector(${J(card)})?.scrollIntoView({ block: "center" }), true)`);
        const row = await app.run(`(() => { const c = document.querySelector(${J(card)}); return { compact: c.hasAttribute("data-compact"), crop: !!c.querySelector(".dlc-crop"), icon: !!c.querySelector(".dlc-ic"), h: c.getBoundingClientRect().height, words: c.innerText.replace(/\\s+/g, " ").trim() }; })()`);
        check(`thread/${at}: one row, its icon, name and Open`, row.compact && !row.crop && row.icon && row.h <= (device.touch ? 56 : 44) && row.words.includes(FILES.step.name) && /Open$/.test(row.words) && !WAITS.test(row.words), J(row));
        const heads = await app.run(`[...document.querySelectorAll(".dlc .dlc-name")].map((n) => ({ name: n.textContent, compact: n.closest(".dlc").hasAttribute("data-compact"), crop: n.closest(".dlc").querySelector(".dlc-crop")?.getBoundingClientRect().height, wants: n.scrollWidth, has: n.clientWidth }))`);
        if (device.mobile) check(`thread/${at}: no file name is cut`, heads.length > 0 && heads.every((h) => h.wants <= h.has), J(heads));
        const model = heads.find((h) => h.name === GLB.name);
        check(`thread/${at}: a model's card keeps its picture's height`, model && !model.compact && model.crop === (device.mobile ? 132 : 152), J(heads));
        await shoot("thread", device, mode, row.words);
        if (!device.touch) {
          await app.run(`(document.querySelector(${J(card)})?.click(), true)`);
          check(`panel/${at}: beside the thread`, await wait(there(`section.dlv[data-placement=panel] .dlv-fallback`)), J(await measure()));
          const m = await measure();
          check(`panel/${at}: its kind, size and Download`, m?.meta[0] === FILES.step.kind && m.meta[1] === FILES.step.size && m.button?.label === "Download" && !WAITS.test(m.words), J(m));
          await shoot("panel", device, mode, m);
        }
      } catch (e) {
        check(`${at}: ran`, false, String(e?.stack ?? e));
      }
    }
  }
  const errors = app.said.filter((s) => s.level === "error" && !/Failed to load resource/.test(s.text));
  check("the page threw nothing", errors.length === 0, J(errors.slice(0, 4)));
} finally {
  writeFileSync(join(out, "manifest.json"), J({ manifest, checks }, null, 2));
  await app.close();
  rmSync(saved, { recursive: true, force: true });
}
const failed = checks.filter((c) => !c.ok);
console.log(`${manifest.length} pictures, ${checks.length - failed.length}/${checks.length} checks ok`);
process.exit(failed.length ? 1 : 0);
