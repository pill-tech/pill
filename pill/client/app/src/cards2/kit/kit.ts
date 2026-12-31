// Pill's card kit: what an agent's own mini-app page is given when it is made with `kit: 1`, so a page of a few plain
// elements looks and moves as Pill's own cards do. One script and one style sheet, built into the hub
// (`tools/gen-card-kit.mjs` writes both to `crates/hub/src/cards/kit`), which puts them after the page's policy and
// bridge and before the page's own words. So it holds under the frame's policy as it is: `default-src 'none'`, inline
// script and style alone, nothing fetched, nothing read from a string as code.
//
//   <pill-figure value="1240" currency="AED"></pill-figure>        a figure whose digits roll to the next (`.value = 1300`)
//   <pill-chart></pill-chart>                                      `.series = [{ name, values, hue }]`, stacked areas; `.labels = [...]`
//   <pill-tabs options="5 years,10 years" value="0"></pill-tabs>   one of a few, `.value` its place from 0; says `change`
//   button, input, select, table                                   the page's own, dressed by the style sheet
//
// The geometry is the app's own (`../plot.ts`), never a second copy of it.

import "number-flow";
import type NumberFlow from "number-flow";
import { HUGE, decimalsFor, digits, ems, said, signOf } from "../num";
import { nearestAt, paths, scaleOf } from "../plot";

const EASE = "cubic-bezier(0.22, 1, 0.36, 1)";
const HUES = ["blue", "teal", "violet", "lime", "pink", "green"];
const make = <K extends keyof HTMLElementTagNameMap>(tag: K, cls = "", words = ""): HTMLElementTagNameMap[K] => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (words) e.textContent = words;
  return e;
};
const numeric = (v: unknown): number => (Number.isFinite(Number(v)) ? Number(v) : 0);
const signed = (v: number): string => `${v < 0 ? "\u2212" : ""}${digits(v, decimalsFor(v, [], null))}`;

// The app reads right to left: its frame is named so (`chat/InAppCard.tsx`), as a page in it cannot ask. Said beside
// `dir`, never as it: this runs before the page's own `<html>` is read, whose `dir` would then be dropped, and it wins.
const root = document.documentElement;
if (window.name === "pill-kit-rtl") root.dataset.rtl = "";
// At its own link nothing is round it: the page is its own ground, and says its own name, as the app does over a card.
if (window.parent === window) {
  root.dataset.alone = "";
  document.addEventListener("DOMContentLoaded", () => {
    // What the hub calls a page whose name it keeps back (`http.rs`, LOCKED_TITLE) is no name.
    if (document.title && document.title !== "Shared via Pill" && !document.querySelector("h1")) document.body.prepend(make("h1", "is-title", document.title));
  });
}

/** What an element says of itself: a form answers with its field of that name (`<input name="children">`) if asked plainly. */
const ask = <K extends keyof Element>(e: Element, what: K): Element[K] => Reflect.get(Element.prototype, what, e);
/** What stands in a box as it is laid out: for a thing that has no box (`display: contents`), what stands in that. */
const inside = (a: Element): Element[] => [...ask(a, "children")].flatMap((e) => (getComputedStyle(e).display === "contents" ? inside(e) : e));
/** From where to where a thing is drawn: a figure by what it holds, as its own box (which ends at `own`) may be its column's. */
const span = (e: Element) => {
  const r = e.getBoundingClientRect();
  const held = e instanceof PillFigure && e.firstElementChild;
  return { e, l: held ? held.getBoundingClientRect().left : r.left, r: held ? e.lastElementChild!.getBoundingClientRect().right : r.right, t: r.top, b: r.bottom, own: r.right };
};
/** What `make` says of a thing, asked of each once. */
const once = <T>(make: (e: Element) => T) => {
  const had = new WeakMap<Element, T>();
  return (e: Element): T => {
    if (!had.has(e)) had.set(e, make(e));
    return had.get(e)!;
  };
};
/** Whether a box may be told not to scroll sideways, and then does not: `e` is told so, and left so. */
const loose = (e: HTMLElement): boolean => {
  e.style.setProperty("overflow-x", "visible", "important");
  return getComputedStyle(e).overflowX === "visible";
};
/**
 * Whether a box that scrolls was made to sideways alone. How full it is does not tell, and a browser says `auto` of both
 * its ways whichever its page wrote; but its width's may be `visible` only where nothing is said of its height's. To ask
 * makes a box for a moment one that does not scroll, which ends a smooth scroll in it, so an empty copy is asked, in
 * copies of all it stands in, none of them drawn. One of the page's own elements is of SVG's names there: a sheet's rules
 * hold for it as for the page's, but nothing starts in it, as a copy would its work again. And none has its `on…`, as a
 * `<body>` gives those to its window, over what is there since. Where the page's sheet does not say of the copy what it
 * says of the box, it goes by what stands beside it or in it: another is asked, with bare copies of those (a name, a
 * class: a whole one would let go of a radio button, or fetch). Only where that is not it either is the box itself asked,
 * and its `style` put back to the letter. Once for good, each.
 */
