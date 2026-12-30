// The usage screen (#/usage) against a real hub with the demo's months of
// turns: in Dark and Light mode, at 1440 and 390. The headline, the ledger with an
// unpriced model, the range switch through the address, the chart as a
// table, the share card and its privacy switch, a live tick, and no mid-dot
// anywhere on it. Settings, Usage: a price of your own is asked for only
// for a used model with no price found, and nothing of prices is said once
// every used model has one.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { openApp } from "./browser.mjs";
import { load } from "./ts.mjs";

const { keptAt, unpricedOf } = await load("usage/pricing");
// Its re-pricing helpers are @pill/sync's, which nothing here calls.
const P = await load("usage/price", { "@pill/sync": "const rateFor = () => null, valueOf = () => ({});" });
const Z = await load("settings/zoneList");

test("a time zone picker shows the zone that applies: Auto-detect only once picked, else the saved zone, else the hub's", () => {
  // System: unset shows the zone in use, never Auto-detect.
  assert.equal(Z.zoneShown({ auto: null, value: "", inUse: "UTC" }), "UTC");
  assert.equal(Z.zoneShown({ auto: false, value: "", inUse: "UTC" }), "UTC");
  assert.equal(Z.zoneShown({ auto: null, value: "Europe/Paris", inUse: "UTC" }), "Europe/Paris");
  // Usage: unset is the hub's own zone, an option of its own.
  assert.equal(Z.zoneShown({ auto: null, value: "", inUse: "Asia/Dubai", hubDefault: true }), "");
  assert.equal(Z.zoneShown({ auto: null, value: "Europe/Paris", inUse: "Asia/Dubai", hubDefault: true }), "Europe/Paris");
  // Auto-detect only once picked on this device.
  assert.equal(Z.zoneShown({ auto: true, value: "", inUse: "UTC" }), Z.AUTO_ZONE);
  assert.equal(Z.zoneShown({ auto: true, value: "", inUse: "UTC", hubDefault: true }), Z.AUTO_ZONE);
  const usage = Z.zoneOptions("", "Asia/Dubai");
  assert.deepEqual(usage.slice(0, 3).map((o) => o.value), [Z.zoneGroups("")[0].options[0].value, Z.AUTO_ZONE, ""], "this device's zone, Auto-detect, the hub's own");
  assert.equal(usage[1].hint, "Follows this device");
  assert.deepEqual([usage[2].name, usage[2].hint, usage[2].end], ["This hub", "Dubai", "GMT+4"]);
  const system = Z.zoneOptions("UTC");
  assert.equal(system[1].value, Z.AUTO_ZONE);
  assert.ok(!system.some((o) => o.value === ""), "System offers no unset");
  // A zone the list lacks is kept in it, saved or in use, once; and the list is the same whatever is shown.
  assert.ok(Z.zoneOptions("Mars/Olympus").some((o) => o.value === "Mars/Olympus"));
  assert.ok(Z.zoneOptions("Europe/Paris", undefined, "UTC").some((o) => o.value === "UTC"), "the zone in use stays listed");
  assert.equal(Z.zoneOptions("UTC", undefined, "UTC").filter((o) => o.value === "UTC").length, 1);
});

test("a price is asked for only for the used models the hub found none for, each once, keyed by its name whatever the usage read does", () => {
  const read = {
    unpricedModels: ["kimi-k3"],
    modelPricing: [
      { model: 7, name: "Opus 5.5", priceDetected: true, priceSource: "bundled", estimatedAs: null },
      { model: 9, name: "kimi-k3", priceDetected: false, priceSource: null, estimatedAs: null },
    ],
  };
  assert.deepEqual(unpricedOf(read), [{ key: "kimi-k3", name: "kimi-k3" }]);
  // Every used model priced: nothing to ask, whatever the settings reply once listed.
  assert.deepEqual(unpricedOf({ unpricedModels: [], modelPricing: read.modelPricing.map((m) => ({ ...m, priceDetected: true })) }, ["kimi-k3"]), []);
  // No usage read: the settings reply's names stand in, each once.
  assert.deepEqual(unpricedOf(null, ["kimi-k3", "kimi-k3"]), [{ key: "kimi-k3", name: "kimi-k3" }]);
  // A name the pricing list lacks is still asked for, by its name.
  assert.deepEqual(unpricedOf({ unpricedModels: ["odd-1"], modelPricing: [] }), [{ key: "odd-1", name: "odd-1" }]);
  // The usage read pending, in, then failed: the same rows in the same order under the same keys, so an open editor is
  // never remade.
  const names = ["acme-mystery-1", "kimi-k3", "zeta-9"];
  const both = { unpricedModels: names, modelPricing: [...read.modelPricing, { model: 12, name: "zeta-9", priceDetected: false, priceSource: null, estimatedAs: null }] };
  const pending = unpricedOf(null, names);
  assert.deepEqual(pending.map((u) => u.key), names);
  assert.deepEqual(unpricedOf(both, names), pending, "the read landing");
  assert.deepEqual(unpricedOf(null, names), pending, "the read failing after it");
});

