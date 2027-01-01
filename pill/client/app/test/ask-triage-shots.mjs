#!/usr/bin/env node
// Asks answered one after another, for the visual audit and the owner's sign-off, on the real app: the Inbox opened with
// its first ask beside the list, the next ask as an answer brings it (its toast up), a file pinned, several questions, a
// pre-flight approval, an access request beside the list, in a Quick review and after its answer. Desktop 1440x900 (a
// mouse), iPad 834x1194 (a finger), phone 390x844 (a finger), each in Dark and Light.
//
//   CHROME=/path/to/chrome node test/ask-triage-shots.mjs <folder> [--frames desktop,tablet,phone]
//
// What each picture shows goes to manifest.json, checked as it is taken (the last answer's toast on nothing of the ask it is
// shown with: its title, where it came from, its steps, keys, actions and answers); exits 1 on a failed check.

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openAppWithRoom, saidSince } from "./browser.mjs";
import * as L from "./ask-triage-lib.mjs";

const { J, sleep } = L;
const args = process.argv.slice(2);
const only = args.includes("--frames") ? args[args.indexOf("--frames") + 1].split(",") : null;
const out = resolve(args.find((a, i) => !a.startsWith("--") && args[i - 1] !== "--frames") ?? "ask-triage-shots");
mkdirSync(out, { recursive: true });
const FRAMES = [
  { name: "desktop", width: 1440, height: 900 },
  { name: "tablet", width: 834, height: 1194, touch: true, safe: 24 },
  { name: "phone", width: 390, height: 844, touch: true, phone: true },
].filter((f) => !only || only.includes(f.name));
const MODES = [["ink", "dark"], ["paper", "light"]];
const manifest = { shots: [], failures: [] };

const FACTS = `(() => {
  const vis = (e) => !!e && e.getClientRects().length > 0 && e.checkVisibility({ visibilityProperty: true, opacityProperty: true });
  const v = [...document.querySelectorAll('.main.akv[data-ask]')].find(vis);
  const kh = v && [...v.querySelectorAll('.akv-end > .rq-kh')].find(vis), line = kh?.getBoundingClientRect();
  const small = v && matchMedia('(pointer:coarse)').matches ? [...v.querySelectorAll(':is(.akv-nav, .pgh, .akb) button')].filter(vis).map((b) => [b.getAttribute('aria-label') ?? b.textContent.trim(), Math.round(b.getBoundingClientRect().width), Math.round(b.getBoundingClientRect().height)]).filter(([, w, h]) => w < 44 || h < 44) : [];
  return {
    ask: v?.dataset.ask ?? null, title: v?.querySelector('.akv-t')?.textContent.trim() ?? null, queue: !!v?.hasAttribute('data-review-queue'),
    over: document.documentElement.scrollWidth > innerWidth + 1, main: document.querySelectorAll('.main').length,
    foot: v ? Math.round(document.querySelector('.app.r27').getBoundingClientRect().bottom - v.getBoundingClientRect().bottom) : 0,
    parked: [...document.querySelectorAll('.akv[data-parked]')].map(vis),
    hints: kh ? [...kh.children].filter((s) => s.getBoundingClientRect().top < line.bottom - 0.5).map((s) => s.textContent.replace(/\\s+/g, ' ').trim()) : null,
    cut: kh ? [...kh.children].map((s) => s.getBoundingClientRect()).filter((s) => s.top < line.bottom - 0.5 && (s.left < line.left - 0.5 || s.right > line.right + 0.5)).length : 0,
    small, dimmed: v ? [...v.querySelectorAll('.akv-h, .akv-b, .akb')].filter((e) => Number(getComputedStyle(e).opacity) < 1).length : 0,
    // What is done with the ask stands on its head's one row of tools, each beside the next.
    loose: (() => {
      const mid = (e) => { const r = e.getBoundingClientRect(); return (r.top + r.bottom) / 2; };
      const acts = v ? [...v.querySelectorAll('.akv-acts > *')].filter(vis) : [], bar = v && [...v.querySelectorAll('.pgh > :is(.rq-bar, .akv-sp)')].find(vis);
      const on = bar ?? acts[0];
      return acts.filter((e) => Math.abs(mid(e) - mid(on)) > 2).map((e) => e.getAttribute('aria-label') ?? e.textContent.trim());
    })(),
    // The line's ends are the bar's own column's, clear of a scrollbar.
    past: (() => {
      const line = document.querySelector('.u-toast-item[data-dock=bar]:not([data-leaving], [data-tucked]) .u-toast-card')?.getBoundingClientRect(), head = v && [...v.querySelectorAll('.akv-h')].find(vis)?.getBoundingClientRect();
      return line && head ? Math.round(Math.max(Math.abs(line.left - head.left), Math.abs(line.right - head.right)) * 10) / 10 : 0;
    })(),
    toast: !!document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card'),
    ...(() => {
      const item = document.querySelector('.u-toast-item:not([data-leaving], [data-tucked])'), c = item?.querySelector('.u-toast-card').getBoundingClientRect();
      if (!v || !c) return { dock: null, covers: [] };
      const words = (e) => { const r = document.createRange(); r.selectNodeContents(e); return [...r.getClientRects()]; };
      const meets = (r) => r.width > 0 && r.height > 0 && r.left < c.right && c.left < r.right && r.top < c.bottom && c.top < r.bottom;
      const parts = { title: '.akv-t', from: '.akv-m', stepper: '.akv-sp, .rq-bar', keys: '.rq-kh', actions: '.akv-acts', trail: '.u-cr', close: '.akv-x', answers: '.akb-acts > *, .akf-r', inline: '.abn-acts' };
      const covers = Object.entries(parts).filter(([k, sel]) => [...v.querySelectorAll(sel)].filter(vis).some((e) => (k === 'title' ? words(e) : [e.getBoundingClientRect()]).some(meets))).map(([k]) => k);
      return { dock: item.dataset.dock ?? null, covers };
    })(),
  };
})()`;

