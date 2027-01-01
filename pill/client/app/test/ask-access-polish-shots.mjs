#!/usr/bin/env node
// The Ask and access request polish (waves/active #80748) for the visual audit and the owner's sign-off, on the running
// app: Desktop 1440x900 (a mouse), an iPad on its side 1366x1024 and upright 834x1194, Phone 390x844 (a finger), each in
// Ink (dark) and Paper (light).
//
//   access-*      an access request: its question on an ask's card, its answers an ask's options, its bar docked on the foot
//   ask-beside    an open ask beside the Inbox: J, K and A in the row's end for a mouse, never for a finger
//   picked-*      the Recommended option picked, its keycap and chip one tone, expanded and in a Quick review
//   rtl-*         right to left: an option's full stop at the end of its own sentence, English or Arabic
//   *-remote      a request from another machine: Other machines and Remote cap among the facts, and the switch
//   *-cannot      the same where that machine cannot hold a call from elsewhere: why, in the switch's place
//   *-refused     an answer the hub refused (Allow once, its thread archived meanwhile): why, in the bar
//   *-answered    the answer the last of the facts, Answered in the head, a link to Settings, no bar
//   access-long-account, thread-card-remote   the facts on a phone: a long account, and the same facts in the thread
//
// Each shot is checked as it is taken: nothing on the console, nothing wider than the window, 44px on a finger, the bar on
// the pane's foot, the option words' contrast at AA, an option's full stop on its own sentence's side, the facts' values on
// one edge and no quieter than their names, the project's letter in the middle of its tile, and what its surface is for. Exits 1 on any failed check.
//
//   node test/ask-access-polish-shots.mjs [--out /tmp/ask-access-polish-shots]
//
// Writes NNN-<surface>-<frame>-<theme>.png and manifest.json into --out.

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { openAppWithRoom as openApp, saidSince } from "./browser.mjs";
import { HUB, cmd, rows } from "./deliverables-seed.mjs";
import { holdsCalls } from "./integrations-machines.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";

const argv = process.argv.slice(2);
const OUT = argv.includes("--out") ? argv[argv.indexOf("--out") + 1] : "/tmp/ask-access-polish-shots";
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

// A second machine that stays connected (the demo's Home server is away), to keep GitLab on.
const BOX = "Build box";
const app = await openApp({ width: 1440, height: 900, hover: true, alsoNode: `${BOX}|Ubuntu 24.04` });
await app.listen();
const manifest = { shots: [], failures: [] };
let touched = false;
let gated = false;
let since = () => app.said;
let n = 0;

const view = (id) => `document.querySelector(${J(`.main.akv[data-ask="${id}"]`)})`;
const press = async (key, code, vk, text) => {
  await app.send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", key, code, windowsVirtualKeyCode: vk, ...(text ? { text } : {}) });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key, code, windowsVirtualKeyCode: vk });
};
const newThread = (project, title) => made(cmd(app.hub, "thread.create", { project, title, harness: "claude-code" }));
function raise(thread, title, question, context, options, recommended) {
  cmd(app.hub, "ask.raise", { title, context, parts: [{ id: "q", kind: "choice", question, options, recommended }] }, thread);
  return rows(app.hub, "ask").find((a) => a.title === title && a.state === "open" && a.thread === thread)?.id;
}

