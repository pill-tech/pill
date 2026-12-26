// Pictures for the Step 3 visual audit of PC-3 (pill.link cards in the In-app chat, Public pill.link shares and Active
// shared links): at a computer's 1440x900 with a mouse, an iPad's 834x1194 and a phone's 390x844 with a finger, in Ink
// (dark) and Paper (light). The chat runs on a stand-in conversation and stand-in cards (`__pill.inApp.standIn`,
// `__pill.inApp.cards`); the Assistant's Sharing page on its stand-in (`__pill.assistant.fixture`); a project's settings
// on the demo hub's own project, its ledger on stand-in cards of that project.
//
//   cards-price-stat     A price card (Copy link with its lock, ranges) and a stat card (spark, stats).
//   cards-compare-list   Compare (best pick; kept in the app: Share) and a checklist.
//   cards-timeline       A timeline (no expiry) and a donut breakdown.
//   cards-miniapp        A mini-app inline in its sandboxed frame; the desktop presses its first button and the action
//                        must reach the hub's stand-in (`__pill.inApp.cardActions`).
//   cards-miniapp-open   The mini-app expanded (Expand).
//   cards-preview        A picture preview and a report's table.
//   cards-share          Share as pill.link: expiry, password, Hide preview.
//   assistant-sharing    The Assistant's Sharing page: Public pill.link shares, Active shared links.
//   project-sharing      A project's settings: Sharing, the switch and its ledger.
//
// Each picture's page is read for what it must show; anything found is noted in notes.json and the script exits 1.
// SHOTS_DEVICES=desktop,phone and SHOTS_MODES=ink take only those.
// CHROME=… node test/in-app-cards-shots.mjs <folder>

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { DAY, cards, id, now } from "./cards-fixture.mjs";

const out = resolve(process.argv[2] ?? "in-app-cards-shots");
mkdirSync(join(out, "webp"), { recursive: true });
const J = JSON.stringify;
const wait = (ms = 500) => new Promise((r) => setTimeout(r, ms));
const notes = [];
const screens = [];

const ONLY = (process.env.SHOTS_DEVICES ?? "").split(",").filter(Boolean);
const MODES = (process.env.SHOTS_MODES ?? "ink,paper").split(",").filter(Boolean);
const DEVICES = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
].filter((d) => !ONLY.length || ONLY.includes(d.name));

// Sideways: the chat's log wider than its box; a card's own content past its edge; for the ledger, a drawn element past
// its edge (its rows' hover fill, a pseudo-element bleeding 8px into the gutter as the settings page's own rows' does,
// is meant and not counted).
const SIDEWAYS = `(() => { const d = document.documentElement; const out = d.scrollWidth > innerWidth + 1 ? ['page ' + d.scrollWidth + '>' + innerWidth] : []; for (const b of document.querySelectorAll('.u-sheet-b')) { if (b.scrollWidth > b.clientWidth + 1) out.push('sheet ' + b.scrollWidth + '>' + b.clientWidth); const t = b.querySelector('.iac-share-t'); if (t && t.getBoundingClientRect().top < b.getBoundingClientRect().top - 0.5) out.push('the name of the shared card is cut by its sheet'); } for (const l of document.querySelectorAll('.iac-log')) if (l.scrollWidth > l.clientWidth + 1) out.push('log ' + l.scrollWidth + '>' + l.clientWidth); for (const c of document.querySelectorAll('.iac-card')) if (c.scrollWidth > c.clientWidth + 1) out.push((c.dataset.card || c.className) + ' ' + c.scrollWidth + '>' + c.clientWidth); for (const c of document.querySelectorAll('.shl')) { const r = c.getBoundingClientRect(); const far = Math.max(r.right, ...[...c.querySelectorAll('*')].filter((e) => e.getClientRects().length).map((e) => e.getBoundingClientRect().right)); if (far > r.right + 1) out.push(c.className + ' ' + Math.round(far - r.left) + '>' + Math.round(r.width)); } return out; })()`;

