// Inbox → Access requests, a row with a long "who asked" (#19439, #19550): who asked never runs under the time.
//
// Under 640px of the Inbox's pane (an iPad's portrait pane beside the sidebar, about 477px), the row is the Inbox's own
// three lines (inbox-rows.css: "pi t t t" / ". who at ." / ". an an an", who asked and the time paired on the second).
// The request's own tracks for 640px..899.98px (integrations.css: the answer its own width first, who asked the rest)
// once leaked under 640px, put who asked in a max-content track and left the time nothing: a long source ran under
// "2 h ago". From 900px the desktop's one line.
// The phone's Inbox draws its own row (MobileInbox.tsx `.mbi-rq`, its mark the shared `Mark`), whose who asked and
// time are checked the same way.
//
// The row is drawn in the app's own Inbox list (its CSS, its `um-needs` container), as `RequestRow` draws it: no hub
// command makes a request without a connected integration, a policy and a signed-in profile, and the defect is the
// row's layout alone. The markup is pinned to the components' source below, so a row that changes shape fails here.
// At 1440 (a mouse), the 640..899.98 band (a mouse), 834x1194 and 390x844 (a finger), in Ink and Paper. With
// AKR_SHOTS=<dir>, each frame's picture is kept there.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const cmd = (hub, name, args, thread) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    throw new Error(`${name} refused: ${String(e.stdout ?? "").slice(0, 800)} ${String(e.stderr ?? "").slice(0, 400)}`);
  }
};
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? out?.result?.output?.ask?.id ?? out?.output?.ask?.id ?? null;

const WHO = "Hive, in QA 8 · Integration suggest and request cards for the unified Inbox on every tablet";
const TITLE = "QA 8 asks for GitHub CLI";
const ANSWER = "Grant to Pill";
const AGO = "2 h ago";
const REASON = "To open a pull request with the fix and read its checks as they finish, without waiting on a person each time.";