const LONG_ACCOUNT = "alexandra.konstantinidou@northfield-wholesale.example";
const connected = (() => {
  const studio = rows(app.hub, "node").find((x) => /studio/i.test(String(x.name))) ?? rows(app.hub, "node")[0];
  cmd(app.hub, "integration.connect", { integration_id: "github", default_node: studio?.id });
  cmd(app.hub, "integration.profile_add", { integration_id: "github", name: "Work", account_label: "octo-work", capability_tier: "standard", git: { forge: "github", clone_mode: "ssh", prs_enabled: true } });
  cmd(app.hub, "integration.profile_add", { integration_id: "github", name: "Personal", account_label: LONG_ACCOUNT, capability_tier: "standard" });
  // GitLab is kept on another machine of the member's than the Studio, where the asking threads run.
  // No turn goes there: nobody tells one.
  const away = rows(app.hub, "node").find((x) => x.name === BOX);
  for (const p of rows(app.hub, "place").filter((x) => x.name === BOX && x.state !== "off")) cmd(app.hub, "place.update", { place: p.id, state: "off" });
  cmd(app.hub, "integration.connect", { integration_id: "gitlab", default_node: away?.id });
  cmd(app.hub, "integration.profile_add", { integration_id: "gitlab", name: "Work", account_label: "octo-work", capability_tier: "standard" });
  signInSeeded(HUB, app.hub);
  const profile = (name) => rows(app.hub, "integration_profile").find((p) => p.integration_id === "github" && p.name === name)?.id;
  return { work: profile("Work"), gitlab: rows(app.hub, "integration_connection").find((c) => c.integration_id === "gitlab")?.id, nodes: [studio?.id, away?.id].filter(Boolean) };
})();
/** An access request of `project`'s own, for `integration` (or its `profile` alone), asked for by a thread in it: `{ id, thread }`. */
async function requested(project, integration = "github", title = "Checkout errors", profile = "") {
  if (integration === "github") cmd(app.hub, "integration.set_access", { place: { kind: "project", project }, integration_id: "github", all_profiles: false, max_capability_tier: "standard", profiles: [{ profile: connected.work, max_capability_tier: "read_only" }] });
  const thread = newThread(project, title);
  cmd(app.hub, "thread.send", { thread, text: `show me integrations ${integration} ${profile}`.trim() });
  const mine = () => rows(app.hub, "integration_access_request").find((r) => r.thread === thread)?.id;
  for (let i = 0; i < 60 && !mine(); i++) await sleep(500);
  if (!mine()) throw new Error(`no access request for ${integration} ${profile} came`);
  return { id: mine(), thread };
}
const request = async (project) => (await requested(project)).id;
/** One from another machine: asked while its owner lets other machines use it, then turned off by them. */
async function fromElsewhere(project) {
  cmd(app.hub, "integration.update", { connection: connected.gitlab, proxy_allowed: true });
  const asked = await requested(project, "gitlab", "Release notes");
  cmd(app.hub, "integration.update", { connection: connected.gitlab, proxy_allowed: false });
  return asked;
}
/** Each machine holds a call from elsewhere, or (`sessionStorage.__gate` "cannot") it does not. */
const GATE = holdsCalls(connected.nodes);

async function frame(f, mode) {
  if (touched && !f.finger) {
    await app.renew();
    touched = gated = false;
  }
  if (!gated) await app.send("Page.addScriptToEvaluateOnNewDocument", { source: GATE });
  gated = true;
  await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: f.finger });
  if (f.finger && !touched) {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    touched = true;
  }
  await load(mode);
}
/** The app loaded afresh, its machines able to hold a call from elsewhere or not. */
async function load(mode, holds = true) {
  const at = `http://127.0.0.1:${app.port}/?mode=${mode}`;
  await app.run(`(sessionStorage.setItem('__gate', ${J(holds ? "open" : "cannot")}), true)`).catch(() => null);
  await app.send("Page.navigate", { url: "about:blank" });
  await sleep(200);
  await app.send("Page.navigate", { url: at });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);
  await sleep(600);
}

