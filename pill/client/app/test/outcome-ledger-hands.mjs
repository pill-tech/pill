// A mouse, a finger and the keys on a project's Overview, for its browser checks (project-overview-v2*.test.mjs): the browser's
// own drag, a finger down, held and moved, and the window made a desktop's, a tablet's or a phone's.

import { media } from "./high-contrast-forced-colors-shots.mjs";

const J = JSON.stringify;
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
/** `ok`, once it holds or `ms` are over. */
export const settle = async (ok, ms = 10_000) => {
  for (let i = 0; i < ms / 100 && !(await ok()); i++) await sleep(100);
  return ok();
};
/** The middle of an element, or a part of the way across it (`fx`), as it stands. */
export const point = (app, sel, fx = 0.5) => app.run(`(() => { const r = document.querySelector(${J(sel)}).getBoundingClientRect(); return { x: r.left + r.width * ${fx}, y: r.top + r.height / 2 }; })()`);

export const mouse = (app, type, p, extra = {}) => app.send("Input.dispatchMouseEvent", { type, x: p.x, y: p.y, ...extra });
export const touch = (app, type, p) => app.send("Input.dispatchTouchEvent", { type, touchPoints: p ? [{ x: p.x, y: p.y, id: 1 }] : [] });
const KEYS = { ArrowUp: 38, ArrowDown: 40, Home: 36, End: 35, Escape: 27, Enter: 13 };
export const press = async (app, k) => {
  for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: k, code: k, windowsVirtualKeyCode: KEYS[k], ...(k === "Enter" && type === "keyDown" ? { text: "\r" } : {}) });
  await sleep(40);
};
/** A finger down at `from`, held `hold`, then over `to` in steps; `end` lifts it there, `cancel` takes it away. */
export async function finger(app, from, to, { hold = 0, steps = 12, end = "touchEnd" } = {}) {
  await touch(app, "touchStart", from);
  if (hold) await sleep(hold), await app.run(`new Promise((r) => setTimeout(r, 0))`);
  for (let i = 1; i <= steps; i++) {
    await touch(app, "touchMove", { x: from.x + ((to.x - from.x) * i) / steps, y: from.y + ((to.y - from.y) * i) / steps });
    await sleep(16);
  }
  if (end) await touch(app, end, null), await sleep(120);
}
/** The browser's own drag, on a mouse's press at `from`, over each of `path`, and let go at the last (or called off). */
export async function drag(app, from, path, { drop = true } = {}) {
  const data = { items: [{ mimeType: "text/plain", data: "x" }], files: [], dragOperationsMask: 19 };
  await app.send("Input.setInterceptDrags", { enabled: true });
  try {
    await mouse(app, "mouseMoved", from);
    await mouse(app, "mousePressed", from, { button: "left", buttons: 1, clickCount: 1 });
    for (let i = 1; i <= 6; i++) await mouse(app, "mouseMoved", { x: from.x + 3 * i, y: from.y + i }, { button: "left", buttons: 1 }), await sleep(16);
    await app.until(`document.documentElement.dataset.dragging === 'ref'`, 3_000);
    await app.send("Input.dispatchDragEvent", { type: "dragEnter", ...path[0], data });
    for (const p of path) await app.send("Input.dispatchDragEvent", { type: "dragOver", ...p, data }), await sleep(30);
    const last = path[path.length - 1];
    await app.send("Input.dispatchDragEvent", { type: drop ? "drop" : "dragCancel", ...last, data }).catch(() => {});
    await mouse(app, "mouseReleased", last, { button: "left", buttons: 0, clickCount: 1 });
  } finally {
    await app.send("Input.setInterceptDrags", { enabled: false });
    await app.run(`(document.documentElement.dataset.dragging && document.querySelector('.led li.lift')?.dispatchEvent(new DragEvent('dragend', { bubbles: true })), true)`);
  }
  await sleep(120);
}
export async function frame(app, { width, height, finger: f }) {
  // A touch screen's scrollbar takes no room. Before the new size: a page laid out between the two keeps the scrollbar it
  // had, and its 10px, until something else lays it out again.
  await app.send("Emulation.setScrollbarsHidden", { hidden: f });
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: f, ...(f ? { maxTouchPoints: 5 } : {}) });
  await app.send("Emulation.setEmulatedMedia", { features: media({ finger: f, mode: "ink" }) });
}
