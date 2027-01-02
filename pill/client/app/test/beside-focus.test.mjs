// The focus of a file beside a thread (thread/besideFocus.ts), on a small stand-in page: what counts as its opener, whose
// opener a second file keeps, where the focus goes once the file is gone, and what is inert behind it. The app itself is
// `composer-short-room-browser.test.mjs` (from a queued message, on a phone) and `beside-file-focus-browser.test.mjs`.

import { beforeEach, describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { load } from "./ts.mjs";

const fits = (el, one) => one.trim().split(/(?=[.[#])/).every((p) => (p[0] === "." ? el.classes.includes(p.slice(1)) : p[0] === "[" ? el.attrs.has(p.slice(1, -1).split("=")[0]) : el.tag === p));
class El {
  constructor(cls = "", { tag = "div", drawn = true, editable = false } = {}) {
    Object.assign(this, { tag, classes: cls.split(" ").filter(Boolean), attrs: new Map(), kids: [], up: null, drawn, isContentEditable: editable, ownerDocument: page });
    this.classList = { contains: (c) => this.classes.includes(c) };
    if (editable) this.attrs.set("contenteditable", "true");
  }
  get children() {
    return this.kids;
  }
  get parentElement() {
    return this.up;
  }
  get isConnected() {
    return this === page.body || !!this.up?.isConnected;
  }
  append(...els) {
    for (const e of els) (e.up = this), this.kids.push(e);
    return this;
  }
  remove() {
    if (this.contains(page.activeElement)) page.activeElement = page.body;
    this.up.kids = this.up.kids.filter((e) => e !== this);
    this.up = null;
  }
  contains(o) {
    return !!o && (o === this || this.contains(o.up));
  }
  matches(sel) {
    return sel.split(",").some((s) => fits(this, s));
  }
  closest(sel) {
    return this.matches(sel) ? this : (this.up?.closest(sel) ?? null);
  }
  /** One simple selector, `:scope > x`, or `.a x`. */
  querySelector(sel) {
    if (sel.startsWith(":scope > ")) return this.kids.find((e) => fits(e, sel.slice(9))) ?? null;
    const all = (e) => e.kids.flatMap((k) => [k, ...all(k)]);
    return all(this).find((e) => sel.split(",").some((s) => { const [own, ...over] = s.trim().split(" ").reverse(); return fits(e, own) && over.every((o) => e.up?.closest(o)); })) ?? null;
  }
  getClientRects() {
    return this.drawn ? [1] : [];
  }
  hasAttribute(k) {
    return this.attrs.has(k);
  }
  setAttribute(k, v) {
    this.attrs.set(k, v);
  }
  getAttribute(k) {
    return this.attrs.get(k) ?? null;
  }
  removeAttribute(k) {
    this.attrs.delete(k);
  }
  addEventListener() {}
  removeEventListener() {}
  focus() {
    if (this.isConnected && !this.closest("[inert]")) page.activeElement = this;
  }
}
const heard = {};
const page = { getSelection: () => null, addEventListener: (type, fn) => (heard[type] = fn) };
globalThis.Element = El;
page.body = new El("body");
page.activeElement = page.body;
globalThis.document = page;
// `touch`: a finger's first; `trackpad`: one that hovers beside it, as a tablet's.
let touch = false, trackpad = false;
globalThis.matchMedia = (q) => ({ matches: q.includes("coarse") ? touch : !touch || trackpad });
let changed = null;
globalThis.MutationObserver = class {
  constructor(fn) {
    this.fn = fn;
  }
  observe() {
    changed = this.fn;
  }
  disconnect() {
    changed = null;
  }
};
const F = await load("thread/besideFocus");
// The shared surface's boxes by the names the app draws them with.
const { SHARED_BOX, HOST_SLOT } = await load("deliverables/sharedNames");

/** A press as Safari has it: the button is clicked, and the focus goes to the page (or stays where `leaves` says). */
const press = (el, leaves = page.body) => {
  heard.pointerdown({ type: "pointerdown", target: el });
  page.activeElement = leaves;
  heard.click({ type: "click", target: el });
};
const key = (el) => heard.keydown({ type: "keydown", target: el });

let pane, msgs, chip, foot, queued, head, row, comp, words, box;
beforeEach(() => {
  for (const k of [...page.body.kids]) k.remove();
  touch = trackpad = false;
  page.activeElement = page.body;
  key(page.body);
  pane = new El("th pane");
  msgs = new El("msgs");
  chip = new El("ech", { tag: "button" });
  foot = new El("th-foot");
  queued = new El("th-qnext");
  head = new El("th-qnext-h", { tag: "button" });
  row = new El("ech", { tag: "button" });
  words = new El("rte", { editable: true });
  // Its composer, which says of its box what the app's does (Composer.tsx's `markAutoFocused`).
  comp = new El("comp", { tag: "form" });
  F.marksUntouched(comp, () => comp.setAttribute("data-autofocused", ""));
  page.body.append(pane.append(msgs.append(chip), foot.append(queued.append(head, row)), new El("cmp").append(comp.append(words))));
});
/** A file put in the pane as FileFrame does (over it unless `beside`; `empty`: a thread with nothing in it); its way out, as any close: off the page, then what follows. */
function open({ beside = false, empty = false } = {}) {
  const at = F.openerNow();
  const mine = (box = new El("dlp"));
  mine.append(new El("dlv-close", { tag: "button" }));
  pane.append(mine);
  F.keepOpener(pane, at);
  let undo = null;
  if (!beside) F.focusInto(mine), (undo = F.coverPane(mine));
  return () => (undo?.(), mine.remove(), () => F.besideGone(pane, !beside && empty));
}
const close = (gone) => gone()();
const inert = () => pane.kids.filter((e) => e.hasAttribute("inert")).map((e) => e.classes[0]);

/** The shared surface moved into `to`, as `moveBefore` has it: the focus in it stays. */
const move = (shared, to) => {
  const on = page.activeElement;
  shared.remove();
  to.append(shared);
  page.activeElement = on;
};

test("the shared surface's boxes: drawn and laid out by the names they are looked for by", () => {
  const read = (path) => readFileSync(new URL(`../src/${path}`, import.meta.url), "utf8");
  const css = read("deliverables/sharedSurface.css");
  assert.ok(css.includes(`.${HOST_SLOT},.${SHARED_BOX}{display:contents}`), "the stylesheet's");
  assert.ok(css.includes(`.dlv-page>.${HOST_SLOT}>.${SHARED_BOX}>.dlv{`), "the page's rule");
  const surface = read("deliverables/sharedSurface.tsx");
  for (const name of ["SHARED_BOX", "HOST_SLOT"]) assert.ok(surface.includes(`<div class={${name}} `), `${name}, as it is drawn`);
});

describe("over the pane", () => {
  test("the focus is in the file, the rest of the pane inert, what is drawn there meanwhile too; closed, all is back", () => {
    chip.focus();
    const gone = open();
    assert.equal(page.activeElement, box);
    assert.deepEqual(inert(), ["msgs", "th-foot", "cmp"]);
    pane.append(new El("lnp-scrim dlp-scrim"), new El("offline"));
    changed();
    assert.deepEqual(inert(), ["msgs", "th-foot", "cmp", "offline"], "never its own scrim");
    close(gone);
    assert.deepEqual([page.activeElement, inert(), changed], [chip, [], null]);
  });
  test("the focus is left where the file put it", () => {
    const at = (box = new El("dlp")).append(new El("dlv-title")).kids[0];
    pane.append(box);
    at.focus();
    F.focusInto(box);
    assert.equal(page.activeElement, at);
  });
  test("a file on its way in with the focus in it keeps it: never taken before its slot has it, and taken after only if the move dropped it", async () => {
    for (const [then, to, why] of [
      [(slot, shared) => slot.append(shared), "typing", "moved as it is (moveBefore)"],
      [(slot, shared) => (slot.append(shared), (page.activeElement = page.body)), "dlp", "the focus dropped by the move"],
      [() => {}, "dlp", "never claimed"],
    ]) {
      const park = new El("dlv-park"), shared = new El(SHARED_BOX), typing = new El("typing", { tag: "textarea" }), slot = new El(HOST_SLOT);
      page.body.append(park.append(shared.append(typing)));
      typing.focus();
      pane.append((box = new El("dlp")).append(slot));
      F.focusInto(box);
      assert.equal(page.activeElement, typing, `${why}: not yet`);
      park.kids = [];
      then(slot, shared);
      await null;
      assert.equal(page.activeElement.classes[0], to, why);
      box.remove();
      park.remove();
    }
  });
  test("the focus in a file shown elsewhere, this frame with no slot for it: taken at once; gone before the file is in, nothing", async () => {
    const shared = new El(SHARED_BOX), typing = new El("typing", { tag: "textarea" });
    page.body.append(shared.append(typing));
    typing.focus();
    pane.append((box = new El("dlp")));
    F.focusInto(box);
    assert.equal(page.activeElement, box);
    typing.focus();
    F.focusInto(box.append(new El(HOST_SLOT)));
    box.remove();
    await null;
    assert.equal(page.activeElement, typing);
  });
  test("a second file opened with the focus in a control of the first: left there until its slot has the surface, then the second's", async () => {
    for (const [then, why] of [
      [(shared, slot, x) => (move(shared, slot), x.remove()), "the surface moved in, the first file's control gone from it"],
      [(shared, slot) => (shared.remove(), slot.append(shared)), "moved without moveBefore: the focus dropped"],
      [(shared, slot, x) => { const park = new El("dlv-park"); page.body.append(park); move(shared, park); park.setAttribute("inert", ""); page.activeElement = x; }, "parked, the focus still in it"],
    ]) {
      chip.focus();
      const a = open();
      const shared = new El(SHARED_BOX), x = new El("dlv-close", { tag: "button" }), from = new El(HOST_SLOT), slot = new El(HOST_SLOT);
      box.append(from.append(shared.append(x)));
      x.focus();
      const at = F.openerNow();
      assert.equal(at, null, `${why}: no opener`);
      const first = box;
      pane.append((box = new El("dlp")).append(slot));
      F.keepOpener(pane, at);
      F.focusInto(box);
      const undo = F.coverPane(box);
      assert.equal(page.activeElement, x, `${why}: not yet`);
      then(shared, slot, x);
      const after = a();
      assert.equal(first.isConnected, false);
      await null;
      after();
      assert.equal(page.activeElement, box, why);
      undo();
      box.remove();
      F.besideGone(pane);
      assert.equal(page.activeElement, chip, `${why}: closed onto what opened the first`);
    }
  });
  test("turned from beside the pane: a focus lost or in the pane comes along, one the reader has elsewhere stays there", () => {
    const side = new El("sp-div");
    page.body.append(side);
    pane.append((box = new El("dlp")));
    for (const [at, to] of [[side, side], [words, box], [page.body, box]]) {
      page.activeElement = at;
      F.focusInto(box, true);
      assert.equal(page.activeElement, to, at.classes[0]);
    }
    side.focus();
    F.focusInto(box);
    assert.equal(page.activeElement, box, "opened over the pane, it is the reader's place wherever they were");
  });
  test("what another panel holds inert, or was inert before, stays so", () => {
    chip.setAttribute("inert", "");
    foot.setAttribute("inert", "");
    const lineage = new El("lnp");
    pane.append(lineage);
    const first = F.coverPane(lineage);
    lineage.remove();
    pane.append((box = new El("dlp")));
    const second = F.coverPane(box);
    first();
    assert.deepEqual(inert(), ["msgs", "th-foot", "cmp"], "the lineage stepping aside frees nothing the file holds");
    second();
    assert.deepEqual(inert(), ["th-foot"], "inert of its own");
  });
  test("the thread's words are under the file only while it is over the pane: not under the lineage, nor inert of their own", () => {
    assert.equal(F.underFile(words), false, "no file");
    chip.focus();
    const beside = open({ beside: true });
    assert.equal(F.underFile(words), false, "beside the pane");
    close(beside);
    const over = open();
    assert.equal(F.underFile(words), true, "over it");
    assert.equal(F.underFile(box.kids[0]), false, "the file's own");
    close(over);
    assert.equal(F.underFile(words), false, "closed");
    const lineage = new El("lnp");
    pane.append(lineage);
    const undo = F.coverPane(lineage);
    assert.equal(F.underFile(words), false, "under the lineage");
    undo();
    words.setAttribute("inert", "");
    assert.equal(F.underFile(words), false, "inert of its own");
  });
});

describe("back to what opened it", () => {
  test("a second file in its place keeps the first one's opener, and its going gives nothing back behind the second", () => {
    chip.focus();
    const a = open();
    box.kids[0].focus();
    const at = F.openerNow();
    assert.equal(at, null, "a control of the file before is no opener");
    const after = a();
    const b = open();
    after();
    assert.equal(page.activeElement, box, "the second file has it");
    close(b);
    assert.equal(page.activeElement, chip);
  });
  test("beside the pane, a second file pressed in the thread closes onto what was pressed", () => {
    chip.focus();
    const a = open({ beside: true });
    row.focus();
    const after = a();
    const b = open({ beside: true });
    after();
    box.kids[0].focus();
    close(b);
    assert.equal(page.activeElement, row);
  });
  test("beside the pane nothing is taken, and the focus put elsewhere since stays there", () => {
    chip.focus();
    const gone = open({ beside: true });
    assert.deepEqual([page.activeElement, inert()], [chip, []]);
    words.focus();
    close(gone);
    assert.equal(page.activeElement, words);
  });
  test("the queued row gone or folded: its line; the line gone too: the message box, but never where that raises the keys", () => {
    row.focus();
    let gone = open();
    row.remove();
    close(gone);
    assert.equal(page.activeElement, head);
    queued.append(row);
    row.focus();
    gone = open();
    row.drawn = false;
    close(gone);
    assert.equal(page.activeElement, head, "not drawn");
    for (const finger of [false, true]) {
      touch = finger;
      head.focus();
      gone = open();
      queued.remove();
      close(gone);
      assert.equal(page.activeElement, finger ? page.body : words, finger ? "a finger's screen" : "a desktop");
      foot.append(queued);
    }
  });
  test("a row elsewhere gone never lands on a foot line", () => {
    chip.focus();
    const gone = open();
    chip.remove();
    close(gone);
    assert.equal(page.activeElement, words);
  });
  test("opened from the words with a finger: they are left alone, and nothing else is focused for them", () => {
    touch = true;
    words.focus();
    close(open());
    assert.equal(page.activeElement, page.body);
  });
  test("the pane out of sight or gone: nothing; back on screen, the file drawn again closes onto its first opener", () => {
    chip.focus();
    const a = open();
    pane.setAttribute("data-parked", "");
    close(a);
    assert.equal(page.activeElement, page.body);
    const side = new El("row", { tag: "a" });
    page.body.append(side);
    side.focus();
    pane.removeAttribute("data-parked");
    close(open());
    assert.equal(page.activeElement, chip);
    const b = open();
    pane.remove();
    close(b);
    assert.equal(page.activeElement, page.body);
  });
  /** The file back from Expanded at its own address, the focus put in it there by `by`: `claimed`, its slot has the surface before the frame keeps its opener (in the app, after). */
  const back = (by, claimed = false) => {
    const full = new El("dlv-page"), shared = new El(SHARED_BOX), x = new El("dlv-beside", { tag: "button" }), slot = new El(HOST_SLOT);
    page.body.append(full.append(shared.append(x)));
    by(x);
    const at = F.openerNow();
    pane.removeAttribute("data-parked");
    pane.append((box = new El("dlp")).append(slot));
    if (!claimed) F.keepOpener(pane, at);
    move(shared, slot);
    full.remove();
    if (claimed) F.keepOpener(pane, at);
    const mine = box;
    return () => (mine.remove(), () => F.besideGone(pane));
  };
  const INTO = [[(x) => x.focus(), "focused"], [(x) => press(x), "pressed (Safari)"]];
  test("back from Expanded at its own address with the focus in the file: closed, on what opened it first, never on the file's own control", () => {
    for (const [by, why] of INTO) for (const claimed of [false, true]) {
      chip.focus();
      const gone = open();
      pane.setAttribute("data-parked", "");
      close(gone);
      const shut = back(by, claimed);
      box.kids[0].kids[0].kids[0].focus();
      close(shut);
      assert.equal(page.activeElement, chip, `${why}, claimed first: ${claimed}`);
    }
  });
  test("first drawn as it comes back from Expanded, nothing known to have opened it: closed, the message box; an opener pressed since, in the pane or out of it, is one", () => {
    const side = new El("row", { tag: "a" });
    page.body.append(side);
    for (const [by, why] of INTO) {
      let shut = back(by);
      box.kids[0].kids[0].kids[0].focus();
      close(shut);
      assert.equal(page.activeElement, words, why);
      for (const el of [side, chip]) {
        shut = back(by);
        key(page.body);
        el.focus();
        const after = shut();
        const b = open({ beside: true });
        after();
        box.kids[0].focus();
        close(b);
        assert.equal(page.activeElement, el, `${why}: ${el.classes[0]}`);
      }
    }
  });
  test("nothing known to have opened it, over an empty thread: closed, the message box; never where that raises the keys, nor from where the reader is", () => {
    for (const finger of [false, true]) {
      touch = finger;
      page.activeElement = page.body;
      assert.equal(F.openerNow(), null);
      const gone = open({ empty: true });
      box.kids[0].focus();
      close(gone);
      assert.equal(page.activeElement, finger ? page.body : words, finger ? "a finger's screen" : "a desktop");
    }
    touch = false;
    page.activeElement = page.body;
    const gone = open({ empty: true });
    const side = new El("row", { tag: "a" });
    page.body.append(side);
    side.focus();
    close(gone);
    assert.equal(page.activeElement, side, "the reader elsewhere");
  });
  test("nothing known to have opened it, beside the pane or over a thread with words in it: on nothing, as it was opened", () => {
    for (const how of [{ beside: true, empty: true }, { beside: true }, {}]) {
      page.activeElement = page.body;
      const gone = open(how);
      box.kids[0].focus();
      close(gone);
      assert.equal(page.activeElement, page.body, JSON.stringify(how));
    }
  });
  test("over an empty thread, what opened it is known: closed, on that", () => {
    chip.focus();
    close(open({ empty: true }));
    assert.equal(page.activeElement, chip);
  });
  test("nothing known to have opened it over an empty thread, and another file in its place, the pane out of sight or the message box not drawn: nothing", () => {
    const a = open({ empty: true });
    const after = a();
    const b = open({ empty: true });
    after();
    assert.equal(page.activeElement, box, "the second file has it");
    pane.setAttribute("data-parked", "");
    close(b);
    assert.equal(page.activeElement, page.body, "out of sight");
    pane.removeAttribute("data-parked");
    words.drawn = false;
    close(open({ empty: true }));
    assert.equal(page.activeElement, page.body, "no message box drawn");
  });
  test("the frame says so of an empty thread it lies over, as it last stood", () => {
    const read = (path) => readFileSync(new URL(`../src/${path}`, import.meta.url), "utf8");
    const frame = read("thread/ThreadLayout.tsx");
    assert.match(frame, /\(\) => covering\(\) && props\.empty,\s*\(on\) => void \(overEmpty = on\)/);
    assert.match(frame, /queueMicrotask\(\(\) => besideGone\(pane, overEmpty\)\)/);
    assert.match(read("thread/Thread.tsx"), /<FileFrame [^>]*empty=\{fresh\(\)\}/);
  });
  test("the file's own control, still on the page elsewhere as the file closes, is never focused for it", () => {
    const shut = back((x) => x.focus());
    const shared = box.kids[0].kids[0], full = new El("dlv-page");
    page.body.append(full);
    move(shared, full);
    page.activeElement = page.body;
    close(shut);
    assert.equal(page.activeElement, words);
  });
  test("a file's surface parked with the focus still in it, inert, is no reader's place", () => {
    chip.focus();
    const gone = open();
    const park = new El("dlv-park"), x = new El("dlv-close");
    page.body.append(park.append(x));
    x.focus();
    park.setAttribute("inert", "");
    close(gone);
    assert.equal(page.activeElement, chip);
  });
});

describe("the message box given the focus for want of an opener is no one's typing (`data-autofocused`)", () => {
  const marked = () => comp.hasAttribute("data-autofocused");
  const nobody = () => ((page.activeElement = page.body), open({ empty: true }));
  const rowGone = () => {
    chip.focus();
    const gone = open();
    chip.remove();
    return gone;
  };
  const inFile = () => {
    const full = new El("dlv-page"), shared = new El(SHARED_BOX), x = new El("dlv-beside", { tag: "button" }), slot = new El(HOST_SLOT);
    page.body.append(full.append(shared.append(x)));
    x.focus();
    const at = F.openerNow();
    assert.equal(at.inFile, true);
    pane.append((box = new El("dlp")).append(slot));
    F.keepOpener(pane, at);
    move(shared, slot);
    full.remove();
    const mine = box;
    return () => (mine.remove(), () => F.besideGone(pane));
  };
  const WAYS = [[nobody, "nothing known to have opened it, over an empty thread"], [rowGone, "its opener gone"], [inFile, "opened from a control of the file itself"]];
  for (const [way, why] of WAYS) {
    test(`${why}, on a desktop: focused and marked, once the file is gone`, () => {
      const gone = way();
      assert.equal(marked(), false, "not while the file is there");
      close(gone);
      assert.deepEqual([page.activeElement, marked()], [words, true]);
    });
    test(`${why}, on a finger's screen: neither focused nor marked`, () => {
      touch = true;
      close(way());
      assert.deepEqual([page.activeElement, marked()], [page.body, false]);
    });
    test(`${why}, on a tablet with a trackpad: a frame on, focused with no software keyboard, and marked only then; not if the focus went elsewhere meanwhile`, () => {
      const had = { window: globalThis.window, requestAnimationFrame: globalThis.requestAnimationFrame };
      let frame = null;
      Object.assign(globalThis, { window: { addEventListener() {}, removeEventListener() {} }, requestAnimationFrame: (fn) => (frame = fn) });
      try {
        touch = trackpad = true;
        close(way());
        assert.deepEqual([page.activeElement, marked()], [page.body, false], "within the press");
        const late = frame;
        head.focus();
        late();
        assert.deepEqual([page.activeElement, marked()], [head, false], "the reader elsewhere by then");
        page.activeElement = page.body;
        late();
        assert.deepEqual([page.activeElement, marked(), words.getAttribute("inputmode")], [words, true, "none"]);
      } finally {
        Object.assign(globalThis, had);
      }
    });
  }
  test("the words it was opened from, a row or its line given the focus back: nothing marked", () => {
    for (const el of [words, chip]) {
      el.focus();
      close(open());
      assert.deepEqual([page.activeElement, marked()], [el, false]);
    }
    row.focus();
    const gone = open();
    row.remove();
    close(gone);
    assert.deepEqual([page.activeElement, marked()], [head, false]);
  });
  test("the focus refused as it is given: not marked", () => {
    words.focus = () => {};
    close(nobody());
    assert.deepEqual([page.activeElement, marked()], [page.body, false]);
  });
});

describe("a press that focuses no button (Safari)", () => {
  test("closed, the focus is on the button pressed; its row gone, on its line", () => {
    const icon = new El("ic");
    chip.append(icon);
    press(icon);
    close(open());
    assert.equal(page.activeElement, chip);
    press(row);
    const gone = open();
    row.remove();
    close(gone);
    assert.equal(page.activeElement, head);
  });
  test("the focus left on a part round the button, or in words a finger could not go back to: the button still", () => {
    press(chip, msgs);
    close(open());
    assert.equal(page.activeElement, chip);
    touch = true;
    press(chip, words);
    close(open());
    assert.equal(page.activeElement, chip);
    touch = false;
    press(chip, words);
    close(open());
    assert.equal(page.activeElement, words, "a desktop's words have their focus back");
  });
  test("what has the focus is what opened it, whatever was pressed before", () => {
    press(chip);
    head.focus();
    assert.equal(F.openerNow().spot.el, head);
  });
  test("from a menu or a sheet the button opened: that button", () => {
    const menu = new El("menu"), item = new El("mi", { tag: "button" });
    menu.setAttribute("role", "menu");
    page.body.append(menu.append(item));
    press(chip);
    key(item);
    press(item);
    menu.remove();
    close(open());
    assert.equal(page.activeElement, chip);
  });
  test("only the last thing done: a press elsewhere, a key, a control of the file, and it is no opener; nor one gone or out of sight", () => {
    for (const [then, why] of [[() => press(msgs), "the words pressed"], [() => key(page.body), "a key"]]) {
      press(chip);
      then();
      assert.equal(F.openerNow(), null, why);
    }
    press(chip);
    const gone = open();
    press(box.kids[0]);
    assert.equal(F.openerNow(), null, "the file's own");
    close(gone);
    press(chip);
    pane.setAttribute("data-parked", "");
    assert.equal(F.openerNow(), null, "out of sight");
    pane.removeAttribute("data-parked");
    chip.remove();
    assert.equal(F.openerNow(), null, "gone");
  });
});

describe("closed while the pane is out of sight", () => {
  test("a later file opened with nothing focused never closes onto what opened the first", () => {
    chip.focus();
    const gone = open();
    pane.setAttribute("data-parked", "");
    close(gone);
    F.dropOpener(pane);
    pane.removeAttribute("data-parked");
    page.activeElement = page.body;
    close(open());
    assert.equal(page.activeElement, page.body);
  });
});
