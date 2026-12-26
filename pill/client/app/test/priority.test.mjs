// Owner polish, held against coming back:
//
// 1. An ask whose question is its title says it once: no second line under the title repeating it. Words that add
//    something (a spend's vendor and item) stay.
// 2. Dismiss ends the ask's row of answers, on the same line as its buttons, not on a row of its own.
// 3. Outcomes (the sidebar's and a project's page) has an info button: its popover says the order is the priority
//    and Learn more opens How priority works, a dialog with a small queue that reorders and shows where agents
//    that free up go: the highest outcome with tasks waiting takes them all until none are left, and only then the
//    next (never that a move stops running work). Escape closes it and the focus goes back to the info button.
//
// PILL_SHOTS=<dir> also saves screenshots of each of these, Ink and Paper, desktop and phone.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { resolve, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const SHOTS = process.env.PILL_SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const shoot = async (app, name) => SHOTS && app.shot(join(SHOTS, `${name}.png`));

const BRUNCH = "Which brunch place?";
const RESERVE = "Reserve the API tier for a year";
const card = (title) => `[...document.querySelectorAll('article.ask')].find((a) => a.querySelector('h3 span')?.textContent === ${JSON.stringify(title)})`;

/** A card's facts: the words under its title, where Dismiss is, and the answer buttons on its line. */
const CARD = (title) => `(() => {
  const c = ${card(title)};
  if (!c) return null;
  c.scrollIntoView({ block: 'center' });
  const words = [...c.querySelectorAll('.pt > .akm, .pt > .lq')].map((e) => e.textContent.trim());
  const d = c.querySelector('.ask-dms');
  const row = d?.closest('.acts');
  const btns = row ? [...row.querySelectorAll(':scope > .btn')] : [];
  const top = (e) => Math.round(e.getBoundingClientRect().top + e.getBoundingClientRect().height / 2);
  return {
    words,
    dismissIn: (row ?? d?.parentElement)?.className ?? null,
    ownLine: !!c.querySelector(':scope > .dsc'),
    buttons: btns.map((b) => [...b.childNodes].filter((n) => !(n.classList && n.classList.contains('sr'))).map((n) => n.textContent).join('').trim()),
    sameLine: !!d && btns.length > 0 && Math.abs(top(d) - top(btns[0])) <= 2,
    // In a thread the row ends with Dismiss, last and quiet (T1, 7.2 rule 4): the row's last
    // control ends at the card's right.
    right: !!d && Math.round(c.getBoundingClientRect().right - parseFloat(getComputedStyle(c).paddingRight) - d.getBoundingClientRect().right),
    dismissLast: !!row && !!d && row.lastElementChild?.contains(d) === true,
    discuss: [...c.querySelectorAll('button')].some((b) => b.textContent.trim() === 'Discuss'),
    copy: c.querySelector('.ask-end .ask-copy')?.getAttribute('aria-label') ?? null,
    // Each box from Dismiss up to the card: its right edge, end padding and display, so a short row names what holds it.
    chain: (() => { const out = []; for (let e = d; e && e !== c.parentElement; e = e.parentElement) { const cs = getComputedStyle(e); out.push((e.className || e.tagName) + '|' + Math.round(e.getBoundingClientRect().right) + '|' + cs.paddingRight + '|' + cs.display + '|' + cs.maxWidth); } return out; })(),
  };
})()`;

const DIALOG = `(() => {
  const d = document.querySelector('.prd');
  if (!d) return null;
  const items = [...d.querySelectorAll('.pri-st > li[data-id]')].map((li) => ({
    id: li.dataset.id,
    title: li.querySelector('.pri-t').textContent,
    at: Number(li.getAttribute('aria-posinset')),
    state: li.dataset.state,
    said: li.querySelector('.pri-s').textContent.trim(),
    y: Math.round(new DOMMatrix(getComputedStyle(li).transform).m42),
  })).sort((a, b) => a.at - b.at);
  return { role: d.getAttribute('role'), modal: d.getAttribute('aria-modal'), title: d.querySelector('h1')?.textContent, items, wide: d.scrollWidth - d.clientWidth };
})()`;

