// New discussion as one composition in the middle of the pane (design/new-start.css): what must not break it, and what it
// must give way to. A value shown once (a join command) is on screen while it is held, never a hidden stop for Tab; the
// sync's words and the live sessions' pill stand at the pane's end corner and leave the title centred,
// left to right and right to left, in a short window too, whose title is at its foot; and a short window with chips on
// the draft keeps the title in the pane.
// The real app on a hub: windows with a mouse, tablets and a phone under a finger. `CALM_SHOTS=<folder>` keeps pictures.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const SHOTS = process.env.CALM_SHOTS ?? "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const NEW = `!!document.querySelector('.app>.th.fresh>.cmp .comp')`;
const CALM = `!!document.querySelector('.app>.th.fresh[data-calm]')`;
const JOIN = "pill-node join https://hub.example/once#5ecret";
const frames = `new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`;

async function foldSidebar(app) {
  for (const mod of [{ metaKey: true }, { ctrlKey: true }]) {
    if (await app.run(`document.querySelector('.scr.app').classList.contains('sb-off')`)) return;
    await app.run(`(document.activeElement?.blur?.(), window.dispatchEvent(new KeyboardEvent('keydown', { key: '\\\\', code: 'Backslash', bubbles: true, ...${J(mod)} })), true)`);
    await new Promise((r) => setTimeout(r, 350));
  }
  assert.ok(await app.run(`document.querySelector('.scr.app').classList.contains('sb-off')`), "the sidebar did not fold");
}