// The classes each row is drawn with, as its component writes them: the injected rows below are these.
test("the injected rows are the components' own", () => {
  const desk = readFileSync(resolve(here, "../src/settings/integrations/AccessRequestCard.tsx"), "utf8");
  for (const c of ['<li class={{ akr: true, "um-int-rq": true, tk: true, swept: props.swept }}', 'class="ar akr"', 'class="akr-pi"', 'class="l1 akr-t"', 'class="pal-t"', 'class="akr-an"', 'class="akr-a1"', 'class="rt"', 'class="l2"', '<span class="akr-by" dir="auto">', 'class="akr-c"', 'class="akr-who"', 'class="akr-at num"', 'class="u-ib ib apr"', 'class="gp um-int-rqs"', 'class="al akrl"']) {
    assert.ok(desk.includes(c), `AccessRequestCard.tsx no longer draws ${c}: update this test's row`);
  }
  const prov = readFileSync(resolve(here, "../src/asks/Provenance.tsx"), "utf8");
  assert.match(prov, /class=\{`akp\$\{/, "ProjectTag draws .akp");
  const phone = readFileSync(resolve(here, "../src/asks/MobileInbox.tsx"), "utf8");
  for (const c of ['<li class={{ "mbi-r": true, "mbi-rq": true, tk: true, swept: props.swept }}', 'class="mbi-m"', '<Mark project={pid() || null} icon="i-plug" />', 'class="mbi-who"', 'class="mbi-at num"', 'class="ar mbi-face"', 'class="l1 mbi-t"', 'class="mbi-gist"', 'class="mbi-3 akr-an"', 'class="rt mbi-chip"', 'class="u-ib mbi-tick"', 'class="mbi-l"']) {
    assert.ok(phone.includes(c), `MobileInbox.tsx no longer draws ${c}: update this test's row`);
  }
  // The row's mark is the meta line's shared `Mark` (NoticeDetailSheet.tsx), given an icon: a `.mbi-pi` with its `.ic`.
  const mark = readFileSync(resolve(here, "../src/asks/NoticeDetailSheet.tsx"), "utf8");
  for (const c of ["export function Mark(", '<span class="mbi-pi" aria-hidden="true">', 'fallback={<Ic i={props.icon!} class="ic s" />}']) {
    assert.ok(mark.includes(c), `NoticeDetailSheet.tsx's Mark no longer draws ${c}: update this test's row`);
  }
});

const esc = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;");
const DESK_ROW = `<li class="akr um-int-rq tk" data-request-id="t-akr-long"><button type="button" class="ar akr"><span class="akr-pi" aria-hidden="true"><svg class="ic s"></svg></span><span class="l1 akr-t"><span class="pal-t">${esc(TITLE)}</span></span><span class="akr-an"><span class="akr-a1"><span class="rt">${esc(ANSWER)}</span></span></span><span class="l2"><span class="akr-by" dir="auto"><span class="akp"><span class="akp-i"></span><span class="akp-n">Pill</span></span><span class="akr-c">, </span><span class="akr-who">${esc(WHO)}</span></span></span><span class="akr-at num">${AGO}</span></button><button type="button" class="u-ib ib apr" aria-label="${esc(ANSWER)}"><svg class="ic s"></svg></button></li>`;
const PHONE_ROW = `<li class="mbi-r mbi-rq tk" data-request-id="t-akr-long"><div class="mbi-m"><span class="mbi-pi" aria-hidden="true"><svg class="ic s"></svg></span><span class="mbi-who">${esc(`Pill · ${WHO}`)}</span><span class="mbi-at num">2h</span></div><button type="button" class="ar mbi-face"><span class="l1 mbi-t"><span class="pal-t">${esc(TITLE)}</span></span><span class="mbi-gist">${esc(REASON)}</span><span class="mbi-3 akr-an"><span class="akr-a1"><span class="rt mbi-chip">${esc(ANSWER)}</span></span></span></button><button type="button" class="u-ib mbi-tick" aria-label="${esc(ANSWER)}"><svg class="ic s"></svg></button></li>`;

/** Draws the row at the head of the Inbox's list, where `AccessRequestGroup` draws it, once. */
const INJECT = `(() => {
  const desk = document.querySelector('.main.akn .akn-l > .ng');
  if (desk) {
    const s = document.createElement('section');
    s.className = 'gp um-int-rqs t-akr';
    s.dataset.group = 'access';
    s.innerHTML = '<h2><button type="button" class="fw" aria-expanded="true"><span class="one">Access requests<span class="q num">1</span></span></button></h2><div><ul class="al akrl">' + ${J(DESK_ROW)} + '</ul></div>';
    desk.prepend(s);
    return 'desk';
  }
  const l = document.querySelector('.main .mbi-l');
  if (l) {
    l.insertAdjacentHTML('afterbegin', ${J(PHONE_ROW)});
    return 'phone';
  }
  return null;
})()`;

/** Where the row's parts are, and whether any is cut or runs over another. */
const MEASURE = `new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => {
  const R = (e) => { if (!e) return null; const r = e.getBoundingClientRect(); return { l: +r.left.toFixed(1), r: +r.right.toFixed(1), t: +r.top.toFixed(1), b: +r.bottom.toFixed(1), w: +r.width.toFixed(1), h: +r.height.toFixed(1) }; };
  const li = document.querySelector('[data-request-id="t-akr-long"]');
  li.scrollIntoView({ block: 'center' });
  const phone = li.classList.contains('mbi-rq');
  const ar = phone ? li.querySelector('.mbi-m') : li.querySelector(':scope > .ar');
  const who = phone ? li.querySelector('.mbi-who') : li.querySelector('.l2');
  const whoText = phone ? who : li.querySelector('.akr-who');
  const at = phone ? li.querySelector('.mbi-at') : li.querySelector('.akr-at');
  const an = phone ? null : li.querySelector('.akr-an');
  const rt = phone ? null : li.querySelector('.akr-an .rt');
  const chip = phone ? li.querySelector('.rt.mbi-chip') : null, face = phone ? li.querySelector('.mbi-face') : null, tick = phone ? li.querySelector('.mbi-tick') : null;
  const cs = getComputedStyle(ar), ws = getComputedStyle(whoText);
  const pane = document.querySelector('.main.akn .akn-l');
  return done({
    phone, uAt: document.documentElement.dataset.uAt ?? null, mode: document.documentElement.dataset.mode ?? null,
    pane: pane ? +pane.getBoundingClientRect().width.toFixed(1) : null,
    cols: cs.gridTemplateColumns, areas: cs.gridTemplateAreas,
    row: R(ar), who: R(who), whoText: R(whoText), at: R(at), an: R(an), rt: R(rt),
    whoCut: whoText.scrollWidth > whoText.clientWidth + 1, whoEllipsis: ws.textOverflow, whoWrap: ws.whiteSpace,
    atCut: at.scrollWidth > at.clientWidth + 1, atText: at.textContent,
    rtCut: rt ? rt.scrollWidth > rt.clientWidth + 1 : null,
    chip: R(chip), chipCut: chip ? chip.scrollWidth > chip.clientWidth + 1 : null, face: R(face), tick: R(tick),
    rowOver: ar.scrollWidth - ar.clientWidth,
    pageOver: document.scrollingElement.scrollWidth - window.innerWidth,
  });
})))`;

/** A finger (an iPad or a phone without a trackpad) or a mouse. */
async function pointer(app, finger) {
  await app.send("Emulation.setTouchEmulationEnabled", finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Emulation.setEmulatedMedia", { features: finger ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [] });
}
async function frame(app, s, width, height, mode, finger) {
  await pointer(app, finger);
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "needs" } })`);
  await app.until(`!!document.querySelector('.main.akn .akn-l > .ng, .main .mbi-l > li')`, 20_000);
  const got = await app.run(INJECT);
  assert.ok(got, `${width} ${mode}: no Inbox list to draw the row in`);
  return got;
}

/** The checks every frame holds: who asked clear of the time, both on the row, nothing running sideways. */
function holds(tag, m) {
  const why = `${tag}: ${J(m)}`;
  // Who asked and the time share a line: who asked ends a gap (the grid's 12px, the phone's 8px) before the time starts.
  const sameLine = m.who.t < m.at.b - 1 && m.at.t < m.who.b - 1;
  assert.ok(sameLine, `who asked and the time on one line ${why}`);
  assert.ok(m.who.r <= m.at.l - 7.5, `who asked (ends ${m.who.r}) runs into the time (starts ${m.at.l}) ${why}`);
  assert.ok(m.whoText.r <= m.at.l - 7.5, `.akr-who runs into the time ${why}`);
  assert.ok(m.at.w > 0 && !m.atCut && m.at.r <= m.row.r + 0.5, `the time is whole and on the row ${why}`);
  assert.ok(m.who.l >= m.row.l - 0.5, `who asked starts on the row ${why}`);
  assert.ok(m.rowOver <= 1, `the row runs ${m.rowOver}px sideways ${why}`);
  assert.ok(m.pageOver <= 1, `the page runs ${m.pageOver}px past the screen ${why}`);
  if (m.phone) {
    // Its answer whole under its words, and its tick a finger's size in a column of its own, never over them or line 1.
    assert.ok(m.chip && !m.chipCut && m.chip.w >= 60 && m.chip.r <= m.face.r + 0.5, `the answer's chip whole ${why}`);
    assert.ok(m.tick && m.tick.w >= 44 && m.tick.h >= 44, `the tick is a finger's size ${why}`);
    assert.ok(m.tick.l >= m.face.r + 7.5 && m.tick.t >= m.at.b - 0.5, `the tick clear of the row's words and its time ${why}`);
    return;
  }
  // One line, cut at its end with an ellipsis: never wrapped under the time, never cut twice.
  assert.equal(m.whoWrap, "nowrap", `who asked on one line ${why}`);
  assert.equal(m.whoEllipsis, "ellipsis", `who asked cut with an ellipsis ${why}`);
  assert.ok(m.who.h <= 24, `who asked one line high ${why}`);
  // The answer its tick sends, whole and readable.
  assert.ok(m.rt && !m.rtCut && m.rt.w >= 60, `the answer whole ${why}`);
}

