// Four cloud sandbox providers tried in order, against a real hub: wherever the app says that order it names the first
// and how many stand behind it, the whole order in the name and the tooltip. The composer's place chip (alone in a
// project, beside the model at Home), what it gives up as its row narrows, the open list, Places, Roles, a task's
// one-off target and the places in a project's settings, at a desktop, a tablet and a phone; then the same count and order
// on a right-to-left page; then a thread's own list of providers (`sandbox:a,b,c`) in its composer, one of them with an
// arrow in its name. Needs target/release/pill-hub.
// CHROME=… node --test test/failover-picker.test.mjs

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { addChain, must, rows } from "./failover-world.mjs";

// Roles as it was is drawn only on a hub that does not offer the redesigned one (`roles/RolesScreen.tsx`): the demo's is
// told to leave that out.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "-roles_ux_v2" });

const J = JSON.stringify;
const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
];
const CHIP = `document.querySelector('.comp .pkc.plc')`;
const ROWS = `[...document.querySelectorAll('.pkp.plp [role=option]')]`;
/** The chip as drawn: its words, what is shown of them, and whether anything is cut or stands past its edge. */
const LOOK = `(() => {
  const c = ${CHIP}, n = c.querySelector('.u-mp-place-n'), b = c.querySelector('.u-mp-place-b'), w = b?.querySelector('.u-mp-place-bw');
  const r = c.getBoundingClientRect(), q = b?.getBoundingClientRect(), v = c.querySelector(':scope > .u-ic').getBoundingClientRect(), row = c.parentElement;
  return {
    name: n.textContent, badge: b?.textContent ?? null, word: !!w && getComputedStyle(w).display !== 'none', cut: n.scrollWidth > n.clientWidth,
    inside: !!q && q.left >= r.left && q.right <= v.left + 0.5 && v.right <= r.right + 0.5, tall: q ? Math.round(q.height) : 0,
    centred: !!q && Math.abs((q.top + q.bottom) / 2 - (r.top + r.bottom) / 2) <= 1, fit: row.dataset.pkFit, spill: row.scrollWidth > row.clientWidth + 1,
    label: c.getAttribute('aria-label'), title: c.title,
  };
})()`;

/** The app at a view's size, with a finger where it has one. */
const frame = async (app, view, width, height, finger) => {
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: view === "phone" });
  if (finger) {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "any-hover", value: "none" }, { name: "pointer", value: "coarse" }] });
  }
};