/**
 * What Solid's own `reconcileArrays` (the `@solidjs/web` the app is built with, read from `node_modules`: it is not
 * exported) does to a list in a browser with no `moveBefore`: the rows taken out in turning `a` into `b`. The list is a
 * stand-in parent whose moves are a removal and an insertion, as the DOM's are.
 */
const takenOut = (() => {
  const web = readFileSync(new URL("web.js", import.meta.resolve("@solidjs/web")), "utf8");
  const [source] = /^function reconcileArrays\([\s\S]*?^}/m.exec(web) ?? assert.fail("no reconcileArrays in @solidjs/web");
  const reconcile = new Function("$$SLOT", "$$INDEX", `${source}\nreturn reconcileArrays;`)(Symbol("slot"), Symbol("index"));
  return (a, b) => {
    const rows = [];
    let out = [];
    const take = (n) => {
      if (!n.parentNode) return;
      rows.splice(rows.indexOf(n), 1);
      n.parentNode = null;
      out.push(n.id);
    };
    const parent = {
      isConnected: true,
      insertBefore(n, ref) {
        const before = ref === n ? n.nextSibling : ref;
        take(n);
        rows.splice(before ? rows.indexOf(before) : rows.length, 0, n);
        n.parentNode = parent;
      },
      replaceChild(n, was) {
        take(n);
        rows[rows.indexOf(was)] = n;
        [n.parentNode, was.parentNode] = [parent, null];
        out.push(was.id);
      },
    };
    const nodes = new Map();
    const node = (id) => {
      if (!nodes.has(id)) nodes.set(id, { id, parentNode: null, get nextSibling() { return rows[rows.indexOf(this) + 1] ?? null; }, remove() { take(this); } });
      return nodes.get(id);
    };
    const was = a.map(node);
    for (const n of was) parent.insertBefore(n, null);
    out = [];
    reconcile(parent, was, b.map(node));
    assert.deepEqual(rows.map((n) => n.id), b, "the list drawn");
    return out;
  };
})();

