// A Select's value as a tooltip only while the pill cuts it short (#26944 Review 2, M1), in a headless Chrome on a real
// Settings page: an untruncated select carries no `title` (a screen reader would say its value twice: its value, then
// the same words as its description); squeezed until its words end in an ellipsis, a mouse coming over it finds them
// in the tooltip; given its room back, the tooltip goes. On the desktop by the select's own text against its padding,
// and under a finger (the phone's frame) by `.sel-v`, the words Select.tsx draws over the select there.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";

// The setup guide as it was is drawn only on a hub that does not offer the rebuilt one (`onboarding/flow/on.ts`): the
// demo's is told to leave that out.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "-onboarding_flow" });

const J = JSON.stringify;
const PAGES = ["#/settings/places", "#/settings/general", "#/settings/voice", "#/settings/updates", "#/settings/models"];
/** In the page: whether select `s` cuts its words short, by the page's own layout (never Select.tsx's canvas): under a
 * finger its `.sel-v` overflows; under a mouse its words, laid out in its font, outrun the room its padding leaves. */
const CUT_BY_LAYOUT = `((s) => {
  const v = s.parentElement.querySelector(':scope>.sel-v');
  if (v && v.getClientRects().length) return v.scrollWidth > v.clientWidth;
  const cs = getComputedStyle(s);
  const m = document.createElement('span');
  m.style.cssText = 'position:absolute;visibility:hidden;white-space:pre;font:' + (cs.font || [cs.fontStyle, cs.fontWeight, cs.fontSize + '/' + cs.lineHeight, cs.fontFamily].join(' '));
  m.textContent = s.selectedOptions[0]?.textContent ?? '';
  document.body.append(m);
  const words = m.getBoundingClientRect().width;
  m.remove();
  // By its fractional width, as Select.tsx measures it: clientWidth rounds down, and a select as wide as its words
  // (field-sizing) would read them as cut short.
  return words > s.getBoundingClientRect().width - parseFloat(cs.borderLeftWidth) - parseFloat(cs.borderRightWidth) - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight) + 0.5;
})`;
const VISIBLE = `[...document.querySelectorAll('.sel.pd-sel>select')].filter((s) => s.getClientRects().length && (s.selectedOptions[0]?.textContent ?? '').trim().length > 3)`;

