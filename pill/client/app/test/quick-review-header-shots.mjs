#!/usr/bin/env node
// Quick review's row and the ask headers beside it, for the visual audit and the owner's sign-off, on the real app: Quick
// review (its first ask, an answer's toast up, its last ask, Snooze open, a two-digit count over a long title), an
// ordinary ask with its stepper (a long project name's too, unchecked), one ask expanded, a notice, files side by side
// (a yes or no and a choice, in Quick review and expanded, and a notice's), and once each: right to left (with a
// toast too), the offline bar, the sync's words, a pop-out. Desktop 1440x900 and 1024x768 (a mouse), iPad 1366x1024,
// 1194x834 and 834x1194 (a finger), phone 390x844 (a finger), each in Dark and Light.
//
//   CHROME=/path/to/chrome node test/quick-review-header-shots.mjs <folder> [--before <an older built app>] [--frames <name,name>]
//
// Each picture's geometry (every button of the row, the title, the hints drawn, the toast) goes to manifest.json, checked
// as it is taken; exits 1 on a failed check. With `--before` the scenes both builds have are taken from that build alone,
// unchecked, for the pairs. `--frames` takes some of the sizes alone, so they can run side by side, each to its own folder.

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp, saidSince } from "./browser.mjs";
import { cmd, hubRead, registerKept, rows } from "./deliverables-seed.mjs";

// A hub that offers the Redpill features, the asks' second layout among them (files beside the decision), as asks-notices-shots.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "redpill", ...JSON.parse(process.env.PILL_DEMO_HUB_ENV || "{}") });
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const args = process.argv.slice(2);
const before = args.includes("--before") ? resolve(args[args.indexOf("--before") + 1]) : "";
const only = args.includes("--frames") ? args[args.indexOf("--frames") + 1].split(",") : null;
const out = resolve(args.find((a, i) => !a.startsWith("--") && !["--before", "--frames"].includes(args[i - 1])) ?? "quick-review-header-shots");
mkdirSync(out, { recursive: true });

const FRAMES = [
  { name: "desktop-1440x900", width: 1440, height: 900 },
  { name: "desktop-1024x768", width: 1024, height: 768 },
  { name: "ipad-1366x1024", width: 1366, height: 1024, touch: true, safe: 24 },
  { name: "ipad-1194x834", width: 1194, height: 834, touch: true, safe: 24 },
  { name: "ipad-834x1194", width: 834, height: 1194, touch: true, safe: 24 },
  { name: "phone-390x844", width: 390, height: 844, touch: true, phone: true },
].filter((f) => !only || only.includes(f.name));
if (only && FRAMES.length !== only.length) throw new Error(`--frames: an unknown size among ${only.join(", ")}`);
const MODES = [["ink", "dark"], ["paper", "light"]];
const LONG = "Choose the day the Q1 release train leaves, now that the press embargo, the partner demo and the payments freeze all fall in one week";
const WHY = "The release branch is green on every suite and the reviewer signed it off. Picking the day now books the press slot and the on-call rota, and the team can plan the week around it.";
const OPTIONS = [
  { id: "fri", label: "Friday", consequence: "Before the weekend, with the embargo lifting at 9:00." },
  { id: "mon", label: "Monday", consequence: "A quieter start, one more review pass." },
  { id: "tue", label: "Tuesday", consequence: "After the partner demo." },
];
const NOTE = ["# Launch note", "", "Ships Friday at 10:00.", "", "## What changes", "", "- Quick review has one row", "- The count stays beside the steps", "- Files open beside the decision", "", "## Who it is for", "", "Everyone who answers asks on a desktop, an iPad or a phone.", ""].join("\n");

