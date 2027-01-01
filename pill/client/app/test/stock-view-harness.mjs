// A behavioural harness for stock Built-In View bundles (`pill/crates/hub/stock_views/<niche>/<slug>/index.html`): the
// bundle's own markup parsed into a small DOM, its own script run in a `vm` against a stub `pill` the test writes, with
// a clock the test moves by hand. No browser, no kit: `pill.ui` helpers are stand-ins that record what they were asked
// (the kit's own tests hold the helpers). What it is for: a View's behaviour against its data (sample or a source,
// paging, retries, what the page store may and may not override, what a brief carries), as the Findings reference
// package does in builtin-views-kit2.test.mjs. Every niche package can run its bundle the same way, kit 2's or kit 3's
// (stock-view-harness.test.mjs holds the stand-ins to the kit's own names and refusals).

import vm from "node:vm";

/** An event: `stopPropagation` and `preventDefault` said, `target` the element it was dispatched on. */
export class HEvent {
  constructor(type, init = {}) {
    this.type = type;
    Object.assign(this, init);
    this.defaultPrevented = false;
    this.stopped = false;
  }
  preventDefault() {
    this.defaultPrevented = true;
  }
  stopPropagation() {
    this.stopped = true;
  }
}

class Node {
  constructor(doc) {
    this.ownerDocument = doc;
    this.parentElement = null;
    this.children = [];
    this.childNodes = [];
    this.listeners = new Map();
  }
  addEventListener(type, fn) {
    (this.listeners.get(type) ?? this.listeners.set(type, []).get(type)).push(fn);
  }
  removeEventListener(type, fn) {
    const l = this.listeners.get(type);
    if (l) this.listeners.set(type, l.filter((f) => f !== fn));
  }
  /** Runs this node's listeners, then its ancestors' (bubbling), unless one stops it. */
  dispatchEvent(e) {
    if (!e.target) e.target = this;
    for (let at = this; at && !e.stopped; at = at.parentElement ?? (at === at.ownerDocument?.documentElement ? at.ownerDocument : null)) {
      for (const fn of [...(at.listeners.get(e.type) ?? [])]) fn.call(at, e);
      if (at === at.ownerDocument) break;
    }
    return !e.defaultPrevented;
  }
}

class Text extends Node {
  constructor(doc, text) {
    super(doc);
    this.nodeType = 3;
    this.data = String(text);
  }
  get textContent() {
    return this.data;
  }
  set textContent(v) {
    this.data = String(v);
  }
  remove() {
    const p = this.parentElement;
    if (p) p.childNodes = p.childNodes.filter((c) => c !== this);
    this.parentElement = null;
  }
}

