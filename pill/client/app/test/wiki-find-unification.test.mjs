// Find in a doc, one way everywhere (Wave N9a): the platform's key and which screen takes it (kit/findInDoc.ts), Find's
// one tint (unified.css `--u-find-*`) in a thread, a file and a Wiki doc, the Wiki's own scoped Find (WikiFindBar.tsx:
// its bar, its 44px targets under a finger, its words free of "page"), the Deliverable surface taking ⌘F from the
// document, and a thread's step painted at once when a throttled paint is pending. The pure parts are compiled and
// run (a small stand-in DOM for the arbitration); the wiring is read from the sources.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { atRuleHolding } from "./css-selectors.mjs";
import { load, loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (f) => asEnglish(readFileSync(resolve(SRC, f), "utf8"));
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "").replace(/\{\/\*[\s\S]*?\*\/\}/g, "");
const noComments = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "");

const [k, model] = await loadMany(["kit/findInDoc", "thread/search/model"]);
const fif = await load("deliverables/findInFile");

/** The declarations of the first rule whose selector list is exactly `sel`. */
function rule(css, sel) {
  const flat = noComments(css);
  const re = new RegExp(`(^|[}\\s])${sel.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\s*\\{([^}]*)\\}`);
  const m = flat.match(re);
  assert.ok(m, `a rule for ${sel}`);
  return m[2];
}

// ------------------------------------------------------------------------------------------------- the key

describe("the platform's Find key (kit/findInDoc.ts)", () => {
  const key = (over) => ({ key: "f", metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...over });
  test("⌘F on a Mac, an iPad or an iPhone; Ctrl+F elsewhere; never with Option/Alt or Shift", () => {
    assert.equal(k.isPlatformFindKey(key({ metaKey: true }), true), true);
    assert.equal(k.isPlatformFindKey(key({ metaKey: true, key: "F" }), true), true);
    assert.equal(k.isPlatformFindKey(key({ ctrlKey: true }), true), false, "a Mac's Ctrl+F stays the field's own key");
    assert.equal(k.isPlatformFindKey(key({ ctrlKey: true }), false), true);
    assert.equal(k.isPlatformFindKey(key({ metaKey: true }), false), false, "Windows' ⊞F is not Find");
    assert.equal(k.isPlatformFindKey(key({ metaKey: true, ctrlKey: true }), true), false);
    assert.equal(k.isPlatformFindKey(key({ metaKey: true, altKey: true }), true), false);
    assert.equal(k.isPlatformFindKey(key({ metaKey: true, shiftKey: true }), true), false);
    assert.equal(k.isPlatformFindKey(key({ ctrlKey: true, shiftKey: true }), false), false);
    assert.equal(k.isPlatformFindKey(key({ metaKey: true, key: "g" }), true), false);
    assert.equal(k.findKeyLabel(true), "⌘F");
    assert.equal(k.findKeyLabel(false), "Ctrl+F");
  });
  test("onMac reads the device at each call: a Mac, an iPad (Safari says Macintosh), an iPhone; not Windows", () => {
    const was = Object.getOwnPropertyDescriptor(globalThis, "navigator");
    const as = (userAgent) => {
      Object.defineProperty(globalThis, "navigator", { value: { userAgent }, configurable: true });
      return [k.onMac(), model.onMac()];
    };
    try {
      assert.deepEqual(as("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Version/18.0 Safari/605.1.15"), [true, true]);
      assert.deepEqual(as("Mozilla/5.0 (iPad; CPU OS 18_0 like Mac OS X) AppleWebKit/605.1.15"), [true, true]);
      assert.deepEqual(as("Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15"), [true, true]);
      assert.deepEqual(as("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/140.0 Safari/537.36"), [false, false]);
    } finally {
      if (was) Object.defineProperty(globalThis, "navigator", was);
      else delete globalThis.navigator;
    }
  });
  test("a thread's Find delegates to the one key: the same answers for every press", () => {
    const presses = [{ metaKey: true }, { ctrlKey: true }, { metaKey: true, shiftKey: true }, { ctrlKey: true, altKey: true }, { metaKey: true, key: "x" }, {}];
    for (const mac of [true, false]) for (const p of presses) assert.equal(model.isFindKey(key(p), mac), k.isPlatformFindKey(key(p), mac), `${JSON.stringify(p)} mac=${mac}`);
    assert.equal(model.findKeyLabel(true), "⌘F");
    const src = code(read("thread/search/model.ts"));
    assert.match(src, /from "\.\.\/\.\.\/kit\/findInDoc"/);
    assert.doesNotMatch(src, /deliverables\/findInFile/, "the thread's key no longer borrows the file's");
  });
  test("the file's own isFindKey stays exported, unchanged (deliverables-uux-wiring)", () => {
    assert.equal(typeof fif.isFindKey, "function");
    assert.equal(fif.isFindKey(key({ metaKey: true })), true);
    assert.equal(fif.isFindKey(key({ ctrlKey: true })), true);
    assert.equal(fif.isFindKey(key({})), false);
  });
});

