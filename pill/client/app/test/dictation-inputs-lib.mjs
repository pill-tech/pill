// The fields that take spoken words besides the composer (waves/active #32206), reached as a member reaches them, for
// dictation-inputs.test.mjs (what each does) and dictation-inputs-shots.mjs (how each looks): an ask's comment on its
// card in a thread (.anote), a card's answer in words (.comp-t), an
// Inbox ask's comment and answer in words (.akf-r), a script approval's comment (.akf-r), a note on a page an ask brings
// (form.cmb), the cite box on a selection (.slr) and a notice's comment in the Inbox's sheet (.nc-box). A recording is
// staged on the field's own mic (`__pill.dictation.stage`, its owner id the mic's `data-mic`) with a stand-in voice:
// no microphone in a headless Chrome.

import { cmd, rows } from "./deliverables-seed.mjs";

export { cmd, rows };
export const J = JSON.stringify;
export const SIG = "[Sent with dictation — transcribed from speech; infer obvious speech-to-text typos or homophones from context and clarify anything ambiguous.]";
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** Sets a field's value as typing does (the value, then an input event). */
export const typeInto = (el, text) =>
  `(() => { const f = ${el}; const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(f), 'value').set; set.call(f, ${J(text)}); f.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
/** Clicks the button in `within` matching `sel` whose words are `words`. */
export const press = (within, sel, words) =>
  `(() => { const all = [...${within}.querySelectorAll(${J(sel)})]; const b = all.find((b) => b.textContent.trim() === ${J(words)}); if (!b) throw new Error(${J(`no ${words} in ${sel}: `)} + JSON.stringify(all.map((x) => x.textContent.trim().slice(0, 40)))); b.click(); return true; })()`;
/** A real Escape, through the browser's input (the focus wherever it is). */
export async function escape(app) {
  for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
}
/** A real Enter. */
export async function enter(app) {
  await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
}

/** A real key typed (`a`, `j`), through the browser's input, wherever the focus is. */
export async function pressKey(app, key) {
  const code = `Key${key.toUpperCase()}`;
  const vk = key.toUpperCase().charCodeAt(0);
  await app.send("Input.dispatchKeyEvent", { type: "keyDown", key, code, windowsVirtualKeyCode: vk, text: key });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key, code, windowsVirtualKeyCode: vk });
}
/** A mouse over the middle of `el` (an expression), as a pointer that comes to rest there. */
export async function hover(app, el) {
  const at = await app.run(`(() => { const r = ${el}.getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`);
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y });
  return at;
}

/** Runs `expression` in every sandboxed view page open now: Chrome draws each in a process of its own, a target apart. */
const viewSessions = new Map();
export async function inViewFrames(app, expression) {
  const out = [];
  const { targetInfos } = await app.cdp("Target.getTargets", {});
  for (const t of targetInfos.filter((x) => x.type === "iframe" && x.url.includes("/sandbox/frame"))) {
    try {
      let session = viewSessions.get(t.targetId);
      if (!session) {
        ({ sessionId: session } = await app.cdp("Target.attachToTarget", { targetId: t.targetId, flatten: true }));
        viewSessions.set(t.targetId, session);
      }
      const r = await app.cdp("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true }, session);
      out.push(r.result?.value);
    } catch {
      // A page that has gone since it was listed.
    }
  }
  return out;
}

/** A finger: touch, no hover, a coarse pointer, as a tablet or a phone. */
export async function finger(app) {
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
}

/**
 * Runs `expr` (a promise, or a value) in the page and waits for what it settles to there: started, then read back
 * from a page variable, never awaited over the devtools protocol (which holds the promise weakly, and a pending one
 * it lets go of fails as "Promise was collected").
 */
export async function settle(app, expr, ms = 8_000) {
  const k = await app.run(`(() => { const k = '__settle' + Math.random().toString(36).slice(2); window[k] = { done: false }; Promise.resolve().then(() => ${expr}).then((v) => (window[k] = { done: true, v }), (e) => (window[k] = { done: true, e: String(e?.stack ?? e) })); return k; })()`);
  await app.until(`!!window[${J(k)}]?.done`, ms);
  const r = await app.run(`(() => { const r = window[${J(k)}]; delete window[${J(k)}]; return r; })()`);
  if (r.e) throw new Error(r.e);
  return r.v;
}

/** Stages `phase` on the mic in `within` (an expression), the stand-in voice on; `text` with null gives it its words. */
export async function stage(app, within, phase, text) {
  const mic = await app.run(`${within}?.querySelector('[data-mic]')?.dataset.mic ?? null`);
  if (!mic) throw new Error(`no mic in ${within}`);
  const ok = await settle(app, `__pill.dictation.stage(${J(phase)}, { who: ${J(mic)}, levels: "demo"${text ? `, text: ${J(text)}` : ""} })`);
  if (!ok) throw new Error(`stage ${phase} refused for ${mic}`);
  return mic;
}

/**
 * What a field's takeover looks like now: the bar, its phase and size, its buttons, the field (kept, hidden), the
 * focus, the page's sideways scroll, and every visible button or field in `host` that the bar overlaps.
 */
export const probe = (host, field) => `(() => {
  const h = ${host};
  const f = ${field};
  const bar = h?.querySelector('.vcb');
  const r = (e) => { if (!e) return null; const b = e.getBoundingClientRect(); return { x: Math.round(b.left), y: Math.round(b.top), w: Math.round(b.width), h: Math.round(b.height), r: Math.round(b.right), b: Math.round(b.bottom) }; };
  const c = bar?.querySelector('.vcb-wave');
  let inked = 0;
  if (c && c.width && c.height) { const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data; for (let i = 3; i < d.length; i += 4) if (d[i] > 0) inked++; }
  const mid = bar?.querySelector('.vcb-mid');
  const st = bar?.querySelector('.vcb-st');
  const range = st && st.firstChild ? (() => { const g = document.createRange(); g.selectNodeContents(st); return g.getBoundingClientRect(); })() : null;
  const visible = (e) => e.getClientRects().length > 0 && getComputedStyle(e).visibility !== 'hidden';
  const others = h ? [...h.querySelectorAll('button, textarea, input, .vb')].filter((e) => !bar?.contains(e) && visible(e)) : [];
  const overlap = others.filter((e) => { const a = e.getBoundingClientRect(); const b = bar?.getBoundingClientRect(); return b && a.left < b.right - 1 && a.right > b.left + 1 && a.top < b.bottom - 1 && a.bottom > b.top + 1; }).map((e) => e.className || e.tagName);
  const cs = bar ? getComputedStyle(bar) : null;
  const done = bar?.querySelector('.vcb-done');
  return {
    rec: !!h?.classList.contains('vcb-rec'),
    phase: bar?.dataset.voicePhase ?? null,
    bar: r(bar), host: r(h), mid: r(mid),
    cancel: r(bar?.querySelector('.vcb-cancel')), done: r(done),
    doneBg: done ? getComputedStyle(done).backgroundColor : null,
    doneDisabled: done ? done.disabled : null,
    time: bar?.querySelector('.vcb-time')?.textContent ?? null,
    timeNums: bar?.querySelector('.vcb-time') ? getComputedStyle(bar.querySelector('.vcb-time')).fontVariantNumeric : null,
    status: st?.textContent ?? null,
    statusInside: !!(range && mid && range.width > 0 && range.left >= mid.getBoundingClientRect().left - 0.5 && range.right <= mid.getBoundingClientRect().right + 0.5),
    midOverflow: mid ? getComputedStyle(mid).overflow : null,
    mask: c ? getComputedStyle(c).maskImage || getComputedStyle(c).webkitMaskImage : null,
    inked,
    field: !!f && f.isConnected, fieldHidden: !!f && (f.getClientRects().length === 0 || getComputedStyle(f).visibility === 'hidden'), value: f?.value ?? null,
    focusInBar: !!bar && bar.contains(document.activeElement),
    focusOnField: !!f && document.activeElement === f,
    outline: bar ? [...bar.querySelectorAll('*'), bar].some((e) => { const s = getComputedStyle(e); return s.outlineStyle !== 'none' && parseFloat(s.outlineWidth) > 0 && e === document.activeElement; }) : false,
    docHScroll: document.documentElement.scrollWidth - document.documentElement.clientWidth,
    overlap,
    midDot: (h?.textContent ?? '').includes('\\u00b7'),
    animation: cs?.animationName ?? null,
  };
})()`;

/** The thread and asks one run answers (`tag` keeps titles apart across runs in one hub). */
export function seedAsks(app, tag) {
  const project = app.world.projects?.[0] ?? null;
  const title = `Dictated answers ${tag}`;
  const made = cmd(app.hub, "thread.create", { title, harness: "claude-code" });
  if (made.ok === false) throw new Error(J(made).slice(0, 400));
  const thread = rows(app.hub, "thread").find((t) => t.title === title && !t.project)?.id;
  if (!thread) throw new Error("no thread outside a project");
  // An agent's ask carries a line of context in plain words (the hub refuses one without); a short line keeps it whole
  // on its card.
  const raise = (t, parts, more = {}) => {
    const context = `The team needs a quick decision on this before the end of the week.`;
    const out = cmd(app.hub, "ask.raise", { thread, title: `${t} ${tag}`, context, parts, ...more }, thread);
    if (out.ok === false) throw new Error(J(out).slice(0, 400));
    return `${t} ${tag}`;
  };
  return {
    project,
    thread,
    // A card in the thread: Add a comment opens the note field (.anote).
    note: raise("Hold the old hall", [{ kind: "approve", action: "Hold the old hall", does: "Holds the date for a week.", where: "The old hall", undo: "Release it by Friday." }]),
    // A text ask on the card: its answer in words (.comp-t).
    words: raise("Name the fee", [{ kind: "text", question: "What do we call the waived fee?" }]),
    // On the Inbox's own screen: the answer bar's comment and answer in words (.akf-r).
    inbox: raise("Restart the cache", [{ kind: "approve", action: "Restart the cache", does: "Empties and refills it.", where: "dev", undo: "Nothing to undo." }]),
    inboxText: raise("Title the release", [{ kind: "text", question: "What should the release be called?" }]),
    // A private value: never a mic, anywhere.
    secret: raise("The sign-in code", [{ kind: "private", what: "The sign-in code sent to your phone" }]),
    // A second one on its own screen, for Escape with the focus off the bar.
    inbox2: raise("Restart the queue", [{ kind: "approve", action: "Restart the queue", does: "Drains and restarts it.", where: "dev", undo: "Nothing to undo." }]),
    // A view on the ask (an HTML page): a note on one of its elements, written in full screen.
    view: raise("Pick the hero", [{ kind: "approve", action: "Use this hero", does: "Ships the hero as drawn.", where: "The site", undo: "Revert the page." }], {
      blocks: [{ kind: "html_view", title: "Hero", html: `<div style="padding:16px"><h1 style="margin:0 0 8px">The hero</h1><p style="margin:0">One line under it.</p></div>` }],
    }),
  };
}

/** A card in the thread by its title. */
export const card = (title) => `[...document.querySelectorAll('article.ask')].find((a) => a.querySelector('h3 span')?.textContent === ${J(title)})`;

/** Opens the thread the asks are in, with `title`'s card on screen. */
export async function toThread(app, s, title) {
  await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(s.thread)} } })`);
  await app.until(`!!${card(title)}`, 30_000);
  await app.run(`${card(title)}.scrollIntoView({ block: 'center' })`);
}