const sideways = once((a) => {
  const { overflow, overflowY } = getComputedStyle(a);
  if (overflowY === "hidden") return true;
  const copy = (e: Element, bare = false) => {
    const name = ask(e, "localName");
    const to = document.createElementNS(customElements.get(name) || name === "iframe" ? NS : ask(e, "namespaceURI"), name) as HTMLElement;
    for (const at of ask(e, "attributes")) if (bare ? /^(class|id|role|data-.*|aria-.*)$/.test(at.name) : !(at.name.startsWith("on") && at.name in to)) to.setAttributeNode(at.cloneNode() as Attr);
    return to;
  };
  const held = (e: Element): Element => {
    const to = copy(e, true);
    to.append(...[...ask(e, "children")].map(held));
    return to;
  };
  let same = false;
  let alone = false;
  for (const more of [false, true]) {
    if (same) break;
    const one = copy(a);
    if (more) one.append(...[...ask(a, "children")].map(held));
    let top = one;
    for (let e = a; e.parentElement !== root; ) {
      const [was, put] = [e, top];
      e = e.parentElement!;
      top = copy(e);
      top.append(...(more ? [...ask(e, "children")].map((s) => (s === was ? put : copy(s, true))) : [put]));
    }
    top.hidden = true;
    root.append(top);
    same = getComputedStyle(one).overflow === overflow;
    alone = same && loose(one);
    top.remove();
  }
  if (!same) {
    const was = a.getAttribute("style");
    alone = loose(a as HTMLElement);
    // Written first, even if there was none: Chromium and WebKit leave an empty one of what script alone has set.
    a.setAttribute("style", was ?? "");
    if (was === null) a.removeAttribute("style");
  }
  return alone;
});
/**
 * Sizes each figure to what holds it (`--fit`) where that is less than its page's width: another beside it, a column of
 * its own. Each is first as large as it would be alone; those on a line that runs past what holds it, or over one
 * another, are then made smaller together, by how wide they are drawn and not by what was reckoned, and looked at again.
 *
 * Before that those are tried at their least, once: what runs over even then (a number in a ring, one drawn up over a
 * gauge, a banner out to the page's edges) is as its page means it, no size of theirs mends it, and it is let be. The
 * page keeps its height meanwhile, and every box round a figure its place: one scrolled to its foot would be drawn back,
 * and stay so. One that did not move is not told to, as that would end a scroll under way in it.
 */
