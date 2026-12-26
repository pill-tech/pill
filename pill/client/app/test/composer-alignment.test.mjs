// The composer's rows and an empty thread's intro, lined up on every frame: a desktop's mouse (1440×900), an iPad
// under a finger in portrait (834×1194) and landscape (1194×834), a short window under a finger (844×390: a phone on
// its side, a Stage Manager window) and a phone (390×844).
// - The words are on top, across the composer's whole width; every control stands in the one row under them, Attach (+),
//   the chips, Speak and Send on one centre (to 1px), Attach 32px under a mouse and 44 under a finger or on a phone.
// - A phone's thread nobody writes in rests as one line: Attach, the words, Speak and Send, the words' line and its caret
//   on the buttons' centres (to 1px), no chips. Its first words open the row of controls under them.
// - A three-line draft grows the field and nothing else: the row under it is as it was, nothing cut off (two lines in the
//   short window, whose field is held to about 64px there: short-landscape-shell).
// - The model and place chips: a finger's 44 to tap with the painted pill the touch pill's 36 (a clear 4px edge above and
//   below, its ends 18px circles) where the row has the room; 32 whole in the short window and under a mouse.
// - The chips follow Attach on its row, and Attach and Send stand as far from the composer's sides (8px rails; a
//   phone's 4), but where a Pill Pal rests in the composer's start (`.desk-in`), whose pocket is 56px. With capsules
//   there are no pals and no pocket: a thread at rest in a narrow pane once lost its start padding whole there, its place
//   chip against the composer's edge (an iPad on its side). So all of it is measured with and without capsules, on a
//   thread that has come to rest, a desktop's narrow window among the frames.
// - An empty thread's intro (Hive's pal and name) stays centred on the composer, its box and what it draws, its name 6px
//   off the pal. A new discussion has none, at Home or in a project.
// Home's composer is measured on its new discussion too (the model chip and the place chip); a phone's Home is the
// sidebar's list, with no composer, so there only its new discussion is.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp, synced } from "./browser.mjs";

const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);

// `tap`: Attach's height there; `pill`: the chips' painted height; `hit`: their tap height.
const FRAMES = [
  { name: "desktop 1440×900 mouse", width: 1440, height: 900, finger: false, mobile: false, tap: 32, pill: 32, hit: 32 },
  { name: "iPad portrait 834×1194 finger", width: 834, height: 1194, finger: true, mobile: true, tap: 44, pill: 36, hit: 44 },
  { name: "iPad landscape 1194×834 finger", width: 1194, height: 834, finger: true, mobile: true, tap: 44, pill: 36, hit: 44 },
  // A window beside another: the pane is narrow, so a thread's owner rests in its composer.
  { name: "narrow desktop 1000×800 mouse", width: 1000, height: 800, finger: false, mobile: false, tap: 32, pill: 32, hit: 32 },
  // A phone on its side: the phone's frame (UX-01), with a phone's measures.
  { name: "short 844×390 finger", width: 844, height: 390, finger: true, mobile: true, tap: 44, pill: 36, hit: 44, short: true, phone: true },
  { name: "phone 390×844 finger", width: 390, height: 844, finger: true, mobile: true, tap: 44, pill: 36, hit: 44, phone: true },
];

