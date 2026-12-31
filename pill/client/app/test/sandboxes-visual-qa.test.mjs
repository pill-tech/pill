// Cloud sandboxes, drawn (SP-0b and MAC-1, the 4-layer UI gate): a real hub with boat.dev (no GPUs, heavy jobs, its
// standard ceiling), Modal (GPUs allowed up to L4, two fields kept as one secret), Blaxel (three fields) and instabox.sh
// (macOS allowed: its Macs' chip, one Allow macOS switch below Allow GPUs, its lease in view on its line) and daytona.io
// (MAC-2: its Macs with full Xcode, allowed alike) added, two sandbox plugins in the hub's plugin folder whose manifests
// say their GPUs and Macs (Attach a plugin's badges), on the desktop
// (1440x900, a mouse) and under a finger on the tablet (834x1194) and the phone (390x844), in Ink and Paper. Each page:
// nothing sideways, no error said, 44px targets under a finger; the list's chips as structured parts, never a sentence;
// one Allow GPUs switch where there are GPUs and none where there are none; the nine built-in providers to add; a
// provider's own fields on its setup page, titled by it. The setup pages (boat.dev, daytona.io, Modal, blaxel.ai), Attach
// a plugin and a connected provider's Credentials sheet are measured too (itm_01MA59TH94JQHFTXF9BADFAG7J): each field
// stacked with where it is found under it and 16 or more before the next field's label, nothing overlapping, heavy
// jobs' switch on the form's end edge beside its words, the primary action on the end edge (the foot's width on a
// phone) and legible while it cannot be pressed, Attach a plugin with no second inset. The iPad is measured both ways
// (834x1194 and 1194x834). With `SHOTS=<dir>` (or `SANDBOXES_SHOTS`), each surface in each cell is kept there as a PNG.
//
// Needs a headless Chrome (`CHROME`) and a release pill-hub (`target/release/pill-hub`); skipped without either.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const SKIP = !process.env.CHROME ? "CHROME is not set: the path to a headless Chrome" : !existsSync(HUB) ? "no release pill-hub (cargo build --release -p pill-hub)" : false;
const SHOTS = process.env.SHOTS || process.env.SANDBOXES_SHOTS || "";
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
  } catch (e) {
    return JSON.parse(String(e.stdout || "{}") || "{}");
  }
};
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const providers = (hub) => rows(hub, "workspace")[0]?.sandbox_providers ?? [];

/** The nine built-in providers, as the hub names them. */
const BUILT_IN = ["boat.dev", "instabox.sh", "daytona.io", "E2B", "boxd", "sprites.dev", "Modal", "blaxel.ai", "Morph Cloud"];

/** boat.dev, Modal and Blaxel added, as a member adds them in Settings; Modal's GPUs on up to L4. Their ids by name. */
function seed(hub) {
  const added = [
    { plugin: "boat.dev", key: "bt_demo_0123456789abcdef", use_for_heavy_jobs: true },
    { plugin: "modal.com", key: J({ token_id: "ak-demo-modal-01", token_secret: "as-demo-modal-secret-01" }), use_for_heavy_jobs: true },
    { plugin: "blaxel.ai", key: J({ api_key: "bl_demo_key_0123456789", workspace: "demo-ws", region: "us-pdx-1" }) },
    { plugin: "instabox.sh", key: "ibk_demo_0123456789abcdef" },
    { plugin: "daytona.io", key: "dtn_demo_0123456789abcdef0123456789ab" },
  ];
  const id = (plugin) => providers(hub).find((p) => p.plugin === plugin)?.id;
  for (const a of added) {
    // The demo adds boat.dev already (named for the page it is on): named by itself here, heavy jobs on.
    const had = id(a.plugin);
    const out = had
      ? cmd(hub, "sandbox_provider.update", { provider: had, name: a.plugin, ...(a.use_for_heavy_jobs ? { use_for_heavy_jobs: true } : {}) })
      : cmd(hub, "sandbox_provider.add", { kind: "integrated", ...a });
    assert.notEqual(out?.ok, false, `${a.plugin} added: ${J(out)}`);
  }
  const gpus = cmd(hub, "sandbox_provider.update", { provider: id("modal.com"), allow_gpu: true, max_gpu: "L4" });
  assert.notEqual(gpus?.ok, false, `Modal's GPUs: ${J(gpus)}`);
  for (const plugin of ["instabox.sh", "daytona.io"]) {
    const mac = cmd(hub, "sandbox_provider.update", { provider: id(plugin), allow_macos: true });
    assert.notEqual(mac?.ok, false, `${plugin}'s macOS: ${J(mac)}`);
  }
  // Sandbox plugins to attach, as the hub finds them in its plugin folder: their manifests say their GPUs and Macs.
  for (const [dir, manifest] of Object.entries(FOUND)) {
    mkdirSync(join(hub, "plugins", dir), { recursive: true });
    writeFileSync(join(hub, "plugins", dir, "pill-plugin.json"), J(manifest));
  }
  // Linux-only: refused, never kept.
  const linux = cmd(hub, "sandbox_provider.update", { provider: id("boat.dev"), allow_macos: true });
  assert.ok(J(linux).includes("has no macOS sandboxes"), `boat.dev's macOS refused: ${J(linux)}`);
  return { boat: id("boat.dev"), modal: id("modal.com"), blaxel: id("blaxel.ai"), instabox: id("instabox.sh"), daytona: id("daytona.io") };
}

