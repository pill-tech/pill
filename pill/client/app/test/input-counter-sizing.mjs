// What `input-counter-sizing-live.test.mjs` and `input-counter-sizing-shots.mjs` share (waves/active #26945,
// itm_01MA59VER0SYFA4QN213KPSX9P): the owner's iPad report "input and counter input both are so poorly sized relative
// to everything else" (Settings, Places, a cloud sandbox provider: Search warm bases, Max jobs at once, and the
// disabled Previous drawn as "( < )"). A world that has every one of them (a heavy-job provider at 60 jobs with two
// pages of warm bases, the Studio server's place waiting before the next place), the pages of the Step 0 inventory, how
// each is reached at a size and pointer, and MEASURE: each count's, search's and field's painted pill, its targets and
// its type, and the disabled pager press's outline, read from the page; `faults` says what is wrong in one reading.

import { execFileSync } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { PHONE_MAX } from "./browser.mjs";
import { TEAM } from "./np-team.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const J = JSON.stringify;
export const wait = (ms) => new Promise((r) => setTimeout(r, ms));

export const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
  } catch (e) {
    return JSON.parse(String(e.stdout || "{}") || "{}");
  }
};
export const rows = (hub, kind) => {
  const o = JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString());
  return (Array.isArray(o) ? o : (o?.result ?? [])).map((r) => r?.row ?? r);
};

// The four surfaces of the gate (engineering/ui-quality-gate): the desktop's mouse, an iPad held both ways and a phone,
// each under a finger.
export const VIEWS = [
  { view: "desktop", width: 1440, height: 900, finger: false },
  { view: "ipad-landscape", width: 1194, height: 834, finger: true },
  { view: "ipad-portrait", width: 834, height: 1194, finger: true },
  { view: "phone", width: 390, height: 844, finger: true },
];

// A provider that lists sandboxes, counts them and keeps warm bases: two pages of each, so each list's Previous is off.
const PLUGIN = `#!/bin/sh
here=$(dirname "$0")
case "$1" in
  describe) printf '%s\\n' '{"api":1,"name":"Home Sandbox","secrets":[],"create":["project","ttl"],"fields":{"active_count":true,"live_sandboxes":true,"stop_action":true,"resources":true,"warm_bases":true,"image":true,"age":true}}' ;;
  list) cat "$here/items.json" ;;
  count) cat "$here/count.json" ;;
  warm) cat "$here/warm.json" ;;
  status) printf '{"id":"%s","state":"running"}\\n' "$3" ;;
  *) printf '%s\\n' '{"error":{"code":"unsupported"}}'; exit 3 ;;
esac
`;

