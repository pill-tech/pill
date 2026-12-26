// Pictures of the composer's notes (waves/active #38259) for looking at by eye (the 4-layer UI gate's layer 3), with
// quotes in the words (Track 5; the quotes' own pictures are inline-quote-tokens-shots.mjs): a file's note open in place
// beside two quotes, the selection's cite box with a long comment, a quote's comment open in its popover with the keys
// up on a phone, and chips on a sent message under a finger. Each picture is checked as it is shot: nothing runs past
// the screen sideways, and under a finger every control in the popover and the editor is a 44px target. A failed check
// is named in manifest.json and the script exits 1 once every picture is taken.
//
//   CHROME=… node test/composer-notes-ux-shots.mjs <folder>
//
// Writes <picture>.png and manifest.json.

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { CITE_BOX, CITE_DEVICES, SHORT_LINES, THREE_LINES, citeFaults, openCiteBox, openOn, typeComment } from "./cite-popover-lib.mjs";
import { stage } from "./dictation-inputs-lib.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const out = resolve(process.argv[2] ?? "composer-notes-ux-shots");
mkdirSync(out, { recursive: true });

const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
  { name: "ipad-landscape", width: 1194, height: 834, touch: true, mobile: false },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true },
];
const EDITED = "Shortcut off by default, enabled in settings.";
/** Seven citations as a long reply gives them: the one edited in the pictures is the last (two of them seeded). */
const SEVEN = [
  ["Pop-out windows keep their size and place across restarts, clamped if a monitor is gone", "Check multi-monitor."],
  ["The menu bar companion is off by default and turned on in Settings", ""],
  ["Closing the main window hides to the tray when the menu bar is on", "Does the hub keep running?"],
  ["Finder drag-out stages remote files to a temporary local path on drag start", ""],
  ["Reveal in Finder and Open in Default App on local files", "Linux wording too."],
  ["The titlebar blends the traffic lights into the sidebar with native drag regions", ""],
  ["The global shortcut is off by default, with a key recorder and conflict feedback", EDITED],
];
const cites = (list) => list.map(([excerpt, comment], i) => ({ id: `cit_shot_${i + 1}`, excerpt, comment }));

/** Overflow sideways, and (under a finger) every visible control in a quote's popover or an open editor under 44px. */
const CHECK = `(() => {
  const small = [...document.querySelectorAll('.icq-pop button, .icq-pop textarea, .nec button')]
    .filter((b) => b.getClientRects().length && getComputedStyle(b).visibility !== 'hidden')
    .map((b) => { const r = b.getBoundingClientRect(); return { c: (b.getAttribute('aria-label') || b.textContent.trim() || b.className).toString().slice(0, 40), w: Math.round(r.width), h: Math.round(r.height) }; })
    .filter((r) => r.w < 43.5 || r.h < 43.5);
  const msgs = document.querySelector('.msgs')?.getBoundingClientRect();
  return {
    overflow: document.documentElement.scrollWidth - innerWidth,
    small,
    coarse: matchMedia('(pointer: coarse)').matches,
    transcript: msgs ? Math.round((msgs.height / innerHeight) * 100) / 100 : null,
    editorFont: document.querySelector('.nec textarea') ? getComputedStyle(document.querySelector('.nec textarea')).fontSize : null,
    removeStacked: (() => { const b = document.querySelector('.nec .nec-rm'); if (!b) return false; const i = b.querySelector('svg, .ic')?.getBoundingClientRect(); const t = b.querySelector('span')?.getBoundingClientRect(); return !!i && !!t && Math.abs((i.top + i.bottom) / 2 - (t.top + t.bottom) / 2) >= 4; })(),
  };
})()`;