test("an ask says its question once, Dismiss sits on its answers' line, and outcome priority is explained", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const project = app.world.projects[0];
    const weekend = rows(app.hub, "thread").find((t) => t.title === "Weekend plans" && !t.project)?.id;
    assert.ok(weekend, "the Weekend plans thread");
    // A spend whose words add to its title, raised in the same thread.
    cmd(app.hub, "ask.raise", { thread: weekend, title: RESERVE, parts: [{ kind: "spend", vendor: "Amazon Web Services", item: "Reserved instances, 6 × m7g.xlarge, 1 year, no upfront", amount: 1_384_000, currency: "USD", how_often: "monthly" }] });

    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${JSON.stringify(weekend)} } })`);
    const brunch = await app.until(`(() => { const r = ${CARD(BRUNCH)}; return r && r.dismissIn && r; })()`, 15_000);
    assert.deepEqual(brunch.words, [], `the question that is its title is not said again: ${JSON.stringify(brunch)}`);
    assert.match(brunch.dismissIn, /\bacts\b/, "Dismiss is in the answers' row");
    assert.equal(brunch.discuss, false, "no Discuss on the card");
    assert.equal(brunch.copy, "Copy ask ID", "Copy ID in its head");
    assert.equal(brunch.ownLine, false, "no row of its own for Dismiss");
    // A choice's options are rows to pick, the recommended one picked and named; Choose sends what is picked.
    assert.deepEqual(brunch.buttons, ["Choose"]);
    const brunchOptions = await app.run(`[...${card(BRUNCH)}.querySelectorAll('.aop .aop-o')].map((o) => [o.querySelector('b').textContent, !!o.querySelector('.aop-r'), o.querySelector('input').checked])`);
    assert.deepEqual(brunchOptions, [["The Wharf", true, true], ["Dock 7", false, false]]);
    assert.ok(brunch.sameLine, `Dismiss on the buttons' line: ${JSON.stringify(brunch)}`);
    assert.ok(brunch.dismissLast, `Dismiss last: ${JSON.stringify(brunch)}`);
    assert.ok(brunch.right >= 0 && brunch.right <= 1, `the row ends at the card's right: ${JSON.stringify(brunch)}`);

    const reserve = await app.until(`(() => { const r = ${CARD(RESERVE)}; return r && r.dismissIn && r; })()`, 15_000);
    assert.deepEqual(reserve.words, ["Amazon Web Services Reserved instances, 6 × m7g.xlarge, 1 year, no upfront"], "words that add to the title stay");
    assert.deepEqual(reserve.buttons, ["Approve", "Not now"]);
    assert.ok(reserve.sameLine, `Dismiss on Approve's line: ${JSON.stringify(reserve)}`);
    await shoot(app, "ask-thread-ink");

    // No mid-dot in anything this work draws.
    assert.equal(await app.run(`[...document.querySelectorAll('article.ask')].some((a) => a.textContent.includes('\\u00b7'))`), false);

    // The sidebar's Outcomes: the info button, its popover, then the dialog.
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "none" } })`);
    const info = `document.querySelector(".col section[aria-label='Outcomes'] .cl-h .pri-i")`;
    await app.until(`!!${info}`);
    assert.equal(await app.run(`${info}.getAttribute('aria-label')`), "Outcome priority help");
    await app.run(`${info}.click()`);
    const pop = await app.until(`(() => {
      const p = document.querySelector('.pri-pop');
      if (!p || !p.getBoundingClientRect().width) return null;
      const r = p.getBoundingClientRect();
      return { text: p.querySelector('span').textContent.trim(), link: p.querySelector('.lk').textContent.trim(), top: p.matches(':popover-open'), inView: r.left >= 0 && r.top >= 0 && r.right <= innerWidth && r.bottom <= innerHeight };
    })()`);
    assert.equal(pop.text, "Changing the order of your outcomes changes their priority.");
    assert.equal(pop.link, "Learn more");
    assert.ok(pop.top && pop.inView, `the popover sits above the page (its top layer), whole: ${JSON.stringify(pop)}`);
    await shoot(app, "priority-popover-ink");
    await app.run(`document.querySelector('.pri-pop .lk').click()`);
    let dlg = await app.until(`(() => { const d = ${DIALOG}; return d && d.items.length === 3 && d; })()`);
    assert.equal(await app.run(`!!document.querySelector('.pri-pop') && !!document.querySelector('.pri-pop').getBoundingClientRect().width`), false, "the popover closes");
    assert.equal(dlg.role, "dialog");
    assert.equal(dlg.modal, "true");
    assert.equal(dlg.title, "How priority works");
    await app.until(`!!document.activeElement?.closest('.prd')`, 3_000); // the focus is in the dialog
    assert.equal(await app.run(`document.querySelector('#pri-room-l').textContent`), "Agents free up");
    assert.deepEqual(dlg.items.map((i) => [i.at, i.state, i.said]), [[1, "next", "Takes 2"], [2, "wait", "Gets none"], [3, "wait", "Gets none"]], "two agents free up: #1 has tasks waiting, so it takes both");
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.prd .pri-c')].map((c) => c.textContent.trim())`), ["7 working, 5 waiting", "2 working, 3 waiting", "0 working, 2 waiting"], "each sample says what it has working and waiting");
    assert.match(await app.run(`document.querySelector('.prd .pri-beats').textContent`), /next 5 agents that free\s+up all go to #1/, "the example spells out that #1 fills first");
    assert.equal(await app.run(`[...document.querySelectorAll('.prd .pri-s use')].some((u) => (u.getAttribute('href') || '').includes('i-play'))`), false, "nothing shown as running");
    assert.equal(await app.run(`[...document.querySelectorAll('.pri-st > li')].some((li) => getComputedStyle(li, '::after').animationName !== 'none')`), false, "no running bar");
    const [first, second] = dlg.items;
    await shoot(app, "priority-dialog-ink");

    // Move #1 down: #2 takes its place and runs, and it slides below.
    await app.run(`document.querySelector('.pri-st li[data-id=${JSON.stringify(first.id)}] .pri-dn').click()`);
    dlg = await app.until(`(() => { const d = ${DIALOG}; return d && d.items[0].id === ${JSON.stringify(second.id)} && d; })()`);
    assert.deepEqual(dlg.items.map((i) => [i.id, i.state]), [[second.id, "next"], [first.id, "wait"], [dlg.items[2].id, "wait"]]);
    await app.until(`(() => { const d = ${DIALOG}; return d.items[1].y > d.items[0].y; })()`, 3_000);
    assert.equal(await app.run(`document.activeElement?.closest('li')?.dataset.id`), first.id, "the focus stays with the moved row");
    assert.match(await app.run(`document.querySelector('.prd [role=status]').textContent`), /is #2\. #1 takes both/);
    await app.run(`document.querySelector('.pri-st li[data-id=${JSON.stringify(first.id)}] .pri-up').click()`);
    await app.until(`(() => { const d = ${DIALOG}; return d.items[0].id === ${JSON.stringify(first.id)}; })()`);
    assert.match(await app.run(`document.querySelector('.prd [role=status]').textContent`), /is #1\. #1 takes both/);
    const room = (n) => app.run(`[...document.querySelectorAll('.prd .pri-room [data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === '${n}').click()`);
    const status = `document.querySelector('.prd [role=status]').textContent`;
    // Five free up: #1 has 5 waiting, so it takes all 5 and #2 still gets none.
    await room(5);
    await app.until(`${status} === '#1 takes all 5. The others get none while #1 has tasks waiting.'`);
    dlg = await app.until(`(() => { const d = ${DIALOG}; return d.items[0].said === 'Takes 5' && d; })()`);
    assert.deepEqual(dlg.items.map((i) => i.said), ["Takes 5", "Gets none", "Gets none"]);
    // Eight: #1 is full, so #2 takes the other 3.
    await room(8);
    await app.until(`${status} === '#1 takes 5, then #2 takes 3.'`);
    // Ten: every waiting task gets an agent.
    await room(10);
    dlg = await app.until(`(() => { const d = ${DIALOG}; return d.items.every((i) => i.state === 'next') && d; })()`);
    assert.equal(await app.run(status), "#1 takes 5, then #2 takes 3, then #3 takes 2.");
    assert.deepEqual(dlg.items.map((i) => i.said), ["Takes 5", "Takes 3", "Takes 2"]);
    assert.ok(dlg.wide <= 0, `nothing in the dialog is wider than it: ${dlg.wide}`);
    assert.equal(await app.run(`document.querySelector('.prd').textContent.includes('\\u00b7')`), false, "no mid-dot");

    // Escape closes it; the focus goes back to the info button.
    for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.until(`!document.querySelector('.prd')`);
    await app.until(`document.activeElement === ${info}`, 3_000);

    // A project's page: the same button by its Outcomes.
    await app.until(`!!document.querySelector('.s10e .gl-h .pri-i')`);
    await app.run(`document.querySelector('.s10e .gl-h .pri-i').click()`);
    await app.until(`!!document.querySelector('.pri-pop')?.getBoundingClientRect().width`);
    await app.run(`document.querySelector('.pri-pop .lk').click()`);
    await app.until(`!!document.querySelector('.prd')`);
    await app.run(`document.querySelector('.prd .nph .ib').click()`);
    await app.until(`!document.querySelector('.prd')`);

    if (SHOTS) {
      // A thread's checkpoint card, and the same views in Paper.
      for (const t of app.world.threads.slice(0, 8)) {
        await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "thread", id: ${JSON.stringify(t)} } })`);
        const found = await app.until(`!!document.querySelector('.th .chg') || null`, 2_500).catch(() => null);
        if (found) {
          await app.run(`document.querySelector('.th .chg').scrollIntoView({ block: 'center' })`);
          await shoot(app, "checkpoint-ink");
          break;
        }
      }
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
      await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${JSON.stringify(weekend)} } })`);
      await app.until(`(() => { const r = ${CARD(RESERVE)}; return r && r.discussIn; })()`, 15_000);
      await shoot(app, "ask-thread-paper");
      await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "needs" } })`);
      await new Promise((r) => setTimeout(r, 800));
      await app.run(`(() => { for (const b of document.querySelectorAll('.gp h2 .fw[aria-expanded=false]')) b.click(); const r = document.querySelector('.ar'); r && r.click(); })()`);
      await new Promise((r) => setTimeout(r, 800));
      await shoot(app, "needs-paper");
      await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "none" } })`);
      await app.until(`!!${info}`);
      await app.run(`${info}.click()`);
      await app.until(`!!document.querySelector('.pri-pop')?.getBoundingClientRect().width`);
      await app.run(`document.querySelector('.pri-pop .lk').click()`);
      await app.until(`!!document.querySelector('.prd')`);
      await app.run(`document.querySelector('.pri-st li .pri-dn').click()`);
      await new Promise((r) => setTimeout(r, 600));
      await shoot(app, "priority-dialog-paper");
    }
  } finally {
    await app.close();
  }
});

