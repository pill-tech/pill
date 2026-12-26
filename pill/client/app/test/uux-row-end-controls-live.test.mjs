// A control a row ends with keeps a control's ink and type, measured in a headless Chrome (the stylesheets' own rules,
// read with no page, are `uux-row-end-controls.test.mjs`). On Settings' own pages (Models, Voice > Transcription,
// Devices, Pair a device, and General, whose rows end in Settings' `.us-row-e`) and on a row of every kind of control
// mounted in `.scr .u-page`, at a kit row's end and a Settings row's end, in Dark and Light, on the desktop (1440, a
// mouse) and the phone (390, a finger): each button, chip, select and field at a row's end has the ink its kind says
// (primary; `.pri` and `.danger` their own), 13px type (a finger's select and field too) and weight 500, never
// the end's muted 12px.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";

const J = JSON.stringify;
const KINDS = ["btn", "quiet", "pri", "danger", "chip", "select", "input"];

/**
 * Every control at a row's end in `root` (`document` or the mounted row), with its computed ink, size and weight and
 * what each should be: the tokens read from a probe in the same end, so Dark and Light, desk and phone, answer alike.
 */
const MEASURE = (root) => `(() => {
  const root = ${root};
  if (!root) return null;
  const coarse = matchMedia('(pointer: coarse)').matches;
  const phone = document.documentElement.dataset.uAt === 'phone';
  const tok = (host, decl) => {
    const i = document.createElement('i');
    i.style.cssText = decl;
    host.append(i);
    const s = getComputedStyle(i);
    const v = { color: s.color, size: s.fontSize, weight: s.fontWeight };
    i.remove();
    return v;
  };
  const kindOf = (el) => el.matches('.u-btn') ? (el.matches('.pri') ? 'pri' : el.matches('.danger') ? 'danger' : el.matches('.quiet') ? 'quiet' : 'btn') : el.matches('.chip') ? 'chip' : el.matches('select') ? 'select' : 'input';
  const out = [];
  for (const end of root.querySelectorAll(':is(.u-row-e, .us-row-e)')) {
    if (!end.getClientRects().length) continue;
    const ink = tok(end, 'color: var(--u-text); font: var(--u-t-ui)');
    const on = tok(end, 'color: var(--u-on-button)');
    const fault = tok(end, 'color: var(--u-fault)');
    const muted = tok(end, 'color: var(--u-text-2)');
    for (const el of end.querySelectorAll('.u-btn, .chip, select, .u-input')) {
      if (el.closest(':is(.u-row-e, .us-row-e)') !== end || !el.getClientRects().length) continue;
      const kind = kindOf(el);
      const s = getComputedStyle(el);
      const field = kind === 'select' || kind === 'input';
      // What it should be. A pressed chip, a select waiting on a choice (fault) and a fixed one (muted, disabled) say
      // their own ink on purpose; a code field its own weight.
      let want = kind === 'pri' ? on.color : kind === 'danger' ? fault.color : ink.color;
      if (kind === 'chip' && el.getAttribute('aria-pressed') === 'true') want = null;
      if (kind === 'select' && el.parentElement?.hasAttribute('data-fault')) want = fault.color;
      if (kind === 'select' && el.disabled && el.parentElement?.hasAttribute('data-fixed')) want = muted.color;
      const wantSize = ink.size;
      out.push({
        kind, words: (el.textContent || el.value || el.getAttribute('aria-label') || '').trim().slice(0, 40), end: end.className,
        color: s.color, size: s.fontSize, weight: s.fontWeight,
        wantColor: want, wantSize, wantWeight: el.matches('.mono') ? null : ink.weight, muted: muted.color,
      });
    }
  }
  return out;
})()`;

/** Each measured control that is off, said in words. */
function faults(rows, where) {
  const bad = [];
  for (const r of rows) {
    const at = `${where}: ${r.kind} "${r.words}" in .${r.end.split(" ")[0]}`;
    if (r.wantColor && r.color !== r.wantColor) bad.push(`${at}: ink ${r.color}, want ${r.wantColor}${r.color === r.muted ? " (the end's muted ink)" : ""}`);
    if (parseFloat(r.size) !== parseFloat(r.wantSize)) bad.push(`${at}: ${r.size}, want ${r.wantSize}`);
    if (r.wantWeight && r.weight !== r.wantWeight) bad.push(`${at}: weight ${r.weight}, want ${r.wantWeight}`);
  }
  return bad;
}

const CONTROLS = `<button type="button" class="u-btn" data-k="btn">Add</button><button type="button" class="u-btn quiet" data-k="quiet">Remove</button><button type="button" class="u-btn pri" data-k="pri">Use</button><button type="button" class="u-btn danger" data-k="danger">Delete</button><button type="button" class="chip pkc" data-k="chip"><svg class="ic" viewBox="0 0 16 16" width="16" height="16"></svg>Model</button><span class="sel pd-sel"><select data-k="select" aria-label="Pace"><option>Normal</option></select></span><input class="u-input" data-k="input" aria-label="Name" value="Studio"><button type="button" data-k="plain">Plain</button>`;
/** A row of every kind of control, at the end of a kit row and of a Settings row, in `.scr .u-page`. */
const MOUNT = `(() => {
  document.querySelector('[data-uux-rowend]')?.remove();
  const host = document.querySelector('.us-page') ?? document.querySelector('.main') ?? document.body;
  const box = document.createElement('div');
  box.setAttribute('data-uux-rowend', '');
  box.className = 'scr';
  box.innerHTML = '<div class="u-page"><ul class="u-list"><li><div class="u-row"><span class="u-row-t"><span class="u-row-n">Kit row</span></span><span class="u-row-e">${CONTROLS}</span></div></li></ul><div class="us-row"><span class="us-row-n">Settings row</span><span class="us-row-e">${CONTROLS}</span></div></div>';
  host.prepend(box);
  // A plain button in the end: what the reset and .scr button hand a control that names no ink of its own.
  const plain = box.querySelector('.u-row-e [data-k=plain]');
  const end = getComputedStyle(box.querySelector('.u-row-e'));
  const p = getComputedStyle(plain);
  return { endColor: end.color, endSize: end.fontSize, plainColor: p.color, plainSize: p.fontSize };
})()`;