class Elem extends Node {
  constructor(doc, tag) {
    super(doc);
    this.nodeType = 1;
    this.tagName = tag.toUpperCase();
    this.attrs = new Map();
    this.style = { props: {}, setProperty(k, v) { this.props[k] = String(v); }, removeProperty(k) { delete this.props[k]; } };
    this.tabIndex = -1;
    this.type = "";
    this.title = "";
    this.scrollTop = 0;
    const cls = () => (this.getAttribute("class") || "").split(/\s+/).filter(Boolean);
    const set = (list) => this.setAttribute("class", list.join(" "));
    this.classList = {
      add: (...c) => set([...new Set([...cls(), ...c])]),
      remove: (...c) => set(cls().filter((x) => !c.includes(x))),
      contains: (c) => cls().includes(c),
      toggle: (c, on) => ((on ?? !cls().includes(c)) ? (set([...new Set([...cls(), c])]), true) : (set(cls().filter((x) => x !== c)), false)),
    };
  }
  get className() {
    return this.getAttribute("class") || "";
  }
  set className(v) {
    this.setAttribute("class", String(v));
  }
  get id() {
    return this.getAttribute("id") || "";
  }
  set id(v) {
    this.setAttribute("id", v);
  }
  setAttribute(k, v) {
    this.attrs.set(k, String(v));
  }
  getAttribute(k) {
    return this.attrs.has(k) ? this.attrs.get(k) : null;
  }
  hasAttribute(k) {
    return this.attrs.has(k);
  }
  removeAttribute(k) {
    this.attrs.delete(k);
  }
  get hidden() {
    return this.hasAttribute("hidden");
  }
  set hidden(v) {
    if (v) this.setAttribute("hidden", "");
    else this.removeAttribute("hidden");
  }
  append(...nodes) {
    for (let n of nodes) {
      if (typeof n === "string") n = new Text(this.ownerDocument, n);
      if (n.parentElement) n.remove();
      n.parentElement = this;
      this.childNodes.push(n);
      if (n instanceof Elem) this.children.push(n);
    }
  }
  appendChild(n) {
    this.append(n);
    return n;
  }
  insertBefore(n, at) {
    if (!at) return this.appendChild(n);
    const i = this.childNodes.indexOf(at);
    if (i < 0) throw new Error("insertBefore: not a child of this element");
    this.append(n, ...this.childNodes.slice(i).filter((c) => c !== n));
    return n;
  }
  prepend(...nodes) {
    const rest = this.childNodes.slice();
    this.childNodes = [];
    this.children = [];
    this.append(...nodes, ...rest);
  }
  remove() {
    const p = this.parentElement;
    if (p) {
      p.childNodes = p.childNodes.filter((c) => c !== this);
      p.children = p.children.filter((c) => c !== this);
    }
    this.parentElement = null;
  }
  get firstChild() {
    return this.childNodes[0] ?? null;
  }
  get lastChild() {
    return this.childNodes[this.childNodes.length - 1] ?? null;
  }
  get textContent() {
    return this.childNodes.map((c) => c.textContent).join("");
  }
  set textContent(v) {
    for (const c of this.childNodes) c.parentElement = null;
    this.childNodes = [];
    this.children = [];
    if (v !== "" && v != null) this.append(String(v));
  }
  get innerText() {
    return this.textContent;
  }
  matches(sel) {
    return matchesSelector(this, sel);
  }
  closest(sel) {
    for (let at = this; at; at = at.parentElement) if (at instanceof Elem && at.matches(sel)) return at;
    return null;
  }
  querySelectorAll(sel) {
    const out = [];
    const walk = (n) => n.children.forEach((c) => (c.matches(sel) && out.push(c), walk(c)));
    walk(this);
    return out;
  }
  querySelector(sel) {
    return this.querySelectorAll(sel)[0] ?? null;
  }
  click() {
    this.dispatchEvent(new HEvent("click"));
  }
  focus() {
    this.ownerDocument.activeElement = this;
  }
  blur() {}
  scrollTo() {}
  scrollIntoView() {}
  getBoundingClientRect() {
    return { left: 0, top: 0, right: 600, bottom: 40, width: 600, height: 40 };
  }
}

/** One compound selector (`tag.a.b#id[k][k="v"]`) against one element. */
function matchesCompound(el, compound) {
  const re = /([a-zA-Z][\w-]*)|\.([\w-]+)|#([\w-]+)|\[([\w-]+)(?:="([^"]*)")?\]/g;
  let m;
  let used = 0;
  while ((m = re.exec(compound))) {
    used += m[0].length;
    if (m[1] && el.tagName !== m[1].toUpperCase()) return false;
    if (m[2] && !el.classList.contains(m[2])) return false;
    if (m[3] && el.id !== m[3]) return false;
    if (m[4] && (m[5] === undefined ? !el.hasAttribute(m[4]) : el.getAttribute(m[4]) !== m[5])) return false;
  }
  if (used !== compound.length) throw new Error(`the harness reads no selector like \`${compound}\``);
  return true;
}

/** A selector list of descendant chains (`.a .b, #c`) against one element. */
function matchesSelector(el, sel) {
  return sel.split(",").some((one) => {
    const parts = one.trim().split(/\s+/);
    if (!matchesCompound(el, parts[parts.length - 1])) return false;
    let at = el.parentElement;
    for (let i = parts.length - 2; i >= 0; i--) {
      while (at && !(at instanceof Elem && matchesCompound(at, parts[i]))) at = at.parentElement;
      if (!at) return false;
      at = at.parentElement;
    }
    return true;
  });
}

class Document extends Node {
  constructor() {
    super(null);
    this.ownerDocument = this;
    this.documentElement = new Elem(this, "html");
    this.body = new Elem(this, "body");
    this.documentElement.append(this.body);
    this.documentElement.parentElement = null;
    this.activeElement = null;
  }
  createElement(tag) {
    return new Elem(this, tag);
  }
  createTextNode(text) {
    return new Text(this, text);
  }
  getElementById(id) {
    return this.documentElement.querySelectorAll(`#${id}`)[0] ?? null;
  }
  querySelectorAll(sel) {
    return this.documentElement.querySelectorAll(sel);
  }
  querySelector(sel) {
    return this.documentElement.querySelector(sel);
  }
}

