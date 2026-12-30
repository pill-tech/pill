// The foot of an open ask and an open notice where it is read: the windows it is held and pictured in, what is raised for
// it, and where it stands against its pane and the page's own column. Shared by ask-answer-bar.test.mjs (which holds it) and
// ask-answer-bar-shots.mjs (which pictures it).

import { cmd, rows } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;

const isNotice = (id) => id.startsWith("ntc_");
export const paneOf = (id) => `document.querySelector(${J(`.main.akv:is([data-ask="${id}"], [data-notice="${id}"])`)})`;

/** What each page's foot is: an ask's answer bar, a secret's own, a notice's. */
export const BAR = ".akb";
export const SECRET_BAR = ".um-secret-stick > .um-secret-bar";
export const NOTICE_BAR = ".akn-foot";

/**
 * Each window: its size, a finger or a mouse, the home indicator's room (`--u-safe-b`, which headless Chrome says is
 * 0), and how the ask is opened: beside the Inbox's list (`split`) or taking the page (from a thread).
 */
export const CELLS = [
  { name: "ipad-landscape-split", width: 1376, height: 1032, finger: true, safe: 20, split: true },
  { name: "ipad-landscape-page", width: 1194, height: 834, finger: true, safe: 20, split: false },
  { name: "ipad-portrait-page", width: 834, height: 1194, finger: true, safe: 20, split: false },
  { name: "desktop-split", width: 1440, height: 900, finger: false, safe: 0, split: true },
  { name: "desktop-wide-split", width: 1920, height: 1080, finger: false, safe: 0, split: true },
  { name: "desktop-page", width: 1440, height: 900, finger: false, safe: 0, split: false },
  { name: "phone", width: 390, height: 844, finger: true, safe: 34, split: false, phone: true },
];

/** The asks: one that offers Always (its scope line under the buttons), one of several questions, one tall, one secret; and a notice. `long`: a secret under a long context and a long notice too, for the test alone (one more row in the Inbox's list would change every picture). */
export function seed(hub, { long = false } = {}) {
  const project = madeId(cmd(hub, "project.create", { name: "Spring launch" }));
  const thread = madeId(cmd(hub, "thread.create", { project, title: "Plan the launch week" }));
  const raise = (args) => {
    const out = cmd(hub, "ask.raise", args, thread);
    const id = madeId(out) ?? rows(hub, "ask").find((a) => a.title === args.title)?.id;
    if (!id) throw new Error(`${args.title}: ${J(out).slice(0, 400)}`);
    return id;
  };
  const para = (n) => `Point ${n}. The list was checked against last week's sign-ups, and everyone on it asked to hear when the launch is ready.`;
  const secret = raise({ title: "Add the mail service's key", context: "The launch email goes out through it.", parts: [{ id: "s", kind: "secret", name: "mail-key", what: "A key to send the launch email with", service: "The mail service" }] });
  const multi = raise({
    title: "Settle the launch details",
    context: "Two things are open before the invitations go out.",
    parts: [
      { id: "day", kind: "choice", question: "Which day do we launch?", options: [{ id: "tue", label: "Tuesday", consequence: "The team is all in." }, { id: "thu", label: "Thursday", consequence: "Two more days to check." }] },
      { id: "name", kind: "text", question: "What do we call the release?" },
    ],
  });
  const verdict = (title, context) => raise({ title, context, gate: "outside", parts: [{ id: "p", kind: "approve", action: "Send the launch email", does: "Sends the announcement to the 240 people on the beta list.", where: "The team's mail account", undo: "It cannot be unsent." }] });
  const tall = verdict("Send the long launch email", Array.from({ length: 14 }, (_, i) => para(i + 1)).join("\n\n"));
  const always = verdict("Send the launch email to the beta list", "The announcement is written and the list is checked. It goes out as soon as you approve it, so the first replies come in while the team is online.");
  const notice = J(cmd(hub, "notice.post", { project, thread, text: "The beta list is ready\n\nEveryone on it signed up this month, and each address was checked. The announcement goes to them first.", key: "bar-notice" }, thread)).match(/ntc_[0-9A-HJKMNP-TV-Z]{26}/)[0];
  if (!long) return { project, thread, always, tall, multi, secret, notice };
  const lots = Array.from({ length: 24 }, (_, i) => para(i + 1)).join("\n\n");
  const tallSecret = raise({ title: "Add the mail service's key, once the list is read", context: lots, parts: [{ id: "s", kind: "secret", name: "mail-key-2", what: "A key to send the launch email with", service: "The mail service" }] });
  const tallNotice = J(cmd(hub, "notice.post", { project, thread, text: `The beta list, point by point\n\n${lots}`, key: "bar-notice-long" }, thread)).match(/ntc_[0-9A-HJKMNP-TV-Z]{26}/)[0];
  return { project, thread, always, tall, multi, secret, notice, tallSecret, tallNotice };
}

