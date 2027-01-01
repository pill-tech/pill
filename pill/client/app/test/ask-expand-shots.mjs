#!/usr/bin/env node
// One ask expanded (waves/active #75715) for the Step 3 visual audit and the owner's sign-off, on the running app:
// Desktop 1440x900 (a mouse), an iPad on its side 1366x1024 and upright 834x1194, Phone 390x844 (a finger), each in Ink
// (dark) and Paper (light). Beside the Inbox with Expand, expanded, back again (where there is room for both), and from a
// thread's card, with Snooze open from the title's row; with the sidebar folded (Back the one way out), a long title on the
// phone, and the sync's words beside the desktop's keys; on the desktop, right to left too. Each shot is checked as it is
// taken: nothing on the console, nothing wider than the window, no mid-dot, every control of it 8px clear of the edges and,
// on a finger, 44px or more; the ways out as expected and one title height beside the list and expanded; the keys on the
// desktop alone, none cut. Exits 1 on any failed check.
//
//   node test/ask-expand-shots.mjs [--out /tmp/ask-expand-shots]
//
// Writes NNN-<surface>-<frame>-<theme>.png and manifest.json into --out.

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { openAppWithRoom as openApp, saidSince } from "./browser.mjs";
import { HUB, cmd, rows } from "./deliverables-seed.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";
import { upFrom } from "./crumbs-up.mjs";

const argv = process.argv.slice(2);
const OUT = argv.includes("--out") ? argv[argv.indexOf("--out") + 1] : "/tmp/ask-expand-shots";
mkdirSync(OUT, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;
const made = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;

const FRAMES = [
  { name: "desktop", width: 1440, height: 900, finger: false, split: true },
  { name: "ipad-landscape", width: 1366, height: 1024, finger: true, split: true },
  { name: "ipad-portrait", width: 834, height: 1194, finger: true, split: false },
  { name: "phone", width: 390, height: 844, finger: true, split: false },
];
const MODES = [
  ["ink", "dark"],
  ["paper", "light"],
];

const app = await openApp({ width: 1440, height: 900, hover: true });
await app.listen();
const manifest = { shots: [], failures: [] };
let touched = false;
let since = () => app.said;
let n = 0;

const view = (id) => `document.querySelector(${J(`.main.akv[data-ask="${id}"]`)})`;
const press = async (key, code, vk, text) => {
  await app.send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", key, code, windowsVirtualKeyCode: vk, ...(text ? { text } : {}) });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key, code, windowsVirtualKeyCode: vk });
};

function raise(thread, title, question, context, options, recommended) {
  cmd(app.hub, "ask.raise", { title, context, parts: [{ id: "q", kind: "choice", question, options, recommended }] }, thread);
  return rows(app.hub, "ask").find((a) => a.title === title && a.state === "open" && a.thread === thread)?.id;
}
/** One more in the thread, its title too long for a phone's bar: raised only once the card's own shots are taken. */
const raiseLong = (thread) =>
  raise(
    thread,
    "Pick the release day for the desktop app, the phone app and the web client together",
    "Which day do all three ship?",
    "They go out together, or the notes have to be split.",
    [{ id: "thu", label: "Thursday", consequence: "All three are built by then." }, { id: "wed", label: "Next Wednesday", consequence: "Time for one more round on the phone." }],
    "thu",
  );
/** A project of its own for each frame and theme. */
function world(tag) {
  const project = made(cmd(app.hub, "project.create", { name: `Launch ${tag}` }));
  const thread = made(cmd(app.hub, "thread.create", { project, title: "Launch prep", harness: "claude-code" }));
  const other = made(cmd(app.hub, "thread.create", { project, title: "Venue booking", harness: "claude-code" }));
  for (const [t, q] of [["Pick the caterer", "Who feeds the launch?"], ["Pick the venue", "Which venue do we book?"], ["Pick the demo day", "Which day is the demo?"]])
    raise(other, t, q, "The booking has to be in by Thursday.", [{ id: "a", label: "The first", consequence: "Free on the day, close to the office." }, { id: "b", label: "The second", consequence: "Larger, and an hour further out." }], "a");
  cmd(app.hub, "notice.post", { project, thread: other, text: "The venue shortlist is ready", key: `ax-${tag}` }, other);
  const ask = raise(
    thread,
    "Pick the release day",
    "Which day do we ship?",
    "The build is ready and the notes are written. What is left is the day: the press embargo lifts at 9:00 on Friday, and the partner demo runs on Monday afternoon.",
    [{ id: "fri", label: "Friday", consequence: "Before the weekend, with the press embargo lifting at 9:00." }, { id: "mon", label: "Monday", consequence: "A quieter start, one more review pass." }, { id: "tue", label: "Tuesday", consequence: "After the partner demo." }],
    "fri",
  );
  return { project, thread, ask };
}

const connected = (() => {
  const studio = rows(app.hub, "node").find((x) => /studio/i.test(String(x.name))) ?? rows(app.hub, "node")[0];
  cmd(app.hub, "integration.connect", { integration_id: "github", default_node: studio?.id });
  cmd(app.hub, "integration.profile_add", { integration_id: "github", name: "Work", account_label: "octo-work", capability_tier: "standard", git: { forge: "github", clone_mode: "ssh", prs_enabled: true } });
  signInSeeded(HUB, app.hub);
  return rows(app.hub, "integration_profile").find((p) => p.integration_id === "github" && p.name === "Work")?.id;
})();
/** An access request of `project`'s own, asked for by a thread in it. */
async function request(project) {
  cmd(app.hub, "integration.set_access", { place: { kind: "project", project }, integration_id: "github", all_profiles: false, max_capability_tier: "standard", profiles: [{ profile: connected, max_capability_tier: "read_only" }] });
  const thread = made(cmd(app.hub, "thread.create", { project, title: "Checkout errors", harness: "claude-code" }));
  cmd(app.hub, "thread.send", { thread, text: "show me integrations" });
  const mine = () => rows(app.hub, "integration_access_request").find((r) => r.thread === thread)?.id;
  for (let i = 0; i < 60 && !mine(); i++) await sleep(500);
  return mine();
}

async function frame(f, mode) {
  if (touched && !f.finger) {
    await app.renew();
    touched = false;
  }
  await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: f.finger });
  if (f.finger && !touched) {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    touched = true;
  }
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);
  await sleep(600);
}