describe("the count and the step every Find bar reads alike", () => {
  test("formatFindCount: nothing typed, none, i / N, past the cap", () => {
    assert.equal(k.formatFindCount(0, 0, ""), "");
    assert.equal(k.formatFindCount(0, 5, "   "), "");
    assert.equal(k.formatFindCount(0, 0, "x"), "0 / 0");
    assert.equal(k.formatFindCount(2, 18, "x"), "3 / 18");
    assert.equal(k.formatFindCount(0, 1, "x"), "1 / 1");
    assert.equal(k.formatFindCount(40, 18, "x"), "18 / 18", "an index past the end reads the last");
    assert.equal(k.formatFindCount(4, 1000, "x"), "5 / 1000+");
    assert.equal(k.formatFindCount(4, 1500, "x"), "5 / 1000+");
    assert.equal(k.formatFindCount(4, 60, "x", 50), "5 / 50+");
  });
  test("stepFindIndex: down and up, round both ends; 0 with none", () => {
    assert.equal(k.stepFindIndex(0, 3, 1), 1);
    assert.equal(k.stepFindIndex(2, 3, 1), 0);
    assert.equal(k.stepFindIndex(0, 3, -1), 2);
    assert.equal(k.stepFindIndex(1, 3, -1), 0);
    assert.equal(k.stepFindIndex(5, 0, 1), 0);
    assert.equal(k.stepFindIndex(0, 1, -1), 0);
  });
});

// ------------------------------------------------------------------------------------------------- which screen takes it

