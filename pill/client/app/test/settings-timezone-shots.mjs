// Pictures of every place a time zone is named or picked: at a computer's 1440x900 with a mouse, an iPad's 834x1194 and
// a phone's 390x844 with a finger, in Ink (dark) and Paper (light). This device is in New York; the hub's machine is on
// UTC, the demo's own.
//
//   general             Settings, General: Time zone (London) and Days begin in, closed.
//   general-auto        The same with the workspace on Auto-detect: the hub's zone under the name.
//   sheet               Time zone's sheet as it opens: this device's zone, Auto-detect, the saved one, then the rest by city.
//   sheet-scrolled      The same further down: the search field stays at its top.
//   sheet-uae           Searched by a country's short name; sheet-offset, by an offset.
//   days-sheet          Days begin in's sheet as it opens.
//   routine             A new routine at set times: the workspace's zone by Times' label.
//   routine-auto        The same on Auto-detect.
//   price-window        Settings, Model prices: a peak window's zone.
//
// Each picture's page is read for what it must show; anything amiss is noted in notes.json and the script exits 1.
// SHOTS_DEVICES=desktop,phone and SHOTS_MODES=ink take only those.
// CHROME=… node test/settings-timezone-shots.mjs <folder>

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";

// A hub that offers Routines' new parts, so the form's next runs are in the pictures, unless it is told something else.
process.env.PILL_DEMO_HUB_ENV ??= JSON.stringify({ PILL_HUB_FEATURES: "routines_ux_v2" });
const out = resolve(process.argv[2] ?? "timezone-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const notes = [];
const screens = [];

const ONLY = (process.env.SHOTS_DEVICES ?? "").split(",").filter(Boolean);
const MODES = (process.env.SHOTS_MODES ?? "ink,paper").split(",").filter(Boolean);
const DEVICES = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
].filter((d) => !ONLY.length || ONLY.includes(d.name));

/** A zone's offset today, as the app says it: the clocks of New York and London move, and the pictures are taken all year. */
const gmt = (timeZone) => {
  const said = new Intl.DateTimeFormat("en-US", { timeZone, timeZoneName: "shortOffset" }).formatToParts(Date.now()).find((p) => p.type === "timeZoneName").value;
  return said === "GMT" ? "GMT+0" : said;
};
const NEW_YORK = gmt("America/New_York");
const LONDON = gmt("Europe/London");