const fit = () => {
  const all = [...document.querySelectorAll<PillFigure>("pill-figure")];
  const size = (of: Iterable<PillFigure>, to: string) => {
    for (const f of of) f.style.setProperty("--fit", to);
  };
  // By a figure and what holds it: how far its line runs past the sides, and over itself; and which of them are let be.
  const first = new Map<string, number>();
  const letBe = new Set<string>();
  // Those made smaller as they run past what holds them, and all they stand in.
  const tight = new Set<Element>();
  size(all, "");
  const { body } = document;
  const places = new Map<Element, [number, number]>();
  for (const f of all) for (let e = f.parentElement; e && !places.has(e); e = e.parentElement) places.set(e, [e.scrollLeft, e.scrollTop]);
  // What is asked of the room it has, from a thing outward: to the box it scrolls in; and nothing in one that scrolls
  // sideways, as what is in that may be as wide as it likes.
  const flat = (e: Element) => /^(inline|contents)$/.test(getComputedStyle(e).display);
  const placed = (e: Element) => /absolute|fixed/.test(getComputedStyle(e).position);
  const holders = once((a): Element[] | null => {
    if (a === root) return [];
    const own = getComputedStyle(a);
    if (a !== body && /auto|scroll/.test(own.overflowX)) return sideways(a) ? null : [];
    const out = holders(a.parentElement!);
    return out && !flat(a) ? [a, ...out] : out;
  });
  const tall = root.style.minHeight;
  for (let turn = 0; turn < 8; turn++) {
    const less = new Map<PillFigure, number>();
    const by = (f: PillFigure, part: number) => less.set(f, Math.min(less.get(f) ?? 1, Math.max(0, part)));
    // Each thing is measured once a turn, however many figures stand in it.
    const drawn = once(span);
    const room = once((a) => {
      const own = getComputedStyle(a);
      const box = a.getBoundingClientRect();
      // Its sides go with what is in it, where that is scrolled sideways: one that cuts off its sides may be, by its page.
      const gone = a.scrollLeft;
      const l = box.left + parseFloat(own.borderLeftWidth) + parseFloat(own.paddingLeft) - gone;
      const r = box.right - parseFloat(own.borderRightWidth) - parseFloat(own.paddingRight) - gone;
      const all = inside(a).filter((e) => e.localName !== "pill-chart").map(drawn).sort((x, y) => x.l - y.l);
      return {
        all,
        l,
        r,
        held: all.filter((s) => !placed(s.e)),
        // What its page has placed from the room at its sides (a button to scroll by, a rail): over what runs past, as is meant.
        aside: all.filter((s) => placed(s.e) && ((s.l > r - 1 && s.l < box.right - gone - 1) || (s.r < l + 1 && s.r > box.left - gone + 1))),
      };
    });
    const look = (f: PillFigure, n: number) => {
      const at = drawn(f);
      const mid = (at.t + at.b) / 2;
      const beside = (s: typeof at) => s.r > s.l && s.t < mid && s.b > mid;
      if (!beside(at)) return;
      // Wider than its own box, which is its column's where it stands in a grid.
      const past = at.r - at.own;
      if (past > 0.5) by(f, 1 - (past + 0.5) / (at.r - at.l));
      holders(f.parentElement!)?.forEach((a, up, within) => {
        const { l, r, held } = room(a);
        const line = held.filter(beside);
        // Past its near side and its far side; and over the one before.
        const near = Math.max(0, l - Math.min(...line.map((s) => s.l)));
        const end = Math.max(0, Math.max(...line.map((s) => s.r)) - r);
        const laps = line.reduce((sum, s, i) => sum + (i ? Math.max(0, line[i - 1]!.r - s.l) : 0), 0);
        let over = 0;
        // Whether what runs past may be scrolled to: in a box that scrolls, and nothing stands on that side of it on the
        // way out to that box (a column's), which it would be drawn over; nor one beside it, on either side, that is made
        // smaller, as the last of some columns is one of them. By all that is as high as it, a short word at its top too; in
        // each thing round it, one of no box of its own as well (columns in a `<span>`).
        const free = () =>
          !within.includes(body) &&
          within.slice(up).every((b) => {
            const [at, high] = [drawn(b), drawn(a)];
            for (let out = b.parentElement!; ; out = out.parentElement!) {
              const { all, held, aside } = room(out);
              // How far to the right of it a thing stands: from its edge; or where its page lays both out, and they are drawn
              // over one another as their columns are too narrow for their own padding, from its middle.
              const off = (s: typeof at) => (s.l > at.r - 1 ? 1 : s.r < at.l + 1 ? -1 : held.includes(s) ? Math.sign(Math.round(s.l + s.r - at.l - at.r)) : 0);
              if (all.some((s) => s.r > s.l && s.t + 1 < high.b && s.b - 1 > high.t && !ask(s.e, "contains").call(s.e, a) && (placed(b) || !aside.includes(s)) && ((end > 0.5 && off(s) > 0) || (near > 0.5 && off(s) < 0) || tight.has(s.e)))) return false;
              if (!flat(out)) return true;
            }
          });
        [near + end, laps].forEach((far, i) => {
          const which = `${n} ${up} ${i}`;
          if (!turn) first.set(which, far);
          // At their least: still over one another at all; or past a side by most of what it was. Or past one at all where it
          // may be scrolled to, as it would still have to be, only smaller.
          if (turn === 1) {
            const was = first.get(which)!;
            if (far > 0.5 && (i || far > was / 2 || free())) letBe.add(which);
            else if (!i && was > 0.5) for (let e: Element | null = f; e && !tight.has(e); e = e.parentElement) tight.add(e);
          }
          if (!letBe.has(which)) over += far;
        });
        if (over > 0.5) {
          const those = all.filter((o) => beside(drawn(o)) && holders(o.parentElement!)?.includes(a));
          const part = 1 - (over + 0.5) / those.reduce((wide, o) => wide + drawn(o).r - drawn(o).l, 0);
          for (const o of those) by(o, part);
        }
      });
    };
    // At their least, over again until no more are to be made smaller: one looked at before those beside it (a row laid out
    // from its end) is not scrolled to once they are.
    let found: number;
    do {
      found = tight.size;
      if (turn === 1) letBe.clear();
      all.forEach(look);
    } while (tight.size > found);
    if (turn === 1) {
      size(all, "");
      root.style.minHeight = tall;
      places.forEach(([left, top], e) => (e.scrollLeft !== left || e.scrollTop !== top) && e.scrollTo({ left, top, behavior: "instant" }));
    } else if (!less.size) return;
    else if (!turn) {
      root.style.minHeight = `${root.scrollHeight}px`;
      size(less.keys(), "0px");
    } else for (const [f, part] of less) f.style.setProperty("--fit", `${(parseFloat(getComputedStyle(f).fontSize) * part).toFixed(1)}px`);
  }
};
// Once a frame for all of them: what a page said of its figures, then their room. By a timer where no frame comes: one
// scrolled out of view is drawn none, and is to have its figures' size, and so its height, before it is seen.
const changed = new Set<PillFigure>();
let waiting = false;
const settle = () => {
  if (!waiting) return;
  waiting = false;
  for (const one of changed) if (one.isConnected) one.put();
  changed.clear();
  fit();
};
const soon = (f?: PillFigure) => {
  if (f) changed.add(f);
  if (waiting) return;
  waiting = true;
  requestAnimationFrame(settle);
  setTimeout(settle, 99);
};