/** The card's comment field, opened. */
export async function openNote(app, s) {
  await toThread(app, s, s.note);
  if (!(await app.run(`!!${card(s.note)}.querySelector('.anote textarea')`))) await app.run(press(card(s.note), ".acts .lk, .acts .btn", "Add a comment"));
  await app.until(`!!${card(s.note)}.querySelector('.anote textarea')`);
  return { host: `${card(s.note)}?.querySelector('.anote')`, field: `${card(s.note)}?.querySelector('.anote textarea')` };
}

/** The text ask's answer in words on its card. */
export async function openWords(app, s) {
  await toThread(app, s, s.words);
  await app.until(`!!${card(s.words)}.querySelector('form.nt .comp-t input, form.nt .comp-t textarea')`);
  return { host: `${card(s.words)}?.querySelector('form.nt .comp-t')`, field: `${card(s.words)}?.querySelector('form.nt .comp-t :is(input, textarea)')`, mic: `${card(s.words)}?.querySelector('form.nt .acts')` };
}

/** An ask on its own screen in the Inbox, by its title (or its id). */
export async function openAskView(app, title) {
  const id = /^ask_/.test(title) ? title : rows(app.hub, "ask").find((a) => a.title === title)?.id;
  if (!id) throw new Error(`no ask ${title}`);
  const view = `document.querySelector(${J(`.main.akv[data-ask="${id}"]`)})`;
  await app.run(`__pill.go({ project: null, screen: { kind: "needs", ask: ${J(id)} } })`);
  await app.until(`!!${view}?.querySelector('.akb, .akv-ctl')`, 20_000);
  return view;
}

