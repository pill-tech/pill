// A refused answer is said where it was given (waves/active #91404), on the running app, on a desktop beside the Inbox's
// list, an iPad on its side and upright, and a phone. Every ask and access request here is longer than its screen, read to
// its end, and answered there:
//
//   ask        the answer the hub refuses brings the ask back where it was read, never at its top: why, and the button to
//              press again, both on screen, said once in the bar and in no toast. The same whether another ask or the list
//              had opened meanwhile, the ask was opened by its address and never left, or it asks several questions
//   no         a refused Decline, by the mouse and by the keyboard, leaves the focus on Decline: the next key sends a no
//              again, never the yes beside it; an ordinary approval's and a script's
//   moved      scrolled while the answer is on its way, the page stays where the member put it, but for what brings why on
//              screen; and once it is refused, a wheel, a touch or a key lets go of the page
//   part       answered part by part, the question that was refused says so itself, for the others are still open
//   request    an access request, refused: the page stays where it was
//   elsewhere  gone on to another screen meanwhile, or to a page the ask brings, the member stays there and a toast says
//              why; answered elsewhere, or refused from a row's tick, a toast says so as ever
//   script     a script approval says why as an ask does: on the bar's middle on its page, and where its buttons start in
//              its thread's card
//   who        whoever asked is one name on a request's page and in what Deny does, its role gone too; a thread called what
//              its role is called is said once in the Inbox
//   phone      a project's Inbox says its project once, in the pill that changes it, which still does
//
// With SHOTS set to a folder it draws every frame in Dark and in Light and leaves a picture of each there, for the visual
// audit and the owner's sign-off: SHOTS=/tmp/shots node --test test/ask-refused-stay.test.mjs
// ONLY names the frames to run (`ONLY=phone,desktop`).

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import { openAppWithRoom as openApp } from "./browser.mjs";
import { HUB, cmd, rows } from "./deliverables-seed.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";

const J = JSON.stringify;
const skip = !(process.env.CHROME && existsSync(HUB)) && "needs CHROME and a built pill-hub";
const SHOTS = process.env.SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const ONLY = (process.env.ONLY || "").split(",").filter(Boolean);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const made = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;

// A mouse first: once the page has fingers it keeps them.
const FRAMES = [
  { name: "desktop", width: 1440, height: 900, split: true },
  { name: "ipad-landscape", width: 1366, height: 1024, finger: true, split: true },
  { name: "ipad-portrait", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true, phone: true },
  // The phone's app on the home screen: the same page with no browser round it. Read, never drawn.
  ...(SHOTS ? [] : [{ name: "pwa", width: 390, height: 844, finger: true, phone: true, standalone: true }]),
].filter((f) => !ONLY.length || ONLY.includes(f.name));
const MODES = SHOTS ? [["ink", "dark"], ["paper", "light"]] : [["ink", "dark"]];

const NOT_SENT = "Your answer was not sent. Try again.";
/** The hub's no to an approval: the page's yes went out as an "always" that this ask never offered. */
const NO_ALWAYS = "Always isn't available for this one. Approve it once instead.";
const DAYS = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"].map((label, i) => ({ id: `d${i}`, label, consequence: `The release goes out on ${label} morning, once the checks are green, and support has the rest of that day to answer what comes in about it.` }));
const CONTEXT = Array.from({ length: 7 }, (_, i) => `Point ${i + 1}. The build is ready and the notes are written, so what is left is the day it goes out. Each day leaves the team a different stretch of working hours behind it, and the shops that open late see the change last.`).join("\n\n");
// As long as a request may give (2,000 characters).
const REASON = Array.from({ length: 14 }, (_, i) => `Step ${i + 1} opens a pull request with its part of the fix and reads the checks as they finish, so a person is asked once and not each time.`).join(" ");
const SCRIPT = ["#!/usr/bin/env bash", "set -euo pipefail", ...Array.from({ length: 40 }, (_, i) => `mv -n ~/Downloads/batch-${i + 1}/*.pdf ~/Documents/Sorted/`)].join("\n");

const view = (id) => `document.querySelector(${J(`.main.akv[data-ask="${id}"]`)})`;
const row = (id) => `document.querySelector(${J(`:is(.main.akn, .main.mbi) li:is([data-ask-id="${id}"], [data-request-id="${id}"])`)})`;
const TOASTS = `[...document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-t')].map((t) => t.textContent.trim())`;