const FACTS = `(() => {
  const vis = (e) => !!e && getComputedStyle(e).display !== 'none' && e.getClientRects().length > 0;
  const mine = [...document.querySelectorAll('.akv-nav .akv-x, .akv-nav .u-cr-a, .pgh .u-cr-a, .akv-exp, .akv-col, .ask-exp, .rq-bar button, .akv-acts :is(a, button)')].filter(vis);
  const v = [...document.querySelectorAll('.main.akv[data-ask]')].find(vis);
  const kh = v?.querySelector('.akv-nav > .akv-end > .rq-kh');
  const line = vis(kh) ? kh.getBoundingClientRect() : null;
  const hints = line ? [...kh.children].map((s) => ({ t: s.textContent.replace(/\\s+/g, ' ').trim(), r: s.getBoundingClientRect() })).filter((h) => h.r.top < line.bottom - 0.5) : [];
  const cap = v?.querySelector('.akq[data-rq-opt-target] label.aop-o');
  return {
    pointer: matchMedia('(pointer: coarse)').matches ? 'coarse' : 'fine',
    overflow: document.documentElement.scrollWidth > innerWidth + 1,
    middot: [...document.querySelectorAll('.rq-bar, .rq-kh')].filter(vis).some((e) => e.textContent.includes('\\u00b7')),
    controls: mine.map((b) => { const r = b.getBoundingClientRect(); return { is: b.getAttribute('aria-label') ?? b.textContent.trim(), w: Math.round(r.width), h: Math.round(r.height), l: Math.round(r.left), r: Math.round(r.right), bar: !!b.closest('.pgh') }; }),
    outs: v ? [...v.querySelectorAll('nav.u-cr, .akv-x, .akv-col, .rq-exit')].filter(vis).map((b) => b.matches('nav') ? 'Trail' : b.getAttribute('aria-label') ?? b.textContent.trim()) : [],
    acts: v ? [...v.querySelectorAll('.akv-acts :is(a, button)')].filter(vis).map((b) => ['ask-src', 'akv-sz', 'cpi', 'akd-more'].find((c) => b.classList.contains(c)) ?? b.className) : [],
    lines: v ? [...v.querySelectorAll('.akv-m > .akv-acts, .akv-m > .akv-sp')].filter(vis).length : 0,
    title: v ? (([t]) => t ? { y: Math.round(t.getBoundingClientRect().top * 10) / 10, w: Math.round(t.getBoundingClientRect().width), cut: t.scrollWidth > t.clientWidth } : null)([...v.querySelectorAll('.akv-t')].filter(vis)) : null,
    words: v ? ([...v.querySelectorAll('.akv-nav > .sy-st')].find(vis)?.textContent.trim() ?? null) : null,
    row: v ? [...v.querySelectorAll('.akv-nav > .sy-st')].filter(vis).map((w) => { const b = v.querySelector('.akv-nav > .akv-col, .akv-nav > .rq-bar button, .akv-nav > nav.u-cr')?.getBoundingClientRect(), r = w.getBoundingClientRect(); return { cut: w.scrollWidth > w.clientWidth, gap: b ? Math.round(Math.max(r.left - b.right, b.left - r.right) * 10) / 10 : null }; })[0] ?? null : null,
    cut: hints.filter((h) => h.r.left < line.left - 0.5 || h.r.right > line.right + 0.5 || h.r.bottom > line.bottom + 0.5).map((h) => h.t),
    expanded: !!v?.hasAttribute('data-single-expand'), beside: !!document.querySelector('.app.ib-on'),
    column: v ? Math.round(v.querySelector('.akv-h').getBoundingClientRect().width) : null,
    keys: line ? hints.map((h) => h.t).join(' ') : null,
    cap: cap ? getComputedStyle(cap, '::after').content : null,
  };
})()`;