for (const [view, width, height, finger] of VIEWS) {
  test(`${view}: a chain of four is its first and "+3 failovers" everywhere it is said`, async (t) => {
    const app = await openApp({ width, height, hover: !finger, signal: t.signal });
    let chain = null;
    try {
      await frame(app, view, width, height, finger);
      chain = addChain(app.hub);
      const SAID = `Where it runs: ${chain.full}`;
      must(app.hub, "workspace.set_target", { target: "sandbox:auto" });
      const hive = rows(app.hub, "role").find((r) => r.project_role === "hive" && r.scope?.kind === "project" && app.world.projects.includes(r.scope.project));
      const project = hive.scope.project;
      must(app.hub, "role.update", { role: hive.id, target: "sandbox:auto" });
      const outcome = rows(app.hub, "outcome").find((o) => o.project === project && o.state !== "closed");
      const TASK = "Try the build in three places";
      must(app.hub, "item.file", { project, outcome: outcome.id, title: TASK, target: `sandbox:${chain.ids["boat.dev"]},${chain.ids["Home Sandbox"]},${chain.ids["Home Sandbox Heavy 1"]}`, auto_dispatch: false });
      const item = rows(app.hub, "item").find((i) => i.title === TASK);

      const go = async (at) => {
        await app.run(`__pill.go(${J(at)})`);
        await app.until(`${CHIP}?.querySelector('.u-mp-place-b') && ${CHIP}.title === ${J(SAID)}`, 25_000);
        await app.run(`document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`);
      };
      const narrow = async (px) => {
        await app.run(`(${CHIP}.parentElement.style.maxWidth = ${J(px ? `${px}px` : "")}, new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`);
        return app.run(LOOK);
      };

      // Alone: a project's new discussion picks no model.
      await go({ project, screen: { kind: "new" } });
      assert.equal(await app.run(`!!document.querySelector('.comp .u-mp-chip')`), false, "no model chip in a project");
      const alone = await app.run(LOOK);
      // A phone's row holds Attach, Speak and Send beside it: the count alone there.
      const room = view !== "phone";
      assert.deepEqual(alone, { name: "Home Sandbox", badge: "+3 failovers", word: room, cut: false, inside: true, tall: 18, centred: true, fit: room ? "0" : "1", spill: false, label: SAID, title: SAID });
      // Narrower than its words: the word goes, the name is still whole. Narrower still, never a stub of it: its mark for
      // its name, the count beside it all the same.
      const tight = await narrow(finger ? 180 : 170);
      assert.deepEqual([tight.word, tight.cut, tight.inside, tight.fit, tight.spill], [false, false, true, "1", false], J(tight));
      const tighter = await narrow(110);
      assert.deepEqual([tighter.word, tighter.cut, tighter.inside, tighter.fit, tighter.spill], [false, false, true, "1", false], J(tighter));
      const drawn = await app.run(`(() => { const on = (q) => !!${CHIP}.querySelector(q)?.getClientRects().length; return [on('.u-mp-place-n'), on('.u-mp-place-i'), on('.u-mp-place-b')]; })()`);
      assert.deepEqual(drawn, [false, true, true], "its mark and its count");
      const wide = await narrow(0);
      assert.deepEqual([wide.word, wide.cut, wide.fit], [room, false, room ? "0" : "1"], "the word is back with the room");

      // The open list: the inherited row and the auto row by the first and its count, the rest in order under it.
      await app.run(`${CHIP}.click()`);
      await app.until(`${ROWS}.length > 3`, 10_000);
      const list = await app.run(`${ROWS}.map((o) => ({ name: o.querySelector('.pkfn')?.textContent ?? o.querySelector('.pkn').textContent, badge: o.querySelector('.u-mp-place-b')?.textContent ?? null, hints: [...o.querySelectorAll('.pka')].map((e) => e.textContent.trim().replace(/\\s+/g, ' ')), cut: [...o.querySelectorAll('.pkn, .pkfn, .pka')].some((e) => e.scrollWidth > e.clientWidth + 1), h: o.getBoundingClientRect().height }))`);
      const REST = "→ Home Sandbox Heavy 2 → Home Sandbox Heavy 1 → boat.dev";
      const chains = list.filter((r) => r.badge);
      assert.deepEqual(chains.map((r) => [r.name, r.badge, r.hints]), [["Home Sandbox", "+3 failovers", ["Where new runs start", REST]], ["Home Sandbox", "+3 failovers", [REST]]], J(list));
      assert.ok(list.some((r) => r.name === "Home Sandbox" && !r.badge), "that provider alone is a row of its own, with no badge");
      assert.ok(chains.every((r) => !r.cut && r.h >= (finger ? 44 : 32)), J(chains));
      const type = await app.run(`(() => { const o = document.querySelector('.pkp.plp .pkfr'), f = (q) => parseFloat(getComputedStyle(o.querySelector(q)).fontSize); return [f('.pkfn'), f('.u-mp-order'), o.querySelector('.u-mp-order').getBoundingClientRect().width]; })()`);
      assert.ok(type[1] < type[0] && type[2] <= 384, `the order a step smaller than the name, and never past its measure: ${J(type)}`);
      const box = await app.run(`(() => { const p = document.querySelector('.pkp.plp'), r = p.getBoundingClientRect(); return { l: r.left, r: r.right, w: innerWidth, spill: p.scrollWidth > p.clientWidth + 1 }; })()`);
      assert.ok(box.l >= 0 && box.r <= box.w && !box.spill, J(box));
      await app.run(`${CHIP}.click()`);
      await app.until(`!document.querySelector('.pkp.plp')`, 5_000);

      // Beside the model, at Home.
      await go({ project: null, screen: { kind: "new" } });
      const beside = await app.run(LOOK);
      assert.equal(await app.run(`!!document.querySelector('.comp .u-mp-chip')`), true);
      assert.deepEqual([beside.name, beside.badge, beside.inside, beside.spill, beside.label], ["Home Sandbox", "+3 failovers", true, false, SAID], J(beside));
      // Every width: never past the row; the name whole wherever the word is still said, and cut only from step 2.
      for (let px = 420; px >= 200; px -= 20) {
        const at = await narrow(px);
        assert.ok(at.word === (at.fit === "0") && (at.cut ? Number(at.fit) >= 2 : true) && at.inside, `${px}: ${J(at)}`);
      }
      await narrow(0);

      // Places: a native select's option, the order its tooltip.
      await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "places", path: [] } })`);
      await app.until(`document.querySelector('#pl-def-t')?.value === 'sandbox:auto'`, 20_000);
      assert.deepEqual(await app.run(`(() => { const s = document.querySelector('#pl-def-t'); return [s.selectedOptions[0].textContent.trim(), s.title]; })()`), ["Home Sandbox (+3 failovers)", chain.full]);

      // Roles: the strip, and what a role inherits in its sheet's select.
      await app.run(`location.hash = ${J(`#/p/${encodeURIComponent(project)}/roles`)}`);
      await app.until(`document.querySelector('.rlp .rl-sum-ch')?.title === ${J(chain.full)}`, 20_000);
      assert.equal(await app.run(`document.querySelector('.rlp .rl-sum-ch').textContent`), "Home Sandbox+3 failovers");
      // The Hive's own place: in the desktop's five columns the count alone, and never cut short; else with its word.
      const own = await app.run(`(() => { const s = [...document.querySelectorAll('.rlp .rl-at select')].find((x) => x.value === 'sandbox:auto'); if (!s) return null; const words = s.selectedOptions[0].textContent.trim(); const v = s.parentElement.querySelector('.sel-v'); const c = getComputedStyle(s); const m = document.createElement('canvas').getContext('2d'); m.font = c.font; const shown = v && v.getClientRects().length ? v.scrollWidth <= v.clientWidth : m.measureText(words).width <= s.clientWidth - parseFloat(c.paddingInlineStart) - parseFloat(c.paddingInlineEnd) + 1; return { words, title: s.title, shown }; })()`);
      assert.deepEqual(own, { words: view === "desktop" ? "Home Sandbox (+3)" : "Home Sandbox (+3 failovers)", title: chain.full, shown: true });

      // A role's sheet: what it inherits, whole in its select at every frame.
      const SHEET = `document.querySelector('.u-sheet.rl-sh')`;
      await app.run(`[...document.querySelectorAll('.rlp button')].find((b) => /^Edit /.test(b.getAttribute('aria-label') ?? '') && !/hive/i.test(b.getAttribute('aria-label'))).click()`);
      await app.until(`!!${SHEET}?.querySelector('.rl-at select')`, 10_000);
      const inherits = await app.run(`(() => { const s = ${SHEET}.querySelector('.rl-at select'); const words = s.selectedOptions[0].textContent.trim(); const v = s.parentElement.querySelector('.sel-v'); const c = getComputedStyle(s); const m = document.createElement('canvas').getContext('2d'); m.font = c.font; const shown = v && v.getClientRects().length ? v.scrollWidth <= v.clientWidth : m.measureText(words).width <= s.clientWidth - parseFloat(c.paddingInlineStart) - parseFloat(c.paddingInlineEnd) + 1; return { words, title: s.title, shown }; })()`);
      assert.deepEqual(inherits, { words: view === "phone" ? "Workspace default (Home Sandbox, +3 failovers)" : "Workspace default (Home Sandbox, +3)", title: chain.full, shown: true });
      await app.run(`[...${SHEET}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Cancel').click()`);
      await app.until(`!${SHEET}`, 10_000);

      // A task's one-off list: the first it names, and the two behind it.
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "outcome", id: ${J(outcome.id)}, item: ${J(item.id)} } })`);
      await app.until(`!!document.querySelector('.tk-target .u-mp-place-b')`, 25_000);
      const LIST = "boat.dev → Home Sandbox → Home Sandbox Heavy 1";
      // Level with its label, as every other value of the ledger is, and its two tokens drawn alike.
      const task = await app.run(`(() => { const t = document.querySelector('.tk-target'), l = t.closest('.tkfd').querySelector('dt'), b = t.querySelector('.u-mp-place-b'), o = t.querySelector('.tk-once'), r = document.createRange(); r.selectNodeContents(l); const y = (e) => { const q = e.getBoundingClientRect(); return (q.top + q.bottom) / 2; }, s = (e) => { const c = getComputedStyle(e); return [c.fontSize, c.fontWeight, c.color, c.backgroundColor, c.paddingLeft, e.getBoundingClientRect().height].join(' '); }; return { off: Math.abs(y(r) - y(t.querySelector('.exl-t'))), badge: s(b), once: s(o) }; })()`);
      assert.ok(task.off <= 1, J(task));
      assert.equal(task.badge, task.once, "the count and One-off are one kind of token");
      assert.deepEqual(await app.run(`(() => { const e = document.querySelector('.tk-target .exl-once'); return [e.querySelector('.exl-t').textContent, e.querySelector('.u-mp-place-b').textContent, e.getAttribute('aria-label'), e.title]; })()`), ["boat.dev", "+2 failovers", LIST, LIST]);

      // The places in a project's settings: the first and the count, which they are under its state, and the switch
      // named by the whole order. A single provider is its own row, with no count.
      const PLACES = `document.querySelector('.main .pjp .ppl')`;
      await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "projects", path: [${J(project)}] } })`);
      await app.until(`!!${PLACES}?.querySelector('.ppr .u-mp-place-b')`, 25_000);
      const places = await app.run(`[...${PLACES}.querySelectorAll('.ppr')].map((li) => {
        const n = li.querySelector('.ppn b'), b = li.querySelector('.u-mp-place-b'), q = b?.getBoundingClientRect(), r = n.getBoundingClientRect(), e = li.querySelector('.pmv').getBoundingClientRect();
        return {
          name: n.textContent, badge: b?.textContent ?? null, title: li.querySelector('.ppch')?.title ?? null, kind: li.querySelector('.ppb').textContent, order: li.querySelector('.u-mp-order')?.textContent.trim().replace(/\\s+/g, ' ') ?? null, press: li.querySelector('[role=switch]').getAttribute('aria-label'),
          clear: li.querySelector('.ppn').getBoundingClientRect().right <= e.left + 0.5 && (!q || q.right <= e.left), level: !q || Math.abs((q.top + q.bottom) / 2 - (r.top + r.bottom) / 2) <= 1, spill: [li.querySelector('.ppn'), ...li.querySelectorAll('.ppn *')].some((e) => e.getClientRects().length && e.getBoundingClientRect().right > li.querySelector('.ppn').getBoundingClientRect().right + 0.5),
        };
      })`);
      const auto = places.filter((l) => l.badge);
      assert.deepEqual(auto.map((l) => [l.name, l.badge, l.title, l.kind, l.order]), [["Home Sandbox", "+3 failovers", chain.full, "Cloud sandbox", REST]], J(places));
      assert.ok(auto[0].press.startsWith(`${chain.full} for `), auto[0].press);
      assert.ok(places.some((l) => l.name === "Home Sandbox" && !l.badge && !l.order), "that provider alone is a row of its own, with no count");
      assert.ok(places.every((l) => !l.name.includes("→") && l.clear && l.level && !l.spill), J(places));
    } finally {
      chain?.done();
      await app.close();
    }
  });
}

