// The pinned Edit | Pages switch: the owner's sign-off pictures, taken in the running app (its shell, its routes, a
// real hub), never a mock-up, and measured as they are taken. `Board letter.docx` of the File Format Showcase (it has
// headings, so its strip holds Outline), Dark and Light:
//
//   - `rest`: as the file opens under a mouse at 1440×900, 1366×768 and 1280×800.
//   - `mid`, `end` (1280×800): the strip scrolled halfway (tools passing under the switch) and to its far end.
//   - `fits` (1920×1000): the whole strip fits; the switch rests where it is pinned at the other sizes.
//   - `rtl` (1440×900, 1366×768): the page written right to left; the switch pinned at the strip's end, its left.
//     `rtl-mid`, `rtl-end` (1366×768): that strip scrolled halfway and to its far end. `rtl-tablet`, `rtl-phone`: under
//     a finger, nothing pinned.
//   - `eye-…`: the same letter with a page-number field, whose strip carries the host's "Some parts view only" eye
//     (`seedLetterWithField`): `rest` at 1440×900 and 1366×768, `end` (1440×900, the strip at its far end), `fits`
//     (1920×1000), and `tablet` and `phone` under a finger. The eye stands before the switch, which ends the strip.
//   - `tablet` (834×1194) and `phone` (390×844) under a finger: nothing is pinned there.
//
// Measured beside each (`docs-view-switch-pin-facts.json`). `DOCS_PIN_DIST=<a build>` takes the same of another build
// (the one before); without it a switch that is not whole under a mouse is a fault, and the script exits 1.
//
//   CHROME=… node test/docs-view-switch-pin-shots.mjs <folder>

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";
import { awayFromFiles, still } from "./minimal-chrome-probe.mjs";
import { reloaded } from "./office-menu-bars-probe.mjs";
import { MAIN, ROOM, SIZES, STRIP, scrollStrip } from "./docs-view-switch-pin-probe.mjs";
import { seedLetterWithField, seedShowcase } from "../demo/deliverables-showcase.mjs";

const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "docs-view-switch-pin-shots");
mkdirSync(out, { recursive: true });
const dist = process.env.DOCS_PIN_DIST ? resolve(process.env.DOCS_PIN_DIST) : "";
const DESKTOPS = [...SIZES.map(([width, height]) => ({ name: String(width), width, height })), { name: "1920", width: 1920, height: 1000 }];
const FINGERS = [{ name: "tablet", width: 834, height: 1194, mobile: false }, { name: "phone", width: 390, height: 844, mobile: true }];

