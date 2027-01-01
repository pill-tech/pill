// Pictures of Wave S3b's on-demand pages for looking at by eye (UI Quality Gate L3): a device holding a bounded working
// set reads the rest a page at a time. Seeded past one page (Home threads open and settled, older notices, an outcome's
// tasks), then the device starts cold (its copy let go) so it takes the working set, not every row. Each surface of
// #23664: the column's Threads list and Settled fold (opened, "Load more"), the Inbox's Notices (desktop group, phone
// tabs) and a notice opened by its link, Agent Activity, an outcome's tasks and the project's page, a thread with its
// helpers, and ⌘K's Tasks. Desktop 1440x900, tablet 834x1194 and phone 390x844 (both touch, coarse pointer), Ink (dark)
// and Paper (light). Not a test: a step the build lacks is noted, and its picture taken as the screen stands; so is a
// Load more a picture is there to show and does not. Each picture's facts (Load more drawn, its words, the page's width
// against the window's) go to `facts.json`.
// CHROME=… node test/s3b-paging-shots.mjs <folder> [webp]

import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { reloadCold } from "./cold-device.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const cmd = (hub, name, args, thread) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", hub]).toString());
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const made = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? null;
const out = resolve(process.argv[2] ?? "shots/s3b-paging");
const webp = process.argv[3] === "webp";
mkdirSync(out, { recursive: true });
const notes = [];
const facts = [];
const wait = (ms = 600) => new Promise((r) => setTimeout(r, ms));
const only = (process.env.S3B_SURFACES ?? "").split(",").filter(Boolean);
const want = (s) => only.length === 0 || only.includes(s);
const devices = (process.env.S3B_DEVICES ?? "desktop,tablet,phone").split(",");

const OPEN = 70;
const SETTLED = 70;
const NOTICES = 130;
const TASKS = 70;

function seed(hub) {
  const cobalt = rows(hub, "project").find((p) => p.name === "Cobalt")?.id;
  const id = (name, args, as) => made(cmd(hub, name, args, as));
  for (let i = 0; i < OPEN; i++) id("thread.create", { title: `Juniper open ${String(i + 1).padStart(2, "0")}`, harness: "claude-code" });
  const settled = [];
  for (let i = 0; i < SETTLED; i++) settled.push(id("thread.create", { title: `Juniper settled ${String(i + 1).padStart(2, "0")}`, harness: "claude-code" }));
  for (const t of settled) cmd(hub, "thread.archive", { thread: t });
  const poster = id("thread.create", { project: cobalt, title: "Juniper notices", harness: "claude-code" });
  for (let i = 0; i < NOTICES; i++) cmd(hub, "notice.post", { project: cobalt, thread: poster, text: `Juniper export ${String(i + 1).padStart(3, "0")} is ready`, key: `juniper-${i}` }, poster);
  const goal = id("outcome.create", { project: cobalt, title: "Juniper launch" });
  for (let i = 0; i < TASKS; i++) cmd(hub, "item.file", { project: cobalt, outcome: goal, title: `Juniper task ${String(i + 1).padStart(2, "0")}`, closes_on: { kind: "manual" } });
  const parent = id("thread.create", { project: cobalt, title: "Juniper helpers", harness: "claude-code" });
  for (let i = 0; i < 3; i++) id("thread.create", { project: cobalt, title: `Juniper helper ${i + 1}`, harness: "claude-code", parent: { thread: parent, as: "helper" } });
  const notice = rows(hub, "notice").find((n) => String(n.text ?? "").includes("Juniper export 001"))?.id ?? null;
  // A contact's conversation the seed holds, for the chat's own page (Home's pages read as it opens).
  const talk = rows(hub, "thread").find((t) => t.origin?.kind === "channel" && t.origin?.channel && t.origin?.contact);
  const chat = talk ? { channel: talk.origin.channel, contact: talk.origin.contact } : null;
  return { cobalt, goal, parent, notice, chat };
}