/** An element's letters in the order the eye meets them (line by line, each left to right), its own direction, and how
 *  far each of its lines stands from the page's start edge, which is where `ref`'s words start. */
const SEEN = (el, ref) => `(() => {
  const el = ${el}, rtl = document.documentElement.dir === 'rtl', c = getComputedStyle(el), at = (q) => (rtl ? q.right : q.left), from = at((${ref}).getBoundingClientRect());
  const parts = el.matches('.u-mp-order') ? [...el.children] : [el], letters = [], lines = new Map();
  for (const p of parts) {
    const q = p.getBoundingClientRect(), y = Math.round(q.top), w = document.createTreeWalker(p, NodeFilter.SHOW_TEXT);
    lines.set(y, lines.has(y) ? (rtl ? Math.max : Math.min)(lines.get(y), at(q)) : at(q));
    while (w.nextNode())
      for (let i = 0; i < w.currentNode.data.length; i++) {
        const r = document.createRange(); r.setStart(w.currentNode, i); r.setEnd(w.currentNode, i + 1);
        const k = r.getBoundingClientRect();
        if (w.currentNode.data[i].trim() && k.width) letters.push([y, k.left, w.currentNode.data[i]]);
      }
  }
  return { seen: letters.sort((a, b) => a[0] - b[0] || a[1] - b[1]).map((l) => l[2]).join(''), direction: c.direction, bidi: c.unicodeBidi, off: [...lines.values()].map((x) => Math.round(Math.abs(x - from))) };
})()`;