/** The composer on screen, measured: its box, Attach, the words, the buttons on its row, its chips and the intro. */
const MEASURE = `(() => {
  const box = (el) => { const b = el.getBoundingClientRect(); return { l: b.left, r: b.right, t: b.top, b: b.bottom, w: b.width, h: b.height, cx: (b.left + b.right) / 2, cy: (b.top + b.bottom) / 2 }; };
  const comp = document.querySelector('.app.r27 .th form.comp');
  if (!comp) return { missing: 'the composer' };
  const row = comp.querySelector(':scope>.comp-t');
  const rte = comp.querySelector(':scope>.comp-w .rte');
  // Attach wherever the tools hold it (a file input's label may wrap it).
  const attach = row.querySelector(':scope>.tools [aria-label=Attach]');
  if (!rte || !attach) return { missing: !rte ? 'the words' : 'Attach' };
  const s = getComputedStyle(rte);
  const lh = parseFloat(s.lineHeight), pt = parseFloat(s.paddingTop), pb = parseFloat(s.paddingBottom);
  const words = box(rte);
  // Its line boxes: the first one's centre and the last one's.
  const first = words.t + pt + lh / 2, last = words.b - pb - lh / 2;
  // What the words draw, where there are words: the middle of the last line's glyphs.
  let ink = null;
  const tw = document.createTreeWalker(rte, NodeFilter.SHOW_TEXT);
  let n, lastText = null;
  while ((n = tw.nextNode())) if (n.textContent.trim()) lastText = n;
  if (lastText) { const g = document.createRange(); g.selectNodeContents(lastText); const rs = [...g.getClientRects()]; const q = rs[rs.length - 1]; if (q) ink = (q.top + q.bottom) / 2; }
  // The buttons at the row's end, on a thread at rest: Speak (when there), Send.
  const rest = comp.classList.contains('comp-rest');
  const buttons = [...row.querySelectorAll(':scope>button, :scope>span>button, :scope>.sendc>button')].filter((b) => b !== attach && b.getClientRects().length && getComputedStyle(b).visibility !== 'hidden').map((b) => ({ label: b.getAttribute('aria-label') || b.textContent.trim(), ...box(b) }));
  const send = row.querySelector('.sendc>button[type=submit]');
  const chips = [...row.querySelectorAll(':scope>.comp-r .u-btn:is(.u-mp-chip,.u-mp-place)')].filter((b) => b.getClientRects().length && !b.closest('.pkp')).map((b) => ({ label: b.getAttribute('aria-label') || b.textContent.trim(), clientH: b.clientHeight, radius: getComputedStyle(b).borderTopLeftRadius, ...box(b) }));
  const cs = getComputedStyle(comp);
  const intro = document.querySelector('.app.r27 .th>.desk>.desk-intro');
  return {
    capsule: document.documentElement.hasAttribute('data-capsule'),
    pointer: matchMedia('(pointer: coarse)').matches ? 'coarse' : 'fine',
    comp: { ...box(comp), pl: parseFloat(cs.paddingLeft), pr: parseFloat(cs.paddingRight), deskIn: comp.classList.contains('desk-in') },
    attach: box(attach),
    rest,
    words: { ...words, lh, pt, pb, first, last, ink, lines: Math.round((words.h - pt - pb) / lh), overflow: rte.scrollHeight - rte.clientHeight, empty: rte.hasAttribute('data-empty') },
    buttons,
    send: send ? box(send) : null,
    chips,
    // The intro's box, and what it draws (the pal and its name): the union of its children's boxes.
    intro: intro ? { ...box(intro), gap: parseFloat(getComputedStyle(intro).columnGap), drawn: (() => { const rs = [...intro.children].map((c) => c.getBoundingClientRect()).filter((r) => r.width > 0); const l = Math.min(...rs.map((r) => r.left)), r = Math.max(...rs.map((r) => r.right)); return { l, r, cx: (l + r) / 2, n: rs.length }; })() } : null,
  };
})()`;

const RTE = `document.querySelector('.app.r27 .th form.comp .rte')`;
const frames = `new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`;
const still = `!document.getAnimations().some((a) => a.playState === 'running' && Number.isFinite(a.effect?.getComputedTiming?.().endTime ?? Infinity))`;

/**
 * The app, its first turns told and then at rest (`quiet`: a busy discussion rests only between its turns, and would
 * run again while it is measured); `capsules`: on a hub that offers them, else on one that offers no gated feature,
 * whatever PILL_DEMO_HUB_ENV the caller set or stage capsules have reached.
 */
async function opened(t, capsules) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: capsules ? "none,capsules" : "none" });
  const app = await openApp({ width: 1440, height: 900, quiet: true, signal: t.signal }).finally(() => {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  });
  if (capsules) await app.until(`document.documentElement.hasAttribute('data-capsule')`, 30_000).catch(async (e) => {
    await app.close();
    throw e;
  });
  return app;
}

