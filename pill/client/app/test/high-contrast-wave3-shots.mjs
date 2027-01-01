// Pictures of Windows' High Contrast (`forced-colors: active`) in the running app, before and after its third wave
// (itm_01MAXCMZ92KE1KD5JT1V78X2J5): the file viewer's own buttons, tracks and proposals, the way back to a thread's live
// end, a recording's Done wherever something can be spoken, and where the keyboard is on them. At the desktop (1440x900,
// a mouse), a tablet (834x1194), a phone (390x844) and the same phone on its side (844x390), the last three a finger. The
// places are high-contrast-forced-colors.test.mjs's too. Not a test of the suite.
//
//   CHROME=… node test/high-contrast-wave3-shots.mjs <folder> <an older build's dist>
//   (VIEWS=phone,tablet, MODES=ink and SCENES=^jump take some of them; SHEETS=only puts the sheets together again)
//
// Each place is taken `-before` in the same page with the older build's stylesheets in place of its own, so a pair is one
// file, scrolled as far, at one time. With no forced colors the two must be the same picture byte for byte: a difference
// is a failure (exit 1), but for the pill that says `Viewing…`, which moves by less than a pixel, and round
// which the thread's foot fades by a step or three of 255 otherwise, now the pill keeps no layer of its own. The sheets
// (`sheet-*.png`) are put together from what was taken.

import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { pickRevision } from "./canvas-focus-probe.mjs";
import { VERSIONS, cmd, registerKept, uploadKept, workbook } from "./deliverables-seed.mjs";
import { openChrome } from "./deliverables-voice-harness.mjs";
import * as D from "./dictation-inputs-lib.mjs";
import { DOCX, legalRedline } from "./docs-redline-fixture.mjs";
import { MODES, VIEWS, at, mouse, wait } from "./high-contrast-forced-colors-shots.mjs";
import { FILE_FIND, beside, dress, fileFind, followups, openFollowup } from "./high-contrast-followup-shots.mjs";
import { keyTo } from "./high-contrast-keyboard-shots.mjs";

const J = JSON.stringify;
export const HOME = { hash: "", ready: `!!document.querySelector('.col, .main') && __pill.the().status.caughtUp` };
/** The file open whole, wherever this size puts it. */
export const MAIN = "section.dlv:not([data-placement=inline])";
/** The first `selector` in sight, and the one of them with those words. */
export const seen = (selector) => `[...document.querySelectorAll(${J(selector)})].find((e) => e.getClientRects().length)`;
export const named = (selector, words) => `[...document.querySelectorAll(${J(selector)})].find((e) => e.getClientRects().length && ((e.getAttribute('aria-label') ?? '') === ${J(words)} || e.textContent.trim() === ${J(words)}))`;
export const go = (project, screen) => `(__pill.go(${J({ project, screen })}), true)`;
/** The wave's four sizes: the other waves' three, and the phone turned on its side. */
export const SIZES = [...VIEWS, { view: "landscape", width: 844, height: 390, finger: true, side: true }];

/** In the page, until it is loaded again: the hub refuses what a file keeps of an edit, as deliverables-short-wide-probe.mjs has it. */
const REFUSE_SAVES = `(() => {
  const post = Worker.prototype.postMessage, walk = (o, seen, deep) => {
    if (!o || typeof o !== 'object' || deep > 8 || seen.has(o) || ArrayBuffer.isView(o) || o instanceof ArrayBuffer || o instanceof Blob) return;
    seen.add(o);
    for (const k of Object.keys(o)) { if (o[k] === 'attachment.upload') o[k] = 'attachment.upload_refused'; else walk(o[k], seen, deep + 1); }
  };
  Worker.prototype.postMessage = function (m, ...rest) { try { walk(m, new WeakSet(), 0); } catch {} return post.call(this, m, ...rest); };
  return true;
})()`;

const LINE = "The Gulf opens first, on the second Monday of the quarter, and each region after it when its checks are done.\n\n";
/** Twelve changes to one function, so both ways to lay a diff out have lines to show. */
const DIFF = "--- a/src/rates.ts\n+++ b/src/rates.ts\n@@ -1,9 +1,11 @@\n export const plans = {\n   solo: 12,\n-  team: 11,\n+  team: 9.8,\n   business: 18,\n };\n-export const rate = (plan) => plans[plan];\n+export function rate(plan: Plan, seats: number) {\n+  return plans[plan] * stepFor(seats);\n+}\n export const floor = 3;\n";

/** A Google Sheet a thread linked, pulled once: the row that says so over the file, as a hub with no Google account draws it. */
function linked(hub, { project, thread }) {
  const name = "Q4 forecast.xlsx", mime = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", bytes = workbook(VERSIONS[1]), sha256 = createHash("sha256").update(bytes).digest("hex"), id = "1Q4ForecastQ4ForecastQ4ForecastQ4Forecast12";
  const made = cmd(hub, "deliverable.register", { project, thread, name, media_type: mime, source: { kind: "provider", provider: "google_workspace", external_id: id, url: `https://docs.google.com/spreadsheets/d/${id}/edit` }, external_version: '"v1"' }, thread);
  const deliverable = J(made).match(/"(del_[0-9A-HJKMNP-TV-Z]{26})"/)[1];
  cmd(hub, "deliverable.commit_revision", { deliverable, content_ref: { kind: "attachment", attachment: uploadKept(hub, name, mime, bytes) }, sha256, byte_size: bytes.length, summary: "Pulled from Google Sheets", external_version: `"v1"@${sha256}` }, thread);
  return deliverable;
}

/** The app with a file of every kind on the hub, beside what the other High Contrast scenes read. */
export async function openWave({ finger, dist = "", signal = null, webgl = false, ...size }) {
  const { seedShowcase, seedSignedLetter } = await import("../demo/deliverables-showcase.mjs");
  const app = await openFollowup({ width: size.width, height: size.height, hover: !finger, dist, webgl, signal });
  try {
    const w = await seedShowcase(app.hub, { log: () => {} });
    const keep = (name, mime, bytes) => registerKept(app.hub, { project: w.project, thread: w.thread, name, mime, bytes: Buffer.from(bytes) });
    const plan = (name) => keep(name, "text/markdown", "# Regional plan\n\nThe Gulf opens first, on the second Monday of the quarter.\n");
    app.wave = {
      project: w.project,
      thread: w.thread,
      files: {
        ...Object.fromEntries(Object.entries(w.files).map(([k, f]) => [k, f.deliverable])),
        // An editable Word file, so its Find has Replace.
        word: app.files.office,
        diff: keep("rates.diff", "text/x-diff", DIFF),
        big: keep("Field notes.md", "text/markdown", `# Field notes\n\n${LINE.repeat(Math.ceil((1.1 * 2 ** 20) / LINE.length))}`),
        log: keep("Import run.txt", "text/plain", LINE.repeat(Math.ceil((9 * 2 ** 20) / LINE.length))),
        broken: keep("Key art, cut short.png", "image/png", "\u0089PNG\r\n\u001a\n cut short"),
        page: keep("Walkthrough.html", "text/html", "<!doctype html><title>Walkthrough</title><h1>Four steps</h1><p>From basket to receipt.</p>"),
        json: keep("release flags.json", "application/json", J({ release: "2026.12", rollout: { gulf: 100, levant: 50 } })),
        redline: keep("Services Agreement.docx", DOCX, legalRedline()),
        signed: (await seedSignedLetter(app.hub, w)).deliverable,
        linked: linked(app.hub, w),
        archived: plan("Regional plan, last year.md"),
        drafted: plan("Regional plan.md"),
      },
    };
    const f = app.wave.files;
    cmd(app.hub, "deliverable.archive", { deliverable: f.archived, archived: true });
    cmd(app.hub, "deliverable.note_add", { deliverable: f.drafted, selector: { kind: "whole" }, body: "Name the second region too.", send: false });
    for (const [i, s] of [500_000, 2_000_000].entries()) cmd(app.hub, "deliverable.note_add", { deliverable: f.mp4, revision: w.files.mp4.head, selector: { kind: "time", start_us: s }, body: `Hold this frame longer (${i + 1}).`, send: true }, w.thread);
    app.asks = D.seedAsks(app, "wave 3");
    return app;
  } catch (e) {
    await app.close();
    throw e;
  }
}

