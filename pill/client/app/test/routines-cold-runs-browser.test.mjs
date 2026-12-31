// Routines opened before its runs are in (board waves/active #94239): nothing else on screen keeps the runs whole, so
// they come after the routines. Until they have, the list and a routine's page are a skeleton: never "Not run yet" for a
// routine that failed this morning, nor that one under On and then moved to Needs attention. Runs that never come are said.
// The runs are held on their way to the worker, however fast the machine, and every frame drawn is looked at.
//
//   CHROME=… node --test test/routines-cold-runs-browser.test.mjs   (needs pill/target/release/pill-hub and a vite build)
//   ROUTINES_DIST=<dir>: another build of the app instead (one without the fix fails here).

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { APP_UP, openApp } from "./browser.mjs";

const SEED = resolve(dirname(fileURLToPath(import.meta.url)), "routines-ux-seed.mjs");
const J = JSON.stringify;
const FAILING = "Invoice run check";

/** Keeps what the page asks of its runs, their list (`lists`) and each row (`rows`), until it is let go. The sidebar's snapshot goes. */
const HOLD = `(() => {
  const post = Worker.prototype.postMessage, held = { lists: [], rows: [] }, open = { lists: false, rows: false };
  const of = (w) => (w?.row?.kind === 'run' ? 'rows' : w?.list?.kind === 'run' ? 'lists' : null);
  Worker.prototype.postMessage = function (m, ...rest) {
    if (m?.op !== 'sub' && m?.op !== 'subs' && m?.op !== 'unsub') return post.call(this, m, ...rest);
    const subs = m.op === 'subs' ? m.subs : m.op === 'sub' ? [{ sub: m.sub, what: m.what }] : [];
    const go = [];
    for (const s of subs) { const k = of(s.what); if (k && !open[k]) held[k].push([this, s]); else go.push(s); }
    const unsubs = (m.op === 'subs' ? m.unsubs : m.op === 'unsub' ? [m.sub] : []).filter((u) => {
      for (const k of ['lists', 'rows']) { const i = held[k].findIndex(([, s]) => s.sub === u); if (i >= 0) { held[k].splice(i, 1); return false; } }
      return true;
    });
    if (go.length || unsubs.length) post.call(this, { op: 'subs', subs: go, unsubs });
  };
  window.__runs = {
    held: () => ({ lists: held.lists.length, rows: held.rows.length }),
    let: (k) => { open[k] = true; for (const [w, s] of held[k].splice(0)) post.call(w, { op: 'subs', subs: [s], unsubs: [] }); return true; },
  };
  // What each frame shows of Routines, each look once.
  window.__looks = [];
  const look = () => {
    const pane = document.querySelector('.main.rt-host');
    if (pane) {
      const row = [...pane.querySelectorAll('.rt-li')].find((li) => li.querySelector('.rn')?.textContent.trim() === ${J(FAILING)});
      const said = JSON.stringify({ skeleton: !!pane.querySelector('.u-sk'), fail: !!pane.querySelector('.u-fail'), rows: pane.querySelectorAll('.rt-li').length, group: row?.closest('.rt-grp').dataset.group ?? null, page: !!pane.querySelector('.rt-band'), trouble: !!pane.querySelector('.rt-trouble'), notYet: /Not run yet/i.test(row?.textContent ?? '') || /Not run yet/i.test(pane.querySelector('.rt-pg')?.textContent ?? '') });
      if (window.__looks.at(-1) !== said) window.__looks.push(said);
    }
    requestAnimationFrame(look);
  };
  requestAnimationFrame(look);
})();`;

test("Routines with its runs still on their way: a skeleton, then how each one really stands", { skip: !process.env.CHROME && "CHROME is not set", timeout: 600_000 }, async (t) => {
  const seeded = mkdtempSync(join(tmpdir(), "routines-cold-"));
  t.after(() => rmSync(seeded, { recursive: true, force: true }));
  execFileSync(process.execPath, [SEED, seeded], { stdio: "ignore", timeout: 300_000 });
  const { cobalt, routines } = JSON.parse(readFileSync(join(seeded, "routines-ux.json"), "utf8"));
  const had = process.env.ROUTINES_SEED;
  process.env.ROUTINES_SEED = seeded;
  t.after(() => (had === undefined ? delete process.env.ROUTINES_SEED : (process.env.ROUTINES_SEED = had)));

  for (const [frame, width, height] of [["desktop", 1440, 900], ["phone", 390, 844]]) {
    await t.test(frame, async (t) => {
      const app = await openApp({ width, height, hover: frame === "desktop", quiet: true, realistic: true, dist: process.env.ROUTINES_DIST ?? "", demoScript: SEED, signal: t.signal });
      t.after(() => app.close());
      await app.send("Page.addScriptToEvaluateOnNewDocument", { source: HOLD });
      const fresh = async (id) => {
        await app.send("Page.navigate", { url: "about:blank" });
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/` });
        await app.until(`!!window.__runs && ${APP_UP}`, 30_000);
        await app.run(`__pill.go({ project: ${J(cobalt)}, screen: { kind: "runs"${id ? `, id: ${J(id)}` : ""} } })`);
        await app.until(`!!document.querySelector('.main.rt-host .rt-pane') && __runs.held().lists > 0`, 20_000);
      };
      const looks = async () => (await app.run(`window.__looks`)).map((x) => JSON.parse(x));
      const now = async () => (await looks()).at(-1);

      // The list. Its filter is there once the routines are: from then on only their runs are waited for.
      await fresh(null);
      await app.until(`!!document.querySelector('.rt-listpg .rt-tools')`, 20_000);
      const cold = { skeleton: true, fail: false, rows: 0, group: null, page: false, trouble: false, notYet: false };
      assert.deepEqual(await now(), cold, "the routines are in, their runs are not");
      // The list of runs in, the runs themselves not.
      await app.run(`__runs.let('lists')`);
      await app.until(`__runs.held().rows > 0`, 10_000);
      assert.deepEqual(await now(), cold, "how many there are is not how they went");
      // Longer than a list may take: said, with a way to try again, and right again by itself once they come.
      await app.until(`!!document.querySelector('.rt-listpg .u-fail button')`, 15_000);
      await app.run(`__runs.let('rows')`);
      await app.until(`!!document.querySelector('.rt-listpg .rt-li')`, 10_000);
      await new Promise((r) => setTimeout(r, 300));
      const seen = await looks();
      const drawn = seen.filter((x) => x.rows);
      assert.ok(drawn.length > 0 && drawn.every((x) => x.group === "attention" && !x.skeleton && !x.fail), `from its first frame on where it belongs: ${J(seen)}`);
      assert.ok(seen.every((x) => !x.notYet), J(seen));

      // A routine's own page, opened at its address.
      await fresh(routines[FAILING]);
      await new Promise((r) => setTimeout(r, 1_000));
      assert.deepEqual(await now(), cold, "its page waits as the list does");
      await app.run(`(__runs.let('lists'), __runs.let('rows'))`);
      await app.until(`!!document.querySelector('.rt-pg .rt-band') && !!document.querySelector('.rt-pg .rt-led')`, 10_000);
      await new Promise((r) => setTimeout(r, 300));
      const page = await looks();
      const up = page.filter((x) => x.page);
      assert.ok(up.length > 0 && up.every((x) => x.trouble), `what is wrong is said with the page, not after it: ${J(page)}`);
      assert.ok(page.every((x) => !x.notYet), J(page));
    });
  }
});