for (const [name, width, height, finger] of [["desktop", 1440, 900, false], ["iPad", 1194, 834, true]]) {
  test(`${name}: New discussion shows a value held once, and keeps its title centred beside the sync's words and the sessions' pill`, { timeout: 240_000 }, async (t) => {
    const app = await openApp({ width, height, hover: !finger, signal: t.signal });
    try {
      if (finger) {
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "any-hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-pointer", value: "coarse" }] });
      }
      await app.until(`__pill.the().status.caughtUp`, 30_000);
      const project = app.world.projects[0];
      const thread = rows(app.hub, "thread").find((t) => t.project === project && t.state !== "archived").id;
      const goNew = async () => {
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
        await app.until(NEW, 15_000);
      };

      // ---- a value shown once
      const TITLE = "Add the studio machine";
      cmd(app.hub, "ask.raise", { thread, title: TITLE, context: "The studio machine is ready to join.", parts: [{ id: "ok", kind: "approve", action: "Add the machine", does: "Makes its join command.", where: "Machines", undo: "Remove the machine." }] });
      const ask = rows(app.hub, "ask").find((a) => a.title === TITLE).id;
      // The yes is answered here as the hub answers one that made a join command; it never reaches the hub.
      await app.run(`(() => {
        const c = __pill.the(), send = c.send.bind(c);
        c.send = (n, a, o) => (/^ask\\.answer/.test(n) ? { id: c.newId('cmd_'), answer: Promise.resolve({ ok: true, output: { kind: 'enrollment', what: 'node', enrollment: 'enr_1', join: ${J(JOIN)} } }) } : send(n, a, o));
        return true;
      })()`);
      await goNew();
      await app.until(CALM, 5_000);
      await app.run(`__pill.go({ project: null, screen: { kind: "needs", ask: ${J(ask)} } })`);
      const approve = `[...document.querySelectorAll('.main.akv .akb .acts > button')].find((b) => b.textContent.trim() === 'Approve')`;
      await app.until(`!!${approve}`, 20_000);
      await app.run(`(${approve}.click(), true)`);
      await new Promise((r) => setTimeout(r, 300));
      await goNew();
      await app.until(`!!document.querySelector('.th.fresh .once')`, 5_000);
      // The answer's own toast (Undo) stands in the window's corner for its few seconds, as on every screen: put away, so
      // that what is asked below is whether anything of this screen's covers the value.
      await app.run(`__pill.toasts.dismissAll().then(() => true)`);
      await app.until(`!document.querySelector('.u-toasts .u-toast-item')`, 5_000);
      const held = await app.run(`${frames}.then(() => {
        const box = (e) => { const r = e.getBoundingClientRect(); return { top: r.top, bottom: r.bottom, left: r.left, right: r.right }; };
        const once = document.querySelector('.th.fresh .once');
        const seen = (e) => { const r = e.getBoundingClientRect(); const at = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return at && (e === at || e.contains(at)) ? '' : \`\${e.getAttribute('aria-label') ?? e.textContent} under \${at?.tagName}.\${at?.getAttribute('class')}\`; };
        return { calm: ${CALM}, says: once.textContent, once: box(once), msgs: box(once.closest('.msgs')), buttons: [...once.querySelectorAll('button')].map(seen) };
      })`);
      if (SHOTS) await app.shot(join(SHOTS, `${name}-once.png`));
      assert.equal(held.calm, false, `not the bare composition ${J(held)}`);
      assert.ok(held.says.includes(JOIN), J(held));
      assert.ok(held.once.bottom - held.once.top > 40 && held.once.top >= held.msgs.top - 1 && held.once.bottom <= held.msgs.bottom + 1, `whole on screen ${J(held)}`);
      assert.ok(held.buttons.length >= 2 && held.buttons.every((b) => b === ""), `Copy and Done under the pointer, never hidden stops ${J(held)}`);
      await app.run(`(document.querySelector('.th.fresh .once .once-h .ib').click(), true)`);
      await app.until(`!document.querySelector('.th.fresh .once') && ${CALM}`, 5_000);

      // ---- the sync's words and the sessions' pill
      await foldSidebar(app);
      const at = () => app.run(`${frames}.then(() => {
        const box = (e) => { if (!e || !e.getClientRects().length) return null; const r = e.getBoundingClientRect(); return { top: r.top, bottom: r.bottom, left: r.left, right: r.right }; };
        const th = document.querySelector('.app>.th.fresh');
        return { pane: box(th), title: box(th.querySelector('.nt-who')), words: box(th.querySelector('.thh>.sy-st')), pill: box(th.querySelector('.thh .scp')), trail: box(th.querySelector('.thh>.u-cr')) };
      })`);
      const apart = (a, b) => !a || !b || a.right <= b.left + 0.5 || b.right <= a.left + 0.5 || a.bottom <= b.top + 0.5 || b.bottom <= a.top + 0.5;
      const sync = (p) => app.run(`window.__pill.showSync(${J(p)}).then(() => true)`);
      const SYNCING = { phase: "history", initial: false, rows: 6512, totalRows: 10175 };
      for (const dir of ["ltr", "rtl"]) {
        await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
        for (const [what, words, pill] of [["settled", false, false], ["syncing", true, false], ["a session", false, true], ["both", true, true]]) {
          const where = `${name} ${dir} ${what}`;
          await sync(words ? SYNCING : null);
          await app.run(pill ? `__pill.sessions.fixture("ios", { thread: ${J(thread)}, other: ${J(thread)}, frames: 4 }).then(() => true)` : `__pill.sessions.clear().then(() => true)`);
          await app.until(`(!!document.querySelector('.th.fresh>.thh>.sy-st:not([hidden])')) === ${words} && (!!document.querySelector('.th.fresh>.thh .scp')) === ${pill}`, 10_000).catch(async () => assert.fail(`${where}: ${J(await at())}`));
          await new Promise((r) => setTimeout(r, 400));
          const m = await at();
          if (SHOTS) await app.shot(join(SHOTS, `${name}-${dir}-${what.replace(" ", "-")}.png`));
          assert.ok(Math.abs((m.title.left + m.title.right) / 2 - (m.pane.left + m.pane.right) / 2) <= 1.5, `${where}: the title centred ${J(m)}`);
          for (const [k, b] of [["words", m.words], ["pill", m.pill]]) {
            if (!b) continue;
            const end = dir === "rtl" ? b.left - m.pane.left : m.pane.right - b.right;
            assert.ok(end >= 8 && end <= 24, `${where}: the ${k} at the pane's end ${J(m)}`);
            assert.ok(b.top >= m.pane.top && b.bottom <= m.pane.top + 110, `${where}: the ${k} at the pane's top ${J(m)}`);
            assert.ok(apart(b, m.title), `${where}: the ${k} over nothing ${J(m)}`);
          }
          // The sidebar folded: what it stands under, at the pane's start on its top line, over nothing.
          assert.ok(m.trail, `${where}: its trail ${J(m)}`);
          const start = dir === "rtl" ? m.pane.right - m.trail.right : m.trail.left - m.pane.left;
          assert.ok(start >= 8 && start <= 24 && m.trail.top >= m.pane.top && m.trail.bottom <= m.pane.top + 60, `${where}: the trail in the pane's corner ${J(m)}`);
          for (const b of [m.title, m.words, m.pill]) assert.ok(apart(m.trail, b), `${where}: the trail over nothing ${J(m)}`);
          assert.ok(apart(m.words, m.pill), `${where}: the words clear of the pill ${J(m)}`);
        }
      }
      await app.run(`(document.documentElement.removeAttribute('dir'), true)`);
      await sync(null);
      await app.run(`__pill.sessions.clear().then(() => true)`);

      // ---- a short window, chips on a long draft
      if (!finger) {
        const some = rows(app.hub, "thread").filter((t) => t.state !== "archived").slice(0, 12);
        assert.ok(some.length >= 6, "threads to refer to");
        for (const t of some) await app.run(`__pill.drafts.ref(${J(`new:${project}`)}, { kind: 'thread', id: ${J(t.id)}, title: ${J(`${t.title || "A thread"} and what it came to in the end`)} })`);
        await app.send("Emulation.setDeviceMetricsOverride", { width: 1000, height: 330, deviceScaleFactor: 0, mobile: false });
        await app.until(`${CALM} && !!document.querySelector('.th.fresh>.cmp>.acs')`, 10_000);
        await app.run(`(() => { const t = document.querySelector('#msg'); t.focus(); t.value = Array(12).fill('A line of the draft').join('\\n'); t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
        await new Promise((r) => setTimeout(r, 400));
        const m = await app.run(`(() => { const y = (s) => { const r = document.querySelector(s).getBoundingClientRect(); return [r.top, r.bottom]; }; return { pane: y('.app>.th.fresh'), title: y('#nt-t'), strip: y('.th.fresh>.cmp>.acs'), box: y('.th.fresh>.cmp .comp') }; })()`);
        if (SHOTS) await app.shot(join(SHOTS, `${name}-short-chips.png`));
        assert.ok(m.title[0] >= m.pane[0] - 0.5, `the title in the pane ${J(m)}`);
        assert.ok(m.box[1] <= m.pane[1] + 0.5, `the box in the pane ${J(m)}`);
        assert.ok(m.strip[1] - m.strip[0] >= 32, `the chips keep a row ${J(m)}`);
      }
    } finally {
      await app.close();
    }
  });
}

// A short window (or an Android tablet's, which its keyboard makes short) stands the title at the pane's foot: the sync's words and the sessions'
// pill keep the pane's top corner, found by the pane and not by that title, as the window is made short and tall again.
// A phone has no pill on this screen, and keeps its words.
for (const [name, width, tall, height, finger] of [["short", 1000, 900, 480, false], ["short and narrow", 700, 900, 400, false], ["tablet, keys up", 1194, 834, 420, true], ["phone", 390, 844, 420, true]]) {
  const phone = name === "phone";
  test(`${name}: New discussion keeps the sync's words ${phone ? "in the pane's top corner, and shows no sessions' pill" : "and the sessions' pill in the pane's top corner"}, left to right and right to left`, { timeout: 240_000 }, async (t) => {
    const app = await openApp({ width, height: tall, hover: !finger, signal: t.signal });
    try {
      if (finger) {
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "any-hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-pointer", value: "coarse" }] });
      }
      await app.until(`__pill.the().status.caughtUp`, 30_000);
      const project = app.world.projects[0];
      const thread = rows(app.hub, "thread").find((t) => t.project === project && t.state !== "archived").id;
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
      await app.until(`${NEW} && ${CALM}`, 15_000);
      if (!phone) await foldSidebar(app);
      const at = () => app.run(`${frames}.then(() => {
        const box = (e) => { if (!e || !e.getClientRects().length) return null; const r = e.getBoundingClientRect(); return { top: r.top, bottom: r.bottom, left: r.left, right: r.right }; };
        const th = document.querySelector('.app>.th.fresh');
        const press = th.querySelector('.thh .scp-b'), r = press?.getBoundingClientRect();
        const hit = r ? document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2) : null;
        return { high: innerHeight, pane: box(th), title: box(th.querySelector('.nt-who')), comp: box(th.querySelector('.cmp .comp')), words: box(th.querySelector('.thh>.sy-st:not([hidden])')), pill: box(th.querySelector('.thh .scp')), trail: box(th.querySelector('.thh>.u-cr')), pressed: !!hit && press.contains(hit) };
      })`);
      const apart = (a, b) => !a || !b || a.right <= b.left + 0.5 || b.right <= a.left + 0.5 || a.bottom <= b.top + 0.5 || b.bottom <= a.top + 0.5;
      for (const dir of ["ltr", "rtl"]) {
        await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
        for (const [what, words, pill] of [["syncing", true, false], ["a session", false, true], ["both", true, true]]) {
          await app.run(`window.__pill.showSync(${words ? J({ phase: "history", initial: false, rows: 6512, totalRows: 10175 }) : "null"}).then(() => true)`);
          await app.run(pill ? `__pill.sessions.fixture("ios", { thread: ${J(thread)}, other: ${J(thread)}, frames: 4 }).then(() => true)` : `__pill.sessions.clear().then(() => true)`);
          for (const high of [tall, height, tall]) {
            await app.send("Emulation.setDeviceMetricsOverride", { width, height: high, screenWidth: width, screenHeight: tall, deviceScaleFactor: 0, mobile: phone });
            // The screen stays as tall as it was: it, and not the window, says whether a finger's is a phone (route.ts).
            await app.until(`innerHeight === ${high} && screen.height === ${tall}`, 5_000);
            await new Promise((r) => setTimeout(r, 1000));
            const m = await at();
            if (SHOTS) await app.shot(join(SHOTS, `${name.replace(/\W+/g, "-")}-${dir}-${high}-${what.replace(" ", "-")}.png`));
            const say = `${name} ${dir} at ${high}, ${what} ${J(m)}`;
            assert.deepEqual([!!m.words, !!m.pill], [words, pill && !phone], `what is said ${say}`);
            // A phone keeps its own header: only the composition's title is centred.
            if (!phone) assert.ok(Math.abs((m.title.left + m.title.right) / 2 - (m.pane.left + m.pane.right) / 2) <= 1.5, `the title centred ${say}`);
            for (const k of ["words", "pill"]) {
              if (!m[k]) continue;
              const end = dir === "rtl" ? m[k].left - m.pane.left : m.pane.right - m[k].right;
              assert.ok(end >= 8 && end <= 24 && m[k].top >= m.pane.top && m[k].bottom <= m.pane.top + 110, `the ${k} in the pane's top corner ${say}`);
              for (const o of ["title", "comp", "trail"]) assert.ok(apart(m[k], m[o]), `the ${k} clear of the ${o} ${say}`);
            }
            assert.ok(apart(m.words, m.pill), `the words clear of the pill ${say}`);
            if (m.pill) assert.ok(m.pressed, `the pill under the pointer ${say}`);
          }
        }
      }
    } finally {
      await app.close();
    }
  });
}