// A card's quiet strip: one row, its first word in line with the card's title, and none of the metadata the owner took
// off (ask_01MADHHEGA4CB1K6J174MT4Z4F): no in-app badge, no type word over the title, no days left that are days away.
const QUIET = `(() => { const out = []; for (const c of document.querySelectorAll('.iac-card[data-card]')) { const n = c.dataset.card.slice(-2); const said = c.innerText; if (/in-app only|\\d+d left|No expiry/i.test(said)) out.push(n + ' says ' + /in-app only|\\d+d left|No expiry/i.exec(said)[0]); if (c.firstElementChild?.firstElementChild?.className !== 'iac-card-t') out.push(n + ' does not lead with its title'); const s = c.querySelector(':scope > .iac-card-acts'); if (!s) continue; const kids = [...s.children].map((k) => k.getBoundingClientRect()); const mid = (r) => (r.top + r.bottom) / 2; if (kids.some((r) => Math.abs(mid(r) - mid(kids[0])) > 2)) out.push(n + ' strip on two rows'); const t = c.querySelector('.iac-card-t').getBoundingClientRect().left; const w = s.firstElementChild.firstElementChild?.getBoundingClientRect().left ?? t; if (Math.abs(w - t) > 1) out.push(n + ' strip ' + Math.round((w - t) * 10) / 10 + 'px off its title'); } return out; })()`;

function feed() {
  const at = (min) => now - min * 60_000;
  const card = (c, min, extra = {}) => ({ message_id: `m-${c.card.id}`, side: "in", text: "", at: at(min), card: { id: c.card.id, title: c.card.title, view: c.card }, ...extra });
  const all = cards();
  return {
    rev: 9,
    thread: "thr_stand_in",
    typing: false,
    messages: [
      { message_id: "o1", side: "out", text: "How's ENBD doing this month? And my weight trend", at: at(60), read_at: at(59) },
      card(all[0], 58),
      card(all[1], 57.9),
      { message_id: "o2", side: "out", text: "Compare the three Marina flats, and send the grocery list", at: at(45), read_at: at(44) },
      card(all[2], 43),
      card(all[3], 42.9),
      { message_id: "o3", side: "out", text: "Where's my visa at? Also December spend so far", at: at(30), read_at: at(29) },
      card(all[4], 28),
      card(all[5], 27.9),
      { message_id: "o4", side: "out", text: "Run a lunch poll for the team", at: at(15), read_at: at(14) },
      card(all[6], 13),
      { message_id: "o5", side: "out", text: "Show me the new hero and the Q4 draft", at: at(6), read_at: at(5) },
      card(all[7], 4),
      card(all[8], 3.9),
    ],
    reactions: {},
  };
}

