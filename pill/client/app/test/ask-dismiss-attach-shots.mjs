// The note an ask is dismissed with, for the UI gate's visual pass, in the real app on its demo hub: Desktop (1440x900,
// a mouse), Tablet (834x1194, a finger) and Phone (390x844, a finger), in Ink and Paper, each with the window as it
// opens, with a picture, a file and a reference on the note, while a file goes up beside one that failed, while the mic
// records, with the Attach window over it, on the phone with its keys up (upright, there with no line to the hub, and on
// its side), and the ask read later: on its own screen and as a card in a thread, with
// words that were dictated and with attachments alone. Not a test (`ask-dismiss-attach.test.mjs` is):
//
//   CHROME=… node test/ask-dismiss-attach-shots.mjs <folder> [--dist <built app>]
//
// Writes <folder>/png/*.png and <folder>/notes.json (anything missed).

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { J, cmd, escape, finger, rows, settle, sleep, stage, typeInto } from "./dictation-inputs-lib.mjs";

const args = process.argv.slice(2);
const distAt = args.indexOf("--dist");
const dist = distAt >= 0 ? resolve(args[distAt + 1]) : "";
const root = resolve(args.find((a, i) => !a.startsWith("--") && args[i - 1] !== "--dist") ?? "ask-dismiss-attach-shots");
const out = join(root, "png");
mkdirSync(out, { recursive: true });
process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "redpill" });

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
  // On its side: its keys up alone.
  ["phone-side", 844, 390, true],
];
const D = `document.querySelector('.akd')`;
const FIELD = `${D}.querySelector('.akd-n')`;
const OPEN = `(() => { const d = ${D}; return !!d && !!d.querySelector('.akd-keep') && d.getBoundingClientRect().height > 0; })()`;
const PICKER = `document.querySelector('.rfw .rfp, .rfw .rfs')`;
const view = (id) => `document.querySelector(${J(`.main.akv[data-ask="${id}"]`)})`;
const WORDS = "The venue moved, so this no longer applies. Ask again once the terrace is booked.";

/** A picture that reads as one: a dusk over a terrace, drawn in the page. */
const PICTURE = `(() => { const c = document.createElement('canvas'); c.width = 320; c.height = 240; const g = c.getContext('2d'); const s = g.createLinearGradient(0, 0, 0, 170); s.addColorStop(0, '#2d3a5e'); s.addColorStop(.6, '#c9785a'); s.addColorStop(1, '#f1c48a'); g.fillStyle = s; g.fillRect(0, 0, 320, 240); g.fillStyle = '#1e1b22'; g.fillRect(0, 170, 320, 70); for (let x = 12; x < 320; x += 26) g.fillRect(x, 146, 5, 28); g.fillRect(0, 144, 320, 5); return c.toDataURL('image/png'); })()`;
/** Files dropped on the note: \`["name", "type", a string or a data: URL]\`. */
const drop = (list) => `(async () => { const d = new DataTransfer(); for (const [name, type, what] of ${J(list)}) d.items.add(new File([what === 'PICTURE' ? await (await fetch(${PICTURE})).blob() : what], name, { type })); for (const t of ['dragenter', 'dragover', 'drop']) ${FIELD}.dispatchEvent(new DragEvent(t, { bubbles: true, cancelable: true, dataTransfer: d })); return true; })()`;
const dropRef = (ref) => `(() => { const d = new DataTransfer(); d.setData('application/x-pill-ref', ${J(J(ref))}); d.setData('text/plain', ${J(ref.title)}); for (const t of ['dragenter', 'dragover', 'drop']) ${FIELD}.dispatchEvent(new DragEvent(t, { bubbles: true, cancelable: true, dataTransfer: d })); return true; })()`;
/** One upload that fails as it starts, one that never ends, by name. */
const STAGED = `(() => { const p = __pill.the(); if (p.__shots) return true; p.__shots = true; const o = p.send.bind(p); p.send = (n, a, x) => { if (n.startsWith('attachment.upload') && window.__stuck) { const failed = JSON.stringify(a ?? {}).includes('floor-plan'); return { id: 'none', answer: failed ? Promise.resolve({ ok: false, reason: 'the hub is out of room for files' }) : new Promise(() => {}) }; } return o(n, a, x); }; return true; })()`;

/** Stops the app if this script is stopped. */
const stop = new AbortController();
process.once("SIGTERM", () => stop.abort());
const taken = [];
const missed = [];