/** Sandbox plugins in the hub's plugin folder, by folder: one with GPUs, one with Macs, one that says neither. */
const FOUND = {
  "gpu-lab": { spec: 2, id: "dev.example.gpu-lab", name: "GPU Lab", version: "0.3.0", kind: "sandbox", run: { command: "pill-sandbox-gpu-lab" }, resources: { max_vcpu: 16, max_ram_gb: 64, gpus: ["L4", "A100", "H100"] } },
  "mac-lab": { spec: 2, id: "dev.example.mac-lab", name: "Mac Lab", version: "1.1.0", kind: "sandbox", run: { command: "pill-sandbox-mac-lab" }, resources: { macos: { min_lease_hours: 24, xcode_preinstalled: true } } },
  "plain-lab": { spec: 2, id: "dev.example.plain-lab", name: "Plain Lab", version: "0.1.0", kind: "sandbox", run: { command: "pill-sandbox-plain-lab" } },
};
/** Each found plugin's badges in the picker, as its chips' labels and parts. */
const FOUND_WANT = { "GPU Lab": [["GPUs", "L4–H100"]], "Mac Lab": [["macOS", "Xcode", "24h min"]], "Plain Lab": [] };

const TITLE = `(document.querySelector('.us-page #us-t')?.textContent.trim() ?? '')`;
const PAGE = `document.querySelector('.us-page')`;

/** What every page is measured for: sideways scroll, and under a finger, the targets' heights. */
const MEASURE = `(() => {
  const page = document.querySelector('.us-page');
  const shown = (e) => e.getClientRects().length > 0 && getComputedStyle(e).visibility !== 'hidden';
  const sc = page?.closest('.us-scroll, .us-main, main') ?? document.scrollingElement;
  const targets = page ? [...page.querySelectorAll('.us-rows > li > .us-row, form input:not([type=checkbox]):not([type=radio]), form button[type=submit], form .stfa > button, form a.bwz-dash')].filter(shown) : [];
  const small = targets.map((t) => ({ what: (t.textContent || t.getAttribute('aria-label') || t.tagName).trim().slice(0, 40), h: Math.round(t.getBoundingClientRect().height) })).filter((t) => t.h < 44 - 0.5);
  return {
    hScroll: document.documentElement.scrollWidth - innerWidth,
    scrollerH: sc && sc !== document.body ? sc.scrollWidth - sc.clientWidth : 0,
    coarse: matchMedia('(any-hover: none)').matches,
    small,
  };
})()`;

/** A provider's row on the list: its chips, each as its label and parts (screen-reader commas left out). */
const chipsOf = (name) => `(() => {
  const li = [...document.querySelectorAll('.us-page .us-rows[aria-label=Providers] > li')].find((l) => l.querySelector('.us-row-n')?.textContent.trim() === ${J(name)});
  if (!li) return null;
  return [...li.querySelectorAll('.sbx-chip')].map((c) => [...c.querySelectorAll('span')].filter((s) => !s.classList.contains('u-sr') && !s.children.length).map((s) => s.textContent.trim()).filter(Boolean));
})()`;

/** The rows of the page by name. */
const ROW_NAMES = `[...document.querySelectorAll('.us-page .us-rows > li .us-row-n')].map((n) => n.textContent.trim())`;

/** Prose where a status or a count stands: a sentence's full stop inside or at the end of a row's line. */
const PROSE = `[...document.querySelectorAll('.us-page .us-rows[aria-label=Providers] .us-row-s, .us-page .sbx-line')].map((e) => e.textContent.trim()).filter((t) => /[a-z]\\.(\\s|$)/.test(t))`;

