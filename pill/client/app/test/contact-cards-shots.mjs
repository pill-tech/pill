// Pictures of a contact's switch for public pill.link cards (PC-4b) on the live app and a real hub that says
// `feat:pill_link_cards`, for the visual audit, the design polish round and the owner's sign-off: a Trusted person and a
// Trusted group, on (each its note) and off; a Fine-tuned one, the switch among its capabilities, then with Run tools
// off, the switch gone with it; a Read only one, which has none. Each from its Access heading. Then the Trusted person's
// Changes, the switch turned off in them with its Undo, and as undone, who and when on one line under the words of every
// row. Then the toast each turn is said in, with its Undo, for the person and the group, and as undone. At a computer's 1440x900 with a mouse, an iPad's 834x1194 and a phone's 390x844 with a finger, in Ink (dark) and
// Paper (light). Each picture is read for what it must show; anything found is in notes.json and the script exits 1.
// Each device and mode ends as one sheet, its scenes named (`sheet-<device>-<mode>.png`): what the owner signs off on.
// CHROME=… node test/contact-cards-shots.mjs <folder>

import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { NOOR, contactWikis, hiveMinds } from "../demo/seed.mjs";
import { openAppWithRoom as openApp } from "./browser.mjs";

process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "pill_link_cards" });
const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const out = resolve(process.argv[2] ?? "contact-cards-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const notes = [];
const screens = [];
const DEVICES = [
  { name: "desktop", width: 1440, height: 900, finger: false, columns: 3, tile: 640 },
  { name: "tablet", width: 834, height: 1194, finger: true, columns: 5, tile: 480 },
  { name: "phone", width: 390, height: 844, finger: true, columns: 9, tile: 330 },
];
const NAMES = {
  "1-person-on": "Trusted person, on",
  "2-person-off": "Trusted person, off",
  "3-group-on": "Trusted group, on",
  "4-group-off": "Trusted group, off",
  "5-fine-tuned": "Fine-tuned, on",
  "6-tools-off": "Fine-tuned, Run tools off",
  "7-read-only": "Read only",
  "8-changes": "Changes, turned off",
  "9-changes-undone": "Changes, undone",
  "10-toast-off": "Toast, turned off",
  "11-toast-undone": "Toast, undone",
  "12-toast-group": "Toast, a group",
};
const PERSON = "Without asking you";
const GROUP = "For anyone in the group, without asking you";
const ACCESS = ".asx .adp [data-sec=access]";
const ROW = `${ACCESS} [data-cap=public_cards]`;
const TOOLS = `${ACCESS} [data-cap=run_tools] [role=switch]`;
const TOAST = `document.querySelector('.u-toast-item[data-toast="assistant-status"]:not([data-leaving])')`;
/** What the toast says, and its buttons. */
const TOLD = `((e) => e && [e.querySelector('.u-toast-t').textContent.trim(), ...[...e.querySelectorAll('.u-toast-a')].map((b) => b.textContent.trim())])(${TOAST})`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// The row as drawn: whole in view, nothing cut or past its edge, the note on one line, a finger's target 44px.
const READ = `(() => {
  const li = document.querySelector(${J(ROW)}), found = [];
  if (document.documentElement.scrollWidth > innerWidth + 1) found.push('the page scrolls sideways');
  const head = document.querySelector(${J(`${ACCESS} h3`)}).getBoundingClientRect(), top = document.querySelector('.asx .adp').getBoundingClientRect().top;
  if (head.top < Math.max(top, 0) || head.bottom > innerHeight) found.push('the Access heading is not in view');
  if (/cut short/.test(document.querySelector('.asx').textContent)) found.push('a contact previews a turn cut short');
  const tier = document.querySelector(${J(`${ACCESS} .aacc`)}).dataset.tier;
  if (!li) return { found, tier, on: null, note: null };
  const card = li.getBoundingClientRect(), s = li.querySelector('[role=switch]'), r = s.getBoundingClientRect(), hit = getComputedStyle(s, '::before');
  if (card.top < 0 || card.bottom > innerHeight) found.push('not whole in view');
  if (card.left < 0 || card.right > innerWidth || r.right > card.right) found.push('past the edge');
  if (matchMedia('(pointer: coarse)').matches && r.height - parseFloat(hit.top || 0) - parseFloat(hit.bottom || 0) < 44) found.push('the switch is under 44px');
  const knob = s.querySelector('i')?.getBoundingClientRect();
  if (!knob || knob.width < 8 || getComputedStyle(s).backgroundColor === 'rgba(0, 0, 0, 0)') found.push('the switch is not drawn');
  for (const t of li.querySelectorAll('.acn > *')) { const range = document.createRange(); range.selectNodeContents(t); if (new Set([...range.getClientRects()].map((x) => Math.round(x.top))).size > 1) found.push('wraps: ' + t.textContent); }
  return { found, tier, on: s.getAttribute('aria-checked') === 'true', note: li.querySelector('.aq')?.textContent ?? null, card: [Math.round(card.width), Math.round(card.height)] };
})()`;

// The toast as drawn: whole in view, its words not cut, and never over the switch it is about.
const READ_TOAST = `(() => {
  const e = ${TOAST}, found = [];
  if (!e) return { found: ['no toast'], says: null };
  const r = e.getBoundingClientRect(), s = document.querySelector(${J(`${ROW} [role=switch]`)}).getBoundingClientRect(), t = e.querySelector('.u-toast-t');
  if (document.documentElement.scrollWidth > innerWidth + 1) found.push('the page scrolls sideways');
  if (r.left < 0 || r.right > innerWidth || r.top < 0 || r.bottom > innerHeight) found.push('the toast is past the edge');
  if (t.scrollWidth > t.clientWidth + 1 || t.scrollHeight > t.clientHeight + 1) found.push('its words are cut');
  if (s.top < 0 || s.bottom > innerHeight) found.push('the switch is not in view');
  if (r.left < s.right && s.left < r.right && r.top < s.bottom && s.top < r.bottom) found.push('the toast is over the switch');
  return { found, says: ${TOLD}, on: document.querySelector(${J(`${ROW} [role=switch]`)}).getAttribute('aria-checked') === 'true', toast: [r.left, r.top, r.width, r.height].map(Math.round) };
})()`;

/** The newest change: what it says and its button, if any. */
const NEWEST = `((li) => li && [li.querySelector('.aw').textContent, li.querySelector('.btn')?.textContent.trim() ?? ''])(document.querySelector('.asx .adp .aaud > li'))`;

/** Every change's who and when, as drawn: on one line, and starting where its words do, with a button beside them or not. */
const META = `[...document.querySelectorAll('.asx .adp .aaud > li')].flatMap((li, i) => {
  const said = li.querySelector('.aw'), meta = li.querySelector('.am'), spans = [...meta.children].map((x) => x.getBoundingClientRect()), off = [];
  if (i === 0 && spans.length !== 2) off.push('not who and when: ' + meta.textContent);
  if (spans.some((r) => Math.abs(r.top - spans[0].top) > 0.5)) off.push('who and when are on two lines: ' + said.textContent);
  if (Math.abs(meta.getBoundingClientRect().left - said.getBoundingClientRect().left) > 0.5) off.push('who and when start away from the words: ' + said.textContent);
  return off;
})`;

for (const d of DEVICES) {
  const app = await openApp({ width: d.width, height: d.height, hover: !d.finger });
  try {
    const cmd = (n, args) => JSON.parse(execFileSync(HUB, ["cmd", n, J(args), "--data", app.hub]).toString());
    const rows = (kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", app.hub]).toString()).result.map((r) => r.row);
    const ids = contactWikis({ cmd, rows });
    const fine = hiveMinds({ cmd, rows })?.privateCircle;
    if (!ids?.trusted || !ids.trustedGroup || !ids.readOnly || !fine) throw new Error(`not seeded: ${J({ ids, fine })}`);
    // Noor's conversation at rest, its last words an answer: the demo's own turn for her ends on the hub's carry-on.
    const noor = () => rows("thread").find((t) => t.origin?.kind === "channel" && t.origin.contact === ids.trusted);
    const rests = async (ready) => {
      for (let i = 0; i < 400; i++) {
        const t = noor();
        if (t && !t.turn && !(t.queued ?? []).length && ready(t)) return;
        await sleep(300);
      }
      throw new Error(`Noor's conversation did not come to rest: ${J(noor()?.last_line)}`);
    };
    await rests((t) => /cut short/.test(t.last_line));
    cmd("thread.send", { thread: noor().id, text: "Keep Sam's Friday free." });
    await rests((t) => /^I.ll keep/.test(t.last_line));
    const sheets = [];
    await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: d.width <= 600 });
    if (d.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of ["ink", "paper"]) {
      const theme = mode === "ink" ? "dark" : "light";
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}#/` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && __pill.the().status.caughtUp`, 30_000);
      if (d.finger) await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }] });
      const tiles = [];
      sheets.push({ theme, tiles });
      // The last press's toast gone, so each picture shows its own scene alone.
      const quiet = () => app.until(`!document.querySelector('.u-toast-item')`, 20_000);
      const shot = async (scene, sel, want) => {
        try {
          await app.run(`__pill.go(${J({ project: null, screen: { kind: "assistant", tab: "approved", sel } })})`);
          await app.until(`location.hash.endsWith(${J(`/${sel}`)}) && !!document.querySelector('.asx .adp [data-sec=access] .aacc')`, 20_000);
          if (want.on !== null) {
            await app.until(`!!document.querySelector(${J(ROW)})`, 15_000);
            await app.run(`(() => { const s = document.querySelector(${J(`${ROW} [role=switch]`)}); if ((s.getAttribute('aria-checked') === 'true') !== ${want.on}) s.click(); })()`);
          }
          if (want.toolsOff) {
            await app.until(`!!document.querySelector(${J(ROW)})`, 15_000);
            await app.run(`(document.querySelector(${J(TOOLS)}).click(), true)`);
            await app.until(`!document.querySelector(${J(ROW)})`, 15_000);
          }
          await sleep(700);
          await quiet();
          await app.run(`(document.querySelector(${J(ACCESS)}).scrollIntoView({ block: 'start' }), document.activeElement?.blur(), true)`);
          await sleep(400);
        } catch (e) {
          notes.push(`${d.name} ${theme} ${scene}: ${String(e?.message ?? e).slice(0, 300)}`);
        }
        const file = `${d.name}-${theme}-${scene}.png`;
        await app.shot(join(out, file));
        tiles.push({ scene, file });
        const got = await app.run(READ);
        if (got.on !== want.on || got.note !== (want.note ?? null) || got.tier !== want.tier) got.found.push(`shows ${J({ tier: got.tier, on: got.on, note: got.note })}, not ${J(want)}`);
        screens.push({ file, ...got });
        if (got.found.length) notes.push(`${file}: ${got.found.join("; ")}`);
      };
      await shot("1-person-on", ids.trusted, { tier: "trusted", on: true, note: PERSON });
      await shot("2-person-off", ids.trusted, { tier: "trusted", on: false });
      await shot("3-group-on", ids.trustedGroup, { tier: "trusted", on: true, note: GROUP });
      await shot("4-group-off", ids.trustedGroup, { tier: "trusted", on: false });
      await shot("5-fine-tuned", fine, { tier: "custom", on: true, note: PERSON });
      await shot("6-tools-off", fine, { tier: "custom", on: null, toolsOff: true });
      await shot("7-read-only", ids.readOnly, { tier: "read_only", on: null });
      // Its Changes: the newest turn, read for its words, its Undo and nothing past the edge.
      const changes = async (scene, want, act) => {
        let got = { found: [], says: null };
        try {
          await app.run(`__pill.go(${J({ project: null, screen: { kind: "assistant", tab: "approved", sel: ids.trusted } })})`);
          await app.until(`location.hash.endsWith(${J(`/${ids.trusted}`)}) && !!document.querySelector(${J(ROW)})`, 20_000);
          await app.run(act);
          await app.until(`${NEWEST}?.join('|') === ${J(want.join("|"))}`, 15_000);
          await sleep(700);
          await quiet();
          await app.run(`(document.querySelector('.asx .adp .aaud').previousElementSibling.scrollIntoView({ block: 'center' }), document.activeElement?.blur(), true)`);
          await sleep(400);
          got = await app.run(`(() => { const found = [], li = document.querySelector('.asx .adp .aaud > li'), r = li.getBoundingClientRect(); if (document.documentElement.scrollWidth > innerWidth + 1) found.push('the page scrolls sideways'); if (r.top < 0 || r.bottom > innerHeight) found.push('the newest change is not in view'); if ([...li.querySelectorAll('*')].some((x) => x.getBoundingClientRect().right > innerWidth)) found.push('past the edge'); found.push(...${META}); return { found, says: ${NEWEST} }; })()`);
        } catch (e) {
          got.found.push(String(e?.message ?? e).slice(0, 300));
        }
        const file = `${d.name}-${theme}-${scene}.png`;
        await app.shot(join(out, file));
        tiles.push({ scene, file });
        screens.push({ file, ...got });
        if (got.found.length) notes.push(`${file}: ${got.found.join("; ")}`);
      };
      cmd("contact.update", { contact: ids.trusted, cards_public_links: true });
      const turnedOff = `${NOOR.name}: sharing public pill.link cards turned off`;
      await changes("8-changes", [turnedOff, "Undo"], `(async () => { const s = () => document.querySelector(${J(`${ROW} [role=switch]`)}); for (let i = 0; i < 50 && s().getAttribute('aria-checked') !== 'true'; i++) await new Promise((r) => setTimeout(r, 100)); s().click(); return true; })()`);
      await changes("9-changes-undone", [`Undid: ${turnedOff}`, ""], `(document.querySelector('.asx .adp .aaud > li .btn').click(), true)`);
      // The toast each turn is said in: the switch in view as it is pressed, as a person has it, and the toast at rest.
      const toasts = async (scene, sel, want, on, act) => {
        let got = { found: [], says: null };
        try {
          await app.run(`__pill.go(${J({ project: null, screen: { kind: "assistant", tab: "approved", sel } })})`);
          await app.until(`location.hash.endsWith(${J(`/${sel}`)}) && !!document.querySelector(${J(ROW)})`, 20_000);
          await sleep(500);
          await app.run(`(document.querySelector(${J(ACCESS)}).scrollIntoView({ block: 'start' }), document.activeElement?.blur(), true)`);
          await sleep(300);
          await app.run(act);
          await app.until(`${TOLD}?.join('|') === ${J(want.join("|"))} && document.querySelector(${J(`${ROW} [role=switch]`)}).getAttribute('aria-checked') === '${on}' && !${TOAST}.dataset.entering && !${TOAST}.getAnimations({ subtree: true }).length`, 15_000);
          await sleep(300);
          got = await app.run(READ_TOAST);
        } catch (e) {
          got.found.push(String(e?.message ?? e).slice(0, 300));
        }
        const file = `${d.name}-${theme}-${scene}.png`;
        await app.shot(join(out, file));
        tiles.push({ scene, file });
        screens.push({ file, ...got });
        if (got.found.length) notes.push(`${file}: ${got.found.join("; ")}`);
      };
      const group = rows("contact").find((c) => c.id === ids.trustedGroup).name;
      const flip = `(document.querySelector(${J(`${ROW} [role=switch]`)}).click(), true)`;
      cmd("contact.update", { contact: ids.trustedGroup, cards_public_links: true });
      await sleep(500);
      await toasts("10-toast-off", ids.trusted, [`Public pill.link cards turned off for ${NOOR.name}`, "Undo"], false, flip);
      await toasts("11-toast-undone", ids.trusted, ["Undone"], true, `([...${TOAST}.querySelectorAll('.u-toast-a')].find((b) => b.textContent.trim() === 'Undo').click(), true)`);
      await toasts("12-toast-group", ids.trustedGroup, [`Public pill.link cards turned off for ${group}`, "Undo"], false, flip);
      // As they were, for the next mode's.
      for (const contact of [ids.trusted, ids.trustedGroup]) cmd("contact.update", { contact, cards_public_links: true });
      hiveMinds({ cmd, rows });
    }
    // Each mode's scenes on one sheet, named, drawn by the same browser.
    for (const { theme, tiles } of sheets) {
      const width = d.columns * d.tile + (d.columns + 1) * 16;
      const tileHeight = Math.round((d.tile * d.height) / d.width);
      const height = Math.ceil(tiles.length / d.columns) * (tileHeight + 44) + 16;
      const dark = theme === "dark";
      const figures = tiles.map((t) => `<figure><img src="data:image/png;base64,${readFileSync(join(out, t.file)).toString("base64")}"><figcaption>${NAMES[t.scene]}</figcaption></figure>`).join("");
      const html = `<style>body{margin:0;padding:16px;box-sizing:border-box;width:${width}px;display:grid;grid-template-columns:repeat(${d.columns},${d.tile}px);gap:16px;background:${dark ? "#2c2c2a" : "#d9d7d2"};color:${dark ? "#eee" : "#222"};font:600 14px/20px system-ui,sans-serif}figure{margin:0}img{display:block;width:100%;height:${tileHeight}px;border-radius:10px}figcaption{padding-top:8px;height:20px}</style>${figures}`;
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: false });
      await app.send("Page.navigate", { url: "about:blank" });
      const { frameTree } = await app.send("Page.getFrameTree");
      await app.send("Page.setDocumentContent", { frameId: frameTree.frame.id, html });
      await app.until(`document.images.length === ${tiles.length} && [...document.images].every((i) => i.complete && i.naturalWidth)`, 30_000);
      const sheet = await app.send("Page.captureScreenshot", { format: "png", clip: { x: 0, y: 0, width, height, scale: 1 } });
      writeFileSync(join(out, `sheet-${d.name}-${theme}.png`), Buffer.from(sheet.data, "base64"));
    }
  } catch (e) {
    notes.push(`${d.name}: ${String(e?.message ?? e).slice(0, 400)}`);
  } finally {
    await app.close();
  }
}
writeFileSync(join(out, "notes.json"), J({ screens, notes }, null, 2));
console.log(`${screens.length} pictures in ${out}; ${notes.length} notes`);
for (const n of notes) console.log(`note: ${n}`);
process.exit(notes.length ? 1 : 0);
