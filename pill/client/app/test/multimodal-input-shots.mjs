#!/usr/bin/env node
// Pictures of MM-4 on the real app and a real hub, for the UI Quality Gate, each checked as it is taken: the composer's
// media chips with their icons and titles (on Claude Code and on Codex, those sent by path saying so, the rest not, and
// under a finger no chip's x taking a tap meant for its neighbour), an account's models with their tags, one's
// capabilities open to change, the change kept by the hub and through a reload, the capabilities of a model added by
// hand and of a provider being added, a subscription's models, and pill-router's. Desktop 1440x900 with a mouse, tablet
// 834x1194 and phone 390x844 with a finger, Ink and Paper; the chips, the editor and pill-router's rows right to left too.
//
//   CHROME=… node test/multimodal-input-shots.mjs <folder>
// Writes <folder>/*.png and manifest.json; exits 1 when a check failed.

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { LAYER } from "./account-layer.mjs";
import { openApp } from "./browser.mjs";
import { mediaRouter } from "./media-router.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const out = resolve(process.argv[2] ?? "shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const VIEWPORTS = [
  { name: "desktop", width: 1440, height: 900 },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
const manifest = { shots: [], fails: [] };

const router = await mediaRouter();

const app = await openApp({ width: 1440, height: 900, hover: true });
const rows = (kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", app.hub]).toString()).result.map((r) => r.row);
const settle = async (ok, what) => {
  for (let i = 0; i < 200; i++) {
    if (ok()) return;
    await sleep(100);
  }
  throw new Error(`never: ${what}`);
};
const send = async (name, args) => {
  const a = await app.run(`__pill.the().send(${J(name)}, ${J(args)}).answer`);
  if (!a?.ok) throw new Error(`${name}: ${J(a)}`);
  return a;
};
const ACCOUNT = "Anthropic API";
const MODEL = "claude-opus-5-6";
/** Claude Max as its provider's sign-in leaves it: its models found, with what each takes. */
const SUBSCRIBED = {
  state: "ok",
  credential: "stored",
  cause: "",
  catalog: {
    models: Object.fromEntries(
      [["claude-opus-5-6", {}], ["claude-sonnet-5-6", {}], ["claude-haiku-5-5", { is_small_fast: true }]].map(([id, more]) => [id, { id, source: "discovered", enabled: true, vision_known: true, pdf_known: true, caps: { supports_tools: true, supports_reasoning: true, supports_vision: true, supports_pdf: true, is_small_fast: false, context_window: 1_000_000, ...more } }]),
    ),
    discovery: { at: Date.now() - 120_000, ok: true, found: 3 },
  },
};
const entry = () => rows("account").find((a) => a.name === ACCOUNT)?.catalog?.models?.[MODEL];

try {
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col, .main')`, 30_000);
  await send("pill_router.connect", { url: router.url });
  await settle(() => Object.keys(rows("workspace")[0]?.pill_router?.models ?? {}).length === 3, "pill-router's three models");
  // The seed's Claude sign-in is signed out: Claude Code runs on an API provider of its own here.
  await send("api_provider.add", { name: ACCOUNT, preset: "anthropic", wire: "anthropic", models: { [MODEL]: "", "claude-sonnet-5-6": "", "claude-haiku-5-5": "" }, harnesses: ["claude-code"], verify: false, key: "demo-anthropic-api" });
  await send("harness.set_auth", { harness: "claude-code", mode: "api", provider: ACCOUNT });
  await send("account.set_model", { account: ACCOUNT, model: MODEL, caps: { supports_vision: true, supports_pdf: true } });
  // The seed turns off the provider Codex runs on: on, so a Codex thread can be started.
  await send("account.turn_on", { account: "OpenRouter" });
  const claude = (await send("thread.create", { title: "Launch film review", model: MODEL, harness: "claude-code" })).output.row.id;
  const codex = (await send("thread.create", { title: "Brief for the encoder", model: "GPT-6 Terra", harness: "codex" })).output.row.id;

  let coarse = false;
  const fresh = async (vp, mode, hash, ready) => {
    await app.send("Emulation.setDeviceMetricsOverride", { width: vp.width, height: vp.height, deviceScaleFactor: 0, mobile: vp.width <= 600 });
    if (vp.finger && !coarse) {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: ["hover", "any-hover"].map((name) => ({ name, value: "none" })).concat(["pointer", "any-pointer"].map((name) => ({ name, value: "coarse" }))) });
      coarse = true;
    }
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}#/` });
    await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);
    await app.run(typeof hash === "string" ? `(location.hash = ${J(hash)}, true)` : `(__pill.go(${J(hash)}), true)`);
    await app.until(ready, 20_000);
    await sleep(700);
  };
  /** `over`: what the picture is of. Nothing else (a review left open, a sheet) may lie on it. */
  const shoot = async (vp, mode, name, over, checks) => {
    await sleep(350);
    const seen = await app.run(`(() => { const e = ${over}; if (!e) return false; const r = e.getBoundingClientRect(); const x = (Math.max(r.left, 0) + Math.min(r.right, innerWidth)) / 2, y = (Math.max(r.top, 0) + Math.min(r.bottom, innerHeight)) / 2; const hit = document.elementFromPoint(x, y); return !!hit && (e.contains(hit) || hit.contains(e)) && !hit.closest('dialog, [role=dialog], .dlv, .rvw') === !e.closest('dialog, [role=dialog], .dlv, .rvw'); })()`);
    const f = `${name}-${vp.name}-${mode === "ink" ? "dark" : "light"}.png`;
    await app.shot(join(out, f));
    const overflow = await app.run(`document.documentElement.scrollWidth > innerWidth + 1`);
    const failed = [...(seen ? [] : ["what it shows is covered or off the screen"]), ...(overflow ? ["the page overflows sideways"] : []), ...checks.filter(([, ok]) => !ok).map(([what]) => what)];
    manifest.shots.push({ file: f, failed });
    for (const w of failed) manifest.fails.push(`${f}: ${w}`);
    console.log(`${failed.length ? "FAIL" : "ok  "} ${f}${failed.length ? `: ${failed.join("; ")}` : ""}`);
  };
  const CHIPS = `[...document.querySelectorAll('#msg .ich')].map((c) => [c.dataset.file, c.querySelector('use')?.getAttribute('href')?.replace('#', ''), c.getAttribute('title'), c.querySelector('.icby')?.textContent ?? ''])`;
  /** Each chip's name opens it and its drawn x takes it off, from their top to their foot: never a neighbour's x over them. */
  const OWN_TAPS = `[...document.querySelectorAll('#msg .ich')].flatMap((c) => { const at = (e, k) => { const r = e.getBoundingClientRect(); return document.elementFromPoint((r.left + r.right) / 2, k ? (k < 0 ? r.top + 3 : r.bottom - 3) : (r.top + r.bottom) / 2); }; const name = c.querySelector('.icht'), x = c.querySelector('.icx'); return [-1, 0, 1].flatMap((k) => { const n = at(name, k), d = at(x, k); return [...(n && c.contains(n) && !n.closest('.icx') ? [] : [name.textContent + ' name ' + k]), ...(d && x.contains(d) ? [] : [name.textContent + ' x ' + k])]; }); })`;
  /** Lines of chips: the clear space over each, how far each starts from the first, and how far chips beside each other are from level. */
  const LINES = `(() => { const r = [...document.querySelectorAll('#msg .ich')].map((c) => c.getBoundingClientRect()); const next = r.slice(1).map((b, i) => ({ gap: Math.round((b.top - r[i].bottom) * 10) / 10, left: b.left, down: b.top > r[i].top + 8 })).filter((b) => b.down); const beside = r.slice(1).map((b, i) => b.top - r[i].top).filter((d) => Math.abs(d) <= 8); return { gaps: next.map((b) => b.gap), starts: next.slice(1).map((b) => Math.round(b.left - next[0].left)), steps: beside.map((d) => Math.round(d * 10) / 10) }; })()`;
  const flat = (sel) => `[...document.querySelectorAll(${J(sel)})].every((e) => { const c = getComputedStyle(e); const r = e.getBoundingClientRect(); return parseFloat(c.borderRadius) >= r.height / 2 && c.boxShadow === 'none' && c.borderTopWidth === '0px'; })`;
  /** Lines of chips as close as one line of words to the next, on one start edge, level along each: no blank line opens between them. */
  const lines = async (vp) => {
    const l = await app.run(LINES);
    return [`lines of chips evenly apart, on one edge, level (${J(l)})`, l.steps.every((d) => Math.abs(d) <= 0.5) && l.gaps.every((g) => g >= (vp.finger ? 3 : 1) && g <= 8) && l.starts.every((d) => Math.abs(d) <= 1)];
  };
  /** Files of real sizes pasted into the words, as a member pastes them. */
  const paste = (words, files) =>
    app.run(`(async () => {
      // A clip that plays, recorded here from the page's own canvas.
      const clip = async () => {
        const c = document.createElement('canvas'); c.width = 640; c.height = 360; const g = c.getContext('2d');
        const rec = new MediaRecorder(c.captureStream(30), { mimeType: 'video/webm' }); const parts = []; rec.ondataavailable = (e) => parts.push(e.data);
        const done = new Promise((ok) => (rec.onstop = ok)); rec.start();
        for (let i = 0; i < 30; i++) { g.fillStyle = '#23211d'; g.fillRect(0, 0, 640, 360); g.fillStyle = '#efe9dc'; g.fillRect(40 + i * 12, 150, 180, 60); await new Promise((ok) => setTimeout(ok, 33)); }
        rec.stop(); await done; return new Blob(parts, { type: 'video/webm' });
      };
      const video = await clip();
      const frame = await new Promise((ok) => { const c = document.createElement('canvas'); c.width = c.height = 320; const g = c.getContext('2d'); g.fillStyle = '#7a8f6a'; g.fillRect(0, 0, 320, 320); g.fillStyle = '#efe9dc'; g.fillRect(0, 0, 160, 160); g.fillRect(160, 160, 160, 160); c.toBlob(ok, 'image/png'); });
      const t = document.querySelector('#msg'); t.focus(); t.value = ${J(words)};
      const r = document.createRange(); r.selectNodeContents(t); r.collapse(false); const s = getSelection(); s.removeAllRanges(); s.addRange(r);
      const d = new DataTransfer();
      for (const [name, type, size, head] of ${J(files)}) { if (!size) { d.items.add(new File([type.startsWith('image/') ? frame : video], name, { type })); continue; } const b = new Uint8Array(size); b.set([...head].map((c) => c.charCodeAt(0))); d.items.add(new File([b], name, { type })); }
      t.dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true }));
      return true;
    })()`);
  const VIDEO = ["launch-cut-4.webm", "video/webm", 0, ""];
  const AUDIO = ["voiceover-take-2.mp3", "audio/mpeg", 300_000, "ID3\x04"];
  const PDF = ["storyboard.pdf", "application/pdf", 200_000, "%PDF-1.7"];
  const PICTURE = ["frame-12.png", "image/png", 0, ""];
  const BIG = ["full-script.pdf", "application/pdf", 23 * 1048576, "%PDF-1.7"];
  const kept = (n) => `document.querySelectorAll('#msg .ich').length === ${n} && !document.querySelector('#msg .icsp')`;
  const empty = async () => {
    await app.run(`(() => { const t = document.querySelector('#msg'); t.value = ''; return true; })()`);
    await app.until(`!document.querySelector('#msg .ich')`, 5_000);
  };
  const eq = (a, b) => J(a) === J(b);
  const FLAGS = ["Tools", "Reasoning", "Small and fast", "Vision", "PDF", "Audio", "Video"];
  /** A capability form's shape: its columns (the switches' start edges), the field's under them, and each row's name on its first line. */
  const form = (root) => `(() => { const f = ${root}; const caps = [...f.querySelectorAll('.acx-cap')]; const box = (e) => e.getBoundingClientRect(); const lefts = [...new Set(caps.map((c) => Math.round(box(c.querySelector('[role=switch]')).left)))].sort((a, b) => a - b); const mid = (e) => (box(e).top + box(e).bottom) / 2; const rows = [...f.querySelectorAll('.stfr')].filter((r) => r.querySelector('.acx-cap')); return { cols: lefts.length, wide: f.querySelector('.acx-capw').clientWidth, field: Math.round(box(f.querySelector('.acx-ctx')).left) - lefts[0], names: rows.map((r) => Math.round(mid(r.querySelector('.ilb>.kl')) - mid(r.querySelector('[role=switch]')))), lines: caps.map((c) => { const r = document.createRange(); r.selectNodeContents(c.querySelector('.kl')); return new Set([...r.getClientRects()].map((x) => Math.round(x.top))).size; }) }; })()`;
  const shaped = (vp, f) => [
    [`${vp.finger ? "two" : "four"} columns, the first on the field's start edge (${J(f)})`, f.cols === (vp.finger ? 2 : 4) && Math.abs(f.field) <= 1],
    ["each name on one line", f.lines.every((n) => n === 1)],
    ["Supports and Input on their first line of switches", vp.name === "phone" || f.names.every((d) => Math.abs(d) <= 1)],
  ];
  /** The space between a label and its info mark, on whichever side it stands. */
  const TIP_GAP = (root) => `(() => { const l = ${root}.querySelector('.ilb:has(.inf)'); const k = l.querySelector('.kl').getBoundingClientRect(), i = l.querySelector('.inf .ic').getBoundingClientRect(); return Math.round(i.left > k.left ? i.left - k.right : k.left - i.right); })()`;
  const page = (t) => `document.querySelector('.us-page #us-t')?.textContent.trim() === ${J(t)}`;
  const li = `[...document.querySelectorAll('.us-page .acx-m')].find((m) => m.querySelector('.u-row-n')?.textContent.trim() === ${J(MODEL)})`;

  for (const vp of VIEWPORTS)
    for (const mode of ["ink", "paper"]) {
      await fresh(vp, mode, { project: null, screen: { kind: "thread", id: claude } }, `!!document.querySelector('#msg')`);
      await paste("Check the cut against the script ", [VIDEO, AUDIO, PDF, BIG]);
      await app.until(kept(4), 60_000);
      const a = await app.run(CHIPS);
      await shoot(vp, mode, "composer-claude-code", `document.querySelector('form.comp')`, [
        [`each kind's icon (${J(a)})`, eq(a.map(([k, i]) => [k, i]), [["video", "i-play"], ["audio", "i-speak"], ["pdf", "i-doc"], ["pdf", "i-doc"]])],
        ["by path: the video, the audio and the PDF past 22 MB", eq(a.map(([, , t]) => /sent by path$/.test(t)), [true, true, false, true]) && /over 22 MB, sent by path$/.test(a[3][2])],
        ["said on those chips, and on no other", eq(a.map(([, , , by]) => by), ["by path", "by path", "", "by path"])],
        ["the chips are flat capsules", await app.run(flat("#msg .ich"))],
        ...(vp.finger
          ? await (async () => {
              const taps = await app.run(OWN_TAPS);
              return [[`each tap its own chip's (${J(taps)})`, taps.length === 0]];
            })()
          : []),
        await lines(vp),
      ]);
      await app.run(`(document.documentElement.dir = 'rtl', true)`);
      await shoot(vp, mode, "composer-claude-code-rtl", `document.querySelector('form.comp')`, [["the x at each chip's own end", await app.run(`[...document.querySelectorAll('#msg .ich')].every((c) => c.querySelector('.icx').getBoundingClientRect().right < c.querySelector('.icht').getBoundingClientRect().left)`)]]);
      await app.run(`(document.documentElement.dir = '', true)`);
      await empty();

      await fresh(vp, mode, { project: null, screen: { kind: "thread", id: codex } }, `!!document.querySelector('#msg')`);
      await paste("Encode this ", [VIDEO, PDF, PICTURE]);
      await app.until(`${kept(3)} && !!document.querySelector('#msg .icth')`, 30_000);
      const c = await app.run(CHIPS);
      await shoot(vp, mode, "composer-codex", `document.querySelector('form.comp')`, [[`the video and the PDF by path on ChatGPT, never the picture (${J(c)})`, eq(c.map(([k, , t, by]) => [k, /, sent by path$/.test(t), by]), [["video", true, "by path"], ["pdf", true, "by path"], ["picture", false, ""]])], await lines(vp)]);
      // A chip opens its file in review, as before.
      await app.run(`(document.querySelector('#msg .ich[data-file=video]').click(), true)`);
      const opened = await app.until(`(document.querySelector('video')?.readyState ?? 0) >= 2 && !document.querySelector('video').error`, 15_000).then(() => true, () => false);
      await shoot(vp, mode, "composer-video-open", `document.querySelector('video')`, [["the video's chip opens it, and it plays", opened]]);
      await app.send("Page.navigate", { url: "about:blank" });
      await fresh(vp, mode, { project: null, screen: { kind: "thread", id: codex } }, `!!document.querySelector('#msg')`);
      await empty();

      await fresh(vp, mode, `/settings/models/provider/${encodeURIComponent(ACCOUNT)}`, `!!${li}`);
      const tags = `[...${li}.querySelectorAll('.tag')].map((t) => t.textContent.trim())`;
      const t0 = await app.run(tags);
      await app.run(`(${li}.scrollIntoView({ block: 'center' }), true)`);
      await shoot(vp, mode, "account-models", li, [[`Vision then PDF among its tags (${J(t0)})`, t0.indexOf("PDF") === t0.indexOf("Vision") + 1 && t0.includes("Vision") && !t0.includes("Audio")], ["tags are flat pills", await app.run(flat(".us-page .acx-m .tag"))]]);
      await app.run(`(${li}.querySelector('.u-ib[aria-expanded]').click(), true)`);
      await app.until(`!!${li}.querySelector('.acx-edit')`, 5_000);
      const sw = (n) => `[...${li}.querySelectorAll('.acx-edit .acx-cap')].find((x) => x.querySelector('.kl').textContent.trim() === ${J(n)}).querySelector('[role=switch]')`;
      const start = await app.run(`[...${li}.querySelectorAll('.acx-edit .acx-cap')].map((x) => [x.querySelector('.kl').textContent.trim(), x.querySelector('[role=switch]').getAttribute('aria-checked') === 'true'])`);
      const window0 = await app.run(`${li}.querySelector('.acx-edit .acx-ctx input').value`);
      // Pressed on its name, not its switch.
      await app.run(`(${sw("Audio")}.closest('.acx-cap').querySelector('.kl').click(), ${li}.scrollIntoView({ block: 'center' }), document.activeElement?.blur?.(), true)`);
      const save = await app.run(`[...${li}.querySelectorAll('.acx-edit .stfa button')].map((b) => Math.round(b.getBoundingClientRect().height))`);
      const said = [
        [`every capability, as the model has it (${J(start)}, ${window0})`, eq(start.map(([n]) => n), FLAGS) && eq(start.filter(([, on]) => on).map(([n]) => n), t0.filter((x) => ["Tools", "Reasoning", "Vision", "PDF"].includes(x))) && t0.includes(`${window0} context`)],
        ["not said twice in its tags", eq(await app.run(tags), ["Custom"])],
        ["one kind of switch, and Save on the row's end edge", await app.run(`(() => { const l = ${li}; const end = l.getBoundingClientRect().right; return [...l.querySelectorAll('[role=switch]')].every((x) => x.classList.contains('u-switch')) && Math.abs([...l.querySelectorAll('.acx-edit .stfa button')].at(-1).getBoundingClientRect().right - end) <= 1; })()`)],
        [`44px under a finger (${save})`, !vp.finger || save.every((h) => h >= 44)],
        ["a press on a name is its switch's", (await app.run(`${sw("Audio")}.getAttribute('aria-checked')`)) === "true"],
        ...shaped(vp, await app.run(form(`${li}.querySelector('.acx-edit')`))),
      ];
      const tip = await app.run(TIP_GAP(`${li}.querySelector('.acx-edit')`));
      await shoot(vp, mode, "account-model-edit", `${li}.querySelector('.acx-edit')`, said);
      await app.run(`(document.documentElement.dir = 'rtl', true)`);
      const tipRtl = await app.run(TIP_GAP(`${li}.querySelector('.acx-edit')`));
      await shoot(vp, mode, "account-model-edit-rtl", `${li}.querySelector('.acx-edit')`, [[`the info mark as far from its label as left to right (${tip}, ${tipRtl})`, tip > 0 && tip === tipRtl]]);
      await app.run(`(document.documentElement.dir = '', true)`);
      await app.run(`(${li}.querySelector('.acx-edit').requestSubmit(), true)`);
      await settle(() => entry()?.caps?.supports_audio === true, "the hub keeps Audio on");
      const e = entry();
      manifest.fails.push(...(e.audio_known === true && e.caps.supports_pdf === true && !e.video_known && !e.tools_known ? [] : [`${vp.name} ${mode}: more than Audio changed: ${J(e)}`]));
      // Kept through a reload, then put back for the next frame.
      await fresh(vp, mode, `/settings/models/provider/${encodeURIComponent(ACCOUNT)}`, `!!${li} && ${tags}.includes('Audio')`);
      await send("account.set_model", { account: ACCOUNT, model: MODEL, caps: { supports_audio: false } });

      await app.run(`(() => { const i = document.querySelector('.us-page .acx-addm input'); i.focus(); i.value = 'claude-lab-1'; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
      await app.until(`!!document.querySelector('.us-page .acx-addm details')`, 5_000);
      await app.run(`(() => { const d = document.querySelector('.us-page .acx-addm details'); d.open = true; d.scrollIntoView({ block: 'center' }); document.activeElement?.blur?.(); return true; })()`);
      const add = await app.run(`[...document.querySelectorAll('.us-page .acx-addm .acx-cap .kl')].map((k) => k.textContent.trim())`);
      await shoot(vp, mode, "add-model", `document.querySelector('.us-page .acx-addm .acx-caps')`, [[`every capability offered (${J(add)})`, eq(add, FLAGS)], ...shaped(vp, await app.run(form("document.querySelector('.us-page .acx-addm')")))]);

      // A provider of the member's own being added, its models' capabilities open.
      const ADD = `document.querySelector('.us-page form[aria-label^="Add "]')`;
      const custom = `[...document.querySelectorAll('.us-page .acx-add li.acx-preset button.u-row')].find((b) => b.querySelector('.u-row-n')?.textContent.trim() === 'Custom')`;
      await fresh(vp, mode, "/settings/models/provider/add", `!!${custom}`);
      await app.run(`(${custom}.click(), true)`);
      await app.until(`!!${ADD}?.querySelector('details.acx-capsx')`, 5_000);
      await app.run(`(() => { const d = ${ADD}.querySelector('details.acx-capsx'); d.open = true; d.scrollIntoView({ block: 'center' }); document.activeElement?.blur?.(); return true; })()`);
      const mine = await app.run(`[...${ADD}.querySelectorAll('.acx-cap .kl')].map((k) => k.textContent.trim())`);
      await shoot(vp, mode, "add-provider", `${ADD}.querySelector('.acx-caps')`, [[`every capability offered (${J(mine)})`, eq(mine, FLAGS)], ...shaped(vp, await app.run(form(ADD)))]);

      // A subscription's models. The demo's Claude sign-in is signed out: signed in here on the page alone (account-layer.mjs).
      await fresh(vp, mode, "/settings", `!!document.querySelector('.us-page, .us-side')`);
      await app.run(LAYER);
      await app.run(`(window.__shot.patch.set("Claude Max", ${J(SUBSCRIBED)}), window.__shot.tell(), location.hash = '#/settings/models/provider/Claude%20Max', true)`);
      const sub = `[...document.querySelectorAll('.us-page .acx-m')].find((m) => m.querySelector('.u-row-n')?.textContent.trim() === 'claude-opus-5-6')`;
      await app.until(`!!${sub}`, 15_000);
      const st = await app.run(`[...${sub}.querySelectorAll('.tag')].map((t) => t.textContent.trim())`);
      await app.run(`(${sub}.querySelector('.u-ib[aria-expanded]').click(), true)`);
      await app.until(`!!${sub}.querySelector('.acx-edit')`, 5_000);
      await app.run(`(${sub}.scrollIntoView({ block: 'center' }), document.activeElement?.blur?.(), true)`);
      await shoot(vp, mode, "subscription-model-edit", `${sub}.querySelector('.acx-edit')`, [["with no Remove in the list, each switch ends its row", await app.run(`[...document.querySelectorAll('.us-page .acx-m')].every((m) => Math.abs(m.querySelector('.acx-mx [role=switch]').getBoundingClientRect().right - m.getBoundingClientRect().right) <= 1)`)], [`its tags as its provider said (${J(st)})`, eq(st.slice(1), ["Tools", "Reasoning", "Vision", "PDF", "1M context"])], ...shaped(vp, await app.run(form(`${sub}.querySelector('.acx-edit')`)))]);

      await fresh(vp, mode, "/settings/models/provider/router", `${page("pill-router")} && document.querySelectorAll('.us-page .pr-models .acx-m').length === 3`);
      const pr = await app.run(`(() => { const l = [...document.querySelectorAll('.us-page .pr-models .acx-m')]; l[0].scrollIntoView({ block: 'center' }); return Object.fromEntries(l.map((m) => [m.querySelector('.u-row-n').textContent.trim(), [...m.querySelectorAll('.tag')].map((t) => t.textContent.trim())])); })()`);
      await shoot(vp, mode, "router-models", `document.querySelector('.us-page .pr-models .acx-m')`, [[`pill-router's own word (${J(pr)})`, eq(pr["gemini-4-neon"], ["Chat", "Vision", "PDF", "Audio", "Video"]) && eq(pr["gpt-6-sol"], ["Responses", "Vision"])], ["the count on its heading's line", await app.run(`(() => { const r = document.createRange(); r.selectNodeContents(document.querySelector('.us-page .pr-models h2')); const h = r.getBoundingClientRect(), n = document.querySelector('.us-page .pr-models .u-set-note').getBoundingClientRect(); return Math.abs((h.top + h.bottom) / 2 - (n.top + n.bottom) / 2) <= 1; })()`)]]);
      await app.run(`(document.documentElement.dir = 'rtl', true)`);
      await shoot(vp, mode, "router-models-rtl", `document.querySelector('.us-page .pr-models .acx-m')`, [["the count in its order, its first number first", await app.run(`(() => { const t = document.querySelector('.us-page .pr-models .u-set-note').firstChild; const at = (i) => { const r = document.createRange(); r.setStart(t, i); r.setEnd(t, i + 1); return r.getBoundingClientRect().left; }; return at(0) < at(2) && at(2) < at(t.length - 1); })()`)], ["the count clear of its heading", await app.run(`(() => { const r = document.createRange(); r.selectNodeContents(document.querySelector('.us-page .pr-models h2')); const h = r.getBoundingClientRect(); return document.querySelector('.us-page .pr-models .u-set-note').getBoundingClientRect().right < h.left; })()`)]]);
      await app.run(`(document.documentElement.dir = '', true)`);
    }
} catch (e) {
  manifest.fails.push(String(e?.stack ?? e));
  console.log(`FAIL ${e?.stack ?? e}`);
  await app.shot(join(out, "failed.png")).catch(() => {});
} finally {
  writeFileSync(join(out, "manifest.json"), J(manifest, null, 2));
  await app.close();
  router.close();
}
console.log(`${manifest.shots.length} shots, ${manifest.fails.length} fails, in ${out}`);
process.exit(manifest.fails.length ? 1 : 0);
