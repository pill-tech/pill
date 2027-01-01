// What the ask-in-full browser tests and their pictures share (`ask-read-in-full.test.mjs`, `ask-cite-back-shots.mjs`):
// the hub's own commands, a device's size and pointer, a selection made as a drag leaves it, and an ask that brings a
// page and asks for words.

import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;

export const CELLS = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];

/** The hub's commands as the member (or as `thread`), and its rows. */
export function hubOf(app) {
  const cmd = (name, args, thread) => {
    try {
      return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", app.hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
    } catch (e) {
      throw new Error(`${name} refused: ${String(e.stdout ?? "").slice(0, 600)} ${String(e.stderr ?? "").slice(0, 400)}`);
    }
  };
  const rows = (kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", app.hub]).toString()).result.map((r) => r.row);
  return { cmd, rows };
}

/**
 * The page at a device's size, held the way it is taller or wider, under its pointer. Unsaid, the screen stays on its side
 * under an upright window, and the keys once stale are read as a page left too tall (viewport.ts `screenHeight`).
 */
export async function device(app, { width, height, finger }) {
  const screenOrientation = width > height ? { type: "landscapePrimary", angle: 90 } : { type: "portraitPrimary", angle: 0 };
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600, screenOrientation });
  await app.send("Emulation.setTouchEmulationEnabled", finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  const [hover, pointer] = finger ? ["none", "coarse"] : ["hover", "fine"];
  await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: hover }, { name: "pointer", value: pointer }, { name: "any-hover", value: hover }, { name: "any-pointer", value: pointer }] });
}

/** The words of the ask's context, and of the page it brings, that are picked. */
export const IN_ASK = "holds both weeks until Friday";
export const IN_PAGE = "a week apart";