const FACTS = `(() => {
  const vis = (e) => !!e && getComputedStyle(e).display !== 'none' && e.getClientRects().length > 0;
  const v = [...document.querySelectorAll('.main.akv[data-ask]')].find(vis);
  const c = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
  const px = (...vs) => { c.clearRect(0, 0, 1, 1); for (const x of vs) { c.fillStyle = x; c.fillRect(0, 0, 1, 1); } return [...c.getImageData(0, 0, 1, 1).data].slice(0, 3); };
  const lum = (p) => p.map((x) => (x /= 255) <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4).reduce((s, x, i) => s + x * [0.2126, 0.7152, 0.0722][i], 0);
  const ratio = (a, b) => { const [x, y] = [lum(a), lum(b)].sort((m, n) => n - m); return Math.round((x + 0.05) / (y + 0.05) * 100) / 100; };
  const card = v?.querySelector('.akq-card'), ground = card && getComputedStyle(card).backgroundColor;
  const opts = [...(card?.querySelectorAll('.aop-o') ?? [])].map((o) => {
    const r = o.getBoundingClientRect(), bg = getComputedStyle(o).backgroundColor, cap = getComputedStyle(o, '::after'), rec = o.querySelector('.aop-r'), says = o.querySelector('.aop-c');
    const on = (e) => ratio(px(ground, bg, getComputedStyle(e).color), px(ground, bg));
    let stop = null;
    if (says) {
      const w = document.createTreeWalker(says, NodeFilter.SHOW_TEXT); w.nextNode();
      const t = w.currentNode, at = (a, b) => { const g = document.createRange(); g.setStart(t, a); g.setEnd(t, b); return g.getBoundingClientRect(); };
      const d = at(t.data.length - 1, t.data.length), l = at(t.data.length - 2, t.data.length - 1);
      if (t.data.endsWith('.')) stop = d.left >= l.right - 0.5 ? 'right' : 'left';
    }
    return {
      label: o.querySelector('.aop-l > b').textContent, arabic: /[\\u0600-\\u06ff]/.test(says?.textContent ?? ''), on: o.querySelector('input').checked, w: Math.round(r.width), h: Math.round(r.height), stop,
      words: Math.min(on(o.querySelector('.aop-l > b')), says ? on(says) : 21), rec: rec ? { bg: px(ground, bg, getComputedStyle(rec).backgroundColor), contrast: ratio(px(getComputedStyle(rec).color), px(ground, bg, getComputedStyle(rec).backgroundColor)) } : null,
      cap: cap.content === 'none' ? null : { bg: px(ground, bg, cap.backgroundColor), contrast: ratio(px(cap.color), px(ground, bg, cap.backgroundColor)) },
    };
  });
  // The facts of a request, on its page or in its thread's card: each name and value, where its words start, their contrast.
  const dl = [...document.querySelectorAll('.um-int-asked')].find(vis);
  const back = (e) => { const up = []; for (let x = e; x; x = x.parentElement) up.unshift(getComputedStyle(x).backgroundColor); return px(...up); };
  const wordsOf = (e) => { const g = document.createRange(); g.selectNodeContents(e); return g.getBoundingClientRect(); };
  const facts = dl ? [...dl.children].map((d) => {
    const k = d.querySelector('dt'), w = d.querySelector('dd'), kr = wordsOf(k), wr = wordsOf(w), on = (e) => ratio(px('rgb(' + back(e).join(',') + ')', getComputedStyle(e).color), back(e));
    return { name: k.textContent, says: w.textContent, at: Math.round(wr.left), clear: Math.round(wr.left - kr.right), name_on: on(k), says_on: on(w), h: Math.round(d.getBoundingClientRect().height) };
  }) : null;
  const tile = v?.querySelector('.akv-m .akp-i.ltr'), tr = tile?.getBoundingClientRect(), lr = tile && wordsOf(tile);
  const bar = v?.querySelector(':scope > .akv-a > .akb'), b = bar?.getBoundingClientRect(), m = v?.getBoundingClientRect(), kh = v?.querySelector(':is(.akv-kh, .rq-kh)'), end = v?.querySelector('.akv-nav > .akv-end');
  return {
    pointer: matchMedia('(pointer: coarse)').matches ? 'coarse' : 'fine',
    overflow: document.documentElement.scrollWidth > innerWidth + 1 || (v ? v.scrollWidth > v.clientWidth + 1 : false),
    pane: m ? Math.round(m.width) : null, beside: !!document.querySelector('.app.ib-on'), expanded: !!v?.hasAttribute('data-single-expand'), queue: !!v?.hasAttribute('data-review-queue'),
    keys: vis(kh) ? kh.textContent.replace(/\\s+/g, ' ').trim() : null, end: end ? getComputedStyle(end).display : null,
    marked: document.querySelector('.main.akn .akr-op')?.matches('[data-ask-id="' + v?.dataset.ask + '"], [data-request-id="' + v?.dataset.ask + '"]') ?? null,
    card: card ? { left: Math.round(card.getBoundingClientRect().left - v.querySelector('.akv-h').getBoundingClientRect().left), radius: getComputedStyle(card).borderRadius, fill: ground !== getComputedStyle(v).backgroundColor && ground !== 'rgba(0, 0, 0, 0)' } : null,
    opts, bar: b ? { foot: Math.round(m.bottom - b.bottom), wide: v.clientWidth - Math.round(b.width), buttons: [...bar.querySelectorAll('button')].filter(vis).map((x) => { const r = x.getBoundingClientRect(); return { says: x.textContent.trim() || x.getAttribute('aria-label'), w: Math.round(r.width), h: Math.round(r.height), cut: x.scrollWidth > x.clientWidth + 1 }; }) } : null,
    facts, letter: tile ? { off: Math.round((lr.top + lr.height / 2 - tr.top - tr.height / 2) * 10) / 10, line: getComputedStyle(tile).lineHeight, font: getComputedStyle(tile).fontSize } : null,
    chip: v?.querySelector('.akv-m > .akv-st')?.textContent.trim() ?? null, manage: [...(v?.querySelectorAll('.akq-b > .um-int-only-go') ?? [])].map((x) => x.textContent.trim()),
    toggle: vis(v?.querySelector('.um-int-only .um-int-only-on')), cannot: v?.querySelector('.um-int-cannot')?.textContent ?? null, err: bar?.querySelector('.ask-err')?.textContent.trim() ?? null,
    scrolls: v ? v.scrollHeight - v.clientHeight : null, clear: b ? Math.round(b.top - v.querySelector('.akv-b').getBoundingClientRect().bottom) : null,
    legacy: document.querySelectorAll('.um-int-pick, .um-int-picks, .um-int-rqp :is(.ue-acts, .ue-qa, .um-int-made)').length,
  };
})()`;

