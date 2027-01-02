// A double click on a PDF page in Chrome, for the tests that drive one over CDP (pdf-acrobat-parity, pdf-iter2-browser).

/**
 * Two real presses on one spot, 80 ms apart by the page's own clock however long a busy machine takes to send them:
 * the overlay tells a double click by `Date.now()` (`DOUBLE_MS`, 420). The clock stands still for the two, set a
 * second on, so the first is never the second half of an earlier press; it is put back whatever happens.
 * `mouse(type, x, y, extra)` sends a mouse event to the page and `run(expression)` runs in it.
 */
export const dblclicker = (mouse, run) => async (p) => {
  await mouse("mouseMoved", p.x, p.y, { button: "none" });
  await run(`(() => { const real = Date.now; let now = real.call(Date) + 1000; window.__clock = { step: (ms) => { now += ms; }, restore: () => { Date.now = real; delete window.__clock; } }; Date.now = () => now; })()`);
  try {
    await mouse("mousePressed", p.x, p.y, { buttons: 1, clickCount: 1 });
    await mouse("mouseReleased", p.x, p.y, { buttons: 0, clickCount: 1 });
    await run(`window.__clock.step(80)`);
    await mouse("mousePressed", p.x, p.y, { buttons: 1, clickCount: 2 });
    await mouse("mouseReleased", p.x, p.y, { buttons: 0, clickCount: 2 });
  } finally {
    await run(`window.__clock?.restore()`);
  }
};