/** An ask on `thread` that brings a page and asks a yes and some words, then `more` (or the yes `alone`): its id and the page's. */
export function raiseAsk({ cmd, rows }, { project, thread, title, as = thread, more = [], alone = false }) {
  const name = `Launch brief for ${title}`;
  const page = J(cmd("page.create", { ...(project ? { project } : { thread }), title: name, kind: "markdown", content: "# Launch brief\n\nThree waves, a week apart." })).match(/"(pag_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
  cmd(
    "ask.raise",
    {
      thread,
      title,
      context: "The venue holds both weeks until Friday, and the team needs to know which one to plan for.",
      attachments: [{ kind: "page", page, title: name }],
      blocks: [{ kind: "quote", text: "Either week works for us.", author: "The venue" }],
      parts: [
        { id: "go", kind: "approve", action: "Book the first week", does: "Books it.", where: "The venue", undo: "Cancel by Friday." },
        ...(alone ? [] : [{ id: "why", kind: "text", question: "What should we tell the venue?" }]),
        ...more,
      ],
    },
    as,
  );
  const ask = rows("ask").find((a) => a.title === title)?.id;
  if (!page || !ask) throw new Error(`${title}: page ${page}, ask ${ask}`);
  return { ask, page, pageName: name };
}

/** Selects `words` inside `scope` (an expression), in one text node, as a drag leaves them. Whether it found them. */
export const select = (scope, words, block = "center") => `(() => {
  const root = ${scope};
  if (!root) return false;
  const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  for (let n; (n = walk.nextNode()); ) {
    const at = n.textContent.indexOf(${J(words)});
    if (at < 0 || !n.parentElement.getClientRects().length) continue;
    document.activeElement?.blur();
    n.parentElement.scrollIntoView({ block: ${J(block)} });
    const r = document.createRange();
    r.setStart(n, at);
    r.setEnd(n, at + ${words.length});
    getSelection().removeAllRanges();
    getSelection().addRange(r);
    return true;
  }
  return false;
})()`;

export const SLM = `document.querySelector('.slm')`;
/** A button of what the selection offers, by its words. */
export const offered = (text) => `[...document.querySelectorAll('.slm .slb button')].find((b) => b.textContent.trim() === ${J(text)})`;
/** Words put in a field as typing leaves them. */
export const typeInto = (el, text) => `(() => { const f = ${el}; const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(f), 'value').set; set.call(f, ${J(text)}); f.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
/** A pop-out bar's project icon: its box, the room round it in its token, and a letter's tile against that token. */
export const BAR_ICON = `(() => { const i = document.querySelector('.pob .pob-pi'); if (!i) return null; const r = i.getBoundingClientRect(), k = i.closest('.pob-tok'), t = k.getBoundingClientRect(); return { w: r.width, h: r.height, air: Math.min(r.top - t.top, t.bottom - r.bottom), letter: i.matches('.ltr'), lost: i.matches('.ltr') && getComputedStyle(i).backgroundColor === getComputedStyle(k).backgroundColor }; })()`;
/** What is wrong with it, if anything: 14px, 4 clear of its token, a letter's tile told from it. */
export const barIconWrong = (i) => (!i ? "no project icon" : i.w !== 14 || i.h !== 14 || i.air < 3.5 ? `the project's icon crowds its token: ${J(i)}` : i.lost ? `a letter's tile is its token's own tone: ${J(i)}` : "");
export const askView = (id) => `document.querySelector(${J(`.main.akv[data-ask="${id}"]`)})`;
/** The ways up on screen with an ask open: the screen right above it, by its trail. One alone, on every frame. */
export const backsOf = (id) => `[...(${askView(id)}?.querySelectorAll('nav.u-cr .u-cr-it[data-parent]>.u-cr-a') ?? [])].filter((e) => e.getClientRects().length)`;
/** That one. */
export const backOf = (id) => `${backsOf(id)}[0]`;
export const cardOf = (title) => `[...document.querySelectorAll('.th article.ask')].find((a) => a.querySelector('h3 span')?.textContent === ${J(title)})`;

/** Opens the app afresh at `hash`: a pop-out window when `pop`, in `mode` (ink, paper). */
export async function openAt(app, hash, { pop = false, mode = "ink" } = {}) {
  // Away first: an address that differs by its hash alone would load nothing.
  await app.send("Page.navigate", { url: "about:blank" });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?${pop ? "popout=1&" : ""}mode=${mode}${hash}` });
  await app.until(`typeof __pill !== 'undefined' && location.hash === ${J(hash)} && !!document.querySelector('.app')`, 30_000);
}

/** A key pressed on the keyboard, where the focus is. */
export async function key(app, k) {
  const at = { Escape: { code: "Escape", windowsVirtualKeyCode: 27 }, Enter: { code: "Enter", windowsVirtualKeyCode: 13, text: "\r" }, a: { code: "KeyA", windowsVirtualKeyCode: 65, text: "a" } }[k];
  await app.send("Input.dispatchKeyEvent", { type: at.text ? "keyDown" : "rawKeyDown", key: k, ...at });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code: at.code, windowsVirtualKeyCode: at.windowsVirtualKeyCode });
}

/** The keys up as iOS has them: the visual viewport `seen` px tall, said with its resize, and a stand-in drawn under it. */
export const keysUp = (seen) => `(() => {
  Object.defineProperty(visualViewport, 'height', { configurable: true, get: () => ${seen} });
  visualViewport.dispatchEvent(new Event('resize'));
  const k = document.getElementById('sim-kb') ?? document.createElement('div');
  k.id = 'sim-kb';
  k.setAttribute('popover', 'manual');
  k.textContent = 'keyboard (simulated)';
  k.style.cssText = 'position:fixed;inset:${seen}px 0 0 0;width:100%;height:auto;margin:0;padding:0;border:0;background:#cfd2d7;color:#2a2b2e;display:grid;place-items:center;font:600 13px system-ui;pointer-events:none';
  if (!k.isConnected) document.body.append(k);
  if (!k.matches(':popover-open')) k.showPopover();
  return true;
})()`;
export const keysDown = `(() => {
  delete visualViewport.height;
  visualViewport.dispatchEvent(new Event('resize'));
  document.getElementById('sim-kb')?.remove();
  return true;
})()`;
/** An iPad each way round, and what its keys leave of it. */
export const IPADS = [
  { name: "ipad-portrait", width: 834, height: 1194, finger: true, seen: 794 },
  { name: "ipad-landscape", width: 1194, height: 834, finger: true, seen: 424 },
];
/** The ask's answer bar as drawn (or `bar`, another docked on its foot): its box, or null where none shows. */
export const answerBar = (view, bar = ".akb") => `(() => { const b = ${view}?.querySelector('${bar}'); if (!b || getComputedStyle(b).visibility === 'hidden') return null; const r = b.getBoundingClientRect(); return r.height ? [r.left, r.top, r.right, r.bottom].map(Math.round) : null; })()`;