/** The Inbox ask's comment (`words` false) or its answer in words (`.akf-r` in the answer bar). */
export async function openInboxField(app, s, words, title = words ? s.inboxText : s.inbox) {
  const view = await openAskView(app, title);
  await app.until(`!!${view}.querySelector('.akb .akf-r textarea')`);
  return { view, host: `${view}?.querySelector('.akb .akf-r')`, field: `${view}?.querySelector('.akb .akf-r textarea')` };
}

/**
 * A script approval (a routine an agent proposed): on the Inbox's own screen, its comment field (`.akv-scb .akf-r`)
 * beside Approve and turn on and Decline. Proposed from the thread outside any project (a workspace routine), else from
 * the project's own.
 */
export async function openScript(app, s) {
  if (!s.scriptAsk) {
    const before = new Set(rows(app.hub, "ask").map((a) => a.id));
    const routine = {
      scope: { kind: "workspace" },
      name: `Sort the downloads ${Date.now().toString(36)}`,
      note: "Moves finished PDFs out of Downloads every hour.",
      when: { kind: "every", interval: 3_600_000 },
      does: { kind: "script", script: { kind: "inline", interpreter: "/bin/sh", content: "echo sorted\n" } },
      settings: { ends: { kind: "never" }, limits: { per_day: 24 } },
    };
    let out;
    try {
      out = cmd(app.hub, "routine.propose", routine, s.thread);
    } catch (e) {
      console.log(`workspace proposal refused (${String(e.message).slice(0, 200)}); the project's own`);
      const t = rows(app.hub, "thread").find((x) => x.project === s.project)?.id;
      out = cmd(app.hub, "routine.propose", { ...routine, scope: { kind: "project", project: s.project } }, t);
    }
    s.scriptAsk = rows(app.hub, "ask").find((a) => !before.has(a.id) && a.state === "open")?.id;
    if (!s.scriptAsk) throw new Error(`no script approval: ${J(out).slice(0, 300)}`);
  }
  const view = await openAskView(app, s.scriptAsk);
  await app.until(`!!${view}.querySelector('.akv-scb .akf-r textarea')`, 20_000);
  return { view, id: s.scriptAsk, host: `${view}?.querySelector('.akv-scb .akf-r')`, field: `${view}?.querySelector('.akv-scb .akf-r textarea')` };
}