/** The world the pages are read in, on top of the demo's: returns the ids the routes need. */
export function seed(app) {
  const dir = mkdtempSync(join(tmpdir(), "pill-input-sizing-"));
  const plugin = join(dir, "home", "pill-sandbox-home");
  mkdirSync(dirname(plugin), { recursive: true });
  writeFileSync(plugin, PLUGIN);
  chmodSync(plugin, 0o755);
  const now = Date.now();
  const items = Array.from({ length: 14 }, (_, i) => ({ id: `bx_home${String(i + 1).padStart(2, "0")}`, name: `build-${String(i + 1).padStart(2, "0")}`, vcpu: [2, 4, 8][i % 3], mem_gb: [4, 8, 16][i % 3], image: "ubuntu-24.04", up_s: 300 + i * 420 }));
  writeFileSync(join(dirname(plugin), "items.json"), J({ sandboxes: items, next: null }));
  writeFileSync(join(dirname(plugin), "count.json"), J({ active: items.length }));
  const bases = ["node-24", "rust-1.92", "python-3.14", "go-1.26", "pill-rust", "bun-1.3", "deno-2.6", "java-25", "ruby-3.5", "php-8.5", "dotnet-10", "elixir-1.19", "swift-6.2", "zig-0.15"];
  writeFileSync(join(dirname(plugin), "warm.json"), J({ bases: bases.map((name, i) => ({ name, state: "ready", gb: 1.5 + i * 0.4, saved_at: now - (i + 1) * 3_600_000 })), next: null }));
  const added = cmd(app.hub, "sandbox_provider.add", { kind: "custom", name: "Home Sandbox", plugin, use_for_heavy_jobs: true });
  if (added.ok !== true) throw new Error(`Home Sandbox not added: ${J(added)}`);
  const provider = rows(app.hub, "workspace")[0].sandbox_providers.find((p) => p.name === "Home Sandbox")?.id;
  const set = cmd(app.hub, "sandbox_provider.update", { provider, max_jobs: 60 });
  if (set.ok !== true) throw new Error(`Max jobs not set: ${J(set)}`);
  const studio = rows(app.hub, "node").find((n) => n.name === "Studio server" && !n.revoked)?.id ?? null;
  const place = rows(app.hub, "place").find((p) => p.node === studio);
  if (place) cmd(app.hub, "place.update", { place: place.id, at_once: 12, when_full: { then: "queue_then_next", minutes: 5 } });
  const project = rows(app.hub, "project").find((p) => !p.archived && !p.deleted)?.id ?? null;
  // A role above 999, set elsewhere: its At once reads as ui-sdk's box writes it ("1,500"), at rest under a finger too.
  const big = rows(app.hub, "role").find((r) => r.name === "Tester" && r.scope?.project === project) ?? null;
  if (big) {
    const sent = cmd(app.hub, "role.update", { role: big.id, at_once: 1500 });
    if (sent.ok !== true) throw new Error(`Tester's At once not set: ${J(sent)}`);
  }
  return { provider, studio, project, big: big?.id ?? null };
}

const PAGE = `!!document.querySelector('.us-page #us-t')?.textContent`;
const ROW = (name) => `[...document.querySelectorAll('.us-page .us-rows > li, .u-sheet .us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;

/** The Step 0 inventory (#26945): each page by its address and what says it is drawn, then what is opened on it. */
export const ROUTES = (ids) => [
  { name: "provider", hash: `#/settings/places/sandboxes/${ids.provider}`, ready: `${PAGE} && !!${ROW("Max jobs at once")}?.querySelector('.us-step') && document.querySelectorAll('.us-page .sbxf .fld.srch').length >= 2 && !!document.querySelector('.us-page .ppg .ppn[aria-disabled="true"]')` },
  // The same page with Warm bases (the owner's screenshot: its search right under the disabled Previous) in sight.
  { name: "provider-warm", hash: `#/settings/places/sandboxes/${ids.provider}`, ready: `${PAGE} && !!document.querySelector('.us-page section.us-sec[data-sec-name="Warm bases"] .ppg')`, show: `.us-page section.us-sec[data-sec-name="Active"] .ppg` },
  { name: "provider-jobs", hash: `#/settings/places/sandboxes/${ids.provider}`, ready: `${PAGE} && !!${ROW("Max jobs at once")}?.querySelector('.us-step')`, show: `.us-page section.us-sec[data-sec-name="Jobs"]` },
  ...(ids.studio ? [{ name: "machine", hash: `#/settings/places/${ids.studio}`, ready: `${PAGE} && !!${ROW("At once")}?.querySelector('.nst') && !!${ROW("Wait, minutes")}?.querySelector('.us-step')`, show: `.us-page .pao` }] : []),
  // Settings' own search: in the sidebar beside a page, and on the phone its root's.
  { name: "settings", hash: "#/settings", ready: `!!document.querySelector('.u-search')` },
  { name: "general", hash: "#/settings/general", ready: `${PAGE} && !!document.querySelector('.us-page')` },
  { name: "snooze", hash: "#/settings/general/snooze/hour", ready: `${PAGE} && !!${ROW("Amount")}?.querySelector('.us-step')` },
  // The interval's Label, a kit field in a sheet (LText).
  { name: "snooze-label-sheet", hash: "#/settings/general/snooze/hour", ready: `${PAGE} && !!${ROW("Label")}`, open: `(${ROW("Label")}).querySelector('button.us-row, .us-row').click()`, opened: `!!document.querySelector('.u-sheet input.u-input')`, blur: true },
  // A long choice's sheet: its search stays at the list's top (`.u-sheet-b > .u-search`).
  { name: "days-sheet", hash: "#/settings/general", ready: `${PAGE} && ${ROW("Days begin in")}?.querySelector('button.us-row')?.disabled === false`, open: `(${ROW("Days begin in")}).querySelector('button.us-row, .us-row').click()`, opened: `!!document.querySelector('.u-sheet .u-sheet-b > .u-search')`, blur: true },
  { name: "integrations", hash: "#/settings/integrations", ready: `${PAGE} && !!document.querySelector('.us-page .u-search')` },
  ...(ids.project ? [{ name: "roles", hash: `#/p/${ids.project}/roles`, ready: `!!document.querySelector('.rlp .nst')`, page: ".rlp" }] : []),
  // Its opener's own chunk loads after the page: pressed before it is there, nothing opens.
  { name: "new-project", hash: "", ready: `typeof __pill !== 'undefined' && !!(document.querySelector('.rail button.npr') || window.__pillNewProject)`, page: ".np-sh", open: `(document.querySelector('.rail button.npr') ? (document.querySelector('.rail button.npr').click(), true) : (window.__pillNewProject?.open(), true))`, opened: `${TEAM} && !!document.querySelector('.u-sheet.np-sh .nst')`, blur: true },
];