for (const f of FRAMES) {
  const app = await openAppWithRoom({ width: f.width, height: f.height, hover: !f.touch, opensFirst: true });
  await app.listen();
  const { hub } = app;
  let since = () => app.said;
  try {
    if (f.touch) {
      await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: true });
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    }
    if (f.safe) await app.send("Emulation.setSafeAreaInsetsOverride", { insets: { top: f.safe, topMax: f.safe, left: 0, leftMax: 0, right: 0, rightMax: 0, bottom: 20, bottomMax: 20 } });
    let connected = false;
    for (const [mode, theme] of MODES) {
      const shot = async (scene, check = () => []) => {
        // Every frame is pressed with a mouse (`clickAt`): it rests on nothing, so no button is pictured hovered.
        await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: f.phone ? 2 : 200, y: 700 });
        await app.run(`document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`);
        await sleep(500);
        const file = `${scene}--${f.name}--${theme}.png`;
        // A still page: a toast whose time is up right now is let go, and its room with it; one whose time ended while
        // the picture was taken has it taken again.
        const up = `(document.querySelector('.u-toast-item[data-leaving], .main.akv [data-said=out]') ? -1 : document.querySelectorAll('.u-toast-item').length)`;
        let was;
        do {
          await app.until(`${up} >= 0`, 5_000);
          was = await app.run(up);
          await app.shot(join(out, file));
        } while ((await app.run(up)) !== was);
        const at = await app.run(FACTS);
        const errors = since().filter((s) => s.level === "error" && !s.text.startsWith("[network]")).map((s) => s.text.slice(0, 200));
        since = saidSince(app.said);
        const fails = [
          ...(errors.length ? [`console: ${J(errors)}`] : []),
          ...(at.over ? ["wider than the window"] : []),
          ...(at.cut ? ["a hint cut"] : []),
          ...(at.parked.some(Boolean) ? ["an ask drawn ahead can be seen"] : []),
          ...(at.foot > 1 ? [`the ask ends ${at.foot}px above the frame's foot`] : []),
          ...(at.dimmed ? ["the ask is dimmed"] : []),
          ...(at.covers.length ? [`the toast stands on: ${J(at.covers)}`] : []),
          ...(at.toast && at.ask && !at.dock ? ["the toast is over the ask's head, not at its foot"] : []),
          ...(at.loose.length ? [`actions off the head's row of tools: ${J(at.loose)}`] : []),
          ...(at.past > 1 ? [`the toast's line ends ${at.past}px off the ask's column`] : []),
          ...(at.small.length ? [`under 44px: ${J(at.small)}`] : []),
          ...check(at),
        ];
        manifest.shots.push({ file, scene, frame: f.name, theme, ...at, fails });
        for (const x of fails) manifest.failures.push(`${file}: ${x}`);
        console.log(`SHOT ${fails.length ? "BAD" : "ok"} ${file} ${J(at)}${fails.length ? ` FAIL ${fails.join("; ")}` : ""}`);
      };
      const load = async () => {
        await app.send("Page.navigate", { url: "about:blank" });
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}#/` });
        await app.until(`typeof __pill !== 'undefined' && __pill.whole !== false && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.app.r27')`, 60_000);
      };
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
      const shows = (id) => app.until(`${L.SHOWN} === ${J(id)} && !!(${L.PRIMARY})`, 20_000);
      const is = (id) => (at) => (at.ask === id ? [] : [`shows ${at.title}`]);

      const project = L.makeProject(hub, mode === "ink" ? "Larkspur" : "Juniper");
      const thread = L.makeThread(hub, project, "Release train");
      // Newest first: the last raised is the first listed.
      L.raise(hub, thread, "Archive the old release notes", L.APPROVE("the archive"));
      const preflight = L.raise(hub, thread, "Rotate the sign-in key", L.PREFLIGHT);
      const several = L.raise(hub, thread, "Settle the launch day and who announces it", L.MULTI);
      const pinned = L.raisePinned(hub, project, thread, "Sign off the launch note").ask;
      const second = L.raise(hub, thread, "Pick the day we ship", L.CHOICE);
      const first = L.raise(hub, thread, "Ship the billing fix", L.APPROVE("the billing fix"));

      await load();
      await attempt("inbox", async () => {
        await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "needs" } }), true)`);
        await app.until(`!!document.querySelector('.main.akn, .mbi-panel')`, 20_000);
        if (f.name === "desktop") {
          await shows(first);
          await shot("01-inbox-opens-first", is(first));
        } else {
          await sleep(1500);
          await shot("01-inbox", (at) => (at.ask ? ["an ask opened by itself with no room beside the list"] : []));
          await L.openFromList(app, project, first);
        }
      });
      await attempt("next", async () => {
        await sleep(500);
        await L.clickAt(app, L.PRIMARY);
        await shows(second);
        await shot("02-next-ask-with-toast", (at) => [...is(second)(at), ...(at.toast ? [] : ["no toast"])]);
      });
      for (const [scene, id] of [["03-file-pinned", pinned], ["04-several-questions", several], ["05-preflight", preflight]])
        await attempt(scene, async () => {
          await L.openFromList(app, project, id);
          if (id === pinned) await app.until(`/launch/i.test(document.querySelector('.main.akv .akpin')?.textContent ?? '')`, 30_000);
          await sleep(900);
          await shot(scene, is(id));
        });
      await attempt("access", async () => {
        const access = L.makeProject(hub, mode === "ink" ? "Atlas" : "Harbor");
        if (!connected) L.connectGithub(hub, access);
        else L.setGithub(hub, access);
        connected = true;
        const after = L.raise(hub, L.makeThread(hub, access, "Sprint board"), "Send the sprint note", L.APPROVE("the sprint note"));
        const request = await L.requestAccess(hub, access, "Triage the open pull requests");
        await load();
        await L.openFromList(app, access, request);
        await shot("06-access-request", is(request));
        if (!(await app.run(`__pillReviewQueue.startReviewQueue(${J(access)}, ${J([request, after])})`))) throw new Error("no session started");
        await app.until(`!!document.querySelector('.main.akv[data-review-queue]')`, 10_000);
        await shot("07-access-request-quick-review", (at) => [...is(request)(at), ...(at.queue ? [] : ["no Quick review"])]);
        await L.clickAt(app, L.PRIMARY);
        await shows(after);
        await shot("08-after-access-answer", (at) => [...is(after)(at), ...(at.toast ? [] : ["no toast"])]);
        await L.waitState(app, request, "answered").catch(() => {});
      });
    }
  } catch (e) {
    manifest.failures.push(`${f.name}: ${String(e?.message ?? e).slice(0, 400)}`);
    console.log(`SHOT BAD ${f.name}: ${String(e?.stack ?? e).slice(0, 900)}`);
  } finally {
    await app.close();
  }
}
writeFileSync(join(out, "manifest.json"), J(manifest, null, 1));
console.log(`ASK_TRIAGE_SHOTS ${manifest.shots.length} shots, ${manifest.failures.length} failures`);
for (const x of manifest.failures) console.log(`  failure: ${x}`);
process.exit(manifest.failures.length ? 1 : 0);