for (const view of [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "phone", width: 390, height: 844, finger: true },
]) {
  test(`${view.name} ${view.width}x${view.height}: a Select's title only while its value is cut short`, async (t) => {
    const app = await openApp({ width: view.width, height: view.height, hover: !view.finger, signal: t.signal });
    try {
      if (view.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      let found = null;
      for (const hash of PAGES) {
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${hash}` });
        try {
          await app.until(`location.hash === ${J(hash)} && ${VISIBLE}.length > 0`, 15_000);
          found = hash;
          break;
        } catch {
          // no select with words on this page: the next
        }
      }
      assert.ok(found, `a visible Select on one of ${PAGES.join(", ")}`);
      assert.equal(await app.run(`matchMedia('(pointer: coarse)').matches`), view.finger, "the pointer took");
      // Under a finger the first select's words are its `.sel-v` (the branch Select.tsx measures there), never a hidden one.
      if (view.finger) assert.equal(await app.run(`${VISIBLE}[0].parentElement.querySelector(':scope>.sel-v')?.getClientRects().length > 0`), true, `${found}: the chosen select's .sel-v is shown`);
      // Nothing on these pages passes its own `title`: an untruncated select has none.
      const titled = await app.run(`${VISIBLE}.filter((s) => s.hasAttribute('title')).map((s) => s.getAttribute('title'))`);
      assert.deepEqual(titled, [], `${found}: no untruncated select carries a title`);
      // Every visible select, a mouse over it and away: a title exactly when the page's layout cuts its words short.
      const each = await app.run(`(() => {
        const cut = ${CUT_BY_LAYOUT};
        return ${VISIBLE}.map((s) => {
          const want = cut(s);
          s.dispatchEvent(new PointerEvent('pointerenter', { pointerType: 'mouse' }));
          return { words: s.selectedOptions[0].textContent, want, s };
        }).map(({ words, want, s }) => ({ words, want, title: s.getAttribute('title') }));
      })()`);
      await new Promise((r) => setTimeout(r, 200));
      const wrong = await app.run(`(() => {
        const cut = ${CUT_BY_LAYOUT};
        return ${VISIBLE}.filter((s) => (s.getAttribute('title') === s.selectedOptions[0].textContent) !== cut(s) || (s.hasAttribute('title') && s.getAttribute('title') !== s.selectedOptions[0].textContent)).map((s) => ({ words: s.selectedOptions[0].textContent, cut: cut(s), title: s.getAttribute('title') }));
      })()`);
      assert.deepEqual(wrong, [], `${found}: hovered, a title only on a select its layout cuts short (${JSON.stringify(each.map((e) => e.words))})`);
      await app.run(`${VISIBLE}.forEach((s) => s.dispatchEvent(new PointerEvent('pointerleave', { pointerType: 'mouse' }))); true`);
      await app.until(`${VISIBLE}.every((s) => !s.hasAttribute('title'))`, 5_000);
      await app.run(`(() => {
        const st = document.createElement('style');
        st.id = 'sel-title-clip';
        st.textContent = '[data-tclip],[data-tclip]>select{max-width:56px !important;min-width:0 !important;width:56px !important}';
        document.head.append(st);
        const s = ${VISIBLE}[0];
        s.setAttribute('data-tsel', '');
        s.dispatchEvent(new PointerEvent('pointerenter', { pointerType: 'mouse' }));
      })()`);
      const SEL = `document.querySelector('select[data-tsel]')`;
      const words = await app.run(`${SEL}.selectedOptions[0].textContent`);
      // Hovered with its room: still no title.
      await new Promise((r) => setTimeout(r, 200));
      assert.equal(await app.run(`${SEL}.getAttribute('title')`), null, `${found}: "${words}" fits, so no title`);
      // Squeezed: its words in the tooltip.
      await app.run(`(() => { const s = ${SEL}; s.parentElement.setAttribute('data-tclip', ''); s.offsetWidth; s.dispatchEvent(new PointerEvent('pointerenter', { pointerType: 'mouse' })); })()`);
      await app.until(`${SEL}.getAttribute('title') === ${J(words)}`, 5_000);
      // Its room back: the tooltip goes.
      await app.run(`(() => { const s = ${SEL}; s.parentElement.removeAttribute('data-tclip'); s.offsetWidth; s.dispatchEvent(new PointerEvent('pointerenter', { pointerType: 'mouse' })); })()`);
      await app.until(`!${SEL}.hasAttribute('title')`, 5_000);
    } finally {
      await app.close();
    }
  });
}

// #26944 Step 4b: the harness API-provider pill (Auth.tsx's `hx-sel`, on a harness's page) holding a long custom
// provider's name. Under a mouse its select was capped at 320px while the pill itself measured the name's whole width
// (`field-sizing:content`), so the chevron stood ~95px past the select. At every frame, Ink and Paper, left to right
// and right to left: the pill is the select's width (at most 320px), its chevron inside the select's pill, nothing
// scrolls sideways, and the pill says the provider's name. `PILL_SHOTS=<dir>` keeps a picture of each frame.
// Step 4c: the pill flush at its row's end (the end's own and the row's, and every row's end in its column), never
// 120px short of it on the desktop, where the row's end once held the name's whole width open; a short name's pill its
// own width, flush the same. The desktop's frame is a mouse said outright (`pointer: fine`, `hover: hover`).
const LONG_PROVIDER = "Example Long Custom API Provider for the Entire Research Team";
const HX_VIEWS = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
const HX_RTL = {
  attr: [`document.documentElement.dir = 'rtl'; true`, `document.documentElement.removeAttribute('dir'); true`],
  css: [`document.documentElement.style.direction = 'rtl'; true`, `document.documentElement.style.removeProperty('direction'); true`],
};
/** The provider pill under `root` (a page's own mount; left out, the first on the page). */
const hxIn = (root = "") => `document.querySelector(${J(`${root} .hx-api .sel.pd-sel.hx-sel`.trim())})`;
const HX = hxIn();
const hxGeometry = (hx) => `(() => {
  const wrap = ${hx};
  const sel = wrap.querySelector(':scope>select');
  const ic = wrap.querySelector(':scope>.ic');
  const v = wrap.querySelector(':scope>.sel-v');
  const box = (e) => { const r = e.getBoundingClientRect(); return { left: r.left, right: r.right, width: r.width }; };
  // The inline end: the right edge left to right, the left edge right to left.
  const end = wrap.closest('.u-row-e');
  const row = end.closest('.u-row');
  const rtl = getComputedStyle(row).direction === 'rtl';
  const edge = (e) => { const r = e.getBoundingClientRect(); return rtl ? r.left : r.right; };
  const rr = row.getBoundingClientRect();
  const rs = getComputedStyle(row);
  const rowEnd = rtl ? rr.left + parseFloat(rs.borderLeftWidth) + parseFloat(rs.paddingLeft) : rr.right - parseFloat(rs.borderRightWidth) - parseFloat(rs.paddingRight);
  // Every other one-line row in the pill's column (the same left and right edges; a phone's row whose end wraps under
  // its words, on the start edge, aside): where its own end stops.
  const col = row.closest('.u-set-col, .acx, .s10g') ?? document.body;
  const mid = (r) => r.top + r.height / 2;
  const siblings = [...col.querySelectorAll('.u-row')]
    .filter((o) => o !== row && o.getClientRects().length && Math.abs(o.getBoundingClientRect().left - rr.left) < 1.5 && Math.abs(o.getBoundingClientRect().right - rr.right) < 1.5)
    .map((o) => o.querySelector(':scope>.u-row-e'))
    .filter((e) => e && e.getClientRects().length && Math.abs(mid(e.getBoundingClientRect()) - mid(e.parentElement.getBoundingClientRect())) < 4)
    .map((e) => ({ name: e.parentElement.querySelector('.u-row-n')?.textContent ?? '', end: edge(e) }));
  return {
    ends: { pill: edge(wrap), end: edge(end), row: rowEnd, rtl, siblings },
    wrap: box(wrap),
    sel: box(sel),
    ic: ic && ic.getClientRects().length ? box(ic) : null,
    words: sel.selectedOptions[0]?.textContent ?? '',
    shown: v && v.getClientRects().length ? v.textContent : null,
    direction: getComputedStyle(wrap).direction,
    scroll: document.documentElement.scrollWidth,
    inner: window.innerWidth,
  };
})()`;
const HX_GEOMETRY = hxGeometry(HX);
/** Where the pill's inline end stands against its row's (1.5px either way): one line per miss, for `bad`. */
const flushMisses = (at, e) => {
  const out = [];
  if (Math.abs(e.pill - e.end) > 1.5) out.push(`${at}: pill ends at ${e.pill}, its row's end at ${e.end}`);
  if (Math.abs(e.pill - e.row) > 1.5) out.push(`${at}: pill ends at ${e.pill}, its row at ${e.row}`);
  for (const o of e.siblings) if (Math.abs(e.pill - o.end) > 1.5) out.push(`${at}: pill ends at ${e.pill}, ${J(o.name)}'s end at ${o.end}`);
  return out;
};
/** A desktop's mouse, said outright; a finger, as a phone or an iPad gives it. */
const pointerOf = (finger) =>
  finger
    ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }]
    : [{ name: "hover", value: "hover" }, { name: "pointer", value: "fine" }, { name: "any-hover", value: "hover" }, { name: "any-pointer", value: "fine" }];

