// The two chats a group's senders are named in (chat/SenderName.tsx), for the test and the pictures of them
// (sender-name-browser.test.mjs, sender-name-shots.mjs): how each is opened, and what its headers are.

const J = JSON.stringify;

/** The three frames, and a small phone's width. */
export const FRAMES = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
  { name: "small", width: 360, height: 740, finger: true },
];

export async function frame(app, f, mode, hash = "#/") {
  await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 0, mobile: f.width <= 600 });
  await app.send("Emulation.setTouchEmulationEnabled", f.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Page.navigate", { url: "about:blank" });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}${hash}` });
  await app.until(`typeof __pill !== 'undefined' && !!__pill.assistant && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await app.until(`(() => { try { return __pill.the().status.caughtUp; } catch { return false; } })()`, 30_000);
}

/** `run`: a message or run with its header; `head`: the header in it; `open`: goes to the group's chat and waits for `count` headers. */
export const CHATS = {
  approved: {
    run: ".asx .athr .atm:not(.ame)",
    head: ".atmh",
    scroller: ".asx .adp",
    async open(app, gym, count) {
      await app.run(`__pill.go({ project: null, screen: ${J({ kind: "assistant", tab: "approved", sel: gym })} })`);
      await app.until(`document.querySelector('.asx .adp .adh h2')?.textContent === 'Gym' && !!document.querySelector('.asx .adp .aviewh [data-slot=segmented-control-item]')`, 20_000);
      await app.run(`[...document.querySelectorAll('.asx .adp .aviewh [data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === 'Chat').click()`);
      await app.until(`document.querySelectorAll('.asx .athr .atm:not(.ame) .atmh').length >= ${count}`, 30_000);
    },
  },
  channel: {
    run: ".s10k .rn[data-from=them]",
    head: ".by",
    scroller: ".s10k .trx",
    async open(app, gym, count) {
      await app.run(`__pill.go({ project: null, screen: ${J({ kind: "chat", channel: "Telegram", contact: gym })} })`);
      await app.until(`document.querySelectorAll('.s10k .rn[data-from=them]>.by').length >= ${count}`, 30_000);
    },
  },
};

/** Each header, in order: its run, the words seen, the button's name if it is one, and whether its field is open. */
export const headers = (chat) => `[...document.querySelectorAll(${J(chat.run)})].filter((r) => r.querySelector(${J(`:scope>${chat.head}`)})).map((r) => {
  const h = r.querySelector(${J(`:scope>${chat.head}`)});
  const eye = h.cloneNode(true);
  for (const e of eye.querySelectorAll('.sr, time, .sn-e')) e.remove();
  const b = h.querySelector('.sn-b');
  return { key: r.dataset.key, name: eye.textContent.trim(), button: b ? b.getAttribute('aria-label') : null, open: !!h.querySelector('.sn-e') };
})`;

/** A selector for something in the run with this key. */
export const inRun = (chat, key, sel) => `${chat.run}[data-key="${key}"] ${sel}`;

export const press = (app, sel) => app.run(`(() => { const b = document.querySelector(${J(sel)}); if (!b) throw new Error('nothing at ' + ${J(sel)}); b.scrollIntoView({ block: 'center' }); b.click(); return true; })()`);

/** Types as a keyboard does, into whatever has the focus. */
export const type = (app, text) => app.send("Input.insertText", { text });
export async function key(app, name) {
  const code = { Enter: 13, Escape: 27, Tab: 9 }[name];
  const at = { key: name, code: name, windowsVirtualKeyCode: code, nativeVirtualKeyCode: code, ...(name === "Enter" ? { text: "\r" } : {}) };
  await app.send("Input.dispatchKeyEvent", { type: name === "Enter" ? "keyDown" : "rawKeyDown", ...at });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...at });
}

/** The middle of an element, brought to the middle of the screen (`still`: left where it is). */
const middle = (sel, still) => `(() => { const e = document.querySelector(${J(sel)}); if (!e) throw new Error('nothing at ' + ${J(sel)}); ${still ? "" : "e.scrollIntoView({ block: 'center' });"} const r = e.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`;

/** A real finger's tap (touch emulation on), so the focus and the page's own pointer handling are what a phone's are. */
export async function tap(app, sel, { still = false } = {}) {
  const at = await app.run(middle(sel, still));
  await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at] });
  await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
}

/** A real mouse over it, or away in a corner with no `sel`. */
export async function hover(app, sel) {
  const at = sel ? await app.run(middle(sel, true)) : { x: 2, y: 2 };
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at });
}

/** The keyboard up as iOS has it, `h` left of the screen, and down again (mobile-keyboard-viewport-browser.test.mjs). */
export const keyboardUp = (h) =>
  `(Object.defineProperty(visualViewport, 'height', { configurable: true, get: () => ${h} }), Object.defineProperty(visualViewport, 'offsetTop', { configurable: true, get: () => 0 }), visualViewport.dispatchEvent(new Event('resize')), true)`;
export const keyboardDown = `(delete visualViewport.height, delete visualViewport.offsetTop, visualViewport.dispatchEvent(new Event('resize')), true)`;

/** The hub's answers to a name stood in for: `__answer` null passes them on, else what it gives is the answer. */
export const WATCH = `(() => { const p = __pill.the(); if (p.__watched) return true; p.__watched = true; const send = p.send.bind(p); window.__sent = []; window.__answer = null; p.send = (name, args, ...rest) => { if (name !== 'assistant.contact.update') return send(name, args, ...rest); __sent.push(args); return __answer ? { answer: __answer() } : send(name, args, ...rest); }; return true; })()`;
export const REFUSAL = "The hub is updating. Try again in a moment.";
export const refuseNext = `(() => { window.__answer = () => { window.__answer = null; return Promise.resolve({ ok: false, reason: ${J(REFUSAL)} }); }; return true; })()`;
/** The next name goes to the hub, but what the hub answers is held until `__say()`: what the name changes lands first. */
export const holdNext = `(() => { window.__answer = () => { window.__answer = null; const { answer } = __pill.the().send('assistant.contact.update', __sent.pop()); return new Promise((ok) => (window.__say = () => (answer.then(ok), true))); }; return true; })()`;