test("the open row stays after the row it was under as others come, go and re-sort, and Solid never takes it out", () => {
  const w = (words) => words.split(" ").filter(Boolean);
  const kept = (last, list) => keptAt(w(list), "K", w(last), (x) => x);
  const cases = [
    // [what, shown before, the list now, shown now]
    ["arrivals above", "m1 m2 m3 K", "n1 m1 m2 m3", "n1 m1 m2 m3 K"],
    ["arrivals above, more than the rows there", "m1 K m2", "n1 n2 n3 m1 m2", "n1 n2 n3 m1 K m2"],
    ["arrivals between and below", "m1 m2 K m3", "m1 n1 m2 m3 n2", "m1 n1 m2 K m3 n2"],
    ["back in the list, elsewhere", "m1 K m2 m3", "m1 m2 m3 K", "m1 K m2 m3"],
    ["removals above", "m1 m2 m3 K m4", "m1 m4", "m1 K m4"],
    ["all above removed", "m1 m2 K m3", "m3", "K m3"],
    ["removals below", "m1 K m2 m3", "m1", "m1 K"],
    ["all others removed", "m1 K m2", "", "K"],
    ["sorted down, from first to ninth", "K a b c d e f g h i", "a b c d e f g h K i", "K a b c d e f g h i"],
    ["sorted down, past the rows listed", "K a b c d e f g h i j", "a b c d e f g h i j k l", "K a b c d e f g h i j k l"],
    ["sorted up, from ninth to first", "a b c d e f g h K i", "K a b c d e f g h i", "a b c d e f g h K i"],
    ["a row above sorts below", "x a b K c d", "a b c d x", "a b K c d x"],
    ["the row right above sorts first", "a b x K c d", "x a b c d", "x a b K c d"],
    ["the row right above sorts last", "a b x K c d", "a b c d x", "a b K c d x"],
    ["a row below sorts first", "a b K c x d", "x a b c d", "x a b K c d"],
    ["last of twelve, another sorts first", "a b c d e f g h i j k K", "x a b c d e f g h i j k", "x a b c d e f g h i j k K"],
    ["another sorts first, and the last goes", "a b c K d e f", "x a b c d e", "x a b c K d e"],
    ["not shown before: last", "a b", "a b c", "a b c K"],
    ["not shown before, though in the list: last, once", "a b", "a K b", "a b K"],
    // Right after the row it was under, both would be swapped out: one place on, it is not touched.
    ["arrivals above and right below", "a K b", "x y a z b", "x y a z K b"],
    // No place among them all is left alone: those above stay, less the one gone.
    ["many moved at once", "d a b K c", "b a d", "d a b K"],
  ];
  for (const [what, last, list, now] of cases) {
    assert.deepEqual(kept(last, list), w(now), what);
    if (w(last).includes("K")) assert.ok(!takenOut(w(last), w(now)).includes("K"), `${what}: taken out`);
  }
  // The stand-in list does lose a moved row: the place it had by number, the place it sorts to.
  assert.ok(takenOut(w("m1 m2 m3 K"), w("n1 m1 m2 K m3")).includes("K"));
  assert.ok(takenOut(w("K a b c"), w("a b c K")).includes("K"));
  assert.ok(takenOut(w("a K b"), w("x y a K z b")).includes("K"), "after the row it was under, and still taken out");

  // Every way four models can be listed and listed next (not there, by name, or with an own price and so first), with the
  // open row anywhere among them.
  const names = w("a b c d");
  const ways = names.reduce((all) => all.flatMap((way) => [0, 1, 2].map((n) => [...way, n])), [[]]);
  const sorted = (way) => [2, 1].flatMap((n) => names.filter((_, i) => way[i] === n));
  let others = 0;
  for (const before of ways)
    for (const after of ways) {
      const [was, list] = [sorted(before), sorted(after)];
      for (let i = 0; i <= was.length; i++) {
        const last = [...was.slice(0, i), "K", ...was.slice(i)];
        const now = keptAt(list, "K", last, (x) => x);
        const when = `${last.join(" ")} to ${now.join(" ")}`;
        assert.ok(!takenOut(last, now).includes("K"), when);
        assert.deepEqual([...now].sort(), ["K", ...list].sort(), `${when}: each row once`);
        const rest = now.filter((x) => x !== "K");
        if (rest.join() !== list.join()) others++;
        else assert.deepEqual(keptAt(list, "K", now, (x) => x), now, `${when}: read again, nothing moves`);
      }
    }
  assert.equal(others, 8, "of 24,057, the only ones that leave another row out of its order");
});