async function shot(surface, f, theme, expect) {
  await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
  await sleep(500);
  const file = `${String(++n).padStart(3, "0")}-${surface}-${f.name}-${theme}.png`;
  await app.shot(join(OUT, file));
  const facts = await app.run(FACTS);
  const errors = since().filter((s) => s.level === "error" && !s.text.startsWith("[network]")).map((s) => s.text.slice(0, 300));
  since = saidSince(app.said);
  const fails = [];
  if (errors.length) fails.push(`console: ${J(errors)}`);
  if (facts.overflow) fails.push("wider than the window");
  if (facts.middot) fails.push("a mid-dot");
  if (facts.pointer !== (f.finger ? "coarse" : "fine")) fails.push(`a ${facts.pointer} pointer`);
  for (const c of facts.controls) {
    // The phone's own bar runs edge to edge, its controls' boxes past their marks: whole on screen.
    if (c.bar ? c.l < 0 || c.r > f.width : c.l < 8 || c.r > f.width - 8) fails.push(`${c.is} under 8px from the edge (${c.l}..${c.r})`);
    if (f.finger && (c.w < 44 || c.h < 44)) fails.push(`${c.is} ${c.w}x${c.h} on a finger`);
  }
  if (facts.row?.cut || (facts.row && facts.row.gap !== null && facts.row.gap < 7.5)) fails.push(`the sync's words cut or against the button: ${J(facts.row)}`);
  if (facts.cut.length) fails.push(`hints cut: ${J(facts.cut)}`);
  if (expect.outs && J(facts.outs) !== J(expect.outs)) fails.push(`ways out: ${J(facts.outs)}, not ${J(expect.outs)}`);
  if (expect.expanded && facts.lines) fails.push("a second line of actions");
  if (expect.acts && J(facts.acts) !== J(expect.acts)) fails.push(`in the title's row: ${J(facts.acts)}, not ${J(expect.acts)}`);
  for (const w of expect.controls ?? []) if (!facts.controls.some((c) => c.is === w)) fails.push(`no ${w}`);
  if (facts.expanded !== !!expect.expanded) fails.push(expect.expanded ? "not expanded" : "expanded");
  if (facts.beside !== !!expect.beside) fails.push(expect.beside ? "no list beside it" : "a list beside it");
  if (expect.keys !== undefined) {
    const keys = expect.keys && !f.finger;
    if (!!facts.keys !== keys) fails.push(keys ? "no keys" : `keys: ${facts.keys}`);
    if ((!!facts.cap && facts.cap !== "none") !== keys) fails.push(keys ? "no keycaps" : `keycaps: ${facts.cap}`);
    if (facts.keys?.includes("Move")) fails.push("says Move");
  }
  manifest.shots.push({ file, surface, frame: f.name, viewport: `${f.width}x${f.height}`, theme, ...facts, fails });
  for (const x of fails) manifest.failures.push(`${file}: ${x}`);
  console.log(`shot: ${file}${fails.length ? `  FAIL ${fails.join("; ")}` : ""}`);
  return facts;
}
/** What is done with the ask, in its title's row: Copy ID is in More on the phone's bar. */
const ACTS = (f) => (f.name === "phone" ? ["ask-src", "akv-sz", "akd-more"] : ["ask-src", "akv-sz", "cpi", "akd-more"]);
/** The sidebar folded away, or put back, by its own shortcut. */
async function fold(off) {
  const is = `document.querySelector('.scr.app').classList.contains('sb-off')`;
  for (const mod of [{ metaKey: true }, { ctrlKey: true }]) {
    if ((await app.run(is)) === off) return;
    await app.run(`(window.dispatchEvent(new KeyboardEvent('keydown', { key: '\\\\', code: 'Backslash', bubbles: true, ...${J(mod)} })), true)`);
    await sleep(500);
  }
  if ((await app.run(is)) !== off) throw new Error("the sidebar did not fold");
}
const sync = (p) => app.run(`__pill.showSync(${J(p)}).then(() => true)`);