test("on a phone: the ask's row wraps cleanly and How priority works fits, with thumb-sized controls", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    const project = app.world.projects[0];
    const weekend = rows(app.hub, "thread").find((t) => t.title === "Weekend plans" && !t.project)?.id;
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${JSON.stringify(weekend)} } })`);
    const brunch = await app.until(`(() => {
      const c = ${card(BRUNCH)};
      if (!c) return null;
      const d = c.querySelector('.acts .ask-dms');
      if (!d) return null;
      const cr = c.getBoundingClientRect(), dr = d.getBoundingClientRect();
      return { inside: dr.left >= cr.left && dr.right <= cr.right + 0.5, h: dr.height, wide: c.scrollWidth - c.clientWidth };
    })()`, 15_000);
    assert.ok(brunch.inside && brunch.wide <= 0, `Dismiss stays inside the card: ${JSON.stringify(brunch)}`);
    assert.ok(brunch.h >= 44, `Dismiss is a thumb's 44px: ${brunch.h}`);
    await shoot(app, "ask-thread-phone");

    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "none" } })`);
    const info = `document.querySelector(".col section[aria-label='Outcomes'] .cl-h .pri-i")`;
    await app.until(`!!${info}?.getBoundingClientRect().width`);
    const size = await app.run(`(() => { const r = ${info}.getBoundingClientRect(); return [r.width, r.height]; })()`);
    assert.ok(size[0] >= 44 && size[1] >= 44, `the info button is 44px under a thumb: ${size}`);
    await app.run(`${info}.click()`);
    await app.until(`!!document.querySelector('.pri-pop')?.getBoundingClientRect().width`);
    await shoot(app, "priority-popover-phone");
    await app.run(`document.querySelector('.pri-pop .lk').click()`);
    const fit = await app.until(`(() => {
      const d = document.querySelector('.prd');
      if (!d) return null;
      const r = d.getBoundingClientRect();
      const arrows = [...d.querySelectorAll('.pri-mv .ib')].filter((b) => !b.disabled).map((b) => Math.round(b.getBoundingClientRect().height));
      const seg = [...d.querySelectorAll('.pri-room [data-slot=segmented-control-item]')].map((b) => Math.round(b.getBoundingClientRect().height));
      const clipped = [...d.querySelectorAll('.pri-t')].some((t) => t.scrollWidth > t.clientWidth + 1);
      return { left: r.left, right: r.right, vw: innerWidth, wide: d.scrollWidth - d.clientWidth, arrows, seg, clipped };
    })()`);
    assert.ok(fit.left >= 0 && fit.right <= fit.vw && fit.wide <= 0, `the dialog fits the phone: ${JSON.stringify(fit)}`);
    assert.ok(fit.arrows.length > 0 && fit.arrows.every((h) => h >= 44), `arrows are 44px: ${JSON.stringify(fit)}`);
    assert.ok(fit.seg.length === 4 && fit.seg.every((h) => h >= 44), `Agents free up's buttons are 44px: ${JSON.stringify(fit)}`);
    assert.equal(fit.clipped, false, "every sample outcome's name shows whole");
    await shoot(app, "priority-dialog-phone");
  } finally {
    await app.close();
  }
});
