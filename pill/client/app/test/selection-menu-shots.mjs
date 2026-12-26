// Pictures of what a selection offers, for looking at by eye (the 4-layer UI gate's layer 3), on every surface in Dark
// and Light: beside the words under a pointer, docked in the composer's last row under a finger in a browser, and in the
// iOS and Android apps nothing of the page's (the system's own menu has it); and the cite box each opens. On a phone too:
// a thread at its end, one whose agent works, and a channel's chat. A failed check is named in the manifest and exits 1
// once every picture is taken.
//
//   CHROME=… node test/selection-menu-shots.mjs <folder> [desktop|tablet|tablet-land|phone|phone-320]

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { CHAT, MENU, bring, calm, finger, nativeApp, openChat, openTall, openThread, pick, reopen, seedChat, selectWord, work, WORK } from "./selection-menu-lib.mjs";

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const out = resolve(process.argv[2] ?? "selection-menu-shots");
mkdirSync(out, { recursive: true });

const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false },
  { name: "tablet", width: 834, height: 1194, touch: true },
  { name: "tablet-land", width: 1194, height: 834, touch: true, brief: true },
  { name: "phone", width: 390, height: 844, touch: true, more: true },
  { name: "phone-320", width: 320, height: 640, touch: true, brief: true },
];
const only = process.argv[3];
if (only && !DEVICES.some((d) => d.name === only)) throw new Error(`no such device: ${only}`);
const manifest = [];
let failed = 0;

// A demo of its own for each theme: a page that has been the app and is a browser's again goes on saying "Reconnecting".
for (const [d, theme] of DEVICES.filter((d) => !only || d.name === only).flatMap((d) => ["dark", "light"].map((theme) => [d, theme]))) {
  const app = await openApp({ width: d.width, height: d.height, threads: 1, hover: !d.touch, ...(d.touch && !d.brief ? { room: 48 } : {}) });
  try {
    const thread = app.world.threads[0];
    if (d.touch) await finger(app);
    const contact = d.more ? await seedChat(app) : null;
    const shoot = async (name, ok, seen) => {
      await calm(app);
      await app.shot(join(out, `${name}.png`));
      if (!ok) failed++;
      manifest.push({ name, ok, seen });
    };
    const cite = async (name, open) => {
      await app.run(open);
      await app.until(`document.activeElement?.matches('.slm.cit .slc textarea')`, 5_000);
      await sleep(300);
      await shoot(name, true, await app.run(MENU));
      await app.run(`document.querySelector('.slm textarea').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
      await app.until(`!document.querySelector('.slm')`, 5_000);
    };
    /** The words selected and the toolbar they get, pictured. */
    const select = async (name, which, at) => {
      await calm(app);
      let m;
      // Measured again once pictured: one of a page that moved in between is taken again.
      for (let i = 0; i < 4; i++) {
        ({ m } = await pick(app, which, { event: d.touch ? "touch" : "mouse", ...(at ? { at } : {}) }));
        await app.shot(join(out, `${name}.png`));
        const now = await app.run(MENU);
        if (JSON.stringify([now?.box, now?.words]) === JSON.stringify([m.box, m.words])) break;
        m = null;
      }
      if (!m) throw new Error(`${name}: the page never kept still`);
      const ok = m.cls.includes("slm-dock") === d.touch && (m.words.b <= m.box.t || m.words.t >= m.box.b) && (!d.touch || (m.dock === "" && m.box.t >= m.pane.b && !m.row.seen && !(which === "end" && m.jump)));
      if (!ok) failed++;
      manifest.push({ name, ok, seen: m });
    };
    await app.run(`(localStorage.setItem('pill.theme', ${JSON.stringify(theme)}), true)`);
    const at = `${d.name}-${theme}`;
    let undo = await reopen(app, null, thread);
    await select(`${at}-web-first`, "first");
    if (d.touch) {
      // The seeded reply is shorter than a tablet's pane: its words never get as low as the foot there.
      if (d.name === "tablet") await openTall(app);
      await select(`${at}-web-last`, "last", d.name === "tablet" ? WORK : undefined);
    }
    if (d.brief) {
      await undo();
      continue;
    }
    await cite(`${at}-web-cite`, `[...document.querySelectorAll('.slm button')].find((b) => b.textContent.trim() === 'Cite').click()`);
    await undo();
    if (!d.touch) continue;
    if (d.more) {
      await reopen(app, null, thread);
      await openTall(app);
      await select(`${at}-web-end`, "end", WORK);
      await work(app);
      await select(`${at}-web-working`, "first", WORK);
      await openChat(app, contact);
      for (const which of ["first", "last"]) await select(`${at}-web-chat-${which}`, which, CHAT);
      await openThread(app, thread);
    }
    undo = await reopen(app, nativeApp("ios"), thread);
    await bring(app);
    await app.run(selectWord());
    await app.until(`window.__told.at(-1)?.cite`, 5_000);
    await sleep(500);
    await shoot(`${at}-native-selected`, !(await app.run(`!!document.querySelector('.slm')`)), null);
    await cite(`${at}-native-cite`, `window.__fire('selectionAction', { action: 'cite' })`);
    await undo();
  } finally {
    await app.close();
  }
}
writeFileSync(join(out, only ? `manifest-${only}.json` : "manifest.json"), JSON.stringify(manifest, null, 1));
console.log(`${manifest.length} pictures, ${failed} failed`);
process.exit(failed ? 1 : 0);