/** Everything that moves and ends, ended; and two frames drawn. */
export const quiet = (app) => app.run(`Promise.race([Promise.allSettled(document.getAnimations().filter((a) => a.effect?.getComputedTiming().iterations !== Infinity).map((a) => a.finished)), new Promise((r) => setTimeout(r, 4000))]).then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`);
/** Whether the page stands but nothing of it is drawn: every point of it is the bare document (Chrome can lose a whole page as forced colors come on). */
export const GONE = `[[0.5, 0.5], [0.5, 0.05], [0.25, 0.92]].every(([x, y]) => document.elementsFromPoint(innerWidth * x, innerHeight * y).length <= 1)`;
/** The app at `scene`, opened, at one of `SIZES`: as `atScene`, the phone on its side drawn as a phone draws a page. */
export async function stand(app, o, scene) {
  await at(app, { ...o, hash: scene.hash, ready: scene.ready });
  if (o.side) await app.send("Emulation.setDeviceMetricsOverride", { width: o.width, height: o.height, deviceScaleFactor: 0, mobile: true, screenWidth: o.width, screenHeight: o.height });
  if (scene.open) await app.run(scene.open);
  if (scene.opened) await app.until(scene.opened, 45_000);
  await wait(600);
  if (scene.act) await scene.act(app, o);
  await quiet(app);
}
export const click = async (app, expr) => {
  await app.until(`!!(${expr})`, 15_000);
  await app.run(`(${expr}).click(), true`);
  await wait(300);
};

/** Each kind of file, and what it is drawn with once it is. */
const DRAWN = {
  md: ".dla-md-body", ts: ".dla-code-host", csv: ".dla-grid-c", diff: ".dla-seg", json: ".dla-tools, .dla-code-host", page: ".dla-html, iframe", png: ".dla-tools", broken: ".dlv-fallback .dlv-btn", mp3: ".dla-rate select", mp4: ".dla-review-chip",
  glb: ".dla-tools, canvas", pdf: ".dla-pdf-canvas", rtf: ".dlv-btn, .dla-tools", other: ".dlv-btn", big: ".dla-seg", log: ".dla-more", docx: ".dlv-office-doc .dlv-para", xlsx: ".dlv-grid td", pptx: ".dlv-od-slide", word: ".dlv-office-doc .dlv-para", redline: ".dlv-office-doc .dlv-para", signed: ".dlv-office-doc", linked: ".dlv-prov-row .dlv-prov-mode", archived: ".dlv-banner.dlv-archived .dlv-btn", drafted: ".dlv-tray-foot .dlv-btn",
};
export const KINDS = Object.keys(DRAWN);
/** The Find of a file open, `text` typed in it and its Replace out where there is one (a phone's always is). */
async function findIn(app, which, text, more) {
  const [field, count] = FILE_FIND[which];
  await fileFind(app, field, count, text);
  if (more && (await app.run(`!!(${seen(more)}) && (${seen(more)}).getAttribute('aria-expanded') !== 'true'`))) await click(app, seen(more));
}

/** Whether a file's bar, Previous and Next in it, is too narrow for the way back to the latest and the proposals' pill: Version history alone has them there (deliverables.css, `[data-steps="2"]`). */
const folds = (app) => app.run(`!!document.querySelector(${J(`${MAIN} .dlv-bar[data-steps="2"]`)}) && document.querySelector(${J(MAIN)}).clientWidth < 600`);

/** Whether all of `sel` shows across, in the page and in each strip that scrolls or cuts it. */
export const inSight = (sel) => `(() => {
  const el = document.querySelector(${J(sel)}), b = el?.getBoundingClientRect();
  if (!b?.width || b.left < -1 || b.right > innerWidth + 1) return false;
  for (let p = el.parentElement; p; p = p.parentElement) { const q = p.getBoundingClientRect(); if (getComputedStyle(p).overflowX !== 'visible' && (b.left < q.left - 1 || b.right > q.right + 1)) return false; }
  return true;
})()`;

