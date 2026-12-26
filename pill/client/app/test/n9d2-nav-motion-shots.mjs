// Wave N9d-2, going somewhere, pictured in the real app (a demo hub, Chrome) for the UI quality gate's Layer 3 pack:
// Desktop 1440x900 (a mouse), Tablet 834x1194 and Phone 390x844 (a finger), each Dark and Light. Every scene is a strip
// (`strips/…png`): one move frozen at moments of its time, left to right, every part of it at that same moment, exactly
// as the member sees it then (n9d-motion-lib.mjs `HOLD`); then the whole screen at rest (`…-settled.png`). What moved, on
// what, for how long and by which properties goes to notes.txt, FAIL lines first; exits 1 on a FAIL or a scene missed.
//
//   CHROME=… node test/n9d2-nav-motion-shots.mjs <folder> [desktop|tablet|phone] [scene] [ink|paper]

import { mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { TRACKPAD_FLAGS } from "./message-actions-geometry.mjs";
import { CLEAN, HOLD, LIST_STILL } from "./n9d-motion-lib.mjs";

const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "shots/n9d2-nav-motion");
const pick = (i) => (process.argv[i] && process.argv[i] !== "all" ? process.argv[i] : null);
const [onlyDevice, onlyScene, onlyMode] = [pick(3), pick(4), pick(5)];
// (A name on two lines, close to, at one and one and a quarter device pixels to one too: there words are smoothed in colour.)
mkdirSync(join(out, "strips"), { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const checks = [];
const notes = [];
const missed = [];

// `pad`: the tablet again with its keyboard's trackpad, in a Chrome of its own (both pointers are said as it starts), for
// the one scene a finger never sees.
for (const [device, width, height, finger, pad, scale] of [
  ["desktop", 1440, 900, false],
  ["desktop", 1440, 900, false, false, 1],
  ["desktop", 1440, 900, false, false, 1.25],
  ["tablet", 834, 1194, true],
  ["tablet", 834, 1194, false, true],
  ["phone", 390, 844, true],
]) {
  if (onlyDevice && onlyDevice !== device) continue;
  const app = await openApp({ width, height, hover: !finger && !pad, realistic: true, ...(scale ? { scale } : {}), ...(pad ? { chrome: TRACKPAD_FLAGS } : {}) });
  const check = (what, ok, got) => checks.push(`${ok ? "PASS" : "FAIL"} ${what}${ok ? "" : ` (got ${J(got)})`}`);
  try {
    if (finger) {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const m = (n, v) => ({ name: n, value: v });
      await app.send("Emulation.setEmulatedMedia", { features: [m("hover", "none"), m("pointer", "coarse"), m("any-hover", "none"), m("any-pointer", "coarse")] });
    }
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: HOLD });
    const project = app.world.projects[0];
    const threads = rows(app.hub, "thread").filter((t) => t.project === project && t.state !== "archived").map((t) => t.id);
    const pages = rows(app.hub, "wiki_page").filter((p) => p.project === project && !p.archived).map((p) => p.slug);

    for (const mode of ["ink", "paper"]) {
      if (onlyMode && onlyMode !== mode) continue;
      const theme = mode === "ink" ? "dark" : "light";
      const tag = `${device}-${width}x${height}${scale ? `@${scale}x` : ""}-${theme}`;
      const load = async () => {
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
        await app.until(`document.documentElement.dataset.mode === ${J(mode)} && typeof __pill !== 'undefined' && !!window.__hold && !!document.querySelector('.app.r27')`, 30_000);
        await app.run(`document.fonts.ready.then(() => true)`);
        await wait(1500);
      };
      await load();
      const go = async (where, until) => {
        await app.run(`(__pill.go(${J(where)}), true)`);
        await app.until(until, 20_000);
        await wait(800);
      };
      const picture = async (clip) => (await app.send("Page.captureScreenshot", { format: "png", ...(clip ? { clip: { ...clip, scale: 1 } } : {}) })).data;
      const boxOf = (expr, pad = 8) => app.run(`(() => { const r = (${expr}).getBoundingClientRect(); const x = Math.max(0, r.left - ${pad}), y = Math.max(0, r.top - ${pad}); return { x, y, width: Math.min(innerWidth, r.right + ${pad}) - x, height: Math.min(innerHeight, r.bottom + ${pad}) - y }; })()`);
      /** One move as a strip. `press`: page code naming what is pressed; `clip`: what is pictured (a box, or page code). */
      const strip = async (name, press, clip, { shares = [0, 0.08, 0.2, 0.45, 1], rest = true, mark = true, grows = "", cols = 0, late = 0, hover = !finger } = {}) => {
        const at = await app.run(`(() => { const r = (${press}).getBoundingClientRect(); return { x: r.left + Math.min(r.width / 2, 60), y: r.top + r.height / 2 }; })()`);
        if (hover) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at });
        await wait(250);
        const box = typeof clip === "string" ? await boxOf(clip) : (clip ?? { x: 0, y: 0, width, height });
        const before = await picture(box);
        const n = await app.run(`__hold(() => { (${press}).click(); })`);
        // What is read a moment after the press: held with the rest once it is drawn.
        if (late) await wait(late);
        const frames = [before];
        let said = [];
        for (const s of shares) {
          said = await app.run(`__seek(${Math.min(s, 0.999)})`);
          if (frames.length === 1) notes.push(`${tag} ${name}: ${n} moving: ${said.slice(0, 14).join(" | ")}${said.length > 14 ? ` | +${said.length - 14}` : ""}`);
          await wait(40);
          frames.push(await picture(box));
        }
        const marks = await app.run(`document.querySelectorAll('[data-u-mark="mark"]').length`);
        await app.run(`__let()`);
        check(`${tag} ${name}: it moves`, n > 0, n);
        if (mark) check(`${tag} ${name}: its mark glides`, marks > 0, { marks, said });
        if (grows) check(`${tag} ${name}: what grows is in the pictures`, said.some((a) => a.split(" ").includes(grows)), said);
        const sheet = await app.run(`(async () => {
          const f = ${J(frames)}; const bs = await Promise.all(f.map(async (d) => createImageBitmap(await (await fetch('data:image/png;base64,' + d)).blob())));
          const g = 12, w = bs[0].width, h = bs[0].height; const cols = ${cols} || (w > 900 ? 2 : w > 500 ? 3 : bs.length), rowsN = Math.ceil(bs.length / cols);
          const c = new OffscreenCanvas(cols * w + (cols + 1) * g, rowsN * h + (rowsN + 1) * g), x = c.getContext('2d');
          x.fillStyle = '#7a7c74'; x.fillRect(0, 0, c.width, c.height);
          bs.forEach((b, i) => x.drawImage(b, g + (i % cols) * (w + g), g + Math.floor(i / cols) * (h + g)));
          const buf = new Uint8Array(await (await c.convertToBlob({ type: 'image/png' })).arrayBuffer());
          let s = ''; for (let i = 0; i < buf.length; i += 32768) s += String.fromCharCode(...buf.subarray(i, i + 32768)); return btoa(s);
        })()`);
        writeFileSync(join(out, "strips", `${tag}-${name}.png`), Buffer.from(sheet, "base64"));
        await wait(700);
        const left = await app.run(CLEAN);
        check(`${tag} ${name}: nothing left once settled`, left.ok, left);
        if (rest) writeFileSync(join(out, `${tag}-${name}-settled.png`), Buffer.from(await picture(), "base64"));
      };
      const TWO = "thread, a name on two lines";
      const scene = async (what, fn) => {
        if ((onlyScene && !what.includes(onlyScene)) || (what === TWO ? finger : pad || scale)) return;
        try {
          await fn();
        } catch (e) {
          missed.push(`${tag}: ${what}: ${String(e.message ?? e).slice(0, 400)}`);
          writeFileSync(join(out, `${tag}-${what.replace(/\W+/g, "-")}-missed.png`), Buffer.from(await picture(), "base64"));
          await load().catch(() => null);
        }
      };
      const row = (name) => `[...document.querySelectorAll('.col .row')].find((b) => b.getClientRects().length && b.querySelector('.one')?.textContent.trim() === ${J(name)})`;
      const tile = (i) => `document.querySelectorAll('.rail > button[data-project]')[${i}]`;

      if (device !== "phone") {
        const SIDE = { x: 0, y: 0, width: device === "desktop" ? 720 : 620, height: 560 };
        await scene("project", async () => {
          await go({ project, screen: { kind: "none" } }, `!!${tile(3)}`);
          await strip("project-switch", tile(3), null, { cols: device === "desktop" ? 2 : 3 });
          await strip("project-switch-rail", tile(1), { x: 0, y: 40, width: 330, height: 420 }, { rest: false });
        });
        await scene("sidebar", async () => {
          await go({ project, screen: { kind: "runs" } }, `!!${row("Wiki")}`);
          await strip("sidebar-routines-to-wiki", row("Wiki"), SIDE);
          await strip("sidebar-wiki-to-inbox", row("Inbox"), SIDE, { rest: false });
        });
        await scene("thread", async () => {
          await go({ project, screen: { kind: "thread", id: threads[0] } }, `!!document.querySelector('.th .msgs')`);
          const other = `[...document.querySelectorAll('.col li.trw > .row:not([aria-current])')].filter((b) => b.getClientRects().length)[2]`;
          await app.until(`!!${other} && !!document.querySelector('.col li.trw > .row[aria-current]')`, 15_000);
          await strip("thread-switch", other, null, { cols: device === "desktop" ? 2 : 3 });
          // The row's own end, close to: the mark goes under its actions as under the rest of it, from beside it and from far.
          const drawn = `[...document.querySelectorAll('.col li.trw > .row')].filter((b) => b.getClientRects().length)`;
          for (const [name, off] of [["thread-row", 1], ["thread-row-far", 4]]) {
            // The demo's threads go on working: what is pressed is the row itself, once the list has stood still.
            await app.run(LIST_STILL);
            if (await app.run(`!${drawn}.slice(0, -${off}).some((b) => b.hasAttribute('aria-current'))`)) await app.run(`(${drawn}[2].click(), true)`), await wait(1200), await app.run(LIST_STILL);
            await app.run(`(window.__to = ${drawn}[${drawn}.findIndex((b) => b.hasAttribute('aria-current')) + ${off}], window.__to.scrollIntoView({ block: 'center' }), true)`);
            await wait(300);
            const [f, c] = [await boxOf(`window.__to`, 0), await boxOf(`document.querySelector('.col li.trw > .row[aria-current]')`, 0)];
            const top = Math.max(0, Math.min(f.y, c.y) - 16);
            await strip(name, `window.__to`, { x: f.x - 8, y: top, width: f.width + 16, height: Math.min(height - top, Math.abs(f.y - c.y) + f.height + 48) }, { rest: false, cols: off > 1 ? 4 : 2, shares: [0, 0.06, 0.12, 0.25, 0.5, 0.8, 1] });
          }
        });
        // The actions stand over its first line alone; on an iPad, under its trackpad.
        await scene(TWO, async () => {
          await go({ project, screen: { kind: "thread", id: threads[0] } }, `!!document.querySelector('.th .msgs')`);
          // Two threads of its own that never take a turn, so that neither moves; gone again for the next mode.
          const made = ["Vendor shortlist", "Compare the three vendor quotes and write up which one we should take on for the new office"].map((title) => cmd(app.hub, "thread.create", { project, title, harness: "claude-code" }).result.output.row.id);
          const [from, two] = made.map((id) => `document.querySelector('.col li.trw[data-row-id="${id}"] > .row')`);
          await app.until(`!!${from}?.getClientRects().length && ${two}?.querySelector('.one').getBoundingClientRect().height > 30`, 10_000);
          for (const r of [two, from]) await app.run(`(${r}.click(), true)`), await wait(1200);
          await app.run(LIST_STILL);
          await app.run(`(${two}.scrollIntoView({ block: 'center' }), true)`);
          await wait(300);
          const [w, v] = [await boxOf(two, 0), await boxOf(from, 0)];
          const top = Math.max(0, Math.min(w.y, v.y) - 16);
          await strip("thread-row-two-lines", two, { x: w.x - 8, y: top, width: w.width + 16, height: Math.max(w.y + w.height, v.y + v.height) - top + 16 }, { rest: false, cols: 2, shares: [0, 0.06, 0.12, 0.25, 0.5, 0.8, 1] });
          const over = await app.run(`(() => { const r = ${two}.getBoundingClientRect(), a = ${two}.parentElement.querySelector(':scope > .ra').getBoundingClientRect(); return [Math.round(a.height), a.width > 40, r.height > a.height + 4, a.left >= r.left && a.right <= r.right]; })()`);
          check(`${tag} thread-row-two-lines: its actions are on it, over its first line, inside its end`, J(over) === J([pad ? 44 : 32, true, true, true]), over);
          for (const id of made) cmd(app.hub, "thread.archive", { thread: id });
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 1, y: 1 });
        });
        await scene("inbox", async () => {
          const other = `[...document.querySelectorAll('.main.akn li.akr:not(.akr-op) > .ar')].filter((b) => b.getClientRects().length)`;
          await go({ project: null, screen: { kind: "needs" } }, `${other}.length > 3`);
          if (device !== "desktop") return void notes.push(`${tag} inbox: an ask opens in the list's place at this width`);
          await app.run(`(${other}[0].click(), true)`);
          await app.until(`!!document.querySelector('.main.akn .akr-op')`, 10_000);
          await wait(1200);
          await strip("inbox-item", `${other}[2]`, { x: 280, y: 0, width: 1000, height: 760 });
        });
        await scene("task", async () => {
          const by = {};
          for (const i of rows(app.hub, "item")) if (i.project === project && i.outcome && !["dropped", "closed"].includes(i.state)) (by[i.outcome] ??= []).push(i.id);
          const [outcome, items] = Object.entries(by).sort((a, b) => b[1].length - a[1].length)[0];
          await go({ project, screen: { kind: "outcome", id: outcome, item: items[0] } }, `!!document.querySelector('.main.tko')`);
          const other = `[...document.querySelectorAll('.tko .pn.ls .ar.ot:not([aria-current])')].find((b) => b.getClientRects().length)`;
          if (await app.run(`!!${other}`)) await strip("outcome-task", other, device === "desktop" ? { x: 280, y: 0, width: 1000, height: 760 } : null, { cols: device === "desktop" ? 0 : 3 });
          else notes.push(`${tag} task: a task opens in the list's place at this width`);
        });
        await scene("board", async () => {
          const channel = `[...document.querySelectorAll('.ab-tree .ab-li')].filter((b) => b.getClientRects().length)[2]`;
          await go({ project, screen: { kind: "board" } }, `!!${channel} && document.querySelectorAll('.ab-log .ab-row').length > 3`);
          if (device !== "desktop") return void notes.push(`${tag} board: its channels are a sheet over the messages at this width`);
          await strip("board-channel", channel, null, { mark: false, late: 500, cols: 2 });
        });
        await scene("settings", async () => {
          await go({ project: null, screen: { kind: "settings-page", area: "general" } }, `document.querySelectorAll('.us-side-row').length > 4`);
          await strip("settings-area", `document.querySelectorAll('.us-side-row')[4]`, SIDE);
          // A project's page is long: its sections are listed under its row, and go as it is left.
          const areas = `[...document.querySelectorAll('.us-side .us-side-row')].filter((b) => b.getClientRects().length)`;
          await go({ project: null, screen: { kind: "settings-page", area: "projects", path: [project] } }, `document.querySelectorAll('.us-side-sub').length >= 4 && ${areas}.some((b) => b.hasAttribute('aria-current'))`);
          await app.run(`(window.__to = ${areas}[${areas}.findIndex((b) => b.hasAttribute('aria-current')) + 1], __to.scrollIntoView({ block: 'center' }), true)`);
          await wait(300);
          await strip("settings-long-page", "__to", { ...SIDE, height: height - 60 }, { rest: false });
        });
        await scene("wiki", async () => {
          await go({ project, screen: { kind: "wiki", slug: pages[0] } }, `!!document.querySelector('.wk-doc')`);
          const other = `[...document.querySelectorAll('.wk-nav .wk-row:not([aria-current])')].filter((b) => b.getClientRects().length).at(-1)`;
          if (await app.run(`!!${other}`)) await strip("wiki-doc", other, `document.querySelector('.wk-app')`);
          else notes.push(`${tag} wiki: its list is a sheet at this width`);
        });
      } else {
        const tab = (t) => `document.querySelector('.u-dock [data-tab="${t}"]')`;
        await scene("dock", async () => {
          await go({ project: null, screen: { kind: "none" } }, `!!${tab("needs")}`);
          await strip("dock-home-to-inbox", tab("needs"), null);
          await strip("dock-pill", tab("home"), `document.querySelector('.u-dock')`, { rest: false, cols: 1 });
        });
        await scene("more", async () => {
          await go({ project: null, screen: { kind: "needs" } }, `!!${tab("more")}`);
          await app.run(`(${tab("more")}.click(), true)`);
          const files = `[...document.querySelectorAll('.u-more-b')].find((b) => /Files/.test(b.textContent))`;
          await app.until(`!!${files}`, 5000);
          await wait(500);
          await strip("dock-more-to-files", files, null);
        });
        await scene("project", async () => {
          await go({ project: null, screen: { kind: "none" } }, `!!${tile(1)}`);
          await strip("project-switch", tile(1), null);
        });
      }
      if (device === "desktop") await scene("sent", async () => {
        const RTE = `[...document.querySelectorAll('.app.r27 > :is(.main, .th) .comp .rte')].find((e) => e.getClientRects().length)`;
        await go({ project: null, screen: { kind: "none" } }, `!!${RTE}`);
        await app.run(`(${RTE}.focus(), true)`);
        await app.send("Input.insertText", { text: "Plan a quiet weekend away, two nights, by train." });
        await app.until(`!${RTE}.hasAttribute('data-empty')`, 5000);
        // Its hand is on the composer, as a member's is; the thread is made by the hub before its bubble is drawn. The
        // demo's machine is paused meanwhile: it takes the message in a moment, and the hub's copy, which stands still,
        // would be drawn in the bubble's place before the first picture.
        const machine = JSON.parse(readFileSync(join(dirname(app.hub), "node.json"), "utf8")).node;
        const pid = Number(readdirSync("/proc").find((d) => {
          try {
            return /^\d+$/.test(d) && readFileSync(`/proc/${d}/cmdline`, "utf8").split("\0").includes(machine);
          } catch {
            return false; // Gone, or not ours to read.
          }
        }));
        if (!pid) throw new Error("the demo's machine was not found to pause");
        process.kill(pid, "SIGSTOP");
        try {
          await strip("sent-from-home", `${RTE}.closest('.comp').querySelector('.snd')`, { x: 330, y: 0, width: 1110, height: 900 }, { mark: false, grows: "me-b", rest: false, cols: 2, late: 600 });
        } finally {
          process.kill(pid, "SIGCONT");
        }
      });
      await scene("tabs", async () => {
        await go({ project: null, screen: { kind: "assistant" } }, `document.querySelectorAll('.atabs [role=tab]').length > 1`);
        await strip("assistant-tabs", `[...document.querySelectorAll('.atabs [role=tab]')].find((b) => b.getAttribute('aria-selected') !== 'true')`, { x: device === "desktop" ? 340 : device === "tablet" ? 300 : 0, y: 0, width: device === "phone" ? 390 : 520, height: 420 }, { mark: false, rest: false });
      });
    }
  } finally {
    await app.close();
  }
}
const lines = [...checks.filter((c) => c.startsWith("FAIL")), ...missed.map((m) => `MISSED ${m}`), ...checks.filter((c) => !c.startsWith("FAIL")), "", ...notes];
writeFileSync(join(out, "notes.txt"), `${lines.join("\n")}\n`);
console.log(lines.join("\n"));
process.exit(missed.length || checks.some((c) => c.startsWith("FAIL")) ? 1 : 0);