for (const [view, width, height, finger] of VIEWS) {
  test(`${view}: on a right-to-left page the count and the order still read left to right, the order on the page's start edge`, async (t) => {
    const app = await openApp({ width, height, hover: !finger, signal: t.signal });
    let chain = null;
    try {
      await frame(app, view, width, height, finger);
      chain = addChain(app.hub);
      must(app.hub, "workspace.set_target", { target: "sandbox:auto" });
      const hive = rows(app.hub, "role").find((r) => r.project_role === "hive" && r.scope?.kind === "project" && app.world.projects.includes(r.scope.project));
      const project = hive.scope.project;
      must(app.hub, "role.update", { role: hive.id, target: "sandbox:auto" });
      const COUNT = "+3failovers", ORDER = "→HomeSandboxHeavy2→HomeSandboxHeavy1→boat.dev";
      const settled = () => app.run(`document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`);
      const reads = async (el, ref, words, where) => {
        const got = await app.run(SEEN(el, ref));
        assert.deepEqual([got.seen, got.direction, got.bidi], [words, "ltr", "isolate"], `${where}: ${J(got)}`);
        return got;
      };
      const starts = async (el, ref, where) => {
        const got = await reads(el, ref, ORDER, where);
        assert.ok(got.off.length >= 1 && got.off.every((x) => x <= 1), `${where}: every line on the start edge: ${J(got)}`);
      };
      for (const dir of ["ltr", "rtl"]) {
        await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
        // The composer's chip, then its open list: the row that inherits the chain and the row that is it.
        await app.run(`__pill.go(${J({ project, screen: { kind: "new" } })})`);
        await app.until(`!!${CHIP}?.querySelector('.u-mp-place-b')`, 25_000);
        await settled();
        await reads(`${CHIP}.querySelector('.u-mp-place-b')`, CHIP, view === "phone" ? "+3" : COUNT, `${dir}, the chip`);
        await app.run(`${CHIP}.click()`);
        await app.until(`document.querySelectorAll('.pkp.plp .u-mp-order').length === 2`, 10_000);
        await settled();
        for (const i of [0, 1]) {
          const row = `document.querySelectorAll('.pkp.plp .pkfr')[${i}]`;
          await reads(`${row}.querySelector('.u-mp-place-b')`, row, COUNT, `${dir}, the list's row ${i}`);
          await starts(`${row}.querySelector('.u-mp-order')`, `${row}.querySelector('.pkfn')`, `${dir}, the list's row ${i}`);
        }
        await app.run(`${CHIP}.click()`);
        await app.until(`!document.querySelector('.pkp.plp')`, 5_000);
        // A project's settings: under the name, on its edge.
        const PLACE = `document.querySelector('.main .pjp .ppl .ppr:has(.u-mp-order)')`;
        await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "projects", path: [${J(project)}] } })`);
        await app.until(`!!${PLACE}`, 25_000);
        await settled();
        await reads(`${PLACE}.querySelector('.u-mp-place-b')`, PLACE, COUNT, `${dir}, a project's places`);
        await starts(`${PLACE}.querySelector('.u-mp-order')`, `${PLACE}.querySelector('.ppch > b')`, `${dir}, a project's places`);
      }
    } finally {
      chain?.done();
      await app.close();
    }
  });
}