const manifest = { shots: [], failures: [] };
const SHOWN = `([...document.querySelectorAll('.main.akv[data-ask]')].find((e) => e.getClientRects().length > 0)?.dataset.ask ?? null)`;
const TOAST = `document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-card')`;
const FACTS = `(() => {
  const vis = (e) => !!e && e.getClientRects().length > 0 && getComputedStyle(e).visibility !== 'hidden';
  const box = (e) => { const r = e.getBoundingClientRect(), n = (x) => Math.round(x * 10) / 10; return { l: n(r.left), r: n(r.right), t: n(r.top), b: n(r.bottom) }; };
  const words = (e) => { const g = document.createRange(); g.selectNodeContents(e); return box(g); };
  const v = [...document.querySelectorAll('.main.akv')].find(vis);
  if (!v) return { none: true };
  const head = v.querySelector(':scope > :is(.akv-nav, .pgh)'), toast = ${TOAST}, off = [...v.querySelectorAll('.sy-off')].find(vis);
  const title = [...v.querySelectorAll('.akv-t')].find(vis), kh = [...v.querySelectorAll('.akv-end > .rq-kh, :scope > .rq-kh')].find(vis), line = kh ? box(kh) : null;
  const pos = v.querySelector('.rq-pos'), nums = pos ? [...pos.childNodes].filter((n) => n.nodeType === 3 && n.textContent.trim()).map((n) => { const g = document.createRange(); g.selectNode(n); return g.getBoundingClientRect().left; }) : [];
  return {
    queue: v.hasAttribute('data-review-queue'), dir: getComputedStyle(v).direction, over: document.documentElement.scrollWidth > innerWidth + 1,
    head: head && vis(head) ? box(head) : null, trail: [...v.querySelectorAll(':scope > :is(.akv-nav, .pgh) > nav.u-cr')].filter(vis).map(box)[0] ?? null,
    row: head ? [...head.querySelectorAll('button')].filter((b) => vis(b) && !b.closest('nav.u-cr')).map((b) => ({ is: b.getAttribute('aria-label') ?? b.textContent.trim(), off: b.disabled, ...box(b) })) : [],
    marks: [...v.querySelectorAll('.rq-bar svg')].filter(vis).map((s) => ({ ...box(s), turned: getComputedStyle(s).transform + ' ' + getComputedStyle(s).scale })),
    name: vis(v.querySelector('.rq-name')) ? box(v.querySelector('.rq-name')) : null,
    pos: pos ? { ...box(pos), says: pos.textContent.replace(/\\s+/g, ' ').trim(), reads: nums.length === 2 && nums[0] < nums[1] } : null,
    title: title ? { ...words(title.querySelector('bdi') ?? title), box: box(title) } : null, article: v.querySelector('.akv-a') ? box(v.querySelector('.akv-a')) : null,
    from: vis(v.querySelector('.akv-m')) ? box(v.querySelector('.akv-m')) : null,
    hints: line ? [...kh.children].filter((s) => s.getBoundingClientRect().top < line.b - 0.5).map((s) => s.textContent.replace(/\\s+/g, ' ').trim()) : null,
    cut: line ? [...kh.children].map(box).filter((s) => s.t < line.b - 0.5 && (s.l < line.l - 0.5 || s.r > line.r + 0.5)).length : 0,
    words: [...v.querySelectorAll('.sy-st')].filter(vis).map((e) => ({ says: e.textContent.trim(), ...box(e) }))[0] ?? null,
    offline: off ? box(off) : null, toast: toast ? box(toast) : null,
    decision: [...v.querySelectorAll(':is(.akv-b, .akn-b) > :not(.akpin)')].filter(vis).map(box)[0] ?? null,
    pin: [...v.querySelectorAll('.akpin')].filter(vis).map(box)[0] ?? null, foot: [...v.querySelectorAll('.akb, .akn-foot')].filter(vis).map(box)[0] ?? null,
  };
})()`;