/** The keys up as iOS has them (native-sheets-keyboard-shots.mjs): the visual viewport shortened, said with its resize. */
const keyboardUp = (h) => `(() => {
  Object.defineProperty(visualViewport, 'height', { configurable: true, get: () => ${h} });
  visualViewport.dispatchEvent(new Event('resize'));
  let k = document.getElementById('sim-kb');
  if (!k) { k = document.createElement('div'); k.id = 'sim-kb'; k.setAttribute('popover', 'manual'); k.textContent = 'keyboard (simulated)'; document.body.append(k); }
  k.style.cssText = 'position:fixed;inset:auto 0 0 0;width:100%;height:' + (document.documentElement.clientHeight - ${h}) + 'px;margin:0;padding:0;border:0;background:repeating-linear-gradient(180deg,#9a9da3 0 1px,#cfd2d7 1px 54px);opacity:.94;display:grid;place-items:center;font:600 13px system-ui;color:#2a2b2e;pointer-events:none';
  if (k.matches(':popover-open')) k.hidePopover();
  k.showPopover();
  return true;
})()`;
const keyboardDown = `(() => {
  delete visualViewport.height;
  visualViewport.dispatchEvent(new Event('resize'));
  const k = document.getElementById('sim-kb');
  if (k) { if (k.matches(':popover-open')) k.hidePopover(); k.remove(); }
  return true;
})()`;