test("usage with no list price is drawn by its tokens and named: Pi, a custom provider's models, a view of nothing but those", () => {
  assert.equal(P.harnessName("pi"), "Pi");
  for (const n of ["claude-code", "claude", "Claude Code"]) assert.equal(P.harnessName(n), "Claude", n);
  for (const n of ["codex", "Codex", "ChatGPT"]) assert.equal(P.harnessName(n), "ChatGPT", n);
  for (const n of ["muse", "Muse Code"]) assert.equal(P.harnessName(n), "Muse", n);
  assert.equal(P.harnessName("codex-security"), "Codex Security");
  assert.equal(P.harnessName("my-own-harness"), "my-own-harness");
  // [id, events, in, out, read, write, usd, unpricedTokens]
  const priced = [7, 1, 10, 10, 0, 0, 4, 0];
  const custom = [9, 1, 900, 100, 0, 0, 0, 1000];
  // Something priced: bars by value; the unpriced row is at the floor, not hidden.
  assert.deepEqual(P.barShares([priced, custom]), [1, 0]);
  // Nothing priced: bars by tokens.
  assert.deepEqual(P.barShares([custom, [8, 1, 400, 100, 0, 0, 0, 500]]), [1, 0.5]);
  assert.deepEqual(P.barShares([]), []);
  assert.equal(P.rowTokens(custom), 1000);
  // The chart opens on tokens when nothing used has a price.
  const view = (usd, unpricedTokens) => ({ totals: { usd, unpricedTokens } });
  assert.equal(P.openingMetric(view(0, 1000)), "tokens");
  assert.equal(P.openingMetric(view(3.2, 1000)), "usd");
  assert.equal(P.openingMetric(view(0, 0)), "usd");
  assert.equal(P.openingMetric(undefined), "usd");
});

// Settings is a place (UNIFIED_SPEC 7.12): the Usage tab's two settings moved to their areas. The prices are Models'
// page "Model prices" (`#/settings/models/prices`), "Days begin in" is a row of General (`#/settings/general`).
const PRICES = "#/settings/models/prices";
const GENERAL = "#/settings/general";
const page = `document.querySelector('.us-page')`;
const goTo = (app, hash) => app.run(`(location.hash = ${JSON.stringify(hash)}, true)`);

test("Settings, Model prices: a used model with no price is asked for first, priced in the editor, then listed with the rest", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    await goTo(app, PRICES);
    const part = `document.querySelector('.us-page .uzp')`;
    await app.until(`[...(${part}?.querySelectorAll('li .u-row-n') ?? [])].some((b) => b.textContent === 'kimi-k3')`, 20_000);
    assert.equal(await app.run(`document.querySelector('.us-page #us-t')?.textContent.trim()`), "Model prices");
    const heads = await app.run(`[...${page}.querySelectorAll('h2')].map((h) => h.textContent.trim())`);
    assert.ok(heads.includes("Unpriced models") && heads.includes("Model prices"), JSON.stringify(heads));
    assert.ok(!heads.includes("Plans"), `plans in Settings, Model prices: ${JSON.stringify(heads)}`);
    // Only the models with no price, each once.
    const listed = await app.run(`[...${part}.querySelectorAll('li .u-row-n')].map((b) => b.textContent)`);
    assert.deepEqual(listed, [...new Set(listed)]);
    assert.ok(!listed.some((n) => /^(Opus|Sonnet|Haiku|GPT)/.test(n)), `a priced model asked for a price: ${JSON.stringify(listed)}`);

    // A price for it: cents allowed, then it leaves the unpriced list.
    await app.run(`[...${part}.querySelectorAll('button')].find((b) => b.getAttribute('aria-label') === 'Set a price for kimi-k3').click()`);
    await app.until(`!!${part}.querySelector('form.r5p-ed')`);
    for (const [label, v] of [["Input", "0.6"], ["Output", "2.5"]])
      await app.run(`(() => { const i = [...${part}.querySelectorAll('form.r5p-ed .r5p-grid .r5p-f')].find((r) => r.querySelector('.kl')?.textContent.trim() === ${JSON.stringify(label)}).querySelector('input'); i.value = ${JSON.stringify(v)}; i.dispatchEvent(new InputEvent('input', { bubbles: true })); })()`);
    await app.run(`[...${part}.querySelectorAll('form.r5p-ed button')].find((b) => b.textContent.trim() === 'Save').click()`);
    await app.until(`!${part} || ![...${part}.querySelectorAll('li .u-row-n')].some((b) => b.textContent === 'kimi-k3')`, 20_000);
    assert.ok(!(await app.run(`${page}.textContent`)).includes("·"), "a mid-dot in Settings, Model prices");

    // Days begin in (last: a zone change reads the usage again), now General's: unset shows the hub's own zone, not
    // Auto-detect, and a picked zone can go back to it.
    await goTo(app, GENERAL);
    const row = `[...document.querySelectorAll('.us-page button.us-row')].find((b) => b.querySelector('.us-row-n')?.textContent.trim() === 'Days begin in')`;
    const shown = `${row}?.querySelector('.us-row-v')?.textContent`;
    await app.until(`!!${row} && !${row}.disabled && (${shown} ?? '').startsWith("This hub")`, 20_000);
    const sheet = `document.querySelector('[role=dialog] [role=radiogroup][aria-label="Days begin in"]')`;
    const pickZone = async (name) => {
      await app.run(`${row}.click()`);
      await app.until(`!!${sheet}`);
      // The one the sheet opens on is the hub's own while none is saved.
      await app.run(`[...${sheet}.querySelectorAll('[role=radio]')].find((r) => r.querySelector('.us-row-n')?.textContent.trim().startsWith(${JSON.stringify(name)})).click()`);
      await app.until(`!${sheet}`);
    };
    assert.equal(await app.run(`(${row}.click(), true)`), true);
    await app.until(`!!${sheet}`);
    assert.match(await app.run(`[...${sheet}.querySelectorAll('[role=radio]')].find((r) => r.getAttribute('aria-checked') === 'true')?.textContent ?? ''`), /^This hub/);
    await app.run(`document.querySelector('[role=dialog] button[aria-label=Close]').click()`);
    await app.until(`!${sheet}`);
    await pickZone("Paris");
    await app.until(`/^Paris GMT\\+[12]$/.test(${shown} ?? '')`, 15_000);
    await pickZone("This hub");
    await app.until(`(${shown} ?? '').startsWith("This hub")`, 15_000);
  } finally {
    await app.close();
  }
});

