// Pictures of Wave S3c for looking at by eye (UI Quality Gate L3, #25955 Layer 1 inventory): a device holding a bounded
// working set, on a hub that narrows pages (`threads_page_filters`). Seeded past one page of each list, then the device
// starts cold (its copy let go) on a project, so Home holds its first few threads alone. The seven surfaces:
//   1. ⌘K: a settled thread older than any first page found by its title on the hub, and a kind alone's Load more;
//   2. Settings → Access "Which threads": a channel's (ReachSection) and a place's (LReachSection), with Load more;
//   3. a contact's chat: one with a single conversation, and one past a page scrolled back to its oldest message (the
//      chat has no button: earlier conversations come in as it nears its top);
//   4. a routine's threads: one with a few (no Show more) and one past a page (Show more);
//   5. an outcome's Check-ins fold: hidden Hive check-ins read from the hub, with Load more;
//   6. a thread whose turn opened a discussion with Hive, settled in another project: its line, paired;
//   7. the column's Discussions with a thread another thread started, and Load more: more discussions than the hub sends
//      of the place on screen (`WORKING_SET_ACTIVE_PLACE_MOST`, 150, crates/sync/src/mirror.rs).
// Desktop 1440x900, tablet 834x1194 and phone 390x844 (both touch, coarse pointer), Ink (dark) and Paper (light), PNG.
// Not a test: a step the build lacks is noted, and its picture taken as the screen stands; so is a paging control a
// picture is there to show and does not. Each picture's facts (Load more and Show earlier/more drawn, their heights, how
// many of the long chat's conversations are drawn, the page's width against the window's) go to `facts.json`.
// CHROME=… node test/s3c-paging-shots.mjs <folder>

import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { openAppWithRoom as openApp } from "./browser.mjs";
import { reloadCold } from "./cold-device.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const cmd = (hub, name, args, thread) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", hub]).toString());
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const made = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? null;
const out = resolve(process.argv[2] ?? "shots/s3c-paging");
mkdirSync(out, { recursive: true });
const notes = [];
const facts = [];
const wait = (ms = 600) => new Promise((r) => setTimeout(r, ms));
const only = (process.env.S3C_SURFACES ?? "").split(",").filter(Boolean);
const want = (s) => only.length === 0 || only.includes(s);
const devices = (process.env.S3C_DEVICES ?? "desktop,tablet,phone").split(",");
const two = (i) => String(i + 1).padStart(2, "0");
/** Past the 150 of the place on screen the hub sends a cold device, so the column still has some to load. */
const DISCUSSIONS = 190;
/** Past the 50 conversations one page of a contact's chat holds. */
const TRIPS = 60;
const ROWAN = "+1 415 555 0199";

