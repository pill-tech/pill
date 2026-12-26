// A routine's runs in the app on a real hub, with a day of them behind it: a stretch its check skipped is one line that
// unfolds, and a run in it opens in place with the stretch left unfolded and the focus where it was, on the desktop and on
// the iPad (the phone opens a run as its own screen).
//
//   CHROME=… node --test test/routines-ledger-browser.test.mjs   (needs pill/target/release/pill-hub and a vite build)

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const SEED = resolve(dirname(fileURLToPath(import.meta.url)), "routines-ux-seed.mjs");
const J = JSON.stringify;

test("a run in an unfolded stretch of skipped runs opens, and the stretch stays unfolded", { skip: !process.env.CHROME && "CHROME is not set", timeout: 600_000 }, async (t) => {
  const seeded = mkdtempSync(join(tmpdir(), "routines-ledger-"));
  t.after(() => rmSync(seeded, { recursive: true, force: true }));
  execFileSync(process.execPath, [SEED, seeded], { stdio: "ignore", timeout: 300_000 });
  const { cobalt, routines } = JSON.parse(readFileSync(join(seeded, "routines-ux.json"), "utf8"));
  const had = process.env.ROUTINES_SEED;
  process.env.ROUTINES_SEED = seeded;
  t.after(() => (had === undefined ? delete process.env.ROUTINES_SEED : (process.env.ROUTINES_SEED = had)));

  for (const [frame, width, height] of [["desktop", 1440, 900], ["iPad", 834, 1194]]) {
    await t.test(frame, async (t) => {
      const app = await openApp({ width, height, hover: frame === "desktop", quiet: true, realistic: true, demoScript: SEED, signal: t.signal });
      t.after(() => app.close());
      await app.run(`__pill.go({ project: ${J(cobalt)}, screen: { kind: "runs", id: ${J(routines["Queue depth alert"])} } })`);
      await app.until(`!!document.querySelector('.rt-led .rt-skips .rt-run')`, 30_000);
      const fold = `document.querySelector('.rt-led .rt-skips .rt-run')`;
      const key = await app.run(`${fold}.dataset.k`);
      const at = `document.querySelector('.rt-led [data-k=${J(key)}]')`;
      // The runs under the fold, up to the next line that is not one of them.
      const inside = `(() => { const out = []; for (let li = ${at}.closest('li').nextElementSibling; li && !li.matches('.rt-skips') && /Skipped|Nothing new/i.test(li.textContent); li = li.nextElementSibling) out.push(li.querySelector('.rt-run').dataset.k); return out; })()`;
      const n = Number(/^(\d+) runs skipped/.exec(await app.run(`${at}.querySelector('.rt-ro').textContent.trim()`))?.[1]);
      assert.ok(n >= 3, `a stretch of ${n}`);
      assert.equal(await app.run(`${at}.getAttribute('aria-expanded')`), "false");
      await app.run(`${at}.click()`);
      await app.until(`${at}.getAttribute('aria-expanded') === 'true'`, 5_000);
      const ids = await app.run(inside);
      assert.equal(ids.length, n, "each on its own line");
      // Under the line that folds them: set in from it, one line each, and since when said on it at every width.
      const set = await app.run(`(() => { const box = (e) => e.getBoundingClientRect(); const from = (b) => box(b.querySelector('.rt-rw')).left; const f = ${at}; const one = document.querySelector('.rt-led [data-k=${J(ids[0])}]'); return { words: box(f.querySelector('.rt-ro > span')).left, clock: from(one), high: box(one).height, row: box(f).height, icons: one.querySelectorAll('.rt-ro .u-ic').length, since: f.querySelector('.rt-rs').getClientRects().length > 0 && f.querySelector('.rt-rs').textContent }; })()`);
      assert.ok(Math.abs(set.clock - set.words) < 1, `its clock where the fold's words start: ${J(set)}`);
      assert.deepEqual([set.high, set.icons], [set.row, 0], J(set));
      assert.match(String(set.since), /^Since \d\d:\d\d$/);
      const run = (id) => `document.querySelector('.rt-led [data-k=${J(id)}]')`;
      // Right to left, a line that starts with a number keeps its words' order: "5 runs skipped", never "runs skipped 5".
      const first = await app.run(`(() => { document.documentElement.dir = 'rtl'; const out = [...document.querySelectorAll('.rt-led .rt-skips .rt-ro bdi, .rt-band bdi')].filter((b) => /^\\d+ [a-z]/.test(b.textContent)).map((b) => { const at = (i) => { const r = document.createRange(); r.setStart(b.firstChild, i); r.setEnd(b.firstChild, i + 1); return r.getBoundingClientRect().left; }; return [b.textContent, at(0) < at(b.textContent.length - 1)]; }); document.documentElement.removeAttribute('dir'); return out; })()`);
      assert.ok(first.length >= 3 && first.every(([, kept]) => kept), J(first));
      // One opened, then another: one at a time, the stretch unfolded all along.
      for (const id of [ids[1], ids[2]]) {
        await app.run(`(${run(id)}.focus(), ${run(id)}.click(), true)`);
        await app.until(`!!document.getElementById(${J(`rt-rd-${id}`)})`, 5_000);
        await new Promise((r) => setTimeout(r, 200));
        const look = await app.run(`({ fold: ${at}.getAttribute('aria-expanded'), run: ${run(id)}?.getAttribute('aria-expanded'), open: document.querySelectorAll('.rt-led [id^=rt-rd-]').length, focus: document.activeElement === ${run(id)} })`);
        assert.deepEqual(look, { fold: "true", run: "true", open: 1, focus: true });
        assert.equal((await app.run(inside)).length, n);
      }
      // Folded again, and unfolded: the run is as it was left.
      await app.run(`${at}.click()`);
      await app.until(`${at}.getAttribute('aria-expanded') === 'false' && !${run(ids[2])}`, 5_000);
      await app.run(`${at}.click()`);
      await app.until(`${run(ids[2])}?.getAttribute('aria-expanded') === 'true'`, 5_000);
    });
  }
});