/** A finger or a mouse, then the page at that size and mode, waited on until it is drawn (uux-coarse-fit.mjs's `at`). */
export async function at(app, { width, height, finger, mode, hash, ready, still = false }) {
  if ((app.touch ?? false) !== !!finger) {
    await app.send("Emulation.setTouchEmulationEnabled", finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    app.touch = !!finger;
  }
  const media = (hover, pointer) => [
    { name: "hover", value: hover },
    { name: "pointer", value: pointer },
    { name: "any-hover", value: hover },
    { name: "any-pointer", value: pointer },
  ];
  await app.send("Emulation.setEmulatedMedia", { features: [...(finger ? media("none", "coarse") : media("hover", "fine")), ...(still ? [{ name: "prefers-reduced-motion", value: "reduce" }] : [])] });
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: width <= PHONE_MAX });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}${hash}` });
  await app.until(`document.documentElement.dataset.mode === ${J(mode)} && typeof __pill !== 'undefined'`, 30_000);
  if (ready) await app.until(ready, 30_000);
  await app.run(`document.fonts.ready.then(() => true)`);
  await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
}

/** Opens what a route opens (a sheet), then leaves no field focused so each reads at rest. */
export async function opened(app, r) {
  if (r.open) {
    await app.run(`(() => { ${r.open}; return true; })()`);
    await app.until(r.opened, 15_000);
    await wait(450);
  }
  if (r.blur) await app.run(`(() => { document.activeElement?.blur?.(); return true; })()`);
  if (r.show) await app.run(`(() => { document.querySelector(${J(r.show)})?.scrollIntoView({ block: 'start' }); return true; })()`);
  await wait(200);
}

/**
 * Each count (`.us-step`, `.nst`), search (`.u-search`, `.fld.srch`), one-line field (`input.u-input`, `.fld`) and
 * disabled pager press (`.ppn`) in sight: its box, its painted pill (the box less its clear border), its targets and
 * where they lie, its type and its overlay. `probe`: the first count's box is given 10000 a moment, to see it unclipped.
 */
export const MEASURE = (scope = ".us-page, .u-sheet, .rlp, .np-sh") => `(() => {
  const r = (e) => e.getBoundingClientRect();
  const cs = (e, p) => getComputedStyle(e, p);
  const px = (v) => parseFloat(v) || 0;
  const shown = (e) => !!e && e.getClientRects().length > 0 && cs(e).display !== 'none' && cs(e).visibility !== 'hidden';
  const roots = [...document.querySelectorAll(${J(scope)})];
  const all = (sel) => [...new Set(roots.flatMap((s) => [...s.querySelectorAll(sel), ...(s.matches(sel) ? [s] : [])]))].filter(shown);
  const box = (e) => { const b = r(e), s = cs(e); const bt = px(s.borderTopWidth), bb = px(s.borderBottomWidth), bl = px(s.borderLeftWidth), br = px(s.borderRightWidth); return { w: +b.width.toFixed(1), h: +b.height.toFixed(1), paintedW: +(b.width - bl - br).toFixed(1), paintedH: +(b.height - bt - bb).toFixed(1), clip: s.backgroundClip, radius: s.borderRadius }; };
  const over = (a, b) => { const x = Math.min(a.right, b.right) - Math.max(a.left, b.left), y = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top); return x > 0.5 && y > 0.5 ? +(x * y).toFixed(1) : 0; };
  const steps = all('.us-step, .nst').map((st) => {
    const n = st.querySelector('input');
    const v = st.querySelector('.us-step-v, .nst-v');
    const presses = [...st.querySelectorAll(':scope > .u-ib, .nst-b')].filter(shown);
    const targets = [...presses.slice(0, 1), n, ...presses.slice(1)].filter(Boolean).map((e) => ({ e, b: r(e) }));
    let overlap = 0;
    for (let i = 0; i < targets.length; i++) for (let j = i + 1; j < targets.length; j++) overlap += over(targets[i].b, targets[j].b);
    const nb = n ? r(n) : null, vb = v && shown(v) ? r(v) : null;
    const ic = presses[0]?.querySelector('svg');
    return {
      kind: st.matches('.nst') ? 'nst' : 'us-step',
      where: st.closest('.rlp') ? 'roles' : st.closest('.np-sh') ? 'new-project' : st.closest('.u-sheet') ? 'sheet' : 'page',
      row: st.closest('li')?.querySelector('.us-row-n')?.textContent.trim() ?? '',
      ...box(st),
      targets: targets.map((t) => ({ w: +t.b.width.toFixed(1), h: +t.b.height.toFixed(1) })),
      overlap,
      inside: targets.every((t) => t.b.top >= r(st).top - 0.5 && t.b.bottom <= r(st).bottom + 0.5),
      value: n?.value ?? '',
      inputFont: n ? px(cs(n).fontSize) : 0,
      fill: n ? cs(n).webkitTextFillColor : '',
      clipped: n ? n.scrollWidth > n.clientWidth + 1 : false,
      overlay: vb ? { text: v.textContent.trim(), font: px(cs(v).fontSize), nums: cs(v).fontVariantNumeric, events: cs(v).pointerEvents, hidden: v.getAttribute('aria-hidden'), dx: +Math.abs((vb.left + vb.right) / 2 - (nb.left + nb.right) / 2).toFixed(1), dy: +Math.abs((vb.top + vb.bottom) / 2 - (nb.top + nb.bottom) / 2).toFixed(1), fits: v.scrollWidth <= Math.max(vb.width, nb.width) + 1 } : null,
      icon: ic ? Math.round(r(ic).width) : null,
      // At a ledger row's end: how far the painted pill's end lies from the row end's edge (0: on the column's edge).
      endGap: st.parentElement?.matches('.us-row-e') ? +(r(st.parentElement).right - (r(st).right - px(cs(st).borderRightWidth))).toFixed(1) : null,
    };
  });
  // The kit's search wherever it is drawn (Settings' sidebar too); an older pill's in the pages read.
  // Files' filter and Move to's find (.fx-find, .mvt-find) and the Deliverables search (.dlx-q) keep their own (#26945 P2-3): read apart, never as Settings'.
  const searches = [...new Set([...document.querySelectorAll('.u-search:not(.fx-find, .mvt-find, .dlx-q)'), ...all('.fld.srch')])].filter(shown).map((s) => {
    const i = s.querySelector('input');
    const ib = i ? r(i) : null;
    return { kind: s.matches('.u-search') ? 'u-search' : 'fld.srch', where: s.closest('.u-sheet-b') ? 'sheet-sticky' : s.closest('.sbxf') ? 'sbxf' : s.closest('.um-int-top') ? 'integrations' : s.closest('.us-page') ? 'page' : 'side', ...box(s), inputH: ib ? +ib.height.toFixed(1) : 0, inputFont: i ? px(cs(i).fontSize) : 0, placeholder: i ? px(cs(i, '::placeholder').fontSize) : 0, after: s.closest('.u-sheet-b') ? { h: px(cs(s, '::after').height), radius: cs(s, '::after').borderTopLeftRadius, own: cs(s).backgroundColor } : null, colW: s.parentElement ? Math.round(r(s.parentElement).width) : 0 };
  });
  const fields = all('input.u-input:not(.us-step-n, .np-name), .fld:not(.srch)').filter((f) => !f.closest('.us-step, .nst') && !f.querySelector('textarea')).map((f) => {
    const i = f.matches('input') ? f : f.querySelector('input');
    const code = f.matches('.mono, .fld.cd') || !!f.closest('.fld.cd');
    return { kind: f.matches('input') ? 'u-input' : 'fld', code, ...box(f), inputH: i ? +r(i).height.toFixed(1) : 0, inputFont: i ? px(cs(i).fontSize) : 0, placeholder: i && i.placeholder ? px(cs(i, '::placeholder').fontSize) : null, placeholderFace: i && i.placeholder ? cs(i, '::placeholder').fontFamily : null, face: i ? cs(i).fontFamily : null };
  });
  // New project's name: one height with its icon tile, its placeholder the size of its own (the title's) words (P1-1).
  const names = all('.np-id > input.np-name').map((n) => { const tile = n.parentElement.querySelector('.np-tile'); return { h: +r(n).height.toFixed(1), paintedH: box(n).paintedH, tileH: tile ? +r(tile).height.toFixed(1) : null, font: px(cs(n).fontSize), placeholder: px(cs(n, '::placeholder').fontSize) }; });
  // A sheet's foot and a Settings confirm's (drawn in the top layer, outside the page): their buttons' box and painted pill.
  const feet = [...document.querySelectorAll('.u-sheet-f > :is(.u-btn,.btn), .pcf .pcfb > :is(.u-btn,.btn)')].filter(shown).map((b) => ({ text: b.textContent.trim().slice(0, 40), ...box(b) }));
  const pager = all('.ppg .ppn[aria-disabled="true"], .ppg .ppn[data-disabled], .ppg .ppn:disabled').map((p) => { const s = cs(p); return { ...box(p), shadow: s.boxShadow, borderL: s.borderLeftWidth + ' ' + s.borderLeftColor, borderR: s.borderRightWidth + ' ' + s.borderRightColor }; });
  // The page's boxes that scroll sideways (sandbox-lifecycle-ui's "nothing runs past the phone's width"): a count's
  // pill reaching past its row made the row, its section and its column scroll (itm_01MADZNWNMW0VQ8HEWBYQ4ZFF2). A
  // control's tap area drawn past its box (a switch's transparent ::before) is no content running past, nor is a mouse's
  // row fill (settings-lineless.css: .us-row::before, drawn 8 past the column's edges by design, a paint without
  // presses): left out while the boxes are measured, and only then.
  const off = document.createElement('style');
  off.textContent = '.us-page :is(button, [role=switch], .inf, .us-row)::before { content: none !important; }';
  document.head.append(off);
  const boxes = [...document.querySelectorAll('.us-page, .us-page .u-body, .us-page .us-col, .us-page .us-sec, .us-page .us-rows')].filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => { const end = r(e).right; return { box: String(e.className).trim(), sec: e.closest('section')?.dataset.secName ?? null, scroll: e.scrollWidth, client: e.clientWidth, past: [...e.querySelectorAll('*')].filter((c) => c.getClientRects().length && r(c).right > end + 1).slice(-3).map((c) => c.tagName.toLowerCase() + '.' + String(c.className?.baseVal ?? c.className ?? '').trim().split(/\\s+/).join('.') + '@' + Math.round(r(c).right - end)) }; });
  off.remove();
  return { steps, searches, fields, names, feet, pager, boxes, over: document.documentElement.scrollWidth - innerWidth };
})()`;

/** The first count on the page given 10000 a moment: its box as wide as five digits, then given back. */
export const PROBE = `(() => {
  const n = document.querySelector('.us-page .us-step > .us-step-n');
  if (!n) return null;
  const was = n.value;
  n.value = '10000';
  const out = { w: Math.round(n.getBoundingClientRect().width), clipped: n.scrollWidth > n.clientWidth + 1, scroll: n.scrollWidth, client: n.clientWidth };
  n.value = was;
  return out;
})()`;

const TRANSPARENT = /^(transparent|rgba\(0, 0, 0, 0\))$/;
const near = (a, b, d = 1) => Math.abs(a - b) <= d;

/** What is wrong in one MEASURE reading, each said with what was read. */
export function faults(m, { finger, view }) {
  const out = [];
  const bad = (what, got) => out.push(`${what}: ${JSON.stringify(got)}`);
  if (m.over > 1) bad("the page is wider than the screen", m.over);
  if (m.boxes?.length > 0) bad("the page's boxes scroll sideways", m.boxes);
  for (const s of m.steps) {
    const tag = `${s.kind} ${s.where} "${s.row}"`;
    if (s.overlap) bad(`${tag}: its targets lie over one another`, s.overlap);
    if (s.clipped) bad(`${tag}: its number is clipped`, s.value);
    if (finger) {
      if (!near(s.h, 44)) bad(`${tag}: a finger's count is 44 tall`, s.h);
      if (!near(s.paintedH, 36)) bad(`${tag}: it paints a 36px pill`, s.paintedH);
      if (s.clip !== "padding-box") bad(`${tag}: its fill kept off the clear border`, s.clip);
      if (s.targets.some((t) => t.w < 43.5 || t.h < 43.5)) bad(`${tag}: −, the number and + are each 44 at least`, s.targets);
      if (!s.inside) bad(`${tag}: its targets inside its 44`, s.targets);
      if (s.endGap !== null && Math.abs(s.endGap) > 1) bad(`${tag}: its painted pill ends on the column's edge`, s.endGap);
      if (s.inputFont !== 13) bad(`${tag}: the box in the interface's 13px`, s.inputFont);
      if (!s.overlay) bad(`${tag}: its number drawn at rest over the box`, null);
      else {
        if (s.overlay.font !== 13) bad(`${tag}: drawn in the interface's 13px`, s.overlay.font);
        if (!/tabular-nums/.test(s.overlay.nums)) bad(`${tag}: tabular figures`, s.overlay.nums);
        if (s.overlay.events !== "none" || s.overlay.hidden !== "true") bad(`${tag}: the drawing is neither pressed nor read`, s.overlay);
        if (s.overlay.dx > 1 || s.overlay.dy > 1) bad(`${tag}: drawn over the box's middle`, s.overlay);
        if (!s.overlay.fits) bad(`${tag}: what is drawn fits its slot`, s.overlay);
        const want = s.value || (s.kind === "nst" && s.where !== "page" ? "No limit" : "");
        if (s.overlay.text !== want) bad(`${tag}: drawn as the box holds it`, { drawn: s.overlay.text, box: s.value });
        if (!TRANSPARENT.test(s.fill)) bad(`${tag}: the box's own digits hidden at rest`, s.fill);
      }
      // "60" (two or three digits) reads taut: 108-132 painted (3×44 at most, half a pixel's rounding), never a slab.
      if (s.kind === "us-step" && s.value.length <= 3 && (s.paintedW > 132.5 || s.paintedW < 108)) bad(`${tag}: a short count's painted width`, s.paintedW);
    } else {
      if (!near(s.h, 32)) bad(`${tag}: a mouse's count is 32 tall`, s.h);
      if (s.overlay) bad(`${tag}: a mouse reads the box itself, no drawing over it`, s.overlay);
      if (s.inputFont !== 13) bad(`${tag}: the number in the interface's 13px`, s.inputFont);
      if (s.kind === "us-step" && s.value.length <= 2 && (s.w < 84 || s.w > 100)) bad(`${tag}: "60" reads taut, 84-100 wide`, s.w);
    }
    if (s.icon !== null && s.icon !== 14) bad(`${tag}: − and + drawn at 14`, s.icon);
  }
  for (const s of m.searches) {
    const tag = `${s.kind} ${s.where}`;
    if (finger) {
      if (!near(s.h, 44) || !near(s.paintedH, 36)) bad(`${tag}: 36 painted inside its 44`, { h: s.h, painted: s.paintedH });
      // A sheet's sticky search paints no fill of its own (`background: none`, which resets its clip too): its step is
      // its ::after on the padding box, read below.
      if (s.after ? !TRANSPARENT.test(s.after.own) : s.clip !== "padding-box") bad(`${tag}: its fill kept off the clear border`, s.after ?? s.clip);
      if (s.inputH < 43.5) bad(`${tag}: the field itself takes the whole 44`, s.inputH);
      if (s.inputFont !== 13) bad(`${tag}: the field in the interface's 13px`, s.inputFont);
      if (s.after && (!near(s.after.h, 36) || s.after.radius !== "18px")) bad(`${tag}: the sticky field's step a 36px pill, true 18 round`, s.after);
    } else if (!near(s.h, 32)) bad(`${tag}: a mouse's search is 32 tall`, s.h);
    if (s.placeholder && s.placeholder !== 13) bad(`${tag}: its placeholder in the interface's 13px`, s.placeholder);
    if (s.where === "sbxf" && view !== "phone" && s.w > 280.5) bad(`${tag}: no wider than Settings' own search (280)`, s.w);
    if (s.where === "sbxf" && view === "phone" && s.w < s.colW - 1) bad(`${tag}: the phone's search the whole row`, { w: s.w, col: s.colW });
  }
  for (const f of m.fields) {
    const tag = `${f.kind} field`;
    if (finger) {
      if (!near(f.h, 44) || !near(f.paintedH, 36)) bad(`${tag}: 36 painted inside its 44`, { h: f.h, painted: f.paintedH });
      if (f.inputH < 43.5) bad(`${tag}: the field itself takes the whole 44`, f.inputH);
      if (f.inputFont !== 13) bad(`${tag}: in the interface's 13px`, f.inputFont);
    }
    // A code field's placeholder in the code face (M2); a kit field's at 13 where its words are 16 (a finger), a mouse's
    // in its own words' size; an older pill's (`.fld`) at 13 always.
    if (f.code) {
      if (f.placeholderFace !== null && f.placeholderFace !== f.face) bad(`${tag}: a code field's placeholder in its own face`, { placeholder: f.placeholderFace, face: f.face });
    } else if (f.placeholder !== null && (finger || f.kind === "fld") && f.placeholder !== 13) bad(`${tag}: its placeholder in the interface's 13px`, f.placeholder);
  }
  for (const n of m.names ?? []) {
    if (n.tileH === null || !near(n.h, n.tileH) || !near(n.paintedH, n.tileH)) bad("New project's name: one height with its icon tile, all of it painted", n);
    if (n.placeholder !== n.font) bad("New project's name: its placeholder the size of its words (the title's)", n);
    if (n.placeholder < 16) bad("New project's name: its placeholder never the interface's 13px", n);
  }
  for (const b of m.feet ?? []) {
    const tag = `a sheet's foot button "${b.text}"`;
    if (finger) {
      if (!near(b.h, 44)) bad(`${tag}: 44 takes the tap`, b.h);
      // 36 under a finger beside the sheet's 36px fields; 40 where it spans the phone's foot (#19458).
      const want = view === "phone" ? 40 : 36;
      if (!near(b.paintedH, want)) bad(`${tag}: paints ${want}`, b.paintedH);
      if (b.clip !== "padding-box") bad(`${tag}: its fill kept off the clear border`, b.clip);
    }
  }
  for (const p of m.pager) {
    if (!/inset/.test(p.shadow)) bad("a disabled pager press outlined by an inset hairline", p.shadow);
    for (const side of [p.borderL, p.borderR]) if (!/^0px/.test(side) && !/rgba\(0, 0, 0, 0\)|transparent/.test(side)) bad("a disabled pager press has no coloured side border (the \"( < )\" arcs)", side);
    if (finger && !near(p.paintedH, 36)) bad("a finger's pager press paints 36", p.paintedH);
  }
  return out;
}