const SHOTS = process.env.AKR_SHOTS || "";
/** The access request's group (the phone: its row) with the rows around it, the screen's whole width. */
async function keep(app, name) {
  if (!SHOTS) return;
  mkdirSync(SHOTS, { recursive: true });
  const clip = await app.run(`(() => {
    const li = document.querySelector('[data-request-id="t-akr-long"]');
    const box = (li.closest('section.t-akr') ?? li).getBoundingClientRect();
    const y = Math.max(0, box.top - 64), h = Math.min(window.innerHeight - y, box.height + 160);
    return { x: 0, y: y + window.scrollY, width: window.innerWidth, height: h, scale: 1 };
  })()`);
  const g = await app.send("Page.captureScreenshot", { format: "png", clip });
  writeFileSync(join(SHOTS, `${name}.png`), Buffer.from(g.data, "base64"));
  console.log(`shot: ${name}.png ${J(clip)}`);
}

test("Inbox access request: a long who asked never runs under the time at 1440, the 640..899 band, an iPad's 834 (finger) and a phone's 390 (finger), in Ink and Paper", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const s = { project: madeId(cmd(app.hub, "project.create", { name: "Access rows" })) };
    assert.ok(s.project, "the project");
    s.thread = madeId(cmd(app.hub, "thread.create", { project: s.project, title: "QA 8" }));
    assert.ok(s.thread, "the thread");
    // One ask of the project's own, so its Inbox draws its list.
    const ask = cmd(app.hub, "ask.raise", { title: "Publish the handbook", context: "The handbook was reviewed and is ready to go to everyone.", parts: [{ kind: "approve", action: "Publish the handbook", does: "Shares it with the whole team.", where: "The team wiki", undo: "Unpublish it from the wiki." }] }, s.thread);
    assert.ok(madeId(ask) || J(ask).includes("ask"), J(ask).slice(0, 400));

    const measured = {};
    for (const mode of ["ink", "paper"]) {
      const shade = mode === "ink" ? "dark" : "light";

      step(`1440 mouse, ${mode}`);
      assert.equal(await frame(app, s, 1440, 900, mode, false), "desk");
      let m = await app.run(MEASURE);
      measured[`desktop-${shade}`] = m;
      assert.ok(m.pane >= 900, `1440 ${mode}: the pane is ${m.pane}px, not the desktop's line`);
      holds(`1440 ${mode}`, m);
      await keep(app, `akr-desktop-1440x900-${shade}`);

      step(`640..899.98 band, mouse, ${mode}`);
      let band = null;
      for (const w of [1100, 1180, 1024, 1240, 1300, 960]) {
        assert.equal(await frame(app, s, w, 900, mode, false), "desk");
        const b = await app.run(MEASURE);
        if (b.pane >= 640 && b.pane < 900) {
          band = { w, ...b };
          break;
        }
      }
      assert.ok(band, `${mode}: no window put the Inbox's pane between 640 and 899.98px`);
      measured[`band-${band.w}x900-${shade}`] = band;
      // The request's own tracks hold in the band: the answer its own width, who asked the rest.
      assert.equal(band.cols.trim().split(/\s+/).length, 4, `band ${mode}: the request's four tracks: ${J(band)}`);
      holds(`band ${band.w} ${mode}`, band);
      await keep(app, `akr-band-${band.w}x900-${shade}`);

      step(`834x1194 finger, ${mode}`);
      assert.equal(await frame(app, s, 834, 1194, mode, true), "desk");
      m = await app.run(MEASURE);
      measured[`tablet-${shade}`] = m;
      assert.ok(m.pane < 640, `834 ${mode}: the pane is ${m.pane}px, not under 640: ${J(m)}`);
      // The Inbox's own three lines under 640px, who asked and the time paired on the second (who on its own width, cut
      // first; the time whole beside it): the request's band tracks never leak here.
      assert.equal(m.cols.trim().split(/\s+/).length, 4, `834 ${mode}: the Inbox's four tracks under 640px: ${J(m)}`);
      assert.match(m.areas, /"pi t t t"\s*". who at \."\s*". an an an"/, `834 ${mode}: the Inbox's three lines: ${J(m)}`);
      assert.ok(m.at.l - m.who.r >= 8 && m.at.l - m.who.r <= 20, `834 ${mode}: the time beside who asked, not stranded at the row's end: ${J(m)}`);
      holds(`834 ${mode}`, m);
      // The answer has its own line across the row, never crushed beside who asked.
      assert.ok(m.an.w / m.row.w >= 0.7 && m.an.t >= m.who.b - 1, `834 ${mode}: the answer on its own line, across the row, under who asked: ${J(m)}`);
      assert.ok(m.whoCut, `834 ${mode}: a long who asked is cut at its end (the test's source is long enough): ${J(m)}`);
      await keep(app, `akr-tablet-834x1194-coarse-${shade}`);

      step(`390x844 finger, ${mode}`);
      const kind = await frame(app, s, 390, 844, mode, true);
      m = await app.run(MEASURE);
      measured[`phone-${shade}`] = m;
      assert.equal(kind, "phone", `390 ${mode}: the phone's own Inbox`);
      holds(`390 ${mode}`, m);
      await keep(app, `akr-phone-390x844-coarse-${shade}`);
      await pointer(app, false);
    }
    console.log(`measured: ${J(measured)}`);
  } finally {
    await app.close();
  }
});
