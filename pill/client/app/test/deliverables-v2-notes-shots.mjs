// Pictures of Deliverable V2 visibility and Google Docs–style threaded notes (waves/active #36396, UI Quality Gate
// Layer 2), on every Step 0 host: the Deliverable Expanded (the proposal pill opening V3, an older revision's
// `Edit Rev 2`, the Notes rail with an open thread the agent replied to, a queued reply inside its card, a resolved
// thread); a thread's card on the proposal it names; an ask's pin (a proposed V3, and V1 under a committed V2); a notice
// (V1 under V2); the overlay; Files' reader; a draft's edit in the reply's composer (#36396 m4); two notes on one place
// (`1a`, `1b`), a Relocated and a Not in this rev badge beside Agent replied, a hovered primary pill, the list scrolled
// under its tabs; the keyboard's focus back on a card's Reply, a waiting reply's Edit and a draft's, on Resolve and on
// Cancel (each measured on the picture's own pixels, in the notes); the Side Panel's hovered card, alone, with an open and with a waiting reply; and a live V2 committed while the file is shown (the Side
// Panel from 900px).
// Desktop 1440x900, tablet 834x1194 and phone 390x844 (touch, coarse pointer), Ink (dark) and Paper (light). Not a test:
// a step that fails is noted and its picture taken as the screen stands; the notes say so, and the run exits 1.
// CHROME=… node test/deliverables-v2-notes-shots.mjs <folder> [--device=desktop|tablet|phone]

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { decodePng } from "./deliverables-chip-probe.mjs";
import { createHash } from "node:crypto";
import { cmd, hubRead, rows, seedDeliverables, seedTextDeliverable, uploadKept } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const out = resolve(process.argv.slice(2).find((a) => !a.startsWith("--")) ?? "shots/deliverables-v2-notes");
mkdirSync(out, { recursive: true });
const only = process.argv.find((a) => a.startsWith("--device="))?.slice("--device=".length);
const notes = [];
let failed = 0;
const wait = (ms = 500) => new Promise((r) => setTimeout(r, ms));