for (const f of FRAMES) {
  const app = await openApp({ width: f.width, height: f.height, hover: !f.touch, ...(before ? { dist: before } : {}) });
  await app.listen();
  let since = () => app.said;
  try {
    if (f.touch) {
      await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: true });
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    }
    if (f.safe) await app.send("Emulation.setSafeAreaInsetsOverride", { insets: { top: f.safe, topMax: f.safe, left: 0, leftMax: 0, right: 0, rightMax: 0, bottom: 20, bottomMax: 20 } });
    for (const [mode, theme] of MODES) {
      const project = mode === "ink" ? "Larkspur" : "Juniper";
      cmd(app.hub, "project.create", { name: project });
      const pid = rows(app.hub, "project").find((p) => p.name === project).id;
      cmd(app.hub, "thread.create", { project: pid, title: "Release train", harness: "claude-code" });
      const thread = rows(app.hub, "thread").find((t) => t.project === pid && t.title === "Release train").id;
      const raise = (title) => {
        cmd(app.hub, "ask.raise", { thread, title, context: WHY, parts: [{ id: "day", kind: "choice", question: "Which day?", options: OPTIONS, recommended: "fri" }] }, thread);
        return rows(app.hub, "ask").find((a) => a.thread === thread && a.title === title && a.state === "open").id;
      };
      // Newest first, as a session goes: the long title is the tenth of twelve.
      const asks = ["release", "press", LONG, "demo", "rota", "freeze", "retro", "review", "planning", "launch", "webinar", "audit"].map((d) => raise(d === LONG ? d : `Pick the ${d} day`)).reverse();
      const open = (ids) => { const now = new Set(rows(app.hub, "ask").filter((a) => a.state === "open").map((a) => a.id)); return ids.filter((id) => now.has(id)); };

      const shot = async (scene, check = () => []) => {
        await app.run(`document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`);
        await sleep(500);
        const file = `${scene}--${f.name}--${theme}${before ? "--before" : ""}.png`;
        await app.shot(join(out, file));
        const at = await app.run(FACTS);
        const fails = [];
        if (!before) {
          const errors = since().filter((s) => s.level === "error" && !s.text.startsWith("[network]")).map((s) => s.text.slice(0, 200));
          if (errors.length) fails.push(`console: ${J(errors)}`);
          if (at.over) fails.push("wider than the window");
          if (at.cut) fails.push("a hint cut");
          if (at.queue && at.row.length) {
            if (at.trail) fails.push("a trail in Quick review");
            const tops = at.row.map((b) => b.t);
            if (Math.max(...tops) - Math.min(...tops) > 0.5) fails.push(`buttons on more than one line: ${J(tops)}`);
            if (!at.pos?.reads) fails.push(`the count does not read left to right: ${J(at.pos)}`);
            const start = at.dir === "rtl" ? at.marks[0].r - at.title.r : at.marks[0].l - at.title.l;
            if (Math.abs(start) > 3) fails.push(`Close's mark ${start}px from the title's edge`);
            if (f.phone && Math.abs(at.head.b - at.head.t - 78) > 1 && !scene.includes("opened")) fails.push(`the phone's head is ${at.head.b - at.head.t}px, not 78`);
          }
          fails.push(...check(at));
        }
        since = saidSince(app.said);
        manifest.shots.push({ file, scene, frame: f.name, theme, ...at, fails });
        for (const x of fails) manifest.failures.push(`${file}: ${x}`);
        console.log(`SHOT ${fails.length ? "BAD" : "ok"} ${file} ${J(at)}${fails.length ? ` FAIL ${fails.join("; ")}` : ""}`);
        return at;
      };
      const load = async (query = "", hash = "#/") => {
        await app.send("Page.navigate", { url: "about:blank" });
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}${query}${hash}` });
        await app.until(`typeof __pill !== 'undefined' && __pill.whole !== false && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.app.r27')`, 60_000);
      };
      const LIST = ".main :is(.akrl, .mbi-l) > li[data-ask-id]";
      const inbox = async () => {
        await app.run(`(__pill.go({ project: ${J(pid)}, screen: { kind: "needs" } }), true)`);
        await app.until(`document.querySelectorAll(${J(LIST)}).length >= 3`, 20_000);
      };
      const drawn = (id) => app.until(`${SHOWN} === ${J(id)} && !!document.querySelector(${J(`.main.akv[data-ask="${id}"] .akb .btn.pri`)})`, 20_000);
      /** A session over these asks, in this order. */
      const start = async (ids) => {
        await inbox();
        ids = open(ids);
        if (!(await app.run(`__pillReviewQueue.startReviewQueue(${J(pid)}, ${J(ids)})`))) throw new Error("no session started");
        await drawn(ids[0]);
      };
      /** Answered as a person does: an option, then the filled button; the next one comes under the toast. */
      const answer = async () => {
        const was = await app.run(SHOWN);
        await app.until(`__pillFocus.pressCounts(${J(`ask:${was}`)}, performance.now())`, 10_000);
        await app.run(`(document.querySelector(${J(`.main.akv[data-ask="${was}"] .aop .aop-o > input`)}).click(), true)`);
        await sleep(300);
        await app.run(`(document.querySelector(${J(`.main.akv[data-ask="${was}"] .akb .btn.pri`)}).click(), true)`);
        await app.until(`!!${SHOWN} && ${SHOWN} !== ${J(was)} && !!${TOAST}`, 15_000);
        await sleep(700);
      };
      const noToast = async () => {
        await app.run(`(document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-x').forEach((b) => b.click()), true)`);
        await app.until(`![...document.querySelectorAll('.u-toast-item')].some((e) => e.getClientRects().length > 0)`, 10_000);
      };
      const next = async (times) => {
        for (let i = 0; i < times; i++) {
          const was = await app.run(SHOWN);
          await app.run(`(document.querySelector('.main.akv[data-review-queue] .rq-next').click(), true)`);
          await app.until(`!!${SHOWN} && ${SHOWN} !== ${J(was)}`, 10_000);
        }
        await sleep(400);
      };
      const clearOf = (at, ...names) => names.filter((n) => { const b = at.row.find((x) => x.is === n); return !b || (at.toast && b.l < at.toast.r && at.toast.l < b.r && b.t < at.toast.b && at.toast.t < b.b); }).map((n) => `${n} under the toast`);
      const ROW = ["Exit quick review", "Previous ask", "Next ask"];
      const attempt = async (scene, run) => {
        try {
          await run();
        } catch (e) {
          manifest.failures.push(`${scene} ${f.name} ${theme}: ${String(e?.message ?? e).slice(0, 400)}`);
          console.log(`SHOT BAD ${scene} ${f.name} ${theme}: ${String(e?.stack ?? e).slice(0, 700)}`);
          await app.shot(join(out, `error--${scene}--${f.name}--${theme}.png`)).catch(() => null);
          await load().catch(() => null);
        }
      };

      await load();
      await attempt("quick-review", async () => {
        await start(asks);
        await shot("01-first", (at) => (at.row[1]?.off && !at.row[2]?.off ? [] : ["Previous not disabled on the first"]));
        await answer();
        await shot("02-second-toast", (at) => [...(at.toast ? [] : ["no toast"]), ...clearOf(at, ...ROW, ...(f.width === 834 ? [] : ["Snooze"]))]);
        await noToast();
        if (before) return;
        await app.run(`(document.querySelector('.main.akv .rq-snz').click(), true)`);
        await app.until(`[...document.querySelectorAll('[role="menu"]')].some((e) => e.getClientRects().length > 0)`, 5_000);
        await shot("04-snooze-open");
        for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
        await app.until(`![...document.querySelectorAll('[role="menu"]')].some((e) => e.getClientRects().length > 0)`, 5_000);
        await next(8);
        const shut = await shot("05a-two-digits-long-title", (at) => (/10.*12/.test(at.pos?.says ?? "") ? [] : [`the count says ${at.pos?.says}`]));
        await app.run(`([...document.querySelectorAll('.main.akv .akv-t')].find((e) => e.getClientRects().length > 0).click(), true)`);
        await shot("05b-long-title-opened", (at) => [...(at.title.b - at.title.t > shut.title.b - shut.title.t + 10 ? [] : ["the title did not open"]), ...(J(at.row.map((b) => [b.l, b.t])) === J(shut.row.map((b) => [b.l, b.t])) ? [] : ["the row moved as the title opened"])]);
        await next(2);
        await shot("03-last", (at) => (at.row[2]?.off && !at.row[1]?.off ? [] : ["Next not disabled on the last"]));
      });

      await attempt("ordinary", async () => {
        await load();
        await inbox();
        await app.run(`(document.querySelectorAll(${J(`${LIST} > .ar`)})[1].click(), true)`);
        await app.until(`!!document.querySelector('.main.akv .akv-sp') && !!document.querySelector('.main.akv .akb .btn.pri')`, 20_000);
        await sleep(600);
        await shot("06a-ordinary", (at) => (at.trail && !f.phone && Math.abs((at.trail.t + at.trail.b) / 2 - (at.row.at(-1).t + at.row.at(-1).b) / 2) > 1 ? [`the trail and the stepper on two lines: ${J([at.trail, at.row])}`] : []));
        await answer();
        await shot("06b-ordinary-toast");
        await noToast();
        // How far a long project's name moves the stepper: pictured and measured.
        const name = `Marketing site relaunch ${theme}`;
        cmd(app.hub, "project.create", { name });
        const long = rows(app.hub, "project").find((p) => p.name === name).id;
        cmd(app.hub, "thread.create", { project: long, title: "Press kit", harness: "claude-code" });
        const kit = rows(app.hub, "thread").find((t) => t.project === long && t.title === "Press kit").id;
        for (const day of ["photo", "copy", "print"]) cmd(app.hub, "ask.raise", { thread: kit, title: `Pick the ${day} day`, context: WHY, parts: [{ id: "day", kind: "choice", question: "Which day?", options: OPTIONS, recommended: "fri" }] }, kit);
        await app.run(`(__pill.go({ project: ${J(long)}, screen: { kind: "needs" } }), true)`);
        await app.until(`document.querySelectorAll(${J(LIST)}).length === 3`, 20_000);
        await app.run(`(document.querySelector(${J(`${LIST} > .ar`)}).click(), true)`);
        await app.until(`!!document.querySelector('.main.akv .akv-sp') && !!document.querySelector('.main.akv .akb .btn.pri')`, 20_000);
        await answer();
        await shot("06c-ordinary-long-project-toast");
        await noToast();
      });

      await attempt("expanded", async () => {
        await load();
        if (f.phone) return;
        await inbox();
        await app.run(`(document.querySelector(${J(`${LIST} > .ar`)}).click(), true)`);
        await app.until(`!!document.querySelector('.main.akv .akb .btn.pri')`, 20_000);
        if (!(await app.run(`!!document.querySelector('.main.akv .akv-exp')`))) return;
        await app.run(`(document.querySelector('.main.akv .akv-exp').click(), true)`);
        await app.until(`!!document.querySelector('.main.akv[data-single-expand]')`, 10_000);
        await shot("07a-expanded");
      });
      await attempt("notice", async () => {
        cmd(app.hub, "notice.post", { project: pid, thread, text: "The venue shortlist is ready", key: `qh-${mode}` }, thread);
        const notice = rows(app.hub, "notice").find((n) => J(n).includes(`qh-${mode}`))?.id ?? rows(app.hub, "notice").find((n) => J(n).includes(pid))?.id;
        await app.run(`(__pill.go({ project: ${J(pid)}, screen: { kind: "needs", notice: ${J(notice)} } }), true)`);
        await app.until(`!!document.querySelector('.main.akv[data-notice] .akv-h')`, 20_000);
        await shot("07b-notice");
      });
      if (before) continue;

      if (f.width >= 1366) {
        await attempt("files", async () => {
          const deliverable = registerKept(app.hub, { project: pid, thread, name: "Launch note.md", mime: "text/markdown", bytes: Buffer.from(NOTE, "utf8") });
          const d = hubRead(app.hub, "deliverables.get", { deliverable });
          cmd(app.hub, "ask.raise", { thread, title: "Sign off the launch note", context: WHY, parts: [{ id: "ok", kind: "approve", action: "Publish the launch note", does: "Posts it to the changelog.", where: "pill.dev", undo: "Unpublish it." }] }, thread);
          const ask = rows(app.hub, "ask").find((a) => a.thread === thread && a.title === "Sign off the launch note").id;
          cmd(app.hub, "deliverable.pin", { ask, deliverables: [{ deliverable, revision: d?.head?.id ?? d?.deliverable?.head_revision }] });
          await load();
          await start([ask, asks[4]]);
          await app.until(`!!document.querySelector('.main.akv[data-stage] .akpin') && /Launch note/.test(document.querySelector('.main.akv .akpin').textContent)`, 40_000);
          await sleep(1500);
          // The file ends before the decision's column starts, on its line, and over the foot.
          const beside = (at) => [
            ...(at.pin && at.decision && at.pin.r <= at.decision.l && at.decision.t < at.pin.b ? [] : [`the file is not beside the decision: ${J([at.pin, at.decision])}`]),
            ...(at.pin && at.foot && at.pin.b <= at.foot.t + 0.5 ? [] : [`the file runs under the foot: ${J([at.pin, at.foot])}`]),
          ];
          await shot("08a-files", beside);
          /** The ask opened from the list, then expanded. */
          const expanded = async (id) => {
            await load();
            await inbox();
            const row = `document.querySelector(${J(`${LIST.replace("[data-ask-id]", `[data-ask-id="${id}"]`)} > .ar`)})`;
            await app.until(`!!${row}`, 20_000);
            await app.run(`(${row}.click(), true)`);
            await app.until(`!!document.querySelector('.main.akv .akv-exp') && !!document.querySelector('.main.akv .akpin')`, 20_000);
            await app.run(`(document.querySelector('.main.akv .akv-exp').click(), true)`);
            await app.until(`!!document.querySelector('.main.akv[data-stage][data-single-expand] .akpin')`, 20_000);
            await sleep(1500);
          };
          await expanded(ask);
          await shot("08b-files-expanded", beside);
          // A choice's bar has the comment's line over its button, so it is taller: the file still ends over it.
          cmd(app.hub, "ask.raise", { thread, title: "Pick the launch day from the note", context: WHY, parts: [{ id: "day", kind: "choice", question: "Which day?", options: OPTIONS, recommended: "fri" }] }, thread);
          const pick = rows(app.hub, "ask").find((a) => a.thread === thread && a.title === "Pick the launch day from the note").id;
          cmd(app.hub, "deliverable.pin", { ask: pick, deliverables: [{ deliverable, revision: d?.head?.id ?? d?.deliverable?.head_revision }] });
          await load();
          await start([pick, asks[4]]);
          await app.until(`!!document.querySelector('.main.akv[data-stage] .akpin') && /Launch note/.test(document.querySelector('.main.akv .akpin').textContent)`, 40_000);
          await sleep(1500);
          await shot("08c-choice-with-file", beside);
          await expanded(pick);
          await shot("08d-choice-with-file-expanded", beside);
          cmd(app.hub, "notice.post", { project: pid, thread, text: "The launch note is ready\n\nIt says what changes and who it is for. It goes out on Friday at 10:00.", key: `qf-${mode}` }, thread);
          const told = rows(app.hub, "notice").find((n) => J(n).includes(`qf-${mode}`)).id;
          cmd(app.hub, "deliverable.pin", { notice: told, deliverables: [{ deliverable, revision: d?.head?.id ?? d?.deliverable?.head_revision }] });
          await load();
          await inbox();
          await app.run(`(document.querySelector('#mbi-tab-notices')?.click(), true)`);
          const face = `document.querySelector('.main li[data-notice-id="${told}"] > :is(.akno-face, .mbi-face)')`;
          await app.until(`!!${face}`, 20_000);
          await app.run(`(${face}.click(), true)`);
          await app.until(`!!document.querySelector('.main.akv[data-notice] .akv-exp')`, 20_000);
          await app.run(`(document.querySelector('.main.akv[data-notice] .akv-exp').click(), true)`);
          await app.until(`!!document.querySelector('.main.akv[data-notice][data-stage][data-single-expand] .akpin')`, 20_000);
          await sleep(1500);
          await shot("08e-notice-with-file-expanded", beside);
        });
      }

      // Once each: on the desktop, an iPad upright and the phone, in Dark; the last ones in Light too where it costs little.
      await attempt("states", async () => {
        await load();
        await start(asks.slice(2));
        const sync = (p) => app.run(`__pill.showSync(${J(p)}).then(() => true)`);
        await app.run(`(document.documentElement.dir = 'rtl', true)`);
        await shot("09a-rtl", (at) => (at.row[0].l > at.row.at(-1).l ? [] : ["the row is not mirrored"]));
        await answer();
        await shot("09b-rtl-toast");
        await noToast();
        await app.run(`(document.documentElement.removeAttribute('dir'), true)`);
        await sync({ phase: "offline", initial: false });
        await app.until(`[...document.querySelectorAll('.sy-off')].some((e) => e.getClientRects().length > 0)`, 5_000);
        await shot("09c-offline", (at) => (at.offline && at.offline.t >= at.head.b - 0.5 && at.offline.b <= at.article.t + 0.5 ? [] : [`the offline bar is not between the row and the ask: ${J([at.head, at.offline, at.article])}`]));
        // The words are said in the header where the sidebar does not say them: folded away, or a phone.
        const fold = async (off) => {
          if (!f.phone) for (const mod of [{ metaKey: true }, { ctrlKey: true }]) {
            if ((await app.run(`document.querySelector('.scr.app').classList.contains('sb-off')`)) === off) return;
            await app.run(`(window.dispatchEvent(new KeyboardEvent('keydown', { key: '\\\\', code: 'Backslash', bubbles: true, ...${J(mod)} })), true)`);
            await sleep(500);
          }
        };
        await fold(true);
        await sync({ phase: "history", initial: false, rows: 3460, totalRows: 10175 });
        await sleep(400);
        await shot("09d-sync-words", (at) => {
          if (!at.words) return ["no sync words"];
          const hit = at.row.find((b) => b.l < at.words.r - 0.5 && at.words.l < b.r - 0.5 && b.t < at.words.b && at.words.t < b.b);
          return hit ? [`the sync's words over ${hit.is}`] : [];
        });
        await sync(null);
        await fold(false);
      });
      if (!f.touch) {
        await attempt("popout", async () => {
          await load("&popout=1", `#/p/${pid}/inbox/${asks[5]}`);
          await app.until(`!!document.querySelector('.app.popout .main.akv .akv-t')`, 20_000);
          await shot("09e-popout", (at) => (at.row.length ? [`a row in a pop-out: ${J(at.row)}`] : []));
          // A session begun in it all the same: still no bar of its own.
          await app.run(`(__pillReviewQueue.startReviewQueue(${J(pid)}, ${J([asks[6], asks[7]])}), true)`);
          await app.until(`${SHOWN} === ${J(asks[6])}`, 10_000);
          await sleep(400);
          const bar = await app.run(`document.querySelectorAll('.app.popout .main.akv .rq-bar').length`);
          if (bar) throw new Error("a Quick review bar in a pop-out");
          // Narrow, it is a phone's page: its own head, nothing laid out as a Quick review, what is done with the ask once.
          await app.send("Emulation.setDeviceMetricsOverride", { width: 420, height: 760, deviceScaleFactor: 2, mobile: false });
          await app.until(`!!document.querySelector('.app.popout.phn .main.akv > .pgh .akv-t')`, 10_000);
          await shot("09f-popout-narrow-in-session", (at) => [...(at.queue ? ["laid out as a Quick review"] : []), ...(at.trail ? [] : ["no trail"]), ...(at.row.filter((b) => b.is === "More").length === 1 ? [] : [`More not once in the head: ${J(at.row)}`])]);
          const more = await app.run(`[...document.querySelectorAll('.app.popout .main.akv button[aria-label="More"]')].filter((e) => e.getClientRects().length).length`);
          await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: false });
          if (more !== 1) throw new Error(`the ask's More ${more} times in a narrow pop-out`);
        });
      }
    }
  } catch (e) {
    manifest.failures.push(`${f.name}: ${String(e?.message ?? e).slice(0, 400)}`);
    console.log(`SHOT BAD ${f.name}: ${String(e?.stack ?? e).slice(0, 900)}`);
  } finally {
    await app.close();
  }
}
writeFileSync(join(out, `manifest${before ? "-before" : ""}.json`), J(manifest, null, 1));
console.log(`QUICK_REVIEW_HEADER_SHOTS ${manifest.shots.length} shots, ${manifest.failures.length} failures`);
for (const x of manifest.failures) console.log(`  failure: ${x}`);
process.exit(manifest.failures.length ? 1 : 0);