// The strip of a hub that does not offer the review of tracked changes: where it does, the eye is in the review's bar.
const app = await withHubEnv({ PILL_HUB_FEATURES: "-docx_track_changes_ui" }, () => openApp({ width: 1440, height: 900, hover: true, ...(dist ? { dist } : {}) }));
const facts = [];
const faults = [];
const fault = (s) => {
  faults.push(s);
  console.log(`FAULT ${s}`);
};
try {
  const w = await seedShowcase(app.hub, { log: () => {} });
  const field = await seedLetterWithField(app.hub, w);
  const open = async ({ width, height, mobile = false }, touch, rtl = false, file = w.files.docx.deliverable) => {
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile });
    await app.send("Emulation.setTouchEmulationEnabled", touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    await reloaded(app);
    await awayFromFiles(app);
    // Right to left for this page only: the next `open` draws the app again.
    if (rtl) await app.run(`(document.documentElement.dir = "rtl", true)`);
    await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(file)} } })`);
    await app.until(`!!document.querySelector(${J(`${MAIN} .dlv-office-viewswitch`)})`, 45_000);
    await app.run(`document.fonts.ready.then(() => true)`);
    if (!touch) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: Math.round(width / 2), y: height - 120, button: "none", buttons: 0 });
  };
  const strip = (what, ok = () => true) => still(app, STRIP, { ok: (v) => !!v && ok(v), scope: `${MAIN} .dlv-docs-head`, what, reads: 4 });
  const shot = async (name, said) => {
    const { data } = await app.send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(out, `${name}.png`), Buffer.from(data, "base64"));
    facts.push({ name, ...said });
    console.log(`SHOT ${name} ${J(said)}`);
  };

  for (const mode of ["dark", "light"]) {
    await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), true)`);
    for (const d of DESKTOPS) {
      await open(d, false);
      const rest = await strip(`${mode} ${d.name}: the strip as the file opens`, (v) => v.window === d.width);
      const { box, underOn, focused, coarse, ...said } = rest;
      await shot(`${mode}-${d.name}-${d.width === 1920 ? "fits" : "rest"}`, said);
      if (!dist && !(rest.whole && rest.pagesWhole && rest.pagesHit)) fault(`${mode} ${d.name}: the switch is not whole (${J(said)})`);
      if (d.width === 1440 || d.width === 1366) {
        // Right to left: pinned at the strip's end too, its left.
        await open(d, false, true);
        const mirrored = await strip(`${mode} ${d.name}, right to left: the strip as the file opens`, (v) => v.window === d.width && v.rtl);
        const placed = ({ rtl, scrollWidth, clientWidth, scrollLeft, more, fade, position, ground, fromEnd, whole, pagesHit, under }) => ({ rtl, scrollWidth, clientWidth, scrollLeft, more, fade, position, ground, fromEnd, whole, pagesHit, under });
        const held = (v, where) => dist || (v.position === "sticky" && v.whole && v.pagesHit && Math.abs(v.fromEnd - ROOM) < 0.5) || fault(`${mode} ${d.name}, right to left, ${where}: the switch is not whole at the strip's end (${J(placed(v))})`);
        await shot(`${mode}-${d.name}-rtl`, placed(mirrored));
        held(mirrored, "as the file opens");
        if (d.width === 1366) {
          for (const [where, x] of [["mid", Math.round((mirrored.scrollWidth - mirrored.clientWidth) / 2)], ["end", 99_999]]) {
            await app.run(scrollStrip(x));
            const v = await strip(`${mode} 1366, right to left, ${where}`, (s) => s.scrollLeft > 0 && s.more === (where === "mid"));
            await shot(`${mode}-1366-rtl-${where}`, placed(v));
            held(v, where);
          }
        }
      }
      if (d.width !== 1280) continue;
      // Halfway: tools pass under the switch. Then the far end: every tool out from under it.
      await app.run(scrollStrip(Math.round((rest.scrollWidth - rest.clientWidth) / 2)));
      const mid = await strip(`${mode} 1280: the strip halfway`, (v) => v.scrollLeft > 0);
      await shot(`${mode}-1280-mid`, { scrollLeft: mid.scrollLeft, more: mid.more, whole: mid.whole, pagesWhole: mid.pagesWhole, under: mid.under, ground: mid.ground });
      await app.run(scrollStrip(99_999));
      const end = await strip(`${mode} 1280: the strip at its far end`, (v) => !v.more && v.scrollLeft > 0);
      await shot(`${mode}-1280-end`, { scrollLeft: end.scrollLeft, more: end.more, whole: end.whole, pagesWhole: end.pagesWhole, under: end.under, ground: end.ground });
      if (!dist && (end.under.length || !end.whole)) fault(`${mode} 1280, the far end: a tool is still under the switch (${J(end.under)})`);
    }
    // The letter with a field: the host's eye is in its strip.
    const eyed = ({ scrollWidth, clientWidth, scrollLeft, more, fade, position, fromEnd, whole, pagesWhole, pagesHit, last, eye, under, ground }) => ({ scrollWidth, clientWidth, scrollLeft, more, fade, position, fromEnd, whole, pagesWhole, pagesHit, last, eye, under, ground });
    for (const d of DESKTOPS.filter((x) => x.width !== 1280)) {
      await open(d, false, false, field.deliverable);
      const rest = await strip(`${mode} ${d.name}, with the eye: the strip as the file opens`, (v) => v.window === d.width && !!v.eye);
      await shot(`${mode}-eye-${d.name}-${d.width === 1920 ? "fits" : "rest"}`, eyed(rest));
      if (!dist && !(rest.whole && rest.pagesWhole && rest.pagesHit && rest.last && rest.eye.before)) fault(`${mode} ${d.name}, with the eye: the switch is not whole at the strip's end, the eye before it (${J(eyed(rest))})`);
      if (d.width !== 1440) continue;
      await app.run(scrollStrip(99_999));
      const end = await strip(`${mode} 1440, with the eye: the strip at its far end`, (v) => !v.more && v.scrollLeft > 0);
      await shot(`${mode}-eye-1440-end`, eyed(end));
      if (!dist && !(end.eye.whole && end.eye.clear && end.under.length === 0)) fault(`${mode} 1440, with the eye, the far end: the eye is not whole beside the switch (${J(end.eye)}, under it ${J(end.under)})`);
    }
  }
  // Under a finger, last: Chrome drops the launch flags' mouse once touch emulation has been on.
  for (const mode of ["dark", "light"]) {
    await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), true)`);
    for (const d of FINGERS) {
      await open(d, true);
      const said = await still(app, `(() => { const sw = document.querySelector(${J(`${MAIN} .dlv-office-viewswitch`)}); return sw ? { window: innerWidth, coarse: matchMedia("(pointer: coarse)").matches, position: getComputedStyle(sw).position, after: getComputedStyle(sw, "::after").content } : null; })()`, { ok: (v) => !!v && v.window === d.width, scope: `${MAIN} .dlv-office-viewswitch`, what: `${mode} ${d.name}: the file open`, reads: 4 });
      await shot(`${mode}-${d.name}`, said);
      if (!dist && (said.position === "sticky" || !said.coarse)) fault(`${mode} ${d.name}: pinned under a finger (${J(said)})`);
      // Right to left under a finger: nothing pinned there either.
      await open(d, true, true);
      const turned = await still(app, `(() => { const sw = document.querySelector(".dlv-office-viewswitch"); return sw ? { window: innerWidth, rtl: getComputedStyle(sw).direction === "rtl", position: getComputedStyle(sw).position } : null; })()`, { ok: (v) => !!v && v.window === d.width && v.rtl, scope: ".dlv-office-viewswitch", what: `${mode} ${d.name}, right to left: the file open`, reads: 4 });
      await shot(`${mode}-rtl-${d.name}`, turned);
      if (!dist && turned.position === "sticky") fault(`${mode} ${d.name}, right to left: pinned under a finger (${J(turned)})`);
      // The letter with a field under a finger: the eye before the switch there too, nothing pinned. The strip is
      // drawn at its far end, where the two are (a phone's strip is its foot).
      await open(d, true, false, field.deliverable);
      await app.until(`!!document.querySelector(".dlv-cap-pill")`, 20_000);
      // (Scrolled there again if the strip grew meanwhile: a file's font name settles in it a moment after it opens.)
      const READ = `(() => { const sw = document.querySelector(".dlv-office-viewswitch"); const eye = document.querySelector(".dlv-cap-pill"); const row = sw?.closest("[data-strip]"); return sw && eye && row ? { window: innerWidth, coarse: matchMedia("(pointer: coarse)").matches, position: getComputedStyle(sw).position, last: sw.parentElement.lastElementChild === sw && (sw.parentElement === row || row.lastElementChild === sw.parentElement), before: sw.previousElementSibling === eye, more: row.hasAttribute("data-more"), atEnd: row.scrollLeft >= row.scrollWidth - row.clientWidth - 1 } : null; })()`;
      let eyed = null;
      for (let n = 0; n < 4 && !eyed?.atEnd; n++) {
        await app.run(`(() => { const row = document.querySelector(".dlv-office-viewswitch")?.closest("[data-strip]"); if (row) row.scrollLeft = 99999; return true; })()`);
        eyed = await still(app, READ, { ok: (v) => !!v && v.window === d.width, scope: ".dlv-office-viewswitch", what: `${mode} ${d.name}, with the eye: the strip at its far end`, reads: 4 });
      }
      await shot(`${mode}-eye-${d.name}`, eyed);
      if (!dist && (eyed.position === "sticky" || !eyed.last || !eyed.before || !eyed.atEnd || eyed.more)) fault(`${mode} ${d.name}, with the eye: the switch does not end the strip after the eye at its far end, or is pinned (${J(eyed)})`);
    }
  }
} catch (e) {
  fault(String(e?.stack ?? e));
} finally {
  await app.close();
}
writeFileSync(join(out, "docs-view-switch-pin-facts.json"), J({ dist: dist || null, facts, faults }, null, 2));
console.log(`docs-view-switch-pin-shots: ${facts.length} facts, ${faults.length} faults`);
process.exit(faults.length ? 1 : 0);