/** Where the page stands, and what of its answer is on screen: the bar's reason and its button, whole, under no header. */
const AT = (id) => `(() => {
  const v = ${view(id)}; if (!v) return null;
  const p = v.getBoundingClientRect(), head = v.querySelector(':scope > header.pgh')?.getBoundingClientRect(), top = head ? Math.max(p.top, head.bottom) : p.top, foot = Math.min(p.bottom, innerHeight);
  const seen = (e) => { const r = e?.getBoundingClientRect(); return !!r && r.height > 0 && r.top >= top - 1 && r.bottom <= foot + 1; };
  const bar = v.querySelector('.akv-a > .akb'), said = [...v.querySelectorAll('[role=alert]')].filter((e) => e.getClientRects().length);
  const err = bar?.querySelector('.ask-err, .akq-er'), pri = bar?.querySelector('.btn.pri');
  return { top: Math.round(v.scrollTop), end: Math.round(v.scrollHeight - v.clientHeight), says: err?.textContent.trim() ?? null, err: seen(err), again: seen(pri), said: said.length, toasts: ${TOASTS}, on: document.activeElement?.closest?.('.akb') ? 'bar' : document.activeElement?.tagName ?? null };
})()`;

/** Why, in a bar: its mark by its words, and both on the bar's middle. */
const WHY = (bar) => `(() => {
  const b = ${bar}, e = b.querySelector('.ask-err, .akq-er'), w = document.createRange(), s = getComputedStyle(b), r = b.getBoundingClientRect(), pri = b.querySelector('.btn.pri').getBoundingClientRect();
  w.selectNodeContents(e.querySelector('span') ?? e);
  const t = w.getBoundingClientRect(), m = e.querySelector('.ic')?.getBoundingClientRect() ?? null, l = Math.min(t.left, m?.left ?? t.left), x = Math.max(t.right, m?.right ?? t.right);
  return { says: e.textContent.trim(), mark: m ? t.left - m.right : null, off: (l + x) / 2 - (r.left + parseFloat(s.paddingLeft) + r.right - parseFloat(s.paddingRight)) / 2, over: e.getBoundingClientRect().bottom <= pri.top + 1 };
})()`;

/** Why, in a thread's card: where the main button starts, over it. And the bar's corners. */
const START = (bar) => `(() => {
  const b = ${bar}, e = b.querySelector('.ask-err'), pri = b.querySelector('.btn.pri').getBoundingClientRect(), s = getComputedStyle(b);
  return { off: e ? e.querySelector('.ic').getBoundingClientRect().left - pri.left : null, gap: e ? pri.top - e.getBoundingClientRect().bottom : null, corners: [s.borderTopLeftRadius, s.borderTopRightRadius, s.borderBottomRightRadius, s.borderBottomLeftRadius].map(parseFloat) };
})()`;

const KEYS = { Enter: { code: "Enter", windowsVirtualKeyCode: 13, text: "\r" }, " ": { code: "Space", windowsVirtualKeyCode: 32, text: " " }, Shift: { code: "ShiftLeft", windowsVirtualKeyCode: 16 } };

/**
 * The page's own sends: each answer reaches the hub as one it refuses (an option its question never had), and while
 * `__hold` is set what the hub said is kept from the page until `__letGo()`.
 */
const REFUSED = `(() => {
  const p = __pill.the(), o = p.send.bind(p), bad = { kind: 'chosen', options: ['nope'] };
  // What each answer was, as the page sent it; \`__spoil\` names the one part refused, where that is not every one.
  window.__held = []; window.__hold = false; window.__spoil = true; window.__sent = [];
  const spoilt = (n, a) => {
    const s = window.__spoil;
    if (n === 'ask.answer') return s === true || (s && s === a.part) ? { ...a, value: bad } : a;
    return n === 'ask.answer_many' && s === true ? { ...a, answers: a.answers.map((x) => ({ ...x, value: bad })) } : a;
  };
  window.__letGo = () => { for (const go of window.__held.splice(0)) go(); return true; };
  p.send = (n, a, opts) => {
    if (n.startsWith('ask.answer')) window.__sent.push(...(a.answers ?? [a]).map((x) => x.value?.kind));
    const s = o(n, spoilt(n, a), opts);
    if (!window.__hold || !(n.startsWith('ask.answer') || n === 'integration.resolve_access_request')) return s;
    return { ...s, id: s.id, answer: new Promise((res, rej) => window.__held.push(() => s.answer.then(res, rej))) };
  };
  return true;
})()`;

