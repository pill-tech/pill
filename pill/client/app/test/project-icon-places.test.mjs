// A project's capsule where a list or a line draws its mark, beyond Search (search-project-icon.test.mjs). A capsule is an
// empty span drawn by its background (ui.tsx, `ProjectIcon`), so a rule written for a letter or a picture can leave it on a
// grey tile, paint over its art, or give it no width. In the real app (the demo hub with capsules on, the built app, a
// headless Chrome), on a desktop (1440 by 900, a mouse), a tablet (834 by 1194, a finger) and a phone (390 by 844, a
// finger), Dark and Light:
//
//   new-pill, new-list       where a new thread starts: the pill, and its list open
//   inbox-pill, inbox-list   the Inbox's scope: the same two
//   history                  Inbox history's rows
//   open-on                  Settings, General, "Open on": its list
//   outcome, task            a task waiting on another project's task: its row, and opened
//
// In each, a capsule's art is loaded for the mode shown and drawn in full ink, on no tile of its own or its holder's, at the
// size a picture has there and level with it; the names of a list start on one edge.
//
//   CHROME=… node --test test/project-icon-places.test.mjs
//   CHROME=… PLACES_ICON_SHOTS=<folder> node --test test/project-icon-places.test.mjs   (and the pictures)

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { PHONE_MAX, openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";

process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "capsules,inbox_history" });
const SHOTS = process.env.PLACES_ICON_SHOTS ? resolve(process.env.PLACES_ICON_SHOTS) : null;
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
];

/** The marks `sel` finds: how each is drawn, on what, and where the words after it start. */
const read = (sel, words) => `(async () => {
  const at = (e) => { const r = e.getBoundingClientRect(); return { l: r.left, r: r.right, w: r.width, h: r.height, mid: (r.top + r.bottom) / 2 }; };
  const clear = (e) => getComputedStyle(e).backgroundColor === 'rgba(0, 0, 0, 0)';
  const out = [];
  for (const mark of document.querySelectorAll(${J(sel)})) {
    if (!mark.getClientRects().length) continue;
    const cap = mark.matches('.pic.cap'), holder = mark.parentElement, row = mark.closest(${J(words[0])}), name = row?.querySelector(${J(words[1])});
    const art = cap ? (/url\\("([^"]+)"\\)/.exec(getComputedStyle(mark).backgroundImage) ?? [])[1] ?? '' : '';
    let drawn = false;
    if (art) { const i = new Image(); i.src = art; drawn = await i.decode().then(() => i.naturalWidth > 0, () => false); }
    let ink = 1;
    for (let e = mark; e; e = e.parentElement) ink *= Number(getComputedStyle(e).opacity);
    out.push({ kind: cap ? 'capsule' : mark.matches('img') ? 'picture' : mark.matches('.ltr') ? 'letter' : 'glyph', name: name?.textContent.trim() ?? '', art, drawn, ink, bare: clear(mark) && (holder.children.length > 1 || clear(holder)), mark: at(mark), nameAt: name ? at(name) : null });
  }
  return { mode: document.documentElement.dataset.mode, marks: out };
})()`;