for (const [device, width, height] of [
  ["desktop", 1440, 900],
  ["tablet", 834, 1194],
  ["phone", 390, 844],
].filter(([d]) => !only || d === only)) {
  const app = await openApp({ width, height, hover: device === "desktop" });
  const touch = device !== "desktop";
  const step = async (what, fn) => {
    try {
      await fn();
    } catch (e) {
      failed++;
      notes.push(`FAIL ${device}: ${what}: ${String(e.message ?? e).slice(0, 300)}`);
    }
  };
  try {
    const world = seedDeliverables(app.hub);
    const { project, thread, deliverable, head, revs } = world;
    // Threads on the head: the member's note the agent replied to (open), and one the member resolved.
    const sentNote = (body) => {
      cmd(app.hub, "deliverable.note_add", { deliverable, revision: head, selector: { kind: "whole" }, body, send: false });
      const all = hubRead(app.hub, "deliverables.notes", { deliverable, limit: 50 }).notes ?? [];
      const id = all.find((n) => n.body === body)?.id;
      if (!id) throw new Error(`no note: ${body}`);
      cmd(app.hub, "deliverable.note_send_batch", { deliverable, notes: [id], thread });
      return id;
    };
    const replied = sentNote("Is the Maghreb line net of FX?");
    cmd(app.hub, "deliverable.note_update", { note: replied, reply: "Yes: it is net of FX at the October rate. I added a footnote in rev 3." }, thread);
    const resolved = sentNote("Round the totals to the nearest thousand.");
    cmd(app.hub, "deliverable.note_update", { note: resolved, reply: "Done in rev 2." }, thread);
    cmd(app.hub, "deliverable.note_update", { note: resolved, status: "resolved" });
    // Two notes left on rev 1 and carried onto rev 2, each answered: one whose cells moved, one whose place is gone. The
    // agent's own, sent as they are made: a member's batch wakes the thread, whose answers push its card out of view.
    const carried = (body, range, remap) => {
      cmd(app.hub, "deliverable.note_add", { deliverable, revision: revs[0], selector: { kind: "cells", sheet_name: "Summary", range }, body, send: true }, thread);
      const id = (hubRead(app.hub, "deliverables.notes", { deliverable, limit: 50 }).notes ?? []).find((n) => n.body === body)?.id;
      if (!id) throw new Error(`no note: ${body}`);
      cmd(app.hub, "deliverable.note_update", { note: id, remap: { revision: head, ...remap } }, thread);
      cmd(app.hub, "deliverable.note_update", { note: id, reply: "Carried onto rev 2." }, thread);
      return id;
    };
    const moved = carried("The total should foot to the board pack.", "B4:C4", { state: "mapped", selector: { kind: "cells", sheet_name: "Summary", range: "B5:C5" } });
    const lost = carried("Drop this row if it stays empty.", "A9:C9", { state: "orphaned" });
    notes.push(`${device}: seeded ${J({ deliverable, head, revs, replied, resolved, moved, lost, ask: world.ask })}`);
    // An ask and a notice pinned to V1 while the head is V2 (the owner's V1 -> V2 case): the bar's head button alone.
    const askTitle = `Approve rev 1 ${Date.now().toString(36)}`;
    cmd(app.hub, "ask.raise", { thread, title: askTitle, context: "The first cut, for sign-off.", parts: [{ id: "ok", kind: "approve", action: "Approve rev 1", does: "Sends rev 1 on.", where: "Q4 budget.xlsx", undo: "Ask for changes." }] }, thread);
    const askV1 = rows(app.hub, "ask").find((a) => a.title === askTitle)?.id ?? null;
    if (askV1) cmd(app.hub, "deliverable.pin", { ask: askV1, deliverables: [{ deliverable, revision: revs[0] }] });
    const noticeKey = `v1-${Date.now().toString(36)}`;
    const posted = cmd(app.hub, "notice.post", { text: "Rev 1 of the Q4 budget.", key: noticeKey, ...(project ? { project } : {}), thread }, thread);
    const noticeV1 = J(posted).match(/ntc_[0-9A-HJKMNP-TV-Z]{26}/)?.[0] ?? rows(app.hub, "notice").find((n) => n.key === noticeKey)?.id ?? null;
    if (noticeV1) cmd(app.hub, "deliverable.pin", { notice: noticeV1, deliverables: [{ deliverable, revision: revs[0] }] });
    // The same file as a file on the Studio machine, registered as a deliverable there, for Files' reader.
    let filesFile = null;
    try {
      if (world.node && world.filePath) {
        const reg = cmd(app.hub, "deliverable.register", { ...(project ? { project } : {}), thread, name: "Budget on Studio.xlsx", media_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", source: { kind: "node", node: world.node, path: world.filePath } }, thread);
        filesFile = J(reg).match(/del_[0-9A-HJKMNP-TV-Z]{26}/)?.[0] ?? null;
      }
    } catch (e) {
      notes.push(`${device}: Files deliverable not registered: ${String(e.message ?? e).slice(0, 200)}`);
    }
    /** A text file of its own thread, one revision, then V2 committed by its agent while it is shown (a live refresh). */
    const liveFile = (theme) => seedTextDeliverable(app.hub, { name: `Brief ${theme}.md`, mime: "text/markdown", text: "# Brief\n\nVersion one.\n", title: `Live V2 ${theme} ${Date.now().toString(36)}` });
    const commitText = (file, text, summary) => {
      const bytes = Buffer.from(text, "utf8");
      const headRev = hubRead(app.hub, "deliverables.get", { deliverable: file.deliverable }).deliverable?.head_revision;
      const att = uploadKept(app.hub, "brief.md", "text/markdown", bytes);
      cmd(app.hub, "deliverable.commit_revision", { deliverable: file.deliverable, content_ref: { kind: "attachment", attachment: att }, sha256: createHash("sha256").update(bytes).digest("hex"), byte_size: bytes.length, summary, ...(headRev ? { expect_head: headRev } : {}) }, file.thread);
    };

    const shot = async (scene, theme) => {
      await wait(700);
      await app.shot(join(out, `${device}-${theme}-${scene}.png`));
    };
    /**
     * The picture with the keyboard's focus in it, read off its own pixels: the focused button's fill against every quiet
     * button's at rest in view (the closest said), against what it stands on, and its words on it.
     */
    const focusShot = async (scene, theme) => {
      await shot(scene, theme);
      await step(`${theme}: ${scene} measured`, async () => {
        const seen = await app.run(`(() => {
          const v = document.querySelector('.dlv-notes-scroll').getBoundingClientRect();
          return { on: document.activeElement?.textContent.trim(), w: innerWidth, all: [...document.querySelectorAll('.dlv-note .dlv-link')].map((b) => {
            const r = b.getBoundingClientRect(), edge = parseFloat(getComputedStyle(b).borderLeftWidth) || 0, card = b.closest('form') ?? b.closest('.is-queued') ?? b.closest('.dlv-note'), c = card.getBoundingClientRect();
            return { word: b.textContent.trim(), card: b.closest('.dlv-note').querySelector('.dlv-num')?.textContent.trim(), sel: b.closest('.dlv-note').classList.contains('is-selected'), on: b === document.activeElement, l: r.left + edge, r: r.right - edge, t: r.top + edge, b: r.bottom - edge, under: c.left + 5, shown: r.top >= v.top + 8 && r.bottom <= v.bottom };
          }).filter((b) => b.shown) };
        })()`);
        const png = decodePng(readFileSync(join(out, `${device}-${theme}-${scene}.png`)));
        const k = png.w / seen.w;
        const lum = ([r, g, b]) => { const [x, y, z] = [r, g, b].map((v) => (v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4); return 0.2126 * x + 0.7152 * y + 0.0722 * z; };
        const at = (x, y) => lum(png.at(Math.round(x * k), Math.round(y * k)));
        const ratio = (a, b) => (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
        const fill = (b) => at(b.l + 4, (b.t + b.b) / 2);
        const on = seen.all.find((b) => b.on);
        if (!on) throw new Error(`no quiet button in view has the focus (${seen.on})`);
        const face = fill(on);
        let words = 1;
        for (let y = on.t + 4; y < on.b - 4; y += 1 / k) for (let x = on.l + 8; x < on.r - 8; x += 1 / k) words = Math.max(words, ratio(face, at(x, y)));
        const rests = seen.all.filter((b) => !b.on).map((b) => ({ to: `${b.word} on ${b.card}${b.sel ? " (selected)" : ""}`, ratio: ratio(face, fill(b)) })).sort((a, b) => a.ratio - b.ratio);
        notes.push(`${device}-${theme}-${scene}: ${on.word} on ${on.card}${on.sel ? " (selected)" : ""} focused; closest at rest ${rests[0] ? `${rests[0].to} ${rests[0].ratio.toFixed(2)}` : "none in view"}; on its ground ${ratio(face, at(on.under, (on.t + on.b) / 2)).toFixed(2)}; words ${words.toFixed(2)}; all ${rests.map((r) => `${r.to} ${r.ratio.toFixed(2)}`).join(", ")}`);
      });
    };
    /** The whole card in view: a phone's Notes sheet whole (at half the card falls under the fold), the card's top 8px
     * under the list's. */
    const frameCard = async (card, theme) => {
      if (device === "phone") {
        await app.run(`(() => { const s = document.querySelector('section.dlv'); if (s && s.dataset.sheet !== 'full') document.querySelector('.dlv-notes .dlv-sheet-handle')?.click(); return true; })()`);
        await app.until(`document.querySelector('section.dlv')?.dataset.sheet === 'full'`, 5_000).catch(() => notes.push(`${device}-${theme}: the Notes sheet did not go whole`));
        await wait(500);
      }
      const ok = await app.run(`(() => { const c = ${card}; const sc = c?.closest('.dlv-notes-scroll'); if (!c || !sc) return false; sc.scrollTop += c.getBoundingClientRect().top - sc.getBoundingClientRect().top - 8; const r = c.getBoundingClientRect(), v = sc.getBoundingClientRect(); return r.top >= v.top - 0.5 && r.bottom <= v.bottom + 0.5; })()`);
      if (!ok) notes.push(`${device}-${theme}: card not wholly in view (${card})`);
    };
    const key = async (name, vk, text) => {
      const e = { key: name, code: name, windowsVirtualKeyCode: vk };
      await app.send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", ...e, ...(text ? { text } : {}) });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...e });
    };
    /** The button `word` in `card`, reached as the keyboard leaves it: its field opened by Enter, closed by Escape. */
    const focusBack = async (card, word) => {
      const b = `[...${card}.querySelectorAll('.dlv-link')].find((b) => b.textContent.trim() === ${J(word)})`;
      await app.run(`(${b}.focus(), true)`);
      await key("Enter", 13, "\r");
      await app.until(`!!${card}.querySelector('textarea') && document.activeElement === ${card}.querySelector('textarea')`, 10_000);
      await key("Escape", 27);
      await app.until(`!${card}.querySelector('textarea') && document.activeElement === ${b} && ${b}.matches(':focus-visible')`, 10_000);
    };
    for (const [mode, theme] of [
      ["ink", "dark"],
      ["paper", "light"],
    ]) {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === '${mode}' && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp`, 30_000);
      if (touch) {
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }] });
      }
      if (device === "phone") await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: true });

      // 1. Expanded on the head (V2) with V3 proposed: the proposal pill beside `Rev 2 ▾` opens V3 in place.
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(deliverable)} } })`);
      await step(`${theme}: proposal pill`, async () => {
        await app.until(`!!document.querySelector('button.dlv-proposal-pill')`, 30_000);
      });
      await shot("expanded-v3-proposed-pill", theme);
      await step(`${theme}: the pill shows V3 in place`, async () => {
        await app.run(`document.querySelector('button.dlv-proposal-pill').click()`);
        await app.until(`/Proposed rev 3/.test(document.querySelector('.dlv-rev-word')?.textContent ?? '')`, 20_000);
      });
      await shot("expanded-v3-viewing-proposal", theme);

      // 2. An older revision in view: the head one tap away (`Edit Rev 2`).
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(deliverable)}, rev: "1" } })`);
      await step(`${theme}: head button`, async () => {
        await app.until(`/Rev 2/.test(document.querySelector('.dlv-head-btn')?.textContent ?? '')`, 20_000);
      });
      await shot("expanded-older-head-button", theme);

      // 3. Notes: an agent-replied thread, a queued reply inside its card, a resolved thread.
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(deliverable)}, note: ${J(replied)} } })`);
      await step(`${theme}: Agent replied token`, async () => {
        await app.until(`[...document.querySelectorAll('.dlv-note-status')].some((t) => t.textContent.includes('Agent replied'))`, 30_000);
      });
      // Notes that share a place read 1a, 1b (#36396 m11); the canvas's marker keeps the bare 1.
      await step(`${theme}: cards that share a place are lettered`, async () => {
        const said = await app.run(`[...document.querySelectorAll('.dlv-note-rows .dlv-num')].map((e) => e.textContent.trim())`);
        if (!said.includes("1a") || !said.includes("1b")) throw new Error(`the labels read ${J(said)}`);
      });
      await app.run(`(() => { document.querySelector('.dlv-notes-scroll').scrollTop = 0; return true; })()`);
      await shot("notes-shared-place", theme);
      if (!touch) {
        // The selected card's Reply under the pointer: its fill a step deeper than at rest (m3).
        await step(`${theme}: a primary pill deepens under the pointer`, async () => {
          const reply = `[...document.querySelectorAll('.dlv-note[data-note=${J(replied)}] .dlv-note-acts button')].find((b) => b.textContent.trim() === 'Reply')`;
          await app.run(`(${reply}.scrollIntoView({ block: 'center' }), true)`);
          await wait(200);
          const at = await app.run(`(() => { const r = ${reply}.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2, bg: getComputedStyle(${reply}).backgroundColor }; })()`);
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y });
          await app.until(`getComputedStyle(${reply}).backgroundColor !== ${J(at.bg)}`, 5_000);
          await shot("notes-primary-hover", theme);
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 4, y: 4 });
        });
      }
      await frameCard(`document.querySelector('.dlv-note[data-note=${J(moved)}]')`, theme);
      await shot("notes-badge-agent-replied", theme);
      // Scrolled half a card: what slips under the tabs fades, never cut mid-word against them.
      await app.run(`(() => { document.querySelector('.dlv-notes-scroll').scrollTop = 60; return true; })()`);
      await shot("notes-scrolled-under-tabs", theme);
      await step(`${theme}: Escape in a reply leaves the focus on Reply`, async () => {
        await focusBack(`document.querySelector('.dlv-note[data-note=${J(replied)}]')`, "Reply");
      });
      await frameCard(`document.querySelector('.dlv-note[data-note=${J(replied)}]')`, theme);
      await focusShot("notes-focus-reply", theme);
      // On to Resolve beside it, on the selected card: never the twin of the Reply at rest it leaves.
      await step(`${theme}: Tab from Reply goes to Resolve`, async () => {
        await key("Tab", 9);
        await app.until(`document.activeElement?.textContent.trim() === 'Resolve' && document.activeElement.closest('.dlv-note.is-selected')?.dataset.note === ${J(replied)}`, 5_000);
      });
      await frameCard(`document.querySelector('.dlv-note[data-note=${J(replied)}]')`, theme);
      await focusShot("notes-focus-resolve", theme);
      await step(`${theme}: queue a reply inside its card`, async () => {
        const card = `document.querySelector('.dlv-note[data-note=${J(replied)}]')`;
        await app.run(`[...${card}.querySelectorAll('.dlv-note-acts button')].find((b) => b.textContent.trim() === 'Reply').click()`);
        await app.until(`!!${card}.querySelector('textarea')`, 10_000);
        await app.run(`(() => { const t = ${card}.querySelector('textarea'); const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set; set.call(t, 'Thanks. Keep the footnote short (${theme}).'); t.dispatchEvent(new Event('input', { bubbles: true })); })()`);
      });
      // The reply being written in place: its field on the ground, Cancel and Reply at the row's end.
      await frameCard(`document.querySelector('.dlv-note[data-note=${J(replied)}]')`, theme);
      await shot("notes-reply-composer", theme);
      // Tab on through the composer to Cancel, the lit Reply beside it.
      await step(`${theme}: Tab from the field reaches Cancel`, async () => {
        const card = `document.querySelector('.dlv-note[data-note=${J(replied)}]')`;
        await app.run(`(${card}.querySelector('textarea').focus(), true)`);
        const there = `document.activeElement?.textContent.trim() === 'Cancel' && ${card}.contains(document.activeElement)`;
        for (let n = 0; n < 6 && !(await app.run(there)); n++) await key("Tab", 9);
        await app.until(`${there} && !${card}.querySelector('button[type=submit]').disabled`, 5_000);
      });
      await frameCard(`document.querySelector('.dlv-note[data-note=${J(replied)}]')`, theme);
      await focusShot("notes-focus-cancel", theme);
      await step(`${theme}: the reply waits in its card`, async () => {
        const card = `document.querySelector('.dlv-note[data-note=${J(replied)}]')`;
        await app.run(`[...${card}.querySelectorAll('button')].find((b) => b.type === 'submit').click()`);
        await app.until(`!!${card}.querySelector('.dlv-thread.is-queued')`, 10_000);
      });
      await frameCard(`document.querySelector('.dlv-note[data-note=${J(replied)}]')`, theme);
      await shot("notes-agent-replied-queued", theme);
      await step(`${theme}: Escape in a waiting reply leaves the focus on its Edit`, async () => {
        await focusBack(`document.querySelector('.dlv-note[data-note=${J(replied)}]')`, "Edit");
      });
      await frameCard(`document.querySelector('.dlv-note[data-note=${J(replied)}]')`, theme);
      await focusShot("notes-focus-queued-edit", theme);
      await step(`${theme}: resolved tab`, async () => {
        await app.run(`[...document.querySelectorAll('.dlv-seg [role=radio], .dlv-seg button')].find((b) => /^Resolved/.test(b.textContent.trim()))?.click()`);
        await app.until(`[...document.querySelectorAll('.dlv-note-status')].some((t) => /Resolved by /.test(t.textContent))`, 10_000);
      });
      await frameCard(`document.querySelector('.dlv-note-rows > .dlv-note')`, theme);
      await shot("notes-resolved", theme);
      // Drop the queued reply so the next theme starts clean.
      await app.run(`[...document.querySelectorAll('.dlv-seg [role=radio], .dlv-seg button')].find((b) => /^Open/.test(b.textContent.trim()))?.click()`);
      await wait(300);
      await app.run(`[...document.querySelectorAll('.dlv-thread.is-queued button')].find((b) => b.textContent.trim() === 'Remove')?.click()`);

      // 3b. A draft being edited (#36396 m4): the reply's own composer (the field on the ground, the mic, Cancel and the
      // primary Save at its end), every Edit a primary pill. Read afresh: the draft is written behind the surface's back.
      const draftBody = `Check the Q4 header (${theme}).`;
      cmd(app.hub, "deliverable.note_add", { deliverable, revision: head, selector: { kind: "whole" }, body: draftBody, send: false });
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
      await wait(500);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(deliverable)} } })`);
      // Found by its words until it is opened; then by its form (a field's words are its value, never its text).
      const draftCard = `[...document.querySelectorAll('.dlv-ready .dlv-note.is-draft')].find((c) => c.textContent.includes(${J(draftBody)}) || [...c.querySelectorAll('textarea')].some((t) => t.value === ${J(draftBody)}))`;
      await step(`${theme}: a draft's edit is the reply's composer`, async () => {
        // Gone to by its own address the file has Notes closed, unless the surface it had is still kept: opened here.
        await app.until(`!!document.querySelector('.dlv-page section.dlv .dlv-notes-btn')`, 30_000);
        await wait(500);
        await app.run(`(() => { const s = document.querySelector('.dlv-page section.dlv'); if (s.dataset.notes !== 'open') s.querySelector('.dlv-notes-btn').click(); return true; })()`);
        await app.until(`!!${draftCard}`, 30_000);
        await app.run(`[...${draftCard}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Edit').click()`);
        await app.until(`!!${draftCard}?.querySelector('form.dlv-compose textarea[aria-keyshortcuts]')`, 10_000);
      });
      await frameCard(draftCard, theme);
      await shot("notes-draft-edit", theme);
      await app.run(`(() => { const c = ${draftCard}; [...(c?.querySelectorAll('button') ?? [])].find((b) => b.textContent.trim() === 'Cancel')?.click(); return true; })()`);
      await wait(300);
      await step(`${theme}: Escape in a draft's edit leaves the focus on its Edit`, async () => {
        await focusBack(draftCard, "Edit");
      });
      await frameCard(draftCard, theme);
      await focusShot("notes-focus-draft-edit", theme);
      await app.run(`(() => { const c = ${draftCard}; [...(c?.querySelectorAll('button') ?? [])].find((b) => b.textContent.trim() === 'Discard')?.click(); return true; })()`);
      await wait(500);

      // 3c. The Side Panel's Notes, a sheet with a pointer: a card under it alone, then holding an open reply, then a waiting one.
      if (!touch) {
        const card = `document.querySelector('.dlv-note[data-note=${J(replied)}]')`;
        const panel = `${card}.closest('section.dlv')`;
        // The sheet whole first, so what the card holds is in view; then aimed again until the pointer is on the card
        // (a sheet that rises, or a list that settles, moves it from under where it was measured).
        const over = async (part = ".dlv-note-body") => {
          if (await app.run(`${panel}.dataset.sheet !== 'full'`)) await app.run(`(${panel}.querySelector('.dlv-notes .dlv-sheet-handle').click(), true)`);
          await app.until(`${panel}.dataset.sheet === 'full'`, 5_000);
          let at;
          for (let n = 0; n < 20; n++) {
            await wait(250);
            at = await app.run(`(() => { const c = ${card}, sc = c.closest('.dlv-notes-scroll'); sc.scrollTop += c.getBoundingClientRect().top - sc.getBoundingClientRect().top - 8; const r = c.querySelector(${J(part)}).getBoundingClientRect(); return { x: r.x + 8, y: r.y + r.height / 2 }; })()`);
            await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at });
            if (n > 2 && (await app.run(`${card}.matches(':hover') && !${card}.classList.contains('is-selected')`))) return;
          }
          throw new Error(`the pointer is not on an unselected card: ${await app.run(`(() => { const e = document.elementFromPoint(${at.x}, ${at.y}); return JSON.stringify({ at: ${J(at)}, on: e?.outerHTML.slice(0, 120), card: ${card}.className }); })()`)}`);
        };
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
        await step(`${theme}: Side Panel, a hovered card`, async () => {
          await app.until(`!!document.querySelector('.dlc .dlc-crop')`, 30_000);
          await app.run(`document.querySelector('.dlc .dlc-crop').click()`);
          await app.until(`!!document.querySelector('section.dlv .dlv-notes-btn')`, 30_000);
          await app.run(`(() => { const b = document.querySelector('section.dlv .dlv-notes-btn'); if (b.getAttribute('aria-pressed') !== 'true') b.click(); return true; })()`);
          await app.until(`!!${card}`, 15_000);
          await over(".dlv-place");
        });
        await shot("panel-hover-card", theme);
        await step(`${theme}: Side Panel, a hovered card with an open reply`, async () => {
          await app.run(`[...${card}.querySelectorAll('.dlv-note-acts button')].find((b) => b.textContent.trim() === 'Reply').click()`);
          await app.until(`!!${card}.querySelector('textarea')`, 10_000);
          await over();
        });
        await shot("panel-hover-reply-composer", theme);
        await step(`${theme}: Side Panel, a hovered card with a waiting reply`, async () => {
          await app.run(`(() => { const t = ${card}.querySelector('textarea'); Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, 'Thanks. Keep the footnote short.'); t.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
          const send = `[...${card}.querySelectorAll('button')].find((b) => b.type === 'submit')`;
          await app.until(`!${send}.disabled`, 5_000);
          await app.run(`(${send}.click(), true)`);
          await app.until(`!!${card}.querySelector('.dlv-thread.is-queued')`, 10_000);
          await over();
        });
        await shot("panel-hover-queued", theme);
        await app.run(`(() => { [...document.querySelectorAll('.dlv-thread.is-queued button')].find((b) => b.textContent.trim() === 'Remove')?.click(); return true; })()`);
        await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 4, y: 4 });
      }

      // 4. The ask's pin: V2 pinned, V3 waits: its proposal pill, once.
      if (world.ask) {
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(world.ask)} } })`);
        await step(`${theme}: ask pin proposal pill`, async () => {
          // V3 is a proposal: the pinned file's pill opens it (the ask's own row offers a newer committed head only).
          await app.until(`!!document.querySelector('.akpin button.dlv-proposal-pill')`, 30_000);
          if (await app.run(`!!document.querySelector('.akp-newer')`)) throw new Error("a second way to V3 beside the pill");
        });
        await shot("ask-pin-proposal-pill", theme);
      }

      // 5. The thread's card: its head says Proposed rev 3 and its crop shows that proposal.
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
      await step(`${theme}: card Proposed rev 3`, async () => {
        await app.until(`[...document.querySelectorAll('.dlc-rev')].some((t) => t.textContent.includes('Proposed rev 3'))`, 30_000);
        await app.run(`document.querySelector('.dlc')?.scrollIntoView({ block: 'center' })`);
      });
      await shot("thread-card-proposed", theme);

      // 6. An ask pinned to V1, the head at V2: the bar's `Edit Rev 2` / `Latest, Rev 2` alone, never a second row.
      if (askV1) {
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(askV1)} } })`);
        await step(`${theme}: ask pinned to V1, head V2`, async () => {
          await app.until(`!!document.querySelector('.akpin .dlv-head-btn')`, 30_000);
          if (await app.run(`!!document.querySelector('.akp-newer, .akp-view-rev')`)) throw new Error("a second way to the head beside the bar's");
        });
        await shot("ask-pin-v1-head-v2", theme);
      }

      // 7. A notice delivering V1, the head at V2: the same one head button.
      if (noticeV1) {
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", notice: ${J(noticeV1)} } })`);
        await step(`${theme}: notice pinned to V1, head V2`, async () => {
          await app.until(`!!document.querySelector('.akn-focus .dlv-head-btn, .akpin .dlv-head-btn')`, 30_000);
          if (await app.run(`!!document.querySelector('.akp-newer, .akp-view-rev')`)) throw new Error("a second way to the head beside the bar's");
        });
        await shot("notice-v1-head-v2", theme);
      }

      // 8. The overlay: `Rev N ▾` and the Notes rail.
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
      await step(`${theme}: overlay`, async () => {
        await app.run(`__pill.canvas.overlay({ target: { kind: "deliverable", id: ${J(deliverable)} } })`);
        await app.until(`!!document.querySelector('.dlo .dlv-rev-btn')`, 30_000);
      });
      await shot("overlay-rev-switcher", theme);
      for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await app.until(`!document.querySelector('.dlo')`, 10_000).catch(() => {});

      // 9. Files: the Studio machine's file, read as the deliverable it is registered as.
      if (filesFile) {
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "files", node: ${J(world.node)}, path: ${J(world.filePath)} } })`);
        await step(`${theme}: Files reader`, async () => {
          await app.until(`!!document.querySelector('section.dlv .dlv-title')`, 30_000);
        });
        await shot("files-reader", theme);
      }

      // 10. Live V2: a file's own thread, its card (beside it from 900px), and its agent commits V2 meanwhile.
      const live = liveFile(theme);
      await app.run(`__pill.go({ project: ${J(live.project)}, screen: { kind: "thread", id: ${J(live.thread)} } })`);
      await step(`${theme}: live V2 shown without a reload`, async () => {
        await app.until(`!!document.querySelector('.dlc .dlc-crop')`, 30_000);
        await app.run(`document.querySelector('.dlc .dlc-crop').click()`);
        await app.until(`!!document.querySelector('section.dlv .dlv-title')`, 30_000);
        commitText(live, "# Brief\n\nVersion two: the agent's V2.\n", "V2 from the agent");
        await app.until(`[...document.querySelectorAll('section.dlv')].some((s) => /Version two/.test(s.textContent ?? ''))`, 50_000);
        // Beside the thread (desktop): the card under it follows the panel at once, never on the list's next timed read.
        if (device === "desktop") await app.until(`[...document.querySelectorAll('.dlc-rev')].some((t) => /Rev 2/.test(t.textContent ?? ''))`, 8_000);
      });
      await shot("live-v2-refreshed", theme);
      if (device === "desktop") {
        await app.run(`__pill.go({ project: ${J(live.project)}, screen: { kind: "thread", id: ${J(live.thread)} } })`);
        await step(`${theme}: live V2 card`, async () => {
          await app.until(`[...document.querySelectorAll('.dlc-rev')].some((t) => /Rev 2/.test(t.textContent ?? ''))`, 50_000);
        });
        await shot("live-v2-card", theme);
      }
    }
  } catch (e) {
    failed++;
    notes.push(`FAIL ${device}: ${String(e.stack ?? e).slice(0, 600)}`);
  } finally {
    await app.close();
  }
}

writeFileSync(join(out, only ? `notes-${only}.txt` : "notes.txt"), `${notes.join("\n")}\n`);
console.log(notes.join("\n"));
process.exit(failed ? 1 : 0);