const ROW = (name) => `[...document.querySelectorAll('.us-page .us-row')].find((r) => r.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
const SAYS = (name) => `(() => { const r = ${ROW(name)}; return r ? { value: r.querySelector('.us-row-v')?.textContent.trim() ?? null, line: r.querySelector('.us-row-s')?.textContent.trim() ?? null } : null; })()`;
const LIST = (name) => `document.querySelector('[role=dialog] [role=radiogroup][aria-label=${J(name)}]')`;
const OPTIONS = (name) => `[...(${LIST(name)}?.querySelectorAll('[role=radio]') ?? [])].map((r) => ({ name: r.querySelector('.us-row-n').textContent.trim(), tag: r.querySelector('.us-row-tag')?.textContent.trim() ?? null, line: r.querySelector('.us-row-s')?.textContent.trim() ?? null, end: r.querySelector('.us-row-o')?.textContent.trim() ?? null, top: Math.round(r.getBoundingClientRect().top) }))`;
const PARTS = (o) => [o.name, o.tag, o.line, o.end];
/** A picker's list drawn as one: its offsets end on one edge, its check on the search field's, each row right under the one before; and no mid-dot. */
const LISTED = (name) => `(() => {
  const l = ${LIST(name)}, out = [], r = (e) => e.getBoundingClientRect(), near = (a, b) => Math.abs(a - b) <= 0.6;
  const rows = [...l.children], ends = rows.map((e) => e.querySelector('.us-row-o')).filter(Boolean).map((e) => r(e).right);
  if (ends.some((x) => !near(x, ends[0]))) out.push('offsets end on more than one edge');
  const check = l.querySelector('[aria-checked=true] .ic use');
  if (check && Math.abs(r(check).right - r(l.closest('.u-sheet-b').querySelector('.u-search')).right) > 1) out.push('the check is off the field\\'s edge: ' + (r(check).right - r(l.closest('.u-sheet-b').querySelector('.u-search')).right));
  rows.forEach((e, i) => i && !near(r(e).top, r(rows[i - 1]).bottom) && out.push('a gap over ' + e.querySelector('.us-row-n').textContent));
  return out;
})()`;
/** Words cut short on screen, and a page wider than its window. */
const CUT = `[...document.querySelectorAll('.us-row-n, .us-row-v, .us-row-s, .rt-pick-a')].filter((el) => el.getClientRects().length && getComputedStyle(el).overflow !== 'visible' && el.scrollWidth > el.clientWidth + 1).map((el) => 'cut: ' + el.textContent.trim()).concat(document.documentElement.scrollWidth > innerWidth + 1 ? ['sideways'] : [], /·/.test((document.querySelector('.us-page, .rt-formpg') ?? document.body).textContent + (document.querySelector('[role=dialog]')?.textContent ?? '')) ? ['a mid-dot'] : [])`;

async function load(app, d, mode, hash) {
  await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: d.width <= 600 });
  await app.send("Emulation.setTimezoneOverride", { timezoneId: "America/New_York" });
  if (d.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  const f = d.finger ? ["none", "coarse"] : ["hover", "fine"];
  await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: f[0] }, { name: "pointer", value: f[1] }, { name: "any-hover", value: f[0] }, { name: "any-pointer", value: f[1] }] });
  await app.send("Page.navigate", { url: "about:blank" });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}${hash}` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
}
const send = (app, name, args) => app.run(`__pill.the().send(${J(name)}, ${J(args)}).answer.then((a) => a.ok)`);
const type = (app, text) => app.run(`(() => { const i = document.querySelector('[role=dialog] .u-search input'); i.value = ${J(text)}; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);

async function shot(app, d, mode, scene, check) {
  await wait(700);
  const file = `${d.name}-${mode === "ink" ? "dark" : "light"}-${scene}.png`;
  await app.shot(join(out, file));
  const found = await app.run(CUT);
  const seen = await check(found);
  screens.push({ file, seen, found });
  if (found.length) notes.push(`${file}: ${found.join("; ")}`);
}
const want = (found, what, got, wanted) => void (J(got) === J(wanted) || found.push(`${what}: ${J(got)}, not ${J(wanted)}`));

for (const d of DEVICES) {
  const app = await openApp({ width: d.width, height: d.height, hover: !d.finger });
  /** One picture's steps; one that fails is noted with the page as it stood, and the rest go on. */
  const scene = async (mode, name, steps) => {
    try {
      await steps();
    } catch (e) {
      notes.push(`${d.name} ${mode} ${name}: ${String(e?.message ?? e).slice(0, 300)}`);
      await app.shot(join(out, `${d.name}-${mode}-${name}-error.png`)).catch(() => {});
    }
  };
  try {
    for (const mode of MODES) {
      const general = async () => {
        await load(app, d, mode, "#/settings/general");
        await app.until(`!!${ROW("Time zone")} && !${ROW("Time zone")}.disabled && !!${ROW("Days begin in")} && !${ROW("Days begin in")}.disabled`, 30_000);
        await app.run(`(${ROW("Time zone")}).scrollIntoView({ block: 'center' })`);
      };
      const routine = async () => {
        await load(app, d, mode, "#/runs");
        const add = `[...document.querySelectorAll('.rt-host button')].find((b) => (b.getAttribute('aria-label') ?? b.textContent).trim() === 'New routine')`;
        await app.until(`!!${add}`, 20_000);
        await app.run(`(${add}.click(), true)`);
        await app.until(`!!document.querySelector('.rt-formpg [data-field="times"] input')`, 10_000);
        await app.run(`document.querySelector('.rt-formpg [data-field="times"]').scrollIntoView({ block: 'center' })`);
      };
      const aside = `document.querySelector('.rt-formpg .rt-pick-a')?.textContent.trim() ?? null`;
      /** The next runs under a time an hour gone by on the zone's clock (or, just past midnight there, one to come tonight): the first is said on that clock, and the zone not again. */
      const nextIn = async (found, timeZone) => {
        const [h, m] = new Intl.DateTimeFormat("en-GB", { timeZone, hour: "2-digit", minute: "2-digit" }).format(Date.now()).split(":").map(Number);
        const at = `${String((h + 23) % 24).padStart(2, "0")}:${String(m).padStart(2, "0")}`;
        await app.run(`(() => { const i = document.querySelector('.rt-formpg [data-field="times"] input'); i.value = ${J(at)}; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
        const said = `[...document.querySelectorAll('.rt-prev-n > span')].map((s) => s.textContent)`;
        await app.until(`(${said}[0] ?? '').endsWith(${J(at)})`, 5_000);
        want(found, "the first of the next runs", (await app.run(said))[0], h === 0 ? at : `Tomorrow ${at}`);
        want(found, "what comes of it", await app.run(`[...document.querySelectorAll('.rt-prev dt')].map((t) => t.textContent)`), ["Next runs", "Runs a day"]);
      };

      await load(app, d, mode, "#/");
      await app.until(`__pill.the() && true`, 30_000).catch(() => {});
      await wait(1_000);
      if (!(await send(app, "workspace.set_timezone", { timezone: "Europe/London" })) && mode === MODES[0]) notes.push(`${d.name}: the zone was refused`);

      await scene(mode, "general", async () => {
        await general();
        await shot(app, d, mode, "general", async (found) => {
          const s = { zone: await app.run(SAYS("Time zone")), days: await app.run(SAYS("Days begin in")) };
          want(found, "Time zone", s.zone, { value: `London ${LONDON}`, line: null });
          if (s.days?.value !== "This hub UTC") found.push(`Days begin in: ${J(s.days)}`);
          return s;
        });
      });
      await scene(mode, "sheet", async () => {
        await app.run(`(${ROW("Time zone")}.click(), true)`);
        await app.until(`${OPTIONS("Time zone")}.length > 300`, 10_000);
        await shot(app, d, mode, "sheet", async (found) => {
          const [first, second, third] = await app.run(OPTIONS("Time zone"));
          want(found, "first", PARTS(first), ["New York", "This device", "United States", NEW_YORK]);
          want(found, "second", PARTS(second), ["Auto-detect (System)", null, "Follows this hub", "UTC"]);
          if (first.top < 0 || first.top > d.height / 2) found.push(`this device's zone is not in sight: ${first.top}`);
          want(found, "the saved one, third", PARTS(third), ["London", null, "United Kingdom", LONDON]);
          found.push(...(await app.run(LISTED("Time zone"))));
          return { first, second, third };
        });
        await app.run(`(document.querySelector('[role=dialog] .u-sheet-b').scrollTop = 2400, true)`);
        await shot(app, d, mode, "sheet-scrolled", async () => app.run(`Math.round(document.querySelector('[role=dialog] .u-search').getBoundingClientRect().top)`));
        await app.run(`(document.querySelector('[role=dialog] .u-sheet-b').scrollTop = 0, true)`);
        for (const [typed, name, top] of [["UAE", "sheet-uae", "Dubai"], ["GMT+4", "sheet-offset", "Astrakhan"]]) {
          await type(app, typed);
          await app.until(`${OPTIONS("Time zone")}.length < 60`, 10_000);
          await shot(app, d, mode, name, async (found) => {
            const got = await app.run(OPTIONS("Time zone"));
            want(found, typed, [got[0]?.name, got[0]?.end], [top, "GMT+4"]);
            found.push(...(await app.run(LISTED("Time zone"))));
            return got.map((o) => o.name);
          });
        }
      });
      await scene(mode, "days-sheet", async () => {
        await general();
        await app.run(`(${ROW("Days begin in")}.click(), true)`);
        await app.until(`${OPTIONS("Days begin in")}.length > 300`, 10_000);
        await shot(app, d, mode, "days-sheet", async (found) => {
          const got = (await app.run(OPTIONS("Days begin in"))).slice(0, 4);
          want(found, "head", got.slice(0, 3).map(PARTS), [["New York", "This device", "United States", NEW_YORK], ["Auto-detect (System)", null, "Follows this device", NEW_YORK], ["This hub", null, null, "UTC"]]);
          found.push(...(await app.run(LISTED("Days begin in"))));
          return got;
        });
      });
      await scene(mode, "routine", async () => {
        await routine();
        await shot(app, d, mode, "routine", async (found) => {
          const said = await app.run(aside);
          want(found, "beside Times", said, `Time zone London (${LONDON})`);
          const by = await app.run(`(document.querySelector('.rt-formpg [data-field="times"] input').getAttribute('aria-describedby') ?? '').split(' ').map((id) => document.getElementById(id)?.textContent.trim())`);
          want(found, "described by", by, [`Time zone London (${LONDON})`]);
          await nextIn(found, "Europe/London");
          return said;
        });
      });
      await scene(mode, "auto", async () => {
        await send(app, "workspace.set_timezone", { timezone: "auto" });
        await general();
        await shot(app, d, mode, "general-auto", async (found) => {
          const s = await app.run(SAYS("Time zone"));
          if (s?.value !== "Auto-detect (System)" || s.line !== "This hub (UTC)") found.push(`on auto: ${J(s)}`);
          return s;
        });
        await routine();
        await app.until(`${aside} === 'Time zone UTC'`, 10_000);
        await shot(app, d, mode, "routine-auto", async (found) => (await nextIn(found, "UTC"), app.run(aside)));
      });
      await scene(mode, "price-window", async () => {
        await load(app, d, mode, "#/settings/models/prices");
        const set = `[...document.querySelectorAll('.us-page button')].find((b) => /^Set a price for /.test(b.getAttribute('aria-label') ?? ''))`;
        await app.until(`!!${set}`, 20_000);
        // Usage's own answer draws the list again under other keys, and an editor opened before it starts over: at rest first.
        await wait(2_000);
        await app.until(`!!${set}`, 20_000);
        await app.run(`(${set}.click(), true)`);
        await app.until(`!!document.querySelector('form.r5p-ed')`, 10_000);
        const more = `[...document.querySelectorAll('form.r5p-ed details')].find((x) => /Peak and off-peak/.test(x.textContent))`;
        await app.run(`(${more}.open = true)`);
        await app.run(`(${more}.querySelector('button.r5p-add').click(), true)`);
        const sel = `document.querySelector('.r5p-tz select')`;
        await app.until(`!!${sel}`, 10_000);
        await app.run(`${sel}.scrollIntoView({ block: 'center' })`);
        await shot(app, d, mode, "price-window", async (found) => {
          const s = await app.run(`({ said: ${sel}.selectedOptions[0]?.textContent, groups: [...${sel}.querySelectorAll('optgroup')].map((g) => [g.label, g.children[0].textContent, g.children.length]) })`);
          want(found, "the window's zone", s.said, "UTC");
          const [zone, from] = await app.run(`[${sel}, document.querySelector('.r5p-when input[type=time]').closest('.fld')].map((el) => getComputedStyle(el).backgroundColor)`);
          want(found, "the zone's tone, beside From's", zone, from);
          want(found, "this device's group", s.groups[0], ["This device", `New York (${NEW_YORK})`, 1]);
          return s;
        });
      });
    }
  } finally {
    await app.close();
  }
}

writeFileSync(join(out, "notes.json"), JSON.stringify({ screens, notes }, null, 2));
console.log(JSON.stringify({ screens: screens.length, notes }, null, 2));
process.exit(notes.length ? 1 : 0);