for (const f of FRAMES) {
  for (const [mode, theme] of MODES) {
    const tag = `${f.name} ${theme}`;
    try {
      await frame(f, mode);
      const w = world(tag);
      const req = f.split ? await request(w.project) : null;
      if (f.split) {
        const open = async (row, id) => {
          await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "needs" } })`);
          await app.until(`!!document.querySelector(${J(`${row} > .ar`)})`, 20_000);
          await app.run(`document.querySelector(${J(`${row} > .ar`)}).click()`);
          await app.until(`!!${view(id)}?.querySelector('.akv-exp')`, 20_000);
        };
        const expand = async (id) => {
          await app.run(`${view(id)}.querySelector('.akv-exp').click()`);
          await app.until(`!!${view(id)}?.hasAttribute('data-single-expand')`, 10_000);
        };
        await open(`.main.akn li[data-ask-id="${w.ask}"]`, w.ask);
        await app.until(`!!${view(w.ask)}?.querySelector('.akb')`, 20_000);
        await app.run(`(${view(w.ask)}.querySelectorAll('label.aop-o > input')[1].click(), true)`);
        const at = await shot("beside", f, theme, { controls: ["Expand"], outs: ["Close"], acts: ACTS(f), beside: true, keys: false });
        await expand(w.ask);
        const on = await shot("expanded", f, theme, { outs: ["Trail", "Show beside Inbox"], acts: ACTS(f), expanded: true, keys: true });
        if (at.title?.y !== on.title?.y) manifest.failures.push(`${tag}: the title moves on Expand, ${at.title?.y} to ${on.title?.y}`);
        if (!f.finger) {
          await app.run(`(document.documentElement.dir = 'rtl', true)`);
          await shot("expanded-rtl", f, theme, { outs: ["Trail", "Show beside Inbox"], acts: ACTS(f), expanded: true, keys: true });
          const turned = await app.run(`getComputedStyle(${view(w.ask)}.querySelector('.akv-col svg')).scale + ' ' + getComputedStyle(${view(w.ask)}.querySelector('.akv-col svg')).transform`);
          if (turned !== "-1 1 none") manifest.failures.push(`${tag}: right to left, Show beside Inbox's mark is turned ${turned}`);
          await app.run(`(document.documentElement.removeAttribute('dir'), true)`);
          await fold(true);
          await sync({ phase: "history", initial: false, rows: 3460, totalRows: 10175 });
          const said = await shot("expanded-sync", f, theme, { outs: ["Trail", "Show beside Inbox"], acts: ACTS(f), expanded: true, keys: true });
          if (!/Syncing/.test(said.words ?? "")) manifest.failures.push(`${tag}: no sync words beside the keys`);
          if (said.title?.y !== at.title?.y) manifest.failures.push(`${tag}: the title moves beside the sync's words, ${at.title?.y} to ${said.title?.y}`);
          await sync(null);
          await fold(false);
        }
        await app.run(`${view(w.ask)}.querySelector('.akv-col').click()`);
        await app.until(`!!${view(w.ask)}?.querySelector('.akv-exp')`, 10_000);
        await shot("beside-again", f, theme, { controls: ["Close", "Expand"], beside: true, keys: false });
        if (!req) throw new Error("no access request came");
        await open(`.main.akn li[data-request-id="${req}"]`, req);
        await shot("access-beside", f, theme, { controls: ["Close", "Expand"], beside: true });
        await expand(req);
        await shot("access-expanded", f, theme, { outs: ["Trail", "Show beside Inbox"], expanded: true });
      }
      await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "thread", id: ${J(w.thread)} } })`);
      const CARD = `[...document.querySelectorAll('.th article.ask')].find((c) => c.getAttribute('aria-label') === 'Pick the release day')`;
      await app.until(`!!${CARD}?.querySelector('.ask-exp')`, 30_000);
      await app.run(`(${CARD}.scrollIntoView({ block: 'center' }), true)`);
      await shot("card", f, theme, { controls: ["Expand"] });
      // Its head whole: its name and Expand are what stands where they are drawn, under no bar.
      const head = await app.run(`(() => { const c = ${CARD}, on = (el) => { const r = el.getBoundingClientRect(); return [r.top + 2, r.bottom - 2].every((y) => { const at = document.elementFromPoint(r.left + r.width / 2, y); return !!at && (el.contains(at) || at.contains(el)) && c.contains(at); }); }; const r = c.getBoundingClientRect(); return { expand: on(c.querySelector('.ask-exp')), top: r.top >= 0 && c.contains(document.elementFromPoint(r.left + r.width / 2, r.top + 4)) }; })()`);
      if (!head.expand || !head.top) manifest.failures.push(`${tag}: the card's head is cut: ${J(head)}`);
      const fromCard = async () => {
        await app.run(`${CARD}.querySelector('.ask-exp').click()`);
        await app.until(`!!${view(w.ask)}?.hasAttribute('data-single-expand') && !!${view(w.ask)}.querySelector('.akb')`, 20_000);
        await sleep(400);
      };
      const out = ["Trail"];
      await fromCard();
      await shot("from-card", f, theme, { outs: out, acts: ACTS(f), expanded: true, keys: true });
      const MENU = `[...document.querySelectorAll('[role="menu"]')].some((m) => m.getClientRects().length)`;
      if (!f.finger) {
        await app.run(`(document.activeElement?.blur?.(), true)`);
        await press("s", "KeyS", 83, "s");
      } else await app.run(`(${view(w.ask)}.querySelector('.akv-acts > .akv-sz').focus(), true)`).then(() => press("Enter", "Enter", 13, "\r"));
      await app.until(MENU, 5_000);
      await shot("snooze", f, theme, { expanded: true });
      await press("Escape", "Escape", 27);
      await app.until(`!${MENU}`, 5_000);
      await upFrom(app, `.main.akv[data-ask="${w.ask}"]`);
      await app.until(`!document.querySelector('.main.akv') && !!${CARD}?.querySelector('.ask-exp')`, 20_000);
      if (f.name === "phone") {
        const id = raiseLong(w.thread);
        const LONG = `[...document.querySelectorAll('.th article.ask')].find((c) => /^Pick the release day for/.test(c.getAttribute('aria-label')))`;
        await app.until(`!!${LONG}?.querySelector('.ask-exp')`, 20_000);
        await app.run(`${LONG}.querySelector('.ask-exp').click()`);
        await app.until(`!!${view(id)}?.hasAttribute('data-single-expand') && !!${view(id)}.querySelector('.akb')`, 20_000);
        await sleep(400);
        const long = await shot("long-title", f, theme, { outs: ["Trail"], acts: ACTS(f), expanded: true });
        if (!long.title?.cut) manifest.failures.push(`${tag}: the long title is not cut`);
      } else if (f.name !== "ipad-landscape") {
        await fold(true);
        await fromCard();
        await shot("from-card-folded", f, theme, { outs: ["Trail"], acts: ACTS(f), expanded: true, keys: true });
        await fold(false);
      }
    } catch (e) {
      manifest.failures.push(`${tag}: ${e.message.slice(0, 400)}`);
      console.log(`FAIL ${tag}: ${e.message.slice(0, 400)}`);
      await app.shot(join(OUT, `${String(++n).padStart(3, "0")}-error-${f.name}-${theme}.png`)).catch(() => null);
    }
  }
}

writeFileSync(join(OUT, "manifest.json"), J(manifest, null, 2));
await app.close();
console.log(`ASK_EXPAND_SHOTS ${manifest.shots.length} shots, ${manifest.failures.length} failures, out=${OUT}`);
for (const x of manifest.failures) console.log(`  failure: ${x}`);
process.exit(manifest.failures.length ? 1 : 0);