/** `expect`: `beside` (its row marked), `expanded`, `queue`, `keys` (the hint: drawn or not), `bar`, `tones` (keycap and chip alike), `rtl`,
 *  `flow` (a phone's page, which may be longer than its screen), `thread` (a card in its thread, no page), `answered`, `remote`, `cannot`, `refused`,
 *  `account` (the profile's own, whole among the facts). */
async function shot(surface, f, theme, expect = {}) {
  await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
  await sleep(500);
  const file = `${String(++n).padStart(3, "0")}-${surface}-${f.name}-${theme}.png`;
  await app.shot(join(OUT, file));
  const facts = await app.run(FACTS);
  const errors = since().filter((s) => s.level === "error" && !s.text.startsWith("[network]")).map((s) => s.text.slice(0, 300));
  since = saidSince(app.said);
  const fails = [];
  if (errors.length) fails.push(`console: ${J(errors)}`);
  if (facts.overflow) fails.push("wider than its pane or the window");
  if (facts.legacy) fails.push("the old answers");
  if (facts.pointer !== (f.finger ? "coarse" : "fine")) fails.push(`a ${facts.pointer} pointer`);
  for (const k of ["beside", "expanded", "queue"]) if (facts[k] !== !!expect[k]) fails.push(`${k}: ${facts[k]}`);
  if (!expect.thread && (!facts.card?.fill || facts.card.left !== 0)) fails.push(`the question's card: ${J(facts.card)}`);
  if (expect.beside && expect.bar !== false && facts.marked !== true) fails.push(`its row in the list: ${facts.marked}`);
  if (expect.keys !== undefined && !!facts.keys !== expect.keys) fails.push(`the keys: ${facts.keys}`);
  if (expect.keys === false && facts.end !== "none") fails.push(`the row's end with no keys: ${facts.end}`);
  // `flow`: a page longer than the phone's screen ends in its bar under the fold, as any ask's there, by what it scrolls.
  const foot = expect.flow ? 0 - Math.max(0, facts.scrolls) : 0;
  if (expect.bar === false ? facts.bar : !facts.bar || Math.abs(facts.bar.foot - foot) > 1 || facts.bar.wide !== 0) fails.push(`the bar: ${J(facts.bar)}`);
  for (const b of facts.bar?.buttons ?? []) if (b.cut || (f.finger && (b.w < 44 || b.h < 44))) fails.push(`${b.says}: ${J(b)}`);
  for (const o of facts.opts) {
    if (f.finger && o.h < 44) fails.push(`${o.label}: ${o.h}px on a finger`);
    if (Math.min(o.words, o.rec?.contrast ?? 21, o.cap?.contrast ?? 21) < 4.5) fails.push(`${o.label}: contrast ${J(o)}`);
    if (o.stop && o.stop !== (o.arabic ? "left" : "right")) fails.push(`${o.label}: its full stop on the ${o.stop}`);
  }
  if (expect.rtl && !facts.opts.some((o) => o.stop)) fails.push("no full stop to read");
  if (expect.tones) {
    const o = facts.opts.find((x) => x.on);
    if (!o?.rec || !o.cap || J(o.rec.bg) !== J(o.cap.bg)) fails.push(`keycap and chip: ${J(o)}`);
  }
  for (const x of facts.facts ?? []) if (x.says_on < x.name_on || x.says_on < 4.5 || x.name_on < 4.5) fails.push(`the fact ${J(x)}`);
  if (facts.facts && !expect.rtl && (new Set(facts.facts.map((x) => x.at)).size !== 1 || facts.facts.some((x) => x.clear < 8))) fails.push(`the facts' edges: ${J(facts.facts)}`);
  if (!expect.thread && (!facts.letter || Math.abs(facts.letter.off) > 1 || facts.letter.font !== "10px")) fails.push(`the project's letter: ${J(facts.letter)}`);
  if (f.name === "phone" && facts.clear !== null && facts.clear < 23) fails.push(`${facts.clear}px over the bar`);
  const said = (name) => facts.facts?.find((x) => x.name === name)?.says ?? null;
  if (expect.answered ? facts.chip !== "Answered" || said("You answered") !== expect.answered || facts.facts.at(-1).name !== "You answered" || facts.manage.length !== 1 : said("You answered") || facts.manage.length) fails.push(`the answer: ${J([facts.chip, facts.facts, facts.manage])}`);
  if ((expect.remote || expect.cannot || expect.thread) && (!said("Other machines")?.startsWith("Off,") || said("Remote cap") !== "Read-only")) fails.push(`from another machine: ${J(facts.facts)}`);
  if (!expect.thread && (facts.toggle !== !!expect.remote || (expect.cannot ? !facts.cannot?.startsWith(`${BOX} cannot hold calls`) : facts.cannot))) fails.push(`the switch: ${J([facts.toggle, facts.cannot])}`);
  if (expect.account && !facts.facts?.some((x) => x.says.includes(expect.account))) fails.push(`the account: ${J(facts.facts)}`);
  if (!!facts.err !== !!expect.refused) fails.push(`the refusal: ${facts.err}`);
  manifest.shots.push({ file, surface, frame: f.name, viewport: `${f.width}x${f.height}`, theme, ...facts, fails });
  for (const x of fails) manifest.failures.push(`${file}: ${x}`);
  console.log(`shot: ${file}${fails.length ? `  FAIL ${fails.join("; ")}` : ""}`);
}

