// A paragraph's edit box in the paragraph's own font and size (itm_01MABTGFQNYQR5X5GNFK708RG9): pictures for the
// visual audit and the owner's sign-off, taken in the running app (its shell, its routes, a real hub), with what each
// box and the drawn words beside it computed (`facts.json`). One file (docs-edit-box-font-probe.mjs `fontDoc`): a
// Calibri 11pt paragraph and its identical twin under it, so the open box sits directly over the same words drawn.
// On a desktop (1440×900, a mouse), a tablet upright (834×1194) and a phone (390×844), under a finger on both, Dark
// and Light; and on the desktop in Light, the 20pt line's box open too (`…-desktop-light-heading`), as tall as drawn.
//
//   CHROME=… node test/docs-edit-box-font-shots.mjs <folder>
//   DOCS_EDIT_FONT_DIST=<a built app>       (another build's look: before and after; nothing is held against it)
//
// Exits 1 when a picture of this build shows the box in Georgia, at a size other than the drawn words' (on a desktop),
// at another size than its words, or cutting its words off.

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, registerKept, rows } from "./deliverables-seed.mjs";
import { B, DOCX, PAPER, blockHeight, boxLook, drawnLook, fontDoc, isGeorgia, pageDrawn, pressAt } from "./docs-edit-box-font-probe.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const out = resolve(process.argv[2] ?? "docs-edit-box-font-shots");
mkdirSync(out, { recursive: true });
const DIST = process.env.DOCS_EDIT_FONT_DIST ? resolve(process.env.DOCS_EDIT_FONT_DIST) : "";
const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
  { name: "tablet", width: 834, height: 1194, touch: true, mobile: false },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true },
];

const app = await openApp({ width: 1440, height: 900, hover: true, ...(DIST ? { dist: DIST } : {}) });
const facts = [];
const faults = [];
try {
  const bytes = await fontDoc();
  const project = rows(app.hub, "project")[0]?.id ?? null;
  const title = `Edit box font ${Date.now().toString(36)}`;
  cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
  const thread = rows(app.hub, "thread").find((t) => t.title === title)?.id;
  const settled = () => app.run(`document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`).catch(() => {});
  const held = (name, ok, said) => {
    if (ok || DIST) return;
    faults.push(`${name}: ${said}`);
    console.log(`FAULT ${name}: ${said}`);
  };

  for (const device of DEVICES) {
    await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 2, mobile: device.mobile });
    await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    for (const theme of ["dark", "light"]) {
      const name = `docs-edit-box-font-${device.name}-${theme}`;
      try {
        await app.run(`(localStorage.setItem("pill.theme", ${J(theme)}), window.__leaving = true, true)`);
        await app.send("Page.reload", { ignoreCache: false });
        await app.until("typeof __pill !== 'undefined' && !window.__leaving && !!document.querySelector('.col, .main')", 30_000);
        const id = registerKept(app.hub, { project, thread, name: `Edit box font (${device.name} ${theme}).docx`, mime: DOCX, bytes });
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(id)} } })`);
        await app.until(pageDrawn, 45_000);
        await settled();

        // The body paragraph's box opened by a press on its words; its twin stays drawn under it.
        const drawn = await app.run(drawnLook(B.twin));
        const at = await app.run(pressAt(B.body));
        if (!at || at.missing) throw new Error(`the body paragraph is not on screen (${J(at)})`);
        for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
        await app.until(`!!${boxLook(B.body)}`, 10_000);
        // The caret at the start, so the picture shows the box's words from their first letter.
        await app.run(`(() => { const t = document.querySelector(${J(`${PAPER} [data-block="${B.body}"] textarea`)}); t.focus({ preventScroll: true }); t.setSelectionRange(0, 0); t.closest("[data-block]").scrollIntoView({ block: "center" }); return true; })()`);
        await settled();
        await sleep(300);
        const box = await app.run(boxLook(B.body));
        const { data } = await app.send("Page.captureScreenshot", { format: "png" });
        writeFileSync(join(out, `${name}.png`), Buffer.from(data, "base64"));
        facts.push({ name, device: device.name, theme, drawn, box });
        console.log(`SHOT ${name} ${J({ drawn, box })}`);
        held(name, !isGeorgia(box.family), `the box is set in Georgia (${box.family})`);
        held(name, box.family === drawn?.family, `the box's font (${box.family}) is not the drawn words' (${drawn?.family})`);
        held(name, box.size === drawn?.size, `the box's size (${box.size}) is not the drawn words' (${drawn?.size})`);
        held(name, box.height >= box.scroll - 1, `the box cuts its words off (${box.height} for ${box.scroll})`);

        // On the desktop in Light, also the 20pt line's box open: the line stands as tall open as drawn (Review 1 P2-2).
        if (device.name === "desktop" && theme === "light") {
          const hname = `${name}-heading`;
          for (let i = 0; i < 3 && (await app.run(`!!document.querySelector(${J(`${PAPER} textarea.dlv-office-edit`)})`)); i++) {
            await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
            await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
            await sleep(150);
          }
          await app.until(pageDrawn, 20_000);
          await settled();
          const hdrawn = await app.run(drawnLook(B.head));
          const was = await app.run(blockHeight(B.head));
          const hat = await app.run(pressAt(B.head));
          if (!hat || hat.missing) throw new Error(`the 20pt line is not on screen (${J(hat)})`);
          for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: hat.x, y: hat.y, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
          await app.until(`!!${boxLook(B.head)}`, 10_000);
          await app.run(`(() => { const t = document.querySelector(${J(`${PAPER} [data-block="${B.head}"] textarea`)}); t.focus({ preventScroll: true }); t.setSelectionRange(t.value.length, t.value.length); return true; })()`);
          await settled();
          await sleep(300);
          const hbox = await app.run(boxLook(B.head));
          const now = await app.run(blockHeight(B.head));
          const { data: hdata } = await app.send("Page.captureScreenshot", { format: "png" });
          writeFileSync(join(out, `${hname}.png`), Buffer.from(hdata, "base64"));
          facts.push({ name: hname, device: device.name, theme, drawn: hdrawn, box: hbox, height: { drawn: was?.h, open: now?.h } });
          console.log(`SHOT ${hname} ${J({ drawn: hdrawn, box: hbox, height: { drawn: was?.h, open: now?.h } })}`);
          held(hname, hbox.family === hdrawn?.family && hbox.size === hdrawn?.size, `the 20pt line's box (${hbox.family} ${hbox.size}) is not its drawn words' (${hdrawn?.family} ${hdrawn?.size})`);
          held(hname, Math.abs((now?.h ?? 0) - (was?.h ?? 0)) <= 2, `the 20pt line jumps as its box opens (${was?.h} → ${now?.h})`);
        }
      } catch (e) {
        faults.push(`${name}: ${String(e?.message ?? e).slice(0, 300)}`);
        console.log(`FAULT ${name}: ${String(e?.message ?? e).slice(0, 300)}`);
      }
    }
  }
} catch (e) {
  faults.push(String(e?.stack ?? e));
} finally {
  await app.close();
}
writeFileSync(join(out, "facts.json"), J({ dist: DIST || "dist", facts, faults }, null, 2));
console.log(`docs-edit-box-font-shots: ${facts.length} pictures, ${faults.length} faults${DIST ? " (another build: nothing held against it)" : ""}`);
for (const f of faults) console.log(`FAULT ${f}`);
process.exit(faults.length ? 1 : 0);
