// What the checks of the app's small motion (Wave N9d) run in the page: the Chrome suite (n9d-subtle-motion-browser), its
// pictures (n9d-subtle-motion-shots) and Safari's engine (webkit-qa/n9d-motion). Each is source, put in every document
// before the app's own scripts, or read as an expression.

/**
 * Notes every animation the engine starts (`id: "n9d"`): on what, its frames, its time, in `__n9d`; and every one the
 * browser refused, in `__n9dRefused` (the engine lets a refusal go: here it is told).
 */
export const RECORD = `
  globalThis.__PILL_MOTION__ = true;
  window.__n9d = [];
  window.__n9dRefused = [];
  (() => {
    const orig = Element.prototype.animate;
    let els = 0;
    const within = (el) => { for (let p = el.parentElement; p; p = p.parentElement) if (p.getAnimations().some((a) => a.id === 'n9d' && !a.effect.pseudoElement)) return true; return false; };
    Element.prototype.animate = function (k, o) {
      const said = o && o.id === 'n9d' && { on: String(this.getAttribute('class') || this.tagName), tag: this.tagName, pseudo: o.pseudoElement || null, kf: k, fill: o.fill, ms: o.duration, easing: String(o.easing || ''), t: performance.now(), el: (this.__n9dEl ??= ++els), inside: !o.pseudoElement && within(this) };
      try {
        const a = orig.call(this, k, o);
        if (said) window.__n9d.push(said);
        return a;
      } catch (e) {
        if (said) window.__n9dRefused.push({ ...said, why: String(e) });
        throw e;
      }
    };
  })();
`;

/**
 * Time that can be held: `__hold(act)` runs `act` and holds every motion it starts on the first frame one is there (how
 * many), `__seek(share)` puts them all at one moment, a share of the longest's time (what each is), as a member's screen
 * has them then: a fade half as long as the move beside it is over half way. `__let()` lets them go on. The short timers
 * a way out waits on are held with them, and the engine's own run at a twentieth until they are held: an engine drawing
 * a frame in 100ms (WebKit with no GPU) would have a 100ms fade over before it was looked at.
 */
export const HOLD = `
  globalThis.__PILL_MOTION__ = true;
  (() => {
    const real = window.setTimeout.bind(window);
    window.__held = null;
    window.setTimeout = (fn, ms, ...a) => (window.__held && ms > 30 && ms < 1500 ? (window.__held.push(() => fn(...a)), 0) : real(fn, ms, ...a));
    window.__finite = () => document.getAnimations().filter((a) => a.effect && Number.isFinite(Number(a.effect.getComputedTiming().endTime)) && a.playState !== 'finished');
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (k, o) {
      const a = animate.call(this, k, o);
      if (window.__held && o && o.id === 'n9d') a.playbackRate = 0.05;
      return a;
    };
    window.__hold = (act) => new Promise((done) => {
      window.__held = [];
      act();
      let n = 0;
      const look = () => {
        const on = __finite();
        for (const a of on) a.pause();
        if (on.length && n > 1) return done(on.length);
        if (++n > 40) return done(0);
        requestAnimationFrame(look);
      };
      requestAnimationFrame(look);
    });
    window.__seek = (share) => {
      const said = [];
      const all = __finite();
      const whole = Math.max(1, ...all.map((a) => Number(a.effect.getComputedTiming().endTime)).filter((ms) => ms <= 600));
      for (const a of all) {
        a.pause();
        const t = a.effect.getComputedTiming();
        a.currentTime = Math.min(whole * share, Number(t.endTime) * 0.9999);
        const el = a.effect.target;
        const props = [...new Set(a.effect.getKeyframes().flatMap((k) => Object.keys(k)))].filter((p) => !['offset', 'easing', 'composite', 'computedOffset'].includes(p));
        said.push((el?.getAttribute?.('class') || el?.tagName || '?').slice(0, 60) + (a.effect.pseudoElement || '') + ' ' + props.join('+') + ' ' + Math.round(t.endTime) + 'ms' + (a.id ? ' #' + a.id : ''));
      }
      return said;
    };
    window.__let = () => { for (const a of __finite()) (a.playbackRate = 1), a.play(); const h = window.__held || []; window.__held = null; for (const f of h) f(); return true; };
  })();
`;

/** Page code: a computed colour, however the browser writes it (`rgb()`, `color(srgb …)`), as three numbers of 255. */
export const RGB = `((c) => { const x = new OffscreenCanvas(1, 1).getContext('2d'); x.fillStyle = c; x.fillRect(0, 0, 1, 1); return [...x.getImageData(0, 0, 1, 1).data].slice(0, 3); })`;

