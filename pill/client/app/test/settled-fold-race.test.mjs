// Settled opened a moment after a thread was settled elsewhere (another device, an agent, the hub's own command) ends
// open, with the thread in it. Two moments could close it: the hub's page read from its own copy just before the settle
// reached it ("none": the fold closes and opens again as the row comes, shell/foldOpen.ts), and the page's answer
// landing before its rows reached the list (the thread read as restored: `@pill/sync`'s engine tells the rows first,
// its working-set.test.ts). Then: Settled left open as the column moves to another project reads that list's page too,
// also when it moved before the hub's first welcome, when nothing could be read yet.
// Desktop, an iPad and a phone. Needs a headless Chrome (`CHROME`) and a built hub.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const live = !!process.env.CHROME;
const { openApp } = live ? await import("./browser.mjs") : {};
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());

const LI = (id) => `document.querySelector('.col li.trw[data-thread-id="${id}"]')`;
const HEAD = `document.querySelector('.col .tfl[aria-label=Settled] .fh')`;
const IN_FOLD = (name) => `[...document.querySelectorAll('.col .tfl[aria-label=Settled] .tfl-body li.trw')].some((l) => l.querySelector(':scope>.row .one')?.textContent === ${J(name)})`;
/** Every change to Settled's head from now on: its `aria-expanded`, and whether the fold was there at all. */
const WATCH = `(() => {
  window.__settled = [];
  const say = () => { const h = ${HEAD}; const v = h ? h.getAttribute('aria-expanded') : 'gone'; if (__settled.at(-1) !== v) __settled.push(v); };
  new MutationObserver(say).observe(document.querySelector('.col'), { subtree: true, childList: true, attributes: true, attributeFilter: ['aria-expanded'] });
  say();
  return true;
})()`;

const VIEWS = [
  { name: "desktop", width: 1440, height: 900 },
  { name: "tablet", width: 834, height: 1194, touch: true },
  { name: "phone", width: 390, height: 844, touch: true, phone: true },
];

for (const v of VIEWS) {
  test(`${v.name}: Settled opened just after a thread was settled elsewhere ends open and shows it`, { skip: !live && "CHROME is not set" }, async (t) => {
    // A tap or a click a moment after the settle: the window the race lives in. A few times, each on a page of its own
    // (Settled's first page is read once a line, as it first opens).
    for (let n = 0; n < 3; n++) {
      const app = await openApp({ width: v.width, height: v.height, hover: !v.touch, signal: t.signal });
      try {
        if (v.phone) await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height: v.height, deviceScaleFactor: 2, mobile: true });
        if (v.touch) {
          await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
          await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
        }
        const title = `Settled elsewhere ${v.name} ${n}`;
        const id = cmd(app.hub, "thread.create", { title, harness: "claude-code" }).result.output.row.id;
        await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
        await app.until(`!!${LI(id)} && !!${HEAD} && ${HEAD}.getAttribute('aria-expanded') === 'false'`, 15_000);
        await app.run(WATCH);
        cmd(app.hub, "thread.archive", { thread: id });
        // As a press makes it: a tap gives the head no focus (WebKit), a click does; the fold must hold either way.
        if (v.touch) await app.run(`${HEAD}.click()`);
        else await app.run(`(${HEAD}.focus(), ${HEAD}.click())`);
        await app.until(`${IN_FOLD(title)} && !${LI(id)}`, 15_000).catch(async (e) => {
          const state = await app.run(`(() => { const f = document.querySelector('.col .tfl[aria-label=Settled]'); return { seen: window.__settled, head: ${HEAD}?.outerHTML.slice(0, 200) ?? null, body: f ? [...f.querySelectorAll('li')].map((l) => l.textContent.trim().slice(0, 60)) : null, inList: !!${LI(id)}, rows: [...document.querySelectorAll('.col li.trw')].map((l) => [l.dataset.rowId?.slice(-6), l.textContent.trim().slice(0, 40)]), page: (() => { try { return JSON.stringify(__pill.paging?.state?.('threads', { homeOnly: true, bucket: 'settled' }) ?? null); } catch { return 'n/a'; } })() }; })()`).catch((x) => String(x));
          throw new Error(`${e.message}\nstate: ${JSON.stringify(state)}`);
        });
        await new Promise((r) => setTimeout(r, 300));
        const seen = await app.run(`__settled`);
        assert.equal(seen.at(-1), "true", `${v.name} #${n}: ends open (${seen.join(" -> ")})`);
      } finally {
        await app.close();
      }
    }
  });
}