class PillFigure extends HTMLElement {
  static observedAttributes = ["value", "currency", "unit", "decimals"];
  private flow: NumberFlow | null = null;
  private signs: string | null = null;
  private last = 0;
  get value(): number {
    return numeric(this.getAttribute("value"));
  }
  set value(v: number) {
    this.setAttribute("value", String(v));
  }
  connectedCallback() {
    this.put();
    soon();
    if (this.parentElement) widths.observe(this.parentElement);
  }
  attributeChangedCallback() {
    soon(this);
  }
  put() {
    const cur = this.getAttribute("currency") ?? "";
    const unit = this.getAttribute("unit") ?? "";
    const given = this.getAttribute("decimals");
    const n = { value: this.value, currency: cur, unit, decimals: decimalsFor(this.value, [], given === null ? null : Number(given), cur) };
    const { sign, code } = signOf(cur);
    // Past what digits can show, a power of ten in words; made again for that, and for another currency or unit.
    const huge = Math.abs(n.value) >= HUGE;
    const signs = `${cur}\0${unit}\0${huge}`;
    const lead = `${n.value < 0 ? "\u2212" : ""}${sign}`;
    if (this.signs !== signs) {
      this.signs = signs;
      this.flow = huge ? null : document.createElement("number-flow");
      this.replaceChildren(...(code ? [make("small", "code", code)] : []), this.flow ?? make("span"), ...(unit ? [make("small", unit === "%" ? "unit tight" : "unit", unit)] : []));
      this.setAttribute("role", "img");
    }
    this.setAttribute("aria-label", said(n));
    const text = `${lead}${digits(n.value, n.decimals)}`;
    const wide = ems({ code, text, unit });
    this.style.setProperty("--big", wide.big.toFixed(2));
    this.style.setProperty("--small", wide.small.toFixed(2));
    const f = this.flow;
    if (!f) return void (this.querySelector("span")!.textContent = text);
    f.locales = "en-US";
    f.format = { minimumFractionDigits: n.decimals, maximumFractionDigits: n.decimals };
    // The minus before the currency's sign, as money is written.
    f.numberPrefix = lead || undefined;
    // A hand still moving (a range dragged) reads each figure as it is; a single change rolls.
    const now = performance.now();
    f.animated = now - this.last > 160;
    this.last = now;
    f.transformTiming = f.spinTiming = { duration: 360, easing: EASE };
    f.update(Math.abs(n.value));
  }
}