/** The note box on a paragraph of the page an ask brings (the seeded "14 shards", capacity-report.md). */
export async function openPageNote(app) {
  const project = app.world.projects[0];
  const TITLE = "14 shards";
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
  await app.until(`(() => { for (const b of document.querySelectorAll('.gp h2 .fw[aria-expanded=false]')) b.click(); for (const b of document.querySelectorAll('.gp .sa')) b.click(); return [...document.querySelectorAll('.ar')].some((r) => r.textContent.includes(${J(TITLE)})); })()`, 20_000);
  await app.run(`[...document.querySelectorAll('.ar')].find((r) => r.textContent.includes(${J(TITLE)})).click()`);
  const page = `[...document.querySelectorAll('.main.akv .lge .ln')].find((b) => b.textContent === 'capacity-report.md')`;
  await app.until(`!!${page}`, 20_000);
  await app.run(`${page}.click()`);
  const pgr = `document.querySelector('.main.akv .pgv .pgr')`;
  await app.until(`(${pgr}?.querySelector('.pgc [data-markdown=h1]')?.textContent ?? '').startsWith('CI capacity')`, 15_000);
  await app.run(press(`${pgr}.querySelector('.pgr-a')`, "button", "Add notes"));
  await app.until(`${pgr}.querySelector('.rvpg')?.classList.contains('on')`);
  await app.run(`${pgr}.querySelector('.rvpg p').click()`);
  await app.until(`!!${pgr}.querySelector('.cmb textarea')`);
  return { pgr, host: `${pgr}?.querySelector('form.cmb')`, field: `${pgr}?.querySelector('form.cmb textarea')` };
}

/** Selects `text` in the thread's messages. */
export const pick = (text) => `(() => {
  const root = document.querySelector('.msgs');
  const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  for (let n; (n = walk.nextNode()); ) {
    const at = n.textContent.indexOf(${J(text)});
    if (at < 0) continue;
    const r = document.createRange();
    r.setStart(n, at);
    r.setEnd(n, at + ${text.length});
    const s = getSelection();
    s.removeAllRanges();
    s.addRange(r);
    return true;
  }
  return false;
})()`;

/** The cite box on a passage of the seeded thread's agent words. */
/** Brought into view as a reader brings it: a wheel up on the pane it scrolls in first, so a thread that holds its end
 * (`Thread.tsx`, `stuck`) lets go of it, as it does for a member who scrolled up to the card or the words they cite. A
 * scroll made by the page alone is never the reader's, and the thread would take itself back to its end. */