test("Settled left open as the column moves to another project reads that project's first page", { skip: !live && "CHROME is not set" }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const made = (name, args) => cmd(app.hub, name, args).result.output.row.id;
    const [a, b] = ["Settled reads A", "Settled reads B"].map((name) => made("project.create", { name }));
    for (const project of [a, b]) {
      made("thread.create", { project, title: `Open in ${project}`, harness: "claude-code" });
      cmd(app.hub, "thread.archive", { thread: made("thread.create", { project, title: `Done in ${project}`, harness: "claude-code" }) });
    }
    // Every page of threads the screens ask the hub for, by project and bucket.
    await app.run(`(() => { const t = __pill.the(); const ask = t.threadsPage.bind(t); window.__asked = []; t.threadsPage = (q) => { __asked.push([q.project ?? null, q.bucket ?? null].join()); return ask(q); }; return true; })()`);
    const asked = (project) => app.run(`__asked.filter((k) => k === ${J(`${project},settled`)}).length`);
    await app.run(`__pill.go({ project: ${J(a)}, screen: { kind: "none" } })`);
    await app.until(`!!${HEAD} && document.querySelector('.col').textContent.includes(${J(`Open in ${a}`)})`, 15_000);
    assert.equal(await asked(a), 0, "closed: read on demand");
    await app.run(`${HEAD}.click()`);
    await app.until(IN_FOLD(`Done in ${a}`), 15_000);
    assert.equal(await asked(a), 1);
    await app.run(`__pill.go({ project: ${J(b)}, screen: { kind: "none" } })`);
    await app.until(`document.querySelector('.col').textContent.includes(${J(`Open in ${b}`)}) && ${HEAD}?.getAttribute('aria-expanded') === 'true' && ${IN_FOLD(`Done in ${b}`)}`, 15_000);
    await app.until(`__asked.includes(${J(`${b},settled`)})`, 5_000);
    // Back again: both are read already, neither is asked twice.
    await app.run(`__pill.go({ project: ${J(a)}, screen: { kind: "none" } })`);
    await app.until(IN_FOLD(`Done in ${a}`), 15_000);
    await new Promise((r) => setTimeout(r, 300));
    assert.deepEqual([await asked(a), await asked(b)], [1, 1], "once a list a line");
  } finally {
    await app.close();
  }
});

test("Settled open before the first welcome: the project moved to has its first page read once the hub is there, once; closed, nothing is", { skip: !live && "CHROME is not set" }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, restartable: true, signal: t.signal });
  try {
    const made = (name, args) => cmd(app.hub, name, args).result.output.row.id;
    const [a, b] = ["Early A", "Early B"].map((name) => made("project.create", { name }));
    for (const project of [a, b]) {
      made("thread.create", { project, title: `Open in ${project}`, harness: "claude-code" });
      cmd(app.hub, "thread.archive", { thread: made("thread.create", { project, title: `Done in ${project}`, harness: "claude-code" }) });
    }
    const go = (project) => app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    const at = (project) => app.until(`document.querySelector('.col').textContent.includes(${J(`Open in ${project}`)})`, 15_000);
    // Both lists read once, so this device's copy holds a settled thread of each to draw with no hub.
    await go(a);
    await at(a);
    await app.until(`!!${HEAD}`, 15_000);
    await app.run(`${HEAD}.click()`);
    await app.until(IN_FOLD(`Done in ${a}`), 15_000);
    await go(b);
    await at(b);
    await app.until(IN_FOLD(`Done in ${b}`), 15_000);
    await new Promise((r) => setTimeout(r, 1500));

    // The page loaded again while the hub is away: drawn from the copy, before any welcome.
    const early = async (hold_ms) => {
      const r = await fetch(`http://127.0.0.1:${app.port}/__demo/update`, { method: "POST", body: J({ hold_ms }) });
      assert.ok(r.ok, `the hub goes away: ${r.status}`);
      await app.send("Page.navigate", { url: "about:blank" });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/` });
      await app.until(`typeof __pill !== 'undefined' && (() => { try { return !!__pill.the(); } catch { return false; } })() && !!document.querySelector('.col')`, 15_000);
      await app.run(`(() => { const t = __pill.the(); const ask = t.threadsPage.bind(t); window.__asked = []; t.threadsPage = (q) => { __asked.push([q.project ?? null, q.bucket ?? null].join()); return ask(q); }; return true; })()`);
      await go(a);
      await at(a);
      await app.until(`${HEAD}?.getAttribute('aria-expanded') === 'false'`, 10_000);
    };
    const welcomed = () => app.run(`__pill.the().status.workingSetActive === true`);
    const asked = (project) => app.run(`__asked.filter((k) => k === ${J(`${project},settled`)}).length`);

    await early(20_000);
    await app.run(`${HEAD}.click()`);
    await app.until(`${HEAD}?.getAttribute('aria-expanded') === 'true'`, 5_000);
    await go(b);
    await at(b);
    assert.equal(await welcomed(), false, "still before the first welcome");
    assert.deepEqual([await asked(a), await asked(b)], [0, 0], "nothing can be read yet");
    await app.until(`__pill.the().status.workingSetActive === true`, 60_000);
    await app.until(`__asked.includes(${J(`${b},settled`)})`, 10_000);
    await app.until(IN_FOLD(`Done in ${b}`), 15_000);
    // A, then B again, once welcomed: each list once a line.
    await go(a);
    await app.until(`__asked.includes(${J(`${a},settled`)}) && ${IN_FOLD(`Done in ${a}`)}`, 15_000);
    await go(b);
    await app.until(IN_FOLD(`Done in ${b}`), 15_000);
    await new Promise((r) => setTimeout(r, 400));
    assert.deepEqual([await asked(a), await asked(b)], [1, 1], "once a list a line");

    // Left closed, the welcome reads nothing of it.
    await early(12_000);
    assert.equal(await welcomed(), false, "before the first welcome again");
    await app.until(`__pill.the().status.workingSetActive === true && __pill.the().status.caughtUp`, 60_000);
    await new Promise((r) => setTimeout(r, 1000));
    assert.deepEqual([await asked(a), await asked(b)], [0, 0], "closed: read on demand");
  } finally {
    await app.close();
  }
});
