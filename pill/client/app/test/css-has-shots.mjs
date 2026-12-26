// Pictures of every surface the `:has()` streaming wave touched (wiki waves/active #42014, its subpage inventory), on
// the running app: Desktop 1440x900 (a mouse), Tablet 834x1194 and Phone 390x844 (a finger), each Ink and Paper. With
// each, what the rewritten rules key on is read back from the page (the attribute set, the style it gives), into
// checks.json. Not a test: a picture that cannot be taken is said in checks.json and the rest go on.
//
// CHROME=… node test/css-has-shots.mjs <folder>

import { mkdirSync, writeFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "css-has-shots");
mkdirSync(out, { recursive: true });

const VIEWS = [
  { name: "desktop", width: 1440, height: 900, coarse: false },
  { name: "tablet", width: 834, height: 1194, coarse: true },
  { name: "phone", width: 390, height: 844, coarse: true },
];
const checks = [];
const note = (view, mode, key, ok, data) => checks.push({ view, mode, key, ok, ...(data === undefined ? {} : { data }) });

/** Each attribute the wave added beside the `:has()` it stands for: on every surface, the same elements match both. */
const EQUIV = [
  [":is(.ilb,.hlp):has(>.inf)", ":is(.ilb,.hlp)[data-has-inf]"],
  [".sh:has(>.sh-back)", ".sh[data-sh-back]"],
  [".ccbar:has(.ccrn)", ".ccbar[data-renaming]"],
  [".tkfd:has(>dd>.cr)", ".tkfd[data-has-cr]"],
  [".tkd>.ih:has(>.tf-task)", ".tkd>.ih[data-has-find]"],
  [".u-sec.tkwo:has(>.u-list)", ".u-sec.tkwo[data-has-list]"],
  [".oc-ng .al>li:has(>.ar[aria-current])", ".oc-ng .al>li[data-cur]"],
  [".akl-r:has(>dd>.akl-at)>dt", ".akl-r>dt.akl-atk"],
  [".dlv-grid:has(th.has-filter)", ".dlv-grid[data-has-filter]"],
  // An Expanded file's toggle (#42252, itm_01MAD8EK8HCVY1N1M93VPV837H): the root says it where the frame's :has() found it.
  [".app.r27:has(>.main.dlv-page .dlv-sb-toggle)", 'html[data-u-dlv-edge="toggle"] .app.r27'],
];
const EQ = `(${J(EQUIV)}).filter(([a, b]) => document.querySelectorAll(a).length !== document.querySelectorAll(b).length).map(([a, b]) => [a, document.querySelectorAll(a).length, b, document.querySelectorAll(b).length])`;

async function coarse(app) {
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await app.send("Emulation.setEmulatedMedia", {
    features: [
      { name: "hover", value: "none" },
      { name: "any-hover", value: "none" },
      { name: "pointer", value: "coarse" },
      { name: "any-pointer", value: "coarse" },
    ],
  });
}
const setMode = (app, mode) => app.run(`(() => { document.documentElement.dataset.mode = ${J(mode)}; const s = document.querySelector('.scr.app'); if (s) s.dataset.mode = ${J(mode)}; return true; })()`);
const go = (app, project, screen) => app.run(`(__pill.go({ project: ${J(project ?? null)}, screen: ${J(screen)} }), true)`);
const esc = (app) => app.run(`(document.activeElement?.blur?.(), document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })), true)`);

