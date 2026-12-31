// Pictures of Wave N5's gestures (UI Quality Gate L2/L3): a swipe back held part of the way (on a phone the pane follows
// the finger over the dimmed list behind it; on a tablet the pane stays and the edge's mark is drawn), a row swiped right (Pin and Unread) and left (More and Settle, or Snooze on
// an ask's row), on the sidebar, Agent Activity, a routine's runs and the Inbox. Phone 390x844 and tablet 834x1194 under a finger (coarse
// pointer); desktop 1440x900 with a mouse, at rest and hovered (no leading tray ever drawn there). The Inbox's list beside
// an open ask under a finger too: an iPad on its side (wide, 1366x1024) and a touch desktop (deskfinger, 1440x900). Ink
// (dark) and Paper (light). Not a test: what each picture measured is written to notes.txt beside it.
//
//   CHROME=… DEVICES=phone,tablet,wide,deskfinger,desktop ONLY='<regex>' node test/n5-gestures-shots.mjs <folder>

import { mkdirSync, writeFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "shots/n5-gestures");
mkdirSync(out, { recursive: true });
const ONLY = process.env.ONLY ? new RegExp(process.env.ONLY) : null;
const DEVICES = (process.env.DEVICES ?? "phone,tablet,wide,deskfinger,desktop").split(",");
const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const cmd = (hub, name, args, as) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), ...(as ? ["--as-thread-id", as] : []), "--data", hub]).toString());
const madeId = (out) => out?.result?.output?.row?.id ?? null;
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const notes = [];
const shots = [];

const LIST = ".col section[aria-label=Discussions]";
const ROWS = `${LIST} li.trw`;
/** Its scroller brought to it, clear of the phone's dock too (fixed over the column's foot, it would take the touch). */
const reveal = (el) => `((el) => { if (!el) return; let s = el.parentElement; while (s && !/(auto|scroll)/.test(getComputedStyle(s).overflowY)) s = s.parentElement; if (!s) return; const r = el.getBoundingClientRect(), b = s.getBoundingClientRect(); const d = document.querySelector('.u-dock')?.getBoundingClientRect(); const foot = d && d.height > 0 ? Math.min(b.bottom, d.top - 8) : b.bottom; if (r.bottom > foot) s.scrollTop += r.bottom - foot + 8; else if (r.top < b.top) s.scrollTop -= b.top - r.top + 8; })(${el})`;
/** What a picture shows, measured: the row's state, each tray's visible buttons and their boxes, the swipe back's state. */
const measure = (li) => `(() => {
  const o = {}; const l = ${li};
  const b = (e) => { const r = e.getBoundingClientRect(); return [Math.round(r.left), Math.round(r.right), Math.round(r.width), Math.round(r.height)]; };
  if (l) {
    const lr = l.getBoundingClientRect();
    o.sw = l.dataset.sw ?? null; o.dir = l.dataset.swDir ?? null; o.sx = l.style.getPropertyValue('--sx') || null;
    const vis = (sel) => [...l.querySelectorAll(sel)].filter((x) => x.checkVisibility({ visibilityProperty: true }) && x.getBoundingClientRect().width > 1).map((x) => [x.getAttribute('aria-label')?.split(' ').slice(0, 2).join(' '), ...b(x)]);
    o.lead = vis(':scope > .sw-lead button'); o.trail = vis(':scope > .ra button, :scope > .ra [data-slot=menu-trigger]');
    o.leadClear = o.lead.length ? Math.min(...o.lead.map((p) => p[1])) - Math.round(lr.left) : null;
    o.trailClear = o.trail.length ? Math.round(lr.right) - Math.max(...o.trail.map((p) => p[2])) : null;
    o.leadDisplay = l.querySelector(':scope > .sw-lead') ? getComputedStyle(l.querySelector(':scope > .sw-lead')).display : 'none (no tray)';
  }
  const a = document.querySelector('.app.r27');
  if (a?.dataset.swbActive) { const p = a.querySelector(':scope > [data-swb-pane]'); o.swb = { active: a.dataset.swbActive, x: p && p.style.transform, pane: p && b(p), peek: [...a.querySelectorAll(':scope > :is(.sh,.rail,.col)')].map((e) => getComputedStyle(e).display) }; }
  const m = document.querySelector('.u-swb:not([data-out])');
  if (m) o.mark = { armed: 'armed' in m.dataset, label: m.querySelector('.u-swb-l')?.textContent ?? null, box: b(m) };
  o.vw = innerWidth; o.mode = document.documentElement.dataset.mode;
  return o;
})()`;

