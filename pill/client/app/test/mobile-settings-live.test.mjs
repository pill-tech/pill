// Mobile selectors, native Settings row actions and Places' machine rows (waves/active #19458), in a headless Chrome
// (CHROME set, with the release pill-hub and stand-in node): a desktop (1440x900, a mouse), a tablet (834x1194, a
// finger) and a phone (390x844, a finger), each in Dark and Light. The desktop is unchanged; the tablet keeps the table
// with its buttons painted 36 in 44; the phone's machine rows are one aligned row each with a More that opens the sheet
// of actions; a finger's select says its choice in 13px over its own 16px words. Screenshots of each go to
// PILL_MSS_SHOTS (default /tmp/mss-shots), for the Step 3 visual audit. The stylesheets and screens without a page are
// mobile-settings.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const J = JSON.stringify;

// -------------------------------------------------------------------------------------------------------- the page

const HUB = resolve(here, "../../../target/release/pill-hub");
const live = !!process.env.CHROME && existsSync(HUB);
const SHOTS = process.env.PILL_MSS_SHOTS || "/tmp/mss-shots";
const step = (what) => console.log(`step: ${what}`);

const VIEWS = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
const MODES = [
  { name: "dark", mode: "ink" },
  { name: "light", mode: "paper" },
];

async function at(app, v, mode, height = v.height) {
  await app.send("Emulation.setTouchEmulationEnabled", v.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Emulation.setEmulatedMedia", { features: v.finger ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [] });
  await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height, deviceScaleFactor: 2, mobile: v.width <= 600 });
  if (mode) {
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
    await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  }
}