async function setup(app, d) {
  await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: d.width <= 600 });
  if (d.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
}
async function load(app, d, mode) {
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!__pill.inApp && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  if (d.finger) await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }, { name: "prefers-color-scheme", value: mode === "ink" ? "dark" : "light" }] });
  else await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: mode === "ink" ? "dark" : "light" }] });
  await app.run(`__pill.inApp.cards(${J({ cards: cards() })})`);
  await app.run(`__pill.inApp.standIn(${J({ feed: feed() })})`);
  await wait(300);
}
async function shot(app, d, mode, scene, check) {
  const file = `${d.name}-${mode === "ink" ? "dark" : "light"}-${scene}.png`;
  await wait(600);
  await app.shot(join(out, file));
  const g = await app.send("Page.captureScreenshot", { format: "webp", quality: 70, clip: { x: 0, y: 0, width: d.width, height: d.height, scale: Number(process.env.SHOTS_SCALE ?? (d.name === "phone" ? 1 : 0.6)) } });
  writeFileSync(join(out, "webp", file.replace(/\.png$/, ".webp")), Buffer.from(g.data, "base64"));
  const found = (await app.run(SIDEWAYS)).map((x) => `sideways: ${x}`);
  const seen = check ? await check(found) : {};
  screens.push({ file, ...seen, found });
  if (found.length) notes.push(`${file}: ${found.join("; ")}`);
}
const go = (app, place) => app.run(`__pill.go(${J(place)})`);
/** Whether a toast still shows: a drawn toast with its Dismiss (never the screen reader's words, kept and unseen). */
const TOAST_LEFT = `[...document.querySelectorAll('.u-toasts button[aria-label="Dismiss"]')].some((b) => { const r = b.getBoundingClientRect(); const t = b.closest('li') ?? b.parentElement; return r.width > 0 && r.height > 0 && r.bottom > 0 && r.top < innerHeight && Number(getComputedStyle(t).opacity) > 0.05; })`;
/** Every toast put away (its Dismiss pressed), so none is left over a page's picture. */
const noToasts = async (app) => {
  await app.run(`(() => { for (const b of document.querySelectorAll('.u-toasts button[aria-label="Dismiss"]')) b.click(); return true; })()`);
  await app.until(`!(${TOAST_LEFT})`, 8_000).catch(() => {});
};
const center = (app, n) => app.run(`(() => { const c = document.querySelector('[data-card="${id(n)}"]'); if (!c) return false; c.scrollIntoView({ block: 'center' }); return true; })()`);
const stripOf = (n) => `[...document.querySelectorAll('[data-card="${id(n)}"] .iac-card-acts button')].map((b) => b.textContent.trim())`;

