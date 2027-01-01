// The phone's answer bar on the pane's foot, whatever the ask's length (Film 2 capture, 17 Dec 2026): a short ask's bar
// stopped mid-screen over 171px of bare ground, a medium one 3px shy of the screen's edge. On a phone (390x844, a
// finger) in Dark and Light, a short, a medium and a tall ask each end in a bar that meets the screen's foot, edge to
// edge, with its safe-area padding; the bar never covers the ask's words (#18505: it stays in the flow, not docked over
// them), so a tall ask's last words are read above it once scrolled to. With ASK_BAR_SHOTS=<dir>, each state's picture
// is kept there for the UI gate's visual audit.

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
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args, thread) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    throw new Error(`${name} refused: ${String(e.stdout ?? "").slice(0, 800)} ${String(e.stderr ?? "").slice(0, 400)}`);
  }
};
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? out?.result?.output?.ask?.id ?? out?.output?.ask?.id ?? null;
const view = (id) => `document.querySelector(${J(`.main.akv[data-ask="${id}"]`)})`;

/** layout-lint's own checks (spacing, overflow, inner scrollers, contrast, phone targets), as asks-v2-focus.test.mjs reads them. */
function lintChecks() {
  const src = readFileSync(join(here, "layout-lint.mjs"), "utf8");
  const body = (start, end = "})()`;") => {
    const i = src.indexOf(start);
    assert.ok(i >= 0, `layout-lint.mjs has ${start}`);
    const from = i + start.length;
    const to = src.indexOf(end, from);
    return src.slice(from, to + end.length - 2);
  };
  const audit = new Function(`return \`${body("const AUDIT_EXPR = `")}\`;`)();
  const floors = new Function("phone", `return \`${body("const FLOORS_EXPR = (phone) => `")}\`;`);
  return { audit, floors };
}

const para = (n) => `Line ${n} of the reasoning: the receipts for the month are in, the card statement matches all but two of them, and the two that differ are a refund and a fee the bank waived.`;

function seed(hub, tag) {
  const project = madeId(cmd(hub, "project.create", { name: `Foot ${tag}` }));
  const thread = madeId(cmd(hub, "thread.create", { project, title: `Close the month ${tag}` }));
  assert.ok(project && thread, "the project and its thread");
  const raise = (args) => {
    const out = cmd(hub, "ask.raise", args, thread);
    const id = madeId(out) ?? rows(hub, "ask").find((a) => a.title === args.title)?.id;
    assert.ok(id, J(out).slice(0, 400));
    return id;
  };
  const short = raise({
    title: `File the receipt ${tag}`,
    context: "One receipt left.",
    parts: [{ kind: "approve", action: "File it under December", does: "Files the receipt.", where: "The books", undo: "Move it back." }],
  });
  const medium = raise({
    title: `Which month ${tag}`,
    context: para(1),
    parts: [{ id: "p", kind: "choice", question: "Which month does the refund go in?", options: [{ id: "nov", label: "November", consequence: "The month it was charged." }, { id: "dec", label: "December", consequence: "The month it came back." }] }],
  });
  const tall = raise({
    title: `Close December ${tag}`,
    context: Array.from({ length: 8 }, (_, i) => para(i + 1)).join("\n\n"),
    parts: [
      { id: "a", kind: "choice", question: "Which month does the refund go in?", options: [{ id: "nov", label: "November", consequence: "The month it was charged." }, { id: "dec", label: "December", consequence: "The month it came back." }] },
      { id: "b", kind: "text", question: "What do we call the waived fee?" },
      { id: "c", kind: "approve", action: "Close December", does: "Locks the month's books.", where: "The books", undo: "Reopen the month." },
    ],
  });
  return { project, short, medium, tall };
}

test("The phone's answer bar meets the screen's foot on a short, a medium and a tall ask, Dark and Light, never over the words", async (t) => {
  const width = 390;
  const height = 844;
  const app = await openApp({ width, height, signal: t.signal });
  const shots = process.env.ASK_BAR_SHOTS || "";
  if (shots) mkdirSync(shots, { recursive: true });
  try {
    for (const mode of ["ink", "paper"]) {
      const tag = `${mode}`;
      if (mode === "paper") {
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === 'paper' && !!document.querySelector('.col, .main')`, 30_000);
      }
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
      const s = seed(app.hub, tag);
      const measure = (id) =>
        app.run(`(() => {
          const v = ${view(id)}; const a = v.querySelector('article.akv-a'); const b = a.querySelector(':scope > .akb');
          const above = [...a.children].filter((e) => e !== b && e.getClientRects().length);
          const words = Math.max(...above.map((e) => e.getBoundingClientRect().bottom));
          const r = b.getBoundingClientRect(); const cs = getComputedStyle(b);
          const x = r.left + r.width / 2;
          return {
            phone: !!document.querySelector('.app.phn'), dock: document.documentElement.dataset.uDock ?? null,
            position: cs.position, top: r.top, bottom: r.bottom, left: r.left, right: r.right, padB: parseFloat(cs.paddingBottom),
            inner: window.innerHeight, vw: document.documentElement.clientWidth,
            paneBottom: v.getBoundingClientRect().top + v.clientTop + v.clientHeight,
            scroll: { top: v.scrollTop, height: v.scrollHeight, client: v.clientHeight },
            words, clear: r.top - words,
            // What a finger lands on just over the bar's top edge is the ask, never the bar.
            overTop: (() => { const e = document.elementFromPoint(x, r.top - 2); return !e || !b.contains(e); })(),
            onBar: (() => { const e = document.elementFromPoint(x, r.top + 6); return !!e && b.contains(e); })(),
          };
        })()`);
      const open = async (id) => {
        await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "needs", ask: ${J(id)} } })`);
        await app.until(`!!${view(id)}?.querySelector('.akb .acts .btn')`, 20_000);
        await app.run(`Promise.race([Promise.all(document.getAnimations().filter((a) => a.effect && a.effect.getComputedTiming().endTime !== Infinity).map((a) => a.finished.catch(() => null))), new Promise((r) => setTimeout(r, 1500))]).then(() => true)`);
        await sleep(150);
      };
      const lint = lintChecks();
      // layout-lint's floors on the open ask, the ask's own findings (the page around it is linted by layout-lint itself).
      const lintHolds = async (where) => {
        const floors = await app.run(lint.floors(true));
        const issues = [...(await app.run(lint.audit)), ...floors.issues, ...floors.taps.cut.map((x) => ({ rule: "touch-target-cut", detail: x.detail, within: x.within }))];
        const mine = issues.filter((x) => /akv|akq|akl|akb|akf|akp/.test(J(x)));
        console.log(`lint ${tag} ${where}: ${issues.length} on the page, ${mine.length} the ask's${issues.length ? ` ${J(issues)}` : ""}`);
        assert.deepEqual(mine, [], `${tag} ${where}: layout-lint ${J(mine)}`);
      };
      const keep = async (name) => {
        if (!shots) return;
        // ASK_BAR_SHOTS_SCALE (default 1, the page's own 2x): a smaller picture where a sandbox's log carries it home.
        const scale = Number(process.env.ASK_BAR_SHOTS_SCALE || 1);
        const g = await app.send("Page.captureScreenshot", { format: "jpeg", quality: 82, ...(scale !== 1 ? { clip: { x: 0, y: 0, width, height, scale } } : {}) });
        writeFileSync(join(shots, `ask-bar-foot-${name}-phone-${width}x${height}-${mode === "ink" ? "dark" : "light"}.jpg`), Buffer.from(g.data, "base64"));
      };
      const flush = (m, at) => {
        console.log(`measure ${at.split(":")[0]}: bar ${m.top.toFixed(2)}..${m.bottom.toFixed(2)} of ${m.inner}, clear ${m.clear.toFixed(2)}, padB ${m.padB}, scroll ${m.scroll.top}/${m.scroll.height}/${m.scroll.client}`);
        assert.ok(m.phone, `${at}: the phone frame`);
        assert.equal(m.dock, "off", `${at}: the open ask hides the dock`);
        assert.equal(m.position, "static", `${at}: the bar in the flow, never docked over the words (#18505)`);
        assert.ok(Math.abs(m.bottom - m.inner) <= 0.5, `${at}: the bar meets the screen's foot (${m.bottom} of ${m.inner})`);
        assert.ok(Math.abs(m.bottom - m.paneBottom) <= 0.5, `${at}: and the pane's`);
        assert.ok(m.left >= -0.5 && m.left <= 0.5 && Math.abs(m.right - m.vw) <= 0.5, `${at}: edge to edge`);
        assert.ok(m.padB >= 12, `${at}: its safe-area padding at least 12px`);
        assert.ok(m.clear >= 23.5, `${at}: the words at least the ask's 24px clear of the bar (${m.clear})`);
        assert.ok(m.overTop && m.onBar, `${at}: the bar covers nothing above it`);
      };

      for (const [name, id] of [
        ["short", s.short],
        ["medium", s.medium],
      ]) {
        await open(id);
        let m = await measure(id);
        const at = `${tag} ${name}: ${J(m)}`;
        // A short or medium ask fits: nothing to scroll, and the bar on the foot as it opens.
        // A short ask fits whole; a medium one fits, or nearly (the screen's own fonts decide): scrolled to its end, then.
        if (name === "short") assert.ok(m.scroll.height <= m.scroll.client + 1, `${at}: nothing to scroll`);
        else if (m.scroll.height > m.scroll.client + 1) {
          await app.run(`(() => { const v = ${view(id)}; v.scrollTop = v.scrollHeight; return true; })()`);
          await sleep(150);
          m = await measure(id);
        }
        console.log(`fits ${tag} ${name}: ${m.scroll.height <= m.scroll.client + 1}`);
        await keep(name);
        flush(m, `${tag} ${name}: ${J(m)}`);
        await lintHolds(name);
      }

      await open(s.tall);
      const first = await measure(s.tall);
      assert.ok(first.scroll.height > first.scroll.client + 100, `${tag} tall: it scrolls: ${J(first)}`);
      assert.ok(first.top >= first.inner, `${tag} tall: the bar ends the ask, below the fold as it opens, over nothing: ${J(first)}`);
      await keep("tall-top");
      await app.run(`(() => { const v = ${view(s.tall)}; v.scrollTop = v.scrollHeight; return true; })()`);
      await sleep(150);
      const end = await measure(s.tall);
      await keep("tall-end");
      flush(end, `${tag} tall, scrolled to its end: ${J(end)}`);
      await lintHolds("tall, scrolled to its end");
      assert.ok(end.scroll.top + end.scroll.client >= end.scroll.height - 1, `${tag} tall: scrolled to the end`);
    }
  } finally {
    await app.close();
  }
});

// The same foot, every way an open ask or a notice ends on the phone (itm_01MA61E8WEWK8955YY6WCBY6QP, the residuals of
// Review 1 #24042): a secret-only ask, whose one bar is the secret part's own deep in the ask's body (N1); a short
// Notice Focus, whose sticky foot stood mid-screen (N2), above the Dock it keeps; a script approval's bar (M4b); a
// short ask with the keyboard up, its bar on the keys (M4a); a short ask whose bar grows, a comment of several lines
// and a refusal's line, still on the foot and still clear of the words (M4c); and an ask with no bar, its pane only as
// tall as its words (M4d). With ASK_BAR_SHOTS=<dir>, each state's picture is kept there.
/**
 * A notched phone's 34px home-indicator room, as `env(safe-area-inset-bottom)` says it on an iPhone (headless Chrome's is
 * 0, so a bar that forgot `--u-safe-b` passed as one that kept it). A plain `:root` rule, after unified.css's own; the
 * keyboard up, `html[data-u-kb]{--u-safe-b:0px}` (unified.css, the one rule in charge) still outranks it.
 */
const NOTCH = 34;
const notch = (app) => app.run(`(() => {
  let s = document.getElementById('t-notch');
  if (!s) { s = document.createElement('style'); s.id = 't-notch'; s.textContent = ':root{--u-safe-b:${NOTCH}px}'; document.head.append(s); }
  return getComputedStyle(document.documentElement).getPropertyValue('--u-safe-b').trim();
})()`);
/** The keyboard up, as shell/viewport.ts says it: `data-u-kb`, and `--app-h` the height the keys leave. */
const KEYS = 336;
const keysDown = (app) => app.run(`(() => { const r = document.documentElement; delete r.dataset.uKb; r.style.removeProperty('--app-h'); document.activeElement?.blur?.(); return true; })()`);
// A field focused (or let go) has the shell measure the window again at 120, 300 and 550ms (viewport.ts `settle`); a
// headless window has no keys, so that measure takes `data-u-kb` back. The keys are said up once it has run: waited for in
// the page, whose timers and frames run in order, however far behind a loaded machine leaves it (a wait here did not).
const SHELL_SETTLE_MS = 700;
const keysUp = (app, height) => app.run(`new Promise((done) => setTimeout(() => requestAnimationFrame(() => {
  const r = document.documentElement; r.dataset.uKb = ''; r.style.setProperty('--app-h', '${height - KEYS}px'); done(true);
}), ${SHELL_SETTLE_MS}))`);

const SCRIPT_LINES = ["#!/usr/bin/env bash", "set -euo pipefail", "mv -n ~/Downloads/*.pdf ~/Documents/Sorted/"].join("\n");

/** Where a foot stands against the pane and the screen, and how far the words above it end: `foot` a selector in the pane. */
const footOf = (pane, foot) => `(() => {
  const v = document.querySelector(${J(pane)}); if (!v) return null;
  const b = v.querySelector(${J(foot)}); if (!b) return { missing: true };
  const r = b.getBoundingClientRect(); const cs = getComputedStyle(b); const vs = getComputedStyle(v);
  const app = document.querySelector('.app.r27'); const as = getComputedStyle(app); const ar = app.getBoundingClientRect();
  // The words: every box drawn before the foot in the page's order that is not one of its own boxes or a box it is in.
  // A screen reader's own words (\`.u-sr\`, a field kept for it: 1x1, clipped away) are not drawn, wherever they stand.
  const drawn = (e) => { const r = e.getBoundingClientRect(); return r.width > 1 || r.height > 1; };
  const words = Math.max(...[...v.querySelectorAll('*')].filter((e) => !e.contains(b) && !b.contains(e) && (e.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING) && e.getClientRects().length && getComputedStyle(e).visibility !== 'hidden' && drawn(e)).map((e) => e.getBoundingClientRect().bottom));
  const x = r.left + r.width / 2;
  const paneBottom = v.getBoundingClientRect().top + v.clientTop + v.clientHeight;
  return {
    phone: !!document.querySelector('.app.phn'), dock: document.documentElement.dataset.uDock ?? null, kb: document.documentElement.hasAttribute('data-u-kb'),
    position: cs.position, top: r.top, bottom: r.bottom, left: r.left, right: r.right, padB: parseFloat(cs.paddingBottom),
    inner: window.innerHeight, vw: document.documentElement.clientWidth,
    paneBottom, paneFoot: paneBottom - parseFloat(vs.paddingBottom), paneGrow: parseFloat(vs.flexGrow) || 0,
    frameFoot: ar.top + app.clientTop + app.clientHeight - parseFloat(as.paddingBottom), frameH: ar.height,
    scroll: { top: v.scrollTop, height: v.scrollHeight, client: v.clientHeight },
    words, clear: r.top - words,
    overTop: (() => { const e = document.elementFromPoint(x, r.top - 2); return !e || !b.contains(e); })(),
    onBar: (() => { const e = document.elementFromPoint(x, r.top + 6); return !!e && b.contains(e); })(),
  };
})()`;

test("The phone's foot, every way: a secret-only ask, Notice Focus, a script approval, the keyboard up, a bar that grows, an ask with no bar", async (t) => {
  const width = 390;
  const height = 844;
  const app = await openApp({ width, height, signal: t.signal });
  const shots = process.env.ASK_BAR_SHOTS || "";
  if (shots) mkdirSync(shots, { recursive: true });
  // Each state is its own case: one that fails is said, and the next still runs (a run without the fix names them all).
  const failed = [];
  const one = async (name, body) => {
    try {
      await body();
    } catch (e) {
      console.log(`FAILED ${name}: ${String(e?.message ?? e).slice(0, 1200)}`);
      failed.push(name);
    }
  };
  try {
    for (const mode of ["ink", "paper"]) {
      const tag = `${mode} parity`;
      const shade = mode === "ink" ? "dark" : "light";
      if (mode === "paper") {
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === 'paper' && !!document.querySelector('.col, .main')`, 30_000);
      }
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
      assert.equal(await notch(app), `${NOTCH}px`, `${tag}: a notched phone's safe area`);
      const s = seed(app.hub, tag);
      const thread = rows(app.hub, "thread").find((t) => t.project === s.project && t.title === `Close the month ${tag}`)?.id;
      assert.ok(thread, `${tag}: the seeded thread`);
      const raise = (args) => {
        const out = cmd(app.hub, "ask.raise", args, thread);
        const id = madeId(out) ?? rows(app.hub, "ask").find((a) => a.title === args.title)?.id;
        assert.ok(id, J(out).slice(0, 400));
        return id;
      };
      const secret = raise({ title: `Add the bank's token ${tag}`, context: "The statement import needs it.", parts: [{ id: "s", kind: "secret", name: `bank-token-${mode}`, what: "A token to read the statements with", service: "The bank" }] });
      const done = raise({ title: `Filed ${tag}`, context: "One receipt left.", parts: [{ id: "p", kind: "approve", action: "File it under December", does: "Files the receipt.", where: "The books", undo: "Move it back." }] });
      cmd(app.hub, "ask.answer", { ask: done, part: "p", value: { kind: "yes" } });
      const posted = cmd(app.hub, "notice.post", { project: s.project, thread, text: `The receipts are filed ${tag}`, key: `foot-${mode}` }, thread);
      const notice = madeId(posted) ?? J(posted).match(/"(ntc_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1] ?? rows(app.hub, "notice").find((n) => n.key === `foot-${mode}`)?.id;
      assert.ok(notice, `${tag}: the notice: ${J(posted).slice(0, 400)}`);
      // A routine with a script, proposed by a thread outside any project: its ask is a script approval, `.akb.akv-scb`.
      const proposer = madeId(cmd(app.hub, "thread.create", { title: `Downloads helper ${tag}` }));
      cmd(app.hub, "routine.propose", { scope: { kind: "workspace" }, name: `Sort the downloads ${mode}`, note: "Moves finished PDFs out of Downloads.", when: { kind: "every", interval: 3_600_000 }, does: { kind: "script", script: { kind: "inline", interpreter: "/bin/bash", content: SCRIPT_LINES } }, settings: { ends: { kind: "never" }, limits: { per_day: 24 } } }, proposer);
      const script = rows(app.hub, "ask").find((a) => a.thread === proposer && a.state === "open")?.id;
      assert.ok(script, `${tag}: the script approval`);

      const settle = async () => {
        await app.run(`Promise.race([Promise.all(document.getAnimations().filter((a) => a.effect && a.effect.getComputedTiming().endTime !== Infinity).map((a) => a.finished.catch(() => null))), new Promise((r) => setTimeout(r, 1500))]).then(() => true)`);
        await sleep(150);
      };
      const go = async (project, screen, ready) => {
        await app.run(`__pill.go({ project: ${J(project)}, screen: ${J(screen)} })`);
        await app.until(ready, 20_000);
        await settle();
      };
      const keep = async (name, w = width, h = height) => {
        if (!shots) return;
        const scale = Number(process.env.ASK_BAR_SHOTS_SCALE || 1);
        const g = await app.send("Page.captureScreenshot", { format: "jpeg", quality: 82, ...(scale !== 1 ? { clip: { x: 0, y: 0, width: w, height: h, scale } } : {}) });
        writeFileSync(join(shots, `ask-bar-foot-${name}-phone-${w}x${h}-${shade}.jpg`), Buffer.from(g.data, "base64"));
      };
      const lint = lintChecks();
      const lintHolds = async (where) => {
        const floors = await app.run(lint.floors(true));
        const issues = [...(await app.run(lint.audit)), ...floors.issues, ...floors.taps.cut.map((x) => ({ rule: "touch-target-cut", detail: x.detail, within: x.within }))];
        const mine = issues.filter((x) => /akv|akq|akl|akb|akf|akp|akn|um-secret/.test(J(x)));
        console.log(`lint ${tag} ${where}: ${issues.length} on the page, ${mine.length} the ask's${issues.length ? ` ${J(issues)}` : ""}`);
        assert.deepEqual(mine, [], `${tag} ${where}: layout-lint ${J(mine)}`);
      };
      /** Scrolled to its end when it scrolls, the foot measured. */
      const atEnd = async (pane, foot) => {
        let m = await app.run(footOf(pane, foot));
        assert.ok(m && !m.missing, `${tag}: ${foot} in ${pane}: ${J(m)}`);
        if (m.scroll.height > m.scroll.client + 1) {
          await app.run(`(() => { const v = document.querySelector(${J(pane)}); v.scrollTop = v.scrollHeight; return true; })()`);
          await sleep(150);
          m = await app.run(footOf(pane, foot));
        }
        return m;
      };
      const log = (at, m) => console.log(`measure ${tag} ${at}: foot ${m.top.toFixed(2)}..${m.bottom.toFixed(2)} of ${m.inner} (pane ${m.paneBottom.toFixed(2)}, frame ${m.frameFoot.toFixed(2)}), clear ${m.clear.toFixed(2)}, padB ${m.padB}, dock ${m.dock}, kb ${m.kb}, scroll ${m.scroll.top}/${m.scroll.height}/${m.scroll.client}`);
      /** An ask's bar on the phone: edge to edge, on the pane's foot and the screen's (`foot`: the keys' top with them up). */
      const onFoot = (at, m, { foot = m.inner, clear }) => {
        log(at, m);
        const w = `${tag} ${at}: ${J(m)}`;
        assert.ok(m.phone, `${w}: the phone frame`);
        assert.equal(m.dock, "off", `${w}: the open ask hides the dock`);
        assert.equal(m.position, "static", `${w}: the bar in the flow, never docked over the words (#18505)`);
        assert.ok(Math.abs(m.bottom - foot) <= 0.5, `${w}: the bar meets the screen's foot (${m.bottom} of ${foot})`);
        assert.ok(Math.abs(m.bottom - m.paneBottom) <= 0.5, `${w}: and the pane's`);
        assert.ok(m.left >= -0.5 && m.left <= 0.5 && Math.abs(m.right - m.vw) <= 0.5, `${w}: edge to edge`);
        assert.ok(m.padB >= 12, `${w}: its safe-area padding at least 12px`);
        assert.ok(m.clear >= clear - 0.5, `${w}: the words at least ${clear}px clear of the bar (${m.clear})`);
        assert.ok(m.overTop && m.onBar, `${w}: the bar covers nothing above it`);
      };
      const askPane = (id) => `.main.akv[data-ask="${id}"]`;

      // N1: a secret-only ask. Its one bar is the secret part's (`stick`), on the foot as the page's own bar is.
      await one(`${tag} secret-only`, async () => {
        await go(s.project, { kind: "needs", ask: secret }, `!!document.querySelector(${J(`${askPane(secret)} .um-secret-stick > .um-secret-bar`)})`);
        {
          const m = await atEnd(askPane(secret), ".um-secret-stick > .um-secret-bar");
          await keep("secret-only");
          // The secret's own box keeps its 20px gap over its bar, the least room the words keep over it.
          onFoot("secret-only", m, { clear: 20 });
          // m2: the notch's own room under the bar (12px where there is none), never 12px on the home indicator.
          assert.ok(Math.abs(m.padB - NOTCH) <= 0.5, `${tag} secret-only: the safe area's ${NOTCH}px under the bar (${m.padB})`);
          await lintHolds("secret-only");
        }
      });

      // m4: a secret-only ask with the keys up: the bar on the keys, 12px under it, no safe area.
      await one(`${tag} secret-only, the keyboard up`, async () => {
        await go(s.project, { kind: "needs", ask: secret }, `!!document.querySelector(${J(`${askPane(secret)} .um-secret-stick > .um-secret-bar`)})`);
        await keysUp(app, height);
        await sleep(200);
        try {
          const m = await atEnd(askPane(secret), ".um-secret-stick > .um-secret-bar");
          await keep("secret-only-keyboard");
          assert.ok(m.kb, `${tag}: the keyboard up`);
          onFoot("secret-only, the keyboard up", m, { foot: height - KEYS, clear: 20 });
          assert.ok(Math.abs(m.padB - 12) <= 0.5, `${tag} secret-only: 12px under the bar on the keys (${m.padB})`);
        } finally {
          await keysDown(app);
          await sleep(200);
        }
        const back = await app.run(footOf(askPane(secret), ".um-secret-stick > .um-secret-bar"));
        assert.ok(Math.abs(back.padB - NOTCH) <= 0.5, `${tag} secret-only: the keyboard down, the safe area back under the bar (${back.padB})`);
      });

      await one(`${tag} script approval`, async () => {
        await go(null, { kind: "needs", ask: script }, `!!document.querySelector(${J(`${askPane(script)} .akb.akv-scb .btn.pri`)})`);
        {
          const m = await atEnd(askPane(script), ":scope > .akv-a > .akb.akv-scb");
          await keep("script-approval");
          onFoot("script approval", m, { clear: 23.5 });
          await lintHolds("script approval");
        }
      });

      // M4c: a short ask whose bar grows: a comment of several lines, then a refusal's line over it.
      await one(`${tag} a bar that grows`, async () => {
        await go(s.project, { kind: "needs", ask: s.short }, `!!document.querySelector(${J(`${askPane(s.short)} .akb .acts .btn`)})`);
        {
          const bar = `:scope > .akv-a > .akb`;
          const before = await app.run(footOf(askPane(s.short), bar));
          const grew = await app.run(`(() => {
            const t = document.querySelector(${J(`${askPane(s.short)} .akb textarea`)}); if (!t) return false;
            const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set;
            set.call(t, ['File it under December,', 'but keep a copy in November,', 'and tell the bank about the fee.', 'One more line.'].join('\\n'));
            t.dispatchEvent(new Event('input', { bubbles: true }));
            return true;
          })()`);
          assert.ok(grew, `${tag}: the short ask's comment field`);
          await sleep(200);
          let m = await app.run(footOf(askPane(s.short), bar));
          assert.ok(m.bottom - m.top > before.bottom - before.top + 20, `${tag}: the bar grew with its comment (${before.bottom - before.top} -> ${m.bottom - m.top})`);
          await keep("short-comment");
          onFoot("short, a long comment", m, { clear: 23.5 });
          // A refusal's line (`.ask-err`), as the hub's refusal draws it at the bar's head.
          await app.run(`(() => { const b = document.querySelector(${J(`${askPane(s.short)} > .akv-a > .akb`)}); const p = document.createElement('p'); p.className = 'ask-err'; p.dataset.test = 'foot'; p.setAttribute('role', 'alert'); p.textContent = "Couldn't send: the books are closed for December. Reopen the month and try again."; b.prepend(p); return true; })()`);
          await sleep(150);
          // On a notched phone the refusal's line can take the ask past the screen: then it ends in its bar, scrolled to.
          m = await atEnd(askPane(s.short), bar);
          await keep("short-refused");
          onFoot("short, refused", m, { clear: 23.5 });
          await app.run(`(document.querySelector('[data-test="foot"]')?.remove(), true)`);
          await app.run(`(() => { const t = document.querySelector(${J(`${askPane(s.short)} .akb textarea`)}); const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set; set.call(t, ''); t.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
          await sleep(150);
        }
      });

      // M4a: the keyboard up (as shell/viewport.ts says it: `data-u-kb`, and `--app-h` the height the keys leave). The
      // bar stands on the keys, its 12px with no safe area under it.
      await one(`${tag} the keyboard up`, async () => {
        await go(s.project, { kind: "needs", ask: s.short }, `!!document.querySelector(${J(`${askPane(s.short)} .akb .acts .btn`)})`);
        {
          const keys = KEYS;
          await keysUp(app, height);
          await sleep(200);
          const m = await atEnd(askPane(s.short), ":scope > .akv-a > .akb");
          await keep("short-keyboard");
          assert.ok(m.kb, `${tag}: the keyboard up`);
          onFoot("short, the keyboard up", m, { foot: height - keys, clear: 23.5 });
          assert.ok(Math.abs(m.padB - 12) <= 0.5, `${tag}: 12px under the bar on the keys (${m.padB})`);
          await keysDown(app);
          await sleep(200);
          const back = await app.run(footOf(askPane(s.short), ":scope > .akv-a > .akb"));
          assert.ok(Math.abs(back.bottom - height) <= 0.5, `${tag}: the keyboard down, the bar back on the screen's foot: ${J(back)}`);
          // m2: the open ask's bar over the notch's room with the keys down.
          assert.ok(Math.abs(back.padB - NOTCH) <= 0.5, `${tag}: the keyboard down, the safe area's ${NOTCH}px under the bar (${back.padB})`);
        }
      });

      // M4d: an ask with no bar (answered): no foot to pin, the pane as tall as its words.
      await one(`${tag} no bar`, async () => {
        await go(s.project, { kind: "needs", ask: done }, `!!document.querySelector(${J(`${askPane(done)} > .akv-a`)})`);
        {
          const m = await app.run(`(() => {
            const v = document.querySelector(${J(askPane(done))}); const a = v.querySelector(':scope > .akv-a');
            return { bar: !!v.querySelector('.akb, .um-secret-stick'), display: getComputedStyle(v).display, grow: getComputedStyle(v).flexGrow, a: getComputedStyle(a).display,
              pane: v.getBoundingClientRect().height, words: a.getBoundingClientRect().bottom - v.getBoundingClientRect().top, inner: innerHeight, before: getComputedStyle(a, '::before').content };
          })()`);
          console.log(`measure ${tag} no bar: ${J(m)}`);
          await keep("no-bar");
          assert.equal(m.bar, false, `${tag} no bar: ${J(m)}`);
          assert.equal(m.grow, "0", `${tag} no bar: the pane never grows to the foot: ${J(m)}`);
          assert.notEqual(m.a, "flex", `${tag} no bar: the ask keeps its grid: ${J(m)}`);
          assert.ok(m.before === "none" || m.before === "normal", `${tag} no bar: no spacer: ${J(m)}`);
          assert.ok(m.pane < m.inner - 40, `${tag} no bar: the pane as tall as its words: ${J(m)}`);
        }
      });

      // N2: a short Notice Focus. Its foot is the ask's bar: the Dock steps aside for it (shell/dock.ts), and it stands
      // on the screen's foot, edge to edge, never mid-screen.
      const npane = `.main.akv.akn-focus[data-notice="${notice}"]`;
      await one(`${tag} notice focus`, async () => {
        await go(s.project, { kind: "needs", notice }, `!!document.querySelector(${J(`${npane} .akn-foot .akn-actions .btn`)})`);
        {
          const m = await atEnd(npane, ":scope > .akv-a > .akn-foot");
          log("notice focus", m);
          await keep("notice-focus");
          const w = `${tag} notice focus: ${J(m)}`;
          assert.ok(m.phone, `${w}: the phone frame`);
          assert.equal(m.dock, "off", `${w}: an open notice hides the dock`);
          assert.ok(Math.abs(m.paneBottom - m.frameFoot) <= 0.5, `${w}: the pane fills the frame`);
          assert.ok(Math.abs(m.bottom - m.inner) <= 0.5 && Math.abs(m.bottom - m.paneBottom) <= 0.5, `${w}: the foot on the screen's foot`);
          assert.ok(m.left <= 0.5 && Math.abs(m.right - m.vw) <= 0.5, `${w}: edge to edge`);
          assert.ok(m.clear >= 23.5, `${w}: the words at least the ask's 24px clear of the foot`);
          assert.ok(m.overTop && m.onBar, `${w}: the foot covers nothing above it`);
          // Its trail is the page bar's, as an ask's: the Inbox above it, whatever was open before, a finger's 44px each way.
          const back = await app.run(`(() => { const b = document.querySelector(${J(`${npane} .pgh nav.u-cr .u-cr-it[data-parent]>.u-cr-a`)}); const r = b?.getBoundingClientRect(); return b && { name: b.textContent.trim(), w: r.width, h: r.height }; })()`);
          assert.equal(back?.name, "Inbox", `${tag} notice focus: up to the Inbox: ${J(back)}`);
          assert.ok(back.w >= 43.5 && back.h >= 43.5, `${tag} notice focus: a finger's 44px: ${J(back)}`);
          await lintHolds("notice focus");
        }
      });

      // m4: Notice Focus with the keys up for its reply line (in the foot): the Dock away, the foot on the
      // pane's foot, which stands on the keys.
      await one(`${tag} notice focus, the keyboard up`, async () => {
        await go(s.project, { kind: "needs", notice }, `!!document.querySelector(${J(`${npane} .akn-foot .akn-actions .btn`)})`);
        // The reply line, always there: its field is what the keys come up for.
        const field = `document.querySelector(${J(`${npane} .akn-foot .nc-line textarea`)})`;
        assert.ok(await app.run(`(${field}?.focus(), document.activeElement === ${field} && !!${field})`), `${tag}: Notice Focus's reply line`);
        await keysUp(app, height);
        await sleep(200);
        try {
          const m = await atEnd(npane, ":scope > .akv-a > .akn-foot");
          log("notice focus, the keyboard up", m);
          await keep("notice-focus-keyboard");
          const w = `${tag} notice focus, the keyboard up: ${J(m)}`;
          assert.ok(m.phone && m.kb, `${w}: the phone frame, the keys up`);
          assert.ok(Math.abs(m.paneBottom - m.frameFoot) <= 0.5, `${w}: the pane fills the frame`);
          assert.ok(Math.abs(m.bottom - m.paneBottom) <= 0.5, `${w}: the foot on the pane's foot`);
          assert.ok(m.bottom <= height - KEYS + 0.5, `${w}: the foot above the keys`);
          assert.ok(m.clear >= 23.5, `${w}: the words at least the ask's 24px clear of the foot`);
          assert.ok(m.overTop && m.onBar, `${w}: the foot covers nothing above it`);
        } finally {
          await keysDown(app);
          await sleep(200);
        }
      });
    }
    assert.deepEqual(failed, [], "every state on the foot");
  } finally {
    await app.close();
  }
});

// N1 where the ask fits whole: a big phone's screen (430x932) holds the whole secret-only ask, and its bar stood short of
// the foot by what the ask left (116px in Dark); now it meets it, the room left over the bar. Its own page, so the
// emulated screen never changes under the other cases (a metrics override, cleared, leaves classic scrollbars behind).
test("A secret-only ask that fits a big phone ends in its bar on the screen's foot, Dark and Light", async (t) => {
  const width = 430;
  const height = 932;
  const app = await openApp({ width, height, signal: t.signal });
  const shots = process.env.ASK_BAR_SHOTS || "";
  if (shots) mkdirSync(shots, { recursive: true });
  try {
    for (const mode of ["ink", "paper"]) {
      const tag = `${mode} big`;
      if (mode === "paper") {
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === 'paper' && !!document.querySelector('.col, .main')`, 30_000);
      }
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
      const project = madeId(cmd(app.hub, "project.create", { name: `Foot ${tag}` }));
      const thread = madeId(cmd(app.hub, "thread.create", { project, title: `Import the statements ${tag}` }));
      const title = `Add the bank's token ${tag}`;
      const out = cmd(app.hub, "ask.raise", { title, context: "The statement import needs it.", parts: [{ id: "s", kind: "secret", name: `bank-token-big-${mode}`, what: "A token to read the statements with", service: "The bank" }] }, thread);
      const ask = madeId(out) ?? rows(app.hub, "ask").find((a) => a.title === title)?.id;
      assert.ok(ask, J(out).slice(0, 400));
      const pane = `.main.akv[data-ask="${ask}"]`;
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(ask)} } })`);
      await app.until(`!!document.querySelector(${J(`${pane} .um-secret-stick > .um-secret-bar`)})`, 20_000);
      await app.run(`Promise.race([Promise.all(document.getAnimations().filter((a) => a.effect && a.effect.getComputedTiming().endTime !== Infinity).map((a) => a.finished.catch(() => null))), new Promise((r) => setTimeout(r, 1500))]).then(() => true)`);
      await sleep(150);
      const m = await app.run(footOf(pane, ".um-secret-stick > .um-secret-bar"));
      console.log(`measure ${tag} secret-only: foot ${m.top.toFixed(2)}..${m.bottom.toFixed(2)} of ${m.inner} (pane ${m.paneBottom.toFixed(2)}), clear ${m.clear.toFixed(2)}, padB ${m.padB}, scroll ${m.scroll.top}/${m.scroll.height}/${m.scroll.client}`);
      if (shots) {
        const g = await app.send("Page.captureScreenshot", { format: "jpeg", quality: 82 });
        writeFileSync(join(shots, `ask-bar-foot-secret-only-fits-phone-${width}x${height}-${mode === "ink" ? "dark" : "light"}.jpg`), Buffer.from(g.data, "base64"));
      }
      const w = `${tag}: ${J(m)}`;
      assert.ok(m.phone, `${w}: the phone frame`);
      assert.equal(m.dock, "off", `${w}: the open ask hides the dock`);
      assert.ok(m.scroll.height <= m.scroll.client + 1, `${w}: it fits whole`);
      assert.equal(m.position, "static", `${w}: the bar in the flow`);
      assert.ok(Math.abs(m.bottom - m.inner) <= 0.5 && Math.abs(m.bottom - m.paneBottom) <= 0.5, `${w}: the bar on the screen's foot and the pane's`);
      assert.ok(m.left >= -0.5 && m.left <= 0.5 && Math.abs(m.right - m.vw) <= 0.5, `${w}: edge to edge`);
      assert.ok(m.clear > 40, `${w}: the room left over the bar, not under it`);
      assert.ok(m.overTop && m.onBar, `${w}: the bar covers nothing above it`);
    }
  } finally {
    await app.close();
  }
});

// P2-1: a secret part with more after it (an answered question, read back under it; the ask is still the secret part's
// alone to answer, so its bar is still the page's one bar). The bar is no longer what ends the ask: it stays under its
// field (the secret box's own 20px), the part after it keeps its place under the bar, and the pane stays as tall as its
// words, as an ask with no bar's. The fault shows only where the pane has room to give, so the window is a narrow
// desktop or PWA one at the phone's layout (560x1200, under 600px): on a phone's screen (390x844, 430x932) the secret
// part alone takes ~800px over its bar, and with a part after it the ask outgrows the screen.
test("A secret part with more after it keeps its bar under its field, its pane as tall as its words, Dark and Light", async (t) => {
  const width = 560;
  const height = 1200;
  const app = await openApp({ width, height, signal: t.signal });
  const shots = process.env.ASK_BAR_SHOTS || "";
  if (shots) mkdirSync(shots, { recursive: true });
  try {
    for (const mode of ["ink", "paper"]) {
      const tag = `${mode} narrow`;
      if (mode === "paper") {
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === 'paper' && !!document.querySelector('.col, .main')`, 30_000);
      }
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
      const project = madeId(cmd(app.hub, "project.create", { name: `Foot ${tag}` }));
      const thread = madeId(cmd(app.hub, "thread.create", { project, title: `Import the statements ${tag}` }));
      const title2 = `Add the bank's token, then file ${tag}`;
      const out2 = cmd(app.hub, "ask.raise", {
        title: title2,
        context: "The statement import needs it.",
        parts: [
          { id: "s", kind: "secret", name: `bank-token-then-${mode}`, what: "A token to read the statements with", service: "The bank" },
          { id: "p", kind: "text", question: "Which account?" },
        ],
      }, thread);
      const ask2 = madeId(out2) ?? rows(app.hub, "ask").find((a) => a.title === title2)?.id;
      assert.ok(ask2, J(out2).slice(0, 400));
      cmd(app.hub, "ask.answer", { ask: ask2, part: "p", value: { kind: "text", text: "Current account" } });
      const pane2 = `.main.akv[data-ask="${ask2}"]`;
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(ask2)} } })`);
      await app.until(`!!document.querySelector(${J(`${pane2} .um-secret-stick > .um-secret-bar`)}) && document.querySelectorAll(${J(`${pane2} .akv-pt`)}).length >= 2`, 20_000);
      await app.run(`Promise.race([Promise.all(document.getAnimations().filter((a) => a.effect && a.effect.getComputedTiming().endTime !== Infinity).map((a) => a.finished.catch(() => null))), new Promise((r) => setTimeout(r, 1500))]).then(() => true)`);
      await sleep(150);
      const t = await app.run(footOf(pane2, ".um-secret-stick > .um-secret-bar"));
      const after = await app.run(`(() => {
        const v = document.querySelector(${J(pane2)}); const b = v.querySelector('.um-secret-stick > .um-secret-bar'); const a = v.querySelector(':scope > .akv-a');
        const next = [...v.querySelectorAll('*')].filter((e) => !e.contains(b) && !b.contains(e) && (b.compareDocumentPosition(e) & Node.DOCUMENT_POSITION_FOLLOWING) && e.getClientRects().length && getComputedStyle(e).visibility !== 'hidden' && (e.getBoundingClientRect().width > 1 || e.getBoundingClientRect().height > 1));
        return { count: next.length, top: Math.min(...next.map((e) => e.getBoundingClientRect().top)), bottom: Math.max(...next.map((e) => e.getBoundingClientRect().bottom)),
          a: getComputedStyle(a).display, pane: v.getBoundingClientRect().height, mb: getComputedStyle(b).marginBottom };
      })()`);
      console.log(`measure ${tag} secret, then more: foot ${t.top.toFixed(2)}..${t.bottom.toFixed(2)} of ${t.inner} (pane ${t.paneBottom.toFixed(2)}, grow ${t.paneGrow}), clear ${t.clear.toFixed(2)}, after ${J(after)}, scroll ${t.scroll.top}/${t.scroll.height}/${t.scroll.client}`);
      if (shots) {
        const g = await app.send("Page.captureScreenshot", { format: "jpeg", quality: 82 });
        writeFileSync(join(shots, `ask-bar-foot-secret-then-more-phone-${width}x${height}-${mode === "ink" ? "dark" : "light"}.jpg`), Buffer.from(g.data, "base64"));
      }
      const w2 = `${tag} secret, then more: ${J(t)} ${J(after)}`;
      assert.ok(t.phone, `${w2}: the phone frame`);
      assert.ok(t.scroll.height <= t.scroll.client + 1, `${w2}: it fits whole, so the pane has room to give`);
      assert.ok(after.count > 0 && after.top >= t.bottom - 0.5, `${w2}: the part after it keeps its place under the bar`);
      assert.ok(Math.abs(t.clear - 20) <= 0.5, `${w2}: the bar under its field, the secret box's own 20px (${t.clear})`);
      assert.equal(t.paneGrow, 0, `${w2}: the pane never grows to the foot`);
      assert.notEqual(after.a, "flex", `${w2}: the ask keeps its grid`);
      assert.ok(t.bottom < t.paneBottom - 40 && after.pane < t.inner - 40, `${w2}: the pane as tall as its words, the bar not on its foot`);
      assert.equal(after.mb, "0px", `${w2}: the bar ends nothing, so takes back none of the pane's foot`);
      assert.ok(t.overTop && t.onBar, `${w2}: the bar covers nothing above it`);
    }
  } finally {
    await app.close();
  }
});