async function seed(app) {
  const hub = app.hub;
  const cobalt = rows(hub, "project").find((p) => p.name === "Cobalt")?.id;
  const tried = (what, fn) => {
    try {
      return fn();
    } catch (e) {
      notes.push(`seed: ${what}: ${String(e.message ?? e).slice(0, 200)}`);
      return null;
    }
  };
  const id = (name, args, as) => tried(name, () => made(cmd(hub, name, args, as)));
  // A contact with more conversations than a page holds, made first so Home's first listed threads are others'.
  const rowan = tried("contact.add", () => cmd(hub, "contact.add", { name: "Rowan", addresses: [{ channel: "iMessage", address: ROWAN, kind: "phone" }] })?.result?.output?.contact) ?? rows(hub, "contact").find((c) => c.name === "Rowan")?.id;
  // Each says something, or the chat has nothing to draw: written into its transcript by the demo's node (as
  // group-chat-seed.mjs does), so no turn is woken. One at a time, so the chat reads in their order.
  const place = rows(hub, "place").find((p) => p.name === "This Mac")?.id;
  for (let i = 0; i < TRIPS && rowan; i++) {
    const thread = id("thread.create", { title: `Rowan trip ${two(i)}`, harness: "claude-code", place, origin: { kind: "channel", channel: "iMessage", contact: rowan } });
    if (!thread) continue;
    const entries = [`Trip ${two(i)}: can you look at trains for the weekend?`, `Trip ${two(i)}: back by Sunday evening if we can`].map((text) => ({ kind: "message", from: { kind: "thread", thread }, text, via: "iMessage", via_from: { kind: "phone", address: ROWAN } }));
    try {
      const said = await fetch(`http://127.0.0.1:${app.port}/__demo/say`, { method: "POST", body: J({ thread, entries }) });
      if (!said.ok) notes.push(`seed: Rowan trip ${two(i)} said nothing: ${said.status} ${(await said.text()).slice(0, 200)}`);
    } catch (e) {
      notes.push(`seed: Rowan trip ${two(i)} said nothing: ${String(e.message ?? e).slice(0, 200)}`);
    }
  }
  const noor = rows(hub, "contact").find((c) => c.name === "Noor")?.id ?? null;
  // ⌘K: settled Home threads past any first page, then open ones newer than every conversation.
  const settled = [];
  for (let i = 0; i < 70; i++) settled.push(id("thread.create", { title: `Juniper settled ${two(i)}`, harness: "claude-code" }));
  for (const t of settled) if (t) tried("thread.archive", () => cmd(hub, "thread.archive", { thread: t }));
  for (let i = 0; i < 70; i++) id("thread.create", { title: `Juniper open ${two(i)}`, harness: "claude-code" });
  // Routines: one past a page of threads, one with a few.
  const routine = (name) => {
    tried("routine.create", () => cmd(hub, "routine.create", { scope: { kind: "project", project: cobalt }, name, when: { kind: "every", interval: 86_400_000 }, does: { kind: "turn", text: name, to: { kind: "new_thread" } }, settings: { ends: { kind: "never" } } }));
    return rows(hub, "routine").find((r) => r.name === name)?.id ?? null;
  };
  const busyRoutine = routine("Juniper digest");
  const quietRoutine = routine("Juniper weekly");
  for (let i = 0; i < 60 && busyRoutine; i++) id("thread.create", { project: cobalt, title: `Juniper digest ${two(i)}`, harness: "claude-code", origin: { kind: "routine", routine: busyRoutine } });
  for (let i = 0; i < 2 && quietRoutine; i++) id("thread.create", { project: cobalt, title: `Juniper weekly ${two(i)}`, harness: "claude-code", origin: { kind: "routine", routine: quietRoutine } });
  // An outcome's hidden Hive check-ins, past a page.
  const goal = id("outcome.create", { project: cobalt, title: "Juniper launch" });
  for (let i = 0; i < 70 && goal; i++) id("thread.create", { project: cobalt, title: "Hive check-in", harness: "claude-code", origin: { kind: "hub", why: "Hive check-in", hidden: true, scope: { kind: "outcome", outcome: goal } } });
  // A Home thread whose turn opens a discussion; the discussion it started, in Cobalt, settled; and one still open
  // (a thread another started, in the column's Discussions), with more of Cobalt's discussions than the
  // hub sends of the place on screen.
  const lead = id("thread.create", { title: "Juniper lead", harness: "claude-code" });
  const review = lead ? id("thread.create", { project: cobalt, title: "Cobalt launch review", harness: "claude-code", origin: { kind: "thread", thread: lead } }) : null;
  if (review) tried("thread.archive", () => cmd(hub, "thread.archive", { thread: review }));
  for (let i = 0; i < DISCUSSIONS; i++) id("thread.create", { project: cobalt, title: `Cobalt discussion ${String(i + 1).padStart(3, "0")}`, harness: "claude-code" });
  if (lead) id("thread.create", { project: cobalt, title: "Cobalt follow-up", harness: "claude-code", origin: { kind: "thread", thread: lead } });
  return { cobalt, goal, rowan, noor, busyRoutine, quietRoutine, lead };
}