for (const [name, width, height, touch] of VIEWS) {
  const app = await openApp({ width, height, hover: !touch, dist, signal: stop.signal });
  try {
    if (touch) await finger(app);
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, screenWidth: width, screenHeight: height, mobile: Math.min(width, height) <= 640 });
    const project = app.world.projects[0];
    const named = rows(app.hub, "project").find((p) => p.id === project).name;
    cmd(app.hub, "thread.create", { project, title: "Launch planning", harness: "claude-code" });
    const thread = rows(app.hub, "thread").find((t) => t.project === project && t.title === "Launch planning").id;
    const raise = (title) => {
      cmd(app.hub, "ask.raise", { thread, title, context: "The spring launch needs a venue and a name before Friday, when the events team closes bookings.", parts: [{ id: "day", kind: "choice", question: "Which day do we ship?", options: [{ id: "fri", label: "Friday", consequence: "Before the weekend." }, { id: "mon", label: "Monday", consequence: "A quieter start." }], recommended: "fri" }] });
      return rows(app.hub, "ask").find((a) => a.title === title).id;
    };
    const ask = raise("Pick the release day");
    const go = async (mode, hash) => {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}${hash}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
      await app.run(`document.fonts.ready.then(() => true)`);
    };
    const shot = async (state, mode) => {
      await sleep(500);
      const tag = `dismiss-note-${state}-${name}-${width}x${height}${touch ? "-coarse" : ""}-${mode === "ink" ? "dark" : "light"}`;
      const file = join(out, `${tag}.png`);
      await app.shot(file);
      taken.push(file);
      if (!(await app.run(`document.documentElement.scrollWidth <= innerWidth + 1`))) missed.push(`${tag}: the page scrolls sideways`);
    };
    const open = async (mode, id = ask) => {
      await go(mode, `#/p/${project}/needs/${id}`);
      await app.until(`!!${view(id)}?.querySelector('.akd-more')`, 20_000);
      await app.run(STAGED);
      // The address changes without a load, so what an earlier state staged is taken down here.
      await app.run(`(window.__stuck = false, true)`);
      await app.run(`(__pillDismiss.openDismiss({ ask: ${J(id)}, asker: 'Hive', blocking: false, settled: false, from: ${view(id)}.querySelector('.akd-more') }), true)`);
      await app.until(OPEN, 10_000);
    };
    const fill = async () => {
      await app.run(typeInto(FIELD, WORDS));
      await app.run(drop([["terrace-at-dusk.png", "image/png", "PICTURE"], ["bookings.csv", "text/csv", "day,venue\nFriday,Terrace\n"]]));
      await app.until(`${D}.querySelectorAll('.akfu-f[data-state="done"]').length === 2`, 20_000);
      await app.run(dropRef({ kind: "project", id: project, title: named }));
      await app.until(`!!${D}.querySelector('.akna-ref')`, 5_000);
    };
    // The keys up, as iOS has them, with a grey band where they stand; and down again.
    const keysUp = async (kb) => {
      await app.run(`(${FIELD}.focus(), true)`);
      await app.run(`(() => { Object.defineProperty(visualViewport, 'height', { configurable: true, get: () => innerHeight - ${kb} }); visualViewport.dispatchEvent(new Event('resize')); const k = document.createElement('div'); k.id = 'sim-kb'; k.setAttribute('popover', 'manual'); k.textContent = 'keyboard (simulated)'; k.style.cssText = 'position:fixed;inset:auto 0 0 0;width:100%;height:${kb}px;margin:0;padding:0;border:0;background:repeating-linear-gradient(180deg,#9a9da3 0 1px,#cfd2d7 1px 54px);display:grid;place-items:center;font:600 13px system-ui;color:#2a2b2e;pointer-events:none'; document.body.append(k); k.showPopover(); return true; })()`);
      await app.until(`document.documentElement.style.getPropertyValue('--kb') === '${kb}px' && Math.abs(${D}.getBoundingClientRect().bottom - (innerHeight - ${kb})) <= 1`, 10_000);
    };
    const keysDown = async () => {
      await app.run(`(() => { document.getElementById('sim-kb')?.remove(); delete visualViewport.height; visualViewport.dispatchEvent(new Event('resize')); return true; })()`);
      await app.until(`!parseFloat(document.documentElement.style.getPropertyValue('--kb') || '0')`, 10_000);
    };
    for (const mode of ["ink", "paper"]) {
      const step = async (state, does) => {
        try {
          await does();
          await shot(state, mode);
        } catch (e) {
          missed.push(`${state} ${name} ${mode}: ${String(e.message ?? e).slice(0, 300)}`);
        }
      };
      if (name === "phone-side") {
        await step("keyboard-side", async () => {
          await open(mode);
          await app.run(typeInto(FIELD, WORDS));
          await keysUp(200);
        });
        await keysDown();
        continue;
      }
      await step("open", () => open(mode));
      await step("attached", fill);
      if (name === "phone") {
        await step("keyboard", () => keysUp(336));
        await keysDown();
      }
      await step("recording", async () => {
        await stage(app, `${D}.querySelector('.akd-r')`, "recording");
        await app.until(`!!${D}.querySelector('.akd-r > .vcb')`, 5_000);
      });
      await step("picker", async () => {
        await escape(app);
        await app.until(`!${D}.querySelector('.vcb')`, 5_000);
        await app.run(`(${D}.querySelector('.akna-clip').click(), true)`);
        await app.until(`!!${PICKER}?.querySelector('[role=option]')`, 10_000);
      });
      await step("uploading", async () => {
        await open(mode);
        await app.run(typeInto(FIELD, WORDS));
        await app.run(`(window.__stuck = true, true)`);
        await app.run(drop([["terrace-at-dusk.png", "image/png", "PICTURE"], ["floor-plan.pdf", "application/pdf", "%PDF-1.4"]]));
        await app.until(`!!${D}.querySelector('.akfu-f[data-state="failed"]') && !!${D}.querySelector('.akfu-f[data-state="up"]')`, 20_000);
      });
      // No line to the hub: nothing is sent, and why is said over the buttons.
      if (name === "phone") {
        await step("keyboard-offline", async () => {
          await open(mode);
          await fill();
          await keysUp(336);
          await app.run(`(() => { const p = __pill.the(); for (const fn of p.statusListeners) fn({ ...p.status, line: 'offline' }); return true; })()`);
          await app.run(`(${D}.querySelector('.akd-go').click(), true)`);
          await app.until(`!!${D}.querySelector('.akd-er[role=alert]')`, 5_000);
        });
        await app.run(`(() => { const p = __pill.the(); for (const fn of p.statusListeners) fn(p.status); return true; })()`);
        await keysDown();
      }
      // Read later, dismissed as a person does it: from its card in a thread, with dictated words and all it carried; and
      // from its own screen, with attachments alone.
      const said = raise(`Pick the release day, ${mode}`);
      const alone = raise(`Name the launch, ${mode}`);
      cmd(app.hub, "thread.create", { project, title: `Discussing the day, ${mode}`, harness: "claude-code", ask: said });
      const about = rows(app.hub, "thread").find((t) => t.title === `Discussing the day, ${mode}`).id;
      const send = async () => {
        await app.run(`(${D}.querySelector('.akd-go').click(), true)`);
        await app.until(`!${OPEN} && !document.querySelector('.u-toast-item')`, 20_000);
      };
      const card = `document.querySelector('.th .th-ask article.ask')`;
      await step("read-later-card", async () => {
        await escape(app);
        await app.until(`!${OPEN}`, 10_000);
        await go(mode, `#/p/${project}/t/${about}`);
        await app.until(`!!${card}?.querySelector('.ask-dms')`, 20_000);
        await app.run(`(window.__stuck = false, ${card}.querySelector('.ask-dms').click(), true)`);
        await app.until(OPEN, 10_000);
        await fill();
        await app.run(typeInto(FIELD, ""));
        const mic = await stage(app, `${D}.querySelector('.akd-r')`, "recording");
        await settle(app, `__pill.dictation.stage(null, { who: ${J(mic)}, text: ${J(WORDS)} })`);
        await app.until(`${FIELD}.value === ${J(WORDS)}`, 5_000);
        await send();
        await app.until(`!!${card}?.querySelector('.akna-sent')`, 20_000);
        await app.run(`(${card}.scrollIntoView({ block: 'center' }), true)`);
      });
      await step("read-later", async () => {
        await go(mode, `#/p/${project}/needs/${said}`);
        await app.until(`!!${view(said)}?.querySelector('.akv-wd .akna-sent')`, 20_000);
      });
      await step("read-later-alone", async () => {
        await open(mode, alone);
        await fill();
        await app.run(typeInto(FIELD, ""));
        await send();
        await go(mode, `#/p/${project}/needs/${alone}`);
        await app.until(`!!${view(alone)}?.querySelector('.akv-wd .akna-sent')`, 20_000);
      });
    }
  } catch (e) {
    missed.push(`${name}: ${String(e.stack ?? e).slice(0, 400)}`);
  } finally {
    await app.close();
  }
}

writeFileSync(join(root, "notes.json"), J({ taken: taken.length, missed }, null, 2));
console.log(`shots: ${taken.length} taken, ${missed.length} missed`);
for (const m of missed) console.log(`missed: ${m}`);
process.exit(taken.length && !missed.length ? 0 : 1);