/** The places of this wave, each as `stand` takes it. */
export function waves(app) {
  const { project, thread, files } = app.wave;
  const file = (kind, more = {}) => ({ ...HOME, name: kind, open: go(project, { kind: "deliverable", id: files[kind] }), opened: `!!document.querySelector(${J(DRAWN[kind].split(",").map((s) => `${MAIN} ${s.trim()}`).join(","))})`, ...more });
  const older = followups(app);
  return {
    file,
    // An older revision, whose bar offers Review and Edit.
    older: () => file("xlsx", {
      name: "xlsx-older",
      act: async (a) => {
        await click(a, seen(`${MAIN} .dlv-bar .dlv-rev-btn`));
        await click(a, `[...document.querySelectorAll('[role=menu][aria-label="Version history"] .dlv-rev-row')].find((x) => (x.querySelector('.dlv-rev-seq')?.textContent ?? '').trim() === 'Rev 1')`);
        await a.until((await folds(a)) ? `!!document.querySelector(${J(`${MAIN} .dlv-bar .dlv-head-btn`)})` : `!!(${seen(`${MAIN} .dlv-bar .dlv-head-btn`)})`, 15_000);
        await a.until(`!!(${seen(`${MAIN} .dlv-grid td`)})`, 30_000);
        await wait(500);
      },
    }),
    // A column of a workbook's figures picked: its foot says their sum, on a button of its own.
    range: () => file("xlsx", {
      name: "xlsx-range",
      sight: `!!(${seen(`${MAIN} .dlv-sheet-stat-pick`)})`,
      act: async (a) => {
        const cell = (at) => `document.querySelector(${J(`${MAIN} .dlv-grid td[data-cell="${at}"]`)})`;
        await a.until(`!!${cell("1:2")} && !!${cell("4:2")}`, 30_000);
        const press = (at, shiftKey) => a.run(`(() => { for (const type of ['mousedown', 'mouseup', 'click']) ${cell(at)}.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, shiftKey: ${shiftKey} })); return true; })()`);
        for (let i = 0; i < 5 && !(await a.run(`!!(${seen(`${MAIN} .dlv-sheet-stat-pick`)})`)); i++) {
          // Each on its own: the second reaches from the first only once the grid has taken it.
          await press("1:2", false);
          await a.until(`${cell("1:2")}?.getAttribute('aria-selected') === 'true'`, 5_000).catch(() => {});
          await press("4:2", true);
          await wait(700);
        }
        await a.until(`!!(${seen(`${MAIN} .dlv-sheet-stat-pick`)})`, 5_000);
      },
    }),
    // A proposal that waits: its Accept is the one filled.
    proposal: () => file("xlsx", {
      name: "xlsx-proposal",
      act: async (a) => {
        if (await folds(a)) await pickRevision(a, "Proposed");
        else await click(a, seen(`${MAIN} .dlv-bar .dlv-proposal-pill`));
        await a.until(`!!(${seen(`${MAIN} .dlv-banner.dlv-proposal .dlv-btn.is-primary`)}) && !!(${seen(`${MAIN} .dlv-grid td`)})`, 30_000);
        await wait(500);
      },
    }),
    // A contract in redline, its changes' drawer open.
    redline: () => file("redline", {
      name: "redline-open",
      act: async (a) => {
        if (!(await a.run(`!!(${seen(`${MAIN} .dlv-redline`)})`))) await click(a, seen(`${MAIN} .dlv-rl-open`));
        await a.until(`!!(${seen(`${MAIN} .dlv-redline .seg.dlv-seg`)})`, 15_000);
        await wait(500);
      },
    }),
    // A file of words whose save the hub refused: the line under its bar, with Retry. The page refuses them until it is loaded again.
    failed: () => file("md", {
      name: "md-failed",
      act: async (a) => {
        const own = registerKept(a.hub, { project, thread, name: `Kickoff ${Date.now().toString(36)}.md`, mime: "text/markdown", bytes: Buffer.from("# Kickoff\n\nThe Gulf opens first.\n") }), text = `document.querySelector(${J(`${MAIN} .dla-ed-text`)})`;
        await a.run(REFUSE_SAVES);
        await a.run(go(project, { kind: "deliverable", id: own }));
        await a.until(`/^Kickoff/.test(document.querySelector(${J(`${MAIN} .dlv-title`)})?.textContent ?? '') && !!document.querySelector(${J(`${MAIN} .dla-md-body`)})`, 30_000);
        await click(a, named(`${MAIN} button`, "Edit"));
        await a.until(`!!${text}`, 10_000);
        await a.run(`(${text}.focus(), ${text}.setSelectionRange(0, 0), true)`);
        await a.send("Input.insertText", { text: "Moved to Monday. " });
        await a.until(`!!(${seen(`${MAIN} .dlv-save-notice .dlv-retry`)})`, 20_000);
        await wait(500);
      },
    }),
    compare: () => file("xlsx", {
      name: "xlsx-compare",
      act: async (a) => {
        await waves(a).proposal().act(a);
        await click(a, named(`${MAIN} .dlv-proposal-actions .dlv-btn`, "Compare"));
        await a.until(`!!(${seen(`${MAIN} .dlv-grid td`)})`, 30_000);
        await wait(800);
      },
    }),
    // The far end of a Word file's tools, where a finger finds Edit or Pages (Text or Pages, of a file one can't edit).
    pages: () => file("docx", {
      name: "docx-pages",
      sight: inSight(`${MAIN} .dlv-office-viewswitch`),
      act: async (a) => {
        await a.until(`!!document.querySelector('${MAIN} .dlv-office-viewswitch')`, 15_000);
        // The tools go back to their start when they are drawn again, as they are a moment after the file opens.
        for (let i = 0; i < 10 && !(await a.run(inSight(`${MAIN} .dlv-office-viewswitch`))); i++) {
          await a.run(`(document.querySelector('${MAIN} .dlv-office-viewswitch').scrollIntoView({ block: 'nearest', inline: 'end', behavior: 'instant' }), true)`);
          await wait(500);
        }
      },
    }),
    // Notes beside the file, its filter a choice between open and resolved.
    notes: () => file("docx", {
      name: "docx-notes",
      act: async (a) => {
        if (!(await a.run(`!!(${seen(`${MAIN} .dlv-notes .dlv-seg`)})`))) await click(a, seen(`${MAIN} .dlv-notes-btn`));
        await a.until(`!!(${seen(`${MAIN} .dlv-notes .dlv-seg`)})`, 10_000);
        await wait(500);
      },
    }),
    // A Word file's Find with Replace, with Match case on.
    find: () => file("word", {
      name: "word-find",
      act: async (a) => {
        await wait(500);
        await findIn(a, "office", "levant", `${MAIN} .dlv-docfind .dlv-docfind-more`);
        const on = named(".dlv-docfind button[aria-pressed]", "Match case");
        if (await a.run(`!!(${on}) && (${on}).getAttribute('aria-pressed') !== 'true'`)) await click(a, on);
        if (await a.run(`!!(${on})`)) await a.run(`(() => { const i = ${seen(FILE_FIND.office[0])}; i.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'Levant'); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
        await a.until(`/[1-9]/.test(${seen(FILE_FIND.office[1])}?.textContent ?? '')`, 10_000);
        await wait(400);
      },
    }),
    sheetFind: () => file("xlsx", { name: "xlsx-find", act: async (a) => (await wait(500), await findIn(a, "sheet", "Gulf")) }),
    // Away from a thread's end, without a jump in its history: the round way back.
    latest: () => ({
      ...HOME,
      name: "jump-latest",
      open: go(app.find.project, { kind: "thread", id: app.find.thread }),
      opened: `!!document.querySelector('.th .msgs [data-k]')`,
      act: async (a) => {
        const [x, y] = await a.run(`(() => { const b = document.querySelector('.th .msgs').getBoundingClientRect(); return [(b.left + b.right) / 2, (b.top + b.bottom) / 2]; })()`);
        for (let i = 0; i < 6 && !(await a.run(`!!(${seen(".desk-band > .desk-dn")})`)); i++) {
          await a.send("Input.dispatchMouseEvent", { type: "mouseWheel", x, y, deltaX: 0, deltaY: -500 });
          await wait(500);
        }
        await a.until(`!!(${seen(".desk-band > .desk-dn")})`, 5_000);
        await wait(700);
      },
    }),
    // The pill that says which day is in view, that day's words set to a pill an odd or an even number of pixels wide.
    viewing: (odd) => ({ ...older.jump(), name: `jump-viewing-${odd ? "odd" : "even"}`, act: async (a) => (await older.jump().act(a), await day(a, odd)) }),
  };
}
/** Days as the pill says one, until its box is an odd (or an even) number of pixels wide; answers the day and the width. */
export async function day(app, odd) {
  const got = await app.run(`(() => { const p = document.querySelector('.tf-jump'), n = p.querySelector('.tf-jump-d .num'); for (const m of ['Dec', 'Nov', 'Oct', 'Sep', 'May', 'Jul']) for (let d = 1; d < 29; d++) { n.firstChild.data = m + ' ' + d; const w = p.offsetWidth; if (w % 2 === ${odd ? 1 : 0}) return [n.textContent, w]; } return null; })()`);
  if (!got) throw new Error(`no day makes the pill ${odd ? "odd" : "even"}`);
  await wait(200);
  return got;
}

/**
 * Where something can be spoken, each opened as a member opens it: `host` the part the recorder takes over, `mic` what
 * holds its mic, `sends`: whether it can go straight out (so a finger can swipe Done up, and Done turns into Send).
 */
export const RECORDERS = [
  { name: "the message box", key: "message", sends: true, host: `document.querySelector('.th form.comp')`, open: async (app) => (await app.run(go(app.find.project, { kind: "thread", id: app.find.thread })), await app.until(`!!document.querySelector('.th form.comp [data-mic]') && !!document.querySelector('.th .msgs [data-k]')`, 30_000)) },
  {
    name: "the in-app chat",
    key: "chat",
    sends: true,
    host: `document.querySelector('.iac-field')`,
    open: async (app) => {
      await app.run(`__pill.inApp.standIn({ feed: { rev: 1, thread: "thr_stand_in", typing: false, in_app_read_at: 1, messages: [{ message_id: "m1", side: "in", text: "Moved to Thursday, 15:00.", at: Date.now() - 60_000 }], reactions: {} } }).then(() => (__pill.go({ project: null, screen: { kind: "in-app" } }), true))`);
      await app.until(`!!document.querySelector('.iac-field [data-mic]')`, 15_000);
    },
  },
  { name: "a comment", key: "comment", host: `document.querySelector('.main.akv .pgv .pgr form.cmb')`, open: (app) => D.openPageNote(app) },
  {
    name: "a file's note",
    key: "note",
    host: `document.querySelector(${J(`${MAIN} .dlv-notes-field`)})`,
    open: async (app) => {
      await app.run(go(app.wave.project, { kind: "deliverable", id: app.wave.files.md }));
      await app.until(`!!document.querySelector(${J(`${MAIN} .dla-md-body`)})`, 45_000);
      await wait(600);
      if (!(await app.run(`!!(${seen(`${MAIN} .dlv-notes-field [data-mic]`)})`))) await click(app, seen(`${MAIN} .dlv-notes-btn`));
      await app.until(`!!(${seen(`${MAIN} .dlv-notes-field [data-mic]`)})`, 10_000);
    },
  },
  { name: "an ask's note", key: "ask", host: `document.querySelector('article.ask .anote')`, open: (app) => D.openNote(app, app.asks) },
];
/** A recorder opened with the recording in `phase`: `recording` (Done ready), `starting` or `working` (Done waits). */
export async function record(app, r, phase = "recording") {
  await app.run(`__pill.dictation.levels("demo").then(() => true)`);
  await r.open(app);
  await wait(500);
  await app.run(D.intoView(r.host));
  r.mic = await app.run(`${r.host}.querySelector('[data-mic]').dataset.mic`);
  await phaseOf(app, r, phase);
}
export async function phaseOf(app, r, phase) {
  if (!(await D.settle(app, `__pill.dictation.stage(${J(phase)}, { who: ${J(r.mic)}, levels: "demo", since: Date.now() - 4000 })`))) throw new Error(`${r.name}: ${phase} refused`);
  await app.until(`${r.host}?.querySelector('.vcb')?.dataset.voicePhase === ${J(phase)}`, 8_000);
  await app.run(D.intoView(r.host));
  await wait(500);
}
export const DONE = ".vcb > .vcb-done";
export async function unrecord(app) {
  await app.run(`__pill.dictation.swipe(null).then(() => true)`).catch(() => {});
  await D.settle(app, `__pill.dictation.stage(null)`);
  await app.until(`!document.querySelector('.vcb')`, 8_000);
}
/** Whichever way a recorder's Done is told: its own scene, for a picture. */
const recorder = (r, phase) => ({ ...HOME, name: `done-${r.key}-${phase === "recording" ? "ready" : "waits"}`, act: (app) => record(app, r, phase), done: unrecord, clock: true });

/**
 * In the page: every control of the file in view, and of what floats over it, with an edge 2px or thicker drawn round it:
 * its border as the browser paints it, or a line of its shadow, its own or a layer's of its own. `tops`: the middle of
 * each clear edge over a control nothing covers, where a ring would be on the screen; `n`: how many controls were read.
 */
export const THICK = (not = [], within = MAIN) => `(() => {
  const S = ['Top', 'Right', 'Bottom', 'Left'], none = (c) => c === 'transparent' || /^rgba.*, *0\\)$|[/] *0\\)$/.test(c), px = (v) => parseFloat(v) || 0, thick = [], tops = [];
  const file = document.querySelector(${J(within)}), roots = [file, ...document.querySelectorAll('.upop, [role=menu], .dlv-filter-pop, .vhv')].filter((e) => e?.getClientRects().length);
  const all = [...new Set(roots.flatMap((r) => [...r.querySelectorAll('button, select, textarea, summary, input:not([type=checkbox], [type=radio], [type=file], [type=hidden]), [role=button], [role=tab], [role=radio], .dlv-find-well, .dlv-mfind-field, .dlv-mfind-by, .dlv-pill-plate, .dlv-sig-face, .seg, .dla-seg, .dla-stepper, .dlv-office-viewswitch')]))].filter((e) => e.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true }) && e.getBoundingClientRect().width > 4 && !${J(not)}.some((s) => e.closest(s)));
  for (const e of all) {
    const is = e.tagName.toLowerCase() + '.' + [...e.classList].join('.'), name = (e.getAttribute('aria-label') ?? e.textContent.trim()).slice(0, 30), b = e.getBoundingClientRect();
    for (const p of [null, '::before', '::after']) {
      const s = getComputedStyle(e, p);
      if (p && (s.content === 'none' || s.content === 'normal')) continue;
      // A corner's mark made of its own borders alone, two of them clear, goes round nothing.
      const room = (a, b, c) => px(s[a]) - (s.boxSizing === 'border-box' ? px(s['border' + b + 'Width']) + px(s['border' + c + 'Width']) : 0);
      if (p && room('width', 'Left', 'Right') <= 0 && room('height', 'Top', 'Bottom') <= 0 && S.some((k) => none(s['border' + k + 'Color']))) continue;
      for (const k of S) if (px(s['border' + k + 'Width']) >= 2 && s['border' + k + 'Style'] !== 'none' && !none(s['border' + k + 'Color'])) { thick.push({ is: is + (p ?? ''), name, by: 'border ' + s['border' + k + 'Width'], colour: s['border' + k + 'Color'] }); break; }
      for (const m of s.boxShadow.matchAll(/(rgba?\\([^)]*\\)|color\\([^)]*\\)) 0px 0px 0px ([\\d.]+)px/g)) if (px(m[2]) >= 2 && !none(m[1])) thick.push({ is: is + (p ?? ''), name, by: 'shadow ' + m[2] + 'px', colour: m[1] });
    }
    const s = getComputedStyle(e), wide = px(s.borderTopWidth), x = (b.left + b.right) / 2;
    // (The middle of one 2px wide is on the hairline a track has round it: that one's style is read above.)
    if (wide > 2 && b.top >= 0 && b.bottom <= innerHeight && b.left >= 0 && b.right <= innerWidth && [b.top + 1, b.bottom - 1].every((y) => e.contains(document.elementFromPoint(x, y)))) tops.push({ is, name, at: [-0.2, -0.1, 0, 0.1, 0.2].flatMap((k) => [[x + k * b.width * 0.8, b.top + wide / 2], [x + k * b.width * 0.8, b.bottom - wide / 2]]) });
  }
  return { n: all.length, thick, tops };
})()`;

/**
 * What a picture is cropped to: `parts` in sight, those one under another in one piece, each the whole width of `wide` (or
 * the parts' own), moved off any line of words, field or button it would cut. What a list or a pane cuts itself is not.
 */
/** Widened until no words are cut at its edge, but where a picture is asked for `close`: then it is of its parts alone, whatever runs on behind them. */
const CROP = (parts, wide, pad, close) => `(() => {
  const boxes = ${J(parts)}.flatMap((s) => [...document.querySelectorAll(s)]).filter((e) => e.checkVisibility({ checkVisibilityCSS: true })).map((e) => e.getBoundingClientRect()).filter((b) => b.width > 1 && b.height > 1 && b.bottom > 0 && b.top < innerHeight).sort((a, b) => a.top - b.top);
  const file = ${J(wide)} && document.querySelector(${J(wide)})?.getBoundingClientRect(), kept = new Map(), words = [];
  const cut = (a, b) => ({ left: Math.max(a.left, b.left), top: Math.max(a.top, b.top), right: Math.min(a.right, b.right), bottom: Math.min(a.bottom, b.bottom) });
  const shown = (e) => {
    if (!e) return { left: 0, top: 0, right: innerWidth, bottom: innerHeight };
    if (!kept.has(e)) { const up = shown(e.parentElement ?? e.getRootNode().host), s = getComputedStyle(e); kept.set(e, s.overflowX === 'visible' && s.overflowY === 'visible' ? up : cut(up, e.getBoundingClientRect())); }
    return kept.get(e);
  };
  const add = (q, e) => { const z = cut(q, shown(e)); if (z.right - z.left > 1 && z.bottom - z.top > 1) words.push(z); };
  const read = (root) => {
    const w = document.createTreeWalker(root, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT);
    for (let n = w.nextNode(); n; n = w.nextNode()) {
      if (n.nodeType === 1) { if (n.shadowRoot) read(n.shadowRoot); if (n.matches('input, textarea, button, canvas.vcb-wave') && n.getClientRects().length) add(n.getBoundingClientRect(), n.parentElement ?? n.getRootNode().host); }
      else if (n.data.trim() && n.parentElement?.checkVisibility()) { const g = document.createRange(); g.selectNodeContents(n); for (const q of g.getClientRects()) add(q, n.parentElement); }
    }
  };
  read(document.body);
  const groups = [];
  for (const b of boxes) { const g = groups.at(-1); if (g && b.top <= g.bottom + 16) Object.assign(g, { left: Math.min(g.left, b.left), right: Math.max(g.right, b.right), bottom: Math.max(g.bottom, b.bottom) }); else groups.push({ left: b.left, top: b.top, right: b.right, bottom: b.bottom }); }
  const out = [];
  for (const g of groups) {
    let l = file ? file.left : g.left - ${pad}, r = file ? file.right : g.right + ${pad}, t = g.top - ${pad}, b = g.bottom + ${pad};
    const cutY = (y) => words.find((q) => q.bottom - q.top < 200 && q.right > l && q.left < r && q.top < y - 0.5 && q.bottom > y + 0.5), cutX = (x) => words.find((q) => q.right - q.left < innerWidth * 0.9 && q.bottom > t && q.top < b && q.left < x - 0.5 && q.right > x + 0.5);
    const inside = () => { l = Math.max(0, l); t = Math.max(0, t); r = Math.min(innerWidth, r); b = Math.min(innerHeight, b); };
    inside();
    for (let i = 0, q; i < ${close ? 0 : 60} && (q = cutY(b)); i++) b = q.bottom + 4;
    for (let i = 0, q; i < ${close ? 0 : 60} && (q = cutY(t)); i++) t = q.top - 4;
    if (!file) { for (let i = 0, q; i < ${close ? 0 : 60} && (q = cutX(r)); i++) r = q.right + 4; for (let i = 0, q; i < ${close ? 0 : 60} && (q = cutX(l)); i++) l = q.left - 4; }
    inside();
    const was = out.at(-1);
    if (was && t <= was[3]) Object.assign(was, [Math.min(l, was[0]), was[1], Math.max(r, was[2]), Math.max(b, was[3])]);
    else out.push([l, t, r, b]);
  }
  return out.map(([l, t, r, b]) => [l, t, r - l, b - t].map((v) => Math.round(v)));
})()`;
/** A thread scrolled up a little, until its lower edge is between two lines of words and not across one. */
const LINES = `(() => {
  const m = document.querySelector('.th .msgs'), edge = () => Math.min(m.getBoundingClientRect().bottom, document.querySelector('.th form.comp').getBoundingClientRect().top);
  const crossed = (root, y) => {
    const w = document.createTreeWalker(root, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT);
    for (let n = w.nextNode(); n; n = w.nextNode()) {
      if (n.nodeType === 1) { if (n.shadowRoot && crossed(n.shadowRoot, y)) return true; continue; }
      if (!n.data.trim() || !n.parentElement?.checkVisibility()) continue;
      const g = document.createRange(); g.selectNodeContents(n);
      if ([...g.getClientRects()].some((q) => q.width > 1 && q.top < y + 1 && q.bottom > y - 1)) return true;
    }
    return false;
  };
  for (let i = 0; i < 60 && crossed(m, edge()); i++) m.scrollTop -= 2;
  return true;
})()`;

export const BAR = `${MAIN} > .dlv-bar`, ROW = `${MAIN} > .dlv-row > *`, FOOT = `${MAIN} > .dlv-bottom, ${MAIN} > .dlv-foot`;
/** The file's bars at its top, and its foot with them. */
export const top = (...more) => [BAR, ROW, ...more], both = (...more) => [BAR, ROW, FOOT, ...more];
/** At size `v`: a place shown at the `sizes` named, `parts` of it as wide as the file; and one with the keyboard on `target`, cut round it. */
export const framed = (v) => {
  const at = (sizes, scene, parts, more = {}) => (sizes.split(" ").includes(v.view) ? [{ ...scene, parts, wide: MAIN, pad: 0, ...more }] : []);
  return { at, keyed: (sizes, scene, name, target, parts, more = {}) => at(sizes, { ...scene, name: `keys-${name}` }, parts, { focus: target, wide: "", pad: 14, ...more }) };
};

/** The pictures of the sheets, at one size: which place, the keyboard on which control, and what of it is shown. */
function pictures(app, v) {
  const w = waves(app), { at, keyed } = framed(v);
  const lined = async (a) => (await a.run(LINES), await wait(500));
  const say = RECORDERS.flatMap((r) => ["recording", r.sends ? "starting" : "working"].map((phase) => ({ ...recorder(r, phase), parts: [{ message: ".th form.comp", chat: ".iac-field", comment: "form.cmb", note: `${MAIN} .dlv-notes-field`, ask: "article.ask .anote" }[r.key]], wide: "", pad: r.key === "ask" ? 12 : 16 })));
  return [
    ...at("phone tablet", w.file("md"), top()),
    ...at("phone tablet", w.older(), top()),
    ...at("phone tablet", w.proposal(), both(`${MAIN} .dlv-banner.dlv-proposal`)),
    ...at("phone tablet desktop", w.file("diff"), top(`${MAIN} .dla-tools`)),
    ...at("phone tablet", w.file("pdf"), top(`${MAIN} .dla-tools, ${MAIN} .pdfe-bar`)),
    ...at("phone tablet desktop landscape", w.file("docx"), both(`${MAIN} .dlv-office-tools`)),
    ...at("phone tablet landscape", w.pages(), both(`${MAIN} .dlv-office-tools`)),
    ...at("phone tablet desktop landscape", { ...w.range(), name: "xlsx" }, both(`${MAIN} .dlv-formula`, `${MAIN} .dlv-sheet-foot`)),
    ...at("phone tablet landscape", w.file("pptx"), both(`${MAIN} .dlv-office-tools`)),
    ...at("tablet phone", w.redline(), top(`${MAIN} .dlv-office-tools`, `${MAIN} .dlv-redline .seg.dlv-seg`, `${MAIN} .dlv-redline .dlv-rl-card[data-on]`)),
    ...at("desktop", w.notes(), [BAR, `${MAIN} .dlv-notes .dlv-seg`]),
    ...at("phone tablet desktop", { ...w.latest(), act: async (a) => (await w.latest().act(a), await lined(a)) }, [".th .desk-band > .desk-dn", ".th form.comp"], { wide: ".th", pad: 12 }),
    ...[true, false].flatMap((odd) => at("phone tablet desktop", { ...w.viewing(odd), act: async (a) => (await followups(a).jump().act(a), await lined(a), await day(a, odd)) }, [".tf-jump"], { wide: ".th", pad: 12 })),
    ...say,
    ...keyed("phone tablet", w.file("md"), "more", seen(`${MAIN} > .dlv-bar [aria-label="More"]`), [BAR], { wide: MAIN, pad: 0 }),
    ...["Unified", "Split"].flatMap((word) => keyed("tablet desktop", w.file("diff"), word.toLowerCase(), named(`${MAIN} .dla-seg > button`, word), [`${MAIN} .dla-seg`])),
    ...keyed("tablet", w.find(), "match-case", named(".dlv-docfind button[aria-pressed]", "Match case"), [".dlv-docfind"]),
    ...keyed("tablet", w.redline(), "markup", seen(`${MAIN} .dlv-redline .dlv-rl-row [role=radio][aria-checked=true]`), [`${MAIN} .dlv-redline .dlv-rl-row`]),
    ...keyed("landscape", w.find(), "replace", named(".dlv-mfind .dlv-mfind-act, .dlv-mfind-foot .dlv-mfind-act", "Replace"), [BAR], { wide: MAIN, pad: 0 }),
    ...keyed("desktop", w.file("xlsx"), "sheet-tab", seen(`${MAIN} .dlv-sheet-foot .dlv-tab[aria-selected=true]`), [`${MAIN} .dlv-sheet-foot .dlv-tab`], { pad: 4 }),
    ...keyed("desktop", w.proposal(), "accept", seen(`${MAIN} .dlv-proposal-actions .dlv-btn.is-primary`), [`${MAIN} .dlv-proposal-actions`]),
    ...RECORDERS.filter((r) => /chat|comment/.test(r.key)).flatMap((r) => keyed("phone desktop", recorder(r, "recording"), `done-${r.key}`, `${r.host}.querySelector(${J(DONE)})`, say.find((s) => s.name === `done-${r.key}-ready`).parts)),
  ];
}

/** How two pictures differ: how many pixels, by how many steps at most, and the box they are in; with a `pill`, the most steps `beyond` it and, further out than its fade reaches (`round`), how many pixels are `far` (one step inside the foot's `fold` is not: a gradient's grain, laid again as the pill over it is). `again` is `b` taken once more: a pixel that was not the same in those two is `moving`, not one of `pixels`, unless it is further off than rounding. */
const apart = (app, a, b, { pill = null, round = null, fold = null } = {}, again = null) => app.run(`(async () => {
  const read = async (d) => { const img = await createImageBitmap(new Blob([Uint8Array.from(atob(d), (c) => c.charCodeAt(0))], { type: 'image/png' })), c = new OffscreenCanvas(img.width, img.height).getContext('2d'); c.drawImage(img, 0, 0); return c.getImageData(0, 0, img.width, img.height); };
  const [x, y, z] = await Promise.all([${[a, b, again ?? b].map((p) => `read(${J(p.toString("base64"))})`)}]);
  if (x.width !== y.width || x.height !== y.height) return { pixels: -1, moving: 0, steps: 255, box: null };
  const out = { pixels: 0, moving: 0, steps: 0, beyond: 0, far: 0, box: [1e9, 1e9, -1, -1] }, pill = ${J(pill)}, round = ${J(round)}, fold = ${J(fold)}, past = (q, x, y) => x < q[0] || y < q[1] || x > q[2] || y > q[3];
  for (let i = 0; i < x.data.length; i += 4) { const d = Math.max(...[0, 1, 2].map((k) => Math.abs(x.data[i + k] - y.data[i + k]))); if (d) { const [px, py] = [(i / 4) % x.width, Math.floor(i / 4 / x.width)], q = out.box, moves = d <= ${ROUNDED} && [0, 1, 2].some((k) => y.data[i + k] !== z.data[i + k]); out[moves ? 'moving' : 'pixels']++; out.steps = Math.max(out.steps, d); if (pill && past(pill, px, py)) out.beyond = Math.max(out.beyond, d); if (round && !moves && past(round, px, py) && !(fold && d <= 1 && !past(fold, px, py))) out.far++; out.box = [Math.min(q[0], px), Math.min(q[1], py), Math.max(q[2], px), Math.max(q[3], py)]; } }
  return out;
})()`);

/** The page's time held where it is, and each frame's: a recording's clock and its wave stand still between two pictures. */
export const HOLD = `(() => { const d = Date.now(), p = performance.now(), frame = window.requestAnimationFrame.bind(window); Date.now = () => d; performance.now = () => p; window.requestAnimationFrame = (f) => frame(() => f(p)); return true; })()`;
/** One pixel by a step or two of 255: a curve's edge, rounded the other way. */
const ROUNDED = 8;
/** How many such pixels may differ between two pictures of one page standing still: a hint's corners are drawn again with it. */
const STILL = 4;
const stepped = (n) => `${n} step${n === 1 ? "" : "s"}`;
/** What the fade round the `Viewing…` pill may be lighter or darker by, of 255: rounding alone, too little to see. */
const FADED = 4;
/** And how far out from the pill it may: past it, the picture is held to what any other is, one pixel at most. */
const REACH = 48;
/** The fade the words pass under at a thread's foot (thread-reading.css, `.desk::before`), as the picture has it. */
const FOLD = `(() => { const d = document.querySelector('.th > .desk'), b = d.getBoundingClientRect(), k = devicePixelRatio, h = parseFloat(getComputedStyle(d, '::before').height); return h > 0 ? [b.left * k, (b.top - h) * k, b.right * k, b.top * k] : null; })()`;

/** The pairs of a wave, `of` its pictures at each size, in `open`'s app; and what came of them. */
export async function take(out, older, { wave = 3, open = openWave, of = pictures } = {}) {
  const { dist, swap } = beside(resolve(older));
  console.log(`older sheets: ${J(swap)}`);
  const result = { taken: [], same: [], rounded: [], meant: [], failed: [] };
  const only = new RegExp(process.env.SCENES ?? ".");
  await Promise.all(SIZES.filter((v) => (process.env.VIEWS ?? v.view).split(",").includes(v.view)).map(async (v) => {
    const app = await open({ ...v, dist });
    try {
      await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
      const list = of(app, v).filter((p) => only.test(p.name));
      const png = async () => {
        await app.run(`(() => { for (const x of document.getAnimations()) if (x.effect?.getComputedTiming().iterations === Infinity) { x.pause(); x.currentTime = 0; } return new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))); })()`);
        return Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64");
      };
      for (const mode of (process.env.MODES ?? MODES.join()).split(","))
        for (const forced of [true, false])
          for (const p of list) {
            const name = `${p.name}-${v.view}-${forced ? "hc" : "normal"}-${mode === "ink" ? "dark" : "light"}`;
            try {
              await stand(app, { ...v, mode, forced }, p);
              // In the corner, over nothing, or on what is pictured under a mouse.
              const [x, y] = p.over && !v.finger ? await app.run(`(() => { const b = document.querySelector(${J(p.over)}).getBoundingClientRect(); return [(b.left + b.right) / 2, (b.top + b.bottom) / 2]; })()`) : [v.width - 2, v.height - 2];
              await mouse(app, "mouseMoved", x, y);
              await app.run(`(document.activeElement?.blur(), true)`);
              const keyboard = async () => {
                await app.run(`(document.querySelector('[data-hc-key]')?.removeAttribute('data-hc-key'), (${p.focus}).setAttribute('data-hc-key', ''), true)`);
                await keyTo(app, "[data-hc-key]");
              };
              if (p.focus) await keyboard();
              await app.run(HOLD);
              // A field's caret blinks on a clock of its own: not drawn, or, where High Contrast draws it all the same, held.
              await app.run(`(document.head.append(Object.assign(document.createElement('style'), { textContent: '*{caret-color:transparent!important;caret-animation:manual!important}' })), true)`);
              await wait(400);
              await quiet(app);
              const say = { name, scene: p.name, view: v.view, mode, forced };
              const seenYet = async () => !p.sight || (await app.run(p.sight));
              const held = async () => !p.focus || (await app.run(`!!document.activeElement?.matches('[data-hc-key]:focus-visible')`));
              if (/^jump-viewing/.test(p.name)) [say.day, say.near] = await app.run(`(() => { const p = document.querySelector('.tf-jump'), b = p.getBoundingClientRect(); return [[p.querySelector('.tf-jump-d .num').textContent, p.offsetWidth], [b.left - 6, b.top - 6, b.width + 12, b.height + 12].map(Math.round)]; })()`);
              const worn = async (old) => (await dress(app, swap, old), await p.wear?.(app, old ? resolve(older) : null), await quiet(app), await png());
              // Taken again until nothing but the stylesheets changed between the two: the older one is the same again after.
              let was, now, again, still = false, off = null;
              const alike = async (x, y) => (off = x.equals(y) ? null : await apart(app, x, y), !off || (off.pixels <= STILL && off.steps <= ROUNDED));
              for (let i = 0; i < 5 && !still; i++) {
                if (!(await seenYet())) await p.act(app, v);
                if (!(await held())) await keyboard();
                was = await worn(true);
                now = await worn(false);
                // Measured as the picture is: a thread's rows settle after it opens, and a crop from before would cut a line.
                say.crops = await app.run(CROP(p.parts, p.wide, p.pad, p.close));
                again = await worn(true);
                still = await alike(was, again);
                // With High Contrast on the two are not held to each other, so the newer one is taken twice too: a page not drawn yet is no picture of it.
                if (forced) still &&= (await alike(now, await worn(false))) && !(await app.run(GONE));
                still &&= (await held()) && (await seenYet());
              }
              if (!still) throw new Error("the page would not stand still between two pictures, lost the keyboard or what it is of, or drew nothing" + (off ? `: ${J(off)}` : ""));
              if (!say.crops.length) throw new Error("nothing of it is in sight");
              await dress(app, swap, false);
              if (!forced && now.equals(was)) result.same.push(name);
              else if (!forced) {
                const area = (m) => app.run(`(() => { const b = document.querySelector('.tf-jump').getBoundingClientRect(), k = devicePixelRatio, m = ${m}; return [(b.left - m) * k, (b.top - m) * k, (b.right + m) * k, (b.bottom + m) * k]; })()`);
                const near = /^jump-viewing/.test(p.name) ? { pill: await area(8), round: await area(REACH), fold: await app.run(FOLD) } : {};
                const by = await apart(app, now, was, near, again);
                if (near.pill) console.log(`pill ${name}: its box ${J(near.pill)}, its fade's ${J(near.round)}, the foot's ${J(near.fold)}, what differs ${J(by)}`);
                if (by.box && by.pixels <= 1 && by.steps <= ROUNDED) result.rounded.push({ name, ...by });
                else if (near.pill && by.box && by.beyond <= FADED && by.far <= 1) result.meant.push({ name, scene: p.name, view: v.view, mode, ...by });
                else result.failed.push(`${name}: not the same picture with no forced colors: ${J(by)}`);
              }
              writeFileSync(join(out, `${name}-before.png`), was);
              writeFileSync(join(out, `${name}.png`), now);
              result.taken.push(say);
              console.log(`shot ${name} ${J(say.crops)}${forced && now.equals(was) ? " THE SAME" : ""}${off ? ` still but for ${J(off)}` : ""}`);
            } catch (e) {
              result.failed.push(`${name}: ${String(e.message).slice(0, 400)}`);
              console.log(`FAIL ${result.failed.at(-1)}`);
              await app.shot(join(out, `failed-${name}.png`)).catch(() => {});
            }
            if (p.done) await p.done(app).catch(() => {});
          }
    } finally {
      await app.close();
    }
  }));
  writeFileSync(join(out, "result.json"), J(result, null, 1));
  console.log(`high contrast wave ${wave}: ${result.taken.length} pairs in ${out}; with no forced colors ${result.same.length} the same byte for byte, ${result.rounded.length} but for one pixel, and any that moved between two pictures of the older page, by at most ${ROUNDED} steps of 255 (${J(result.rounded.map((x) => [x.name, x.pixels, x.moving, x.steps]))}), ${result.meant.length} the Viewing pill, and round it at most ${FADED} steps (${J(result.meant.map((x) => [x.name, x.steps, x.beyond]))}); ${result.failed.length} failed`);
  return result;
}

/** What each picture is of, on a sheet. */
const SAYS = {
  md: "A file's header", "xlsx-older": "An older revision", "xlsx-proposal": "A proposal to accept", diff: "A diff, Unified or Split", pdf: "A PDF's page and zoom", docx: "Word", "docx-pages": "Word, Edit or Pages at the end of its tools", xlsx: "Excel", pptx: "PowerPoint", "redline-open": "Tracked changes", "docx-notes": "Notes beside a file",
  "jump-latest": "Jump to latest", "jump-viewing-odd": "Viewing, an odd width", "jump-viewing-even": "Viewing, an even width",
  "done-message": "Message box", "done-chat": "In-app chat", "done-comment": "Comment", "done-note": "Note on a file", "done-ask": "Note on an ask",
  "keys-more": "More", "keys-unified": "Unified, the chosen half", "keys-split": "Split, the other half", "keys-match-case": "Match case, switched on", "keys-markup": "Tracked changes, the chosen part", "keys-replace": "Replace", "keys-sheet-tab": "A sheet's tab", "keys-accept": "Accept", "keys-done-chat": "Done, in-app chat", "keys-done-comment": "Done, comment",
};
export const PLACE = { phone: "Phone", landscape: "Phone on its side", tablet: "Tablet", desktop: "Desktop" };
const REST = "The PDF editor's tools, a file's notes, an archive, a web page's switches, New slide and a workbook's filter are the fourth wave's (high-contrast-wave4-shots.mjs).";
/** The sheets, from the pictures taken: `rows` a heading and the scenes under it, at one size, in one mode. */
function deck(result) {
  const modes = MODES.map((mode) => [mode, mode === "ink" ? "dark" : "light"]), group = (view, scenes, mode, words = "") => ({ head: `${PLACE[view]}${words}`, view, mode, scenes });
  const both = (sizes) => modes.flatMap(([mode, word]) => sizes.map(([view, scenes]) => group(view, scenes, mode, `, ${word}`)));
  const steps = (keys) => keys.flatMap((k) => [`done-${k}-ready`, `done-${k}-waits`]);
  const files = ["md", "xlsx-older", "xlsx-proposal", "diff", "pdf"], done = steps(RECORDERS.map((r) => r.key));
  const { same, rounded, meant } = result, whole = same.length + rounded.length + meant.length, most = Math.max(0, ...rounded.map((x) => x.pixels + x.moving));
  return [
    ...modes.flatMap(([mode, word]) => [
      { name: `1-${word}`, title: `High Contrast, ${word}: files on a phone and a tablet`, foot: REST, rows: [group("phone", files, mode), group("tablet", files, mode)] },
      { name: `2-${word}`, title: `High Contrast, ${word}: Office files on a phone and a tablet`, foot: REST, rows: [group("phone", ["docx", "docx-pages", "xlsx", "pptx", "redline-open"], mode), group("landscape", ["docx", "docx-pages", "xlsx", "pptx"], mode), group("tablet", ["docx", "docx-pages", "xlsx", "pptx", "redline-open"], mode)] },
      { name: `3-${word}`, title: `High Contrast, ${word}: files on a desktop`, rows: [group("desktop", ["diff", "docx", "docx-notes"], mode)] },
    ]),
    { name: "4", title: "High Contrast: the way back to the latest message", rows: both(["phone", "tablet", "desktop"].map((v) => [v, ["jump-latest", "jump-viewing-odd", "jump-viewing-even"]])) },
    { name: "5", title: "High Contrast: a recording's Done, ready and waiting", rows: both([["phone", done], ["desktop", done]]) },
    { name: "6", title: "High Contrast: where the keyboard is", rows: both([["phone", ["keys-more", "keys-done-chat", "keys-done-comment"]], ["landscape", ["keys-replace"]], ["tablet", ["keys-more", "keys-unified", "keys-split", "keys-markup", "keys-match-case"]], ["desktop", ["keys-unified", "keys-split", "keys-sheet-tab", "keys-accept", "keys-done-chat", "keys-done-comment"]]]) },
    {
      name: "7", title: "With High Contrast off, Dark and Light", normal: true,
      foot: `${same.length} of ${whole} pairs are the same, pixel for pixel.${rounded.length ? ` In ${rounded.length}, ${most === 1 ? "one pixel is" : `up to ${most} pixels are`} at most ${stepped(Math.max(...rounded.map((x) => x.steps)))} of 255 lighter or darker.` : ""} The other ${meant.length} show the Viewing pill, which moves by less than a pixel; around it, nothing is more than ${stepped(Math.max(0, ...meant.map((x) => x.beyond)))} of 255 lighter or darker.`,
      rows: [...both([["phone", ["xlsx-proposal", "jump-latest", "done-chat-ready"]], ["tablet", ["docx"]], ["desktop", ["diff"]]]), ...modes.map(([mode, word]) => ({ ...group("desktop", ["jump-viewing-even"], mode), head: `The one meant change, 4 times as large, ${word}`, zoom: 4 }))],
    },
  ];
}
/** Each sheet as a page of the pictures beside each other, before and after, and that page's own picture. */
export async function sheets(out, result, { deck: of = deck, says = SAYS } = {}) {
  const esc = (t) => String(t).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
  for (const s of of(result)) {
    const missing = [];
    const cell = ({ view, mode, zoom = 1 }, scene) => {
      const p = result.taken.find((x) => x.scene === scene && x.view === view && x.mode === mode && x.forced === !s.normal);
      if (!p) return (missing.push(`${scene} ${view} ${mode}`), "");
      const size = SIZES.find((x) => x.view === view), key = scene.replace(/-(?:ready|waits)$/, ""), more = /-ready$/.test(scene) ? ", ready" : /-waits$/.test(scene) ? ", waiting" : "";
      const crops = zoom > 1 && p.near ? [p.near] : p.crops, tall = 2 * Math.max(...crops.map((c) => c[2])) * zoom + 16 > 1784;
      const cut = (file) => `<div class="cuts">${crops.map(([x, y, w, h]) => `<div class="cut" style="width:${w * zoom}px;height:${h * zoom}px"><img src="${esc(file)}.png" style="width:${size.width * zoom}px;left:${-x * zoom}px;top:${-y * zoom}px${zoom > 1 ? ";image-rendering:pixelated" : ""}"></div>`).join("")}</div>`;
      return `<figure><figcaption>${esc(says[key] + more)}${p.day ? ` (${esc(p.day[0])})` : ""}</figcaption><div class="pair${tall ? " tall" : ""}"><div><b>Before</b>${cut(`${p.name}-before`)}</div><div><b>After</b>${cut(p.name)}</div></div></figure>`;
    };
    const body = s.rows.map((r) => `<h2>${esc(r.head)}</h2><section>${r.scenes.map((x) => cell(r, x)).join("")}</section>`).join("");
    if (missing.length) result.failed.push(`sheet ${s.name}: not taken: ${missing.join("; ")}`);
    const file = join(out, `sheet-${s.name}.html`);
    writeFileSync(file, `<!doctype html><meta charset="utf-8"><title>${esc(s.title)}</title><style>*{box-sizing:border-box}body{margin:0;padding:48px;width:max-content;min-width:900px;max-width:1880px;background:#6b6b70;color:#fff;font:15px/1.4 sans-serif}h1{margin:0;font-size:28px;font-weight:600}h2{margin:40px 0 16px;font-size:20px;font-weight:600}section{display:flex;flex-wrap:wrap;gap:32px 48px;align-items:flex-start}figure{margin:0}figcaption{margin-bottom:8px;font-size:16px;font-weight:600}.pair{display:flex;gap:16px}.pair.tall{flex-direction:column}b{display:block;margin-bottom:4px;font-size:13px;font-weight:500}.cuts{display:grid;gap:8px;justify-items:start}.cut{position:relative;overflow:hidden}.cut img{position:absolute;max-width:none}footer{margin-top:40px;font-size:16px}</style><h1>${esc(s.title)}</h1>${body}${s.foot ? `<footer>${esc(s.foot)}</footer>` : ""}`);
    const page = await openChrome(pathToFileURL(file).href);
    try {
      await page.emulate({ width: 1980, height: 1200 });
      await page.until(`document.title === ${J(s.title)} && document.readyState === 'complete' && [...document.images].every((i) => i.complete && i.naturalWidth)`, 60_000);
      const [width, height] = await page.run(`(() => { const b = document.body.getBoundingClientRect(); return [Math.ceil(b.width), Math.ceil(b.height)]; })()`);
      await page.emulate({ width, height });
      await wait(400);
      await page.shot(join(out, `sheet-${s.name}.png`));
      console.log(`sheet ${s.name}: ${width}x${height}`);
    } finally {
      await page.close();
    }
  }
}

async function main() {
  const out = resolve(process.argv[2] ?? "high-contrast-wave3-shots");
  mkdirSync(out, { recursive: true });
  const result = process.env.SHEETS === "only" ? JSON.parse(readFileSync(join(out, "result.json"), "utf8")) : await take(out, process.argv[3]);
  if (process.env.SHEETS !== "none") await sheets(out, result);
  for (const m of result.failed) console.log(`FAIL ${m}`);
  process.exit(result.failed.length ? 1 : 0);
}
if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) await main();