for (const v of VIEWS) {
  const app = await openApp({ width: v.width, height: v.height, quiet: true, hover: !v.coarse });
  try {
    if (v.coarse) await coarse(app);
    const hub = app.hub;
    const project = app.world.projects[0];
    const asks = rows(hub, "ask");
    const attached = asks.find((a) => /runner budget/.test(String(a.title)))?.id;
    const choice = asks.find((a) => /old duration field/.test(String(a.title)))?.id;
    const thread = rows(hub, "thread").find((t) => t.project === project)?.id;
    cmd(hub, "ask.raise", { thread, title: "Add the statements token", context: "The statement import needs it.", parts: [{ id: "s", kind: "secret", name: `css-has-${v.name}`, what: "A token to read the statements with", service: "The bank" }] });
    await sleep(500);
    const secret = rows(hub, "ask").find((a) => a.title === "Add the statements token")?.id;
    const notice = rows(hub, "notice")[0]?.id;
    const noor = rows(hub, "contact").find((c) => c.name === "Noor")?.id;
    const items = rows(hub, "item");
    const task = items.find((i) => i.outcome && (i.claim?.thread || i.claimed_by)) ?? items.find((i) => i.outcome);

    const surfaces = [
      { key: "thread-sidebar", screen: { kind: "thread", id: thread }, project, ready: `!!document.querySelector('.th .msgs')`,
        check: `(() => { const h = document.querySelector('.sh'); return { sh: !!h, back: h?.hasAttribute('data-sh-back') ?? null, svg: h ? getComputedStyle(h.querySelector('.wmk > svg') ?? h).display : null }; })()` },
      { key: "ask-attached", screen: { kind: "needs", ask: attached }, project, ready: `!!document.querySelector('.main.akv .akv-a')`,
        check: `(() => { const m = document.querySelector('.main.akv'), a = m?.querySelector(':scope > .akv-a'), dt = document.querySelector('.akl-r > dt.akl-atk'), docked = !!a?.querySelector(':scope > :is(.akb,.akn-foot)'); return { docked, main: m && getComputedStyle(m).display, kids: a ? [...a.children].map((k) => getComputedStyle(k).flex) : [], tabMb: m && getComputedStyle(m).getPropertyValue('--akv-tab-mb'), dtPad: dt && getComputedStyle(dt).paddingTop }; })()` },
      { key: "ask-options", screen: { kind: "needs", ask: choice }, project, ready: `!!document.querySelector('.main.akv .aop')`,
        act: `(() => { const i = document.querySelector('.aop .aop-o > input:not(:checked)'); i?.click(); return !!i; })()`,
        check: `(() => { const b = document.querySelector('.aop .aop-o > input:checked ~ .aop-t .aop-l > b'), c = document.querySelector('.aop .aop-o > input:checked ~ .aop-m'); return { checked: !!b, font: b && getComputedStyle(b).font, fill: c && getComputedStyle(c, "::before").backgroundColor }; })()` },
      { key: "ask-secret", screen: { kind: "needs", ask: secret }, project, ready: `!!document.querySelector('.main.akv .um-secret-stick, .main.akv .um-secret-bar')`,
        check: `(() => { const m = document.querySelector('.main.akv'), s = m?.querySelector('.um-secret-stick:last-child'); return { main: m && getComputedStyle(m).display, stick: s && getComputedStyle(s).display, kids: s ? [...s.children].map((k) => getComputedStyle(k).flex) : [], tabMb: m && getComputedStyle(m).getPropertyValue('--akv-tab-mb') }; })()` },
      { key: "notice", screen: { kind: "needs", notice }, project, ready: `!!document.querySelector('.main.akv.akn-focus')`,
        check: `(() => { const m = document.querySelector('.main.akv.akn-focus'), a = m?.querySelector(':scope > .akv-a'); return { main: m && getComputedStyle(m).display, kids: a ? [...a.children].map((k) => getComputedStyle(k).flex) : [] }; })()` },
      { key: "inbox", screen: { kind: "needs" }, project, ready: `!!document.querySelector('.main .akrl, .main.mbi')`,
        check: `(() => { const b = document.querySelector('li.swr > .ra button, li.akr > .ra button'); return { ra: !!b, w: b && getComputedStyle(b).width }; })()` },
      { key: "chat", screen: { kind: "chat", channel: "iMessage", contact: noor }, project: null, ready: `!!document.querySelector('.s10k .ccbar')`,
        check: `({ renaming: document.querySelector('.s10k .ccbar')?.hasAttribute('data-renaming') ?? null })` },
      { key: "chat-rename", screen: { kind: "chat", channel: "iMessage", contact: noor }, project: null, ready: `!!document.querySelector('.s10k .ccbar')`,
        act: `(() => { const b = document.querySelector('.s10k .cctools button[aria-label="Rename"]'); b?.click(); return !!b; })()`,
        check: `(() => { const h = document.querySelector('.s10k .ccbar'); return { renaming: h?.hasAttribute('data-renaming') ?? null, tools: h ? [...h.querySelectorAll('.cctools > *')].map((t) => [t.getAttribute('aria-label') ?? t.className, getComputedStyle(t).display]) : [] }; })()` },
      ...(task ? [{ key: "task", screen: { kind: "outcome", id: task.outcome, item: task.id }, project: task.project, ready: `!!document.querySelector('.main.s10e .tkd, .main.s10e .itm')`,
        check: `(() => { const f = document.querySelector('.tkfd[data-has-cr]'), ih = document.querySelector('.tkd > .ih'), wo = document.querySelector('.tkwo[data-has-list] > h3'), cur = document.querySelector('.oc-ng .al > li[data-cur]'); return { cr: !!f, crAlign: f && getComputedStyle(f).alignItems, dtPad: f && getComputedStyle(f.querySelector(':scope > dt')).paddingTop, find: ih?.hasAttribute('data-has-find') ?? null, woH3: wo && getComputedStyle(wo).paddingBottom, cur: !!cur }; })()` }] : []),
      { key: "settings-general", screen: { kind: "settings-page", area: "general" }, project: null, ready: `!!document.querySelector('.us-page, .db, .psb')`,
        check: `(() => { const l = document.querySelector('[data-has-inf]'); return { inf: !!l, first: l && getComputedStyle(l.firstElementChild).whiteSpace, fld: [...document.querySelectorAll('.fld > input')].slice(0, 2).map((i) => getComputedStyle(i).height) }; })()` },
      { key: "settings-places", screen: { kind: "settings-page", area: "places" }, project: null, ready: `!!document.querySelector('.plc, .plc2')` },
    ];

    for (const mode of ["ink", "paper"]) {
      await setMode(app, mode);
      for (const s of surfaces) {
        const file = `${s.key}-${v.name}-${mode}.png`;
        try {
          if (s.screen.ask === undefined && s.screen.kind === "needs" && "ask" in s.screen) throw new Error("no such ask");
          await go(app, s.project, s.screen);
          await app.until(s.ready, 20_000);
          await sleep(500);
          if (s.act) {
            const did = await app.run(s.act);
            if (!did) note(v.name, mode, `${s.key}:act`, false);
            await sleep(500);
          }
          await setMode(app, mode);
          await app.shot(join(out, file));
          const data = s.check ? await app.run(s.check) : undefined;
          const differ = await app.run(EQ);
          note(v.name, mode, s.key, true, { file, ...(data ? { dom: data } : {}) });
          note(v.name, mode, `${s.key}:equiv`, differ.length === 0, differ.length ? { differ } : undefined);
        } catch (e) {
          note(v.name, mode, s.key, false, { error: String(e?.message ?? e).slice(0, 300) });
        } finally {
          await esc(app).catch(() => {});
          await go(app, null, { kind: "none" }).catch(() => {});
          await sleep(200);
        }
      }
    }
    console.log(`shots: ${v.name} done`);
  } finally {
    await app.close();
  }
}
writeFileSync(join(out, "checks.json"), J(checks, null, 1));
const bad = checks.filter((c) => !c.ok);
console.log(`shots: ${checks.length - bad.length}/${checks.length} taken${bad.length ? `; not: ${J(bad.map((b) => `${b.view}/${b.mode}/${b.key}: ${b.error ?? "act"}`))}` : ""}`);