test("the harness API-provider pill with a long custom provider: its chevron inside its select at every frame (#26944)", async (t) => {
  const app = await openApp({ hover: true, signal: t.signal });
  try {
    assert.equal(LONG_PROVIDER.length, 61);
    const answer = (name, args) => app.run(`__pill.the().send(${J(name)}, ${J(args)}).answer.then((a) => ({ ok: !!a.ok, reason: a.reason ?? null }))`);
    // OpenCode added (the demo may have it already), a custom provider by the long name on it, OpenCode on that provider.
    await answer("harness.add", { name: "opencode", version: "1" });
    const added = await answer("api_provider.add", { name: LONG_PROVIDER, label: LONG_PROVIDER, preset: "custom", base_url: "https://router.example/v1", wire: "openai_compatible", models: { "gpt-6-sol": "" }, harnesses: ["opencode"], verify: false, key: "demo-long-provider" });
    assert.ok(added.ok, `api_provider.add: ${J(added)}`);
    const auth = await answer("harness.set_auth", { harness: "opencode", mode: "api", provider: LONG_PROVIDER });
    assert.ok(auth.ok, `harness.set_auth: ${J(auth)}`);
    const shots = process.env.PILL_SHOTS;
    if (shots) (await import("node:fs")).mkdirSync(shots, { recursive: true });
    const bad = [];
    for (const v of HX_VIEWS) {
      await app.send("Emulation.setTouchEmulationEnabled", v.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      await app.send("Emulation.setEmulatedMedia", { features: pointerOf(v.finger) });
      await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height: v.height, deviceScaleFactor: 0, mobile: v.width <= 600 });
      for (const mode of ["ink", "paper"]) {
        const hash = "#/settings/models/opencode";
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}${hash}` });
        await app.until(`document.documentElement.dataset.mode === ${J(mode)} && location.hash === ${J(hash)} && ${HX}?.querySelector('select')?.selectedOptions[0]?.textContent === ${J(LONG_PROVIDER)}`, 30_000);
        assert.equal(await app.run(`matchMedia('(pointer: coarse)').matches`), v.finger, `${v.name} ${mode}: the pointer took`);
        assert.equal(await app.run(`matchMedia('(pointer: fine)').matches && matchMedia('(hover: hover)').matches`), !v.finger, `${v.name} ${mode}: a mouse exactly on the desktop`);
        await new Promise((r) => setTimeout(r, 300));
        for (const [way, [on, off]] of [["ltr", ["true", "true"]], ...Object.entries(HX_RTL)]) {
          await app.run(on);
          await new Promise((r) => setTimeout(r, 200));
          const g = await app.run(HX_GEOMETRY);
          const at = `${v.name} ${mode} ${way}`;
          if (way !== "ltr" && g.direction !== "rtl") bad.push(`${at}: not right to left (${g.direction})`);
          if (g.wrap.width > 320.5) bad.push(`${at}: pill ${g.wrap.width}px wide, past 320`);
          if (Math.abs(g.wrap.width - g.sel.width) > 1.5) bad.push(`${at}: pill ${g.wrap.width}px, its select ${g.sel.width}px`);
          if (!g.ic) bad.push(`${at}: no chevron`);
          else if (g.ic.left < g.sel.left - 0.5 || g.ic.right > g.sel.right + 0.5) bad.push(`${at}: chevron ${g.ic.left}..${g.ic.right} outside its select ${g.sel.left}..${g.sel.right}`);
          if (g.scroll > g.inner) bad.push(`${at}: the page scrolls sideways ${g.scroll}>${g.inner}`);
          if (g.words !== LONG_PROVIDER) bad.push(`${at}: the select holds ${J(g.words)}`);
          if (v.finger && g.shown !== LONG_PROVIDER) bad.push(`${at}: the pill says ${J(g.shown)}`);
          if (way !== "ltr" && !g.ends.rtl) bad.push(`${at}: its row not right to left`);
          bad.push(...flushMisses(at, g.ends));
          console.log(`${at}: pill ${g.wrap.width}px, ends ${J(g.ends)}`);
          if (shots && way !== "css") {
            await app.run(`${HX}.scrollIntoView({ block: 'center' }); true`);
            await app.shot(`${shots}/hx-sel-${v.name}-${mode}-${way}.png`);
          }
          await app.run(off);
        }
      }
    }
    // #34309 m1: the same pill on onboarding's own mount (HarnessesStep.tsx's `.stk.s10g.acx` under OpenCode's open
    // row, a narrower column than Settings'), on the desktop: the long name capped, its chevron inside, flush at its
    // row's end left to right and right to left.
    const ONB = hxIn(".onb .onb-hr[data-harness=opencode]");
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
    await app.send("Emulation.setEmulatedMedia", { features: pointerOf(false) });
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=ink#/onboarding/harnesses` });
    const ocRow = `document.querySelector('.onb .onb-hr[data-harness=opencode]')`;
    await app.until(`location.hash === '#/onboarding/harnesses' && !!${ocRow}?.querySelector('.onb-hb')`, 30_000);
    if ((await app.run(`${ocRow}.querySelector('.onb-hb').getAttribute('aria-expanded')`)) !== "true") await app.run(`${ocRow}.querySelector('.onb-hb').click(); true`);
    await app.until(`${ONB}?.querySelector('select')?.selectedOptions[0]?.textContent === ${J(LONG_PROVIDER)}`, 30_000);
    assert.ok(await app.run(`!!${ONB}.closest('.stk.s10g.acx')`), "onboarding's mount: the pill in HarnessesStep's .stk.s10g.acx");
    await new Promise((r) => setTimeout(r, 300));
    for (const [way, [on, off]] of [["ltr", ["true", "true"]], ["attr", HX_RTL.attr]]) {
      await app.run(on);
      await new Promise((r) => setTimeout(r, 200));
      const g = await app.run(hxGeometry(ONB));
      const at = `onboarding desktop ${way}`;
      if (way !== "ltr" && !g.ends.rtl) bad.push(`${at}: its row not right to left`);
      if (g.wrap.width > 320.5) bad.push(`${at}: pill ${g.wrap.width}px wide, past 320`);
      if (Math.abs(g.wrap.width - g.sel.width) > 1.5) bad.push(`${at}: pill ${g.wrap.width}px, its select ${g.sel.width}px`);
      if (!g.ic) bad.push(`${at}: no chevron`);
      else if (g.ic.left < g.sel.left - 0.5 || g.ic.right > g.sel.right + 0.5) bad.push(`${at}: chevron ${g.ic.left}..${g.ic.right} outside its select ${g.sel.left}..${g.sel.right}`);
      if (g.scroll > g.inner) bad.push(`${at}: the page scrolls sideways ${g.scroll}>${g.inner}`);
      if (g.words !== LONG_PROVIDER) bad.push(`${at}: the select holds ${J(g.words)}`);
      bad.push(...flushMisses(at, g.ends));
      console.log(`${at}: pill ${g.wrap.width}px, ends ${J(g.ends)}`);
      if (shots) {
        await app.run(`${ONB}.scrollIntoView({ block: 'center' }); true`);
        await app.shot(`${shots}/hx-sel-onboarding-desktop-ink-${way}.png`);
      }
      await app.run(off);
    }
    // A short name on the desktop: the pill its own width, flush at the row's end all the same.
    const SHORT = "Lab";
    const short = await answer("api_provider.add", { name: SHORT, label: SHORT, preset: "custom", base_url: "https://lab.example/v1", wire: "openai_compatible", models: { "gpt-6-sol": "" }, harnesses: ["opencode"], verify: false, key: "demo-short-provider" });
    assert.ok(short.ok, `api_provider.add: ${J(short)}`);
    const onShort = await answer("harness.set_auth", { harness: "opencode", mode: "api", provider: SHORT });
    assert.ok(onShort.ok, `harness.set_auth: ${J(onShort)}`);
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
    await app.send("Emulation.setEmulatedMedia", { features: pointerOf(false) });
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=ink#/settings/models/opencode` });
    await app.until(`location.hash === '#/settings/models/opencode' && ${HX}?.querySelector('select')?.selectedOptions[0]?.textContent === ${J(SHORT)}`, 30_000);
    await new Promise((r) => setTimeout(r, 300));
    for (const [way, [on, off]] of [["ltr", ["true", "true"]], ["attr", HX_RTL.attr]]) {
      await app.run(on);
      await new Promise((r) => setTimeout(r, 200));
      const g = await app.run(HX_GEOMETRY);
      const at = `desktop short ${way}`;
      if (g.wrap.width > 160) bad.push(`${at}: a ${SHORT} pill ${g.wrap.width}px wide`);
      bad.push(...flushMisses(at, g.ends));
      console.log(`${at}: pill ${g.wrap.width}px, ends ${J(g.ends)}`);
      await app.run(off);
    }
    assert.deepEqual(bad, [], bad.join("\n"));
  } finally {
    await app.close();
  }
});