// Settings' own pages, whether the demo's workspace draws a control at a row's end there, and the end it sits in.
// Devices draws one only while a screen waits to sign in (Deny, Approve), so it is measured when it has one and never
// waited on; Pair a device always draws Pair through's select; General's rows are Settings' own (`.us-row-e`).
const ROUTES = [
  { hash: "#/settings/models", drawn: true, end: "u-row-e" },
  { hash: "#/settings/voice/transcription", drawn: true, end: "u-row-e" },
  { hash: "#/settings/devices", drawn: false },
  { hash: "#/settings/devices/pair", drawn: true, end: "u-row-e" },
  { hash: "#/settings/general", drawn: true, end: "us-row-e" },
];

async function at(app, mode, hash, drawn = true) {
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}${hash}` });
  await app.until(`document.documentElement.dataset.mode === ${J(mode)} && location.hash === ${J(hash)} && !!document.querySelector('.us-page')`, 30_000);
  // The page's rows are drawn from the workspace as it arrives: wait for a control at a row's end where the page draws
  // one, then for it to settle.
  if (drawn) await app.until(`document.querySelectorAll(':is(.u-row-e, .us-row-e) :is(.u-btn, .chip, select, .u-input)').length > 0`, 15_000).catch(() => {});
  await new Promise((r) => setTimeout(r, 400));
}

for (const view of [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "phone", width: 390, height: 844, finger: true },
]) {
  test(`${view.name} ${view.width}x${view.height}: every control at a row's end keeps its ink and type, on Settings' pages and a mounted row, Dark and Light`, async (t) => {
    const app = await openApp({ width: view.width, height: view.height, hover: !view.finger, signal: t.signal });
    try {
      if (view.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const bad = [];
      for (const mode of ["ink", "paper"]) {
        await at(app, mode, ROUTES[0].hash);
        assert.equal(await app.run(`matchMedia('(pointer: coarse)').matches`), view.finger, "the pointer took");
        assert.equal(await app.run(`document.documentElement.dataset.uAt`), view.finger ? "phone" : "desk");

        // Settings' own pages: whatever their rows end with.
        for (const { hash, drawn, end } of ROUTES) {
          await at(app, mode, hash, drawn);
          const rows = await app.run(MEASURE("document"));
          if (drawn) assert.ok(rows.length > 0, `${hash} [${mode}]: a control at a row's end to measure`);
          if (end) assert.ok(rows.some((r) => r.end.split(" ")[0] === end), `${hash} [${mode}]: a control in .${end} (${[...new Set(rows.map((r) => r.end))].join(", ")})`);
          bad.push(...faults(rows, `${hash} [${view.name} ${mode}]`));
        }

        // A row of every kind, mounted in `.scr .u-page`: the reset and `.scr button` both reach it.
        const m = await app.run(MOUNT);
        assert.equal(m.plainColor, m.endColor, `[${mode}] a plain button in the end takes the end's ink: the pull is there`);
        assert.equal(m.plainSize, m.endSize, `[${mode}] and its size`);
        const rows = await app.run(MEASURE(`document.querySelector('[data-uux-rowend]')`));
        for (const end of ["u-row-e", "us-row-e"]) {
          assert.deepEqual([...new Set(rows.filter((r) => r.end.split(" ")[0] === end).map((r) => r.kind))].sort(), [...KINDS].sort(), `${end}: every kind measured`);
        }
        bad.push(...faults(rows, `mounted [${view.name} ${mode}]`));
        // The ink each variant says: never the end's muted one, and pri and danger theirs.
        const by = (k) => rows.find((r) => r.kind === k && r.end === "u-row-e");
        const where = `mounted [${view.name} ${mode}]`;
        for (const k of ["btn", "quiet", "chip", "input", "select"]) if (by(k).color === by(k).muted) bad.push(`${where}: ${k} has the end's muted ink`);
        if (by("pri").color === by("btn").color) bad.push(`${where}: pri does not say its own ink`);
        if (by("danger").color === by("btn").color) bad.push(`${where}: danger does not say its own ink`);
        for (const k of ["btn", "quiet", "pri", "danger", "chip"]) if (by(k).size !== "13px") bad.push(`${where}: ${k} is ${by(k).size}, want 13px`);
        for (const k of ["select", "input"]) {
          if (by(k).size !== "13px") bad.push(`${where}: ${view.finger ? "a finger's" : "the desktop's"} ${k} is ${by(k).size}, want 13px`);
        }
        await app.run(`document.querySelector('[data-uux-rowend]')?.remove(), true`);
      }
      assert.deepEqual(bad, [], bad.join("\n"));
    } finally {
      await app.close();
    }
  });
}