interface Series {
  name: string;
  values: number[];
  hue?: string;
}
const NS = "http://www.w3.org/2000/svg";
class PillChart extends HTMLElement {
  private data: Series[] = [];
  private names: string[] = [];
  private at: number | null = null;
  private heard = false;
  get series(): Series[] {
    return this.data;
  }
  set series(s: Series[]) {
    // As many points to each as the longest has, every one a number: a short one is nothing past its end.
    const given = (Array.isArray(s) ? s : []).filter((one) => Array.isArray(one?.values) && one.values.length);
    const n = Math.max(0, ...given.map((one) => one.values.length));
    this.data = given.map((one) => ({ ...one, name: String(one.name ?? ""), values: Array.from({ length: n }, (_, i) => numeric(one.values[i])) }));
    // A hand may be on it: on the last point, where the one it was on is gone.
    if (this.at !== null) this.at = n ? Math.min(this.at, n - 1) : null;
    this.draw();
  }
  get labels(): string[] {
    return this.names;
  }
  /** What stands under each point: a year, a day. */
  set labels(l: string[]) {
    this.names = (Array.isArray(l) ? l : []).map(String);
    this.draw();
  }
  connectedCallback() {
    if (!this.heard) {
      this.heard = true;
      for (const t of ["pointerdown", "pointermove"] as const)
        this.addEventListener(t, (e) => {
          const r = this.getBoundingClientRect();
          const n = this.data[0]?.values.length ?? 0;
          if (n && r.width) this.point(nearestAt((e.clientX - r.left) / r.width, n));
        });
      for (const t of ["pointerleave", "pointerup", "pointercancel"]) this.addEventListener(t, () => this.point(null));
    }
    this.draw();
  }
  private point(i: number | null) {
    if (i === this.at) return;
    this.at = i;
    this.told();
    this.dispatchEvent(new CustomEvent("point", { detail: i, bubbles: true }));
  }
  private hue(s: Series, k: number): string {
    return `var(--${HUES.includes(s.hue ?? "") ? s.hue : (HUES[k] ?? "quiet")})`;
  }
  /** The row under the plot: its first and last label; under a hand, that point's own, then what each series is there (past three of them, what they come to). */
  private told() {
    const i = this.at;
    this.style.setProperty("--x", String(i === null ? 1 : i / Math.max(1, (this.data[0]?.values.length ?? 2) - 1)));
    this.toggleAttribute("data-on", i !== null);
    const end = make("span", "", i === null ? this.names[(this.data[0]?.values.length ?? 0) - 1] : "");
    if (i !== null) {
      if (this.data.length > 3) end.append(signed(this.data.reduce((sum, s) => sum + s.values[i]!, 0)));
      else
        this.data.forEach((s, k) => {
          const key = make("i");
          key.style.setProperty("--k", this.hue(s, k));
          end.append(key, signed(s.values[i]!));
        });
    }
    this.querySelector(".ends")?.replaceChildren(make("span", "", this.names[i ?? 0]), end);
  }
  private draw() {
    if (!this.isConnected) return;
    if (!this.data.length) return this.told(), this.replaceChildren();
    const tall = numeric(this.getAttribute("height"));
    const h = tall > 0 ? tall : 140;
    const n = this.data[0]!.values.length;
    // Stacked: each series stands on the ones before it, the first at the foot.
    const tops: number[][] = [];
    this.data.forEach((s, k) => tops.push(s.values.map((v, i) => v + (tops[k - 1]?.[i] ?? 0))));
    const scale = scaleOf(tops.flat(), [0], 0.06, 0);
    let svg = this.querySelector("svg");
    if (!svg) {
      svg = document.createElementNS(NS, "svg");
      svg.setAttribute("preserveAspectRatio", "none");
      svg.setAttribute("aria-hidden", "true");
      this.append(svg, make("i", "hair"), make("div", "ends"));
      this.setAttribute("role", "img");
    }
    const last = (s: Series) => `${s.name} ${signed(s.values[n - 1]!)}`.trim();
    if (!this.title) this.setAttribute("aria-label", this.data.map(last).join(", "));
    svg.setAttribute("viewBox", `0 0 1000 ${h}`);
    svg.style.height = `${h}px`;
    const want = this.data.length * 2;
    while (svg.childElementCount < want) svg.append(document.createElementNS(NS, "path"));
    while (svg.childElementCount > want) svg.lastElementChild!.remove();
    // The tallest first, each lower one over it.
    this.data
      .map((s, k) => ({ s, k }))
      .reverse()
      .forEach(({ s, k }, order) => {
        const d = paths(tops[k]!, scale, h);
        const hue = this.hue(s, k);
        [d.area, d.line].forEach((path, i) => {
          const el = svg!.children[order * 2 + i] as SVGPathElement;
          el.setAttribute("d", path);
          el.setAttribute("class", i ? "edge" : "wash");
          el.style.setProperty("--k", hue);
        });
      });
    this.told();
  }
}