export const intoView = (host) => `(() => {
  const h = ${host};
  let el = h?.parentElement;
  while (el && !(/(auto|scroll)/.test(getComputedStyle(el).overflowY) && el.scrollHeight > el.clientHeight + 1)) el = el.parentElement;
  el?.dispatchEvent(new WheelEvent('wheel', { deltaY: -120, bubbles: true, cancelable: true }));
  h?.scrollIntoView({ block: 'center' });
  return true;
})()`;

export async function openCite(app) {
  const project = app.world.projects[0];
  const thread = app.world.threads[0];
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
  await app.until(`[...document.querySelectorAll('.msgs .ag p')].some((p) => p.textContent.length > 30)`, 30_000);
  const passage = await app.run(`(() => { const p = [...document.querySelectorAll('.msgs .ag p')].map((p) => p.textContent).find((t) => t.length > 30); return p ? p.slice(0, 30) : ''; })()`);
  if (!passage) throw new Error("no passage to cite");
  await app.run(intoView(`[...document.querySelectorAll('.msgs .ag p')].find((p) => p.textContent.startsWith(${J(passage)}))`));
  await sleep(200);
  if (!(await app.run(pick(passage)))) throw new Error("the passage was not selected");
  const cite = `[...(document.querySelector('.slm')?.querySelectorAll('button') ?? [])].find((b) => b.textContent.trim() === 'Cite')`;
  await app.until(`!!${cite}`, 5_000);
  await app.run(`${cite}.click()`);
  await app.until(`!!document.querySelector('.slm .slc textarea')`);
  return { host: `document.querySelector('.slm .slc .slr')`, field: `document.querySelector('.slm .slc textarea')` };
}

/** The window's width, the app settled at it: a notice opens in its sheet under 1240, beside the list from there up. */
export async function setWidth(app, width) {
  await app.send("Emulation.setDeviceMetricsOverride", { width, height: 900, deviceScaleFactor: 0, mobile: false });
  await app.until(`innerWidth === ${width}`, 5_000);
  await sleep(300);
}

/** A notice its thread posted, in the Inbox's sheet, with its comment field open (a window under 1240: `setWidth`). */
export async function openNotice(app, s) {
  const project = s.project;
  if (!s.noticeId) {
    const title = `Notice thread ${Date.now().toString(36)}`;
    cmd(app.hub, "thread.create", { ...(project ? { project } : { project: null }), title, harness: "claude-code" });
    s.noticeThread = rows(app.hub, "thread").find((t) => t.title === title)?.id;
    const text = `Weekly numbers are in ${Date.now().toString(36)}\n\nRevenue is up 4%.`;
    const out = cmd(app.hub, "notice.post", { text, key: `vn-${Date.now().toString(36)}`, thread: s.noticeThread, ...(project ? { project } : {}) }, s.noticeThread);
    s.noticeId = J(out).match(/ntc_[0-9A-HJKMNP-TV-Z]{26}/)?.[0] ?? rows(app.hub, "notice").find((n) => n.text === text)?.id;
    if (!s.noticeId) throw new Error(`no notice: ${J(out).slice(0, 300)}`);
  }
  // The Inbox list's row on a desktop or a tablet, the phone Inbox's own row on a phone (`MobileInbox.tsx`).
  const face = `document.querySelector(${J(`:is(.akno-face, .mbi-face)[data-notice="${s.noticeId}"]`)})`;
  if (!(await app.run(`!!document.querySelector('.u-sheet.mbi-sheet')`))) {
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    // A phone's Inbox lists notices under their own tab (`MobileInbox.tsx`).
    await app.until(`!!${face} || !!document.querySelector('#mbi-tab-notices')`, 30_000);
    await app.run(`(() => { const t = document.querySelector('#mbi-tab-notices'); if (t && t.getAttribute('aria-selected') !== 'true') t.click(); return true; })()`);
    await app.until(`!!${face}`, 30_000);
    await app.run(`${face}.click()`);
  }
  // The reply line, always in the sheet's foot; its Send is there once there are words.
  const host = `document.querySelector('.u-sheet.mbi-sheet .nc-line')`;
  await app.until(`!!${host}?.querySelector('textarea')`, 10_000);
  return { host, field: `${host}?.querySelector('textarea')`, send: `${host}.querySelector('.nc-go')` };
}