/** Page code: how many pixels of a picture (a base64 PNG) are nearer the colour of its words than that of their ground. */
export const inked = (png, words, ground) => `(async () => {
  const m = await createImageBitmap(await (await fetch('data:image/png;base64,${png}')).blob());
  const c = document.createElement('canvas'); c.width = m.width; c.height = m.height;
  const x = c.getContext('2d'); x.drawImage(m, 0, 0);
  const d = x.getImageData(0, 0, m.width, m.height).data, w = ${JSON.stringify(words)}, g = ${JSON.stringify(ground)};
  const off = (i, o) => Math.abs(d[i] - o[0]) + Math.abs(d[i + 1] - o[1]) + Math.abs(d[i + 2] - o[2]);
  let n = 0;
  for (let i = 0; i < d.length; i += 4) if (off(i, w) < off(i, g)) n++;
  return n;
})()`;
/** Page code: two pictures of one size (base64 PNGs) apart: `n` pixels by more than 6 of 255 in any colour, the most `by`. */
export const differ = (a, b) => `(async () => {
  const [x, y] = await Promise.all(${JSON.stringify([a, b])}.map(async (d) => {
    const m = await createImageBitmap(await (await fetch('data:image/png;base64,' + d)).blob());
    const c = new OffscreenCanvas(m.width, m.height).getContext('2d'); c.drawImage(m, 0, 0);
    return c.getImageData(0, 0, m.width, m.height).data;
  }));
  let n = x.length === y.length ? 0 : 1e9, by = 0;
  for (let i = 0; i < x.length; i += 4) { const d = Math.max(...[0, 1, 2].map((k) => Math.abs(x[i + k] - y[i + k]))); by = Math.max(by, d); if (d > 6) n++; }
  return { n, by };
})()`;
/**
 * A name of a thread's that fills two lines and more. Its first line is of narrow letters, so that it ends within one of
 * them (under 10px) of its room, under the actions, whatever the column's width; its second ends in wide ones.
 */
export const TWO_LINES = "Go or no go: l i t f r j I l i t f r j I l i t f r j A B C D E F G H K M N O P Q R S T U V X Y Z a b c d e g h k m n o p q s u v x y z";
/**
 * Page code: where a row's name (`row`, an expression) is looked at beside and under its actions. `first`: the first line
 * (down to its own foot) where the actions' plate is opaque; `second`: what is under the plate, at the name's end; both as
 * wide as the words go.
 */
export const LINES = (row) => `(() => {
  const r = (${row}).getBoundingClientRect(), p = (${row}).parentElement.querySelector(':scope > .ra').getBoundingClientRect(), s = getComputedStyle(${row}), rtl = s.direction === 'rtl', pad = parseFloat(rtl ? s.paddingLeft : s.paddingRight);
  const at = (from, to, top, foot) => ({ left: rtl ? r.left + from : r.right - to, top, width: to - from, height: foot - top });
  const solid = (rtl ? p.right - r.left : r.right - p.left) - 12, name = (${row}).querySelector('.one').getBoundingClientRect();
  return { lines: Math.round(name.height / 20), row: r.height, plate: p.bottom - r.top, first: at(pad, solid, r.top, name.top + 20), second: at(pad - 8, solid + 40, p.bottom, r.bottom) };
})()`;

/**
 * Page code: true once the sidebar's threads have kept their order for a second and a half (20 at most). The demo's own go
 * on working, and a row that moves up as one ends is no longer the row it was counted as.
 */
export const LIST_STILL = `new Promise((done) => { let was = '', since = performance.now(); const end = since + 20000; const look = () => { const at = [...document.querySelectorAll('.col li.trw')].filter((l) => l.getClientRects().length).map((l) => l.dataset.rowId + Math.round(l.getBoundingClientRect().top)).join(), t = performance.now(); if (at !== was) (was = at), (since = t); if (t - since > 1500 || t > end) return done(true); setTimeout(look, 25); }; look(); })`;

/** Nothing of a motion left on the page. */
export const CLEAN = `(() => {
  const left = [...document.querySelectorAll('[data-u-glide], [data-u-glide-at], [data-u-leave], [data-u-mark], [data-u-marked], [data-u-marking]')].map((e) => e.className || e.tagName);
  const running = document.getAnimations().filter((a) => a.id === 'n9d' && a.playState !== 'finished').length;
  const set = [...document.querySelectorAll('.app.r27, .app.r27 > *, .u-seg, .seg, [aria-expanded], .cl-h, .me')].filter((e) => e.style.translate || e.style.scale || e.style.transform || e.style.clipPath || e.style.willChange || e.style.getPropertyValue('--_glide')).map((e) => e.className);
  return { left, running, set, ok: !left.length && !running && !set.length };
})()`;

/**
 * Where a switch's knob stands now against its track, px from the track's own edges (`l`, `r`: under 0 is out of it):
 * `.u-switch > i`, its place, and the stretch under a press, how far its `::after` stands to the right of it, wherever
 * that is said from. The track in a row (`.u-toggle`, a finger's) is drawn on the
 * box's end edge.
 */
export const knob = (sw) => `(() => {
  const s = ${sw}, r = s.getBoundingClientRect(), n = (v) => parseFloat(v) || 0;
  const i = s.querySelector(':scope > i'), k = i.getBoundingClientRect(), after = getComputedStyle(i, '::after'), t = n(after.left) + n(after.translate);
  const own = getComputedStyle(s, '::after'), drawn = own.content !== 'none' && own.backgroundColor !== 'rgba(0, 0, 0, 0)';
  const left = r.left + (drawn ? n(own.left) : 0), wide = drawn ? n(own.width) : r.width;
  return { l: Math.min(k.left, k.left + t) - left, r: left + wide - Math.max(k.right, k.right + t), x: k.left - left, stretch: t };
})()`;