/** A stand-in DOM: elements with attributes, classes, a parent, and the few selectors the arbitration asks. */
class El {
  constructor(attrs = {}, kids = []) {
    this.attrs = { ...attrs };
    this.children = [];
    this.parentElement = null;
    this.shown = true;
    this.doc = null;
    for (const c of kids) this.append(c);
  }
  append(c) {
    c.parentElement = this;
    this.children.push(c);
    return c;
  }
  get ownerDocument() {
    let n = this;
    while (n.parentElement) n = n.parentElement;
    return n.doc;
  }
  get isConnected() {
    return !!this.ownerDocument;
  }
  get offsetParent() {
    for (let n = this; n; n = n.parentElement) if (!n.shown) return null;
    return this.parentElement ?? {};
  }
  get dataset() {
    const out = {};
    for (const [a, v] of Object.entries(this.attrs)) if (a.startsWith("data-")) out[a.slice(5).replace(/-([a-z])/g, (_, c) => c.toUpperCase())] = v;
    return out;
  }
  hasAttribute(a) {
    return a in this.attrs;
  }
  getAttribute(a) {
    return this.attrs[a] ?? null;
  }
  matches(sel) {
    return sel.split(",").some((one) => {
      const s = one.trim();
      if (s.startsWith(".")) return (this.attrs.class ?? "").split(/\s+/).includes(s.slice(1));
      const m = s.match(/^\[([\w-]+)(?:="([^"]*)")?\]$/);
      if (!m) throw new Error(`selector not in the stand-in: ${s}`);
      return m[2] === undefined ? m[1] in this.attrs : this.attrs[m[1]] === m[2];
    });
  }
  closest(sel) {
    for (let n = this; n; n = n.parentElement) if (n.matches(sel)) return n;
    return null;
  }
  querySelector(sel) {
    for (const e of this.walk()) if (e.matches(sel)) return e;
    return null;
  }
  *walk() {
    for (const c of this.children) {
      yield c;
      yield* c.walk();
    }
  }
}
class Doc {
  constructor(root) {
    this.documentElement = root;
    root.doc = this;
    this.body = root.children[0] ?? root;
  }
  querySelectorAll(sel) {
    return [...this.documentElement.walk()].filter((e) => e.matches(sel));
  }
}

describe("which screen takes ⌘F (ownsFindKey)", () => {
  const was = globalThis.Element;
  const world = () => {
    const field = new El({ class: "in" });
    const wiki = new El({ class: "main wk", "data-find-host": "" }, [field]);
    const sidebarLink = new El({ class: "sb-link" });
    const sidebar = new El({ class: "sb" }, [sidebarLink]);
    const thread = new El({ class: "th", "data-find-host": "" });
    const body = new El({ class: "body" }, [sidebar, wiki, thread]);
    const html = new El({ class: "html" }, [body]);
    const doc = new Doc(html);
    return { doc, body, wiki, field, thread, sidebar, sidebarLink };
  };
  test("the focus in a screen: that one, and no other", () => {
    globalThis.Element = El;
    try {
      const w = world();
      assert.equal(k.ownsFindKey(w.wiki, w.field), true);
      assert.equal(k.ownsFindKey(w.thread, w.field), false);
    } finally {
      globalThis.Element = was;
    }
  });
  test("the focus nowhere (the body, the sidebar): the first screen shown", () => {
    globalThis.Element = El;
    try {
      const w = world();
      assert.equal(k.ownsFindKey(w.wiki, w.body), true);
      assert.equal(k.ownsFindKey(w.thread, w.body), false);
      assert.equal(k.ownsFindKey(w.wiki, w.sidebarLink), true);
      assert.equal(k.ownsFindKey(w.wiki, null), true);
    } finally {
      globalThis.Element = was;
    }
  });
  test("a screen that cannot find now (`data-find-active=\"false\"`, hidden, inert, `active` false) never takes it", () => {
    globalThis.Element = El;
    try {
      let w = world();
      w.wiki.attrs["data-find-active"] = "false";
      assert.equal(k.ownsFindKey(w.wiki, w.field), false);
      assert.equal(k.ownsFindKey(w.thread, w.body), true, "the next shown takes it");
      w = world();
      w.wiki.shown = false;
      assert.equal(k.isActiveFindHost(w.wiki), false);
      assert.equal(k.ownsFindKey(w.thread, w.body), true);
      w = world();
      w.body.attrs.inert = "";
      assert.equal(k.ownsFindKey(w.wiki, w.field), false);
      w = world();
      assert.equal(k.ownsFindKey(w.wiki, w.field, false), false);
      w = world();
      w.wiki.parentElement.children.splice(w.wiki.parentElement.children.indexOf(w.wiki), 1);
      w.wiki.parentElement = null;
      assert.equal(k.ownsFindKey(w.wiki, w.field), false, "a screen gone from the page");
    } finally {
      globalThis.Element = was;
    }
  });
  test("the focus in a screen that cannot find, inside one that can: the outer one", () => {
    globalThis.Element = El;
    try {
      const w = world();
      const input = new El({ class: "x" });
      const file = new El({ class: "dlv", "data-find-host": "", "data-find-active": "false" }, [input]);
      w.thread.append(file);
      assert.equal(k.findKeyOwner(input, w.doc), w.thread);
      file.attrs["data-find-active"] = undefined;
      delete file.attrs["data-find-active"];
      assert.equal(k.findKeyOwner(input, w.doc), file, "the nearest that can");
    } finally {
      globalThis.Element = was;
    }
  });
  test("the focus on a file's frame in the thread: that file, not the thread round it; the thread's own words stay the thread's", () => {
    globalThis.Element = El;
    try {
      const w = world();
      const words = new El({ class: "cmp" });
      const file = new El({ class: "dlv", "data-find-host": "" });
      const frame = new El({ class: "dlp" }, [new El({ class: "dlv-host-slot" }, [file])]);
      w.thread.append(words);
      w.thread.append(frame);
      assert.equal(k.ownsFindKey(file, frame), true);
      assert.equal(k.ownsFindKey(w.thread, frame), false);
      assert.equal(k.ownsFindKey(w.thread, words), true);
      assert.equal(k.ownsFindKey(file, words), false);
      file.attrs["data-find-active"] = "false";
      assert.equal(k.findKeyOwner(frame, w.doc), w.thread, "a file that cannot be searched takes nothing");
    } finally {
      globalThis.Element = was;
    }
  });
  /** A thread with a file beside it (`mode` "beside") or over it, in a split pane where `split` says which. */
  const withFile = (mode, split = null) => {
    const file = new El({ class: "dlv", "data-find-host": "" });
    const thread = new El({ class: "th", "data-find-host": "", ...(split ?? {}) }, [new El({ class: "msgs" }), new El({ class: "dlp", "data-mode": mode }, [new El({ class: "dlv-host-slot" }, [file])])]);
    return { thread, file };
  };
  const pageOf = (...screens) => {
    const link = new El({ class: "sb-link" });
    const body = new El({ class: "body" }, [new El({ class: "sb" }, [link]), ...screens]);
    return { link, body, doc: new Doc(new El({ class: "html" }, [body])) };
  };
  test("the focus nowhere with a file over its thread: the file; beside it, the thread; one that cannot be searched leaves the key to the browser", () => {
    globalThis.Element = El;
    try {
      for (const mode of ["over", "expanded", "beside"]) {
        const { thread, file } = withFile(mode);
        const w = pageOf(thread);
        for (const at of [w.body, w.link, null]) {
          assert.equal(k.findKeyOwner(at, w.doc), mode === "beside" ? thread : file, mode);
          assert.equal(k.ownsFindKey(thread, at), mode === "beside", mode);
        }
        file.attrs["data-find-active"] = "false";
        assert.equal(k.findKeyOwner(w.body, w.doc), mode === "beside" ? thread : null, `${mode}: not searchable`);
      }
    } finally {
      globalThis.Element = was;
    }
  });
  test("two threads side by side, the focus nowhere: the pane the member is in, never the other's file", () => {
    globalThis.Element = El;
    try {
      const idle = { "data-split-role": "primary", "data-find-active": "false" };
      const active = { "data-split-role": "secondary", "data-split-active": "" };
      const left = withFile("over", idle);
      const right = new El({ class: "th", "data-find-host": "", ...active });
      let w = pageOf(left.thread, right);
      assert.equal(k.findKeyOwner(w.body, w.doc), right, "the other pane's file is over its own thread alone");
      const here = withFile("over", active);
      w = pageOf(new El({ class: "th", "data-find-host": "", ...idle }), here.thread);
      assert.equal(k.findKeyOwner(w.link, w.doc), here.file);
      const other = withFile("over", idle);
      w = pageOf(other.thread, new El({ class: "sp-pick-slot", ...active }));
      assert.equal(k.findKeyOwner(w.body, w.doc), null, "the picker has nothing to find in");
    } finally {
      globalThis.Element = was;
    }
  });
  test("the focus nowhere with a file over the rest (a dialog, an overlay): the topmost over them", () => {
    globalThis.Element = El;
    try {
      const w = world();
      const a = new El({ class: "dlv", "data-find-host": "" });
      const b = new El({ class: "dlv", "data-find-host": "" });
      w.body.append(new El({ class: "dlv-ov" }, [a]));
      w.body.append(new El({ role: "dialog" }, [b]));
      assert.equal(k.ownsFindKey(b, w.body), true);
      assert.equal(k.ownsFindKey(a, w.body), false);
      assert.equal(k.ownsFindKey(w.wiki, w.body), false);
      assert.equal(k.ownsFindKey(w.wiki, w.field), true, "the focus in the Wiki keeps it the Wiki's");
    } finally {
      globalThis.Element = was;
    }
  });
});

// ------------------------------------------------------------------------------------------------- one tint

describe("Find's one tint (unified.css --u-find-*)", () => {
  test("the three tokens, on the root and again on a frame that says its mode", () => {
    const css = noComments(read("design/unified.css"));
    const decl = {
      "--u-find-bg": "color-mix(in srgb, var(--u-text) 20%, transparent)",
      "--u-find-current-bg": "var(--u-text)",
      "--u-find-current-fg": "var(--u-ground)",
    };
    const root = css.slice(css.indexOf(":root {"), css.indexOf("}", css.indexOf(":root {")));
    const pd = css.slice(css.indexOf(".pd[data-mode] {"), css.indexOf("}", css.indexOf(".pd[data-mode] {")));
    for (const [name, value] of Object.entries(decl)) {
      assert.ok(root.includes(`${name}: ${value};`), `:root ${name}`);
      assert.ok(pd.includes(`${name}: ${value};`), `.pd[data-mode] ${name}`);
    }
  });
  test("a thread's matches take the tokens, nothing else", () => {
    const css = noComments(read("thread/search/search.css"));
    assert.match(css, /::highlight\(pill-find\)\{background-color:var\(--u-find-bg\);color:inherit\}/);
    assert.match(css, /::highlight\(pill-find-current\)\{background-color:var\(--u-find-current-bg\);color:var\(--u-find-current-fg\)\}/);
    assert.match(css, /mark\.tf-mk\{[^}]*background:var\(--u-find-bg\)/);
    assert.doesNotMatch(css, /highlight\(pill-find[^)]*\)\{[^}]*color-mix/);
  });
  test("a file's matches take the same tokens, said verbatim in the page's sheet and a shadow root's", () => {
    const css = read("deliverables/deliverables.css");
    const rules = fif.FIND_SHADOW_CSS.match(/::highlight\([^)]+\)\{[^}]+\}/g);
    assert.deepEqual(rules, [
      "::highlight(dlv-find){background-color:var(--u-find-bg)}",
      "::highlight(dlv-find-current){background-color:var(--u-find-current-bg);color:var(--u-find-current-fg)}",
    ]);
    for (const r of rules) assert.ok(css.includes(r), r);
    // Outside a PDF's page (the next test), every rule for a file's matches, whatever part it is held to, takes the tokens alone.
    const drawn = [...noComments(css).matchAll(/([^{}]+)\{([^{}]*)\}/g)].flatMap(([, list, body]) =>
      list.split(/,(?![^(]*\))/).filter((sel) => !/^\s*\.dla-pdf-page(?![\w-])/.test(sel)).flatMap((sel) => [...sel.matchAll(/::highlight\((dlv-find[\w-]*)\)/g)].map(([, name]) => ({ name, sel: sel.trim(), body }))));
    for (const name of ["dlv-find", "dlv-find-current"]) assert.ok(drawn.some((r) => r.name === name), `a rule for ${name} outside a PDF's page`);
    for (const r of drawn) assert.doesNotMatch(r.body, /color-mix/, r.sel);
  });
  test("a PDF's white page: see-through ink in Dark and in Light, its canvas glyphs never covered (P2-2)", () => {
    const css = noComments(read("deliverables/deliverables.css"));
    const tokens = rule(css, ".dla-pdf-page");
    assert.match(tokens, /--u-find-bg:color-mix\(in srgb,var\(--dla-mark,#121311\) 20%,transparent\)/);
    assert.match(tokens, /--u-find-current-bg:color-mix\(in srgb,var\(--dla-mark,#121311\) 45%,transparent\)/);
    assert.match(tokens, /--u-find-current-fg:transparent/);
    // Said on the highlights by name too: a highlight need not take a custom property from a page under the root.
    assert.match(rule(css, ".dla-pdf-page ::highlight(dlv-find)"), /^background-color:color-mix\(in srgb,var\(--dla-mark,#121311\) 20%,transparent\)$/);
    assert.match(rule(css, ".dla-pdf-page ::highlight(dlv-find-current)"), /^background-color:color-mix\(in srgb,var\(--dla-mark,#121311\) 45%,transparent\);color:transparent$/);
    assert.doesNotMatch(css.slice(css.indexOf(".dla-pdf-page{--u-find")), /::highlight\(dlv-find[^)]*\)\{[^}]*var\(--u-(text|ground)\)/, "never the chrome's opaque ink on paper");
    // The page's ink is the PDF marks' own (adapters.css), the same in Dark and in Light.
    assert.match(noComments(read("deliverables/adapters/adapters.css")), /\.dla-pdf-page\{--dla-mark:#121311\}/);
    assert.match(noComments(read("deliverables/adapters/adapters.css")), /\.dla-pdf-page \.textLayer :is\(span,br\)\{color:transparent;/, "the text layer's words are see-through");
  });
  test("the Wiki paints with the thread's engine: its names, its tint", () => {
    const bar = code(read("wiki/WikiFindBar.tsx"));
    assert.match(bar, /import \{ paint, rangesIn, revealRange, unpaint \} from "\.\.\/thread\/search\/highlight";/);
    assert.match(bar, /const key = `wk-\$\{/);
    assert.match(code(read("thread/search/highlight.ts")), /\.sr,\.u-sr,/, "a screen reader's words are never found");
  });
});

// ------------------------------------------------------------------------------------------------- the Wiki

describe("Find in a Wiki doc (Wiki.tsx, WikiFindBar.tsx, wiki.css)", () => {
  const wiki = code(read("wiki/Wiki.tsx"));
  const bar = code(read("wiki/WikiFindBar.tsx"));
  const css = read("wiki/wiki.css");
  test("the Wiki's root is a screen that finds, switched off where there is no doc to read", () => {
    assert.match(wiki, /const canFindInDoc = \(\) => pane\(\) && !making\(\) && !empty\(\) && !unavailable\(\) && mode\(\) !== "edit" && !\(narrow\(\) && pagesOpen\(\)\);/);
    const root = wiki.slice(wiki.indexOf("<div\n      ref={(el) => {\n        wkEl = el;"), wiki.indexOf("<header class=\"wk-bar\">", wiki.indexOf("wkEl = el;")));
    assert.match(root, /class=\{\{ main: true, wk: true,/);
    assert.match(root, /data-find-host=""/);
    assert.match(root, /data-find-active=\{canFindInDoc\(\) \? undefined : "false"\}/);
    assert.match(root, /measure\(el\);/, "the pane is still measured");
  });
  test("⌘F from the document, taken from the browser whenever it is the Wiki's; again focuses and chooses the words", () => {
    assert.match(bar, /document\.addEventListener\("keydown", onKey\)/);
    assert.match(bar, /document\.removeEventListener\("keydown", onKey\)/);
    assert.match(bar, /if \(e\.defaultPrevented \|\| !isPlatformFindKey\(e\)\) return;\s*if \(!ownsFindKey\(host\.root\(\), e\.target, untrack\(host\.can\)\)\) return;\s*e\.preventDefault\(\);\s*show\(\);/);
    assert.match(bar, /input\?\.focus\(\{ preventScroll: true \}\);\s*input\?\.select\(\);/);
  });
  test("the bar's Find icon, beside the doc's tools on a computer and an iPad, and in a phone's pushed doc screen", () => {
    assert.match(bar, /class="wk-ib wk-find-open"/);
    assert.match(bar, /aria-label="Find in doc"/);
    assert.match(bar, /const label = \(\) => `Find in doc \(\$\{findKeyLabel\(\)\}\)`;/);
    assert.match(bar, /aria-pressed=\{props\.find\.open\(\) \? "true" : "false"\}/);
    assert.match(bar, /<Ic i="i-search" class="ic" \/>/);
    const part = wiki.slice(wiki.indexOf("const PagePart = () => ("), wiki.indexOf("const PhoneBar = () => ("));
    assert.equal((part.match(/<Show when=\{canFindInDoc\(\)\}>\s*<WikiFindOpen find=\{find\} \/>\s*<\/Show>/g) ?? []).length, 2, "a doc's and a sub-wiki's");
    assert.doesNotMatch(part, /\{\(p\) =>|\bp\(\)\./, "the page part reads no accessor that may go");
    const phoneBar = wiki.slice(wiki.indexOf("const PhoneBar = () => ("), wiki.indexOf("return (", wiki.indexOf("const PhoneBar = () => (")));
    assert.match(phoneBar, /<Show when=\{!making\(\) && folder\(\) === null\}>\s*<Show when=\{canFindInDoc\(\)\}>\s*<WikiFindOpen find=\{find\} \/>\s*<\/Show>\s*<TocMenu \/>\s*<More \/>/);
  });
  test("the bar docks at the top of the doc's pane, before what is read, and the outline is never searched", () => {
    assert.match(wiki, /class="wk-pane"[\s\S]{0,400}?>\s*<Show when=\{find\.open\(\)\}>\s*<WikiFindBar find=\{find\} \/>\s*<\/Show>\s*<div class="wk-read">/);
    assert.match(wiki, /<nav class="wk-toc" aria-label="On this doc" data-find-skip="">/);
    assert.match(wiki, /<div class="wk-app">\s*<Show when=\{phone\(\) \? !pane\(\) : !narrow\(\)\}>\s*<List \/>\s*<\/Show>\s*<Show when=\{pane\(\)\}>\s*<section/, "the pane stays the app's own child (an iPad's --u-safe-b rule)");
  });
  test("the bar: a search landmark, skipped by Find, no spellcheck, a tabular count, Enter down, Shift+Enter up, Escape back", () => {
    assert.match(bar, /<div class="wk-find-dock" data-find-skip="">/);
    assert.match(bar, /<div class="wk-find u-on-float" role="search" aria-label="Find in doc"/);
    assert.match(bar, /spellcheck="false"/);
    assert.match(bar, /class="wk-find-n num"/);
    assert.match(bar, /if \(e\.key === "Enter"\) \{\s*if \(e\.target !== field\) return;\s*e\.preventDefault\(\);\s*f\.step\(e\.shiftKey \? -1 : 1\);/);
    assert.match(bar, /else if \(e\.key === "Escape"\) \{\s*e\.preventDefault\(\);\s*e\.stopPropagation\(\);\s*f\.close\(\);/);
    assert.match(bar, /announce\(all\.length \? `Match \$\{i \+ 1\} of \$\{all\.length\}` : "No matches"\);/);
    assert.match(bar, /revealRange\(cur, pane, clearTop\(\), CLEAR\)/, "the match brought clear of the bar");
    assert.match(bar, /\(back\?\.isConnected \? back : host\.root\(\)\?\.querySelector<HTMLElement>\("\.wk-find-open"\)\)\?\.focus/, "the focus back where it was");
    assert.match(bar, /new MutationObserver\(\(\) => repaint\(\)\)/);
    assert.match(bar, /close\(false\);/, "another doc, Edit, the list: Find closes");
  });
  test("craft: floats lifted and never bordered, 16px in on a computer, 12px under a finger, 8px on a phone, 44px targets", () => {
    const flat = noComments(css);
    assert.match(rule(flat, ".wk .wk-find-dock"), /position:sticky;top:0;[^}]*height:0;margin-block:-28px 28px;margin-inline:calc\(-1 \* var\(--u-gutter\)\);overflow:visible/);
    assert.match(rule(flat, ".wk.wk-ph .wk-find-dock"), /margin-block:0;margin-inline:-16px/);
    assert.match(rule(flat, ".wk .wk-find-float"), /top:16px;inset-inline-end:16px;width:min\(420px,calc\(100% - 32px\)\)/);
    const find = rule(flat, ".wk .wk-find");
    assert.match(find, /border:0;border-radius:var\(--u-r-panel,12px\);background:var\(--u-surf,var\(--u-control\)\);box-shadow:var\(--u-shadow-float\)/);
    assert.doesNotMatch(find, /border:\s*1px|border-(top|bottom|left|right):/);
    assert.match(rule(flat, ".wk .wk-find .wk-find-n"), /font-variant-numeric:tabular-nums/);
    // Find's own coarse block, by a rule it holds: the sheet may open others of the same query.
    const coarse = atRuleHolding(flat, "@media (pointer:coarse)", ".wk .wk-find-float{").text;
    assert.match(coarse, /\.wk \.wk-find-float\{top:12px;inset-inline-end:12px;width:min\(420px,calc\(100% - 24px\)\)\}/);
    assert.match(coarse, /\.wk \.wk-find \.wk-find-b\{width:44px;height:44px\}/);
    assert.match(coarse, /\.wk \.wk-find \.wk-find-in\{height:44px\}/);
    assert.match(rule(flat, ".wk.wk-ph .wk-find-float"), /top:8px;inset-inline:8px;width:auto/);
    assert.match(rule(flat, ".wk.wk-ph .wk-find .wk-find-b"), /width:44px;height:44px/);
    assert.match(rule(flat, ".wk.wk-ph .wk-find .wk-find-in"), /height:44px/);
    assert.match(rule(flat, ".wk .wk-pane[data-wk-find-open]>.wk-read"), /padding-top:calc\(var\(--wk-find-h,44px\) \+ 12px\)/);
    assert.match(rule(flat, ".wk.wk-ph .wk-pane[data-wk-find-open]>.wk-read"), /padding-top:calc\(var\(--wk-find-h,52px\) \+ 20px\)/);
    // The pane's own padding is as it was (uux-wave6-w1-wiki's exact rules).
    assert.match(rule(flat, ".wk .wk-pane"), /padding:28px var\(--u-gutter\) 64px/);
    assert.match(rule(flat, ".wk.wk-ph .wk-pane"), /padding:0 16px 32px/);
    assert.ok(!/#[0-9a-f]{3,8}\b|rgb\(|hsl\(/i.test(flat.slice(flat.indexOf(".wk .wk-find-dock"), flat.indexOf("/* a coarse pointer (a tablet"))), "tokens only, no hue");
  });
  test("glossary: the bar and its icon say doc, never page", () => {
    const strings = [...code(read("wiki/WikiFindBar.tsx")).matchAll(/"([^"\n]*)"|`([^`\n]*)`|>([^<>{}\n]+)</g)].map((m) => m[1] ?? m[2] ?? m[3]).filter((s) => s && s.trim());
    const said = strings.filter((s) => /\bpages?\b/i.test(s));
    assert.deepEqual(said, []);
    assert.ok(strings.includes("Find in doc"));
  });
});

// ------------------------------------------------------------------------------------------------- Step 4 (#38983)

/** The `hadFocus` test as written in `src`, run against a stand-in bar: whether the focus is anywhere in it. */
function hadFocusOf(src, name, barClass) {
  const m = src.match(new RegExp(`const hadFocus = (!!${name}\\?\\.closest\\("\\.${barClass}"\\)\\?\\.contains\\(${name}\\.ownerDocument\\.activeElement\\));`));
  assert.ok(m, `${name}'s hadFocus asks the whole .${barClass}`);
  return new Function(name, `return ${m[1]};`);
}
/** A stand-in Find bar: its field, Previous, Next and ✕ inside it, a doc outside; `focus` moves the document's focus. */
function standInBar(barClass) {
  const doc = { activeElement: null };
  const inside = new Set();
  const bar = { contains: (el) => !!el && (el === bar || inside.has(el)) };
  const el = (name) => ({ name, ownerDocument: doc, closest: (sel) => (sel === `.${barClass}` && inside.has(field) ? bar : null) });
  const field = el("field");
  const prev = el("prev");
  const next = el("next");
  const x = el("close");
  for (const e of [field, prev, next, x]) inside.add(e);
  const outside = el("doc");
  return { doc, field, prev, next, x, outside, focus: (e) => void (doc.activeElement = e) };
}

describe("Step 4: the focus back from anywhere in the bar (P2-1), Escape anywhere, the phone's sub-wiki, M4-M6", () => {
  const bar = code(read("wiki/WikiFindBar.tsx"));
  const wiki = code(read("wiki/Wiki.tsx"));
  const dlv = code(read("deliverables/DeliverableSurface.tsx"));
  for (const [where, src, name, cls] of [
    ["the Wiki's bar", bar, "input", "wk-find"],
    ["a file's Find", dlv, "findInput", "dlv-find"],
  ]) {
    test(`${where}: closed from ✕, Previous, Next or the field, the focus goes back; from outside it, it stays`, () => {
      const hadFocus = hadFocusOf(src, name, cls);
      const b = standInBar(cls);
      for (const at of [b.field, b.prev, b.next, b.x]) {
        b.focus(at);
        assert.equal(hadFocus(b.field), true, `the focus on ${at.name}`);
      }
      b.focus(b.outside);
      assert.equal(hadFocus(b.field), false, "the focus in the doc is left where it is");
      b.focus(null);
      assert.equal(hadFocus(b.field), false, "nothing focused");
      assert.equal(hadFocus(undefined), false, "no field drawn");
      assert.doesNotMatch(src, new RegExp(`activeElement === ${name}\\b`), "never the field alone");
    });
  }
  test("the Wiki's bar: Escape from any of its controls, Enter only from the field (a button's Enter is its own click)", () => {
    assert.match(bar, /<div class="wk-find u-on-float" role="search" aria-label="Find in doc" ref=\{\(el\) => \(bar = el\)\} onKeyDown=\{onKey\}>/);
    const input = bar.slice(bar.indexOf("<input"), bar.indexOf("/>", bar.indexOf("<input")));
    assert.doesNotMatch(input, /onKeyDown/, "the field's keys reach the bar's one handler");
    assert.match(input, /ref=\{\(el\) => \{\s*field = el;\s*f\.bindInput\(el\);\s*\}\}/);
    // The handler, run as written, against stand-in presses.
    const from = bar.indexOf("  const onKey = (e: KeyboardEvent) => {", bar.indexOf("export function WikiFindBar"));
    const to = bar.indexOf("\n  };", from);
    const body = bar.slice(from, to + 4).replace(/\(e: KeyboardEvent\)/, "(e)");
    const run = (target, key, shiftKey = false) => {
      const said = [];
      const f = { step: (d) => said.push(`step ${d}`), close: () => said.push("close") };
      const e = { key, shiftKey, target, isComposing: false, preventDefault: () => said.push("prevent"), stopPropagation: () => said.push("stop") };
      new Function("f", "field", "e", "isImeComposing", `${body}\nonKey(e);`)(f, "FIELD", e, (k) => k.isComposing);
      return said;
    };
    assert.deepEqual(run("FIELD", "Enter"), ["prevent", "step 1"]);
    assert.deepEqual(run("FIELD", "Enter", true), ["prevent", "step -1"]);
    for (const button of ["PREV", "NEXT", "CLOSE"]) {
      assert.deepEqual(run(button, "Enter"), [], `Enter on ${button}: the button's own click, no second step`);
      assert.deepEqual(run(button, "Escape"), ["prevent", "stop", "close"], `Escape on ${button}`);
    }
    assert.deepEqual(run("FIELD", "Escape"), ["prevent", "stop", "close"]);
  });
  test("a phone's sub-wiki screen has the Find icon, as a computer's and a tablet's (M2)", () => {
    const phoneBar = wiki.slice(wiki.indexOf("const PhoneBar = () => ("), wiki.indexOf("return (", wiki.indexOf("const PhoneBar = () => (")));
    assert.match(phoneBar, /<Show when=\{!making\(\) && folder\(\) !== null\}>\s*(\{\}\s*)?<Show when=\{canFindInDoc\(\)\}>\s*<WikiFindOpen find=\{find\} \/>\s*<\/Show>\s*<button type="button" class="wk-ib wk-new"/);
    assert.equal((phoneBar.match(/<WikiFindOpen find=\{find\} \/>/g) ?? []).length, 2, "a doc's and a sub-wiki's");
  });
  test("a step before the first paint steps from where it is, not from the view's top (M4)", () => {
    const step = bar.slice(bar.indexOf("  const step = (dir: 1 | -1) => {"), bar.indexOf("\n  };", bar.indexOf("  const step = (dir: 1 | -1) => {")));
    assert.match(step, /if \(!untrack\(query\)\.trim\(\)\) return;\s*fromView = false;\s*if \(n\) setAt/);
  });
  test("the pane makes room for the bar in the same flush it is drawn: no frame of the bar over the doc (M5)", () => {
    assert.match(wiki, /class="wk-pane"\s*data-wk-find-open=\{find\.open\(\) \? "" : undefined\}/);
    assert.doesNotMatch(bar, /setAttribute\("data-wk-find-open"|removeAttribute\("data-wk-find-open"/, "the bar no longer sets it a frame late");
    assert.match(bar, /pane\.style\.setProperty\("--wk-find-h", `\$\{h\}px`\)/, "the bar still tells its height");
    assert.match(bar, /pane\?\.style\.removeProperty\("--wk-find-h"\)/);
  });
  test("a thread's Find: the switches' words start where the field's do, on the icon's own measure (owner sign-off round 1)", () => {
    const css = noComments(read("thread/search/search.css"));
    const uni = noComments(read("design/unified.css"));
    const px = (decl, prop) => {
      const m = decl.match(new RegExp(`(?:^|;)${prop}:([^;]+)`));
      assert.ok(m, `${prop} in ${decl}`);
      return m[1].trim();
    };
    const num = (v) => v.split(/\s+/).map((x) => parseFloat(x));
    // The icon is drawn at --u-ic (`.u-ic`, after this sheet, weighs the same as `.tf-ic`): 18px, a phone's 20px.
    assert.match(uni, /\.u-ic \{\s*width: var\(--u-ic\);/);
    const icon = { mouse: Number(uni.match(/:root \{[^}]*--u-ic: (\d+)px;/)[1]), phone: Number(uni.match(/html\[data-u-at="phone"\],\s*html:not\(\[data-u-at\]\) \.phn \{[^}]*--u-ic: (\d+)px;/)[1]) };
    assert.deepEqual(icon, { mouse: 18, phone: 20 });
    const [icStart, icEnd] = num(px(rule(css, ".tf-ic"), "margin-inline"));
    const [gap] = num(px(rule(css, ".tf-row"), "gap"));
    const inPad = num(px(rule(css, ".tf-in"), "padding"))[1];
    const field = (ic) => icStart + ic + icEnd + gap + inPad;
    const calc = (v, ic) => {
      const m = v.match(/^calc\(var\(--u-ic,18px\) \+ (\d+)px\)$/);
      assert.ok(m, `${v} rides on --u-ic`);
      return ic + Number(m[1]);
    };
    // A mouse: the row's start (logical, right to left too) and a switch's 10.
    const opts = rule(css, ".tf-opts");
    assert.match(opts, /padding-block:0 2px;padding-inline:calc\(var\(--u-ic,18px\) \+ 6px\) 4px/);
    const tPad = num(px(rule(css, ".tf-t"), "padding"))[1];
    assert.equal(calc(px(opts, "padding-inline").replace(/ 4px$/, ""), icon.mouse) + tPad, field(icon.mouse), "a mouse: 34px both");
    // A finger (a tablet, --u-ic 18px) and a phone (--u-ic 20px): the start and a switch's 14.
    const coarse = css.match(/@media \(pointer:coarse\)\{\.tf-t\{height:var\(--u-tap,44px\);padding:0 14px\}\.tf-opts\{padding-inline-start:([^}]+)\}\}/);
    assert.ok(coarse, "the coarse switches' rule");
    assert.equal(calc(coarse[1], icon.mouse) + 14, field(icon.mouse), "a tablet: 34px both");
    const phone = rule(css, 'html[data-u-at="phone"] .tf-opts,.phn .tf-opts');
    assert.match(phone, /^padding-inline-start:calc\(var\(--u-ic,18px\) \+ 2px\);flex-wrap:nowrap;overflow-x:auto/);
    assert.match(rule(css, 'html[data-u-at="phone"] .tf-t,.phn .tf-t'), /padding:0 14px/);
    assert.equal(calc(px(phone, "padding-inline-start"), icon.phone) + 14, field(icon.phone), "a phone: 36px both");
    assert.doesNotMatch(opts, /padding:0 4px 2px 30px/, "the old 40px start is gone");
    assert.equal((css.match(/@media \(pointer:coarse\)\{/g) ?? []).length, 2, "no new coarse block (the float's and the switches')");
  });
  test("dead code gone: the count's data-none, the buttons' outline-offset (M6)", () => {
    assert.doesNotMatch(bar, /data-none/);
    assert.doesNotMatch(noComments(read("wiki/wiki.css")), /\.wk \.wk-find \.wk-find-b:focus-visible/);
  });
});

// ------------------------------------------------------------------------------------------------- files and threads

describe("a file takes ⌘F from the document (DeliverableSurface.tsx)", () => {
  const s = code(read("deliverables/DeliverableSurface.tsx"));
  test("a screen that finds, off when it cannot or is a card inline in a thread", () => {
    assert.match(s, /const findable = \(\) => canFind\(\) && props\.placement !== "inline";/);
    assert.match(s, /data-find-host=""\s*data-find-active=\{findable\(\) \? undefined : "false"\}/);
  });
  test("the press from anywhere it owns, never left to the browser; a Mac's Ctrl+F left alone", () => {
    assert.match(s, /import \{ isPlatformFindKey, ownsFindKey \} from "\.\.\/kit\/findInDoc";/);
    assert.match(s, /if \(e\.defaultPrevented \|\| !isPlatformFindKey\(e\)\) return;\s*if \(!ownsFindKey\(sectionEl\(\), e\.target, findable\(\)\)\) return;\s*e\.preventDefault\(\);\s*openFind\(\);/);
    assert.match(s, /document\.addEventListener\("keydown", onDocKey\)/);
    assert.match(s, /document\.removeEventListener\("keydown", onDocKey\)/);
    assert.doesNotMatch(s, /isFindKey\(e\) && canFind\(\)/, "the section's own handler no longer reads the key");
  });
  test("open again: the words chosen; closed: the focus back to its opener", () => {
    assert.match(s, /findInput\?\.focus\(\);\s*findInput\?\.select\(\);/);
    assert.match(s, /back\?\.isConnected \? back : \(el\?\.querySelector<HTMLElement>\("\.dlv-find-btn"\) \?\? null\)/);
  });
});

describe("a thread's Find (useThreadSearch.ts)", () => {
  const h = code(read("thread/search/useThreadSearch.ts"));
  test("whose press it is, asked of the one arbiter", () => {
    assert.match(h, /import \{ ownsFindKey \} from "\.\.\/\.\.\/kit\/findInDoc";/);
    assert.match(h, /return ownsFindKey\(root, t, host\.active\?\.\(\) !== false\);/);
    assert.match(h, /if \(t\?\.closest\("\.dlp, \.dlv, \.dlv-find"\)\) return false;/);
  });
  test("a step paints on the next frame even with a throttled paint pending (a virtual list's jump)", () => {
    // The throttle of `repaint`, run as written, against stand-in clocks: a paint held back for a streaming turn, then
    // a step asks to reveal.
    const src = read("thread/search/useThreadSearch.ts");
    const from = src.indexOf("  const repaint = (reveal = false) => {");
    const to = src.indexOf("    painting = requestAnimationFrame(() => {", from);
    assert.ok(from > 0 && to > from, "repaint's throttle");
    const head = src.slice(from, to).replace(/: ReturnType<typeof setTimeout>/g, "");
    const run = new Function(
      "env",
      `let { painting, later, revealNext, paintedAt } = env.state;
       const PAINT_EVERY = 120;
       const performance = { now: () => env.now };
       const setTimeout = (f, ms) => { const id = env.timers.length + 1; env.timers.push({ id, f, ms, live: true }); return id; };
       const clearTimeout = (id) => { const t = env.timers.find((x) => x.id === id); if (t) t.live = false; };
       const requestAnimationFrame = (f) => { env.frames.push(f); return env.frames.length; };
       ${head}
         painting = requestAnimationFrame(() => { painting = 0; paintedAt = performance.now(); env.painted.push(revealNext); revealNext = false; });
       };
       return { repaint, frame: () => { const f = env.frames.shift(); f && f(); }, state: () => ({ painting, later, revealNext }) };`,
    );
    const env = { state: { painting: 0, later: undefined, revealNext: false, paintedAt: -Infinity }, now: 1_000, timers: [], frames: [], painted: [] };
    const r = run(env);
    r.repaint();
    r.frame();
    assert.deepEqual(env.painted, [false], "a first paint at once");
    env.now += 10;
    r.repaint();
    assert.equal(env.timers.filter((t) => t.live).length, 1, "a paint held back for the throttle");
    assert.equal(env.frames.length, 0);
    r.repaint(true);
    assert.equal(env.timers.filter((t) => t.live).length, 0, "the held paint gives way to the step");
    assert.equal(env.frames.length, 1, "the step is painted on the next frame");
    r.frame();
    assert.deepEqual(env.painted, [false, true], "and brought into view");
    assert.equal(r.state().later, undefined);
  });
});