/** The window as `cell` has it, in `mode`: its pointer, its size, its safe area. The page is loaded again. */
export async function setCell(app, cell, mode) {
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: cell.finger, ...(cell.finger ? { maxTouchPoints: 5 } : {}) });
  const [hover, pointer] = cell.finger ? ["none", "coarse"] : ["hover", "fine"];
  await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: hover }, { name: "any-hover", value: hover }, { name: "pointer", value: pointer }, { name: "any-pointer", value: pointer }] });
  await app.send("Emulation.setDeviceMetricsOverride", { width: cell.width, height: cell.height, deviceScaleFactor: 0, mobile: !!cell.phone });
  await app.send("Page.navigate", { url: "about:blank" });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);
  await app.run(`(() => { const s = document.createElement('style'); s.textContent = ':root{--u-safe-b:${cell.safe}px}'; document.head.append(s); return document.fonts.ready.then(() => true); })()`);
}

/** The ask or the notice opened as `cell` opens it, at rest. */
export async function openAsk(app, cell, s, id, ready = isNotice(id) ? `${NOTICE_BAR} .btn` : `${BAR} .btn`) {
  await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "thread", id: ${J(s.thread)} } })`);
  await app.until(`location.hash.includes(${J(s.thread)}) && !document.querySelector('.main.akv, .main.akn')`, 20_000);
  if (cell.split) {
    const row = `document.querySelector(${J(`.main.akn li:is([data-ask-id="${id}"], [data-notice-id="${id}"]) > .ar`)})`;
    await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "needs" } })`);
    await app.until(`!!${row}`, 20_000);
    await app.run(`${row}.click()`);
  } else {
    await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "needs", ${isNotice(id) ? "notice" : "ask"}: ${J(id)} } })`);
  }
  await app.until(`!!${paneOf(id)}?.querySelector(${J(ready)}) && !!document.querySelector('.app.r27.ib-on') === ${cell.split}`, 20_000);
  await app.run(`Promise.race([Promise.all(document.getAnimations().filter((a) => a.effect && a.effect.getComputedTiming().endTime !== Infinity).map((a) => a.finished.catch(() => null))), new Promise((r) => setTimeout(r, 1500))]).then(() => true)`);
  await sleep(200);
}

/** The pane scrolled to its top or its end, two frames on. */
export const scrollTo = (app, id, end) => app.run(`(() => { const v = ${paneOf(id)}; v.scrollTop = ${end ? "v.scrollHeight" : "0"}; return new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))); })()`);

/**
 * Where the bar (`bar`) stands: against the pane's client box, against the page's column (`body`), and what it holds
 * against it: its first and last edge, and the middle of its buttons (`mid`), each line of them.
 */
export const measure = (app, id, bar = BAR) =>
  app.run(`(() => {
    const v = ${paneOf(id)}, b = v.querySelector(${J(bar)}), body = v.querySelector('.akv-a :is(.akv-b, .akn-words)');
    const r1 = (n) => Math.round(n * 10) / 10;
    const box = (e) => { const r = e.getBoundingClientRect(); return { l: r1(r.left), r: r1(r.right), t: r1(r.top), b: r1(r.bottom) }; };
    const at = v.getBoundingClientRect(), left = at.left + v.clientLeft, s = getComputedStyle(b), r = b.getBoundingClientRect();
    const held = [...b.querySelectorAll('button, textarea, .ask-alw')].filter((e) => e.getClientRects().length).map(box);
    const acts = [...b.querySelectorAll('.akb-acts > *, .akn-actions > *, .um-secret-acts > *, .um-secret-lks > *')].filter((e) => e.getClientRects().length).map(box);
    const lines = [...new Set(acts.map((h) => Math.round((h.t + h.b) / 2)))].map((y) => acts.filter((h) => Math.abs((h.t + h.b) / 2 - y) <= 1));
    const alw = b.querySelector('.ask-alw'), title = v.querySelector('.akv-h .akv-t'), icon = b.querySelector('.akb-cm'), field = b.querySelector('.akf-w');
    return {
      pane: { l: r1(left), r: r1(left + v.clientWidth), b: r1(at.bottom) }, bar: box(b), height: r1(b.getBoundingClientRect().height),
      body: box(body), title: title ? box(title) : null, first: Math.min(...held.map((h) => h.l)), last: Math.max(...held.map((h) => h.r)),
      mid: lines.map((l) => r1((Math.min(...l.map((h) => h.l)) + Math.max(...l.map((h) => h.r))) / 2)), col: r1((box(body).l + box(body).r) / 2),
      padT: parseFloat(s.paddingTop), padB: parseFloat(s.paddingBottom), radius: s.borderRadius, position: s.position,
      under: alw ? r1(b.getBoundingClientRect().bottom - alw.getBoundingClientRect().bottom) : null,
      // The room its own scrollbar takes: 0 with none, and with one that lies over the page.
      gutter: r1(v.offsetWidth - v.clientWidth - parseFloat(getComputedStyle(v).borderLeftWidth) - parseFloat(getComputedStyle(v).borderRightWidth)),
      over: v.scrollWidth - v.clientWidth, page: document.scrollingElement.scrollWidth - innerWidth,
      // The pane is whole at the bar's two foot corners: a frame round it that rounds them off leaves what is behind the
      // app there. The pane itself, not the bar alone: a phone's scrollbar lies over the bar's end and answers as the pane.
      corners: [[r.left + 1, r.bottom - 1], [r.right - 1, r.bottom - 1]].map(([x, y]) => { const e = document.elementFromPoint(x, y); return !!e && v.contains(e); }),
      // A notice's reply line, its actions after it (asks_notices_ux_v2): the two fill the column, end to end.
      line: ((e) => (e ? box(e) : null))(b.querySelector('.nc-line')),
      folded: !!icon && icon.getClientRects().length > 0 && !field?.getClientRects().length,
      atEnd: v.scrollTop >= v.scrollHeight - v.clientHeight - 0.5, scrolls: v.scrollHeight > v.clientHeight + 1,
    };
  })()`);

/** The ask on screen, by its id; null with none. A picture of one on its way out says none. */
export const SHOWN = `(document.querySelector('.main.akv[data-ask]')?.dataset.ask ?? null)`;

/** Where the middle of `el` is once it has stood still for three frames and a press there lands on it. */
const STILL = (el) => `(async () => {
  const end = performance.now() + 8000;
  for (let last = '', same = 0; performance.now() < end; await new Promise((r) => requestAnimationFrame(r))) {
    const e = ${el};
    if (!e) continue;
    const r = e.getBoundingClientRect(), p = [r.left + r.width / 2, r.top + r.height / 2], hit = document.elementFromPoint(...p);
    same = hit && e.contains(hit) && p.join() === last ? same + 1 : 0;
    last = p.join();
    if (same >= 2) return p;
  }
  throw new Error('never at rest under a press: ' + ${J(el)});
})()`;

/**
 * The ask on screen, dismissed as a member does (More, Dismiss ask, and its question's own Dismiss): where its parts stood
 * (`was`), where the next ask's stand on the first frame that shows it (`now`; null once none is left), and how many
 * copies of an ask were ever in the page meanwhile (kit/handoff.ts makes none). `gutter`: the room each one's own scrollbar
 * takes, a long ask's alone. `press(x, y)`: the browser's own press.
 */
export async function dismissed(app, press, id) {
  const at = async (el) => {
    await app.until(`!!${el}`, 15_000);
    await press(...(await app.run(STILL(el))));
  };
  await at(`${paneOf(id)}.querySelector('.akd-more')`);
  await at(`[...document.querySelectorAll('[role=menuitem]')].find((m) => m.textContent.trim() === 'Dismiss ask')`);
  await app.until(`!!document.querySelector('.akd .akd-go')`, 15_000);
  await app.run(`(() => {
    globalThis.__PILL_MOTION__ = true;
    const read = (root) => ({ gutter: root.offsetWidth - root.clientWidth - root.clientLeft - parseFloat(getComputedStyle(root).borderRightWidth), ...Object.fromEntries([['head', '.akv-h'], ['body', '.akv-b'], ['bar', ${J(`${BAR}, ${SECRET_BAR}`)}]].map(([k, q]) => {
      const e = root.querySelector(q), r = e?.getBoundingClientRect();
      // Where it will rest: its few pixels of arriving are left out.
      const [x, y] = e ? (getComputedStyle(e).translate === 'none' ? [0, 0] : getComputedStyle(e).translate.split(' ').map(parseFloat)) : [0, 0];
      return [k, r ? { l: r.left - (x || 0), r: r.right - (x || 0), t: r.top - (y || 0) } : null];
    })) });
    const seen = (window.__left = { was: read(${paneOf(id)}), now: null, copies: 0 });
    const look = () => {
      seen.copies = Math.max(seen.copies, document.querySelectorAll('.main.akv').length - 1);
      const next = document.querySelector('.main.akv[data-ask]');
      if (next && next.dataset.ask !== ${J(id)}) return void (seen.now = read(next));
      if (next) requestAnimationFrame(look);
    };
    requestAnimationFrame(look);
    return true;
  })()`);
  await at(`document.querySelector('.akd .akd-go')`);
  await app.until(`${SHOWN} !== ${J(id)}`, 15_000);
  await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
  return app.run(`window.__left`);
}