/** The five stats under the figure (the desktop's `dl`, the phone's "Totals" rows): name, value and second line. */
const stats = `(() => {
  const dl = [...document.querySelectorAll('.uu dl.uu-stats:not(.uu-rh-facts) > div')];
  if (dl.length) return dl.map((d) => ({ name: d.querySelector('dt').textContent.trim(), value: d.querySelector('dd.uu-v').textContent.trim(), second: d.querySelector('dd.uu-s').textContent.trim() }));
  return [...document.querySelectorAll('.uu section[aria-labelledby=uu-tot] .u-row')].map((r) => ({ name: r.querySelector('.u-row-n').textContent.trim(), value: r.querySelector('.u-row-e')?.textContent.trim() ?? '', second: r.querySelector('.u-row-s')?.textContent.trim() ?? '' }));
})()`;

test("Usage: API cost and total usage only, never a plan's value or cost", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/usage` });
    await app.until(`document.querySelectorAll('.uu dl.uu-stats:not(.uu-rh-facts) > div').length === 5`, 30_000);
    // UNIFIED_SPEC 7.13, "The five stats": Change first, then the four the app kept.
    const s = await app.run(stats);
    assert.deepEqual(s.map((x) => x.name), ["Change", "Per day", "Tokens", "Cache saved", "Turns"]);
    assert.ok(!/plan/i.test(await app.run(`document.querySelector('.uu').textContent`)), "a plan on Usage");
    const perDay = s.find((x) => x.name === "Per day");
    assert.match(perDay.value, /^\$[\d,]+\.\d\d$/);
    assert.equal(perDay.second, "on average");
    await app.run(`(location.hash = ${JSON.stringify(PRICES)}, true)`);
    await app.until(`!!document.querySelector('.us-page .r5p')`, 20_000);
    assert.ok(!/plan/i.test(await app.run(`${page}.textContent`)), "a plan in Settings, Model prices");
  } finally {
    await app.close();
  }
});

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const uz = `document.querySelector('.uu')`;
const item = (label) => `[...document.querySelectorAll('.uu .uu-range [data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === ${JSON.stringify(label)})`;
const turns = `Number((${stats}).find((x) => x.name === 'Turns')?.value.replace(/,/g, ''))`;

for (const mode of ["ink", "paper"]) {
  for (const [width, height] of [[1440, 900], [390, 844]]) {
    test(`usage in ${mode} at ${width}px: figure, ledger, range, table, share and a live tick`, async (t) => {
      const app = await openApp({ width, height, signal: t.signal });
      const phone = width <= 600;
      try {
        if (phone) await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}#/usage` });
        await app.until(`/\\$[0-9,]+/.test(${uz}?.querySelector('.uu-num')?.textContent ?? '')`, 30_000);
        assert.equal(await app.run(`document.querySelector('.scr').dataset.mode`), mode);

        // The headline: the value with its cents apart and what it is. Its change is the stat "Change" now, where the
        // app said what carried it under the figure (UNIFIED_SPEC 7.13, "Changed", four: no sentence under the figure).
        assert.match(await app.run(`${uz}.querySelector('.uu-num .uu-cents').textContent`), /^\.\d\d$/);
        assert.equal(await app.run(`${uz}.querySelector('.uu-what').textContent.trim()`), "API list value, last 30 days");
        const change = (await app.run(stats)).find((x) => x.name === "Change");
        assert.ok(change, "the stat Change");
        assert.match(change.second, /^(on|nothing in) the 30 days before$/);
        assert.deepEqual(await app.run(`[...document.querySelectorAll('.uu .uu-range [data-slot=segmented-control-item]')].map((b) => b.textContent.trim())`), ["24h", "7d", "30d", "90d", "All"]);
        assert.equal(await app.run(`${item("30d")}.getAttribute('aria-checked')`), "true");

        // The breakdown: every model, one with no price saying so, and one way to price it, under the figure.
        if (phone) assert.ok((await app.run(`${uz}.querySelectorAll('.uu-parts li').length`)) >= 5, "the breakdown's models");
        else {
          assert.ok((await app.run(`${uz}.querySelectorAll('.uu-parts table.uu-bd tbody tr').length`)) >= 5, "the ledger's models");
          assert.equal(await app.run(`[...${uz}.querySelectorAll('.uu-parts table.uu-bd tbody tr')].some((r) => r.textContent.includes('No price yet') && r.textContent.includes('Left out'))`), true, "an unpriced model");
        }
        assert.equal(await app.run(`${uz}.querySelector('.uu-parts').textContent.includes('No price yet')`), true, "an unpriced model");
        const note = `${uz}.querySelector('.uu-notes')`;
        const said = await app.run(`${note}.textContent`);
        assert.match(said, /\bha(s|ve) no price yet, so \S+ tokens are left out of the total\./);
        assert.ok(await app.run(`[...${note}.querySelectorAll('.uu-nb')].some((n) => n.textContent === 'kimi-k3')`), said);
        const mend = await app.run(`[...${note}.querySelectorAll('a')].filter((a) => a.textContent.trim() === 'Set prices in Settings').map((a) => a.getAttribute('href'))`);
        assert.equal(mend.length, 1, "one way to Settings");
        assert.match(mend[0], /^#\/settings\/models\/prices(\/kimi-k3)?$/);
        // The prices' date is the section "Settings" now (7.13, "Changed", seven).
        assert.match(await app.run(`${uz}.textContent`), /List prices as of \d+ \w+ 2026/);
        // Thirteen weeks of days, today among them (none drawn past it).
        const days = await app.run(`${uz}.querySelectorAll('.uu-rh .uu-day').length`);
        assert.ok(days >= 85 && days <= 91, `thirteen weeks of days: ${days}`);
        assert.equal(await app.run(`${uz}.querySelectorAll('.uu-rh .uu-day[data-today]').length`), 1, "today on the map");

        // Nothing wider than the screen, and no mid-dot anywhere.
        assert.ok(await app.run(`document.scrollingElement.scrollWidth <= document.scrollingElement.clientWidth + 1`), "the page scrolls sideways");
        assert.ok(!(await app.run(`${uz}.textContent`)).includes("·"), "a mid-dot on the usage screen");

        // The range is the address: 7d.
        const before = await app.run(`${uz}.querySelector('.uu-num').textContent`);
        await app.run(`${item("7d")}.click()`);
        await app.until(`location.hash === '#/usage/7d'`);
        await app.until(`${uz}.querySelector('.uu-what').textContent.trim() === 'API list value, last 7 days'`, 15_000);
        await app.until(`${uz}.querySelector('.uu-num').textContent !== ${JSON.stringify(before)}`, 15_000);
        assert.equal(await app.run(`${item("7d")}.getAttribute('aria-checked')`), "true");
        // The chart is drawn again for the range a moment after its figure: waited for, not read at once.
        await app.until(`${uz}.querySelectorAll('.uu-over svg path.uu-bar').length > 0`, 10_000).catch(() => assert.fail("a bar per bucket"));

        // As a table: the chart's numbers, a row a day ("View as table" on the desktop, "Show as a table" on the phone).
        if (phone) {
          await app.run(`[...${uz}.querySelectorAll('.uu-view .u-toggle')].find((t) => t.textContent.includes('Show as a table')).querySelector('[role=switch]').click()`);
          await app.until(`${uz}.querySelector('.uu-over')?.hasAttribute('data-table') && ${uz}.querySelectorAll('.uu-over .uu-twin li').length === 7`);
          await app.run(`[...${uz}.querySelectorAll('.uu-view .u-toggle')].find((t) => t.textContent.includes('Show as a table')).querySelector('[role=switch]').click()`);
        } else {
          await app.run(`[...${uz}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'View as table').click()`);
          await app.until(`!!${uz}.querySelector('.uu-over[data-table] .uu-twin:not(.u-sr) table')`);
          assert.equal(await app.run(`${uz}.querySelectorAll('.uu-over .uu-twin:not(.u-sr) table tbody tr').length`), 7);
          await app.run(`[...${uz}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'View as chart').click()`);
        }
        await app.until(`!${uz}.querySelector('.uu-over[data-table]') && !!${uz}.querySelector('.uu-over .uu-chart svg')`);

        // The share card: the handle and the range, then hidden.
        if (phone) await app.run(`${uz}.querySelector('.u-bar button[aria-label="Share card"]').click()`);
        else await app.run(`[...${uz}.querySelectorAll('.u-bar button')].find((b) => b.textContent.trim() === 'Share').click()`);
        const card = `document.querySelector('.uu-sheet[role=dialog]')`;
        await app.until(`!!${card}?.querySelector('.uu-card svg')`);
        const shown = await app.run(`${card}.querySelector('.uu-card svg').textContent`);
        assert.match(shown, /Sam, last 7 days/);
        // The card says the money, never which projects it was spent across.
        assert.ok(!/Across|Hub|plan value/i.test(shown), shown);
        assert.ok(!shown.includes("·") && !(await app.run(`${card}.textContent`)).includes("·"), "a mid-dot on the card");
        await app.run(`${card}.querySelector('[role=switch]').click()`);
        await app.until(`!/Sam/.test(${card}.querySelector('.uu-card svg').textContent)`);
        const hidden = await app.run(`${card}.querySelector('.uu-card svg').textContent`);
        assert.ok(!hidden.includes("Sam"), "the handle on a hidden card");
        assert.ok(!hidden.includes("Hub"), "a project's name on a hidden card");
        assert.match(hidden, /Last 7 days/);
        // Its sizes are "Wide" and "Square" now, in words (7.13, "Changed", ten).
        await app.run(`[...${card}.querySelectorAll('[aria-label=Size] [data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === 'Square').click()`);
        await app.until(`${card}.querySelector('.uu-card svg').getAttribute('viewBox') === '0 0 1080 1080'`);
        // Its look is named as the modes are: Dark and Light, and either draws.
        const looks = `[...${card}.querySelectorAll('[aria-label=Look] [data-slot=segmented-control-item]')]`;
        assert.deepEqual(await app.run(`${looks}.map((b) => b.textContent.trim())`), ["Dark", "Light"]);
        await app.run(`${looks}.find((b) => b.textContent.trim() === ${JSON.stringify(mode === "ink" ? "Light" : "Dark")}).click()`);
        await app.until(`!!${card}.querySelector('.uu-card svg')`);
        if (!phone) {
          // The card is well-formed SVG and draws to a PNG, with the handle shown and hidden.
          const data = { usd: 1234.56, range: "Last 7 days", handle: "Sam & <co>", top: [{ name: "Opus 5.5", share: 0.6, tone: 0 }], series: [{ tone: 0, values: [1, 2, 0, 3] }], first: "1 Nov", last: "7 Nov", tokens: 12345678, cacheShare: 0.4, perDay: 176.37, streak: 3 };
          const drawn = await app.run(`(async () => {
            const s = window.__pillShare;
            const d = ${JSON.stringify(data)};
            const font = await s.fontUrl();
            const out = [];
            for (const hide of [false, true]) {
              for (const format of ["wide", "square"]) {
                const svg = s.shareSvg(d, format, ${JSON.stringify(mode)}, hide, font);
                const doc = new DOMParser().parseFromString(svg, "image/svg+xml");
                const png = await s.sharePng(svg, format);
                const head = [...new Uint8Array(await png.slice(0, 8).arrayBuffer())];
                out.push({ hide, format, errors: doc.getElementsByTagName("parsererror").length, text: doc.documentElement.textContent, type: png.type, size: png.size, head });
              }
            }
            return out;
          })()`);
          assert.equal(drawn.length, 4);
          for (const c of drawn) {
            assert.equal(c.errors, 0, `the ${c.format} card (hide ${c.hide}) is not well-formed SVG`);
            assert.equal(c.type, "image/png");
            assert.ok(c.size > 1000, `an empty PNG: ${c.size} bytes`);
            assert.deepEqual(c.head, [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a], "the PNG signature");
            assert.ok(!/Across|plan value/.test(c.text), "projects or a plan on the card");
            // The value a day keeps its cents on the rebuilt card (`money`).
            assert.match(c.text, /\$176\.37a day/);
            if (c.hide) assert.ok(!c.text.includes("Sam"), "the handle on a hidden card");
            else assert.match(c.text, /Sam & <co>, last 7 days/);
          }
          // Saving from the sheet finishes without an error, and hands over one PNG of the size chosen. A headless
          // browser has no share sheet and no downloads folder to watch, so the hand-off itself is caught: the file given
          // to the system's share, or the link that downloads it.
          await app.run(`(() => {
            window.__handed = [];
            if (navigator.canShare) Object.defineProperty(navigator, 'share', { configurable: true, value: (d) => { const f = d?.files?.[0]; window.__handed.push({ via: 'share', name: f?.name, type: f?.type, size: f?.size }); return Promise.resolve(); } });
            const click = (window.__aClick = HTMLAnchorElement.prototype.click);
            HTMLAnchorElement.prototype.click = function () {
              if (!this.download) return click.call(this);
              window.__handed.push({ via: 'download', name: this.download, blob: this.href.startsWith('blob:') });
            };
            return true;
          })()`);
          const save = `[...${card}.querySelectorAll('.u-sheet-f button')].find((b) => /image$/.test(b.textContent.trim()))`;
          const word = await app.run(`${save}.textContent.trim()`);
          await app.run(`${save}.click()`);
          await app.until(`!${save}.hasAttribute('aria-busy')`, 15_000);
          await sleep(200);
          const handed = await app.run(`(HTMLAnchorElement.prototype.click = window.__aClick, window.__handed)`);
          assert.equal(await app.run(`!!${card}.querySelector('[role=alert]')`), false, `the image was not saved (${word}): ${JSON.stringify(handed)}`);
          assert.equal(handed.length, 1, JSON.stringify(handed));
          assert.match(handed[0].name, /-square\.png$/);
          if (handed[0].via === "share") assert.ok(handed[0].type === "image/png" && handed[0].size > 1000, JSON.stringify(handed));
          else assert.equal(handed[0].blob, true, JSON.stringify(handed));
        }
        await app.run(`${card}.querySelector('button[aria-label=Close]').click()`);
        await app.until(`!document.querySelector('.uu-sheet[role=dialog]')`);

        // A live tick: two turns land, and the screen counts them without asking again.
        const was = await app.run(turns);
        assert.ok(was > 0, "turns before the tick");
        const r = await fetch(`http://127.0.0.1:${app.port}/__demo/usage-tick`, { method: "POST" });
        assert.equal(r.status, 200);
        await app.until(`${turns} === ${was + 2}`, 15_000);
        assert.equal(await app.run(`${uz}.querySelector('.uu-state')?.textContent`), "Live");
        if (phone) await sleep(100);
      } finally {
        await app.close();
      }
    });
  }
}