/** What a picture shows of the paging: the Load more drawn and its words, the busy marks, the page against the window. */
const factsOf = `(() => {
  const vis = (e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0; };
  const more = [...document.querySelectorAll('button, [role=option]')].filter((e) => vis(e) && /^(Load more|Show more|Show all)/.test(e.textContent.trim())).map((e) => e.textContent.trim());
  const doc = document.documentElement;
  // Each paging control's drawn height: on a finger, never under 44.
  const taps = [...document.querySelectorAll('button, [role=option]')].filter((e) => vis(e) && /^(Load more|Loading|Show \\d+ more|Show more|Show earlier|Show all)/.test(e.textContent.trim())).map((e) => [e.textContent.trim().slice(0, 18), Math.round(e.getBoundingClientRect().height)]);
  return { more, taps, busy: document.querySelectorAll('[aria-busy=true]').length, loading: [...document.querySelectorAll('.pgw')].filter(vis).length, overflowX: doc.scrollWidth > doc.clientWidth + 1, ws: !!window.__pill?.the?.().workingSetActive };
})()`;

for (const device of devices) {
  const [width, height] = device === "desktop" ? [1440, 900] : device === "tablet" ? [834, 1194] : [390, 844];
  const app = await openApp({ width, height });
  const touch = device !== "desktop";
  const step = async (what, fn) => {
    try {
      await fn();
    } catch (e) {
      notes.push(`${device}: ${what}: ${String(e.message ?? e).slice(0, 240)}`);
    }
  };
  /** Whether a control whose words match stands drawn inside `within` (a selector). */
  const drawn = (words, within) =>
    app.run(`[...document.querySelectorAll('button, [role=option]')].some((e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 && ${words}.test(e.textContent.trim()) && !!e.closest(${J(within)}); })`);
  /**
   * `shows`: the words of the paging control the picture is there to show, noted when it is not drawn `within` (a
   * selector for the part of the page that holds it). The column can draw other Load mores, above Settled's and beside
   * Inbox, and those must not pass for the one checked.
   */
  const both = async (name, shows, within) => {
    for (const mode of ["ink", "paper"]) {
      // The ground with the mode, as the app sets both (src/theme.ts): the wordmark is drawn by the ground.
      await app.run(`(() => { const s = document.querySelector('.scr.app'); if (s) s.dataset.mode = ${J(mode)}; const root = document.documentElement; root.dataset.mode = root.dataset.ground = ${J(mode)}; })()`);
      await wait(350);
      const file = join(out, `s3b-${device}-${name}-${mode}.${webp ? "webp" : "png"}`);
      if (webp) {
        const g = await app.send("Page.captureScreenshot", { format: "webp", quality: Number(process.env.S3B_Q ?? 40) });
        writeFileSync(file, Buffer.from(g.data, "base64"));
      } else await app.shot(file);
      const seen = await app.run(factsOf);
      facts.push({ device, name, mode, ...seen });
      if (shows && !(await drawn(shows, within))) notes.push(`${device}: ${name} (${mode}): no ${shows} drawn in ${within}`);
    }
  };
  try {
    const s = seed(app.hub);
    if (touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    // Start cold: the copy this device kept is let go, so the hub sends it the working set, not every row.
    await reloadCold(app);
    await app.until(`!!window.__pill?.the?.().status?.caughtUp`, 30_000);
    notes.push(`${device}: workingSetActive=${await app.run(`window.__pill.the().workingSetActive`)}`);
    const go = async (project, screen = { kind: "none" }) => {
      await app.run(`__pill.go({ project: ${J(project)}, screen: ${J(screen)} })`);
      await wait(1200);
    };
    const drawer = async () => {
      if (device === "phone") await app.run(`(() => { const b = document.querySelector('.pgh .u-cr-it[data-parent]>.u-cr-a, .mh .ib[aria-label=Menu], [aria-label="Open menu"]'); b?.click(); return !!b; })()`);
      await wait(600);
    };
    if (want("sidebar")) {
      await step("sidebar", async () => {
        await go(null);
        await drawer();
        await app.run(`(() => { const all = document.querySelector('.col > section:not(.tfl):is([aria-label=Discussions],[aria-label=Threads]) [data-more-toggle=expand]'); all?.click(); return true; })()`);
        await wait(700);
        await app.run(`(() => { const f = document.querySelector('.col .tfl[aria-label=Settled] .fh[aria-expanded=false]'); f?.click(); return !!f; })()`);
        await wait(1500);
        await app.run(`(() => { const f = document.querySelector('.col .tfl[aria-label=Settled]'); if (!f) return false; let s = f.parentElement; while (s && !/(auto|scroll)/.test(getComputedStyle(s).overflowY)) s = s.parentElement; if (s) s.scrollTop = s.scrollHeight; return true; })()`);
        await wait(600);
        await both("sidebar-settled", /^Load more/, ".col .tfl[aria-label=Settled]");
      });
    }
    if (want("inbox")) {
      await step("inbox", async () => {
        await go(null, { kind: "needs" });
        await wait(1500);
        await app.run(`(() => { const tab = [...document.querySelectorAll('.mbi [role=tab]')].find((t) => t.textContent.includes('Notices')); tab?.click(); return true; })()`);
        await wait(600);
        await app.run(`(() => { const b = [...document.querySelectorAll('button')].find((e) => /^Show \\d+ more/.test(e.textContent.trim()) && e.closest('[data-group=notices]')); b?.click(); return true; })()`);
        await wait(800);
        await app.run(`(() => { const b = [...document.querySelectorAll('[data-group=notices] button')].find((e) => /^Load more/.test(e.textContent.trim())); if (!b) return false; let p = b.parentElement; while (p && !/(auto|scroll)/.test(getComputedStyle(p).overflowY)) p = p.parentElement; if (p) p.scrollTop = p.scrollHeight; return true; })()`);
        await wait(500);
        await both("inbox-notices", /^Load more/, ".main [data-group=notices]");
        if (s.notice) {
          await go(s.cobalt, { kind: "needs", notice: s.notice });
          await wait(1500);
          await both("notice-focus");
        }
      });
    }
    if (want("agents")) {
      await step("agents", async () => {
        await go(s.cobalt, { kind: "agent-discussions" });
        await wait(1500);
        await both("agent-activity");
      });
    }
    // Before the project's page, never after it: that page reads up to four pages of the project's open tasks
    // (Project.tsx), all of these, and the outcome would have none left to load.
    if (want("outcome")) {
      await step("outcome", async () => {
        await go(s.cobalt, { kind: "outcome", id: s.goal });
        await wait(1500);
        await app.run(`(() => { const b = [...document.querySelectorAll('.main button')].find((e) => /^Load more/.test(e.textContent.trim())); if (!b) return false; b.scrollIntoView({ block: 'center' }); return true; })()`);
        await wait(500);
        await both("outcome", /^Load more/, ".main");
      });
    }
    if (want("project")) {
      await step("project", async () => {
        await go(s.cobalt);
        await wait(2500);
        await both("project");
      });
    }
    if (want("thread")) {
      await step("thread", async () => {
        await go(s.cobalt, { kind: "thread", id: s.parent });
        await wait(2000);
        await both("thread-helpers");
      });
    }
    if (want("assistant")) {
      await step("assistant", async () => {
        await go(null, { kind: "assistant" });
        await wait(1500);
        await both("assistant");
        if (s.chat) {
          await go(null, { kind: "chat", channel: s.chat.channel, contact: s.chat.contact });
          await wait(1500);
          await both("channel-chat");
        } else notes.push(`${device}: assistant: the seed holds no contact conversation`);
      });
    }
    if (want("search")) {
      await step("search", async () => {
        await go(null);
        await app.run(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true, ctrlKey: true, bubbles: true })); window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true, ctrlKey: true, bubbles: true }));`);
        await wait(1200);
        await app.run(`(() => { const i = document.querySelector('.srw input'); if (!i) return false; i.focus(); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, 'Juniper task'); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
        await wait(1500);
        await both("search-tasks");
      });
    }
  } finally {
    await app.close();
  }
}
writeFileSync(join(out, "facts.json"), J({ facts, notes }, null, 1));
console.log(J({ shots: facts.length, notes }));