class PillTabs extends HTMLElement {
  static observedAttributes = ["value"];
  private keys: HTMLButtonElement[] = [];
  get value(): number {
    return numeric(this.getAttribute("value"));
  }
  set value(v: number) {
    this.pick(numeric(v), false);
  }
  connectedCallback() {
    if (this.keys.length) return;
    const names = (this.getAttribute("options") ?? "").split(",").map((s) => s.trim());
    this.setAttribute("role", "radiogroup");
    this.style.setProperty("--n", String(names.length));
    this.keys = names.map((name, i) => {
      const b = make("button", "", name);
      b.type = "button";
      // Its own words' way: "5 years" is that on a page that reads right to left too.
      b.dir = "auto";
      b.setAttribute("role", "radio");
      b.onclick = () => this.pick(i, true);
      b.onkeydown = (e) => {
        const side = getComputedStyle(this).direction === "rtl" ? -1 : 1;
        const go = e.key === "ArrowRight" ? side : e.key === "ArrowLeft" ? -side : e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
        if (!go) return;
        e.preventDefault();
        const to = (i + go + names.length) % names.length;
        this.pick(to, true);
        this.keys[to]!.focus();
      };
      return b;
    });
    this.replaceChildren(make("i", "thumb"), ...this.keys);
    this.pick(this.value, false);
  }
  attributeChangedCallback(_name: string, was: string | null, now: string | null) {
    if (this.keys.length && was !== now) this.pick(this.value, false);
  }
  private pick(to: number, tell: boolean) {
    const i = this.keys.length ? Math.max(0, Math.min(this.keys.length - 1, Math.round(to))) : to;
    const was = this.value;
    this.setAttribute("value", String(i));
    this.style.setProperty("--i", String(i));
    this.keys.forEach((b, k) => {
      b.setAttribute("aria-checked", String(k === i));
      b.tabIndex = k === i ? 0 : -1;
    });
    if (tell && i !== was) this.dispatchEvent(new Event("change", { bubbles: true }));
  }
}

// A range's own fill, kept beside its thumb: the one thing the style sheet cannot know. As it moves; and after a press,
// or as a range is put in the page, for the page may have set one itself.
const fill = (r: HTMLInputElement) => {
  const lo = numeric(r.min);
  const hi = r.max === "" ? 100 : numeric(r.max);
  r.style.setProperty("--f", String(hi > lo ? (Number(r.value) - lo) / (hi - lo) : 0));
};
let sweeping = 0;
const sweep = () => {
  sweeping ||= requestAnimationFrame(() => {
    sweeping = 0;
    document.querySelectorAll<HTMLInputElement>("input[type=range]").forEach(fill);
  });
};
document.addEventListener("input", (e) => e.target instanceof HTMLInputElement && e.target.type === "range" && fill(e.target), true);
for (const on of ["input", "change", "click", "reset", "DOMContentLoaded"]) document.addEventListener(on, sweep);
new MutationObserver(sweep).observe(root, { childList: true, subtree: true });

// What holds a figure became wider or narrower, the frame did, or the typeface came in.
const widths = new ResizeObserver(() => soon());
document.fonts.ready.then(() => soon());
addEventListener("resize", () => soon());

customElements.define("pill-figure", PillFigure);
customElements.define("pill-chart", PillChart);
customElements.define("pill-tabs", PillTabs);