/** A thread of the seed's that has come to rest (none may have as this starts: asked round after round). */
async function atRest(app) {
  for (const end = Date.now() + 60_000; Date.now() < end; ) {
    for (const id of app.world.threads) {
      await app.run(`(__pill.go({ project: __pill.the().row('thread', ${J(id)})?.project ?? null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
      if (await app.until(`document.querySelector('.app.r27>.th>.desk')?.dataset.desk === 'rest' && !!document.querySelector('.app.r27>.th form.comp>.comp-bar>.comp-r .u-btn')`, 2_000).then(() => true, () => false)) return id;
    }
  }
  throw new Error("no thread of the seed's came to rest");
}

for (const capsules of [false, true]) test(`the composer's words, buttons and chips line up${capsules ? ", with capsules and no pals," : ", and an empty thread's intro is centred on it,"} on every frame`, async (t) => {
  const app = await opened(t, capsules);
  const failed = [];
  let projectNew = null;
  // The frames a thread at rest was measured on with its owner's place in the composer's start (`.desk-in`).
  const restedIn = [];
  const near = (where, what, a, b, tol) => {
    if (!(Math.abs(a - b) <= tol)) failed.push(`${where}: ${what} ${a.toFixed(2)} vs ${b.toFixed(2)} (off by ${Math.abs(a - b).toFixed(2)}, ${tol} at most)`);
  };
  try {
    const project = app.world.projects[0];
    const thread = await atRest(app);
    const made = await app.run(`__pill.the().send("thread.create", { project: ${J(project)}, title: "" }).answer`);
    assert.equal(made.ok, true, J(made));
    const empty = made.output.row.id;
    await synced(app, empty);
    const screens = [
      { name: "a project's new discussion", go: `__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`, ready: `!!document.querySelector('#nt-t') && !document.querySelector('.app.r27 .th>.desk') && !!document.querySelector('.app.r27 .th form.comp>.comp-bar>.comp-r .u-btn')` },
      { name: "an empty thread", go: `__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(empty)} } })`, ready: `!!document.querySelector('.app.r27 .th>.desk>.desk-intro') && !!document.querySelector('.app.r27 .th form.comp>.comp-bar>.comp-r .u-btn')`, intro: true },
      { name: "a thread", go: `__pill.go({ project: __pill.the().row('thread', ${J(thread)})?.project ?? ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`, ready: `!!document.querySelector('#th-title') && !!document.querySelector('.app.r27>.th form.comp>.comp-bar>.comp-r .u-btn')`, drafts: true },
      { name: "a new Home discussion", go: `__pill.go({ project: null, screen: { kind: "new" } })`, ready: `!!document.querySelector('#nt-t') && !document.querySelector('.app.r27 .th>.desk>.desk-intro') && !!document.querySelector('.app.r27 .th form.comp>.comp-bar>.comp-r .u-mp-chip')`, model: true },
      { name: "Home", go: `__pill.go({ project: null, screen: { kind: "none" } })`, ready: `!!document.querySelector('.app.r27>.th.home-th form.comp>.comp-bar>.comp-r .u-mp-chip')`, model: true, notOnPhone: true },
    ];
    const settle = async () => {
      await app.until(frames, 5_000);
      await app.until(still, 3_000).catch(() => console.log("still moving: measured anyway"));
      await app.until(frames, 5_000);
    };
    const draft = async (text) => {
      await app.run(`(() => { const t = ${RTE}; t.focus(); t.value = ${J(text)}; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
      await app.until(`(() => { const t = ${RTE}; return !!t && ${text ? "!t.hasAttribute('data-empty')" : "t.hasAttribute('data-empty')"}; })()`, 5_000);
      await settle();
    };
    const measure = async (where) => {
      const m = await app.run(MEASURE);
      assert.ok(!m.missing, `${where}: no ${m.missing}`);
      return m;
    };
    /** The words and the controls: over one another, or in one line where a phone's composer rests. */
    const rows = (where, f, m) => {
      near(where, "Attach's height", m.attach.h, f.tap, 0.5);
      for (const b of m.buttons) near(where, `${b.label}'s centre against Attach's`, b.cy, m.attach.cy, 1);
      if (m.rest) {
        near(where, "the words' line centre against Attach's, at rest", m.words.first, m.attach.cy, 1);
        if (!(m.words.l >= m.attach.r - 0.5 && m.words.r <= Math.min(...m.buttons.map((b) => b.l)) + 0.5)) failed.push(`${where}: at rest the words are not between Attach and the buttons (${m.words.l}..${m.words.r})`);
        if (m.chips.length) failed.push(`${where}: chips drawn at rest (${m.chips.map((c) => c.label).join(", ")})`);
        near(where, "the composer's height at rest: one row of a finger's 44 in its own edge", m.comp.h, 52, 1);
        return;
      }
      if (!(m.words.b <= m.attach.t + 0.5)) failed.push(`${where}: the words end ${(m.words.b - m.attach.t).toFixed(1)}px into the controls' row`);
      if (m.words.ink !== null) near(where, "the last line's glyphs' centre against its line's", m.words.ink, m.words.last, 2.5);
      for (const c of m.chips) near(where, `${c.label}'s centre against Attach's`, c.cy, m.attach.cy, 1);
      // The words have the composer's width: as far in from its two sides, but for a pal's pocket at its start.
      if (!m.comp.deskIn || m.capsule) near(where, "the words' start against their end, from the composer's sides", m.words.l - m.comp.l, m.comp.r - m.words.r, 1);
      if (!(m.words.w >= m.comp.w - (m.comp.deskIn && !m.capsule ? 88 : 40))) failed.push(`${where}: the words are ${m.words.w}px of the composer's ${m.comp.w}`);
    };
    for (const f of FRAMES) {
      await app.send("Emulation.setTouchEmulationEnabled", f.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      await app.send("Emulation.setEmulatedMedia", {
        features: [
          { name: "hover", value: f.finger ? "none" : "hover" },
          { name: "pointer", value: f.finger ? "coarse" : "fine" },
          { name: "any-hover", value: f.finger ? "none" : "hover" },
          { name: "any-pointer", value: f.finger ? "coarse" : "fine" },
        ],
      });
      await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 0, mobile: f.mobile });
      assert.equal(await app.run(`matchMedia('(pointer: coarse)').matches`), f.finger, `${f.name}: the pointer said`);
      assert.equal(await app.run(`!!document.querySelector('.app.r27.phn')`), !!f.phone, `${f.name}: the phone's frame or not`);
      for (const s of screens) {
        if (s.notOnPhone && f.phone) continue;
        const where = `${f.name}, ${s.name}`;
        step(where);
        await app.run(`(${s.go}, true)`);
        await app.until(s.ready, 15_000);
        await settle();
        const m = await measure(where);
        assert.ok(m.words.empty, `${where}: the words start empty`);
        rows(`${where} (empty)`, f, m);
        if (m.rest !== (!!f.phone && s.name === "a thread" || !!f.phone && s.name === "an empty thread")) failed.push(`${where}: ${m.rest ? "rests" : "does not rest"} as one line`);

        // Attach and Send stand as far in from the composer's sides; the chips follow Attach.
        assert.ok(m.send, `${where}: Send`);
        assert.equal(m.capsule, capsules, `${where}: capsules are ${capsules ? "on" : "off"}`);
        if (m.comp.deskIn) restedIn.push(f.name);
        const inset = m.attach.l - m.comp.l;
        if (!m.comp.deskIn || m.capsule) {
          const rail = f.phone ? 4 : 8;
          near(where, "the composer's start padding", m.comp.pl, rail, 0);
          near(where, "the composer's end padding", m.comp.pr, rail, 0);
          near(where, "Attach's inset from the composer's start against Send's from its end", inset, m.comp.r - m.send.r, 1);
        } else near(where, "the pal's pocket in the composer's start", m.comp.pl, 56, 0);
        if (!m.rest) assert.ok(m.chips.length >= (s.model ? 2 : 1), `${where}: the choice line's chips (${m.chips.map((c) => c.label).join(", ")})`);
        if (!m.rest && !(m.chips[0].l >= m.attach.r - 0.5 && m.chips[0].l <= m.attach.r + 12)) failed.push(`${where}: the first chip starts ${(m.chips[0].l - m.attach.r).toFixed(1)}px after Attach`);
        // One screen wherever it starts: Home's new thread and a project's new discussion hold the composer alike.
        if (s.name === "a project's new discussion") projectNew = m.comp;
        if (s.name === "a new Home discussion") {
          near(where, "the composer's middle against a project's new discussion's", m.comp.cx, projectNew.cx, 1);
          near(where, "the composer's top against a project's new discussion's", m.comp.t, projectNew.t, 1);
        }
        for (const c of m.chips) {
          near(where, `${c.label}: its tap height`, c.h, f.hit, 0.5);
          near(where, `${c.label}: its painted height`, c.clientH, f.pill, 0);
          // A 36 pill in a 44 tap: its ends 18 across and 22 down, so less the 4px clear edge they are 18px circles.
          if (f.hit > f.pill && c.radius !== "18px 22px") failed.push(`${where}: ${c.label}'s corner radius is ${c.radius}, not 18px 22px (round 18px ends on its 36px pill)`);
          // Never against the words over it, nor past Send.
          if (!(c.t + (c.h - c.clientH) / 2 >= m.words.b - 0.5)) failed.push(`${where}: ${c.label}'s painted pill drawn into the words`);
          if (m.send && c.r > m.send.l + 0.5) failed.push(`${where}: ${c.label} runs under Send`);
        }

        // The empty thread's intro, centred on the composer; none is drawn with capsules.
        if (s.intro && m.capsule) near(where, "the intro's width, with capsules", m.intro.w, 0, 0);
        else if (s.intro) {
          assert.ok(m.intro, `${where}: the intro`);
          near(where, "the intro's centre against the composer's", m.intro.cx, m.comp.cx, 1.5);
          assert.ok(m.intro.drawn.n >= 2, `${where}: the intro's pal and name`);
          near(where, "the intro's pal and name, centred together, against the composer's centre", m.intro.drawn.cx, m.comp.cx, 1.5);
          near(where, "the intro's pal-to-name gap", m.intro.gap, 6, 0);
        }

        if (s.drafts) {
          await draft("One line");
          const one = await measure(`${where}, one line`);
          assert.equal(one.rest, false, `${where}: words open it`);
          rows(`${where}, one line`, f, one);
          const lines = f.short ? 2 : 3;
          await draft(["The first line of a draft", "The second line", "The third line"].slice(0, lines).join("\n"));
          const three = await measure(`${where}, ${lines} lines`);
          rows(`${where}, ${lines} lines`, f, three);
          if (three.words.lines !== lines) failed.push(`${where}, ${lines} lines: the words drew ${three.words.lines} lines (${J(three.words)})`);
          if (three.words.overflow > 1) failed.push(`${where}, ${lines} lines: the words scroll ${three.words.overflow}px inside their box`);
          near(`${where}, ${lines} lines`, "the composer's growth against the words'", three.comp.h - one.comp.h, three.words.h - one.words.h, 1);
          near(`${where}, ${lines} lines`, "the lines the words grew by", three.words.h - one.words.h, (lines - 1) * one.words.lh, 2.5);
          await draft("");
          await app.run(`(document.activeElement?.blur?.(), true)`);
        }
      }
    }
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
    // What this is measured for: the thread at rest did stand in a narrow pane's composer, under a finger and a mouse.
    for (const name of ["narrow desktop 1000×800 mouse", "iPad portrait 834×1194 finger", "iPad landscape 1194×834 finger"]) if (!restedIn.includes(name)) failed.push(`${name}: no thread at rest had its owner's place in the composer (${restedIn.join(", ") || "on no frame"})`);
    assert.deepEqual(failed, [], "the composer's rows or the intro out of line");
  } catch (e) {
    if (failed.length) console.log(`failed[] at the error (${failed.length}):\n${failed.join("\n")}`);
    throw e;
  } finally {
    await app.close();
  }
});