/** Parses a bundle's static markup (tags and attributes; text kept) into `parent`. */
function parseInto(doc, parent, html) {
  const re = /<(\/)?([a-zA-Z][\w-]*)([^>]*)>|([^<]+)/g;
  const stack = [parent];
  let m;
  while ((m = re.exec(html))) {
    const top = stack[stack.length - 1];
    if (m[4] !== undefined) {
      if (m[4].trim()) top.append(m[4]);
      continue;
    }
    if (m[1]) {
      if (stack.length > 1) stack.pop();
      continue;
    }
    const el = doc.createElement(m[2]);
    for (const a of m[3].matchAll(/([\w:-]+)(?:="([^"]*)")?/g)) el.setAttribute(a[1], a[2] ?? "");
    top.append(el);
    if (!/^(br|img|input|meta|link|hr)$/i.test(m[2]) && !m[3].trim().endsWith("/")) stack.push(el);
  }
}

/** Noon UTC on the day most samples are read against (`as_of`): what a View run in a test takes for now, so its dated
 * rows read the same on any day the suite runs. Never the real clock. */
export const SAMPLE_NOW = Date.UTC(2026, 11, 21, 12, 0);

/** A `Date` whose now is `now()`, for a View's script; a date it is given is read as ever. */
export const dateAt = (now) =>
  class extends Date {
    constructor(...a) {
      super(...(a.length ? a : [now()]));
    }
    static now() {
      return now();
    }
  };

/** The `Date` held at `SAMPLE_NOW`. */
export const SampleDate = dateAt(() => SAMPLE_NOW);

/** A clock the test moves: `setTimeout` waits on it, `advance(ms)` runs what came due, in order. */
export function handClock(start = SAMPLE_NOW) {
  let now = start;
  let seq = 0;
  const due = new Map();
  return {
    now: () => now,
    set(fn, ms) {
      const id = ++seq;
      due.set(id, { at: now + Math.max(0, Number(ms) || 0), fn });
      return id;
    },
    clear(id) {
      due.delete(id);
    },
    get pending() {
      return [...due.values()].map((d) => d.at - now).sort((a, b) => a - b);
    },
    async advance(ms) {
      const until = now + ms;
      for (;;) {
        const next = [...due.entries()].sort((a, b) => a[1].at - b[1].at)[0];
        if (!next || next[1].at > until) break;
        due.delete(next[0]);
        now = next[1].at;
        next[1].fn();
        await settle();
      }
      now = until;
      await settle();
    },
  };
}

/** Lets every promise already made run (a few macrotask turns). */
export async function settle(turns = 8) {
  for (let i = 0; i < turns; i++) await new Promise((r) => setImmediate(r));
}

/**
 * `pill.ui.ago` (`src/sidebar-pages/ui.ts`): a short time since `at`, `now` being the test's clock's when left out.
 */
function agoAt(at, now) {
  const t = typeof at === "number" ? at : Date.parse(at);
  if (!Number.isFinite(t) || typeof now !== "number" || !Number.isFinite(now)) return "–";
  const s = Math.max(0, (now - t) / 1000);
  const said = (per, unit) => `${Math.floor(s / per)}${unit}`;
  return s < 60 ? "now" : s < 3600 ? said(60, "m") : s < 86400 ? said(3600, "h") : s < 604800 ? said(86400, "d") : s < 31536000 ? said(604800, "w") : said(31536000, "y");
}

/**
 * Kit 3's helpers (`Ui3` in `src/sidebar-pages/ui.ts`) as stand-ins: options the kit refuses are refused in its words;
 * the rest is kept as `opts`, each `update` merged in, for a test to read and to call (`opts.onSelect("a")`) as a person
 * would. Nothing is drawn, but for the panels `tabs` shows and hides (`active`: the tab chosen; `pick(id)` presses one of
 * its tabs), each put back as it was once a tab no longer holds it or the tabs are destroyed.
 * `groupedList` keeps the `groups` it was last given; `select(id)` presses one of their rows.
 */
function kit3StandIns(ui, clock) {
  const handle = (kept, name, list, more = () => ({})) => (el, first) => {
    if (!el || !first || typeof first.label !== "string" || !first.label || (list && !Array.isArray(first[list]))) throw new Error(`pill.ui: ${name}(element, { label${list ? `, ${list}` : ""} })`);
    const h = { el, opts: { ...first }, destroyed: false, update(next) { Object.assign(h.opts, next); }, focus() {}, destroy() { h.destroyed = true; } };
    Object.assign(h, more(h));
    kept.push(h);
    return h;
  };
  return {
    groupedList: handle(ui.groupedLists, "groupedList", "groups", (h) => ({
      groups: h.opts.groups,
      selected: h.opts.selected ?? null,
      update(next) {
        Object.assign(h.opts, next);
        h.groups = h.opts.groups;
        if (next.selected !== undefined) h.selected = next.selected;
      },
      select(id) {
        if (!h.groups.some((g) => g.rows?.some((r) => r.id === id))) throw new Error(`no row ${JSON.stringify(id)} in the list "${h.opts.label}"`);
        h.selected = id;
        h.opts.onSelect?.(id);
      },
    })),
    tabs: handle(ui.tabs, "tabs", "tabs", (h) => {
      const has = (id) => h.opts.tabs.some((t) => t.id === id);
      /** Each panel held, and whether it was hidden before. */
      const panels = new Map();
      const letGo = (p) => {
        p.hidden = panels.get(p);
        panels.delete(p);
      };
      const show = (id) => {
        h.active = has(id) ? id : (h.opts.tabs[0]?.id ?? null);
        const held = new Set();
        for (const { id: tab, panel } of h.opts.tabs) {
          if (!panel) continue;
          held.add(panel);
          if (!panels.has(panel)) panels.set(panel, panel.hidden);
          panel.hidden = tab !== h.active;
        }
        for (const p of [...panels.keys()]) if (!held.has(p)) letGo(p);
      };
      show(h.opts.active);
      return {
        update(next) {
          Object.assign(h.opts, next);
          show(next.active ?? h.active);
        },
        pick(id) {
          if (!has(id)) throw new Error(`no tab ${JSON.stringify(id)} in the tabs "${h.opts.label}"`);
          const other = id !== h.active;
          show(id);
          if (other) h.opts.onChange?.(id);
        },
        destroy() {
          h.destroyed = true;
          for (const p of [...panels.keys()]) letGo(p);
        },
      };
    }),
    splitButton: handle(ui.splitButtons, "splitButton"),
    checksLedger: handle(ui.checksLedgers, "checksLedger", "checks"),
    agentActivity: handle(ui.agentActivities, "agentActivity"),
    patchViewer: handle(ui.patchViewers, "patchViewer", "files", (h) => ({ wentTo: null, goTo(path) { h.wentTo = path; } })),
    ago: (at, now = clock.now()) => agoAt(at, now),
  };
}

/** What the app's `oneLine` (`src/sidebar-pages/bridge.ts`) makes of a hint: one line, with nothing hidden in it. */
const oneLine = (v) => v.replace(/[\u0000-\u001f\u007f-\u009f]+/g, " ").replace(/[\u200B-\u200F\u202A-\u202E\u2060-\u206F\uFEFF]/g, "").trim().replace(/ {2,}/g, " ");

/**
 * `pill.menu` as the app takes it (`menuLines` in `src/sidebar-pages/bridge.ts`): a list, or `{ items, anchor }`, `"-"`
 * for a rule, each item's `danger`, `disabled`, `checked` and `hint`; what the app refuses is refused in its words. Each
 * is kept in `ui.menus` as `{ items, anchor }`, `anchor` being the element (or box) it opens under, or null. The test's
 * own `menu(items, anchor)` says which id is chosen; one that is not there, or is disabled, cannot be: that is null.
 */
function menuStandIn(ui, choose) {
  const isObj = (v) => !!v && typeof v === "object" && !Array.isArray(v);
  const bad = (what) => {
    throw Object.assign(new Error(`pill.menu: expected ${what}`), { code: "bad_args" });
  };
  const text = (v, what) => (typeof v === "string" && v.length > 0 && v.length <= 80 ? v : bad(what));
  const lines = (given) => {
    const out = [];
    for (const it of given) {
      if (it === "-") {
        if (out.length && out[out.length - 1] !== "-") out.push("-");
        continue;
      }
      if (!isObj(it)) bad("menu items as { id, label }");
      const hint = typeof it.hint === "string" ? Array.from(oneLine(it.hint)).slice(0, 40).join("").trim() : "";
      out.push({
        id: text(it.id, "a menu item id"),
        label: text(it.label, "a menu item label"),
        ...(it.danger === true ? { danger: true } : {}),
        ...(it.disabled === true ? { disabled: true } : {}),
        ...(typeof it.checked === "boolean" ? { checked: it.checked } : {}),
        ...(hint ? { hint } : {}),
      });
    }
    if (out[out.length - 1] === "-") out.pop();
    return out.length ? out : bad("a menu with an item to choose");
  };
  const under = (a) => (a instanceof Elem ? a : isObj(a) && [a.x, a.y, a.w, a.h].every(Number.isFinite) ? { x: a.x, y: a.y, w: Math.max(0, a.w), h: Math.max(0, a.h) } : null);
  return async (given) => {
    const other = isObj(given) ? Object.keys(given).find((k) => k !== "items" && k !== "anchor") : undefined;
    if (other !== undefined) bad(`{ items } with only \`items\`, \`anchor\` (not \`${other}\`)`);
    const list = isObj(given) ? given.items : given;
    const items = lines(Array.isArray(list) && list.length > 0 && list.length <= 40 ? list : bad("a list of 1 to 40 menu items"));
    const anchor = isObj(given) ? under(given.anchor) : null;
    ui.menus.push({ items, anchor });
    const id = (await choose?.(items, anchor)) ?? null;
    return items.some((i) => i !== "-" && i.id === id && !i.disabled) ? id : null;
  };
}

/**
 * Runs a stock View's `index.html` with `pill` (the test's stub) at a frame `width`. Answers its document, its window,
 * the clock, and `ui` (what the kit stand-ins were asked). The bundle's `<style>` is skipped; its one `<script>` runs.
 */
export async function runBundle(html, pill, { width = 1440, clock = handClock(), narrow = false } = {}) {
  const doc = new Document();
  const markup = html.replace(/<style>[\s\S]*?<\/style>/g, "").replace(/<script>[\s\S]*?<\/script>/g, "");
  parseInto(doc, doc.body, markup);
  const script = /<script>([\s\S]*?)<\/script>/.exec(html)?.[1] ?? "";
  const ui = { splitPanes: [], filterBars: [], diffs: [], timelines: [], groupedLists: [], tabs: [], splitButtons: [], checksLedgers: [], agentActivities: [], patchViewers: [], menus: [] };
  const kit = {
    filterBar(el, o) {
      const h = { opts: o, update(n) { Object.assign(h.opts, n); }, focus() {}, destroy() {} };
      ui.filterBars.push(h);
      return h;
    },
    splitPane(el, o) {
      // Narrow: stacked, as the kit marks it.
      if (narrow) el.setAttribute("data-stack", "");
      const h = { opts: o, shown: o.show || "list", show(w) { h.shown = w; el.setAttribute("data-show", w); }, update() {}, focus() {}, destroy() {} };
      ui.splitPanes.push(h);
      return h;
    },
    diffViewer(el, o) {
      ui.diffs.push(o);
      return { update() {}, destroy() {} };
    },
    timeline(el, o) {
      ui.timelines.push(o);
      return { update() {}, destroy() {} };
    },
    ...kit3StandIns(ui, clock),
  };
  const win = new Node(null);
  Object.assign(win, {
    document: doc,
    innerWidth: width,
    innerHeight: 900,
    pill: { ...pill, menu: menuStandIn(ui, pill.menu), ui: { ...kit, ...(pill.ui ?? {}) } },
    setTimeout: (fn, ms) => clock.set(fn, ms),
    clearTimeout: (id) => clock.clear(id),
    CSS: { escape: (s) => String(s).replace(/["\\]/g, "\\$&") },
    TextEncoder,
    crypto: { getRandomValues: (b) => (b.fill(7), b) },
    Date: dateAt(() => clock.now()),
    Promise,
    JSON,
    Math,
    Array,
    Object,
    String,
    Number,
    Uint8Array,
    console,
  });
  win.window = win;
  win.addEventListener = Node.prototype.addEventListener.bind(win);
  doc.defaultView = win;
  vm.createContext(win);
  vm.runInContext(script, win, { filename: "index.html" });
  await settle();
  return { doc, win, clock, ui, text: () => doc.body.textContent };
}