test("a refused answer is said once, where it was given, and the page stays there", { skip, timeout: 900_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  await app.listen();
  const wrong = [];
  const near = (a, b, by, what) => { if (!(Math.abs(a - b) <= by)) wrong.push(`${what}: ${a} is not ${b}`); };
  const is = (got, want, what) => { if (J(got) !== J(want)) wrong.push(`${what}: ${J(got)}, not ${J(want)}`); };
  const ok = (yes, what) => { if (!yes) wrong.push(what); };
  try {
    const { hub } = app;
    const newThread = (project, title, more = {}, by) => made(cmd(hub, "thread.create", { ...(project ? { project } : {}), title, harness: "claude-code", ...more }, by));
    const newProject = (name) => made(cmd(hub, "project.create", { name }));
    const studio = rows(hub, "node").find((x) => /studio/i.test(String(x.name))) ?? rows(hub, "node")[0];
    cmd(hub, "integration.connect", { integration_id: "github", default_node: studio?.id });
    cmd(hub, "integration.profile_add", { integration_id: "github", name: "Work", account_label: "octo-work", capability_tier: "standard", git: { forge: "github", clone_mode: "ssh", prs_enabled: true } });
    assert.deepEqual(signInSeeded(HUB, hub).refused, []);
    const work = rows(hub, "integration_profile").find((p) => p.integration_id === "github" && p.name === "Work").id;
    const raise = (thread, title, parts = [{ id: "q", kind: "choice", question: "Which day do we ship?", options: DAYS, recommended: "d3" }], more = {}) => {
      cmd(hub, "ask.raise", { title, context: CONTEXT, parts, ...more }, thread);
      return rows(hub, "ask").find((a) => a.title === title && a.thread === thread)?.id;
    };
    const small = [{ id: "go", kind: "approve", action: "Post the notes", does: "Puts them on the site.", where: "The site", undo: "Take them down." }];
    const several = [1, 2, 3].map((n) => ({ id: `q${n}`, kind: "choice", question: `Which day for part ${n}?`, options: DAYS.slice(0, 4), recommended: "d1" }));
    /** An access request made by `thread`, as its agent makes one, for the reason given. */
    const request = async (project, thread, why = "") => {
      cmd(hub, "integration.set_access", { place: { kind: "project", project }, integration_id: "github", all_profiles: false, max_capability_tier: "standard", profiles: [{ profile: work, max_capability_tier: "read_only" }] });
      cmd(hub, "thread.send", { thread, text: `show me integrations github${why ? ` because ${why}` : ""}` });
      const mine = () => rows(hub, "integration_access_request").find((r) => r.thread === thread)?.id;
      for (let i = 0; i < 60 && !mine(); i++) await sleep(500);
      assert.ok(mine(), "an access request");
      return mine();
    };

    let touched = false;
    for (const f of FRAMES) for (const [mode, theme] of MODES) {
      const tag = `${f.name} ${theme}`;
      console.log(`# ${tag}`);
      const project = newProject(`Launch ${f.standalone ? "app" : theme}`);
      const alone = newProject(`Storefront ${theme}`);
      const shop = newProject(`Returns ${theme}`);
      const prep = newThread(project, "Launch prep");
      const next = raise(prep, "Post the release notes", small);
      const many = raise(prep, "Pick a day for each part", several);
      const ask = raise(prep, "Pick the release day");
      const away = raise(newThread(shop, "Returns prep"), "Pick the returns day");
      const closed = raise(newThread(shop, "Refund prep"), "Pick the refund day");
      const tick = raise(newThread(shop, "Notes prep"), "Post the returns notes", small);
      const only = raise(newThread(alone, "Shop prep"), "Pick the shop's day");
      const posts = newProject(`Posts ${theme}`);
      const writer = newThread(posts, "Posts prep");
      const short = { context: "The notes are written and checked." };
      const yesno = raise(writer, "Post the launch notes", small, short);
      const parted = raise(writer, "Pick a day for each post", several, { gate: "outside" });
      const brief = J(cmd(hub, "page.create", { project: posts, title: "Launch brief", kind: "markdown", content: "# Launch brief\n\nThree waves, a week apart." })).match(/"(pag_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
      assert.ok(brief, "a page");
      const paged = raise(writer, "Post the brief", small, { ...short, attachments: [{ kind: "page", page: brief, title: "Launch brief" }] });
      // Its thread called what its role is called.
      const same = await request(project, newThread(project, "Hive"));
      // Its role gone: the thread that asked is archived, then its role removed.
      const lead = made(cmd(hub, "role.create", { scope: { kind: "project", project }, name: "Release captain" }));
      const captain = newThread(project, "Checkout errors", { role: lead }, prep);
      const orphan = await request(project, captain, REASON);
      cmd(hub, "thread.archive", { thread: captain });
      cmd(hub, "role.remove", { role: lead });
      ok(!rows(hub, "role").some((r) => r.id === lead), `${tag}: the role is gone`);
      // A script the member approves, proposed by a thread outside any project.
      const helper = newThread(null, `Downloads helper ${tag}`);
      cmd(hub, "routine.propose", { scope: { kind: "workspace" }, name: `Sort the downloads, ${tag}`, note: "Moves finished PDFs out of Downloads every hour.", when: { kind: "every", interval: 3_600_000 }, does: { kind: "script", script: { kind: "inline", interpreter: "/bin/bash", content: SCRIPT } }, settings: { ends: { kind: "never" }, limits: { per_day: 24 } } }, helper);
      const script = rows(hub, "ask").find((a) => a.thread === helper && a.state === "open")?.id;
      assert.ok(script, "a script to approve");

      await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: !!f.finger });
      if (f.finger && !touched) await app.send("Emulation.setTouchEmulationEnabled", { enabled: (touched = true), maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: f.standalone ? [{ name: "display-mode", value: "standalone" }] : [] });
      await app.send("Page.navigate", { url: "about:blank" });
      await sleep(200);
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);
      // Its own history, not the frames' before it: a full one (50, in Chromium) drops the entries no press opened first,
      // so the app's step back to its first entry would land in the page of the frame before.
      await app.send("Page.resetNavigationHistory");
      await app.run(`document.fonts.ready.then(() => true)`);
      await app.run(REFUSED);

      const shot = async (what) => {
        if (!SHOTS) return;
        await sleep(500);
        await app.shot(join(SHOTS, `${what}-${f.name}-${theme}.png`));
      };
      const go = (p, screen) => app.run(`(__pill.go({ project: ${J(p)}, screen: ${J(screen)} }), true)`);
      const quiet = async () => {
        await app.run(`(__pillFocus.dropToast(), true)`);
        await app.until(`!document.querySelector('.u-toast-item')`, 15_000);
      };
      /** Opened from its row, as a member does. */
      const open = async (p, id) => {
        await go(p, { kind: "needs", ...(p ? {} : { home: true }) });
        await app.until(`!!document.querySelector('.main.akn .gp, .main.mbi .gp')`, 20_000);
        await sleep(300);
        await app.run(`(() => { for (const b of document.querySelectorAll('.main .gp h2 .fw[aria-expanded=false], .main .gp .sa')) b.click(); return true; })()`);
        await app.until(`!!${row(id)}?.querySelector('button.ar')`, 20_000);
        await app.run(`(${row(id)}.querySelector('button.ar').click(), true)`);
        await app.until(`!!${view(id)}?.querySelector('.akb .btn.pri')`, 20_000);
        await sleep(700);
      };
      /** Read to its end, where a phone's answers are, or to `part` of the way down. */
      const read = async (id, part = 1, least = 200) => {
        await app.run(`(() => { const v = ${view(id)}; v.scrollTop = (v.scrollHeight - v.clientHeight) * ${part}; return true; })()`);
        await sleep(200);
        const at = await app.run(AT(id));
        ok(at.end > least, `${tag}: longer than its screen: ${J(at)}`);
        return at;
      };
      const press = (id) => app.run(`(${view(id)}.querySelector('.akb .btn.pri').focus({ preventScroll: true }), ${view(id)}.querySelector('.akb .btn.pri').click(), true)`);
      const back = async (id) => {
        await app.until(`!!${view(id)}?.querySelector('.akv-a [role=alert]')`, 20_000);
        await sleep(900);
        return app.run(AT(id));
      };
      /** The one thing asked of every refusal: the place kept, why and the way to answer again on screen, said once. */
      const stays = async (id, what, was, says = NOT_SENT) => {
        const now = await back(id);
        console.log(`  ${what}: ${J({ was, now })}`);
        // A phone's bar ends the page, so its reason makes the page longer: moved on by that much, no more.
        near(now.top, was.top, f.phone ? 48 : 2, `${tag} ${what}: where it was read`);
        is([now.says, now.err, now.again], [says, true, true], `${tag} ${what}: why, and the button, on screen`);
        is([now.said, now.toasts], [1, []], `${tag} ${what}: said once`);
        return now;
      };

      const key = async (k) => {
        const { text, ...at } = KEYS[k];
        await app.send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", key: k, ...at, ...(text ? { text } : {}) });
        await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, ...at });
      };
      const click = async (el) => {
        const [x, y] = await app.run(`(() => { const r = ${el}.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
        for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
      };
      /** Scrolled up by the member's own hand: a finger, or a wheel. */
      const scrollUp = async (id, by) => {
        const [x, y] = await app.run(`(() => { const r = ${view(id)}.getBoundingClientRect(); return [r.left + r.width / 2, r.top + Math.min(r.height, innerHeight - r.top) / 2]; })()`);
        if (!f.finger) await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x, y, deltaX: 0, deltaY: -by });
        else {
          await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y, id: 1 }] });
          for (let i = 1; i <= 10; i++) {
            await app.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x, y: y + (by * i) / 10, id: 1 }] });
            await sleep(16);
          }
          // Held still before it is let go: a drag, never a fling.
          await sleep(120);
          await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
        }
        await sleep(200);
      };
      const letGo = () => app.run(`(window.__hold = false, window.__letGo())`);
      /** Opened by its address, from its thread: answered, it never leaves the screen. */
      const openAlone = async (p, thread, id) => {
        await go(p, { kind: "thread", id: thread });
        await app.until(`!!document.querySelector('.th #th-title')`, 20_000);
        await go(p, { kind: "needs", ask: id });
        await app.until(`!!${view(id)}?.querySelector('.akb .btn.pri')`, 20_000);
        await sleep(900);
      };
      /** Declined and refused, the focus is on Decline: the key pressed next sends a no again, and nothing says yes. */
      const declines = async (p, id, what, how) => {
        await open(p, id);
        await read(id, 1, -1);
        await app.run(`(window.__sent.length = 0, true)`);
        const no = `${view(id)}.querySelector('.akb [data-answers="no"]')`;
        if (how === "mouse") await click(no);
        else {
          await app.run(`(${no}.focus({ preventScroll: true }), true)`);
          await key(how);
        }
        await back(id);
        await sleep(400);
        const on = await app.run(`(() => { const a = document.activeElement; return a?.closest('.akb') && a.dataset.answers || a?.tagName; })()`);
        is(on, "no", `${tag} ${what}, declined by ${J(how)}: the focus`);
        await key(how === "Enter" ? "Enter" : " ");
        await app.until(`window.__sent.length === 2`, 5_000).catch(() => null);
        const sent = await app.run(`window.__sent.slice()`);
        console.log(`  ${what} declined by ${J(how)}: ${J({ on, sent })}`);
        is(sent, ["no", "no"], `${tag} ${what}, declined by ${J(how)}: the next key`);
        const now = await back(id);
        is([now.err, now.again, now.said, now.toasts], [true, true, 1, []], `${tag} ${what}, declined by ${J(how)} twice: why, on screen, once`);
        return now;
      };
      /** Scrolled while its answer is on its way: left there once it is refused, moved on only to bring why on screen. */
      const moves = async (id, what, says) => {
        const was = await read(id);
        await app.run(`(window.__hold = true)`);
        await press(id);
        await app.until(`window.__held.length > 0`, 10_000);
        await sleep(300);
        await scrollUp(id, 180);
        const put = await app.run(AT(id));
        ok(put.top < was.top - 60, `${tag} ${what}: scrolled by hand: ${J({ was, put })}`);
        await letGo();
        const now = await back(id);
        console.log(`  ${what}, scrolled meanwhile: ${J({ was: was.top, put: put.top, now })}`);
        // The bar docked, why is on screen wherever the page is; a phone's ends the page, so the page comes to it.
        if (!f.phone) near(now.top, put.top, 2, `${tag} ${what}: left where the member put it`);
        is([now.says, now.err, now.again, now.toasts], [says, true, true, []], `${tag} ${what}, scrolled meanwhile: why, on screen`);
      };

      // ---- The phone's Inbox: its project once, in the pill, which still changes it.
      const HEAD = `(() => { const b = document.querySelector(${J(f.phone ? ".main.mbi .u-bar" : ".main.akn > .mh")}); return { crumbs: [...b.querySelectorAll('nav.u-cr a')].map((a) => a.textContent.trim()), name: b.querySelector('h1').textContent.trim(), pill: (() => { const x = b.querySelector('.isp-pill').cloneNode(true); x.querySelectorAll('[aria-hidden], svg').forEach((e) => e.remove()); return x.textContent.trim(); })(), left: Math.round(b.querySelector('h1').getBoundingClientRect().left) }; })()`;
      await go(null, { kind: "needs" });
      await app.until(`!!document.querySelector('.isp-pill')`, 20_000);
      await sleep(400);
      const all = await app.run(HEAD);
      is([all.crumbs, all.name, all.pill], [[], "Inbox", "All"], `${tag}: every place's Inbox`);
      if (f.phone) await shot("inbox-all");
      await app.run(`(document.querySelector('.isp-pill').click(), true)`);
      await app.until(`!!document.querySelector('.ntp-o[data-scope="${project}"]')`, 10_000);
      await sleep(400);
      await app.run(`(document.querySelector('.ntp-o[data-scope="${project}"]').click(), true)`);
      await app.until(`location.hash === ${J(`#/p/${project}/inbox`)} && !!${row(ask)}`, 20_000);
      await sleep(600);
      const own = await app.run(HEAD);
      console.log(`  heads: ${J({ all, own })}`);
      is([own.crumbs, own.name, own.pill, own.left], [[], "Inbox", `Launch ${f.standalone ? "app" : theme}`, all.left], `${tag}: a project's Inbox names it once, where every place's name stands`);
      ok(await app.run(`document.activeElement?.matches('.isp-pill') || !document.activeElement || document.activeElement === document.body`), `${tag}: the pill keeps the focus`);

      // ---- Who asked, in the rows: a role and a thread of one name said once.
      const whoOf = (id) => app.run(`${row(id)}.querySelector(':is(.akr-who, .mbi-who)').textContent.trim()`);
      is(await whoOf(same), "Hive", `${tag}: a thread called what its role is`);
      is(await whoOf(orphan), f.phone ? "Hive" : "Hive in Checkout errors", `${tag}: a role that is gone, in its row`);
      await shot("inbox-project");
      if (f.phone) {
        await app.run(`(document.querySelector('.isp-pill').click(), true)`);
        await app.until(`!!document.querySelector('.ntp-o[data-scope=""]')`, 10_000);
        await sleep(400);
        await app.run(`(document.querySelector('.ntp-o[data-scope=""]').click(), true)`);
        await app.until(`location.hash === '#/inbox'`, 10_000);
      }

      // ---- An ask, refused after the next one opened in its place.
      await open(project, ask);
      const askAt = await read(ask);
      await press(ask);
      const askNow = await stays(ask, "ask", askAt);
      is(askNow.on, "bar", `${tag} ask: the keyboard is still at the answer`);
      const mid = await app.run(WHY(`${view(ask)}.querySelector('.akb')`));
      near(mid.off, 0, 1.5, `${tag} ask: on the bar's middle`);
      await shot("refused-ask");
      if (!f.phone) {
        // Read part of the way, the bar docked under it: the same lines are on screen.
        const part = await read(ask, 0.5);
        await sleep(600);
        await press(ask);
        await stays(ask, "ask read half way", part);
      }

      // ---- The only one waiting: refused after the list opened in its place.
      await open(alone, only);
      const onlyAt = await read(only);
      await press(only);
      const onlyNow = await stays(only, "the last ask", onlyAt);
      is(onlyNow.on, "bar", `${tag} the last ask: the keyboard is still at the answer, not the list's title`);

      // ---- Opened by its address, it never left.
      await openAlone(project, prep, ask);
      const stayAt = await read(ask);
      await press(ask);
      await stays(ask, "ask opened from its thread", stayAt);
      await openAlone(project, prep, ask);
      await moves(ask, "ask opened from its thread", NOT_SENT);

      // ---- Refused, the page is held where it was read as it is drawn, until the member's hand is on it.
      for (const hand of f.finger ? ["touch"] : ["wheel", "key"]) {
        // Read within the hold, or it says nothing: tried again on a machine too slow for that.
        let held = null;
        for (let i = 0; i < 4 && !(held?.at < 1300); i++) {
          await open(project, ask);
          await read(ask);
          await press(ask);
          await app.until(`!!${view(ask)}?.querySelector('.akb [role=alert]')`, 20_000);
          /** Moved by the page itself, which then grows a line, as when a picture is drawn: whether it is put back. */
          const nudge = `(async () => {
            const v = ${view(ask)}, was = v.scrollTop, line = document.createElement('div');
            v.scrollTop = was - 150; line.style.height = '1px'; v.querySelector('.akv-a').append(line);
            for (let i = 0; i < 4; i++) await new Promise((r) => requestAnimationFrame(r));
            return { was: Math.round(was), now: Math.round(v.scrollTop) };
          })()`;
          await app.run(`(window.__refusedAt = performance.now(), true)`);
          const before = await app.run(nudge);
          if (hand === "key") await key("Shift");
          else {
            const [x, y] = await app.run(`(() => { const r = ${view(ask)}.getBoundingClientRect(); return [r.left + r.width / 2, r.top + 200]; })()`);
            if (hand === "wheel") await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x, y, deltaX: 0, deltaY: -1 });
            else {
              await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
              await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
            }
          }
          const after = await app.run(nudge);
          held = { before, after, at: await app.run(`Math.round(performance.now() - window.__refusedAt)`) };
          await sleep(1600);
        }
        console.log(`  held until a ${hand}: ${J(held)}`);
        ok(held.at < 1300, `${tag}: read while the page is held: ${J(held)}`);
        near(held.before.now, held.before.was, f.phone ? 48 : 3, `${tag}: held before a ${hand}`);
        ok(held.after.now < held.after.was - 100, `${tag}: a ${hand} lets go of the page: ${J(held)}`);
      }

      // ---- Declined, and refused.
      for (const how of ["mouse", "Enter", " "]) {
        const no = await declines(posts, yesno, "approval", how);
        if (how !== "mouse") continue;
        ok(no.top === 0 || !f.phone, `${tag}: a short ask has its header on screen: ${J(no)}`);
        await shot("refused-short");
      }

      // ---- Answered part by part, the second not taken: it says so itself, the first is answered, the third still asked.
      await openAlone(posts, writer, parted);
      await app.run(`(() => { for (const q of ${view(parted)}.querySelectorAll('.akq')) q.querySelector('.aop-o input').click(); window.__spoil = 'q2'; return true; })()`);
      await sleep(300);
      await read(parted, 1, -1);
      await press(parted);
      const partNow = await back(parted);
      const partSays = await app.run(`['q1', 'q2', 'q3'].map((p) => ${view(parted)}.querySelector('[data-part="' + p + '"] .ask-err')?.textContent.trim() ?? null)`);
      console.log(`  part by part: ${J({ partNow, partSays })}`);
      ok(!!partNow.says && partNow.err && partNow.again, `${tag} part by part: why, and the button, on screen: ${J(partNow)}`);
      is(partSays, [null, partNow.says, null], `${tag} part by part: the one refused says so`);
      await app.run(`(window.__spoil = true)`);

      // ---- A page the ask brings, opened while its answer is on its way: it is over the bar, so a toast says why.
      await openAlone(posts, writer, paged);
      await app.run(`(window.__hold = true)`);
      await press(paged);
      await app.until(`window.__held.length > 0 && !!${view(paged)}?.querySelector('.lge-open')`, 10_000);
      await app.run(`(${view(paged)}.querySelector('.lge-open').click(), true)`);
      await app.until(`!!${view(paged)}.querySelector('.pgv')`, 10_000);
      await letGo();
      await app.until(`${TOASTS}.includes(${J(NO_ALWAYS)})`, 15_000).catch(() => wrong.push(`${tag} its own page: no toast says why`));
      ok(await app.run(`!!${view(paged)}?.querySelector('.pgv')`), `${tag} its own page: still open`);
      await quiet();

      // ---- Several questions answered together, none taken: why is said once, by the one button that sends them.
      await open(project, many);
      await app.run(`(() => { for (const q of ${view(many)}.querySelectorAll('.akq')) q.querySelector('.aop-o input').click(); return true; })()`);
      await sleep(300);
      const manyAt = await read(many);
      await press(many);
      await stays(many, "several questions", manyAt);
      await shot("refused-several");

      // ---- Gone on to another screen meanwhile: the member stays there, and a toast says why.
      await open(shop, away);
      await read(away);
      await app.run(`(window.__hold = true)`);
      await press(away);
      await app.until(`window.__held.length === 1 && !${view(away)}`, 10_000);
      await go(project, { kind: "thread", id: prep });
      await app.until(`!!document.querySelector('.th #th-title')`, 20_000);
      await app.run(`(window.__hold = false, window.__letGo())`);
      await app.until(`${TOASTS}.includes(${J(NOT_SENT)})`, 15_000).catch(() => wrong.push(`${tag} elsewhere: no toast says why`));
      is(await app.run(`location.hash`), `#/p/${project}/t/${prep}`, `${tag} elsewhere: the member stays`);
      await quiet();

      // ---- Answered elsewhere meanwhile: there is no bar to say it in, so a toast does.
      await open(shop, closed);
      await app.run(`(window.__spoil = false, true)`);
      // Its page is kept from hearing of it: busy from before the other answer until its own is pressed.
      const pressed = app.run(`(() => { for (const end = performance.now() + 4000; performance.now() < end; ); ${view(closed)}.querySelector('.akb .btn.pri').click(); return performance.now(); })()`);
      await sleep(400);
      const other = Date.now();
      cmd(hub, "ask.answer", { ask: closed, part: "q", value: { kind: "chosen", options: ["d1"] } });
      ok(Date.now() - other < 3000, `${tag} answered elsewhere: before the press here`);
      await pressed;
      await app.until(`${TOASTS}.includes('This was already answered.')`, 15_000).catch(() => wrong.push(`${tag} answered elsewhere: no toast says so`));
      await app.run(`(window.__spoil = true)`);
      await quiet();

      // ---- A row's tick, refused: the ask opens and the toast says why, as ever.
      await go(shop, { kind: "needs" });
      await app.until(`!!${row(tick)}?.querySelector(':is(.apr, .mbi-tick)')`, 20_000);
      await sleep(900);
      await app.run(`(${row(tick)}.querySelector(':is(.apr, .mbi-tick)').click(), true)`);
      const tickSays = await app.until(`${view(tick)}?.querySelector('.akb .ask-err')?.textContent.trim()`, 20_000);
      await app.until(`${TOASTS}.includes(${J(tickSays)})`, 5_000).catch(() => wrong.push(`${tag} a row's tick: no toast says why`));
      await quiet();

      // ---- An access request whose role is gone: one name for who asked; and refused, the page stays.
      await open(project, orphan);
      const who = await app.run(`(() => { const v = ${view(orphan)}; return [v.querySelector('.akv-from .ask-from-w')?.textContent, v.querySelectorAll('.aop-o')[2].querySelector('.aop-c').textContent.trim()]; })()`);
      is(who, ["Hive", "Hive carries on without it."], `${tag}: who asked, its role gone`);
      await shot("request-role-gone");
      await app.run(`(${view(orphan)}.querySelectorAll('.aop-o input')[1].click(), true)`);
      // A tall screen may hold all a request can say: read in a shorter window below.
      const reqAt = await read(orphan, 1, -1);
      await press(orphan);
      const reqSays = await app.until(`${view(orphan)}?.querySelector('.akb .ask-err')?.textContent.trim()`, 20_000);
      const reqNow = await stays(orphan, "access request", reqAt, reqSays);
      is(reqNow.on, "bar", `${tag} access request: the keyboard is still at the answer`);
      await shot("refused-access");
      if (!f.phone) {
        await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: 620, deviceScaleFactor: 2, mobile: !!f.finger });
        await sleep(400);
        const low = await read(orphan);
        await press(orphan);
        await sleep(300);
        await stays(orphan, "access request in a short window", low, reqSays);
        // From the list, the next that waits has the screen meanwhile (above); opened by its address, it never left. Another
        // opened from the list first: the last one opened there is still the list's, whichever way it is come back to.
        await open(project, next);
        await openAlone(project, prep, orphan);
        await moves(orphan, "access request opened from its thread, in a short window", reqSays);
        await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: !!f.finger });
      }

      // ---- A script approval, on its page and in the thread that proposed it.
      const middle = async (bar, what) => {
        const w = await app.run(WHY(bar));
        console.log(`  ${what}: ${J(w)}`);
        near(w.off, 0, 1.5, `${tag} ${what}: on the bar's middle`);
        near(w.mark ?? -1, 6, 1, `${tag} ${what}: its mark by its words`);
        ok(w.over, `${tag} ${what}: over the buttons`);
      };
      const card = `document.querySelector('.ask-scp .akv-scb')`;
      // In its thread before any refusal, for the picture of the card at rest.
      await go(null, { kind: "thread", id: helper });
      await app.until(`!!${card}?.querySelector('.btn.pri')`, 30_000);
      await app.run(`(${card}.scrollIntoView({ block: 'center' }), true)`);
      ok(await app.run(`!${card}.querySelector('[role=alert]')`), `${tag} script approval in its thread: no reason before an answer is refused`);
      await shot("script-thread");
      for (const how of ["mouse", "Enter", " "]) await declines(null, script, "script approval", how);
      await open(null, script);
      ok(/Decline tells the assistant no/.test(await app.run(`${view(script)}.querySelector('.akv-scx').textContent`)), `${tag} script approval: outside a project the assistant asked, for there is no Hive`);
      const scriptAt = await read(script);
      await press(script);
      await stays(script, "script approval", scriptAt);
      await middle(`${view(script)}.querySelector('.akb')`, "script approval");
      await shot("refused-script");
      await go(null, { kind: "thread", id: helper });
      await app.until(`!!${card}?.querySelector('.btn.pri')`, 30_000);
      await app.run(`(${card}.querySelector('.btn.pri').click(), true)`);
      await app.until(`!!${card}?.querySelector('[role=alert]')`, 20_000);
      await sleep(600);
      await app.run(`(${card}.scrollIntoView({ block: 'center' }), true)`);
      const from = await app.run(START(card));
      console.log(`  script approval in its thread: ${J(from)}`);
      near(from.off, 0, 1, `${tag} script approval in its thread: why starts where its buttons do`);
      ok(from.gap >= 0 && from.gap <= 16, `${tag} script approval in its thread: over its buttons, near them: ${J(from)}`);
      ok(from.corners[0] > 0 && from.corners.every((c) => c === from.corners[0]), `${tag} script approval in its thread: four round corners: ${J(from)}`);
      await shot("refused-script-thread");
      if (wrong.length) console.log(`  so far:\n    ${wrong.join("\n    ")}`);
    }
    const errors = app.said.filter((s) => s.level === "error" && !s.text.startsWith("[network]")).map((s) => s.text.slice(0, 300));
    assert.deepEqual(wrong, [], wrong.join("\n"));
    assert.deepEqual(errors, []);
  } finally {
    await app.close();
  }
});