async function open(app, area, ...path) {
  await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: ${J(area)}${path.length ? `, path: ${J(path)}` : ""} } })`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 15_000);
  await new Promise((r) => setTimeout(r, 400));
}

/** The page's own scroller, scrolled so `sel` is in view (or to the top). */
const scrollTo = (sel) => `(() => { const e = ${sel ? `document.querySelector(${J(sel)})` : "null"}; if (e) e.scrollIntoView({ block: 'center' }); else { let s = document.querySelector('.us-page .us-col, .us-page .u-set-col'); while (s && !['auto', 'scroll'].includes(getComputedStyle(s).overflowY)) s = s.parentElement; if (s) s.scrollTop = 0; } return true; })()`;

/** The shots Step 3 reads from the job's own output (#19458): each also kept as an @1x JPEG at three qualities, so the
 * bundle printed at the job's end (mobile-settings-shots-dump.mjs) takes the best that fits its budget. */
const KEY = new Set([
  ...["desktop", "tablet", "phone"].flatMap((v) => ["dark", "light"].flatMap((m) => [`places-${v}-${m}`, `integrations-${v}-${m}`])),
  "places-phone-dark-more-sheet", "hub-desktop-dark", "hub-phone-dark", "machine-desktop-dark", "machine-phone-dark", "tablet-lchoice-dark",
  "devices-phone-dark", "devices-phone-dark-more-sheet", "updates-phone-dark", "select-phone-dark", "select-phone-light",
]);
async function shot(app, name) {
  await new Promise((r) => setTimeout(r, 350));
  await app.shot(join(SHOTS, `${name}.png`));
  if (!KEY.has(name)) return;
  mkdirSync(join(SHOTS, "jpg"), { recursive: true });
  const size = await app.run(`({ w: innerWidth, h: innerHeight })`);
  for (const q of [60, 45, 30]) {
    const g = await app.send("Page.captureScreenshot", { format: "jpeg", quality: q, clip: { x: 0, y: 0, width: size.w, height: size.h, scale: 0.5 } });
    writeFileSync(join(SHOTS, "jpg", `${name}.q${q}.jpg`), Buffer.from(g.data, "base64"));
  }
}

/** Every visible select a Select draws on the page (on the phone not LChoice's row, whose select is the row): its words and boxes. */
const SELECTS = `[...document.querySelectorAll('.us-page .sel.pd-sel')].filter((s) => s.getClientRects().length && !(document.documentElement.dataset.uAt === 'phone' && s.closest('.us-pick')) && getComputedStyle(s).opacity !== '0').map((s) => {
  const sel = s.querySelector('select'), v = s.querySelector(':scope > .sel-v');
  const r = sel.getBoundingClientRect(), cs = getComputedStyle(sel), vs = v ? getComputedStyle(v) : null;
  return { chosen: sel.selectedOptions[0]?.textContent ?? '', words: v?.textContent ?? null, shown: !!vs && vs.display !== 'none', vFont: vs?.fontSize, selFont: cs.fontSize, fill: cs.webkitTextFillColor, h: Math.round(r.height), bt: cs.borderTopWidth, clip: cs.backgroundClip };
})`;

const BUTTONS = `[...document.querySelectorAll('.us-page :is(.u-btn,.btn):not(.u-mp-chip,.u-mp-place)')].filter((b) => b.getClientRects().length && getComputedStyle(b).visibility !== 'hidden').map((b) => { const r = b.getBoundingClientRect(), cs = getComputedStyle(b); return { label: (b.getAttribute('aria-label') || b.textContent).trim().slice(0, 30), behind: b.matches('.nsto-ask'), h: Math.round(r.height), bt: cs.borderTopWidth, clip: cs.backgroundClip }; })`;

const MACHINES = `[...document.querySelectorAll('.us-page #pl-nodes li.ndr')].filter((tr) => tr.getClientRects().length).map((tr) => {
  const box = (e) => { if (!e) return null; const r = e.getBoundingClientRect(); return { l: Math.round(r.left), r: Math.round(r.right), t: Math.round(r.top), b: Math.round(r.bottom), w: Math.round(r.width), h: Math.round(r.height) }; };
  const an = tr.querySelector('.an');
  const meta = [...tr.querySelectorAll('.pmeta > span')];
  const more = tr.querySelector('.us-more');
  return {
    phone: tr.classList.contains('ndr-p'),
    name: tr.querySelector('.an .one')?.textContent,
    text: tr.textContent,
    an: box(an), one: box(tr.querySelector('.an .one')), icon: box(tr.querySelector('.pnm-ic')), state: box(tr.querySelector('.pst-w')),
    meta: meta.map(box), more: box(more), moreInAn: !!more && !!an && an.contains(more),
    acts: [...tr.querySelectorAll('.pac .u-btn')].filter((b) => b.getClientRects().length).length,
    anLabel: an?.getAttribute('aria-label') ?? null, metaText: tr.querySelector('.pmeta')?.textContent ?? '', stateText: tr.querySelector('.pst-w')?.textContent ?? '',
    row: box(tr),
  };
})`;

test("the page: desktop unchanged, the tablet's table, the phone's rows and its More, selects and buttons by the finger", { skip: !live && "needs CHROME and the release pill-hub", timeout: 600_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  mkdirSync(SHOTS, { recursive: true });
  const app = await openApp({ signal: t.signal });
  try {
    // One of this member's other devices, so the phone's Devices list has a More (Sign out) to show.
    step("pair a second device");
    await at(app, VIEWS[0], "ink");
    await open(app, "devices", "pair");
    const code = `document.querySelector('.us-page .u-set-link code')?.textContent.trim() ?? ''`;
    await app.until(`(${code}).includes('#k=')`, 15_000);
    const link = await app.run(code);
    const other = await app.page(`http://127.0.0.1:${app.port}/${link.slice(link.indexOf("#"))}`);
    try {
      const ask = `document.querySelector('.us-page ul[aria-label="Waiting to sign in"] li[data-request]')`;
      await app.until(`!!${ask}`, 30_000);
      await app.run(`[...${ask}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Approve').click()`);
      await other.until(`!!document.querySelector('.col')`, 30_000);
    } finally {
      await other.close?.();
    }
    const facts = [];
    for (const m of MODES) {
      for (const v of VIEWS) {
        const tag = `${v.name}-${m.name}`;
        step(`${tag}: Places`);
        await at(app, v, m.mode);
        await open(app, "places");
        await app.until(`document.querySelectorAll('.us-page #pl-nodes li.ndr').length > 0`, 15_000);
        await app.until(`[...document.querySelectorAll('.us-page #pl-nodes li.ndr')].every((tr) => tr.classList.contains('ndr-p') === ${v.name === "phone"})`, 10_000);
        const machines = await app.run(MACHINES);
        facts.push({ tag, machines: machines.map((x) => ({ name: x.name, phone: x.phone, more: !!x.more, acts: x.acts })) });
        for (const x of machines) {
          assert.doesNotMatch(x.text, /·|•/, `${tag}: ${x.name}: a dot between its facts`);
          if (v.name !== "phone") {
            assert.equal(x.phone, false, `${tag}: the table's row`);
            continue;
          }
          assert.equal(x.acts, 0, `${tag}: ${x.name}: no buttons under the row`);
          assert.ok(x.an.h >= 56 && x.an.h >= 44, `${tag}: ${x.name}: the row is its press (${x.an.h})`);
          assert.ok(x.icon && x.one && x.icon.r <= x.one.l, `${tag}: ${x.name}: its mark before its name`);
          for (const b of x.meta) {
            assert.ok(b.l >= x.one.l - 1, `${tag}: ${x.name}: a fact at ${b.l}, left of the name's edge ${x.one.l}`);
            assert.ok(b.t >= x.one.b - 1, `${tag}: ${x.name}: a fact beside the name, not under it`);
          }
          if (x.meta.length) assert.ok(Math.abs(x.meta[0].l - x.one.l) <= 1, `${tag}: ${x.name}: the facts start on the name's edge (${x.meta[0].l} vs ${x.one.l})`);
          assert.ok(x.state && x.state.l > x.one.l, `${tag}: ${x.name}: its state at the row's end`);
          assert.equal(x.anLabel, null, `${tag}: ${x.name}: the row's press reads its own words, facts and all`);
          if (/^Offline/.test(x.stateText)) assert.doesNotMatch(x.metaText, /Offline/, `${tag}: ${x.name}: Offline said once, as its state`);
          if (x.more) {
            assert.equal(x.moreInAn, false, `${tag}: ${x.name}: the More is beside the row's press, never inside it`);
            assert.ok(x.more.w >= 44 && x.more.h >= 44, `${tag}: ${x.name}: More is ${x.more.w}x${x.more.h}`);
            assert.ok(x.more.l >= x.state.r, `${tag}: ${x.name}: More after the state`);
          }
        }
        assert.ok(machines.some((x) => x.more), `${tag}: an online machine has its More`);

        step(`${tag}: Where new runs start`);
        const pick = await app.run(`(() => { const s = document.querySelector('#pl-def select'); if (!s) return null; const v = s.parentElement.querySelector(':scope > .sel-v'); const r = s.getBoundingClientRect(), cs = getComputedStyle(s), vs = getComputedStyle(v); return { font: cs.fontSize, h: Math.round(r.height), words: v.textContent, chosen: s.selectedOptions[0]?.textContent ?? '', shown: vs.display !== 'none', vFont: vs.fontSize, bg: cs.backgroundColor }; })()`);
        if (pick) {
          if (v.finger) {
            assert.equal(pick.font, "13px", `${tag}: the select in the interface's 13px, as the choice drawn over it`);
            assert.ok(pick.shown && pick.vFont === "13px" && pick.words === pick.chosen, `${tag}: the choice in 13px: ${J(pick)}`);
            assert.ok(pick.h >= 44, `${tag}: 44 to a finger: ${J(pick)}`);
          } else assert.equal(pick.shown, false, `${tag}: a mouse sees the select's own words`);
          if (v.name === "phone") assert.equal(pick.bg, "rgba(0, 0, 0, 0)", `${tag}: the phone's picker is a row on the ground`);
        }
        await app.run(scrollTo(""));
        await shot(app, `places-${tag}`);

        if (v.name === "phone") {
          step(`${tag}: a machine's More opens its actions from the foot`);
          await app.run(`(() => { const b = document.querySelector('.us-page #pl-nodes .us-more'); b.scrollIntoView({ block: 'center' }); b.click(); return true; })()`);
          await app.until(`!!document.querySelector('.u-menu-sheet [role=menuitem]')`, 10_000);
          await new Promise((r) => setTimeout(r, 400));
          const items = await app.run(`[...document.querySelectorAll('.u-menu-sheet [role=menuitem]')].map((i) => ({ label: i.textContent.trim(), danger: i.classList.contains('danger') }))`);
          assert.ok(items.some((i) => /^(Pause|Resume|Turn on)$/.test(i.label)), `${tag}: ${J(items)}`);
          assert.ok(items.some((i) => i.label === "Turn off" && i.danger), `${tag}: Turn off in the fault colour: ${J(items)}`);
          await shot(app, `places-${tag}-more-sheet`);
          await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
          await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
          await app.until(`!document.querySelector('.u-menu-sheet [role=menuitem]')`, 10_000).catch(() => app.run(`(location.hash = location.hash, true)`));
        }

        step(`${tag}: a machine's page`);
        // An online machine, whose State row has its buttons.
        const first = await app.run(`(() => { const rows = [...document.querySelectorAll('.us-page #pl-nodes li.ndr')]; return (rows.find((tr) => tr.querySelector('.pac .u-btn, .us-more')) ?? rows[0])?.dataset.node ?? null; })()`);
        if (first) {
          await open(app, "places", first);
          await app.until(`!!document.querySelector('.us-page section[data-sec-name="Machine"], .us-page .us-col')`, 15_000);
          const btns = await app.run(BUTTONS);
          for (const b of btns) {
            if (v.finger) {
              assert.ok(b.h >= 44, `${tag}: ${b.label} is ${b.h}px, under a finger's 44`);
              assert.ok(b.bt === "4px" || b.bt === "2px", `${tag}: ${b.label} is painted inside its box: ${J(b)}`);
              // Disk cleanup's question draws its own pill behind its words (`.nsto-ask`, node-storage.css).
              if (!b.behind) assert.equal(b.clip, "padding-box", `${tag}: ${b.label}`);
            } else {
              assert.equal(b.bt, "0px", `${tag}: ${b.label}: a mouse's button is as it was`);
            }
          }
          const sels = await app.run(SELECTS);
          for (const s of sels) {
            if (v.finger) {
              assert.equal(s.selFont, "13px", `${tag}: ${J(s)}`);
              assert.ok(s.shown && s.vFont === "13px" && s.words === s.chosen, `${tag}: the choice in 13px over the select: ${J(s)}`);
              assert.ok(s.h >= 44, `${tag}: ${J(s)}`);
            } else assert.equal(s.shown, false, `${tag}: ${J(s)}`);
          }
          facts.push({ tag: `${tag} machine`, buttons: btns.length, selects: sels.length });
          if (v.name === "phone" || (v.name === "desktop" && m.name === "dark") || (v.name === "tablet")) {
            await app.run(scrollTo(""));
            await shot(app, `machine-${tag}`);
          }
        }

        step(`${tag}: the hub's page`);
        await open(app, "places", "hub");
        const hubBtns = await app.run(`[...document.querySelectorAll('.us-page button')].filter((b) => /^(Pause|Resume|Turn off) (hub|machine)$/.test(b.textContent.trim())).map((b) => ({ label: b.textContent.trim(), kit: b.classList.contains('u-btn'), old: b.classList.contains('btn') }))`);
        assert.ok(hubBtns.length > 0 && hubBtns.every((b) => b.kit && !b.old), `${tag}: the hub's State buttons are the kit's: ${J(hubBtns)}`);
        if (m.name === "dark" && v.name !== "tablet") await shot(app, `hub-${tag}`);

        if (v.name === "tablet") {
          step(`${tag}: a choice that is its row (LChoice) says its words on the tablet's pill`);
          await open(app, "general");
          const picks = await app.run(`[...document.querySelectorAll('.us-page .us-row.us-pick .sel.pd-sel')].filter((s) => s.getClientRects().length).map((s) => { const sel = s.querySelector('select'), v = s.querySelector(':scope > .sel-v'), vs = getComputedStyle(v); return { words: v.textContent, chosen: sel.selectedOptions[0]?.textContent ?? '', shown: vs.display !== 'none', vFont: vs.fontSize, op: getComputedStyle(s).opacity }; })`);
          assert.ok(picks.length > 0, `${tag}: General has a choice row`);
          for (const p of picks) assert.ok(p.shown && p.op !== "0" && p.vFont === "13px" && p.words && p.words === p.chosen, `${tag}: LChoice's pill says its choice: ${J(p)}`);
          facts.push({ tag: `${tag} lchoice`, picks });
          await app.run(scrollTo(".us-page .us-row.us-pick"));
          if (m.name === "dark") await shot(app, `tablet-lchoice-${m.name}`);
        }

        if (v.name === "phone") {
          step(`${tag}: Devices`);
          await open(app, "devices");
          await app.until(`!!document.querySelector('.us-page ul[aria-label="Signed in"] li[data-device]')`, 15_000);
          const devs = await app.run(`[...document.querySelectorAll('.us-page ul[aria-label="Signed in"] li[data-device]')].map((li) => ({ more: !!li.querySelector('.us-more'), chev: !!li.querySelector('.u-row-c'), moreInRow: !!li.querySelector('.u-row .us-more') }))`);
          assert.ok(devs.some((d) => d.more), `${tag}: this member's other device has its More: ${J(devs)}`);
          for (const d of devs) assert.ok(!d.moreInRow && !(d.more && d.chev), `${tag}: ${J(d)}`);
          await shot(app, `devices-${tag}`);
          await app.run(`(() => { const b = document.querySelector('.us-page ul[aria-label="Signed in"] .us-more'); b.click(); return true; })()`);
          await app.until(`!!document.querySelector('.u-menu-sheet [role=menuitem]')`, 10_000);
          const out = await app.run(`[...document.querySelectorAll('.u-menu-sheet [role=menuitem]')].map((i) => ({ label: i.textContent.trim(), danger: i.classList.contains('danger') }))`);
          assert.deepEqual(out, [{ label: "Sign out", danger: true }], `${tag}`);
          await shot(app, `devices-${tag}-more-sheet`);
          await app.run(`document.querySelector('.u-menu-sheet [role=menuitem]').click(); true`);
          await app.until(`[...document.querySelectorAll('dialog[open], [role=dialog], [role=alertdialog]')].some((d) => /^Sign out .+\\?$/.test(d.querySelector('h2')?.textContent ?? ''))`, 10_000);
          await shot(app, `devices-${tag}-confirm`);
          await app.run(`[...document.querySelectorAll('dialog[open] button, [role=dialog] button, [role=alertdialog] button')].find((b) => b.textContent.trim() === 'Cancel')?.click(); true`);

          step(`${tag}: Updates`);
          await open(app, "updates");
          const track = await app.run(`(() => { const li = document.querySelector('.us-page li[data-row=track]'); if (!li) return null; const v = li.querySelector('.us-pick-v'); const s = li.querySelector('select'); return { words: v.textContent.trim(), chosen: s.selectedOptions[0]?.textContent ?? '', shown: getComputedStyle(v).display !== 'none', rowPick: li.querySelector('.us-row').classList.contains('us-pick') }; })()`);
          if (track) assert.ok(track.shown && track.rowPick && track.words === track.chosen, `${tag}: Release track is its row: ${J(track)}`);
          facts.push({ tag: `${tag} updates`, track });
          await shot(app, `updates-${tag}`);

          step(`${tag}: a standalone select (Voice, Models or General, the first that has one)`);
          let sels = [];
          for (const area of ["voice", "models", "general"]) {
            await open(app, area);
            sels = await app.run(SELECTS);
            if (sels.length) break;
          }
          for (const s of sels) assert.ok(s.selFont === "13px" && s.shown && s.vFont === "13px" && s.words === s.chosen, `${tag}: ${J(s)}`);
          facts.push({ tag: `${tag} select`, selects: sels.length });
          await app.run(scrollTo(".us-page .sel.pd-sel"));
          await shot(app, `select-${tag}`);
        }

        step(`${tag}: the retired MCP servers address opens Integrations`);
        await open(app, "mcp", "docs");
        await app.until(`document.querySelector('.us-page #us-t')?.textContent.trim() === 'Integrations'`, 15_000).catch(() => {});
        const unified = await app.run(`({ title: document.querySelector('.us-page #us-t')?.textContent.trim() ?? null, hash: location.hash, rows: [...document.querySelectorAll('.us-side .us-side-row, .us-root button.us-row')].map((b) => (b.querySelector('.us-row-n') ?? b).textContent.trim()) })`);
        assert.ok(unified.title === "Integrations" && unified.hash === "#/settings/integrations", `${tag}: MCP servers live in Integrations: ${J(unified)}`);
        assert.ok(!unified.rows.includes("MCP servers"), `${tag}: no MCP servers area on the list: ${J(unified.rows)}`);
        facts.push({ tag: `${tag} integrations`, unified });
        await shot(app, `integrations-${tag}`);
      }
    }
    console.log(`facts: ${J(facts)}`);
  } finally {
    await app.close();
  }
});