/** Opens a page in a mode; false (with what was drawn instead, in `bad`) when it never came. */
async function open(app, mode, hash, ready, bad, at) {
  const go = async () => {
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}${hash}` });
    return app.until(`document.documentElement.dataset.mode === ${J(mode)} && (${ready})`, 30_000).catch(() => false);
  };
  // One more try when a navigation's timing loses the first: a page that never comes is still said.
  const came = (await go()) || (await go());
  if (!came) {
    const drawn = await app.run(`({ href: location.href, mode: document.documentElement.dataset.mode, title: ${TITLE}, chips: document.querySelectorAll('.sbx-chip').length, rows: [...document.querySelectorAll('.us-page .us-row-n')].map((n) => n.textContent.trim()).slice(0, 12) })`).catch((e) => String(e));
    bad.push(`${at} never drawn: ${J(drawn)}`);
    return false;
  }
  await wait(400);
  return true;
}

async function keep(app, name) {
  if (!SHOTS) return;
  mkdirSync(SHOTS, { recursive: true });
  // The page as drawn, one CSS pixel to one image pixel, so a 6px gap reads as 6.
  const { w, h, dpr } = await app.run(`({ w: innerWidth, h: innerHeight, dpr: devicePixelRatio })`);
  const g = await app.send("Page.captureScreenshot", { format: "png", clip: { x: 0, y: 0, width: w, height: h, scale: 1 / (dpr || 1) } });
  writeFileSync(join(SHOTS, `${name}.png`), Buffer.from(g.data, "base64"));
}

/** Keeps a form's whole height: the top as drawn, then (when it runs past the screen) scrolled to its foot. */
async function keepForm(app, name, form) {
  await keep(app, name);
  const past = await app.run(`(() => { const f = ${form}; if (!f) return false; const r = f.getBoundingClientRect(); if (r.bottom <= innerHeight - 1) return false; f.scrollIntoView({ block: "end" }); return true; })()`);
  if (past) {
    await wait(250);
    await keep(app, `${name}-end`);
    await app.run(`(${form})?.scrollIntoView({ block: "start" })`);
  }
}

/**
 * The contrast of an element's words on what is drawn under them: its own fill, laid over each fill under it up to
 * the first opaque one (the page's own ground last), so a translucent fill is measured as seen, never passed unread.
 */
const CONTRAST = `((el) => {
  const rgba = (c) => {
    const v = (String(c).match(/-?[\\d.]+/g) || []).map(Number);
    const unit = /^color\\(/.test(String(c)) ? 255 : 1;
    return [(v[0] || 0) * unit, (v[1] || 0) * unit, (v[2] || 0) * unit, v.length > 3 ? v[3] : 1];
  };
  const over = (top, under) => [0, 1, 2].map((i) => top[i] * top[3] + under[i] * (1 - top[3])).concat(1);
  const layers = [];
  for (let e = el; e; e = e.parentElement) {
    const c = rgba(getComputedStyle(e).backgroundColor);
    if (c[3] > 0) { layers.push(c); if (c[3] >= 1) break; }
  }
  let bg = [255, 255, 255, 1];
  if (!layers.length || layers[layers.length - 1][3] < 1) { const g = rgba(getComputedStyle(document.body).backgroundColor); if (g[3] >= 1) bg = g; }
  for (let i = layers.length - 1; i >= 0; i--) bg = over(layers[i], bg);
  const fg = over(rgba(getComputedStyle(el).color), bg);
  const lum = ([r, g, b]) => [r, g, b].map((v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }).reduce((a, v, i) => a + v * [0.2126, 0.7152, 0.0722][i], 0);
  const [x, y] = [lum(fg), lum(bg)].sort((p, q) => q - p);
  return Math.round(((x + 0.05) / (y + 0.05)) * 10) / 10;
})`;

/** A disabled control said legible or not: drawn whole (no dimming) and its words 4.5:1 or more on its fill. */
const LEGIBLE = `((el, what, bad) => {
  if (!el || !el.disabled) return;
  const op = Number(getComputedStyle(el).opacity), r = ${CONTRAST}(el);
  if (op < 0.99 || r < 4.5) bad.push(what + ' disabled, not legible: ' + r + ':1 at opacity ' + op);
})`;

/** Settings is lineless: none of these rows draws a rule over itself. */
const LINELESS = `((els, bad) => { for (const e of els) if (e && getComputedStyle(e).borderTopWidth !== '0px') bad.push('a rule over ' + e.className + ': ' + getComputedStyle(e).borderTopWidth); })`;

/** A finger's button keeps its fill to its padding (its 4px reach outside it clear): settings2.css's touch buttons. */
const CLIPPED = `((els, bad) => { for (const e of els) if (e && getComputedStyle(e).backgroundClip !== 'padding-box') bad.push('a fill past its padding on ' + (e.textContent || '').trim() + ': ' + getComputedStyle(e).backgroundClip); })`;

/**
 * A built-in provider's setup form, measured: its fields' labels and kinds, its dashboard and heavy jobs, and the rhythm
 * between them (problems as words, in `bad`).
 */
const SETUP = (form, phone, coarse) => `(() => {
  const form = ${form};
  const R = (e) => e.getBoundingClientRect();
  const box = (e) => { const r = R(e); return [e.className || e.tagName, Math.round(r.top), Math.round(r.bottom), Math.round(r.left), Math.round(r.right)].join(' '); };
  const bad = [];
  const fields = [...form.querySelectorAll('.bwf')];
  const fr = R(form);
  for (let i = 0; i < fields.length; i++) {
    const f = fields[i];
    const kids = [...f.children].filter((k) => k.getClientRects().length);
    // Inside a field: label, field, where, what is wrong, each under the one before, never over it.
    for (let k = 1; k < kids.length; k++) if (R(kids[k]).top < R(kids[k - 1]).bottom - 0.5) bad.push('overlap in ' + f.querySelector('.bwf-n')?.textContent.trim() + ': ' + box(kids[k - 1]) + ' / ' + box(kids[k]));
    const input = f.querySelector('input');
    const where = f.querySelector('.bww');
    if (where) {
      const g = R(where).top - R(input).bottom;
      if (g < 4 || g > 10) bad.push('where ' + Math.round(g) + 'px under its field, want 6: ' + f.querySelector('.bwf-n')?.textContent.trim());
      if (Math.abs(R(where).left - R(input).left) > 1) bad.push('where not on its field\\'s start edge: ' + box(where) + ' / ' + box(input));
    }
    if (Math.abs(R(input).left - fr.left) > 1 || Math.abs(R(input).right - fr.right) > 1) bad.push('a field not the form\\'s width: ' + box(input) + ' in ' + box(form));
    const next = fields[i + 1];
    if (next) {
      const last = kids[kids.length - 1];
      const g = R(next.querySelector('.bwf-n')).top - R(last).bottom;
      if (g < 16) bad.push('only ' + Math.round(g) + 'px from ' + (last.className || last.tagName) + ' to the next label ' + next.querySelector('.bwf-n')?.textContent.trim());
    }
  }
  // Heavy jobs: the switch on the form's end edge, beside its words (never under them), centred in its row.
  const heavy = form.querySelector('.bwz-heavy');
  const sw = heavy?.querySelector('[role=switch]');
  const words = heavy?.querySelector('.u-toggle-t');
  if (!heavy || !sw || !words) bad.push('no heavy jobs row');
  else {
    const a = R(sw), t = R(words), h = R(heavy);
    if (!(a.left >= t.right - 0.5 && a.top < t.bottom && a.bottom > t.top)) bad.push('heavy jobs\\' switch not beside its words: ' + box(sw) + ' / ' + box(words));
    if (Math.abs(a.right - fr.right) > 1.5) bad.push('heavy jobs\\' switch not on the end edge: ' + box(sw) + ' in ' + box(form));
    if (Math.abs((a.top + a.bottom) / 2 - (t.top + t.bottom) / 2) > 6) bad.push('heavy jobs\\' switch not centred on its words: ' + box(sw) + ' / ' + box(words));
    if (fields.length) { const g = h.top - R(fields[fields.length - 1]).bottom; if (g < 20) bad.push('heavy jobs only ' + Math.round(g) + 'px under the fields'); }
  }
  // The foot: what Save checks at the start, the action on the end edge (the full width on a phone), legible disabled.
  const foot = form.querySelector('.bwz-foot');
  const go = foot?.querySelector('button[type=submit]');
  const chk = foot?.querySelector('.bwv');
  if (!foot || !go || !chk) bad.push('no foot');
  else {
    if (Math.abs(R(go).right - fr.right) > 1.5) bad.push('the action not on the end edge: ' + box(go) + ' in ' + box(form));
    if (Math.abs(R(chk).left - fr.left) > 1.5) bad.push('what Save checks not on the start edge: ' + box(chk));
    if (${phone} && Math.abs(R(go).width - fr.width) > 1.5) bad.push('the action not the foot\\'s width on a phone: ' + box(go));
    if (heavy && R(foot).top - R(heavy).bottom < 20) bad.push('the foot only ' + Math.round(R(foot).top - R(heavy).bottom) + 'px under heavy jobs');
    ${LEGIBLE}(go, go.textContent.trim(), bad);
    if (${coarse}) ${CLIPPED}([go], bad);
  }
  ${LINELESS}([heavy, foot], bad);
  const head = form.querySelector('.bwz-head');
  if (!head?.querySelector('.bwz-t') || !head.querySelector('a.bwz-dash')) bad.push('no head strip with its dashboard');
  return {
    labels: fields.map((f) => f.querySelector('.bwf-n')?.textContent.trim()),
    optional: fields.filter((f) => f.querySelector('.bwf-o')).map((f) => f.querySelector('.bwf-n')?.textContent.trim()),
    secret: form.querySelectorAll('input[type=password]').length,
    plain: form.querySelectorAll('input[type=text], input[type=url], input:not([type])').length,
    dash: [...form.querySelectorAll('a[href]')].map((a) => a.href),
    heavy: !!sw,
    middot: /\u00b7/.test(form.textContent),
    bad,
  };
})()`;

/** Every surface in one cell: its width and mode. Problems are pushed to `bad`, never thrown, so all are said. */
async function cell(app, ids, w, h, mode, bad) {
  const at = (what) => `[${w}x${h} ${mode} ${what}]`;
  const errorsBefore = app.said.length;
  const measured = async (what) => {
    const m = await app.run(MEASURE);
    if (m.hScroll > 1 || m.scrollerH > 1) bad.push(`${at(what)} runs sideways: page ${m.hScroll}, scroller ${m.scrollerH}`);
    if (w < 1440 && !m.coarse) bad.push(`${at(what)} not under a finger`);
    if (w < 1440 && m.small.length) bad.push(`${at(what)} targets under 44px: ${J(m.small)}`);
  };

  // The list: each provider's ceiling as chips, GPUs only on Modal, no sentence.
  if (!(await open(app, mode, "#/settings/places/sandboxes", `${TITLE} === 'Cloud sandboxes' && !!${PAGE}.querySelector('.sbx-chip')`, bad, at("list")))) return;
  await measured("list");
  const want = {
    "boat.dev": [["Max", "default", "4c/8G"]],
    Modal: [["Max", "default", "2c/4G"], ["GPUs", "T4–L4"]],
    "blaxel.ai": [["Max", "default", "2c/4G"]],
    "instabox.sh": [["Max", "default", "4c/8G"], ["macOS", "24h min"]],
    "daytona.io": [["Max", "default", "2c/4G"], ["macOS", "Xcode", "24h min"]],
  };
  for (const [name, chips] of Object.entries(want)) {
    const got = await app.run(chipsOf(name));
    if (J(got) !== J(chips)) bad.push(`${at("list")} ${name}'s chips: ${J(got)}, want ${J(chips)}`);
  }
  const prose = await app.run(PROSE);
  if (prose.length) bad.push(`${at("list")} prose where status stands: ${J(prose)}`);
  await keep(app, `${w}x${h}-${mode}-list`);

  // boat.dev: its Max job size, and no GPU switch at all.
  if (!(await open(app, mode, `#/settings/places/sandboxes/${ids.boat}`, `${TITLE} === 'boat.dev'`, bad, at("detail-boat")))) return;
  await measured("detail-boat");
  const boatRows = await app.run(ROW_NAMES);
  if (!boatRows.includes("Max job size")) bad.push(`${at("detail-boat")} no Max job size: ${J(boatRows)}`);
  if (boatRows.some((n) => /GPU/.test(n))) bad.push(`${at("detail-boat")} a GPU control where there are no GPUs: ${J(boatRows)}`);
  if (boatRows.some((n) => /macOS/.test(n))) bad.push(`${at("detail-boat")} a macOS control where there are no Macs: ${J(boatRows)}`);
  await keep(app, `${w}x${h}-${mode}-detail-boat`);

  // Modal: one Allow GPUs switch; Max GPU while it is on, gone once it is off (and back on after).
  if (!(await open(app, mode, `#/settings/places/sandboxes/${ids.modal}`, `${TITLE} === 'Modal'`, bad, at("detail-modal")))) return;
  await measured("detail-modal");
  const modalRows = await app.run(ROW_NAMES);
  const switches = modalRows.filter((n) => /GPU/.test(n) && n !== "Max GPU");
  if (J(switches) !== J(["Allow GPUs"])) bad.push(`${at("detail-modal")} GPU switches ${J(switches)}, want one Allow GPUs`);
  if (!modalRows.includes("Max GPU")) bad.push(`${at("detail-modal")} no Max GPU while GPUs are on: ${J(modalRows)}`);
  if (!modalRows.includes("Max job size")) bad.push(`${at("detail-modal")} no Max job size: ${J(modalRows)}`);
  if (modalRows.some((n) => /macOS/.test(n))) bad.push(`${at("detail-modal")} a macOS control where there are no Macs: ${J(modalRows)}`);
  await keep(app, `${w}x${h}-${mode}-detail-modal`);
  if (w === 1440 && mode === "ink") {
    const flip = `([...document.querySelectorAll('.us-page .us-rows > li')].find((l) => l.querySelector('.us-row-n')?.textContent.trim() === 'Allow GPUs').querySelector('[role=switch]').click(), true)`;
    await app.run(flip);
    const hid = await app.until(`!${ROW_NAMES}.includes('Max GPU')`, 10_000).catch(() => false);
    if (!hid) bad.push(`${at("detail-modal")} Max GPU still shown with GPUs off`);
    await app.run(flip);
    const back = await app.until(`${ROW_NAMES}.includes('Max GPU')`, 10_000).catch(() => false);
    if (!back) bad.push(`${at("detail-modal")} Max GPU not back with GPUs on`);
  }

  // instabox.sh and daytona.io: one Allow macOS switch, on, right below Allow GPUs, beside its words; its lease in view
  // on its own line (structured tokens, never behind a help mark), never clipped, describing the switch.
  for (const [key, name, lineWant] of [
    ["instabox", "instabox.sh", "Apple Silicon · 12c/24G · 24h min lease · Xcode CLT"],
    ["daytona", "daytona.io", "Apple Silicon · 24h min lease · Xcode + iOS Simulator"],
  ]) {
    const where = `detail-${key}`;
    if (!(await open(app, mode, `#/settings/places/sandboxes/${ids[key]}`, `${TITLE} === ${J(name)}`, bad, at(where)))) return;
    await measured(where);
    const rowsOf = await app.run(ROW_NAMES);
    const macs = rowsOf.filter((n) => /macOS/.test(n));
    if (J(macs) !== J(["Allow macOS"])) bad.push(`${at(where)} macOS switches ${J(macs)}, want one Allow macOS`);
    // Daytona has no GPUs: its switch is then the first of its heavy job rows after its sizes.
    if (rowsOf.includes("Allow GPUs") && rowsOf.indexOf("Allow macOS") !== rowsOf.indexOf("Allow GPUs") + 1) bad.push(`${at(where)} Allow macOS not right below Allow GPUs: ${J(rowsOf)}`);
    // In the middle of the screen, where the critique can see the GPU and macOS rows together.
    await app.run(`([...document.querySelectorAll('.us-page .us-rows > li')].find((l) => l.querySelector('.us-row-n')?.textContent.trim() === 'Allow macOS')?.scrollIntoView({ block: 'center' }), true)`);
    await wait(300);
    const macRow = await app.run(`(() => {
      const li = [...document.querySelectorAll('.us-page .us-rows > li')].find((l) => l.querySelector('.us-row-n')?.textContent.trim() === 'Allow macOS');
      const sw = li?.querySelector('[role=switch]');
      const name = li?.querySelector('.us-row-n');
      if (!sw || !name) return null;
      const line = li.querySelector('.us-row-s');
      const a = sw.getBoundingClientRect(), b = name.getBoundingClientRect(), r = li.querySelector('.us-row').getBoundingClientRect();
      const l = line?.getBoundingClientRect();
      return {
        on: sw.getAttribute('aria-checked'),
        inline: Math.abs((a.top + a.bottom) / 2 - (r.top + r.bottom) / 2) < 12,
        inside: a.right <= r.right + 0.5 && b.left >= r.left - 0.5,
        line: line?.textContent.trim() ?? null,
        lineShown: !!l && l.width > 0 && l.height > 0 && getComputedStyle(line).visibility !== 'hidden',
        lineWhole: !!line && line.scrollWidth <= line.clientWidth + 1 && l.left >= r.left - 0.5 && l.right <= a.left + 0.5,
        described: (sw.getAttribute('aria-describedby') ?? '').split(' ').includes(line?.id ?? '-'),
        help: !!li.querySelector('[aria-label="Allow macOS help"]'),
      };
    })()`);
    if (!macRow || macRow.on !== "true" || !macRow.inline || !macRow.inside || macRow.line !== lineWant || !macRow.lineShown || !macRow.lineWhole || !macRow.described || macRow.help) {
      bad.push(`${at(where)} Allow macOS row (want its lease in view on its line, beside the switch, never clipped): ${J(macRow)}`);
    }
    await keep(app, `${w}x${h}-${mode}-${where}`);
  }

  // Add: the nine built-in providers, from the hub's own list.
  if (!(await open(app, mode, "#/settings/places/sandboxes/add", `${TITLE} === 'Add cloud sandboxes' && ${ROW_NAMES}.length >= 9`, bad, at("add-9")))) return;
  await measured("add-9");
  const offered = await app.run(ROW_NAMES);
  for (const name of BUILT_IN) if (!offered.includes(name)) bad.push(`${at("add-9")} ${name} not offered: ${J(offered)}`);
  // The providers with Macs told apart, as those with GPUs: instabox.sh (GPUs and Macs), daytona.io (Macs with Xcode).
  const addChips = async (name) =>
    app.run(`(() => {
      const li = [...document.querySelectorAll('.us-page .us-rows[aria-label=Providers] > li')].find((l) => l.querySelector('.us-row-n')?.textContent.trim() === ${J(name)});
      return li ? [...li.querySelectorAll('.sbx-chip')].map((c) => [...c.querySelectorAll('span')].filter((s) => !s.classList.contains('u-sr') && !s.children.length).map((s) => s.textContent.trim()).filter(Boolean)) : null;
    })()`);
  const instaAdd = await addChips("instabox.sh");
  if (!instaAdd || J(instaAdd[instaAdd.length - 1]) !== J(["macOS", "24h min"])) bad.push(`${at("add-9")} instabox.sh's macOS chip: ${J(instaAdd)}, want last ["macOS","24h min"]`);
  if (!instaAdd || !J(instaAdd).includes('["GPUs",')) bad.push(`${at("add-9")} instabox.sh's GPUs chip: ${J(instaAdd)}`);
  const modalAdd = await addChips("Modal");
  if (!modalAdd || !J(modalAdd).includes('["GPUs",')) bad.push(`${at("add-9")} Modal's GPUs chip: ${J(modalAdd)}`);
  const daytonaAdd = await addChips("daytona.io");
  if (J(daytonaAdd) !== J([["macOS", "Xcode", "24h min"]])) bad.push(`${at("add-9")} daytona.io's chips: ${J(daytonaAdd)}, want [["macOS","Xcode","24h min"]]`);
  for (const linux of ["boat.dev", "Modal"]) if (J(await addChips(linux)).includes("macOS")) bad.push(`${at("add-9")} ${linux} shows macOS`);
  await keep(app, `${w}x${h}-${mode}-add-9`);

  // Each setup page: its own fields (keys hidden, the rest plain), its dashboard, heavy jobs, its own title, the rhythm.
  const phone = w <= 600;
  const sheets = [
    { slug: "boat", name: "boat.dev", labels: ["API key"], optional: [], secret: 1, plain: 0, dash: "boat.dev/dashboard" },
    { slug: "daytona", name: "daytona.io", labels: ["API key", "API URL", "Target region"], optional: ["API URL", "Target region"], secret: 1, plain: 2, dash: "app.daytona.io" },
    { slug: "modal", name: "Modal", labels: ["Token ID", "Token secret"], optional: [], secret: 2, plain: 0, dash: "modal.com/settings/tokens" },
    { slug: "blaxel", name: "blaxel.ai", labels: ["API key", "Workspace", "Region"], optional: ["Region"], secret: 1, plain: 2, dash: "app.blaxel.ai" },
  ];
  for (const s of sheets) {
    const form = `document.querySelector(${J(`form[aria-label="${s.name}"]`)})`;
    if (!(await open(app, mode, `#/settings/places/sandboxes/add/${s.slug}`, `${TITLE} === ${J(s.name)} && !!${form}`, bad, at(`sheet-${s.slug}`)))) continue;
    await measured(`sheet-${s.slug}`);
    const f = await app.run(SETUP(form, phone, w < 1440));
    const edge = await app.run(`(() => { const f = ${form}, c = f.closest('.us-col'); return c ? Math.round(c.getBoundingClientRect().right - f.getBoundingClientRect().right) : 0; })()`);
    if (Math.abs(edge) > 1) bad.push(`${at(`sheet-${s.slug}`)} not on the column's end edge: ${edge}px short`);
    for (const b of f.bad) bad.push(`${at(`sheet-${s.slug}`)} ${b}`);
    if (J(f.labels) !== J(s.labels)) bad.push(`${at(`sheet-${s.slug}`)} fields ${J(f.labels)}, want ${J(s.labels)}`);
    if (J(f.optional) !== J(s.optional)) bad.push(`${at(`sheet-${s.slug}`)} optional ${J(f.optional)}, want ${J(s.optional)}`);
    if (f.secret !== s.secret || f.plain !== s.plain) bad.push(`${at(`sheet-${s.slug}`)} ${f.secret} secret and ${f.plain} plain inputs, want ${s.secret} and ${s.plain}`);
    if (!f.dash.some((h) => h.includes(s.dash))) bad.push(`${at(`sheet-${s.slug}`)} no dashboard link: ${J(f.dash)}`);
    if (!f.heavy) bad.push(`${at(`sheet-${s.slug}`)} no Use for heavy jobs switch`);
    if (f.middot) bad.push(`${at(`sheet-${s.slug}`)} a mid-dot on the page`);
    if (s.slug !== "boat" && (await app.run(TITLE)) === "boat.dev") bad.push(`${at(`sheet-${s.slug}`)} titled boat.dev`);
    await keepForm(app, `${w}x${h}-${mode}-sheet-${s.slug}`, form);
  }

  // Attach a plugin: no second inset inside the page's column, each label over its field, heavy jobs on the end edge.
  const attach = `document.querySelector('.us-page form.apf')`;
  if (await open(app, mode, "#/settings/places/sandboxes/add/attach", `${TITLE} === 'Attach a plugin' && !!${attach}`, bad, at("attach"))) {
    // Once the hub says what it found: each found sandbox plugin with its manifest's GPU and macOS badges beside its
    // name (chips, never a sentence, nothing sideways), kept as drawn; then Another folder, so the folder field is too.
    await app.until(`!!${attach}.querySelector('fieldset.popts') || [...${attach}.querySelectorAll('.stfr .kl')].some((k) => k.textContent.trim() === 'Folder or program')`, 15_000).catch(() => {});
    const found = await app.run(`(() => {
      const form = ${attach};
      const out = {};
      for (const o of form.querySelectorAll('fieldset.popts .popt')) {
        const name = o.querySelector('b')?.textContent.trim();
        if (!name || name === 'Another folder') continue;
        const box = o.getBoundingClientRect();
        const chips = [...o.querySelectorAll('.sbx-chip')];
        out[name] = {
          chips: chips.map((c) => [...c.querySelectorAll('span')].filter((s) => !s.classList.contains('u-sr') && !s.children.length).map((s) => s.textContent.trim()).filter(Boolean)),
          inside: chips.every((c) => { const r = c.getBoundingClientRect(); return r.left >= box.left - 0.5 && r.right <= box.right + 0.5 && r.bottom <= box.bottom + 0.5; }),
          prose: chips.some((c) => /[a-z]\\.(\\s|$)/.test(c.textContent)),
        };
      }
      return out;
    })()`);
    for (const [name, chips] of Object.entries(FOUND_WANT)) {
      const got = found[name];
      if (!got || J(got.chips) !== J(chips)) bad.push(`${at("attach")} ${name}'s badges: ${J(got?.chips)}, want ${J(chips)}`);
      else if (!got.inside || got.prose) bad.push(`${at("attach")} ${name}'s badges spill or read as prose: ${J(got)}`);
    }
    await keep(app, `${w}x${h}-${mode}-attach-picker`);
    await app.run(`${attach}.querySelector('input[type=radio][value=""]')?.click()`);
    await wait(250);
    await measured("attach");
    const a = await app.run(`(() => {
      const form = ${attach};
      const R = (e) => e.getBoundingClientRect();
      const bad = [];
      const cs = getComputedStyle(form);
      const col = form.closest('.us-col');
      if (parseFloat(cs.paddingLeft) || parseFloat(cs.paddingRight) || parseFloat(cs.paddingTop)) bad.push('a second inset: ' + cs.padding);
      if (col && Math.abs(R(form).left - R(col).left) > 1) bad.push('not on the column\\'s start edge: ' + Math.round(R(form).left - R(col).left));
      const rows = [...form.querySelectorAll('.stfr')].filter((r) => r.getClientRects().length);
      for (const r of rows) {
        const kl = r.querySelector('.kl'), fld = r.querySelector('.fld');
        if (kl && fld && R(fld).top < R(kl).bottom - 0.5) bad.push('label beside its field, not over it: ' + kl.textContent.trim());
        if (fld && Math.abs(R(fld).width - R(form).width) > 1.5) bad.push('a field not the form\\'s width: ' + kl?.textContent.trim());
      }
      for (let i = 1; i < rows.length; i++) { const g = R(rows[i]).top - R(rows[i - 1]).bottom; if (g < 16) bad.push('only ' + Math.round(g) + 'px between ' + rows[i - 1].querySelector('.kl')?.textContent.trim() + ' and ' + rows[i].querySelector('.kl')?.textContent.trim()); }
      const sw = form.querySelector('.bwz-heavy [role=switch]');
      if (!sw) bad.push('no heavy jobs switch');
      else if (Math.abs(R(sw).right - R(form).right) > 1.5) bad.push('heavy jobs\\' switch not on the end edge');
      const acts = [...form.querySelectorAll(':scope > .stfa > button')];
      const named = (w) => acts.find((b) => b.textContent.trim() === w);
      const go = named('Attach');
      ${LEGIBLE}(go, 'Attach', bad);
      ${LEGIBLE}(named('Validate'), 'Validate', bad);
      if (go && Math.abs(R(go).right - R(form).right) > 1.5) bad.push('Attach not on the end edge');
      if (col && Math.abs(R(form).right - R(col).right) > 1) bad.push('not on the column\\'s end edge: ' + Math.round(R(col).right - R(form).right));
      ${LINELESS}([form.querySelector(':scope > .stfa'), form.querySelector('.bwz-heavy')], bad);
      if (${w < 1440}) ${CLIPPED}(acts, bad);
      return bad;
    })()`);
    for (const b of a) bad.push(`${at("attach")} ${b}`);
    await keepForm(app, `${w}x${h}-${mode}-attach`, attach);
  }

  // A connected provider's Credentials sheet (Modal: two fields): each field with where it is found (and described by
  // it), 16 apart, its Save legible while it cannot be pressed.
  if (await open(app, mode, `#/settings/places/sandboxes/${ids.modal}`, `${TITLE} === 'Modal' && ${ROW_NAMES}.includes('Credentials')`, bad, at("credentials"))) {
    await app.run(`[...document.querySelectorAll('.us-page .us-rows > li')].find((l) => l.querySelector('.us-row-n')?.textContent.trim() === 'Credentials').querySelector('button.us-row').click()`);
    const came = await app.until(`!!document.querySelector('.u-sheet.bwcs .bwc')`, 10_000).catch(() => false);
    if (!came) bad.push(`${at("credentials")} the sheet never opened`);
    else {
      await wait(400);
      const c = await app.run(`(() => {
        const R = (e) => e.getBoundingClientRect();
        const s = document.querySelector('.u-sheet.bwcs');
        const parts = [...s.querySelectorAll('.bwc')];
        const bad = [];
        for (let i = 1; i < parts.length; i++) { const g = R(parts[i]).top - R(parts[i - 1]).bottom; if (g < 15) bad.push('only ' + Math.round(g) + 'px between fields'); }
        for (const p of parts) {
          const w = p.querySelector('.bww'), i = p.querySelector('input');
          if (w && R(w).top < R(i).bottom) bad.push('where over its field');
          if (w && !(i.getAttribute('aria-describedby') || '').split(' ').includes(w.id)) bad.push('a field not described by where it is found: ' + p.querySelector('.bwf-n')?.textContent.trim());
        }
        ${LEGIBLE}(s.querySelector('.u-sheet-f .u-btn.pri'), 'Save', bad);
        if (/\u00b7/.test(s.textContent)) bad.push('a mid-dot');
        return { n: parts.length, wheres: s.querySelectorAll('.bww').length, bad };
      })()`);
      for (const b of c.bad) bad.push(`${at("credentials")} ${b}`);
      if (c.n !== 2 || c.wheres !== 2) bad.push(`${at("credentials")} ${c.n} fields and ${c.wheres} wheres, want 2 and 2`);
      await keep(app, `${w}x${h}-${mode}-credentials`);
      await app.run(`document.querySelector('.u-sheet.bwcs .u-sheet-x')?.click()`);
      await wait(300);
    }
  }

  // Nothing the page said was an error.
  const errors = app.said.slice(errorsBefore).filter((m) => m.level === "error" && !/^\[network\]/.test(m.text)).map((m) => m.text.slice(0, 200));
  if (errors.length) bad.push(`${at("console")} errors: ${J(errors)}`);
}

test("Cloud sandboxes drawn on the desktop (1440x900, a mouse), Ink and Paper: chips, sizing, one GPU switch, nine to add, each provider's own fields", { skip: SKIP, timeout: 600_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, listen: true, signal: t.signal });
  try {
    const ids = seed(app.hub);
    const bad = [];
    for (const mode of ["ink", "paper"]) await cell(app, ids, 1440, 900, mode, bad);
    assert.deepEqual(bad, [], bad.join("\n"));
  } finally {
    await app.close();
  }
});

test("Cloud sandboxes under a finger on the tablet (834x1194 and 1194x834) and the phone (390x844), Ink and Paper: the same, with 44px targets", { skip: SKIP, timeout: 1_500_000 }, async (t) => {
  const app = await openApp({ width: 834, height: 1194, listen: true, signal: t.signal });
  try {
    const ids = seed(app.hub);
    const bad = [];
    for (const [w, h] of [
      [834, 1194],
      [1194, 834],
      [390, 844],
    ]) {
      await app.send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 2, mobile: true });
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      for (const mode of ["ink", "paper"]) await cell(app, ids, w, h, mode, bad);
    }
    assert.deepEqual(bad, [], bad.join("\n"));
  } finally {
    await app.close();
  }
});