const DAYS = [
  { id: "thu", label: "Thursday", consequence: "Ship Thursday morning after QA sign-off." },
  { id: "sun", label: "الأحد", consequence: "ننشر يوم الأحد بعد مراجعة الفريق." },
  { id: "mon", label: "Monday", consequence: "A quieter start, one more review pass." },
];

for (const f of FRAMES) {
  for (const [mode, theme] of MODES) {
    const tag = `${f.name} ${theme}`;
    try {
      await frame(f, mode);
      const project = made(cmd(app.hub, "project.create", { name: `Launch ${theme}` }));
      const launch = newThread(project, "Launch prep");
      const ask = raise(launch, "Pick the release day", "Which day do we ship?", "The build is ready and the notes are written. What is left is the day.", DAYS, "thu");
      const next = raise(newThread(project, "Venue booking"), "Pick the venue", "Which venue do we book?", "The booking has to be in by Thursday.", [{ id: "a", label: "The hall", consequence: "Close to the office." }, { id: "b", label: "The park", consequence: "Larger, and an hour further out." }], "a");
      const req = await request(project);
      const dir = (rtl) => app.run(`(${rtl ? "document.documentElement.dir = 'rtl'" : "document.documentElement.removeAttribute('dir')"}, true)`);
      const list = async () => {
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
        await app.until(`!!document.querySelector(${J(`.main.akn li[data-request-id="${req}"] > .ar`)})`, 20_000);
      };
      const open = async (row, id) => {
        await list();
        await app.run(`document.querySelector(${J(`.main.akn li[${row}="${id}"] > .ar`)}).click()`);
        await app.until(`!!${view(id)}?.querySelector('.akv-exp') && !!${view(id)}.querySelector('.akb') && !!${view(id)}.querySelector('.aop-o')`, 20_000);
      };
      const expand = async (id) => {
        await app.run(`${view(id)}.querySelector('.akv-exp').click()`);
        await app.until(`!!${view(id)}?.hasAttribute('data-single-expand')`, 10_000);
        await app.run(`(document.activeElement?.blur?.(), true)`);
      };
      if (f.split) {
        await open("data-ask-id", ask);
        await shot("ask-beside", f, theme, { beside: true, keys: !f.finger });
        await open("data-request-id", req);
        await shot("access-beside", f, theme, { beside: true });
        await expand(req);
        await shot("access-expanded", f, theme, { expanded: true });
      } else {
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(req)} } })`);
        await app.until(`!!${view(req)}?.querySelector('.akb') && !!${view(req)}.querySelector('.aop-o')`, 20_000);
        await shot("access-full", f, theme, { flow: true });
      }
      const page = async (inside, id, ready = ".akb") => {
        await app.run(`__pill.go({ project: ${J(inside)}, screen: { kind: "needs", ask: ${J(id)} } })`);
        await app.until(`!!${view(id)}?.querySelector(${J(ready)})`, 20_000);
      };
      /** Answered from its bar, then read again: the card says what was answered, and no bar is left. */
      const answer = async (id) => {
        await app.run(`${view(id)}.querySelector('.akb .btn.pri').click()`);
        for (let i = 0; i < 40 && rows(app.hub, "integration_access_request").find((r) => r.id === id)?.state !== "answered"; i++) await sleep(250);
        await app.run(`(__pillFocus.dropToast(), __pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(id)} } }), true)`);
        await app.until(`${view(id)}?.dataset.state === 'answered'`, 20_000);
        await app.until(`!document.querySelector('.u-toast-item')`, 20_000);
      };
      /** Its thread archived while it is on screen, then Allow once: the hub says no, and the bar says why. */
      const refuse = async (asked) => {
        cmd(app.hub, "thread.archive", { thread: asked.thread });
        await app.run(`(${view(asked.id)}.querySelectorAll('.aop-o input')[1].click(), true)`);
        await app.until(`${view(asked.id)}.querySelector('.akb .btn.pri').textContent.trim() === 'Allow once'`, 5_000);
        await app.run(`(${view(asked.id)}.querySelector('.akb .btn.pri').click(), true)`);
        await app.until(`!!${view(asked.id)}.querySelector('.akb .ask-err')`, 15_000);
      };
      if (f.name === "phone") {
        /** The page as it opens; longer than the screen, its foot too. */
        const whole = async (surface, id, expect = {}) => {
          await shot(surface, f, theme, { flow: true, ...expect });
          if (manifest.shots.at(-1).scrolls <= 1) return;
          await app.run(`(() => { const v = ${view(id)}; v.scrollTop = v.scrollHeight; return true; })()`);
          await shot(`${surface}-foot`, f, theme, expect);
        };
        const long = made(cmd(app.hub, "project.create", { name: `Northfield wholesale storefront and returns portal ${theme}` }));
        const id = await request(long);
        await page(long, id);
        await whole("access-long-name", id);
        const shop = made(cmd(app.hub, "project.create", { name: `Storefront ${theme}` }));
        const account = (await requested(shop, "github", "Mirror the repo", "personal")).id;
        await page(shop, account);
        await whole("access-long-account", account, { account: LONG_ACCOUNT });
        const away = await fromElsewhere(shop);
        await page(shop, away.id, ".um-int-only-on");
        await whole("access-remote", away.id, { remote: true });
        await app.run(`__pill.go({ project: ${J(shop)}, screen: { kind: "thread", id: ${J(away.thread)} } })`);
        const card = `document.querySelector(${J(`details.um-int-card[data-id="${away.id}"] .um-int-asked`)})`;
        await app.until(`!!${card}`, 20_000);
        await sleep(800);
        await app.run(`(${card}.scrollIntoView({ block: 'center' }), true)`);
        await shot("thread-card-remote", f, theme, { thread: true, bar: false });
        const no = await requested(shop, "github", "Refund webhook");
        await page(shop, no.id);
        await refuse(no);
        await app.run(`(() => { const v = ${view(no.id)}; v.scrollTop = v.scrollHeight; return true; })()`);
        await shot("access-refused", f, theme, { refused: true });
        await page(project, req);
        await answer(req);
        await shot("access-answered", f, theme, { bar: false, answered: `Grant to Launch ${theme}` });
      }
      if (f.finger) continue;

      await dir(true);
      await shot("rtl-access-expanded", f, theme, { expanded: true, rtl: true });
      await dir(false);
      await open("data-ask-id", ask);
      await expand(ask);
      await press("1", "Digit1", 49, "1");
      await app.until(`${view(ask)}.querySelector('.aop-o > input').checked`, 5_000);
      await shot("picked-expanded", f, theme, { expanded: true, tones: true });
      await dir(true);
      await shot("rtl-ask-expanded", f, theme, { expanded: true, tones: true, rtl: true });
      await dir(false);
      await app.run(`__pillReviewQueue.startReviewQueue(${J(project)}, ${J([ask, next])})`);
      await app.until(`!!${view(ask)}?.hasAttribute('data-review-queue') && !!${view(ask)}.querySelector('.akq[data-rq-opt-target] .aop-o')`, 15_000);
      await press("1", "Digit1", 49, "1");
      await shot("picked-quick-review", f, theme, { queue: true, tones: true });
      await app.run(`(__pillReviewQueue.exitReviewQueue(), true)`);

      await open("data-request-id", req);
      await answer(req);
      await shot("access-answered", f, theme, { bar: false, answered: `Grant to Launch ${theme}`, beside: await app.run(`!!document.querySelector('.app.ib-on')`) });

      // From another machine: the switch, then why there is none; and an answer the hub refused.
      const shop = made(cmd(app.hub, "project.create", { name: `Storefront ${theme}` }));
      const away = await fromElsewhere(shop);
      const no = await requested(shop, "github", "Refund webhook");
      const beside = async (id, ready) => {
        await app.run(`__pill.go({ project: ${J(shop)}, screen: { kind: "needs" } })`);
        const face = `document.querySelector(${J(`.main.akn li[data-request-id="${id}"] > .ar`)})`;
        await app.until(`!!${face}`, 20_000);
        await app.run(`(${face}.click(), true)`);
        await app.until(`!!${view(id)}?.querySelector('.akv-exp') && !!${view(id)}.querySelector(${J(ready)})`, 20_000);
      };
      await beside(away.id, ".um-int-only-on");
      await shot("access-remote", f, theme, { beside: true, remote: true });
      await beside(no.id, ".akb");
      await refuse(no);
      await shot("access-refused", f, theme, { beside: true, refused: true });
      await load(mode, false);
      await beside(away.id, ".um-int-cannot");
      await shot("access-cannot", f, theme, { beside: true, cannot: true });
      await load(mode);
    } catch (e) {
      manifest.failures.push(`${tag}: ${e.message.slice(0, 400)}`);
      console.log(`FAIL ${tag}: ${e.message.slice(0, 400)}`);
      await app.shot(join(OUT, `${String(++n).padStart(3, "0")}-error-${f.name}-${theme}.png`)).catch(() => null);
    }
  }
}

writeFileSync(join(OUT, "manifest.json"), J(manifest, null, 2));
await app.close();
console.log(`ASK_ACCESS_POLISH_SHOTS ${manifest.shots.length} shots, ${manifest.failures.length} failures, out=${OUT}`);
for (const x of manifest.failures) console.log(`  failure: ${x}`);
process.exit(manifest.failures.length ? 1 : 0);