test("a project's capsule is drawn whole, bare and in line in every list that shows it", { timeout: 900_000 }, async (t) => {
  if (SHOTS) mkdirSync(SHOTS, { recursive: true });
  const missed = [];
  const notes = [];
  const check = (ok, what) => void (ok || missed.push(what));

  for (const [view, width, height, finger] of VIEWS) {
    const app = await openApp({ width, height, hover: !finger, signal: t.signal });
    const { hub } = app;
    try {
      if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const media = finger ? ["none", "coarse"] : ["hover", "fine"];
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: media[0] }, { name: "pointer", value: media[1] }, { name: "any-hover", value: media[0] }, { name: "any-pointer", value: media[1] }] });
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: width <= PHONE_MAX });

      // Harbor launch and Field notes with capsules, beside Cobalt's picture, Security report's glyph, Platform backlog's letter.
      const named = (name) => rows(hub, "project").find((p) => p.name === name).id;
      const [cobalt, harbor, report, field] = ["Cobalt", "Harbor launch", "Security report", "Field notes"].map(named);
      cmd(hub, "project.set_icon", { project: harbor, icon: { kind: "glyph", glyph: "capsule_butter" } });
      cmd(hub, "project.set_icon", { project: field, icon: { kind: "glyph", glyph: "capsule_ink" } });
      // An ask of each for the history, answered.
      for (const [project, title] of [[cobalt, "Pick the demo day"], [harbor, "Order the launch posters"], [report, "Name the auditor"], [field, "Choose the interview room"]]) {
        const thread = rows(hub, "thread").find((t) => t.project === project).id;
        cmd(hub, "ask.raise", { thread, title, context: "It is the last one open.", blocking: false, parts: [{ id: "p", kind: "text", question: "Which one?" }] }, thread);
        cmd(hub, "ask.answer", { ask: rows(hub, "ask").find((a) => a.title === title).id, part: "p", value: { kind: "text", text: "The first" }, note: "", through: "web" });
      }
      // Platform backlog's tasks, each waiting on a task of one of the others.
      const backlog = named("Platform backlog");
      cmd(hub, "outcome.create", { project: backlog, title: "Every launch audited" });
      const outcome = rows(hub, "outcome").find((o) => o.title === "Every launch audited").id;
      const file = (project, title, more) => cmd(hub, "item.file", { project, title, closes_on: { kind: "manual" }, waits_on: [], ...more });
      for (const [project, first, then] of [[cobalt, "Companion app approved", "Audit the companion app"], [harbor, "Launch page approved", "Audit the launch page"], [report, "Findings signed off", "Audit the findings"], [field, "Interviews summed up", "Audit the interviews"]]) {
        file(project, first);
        file(backlog, then, { outcome, waits_on: [{ on: { kind: "item", item: rows(hub, "item").find((i) => i.title === first).id } }] });
      }

      const press = async (expression) => {
        const p = await app.run(`(() => { const r = ${expression}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
        if (finger) {
          await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [p] });
          await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
        } else for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...p, button: "left", clickCount: 1 });
      };
      const escape = async () => {
        for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
        await wait(400);
      };
      const goTo = async (place, ready) => {
        await app.run(`(__pill.go(${J(place)}), true)`);
        await app.until(ready, 15_000);
        await wait(500);
      };

      for (const mode of ["ink", "paper"]) {
        const dark = mode === "ink" ? "dark" : "light";
        await app.run(`(localStorage.setItem('pill.theme', ${J(dark)}), true)`);
        await app.send("Page.navigate", { url: "about:blank" });
        await wait(150);
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && document.documentElement.hasAttribute('data-capsule') && !!document.querySelector('.scr')`, 45_000);
        await app.run(`document.fonts.ready.then(() => true)`);

        /** `size`: the marks' own; `gap`: from the mark to its words, where one is held; `kinds`: what must be there. */
        const look = async (scene, sel, words, { size, gap = null, kinds = ["capsule"], edge = true }) => {
          const shot = `${scene}-${view}-${dark}`;
          if (SHOTS) await app.shot(join(SHOTS, `${shot}.png`));
          const m = await app.run(read(sel, words));
          notes.push({ shot, ...m });
          check(m.mode === mode, `${shot}: drawn in ${m.mode}`);
          for (const kind of kinds) check(m.marks.some((k) => k.kind === kind), `${shot}: no ${kind} (${J(m.marks.map((k) => [k.kind, k.name]))})`);
          const start = m.marks[0]?.nameAt?.l;
          for (const k of m.marks) {
            const says = `${shot}: ${k.kind} of "${k.name}"`;
            if (edge) check(k.nameAt && Math.abs(k.nameAt.l - start) <= 0.5, `${says}: the name starts at ${k.nameAt?.l}, not ${start}`);
            if (gap !== null) check(k.nameAt && Math.abs(k.nameAt.l - k.mark.r - gap) <= 0.5, `${says}: ${k.nameAt?.l - k.mark.r}px before its words, not ${gap}`);
            if (k.kind === "glyph") continue;
            check(Math.abs(k.mark.w - size) <= 0.5 && Math.abs(k.mark.h - size) <= 0.5, `${says} is ${k.mark.w} by ${k.mark.h}, not ${size}`);
            check(k.ink === 1, `${says} is drawn at ${k.ink}, not in full`);
            if (k.kind !== "capsule") continue;
            check(k.drawn && k.art.includes(`-${dark}`), `${says}: its art is not the ${dark} one, loaded (${k.art})`);
            check(k.bare, `${says} stands on a tile`);
          }
        };
        const scene = async (what, run) => {
          try {
            await run();
          } catch (e) {
            missed.push(`${what}-${view}-${dark}: ${String(e.stack ?? e).slice(0, 400)}`);
          }
          await escape().catch(() => {});
        };
        const mixed = ["capsule", "picture", "letter", "glyph"];
        const pill = { desktop: 18, tablet: 22, phone: 20 }[view];
        // New thread's, on a phone, is words of the head's 20px state line: its mark is the size that line's marks are.
        const start = view === "phone" ? 16 : pill;
        const tile = { desktop: 20, tablet: 24, phone: 28 }[view];

        await scene("new", async () => {
          await goTo({ project: harbor, screen: { kind: "new" } }, `!!document.querySelector('.th.fresh .ntp-pill .pic.cap')`);
          await look("new-pill", ".th.fresh .ntp-pill .ntp-pic", [".ntp-pill", ".ntp-pn"], { size: start });
          await press(`document.querySelector('.th.fresh .ntp-pill')`);
          await app.until(`!!document.querySelector('.ntp .ntp-o')`, 10_000);
          await wait(500);
          await look("new-list", ".ntp .ntp-pic", [".ntp-o", ".ntp-n"], { size: tile, kinds: mixed });
        });
        await scene("inbox", async () => {
          await goTo({ project: harbor, screen: { kind: "needs" } }, `!!document.querySelector('.isp-pill .pic.cap')`);
          await look("inbox-pill", ".isp-pill .ntp-pic", [".ntp-pill", ".ntp-pn"], { size: pill });
          await press(`document.querySelector('.isp-pill')`);
          await app.until(`!!document.querySelector('.isp .ntp-o')`, 10_000);
          await wait(500);
          await look("inbox-list", ".isp .ntp-pic", [".ntp-o", ".ntp-n"], { size: tile, kinds: mixed });
        });
        await scene("history", async () => {
          await goTo({ project: null, screen: { kind: "needs", history: true } }, `document.querySelectorAll('.ih .ih-row .pic.cap').length >= 2`);
          await look("history", ".ih .ih-mark .akp-i", [".ih-row", width <= PHONE_MAX ? ".ih-who" : ".ih-title"], { size: 16, kinds: ["capsule", "picture"] });
        });
        await scene("open-on", async () => {
          const row = `[...document.querySelectorAll('.us-page button')].find((b) => b.querySelector('.oo-lead'))`;
          await goTo({ project: null, screen: { kind: "settings-page", area: "general" } }, `!!${row}`);
          await app.run(`(${row}.scrollIntoView({ block: 'center' }), true)`);
          await wait(200);
          await press(row);
          await app.until(`!!document.querySelector('.oo-menu .oo-lead .pic.cap')`, 10_000);
          await wait(400);
          await look("open-on", ".oo-menu .oo-lead > :is(.pic, .oo-pic)", [".oo-i", ".u-menu-l"], { size: 18, kinds: mixed });
        });
        await scene("outcome", async () => {
          await goTo({ project: backlog, screen: { kind: "outcome", id: outcome } }, `!!document.querySelector('.main .gp .fw')`);
          // The lanes, then the groups inside Waiting.
          await app.run(`(async () => { for (const q of ['.main .gp .fw[aria-expanded=false]', '.main .wg .fold[aria-expanded=false]']) { for (const b of document.querySelectorAll(q)) b.click(); await new Promise((r) => setTimeout(r, 150)); } return true; })()`);
          await app.until(`document.querySelectorAll('.xpj > :is(.pic, .ic)').length >= 4`, 10_000);
          await app.run(`(document.querySelector('.xpj').scrollIntoView({ block: 'center' }), true)`);
          await wait(400);
          await look("outcome", ".xpj > :is(.pic, .ic)", [".xpj", ":scope > span:not(.pic)"], { size: 16, gap: 6, kinds: ["capsule", "picture", "glyph"] });
          for (const k of notes.at(-1).marks) check(Math.abs(k.mark.mid - k.nameAt.mid) <= 2 || k.nameAt.h > 24, `outcome-${view}-${dark}: ${k.kind} sits ${k.mark.mid - k.nameAt.mid}px off its words`);
          // One of them opened: the task it waits on, a line of its own.
          await app.run(`([...document.querySelectorAll('.main .ar')].find((r) => r.textContent.includes('Audit the launch page')).click(), true)`);
          await app.until(`!!document.querySelector('.itm .xpl > .pic.cap')`, 10_000);
          await wait(500);
          await look("task", ".itm .xpl > .pic", [".xpl", ":scope > span:not(.pic)"], { size: 16, gap: 6, edge: false });
        });
      }
    } catch (e) {
      missed.push(`${view}: ${String(e.stack ?? e).slice(0, 400)}`);
    } finally {
      await app.close();
    }
  }

  if (SHOTS) writeFileSync(join(SHOTS, "notes.json"), J({ missed, notes }, null, 2));
  assert.deepEqual(missed, [], `missed:\n${missed.join("\n")}`);
});