const manifest = [];
let failed = 0;
const app = await openApp({ width: 1440, height: 900, threads: 1, hover: true });
try {
  const project = app.world.projects[0];
  const thread = app.world.threads[0];
  const key = `pill:cites:${thread}`;
  const reload = async () => {
    await app.send("Page.reload", { ignoreCache: false });
    await sleep(500);
    await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
    await app.until(`!!document.querySelector('#msg')`, 30_000);
    await app.until(`[...document.querySelectorAll('.msgs .ag p')].length > 0`, 30_000).catch(() => {});
    await sleep(400);
  };
  const seed = (list) => app.run(`(localStorage.setItem(${J(key)}, ${J(J(cites(list)))}), true)`);
  const shoot = async (file, device, more = []) => {
    await sleep(450);
    await app.shot(join(out, file));
    const c = await app.run(CHECK);
    const problems = [...more];
    if (c.overflow > 0) problems.push(`runs ${c.overflow}px past the screen`);
    if (device.touch && !c.coarse) problems.push("not a coarse pointer");
    if (device.touch && c.small.length) problems.push(`under 44px: ${J(c.small)}`);
    if (device.touch && c.editorFont && c.editorFont !== "15px") problems.push(`editor font ${c.editorFont}`);
    if (c.removeStacked) problems.push("Remove's icon and word are not on one line");
    if (problems.length) failed++;
    manifest.push({ file, ...c, problems });
    console.log(`${file}: ${problems.length ? `FAIL ${problems.join("; ")}` : "ok"} ${J({ transcript: c.transcript })}`);
  };

  // The fix round's coverage (waves/active #38259 Step 3): a file's note open in place, the cite box with a long comment,
  // the citation editor with the keys up on a phone, and chips on a sent message under a finger (they keep their size).
  const at = async (device) => {
    await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 2, mobile: device.mobile });
    await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    await app.run(`(localStorage.setItem("pill.theme", "dark"), true)`);
  };
  const desktop = DEVICES[0];
  const phone = DEVICES.find((d) => d.name === "phone");
  const ipad = DEVICES.find((d) => d.name === "ipad-landscape");

  // A file's note, open full width in place beside a reference, two quotes in the words.
  await at(desktop);
  await seed(SEVEN.slice(5));
  await reload();
  await app.run(`__pill.drafts.note(${J(thread)}, ${J(EDITED)}, { path: "src/settings/Shortcuts.tsx", line: 42 }).then(() => __pill.drafts.ref(${J(thread)}, { kind: "project", id: ${J(project)}, title: "Cobalt" })).then(() => true)`);
  await app.until(`!!document.querySelector('.acs .chn .acb')`, 10_000);
  await app.run(`document.querySelector('.acs .chn .acb').click()`);
  await app.until(`!!document.querySelector('.acs .chn.is-editing .nec textarea')`);
  await shoot("note-chip-editing-dark.png", desktop);
  await app.run(`(localStorage.removeItem(${J(`pill:notes:${thread}`)}), localStorage.removeItem(${J(`pill:refs:${thread}`)}), true)`);

  // The cite box on a selection, a long comment of two lines wrapping in it.
  await app.run(`(localStorage.removeItem(${J(key)}), true)`);
  await reload();
  // A passage already on the screen, as a member picks one: a thread just opened keeps to its foot, so one scrolled to
  // is taken back down and the toolbar is left where the words were.
  const VISIBLE = `[...document.querySelectorAll('.msgs .ag p')].filter((el) => { const r = el.getBoundingClientRect(); return el.textContent.trim().length > 30 && r.top > 120 && r.bottom < innerHeight - 260 && r.width > 0; })`;
  // None in view (the thread ends in cards): wheeled up over the transcript as a member does, which also lets go of its
  // foot, until one is.
  for (let i = 0; i < 12 && !(await app.run(`${VISIBLE}.length > 0`)); i++) {
    const at = await app.run(`(() => { const r = document.querySelector('.msgs').getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`);
    await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: at.x, y: at.y, deltaX: 0, deltaY: -240 });
    await sleep(250);
  }
  await sleep(300);
  const passage = await app.run(`(() => { const el = ${VISIBLE}.pop(); return el ? el.textContent.trim().slice(0, 40) : ''; })()`);
  if (!passage) console.log(`cite box: no passage on the screen: ${J(await app.run(`[...document.querySelectorAll('.msgs .ag p, .msgs .ag li')].slice(-6).map((el) => { const r = el.getBoundingClientRect(); return [el.textContent.trim().slice(0, 30), Math.round(r.top)]; })`))}`);
  let citeMissing = "";
  if (passage) {
    await app.run(`(() => { const el = ${VISIBLE}.pop(); if (!el) return false; const r = document.createRange(); r.selectNodeContents(el); getSelection().removeAllRanges(); getSelection().addRange(r); return true; })()`);
    const cite = `[...(document.querySelector('.slm')?.querySelectorAll('button') ?? [])].find((b) => b.textContent.trim() === 'Cite')`;
    const ok = await app.until(`!!${cite}`, 5_000).then(() => true, () => false);
    if (ok) {
      await app.run(`${cite}.click()`);
      await app.until(`!!document.querySelector('.slm .slc textarea')`);
      await app.run(`(() => { const t = document.querySelector('.slm .slc textarea'); const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set; set.call(t, 'Is this still true once the gateway restarts on its own?\\nIf so, say where it is written down.'); t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    } else citeMissing = "no Cite on the selection";
  } else citeMissing = "no passage to select";
  await sleep(300);
  // The box must be open and on the screen as it is taken (a picture of the transcript alone proves nothing).
  const box = await app.run(`(() => { const t = document.querySelector('.slm .slc textarea'); if (!t) return { shown: false, open: !!document.querySelector('.slm') }; const r = t.getBoundingClientRect(); const f = t.closest('.fld'), cs = getComputedStyle(f), q = document.querySelector('.slm .ctq').getBoundingClientRect(), fr = f.getBoundingClientRect(); return { shown: r.width > 0 && r.top >= 0 && r.bottom <= innerHeight, wraps: t.scrollWidth <= t.clientWidth && r.height > 44, top: Math.round(r.top), bottom: Math.round(r.bottom), h: innerHeight, drawn: cs.backgroundColor === 'rgba(0, 0, 0, 0)' && parseFloat(cs.borderTopWidth) === 0, level: Math.abs(fr.left - q.left) <= 2, gap: Math.round(fr.top - q.bottom), inside: r.bottom <= fr.bottom + 1 && fr.bottom <= t.closest('.slc').getBoundingClientRect().bottom + 1, whole: (() => { const b = t.closest('.slc').getBoundingClientRect(); return b.top >= 0 && b.bottom <= innerHeight; })() }; })()`);
  if (!box.shown) console.log(`cite box, not on the screen: ${J(box)}`);
  await shoot("cite-popover-multiline-dark.png", desktop, [...(citeMissing ? [citeMissing] : []), ...(box.shown ? [] : ["the cite box is not open on the screen"]), ...(!box.shown || box.wraps ? [] : ["the cite box's comment does not wrap and grow"]), ...(!box.shown || (box.drawn && box.level && box.gap >= 6 && box.inside && box.whole) ? [] : [`the cite box's field is not drawn level below its quote: ${J(box)}`])]);
  // Still open after the picture was taken (`shoot` waits before it takes it).
  if (box.shown && !(await app.run(`!!document.querySelector('.slm .slc textarea')`))) {
    failed++;
    console.log("cite-popover-multiline-dark.png: FAIL the cite box closed before the picture");
  }
  await app.run(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); true`);

  // A quote's comment with the keys up on a phone: its popover opened, its field tapped (the keys rise only then), the
  // visual viewport shortened as iOS does (its 336 of keys).
  await at(phone);
  await reload();
  // From an empty draft (the quotes the pictures before put in its words let go), two quotes put in.
  await app.run(`(() => { const t = document.querySelector('#msg'); t.value = ''; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
  for (const [excerpt, comment] of SEVEN.slice(5)) await app.run(`__pill.drafts.cite(${J(thread)}, ${J(excerpt)}, ${J(comment)}).then(() => true)`);
  await app.until(`document.querySelectorAll('#msg .ich[data-type=quote]').length === 2`, 10_000);
  await app.run(`[...document.querySelectorAll('#msg .ich[data-type=quote]')].at(-1).click()`);
  await app.until(`!!document.querySelector('.icq-pop .nec textarea')`);
  await app.run(`document.querySelector('.icq-pop .nec textarea').focus(); true`);
  await app.run(keyboardUp(phone.height - 336));
  const kb = await app.until(`document.documentElement.hasAttribute('data-u-kb')`, 5_000).then(() => true, () => false);
  await sleep(300);
  const editorShown = await app.run(`(() => { const e = document.querySelector('.icq-pop'); if (!e) return false; const a = e.getBoundingClientRect(); return a.top >= 0 && a.bottom <= ${phone.height - 336} + 1; })()`);
  await shoot("phone-editing-keyboard-dark.png", phone, [...(kb ? [] : ["the keys never said up (no data-u-kb)"]), ...(editorShown ? [] : ["the editor is not wholly in view above the keys"])]);
  await app.run(keyboardDown);

  // Chips on a sent message under a finger: a new discussion sent with a reference and a file's note; they keep their
  // own height (the composer strip's 44px is the strip's alone).
  await at(ipad);
  await app.run(`(localStorage.removeItem(${J(key)}), true)`);
  await reload();
  const fresh = `new:${project}`;
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
  await app.until(`!location.hash.includes('/t/') && !!document.querySelector('#msg')`, 20_000);
  await app.run(`__pill.drafts.ref(${J(fresh)}, { kind: "thread", id: ${J(thread)}, title: "Client address in the dashboard" }).then(() => __pill.drafts.note(${J(fresh)}, "Check this line", { path: "src/plan.ts", line: 12 })).then(() => true)`);
  await app.run(`(() => { const t = document.querySelector('#msg'); t.value = 'Plan the handoff for this'; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
  await app.until(`!!document.querySelector('.cmp .sendc button.snd:not([disabled])')`, 10_000).catch(() => {});
  await app.run(`document.querySelector('.cmp .sendc button.snd')?.click(); true`);
  const sent = await app.until(`(() => { const c = document.querySelector('.th .me .acs.sent li'); if (!c) return false; c.scrollIntoView({ block: 'center' }); return true; })()`, 20_000).then(() => true, () => false);
  const tall = await app.run(`[...document.querySelectorAll('.th .me .acs.sent li')].map((li) => Math.round(li.getBoundingClientRect().height)).filter((h) => h > 36)`);
  // Each still takes a finger's 44: a probe 21px above and below its middle lands on the chip's own button.
  const short = await app.run(`[...document.querySelectorAll('.th .me .acs.sent button.acb')].filter((b) => { const r = b.getBoundingClientRect(); const x = r.left + r.width / 2, y = r.top + r.height / 2; return ![y - 21, y + 21].every((py) => { const h = document.elementFromPoint(x, py); return !!h && (h === b || b.contains(h)); }); }).map((b) => b.textContent.trim().slice(0, 30))`);
  await shoot("ipad-sent-chips-touch-dark.png", ipad, [...(sent ? [] : ["no sent message with chips"]), ...(tall.length ? [`sent chips grew to ${J(tall)}px`] : []), ...(short.length ? [`sent chips without a 44px tap: ${J(short)}`] : [])]);

  // The cite box with a comment of three lines, Dark and Light, on each device, over the keys under a finger, and
  // while it records on a phone. Each measured as it is shot (citeFaults).
  for (const theme of ["dark", "light"])
    for (const device of CITE_DEVICES) {
      await openOn(app, device, theme);
      await openCiteBox(app);
      await app.run(typeComment(SHORT_LINES));
      const faults = async () => citeFaults(await app.run(CITE_BOX), { touch: device.touch });
      await sleep(300);
      await shoot(`cite-${device.name}-${theme}.png`, device, await faults());
      const keysUp = async () => {
        await app.run(keyboardUp(device.height - device.keys));
        const up = await app.until(`document.documentElement.hasAttribute('data-u-kb')`, 5_000).then(() => true, () => false);
        await sleep(400);
        await shoot(`cite-${device.name}-keys-${theme}.png`, device, [...(up ? [] : ["the keys never said up (no data-u-kb)"]), ...((await app.run(`document.querySelector('.slm.cit').hasAttribute('data-cite-slot')`)) ? [] : ["not in the composer's place"]), ...(await faults())]);
      };
      if (!device.mobile) {
        if (device.touch) {
          await keysUp();
          await app.run(keyboardDown);
          await app.until(`!document.documentElement.hasAttribute('data-u-kb')`, 5_000);
          await sleep(400);
        }
        // On the pane's first word, as it opens: beside the sidebar, never over it.
        await app.run(`(document.querySelector('.slm .slx').click(), getSelection().removeAllRanges(), true)`);
        await openCiteBox(app, "center", 4);
        const over = await app.run(`document.querySelector('.slm.cit').getBoundingClientRect().left < document.querySelector('.msgs').getBoundingClientRect().left`);
        await shoot(`cite-${device.name}-edge-${theme}.png`, device, [...(over ? ["the box stands over the sidebar"] : []), ...citeFaults(await app.run(CITE_BOX), { touch: device.touch, lines: false })]);
        continue;
      }
      await keysUp();
      // More than it grows to: scrolled to its last line, where the caret is as it is typed.
      await app.run(typeComment(THREE_LINES));
      await app.run(`(() => { const t = document.querySelector('.slm.cit textarea'); t.scrollTop = t.scrollHeight; return true; })()`);
      await shoot(`cite-${device.name}-keys-long-${theme}.png`, device, await faults());
      // As it opens, one line: shorter than the composer behind it, which steps aside.
      await app.run(typeComment(""));
      await shoot(`cite-${device.name}-keys-empty-${theme}.png`, device, citeFaults(await app.run(CITE_BOX), { touch: device.touch, lines: false }));
      await app.run(keyboardDown);
      // Its own mic recording: the bar in the comment's row, the quote kept, no second way out beside the bar's.
      await stage(app, `document.querySelector('.slm .slr')`, "recording");
      const bar = await app.until(`!!document.querySelector('.slm .slr .vcb')`, 5_000).then(() => true, () => false);
      await sleep(900);
      await shoot(`cite-${device.name}-recording-${theme}.png`, device, bar ? [] : ["no bar while it records"]);
    }
} finally {
  writeFileSync(join(out, "manifest.json"), J(manifest, null, 2));
  await app.close();
}
console.log(`${manifest.length} pictures, ${failed} failing`);
process.exit(failed ? 1 : 0);
