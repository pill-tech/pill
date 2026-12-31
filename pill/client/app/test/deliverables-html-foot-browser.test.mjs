// An HTML app an agent made (a workout timer whose Pause and Reset stand at its very foot), on the real app against a
// real hub, in a real Chrome: a desktop, a tablet and a phone, in Dark and Light.
//
//   - Nothing of the app's lies over the page: at every width, and zoomed, what a press on its last line reaches is the page
//     (zoomed, or the bar that pans it).
//   - Where the line of tools has no room for the zoom (a phone, a narrow Side Panel) the zoom has a row of its own under
//     the page, a 1px rule between them. Anywhere else there is no row: the page runs to the foot.
//   - Where that row is the last line on the glass (a phone's Compare, a tablet's Side Panel) it is clear of the home bar.
//     In an ask, mid-page, it keeps no such room.
//
//   HTML_FOOT_SHOTS=<folder> keeps the pictures (for design polish and sign-off).

import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, hubRead, registerKept, rows, uploadKept } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const SHOTS = process.env.HTML_FOOT_SHOTS ?? "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });

const S = "section.dlv:not([data-placement=inline])";
const $ = (sel) => `document.querySelector(${J(sel)})`;
const FRAME = `${S} .dla-html-live iframe.vfr`;
/** The one of these that is drawn. */
const shown = (sel) => `[...document.querySelectorAll(${J(sel)})].find((e) => e.getClientRects().length)`;
const COARSE = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];
const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
  { name: "tablet", width: 834, height: 1194, touch: true, mobile: false },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true },
];

const NAME = "FitPulse.html";
const appHtml = (accent) => `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>FitPulse</title><style>
*{box-sizing:border-box}html,body{height:100%}body{margin:0;display:flex;flex-direction:column;font:16px/1.4 "Liberation Sans",Arial,sans-serif;color:#15201b;background:#f3f6f1}
main{flex:1;min-height:0;overflow:auto;padding:24px}h1{margin:0 0 4px;font-size:26px}p{margin:0;color:#55635b}.t{margin:28px 0;font-size:72px;font-weight:650;font-variant-numeric:tabular-nums;text-align:center}
ol{margin:0;padding:0;list-style:none;display:grid;gap:8px}li{display:flex;justify-content:space-between;padding:12px 16px;border-radius:12px;background:#fff}
footer{display:flex;gap:12px;padding:12px 16px;background:#fff}button{flex:1;height:48px;border:0;border-radius:24px;font:600 16px "Liberation Sans",Arial,sans-serif;background:${accent};color:#fff}button+button{background:#dfe6e0;color:#15201b}
</style></head><body><main><h1>FitPulse</h1><p>Interval 3 of 8</p><div class="t" id="t">00:42</div><ol><li><span>Squats</span><b>12</b></li><li><span>Plank</span><b>45 s</b></li><li><span>Lunges</span><b>16</b></li><li><span>Push-ups</span><b>10</b></li></ol></main>
<footer><button id="p">Pause</button><button id="r">Reset</button></footer><script>let s=42,on=true;const d=()=>t.textContent="00:"+String(s).padStart(2,"0");p.onclick=()=>{on=!on;p.textContent=on?"Pause":"Resume"};r.onclick=()=>{s=42;d()};</script></body></html>`;