function fingers(app) {
  const touch = (type, x, y) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y, id: 1 }] });
  const box = (el) => app.run(`(() => { const r = (${el}).getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height }; })()`);
  return {
    touch,
    /** A finger put down `x` (from the element's left; default its middle) and moved by dx; held unless `lift`. */
    async drag(el, dx, { x: at = null, steps = 10, lift = true } = {}) {
      // Again until it holds: for a second after a project is opened the column puts its own scroll back.
      for (let i = 0; i < 12; i++) {
        await app.run(reveal(el));
        await sleep(200);
        if (await app.run(`(() => { const e = ${el}; if (!e) return true; const r = e.getBoundingClientRect(); return e.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2)); })()`)) break;
      }
      const b = await box(el);
      const x = at === null ? b.x + b.w / 2 : b.x + at;
      const y = b.y + b.h / 2;
      await touch("touchStart", x, y);
      for (let i = 1; i <= steps; i++) {
        await touch("touchMove", x + (dx * i) / steps, y);
        await sleep(16);
      }
      if (lift) await touch("touchEnd");
      return () => touch("touchEnd");
    },
    async tapAt(x, y) {
      await touch("touchStart", x, y);
      await touch("touchEnd");
    },
  };
}

async function picture(app, name, li, wait = 450) {
  if (ONLY && !ONLY.test(name)) return;
  await sleep(wait);
  const m = await app.run(measure(li ?? "null"));
  const file = join(out, `${name}.png`);
  await app.shot(file);
  shots.push(file);
  notes.push(`${name}: ${J(m)}`);
  console.log(`SHOT ${name} ${J(m)}`);
}

const VIEWS = {
  phone: { device: "phone", w: 390, h: 844, touch: true },
  tablet: { device: "tablet", w: 834, h: 1194, touch: true },
  wide: { device: "wide", w: 1366, h: 1024, touch: true, split: true },
  deskfinger: { device: "deskfinger", w: 1440, h: 900, touch: true, split: true },
  desktop: { device: "desktop", w: 1440, h: 900, touch: false },
};

/** Closes any row left swiped, as a touch elsewhere does (kit/swipeRow.ts): a pointerdown outside it, which presses nothing. */
async function closeRows(app) {
  await app.run(`document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'touch' }))`);
  await app.until(`!document.querySelector('li[data-sw]:not([data-sw=close])')`, 5000).catch(() => {});
  await sleep(300);
}