/** What a picture shows: the paging controls drawn, their words and heights, the busy marks, the page against the window. */
const factsOf = `(() => {
  const vis = (e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0; };
  const pagers = [...document.querySelectorAll('button, [role=option]')].filter((e) => vis(e) && /^(Load more|Loading|Show earlier|Show more|Show all)/.test(e.textContent.trim()));
  const doc = document.documentElement;
  return {
    pagers: pagers.map((e) => [e.textContent.trim().slice(0, 24), Math.round(e.getBoundingClientRect().height)]),
    trips: new Set([...document.querySelectorAll('.trx .bu')].map((e) => /Trip (\\d+):/.exec(e.textContent)?.[1]).filter(Boolean)).size,
    busy: document.querySelectorAll('[aria-busy=true]').length,
    nothing: [...document.querySelectorAll('*')].some((e) => vis(e) && e.children.length === 0 && /^(No results|Nothing found)$/.test(e.textContent.trim())),
    overflowX: doc.scrollWidth > doc.clientWidth + 1,
    ws: !!window.__pill?.the?.().workingSetActive,
    filters: !!window.__pill?.the?.().threadsPageFilters,
  };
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
   * selector for the part of the page that holds it), so a button elsewhere could not pass for it. None of the pictures
   * checked here draws a second one.
   */
  const both = async (name, shows, within) => {
    for (const mode of ["ink", "paper"]) {
      // The ground with the mode, as the app sets both (src/theme.ts): the wordmark is drawn by the ground.
      await app.run(`(() => { const s = document.querySelector('.scr.app'); if (s) s.dataset.mode = ${J(mode)}; const root = document.documentElement; root.dataset.mode = root.dataset.ground = ${J(mode)}; })()`);
      await wait(350);
      await app.shot(join(out, `s3c-${device}-${name}-${mode}.png`));
      const seen = await app.run(factsOf);
      facts.push({ device, name, mode, ...seen });
      if (shows && !(await drawn(shows, within))) notes.push(`${device}: ${name} (${mode}): no ${shows} drawn in ${within}`);
    }
  };
  /** Scrolls the nearest scroller of the first control whose words match to its end, so the control is in the picture. */
  const toControl = (re, within = "document") =>
    app.run(`(() => { const b = [...${within}.querySelectorAll('button, [role=option]')].find((e) => ${re}.test(e.textContent.trim())); if (!b) return false; b.scrollIntoView({ block: 'center' }); return true; })()`);
  try {
    const s = await seed(app);
    if (touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const go = async (project, screen = { kind: "none" }) => {
      await app.run(`__pill.go({ project: ${J(project)}, screen: ${J(screen)} })`);
      await wait(1200);
    };
    // Start cold on Cobalt: the copy this device kept is let go, so the hub sends a working set (Home's first few alone).
    await go(s.cobalt);
    await reloadCold(app);
    await app.until(`!!window.__pill?.the?.().status?.caughtUp`, 30_000);
    notes.push(`${device}: workingSetActive=${await app.run(`window.__pill.the().workingSetActive`)} threadsPageFilters=${await app.run(`window.__pill.the().threadsPageFilters`)}`);
    const drawer = async () => {
      if (device === "phone") await app.run(`(() => { const b = document.querySelector('.pgh .u-cr-it[data-parent]>.u-cr-a, .mh .ib[aria-label=Menu], [aria-label="Open menu"]'); b?.click(); return !!b; })()`);
      await wait(600);
    };
    if (want("search")) {
      await step("search", async () => {
        await go(null);
        await app.run(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true, ctrlKey: true, bubbles: true })); window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true, ctrlKey: true, bubbles: true }));`);
        await wait(1200);
        await app.run(`(() => { const i = document.querySelector('.srw input'); if (!i) return false; i.focus(); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, 'juniper settled 0'); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
        await wait(2000);
        await both("search-title");
        // A kind alone: its Show all, then Show more until the hub's Load more.
        await app.run(`(() => { const i = document.querySelector('.srw input'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, 'juniper settled'); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
        await wait(1500);
        for (let i = 0; i < 6; i++) {
          const label = await app.run(`(() => { const m = [...document.querySelectorAll('.rr.mo')].at(-1); if (!m) return null; const t = m.textContent.trim(); if (/^Load more/.test(t)) return t; m.click(); return t; })()`);
          if (!label || /^Load more/.test(label)) break;
          await wait(900);
        }
        await toControl(/^(Load more|Show more)/);
        await wait(400);
        await both("search-load-more", /^Load more/, ".srw");
        await app.run(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
        await wait(500);
      });
    }
    if (want("access")) {
      await step("access-channel", async () => {
        await go(null, { kind: "assistant", tab: "lines", sel: "line:iMessage" });
        await wait(1500);
        const crow = `[...(document.querySelector('.lnacc')?.querySelectorAll('.u-list > li') ?? [])].find((li) => li.querySelector('.u-row-n')?.textContent.trim() === 'Personal & Home')`;
        await app.until(`!!${crow}?.querySelector('select')`, 20_000);
        await app.run(`(() => { const s = ${crow}.querySelector('select'); s.value = 'only'; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
        await wait(2500);
        await toControl(/^Load more/);
        await wait(400);
        await both("access-channel-threads", /^Load more/, ".u-sheet");
        await app.run(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
        await wait(500);
      });
      await step("access-place", async () => {
        await go(null, { kind: "settings-page", area: "places" });
        await wait(1500);
        const placeRow = `[...document.querySelectorAll('.us-page section[data-sec-name="Other machines"] .us-rows > li')][0]`;
        await app.until(`!!${placeRow}`, 15_000);
        await app.run(`${placeRow}.querySelector('button.us-row').click()`);
        await wait(1500);
        const row = `[...document.querySelectorAll('.us-page section[data-sec-name="Access"] .us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === 'Personal & Home')`;
        await app.until(`!!${row}?.querySelector('select')`, 15_000);
        await app.run(`(() => { const s = ${row}.querySelector('select'); s.value = 'only'; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
        await wait(2500);
        await toControl(/^Load more/);
        await wait(400);
        await both("access-place-threads", /^Load more/, ".u-sheet");
        await app.run(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
        await wait(500);
      });
    }
    if (want("chat")) {
      await step("chat", async () => {
        if (s.noor) {
          await go(null, { kind: "chat", channel: "iMessage", contact: s.noor });
          await wait(2500);
          await both("chat-one-page");
        } else notes.push(`${device}: chat: the seed holds no Noor`);
        if (s.rowan) {
          await go(null, { kind: "chat", channel: "iMessage", contact: s.rowan });
          await wait(3000);
          // Back to the first message by hand, a wheel up at a time: the chat reads on by itself only a few times in a row
          // (`MAX_AUTO_BURSTS`), and the conversations past its first page are the hub's to send.
          const first = `[...document.querySelectorAll('.trx .bu')].some((e) => e.textContent.includes('Trip 01:'))`;
          for (let i = 0; i < 80 && !(await app.run(first)); i++) {
            await app.run(`(() => { const t = document.querySelector('.trx'); if (!t) return false; t.scrollTop = 0; t.dispatchEvent(new WheelEvent('wheel', { deltaY: -120, bubbles: true })); return true; })()`);
            await wait(250);
          }
          if (!(await app.run(first))) notes.push(`${device}: chat: the oldest message was not reached`);
          await app.run(`(() => { const t = document.querySelector('.trx'); if (t) t.scrollTop = 0; return !!t; })()`);
          await wait(500);
          await both("chat-past-a-page");
        }
      });
    }
    if (want("runs")) {
      await step("runs", async () => {
        for (const [name, r, ...shows] of [["runs-few", s.quietRoutine], ["runs-past-a-page", s.busyRoutine, /^Show more/, ".main"]]) {
          if (!r) {
            notes.push(`${device}: runs: no routine for ${name}`);
            continue;
          }
          await go(s.cobalt, { kind: "runs", id: r });
          await wait(2500);
          await toControl(/^Show more/);
          await wait(400);
          await both(name, ...shows);
        }
      });
    }
    if (want("checkins")) {
      await step("checkins", async () => {
        if (!s.goal) return void notes.push(`${device}: checkins: no outcome`);
        await go(s.cobalt, { kind: "outcome", id: s.goal });
        await wait(2500);
        await app.run(`(() => { const f = document.querySelector('.tkci'); const h = f?.querySelector('[aria-expanded=false]'); h?.click(); return !!f; })()`);
        await wait(800);
        for (let i = 0; i < 4; i++) {
          const more = await app.run(`(() => { const b = [...document.querySelectorAll('.tkci button')].find((e) => /^Show \\d+ more/.test(e.textContent.trim())); b?.click(); return !!b; })()`);
          if (!more) break;
          await wait(500);
        }
        await toControl(/^Load more/, "(document.querySelector('.tkci') ?? document)");
        await wait(400);
        await both("checkins", /^Load more/, ".tkci");
      });
    }
    if (want("thread")) {
      await step("thread", async () => {
        if (!s.lead) return void notes.push(`${device}: thread: no lead thread`);
        await go(null, { kind: "thread", id: s.lead });
        await wait(1200);
        const sent = await app.run(`__pill.the().send("thread.send", { thread: ${J(s.lead)}, text: "show me a discussion line" }).answer`);
        if (!sent?.ok) notes.push(`${device}: thread: send refused: ${J(sent).slice(0, 200)}`);
        await app.until(`[...document.querySelectorAll('.th *')].some((e) => e.children.length === 0 && /Opened a discussion with Hive/.test(e.textContent))`, 30_000).catch(() => notes.push(`${device}: thread: no discussion line drawn`));
        await wait(800);
        await both("thread-discussion-line");
      });
    }
    if (want("sidebar")) {
      await step("sidebar", async () => {
        const list = ".col > section:not(.tfl):is([aria-label=Discussions],[aria-label=Threads])";
        await go(s.cobalt);
        await drawer();
        await app.run(`(() => { const all = document.querySelector(${J(`${list} [data-more-toggle=expand]`)}); all?.click(); return true; })()`);
        await wait(1500);
        await app.run(`(() => { const b = [...document.querySelectorAll('.col .row.mo')].find((e) => /^(Load more|Loading)/.test(e.textContent.trim())); if (!b) return false; let s = b.parentElement; while (s && !/(auto|scroll)/.test(getComputedStyle(s).overflowY)) s = s.parentElement; if (s) s.scrollTop = s.scrollHeight; return true; })()`);
        await wait(600);
        await both("sidebar-discussions", /^Load more/, list);
      });
    }
  } finally {
    await app.close();
  }
}
writeFileSync(join(out, "facts.json"), J({ facts, notes }, null, 1));
console.log(J({ shots: facts.length, notes }));