for (const [view, width, height, finger] of VIEWS) {
  test(`${view}: a thread's own list of providers is its first and "+2 failovers" in the composer, a name with an arrow in it whole`, async (t) => {
    const app = await openApp({ width, height, hover: !finger, signal: t.signal });
    let chain = null;
    try {
      await frame(app, view, width, height, finger);
      chain = addChain(app.hub, ["Home Sandbox", "Rack → Studio", "boat.dev", "Lab"]);
      must(app.hub, "workspace.set_target", { target: "sandbox:auto" });
      const TITLE = "Runs in three places";
      await app.run(`__pill.the().send("thread.create", { project: null, title: ${J(TITLE)}, harness: "claude-code" }).answer.then(() => true)`);
      const thread = rows(app.hub, "thread").find((t) => t.title === TITLE);
      must(app.hub, "thread.set_target", { thread: thread.id, target: `sandbox:${["boat.dev", "Rack → Studio", "Home Sandbox"].map((n) => chain.ids[n]).join(",")}` });
      const SAID = "Where it runs: boat.dev → Rack → Studio → Home Sandbox";
      const settled = () => app.run(`document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`);
      await app.run(`__pill.go(${J({ project: null, screen: { kind: "thread", id: thread.id } })})`);
      for (const dir of ["ltr", "rtl"]) {
        await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
        await app.until(`${CHIP}?.title === ${J(SAID)} && !!${CHIP}.querySelector('.u-mp-place-b')`, 25_000);
        await settled();
        // The chip: the list's own first and count, never "Cloud sandbox" nor what the thread would inherit.
        const chip = await app.run(LOOK);
        assert.deepEqual([chip.name, chip.badge, chip.label, chip.tall, chip.centred, chip.spill], ["boat.dev", "+2 failovers", SAID, 18, true, false], `${dir}: ${J(chip)}`);
        const count = await app.run(SEEN(`${CHIP}.querySelector('.u-mp-place-b')`, CHIP));
        assert.deepEqual([count.seen, count.direction], [chip.word ? "+2failovers" : "+2", "ltr"], `${dir}: ${J(count)}`);
        // Its row in the open list is the one chosen, with the order under it. The auto order counts the name with an
        // arrow once.
        await app.run(`${CHIP}.click()`);
        await app.until(`document.querySelectorAll('.pkp.plp .u-mp-order').length === 3`, 10_000);
        await settled();
        const list = await app.run(`${ROWS}.map((o) => ({ name: o.querySelector('.pkfn')?.textContent ?? o.querySelector('.pkn').textContent, badge: o.querySelector('.u-mp-place-b')?.textContent ?? null, order: [...(o.querySelector('.u-mp-order')?.children ?? [])].map((e) => e.textContent.trim()), on: o.getAttribute('aria-selected') === 'true' }))`);
        const AUTO = ["→ Rack → Studio", "→ boat.dev", "→ Lab"];
        assert.deepEqual(list.filter((r) => r.badge), [
          { name: "Home Sandbox", badge: "+3 failovers", order: AUTO, on: false },
          { name: "boat.dev", badge: "+2 failovers", order: ["→ Rack → Studio", "→ Home Sandbox"], on: true },
          { name: "Home Sandbox", badge: "+3 failovers", order: AUTO, on: false },
        ], `${dir}: ${J(list)}`);
        assert.ok(list.some((r) => r.name === "Rack → Studio" && !r.badge), "that provider alone: its whole name, no count");
        await app.run(`${CHIP}.click()`);
        await app.until(`!document.querySelector('.pkp.plp')`, 5_000);
      }
      // Its row narrowed, the word goes and the count stays.
      await app.run(`(document.documentElement.dir = 'ltr', ${CHIP}.parentElement.style.maxWidth = '200px', true)`);
      await settled();
      const tight = await app.run(LOOK);
      assert.ok(!tight.word && tight.badge.startsWith("+2") && tight.inside && Number(tight.fit) >= 1, J(tight));
    } finally {
      chain?.done();
      await app.close();
    }
  });
}