// The app started anew for each mode: its demo threads settle as it runs, and a settled row has no Pin tray to picture.
for (const [key, mode] of DEVICES.flatMap((d) => ["ink", "paper"].map((m) => [d, m]))) {
  const v = VIEWS[key];
  const app = await openApp({ width: v.w, height: v.h, hover: !v.touch });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: v.w, height: v.h, deviceScaleFactor: 2, mobile: v.device === "phone" });
    if (v.touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const f = fingers(app);
    const project = app.world.projects[0];
    const threads = () => rows(app.hub, "thread");
    const asks = rows(app.hub, "ask").filter((a) => a.state === "open" && !a.for_hive && !a.held && a.thread);
    const ask = asks.find((a) => threads().find((t) => t.id === a.thread)?.project === project) ?? asks[0];
    const askProject = ask ? (threads().find((t) => t.id === ask.thread)?.project ?? null) : null;

    {
      const base = `${v.device}-${v.w}x${v.h}${v.touch ? "-coarse" : "-fine"}-${mode}`;
      if (v.touch) await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "any-hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-pointer", value: "coarse" }] });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === '${mode}' && !!document.querySelector('.col, .main')`, 30_000);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
      const names = await app.until(`(() => { const l = [...document.querySelectorAll(${J(`${ROWS} .row .one`)})].map((e) => e.textContent); return l.length >= 3 && l; })()`, 20_000);
      const title = names[0];
      const rowOf = `[...document.querySelectorAll(${J(ROWS)})].find((l) => l.querySelector('.row .one')?.textContent === ${J(title)})`;
      const tid = threads().find((t) => t.project === project && t.title === title)?.id;
      await sleep(600);
      try {
        if (!v.touch) {
          // A desktop: the column at rest, then a row hovered. No leading tray is ever drawn by a mouse.
          await picture(app, `${base}-sidebar-rest`, rowOf);
          const b = await app.run(`(() => { const r = (${rowOf}).querySelector('.row').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: b.x, y: b.y });
          await picture(app, `${base}-sidebar-hover`, rowOf);
          // A mouse drag right over the row: never a swipe.
          await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: b.x, y: b.y, button: "left", clickCount: 1 });
          for (let i = 1; i <= 8; i++) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: b.x + i * 15, y: b.y, button: "left" });
          await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: b.x + 120, y: b.y, button: "left", clickCount: 1 });
          notes.push(`${base} mouse drag right: ${J(await app.run(`({ sw: (${rowOf})?.dataset.sw ?? null, lead: getComputedStyle((${rowOf}).querySelector('.sw-lead')).display })`))}`);
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
          await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col, .main')`, 30_000);
          await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
          await app.until(`!!document.querySelector('.htl li.swr')`, 15_000).catch(() => {});
          const home = `document.querySelector('.htl li.swr')`;
          const hb = await app.run(`(() => { const l = ${home}; if (!l) return null; const r = l.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
          if (hb) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: hb.x, y: hb.y });
          await picture(app, `${base}-home-hover`, home);
          continue;
        }

        // Each screen on its own: one that fails is said and the next still runs, so every picture is taken anew.
        const section = async (name, fn) => {
          try {
            await fn();
          } catch (e) {
            notes.push(`SHOT-FAIL ${base}-${name} ${String(e.message ?? e).slice(0, 300)}`);
            console.log(`SHOT-FAIL ${base}-${name} ${String(e.message ?? e).slice(0, 300)}`);
            // Given up on with its finger still down: lifted, or the next section's touches are read as that one's.
            await f.touch("touchEnd").catch(() => {});
            await closeRows(app).catch(() => {});
          }
        };
        /** A row swiped by `dx` until it stands open (a few tries: a list still settling may take the first touch). */
        const swipeOpen = async (el, dx, opts = {}) => {
          const seen = [];
          const where = `({ at: location.hash, row: !!(${el}), sw: (${el})?.dataset.sw ?? null, dir: (${el})?.dataset.swDir ?? null, main: document.querySelector('.main, .th')?.className ?? null })`;
          for (let i = 0; i < 3; i++) {
            await closeRows(app);
            // Gone (a swipe that was none may have opened the row): said, with where the page stands, never a null's box.
            if (!(await app.run(`!!(${el})`))) break;
            await f.drag(el, dx, opts);
            const open = await app.until(`(${el})?.dataset.sw === 'open'`, 3000).then(() => true, () => false);
            if (open) return;
            seen.push(await app.run(where));
            await sleep(500);
          }
          throw new Error(`not open after ${seen.length} swipes: ${J(seen)} now ${J(await app.run(where))}`);
        };
        const toSidebar = async () => {
          await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
          await app.until(`!!(${rowOf})`, 15_000);
          await sleep(400);
        };

        // A routine's runs: Latest swiped open on Settle, then its thread settled elsewhere (it closes), then swiped again
        // as a new run starts (the new Latest at rest, the old one closed in History).
        await section("runs", async () => {
          const routine = madeId(cmd(app.hub, "routine.create", { scope: { kind: "project", project }, name: "Weekly look", when: { kind: "manual" }, does: { kind: "turn", text: "Go.", to: { kind: "new_thread" } } }));
          const start = (title) => madeId(cmd(app.hub, "thread.create", { project, title, origin: { kind: "routine", routine } }));
          start("Weekly look, 7 December");
          const run = start("Weekly look, 14 December");
          const runLi = (id) => `document.querySelector('.main .rtr[data-thread-id="${id}"]')?.closest('li')`;
          await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "runs", id: ${J(routine)} } })`);
          await app.until(`!!${runLi(run)}`, 20_000);
          await sleep(1200);
          await swipeOpen(runLi(run), -150);
          await picture(app, `${base}-runs-1-open`, runLi(run));
          cmd(app.hub, "thread.archive", { thread: run });
          await app.until(`${runLi(run)}?.dataset.held === 'settled'`, 10_000);
          await picture(app, `${base}-runs-2-settled`, runLi(run), 900);
          cmd(app.hub, "thread.unarchive", { thread: run });
          await app.until(`!!${runLi(run)} && ${runLi(run)}.dataset.held !== 'settled'`, 10_000);
          await swipeOpen(runLi(run), -150);
          const next = start("Weekly look, 21 December");
          await app.until(`!!${runLi(next)}`, 10_000);
          await picture(app, `${base}-runs-3-new-run`, runLi(next), 900);
          await closeRows(app);
        });

        // The Inbox's list beside an open ask: another ask's row swiped left (Snooze) and right, the open ask's own row
        // swiped left, and a Settled ask's (More and Restore).
        if (v.split) {
          await section("split", async () => {
            const p = madeId(cmd(app.hub, "project.create", { name: "Office move" }));
            const by = madeId(cmd(app.hub, "thread.create", { project: p, title: "Plan the office move" }));
            const raise = (title, context, does) => {
              cmd(app.hub, "ask.raise", { thread: by, title, context, parts: [{ kind: "approve", action: title, does, where: "The booking page", undo: "Cancel within a day." }] }, by);
              return rows(app.hub, "ask").find((a) => a.title === title)?.id;
            };
            const van = raise("Book the van for Friday", "The move is on Friday and the van has to be booked today.", "Books a long van from 9:00 to 17:00.");
            const boxes = raise("Order forty packing boxes", "Forty boxes cover the desks and the shelves.", "Orders forty boxes for Wednesday.");
            const done = madeId(cmd(app.hub, "thread.create", { project: p, title: "Hand-off notes" }));
            cmd(app.hub, "outcome.propose", { title: "Hand-off notes sent" }, done);
            const away = rows(app.hub, "ask").find((a) => a.thread === done)?.id;
            cmd(app.hub, "thread.archive", { thread: done });
            const askLi = (id) => `document.querySelector('.main.akn li.swr[data-ask-id="${id}"]')`;
            await app.run(`__pill.go({ project: ${J(p)}, screen: { kind: "needs" } })`);
            await app.until(`(document.querySelectorAll('.gp h2 .fw[aria-expanded=false]').forEach((b) => b.click()), [${[van, boxes, away].map(askLi).join(",")}].every(Boolean))`, 20_000);
            await app.run(`${askLi(van)}.querySelector(':scope > .ar').click()`);
            await app.until(`!!document.querySelector('.app.ib-on > .main.akv')`, 15_000);
            await sleep(900);
            await picture(app, `${base}-split-rest`, askLi(boxes));
            for (const [name, id, dx] of [["left", boxes, -150], ["right", boxes, 110], ["open-row-left", van, -150], ["settled-left", away, -150]]) {
              await swipeOpen(askLi(id), dx, { x: dx < 0 ? 200 : 120 });
              await picture(app, `${base}-split-${name}`, askLi(id));
              await closeRows(app);
            }
          });
          continue;
        }

        // The sidebar's row: swiped right and let go open (Pin and Unread); held further, its long swipe's reach; swiped
        // left (More and Settle, as before).
        await section("sidebar", async () => {
          await toSidebar();
          await swipeOpen(rowOf, 110);
          await picture(app, `${base}-sidebar-right`, rowOf);
          await closeRows(app);
          const lift = await f.drag(rowOf, Math.round(v.w * 0.62), { lift: false, steps: 14 });
          await app.until(`'swFull' in (${rowOf}?.dataset ?? {})`, 3000).catch(() => {});
          await picture(app, `${base}-sidebar-right-full`, rowOf, 150);
          // Back under the mark before letting go, so nothing is pinned.
          await f.touch("touchMove", (await app.run(`(${rowOf}).getBoundingClientRect().left`)) + 30, await app.run(`(() => { const r = (${rowOf}).getBoundingClientRect(); return r.top + r.height / 2; })()`));
          await sleep(30);
          await lift();
          await closeRows(app);
          await swipeOpen(rowOf, -150, { x: (await app.run(`(${rowOf}).getBoundingClientRect().width`)) - 24 });
          await picture(app, `${base}-sidebar-left`, rowOf);
          await closeRows(app);
          // Held further: Settle's long swipe, then back under its mark, so nothing is settled.
          const end = await app.run(`(${rowOf}).getBoundingClientRect().width`);
          const far = v.device === "phone" ? Math.round(v.w * 0.7) : 200;
          const up = await f.drag(rowOf, -far, { x: end - 24, lift: false, steps: 14 });
          await app.until(`'swFull' in (${rowOf}?.dataset ?? {})`, 3000);
          await picture(app, `${base}-sidebar-left-full`, rowOf, 150);
          await f.touch("touchMove", (await app.run(`(${rowOf}).getBoundingClientRect().right`)) - 40, await app.run(`(() => { const r = (${rowOf}).getBoundingClientRect(); return r.top + r.height / 2; })()`));
          await sleep(30);
          await up();
          await closeRows(app);
        });

        // A swipe back held part of the way (~45% of the pane): on a phone over the list behind it; on a tablet, whose
        // sidebar is on screen already, nothing moves and the edge's mark says let go goes back (shell/swipeBack.ts).
        await section("swipeback", async () => {
          if (!tid) throw new Error("no thread for the row");
          await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(tid)} } })`);
          await app.until(`!!document.querySelector('.app.r27 > .th') && !document.querySelector('.app.r27[data-swb-active]')`, 15_000);
          await sleep(700);
          const pane = await app.run(`(() => { const r = document.querySelector('.app.r27 > .th').getBoundingClientRect(); return { x: r.left, w: r.width }; })()`);
          // From the screen's own left edge (shell/swipeBack.ts `EDGE_PX`), over the sidebar on a tablet.
          const x0 = 6;
          await f.touch("touchStart", x0, Math.round(v.h / 2));
          for (let i = 1; i <= 12; i++) {
            await f.touch("touchMove", x0 + Math.round((pane.w * 0.45 * i) / 12), Math.round(v.h / 2));
            await sleep(16);
          }
          if (v.device === "phone") await app.until(`document.querySelector('.app.r27')?.dataset.swbActive === 'drag'`, 3000);
          else {
            await app.until(`!!document.querySelector('.u-swb[data-armed]:not([data-out])')`, 3000);
            const at = await app.run(`(() => { const a = document.querySelector('.app.r27'); return { swb: a.dataset.swbActive ?? null, x: a.querySelector(':scope > .th').getBoundingClientRect().left }; })()`);
            if (at.swb !== null || Math.abs(at.x - pane.x) > 1) throw new Error(`a tablet's pane moved under the swipe: ${J(at)}, at rest ${pane.x}`);
          }
          await picture(app, `${base}-swipeback-mid`, null, 120);
          // Back to the edge before letting go: it springs home, nothing goes back.
          await f.touch("touchMove", x0 + 4, Math.round(v.h / 2));
          await sleep(30);
          await f.touch("touchEnd");
          await app.until(`!document.querySelector('.app.r27[data-swb-active], .u-swb')`, 3000).catch(() => {});
        });

        // Agent Activity's two-line rows: swiped right and left, then one whose thread settles while it stands open on Pin
        // and Unread (it closes).
        {
          // A row of its own for each, followed by its id: the list sorts itself again as its threads run, so the first row
          // swiped is soon another.
          const agentRow = (title) => {
            const hive = rows(app.hub, "role").find((r) => r.project_role === "hive" && r.scope?.project === project)?.id;
            const from = threads().find((t) => t.project === project && t.role === hive && t.state !== "archived")?.id;
            const made = madeId(cmd(app.hub, "thread.create", { project, title, role: hive }, from));
            return { made, own: `document.querySelector('.main.ags li.ags-r2[data-id="${made}"]')` };
          };
          await section("agents-settled", async () => {
            const { made, own } = agentRow("Nightly rebuild notes");
            await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "agent-discussions" } })`);
            await app.until(`!!${own}`, 20_000);
            await sleep(1200);
            await swipeOpen(own, 110);
            await picture(app, `${base}-agents-settled-1-open`, own);
            cmd(app.hub, "thread.archive", { thread: made });
            await app.until(`${own}?.querySelector('.ags-w')?.textContent === 'Settled'`, 10_000);
            await picture(app, `${base}-agents-settled-2-after`, own, 900);
            await closeRows(app);
          });
          await section("agents", async () => {
            const { own: ag } = agentRow("Weekly build notes");
            await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "agent-discussions" } })`);
            await app.until(`!!${ag}`, 20_000);
            // The page lays out its rows as their threads come: a moment for it to stand still.
            await sleep(1200);
            await swipeOpen(ag, 110);
            await picture(app, `${base}-agents-right`, ag);
            await closeRows(app);
            await swipeOpen(ag, -150, { x: (await app.run(`(${ag}).getBoundingClientRect().width`)) - 24 });
            await picture(app, `${base}-agents-left`, ag);
            await closeRows(app);
          });
        }

        // The Inbox: an open ask's row swiped right (Pin and Unread for its thread) and left (Snooze alone).
        if (ask)
          await section("inbox", async () => {
            await app.run(`__pill.go({ project: ${J(askProject)}, screen: { kind: "needs" } })`);
            const askLi = `([...document.querySelectorAll('.main li.swr[data-ask-id]:not(.akd-st)')].find((l) => l.dataset.askId === ${J(ask.id)}) ?? document.querySelector('.main li.swr[data-ask-id]:not(.akd-st)'))`;
            // A closed group is opened by one click, then given time to be drawn: pressed again too soon, it shuts.
            for (let i = 0; ; i++) {
              await sleep(900);
              if (await app.run(`!!(${askLi})`)) {
                await sleep(600);
                if (await app.run(`!!(${askLi})`)) break;
              }
              if (i >= 12) throw new Error(`no ask row held: ${J(await app.run(`({ at: location.hash, main: document.querySelector('.main')?.className ?? null, rows: [...document.querySelectorAll('.main li')].slice(0, 6).map((l) => l.className), groups: [...document.querySelectorAll('.gp h2')].map((h) => [h.textContent, h.querySelector('.fw')?.getAttribute('aria-expanded') ?? null]) })`))}`);
              await app.run(`(document.querySelectorAll('.gp h2 .fw[aria-expanded=false]').forEach((b) => b.click()), true)`);
            }
            await swipeOpen(askLi, 110);
            await picture(app, `${base}-inbox-right`, askLi);
            await closeRows(app);
            // From its title, not its end: an open ask's tick stands at the row's end and keeps the touch.
            await swipeOpen(askLi, -150, { x: 120 });
            await picture(app, `${base}-inbox-left`, askLi);
            await closeRows(app);
          });

        // A tablet's list alone, no ask beside it: a Settled ask's row swiped left (More and Restore, at the row's end).
        if (v.device === "tablet")
          await section("inbox-settled", async () => {
            const p = madeId(cmd(app.hub, "project.create", { name: "Office move" }));
            const done = madeId(cmd(app.hub, "thread.create", { project: p, title: "Hand-off notes" }));
            cmd(app.hub, "outcome.propose", { title: "Hand-off notes sent" }, done);
            const away = `document.querySelector('.main.akn li.akd-st.swr[data-ask-id="${rows(app.hub, "ask").find((a) => a.thread === done)?.id}"]')`;
            cmd(app.hub, "thread.archive", { thread: done });
            await app.run(`__pill.go({ project: ${J(p)}, screen: { kind: "needs" } })`);
            await app.until(`(document.querySelectorAll('.gp h2 .fw[aria-expanded=false]').forEach((b) => b.click()), !!${away})`, 20_000);
            await sleep(900);
            await picture(app, `${base}-inbox-settled-rest`, away);
            await swipeOpen(away, -150, { x: 200 });
            await picture(app, `${base}-inbox-settled-left`, away);
            await closeRows(app);
          });
      } catch (e) {
        notes.push(`SHOT-FAIL ${base} ${String(e.message ?? e).slice(0, 300)}`);
        console.log(`SHOT-FAIL ${base} ${String(e.message ?? e).slice(0, 300)}`);
      }
    }
  } finally {
    await app.close();
  }
}
writeFileSync(join(out, "notes.txt"), notes.join("\n") + "\n");
console.log(`SHOTS_DONE ${shots.length} FAILS ${notes.filter((n) => n.startsWith("SHOT-FAIL")).length}`);
