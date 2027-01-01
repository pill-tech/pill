// The Connection row of a page of Models (`li.acx-conn`), pill-router's and an API provider's: its name stays whole on one
// line however long its status is. On a phone it once wrapped a letter a line, at some lengths of status only, so every
// length is tried, left to right and right to left. Nor is it cut short with an ellipsis, which is one line too. The rows
// it stands among keep their names whole on one line as well.
//
//   PILL_SHOTS=<folder> node --test test/conn-row.test.mjs   (also keeps a picture of each, dark and light)

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { openApp } from "./browser.mjs";
import { mediaRouter } from "./media-router.mjs";

const SHOTS = process.env.PILL_SHOTS || "";
const J = JSON.stringify;
const ACCOUNT = "Anthropic API";
/** Longer than either page says today. */
const LONG = "Unreachable: the address did not answer in time, check that it is running and try again";
const PAGES = [
  { name: "router", hash: "/settings/models/provider/router", title: "pill-router" },
  { name: "provider", hash: `/settings/models/provider/${encodeURIComponent(ACCOUNT)}`, title: ACCOUNT },
];
const VIEWPORTS = [
  { name: "phone", width: 390, height: 844, finger: true },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "desktop", width: 1440, height: 900 },
];
const ROW = `document.querySelector('.us-page li.acx-conn .u-row')`;

/** What the row says as drawn, and each thing wrong with it: as drawn, then saying every length of `LONG` (put back after). */
const MEASURE = `(() => {
  const row = ${ROW}, name = row.querySelector('.u-row-n'), words = row.querySelector('[role=status]'), button = row.querySelector('.u-row-e button');
  const inside = (e) => { const r = document.createRange(); r.selectNodeContents(e); return r; };
  const lines = (e) => new Set([...inside(e).getClientRects()].map((r) => Math.round(r.top))).size;
  // A name that may not wrap ends in an ellipsis (.u-row-n), on one line still.
  const cut = (e) => e.scrollWidth > e.clientWidth;
  // The words seen: a separator said to a screen reader alone (class sr) is drawn nowhere, and stands at the pane's edge.
  const seen = () => { const all = []; const w = document.createTreeWalker(words, NodeFilter.SHOW_TEXT); while (w.nextNode()) if (!w.currentNode.parentElement.closest('.sr')) all.push(...inside(w.currentNode).getClientRects()); return all; };
  const out = { name: name.textContent.trim(), words: words.textContent.trim(), tried: 0, wrong: [] };
  const look = (when) => {
    out.tried++;
    const r = row.getBoundingClientRect();
    if (lines(name) !== 1) out.wrong.push(when + ': the name on ' + lines(name) + ' lines');
    if (cut(name)) out.wrong.push(when + ': the name cut, ' + name.scrollWidth + ' wide in ' + name.clientWidth);
    const said = seen();
    if (!said.length) out.wrong.push(when + ': no words drawn');
    for (const [what, boxes] of [['name', [...inside(name).getClientRects()]], ['words', said], ['button', [button.getBoundingClientRect()]]])
      for (const b of boxes) if (b.left < r.left - 0.5 || b.right > r.right + 0.5) out.wrong.push(when + ': the ' + what + ' past the row, ' + [b.left, b.right].map(Math.round) + ' in ' + [r.left, r.right].map(Math.round));
  };
  look('as drawn');
  for (const n of row.closest('ul').querySelectorAll('.u-row-n')) {
    if (lines(n) !== 1) out.wrong.push('the name ' + n.textContent.trim() + ' on ' + lines(n) + ' lines');
    if (cut(n)) out.wrong.push('the name ' + n.textContent.trim() + ' cut, ' + n.scrollWidth + ' wide in ' + n.clientWidth);
  }
  const was = [...words.childNodes], said = document.createTextNode('');
  try {
    words.replaceChildren(said);
    for (let i = 1; i <= ${LONG.length}; i++) { said.data = ${J(LONG)}.slice(0, i); look(i + ' letters'); }
  } finally {
    words.replaceChildren(...was);
  }
  return out;
})()`;

test("Connection's name stays on one line, whatever its status, on pill-router's page and an API provider's", { timeout: 300_000 }, async (t) => {
  if (SHOTS) mkdirSync(SHOTS, { recursive: true });
  const router = await mediaRouter();
  t.after(() => router.close());
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  t.after(() => app.close());
  const send = async (name, args) => {
    const a = await app.run(`__pill.the().send(${J(name)}, ${J(args)}).answer`);
    assert.ok(a?.ok, `${name}: ${J(a)}`);
  };
  await send("pill_router.connect", { url: router.url });
  await send("api_provider.add", { name: ACCOUNT, preset: "anthropic", wire: "anthropic", models: { "claude-opus-5-6": "" }, harnesses: ["claude-code"], verify: false, key: "demo-anthropic-api" });

  // Every page at every size is looked at before any of it fails the test, so one run says everything that is wrong.
  const wrong = {};
  for (const vp of VIEWPORTS) {
    await app.send("Emulation.setDeviceMetricsOverride", { width: vp.width, height: vp.height, deviceScaleFactor: 0, mobile: vp.width <= 600 });
    await app.send("Emulation.setTouchEmulationEnabled", vp.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    for (const mode of SHOTS ? ["ink", "paper"] : ["ink"])
      for (const page of PAGES) {
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}#/` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);
        await app.run(`(location.hash = ${J(page.hash)}, true)`);
        await app.until(`document.querySelector('.us-page #us-t')?.textContent.trim() === ${J(page.title)} && !!${ROW}`, 20_000);
        // The frame turns a moment after the window does.
        await app.until(`document.documentElement.dataset.uAt === ${J(vp.name === "phone" ? "phone" : "desk")}`);
        for (const dir of ["ltr", "rtl"]) {
          await app.run(`(document.documentElement.dir = ${J(dir)}, ${ROW}.scrollIntoView({ block: 'center' }), true)`);
          const got = await app.run(MEASURE);
          const where = `${page.name}, ${vp.name}, ${mode}, ${dir}`;
          console.log(`${where}: "${got.words}", ${got.tried} looks, ${got.wrong.length} wrong`);
          if (SHOTS) await app.shot(join(SHOTS, `conn-${page.name}-${vp.name}-${mode === "ink" ? "dark" : "light"}-${dir}.png`));
          assert.equal(got.name, "Connection", where);
          assert.equal(got.tried, LONG.length + 1, where);
          if (got.wrong.length) wrong[where] = got.wrong;
        }
        await app.run(`(document.documentElement.dir = '', true)`);
      }
  }
  assert.deepEqual(wrong, {});
});