// Offline, the bar is the pane's top row and a toast that stays stands under it: neither ever between the title and the
// box, nor on them; and the composition stays where it stood. A tablet its keyboard makes short (`tall`: its screen, as
// tall as it was) has the least room for it: a finger's bar and pill are the tallest, and the title is at the pane's foot.
for (const [name, width, height, finger, tall = height] of [["desktop", 1440, 900, false], ["laptop", 1280, 720, false], ["short", 1000, 480, false], ["iPad", 1194, 834, true], ["iPad upright", 834, 1194, true], ["tablet, keys up", 1194, 420, true, 834]]) {
  test(`${name}: offline, New discussion keeps its title over its box, the bar at the pane's top, a toast that stays clear of both`, { timeout: 180_000 }, async (t) => {
    const app = await openApp({ width, height: tall, hover: !finger, signal: t.signal });
    try {
      if (finger) {
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "any-hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-pointer", value: "coarse" }] });
      }
      await app.until(`__pill.the().status.caughtUp`, 30_000);
      const thread = rows(app.hub, "thread").find((t) => t.project === app.world.projects[0] && t.state !== "archived").id;
      await app.run(`__pill.go({ project: ${J(app.world.projects[0])}, screen: { kind: "new" } })`);
      await app.until(`${NEW} && ${CALM}`, 15_000);
      if (tall !== height) {
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, screenWidth: width, screenHeight: tall, deviceScaleFactor: 0, mobile: false });
        await app.until(`innerHeight === ${height} && screen.height === ${tall} && ${CALM}`, 5_000);
        await new Promise((r) => setTimeout(r, 1000));
      }
      const at = () => app.run(`${frames}.then(() => {
        const box = (e) => { if (!e || !e.getClientRects().length) return null; const r = e.getBoundingClientRect(); return { top: r.top, bottom: r.bottom, left: r.left, right: r.right }; };
        const th = document.querySelector('.app>.th.fresh');
        const again = th.querySelector('.sy-off:not([hidden]) .sy-offb');
        const r = again?.getBoundingClientRect();
        const hit = r ? document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2) : null;
        return { pane: box(th), title: box(th.querySelector('.nt-who')), comp: box(th.querySelector('.cmp .comp')), pill: box(th.querySelector('.thh .scp')), trail: box(th.querySelector('.thh>.u-cr')), bar: box(th.querySelector('.sy-off:not([hidden])')), toast: box(document.querySelector('.u-toast-item')), pressed: !!hit && again.contains(hit), look: again ? (() => { const bar = getComputedStyle(th.querySelector('.sy-off:not([hidden])')), b = getComputedStyle(again), words = th.querySelector('.sy-off:not([hidden]) .sy-offw').getBoundingClientRect(); return { round: [bar.borderBottomLeftRadius, bar.borderBottomRightRadius, bar.borderTopLeftRadius], rule: bar.borderBottomWidth, words: words.left - th.querySelector('.sy-off:not([hidden])').getBoundingClientRect().left, again: th.querySelector('.sy-off:not([hidden])').getBoundingClientRect().right - r.right, fills: [bar.backgroundColor, b.backgroundColor] }; })() : null };
      })`);
      const apart = (a, b) => !a || !b || a.right <= b.left + 0.5 || b.right <= a.left + 0.5 || a.bottom <= b.top + 0.5 || b.bottom <= a.top + 0.5;
      // The sidebar beside it; then folded, the sessions' pill in the pane's corner and the pane as wide as the window.
      for (const folded of [false, true]) {
        if (folded) {
          await foldSidebar(app);
          await app.run(`__pill.sessions.fixture("ios", { thread: ${J(thread)}, other: ${J(thread)}, frames: 4 }).then(() => true)`);
          await app.until(`!!document.querySelector('.th.fresh>.thh .scp')`, 10_000);
          await new Promise((r) => setTimeout(r, 400));
        }
        const on = await at();
        await app.run(`__pill.showSync({ phase: "offline", initial: false }).then(() => (__pill.showUpdate("9.9.9"), true))`);
        await app.until(`!!document.querySelector('.th.fresh>.sy-off:not([hidden])') && !!document.querySelector('.u-toast-stack[data-persistent="1"] .u-toast-item')`, 10_000);
        await new Promise((r) => setTimeout(r, 700));
        const m = await at();
        if (SHOTS) await app.shot(join(SHOTS, `${name.replace(/\W+/g, "-")}-offline${folded ? "-folded" : ""}.png`));
        const say = `${name}${folded ? ", folded" : ""} ${J({ on, m })}`;
        assert.ok(Math.abs(m.bar.top - m.pane.top) <= 0.5 && Math.abs(m.bar.left - m.comp.left) <= 1.5 && Math.abs(m.bar.right - m.comp.right) <= 1.5, `the bar at the pane's top, on the reading rail ${say}`);
        assert.ok(m.pressed, `Try again under the pointer ${say}`);
        assert.deepEqual([m.look.round, m.look.rule], [["16px", "16px", "0px"], "0px"], `the bar hangs from the edge, its foot round and no rule under it ${say}`);
        assert.ok(Math.abs(m.look.words - 16) <= 0.5 && Math.abs(m.look.again - 8) <= 0.5, `its words and its button in from its ends ${say}`);
        assert.notEqual(m.look.fills[0], m.look.fills[1], `Try again reads as a button ${say}`);
        assert.ok(m.title.bottom <= m.comp.top + 0.5 && m.comp.top - m.title.bottom <= 40, `the title right over the box ${say}`);
        assert.ok(m.title.top >= m.bar.bottom - 0.5 && m.comp.bottom <= m.pane.bottom + 0.5, `the composition under the bar, in the pane ${say}`);
        for (const k of ["title", "comp"]) assert.ok(Math.abs(m[k].top - on[k].top) <= 1.5, `the ${k} where it stood ${say}`);
        if (folded) assert.ok(m.trail, `its trail, the sidebar folded ${say}`);
        for (const k of ["pill", "trail"]) assert.ok(apart(m[k], m.bar) && apart(m[k], m.title), `the ${k} clear ${say}`);
        for (const k of ["bar", "title", "comp", "pill"]) assert.ok(apart(m.toast, m[k]), `the toast clear of the ${k} ${say}`);
        if (m.pill) {
          // The session over while offline: the toast goes up under the bar. Another begun: down again, clear of its pill.
          await app.run(`__pill.sessions.clear().then(() => true)`);
          await app.until(`!document.querySelector('.th.fresh>.thh .scp')`, 5_000);
          await new Promise((r) => setTimeout(r, 700));
          const none = await at();
          assert.ok(none.toast.top < m.toast.top - 1 && apart(none.toast, none.bar), `no pill, the toast under the bar ${J({ m, none })}`);
          await app.run(`__pill.sessions.fixture("ios", { thread: ${J(thread)}, other: ${J(thread)}, frames: 4 }).then(() => true)`);
          await app.until(`!!document.querySelector('.th.fresh>.thh .scp')`, 10_000);
          await new Promise((r) => setTimeout(r, 700));
          const again = await at();
          assert.ok(apart(again.toast, again.pill) && Math.abs(again.toast.top - m.toast.top) <= 1.5, `a pill come while offline, the toast clear of it ${J({ m, again })}`);
        }
        await app.run(`__pill.showSync(null).then(() => true)`);
        await app.until(`!document.querySelector('.th.fresh>.sy-off:not([hidden])')`, 5_000);
        const back = await at();
        assert.equal(!!m.pill, folded, say);
        for (const k of ["title", "comp", ...(m.pill ? ["pill"] : [])]) assert.ok(Math.abs(back[k].top - on[k].top) <= 1.5, `the ${k} back where it was ${J({ on, back })}`);
        assert.ok(apart(back.toast, back.comp) && apart(back.toast, back.title) && apart(back.toast, back.pill), `online too, the toast clear of the composition and the pill ${name} ${J(back)}`);
        await app.run(`(__pill.showUpdate(null), __pill.toasts.dismissAll().then(() => true))`);
        await app.until(`!document.querySelector('.u-toasts .u-toast-item')`, 5_000);
      }
      // An ordinary thread's pill is in its header, over the bar: the toast stays right under the bar.
      await app.run(`__pill.go({ project: ${J(app.world.projects[0])}, screen: { kind: "thread", id: ${J(thread)} } })`);
      await app.until(`!!document.querySelector('.app>.th:not(.fresh) .cmp .comp')`, 20_000);
      await app.run(`__pill.showSync({ phase: "offline", initial: false }).then(() => true)`);
      await app.until(`!!document.querySelector('.app>.th:not(.fresh) .sy-off:not([hidden])')`, 10_000);
      await new Promise((r) => setTimeout(r, 1000));
      const [foot, bar] = await app.run(`[document.documentElement.style.getPropertyValue('--u-sy-off-foot'), Math.ceil(document.querySelector('.app>.th:not(.fresh) .sy-off:not([hidden])').getBoundingClientRect().bottom)]`);
      assert.equal(foot, `${bar}px`, `${name}: a thread's foot is its bar's`);
      await app.run(`__pill.showSync(null).then(() => true)`);
    } finally {
      await app.close();
    }
  });
}