for (const d of DEVICES) {
  const app = await openApp({ width: d.width, height: d.height, hover: !d.finger });
  try {
    await setup(app, d);
    for (const mode of MODES) {
      try {
        await load(app, d, mode);
        await go(app, { project: null, screen: { kind: "in-app" } });
        await app.until(`document.querySelectorAll('.iac .iac-card').length === 9 && !document.querySelector('.iac-card.wait')`, 20_000);

        await center(app, 1);
        await app.run(`(() => { const l = document.querySelector('.iac-log'); const c = document.querySelector('[data-card="${id(1)}"]'); l.scrollTop += c.getBoundingClientRect().top - l.getBoundingClientRect().top - 12; return true; })()`);
        await shot(app, d, mode, "cards-price-stat", async (found) => {
          const s = await app.run(`({ strip: ${stripOf(1)}, lock: document.querySelector('[data-card="${id(1)}"] .iac-card-b[aria-label="Copy link, password required"] use[href="#i-lock"]') !== null, open: document.querySelector('[data-card="${id(2)}"] .iac-card-acts use[href="#i-lock"]') === null, tabs: document.querySelectorAll('[data-card="${id(1)}"] .iac-q-tabs button').length, big: document.querySelector('[data-card="${id(1)}"] .iac-q-big')?.textContent, iframes: document.querySelectorAll('[data-card="${id(1)}"] iframe, [data-card="${id(2)}"] iframe').length, num: getComputedStyle(document.querySelector('[data-card="${id(1)}"] .iac-q-big')).fontVariantNumeric })`);
          if (J(s.strip) !== J(["Copy link", "Revoke"])) found.push(`price strip ${J(s.strip)}`);
          if (!s.lock) found.push("no lock on the guarded link");
          if (!s.open) found.push("a lock on an open link");
          found.push(...(await app.run(QUIET)));
          if (s.tabs !== 3) found.push(`ranges ${s.tabs}`);
          if (!/22\.85/.test(s.big ?? "")) found.push(`big ${J(s.big)}`);
          if (s.iframes) found.push("a quick card drawn in a frame");
          if (!/tabular-nums/.test(s.num)) found.push(`figures not tabular: ${s.num}`);
          return s;
        });

        await center(app, 3);
        await shot(app, d, mode, "cards-compare-list", async (found) => {
          const s = await app.run(`({ strip: ${stripOf(3)}, best: document.querySelector('[data-card="${id(3)}"] li.best .iac-q-on span')?.textContent, boxes: document.querySelectorAll('[data-card="${id(4)}"] .iac-q-box.done').length })`);
          if (J(s.strip) !== J(["Expand", "Share", "Revoke"])) found.push(`compare strip ${J(s.strip)}`);
          if (s.best !== "Silverene B") found.push(`best ${J(s.best)}`);
          if (s.boxes !== 2) found.push(`done ${s.boxes}`);
          return s;
        });

        await center(app, 5);
        await shot(app, d, mode, "cards-timeline", async (found) => {
          const s = await app.run(`({ now: document.querySelector('[data-card="${id(5)}"] li.now .iac-q-t')?.textContent, steps: document.querySelectorAll('[data-card="${id(5)}"] .iac-q-tl li').length, big: !!document.querySelector('[data-card="${id(5)}"] .iac-q-big'), arcs: document.querySelectorAll('[data-card="${id(6)}"] .iac-q-donut path').length })`);
          if (!/Application in review/.test(s.now ?? "")) found.push(`now ${J(s.now)}`);
          if (s.steps !== 5 || s.big) found.push(`timeline steps ${s.steps}, its current step said again over them: ${s.big}`);
          if (s.arcs !== 5) found.push(`arcs ${s.arcs}`);
          return s;
        });

        // A card's own insets hold against the kit's reset and the reply quote's class: its caption 14px in, its quick
        // card's body as wide as the card with no panel of its own.
        {
          const inset = await app.run(`(() => { const out = []; for (const c of document.querySelectorAll('.iac-card')) { const r = c.getBoundingClientRect(); for (const p of c.querySelectorAll('.iac-card-cap, .iac-card-t')) { const l = p.getBoundingClientRect().left - r.left + parseFloat(getComputedStyle(p).paddingLeft); if (l < 12) out.push(c.dataset.card + ' ' + p.className + ' ' + Math.round(l)); } for (const q of c.querySelectorAll('.iac-qc')) { const b = q.getBoundingClientRect(); if (Math.abs(b.width - r.width) > 2) out.push(c.dataset.card + ' body ' + Math.round(b.width) + '/' + Math.round(r.width)); if (getComputedStyle(q).backgroundColor !== 'rgba(0, 0, 0, 0)') out.push(c.dataset.card + ' body has a fill'); } } return out; })()`);
          for (const x of inset) notes.push(`${d.name} ${mode}: inset ${x}`);
        }
        // A finger's targets: every strip button and range tab 44px at the least.
        if (d.finger) {
          const small = await app.run(`[...document.querySelectorAll('.iac-card .iac-card-b, .iac-card .iac-q-tabs button, .iac-card .iac-frame-more')].filter((b) => b.getClientRects().length).map((b) => { const r = b.getBoundingClientRect(); return [b.textContent.trim() || b.getAttribute('aria-label'), Math.round(r.width), Math.round(r.height)]; }).filter(([, w, h]) => w < 44 || h < 44)`);
          for (const x of small) notes.push(`${d.name} ${mode}: under 44px ${J(x)}`);
        }
        await center(app, 7);
        await app.until(`(document.querySelector('[data-card="${id(7)}"] .iac-frame')?.getBoundingClientRect().height ?? 0) > 150`, 10_000).catch(() => {});
        await shot(app, d, mode, "cards-miniapp", async (found) => {
          const s = await app.run(`(() => { const f = document.querySelector('[data-card="${id(7)}"] iframe'); const r = f?.getBoundingClientRect(); return { sandbox: f?.getAttribute('sandbox'), src: f?.getAttribute('src'), srcdoc: f?.hasAttribute('srcdoc'), rect: r ? { x: r.x, y: r.y, w: r.width, h: r.height } : null, strip: ${stripOf(7)} }; })()`);
          if (s.sandbox !== "allow-scripts allow-forms") found.push(`sandbox ${J(s.sandbox)}`);
          // The app's sandbox host page, by its address on a channel of its own; never srcdoc (the app's own policy).
          if (!/^\/sandbox\/frame\.html#[0-9a-f]{24,64}$/.test(s.src ?? "") || s.srcdoc) found.push(`frame src ${J(s.src)} srcdoc ${s.srcdoc}`);
          if (!s.rect || s.rect.h < 150 || s.rect.h > 320) found.push(`frame height ${J(s.rect)}`);
          if (J(s.strip) !== J(["Expand", "Share", "Revoke"])) found.push(`mini-app strip ${J(s.strip)}`);
          // The desktop presses its first choice: the frame's action reaches the hub (the stand-in), by postMessage.
          // Frames load as they near the view (loading=lazy), and one further down taking its page's height moves the log
          // (held at its end): so the frame is found again where it is now, right before each press.
          if (!d.finger && mode === MODES[0] && s.rect) {
            s.presses = 0;
            s.actions = [];
            for (let i = 0; i < 3 && !s.actions.length; i++) {
              await app.run(`document.querySelector('[data-card="${id(7)}"] iframe').scrollIntoView({ block: 'center' }); true`);
              await wait(600);
              const r = await app.run(`(() => { const b = document.querySelector('[data-card="${id(7)}"] iframe').getBoundingClientRect(); return { x: b.x + b.width / 2, y: b.y + 62 }; })()`);
              for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: r.x, y: r.y, button: "left", clickCount: 1 });
              s.presses++;
              await wait(800);
              s.actions = await app.run(`__pill.inApp.cardActions()`);
            }
            if (J(s.actions) !== J([{ card: id(7), payload: { choice: "Zuma" } }])) found.push(`actions ${J(s.actions)} after ${s.presses} presses`);
          }
          return s;
        });

        await app.run(`[...document.querySelectorAll('[data-card="${id(7)}"] .iac-card-acts button')].find((b) => b.textContent.trim() === 'Expand').click()`);
        await app.until(`!!document.querySelector('.iac-card-sheet iframe')`, 8_000);
        await wait(800);
        await shot(app, d, mode, "cards-miniapp-open", async (found) => {
          const h = await app.run(`document.querySelector('.iac-card-sheet .iac-frame')?.getBoundingClientRect().height ?? 0`);
          // Expanded, the frame is its page's own height (1340df7: no dead space under a short page): said by the page
          // (not the 560 it has until then), and never under the 180 floor.
          if (h < 180 || h === 560) found.push(`expanded frame ${h}`);
          return { h };
        });
        await app.run(`document.querySelector('.iac-card-sheet .u-sheet-x')?.click()`);
        await app.until(`!document.querySelector('.iac-card-sheet')`, 5_000).catch(() => {});

        await center(app, 8);
        await app.run(`(() => { const l = document.querySelector('.iac-log'); l.scrollTop = l.scrollHeight; return true; })()`);
        await shot(app, d, mode, "cards-preview", async (found) => {
          const s = await app.run(`({ img: !!document.querySelector('[data-card="${id(8)}"] .iac-pic img'), rows: document.querySelectorAll('[data-card="${id(9)}"] .iac-tbl tbody tr').length, right: getComputedStyle(document.querySelector('[data-card="${id(9)}"] .iac-tbl td.r')).textAlign })`);
          if (!s.img) found.push("no picture");
          if (s.rows !== 5) found.push(`rows ${s.rows}`);
          if (s.right !== "end" && s.right !== "right") found.push(`figures not on the right: ${s.right}`);
          return s;
        });

        await center(app, 3);
        await app.run(`[...document.querySelectorAll('[data-card="${id(3)}"] .iac-card-acts button')].find((b) => b.textContent.trim() === 'Share').click()`);
        await app.until(`!!document.querySelector('.iac-share .u-seg')`, 8_000);
        await shot(app, d, mode, "cards-share", async (found) => {
          const t = await app.run(`document.querySelector('.iac-share')?.innerText ?? ''`);
          for (const want of ["Share as pill.link", "Expires", "7 days", "Password", "Hide preview", "Anyone with the link"]) if (!t.includes(want)) found.push(`share sheet: no ${want}`);
          return {};
        });
        // Shared: the strip turns to Copy link.
        await app.run(`[...document.querySelectorAll('.iac-share .u-sheet-f button')].find((b) => b.textContent.trim() === 'Share').click()`);
        await app.until(`${stripOf(3)}.includes('Copy link')`, 8_000).catch(() => notes.push(`${d.name} ${mode}: Share left no Copy link on the card`));

        // The Assistant's Sharing page.
        await app.run(`__pill.assistant.fixture({ inApp: true })`);
        await go(app, { project: null, screen: { kind: "assistant", tab: "lines", sel: "sharing" } });
        await app.until(`!!document.querySelector('.ln-shl .shl-r')`, 15_000);
        await noToasts(app);
        await shot(app, d, mode, "assistant-sharing", async (found) => {
          if (await app.run(TOAST_LEFT)) found.push("a toast left over the page");
          const s = await app.run(`({ text: document.querySelector('.asx .adp')?.innerText ?? '', rows: document.querySelectorAll('.ln-shl .shl-r').length, sw: !!document.querySelector('.asx .adp [role=switch]') })`);
          for (const want of ["Public pill.link shares", "Active shared links", "Copy", "Revoke"]) if (!s.text.includes(want)) found.push(`no ${want}`);
          // Public, live and of no project: price, stat, timeline, breakdown, picture, and the compare card shared above.
          if (s.rows !== 6) found.push(`ledger rows ${s.rows}`);
          if (!s.sw) found.push("no switch");
          return { rows: s.rows };
        });
        await app.run(`__pill.assistant.clear()`);

        // A project's settings: Sharing, on the demo hub's own project.
        const project = await app.run(`new Promise((done) => { const off = __pill.the().watchList({ kind: "project" }, (keys) => { if (keys.length) { off(); done(keys[0]); } }); setTimeout(() => done(null), 5000); })`);
        if (!project) {
          notes.push(`${d.name} ${mode}: the demo has no project`);
        } else {
          await app.run(`__pill.inApp.cards(${J({ cards: cards(project) })})`);
          await app.run(`location.hash = ${J(`#/settings/projects/${project}`)}; true`);
          await app.until(`!!document.querySelector('#pj-sh')`, 15_000).catch(() => notes.push(`${d.name} ${mode}: no Sharing on the project's page`));
          await app.run(`document.querySelector('#pj-sh')?.scrollIntoView({ block: 'start' }); true`);
          await app.until(`!!document.querySelector('.pj-shl .shl-r')`, 10_000).catch(() => {});
          await noToasts(app);
          await shot(app, d, mode, "project-sharing", async (found) => {
            if (await app.run(TOAST_LEFT)) found.push("a toast left over the page");
            const s = await app.run(`({ text: document.querySelector('#pj-sh')?.closest('section')?.innerText ?? '', rows: document.querySelectorAll('.pj-shl .shl-r').length })`);
            // The section's heading is an eyebrow (upper case on the desktop and the iPad): read case aside.
            for (const want of ["Sharing", "Public pill.link shares", "Active shared links"]) if (!s.text.toLowerCase().includes(want.toLowerCase())) found.push(`no ${want}`);
            if (s.rows !== 5) found.push(`project ledger rows ${s.rows}`);
            return { rows: s.rows };
          });
        }
      } catch (e) {
        notes.push(`${d.name} ${mode}: ${String(e?.message ?? e).slice(0, 400)}`);
        await app.shot(join(out, `${d.name}-${mode}-error.png`)).catch(() => {});
      }
    }
  } finally {
    await app.close();
  }
}

writeFileSync(join(out, "notes.json"), J({ notes, screens }, null, 2));
console.log(J({ notes, screens }, null, 2));
process.exit(notes.length ? 1 : 0);