function seed(hub) {
  const project = rows(hub, "project")[0]?.id ?? null;
  const title = `FitPulse ${Date.now().toString(36)}`;
  cmd(hub, "thread.create", { project, title, harness: "claude-code" });
  const thread = rows(hub, "thread").find((t) => t.title === title)?.id;
  assert.ok(thread, "the thread");
  const id = registerKept(hub, { project, thread, name: NAME, mime: "text/html", bytes: Buffer.from(appHtml("#2f6f5e")) });
  const bytes = Buffer.from(appHtml("#345c9c"));
  cmd(hub, "deliverable.commit_revision", { deliverable: id, content_ref: { kind: "attachment", attachment: uploadKept(hub, NAME, "text/html", bytes) }, sha256: createHash("sha256").update(bytes).digest("hex"), byte_size: bytes.length, summary: "Blue buttons", expect_head: hubRead(hub, "deliverables.get", { deliverable: id }).deliverable.head_revision }, thread);
  // The same page pinned in an ask, and as a hub page of its own.
  const asked = `Sign off ${title}`;
  cmd(hub, "ask.raise", { thread, title: asked, context: "The timer is ready to look over.", parts: [{ id: "ok", kind: "approve", action: "Approve the timer", does: "Publishes it.", where: "The site", undo: "Take it down." }] }, thread);
  const ask = rows(hub, "ask").find((a) => a.title === asked)?.id;
  assert.ok(ask, "the ask");
  cmd(hub, "deliverable.pin", { ask, deliverables: [{ deliverable: id, revision: hubRead(hub, "deliverables.get", { deliverable: id }).deliverable.head_revision }] });
  const page = J(cmd(hub, "page.create", { project, title: `${title} page`, kind: "html", content: appHtml("#345c9c") })).match(/"(pag_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
  assert.ok(page, "the hub page");
  return { project, thread, id, ask, page };
}

/** The widest a surface is with the zoom under its page: a panel has no Full screen, a finger's targets are 44px (adapters.css). */
const LEAST = { panel: { mouse: 373.98, touch: 451.98 }, other: { mouse: 413.98, touch: 503.98 } };

/** Where the page ends and the line under it starts, and what a press on the page's last line, at its two buttons, reaches. */
const FOOT = `(() => {
  const s = ${$(S)}, f = ${$(FRAME)}, live = s.querySelector(".dla-html-live"), stage = live.querySelector(".vpw"), room = stage.getBoundingClientRect(), foot = live.querySelector(".dla-page-foot"), b = foot.getBoundingClientRect();
  const drawn = (e) => !!e?.getClientRects().length;
  // The page as drawn: the room's width, or (room to spare) a phone's in the middle of it, round-cornered, with the stage around it.
  // A Side Panel's own drag edge reaches a few pixels over any file (thread-lineage.css): the page is pressed past it.
  const page = f.getBoundingClientRect(), grip = s.closest(".dlp")?.querySelector(":scope > .dlp-grip")?.getBoundingClientRect(), left = Math.max(room.left, page.left, grip?.right ?? 0), right = Math.min(room.right, page.right), end = Math.min(room.bottom, page.bottom), edge = stage.hasAttribute("data-staged") ? 0.05 : 0.02;
  // Zoomed, the page pans in its room: that bar is the page's own, and lies on its last few pixels where a phone's floats.
  const at = [edge, 0.25, 0.5, 0.75, 1 - edge].flatMap((k) => [2, 12, 36, 60].map((up) => ({ k, up, e: document.elementFromPoint(left + (right - left) * k, end - up) })));
  const pans = stage.hasAttribute("data-zoomed") && stage.scrollWidth > stage.clientWidth;
  const kids = [...foot.children].filter(drawn).map((e) => e.getBoundingClientRect());
  return {
    width: Math.round(s.getBoundingClientRect().width), placement: s.dataset.placement, sideways: s.dataset.shortWide === "true", end: live.getBoundingClientRect().bottom, page: room.bottom, foot: b.height ? b.top : null, tall: b.height,
    covered: at.filter((x) => x.e !== f && !(pans && x.up < 12 && x.e === stage)).map((x) => [x.k, x.up, x.e?.className ?? null]), panBar: at.filter((x) => x.e === stage).length,
    rule: getComputedStyle(foot).borderTopWidth, ruled: getComputedStyle(foot).borderTopStyle === "solid" && !/^(transparent|rgba\\(.*, 0\\))$/.test(getComputedStyle(foot).borderTopColor),
    holds: [...foot.children].map((e) => e.className), pad: parseFloat(getComputedStyle(foot).paddingBottom), zoomEnd: foot.querySelector(".dla-zoom-foot").getBoundingClientRect().bottom, glass: innerHeight, zooms: [...s.querySelectorAll(".dla-zoomer")].filter(drawn).length,
    inside: kids.every((k, i) => k.left >= b.left && k.right <= b.right + 0.5 && (!i || k.left >= kids[i - 1].right - 0.5)),
    targets: [...foot.querySelectorAll("button")].filter(drawn).map((e) => Math.round(Math.min(e.getBoundingClientRect().width, e.getBoundingClientRect().height))),
    sandbox: f.getAttribute("sandbox"), over: document.documentElement.scrollWidth - innerWidth,
  };
})()`;

for (const touch of [false, true]) {
  test(`an HTML app's own last line is never covered, ${touch ? "a finger" : "a mouse"}`, { timeout: 600_000 }, async (t) => {
    const app = await openApp({ width: 1440, height: 900, listen: true, signal: t.signal, ...(touch ? { chrome: COARSE } : { hover: true }) });
    try {
      const w = seed(app.hub);
      const size = async (width, height, mobile) => {
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile });
        await app.send("Emulation.setTouchEmulationEnabled", touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      };
      const shot = async (name) => {
        if (!SHOTS) return;
        await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 1, y: 1 });
        await sleep(400);
        await app.shot(join(SHOTS, `${name}.png`));
      };
      const go = (screen) => app.run(`(__pill.go({ project: ${J(w.project)}, screen: ${J(screen)} }), true)`);
      const open = async (mode, screen) => {
        await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), true)`);
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode === "dark" ? "ink" : "paper"}&at=${Math.random()}` });
        await sleep(300);
        await app.until("typeof __pill !== 'undefined' && __pill.whole !== false && !!document.querySelector('.col, .scr, .app')", 30_000);
        await go(screen);
      };
      const drawn = async (placement) => {
        await app.until(`(${placement ? `${$(S)}?.dataset.placement === ${J(placement)}` : "true"}) && (${$(FRAME)}?.getBoundingClientRect().height ?? 0) > 100`, 40_000);
        await sleep(900);
      };
      const clear = async (name) => {
        const at = await app.run(FOOT);
        console.log(`${name} ${J(at)}`);
        assert.deepEqual(at.covered, [], `${name}: every press on the page's last line is the page's ${J(at)}`);
        const under = at.sideways || at.width <= LEAST[at.placement === "panel" ? "panel" : "other"][touch ? "touch" : "mouse"];
        assert.equal(at.foot !== null, under, `${name}: a row under the page only where the zoom needs it ${J(at)}`);
        if (under) {
          assert.ok(at.foot >= at.page - 0.5, `${name}: the row starts where the page ends ${J(at)}`);
          assert.ok(at.rule === "1px" && at.ruled, `${name}: a 1px rule between them ${J(at)}`);
          assert.equal(at.holds.length, 1, `${name}: the zoom alone ${J(at)}`);
          assert.match(at.holds[0], /dla-zoom-foot/, name);
        } else assert.ok(Math.abs(at.page - at.end) <= 0.5, `${name}: no row, and the page runs to the end ${J(at)}`);
        assert.ok(at.inside && at.over <= 0, `${name}: the row holds what is on it ${J(at)}`);
        assert.equal(at.zooms, 1, `${name}: one zoom`);
        assert.equal(at.sandbox, "allow-scripts", `${name}: the page's frame as it was`);
        if (touch) assert.ok(at.targets.every((x) => x >= 44), `${name}: 44px under a finger ${J(at)}`);
        return at;
      };

      /** The home bar's room, as the shell gives it, for as long as `look` takes. */
      const homeBar = async (px, look) => {
        await app.run(`(document.documentElement.style.setProperty("--u-safe-b", "${px}px"), true)`);
        await sleep(300);
        try {
          return await look();
        } finally {
          await app.run(`(document.documentElement.style.removeProperty("--u-safe-b"), true)`);
        }
      };

      /** The file opened from its card in its thread. Says whether it is in the Side Panel. */
      const beside = async (as, mode) => {
        await open(mode, { kind: "thread", id: w.thread });
        const card = `.dlc[data-deliverable=${J(w.id)}]`;
        await app.until(`!!${$(card)}`, 30_000);
        await sleep(800);
        await app.run(`(() => { const c = [...document.querySelectorAll(${J(card)})].at(-1); c.scrollIntoView({ block: "center" }); (c.querySelector(".dlc-crop") ?? c).click(); return true; })()`);
        await drawn();
        await clear(`${as} beside`);
        await shot(`beside-${as}`);
        return (await app.run(`${$(S)}.dataset.placement`)) === "panel";
      };
      /** Any width a Side Panel is dragged to. */
      const narrow = async (as) => {
        for (const width of [340, 373, 390, 440, 503, 560, 720]) {
          await app.run(`(() => { ${$(".dlp")}.style.setProperty("width", "${width}px", "important"); return new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))); })()`);
          await sleep(120);
          // Its 1px rule at the start is the panel's own, outside the surface.
          assert.equal((await clear(`${as} beside at ${width}`)).width, width - 1, `${as}: the panel is ${width} wide`);
          if (width !== 373) continue;
          await shot(`beside-narrow-${as}`);
          if (!touch) continue;
          // A tablet's home bar, under the panel's own last line: the zoom is over it, the row still to the glass.
          const low = await homeBar(20, () => app.run(FOOT));
          console.log(`${as} beside, a home bar ${J(low)}`);
          assert.ok(low.foot !== null && low.zoomEnd <= low.glass - 20 + 0.5, `${as}: the zoom is over the home bar ${J(low)}`);
          assert.ok(Math.abs(low.foot + low.tall - low.glass) <= 0.5 && low.tall === 65, `${as}: its room is in the row ${J(low)}`);
        }
      };
      const hubPage = (mode) => app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode === "dark" ? "ink" : "paper"}&at=${Math.random()}#/page/${w.page}` });

      for (const d of DEVICES.filter((x) => x.touch === touch)) {
        for (const mode of ["dark", "light"]) {
          const as = `${d.name}-${mode}`;
          await t.test(as, async () => {
            await size(d.width, d.height, d.mobile);
            await open(mode, { kind: "deliverable", id: w.id });
            await drawn(d.mobile ? "mobile" : "fullpage");
            assert.equal((await clear(`${as} expanded`)).foot !== null, d.mobile, `${as}: Expanded, a row on a phone alone`);
            await shot(`expanded-${as}`);
            // Zoomed, the page pans in its own room and is still clear.
            for (let i = 0; i < 3; i++) await app.run(`(${shown(`${S} .dla-zoomer [aria-label="Zoom in"]`)}.click(), true)`);
            await sleep(300);
            assert.equal(await app.run(`${shown(`${S} .dla-zoomer-n bdi`)}.textContent`), "195%", as);
            await clear(`${as} at 195%`);

            if (d.mobile) {
              // Compare: two pages looked at, not used. The home bar's room, as an iPhone gives it, is under the zoom.
              await go({ kind: "deliverable", id: w.id, view: "compare" });
              await drawn("compare");
              const low = await homeBar(34, () => app.run(`({ zoom: ${shown(`${S} .dla-zoom-foot`)}?.getBoundingClientRect().bottom ?? null, end: innerHeight })`));
              console.log(`${as} compare ${J(low)}`);
              assert.ok(low.zoom !== null && low.zoom <= low.end - 34 + 0.5, `${as}: the zoom is over the home bar ${J(low)}`);
              // In an ask the file is mid-page: its row keeps no home bar's room, which would be an empty band there.
              await open(mode, { kind: "needs", ask: w.ask });
              await drawn("panel");
              await app.run(`(${$(S)}.scrollIntoView({ block: "center" }), true)`);
              const asked = await homeBar(34, () => app.run(FOOT));
              console.log(`${as} in an ask ${J(asked)}`);
              assert.ok(asked.foot !== null && asked.tall === 45 && asked.pad === 0, `${as}: in an ask, the row alone ${J(asked)}`);
              // A hub page of its own: the same row.
              await hubPage(mode);
              await drawn("mobile");
              await clear(`${as} a hub page`);
              return;
            }

            // Beside its thread (a phone has no beside; an upright tablet gives the file its whole width).
            if (await beside(as, mode)) await narrow(as);
            await hubPage(mode);
            await drawn("fullpage");
            await clear(`${as} a hub page`);
          });
        }
      }
      if (touch)
        for (const [name, width, height, mobile] of [["an iPad on its side", 1180, 820, false], ["a phone on its side", 844, 390, true]])
          await t.test(name, async () => {
            await size(width, height, mobile);
            await open("dark", { kind: "deliverable", id: w.id });
            await drawn(mobile ? "mobile" : "fullpage");
            await clear(name);
            await shot(`${name.replaceAll(" ", "-")}-dark`);
          });
      if (touch)
        await t.test("a large tablet on its side, the file beside its thread", async () => {
          await size(1366, 1024, false);
          assert.ok(await beside("large-tablet-dark", "dark"), "in the Side Panel");
          await narrow("large-tablet-dark");
        });
      const errors = app.said.filter((x) => x.level === "error" || x.level === "exception").map((x) => x.text.slice(0, 300));
      assert.deepEqual(errors, [], "no error said by the page");
    } finally {
      await app.close();
    }
  });
}
